//! Interactive-novel and short-drama enhancement surfaces (P2 #19/#20).
//!
//! Upstream paths are facts from the 7.4.7.32 APK static string audit
//! (2026-12-26, `apk-reverse-report.md`): `interact_novel/list|conf|
//! multi_info`, `interactive/series[/point|/backpack_panel|/ad_strategy|
//! /action|/progress/reset]`, `video_tab/continue_watch_ab|
//! video_recommend_book`, `reader/related_video` and
//! `feedback/video_info`. Only the paths are evidenced; the parameter
//! names below are bounded inferences from neighbouring surfaces and
//! have NOT been live-verified (mock contract tests only, no account
//! cookie was used). Every caller value is whitelisted and bounded
//! locally; nothing is passed through verbatim.
//!
//! `action` and `progress/reset` mutate account-side interactive
//! progress, so they are login-bound writes like the playlet comment
//! surfaces: dispatch lists them as device-bound writes (POST only,
//! token always) and stored-cookie routes, which makes the public
//! shell gate them on `--account=write` plus a saved cookie, and the
//! upstream attempt is `no_retry` (non-idempotent).

use futures::future::BoxFuture;
use serde_json::Value;

use crate::endpoints::audio::{reading_724_params, set_param};
use crate::endpoints::base::{
    dragon_read_headers, Upstream, UpstreamMode, UpstreamRequestSpec, HOST_FQNOVEL,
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

fn opt_pair(name: &str, value: Option<String>) -> Vec<(String, String)> {
    value
        .map(|v| vec![(name.to_string(), v)])
        .unwrap_or_default()
}

// --- #19 interact_novel -------------------------------------------------

fn interact_novel_list<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let (offset, count) = offset_count(params)?;
        get_upstream(
            ctx,
            "/reading/bookapi/interact_novel/list/v",
            vec![
                ("offset".to_string(), offset.to_string()),
                ("count".to_string(), count.to_string()),
            ],
        )
        .await
    })
}

fn interact_novel_conf<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = optional_numeric_id("book_id", params.get_str("book_id"))?;
        get_upstream(
            ctx,
            "/reading/bookapi/interact_novel/conf/v",
            opt_pair("book_id", book_id),
        )
        .await
    })
}

fn interact_novel_multi_info<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_ids = id_list("book_ids", params.get_str("book_ids"))?;
        get_upstream(
            ctx,
            "/reading/bookapi/interact_novel/multi_info/v",
            vec![("book_ids".to_string(), book_ids)],
        )
        .await
    })
}

// --- #19 interactive/series ----------------------------------------------

/// The interactive series id is sent as both `series_id` and `book_id`:
/// neighbouring playlet surfaces key the same id as `book_id`
/// (business_param), and which name this family reads is unverified.
fn series_extra(params: &Params) -> ApiResult<Vec<(String, String)>> {
    let series_id = numeric_id("series_id", params.get_str("series_id"))?;
    let mut extra = vec![
        ("series_id".to_string(), series_id.clone()),
        ("book_id".to_string(), series_id),
    ];
    if let Some(item_id) = optional_numeric_id("item_id", params.get_str("item_id"))? {
        extra.push(("item_id".to_string(), item_id));
    }
    Ok(extra)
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
    interactive_series_point,
    "/reading/bookapi/interactive/series/point/v"
);
series_read!(
    interactive_series_backpack,
    "/reading/bookapi/interactive/series/backpack_panel/v"
);
series_read!(
    interactive_series_ad_strategy,
    "/reading/bookapi/interactive/series/ad_strategy/v"
);

async fn post_write(
    ctx: &Ctx,
    params: &Params,
    path: &str,
    extra: Vec<(String, String)>,
) -> ApiResult<Value> {
    let headers = write_cookie_headers(params)?;
    // Same serial pacing as the other login-bound writes; the guard is
    // held across the upstream call.
    let _gate = write_gate(ctx).await?;
    let mut query = reading_724_params();
    for (k, v) in extra {
        set_param(&mut query, &k, v);
    }
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            method: Some("POST".to_string()),
            host: HOST_FQNOVEL.to_string(),
            path: path.to_string(),
            params: query,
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
        let mut extra = series_extra(params)?;
        let action_type = strict_int("action_type", params.get_str("action_type"), 0, 0..=100)?;
        extra.push(("action_type".to_string(), action_type.to_string()));
        if let Some(point_id) = optional_numeric_id("point_id", params.get_str("point_id"))? {
            extra.push(("point_id".to_string(), point_id));
        }
        post_write(
            ctx,
            params,
            "/reading/bookapi/interactive/series/action/v",
            extra,
        )
        .await
    })
}

fn interactive_series_progress_reset<'a>(
    ctx: &'a Ctx,
    params: &'a Params,
) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let extra = series_extra(params)?;
        post_write(
            ctx,
            params,
            "/reading/bookapi/interactive/series/progress/reset/v",
            extra,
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
        let series_id = optional_numeric_id("series_id", params.get_str("series_id"))?;
        get_upstream(
            ctx,
            "/reading/bookapi/video_tab/continue_watch_ab/v",
            opt_pair("series_id", series_id),
        )
        .await
    })
}

fn video_recommend_book<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let video_id = numeric_id("video_id", params.get_str("video_id"))?;
        let mut extra = vec![("video_id".to_string(), video_id)];
        if let Some(series_id) = optional_numeric_id("series_id", params.get_str("series_id"))? {
            extra.push(("series_id".to_string(), series_id));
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
        let book_id = numeric_id("book_id", params.get_str("book_id"))?;
        let (offset, count) = offset_count(params)?;
        let mut extra = vec![
            ("book_id".to_string(), book_id),
            ("offset".to_string(), offset.to_string()),
            ("count".to_string(), count.to_string()),
        ];
        if let Some(item_id) = optional_numeric_id("item_id", params.get_str("item_id"))? {
            extra.push(("item_id".to_string(), item_id));
        }
        get_upstream(ctx, "/reading/reader/related_video/v", extra).await
    })
}

fn video_feedback_info<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let video_id = numeric_id("video_id", params.get_str("video_id"))?;
        let mut extra = vec![("video_id".to_string(), video_id)];
        if let Some(series_id) = optional_numeric_id("series_id", params.get_str("series_id"))? {
            extra.push(("series_id".to_string(), series_id));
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
