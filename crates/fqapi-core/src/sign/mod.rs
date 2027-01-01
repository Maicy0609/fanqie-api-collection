//! Upstream request signing.
//!
//! The original request-signing primitives are byte-exact against
//! `rust/testdata/vectors.json`, produced by an independent reference
//! implementation. The v5 playback signer documents its own separate source
//! contract in `v5.rs`; that legacy fixture does not cover v5.

pub mod abogus;
pub mod argus;
pub mod gorgon;
pub mod ladon;
pub mod protobuf;
pub mod simon;
pub mod sm3;
pub mod v041003;
pub mod v5;
mod v5_tables;

use md5::{Digest, Md5};
use rand::Rng;

pub use argus::{ArgusBeanStyle, ArgusParams};

/// Which main-chain signing generation the Manager emits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SignProfile {
    /// v04.04.05 generation: long x-argus bean + long x-ladon. Kept as
    /// the fallback (`FQ_SIGN_PROFILE=legacy`) if the upstream ever
    /// tightens against the new envelope.
    Legacy,
    /// v04.10.03 generation (APK 7.4.7.32): the six-header envelope in
    /// `v041003`. The default since 2027-01-01, after live verification
    /// across anonymous, account, registration and aid=8662 surfaces.
    #[default]
    V041003,
}

/// Effective headers for the novel app (aid=1967): x-ss-req-ticket, x-khronos,
/// x-argus, x-ladon and (POST only) x-ss-stub. x-gorgon is legacy/dead for the
/// current upstream and is off by default.
#[derive(Debug, Clone)]
pub struct Manager {
    pub aid: i64,
    pub license_id: i64,
    pub enable_gorgon: bool,
    pub argus_style: ArgusBeanStyle,
    pub profile: SignProfile,
}

impl Default for Manager {
    fn default() -> Self {
        Self::new()
    }
}

impl Manager {
    pub fn new() -> Self {
        Manager {
            aid: 1967,
            license_id: 1_611_921_764,
            enable_gorgon: false,
            argus_style: ArgusBeanStyle::ArgusBean551,
            // Read once per Manager construction (account endpoints build
            // one per request, which is fine: env does not change under a
            // running process in any supported deployment).
            profile: match std::env::var("FQ_SIGN_PROFILE").as_deref() {
                Ok("legacy") => SignProfile::Legacy,
                _ => SignProfile::V041003,
            },
        }
    }

    fn aid_from_query(&self, query_string: &str) -> i64 {
        if !query_string.is_empty() {
            if let Some(v) = query_param(query_string, "aid") {
                if let Ok(n) = v.parse::<i64>() {
                    return n;
                }
            }
        }
        self.aid
    }

    pub fn generate_headers(
        &self,
        query_string: &str,
        post_data: Option<&[u8]>,
    ) -> Vec<(String, String)> {
        self.generate_headers_with_opts(query_string, post_data, &HeaderOpts::default())
    }

    pub fn generate_headers_with_opts(
        &self,
        query_string: &str,
        post_data: Option<&[u8]>,
        opt: &HeaderOpts,
    ) -> Vec<(String, String)> {
        let mut ts = timeutil_now_secs();
        // Production v04.10.03 signing polls ts by a few seconds onto
        // an f13 branch whose parameters are recovered (5/12), so the
        // medusa fingerprint is exact on every request; see
        // v041003::poll_ts. The deterministic generate_headers_at
        // path never polls.
        if self.profile == SignProfile::V041003
            && matches!(self.aid_from_query(query_string), 1967 | 8662)
            && query_param(query_string, "aid").is_some()
        {
            let body: Option<&[u8]> = match &opt.stub_body {
                Some(bytes) => Some(bytes.as_slice()),
                None => post_data,
            };
            ts = v041003::poll_ts(query_string, body, ts);
        }
        self.generate_headers_at(
            query_string,
            post_data,
            opt,
            ts,
            rand::thread_rng().gen::<[u8; 4]>(),
            None,
        )
    }

