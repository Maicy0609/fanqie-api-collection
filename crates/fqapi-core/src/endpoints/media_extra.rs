//! 漫画增强 + 听书/TTS 增强（P2 #16/#17，独立维护新增，local_only）。
//!
//! 上游路径事实来源：Maicy 本机 fanqie.apk（7.4.7.32）静态逆向对照报告
//! （2026-12-26，只抽 dex 字符串路径、未运行、未抄代码）——
//! `comic_tab/comic_detail/`、`reader/comic/conf/`、
//! `reader/multi_full_image/`、`reader/book/recommend_comic/`、
//! `bookapi/audio/batch_play|playurl/`、`reader/ttsinfo/`、
//! `media/streamtts/item|template/`、`reader/font/get|get_font_types/`，
//! 均在 `reading/` 前缀下。
//!
//! **未真实探测验证**：报告只有路径事实，没有参数配方。业务参数名按既有
//! 漫画/听书面的同名约定推断（`book_id` / `item_id(s)` / `tone_id`），
//! 请求袋复用 reading724 + DeviceSigned + fqnovel b 域（与
//! `audio_book_detail` 同款）。参数是否被上游读取、响应形状如何，须真实
//! 探测后才能确认；在此之前响应原样透传上游信封，客户端看 body 的
//! `code`。本地只做有界校验：id 纯数字 ≤19 位、批量 id 去重保序且
//! ≤20 个、分页参数有界，超界本地 400、绝不透传。调用方任意参数不
//! 转发（白名单），也不注入 Cookie。

use futures::future::BoxFuture;
use serde_json::Value;

use crate::endpoints::audio::{patch_encrypted_audio_keys, patch_playinfo_keys, set_param};
use crate::endpoints::base::{
    dragon_read_headers, reading724_params, Upstream, UpstreamMode, UpstreamRequestSpec,
    HOST_FQNOVEL,
};
use crate::endpoints::{Ctx, Params, Server};
use crate::error::{ApiError, ApiResult};

/// 批量 id 上限（本地封顶，防单请求放大上游负载；上游上限未知）。
const MAX_BATCH_IDS: usize = 20;

fn is_numeric_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 19 && id.bytes().all(|b| b.is_ascii_digit())
}

/// 必填单个数字 id。
fn required_id(raw: &str, param: &str) -> ApiResult<String> {
    let id = raw.trim();
    if id.is_empty() {
        return Err(ApiError::BadRequest(format!("缺少{param}参数")));
    }
    if !is_numeric_id(id) {
        return Err(ApiError::BadRequest(format!("{param}参数必须是数字id")));
    }
    Ok(id.to_string())
}

/// 可选单个数字 id：空表示不下发。
fn optional_id(raw: &str, param: &str) -> ApiResult<Option<String>> {
    let id = raw.trim();
    if id.is_empty() {
        return Ok(None);
    }
    if !is_numeric_id(id) {
        return Err(ApiError::BadRequest(format!("{param}参数必须是数字id")));
    }
    Ok(Some(id.to_string()))
}

/// 逗号分隔的数字 id 列表：去空白、去重保序、非空、总数 ≤ `max`。
fn id_list(raw: &str, param: &str, max: usize) -> ApiResult<Vec<String>> {
    let mut ids: Vec<String> = Vec::new();
    for part in raw.split(',') {
        let id = part.trim();
        if id.is_empty() {
            continue;
        }
        if !is_numeric_id(id) {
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

/// 有界整数：空取默认，非整数或超界本地 400。
fn bounded_int(raw: &str, param: &str, default: i64, min: i64, max: i64) -> ApiResult<String> {
    let value = raw.trim();
    if value.is_empty() {
        return Ok(default.to_string());
    }
    let parsed: i64 = value
        .parse()
        .map_err(|_| ApiError::BadRequest(format!("{param}参数必须是{min}..={max}的整数")))?;
    if !(min..=max).contains(&parsed) {
        return Err(ApiError::BadRequest(format!(
            "{param}参数必须是{min}..={max}的整数"
        )));
    }
    Ok(parsed.to_string())
}

/// tone_id：数字 id 形状（含 0=默认音色），空取 `default`（`None` 表示
/// 不下发）。与既有听书面一致，真实音色 id 取 `/books/{book_id}/tones`。
fn tone_id(raw: &str, default: Option<&str>) -> ApiResult<Option<String>> {
    match optional_id(raw, "tone_id")? {
        Some(id) => Ok(Some(id)),
        None => Ok(default.map(str::to_string)),
    }
}

/// 统一上游 GET：reading724 参数袋 + 白名单业务参数，DeviceSigned。
/// `patch_keys` 时对两种已知 video_model 嵌套形状补 `key_hex`
/// （形状不符即 no-op，见 audio.rs 同款处理）。
async fn upstream_get(
    ctx: &Ctx,
    path: &str,
    business: Vec<(&str, String)>,
    patch_keys: bool,
) -> ApiResult<Value> {
    let mut p = reading724_params();
    for (key, value) in business {
        set_param(&mut p, key, value);
    }
    let mut payload = Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: HOST_FQNOVEL.to_string(),
            path: path.to_string(),
            params: p,
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await?;
    if patch_keys {
        patch_encrypted_audio_keys(&mut payload);
        patch_playinfo_keys(&mut payload);
    }
    Ok(payload)
}

fn push_optional(
    business: &mut Vec<(&'static str, String)>,
    key: &'static str,
    value: Option<String>,
) {
    if let Some(value) = value {
        business.push((key, value));
    }
}

// ---------------------------------------------------------------------
// #16 漫画增强
// ---------------------------------------------------------------------

/// 漫画详情：GET /api/v1/manga/books/{book_id}/detail
/// → 上游 `reading/comic_tab/comic_detail/`。
fn handle_comic_detail<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        upstream_get(
            ctx,
            "/reading/comic_tab/comic_detail/",
            vec![("book_id", book_id)],
            false,
        )
        .await
    })
}

/// 漫画阅读配置：GET /api/v1/manga/conf?book_id=
/// → 上游 `reading/reader/comic/conf/`。book_id 可选（全局配置可能不带）。
fn handle_comic_conf<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let mut business = Vec::new();
        push_optional(
            &mut business,
            "book_id",
            optional_id(&params.get_str("book_id"), "book_id")?,
        );
        upstream_get(ctx, "/reading/reader/comic/conf/", business, false).await
    })
}

