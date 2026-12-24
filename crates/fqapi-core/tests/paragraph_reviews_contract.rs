//! 段评正文路由契约（独立维护新增，上游冻结基线没有）。
//!
//! 旧 `paragraphs/{n}/reviews|short-reviews` 仍回 idea 计数 map；
//! 新 `paragraphs/{para_id}/comments` 直查 comment/list 取正文
//! （2026-12-13 真实验证：para 13 total=34 与 idea map 一致）。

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
fn paragraph_comments_is_its_own_route_and_legacy_reviews_unchanged() {
    let matched = match_rest_path(
        "/api/v1/chapters/7053115354226098719/paragraphs/13/comments",
        &pairs(&[("book_id", "7052671314246503454"), ("item_version", "v1")]),
    )
    .expect("paragraph comments must match");
    assert_eq!(matched.api, "paragraph_reviews");
    assert_eq!(matched.params.get_str("item_id"), "7053115354226098719");
    assert_eq!(matched.params.get_str("para_id"), "13");

    for legacy in ["reviews", "short-reviews"] {
        let old = match_rest_path(
            &format!("/api/v1/chapters/7053115354226098719/paragraphs/13/{legacy}"),
            &pairs(&[]),
        )
        .expect("legacy paragraph reviews must match");
        assert_eq!(old.api, "idea_list");
    }
}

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

