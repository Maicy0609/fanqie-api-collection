//! REST path matching. Port of `router.go` `matchRESTPath`.
//!
//! Every request must address an endpoint through its `/api/v1/...` path; the
//! legacy `?api=<name>` query form is not honored.

use super::{Params, INTERNAL_DEVICE_PIN_KEY};

pub struct RouteMatch {
    pub api: &'static str,
    pub params: Params,
}

fn set_query_alias(q: &mut Params, target: &str, alias: &str) {
    if !q.get_str(target).is_empty() {
        return;
    }
    let v = q.get_str(alias);
    if !v.is_empty() {
        q.set(target, v);
    }
}

pub fn match_rest_path(path: &str, query: &Params) -> Option<RouteMatch> {
    let path = path.strip_suffix('/').unwrap_or(path);
    let rest = path.strip_prefix("/api/v1/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.is_empty() || parts[0].is_empty() {
        return None;
    }
    let tail = &parts[1..];
    match parts[0] {
        "chapters" => match_chapters(tail, query),
        "books" => match_books(tail, query),
        "novels" => match_novels(tail, query),
        "search" => match_search(tail, query),
        "shuqi" => match_shuqi(tail, query),
        "category" => match_category(tail, query),
        "booklists" => match_booklists(tail, query),
        "audio" => match_audio(tail, query),
        "authors" => match_authors(tail, query),
        "manga" => match_manga(tail, query),
        "reader" => match_reader(tail, query),
        "videos" => match_videos(tail, query),
        "series" => match_series(tail, query),
        "recommend" => match_recommend(tail, query),
        "rank" => match_rank(tail, query),
        "items" => match_items(tail, query),
        "comments" => match_comments(tail, query),
        "forum-id" => Some(RouteMatch {
            api: "forum_id",
            params: query.clone(),
        }),
        "interact-novels" => match_interact_novels(tail, query),
        _ => None,
    }
}

