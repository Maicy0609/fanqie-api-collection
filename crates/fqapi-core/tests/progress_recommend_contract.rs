//! `GET /api/v1/recommend/read-progress` 的 mock 契约（独立维护）。
//!
//! 配方事实引 ui70/novel-core（GPL-3.0）`progress_recommend` 静态审计，
//! 实现与本测试均为自写。钉住：上游 method/path、landing_tab_type /
//! client_ab_group / latest_launch_time / cdid（真实池内值）query、
//! 不发送 `klink_egdi`，以及离谱参数本地 400 且不打上游。
//! 未真实验证：本测试只证明请求形状，不证明上游业务响应。

mod common;

use common::{
    build_server, is_identity_setup, pool_json, query_map, MockReply, MockUpstream, TempDir,
};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

async fn get(server: &std::sync::Arc<fqapi_core::endpoints::Server>, query: &str) -> (u16, Value) {
    let resp = dispatch(
        server,
        &Request {
            method: "GET".to_string(),
            path: "/api/v1/recommend/read-progress".to_string(),
            query: query.to_string(),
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

#[tokio::test]
async fn read_progress_forwards_the_official_recipe_without_klink() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({"code": 0, "data": {"book_id": "7491705400958405694"}}))
    })
    .await;
    let dir = TempDir::new("progress-recommend");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    // 1735689600 = 2025-01-01T00:00:00Z，合法的秒级 latest_launch_time。
    let (status, value) = get(&server, "landing_tab_type=16&latest_launch_time=1735689600").await;
    assert_eq!(status, 200);
    assert_eq!(value["code"], json!(0));
    assert_eq!(value["data"]["book_id"], json!("7491705400958405694"));

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 1, "exactly one upstream call");
    let req = &requests[0];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/reading/bookapi/read_progress/recommend/");
    let query = query_map(&req.query);
    assert_eq!(
        query.get("landing_tab_type").map(String::as_str),
        Some("16")
    );
    assert_eq!(query.get("client_ab_group").map(String::as_str), Some("1"));
    assert_eq!(
        query.get("latest_launch_time").map(String::as_str),
        Some("1735689600")
    );
    assert!(
        !query.contains_key("klink_egdi"),
        "klink_egdi must not be reintroduced: {}",
        req.query
    );
    let cdid = query.get("cdid").expect("cdid param");
    let suffix = cdid.strip_prefix("cdid-").expect("pooled cdid shape");
    assert!(
        !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()),
        "cdid must be a pooled device value, got {cdid}"
    );
    upstream.shutdown();
}

#[tokio::test]
async fn read_progress_rejects_out_of_bounds_params_without_calling_upstream() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("progress-recommend-bounds");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    for query in [
        "landing_tab_type=abc",
        "landing_tab_type=101",
        "landing_tab_type=-1",
        // 毫秒级时间戳（13 位）不是官方的秒级形状。
        "latest_launch_time=1735689600000",
        "latest_launch_time=-1",
        "latest_launch_time=0",
        "latest_launch_time=9999999999",
    ] {
        let (status, _) = get(&server, query).await;
        assert_eq!(status, 400, "{query}");
    }

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert!(
        requests.is_empty(),
        "out-of-bounds params must not reach upstream: {requests:?}"
    );
    upstream.shutdown();
}
