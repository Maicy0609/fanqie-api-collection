//! Account writes (opt-in, default off) and cookie-personalized
//! recommendation. Shelf add/delete/update and progress sync were
//! live-verified against a real account on 2026-12-19 and restored;
//! paragraph comment add and reply were live-verified 2026-12-19/20.
//! Subscribe-delete / urge-add / video-shelf-update are APK 7.4.7.32
//! static RPC recipes and are NOT yet live-verified.
//! Reader-tool writes (correction/typo/unlock/read-end, P2 #18) and
//! booklist writes follow the same gate; their upstream
//! paths/methods/body fields come from fanqie.apk 7.4.7.32 dex
//! annotations + Request models (2026-12-26; the first cut guessed
//! field names and drew 100103/101003/404 live). The cookie
//! arrives in the POST body, is
//! forwarded once, and is never logged or echoed.

use serde::Deserialize;
use serde_json::{json, Value};

use crate::dispatch::{Request, Response};
use crate::endpoints::Ctx;
use crate::sign::Manager;
use crate::upstream::http::account_transport;

const WEB_ORIGIN: &str = "https://fanqienovel.com";
const APP_ORIGIN: &str = "https://api5-normal-sinfonlineb.fqnovel.com";
const RESPONSE_LIMIT: usize = 8 * 1024 * 1024;
/// Serialization + pacing gate shared by every account action
/// (account_write and account_bookmark writes alike): one runs at a
/// time and consecutive starts respect the pacing gap.
pub(crate) static ACCOUNT_GATE: tokio::sync::Mutex<Option<std::time::Instant>> =
    tokio::sync::Mutex::const_new(None);
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    ShelfAdd,
    ShelfDelete,
    ShelfUpdate,
    ProgressUpdate,
    CommentAdd,
    CommentReply,
    Recommend,
    RecommendChannels,
    RecommendSeriesFeed,
    ChaseUpdate,
    SubscribeDelete,
    UrgeAdd,
    VideoShelfUpdate,
    BooklistAdd,
    BooklistInfoUpdate,
    BooklistRelationUpdate,
    ReaderCorrection,
    ReaderTypo,
    ReaderUnlock,
    ReaderReadEnd,
}

impl Action {
    pub fn from_path(path: &str) -> Option<Self> {
        Some(match path {
            "/api/v1/account/fanqie/shelf/add" => Self::ShelfAdd,
            "/api/v1/account/fanqie/shelf/delete" => Self::ShelfDelete,
            "/api/v1/account/fanqie/shelf/update" => Self::ShelfUpdate,
            "/api/v1/account/fanqie/progress/update" => Self::ProgressUpdate,
            "/api/v1/account/fanqie/comments/add" => Self::CommentAdd,
            "/api/v1/account/fanqie/comments/reply" => Self::CommentReply,
            "/api/v1/account/fanqie/recommend" => Self::Recommend,
            "/api/v1/account/fanqie/recommend/channels" => Self::RecommendChannels,
            "/api/v1/account/fanqie/recommend/series-feed" => Self::RecommendSeriesFeed,
            "/api/v1/account/fanqie/chase/update" => Self::ChaseUpdate,
            "/api/v1/account/fanqie/subscribe/delete" => Self::SubscribeDelete,
            "/api/v1/account/fanqie/urge/add" => Self::UrgeAdd,
            "/api/v1/account/fanqie/video-shelf/update" => Self::VideoShelfUpdate,
            "/api/v1/account/fanqie/booklist/add" => Self::BooklistAdd,
            "/api/v1/account/fanqie/booklist/info/update" => Self::BooklistInfoUpdate,
            "/api/v1/account/fanqie/booklist/relation/update" => Self::BooklistRelationUpdate,
            "/api/v1/account/fanqie/reader/correction" => Self::ReaderCorrection,
            "/api/v1/account/fanqie/reader/typo" => Self::ReaderTypo,
            "/api/v1/account/fanqie/reader/unlock" => Self::ReaderUnlock,
            "/api/v1/account/fanqie/reader/read-end" => Self::ReaderReadEnd,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Self::ShelfAdd => "shelf_add",
            Self::ShelfDelete => "shelf_delete",
            Self::ShelfUpdate => "shelf_update",
            Self::ProgressUpdate => "progress_update",
            Self::CommentAdd => "comment_add",
            Self::CommentReply => "comment_reply",
            Self::Recommend => "recommend",
            Self::RecommendChannels => "recommend_channels",
            Self::RecommendSeriesFeed => "recommend_series_feed",
            Self::ChaseUpdate => "chase_update",
            Self::SubscribeDelete => "subscribe_delete",
            Self::UrgeAdd => "urge_add",
            Self::VideoShelfUpdate => "video_shelf_update",
            Self::BooklistAdd => "booklist_add",
            Self::BooklistInfoUpdate => "booklist_info_update",
            Self::BooklistRelationUpdate => "booklist_relation_update",
            Self::ReaderCorrection => "reader_correction",
            Self::ReaderTypo => "reader_typo",
            Self::ReaderUnlock => "reader_unlock",
            Self::ReaderReadEnd => "reader_read_end",
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct AccountWriteRequest {
    cookie: String,
    book_id: Option<String>,
    item_id: Option<String>,
    index: Option<u64>,
    read_progress: Option<u64>,
    genre_type: Option<u64>,
    group_id: Option<String>,
    group_name: Option<String>,
    text: Option<String>,
    group_type: Option<i64>,
    data_type: Option<i64>,
    commit_source: Option<i64>,
    comment_type: Option<i64>,
    tab_type: Option<u32>,
    tab_index: Option<u32>,
    offset: Option<u32>,
    cell_id: Option<String>,
    para_index: Option<u64>,
    para_content: Option<String>,
    reply_to_comment_id: Option<String>,
    reply_to_user_id: Option<String>,
    reply_to_reply_id: Option<String>,
    is_add: Option<bool>,
    // Subscribe/urge/video-shelf writes (APK 7.4.7.32 RPC models);
    // book_type is shared with chase/update (ReadingBookType).
    item_ids: Option<Vec<String>>,
    urge_type: Option<u32>,
    operate_type: Option<u32>,
    book_type: Option<u32>,
    booklist_id: Option<String>,
    title: Option<String>,
    description: Option<String>,
    relation_type: Option<i64>,
    duration: Option<u64>,
    wrong_words: Option<String>,
    correct_words: Option<String>,
    context_content: Option<String>,
    correct_type: Option<i64>,
    chapter_num: Option<u64>,
}

fn response(status: u16, payload: Value) -> Response {
    let mut r = Response::json(status, &payload);
    r.headers.push(("cache-control".into(), "no-store".into()));
    r
}
fn failure(status: u16, message: &str) -> Response {
    // Account routes bypass dispatch's error log; without this their
    // failures were invisible in both logs. Message is always a static
    // local string - never the cookie, request or response body.
    if status >= 500 {
        log::error!("account_write failed status={status} error={message}");
    } else {
        log::warn!("account_write failed status={status} error={message}");
    }
    response(status, json!({"success": false, "error": message}))
}

pub(crate) fn numeric(value: Option<&str>) -> Option<i64> {
    let v = value?;
    if v.is_empty() || v.len() > 19 || !v.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    v.parse::<i64>().ok().filter(|id| *id > 0)
}

fn cookie_field<'a>(cookie: &'a str, name: &str) -> Option<&'a str> {
    cookie.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        (k == name && !v.is_empty()).then_some(v)
    })
}

