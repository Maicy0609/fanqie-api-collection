//! P2 #19 互动小说 + #20 短剧增强契约（独立维护新增）。
//!
//! 上游路径/方法/参数名来自 7.4.7.32 APK dex 注解与 Request 模型
//! （2026-12-26 实测后按模型修正）。本测试只用 mock 上游钉住本地
//! 路由、参数
//! 白名单/边界与写面门控，不使用任何真实 Cookie、不打真实上游。

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{accepts_stored_cookie, dispatch, requires_capability, Request};
use serde_json::{json, Value};

fn req(method: &str, path: &str, query: &str, cookie: bool) -> Request {
    Request {
        method: method.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        body: Vec::new(),
        headers: if cookie {
            vec![(
                fqapi_core::endpoints::INTERNAL_COOKIE_HEADER.to_string(),
                "sessionid=fake-session".to_string(),
            )]
        } else {
            Vec::new()
        },
    }
}

async fn body(resp: fqapi_core::dispatch::Response) -> (u16, Value) {
    let status = resp.status;
    let bytes = resp.into_bytes().await.expect("body");
    (status, serde_json::from_slice(&bytes).expect("json"))
}

#[tokio::test]
async fn read_routes_forward_to_audited_upstream_paths() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("interact-reads");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    // (local path, query, upstream path, query fragments that must appear)
    let cases: &[(&str, &str, &str, &[&str])] = &[
        (
            "/api/v1/interact-novels",
            "offset=40&count=10",
            "/reading/bookapi/interact_novel/list/v",
            &["aid=1967"],
        ),
        (
            "/api/v1/interact-novels/conf",
            "book_id=123",
            "/reading/bookapi/interact_novel/conf/v",
            &["book_id=123", "source=1"],
        ),
        (
            "/api/v1/interact-novels/multi-info",
            "book_ids=123,456,123",
            "/reading/bookapi/interact_novel/multi_info/v",
            &["book_id=123%2C456"],
        ),
        (
            "/api/v1/series/789/interactive",
            "",
            "/reading/bookapi/interactive/series/v",
            &["series_id=789"],
        ),
        (
            "/api/v1/series/789/interactive/point",
            "point_id=111",
            "/reading/bookapi/interactive/series/point/v",
            &["\"series_id\":789", "\"point_id\":111"],
        ),
        (
            "/api/v1/series/789/interactive/backpack",
            "",
            "/reading/bookapi/interactive/series/backpack_panel/v",
            &["\"series_id\":789"],
        ),
        (
            "/api/v1/series/789/interactive/ad-strategy",
            "",
            "/reading/bookapi/interactive/series/ad_strategy/v",
            &["series_id=789"],
        ),
        (
            "/api/v1/videos/continue-watch-ab",
            "last_tab_type=2",
            "/reading/bookapi/video_tab/continue_watch_ab/v",
            &["last_tab_type=2"],
        ),
        (
            "/api/v1/videos/456/recommend-book",
            "",
            "/reading/bookapi/video_tab/video_recommend_book/v",
            &["video_series_id=456"],
        ),
        (
            "/api/v1/books/123/related-video",
            "video_version_id=111",
            "/reading/reader/related_video/v",
            &["book_id=123", "video_version_id=111"],
        ),
        (
            "/api/v1/videos/456/feedback-info",
            "",
            "/reading/bookapi/feedback/video_info/v",
            &["video_id=456", "aid=1967"],
        ),
    ];
    for (path, query, _, _) in cases {
        let (status, value) = body(dispatch(&server, &req("GET", path, query, false)).await).await;
        assert_eq!(status, 200, "GET {path}");
        assert_eq!(value["code"], json!(0), "GET {path}");
    }

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), cases.len(), "one upstream call per route");
    for (recorded, (path, _, upstream_path, fragments)) in requests.iter().zip(cases) {
        let want = if path.contains("/point") || path.contains("/backpack") {
            "POST"
        } else {
            "GET"
        };
        assert_eq!(recorded.method, want, "{path}");
        assert_eq!(&recorded.path, upstream_path, "{path}");
        let body = String::from_utf8_lossy(&recorded.body);
        for fragment in *fragments {
            assert!(
                recorded.query.contains(fragment) || body.contains(fragment),
                "{path}: upstream query {} body {body} must contain {fragment}",
                recorded.query
            );
        }
        // Caller query is never passed through verbatim: the shared
        // reading724 bag rides along instead.
        assert!(recorded.query.contains("aid=1967"), "{path}");
    }
    upstream.shutdown();
}

