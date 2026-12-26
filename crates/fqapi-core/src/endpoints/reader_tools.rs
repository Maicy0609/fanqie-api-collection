//! 阅读器工具只读面（独立维护新增，P2 #18）。
//!
//! 上游路径与方法来自 fanqie.apk 7.4.7.32 静态字符串（只取接口
//! 事实，未运行、未抄代码）：
//! `GET /reading/reader/annotation/query_dictionary/v:version/`（词典）、
//! `POST /reading/reader/annotation/get_bookcard/v:version/`（书卡）、
//! `GET /reading/reader/book/highlight/v:version/`（高亮）。
//! 参数名按 dex Request 模型（QueryDictionaryRequest:
//! query_word/query_type/book_id/query_pre_context/
//! query_post_context；GetBookcardRequest: book_id/item_id int64、
//! reference_book_name/reference_book_ids）。首版猜的 `word` 名与
//! 字符串 id 在 2026-12-26 实测分别 drew 101003 PARAM_INVALID 与
//! json unmarshal error，已按模型修正。本地契约仍用 `word`。
//! 写面（correction/typo/unlock/read_end）不在这里，见
//! `account_write` 的账号门控路由。

use futures::future::BoxFuture;
use serde_json::{json, Value};

use crate::endpoints::base::{
    dragon_read_headers, dragon_read_json_headers, Upstream, UpstreamMode, UpstreamRequestSpec,
    HOST_FQNOVEL,
};
use crate::endpoints::{Ctx, Params, Server};
use crate::error::{ApiError, ApiResult};

const DICTIONARY_PATH: &str = "/reading/reader/annotation/query_dictionary/v:version/";
const BOOKCARD_PATH: &str = "/reading/reader/annotation/get_bookcard/v:version/";
const HIGHLIGHT_PATH: &str = "/reading/reader/book/highlight/v:version/";

/// 词条上限：词典查询是单词/短语，64 字足够且封顶上游 query 体积。
const WORD_MAX_CHARS: usize = 64;

fn bad(message: String) -> ApiError {
    ApiError::BadRequest(message)
}

/// 必填数字 id：纯数字、≤19 位、正数（与账号写 `numeric` 同口径）。
fn required_id(params: &Params, name: &str) -> ApiResult<String> {
    let raw = params.get_str(name);
    let id = raw.trim();
    if id.is_empty() {
        return Err(bad(format!("缺少{name}参数")));
    }
    if id.len() > 19 || !id.bytes().all(|b| b.is_ascii_digit()) || id.bytes().all(|b| b == b'0') {
        return Err(bad(format!("{name}参数必须是数字id")));
    }
    Ok(id.to_string())
}

/// 可选数字 id：空表示不下发，非空必须合规，绝不透传异形值。
fn optional_id(params: &Params, name: &str) -> ApiResult<Option<String>> {
    if params.get_str(name).trim().is_empty() {
        return Ok(None);
    }
    required_id(params, name).map(Some)
}

/// 词条：去空白、非空、≤64 字、无控制字符。
fn word(params: &Params, required: bool) -> ApiResult<Option<String>> {
    let raw = params.get_str("word");
    let word = raw.trim();
    if word.is_empty() {
        if required {
            return Err(bad("缺少word参数".to_string()));
        }
        return Ok(None);
    }
    if word.chars().count() > WORD_MAX_CHARS {
        return Err(bad(format!("word参数最多{WORD_MAX_CHARS}字")));
    }
    if word.chars().any(|c| c.is_control()) {
        return Err(bad("word参数含控制字符".to_string()));
    }
    Ok(Some(word.to_string()))
}

/// reading724 参数袋 + 业务参数（业务参数后写入、`set` 覆盖袋中
/// 同名键；袋里没有 word/book_id/item_id，实际无冲突）。
fn bag(business: &[(&str, String)]) -> Vec<(String, String)> {
    let mut p = crate::endpoints::home::reading724_params();
    for (k, v) in business {
        p.set(k, v.clone());
    }
    p.to_pairs()
}

