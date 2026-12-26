//! 漫画增强 + 听书/TTS 增强（P2 #16/#17，独立维护新增，local_only）。
//!
//! 上游配方事实来源：Maicy 本机 fanqie.apk（7.4.7.32）dex 注解与
//! Request 模型静态抽取（2026-12-26，只抽注解/字段名、未运行、未抄
//! 代码）：`RpcOperation` 给出方法+路径（如
//! `$GET /reading/bookapi/comic_tab/comic_detail/v:version/`、
//! `$POST /reading/bookapi/audio/batch_play/`），模型
//! `SerializedName` 给出参数名与类型（id 为 int64、
//! `item_id_list` 为逗号串、`book_play_requests` 为嵌套列表）。
//! 首版按路径字符串猜配方整组上游 404（漏 `/v` 段、POST 面误用
//! GET、comic_detail 漏 `bookapi` 段），2026-12-26 真实账号实测
//! 证伪后按注解重写；复测结论见 docs/API.md 本组说明。
//! 请求袋复用 reading724 + DeviceSigned + fqnovel b 域。本地只做
//! 有界校验：id 纯数字 ≤19 位、批量 id 去重保序且 ≤20 个，超界
//! 本地 400、绝不透传。调用方任意参数不转发（白名单），不注入
//! Cookie。本地路由保持 GET（读面），上游方法按注解。

use futures::future::BoxFuture;
use serde_json::{json, Value};

use crate::endpoints::audio::{patch_encrypted_audio_keys, patch_playinfo_keys, set_param};
use crate::endpoints::base::{
    dragon_read_headers, dragon_read_json_headers, reading724_params, Upstream, UpstreamMode,
    UpstreamRequestSpec, HOST_FQNOVEL,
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

/// tone_id：数字 id 形状（含 0=默认音色），空取 `default`（`None` 表示
/// 不下发）。与既有听书面一致，真实音色 id 取 `/books/{book_id}/tones`。
fn tone_id(raw: &str, default: Option<&str>) -> ApiResult<Option<String>> {
    match optional_id(raw, "tone_id")? {
        Some(id) => Ok(Some(id)),
        None => Ok(default.map(str::to_string)),
    }
}

/// 数字 id 转 JSON 数值（模型 int64；≤19 位但可能超 i64，超界本地
/// 400 而不是发一个上游必然 unmarshal 失败的包）。
fn id_number(id: &str, param: &str) -> ApiResult<Value> {
    id.parse::<i64>()
        .map(Value::from)
        .map_err(|_| ApiError::BadRequest(format!("{param}参数超出int64范围")))
}

/// 统一上游 GET：reading724 参数袋 + 白名单业务参数，DeviceSigned。
async fn upstream_get(ctx: &Ctx, path: &str, business: Vec<(&str, String)>) -> ApiResult<Value> {
    let mut p = reading724_params();
    for (key, value) in business {
        set_param(&mut p, key, value);
    }
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: HOST_FQNOVEL.to_string(),
            path: path.to_string(),
            params: p,
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await
}

/// 统一上游 POST（JSON body 按 Request 模型字段、数值 id）：
/// reading724 参数袋走 query。`patch_keys` 时对两种已知
/// video_model 嵌套形状补 `key_hex`（形状不符即 no-op）。
async fn upstream_post(
    ctx: &Ctx,
    path: &str,
    payload: Value,
    patch_keys: bool,
) -> ApiResult<Value> {
    let body =
        serde_json::to_vec(&payload).map_err(|e| ApiError::Internal(format!("media body: {e}")))?;
    let mut payload = Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            method: Some("POST".to_string()),
            host: HOST_FQNOVEL.to_string(),
            path: path.to_string(),
            params: reading724_params(),
            body: Some(body),
            headers: dragon_read_json_headers(),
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
/// → 上游 `GET reading/bookapi/comic_tab/comic_detail/v`
/// （ComicDetailRequest: book_id int64, lite bool）。
fn handle_comic_detail<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        let mut business = vec![("book_id", book_id)];
        let lite = params.get_str("lite");
        if !lite.trim().is_empty() {
            let lite = match lite.trim() {
                "0" | "false" => "false",
                "1" | "true" => "true",
                _ => return Err(ApiError::BadRequest("lite参数必须是0/1".to_string())),
            };
            business.push(("lite", lite.to_string()));
        }
        upstream_get(ctx, "/reading/bookapi/comic_tab/comic_detail/v", business).await
    })
}

