//! Category / ranklist / booklist / book-auxiliary read endpoints
//! (independent maintenance, P2 #13-#15).
//!
//! Upstream paths are facts from static string extraction of the official
//! 7.4.7.32 APK (`com.dragon.read`, dex strings only; no code copied, the
//! app was not run). Only path existence is evidenced that way: request
//! parameter names below follow the analogous existing handlers
//! (category front / rank / related) and are NOT live-verified. Every
//! caller parameter is bounded locally before anything is forwarded;
//! out-of-range values get a local 400 and no upstream call. Responses
//! pass through unchanged. Booklist writes live in `account_write`
//! (default off, `--account=write`).

use futures::future::BoxFuture;
use serde_json::Value;

use crate::endpoints::base::{
    dragon_read_headers, reading724_params, Upstream, UpstreamMode, UpstreamRequestSpec,
    HOST_FQNOVEL,
};
use crate::endpoints::{Ctx, Params, Server};
use crate::error::{ApiError, ApiResult};

/// Which caller parameters one route forwards upstream. Anything not
/// listed is ignored (the router-wide convention for unknown params);
/// anything listed is validated before forwarding.
#[derive(Clone, Copy, Default)]
struct Spec {
    path: &'static str,
    book_id: bool,
    booklist_id: bool,
    category_id: bool,
    require_category_id: bool,
    gender: bool,
    category_tab: bool,
    algo_type: bool,
    genre_tab: bool,
    paging: bool,
}

fn bad(message: &str) -> ApiError {
    ApiError::BadRequest(message.to_string())
}

/// Numeric upstream id: 1-19 ASCII digits, positive. Same bound the
/// account-write surface applies, so a malformed id never reaches
/// upstream under the pooled device identity.
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 19
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.bytes().any(|b| b != b'0')
}

fn bounded_int(value: &str, min: i64, max: i64, name: &str) -> ApiResult<String> {
    let parsed: i64 = value
        .parse()
        .map_err(|_| bad(&format!("{name} 参数必须是整数")))?;
    if !(min..=max).contains(&parsed) {
        return Err(bad(&format!("{name} 参数超出允许范围")));
    }
    Ok(parsed.to_string())
}

fn set_param(params: &mut Vec<(String, String)>, key: &str, value: &str) {
    params.retain(|(k, _)| k != key);
    params.push((key.to_string(), value.to_string()));
}

async fn run(ctx: &Ctx, params: &Params, spec: Spec) -> ApiResult<Value> {
    // Read every documented name literally (docs checker scans these);
    // only the spec's allowlist is validated and forwarded.
    let book_id = params.get_str("book_id");
    let booklist_id = params.get_str("booklist_id");
    let category_id = params.get_str("category_id");
    let gender = params.get_str("gender");
    let category_tab = params.get_str("category_tab");
    let algo_type = params.get_str("algo_type");
    let genre_tab = params.get_str("genre_tab");
    let offset = params.get_str("offset");
    let count = params.get_str("count");

    let mut query = reading724_params();
    if spec.book_id {
        if !valid_id(&book_id) {
            return Err(bad("缺少参数 book_id 或不是数字 id"));
        }
        set_param(&mut query, "book_id", &book_id);
    }
    if spec.booklist_id {
        if !valid_id(&booklist_id) {
            return Err(bad("缺少参数 booklist_id 或不是数字 id"));
        }
        set_param(&mut query, "booklist_id", &booklist_id);
    }
    if spec.category_id {
        if category_id.is_empty() {
            if spec.require_category_id {
                return Err(bad("缺少参数 category_id"));
            }
        } else if !valid_id(&category_id) {
            return Err(bad("category_id 参数必须是数字 id"));
        } else {
            set_param(&mut query, "category_id", &category_id);
        }
    }
    if spec.gender && !gender.is_empty() {
        set_param(&mut query, "gender", &bounded_int(&gender, 0, 2, "gender")?);
    }
    if spec.category_tab && !category_tab.is_empty() {
        set_param(
            &mut query,
            "category_tab",
            &bounded_int(&category_tab, 1, 2, "category_tab")?,
        );
    }
    if spec.algo_type && !algo_type.is_empty() {
        set_param(
            &mut query,
            "algo_type",
            &bounded_int(&algo_type, 0, 1000, "algo_type")?,
        );
    }
    if spec.genre_tab && !genre_tab.is_empty() {
        set_param(
            &mut query,
            "genre_tab",
            &bounded_int(&genre_tab, 0, 16, "genre_tab")?,
        );
    }
    if spec.paging {
        let offset = if offset.is_empty() {
            "0".to_string()
        } else {
            bounded_int(&offset, 0, 10_000, "offset")?
        };
        let count = if count.is_empty() {
            "20".to_string()
        } else {
            bounded_int(&count, 1, 100, "count")?
        };
        set_param(&mut query, "offset", &offset);
        set_param(&mut query, "count", &count);
    }

    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: HOST_FQNOVEL.to_string(),
            path: spec.path.to_string(),
            params: query,
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await
}

