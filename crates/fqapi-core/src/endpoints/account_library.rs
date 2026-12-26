//! Bounded, read-only account capture. Preserve original response JSON before
//! interpreting shelf membership, chapter order, or progress in the UI.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::dispatch::{Request, Response};
use crate::endpoints::Ctx;
use crate::sign::Manager;
use crate::upstream::http::account_transport;

const RESPONSE_LIMIT: usize = 8 * 1024 * 1024;
const ORIGIN: &str = "https://api5-normal-sinfonlineb.fqnovel.com";

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Resource {
    History,
    ShelfList,
    ShelfInfo,
    ProgressList,
    ProgressBatch,
    FolderList,
    FolderDetail,
    Topping,
    Tabs,
    ChaseList,
    ChaseShelf,
    ShelfCheck,
    ShelfPanel,
    ProgressRecent,
    ProgressReadItems,
    SubscribeList,
    UrgeGet,
    VideoShelfList,
    VideoShelfInfo,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureRequest {
    cookie: String,
    device_id: Option<String>,
    resource: Resource,
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    book_type: u32,
    #[serde(default)]
    book_ids: Vec<String>,
    folder_id: Option<String>,
    // Subscribe/urge/video-shelf reads (APK 7.4.7.32 RPC models,
    // static facts only). All optional; per-resource bounds below.
    limit: Option<u32>,
    tab_type: Option<u32>,
    book_id: Option<String>,
    item_id: Option<String>,
    urge_type: Option<u32>,
    target_user_id: Option<String>,
    count: Option<u32>,
}

fn response(status: u16, payload: Value) -> Response {
    let mut response = Response::json(status, &payload);
    response
        .headers
        .push(("cache-control".into(), "no-store".into()));
    response
}

fn failure(status: u16, message: &str) -> Response {
    // Account routes bypass dispatch's error log; static local message
    // only, never the cookie or any body.
    if status >= 500 {
        log::error!("account_library failed status={status} error={message}");
    } else {
        log::warn!("account_library failed status={status} error={message}");
    }
    response(status, json!({"success": false, "error": message}))
}

impl Resource {
    fn name(self) -> &'static str {
        match self {
            Resource::History => "history",
            Resource::ShelfList => "shelf_list",
            Resource::ShelfInfo => "shelf_info",
            Resource::ProgressList => "progress_list",
            Resource::ProgressBatch => "progress_batch",
            Resource::FolderList => "folder_list",
            Resource::FolderDetail => "folder_detail",
            Resource::Topping => "topping",
            Resource::Tabs => "tabs",
            Resource::ChaseList => "chase_list",
            Resource::ChaseShelf => "chase_shelf",
            Resource::ShelfCheck => "shelf_check",
            Resource::ShelfPanel => "shelf_panel",
            Resource::ProgressRecent => "progress_recent",
            Resource::ProgressReadItems => "progress_read_items",
            Resource::SubscribeList => "subscribe_list",
            Resource::UrgeGet => "urge_get",
            Resource::VideoShelfList => "video_shelf_list",
            Resource::VideoShelfInfo => "video_shelf_info",
        }
    }
}

fn capture_failure(
    resource: Resource,
    device_id: &str,
    upstream_status: u16,
    message: &str,
) -> Response {
    // The code:0 capture wrapper is the established contract; log the
    // failure it wraps so a refused capture is not indistinguishable
    // from an empty shelf. Keep the selected identity even when the
    // first upstream call fails so the next resource cannot silently
    // select a different pooled device.
    log::warn!(
        "account_library resource={} upstream_status={upstream_status} capture_failed error={message}",
        resource.name()
    );
    response(
        200,
        json!({
            "code": 0,
            "resource": resource,
            "device_id": device_id,
            "upstream_status": upstream_status,
            "payload": null,
            "error": message,
        }),
    )
}

fn numeric_id(value: &str) -> Option<i64> {
    if value.is_empty() || value.len() > 19 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse::<i64>().ok().filter(|id| *id > 0)
}

