//! Book-family endpoints: `book_detail_legacy`, `book`, `directory`,
//! `books_batch`, `chapter_infos` (batch read, independent addition),
//! `novel_detail`, `related`, `forum_id`, `item_info` and `book_share`.
//! Port of `book_detail_legacy.go`, `book.go`, `directory.go`,
//! `novel_detail.go`, `related.go`, `forum_id.go`, `iteminfo.go` and
//! `book_share.go`. The shared `reading724Params` bag lives in
//! `endpoints::base`; the wrapper below only adapts it to `Params`.

use futures::future::BoxFuture;
use once_cell::sync::Lazy;
use rand::Rng;
use regex::Regex;
use serde_json::{json, Value};

use crate::endpoints::base::{
    dragon_read_headers, dragon_read_json_headers, Upstream, UpstreamMode, UpstreamRequestSpec,
    HOST_FQNOVEL, HOST_FQNOVELA, HOST_FQNOVELC, HOST_NOVEL_SNSSDK, UA_ANDROID_BROWSER,
};
use crate::endpoints::util::{clean_item_ids, default_val, go_query_escape, user_agent_headers};
use crate::endpoints::{Ctx, Params, Server, INTERNAL_COOKIE_KEY};
use crate::error::{ApiError, ApiResult};
use crate::sign::abogus::generate_a_bogus;

/// Go's `reading724Params` (content_util.go), in `Params` form.
fn reading724_params() -> Params {
    Params::from_pairs(crate::endpoints::base::reading724_params())
}

/// Go's `reading724LargeScreenParams` (content_util.go).
fn reading724_large_screen_params() -> Vec<(String, String)> {
    let mut p = reading724_params();
    p.set("resolution", "1280*2772");
    p.to_pairs()
}

// -------------------------------------------------------------------------
// book_detail_legacy
// -------------------------------------------------------------------------

const BOOK_DETAIL_LEGACY_PATH: &str = "/reading/bookapi/detail/v";
const BOOK_DETAIL_LEGACY_QUERY_SUFFIX: &str = "&aid=1967&app_name=novelapp&channel=xiaomi_1967_64&version_code=65132&version_name=6.5.1.32&device_platform=android&os=android&device_id={device_id}&iid={install_id}&ssmix=a&device_type=FRD-AL10&device_brand=honor&language=zh&os_api=28&os_version=9&manifest_version_code=65132&resolution=1080*1920&dpi=480&update_version_code=65132&pv_player=65132&ac=wifi&host_abi=arm64-v8a&dragon_device_type=phone&rom_version=FRD-AL10%2B8.0.0.556%28C00%29&compliance_status=0";

fn book_detail_legacy<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        if book_id.is_empty() {
            return Err(ApiError::BadRequest("缺少book_id参数".to_string()));
        }

        let u = format!(
            "{HOST_FQNOVEL}{BOOK_DETAIL_LEGACY_PATH}?book_id={}{BOOK_DETAIL_LEGACY_QUERY_SUFFIX}",
            go_query_escape(&book_id)
        );

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                raw_url: Some(u),
                headers: dragon_read_headers(),
                ..Default::default()
            })
            .await
    })
}

// -------------------------------------------------------------------------
// book
// -------------------------------------------------------------------------

const BOOK_DIRECTORY_DETAIL_URL: &str = "https://fanqienovel.com/api/reader/directory/detail?";
const BOOK_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Mobile Safari/537.36";
const MS_TOKEN_CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn book_headers() -> Vec<(String, String)> {
    vec![
        ("User-Agent".to_string(), BOOK_USER_AGENT.to_string()),
        ("Accept".to_string(), "application/json".to_string()),
    ]
}

/// Go's `generateMsToken`.
fn generate_ms_token(length: usize) -> String {
    let mut rng = rand::thread_rng();
    let mut b: Vec<u8> = Vec::with_capacity(length);
    for _ in 0..length {
        b.push(MS_TOKEN_CHARS[rng.gen_range(0..MS_TOKEN_CHARS.len())]);
    }
    String::from_utf8(b).unwrap_or_default()
}

fn book<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        if book_id.is_empty() {
            return Err(ApiError::BadRequest("缺少book_id参数".to_string()));
        }

        let query_string = format!("bookId={book_id}");
        let a_bogus = generate_a_bogus(&query_string, BOOK_USER_AGENT);
        let ms_token = generate_ms_token(182);

        let u = format!(
            "{BOOK_DIRECTORY_DETAIL_URL}{query_string}&msToken={}&a_bogus={}",
            go_query_escape(&ms_token),
            go_query_escape(&a_bogus)
        );

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::NoSign,
                raw_url: Some(u),
                headers: book_headers(),
                ..Default::default()
            })
            .await
    })
}

// -------------------------------------------------------------------------
// directory
// -------------------------------------------------------------------------

const DIRECTORY_READING_PATH: &str = "/reading/bookapi/directory/all_items/v";
const DIRECTORY_READING_QUERY_SUFFIX: &str = "&book_info_md5=&need_version=true&device_id={device_id}&ac=wifi&channel=xiaomi_1967_64&aid=1967&app_name=novelapp&version_code=65132&version_name=6.5.1.32&device_platform=android&os=android&ssmix=a&device_type=FRD-AL10&device_brand=honor&language=zh&os_api=28&os_version=9&manifest_version_code=65132&resolution=1080*1920&dpi=480&update_version_code=65132&pv_player=65132&=&need_personal_recommend=1&player_so_load=1&is_android_pad_screen=0&host_abi=arm64-v8a&dragon_device_type=phone&rom_version=FRD-AL10+8.0.0.556%28C00%29&compliance_status=0";
const DIRECTORY_NOVEL_PATH: &str = "/api/novel/book/directory/list/v1/";
const DIRECTORY_NOVEL_BOOK_ID_PREFIX: &str =
    "&channel=tt_huawei2019_yz&version_code=708&device_platform=android&parent_enterfrom=&book_id=";
