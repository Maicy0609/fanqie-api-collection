//! P2 #11 AI 搜索 + #12 搜索增强契约（独立维护新增，2026-12-26）。
//!
//! 上游路径/方法/参数名来自 fanqie.apk 7.4.7.32 dex 注解与
//! Request 模型（2026-12-26 实测后按模型映射）。mock 钉住：路径、
//! 方法、白名单转发、本地有界校验（超界 400 不打上游）、上游
//! POST 面 GET 405、流式整包聚合、JSON body 参数。

mod common;

use common::{build_server, is_identity_setup, pool_json, MockReply, MockUpstream, TempDir};
use fqapi_core::dispatch::{dispatch, Request};
use serde_json::{json, Value};

fn request(method: &str, path: &str, query: &str) -> Request {
    Request {
        method: method.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        body: Vec::new(),
        headers: Vec::new(),
    }
}

async fn body_value(resp: fqapi_core::dispatch::Response) -> Value {
    let bytes = resp.into_bytes().await.expect("body");
    serde_json::from_slice(&bytes).expect("json")
}

/// 全部 20 条新路由：(本地方法, 本地路径, 合法 query, 上游方法, 上游路径)。
const ROUTES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "GET",
        "/api/v1/search/full-content",
        "query=x&offset=0",
        "GET",
        "/reading/bookapi/search/full_content/v:version/",
    ),
    (
        "GET",
        "/api/v1/search/reader-content",
        "query=x&book_id=123",
        "GET",
        "/reading/bookapi/search/reader_content/v:version/",
    ),
    (
        "GET",
        "/api/v1/search/after-read",
        "book_id=123&group_id=456",
        "GET",
        "/reading/bookapi/search/after_read/v:version/",
    ),
    (
        "GET",
        "/api/v1/search/hot-tag",
        "count=10",
        "GET",
        "/reading/bookapi/search/hot-tag/v:version/",
    ),
    (
        "GET",
        "/api/v1/search/topic-suggest",
        "query=x",
        "GET",
        "/reading/bookapi/search/topic/suggest/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/vision",
        "tos_id=tos123",
        "POST",
        "/reading/bookapi/search/vision/v:version/",
    ),
    (
        "GET",
        "/api/v1/search/baike-landing",
        "query=x",
        "GET",
        "/reading/bookapi/search/baike_landing/v:version/",
    ),
    (
        "GET",
        "/api/v1/search/user-info",
        "query=x",
        "GET",
        "/reading/bookapi/search/user-info/v:version/",
    ),
    (
        "GET",
        "/api/v1/search/ai/common",
        "query=x",
        "GET",
        "/reading/ai_search_stream/common/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai/conversation-info",
        "conversation_id=c1",
        "POST",
        "/reading/ai_search_stream/conversation_info/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai/latest-messages",
        "conversation_id=c1&count=20",
        "POST",
        "/reading/ai_search_stream/get_latest_messages/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai/load-more-messages",
        "conversation_id=c1&cursor=abc",
        "POST",
        "/reading/ai_search_stream/load_more_messages/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai/post-chat-event",
        "text=hi",
        "POST",
        "/reading/ai_search_stream/post_chat_event/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai/im-chat-event",
        "conversation_id=c1&text=hi",
        "POST",
        "/reading/ai_search_stream/im_chat_event/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai/clear-messages",
        "conversation_id=c1",
        "POST",
        "/reading/ai_search_stream/clear_messages/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai/delete-message-range",
        "conversation_id=c1&start_message_id=m1&end_message_id=m2",
        "POST",
        "/reading/ai_search_stream/delete_chat_message_range/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai/update-feedback",
        "message_id=m1&feedback=1",
        "POST",
        "/reading/ai_search_stream/update_chat_message_feedback/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai/answer-card",
        "query=x",
        "POST",
        "/reading/ai_answer_card_stream/v:version/",
    ),
    (
        "GET",
        "/api/v1/search/ai-dict/guess-query",
        "query=x",
        "GET",
        "/reading/bookapi/ai_dict/guess_your_query/v:version/",
    ),
    (
        "POST",
        "/api/v1/search/ai-dict/content-feedback",
        "feedback=1",
        "POST",
        "/reading/bookapi/ai_dict/content_feedback/v:version/",
    ),
];

