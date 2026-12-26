//! `search` endpoint (fanqie + reading). Port of `search.go`.

use futures::future::BoxFuture;
use serde_json::Value;

use crate::endpoints::base::{dragon_read_headers, Upstream, UpstreamMode, UpstreamRequestSpec};
use crate::endpoints::{Ctx, Params, Server};
use crate::error::{ApiError, ApiResult};

const FANQIE_SEARCH_URL: &str =
    "https://api.fanqiesdk.com/api/novel/channel/homepage/search/search/v1/?";
const FANQIE_SEARCH_QUERY_SUFFIX: &str = concat!(
    "&enterfrom_aid=&enter_from=inner_search&app_name=news_article",
    "&version_name=7.0.8&app_version=7.0.8&channel=tt_huawei2019_yz&version_code=708",
    "&device_platform=android&parent_enterfrom=novel_list&novel_host=&aid=13",
    "&scm_version=1.0.0.4112&device_type=25053RT47C&device_brand=Redmi",
    "&language=zh&os_api=35&os_version=15&openudid={openudid}",
    "&update_version_code=70899&plugin=0&tma_jssdk_version=1.10.0.0",
    "&rom_version=miui__os2.0.209.0.volcnxm",
);
const READING_SEARCH_URL: &str =
    "https://api5-normal-sinfonlineb.fqnovel.com/reading/bookapi/search/tab/v?";
const READING_SEARCH_QUERY_SUFFIX: &str = "&tab_name=store&pad_column_cover=0&is_first_enter_search=false&iid={install_id}&device_id={device_id}&ac=wifi&channel=xiaomi_1967_64&aid=1967&app_name=novelapp&version_code=65132&version_name=6.5.1.32&device_platform=android&os=android&ssmix=a&device_type=FRD-AL10&device_brand=honor&language=zh&os_api=28&os_version=9&manifest_version_code=65132&resolution=1080%2A1920&dpi=480&update_version_code=65132&pv_player=65132&gender=2&need_personal_recommend=1&player_so_load=1&is_android_pad_screen=0&host_abi=arm64-v8a&dragon_device_type=phone&rom_version=FRD-AL10%2B8.0.0.556%28C00%29&compliance_status=0";

fn strip_control_chars(b: &[u8]) -> Vec<u8> {
    b.iter()
        .copied()
        .filter(|c| {
            !((*c <= 0x08) || *c == 0x0B || *c == 0x0C || (0x0E..=0x1F).contains(c) || *c == 0x7F)
        })
        .collect()
}

fn trunc_bytes(b: &[u8], n: usize) -> String {
    if b.len() <= n {
        String::from_utf8_lossy(b).into_owned()
    } else {
        format!("{}...", String::from_utf8_lossy(&b[..n]))
    }
}

async fn search_fanqie(ctx: &Ctx, query: &str, offset: &str) -> ApiResult<Value> {
    let u = format!(
        "{FANQIE_SEARCH_URL}q={}&offset={}{FANQIE_SEARCH_QUERY_SUFFIX}",
        crate::endpoints::util::go_query_escape(query),
        crate::endpoints::util::go_query_escape(offset),
    );

    let raw = Upstream::new(ctx.up.clone())
        .raw(&UpstreamRequestSpec {
            // The suffix carries `openudid={openudid}`, and the only path that
            // substitutes device placeholders is DeviceSigned - `encode_query`
            // restores the `%7B...%7D` forms precisely so that substitution can
            // happen. Under Signed the literal placeholder went out unchanged.
            mode: UpstreamMode::DeviceSigned,
            raw_url: Some(u),
            headers: crate::endpoints::util::user_agent_headers(
                "com.ss.android.article.news/13400",
            ),
            ..Default::default()
        })
        .await?;
    let raw = strip_control_chars(&raw);
    serde_json::from_slice(&raw).map_err(|e| {
        ApiError::Internal(format!(
            "parse fanqie json: {e} (first 100: {})",
            trunc_bytes(&raw, 100)
        ))
    })
}

