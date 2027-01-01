//! Main-chain signing profile v04.10.03 (APK 7.4.7.32).
//!
//! Recipe facts come from the maintainer's own reverse-engineering repo
//! (fanqie-apk, `v041003-sign-findings.md`): the APK's
//! `libmetasec_ml.so` v04.10.03 request signer (`0x3000001`) was driven
//! under Unicorn emulation and all six headers reproduced byte-for-byte
//! against four captured samples. This module is an independent Rust
//! implementation of those findings; the crypto building blocks
//! (AesV5/xmxor/hash_f13_v5/proto) are shared with the playback profile
//! in `v5.rs` through `medusa_envelope`.
//!
//! The profile is opt-in (`FQ_SIGN_PROFILE=v041003`) and not yet the
//! default; the legacy signer stays byte-identical as the fallback.
//! Coverage follows findings §9: registration URLs carrying `aid`
//! get the same six headers (the native signer has no separate
//! registration chain), aid=8662 bags switch to the 8662 app profile
//! (the constants the playback signer already carries), and queries
//! without `aid` get only the per-app `X-Neptune` constant.
//! Live-verified 2026-12-31/2027-01-01 against the real upstream
//! (anonymous and account surfaces, all code=0). The x-ladon mask M
//! is settled: it is client-local entropy with no unique correct
//! value, generated to the recovered bit structure (random 19-bit
//! V, alternating parity bit).

use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use md5::{Digest, Md5};
use rand::Rng;

use super::v5::{
    branch_iv, bytes_field, hash_f13_v5, md5_bytes, medusa_envelope, process_started_ms, proto,
    string_field, Field, LICENSE as LICENSE_8662, SIGN_KEY as SIGN_KEY_8662,
};
use super::{query_param, HeaderOpts};

/// License id of the v04.10.03 main chain (legacy: 1611921764).
pub(crate) const LICENSE_ID: i64 = 1_394_812_046;
const MARKER: u8 = 0x99;
/// Fanqie v04.10.03 medusa SIGN_KEY, recovered from the native heap in
/// the maintainer's emulation (findings §4.1). Distinct from the
/// lvguo/hongguoTV key the playback profile uses.
const SIGN_KEY: [u8; 32] = [
    0xab, 0xd3, 0xc1, 0x78, 0xa4, 0x6d, 0x39, 0xad, 0x4f, 0xb3, 0x12, 0xd3, 0xd2, 0x39, 0x41, 0xc3,
    0x44, 0x7c, 0x28, 0xb7, 0xa7, 0x41, 0x53, 0xa0, 0x38, 0x70, 0x8f, 0x7a, 0xa9, 0x2f, 0x95, 0x75,
];
const MAGIC: [u8; 16] = [
    0x2d, 0x4b, 0x4f, 0xca, 0x49, 0x75, 0x0d, 0x43, 0x3f, 0xb5, 0xae, 0x2c, 0x22, 0x6d, 0xcc, 0x56,
];

/// Per-app constants of the v04.10.03 envelope (findings §9.2): the
/// two apps share the wire format and differ only in these values.
/// The 8662 row reuses the playback signer's constants, which are
/// the 8662 app's own v04.10.03 constants, not a playback-only set.
struct AppProfile {
    /// Helios/medusa license (medusa field 6).
    license: i64,
    sign_key: [u8; 32],
    marker: u8,
    /// Gorgon key bytes 1 and 6 and the plaintext version word.
    gorgon_key: (u8, u8),
    gorgon_version: u32,
    /// Gorgon second plaintext segment when there is no body:
    /// fanqie samples carry zeros, the 8662 playback signer hashes
    /// the empty body.
    empty_body_segment_zero: bool,
    /// Short argus/ladon (fanqie) vs the full argus bean + long
    /// ladon under ARGUS_LICENSE (8662, findings §9.2).
    short_argus_ladon: bool,
}

const FANQIE: AppProfile = AppProfile {
    license: LICENSE_ID,
    sign_key: SIGN_KEY,
    marker: MARKER,
    gorgon_key: (0, 0),
    gorgon_version: 0x040a_0300,
    empty_body_segment_zero: true,
    short_argus_ladon: true,
};

const HONGGUO: AppProfile = AppProfile {
    license: LICENSE_8662,
    sign_key: SIGN_KEY_8662,
    marker: 0xca,
    gorgon_key: (0x40, 1),
    gorgon_version: 67503104, // 0x04060400
    empty_body_segment_zero: false,
    short_argus_ladon: false,
};

fn app_profile(aid: i64) -> &'static AppProfile {
    if aid == 8662 {
        &HONGGUO
    } else {
        &FANQIE
    }
}

/// X-Neptune constant for queries without `aid` (findings §9.3):
/// generated at native config time, per app profile, independent
/// of URL/ts/call count.
pub(crate) fn neptune(aid: i64) -> &'static str {
    if aid == 8662 {
        "-8|50:51:59:30:40:47:49:39"
    } else {
        "-8|30:40:47:50:51:59:49:39"
    }
}

/// Per-call entropy, injectable so the golden samples can be replayed
/// deterministically in tests.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Entropy {
    /// x-helios random word (sample rand[0]).
    pub helios_rand: u32,
    /// Medusa message field 3 (sample rand[1]).
    pub message: u32,
    /// Medusa nonce (sample rand[2]).
    pub nonce: u32,
    /// Medusa packed word (sample rand[3]).
    pub packed: u32,
    /// x-gorgon prefix bytes [rnd0, rnd1].
    pub gorgon_rnd: [u8; 2],
    /// x-ladon entropy mask M (findings §5.2).
    pub ladon_mask: u32,
    /// 1-based call counter; medusa nested field 15.1 carries it.
    pub call: u64,
    /// Argus bean field 3 nonce (8662 full-bean argus only).
    pub argus_rand: i32,
    /// Long-ladon key bytes (8662 only).
    pub ladon_random: [u8; 4],
}

fn random_entropy() -> Entropy {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed) + 1;
    let mut rng = rand::thread_rng();
    // M's structure (findings §5.2): 19 free bits plus a parity bit p
    // that alternates per call (first call p=1). The mask comes from
    // client-local entropy in the native signer, so no other header can
    // derive it; generating it to the same shape is the faithful port.
    let v: u32 = rng.gen_range(0..(1 << 19));
    let p = call % 2 == 1;
    let ladon_mask = (0x5500_0000 | (v << 4)) ^ if p { 0x1f00_000f } else { 0 };
    Entropy {
        helios_rand: rng.gen(),
        message: rng.gen(),
        nonce: rng.gen(),
        packed: rng.gen(),
        gorgon_rnd: rng.gen(),
        ladon_mask,
        call,
        argus_rand: rng.gen(),
        ladon_random: rng.gen(),
    }
}

/// Device identity for the medusa message, taken from the request query
/// (already device-substituted by the upstream client) with the
/// reading724 bag as the fallback profile, so the envelope describes
/// the same device the query bag claims to be.
struct DeviceProfile {
    device_id: String,
    install_id: String,
    cdid: String,
    version_name: String,
    device_type: String,
    device_brand: String,
    os_version: String,
    os_api: i64,
    channel: String,
    resolution: String,
    rom_version: String,
}

impl DeviceProfile {
    fn from_query(query: &str) -> Self {
        let get = |name: &str, fallback: &str| {
            query_param(query, name)
                .filter(|v| !v.is_empty() && !v.starts_with('{'))
                .unwrap_or_else(|| fallback.to_string())
        };
        Self {
            device_id: get("device_id", ""),
            install_id: get("iid", ""),
            cdid: get("cdid", ""),
            version_name: get("version_name", "7.2.4.32"),
            device_type: get("device_type", "25053RT47C"),
            device_brand: get("device_brand", "Redmi"),
            os_version: get("os_version", "16"),
            os_api: get("os_api", "36").parse().unwrap_or(36),
            channel: get("channel", "xiaomi_1967_64"),
            resolution: get("resolution", "1280*2620"),
            rom_version: get("rom_version", "miui_V816_OS3.0.9.0.WOLCNXM"),
        }
    }
}