const DIRECTORY_NOVEL_QUERY_SUFFIX: &str = concat!(
    "&aid=13&device_type=25053RT47C&os_version=15",
    "&openudid={openudid}",
    "&manifest_version_code=708&update_version_code=70899",
);

/// Go's `randomNumericID`: n random decimal digits.
fn random_numeric_id(n: usize) -> String {
    let mut rng = rand::thread_rng();
    let mut s = String::with_capacity(n);
    for _ in 0..n {
        s.push(char::from(b'0' + rng.gen_range(0..10u8)));
    }
    s
}

fn directory<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        if book_id.is_empty() {
            return Err(ApiError::BadRequest(
                "missing book_id parameter".to_string(),
            ));
        }
        if params.get_str("api_type") == "novel" {
            let device_id = random_numeric_id(16);
            let u = format!(
                "{HOST_NOVEL_SNSSDK}{DIRECTORY_NOVEL_PATH}?app_name=news_article&version_name=7.0.8&app_version=7.0.8&device_id={device_id}{DIRECTORY_NOVEL_BOOK_ID_PREFIX}{}{DIRECTORY_NOVEL_QUERY_SUFFIX}",
                go_query_escape(&book_id)
            );
            return Upstream::new(ctx.up.clone())
                .json(&UpstreamRequestSpec {
                    // `DIRECTORY_NOVEL_QUERY_SUFFIX` ends in
                    // `openudid={openudid}`; only DeviceSigned substitutes it,
                    // so under Signed the literal placeholder was sent.
                    mode: UpstreamMode::DeviceSigned,
                    raw_url: Some(u),
                    headers: user_agent_headers("com.ss.android.article.news"),
                    ..Default::default()
                })
                .await;
        }

        let u = format!(
            "{HOST_FQNOVEL}{DIRECTORY_READING_PATH}?book_type=0&item_data_list_md5=&catalog_data_md5=&book_id={}{DIRECTORY_READING_QUERY_SUFFIX}",
            go_query_escape(&book_id)
        );
        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                raw_url: Some(u),
                headers: user_agent_headers(UA_ANDROID_BROWSER),
                ..Default::default()
            })
            .await
    })
}

// -------------------------------------------------------------------------
// novel_detail
// -------------------------------------------------------------------------

const NOVEL_DETAIL_HOST: &str = "https://api3-normal-sinfonlinea.fqnovel.com";
const NOVEL_DETAIL_PATH: &str = "/reading/ugc/postdata/detail/v";

fn novel_detail_headers() -> Vec<(String, String)> {
    vec![
        ("User-Agent".to_string(), "com.dragon.read/70932 (Linux; U; Android 13; zh_CN; 2112123AC; Build/TKQ1.221114.001; Cronet/TTNetVersion:b9c3e521 2025-09-09 QuicVersion:c67e9834 2025-09-08)".to_string()),
        ("Accept".to_string(), "application/json; charset=utf-8,application/x-protobuf".to_string()),
        ("x-xs-from-web".to_string(), "0".to_string()),
        ("x-vc-bdturing-sdk-version".to_string(), "4.0.3.cn".to_string()),
        ("lc".to_string(), "101".to_string()),
        ("sdk-version".to_string(), "2".to_string()),
        ("passport-sdk-version".to_string(), "5051451".to_string()),
        ("x-tt-store-region".to_string(), "cn-sc".to_string()),
        ("x-tt-store-region-src".to_string(), "uid".to_string()),
        ("x-ss-dp".to_string(), "1967".to_string()),
    ]
}

fn novel_detail<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let post_id = params.get_str("post_id");
        if post_id.is_empty() {
            return Err(ApiError::BadRequest("缺少post_id参数".to_string()));
        }

        let mut p = Params::new();
        p.set("relative_id", "0");
        p.set("source_type", "16");
        p.set("relative_type", "5");
        p.set("post_id", post_id);
        p.set("ac", "wifi");
        p.set("channel", "43536133a");
        p.set("aid", "1967");
        p.set("app_name", "novelapp");
        p.set("version_code", "70932");
        p.set("version_name", "7.0.9.32");
        p.set("device_platform", "android");
        p.set("os", "android");
        p.set("ssmix", "a");
        p.set("device_type", "2112123AC");
        p.set("device_brand", "Xiaomi");
        p.set("language", "zh");
        p.set("os_api", "33");
        p.set("os_version", "13");
        p.set("manifest_version_code", "70932");
        p.set("resolution", "1080*2313");
        p.set("dpi", "440");
        p.set("update_version_code", "70932");
        p.set("host_abi", "armeabi-v7a");
        p.set("dragon_device_type", "phone");
        p.set("pv_player", "70932");
        p.set("compliance_status", "0");
        p.set("need_personal_recommend", "1");
        p.set("player_so_load", "1");
        p.set("is_android_pad_screen", "0");
        p.set("rom_version", "miui_V816_V816.0.10.0.TLDCNXM");

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::Signed,
                host: NOVEL_DETAIL_HOST.to_string(),
                path: NOVEL_DETAIL_PATH.to_string(),
                params: p.to_pairs(),
                headers: novel_detail_headers(),
                ..Default::default()
            })
            .await
    })
}

// -------------------------------------------------------------------------
// related
// -------------------------------------------------------------------------

const RELATED_PATH: &str = "/reading/reader/book/recommend_data_plan/v";

