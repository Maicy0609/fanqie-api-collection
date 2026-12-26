//! Interactive-novel and short-drama enhancement surfaces (P2 #19/#20).
//!
//! Upstream paths/methods/parameter names are facts from the
//! 7.4.7.32 APK dex annotation + Request-model extraction
//! (2026-12-26, no code copied): `interact_novel/list|conf|
//! multi_info`, `interactive/series[/point|/backpack_panel|
//! /ad_strategy|/action|/progress/reset]`,
//! `video_tab/continue_watch_ab|video_recommend_book`,
//! `reader/related_video` and `feedback/video_info`. The first cut
//! guessed parameter names and GET for point/backpack; the
//! 2026-12-26 live test drew 404/101116 there, and this revision
//! follows the models (point/backpack/action/reset are POST JSON
//! with numeric series_id). Every caller value is whitelisted and
//! bounded locally; nothing is passed through verbatim.
//!
//! `action` and `progress/reset` mutate account-side interactive
//! progress, so they are login-bound writes like the playlet comment
//! surfaces: dispatch lists them as device-bound writes (POST only,
//! token always) and stored-cookie routes, which makes the public
//! shell gate them on `--account=write` plus a saved cookie, and the
//! upstream attempt is `no_retry` (non-idempotent).

use futures::future::BoxFuture;
use serde_json::{json, Value};

use crate::endpoints::audio::{reading_724_params, set_param};
use crate::endpoints::base::{
    dragon_read_headers, dragon_read_json_headers, Upstream, UpstreamMode, UpstreamRequestSpec,
    HOST_FQNOVEL,
};
use crate::endpoints::comments::{
    numeric_id, optional_numeric_id, strict_int, write_cookie_headers, write_gate,
};
use crate::endpoints::{Ctx, Params, Server};
use crate::error::{ApiError, ApiResult};

const MAX_OFFSET: i64 = 10_000;
const MAX_COUNT: i64 = 50;
const MAX_MULTI_IDS: usize = 20;

fn offset_count(params: &Params) -> ApiResult<(i64, i64)> {
    let offset = strict_int("offset", params.get_str("offset"), 0, 0..=MAX_OFFSET)?;
    let count = strict_int("count", params.get_str("count"), 20, 1..=MAX_COUNT)?;
    Ok((offset, count))
}

/// Comma-separated numeric id list: deduplicated in order, bounded.
fn id_list(name: &str, raw: String) -> ApiResult<String> {
    let mut ids: Vec<String> = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let id = numeric_id(name, part.to_string())?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Err(ApiError::BadRequest(format!("缺少参数: {name}")));
    }
    if ids.len() > MAX_MULTI_IDS {
        return Err(ApiError::BadRequest(format!(
            "{name} 最多 {MAX_MULTI_IDS} 个 id"
        )));
    }
    Ok(ids.join(","))
}

async fn get_upstream(ctx: &Ctx, path: &str, extra: Vec<(String, String)>) -> ApiResult<Value> {
    let mut query = reading_724_params();
    for (k, v) in extra {
        set_param(&mut query, &k, v);
    }
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: HOST_FQNOVEL.to_string(),
            path: path.to_string(),
            params: query,
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await
}

// --- #19 interact_novel -------------------------------------------------

fn interact_novel_list<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // InteractNovelListRequest is an empty model; offset/count
        // stay accepted-and-bounded locally but are not forwarded.
        let _ = offset_count(params)?;
        get_upstream(ctx, "/reading/bookapi/interact_novel/list/v", Vec::new()).await
    })
}

fn interact_novel_conf<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // InteractNovelConfRequest: book_id (string) + source
        // (ConfReqSource BookReader=1/InteractNovelQuit=2/
        // InteractNovelEnd=3). Without source upstream answered
        // 101116 live.
        let book_id = numeric_id("book_id", params.get_str("book_id"))?;
        let source = strict_int("source", params.get_str("source"), 1, 1..=3)?;
        get_upstream(
            ctx,
            "/reading/bookapi/interact_novel/conf/v",
            vec![
                ("book_id".to_string(), book_id),
                ("source".to_string(), source.to_string()),
            ],
        )
        .await
    })
}

