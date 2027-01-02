//! Comments endpoints. Port of book_reviews.go, idea_list.go,
//! book_comments_legacy.go, comment_replies.go and chapter_summary.go.

use futures::future::BoxFuture;
use serde_json::{json, Value};

use crate::endpoints::base::{
    dragon_read_headers, dragon_read_json_headers, reading724_params, Upstream, UpstreamMode,
    UpstreamRequestSpec, HOST_FQNOVEL, HOST_FQNOVELA,
};
use crate::endpoints::util::{clean_item_ids, default_val, int_default};
use crate::endpoints::{Ctx, Params, Server, INTERNAL_COOKIE_KEY};
use crate::error::{ApiError, ApiResult};

const BOOK_REVIEWS_PATH: &str = "/novel/commentapi/comment/list/";
/// 段评回退（2026-12-19 实测）：comment/list 整面 Code=110001 时
/// 回退 ugc idea comment_list，上游回 data.comments[]；对外归一为
/// 主路由的 data.data_list[].comment 信封（见
/// `normalize_paragraph_fallback`）。
const IDEA_COMMENT_LIST_PATH: &str = "/reading/ugc/idea/comment_list/v/";
const IDEA_LIST_PATH: &str = "/novel/commentapi/idea/list/";
const COMMENT_REPLIES_PATH: &str = "/novel/commentapi/reply/list/";
const CHAPTER_SUMMARY_PATH: &str = "/reading/reader/item_summary/mget/v";
const COMMENT_ADD_PATH: &str = "/novel/commentapi/comment/add/v1/";
const COMMENT_REPLY_ADD_PATH: &str = "/novel/commentapi/reply/add/v1/";
/// 官方评论点赞（`UgcApiService.java:443`）。
const COMMENT_DIGG_PATH: &str = "/reading/ugc/novel_comment/digg/v";

const BOOK_COMMENTS_LEGACY_HOST: &str = "https://api3-normal-sinfonlineb.fqnovel.com";
const BOOK_COMMENTS_LEGACY_PATH: &str = "/reading/ugc/novel_comment/book/v/";

/// comment/list 错误信封判定（大写 Code / 小写 code 非零或请求失败）。
fn comment_list_failed(primary: &ApiResult<Value>) -> bool {
    match primary {
        Ok(v) => {
            v.get("Code").and_then(Value::as_i64).unwrap_or(0) != 0
                || v.get("code").and_then(Value::as_i64).unwrap_or(0) != 0
        }
        Err(_) => true,
    }
}

/// Fallback trace: which primary failure sent us to the ugc route, so a
/// comment/list surface that is down for good is visible instead of
/// being silently propped up by the fallback.
fn log_comment_fallback(route: &str, primary: &ApiResult<Value>) {
    match primary {
        Ok(v) => {
            let (code, message) =
                crate::core_log::envelope_rejection(v).unwrap_or((0, String::new()));
            log::warn!(
                "comments route={route} primary_rejected code={code} message={message} fallback=ugc"
            );
        }
        Err(error) => {
            log::warn!(
                "comments route={route} primary_failed status={} error={} fallback=ugc",
                error.status(),
                crate::core_log::sanitize_log_text(error.message(), 200)
            );
        }
    }
}

/// 书评/剧评回退（2026-12-19 实测）：comment/list 整面 110001 时
/// 回退 ugc novel_comment/book（series_id 作 book_id 同样通），
/// 返回 data.comment[]，分页靠 offset。
async fn legacy_book_comments(
    ctx: &Ctx,
    book_id: &str,
    count: &str,
    offset: &str,
) -> ApiResult<Value> {
    let query: Vec<(String, String)> = vec![
        ("app_name".to_string(), "novelapp".to_string()),
        ("channel".to_string(), "0".to_string()),
        ("book_id".to_string(), book_id.to_string()),
        ("device_type".to_string(), "Honor10".to_string()),
        ("aid".to_string(), "1967".to_string()),
        ("version_name".to_string(), "5.1.5.32".to_string()),
        ("count".to_string(), count.to_string()),
        ("os_version".to_string(), "9.3.5".to_string()),
        ("device_platform".to_string(), "android".to_string()),
        ("version_code".to_string(), "515".to_string()),
        ("device_id".to_string(), "{device_id}".to_string()),
        ("offset".to_string(), offset.to_string()),
    ];
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: BOOK_COMMENTS_LEGACY_HOST.to_string(),
            path: BOOK_COMMENTS_LEGACY_PATH.to_string(),
            params: query,
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await
}

/// 段评回退信封归一化（独立实现；行为规格参考 ui70/novel-core
/// `a99b699` 的回退重塑思路，GPL-3.0，未抄代码，登记见
/// docs/UPSTREAM.md §3.3）。
///
/// legacy `data.comments[]` 逐条原样装入主路由形状
/// `data.data_list[].comment`，评论对象内部字段（图片/creator/
/// permission 等）不改名、不丢弃；`data` 其余字段与顶层信封字段
/// （code/message/log_id 等）保留。分页信息合成
/// `common_list_info`：cursor 恒空（回退靠 offset 分页）、
/// offset/next_offset 给出续页位置，total 只在 legacy 自带
/// total/total_count/comment_count 时透传（不编造总数），has_more
/// 优先 legacy 自带值，否则满页视为可能还有下一页、不足一页
/// 视为已到末尾。
///
/// 返回 None 表示回退本身失败（非零 code/Code、缺 data.comments
/// 数组），调用方应保留主路由错误而不是把回退错误顶上去。
fn normalize_paragraph_fallback(legacy: Value, offset: i64, count: i64) -> Option<Value> {
    if comment_list_failed(&Ok(legacy.clone())) {
        return None;
    }
    let mut envelope = legacy.as_object()?.clone();
    let mut data = envelope.get("data")?.as_object()?.clone();
    let comments = data.remove("comments")?;
    let comments = comments.as_array()?;
    let page_len = comments.len() as i64;
    let total = ["total", "total_count", "comment_count"]
        .iter()
        .find_map(|key| data.get(*key).and_then(Value::as_i64));
    let has_more = data
        .get("has_more")
        .and_then(Value::as_bool)
        .unwrap_or(count > 0 && page_len >= count);
    let mut common_list_info = json!({
        "cursor": "",
        "has_more": has_more,
        "offset": offset,
        "next_offset": offset + page_len,
    });
    if let Some(total) = total {
        common_list_info["total"] = json!(total);
    }
    data.insert("common_list_info".to_string(), common_list_info);
    data.insert(
        "data_list".to_string(),
        Value::Array(
            comments
                .iter()
                .map(|comment| json!({ "comment": comment }))
                .collect(),
        ),
    );
    envelope.insert("data".to_string(), Value::Object(data));
    Some(Value::Object(envelope))
}

