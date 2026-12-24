//! `GET /api/v1/books/{id}/related` 的 cdid 占位符契约（独立维护）。
//!
//! related 把 `cdid={cdid}` 放进参数袋，经 `encode_query` 编码后
//! `restore_placeholders` 此前只还原 device_id/install_id/secret_key，
//! `{cdid}` 被百分号编码成 `%7Bcdid%7D`，`substitute_device` 匹配不到，
//! 上游一直收到假 cdid（签名自洽、不报错）。缺口由 ui70/novel-core
//! 提交 `52254d9`（GPL-3.0）同款修复指出；实现与本测试均为自写。
//! mock 钉住：上游 query 的 cdid 必须是池内设备的真实 cdid。

mod common;

use common::{
    build_server, is_identity_setup, pool_json, query_map, MockReply, MockUpstream, TempDir,
};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

#[tokio::test]
async fn related_sends_the_pooled_device_cdid_not_the_placeholder() {
    let upstream =
        MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {"books": []}}))).await;
    let dir = TempDir::new("related-cdid");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(
        &server,
        &Request {
            method: "GET".to_string(),
            path: "/api/v1/books/7491705400958405694/related".to_string(),
            query: String::new(),
            body: Vec::new(),
            headers: Vec::new(),
        },
    )
    .await;
    assert_eq!(resp.status, 200);
    let bytes = resp.into_bytes().await.expect("body");
    let value: Value = serde_json::from_slice(&bytes).expect("json");
    assert_eq!(value["code"], json!(0));

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 1, "exactly one upstream call");
    let req = &requests[0];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/reading/reader/book/recommend_data_plan/v");
    assert!(
        !req.query.contains("%7Bcdid%7D") && !req.query.contains("{cdid}"),
        "placeholder must not reach the upstream: {}",
        req.query
    );
    let query = query_map(&req.query);
    let cdid = query.get("cdid").expect("cdid param");
    // pool_json 设备 cdid 形如 cdid-<i>；具体选哪台由池决定，只钉形状。
    let suffix = cdid.strip_prefix("cdid-").expect("pooled cdid shape");
    assert!(
        !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()),
        "cdid must be a pooled device value, got {cdid}"
    );
    upstream.shutdown();
}
