# fanqie-api-collection

[![CI](https://github.com/Maicy0609/fanqie-api-collection/actions/workflows/ci.yml/badge.svg)](https://github.com/Maicy0609/fanqie-api-collection/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Maicy0609/fanqie-api-collection)](https://github.com/Maicy0609/fanqie-api-collection/releases)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue.svg)](LICENSE)

**把番茄小说/短剧/漫画/听书的后端能力变成一个自己能跑的 HTTP 服务**：搜索、书籍目录与正文、短剧取流、漫画图片、评论、账号书架等 164 条文档路径，统一走 `http://127.0.0.1:18921/api/v1/...` + Bearer token，任何前端或脚本都能接。

它移植自 fqapp（现 [novel-sound](https://github.com/ch6vip/novel-sound)）的 Rust 核心，改成独立服务后前端可以多平台复用、前后端分离、并接入第三方工具。当前发布版本 **v0.7.0**，变更见 [`CHANGELOG.md`](CHANGELOG.md)。

## 现在支持什么功能

> 本段随版本及时更新，反映当前代码树的实际能力（164 条文档路径 / 123 个注册 API，含尚未发布的 Unreleased 新增；最新已发布版为 v0.7.0，明细见 [`docs/API.md`](docs/API.md)）。

- **小说**：搜索（含联想词 suggest、搜索增强与 AI 搜索 20 条，2026-12-26 真实探测复核、坏面如实标注，见 docs/API.md † 注）、分类/榜单/书单与书籍辅助只读面（P2，同日实测复核，见 API.md）、详情、目录、批量章节信息 `chapters/infos`（≤100 章，2026-12-24 实机 code=0）、正文（aid=8662 全信封签名主路径，空 body/110 时自动回退 full/novel）、批量章节 batch、章节摘要、本章说
- **互动小说与短剧增强**：互动小说列表/配置/批量信息、续看 AB、短剧关联推荐书、阅读器相关短剧（2026-12-26 实测 code=0）；互动剧节点/背包/广告策略与短剧反馈信息上游回 101116/100103 如实标注，互动动作/进度重置为登录绑定写（须 `--account=write` + 已保存 Cookie，未真实验证）
- **短剧**：剧集详情与批量详情、取流（CDN 地址 + `key_hex`，或服务端下载解密缓存；清晰度列表每档可选带备用直链 `backup_urls`、码率与文件大小；解码失败带 `codec_fallback=1` 重请求可换 AVC，已真实探测验证：一集回 h264 1080P、一集无 AVC 时保持原选流）、剧评
- **漫画 / 听书**：漫画图片解密缓存、漫画详情/阅读配置/多图正文/相关推荐；音频播放、批量播放与播放地址、TTS 信息与流式 TTS、阅读器字体、音色列表与时间点（新增十一面 2026-12-26 实测复核，playurl 须真实 tone_id、streamtts-item 标注见 API.md）；另有书旗（Shuqi）独立源
- **评论**：段评正文与发表（已真实验证）、段评回复（已真实验证）、书评、剧评、弹幕发表（已真实验证）、回复列表、点赞（digg 仍未生效，见下）；剧评/弹幕/回复/digg 为登录绑定写，须 `--account=write` + 已保存 Cookie；上游 comment/list 故障（Code=110001）时段评/书评/剧评自动回退 ugc 接口
- **阅读器工具**：词典/书卡/高亮只读（设备签名）；纠错/错别字反馈/解锁/读完上报为账号写（默认关闭，须 `--account=write`；typo 实测 code=0、read-end 达业务层，其余未测）
- **账号**：书架/历史/阅读进度/追更/书签划线/订阅/催更状态/短剧书架只读采集（默认开启，可关闭）；书架增删、分组移动、进度同步、追更增删、书签增删同步、订阅删除、催更、短剧书架更新、书单增改等账号写共 21 条、连同 Cookie 个性化推荐三面合计 24 条默认关闭路由（须 `--account=write` 显式开启；P1/P2 新增面为 APK 静态配方、2026-12-26 已真实账号/Cookie 实测，未测项与坏面见 docs/ACCOUNT-WRITE-API.md）
- **Cookie 个性化推荐**：带登录 Cookie 时首页、channels、series-feed 按账号偏好推荐（实测个性化信号强，默认关闭随账号写开关）
- **插件协议**：`GET /api/v1/capabilities` 声明协议版本、能力清单与 signed 路由映射（运行时未实现）
- **运维面**：`/healthz` `/readyz` 探针、Prometheus `/metrics`、`/admin` 管理页面（深色模式三态切换、分区单页导航、Cookie 保存后自动探测与复验）、Docker 部署；Bearer token 鉴权必填

## 能不能用：先看这三条

- **状态**：个人/小团队自托管项目，独立维护中。核心与上游冻结基线 `11f463a9` 的关系以文件为单位登记：68 个文件逐字节一致，另有 39 个登记偏离、5 个未搬运、31 个本地独有文件，见 [`docs/UPSTREAM.md`](docs/UPSTREAM.md) §3。
- **上游随时可能改协议或轮换签名密钥**，届时接口会失效，只能更新本项目；失效时要改的常量清单在 [`docs/UPSTREAM.md`](docs/UPSTREAM.md) §6。
- **单实例设计，适合个人或小团队**：多实例会各自注册设备、放大上游风控风险（详见文末「部署前必须知道」）。

## 仓库结构（workspace）

| 成员 | 用途 |
|---|---|
| [`crates/fqapi-core`](crates/fqapi-core) | 移植的核心库：签名、设备池、上游请求、解密、端点分发（`publish = false`，不发布 crates.io） |
| [`crates/fqapi-server`](crates/fqapi-server) | HTTP 外壳，产出二进制 `fqapi-server`：鉴权、管理页、健康/指标、配置 |

另有 `clients/python/` 参考客户端、`deploy/` Docker 示例、`docs/` 接口与运维手册；代理/贡献者先读 [`AGENTS.md`](AGENTS.md)。

## 环境要求

- Rust 工具链由 `rust-toolchain.toml` 钉死为 **1.100.1**（含 rustfmt/clippy），rustup 会自动切换；项目未声明 MSRV，不要用更旧工具链硬编
- 或直接用 Docker（见下方「部署（Docker）」），不需要本地 Rust
- 运行时需要能访问上游的网络；首次启动会在后台注册设备池（最少 5 个条目）

## 快速开始

从源码构建并运行（产物 `target/release/fqapi-server`）：

```bash
git clone https://github.com/Maicy0609/fanqie-api-collection.git
cd fanqie-api-collection
cargo build --release --workspace --locked
./target/release/fqapi-server --token change-me --data-dir ./data
```

开发时也可以 `cargo run -p fqapi-server -- --token change-me --data-dir ./data`。

另开终端验证（`healthz` 不需要 token，设备池还没注册完时 `devices` 为 0 也正常）：

```bash
curl http://127.0.0.1:18921/healthz
# {"devices":0,"status":"ok"}
curl -H "Authorization: Bearer change-me" \
     "http://127.0.0.1:18921/api/v1/search?query=%E5%89%91%E6%9D%A5"
```

未通过 `FQ_POOL_KEY` 注入且不存在 `data/pool.key` 时，首次启动会生成该文件。服务随后
在后台把设备池补到最少 5 个条目；注册耗时取决于上游与网络。`/readyz` 在池中出现
第一个条目后即可返回 200，不必等满 5 个；该计数不验证条目的 `secret_key` 是否非空，
所以 ready 不等于每个条目都可用于解密。没有启动参数 token（`--token` /
`FQ_API_TOKENS`）会直接拒绝启动 —— 一个不鉴权的监听端口等于把本机的设备身份借给任何人。

### 五分钟上手链路

服务跑起来后（下例 token 用 `fqtest`，正式部署换自己的），一条完整链路：
搜索 → 详情 → 目录 → 正文 → 段评。响应多为上游形状透传，关键字段在每步注明。

```bash
export T=fqtest B=http://127.0.0.1:18921/api/v1
# 1 搜索：条目在 search_tabs[].data[].book_data，取 book_id
curl -s -H "Authorization: Bearer $T" "$B/search?query=%E5%89%91%E6%9D%A5" | head -c 600
# 2 详情
curl -s -H "Authorization: Bearer $T" "$B/books/<book_id>/detail" | head -c 600
# 3 目录：data.item_data_list[]，每项取 item_id 与 version（= item_version）
curl -s -H "Authorization: Bearer $T" "$B/books/<book_id>/directory" | head -c 600
# 4 正文：带 book_id，空 body/110 时自动回退 full/novel
curl -s -H "Authorization: Bearer $T" "$B/chapters/<item_id>?book_id=<book_id>" | head -c 600
# 5 段评计数 map：先看哪段有评论（para_id 是正文 <p idx="N"> 的段落 ID，非序号）
curl -s -H "Authorization: Bearer $T" "$B/chapters/<item_id>/reviews?item_version=<version>"
# 6 段评正文
curl -s -H "Authorization: Bearer $T" \
  "$B/chapters/<item_id>/paragraphs/<para_id>/comments?book_id=<book_id>&item_version=<version>&count=5"
```

业务错误可能 HTTP 200 且 `code != 0`，客户端必须看 body 的 `code`，不能只看状态码；
段评回退响应已归一为与正常一致的 `data.data_list[].comment` 信封（分页续页看 `data.common_list_info.next_offset`，回退也失败时保留主错误）。

### Cookie 获取与保管（账号功能）

自托管定位：Cookie 只在你自己的设备与上游之间流转，按凭据保护（不提交仓库、不贴日志/issue）。

- **网页 Cookie 通吃**：登录 fanqienovel.com 后复制整串（须含 `sessionid` 与 `passport_csrf_token`），书架/进度/个性化/段评发表全可用，无需 App 凭证。
- **网页登录（推荐）**：管理页 `/admin` 点「网页登录」，后端用本机 Chrome/Edge 独立 profile 打开登录页，登录后自动加密保存并只读探测书架确认有效（点击网页登录弹出浏览器登录、捕获后自动探测的全链已实机验证）；没自动保存就点「已登录，获取 Cookie」，快过期点「静默续期」，也可随时「探测已保存 Cookie」复验。找不到浏览器用 `FQ_BROWSER` 指定；无桌面 Linux 用手动粘贴兜底。
- **手动粘贴（兜底）**：管理页粘贴整串保存，保存后立即探测并显示成功/失败；以 pool key 加密落盘 `<data-dir>/cookie.enc`（Unix `0600`），永不回显，可随时删除。
- 账号请求体没带 Cookie 时用已保存的，带了以请求体为准；Cookie 不进日志。账号写与个性化默认关闭，须 `--account=write` 开启。细节见 [`docs/ACCOUNT-WRITE-API.md`](docs/ACCOUNT-WRITE-API.md)。

### 数据目录

```
data/
├─ config/          # config.json / filter.json（缺失写默认值）/ device_pool.json（有密钥时加密）
├─ pool.key         # 池加密密钥（外部注入时可不存在）
├─ tokens.json      # 管理页添加的运行时令牌（明文；启动参数令牌不落盘）
├─ cookie.enc       # 保存的番茄 Cookie（加密；未保存时不存在）
├─ browser-profile/ # 网页登录专用浏览器 profile
├─ src/             # 媒体缓存
└─ rust.log / access.log  # 核心/访问日志，1 MiB 轮转、1 份备份
```

**`pool.key` 与加密的 `device_pool.json` 必须成对备份**：池已加密却无密钥时拒绝启动；密钥错误则旧池改名备份、可能以空池重新注册。也可用 `FQ_POOL_KEY` 外部注入。备份含运行时令牌时一并带上 `tokens.json`，整份按凭据保护。

### 上游身份（`config.json`，可选）

`<data-dir>/config/config.json` 的 `upstream` 段调整**设备注册**指纹（上游升版本时免重编）：`version_name`/`version_code` 必须成对（只配一个拒绝启动），缺失回落内置 `6.5.1.32`/`65132`；`user_agent` 支持 `{version_code}`、`{os_version}`、`{device_type}` 占位符。改版本号后旧版本设备下次启动退役重注册；书籍/搜索/视频端点仍带各自固定版本号。

### 参数

| 参数 | 默认 | 说明 |
|---|---|---|
| `--data-dir` | `./data` | 设备池、媒体缓存、日志、池密钥 |
| `--listen` | `127.0.0.1:18921` | 监听地址 |
| `--token` | — | API 令牌，可重复或逗号分隔 |
| `--anonymous-read` | 关 | 免 token 放行非例外路由（同时公开 `/metrics`，见鉴权） |
| `--cors-origin` | 无 | 允许的跨域源，可重复或逗号分隔 |
| `--gzip-json` | 关 | 按 `Accept-Encoding` gzip（>256 字节） |
| `--account` | `read` | 三档：`off` 关闭全部账号路由与登录绑定写（403）；`read`（默认）只开只读采集（library/history/书签只读三面）；`write` 另开启 24 条默认关闭路由（21 条账号写 + Cookie 个性化推荐三面）与登录绑定写（会改账号状态）。旧开关 `--no-account-routes`/`--account-write` 已删除、传了报错 |

对应环境变量 `FQ_DATA_DIR`、`FQ_LISTEN`、`FQ_API_TOKENS`、`FQ_ANONYMOUS_READ`、`FQ_CORS_ORIGINS`、`FQ_GZIP_JSON`、`FQ_ACCOUNT`；仅环境变量：`FQ_MAX_CONCURRENCY`（默认 60，dispatch 并发上限）、`FQ_TIMEOUT_SECS`（默认 60）、`FQ_UPSTREAM_ORIGIN`（离线测试/mock 改写上游，account 路由不改写）；`FQ_POOL_KEY` 单独注入池密钥。token/CORS 环境变量与命令行合并。旧环境变量 `FQ_ACCOUNT_ROUTES=0` / `FQ_ACCOUNT_WRITE=1` 在未设 `--account`/`FQ_ACCOUNT` 时仍生效。

### 鉴权

dispatch 路由与 `/metrics` 要求 `Authorization: Bearer <token>`；`/admin/api/*` 用独立登录会话；`/healthz`、`/readyz` 永远开放。`--anonymous-read` 免 token 放行除 `/api/v1/account/*`、`/src*`、设备绑定写外的一切（含 `/metrics`），它不按方法区分只读，不可信网络别开。`/src/*` 永远要令牌（query `?token=` 仅此处生效）。

### 媒体

| 路径 | 行为 |
|---|---|
| `GET /api/v1/videos/{id}?mode=stream` | 返回 CDN 地址 + `key_hex`，服务端不落地（客户端自解 CENC） |
| `GET /api/v1/videos/{id}` | 服务端下载缓存返回 `/src/{id}.mp4` 等；CENC 密文落盘、`/src` 按 Range 解密 |
| `GET /api/v1/manga/{id}` | 优先解密落地 `/src/img_{sha256}.<ext>`，失败回退远程 URL |

缓存 `<data-dir>/src`，已完成媒体预算 512 MiB（按修改时间淘汰，可能暂时超）。`/src/*` 支持 `Range`，可直喂播放器；响应带 `Referrer-Policy: no-referrer`、`Cache-Control: private, max-age=3600`。

## 部署（Docker）

```bash
export FQ_API_TOKENS=$(openssl rand -hex 32)
docker compose -f deploy/docker-compose.yml up -d --build
curl -fsS http://127.0.0.1:18921/healthz
```

镜像非 root（uid 10001），`/data` 为卷，**卷要备份**（池密钥/设备池/运行时 token）。不需要账号采集时加 `FQ_ACCOUNT: "off"`。容器冒烟：`scripts/smoke.sh fanqie-api-collection:local`。分发镜像/二进制须按 GPL-3.0 §6 提供对应源码。

## 管理页面

`http://<host>:18921/admin`，用任意 API 令牌登录：设备池、Cookie 网页登录/粘贴/探测、令牌增删、最近请求、缓存/版本/就绪状态。主题三态（跟随系统/深色/浅色，手动选择存 localStorage）；分区一次只显示一个（桌面左侧菜单栏、手机/平板底部菜单栏，hash 定位）。会话 HttpOnly、12 小时过期、重启失效；`secret_key` 永不显示；启动参数令牌不可在页面删除。怀疑会话泄漏就重启进程。

## 日志

终端同一窗口交错 core + access（`[级别] <iso> core:|access: 消息`，TTY 着色、重复行折叠 `[xN]`）；落盘分开 `rust.log`（核心）与 `access.log`（访问），无 ANSI、不折叠。访问日志不记 query string（媒体 URL 带令牌）。终端/日志英文，管理页中文。

## 目录

```
crates/fqapi-core/    # 移植核心：签名、设备池、上游、解密、端点分发
crates/fqapi-server/  # HTTP 外壳：鉴权、管理页、健康/指标、配置
clients/python/       # 参考客户端 + e2e
scripts/              # smoke、API 文档与上游基线检查
deploy/               # docker-compose 示例
docs/                 # API / OPERATIONS / DEVELOPMENT / UPSTREAM 等手册
```

## 客户端

`clients/python/` 纯标准库参考实现（覆盖常用子集，契约以 [`docs/API.md`](docs/API.md) 为准）：

```bash
export FQ_API_TOKEN=your-token
python clients/python/fqapi_client.py search 剑来
```

## 验证

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python scripts/check_api_doc.py
python scripts/check_upstream_blobs.py
cd clients/python && python -m unittest
python clients/python/e2e.py --binary target/debug/fqapi-server
```

CI 六 job：fmt+clippy、cargo test、文档契约+基线+客户端单测、e2e、容器、cargo audit。只改 Markdown/docs 不触发 CI。

## 部署前必须知道

- **单实例设计**：多实例各自注册设备、放大风控；池内多身份共享出口 IP，适合个人/小团队。
- **上游随时可能改协议或轮换签名密钥**，届时只能更新本项目（常量清单见 [`docs/UPSTREAM.md`](docs/UPSTREAM.md) §6）。
- account 路由默认 `read` 档开启只读采集并转发用户 Cookie，账号写默认关闭；不需要采集时 `--account=off` 显式关闭。
- 默认视频路径服务端缓存整集（预算 512 MiB）；客户端能自解 CENC 可用 `?mode=stream` 避免落地。
- `/api/v1/articles/{id}` 上游未实现，返回 `404 unsupported api type`。
- 分发二进制/镜像受 GPL-3.0 约束，须同时提供对应源码。

## 文档导航

- 接口怎么调 → [`docs/API.md`](docs/API.md)；部署排障 → [`docs/OPERATIONS.md`](docs/OPERATIONS.md)；开发合并 → [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md)
- 上游偏离与验证 → [`docs/UPSTREAM.md`](docs/UPSTREAM.md)；协议异常 → [`docs/UPSTREAM-PROFILE.md`](docs/UPSTREAM-PROFILE.md)
- 插件协议 → [`docs/PLUGIN-PROTOCOL.md`](docs/PLUGIN-PROTOCOL.md)；账号写 → [`docs/ACCOUNT-WRITE-API.md`](docs/ACCOUNT-WRITE-API.md)
- 历史/未实施方案：`docs/backend-analysis.md`、`docs/PORTING-ANALYSIS.md`、`docs/CLIENT-MIGRATION.md`（不代表当前实现）

## 许可

GPL-3.0，ch6vip/fqapp 衍生作品，见 `NOTICE` 与 `LICENSE`。与内容提供方无隶属关系；不内置内容库，部署者自行评估缓存存储与分发责任。

## Star History

[![Star History Chart](https://api.star-history.com/svg?repos=Maicy0609/fanqie-api-collection&type=Date)](https://www.star-history.com/#Maicy0609/fanqie-api-collection&Date)