/// Medusa field 13 (20-byte request fingerprint), second-round
/// findings (fanqie-apk `v041003-sign-findings.md` §8): the native
/// signer picks one of 16 variants by `branch_iv(...) & 15`. Only
/// branch 12 (SHA skeleton, the playback port's `hash_f13_v5` head)
/// and branch 5 (MD5 skeleton below) have recovered parameters; the
/// other 14 branches' parameters live in the obfuscated VM bytecode.
/// The 4-byte tail is common to all branches. Production requests
/// poll ts (see `poll_ts`) onto branch 5/12 so f13 is exact; on any
/// other branch the head keeps the branch-12 shape.
fn f13(query_hash: &[u8; 32], body_md5: &[u8; 16], ts: u32) -> [u8; 20] {
    let head: [u8; 16] = if branch_iv(query_hash, body_md5, ts) & 15 == 5 {
        f13_head_md5(query_hash, body_md5, ts)
    } else {
        // hash_f13_v5's own tail is the previous generation's sum_md5;
        // only its 16-byte head is reused here, never for playback.
        hash_f13_v5(query_hash, body_md5, ts)[..16]
            .try_into()
            .expect("head is 16 bytes")
    };
    let mut out = [0u8; 20];
    out[..16].copy_from_slice(&head);
    out[16..].copy_from_slice(&f13_tail(&head));
    out
}

/// Common f13 tail (findings §8.1): APHash variant over the head's
/// first 8 bytes, then two bit fixups. Verified against all 16
/// native branch samples and the s0..s3 captures.
fn f13_tail(head: &[u8; 16]) -> [u8; 4] {
    let mut h: u32 = 0x2022_0420;
    for (index, byte) in head[..8].iter().enumerate() {
        let byte = *byte as u32;
        h = if index & 1 == 0 {
            h.wrapping_shl(7) ^ byte ^ (h >> 3) ^ h
        } else {
            !((h.wrapping_shl(11) | byte) ^ (h >> 5) ^ h)
        };
    }
    let mut out = h.to_le_bytes();
    out[0] &= 0xdb;
    out[3] ^= 1;
    out
}

// Branch-5 MD5-skeleton constants, transcribed from the maintainer's
// fanqie-apk `work/f13_v5_full.py` (findings §8.1; IV/FINAL/K/PAD
// share lineage with the old branch-2 variant).
const F13_MD5_IV: [u32; 4] = [0x79e0_f2fb, 0xc8b5_2570, 0xebc2_f8cd, 0x7c10_4d93];
const F13_MD5_FINAL: [u32; 4] = [0x19be_4866, 0xe859_86b4, 0xe19b_326e, 0x71d1_d7d4];
const F13_MD5_PAD: [u8; 8] = [0x84, 0x96, 0x77, 0x9d, 0xd4, 0x15, 0x0b, 0xf8];
const F13_MD5_K: [u32; 64] = [
    0xa7ae_fe20,
    0x7149_f1d6,
    0x47e4_ca07,
    0xe9b5_8f67,
    0x93b9_24de,
    0xc614_d0f5,
    0x38af_e0ef,
    0xb2bb_ad73,
    0xe244_44c3,
    0x9d3a_ec9b,
    0xdf7b_37e4,
    0xd8b1_6d40,
    0xf8ac_31b8,
    0x76b9_a90b,
    0x31d8_33ee,
    0x953f_ce64,
    0x6a6b_2b48,
    0x8c13_8276,
    0x6d24_a010,
    0x18da_124b,
    0xbbeb_82ee,
    0x39f7_ea56,
    0x149f_4fe1,
    0x2299_46bc,
    0x0327_f309,
    0xf4f5_0e66,
    0x62d5_69aa,
    0x7841_9f92,
    0x4db0_88a7,
    0x7430_a018,
    0xf31d_88f4,
    0x2f4e_d651,
    0x9b13_fe59,
    0x45c5_910d,
    0x374b_f0ec,
    0xd5a5_b69e,
    0xefac_eb16,
    0x714f_4811,
    0x4c98_233b,
    0xc9e6_e7b1,
    0xd062_3b3f,
    0xdf5e_4f6f,
    0xccb3_1244,
    0xadda_b856,
    0x6faf_9c9e,
    0x6280_4e10,
    0x6fa7_e29d,
    0x7e42_9d51,
    0xcdb3_1e01,
    0xb339_e419,
    0xe497_a8a3,
    0xebec_a6bc,
    0x1746_cd57,
    0xfbf4_f54a,
    0xd5ea_2a8b,
    0xb4f0_2ed2,
    0x0512_b192,
    0xefad_4d29,
    0xd59b_ec05,
    0x2a14_36e2,
    0xfaea_73c1,
    0x1ebd_bae8,
    0x8ff2_57bd,
    0x2d59_351d,
];
const F13_MD5_ORDER: [usize; 64] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0, 10, 5, 14, 3, 4, 15, 13, 6, 1, 12, 8,
    9, 7, 11, 2, 8, 10, 3, 1, 14, 3, 7, 2, 5, 0, 13, 9, 11, 4, 15, 12, 8, 9, 15, 10, 2, 6, 5, 13,
    13, 1, 7, 3, 11, 14, 4, 12,
];
const F13_MD5_SHIFT: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

