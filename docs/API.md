# API 参考

服务端登记了 125 个 API，本文列出 165 条路径，其中 1 条服务端契约路径由 HTTP 外壳直接回答。
多数业务响应保留上游 JSON 形状，但并非全部原样透传：服务端会注入签名、解密正文、
归一化部分媒体/音频字段、把媒体落盘成 `/src/...`，书旗与 account 路由还会返回本地
包装结构。客户端应以各节说明为准，不要假设所有字段都与上游逐字节一致。

## 通用约定

| 项 | 约定 |
|---|---|
| Base URL | `http://<host>:18921`（默认只监听 127.0.0.1） |
| 鉴权 | `Authorization: Bearer <token>` |
| 参数 | 业务参数主要走 **query string**；设备绑定 POST 也从 query 读参数。account 路由只接受 JSON body 且 query 必须为空 |
| 未知参数 | query 中通常忽略；account JSON 的未知字段会被拒绝 |
| 请求体 | 公开服务先缓冲最多 1 MiB，超限返回 `413`；account handler 的 16 KiB 上限或 query 非空返回 `400`；admin login/token body 上限 8 KiB，超限返回 `400` |
| 成功 | 通常 `200`。业务错误也常是 `200` + `code != 0`，要看 body |
| 常见本地错误 | `400` 参数错误、`401` 未鉴权、`403` account 路由已关闭、`404` 路径不存在、`405` 方法错误、`413` body 过大、`416` Range 不可满足、`429` 管理页登录限速/账号写限速、`500` 上游/解密失败、`502` 管理页补设备或部分 account 上游失败、`503` 未就绪/缺媒体密钥、`504` dispatch 超时 |
| 其它状态 | 媒体 Range 成功为 `206`；管理页登录/登出为 `204`；启用 `anti_crawler` 时未知路径可能 `302` 重定向 |
| 响应编码 | 默认紧凑 JSON、不压缩。`--gzip-json` 时按 `Accept-Encoding` 压缩大于 256 字节的 `application/json` |

核心内部取消结果是 `499`，但公开 HTTP 客户端断开连接时不会收到这个响应。路径里的
`{id}` 都是上游 id（通常为数字字符串），不是本地自增。

router 会去掉一个尾斜杠，部分 matcher 还会忽略额外尾段或回落到父 handler；这些是
兼容行为，不是稳定契约，客户端应使用本文列出的精确路径。核心 `/health` 也可经公开
监听器到达，但它是内部口径，探针请用 `/healthz` 与 `/readyz`。

## 鉴权例外

| 路径 | 规则 |
|---|---|
| `/healthz`、`/readyz` | 永远开放 |
| `/admin`、`/admin/` | 直接返回登录页面；`POST /admin/login` 用表单 token 换会话，`POST /admin/logout` 不要求已有会话 |
| `/admin/api/*` | 校验管理页登录会话，不接受 API Bearer token 代替会话 |
| `/metrics` | 默认要 token；`--anonymous-read` 时按当前实现会免 token |
| `/src`、`/src/*` | **永远**要凭证；额外接受 `?token=<token>`（`<img>`/`<video>` 发不了 header） |
| `/api/v1/account/*` | 永远要 token；用 `--account=off` / `FQ_ACCOUNT_ROUTES=0`（旧名，未设 `--account`/`FQ_ACCOUNT` 时生效） 关闭后返回 `403` |
| 账号写/个性化推荐（见账号节，共 24 条：21 条账号写 + 推荐三面） | **默认关闭**（会改账号状态，须显式开启），关时 `403`；`--account=write` / `FQ_ACCOUNT_WRITE=1`（旧名，未设 `--account`/`FQ_ACCOUNT` 时生效） 开启；`--anonymous-read` 绝不放行，`--account=off` 一并关闭。`--account` 三档默认 `read`（只读采集），旧开关 `--no-account-routes`/`--account-write` 已删除 |
| 登录绑定写路由（剧评/弹幕/回复/digg、互动 action/进度重置） | 永远要 token、必须 POST，且须 `--account=write` + 已保存 Cookie |
| 搜索/AI 上游 POST 面（vision、AI 会话读面与写面、ai-dict 反馈，见搜索节 †） | 永远要 token（`--anonymous-read` 不放行）、必须 POST；不注入 Cookie，不须 `--account=write` |
| 其余 dispatch 路径 | 默认要 token；`--anonymous-read` 时按路径放行，包括未知路径与核心 `/health`，不按方法判断只读 |

`?token=` 只在 `/src/*` 生效，打 API 路由会被拒。若 `/src/*` 请求同时带了可解析
但错误的 Bearer token，服务不会再回落到有效的 query token；畸形或非 Bearer header
则会继续尝试 query token。

## 媒体

| 路径 | 说明 |
|---|---|
| `GET /src/{file}` | 服务端缓存并解密的媒体。支持 `Range` / `HEAD`，不可满足返回 `416` |

`/api/v1/videos/{id}` 不带 `mode=stream` 时会把整集下载到缓存，文件名可能是
`/src/{video_id}.mp4`、`.m4s` 或 `.ts`。CENC 文件保持密文，内容密钥存在同名 `.key`
sidecar，`/src` 服务时按 `Range` 在内存解密；clear 文件按原字节保存。已证明为 CENC
但 sidecar 缺失或无效时返回 `503`；已证明为 clear 的文件不要求 sidecar。带
`?mode=stream` 时返回 CDN 地址与 `key_hex`，服务端不落地该视频。漫画通常解密后以
`/src/img_{sha256}.{ext}` 提供，特定 fallback 可返回远程图片 URL。媒体响应带
`Cache-Control: private, max-age=3600`。

---

## 服务端契约

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/capabilities` | — | — | 机器可读能力清单：服务端版本、插件协议 v2、能力名、14 类 signed 路由映射与鉴权状态；`pluginRuntime=false` 表示当前不加载插件，详见 `docs/PLUGIN-PROTOCOL.md` |

## 首页与推荐

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/recommend/homepage` | — | `tab_type`(2) `tab_index` `last_tab_index` `offset` `session_id` `client_template` | 首页推荐流。`tab_index` 必须跟着 `tab_type` 走，写死 0 会拿到错误的区块 |
| GET | `/api/v1/recommend` | — | 同上 | `homepage` 的别名 |
| GET | `/api/v1/recommend/channels` | — | `tab_type`(16) `last_tab_type`(-1) | 频道表，`data.tab_item[]` 逐条下发 |
| GET | `/api/v1/recommend/series-feed` | `cell_id` | `tab_type`(16) `offset` `session_id` `client_req_type`(2) `client_template`(2) `unlimited_selector_change_type`(2) `screen_width_px`(1281) `cell_name` `cell_sub_id` `selected_items` `sub_selected_items` `filter_ids` | 短剧 feed。`cell_id` 来自首页响应。分页靠 `offset` + 首页响应下发的 `session_id` 一起传（只加 offset 不带 session 会拿到新一轮推荐而非下一页）；首屏 `unlimited_selector_change_type=2`，翻页官方传 `1` |
| GET | `/api/v1/recommend/ugc-stories` | — | `offset` `session_id` | 官方短篇故事 feed（`tab_type_new=8`）。`offset` 必须是非负整数，写错直接 400 |
| GET | `/api/v1/recommend/read-progress` | — | `landing_tab_type`(16) `latest_launch_time` | 开屏/首页「继续阅读」推荐，转发官方 `read_progress/recommend/`（c 域、设备签名、匿名可拉，响应原样透传）。`landing_tab_type` 须为 0–100 整数；`latest_launch_time` 为秒级时间戳，缺省用当前时间，提供了须在 2000–2100 年间，超界直接 400 不打上游。配方引 ui70/novel-core（GPL-3.0）静态审计，独立实现，不发送 `klink_egdi`；2026-12-31 实机 code=0 |
| GET | `/api/v1/series/{series_id}/related` | `series_id` | — | 相关短剧 |

榜单目录链：先打 `recommend/homepage`，在响应 cell 中找榜单卡片，取其 `cell_id_str` 作 `/rank/{rank_id}` 的 `rank_id`，分类目录在卡片 `rank_with_category_data.rank_algo_list[]` / `sub_info_list[]`；没有独立榜单目录接口，跳过首页直接猜 rank_id 只会拿到零条目。