fn related<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        if book_id.is_empty() {
            return Err(ApiError::BadRequest(
                "missing book_id parameter".to_string(),
            ));
        }

        let mut p = reading724_params();
        // Keep insertion order: these pairs become the signed query bytes.
        for (key, value) in [
            ("book_id", book_id.as_str()),
            ("source", "5"),
            ("cdid", "{cdid}"),
        ] {
            p.set(key, value);
        }

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVEL.to_string(),
                path: RELATED_PATH.to_string(),
                params: p.to_pairs(),
                headers: user_agent_headers(UA_ANDROID_BROWSER),
                ..Default::default()
            })
            .await
    })
}

// -------------------------------------------------------------------------
// forum_id
// -------------------------------------------------------------------------

const FORUM_ID_PATH: &str = "/reading/ugc/item/mix_data/get/v";

/// `json.Marshal` in Go escapes `<`, `>` and `&` as `\u003c`, `\u003e`
/// and `\u0026`; `serde_json` does not, so apply the same escaping to the
/// serialized bytes to match the Go body byte-for-byte.
fn go_escape_json_html(body: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len());
    for b in body {
        match b {
            b'<' => out.extend_from_slice(b"\\u003c"),
            b'>' => out.extend_from_slice(b"\\u003e"),
            b'&' => out.extend_from_slice(b"\\u0026"),
            _ => out.push(b),
        }
    }
    out
}

fn forum_id<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let author_user_id = params.get_str("author_user_id");
        let book_id = params.get_str("book_id");
        let item_id = params.get_str("item_id");
        if author_user_id.is_empty() || book_id.is_empty() || item_id.is_empty() {
            return Err(ApiError::BadRequest(
                "缺少参数: author_user_id / book_id / item_id 均为必填".to_string(),
            ));
        }

        let body = go_escape_json_html(
            serde_json::to_vec(&json!({
                "author_user_id": author_user_id,
                "book_id": book_id,
                "count": 0,
                "include_other_item_data": false,
                "item_id": item_id,
                "should_not_impr": false,
                "source_type": 38,
            }))
            .map_err(|e| ApiError::Internal(e.to_string()))?,
        );

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVEL.to_string(),
                path: FORUM_ID_PATH.to_string(),
                params: reading724_large_screen_params(),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await
    })
}

// -------------------------------------------------------------------------
// item_info
// -------------------------------------------------------------------------

const ITEM_INFO_PATH: &str = "/api/novel/book/directory/detail/v/";

static ITEM_IDS_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d+(,\d+)*$").expect("item ids re"));

fn item_info_headers() -> Vec<(String, String)> {
    vec![
        ("User-Agent".to_string(), "Mozilla/5.0 (iPhone; CPU iPhone OS 16_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.5 Mobile/15E148 Safari/604.1".to_string()),
        ("Accept".to_string(), "application/json".to_string()),
        ("Referer".to_string(), format!("{HOST_NOVEL_SNSSDK}/")),
        ("Accept-Language".to_string(), "zh-CN,zh;q=0.9,en;q=0.8".to_string()),
    ]
}

fn item_info<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let raw = params.get_str("item_ids");
        if raw.is_empty() {
            return Err(ApiError::BadRequest(
                "missing item_ids parameter".to_string(),
            ));
        }
        let item_ids = clean_item_ids(&raw);
        if !ITEM_IDS_RE.is_match(&item_ids) {
            return Err(ApiError::BadRequest(
                "item_ids format invalid (comma-separated numeric ids)".to_string(),
            ));
        }

        let mut p = Params::new();
        p.set("aid", "1319");
        p.set("item_ids", item_ids);

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::NoSign,
                host: HOST_NOVEL_SNSSDK.to_string(),
                path: ITEM_INFO_PATH.to_string(),
                params: p.to_pairs(),
                headers: item_info_headers(),
                ..Default::default()
            })
            .await
    })
}

// -------------------------------------------------------------------------
// book_share
// -------------------------------------------------------------------------

const BOOK_SHARE_INFO_PATH: &str = "/reading/user/share/info/v?tone_id=0&share_type=0&group_id=";
const BOOK_SHARE_INFO_URL_SUFFIX: &str = "&only_share_status=false&status=0&ac=wifi&channel=xiaomi_1967_64&aid=1967&app_name=novelapp&version_code=65132&version_name=6.5.1.32&device_platform=android&os=android&ssmix=a&device_type=FRD-AL10&device_brand=honor&language=zh&os_api=28&os_version=9&manifest_version_code=65132&resolution=1080*1920&dpi=480&update_version_code=65132&pv_player=65132&gender=2&need_personal_recommend=1&player_so_load=1&is_android_pad_screen=0&host_abi=arm64-v8a&dragon_device_type=phone&rom_version=FRD-AL10+8.0.0.556%28C00%29&compliance_status=0";
const BOOK_SHARE_EXCERPT_PATH: &str = "/reading/bookapi/excerpt/list/v?limit=0&book_id=";
const BOOK_SHARE_EXCERPT_URL_SUFFIX: &str = "&iid={install_id}&device_id={device_id}&ac=wifi&channel=xiaomi_1967_64&aid=1967&app_name=novelapp&version_code=65132&version_name=6.5.1.32&device_platform=android&os=android&ssmix=a&device_type=FRD-AL10&device_brand=honor&language=zh&os_api=28&os_version=9&manifest_version_code=65132&resolution=1080*1920&dpi=480&update_version_code=65132&pv_player=65132&=&need_personal_recommend=1&player_so_load=1&is_android_pad_screen=0&host_abi=arm64-v8a&dragon_device_type=phone&rom_version=FRD-AL10+8.0.0.556%28C00%29&compliance_status=0";

