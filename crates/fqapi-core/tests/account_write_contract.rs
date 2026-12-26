//! 账号写 + Cookie 个性化推荐契约（独立维护新增，默认关闭）。
//!
//! mock 上游钉住每个写路由的 path/method/body/CSRF 头；开关关时 403
//! 且不发上游请求；参数超界本地 400、绝不透传。测试 cookie 是假值，
//! 与任何真实账号无关。真实写操作从未在本项目执行过。

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const FAKE_COOKIE: &str = "sessionid=fake-session; passport_csrf_token=fake-csrf";
const BOOK: &str = "7052671314246503454";

fn post(path: &str, body: Value) -> Request {
    Request {
        method: "POST".to_string(),
        path: path.to_string(),
        query: String::new(),
        body: serde_json::to_vec(&body).expect("json body"),
        headers: Vec::new(),
    }
}

async fn enabled_server(
    upstream: &MockUpstream,
    dir: &TempDir,
) -> std::sync::Arc<fqapi_core::endpoints::Server> {
    let server = build_server(dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    server.ctx.account_write.store(true, Ordering::Relaxed);
    server
}

fn upstream_calls(upstream: &MockUpstream) -> Vec<common::Recorded> {
    upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect()
}

#[tokio::test]
async fn disabled_by_default_returns_403_without_upstream_call() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-off");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    for path in [
        "/api/v1/account/fanqie/shelf/add",
        "/api/v1/account/fanqie/shelf/delete",
        "/api/v1/account/fanqie/shelf/update",
        "/api/v1/account/fanqie/progress/update",
        "/api/v1/account/fanqie/comments/add",
        "/api/v1/account/fanqie/comments/reply",
        "/api/v1/account/fanqie/recommend",
        "/api/v1/account/fanqie/subscribe/delete",
        "/api/v1/account/fanqie/urge/add",
        "/api/v1/account/fanqie/video-shelf/update",
    ] {
        let resp = dispatch(
            &server,
            &post(path, json!({"cookie": FAKE_COOKIE, "book_id": BOOK})),
        )
        .await;
        assert_eq!(resp.status, 403, "{path} must be 403 when disabled");
    }
    assert!(upstream_calls(&upstream).is_empty(), "no upstream call");
    upstream.shutdown();
}

#[tokio::test]
async fn shelf_add_delete_update_pin_website_recipe_and_csrf() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-shelf");
    let server = enabled_server(&upstream, &dir).await;

    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/shelf/delete",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "group_id": "7", "group_name": "dl"}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);

    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].method, "POST");
    assert_eq!(calls[0].path, "/reading/bookapi/bookshelf/add/v:version/");
    assert!(calls[0].query.contains("aid=1967"));
    assert_eq!(
        calls[0].header("x-tt-passport-csrf-token"),
        Some("fake-csrf"),
        "CSRF from cookie passport_csrf_token"
    );
    let body: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(body["identify_data"][0]["book_id"], json!(BOOK));
    assert_eq!(body["identify_data"][0]["book_type"], json!(0));
    assert_eq!(body["add_book_source"], json!(0));
    assert!(body["identify_data"][0]["modify_time"].as_i64().unwrap() > 0);

    assert_eq!(
        calls[1].path,
        "/reading/bookapi/bookshelf/delete/v:version/"
    );
    // Live-verified 2026-12-19: delete without aid/version query is
    // PARAM_INVALID (100103); with the add-style query it succeeds.
    assert!(calls[1].query.contains("aid=1967"));
    let body: Value = serde_json::from_slice(&calls[1].body).expect("json");
    assert_eq!(body["identify_data"][0]["remove_type"], json!(1));

    assert_eq!(
        calls[2].path,
        "/reading/bookapi/bookshelf/update/v:version/"
    );
    let body: Value = serde_json::from_slice(&calls[2].body).expect("json");
    assert_eq!(body["book_data"][0]["group_id"], json!("7"));
    assert_eq!(body["book_data"][0]["group_name"], json!("dl"));
    upstream.shutdown();
}