/// 段评 ugc 回退请求（2026-12-19 实测配方，请求侧不改）+ 信封归一。
/// 回退失败时原样返回 `primary`，保留主错误信息。
#[allow(clippy::too_many_arguments)]
async fn paragraph_fallback_or_primary(
    ctx: &Ctx,
    primary: ApiResult<Value>,
    book_id: &str,
    item_id: &str,
    para_index: i64,
    item_version: &str,
    count: i64,
    offset: i64,
    sort: i64,
) -> ApiResult<Value> {
    let mut qparams = reading724_params();
    for (k, v) in [
        ("book_id", book_id.to_string()),
        ("item_id", item_id.to_string()),
        ("para_index", para_index.to_string()),
        ("item_version", item_version.to_string()),
        ("count", count.to_string()),
        ("offset", offset.to_string()),
        ("sort", sort.to_string()),
    ] {
        set_param(&mut qparams, k, &v);
    }
    let fallback = Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            method: Some("GET".to_string()),
            host: HOST_FQNOVEL.to_string(),
            path: IDEA_COMMENT_LIST_PATH.to_string(),
            params: qparams,
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await;
    match fallback {
        Ok(legacy) => match normalize_paragraph_fallback(legacy, offset, count) {
            Some(normalized) => Ok(normalized),
            None => {
                log::warn!("comments paragraph fallback rejected; keeping primary error");
                primary
            }
        },
        Err(error) => {
            log::warn!(
                "comments paragraph fallback failed status={} error={}; keeping primary error",
                error.status(),
                crate::core_log::sanitize_log_text(error.message(), 200)
            );
            primary
        }
    }
}

/// Go's url.PathEscape (encodePathSegment): the unreserved set plus the
/// reserved bytes 0x24 0x26 0x2B 0x3A 0x3D 0x40 (dollar, ampersand, plus,
/// colon, equals, at) are left verbatim; slash, semicolon, comma, question
/// mark and everything else (including non-ASCII bytes) are percent-encoded
/// with uppercase hex.
fn go_path_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | 0x24
            | 0x26
            | 0x2B
            | 0x3A
            | 0x3D
            | 0x40 => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// reading724LargeScreenParams(): same bag with the large-screen resolution.
fn reading724_large_screen_params() -> Vec<(String, String)> {
    let mut params = reading724_params();
    set_param(&mut params, "resolution", "1280*2772");
    params
}

/// 回复列表 query 袋：段评回复（`comment_source=503`）降 Android 画像，
/// 书评回复（501）保持原画像。
///
/// 上游按画像里的 Android 版本决定头像图片格式：画像报得越新越可能
/// 下发 HEIC，不少客户端解不了、头像裂图。503 时把 `os_api` 36→28、
/// `os_version` 16→9（Android 9 画像）让上游下发 JPEG/PNG。
/// 行为规格参考 ui70/novel-core `ed9fc40`（GPL-3.0，
/// fix(comments): request compatible avatars for paragraph replies），
/// 独立实现未抄代码。段评列表面未动：上游未改、无实测证据前不扩大范围。
fn comment_replies_params(source: i64) -> Vec<(String, String)> {
    let mut params = reading724_large_screen_params();
    if source == 503 {
        set_param(&mut params, "os_api", "28");
        set_param(&mut params, "os_version", "9");
    }
    params
}

/// Go's url.Values.Set: replace every existing value for the key.
fn set_param(params: &mut Vec<(String, String)>, key: &str, value: &str) {
    params.retain(|(k, _)| k != key);
    params.push((key.to_string(), value.to_string()));
}

/// Go's splitCSV: parse a comma separated id list, dropping blanks.
fn split_csv(value: &str) -> Vec<String> {
    if value.trim().is_empty() {
        return Vec::new();
    }
    value
        .split(',')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .map(|part| part.to_string())
        .collect()
}

/// The upstream-facing parameter set for a comment list.
struct BookReviewParams {
    book_id: String,
    group_id: String,
    group_type: i64,
    comment_source: i64,
    comment_type: i64,
    server_channel: i64,
    para_index: i64,
    item_version: String,
    insert_ids: Vec<String>,
    item_count: i64,
    count: i64,
    sort: i64,
    fold_type: i64,
    cursor: String,
}

/// bookReviewBody: builds the upstream request body.
fn book_review_body(p: &BookReviewParams) -> ApiResult<Vec<u8>> {
    let mut business = json!({
        "book_id": p.book_id,
        "comment_sort_debug": false,
        "end_offset_time": 0,
        "fold_type": p.fold_type,
        "item_count": p.item_count,
        "item_version": p.item_version,
        "max_item_count": 0,
        "need_danmaku_occlusion_face_data": false,
        "para_index": p.para_index,
        "playlet_item_duration": 0,
        "read_item_count": 0,
        "req_type": 0,
        "start_offset_time": 0,
    });
    if !p.insert_ids.is_empty() {
        business["insert_comment_ids"] = json!(p.insert_ids);
    }
    business["need_count"] = json!(p.cursor.is_empty());

    let mut body = json!({
        "business_param": business,
        "comment_source": p.comment_source,
        "comment_type": p.comment_type,
        "count": p.count,
        "group_id": p.group_id,
        "group_type": p.group_type,
        "server_channel": p.server_channel,
        "sort": p.sort,
    });
    if !p.cursor.is_empty() {
        body["cursor"] = json!(p.cursor);
    }
    serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))
}

/// The official playlet (short-drama) comment parameter set.
///
/// Values come from the official client's `gx1.m` constructor
/// (J:gx1/m.java:168-181) and the enums it reads:
/// `UgcCommentSourceEnum.NovelBookComment=1`,
/// `UgcCommentChannelEnum.NovelPlayletCommentInnerList=34`,
/// `UgcRelativeType.Book=1`, `UgcCommentGroupTypeOutter.Book=2`,
/// `UgcSortEnum.SmartHot=1`. A short-drama review has no `item_id`/`series_id`
/// request field: the series id travels as path `group_id` and
/// `business_param.book_id`.
struct PlayletCommentBody {
    series_id: String,
    sort: i64,
    count: i64,
    cursor: String,
    need_count: bool,
    tag: String,
    insert_ids: Vec<String>,
}