## 搜索与分类

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/search` | `query` 或 `q` | `offset` `passback` `count` `tab_type`(1) `search_type` | 综合搜索。`tab_type`：综合 1 / 小说 3 / 短剧 11 / 漫画 8 / 听书 2 |
| GET | `/api/v1/search/fanqie` | `query` 或 `q` | `offset` | 换用番茄另一条搜索上游 |
| GET | `/api/v1/search/suggest` | `q` | — | 搜索联想词（`keyword` 为回退别名，`q` 优先），`data.query_result[]` + `query_result_v2[]`（含高亮）。2026-12-13 候选试探命中上游 `search/suggest/v?q=` 后实现 |
| GET | `/api/v1/search/hot` | — | `show_type`(472) | 热搜榜（官方 472 榜单） |
| GET | `/api/v1/search/cue` | — | `cue_type` `tab_type` `tab_name` | 搜索框轮播提示 |
| GET | `/api/v1/search/full-content` | `query` | `offset` `search_id` | 全文搜索（上游 `GET search/full_content/v:version/`，`query`→`q`）。**2026-12-26 矩阵实测上游恒 404**（GET/POST × host a/b/c × 袋 72432/74732 × 路径 `v:version/`/`/v`/`/v/`/补 `req_id`，对照 landing code=0），判定上游已下线，保留官方路由如实透传错误† |
| GET | `/api/v1/search/reader-content` | `query` | `book_id` `item_id` `offset` `count` | 阅读器内搜索（上游 `search/reader_content/v:version/`，`offset`→`nextOffset`；2026-12-26 实测 code=0）† |
| GET | `/api/v1/search/after-read` | `book_id` `group_id` | `query` `server_channel`(38) | 读后搜索入口（上游 `search/after_read/v:version/`，`query`→`last_word`）。2026-12-26 实测 `book_id`+`group_id`（章节 id）+`server_channel=38` 为 code=0 必填组合，缺任一 `100103`† |
| GET | `/api/v1/search/hot-tag` | — | `tab_type` `count` `scene` | 热门标签（上游 `search/hot-tag/v:version/`，`tab_type`→`bookstore_tab`、`count`→`limit`；2026-12-26 实测 code=0）† |
| GET | `/api/v1/search/topic-suggest` | `query` | `book_id` | 话题联想（上游 `search/topic/suggest/v:version/`，`query`→`q`；2026-12-26 实测 code=0）† |
| POST | `/api/v1/search/vision` | `tos_id` | `query` `offset` | 以图搜索（上游 `search/vision/v:version/`，`query`→`tag_name`；官方模型以 `tos_id` 为键，无合法 tos id 未实测）† |
| GET | `/api/v1/search/baike-landing` | `query`/`doc_id` 至少一个 | — | 百科落地（上游 `search/baike_landing/v:version/`，`query`→`baike_title`、`doc_id`→`baike_docId`）。2026-12-26 实测标题、标题+真实 doc_id 均 `101116 SERVICE_ERROR`；补试 Cookie/完整 Cronet UA 仍 101116、POST 与去 v 段上游 404、`/v/` 段仍 101116（此前 74732 袋/host-c 亦然），判定上游坏/已下线，保留官方路径† |
| GET | `/api/v1/search/user-info` | `query` | `count` `offset` `passback` `search_id` | 搜索用户面（上游 `search/user-info/v:version/`；2026-12-26 实测 code=0）† |
| GET | `/api/v1/search/ai/common` | — | `query` `scene` `tab_type` | AI 搜索公共面（上游 `GET @Streaming ai_search_stream/common/v:version/`，多行 JSON 流整包聚合；2026-12-26 实测 code=0、3 事件）† |
| POST | `/api/v1/search/ai/conversation-info` | `conversation_id` | — | AI 会话信息（上游 `ai_search_stream/conversation_info/v:version/`）† |
| POST | `/api/v1/search/ai/latest-messages` | `conversation_id` | `count` `scene` | AI 会话最新消息（上游 `ai_search_stream/get_latest_messages/v:version/`，`count`→`limit`；无合法会话 id 未实测）† |
| POST | `/api/v1/search/ai/load-more-messages` | `conversation_id` | `cursor` `count` `scene` | AI 会话历史消息翻页（上游 `ai_search_stream/load_more_messages/v:version/`，`cursor`→`last_sync_msg_index`、`count`→`limit`；未实测）† |
| POST | `/api/v1/search/ai/post-chat-event` | `text`/`query` 至少一个 | `conversation_id` `scene` `event_type` `search_id` | AI 对话发送（上游 `POST @Streaming ai_search_stream/post_chat_event/v:version/`，流式聚合）。2026-12-26 实测上游 HTTP 400（注入 Cookie、换 host、补 event/scene 均 400），必填组合未确证† |
| POST | `/api/v1/search/ai/im-chat-event` | `conversation_id` | `text` `event_type` `scene` | AI IM 对话事件（上游 `POST @Streaming ai_search_stream/im_chat_event/v:version/`，流式聚合；无合法会话 id 未实测）† |
| POST | `/api/v1/search/ai/clear-messages` | `conversation_id` | — | 清空 AI 会话消息（上游 `ai_search_stream/clear_messages/v:version/`）† |
| POST | `/api/v1/search/ai/delete-message-range` | `start_message_id`/`end_message_id` 至少一个 | `conversation_id` | 删除 AI 消息区间（上游 `ai_search_stream/delete_chat_message_range/v:version/`，起止 id 合并为 `msg_id_list`；未实测，不可逆）† |
| POST | `/api/v1/search/ai/update-feedback` | `message_id` `feedback` | `conversation_id` | AI 消息反馈（上游 `ai_search_stream/update_chat_message_feedback/v:version/`，`message_id`→`msg_id`、`feedback`→`feedback_type` 本地限定 0..2；未实测）† |
| POST | `/api/v1/search/ai/answer-card` | `query` | `scene`(1) `ai_scene`(search) `event`(user_query) `conv_app_id`(1000) `search_id` `search_source_id` `conversation_id` | AI 答案卡（上游 `POST @Streaming ai_answer_card_stream/v:version/`，`scene`→`ai_answer_card_scene`、`ai_scene`→上游字符串 `scene`，流式聚合）。必填组合 `conv_app_id=1000`+`ai_answer_card_scene=1`+`scene="search"`+`event="user_query"`+SSE `Accept: text/event-stream` 头由本地缺省补齐（调用方可覆盖），2026-12-26 实测 code=0；注入 Cookie 反而上游 HTTP 400，故不注入 Cookie。真实 `search_id` 含 `#`/`@`，本地校验放行（query 传入须百分号编码）† |
| GET | `/api/v1/search/ai-dict/guess-query` | `query` | `book_id` `item_id` | AI 词典猜词（上游 `ai_dict/guess_your_query/v:version/`；2026-12-26 实测 code=0）† |
| POST | `/api/v1/search/ai-dict/content-feedback` | `feedback` | `req_id` | AI 词典内容反馈（上游 `ai_dict/content_feedback/v:version/`，官方模型仅 `feedback`/`req_id`；`feedback` 本地限定 0..2，2026-12-26 实测 code=0）† |
| GET | `/api/v1/category` | — | `category_tab`(1) | 分类首页（1 男频 / 2 女频） |
| GET | `/api/v1/category/list` | — | `category_id` `gender` `category_tab` `offset`(0) `count`(20) | P2 分类列表（`category/list/v`） |
| GET | `/api/v1/category/newbooklist` | — | 同上 | P2 分类新书单（`category/newbooklist/v`） |
| GET | `/api/v1/category/newlist` | — | `gender` `genre_type` | P2 分类新列表（`category/newlist/v`，`gender`→`category_gender`；`genre_type` 仅调用方传了才转发）。2026-12-26 矩阵（路径 `/v`/`v:version/` × 袋 72432/74732 × host a/b/c × `req_id` uuid/时间戳 × gender 0/1/2 × genre_type 0/1/2/3/省略）恒 `101101 REQ_ID_GET_ERROR`，仅省略 genre_type 时偶发一次 code=0（data 9 条）且重复未复现，判定上游间歇故障，保留路由透传 |
| GET | `/api/v1/category/daily-ranklist` | — | 同上 | P2 分类日榜（`category_daily_ranklist/v`） |
| GET | `/api/v1/category/landing` | `category_id` | `gender` `category_tab` `offset` `count` | P2 新分类落地页（`new_category/landing/v`） |
| GET | `/api/v1/category/cell` | `category_id` | `category_tab` | P2 新分类 cell（`new_category/cell/v`，`category_id`→`rank_category_id`、`category_tab`→`new_category_tab`，余模型字段本地缺省）。2026-12-26 矩阵（真实分类 id 1/2/7/10、路径/袋/host 变体、`req_id`、tab/req_type/client_req_type/distinct_style/weekly 枚举扫、逐个去掉缺省字段至只剩 rank_category_id）恒 `100103 PARAM_INVALID`，无可用组合，保留路由透传 |
| GET | `/api/v1/category/video-info` | — | `category_id` `gender` `category_tab` `offset` `count` | P2 分类短剧信息（`new_category/video/info/v`） |
| GET | `/api/v1/category/booklist` | — | `category_id` `gender` `category_tab` `offset` `count` | P2 分类书单（`category/booklist/v`） |
| GET | `/api/v1/rank/random` | — | — | P2 榜单随机（`ranklist/random/v`，官方请求模型为空）；`random`/`sequence` 为保留段，不作 `rank_id`。2026-12-26 矩阵（路径/袋/host/`req_id` 及 category_id/gender/rank_gender/category_id_list/algo_type/genre_type/offset+count/tab_type/category_gender 补参）恒 `100103`，判定上游拒绝空模型配方，保留路由透传 |
| GET | `/api/v1/rank/sequence` | — | — | P2 榜单顺序（`ranklist/sequence/v`，模型为空）。2026-12-26 矩阵同 random（基础/组合/rank_gender 补参）恒 `100103`，保留路由透传 |
| GET | `/api/v1/booklists/{booklist_id}` | — | `offset`(0) `count`(20) | P2 书单详情（`ugc/booklist/get/v`） |

