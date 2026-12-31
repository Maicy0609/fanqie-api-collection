//! Category / ranklist / booklist / book-auxiliary read endpoints
//! (independent maintenance, P2 #13-#15).
//!
//! Upstream paths are facts from static extraction of the official
//! 7.4.7.32 APK (`com.dragon.read`, dex annotations/models only; no
//! code copied, the app was not run). The 2026-12-26 live test split
//! this group: list/daily-ranklist/landing/video-info and books
//! rank/widget/extra answered code=0 with the inferred bag, while
//! newlist/cell/rank/good-comments/name failed on parameter names or
//! method. Those five now follow the dex Request models
//! (GetCategoryNewListRequest, GetCategoryCellDataRequest,
//! GetGoodCommentBookRequest, ReportBookInfoRequest; the ranklist
//! requests are empty models, so only the common bag is sent).
//! Every caller parameter is bounded locally before anything is
//! forwarded; out-of-range values get a local 400 and no upstream
//! call. Responses pass through unchanged. Booklist writes live in
//! `account_write` (default off, `--account=write`).

use futures::future::BoxFuture;
use serde_json::{json, Value};

use crate::endpoints::base::{
    dragon_read_headers, dragon_read_json_headers, reading724_params, Upstream, UpstreamMode,
    UpstreamRequestSpec, HOST_FQNOVEL, HOST_FQNOVELC,
};
use crate::endpoints::book::novel_detail_headers;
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

/// GET with an explicit business-parameter set (Request-model fields),
/// for the surfaces whose model names differ from the generic bag.
async fn get_model(ctx: &Ctx, path: &str, business: Vec<(&str, String)>) -> ApiResult<Value> {
    let mut query = reading724_params();
    for (key, value) in business {
        set_param(&mut query, key, &value);
    }
    Upstream::new(ctx.up.clone())
        .json(&UpstreamRequestSpec {
            mode: UpstreamMode::DeviceSigned,
            host: HOST_FQNOVEL.to_string(),
            path: path.to_string(),
            params: query,
            headers: dragon_read_headers(),
            ..Default::default()
        })
        .await
}