pub(crate) fn valid_cookie(cookie: &str) -> bool {
    !cookie.is_empty()
        && cookie.len() <= 12 * 1024
        && cookie.bytes().all(|b| (0x20..=0x7e).contains(&b))
        && ["sessionid", "sessionid_ss", "sid_tt"]
            .iter()
            .any(|n| cookie_field(cookie, n).is_some())
}

struct UpstreamCall {
    method: &'static str,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
}

fn web_headers(cookie: &str, csrf: &str, json_body: bool) -> Vec<(String, String)> {
    let mut h = vec![
        ("Cookie".into(), cookie.to_owned()),
        ("User-Agent".into(), BROWSER_UA.into()),
        ("Origin".into(), WEB_ORIGIN.into()),
        (
            "Referer".into(),
            format!("{WEB_ORIGIN}/bookshelf?enter_from=menu"),
        ),
        // Live-verified 2026-12-19: only x-tt-passport-csrf-token works;
        // x-secsdk-csrf-token (alone or alongside) gets HTTP 403.
        ("x-tt-passport-csrf-token".into(), csrf.to_owned()),
    ];
    if json_body {
        h.push(("Content-Type".into(), "application/json".into()));
    }
    h
}

/// Paragraph business_param shared by comment add and reply (recipe
/// source MoYiC6/fanqie-desktop para_business; implementation自写).
#[allow(clippy::result_large_err)]
fn para_business_param(book_id: i64, input: &AccountWriteRequest) -> Result<Value, Response> {
    let para = input
        .para_index
        .ok_or_else(|| failure(400, "缺少 para_index"))?;
    if para > 100_000 {
        return Err(failure(400, "para_index 超出允许范围"));
    }
    let content = input
        .para_content
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .ok_or_else(|| failure(400, "段评形状缺少 para_content（段落原文）"))?;
    if content.chars().count() > 2000 {
        return Err(failure(400, "para_content 过长"));
    }
    let utf16_len = content.encode_utf16().count();
    Ok(
        json!({"book_id": book_id.to_string(), "item_version": "0", "para_content": content,
        "pos_v1": {"start_para_index": para, "end_para_index": para,
        "start_word_pos": 0, "end_word_pos": utf16_len,
        "start_media_index": 0, "end_media_index": 0}}),
    )
}

/// Signed App POST (70132 query bag, real device/iid) shared by
/// paragraph add/reply and the booklist writes; iid=0 is known to
/// return 103001 on the comment surface.
fn app_signed_post(
    app_origin: &str,
    path: &str,
    cookie: &str,
    payload: &Value,
    device: Option<(&str, &str)>,
) -> UpstreamCall {
    let body = serde_json::to_vec(payload).unwrap_or_default();
    let (device_id, install_id) = device.unwrap_or(("0", "0"));
    // Query bag mirrors MoYiC6/fanqie-desktop build_query +
    // compliance_status=0 (recipe source cited in CommentAdd).
    let query = format!(
        "iid={install_id}&device_id={device_id}&ac=wifi&channel=43536163a\
         &aid=1967&app_name=novelapp&version_code=70132&version_name=7.0.1.32\
         &device_platform=android&os=android&ssmix=a&os_version=10\
         &device_type=P30&device_brand=realme&update_version_code=70132\
         &manifest_version_code=70132&pv_player=70132&compliance_status=0"
    );
    let mut headers = Manager::new().generate_headers(&query, Some(&body));
    headers.push(("Cookie".into(), cookie.to_owned()));
    headers.push(("User-Agent".into(), "com.dragon.read".into()));
    headers.push((
        "Content-Type".into(),
        "application/json; charset=utf-8".into(),
    ));
    UpstreamCall {
        method: "POST",
        url: format!("{app_origin}{path}?{query}"),
        headers,
        body: Some(body),
    }
}

/// Reader-tool feedback text (correction/typo): trimmed, non-empty,
/// ≤500 chars, no control characters except newline. Bounded locally
/// like comment text so an account-bound packet never carries an
/// absurd payload upstream.
#[allow(clippy::result_large_err)]
fn reader_text(input: &AccountWriteRequest) -> Result<&str, Response> {
    let text = input
        .text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| failure(400, "缺少 text"))?;
    if text.chars().count() > 500 {
        return Err(failure(400, "text 过长"));
    }
    if text.chars().any(|c| c.is_control() && c != '\n') {
        return Err(failure(400, "text 含控制字符"));
    }
    Ok(text)
}

/// Optional paragraph anchor for correction/typo, same bound as the
/// paragraph-comment shape.
#[allow(clippy::result_large_err)]
fn reader_para_index(input: &AccountWriteRequest) -> Result<Option<u64>, Response> {
    match input.para_index {
        Some(para) if para > 100_000 => Err(failure(400, "para_index 超出允许范围")),
        other => Ok(other),
    }
}