fn dictionary<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let word = word(params, true)?.expect("required word");
        // DictionaryQueryType NORMAL=0 (WITHTRANS=1).
        let query_type = match params.get_str("query_type").trim() {
            "" | "0" => "0",
            "1" => "1",
            _ => return Err(bad("query_type参数必须是0/1".to_string())),
        };
        let mut business = vec![("query_word", word), ("query_type", query_type.to_string())];
        if let Some(book_id) = optional_id(params, "book_id")? {
            business.push(("book_id", book_id));
        }
        for name in ["query_pre_context", "query_post_context"] {
            let raw = params.get_str(name);
            let raw = raw.trim();
            if !raw.is_empty() {
                if raw.chars().count() > 200 || raw.chars().any(|c| c.is_control()) {
                    return Err(bad(format!("{name}参数不合法或过长")));
                }
                business.push((name, raw.to_string()));
            }
        }
        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("GET".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: DICTIONARY_PATH.to_string(),
                params: bag(&business),
                headers: dragon_read_headers(),
                ..Default::default()
            })
            .await
    })
}

fn bookcard<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(params, "book_id")?;
        // Model ids are int64: a JSON string drew "json unmarshal
        // error" live, so numbers go out as numbers.
        let id_number = |id: &str, name: &str| -> ApiResult<Value> {
            id.parse::<i64>()
                .map(Value::from)
                .map_err(|_| bad(format!("{name}参数超出int64范围")))
        };
        let mut payload = json!({"book_id": id_number(&book_id, "book_id")?});
        if let Some(item_id) = optional_id(params, "item_id")? {
            payload["item_id"] = id_number(&item_id, "item_id")?;
        }
        // Upstream: "empty reference book name" without it.
        let word = word(params, true)?.expect("required word");
        payload["reference_book_name"] = json!(word);
        let body = serde_json::to_vec(&payload)
            .map_err(|e| ApiError::Internal(format!("bookcard body: {e}")))?;
        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: BOOKCARD_PATH.to_string(),
                params: bag(&[]),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await
    })
}

fn highlight<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = required_id(params, "book_id")?;
        let mut business = vec![("book_id", book_id)];
        if let Some(item_id) = optional_id(params, "item_id")? {
            business.push(("item_id", item_id));
        }
        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("GET".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: HIGHLIGHT_PATH.to_string(),
                params: bag(&business),
                headers: dragon_read_headers(),
                ..Default::default()
            })
            .await
    })
}

pub fn register(s: &mut Server) {
    s.add_route("reader_dictionary", dictionary);
    s.add_route("reader_bookcard", bookcard);
    s.add_route("reader_highlight", highlight);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> Params {
        Params::from_pairs(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    #[test]
    fn ids_must_be_positive_numeric_and_bounded() {
        assert_eq!(
            required_id(&params(&[("book_id", "123")]), "book_id").unwrap(),
            "123"
        );
        for bad_id in ["", "0", "00", "-1", "12a", "12345678901234567890"] {
            assert!(
                required_id(&params(&[("book_id", bad_id)]), "book_id").is_err(),
                "{bad_id:?} must be rejected"
            );
        }
        assert_eq!(optional_id(&params(&[]), "item_id").unwrap(), None);
        assert!(optional_id(&params(&[("item_id", "x")]), "item_id").is_err());
    }

    #[test]
    fn word_is_trimmed_bounded_and_control_free() {
        assert_eq!(
            word(&params(&[("word", "  修仙 ")]), true).unwrap(),
            Some("修仙".to_string())
        );
        assert!(word(&params(&[]), true).is_err());
        assert_eq!(word(&params(&[]), false).unwrap(), None);
        assert!(word(&params(&[("word", &"词".repeat(65))]), true).is_err());
        assert!(word(&params(&[("word", "a\u{0007}b")]), true).is_err());
    }
}