/// mock 钉住直查配方：POST comment/list/{item_id}/v1，body 四元组
/// (comment_source=2, comment_type=1, group_type=15, server_channel=38)
/// + para_index/item_version/book_id，防配方回退。
#[tokio::test]
async fn paragraph_reviews_posts_direct_recipe() {
    let upstream = MockUpstream::start(|_| {
        MockReply::json(json!({
            "code": 0,
            "data": {"common_list_info": {"total": 1}, "data_list": [{"comment": {"comment_id": "1"}}]},
        }))
    })
    .await;
    let dir = TempDir::new("paragraph-reviews");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(
        &server,
        &request(
            "/api/v1/chapters/7053115354226098719/paragraphs/13/comments",
            "book_id=7052671314246503454&item_version=v1",
        ),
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
    assert_eq!(req.method, "POST");
    assert_eq!(
        req.path,
        "/novel/commentapi/comment/list/7053115354226098719/v1"
    );
    let body: Value = serde_json::from_slice(&req.body).expect("upstream body json");
    assert_eq!(body["group_id"], json!("7053115354226098719"));
    assert_eq!(body["group_type"], json!(15));
    assert_eq!(body["comment_source"], json!(2));
    assert_eq!(body["comment_type"], json!(1));
    assert_eq!(body["server_channel"], json!(38));
    assert_eq!(body["business_param"]["para_index"], json!(13));
    assert_eq!(body["business_param"]["item_version"], json!("v1"));
    assert_eq!(
        body["business_param"]["book_id"],
        json!("7052671314246503454")
    );
    assert_eq!(body["business_param"]["need_count"], json!(true));
    upstream.shutdown();
}

#[tokio::test]
async fn paragraph_reviews_requires_book_id_and_item_version() {
    let dir = TempDir::new("paragraph-reviews-400");
    let server = build_server(&dir, None, &[], &[], &pool_json(5)).await;
    for query in ["", "book_id=1", "item_version=v1"] {
        let resp = dispatch(
            &server,
            &request(
                "/api/v1/chapters/7053115354226098719/paragraphs/13/comments",
                query,
            ),
        )
        .await;
        assert_eq!(resp.status, 400, "query {query:?} must be 400");
    }
    let resp = dispatch(
        &server,
        &request(
            "/api/v1/chapters/7053115354226098719/paragraphs/abc/comments",
            "book_id=1&item_version=v1",
        ),
    )
    .await;
    assert_eq!(resp.status, 400);
}

/// comment/list 回 110001 错误信封时自动回退 ugc idea comment_list，
/// offset/sort/count 透传；legacy data.comments[] 归一为与主路由
/// 一致的 data.data_list[].comment + common_list_info，评论对象
/// 原始字段不丢（信封归一规格参考 ui70/novel-core a99b699，
/// 独立实现）。
#[tokio::test]
async fn paragraph_reviews_falls_back_to_ugc_on_110001() {
    let upstream = MockUpstream::start(|req| {
        if req.path.contains("idea/comment_list") {
            MockReply::json(json!({
                "code": 0,
                "message": "success",
                "data": {
                    "total": 34,
                    "comments": [{
                        "comment_id": "9",
                        "text": "hi",
                        "comment_pos": {"para_index": 13},
                        "creator": {"user_id": "u1"},
                        "images": [{"url": "https://example.invalid/a.jpg"}],
                        "permission": {"can_reply": true},
                    }],
                },
            }))
        } else {
            MockReply::json(json!({
                "BaseResp": {"StatusCode": 110001, "StatusMessage": "unknown error"},
                "Code": 110001, "Message": "未知异常",
            }))
        }
    })
    .await;
    let dir = TempDir::new("paragraph-reviews-fallback");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let resp = dispatch(
        &server,
        &request(
            "/api/v1/chapters/7053115354226098719/paragraphs/13/comments",
            "book_id=7052671314246503454&item_version=v1&count=5&offset=10&sort=2",
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let value: Value =
        serde_json::from_slice(&resp.into_bytes().await.expect("body")).expect("json");
    assert_eq!(value["code"], json!(0));
    assert!(value["data"].get("comments").is_none(), "legacy shape gone");
    let comment = &value["data"]["data_list"][0]["comment"];
    assert_eq!(comment["comment_id"], json!("9"));
    assert_eq!(comment["comment_pos"]["para_index"], json!(13));
    assert_eq!(comment["creator"]["user_id"], json!("u1"));
    assert_eq!(
        comment["images"][0]["url"],
        json!("https://example.invalid/a.jpg")
    );
    assert_eq!(comment["permission"]["can_reply"], json!(true));
    let info = &value["data"]["common_list_info"];
    assert_eq!(info["total"], json!(34));
    assert_eq!(info["cursor"], json!(""));
    assert_eq!(info["offset"], json!(10));
    assert_eq!(info["next_offset"], json!(11));
    assert_eq!(info["has_more"], json!(false));
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method, "GET");
    assert_eq!(requests[1].path, "/reading/ugc/idea/comment_list/v/");
    for pair in [
        "book_id=7052671314246503454",
        "item_id=7053115354226098719",
        "para_index=13",
        "count=5",
        "offset=10",
        "sort=2",
    ] {
        assert!(
            requests[1].query.contains(pair),
            "query {} missing {pair}",
            requests[1].query
        );
    }
    upstream.shutdown();
}

/// 回退也失败（非零 code）时保留主路由 110001 错误信封，
/// 不把回退错误顶到客户端面前。
#[tokio::test]
async fn paragraph_reviews_keeps_primary_error_when_fallback_also_fails() {
    let upstream = MockUpstream::start(|req| {
        if req.path.contains("idea/comment_list") {
            MockReply::json(json!({"code": 100103, "message": "fallback rejected"}))
        } else {
            MockReply::json(json!({
                "BaseResp": {"StatusCode": 110001, "StatusMessage": "unknown error"},
                "Code": 110001, "Message": "未知异常",
            }))
        }
    })
    .await;
    let dir = TempDir::new("paragraph-reviews-fallback-fails");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let resp = dispatch(
        &server,
        &request(
            "/api/v1/chapters/7053115354226098719/paragraphs/13/comments",
            "book_id=7052671314246503454&item_version=v1",
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let value: Value =
        serde_json::from_slice(&resp.into_bytes().await.expect("body")).expect("json");
    assert_eq!(value["Code"], json!(110001));
    assert_eq!(value["Message"], json!("未知异常"));
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2, "fallback was attempted");
    upstream.shutdown();
}

/// 通用书评入口带 group_type=15（段评形状）主路由失败时走段评
/// ugc 回退并归一信封，不错落书评回退 novel_comment/book。
#[tokio::test]
async fn book_reviews_group_type_15_falls_back_to_paragraph_route() {
    let upstream = MockUpstream::start(|req| {
        if req.path.contains("idea/comment_list") {
            MockReply::json(json!({
                "code": 0,
                "data": {"comments": [{"comment_id": "7"}]},
            }))
        } else {
            MockReply::json(json!({
                "BaseResp": {"StatusCode": 110001, "StatusMessage": "unknown error"},
                "Code": 110001, "Message": "未知异常",
            }))
        }
    })
    .await;
    let dir = TempDir::new("book-reviews-group15");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let resp = dispatch(
        &server,
        &request(
            "/api/v1/books/7052671314246503454/reviews",
            "group_id=7053115354226098719&group_type=15&comment_source=2&comment_type=1&server_channel=38&para_index=13&item_version=v1&count=5",
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let value: Value =
        serde_json::from_slice(&resp.into_bytes().await.expect("body")).expect("json");
    assert_eq!(value["code"], json!(0));
    assert_eq!(
        value["data"]["data_list"][0]["comment"]["comment_id"],
        json!("7")
    );
    // legacy 未带 total 时不编造；满页判定：1 < count=5 已到末尾。
    assert!(value["data"]["common_list_info"].get("total").is_none());
    assert_eq!(value["data"]["common_list_info"]["has_more"], json!(false));
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].path, "/reading/ugc/idea/comment_list/v/");
    for pair in [
        "book_id=7052671314246503454",
        "item_id=7053115354226098719",
        "para_index=13",
        "item_version=v1",
    ] {
        assert!(
            requests[1].query.contains(pair),
            "query {} missing {pair}",
            requests[1].query
        );
    }
    upstream.shutdown();
}