async fn search_reading(ctx: &Ctx, query: &str, offset: &str, q: &Params) -> ApiResult<Value> {
    let count = crate::endpoints::util::default_val(&q.get_str("count"), "0");
    let tab_type = crate::endpoints::util::default_val(&q.get_str("tab_type"), "1");
    let passback = crate::endpoints::util::default_val(&q.get_str("passback"), offset);
    let esc = crate::endpoints::util::go_query_escape;
    let u = format!(
        "{READING_SEARCH_URL}bookshelf_search_plan=4&offset={}&user_is_login=1&bookstore_tab=2&passback={}&query={}&count={}&search_source=1&clicked_content=search_history&use_lynx=false&use_correct=true&tab_type={}{READING_SEARCH_QUERY_SUFFIX}",
        esc(offset),
        esc(&passback),
        esc(query),
        esc(&count),
        esc(&tab_type),
    );
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            raw_url: Some(u),
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await
}

fn handle<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let query = {
            let primary = params.get_str("query");
            if primary.is_empty() {
                params.get_str("q")
            } else {
                primary
            }
        };
        if query.is_empty() {
            return Err(ApiError::BadRequest("missing query parameter".to_string()));
        }
        let offset = crate::endpoints::util::default_val(&params.get_str("offset"), "0");
        if params.get_str("search_type") == "fanqie" {
            return search_fanqie(ctx, &query, &offset).await;
        }
        search_reading(ctx, &query, &offset, params).await
    })
}

/// The bookstore search-bar cue words (`/reading/bookapi/search/cue/v`).
///
/// The official bar rotates `data_v1[]` with the response's `rotate_interval_ms`
/// (`SearchWordDisplayView.m` → `VerticalFlipper.setFlipInterval`). The request
/// shape follows `y.java R()`/`j0()`: `search_source=1` (BOOKSTORE),
/// `bookstore_tab` is the tab's `tab_type`, `cue_type` rides the query.
fn search_cue<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let cue_type = crate::endpoints::util::default_val(&params.get_str("cue_type"), "0");
        let bookstore_tab = crate::endpoints::util::default_val(&params.get_str("tab_type"), "2");
        let tab_name = params.get_str("tab_name");
        let mut p = crate::endpoints::home::reading724_params();
        p.set("cue_type", cue_type);
        p.set("bookstore_tab", bookstore_tab);
        p.set("user_is_login", "0");
        p.set("search_source", "1");
        if !tab_name.is_empty() {
            p.set("tab_name", tab_name.clone());
        }
        let spec = UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: crate::endpoints::base::HOST_FQNOVEL.to_string(),
            path: "/reading/bookapi/search/cue/v".to_string(),
            params: p.to_pairs(),
            headers: dragon_read_headers(),
            ..Default::default()
        };
        Upstream::new(ctx.up.clone()).json(&spec).await
    })
}

/// The hot search board for the empty search screen.
///
/// Upstream is the 热搜榜 rank list (`/reading/bookapi/search/rank_list/v:version/`,
/// `show_type=472`), passed through unchanged. A 2026-10-30 HAR capture of the
/// official client shows this endpoint returns one cell with 50 tags
/// (`tag_title` plus `tag_attached` 热搜值 and `display_tag` 巅峰榜/热聊…),
/// while the search landing plan used before (`/reading/bookapi/plan/v`,
/// scene 10) returns only two `tag_title`s — which is why the board looked
/// truncated. `:version` is the literal path segment the official client
/// sends, not a placeholder.
fn hot_search<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let show_type = crate::endpoints::util::default_val(&params.get_str("show_type"), "472");
        let mut p = crate::endpoints::home::reading724_params();
        p.set("show_type", show_type);
        let spec = UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: crate::endpoints::base::HOST_FQNOVELC.to_string(),
            path: "/reading/bookapi/search/rank_list/v:version/".to_string(),
            params: p.to_pairs(),
            headers: dragon_read_headers(),
            ..Default::default()
        };
        Upstream::new(ctx.up.clone()).json(&spec).await
    })
}