#[tokio::test]
async fn progress_update_generates_timestamp_and_pins_query() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-progress");
    let server = enabled_server(&upstream, &dir).await;
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/progress/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": "7053115354226098719", "index": 12, "read_progress": 6422, "genre_type": 0}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].path, "/api/reader/book/update_progress");
    assert!(calls[0].query.contains(&format!("book_id={BOOK}")));
    assert!(calls[0].query.contains("index=12"));
    assert!(calls[0].query.contains("read_progress=6422"));
    assert!(calls[0].query.contains("genre_type=0"));
    assert!(calls[0].query.contains("read_timestamp="));
    assert!(calls[0].body.is_empty(), "progress recipe has no body");
    upstream.shutdown();
}

#[tokio::test]
async fn comment_add_requires_explicit_tuple_and_forwards_cookie() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-comment");
    let server = enabled_server(&upstream, &dir).await;
    // Missing tuple: local 400, no upstream call (no guessed defaults).
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi"}),
        ),
    )
    .await;
    assert_eq!(resp.status, 400);
    assert!(upstream_calls(&upstream).is_empty());

    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi",
                   "group_type": 1, "data_type": 1, "commit_source": 12}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].path, "/novel/commentapi/comment/add/v1/");
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));
    let body: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(body["group_id"], json!(BOOK));
    assert_eq!(body["group_type"], json!(1));
    assert_eq!(body["commit_source"], json!(12));
    assert_eq!(body["text"], json!("hi"));
    upstream.shutdown();
}

#[tokio::test]
async fn recommend_mirrors_homepage_params_plus_cookie_only() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": []}))).await;
    let dir = TempDir::new("account-write-recommend");
    let server = enabled_server(&upstream, &dir).await;
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/recommend",
            json!({"cookie": FAKE_COOKIE}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, "GET");
    assert_eq!(calls[0].path, "/reading/bookapi/bookmall/tab/v");
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));
    // Signed exactly like the homepage handler: Argus/Ladon present and
    // the com.dragon.read UA; Cookie is the only added variable.
    assert!(calls[0].header("x-argus").is_some_and(|v| !v.is_empty()));
    assert!(calls[0].header("x-ladon").is_some_and(|v| !v.is_empty()));
    assert_eq!(calls[0].header("user-agent"), Some("com.dragon.read"));
    for needle in [
        "tab_type=2",
        "version_code=72432",
        "need_personal_recommend=1",
        "aid=1967",
    ] {
        assert!(
            calls[0].query.contains(needle),
            "query must contain {needle}"
        );
    }
    upstream.shutdown();
}

#[tokio::test]
async fn recommend_channels_and_series_feed_mirror_handlers_plus_cookie() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": []}))).await;
    let dir = TempDir::new("account-write-recommend-surfaces");
    let server = enabled_server(&upstream, &dir).await;
    for (path, body) in [
        (
            "/api/v1/account/fanqie/recommend/channels",
            json!({"cookie": FAKE_COOKIE}),
        ),
        (
            "/api/v1/account/fanqie/recommend/series-feed",
            json!({"cookie": FAKE_COOKIE, "cell_id": "123456789"}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 200, "{path}");
    }
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].method, "GET");
    assert_eq!(calls[0].path, "/reading/bookapi/bookmall/tab/v");
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));
    assert!(calls[0].header("x-argus").is_some_and(|v| !v.is_empty()));
    for needle in ["tab_type=16", "bottom_tab_type=7", "client_req_type=3"] {
        assert!(calls[0].query.contains(needle), "channels query {needle}");
    }
    assert_eq!(calls[1].method, "GET");
    assert_eq!(calls[1].path, "/reading/bookapi/bookmall/cell/change/v");
    assert_eq!(calls[1].header("cookie"), Some(FAKE_COOKIE));
    for needle in ["cell_id=123456789", "tab_type=16", "client_template=2"] {
        assert!(
            calls[1].query.contains(needle),
            "series-feed query {needle}"
        );
    }
    upstream.shutdown();
}

