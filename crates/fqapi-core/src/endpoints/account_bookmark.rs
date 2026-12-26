//! Account bookmarks / underlines / notes and excerpt history.
//!
//! Recipe evidence: static analysis of the official com.dragon.read
//! 7.4.7.32 APK (2026-12-26, dex strings + request-model fields and
//! `@SerializedName` values only; no upstream code copied). The KMP RPC
//! layer pins `$GET /reading/reader/bookmark/list/`,
//! `$GET /reading/reader/bookmark/personal_list/`,
//! `$POST /reading/reader/bookmark/add|del|del_book|sync/` and
//! `$GET /reading/bookapi/excerpt/history/v:version/`; request models
//! are `ListBookmarkRequest{book_id,limit,offset,next_id}`,
//! `PersonalListBookmarkRequest{offset,limit}`,
//! `AddBookmarkRequest{bookmark_data:[ApiBookmarkData]}`,
//! `DelBookmarkRequest{bookmark_ids:[long]}`,
//! `DelBookmarkByBookRequest{book_ids:[long]}`,
//! `SyncBookmarkRequest{add_bookmark_data,del_bookmark_ids}` and an
//! empty `GetExcerptHistoryRequest` (zero serialized elements, so the
//! history read takes no pagination parameters). Enum values come from
//! the same models: bookmark_type content=1/chapter_end=2/picture=3,
//! bookmark_form_type bookmark=1/underline=2/notes=3,
//! line_type straight=0/wavy=1/marker=2.
//!
//! Reads follow the account-history pattern (default on, closed by
//! `--account=off`); writes are gated on `--account=write` exactly
//! like `account_write`, share its serialization/pacing gate, and are
//! never retried. The transport shape (reading724 query bag + signed
//! headers + cookie, GET fields in query, POST JSON body) mirrors the
//! already-verified account routes.
//!
//! Live-verified 2026-12-26 (real account, restored to baseline):
//! list/personal-list, bookmark/underline add+delete, notes sync-add;
//! entry `book_id`/`item_id` string encoding confirmed. The same pass
//! showed: enum fields go as numbers (their numeric-string
//! SerializedNames draw 101003), entries need `position_info_v2`
//! (derived in `entry_json`; without it pure-bookmark add fails
//! 101013 and notes sync-add is a silent no-op), and excerpt/history
//! returns 101116 SERVICE_ERROR for every variant tried
//! (`v:version` literal like the verified rank_list/bookshelf
//! routes, `v1`, `v`, minimal/full query bags, limit/offset, the
//! 74732 signed bag with cookie, and the web domain with the web
//! cookie; sibling excerpt/list answers code=0 without a cookie
//! and excerpt_page 101108, so auth/recipe are not the cause) —
//! judged an upstream outage/removal, kept at the official literal
//! path, semantics unverified. Sync-delete
//! was a no-op for server-assigned ids in every variant tried
//! (numeric/string ids, tombstone entry, client-generated id);
//! `bookmarks/delete` is the verified removal path.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::dispatch::{Request, Response};
use crate::endpoints::account_write::{numeric, valid_cookie, ACCOUNT_GATE};
use crate::endpoints::Ctx;
use crate::sign::Manager;
use crate::upstream::http::account_transport;

const APP_ORIGIN: &str = "https://api5-normal-sinfonlineb.fqnovel.com";
const RESPONSE_LIMIT: usize = 8 * 1024 * 1024;
/// Personal-list caller in the APK passes limit=20; keep that as the
/// default for both list reads and cap well below bulk-scrape sizes.
const DEFAULT_LIMIT: u32 = 20;
const MAX_LIMIT: u32 = 100;
const MAX_OFFSET: u32 = 100_000;
const MAX_BOOKMARK_ENTRIES: usize = 20;
const MAX_ID_LIST: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    BookmarkList,
    BookmarkPersonalList,
    ExcerptHistory,
    BookmarkAdd,
    BookmarkDelete,
    BookmarkDeleteBook,
    BookmarkSync,
}