#[tokio::test]
async fn out_of_bounds_params_are_rejected_locally() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("interact-bounds");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    for (path, query) in [
        ("/api/v1/interact-novels", "offset=-1"),
        ("/api/v1/interact-novels", "count=0"),
        ("/api/v1/interact-novels", "count=51"),
        ("/api/v1/interact-novels", "offset=abc"),
        ("/api/v1/interact-novels/conf", "book_id=12x"),
        ("/api/v1/interact-novels/multi-info", ""),
        ("/api/v1/interact-novels/multi-info", "book_ids=1,x"),
        ("/api/v1/series/abc/interactive", ""),
        ("/api/v1/series/789/interactive/point", "point_id=-1"),
        ("/api/v1/videos/abc/recommend-book", ""),
        ("/api/v1/books/123/related-video", "count=999"),
        ("/api/v1/videos/continue-watch-ab", "last_tab_type=-1"),
    ] {
        let resp = dispatch(&server, &req("GET", path, query, false)).await;
        assert_eq!(resp.status, 400, "GET {path}?{query}");
    }
    // 21 distinct ids exceed the multi-info bound.
    let many = (1..=21)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let resp = dispatch(
        &server,
        &req(
            "GET",
            "/api/v1/interact-novels/multi-info",
            &format!("book_ids={many}"),
            false,
        ),
    )
    .await;
    assert_eq!(resp.status, 400);

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert!(requests.is_empty(), "no upstream call for bad input");
    upstream.shutdown();
}

#[tokio::test]
async fn interactive_writes_are_login_bound_and_post_only() {
    // The shell gates these on --account=write + token and injects the
    // stored cookie; both dispatch lists must name them.
    for path in [
        "/api/v1/series/789/interactive/action",
        "/api/v1/series/789/interactive/progress/reset",
    ] {
        assert!(requires_capability(path), "{path}");
        assert!(accepts_stored_cookie(path), "{path}");
    }
    for path in [
        "/api/v1/interact-novels",
        "/api/v1/series/789/interactive",
        "/api/v1/videos/continue-watch-ab",
    ] {
        assert!(!requires_capability(path), "{path}");
        assert!(!accepts_stored_cookie(path), "{path}");
    }

    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("interact-writes");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    server
        .ctx
        .account_write
        .store(true, std::sync::atomic::Ordering::Relaxed);

    // GET must never turn into an upstream write.
    for path in [
        "/api/v1/series/789/interactive/action",
        "/api/v1/series/789/interactive/progress/reset",
    ] {
        let resp = dispatch(&server, &req("GET", path, "", true)).await;
        assert_eq!(resp.status, 405, "GET {path}");
    }

    let (status, _) = body(
        dispatch(
            &server,
            &req(
                "POST",
                "/api/v1/series/789/interactive/action",
                "action_type=2&point_id=55",
                true,
            ),
        )
        .await,
    )
    .await;
    assert_eq!(status, 200);
    let (status, _) = body(
        dispatch(
            &server,
            &req(
                "POST",
                "/api/v1/series/789/interactive/progress/reset",
                "",
                true,
            ),
        )
        .await,
    )
    .await;
    assert_eq!(status, 200);

    // Out-of-bounds write params are rejected before any upstream call.
    let resp = dispatch(
        &server,
        &req(
            "POST",
            "/api/v1/series/789/interactive/action",
            "action_type=101",
            true,
        ),
    )
    .await;
    assert_eq!(resp.status, 400);

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2, "exactly the two valid writes");
    assert_eq!(requests[0].method, "POST");
    assert_eq!(
        requests[0].path,
        "/reading/bookapi/interactive/series/action/v"
    );
    let action_body: Value = serde_json::from_slice(&requests[0].body).expect("json");
    assert_eq!(action_body["series_id"], json!(789));
    assert_eq!(action_body["interactive_type"], json!(2));
    assert_eq!(action_body["point_id"], json!(55));
    assert_eq!(
        requests[1].path,
        "/reading/bookapi/interactive/series/progress/reset/v"
    );
    for recorded in &requests {
        assert!(
            recorded
                .headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("cookie") && v.contains("sessionid=")),
            "stored cookie must ride the write: {:?}",
            recorded.headers
        );
    }
    upstream.shutdown();
}

#[tokio::test]
async fn unknown_interactive_subroutes_do_not_fall_back_to_series_detail() {
    let dir = TempDir::new("interact-404");
    let server = build_server(&dir, None, &[], &[], &pool_json(5)).await;
    for path in [
        "/api/v1/series/789/interactive/nope",
        "/api/v1/series/789/interactive/progress",
        "/api/v1/interact-novels/nope",
    ] {
        let resp = dispatch(&server, &req("GET", path, "", false)).await;
        assert_eq!(resp.status, 404, "GET {path}");
    }
}