fn playlet_comment_body(p: &PlayletCommentBody) -> ApiResult<Vec<u8>> {
    let mut business = json!({
        "book_id": p.series_id,
        "need_count": p.need_count,
    });
    if !p.tag.is_empty() {
        business["tag"] = json!(p.tag);
    }
    if !p.insert_ids.is_empty() {
        business["insert_comment_ids"] = json!(p.insert_ids);
    }

    let mut body = json!({
        "business_param": business,
        "comment_source": 1,
        "comment_type": 2,
        "count": p.count,
        "group_id": p.series_id,
        "group_type": 1,
        "server_channel": 34,
        "sort": p.sort,
    });
    if !p.cursor.is_empty() {
        body["cursor"] = json!(p.cursor);
    }
    serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))
}

/// The official playlet danmaku (弹幕) parameter set.
///
/// `DanmakuRequestHelper.java:314-329`: danmaku reuses the comment list
/// endpoint with the **video id** as `group_id`, `group_type=30`
/// (SeriesVideo), `comment_source=601`, `server_channel=1000`,
/// `comment_type=20` and `count=90`. `start_offset_time` and
/// `playlet_item_duration` are **milliseconds** — the official code multiplies
/// the duration by 1000 before sending it.
struct PlayletDanmakuBody {
    vid: String,
    series_id: String,
    start_offset_ms: i64,
    duration_ms: i64,
    cursor: String,
}

fn playlet_danmaku_body(p: &PlayletDanmakuBody) -> ApiResult<Vec<u8>> {
    // Video-client shape (borrowed from ui70/novel-core 4b68c51,
    // GPL-3.0; reimplemented here): aid/compliance/cursor are always
    // present, and the guide types ride inside business_param.
    let body = json!({
        "aid": 8662,
        "compliance_status": 0,
        "cursor": p.cursor,
        "business_param": {
            "book_id": p.series_id,
            "need_danmaku_guide_type": [1, 3, 4, 2],
            "playlet_item_duration": p.duration_ms,
            "start_offset_time": p.start_offset_ms.max(0),
        },
        "comment_source": 601,
        "comment_type": 20,
        "count": 90,
        "group_id": p.vid,
        "group_type": 30,
        "server_channel": 1000,
        "sort": 1,
    });
    serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))
}

/// ideaListBody: builds the upstream request body.
fn idea_list_body(item_id: &str, item_version: &str, comment_source: i64) -> ApiResult<Vec<u8>> {
    let body = json!({
        "comment_source": comment_source,
        "compliance_status": 0,
        "item_id": item_id,
        "item_version": item_version,
        "server_channel": 7,
    });
    serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))
}

fn handle_book_reviews<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        // A book review is a comment on the book itself, so the container
        // defaults to the book id.
        let group_id = default_val(&params.get_str("group_id"), &book_id);
        if group_id.is_empty() {
            return Err(ApiError::BadRequest(
                "缺少参数: book_id 或 group_id 至少需要一个".to_string(),
            ));
        }

        let group_type = int_default(&params.get_str("group_type"), 1);
        let body = book_review_body(&BookReviewParams {
            book_id: book_id.clone(),
            group_id: group_id.clone(),
            group_type,
            comment_source: int_default(&params.get_str("comment_source"), 1),
            comment_type: int_default(&params.get_str("comment_type"), 2),
            server_channel: int_default(&params.get_str("server_channel"), 7),
            para_index: int_default(&params.get_str("para_index"), 0),
            item_version: params.get_str("item_version"),
            insert_ids: split_csv(&params.get_str("insert_comment_ids")),
            item_count: int_default(&params.get_str("item_count"), 0),
            count: int_default(&params.get_str("count"), 20),
            sort: int_default(&params.get_str("sort"), 1),
            fold_type: int_default(&params.get_str("fold_type"), 1),
            cursor: params.get_str("cursor"),
        })?;

        let count = int_default(&params.get_str("count"), 20).clamp(1, 50);
        let primary = Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: format!("{BOOK_REVIEWS_PATH}{}/v1", go_path_escape(&group_id)),
                params: reading724_params(),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await;
        if !comment_list_failed(&primary) {
            return primary;
        }
        log_comment_fallback("book_reviews", &primary);
        let offset = int_default(&params.get_str("offset"), 0).max(0);
        if group_type == 15 {
            // 段评形状经通用入口进来时回退 ugc idea/comment_list 并
            // 归一信封，不能错落书评回退；回退配方必填的
            // book_id/item_version 缺失时保留主错误，不发无效请求。
            let item_version = params.get_str("item_version");
            if book_id.is_empty() || item_version.is_empty() {
                return primary;
            }
            let item_id = default_val(&params.get_str("item_id"), &group_id);
            return paragraph_fallback_or_primary(
                ctx,
                primary,
                &book_id,
                &item_id,
                int_default(&params.get_str("para_index"), 0).max(0),
                &item_version,
                count,
                offset,
                int_default(&params.get_str("sort"), 1),
            )
            .await;
        }
        legacy_book_comments(ctx, &group_id, &count.to_string(), &offset.to_string()).await
    })
}

/// `GET /api/v1/series/:series_id/comments` -> 官方短剧剧评列表。
fn handle_playlet_comments<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let series_id = params.get_str("series_id");
        if series_id.is_empty() {
            return Err(ApiError::BadRequest("缺少series_id参数".to_string()));
        }

        // 「首页」与「加载更多」共用一条请求：need_count 只在首页为 true，
        // 官方由 cursor 是否为空推导（gx1/m.java:179/190/245）。
        let cursor = params.get_str("cursor");
        let need_count = match params.get_str("need_count").as_str() {
            "true" => true,
            "false" => false,
            _ => cursor.is_empty(),
        };

        let body = playlet_comment_body(&PlayletCommentBody {
            series_id: series_id.clone(),
            // SmartHot(1) 是官方默认；「最新」传 TimeDesc(3)。
            sort: int_default(&params.get_str("sort"), 1),
            count: int_default(&params.get_str("count"), 10),
            cursor,
            need_count,
            tag: params.get_str("tag"),
            insert_ids: split_csv(&params.get_str("insert_comment_ids")),
        })?;

        let count = int_default(&params.get_str("count"), 10).clamp(1, 50);
        let primary = Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: format!("{BOOK_REVIEWS_PATH}{}/v1/", go_path_escape(&series_id)),
                params: reading724_params(),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await;
        if !comment_list_failed(&primary) {
            return primary;
        }
        log_comment_fallback("book_reviews", &primary);
        legacy_book_comments(
            ctx,
            &series_id,
            &count.to_string(),
            &int_default(&params.get_str("offset"), 0).max(0).to_string(),
        )
        .await
    })
}

