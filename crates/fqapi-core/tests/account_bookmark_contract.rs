//! 账号书签/划线/笔记 + 划线历史契约（独立维护新增）。
//!
//! 配方证据：官方 com.dragon.read 7.4.7.32 APK 静态分析（dex 路径
//! 字符串 + 请求模型字段/@SerializedName，2026-12-26）。mock 上游
//! 钉住每条路由的 method/path/query/body；只读面默认开启，写面
//! `--account=write` 关时 403 且不发上游请求；参数超界本地 400。
//! 测试 cookie 是假值；真实账号从未在本项目验证过这组路由。

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const FAKE_COOKIE: &str = "sessionid=fake-session; passport_csrf_token=<redacted>";
const BOOK: &str = "7052671314246503454";
const ITEM: &str = "7053115354226098719";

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
async fn reads_work_by_default_and_writes_are_403_until_enabled() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("account-bookmark-gate");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    for (path, body) in [
        (
            "/api/v1/account/fanqie/bookmarks/list",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/personal-list",
            json!({"cookie": FAKE_COOKIE}),
        ),
        (
            "/api/v1/account/fanqie/excerpts/history",
            json!({"cookie": FAKE_COOKIE}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 200, "{path} read must work in read mode");
    }
    for path in [
        "/api/v1/account/fanqie/bookmarks/add",
        "/api/v1/account/fanqie/bookmarks/delete",
        "/api/v1/account/fanqie/bookmarks/delete-book",
        "/api/v1/account/fanqie/bookmarks/sync",
    ] {
        let resp = dispatch(
            &server,
            &post(path, json!({"cookie": FAKE_COOKIE, "bookmark_ids": ["1"]})),
        )
        .await;
        assert_eq!(resp.status, 403, "{path} must be 403 when write is off");
    }
    assert_eq!(
        upstream_calls(&upstream).len(),
        3,
        "only the reads went out"
    );
    upstream.shutdown();
}

#[tokio::test]
async fn read_recipes_pin_upstream_paths_and_query_fields() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("account-bookmark-reads");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/bookmarks/list",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "limit": 20, "offset": 40, "next_id": 99}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/bookmarks/personal-list",
            json!({"cookie": FAKE_COOKIE, "offset": 20}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let resp = dispatch(
        &server,
        &post(
            "/api/v1/account/fanqie/excerpts/history",
            json!({"cookie": FAKE_COOKIE}),
        ),
    )
    .await;
    assert_eq!(resp.status, 200);

    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].method, "GET");
    assert_eq!(calls[0].path, "/reading/reader/bookmark/list/");
    for needle in [
        format!("book_id={BOOK}"),
        "limit=20".into(),
        "offset=40".into(),
        "next_id=99".into(),
        "aid=1967".into(),
    ] {
        assert!(calls[0].query.contains(&needle), "list query: {needle}");
    }
    assert_eq!(calls[0].header("cookie"), Some(FAKE_COOKIE));
    assert!(calls[0].body.is_empty(), "GET read carries no body");

    assert_eq!(calls[1].method, "GET");
    assert_eq!(calls[1].path, "/reading/reader/bookmark/personal_list/");
    assert!(calls[1].query.contains("offset=20"));
    assert!(calls[1].query.contains("limit=20"), "APK caller limit");

    assert_eq!(calls[2].method, "GET");
    assert_eq!(calls[2].path, "/reading/bookapi/excerpt/history/v:version/");
    assert!(
        !calls[2].query.contains("offset=") && !calls[2].query.contains("limit="),
        "history request model has zero fields; no invented pagination"
    );
    upstream.shutdown();
}

#[tokio::test]
async fn write_recipes_pin_upstream_bodies() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("account-bookmark-writes");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    server.ctx.account_write.store(true, Ordering::Relaxed);

    let entry = json!({
        "book_id": BOOK, "item_id": ITEM,
        "bookmark_type": 1, "bookmark_form_type": 2, "line_type": 1,
        "para_content": "一段原文",
        "line_pos": {"start_para_index": 3, "end_para_index": 3,
                     "start_word_pos": 0, "end_word_pos": 4}
    });
    for (path, body) in [
        (
            "/api/v1/account/fanqie/bookmarks/add",
            json!({"cookie": FAKE_COOKIE, "bookmark_data": [entry.clone()]}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/delete",
            json!({"cookie": FAKE_COOKIE, "bookmark_ids": ["11", "22"]}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/delete-book",
            json!({"cookie": FAKE_COOKIE, "book_ids": [BOOK]}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/sync",
            json!({"cookie": FAKE_COOKIE, "add_bookmark_data": [entry], "del_bookmark_ids": ["33"]}),
        ),
    ] {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 200, "{path}");
    }

    let calls = upstream_calls(&upstream);
    assert_eq!(calls.len(), 4);
    let paths: Vec<&str> = calls.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "/reading/reader/bookmark/add/",
            "/reading/reader/bookmark/del/",
            "/reading/reader/bookmark/del_book/",
            "/reading/reader/bookmark/sync/",
        ]
    );
    assert!(calls.iter().all(|c| c.method == "POST"));
    assert!(calls.iter().all(|c| c.query.contains("aid=1967")));

    let body: Value = serde_json::from_slice(&calls[0].body).expect("json");
    let sent = &body["bookmark_data"][0];
    assert_eq!(sent["book_id"], json!(BOOK));
    assert_eq!(sent["item_id"], json!(ITEM));
    assert_eq!(sent["bookmark_form_type"], json!(2));
    assert_eq!(sent["line_type"], json!(1));
    assert_eq!(sent["line_pos"]["start_para_index"], json!(3));
    assert!(
        sent["modify_time"].as_u64().unwrap() > 0,
        "server timestamp"
    );
    assert!(sent.get("item_info").is_none());
    // position_info_v2 is derived from line_pos (upstream requires it).
    assert_eq!(sent["position_info_v2"]["start_container_index"], json!(3));
    assert_eq!(
        sent["position_info_v2"]["order_info_v2"]["start_element_order"],
        json!(4)
    );

    let body: Value = serde_json::from_slice(&calls[1].body).expect("json");
    assert_eq!(body["bookmark_ids"], json!([11, 22]), "List<Long> numbers");
    let body: Value = serde_json::from_slice(&calls[2].body).expect("json");
    assert_eq!(body["book_ids"][0].as_i64().unwrap().to_string(), BOOK);
    let body: Value = serde_json::from_slice(&calls[3].body).expect("json");
    assert_eq!(body["add_bookmark_data"].as_array().unwrap().len(), 1);
    assert_eq!(body["del_bookmark_ids"], json!([33]));
    upstream.shutdown();
}

