//! Bearer-token authentication for the public listener.
//!
//! Upstream's loopback adapter guards the device-bound write routes with a
//! per-launch capability, because "same phone, other app" was the threat model
//! and read routes had to stay open for external readers. On a public listener
//! that model is backwards: whoever can reach the port can spend this host's
//! device identities. So the default is inverted - dispatch routes and
//! `/metrics` need a token, and `--anonymous-read` is the explicit opt-out for
//! readers such as Legado book sources. That opt-out is path-based, not
//! method-based: everything except the families below is opened, including
//! `/metrics`, the core `/health` route and unknown paths.
//!
//! Three route families keep requiring a token even under `--anonymous-read`:
//!
//! * `/api/v1/account/*` forwards a user's upstream cookie, which must never be
//!   reachable by an unauthenticated caller;
//! * the device-bound POST routes (`fqapi_core::dispatch::requires_capability`)
//!   post comments, danmaku and AI chat events as this installation's
//!   device identity;
//! * `/src/*` is the decrypted content itself, not metadata.
//!
//! `/src/*` additionally accepts the token as a `?token=` query parameter. An
//! `<img>` or `<video>` tag cannot send an `Authorization` header, and the
//! alternative - rewriting `/src/` paths in responses into signed URLs - would
//! break the existing client, which recognises media by that exact prefix
//! (`fqapp/lib/services/episode_source_cache.dart`). The cost is that the token
//! can appear in a browser's history or a proxy log; responses therefore carry
//! `Referrer-Policy: no-referrer` and `Cache-Control: private, max-age=3661`,
//! and the query
//! form is accepted for media paths only.