/// 官方写评论的请求体（`AddCommentRequest` + `gx1/p0` / `hy1/l`）。
///
/// `res` 字段名全部来自 `AddCommentRequest.java:17-47`：
/// `text`、`group_id`、`group_type`、`comment_type`、`commit_source`、
/// `data_type`、`business_param`、`rich_text`，外加 query 上的 `aid`。
///
/// 短剧剧评（`community/impl/comment/playlet/editor/p0.java:211-256`）：
/// `group_id`=seriesId、`group_type=Book(1)`、`comment_type=UserActualComment(0)`、
/// `data_type` 由调用点给（快捷评星用 `FakeBook(3)`，见
/// `kr1/n.java:241`）、`commit_source=NovelPlayletCommentAdd(12)`、
/// `business_param.book_id`=seriesId。
///
/// 弹幕（`hy1/l.java:86-113`）：`group_id`=vid、`group_type=SeriesVideo(30)`、
/// `data_type=Danmaku(20)`、`commit_source=NovelItemDanmakuAdd(1500)`、
/// `business_param.offset` 毫秒、`business_param.shark_param={type:"short_play"}`。
struct PlayletCommentAddBody {
    text: String,
    group_id: String,
    group_type: i64,
    comment_type: i64,
    commit_source: i64,
    data_type: i64,
    book_id: String,
    score: Option<i64>,
    offset_ms: i64,
    shark_type: String,
    vid: String,
}

/// Serialize login-bound writes with >=1s pacing (same policy as
/// account writes): a buggy caller must not burst against the account.
/// Guard is held across the upstream call by the caller.
pub(crate) async fn write_gate(
    ctx: &Ctx,
) -> ApiResult<tokio::sync::MutexGuard<'static, Option<std::time::Instant>>> {
    static GATE: tokio::sync::Mutex<Option<std::time::Instant>> =
        tokio::sync::Mutex::const_new(None);
    let mut gate = GATE.lock().await;
    if ctx.account_write_pacing_ms > 0
        && gate.is_some_and(|t| {
            t.elapsed() < std::time::Duration::from_millis(ctx.account_write_pacing_ms)
        })
    {
        return Err(ApiError::BadRequest(
            "账号操作限速：串行执行且两次至少间隔 1 秒，禁止批量/高频".to_string(),
        ));
    }
    *gate = Some(std::time::Instant::now());
    Ok(gate)
}

/// Login-bound write guardrails (2026-12-20 live finding: upstream
/// rejects these four surfaces without an account login - digg 101030,
/// comment/danmaku 103006). The stored cookie arrives only via the
/// internal param dispatch fills from the server shell; caller query
/// values are stripped there. Every caller value is bounded locally so
/// an absurd id/enum/text never reaches the account-bound upstream.
pub(crate) fn write_cookie_headers(params: &Params) -> ApiResult<Vec<(String, String)>> {
    let cookie = params.get_str(INTERNAL_COOKIE_KEY);
    let cookie = cookie.trim();
    let has_session = cookie.split(';').any(|part| {
        part.trim().split_once('=').is_some_and(|(k, v)| {
            matches!(k, "sessionid" | "sessionid_ss" | "sid_tt") && !v.is_empty()
        })
    });
    // The public server shell gates these routes on --account=write and
    // a stored cookie (local 403/400 there); core stays transport-
    // agnostic for the loopback/FFI path, where a caller-supplied
    // internal header is the only cookie source and upstream decides.
    let mut headers = dragon_read_json_headers();
    if cookie.is_empty() {
        return Ok(headers);
    }
    if cookie.len() > 12 * 1024
        || !cookie.bytes().all(|b| (0x20..=0x7e).contains(&b))
        || !has_session
    {
        return Err(ApiError::BadRequest(
            "登录 Cookie 格式无效：请重新在管理页网页登录或粘贴 Cookie".to_string(),
        ));
    }
    headers.push(("Cookie".to_string(), cookie.to_string()));
    Ok(headers)
}

pub(crate) fn numeric_id(name: &str, v: String) -> ApiResult<String> {
    let parsed: i64 = v
        .parse()
        .ok()
        .filter(|id| *id > 0)
        .filter(|_| v.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| ApiError::BadRequest(format!("{name} 必须是数字 id")))?;
    Ok(parsed.to_string())
}

pub(crate) fn optional_numeric_id(name: &str, v: String) -> ApiResult<Option<String>> {
    if v.is_empty() {
        Ok(None)
    } else {
        numeric_id(name, v).map(Some)
    }
}

fn bounded_text(text: String) -> ApiResult<String> {
    if text.trim().is_empty() {
        return Err(ApiError::BadRequest("缺少text参数".to_string()));
    }
    if text.chars().count() > 500 {
        return Err(ApiError::BadRequest("text 过长".to_string()));
    }
    Ok(text.trim().to_string())
}

pub(crate) fn strict_int(
    name: &str,
    raw: String,
    default: i64,
    range: std::ops::RangeInclusive<i64>,
) -> ApiResult<i64> {
    if raw.is_empty() {
        return Ok(default);
    }
    let v: i64 = raw
        .parse()
        .map_err(|_| ApiError::BadRequest(format!("{name} 必须是整数")))?;
    if !range.contains(&v) {
        return Err(ApiError::BadRequest(format!("{name} 超出允许范围")));
    }
    Ok(v)
}

fn playlet_comment_add_body(p: &PlayletCommentAddBody) -> ApiResult<Vec<u8>> {
    // 剧评 score 必填且须为正：不带/score=0 实测 103001、score=5
    // code=0（2026-12-20 单变量变体）。弹幕已验证形状带 score=0。
    let mut business = json!({ "book_id": p.book_id });
    if let Some(score) = p.score {
        business["score"] = json!(score);
    }
    if p.offset_ms > 0 {
        business["offset"] = json!(p.offset_ms);
    }
    if !p.shark_type.is_empty() {
        business["shark_param"] = json!({ "type": p.shark_type });
    }
    let mut body = json!({
        "business_param": business,
        "comment_type": p.comment_type,
        "commit_source": p.commit_source,
        "data_type": p.data_type,
        "group_id": p.group_id,
        "group_type": p.group_type,
        "text": p.text,
    });
    if !p.vid.is_empty() {
        body["vid"] = json!(p.vid);
    }
    serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))
}

