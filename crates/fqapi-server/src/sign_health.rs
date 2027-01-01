//! Background signature health self-check.
//!
//! When the upstream rotates signing keys or tightens acceptance, requests
//! start coming back empty/rejected with no local error - the service looks
//! "broken" with nothing in the log pointing at the signature. This probe
//! periodically runs one anonymous read-only request through the normal
//! dispatch path (so it exercises the current sign profile end to end) and
//! records a coarse verdict exposed on `/healthz` and `/readyz` as
//! `sign_health`: `unknown` (not probed yet, or only inconclusive results),
//! `ok`, or `degraded` (repeated rejections - try `FQ_SIGN_PROFILE=legacy`).
//!
//! The probe is deliberately gentle: serial, one request per round, a long
//! interval when healthy, and it never blocks or fails normal traffic.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fqapi_core::dispatch::{self, Request};
use fqapi_core::endpoints::Server;

/// Healthy cadence. Signing acceptance does not flip minute to minute, and
/// every probe spends upstream quota, so hours are the right scale.
const OK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// After a rejection, confirm sooner - but still serial and spaced, so a
/// signature outage does not turn into a probe storm.
const RETRY_INTERVAL: Duration = Duration::from_secs(60);
/// Rejections in a row before the verdict flips to `degraded`. One empty
/// reply can be a transient upstream hiccup; three spaced ones is a pattern.
const DEGRADED_AFTER: u32 = 3;
/// Wait for the device pool before the first probe; signing needs a device.
const POOL_POLL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignHealth {
    Unknown,
    Ok,
    Degraded,
}

impl SignHealth {
    pub fn as_str(self) -> &'static str {
        match self {
            SignHealth::Unknown => "unknown",
            SignHealth::Ok => "ok",
            SignHealth::Degraded => "degraded",
        }
    }
}

/// What one probe round concluded. `Inconclusive` (network error, garbled
/// body) must not condemn the signature: a dead network looks exactly like
/// a rejected signature from here, and only one of them is fixed by
/// switching profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Healthy,
    Rejected,
    Inconclusive,
}

/// Classify an upstream reply body. `code == 0` means the signature was
/// accepted. An empty body is the historical shape of a signature rejection
/// on this upstream. A non-zero business code also means the request was
/// answered rather than accepted, so it counts as a rejection - the probe
/// query is fixed and known-good, so a business refusal is not expected.
/// Anything unparseable is inconclusive rather than a verdict.
fn classify(body: &[u8]) -> Outcome {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Outcome::Rejected;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Outcome::Inconclusive;
    };
    match value.get("code").and_then(serde_json::Value::as_i64) {
        Some(0) => Outcome::Healthy,
        Some(_) => Outcome::Rejected,
        None => Outcome::Inconclusive,
    }
}

#[derive(Debug)]
struct Inner {
    status: SignHealth,
    consecutive_rejections: u32,
}

/// Shared verdict, read by the health routes and written by the probe task.
#[derive(Debug)]
pub struct SignHealthState {
    inner: Mutex<Inner>,
}

impl Default for SignHealthState {
    fn default() -> Self {
        SignHealthState {
            inner: Mutex::new(Inner {
                status: SignHealth::Unknown,
                consecutive_rejections: 0,
            }),
        }
    }
}

impl SignHealthState {
    pub fn status(&self) -> SignHealth {
        match self.inner.lock() {
            Ok(guard) => guard.status,
            Err(_) => SignHealth::Unknown,
        }
    }

    /// Fold one probe outcome into the verdict. Returns the new status so
    /// the caller can log transitions.
    fn record(&self, outcome: Outcome) -> SignHealth {
        let Ok(mut inner) = self.inner.lock() else {
            return SignHealth::Unknown;
        };
        match outcome {
            Outcome::Healthy => {
                inner.consecutive_rejections = 0;
                inner.status = SignHealth::Ok;
            }
            Outcome::Rejected => {
                inner.consecutive_rejections = inner.consecutive_rejections.saturating_add(1);
                if inner.consecutive_rejections >= DEGRADED_AFTER {
                    inner.status = SignHealth::Degraded;
                }
            }
            // Keep whatever verdict we had; a network blip neither proves
            // nor disproves signature acceptance.
            Outcome::Inconclusive => {}
        }
        inner.status
    }
}

