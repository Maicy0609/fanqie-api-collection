# Changelog

本文件记录**本项目自身**的变更，格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本号遵循语义化版本。

与上游 `fqapp` 的同步记录（基线、批次、偏离、验证表）**不在这里**，见
[`docs/UPSTREAM.md`](docs/UPSTREAM.md)。上游在 2026-12-02 删除了 Rust 源码，
因此本文件从此只描述本项目自己的演进。

## [Unreleased]

### Changed

- 管理页宽屏布局：内容区 980px 贴左改为 1240px 居中限宽、左右留白对称，概览卡
  四列等宽、间距舒展，间距与字号层级按 8pt 网格统一；1920/1366/768/390
  四档与深浅主题截图量测验证。

- 文档分类整理：历史分析三篇（PORTING-ANALYSIS、backend-analysis、
  CLIENT-MIGRATION）归档至 `docs/archive/`，现行手册保留 `docs/`
  一级并新增 `docs/README.md` 索引；删除 `PROTEST-2026-12-05.md`，
  合规立场保留在 UPSTREAM §1.8；修正 UPSTREAM-PROFILE 签名切默认
  等过时断言，风控登记摘入其 §4。

### Fixed

- **短剧弹幕改走视频面 transport**：弹幕列表属短视频客户端，
  阅读面（aid=1967）打它 HTTP 200 但 Code=110001 无数据；改走
  aid=8662 播放袋 + fqnovela host，body 补 aid/compliance_status/
  恒发 cursor/guide types，时长缺省给一小时窗口、超一天 clamp
  （借鉴 ui70/novel-core 4b68c51，GPL-3.0，代码自写）。
- **漫画章节主路修复**：老袋 reader/full+batch_full
  （reading.snssdk.com、version_code=66.9）上游回空 body 导致
  `/manga/{item_id}` 500；改为 novel DH picInfos 解密落地为主路，
  空响应/解析/传输失败回退 full/mget 同章副本（picInfos 或
  materials 远程链接，须带 `book_id`），明确拒绝信封（非零 code）
  透传不回退，老袋请求删除。`api_type` 兼容保留忽略。
- **漫画章节页完整性**：逐页下载对 CDN 网关失败（502/503/504）与
  传输错误有限重试（429 一次、其余 4xx 不重试，整章共享重试预算，
  签名 URL 不进日志）；重试后仍缺页不再静默返回变短列表，响应带
  `incomplete`/`missing_pages`/`total_pages` 标明缺失页位置；
  skeleton 重复位置保位置、material 缺口计入缺页；图片缓存命中
  校验文件长度，截断文件不再永久供坏图；HEIC/HEIF brand 识别。
  完整性语义借鉴 ui70/novel-core 漫画提交（091b502/33c13a8，
  GPL-3.0），实现自写。
- **设备补池失败退避**：自动补池注册失败后指数退避（封顶 60 秒，
  成功清零），窗口内不再每请求触发注册；管理页 device_pool 状态
  新增 `retry_after_seconds`。`devices` 计数改为可用设备数
  （`secret_key` 须 32 位十六进制），空/坏 key 条目不再让
  `/healthz`、`/readyz` 误报就绪。行为参考 ui70/novel-core
  `3907382`（GPL-3.0），独立实现。

### Added

- 文档补记 ECDH 适用范围：仅小说图文单章面 `reader/content/v1`，
  `full`/`batch_full`/`full/mget` 与漫画/听书/短剧无 ECDH 变体；
  官方开关经 settings/v3 下发 `novel_encrypt_config.advanced`
  （默认 false），`FQ_CONTENT_ECDH` 与之等价、不跟随灰度
  （2027-01-02 探索结论，见 docs/OPERATIONS.md）。

## [1.3.0] - 2027-01-02

### Added

- **签名健康自检**：设备池就绪后及每 6 小时用一条匿名只读搜索探测
  当前签名是否被上游接受；连续 3 次被拒后日志警告并提示试
  `FQ_SIGN_PROFILE=legacy`，`/healthz`、`/readyz` 新增 `sign_health`
  字段（`ok`/`degraded`/`unknown`）。网络错误不判死；上游重定向
  （离线测试）时不探测。不新增 API 路径。
- Dependabot 每周检查 cargo 与 GitHub Actions 依赖更新。
- **Release 二进制 CI**：发版时自动构建 Windows x86_64、Linux x86_64、
  Linux aarch64 三平台包并上传 Release（含 SHA256SUMS），也可手动
  dispatch 给已有 tag 补传。
- 文档补记 `chapters/batch` 上游单次最多返回 30 章正文（2027-01-02
  实测），整本拉取按 30 章/批串行。
- **medusa f13 十六分支全解**：family0 SHA 骨架（0/3/6/9/12/15）、
  family1 Whirlpool 类变体（1/4/7/10/13）、family2 MD5 骨架
  （2/5/8/11/14）全部纯算 byte-exact（fanqie-apk findings §10，
  十六 native 样本全匹配）；生产 ts 轮询到 branch∈{5,12} 退役，
  签名时间戳不再偏移。
- **ECDH 章节内容路线（可选）**：`FQ_CONTENT_ECDH=1` 时图文 DH 正文面
  改走 secp256r1 ECDH（`advanced=1` 声明，与官方 App
  `novel_encrypt_config.advanced` 同义），失败自动回退 DH；默认仍 DH。
  配方来自 fanqie-apk 逆向（`ecdh-content-findings.md`），2027-01-02
  真实请求验证 code=0 正文解密成功。

### Security

- 管理页 session cookie 在 TLS 反代后（`X-Forwarded-Proto: https` 或
  `FQ_ADMIN_COOKIE_SECURE=1`）自动带 `Secure` 属性；纯本地 http 不加，
  避免浏览器不回传。

## [1.2.0] - 2027-01-01

### Added

- **主链签名 v04.10.03 profile（已切默认）**：含 `aid` 的普通/账号请求改发
  APK 7.4.7.32 的新 6 头（x-khronos、短 x-argus、x-gorgon、x-helios、
  短 x-ladon、x-medusa，license 1394812046、fanqie SIGN_KEY、
  marker 0x99），配方来自维护者 fanqie-apk 逆向成果（libmetasec_ml.so
  v04.10.03 Unicorn 仿真 4/4 样本逐字节复现），独立实现；medusa
  设备字段接真实设备 profile。2027-01-01 切为默认，
  `FQ_SIGN_PROFILE=legacy` 回退旧签名（逐字节不变）。第三轮全覆盖（fanqie-apk §9）：注册 URL 带
  aid 时 native 返回同一套 6 头（无注册专属链，注册样本黄金向量
  钉住），故注册不再钉 Legacy、registerkey 的 x-ss-stub 在新
  profile 下改官方调用方的大写 MD5；aid=8662 袋按 app profile
  切 8662 常数（SIGN_KEY/license 646637794/gorgon 0x04060400/
  marker 0xca，argus/ladon 沿用 ARGUS_LICENSE 全 bean，f21 按
  version_name 7.4.7.x 取 369、其余 312）；无 aid 请求只发
  per-app X-Neptune 常量 + 大写 stub。8662 旧袋（视频详情
  7.1.3.32）与全新设备注册已于 2027-01-01 沙箱真实请求验证
  code=0。黄金向量钉住 5 头逐字节与
  medusa 信封层；2026-12-31 沙箱真实请求实测 search/strategy/
  detail/directory/comments/read-progress/homepage 与 Cookie
  个性化推荐均 code=0；POST gorgon body 段仍待更多样本。
  medusa f13 第二轮成果已同步（fanqie-apk §8）：公共尾字已解
  （16/16 分支样本命中）、branch 5（MD5 骨架）与 branch 12
  （SHA 骨架）全 20 字节复现，生产路径把签名 ts 在 ±16 秒内
  轮询到 branch∈{5,12} 使每请求 f13 全对；剩余 14 分支参数
  嵌在混淆 VM 字节码中未逆出，被轮询绕过。基线 identical 65→64 /
  deviates 42→43 / local_only 32→33，已登记 UPSTREAM §3.3。

## [1.1.0] - 2026-12-31

### Added