/// 官方热评请求的固定取值（`a13/w.java:563-599`）。
///
/// 热评**没有独立接口字段**：同一次 `comment/list` 返回的列表就是热评来源
/// （客户端按 `dataType` 筛，见 Dart 侧 `hotOf`）。与剧评面板的区别是
/// `comment_source=NovelItemComment(4)`、`comment_type=NewItem(4)`、
/// `group_type=SeriesVideo(30)`、`count=20`，并且**返回的
/// `common_list_info.total` 就是右栏评论计数**（`SeriesCommentView` 读的
/// `du4.a.e()`，见 `a13/w.java:500`）。
struct PlayletHotCommentBody {
    series_id: String,
    vid: String,
    server_channel: i64,
    insert_ids: Vec<String>,
}

fn playlet_hot_comment_body(p: &PlayletHotCommentBody) -> ApiResult<Vec<u8>> {
    // 官方的 group_id/book_id 取 vid 还是剧集 id 由「是不是书场景」决定
    // （`jVar.C()`）；剧集播放页走 SeriesVideo 分支，两者都用 vid。
    let group_id = if p.vid.is_empty() {
        p.series_id.clone()
    } else {
        p.vid.clone()
    };
    let mut business = json!({
        "book_id": group_id,
        "need_count": true,
    });
    if !p.insert_ids.is_empty() {
        business["insert_comment_ids"] = json!(p.insert_ids);
    }
    let body = json!({
        "business_param": business,
        "comment_source": 4,
        "comment_type": 4,
        "count": 20,
        "group_id": group_id,
        "group_type": 30,
        "server_channel": p.server_channel,
        "sort": 1,
    });
    serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))
}

/// `GET /api/v1/videos/:vid/hot-comments?series_id=…` -> 官方热评 + 评论计数。
///
/// `server_channel` 由调用场景决定（`FanqieHotCommentArgsBrick.java:17-29`：
/// 17/26/37/48），场景到 channel 的映射**未取证**，所以由调用方给，缺省 17。
///
/// 官方评论点赞走**独立的 digg 接口**，不是 `do_action`
/// （`com/dragon/read/social/t.java:803-831`：`W(NovelComment)` 与
/// `Z(NovelReply)` 都构 `DiggRequest`）。
///
/// `DiggRequest` 字段（`rpc/model/DiggRequest.java:13-26`）：
/// `book_id`、`comment_id`、`digg_type`、`target_type`、`service_id`。
/// `DiggActionType`：Digg=1 / UnDigg=3（`kmp/reading/model/DiggActionType.java:12-13`）。
/// `DiggTargetType`：Comment=1 / Reply=2 / PlayletComment=5
/// （`kmp/reading/model/DiggTargetType.java:13-17`）。短剧评论该用哪个
/// target_type **未取证**，因此由调用方给，缺省 1。
/// `service_id` 是评论自带字段（`common.service_id`），缺失/0 时兼容值 1
/// （社区 MoYiC6/fanqie-desktop，MIT，仅引用取值事实；2026-12-20 实测
/// 补 service_id=1 后仍空 body 未生效，host/参数袋待下一变体验证）。
fn handle_playlet_comment_digg<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let headers = write_cookie_headers(params)?;
        let _gate = write_gate(ctx).await?;
        let comment_id = numeric_id("comment_id", params.get_str("comment_id"))?;
        let liked = match params.get_str("liked").as_str() {
            "" | "true" => true,
            "false" => false,
            _ => return Err(ApiError::BadRequest("liked 必须是 true/false".to_string())),
        };
        let target_type = strict_int("target_type", params.get_str("target_type"), 1, 1..=5)?;
        if !matches!(target_type, 1 | 2 | 5) {
            return Err(ApiError::BadRequest("target_type 只允许 1/2/5".to_string()));
        }
        let service_id = strict_int("service_id", params.get_str("service_id"), 1, 1..=1000)?;
        let mut body = json!({
            "comment_id": comment_id,
            "digg_type": if liked { 1 } else { 3 },
            "service_id": service_id,
            "target_type": target_type,
        });
        if let Some(book_id) = optional_numeric_id("book_id", params.get_str("book_id"))? {
            body["book_id"] = json!(book_id);
        }

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: COMMENT_DIGG_PATH.to_string(),
                params: reading724_params(),
                body: Some(
                    serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))?,
                ),
                headers,
                no_retry: true,
                ..Default::default()
            })
            .await
    })
}

/// 官方回复短剧评论（`community/impl/comment/playlet/.../nx1/d.java:217-231`）：
/// `commit_source=NovelPlayletReplyAdd(13)`、`group_type=Book(1)`、
/// `data_type=Book(2)`，并带 `reply_to_comment_id`/`reply_to_user_id`/`reply_to_replyid`。
fn handle_playlet_comment_reply<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let headers = write_cookie_headers(params)?;
        let _gate = write_gate(ctx).await?;
        let text = bounded_text(params.get_str("text"))?;
        let series_id = numeric_id("series_id", params.get_str("series_id"))?;
        let reply_to_comment_id =
            numeric_id("reply_to_comment_id", params.get_str("reply_to_comment_id"))?;

        let mut body = json!({
            "business_param": { "book_id": series_id },
            "commit_source": 13,
            "data_type": 2,
            "group_id": series_id,
            "group_type": 1,
            "reply_to_comment_id": reply_to_comment_id,
            "text": text,
        });
        // 二级回复才带这两个：官方只在有值时序列化。
        if let Some(value) =
            optional_numeric_id("reply_to_reply_id", params.get_str("reply_to_reply_id"))?
        {
            body["reply_to_replyid"] = json!(value);
        }
        if let Some(value) =
            optional_numeric_id("reply_to_user_id", params.get_str("reply_to_user_id"))?
        {
            body["reply_to_userid"] = json!(value);
        }

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: COMMENT_REPLY_ADD_PATH.to_string(),
                params: reading724_params(),
                body: Some(
                    serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))?,
                ),
                headers,
                no_retry: true,
                ..Default::default()
            })
            .await
    })
}