#[tokio::test]
async fn all_surfaces_hit_their_upstream_path_and_method() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("search-ai-routes");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    for (method, path, query, _, _) in ROUTES {
        let resp = dispatch(&server, &request(method, path, query)).await;
        assert_eq!(resp.status, 200, "{method} {path}");
    }
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), ROUTES.len(), "one upstream call per route");
    for (req, (_, _, _, upstream_method, upstream_path)) in requests.iter().zip(ROUTES) {
        assert_eq!(&req.method, upstream_method, "{}", req.path);
        assert_eq!(&req.path, upstream_path);
    }
    // POST 面参数走 JSON body，不进 query；GET 面走 query。
    let vision = &requests[5];
    let sent: Value = serde_json::from_slice(&vision.body).expect("vision json body");
    assert_eq!(sent["tos_id"], json!("tos123"));
    assert!(!vision.query.contains("tos_id"), "{}", vision.query);
    assert!(
        requests[0].query.contains("q=x"),
        "full_content model field is q: {}",
        requests[0].query
    );
    // delete-message-range merges the pair into msg_id_list.
    let delete: Value = serde_json::from_slice(&requests[15].body).expect("json");
    assert_eq!(delete["msg_id_list"], json!(["m1", "m2"]));
    // update-feedback maps to model names.
    let feedback: Value = serde_json::from_slice(&requests[16].body).expect("json");
    assert_eq!(feedback["msg_id"], json!("m1"));
    assert_eq!(feedback["feedback_type"], json!(1));
    // answer-card fills the verified required combination by
    // default (2026-12-26 live code=0) and sends the SSE Accept
    // header without any Cookie (Cookie drew upstream 400).
    let card_req = &requests[17];
    let card: Value = serde_json::from_slice(&card_req.body).expect("json");
    assert_eq!(card["query"], json!("x"));
    assert_eq!(card["ai_answer_card_scene"], json!(1));
    assert_eq!(card["scene"], json!("search"));
    assert_eq!(card["event"], json!("user_query"));
    assert_eq!(card["conv_app_id"], json!(1000));
    assert_eq!(card_req.header("accept"), Some("text/event-stream"));
    assert_eq!(card_req.header("cache-control"), Some("no-cache"));
    assert_eq!(card_req.header("cookie"), None);
    upstream.shutdown();
}

#[tokio::test]
async fn unknown_params_are_not_forwarded() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("search-ai-allowlist");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let resp = dispatch(
        &server,
        &request(
            "GET",
            "/api/v1/search/full-content",
            "query=x&evil=1&cookie=secret",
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
    assert!(!requests[0].query.contains("evil"), "{}", requests[0].query);
    assert!(
        !requests[0].query.contains("secret"),
        "{}",
        requests[0].query
    );
    upstream.shutdown();
}

#[tokio::test]
async fn bounded_validation_rejects_without_upstream_call() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("search-ai-bounds");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let long_query = "x".repeat(201);
    let cases: Vec<(&str, &str, String)> = vec![
        ("GET", "/api/v1/search/full-content", String::new()),
        (
            "GET",
            "/api/v1/search/full-content",
            format!("query={long_query}"),
        ),
        (
            "GET",
            "/api/v1/search/reader-content",
            "query=x&count=101".into(),
        ),
        (
            "GET",
            "/api/v1/search/full-content",
            "query=x&offset=-1".into(),
        ),
        ("GET", "/api/v1/search/user-info", String::new()),
        ("GET", "/api/v1/search/after-read", "book_id=123".into()),
        ("POST", "/api/v1/search/vision", String::new()),
        ("POST", "/api/v1/search/vision", "tos_id=bad%20id".into()),
        (
            "POST",
            "/api/v1/search/ai/latest-messages",
            "conversation_id=bad%20id".into(),
        ),
        (
            "POST",
            "/api/v1/search/ai/update-feedback",
            "message_id=m1&feedback=101".into(),
        ),
        (
            "POST",
            "/api/v1/search/ai/post-chat-event",
            "conversation_id=c1".into(),
        ),
        (
            "POST",
            "/api/v1/search/ai-dict/content-feedback",
            String::new(),
        ),
    ];
    for (method, path, query) in &cases {
        let resp = dispatch(&server, &request(method, path, query)).await;
        assert_eq!(resp.status, 400, "{method} {path}?{query}");
    }
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert!(
        requests.is_empty(),
        "400s must not reach upstream: {requests:?}"
    );
    upstream.shutdown();
}

