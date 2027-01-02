# 账号接口族（网站侧 + App 侧书签/划线/追更/订阅/催更/短剧书架/书单/阅读器工具）

> **状态：已实现。** 书架增删/分组、进度同步、评论发表/段评回复、
> Cookie 个性化推荐（首页/channels/series-feed）、书签写四面
> （`bookmarks/add|delete|delete-book|sync`）、追更增删
> （`chase/update`）、订阅删除、催更与短剧书架更新
> （`subscribe/delete`、`urge/add`、`video-shelf/update`）、书单增改与
> 阅读器工具写四面（correction/typo/unlock/read-end，typo 2026-12-26
> 实测 code=0、read-end 达业务层 101115，其余未测）共 24 条路由默认关闭
> （21 条账号写 + 3 条只读的 Cookie 个性化推荐；`--account` 三档默认
> `read` 只读采集），须 `--account=write` /
> `FQ_ACCOUNT_WRITE=1`（旧名，未设 `--account`/`FQ_ACCOUNT` 时生效）显式开启；
> 书签/划线只读三面（`bookmarks/list|personal-list`、`excerpts/history`）
> 与 library 追更/书架辅助/阅读进度/订阅/催更状态/短剧书架只读
> resource 默认开启；`--account=off` 整族关闭，`--anonymous-read`
> 绝不放行。书架 add/delete/update 与进度同步已于 2026-12-19 经
> Maicy 批准真实账号验证并恢复原样，不再称实验性；段评发表四元组
> 已于 2026-12-19 真实验证成功。书签/划线、追更、订阅/催更/短剧
> 书架等 P1 新增面为 2026-12-26 官方 APK 静态配方，同日真实账号实测并修复（见下表各行；excerpt/history 上游恒 101116、sync del 侧 no-op、delete-book/subscribe-delete/urge-add 未测）；书单 add 实测上游 404 疑已下线、info/relation 未测（见文末「书单写面」）。
> 下表其余只读/登录接口（multidetail、用户信息、扫码登录）仍未实现。

> 签名换代影响（2026-12-31/2027-01-01）：账号面请求已随主链切
> v04.10.03 六神签名（aid=1967 常数，注册同链），沙箱真实请求
> 验证书架/历史/个性化推荐 code=0；`FQ_SIGN_PROFILE=legacy` 可回退。

## 来源与证据等级

- 下游公开项目 `momijineko/fanqie-web-reader`（以本项目为数据源的
  Web 阅读器）`routers/user.py`：书架增删/分组移动、进度上报、
  书架批量详情、用户信息、扫码登录。静态阅读，未运行其代码。
- 公开项目 `fysh1010/mcp-server-fanqie` `server/accounts.mjs`：
  扫码登录、书架/进度只读、划线/书签只读（personal_list/list）。
  静态阅读，未运行其代码。
- 两者都是**第三方实证**（作者声称在用），不是官方文档；参数、
  版本号、CSRF 头名在两项目间已有出入（见下）。书架 add/delete 已于 2026-12-19 经 Maicy 批准真实验证（见下）；
  段评发表配方来自 MoYiC6/fanqie-desktop 并已真实验证；段评回复同源
  reply_add 配方已于 2026-12-20 真实验证 code=0；其余未实现条目仍未实测。另：剧评/
  弹幕/剧评回复/digg 四面 2026-12-20 实测上游要求登录态，现统一随
  `--account=write` 门控并注入已保存 Cookie（弹幕、剧评 score=5 均已
  真实验证 code=0；digg 已于 2026-12-27 真实账号闭环验证生效，
  段评 target_type=1 点赞 digg_count 2→3、取消 3→2 恢复原样，
  短剧 target_type=5 未取证）。互动剧集
  action/进度重置（P2 #19，2026-12-26 新增）同随 `--account=write` 门控并
  注入已保存 Cookie，上游路径与请求模型引 APK 静态审计，未真实验证
  （无合法互动剧集 id），首次真实测试须单独批准。