pub async fn handle(ctx: &Ctx, req: &Request) -> Response {
    if req.method != "POST" {
        let mut response = failure(405, "请使用 POST 采集书架数据");
        response.headers.push(("allow".into(), "POST".into()));
        return response;
    }
    if req.body.len() > crate::dispatch::ACCOUNT_REQUEST_BODY_LIMIT || !req.query.is_empty() {
        return failure(400, "书架采集参数无效或过长");
    }
    let input: CaptureRequest = match serde_json::from_slice(&req.body) {
        Ok(input) => input,
        Err(_) => return failure(400, "书架采集参数无效"),
    };
    let cookie = input.cookie.trim();
    let has_session = cookie.split(';').any(|part| {
        part.trim().split_once('=').is_some_and(|(key, value)| {
            matches!(key, "sessionid" | "sessionid_ss" | "sid_tt") && !value.is_empty()
        })
    });
    if cookie.is_empty()
        || cookie.len() > 12 * 1024
        || !cookie.bytes().all(|b| (0x20..=0x7e).contains(&b))
        || !has_session
    {
        return failure(400, "未取得有效登录态，请重新在官方页面登录");
    }
    if input.offset > 100_000
        || !matches!(input.book_type, 0..=6 | 35)
        || input.book_ids.len() > 50
        || input.book_ids.iter().any(|id| numeric_id(id).is_none())
        || input
            .folder_id
            .as_deref()
            .is_some_and(|id| numeric_id(id).is_none())
        || input
            .device_id
            .as_deref()
            .is_some_and(|id| numeric_id(id).is_none())
        || (matches!(
            input.resource,
            Resource::ProgressBatch | Resource::ShelfPanel
        ) && input.book_ids.is_empty())
        || (matches!(
            input.resource,
            Resource::ShelfCheck | Resource::ProgressReadItems
        ) && input.book_ids.len() != 1)
        || (matches!(input.resource, Resource::FolderDetail) && input.folder_id.is_none())
        // SubscribeListTabType enum values in the APK model are 1..=15;
        // the observed call sites use limit=15, tab_type 7/8.
        || input.limit.is_some_and(|v| !(1..=50).contains(&v))
        || input.tab_type.is_some_and(|v| !(1..=15).contains(&v))
        || input.urge_type.is_some_and(|v| v > 1)
        || input.count.is_some_and(|v| v > 500)
        || input
            .book_id
            .as_deref()
            .is_some_and(|id| numeric_id(id).is_none())
        || input
            .item_id
            .as_deref()
            .is_some_and(|id| numeric_id(id).is_none())
        || input
            .target_user_id
            .as_deref()
            .is_some_and(|id| numeric_id(id).is_none())
        || (matches!(input.resource, Resource::UrgeGet) && input.book_id.is_none())
    {
        return failure(400, "书架采集参数超出允许范围");
    }
    // An account capture retains one identity. Failure never silently rotates
    // a caller-pinned device, and cookie-bearing requests do not enter retries.
    let device = match input.device_id.as_deref() {
        Some(id) => ctx.pool.get_by_id(id).await,
        None => ctx.pool.get().await,
    };
    let device = match device {
        Ok(device) => device,
        Err(_) => return failure(503, "采集所需设备不可用，请重新开始采集"),
    };
    // Paths and methods come exclusively from the inspected official RPCs.
    // No caller-provided URL, path, method, or upstream headers are accepted.
    let (method, path) = match input.resource {
        Resource::History => ("GET", "/reading/bookapi/read_history/list/v1/"),
        Resource::ShelfList => ("GET", "/reading/bookapi/bookshelf/list/v1/"),
        Resource::ShelfInfo => ("GET", "/reading/bookapi/bookshelf/info/v1/"),
        Resource::ProgressList => ("GET", "/reading/bookapi/read_progress/list/v1/"),
        Resource::ProgressBatch => ("POST", "/reading/bookapi/read_progress/get/v1/"),
        Resource::FolderList => ("POST", "/reading/distribution/bookshelf_folder/list/v1/"),
        Resource::FolderDetail => ("POST", "/reading/distribution/bookshelf_folder/detail/v1/"),
        Resource::Topping => ("GET", "/reading/bookapi/bookshelf/topping/get/v1/"),
        Resource::Tabs => ("GET", "/reading/bookapi/bookshelf/tab/v1/"),
        // P1 chase/shelf/progress read faces. Paths, methods and request
        // models from com.dragon.read 7.4.7.32 static inspection
        // (RpcOperation annotations + SerializedName fields; facts only,
        // no upstream code): GetChaseBookRequest / ChaseBookUpdateRequset
        // / ReadHistoryRecentRequest carry no fields, BookShelfCheckBook
        // Request is {book_id, identify_data}, panel info takes
        // {book_list:[{book_id, book_type}]}, read_item_list takes
        // {book_type, book_id, clientItemProgressTime}. Live-verified
        // 2026-12-26: ReadingBookType in a JSON body must be a number
        // (0=Read .. 35) despite its numeric-string SerializedName —
        // the string form drew 100103 on read_item_list and silently
        // empty data on panel_info; numeric returns real rows.
        Resource::ChaseList => ("GET", "/reading/bookapi/chase_book/list/v1/"),
        Resource::ChaseShelf => ("GET", "/reading/bookapi/bookshelf/chase_book/v1/"),
        Resource::ShelfCheck => ("GET", "/reading/bookapi/bookshelf/check/v1/"),
        Resource::ShelfPanel => ("POST", "/reading/bookapi/bookshelf/panel_info/v1/"),
        Resource::ProgressRecent => ("GET", "/reading/bookapi/read_progress/recent/v1/"),
        Resource::ProgressReadItems => {
            ("POST", "/reading/bookapi/read_progress/read_item_list/v1/")
        }
        // APK 7.4.7.32 RpcOperation paths (v:version resolved to v1
        // like the shelf reads above); request-model fields become
        // query params. Not yet live-verified against a real account.
        Resource::SubscribeList => ("GET", "/reading/user/subscribe/list/v1/"),
        Resource::UrgeGet => ("GET", "/reading/ugc/urge_update/get/v1/"),
        Resource::VideoShelfList => ("GET", "/reading/bookapi/bookshelf/video/list/v1/"),
        Resource::VideoShelfInfo => ("GET", "/reading/bookapi/bookshelf/video/info/v1/"),
    };
    // Test harnesses point the account family at a local mock via
    // `account_origin_override` (same seam account_write honours);
    // production leaves it unset and uses the real origin.
    let origin = ctx.account_origin_override.as_deref().unwrap_or(ORIGIN);
    let mut url = match reqwest::Url::parse(&format!("{origin}{path}")) {
        Ok(url) => url,
        Err(_) => return failure(500, "书架采集接口配置无效"),
    };
    url.query_pairs_mut().extend_pairs([
        ("aid", "1967"),
        ("app_name", "novelapp"),
        ("device_platform", "android"),
        ("version_code", "73932"),
        ("version_name", "7.3.9.32"),
        ("device_id", device.device_id.as_str()),
        ("iid", device.install_id.as_str()),
    ]);
    let mut body = None;
    match input.resource {
        Resource::History => {
            url.query_pairs_mut().extend_pairs([
                ("book_type", input.book_type.to_string()),
                ("limit", "0".into()),
                ("offset", input.offset.to_string()),
                ("last_min_read_timestamp_ms", "0".into()),
                ("full_field", "true".into()),
                ("is_first_load", "true".into()),
                ("query_soft_deleted", "false".into()),
            ]);
        }
        Resource::ShelfList => {
            // count: upstream ui70/novel-core fc219f6 (GPL-3.0) shows an
            // optional count (1-20000); without it the shelf silently
            // truncates at 1000 rows. 5000 is a conservative cap well
            // above any real shelf while staying inside the proven range.
            url.query_pairs_mut()
                .extend_pairs([("server_time", "0"), ("count", "5000")]);
        }
        Resource::ProgressList => {
            // Single first page only. Do not claim completeness until each
            // content type's progress timestamp/pagination semantics are known.
            // Match the request model's absent optional type/timestamp fields;
            // use explicit per-type book IDs for complete batch enrichment.
            url.query_pairs_mut().append_pair("limit", "0");
        }
        Resource::ProgressBatch => {
            let ids: Vec<i64> = input
                .book_ids
                .iter()
                .filter_map(|id| numeric_id(id))
                .collect();
            let mut types = serde_json::Map::new();
            types.insert(input.book_type.to_string(), json!(ids));
            body = Some(json!({"book_ids": types}));
        }
        Resource::FolderList => {
            body = Some(json!({
                "offset": input.offset, "count": 50, "preview_items_limit": 50,
                "target_id": "", "has_detail": true
            }));
        }
        Resource::FolderDetail => {
            body = Some(json!({
                "folder_id": input.folder_id.as_deref().and_then(numeric_id),
                "offset": input.offset, "limit": 50, "target_id": "", "has_detail": true
            }));
        }
        Resource::Topping => {
            url.query_pairs_mut().append_pair("min_data_version", "0");
        }
        Resource::Tabs => {
            url.query_pairs_mut().append_pair("session_data", "");
        }
        Resource::ShelfInfo => {
            // Same count guard as ShelfList (see above).
            url.query_pairs_mut().append_pair("count", "5000");
        }
        Resource::ChaseList | Resource::ChaseShelf | Resource::ProgressRecent => {
            // Empty request models: the common query bag is the whole call.
        }
        Resource::ShelfCheck => {
            // identify_data is the shelf-row identity the app already
            // holds; a caller checking membership by id alone does not
            // have it, so only book_id is sent (optional in practice is
            // unverified - see the not-live-verified note above).
            url.query_pairs_mut()
                .append_pair("book_id", &input.book_ids[0]);
        }
        Resource::ShelfPanel => {
            let book_list: Vec<Value> = input
                .book_ids
                .iter()
                .filter_map(|id| numeric_id(id))
                .map(|id| json!({"book_id": id, "book_type": input.book_type}))
                .collect();
            body = Some(json!({"book_list": book_list}));
        }
        Resource::ProgressReadItems => {
            // clientItemProgressTime is the client's per-item progress
            // cache the app diffs against; an empty list asks for the
            // server's full read-item list for the book.
            body = Some(json!({
                "book_type": input.book_type,
                "book_id": input.book_ids[0],
                "clientItemProgressTime": [],
            }));
        }
        Resource::SubscribeList => {
            // GetUserSubscribeListRequest subset the official call
            // sites set (offset/limit/tab_type); the model's other
            // fields stay at their null/zero defaults and are omitted.
            url.query_pairs_mut().extend_pairs([
                ("offset", input.offset.to_string()),
                ("limit", input.limit.unwrap_or(15).to_string()),
                ("tab_type", input.tab_type.unwrap_or(7).to_string()),
            ]);
        }
        Resource::UrgeGet => {
            // GetUrgeUpdateListRequest: call sites set book_id+item_id
            // and leave urge_type at its 0 default (one site sets 1).
            url.query_pairs_mut().extend_pairs([
                ("book_id", input.book_id.clone().unwrap_or_default()),
                ("urge_type", input.urge_type.unwrap_or(0).to_string()),
            ]);
            if let Some(item_id) = &input.item_id {
                url.query_pairs_mut().append_pair("item_id", item_id);
            }
        }
        Resource::VideoShelfList => {
            // GetBookShelfVideoListRequest has only target_user_id
            // (null default = own shelf); omit when not given.
            if let Some(target) = &input.target_user_id {
                url.query_pairs_mut().append_pair("target_user_id", target);
            }
        }
        Resource::VideoShelfInfo => {
            // GetBookShelfVideoInfoRequest; one official path sends
            // the all-default request (count/offset 0, no target).
            url.query_pairs_mut().extend_pairs([
                ("count", input.count.unwrap_or(0).to_string()),
                ("offset", input.offset.to_string()),
            ]);
            if let Some(target) = &input.target_user_id {
                url.query_pairs_mut().append_pair("target_user_id", target);
            }
        }
    }
    let body = match body.map(|value| serde_json::to_vec(&value)).transpose() {
        Ok(body) => body,
        Err(_) => return failure(500, "无法构造书架采集请求"),
    };
    // Shared no-redirect transport: a collection run issues many requests and
    // must not rebuild the TLS client for each one.
    let client = match account_transport() {
        Ok(client) => client,
        Err(_) => return failure(503, "无法初始化书架采集连接"),
    };
    let mut headers = Manager::new().generate_headers(url.query().unwrap_or(""), body.as_deref());
    headers.push(("Cookie".into(), cookie.to_owned()));
    headers.push((
        "User-Agent".into(),
        crate::upstream::client::DEFAULT_USER_AGENT.into(),
    ));
    if body.is_some() {
        headers.push((
            "Content-Type".into(),
            "application/json; charset=utf-8".into(),
        ));
    }
    let upstream = match body {
        Some(body) => {
            client
                .request_body_bounded(method, url.as_str(), &headers, body, RESPONSE_LIMIT)
                .await
        }
        None => {
            client
                .request_bounded(method, url.as_str(), &headers, RESPONSE_LIMIT)
                .await
        }
    };
    let upstream = match upstream {
        Ok(upstream) => upstream,
        Err(_) => {
            return capture_failure(
                input.resource,
                &device.device_id,
                0,
                "无法读取番茄书架数据，请稍后重试",
            );
        }
    };
    // Preserve error JSON too: the archive must distinguish rejected,
    // unsupported, and empty resources without exposing response headers.
    let payload: Value = match serde_json::from_slice(&upstream.body) {
        Ok(payload) => payload,
        Err(_) => {
            return capture_failure(
                input.resource,
                &device.device_id,
                upstream.status,
                "番茄书架响应不是受支持的 JSON 数据",
            );
        }
    };
    if upstream.status != 200 {
        log::warn!(
            "account_library resource={} upstream_status={} kind=http_status",
            input.resource.name(),
            upstream.status
        );
    } else if let Some((code, message)) = crate::core_log::envelope_rejection(&payload) {
        log::warn!(
            "account_library resource={} upstream_status={} upstream_rejected code={code} message={message}",
            input.resource.name(),
            upstream.status
        );
    }
    response(
        200,
        json!({
            "code": 0,
            "resource": input.resource,
            "device_id": device.device_id,
            "upstream_status": upstream.status,
            "payload": payload,
        }),
    )
}