#[tokio::test]
async fn post_surfaces_reject_get_with_405() {
    let dir = TempDir::new("search-ai-405");
    let server = build_server(&dir, None, &[], &[], &pool_json(5)).await;
    // 上游 POST 面（含 vision/AI 会话读面）本地只认 POST，且都要
    // capability/token；但不注入 Cookie、不是登录绑定写。
    for path in [
        "/api/v1/search/vision",
        "/api/v1/search/ai/conversation-info",
        "/api/v1/search/ai/latest-messages",
        "/api/v1/search/ai/load-more-messages",
        "/api/v1/search/ai/post-chat-event",
        "/api/v1/search/ai/im-chat-event",
        "/api/v1/search/ai/clear-messages",
        "/api/v1/search/ai/delete-message-range",
        "/api/v1/search/ai/update-feedback",
        "/api/v1/search/ai/answer-card",
        "/api/v1/search/ai-dict/content-feedback",
    ] {
        let resp = dispatch(&server, &request("GET", path, "query=x")).await;
        assert_eq!(resp.status, 405, "GET {path}");
        assert!(fqapi_core::dispatch::requires_capability(path), "{path}");
        assert!(
            !fqapi_core::dispatch::accepts_stored_cookie(path),
            "{path} must not be account-write gated"
        );
    }
}

