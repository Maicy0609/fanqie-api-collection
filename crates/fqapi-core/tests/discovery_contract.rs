//! P2 #13/#14/#15 分类/榜单/书单/书籍辅助契约（独立维护新增）。
//!
//! 上游路径来自官方 7.4.7.32 APK dex 字符串静态抽取（只取接口事实，
//! 未运行、未抄代码）；参数名按既有同类 handler 类推，未真实探测、
//! 未用 Cookie。mock 钉住每条本地路由的上游 path 与有界参数转发；
//! 超界本地 400 且不打上游。书单三条写面随 `--account=write` 门控
//! （默认关 403），测试 cookie 是假值。

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const BOOK: &str = "7052671314246503454";
const FAKE_COOKIE: &str = "sessionid=fake-session; passport_csrf_token=fake-csrf";

fn get(path: &str, query: &str) -> Request {
    Request {
        method: "GET".to_string(),
        path: path.to_string(),
        query: query.to_string(),
        body: Vec::new(),
        headers: Vec::new(),
    }
}

fn post(path: &str, body: Value) -> Request {
    Request {
        method: "POST".to_string(),
        path: path.to_string(),
        query: String::new(),
        body: serde_json::to_vec(&body).expect("json body"),
        headers: Vec::new(),
    }
}

fn upstream_calls(upstream: &MockUpstream) -> Vec<common::Recorded> {
    upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect()
}

/// (local path, query, upstream path, query fragments that must appear)
fn read_cases() -> Vec<(String, String, &'static str, Vec<&'static str>)> {
    let cat_q = "category_id=123&gender=1&category_tab=1&offset=5&count=10".to_string();
    let cat_frags = vec!["category_id=123", "gender=1", "offset=5", "count=10"];
    let mut cases: Vec<(String, String, &'static str, Vec<&'static str>)> = vec![
        (
            "/api/v1/category/list".into(),
            cat_q.clone(),
            "/reading/bookapi/category/list/v",
            cat_frags.clone(),
        ),
        (
            "/api/v1/category/newbooklist".into(),
            cat_q.clone(),
            "/reading/bookapi/category/newbooklist/v",
            cat_frags.clone(),
        ),
        (
            "/api/v1/category/newlist".into(),
            cat_q.clone(),
            "/reading/bookapi/category/newlist/v",
            cat_frags.clone(),
        ),
        (
            "/api/v1/category/daily-ranklist".into(),
            cat_q.clone(),
            "/reading/bookapi/category_daily_ranklist/v",
            cat_frags.clone(),
        ),
        (
            "/api/v1/category/landing".into(),
            cat_q.clone(),
            "/reading/bookapi/new_category/landing/v",
            cat_frags.clone(),
        ),
        (
            "/api/v1/category/cell".into(),
            cat_q.clone(),
            "/reading/bookapi/new_category/cell/v",
            cat_frags.clone(),
        ),
        (
            "/api/v1/category/video-info".into(),
            cat_q.clone(),
            "/reading/bookapi/new_category/video/info/v",
            cat_frags.clone(),
        ),
        (
            "/api/v1/category/booklist".into(),
            cat_q.clone(),
            "/reading/bookapi/category/booklist/v",
            cat_frags,
        ),
        (
            "/api/v1/rank/random".into(),
            "algo_type=101&genre_tab=2&offset=0&count=20".into(),
            "/reading/bookapi/ranklist/random/v",
            vec!["algo_type=101", "genre_tab=2"],
        ),
        (
            "/api/v1/rank/sequence".into(),
            "algo_type=101&genre_tab=2".into(),
            "/reading/bookapi/ranklist/sequence/v",
            vec!["algo_type=101", "genre_tab=2"],
        ),
        (
            "/api/v1/booklists/987654321".into(),
            "offset=0&count=20".into(),
            "/reading/ugc/booklist/get/v",
            vec!["booklist_id=987654321"],
        ),
    ];
    for (tail, upstream) in [
        ("rank", "/reading/bookapi/detail/rank/v"),
        ("update-info", "/reading/bookapi/book_update/query/v"),
        ("extra", "/reading/bookapi/book_extra/v"),
        ("last-page", "/reading/bookapi/last_page/detail/"),
        ("good-comments", "/reading/bookapi/good_comment/book/"),
        ("widget", "/reading/bookapi/widgets/book/"),
        ("name", "/reading/bookapi/bookname/v"),
        ("related-book", "/reading/bookapi/detail/related_book/v"),
    ] {
        cases.push((
            format!("/api/v1/books/{BOOK}/{tail}"),
            "offset=0&count=20".into(),
            upstream,
            vec!["book_id=7052671314246503454"],
        ));
    }
    cases
}