/// `POST /api/v1/series/:id/comments/add` -> 官方发评论（剧评或弹幕共用一条上游）。
///
/// 上游是 `POST /novel/commentapi/comment/add/v1/`，`mode` 决定用哪一组枚举：
/// `comment`（默认）= 短剧剧评，`danmaku` = 弹幕。`aid` 走 query
/// （`AddCommentRequest.appID` 标了 `@RpcField(QUERY)`）。
fn handle_playlet_comment_add<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let headers = write_cookie_headers(params)?;
        let _gate = write_gate(ctx).await?;
        let text = bounded_text(params.get_str("text"))?;
        let series_id = numeric_id("series_id", params.get_str("series_id"))?;
        let is_danmaku = match params.get_str("mode").as_str() {
            "" | "comment" => false,
            "danmaku" => true,
            _ => {
                return Err(ApiError::BadRequest(
                    "mode 只允许 comment/danmaku".to_string(),
                ))
            }
        };
        let vid = optional_numeric_id("vid", params.get_str("vid"))?;
        if is_danmaku && vid.is_none() {
            return Err(ApiError::BadRequest("缺少vid参数".to_string()));
        }
        let comment_type = strict_int("comment_type", params.get_str("comment_type"), 0, 0..=0)?;
        // 剧评 data_type 证据只有 Book(2) 与快捷评星 FakeBook(3)；
        // 弹幕写死 Danmaku(20)，不接受调用方改枚举。
        let data_type = if is_danmaku {
            20
        } else {
            strict_int("data_type", params.get_str("data_type"), 2, 2..=3)?
        };
        let score = if is_danmaku {
            Some(0) // 已验证弹幕形状（2026-12-20 code=0）
        } else {
            // 剧评 score 必填为正：不带/0 均 103001，5 已验证 code=0。
            Some(strict_int("score", params.get_str("score"), 5, 1..=10)?)
        };
        let offset_ms = if is_danmaku {
            strict_int("offset", params.get_str("offset"), 0, 0..=86_400_000)?
        } else {
            0
        };

        let vid_for_body = vid.clone().unwrap_or_default();
        let (group_id, group_type, commit_source, book_id) = if is_danmaku {
            (vid.clone().unwrap_or_default(), 30, 1500, series_id.clone())
        } else {
            (series_id.clone(), 1, 12, series_id.clone())
        };

        let body = playlet_comment_add_body(&PlayletCommentAddBody {
            text,
            group_id,
            group_type,
            comment_type,
            commit_source,
            data_type,
            book_id,
            score,
            offset_ms,
            shark_type: if is_danmaku {
                "short_play".to_string()
            } else {
                String::new()
            },
            vid: if is_danmaku {
                String::new()
            } else {
                vid_for_body
            },
        })?;

        let mut query = reading724_params();
        set_param(&mut query, "aid", "1967");

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: COMMENT_ADD_PATH.to_string(),
                params: query,
                body: Some(body),
                headers,
                no_retry: true,
                ..Default::default()
            })
            .await
    })
}

fn handle_playlet_hot_comments<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let series_id = params.get_str("series_id");
        if series_id.is_empty() {
            return Err(ApiError::BadRequest("缺少series_id参数".to_string()));
        }
        let vid = params.get_str("vid");
        let group_id = if vid.is_empty() {
            series_id.clone()
        } else {
            vid.clone()
        };

        let body = playlet_hot_comment_body(&PlayletHotCommentBody {
            series_id,
            vid,
            server_channel: int_default(&params.get_str("server_channel"), 17),
            insert_ids: split_csv(&params.get_str("insert_comment_ids")),
        })?;

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: format!("{BOOK_REVIEWS_PATH}{}/v1/", go_path_escape(&group_id)),
                params: reading724_params(),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await
    })
}

/// `GET /api/v1/videos/:vid/danmaku?series_id=…` -> 官方短剧弹幕取数。
///
/// 弹幕没有独立上游 path，它复用短剧评论列表；`group_id` 是 **vid**，
/// `book_id` 才是剧集 id，两者缺一不可，所以 `series_id` 必填。
fn handle_playlet_danmaku<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let vid = params.get_str("vid");
        if vid.is_empty() {
            return Err(ApiError::BadRequest("缺少vid参数".to_string()));
        }
        let series_id = params.get_str("series_id");
        if series_id.is_empty() {
            return Err(ApiError::BadRequest("缺少series_id参数".to_string()));
        }

        // 两端都是毫秒：start_offset_time 直接就是当前进度，
        // playlet_item_duration 由秒 ×1000 得到（DanmakuRequestHelper.java:325-327）。
        // 播放常在解码器报时长前开始；零长窗口会伪装成成功的末页，
        // 故 ≤0 时给一小时默认窗口，正数 clamp 到一天
        // （借鉴 ui70/novel-core 4b68c51，GPL-3.0）。
        let seconds = int_default(&params.get_str("playlet_item_duration"), 0);
        let duration_ms = if seconds > 0 {
            seconds.min(86_400) * 1000
        } else {
            3_600_000
        };

        let body = playlet_danmaku_body(&PlayletDanmakuBody {
            vid: vid.clone(),
            series_id,
            start_offset_ms: int_default(&params.get_str("start_offset_time"), 0),
            duration_ms,
            cursor: params.get_str("cursor"),
        })?;

        // 弹幕列表属于短视频客户端：阅读面 transport 打它会 HTTP 200
        // 但 Code=110001 无数据（ui70/novel-core 4b68c51 实测，GPL-3.0），
        // 须走 aid=8662 视频播放袋 + fqnovela host。
        let path = format!("{BOOK_REVIEWS_PATH}{}/v1/", go_path_escape(&vid));
        let raw = Upstream::new(ctx.up.clone())
            .v5_playback(&format!("{HOST_FQNOVELA}{path}"), &body)
            .await?;
        crate::endpoints::util::raw_json(&raw)
    })
}

fn handle_idea_list<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let item_id = params.get_str("item_id");
        if item_id.is_empty() {
            return Err(ApiError::BadRequest("缺少item_id参数".to_string()));
        }

        let body = idea_list_body(
            &item_id,
            &params.get_str("item_version"),
            int_default(&params.get_str("comment_source"), 3),
        )?;

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: format!("{IDEA_LIST_PATH}{}/v1/", go_path_escape(&item_id)),
                params: reading724_params(),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await
    })
}

