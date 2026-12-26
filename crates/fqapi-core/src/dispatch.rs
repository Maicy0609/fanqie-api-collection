//! The single request dispatcher shared by the FFI bridge and the loopback
//! HTTP adapter. Port of `router.go` `Server.ServeHTTP`.
//!
//! Architecture decision and consequences:
//! .agents/notes/implemented/architecture/2026-09-23-rust-native-core-migration.md
//!
//! There is exactly one business implementation: Flutter reaches it over
//! flutter_rust_bridge and external HTTP clients (Legado book sources, local
//! tooling) reach it over the loopback adapter.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::endpoints::{router, Params, RawOut, Server};
use crate::error::ApiError;

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub body: Vec<u8>,
    /// Request headers, lower-cased by the adapter. Only the static file path
    /// consumes them today (Range/HEAD); business endpoints are unaffected.
    pub headers: Vec<(String, String)>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Response body: either bytes already in memory, or a byte range of a file
/// the loopback adapter streams without reading it into memory.
#[derive(Debug, Clone)]
pub enum ResponseBody {
    Bytes(Vec<u8>),
    File {
        path: PathBuf,
        offset: u64,
        length: u64,
        total: u64,
    },
    /// A byte range of a CENC-encrypted cache file, to be transformed with
    /// the file's index and content key while it is materialised/streamed
    /// (P1-7): the bytes on disk stay encrypted, the decrypted view exists
    /// only in the response.
    FileDecrypted {
        path: PathBuf,
        offset: u64,
        length: u64,
        total: u64,
        index: std::sync::Arc<crate::endpoints::video::CencIndex>,
        key: Vec<u8>,
    },
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: ResponseBody,
}

const JSON_CT: &str = "application/json; charset=utf-8";

impl Response {
    pub fn json(status: u16, value: &serde_json::Value) -> Self {
        Response {
            status,
            content_type: JSON_CT.to_string(),
            headers: Vec::new(),
            body: ResponseBody::Bytes(serde_json::to_vec(value).unwrap_or_default()),
        }
    }

    pub fn text(status: u16, content_type: impl Into<String>, body: Vec<u8>) -> Self {
        Response {
            status,
            content_type: content_type.into(),
            headers: Vec::new(),
            body: ResponseBody::Bytes(body),
        }
    }

    pub fn not_found(message: String) -> Self {
        Response::json(404, &json!({ "success": false, "error": message }))
    }

    /// Materialises the body into bytes. Used by the FFI transport and by
    /// tests; the loopback adapter streams `File` bodies instead.
    pub async fn into_bytes(self) -> Result<Vec<u8>, String> {
        match self.body {
            ResponseBody::Bytes(b) => Ok(b),
            ResponseBody::File {
                path,
                offset,
                length,
                ..
            } => {
                if length > crate::static_files::FFI_BODY_LIMIT {
                    return Err(format!(
                        "resource too large for the in-process transport: {length} bytes"
                    ));
                }
                read_range(&path, offset, length).await
            }
            ResponseBody::FileDecrypted {
                path,
                offset,
                length,
                index,
                key,
                ..
            } => {
                if length > crate::static_files::FFI_BODY_LIMIT {
                    return Err(format!(
                        "resource too large for the in-process transport: {length} bytes"
                    ));
                }
                let mut buf = read_range(&path, offset, length).await?;
                crate::endpoints::video::apply_cenc_index(&mut buf, offset, &index, &key)?;
                Ok(buf)
            }
        }
    }
}

async fn read_range(path: &Path, offset: u64, length: u64) -> Result<Vec<u8>, String> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("open {}: {e}", path.display()))?;
    if offset > 0 {
        file.seek(std::io::SeekFrom::Start(offset))
            .await
            .map_err(|e| e.to_string())?;
    }
    let mut out = vec![0u8; length as usize];
    file.read_exact(&mut out).await.map_err(|e| e.to_string())?;
    Ok(out)
}

/// Routes whose handler reads the POST body rather than URL/query arguments.
const ACCOUNT_HISTORY_PATH: &str = "/api/v1/account/fanqie/history";
const ACCOUNT_LIBRARY_PATH: &str = "/api/v1/account/fanqie/library";

/// Largest body the account routes accept. Both handlers reject anything
/// above this, so the loopback adapter refuses it before buffering.
pub const ACCOUNT_REQUEST_BODY_LIMIT: usize = 16 * 1024;

