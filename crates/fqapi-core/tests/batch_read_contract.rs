//! `GET /api/v1/books/batch` + `GET /api/v1/chapters/infos` 路由契约
//! （独立维护新增，冻结基线没有）。
//!
//! 协议事实引 ui70/novel-core 提交 8828951 的静态审计：官方
//! `bookapi/multi-detail/v` 100 本/片、`directory/all_infos/v`
//! 50 章/片，DeviceSigned + reading724 参数袋 + Cronet 头 + cdid。
//! 本实现独立重写：总上限 books 200 / chapters 100（各 ≤2 片、
//! 顺序请求）、参数本地校验、部分片失败保留成功片并标记
//! `partial`。硬编码 `klink_egdi`（值抄自 ui70/novel-core
//! `8828951`，GPL-3.0，Maicy 2026-12-25 批准）只随
//! books/batch 发送；chapters/infos 已实机证明可省、不发送。
//!
//! 2026-12-24/25 Maicy 实机：chapters/infos code=0；books/batch
//! 改单数 `book_id`+c 机+五固定参数、params 三配方、补 klink
//! 后仍空响应（沙箱自测一致），现试注入已保存 Cookie 的
//! 登录态读法（无 Cookie 时保持匿名配方）。本文件只用 mock 上游钉住
//! 本实现的路由、请求形状、上限与合并语义，不证明上游接受。

use fqapi_core::endpoints::router::match_rest_path;
use fqapi_core::endpoints::Params;

fn pairs(values: &[(&str, &str)]) -> Params {
    Params::from_pairs(
        values
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    )
}

#[test]
fn static_segments_win_over_id_segments() {
    let matched = match_rest_path("/api/v1/books/batch", &pairs(&[("ids", "111,222")]))
        .expect("books/batch must match");
    assert_eq!(matched.api, "books_batch");
    assert_eq!(matched.params.get_str("ids"), "111,222");
    // batch 不得被注入为 book_id。
    assert_eq!(matched.params.get_str("book_id"), "");

    let matched = match_rest_path("/api/v1/chapters/infos", &pairs(&[("item_ids", "111,222")]))
        .expect("chapters/infos must match");
    assert_eq!(matched.api, "chapter_infos");
    assert_eq!(matched.params.get_str("item_ids"), "111,222");
    // infos 不得被注入为 item_ids 路径段。
    assert_ne!(matched.params.get_str("item_ids"), "infos");
}

#[test]
fn single_book_and_chapter_routes_are_unaffected() {
    let detail = match_rest_path("/api/v1/books/7143038691944959011", &pairs(&[]))
        .expect("book detail must match");
    assert_eq!(detail.api, "book_detail_legacy");
    assert_eq!(detail.params.get_str("book_id"), "7143038691944959011");

    let directory = match_rest_path("/api/v1/books/7143038691944959011/directory", &pairs(&[]))
        .expect("directory must match");
    assert_eq!(directory.api, "directory");

    let chapter = match_rest_path("/api/v1/chapters/7143038691944959011", &pairs(&[]))
        .expect("chapter must match");
    assert_eq!(chapter.api, "content");
    assert_eq!(chapter.params.get_str("item_ids"), "7143038691944959011");

    let batch =
        match_rest_path("/api/v1/chapters/batch", &pairs(&[])).expect("chapters/batch must match");
    assert_eq!(batch.api, "content");
    assert_eq!(batch.params.get_str("api_type"), "batch");
}

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