#[tokio::test]
async fn validation_rejects_out_of_range_before_upstream() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-400");
    let server = enabled_server(&upstream, &dir).await;
    let cases = [
        // cookie without session field
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": "passport_csrf_token=x", "book_id": BOOK}),
        ),
        // website write without CSRF in cookie: local refusal
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": "sessionid=fake", "book_id": BOOK}),
        ),
        // non-numeric / absurd book_id
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": FAKE_COOKIE, "book_id": "12ab"}),
        ),
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": FAKE_COOKIE, "book_id": "99999999999999999999"}),
        ),
        // shelf update without group
        (
            "/api/v1/account/fanqie/shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
        // shelf update with group_id only: live-verified ineffective
        // (code=0 but lands ungrouped), refused locally
        (
            "/api/v1/account/fanqie/shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "group_id": "7"}),
        ),
        // series-feed recommend without cell_id / bad tab
        (
            "/api/v1/account/fanqie/recommend/series-feed",
            json!({"cookie": FAKE_COOKIE}),
        ),
        (
            "/api/v1/account/fanqie/recommend/channels",
            json!({"cookie": FAKE_COOKIE, "tab_type": 777}),
        ),
        // progress index out of bounds
        (
            "/api/v1/account/fanqie/progress/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": "1", "index": 999999}),
        ),
        // comment text too long
        (
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "x".repeat(501),
                   "group_type": 1, "data_type": 1, "commit_source": 12}),
        ),
        // comment enum tuple above the bounded range (known max 1500)
        (
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi",
                   "group_type": 1, "data_type": 1, "commit_source": 10001}),
        ),
        // comment_type is bounded too, not forwarded unchecked
        (
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi",
                   "group_type": 1, "data_type": 1, "commit_source": 12,
                   "comment_type": 999999}),
        ),
        (
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "text": "hi",
                   "group_type": 1, "data_type": 1, "commit_source": 12,
                   "comment_type": -1}),
        ),
        // CSRF token with whitespace/control shape is refused locally
        (
            "/api/v1/account/fanqie/shelf/add",
            json!({"cookie": "sessionid=fake; passport_csrf_token=bad\u{20}value",
                   "book_id": BOOK}),
        ),
        // recommend tab out of official range
        (
            "/api/v1/account/fanqie/recommend",
            json!({"cookie": FAKE_COOKIE, "tab_type": 777}),
        ),
        (
            "/api/v1/account/fanqie/recommend",
            json!({"cookie": FAKE_COOKIE, "offset": 999999}),
        ),
    ];
    for (path, body) in cases {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 400, "{path} must reject out-of-range input");
    }
    // Non-empty query is rejected (account-domain convention).
    let mut req = post(
        "/api/v1/account/fanqie/shelf/add",
        json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
    );
    req.query = "x=1".to_string();
    assert_eq!(dispatch(&server, &req).await.status, 400);
    // GET on a write route is 405.
    let mut req = post(
        "/api/v1/account/fanqie/shelf/add",
        json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
    );
    req.method = "GET".to_string();
    assert_eq!(dispatch(&server, &req).await.status, 405);
    assert!(
        upstream_calls(&upstream).is_empty(),
        "invalid input must never reach upstream"
    );
    upstream.shutdown();
}

