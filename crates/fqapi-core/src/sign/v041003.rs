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
//! The profile is the default since 2027-01-01; the legacy signer
//! stays byte-identical as the fallback (`FQ_SIGN_PROFILE=legacy`).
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
    branch_iv, bytes_field, md5_bytes, medusa_envelope, process_started_ms, proto, string_field,
    Field, LICENSE as LICENSE_8662, SIGN_KEY as SIGN_KEY_8662,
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

/// Medusa field 13 (20-byte request fingerprint): native picks one
/// of 16 variants by `branch_iv(...) & 15`. All 16 branches recovered
/// 2027-01-02 (fanqie-apk findings §10): family0 SHA skeleton
/// (0,3,6,9,12,15), family1 Whirlpool-like (1,4,7,10,13), family2
/// MD5 skeleton (2,5,8,11,14), plus the common 4-byte tail. Pure
/// computation for every selector; the former ts polling onto
/// branch 5/12 is retired.
fn f13(query_hash: &[u8; 32], body_md5: &[u8; 16], ts: u32) -> [u8; 20] {
    let sel = branch_iv(query_hash, body_md5, ts) & 15;
    let head: [u8; 16] = match sel {
        0 | 3 | 6 | 9 | 12 | 15 => f13_head_sha(sel, query_hash, body_md5, ts),
        1 | 4 | 7 | 10 | 13 => f13_head_wp(sel, query_hash, body_md5, ts),
        _ => f13_head_md5_all(sel, query_hash, body_md5, ts),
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

const F13_SHA_INIT: [u32; 8] = [
    0x7aba4fc8, 0x67166507, 0x6403fa00, 0x340f512f, 0x3aab4d10, 0xb31d643a, 0xab4fabed, 0x804b3850,
];
const F13_SHA_TT: [u32; 64] = [
    0xebb64faf, 0x07aadcc2, 0xcf3187bf, 0xe01138ff, 0x6d0bfcff, 0x5a30a3be, 0xb41ad638, 0x34180eb8,
    0xf233eb6f, 0xb1a584cc, 0xccc30dc7, 0x47d1db51, 0xd55653de, 0x70a84fa1, 0x57473c12, 0xf76f0288,
    0x2c077f0a, 0xda0dcad0, 0xfbb86f6c, 0xfdc4cf00, 0x688a020d, 0xe676c6a6, 0x8cd6338b, 0x1a3c8d0e,
    0xcce8b06b, 0x6ad0ed0b, 0xa0522717, 0xdc71ac83, 0x2285db71, 0xd5b4dda6, 0x736f8650, 0x6560306c,
    0x617ce2a6, 0xe423417e, 0x0a40e143, 0x544e4032, 0x88dffb2a, 0x716c1ae0, 0x4c467a88, 0x05b23bb3,
    0xe1d0b866, 0xbaa3dcb8, 0xae3374d3, 0xc3381a50, 0x1702f75b, 0xfe6da368, 0xf0b4cf48, 0x4e0ffbb8,
    0x72aad10d, 0x26c53a3d, 0xf2bce0f6, 0xb4557581, 0x4a257fdd, 0x8c3182a2, 0xab0b3b86, 0x3d5dfb14,
    0x4f103634, 0xd37b52d7, 0x444eff16, 0xeb0a33d1, 0x6ca86f6e, 0x00284ba7, 0x08387cfa, 0x5fb37586,
];
const F13_SHA_PAD: [u8; 4] = [0xfa, 0x45, 0x61, 0xd7];
const F13_SHA_PARAMS: [(u32, [usize; 11]); 6] = [
    (15, [100, 4, 0, 2, 5, 6, 1, 3, 0, 7, 7]), // 0
    (13, [96, 0, 5, 7, 2, 1, 3, 6, 5, 4, 2]),  // 3
    (62, [94, 3, 7, 0, 1, 2, 5, 6, 5, 4, 3]),  // 6
    (79, [97, 2, 6, 1, 5, 3, 4, 7, 1, 0, 4]),  // 9
    (66, [96, 1, 3, 4, 0, 6, 2, 5, 0, 7, 7]),  // 12
    (127, [99, 1, 6, 0, 3, 5, 2, 7, 5, 4, 6]), // 15
];
const F13_WP_RC_SRC: [u64; 11] = [
    0x87aeea5dab37cd6b,
    0x7ff48becb4f54087,
    0xb0724c06706bbd5d,
    0x1fe5dfb1143e328d,
    0x1a2331d00af4f1f2,
    0xcaff7131bb1e71ba,
    0x33385e1042752218,
    0xff01ed65d4a441fb,
    0x0adb1ec8828c80e8,
    0x62475d12f4e06fe7,
    0x00bd0b238da4fe72,
];
const F13_WP_T0_1: [u64; 256] = [
    0x62b09db78b10bf57,
    0xe8be474ab3b8ddf9,
    0xbe4ab8e8b3f947dd,
    0x4ae8f9beb3ddb847,
    0x37e2450cbe04d721,
    0xe20c0437be2145d7,
    0xbf8ffc1bdc6799f2,
    0x8f1b67bfdcf2fc99,
    0x33e15e21a578588b,
    0xe1217833a58b5e58,
    0x21338be1a558785e,
    0x33e15821a55e8b78,
    0x9886db601339b998,
    0x866039981398dbb9,
    0x6098988613b939db,
    0x61380abdab9c2673,
    0x42ab5f7aa75d4b6d,
    0xab7a5d42a76d5f4b,
    0x7a426daba74b5d5f,
    0x42ab4b7aa75f6d5d,
    0x235ccda52753224d,
    0x5ca55323274dcd22,
    0xa5234d5c272253cd,
    0x235c22a527cd4d53,
    0x72ff308e4a632f29,
    0xec16b8cbd2afeb4f,
    0x16cbafecd24fb8eb,
    0xcbec4f16d2ebafb8,
    0x45cb4f60bf96a107,
    0xcb609645bf074fa1,
    0x604507cbbfa1964f,
    0x45cba160bf4f0796,
    0x8f95bc543dcbb0cf,
    0x9554cb8f3dcfbcb0,
    0x548fcf953db0cbbc,
    0x8f95b0543dbccfcb,
    0xa138989600ee125a,
    0x3896eea1005a9812,
    0x96a15a380012ee98,
    0xa138129600985aee,
    0x1fe05bf48f6895ae,
    0xe0aef00d2e96c303,
    0xae0d96e02e03f0c3,
    0x0de003ae2ec396f0,
    0x29f68f0df9b81db9,
    0xf60db829f9b98f1d,
    0x0d29b9f6f91db88f,
    0x29f61d0df98fb9b8,
    0x459b196c1d1220bb,
    0x62e3abfd1092a0d6,
    0xe3fd926210d6aba0,
    0xfd62d6e310a092ab,
    0x446ace2ad60a3a7e,
    0x6a2a0a44d67ece3a,
    0x2a447e6ad63a0ace,
    0x446a3a2ad6ce7e0a,
    0xab46b6b80fc7cfc9,
    0x0323dec712db9674,
    0x0911d1396c89bc40,
    0x113989096c40d1bc,
    0xeedc9710b4b1fc27,
    0xdc10b1eeb42797fc,
    0x10ee27dcb4fcb197,
    0xeedcfc10b49727b1,
    0x7b83a88248a41f2f,
    0x8382a47b482fa81f,
    0x827b2f83481fa4a8,
    0x7b831f8248a82fa4,
    0xad90e62c610e085d,
    0xbf8411d6e2f56440,
    0x84d6f5bfe2401164,
    0xd6bf4084e264f511,
    0xfcb185a82d096aaf,
    0xb1a809fc2daf856a,
    0xa8fcafb12d6a0985,
    0xfcb16aa82d85af09,
    0xb48a4f510ef8839a,
    0x84a97b2ef22b252b,
    0xa92e2b84f22b7b25,
    0x2e842ba9f2252b7b,
    0x08c8c8596699db07,
    0x2e75f8066e5ab358,
    0x75065a2e6e58f8b3,
    0x062e58756eb35af8,
    0x0bde5bdb07a20543,
    0xa5728c2083b1707e,
    0x7220b1a5837e8c70,
    0x680d51d6010b9e0f,
    0x56d175c36a7f3e20,
    0xd1c37f566a20753e,
    0xc35620d16a3e7f75,
    0x56d13ec36a75207f,
    0x4efef50ab8072827,
    0xfe0a074eb827f528,
    0x0a4e27feb82807f5,
    0x4efe280ab8f52707,
    0xbcc6a87dab85ed4f,
    0xc67d85bcab4fa8ed,
    0x7dbc4fc6abed85a8,
    0xbcc6ed7daba84f85,
    0x4444847b29b228b1,
    0x447bb24429b18428,
    0x7b44b1442928b284,
    0x4444287b2984b1b2,
    0x2cc67bf1082dcf48,
    0xc6f12d2c08487bcf,
    0xdd2400bdc7e3eb00,
    0x24bde3ddc70000eb,
    0x96d61707041721a6,
    0xd607179604a61721,
    0x0796a6d604211717,
    0x96d621070417a617,
    0xac4d1c16bcac8f70,
    0x4d16acacbc701c8f,
    0xe1a0b2f70cc2bab0,
    0xa0f7c2e10cb0b2ba,
    0xc80b6833d98a8e4c,
    0x0b338ac8d94c688e,
    0x33c84c0bd98e8a68,
    0xc80b8e33d9684c8a,
    0x519e2a06c13ea3a9,
    0x9e063e51c1a92aa3,
    0x0651a99ec1a33e2a,
    0x519ea306c12aa93e,
    0x368de899dc679d72,
    0x8d996736dc72e89d,
    0x9936728ddc9d67e8,
    0x368d9d99dce87267,
    0xa691ae1bca81737f,
    0x911b81a6ca7fae73,
    0x1ba67f91ca7381ae,
    0xa691731bcaae7f81,
    0x03424e35ddf91c38,
    0x4235f903dd384e1c,
    0x35033842dd1cf94e,
    0x03421c35dd4e38f9,
    0xe28832589fedf67d,
    0x8858ede29f7d32f6,
    0x58e27d889ff6ed32,
    0x4cfb50c93129b76c,
    0xa074355bfb202aed,
    0x745b20a0fbed352a,
    0x5ba0ed74fb2a2035,
    0xa0742a5bfb35ed20,
    0xf50fef83479f0a1b,
    0x0f839ff5471bef0a,
    0x7af6c63709169cad,
    0xf637167a09adc69c,
    0x5dbfda7727c00214,
    0xbd63366a316ed3af,
    0x636a6ebd31af36d3,
    0x6abdaf6331d36e36,
    0x734f55cf398e8aad,
    0x4fcf8e7339ad558a,
    0xcf73ad4f398a8e55,
    0xae77c4d33a17e3bb,
    0x1a87d60d8eacf94f,
    0x870dac1a8e4fd6f9,
    0x0d1a4f878ef9acd6,
    0x1a87f90d8ed64fac,
    0x16e2cbd81d6a89a3,
    0xe2d86a161da3cb89,
    0xd816a3e21d896acb,
    0x16e289d81dcba36a,
    0x8adc8647b9a1bf06,
    0xdc47a18ab90686bf,
    0x478a06dcb9bfa186,
    0xcd7d35febf00b92b,
    0xc89f19ca401763c5,
    0x9fca17c840c51963,
    0x75c87cb407e911c5,
    0x10deff68a40ef507,
    0x6494264123e62266,
    0x2be060b864c7ac9b,
    0xe0b8c72b649b60ac,
    0xb82b9be064acc760,
    0x3dccf4f0d416457d,
    0xda12dde5c9177de6,
    0x6e511033d82342b7,
    0xd7749acf67b106a0,
    0x0a1e0526987bc98c,
    0x0fe3e4c08f44450c,
    0xe3c0440f8f0ce445,
    0xc00f0ce38f4544e4,
    0xeb34cf13d6b077a1,
    0x3413b0ebd6a1cf77,
    0x2033827661ada212,
    0x3376ad20611282a2,
    0xff842489fffec4a2,
    0x8489feffffa224c4,
    0x89ffa284ffc4fe24,
    0xff84c489ff24a2fe,
    0x4087705adc218233,
    0x875a2140dc337082,
    0x5a403387dc822170,
    0x4087825adc703321,
    0x569af2071bfb3352,
    0x9a07fb561b52f233,
    0x0756529a1b33fbf2,
    0x569a33071bf252fb,
    0x67c1e4bdbc3f28ef,
    0xc1bd3f67bcefe428,
    0xbd67efc1bc283fe4,
    0x67c128bdbce4ef3f,
    0x60c6bde3a7eba62d,
    0x5cd0ec7b557f46a1,
    0x57f925802592cd1c,
    0xf9809257251c25cd,
    0x63ce99158b88e2f7,
    0xce1588638bf799e2,
    0x1563f7ce8be28899,
    0x63cee2158b99f788,
    0x7aea64a5c5ca3923,
    0xb0e5f9fd19a14549,
    0x14a4f15950e949a0,
    0xa459e91450a0f149,
    0x941171ace10aadb2,
    0x11ac0a94e1b271ad,
    0xac94b211e1ad0a71,
    0x9411adace171b20a,
    0xabc02ccf167852d0,
    0xc0cf78ab16d02c52,
    0xde4a7dca6743d426,
    0x4aca43de67267dd4,
    0x620dc433b55fd753,
    0x0d335f62b553c4d7,
    0x3362530db5d75fc4,
    0x620dd733b5c4535f,
    0x53c972f6c187e912,
    0x6c7dd90bf2f32cc8,
    0x79dcd2261a31679f,
    0xdc2631791a9fd267,
    0xa693ecdef7a9339a,
    0x93dea9a6f79aec33,
    0x290fa9092b159895,
    0x0f0915292b95a998,
    0x68c5665c20b75629,
    0x9bd7cf4913a287f3,
    0x4fcf79fb00ca761f,
    0xee21da105f5f4039,
    0x761e1a1e1511b876,
    0x371118633c5d8f11,
    0xea639741238acf40,
    0x63418aea234097cf,
    0x2be979063801a4ac,
    0x1be40d2f0f1258e1,
    0xaf55b54462bc771a,
    0x323d607d44008410,
    0x6b61e0c7e3446b96,
    0x4ad2dcfe704849cd,
    0x4a66ce59c9f407cf,
    0x1f5fcc4b6d63ad46,
    0x39c43c49e3b66c5b,
    0x2511979cbdd0444d,
    0xa804e3c4e56c321a,
    0x4e7c841b1c5d3eda,
];
const F13_WP_T0_4: [u64; 256] = [
    0x982c67ede204efd5,
    0x3aafd192ec2e777e,
    0x9277ec2eaf3a7ed1,
    0x2e7eaf3a7792d1ec,
    0x27d64185093a1c77,
    0x851c093ad6277741,
    0x3a77d6271c854109,
    0x887b6b17a6d69ba1,
    0x724b2e144dd6a06f,
    0x63e16a000af76614,
    0xd6c6657f9a0803cc,
    0x7f039a08c6d6cc65,
    0x939787088db69a41,
    0xfffc99c4dcbd55ca,
    0xb3c70d516e8826b7,
    0x51266e88c7b3b70d,
    0x7447558c4d3da89d,
    0x16a08beb8b114b93,
    0xaa34888ba8d04547,
    0x2395ed97220acc63,
    0xcb4efb518dffead7,
    0x51ea8dff4ecbd7fb,
    0xffd74ecbea51fb8d,
    0xcbfbea51d7ff8d4e,
    0xbee0378aa2a487a5,
    0x8a87a2a4e0bea537,
    0xa4a5e0be878a37a2,
    0xbe37878aa5a4a2e0,
    0xaf35b4761c926bb3,
    0x1dd8a2a5b2251610,
    0xa516b225d81d10a2,
    0x2510d81d16a5a2b2,
    0x660b6e9b1cef9227,
    0x9b921cef0b66276e,
    0xef270b66929b6e1c,
    0x666e929b27ef1c0b,
    0x04dfb37b222a6f99,
    0x7b6f222adf0499b3,
    0x2a99df046f7bb322,
    0x04b36f7b992a22df,
    0xfa0a036cd52b1cc2,
    0x6c1cd52b0afac203,
    0x0cac6cf172f71f3a,
    0xf11f72f7ac0c3a6c,
    0x5c28ab6f91850dbc,
    0x6f0d9185285cbcab,
    0x85bc285c0d6fab91,
    0x5cab0d6fbc859128,
    0x67b147ba06bb3e47,
    0xba3e06bbb1674747,
    0xbb47b1673eba4706,
    0x67473eba47bb06b1,
    0xa9debfd341cd8640,
    0xd38641cddea940bf,
    0xcd40dea986d3bf41,
    0xa9bf86d340cd41de,
    0xd90a7111b92b6328,
    0x1163b92b0ad92871,
    0x2b280ad9631171b9,
    0xd9716311282bb90a,
    0xf4ea4ef146b132ff,
    0xf13246b1eaf4ff4e,
    0xb1ffeaf432f14e46,
    0xf44e32f1ffb146ea,
    0xfc96523079a0dea6,
    0x30de79a096fca652,
    0x99399f09f52b1b49,
    0x091bf52b3999499f,
    0x2d6a61c125cab2cc,
    0xc1b225ca6a2dcc61,
    0xcacc6a2db2c16125,
    0x2d61b2c1ccca256a,
    0x3c8c2e25bcda57ae,
    0x2557bcda8c3cae2e,
    0xdaae8c3c57252ebc,
    0x3c2e5725aedabc8c,
    0xce0fe2ecbb7e50e0,
    0xec50bb7e0fcee0e2,
    0x50b72a608a506e61,
    0xceb436dc6dfeed16,
    0xf1efdcd1fb731018,
    0x7f9cc724cadfa4f9,
    0x987e9d71b11e4b06,
    0x8460888737079fa4,
    0x4b6b9eb46a492fca,
    0x10d69ba6b79a31ed,
    0xa631b79ad610ed9b,
    0x062af2daee026246,
    0x4179cfe77ac7aa40,
    0xe7aa7ac7794140cf,
    0xc7407941aae7cf7a,
    0x41cfaae740c77a79,
    0x03fd89b7c96c3d4d,
    0xb73dc96cfd034d89,
    0x6c4dfd033db789c9,
    0x03893db74d6cc9fd,
    0xbd8e5a02fe0c28b5,
    0x0228fe0c8ebdb55a,
    0x0cb58ebd28025afe,
    0xbd5a2802b50cfe8e,
    0xe9a7b1e810a60d81,
    0xe80d10a6a7e981b1,
    0xa681a7e90de8b110,
    0xe9b10de881a610a7,
    0xac79e1e2937d5dec,
    0xe25d937d79acece1,
    0xf351ccf6e06cbb91,
    0xf6bbe06c51f391cc,
    0x808d350006740912,
    0xece0b7796501b425,
    0x691268805db60db5,
    0x800d5db61269b568,
    0x138fc8f4a6385f38,
    0xe6361350e6015048,
    0x5050e60136e64813,
    0x014836e6505013e6,
    0x8b4cdcd33c1d1de3,
    0xd31d3c1d4c8be3dc,
    0x1de34c8b1dd3dc3c,
    0x8bdc1dd3e31d3c4c,
    0x08988f48a6dcf43a,
    0x48f4a6dc98083a8f,
    0xdc3a9808f4488fa6,
    0x088ff4483adca698,
    0x051afc1b0791cccf,
    0x1bcc07911a05cffc,
    0x91cf1a05cc1bfc07,
    0x05fccc1bcf91071a,
    0x5b628d642f2606f3,
    0x64062f26625bf38d,
    0x26f3625b06648d2f,
    0x5b8d0664f3262f62,
    0xd17a4109b909d722,
    0x09d7b9097ad12241,
    0x09227ad1d70941b9,
    0xd141d7092209b97a,
    0xe5c972b346ff2d5d,
    0xb32d46ffc9e55d72,
    0xff5dc9e52db37246,
    0xec08fc911c2e3c88,
    0x3a9ee009ce22f69a,
    0x09f6ce229e3a9ae0,
    0x229a9e3af609e0ce,
    0x3ae0f6099a22ce9e,
    0x915d8052f187ff2a,
    0xebf626a5061c2ce4,
    0xa52c061cf6ebe426,
    0x1ce4f6eb2ca52606,
    0x3ea576dafbd3b4d4,
    0xdab4fbd3a53ed476,
    0xd3d4a53eb4da76fb,
    0x3e76b4dad4d3fba5,
    0xb6b01ff3a391812f,
    0x7e87c76296994d39,
    0x624d9699877e39c7,
    0x9939877e4d62c796,
    0xb2e3b4fa3d0c7a88,
    0xfa7a3d0ce3b288b4,
    0x0c88e3b27afab43d,
    0xb2b47afa880c3de3,
    0x0bb5c9c25a9e0d59,
    0xc20d5a9eb50b59c9,
    0x9e59b50b0dc2c95a,
    0x0bc90dc2599e5ab5,
    0xdfa647c5d6455d99,
    0xc55dd645a6df9947,
    0x4599a6df5dc547d6,
    0xdf475dc59945d6a6,
    0x86d895e2dd64e927,
    0xe2e9dd64d8862795,
    0x6427d886e9e295dd,
    0x590cae3d8123180e,
    0x181ee79a12668e94,
    0x9a8e12661e1894e7,
    0x66941e188e9ae712,
    0x18e78e9a9466121e,
    0xc427a789389404cd,
    0x5f41650d2c0dc065,
    0x0dc02c0d415f6565,
    0x0d65415fc00d652c,
    0x477603c297dd471d,
    0x4cdd70cfecc90f65,
    0xcf0fecc9dd4c6570,
    0xc965dd4c0fcf70ec,
    0xec24674f018da8e1,
    0x4fa8018d24ece167,
    0x8de124eca84f6701,
    0x34f24a92856426fb,
    0xf0d9f508d73e423c,
    0x0842d73ed9f03cf5,
    0x3e3cd9f04208f5d7,
    0xf0f542083c3ed7d9,
    0x4af488d872cebf0d,
    0xd8bf72cef44a0d88,
    0xce0df44abfd88872,
    0x4a88bfd80dce72f4,
    0xf5fcc68fab47f150,
    0x8ff1ab47fcf550c6,
    0x4750fcf5f18fc6ab,
    0xf5c6f18f5047abfc,
    0x264ba02b41e138cb,
    0x2b3841e14b26cba0,
    0xe1cb4b26382ba041,
    0x26a0382bcbe1414b,
    0x9d1a04f5f7e0a400,
    0x5539ede4ef6ae0a0,
    0xe4e0ef6a3955a0ed,
    0x6aa03955e0e4edef,
    0x9a44012aba7e1bd2,
    0x613d8255e4dbf939,
    0x55f9e4db3d613982,
    0xdb393d61f95582e4,
    0xeefa5a4a58b89dbc,
    0x4a9d58b8faeebc5a,
    0x5818fac83d727193,
    0xc8713d72185893fa,
    0xe8405ac51bc4b7af,
    0xc5b71bc440e8af5a,
    0xc4af40e8b7c55a1b,
    0xe85ab7c5afc41b40,
    0x606c4d6877d3e19e,
    0x68e177d36c609e4d,
    0x6b03d0bbd8552c8e,
    0xbb2cd855036b8ed0,
    0x86566ea8a7bd810b,
    0xa881a7bd56860b6e,
    0xbd0b568681a86ea7,
    0x866e81a80bbda756,
    0x360ac07969dfe977,
    0x2812e48ee0bb888e,
    0x8e88e0bb12288ee4,
    0xbb8e1228888ee4e0,
    0xf1741f07bb1bae59,
    0x07aebb1b74f1591f,
    0x1b5974f1ae071fbb,
    0xf11fae07591bbb74,
    0x0524f007aecdf9b8,
    0x1808dad223bea35e,
    0xf7b3fba31ebdfc68,
    0xbeeabb1f01527e49,
    0xaf25866ead8b3984,
    0xd52b8505c1879662,
    0xbee2dade5f24cc82,
    0x7cd18786470ca7cc,
    0x06f9abcdd2d6a3b1,
    0xea759353f03caddc,
    0xfc98444a6978b720,
    0xbdd17d0ad3d23409,
    0xf69636864bb84f11,
    0x92029d18f97e6a5d,
    0xd380a8858fc3b710,
    0xa300703f1917cc15,
    0x5e9bc8db18b4bc84,
    0x505793a5d0cdf08f,
    0x8be49d1bf73f07e8,
    0x89ebd9489a13c4fa,
];
const F13_WP_T0_7: [u64; 256] = [
    0x1385ecbd5c80fdba,
    0x47f53a529dc5eecf,
    0x529d47c5f5cf3aee,
    0xc5f552cf9dee473a,
    0x3227b9a88c94f830,
    0xa88c32942730b9f8,
    0x9427a8308cf832b9,
    0x308c94f827b9a832,
    0x4a9270f84573c8b9,
    0xf8454a7392b970c8,
    0x7392f8b945c84a70,
    0xb94573c89270f84a,
    0xbe1258bc76c8e31a,
    0x734c508fe7200a7e,
    0x8fe773204c7e500a,
    0x204c8f7ee70a7350,
    0xa39012f71aaf5d18,
    0x843aefd1c0126111,
    0xd1c084123a11ef61,
    0xea1d68b9f2f5a347,
    0xb9f134c7f9d22c9b,
    0xd65a29c006819b71,
    0xc006d6815a71299b,
    0x815ac071069bd629,
    0x01bb535b281866d6,
    0x5b280118bbd65366,
    0x5f81094b6fa3f49c,
    0x4b6f5fa3819c09f4,
    0x9f9aa57018e2ea7b,
    0x70189fe29a7ba5ea,
    0xe29a707b18ea9fa5,
    0x7b18e2ea9aa5709f,
    0x4d57e37df040523e,
    0x7df04d40573ee352,
    0x40577d3ef0524de3,
    0x3ef0405257e37d4d,
    0x818d262e5cf7b6d0,
    0x2e5c81f78dd026b6,
    0xf78d2ed05cb68126,
    0xd05cf7b68d262e81,
    0x1823de4bbacafa21,
    0x5399c68199eb24db,
    0xd67a2ea6d98cbb1a,
    0x982996de2df953f6,
    0x3e2012949b9331a4,
    0x949b3e9320a41231,
    0x932094a49b313e12,
    0xa49b93312012943e,
    0xabe265627f4bb12d,
    0x782c328d63b48e95,
    0x8d6378b42c95328e,
    0xb42c8d95638e7832,
    0x7837a8db7dee614d,
    0x215ca8b2c0fb2547,
    0xb2c021fb5c47a825,
    0xfb5cb247c02521a8,
    0xc226aa0d9a937e31,
    0x0d9ac2932631aa7e,
    0x93260d319a7ec2aa,
    0xefd129b4dc8bdd9e,
    0xab01201b99edd780,
    0x1b99abed018020d7,
    0xed011b8099d7ab20,
    0x8099edd701201bab,
    0x03234671b1998aaa,
    0x71b1039923aa468a,
    0x992371aab18a0346,
    0xaab1998a23467103,
    0xb756c3f479312fac,
    0xf479b73156acc32f,
    0xbc00f45e8d5600f2,
    0x5e8dbc5600f2f400,
    0xb8779fdcb895f990,
    0x2e4cc12246c6333a,
    0x1369826cfda34b10,
    0x6cfd13a36910824b,
    0xe2870b65eb054213,
    0x65ebe20587130b42,
    0xf8242e03c50e2329,
    0x03370c0e9829da7d,
    0x57100941601d4762,
    0x4160571d10620947,
    0x1d10416260475709,
    0x62601d4710094157,
    0x5cdc60b9424fa559,
    0x4a5b59f31905bcc5,
    0xf3194a055bc559bc,
    0xfccbad48a5ea4aab,
    0x2206be6b521cd27d,
    0x6b52221c067dbed2,
    0x1c066b7d52d222be,
    0x7d521cd206be6b22,
    0xff44308b2826f54a,
    0x8b28ff26444a30f5,
    0xac47a80c594466ba,
    0x0c59ac4447baa866,
    0x80b07097b9a164f8,
    0x97b980a1b0f87064,
    0xa1b097f8b9648070,
    0xf8b9a164b0709780,
    0x62ac2500c158e322,
    0x00c16258ac2225e3,
    0x58ac0022c1e36225,
    0x22c158e3ac250062,
    0x4ff6b847b0ffcced,
    0x47b04ffff6edb8cc,
    0xfff647edb0cc4fb8,
    0xedb0ffccf6b8474f,
    0xde642e0d90de9aab,
    0x0d90dede64ab2e9a,
    0xde640dab909ade2e,
    0xab90de9a642e0dde,
    0xc983e5cd9646d3ab,
    0xcd96c94683abe5d3,
    0x4683cdab96d3c9e5,
    0x4e458f5066285b8f,
    0x90903a50806f3664,
    0x5080906f90643a36,
    0x373c724163543c1f,
    0x416337543c1f723c,
    0xd92975cbd960841a,
    0xcbd9d960291a7584,
    0x6029cb1ad984d975,
    0x1ad960842975cbd9,
    0x9ee90d97014c38f7,
    0x97019e4ce9f70d38,
    0x4ce997f701389e0d,
    0xf7014c38e90d979e,
    0xab5125f38823e813,
    0xf388ab23511325e8,
    0x2351f31388e8ab25,
    0x138823e85125f3ab,
    0x227921658e87cc2d,
    0x658e2287792d21cc,
    0xe2f7e2e1a3dfaa02,
    0xe1a3e2dff702e2aa,
    0x315757d7238f55ff,
    0xd723318f57ff5755,
    0x8f57d7ff23553157,
    0x7f4780640f315866,
    0x8062f6a9b2729c4a,
    0xa9b28072624af69c,
    0x7262a94ab29c80f6,
    0x4ab2729c62f6a980,
    0x627533054fbe1082,
    0x054f62be75823310,
    0xbe7505824f106233,
    0xa1a7ef3586982633,
    0xa5bcdf9d4e8fab3b,
    0x9d4ea58fbc3bdfab,
    0x8fbc9d3b4eaba5df,
    0x3b4e8fabbcdf9da5,
    0x9ebd9fe9546e55bb,
    0xcadbcb915c187d8a,
    0x915cca18db8acb7d,
    0x18db918a5c7dcacb,
    0x0dc03f60ec982695,
    0x60ec0d98c0953f26,
    0x98c06095ec260d3f,
    0x95ec9826c03f600d,
    0xe843e9aabbbd03ae,
    0xaabbe8bd43aee903,
    0xbd43aaaebb03e8e9,
    0xaebbbd0343e9aae8,
    0x0c3d31da68cf883c,
    0xda680ccf3d3c3188,
    0xcf3dda3c68880c31,
    0x3c68cf883d31da0c,
    0xa1c40aa34bd99c07,
    0xa00848732cba4936,
    0x732ca0ba08364849,
    0xba0873362c49a048,
    0x271a666387c4ace8,
    0x638727c41ae866ac,
    0xc41a63e887ac2766,
    0xe887c4ac1a666327,
    0xad5a6556566ae3b2,
    0x5656ad6a5ab265e3,
    0x6a5a56b256e3ad65,
    0xb2566ae35a6556ad,
    0x6e9bc949ebbbfedf,
    0x49eb6ebb9bdfc9fe,
    0xbb9b49dfebfe6ec9,
    0xdfebbbfe9bc9496e,
    0xaad0a4286604df29,
    0x93fde3db3bd7ca16,
    0xdb3b93d7fd16e3ca,
    0xd7fddb163bca93e3,
    0xb6dd638a864e3faf,
    0x8a86b64eddaf633f,
    0x4edd8aaf863fb663,
    0xaf864e3fdd638ab6,
    0x7d6f8ab8207ac94b,
    0xb8207d7a6f4b8ac9,
    0x7a6fb84b20c97d8a,
    0x4b207ac96f8ab87d,
    0x26392ae324e28a76,
    0xe32426e239762a8a,
    0xe239e376248a262a,
    0x7624e28a392ae326,
    0xfa57b697595b7898,
    0x9759fa5b5798b678,
    0x5b5797985978fab6,
    0x7b7db9f221fdb780,
    0x62c8a9486a40d138,
    0x486a6240c838a9d1,
    0x40c848386ad162a9,
    0x386a40d1c8a94862,
    0x4f8d9d761d913327,
    0x761d4f918d279d33,
    0x918d76271d334f9d,
    0x6f25fbe2ef343e25,
    0xcc3bf744ed241e02,
    0x44edcc243b02f71e,
    0x243b4402ed1eccf7,
    0x423c1c65464eb6ed,
    0x023e1274a5d81280,
    0x74a502d83e801212,
    0xd83e7480a5120212,
    0x80a5d8123e127402,
    0x55cdf39ef762075b,
    0x9ef75562cd5bf307,
    0x62cd9e5bf70755f3,
    0x5bf76207cdf39e55,
    0x39f78b3e61556a06,
    0x3e613955f7068b6a,
    0x55f73e06616a398b,
    0x0661556af78b3e39,
    0xb77ce48ecf958b9e,
    0x8ecfb7957c9ee48b,
    0x957c8e9ecf8bb7e4,
    0x7a415a3ce9981053,
    0x93da42d5883943f8,
    0xd5889339daf84243,
    0xb71540731645f217,
    0xfcf1c465596910f8,
    0x268250ed146a2367,
    0x668a200bd70da7a8,
    0xfc7d0087aaa3f7aa,
    0xb513542f4f3e27c7,
    0xa1d6c4242ffd6c13,
    0x0bd2cdee63009043,
    0x57923fc72b91e10b,
    0xdfc9bd0b377ba003,
    0xb73d50642904407e,
    0xf0d190bd954cc467,
    0xbd95f04cd16790c4,
    0x731696f674cffb42,
    0xe1adabf5665e003a,
    0x35e2f364bcd5ca84,
    0xd929c59933e3630e,
    0x0ae99b36a137869b,
    0xf49e7fc26417591c,
    0x4af7cdcd665e3cca,
    0x7423821487328876,
    0x2d5d8c7060e558ca,
];
const F13_WP_T0_10: [u64; 256] = [
    0x89c276de2e40fe5d,
    0xa3fa1d29cee277e7,
    0x4418e734e7410029,
    0x294118e7344400e7,
    0x80bb4b23d804ab42,
    0x4204bb4b2380abd8,
    0xd88004bb4b42ab23,
    0x23428004bbd8ab4b,
    0xbc116821e688311a,
    0x1a88116821bc31e6,
    0xe6bc8811681a3121,
    0xa11e07c3534d122a,
    0x5683c9ecc072f22d,
    0x2d7283c9ec56f2c0,
    0xc0567283c92df2ec,
    0xec2d567283c0f2c9,
    0xa3fc8fcedd0ba01e,
    0xd0d6f72fd04f8d8b,
    0x8b4fd6f72fd08dd0,
    0xd0d04fd6f78b8d2f,
    0x655d911ceb652f0a,
    0x0a655d911c652feb,
    0xeb65655d910a2f1c,
    0x1c0a65655deb2f91,
    0x229b8c2c5aae797f,
    0x7fae9b8c2c22795a,
    0x5a22ae9b8c7f792c,
    0xfc30f45910d75607,
    0x0ea021d027b9cffb,
    0xf1dcfdb0cc6be0cc,
    0xcc6bdcfdb0f1e0cc,
    0xccf16bdcfdcce0b0,
    0xd853e837d8c5189f,
    0x9fc553e837d818d8,
    0xd8d8c553e89f1837,
    0x379fd8c553d818e8,
    0x944cc982e6a6e686,
    0x86a64cc98294e6e6,
    0x2cbba6ca6fca2f00,
    0x00cabba6ca2c2f6f,
    0x5c9b9f09679f6896,
    0x969f9b9f095c6867,
    0x675c9f9b9f966809,
    0x09965c9f9b67689f,
    0xfe43950bf5f4592f,
    0x2ff443950bfe59f5,
    0xf5fef443952f590b,
    0x0b2ffef443f55995,
    0xfd543467169b01aa,
    0xaa9b543467fd0116,
    0x83f6650dc15442f2,
    0x07a0af4a04151e5e,
    0x14e67a0c95ce9b61,
    0x09518126938f0403,
    0x038f518126090493,
    0x93098f5181030426,
    0xb1360cb5dbd248c9,
    0xc9d2360cb5b148db,
    0xdbb1d2360cc948b5,
    0xad116981deec90c9,
    0x03f7d603a3f3f512,
    0x12f3f7d60303f5a3,
    0xa303f3f7d612f503,
    0x031203f3f7a3f5d6,
    0xdb16916f1a83db4d,
    0x4d8316916fdbdb1a,
    0x1adb8316914ddb6f,
    0x6f4ddb83161adb91,
    0x12eefe5f26c0ee34,
    0x34c0eefe5f12ee26,
    0x2612c0eefe34ee5f,
    0x5f3412c0ee26eefe,
    0x4d7c7ccf7d0f83c8,
    0xc80f7c7ccf4d837d,
    0x8379e12348086d31,
    0x310879e123836d48,
    0x4e37bc668f50dfa6,
    0xa65037bc664edf8f,
    0x8f4e5037bca6df66,
    0x66a64e50378fdfbc,
    0x4002946a4870b731,
    0x317002946a40b748,
    0x7ffcd6ddf297e75d,
    0x5d97fcd6dd7fe7f2,
    0x8c0d10fc39920ef1,
    0xf1920d10fc8c0e39,
    0x398c920d10f10efc,
    0xfcf18c920d390e10,
    0x8d752b6ebe051e25,
    0x2505752b6e8d1ebe,
    0xbe8d05752b251e6e,
    0x6e258d0575be1e2b,
    0x55721c55fa665d03,
    0x0366721c55555dfa,
    0xfa5566721c035d55,
    0x5503556672fa5d1c,
    0xd98cbad604dbd968,
    0x68db8cbad6d9d904,
    0x04d9db8cba68d9d6,
    0xd668d9db8c04d9ba,
    0xa94ff01636f84f9b,
    0xf321947c1270f532,
    0x13e45d860c06c7bb,
    0xbb06e45d8613c70c,
    0x68d36328c314af2d,
    0x2d14d3632868afc3,
    0xc36814d3632daf28,
    0xfe45b1cf5fc776d9,
    0x2cb99eaefbaa42e8,
    0xe8aab99eae2c42fb,
    0x40df8b2de2fa325b,
    0x5bfadf8b2d4032e2,
    0x46cda1e358aa2e5e,
    0x5eaacda1e3462e58,
    0x5846aacda15e2ee3,
    0xe35e46aacd582ea1,
    0xbf320bbcbcc6848c,
    0x8cc6320bbcbf84bc,
    0xbcbfc6320b8c84bc,
    0xbc8cbfc632bc840b,
    0x1a577db295ae3778,
    0x78ae577db21a3795,
    0x951aae577d7837b2,
    0xb2781aae5795377d,
    0x48dbb5bab63cfddf,
    0xdf3cdbb5ba48fdb6,
    0x55167a717887d31b,
    0x1b87167a7155d378,
    0x773ae1d4d94bfead,
    0xad4b3ae1d477fed9,
    0xd9774b3ae1adfed4,
    0xd4ad774b3ad9fee1,
    0x890119734f03410e,
    0x0e0301197389414f,
    0x4f890301190e4173,
    0x730e8903014f4119,
    0x0930b87c2fbd733e,
    0x3ebd30b87c09732f,
    0x2f09bd30b83e737c,
    0x7c3e09bd302f73b8,
    0x7f09b9e59bfbd267,
    0x67fb09b9e57fd29b,
    0xa1a605e8601099df,
    0xdf10a605e8a19960,
    0x022b060356217044,
    0x44212b0603027056,
    0x31f92892e33ba298,
    0x983bf9289231a2e3,
    0xa1c13b124e438b99,
    0xd2792096ec752605,
    0x0575792096d226ec,
    0xef84540964da3630,
    0xf6cd241805b4002a,
    0x2ab4cd2418f60005,
    0x05f6b4cd242a0018,
    0x182af6b4cd050024,
    0x4c5c8df1b53c0845,
    0x453c5c8df14c08b5,
    0xb54c3c5c8d4508f1,
    0xf1454c3c5cb5088d,
    0xc55076756ac2a818,
    0x18c2507675c5a86a,
    0x6ac5c2507618a875,
    0x7518c5c2506aa876,
    0x1c38d11b2a4c4a9c,
    0x9c4c38d11b1c4a2a,
    0x2a1c4c38d19c4a1b,
    0x87e90489fa7a2079,
    0x4bd704e79c443608,
    0x283dfd18ab73e700,
    0x4c4bece60462cdb7,
    0xb7624bece64ccd04,
    0xa195063eded2b40b,
    0x0bd295063ea1b4de,
    0x4013d29ed49eb200,
    0x009e13d29e40b2d4,
    0xc0facef58aed1279,
    0x79edfacef5c0128a,
    0x8ac0edface7912f5,
    0xf579c0edfa8a12ce,
    0x1683047e45dfdd17,
    0x17df83047e16dd45,
    0x4516df830417dd7e,
    0x7e1716df8345dd04,
    0xda108f23c2b2fecc,
    0x875ef6c3eedeb289,
    0x89de5ef6c387b2ee,
    0xa56b385a944405eb,
    0x29b549e13f18c852,
    0x5218b549e129c83f,
    0x3f2918b54952c8e1,
    0xe1522918b53fc849,
    0xc78e6a8f8193808a,
    0x8a938e6a8fc78081,
    0x81c7938e6a8a808f,
    0x8f8ac7938e81806a,
    0x48317a340c45d35d,
    0x5d45317a3448d30c,
    0x0c4845317a5dd334,
    0x345d4845310cd37a,
    0x0f3a4e12d08cce0a,
    0xfef478420c1e11df,
    0xdf1ef47842fe110c,
    0x0cfe1ef478df1142,
    0xe4aead15330da1ba,
    0xba0daead15e4a133,
    0xb264672f6a292f7f,
    0x7f2964672fb22f6a,
    0x399b9b4fb0802423,
    0x106435365a0a2911,
    0x1cabde39c80edd22,
    0x220eabde391cddc8,
    0xff10ac0722bd11b1,
    0xb1bd10ac07ff1122,
    0xeaf16032bcd52431,
    0x31d5f16032ea24bc,
    0x868af87f7935f0d9,
    0xd9358af87f86f079,
    0x7986358af8d9f07f,
    0xaafdb78437695cff,
    0x987694c6f5e8d430,
    0x30e87694c698d4f5,
    0xcc50e6abb620b0f3,
    0xf32050e6abccb0b6,
    0xf4873e87f1f8aea9,
    0xa9f8873e87f4aef1,
    0x3f168f60b76bd859,
    0x596b168f603fd8b7,
    0x54e6f47b8118fe6a,
    0x6a18e6f47b54fe81,
    0x67a063b20aebaa9d,
    0x9deba063b267aa0a,
    0x4698b0a89a5a28a8,
    0xa85a98b0a846289a,
    0xe112a419e44edcd3,
    0xd34e12a419e1dce4,
    0xd16cf6bea01d8956,
    0x561d6cf6bed189a0,
    0x6f2ae15c020f9969,
    0x690f2ae15c6f9902,
    0x90049d6b4fc8200d,
    0xd548002620d28b6c,
    0x4302c5d0f6037c0f,
    0x6722bef436ff6d9e,
    0x7d76cd33a905e736,
    0x5dd98b7dc29d2b58,
    0xd9c93f7f06dc333c,
    0xb51ebfe15199cd5b,
    0x4566226cba6e87f2,
    0xf26e66226c4587ba,
    0xfe4589223a15b38b,
    0x0475f2e2faa71ac2,
    0xe6f64b32619771b2,
    0xde61489abb46a00d,
    0x7fc5a8a4cc2c60ed,
    0xb551b36597d6652b,
];
const F13_WP_T0_13: [u64; 256] = [
    0x260bd97bb801fb75,
    0x8eeb74a43b8bdd9f,
    0xa48e3b74ddeb9f8b,
    0x74a4dd3b9f8e8beb,
    0xda69e9d5e79a4097,
    0xd5dae7e94069979a,
    0xe9d540e797da9a69,
    0xe7e997409ad569da,
    0x1114455a34e14a67,
    0x5a1134454a1467e1,
    0xdf339fee80f8a17d,
    0xeedf809fa1337df8,
    0x08b01cd9f159c473,
    0xd908f11cc4b07359,
    0x1cd9c4f1730859b0,
    0xf11c73c459d9b008,
    0x5d9bda155738b38b,
    0x680746eef6d19f5f,
    0xee68f6469f075fd1,
    0x9f1fc6322c860e87,
    0x092d8d8a9a9dad78,
    0xf296854b9f01fe93,
    0x01e6f864ef82d65b,
    0x6401eff8d6e65b82,
    0xe216138190a6db6c,
    0xc175e4b7062df328,
    0xb7c106e4f375282d,
    0xe4b7f30628c12d75,
    0x53705dd8be6c4292,
    0xd853be5d4270926c,
    0x5dd842be92536c70,
    0xbe5d92426cd87053,
    0x78407c947c4a765f,
    0x94787c7c76405f4a,
    0x7c94767c5f784a40,
    0x7c7c5f764a944078,
    0xfd9725a4fd7d3528,
    0xa4fdfd253597287d,
    0x25a435fd28fd7d97,
    0xfd2528357da497fd,
    0x99a3da95a34c6cd1,
    0xe3e5fca226e34534,
    0xa2e326fc45e534e3,
    0xfca2452634e3e3e5,
    0xa4f5f8cb7450dab6,
    0xcba474f8daf5b650,
    0xdd6fef899e592d62,
    0x89dd9eef2d6f6259,
    0x381b08a9b5502b7d,
    0xa938b5082b1b7d50,
    0xbda100ae00686800,
    0xaebd000068a10068,
    0x7ae3594d9fe37112,
    0x1230e7190d776ea9,
    0x19120de76e30a977,
    0x887b37d0c6fdfeae,
    0x809fa3b6a7ad523e,
    0xb680a7a3529f3ead,
    0xa3b652a73e80ad9f,
    0xa7a33e52adb69f80,
    0x5c271918a6aec901,
    0x185ca619c92701ae,
    0x1918c9a6015cae27,
    0xa61901c9ae18275c,
    0xebd931cc609f8a40,
    0x8d4541ae219fab46,
    0xae8d2141ab45469f,
    0x41aeab21468d9f45,
    0x9f0b7528c05e4474,
    0x289fc075440b745e,
    0x3486655fdfd9b5d2,
    0x5f34df65b586d2d9,
    0x3c3d8dde35a9089a,
    0xde3c358d083d9aa9,
    0x8dde08359a3ca93d,
    0x41d30503dcf6fd62,
    0xe89e20cdc033d626,
    0xeba91325d542d0ce,
    0xfc5e073b4f69bb06,
    0x3bfc4f07bb5e0669,
    0x38d72b8c0da1bcd3,
    0xacf5cd186af19272,
    0xe93e18f545defefc,
    0xf5e94518fe3efcde,
    0x115bef3158040b59,
    0x77fa81dec73bc68e,
    0xde77c781c6fa8e3b,
    0x81dec6c78e773bfa,
    0x5b1005a230e9aded,
    0xa25b3005ad10ede9,
    0x05a2ad30ed5be910,
    0x3005edade9a2105b,
    0xd67407d5e611fe5e,
    0xd5d6e607fe745e11,
    0x07d5fee65ed61174,
    0xe6075efe11d574d6,
    0xcba645d713cf2b47,
    0xd7cb13452ba647cf,
    0x45d72b1347cbcfa6,
    0x1345472bcfd7a6cb,
    0x0b1a9c1c0f897314,
    0x1c0b0f9c731a1489,
    0x9c1c730f140b891a,
    0x0f9c1473891c1a0b,
    0xd5f788c765cd1e1e,
    0xc7d565881ef71ecd,
    0x88c71e651ed5cdf7,
    0x65881e1ecdc7f7d5,
    0x2f8251a6fbe30494,
    0xa62ffb51048294e3,
    0x51a604fb942fe382,
    0x34f743cff0e3a989,
    0x46cd6d4e3c92d0b9,
    0x4e463c6dd0cdb992,
    0x6d4ed03cb94692cd,
    0x3c6db9d0924ecd46,
    0xb9400bbf442b4490,
    0xbfb9440b4440902b,
    0x0bbf444490b92b40,
    0x440b90442bbf40b9,
    0x51954affd36f5d1a,
    0xff51d34a5d951a6f,
    0x4aff5dd31a516f95,
    0xd34a1a5d6fff9551,
    0x7d1d28cfe84898a9,
    0xcf7de828981da948,
    0x28cf98e8a97d481d,
    0xe828a99848cf1d7d,
    0x6c4c8942183b667d,
    0x426c1889664c7d3b,
    0x894266187d6c3b4c,
    0x18897d663b424c6c,
    0xcd0a22d3310d4c5f,
    0xd3cd31224c0a5f0d,
    0x22d34c315fcd0d0a,
    0x31225f4c0dd30acd,
    0xff36e80539d1352d,
    0xe1000f00300ffce4,
    0x00e1300ffc00e40f,
    0x0f00fc30e4e10f00,
    0x71711f2565be3882,
    0x2571651f387182be,
    0x12e832475140b33d,
    0x47125132b3e83d40,
    0x0e1b184b732a1d51,
    0x4b0e73181d1b512a,
    0x184b1d73510e2a1b,
    0x7318511d2a4b1b0e,
    0x31f6c59c24f01dd7,
    0x9331d8f5f917d8f0,
    0xf593f9d8d831f017,
    0xd8f5d8f9f0931731,
    0x0913c8b383d9e803,
    0xb30983c8e81303d9,
    0xc8b3e8830309d913,
    0x83c803e8d9b31309,
    0x3a4b2acd3e3d6f9f,
    0xcd3a3e2a6f4b9f3d,
    0xcbcd603eaf35c1af,
    0x3ecbaf60c1cdaf35,
    0x1af93673ef5df427,
    0x731aef36f4f9275d,
    0x3673f4ef271a5df9,
    0xef3627f45d73f91a,
    0x379824e5db328af7,
    0xe537db248a98f732,
    0x24e58adbf7373298,
    0xdb24f78a32e59837,
    0x12522ff5bb94466b,
    0xf512bb2f46526b94,
    0x2ff546bb6b129452,
    0xbb2f6b4694f55212,
    0x6e0e583fa125604e,
    0x3f6ea158600e4e25,
    0x583f60a14e6e250e,
    0xa1584e60253f0e6e,
    0xed5506505999deb1,
    0x50ed5906de55b199,
    0x0650de59b1ed9955,
    0x5906b1de995055ed,
    0x50fe47de51acb7c5,
    0xde505147b7fec5ac,
    0x47deb751c550acfe,
    0x5147c5b7acdefe50,
    0x73475b071d61293f,
    0x07731d5b29473f61,
    0x5b07291d3f736147,
    0x1d5b3f2961074773,
    0x7424cbecb9b4068f,
    0xec74b9cb06248fb4,
    0xcbec06b98f74b424,
    0xb9cb8f06b4ec2474,
    0x1ae78e2791852109,
    0x271a918e21e70985,
    0x8e272191091a85e7,
    0x918e09218527e71a,
    0x6cbf6db60fa86a16,
    0xb66c0f6d6abf16a8,
    0x6db66a0f166ca8bf,
    0x0f6d166aa8b6bf6c,
    0xdc0afa9265e0fb92,
    0x92dc65fafb0a92e0,
    0xfa92fb6592dce00a,
    0x65fa92fbe0920adc,
    0x7c9b53a3894281ec,
    0xa37c8953819bec42,
    0x36315d69e6ee9efe,
    0x059e59ebf23e9384,
    0xb7d87d20b309aa2a,
    0x20b7b37daad82a09,
    0x7d20aab32ab709d8,
    0xb37d2aaa0920d8b7,
    0x4c535f442a4bf006,
    0x2e5abbd1f972836c,
    0x6744f6adeff2d3c4,
    0x96ec3269f54f1d89,
    0x8ecdbc4cf85894d5,
    0x4c8ef8bc94cdd558,
    0xb6906e6a2eebca11,
    0x4b5127ebd0779fcc,
    0x1d63055ac5958a88,
    0x5a1dc5058a638895,
    0x055a8ac5881d9563,
    0xc505888a955a631d,
    0x5755d0a2bb80475e,
    0xa257bbd047555e80,
    0xd0a247bb5e578055,
    0xbbd05e4780a25557,
    0x95b807cda1c42bef,
    0xcd95a1072bb8efc4,
    0x07cd2ba1ef95c4b8,
    0xa107ef2bc4cdb895,
    0xcb7b36945978db65,
    0x1f16c610d0a21ec0,
    0x101fd0c61e16c0a2,
    0xc6101ed0c01fa216,
    0x84fb091bad77c919,
    0xf0f0093242268651,
    0x2697a31892b50b12,
    0xc12e63bfcf2761ec,
    0x10f6153c9bbbbfb6,
    0x4fd4c2cc0ffeaa62,
    0x9918df60ed6f3ca9,
    0xbf19727e0f6551b0,
    0xed3c53959f065591,
    0xe149a4d888a3b70d,
    0x5de169ed13918500,
    0x7ce20a1bfbee65c0,
    0xae77f16dfd76baa4,
    0x95ca12736c2c56e0,
    0xf6958d5bf212688f,
    0x337967477ae6e33e,
    0x8e9c1b12acab6244,
    0x52e73b81b8f5ad7e,
    0x8fd556535ba1e1f2,
    0xbc1a9fee2c4053a6,
];
const F13_WP_PERM_1: [usize; 8] = [7, 2, 4, 6, 1, 5, 0, 3];
const F13_WP_REL_1: [(u32, [usize; 8]); 8] = [
    (0, [0, 1, 2, 3, 4, 5, 6, 7]),
    (47, [2, 0, 5, 3, 6, 1, 7, 4]),
    (30, [5, 2, 1, 3, 7, 0, 4, 6]),
    (13, [1, 5, 0, 3, 4, 2, 6, 7]),
    (60, [0, 1, 2, 3, 6, 5, 7, 4]),
    (43, [2, 0, 5, 3, 7, 1, 4, 6]),
    (26, [5, 2, 1, 3, 4, 0, 6, 7]),
    (9, [1, 5, 0, 3, 6, 2, 7, 4]),
];
const F13_WP_PERM_4: [usize; 8] = [2, 3, 1, 4, 5, 0, 7, 6];
const F13_WP_REL_4: [(u32, [usize; 8]); 8] = [
    (0, [0, 1, 2, 3, 4, 5, 6, 7]),
    (13, [1, 6, 4, 5, 7, 0, 3, 2]),
    (26, [6, 3, 7, 0, 2, 1, 5, 4]),
    (39, [3, 5, 2, 1, 4, 6, 0, 7]),
    (52, [5, 0, 4, 6, 7, 3, 1, 2]),
    (1, [0, 1, 7, 3, 2, 5, 6, 4]),
    (14, [1, 6, 2, 5, 4, 0, 3, 7]),
    (27, [6, 3, 4, 0, 7, 1, 5, 2]),
];
const F13_WP_PERM_7: [usize; 8] = [2, 7, 3, 4, 1, 5, 0, 6];
const F13_WP_REL_7: [(u32, [usize; 8]); 8] = [
    (0, [0, 1, 2, 3, 4, 5, 6, 7]),
    (10, [2, 0, 4, 6, 7, 1, 3, 5]),
    (20, [4, 2, 7, 3, 5, 0, 6, 1]),
    (30, [7, 4, 5, 6, 1, 2, 3, 0]),
    (40, [5, 7, 1, 3, 0, 4, 6, 2]),
    (50, [1, 5, 0, 6, 2, 7, 3, 4]),
    (60, [0, 1, 2, 3, 4, 5, 6, 7]),
    (6, [2, 0, 4, 6, 7, 1, 3, 5]),
];
const F13_WP_PERM_10: [usize; 8] = [5, 6, 2, 0, 3, 1, 7, 4];
const F13_WP_REL_10: [(u32, [usize; 8]); 8] = [
    (0, [0, 1, 2, 3, 4, 5, 6, 7]),
    (25, [7, 1, 6, 0, 3, 4, 5, 2]),
    (50, [2, 1, 5, 7, 0, 3, 4, 6]),
    (11, [6, 1, 4, 2, 7, 0, 3, 5]),
    (36, [5, 1, 3, 6, 2, 7, 0, 4]),
    (61, [4, 1, 0, 5, 6, 2, 7, 3]),
    (22, [3, 1, 7, 4, 5, 6, 2, 0]),
    (47, [0, 1, 2, 3, 4, 5, 6, 7]),
];
const F13_WP_PERM_13: [usize; 8] = [5, 3, 7, 4, 2, 0, 6, 1];
const F13_WP_REL_13: [(u32, [usize; 8]); 8] = [
    (0, [0, 1, 2, 3, 4, 5, 6, 7]),
    (27, [1, 3, 0, 5, 7, 4, 2, 6]),
    (54, [3, 5, 1, 4, 6, 7, 0, 2]),
    (17, [5, 4, 3, 7, 2, 6, 1, 0]),
    (44, [4, 7, 5, 6, 0, 2, 3, 1]),
    (7, [7, 6, 4, 2, 1, 0, 5, 3]),
    (34, [6, 2, 7, 0, 3, 1, 4, 5]),
    (61, [2, 0, 6, 1, 5, 3, 7, 4]),
];

// ---- f13 all 16 branches (fanqie-apk findings §10, 2027-01-02) ----
// family0 SHA skeleton (0,3,6,9,12,15), family1 Whirlpool-like
// (1,4,7,10,13), family2 MD5 skeleton (2,5,8,11,14). Pure
// computation for every selector; ts polling retired.

fn f13_head_sha(sel: u32, query_hash: &[u8; 32], body_md5: &[u8; 16], ts: u32) -> [u8; 16] {
    let idx = match sel {
        0 => 0,
        3 => 1,
        6 => 2,
        9 => 3,
        12 => 4,
        _ => 5,
    };
    let (seed, sched) = F13_SHA_PARAMS[idx];
    let count = seed.wrapping_add(ts);
    let table = F13_SHA_TT.map(|v| v.rotate_right(count.wrapping_add(1) & 31));
    let shift = count.wrapping_add(2) & 7;
    let mut msg = [0u8; 64];
    msg[..32].copy_from_slice(query_hash);
    msg[32..48].copy_from_slice(body_md5);
    msg[48..52].copy_from_slice(&ts.to_le_bytes());
    for (i, v) in F13_SHA_PAD.iter().enumerate() {
        let v = *v as u32;
        msg[52 + i] = (((v | (v << 8)) >> shift) & 0xff) as u8;
    }
    msg[56..].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0x01, 0xa0]);
    let mut words = [0u32; 128];
    for i in 0..16 {
        words[i] = u32::from_be_bytes(msg[i * 4..i * 4 + 4].try_into().expect("word"));
    }
    for i in 0..112 {
        let (x, y) = (words[i + 1], words[i + 14]);
        words[i + 16] = words[i]
            .wrapping_add(words[i + 9])
            .wrapping_add(x.rotate_left(14) ^ x.rotate_left(25) ^ (x >> 3))
            .wrapping_add(y.rotate_left(13) ^ y.rotate_left(15) ^ (y >> 10));
    }
    let initial = F13_SHA_INIT.map(|v| v.rotate_right(count & 31));
    let mut st = initial;
    let [rounds, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10] = sched;
    for i in 0..rounds as u32 {
        let base = seed.wrapping_add(i);
        let n1 = ((st[r3] ^ st[r4]) & st[r1]) ^ st[r3];
        let x = st[r1];
        let n2 = x.rotate_left(26) ^ x.rotate_left(21) ^ x.rotate_left(7);
        let n4 = words[(base & 127) as usize]
            .wrapping_add(n1)
            .wrapping_add(n2)
            .wrapping_add(table[(base & 63) as usize])
            .wrapping_add(st[r5]);
        let y = st[r2];
        let n5 = y.rotate_left(30) ^ y.rotate_left(19) ^ y.rotate_left(10);
        let n6 = (y & st[r6]) | ((y | st[r6]) & st[r7]);
        let old = st[r9];
        st.rotate_right(1);
        st[r10] = n5.wrapping_add(n6).wrapping_add(n4);
        st[r8] = old.wrapping_add(n4);
    }
    let mut expanded = [0u8; 32];
    for i in 0..8 {
        expanded[i * 4..i * 4 + 4].copy_from_slice(&st[i].wrapping_add(initial[i]).to_be_bytes());
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = expanded[i] ^ expanded[i + 16];
    }
    out
}