/// Routes that read the request body. The loopback adapter retains and
/// forwards the body for exactly these paths; every other route ignores
/// bodies, so draining them is enough.
pub fn request_body_limit(path: &str) -> Option<usize> {
    if path == ACCOUNT_HISTORY_PATH
        || path == ACCOUNT_LIBRARY_PATH
        || crate::endpoints::account_write::Action::from_path(path).is_some()
        || crate::endpoints::account_bookmark::Action::from_path(path).is_some()
    {
        return Some(ACCOUNT_REQUEST_BODY_LIMIT);
    }
    // Search/AI POST surfaces accept their parameters as a JSON body
    // as well as query (2026-12-26 live test: a JSON body was silently
    // ignored and the route answered "missing parameter"). Comment /
    // interactive writes keep the query-only contract.
    if path.starts_with("/api/v1/search/") {
        let params = Params::parse("");
        return match router::match_rest_path(path, &params) {
            Some(m) if DEVICE_BOUND_POST_APIS.contains(&m.api) => Some(ACCOUNT_REQUEST_BODY_LIMIT),
            _ => None,
        };
    }
    None
}

/// Merge a JSON-object POST body into route params for search/AI
/// POST surfaces. Scalar values only (string/number/bool); body wins
/// over query on the same key. Anything else is a local 400 so a
/// malformed body never turns into a half-empty upstream call.
// Response is the crate-wide error type; boxing it here only for
// clippy would churn every caller of the dispatch helpers.
#[allow(clippy::result_large_err)]
fn merge_json_body(params: &mut Params, body: &[u8]) -> Result<(), Response> {
    if body.is_empty() {
        return Ok(());
    }
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|_| {
        Response::json(
            400,
            &json!({ "success": false, "error": "请求 body 不是合法 JSON" }),
        )
    })?;
    let Some(object) = value.as_object() else {
        return Err(Response::json(
            400,
            &json!({ "success": false, "error": "请求 body 必须是 JSON 对象" }),
        ));
    };
    if object.len() > 64 {
        return Err(Response::json(
            400,
            &json!({ "success": false, "error": "请求 body 字段过多" }),
        ));
    }
    for (key, value) in object {
        if key.len() > 64 || key.starts_with('_') {
            continue;
        }
        let text = match value {
            serde_json::Value::String(v) => v.clone(),
            serde_json::Value::Number(v) => v.to_string(),
            serde_json::Value::Bool(v) => v.to_string(),
            serde_json::Value::Null => continue,
            _ => {
                return Err(Response::json(
                    400,
                    &json!({ "success": false, "error": "请求 body 字段必须是标量" }),
                ))
            }
        };
        if text.len() > 8192 {
            return Err(Response::json(
                400,
                &json!({ "success": false, "error": "请求 body 字段过长" }),
            ));
        }
        params.set(key, text);
    }
    Ok(())
}

/// APIs whose handler submits an upstream POST under the device identity:
/// user-action writes (comments add / digg / reply; the danmaku add route
/// reuses `playlet_comment_add`) plus the P2 search/AI POST surfaces. The
/// loopback adapter is callable by other local HTTP clients, so a GET must
/// never turn into an upstream POST just because the path matched one of
/// these, and `--anonymous-read` must not open them. New device-bound POST
/// routes must be added here and to the contract test; the list lives apart
/// from router.rs's route table on purpose — see
/// .agents/notes/implemented/bug-fix/2026-09-28-loopback-write-methods.md.
///
/// Membership here is *not* the account-write gate: only the
/// `STORED_COOKIE_APIS` subset is login-bound (shell requires
/// `--account=write` plus a stored cookie). The search/AI surfaces inject
/// no cookie, so gating them on account-write would only make them
/// unreachable for no upstream benefit.
const DEVICE_BOUND_POST_APIS: &[&str] = &[
    "playlet_comment_add",
    "playlet_comment_digg",
    "playlet_comment_reply",
    "interactive_series_action",
    "interactive_series_progress_reset",
    // P2 搜索/AI 上游 POST 面（独立维护新增）：vision 与 AI 会话读面
    // 虽是读，本地也只认 POST；写面发消息/清会话/删消息/反馈与
    // 答案卡生成都以设备身份提交，GET 不得触发上游 POST。
    "search_vision",
    "ai_search_conversation_info",
    "ai_search_latest_messages",
    "ai_search_load_more_messages",
    "ai_search_post_chat_event",
    "ai_search_im_chat_event",
    "ai_search_clear_messages",
    "ai_search_delete_message_range",
    "ai_search_update_feedback",
    "ai_answer_card_stream",
    "ai_dict_content_feedback",
];