> P2 分类/榜单/书单/书籍辅助（下表标「P2」的行）：上游路径与请求模型
> 来自官方 7.4.7.32 APK dex 注解/模型静态抽取（只取接口事实，未运行、
> 未抄代码）；2026-12-26 已真实探测复核：list/daily-ranklist/landing/
> video-info/name 等 code=0，newlist/cell/rank-random/rank-sequence/
> good-comments 仍为上游业务错误（见各行），响应原样透传。
> 参数本地有界校验（id 纯数字 ≤19 位、`offset` 0–10000、`count` 1–100、
> `gender` 0–2、`category_tab` 1–2、`algo_type` 0–1000、`genre_tab` 0–16），
> 超界本地 `400` 不打上游。书单三条写面在账号节，默认关闭。


分页用 `offset` + `passback` 双游标：`passback` 缺省时回落 `offset`。

† P2 搜索增强/AI 搜索 20 条（2026-12-26 新增，文档路径 144→164）：上游路径、
方法与请求模型字段来自 fanqie.apk 7.4.7.32 dex 注解/模型静态抽取；
2026-12-26 真实探测：reader-content/after-read/hot-tag/topic-suggest/
user-info/ai-common/guess-query/content-feedback code=0，
full-content 上游 404、baike `101116`、post-chat-event
上游 HTTP 400（见各行），answer-card 补齐必填组合（见该行）后
code=0，会话类无合法 id 未测。本地 POST 参数可走
JSON body 或 query（body 优先）；转发上游 GET 走 query、POST 走 JSON
body。白名单外
参数不转发，数值/长度本地有界（`query` ≤200 字符、`text` ≤2000、`count` 1..100、
`offset` 0..100000、id 纯数字 ≤19 位、会话/消息 id `[A-Za-z0-9_-]{1,128}`、`search_id` 另放行 `#`/`@`），
超界 400 且不打上游。不注入 Cookie，需要登录态的 AI 会话面可能被上游拒绝，
业务码信封原样透传。上游 POST 面（vision、conversation-info、
latest/load-more-messages 及写面 post/im-chat-event、clear-messages、
delete-message-range、update-feedback、answer-card、content-feedback）
本地只认 POST（GET 405）、永远要 token（`--anonymous-read` 不放行），
但不须 `--account=write`；其中写面上游只尝试一次不重试。流式三面为**整包聚合**而非增量透传：
上游 JSON 信封原样返回，SSE/NDJSON 解析为
`data.{stream_aggregated:true, format, event_count, events[]}`；首字节延迟等于
整包完成，超上游 body 上限的流会报错。

**搜索结果的真实容器是 `search_tabs[]`**（每个 tab 有 `tab_type` / `title` / `data[]` /
`passback` / `next_offset`）。上游现在不再返回顶层的 `data.books`：`data` 常为空对象，
条目在 `search_tabs[].data[].book_data` 里；短剧/漫画/听书等 tab 也在这里，只是
`tab_type` 不同。客户端（含上游 Flutter 端）就是按 `search_tabs` 解析的。

## 书籍

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/books/{book_id}` | — | — | 详情（legacy） |
| GET | `/api/v1/books/{book_id}/detail` | — | — | 同上 |
| GET | `/api/v1/books/{book_id}/directory` | — | `api_type` | 目录，`data.item_data_list[]` |
| GET | `/api/v1/books/{book_id}/directory/novel` | — | — | 图文目录（另一上游） |
| GET | `/api/v1/books/{book_id}/directory/fanqie` | — | — | `fanqienovel.com` 的目录 |
| GET | `/api/v1/books/{book_id}/chapters/summary` | `item_ids` | — | 本章说。**章节 id 走 query 的 `item_ids`，不在路径里** |
| GET | `/api/v1/books/{book_id}/reviews` | — | `count`(20) `cursor` `sort`(1) `fold_type`(1) `offset` | 书评。comment/list 正常时分页靠 `cursor`；Code=110001 时自动回退 ugc novel_comment/book（2026-12-19 实测 code=0，`data.comment[]` 透传、分页靠 `offset`/`next_offset`）；`group_type=15` 段评形状改走段评 ugc 回退并归一信封（见段评正文行），缺 `item_version` 时保留主错误 |
| GET | `/api/v1/books/{book_id}/comments` | — | `count` `offset` | 段评聚合（legacy） |
| GET | `/api/v1/books/{book_id}/related` | — | — | 相关推荐 |
| GET | `/api/v1/books/{book_id}/related-book` | — | `offset`(0) `count`(20) | P2 详情相关书（`detail/related_book/v`），与 `related` 是不同上游 |
| GET | `/api/v1/books/{book_id}/rank` | — | — | P2 详情榜单（`detail/rank/v`） |
| GET | `/api/v1/books/{book_id}/update-info` | — | — | P2 书籍更新查询（`book_update/query/v`） |
| GET | `/api/v1/books/{book_id}/extra` | — | — | P2 书籍附加信息（`book_extra/v`） |
| GET | `/api/v1/books/{book_id}/strategy` | — | — | 阅读器策略（官方 `reader/strategy/v`，c 机 + Cronet 列表头；完结页推荐开关读 `data.book_end_strategy.enable_recommend`，响应原样透传）。配方事实引 ui70/novel-core 静态审计（GPL-3.0），独立实现，不发送 `klink_egdi`；book_id 非数字本地 400。2026-12-31 实机 code=0 |
| GET | `/api/v1/books/{book_id}/last-page` | — | — | P2 末页详情（`last_page/detail/`） |
| GET | `/api/v1/books/{book_id}/good-comments` | — | `offset`(0) `count`(20) `session_id` | P2 好评（`good_comment/book/`，官方模型仅 offset/limit/session_id、不带 book_id）。2026-12-26 实测 `101116 SERVICE_ERROR`（含首页 session）；补试 Cookie/完整 Cronet UA 仍 101116、POST 与 `/v/`、`/v:version/` 段上游 404（此前 74732 袋/host-c 亦然），判定上游坏/已下线，保留官方路径 |
| GET | `/api/v1/books/{book_id}/widget` | — | — | P2 书籍小部件（`widgets/book/`） |
| GET | `/api/v1/books/{book_id}/name` | — | — | P2 书名（上游 `POST bookname/v`，body `book_info_list[{bookid}]`；2026-12-26 实测 code=0） |
| GET | `/api/v1/books/{book_id}/tones` | — | — | 音色列表 |
| GET | `/api/v1/books/{book_id}/video-match` | — | — | 阅读器「小说改编短剧」入口：本作是否已有短剧。需要设备签名，走 `reader/video/timepoint` |
| GET | `/api/v1/books/{book_id}/share` | — | `mode`(both) | 分享信息。`mode=share`/`both` 返回分享信息，`mode=excerpt` 返回摘录列表，其余值返回 `{excerpts:null, share_info:null}` 不打上游 |
| GET | `/api/v1/novels/{post_id}` | — | — | 帖子 / 长书评详情 |

> `GET /api/v1/books/batch`（批量书籍详情）已于 2026-12-25 砍除：官方
> `bookapi/multi-detail/v` 多配方（单数 `book_id` + 五固定参数、params 排序
> 编码三 host 回退、批准抄入的 `klink_egdi`）与已保存 Cookie 注入试登录态
> 读法后，上游仍空响应；该路径现显式 404，不落单本详情。批量取书请逐本
> 调 `/api/v1/books/{book_id}`。

## 正文

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/chapters/{item_id}` | — | `api_type` `book_id` | 单章正文。默认走 full 形状并解密；`api_type=batch` 走 batch，`api_type=novel` 走图文 DH。2026-12-19 起默认正文面空 body/非零 code 时自动回退：带 `book_id` 走 chapters/full，否则走图文 DH |
| GET | `/api/v1/chapters/infos` | `item_ids` | `book_id` | 批量章节信息（标题/卷名/字数/md5/有声时长等上游字段，不含正文）。`item_ids` 逗号分隔、去重保序、纯数字 id、**总上限 100 个**（去重后计，超过/非数字返回 400 且不打上游）；可选 `book_id` 须纯数字、给了才下发。服务端按 50 章/片顺序请求官方 `GET /reading/bookapi/directory/all_infos/v`（c 机 host）并合并 `data`（数组拼接/对象按键合并）；多片时部分片失败保留已成功片并加 `partial: true` + `failed_slices[]`（含片序号与业务码/错误），全部失败返回首片上游信封或 500；单片原样透传信封。协议事实引 ui70/novel-core `8828951` 静态审计，实现独立重写，不发送 `klink_egdi`。2026-12-24 实机 code=0 已验证 |
| GET | `/api/v1/chapters/batch` | `item_ids` | `book_id` | 批量正文，逗号分隔。**上游单次最多返回 30 章正文**（2027-01-02 实测：请求 100/500/1000 章均 code=0 全条目返回、仅前 30 章带正文，其余为空壳；分批 30 章/次串行拉取可覆盖整本）。2026-12-19 起 batch_full code=110 时，带 `book_id` 自动用 chapters/full 多章替代（形状映射回 batch），无 book_id 透传错误信封 |
| GET | `/api/v1/chapters/full` | `book_id` `item_ids` | — | CM/DH 握手解密，单次最多 3000 章 |
| GET | `/api/v1/chapters/{item_id}/novel` | — | — | 图文正文，另一组 DH |
| GET | `/api/v1/chapters/{item_id}/toutiao` | — | — | 头条源正文 |
| GET | `/api/v1/chapters/{item_id}/reviews` | — | `item_version` `comment_source`(3) | 段评计数 map（idea/list）：按段落 ID 索引的 count/bubble_data，**无正文**。`item_version` 取目录 `item_data_list[i].version` |
| GET | `/api/v1/chapters/{item_id}/paragraphs/{n}/reviews` | — | `item_version` `comment_source`(3) | 同上计数 map；路径段 `{n}` **不生效**（历史兼容，勿依赖） |
| GET | `/api/v1/chapters/{item_id}/paragraphs/{n}/short-reviews` | — | 同上 | 与上一行同义（历史兼容） |
| GET | `/api/v1/chapters/{item_id}/paragraphs/{para_id}/comments` | `book_id` `item_version` | `count`(20) `cursor` `offset`(0) `sort`(1) | **段评正文**。`para_id` 是正文 HTML `<p idx="N">` 的段落 ID（非序号），先用计数 map 看哪段有评论；`item_version` 取目录 `item_data_list[i].version`。分页靠 `cursor`（响应 `common_list_info.cursor`），2026-12-13 真实验证。2026-12-19 起 comment/list 整面 Code=110001 时自动回退 `GET /reading/ugc/idea/comment_list/v/`（请求配方不变、分页靠 `offset`）；回退响应归一为与主路由一致的信封 `data.data_list[].comment` + `data.common_list_info`（`cursor` 恒空、`offset`/`next_offset` 续页、`total` 仅 legacy 自带时透传、`has_more` 满页判定），评论对象原始字段不丢——**破坏性变更**：旧 `data.comments[]` 形状不再返回。回退也失败时保留主路由错误信封。通用入口 `/books/{book_id}/reviews?group_type=15`（须带 `group_id`=item_id、`para_index`、`item_version`）同样走段评回退，不落书评回退 |
| GET | `/api/v1/chapters/{item_id}/timeline` | — | `genre`(4) `tone_id`(99) | 听书字幕时间轴。历史实测表明默认 `genre=4, tone_id=99` 可能稳定返回 `1301008 no available speech text`；调用方应显式传 `genre=1` 或 `0` 与有效 `tone_id`，并把 `1301008` 视为“无字幕”而非传输失败 |
| GET | `/api/v1/chapters/{item_id}/timepoints` | `book_id` | `tone_id` `req_type`(3) | 听书与正文的同步映射：音频毫秒 → 段落/字符偏移。`req_type`：1=TTS、2=真人讲书、3=段落对齐音频（默认，唯一稳定带偏移）、4=段落对齐文本（偏移全零）、5=本地书 TTS；错误码 `101049` 表示该书无 TTS 产品、`101002` 表示无讲书数据，都不是传输失败。`tone_id` 缺省 `0`，真实音色 id 取 `/books/{book_id}/tones` |