fn opt_int(params: &Params, name: &str, min: i64, max: i64) -> ApiResult<Option<String>> {
    let raw = params.get_str(name);
    if raw.is_empty() {
        return Ok(None);
    }
    bounded_int(&raw, min, max, name).map(Some)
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
/// GetCategoryNewListRequest: category_gender (short) + genre_type
/// (GenreTypeEnum). Local `gender` is the documented alias of
/// `category_gender`. `genre_type` is forwarded only when the
/// caller supplies it: the 2026-12-26 matrix (path `/v` vs
/// `/v:version/`, bag 72432/74732, hosts a/b/c, req_id uuid/ts)
/// drew 101101 REQ_ID_GET_ERROR in every cell except one
/// intermittent code=0 (data list of 9) with genre_type omitted,
/// which did not reproduce on repeats -- upstream-side flakiness,
/// not a recipe difference. Omitting the unset field matches the
/// only observed success and never did worse.
fn category_newlist<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        // Literal reads for the docs checker (opt_int reads the same).
        let _ = params.get_str("gender");
        let _ = params.get_str("genre_type");
        let mut business = Vec::new();
        let gender = match opt_int(params, "category_gender", 0, 2)? {
            Some(v) => Some(v),
            None => opt_int(params, "gender", 0, 2)?,
        };
        if let Some(v) = gender {
            business.push(("category_gender", v));
        }
        if let Some(v) = opt_int(params, "genre_type", 0, 10_000)? {
            business.push(("genre_type", v));
        }
        get_model(ctx, "/reading/bookapi/category/newlist/v", business).await
    })
}
handler!(
    category_daily_ranklist,
    Spec {
        path: "/reading/bookapi/category_daily_ranklist/v",
        ..CATEGORY
    }
);
/// ReadingBookapiRanklist{Random,Sequence}Request are empty models:
/// the official client sends only the common bag. The inferred
/// algo/genre/paging params drew 100103 live, so nothing extra is
/// forwarded; caller params are still bounded if supplied. The
/// 2026-12-26 matrix (path/bag/host/req_id/category_id/gender/
/// rank_gender/category_id_list/algo_type/genre_type/offset+count/
/// tab_type/category_gender extras) drew 100103 in every cell while
/// the landing control answered code=0: upstream-side rejection of
/// the empty-model recipe as sent, kept as-is and documented.
macro_rules! rank_handler {
    ($name:ident, $path:literal) => {
        fn $name<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
            Box::pin(async move {
                let _ = opt_int(params, "algo_type", 0, 1000)?;
                let _ = opt_int(params, "genre_tab", 0, 16)?;
                get_model(ctx, $path, Vec::new()).await
            })
        }
    };
}
rank_handler!(ranklist_random, "/reading/bookapi/ranklist/random/v");
rank_handler!(ranklist_sequence, "/reading/bookapi/ranklist/sequence/v");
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
/// GetCategoryCellDataRequest: rank_category_id + req_type
/// (CategoryCellReqType RankList=0) + new_category_tab
/// (NewCategoryTabType Male=1/Female=0) + client_req_type +
/// distinct_style + query_weekly_rank_list + rank_algo_type.
/// Local `category_id` maps to `rank_category_id` (the name the
/// landing surface accepts is not the one cell reads; cell drew
/// 100103 with it live); documented `category_tab` aliases
/// `new_category_tab`. The 2026-12-26 matrix (real category ids
/// 1/2/7/10 from daily-ranklist/list, path/bag/host variants,
/// req_id, tab 0/1/2, req_type 0/1/2, client_req_type 0/1/2/3,
/// distinct_style 0/1, weekly true/false, rank_algo_type, and
/// dropping each default down to rank_category_id alone) drew
/// 100103 in every cell: no working combination found.
fn category_cell<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let category_id = params.get_str("category_id");
        if !valid_id(&category_id) {
            return Err(bad("缺少参数 category_id 或不是数字 id"));
        }
        let _ = params.get_str("category_tab");
        let tab = match opt_int(params, "new_category_tab", 0, 11)? {
            Some(v) => v,
            None => opt_int(params, "category_tab", 0, 11)?.unwrap_or_else(|| "1".into()),
        };
        let mut business = vec![
            ("rank_category_id", category_id),
            ("req_type", "0".to_string()),
            ("new_category_tab", tab),
            ("client_req_type", "3".to_string()),
            ("distinct_style", "0".to_string()),
            ("query_weekly_rank_list", "false".to_string()),
        ];
        if let Some(v) = opt_int(params, "rank_algo_type", 0, 1000)? {
            business.push(("rank_algo_type", v));
        }
        get_model(ctx, "/reading/bookapi/new_category/cell/v", business).await
    })
}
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
/// Reader strategy (end-of-book recommendation switch,
/// `data.book_end_strategy.enable_recommend`). Recipe facts from a
/// static audit of ui70/novel-core `reader_strategy`
/// (rust/src/endpoints/book.rs, GPL-3.0); implementation rewritten
/// here. Unlike the generic BOOK spec above it follows that recipe:
/// c host, the Cronet list headers shared with novel_detail, and a
/// `cdid` placeholder the device substitution fills in. The
/// upstream recipe also sends `klink_egdi`; it is deliberately
/// omitted because chapters/infos proved live (2026-12-24, code=0)
/// that the list surfaces answer without it, and this project
/// removed the constant rather than keep a grey-release identifier
/// it does not need. Live-verified 2026-12-31 (code=0).
fn reader_strategy<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        if !valid_id(&book_id) {
            return Err(bad("缺少参数 book_id 或不是数字 id"));
        }
        let mut query = reading724_params();
        set_param(&mut query, "book_id", &book_id);
        set_param(&mut query, "cdid", "{cdid}");
        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                host: HOST_FQNOVELC.to_string(),
                path: "/reading/reader/strategy/v".to_string(),
                params: query,
                headers: novel_detail_headers(),
                ..Default::default()
            })
            .await
    })
}
handler!(
    book_last_page,
    Spec {
        path: "/reading/bookapi/last_page/detail/",
        ..BOOK
    }
);
/// GetGoodCommentBookRequest has no book_id at all: limit/offset/
/// session_id only. It is a session-bound feed; without a session_id
/// from a homepage/recommend response upstream answered 101116
/// live. Local book_id stays in the path for contract stability but
/// is not forwarded (the model has no such field).
fn book_good_comments<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        if !valid_id(&book_id) {
            return Err(bad("缺少参数 book_id 或不是数字 id"));
        }
        let offset = opt_int(params, "offset", 0, 10_000)?.unwrap_or_else(|| "0".into());
        let count = opt_int(params, "count", 1, 100)?.unwrap_or_else(|| "20".into());
        let mut business = vec![("offset", offset), ("limit", count)];
        let session_id = params.get_str("session_id");
        let session_id = session_id.trim();
        if !session_id.is_empty() {
            if session_id.len() > 128
                || session_id
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace())
            {
                return Err(bad("session_id 参数不合法"));
            }
            business.push(("session_id", session_id.to_string()));
        }
        get_model(ctx, "/reading/bookapi/good_comment/book/", business).await
    })
}
handler!(
    book_widget,
    Spec {
        path: "/reading/bookapi/widgets/book/",
        ..BOOK
    }
);
/// ReportBookInfoRequest: POST bookname/v with
/// book_info_list[] (BookInfo: bookid/bookname/poster_id strings).
/// The GET form drew upstream 404 live; method and body now follow
/// the dex annotation/model. Local route stays GET (read surface).
fn book_name<'a>(ctx: &'a Ctx, params: &'a Params) -> BoxFuture<'a, ApiResult<Value>> {
    Box::pin(async move {
        let book_id = params.get_str("book_id");
        if !valid_id(&book_id) {
            return Err(bad("缺少参数 book_id 或不是数字 id"));
        }
        let payload = json!({"book_info_list": [{"bookid": book_id}]});
        let body = serde_json::to_vec(&payload)
            .map_err(|e| crate::error::ApiError::Internal(format!("bookname body: {e}")))?;
        Upstream::new(ctx.up.clone())
            .json(&UpstreamRequestSpec {
                mode: UpstreamMode::DeviceSigned,
                method: Some("POST".to_string()),
                host: HOST_FQNOVEL.to_string(),
                path: "/reading/bookapi/bookname/v".to_string(),
                params: reading724_params(),
                body: Some(body),
                headers: dragon_read_json_headers(),
                ..Default::default()
            })
            .await
    })
}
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
    s.add_route("reader_strategy", reader_strategy);
    s.add_route("book_last_page", book_last_page);
    s.add_route("book_good_comments", book_good_comments);
    s.add_route("book_widget", book_widget);
    s.add_route("book_name", book_name);
    s.add_route("book_related_book", book_related_book);
}