/// APIs that may receive the operator's stored account cookie via the
/// shell's internal header: the login-bound writes (comment + interact).
/// The shell
/// only injects when account routes are enabled, and uses this same
/// predicate for its `--account=write` / stored-cookie gates.
const STORED_COOKIE_APIS: &[&str] = &[
    "playlet_comment_add",
    "playlet_comment_digg",
    "playlet_comment_reply",
    "interactive_series_action",
    "interactive_series_progress_reset",
];

/// Whether `path` may be handed the stored cookie by the shell.
/// Such routes can spend the operator's account upstream, so the
/// public shell keeps them token-gated even under `--anonymous-read`.
pub fn accepts_stored_cookie(path: &str) -> bool {
    let params = Params::parse("");
    match router::match_rest_path(path, &params) {
        Some(m) => STORED_COOKIE_APIS.contains(&m.api),
        None => false,
    }
}

/// Whether `path` addresses a device-bound POST route (see
/// `DEVICE_BOUND_POST_APIS`).
///
/// Plain read routes answer any local client without the capability, so that
/// external readers (Legado book sources, local tooling) can consume them.
/// These routes stay behind the capability: they submit upstream POSTs as
/// this installation's device identity, and a sibling app on the same phone
/// must not be able to post comments, danmaku or AI chat events on the
/// user's behalf.
pub fn requires_capability(path: &str) -> bool {
    // Experimental account writes post under the user's account; the
    // loopback adapter must never answer them without the capability.
    if crate::endpoints::account_write::Action::from_path(path).is_some()
        || crate::endpoints::account_bookmark::Action::is_write_path(path)
    {
        return true;
    }
    let params = Params::parse("");
    match router::match_rest_path(path, &params) {
        Some(m) => DEVICE_BOUND_POST_APIS.contains(&m.api),
        None => false,
    }
}