/// Optional bounded feedback word/context (typo/correction).
#[allow(clippy::result_large_err)]
fn reader_bounded_text(value: Option<&str>, max: usize) -> Result<Option<&str>, Response> {
    let text = value.map(str::trim).filter(|t| !t.is_empty());
    match text {
        Some(t) if t.chars().count() > max => Err(failure(400, "反馈文本过长")),
        Some(t) if t.chars().any(|c| c.is_control() && c != '\n') => {
            Err(failure(400, "反馈文本含控制字符"))
        }
        other => Ok(other),
    }
}

/// Builds the fixed upstream call for one action. No caller URL/path/header
/// is accepted; every recipe is pinned here.
#[allow(clippy::result_large_err)] // Response is the dispatch error type
fn build_call(
    action: Action,
    input: &AccountWriteRequest,
    web_origin: &str,
    app_origin: &str,
    now_ms: i64,
    device: Option<(&str, &str)>,
) -> Result<UpstreamCall, Response> {
    let cookie = input.cookie.trim();
    // Website writes need the CSRF token from the cookie; without it the
    // recipe is known-incomplete, so refuse locally instead of sending a
    // request the evidence says will fail (and might trip risk controls).
    let csrf = |required: bool| -> Result<&str, Response> {
        match cookie_field(cookie, "passport_csrf_token") {
            // The token is copied into a header verbatim; only accept the
            // shape a real passport token has (printable ASCII, no
            // whitespace/control bytes, bounded length).
            Some(v) if v.len() <= 512 && v.bytes().all(|b| (0x21..=0x7e).contains(&b)) => Ok(v),
            Some(_) => Err(failure(400, "passport_csrf_token 格式无效")),
            None if required => Err(failure(
                400,
                "cookie 缺少 passport_csrf_token，网站侧写接口无法构造 CSRF 头",
            )),
            None => Ok(""),
        }
    };
    let book_id =
        || numeric(input.book_id.as_deref()).ok_or_else(|| failure(400, "book_id 必须是数字 id"));
    match action {
        Action::ShelfAdd | Action::ShelfDelete => {
            let id = book_id()?;
            let (path, payload) = if action == Action::ShelfAdd {
                (
                    "/reading/bookapi/bookshelf/add/v:version/?aid=1967&iid=0&version_code=57700&update_version_code=57700",
                    json!({"identify_data":[{"book_id":id.to_string(),"book_type":0,"asterisked":false,"modify_time":now_ms}],"add_book_source":0}),
                )
            } else {
                (
                    "/reading/bookapi/bookshelf/delete/v:version/?aid=1967&iid=0&version_code=57700&update_version_code=57700",
                    json!({"identify_data":[{"book_id":id.to_string(),"book_type":0,"remove_type":1,"modify_time":now_ms}]}),
                )
            };
            Ok(UpstreamCall {
                method: "POST",
                url: format!("{web_origin}{path}"),
                headers: web_headers(cookie, csrf(true)?, true),
                body: Some(serde_json::to_vec(&payload).unwrap_or_default()),
            })
        }
        Action::ShelfUpdate => {
            let id = book_id()?;
            let group_id = match input.group_id.as_deref() {
                Some(g) => {
                    Some(numeric(Some(g)).ok_or_else(|| failure(400, "group_id 必须是数字 id"))?)
                }
                None => None,
            };
            let group_name = input
                .group_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            // Live-verified 2026-12-19: group_id alone returns code=0 but
            // the book lands ungrouped; group_name is what actually moves
            // it (group_id+group_name also works). Require the name.
            let Some(group_name) = group_name else {
                return Err(failure(
                    400,
                    "group_name 必填（实测只带 group_id 返回 code=0 但落入未分组）",
                ));
            };
            if group_name.chars().count() > 32 {
                return Err(failure(400, "group_name 过长"));
            }
            let mut entry = json!({"book_id":id.to_string(),"book_type":0,"modify_time":now_ms});
            if let Some(g) = group_id {
                entry["group_id"] = json!(g.to_string());
            }
            entry["group_name"] = json!(group_name);
            Ok(UpstreamCall {
                method: "POST",
                url: format!("{web_origin}/reading/bookapi/bookshelf/update/v:version/?aid=1967&iid=0&version_code=57700"),
                headers: web_headers(cookie, csrf(true)?, true),
                body: Some(serde_json::to_vec(&json!({"book_data":[entry]})).unwrap_or_default()),
            })
        }
        Action::ProgressUpdate => {
            let id = book_id()?;
            let item = numeric(input.item_id.as_deref())
                .ok_or_else(|| failure(400, "item_id 必须是数字 id"))?;
            let index = input
                .index
                .ok_or_else(|| failure(400, "缺少 index（章序号）"))?;
            if index > 10_000 {
                return Err(failure(400, "index 超出允许范围"));
            }
            // Measured 2026-12-19: progress rows carry read_progress as its
            // own integer (not the chapter index) and genre_type per book
            // (observed 0). Callers syncing from a progress row should pass
            // both through; defaults keep the downstream recipe shape.
            let read_progress = input.read_progress.unwrap_or(index);
            if read_progress > 100_000 {
                return Err(failure(400, "read_progress 超出允许范围"));
            }
            let genre_type = input.genre_type.unwrap_or(1);
            if genre_type > 10 {
                return Err(failure(400, "genre_type 超出允许范围"));
            }
            let url = format!(
                "{web_origin}/api/reader/book/update_progress?book_id={id}&item_id={item}\
                 &read_progress={read_progress}&index={index}&read_timestamp={}&genre_type={genre_type}",
                now_ms / 1000
            );
            Ok(UpstreamCall {
                method: "POST",
                url,
                headers: web_headers(cookie, csrf(true)?, false),
                body: None,
            })
        }
        Action::CommentAdd => {
            // Paragraph comment tuple (group_type=15, data_type=1,
            // comment_type=0, commit_source=2) from MoYiC6/fanqie-desktop
            // comment_add (complete implementation, 2026-12-17), cited as
            // recipe source; implementation written independently.
            // Non-paragraph shapes still require explicit tuple.
            let id = book_id()?;
            let text = input
                .text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| failure(400, "缺少 text"))?;
            if text.chars().count() > 500 {
                return Err(failure(400, "text 过长"));
            }
            let is_para = input.para_index.is_some();
            let group_type = input
                .group_type
                .or(if is_para { Some(15) } else { None })
                .ok_or_else(|| failure(400, "缺少 group_type（非段评形状须调用方显式给）"))?;
            let data_type = input
                .data_type
                .or(if is_para { Some(1) } else { None })
                .ok_or_else(|| failure(400, "缺少 data_type（非段评形状须调用方显式给）"))?;
            let commit_source = input
                .commit_source
                .or(if is_para { Some(2) } else { None })
                .ok_or_else(|| failure(400, "缺少 commit_source（非段评形状须调用方显式给）"))?;
            let comment_type = input.comment_type.unwrap_or(0);
            // Official enum magnitudes in our evidence: group_type 1/15,
            // data_type 1, comment_type 0..=2, commit_source 12/13 and
            // 1500 (danmaku) as the largest known. 10_000 leaves an order
            // of magnitude of headroom over 1500 while still rejecting
            // absurd values locally instead of forwarding them.
            if ![group_type, data_type, commit_source, comment_type]
                .iter()
                .all(|v| (0..=10_000).contains(v))
            {
                return Err(failure(400, "评论枚举超出允许范围"));
            }
            let group_id = match input.item_id.as_deref() {
                Some(v) => numeric(Some(v)).ok_or_else(|| failure(400, "item_id 必须是数字 id"))?,
                None => id,
            };
            let business_param = if input.para_index.is_some() {
                para_business_param(id, input)?
            } else {
                json!({"book_id": id.to_string()})
            };
            let payload = json!({
                "business_param": business_param,
                "comment_type": comment_type,
                "commit_source": commit_source,
                "data_type": data_type,
                "group_id": group_id.to_string(),
                "group_type": group_type,
                "text": text,
            });
            Ok(app_signed_post(
                app_origin,
                "/novel/commentapi/comment/add/v1/",
                cookie,
                &payload,
                device,
            ))
        }
        Action::CommentReply => {
            // Paragraph reply tuple (group_type=15, data_type=1,
            // commit_source=8, no comment_type) from MoYiC6/fanqie-desktop
            // reply_add (static recipe, cited; implementation自写).
            // Enums are pinned server-side; caller overrides are refused
            // so the shape cannot silently drift from the recipe.
            if input.group_type.is_some()
                || input.data_type.is_some()
                || input.commit_source.is_some()
                || input.comment_type.is_some()
            {
                return Err(failure(400, "段评回复枚举由服务端写死，不接受调用方覆盖"));
            }
            let id = book_id()?;
            let item = numeric(input.item_id.as_deref())
                .ok_or_else(|| failure(400, "item_id 必须是数字 id"))?;
            let text = input
                .text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| failure(400, "缺少 text"))?;
            if text.chars().count() > 500 {
                return Err(failure(400, "text 过长"));
            }
            let reply_to_comment_id = numeric(input.reply_to_comment_id.as_deref())
                .ok_or_else(|| failure(400, "reply_to_comment_id 必须是数字 id"))?;
            let reply_to_user_id = numeric(input.reply_to_user_id.as_deref())
                .ok_or_else(|| failure(400, "reply_to_user_id 必须是数字 id"))?;
            let mut payload = json!({
                "business_param": para_business_param(id, input)?,
                "commit_source": 8,
                "data_type": 1,
                "group_id": item.to_string(),
                "group_type": 15,
                "reply_to_comment_id": reply_to_comment_id.to_string(),
                "reply_to_userid": reply_to_user_id.to_string(),
                "text": text,
            });
            if let Some(v) = input.reply_to_reply_id.as_deref() {
                let reply_id = numeric(Some(v))
                    .ok_or_else(|| failure(400, "reply_to_reply_id 必须是数字 id"))?;
                payload["reply_to_replyid"] = json!(reply_id.to_string());
            }
            Ok(app_signed_post(
                app_origin,
                "/novel/commentapi/reply/add/v1/",
                cookie,
                &payload,
                device,
            ))
        }
        Action::ChaseUpdate => {
            // Chase-book add/remove. Recipe from com.dragon.read 7.4.7.32
            // static inspection (facts only): POST
            // /reading/bookapi/chase_book/update/v:version/ with
            // UpdateChaseBookRequest {update_datas:[{book_id (string),
            // is_add, book_type}]}. Live-verified 2026-12-26 (toggle
            // + restore): book_type must be a JSON number — the
            // numeric-string form drew 100103 PARAM_INVALID both ways.
            // Single-book only, bounded like the other account writes,
            // behind the same --account=write gate + pacing.
            let id = book_id()?;
            let is_add = input
                .is_add
                .ok_or_else(|| failure(400, "缺少 is_add（true=加入追更，false=移出）"))?;
            let book_type = input.book_type.unwrap_or(0);
            if !matches!(book_type, 0..=6 | 35) {
                return Err(failure(400, "book_type 超出允许范围"));
            }
            let payload = json!({"update_datas": [{
                "book_id": id.to_string(),
                "is_add": is_add,
                "book_type": book_type,
            }]});
            let body = serde_json::to_vec(&payload).unwrap_or_default();
            let (device_id, install_id) = device.unwrap_or(("0", "0"));
            let query = format!(
                "aid=1967&app_name=novelapp&device_platform=android&version_code=73932&version_name=7.3.9.32&device_id={device_id}&iid={install_id}"
            );
            let mut headers = Manager::new().generate_headers(&query, Some(&body));
            headers.push(("Cookie".into(), cookie.to_owned()));
            headers.push((
                "User-Agent".into(),
                crate::upstream::client::DEFAULT_USER_AGENT.into(),
            ));
            headers.push((
                "Content-Type".into(),
                "application/json; charset=utf-8".into(),
            ));
            Ok(UpstreamCall {
                method: "POST",
                url: format!("{app_origin}/reading/bookapi/chase_book/update/v1/?{query}"),
                headers,
                body: Some(body),
            })
        }
        Action::ReaderCorrection | Action::ReaderTypo => {
            // Reader feedback writes (P2 #18), body per dex models:
            // typo = TyposFeedbackRequest{feedback_data:{book_id,
            // item_id, written_report_data:{wrong_words,
            // correct_words, context_content, paragraph_index}}};
            // correction = ChapterCorrectionRequest{book_id, item_id,
            // correct_type, correct_info, written_report_data}.
            // Ids are int64 in both models (strings drew 101003).
            let id = book_id()?;
            let item = numeric(input.item_id.as_deref())
                .ok_or_else(|| failure(400, "item_id 必须是数字 id"))?;
            let wrong = reader_bounded_text(input.wrong_words.as_deref(), 200)?;
            let correct = reader_bounded_text(input.correct_words.as_deref(), 200)?;
            let context = reader_bounded_text(input.context_content.as_deref(), 1000)?;
            let mut report = json!({});
            if let Some(w) = wrong {
                report["wrong_words"] = json!(w);
            }
            if let Some(c) = correct {
                report["correct_words"] = json!(c);
            }
            if let Some(c) = context {
                report["context_content"] = json!(c);
            }
            if let Some(para) = reader_para_index(input)? {
                report["paragraph_index"] = json!(para);
            }
            let (path, payload) = if action == Action::ReaderTypo {
                if wrong.is_none() && correct.is_none() {
                    // Local text is the correction the caller wants
                    // recorded; without either word there is nothing
                    // for upstream to file.
                    report["correct_words"] = json!(reader_text(input)?);
                }
                (
                    "/reading/reader/feedback/typo/",
                    json!({"feedback_data": {
                        "book_id": id,
                        "item_id": item,
                        "written_report_data": report,
                    }}),
                )
            } else {
                let correct_type = input.correct_type.unwrap_or(0);
                if !(0..=100).contains(&correct_type) {
                    return Err(failure(400, "correct_type 超出允许范围"));
                }
                (
                    "/reading/reader/book/chapter/correction/v:version/",
                    json!({
                        "book_id": id,
                        "item_id": item,
                        "correct_type": correct_type,
                        "correct_info": reader_text(input)?,
                        "written_report_data": report,
                    }),
                )
            };
            Ok(app_signed_post(app_origin, path, cookie, &payload, device))
        }
        Action::ReaderUnlock | Action::ReaderReadEnd => {
            // Entitlement-adjacent writes (P2 #18): unlock can spend
            // the account's reading entitlement and read_end reports
            // under the account, so both stay behind
            // `--account=write` with the shared serialization/pacing.
            // Bodies per dex models: AddReadEndPermissionRequest
            // {book_id, item_id, duration} and
            // BookItemContentUnlockRequest{book_id, item_id,
            // chapter_num, source, unlock_mode}; ids int64 (the
            // string form drew 100103 live for read-end).
            if input.text.is_some() || input.para_index.is_some() {
                return Err(failure(400, "unlock/read-end 不接受 text/para_index"));
            }
            let id = book_id()?;
            let item = numeric(input.item_id.as_deref())
                .ok_or_else(|| failure(400, "item_id 必须是数字 id"))?;
            let (path, payload) = if action == Action::ReaderReadEnd {
                let duration = input
                    .duration
                    .ok_or_else(|| failure(400, "duration 参数必填"))?;
                if duration == 0 {
                    return Err(failure(400, "duration 必须为正"));
                }
                if duration > 86_400 {
                    return Err(failure(400, "duration 超出允许范围"));
                }
                (
                    "/reading/bookapi/permission/read_end/v:version/",
                    json!({"book_id": id, "item_id": item, "duration": duration}),
                )
            } else {
                let mut payload = json!({"book_id": id, "item_id": item});
                if let Some(chapter_num) = input.chapter_num {
                    if chapter_num > 100_000 {
                        return Err(failure(400, "chapter_num 超出允许范围"));
                    }
                    payload["chapter_num"] = json!(chapter_num);
                }
                ("/reading/bookapi/item/content/unlock/v:version/", payload)
            };
            Ok(app_signed_post(app_origin, path, cookie, &payload, device))
        }
        Action::Recommend => {
            // Read-only. Parameters mirror the existing homepage handler
            // exactly (reading724 bag + homepage fields); the only added
            // variable is the account Cookie header. No invented fields,
            // no out-of-range tab/offset values.
            let tab_type = input.tab_type.unwrap_or(2);
            let tab_index = input.tab_index.unwrap_or(0);
            let offset = input.offset.unwrap_or(0);
            if !matches!(tab_type, 2 | 5 | 8 | 9 | 11 | 16 | 24) || tab_index > 16 || offset > 1000
            {
                return Err(failure(400, "推荐参数超出官方客户端正常范围"));
            }
            let (device_id, install_id) = device.unwrap_or(("0", "0"));
            let mut p =
                crate::endpoints::Params::from_pairs(crate::endpoints::base::reading724_params());
            p.set("device_id", device_id);
            p.set("iid", install_id);
            for (k, v) in [
                ("last_search_query_from_rec", "false"),
                ("ClickedContent", ""),
                ("client_template", "0"),
                ("screen_width_px", "1281"),
                ("classic_tab_style", "v3"),
                ("first_use_category_select", "false"),
                ("last_session_video_tab_type", "0"),
                ("current_name", ""),
                ("disable_digg_stat", "false"),
                ("ecom_refresh_type", "0"),
                ("pad_column_cover", "0"),
                ("last_tab_type", "0"),
                ("req_rank_category_id", "0"),
                ("video_tab_cold_start", "0"),
                ("video_type_preferences_str", "[]"),
                ("auth_aweme", "false"),
                ("cold_start_is_double_gd", "false"),
                ("page_entry_time", "0"),
                ("cold_start_session", "1"),
                ("lore_tab_style", "v5"),
                ("device_level", "3"),
                ("unlimited_short_series_change_type", "0"),
                ("book_id", "0"),
                ("ecom_impression_start_time", "0"),
                ("enable_search_box_collapse", "false"),
                ("landing_bottom_tab_type", "0"),
                ("bottom_tab_type", "0"),
                ("top_tab_extra", ""),
                ("migration_top_tab_enable", "false"),
                ("auth_backward", "true"),
                ("pad_column_detail", "0"),
                ("after_genre_preference_popup", "0"),
                ("client_req_type", "1"),
                ("req_rank_algo", "101"),
                ("unlimited_short_series_next_offset", "0"),
                ("normal_session_cnt_in_day", "6"),
                ("cold_start_session_cnt_in_day", "2"),
                ("sys_mini_window", "1"),
                ("app_mini_window", "0"),
                ("har_status", "0"),
                ("cold_start_session_cnt_in_life", "2"),
                ("charging", "0"),
                ("normal_session_cnt_in_life", "6"),
                ("is_power_save_mode", "0"),
                ("app_dark_mode", "0"),
                ("screen_brightness", "36"),
                ("battery_pct", "10"),
                ("down_speed", "51430"),
                ("sys_dark_mode", "0"),
                ("font_scale", "100"),
                ("network_type", "4"),
                ("current_volume", "0"),
            ] {
                p.set(k, v);
            }
            p.set("tab_type", tab_type.to_string());
            p.set("tab_index", tab_index.to_string());
            p.set("last_tab_index", tab_index.to_string());
            p.set("offset", offset.to_string());
            let query = p.encoded();
            // Same signing and UA as the homepage handler's DeviceSigned
            // call (Manager headers over the query, com.dragon.read UA);
            // the Cookie header is the only added variable.
            let mut headers = vec![
                (
                    "User-Agent".into(),
                    crate::endpoints::base::UA_DRAGON.into(),
                ),
                ("Cookie".into(), cookie.to_owned()),
            ];
            headers.extend(Manager::new().generate_headers(&query, None));
            Ok(UpstreamCall {
                method: "GET",
                url: format!("{app_origin}/reading/bookapi/bookmall/tab/v?{query}"),
                headers,
                body: None,
            })
        }
        Action::RecommendChannels => {
            // Read-only. Mirrors the channel_tabs handler exactly; the
            // Cookie header is the only added variable. Measured
            // 2026-12-19: channels cross-condition Jaccard 0.026.
            let tab_type = input.tab_type.unwrap_or(16);
            if !matches!(tab_type, 2 | 5 | 8 | 9 | 11 | 16 | 24) {
                return Err(failure(400, "推荐参数超出官方客户端正常范围"));
            }
            let (device_id, install_id) = device.unwrap_or(("0", "0"));
            let mut p =
                crate::endpoints::Params::from_pairs(crate::endpoints::base::reading724_params());
            p.set("device_id", device_id);
            p.set("iid", install_id);
            for (k, v) in [
                ("last_tab_type", "-1"),
                ("client_template", "0"),
                ("bottom_tab_type", "7"),
                ("landing_bottom_tab_type", "0"),
                ("client_req_type", "3"),
                ("app_mode", "0"),
                ("classic_tab_style", "v3"),
                ("lore_tab_style", "v5"),
                ("migration_top_tab_enable", "false"),
                ("auth_aweme", "false"),
                ("auth_backward", "true"),
                ("cold_start_is_double_gd", "false"),
                ("after_genre_preference_popup", "0"),
                ("first_use_category_select", "false"),
                ("current_name", ""),
                ("book_id", "0"),
                ("last_tab_index", "0"),
                ("enable_search_box_collapse", "false"),
                ("top_tab_extra", ""),
            ] {
                p.set(k, v);
            }
            p.set("tab_type", tab_type.to_string());
            Ok(signed_get(
                app_origin,
                "/reading/bookapi/bookmall/tab/v",
                &p,
                cookie,
            ))
        }
        Action::RecommendSeriesFeed => {
            // Read-only. Mirrors the series_feed handler's parameter bag;
            // cell_id comes from a homepage/channels cell. Measured
            // 2026-12-19: same-cell cross-condition Jaccard 0.067.
            let cell_id = numeric(input.cell_id.as_deref())
                .ok_or_else(|| failure(400, "cell_id 必须是数字 id"))?;
            let tab_type = input.tab_type.unwrap_or(16);
            let offset = input.offset.unwrap_or(0);
            if !matches!(tab_type, 2 | 5 | 8 | 9 | 11 | 16 | 24) || offset > 1000 {
                return Err(failure(400, "推荐参数超出官方客户端正常范围"));
            }
            let (device_id, install_id) = device.unwrap_or(("0", "0"));
            let mut p =
                crate::endpoints::Params::from_pairs(crate::endpoints::base::reading724_params());
            p.set("device_id", device_id);
            p.set("iid", install_id);
            p.set("cell_id", cell_id.to_string());
            for (k, v) in [
                ("last_search_query_from_rec", "false"),
                ("ClickedContent", ""),
                ("client_template", "2"),
                ("last_tab_index", "0"),
                ("screen_width_px", "1281"),
                ("classic_tab_style", "v3"),
                ("first_use_category_select", "false"),
                ("last_session_video_tab_type", "0"),
                ("current_name", ""),
                ("disable_digg_stat", "false"),
                ("ecom_refresh_type", "0"),
                ("pad_column_cover", "0"),
                ("last_tab_type", "0"),
                ("req_rank_category_id", "0"),
                ("video_tab_cold_start", "0"),
                ("video_type_preferences_str", "[]"),
                ("auth_aweme", "false"),
                ("cold_start_is_double_gd", "false"),
                ("page_entry_time", "0"),
                ("cold_start_session", "1"),
                ("tab_index", "0"),
                ("lore_tab_style", "v5"),
                ("device_level", "3"),
                ("unlimited_short_series_change_type", "0"),
                ("unlimited_selector_change_type", "2"),
                ("book_id", "0"),
                ("ecom_impression_start_time", "0"),
                ("enable_search_box_collapse", "false"),
                ("landing_bottom_tab_type", "0"),
                ("bottom_tab_type", "0"),
                ("top_tab_extra", ""),
                ("migration_top_tab_enable", "false"),
                ("auth_backward", "true"),
                ("pad_column_detail", "0"),
                ("after_genre_preference_popup", "0"),
                ("client_req_type", "2"),
                ("req_rank_algo", "101"),
                ("unlimited_short_series_next_offset", "0"),
                ("normal_session_cnt_in_day", "6"),
                ("cold_start_session_cnt_in_day", "2"),
                ("sys_mini_window", "1"),
                ("app_mini_window", "0"),
                ("har_status", "0"),
                ("cold_start_session_cnt_in_life", "2"),
                ("charging", "0"),
                ("normal_session_cnt_in_life", "6"),
                ("is_power_save_mode", "0"),
                ("app_dark_mode", "0"),
                ("screen_brightness", "36"),
                ("battery_pct", "10"),
                ("down_speed", "51430"),
                ("sys_dark_mode", "0"),
                ("font_scale", "100"),
                ("network_type", "4"),
                ("current_volume", "0"),
            ] {
                p.set(k, v);
            }
            p.set("tab_type", tab_type.to_string());
            p.set("offset", offset.to_string());
            Ok(signed_get(
                app_origin,
                "/reading/bookapi/bookmall/cell/change/v",
                &p,
                cookie,
            ))
        }
        Action::SubscribeDelete => {
            // DelUserSubscribeItemRequest (APK 7.4.7.32 static model +
            // call sites). all_select is pinned false and not_del empty:
            // this route deletes exactly the listed items, never a
            // whole-tab wipe. tab_type is the SubscribeListTabType enum
            // (1..=15; observed list sites use 7/8).
            let ids = input
                .item_ids
                .as_deref()
                .filter(|v| !v.is_empty() && v.len() <= 50)
                .ok_or_else(|| failure(400, "item_ids 须为 1..=50 个数字 id"))?;
            if ids.iter().any(|id| numeric(Some(id)).is_none()) {
                return Err(failure(400, "item_ids 必须是数字 id"));
            }
            let tab_type = input.tab_type.unwrap_or(7);
            if !(1..=15).contains(&tab_type) {
                return Err(failure(400, "tab_type 超出官方枚举范围"));
            }
            let payload = json!({
                "item_id": ids,
                "all_select": false,
                "not_del_item_id": [],
                "is_online": false,
                "tab_type": tab_type,
            });
            Ok(app_rpc_call(
                app_origin,
                "/reading/user/subscribe/delete/v1/",
                cookie,
                &payload,
                device,
            ))
        }
        Action::UrgeAdd => {
            // AddUrgeUpdateRequest: official call sites set book_id +
            // item_id and leave urge_type at its 0 default.
            let id = book_id()?;
            let item = numeric(input.item_id.as_deref())
                .ok_or_else(|| failure(400, "item_id 必须是数字 id"))?;
            let urge_type = input.urge_type.unwrap_or(0);
            if urge_type > 1 {
                return Err(failure(400, "urge_type 超出官方取值范围"));
            }
            let payload = json!({
                "book_id": id.to_string(),
                "item_id": item.to_string(),
                "urge_type": urge_type,
            });
            Ok(app_rpc_call(
                app_origin,
                "/reading/ugc/urge_update/add/v1/",
                cookie,
                &payload,
                device,
            ))
        }
        Action::VideoShelfUpdate => {
            // UpdateBookShelfVideoInfoRequest with a single
            // UpdateBookShelfVideo entry. operate_type is
            // VideoShelfOperateType (0 AddShelf, 1 DelShelf,
            // 2 AddGroup, 3 DelGroup); book_type is ReadingBookType
            // (2 Watch for short series). Group ops need group_name.
            // Legacy top-level book_id_list/modify_time/shark_extra
            // stay unset, as in the observed call sites.
            let id = book_id()?;
            let operate_type = input
                .operate_type
                .filter(|v| *v <= 3)
                .ok_or_else(|| failure(400, "operate_type 须为 0..=3"))?;
            let book_type = input.book_type.unwrap_or(2);
            if !matches!(book_type, 0..=6 | 35) {
                return Err(failure(400, "book_type 超出官方枚举范围"));
            }
            let group_name = input
                .group_name
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty());
            if matches!(operate_type, 2 | 3) && group_name.is_none() {
                return Err(failure(400, "分组操作须带 group_name"));
            }
            if group_name.is_some_and(|v| v.chars().count() > 32) {
                return Err(failure(400, "group_name 过长"));
            }
            let mut entry = json!({
                "book_id": id.to_string(),
                "book_type": book_type,
                "modify_time": now_ms,
                "video_shelf_operate_type": operate_type,
            });
            if let Some(name) = group_name {
                entry["group_name"] = json!(name);
            }
            let payload = json!({
                "update_bookshelf_video_list": [entry],
                "is_cancelled": false,
            });
            Ok(app_rpc_call(
                app_origin,
                "/reading/bookapi/bookshelf/video/update/v1/",
                cookie,
                &payload,
                device,
            ))
        }
        Action::BooklistAdd | Action::BooklistInfoUpdate | Action::BooklistRelationUpdate => {
            // P2 #14 writes, bodies per dex models:
            // AddBooklistRequest{group_name, book_list: BookUnit[],
            // booklist_ids: Long[]}; UpdateBooklistInfoRequest
            // {list_id, list_name, req_type (UpdateMetaInfo=1/
            // DeleteBookList=2)}; UpdateBooklistRelationRequest
            // {target_list_id, src_list_ids, books: BookUnit[],
            // req_type (AddBookRelation=1/DeleteBookRelation=2)}.
            // The guessed title/booklist_id shape drew upstream 404
            // for add live; whether the model shape reaches a live
            // route is retested and recorded in docs/API.md.
            let booklist_id = match input.booklist_id.as_deref() {
                Some(v) => Some(
                    numeric(Some(v)).ok_or_else(|| failure(400, "booklist_id 必须是数字 id"))?,
                ),
                None => None,
            };
            let title = input
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if title.is_some_and(|s| s.chars().count() > 64) {
                return Err(failure(400, "title 过长"));
            }
            if input.description.is_some() {
                // No model field carries a description; refuse
                // locally instead of silently dropping caller data.
                return Err(failure(400, "description 上游模型无此字段，不接受"));
            }
            let book_unit = || -> Result<Value, Response> {
                Ok(
                    json!({"book_id": book_id()?.to_string(), "book_type": 0, "modify_time": now_ms}),
                )
            };
            let (path, payload) = match action {
                Action::BooklistAdd => {
                    // Create (title -> group_name) and/or add a book
                    // to existing lists (booklist_ids + book_list).
                    let mut payload = json!({});
                    if let Some(title) = title {
                        payload["group_name"] = json!(title);
                    }
                    if input.book_id.is_some() {
                        payload["book_list"] = json!([book_unit()?]);
                    }
                    if let Some(id) = booklist_id {
                        payload["booklist_ids"] = json!([id]);
                    }
                    if title.is_none() && !(booklist_id.is_some() && input.book_id.is_some()) {
                        return Err(failure(
                            400,
                            "booklist/add 需要 title（建单）或 booklist_id+book_id（加书）",
                        ));
                    }
                    ("/reading/bookapi/booklist/add/", payload)
                }
                Action::BooklistInfoUpdate => {
                    let Some(id) = booklist_id else {
                        return Err(failure(400, "booklist_id 必须是数字 id"));
                    };
                    let Some(title) = title else {
                        return Err(failure(400, "缺少 title"));
                    };
                    (
                        "/reading/bookapi/booklist/info/update/",
                        json!({"list_id": id, "list_name": title, "req_type": 1}),
                    )
                }
                _ => {
                    let Some(id) = booklist_id else {
                        return Err(failure(400, "booklist_id 必须是数字 id"));
                    };
                    let relation_type = input
                        .relation_type
                        .ok_or_else(|| failure(400, "缺少 relation_type"))?;
                    if !(1..=2).contains(&relation_type) {
                        return Err(failure(400, "relation_type 必须是 1（加书）或 2（删书）"));
                    }
                    (
                        "/reading/bookapi/booklist/relation/update/",
                        json!({
                            "target_list_id": id,
                            "books": [book_unit()?],
                            "req_type": relation_type,
                        }),
                    )
                }
            };
            Ok(app_signed_post(app_origin, path, cookie, &payload, device))
        }
    }
}