- **阅读器策略 `books/{book_id}/strategy`**：新增只读路由，转发官方
  `GET /reading/reader/strategy/v`（c 机、DeviceSigned + reading724
  参数袋 + Cronet 列表头 + cdid，完结页推荐开关读
  `data.book_end_strategy.enable_recommend`，响应原样透传）。配方事实
  引 ui70/novel-core 静态审计（GPL-3.0），独立实现；不发送
  `klink_egdi`（chapters/infos 已实机证明可省）；book_id 非数字本地
  400 不打上游。mock 契约测试钉住 method/path/query/头；2026-12-31 维护者实机验证 code=0（enable_recommend=true）。
  文档路径 163→164，注册 API 123→124，基线计数不变，已登记
  UPSTREAM §3.3。
- **继续阅读推荐 `recommend/read-progress`**：新增
  `GET /api/v1/recommend/read-progress`，转发官方
  `read_progress/recommend/`（c 域、DeviceSigned、reading724 参数袋、
  cdid），开屏/首页「继续阅读」推荐，匿名可拉、响应原样透传。
  配方事实引 ui70/novel-core（GPL-3.0）静态审计，独立实现；
  与上游有意不同：不发送 `klink_egdi`（已实机证明可省），
  `landing_tab_type` 限 0–100、`latest_launch_time` 限
  2000–2100 年间秒级时间戳（缺省当前时间），超界 400 不打上游。
  mock 契约测试钉住 method/path/query；2026-12-31 维护者实机验证 code=0。
  文档路径 164→165、注册 API 124→125，基线 identical 66→65 /
  deviates 40→41 / local_only 31→32，已登记 UPSTREAM §3.3。

### Fixed

- **V5 gorgon 风险标志清零**：`generate_v5_gorgon` 输出前缀的 legacy
  risk flags `0x40,0x01` 改为 `0,0`。番茄上游 2026-12-02 收紧请求
  校验后拒绝这两个标志，表现为播放门 HTTP 200 空 body（行为规格
  参考 ui70/novel-core `bc7b9ed`，GPL-3.0）；medusa FLAGS 此前已
  清零，legacy `generate_x_gorgon`（仅设备注册时用）未动。测试
  向量同步更新（`840434124001…` → `840434120000…`）。gorgon.rs /
  v5.rs 原已是 deviates，基线计数不变。2026-12-31 维护者实机
  短剧取流验证通过（video_url/key_hex/variants 正常）。
- **x-argus bean 设备型号与 query 袋对齐**：bean 子消息 23 字段 1
  此前写死 `NX551J`，与播放 query 的 `PGT-AN10`、reading724 袋的
  `25053RT47C` 等画像不一致；现取 query 的 `device_type` 真值，
  缺失/为空回退 `NX551J`（registerkey 不变）。行为规格参考
  ui70/novel-core `bc7b9ed`（GPL-3.0），独立实现；单测钉住
  真值/回退。argus.rs 由 identical 转 deviates（identical 67→66、
  deviates 40→41）。2026-12-31 维护者实机验证：搜索/评论/详情/取流均 code=0。
- **书评/段评回复 cursor 分页**：`comment_replies` 此前不透传
  `cursor`、`need_count` 写死 true，回复超过一页（count 上限 50）
  无法翻页。现读取 `cursor` 参数（本地有界校验 ≤512、无空白/
  控制字符，超限 400 不打上游），非空时写入上游 body 并令
  `need_count=false`；首页面请求形状不变。行为规格参考
  ui70/novel-core `16f1e47`（GPL-3.0），独立实现；mock 契约
  测试钉住首页面/翻页/超限三态。comments.rs 原已是 deviates，
  基线计数不变。2026-12-31 维护者实机真实翻页验证（cursor 1→2）。

- **digg 点赞文档口径更新为已验证**：2026-12-27 真实账号闭环实测
  生效（段评 `target_type=1`：点赞 `digg_count` 2→3、取消点赞
  3→2，恢复原样），master 现行配方（b 机 + reading724 袋 +
  五字段 body）本来就能用，无需换 host/参数袋；先前两次空 body
  未生效是直发脚本形状问题。短剧 `target_type=5` 仍未取证。
  仅文档更新，代码未改。

- **段评回复头像 HEIC 裂图**：`comment_replies` 在 `comment_source=503`
  时把请求画像降为 `os_api=28`/`os_version=9`（Android 9），让上游
  下发 JPEG/PNG 头像而非不少客户端解不了的 HEIC；书评回复（501）
  保持原画像。行为规格参考 ui70/novel-core `ed9fc40`（GPL-3.0），
  独立实现；契约测试钉住 503→28/9、501→36/16。comments.rs 原已是
  deviates，基线计数不变。

### Removed

- **删除死路由 `/api/v1/articles/{item_id}`**（内部名 `toutiao_article`）：上游 fqapp 遗留、从未注册 handler、恒返回 `404 unsupported api type`，2026-12-26 维护者决定删除。router 分支、API.md/README 标注与检查器 `KNOWN_UNIMPLEMENTED` 清单（现为空集）一并清理；文档路径 164→163，注册 API 仍 123，基线 identical 68→67 / deviates 39→40。

## [1.0.0] - 2026-12-26

### Added

- **账号书签/划线/笔记 + 划线历史**：新增 7 条 account 路由——只读
  `bookmarks/list`（单书）、`bookmarks/personal-list`（按书聚合计数）、
  `excerpts/history`（跨书划线历史，官方请求模型零字段、不接受分页参数）
  默认开启；写面 `bookmarks/add|delete|delete-book|sync` 须
  `--account=write`，与既有账号写共用串行+pacing 门。配方来自官方
  com.dragon.read 7.4.7.32 APK 静态分析（dex 路径字符串 + 请求模型
  字段/@SerializedName/枚举值，2026-12-26），参数本地有界校验
  （limit 1..100、条目 ≤20、id 列表 ≤100、枚举只接受官方值），
  mock 契约测试钉住 method/path/query/body；每条路由只接受自身
  字段，校验在取设备前完成。2026-12-26 真实账号实测：只读
  list/personal-list code=0，add/delete 与 sync 的 add 侧建+删
  闭环验证（见 Fixed 的 position_info_v2 派生）；坏面如实标注——
  `excerpts/history` 上游恒 101116 判定坏/已下线、sync 的 del 侧
  对服务端分配 id 为 no-op，`delete-book` 未测。文档路径 80→87，
  已登记 UPSTREAM §3.3。
- **追更/书架辅助/阅读进度只读面 + 追更写面**：library 新增 6 个只读
  resource（`chase_list`、`chase_shelf`、`shelf_check`、`shelf_panel`、
  `progress_recent`、`progress_read_items`，9→15 个固定 RPC，参数本地
  有界、超界 400 不打上游）；新增默认关闭的
  `POST /api/v1/account/fanqie/chase/update`（单本加入/移出追更，随
  `--account=write` 门控、串行限速）。配方来自官方 App 7.4.7.32 静态
  检查（RpcOperation 路径/方法 + 请求模型字段），mock 契约测试钉住
  形状；2026-12-26 真实账号实测六个只读 resource 均 code=0、
  `chase/update` toggle+恢复验证（`book_type` 须 JSON 数字，见
  Fixed）。APK 的 `/bookshelf/count|exist` 经查是 App
  本地 WiFi 传书服务器路由、非上游接口，不提供。文档路径 87→88。
- **订阅/催更 + 短剧书架（APK 静态配方，2026-12-26 真实账号实测）**：只读面进
  library resource（`subscribe_list`、`urge_get`、`video_shelf_list`、
  `video_shelf_info`，默认开启档）；写面三条默认关闭、须
  `--account=write`（`subscribe/delete`、`urge/add`、
  `video-shelf/update`），参数本地有界（枚举只接受 APK 模型官方值、
  订阅删除 `all_select` 写死 false、短剧书架单条操作），串行 + 1 秒
  pacing 与既有账号写一致。配方源自官方 APK 7.4.7.32 的 RPC 注解、
  请求模型字段与调用点静态事实（只取接口事实、实现自写）；
  `video/episode/add|del`、`video/series/upsert` 为创作者上传面不做。
  实测：四个只读 resource code=0、`video-shelf/update` 入架/分组/
  出架闭环验证；`subscribe/delete`、`urge/add` 未测。文档路径
  88→91，library 固定只读 RPC 15→19。