#[tokio::test]
async fn stream_sse_and_ndjson_are_aggregated_json_envelope_passes_through() {
    let upstream = MockUpstream::start(|req| {
        let body: &[u8] = if req.path.contains("post_chat_event") {
            b"id: 1\nevent: message\ndata: {\"delta\":\"hi\"}\n\nretry: 1000\ndata: {\"delta\":\ndata: \" there\"}\n\ndata: [DONE]\n"
        } else if req.path.contains("im_chat_event") {
            b"{\"delta\":\"a\"}\n{\"delta\":\"b\"}\n"
        } else {
            b"{\"code\":0,\"data\":{\"card\":\"x\"}}"
        };
        MockReply {
            status: 200,
            headers: vec![("content-type".to_string(), "text/event-stream".to_string())],
            body: body.to_vec(),
        }
    })
    .await;
    let dir = TempDir::new("search-ai-stream");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;

    let resp = dispatch(
        &server,
        // 对话文本允许换行。
        &request(
            "POST",
            "/api/v1/search/ai/post-chat-event",
            "text=hi%0Athere",
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    let value = body_value(resp).await;
    assert_eq!(value["data"]["stream_aggregated"], json!(true));
    assert_eq!(value["data"]["format"], json!("sse"));
    assert_eq!(value["data"]["event_count"], json!(2));
    assert_eq!(value["data"]["events"][1]["delta"], json!(" there"));

    let resp = dispatch(
        &server,
        &request(
            "POST",
            "/api/v1/search/ai/im-chat-event",
            "conversation_id=c1",
        ),
    )
    .await;
    let value = body_value(resp).await;
    assert_eq!(value["data"]["format"], json!("ndjson"));
    assert_eq!(value["data"]["event_count"], json!(2));

    let resp = dispatch(
        &server,
        &request("POST", "/api/v1/search/ai/answer-card", "query=x"),
    )
    .await;
    let value = body_value(resp).await;
    assert_eq!(value, json!({"code": 0, "data": {"card": "x"}}));
    upstream.shutdown();
}

#[tokio::test]
async fn extra_path_segments_are_404() {
    let dir = TempDir::new("search-ai-404");
    let server = build_server(&dir, None, &[], &[], &pool_json(5)).await;
    for path in [
        "/api/v1/search/full-content/extra",
        "/api/v1/search/ai/common/extra",
        "/api/v1/search/ai/nope",
        "/api/v1/search/ai-dict/nope",
    ] {
        let resp = dispatch(&server, &request("GET", path, "query=x")).await;
        assert_eq!(resp.status, 404, "GET {path}");
    }
}

#[tokio::test]
async fn post_surfaces_accept_json_body_params() {
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("search-ai-json-body");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    // JSON body (the 2026-12-26 live test found it was ignored).
    let mut req = request("POST", "/api/v1/search/ai/answer-card", "");
    req.body = serde_json::to_vec(&json!({"query": "x", "scene": 1})).expect("json");
    let resp = dispatch(&server, &req).await;
    assert_eq!(resp.status, 200);
    // Malformed / nested bodies are local 400, never upstream.
    for bad in [b"not json".to_vec(), b"{\"query\":{\"a\":1}}".to_vec()] {
        let mut req = request("POST", "/api/v1/search/ai/answer-card", "");
        req.body = bad;
        let resp = dispatch(&server, &req).await;
        assert_eq!(resp.status, 400);
    }
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 1, "only the valid body reaches upstream");
    let sent: Value = serde_json::from_slice(&requests[0].body).expect("json");
    assert_eq!(sent["query"], json!("x"));
    assert_eq!(sent["ai_answer_card_scene"], json!(1));
    upstream.shutdown();
}

#[tokio::test]
async fn answer_card_accepts_real_search_id_with_hash_and_at() {
    // Real search_id values carry `#`/`@` separators; the local
    // validator must not reject them (2026-12-26 live finding).
    let upstream = MockUpstream::start(|_| MockReply::json(json!({"code": 0, "data": {}}))).await;
    let dir = TempDir::new("search-ai-search-id");
    let server = build_server(&dir, Some(upstream.origin.clone()), &[], &[], &pool_json(5)).await;
    let mut req = request("POST", "/api/v1/search/ai/answer-card", "");
    req.body = serde_json::to_vec(&json!({
        "query": "x",
        "search_id": "abc123#def@456",
        "search_source_id": "src1"
    }))
    .expect("json");
    let resp = dispatch(&server, &req).await;
    assert_eq!(resp.status, 200);
    // Caller values override the answer-card defaults.
    let resp = dispatch(
        &server,
        &request(
            "POST",
            "/api/v1/search/ai/answer-card",
            "query=x&scene=2&ai_scene=book&event=click&conv_app_id=7&search_id=a%23b%40c",
        ),
    )
    .await;
    assert_eq!(resp.status, 200);
    // Other punctuation / whitespace in search_id stays rejected.
    let resp = dispatch(
        &server,
        &request(
            "POST",
            "/api/v1/search/ai/answer-card",
            "query=x&search_id=bad%20id",
        ),
    )
    .await;
    assert_eq!(resp.status, 400);
    let requests: Vec<_> = upstream
        .requests()
        .into_iter()
        .filter(|r| !is_identity_setup(r))
        .collect();
    assert_eq!(requests.len(), 2, "400 must not reach upstream");
    let first: Value = serde_json::from_slice(&requests[0].body).expect("json");
    assert_eq!(first["search_id"], json!("abc123#def@456"));
    assert_eq!(first["search_source_id"], json!("src1"));
    let second: Value = serde_json::from_slice(&requests[1].body).expect("json");
    assert_eq!(second["search_id"], json!("a#b@c"));
    assert_eq!(second["ai_answer_card_scene"], json!(2));
    assert_eq!(second["scene"], json!("book"));
    assert_eq!(second["event"], json!("click"));
    assert_eq!(second["conv_app_id"], json!(7));
    upstream.shutdown();
}