正文有多条解密链。单章接口在特定失败且能确定 `book_id` 时会回落到 `chapters/full`，
图文正文走 `chapters/{id}/novel` 的另一组 DH；不是所有失败都会自动跨链重试。
`full` 需要握手，通常更慢。

## 短剧

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/videos/{video_id}` | — | `mode` `transcode` `codec_fallback` | 播放源。`mode=stream` 返回 `{video_url, key_hex, variants[]}`；`codec_fallback=1` 表示调用方解码失败带参重请求，服务端强制 generic AVC ladder（`codec_type=3`、去 `encode_user_tag`）兼容性优先选流，拿不到 AVC 时保持原选流（已真实探测验证：一集回 h264 1080P、一集无 AVC 时保持原选流）；`transcode=1` 表示调用方自带 bytevc2 转码器，服务端放宽编码门禁返回 bytevc2 源，不传则保持严格门禁（bytevc2 档位被拒） |
| GET | `/api/v1/videos/{series_id}/detail` | — | `video_id_type`(1) `source`(5) `video_platform` | 剧集详情。**路径占位符实为 `series_id` 不是单集 vid**（传 vid 返回 code=101000）；与 `/series/{series_id}` 同一上游。响应透传上游：`data.video_data` 为剧集主体，另有 `video_relate_book`/`comment_cnt` 等字段（batch 列表级没有这两项）。`video_platform` 不传则不下发，勿写死 |
| GET | `/api/v1/videos/{video_id}/danmaku` | `series_id` | `start_offset_time` `playlet_item_duration` `cursor` | 弹幕。`vid` 作 `group_id`，`series_id` 作 `book_id`；`playlet_item_duration` 单位是秒（缺省/≤0 给 3600 秒默认窗口，超 86400 clamp）。上游走 aid=8662 视频播放袋（阅读面打弹幕列表回 Code=110001 无数据，ui70/novel-core 4b68c51） |
| POST | `/api/v1/videos/{video_id}/danmaku/add` | `text` `series_id` | `offset`(0) | 发弹幕（登录绑定写：须 `--account=write` + 已保存 Cookie，2026-12-20 真实验证 code=0；`offset` 毫秒 0..86400000，id 纯数字、text ≤500 字，超界本地 400；上游只尝试一次不自动重试） |
| GET | `/api/v1/series/{series_id}` | — | — | 剧集详情（series 形式，与 `videos/{id}/detail` 同一上游） |
| GET | `/api/v1/series/batch` | `series_ids` | `video_id_type`(1) `source`(5) `video_platform` | 批量剧集详情（列表级）。`series_ids` 逗号分隔、去重、最多 5 个数字 id，超过返回 400；转发官方 `POST /novel/player/multi_video_detail/v1/`（body 为 `series_id` 逗号字符串 + 同单条的 `biz_param`，2026-12-13 真实验证 code=0）。响应 `data.<series_id>.video_data` 与单条同构、每项只有 `video_data`，无 `video_relate_book`/`comment_cnt`，播放页/详情页仍走单条 |
| GET | `/api/v1/series/{series_id}/comments` | — | `count`(10) `cursor` `sort`(1) `tag` `insert_comment_ids` `offset` | 剧评。comment/list 正常时分页靠 `cursor`；Code=110001 时自动回退 ugc novel_comment/book（series_id 作 book_id，2026-12-19 实测 code=0，`data.comment[]` 透传、offset 分页） |
| POST | `/api/v1/series/{series_id}/comments/add` | `text` | `score` `data_type`(2) `vid` | 发剧评（登录绑定写：须 `--account=write` + 已保存 Cookie；`score` 默认 5、只允许 1..10（不带/score=0 实测 103001，score=5 于 2026-12-20 真实验证 code=0），`data_type` 只允许 2/3） |
| GET | `/api/v1/series/{series_id}/comments/{comment_id}/replies` | — | — | 回复列表 |
| GET | `/api/v1/series/{series_id}/hot-comments` | — | `vid` | 热评与右栏计数 |
| GET | `/api/v1/series/{series_id}/share` | — | `album_id` `current_chapter_id` `first_chapter_id` `share_timestamp` `entrance` `video_type` | 分享（share_type=7）。可选参数仅在传了非空值时下发上游；缺省不带剧集上下文 |

`variants[]` 是服务端排序后的清晰度列表，空数组表示单流（客户端应隐藏清晰度入口）。
每档固定字段为 `name` / `width` / `height` / `quality_height`（短边）/ `url` /
`key_hex` / `codec`（如 `h264`/`bytevc1`，上游未标注时空串）；另有三个**可选**字段，上游没给或给的值不可用时整字段省略（不是 `null`），
旧客户端忽略即可：`backup_urls[]` 是与 `url` 同档的备用直链（仅当 `url` 本身为
https 时下发；备用链仅 https、无 userinfo、无非默认端口、无 fragment，与 `url`
解析后不等价，原始签名串原样转发，CDN 故障时按序回退）、`bitrate_bps`
是该档码率（bps）、`size_bytes` 是该档文件大小（字节），后两者只认完整正整数，
`1.6Mbps` 这类人读串不解析、不下发。
默认编码门会拒绝 `bytevc2`；只有调用方传 `transcode=1` 声明自带转码器时，列表和
选中源才可能包含 `bytevc2`。除 `mode=stream` 外的 `mode` 值都按默认缓存路径处理。

播放源由服务端在两条上游「门」之间自动选：V5 签名的 `multi_video_model/player/v1`
为主，它返回 `200` 但 body 为空时，改用 V5 签名的 `video_tab` 回退门（同一设备身份），
并把空门冷却一段时间；连续多轮全空才换身份。**这些都在服务端完成，客户端只看
`video_url` / `key_hex` / `variants[]`，不需要知道走的是哪条门。**

## 互动小说与短剧增强

上游路径与请求模型来自 7.4.7.32 APK dex 注解/模型审计（2026-12-26，
P2 #19/#20）；2026-12-26 真实探测：interact-novels 列表/conf/multi-info、
continue-watch-ab、recommend-book、related-video code=0；普通（非互动）
剧集的 interactive/point/backpack/ad-strategy 为 `101116`/`100103`，
无合法互动剧集 id，互动剧成功路径未验证。响应原样透传上游信封。所有参数本地白名单校验（id 纯数字、`offset` 0–10000、
`count` 1–50、`book_ids` 去重后 ≤20 个），超界本地 `400` 不打上游。

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/interact-novels` | — | `offset`(0) `count`(20) | 互动小说列表（上游 `interact_novel/list/v`） |
| GET | `/api/v1/interact-novels/conf` | `book_id` | `source`(1) | 互动小说配置（上游 `interact_novel/conf/v`，`source` 1 阅读器/2 退出/3 结尾；2026-12-26 实测 code=0） |
| GET | `/api/v1/interact-novels/multi-info` | `book_ids` | — | 互动小说批量信息（上游 `interact_novel/multi_info/v`），逗号分隔、去重保序 |
| GET | `/api/v1/series/{series_id}/interactive` | — | `preview_version` | 互动剧集信息（上游 `interactive/series/v`） |
| GET | `/api/v1/series/{series_id}/interactive/point` | — | `point_id` | 互动节点（上游 `POST interactive/series/point/v` JSON 数值 id） |
| GET | `/api/v1/series/{series_id}/interactive/backpack` | — | — | 背包面板（上游 `POST interactive/series/backpack_panel/v`） |
| GET | `/api/v1/series/{series_id}/interactive/ad-strategy` | — | — | 广告策略（上游 `interactive/series/ad_strategy/v`） |
| POST | `/api/v1/series/{series_id}/interactive/action` | — | `action_type`(0) `point_id` `choose_id` | 互动动作（登录绑定写：须 `--account=write` + 已保存 Cookie，`action_type`→`interactive_type` 0–100，上游 `POST interactive/series/action/v` JSON，只尝试一次） |
| POST | `/api/v1/series/{series_id}/interactive/progress/reset` | — | — | 重置互动进度（登录绑定写，同上；上游 `POST interactive/series/progress/reset/v`） |
| GET | `/api/v1/videos/continue-watch-ab` | — | `last_tab_type`(0) | 续看 AB 配置（上游 `video_tab/continue_watch_ab/v`；保留段，不落取流；2026-12-26 实测 code=0） |
| GET | `/api/v1/videos/{video_id}/recommend-book` | — | — | 短剧关联推荐书（上游 `video_tab/video_recommend_book/v`，路径 id→`video_series_id`；2026-12-26 实测 code=0） |
| GET | `/api/v1/books/{book_id}/related-video` | — | `video_version_id` | 阅读器相关短剧（上游 `reader/related_video/v`；2026-12-26 实测 code=0） |
| GET | `/api/v1/videos/{video_id}/feedback-info` | — | `video_tos_key` | 短剧反馈入口信息（上游 `feedback/video_info/v`，带 `aid=1967`）。2026-12-26 实测 `101116` |