pub async fn dispatch(server: &Server, req: &Request) -> Response {
    let path = req.path.as_str();
    let ctx = &server.ctx;

    // Account credentials belong in a bounded POST body, never in route/query
    // parameters, endpoint error logs, or the anonymous rotating device pool.
    if path == ACCOUNT_HISTORY_PATH {
        return crate::endpoints::account_history::handle(ctx, req).await;
    }
    if path == ACCOUNT_LIBRARY_PATH {
        return crate::endpoints::account_library::handle(ctx, req).await;
    }
    if let Some(action) = crate::endpoints::account_write::Action::from_path(path) {
        return crate::endpoints::account_write::handle(ctx, req, action).await;
    }
    if let Some(action) = crate::endpoints::account_bookmark::Action::from_path(path) {
        return crate::endpoints::account_bookmark::handle(ctx, req, action).await;
    }

    if path == "/health" {
        let devices = ctx.pool.count().await;
        return Response::json(200, &json!({ "status": "ok", "devices": devices }));
    }

    // static file server for the runtime cache directory (manga images,
    // clear media, and — via the video hook — CENC-encrypted videos whose
    // ranges are decrypted on demand, P1-7)
    if !ctx.src_dir.is_empty() && (path == "/src" || path.starts_with("/src/")) {
        let rest = path.strip_prefix("/src/").unwrap_or("");
        if let Some(resp) = crate::endpoints::video::serve_src_file(&ctx.src_dir, rest, req).await {
            return resp;
        }
        return crate::static_files::serve(Path::new(&ctx.src_dir), rest, req).await;
    }

    let mut params = Params::parse(&req.query);
    let m = match router::match_rest_path(path, &params) {
        Some(m) => m,
        None => {
            if ctx.cfg.anti_crawler.enabled && !ctx.cfg.anti_crawler.redirect_url.is_empty() {
                // A 302 without Location is not a redirect; clients just show
                // the body. The URL stays in the body for the FFI transport,
                // which surfaces status and body only.
                let url = ctx.cfg.anti_crawler.redirect_url.clone();
                let mut response =
                    Response::text(302, "text/plain; charset=utf-8", url.clone().into_bytes());
                response.headers.push(("location".to_string(), url));
                return response;
            }
            log::debug!(
                "dispatch not_found path={}",
                crate::core_log::sanitize_log_text(path, 200)
            );
            return Response::json(
                404,
                &json!({ "success": false, "error": format!("not found: {path}") }),
            );
        }
    };
    params = m.params;
    // Internal keys are never caller input: strip any query-supplied
    // values, then fill the stored cookie only from the shell's internal
    // header (the shell removes the client's own header first).
    params.set(crate::endpoints::INTERNAL_COOKIE_KEY, "");
    if STORED_COOKIE_APIS.contains(&m.api) {
        if let Some(cookie) = req.header(crate::endpoints::INTERNAL_COOKIE_HEADER) {
            params.set(crate::endpoints::INTERNAL_COOKIE_KEY, cookie.to_string());
        }
    }

    // Method enforcement for device-bound POSTs: see DEVICE_BOUND_POST_APIS
    // and the note it references.
    if DEVICE_BOUND_POST_APIS.contains(&m.api) && !req.method.eq_ignore_ascii_case("POST") {
        log::warn!("api {} method_not_allowed method={}", m.api, req.method);
        let mut response = Response::json(
            405,
            &json!({ "success": false, "error": "method not allowed" }),
        );
        response
            .headers
            .push(("allow".to_string(), "POST".to_string()));
        return response;
    }

    if DEVICE_BOUND_POST_APIS.contains(&m.api) && req.path.starts_with("/api/v1/search/") {
        if let Err(response) = merge_json_body(&mut params, &req.body) {
            return response;
        }
        // Body must not smuggle internal keys either (search surfaces
        // never receive the stored cookie).
        params.set(crate::endpoints::INTERNAL_COOKIE_KEY, "");
    }

    // HTML page endpoints write their own response and bypass the envelope.
    if let Some(raw) = server.raw_handler(m.api) {
        return match raw(ctx, &params).await {
            Ok(RawOut {
                status,
                content_type,
                body,
            }) => {
                if status >= 500 {
                    log::error!("api {} raw status={status}", m.api);
                } else if status >= 400 {
                    log::warn!("api {} raw status={status}", m.api);
                }
                Response::text(status, content_type, body)
            }
            Err(e) => {
                log_api_error(m.api, &e);
                error_response(&e)
            }
        };
    }

    let Some(ep) = server.handler(m.api) else {
        return Response::json(
            404,
            &json!({ "success": false, "error": format!("unsupported api type: {}", m.api) }),
        );
    };

    // Sessions opened by recommend pagination are bound to the device that
    // opened them; pin it so page N+1 does not rotate to a different device.
    if let Some(pin) = router::pin_from_session(&mut params, &ctx.pool).await {
        params.set(crate::endpoints::INTERNAL_DEVICE_PIN_KEY, pin);
    }

    match ep(ctx, &params).await {
        Ok(mut data) => {
            // Upstream business rejections ride inside an HTTP 200
            // envelope (comment/list 110001, batch_full 110, search
            // 101144, device-bound write refusals): without this sniff
            // they left no trace at all and the access log showed a
            // green 200. Observation only - the envelope passes through
            // byte-identical, payload never logged.
            if let Some((code, message)) = crate::core_log::envelope_rejection(&data) {
                log::warn!(
                    "api {} upstream_rejected code={code} message={message}",
                    m.api
                );
            }
            data = ctx.filters.apply(path, data);
            Response::json(200, &data)
        }
        Err(e) => {
            log_api_error(m.api, &e);
            error_response(&e)
        }
    }
}

/// Business-failure trace, graded by status: a deterministic 400 (bad
/// input) is a warning, a 500 (upstream/parse failure) is an error, so
/// client noise cannot bury real faults at the same level.
fn log_api_error(api: &str, e: &ApiError) {
    let message = crate::core_log::sanitize_log_text(e.message(), 512);
    if e.status() >= 500 {
        log::error!("api {api} failed status={} error={message}", e.status());
    } else {
        log::warn!("api {api} failed status={} error={message}", e.status());
    }
}

fn error_response(e: &ApiError) -> Response {
    Response::json(
        e.status(),
        &json!({ "success": false, "error": e.message() }),
    )
}

/// Minimal extension table for the bundled Web UI assets.
pub fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "ico" => "image/x-icon",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "mp4" => "video/mp4",
        "m4s" => "video/iso.segment",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}