/// 漫画多图正文：GET /api/v1/manga/multi-full-image?item_ids=&book_id=
/// → 上游 `reading/reader/multi_full_image/`。响应原样透传（不做图片
/// 解密落地，那是 `/manga/{item_ids}` 的职责）。
fn handle_comic_multi_full_image<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let item_ids = id_list(&params.get_str("item_ids"), "item_ids", MAX_BATCH_IDS)?;
        let mut business = vec![("item_ids", item_ids.join(","))];
        push_optional(
            &mut business,
            "book_id",
            optional_id(&params.get_str("book_id"), "book_id")?,
        );
        upstream_get(ctx, "/reading/reader/multi_full_image/", business, false).await
    })
}

/// 相关漫画推荐：GET /api/v1/manga/recommend?book_id=&offset=&count=
/// → 上游 `reading/reader/book/recommend_comic/`。
fn handle_comic_recommend<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        let offset = bounded_int(&params.get_str("offset"), "offset", 0, 0, 10_000)?;
        let count = bounded_int(&params.get_str("count"), "count", 20, 1, 50)?;
        upstream_get(
            ctx,
            "/reading/reader/book/recommend_comic/",
            vec![("book_id", book_id), ("offset", offset), ("count", count)],
            false,
        )
        .await
    })
}

// ---------------------------------------------------------------------
// #17 听书 / TTS
// ---------------------------------------------------------------------

/// 批量听书播放：GET /api/v1/audio/batch-play?book_id=&item_ids=&tone_id=
/// → 上游 `reading/bookapi/audio/batch_play/`。
fn handle_audio_batch_play<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        let item_ids = id_list(&params.get_str("item_ids"), "item_ids", MAX_BATCH_IDS)?;
        let mut business = vec![("book_id", book_id), ("item_ids", item_ids.join(","))];
        push_optional(
            &mut business,
            "tone_id",
            tone_id(&params.get_str("tone_id"), Some("0"))?,
        );
        upstream_get(ctx, "/reading/bookapi/audio/batch_play/", business, true).await
    })
}

/// 听书播放地址：GET /api/v1/audio/playurl?book_id=&item_id=&tone_id=
/// → 上游 `reading/bookapi/audio/playurl/`。
fn handle_audio_playurl<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        let item_id = required_id(&params.get_str("item_id"), "item_id")?;
        let mut business = vec![("book_id", book_id), ("item_id", item_id)];
        push_optional(
            &mut business,
            "tone_id",
            tone_id(&params.get_str("tone_id"), Some("0"))?,
        );
        upstream_get(ctx, "/reading/bookapi/audio/playurl/", business, true).await
    })
}

/// TTS 信息：GET /api/v1/audio/ttsinfo?book_id=&item_id=&tone_id=
/// → 上游 `reading/reader/ttsinfo/`。
fn handle_audio_ttsinfo<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        let mut business = vec![("book_id", book_id)];
        push_optional(
            &mut business,
            "item_id",
            optional_id(&params.get_str("item_id"), "item_id")?,
        );
        push_optional(
            &mut business,
            "tone_id",
            tone_id(&params.get_str("tone_id"), None)?,
        );
        upstream_get(ctx, "/reading/reader/ttsinfo/", business, false).await
    })
}