## 接口表（网站侧，host 均为 `fanqienovel.com`）

通用要求：登录 Cookie（含 `sessionid` 与 `passport_csrf_token`）；
写接口另带 CSRF 头——fanqie-web-reader 用 `x-secsdk-csrf-token`，
mcp-server-fanqie 用 `x-tt-passport-csrf-token`，值都取 Cookie 里的
`passport_csrf_token`。**2026-12-19 实测**：仅 `x-tt-passport-csrf-token`
成功；`x-secsdk-csrf-token` 单独或与前者双头并存均 HTTP 403。
另需 `Origin: https://fanqienovel.com` 与浏览器 UA（两项目一致）。

| 能力 | 方法与路径 | 关键参数 | 读写 |
|---|---|---|---|
| 加入书架 | POST `/reading/bookapi/bookshelf/add/v:version/?aid=1967&iid=0&version_code=57700&update_version_code=57700` | JSON `{identify_data:[{book_id, book_type:0, asterisked:false, modify_time:<ms>}], add_book_source:0}` | 写 |
| 移出书架 | POST `/reading/bookapi/bookshelf/delete/v:version/?aid=1967&iid=0&version_code=57700&update_version_code=57700` | JSON `{identify_data:[{book_id, book_type:0, remove_type:1, modify_time:<ms>}]}`（**2026-12-19 实测**：不带 aid/version query 返回 `100103 PARAM_INVALID`，带与 add 相同 query 成功；下游项目未带 query 是其配方错误） | 写 |
| 分组移动 | POST `/reading/bookapi/bookshelf/update/v:version/?aid=1967&iid=0&version_code=57700` | JSON `{book_data:[{book_id, book_type:0, modify_time:<ms>, group_id?, group_name}]}`；**2026-12-19 实测**：group_name 必填且可新建分组，只带 group_id 返回 code=0 但落入未分组，group_id+group_name 双带正常移组并已恢复 | 写 |
| 进度上报 | POST `/api/reader/book/update_progress` | query `book_id, item_id, read_progress, index, read_timestamp=<秒>, genre_type`（**2026-12-19 实测**：原样报回进度行值成功；read_progress 是独立整数而非章序号，genre_type 随书观测到 0，下游写死 read_progress=index/genre_type=1 与行内值不符） | 写 |
| 书架批量详情 | POST `/api/bookshelf/multidetail` | JSON `{books:[{book_id, item_id}]}`，响应 `data.detail_list[]`；mcp 项目每批 20 本 | 只读 |
| 阅读进度列表 | GET `/api/reader/book/progress` | 无参，响应 `data[]`（book_id/item_id/index/read_progress/read_timestamp/genre_type；除 read_progress 为整数外均为字符串数字，2026-12-19 实测） | 只读 |
| 书架列表（网站侧） | GET `/reading/bookapi/bookshelf/info/v:version/?aid=1967&iid=0&version_code=57700&update_version_code=57700` | 响应 `data.book_shelf_info[]`（含 group_id/group_name/add_shelf_time） | 只读 |
| 划线书籍列表 | GET `/reading/reader/bookmark/personal_list/?aid=1967&iid=0&version_code=74132&offset=&limit=` | 响应 `data.personal_bookmark_data[]` + underline/bookmark/notes 计数 | 只读 |
| 划线列表 | GET `/reading/reader/bookmark/list/?aid=1967&iid=0&version_code=74132&book_id=&limit=&offset=&next_id=0` | `next_id=0` 不能省（省了只回子集）；`bookmark_form_type=2` 为划线，正文在 `para_content`；笔记/想法正文该项目未支持 | 只读 |
| 用户信息 | GET `/api/user/info/v2` | 响应含 name/avatar/gender/id | 只读 |
| 扫码登录（取码） | GET `/passport/web/get_qrcode/` | `aid=2503`（1967 会报无权限，两项目一致）、`next=https://fanqienovel.com/` 等 passport 参数；响应 `data.token` + `data.qrcode`（base64 PNG）；`captcha` 非空表示上游加人机校验 | 登录 |
| 扫码登录（轮询） | GET `/passport/web/check_qrconnect/` | `token` + 同组 passport 参数；确认后跟随 `redirect_url` 跳转链收集 fanqienovel.com 域 Cookie，以出现 `sessionid` 为登录成功判据 | 登录 |