impl Action {
    pub fn from_path(path: &str) -> Option<Self> {
        Some(match path {
            "/api/v1/account/fanqie/bookmarks/list" => Self::BookmarkList,
            "/api/v1/account/fanqie/bookmarks/personal-list" => Self::BookmarkPersonalList,
            "/api/v1/account/fanqie/excerpts/history" => Self::ExcerptHistory,
            "/api/v1/account/fanqie/bookmarks/add" => Self::BookmarkAdd,
            "/api/v1/account/fanqie/bookmarks/delete" => Self::BookmarkDelete,
            "/api/v1/account/fanqie/bookmarks/delete-book" => Self::BookmarkDeleteBook,
            "/api/v1/account/fanqie/bookmarks/sync" => Self::BookmarkSync,
            _ => return None,
        })
    }
    pub fn is_write(self) -> bool {
        matches!(
            self,
            Self::BookmarkAdd
                | Self::BookmarkDelete
                | Self::BookmarkDeleteBook
                | Self::BookmarkSync
        )
    }
    /// Whether `path` is one of the write routes (shell gate helper).
    pub fn is_write_path(path: &str) -> bool {
        Self::from_path(path).is_some_and(Self::is_write)
    }
    fn name(self) -> &'static str {
        match self {
            Self::BookmarkList => "bookmark_list",
            Self::BookmarkPersonalList => "bookmark_personal_list",
            Self::ExcerptHistory => "excerpt_history",
            Self::BookmarkAdd => "bookmark_add",
            Self::BookmarkDelete => "bookmark_delete",
            Self::BookmarkDeleteBook => "bookmark_delete_book",
            Self::BookmarkSync => "bookmark_sync",
        }
    }
    fn upstream_path(self) -> &'static str {
        match self {
            Self::BookmarkList => "/reading/reader/bookmark/list/",
            Self::BookmarkPersonalList => "/reading/reader/bookmark/personal_list/",
            Self::ExcerptHistory => "/reading/bookapi/excerpt/history/v:version/",
            Self::BookmarkAdd => "/reading/reader/bookmark/add/",
            Self::BookmarkDelete => "/reading/reader/bookmark/del/",
            Self::BookmarkDeleteBook => "/reading/reader/bookmark/del_book/",
            Self::BookmarkSync => "/reading/reader/bookmark/sync/",
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct BookmarkRequest {
    cookie: String,
    book_id: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
    next_id: Option<u64>,
    bookmark_data: Option<Vec<BookmarkEntry>>,
    bookmark_ids: Option<Vec<String>>,
    book_ids: Option<Vec<String>>,
    add_bookmark_data: Option<Vec<BookmarkEntry>>,
    del_bookmark_ids: Option<Vec<String>>,
}

/// Caller-facing subset of `ApiBookmarkData`. `item_info` is not
/// accepted (server-echo structure); `position_info_v2` is not
/// accepted either but is derived from `line_pos` in `entry_json`,
/// because upstream requires it on create (live-verified).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BookmarkEntry {
    book_id: String,
    item_id: String,
    bookmark_id: Option<u64>,
    bookmark_type: Option<u32>,
    bookmark_form_type: Option<u32>,
    line_type: Option<u32>,
    is_public: Option<bool>,
    hot_line_id: Option<u64>,
    item_version: Option<String>,
    modify_time: Option<u64>,
    notes: Option<String>,
    para_content: Option<String>,
    line_pos: Option<LinePos>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinePos {
    start_para_index: Option<u32>,
    end_para_index: Option<u32>,
    start_word_pos: Option<u32>,
    end_word_pos: Option<u32>,
    start_media_index: Option<u32>,
    end_media_index: Option<u32>,
}

fn response(status: u16, payload: Value) -> Response {
    let mut r = Response::json(status, &payload);
    r.headers.push(("cache-control".into(), "no-store".into()));
    r
}
fn failure(status: u16, message: &str) -> Response {
    // Static local message only, never the cookie or any body.
    if status >= 500 {
        log::error!("account_bookmark failed status={status} error={message}");
    } else {
        log::warn!("account_bookmark failed status={status} error={message}");
    }
    response(status, json!({"success": false, "error": message}))
}

struct UpstreamCall {
    method: &'static str,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
}

#[allow(clippy::result_large_err)]
fn bounded_limit_offset(input: &BookmarkRequest) -> Result<(u32, u32), Response> {
    let limit = input.limit.unwrap_or(DEFAULT_LIMIT);
    let offset = input.offset.unwrap_or(0);
    if limit == 0 || limit > MAX_LIMIT || offset > MAX_OFFSET {
        return Err(failure(400, "limit/offset 超出允许范围"));
    }
    Ok((limit, offset))
}

#[allow(clippy::result_large_err)]
fn id_list(values: Option<&Vec<String>>, field: &str) -> Result<Vec<i64>, Response> {
    let values = values
        .filter(|v| !v.is_empty() && v.len() <= MAX_ID_LIST)
        .ok_or_else(|| failure(400, &format!("{field} 必须是非空数字 id 数组")))?;
    values
        .iter()
        .map(|v| numeric(Some(v)).ok_or_else(|| failure(400, &format!("{field} 必须是数字 id"))))
        .collect()
}

/// Validates one caller entry and renders the upstream
/// `ApiBookmarkData` JSON. Every numeric/enum/text field is bounded
/// locally; nothing caller-supplied reaches upstream unchecked.
#[allow(clippy::result_large_err)]
fn entry_json(entry: &BookmarkEntry, now_ms: i64) -> Result<Value, Response> {
    let book_id =
        numeric(Some(&entry.book_id)).ok_or_else(|| failure(400, "book_id 必须是数字 id"))?;
    let item_id =
        numeric(Some(&entry.item_id)).ok_or_else(|| failure(400, "item_id 必须是数字 id"))?;
    let bookmark_id = entry.bookmark_id.unwrap_or(0);
    let hot_line_id = entry.hot_line_id.unwrap_or(0);
    if bookmark_id > i64::MAX as u64 || hot_line_id > i64::MAX as u64 {
        return Err(failure(400, "bookmark_id/hot_line_id 超出允许范围"));
    }
    let bookmark_type = entry.bookmark_type.unwrap_or(1);
    let form_type = entry.bookmark_form_type.unwrap_or(1);
    let line_type = entry.line_type.unwrap_or(0);
    if !matches!(bookmark_type, 1..=3) || !matches!(form_type, 1..=3) || !matches!(line_type, 0..=2)
    {
        return Err(failure(
            400,
            "bookmark_type/bookmark_form_type/line_type 超出官方枚举范围",
        ));
    }
    let item_version = entry.item_version.as_deref().unwrap_or("0");
    if item_version.len() > 128 || !item_version.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return Err(failure(400, "item_version 格式无效"));
    }
    // The official client stamps entries with the current time; a
    // caller-supplied value (sync of an older entry) must still be a
    // plausible past timestamp, never a far-future fabrication.
    let modify_time = match entry.modify_time {
        Some(0) | None => now_ms as u64,
        Some(t) if (946_684_800_000..=now_ms as u64 + 300_000).contains(&t) => t,
        Some(_) => return Err(failure(400, "modify_time 超出允许范围")),
    };
    let notes = entry.notes.as_deref().filter(|s| !s.trim().is_empty());
    if notes.is_some_and(|s| s.chars().count() > 500) {
        return Err(failure(400, "notes 过长"));
    }
    let para_content = entry
        .para_content
        .as_deref()
        .filter(|s| !s.trim().is_empty());
    if para_content.is_some_and(|s| s.chars().count() > 2000) {
        return Err(failure(400, "para_content 过长"));
    }
    let mut value = json!({
        "book_id": book_id.to_string(),
        "item_id": item_id.to_string(),
        "bookmark_id": bookmark_id,
        // Enums go as numbers despite their numeric-string
        // SerializedNames: live check 2026-12-26, string enums drew
        // 101003 PARAM_INVALID, numeric enums succeeded (with
        // position_info_v2 below).
        "bookmark_type": bookmark_type,
        "bookmark_form_type": form_type,
        "line_type": line_type,
        "is_public": entry.is_public.unwrap_or(false),
        "hot_line_id": hot_line_id,
        "item_version": item_version,
        "modify_time": modify_time,
    });
    if let Some(notes) = notes {
        value["notes"] = json!(notes);
    }
    // Live check 2026-12-26: entries without para_content/line_pos
    // fail upstream (101013) for every form type, including pure
    // bookmarks; reject locally with a clear message instead.
    let Some(content) = para_content else {
        return Err(failure(
            400,
            "para_content 必填（上游对无正文条目回 101013）",
        ));
    };
    value["para_content"] = json!(content);
    let Some(pos) = &entry.line_pos else {
        return Err(failure(400, "line_pos 必填（上游对无位置条目回 101013）"));
    };
    {
        let start_para = pos.start_para_index.unwrap_or(0);
        let end_para = pos.end_para_index.unwrap_or(start_para);
        let start_word = pos.start_word_pos.unwrap_or(0);
        let end_word = pos.end_word_pos.unwrap_or(start_word);
        let start_media = pos.start_media_index.unwrap_or(0);
        let end_media = pos.end_media_index.unwrap_or(start_media);
        if [
            start_para,
            end_para,
            start_word,
            end_word,
            start_media,
            end_media,
        ]
        .iter()
        .any(|v| *v > 100_000)
            || end_para < start_para
            || (end_para == start_para && end_word < start_word)
            || end_media < start_media
        {
            return Err(failure(400, "line_pos 超出允许范围或起止倒置"));
        }
        value["line_pos"] = json!({
            "start_para_index": start_para,
            "end_para_index": end_para,
            "start_word_pos": start_word,
            "end_word_pos": end_word,
            "start_media_index": start_media,
            "end_media_index": end_media,
        });
        // position_info_v2 is required upstream (see module docs);
        // derive it from line_pos the way server-echoed entries look:
        // container = paragraph, element offset = word pos,
        // element order = paragraph + 1.
        value["position_info_v2"] = json!({
            "start_container_index": start_para,
            "start_element_index": 0,
            "start_element_offset": start_word,
            "end_container_index": end_para,
            "end_element_index": 0,
            "end_element_offset": end_word,
            "order_info_v2": {
                "start_element_order": start_para + 1,
                "end_element_order": end_para + 1,
            },
        });
    }
    Ok(value)
}