/// 漫画阅读配置：GET /api/v1/manga/conf?book_id=
/// → 上游 `GET reading/reader/comic/conf/v`（GetComicConfRequest
/// 只有 book_id，必填）。
fn handle_comic_conf<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        upstream_get(
            ctx,
            "/reading/reader/comic/conf/v",
            vec![("book_id", book_id)],
        )
        .await
    })
}

/// 漫画多图正文：GET /api/v1/manga/multi-full-image?item_ids=&book_id=
/// → 上游 `GET reading/reader/multi_full_image/v`
/// （MultiFullImageRequest: book_id/item_id_list 均为字符串）。
/// 响应原样透传（不做图片解密落地，那是 `/manga/{item_ids}` 的职责）。
fn handle_comic_multi_full_image<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let item_ids = id_list(&params.get_str("item_ids"), "item_ids", MAX_BATCH_IDS)?;
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        upstream_get(
            ctx,
            "/reading/reader/multi_full_image/v",
            vec![("item_id_list", item_ids.join(",")), ("book_id", book_id)],
        )
        .await
    })
}

/// 相关漫画推荐：GET /api/v1/manga/recommend?book_id=
/// → 上游 `GET reading/reader/book/recommend_comic/v`
/// （GetBookRecommendComicRequest: book_id/novel_book_id/
/// audio_book_id/source；source 枚举值未抽到，不下发）。
fn handle_comic_recommend<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        // BookRecommendComicSource: last_page=0/quit_retain=1/
        // directory=2/audio_detail=3/audio_player=4.
        let source = match params.get_str("source").trim() {
            "" => "0",
            "0" | "1" | "2" | "3" | "4" => {
                params.get_str("source").trim().to_string().leak() as &str
            }
            _ => return Err(ApiError::BadRequest("source参数必须是0-4".to_string())),
        };
        let mut business = vec![("book_id", book_id), ("source", source.to_string())];
        push_optional(
            &mut business,
            "novel_book_id",
            optional_id(&params.get_str("novel_book_id"), "novel_book_id")?,
        );
        push_optional(
            &mut business,
            "audio_book_id",
            optional_id(&params.get_str("audio_book_id"), "audio_book_id")?,
        );
        upstream_get(ctx, "/reading/reader/book/recommend_comic/v", business).await
    })
}

// ---------------------------------------------------------------------
// #17 听书 / TTS
// ---------------------------------------------------------------------

/// 单条听书请求体（AudioPlayURLRequest 的本地子集：req_type
/// PLAY=0；tone_quality/is_local_book 等不下发走上游默认）。
fn audio_play_entry(book_id: &str, item_id: &str, tone: &str) -> ApiResult<Value> {
    Ok(json!({
        "book_id": id_number(book_id, "book_id")?,
        "item_id": id_number(item_id, "item_id")?,
        "tone_id": id_number(tone, "tone_id")?,
        "req_type": 0,
    }))
}

/// 批量听书播放：GET /api/v1/audio/batch-play?book_id=&item_ids=&tone_id=
/// → 上游 `POST reading/bookapi/audio/batch_play/`
/// （BatchAudioPlayURLRequest: book_play_requests[]）。
fn handle_audio_batch_play<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        let item_ids = id_list(&params.get_str("item_ids"), "item_ids", MAX_BATCH_IDS)?;
        let tone = tone_id(&params.get_str("tone_id"), Some("0"))?.expect("default tone");
        let mut entries = Vec::new();
        for item_id in &item_ids {
            entries.push(audio_play_entry(&book_id, item_id, &tone)?);
        }
        upstream_post(
            ctx,
            "/reading/bookapi/audio/batch_play/",
            json!({"book_play_requests": entries}),
            true,
        )
        .await
    })
}

/// 听书播放地址：GET /api/v1/audio/playurl?book_id=&item_id=&tone_id=
/// → 上游 `POST reading/bookapi/audio/playurl/`（AudioPlayURLRequest）。
/// 单条面不接受 tone_id=0 的默认音色语义（2026-12-26 实测恒
/// `101139 NO_THIS_TONE`，batch-play 同条目 tone_id=0 却 code=0 并
/// 回填真实 tone_id）；须传真实音色 id（取 `/books/{id}/tones` 的
/// tts_tones/audio_tones，或 batch-play 响应的 tone_id），缺失/为 0
/// 本地 400，不发注定失败的上游包。
fn handle_audio_playurl<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        let item_id = required_id(&params.get_str("item_id"), "item_id")?;
        let tone = match tone_id(&params.get_str("tone_id"), None)? {
            Some(id) if id != "0" => id,
            _ => {
                return Err(ApiError::BadRequest(
                    "tone_id参数必填且不能为0（单条playurl不接受默认音色，取/books/{book_id}/tones的真实音色id）"
                        .to_string(),
                ))
            }
        };
        upstream_post(
            ctx,
            "/reading/bookapi/audio/playurl/",
            audio_play_entry(&book_id, &item_id, &tone)?,
            true,
        )
        .await
    })
}