/// Signed App RPC POST (JSON model body) for the subscribe/urge/
/// video-shelf writes. Query bag mirrors the account_library reads
/// (73932, real device/iid) so the account family stays on one
/// profile; recipes are APK 7.4.7.32 static facts, not yet
/// live-verified against a real account.
fn app_rpc_call(
    app_origin: &str,
    path: &str,
    cookie: &str,
    payload: &Value,
    device: Option<(&str, &str)>,
) -> UpstreamCall {
    let body = serde_json::to_vec(payload).unwrap_or_default();
    let (device_id, install_id) = device.unwrap_or(("0", "0"));
    let query = format!(
        "aid=1967&app_name=novelapp&device_platform=android\
         &version_code=73932&version_name=7.3.9.32\
         &device_id={device_id}&iid={install_id}"
    );
    let mut headers = Manager::new().generate_headers(&query, Some(&body));
    headers.push(("Cookie".into(), cookie.to_owned()));
    headers.push((
        "User-Agent".into(),
        crate::upstream::client::DEFAULT_USER_AGENT.into(),
    ));
    headers.push((
        "Content-Type".into(),
        "application/json; charset=utf-8".into(),
    ));
    UpstreamCall {
        method: "POST",
        url: format!("{app_origin}{path}?{query}"),
        headers,
        body: Some(body),
    }
}