#[allow(clippy::result_large_err)]
fn entries_json(entries: &[BookmarkEntry], now_ms: i64) -> Result<Vec<Value>, Response> {
    if entries.is_empty() || entries.len() > MAX_BOOKMARK_ENTRIES {
        return Err(failure(400, "bookmark_data 条数超出允许范围"));
    }
    entries.iter().map(|e| entry_json(e, now_ms)).collect()
}

/// Per-action field whitelist: a field that belongs to another
/// action is rejected, not silently ignored, so a caller bug cannot
/// smuggle an unchecked value past the bounded-input contract.
#[allow(clippy::result_large_err)]
fn reject_foreign_fields(action: Action, input: &BookmarkRequest) -> Result<(), Response> {
    let present: [(&str, bool); 9] = [
        ("book_id", input.book_id.is_some()),
        ("limit", input.limit.is_some()),
        ("offset", input.offset.is_some()),
        ("next_id", input.next_id.is_some()),
        ("bookmark_data", input.bookmark_data.is_some()),
        ("bookmark_ids", input.bookmark_ids.is_some()),
        ("book_ids", input.book_ids.is_some()),
        ("add_bookmark_data", input.add_bookmark_data.is_some()),
        ("del_bookmark_ids", input.del_bookmark_ids.is_some()),
    ];
    let allowed: &[&str] = match action {
        Action::BookmarkList => &["book_id", "limit", "offset", "next_id"],
        Action::BookmarkPersonalList => &["limit", "offset"],
        // GetExcerptHistoryRequest serializes zero fields; accepting
        // invented pagination parameters would be fabrication.
        Action::ExcerptHistory => &[],
        Action::BookmarkAdd => &["bookmark_data"],
        Action::BookmarkDelete => &["bookmark_ids"],
        Action::BookmarkDeleteBook => &["book_ids"],
        Action::BookmarkSync => &["add_bookmark_data", "del_bookmark_ids"],
    };
    if present
        .iter()
        .any(|(name, is_present)| *is_present && !allowed.contains(name))
    {
        return Err(failure(400, "该接口不接受请求中的部分字段"));
    }
    Ok(())
}