    /// Deterministic variant used by tests: caller supplies the timestamp, the
    /// 4 Ladon key bytes and (optionally) the Argus bean field 3 nonce.
    pub fn generate_headers_at(
        &self,
        query_string: &str,
        post_data: Option<&[u8]>,
        opt: &HeaderOpts,
        ts: i64,
        ladon_random: [u8; 4],
        argus_rand: Option<i32>,
    ) -> Vec<(String, String)> {
        let aid = self.aid_from_query(query_string);
        let has_aid = query_param(query_string, "aid").is_some();
        let v041003 = self.profile == SignProfile::V041003;

        let mut stub_hex = String::new();
        let stub_src: Option<&[u8]> = match &opt.stub_body {
            Some(b) => Some(b.as_slice()),
            None => post_data,
        };
        if !opt.skip_stub {
            if let Some(src) = stub_src {
                if !src.is_empty() {
                    let mut hasher = Md5::new();
                    hasher.update(src);
                    stub_hex = hex::encode(hasher.finalize());
                    // Stub case follows the caller convention of each
                    // surface (findings §9): fanqie business requests
                    // keep the live-verified lowercase; the 8662 bean
                    // (playback-verified), no-aid Neptune requests and
                    // registration (opt-in via HeaderOpts) use the
                    // uppercase MD5 the official caller adds.
                    if opt.stub_uppercase || (v041003 && (!has_aid || aid == 8662)) {
                        stub_hex = stub_hex.to_uppercase();
                    }
                }
            }
        }

        if v041003 && has_aid && matches!(aid, 1967 | 8662) {
            // Six-header envelope, constants selected by aid. This
            // includes registration URLs: the native signer has no
            // separate registration chain (findings §9.1). Other
            // aids have no recovered profile and keep legacy below.
            let mut headers = vec![("x-ss-req-ticket".into(), (ts * 1000).to_string())];
            headers.extend(v041003::generate(
                query_string,
                stub_src,
                &stub_hex,
                opt,
                ts,
                aid,
            ));
            return headers;
        }
        if v041003 && !has_aid {
            // Native answers aid-less queries with only the per-app
            // X-Neptune constant (findings §9.3); the caller adds the
            // uppercase stub for POST bodies. x-ss-req-ticket stays
            // because existing callers expect it on every request.
            let mut headers = vec![
                ("x-ss-req-ticket".into(), (ts * 1000).to_string()),
                ("x-neptune".into(), v041003::neptune(self.aid).to_string()),
            ];
            if !stub_hex.is_empty() {
                headers.push(("x-ss-stub".into(), stub_hex));
            }
            return headers;
        }

        let mut headers: Vec<(String, String)> = Vec::new();
        headers.push(("x-ss-req-ticket".into(), (ts * 1000).to_string()));
        headers.push(("x-khronos".into(), ts.to_string()));
        if !opt.skip_ladon {
            headers.push((
                "x-ladon".into(),
                ladon::ladon_encrypt(ts, self.license_id, aid, &ladon_random),
            ));
        }
        if !opt.skip_argus {
            let rand_field = argus_rand.unwrap_or_else(|| rand::thread_rng().gen::<i32>());
            headers.push((
                "x-argus".into(),
                argus::argus_get_sign(&ArgusParams {
                    query_string: query_string.to_string(),
                    stub_hex: stub_hex.clone(),
                    timestamp: ts,
                    aid,
                    license_id: self.license_id,
                    device_id: query_param(query_string, "device_id").unwrap_or_default(),
                    install_id: opt.install_id_field16.clone(),
                    style: self.argus_style,
                    rand_field,
                }),
            ));
        }
        if !stub_hex.is_empty() {
            headers.push(("x-ss-stub".into(), stub_hex));
        }
        if self.enable_gorgon {
            headers.push(("x-gorgon".into(), gorgon::generate_x_gorgon(query_string)));
        }
        headers
    }
}

fn timeutil_now_secs() -> i64 {
    crate::timeutil::now_secs()
}