/// 段评回复（MoYiC6 reply_add 静态配方）：15/1/8、无 comment_type、
/// reply_to_userid 拼写、楼中楼才带 reply_to_replyid。
#[tokio::test]
async fn paragraph_reply_pins_recipe_shape() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({"code": 0, "data": {"reply_info": {"reply_id": "9"}}}))
    })
    .await;
    let dir = TempDir::new("account-para-reply");
    let server = enabled_server(&upstream, &dir).await;
    let base = json!({
        "cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": "7671854308148658713",
        "para_index": 1, "para_content": "段落原文", "text": "回复一下",
        "reply_to_comment_id": "7720941436543189822", "reply_to_user_id": "42"
    });
    let resp = dispatch(
        &server,
        &post("/api/v1/account/fanqie/comments/reply", base.clone()),
    )
    .await;
    assert_eq!(resp.status, 200);
    let mut nested = base.clone();
    nested["reply_to_reply_id"] = json!("790");
    let resp = dispatch(
        &server,
        &post("/api/v1/account/fanqie/comments/reply", nested),
    )
    .await;
    assert_eq!(resp.status, 200);

    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].path, "/novel/commentapi/reply/add/v1/");
    assert!(calls[0].query.contains("version_code=70132"));
    assert!(calls[0].query.contains("compliance_status=0"));
    assert!(
        !calls[0].query.contains("iid=0&"),
        "real iid: {}",
        calls[0].query
    );
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));
    let body: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(body["group_type"], 15);
    assert_eq!(body["data_type"], 1);
    assert_eq!(body["commit_source"], 8);
    assert!(body.get("comment_type").is_none());
    assert_eq!(body["group_id"], "7671854308148658713");
    assert_eq!(body["reply_to_comment_id"], "7720941436543189822");
    assert_eq!(body["reply_to_userid"], "42");
    assert!(body.get("reply_to_replyid").is_none());
    assert_eq!(body["business_param"]["book_id"], json!(BOOK));
    assert_eq!(body["business_param"]["pos_v1"]["end_word_pos"], 4);
    let body2: Value = serde_json::from_slice(&calls[1].body).expect("json");
    assert_eq!(body2["reply_to_replyid"], "790");
    upstream.shutdown();
}

/// 段评回复校验：缺必填/枚举覆盖/超界本地 400 零透传。
#[tokio::test]
async fn paragraph_reply_validation_rejects_before_upstream() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-para-reply-bad");
    let server = enabled_server(&upstream, &dir).await;
    let base = json!({
        "cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": "7671854308148658713",
        "para_index": 1, "para_content": "段落原文", "text": "回复一下",
        "reply_to_comment_id": "7720941436543189822", "reply_to_user_id": "42"
    });
    for mutate in [
        json!({"commit_source": 8}),
        json!({"reply_to_user_id": "abc"}),
        json!({"para_index": 100001}),
        json!({"text": ""}),
    ] {
        let mut body = base.clone();
        for (k, v) in mutate.as_object().unwrap() {
            body[k] = v.clone();
        }
        let resp = dispatch(
            &server,
            &post("/api/v1/account/fanqie/comments/reply", body),
        )
        .await;
        assert_eq!(resp.status, 400, "{mutate}");
    }
    let mut missing = base.clone();
    missing.as_object_mut().unwrap().remove("item_id");
    let resp = dispatch(
        &server,
        &post("/api/v1/account/fanqie/comments/reply", missing),
    )
    .await;
    assert_eq!(resp.status, 400);
    assert!(upstream_calls(&upstream).is_empty());
    upstream.shutdown();
}

/// 段评发表默认形状回归钉（helper 抽取后防漂移）：15/1/0/2。
#[tokio::test]
async fn paragraph_add_default_shape_pinned() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("account-para-add-shape");
    let server = enabled_server(&upstream, &dir).await;
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/comments/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": "7671854308148658713",
                   "para_index": 1, "para_content": "段落原文", "text": "牛逼"}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].path, "/novel/commentapi/comment/add/v1/");
    let body: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(body["group_type"], 15);
    assert_eq!(body["data_type"], 1);
    assert_eq!(body["comment_type"], 0);
    assert_eq!(body["commit_source"], 2);
    upstream.shutdown();
}