互动写两条与剧评/弹幕同为**登录绑定写路由**：须 `--account=write` 显式开启并在
管理页保存 Cookie（服务端自动注入，调用方不传 Cookie），即使开了
`--anonymous-read` 也必须带令牌；开关关回 `403`、无已保存 Cookie 本地 `400`，
GET 回 `405`，参数超界本地 `400` 绝不透传，上游只尝试一次（非幂等）。

## 评论

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/comments/{comment_id}/replies` | `group_id` `book_id` | `count` `comment_source` `comment_type` `group_type` `server_channel` `item_id` `item_version` `para_index` `cursor` | 回复列表。`cursor` 为上游下发的不透明分页游标（≤512、无空白/控制字符，超限 400 不打上游）：首页面不传，后续页原样回传上一页响应里的 cursor；带 cursor 时服务端 `need_count=false`，不带时为 true 且请求 body 不含 cursor 字段。`group_id` / `book_id` 用于定位评论容器；上游按 `comment_source` / `comment_type` / `group_type`（可选 `server_channel`）四元组切分评论命名空间，默认 501 / 2 / 1，`server_channel` 未传或不是整数时不发送；四元组错一个不报错但 `reply_list` 为空；`count` 默认 20，范围 1–50；段评回复（`comment_source=503`）请求画像降 `os_api=28`/`os_version=9`，避免上游下发 HEIC 头像导致客户端裂图（规格参考 ui70/novel-core `ed9fc40`，GPL-3.0），书评回复保持原画像 |
| POST | `/api/v1/comments/{comment_id}/digg` | — | `liked` `target_type`(1) `book_id` `service_id`(1) | 点赞/取消（写，需令牌）。`liked=false` 为取消，`true`/不传为点赞（其余值本地 400）；`target_type` 只允许 1=评论、2=回复、5=短剧评论（短剧 `target_type=5` 未取证）；`book_id` 非空才下发且须数字 id；`service_id` 为评论自带字段、缺省 1。2026-12-27 真实账号闭环验证生效（段评 `target_type=1`：点赞 `digg_count` 2→3、取消 3→2，恢复原样；现行配方无需换 host/参数袋，先前空 body 是直发脚本形状问题）。登录绑定写：须 `--account=write` + 已保存 Cookie。**`series_id` 不生效**（handler 不读，旧文档误记） |
| POST | `/api/v1/comments/{comment_id}/reply` | `text` `series_id` `reply_to_comment_id` | `reply_to_reply_id` `reply_to_user_id` | 回复剧评（登录绑定写：须 `--account=write` + 已保存 Cookie；id 纯数字、text ≤500 字；未真实验证） |
| GET | `/api/v1/comments/short-url` | `target` | — | 分享短链解析 |

发弹幕、发剧评、点赞、回复这四条 POST 路由是**登录绑定写路由**（2026-12-20 实测上游无登录态拒绝：
digg 101030、剧评/弹幕 103006）：须 `--account=write` 显式开启并在管理页保存 Cookie（服务端自动注入，
调用方不传 Cookie），即使开了 `--anonymous-read` 也必须带令牌；开关关回 403、无已保存 Cookie 本地 400，
参数超界本地 400 绝不透传，上游只尝试一次（非幂等，不自动重试/换设备重发）。

## 漫画

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/manga/{item_ids}` | — | `api_type` `book_id` `show_html` | 漫画章节。novel DH 路为主路：picInfos+encrypt_key 解密落地，返回 `images: ["/src/img_<sha256>.<ext>", ...]`；DH 路空响应/解析/传输失败时回退 full/mget 同章副本（picInfos 或 materials 明文远程 URL，须带 `book_id`），明确拒绝信封（非零 code，如付费/权限章）透传报错不回退。老袋 reader/full+batch_full（version_code=66.9）上游已回空 body，2027-01-02 移除；`api_type` 兼容保留忽略。**页完整性**：逐页下载对 CDN 网关失败（502/503/504）与传输错误有限重试（429 一次、其余 4xx 不重试，整章共享重试预算）；重试后仍缺页时响应在 `images`/`content` 之外带 `incomplete: true`、`missing_pages`（0 基缺失页位置）、`total_pages`，不再静默返回变短列表；skeleton 重复位置保位置、material 缺口计入缺页 |
| GET | `/api/v1/manga/videos/{pseries_id}` | — | — | 漫剧的剧集目录。返回形状与 `/books/{id}/directory` 相同（`data.item_data_list[]`）；分页参数 `offset`/`count`/`total`/`pseries_type` 上游已不再读取 |
| GET | `/api/v1/manga/books/{book_id}/detail` | — | `lite` | 漫画详情，转发官方 `GET bookapi/comic_tab/comic_detail/v`（2026-12-26 实测 code=0） |
| GET | `/api/v1/manga/conf` | `book_id` | — | 漫画阅读配置，转发官方 `GET reader/comic/conf/v`（2026-12-26 实测 code=0、data 为空对象） |
| GET | `/api/v1/manga/multi-full-image` | `book_id` `item_ids` | — | 漫画多图正文，转发官方 `GET reader/multi_full_image/v`（`item_ids`→`item_id_list`），响应原样透传不解密落地（2026-12-26 实测 code=0，样本图片列表为空）；`item_ids` 逗号分隔、去重保序、≤20 个 |
| GET | `/api/v1/manga/recommend` | `book_id` | `source`(0) `novel_book_id` `audio_book_id` | 相关漫画推荐，转发官方 `GET reader/book/recommend_comic/v`（`source` 0–4；2026-12-26 实测 code=0） |