/// 官方短剧分享信息路径（`m0.java:930-957`）。
///
/// 与书籍分享（`share_type=0`）共用同一个上游，只有 `share_type=7`（Video）
/// 和短剧专属的剧集上下文字段不同。官方的 `ShareRequest` 里
/// `share_type`、`album_id`、`current_chapter_id`、`first_chapter_id`、
/// `share_timestamp`、`entrance` 都在 query 上。
fn playlet_share<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let group_id = params.get_str("group_id");
        if group_id.is_empty() {
            // 官方在没有 groupId 时连接口都不打，直接弹「网络错误，请重试」
            // （m0.java:2115-2128）。
            return Err(ApiError::BadRequest("缺少group_id参数".to_string()));
        }

        let mut query = vec![
            ("tone_id".to_string(), "0".to_string()),
            ("share_type".to_string(), "7".to_string()),
            ("group_id".to_string(), group_id.clone()),
            ("only_share_status".to_string(), "false".to_string()),
            ("status".to_string(), "0".to_string()),
        ];
        // 短剧专属字段只有在调用方给了值时才带上：官方把这些放在
        // ShareRequest 里按 model 的实际取值序列化，未取到的字段不下发。
        for (key, value) in [
            ("album_id", params.get_str("album_id")),
            ("current_chapter_id", params.get_str("current_chapter_id")),
            ("first_chapter_id", params.get_str("first_chapter_id")),
            ("share_timestamp", params.get_str("share_timestamp")),
            ("entrance", params.get_str("entrance")),
            ("video_type", params.get_str("video_type")),
        ] {
            if !value.is_empty() {
                query.push((key.to_string(), value));
            }
        }
        query.extend(share_info_device_params());

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVEL.to_string(),
                path: SHARE_INFO_PATH.to_string(),
                params: query,
                headers: dragon_read_headers(),
                ..Default::default()
            })
            .await
    })
}

/// 复制链接的短链兜底（`LinkShareItem.java:86-104` -> `GET /reading/user/share/short_url/`）。
fn share_short_url<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let target = params.get_str("target");
        if target.is_empty() {
            return Err(ApiError::BadRequest("缺少target参数".to_string()));
        }
        let mut query = vec![("target".to_string(), target.clone())];
        query.extend(share_info_device_params());

        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVEL.to_string(),
                path: SHARE_SHORT_URL_PATH.to_string(),
                params: query,
                headers: dragon_read_headers(),
                ..Default::default()
            })
            .await
    })
}

/// 分享信息/短链两处共用的设备参数，取自官方分享请求的固定 query 集合
/// （`m0.java:973-1016` 的 device 部分，与书籍分享同一套）。
fn share_info_device_params() -> Vec<(String, String)> {
    vec![
        ("ac".to_string(), "wifi".to_string()),
        ("channel".to_string(), "xiaomi_1967_64".to_string()),
        ("aid".to_string(), "1967".to_string()),
        ("app_name".to_string(), "novelapp".to_string()),
        ("version_code".to_string(), "65132".to_string()),
        ("version_name".to_string(), "6.5.1.32".to_string()),
        ("device_platform".to_string(), "android".to_string()),
        ("os".to_string(), "android".to_string()),
        ("ssmix".to_string(), "a".to_string()),
        ("device_type".to_string(), "FRD-AL10".to_string()),
        ("device_brand".to_string(), "honor".to_string()),
        ("language".to_string(), "zh".to_string()),
        ("os_api".to_string(), "28".to_string()),
        ("os_version".to_string(), "9".to_string()),
        ("manifest_version_code".to_string(), "65132".to_string()),
        ("resolution".to_string(), "1080*1920".to_string()),
        ("dpi".to_string(), "480".to_string()),
        ("update_version_code".to_string(), "65132".to_string()),
        ("pv_player".to_string(), "65132".to_string()),
        ("need_personal_recommend".to_string(), "1".to_string()),
        ("player_so_load".to_string(), "1".to_string()),
        ("is_android_pad_screen".to_string(), "0".to_string()),
        ("host_abi".to_string(), "arm64-v8a".to_string()),
        ("dragon_device_type".to_string(), "phone".to_string()),
        ("compliance_status".to_string(), "0".to_string()),
    ]
}

/// 分享信息与短链的路径常量（相对 host）。
const SHARE_INFO_PATH: &str = "/reading/user/share/info/v";
const SHARE_SHORT_URL_PATH: &str = "/reading/user/share/short_url/";

async fn raw_share_json(ctx: &Ctx, raw_url: String) -> ApiResult<Value> {
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            raw_url: Some(raw_url),
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await
}

fn book_share<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        if book_id.is_empty() {
            return Err(ApiError::BadRequest("缺少book_id参数".to_string()));
        }
        let mode = default_val(&params.get_str("mode"), "both");

        let share_url = format!(
            "{HOST_FQNOVEL}{BOOK_SHARE_INFO_PATH}{}{BOOK_SHARE_INFO_URL_SUFFIX}",
            go_query_escape(&book_id)
        );
        let excerpt_url = format!(
            "{HOST_FQNOVEL}{BOOK_SHARE_EXCERPT_PATH}{}{BOOK_SHARE_EXCERPT_URL_SUFFIX}",
            go_query_escape(&book_id)
        );

        match mode.as_str() {
            "share" | "both" => raw_share_json(ctx, share_url).await,
            "excerpt" => raw_share_json(ctx, excerpt_url).await,
            _ => Ok(json!({
                "excerpts": Value::Null,
                "share_info": Value::Null,
            })),
        }
    })
}