struct Prepared {
    method: &'static str,
    query_fields: Vec<(&'static str, String)>,
    body: Option<Vec<u8>>,
}

/// Validates the caller input and renders the fixed upstream recipe
/// (method, GET query fields, POST JSON body). Runs before any
/// device is taken from the pool, so rejected input never registers
/// or spends a device identity. No caller URL/path/header is
/// accepted; every recipe is pinned here.
#[allow(clippy::result_large_err)]
fn prepare(action: Action, input: &BookmarkRequest, now_ms: i64) -> Result<Prepared, Response> {
    reject_foreign_fields(action, input)?;
    let (method, query_fields, body) = match action {
        Action::BookmarkList => {
            let book_id = numeric(input.book_id.as_deref())
                .ok_or_else(|| failure(400, "book_id 必须是数字 id"))?;
            let (limit, offset) = bounded_limit_offset(input)?;
            let next_id = input.next_id.unwrap_or(0);
            if next_id > i64::MAX as u64 {
                return Err(failure(400, "next_id 超出允许范围"));
            }
            (
                "GET",
                vec![
                    ("book_id", book_id.to_string()),
                    ("limit", limit.to_string()),
                    ("offset", offset.to_string()),
                    ("next_id", next_id.to_string()),
                ],
                None,
            )
        }
        Action::BookmarkPersonalList => {
            let (limit, offset) = bounded_limit_offset(input)?;
            (
                "GET",
                vec![("offset", offset.to_string()), ("limit", limit.to_string())],
                None,
            )
        }
        Action::ExcerptHistory => ("GET", Vec::new(), None),
        Action::BookmarkAdd => {
            let entries = input
                .bookmark_data
                .as_deref()
                .ok_or_else(|| failure(400, "缺少 bookmark_data"))?;
            let payload = json!({"bookmark_data": entries_json(entries, now_ms)?});
            (
                "POST",
                Vec::new(),
                Some(serde_json::to_vec(&payload).unwrap_or_default()),
            )
        }
        Action::BookmarkDelete => {
            let ids = id_list(input.bookmark_ids.as_ref(), "bookmark_ids")?;
            let payload = json!({"bookmark_ids": ids});
            (
                "POST",
                Vec::new(),
                Some(serde_json::to_vec(&payload).unwrap_or_default()),
            )
        }
        Action::BookmarkDeleteBook => {
            let ids = id_list(input.book_ids.as_ref(), "book_ids")?;
            let payload = json!({"book_ids": ids});
            (
                "POST",
                Vec::new(),
                Some(serde_json::to_vec(&payload).unwrap_or_default()),
            )
        }
        Action::BookmarkSync => {
            let add = match input.add_bookmark_data.as_deref() {
                Some(entries) if !entries.is_empty() => entries_json(entries, now_ms)?,
                _ => Vec::new(),
            };
            let del = match input.del_bookmark_ids.as_ref() {
                Some(ids) if !ids.is_empty() => id_list(Some(ids), "del_bookmark_ids")?,
                _ => Vec::new(),
            };
            if add.is_empty() && del.is_empty() {
                return Err(failure(
                    400,
                    "sync 至少需要 add_bookmark_data 或 del_bookmark_ids 之一非空",
                ));
            }
            // The official request object always carries both lists.
            let payload = json!({"add_bookmark_data": add, "del_bookmark_ids": del});
            (
                "POST",
                Vec::new(),
                Some(serde_json::to_vec(&payload).unwrap_or_default()),
            )
        }
    };
    Ok(Prepared {
        method,
        query_fields,
        body,
    })
}

pub async fn handle(ctx: &Ctx, req: &Request, action: Action) -> Response {
    if action.is_write() && !ctx.account_write.load(std::sync::atomic::Ordering::SeqCst) {
        return failure(
            403,
            "account write is disabled (start with --account=write)",
        );
    }
    if req.method != "POST" {
        let mut r = failure(405, "请使用 POST");
        r.headers.push(("allow".into(), "POST".into()));
        return r;
    }
    if req.body.len() > crate::dispatch::ACCOUNT_REQUEST_BODY_LIMIT || !req.query.is_empty() {
        return failure(400, "账号接口参数无效或过长");
    }
    let input: BookmarkRequest = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => return failure(400, "账号接口参数无效"),
    };
    if !valid_cookie(input.cookie.trim()) {
        return failure(400, "未取得有效登录态，请重新在官方页面登录");
    }
    // Validate/render first: rejected input must not take (or
    // register) a device identity from the pool.
    let now_ms = crate::timeutil::now_secs() * 1000;
    let prepared = match prepare(action, &input, now_ms) {
        Ok(p) => p,
        Err(r) => return r,
    };
    // Signed App calls need a real device/iid pair (iid=0 is known to
    // be rejected on sibling account routes); never substitute one
    // silently under an account.
    let device = match ctx.pool.get().await {
        Ok(d) => (d.device_id.clone(), d.install_id.clone()),
        Err(_) => return failure(503, "书签接口所需设备不可用"),
    };
    let app_origin = ctx
        .account_origin_override
        .clone()
        .unwrap_or_else(|| APP_ORIGIN.into());
    let mut params =
        crate::endpoints::Params::from_pairs(crate::endpoints::base::reading724_params());
    params.set("device_id", device.0.as_str());
    params.set("iid", device.1.as_str());
    for (key, value) in &prepared.query_fields {
        params.set(key, value.as_str());
    }
    let query = params.encoded();
    let mut headers = vec![
        (
            "User-Agent".into(),
            crate::endpoints::base::UA_DRAGON.into(),
        ),
        ("Cookie".into(), input.cookie.trim().to_owned()),
    ];
    headers.extend(Manager::new().generate_headers(&query, prepared.body.as_deref()));
    if prepared.body.is_some() {
        headers.push((
            "Content-Type".into(),
            "application/json; charset=utf-8".into(),
        ));
    }
    let call = UpstreamCall {
        method: prepared.method,
        url: format!("{app_origin}{}?{query}", action.upstream_path()),
        headers,
        body: prepared.body,
    };