/// 流式 TTS 单条：GET /api/v1/audio/streamtts/item?item_id=&book_id=&tone_id=
/// → 上游 `reading/media/streamtts/item/`。
fn handle_streamtts_item<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let item_id = required_id(&params.get_str("item_id"), "item_id")?;
        let mut business = vec![("item_id", item_id)];
        push_optional(
            &mut business,
            "book_id",
            optional_id(&params.get_str("book_id"), "book_id")?,
        );
        push_optional(
            &mut business,
            "tone_id",
            tone_id(&params.get_str("tone_id"), Some("0"))?,
        );
        upstream_get(ctx, "/reading/media/streamtts/item/", business, true).await
    })
}

/// 流式 TTS 模板：GET /api/v1/audio/streamtts/template?tone_id=
/// → 上游 `reading/media/streamtts/template/`。
fn handle_streamtts_template<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let mut business = Vec::new();
        push_optional(
            &mut business,
            "tone_id",
            tone_id(&params.get_str("tone_id"), None)?,
        );
        upstream_get(ctx, "/reading/media/streamtts/template/", business, false).await
    })
}

/// 阅读器字体：GET /api/v1/reader/font?font_id=
/// → 上游 `reading/reader/font/get/`。font_id 可选（不带取默认/列表，
/// 上游语义未验证）。
fn handle_reader_font<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let mut business = Vec::new();
        push_optional(
            &mut business,
            "font_id",
            optional_id(&params.get_str("font_id"), "font_id")?,
        );
        upstream_get(ctx, "/reading/reader/font/get/", business, false).await
    })
}

/// 阅读器字体类型：GET /api/v1/reader/font/types
/// → 上游 `reading/reader/font/get_font_types/`。
fn handle_reader_font_types<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let _ = params;
        upstream_get(
            ctx,
            "/reading/reader/font/get_font_types/",
            Vec::new(),
            false,
        )
        .await
    })
}

pub fn register(s: &mut Server) {
    s.add_route("comic_detail", handle_comic_detail);
    s.add_route("comic_conf", handle_comic_conf);
    s.add_route("comic_multi_full_image", handle_comic_multi_full_image);
    s.add_route("comic_recommend", handle_comic_recommend);
    s.add_route("audio_batch_play", handle_audio_batch_play);
    s.add_route("audio_playurl", handle_audio_playurl);
    s.add_route("audio_ttsinfo", handle_audio_ttsinfo);
    s.add_route("audio_streamtts_item", handle_streamtts_item);
    s.add_route("audio_streamtts_template", handle_streamtts_template);
    s.add_route("reader_font", handle_reader_font);
    s.add_route("reader_font_types", handle_reader_font_types);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_must_be_numeric_and_bounded() {
        assert_eq!(required_id(" 123 ", "book_id").unwrap(), "123");
        assert!(required_id("", "book_id").is_err());
        assert!(required_id("12a", "book_id").is_err());
        assert!(required_id(&"1".repeat(20), "book_id").is_err());
        assert_eq!(optional_id("", "book_id").unwrap(), None);
        assert!(optional_id("-1", "book_id").is_err());
    }

    #[test]
    fn id_list_dedupes_keeps_order_and_caps() {
        assert_eq!(
            id_list("3, 1,3,,2", "item_ids", 20).unwrap(),
            vec!["3", "1", "2"]
        );
        assert!(id_list("", "item_ids", 20).is_err());
        assert!(id_list("1,x", "item_ids", 20).is_err());
        let over: Vec<String> = (1..=21).map(|i| i.to_string()).collect();
        assert!(id_list(&over.join(","), "item_ids", 20).is_err());
    }

    #[test]
    fn bounded_int_defaults_and_rejects_out_of_range() {
        assert_eq!(bounded_int("", "count", 20, 1, 50).unwrap(), "20");
        assert_eq!(bounded_int("50", "count", 20, 1, 50).unwrap(), "50");
        assert!(bounded_int("0", "count", 20, 1, 50).is_err());
        assert!(bounded_int("51", "count", 20, 1, 50).is_err());
        assert!(bounded_int("1.5", "count", 20, 1, 50).is_err());
    }

    #[test]
    fn tone_id_allows_zero_and_optional_absence() {
        assert_eq!(tone_id("", Some("0")).unwrap(), Some("0".to_string()));
        assert_eq!(tone_id("", None).unwrap(), None);
        assert_eq!(tone_id("99", None).unwrap(), Some("99".to_string()));
        assert!(tone_id("abc", None).is_err());
    }
}