/// HeaderOpts tweaks signature assembly for probes.
#[derive(Debug, Clone, Default)]
pub struct HeaderOpts {
    /// Overrides what gets MD5'd into x-ss-stub (None = use the caller's body).
    pub stub_body: Option<Vec<u8>>,
    pub skip_ladon: bool,
    pub skip_argus: bool,
    pub skip_stub: bool,
    /// Sets Argus bean field 16 when non-empty.
    pub install_id_field16: String,
    /// Emit x-ss-stub as uppercase MD5 (registration surface).
    pub stub_uppercase: bool,
}

/// Go's `url.Values.Get` on a raw query string.
pub fn query_param(query_string: &str, name: &str) -> Option<String> {
    for (k, v) in url::form_urlencoded::parse(query_string.as_bytes()) {
        if k == name {
            return Some(v.into_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header_names(query: &str) -> Vec<String> {
        let mut manager = Manager::new();
        manager.profile = SignProfile::V041003;
        manager
            .generate_headers_at(
                query,
                None,
                &HeaderOpts::default(),
                1_700_000_007,
                [1, 2, 3, 4],
                Some(7),
            )
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    #[test]
    fn v041003_profile_covers_both_aids_and_neptune() {
        for query in [
            "aid=1967&device_id=7501234567890",
            "aid=8662&device_id=7501234567890",
        ] {
            let names = header_names(query);
            for expected in [
                "x-khronos",
                "x-argus",
                "x-gorgon",
                "x-helios",
                "x-ladon",
                "x-medusa",
            ] {
                assert!(
                    names.iter().any(|name| name == expected),
                    "{query} {expected}"
                );
            }
        }

        // No aid: only X-Neptune beside the ticket (findings §9.3).
        let no_aid = header_names("device_id=7501234567890");
        assert!(no_aid.iter().any(|name| name == "x-neptune"));
        assert!(!no_aid.iter().any(|name| name == "x-medusa"));
        assert!(!no_aid.iter().any(|name| name == "x-argus"));

        // Unknown aids have no recovered profile: legacy envelope.
        let other = header_names("aid=1234&device_id=7501234567890");
        assert!(!other.iter().any(|name| name == "x-medusa"));
        assert!(other.iter().any(|name| name == "x-argus"));
    }

    #[test]
    fn legacy_profile_is_unchanged_for_every_aid_shape() {
        for query in [
            "aid=1967&device_id=7501234567890",
            "aid=8662&device_id=7501234567890",
            "device_id=7501234567890",
        ] {
            let mut manager = Manager::new();
            manager.profile = SignProfile::Legacy;
            let names: Vec<String> = manager
                .generate_headers_at(
                    query,
                    None,
                    &HeaderOpts::default(),
                    1_700_000_007,
                    [1, 2, 3, 4],
                    Some(7),
                )
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            assert!(names.iter().any(|name| name == "x-argus"), "{query}");
            assert!(names.iter().any(|name| name == "x-ladon"), "{query}");
            assert!(!names.iter().any(|name| name == "x-medusa"), "{query}");
            assert!(!names.iter().any(|name| name == "x-neptune"), "{query}");
        }
    }

    #[test]
    fn neptune_constant_follows_manager_aid() {
        let value = |manager_aid: i64| {
            let mut manager = Manager::new();
            manager.profile = SignProfile::V041003;
            manager.aid = manager_aid;
            manager
                .generate_headers_at(
                    "version_code=74732",
                    Some(b"{}"),
                    &HeaderOpts::default(),
                    1_700_000_007,
                    [1, 2, 3, 4],
                    Some(7),
                )
                .into_iter()
                .collect::<std::collections::HashMap<_, _>>()
        };
        let fanqie = value(1967);
        assert_eq!(fanqie["x-neptune"], "-8|30:40:47:50:51:59:49:39");
        // POST stub is the caller's uppercase MD5 (findings §9.3).
        assert_eq!(fanqie["x-ss-stub"], "99914B932BD37A50B983C5E7C90AE93B");
        let hongguo = value(8662);
        assert_eq!(hongguo["x-neptune"], "-8|50:51:59:30:40:47:49:39");
    }
}