#[tokio::test]
async fn discovery_reads_forward_to_pinned_upstream_paths() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("discovery-reads");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let cases = read_cases();
    assert_eq!(cases.len(), 19);
    for (path, query, _, _) in &cases {
        let resp = dispatch(&server, &get(path, query)).await;
        assert_eq!(resp.status, 200, "{path}");
    }
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), cases.len(), "one upstream call per route");
    for (call, (path, _, upstream_path, frags)) in calls.iter().zip(&cases) {
        assert_eq!(call.method, "GET", "{path}");
        assert_eq!(&call.path, upstream_path, "{path}");
        for frag in frags {
            assert!(
                call.query.contains(frag),
                "{path} query {} lacks {frag}",
                call.query
            );
        }
    }
    upstream.shutdown();
}

#[tokio::test]
async fn discovery_reads_reject_out_of_bounds_locally() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("discovery-bounds");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    for (path, query) in [
        ("/api/v1/category/list", "count=101"),
        ("/api/v1/category/list", "offset=-1"),
        ("/api/v1/category/list", "gender=9"),
        ("/api/v1/category/list", "category_id=abc"),
        ("/api/v1/category/landing", ""), // category_id required
        ("/api/v1/category/cell", "offset=0"),
        ("/api/v1/rank/random", "algo_type=99999"),
        ("/api/v1/booklists/notanid", ""),
        ("/api/v1/books/0/extra", ""),
        ("/api/v1/books/abc/name", ""),
    ] {
        let resp = dispatch(&server, &get(path, query)).await;
        assert_eq!(resp.status, 400, "{path}?{query}");
    }
    // Unknown category tail 404s instead of answering the front page.
    let resp = dispatch(&server, &get("/api/v1/category/nope", "")).await;
    assert_eq!(resp.status, 404);
    assert!(upstream_calls(&upstream).is_empty(), "no upstream call");
    upstream.shutdown();
}

#[tokio::test]
async fn booklist_writes_are_gated_and_bounded() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("discovery-booklist-write");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    // Default off: 403, nothing forwarded.
    for path in [
        "/api/v1/account/fanqie/booklist/add",
        "/api/v1/account/fanqie/booklist/info/update",
        "/api/v1/account/fanqie/booklist/relation/update",
    ] {
        let resp = dispatch(
            &server,
            &post(
                path,
                json!({"cookie": FAKE_COOKIE, "booklist_id": "7", "book_id": BOOK}),
            ),
        )
        .await;
        assert_eq!(resp.status, 403, "{path}");
    }
    assert!(upstream_calls(&upstream).is_empty());

    server.ctx.account_write.store(true, Ordering::Relaxed);
    // Out-of-bounds / incomplete shapes: local 400.
    for (path, body) in [
        (
            "/api/v1/account/fanqie/booklist/add",
            json!({"cookie": FAKE_COOKIE}),
        ),
        (
            "/api/v1/account/fanqie/booklist/info/update",
            json!({"cookie": FAKE_COOKIE, "booklist_id": "7"}),
        ),
        (
            "/api/v1/account/fanqie/booklist/relation/update",
            json!({"cookie": FAKE_COOKIE, "booklist_id": "7", "book_id": BOOK, "relation_type": 99}),
        ),
        (
            "/api/v1/account/fanqie/booklist/add",
            json!({"cookie": FAKE_COOKIE, "title": "x".repeat(65)}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 400, "{path}");
    }
    assert!(upstream_calls(&upstream).is_empty(), "no upstream call");

    // Valid shapes forward once each, cookie in header only.
    for (path, body) in [
        (
            "/api/v1/account/fanqie/booklist/add",
            json!({"cookie": FAKE_COOKIE, "booklist_id": "7", "book_id": BOOK}),
        ),
        (
            "/api/v1/account/fanqie/booklist/info/update",
            json!({"cookie": FAKE_COOKIE, "booklist_id": "7", "title": "我的书单"}),
        ),
        (
            "/api/v1/account/fanqie/booklist/relation/update",
            json!({"cookie": FAKE_COOKIE, "booklist_id": "7", "book_id": BOOK, "relation_type": 1}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 200, "{path}");
    }
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].path, "/reading/bookapi/booklist/add/");
    assert_eq!(calls[1].path, "/reading/bookapi/booklist/info/update/");
    assert_eq!(calls[2].path, "/reading/bookapi/booklist/relation/update/");
    for call in &calls {
        assert_eq!(call.method, "POST");
        assert_eq!(call.header("cookie"), Some(FAKE_COOKIE));
        let body: Value = serde_json::from_slice(&call.body).expect("json body");
        assert_eq!(body["booklist_id"], json!("7"));
        assert!(body.get("cookie").is_none(), "cookie never in body");
    }
    upstream.shutdown();
}