async fn get(
    server: &std::sync::Arc<fqapi_core::endpoints::Server>,
    path: &str,
    query: String,
) -> (u16, Value) {
    let resp = dispatch(
        server,
        &Request {
            method: "GET".to_string(),
            path: path.to_string(),
            query,
            body: Vec::new(),
            headers: Vec::new(),
        },
    )
    .await;
    let status = resp.status;
    let bytes = resp.into_bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

fn business_requests(upstream: &MockUpstream) -> Vec<common::Recorded> {
    upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect()
}

#[tokio::test]
async fn books_batch_dedupes_and_sends_klink() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({
            "code": 0,
            "data": [{"book_id": "111"}, {"book_id": "222"}],
        }))
    })
    .await;
    let dir = TempDir::new("books-batch");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let (status, value) = get(&server, "/api/v1/books/batch", "ids=111,222,111".into()).await;
    assert_eq!(status, 200);
    assert_eq!(value["code"], json!(0));
    assert_eq!(value["data"].as_array().map(Vec::len), Some(2));

    let requests = business_requests(&upstream);
    assert_eq!(requests.len(), 1, "exactly one upstream call");
    let req = &requests[0];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/reading/bookapi/multi-detail/v");
    assert!(
        req.query.contains("book_id=111%2C222"),
        "query: {}",
        req.query
    );
    assert!(req.query.contains("aid=1967"), "query: {}", req.query);
    for extra in [
        "book_type=0",
        "use_shelf_book_type=0",
        "from=2",
        "get_related_audio_infos=1",
        "need_special_url=false",
    ] {
        assert!(req.query.contains(extra), "missing {extra}: {}", req.query);
    }
    assert!(!req.query.contains("book_ids="), "query: {}", req.query);
    // cdid 必须被设备身份替换，而不是百分号编码的假占位符。
    assert!(req.query.contains("cdid=cdid-"), "query: {}", req.query);
    assert!(!req.query.contains("%7Bcdid%7D"), "query: {}", req.query);
    // books/batch 携带批准抄入的 klink_egdi（值本身不在测试里
    // 复述，只钉住参数存在且非空）。
    let klink = req
        .query
        .split('&')
        .find_map(|pair| pair.strip_prefix("klink_egdi="))
        .expect("books/batch must carry klink_egdi");
    assert!(!klink.is_empty(), "klink_egdi must be non-empty");
    upstream.shutdown();
}

#[tokio::test]
async fn chapter_infos_forwards_item_ids_and_optional_book_id() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({
            "code": 0,
            "data": [{"item_id": "111", "title": "t"}],
        }))
    })
    .await;
    let dir = TempDir::new("chapter-infos");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let (status, value) = get(
        &server,
        "/api/v1/chapters/infos",
        "item_ids=111,222&book_id=999".into(),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(value["data"][0]["title"], json!("t"));

    let requests = business_requests(&upstream);
    assert_eq!(requests.len(), 1);
    let req = &requests[0];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/reading/bookapi/directory/all_infos/v");
    assert!(
        req.query.contains("item_ids=111,222"),
        "query: {}",
        req.query
    );
    assert!(req.query.contains("book_id=999"), "query: {}", req.query);
    // chapters/infos 已实机证明 klink 可省，继续不发送。
    assert!(!req.query.contains("klink_egdi"), "query: {}", req.query);
    upstream.shutdown();
}

#[tokio::test]
async fn over_limit_and_non_numeric_ids_are_rejected_locally() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": []}))).await;
    let dir = TempDir::new("batch-limits");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let over_books: Vec<String> = (1..=201).map(|i| i.to_string()).collect();
    let (status, _) = get(
        &server,
        "/api/v1/books/batch",
        format!("ids={}", over_books.join(",")),
    )
    .await;
    assert_eq!(status, 400, "201 book ids exceed the 200 cap");

    let over_chapters: Vec<String> = (1..=101).map(|i| i.to_string()).collect();
    let (status, _) = get(
        &server,
        "/api/v1/chapters/infos",
        format!("item_ids={}", over_chapters.join(",")),
    )
    .await;
    assert_eq!(status, 400, "101 chapter ids exceed the 100 cap");

    let (status, _) = get(&server, "/api/v1/books/batch", "ids=111,abc".into()).await;
    assert_eq!(status, 400);
    let (status, _) = get(&server, "/api/v1/books/batch", String::new()).await;
    assert_eq!(status, 400);
    let (status, _) = get(
        &server,
        "/api/v1/chapters/infos",
        "item_ids=111&book_id=12a".into(),
    )
    .await;
    assert_eq!(status, 400);

    assert!(
        business_requests(&upstream).is_empty(),
        "rejected requests must not reach upstream"
    );
    upstream.shutdown();
}