/// TTS 信息：GET /api/v1/audio/ttsinfo?item_id=&tone_id=
/// → 上游 `GET reading/reader/ttsinfo/v`
/// （TtsInfoRequest 只有 item_id/tone_id，无 book_id）。
fn handle_audio_ttsinfo<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let item_id = required_id(&params.get_str("item_id"), "item_id")?;
        let mut business = vec![("item_id", item_id)];
        push_optional(
            &mut business,
            "tone_id",
            tone_id(&params.get_str("tone_id"), None)?,
        );
        upstream_get(ctx, "/reading/reader/ttsinfo/v", business).await
    })
}

/// 流式 TTS 单条：GET /api/v1/audio/streamtts/item?item_id=&book_id=&tone_id=
/// → 上游 `POST reading/media/streamtts/item/`
/// （StreamTtsItemRequest: book_id/item_id/tone_id int64）。
fn handle_streamtts_item<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let item_id = required_id(&params.get_str("item_id"), "item_id")?;
        let book_id = required_id(&params.get_str("book_id"), "book_id")?;
        let tone = tone_id(&params.get_str("tone_id"), Some("0"))?.expect("default tone");
        upstream_post(
            ctx,
            "/reading/media/streamtts/item/",
            json!({
                "book_id": id_number(&book_id, "book_id")?,
                "item_id": id_number(&item_id, "item_id")?,
                "tone_id": id_number(&tone, "tone_id")?,
            }),
            true,
        )
        .await
    })
}

/// 流式 TTS 模板：GET /api/v1/audio/streamtts/template?tone_id=
/// → 上游 `POST reading/media/streamtts/template/`
/// （StreamTtsTemplateRequest: tone_id/sentence_template/params；
/// sentence_template 是枚举、值未抽全，本地只下发 tone_id，
/// 上游是否接受待复测，见 docs/API.md）。
fn handle_streamtts_template<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let tone = tone_id(&params.get_str("tone_id"), Some("0"))?.expect("default tone");
        // SentenceTemplate enum (GoldCoinPrompt=1, ...); without it
        // upstream answered 102000 PARAM_INVALID live.
        let template = match params.get_str("sentence_template").trim() {
            "" => 1i64,
            raw => raw
                .parse::<i64>()
                .ok()
                .filter(|v| (0..=1000).contains(v))
                .ok_or_else(|| {
                    ApiError::BadRequest("sentence_template参数必须是0-1000整数".to_string())
                })?,
        };
        upstream_post(
            ctx,
            "/reading/media/streamtts/template/",
            json!({"tone_id": id_number(&tone, "tone_id")?, "sentence_template": template}),
            false,
        )
        .await
    })
}

/// 阅读器字体：GET /api/v1/reader/font?font_id=
/// → 上游 `reading/reader/font/get/`。font_id 可选（不带取默认/列表，
/// 2026-12-26 实测不带 code=0 回 font_size）。
fn handle_reader_font<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let mut business = Vec::new();
        push_optional(
            &mut business,
            "font_id",
            optional_id(&params.get_str("font_id"), "font_id")?,
        );
        upstream_get(ctx, "/reading/reader/font/get/", business).await
    })
}

/// 阅读器字体类型：GET /api/v1/reader/font/types
/// → 上游 `GET reading/reader/font/get_font_types/v`
/// （GetReaderFontTypesRequest: font_order_key/
/// require_variable_fonts，均可选不下发）。
fn handle_reader_font_types<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let _ = params;
        upstream_get(ctx, "/reading/reader/font/get_font_types/v", Vec::new()).await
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
    fn tone_id_allows_zero_and_optional_absence() {
        assert_eq!(tone_id("", Some("0")).unwrap(), Some("0".to_string()));
        assert_eq!(tone_id("", None).unwrap(), None);
        assert_eq!(tone_id("99", None).unwrap(), Some("99".to_string()));
        assert!(tone_id("abc", None).is_err());
    }

    #[test]
    fn id_number_rejects_beyond_i64() {
        assert_eq!(
            id_number("7432893789598911512", "book_id").unwrap(),
            json!(7432893789598911512i64)
        );
        assert!(id_number("9999999999999999999", "book_id").is_err());
    }
}