/// P1 追更/书架辅助/阅读进度只读面（library resource 扩展）：mock 钉住
/// 上游 path/method/query/body；参数不合规本地 400 不打上游。配方来源
/// com.dragon.read 7.4.7.32 静态检查，未真实账号验证。
#[tokio::test]
async fn chase_shelf_progress_read_resources_pin_upstream_recipes() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("account-p1-read");
    // Read resources ride the default-on library route: no write switch.
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let lib = "/api/v1/account/fanqie/library";
    for body in [
        json!({"cookie": FAKE_COOKIE, "resource": "chase_list"}),
        json!({"cookie": FAKE_COOKIE, "resource": "chase_shelf"}),
        json!({"cookie": FAKE_COOKIE, "resource": "shelf_check", "book_ids": [BOOK]}),
        json!({"cookie": FAKE_COOKIE, "resource": "shelf_panel", "book_ids": [BOOK, "7052671314246503455"]}),
        json!({"cookie": FAKE_COOKIE, "resource": "progress_recent"}),
        json!({"cookie": FAKE_COOKIE, "resource": "progress_read_items", "book_ids": [BOOK]}),
    ] {
        let resp = dispatch(&server, &post(lib, body)).await;
        assert_eq!(resp.status, 200);
    }
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 6);
    let expect = [
        ("GET", "/reading/bookapi/chase_book/list/v1/"),
        ("GET", "/reading/bookapi/bookshelf/chase_book/v1/"),
        ("GET", "/reading/bookapi/bookshelf/check/v1/"),
        ("POST", "/reading/bookapi/bookshelf/panel_info/v1/"),
        ("GET", "/reading/bookapi/read_progress/recent/v1/"),
        ("POST", "/reading/bookapi/read_progress/read_item_list/v1/"),
    ];
    for (call, (method, path)) in calls.iter().zip(expect) {
        assert_eq!(call.method, method, "{path}");
        assert_eq!(call.path, path);
        assert_eq!(call.header("cookie"), Some(FAKE_COOKIE), "{path}");
        assert!(call.query.contains("aid=1967"), "{path} common bag");
    }
    assert!(calls[2].query.contains(&format!("book_id={BOOK}")));
    let panel: Value = serde_json::from_slice(&calls[3].body).expect("json");
    assert_eq!(
        panel["book_list"][0]["book_id"],
        json!(7052671314246503454i64)
    );
    assert_eq!(panel["book_list"][0]["book_type"], json!("0"));
    assert_eq!(panel["book_list"].as_array().unwrap().len(), 2);
    let items: Value = serde_json::from_slice(&calls[5].body).expect("json");
    assert_eq!(items["book_id"], json!(BOOK));
    assert_eq!(items["book_type"], json!("0"));
    assert_eq!(items["clientItemProgressTime"], json!([]));

    // Bounded locally: missing/extra book_ids never reach upstream.
    for body in [
        json!({"cookie": FAKE_COOKIE, "resource": "shelf_check"}),
        json!({"cookie": FAKE_COOKIE, "resource": "shelf_check", "book_ids": [BOOK, BOOK]}),
        json!({"cookie": FAKE_COOKIE, "resource": "shelf_panel", "book_ids": []}),
        json!({"cookie": FAKE_COOKIE, "resource": "progress_read_items", "book_ids": ["x"]}),
        json!({"cookie": FAKE_COOKIE, "resource": "chase_list", "book_type": 99}),
    ] {
        let resp = dispatch(&server, &post(lib, body)).await;
        assert_eq!(resp.status, 400);
    }
    assert_eq!(upstream_calls(&upstream).len(), 6, "no extra upstream call");
    upstream.shutdown();
}