注：`v:version` 是字面路径段（与热搜 `rank_list/v:version/` 同类），
不是占位符。

## 与现有账号域的关系

现有账号域（`docs/API.md` 账号采集节）是 **App RPC 只读白名单**：
`POST /api/v1/account/fanqie/library|history`，Cookie 只走请求体，
上游是 `api5-normal-sinfonlineb.fqnovel.com` 的 19 个固定只读 RPC
（shelf_list/shelf_info/tabs/folder_*/progress_*/topping/history，
及 2026-12-26 新增的 chase_list/chase_shelf/shelf_check/shelf_panel/
progress_recent/progress_read_items 与 subscribe_list/urge_get/
video_shelf_list/video_shelf_info，配方来自官方 App 7.4.7.32 静态
检查、2026-12-26 真实账号只读实测均 code=0；APK 的 `/bookshelf/count|exist` 经查是 App 本地
WiFi 传书服务器路由而非上游接口，不提供），
不接受调用方 URL，`--account=off` 可整体关闭。

网站侧接口族与它的差异：

- **能力**：现有域纯只读；网站侧多了书架增删/分组、进度上报三类
  写操作，以及划线/书签、用户信息、扫码登录这些现有域没有的只读/
  登录能力。书架列表、进度列表、批量详情与现有域功能重叠。
- **Cookie 来源**：现有域吃 App/网站 session Cookie（校验
  `sessionid`/`sessionid_ss`/`sid_tt` 非空，2026-12-13 实测网站
  session 可用）；网站侧写接口还要求 `passport_csrf_token` 在
  Cookie 里并回填 CSRF 头，App 抓的 Cookie 未必带这个字段。
  扫码登录产出的正是网站 Cookie 天然带齐的形态。
- **传输**：现有域走固定 origin、无重定向的专用传输；扫码登录
  必须跟随跳转链并收集 Set-Cookie，是另一套传输语义，不能塞进
  现有白名单模型。

## 已实现的路由