- **P2 分类/榜单 + 书单 + 书籍辅助**：新增 19 条只读路由（`category/list|newbooklist|newlist|daily-ranklist|landing|cell|video-info|booklist`、`rank/random|sequence`、`booklists/{id}`、`books/{id}/rank|related-book|update-info|extra|last-page|good-comments|widget|name`）与 3 条默认关闭的书单账号写（`account/fanqie/booklist/add|info/update|relation/update`，随 `--account=write` 门控）。上游路径来自官方 7.4.7.32 APK dex 字符串静态抽取（只取接口事实，未运行、未抄代码）；参数按 APK 请求模型映射、本地有界校验（超界 400 不打上游），mock 契约测试钉住形状。2026-12-26 真实探测复核：category list/daily-ranklist/landing/video-info、books/name 等 code=0；坏面如实标注——newlist 恒 101101（上游间歇故障）、cell/rank-random/rank-sequence 恒 100103、good-comments 恒 101116 判定坏/已下线、书单 add 上游恒 404 判定已下线，书单 info/relation 无合法书单 id 未测（矩阵结论见 Fixed 与 API.md 各行）。文档路径 91→113、注册 API 57→76，local_only 22→24，已登记 UPSTREAM §3.3。
- **漫画增强 + 听书/TTS 增强十一面（P2 #16/#17）**：新增
  `GET /api/v1/manga/books/{book_id}/detail`、`/manga/conf`、
  `/manga/multi-full-image`、`/manga/recommend`、`/audio/batch-play`、
  `/audio/playurl`、`/audio/ttsinfo`、`/audio/streamtts/item`、
  `/audio/streamtts/template`、`/reader/font`、`/reader/font/types`，
  分别转发官方 `comic_tab/comic_detail/`、`reader/comic/conf/`、
  `reader/multi_full_image/`、`reader/book/recommend_comic/`、
  `bookapi/audio/batch_play|playurl/`、`reader/ttsinfo/`、
  `media/streamtts/item|template/`、`reader/font/get|get_font_types/`。
  上游路径事实来自 fanqie.apk 7.4.7.32 静态逆向报告（2026-12-26，
  只抽路径、未抄代码）；参数按 APK 请求模型映射（见 Fixed 的
  配方修复），响应透传信封（播放类三面对已知 video_model
  嵌套形状补 `key_hex`）。本地有界校验：id 纯数字 ≤19 位、批量 id
  去重保序 ≤20 个、分页有界，超界 400 不打上游；参数白名单、不注入
  Cookie。mock 契约测试钉住路由→上游路径映射。2026-12-26 真实
  探测：漫画四面、batch-play、ttsinfo、streamtts-template、
  font/types 与 playurl（真实 tone_id）code=0；streamtts/item
  真实 tone 回 102034 带音频信息、tone=0 上游空 body；
  `reader/font`（font/get）未验证。文档路径 113→124、
  注册 API 76→87，local_only 24→26，已登记 UPSTREAM §3.3。
- **互动小说 + 短剧增强（P2 #19/#20）**：新增 13 条路径（文档路径 124→137、注册
  API 87→100）：互动小说列表/配置/批量信息、互动剧集信息/节点/背包面板/广告
  策略、续看 AB、短剧推荐书、阅读器相关短剧、短剧反馈信息为只读转发；
  互动动作与进度重置为登录绑定写（须 `--account=write` + 已保存 Cookie、
  POST only、参数本地有界、上游只尝试一次）。上游路径与请求模型
  来自 7.4.7.32 APK 静态审计，mock 契约测试钉住形状。2026-12-26
  真实探测：互动小说列表/conf/multi-info、continue-watch-ab、
  recommend-book、related-video code=0；普通剧集的
  interactive/point/backpack/ad-strategy 回 101116/100103、
  feedback-info 101116，无合法互动剧集 id、互动成功路径与
  action/进度重置未真实验证。local_only 26→28，已登记 UPSTREAM §3.3。
- **阅读器工具（P2 #18）**：只读三面 `GET /api/v1/reader/dictionary|bookcard|highlight`（设备签名，转发官方 `reader/annotation/query_dictionary`、`reader/annotation/get_bookcard`、`reader/book/highlight`）；写四面 `POST /api/v1/account/fanqie/reader/correction|typo|unlock|read-end`（默认关闭、须 `--account=write`，转发官方 `reader/book/chapter/correction`、`reader/feedback/typo`、`bookapi/item/content/unlock`、`bookapi/permission/read_end`，unlock 可能消耗账号权益）。上游路径/方法引 fanqie.apk 7.4.7.32 静态字符串（只取接口事实、未抄代码）；参数本地有界（id 纯数字正数 ≤19 位、`word` ≤64 字、反馈 `text` ≤500 字、`para_index` ≤100000，超界 400 不打上游），写面沿用账号串行+1 秒限速，mock 契约测试钉住形状。2026-12-26 真实探测：只读三面 code=0、typo code=0、read-end 多配方均 101115（达业务层、前置权限未满足、未落账）；correction 不可逆未测、unlock 可能消耗权益未测。文档路径 137→144、注册 API 100→103，local_only 28→30，已登记 UPSTREAM §3.3。
- **P2 搜索增强 + AI 搜索 20 条**：新增 `search/full-content|reader-content|after-read|hot-tag|topic-suggest|vision|baike-landing|user-info`、`search/ai/common|conversation-info|latest-messages|load-more-messages|post-chat-event|im-chat-event|clear-messages|delete-message-range|update-feedback|answer-card`、`search/ai-dict/guess-query|content-feedback`，转发官方 `bookapi/search/*`、`ai_search_stream/*`、`ai_answer_card_stream/`、`bookapi/ai_dict/*`（路径/方法引 fanqie.apk 7.4.7.32 静态注解，三条无方法注解者为推断）。参数本地白名单有界校验（超界 400 不打上游）、白名单外不转发、不注入 Cookie；上游 POST 面（含 vision/AI 会话读面）本地只认 POST（GET 405）、永远要 token 但不绑 `--account=write`，写面上游只尝试一次；流式三面整包聚合（SSE/NDJSON → `data.events[]`，非增量透传）。参数按 APK 请求模型映射，mock 契约测试钉住形状。2026-12-26 真实探测：reader-content/after-read/hot-tag/topic-suggest/user-info/ai-common/guess-query/content-feedback 与 answer-card（补齐必填组合，见 Fixed）code=0；坏面如实标注——full-content 上游恒 404 判定已下线、baike-landing 恒 101116 判定坏/已下线、post-chat-event 上游 HTTP 400；vision 与 AI 会话类无合法 id 未测。文档路径 144→164、注册 API 103→123，local_only 30→31，已登记 UPSTREAM §3.3。

### Fixed

- **P1 新增面真实账号实测修复（2026-12-26，全部恢复基线）**：
  `progress_read_items`、`shelf_panel`、`chase/update` 的
  `book_type` 改发 JSON 数字（字符串形分别回 100103/静默空数据/
  100103，数字形真实返回/toggle 成功）；书签条目服务端按
  `line_pos` 派生补齐上游必填的 `position_info_v2`，且
  `para_content`+`line_pos` 改本地必填（缺失上游回 101013），
  纯书签（form=1）与笔记（form=3）sync-add 由此可用；本地
  `item_version` 上限 32→128（真实值 49–50 字符曾被本地拒）。
  仍未解：`excerpts/history` 上游恒回 101116（补试 74732 签名袋+
  Cookie 与 web 域+网页 Cookie 仍然，同族 excerpt/list 无 Cookie
  code=0，判定上游服务坏/已下线，保留官方字面 `v:version` 路径）、`bookmarks/sync` del 侧
  对服务端分配 id 为 no-op（删条目用 `bookmarks/delete`，已验证）。
- **P2 五坏面矩阵深挖闭环（2026-12-26）**：search/full-content、
  category/newlist、category/cell、rank/random|sequence、
  account booklist/add 以路径形态（`/v`/`v:version/`/尾斜杠）×
  参数袋（70132/72432/74732）× host（a/b/c）× 补 `req_id` 等
  公共/业务参数串行矩阵真实探测（对照 landing code=0）：
  full-content 与 booklist/add 恒上游 404（后者以不存在
  booklist_id 探路由、未建单），判定已下线；newlist 恒
  `101101 REQ_ID_GET_ERROR`（省略 genre_type 偶发一次 code=0
  未复现，上游间歇故障）；cell/rank 恒 `100103`（真实分类 id、
  枚举扫、逐字段去掉缺省均同）。五面保留官方路由如实透传，
  矩阵结论写入 API.md 各行。本地契约修正：newlist 文档参数
  `gender` 此前被忽略，现作 `category_gender` 别名生效，
  `genre_type` 改仅传了才转发；cell `category_tab` 别名此前
  同样被忽略，现作 `new_category_tab` 别名生效。