const F13_MD5_ORDER_ALL: [usize; 64] = [
    0, 14, 13, 12, 11, 10, 9, 7, 8, 6, 5, 4, 3, 2, 1, 15, 0, 5, 10, 1, 12, 11, 15, 2, 9, 14, 3, 8,
    6, 7, 4, 13, 8, 5, 12, 14, 1, 12, 7, 13, 10, 0, 2, 6, 4, 11, 15, 3, 8, 6, 15, 5, 13, 9, 10, 2,
    2, 14, 7, 12, 4, 1, 11, 3,
];
// (R, M slots) per selector 2,5,8,11,14; slot = word offset/4,
// 13 = pad0, 14 = pad1, 15 = 0x1a0.
const F13_MD5_PARAMS: [(u32, [usize; 16]); 5] = [
    (27, [8, 14, 5, 10, 2, 3, 7, 4, 13, 0, 6, 9, 11, 12, 1, 15]),
    (2, [9, 5, 4, 12, 15, 2, 1, 11, 0, 14, 7, 10, 6, 13, 8, 3]),
    (15, [10, 1, 8, 0, 5, 15, 6, 13, 3, 2, 12, 9, 14, 7, 11, 4]),
    (18, [7, 10, 0, 9, 3, 4, 8, 14, 13, 15, 1, 6, 12, 11, 5, 2]),
    (17, [5, 1, 11, 13, 9, 15, 7, 12, 10, 0, 2, 4, 6, 3, 8, 14]),
];