// -------------------------------------------------------------------------
// books_batch / chapter_infos（批量只读，独立维护新增）
//
// 协议事实来源：ui70/novel-core 提交 8828951 的静态审计（2026-12-24，
// 见 docs/UPSTREAM.md §3.3 登记）——官方 `bookapi/multi-detail/v`
// 按 100 本/片、`directory/all_infos/v` 按 50 章/片，DeviceSigned +
// reading724 参数袋 + Cronet 头 + cdid。本实现为独立重写，不抄上游
// 代码，且与上游有三处有意不同：
//   1. 总上限：books 最多 200 个 id、chapters 最多 100 个 id
//      （各最多 2 片，顺序请求不并行放大）；上游无总上限。
//   2. 硬编码 `klink_egdi` 只加 books/batch：上游四处共用同一
//      长效标识值、全安装共享。chapters/infos 已实机 code=0
//      证明可省、继续省略；books/batch 三配方（见下）仍空响应
//      后，Maicy 于 2026-12-25 批准抄值，只加入 books/batch
//      请求（见 BOOKS_BATCH_KLINK_EGDI 来源注释），不接受
//      调用方传入。带 klink 的版本待实机复测，见 docs/API.md。
//   3. 参数白名单 + 本地校验（纯数字 id、去重保序、超限 400），
//      不透传调用方任意参数；部分片失败保留已成功片并显式标记
//      `partial`/`failed_slices`，不静默丢弃。
// 2026-12-24/25 Maicy 实机：chapters/infos code=0；books/batch
// 改单数 `book_id`+c 机+五固定参数、再对齐 params 构造三配方
// 后仍空响应，剩余 wire 差异只剩缺 klink，故按上述批准补齐；
// 三配方回退与 recipe 日志保留，见 books_batch_slice 注释。
// -------------------------------------------------------------------------

const BOOKS_BATCH_PATH: &str = "/reading/bookapi/multi-detail/v";
const CHAPTER_INFOS_PATH: &str = "/reading/bookapi/directory/all_infos/v";
/// 上游切片大小（审计事实）；总上限取 2 片，封顶单请求的上游调用数。
const BOOKS_BATCH_SLICE: usize = 100;
const BOOKS_BATCH_MAX: usize = 200;
const CHAPTER_INFOS_SLICE: usize = 50;
const CHAPTER_INFOS_MAX: usize = 100;

/// books/batch 专用 `klink_egdi` 值：抄自 ui70/novel-core 提交
/// `8828951` 的 `KLINK_EGDI` 常量（GPL-3.0），Maicy 于
/// 2026-12-25 批准抄值。这是本文件唯一抄入的上游字面值，
/// 只随 books/batch 上游请求发送；chapters/infos 已实机证明
/// 可省、不发送，调用方也不能传入或覆盖。
const BOOKS_BATCH_KLINK_EGDI: &str = "AALICSHyibT6nso6vVhSmUYe_M0JfTI3jPPJpWMYHGCMGTCBcTviDZNx";

/// 逗号分隔的数字 id 列表：去空白、去重保序、非空、单 id ≤19 位、
/// 总数（去重后）不超过 `max`。超限与格式错误一律本地 400，
/// 绝不把超界请求透传上游。
fn parse_batch_ids(raw: &str, param: &str, max: usize) -> ApiResult<Vec<String>> {
    let mut ids: Vec<String> = Vec::new();
    for part in raw.split(',') {
        let id = part.trim();
        if id.is_empty() {
            continue;
        }
        if id.len() > 19 || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ApiError::BadRequest(format!(
                "{param}参数必须是逗号分隔的数字id"
            )));
        }
        if !ids.iter().any(|seen| seen == id) {
            ids.push(id.to_string());
        }
    }
    if ids.is_empty() {
        return Err(ApiError::BadRequest(format!("缺少{param}参数")));
    }
    if ids.len() > max {
        return Err(ApiError::BadRequest(format!(
            "{param}参数最多{max}个id（去重后计）"
        )));
    }
    Ok(ids)
}

/// 可选的单个数字 id：空表示不下发，非空必须纯数字且 ≤19 位。
fn optional_numeric_id(raw: &str, param: &str) -> ApiResult<Option<String>> {
    let id = raw.trim();
    if id.is_empty() {
        return Ok(None);
    }
    if id.len() > 19 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ApiError::BadRequest(format!("{param}参数必须是数字id")));
    }
    Ok(Some(id.to_string()))
}

/// 一片的上游 URL：业务参数 + reading724 参数袋 + cdid 占位符。
///
/// 用 raw_url 手工拼而不是 Params 编码：`encode_query` 只还原
/// device_id/install_id/secret_key 三个占位符，`{cdid}` 会被百分号
/// 编码后无法被 `substitute_device` 替换（现行 related 同款问题，
/// 修复另行处理）；raw 模板里的字面占位符可正常替换。业务值均为
/// 已校验的数字 id 与逗号，参数袋为固定常量，逐值转义后拼接安全。
/// 现仅 chapters/infos 走此路径，有意不带 `klink_egdi`
/// （已实机 code=0 证明可省，见本节头注释）。
fn batch_read_url(path: &str, business: &[(&str, String)]) -> String {
    let mut pairs: Vec<(String, String)> = business
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    pairs.extend(crate::endpoints::base::reading724_params());
    pairs.push(("cdid".to_string(), "{cdid}".to_string()));
    let query = pairs
        .iter()
        .map(|(k, v)| {
            if v.starts_with('{') && v.ends_with('}') {
                format!("{k}={v}")
            } else {
                format!("{k}={}", go_query_escape(v).replace("%2C", ","))
            }
        })
        .collect::<Vec<_>>()
        .join("&");
    format!("{HOST_FQNOVELC}{path}?{query}")
}

async fn batch_read_slice(ctx: &Ctx, url: String) -> ApiResult<Value> {
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            raw_url: Some(url),
            headers: novel_detail_headers(),
            ..Default::default()
        })
        .await
}