fn interact_novel_multi_info<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // MultiInteractNovelInfoRequest has a single string field
        // book_id; the comma list rides inside it. Sending the
        // local name book_ids drew an empty list live.
        let book_ids = id_list("book_ids", params.get_str("book_ids"))?;
        get_upstream(
            ctx,
            "/reading/bookapi/interact_novel/multi_info/v",
            vec![("book_id".to_string(), book_ids)],
        )
        .await
    })
}

// --- #19 interactive/series ----------------------------------------------

/// Series id plus the optional preview_version the interactive
/// models carry. The old book_id alias is gone: no model reads it.
fn series_extra(params: &Params) -> ApiResult<Vec<(String, String)>> {
    let series_id = numeric_id("series_id", params.get_str("series_id"))?;
    let mut extra = vec![("series_id".to_string(), series_id)];
    let preview = params.get_str("preview_version");
    let preview = preview.trim();
    if !preview.is_empty() {
        if preview.len() > 64 || preview.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(ApiError::BadRequest(
                "preview_version 参数不合法".to_string(),
            ));
        }
        extra.push(("preview_version".to_string(), preview.to_string()));
    }
    Ok(extra)
}

fn series_id_number(params: &Params) -> ApiResult<Value> {
    let series_id = numeric_id("series_id", params.get_str("series_id"))?;
    series_id
        .parse::<i64>()
        .map(Value::from)
        .map_err(|_| ApiError::BadRequest("series_id 参数超出 int64 范围".to_string()))
}

/// POST JSON read (point/backpack): upstream method is POST per
/// dex annotation; the GET form drew 404 live. No cookie: these
/// are reads, local route stays GET like bookcard.
async fn post_read(ctx: &Ctx, path: &str, payload: Value) -> ApiResult<Value> {
    let body = serde_json::to_vec(&payload)
        .map_err(|e| ApiError::Internal(format!("interact body: {e}")))?;
    let query = reading_724_params();
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            method: Some("POST".to_string()),
            host: HOST_FQNOVEL.to_string(),
            path: path.to_string(),
            params: query,
            body: Some(body),
            headers: dragon_read_json_headers(),
            ..Default::default()
        })
        .await
}

macro_rules! series_read {
    ($name:ident, $path:literal) => {
        fn $name<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
            Box::pin(async move { get_upstream(ctx, $path, series_extra(params)?).await })
        }
    };
}

series_read!(interactive_series, "/reading/bookapi/interactive/series/v");
series_read!(
    interactive_series_ad_strategy,
    "/reading/bookapi/interactive/series/ad_strategy/v"
);

fn interactive_series_point<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // SeriesInteractivePointRequest: series_id/point_id int64.
        let mut payload = json!({"series_id": series_id_number(params)?});
        if let Some(point_id) = optional_numeric_id("point_id", params.get_str("point_id"))? {
            payload["point_id"] = point_id
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| ApiError::BadRequest("point_id 参数超出 int64 范围".into()))?;
        }
        post_read(ctx, "/reading/bookapi/interactive/series/point/v", payload).await
    })
}

fn interactive_series_backpack<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // GetSeriesBackpackPanelRequest: series_id int64.
        let payload = json!({"series_id": series_id_number(params)?});
        post_read(
            ctx,
            "/reading/bookapi/interactive/series/backpack_panel/v",
            payload,
        )
        .await
    })
}

async fn post_write(ctx: &Ctx, params: &Params, path: &str, payload: Value) -> ApiResult<Value> {
    let headers = write_cookie_headers(params)?;
    // Same serial pacing as the other login-bound writes; the guard is
    // held across the upstream call.
    let _gate = write_gate(ctx).await?;
    let body = serde_json::to_vec(&payload)
        .map_err(|e| ApiError::Internal(format!("interact body: {e}")))?;
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            method: Some("POST".to_string()),
            host: HOST_FQNOVEL.to_string(),
            path: path.to_string(),
            params: reading_724_params(),
            body: Some(body),
            headers,
            no_retry: true,
            ..Default::default()
        })
        .await
}