/// The category front page (`/reading/bookapi/new_category/front/v`).
///
/// One GET returns the whole page: `data.category_tab_config.tab_list[]`,
/// each with `category_tab`/`tab_name` plus `cell_data[].atom_data[]
/// .category_data{name, pic_url, category_id}` tiles. Request shape from
/// `GetNewCategoryFrontPageRequest` (decompiled): `category_tab` is the
/// NewCategoryTabType (1=男频 by default), the rest are scene bookkeeping.
fn category_front<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let category_tab =
            crate::endpoints::util::default_val(&params.get_str("category_tab"), "1");
        let mut p = crate::endpoints::home::reading724_params();
        p.set("category_tab", category_tab);
        p.set("need_hot", "0");
        p.set("last_chose_tab", "1");
        p.set("source", "0");
        p.set("distinct_style", "0");
        p.set("new_category_tab", "1");
        p.set("sub_category_tab", "0");
        p.set("req_scene", "0");
        // v2 参数：官方 7.0.9.32 的分类页（同端点）拿到的是带 tab_list/
        // sub_tabs 的新 schema，缺这几个字段时服务端回退老结构
        // （rule.categoy_tab_dic + down_category 平铺）。
        p.set("category_tab_v2", "1");
        p.set("last_choose_tab_v2", "1");
        let spec = UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: crate::endpoints::base::HOST_FQNOVEL.to_string(),
            path: "/reading/bookapi/new_category/front/v".to_string(),
            params: p.to_pairs(),
            headers: dragon_read_headers(),
            ..Default::default()
        };
        Upstream::new(ctx.up.clone()).json(&spec).await
    })
}

/// 搜索联想词（独立维护新增，2026-12-13 真实验证）。
///
/// 冻结基线只有 `search_predict` 路由名、无 handler，番茄原路径不在
/// 任何材料里；候选试探命中 `GET /reading/bookapi/search/suggest/v`
/// 且参数名必须是 `q`（`keyword` 回 code=100103，`predict/v` 两参数
/// 名均 500）。响应 `data.query_result[]` + `query_result_v2[]`。
fn search_predict<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let q = {
            let primary = params.get_str("q");
            if primary.is_empty() {
                params.get_str("keyword")
            } else {
                primary
            }
        };
        if q.is_empty() {
            return Err(ApiError::BadRequest("missing q parameter".to_string()));
        }
        let mut p = crate::endpoints::home::reading724_params();
        p.set("q", q);
        let spec = UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: crate::endpoints::base::HOST_FQNOVEL.to_string(),
            path: "/reading/bookapi/search/suggest/v".to_string(),
            params: p.to_pairs(),
            headers: dragon_read_headers(),
            ..Default::default()
        };
        Upstream::new(ctx.up.clone()).json(&spec).await
    })
}

pub fn register(s: &mut Server) {
    s.add_route("search", handle);
    s.add_route("search_predict", search_predict);
    s.add_route("search_cue", search_cue);
    s.add_route("hot_search", hot_search);
    s.add_route("category_front", category_front);
    s.add_route("search_full_content", search_full_content);
    s.add_route("search_reader_content", search_reader_content);
    s.add_route("search_after_read", search_after_read);
    s.add_route("search_hot_tag", search_hot_tag);
    s.add_route("search_topic_suggest", search_topic_suggest);
    s.add_route("search_vision", search_vision);
    s.add_route("search_baike_landing", search_baike_landing);
    s.add_route("search_user_info", search_user_info);
    s.add_route("ai_search_common", ai_search_common);
    s.add_route("ai_search_conversation_info", ai_search_conversation_info);
    s.add_route("ai_search_latest_messages", ai_search_latest_messages);
    s.add_route("ai_search_load_more_messages", ai_search_load_more_messages);
    s.add_route("ai_search_post_chat_event", ai_search_post_chat_event);
    s.add_route("ai_search_im_chat_event", ai_search_im_chat_event);
    s.add_route("ai_search_clear_messages", ai_search_clear_messages);
    s.add_route(
        "ai_search_delete_message_range",
        ai_search_delete_message_range,
    );
    s.add_route("ai_search_update_feedback", ai_search_update_feedback);
    s.add_route("ai_answer_card_stream", ai_answer_card_stream);
    s.add_route("ai_dict_guess_query", ai_dict_guess_query);
    s.add_route("ai_dict_content_feedback", ai_dict_content_feedback);
}