/// One probe round: an anonymous search through the normal dispatch path.
/// Search is the lightest read-only surface that carries the full signed
/// envelope; the query is a fixed common title so a business refusal is
/// not expected.
async fn probe_once(server: &Server) -> Outcome {
    let request = Request {
        method: "GET".to_string(),
        path: "/api/v1/search".to_string(),
        query: "query=%E5%89%91%E6%9D%A5".to_string(),
        ..Default::default()
    };
    match dispatch::dispatch(server, &request)
        .await
        .into_bytes()
        .await
    {
        Ok(body) => classify(&body),
        Err(_) => Outcome::Inconclusive,
    }
}

/// Spawn the probe loop. `enabled` is false when the upstream origin is
/// redirected for offline testing: probing a mock says nothing about the
/// real signature, and the verdict stays `unknown`.
pub fn spawn(server: Arc<Server>, state: Arc<SignHealthState>, enabled: bool) {
    if !enabled {
        return;
    }
    tokio::spawn(async move {
        // First probe only once a device exists to sign with.
        while server.ctx.pool.count().await == 0 {
            tokio::time::sleep(POOL_POLL).await;
        }
        loop {
            let before = state.status();
            let outcome = probe_once(&server).await;
            let after = state.record(outcome);
            match (outcome, after) {
                (Outcome::Rejected, SignHealth::Degraded) if before != SignHealth::Degraded => {
                    log::warn!(
                        "sign health check: upstream repeatedly rejected signed requests; \
                         the signature may have rotated - try FQ_SIGN_PROFILE=legacy \
                         and restart"
                    );
                }
                (Outcome::Healthy, _) if before == SignHealth::Degraded => {
                    log::info!("sign health check: upstream accepts signed requests again");
                }
                _ => {}
            }
            let wait = match outcome {
                Outcome::Rejected if after != SignHealth::Degraded => RETRY_INTERVAL,
                _ => OK_INTERVAL,
            };
            tokio::time::sleep(wait).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{classify, Outcome, SignHealth, SignHealthState, DEGRADED_AFTER};

    #[test]
    fn code_zero_is_healthy() {
        assert_eq!(classify(br#"{"code":0,"data":{}}"#), Outcome::Healthy);
    }

    #[test]
    fn empty_and_refused_bodies_are_rejections() {
        assert_eq!(classify(b""), Outcome::Rejected);
        assert_eq!(classify(b"  \n"), Outcome::Rejected);
        assert_eq!(classify(br#"{"code":110001}"#), Outcome::Rejected);
    }

    #[test]
    fn garbled_bodies_are_inconclusive_not_rejections() {
        assert_eq!(classify(b"<html>502</html>"), Outcome::Inconclusive);
        assert_eq!(classify(br#"{"data":{}}"#), Outcome::Inconclusive);
        assert_eq!(classify(br#"{"code":"0"}"#), Outcome::Inconclusive);
    }

    #[test]
    fn degraded_only_after_repeated_rejections() {
        let state = SignHealthState::default();
        assert_eq!(state.status(), SignHealth::Unknown);
        for _ in 1..DEGRADED_AFTER {
            assert_eq!(state.record(Outcome::Rejected), SignHealth::Unknown);
        }
        assert_eq!(state.record(Outcome::Rejected), SignHealth::Degraded);
    }

    #[test]
    fn healthy_resets_and_inconclusive_keeps_the_verdict() {
        let state = SignHealthState::default();
        for _ in 0..DEGRADED_AFTER {
            state.record(Outcome::Rejected);
        }
        assert_eq!(state.status(), SignHealth::Degraded);
        // A network error must not clear (or set) the verdict.
        assert_eq!(state.record(Outcome::Inconclusive), SignHealth::Degraded);
        assert_eq!(state.record(Outcome::Healthy), SignHealth::Ok);
        assert_eq!(state.record(Outcome::Inconclusive), SignHealth::Ok);
        // One rejection after recovery does not flip straight back.
        assert_eq!(state.record(Outcome::Rejected), SignHealth::Ok);
    }
}
