//! P2 #16 漫画增强 + #17 听书/TTS 契约（独立维护新增，mock 上游）。
//!
//! 上游路径事实来自 fanqie.apk 7.4.7.32 静态逆向报告（2026-12-26），
//! 参数配方未真实探测验证；本测试只钉住本地路由 → 上游路径/白名单
//! 参数的映射与有界校验（超界 400 不打上游），不证明上游会接受。

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

fn request(path: &str, query: &str) -> Request {
    Request {
        method: "GET".to_string(),
        path: path.to_string(),
        query: query.to_string(),
        body: Vec::new(),
        headers: Vec::new(),
    }
}

/// (本地路径, query, 期望上游路径, 期望上游 query 子串)
const CASES: &[(&str, &str, &str, &[&str])] = &[
    (
        "/api/v1/manga/books/123/detail",
        "",
        "/reading/comic_tab/comic_detail/",
        &["book_id=123"],
    ),
    (
        "/api/v1/manga/conf",
        "book_id=123",
        "/reading/reader/comic/conf/",
        &["book_id=123"],
    ),
    (
        "/api/v1/manga/multi-full-image",
        "item_ids=11,22&book_id=123",
        "/reading/reader/multi_full_image/",
        &["item_ids=11%2C22", "book_id=123"],
    ),
    (
        "/api/v1/manga/recommend",
        "book_id=123&offset=5&count=10",
        "/reading/reader/book/recommend_comic/",
        &["book_id=123", "offset=5", "count=10"],
    ),
    (
        "/api/v1/audio/batch-play",
        "book_id=123&item_ids=11,22&tone_id=7",
        "/reading/bookapi/audio/batch_play/",
        &["book_id=123", "item_ids=11%2C22", "tone_id=7"],
    ),
    (
        "/api/v1/audio/playurl",
        "book_id=123&item_id=11",
        "/reading/bookapi/audio/playurl/",
        &["book_id=123", "item_id=11", "tone_id=0"],
    ),
    (
        "/api/v1/audio/ttsinfo",
        "book_id=123&item_id=11",
        "/reading/reader/ttsinfo/",
        &["book_id=123", "item_id=11"],
    ),
    (
        "/api/v1/audio/streamtts/item",
        "item_id=11&book_id=123",
        "/reading/media/streamtts/item/",
        &["item_id=11", "book_id=123", "tone_id=0"],
    ),
    (
        "/api/v1/audio/streamtts/template",
        "tone_id=7",
        "/reading/media/streamtts/template/",
        &["tone_id=7"],
    ),
    (
        "/api/v1/reader/font",
        "font_id=3",
        "/reading/reader/font/get/",
        &["font_id=3"],
    ),
    (
        "/api/v1/reader/font/types",
        "",
        "/reading/reader/font/get_font_types/",
        &[],
    ),
];

#[tokio::test]
async fn media_extra_routes_map_to_upstream_paths() {
    let upstream =
        MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {"ok": true}}))).await;
    let dir = TempDir::new("media-extra");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    for (path, query, _, _) in CASES {
        let resp = dispatch(&server, &request(path, query)).await;
        assert_eq!(resp.status, 200, "{path}");
        let bytes = resp.into_bytes().await.expect("body");
        let value: Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(value["code"], json!(0), "{path}");
    }

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), CASES.len(), "one upstream call per route");
    for (req, (path, _, upstream_path, needles)) in requests.iter().zip(CASES) {
        assert_eq!(req.method, "GET", "{path}");
        assert_eq!(&req.path, upstream_path, "{path}");
        for needle in *needles {
            assert!(
                req.query.contains(needle),
                "{path}: upstream query must carry {needle}: {}",
                req.query
            );
        }
        // reading724 参数袋在场（与既有听书面同款）。
        assert!(req.query.contains("aid=1967"), "{path}: {}", req.query);
    }
    upstream.shutdown();
}

#[tokio::test]
async fn media_extra_rejects_out_of_bounds_without_upstream() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("media-extra-400");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let over_limit = (1..=21)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let bad: Vec<(&str, String)> = vec![
        ("/api/v1/manga/books/abc/detail", String::new()),
        ("/api/v1/manga/conf", "book_id=12a".to_string()),
        ("/api/v1/manga/multi-full-image", String::new()),
        (
            "/api/v1/manga/multi-full-image",
            format!("item_ids={over_limit}"),
        ),
        (
            "/api/v1/manga/recommend",
            "book_id=123&count=51".to_string(),
        ),
        (
            "/api/v1/manga/recommend",
            "book_id=123&offset=-1".to_string(),
        ),
        ("/api/v1/audio/batch-play", "item_ids=11".to_string()),
        (
            "/api/v1/audio/batch-play",
            format!("book_id=123&item_ids={over_limit}"),
        ),
        ("/api/v1/audio/playurl", "book_id=123".to_string()),
        (
            "/api/v1/audio/playurl",
            "book_id=123&item_id=11&tone_id=x".to_string(),
        ),
        ("/api/v1/audio/ttsinfo", String::new()),
        ("/api/v1/audio/streamtts/item", "book_id=123".to_string()),
        ("/api/v1/audio/streamtts/template", "tone_id=-1".to_string()),
        ("/api/v1/reader/font", "font_id=abc".to_string()),
    ];
    for (path, query) in &bad {
        let resp = dispatch(&server, &request(path, query)).await;
        assert_eq!(resp.status, 400, "{path}?{query}");
    }

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert!(requests.is_empty(), "400s must not reach upstream");
    upstream.shutdown();
}

#[tokio::test]
async fn media_extra_batch_ids_dedupe_and_unknown_params_not_forwarded() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("media-extra-dedupe");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(
        &server,
        &request(
            "/api/v1/audio/batch-play",
            "book_id=123&item_ids=11,11,22&evil=1",
        ),
    )
    .await;
    assert_eq!(resp.status, 200);

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].query.contains("item_ids=11%2C22"),
        "{}",
        requests[0].query
    );
    assert!(
        !requests[0].query.contains("evil"),
        "caller params are whitelisted: {}",
        requests[0].query
    );
    upstream.shutdown();
}