/// 信封业务码：`code`/`Code` 双字段，缺失按 0（与 comments 的
/// 成功判定口径一致）。
fn envelope_code(v: &Value) -> i64 {
    match v.get("code").or_else(|| v.get("Code")) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        // 个别上游信封把业务码写成字符串；非零字符串不能误判成功。
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn envelope_message(v: &Value) -> String {
    for key in ["message", "Message", "msg"] {
        if let Some(m) = v.get(key).and_then(Value::as_str) {
            if !m.is_empty() {
                return m.to_string();
            }
        }
    }
    String::new()
}

/// 合并各片结果。单片原样透传信封（含非零业务码，客户端按既有
/// 约定看 body）；多片时合并成功片的 `data`（数组拼接、对象按
/// 键合并且先到先得），失败片（传输错误、非零业务码、或 data
/// 形状与首个成功片不一致/不可合并）记入 `failed_slices` 并置
/// `partial: true`，已成功片不丢弃。全部失败时：若有非零业务码
/// 信封，原样返回第一片的该信封；否则返回第一个传输/形状错误。
fn merge_batch_slices(slices: Vec<ApiResult<Value>>) -> ApiResult<Value> {
    if slices.len() == 1 {
        return slices.into_iter().next().expect("one slice");
    }
    let mut base: Option<Value> = None;
    let mut merged_array: Vec<Value> = Vec::new();
    let mut merged_object = serde_json::Map::new();
    let mut data_is_array: Option<bool> = None;
    let mut failed: Vec<Value> = Vec::new();
    let mut first_error_envelope: Option<Value> = None;
    let mut first_error: Option<ApiError> = None;

    for (index, slice) in slices.into_iter().enumerate() {
        let value = match slice {
            Ok(v) => v,
            Err(e) => {
                failed.push(json!({"slice": index, "error": e.message()}));
                if first_error.is_none() {
                    first_error = Some(e);
                }
                continue;
            }
        };
        let code = envelope_code(&value);
        if code != 0 {
            let message = envelope_message(&value);
            failed.push(json!({
                "slice": index,
                "code": code,
                "error": if message.is_empty() {
                    format!("upstream code {code}")
                } else {
                    message
                },
            }));
            if first_error_envelope.is_none() {
                first_error_envelope = Some(value);
            }
            continue;
        }
        let data = value.get("data").cloned().unwrap_or(Value::Null);
        let is_array = match &data {
            Value::Array(_) => true,
            Value::Object(_) => false,
            _ => {
                failed.push(json!({
                    "slice": index,
                    "error": "upstream data is neither array nor object",
                }));
                if first_error.is_none() {
                    first_error = Some(ApiError::Internal(
                        "batch read: upstream data is neither array nor object".to_string(),
                    ));
                }
                continue;
            }
        };
        match data_is_array {
            None => data_is_array = Some(is_array),
            Some(expected) if expected != is_array => {
                failed.push(json!({
                    "slice": index,
                    "error": "upstream data shape differs between slices",
                }));
                continue;
            }
            _ => {}
        }
        match data {
            Value::Array(items) => merged_array.extend(items),
            Value::Object(map) => {
                for (k, v) in map {
                    merged_object.entry(k).or_insert(v);
                }
            }
            _ => unreachable!("shape checked above"),
        }
        if base.is_none() {
            base = Some(value);
        }
    }

    let Some(mut base) = base else {
        if let Some(envelope) = first_error_envelope {
            return Ok(envelope);
        }
        return Err(first_error
            .unwrap_or_else(|| ApiError::Internal("batch read: no slice succeeded".to_string())));
    };
    let merged = if data_is_array == Some(true) {
        Value::Array(merged_array)
    } else {
        Value::Object(merged_object)
    };
    if let Some(root) = base.as_object_mut() {
        root.insert("data".to_string(), merged);
        if !failed.is_empty() {
            root.insert("partial".to_string(), Value::Bool(true));
            root.insert("failed_slices".to_string(), Value::Array(failed));
        }
    }
    Ok(base)
}

// books/batch 一片的候选配方（有界顺序回退，最多 3 种）。
//
// 2026-12-25 Maicy 复测：raw_url 手工拼（业务参数在前、逗号字面）
// + c 机仍上游空响应，而同形状的 chapters/infos code=0。逐字段
// 对照 ui70/novel-core `8828951` 后剩余 wire 差异只有三项：
// query 顺序（上游 encode_query 字典序）、逗号 `%2C`（上游编码、
// 我们字面）、缺硬编码 `klink_egdi`。前两项已由 params 构造
// 对齐，三配方复测仍空响应后 Maicy 于 2026-12-25 批准抄
// klink 值（来源见 BOOKS_BATCH_KLINK_EGDI），三配方现均携带。
// 配方 1 与上游构造逐项对齐（params 路径、排序、`%2C`、c 机、
// klink）；配方 2/3 换 b/a 机判别 host 因素。仅空响应/解析
// 失败时才回退，间隔 1 秒，日志标明哪种配方成功。
/// Stored-cookie headers for books/batch: the cookie arrives only via
/// the internal param dispatch fills from the server shell (caller
/// query values are stripped there). Absent cookie keeps the anonymous
/// recipe; a present one is shape-checked locally (bounded length,
/// printable ASCII, session field) before it can reach the
/// account-bound upstream, and its value never enters logs.
fn books_batch_headers(params: &Params) -> ApiResult<(Vec<(String, String)>, bool)> {
    let cookie = params.get_str(INTERNAL_COOKIE_KEY);
    let cookie = cookie.trim();
    let mut headers = novel_detail_headers();
    if cookie.is_empty() {
        return Ok((headers, false));
    }
    let has_session = cookie.split(';').any(|part| {
        part.trim().split_once('=').is_some_and(|(k, v)| {
            matches!(k, "sessionid" | "sessionid_ss" | "sid_tt") && !v.is_empty()
        })
    });
    if cookie.len() > 12 * 1024
        || !cookie.bytes().all(|b| (0x20..=0x7e).contains(&b))
        || !has_session
    {
        return Err(ApiError::BadRequest(
            "登录 Cookie 格式无效：请重新在管理页网页登录或粘贴 Cookie".to_string(),
        ));
    }
    headers.push(("Cookie".to_string(), cookie.to_string()));
    Ok((headers, true))
}

async fn books_batch_slice(
    ctx: &Ctx,
    chunk: &[String],
    headers: &[(String, String)],
    cookie_present: bool,
) -> ApiResult<Value> {
    let cookie_state = if cookie_present { "present" } else { "absent" };
    let business: Vec<(String, String)> = vec![
        ("book_id".to_string(), chunk.join(",")),
        ("book_type".to_string(), "0".to_string()),
        ("use_shelf_book_type".to_string(), "0".to_string()),
        ("from".to_string(), "2".to_string()),
        ("get_related_audio_infos".to_string(), "1".to_string()),
        ("need_special_url".to_string(), "false".to_string()),
        ("klink_egdi".to_string(), BOOKS_BATCH_KLINK_EGDI.to_string()),
    ];
    let mut params = crate::endpoints::base::reading724_params();
    params.extend(business.iter().cloned());
    params.push(("cdid".to_string(), "{cdid}".to_string()));

    let recipes: [(&str, UpstreamRequestSpec); 3] = [
        (
            "params-c",
            UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVELC.to_string(),
                path: BOOKS_BATCH_PATH.to_string(),
                params: params.clone(),
                headers: headers.to_vec(),
                no_retry: true,
                ..Default::default()
            },
        ),
        (
            "params-b",
            UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVEL.to_string(),
                path: BOOKS_BATCH_PATH.to_string(),
                params: params.clone(),
                headers: headers.to_vec(),
                no_retry: true,
                ..Default::default()
            },
        ),
        (
            "params-a",
            UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVELA.to_string(),
                path: BOOKS_BATCH_PATH.to_string(),
                params,
                headers: headers.to_vec(),
                no_retry: true,
                ..Default::default()
            },
        ),
    ];

    let mut last_err: Option<ApiError> = None;
    for (index, (name, spec)) in recipes.into_iter().enumerate() {
        if index > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        match Upstream::new(ctx.up.clone()).json(&spec).await {
            Ok(value) => {
                log::info!(
                    "books_batch recipe={name} cookie={cookie_state} result=ok code={}",
                    envelope_code(&value)
                );
                return Ok(value);
            }
            Err(e) => {
                let message = e.message();
                let empty = message.contains("parse upstream json")
                    || message.contains("EOF while parsing");
                log::warn!(
                    "books_batch recipe={name} cookie={cookie_state} result=failed empty_response={empty} error={message}"
                );
                last_err = Some(e);
                if !empty {
                    break;
                }
            }
        }
    }
    Err(last_err.expect("at least one recipe attempted"))
}