fn interactive_series_action<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // SeriesInteractiveActionRequest: series_id/choose_id int64,
        // point_id/chapter_id int, interactive_type enum. Local
        // action_type maps to interactive_type (bounded; enum values
        // not extracted, caller-supplied).
        let mut payload = json!({"series_id": series_id_number(params)?});
        let action_type = strict_int("action_type", params.get_str("action_type"), 0, 0..=100)?;
        payload["interactive_type"] = json!(action_type);
        if let Some(point_id) = optional_numeric_id("point_id", params.get_str("point_id"))? {
            payload["point_id"] = point_id
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| ApiError::BadRequest("point_id 参数超出 int64 范围".into()))?;
        }
        if let Some(choose_id) = optional_numeric_id("choose_id", params.get_str("choose_id"))? {
            payload["choose_id"] = choose_id
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| ApiError::BadRequest("choose_id 参数超出 int64 范围".into()))?;
        }
        post_write(
            ctx,
            params,
            "/reading/bookapi/interactive/series/action/v",
            payload,
        )
        .await
    })
}

fn interactive_series_progress_reset<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // ResetSeriesInteractiveProgressRequest: series_id int64 only.
        let payload = json!({"series_id": series_id_number(params)?});
        post_write(
            ctx,
            params,
            "/reading/bookapi/interactive/series/progress/reset/v",
            payload,
        )
        .await
    })
}

// --- #20 short-drama enhancement ------------------------------------------

fn video_continue_watch_ab<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // GetVideoContinueWatchAbRequest: last_tab_type only.
        let last_tab = strict_int("last_tab_type", params.get_str("last_tab_type"), 0, 0..=100)?;
        get_upstream(
            ctx,
            "/reading/bookapi/video_tab/continue_watch_ab/v",
            vec![("last_tab_type".to_string(), last_tab.to_string())],
        )
        .await
    })
}

fn video_recommend_book<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // VideoRecommendBookRequest: video_series_id (string).
        // Local video_id carries the series/video id from the path.
        let video_id = numeric_id("video_id", params.get_str("video_id"))?;
        let mut extra = vec![("video_series_id".to_string(), video_id)];
        if let Some(series_id) = optional_numeric_id("series_id", params.get_str("series_id"))? {
            extra[0].1 = series_id;
        }
        get_upstream(
            ctx,
            "/reading/bookapi/video_tab/video_recommend_book/v",
            extra,
        )
        .await
    })
}

fn book_related_video<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // GetRelatedVideoRequest: book_id + video_version_id.
        let book_id = numeric_id("book_id", params.get_str("book_id"))?;
        let _ = offset_count(params)?;
        let mut extra = vec![("book_id".to_string(), book_id)];
        if let Some(v) =
            optional_numeric_id("video_version_id", params.get_str("video_version_id"))?
        {
            extra.push(("video_version_id".to_string(), v));
        }
        get_upstream(ctx, "/reading/reader/related_video/v", extra).await
    })
}

fn video_feedback_info<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // GetFeedbackVideoInfoRequest: video_id (string) + aid +
        // video_tos_key. Without aid upstream answered 101116 live.
        let video_id = numeric_id("video_id", params.get_str("video_id"))?;
        let mut extra = vec![
            ("video_id".to_string(), video_id),
            ("aid".to_string(), "1967".to_string()),
        ];
        let tos_key = params.get_str("video_tos_key");
        let tos_key = tos_key.trim();
        if !tos_key.is_empty() {
            if tos_key.len() > 512 || tos_key.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Err(ApiError::BadRequest("video_tos_key 参数不合法".to_string()));
            }
            extra.push(("video_tos_key".to_string(), tos_key.to_string()));
        }
        get_upstream(ctx, "/reading/bookapi/feedback/video_info/v", extra).await
    })
}

pub fn register(server: &mut Server) {
    server.add_route("interact_novel_list", interact_novel_list);
    server.add_route("interact_novel_conf", interact_novel_conf);
    server.add_route("interact_novel_multi_info", interact_novel_multi_info);
    server.add_route("interactive_series", interactive_series);
    server.add_route("interactive_series_point", interactive_series_point);
    server.add_route("interactive_series_backpack", interactive_series_backpack);
    server.add_route(
        "interactive_series_ad_strategy",
        interactive_series_ad_strategy,
    );
    server.add_route("interactive_series_action", interactive_series_action);
    server.add_route(
        "interactive_series_progress_reset",
        interactive_series_progress_reset,
    );
    server.add_route("video_continue_watch_ab", video_continue_watch_ab);
    server.add_route("video_recommend_book", video_recommend_book);
    server.add_route("book_related_video", book_related_video);
    server.add_route("video_feedback_info", video_feedback_info);
}
