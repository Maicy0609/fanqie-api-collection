//! 阅读器工具契约（P2 #18，独立维护新增）。
//!
//! 只读三面（词典/书卡/高亮）走公开路由 + 设备签名；写四面
//! （correction/typo/unlock/read-end）走账号域，默认关 403、
//! `--account=write` 才放行。上游路径/方法/字段来自 fanqie.apk
//! 7.4.7.32 dex 注解与 Request 模型（2026-12-26 实测后修正）；
//! mock 验证，未用真实 Cookie（测试 cookie 为假值）。

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const FAKE_COOKIE: &str = "sessionid=fake-session; passport_csrf_token=<redacted>";
const BOOK: &str = "7052671314246503454";
const ITEM: &str = "7052671314246503455";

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

#[tokio::test]
async fn dictionary_bookcard_highlight_pin_upstream_paths() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("reader-tools-read");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(
        &server,
        &get(
            "/api/v1/reader/dictionary",
            &format!("word=%E4%BF%AE%E4%BB%99&book_id={BOOK}"),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let resp = dispatch(
        &server,
        &get(
            "/api/v1/reader/bookcard",
            &format!("book_id={BOOK}&item_id={ITEM}&word=%E4%BF%AE%E4%BB%99"),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let resp = dispatch(
        &server,
        &get(
            "/api/v1/reader/highlight",
            &format!("book_id={BOOK}&item_id={ITEM}"),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);

    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 3, "exactly three upstream calls");

    assert_eq!(calls[0].method, "GET");
    assert_eq!(
        calls[0].path,
        "/reading/reader/annotation/query_dictionary/v:version/"
    );
    assert!(
        calls[0].query.contains("query_word=%E4%BF%AE%E4%BB%99")
            || calls[0].query.contains("query_word=修仙"),
        "dictionary query must carry query_word: {}",
        calls[0].query
    );
    assert!(calls[0].query.contains("query_type=0"));
    assert!(calls[0].query.contains(&format!("book_id={BOOK}")));

    assert_eq!(calls[1].method, "POST");
    assert_eq!(
        calls[1].path,
        "/reading/reader/annotation/get_bookcard/v:version/"
    );
    let body: Value = serde_json::from_slice(&calls[1].body).expect("bookcard json body");
    assert_eq!(body["book_id"], json!(7052671314246503454i64));
    assert_eq!(body["item_id"], json!(7052671314246503455i64));
    assert_eq!(body["reference_book_name"], json!("修仙"));

    assert_eq!(calls[2].method, "GET");
    assert_eq!(calls[2].path, "/reading/reader/book/highlight/v:version/");
    assert!(calls[2].query.contains(&format!("book_id={BOOK}")));
    assert!(calls[2].query.contains(&format!("item_id={ITEM}")));

    upstream.shutdown();
}

#[tokio::test]
async fn read_surfaces_reject_out_of_bounds_locally() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("reader-tools-read-400");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    for (path, query) in [
        ("/api/v1/reader/dictionary", ""),
        ("/api/v1/reader/dictionary", "word=x&book_id=abc"),
        ("/api/v1/reader/dictionary", "word=x&query_type=9"),
        ("/api/v1/reader/bookcard", ""),
        ("/api/v1/reader/bookcard", "book_id=12345678901234567890"),
        ("/api/v1/reader/highlight", "item_id=1"),
        ("/api/v1/reader/highlight", "book_id=-1"),
    ] {
        let resp = dispatch(&server, &get(path, query)).await;
        assert_eq!(resp.status, 400, "{path}?{query} must be 400");
    }
    let long_word = "词".repeat(65);
    let resp = dispatch(
        &server,
        &get("/api/v1/reader/dictionary", &format!("word={long_word}")),
    )
    .await;
    assert_eq!(resp.status, 400, "over-long word must be 400");

    let calls = upstream_calls(&upstream);
    assert!(
        calls.is_empty(),
        "out-of-bounds input must never reach upstream: {:?}",
        calls.iter().map(|c| &c.path).collect::<Vec<_>>()
    );
    upstream.shutdown();
}

#[tokio::test]
async fn write_surfaces_disabled_by_default_without_upstream_call() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("reader-tools-write-off");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    for path in [
        "/api/v1/account/fanqie/reader/correction",
        "/api/v1/account/fanqie/reader/typo",
        "/api/v1/account/fanqie/reader/unlock",
        "/api/v1/account/fanqie/reader/read-end",
    ] {
        let resp = dispatch(
            &server,
            &post(
                path,
                json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM, "text": "错别字"}),
            ),
        )
        .await;
        assert_eq!(resp.status, 403, "{path} must be 403 when disabled");
    }
    assert!(upstream_calls(&upstream).is_empty(), "no upstream call");
    upstream.shutdown();
}