- **AI answer-card 必填组合确证（2026-12-26 深挖）**：缺
  `conv_app_id=1000`、`ai_answer_card_scene=1`、上游字符串
  `scene="search"`、`event="user_query"` 任一或 SSE
  `Accept: text/event-stream` 头均上游 HTTP 400，补齐后实测
  code=0；注入账号 Cookie 反而 400，故不注入。本地缺省自动
  补齐四字段（新本地参数 `ai_scene`→上游 `scene`，另接受
  `search_source_id`，调用方传值覆盖缺省），流式面统一带
  SSE Accept/Cache-Control 头。真实 `search_id` 含 `#`/`@`，
  本地校验放行这两个字符（其余标点仍 400）。
- **audio/playurl 音色语义确证（2026-12-26 深挖）**：单条面不接受
  tone_id=0 默认音色（恒 `101139 NO_THIS_TONE`；batch-play 同条目
  tone_id=0 code=0 并回填真实 tone_id，此前「真实音色」尝试取错
  offline_tts_tones 的 id）。真实音色（tones 的 tts_tones /
  batch-play 响应 tone_id）实测 code=0。本地契约变更：playurl
  `tone_id` 改必填非零，缺失/为 0 本地 400 不打上游。reader/read-end
  深挖多配方（首章/进度章/末章 × duration 60/3600、请求袋
  70132/74732）均 `101115`，判定配方达业务层、前置权限条件未
  满足，文档如实标注，未落账。
- **P2 实测坏面修复（2026-12-26）**：按官方 7.4.7.32 APK dex 注解/请求
  模型（只取接口事实、未运行未抄代码）重写 P2 猜测配方：漫画/听书/
  TTS/字体补 `/v` 段与 `bookapi` 段、batch-play/playurl/streamtts/
  bookname/interactive-point/backpack 改上游 POST JSON 数值 id；搜索/
  AI/互动/阅读器工具字段按模型映射（after-read 必填
  book_id+group_id+server_channel=38、vision 改 `tos_id`、user-info
  改 `query`、bookcard `word` 必填、ttsinfo 改 `item_id` 必填等）；
  AI common 流式多行 JSON 整包聚合；本地 POST 接受 JSON body 参数
  （body 优先，≤16KiB/64 字段/标量）。真实探测 code=0：漫画四面、
  batch-play、ttsinfo、streamtts-template、font/types、books/name、
  dictionary、bookcard、reader-content、after-read、hot-tag、
  topic-suggest、user-info、ai/common、interact conf/multi-info、
  recommend-book、typo。仍坏如实标注（保留路由）：full-content 与
  booklist/add 上游 404、newlist 101101、cell/rank 100103、
  good-comments/baike/feedback-info/普通剧互动面 101116
  （good-comments/baike 补试 Cookie/POST/UA/v 段四组变体：官方路径
  恒 101116、变体路径 404，判定上游坏/已下线）、
  post-chat-event 上游 HTTP 400、read-end 101115（answer-card 与
  playurl 的后续深挖结论见上两条：必填组合/真实 tone_id 后
  code=0）。本地契约变更：vision/user-info/ttsinfo/
  streamtts-item/manga-conf/multi-full-image/interact-conf/
  after-read/bookcard/read-end 必填项按上调整，`description` 书单
  参数本地拒绝。

### Changed

- **启动参数清理（破坏兼容）**：`--no-account-routes` 与 `--account-write` 合并为
  `--account=off|read|write` 三档（默认 `read` 只读采集，`off` 整族
  关闭、`write` 另开 24 条默认关闭路由与登录绑定写；环境变量
  `FQ_ACCOUNT`，旧开关传了直接报错；旧环境变量
  `FQ_ACCOUNT_ROUTES=0` / `FQ_ACCOUNT_WRITE=1` 仅在未设新开关时生效，
  新开关优先）；
  `--max-concurrency`、`--timeout`、`--upstream-origin` 改为仅环境变量
  （`FQ_MAX_CONCURRENCY` / `FQ_TIMEOUT_SECS` / `FQ_UPSTREAM_ORIGIN`）。

### Removed

- `--pretty-json`（含 `FQ_PRETTY_JSON`）、旧别名 `--experimental-account-write`
  （含 `FQ_EXPERIMENTAL_ACCOUNT_WRITE`）与 `login --headless` 别名（替代为 `login --renew`）。

## [0.7.0] - 2026-12-26

### Added

- **批量只读 `chapters/infos`**：新增 `GET /api/v1/chapters/infos?item_ids=`（总上限 100 个 id、50 章/片顺序合并，可选 `book_id`），转发官方 `directory/all_infos/v`（DeviceSigned + reading724 参数袋 + Cronet 头 + cdid）。协议事实引 ui70/novel-core `8828951` 静态审计，实现独立重写：id 本地校验（纯数字、去重保序、超限 400 不打上游）、不发送 `klink_egdi`、部分片失败保留成功片并标记 `partial`/`failed_slices`。2026-12-24 实机 code=0 已验证，其余 mock 契约测试。同批试做的 `books/batch` 因上游空响应已砍除（见 Fixed）。文档路径 79→80，已登记 UPSTREAM §3.3。
- **段评回复**：新增 `POST /api/v1/account/fanqie/comments/reply`（枚举写死 15/1/8、无 comment_type，配方来源 MoYiC6/fanqie-desktop reply_add，2026-12-20 回复自己段评真实验证 code=0）。文档路径 78→79。
- **短剧 `codec_fallback=1` 换 AVC**：解码失败的客户端带参重请求 `mode=stream&codec_fallback=1` 时，服务端强制 generic AVC ladder（fallback URL 改 `codec_type=3`、去 `encode_user_tag`）兼容性优先选流，`codec` 回 `h264`，AVC 档排 variants 前；拿不到 AVC 保持原选流。`variants[]` 每档新增固定字段 `codec`。行为规格引 ui70/novel-core `04329a5`+`cec451c`+`3a22ba4`（GPL-3.0），独立实现。已真实探测验证：一集回 h264 1080P、一集无 AVC 时保持原选流。
- **短剧 variants 可选字段**：`mode=stream` 的 `variants[]` 每档纯增可选 `backup_urls`（同档备用直链，仅主 URL 为 https 时下发，备用链仅 https、无 userinfo、无非默认端口、无 fragment、与主 URL 解析后不等价，原始签名串原样转发）、`bitrate_bps`、`size_bytes`（只认完整正整数，`1.6Mbps` 这类人读串不下发）；上游缺失或值不可用时整字段省略，旧客户端忽略即可。行为规格引 ui70/novel-core `30c3a69` + `3206f64`（2026-12-24 审计），独立实现（登记见 UPSTREAM §3.3）。未做真实上游探测验证字段命中率。

### Changed

- **段评回退信封归一化（破坏性）**：comment/list 整面 110001 时段评 ugc 回退此前透传异形 `data.comments[]`、客户端须兼容两种形状；现归一为与主路由一致的 `data.data_list[].comment` + `data.common_list_info`（cursor 恒空、offset/next_offset 续页、total 仅 legacy 自带时透传、评论原始字段不丢），回退也失败时保留主错误信封，`/books/{id}/reviews?group_type=15` 走段评回退不再错落书评回退。行为规格参考 ui70/novel-core `a99b699`（GPL-3.0），独立实现；请求配方保持 2026-12-19 实测版。
- **剧评/弹幕/剧评回复/digg 改登录绑定写**：2026-12-20 实测上游无登录态拒绝（digg 101030、剧评/弹幕 103006；弹幕带登录态 code=0）。四面统一随 `--account-write` 门控（默认关 403）、自动注入管理页已保存 Cookie（无 Cookie 本地 400）、参数本地有界（id 纯数字 ≤19、text ≤500、score 1..10、offset 有界、枚举白名单）、上游只尝试一次不自动重试/换设备（防重复发表）。剧评 `score` 必填为正、默认 5（不带/0 实测 103001，score=5 真实验证 code=0）；digg 只读核对未生效（user_digg=false），仍未验证成功。
- **core 与 HTTP 日志统一**：同一终端窗口、同一 term 风格行形 `[级别] <iso> core:|access: 消息` 单锁串行交错（不撕行、不乱序；此前打印在折叠锁外并发时可乱序），级别与来源着色（`core:` 青、`access:` 品红），终端重复折叠 `[xN]` 保持，`NO_COLOR`/`TERM=dumb`/非 TTY 纯文本。落盘分开：core 继续 `rust.log`，HTTP 新增 `access.log`（此前访问日志不写文件），同一轮换策略（1 MiB、1 份备份）；两份落盘都 plain 全量、无 ANSI、不折叠、每条完整写，访问日志不记 query string。
- **管理页深色模式与分区导航**：主题三态（跟随系统/深色/浅色，手动选择存 localStorage，顶栏与登录卡均可切换）；分区改为一次只显示一个（桌面左侧菜单栏、手机/平板底部菜单栏，含安全区适配，hash 定位当前分区），不再一页塞全部内容。
- **管理页 UX 优化**（设计原则参考 nextlevelbuilder/ui-ux-pro-max-skill quick-reference 清单，MIT；实现自写，未引入其代码/脚本）：设计令牌（4/8 间距、统一动效、焦点环）、键盘焦点可见与跳过链接、表单标签/`aria-describedby`/错误 `role="alert"` 与 `aria-invalid`、导航 `aria-current`、状态 `aria-live`、触控目标 ≥44px、统一 SVG 图标（替代杂散 Unicode 字形）、异步按钮禁用 + `aria-busy` 转圈防重复提交、危险操作（删 Cookie/令牌）红色区分、请求耗时图加图例/最高值/读屏摘要（明细仍在表格）、次要文字对比度达 4.5:1、登录卡品牌头。未登录只展示登录卡、dashboard 分区、Cookie 大状态横幅、响应式/安全区保持不变；真服务三档截图冒烟。
- **管理页 Cookie 区单横幅 + 间距**：状态横幅与探测提示条两个绿框合并为单个状态横幅（有效性结论 + 书架探测细节/保存时间在同一块内；保存中/探测中/保存被拒等瞬时状态也走同一横幅，不被 5 秒轮询刷掉）；「探测已保存 Cookie」按钮与说明同一行，方式卡片间距/内边距、说明行高加大，区块不再贴边。真服务三档截图冒烟。

