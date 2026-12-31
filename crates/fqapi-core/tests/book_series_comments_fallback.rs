//! 书评/剧评回退契约（2026-12-19 实测）：comment/list 110001 时
//! 回退 ugc novel_comment/book，data.comment[] 透传，offset 分页。
mod common;
use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

fn request(path: &str, query: &str) -> Request {
    Request {
        method: "GET".into(),
        path: path.into(),
        query: query.into(),
        body: Vec::new(),
        headers: Vec::new(),
    }
}

async fn fallback_case(path: &str, id: &str) {
    let upstream = MockUpstream::start(|req| {
        if req.path.contains("novel_comment/book") {
            MockReply::json(json!({"code":0,"data":{"comment":[{"comment_id":"7","text":"x"}],"comment_cnt":3,"has_more":false,"next_offset":5}}))
        } else {
            MockReply::json(json!({"Code":110001,"Message":"未知异常"}))
        }
    }).await;
    let dir = TempDir::new("book-series-fallback");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let resp = dispatch(&server, &request(path, "count=5&offset=0")).await;
    assert_eq!(resp.status, 200);
    let value: Value =
        serde_json::from_slice(&resp.into_bytes().await.expect("body")).expect("json");
    assert_eq!(value["code"], json!(0));
    assert_eq!(value["data"]["comment"][0]["comment_id"], json!("7"));
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method, "GET");
    assert_eq!(requests[1].path, "/reading/ugc/novel_comment/book/v/");
    assert!(
        requests[1].query.contains(&format!("book_id={id}")),
        "{}",
        requests[1].query
    );
    assert!(requests[1].query.contains("count=5"));
    assert!(requests[1].query.contains("offset=0"));
    upstream.shutdown();
}

#[tokio::test]
async fn book_reviews_falls_back_on_110001() {
    fallback_case(
        "/api/v1/books/7432893789598911512/reviews",
        "7432893789598911512",
    )
    .await;
}

#[tokio::test]
async fn series_comments_falls_back_on_110001() {
    fallback_case(
        "/api/v1/series/7690406030894713881/comments",
        "7690406030894713881",
    )
    .await;
}

/// 回复分页 cursor 契约：首页面 body 无 cursor 且 need_count=true；
/// 带 cursor 时原样透传且 need_count=false；超限 cursor 本地 400、
/// 不打上游。行为规格参考 ui70/novel-core `16f1e47`（GPL-3.0）。
#[tokio::test]
async fn comment_replies_forwards_cursor_and_derives_need_count() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({"code":0,"data":{"reply_list":[],"comment_list_info":{"total":0}}}))
    })
    .await;
    let dir = TempDir::new("comment-replies-cursor");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    for query in [
        "group_id=7052671314246503454&book_id=7052671314246503454",
        "group_id=7052671314246503454&book_id=7052671314246503454&cursor=next-page-1",
    ] {
        let resp = dispatch(
            &server,
            &request("/api/v1/comments/7532767563971527448/replies", query),
        )
        .await;
        assert_eq!(resp.status, 200, "{query}");
    }

    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2, "exactly two upstream calls");
    for req in &requests {
        assert_eq!(req.method, "POST");
        assert_eq!(
            req.path,
            "/novel/commentapi/reply/list/7532767563971527448/v1/"
        );
    }
    let first: Value = serde_json::from_slice(&requests[0].body).expect("first body json");
    assert!(
        first.get("cursor").is_none(),
        "first page omits cursor: {first}"
    );
    assert_eq!(first["business_param"]["need_count"], json!(true));
    let second: Value = serde_json::from_slice(&requests[1].body).expect("second body json");
    assert_eq!(second["cursor"], json!("next-page-1"));
    assert_eq!(second["business_param"]["need_count"], json!(false));

    // 超限 cursor（>512）本地拒绝，不产生新的上游请求。
    let long_cursor = "a".repeat(513);
    let resp = dispatch(
        &server,
        &request(
            "/api/v1/comments/7532767563971527448/replies",
            &format!(
                "group_id=7052671314246503454&book_id=7052671314246503454&cursor={long_cursor}"
            ),
        ),
    )
    .await;
    assert_eq!(resp.status, 400);
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(
        requests.len(),
        2,
        "oversized cursor must not reach upstream"
    );
    upstream.shutdown();
}