fn f13_head_md5_all(sel: u32, query_hash: &[u8; 32], body_md5: &[u8; 16], ts: u32) -> [u8; 16] {
    let idx = match sel {
        2 => 0,
        5 => 1,
        8 => 2,
        11 => 3,
        _ => 4,
    };
    let (r, slots) = F13_MD5_PARAMS[idx];
    let mut input = [0u8; 52];
    input[..32].copy_from_slice(query_hash);
    input[32..48].copy_from_slice(body_md5);
    input[48..].copy_from_slice(&ts.to_le_bytes());
    let mut pad = [0u8; 8];
    for (i, b) in F13_MD5_PAD.iter().enumerate() {
        pad[i] = b.rotate_right(ts.wrapping_add(r + 5) & 7);
    }
    let slot = |s: usize| -> u32 {
        match s {
            13 => u32::from_le_bytes(pad[..4].try_into().expect("pad")),
            14 => u32::from_le_bytes(pad[4..].try_into().expect("pad")),
            15 => 0x1a0,
            _ => u32::from_le_bytes(input[s * 4..s * 4 + 4].try_into().expect("word")),
        }
    };
    let m = slots.map(slot);
    let iv = F13_MD5_IV.map(|v| v.rotate_right(ts.wrapping_add(r) & 31));
    let (mut a, mut b, mut c, mut d) = (iv[0], iv[1], iv[2], iv[3]);
    for i in 0..64 {
        let f = match i / 16 {
            0 => d ^ (b & (c ^ d)),
            1 => c ^ (d & (b ^ c)),
            2 => b ^ c ^ d,
            _ => c ^ (b | !d),
        };
        let k = F13_MD5_K[i].rotate_right(ts.wrapping_add(r + 1 + (i / 16) as u32) & 31);
        let x = a
            .wrapping_add(f)
            .wrapping_add(m[F13_MD5_ORDER_ALL[i]])
            .wrapping_add(k);
        (a, b, c, d) = (d, b.wrapping_add(x.rotate_left(F13_MD5_SHIFT[i])), b, c);
    }
    let state = [a, b, c, d];
    let mut out = [0u8; 16];
    for i in 0..4 {
        let v = iv[i].wrapping_add(state[i])
            ^ F13_MD5_FINAL[i].rotate_right(ts.wrapping_add(r + 6) & 31);
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

fn f13_wp_rho(a: &[u64; 8], tabs: &[[u64; 256]; 8]) -> [u64; 8] {
    let mut out = [0u64; 8];
    for i in 0..8 {
        let mut v = 0u64;
        for j in 0..8 {
            v ^= tabs[j][((a[(i + 8 - j) & 7] >> (56 - 8 * j)) & 0xff) as usize];
        }
        out[i] = v;
    }
    out
}

fn f13_head_wp(sel: u32, query_hash: &[u8; 32], body_md5: &[u8; 16], ts: u32) -> [u8; 16] {
    type WpParams = (u32, [usize; 8], [(u32, [usize; 8]); 8], &'static [u64; 256]);
    let (seed, perm, rel, t0): WpParams = match sel {
        1 => (0xefb0_7a12, F13_WP_PERM_1, F13_WP_REL_1, &F13_WP_T0_1),
        4 => (0x9cca_31f4, F13_WP_PERM_4, F13_WP_REL_4, &F13_WP_T0_4),
        7 => (0xac5e_15f7, F13_WP_PERM_7, F13_WP_REL_7, &F13_WP_T0_7),
        10 => (0xb3d7_68a8, F13_WP_PERM_10, F13_WP_REL_10, &F13_WP_T0_10),
        _ => (0x946d_9b66, F13_WP_PERM_13, F13_WP_REL_13, &F13_WP_T0_13),
    };
    let mut tabs = [[0u64; 256]; 8];
    for (b, (total, p)) in rel.iter().enumerate() {
        for x in 0..256usize {
            tabs[b][x] = t0[(x & !7) | p[x & 7]].rotate_left(*total);
        }
    }
    let rc = F13_WP_RC_SRC.map(|w| w.rotate_right(seed.wrapping_add(ts) & 63));
    let iv = (ts as u64).rotate_right(seed.wrapping_sub(1).wrapping_add(ts) & 63);
    let mut state = [iv; 8];
    let mut pad = [0u8; 128];
    pad[..32].copy_from_slice(query_hash);
    pad[32..48].copy_from_slice(body_md5);
    pad[48..52].copy_from_slice(&ts.to_le_bytes());
    pad[52] = 0x80;
    pad[120..].copy_from_slice(&(52u64 * 8).to_be_bytes());
    for block in pad.as_chunks::<64>().0 {
        let mut m = [0u64; 8];
        for i in 0..8 {
            m[i] = u64::from_be_bytes(block[i * 8..i * 8 + 8].try_into().expect("word"));
        }
        let mut key = state;
        let mut data = [0u64; 8];
        for k in 0..8 {
            data[k] = state[k] ^ m[perm[k]];
        }
        for round_const in &rc[1..=10] {
            key = f13_wp_rho(&key, &tabs);
            key[4] ^= round_const;
            data = f13_wp_rho(&data, &tabs);
            for k in 0..8 {
                data[k] ^= key[k];
            }
        }
        let mut new = [0u64; 8];
        for k in 0..8 {
            let i = (k + 4) & 7;
            new[i] = data[k] ^ m[(k + 5) & 7] ^ state[i];
        }
        state = new;
    }
    let mut out = [0u8; 16];
    for (n, w) in [3usize, 2, 1, 0].iter().enumerate() {
        for (j, b) in [1u32, 3, 5, 6].iter().enumerate() {
            out[n * 4 + j] =
                ((state[*w] >> (8 * b)) & 0xff) as u8 ^ ((state[w + 4] >> (8 * b)) & 0xff) as u8;
        }
    }
    out
}

// family2 MD5-skeleton shared constants (fanqie-apk findings §10).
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
const F13_MD5_SHIFT: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

/// Body digest as f13 sees it: absent/empty body is sixteen zero
/// bytes, not md5("") (findings §8.1).
fn body_md5(body: Option<&[u8]>) -> [u8; 16] {
    match body {
        Some(bytes) if !bytes.is_empty() => md5_bytes(bytes),
        _ => [0; 16],
    }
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
    // md5("") (findings §8.1). f13 is exact on all 16 branches
    // (findings §10), so the given ts is signed as-is.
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
            // Field 13: all 16 branches recovered (findings §10), so
            // every sample reproduces in full.
            let computed = f13(&query_hash, &[0; 16], sample.ts as u32);
            assert_eq!(hex::encode(computed), sample.f13_hex, "s{index} f13");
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
            let computed = f13(&query_hash, &[0; 16], ts as u32);
            assert_eq!(hex::encode(computed), f13_hex, "branch {branch} full f13");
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