/// Signed read-only GET with the account Cookie as the only added
/// variable over the public handler's parameter bag.
fn signed_get(
    app_origin: &str,
    path: &str,
    params: &crate::endpoints::Params,
    cookie: &str,
) -> UpstreamCall {
    let query = params.encoded();
    let mut headers = vec![
        (
            "User-Agent".into(),
            crate::endpoints::base::UA_DRAGON.into(),
        ),
        ("Cookie".into(), cookie.to_owned()),
    ];
    headers.extend(Manager::new().generate_headers(&query, None));
    UpstreamCall {
        method: "GET",
        url: format!("{app_origin}{path}?{query}"),
        headers,
        body: None,
    }
}

pub async fn handle(ctx: &Ctx, req: &Request, action: Action) -> Response {
    if !ctx.account_write.load(std::sync::atomic::Ordering::SeqCst) {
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
    let input: AccountWriteRequest = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(_) => return failure(400, "账号接口参数无效"),
    };
    if !valid_cookie(input.cookie.trim()) {
        return failure(400, "未取得有效登录态，请重新在官方页面登录");
    }
    let device = if matches!(
        action,
        Action::CommentAdd
            | Action::ChaseUpdate
            | Action::CommentReply
            | Action::ReaderCorrection
            | Action::ReaderTypo
            | Action::ReaderUnlock
            | Action::ReaderReadEnd
            | Action::Recommend
            | Action::RecommendChannels
            | Action::RecommendSeriesFeed
            | Action::SubscribeDelete
            | Action::UrgeAdd
            | Action::VideoShelfUpdate
            | Action::BooklistAdd
            | Action::BooklistInfoUpdate
            | Action::BooklistRelationUpdate
    ) {
        match ctx.pool.get().await {
            Ok(d) => Some((d.device_id.clone(), d.install_id.clone())),
            Err(_) => return failure(503, "评论所需设备不可用"),
        }
    } else {
        None
    };
    let web_origin = ctx
        .account_origin_override
        .clone()
        .unwrap_or_else(|| WEB_ORIGIN.into());
    let app_origin = ctx
        .account_origin_override
        .clone()
        .unwrap_or_else(|| APP_ORIGIN.into());
    // True serialization + pacing: one account action (writes and the
    // cookie-bearing recommend alike) runs at a time, the guard covering
    // the upstream call below, and consecutive starts must respect the
    // pacing gap so a buggy caller cannot burst against the account.
    let mut gate = ACCOUNT_GATE.lock().await;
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
    let now_ms = crate::timeutil::now_secs() * 1000;
    let call = match build_call(
        action,
        &input,
        &web_origin,
        &app_origin,
        now_ms,
        device.as_ref().map(|(a, b)| (a.as_str(), b.as_str())),
    ) {
        Ok(c) => c,
        Err(r) => return r,
    };
    *gate = Some(std::time::Instant::now());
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
    // The code:0 wrapper below is the established contract and stays;
    // what was missing is any log trace when the wrapped call actually
    // failed (transport, non-JSON, non-200, business rejection), which
    // made a refused shelf/progress/comment write look successful.
    let upstream = match upstream {
        Ok(u) => u,
        Err(_) => {
            log::warn!(
                "account_write action={} upstream_status=0 kind=transport",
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
                "account_write action={} upstream_status={} kind=non_json body_len={}",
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
            "account_write action={} upstream_status={} kind=http_status",
            action.name(),
            upstream.status
        );
    } else if let Some((code, message)) = crate::core_log::envelope_rejection(&payload) {
        log::warn!(
            "account_write action={} upstream_status={} upstream_rejected code={code} message={message}",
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