fn books_batch<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let ids = parse_batch_ids(&params.get_str("ids"), "ids", BOOKS_BATCH_MAX)?;
        let (headers, cookie_present) = books_batch_headers(params)?;
        log::info!(
            "books_batch cookie={} ids={}",
            if cookie_present { "present" } else { "absent" },
            ids.len()
        );
        let mut slices = Vec::new();
        // 顺序请求：总上限已封顶 2 片，不并行放大上游压力。
        for chunk in ids.chunks(BOOKS_BATCH_SLICE) {
            slices.push(books_batch_slice(ctx, chunk, &headers, cookie_present).await);
        }
        merge_batch_slices(slices)
    })
}

fn chapter_infos<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let ids = parse_batch_ids(&params.get_str("item_ids"), "item_ids", CHAPTER_INFOS_MAX)?;
        let book_id = optional_numeric_id(&params.get_str("book_id"), "book_id")?;
        let mut slices = Vec::new();
        for chunk in ids.chunks(CHAPTER_INFOS_SLICE) {
            let mut business = vec![("item_ids", chunk.join(","))];
            if let Some(book_id) = &book_id {
                business.push(("book_id", book_id.clone()));
            }
            let url = batch_read_url(CHAPTER_INFOS_PATH, &business);
            slices.push(batch_read_slice(ctx, url).await);
        }
        merge_batch_slices(slices)
    })
}

pub fn register(s: &mut Server) {
    s.add_route("book_detail_legacy", book_detail_legacy);
    s.add_route("book", book);
    s.add_route("directory", directory);
    s.add_route("novel_detail", novel_detail);
    s.add_route("related", related);
    s.add_route("forum_id", forum_id);
    s.add_route("item_info", item_info);
    s.add_route("book_share", book_share);
    s.add_route("playlet_share", playlet_share);
    s.add_route("share_short_url", share_short_url);
    s.add_route("books_batch", books_batch);
    s.add_route("chapter_infos", chapter_infos);
}

#[cfg(test)]
mod batch_read_tests {
    use super::*;

    #[test]
    fn parse_batch_ids_trims_dedupes_and_keeps_order() {
        let ids = parse_batch_ids(" 222 , 111 ,222,", "ids", 200).unwrap();
        assert_eq!(ids, vec!["222", "111"]);
    }