`show_html=1` 时返回 `{content: "<img ...>"}`，不与 `images` 同时返回。

漫画增强四面（P2 #16，2026-12-26）上游路径与请求模型来自
fanqie.apk 7.4.7.32 dex 注解/模型，2026-12-26 真实探测均 code=0
（conf 的 data 为空对象、multi-full-image 样本图片列表为空）。
本地有界校验：id 纯数字 ≤19 位、批量 ≤20 个，超界 400 不打上游；
调用方参数白名单转发，不注入 Cookie。

## 听书

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/audio/books/{book_id}` | — | — | 有声书详情 |
| GET | `/api/v1/audio/books/{book_id}/chapters/{chapter_id}` | — | — | 章节播放信息 |
| GET | `/api/v1/audio/play` | `item_ids` `book_id` | `tone_id`(0) | 播放源。`tone_id` 是音色 id，取 `/books/{book_id}/tones` 列表；缺省 0 为默认音色。timeline/wkcontent 的 `tone_id` 缺省 99 与此处不同，勿混用 |
| GET | `/api/v1/audio/wkcontent/{item_ids}` | — | `genre` `tone_id` | 文稿 |
| GET | `/api/v1/audio/batch-play` | `book_id` `item_ids` | `tone_id`(0) | 批量听书播放，转发官方 `POST bookapi/audio/batch_play/`（JSON `book_play_requests[]` 数值 id；2026-12-26 实测 code=0）；`item_ids` ≤20 个去重保序；已知 video_model 嵌套形状补 `key_hex` |
| GET | `/api/v1/audio/playurl` | `book_id` `item_id` `tone_id` | — | 听书播放地址，转发官方 `POST bookapi/audio/playurl/`。`tone_id` 必填且不能为 0：单条面不接受默认音色语义（tone_id=0 实测恒 `101139 NO_THIS_TONE`，batch-play 同条目 tone_id=0 却 code=0 并回填真实 tone_id），真实音色 id 取 `/books/{book_id}/tones` 的 `tts_tones`/`audio_tones` 或 batch-play 响应 `tone_id`；缺失/为 0 本地 400。2026-12-26 真实音色实测 code=0（main_url/video_model/book_tone 齐）；同上补 `key_hex` |
| GET | `/api/v1/audio/ttsinfo` | `item_id` | `tone_id`(0) | TTS 信息，转发官方 `GET reader/ttsinfo/v`（2026-12-26 实测 code=0） |
| GET | `/api/v1/audio/streamtts/item` | `book_id` `item_id` | `tone_id`(0) | 流式 TTS 单条，转发官方 `POST media/streamtts/item/`。2026-12-26 实测真实 tone 返回 code `102034` 带 stream/off 音频信息，tone=0 上游空 body；同上补 `key_hex` |
| GET | `/api/v1/audio/streamtts/template` | — | `tone_id`(0) `sentence_template`(1) | 流式 TTS 模板，转发官方 `POST media/streamtts/template/`（2026-12-26 实测 code=0） |
| GET | `/api/v1/reader/font` | — | `font_id` | 阅读器字体，转发官方 `reader/font/get/`（未验证；不带 `font_id` 的上游语义待实测） |
| GET | `/api/v1/reader/font/types` | — | — | 阅读器字体类型，转发官方 `GET reader/font/get_font_types/v`（2026-12-26 实测 code=0，47 种） |

听书/TTS 增强七面（P2 #17，2026-12-26）与漫画增强同源同口径：
路径与请求模型来自 APK dex 注解/模型，2026-12-26 真实探测
batch-play/ttsinfo/streamtts-template/font-types/playurl（真实
tone_id）code=0，streamtts/item 见各行标注。响应透传信封（batch-play/playurl/
streamtts/item 额外对已知 video_model 嵌套形状补 `key_hex`，形状
不符不改）。本地有界校验与白名单同漫画增强。

## 作者与榜单

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/authors/{author_id}` | — | — | 作者信息；作者作品看响应里的 `author_book_info` |
| GET | `/api/v1/authors/{author_id}/bookshelf` | — | `count`(30) `offset`(0) | 分类书单聚合，**不是该作者的作品列表**；历史实测返回条目可包含大量不同作者。作者作品应读 `/authors/{author_id}` 的 `author_book_info` |
| GET | `/api/v1/rank/{rank_id}` | — | `algo_type`(101) `genre_tab`(2) `offset`(0) `rank_sub_info_id`(2) | 榜单数据。`rank_id` 必须是首页榜单卡片的真实 `cell_id_str`，占位 id 可能 `code=0` 但零条目；目录在首页卡片的 `rank_with_category_data.rank_algo_list[]` / `sub_info_list[]`，作品可能位于 `cell_view.cell_data[].book_data` 或再下钻一层的 `cell_view.cell_data[].cell_data[].book_data`，解析时先看本层再下钻；省略 `rank_sub_info_id` 时默认 `2`，不等于历史目录中的“全部”分类 `0` |

## 其它

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/items/{item_ids}` | — | — | 章节信息（不含正文） |
| GET | `/api/v1/forum-id` | `author_user_id` `book_id` `item_id` | — | 圈子 id |

## 阅读器工具

只读三面走设备签名、不带账号 Cookie；上游路径/方法/请求模型来自
fanqie.apk 7.4.7.32 dex 注解/模型，2026-12-26 真实探测三面均 code=0。
写四面（correction/typo/unlock/read-end）在账号节，默认关闭。

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/reader/dictionary` | `word` | `book_id` `item_id` | 词典查询，转发官方 `GET /reading/reader/annotation/query_dictionary/v:version/`。`word` 去空白后 1–64 字、无控制字符；可选 id 须纯数字正数，超界本地 400 不打上游 |
| GET | `/api/v1/reader/bookcard` | `book_id` `word` | `item_id` | 书卡，转发官方 `POST /reading/reader/annotation/get_bookcard/v:version/`（JSON 数值 id、`word`→`reference_book_name` 必填，缺失上游 `101003`；2026-12-26 实测 code=0）。id/word 校验同上 |
| GET | `/api/v1/reader/highlight` | `book_id` | `item_id` | 章节高亮，转发官方 `GET /reading/reader/book/highlight/v:version/`。id 校验同上 |

## 书旗

书旗是独立于番茄的数据源，走自己的加密网关（keystream + MD5 签名 + `x-sq-public`），
**不使用番茄设备签名，也不消耗设备池身份**。响应结构与番茄不同，客户端按
`"source": "shuqi"` 区分。参数一律走 query。

| 方法 | 路径 | 必填 | 常用可选 | 说明 |
|---|---|---|---|---|
| GET | `/api/v1/shuqi/search` | `key` / `query` / `q` / `keyword` 任一 | — | 搜索。按该顺序取第一个非空值；上游返回无书节点时给空数组，不报错 |
| GET | `/api/v1/shuqi/book` | `book_id` / `bookId` / `bid` / `url` 任一 | — | 书籍详情 |
| GET | `/api/v1/shuqi/toc` | `book_id` / `bookId` / `bid` / `url` 任一 | — | 目录。优先 H5 全量页（保留 VIP 标记），失败才用 chapterinfo 递推 |
| GET | `/api/v1/shuqi/chapter` | 书 id 别名 + 章 id 别名 | `chapter_id` / `chapterId` / `cid` | 正文。`url=/sqch/<bookId>/<chapterId>` 只能解析章 id，仍须单独提供书 id。先试免签 CDN，失败才走加密口；整条回退链 15 秒预算 |

`book_id` / `chapter_id` 的别名与内部地址等价：`url` 可以是 `/sqbook/34078`、
`/sqtoc/34078` 或 `/sqch/<bookId>/<chapterId>`，也可以是带 `?bookId=` 的链接。
付费章节不做拦截，`utype` 保持 `pre_vip`。响应 `data.path` 标明实际命中链路：目录为 `h5`（全量页）或 `index`（chapterinfo 递推），正文为 `cdn`（免签 CDN）或 `chapterinfo`（加密口）；客户端可据此判断完整性（如 VIP 标记只在 h5 目录保留），不要把 `path` 当资源路径使用。

## 账号采集（默认不对外推荐）