### Fixed

- **related 的 cdid 一直是假值**：`cdid={cdid}` 经参数袋编码后占位符未还原，`substitute_device` 匹配不到，上游一直收到百分号编码的 `%7Bcdid%7D`（签名自洽、不报错）；现 `restore_placeholders` 补齐 `{cdid}`/`{openudid}` 还原（缺口来源 ui70/novel-core `52254d9`，GPL-3.0；实现自写），related 改发池内设备真实 cdid，响应形状不变。新增 util 单测与 related mock 契约测试（identical 70→69、deviates 37→38、local_only 18→19，已登记 UPSTREAM §3.3）。
- **书架列表/信息补 `count=5000`**：shelf list/info 此前不带 count，上游静默截断 1000 行（规格来源 ui70/novel-core `fc219f6`，GPL-3.0，可选 count 1–20000）；现保守带 5000，响应形状不变。未做真实账号探测验证截断行为。
- **漫画优先解密落地**：主路正文变 materials 明文直链后（2026-12-20 实测），漫画接口先经 novel DH 路取 picInfos+encrypt_key 解密落地 `/src/img_<sha256>`，失败才回退远程 web_uri 直链。
- **出版书单章哨兵**：主链对出版书回 `content="Invalid"`+`crypt_status=2`（2026-12-20《活着》实测）此前直送解密报 `base64: Invalid padding` 500；现单章与 batch 同守卫走 full→DH 回退，`crypt_status=2` 明文直通，回退全失败报语义错误。出版书全文仍未验证（DH 只回预览）。
- **core 日志审计全修（P1+P2）**：上游业务码拒绝（110001/110/101144 等）此前透传无痕、账号三路由失败包成 `code:0` 且零日志、写面业务拒绝显示成功，现 dispatch 信封嗅探 + 账号路由补 warn（响应语义与 `code:0` 包装不变，只补观测）；错误串源头去 URL（reqwest `without_url`，device_id/iid/搜索词不再进日志与错误响应）、注册响应体改信封摘要、`{secret_key}` 占位代换告警；日志出口加固：消息 ESC/CR/LF 净化防注入、install 失败终端兜底不再全哑、轮换失败截断兜底防无界增长、文件/终端同时间戳、折叠摘要定时 flush；重试/换设备/评论·正文·漫画·听书·书旗回退全部留痕，取流 trace 降 debug（`RUST_LOG=debug` 可开，正常取流只剩 final 一行 info），400 warn/500 error 分级，healthz/favicon/admin 轮询成功行不进 `access.log`。新增 7 个上游偏离文件（identical 77→70、deviates 30→37，已登记 UPSTREAM §3.3）。
- **网页登录保存后也探测 Cookie**：网页登录捕获、静默续期、「已登录，获取 Cookie」保存后此前只显示已保存、有效性未知；现与手动粘贴一致，保存后立即只读探测书架（`shelf_list`，单次不重试、15 秒超时；`--no-account-routes` 时跳过并明示），探测完成前登录状态保持 running 并显示「正在只读探测」，管理页单个状态横幅显示有效（书架 N 本）/失败（上游 code）/未确认，结果经 `cookie.probe` 持久展示。另新增「探测已保存 Cookie」按钮（`POST /admin/api/cookie/probe`，需管理页登录、未保存 400、捕获进行中 409）：不用重新登录或粘贴即可复验已保存的 `cookie.enc` 登录态。网页登录全链（点击网页登录弹出浏览器登录、捕获保存后自动探测）已实机验证。
- **手动粘贴 Cookie 保存后探测有效性**：此前保存只清空文本框、无任何提示，过期 Cookie 要等账号请求失败才发现。现保存后后端立即只读探测书架（`shelf_list`，官方形状、单次不重试、15 秒超时；`--no-account-routes` 时跳过并明示），管理页单个大状态横幅明确显示「Cookie 有效（书架 N 本）/ 探测失败（上游 code）/ 有效性未确认」，结果经 `/admin/api/state` 的 `cookie.probe` 持久展示、刷新不丢；探测失败/未确认保留文本框可修正重试，保存被拒（缺 session 等）就地显示原因。Cookie 无论探测结果都已加密保存，网络故障不丢粘贴。`account_library` origin 对齐 `account_origin_override` 测试接缝（identical 78→77、deviates 29→30，已登记 UPSTREAM §3.3）。
- **digg 补 `service_id`**：评论自带字段、缺省 1（来源 MoYiC6/fanqie-desktop MIT 取值事实）；2026-12-20 补齐五字段实测仍空 body 未生效，host/参数袋待下一变体。
- **移除 `books/batch`**：同批试做的批量书籍详情（官方 `bookapi/multi-detail/v`）多配方（单数 `book_id`、params 三 host 回退、批准抄入的 `klink_egdi`，来源 ui70/novel-core `8828951`，GPL-3.0）与已保存 Cookie 注入后上游仍空响应（同批 chapters/infos code=0），2026-12-25 砍除，`GET /api/v1/books/batch` 现显式 404、不落单本详情；该路由从未随已发布版本出货。文档路径 81→80、注册 API 58→57。

### Security

- **错误串与日志去 URL**：reqwest 错误 `without_url`，device_id/iid/搜索词不再进日志与错误响应；注册响应体改信封摘要；日志消息 ESC/CR/LF 净化防终端注入；`access.log` 不记 query string（细节见 Fixed「core 日志审计全修」）。
- **loopback 剥内部头**：封堵内部头经 loopback 伪造的路径（写面交叉检查收尾，`243b542`）。
- **GitHub Actions 钉 40 位 SHA**：checkout / rust-cache / setup-python / install-action 全部由浮动 tag 改钉 commit SHA，防上游 tag 被篡改带入 CI（`a450b58`）。

## [0.6.0] - 2026-12-20

### Added

- **Cookie 引导与本地加密存储**：管理页粘贴网页版 Cookie（获取步骤内嵌），pool key 加密落盘 `cookie.enc`、永不回显、状态检测（已保存/含 CSRF）；账号路由请求体无 Cookie 时自动使用已保存的。
- **网页登录（专用登录窗口 + CDP，HTTP 触发）**：管理页「网页登录」按钮 `POST /admin/api/cookie/login` 启动本机浏览器窗口轮询捕获存 `cookie.enc`，状态经 `/admin/api/state` 的 `cookie.login` 反映（单飞，重复触发 409）；`login` 子命令保留作无管理页/静默续期兜底。原条目：**`login` 子命令（专用登录窗口 + CDP）**：本机 Chrome/Edge 独立 profile 打开 fanqienovel.com，CDP `Storage.getCookies` 轮询登录态自动加密保存；profile 保留，`login --renew` 无头静默续期。零新依赖的极小 CDP 客户端（选型记录见 `cdp_login.rs` 模块注释：chromiumoxide/headless_chrome 均在维护，但为单个 CDP 调用不引入整棵依赖树）；手动粘贴保留兜底。
- **docs sprint**：README 五分钟上手链路（搜索→详情→目录→正文→段评）与 Cookie 获取/保管指南（自托管定位、网站/App 版区别、CSRF 头名）。
- **段评发表**：comments/add 段评形状默认四元组（15/1/0/2，配方来源 MoYiC6/fanqie-desktop），2026-12-19 真实账号发送验证 code=0（须真实 device/iid）。