/// P1 追更写面：默认关 403 不打上游；开启后钉住 update_datas 形状，
/// 缺 is_add / book_type 超界本地 400。
#[tokio::test]
async fn chase_update_is_gated_and_pins_update_datas() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-chase-update");
    let path = "/api/v1/account/fanqie/chase/update";
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let resp = dispatch(
        &server,
        &post(
            path,
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "is_add": true}),
        ),
    )
    .await;
    assert_eq!(resp.status, 403, "chase update off by default");
    assert!(upstream_calls(&upstream).is_empty());

    let server = enabled_server(&upstream, &dir).await;
    for body in [
        json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "is_add": true, "book_type": 99}),
        json!({"cookie": FAKE_COOKIE, "book_id": "x", "is_add": false}),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 400);
    }
    assert!(
        upstream_calls(&upstream).is_empty(),
        "invalid never forwarded"
    );

    let resp = dispatch(
        &server,
        &post(
            path,
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "is_add": true}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, "POST");
    assert_eq!(calls[0].path, "/reading/bookapi/chase_book/update/v1/");
    assert!(calls[0].query.contains("aid=1967&app_name=novelapp"));
    assert!(!calls[0].query.contains(' '), "query bag has no spaces");
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));
    let body: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(body["update_datas"][0]["book_id"], json!(BOOK));
    assert_eq!(body["update_datas"][0]["is_add"], json!(true));
    assert_eq!(body["update_datas"][0]["book_type"], json!("0"));
    upstream.shutdown();
}

#[tokio::test]
async fn subscribe_urge_video_shelf_writes_pin_apk_recipes() {
    // APK 7.4.7.32 static RPC models; not live-verified. Mock pins
    // path/body so the recipe cannot drift silently.
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-subscribe-urge-video");
    let server = enabled_server(&upstream, &dir).await;

    for (path, body) in [
        (
            "/api/v1/account/fanqie/subscribe/delete",
            json!({"cookie": FAKE_COOKIE, "item_ids": [BOOK, "123"]}),
        ),
        (
            "/api/v1/account/fanqie/urge/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": "456"}),
        ),
        (
            "/api/v1/account/fanqie/video-shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "operate_type": 0}),
        ),
        (
            "/api/v1/account/fanqie/video-shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "operate_type": 2,
                   "group_name": "追剧"}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 200, "{path}");
    }

    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0].path, "/reading/user/subscribe/delete/v1/");
    let body: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(body["item_id"], json!([BOOK, "123"]));
    assert_eq!(body["all_select"], json!(false), "never a whole-tab wipe");
    assert_eq!(body["not_del_item_id"], json!([]));
    assert_eq!(body["tab_type"], json!(7));
    assert!(calls[0].query.contains("aid=1967"));
    assert!(
        calls[0]
            .query
            .contains("device_platform=android&version_code=73932"),
        "query must not carry stray spaces: {}",
        calls[0].query
    );
    assert!(
        calls[0].query.contains("version_name=7.3.9.32&device_id="),
        "query must not carry stray spaces: {}",
        calls[0].query
    );
    assert!(!calls[0].query.contains(' '), "{}", calls[0].query);
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));

    assert_eq!(calls[1].path, "/reading/ugc/urge_update/add/v1/");
    let body: Value = serde_json::from_slice(&calls[1].body).expect("json");
    assert_eq!(body["book_id"], json!(BOOK));
    assert_eq!(body["item_id"], json!("456"));
    assert_eq!(body["urge_type"], json!(0));

    assert_eq!(calls[2].path, "/reading/bookapi/bookshelf/video/update/v1/");
    let body: Value = serde_json::from_slice(&calls[2].body).expect("json");
    let entry = &body["update_bookshelf_video_list"][0];
    assert_eq!(entry["book_id"], json!(BOOK));
    assert_eq!(entry["book_type"], json!(2), "Watch");
    assert_eq!(entry["video_shelf_operate_type"], json!(0), "AddShelf");
    assert!(entry["modify_time"].as_i64().unwrap() > 0);
    assert!(entry.get("group_name").is_none());
    assert_eq!(body["is_cancelled"], json!(false));

    let body: Value = serde_json::from_slice(&calls[3].body).expect("json");
    let entry = &body["update_bookshelf_video_list"][0];
    assert_eq!(entry["video_shelf_operate_type"], json!(2), "AddGroup");
    assert_eq!(entry["group_name"], json!("追剧"));
    upstream.shutdown();
}