// ---------------------------------------------------------------------------
// P2 #11 AI 搜索 + #12 搜索增强（独立维护新增，2026-12-26）
//
// 上游路径与方法来自 fanqie.apk 7.4.7.32 静态字符串（Retrofit 注解
// `$GET/$POST /reading/.../v:version/`），只取接口事实、未抄代码。
// 例外三条注解字符串未带方法：`ai_search_stream/common`（本地按 GET）、
// `ai_search_stream/im_chat_event` 与 `ai_answer_card_stream`（本地按
// POST）；方法为推断，未真实探测。
//
// 参数名同样无静态证据：本地契约参数同名转发（GET 走 query、POST 走
// JSON body），白名单外参数不转发、数值/长度本地有界校验，超界 400
// 且不打上游。真实上游参数名/必填组合须后续批准的真实探测复核，
// 在此之前本组路由的可用性未验证（仅 mock 契约测试），且不注入
// Cookie——需要登录态的 AI 会话面在匿名设备身份下可能被上游拒绝，
// 业务码信封原样透传。
//
// 流式面（post_chat_event / im_chat_event / answer_card）：现有架构
// 的 handler 返回单个 JSON Value、上游客户端整包缓冲（有 body 上限），
// 做不了增量透传；这里把整包响应聚合：JSON 信封原样返回，SSE/NDJSON
// 逐事件解析为 `data.events[]` 并标记 `stream_aggregated: true`。
// 限制：首字节延迟等于整包完成、超上限的流会被上游客户端截断报错，
// 真增量流式需另行改造 dispatch/loopback 响应通道。
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum FieldKind {
    /// 搜索词：去空白后 1..=200 字符、无控制字符。
    Query,
    /// 对话文本：去空白后 1..=2000 字符，允许换行/制表、无其它控制字符。
    Text,
    /// 纯数字 id，≤19 位。
    NumericId,
    /// 不透明 id（会话/消息）：`[A-Za-z0-9_-]{1,128}`。
    TokenId,
    /// 有界整数（含端点）。
    Int(i64, i64),
    /// 分页游标：≤512 字符、无空白/控制字符。
    Cursor,
    /// http(s) URL：≤2048 字符、无 userinfo。
    Url,
}

#[derive(Clone, Copy)]
struct Field {
    name: &'static str,
    kind: FieldKind,
    required: bool,
}

const fn req(name: &'static str, kind: FieldKind) -> Field {
    Field {
        name,
        kind,
        required: true,
    }
}

const fn opt(name: &'static str, kind: FieldKind) -> Field {
    Field {
        name,
        kind,
        required: false,
    }
}

struct Surface {
    upstream_path: &'static str,
    method: &'static str,
    stream: bool,
    /// 非幂等写：上游只尝试一次，防重试重复发表/删除/反馈。
    no_retry: bool,
    fields: &'static [Field],
    /// 至少提供其一的参数组（组内字段在 fields 中均为可选）。
    one_of: &'static [&'static str],
}

use FieldKind::{Cursor, Int, NumericId, Query, Text, TokenId, Url};

const OFFSET: Field = opt("offset", Int(0, 100_000));
const COUNT: Field = opt("count", Int(1, 100));
const TAB_TYPE: Field = opt("tab_type", Int(0, 100));
const BOOK_ID: Field = opt("book_id", NumericId);
const ITEM_ID: Field = opt("item_id", NumericId);
const CONVERSATION_ID: Field = req("conversation_id", TokenId);