### Changed

- **终端日志英文**：终端/日志输出统一英文（`login` 子命令结果与错误、网页登录终端提示；管理页中文保留）；日志终端副本把内嵌上游/客户端消息里的中文转义为 `\u{XXXX}`，无 CJK 字体或旧代码页终端不再乱码，`rust.log` 文件副本保留完整 UTF-8。
- **管理页 dashboard 布局**：桌面侧边栏（品牌/分区导航/版本）+ 顶栏，12 列网格分区（设备池与 Cookie、令牌与最近请求并排），指标卡带图标与设备池进度条，最近请求加耗时柱状图（状态着色）、设备次数加用量条；手机仍顶栏+横向导航。无头浏览器三档截图冒烟。
- **终端展示优化**：启动横幅产品化排版（版本/监听/管理页/数据目录/开关一览、启动耗时，风险项黄字）；日志级别颜色（错误红、警告黄、信息青、access 状态码按类着色，4xx=`[W]`、5xx=`[E]`）；连续重复行折叠为首行加 `[xN]` 汇总（10 秒强制汇总防假死）；`NO_COLOR`/`TERM=dumb`/非 TTY 自动纯文本，Windows 自动启用 VT 处理；`rust.log` 文件副本保持 plain 全量。

### Fixed

- **管理页未登录只展示登录卡**：桌面 dashboard 网格/侧边栏的 `display` 规则曾覆盖 `hidden`，未登录时侧边栏、顶栏与空 dashboard 分区仍露在登录卡周围；现未登录只居中展示登录卡（登录 / API 令牌 / 用启动时的令牌登录），登录成功后才展示 dashboard，退出/会话过期回到登录卡。无头浏览器截图冒烟（未登录与已登录）。
- **favicon 401**：新增免鉴权 `/favicon.ico`（内嵌 SVG 图标，长缓存），浏览器打开管理页不再刷 401 访问日志；也不进最近请求历史。
- **管理页大改与改名**：「扫码登录」改名「网页登录」（本就是打开番茄网页登录，README/管理页/后端提示同步；passport 二维码接口文档仍称扫码）；Cookie 状态改为大号醒目横幅（已保存 · 含 CSRF 一眼可见，带保存时间，捕获中呼吸动画）；页面分区卡片化 + 粘性顶栏分区导航（滚动高亮、平滑滚动），入场/悬停/按钮过渡动画，尊重 `prefers-reduced-motion`；无头浏览器手机/平板/PC 三档截图冒烟。

- **网页登录成功后无反应修复**：DevTools `/json/version` 改按 Content-Length/chunked 判定响应完整，不再读到 EOF（Chrome keep-alive 时后端永远拿不到 WS 地址，登录成功也无反应，关窗后才误报「启动后即退出、窗口未打开」）；轮询同时查 `Storage.getCookies` 与 `Network.getAllCookies`，session Cookie 单独出现也算登录（CSRF 给 10 秒宽限后 session-only 保存），单次轮询出错继续重试；关窗后自动无头重开同一 profile 恢复已持久化的登录 Cookie；管理页 running 状态显示后端真实进度。新增手动兜底「已登录，获取 Cookie」按钮（`POST /admin/api/cookie/capture`）：捕获进行中立即轮询该窗口，未进行时检查仍打开的窗口或无头恢复 profile。