| 路由 | 上游 | 备注 |
|---|---|---|
| `POST /api/v1/account/fanqie/shelf/add` | 网站侧 bookshelf/add | Cookie 须含 `passport_csrf_token`，提取进 `x-tt-passport-csrf-token` 头（2026-12-19 真实验证：add 成功入架、delete 成功恢复；`x-secsdk-csrf-token` 单独/双头均 403）；缺 CSRF 本地 400 不照发 |
| `POST /api/v1/account/fanqie/shelf/delete` | 网站侧 bookshelf/delete | 同上；须带 aid/version query（实测不带为 PARAM_INVALID） |
| `POST /api/v1/account/fanqie/shelf/update` | 网站侧 bookshelf/update | `group_name` 必填（实测只带 group_id 无效），`group_id` 可选同带；2026-12-19 真实验证移组并恢复（新建的空测试分组实体留在账号上） |
| `POST /api/v1/account/fanqie/progress/update` | 网站侧 update_progress | `read_timestamp` 服务端生成当前秒 |
| `POST /api/v1/account/fanqie/comments/add` | App 侧 comment/add/v1（设备签名 + Cookie） | 段评形状（`para_index`+`para_content`）默认四元组 group_type=15/data_type=1/comment_type=0/commit_source=2（配方来源 MoYiC6/fanqie-desktop comment_add，2026-12-19 真实账号发送验证 code=0；须真实 device/iid，iid=0 回 103001）；非段评形状四元组仍须调用方显式给出 |
| `POST /api/v1/account/fanqie/comments/reply` | App 侧 reply/add/v1（设备签名 + Cookie） | 段评回复：group_type=15/data_type=1/commit_source=8 写死、无 comment_type、`reply_to_userid` 拼写、楼中楼才带 `reply_to_replyid`（配方来源 MoYiC6/fanqie-desktop reply_add，2026-12-20 回复自己段评真实验证 code=0；host 沿用 sinfonlineb 成功，配方 host 为 sinfonlinec） |
| `POST /api/v1/account/fanqie/subscribe/delete` | App 侧 user/subscribe/delete/v1（设备签名 + Cookie） | APK 7.4.7.32 静态 RPC 模型 `DelUserSubscribeItemRequest`：`{item_id:[...], all_select:false（写死）, not_del_item_id:[], is_online:false, tab_type}`；**未真实账号验证** |
| `POST /api/v1/account/fanqie/urge/add` | App 侧 ugc/urge_update/add/v1（设备签名 + Cookie） | APK 静态模型 `AddUrgeUpdateRequest`：`{book_id, item_id, urge_type}`，官方调用点只设 book_id+item_id、urge_type 留默认 0；**未真实账号验证** |
| `POST /api/v1/account/fanqie/video-shelf/update` | App 侧 bookshelf/video/update/v1（设备签名 + Cookie） | APK 静态模型 `UpdateBookShelfVideoInfoRequest` 单条：`update_bookshelf_video_list:[{book_id, book_type, group_name?, modify_time, video_shelf_operate_type}]` + `is_cancelled:false`；operate 0 入架/1 出架/2 加分组/3 删分组；真实账号闭环验证。同族只读面 subscribe_list/urge_get/video_shelf_list/video_shelf_info 在 library resource 里（同为 APK 静态配方、2026-12-26 实测 code=0）；`video/episode/add|del` 与 `video/series/upsert` 是创作者上传面，不做 |
| `POST /api/v1/account/fanqie/recommend` | App 侧 bookmall/tab/v（只读） | 参数与现有 homepage handler 完全一致（reading724 参数袋 + 首页字段），仅多 Cookie 头这一个变量；放账号域而非给公开 homepage 加可选 cookie，保持「带 cookie 的路由都在 /account/*、永远要 token、可整族关闭」的隔离原则 |
| `POST /api/v1/account/fanqie/recommend/channels` | App 侧 bookmall/tab/v（只读） | 参数与 channel_tabs handler 一致，仅多 Cookie 头；2026-12-19 实测跨条件 Jaccard 0.026 |
| `POST /api/v1/account/fanqie/recommend/series-feed` | App 侧 bookmall/cell/change/v（只读） | 参数与 series_feed handler 一致，仅多 Cookie 头，`cell_id` 必填；2026-12-19 实测同 cell 跨条件 Jaccard 0.067 |
| `POST /api/v1/account/fanqie/bookmarks/list` | App 侧 reader/bookmark/list/（只读，默认开启） | `book_id` 必填，`limit` 默认 20（1..100）/`offset`/`next_id` 有界；真实账号验证 code=0 |
| `POST /api/v1/account/fanqie/bookmarks/personal-list` | App 侧 reader/bookmark/personal_list/（只读，默认开启） | `limit` 默认 20（官方调用方取值）/`offset` 有界；真实账号验证 code=0 |
| `POST /api/v1/account/fanqie/excerpts/history` | App 侧 bookapi/excerpt/history/v:version/（只读，默认开启） | 官方请求模型零字段，不接受分页参数；实测上游恒回 101116（74732 袋+Cookie、web 域+网页 Cookie 等全变体均然，同族接口正常），判定上游坏/已下线，语义未验证 |
| `POST /api/v1/account/fanqie/bookmarks/add` | App 侧 reader/bookmark/add/（写） | `bookmark_data` 1..20 条，枚举只接受官方值（JSON 数字），`para_content`+`line_pos` 必填、`position_info_v2` 服务端派生补齐，不接受 `item_info`；书签/划线建+删闭环验证 |
| `POST /api/v1/account/fanqie/bookmarks/delete` | App 侧 reader/bookmark/del/（写） | `bookmark_ids` 数字 id 数组 1..100；自建条目删除恢复基线验证 |
| `POST /api/v1/account/fanqie/bookmarks/delete-book` | App 侧 reader/bookmark/del_book/（写） | `book_ids` 数字 id 数组 1..100，删整本书全部书签；未真实账号验证 |
| `POST /api/v1/account/fanqie/bookmarks/sync` | App 侧 reader/bookmark/sync/（写） | `add_bookmark_data`/`del_bookmark_ids` 至少一侧非空；add 侧验证（划线/笔记），del 侧实测 no-op，删条目用 delete |
| `POST /api/v1/account/fanqie/chase/update` | App 侧 chase_book/update/v1（设备签名 + Cookie） | `update_datas:[{book_id,is_add,book_type}]` 单本；配方来自官方 App 7.4.7.32 静态检查（UpdateChaseBookRequest/UpdateChaseBookData 字段），`book_type` 须 JSON 数字；真实账号 toggle+恢复验证；默认关、串行限速同其它账号写 |
| `POST /api/v1/account/fanqie/booklist/add` | App 侧 bookapi/booklist/add/（设备签名 + Cookie） | P2 书单加书/建单（模型 `group_name`/`book_list[]`/`booklist_ids[]`，`description` 无此字段带了本地 400）；2026-12-26 矩阵探测上游恒 404、未建单，判定已下线，保留路由透传 |
| `POST /api/v1/account/fanqie/booklist/info/update` | App 侧 bookapi/booklist/info/update/（设备签名 + Cookie） | P2 书单改名（`list_id`/`list_name`/`req_type=1`）；无合法书单 id 未实测 |
| `POST /api/v1/account/fanqie/booklist/relation/update` | App 侧 bookapi/booklist/relation/update/（设备签名 + Cookie） | P2 书单关系更新（`target_list_id`/`books[]`/`req_type` 1 加 2 删）；未实测 |
| `POST /api/v1/account/fanqie/reader/correction` | App 侧 reader/book/chapter/correction/v:version/ | 阅读器纠错（P2 #18）；`book_id`/`item_id`/`text` 必填，`para_index`/`correct_type`/`wrong_words`/`correct_words`/`context_content` 可选。载荷按官方模型（数值 id + `written_report_data`），不可逆未实测 |
| `POST /api/v1/account/fanqie/reader/typo` | App 侧 reader/feedback/typo/ | 错别字反馈（嵌套 `feedback_data.written_report_data`）。2026-12-26 实测 code=0 |
| `POST /api/v1/account/fanqie/reader/unlock` | App 侧 bookapi/item/content/unlock/v:version/ | 内容解锁，**可能消耗账号权益**；`book_id`/`item_id` 必填、`chapter_num` 可选，数值 id。未实测 |
| `POST /api/v1/account/fanqie/reader/read-end` | App 侧 bookapi/permission/read_end/v:version/ | 读完权限上报；`book_id`/`item_id`/`duration`（秒，正数）必填。2026-12-26 首章/进度章/末章 × duration 60/3600 多配方实测均 101115 PERMISSION_NOT_SATISFIED（达业务层、前置条件未满足、未落账） |

**合规要求（硬约束）**：发送任何与真实 Cookie 账号关联的数据包前必须
合规校验——参数与官方客户端正常请求一致、数值有界，绝不为了测试发
离谱数值。实现层从严：id 纯数字 ≤19 位且为正、`index` ≤10000、评论
文本 ≤500 字、阅读器反馈 text ≤500 字且 para_index ≤100000、分组名 ≤32 字、推荐 `tab_type` 只接受官方值
{2,5,8,9,11,16,24}、`offset` ≤1000，超界本地 400 绝不透传；时间戳
服务端生成当前时间；账号操作本地真串行（互斥锁覆盖上游调用，
带 Cookie 的 recommend 只读同等对待）且两次开始至少间隔 1 秒，
超限 429，禁止批量/高频，调用方仍应串行并留足间隔。评论枚举
四元组（含 `comment_type`）统一有界 0..=10000（已知官方最大值
弹幕 commit_source=1500，留一个数量级余量），CSRF 值须为可打印
ASCII 且无空白/控制符，超界/异形本地 400。日志不打 body，错误
不回显 cookie。

**个性化推荐只读验证（2026-12-18 单对样本，2026-12-19 多轮对照）**：
直连上游 homepage，官方参数袋、唯一变量 Cookie 头，串行间隔 ≥3.5 秒。
tab_type=2 三轮对照：无 Cookie 三轮 id 集合完全相同（确定性通用流），
带 Cookie 每轮重洗（轮间 Jaccard 0.10–0.17），跨条件近乎不交
（Jaccard 0.00–0.02），个性化信号强。tab 5/8/9/24、channels、
series-feed 同 cell 跨条件 Jaccard 分别约 0.09/0.09/0.09/0.14/0.03/0.07，
均受 Cookie 影响；榜单 cell 集合跨条件 Jaccard 0.714，框架大体稳定。
session 分页未打通：next_offset=12 作 offset 回空响应，session+offset=0
等于重新洗牌，故 recommend 不透传 session_id、offset 仅 0 有效。
网站侧 fanqienovel.com 无官方个性化推荐接口证据（首页带/不带 Cookie
近乎同字节）。未记录书名内容与 cookie 值。

## 风险与现状（2026-12-18 已实现后）

1. **改账号状态**：书架增删/分组/进度上报/评论发表会真实修改
   用户账号，误操作（客户端 bug、重试、并发）直接作用在账号上，
   且没有撤销接口证据。现状：默认关闭、显式开启才放行；本地真
   串行 + 1 秒 pacing 防并发/批量；书架增删/分组与进度已真实验证并恢复；段评发表已真实验证（2026-12-19）、剧评发表已真实验证（2026-12-20，score=5）；非段评的书评四元组仍未实测，首次真实测试须单独批准。
2. **鉴权模型**：本服务 token 无 scope，token 泄露代价在开启后
   从「读数据」变成「改账号」。现状：`--account` 三档
   （默认 `read`，`write` 才放行写、`off` 整族关闭）+
   `--anonymous-read` 永不放行隔离；写专用 token
   未做，开启前应评估 token 持有者范围。
3. **凭据保管**：请求体带入的 Cookie 只在单次请求内使用、不记录；
   管理页网页登录/手动粘贴保存的 Cookie 以 pool key 加密落盘
   `<data-dir>/cookie.enc`（Unix `0600`、永不回显、可删除），与
   `pool.key` 成对才可解，备份按凭据保护。扫码登录（passport 二维码）
   未实现；若将来做，保管还是交回调用方须先决策。
4. **风控**：网站侧写接口的频率/行为风控仍未知。现状：参数
   本地严格有界校验、真串行 + pacing、禁止批量/高频；触发
   验证码/账号异常的代价仍由用户账号承担，已验证操作（含段评发表）未触发风控。
5. **审计**：现状只有 access log 记路径，不记谁改了哪本书；
   审计日志（不记录 Cookie/CSRF 值）未做，开启写接口前应补。
6. **证据强度**：书架/进度配方已真实验证；段评四元组与剧评发表已真实验证，非段评的书评四元组仍是静态证据；个性化
   推荐有多轮只读对照（强，见上）。真实写验证须逐条单独批准。

## 后续切分（现状与未做项）

- 已做（默认关闭）：书架增删/分组、进度同步、评论
  发表（段评默认四元组已验证）、Cookie 个性化推荐三面。
- 已做（2026-12-26，APK 静态配方、同日真实账号实测）：书签/划线/笔记
  只读三面（`bookmarks/list`、`bookmarks/personal-list`、
  `excerpts/history`，默认开启）与写四面（`bookmarks/add|delete|
  delete-book|sync`，默认关闭随 `--account=write`，与既有账号写
  共用串行+pacing 门）。证据：官方 7.4.7.32 APK dex 中 KMP RPC
  路径字符串 + 请求模型字段/@SerializedName/枚举值
  （bookmark_type 1..3、bookmark_form_type 1 书签/2 划线/3 笔记、
  line_type 0..2；`GetExcerptHistoryRequest` 零字段故 history
  不接受分页参数；personal-list 官方调用方 limit=20）。
  传输形状沿用已验证账号路由（reading724 query 袋 + 设备签名 +
  Cookie，GET 字段进 query、POST JSON body）；实测结论：只读
  list/personal-list code=0，add/delete 与 sync add 侧闭环验证
  （`para_content`+`line_pos` 必填、`position_info_v2` 服务端
  派生），`excerpts/history` 上游恒 101116 判定坏/已下线、sync
  del 侧 no-op、`delete-book` 未测。
  每条路由只接受自身字段（异面字段本地 400），参数校验在取
  设备之前完成，拒绝的输入不占设备身份。
- 已做（2026-12-26，APK 静态配方、同日真实账号实测 code=0）：追更/书架辅助/
  阅读进度只读 resource 六个（`chase_list`、`chase_shelf`、
  `shelf_check`、`shelf_panel`、`progress_recent`、
  `progress_read_items`，默认开启）与追更写面 `chase/update`
  （默认关闭随 `--account=write`，单本、串行限速）。
- 已做（2026-12-26，APK 静态配方、同日真实账号实测：只读四面 code=0、短剧书架写闭环，订阅删除/催更未测）：订阅/催更/
  短剧书架只读 resource 四个（`subscribe_list`、`urge_get`、
  `video_shelf_list`、`video_shelf_info`，默认开启）与写三面
  （`subscribe/delete`、`urge/add`、`video-shelf/update`，默认关闭
  随 `--account=write`；订阅删除 `all_select` 写死 false、短剧书架
  单条操作）。`video/episode/add|del` 与 `video/series/upsert` 为
  创作者上传面，不做。
- 未做只读：用户信息、书架批量详情、网站侧
  书架/进度列表——与现有域同为只读白名单模型，风险最低。
- 未做登录：扫码登录涉及凭据保管模型，先定保管还是交回
  调用方再议。

以上不是承诺；做到哪一档，由 Maicy 决策。


## 书单写面（P2，add 实测上游 404 判定已下线，info/relation 未测）

`POST /api/v1/account/fanqie/booklist/add|info/update|relation/update`
转发 App 侧 `reading/bookapi/booklist/add/`、`info/update/`、
`relation/update/`（签名 POST + Cookie 头 + 真实 device/iid，与段评
发表同形）。上游路径与载荷模型为官方 7.4.7.32 APK dex 注解/模型
静态事实（add=`group_name`/`book_list[]`/`booklist_ids[]`、
info/update=`list_id`/`list_name`/`req_type=1`、
relation/update=`target_list_id`/`books[]`/`req_type` 1 加 2 删；
`description` 模型无此字段，带了本地 400）。2026-12-26 以不存在的
booklist_id 矩阵探测 add 上游恒 404、未建单（判定已下线，保留
路由透传），info/relation 无合法书单 id 未测。本地有界：
id 纯数字、`title` ≤64 字；add 须 `booklist_id`+`book_id`（加书）
或 `title`（建单），info/update 须 `title`。