const SURFACE_FULL_CONTENT: Surface = Surface {
    upstream_path: "/reading/bookapi/search/full_content/v:version/",
    method: "GET",
    stream: false,
    no_retry: false,
    fields: &[
        req("query", Query),
        OFFSET,
        COUNT,
        TAB_TYPE,
        opt("passback", Cursor),
    ],
    one_of: &[],
};
const SURFACE_READER_CONTENT: Surface = Surface {
    // APK 同时有 GET 与 POST 注解；本地只暴露 GET 读面。
    upstream_path: "/reading/bookapi/search/reader_content/v:version/",
    method: "GET",
    stream: false,
    no_retry: false,
    fields: &[req("query", Query), BOOK_ID, ITEM_ID, OFFSET, COUNT],
    one_of: &[],
};
const SURFACE_AFTER_READ: Surface = Surface {
    upstream_path: "/reading/bookapi/search/after_read/v:version/",
    method: "GET",
    stream: false,
    no_retry: false,
    fields: &[opt("query", Query), BOOK_ID, OFFSET, COUNT],
    one_of: &["query", "book_id"],
};
const SURFACE_HOT_TAG: Surface = Surface {
    upstream_path: "/reading/bookapi/search/hot-tag/v:version/",
    method: "GET",
    stream: false,
    no_retry: false,
    fields: &[TAB_TYPE, COUNT],
    one_of: &[],
};
const SURFACE_TOPIC_SUGGEST: Surface = Surface {
    upstream_path: "/reading/bookapi/search/topic/suggest/v:version/",
    method: "GET",
    stream: false,
    no_retry: false,
    fields: &[req("query", Query), OFFSET, COUNT],
    one_of: &[],
};
const SURFACE_VISION: Surface = Surface {
    upstream_path: "/reading/bookapi/search/vision/v:version/",
    method: "POST",
    stream: false,
    no_retry: false,
    fields: &[req("image_url", Url), opt("query", Query)],
    one_of: &[],
};
const SURFACE_BAIKE_LANDING: Surface = Surface {
    upstream_path: "/reading/bookapi/search/baike_landing/v:version/",
    method: "GET",
    stream: false,
    no_retry: false,
    fields: &[req("query", Query)],
    one_of: &[],
};
const SURFACE_USER_INFO: Surface = Surface {
    upstream_path: "/reading/bookapi/search/user-info/v:version/",
    method: "GET",
    stream: false,
    no_retry: false,
    fields: &[req("user_id", NumericId)],
    one_of: &[],
};
const SURFACE_AI_COMMON: Surface = Surface {
    upstream_path: "/reading/ai_search_stream/common/v:version/",
    method: "GET",
    stream: false,
    no_retry: false,
    fields: &[opt("query", Query), opt("scene", Int(0, 1000)), TAB_TYPE],
    one_of: &[],
};
const SURFACE_AI_CONVERSATION_INFO: Surface = Surface {
    upstream_path: "/reading/ai_search_stream/conversation_info/v:version/",
    method: "POST",
    stream: false,
    no_retry: false,
    fields: &[CONVERSATION_ID],
    one_of: &[],
};
const SURFACE_AI_LATEST_MESSAGES: Surface = Surface {
    upstream_path: "/reading/ai_search_stream/get_latest_messages/v:version/",
    method: "POST",
    stream: false,
    no_retry: false,
    fields: &[CONVERSATION_ID, COUNT],
    one_of: &[],
};
const SURFACE_AI_LOAD_MORE_MESSAGES: Surface = Surface {
    upstream_path: "/reading/ai_search_stream/load_more_messages/v:version/",
    method: "POST",
    stream: false,
    no_retry: false,
    fields: &[CONVERSATION_ID, opt("cursor", Cursor), COUNT],
    one_of: &[],
};
const SURFACE_AI_POST_CHAT_EVENT: Surface = Surface {
    upstream_path: "/reading/ai_search_stream/post_chat_event/v:version/",
    method: "POST",
    stream: true,
    no_retry: true,
    fields: &[
        opt("text", Text),
        opt("query", Query),
        opt("conversation_id", TokenId),
        opt("session_id", TokenId),
    ],
    one_of: &["text", "query"],
};
const SURFACE_AI_IM_CHAT_EVENT: Surface = Surface {
    upstream_path: "/reading/ai_search_stream/im_chat_event/v:version/",
    method: "POST",
    stream: true,
    no_retry: true,
    fields: &[
        CONVERSATION_ID,
        opt("text", Text),
        opt("event_type", Int(0, 1000)),
    ],
    one_of: &[],
};
const SURFACE_AI_CLEAR_MESSAGES: Surface = Surface {
    upstream_path: "/reading/ai_search_stream/clear_messages/v:version/",
    method: "POST",
    stream: false,
    no_retry: true,
    fields: &[CONVERSATION_ID],
    one_of: &[],
};
const SURFACE_AI_DELETE_MESSAGE_RANGE: Surface = Surface {
    upstream_path: "/reading/ai_search_stream/delete_chat_message_range/v:version/",
    method: "POST",
    stream: false,
    no_retry: true,
    fields: &[
        CONVERSATION_ID,
        req("start_message_id", TokenId),
        req("end_message_id", TokenId),
    ],
    one_of: &[],
};
const SURFACE_AI_UPDATE_FEEDBACK: Surface = Surface {
    upstream_path: "/reading/ai_search_stream/update_chat_message_feedback/v:version/",
    method: "POST",
    stream: false,
    no_retry: true,
    fields: &[
        req("message_id", TokenId),
        req("feedback", Int(0, 2)),
        opt("conversation_id", TokenId),
    ],
    one_of: &[],
};
const SURFACE_AI_ANSWER_CARD: Surface = Surface {
    upstream_path: "/reading/ai_answer_card_stream/v:version/",
    method: "POST",
    stream: true,
    no_retry: true,
    fields: &[
        req("query", Query),
        BOOK_ID,
        ITEM_ID,
        opt("scene", Int(0, 1000)),
    ],
    one_of: &[],
};
const SURFACE_AI_DICT_GUESS_QUERY: Surface = Surface {
    upstream_path: "/reading/bookapi/ai_dict/guess_your_query/v:version/",
    method: "GET",
    stream: false,
    no_retry: false,
    fields: &[req("query", Query), BOOK_ID, ITEM_ID],
    one_of: &[],
};
const SURFACE_AI_DICT_CONTENT_FEEDBACK: Surface = Surface {
    upstream_path: "/reading/bookapi/ai_dict/content_feedback/v:version/",
    method: "POST",
    stream: false,
    no_retry: true,
    fields: &[
        req("feedback", Int(0, 2)),
        opt("query", Query),
        BOOK_ID,
        ITEM_ID,
    ],
    one_of: &["query", "book_id"],
};