- **网页登录超时误杀窗口修复**：登录页改作家登录页 `fanqienovel.com/main/writer/login`；浏览器启动（调试端口）等待与登录等待分开计时（启动上限 30 秒→180 秒），超时不再 kill 用户正在输入的窗口，再次触发复用旧窗口继续检测；profile 被旧进程锁定时先探活复用、清 stale 进程/锁文件，清理不掉给出中文引导；Windows profile 路径剥 `\\?\` verbatim 前缀（LevelDB LOCK 诱因）；stderr 状态消息截断。

- **网页登录 Windows 不弹窗修复**：浏览器发现 Chrome 优先于 Edge（LOCALAPPDATA/USERPROFILE 兜底）、子进程退出快速失败、调试端口 30 秒上限、stderr 落日志并带入状态消息、profile 绝对路径、running 状态显示浏览器路径与 pid。

- **管理页手机端修复与文案精简**：响应式布局（安全区、表格横滚、标题与状态不再挤压、触摸目标加大），说明改为折叠/分步卡片、只留短句；无头浏览器手机/平板/PC 三档截图冒烟。

- **文档漂移清零**：README/API/ACCOUNT-WRITE-API 同步段评发表已验证、FQ_ACCOUNT_WRITE 环境变量与 Docker 镜像新名。

## [0.5.0] - 2026-12-19

### Added

- **Cookie 个性化推荐扩到 channels / series-feed**：新增 `POST /api/v1/account/fanqie/recommend/channels` 与 `.../recommend/series-feed`（`cell_id` 必填），仅多 Cookie 头，实测跨条件 Jaccard 0.026 / 0.067。文档路径 76→78。
- **CI cargo audit 门禁**（每周定时复查）与 **a_bogus / legacy x-gorgon 签名向量测试**。
- **CI 剩余项**：确定性 fuzz 式解析测试、响应形状 fixture 回放、账号域全链集成、clippy pedantic 子集。
- **README 功能总览与仓库 `AGENTS.md`**：靠前说明当前支持功能，供使用者与代理快速参考。

### Changed

- **仓库改名** `fanqie-lite-api` → `fanqie-api-collection`（旧地址自动跳转），引用同步新名。
- **账号写去实验性标签**：开关 `--account-write`（旧名保留别名），仍默认关闭；分组移动真实验证，`group_name` 必填。
- **API.md 文档契约批量补齐**：评论 cursor、点赞 liked、videos/detail 占位符 series_id、榜单目录链等十条对代码核实。

### Fixed

- **段评/书评/剧评 ugc 回退**：comment/list 整面 Code=110001 时自动回退 ugc 接口，实测 code=0。
- **章节正文/batch 恢复**：aid=8662 画像 + x-helios/x-medusa 全信封主路径，空 body/110 回退 full/novel，batch full/mget 兜底。
- **playback_recovery flaky**：确定性时钟修复。

### Security

- **cargo audit 首跑 11 个已知漏洞同 semver 补丁升级清零**，未升大版本。

## [0.4.0] - 2026-12-19

### Security

- **依赖补丁升级关闭两个真实可达漏洞**：`webpki-roots`/`webpki-root-certs` 1.0.9→1.0.12、`rustls-webpki` 0.103.15→0.103.17，移除含已公开中间私钥的 emSign 根（RUSTSEC-2026-0381/0382/0383，上游 TLS 验证可被伪造证书）；`serde_json` 1.0.151→1.0.157，修复特制 RawValue 嵌套 payload 解析不可信上游 JSON 时绕过深度限制的栈溢出（RUSTSEC-2026-0650）。同 semver 定向升级，未顺带升无关依赖。

### Fixed

- **短剧播放对齐 Novel Sound core +217**：V5 UA `com.phoenix.read/73932`→`74332`，model 门 path `/novel/player/video_model/v1/`→`/novel/player/multi_video_model/v1/`、pooled 门 query `resolution`/`dpi` 对齐 `1920*1080`/`280`，且 model 门请求体由单集形（`video_id`/`content_type: 1004`、`video_platform: 3`、`source: 9`、`from_video_id`）改为 mixed-map 形（`mixed_video_id_map: {"1004": [vid]}`、`video_platform: 1024`，保留 `device_level: 3`，无 `dr_scene`/`disable_video_relate_book`；+216→+217 预编译 core 反汇编逐字段确认，旧形五门全回 HTTP 200 空 body）。第三轮反汇编续查（Maicy 本地新 body 仍空后）：pooled 门（v5/model/tab）签名全信封化——新增真 `x-gorgon`/`x-argus`/`x-ladon`（aid 8662、argus license、大写 stub、install_id 进 bean field 16），anon 门的 argus/ladon 假值换真值；pooled medusa 由旧形扩成 anon enhanced 形且 FLAGS 改零（anon 同步改零，lvguo 参考向量随之更新）；model 两门 host 顺序对调为 sinfonlinec 先、sinfonlinea 后。query 袋与注册画像经逐项核对与 +217 一致、未改。第四轮（Maicy 本地 anon 注册+慢网络吃满 12s fetch 预算、ladder 未轮到 model 门）：非 model 门在 plan 中尚有 model 门待试时预留 5s 预算（`MODEL_DOOR_RESERVE`），只剩预留时跳过、封顶超时不终止 ladder——门序与 +217 一致，预算分配无 +217 证据，属本项目设计选择。`sign/v5.rs` 与两个播放测试由此成为登记偏离（identical 86 / deviates 21 / local_only 9）。

### Added

- **实验性账号写 + Cookie 个性化推荐（默认关闭）**：`--experimental-account-write` / `FQ_EXPERIMENTAL_ACCOUNT_WRITE=1` 开启后新增 6 条账号域路由——书架 add/delete/update（分组）、进度同步、评论发表（四元组须显式给出，无猜测默认值）、个性化首页推荐（只读，参数与 homepage 一致仅多 Cookie 头）。关时 403，`--no-account-routes` 一并关闭，`--anonymous-read` 绝不放行；参数本地严格校验超界 400 不透传，写操作本地限速防批量/高频。书架 add/delete 与进度同步已于 2026-12-19 真实账号最小验证并恢复原样（正确 CSRF 头 `x-tt-passport-csrf-token`、delete 须带 aid/version query、进度 `read_progress`/`genre_type` 透传）；个性化推荐多轮对照证实信号强（无 Cookie 轮间 Jaccard 1.000、带 Cookie 跨条件 0.000–0.022）；分组移动与评论发表未真实验证。详见 `docs/ACCOUNT-WRITE-API.md`。文档路径 76 条，dispatch/endpoints-mod 等成为登记偏离（identical 89 / deviates 18 / local_only 9）。
- **段评正文 `GET /api/v1/chapters/{item_id}/paragraphs/{para_id}/comments`**：直查官方 comment/list（group_type=15、comment_source=2、comment_type=1、server_channel=38、para_index=段落 ID），必填 `book_id`/`item_version`，分页靠 `cursor`；2026-12-13 真实验证（para 13 total=34 与 idea 计数 map 一致）。旧 `paragraphs/{n}/reviews|short-reviews` 仍回计数 map，API.md 已改对真实语义。comments.rs 由此成为登记偏离。
- **搜索联想 `GET /api/v1/search/suggest?q=`**：冻结基线只有路由名无 handler，2026-12-13 候选试探命中上游 `GET /reading/bookapi/search/suggest/v?q=`（`predict/v` 两参数名均 500、`suggest/v?keyword=` 回 100103），现已实现，未实现路径只剩 articles。search.rs 由此成为登记偏离。

- **批量剧集详情 `GET /api/v1/series/batch`**：`series_ids` 逗号分隔、去重、最多 5 个，转发官方 `POST /novel/player/multi_video_detail/v1/`（body `series_id` 逗号字符串 + `biz_param`，2026-12-13 真实上游验证 code=0，响应每项只有列表级 `video_data`）。`batch` 成为保留段，不再被当作 series_id 落到单条详情；router 由此成为登记偏离（identical 96 / deviates 11）。
- **插件协议阶段 0–1**：登记上游公开 Rust plugin host 的来源与借鉴边界，采用 v2 契约 + v1 字段映射的混合路线；新增 `GET /api/v1/capabilities` 机器可读能力清单与 14 类 signed 路由映射契约测试。插件运行时（阶段 2–5）留待上游生态，见 `docs/PLUGIN-PROTOCOL.md`。


### Documentation

- 新增 `docs/ACCOUNT-WRITE-API.md`：整理网站侧账号接口族（书架增删/分组、进度上报、划线/书签、网页登录）的第三方公开证据、与现有只读账号域的差异及风险决策点；实验性实现状态见上条。

- 蒸馏上游 Git 历史残留中的后端实测契约：明确 `search/suggest` 未实现、timeline 默认参数陷阱、author bookshelf 并非作者作品、rank 真实 `cell_id_str` 与两层响应形状，并在协议画像中记录独立维护的黑盒判据。

## [0.3.0] - 2026-12-13

### Added

- **管理页登录的暴力破解限速**：60 秒窗口内 5 次失败后 `/admin/login` 返回 `429` 并带
  `Retry-After`；成功登录清空窗口。计数是全进程共享而非按 IP/账号，攻击者制造
  5 次失败后正常运维也会暂时被锁；重启即清零。
- **account 路由开关**：`--no-account-routes` / `FQ_ACCOUNT_ROUTES=0` 时
  `/api/v1/account/*` 直接返回 `403`，即使持有有效 token。默认开启以兼容既有部署
  （这组路由会把用户的上游 Cookie 送进本进程），启动时打印一行提示。环境变量只接受
  关闭语义：`1`/`true`/未知值都保持默认开启，避免误关。
- **手写 `/metrics` 端点**（默认需 token；`--anonymous-read` 时按当前鉴权逻辑免 token）：Prometheus 文本格式，不引入任何依赖。提供
  `fqapi_build_info`、`fqapi_requests_total{status}`、`fqapi_request_duration_seconds_{count,sum,max}`、
  `fqapi_devices`、`fqapi_cache_bytes` / `fqapi_cache_entries`、以及播放门的
  `fqapi_playback_door_{blocked,empty,last_success_age_seconds}{door,host}`。
  计数器由访问日志中间件填充（含被 token 层拒绝的请求；CORS preflight 在该层外处理，不计数）。
  上游错误分类**未提供**：`endpoints/base.rs` 在边界上把 `ClientError` 压成
  `ApiError::Internal`，按类计数需要改核心与服务端的错误传递契约；状态码计数已能看出错误总量。
- **媒体缓存的孤儿在途文件清扫**（`sweep_stale_cache_parts`）：LRU prune 刻意不碰在途文件
  （并发的下载拥有它们），所以崩溃或磁盘满留下的 `.part` / `.tmp` 此前永远不会被清理。
  现在启动时清扫超过 2 小时的残留；未来时间戳（时钟跳变）不动，删除失败只记日志，
  永不阻塞启动。7 个用例覆盖年龄判定、`.tmp`、不动已完成条目与 sidecar、未来时间戳、
  目录不存在、空目录与幂等。
- **gzip 黄金字节测试**（`crates/fqapi-core/tests/gzip_signature_input.rs`）：`sign/v5.rs` 对
  "将要发送的 gzip 字节"做哈希，`video.rs` 有 3 处压缩播放请求体后签名，因此 deflate 实现
  本身就是签名输入的一部分。测试按生产的 body 形状与压缩调用钉住 gzip 长度与 SHA256，
  并断言 `x-ss-stub` 等于压缩体的 MD5。负向验证：换回 miniz_oxide 后长度由 207 变 206、
  SHA256 改变，测试立即失败。
- **上游核心二进制漂移监测**：`scripts/check_upstream_core.py` +
  `scripts/upstream-core-state.json`。上游源码已删，唯一还能说明"上游核心动过"的信号是
  `prebuilt/core/` 的 blob 变化。手动运行（需网络与 `gh`），故意不进 CI。
- **`docs/UPSTREAM-PROFILE.md`**：现象 → 候选常量 → 文件位置 → 验证方法的排查清单，
  目标是线上异常时 5 分钟内把怀疑范围缩到 3 个文件以内。
- **`rust-toolchain.toml`**：把工具链钉在 1.100.1，与 CI 和镜像一致。
- 本文件与文末的发布检查单。
- **`--pretty-json` / `--gzip-json`**：可选缩进 dispatch 返回的缓冲 JSON，并按
  `Accept-Encoding` 压缩大于 256 字节的 JSON 响应。
- **`docs/OPERATIONS.md`、`docs/DEVELOPMENT.md` 与 `clients/python/live_probe.py`**：
  运维手册、分支/门禁/合并流程，以及手动只读的真实上游探针。
- **文档漂移审计修正**：README、API、OPERATIONS、UPSTREAM 与历史文档改为区分当前
  行为、历史快照和未实施方案，并补齐 account 开关、运行时 token、readiness 口径等说明；
  代码注释、CLI help、metrics HELP 与 Python 客户端 docstring 同步修正。

### Changed

- **`flate2` 换成 C zlib 后端**（对齐上游 `9cf54b2a`）。理由不是性能：`sign/v5.rs` 对
  "将要发送的 gzip 字节"做哈希，`video.rs` 有 3 处压缩播放请求体后签名，
  deflate 实现本身就是签名输入的一部分。
- **CI 与镜像的工具链钉到 1.100.1**：`dtolnay/rust-toolchain` 钉到 commit SHA 并显式传
  `toolchain: 1.100.1`；Dockerfile 由 `rust:1-slim-bookworm` 改为 `rust:1.100.1-slim-bookworm`。
- `docs/UPSTREAM.md` §3.3 删掉已不是偏离的 `flate2` 行（细节在 §4.14）。

### Fixed

- **回退下载路径在写入失败时留下 `.part`**：`tokio::fs::write` 出错（磁盘满最常见）时
  此前直接返回错误，不清理半成品；流式分支会清。已补上清理。
- **Linux 上 CI 的 `clippy::needless_bool`**：`is_port_in_use` 上游写成一个 `if` 链加结尾
  `false`，在 Linux 上 `#[cfg(windows)]` 臂被裁掉后退化成 `if cond { return true; } false`，
  命中 clippy 1.100 的新 lint。改为两个平台各自的单表达式函数，行为等价。
- **`NOTICE` 的上游基线**由 `2c53f236`（1450 提交）更正为 `11f463a9`（1675 提交）。
- **`README` 的测试数**曾由 376 更正为 393 passed（2 ignored）；当前基线为 432 passed（2 ignored）。
- **解密输出里残留的密文描述盒**（issue #1 的第二条）：`sinf` 被 blank 成 `free` 之后，
  `senc` / `saiz` / `saio` 仍原样留在文件里，而它们描述的是**密文**的 IV 与辅助信息偏移。
  严格解析器（mediainfo 等）会据此判定文件仍加密。现在三者同样 blank 成同尺寸的 `free`：
  尺寸不变，`stco`/`co64` 偏移全部有效，索引在打补丁前从磁盘密文构建，因此不受影响。
  64 位盒子（`header == 16`）跳过而不是写坏。
- **`enca` 一律标成 `mp4a` 的问题**（issue #1 的第一条）：这条在第 10 批（`9d43be4`）随上游
  同步时已修好 —— `sample_entry_format` 读 `sinf/frma`（标准做法，`frma` 保存原始格式码），
  硬编码值只是 `frma` 缺失时的兜底。issue 提于 2026-11-24，当时确实还是硬编码。
  现在由 `src/endpoints/video/cenc_sample_entry.rs` 的 7 个用例钉住（Opus / mp4a / avc1 /
  缺 `sinf` 走兜底 / 非可打印 `frma` 拒绝 / 三个辅助盒被 blank / 64 位盒跳过）。

### Removed

- **`HOST_FQNOVELB`**：与 `HOST_FQNOVEL` 完全同值（都是 `api5-normal-sinfonlineb`），
  唯一使用处改指后者，请求 URL 逐字节不变。
- **`HOST_READING_SNSSDK`、`HOST_FANQIENOVEL`**：`pub` 但全工作区零使用。
- **`config.admin`**（`token` / `update_server_url`）：声明了但从未被读取 —— 令牌来自
  CLI/环境变量与令牌存储。两个字段会让运维以为 `admin.token` 有作用，实际没有。
  删除后旧配置仍可加载（serde 忽略未知字段），已加测试钉住。

### 技术债结论（P2-13 逐项判断）

| 项 | 结论 | 理由 |
|---|---|---|
| `filter.rs` 空壳 | **不改** | 路由 `enabled=true` 且 `js` 非空时会因没有 JS 运行时而启动失败；JS 响应过滤能力本身未实现。保留的价值是 fail-loud 配置校验，不是已有过滤功能 |
| `anti_crawler` 死配置 | **不改** | `dispatch.rs` 在 `enabled` 且 `redirect_url` 非空时对未知路径返回 302 重定向；它不改写上游请求目标 |
| `config.admin` | **已删除** | 见上，从未被任何代码路径读取 |
| `HOST_FQNOVEL` / `HOST_FQNOVELB` 重复 | **已合并** | 同值，合并后 URL 不变 |
| 错误信封的可选 `code` | **不改** | 成功响应是上游原样的 `{code,message,data}`，服务端错误是 `{success:false,error}`。要补 `code` 得先定义它的取值语义（HTTP 状态码？上游业务码？），在没有客户端需求前不该凭空发明契约 |

## 已知问题

- **`tests/playback_recovery.rs` 的两个用例对机器负载敏感**：
  `a_second_all_empty_request_cannot_rotate_again_inside_the_cooldown` 与
  `all_cooling_doors_are_probed_until_the_last_one_recovers` 依赖「第二轮请求落在门的
  5 秒冷却窗口内」。高负载时两轮之间的间隔可能超过 5 秒，门已恢复，断言随之失败。
  该测试文件当时与上游 `11f463a9` 逐字节一致，所以**不改测试**；遇到时先单独重跑确认。
  已实测：同一份代码在空闲时连续 3 次全过，在刚跑完全量测试时偶发失败。
  （2026-12-19 已修复：确定性测试时钟，见 Unreleased Fixed。）

## [0.2.0] - 2026-11-22

上游同步批次 4 / 5a / 5c / 6 / 7 / 8 全部落地，基线推进到 `2c53f236`。
详见 `docs/UPSTREAM.md` §1.3–§1.5。

### Added

- 书旗数据源（第 5a 批）及其文档检查配套。
- 短剧 V5 播放链（第 8 批）：`sign/v5*`、`upstream/playback_{routes,trace}.rs`、
  `video.rs` 双门回退与身份轮换。
- 设备身份外置到 `config.json` 的 `upstream` 段（第 7 批）。
- `GET /api/v1/books/{id}/video-match` 与 `GET /api/v1/recommend/ugc-stories`（第 6 批）。

### Changed

- 测试布局采用上游的拆分方案（第 4 批，零行为变化）。
- 性能与生命周期相关的上游提交（第 5b 批）。
- `docs/API.md` 修正评论 / 弹幕 / 历史的必填参数契约。

### Fixed

- CI 的默认配置解析守卫不再读未入库的 `data/` 文件（原测试在 CI 上 ENOENT 失败）。

## [0.1.0] - 2026-10-25

首个版本：把上游 `fqapp` 的 Rust 核心移植为 HTTP 服务端（`crates/fqapi-core` +
`crates/fqapi-server`），并完成媒体代理、设备池加密、管理页、镜像与文档契约检查。
验证记录见 `docs/UPSTREAM.md` §4。

---

## 发布检查单

上游刚在"发二进制不给源码"上出了问题，本项目不能重复。每次发布前逐项确认：

- [ ] `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --locked`（当前基线 **432 passed / 2 ignored**）
- [ ] `python scripts/check_api_doc.py`（67 路径 / 54 段 / 53 注册 api）
- [ ] `python scripts/check_upstream_blobs.py`（与 `11f463a9` 的逐字节一致性）
- [ ] `python clients/python/e2e.py --binary target/debug/fqapi-server`
      （Windows 上为 `fqapi-server.exe`；`find_binary` 优先取 `target/release/`，必须显式传 `--binary`）
- [ ] `python scripts/check_upstream_core.py`（上游核心有没有换过二进制；手动、需网络）
- [ ] 镜像能构建：`docker build -t fqapi-lite-api:local .`（基础镜像已钉 `rust:1.100.1-slim-bookworm`）
- [ ] **随发布物提供源码**（GPL-3.0 §6）：镜像内的 `LICENSE` / `NOTICE` 不等于对应源码；
      分发镜像或二进制时必须在同一发布渠道附对应源码包或合规的源码获取方式：
      `git archive --format=tar.gz --prefix=fanqie-api-collection-<版本>/ -o fanqie-api-collection-<版本>-src.tar.gz <tag>`，
      并记录其 SHA256。维护基线 tag：`maintenance-baseline-2026-12-05`（最后一份上游源码同步完成点）。
      归档由 `.gitattributes` 钉成 LF，解压后应与仓库逐字节一致。
- [ ] `NOTICE` 的上游基线与 `docs/UPSTREAM.md` §1 一致
- [ ] 工具链三处一致：`rust-toolchain.toml`、Dockerfile 的 `FROM`、CI 的 `toolchain:` 输入
- [ ] 本文件已补上本次发布的条目