这组路由**默认开启**；不需要时应关闭，见本节末尾。表中 `cookie` 可省略：管理页已保存 Cookie 时服务端自动填入（加密落盘、永不回显），请求体带了则以请求体为准。

| 方法 | 路径 | 必填 body | 说明 |
|---|---|---|---|
| POST | `/api/v1/account/fanqie/library` | `cookie` `resource` | 读用户番茄书架。19 个固定只读 RPC，URL/方法/路径全部白名单 |
| POST | `/api/v1/account/fanqie/history` | `cookie` `offset` `last_min_read_timestamp_ms` `is_first_load` | 读阅读历史。可选 `device_id`；本端点不接受 `resource` |
| POST | `/api/v1/account/fanqie/shelf/add` | `cookie` `book_id` | **默认关闭、会改账号状态**：加入书架（2026-12-19 真实验证成功并恢复） |
| POST | `/api/v1/account/fanqie/shelf/delete` | `cookie` `book_id` | **默认关闭、会改账号状态**：移出书架（2026-12-19 真实验证成功并恢复；须带 aid/version query） |
| POST | `/api/v1/account/fanqie/shelf/update` | `cookie` `book_id` `group_name` | **默认关闭、会改账号状态**：书架分组移动，`group_name` 必填（2026-12-19 实测：只带 `group_id` 返回 code=0 但落入未分组；`group_name` 可新建分组，`group_id` 可选同带），已真实验证移组并恢复 |
| POST | `/api/v1/account/fanqie/progress/update` | `cookie` `book_id` `item_id` `index` | **默认关闭、会改账号状态**：同步阅读进度，时间戳服务端生成（2026-12-19 实测原样报回成功、位置未变）；可选 `read_progress`/`genre_type` 应透传进度行原值（实测 read_progress 为独立整数、genre_type 随书，观测到 0） |
| POST | `/api/v1/account/fanqie/comments/add` | `cookie` `book_id` `text` `group_type` `data_type` `commit_source` | **默认关闭、会改账号状态**：发表评论。段评形状传 `para_index`+`para_content` 时默认四元组 15/1/0/2（2026-12-19 真实验证）；非段评四元组须调用方显式给出。可选 `item_id`、`comment_type` |
| POST | `/api/v1/account/fanqie/comments/reply` | `cookie` `book_id` `item_id` `para_index` `para_content` `text` `reply_to_comment_id` `reply_to_user_id` | **默认关闭、会改账号状态**：段评回复，枚举服务端写死 group_type=15/data_type=1/commit_source=8、无 comment_type（配方来源 MoYiC6/fanqie-desktop reply_add，2026-12-20 回复自己段评真实验证 code=0）；可选 `reply_to_reply_id`（楼中楼）；带枚举字段本地 400 |
| POST | `/api/v1/account/fanqie/recommend/channels` | `cookie` | **默认关闭、只读**：Cookie 个性化频道表（参数与 channel_tabs handler 一致，仅多 Cookie 头）；可选 `tab_type`；2026-12-19 实测跨条件 Jaccard 0.026 |
| POST | `/api/v1/account/fanqie/recommend/series-feed` | `cookie` `cell_id` | **默认关闭、只读**：Cookie 个性化短剧 feed（参数与 series_feed handler 一致，仅多 Cookie 头，`cell_id` 取首页/channels 的 cell）；可选 `tab_type`/`offset`；2026-12-19 实测同 cell 跨条件 Jaccard 0.067 |
| POST | `/api/v1/account/fanqie/chase/update` | `cookie` `book_id` `is_add` | **默认关闭、会改账号状态**：加入/移出追更（`is_add` true/false；可选 `book_type` 只接受 0–6、35；单本、串行限速同其它账号写；配方来自官方 App 7.4.7.32 静态检查；2026-12-26 真实账号 toggle+恢复验证，`book_type` 须为 JSON 数字） |
| POST | `/api/v1/account/fanqie/subscribe/delete` | `cookie` `item_ids` | **默认关闭、会改账号状态**：删除订阅条目（1..=50 个数字 id，`all_select` 服务端写死 false、绝不整表删；可选 `tab_type` 1..=15 默认 7）。配方为 APK 7.4.7.32 静态 RPC 模型，**未真实账号验证** |
| POST | `/api/v1/account/fanqie/urge/add` | `cookie` `book_id` `item_id` | **默认关闭、会改账号状态**：发起催更（可选 `urge_type` 0/1 默认 0）。配方为 APK 7.4.7.32 静态 RPC 模型，**未真实账号验证** |
| POST | `/api/v1/account/fanqie/video-shelf/update` | `cookie` `book_id` `operate_type` | **默认关闭、会改账号状态**：短剧书架单条操作（`operate_type` 0 入架/1 出架/2 加分组/3 删分组，分组操作须 `group_name`；可选 `book_type` 默认 2=Watch）。配方为 APK 7.4.7.32 静态 RPC 模型；2026-12-26 真实账号入架/分组/出架闭环验证 |
| POST | `/api/v1/account/fanqie/recommend` | `cookie` | **默认关闭、只读**：Cookie 个性化首页推荐（参数与 homepage handler 一致，仅多 Cookie 头）；可选 `tab_type`/`tab_index`/`offset`（offset 仅 0 有效，session 分页未打通），超界本地拒绝；2026-12-19 多轮对照实测个性化成立（跨条件 id Jaccard 0.00–0.02） |
| POST | `/api/v1/account/fanqie/bookmarks/list` | `cookie` `book_id` | 读单本书的书签/划线/笔记（上游 `reader/bookmark/list/`）。可选 `limit`（默认 20，1..100）/`offset`（≤100000）/`next_id`；配方为 2026-12-26 官方 APK 静态证据，真实账号验证 code=0 |
| POST | `/api/v1/account/fanqie/bookmarks/personal-list` | `cookie` | 按书聚合的个人书签概览（上游 `reader/bookmark/personal_list/`，含每书 bookmark/underline/notes 计数）。可选 `limit`（默认 20，官方调用方取值）/`offset`；真实账号验证 code=0 |
| POST | `/api/v1/account/fanqie/excerpts/history` | `cookie` | 跨书划线历史（上游 `bookapi/excerpt/history/v:version/`）。官方请求模型零字段，不接受分页参数（带 `limit`/`offset` 等本地 400）；2026-12-26 实测上游恒回 101116 SERVICE_ERROR（72432/74732 签名袋+Cookie、web 域+网页 Cookie、最小袋、无 Cookie、v1/v/无尾斜杠、host-c、POST 404 均然；同族 excerpt/list 无 Cookie code=0、excerpt_page 无 Cookie 101108，鉴权与配方无误），判定上游该服务坏/已下线，保留官方字面路径，语义未验证 |
| POST | `/api/v1/account/fanqie/bookmarks/add` | `cookie` `bookmark_data` | **默认关闭、会改账号状态**：新增书签/划线/笔记（上游 `reader/bookmark/add/`），`bookmark_data` 1..20 条，每条必填 `book_id`/`item_id`，可选枚举 `bookmark_type`(1..3)/`bookmark_form_type`(1 书签/2 划线/3 笔记)/`line_type`(0..2)、`notes`(≤500 字)；`para_content`(≤2000 字)与 `line_pos` 必填（缺失上游回 101013，本地先 400），`position_info_v2` 由服务端按 `line_pos` 派生补齐（上游必填），不接受 `item_info`；书签/划线真实账号建+删闭环验证 |
| POST | `/api/v1/account/fanqie/bookmarks/delete` | `cookie` `bookmark_ids` | **默认关闭、会改账号状态**：按 id 删书签（上游 `reader/bookmark/del/`），`bookmark_ids` 数字 id 数组 1..100；真实账号验证（自建条目删除恢复基线） |
| POST | `/api/v1/account/fanqie/bookmarks/delete-book` | `cookie` `book_ids` | **默认关闭、会改账号状态**：删整本书的全部书签（上游 `reader/bookmark/del_book/`），`book_ids` 数字 id 数组 1..100；未真实账号验证 |
| POST | `/api/v1/account/fanqie/bookmarks/sync` | `cookie` | **默认关闭、会改账号状态**：书签增删同步（上游 `reader/bookmark/sync/`），`add_bookmark_data`（≤20 条，形状同 add）与 `del_bookmark_ids`（≤100）至少一侧非空；add 侧真实账号验证（划线/笔记），del 侧实测对服务端分配 id 为 no-op（多变体均然），删条目请用 `bookmarks/delete` |
| POST | `/api/v1/account/fanqie/booklist/add` | `cookie` | **默认关闭、会改账号状态**：P2 书单添加——`booklist_id`+`book_id` 加书，或 `title`（≤64 字）建单（`description` 官方模型无此字段，带了本地 400）；转发 `POST bookapi/booklist/add/`（模型 `group_name`/`book_list[]`/`booklist_ids[]`）。2026-12-26 以不存在的 booklist_id + 真实 book_id 矩阵探测（host a/b/c × 袋 70132/72432/74732 × 路径 `add/`/`add/v`/`add/v:version/`）上游恒 404、未建单，判定已下线，保留路由透传 |
| POST | `/api/v1/account/fanqie/booklist/info/update` | `cookie` `booklist_id` `title` | **默认关闭、会改账号状态**：P2 书单改名（`req_type=1`）；转发 `POST bookapi/booklist/info/update/`，无合法书单 id 未实测 |
| POST | `/api/v1/account/fanqie/booklist/relation/update` | `cookie` `booklist_id` `book_id` `relation_type` | **默认关闭、会改账号状态**：P2 书单关系更新，`relation_type` 只允许 1 加/2 删；转发 `POST bookapi/booklist/relation/update/`，未实测 |
| POST | `/api/v1/account/fanqie/reader/correction` | `cookie` `book_id` `item_id` `text` | **默认关闭、会改账号状态**：章节纠错，转发官方 `POST /reading/reader/book/chapter/correction/v:version/`（设备签名 + Cookie）；可选 `para_index`（≤100000）、`correct_type`、`wrong_words`/`correct_words`/`context_content`，`text` ≤500 字。载荷按官方模型（数值 id + `written_report_data`）；不可逆未实测 |
| POST | `/api/v1/account/fanqie/reader/typo` | `cookie` `book_id` `item_id` `text` | **默认关闭、会改账号状态**：错别字反馈，转发官方 `POST /reading/reader/feedback/typo/`（嵌套 `feedback_data.written_report_data`）；可选 `para_index`/`wrong_words`/`correct_words`/`context_content`。2026-12-26 实测 code=0 |
| POST | `/api/v1/account/fanqie/reader/unlock` | `cookie` `book_id` `item_id` | **默认关闭、可能消耗账号权益**：内容解锁，转发官方 `POST /reading/bookapi/item/content/unlock/v:version/`；可选 `chapter_num`；不接受 `text`/`para_index`（带了本地 400）。载荷按官方模型数值 id；可能消耗权益未实测，开启前请确认 |
| POST | `/api/v1/account/fanqie/reader/read-end` | `cookie` `book_id` `item_id` `duration` | **默认关闭、会改账号状态**：读完权限上报，转发官方 `POST /reading/bookapi/permission/read_end/v:version/`，`duration` 秒数必填为正（0 上游 `100103`）；不接受 `text`/`para_index`。2026-12-26 多配方实测均 `101115 PERMISSION_NOT_SATISFIED`（首章/当前进度章/末章 × duration 60/3600、请求袋版本 70132/74732；duration=0 为 `100103` 参数校验），配方已达业务层，前置权限条件（账号/书籍状态）未满足时上游拒绝且不落账；APK 7.4.7.32 内无该请求构造方，官方触发条件未确证 |