macro_rules! handler {
    ($name:ident, $spec:expr) => {
        fn $name<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
            Box::pin(async move { run(ctx, params, $spec).await })
        }
    };
}

const CATEGORY: Spec = Spec {
    path: "",
    book_id: false,
    booklist_id: false,
    category_id: true,
    require_category_id: false,
    gender: true,
    category_tab: true,
    algo_type: false,
    genre_tab: false,
    paging: true,
};
const BOOK: Spec = Spec {
    path: "",
    book_id: true,
    booklist_id: false,
    category_id: false,
    require_category_id: false,
    gender: false,
    category_tab: false,
    algo_type: false,
    genre_tab: false,
    paging: false,
};
const BOOK_PAGED: Spec = Spec {
    paging: true,
    ..BOOK
};

// #13 category / ranklist
handler!(
    category_list,
    Spec {
        path: "/reading/bookapi/category/list/v",
        ..CATEGORY
    }
);
handler!(
    category_newbooklist,
    Spec {
        path: "/reading/bookapi/category/newbooklist/v",
        ..CATEGORY
    }
);
handler!(
    category_newlist,
    Spec {
        path: "/reading/bookapi/category/newlist/v",
        ..CATEGORY
    }
);
handler!(
    category_daily_ranklist,
    Spec {
        path: "/reading/bookapi/category_daily_ranklist/v",
        ..CATEGORY
    }
);
handler!(
    ranklist_random,
    Spec {
        path: "/reading/bookapi/ranklist/random/v",
        algo_type: true,
        genre_tab: true,
        ..CATEGORY
    }
);
handler!(
    ranklist_sequence,
    Spec {
        path: "/reading/bookapi/ranklist/sequence/v",
        algo_type: true,
        genre_tab: true,
        ..CATEGORY
    }
);
handler!(
    book_rank,
    Spec {
        path: "/reading/bookapi/detail/rank/v",
        ..BOOK
    }
);
handler!(
    category_landing,
    Spec {
        path: "/reading/bookapi/new_category/landing/v",
        require_category_id: true,
        ..CATEGORY
    }
);
handler!(
    category_cell,
    Spec {
        path: "/reading/bookapi/new_category/cell/v",
        require_category_id: true,
        ..CATEGORY
    }
);
handler!(
    category_video_info,
    Spec {
        path: "/reading/bookapi/new_category/video/info/v",
        ..CATEGORY
    }
);

// #14 booklist (reads; writes are account-gated in account_write)
handler!(
    category_booklist,
    Spec {
        path: "/reading/bookapi/category/booklist/v",
        ..CATEGORY
    }
);
handler!(
    booklist_get,
    Spec {
        path: "/reading/ugc/booklist/get/v",
        book_id: false,
        booklist_id: true,
        category_id: false,
        require_category_id: false,
        gender: false,
        category_tab: false,
        algo_type: false,
        genre_tab: false,
        paging: true,
    }
);

// #15 book auxiliary
handler!(
    book_update_query,
    Spec {
        path: "/reading/bookapi/book_update/query/v",
        ..BOOK
    }
);
handler!(
    book_extra,
    Spec {
        path: "/reading/bookapi/book_extra/v",
        ..BOOK
    }
);
handler!(
    book_last_page,
    Spec {
        path: "/reading/bookapi/last_page/detail/",
        ..BOOK
    }
);
handler!(
    book_good_comments,
    Spec {
        path: "/reading/bookapi/good_comment/book/",
        ..BOOK_PAGED
    }
);
handler!(
    book_widget,
    Spec {
        path: "/reading/bookapi/widgets/book/",
        ..BOOK
    }
);
handler!(
    book_name,
    Spec {
        path: "/reading/bookapi/bookname/v",
        ..BOOK
    }
);
handler!(
    book_related_book,
    Spec {
        path: "/reading/bookapi/detail/related_book/v",
        ..BOOK_PAGED
    }
);

pub fn register(s: &mut Server) {
    s.add_route("category_list", category_list);
    s.add_route("category_newbooklist", category_newbooklist);
    s.add_route("category_newlist", category_newlist);
    s.add_route("category_daily_ranklist", category_daily_ranklist);
    s.add_route("ranklist_random", ranklist_random);
    s.add_route("ranklist_sequence", ranklist_sequence);
    s.add_route("book_rank", book_rank);
    s.add_route("category_landing", category_landing);
    s.add_route("category_cell", category_cell);
    s.add_route("category_video_info", category_video_info);
    s.add_route("category_booklist", category_booklist);
    s.add_route("booklist_get", booklist_get);
    s.add_route("book_update_query", book_update_query);
    s.add_route("book_extra", book_extra);
    s.add_route("book_last_page", book_last_page);
    s.add_route("book_good_comments", book_good_comments);
    s.add_route("book_widget", book_widget);
    s.add_route("book_name", book_name);
    s.add_route("book_related_book", book_related_book);
}