#[tokio::test]
async fn write_surfaces_pin_upstream_paths_and_cookie() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("reader-tools-write");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    server.ctx.account_write.store(true, Ordering::Relaxed);

    for (path, body) in [
        (
            "/api/v1/account/fanqie/reader/correction",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM,
                   "text": "此处应为「的」", "para_index": 3}),
        ),
        (
            "/api/v1/account/fanqie/reader/typo",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM, "text": "错别字"}),
        ),
        (
            "/api/v1/account/fanqie/reader/unlock",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM}),
        ),
        (
            "/api/v1/account/fanqie/reader/read-end",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM, "duration": 60}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 200, "{path}");
        let bytes = resp.into_bytes().await.expect("body");
        let value: Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(value["upstream_status"], json!(200), "{path}");
        assert_eq!(value["payload"]["code"], json!(0), "{path}");
    }

    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 4, "exactly four upstream calls");
    let expected_paths = [
        "/reading/reader/book/chapter/correction/v:version/",
        "/reading/reader/feedback/typo/",
        "/reading/bookapi/item/content/unlock/v:version/",
        "/reading/bookapi/permission/read_end/v:version/",
    ];
    for (call, expected) in calls.iter().zip(expected_paths) {
        assert_eq!(call.method, "POST", "{expected}");
        assert_eq!(call.path, expected);
        assert_eq!(
            call.header("cookie"),
            Some(FAKE_COOKIE),
            "cookie forwarded once for {expected}"
        );
        let body: Value = serde_json::from_slice(&call.body).expect("json body");
        let ids = if expected.contains("typo") {
            &body["feedback_data"]
        } else {
            &body
        };
        assert_eq!(ids["book_id"], json!(7052671314246503454i64), "{expected}");
        assert_eq!(ids["item_id"], json!(7052671314246503455i64), "{expected}");
    }
    let correction: Value = serde_json::from_slice(&calls[0].body).expect("json");
    assert_eq!(correction["correct_info"], json!("此处应为「的」"));
    assert_eq!(
        correction["written_report_data"]["paragraph_index"],
        json!(3)
    );
    let typo: Value = serde_json::from_slice(&calls[1].body).expect("json");
    assert_eq!(
        typo["feedback_data"]["written_report_data"]["correct_words"],
        json!("错别字")
    );
    let read_end: Value = serde_json::from_slice(&calls[3].body).expect("json");
    assert_eq!(read_end["duration"], json!(60));
    let unlock: Value = serde_json::from_slice(&calls[2].body).expect("json");
    assert!(unlock.get("text").is_none(), "unlock carries no text");

    upstream.shutdown();
}

#[tokio::test]
async fn write_surfaces_reject_out_of_bounds_locally() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("reader-tools-write-400");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    server.ctx.account_write.store(true, Ordering::Relaxed);

    let long_text = "错".repeat(501);
    for (path, body) in [
        (
            "/api/v1/account/fanqie/reader/correction",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM}),
        ),
        (
            "/api/v1/account/fanqie/reader/typo",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM, "text": long_text}),
        ),
        (
            "/api/v1/account/fanqie/reader/typo",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM,
                   "text": "x", "para_index": 100001}),
        ),
        (
            "/api/v1/account/fanqie/reader/unlock",
            json!({"cookie": FAKE_COOKIE, "book_id": "abc", "item_id": ITEM}),
        ),
        (
            "/api/v1/account/fanqie/reader/unlock",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM, "text": "x"}),
        ),
        (
            "/api/v1/account/fanqie/reader/read-end",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
        (
            "/api/v1/account/fanqie/reader/read-end",
            json!({"cookie": "no-session-here", "book_id": BOOK, "item_id": ITEM}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 400, "{path} out-of-bounds must be 400");
        assert!(
            upstream_calls(&upstream).is_empty(),
            "{path} rejection must not reach upstream: {:?}",
            upstream_calls(&upstream)
                .iter()
                .map(|c| &c.path)
                .collect::<Vec<_>>()
        );
    }

    // Unknown fields are refused by the account request struct.
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/reader/unlock",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "item_id": ITEM, "bogus": 1}),
        ),
    )
    .await;
    assert_eq!(resp.status, 400, "unknown field must be 400");

    let calls = upstream_calls(&upstream);
    assert!(
        calls.is_empty(),
        "out-of-bounds input must never reach upstream: {:?}",
        calls.iter().map(|c| &c.path).collect::<Vec<_>>()
    );
    upstream.shutdown();
}