    #[test]
    fn parse_batch_ids_rejects_empty_non_numeric_and_over_limit() {
        assert!(parse_batch_ids("", "ids", 200).is_err());
        assert!(parse_batch_ids(" , ", "ids", 200).is_err());
        assert!(parse_batch_ids("111,abc", "ids", 200).is_err());
        assert!(parse_batch_ids("111,-1", "ids", 200).is_err());
        assert!(parse_batch_ids(&"1".repeat(20), "ids", 200).is_err());
        let at_max: Vec<String> = (1..=200).map(|i| i.to_string()).collect();
        assert!(parse_batch_ids(&at_max.join(","), "ids", 200).is_ok());
        let over: Vec<String> = (1..=201).map(|i| i.to_string()).collect();
        assert!(parse_batch_ids(&over.join(","), "ids", 200).is_err());
        // 重复 id 去重后计数：201 个相同 id 只算 1 个。
        assert!(parse_batch_ids(&vec!["7"; 201].join(","), "ids", 200).is_ok());
    }

    #[test]
    fn optional_numeric_id_validates_when_present() {
        assert_eq!(optional_numeric_id("", "book_id").unwrap(), None);
        assert_eq!(
            optional_numeric_id(" 123 ", "book_id").unwrap(),
            Some("123".to_string())
        );
        assert!(optional_numeric_id("12a", "book_id").is_err());
    }

    #[test]
    fn batch_read_url_carries_bag_and_cdid_without_klink() {
        // batch_read_url 现仅供 chapters/infos：不带 klink。
        let url = batch_read_url(CHAPTER_INFOS_PATH, &[("item_ids", "111,222".to_string())]);
        assert!(url.starts_with(&format!("{HOST_FQNOVELC}{CHAPTER_INFOS_PATH}?")));
        assert!(url.contains("item_ids=111,222"));
        assert!(url.contains("cdid={cdid}"));
        assert!(url.contains("device_id={device_id}"));
        assert!(url.contains("iid={install_id}"));
        assert!(url.contains("aid=1967"));
        assert!(!url.contains("klink_egdi"));
        assert!(!url.contains("%7Bcdid%7D"));
    }

    #[test]
    fn merge_single_slice_passes_envelope_through() {
        let v = merge_batch_slices(vec![Ok(json!({"code": 101000, "data": null}))]).unwrap();
        assert_eq!(v["code"], json!(101000));
        assert!(merge_batch_slices(vec![Err(ApiError::Internal("boom".into()))]).is_err());
    }

    #[test]
    fn merge_array_and_object_data() {
        let v = merge_batch_slices(vec![
            Ok(json!({"code": 0, "data": [{"id": 1}]})),
            Ok(json!({"code": 0, "data": [{"id": 2}, {"id": 3}]})),
        ])
        .unwrap();
        assert_eq!(v["data"], json!([{"id": 1}, {"id": 2}, {"id": 3}]));
        assert!(v.get("partial").is_none());

        let v = merge_batch_slices(vec![
            Ok(json!({"code": 0, "data": {"111": {"t": "a"}}})),
            Ok(json!({"code": 0, "data": {"222": {"t": "b"}, "111": {"t": "dup"}}})),
        ])
        .unwrap();
        assert_eq!(v["data"]["111"]["t"], json!("a"));
        assert_eq!(v["data"]["222"]["t"], json!("b"));
    }

    #[test]
    fn merge_partial_failure_keeps_successful_slice() {
        let v = merge_batch_slices(vec![
            Ok(json!({"code": 0, "data": [{"id": 1}]})),
            Ok(json!({"code": 123, "message": "nope", "data": null})),
        ])
        .unwrap();
        assert_eq!(v["data"], json!([{"id": 1}]));
        assert_eq!(v["partial"], json!(true));
        assert_eq!(v["failed_slices"][0]["slice"], json!(1));
        assert_eq!(v["failed_slices"][0]["code"], json!(123));

        let v = merge_batch_slices(vec![
            Err(ApiError::Internal("transport".into())),
            Ok(json!({"code": 0, "data": []})),
        ])
        .unwrap();
        assert_eq!(v["partial"], json!(true));
        assert_eq!(v["failed_slices"][0]["slice"], json!(0));
    }

    #[test]
    fn merge_all_failed_surfaces_first_upstream_envelope() {
        // 字符串形态的非零业务码同样算失败片。
        let v = merge_batch_slices(vec![
            Ok(json!({"code": 0, "data": []})),
            Ok(json!({"code": "123", "data": null})),
        ])
        .unwrap();
        assert_eq!(v["partial"], json!(true));
        assert_eq!(v["failed_slices"][0]["code"], json!(123));

        let v = merge_batch_slices(vec![
            Ok(json!({"code": 55, "message": "first", "data": null})),
            Err(ApiError::Internal("transport".into())),
        ])
        .unwrap();
        assert_eq!(v["code"], json!(55));

        assert!(merge_batch_slices(vec![
            Err(ApiError::Internal("a".into())),
            Err(ApiError::Internal("b".into())),
        ])
        .is_err());
    }

    #[test]
    fn merge_unmergeable_data_is_explicit_not_silent() {
        // data 非数组/对象：该片记为失败，成功片保留。
        let v = merge_batch_slices(vec![
            Ok(json!({"code": 0, "data": [{"id": 1}]})),
            Ok(json!({"code": 0, "data": "weird"})),
        ])
        .unwrap();
        assert_eq!(v["partial"], json!(true));
        assert_eq!(v["data"], json!([{"id": 1}]));

        // 两片形状不一致：后到片记失败，不强行合并。
        let v = merge_batch_slices(vec![
            Ok(json!({"code": 0, "data": []})),
            Ok(json!({"code": 0, "data": {}})),
        ])
        .unwrap();
        assert_eq!(v["partial"], json!(true));
    }
}
