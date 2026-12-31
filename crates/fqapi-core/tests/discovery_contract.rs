//! P2 #13/#14/#15 分类/榜单/书单/书籍辅助契约（独立维护新增）。
//!
//! 上游路径/参数名来自官方 7.4.7.32 APK dex 注解与 Request 模型
//! 静态抽取（只取接口事实，未运行、未抄代码）；2026-12-26 实测
//! 后坏面已按模型修正。mock 钉住每条本地路由的上游 path 与有界
//! 参数转发；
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
            "category_gender=1&genre_type=0".into(),
            "/reading/bookapi/category/newlist/v",
            vec!["category_gender=1", "genre_type=0"],
        ),
        (
            // documented alias gender -> category_gender; genre_type
            // omitted when the caller does not supply it
            "/api/v1/category/newlist".into(),
            "gender=2".into(),
            "/reading/bookapi/category/newlist/v",
            vec!["category_gender=2"],
        ),
        (
            // documented alias category_tab -> new_category_tab
            "/api/v1/category/cell".into(),
            "category_id=123&category_tab=0".into(),
            "/reading/bookapi/new_category/cell/v",
            vec!["rank_category_id=123", "new_category_tab=0"],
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
            "category_id=123".into(),
            "/reading/bookapi/new_category/cell/v",
            vec!["rank_category_id=123", "req_type=0", "new_category_tab=1"],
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
            "algo_type=101&genre_tab=2".into(),
            "/reading/bookapi/ranklist/random/v",
            vec!["aid=1967"],
        ),
        (
            "/api/v1/rank/sequence".into(),
            "".into(),
            "/reading/bookapi/ranklist/sequence/v",
            vec!["aid=1967"],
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
        ("widget", "/reading/bookapi/widgets/book/"),
        ("related-book", "/reading/bookapi/detail/related_book/v"),
    ] {
        cases.push((
            format!("/api/v1/books/{BOOK}/{tail}"),
            "offset=0&count=20".into(),
            upstream,
            vec!["book_id=7052671314246503454"],
        ));
    }
    cases.push((
        format!("/api/v1/books/{BOOK}/good-comments"),
        "offset=0&count=20&session_id=42".into(),
        "/reading/bookapi/good_comment/book/",
        vec!["limit=20", "session_id=42"],
    ));
    cases.push((
        format!("/api/v1/books/{BOOK}/strategy"),
        "".into(),
        "/reading/reader/strategy/v",
        vec!["book_id=7052671314246503454", "cdid="],
    ));
    cases.push((
        format!("/api/v1/books/{BOOK}/name"),
        "".into(),
        "/reading/bookapi/bookname/v",
        vec!["book_info_list", "7052671314246503454"],
    ));
    cases
}

#[tokio::test]
async fn discovery_reads_forward_to_pinned_upstream_paths() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("discovery-reads");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let cases = read_cases();
    assert_eq!(cases.len(), 22);
    for (path, query, _, _) in &cases {
        let resp = dispatch(&server, &get(path, query)).await;
        assert_eq!(resp.status, 200, "{path}");
    }
    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), cases.len(), "one upstream call per route");
    for (call, (path, _, upstream_path, frags)) in calls.iter().zip(&cases) {
        let want_method = if path.ends_with("/name") {
            "POST"
        } else {
            "GET"
        };
        assert_eq!(call.method, want_method, "{path}");
        assert_eq!(&call.path, upstream_path, "{path}");
        let body = String::from_utf8_lossy(&call.body);
        for frag in frags {
            assert!(
                call.query.contains(frag) || body.contains(frag),
                "{path} query {} body {body} lacks {frag}",
                call.query
            );
        }
        if path.ends_with("/good-comments") {
            assert!(
                !call.query.contains("book_id="),
                "good_comment model has no book_id: {}",
                call.query
            );
        }
        if path.ends_with("/newlist") && call.query.contains("category_gender=2") {
            assert!(
                !call.query.contains("genre_type="),
                "unset genre_type must be omitted: {}",
                call.query
            );
        }
        if path.ends_with("/strategy") {
            // Cronet list headers (novel_detail set), and no
            // klink_egdi: chapters/infos proved it omissible live.
            assert!(
                call.header("user-agent")
                    .is_some_and(|ua| ua.contains("Cronet/TTNetVersion")),
                "{path} user-agent {:?}",
                call.header("user-agent")
            );
            assert_eq!(call.header("x-ss-dp"), Some("1967"), "{path}");
            assert!(
                !call.query.contains("klink_egdi"),
                "klink_egdi must stay omitted: {}",
                call.query
            );
        }
        if path.contains("/rank/") {
            assert!(
                !call.query.contains("algo_type="),
                "ranklist models are empty: {}",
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
        ("/api/v1/books/0/strategy", ""),
        ("/api/v1/books/abc/strategy", ""),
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
        assert!(body.get("cookie").is_none(), "cookie never in body");
        assert!(body.get("booklist_id").is_none(), "model field names only");
    }
    let add: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(add["booklist_ids"], json!([7]));
    assert_eq!(add["book_list"][0]["book_id"], json!(BOOK));
    let info: Value = serde_json::from_slice(&calls[1].body).expect("json");
    assert_eq!(info["list_id"], json!(7));
    assert_eq!(info["req_type"], json!(1));
    let relation: Value = serde_json::from_slice(&calls[2].body).expect("json");
    assert_eq!(relation["target_list_id"], json!(7));
    assert_eq!(relation["req_type"], json!(1));
    upstream.shutdown();
}