/// Branch-5 f13 head: MD5-skeleton compression over
/// query_sm3 || body_md5 || le32(ts) with ts-rotated constants.
fn f13_head_md5(query_hash: &[u8; 32], body_md5: &[u8; 16], ts: u32) -> [u8; 16] {
    let mut input = [0u8; 52];
    input[..32].copy_from_slice(query_hash);
    input[32..48].copy_from_slice(body_md5);
    input[48..].copy_from_slice(&ts.to_le_bytes());
    let word = |at: usize| u32::from_le_bytes(input[at..at + 4].try_into().expect("word"));
    let mut pad = [0u8; 8];
    for (index, byte) in F13_MD5_PAD.iter().enumerate() {
        pad[index] = byte.rotate_right(ts.wrapping_sub(1) & 7);
    }
    let m = [
        word(36),
        word(32),
        u32::from_le_bytes(pad[..4].try_into().expect("pad word")),
        word(24),
        word(40),
        word(28),
        u32::from_le_bytes(pad[4..].try_into().expect("pad word")),
        word(44),
        word(0),
        word(4),
        word(8),
        0x1a0,
        word(48),
        word(16),
        word(20),
        word(12),
    ];
    let iv = F13_MD5_IV.map(|value| value.rotate_right(ts.wrapping_add(2) & 31));
    let (mut a, mut b, mut c, mut d) = (iv[0], iv[1], iv[2], iv[3]);
    for index in 0..64 {
        let f = match index / 16 {
            0 => d ^ (b & (c ^ d)),
            1 => c ^ (d & (b ^ c)),
            2 => b ^ c ^ d,
            _ => c ^ (b | !d),
        };
        let k = F13_MD5_K[index].rotate_right(ts.wrapping_add(3 + (index / 16) as u32) & 31);
        let x = a
            .wrapping_add(f)
            .wrapping_add(m[F13_MD5_ORDER[index]])
            .wrapping_add(k);
        (a, b, c, d) = (d, b.wrapping_add(x.rotate_left(F13_MD5_SHIFT[index])), b, c);
    }
    let state = [a, b, c, d];
    let mut out = [0u8; 16];
    for index in 0..4 {
        let value = iv[index].wrapping_add(state[index])
            ^ F13_MD5_FINAL[index].rotate_right(ts.wrapping_add(8) & 31);
        out[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    out
}

/// Body digest as f13 sees it: absent/empty body is sixteen zero
/// bytes, not md5("") (findings §8.1).
fn body_md5(body: Option<&[u8]>) -> [u8; 16] {
    match body {
        Some(bytes) if !bytes.is_empty() => md5_bytes(bytes),
        _ => [0; 16],
    }
}

/// Pick the signing ts nearest `ts` whose f13 branch is one of the
/// two recovered variants (5 or 12), searching offsets
/// 0, +1, -1, +2, -2, ... up to ±16 seconds. With 2 of 16 branches
/// acceptable, ±16 virtually always finds one; if none does, the
/// original ts is returned and f13 keeps an unrecovered-branch
/// head, which live probing showed the upstream currently accepts.
/// All headers and x-ss-req-ticket use the returned ts, so the
/// envelope stays self-consistent; the query itself is untouched.
pub(crate) fn poll_ts(query: &str, body: Option<&[u8]>, ts: i64) -> i64 {
    let query_hash = super::sm3::sm3_hash(query.as_bytes());
    let digest = body_md5(body);
    let acceptable = |candidate: i64| {
        matches!(
            branch_iv(&query_hash, &digest, candidate as u32) & 15,
            5 | 12
        )
    };
    if acceptable(ts) {
        return ts;
    }
    for offset in 1..=16i64 {
        if acceptable(ts + offset) {
            return ts + offset;
        }
        if acceptable(ts - offset) {
            return ts - offset;
        }
    }
    ts
}

/// The medusa plaintext message. Field layout follows the captured
/// samples (findings §4.3); values the emulation left empty
/// (`!notset!` / -999999 sentinels) are filled from the real device
/// profile instead of being copied into production. Field semantics
/// for the device sub-message follow the playback profile's device
/// message where the field numbers coincide; the mapping of
/// install_id/cdid/channel/resolution/rom_version onto fields
/// 5/6/11/37/15 is inferred from position and is to be confirmed
/// on-device.
fn medusa_message(
    query: &str,
    body_md5: &[u8; 16],
    ts: u32,
    aid: i64,
    entropy: &Entropy,
    now_ms: i64,
) -> (Vec<u8>, [u8; 32], [u8; 20]) {
    let profile = app_profile(aid);
    let query_hash = super::sm3::sm3_hash(query.as_bytes());
    let f13 = f13(&query_hash, body_md5, ts);
    let dev = DeviceProfile::from_query(query);
    let started_ms = process_started_ms(now_ms);
    let app_id = aid.to_string();

    let device = proto(&[
        (1, Field::Sint(1)),
        string_field(3, &app_id),
        string_field(4, &dev.device_id),
        string_field(5, &dev.install_id),
        string_field(6, &dev.cdid),
        (7, Field::Sint(-888888)),
        (8, Field::Sint(-888888)),
        (9, Field::Sint(3)),
        (10, Field::Sint(-888888)),
        string_field(11, &dev.channel),
        string_field(12, "Asia/Shanghai,8"),
        string_field(13, "zh_CN"),
        (14, Field::Sint(4)),
        string_field(15, &dev.rom_version),
        (16, Field::Float(0.0)),
        (17, Field::Float(0.0)),
        (18, Field::Float(0.0)),
        (19, Field::Float(0.0)),
        (20, Field::Float(0.0)),
        (21, Field::Float(0.0)),
        string_field(22, &dev.os_version),
        (23, Field::Sint(41)),
        (24, Field::Sint(36)),
        (25, Field::Sint(started_ms)),
        (27, Field::Sint(started_ms)),
        (28, Field::Sint(now_ms)),
        (29, Field::Sint(-1)),
        string_field(30, &dev.device_type),
        string_field(31, &dev.device_brand),
        string_field(32, &dev.device_type),
        string_field(33, &dev.device_type),
        string_field(34, &dev.device_brand),
        string_field(35, &dev.device_brand),
        string_field(36, &dev.device_brand),
        string_field(37, &dev.resolution),
        (38, Field::Sint(dev.os_api)),
        (40, Field::Sint(started_ms)),
    ]);
    // Environment (sample field 23): uptime seconds, SDK build tag,
    // device, an empty field 13, version name, and three timestamps
    // whose exact semantics are unconfirmed (18/20 keep the samples'
    // constant offset from ts; 19 is ts+16 in three of four samples).
    let uptime_secs = ((now_ms - started_ms) / 1000).max(1);
    let environment = proto(&[
        (1, Field::Sint(uptime_secs)),
        string_field(6, "v04.10.03.04-bugfix"),
        bytes_field(12, &device),
        (13, Field::EmptyBytes),
        string_field(14, &dev.version_name),
        (18, Field::Sint(ts as i64 - 333_074_548)),
        (19, Field::Sint(ts as i64 + 16)),
        (20, Field::Sint(ts as i64 - 333_074_548 + 603_979_776)),
    ]);
    let nested = proto(&[
        (1, Field::Sint(entropy.call as i64)),
        (2, Field::Sint(694367)),
        (3, Field::Sint(694367)),
        (5, Field::Sint(694367)),
    ]);
    let message = proto(&[
        bytes_field(1, &MAGIC),
        (2, Field::Sint(5)),
        (3, Field::Sint(entropy.message as i64)),
        string_field(4, &app_id),
        string_field(5, &dev.device_id),
        string_field(6, &profile.license.to_string()),
        string_field(7, &dev.version_name),
        string_field(8, "v04.10.03-ml-android"),
        (9, Field::Sint(0x040a_0300)),
        bytes_field(10, &[0; 8]),
        (12, Field::Sint(ts as i64)),
        bytes_field(13, &f13),
        bytes_field(14, &query_hash[..6]),
        bytes_field(15, &nested),
        (17, Field::Sint(ts as i64)),
        string_field(20, "none"),
        (
            21,
            Field::Sint(if aid == 8662 && dev.version_name.starts_with("7.4.7") {
                369
            } else {
                312
            }),
        ),
        bytes_field(23, &environment),
        // Same key set as the samples' field 24, with the playback
        // profile's plausible values where the emulation left blanks.
        string_field(
            24,
            r#"{"cmr":16777216,"cmr2":16777216,"un_h":11,"vpn":0,"sts":0,"kd":0,"fkd":0,"pd":0,"lp":"2|0|0|0|0","fl":"0|0|0|0|0|0|0|0|0|0","dyn":"","do":1,"tk":true}"#,
        ),
    ]);
    (message, query_hash, f13)
}

/// x-gorgon for this profile: the 8404 transform with key bytes
/// [74, 0, 22, rnd1, 71, 108, 0, rnd0] (findings §3).
fn x_gorgon(
    query: &str,
    body: Option<&[u8]>,
    ts: u32,
    rnd: [u8; 2],
    profile: &AppProfile,
) -> String {
    // GET samples carry eight zero bytes after the query digest. For
    // POST the second segment is inferred to be md5(body)[:4], matching
    // the playback gorgon's plaintext layout; this is unverified until
    // a POST sample or a live probe confirms it, and x-ss-stub is still
    // sent alongside either way.
    let body_segment: [u8; 4] = match body {
        Some(bytes) if !bytes.is_empty() => {
            let digest = Md5::digest(bytes);
            [digest[0], digest[1], digest[2], digest[3]]
        }
        _ if profile.empty_body_segment_zero => [0; 4],
        _ => {
            let digest = Md5::digest([]);
            [digest[0], digest[1], digest[2], digest[3]]
        }
    };
    super::gorgon::generate_gorgon_8404(
        query,
        body_segment,
        ts,
        rnd,
        profile.gorgon_key.0,
        profile.gorgon_key.1,
        profile.gorgon_version,
    )
}

fn x_argus(ts: u32) -> String {
    base64::engine::general_purpose::STANDARD.encode(ts.to_le_bytes())
}

fn x_ladon(ts: u32, mask: u32) -> String {
    let value = ((ts & 0x0fff_ffff) << 4) ^ mask;
    base64::engine::general_purpose::STANDARD.encode(value.to_be_bytes())
}

/// The six v04.10.03 headers (plus x-ss-stub when a body is present),
/// without x-ss-req-ticket, which the Manager prepends for every
/// profile. `stub_hex` is the Manager-computed body digest (empty
/// when there is no body or stub is skipped).
#[allow(clippy::too_many_arguments)]
pub(crate) fn generate_at(
    query: &str,
    body: Option<&[u8]>,
    stub_hex: &str,
    opt: &HeaderOpts,
    ts: i64,
    aid: i64,
    entropy: Entropy,
    now_ms: i64,
) -> Vec<(String, String)> {
    let ts_u32 = ts as u32;
    // No body hashes as sixteen zero bytes in this profile, not
    // md5("") (findings §8.1). The Manager's production path polls ts
    // onto f13 branch 5/12 before calling here; this deterministic
    // entry signs exactly the ts it is given.
    let body_md5 = body_md5(body);
    let (message, query_hash, f13) =
        medusa_message(query, &body_md5, ts_u32, aid, &entropy, now_ms);
    // The envelope only fails on a too-short message, which our fixed
    // layout never produces; fall back to an empty header rather than
    // panicking a request path if that invariant ever breaks.
    let profile = app_profile(aid);
    let medusa = medusa_envelope(
        &profile.sign_key,
        profile.marker,
        entropy.nonce,
        entropy.packed,
        &query_hash,
        &f13,
        ts_u32,
        &message,
    )
    .unwrap_or_default();

    let mut headers = vec![("x-khronos".to_string(), ts.to_string())];
    if !opt.skip_argus {
        // 8662 keeps the full argus bean under ARGUS_LICENSE (the
        // pair the playback doors already verified); only fanqie
        // collapsed argus to the 4-byte timestamp form.
        let argus = if profile.short_argus_ladon {
            x_argus(ts_u32)
        } else {
            super::argus::argus_get_sign(&super::argus::ArgusParams {
                query_string: query.to_string(),
                stub_hex: stub_hex.to_string(),
                timestamp: ts,
                aid,
                license_id: 1_611_921_764,
                device_id: query_param(query, "device_id").unwrap_or_default(),
                install_id: opt.install_id_field16.clone(),
                style: super::argus::ArgusBeanStyle::ArgusBean551,
                rand_field: entropy.argus_rand,
            })
        };
        headers.push(("x-argus".to_string(), argus));
    }
    headers.push((
        "x-gorgon".to_string(),
        x_gorgon(query, body, ts_u32, entropy.gorgon_rnd, profile),
    ));
    headers.push((
        "x-helios".to_string(),
        super::ladon::ladon_encrypt(ts, profile.license, aid, &entropy.helios_rand.to_le_bytes()),
    ));
    if !opt.skip_ladon {
        let ladon = if profile.short_argus_ladon {
            x_ladon(ts_u32, entropy.ladon_mask)
        } else {
            super::ladon::ladon_encrypt(ts, 1_611_921_764, aid, &entropy.ladon_random)
        };
        headers.push(("x-ladon".to_string(), ladon));
    }
    headers.push(("x-medusa".to_string(), medusa));
    if !stub_hex.is_empty() {
        headers.push(("x-ss-stub".to_string(), stub_hex.to_string()));
    }
    headers
}

/// Random-entropy entry used by the Manager.
pub(crate) fn generate(
    query: &str,
    body: Option<&[u8]>,
    stub_hex: &str,
    opt: &HeaderOpts,
    ts: i64,
    aid: i64,
) -> Vec<(String, String)> {
    generate_at(
        query,
        body,
        stub_hex,
        opt,
        ts,
        aid,
        random_entropy(),
        crate::timeutil::now_millis(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden samples s0..s3 captured from the maintainer's Unicorn
    // emulation of libmetasec_ml.so v04.10.03 (fanqie-apk
    // v041003_multi.json). Query is identical across samples; ts, the
    // rand sequence [helios, message, nonce, packed], the ladon mask
    // and the gorgon prefix bytes differ per call.
    const QUERY: &str = "aid=1967&version_code=74732&version_name=7.4.7.32&device_id=7501234567890";

    struct Sample {
        ts: i64,
        rand: [u32; 4],
        ladon_mask: u32,
        gorgon_rnd: [u8; 2],
        argus: &'static str,
        gorgon: &'static str,
        helios: &'static str,
        ladon: &'static str,
        medusa: &'static str,
        /// Sample medusa plaintext message (hex) and its field 13.
        msg_hex: &'static str,
        f13_hex: &'static str,
    }

    const SAMPLES: [Sample; 4] = [
        Sample {
            ts: 1700000007,
            rand: [17631, 11313, 19271, 8335],
            ladon_mask: 0x4a56b69f,
            gorgon_rnd: [112, 235],
            argus: "B/FTZQ==",
            gorgon: "840470eb00008403c79dfb306055662421a60fbb58a47b89e53e",
            helios: "30QAAFsLfuMt92qBNQHH6JJUD6CfomSH5Fh1xqmxsUcQ7ROi",
            ladon: "H2mm7w==",
            medusa: "AvFTZSq6HK9OhF4mOET9SSWcnzNHSwABUpmPIAAEgVwPGDqA3JJkgQl1JT4XP1PDYR9aB8koJU8URTdF1aVs0a7YDZrk0FT9fvleij2IVXMDHiCacXWMaMyzbltnlGHybFqD8AmgG2nGrSzEhsRF/RTA+XbYOuSVttazycfIO/5YG7S9BEe8Am4tetrTEzPkhO6LwP9T7No6oqgWVMnBoO1N4D4V/4lMvcErOCV3klJqs8Y+wExHk6aAh9iIyB00zoCKNnvxSf9phgynVkvSebhoFm2bS02iW4Zc/jKET86zKIP9+7WoeyrCeCI9LHeUy/F3/4uD1/Rc1fLPxzGWTsCBzHIXImwppvUy7yQJLcdqG9CbE72Sj7YdT89m1ziLZL+jZmTg6sKZm51pqYLpxel9bXTnWTCnJustXTrgekCPxNc1fkDW5vXkhUJmaziRZ3POnHvHaZibl6yV1z+XYBH1namVrLl/WNpUNG9/cYDHWHs0lLMmduJjvQc+sqFJFVrN4TAu4vbvvF25fqbftIbT+jIqKmUA8wfCL9U3dx9I9zq/t6+11/btec9SKW1GAf05P3c8Fo5iGGuzSWIYVdI5+8KcVesv1uErcWRhTswVrfBILd/n4ztmmk0Jpl7Z1ueN0tPUsdgx6ac21ubWFZoeJ9yq/ofrfhz0220auJKJzPuPPJXdeEg1aayvDEPApV8wdZ0KOWnutKnkzAoeWJoev2sWUDYOxbtopvv0DxbnYiqElVXVjfGAC4a3o4XBxGpfoiMSM/2fzCli93nLoHHScDHYqcoC6bBukVUtxmms5rtZWR/yWwteok/E9xKHN6eCT2HkFZez1ZNogwnNzpAsYW+JU3x+7bDV/b5UpLHU8lRL8JBEi+/vXYziVm4aTdqDD5PDq4dpLVGBoKawcG4ZQxOCdqDmxMJ5UhwmaVv8jsBSXKY0Kbr5vRbtHv//////////AAA=",
            msg_hex: "0a102d4b4fca49750d433fb5ae2c226dcc56100a18e2b001220431393637320a3133393438313230343642147630342e31302e30332d6d6c2d616e64726f696448808cd04052080000000000000000608ec49fd50c6a149c8f231d7f5ee8734ed05db2f2024a0d88166e9a7206b99a120f18a87a0e080210bee15418bee15428bee15488018ec49fd50ca201046e6f6e65a801f004ba01c802080432137630342e31302e30332e30342d627567666978628d0208021a04313936372a08216e6f74736574213208216e6f747365742138fd887a40fd887a48fd887a50fd887a5a08216e6f74736574216208216e6f74736574216a08216e6f747365742170fd887a7a08216e6f74736574218501f02374c98d01f02374c99501f02374c99d01f02374c9a501f02374c9ad01f02374c9b20108216e6f7473657421b801fd887ac001fd887ac801fd887ad801fd887ae001c6aeacfef962e801fd887af20108216e6f7473657421fa0108216e6f7473657421820208216e6f74736574218a0208216e6f7473657421920208216e6f74736574219a0208216e6f7473657421a20208216e6f7473657421aa0208216e6f7473657421b002fd887ac002e6d0abfef9626a007208216e6f74736574219001a682cd970a9801aec49fd50ca001a682cdd70ec201c7017b22636d72223a2c22636d7232223a2c22756e5f68223a2c2276706e223a2c22737473223a2c226b64223a2c22666b64223a2c227064223a2c226c70223a22327c3532303833303931333039347c3532313234343535323633317c323134313234333836353837357c363731313435373132222c22666c223a22307c307c333438373932303537367c333232383638393837317c323234313335353231367c307c307c307c307c353237303137373131222c2264796e223a22222c22646f223a2c22746b223a7d",
            f13_hex: "9c8f231d7f5ee8734ed05db2f2024a0d88166e9a",
        },
        Sample {
            ts: 1700000108,
            rand: [25770, 22021, 9507, 13859],
            ladon_mask: 0x55247e70,
            gorgon_rnd: [16, 116],
            argus: "bPFTZQ==",
            gorgon: "840410740000fd049b482a9a1ccee4e2c9bf6e0b8a6f65a6f169",
            helios: "qmQAAN3Wkzbv5KMeuiYcZN70gEBhcrQ8xqJTNX6KsQGPp8uq",
            ladon: "ABtosA==",
            medusa: "afFTZUG6HK8lhF4mU0T9SU6cnzMjJQABK9kDPhAEAVwOGLhLFGAc4iz0taGwgVTk3YBKdxU9/CXXdhPYFtFRYkEN7QDHlyAymsIX2rm7FylFE8jc1LUyLKd5/i5bUkyLiZ6dbYjGNIwm3G2LS3aYDJfmKh4EKkVPZBvw/KbYOHSYm5Z/vM7EAjTWod/fP0Z33kx4CfMJF8WuDjd30b3yZjZGTdiiW/KHGJN4Iv0Q7tpccWzX7lvsJ63PkoDXgQYaWvEqg6ZAxXSBVl0FFyAL/v9sqONJgdiQHoH8au2fgNnTIal5MxmxqzuIpKRLxn3IRc7EGarGsKsqNU1cWZbpT5bqBYl+GY/xGf+Y/rv58zTaR/GIVvKb6SS88Q5YdS3lDfVCCoSIDWobJTroFFgQ98UBreNmjMWV5FPgB8wx/aiXifzcAOX5KVLz3WrCOvQCYyhQkZGlcMHIHEZQBBmdbrNE9Xike4xUIoc2l6yWbAoKBD2JoxZHhzVDBhWEP3G+NJUcBzel8KTXXuX6yBtx+MuavVobqBF3K64J3vu4N3j16sO45IvQYIq4dUdkhPzsRW04uDlgQVZzGyObApJkbK7Pk+Siz5MbLPseg3iUrSNpp8TBj7eo9bgBUR2e/ihF9RAGE0fVkX879gtWEacFKmkrMDC08fdl2TtEjHOfKem7vBRp+KjkqBt+5uZg8fYJhl8/riYtDvrpPYGIXF36FXLcL4TRdmlmWV2tHCYbm2309yU5q2Hf5wsdgrJL6mS04Q4jMEadgyo+eiOODEViiOGdZWJcZlFd0brEgG2MP7fviV81UrdeQyBDdBjqB3HIdsfOzB/CFjBYgDwoGAXBc9H8w8X3T50iyxjfDgFsmunmwS4c3/QEHV9LgdktlXpRXXN/3RFVyApVYrxH9ssuisPuv2CNAsEDKYxs6X1MbAy8MDd23CssWUM6mOyW//////////8AAA==",
            msg_hex: "0a102d4b4fca49750d433fb5ae2c226dcc56100a188ad802220431393637320a3133393438313230343642147630342e31302e30332d6d6c2d616e64726f696448808cd0405208000000000000000060d8c59fd50c6a14de7a0c700eb7ce4da3739a3337f37b6048bd16407206b99a120f18a87a0e080410bee15418bee15428bee1548801d8c59fd50ca201046e6f6e65a801f004ba01c90208ce0132137630342e31302e30332e30342d627567666978628d0208021a04313936372a08216e6f74736574213208216e6f747365742138fd887a40fd887a48fd887a50fd887a5a08216e6f74736574216208216e6f74736574216a08216e6f747365742170fd887a7a08216e6f74736574218501f02374c98d01f02374c99501f02374c99d01f02374c9a501f02374c9ad01f02374c9b20108216e6f7473657421b801fd887ac001fd887ac801fd887ad801fd887ae001d6d8b8fef962e801fd887af20108216e6f7473657421fa0108216e6f7473657421820208216e6f74736574218a0208216e6f7473657421920208216e6f74736574219a0208216e6f7473657421a20208216e6f7473657421aa0208216e6f7473657421b002fd887ac002e6d0abfef9626a007208216e6f74736574219001f083cd970a9801f8c59fd50ca001f083cdd70ec201c5017b22636d72223a2c22636d7232223a2c22756e5f68223a2c2276706e223a2c22737473223a2c226b64223a2c22666b64223a2c227064223a2c226c70223a22327c3532303833303931333039347c3532303833303437373238387c323134313234333836353837357c363731313830383136222c22666c223a22307c307c333438373932303537367c333232383638393837317c323234313335353231367c307c307c307c307c31373936323732222c2264796e223a22222c22646f223a2c22746b223a7d",
            f13_hex: "de7a0c700eb7ce4da3739a3337f37b6048bd1640",
        },
        Sample {
            ts: 1700000207,
            rand: [1934, 5516, 8901, 10202],
            ladon_mask: 0x4a5e0a2f,
            gorgon_rnd: [224, 239],
            argus: "z/FTZQ==",
            gorgon: "8404e0ef0000ef9a3d8ea29455fc9b69f543f1b9473d3bb63b58",
            helios: "jgcAAKcOIQm91iWmZbnX8L5Thzn7CCj2T62wVYKVnrYHX1oy",
            ladon: "H2EW3w==",
            medusa: "yvFTZeK6HK+GhF4m8ET9Se2cnzPFIgABetnaJwAAAUYPGFduY8HGRY8f2FQQzzQFKmMOetNlJWHbXnTAHYD0xhB44DImV8NVWPXvk+MJDETx6JUwuQDI1qIkaPlDEGyKjovUqqXJQiH6NXI8Bjx6G6DrFxDuz85pGbzs8Uw++8ayZanOV0x4SY2E4q+oXvIIbd1CzU2/esWiUqpUfOkO0xqCo4Tl/Xd/thqMECd+aYejzlRHBv9kUNO7TyW3wq9G7LuwMmPlwUJziZEHlpkGgkxQuCzWPxuTXkMYQHKS8Ig2rAyOpuHO98Jhv9esxp3AkS0RSt9EV7aZuflxJmjF+tzXXn28pLuxWaGmjL4+Juh6N7Y+VbrRD7IP0ANWH+Ee0ef2dyrvzBhzZ1V5ZpDvFgeJ/VcNiFgN+QErpkTMWhDMc+y/FnEtR+f11rqzhpodI/+eh+ZsUBPHGjK45QcwD8SoLYz/UkzTuFOQMFImnuOHfScXZgJBmEEY9gpohVjZ4NcF/Q+nTZJzfjKWl9rN9MgwcAC8zvqt/bZQ/zBdPeGnjgT//jAAFkg10qt7DKacuQjoJA/kgl/PFIsCu9GKG/Bii+MW/LMXOonLvHFkR3lXD9K1LS4dwTOnSY1z2yVrO8YXyu516Uoj91DgGO1AKivsB9/vFeqPSWAiCMKaO0tOHcj+s+vUdDud6xLxQare7b/lvNaFKRHIsCXxBLDacYnRv8NjUWIPFcqLUrdlElsQvdV/vdchwM6Ig+QV0uzCp/I2qqFYMbs1UYSFICkxur4p5HkgKERNFygxKnQHHGYejx5A7OfsxvyMYKpa4FnkV1llwxowtEeVmwIH5lVLwNvc3AJF+rSMwWkX0p0hI9AipuMAK6TmOVZZOPe5xhKScQ6E1g5IARYjDs0B9RB0GUJs8rRy+RLsKtzhhV1FgbxCVB2dtA3oJyiN1Ore+2FSAoPuyP//////////AAA=",
            msg_hex: "0a102d4b4fca49750d433fb5ae2c226dcc56100a189856220431393637320a3133393438313230343642147630342e31302e30332d6d6c2d616e64726f696448808cd04052080000000000000000609ec79fd50c6a148485821b954d450f904854a0d008023cd2415a017206b99a120f18a87a0e080610bee15418bee15428bee15488019ec79fd50ca201046e6f6e65a801f004ba01cf0208940332137630342e31302e30332e30342d627567666978628d0208021a04313936372a08216e6f74736574213208216e6f747365742138fd887a40fd887a48fd887a50fd887a5a08216e6f74736574216208216e6f74736574216a08216e6f747365742170fd887a7a08216e6f74736574218501f02374c98d01f02374c99501f02374c99d01f02374c9a501f02374c9ad01f02374c9b20108216e6f7473657421b801fd887ac001fd887ac801fd887ad801fd887ae001c6e3c4fef962e801fd887af20108216e6f7473657421fa0108216e6f7473657421820208216e6f74736574218a0208216e6f7473657421920208216e6f74736574219a0208216e6f7473657421a20208216e6f7473657421aa0208216e6f7473657421b002fd887ac002e6d0abfef9626a007208216e6f7473657421880180a4e8039001b681cd970a9801bec79fd50ca001b681cdd70ec201c7017b22636d72223a2c22636d7232223a2c22756e5f68223a2c2276706e223a2c22737473223a2c226b64223a2c22666b64223a2c227064223a2c226c70223a22327c3532303833303931333039347c3532313234333939313433317c323134313234333836353837357c363731323132343634222c22666c223a22307c307c333438373932303537367c333232383638393837317c323234313335353231367c307c307c307c307c353236343536353433222c2264796e223a22222c22646f223a2c22746b223a7d",
            f13_hex: "8485821b954d450f904854a0d008023cd2415a01",
        },
        Sample {
            ts: 1700000307,
            rand: [10866, 21778, 8295, 6546],
            ladon_mask: 0x551fa540,
            gorgon_rnd: [208, 106],
            argus: "M/JTZQ==",
            gorgon: "8404d06a00004f60e14f4049d6a82388f0af9a929fb557b9cc7e",
            helios: "cioAAGBPAM8zh+L/w9AF2FIR1aznUuddQ8J0aB4gf5TLdtBB",
            ladon: "ACCGcA==",
            medusa: "NvJTZR65HK96h14mDEf9SRGfnzNnIAABAZmyEQAEAWgOGKWf+rY4qzVxPLZq+meW0qxKjamBl8zkP1vdt6DlKhD3mUaU0Seu5psd66vXOgKPtgZnOChe/vIT7UOabZ57p98RVdhlO5meetaEJ2FGm9CscRYhf+jHd3+NVwUYk5Nv1dtE6DYn6sT7Bd4XQx9iERwja5xJUGZyKHujIgmqFEtMkISYYw9BhZow276uZojvAjCjXTO2rz+FXI2mFjLztnGnTNQHFe9CqQLDabAR26o1w+9DTnDGxbhovaAqYsfKzJDoYtGEKGhLXFxLa8ItjlG+ZFQPShYwJUqyJlr66GbrQW0g2u/MWKTyfRIHR4lSDtdjPX5yVO56QyDxVW+pORjvJHFA2MRhOg+ZeiqL3yki/t/TZtFBaj2jtS4CjAJZHilulbGU0GYBCKESPvxI4XBG1wopRXIuwvjv/7RlNVVBxQuywJvea5NhBwIwFdFDj7pjFDIae6mOaMgDAXVvsI55bM5TBFE6qmn/qaAjYkEIJO6EVifG3KJAEHdQoInL3KPcnoEQR/cKJ2Iewa7tYWu+Lu8bYKUzhVldrNj+CBsK2uYsKxKjcmehccUgK9Okj8nSThp+GPXVw87DNH0NJFc3axa8cTZ974W9EeZ/UfxyWeGvvr1Jdmc4eaLje8EZnTqbCb3OOy80be/0fjQOvWx77K5avYfPHqOJJbNjnrXj5foBOUMBcfugqCu2cgTHfv0r3m3gEEX18MGAqMWC169//HsVlKzYrZWY9wCotNwWUhVTpNRP2b4bi27II1BYPE8jETdj9o8kuq9yqBLpKIfxmhTC/Da8zu8Yhb6E3yRr6UsFokBR8EmrT+qAzvpWRT6ED/YmTCUaQyoF042aZER4pLPi7Jw+gWJKdWC2O/aoP0Dg/x+Wgl12YY1/KaCqMRGjOp2TiHh0vwmlg8H0scJ1//////////8AAA==",
            msg_hex: "0a102d4b4fca49750d433fb5ae2c226dcc56100a18a4d402220431393637320a3133393438313230343642147630342e31302e30332d6d6c2d616e64726f696448808cd0405208000000000000000060e6c89fd50c6a142a59ca78c521082c34b496b80ae593814bceb6f07206b99a120f18a87a0e080810bee15418bee15428bee1548801e6c89fd50ca201046e6f6e65a801f004ba01cf0208dc0432137630342e31302e30332e30342d627567666978628d0208021a04313936372a08216e6f74736574213208216e6f747365742138fd887a40fd887a48fd887a50fd887a5a08216e6f74736574216208216e6f74736574216a08216e6f747365742170fd887a7a08216e6f74736574218501f02374c98d01f02374c99501f02374c99d01f02374c9a501f02374c9ad01f02374c9b20108216e6f7473657421b801fd887ac001fd887ac801fd887ad801fd887ae00186fed0fef962e801fd887af20108216e6f7473657421fa0108216e6f7473657421820208216e6f74736574218a0208216e6f7473657421920208216e6f74736574219a0208216e6f7473657421a20208216e6f7473657421aa0208216e6f7473657421b002fd887ac002e6d0abfef9626a007208216e6f7473657421880180a4e8039001ce8ecd970a9801c6c89fd50ca001ce8ecdd70ec201c5017b22636d72223a2c22636d7232223a2c22756e5f68223a2c2276706e223a2c22737473223a2c226b64223a2c22666b64223a2c227064223a2c226c70223a22327c3532303833303931333039347c3532303832383834393434387c323134313234333836353837357c363731323433393336222c22666c223a22307c307c333438373932303537367c333232383638393837317c323234313335353231367c307c307c307c307c32313331353638222c2264796e223a22222c22646f223a2c22746b223a7d",
            f13_hex: "2a59ca78c521082c34b496b80ae593814bceb6f0",
        },
    ];

    fn entropy(sample: &Sample, call: u64) -> Entropy {
        Entropy {
            helios_rand: sample.rand[0],
            message: sample.rand[1],
            nonce: sample.rand[2],
            packed: sample.rand[3],
            gorgon_rnd: sample.gorgon_rnd,
            ladon_mask: sample.ladon_mask,
            call,
            argus_rand: 0,
            ladon_random: [0; 4],
        }
    }

    #[test]
    fn golden_samples_reproduce_five_headers_byte_for_byte() {
        for (index, sample) in SAMPLES.iter().enumerate() {
            let headers = generate_at(
                QUERY,
                None,
                "",
                &HeaderOpts::default(),
                sample.ts,
                1967,
                entropy(sample, index as u64 + 1),
                sample.ts * 1000,
            );
            let get = |name: &str| {
                headers
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or("")
            };
            assert_eq!(get("x-khronos"), sample.ts.to_string(), "s{index} khronos");
            assert_eq!(get("x-argus"), sample.argus, "s{index} argus");
            assert_eq!(get("x-gorgon"), sample.gorgon, "s{index} gorgon");
            assert_eq!(get("x-helios"), sample.helios, "s{index} helios");
            assert_eq!(get("x-ladon"), sample.ladon, "s{index} ladon");
            // Medusa differs: our message carries the real device
            // profile where the emulation had empty sentinels, so the
            // envelope is pinned separately below with the sample
            // message itself.
            assert!(!get("x-medusa").is_empty(), "s{index} medusa present");
        }
    }

    #[test]
    fn golden_sample_messages_reproduce_medusa_byte_for_byte() {
        for (index, sample) in SAMPLES.iter().enumerate() {
            let query_hash = super::super::sm3::sm3_hash(QUERY.as_bytes());
            // query_hash is sm3(query): field 14 of every sample is its
            // first six bytes (b99a120f18a8 for this query).
            assert_eq!(hex::encode(&query_hash[..6]), "b99a120f18a8");
            // Field 13: s0/s2 are branch 12, so the full 20 bytes
            // reproduce; s1 (branch 2) / s3 (branch 11) keep a wrong
            // head (parameters unrecovered) but the common tail now
            // matches. Pin both states; production polling avoids
            // the unrecovered branches entirely.
            let computed = f13(&query_hash, &[0; 16], sample.ts as u32);
            if index % 2 == 0 {
                assert_eq!(hex::encode(computed), sample.f13_hex, "s{index} f13");
            } else {
                assert_ne!(
                    hex::encode(&computed[..16]),
                    &sample.f13_hex[..32],
                    "s{index} f13 head still unrecovered"
                );
                // The tail function itself is exact: applied to the
                // sample's own head it reproduces the sample tail
                // (our computed tail differs only because it is
                // derived from the wrong head).
                let sample_head: [u8; 16] = hex::decode(&sample.f13_hex[..32])
                    .expect("sample head hex")
                    .try_into()
                    .expect("head is 16 bytes");
                assert_eq!(
                    hex::encode(f13_tail(&sample_head)),
                    &sample.f13_hex[32..],
                    "s{index} f13 tail"
                );
            }
            let f13: [u8; 20] = hex::decode(sample.f13_hex)
                .expect("sample f13 hex")
                .try_into()
                .expect("f13 is 20 bytes");
            let msg = hex::decode(sample.msg_hex).expect("sample msg hex");
            let medusa = medusa_envelope(
                &SIGN_KEY,
                MARKER,
                sample.rand[2],
                sample.rand[3],
                &query_hash,
                &f13,
                sample.ts as u32,
                &msg,
            )
            .expect("envelope");
            assert_eq!(medusa, sample.medusa, "s{index} medusa");
        }
    }

    // Native f13 samples for all 16 branches (fanqie-apk
    // work/f13_native_samples.json): same QUERY, zero body, ts swept
    // until each branch appeared once.
    const F13_SAMPLES: [(u32, i64, &str); 16] = [
        (0, 1700000015, "1eec5f1038dc5c69cf4bcc0f20ee5b3090891fa2"),
        (1, 1700000002, "3449c28e7245f9fb12c1c4c6a118bd5dd8b1f0de"),
        (2, 1700000021, "8cfe8578432029e96cb5c52411b0c9fbda6af959"),
        (3, 1700000024, "fda3eab082e78b9b5104960340fadfd9cae2dfdf"),
        (4, 1700000012, "59e1480c94544f54edc856916a6e2a875abcd8b1"),
        (5, 1700000001, "39a3f9263b3751b9ac4e0f04a9d6f9a383c1bdf4"),
        (6, 1700000022, "0bcef795868ca125ce2670cc04efff719234efc1"),
        (7, 1700000013, "6be6038bb5b432b357d080c32d1e733c0023500b"),
        (8, 1700000018, "674363e8c7786efa1d97c54b9e8a58d55b847896"),
        (9, 1700000009, "5fd7fea94961e6efa69bbf00e063f4e741abfb12"),
        (10, 1700000030, "173b9c8f1071de88379d8e015d310f01493eb852"),
        (11, 1700000019, "7a0d22ba3f91612564c8baa2afbc68a189e04964"),
        (12, 1700000007, "9c8f231d7f5ee8734ed05db2f2024a0d88166e9a"),
        (13, 1700000010, "51ecde3d0c48dabd1dfc9eca3798b79bd322bdb0"),
        (14, 1700000039, "1cf0c082496cebd0ed03e66a02f64cbbcb5e0166"),
        (15, 1700000016, "632d13d515959a884287b42bce94780049cabce9"),
    ];

    #[test]
    fn f13_tail_matches_all_sixteen_native_branches() {
        let query_hash = super::super::sm3::sm3_hash(QUERY.as_bytes());
        for (branch, ts, f13_hex) in F13_SAMPLES {
            assert_eq!(
                branch_iv(&query_hash, &[0; 16], ts as u32) & 15,
                branch,
                "branch {branch} selector"
            );
            let sample: [u8; 20] = hex::decode(f13_hex)
                .expect("sample f13 hex")
                .try_into()
                .expect("f13 is 20 bytes");
            let head: [u8; 16] = sample[..16].try_into().expect("head");
            assert_eq!(
                hex::encode(f13_tail(&head)),
                &f13_hex[32..],
                "branch {branch} tail"
            );
            // Branches 5 and 12 reproduce in full; the rest keep a
            // wrong head until their VM parameters are recovered.
            let computed = f13(&query_hash, &[0; 16], ts as u32);
            if matches!(branch, 5 | 12) {
                assert_eq!(hex::encode(computed), f13_hex, "branch {branch} full f13");
            } else {
                assert_ne!(
                    hex::encode(&computed[..16]),
                    &f13_hex[..32],
                    "branch {branch} head still unrecovered"
                );
            }
        }
    }

    #[test]
    fn poll_ts_lands_on_a_recovered_branch_with_minimal_offset() {
        let query_hash = super::super::sm3::sm3_hash(QUERY.as_bytes());
        for (body, digest) in [(None, [0; 16]), (Some(&b"{}"[..]), md5_bytes(b"{}"))] {
            for ts in 1_700_000_000..1_700_000_200i64 {
                let picked = poll_ts(QUERY, body, ts);
                assert!((picked - ts).abs() <= 16, "offset bound at {ts}");
                let branch = branch_iv(&query_hash, &digest, picked as u32) & 15;
                assert!(
                    matches!(branch, 5 | 12),
                    "ts {ts} -> {picked} branch {branch}"
                );
                // Minimal: no strictly nearer candidate (in the
                // 0, +1, -1, ... search order) is acceptable.
                let order: Vec<i64> = std::iter::once(0)
                    .chain((1..=16i64).flat_map(|offset| [offset, -offset]))
                    .collect();
                let picked_at = order
                    .iter()
                    .position(|offset| ts + offset == picked)
                    .expect("picked within search order");
                for offset in &order[..picked_at] {
                    let nearer = branch_iv(&query_hash, &digest, (ts + offset) as u32) & 15;
                    assert!(
                        !matches!(nearer, 5 | 12),
                        "ts {ts} nearer {offset} branch {nearer}"
                    );
                }
            }
        }
    }

    #[test]
    fn medusa_message_carries_the_real_device_profile() {
        // Structural assertions on our own message: parse the proto
        // back and check the identity fields came from the query, not
        // from the emulation's empty sentinels.
        let query = "aid=1967&device_id=dev-1&iid=iid-2&cdid=cdid-3\
                     &version_name=7.2.4.32&device_type=25053RT47C\
                     &device_brand=Redmi&os_version=16&os_api=36\
                     &channel=xiaomi_1967_64";
        let entropy = Entropy {
            helios_rand: 1,
            message: 42,
            nonce: 3,
            packed: 4,
            gorgon_rnd: [5, 6],
            ladon_mask: 0,
            call: 7,
            argus_rand: 0,
            ladon_random: [0; 4],
        };
        let (message, query_hash, _f13) = medusa_message(
            query,
            &md5_bytes(&[]),
            1_700_000_007,
            1967,
            &entropy,
            1_700_000_007_000,
        );
        let fields = parse_fields(&message);
        let text = |tag: u32| {
            fields
                .iter()
                .find(|(t, _)| *t == tag)
                .and_then(|(_, v)| v.as_text())
                .unwrap_or_default()
        };
        assert_eq!(text(4), "1967");
        assert_eq!(text(5), "dev-1");
        assert_eq!(text(6), "1394812046");
        assert_eq!(text(7), "7.2.4.32");
        assert_eq!(text(8), "v04.10.03-ml-android");
        assert_eq!(text(20), "none");
        let varint = |tag: u32| {
            fields
                .iter()
                .find(|(t, _)| *t == tag)
                .and_then(|(_, v)| match v {
                    Parsed::Varint(value) => Some(*value),
                    Parsed::Bytes(_) => None,
                })
        };
        // Sint fields are zigzag on the wire: f2=5, f21=312.
        assert_eq!(varint(2), Some(10));
        assert_eq!(varint(21), Some(624));
        let f14 = fields
            .iter()
            .find(|(t, _)| *t == 14)
            .and_then(|(_, v)| v.as_bytes())
            .expect("f14");
        assert_eq!(f14, &query_hash[..6]);
        let env = fields
            .iter()
            .find(|(t, _)| *t == 23)
            .and_then(|(_, v)| v.as_bytes())
            .expect("environment");
        let env_fields = parse_fields(env);
        let device = env_fields
            .iter()
            .find(|(t, _)| *t == 12)
            .and_then(|(_, v)| v.as_bytes())
            .expect("device");
        let device_fields = parse_fields(device);
        let device_text = |tag: u32| {
            device_fields
                .iter()
                .find(|(t, _)| *t == tag)
                .and_then(|(_, v)| v.as_text())
                .unwrap_or_default()
        };
        assert_eq!(device_text(4), "dev-1");
        assert_eq!(device_text(5), "iid-2");
        assert_eq!(device_text(6), "cdid-3");
        assert_eq!(device_text(30), "25053RT47C");
        assert_eq!(device_text(31), "Redmi");
        assert!(
            !message.windows(8).any(|w| w == b"!notset!"),
            "no emulation sentinels in production message"
        );
    }

    #[test]
    fn ladon_mask_keeps_the_sample_bit_structure() {
        for _ in 0..64 {
            let mask = random_entropy().ladon_mask;
            // Findings §5.2 constraints, independent of the parity bit.
            assert_eq!(mask >> 31, 0);
            assert_eq!((mask >> 30) & 1, 1);
            assert_eq!((mask >> 29) & 1, 0);
            assert_eq!((mask >> 23) & 1, 0);
            let p = mask & 1;
            assert_eq!(mask & 0xf, if p == 1 { 0xf } else { 0 });
            assert_eq!((mask >> 25) & 1, p);
            assert_eq!((mask >> 27) & 1, p);
            assert_eq!((mask >> 24) & 1, p ^ 1);
            assert_eq!((mask >> 26) & 1, p ^ 1);
            assert_eq!((mask >> 28) & 1, p ^ 1);
        }
    }

    #[test]
    fn registration_samples_reproduce_the_six_headers() {
        // fanqie-apk work/v041003_registration_samples.json (§9.1):
        // registration URLs carrying aid get the business six
        // headers. Argus/gorgon/helios/khronos pin byte-for-byte;
        // ladon is entropy-masked (structure only) and medusa
        // carries our real device profile, so both pin by shape.
        let cases = [
            (
                "_rticket=1700000500123&aid=1967&app_name=novel&device_platform=android&version_code=74732&version_name=7.4.7.32",
                1700000507i64,
                [17631u32, 11313, 19271, 8335],
                [0xf0u8, 0xeb],
                "+/JTZQ==",
                "8404f0eb0000125346764a9b63293d86e5b3a3a7f9681e63a2ad",
                "30QAAPD57UY86bqozSMnEm+IcE+fomSH5Fh1xqmxsUcQ7ROi",
            ),
            (
                "aid=1967&app_name=novelapp&channel=0&device_id=7501234567890&device_platform=android&iid=7509876543210&os_version=0&version_code=6.1.5.32&version_name=6.1.5.32",
                1700000707,
                [5011, 19148, 4886, 2069],
                [0x40, 0x32],
                "w/NTZQ==",
                "840440320000154ecec7e973d28129163406d72e3c7e11086c6a",
                "kxMAABS9Unmb5opQ/StFprg/g9ML4URuD5nphpSdZHynA80Q",
            ),
        ];
        for (query, ts, rand, gorgon_rnd, argus, gorgon, helios) in cases {
            let entropy = Entropy {
                helios_rand: rand[0],
                message: rand[1],
                nonce: rand[2],
                packed: rand[3],
                gorgon_rnd,
                ladon_mask: 0x5500_0000,
                call: 1,
                argus_rand: 0,
                ladon_random: [0; 4],
            };
            let headers = generate_at(
                query,
                None,
                "",
                &HeaderOpts::default(),
                ts,
                1967,
                entropy,
                ts * 1000,
            );
            let get = |name: &str| {
                headers
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or("")
            };
            assert_eq!(get("x-khronos"), ts.to_string());
            assert_eq!(get("x-argus"), argus);
            assert_eq!(get("x-gorgon"), gorgon);
            assert_eq!(get("x-helios"), helios);
            assert_eq!(get("x-ladon").len(), 8);
            assert!(!get("x-medusa").is_empty());
        }
    }

    #[test]
    fn hongguo_profile_uses_8662_constants() {
        // Structural: message license/f21 by version, full-bean
        // argus (long) and long ladon, helios under 646637794.
        for (version, f21_wire) in [("7.1.3.32", 624u64), ("7.4.7.32", 738)] {
            let query = format!(
                "aid=8662&device_id=7501234567890&version_name={version}&channel=update_64"
            );
            let entropy = Entropy {
                helios_rand: 7,
                message: 8,
                nonce: 9,
                packed: 10,
                gorgon_rnd: [1, 2],
                ladon_mask: 0,
                call: 1,
                argus_rand: 11,
                ladon_random: [3, 4, 5, 6],
            };
            let (message, _, _) = medusa_message(
                &query,
                &[0; 16],
                1_700_000_007,
                8662,
                &entropy,
                1_700_000_007_000,
            );
            let fields = parse_fields(&message);
            let text = |tag: u32| {
                fields
                    .iter()
                    .find(|(t, _)| *t == tag)
                    .and_then(|(_, v)| v.as_text())
                    .unwrap_or_default()
            };
            assert_eq!(text(4), "8662");
            assert_eq!(text(6), "646637794");
            let f21 = fields
                .iter()
                .find(|(t, _)| *t == 21)
                .and_then(|(_, v)| match v {
                    Parsed::Varint(value) => Some(*value),
                    Parsed::Bytes(_) => None,
                });
            assert_eq!(f21, Some(f21_wire), "version {version}");

            let headers = generate_at(
                &query,
                Some(b"{}"),
                "99914B932BD37A50B983C5E7C90AE93B",
                &HeaderOpts::default(),
                1_700_000_007,
                8662,
                entropy,
                1_700_000_007_000,
            );
            let get = |name: &str| {
                headers
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or("")
            };
            // Full bean argus / long ladon are far longer than the
            // fanqie 4-byte forms; helios stays the 48-char ladon form.
            assert!(get("x-argus").len() > 100, "argus bean");
            assert!(get("x-ladon").len() > 20, "long ladon");
            assert_eq!(get("x-helios").len(), 48);
            assert!(get("x-gorgon").starts_with("84040102"));
            assert!(!get("x-medusa").is_empty());
            assert_eq!(get("x-ss-stub"), "99914B932BD37A50B983C5E7C90AE93B");
        }
        assert_eq!(app_profile(8662).marker, 0xca);
        assert_eq!(app_profile(1967).marker, 0x99);
    }

    enum Parsed {
        Varint(u64),
        Bytes(Vec<u8>),
    }

    impl Parsed {
        fn as_bytes(&self) -> Option<&[u8]> {
            match self {
                Parsed::Bytes(value) => Some(value),
                Parsed::Varint(_) => None,
            }
        }
        fn as_text(&self) -> Option<String> {
            self.as_bytes()
                .map(|value| String::from_utf8_lossy(value).into_owned())
        }
    }

    fn parse_fields(buf: &[u8]) -> Vec<(u32, Parsed)> {
        fn varint(buf: &[u8], at: &mut usize) -> u64 {
            let mut value = 0u64;
            let mut shift = 0;
            loop {
                let byte = buf[*at];
                *at += 1;
                value |= ((byte & 0x7f) as u64) << shift;
                if byte & 0x80 == 0 {
                    return value;
                }
                shift += 7;
            }
        }
        let mut out = Vec::new();
        let mut at = 0;
        while at < buf.len() {
            let key = varint(buf, &mut at);
            let (tag, wire) = ((key >> 3) as u32, key & 7);
            match wire {
                0 => out.push((tag, Parsed::Varint(varint(buf, &mut at)))),
                2 => {
                    let len = varint(buf, &mut at) as usize;
                    out.push((tag, Parsed::Bytes(buf[at..at + len].to_vec())));
                    at += len;
                }
                5 => {
                    out.push((tag, Parsed::Bytes(buf[at..at + 4].to_vec())));
                    at += 4;
                }
                other => panic!("unexpected wire type {other}"),
            }
        }
        out
    }
}