`resource` 只能是 `history`、`shelf_list`、`shelf_info`、`progress_list`、
`progress_batch`、`folder_list`、`folder_detail`、`topping`、`tabs`、
`chase_list`（追更列表）、`chase_shelf`（书架追更视图）、`shelf_check`
（单本在架检查，`book_ids` 恰 1 个）、`shelf_panel`（书架面板信息，
`book_ids` 1–50 个）、`progress_recent`（最近阅读进度）、
`progress_read_items`（单本已读章节列表，`book_ids` 恰 1 个）、
`subscribe_list`、`urge_get`、`video_shelf_list`、`video_shelf_info`。
library 还接受可选 `device_id`、`offset`、`book_type`、`book_ids`、
`folder_id`、`limit`、`tab_type`、`urge_type`、`count`、`book_id`、
`item_id`、`target_user_id`；其中 `progress_batch`/`shelf_panel`
要求非空 `book_ids`，`folder_detail` 要求 `folder_id`。追更/书架
辅助/阅读进度六面与订阅/催更/短剧书架四面配方均来自官方 App
7.4.7.32 静态检查（路径/方法/请求模型字段），2026-12-26 真实账号
只读实测 code=0（`progress_read_items`/`shelf_panel` 的 `book_type`
须为 JSON 数字，字符串形分别回 100103/静默空数据）；
`book_type` 只接受官方 ReadingBookType 值（0–6、35）；
`subscribe_list` 可选 `offset`/`limit`（默认 15，1..=50）/`tab_type`
（1..=15，默认 7）；`urge_get` 要求 `book_id`，可选 `item_id`/
`urge_type`（0/1，默认 0）；`video_shelf_list` 可选
`target_user_id`（缺省为自己）；`video_shelf_info` 可选 `count`
（0..=500，默认 0）/`offset`/`target_user_id`。APK 里的
`/bookshelf/count|exist` 是 App 本地 WiFi 传书服务器路由、不是上游
接口，故不提供（书架计数看 `shelf_list` 载荷）。响应是本地包装
结构，含 `resource`、`device_id`、`upstream_status` 与 `payload`，不是上游 JSON 原样透传。
library 的部分上游失败仍返回 HTTP 200，此时 `payload` 为 `null` 并带 `error`；
客户端必须检查包装结构，不能只看 HTTP 状态。

history 仍是实验性适配：`last_min_read_timestamp_ms` 虽为必填字段，当前转发上游时固定
传 `0`，不要把它当成已生效的分页游标；history 资源本身未完成真实账号验收（网页 Cookie 用于书架/进度/个性化等其余账号面已真实验证）。

凭证只允许出现在 **POST body**（≤16 KiB），query 必须为空，Cookie 必须含非空的
`sessionid` / `sessionid_ss` / `sid_tt`。请求不跟随重定向，也不因失败换设备重试。
library/history 与书签只读三面（`bookmarks/list|personal-list`、
`excerpts/history`）默认开启并转发用户自己的账号 Cookie；不需要时用
`--account=off` 或 `FQ_ACCOUNT_ROUTES=0`（旧名，未设 `--account`/`FQ_ACCOUNT` 时生效） 关闭，关闭后返回 `403`。

默认关闭的二十四条路由（21 条账号写：书架增删/分组、进度、评论/段评回复、书签 add/delete/delete-book/sync、追更、订阅删除、催更、短剧书架更新、书单三面、阅读器工具写四面；另加只读的个性化推荐三面）须显式
`--account=write` 或 `FQ_ACCOUNT_WRITE=1`（旧名，未设 `--account`/`FQ_ACCOUNT` 时生效）；关时返回 `403`，
`--account=off` 一并关闭，`--anonymous-read` 绝不放行。网站侧写要求 Cookie 含
`passport_csrf_token`（提取进 `x-tt-passport-csrf-token` 头，2026-12-19 实测
书架 add/delete 成功；`x-secsdk-csrf-token` 单独或双头均 403），缺失本地 `400` 不照发。
**合规要求**：所有参数本地严格校验（id 纯数字且有界、`index` ≤10000、评论文本
≤500 字、阅读器反馈 `text` ≤500 字且 `para_index` ≤100000、推荐 `tab_type` 只接受官方值、书签枚举只接受官方值且条目/ id 列表
有界、订阅删除 id 列表 ≤50 且 `all_select` 写死 false、催更/短剧
书架枚举只接受官方值、书签路由只接受自身字段、时间戳服务端生成当前时间），超界本地 `400`
绝不透传上游；账号写（含书签写四面、追更、订阅/催更/短剧书架、书单、阅读器工具写面）与带 Cookie 的推荐只读本地真串行
（互斥覆盖上游调用）且两次至少间隔 1 秒，超限 `429`，禁止批量/高频，调用方还应串行并留足
间隔。书架 add/delete/update 与进度同步已真实验证并恢复原样（2026-12-19），段评发表四元组已真实验证（2026-12-19，group_type=15/data_type=1/comment_type=0/commit_source=2）；配方证据与风险见
`docs/ACCOUNT-WRITE-API.md`。响应包装含 `action`、
`upstream_status`、`payload`；上游失败时 `payload` 为 `null` 并带 `error`。

## 健康检查

| 路径 | 语义 |
|---|---|
| `GET /healthz` | 进程活着。恒 `200`，带 `{"devices":N,"status":"ok","sign_health":"ok\|degraded\|unknown"}`（签名健康自检结论，见 OPERATIONS） |
| `GET /readyz` | 池中至少 1 台可用设备时 `200`，否则 `503 {"devices":0,"status":"starting","sign_health":"unknown"}` |

`devices` 是可用设备数（`secret_key` 为 32 位十六进制才计数，空/坏 key 条目不算），
但不证明上游当前可用。冷启动会在后台把池补到最少 5 台可用设备，readyz 在第一台
可用设备出现后就转绿；补池注册失败时自动补池指数退避（封顶 60 秒），管理页
device_pool 状态带 `retry_after_seconds`。就绪探针请用
`/readyz`，存活探针用 `/healthz`——就绪失败就重启容器是错的。