/// 本组全部本地参数名，逐个字面读取（文档契约检查靠字面量扫描）。
fn surface_param(params: &Params, name: &str) -> String {
    match name {
        "query" => params.get_str("query"),
        "text" => params.get_str("text"),
        "offset" => params.get_str("offset"),
        "count" => params.get_str("count"),
        "tab_type" => params.get_str("tab_type"),
        "passback" => params.get_str("passback"),
        "book_id" => params.get_str("book_id"),
        "item_id" => params.get_str("item_id"),
        "user_id" => params.get_str("user_id"),
        "image_url" => params.get_str("image_url"),
        "scene" => params.get_str("scene"),
        "conversation_id" => params.get_str("conversation_id"),
        "session_id" => params.get_str("session_id"),
        "cursor" => params.get_str("cursor"),
        "event_type" => params.get_str("event_type"),
        "start_message_id" => params.get_str("start_message_id"),
        "end_message_id" => params.get_str("end_message_id"),
        "message_id" => params.get_str("message_id"),
        "feedback" => params.get_str("feedback"),
        _ => String::new(),
    }
}

fn validate_field(field: &Field, raw: &str) -> ApiResult<Option<Value>> {
    let value = raw.trim();
    if value.is_empty() {
        if field.required {
            return Err(ApiError::BadRequest(format!("缺少{}参数", field.name)));
        }
        return Ok(None);
    }
    let bad = |why: &str| ApiError::BadRequest(format!("{}参数{why}", field.name));
    let no_control = !value.chars().any(|c| c.is_control());
    // 对话文本天然多行：只禁换行/制表以外的控制字符。
    let text_ok = !value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'));
    let text = match field.kind {
        Query if no_control && value.chars().count() <= 200 => value.to_string(),
        Text if text_ok && value.chars().count() <= 2000 => value.to_string(),
        NumericId if value.len() <= 19 && value.bytes().all(|b| b.is_ascii_digit()) => {
            value.to_string()
        }
        TokenId
            if value.len() <= 128
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') =>
        {
            value.to_string()
        }
        Cursor
            if value.len() <= 512
                && !value.chars().any(|c| c.is_whitespace() || c.is_control()) =>
        {
            value.to_string()
        }
        Url if valid_image_url(value) => value.to_string(),
        Int(lo, hi) => {
            let n: i64 = value.parse().map_err(|_| bad("必须是整数"))?;
            if !(lo..=hi).contains(&n) {
                return Err(bad("超出允许范围"));
            }
            return Ok(Some(Value::Number(n.into())));
        }
        _ => return Err(bad("不合法或超出允许范围")),
    };
    Ok(Some(Value::String(text)))
}

