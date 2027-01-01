//! DH/ECDH-encrypted novel reader content, shared by the `content`
//! (api_type=novel) and `toutiao` endpoints.
//!
//! The app chooses ECDH (secp256r1) over classic DH when the server-pushed
//! `novel_encrypt_config.advanced` setting is on, signalling it with the
//! `advanced=1` query parameter. Here the route is opt-in via
//! `FQ_CONTENT_ECDH=1` (default DH, the verified route); an ECDH attempt
//! that fails to decrypt falls back to DH once, so enabling it cannot
//! break content fetching if upstream has not rolled ECDH out.

use serde_json::Value;

use crate::endpoints::base::{Upstream, UpstreamMode, UpstreamRequestSpec, HOST_NOVEL_SNSSDK};
use crate::endpoints::Ctx;
use crate::error::{ApiError, ApiResult};
use crate::upstream::dh::{decrypt_dh_content_off_thread, generate_y, DHState};
use crate::upstream::ecdh::{decrypt_ecdh_content_off_thread, EcdhState};

/// Which key-exchange route one content fetch uses.
enum ContentKeyExchange {
    Dh(DHState),
    Ecdh(EcdhState),
}

fn ecdh_enabled() -> bool {
    std::env::var("FQ_CONTENT_ECDH").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// `novelReaderContentURL`.
pub fn novel_reader_content_url(item_id: &str) -> String {
    format!(
        "{HOST_NOVEL_SNSSDK}/api/novel/book/reader/content/v1?aid=13&app_name=novelapp&channel=0&device_platform=android&device_type=25053RT47C&item_id={}&os_version=10&support_image=1&version_code=66.9",
        crate::endpoints::util::go_query_escape(item_id)
    )
}

/// `novelReaderContentHeaders`.
pub fn novel_reader_content_headers(y: &str) -> Vec<(String, String)> {
    vec![
        (
            "User-Agent".to_string(),
            "com.ss.android.article.news/13400 (Linux; U; Android 10; zh_CN; tb8788p1_64_bsp; Build/QQ3A.200805.001; Cronet/TTNetVersion:fc4cebd3 2024-12-10 QuicVersion:d9628e3d 2024-10-11)".to_string(),
        ),
        ("Accept-Encoding".to_string(), "gzip, deflate".to_string()),
        ("y".to_string(), y.to_string()),
    ]
}

/// `setDHContentInPlace`.
///
/// The DH shared-secret exponentiation runs on the blocking pool, so this is
/// async: the caller's request task must not spend milliseconds on a 3071-bit
/// modpow.
pub async fn set_dh_content_in_place(
    raw: &[u8],
    resp_headers: &[(String, String)],
    state: &DHState,
) -> ApiResult<Value> {
    set_content_in_place(raw, resp_headers, &ContentKeyExchange::Dh(state.clone())).await
}

async fn set_content_in_place(
    raw: &[u8],
    resp_headers: &[(String, String)],
    state: &ContentKeyExchange,
) -> ApiResult<Value> {
    let header = |name: &str| -> Option<&str> {
        resp_headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };

    let y_resp = header("y").unwrap_or("").to_string();
    let mut c_resp = header("c").unwrap_or("").to_string();

    let payload: Value = serde_json::from_slice(raw).unwrap_or(Value::Null);
    let data_content = payload
        .get("data")
        .and_then(|d| d.get("content"))
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string();

    if (c_resp == "1" || c_resp.is_empty()) && !data_content.is_empty() {
        c_resp = data_content.clone();
    }
    if y_resp.is_empty() || c_resp.is_empty() {
        if header("c") == Some("1") && !data_content.is_empty() {
            return Err(ApiError::Internal(
                "novel content response is missing its decryption key".to_string(),
            ));
        }
        return crate::endpoints::util::raw_json(raw);
    }

    let plain = match state {
        ContentKeyExchange::Dh(state) => {
            decrypt_dh_content_off_thread(&y_resp, &c_resp, state).await
        }
        ContentKeyExchange::Ecdh(state) => {
            decrypt_ecdh_content_off_thread(&y_resp, &c_resp, state).await
        }
    }
    .map_err(|e| ApiError::Internal(format!("decrypt novel content: {e}")))?;
    if plain.is_empty() {
        return Err(ApiError::Internal(
            "decrypted novel content is empty or invalid UTF-8".to_string(),
        ));
    }
    let text = String::from_utf8(plain).map_err(|_| {
        ApiError::Internal("decrypted novel content is empty or invalid UTF-8".to_string())
    })?;

    let mut result = crate::endpoints::util::set_content_in_place(raw, &text)?;
    if let Some(root) = result.as_object_mut() {
        if let Some(data) = root.get_mut("data").and_then(|d| d.as_object_mut()) {
            data.insert("content_decrypted".to_string(), Value::Bool(true));
        }
    }
    Ok(result)
}

/// `fetchNovelReaderContent`: signed (not device-bound) content fetch.
pub async fn fetch_novel_reader_content(ctx: &Ctx, item_id: &str) -> ApiResult<Value> {
    if ecdh_enabled() {
        match fetch_content(ctx, item_id, true).await {
            Ok(value) => return Ok(value),
            Err(error) => {
                log::warn!("ecdh content fetch failed, falling back to dh: {error}");
            }
        }
    }
    fetch_content(ctx, item_id, false).await
}

async fn fetch_content(ctx: &Ctx, item_id: &str, ecdh: bool) -> ApiResult<Value> {
    let mut target_url = novel_reader_content_url(item_id);
    let (y, state) = if ecdh {
        // `advanced=1` is how the app signals ECDH to upstream
        // (EncryptSetting.useECDH serializes as `advanced`).
        target_url.push_str("&advanced=1");
        let (y, state) = crate::upstream::ecdh::generate_y()
            .map_err(|e| ApiError::Internal(format!("generate ecdh y: {e}")))?;
        (y, ContentKeyExchange::Ecdh(state))
    } else {
        let (y, state) =
            generate_y().map_err(|e| ApiError::Internal(format!("generate dh y: {e}")))?;
        (y, ContentKeyExchange::Dh(state))
    };
    let up = Upstream::new(ctx.up.clone());
    let (raw, headers) = up
        .raw_with_headers(&UpstreamRequestSpec {
            mode: UpstreamMode::Signed,
            raw_url: Some(target_url),
            headers: novel_reader_content_headers(&y),
            ..Default::default()
        })
        .await?;
    set_content_in_place(&raw, &headers, &state).await
}