fn match_chapters(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    let mut p = q.clone();
    match parts[0] {
        "batch" => {
            p.set("api_type", "batch");
            return Some(RouteMatch {
                api: "content",
                params: p,
            });
        }
        // 批量章节信息（独立维护新增，协议事实引 ui70/novel-core
        // 8828951 审计）：`infos` 是保留段，不能被当成 item_id 落到
        // 单章正文。静态段必须先于 id 段拦截。
        "infos" => {
            if parts.len() == 1 {
                return Some(RouteMatch {
                    api: "chapter_infos",
                    params: p,
                });
            }
            return None;
        }
        "full" => {
            return Some(RouteMatch {
                api: "full",
                params: p,
            })
        }
        _ => {}
    }

    let id = parts[0];
    if parts.len() == 1 {
        p.set("item_ids", id);
        return Some(RouteMatch {
            api: "content",
            params: p,
        });
    }
    match parts[1] {
        // 短剧：/api/v1/series/:id/... （官方短剧 ID 是 series id）
        "novel" => {
            p.set("item_ids", id);
            p.set("api_type", "novel");
            Some(RouteMatch {
                api: "content",
                params: p,
            })
        }
        "toutiao" => {
            p.set("item_ids", id);
            Some(RouteMatch {
                api: "toutiao",
                params: p,
            })
        }
        "timeline" => {
            p.set("item_id", id);
            Some(RouteMatch {
                api: "audio_timeline",
                params: p,
            })
        }
        // 听书与正文的同步映射（官方 AudioTimePointResponse）：
        // 按音频毫秒直出「第几段第几个字符」，是听书高亮的唯一数据源。
        //
        // 少了这一条，Dart 侧的 /chapters/{id}/timepoints 会 404 —— 高亮整片
        // 不亮，而且没有任何报错，看起来就像「这本书没有时间轴」。
        "timepoints" => {
            p.set("item_id", id);
            Some(RouteMatch {
                api: "audio_timepoint",
                params: p,
            })
        }
        "reviews" => {
            p.set("item_id", id);
            Some(RouteMatch {
                api: "idea_list",
                params: p,
            })
        }
        "paragraphs" => {
            if parts.len() >= 4 {
                p.set("item_id", id);
                p.set("para_index", parts[2]);
                match parts[3] {
                    "reviews" | "short-reviews" => Some(RouteMatch {
                        api: "idea_list",
                        params: p,
                    }),
                    // 段评正文（独立维护新增）：para_id 是正文
                    // `<p idx="N">` 的段落 ID，不是序号；旧
                    // reviews/short-reviews 仍回 idea 计数 map。
                    "comments" => {
                        p.set("para_id", parts[2]);
                        Some(RouteMatch {
                            api: "paragraph_reviews",
                            params: p,
                        })
                    }
                    _ => None,
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

fn match_books(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    // books/batch 已于 2026-12-25 砍除（多配方 + 已保存 Cookie
    // 注入后上游仍空响应，见 docs/API.md 书籍节）：保留段显式
    // 404，不被当成 book_id 落到单本详情白打上游。
    if parts.len() == 1 && parts[0] == "batch" {
        return None;
    }
    let id = parts[0];
    let mut p = q.clone();
    p.set("book_id", id);

    if parts.len() == 1 {
        return Some(RouteMatch {
            api: "book_detail_legacy",
            params: p,
        });
    }
    match parts[1] {
        "directory" => {
            if parts.len() >= 3 {
                match parts[2] {
                    "novel" => {
                        p.set("api_type", "novel");
                        return Some(RouteMatch {
                            api: "directory",
                            params: p,
                        });
                    }
                    "fanqie" => {
                        return Some(RouteMatch {
                            api: "book",
                            params: p,
                        })
                    }
                    _ => {}
                }
            }
            Some(RouteMatch {
                api: "directory",
                params: p,
            })
        }
        "detail" | "tones" | "video-match" => Some(RouteMatch {
            api: match parts[1] {
                "detail" => "book_detail_legacy",
                "tones" => "tones",
                _ => "reader_video_match",
            },
            params: p,
        }),
        "comments" => Some(RouteMatch {
            api: "book_comments_legacy",
            params: p,
        }),
        "share" => Some(RouteMatch {
            api: "book_share",
            params: p,
        }),
        // 短剧剧评与弹幕走 `/api/v1/series/...` / `/api/v1/videos/...`，
        // 见 `match_series` / `match_videos`。
        "reviews" => Some(RouteMatch {
            api: "book_reviews",
            params: p,
        }),
        "chapters" => {
            if parts.len() >= 3 && parts[2] == "summary" {
                Some(RouteMatch {
                    api: "chapter_summary",
                    params: p,
                })
            } else {
                None
            }
        }
        "related" => Some(RouteMatch {
            api: "related",
            params: p,
        }),
        // P2 #13/#15 book-scoped discovery reads (discovery.rs).
        "rank" => Some(RouteMatch {
            api: "book_rank",
            params: p,
        }),
        "related-book" => Some(RouteMatch {
            api: "book_related_book",
            params: p,
        }),
        "update-info" => Some(RouteMatch {
            api: "book_update_query",
            params: p,
        }),
        "extra" => Some(RouteMatch {
            api: "book_extra",
            params: p,
        }),
        "strategy" => Some(RouteMatch {
            api: "reader_strategy",
            params: p,
        }),
        "last-page" => Some(RouteMatch {
            api: "book_last_page",
            params: p,
        }),
        "good-comments" => Some(RouteMatch {
            api: "book_good_comments",
            params: p,
        }),
        "widget" => Some(RouteMatch {
            api: "book_widget",
            params: p,
        }),
        "name" => Some(RouteMatch {
            api: "book_name",
            params: p,
        }),
        "related-video" => Some(RouteMatch {
            api: "book_related_video",
            params: p,
        }),
        _ => None,
    }
}

fn match_novels(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    let mut p = q.clone();
    p.set("post_id", parts[0]);
    Some(RouteMatch {
        api: "novel_detail",
        params: p,
    })
}

fn match_search(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    let mut p = q.clone();
    if parts.is_empty() {
        return Some(RouteMatch {
            api: "search",
            params: p,
        });
    }
    match parts[0] {
        "fanqie" => {
            p.set("search_type", "fanqie");
            set_query_alias(&mut p, "query", "q");
            Some(RouteMatch {
                api: "search",
                params: p,
            })
        }
        "suggest" => {
            set_query_alias(&mut p, "keyword", "q");
            Some(RouteMatch {
                api: "search_predict",
                params: p,
            })
        }
        "hot" => Some(RouteMatch {
            api: "hot_search",
            params: p,
        }),
        "cue" => Some(RouteMatch {
            api: "search_cue",
            params: p,
        }),
        // P2 #12 搜索增强 + #11 AI 搜索（独立维护新增）：单段面与
        // ai / ai-dict 两级面，多余路径段一律 404 不猜测。
        "full-content" => search_surface("search_full_content", parts, p),
        "reader-content" => search_surface("search_reader_content", parts, p),
        "after-read" => search_surface("search_after_read", parts, p),
        "hot-tag" => search_surface("search_hot_tag", parts, p),
        "topic-suggest" => search_surface("search_topic_suggest", parts, p),
        "vision" => search_surface("search_vision", parts, p),
        "baike-landing" => search_surface("search_baike_landing", parts, p),
        "user-info" => search_surface("search_user_info", parts, p),
        "ai" => match parts.get(1).copied().unwrap_or("") {
            "common" => search_surface("ai_search_common", &parts[1..], p),
            "conversation-info" => search_surface("ai_search_conversation_info", &parts[1..], p),
            "latest-messages" => search_surface("ai_search_latest_messages", &parts[1..], p),
            "load-more-messages" => search_surface("ai_search_load_more_messages", &parts[1..], p),
            "post-chat-event" => search_surface("ai_search_post_chat_event", &parts[1..], p),
            "im-chat-event" => search_surface("ai_search_im_chat_event", &parts[1..], p),
            "clear-messages" => search_surface("ai_search_clear_messages", &parts[1..], p),
            "delete-message-range" => {
                search_surface("ai_search_delete_message_range", &parts[1..], p)
            }
            "update-feedback" => search_surface("ai_search_update_feedback", &parts[1..], p),
            "answer-card" => search_surface("ai_answer_card_stream", &parts[1..], p),
            _ => None,
        },
        "ai-dict" => match parts.get(1).copied().unwrap_or("") {
            "guess-query" => search_surface("ai_dict_guess_query", &parts[1..], p),
            "content-feedback" => search_surface("ai_dict_content_feedback", &parts[1..], p),
            _ => None,
        },
        _ => None,
    }
}

/// 搜索增强/AI 面只认恰好命中的段数，尾巴多一段即 404。
fn search_surface(api: &'static str, parts: &[&str], params: Params) -> Option<RouteMatch> {
    if parts.len() == 1 {
        Some(RouteMatch { api, params })
    } else {
        None
    }
}

/// 书旗数据源：`/api/v1/shuqi/{search|book|toc|chapter}`。
///
/// 参数全部走 query，不占用更多路径段 —— 书旗的 bookId/chapterId 本身就是
/// 纯数字，做成路径参数只会和番茄的 `books`/`chapters` 语义混淆。
fn match_shuqi(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    let api = match parts[0] {
        "search" => "shuqi_search",
        "book" => "shuqi_book",
        "toc" => "shuqi_toc",
        "chapter" => "shuqi_chapter",
        _ => return None,
    };
    Some(RouteMatch {
        api,
        params: q.clone(),
    })
}

fn match_audio(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    let mut p = q.clone();
    if parts[0] == "play" {
        return Some(RouteMatch {
            api: "audio_play",
            params: p,
        });
    }
    // 听书/TTS 增强（P2 #17，独立维护新增）：静态段先于 books/{id} 拦截。
    match parts[0] {
        "batch-play" => {
            if parts.len() != 1 {
                return None;
            }
            return Some(RouteMatch {
                api: "audio_batch_play",
                params: p,
            });
        }
        "playurl" => {
            if parts.len() != 1 {
                return None;
            }
            return Some(RouteMatch {
                api: "audio_playurl",
                params: p,
            });
        }
        "ttsinfo" => {
            if parts.len() != 1 {
                return None;
            }
            return Some(RouteMatch {
                api: "audio_ttsinfo",
                params: p,
            });
        }
        "streamtts" => {
            if parts.len() == 2 {
                return match parts[1] {
                    "item" => Some(RouteMatch {
                        api: "audio_streamtts_item",
                        params: p,
                    }),
                    "template" => Some(RouteMatch {
                        api: "audio_streamtts_template",
                        params: p,
                    }),
                    _ => None,
                };
            }
            return None;
        }
        _ => {}
    }
    if parts[0] == "wkcontent" && parts.len() >= 2 {
        p.set("item_ids", parts[1]);
        return Some(RouteMatch {
            api: "wkcontent",
            params: p,
        });
    }
    if parts[0] == "books" && parts.len() >= 2 {
        p.set("book_id", parts[1]);
        if parts.len() == 2 {
            return Some(RouteMatch {
                api: "audio_book_detail",
                params: p,
            });
        }
        if parts.len() >= 4 && parts[2] == "chapters" {
            p.set("chapter_id", parts[3]);
            return Some(RouteMatch {
                api: "audio_chapter_info",
                params: p,
            });
        }
    }
    None
}

fn match_authors(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    let mut p = q.clone();
    p.set("author_id", parts[0]);
    if parts.len() == 1 {
        return Some(RouteMatch {
            api: "author_info",
            params: p,
        });
    }
    if parts[1] == "bookshelf" {
        return Some(RouteMatch {
            api: "author_bookshelf",
            params: p,
        });
    }
    None
}

fn match_manga(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    let mut p = q.clone();
    if parts[0] == "videos" && parts.len() >= 2 {
        p.set("pseries_id", parts[1]);
        return Some(RouteMatch {
            api: "pseries",
            params: p,
        });
    }
    // 漫画增强（P2 #16，独立维护新增）：保留段先于 item_ids 拦截，
    // 不能被当成章节 id 落到漫画正文。
    match parts[0] {
        "books" => {
            if parts.len() == 3 && parts[2] == "detail" {
                p.set("book_id", parts[1]);
                return Some(RouteMatch {
                    api: "comic_detail",
                    params: p,
                });
            }
            return None;
        }
        "conf" => {
            if parts.len() != 1 {
                return None;
            }
            return Some(RouteMatch {
                api: "comic_conf",
                params: p,
            });
        }
        "multi-full-image" => {
            if parts.len() != 1 {
                return None;
            }
            return Some(RouteMatch {
                api: "comic_multi_full_image",
                params: p,
            });
        }
        "recommend" => {
            if parts.len() != 1 {
                return None;
            }
            return Some(RouteMatch {
                api: "comic_recommend",
                params: p,
            });
        }
        _ => {}
    }
    p.set("item_ids", parts[0]);
    Some(RouteMatch {
        api: "manga",
        params: p,
    })
}

/// 阅读器面（独立维护新增）：字体 `/api/v1/reader/font[/types]`（P2 #17）
/// 与工具只读面 dictionary/bookcard/highlight（P2 #18）共用 `/reader`
/// 前缀，合并为单一入口；工具写面走账号域
/// `/api/v1/account/fanqie/reader/*`，不在公开路由表里。
fn match_reader(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    match parts[0] {
        "dictionary" => (parts.len() == 1).then(|| RouteMatch {
            api: "reader_dictionary",
            params: q.clone(),
        }),
        "bookcard" => (parts.len() == 1).then(|| RouteMatch {
            api: "reader_bookcard",
            params: q.clone(),
        }),
        "highlight" => (parts.len() == 1).then(|| RouteMatch {
            api: "reader_highlight",
            params: q.clone(),
        }),
        "font" => {
            if parts.len() == 1 {
                return Some(RouteMatch {
                    api: "reader_font",
                    params: q.clone(),
                });
            }
            if parts.len() == 2 && parts[1] == "types" {
                return Some(RouteMatch {
                    api: "reader_font_types",
                    params: q.clone(),
                });
            }
            None
        }
        _ => None,
    }
}

fn match_videos(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    // 续看 AB 配置（独立维护新增，P2 #20）：保留段，不能被当成
    // video_id 落到取流。
    if parts.len() == 1 && parts[0] == "continue-watch-ab" {
        return Some(RouteMatch {
            api: "video_continue_watch_ab",
            params: q.clone(),
        });
    }
    let mut p = q.clone();
    if parts.len() == 2 && parts[1] == "recommend-book" {
        p.set("video_id", parts[0]);
        return Some(RouteMatch {
            api: "video_recommend_book",
            params: p,
        });
    }
    if parts.len() == 2 && parts[1] == "feedback-info" {
        p.set("video_id", parts[0]);
        return Some(RouteMatch {
            api: "video_feedback_info",
            params: p,
        });
    }
    if parts.len() >= 2 && parts[1] == "detail" {
        p.set("series_id", parts[0]);
        return Some(RouteMatch {
            api: "video_detail",
            params: p,
        });
    }
    // 弹幕取数以 vid 为 group_id（官方 `DanmakuRequestHelper.java:303,318`），
    // 剧集 id 只是在 business_param 里当 book_id，所以两者都进 params。
    if parts.len() >= 2 && parts[1] == "danmaku" {
        p.set("vid", parts[0]);
        // 发弹幕走 `comment/add`，与取数分开。
        if parts.len() >= 3 && parts[2] == "add" {
            p.set("mode", "danmaku");
            return Some(RouteMatch {
                api: "playlet_comment_add",
                params: p,
            });
        }
        return Some(RouteMatch {
            api: "playlet_danmaku",
            params: p,
        });
    }

    p.set("video_id", parts[0]);
    Some(RouteMatch {
        api: "video",
        params: p,
    })
}

fn match_series(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    // 批量剧集详情（独立维护新增，上游冻结基线没有）：`batch` 是保留段，
    // 不能被当成 series_id 落到单条详情（上游会回 100001）。
    if parts.len() == 1 && parts[0] == "batch" {
        return Some(RouteMatch {
            api: "series_batch",
            params: q.clone(),
        });
    }
    let mut p = q.clone();
    p.set("series_id", parts[0]);
    if parts.len() == 2 && parts[1] == "related" {
        return Some(RouteMatch {
            api: "series_related",
            params: p,
        });
    }
    // 短剧剧评（`gx1/m.java:168-181`）与短剧分享
    // （`m0.java:938-957`，`share_type=7`）。
    if parts.len() >= 2 {
        match parts[1] {
            // 发评论与读评论同一条上游，但本地分成两个路由：POST 的
            // `comments/add` 走写入（`comment/add/v1/`），`comments` 走列表。
            "comments" => {
                if parts.len() == 4 && parts[3] == "replies" {
                    p.set("comment_id", parts[2]);
                    return Some(RouteMatch {
                        api: "playlet_comment_replies",
                        params: p,
                    });
                }
                if parts.len() >= 3 && parts[2] == "add" {
                    // Series route is always a comment; danmaku has its
                    // own route and must not be reachable by query mode.
                    p.set("mode", "comment");
                    return Some(RouteMatch {
                        api: "playlet_comment_add",
                        params: p,
                    });
                }
                return Some(RouteMatch {
                    api: "playlet_comments",
                    params: p,
                });
            }
            // 热评与右栏评论计数（`a13/w.java:563-599`）：剧集场景下
            // group_id 取 vid（调用方给），没有 vid 时退回剧集 id。
            "hot-comments" => {
                return Some(RouteMatch {
                    api: "playlet_hot_comments",
                    params: p,
                })
            }
            "share" => {
                // 官方把 seriesId 同时放在 `album_id` 与 `group_id`。
                p.set("group_id", parts[0]);
                if p.get_str("album_id").is_empty() {
                    p.set("album_id", parts[0]);
                }
                return Some(RouteMatch {
                    api: "playlet_share",
                    params: p,
                });
            }
            // 互动剧集（独立维护新增，P2 #19）：未知子段显式 404，
            // 不落到下面的剧集详情兜底。
            "interactive" => {
                return match parts.get(2).copied() {
                    None => Some(RouteMatch {
                        api: "interactive_series",
                        params: p,
                    }),
                    Some("point") if parts.len() == 3 => Some(RouteMatch {
                        api: "interactive_series_point",
                        params: p,
                    }),
                    Some("backpack") if parts.len() == 3 => Some(RouteMatch {
                        api: "interactive_series_backpack",
                        params: p,
                    }),
                    Some("ad-strategy") if parts.len() == 3 => Some(RouteMatch {
                        api: "interactive_series_ad_strategy",
                        params: p,
                    }),
                    Some("action") if parts.len() == 3 => Some(RouteMatch {
                        api: "interactive_series_action",
                        params: p,
                    }),
                    Some("progress") if parts.len() == 4 && parts[3] == "reset" => {
                        Some(RouteMatch {
                            api: "interactive_series_progress_reset",
                            params: p,
                        })
                    }
                    _ => None,
                };
            }
            _ => {}
        }
    }
    Some(RouteMatch {
        api: "video_detail",
        params: p,
    })
}

fn match_recommend(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() || parts[0] == "homepage" {
        return Some(RouteMatch {
            api: "homepage_recommend",
            params: q.clone(),
        });
    }
    if parts[0] == "series-feed" {
        return Some(RouteMatch {
            api: "series_feed",
            params: q.clone(),
        });
    }
    // 开屏/首页「继续阅读」推荐（官方 `read_progress/recommend`）。
    if parts[0] == "read-progress" {
        return Some(RouteMatch {
            api: "progress_recommend",
            params: q.clone(),
        });
    }
    if parts[0] == "ugc-stories" {
        return Some(RouteMatch {
            api: "ugc_stories",
            params: q.clone(),
        });
    }
    // 服务端频道表（`BookstoreTabData.title` / `tab_type`）。
    if parts[0] == "channels" {
        return Some(RouteMatch {
            api: "channel_tabs",
            params: q.clone(),
        });
    }
    None
}

fn match_rank(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    // Reserved segments (P2 #13): not rank_ids, must not fall through
    // to rank_data with a guessed cell id.
    if parts.len() == 1 {
        match parts[0] {
            "random" => {
                return Some(RouteMatch {
                    api: "ranklist_random",
                    params: q.clone(),
                })
            }
            "sequence" => {
                return Some(RouteMatch {
                    api: "ranklist_sequence",
                    params: q.clone(),
                })
            }
            _ => {}
        }
    }
    let mut p = q.clone();
    p.set("rank_id", parts[0]);
    Some(RouteMatch {
        api: "rank_data",
        params: p,
    })
}

fn match_items(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    let mut p = q.clone();
    p.set("item_ids", parts[0]);
    Some(RouteMatch {
        api: "item_info",
        params: p,
    })
}

fn match_comments(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return None;
    }
    let mut p = q.clone();
    // 复制链接的短链兜底（`LinkShareItem.java:86-104`）。
    if parts[0] == "short-url" {
        return Some(RouteMatch {
            api: "share_short_url",
            params: p,
        });
    }
    if parts.len() < 2 {
        return None;
    }
    p.set("comment_id", parts[0]);
    if parts[1] == "replies" {
        return Some(RouteMatch {
            api: "comment_replies",
            params: p,
        });
    }
    // 点赞/回复短剧评论（`social/t.java:803-831`、`nx1/d.java:217-231`）。
    match parts[1] {
        "digg" => Some(RouteMatch {
            api: "playlet_comment_digg",
            params: p,
        }),
        "reply" => Some(RouteMatch {
            api: "playlet_comment_reply",
            params: p,
        }),
        _ => None,
    }
}

/// Category discovery reads (P2 #13/#14). Bare `/category` keeps the
/// existing front page; named tails are the new lists. Unknown tails
/// 404 instead of silently answering the front page.
fn match_category(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.is_empty() {
        return Some(RouteMatch {
            api: "category_front",
            params: q.clone(),
        });
    }
    if parts.len() != 1 {
        return None;
    }
    let api = match parts[0] {
        "list" => "category_list",
        "newbooklist" => "category_newbooklist",
        "newlist" => "category_newlist",
        "daily-ranklist" => "category_daily_ranklist",
        "landing" => "category_landing",
        "cell" => "category_cell",
        "video-info" => "category_video_info",
        "booklist" => "category_booklist",
        _ => return None,
    };
    Some(RouteMatch {
        api,
        params: q.clone(),
    })
}

/// 互动小说（独立维护新增，P2 #19）：列表/配置/批量信息，参数走 query。
fn match_interact_novels(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    let api = match parts {
        [] => "interact_novel_list",
        ["conf"] => "interact_novel_conf",
        ["multi-info"] => "interact_novel_multi_info",
        _ => return None,
    };
    Some(RouteMatch {
        api,
        params: q.clone(),
    })
}

/// One UGC booklist by id (P2 #14 read side).
fn match_booklists(parts: &[&str], q: &Params) -> Option<RouteMatch> {
    if parts.len() != 1 {
        return None;
    }
    let mut p = q.clone();
    p.set("booklist_id", parts[0]);
    Some(RouteMatch {
        api: "booklist_get",
        params: p,
    })
}
/// Router-level device pinning helper (see `device_session.go`).
pub async fn pin_from_session(q: &mut Params, pool: &crate::device::DevicePool) -> Option<String> {
    let session_id = q.get_str("session_id");
    let pin = super::session::device_key_from_session(&session_id, pool).await?;
    q.set(INTERNAL_DEVICE_PIN_KEY, pin.clone());
    Some(pin)
}