#[tokio::test]
async fn out_of_bounds_parameters_are_rejected_locally() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0}))).await;
    let dir = TempDir::new("account-bookmark-bounds");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    server.ctx.account_write.store(true, Ordering::Relaxed);

    let entry = |patch: Value| {
        let mut e = json!({"book_id": BOOK, "item_id": ITEM});
        e.as_object_mut().unwrap().extend(
            patch
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone())),
        );
        json!({"cookie": FAKE_COOKIE, "bookmark_data": [e]})
    };
    let cases: Vec<(&str, Value)> = vec![
        // limit/offset bounds and id shape on reads
        (
            "/api/v1/account/fanqie/bookmarks/list",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "limit": 0}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/list",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "limit": 101}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/list",
            json!({"cookie": FAKE_COOKIE, "book_id": "x"}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/personal-list",
            json!({"cookie": FAKE_COOKIE, "offset": 100001}),
        ),
        // history takes no pagination fields at all
        (
            "/api/v1/account/fanqie/excerpts/history",
            json!({"cookie": FAKE_COOKIE, "offset": 20}),
        ),
        // para_content/line_pos are required upstream (101013 without)
        ("/api/v1/account/fanqie/bookmarks/add", entry(json!({}))),
        // enum ranges from the APK models
        (
            "/api/v1/account/fanqie/bookmarks/add",
            entry(json!({"bookmark_type": 4})),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/add",
            entry(json!({"bookmark_form_type": 0})),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/add",
            entry(json!({"line_type": 3})),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/add",
            entry(json!({"notes": "x".repeat(501)})),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/add",
            entry(json!({"line_pos": {"start_para_index": 5, "end_para_index": 4}})),
        ),
        // nested server-echo structures are not accepted
        (
            "/api/v1/account/fanqie/bookmarks/add",
            entry(json!({"item_info": {}})),
        ),
        // id lists: empty / non-numeric / oversized
        (
            "/api/v1/account/fanqie/bookmarks/delete",
            json!({"cookie": FAKE_COOKIE, "bookmark_ids": []}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/delete",
            json!({"cookie": FAKE_COOKIE, "bookmark_ids": ["1x"]}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/delete-book",
            json!({"cookie": FAKE_COOKIE, "book_ids": vec!["1"; 101]}),
        ),
        // sync needs at least one side
        (
            "/api/v1/account/fanqie/bookmarks/sync",
            json!({"cookie": FAKE_COOKIE}),
        ),
        // fields belonging to another action are rejected, not ignored
        (
            "/api/v1/account/fanqie/bookmarks/list",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK, "bookmark_ids": ["1"]}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/personal-list",
            json!({"cookie": FAKE_COOKIE, "book_id": BOOK}),
        ),
        (
            "/api/v1/account/fanqie/excerpts/history",
            json!({"cookie": FAKE_COOKIE, "bookmark_data": []}),
        ),
        (
            "/api/v1/account/fanqie/bookmarks/delete",
            json!({"cookie": FAKE_COOKIE, "bookmark_ids": ["1"], "limit": 20}),
        ),
        // far-future modify_time is a fabrication, not a sync stamp
        (
            "/api/v1/account/fanqie/bookmarks/add",
            entry(json!({"modify_time": 8_640_000_000_000_000u64})),
        ),
        // no session in cookie
        (
            "/api/v1/account/fanqie/bookmarks/list",
            json!({"cookie": "foo=bar", "book_id": BOOK}),
        ),
    ];
    for (path, body) in cases {
        let resp = dispatch(&server, &post(path, body)).await;
        assert_eq!(resp.status, 400, "{path} must reject locally");
    }
    assert!(
        upstream_calls(&upstream).is_empty(),
        "rejected input never reaches upstream"
    );
    upstream.shutdown();
}