fn handle_book_comments_legacy<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        if book_id.is_empty() {
            return Err(ApiError::BadRequest("缺少book_id参数".to_string()));
        }
        let count = default_val(&params.get_str("count"), "10");
        let offset = default_val(&params.get_str("offset"), "0");
        legacy_book_comments(ctx, &book_id, &count, &offset).await
    })
}

/// Read-only playlet replies: playlet/detail/page/content/y.java:161-165,1143-1161.
/// The book/paragraph reply route below uses different enums and cannot be reused.
fn handle_playlet_comment_replies<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let comment_id = params.get_str("comment_id");
        let series_id = params.get_str("series_id");
        if comment_id.is_empty() || series_id.is_empty() {
            return Err(ApiError::BadRequest(
                "缺少参数: comment_id / series_id 均为必填".to_string(),
            ));
        }
        let cursor = params.get_str("cursor");
        // 回复型热评/消息中心的定点读：官方 comment_source=1002，
        // business_param 追加 ref_reply_id + insert_reply_ids
        // （`y.java` L():1163-1203；普通列表仍是 NovelBookReply(501)）。
        let ref_reply_id = params.get_str("ref_reply_id");
        let mut business = json!({
            "book_id": series_id,
            "need_count": true,
            "real_level": 3,
        });
        let mut insert_ids = split_csv(&params.get_str("insert_reply_ids"));
        let source = if ref_reply_id.is_empty() {
            501
        } else {
            if insert_ids.is_empty() {
                insert_ids.push(ref_reply_id.clone());
            }
            business["ref_reply_id"] = json!(ref_reply_id);
            business["insert_reply_ids"] = json!(insert_ids);
            1002
        };
        let body = json!({
            "business_param": business,
            "comment_id": comment_id,
            "comment_source": source,
            "comment_type": 2,
            // 官方回复分页每页 5 条（`y.java:97-98` static{o=5;p=5}）。
            "count": int_default(&params.get_str("count"), 5).clamp(1, 50),
            "cursor": cursor,
            "group_id": series_id,
            "group_type": 1,
            "server_channel": 34,
        });
        let body = serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))?;
        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: format!("{COMMENT_REPLIES_PATH}{}/v1/", go_path_escape(&comment_id)),
                params: reading724_params(),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await
    })
}

fn handle_comment_replies<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let comment_id = params.get_str("comment_id");
        let group_id = params.get_str("group_id");
        let book_id = params.get_str("book_id");
        if comment_id.is_empty() || group_id.is_empty() || book_id.is_empty() {
            return Err(ApiError::BadRequest(
                "缺少参数: comment_id / group_id / book_id 均为必填".to_string(),
            ));
        }

        // 官方 7.0.9.32 抓包（`POST /novel/commentapi/reply/list/{comment_id}/v1`）
        // 记的是书评回复：`comment_source=501`、`comment_type=2`、`group_type=1`、
        // `count=20`，`business_param` 只有 `book_id` 与 `need_count`。
        //
        // 上游按 `(comment_source, comment_type, group_type[, server_channel])`
        // 四元组切分评论数据空间，错任何一个都不会报错：照样 HTTP 200 + `code=0`，
        // 只是 `reply_list` 为空、`comment_list_info.total=0`，界面就把「回复 3」
        // 显示成空白。
        //
        // 2026-11-27 在真机 loopback 上对同一个 comment_id 逐组实测：
        // - 段评回复 `(503, 1, 1, 38)` → 7 条；`(503, 2, 1, 38)` → 0 条；
        // - 书评回复 `(501, 2, 1, 7)` → 7 条；`(501, 1, …)` → `code=103001
        //   comment_type invalid`。
        //
        // 即段评回复要用 `comment_type=1`，而这里原先写死 2/1，段评请求永远落进
        // 书评空间。三个值现在都由调用方透传，缺省仍是书评的 2/1（channel 由
        // `reading724_large_screen_params()` 给 7），老调用方行为完全不变。
        let source = int_default(&params.get_str("comment_source"), 501);
        let comment_type = int_default(&params.get_str("comment_type"), 2);
        let group_type = int_default(&params.get_str("group_type"), 1);
        // 回复分页靠上游下发的不透明 cursor：不透传就永远只能拿到第一页
        // （count 上限 50）。行为规格参考 ui70/novel-core `16f1e47`
        // （GPL-3.0，fix(comments): forward reply pagination cursor），
        // 独立实现未抄代码。cursor 只做与 search.rs 分页游标相同的本地
        // 有界校验（≤512、无空白/控制字符），超限 400、不打上游，
        // 避免把任意长字符串塞进签名请求。
        let cursor = params.get_str("cursor");
        if cursor.len() > 512 || cursor.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(ApiError::BadRequest(
                "cursor 不合法或超出允许范围".to_string(),
            ));
        }
        let mut body = json!({
            "business_param": {
                "book_id": book_id,
                // 首页面需要 total，后续页官方由 cursor 非空推导不再计数。
                "need_count": cursor.is_empty(),
            },
            "comment_id": comment_id,
            "comment_source": source,
            "comment_type": comment_type,
            "count": int_default(&params.get_str("count"), 20).clamp(1, 50),
            "group_id": group_id,
            "group_type": group_type,
        });
        // 段评列表要 `server_channel=38`，官方宿主用 43 会拿到 total=0；
        // 回复接口同样认这个字段，调用方给了就透传。
        if let Ok(channel) = params.get_str("server_channel").trim().parse::<i64>() {
            body["server_channel"] = json!(channel);
        }
        // 段评回复可能还要段落上下文：官方段评会话里一定带 item_id 与
        // item_version，书评则完全不带这些字段。调用方传了才写，避免污染书评请求。
        let item_id = params.get_str("item_id");
        if !item_id.is_empty() {
            body["business_param"]["item_id"] = json!(item_id);
        }
        let item_version = params.get_str("item_version");
        if !item_version.is_empty() {
            body["business_param"]["item_version"] = json!(item_version);
        }
        if let Ok(para_index) = params.get_str("para_index").trim().parse::<i64>() {
            body["business_param"]["para_index"] = json!(para_index);
        }
        // 首页面不带 cursor 字段，与旧请求形状逐字一致；翻页才透传。
        if !cursor.is_empty() {
            body["cursor"] = json!(cursor);
        }
        let body = serde_json::to_vec(&body).map_err(|e| ApiError::Internal(e.to_string()))?;

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVEL.to_string(),
                path: format!("{COMMENT_REPLIES_PATH}{}/v1/", go_path_escape(&comment_id)),
                params: comment_replies_params(source),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await
    })
}