    // Writes share account_write's gate: one account action at a time
    // across both families, pacing enforced, guard covering the
    // upstream call. Reads stay ungated like history/library.
    let mut gate = if action.is_write() {
        let gate = ACCOUNT_GATE.lock().await;
        if ctx.account_write_pacing_ms > 0
            && gate.is_some_and(|t| {
                t.elapsed() < std::time::Duration::from_millis(ctx.account_write_pacing_ms)
            })
        {
            return failure(
                429,
                "账号操作限速：串行执行且两次至少间隔 1 秒，禁止批量/高频",
            );
        }
        Some(gate)
    } else {
        None
    };
    if let Some(gate) = gate.as_mut() {
        **gate = Some(std::time::Instant::now());
    }

    let client = match account_transport() {
        Ok(c) => c,
        Err(_) => return failure(503, "无法初始化账号连接"),
    };
    let upstream = match call.body {
        Some(body) => {
            client
                .request_body_bounded(call.method, &call.url, &call.headers, body, RESPONSE_LIMIT)
                .await
        }
        None => {
            client
                .request_bounded(call.method, &call.url, &call.headers, RESPONSE_LIMIT)
                .await
        }
    };
    let upstream = match upstream {
        Ok(u) => u,
        Err(_) => {
            log::warn!(
                "account_bookmark action={} upstream_status=0 kind=transport",
                action.name(),
            );
            return response(
                200,
                json!({"code":0,"action":action.name(),
                       "upstream_status":0,"payload":null,"error":"无法连接番茄上游"}),
            );
        }
    };
    let payload: Value = match serde_json::from_slice(&upstream.body) {
        Ok(v) => v,
        Err(_) => {
            log::warn!(
                "account_bookmark action={} upstream_status={} kind=non_json body_len={}",
                action.name(),
                upstream.status,
                upstream.body.len()
            );
            return response(
                200,
                json!({"code":0,"action":action.name(),
                       "upstream_status":upstream.status,"payload":null,
                       "error":"番茄响应不是受支持的 JSON 数据"}),
            );
        }
    };
    if upstream.status != 200 {
        log::warn!(
            "account_bookmark action={} upstream_status={} kind=http_status",
            action.name(),
            upstream.status
        );
    } else if let Some((code, message)) = crate::core_log::envelope_rejection(&payload) {
        log::warn!(
            "account_bookmark action={} upstream_status={} upstream_rejected code={code} message={message}",
            action.name(),
            upstream.status
        );
    }
    let resp = response(
        200,
        json!({"code":0,"action":action.name(),
               "upstream_status":upstream.status,"payload":payload}),
    );
    drop(gate); // serialization covers the whole upstream call
    resp
}