use axum::extract::{Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use fqapi_core::dispatch::{accepts_stored_cookie, requires_capability};
use fqapi_core::endpoints::Params;

use crate::http::{is_media_path, json_error, AppState};

pub async fn require_token(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_string();
    // Account writes, bookmark writes and the login-bound writes
    // (comment + interact)
    // share the switch, and --account=off closes both families. The P2 search/AI POST
    // surfaces also require the capability/token (requires_capability)
    // but inject no cookie, so they are not account-write gated:
    // accepts_stored_cookie is exactly the login-bound subset.
    if (fqapi_core::endpoints::account_write::Action::from_path(&path).is_some()
        || fqapi_core::endpoints::account_bookmark::Action::is_write_path(&path)
        || accepts_stored_cookie(&path))
        && (!state.account_write || !state.account_routes)
    {
        log::warn!(
            "auth refused status=403 reason=account_write_disabled path={}",
            fqapi_core::core_log::sanitize_log_text(&path, 200)
        );
        return json_error(
            StatusCode::FORBIDDEN,
            "account write is disabled on this server",
        );
    }
    if accepts_stored_cookie(&path) && state.cookie_store.cookie().is_none() {
        // Login-bound writes would only earn an upstream 103006/101030;
        // refuse locally with guidance instead of spending the account.
        log::warn!(
            "auth refused status=400 reason=no_stored_cookie path={}",
            fqapi_core::core_log::sanitize_log_text(&path, 200)
        );
        return json_error(
            StatusCode::BAD_REQUEST,
            "no stored Fanqie cookie: log in via the admin page first",
        );
    }
    if path.starts_with("/api/v1/account/") && !state.account_routes {
        log::warn!(
            "auth refused status=403 reason=account_routes_disabled path={}",
            fqapi_core::core_log::sanitize_log_text(&path, 200)
        );
        // These routes forward a user's upstream cookie into this process.
        // Refusing them outright is stronger than requiring a token: a caller
        // that holds a token should not be able to reach them by accident.
        return json_error(
            StatusCode::FORBIDDEN,
            "account routes are disabled on this server",
        );
    }
    if !needs_token(&path, state.anonymous_read) {
        return next.run(request).await;
    }

    if let Some(presented) = presented_token(&request, &path) {
        // The store compares every entry without an early hit exit; entries
        // of a different length return immediately.
        if state.tokens.contains(&presented) {
            return next.run(request).await;
        }
    }

    log::warn!(
        "auth refused status=401 reason=bad_token path={}",
        fqapi_core::core_log::sanitize_log_text(&path, 200)
    );
    json_error(
        StatusCode::UNAUTHORIZED,
        "a valid API token is required for this route",
    )
}

fn needs_token(path: &str, anonymous_read: bool) -> bool {
    if path.starts_with("/api/v1/account/") {
        return true;
    }
    if is_media_path(path) {
        return true;
    }
    if requires_capability(path) {
        return true;
    }
    !anonymous_read
}

/// The credential this request presents, if any.
///
/// The query form is deliberately limited to media: accepting it anywhere would
/// turn every URL into a bearer credential.
fn presented_token(request: &Request, path: &str) -> Option<String> {
    if let Some(token) = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(bearer)
    {
        return Some(token.to_string());
    }
    if is_media_path(path) {
        let params = Params::parse(request.uri().query().unwrap_or(""));
        return params.get("token").map(str::to_string);
    }
    None
}

/// Extracts the token from `Bearer <token>`, scheme case-insensitively.
fn bearer(value: &str) -> Option<&str> {
    let (scheme, token) = value.trim().split_once(' ')?;
    if scheme.eq_ignore_ascii_case("bearer") {
        let token = token.trim();
        if !token.is_empty() {
            return Some(token);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_by_default() {
        assert!(needs_token("/api/v1/search", false));
        assert!(needs_token("/health", false));
    }

    #[test]
    fn anonymous_read_opens_plain_reads_only() {
        assert!(!needs_token("/api/v1/search", true));
        assert!(!needs_token("/api/v1/books/1/directory", true));
        // Device-bound writes stay closed.
        assert!(needs_token("/api/v1/series/1/comments/add", true));
        assert!(needs_token("/api/v1/comments/1/digg", true));
        assert!(needs_token("/api/v1/search/ai/post-chat-event", true));
        assert!(needs_token("/api/v1/search/vision", true));
        // ...but the search/AI POST surfaces are not login-bound, so the
        // account-write / stored-cookie gates must not close them.
        assert!(!accepts_stored_cookie("/api/v1/search/ai/post-chat-event"));
        assert!(accepts_stored_cookie("/api/v1/series/1/comments/add"));
        // Account routes carry a user cookie.
        assert!(needs_token("/api/v1/account/fanqie/library", true));
        assert!(needs_token("/api/v1/account/fanqie/history", true));
        assert!(needs_token("/api/v1/account/fanqie/shelf/add", true));
        assert!(needs_token("/api/v1/account/fanqie/recommend", true));
        assert!(needs_token("/api/v1/account/fanqie/bookmarks/list", true));
        assert!(needs_token("/api/v1/account/fanqie/bookmarks/add", true));
        assert!(needs_token("/api/v1/account/fanqie/excerpts/history", true));
    }

    #[test]
    fn capabilities_follow_the_default_token_policy() {
        assert!(needs_token("/api/v1/capabilities", false));
        assert!(!needs_token("/api/v1/capabilities", true));
    }

    #[test]
    fn cached_media_is_never_anonymous() {
        // `/src/*` is the decrypted content, not metadata: opening it with
        // `--anonymous-read` would publish every cached episode.
        assert!(needs_token("/src", true));
        assert!(needs_token("/src/clip.mp4", true));
        assert!(needs_token("/src/img_abc.jpg", true));
    }

    #[test]
    fn the_media_namespace_is_matched_exactly() {
        assert!(is_media_path("/src"));
        assert!(is_media_path("/src/"));
        assert!(is_media_path("/src/a.mp4"));
        // A prefix match without the separator would capture unrelated paths.
        assert!(!is_media_path("/srcx"));
        assert!(!is_media_path("/api/v1/src/a.mp4"));
        assert!(!is_media_path("/api/v1/search"));
    }

    #[test]
    fn bearer_scheme_is_case_insensitive_and_needs_a_value() {
        assert_eq!(bearer("Bearer abc"), Some("abc"));
        assert_eq!(bearer("bearer abc"), Some("abc"));
        assert_eq!(bearer("  Bearer   abc  "), Some("abc"));
        assert_eq!(bearer("Bearer "), None);
        assert_eq!(bearer("abc"), None);
        assert_eq!(bearer("Basic abc"), None);
    }
}
