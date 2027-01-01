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
    /// v04.04.05 generation: long x-argus bean + long x-ladon.
    #[default]
    Legacy,
    /// v04.10.03 generation (APK 7.4.7.32): the six-header envelope in
    /// `v041003`. Opt-in via `FQ_SIGN_PROFILE=v041003` until it has been
    /// live-verified; not yet the default.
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
                Ok("v041003") => SignProfile::V041003,
                _ => SignProfile::Legacy,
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
            && self.aid_from_query(query_string) == 1967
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
                }
            }
        }

        // The v04.10.03 native signer only emits its six headers when the
        // query carries aid; without aid it answers X-Neptune only, which
        // we do not reproduce, so those requests (and registration, which
        // pins Legacy explicitly) keep the legacy envelope. The recovered
        // constants (license, SIGN_KEY) are the fanqie app's (aid=1967);
        // other apps' bags (e.g. aid=8662 video detail) signed with them
        // get an empty upstream response (verified 2026-12-31), so they
        // stay on the legacy envelope too.
        if self.profile == SignProfile::V041003
            && aid == 1967
            && query_param(query_string, "aid").is_some()
        {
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
    fn v041003_profile_only_signs_the_fanqie_aid() {
        let fanqie = header_names("aid=1967&device_id=7501234567890");
        assert!(fanqie.iter().any(|name| name == "x-medusa"));
        assert!(fanqie.iter().any(|name| name == "x-helios"));

        // aid=8662 bags (video detail) signed with the fanqie constants get
        // an empty upstream response; they must keep the legacy envelope.
        let other_app = header_names("aid=8662&device_id=7501234567890");
        assert!(!other_app.iter().any(|name| name == "x-medusa"));
        assert!(!other_app.iter().any(|name| name == "x-helios"));
        assert!(other_app.iter().any(|name| name == "x-argus"));

        let no_aid = header_names("device_id=7501234567890");
        assert!(!no_aid.iter().any(|name| name == "x-medusa"));
    }
}