#[tokio::test]
async fn subscribe_urge_video_shelf_validation_rejects_before_upstream() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-write-subscribe-urge-video-bad");
    let server = enabled_server(&upstream, &dir).await;
    for (path, body) in [
        (
            "/api/v1/account/fanqie/subscribe/delete",
            json!({"cookie": FAKE_COOKIE, "item_ids": []}),
        ),
        (
            "/api/v1/account/fanqie/subscribe/delete",
            json!({"cookie": FAKE_COOKIE, "item_ids": ["abc"]}),
        ),
        (
            "/api/v1/account/fanqie/subscribe/delete",
            json!({"cookie": FAKE_COOKIE, "item_ids": [BOOK], "tab_type": 99}),
        ),
        (
            "/api/v1/account/fanqie/urge/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
        (
            "/api/v1/account/fanqie/urge/add",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": "1",
                   "urge_type": 5}),
        ),
        (
            "/api/v1/account/fanqie/video-shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "operate_type": 9}),
        ),
        (
            "/api/v1/account/fanqie/video-shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "operate_type": 2}),
        ),
        (
            "/api/v1/account/fanqie/video-shelf/update",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "operate_type": 0,
                   "book_type": 99}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 400, "{path} must reject locally");
    }
    assert!(upstream_calls(&upstream).is_empty(), "no upstream call");
    upstream.shutdown();
}

#[tokio::test]
async fn subscribe_urge_video_shelf_reads_pin_apk_recipes() {
    // Read resources ride the library route and stay available with
    // account writes off (default read mode).
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-library-subscribe-urge-video");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    for body in [
        json!({"cookie": FAKE_COOKIE, "resource": "subscribe_list"}),
        json!({"cookie": FAKE_COOKIE, "resource": "urge_get",
               "book_id": BOOK, "item_id": "456"}),
        json!({"cookie": FAKE_COOKIE, "resource": "video_shelf_list"}),
        json!({"cookie": FAKE_COOKIE, "resource": "video_shelf_info",
               "count": 20, "offset": 40}),
    ] {
        let resp = dispatch(&server, &post("/api/v1/account/fanqie/library", body)).await;
        assert_eq!(resp.status, 200);
    }
    // urge_get without book_id and out-of-enum tab_type reject locally.
    for body in [
        json!({"cookie": FAKE_COOKIE, "resource": "urge_get"}),
        json!({"cookie": FAKE_COOKIE, "resource": "subscribe_list",
               "tab_type": 99}),
        json!({"cookie": FAKE_COOKIE, "resource": "subscribe_list",
               "limit": 9999}),
    ] {
        let resp = dispatch(&server, &post("/api/v1/account/fanqie/library", body)).await;
        assert_eq!(resp.status, 400);
    }

    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0].method, "GET");
    assert_eq!(calls[0].path, "/reading/user/subscribe/list/v1/");
    assert!(calls[0].query.contains("limit=15"), "{}", calls[0].query);
    assert!(calls[0].query.contains("tab_type=7"), "{}", calls[0].query);
    assert_eq!(calls[1].path, "/reading/ugc/urge_update/get/v1/");
    assert!(calls[1].query.contains(&format!("book_id={BOOK}")));
    assert!(calls[1].query.contains("item_id=456"));
    assert!(calls[1].query.contains("urge_type=0"));
    assert_eq!(calls[2].path, "/reading/bookapi/bookshelf/video/list/v1/");
    assert!(!calls[2].query.contains("target_user_id"));
    assert_eq!(calls[3].path, "/reading/bookapi/bookshelf/video/info/v1/");
    assert!(calls[3].query.contains("count=20"));
    assert!(calls[3].query.contains("offset=40"));
    upstream.shutdown();
}