#[tokio::test]
async fn books_batch_slices_at_100_and_merges() {
    let upstream = MockUpstream::start(|req| {
        // 每片回一个以该片首 id 标记的条目，验证切片边界与合并顺序。
        let first = req
            .query
            .split('&')
            .find_map(|pair| pair.strip_prefix("book_id="))
            .and_then(|ids| ids.split("%2C").next())
            .unwrap_or("")
            .to_string();
        MockReply::json(json!({"code": 0, "data": [{"book_id": first}]}))
    })
    .await;
    let dir = TempDir::new("books-batch-slice");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let ids: Vec<String> = (1..=101).map(|i| i.to_string()).collect();
    let (status, value) = get(
        &server,
        "/api/v1/books/batch",
        format!("ids={}", ids.join(",")),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(value["data"], json!([{"book_id": "1"}, {"book_id": "101"}]));
    assert!(value.get("partial").is_none());

    let requests = business_requests(&upstream);
    assert_eq!(requests.len(), 2, "101 ids = 100 + 1, two slices");
    upstream.shutdown();
}

#[tokio::test]
async fn chapter_infos_partial_slice_failure_keeps_success() {
    let upstream = MockUpstream::start(|req| {
        // 第二片只有 id=51；让它业务失败，第一片正常。
        if req.query.contains("item_ids=51&") || req.query.ends_with("item_ids=51") {
            MockReply::json(json!({"code": 123, "message": "slice failed", "data": null}))
        } else {
            MockReply::json(json!({"code": 0, "data": [{"item_id": "1"}]}))
        }
    })
    .await;
    let dir = TempDir::new("chapter-infos-partial");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let ids: Vec<String> = (1..=51).map(|i| i.to_string()).collect();
    let (status, value) = get(
        &server,
        "/api/v1/chapters/infos",
        format!("item_ids={}", ids.join(",")),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(value["data"], json!([{"item_id": "1"}]));
    assert_eq!(value["partial"], json!(true));
    assert_eq!(value["failed_slices"][0]["slice"], json!(1));
    assert_eq!(value["failed_slices"][0]["code"], json!(123));
    assert_eq!(business_requests(&upstream).len(), 2);
    upstream.shutdown();
}

#[tokio::test]
async fn books_batch_empty_response_falls_back_to_next_recipe() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let upstream = MockUpstream::start(move |req| {
        if req.path.contains("multi-detail") && counter.fetch_add(1, Ordering::SeqCst) == 0 {
            // 首配方上游空响应（实机 EOF 形状）。
            return MockReply::status(200);
        }
        MockReply::json(json!({"code": 0, "data": [{"book_id": "111"}]}))
    })
    .await;
    let dir = TempDir::new("books-batch-fallback");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let (status, value) = get(&server, "/api/v1/books/batch", "ids=111,222".into()).await;
    assert_eq!(status, 200);
    assert_eq!(value["code"], json!(0));
    let requests = business_requests(&upstream);
    assert_eq!(requests.len(), 2, "empty first recipe, then fallback");
    assert!(requests[0].query.contains("book_id=111%2C222"));
    upstream.shutdown();
}

async fn get_with_headers(
    server: &std::sync::Arc<fqapi_core::endpoints::Server>,
    path: &str,
    query: String,
    headers: Vec<(String, String)>,
) -> (u16, Value) {
    let resp = dispatch(
        server,
        &Request {
            method: "GET".to_string(),
            path: path.to_string(),
            query,
            body: Vec::new(),
            headers,
        },
    )
    .await;
    let status = resp.status;
    let bytes = resp.into_bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

#[tokio::test]
async fn books_batch_injects_stored_cookie_header_only() {
    let upstream =
        MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": [{"book_id": "111"}]})))
            .await;
    let dir = TempDir::new("books-batch-cookie");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    // Shell-injected stored cookie reaches upstream as Cookie header.
    let (status, value) = get_with_headers(
        &server,
        "/api/v1/books/batch",
        "ids=111".into(),
        vec![(
            fqapi_core::endpoints::INTERNAL_COOKIE_HEADER.to_string(),
            "sessionid=fake-session; passport_csrf_token=fake-csrf".to_string(),
        )],
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(value["code"], json!(0));
    let requests = business_requests(&upstream);
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].header("cookie"),
        Some("sessionid=fake-session; passport_csrf_token=fake-csrf")
    );
    // Cookie never travels in the query string.
    assert!(
        !requests[0].query.contains("fake-session"),
        "{}",
        requests[0].query
    );

    // Caller query spoofing of the internal key is stripped: no
    // Cookie header reaches upstream without the shell header.
    let (status, _) = get(
        &server,
        "/api/v1/books/batch",
        "ids=111&_stored_cookie=sessionid%3Dspoofed".into(),
    )
    .await;
    assert_eq!(status, 200);
    let requests = business_requests(&upstream);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("cookie"), None);
    upstream.shutdown();
}

#[tokio::test]
async fn books_batch_rejects_malformed_stored_cookie_locally() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": []}))).await;
    let dir = TempDir::new("books-batch-bad-cookie");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let (status, _) = get_with_headers(
        &server,
        "/api/v1/books/batch",
        "ids=111".into(),
        vec![(
            fqapi_core::endpoints::INTERNAL_COOKIE_HEADER.to_string(),
            "no-session-here=1".to_string(),
        )],
    )
    .await;
    assert_eq!(status, 400);
    assert!(business_requests(&upstream).is_empty());
    upstream.shutdown();
}
