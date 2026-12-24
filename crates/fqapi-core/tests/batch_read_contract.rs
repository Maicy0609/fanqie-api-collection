//! `GET /api/v1/chapters/infos` 路由契约（独立维护新增，冻结
//! 基线没有）。
//!
//! 协议事实引 ui70/novel-core 提交 8828951 的静态审计：官方
//! `directory/all_infos/v` 50 章/片，DeviceSigned + reading724
//! 参数袋 + Cronet 头 + cdid。本实现独立重写：总上限 100 个 id
//! （≤2 片、顺序请求）、参数本地校验、部分片失败保留成功片并
//! 标记 `partial`，不发送 `klink_egdi`（2026-12-24 Maicy 实机
//! code=0 已证明可省）。同批的 books/batch 已于 2026-12-25
//! 砍除：多配方与已保存 Cookie 注入后上游仍空响应；本文件钉住
//! 该段显式 404、不落单本详情。本文件只用 mock 上游钉住路由、
//! 请求形状、上限与合并语义，不证明上游接受。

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
    // books/batch 已砍除（2026-12-25）：保留段显式不匹配，
    // 不得被当成 book_id 落到单本详情。
    assert!(match_rest_path("/api/v1/books/batch", &pairs(&[("ids", "111,222")])).is_none());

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
    // chapters/infos 不发送 klink（已实机 code=0 证明可省）。
    assert!(!req.query.contains("klink_egdi"), "query: {}", req.query);
    upstream.shutdown();
}

#[tokio::test]
async fn over_limit_and_non_numeric_ids_are_rejected_locally() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": []}))).await;
    let dir = TempDir::new("batch-limits");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let over_chapters: Vec<String> = (1..=101).map(|i| i.to_string()).collect();
    let (status, _) = get(
        &server,
        "/api/v1/chapters/infos",
        format!("item_ids={}", over_chapters.join(",")),
    )
    .await;
    assert_eq!(status, 400, "101 chapter ids exceed the 100 cap");

    let (status, _) = get(&server, "/api/v1/chapters/infos", "item_ids=111,abc".into()).await;
    assert_eq!(status, 400);
    let (status, _) = get(&server, "/api/v1/chapters/infos", String::new()).await;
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