fn valid_image_url(value: &str) -> bool {
    if value.len() > 2048 || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let rest = match value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
    {
        Some(rest) => rest,
        None => return false,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty() && !authority.contains('@')
}

/// 整包流式响应聚合：JSON 信封原样；SSE/NDJSON 逐事件解析。
fn aggregate_stream(raw: &[u8]) -> ApiResult<Value> {
    let text = String::from_utf8_lossy(raw);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ApiError::Internal(
            "upstream stream returned empty body".to_string(),
        ));
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return Ok(value);
    }
    let mut format = "ndjson";
    let mut parsed_any = false;
    let mut events: Vec<Value> = Vec::new();
    // SSE 一个事件可由多行 `data:` 组成（以换行拼接、空行分隔）；
    // 先缓冲、事件结束时再整体解析，单行 JSON 不受影响。
    let mut data_buf: Vec<&str> = Vec::new();
    let flush = |buf: &mut Vec<&str>, events: &mut Vec<Value>, parsed_any: &mut bool| {
        if buf.is_empty() {
            return;
        }
        let payload = buf.join("\n");
        buf.clear();
        let payload = payload.trim();
        if payload.is_empty() || payload == "[DONE]" {
            return;
        }
        match serde_json::from_str::<Value>(payload) {
            Ok(value) => {
                *parsed_any = true;
                events.push(value);
            }
            Err(_) => events.push(Value::String(payload.to_string())),
        }
    };
    for line in trimmed.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            flush(&mut data_buf, &mut events, &mut parsed_any);
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            format = "sse";
            data_buf.push(rest.strip_prefix(' ').unwrap_or(rest));
        } else if line.starts_with("event:")
            || line.starts_with("id:")
            || line.starts_with("retry:")
            || line.starts_with(':')
        {
            // SSE 字段/注释行不是事件载荷；出现即说明是 SSE 流。
            format = "sse";
            flush(&mut data_buf, &mut events, &mut parsed_any);
        } else {
            flush(&mut data_buf, &mut events, &mut parsed_any);
            let payload = line.trim();
            if payload == "[DONE]" {
                continue;
            }
            match serde_json::from_str::<Value>(payload) {
                Ok(value) => {
                    parsed_any = true;
                    events.push(value);
                }
                Err(_) => events.push(Value::String(payload.to_string())),
            }
        }
    }
    flush(&mut data_buf, &mut events, &mut parsed_any);
    if format == "ndjson" && !parsed_any {
        // 纯文本整包：不按行拆事件，原样作为单个事件。SSE 流即使
        // 只有 [DONE]/字段行也保持 sse + 空事件，不回落成原文。
        format = "text";
        events = vec![Value::String(trimmed.to_string())];
    }
    Ok(serde_json::json!({
        "code": 0,
        "data": {
            "stream_aggregated": true,
            "format": format,
            "event_count": events.len(),
            "events": events,
        },
    }))
}