fn handle_chapter_summary<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let item_ids = params.get_str("item_ids");
        if item_ids.is_empty() {
            return Err(ApiError::BadRequest("缺少item_ids参数".to_string()));
        }
        // clean whitespace/stray commas
        let item_ids = clean_item_ids(&item_ids);

        // book_id is optional context in the REST route.
        let book_id = params.get_str("book_id");

        let mut query = reading724_params();
        set_param(&mut query, "item_ids", &item_ids);
        set_param(&mut query, "book_id", &book_id);

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVEL.to_string(),
                path: CHAPTER_SUMMARY_PATH.to_string(),
                params: query,
                headers: dragon_read_headers(),
                ..Default::default()
            })
            .await
    })
}

/// 段评正文直查参数（独立维护新增，2026-12-13 真实验证）。
///
/// `idea_list` 只回按段号索引的计数 map、无正文；正文走 comment/list
/// 直查配方：group_id=章节 item_id、group_type=15、comment_source=2、
/// comment_type=1、server_channel=38（43/39 恒空）、para_index=正文
/// `<p idx="N">` 的段落 ID（非序号）、item_version=目录
/// `item_data_list[i].version`、book_id 必填。实测 para 13 返回
/// total=34，与 idea map 同段计数一致；无效段 total=0。
fn paragraph_review_params(
    book_id: &str,
    item_id: &str,
    para_id: i64,
    item_version: &str,
    count: i64,
    cursor: &str,
    sort: i64,
) -> BookReviewParams {
    BookReviewParams {
        book_id: book_id.to_string(),
        group_id: item_id.to_string(),
        group_type: 15,
        comment_source: 2,
        comment_type: 1,
        server_channel: 38,
        para_index: para_id,
        item_version: item_version.to_string(),
        insert_ids: Vec::new(),
        item_count: 0,
        count,
        sort,
        fold_type: 1,
        cursor: cursor.to_string(),
    }
}

/// `GET /api/v1/chapters/{item_id}/paragraphs/{para_id}/comments`
/// -> 段评正文列表（分页靠 cursor，need_count 由 cursor 空否推导）。
fn handle_paragraph_reviews<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let item_id = params.get_str("item_id");
        let para_raw = params.get_str("para_id");
        let book_id = params.get_str("book_id");
        let item_version = params.get_str("item_version");
        if item_id.is_empty() || book_id.is_empty() || item_version.is_empty() {
            return Err(ApiError::BadRequest(
                "缺少参数: book_id 与 item_version 必填（item_version 取目录 item_data_list[i].version）"
                    .to_string(),
            ));
        }
        let para_id: i64 = para_raw.parse().map_err(|_| {
            ApiError::BadRequest(
                "para_id 必须是正文 <p idx=\"N\"> 的段落 ID（非负整数）".to_string(),
            )
        })?;
        if para_id < 0 {
            return Err(ApiError::BadRequest(
                "para_id 必须是正文 <p idx=\"N\"> 的段落 ID（非负整数）".to_string(),
            ));
        }

        let body = book_review_body(&paragraph_review_params(
            &book_id,
            &item_id,
            para_id,
            &item_version,
            int_default(&params.get_str("count"), 20).clamp(1, 50),
            &params.get_str("cursor"),
            int_default(&params.get_str("sort"), 1),
        ))?;

        let count = int_default(&params.get_str("count"), 20).clamp(1, 50);
        let sort = int_default(&params.get_str("sort"), 1);
        let primary = Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: format!("{BOOK_REVIEWS_PATH}{}/v1", go_path_escape(&item_id)),
                params: reading724_params(),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await;
        // comment/list 整面 110001（大写 Code 错误信封）时回退 ugc。
        let failed = comment_list_failed(&primary);
        if !failed {
            return primary;
        }
        log_comment_fallback("paragraph_reviews", &primary);
        paragraph_fallback_or_primary(
            ctx,
            primary,
            &book_id,
            &item_id,
            para_id,
            &item_version,
            count,
            int_default(&params.get_str("offset"), 0).max(0),
            sort,
        )
        .await
    })
}

pub fn register(s: &mut Server) {
    s.add_route("book_reviews", handle_book_reviews);
    s.add_route("playlet_comments", handle_playlet_comments);
    s.add_route("playlet_comment_replies", handle_playlet_comment_replies);
    s.add_route("playlet_danmaku", handle_playlet_danmaku);
    s.add_route("playlet_hot_comments", handle_playlet_hot_comments);
    s.add_route("playlet_comment_add", handle_playlet_comment_add);
    s.add_route("playlet_comment_digg", handle_playlet_comment_digg);
    s.add_route("playlet_comment_reply", handle_playlet_comment_reply);
    s.add_route("idea_list", handle_idea_list);
    s.add_route("paragraph_reviews", handle_paragraph_reviews);
    s.add_route("book_comments_legacy", handle_book_comments_legacy);
    s.add_route("comment_replies", handle_comment_replies);
    s.add_route("chapter_summary", handle_chapter_summary);
}

#[cfg(test)]
mod comment_replies_params_tests {
    use super::*;

    fn bag_value<'a>(bag: &'a [(String, String)], key: &str) -> Option<&'a str> {
        bag.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    #[test]
    fn paragraph_replies_downgrade_android_profile_for_compatible_avatars() {
        // 503 段评回复：降到 Android 9 画像，避免上游下发 HEIC 头像。
        let bag = comment_replies_params(503);
        assert_eq!(bag_value(&bag, "os_api"), Some("28"));
        assert_eq!(bag_value(&bag, "os_version"), Some("9"));
        // 其余画像不变（大屏分辨率仍在）。
        assert_eq!(bag_value(&bag, "resolution"), Some("1280*2772"));
        assert_eq!(
            bag.iter().filter(|(k, _)| k == "os_api").count(),
            1,
            "os_api 不得重复"
        );
    }

    #[test]
    fn book_replies_keep_original_android_profile() {
        // 501 书评回复保持原画像，老调用方行为不变。
        let bag = comment_replies_params(501);
        assert_eq!(bag_value(&bag, "os_api"), Some("36"));
        assert_eq!(bag_value(&bag, "os_version"), Some("16"));
    }
}