async fn run_surface(ctx: &Ctx, params: &Params, surface: &'static Surface) -> ApiResult<Value> {
    let mut fields: Vec<(&'static str, Value)> = Vec::new();
    for field in surface.fields {
        if let Some(value) = validate_field(field, &surface_param(params, field.name))? {
            fields.push((field.name, value));
        }
    }
    if !surface.one_of.is_empty()
        && !surface
            .one_of
            .iter()
            .any(|name| fields.iter().any(|(sent, _)| sent == name))
    {
        return Err(ApiError::BadRequest(format!(
            "缺少{}参数（{} 至少提供一个）",
            surface.one_of[0],
            surface.one_of.join("/")
        )));
    }

    let mut p = crate::endpoints::home::reading724_params();
    let (body, headers) = if surface.method == "POST" {
        let object: serde_json::Map<String, Value> = fields
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect();
        (
            Some(serde_json::to_vec(&Value::Object(object)).unwrap_or_default()),
            crate::endpoints::base::dragon_read_json_headers(),
        )
    } else {
        for (name, value) in fields {
            let text = match value {
                Value::String(s) => s,
                other => other.to_string(),
            };
            p.set(name, text);
        }
        (None, dragon_read_headers())
    };
    let spec = UpstreamRequestSpec {
        mode: UpstreamMode::DeviceSigned,
        method: Some(surface.method.to_string()),
        host: crate::endpoints::base::HOST_FQNOVEL.to_string(),
        path: surface.upstream_path.to_string(),
        params: p.to_pairs(),
        body,
        headers,
        no_retry: surface.no_retry,
        ..Default::default()
    };
    if surface.stream {
        let raw = Upstream::new(ctx.up.clone()).raw(&spec).await?;
        aggregate_stream(&raw)
    } else {
        Upstream::new(ctx.up.clone()).json(&spec).await
    }
}

macro_rules! surface_handler {
    ($name:ident, $surface:expr) => {
        fn $name<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
            Box::pin(run_surface(ctx, params, $surface))
        }
    };
}

surface_handler!(search_full_content, &SURFACE_FULL_CONTENT);
surface_handler!(search_reader_content, &SURFACE_READER_CONTENT);
surface_handler!(search_after_read, &SURFACE_AFTER_READ);
surface_handler!(search_hot_tag, &SURFACE_HOT_TAG);
surface_handler!(search_topic_suggest, &SURFACE_TOPIC_SUGGEST);
surface_handler!(search_vision, &SURFACE_VISION);
surface_handler!(search_baike_landing, &SURFACE_BAIKE_LANDING);
surface_handler!(search_user_info, &SURFACE_USER_INFO);
surface_handler!(ai_search_common, &SURFACE_AI_COMMON);
surface_handler!(ai_search_conversation_info, &SURFACE_AI_CONVERSATION_INFO);
surface_handler!(ai_search_latest_messages, &SURFACE_AI_LATEST_MESSAGES);
surface_handler!(ai_search_load_more_messages, &SURFACE_AI_LOAD_MORE_MESSAGES);
surface_handler!(ai_search_post_chat_event, &SURFACE_AI_POST_CHAT_EVENT);
surface_handler!(ai_search_im_chat_event, &SURFACE_AI_IM_CHAT_EVENT);
surface_handler!(ai_search_clear_messages, &SURFACE_AI_CLEAR_MESSAGES);
surface_handler!(
    ai_search_delete_message_range,
    &SURFACE_AI_DELETE_MESSAGE_RANGE
);
surface_handler!(ai_search_update_feedback, &SURFACE_AI_UPDATE_FEEDBACK);
surface_handler!(ai_answer_card_stream, &SURFACE_AI_ANSWER_CARD);
surface_handler!(ai_dict_guess_query, &SURFACE_AI_DICT_GUESS_QUERY);
surface_handler!(ai_dict_content_feedback, &SURFACE_AI_DICT_CONTENT_FEEDBACK);
