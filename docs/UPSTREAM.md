# 上游同步记录

本项目的 `crates/fqapi-core` 移植自 **ch6vip/fqapp** 的 Rust 核心。本文登记上游版本、
同步方式，以及相对上游的**每一处**偏离，供日后比对与升级。

> GPL-3.0 第 5(a) 条要求修改过的文件带有显著声明。本文即该声明。

---

## 1. 上游基线

| 项 | 值 |
|---|---|
| 仓库 | https://github.com/ch6vip/fqapp |
| 分支 / commit | `11f463a9`（2026-12-05 同步）—— **上游最后一个含 `rust/` 的提交** |
| 提交总数 | 1675 |
| 上游路径 | `rust/` |
| 许可证 | GPL-3.0（`LICENSE` 已原样保留） |
| 上游版权 | Copyright (C) 2026 ch6vip |

> **2026-11-21 上游重写了历史。** 旧基线 `4c7bc6d`、`5b536cf` 等哈希已不在
> `origin/master` 的祖先链上（本地 clone 停在 `4eaeac3`，一度 ahead 242 / behind 1196）。
> 内容谱系仍然可对齐：`6bfd81d`（2026-11-10，PR #306）的 `rust/` 树与 `4c7bc6d:rust`
> **同一个 tree 哈希**（`4bbf7f1f`），因此本轮增量以 `6bfd81d` 为内容锚点计算，
> 即 `git log 6bfd81d..origin/master -- rust/`（28 个非 merge 提交）。
> 判定一致性时比对**上游仓库内容**（`git rev-parse origin/master:<path>` 与
> `git hash-object <本地文件>`），不要比对工作树：仓库 `core.autocrlf=true`，
> `git archive` 会把 `*.json`/`*.dart` 转成 CRLF，造成满屏假差异。

本项目的 `crates/fqapi-core` 与上游 `rust/` 的对应关系：

```
fqapp/rust/src/          →  crates/fqapi-core/src/
fqapp/rust/tests/        →  crates/fqapi-core/tests/      (逐字节一致)
fqapp/rust/testdata/     →  crates/fqapi-core/testdata/   (逐字节一致)
fqapp/rust/Cargo.toml    →  crates/fqapi-core/Cargo.toml  (已裁剪，见 §3)
```

### 1.1 增量同步

`v0.1.0` 之后的上游提交按风险分批搬运，当前进度：

| 日期 | 上游范围 | 已搬 | 未搬 |
|---|---|---|---|
| 2026-10-31 | `4eaeac3..07cfb22` | 热搜 472 榜单（`de304f7`/`1bdc189`）、听书 `audio_timepoint`（`35722c1`/`2a5f41d`/`32ef94b`）、短剧 `vertical`（`6f21915`）、P1-7 密文缓存（`76aa333`） | rustls 补丁（`27adbde`）、`native/` 播放端 atempo（不适用于 HTTP 后端） |
| 2026-11-07 上午 | `07cfb22..5b536cf` | 见下方 §1.2，共 15 个提交 | 当日后续批次已补齐，见 §1.3 |
| 2026-11-07 下午 | `5b536cf..4c7bc6d` | 测试拆分 4 个、漫画回退 2 个、书旗源 3 个提交，见 §1.3 | `77d615e`（loopback 转发 account POST body）、`0bb7497`（`reader_video` 端点）、`b1f66c5`/`beaf21b`/`143f719`（桌面播放器） |
| 2026-11-21 | `6bfd81d..2c53f236`（28 个非 merge 提交） | L0/L1/L2（第 6/7 批）：`77d615e` 与 `0bb7497` 补齐、短篇 `ugc-stories`、`MultiGzDecoder`、正文解密错误上抛、设备身份外置（`config.upstream`）+ `registered_version_code` 版本退役、账号传输改走 `account_transport()`，见 §1.4 | — |
| 2026-11-21 | 同上 | L3（第 8 批）：短剧 V5 播放链全部落地——`sign/v5*`、`upstream/playback_{routes,trace}.rs`、`network.rs` 代理策略、`video.rs` 双门回退与身份轮换、`base.rs` 的 `v5_playback*` 包装，见 §1.5 | `desktop_media.rs` / `desktop_fetch.rs` / `frb_generated.rs` / `network_proxy_tests.rs`（桌面与 FFI，服务端不适用） |
| 2026-12-05 | `2d0d6495..11f463a9`（25 个非 merge 提交） | L0/L1（第 9 批）：段评回复命名空间四元组、端口占用顺延、目录 query 插入顺序、设备注册小改，见 §1.7 | — |
| 2026-12-05 | 同上 | L2/L3（第 10 批）：匿名 V5 播放签名、`upstream/playback_identity.rs`、门健康度与打点增强、`device/crypto.rs`，见 §1.7 | 第 11 批（`8006e89d` 设备身份重写等 3 个提交）没有单独成批，但代码已随整文件搬运进入，仅 `network_proxy_tests.rs` 未搬，见 §1.7；`flate2` 已换 zlib 后端，见 §4.14 |

**口径**：范围按拓扑算（`git log <基线>..origin/master -- rust/`），不按提交时间。
`07cfb22` 之后有 17 个提交的 author date 早于 2026-10-31 11:41，但它们是 10-31 20:57
之后才 merge 进 master 的，按时间筛会漏掉。

### 1.2 `07cfb22..5b536cf` 的搬运顺序

搬运必须按上游拓扑顺序，否则补丁冲突。`677182e` 与 `f3ad756` 是**一对**：
前者把 `unsigned_get` 改成四个参数，却漏改了下载回退的调用点，只有后者补上才编译。

| # | 提交 | 内容 |
|---|---|---|
| 1 | `a88f405` | 删零引用的 `tower` 依赖 |
| 2 | `384fa11` | 音频播放对瞬时失败重试 |
| 3 | `677182e` | `unsigned_get` 走限流路径（安全：原先可无界缓冲） |
| 4 | `f3ad756` | video 缓存 IO 与 prune 移出请求路径 |
| 5 | `29ba20f` | `reading724` 参数袋收进 `endpoints::base` |
| 6 | `22f73de` | 有可用设备时不等待池维护 |
| 7 | `97630f7` | 使用计数持久化按批次去抖 |
| 8 | `6f897e6` | 429/5xx/传输错误同设备重试，只有 401/403 退役设备 |
| 9 | `1cc7525` | DH/CM 解密搬进 `spawn_blocking` |
| 10 | `7a22dad` | account 复用 no-redirect 传输 |
| 11 | `861ae66` | 漫画章节图分批并行下载 |
| 12 | `aff581c` | `full` 的 `item_infos` 不再整体 clone |
| 13 | `e5b1354` | `content` 批量条目原地解密 |
| 14 | `56f0366` | 新增 `upstream/budget.rs`，统一请求截止时间 |
| 15 | `5b536cf` | 生命周期栅栏（`CancellationToken` + 499/504） |

搬运脚本的做法（可复用）：从上游仓库取 `git diff <c>^ <c> -- rust/`，把路径
`rust/` → `crates/fqapi-core/`、`rust/src/api/` → `crates/fqapi-core/src/runtime/`，
丢掉 `desktop_media.rs` / `desktop_fetch.rs` / `build.rs` / `Cargo.lock`，
再用 `git apply -3` 三方合并。上游对象要先 `git fetch` 进本仓库的对象库，
否则 `-3` 拿不到基线 blob。

### 1.3 第二批（测试拆分 / 漫画回退 / 书旗源）

| 批次 | 提交 | 做法 |
|---|---|---|
| 4 | `33c1c90` `4a10578` `8987974` `6a285c5` | **不套补丁**：拆分补丁生成于 `56f0366` 之前，而我们已有 `56f0366`。直接取 `5b536cf` 的 11 个文件（`video.rs` + `video/` 7 个、`device/mod.rs` + `persistence_tests.rs`），再补回 `apply_cenc_index` 与 `persist`/`devices` 两处偏离 |
| 5c | `86a45e6` `fea60ca` | 顺序成对搬：后者删掉前者加的书籍级图片回退 |
| 5a | `e37bebd` `f0a34e0`(merge) `2934fd3` | `f0a34e0` 是 `e37bebd` 的合并点，内容重复所以跳过；`2934fd3` 补空搜索结果 |

书旗源落地时，**Rust 侧几乎没有阻力**（19 个新文件、3 处注册、`git apply -3` 全干净），
真正要做的是本项目自己的配套：

- `scripts/check_api_doc.py` 的 `registered_apis()` 原本只 `glob("*.rs")`，扫不到
  `endpoints/shuqi/mod.rs` 里的 `add_route`，改成 `rglob`；`module_params()` 增加
  识别 `pick(params, &[...])` 里的别名参数；`routed_apis()` 增加识别
  `"search" => "shuqi_search"` 这种计算出来的 api 名（否则"router 指向一个没人
  `add_route` 的 api"离线检查发现不了）。注意 `register_all` 漏调 `shuqi::register(s)`
  是另一类故障，离线检查抓不到，由 e2e 的 `--base-url` 活体探测兜底。
- `docs/API.md` 新增「书旗」节（4 条路由），`SECTION_MODULES` 增加对应模块映射。
- README 的路由数 46 → 50。

**书旗不消耗设备池身份**：它走 `UpstreamMode::NoSign` → `raw_with_headers` →
`do_request_capped` → `do_resp`，整条路径不碰 `pool.get()`；设备选取与退役只发生在
`do_with_device_inner`（`DeviceSigned` 模式）。所以书旗的 401/403 不会把番茄设备退役。

### 1.4 第三批（2026-11-21，L0/L1/L2）

本轮先搬"低阻力/中阻力"部分，短剧 V5 播放链留到 §1.5。做法全部是**整文件取上游当前版本**，
只有 4 个文件因为本项目偏移需要手工合并。

| 组 | 文件 | 内容 |
|---|---|---|
| L0 | `crypto.rs`、`endpoints/content.rs` | gzip 改 `MultiGzDecoder`（gzip 是多 member 流）；`chapters/batch` 解密失败由"静默丢字段"改为 `500`，不再把空 content 当成成功 |
| L1 | `dispatch.rs`、`endpoints/account_history.rs`、`account_library.rs`、`server.rs`、`tests/static_and_loopback.rs` | 补齐 `77d615e`：loopback 只为账号路由保留 body（16 KiB 上限），其余路由仍然流式丢弃 |
| L1 | `endpoints/reader_video.rs`、`endpoints/mod.rs`、`endpoints/router.rs` | 补齐 `0bb7497`：`GET /api/v1/books/{id}/video-match`（设备签名，`reader/video/timepoint`） |
| L1 | `endpoints/home.rs`、`endpoints/router.rs` | 新增 `GET /api/v1/recommend/ugc-stories`（官方短篇 feed，`tab_type_new=8`，`NoSign`） |
| L2 | `config.rs`、`device/register.rs`、`device/pool_crypto.rs` | 注册身份（`version_name` / `version_code` / `manifest_version_code` / `update_version_code` / `user_agent`）从代码移到 `config.json` 的可选 `upstream` 段；缺省段逐字节等于旧常量（65132）。池加密改为 `Zeroizing` + `*_with_key` 变体 |
| L2 | `device/mod.rs`、`device/persistence_tests.rs` | `Device` 新增 `registered_version_code`；池加载时退役"用别的版本号注册的"设备，**旧池文件里该字段为空表示未知，予以保留**（一次升级不清空设备池） |
| L2 | `runtime/mod.rs` | `init_core` 在 `Config::load` 之后发布身份：`set_upstream_identity(cfg.upstream.clone())` |

`DevicePool::for_runtime()`（Linux 严格模式：没有 `pool.key` 直接失败）**没有启用**，
`init_core` 仍用 `DevicePool::new`。本项目的启动顺序已经保证"先 `provision_pool_key`
再建池、密钥缺失就拒绝启动"，严格模式在这里是同一件事的第二次表达。

**这一批暴露的三个连带点**：

1. `server.rs` 的 `use crate::api::{...}` 必须改成 `crate::runtime::`（§3.2 的改名连带）。
2. 新增 `Device` 字段后，`upstream/client.rs` 里测试用的 `Device { .. }` 字面量要补字段。
   第 8 批已整文件取上游 `client.rs`，这处临时小改随之消失（上游自己补了同样的值）。
3. `config.rs` 新增的单测读的是 APK 资产 `../assets/config/config.json`，本项目没有该目录，
   早期改指向 `data/config/config.json`；但 `data/` 是运行时目录、不进仓库，CI 检出后该文件
   不存在（2026-11-21 的两次 CI 因此失败）。该单测已删除，守卫移到 `fqapi-server` 的
   `the_seeded_config_parses`（见 §3.3 / §4.12）。

### 1.5 第四批（2026-11-21，L3 短剧 V5 播放链）

一次性搬完，因为它内部耦合很紧：`video.rs` 调 `sign::v5` 与 `upstream::playback_routes`，
`base.rs` / `client.rs` 提供 `v5_playback*` 包装，`http.rs` 负责按代理策略建客户端并打点，
`network.rs` 持有代理与客户端缓存。少任何一个都编不过。

| 文件 | 内容 |
|---|---|
| `sign/v5.rs`、`sign/v5_tables.rs`、`sign/mod.rs` | v04.10.03 播放签名（aid 8662、`VERSION_CODE 74332`）。算法与常量表移植自 GPL-3.0-only 的 `N3urda/hongguoTV`（`18c37c2`），见 §1.6 的许可说明 |
| `upstream/playback_routes.rs` | 播放「门」健康度：空 body 冷却 30s、非空失败 5s、连续两轮全空才换身份；只用进程内单调时钟，不落任何请求参数 |
| `upstream/playback_trace.rs` | 每个门的请求打点（request_id / 耗时 / 长度 / 重定向跳数），**不含 URL、query、body 或签名** |
| `upstream/http.rs`、`upstream/client.rs`、`upstream/mod.rs` | 传输层改走 `network::ClientCache`；新增 `v5_playback` / `v5_playback_with_device` / `rotate_playback_identity`；`account_transport()` 也走同一套代理策略 |
| `endpoints/video.rs`、`endpoints/base.rs`、`endpoints/video/spade_vectors.rs` | V5 主门 + `video_tab` 回退门、清晰度分级与短边限制、变体丢弃计数；`phoenix_player_*` 更名为 `video_detail_*`（只用在本文件内） |
| `network.rs` | 显式代理策略（http/https/socks5/socks5h），客户端按 generation 缓存 |
| `tests/playback_recovery.rs` 及 4 个既有测试 | 门的回退、冷却、身份轮换契约 |

**行为变化（客户端可见）**：`GET /api/v1/videos/{id}?mode=stream` 的响应形状不变
（`video_url` / `key_hex` / `variants[]`），但取源不再依赖旧的 spade 单门。旧门失效时
服务端自动走回退门并轮换身份，客户端无需改动。

**接线三处**（都属于"不改就编不过"）：

1. `lib.rs` 加 `mod network;`（上游是私有模块，只有 `api`/`http`/`video` 用）；
2. `Cargo.toml` 的 `reqwest` 加 `socks` feature，并恢复
   `[target.'cfg(any(windows, target_os = "linux"))'.dependencies] reqwest/blocking`
   ——`network::Policy::configure_blocking` 在 windows/linux 上参与编译；
3. `runtime/mod.rs` 在 `Config::load` 之后加 `crate::network::apply(&cfg.network_proxy)?`。

### 1.6 许可与出处

`sign/v5.rs` 与 `upstream/playback_routes.rs` 的文件头注明了上游出处
（`N3urda/hongguoTV` @ `18c37c2`，GPL-3.0-only；交叉核对 `beilunyang/openhongguo` PR 13）。
本项目同为 GPL-3.0，兼容；分发二进制时这些声明随源码一并提供即可。

第 10 批新增的 `upstream/playback_identity.rs` 同样带出处声明：
移植自 `Amor5207/lvguo-tv` v2.0.8 @ `32fcdfdb`（GPL-3.0），
文件头保留了原出处、常量与字段布局的逐字节说明。

### 1.7 第五批（2026-12-05，第 9 / 10 批）

**上游已删除 Rust 源码，这是最后一次源码同步。** 2026-12-02 12:33:27（+08:00）的
`28ca3a05` 删除了整个 `rust/`（115 文件 / 40,040 行），改为在 `prebuilt/core/` 随仓分发
六个平台的预编译库，文档写明"核心源码不公开"。因此本轮的目标 ref 不是 `origin/master`
（已无任何 `.rs` 文件），而是**最后一个含 `rust/` 的提交 `11f463a9`**
（`rust` tree = `f48210889`）。内容锚点仍是 `2d0d6495`（与旧基线 `2c53f236:rust` 同 tree
`5529ddfee2b5`），增量为其后 25 个非 merge 提交。详见 §1.8。

**第 9 批（L0/L1）** —— 整文件取上游当前版本，只有两处需要手工合并：

| 文件 | 内容 |
|---|---|
| `endpoints/comments.rs` | 段评回复按 `(comment_source, comment_type, group_type[, server_channel])` 四元组透传命名空间（默认 501 / 2 / 1），新增 `item_id` / `item_version` / `para_index`，`count` 默认 20 且 `clamp(1, 50)`。四元组错一个不报错，但 `reply_list` 为空 |
| `server.rs` | 端口被占时顺延到下一个端口（`is_port_in_use` + `bind_with_fallback`），新增 `occupied_ports_are_skipped_in_order` 单测 |
| `endpoints/{book,search}.rs` | 常量拆行；目录请求改为显式保持签名 query 的插入顺序 |
| `device/{register,persistence_tests}.rs` | 上游小改 |
| `device/mod.rs`（合并） | 取上游版后重打 `devices()` 与 `persist()` |
| `server.rs`（合并） | 取上游版后重打 `ListenMode::Disabled` 变体、`serve()` 拒绝分支，以及 `crate::api` → `crate::runtime` 的引用路径 |

`fqapi-server` 自建 axum listener、不调用 core 的 `serve()`，端口顺延对本项目无行为影响。

**第 10 批（L2/L3）** —— 内部耦合紧，一次搬完：

| 文件 | 内容 |
|---|---|
| `sign/gorgon.rs`、`sign/v5.rs` | `generate_v5_gorgon` 与匿名 V5 播放签名（`sign_anonymous_playback_v5`），含 lvguo 参考向量单测 |
| `upstream/playback_identity.rs`（新增） | 匿名播放设备注册与进程内缓存，与持久化 `DevicePool` 刻意分离；出处见 §1.6 |
| `upstream/{client,http,mod,playback_routes,playback_trace}.rs` | `anonymous_playback` 与 `PlaybackIdentity` 接线；门健康度与打点增强 |
| `device/crypto.rs` | `normalize_tt_encrypt_gzip_header` 等匿名注册所需的加解密辅助 |
| `endpoints/video.rs`（合并） | 取上游整文件后重打 `apply_cenc_index` 为 `pub` |
| `tests/{common/mod,playback_recovery,video_codec_gate}.rs` | 匿名门的 mock 上游夹具与契约用例 |

**第 11 批（`8006e89d` + `f1554a2d` + `e167bcae`）：没有单独成批，但代码已随整文件搬运进入。**

这三个提交改的是 `device/{mod,register,persistence_tests}.rs`、`endpoints/{book,search}.rs`、
`upstream/client.rs` 与 `network_proxy_tests.rs`。第 9/10 批按 §4 的规则"整文件取上游当前版本"
（即 `11f463a9` 的最终版），因此上述文件除 `network_proxy_tests.rs` 外**全部已经是上游最终内容**：

| 文件 | 本地状态（vs `11f463a9`） |
|---|---|
| `src/device/persistence_tests.rs`、`register.rs` | 逐字节一致 |
| `src/endpoints/book.rs`、`search.rs`、`src/upstream/client.rs` | 逐字节一致 |
| `src/device/mod.rs` | 有差异，但只是本项目登记的 `devices()` / `persist()` |
| `src/network_proxy_tests.rs` | 未搬（§3.4-B 的 L4 清单，桌面代理测试） |

也就是说 `8006e89d` 的设备身份展开重写、`f1554a2d` 的展开顺序断言，都已经在本项目树里；
唯一没进来的是 `e167bcae`（只改 `network_proxy_tests.rs`，本就不搬）。

**这段代码的出处问题仍然成立，记录在此备查。** 维护者在 PR #537 正文自述：
「保留…wudilsr 的两处贡献、macos-port 的轮换逻辑…**不联系贡献者**。本实现不构成
clean-room 或法律许可结论。」本项目同为 GPL-3.0，接收这段代码在许可上不额外增加义务
（它仍是同一许可下的代码），但**署名链是不完整的**：重写后的代码里已看不出 wudilsr 与
macos-port 的具体贡献。本项目在 §1.6 与 `NOTICE` 中保留 GPL-3.0 与第三方出处声明，
对这一段只能记录"上游自述未联系贡献者"，无法补全个体署名。若上游补齐署名或提供
clean-room 说明，本节应同步更新。

**归属待定的一处。** `5f9b7d1a`（*fix(playback): retry once on another device when every
tier is undecodable*）的 git author 是占位身份 `macos-port <macos-port@local>`，
committer 是 ch6vip；它来自 PR #457（作者 `baggioyfan`）。上游 PR #541 顶部标注
「macos-port 的 `5f9b7d1a` 贡献归属仍未确定」，其后未见公开说明。该提交改的是
`endpoints/video.rs` 与 `tests/video_codec_gate.rs`，第 10 批整文件取上游时一并带入。

### 1.8 上游闭源与本项目的应对

上游 `ch6vip/fqapp` 已改名为 `ch6vip/novel-sound`，核心源码迁入私仓
`ch6vip/novel-core`（公开访问 404）。`efb26b06`（2026-12-02 16:23:21 +08:00）进一步删除
`prebuilt/core/manifest.json`、`SHA256SUMS`、`prebuilt/core/README.md` 与
`scripts/check_so_freshness.cjs`（230 行），公开 CI 不再做成品完整性校验。

对本项目的影响与应对：

- **本轮是最后一次源码同步。** `11f463a9` 之后上游只剩二进制；后续接口变化只能从
  `lib/src/rust/` 的 FRB Dart 绑定反推，拿不到实现。
- **上游的 Rust 测试也进了私仓**，公开 CI 只剩壳侧测试。本项目的 `tests/` 与 `testdata/`
  从此没有上游可比对，只能自证。
- **本地副本是唯一由我们控制的一份。** 维护者本地副本已停在 `11f463a9` 并取消上游
  跟踪（避免 `git pull` 再次删掉 `rust/`），另有四个本地 pin tag 防止 `git gc` 与上游
  再次重写历史；这些路径与 tag 不在本仓库内，其他贡献者不能靠公开仓库复现该快照。
  其中 `4c7bc6d` 在打 tag 前**没有任何 ref 引用**，属纯悬空对象。
- **合规立场。** 本项目在闭源之前按 GPL-3.0 取得源码，义务独立于上游：继续公开全部源码、
  保留 `NOTICE` 与本文的 GPL-3.0 第 5(a) 条声明。本项目不是该核心代码的版权人，不代任何贡献者或第三方作者
  主张权利，该文件不构成法律意见。

### 1.9 novel-core 增量审计（2026-12-31，`dd69eaa..2965df6`）

上一波审计（2026-12-27，`9dd9875..dd69eaa`，58 个提交以 CI/perf
为主、唯一功能修复为段评回复头像兼容 `ed9fc40`）未单独成节，其
落地登记见 §3.3。本波 `ui70/novel-core`（GPL-3.0）main 自
`dd69eaa` 推进到
`2965df6`（2026-12-30），共 18 个新提交，新增 tag
`core-v1.0.209+225`（`620d1d9`）与 `vps-v0.2.0`（即 main）。改动面
166 个文件，其中 `vps-server/` 占 141 个、约 +16442 行；Rust core
只动 9 个文件，其余为 deploy/CI/scripts。提交构成除 3 个 Apple
iDroid CI 外全是 `feat/fix(vps)`：内嵌管理面板、登录 IP 封禁、监控
仪表盘、Telegram 日报、设备池健康监控/闲置清理、备份恢复、业务
出口代理热切换。

core 侧 9 个文件全是为 VPS 服务的配套改造，未动接口配方、签名、
解密或参数袋：

- **observer + 熔断 gate**：按服务分类上报每次 HTTP 交换的 outcome
  （Success/HttpError/Network/Timeout/TooLarge/Rejected 等），gate
  可在发包前以 circuit open 拒绝。
- **设备池熔断停重试**：本地熔断拒绝单独成类，批量注册/补池/
  registerkey 重试遇到立即停，不再空转，已注册设备照常落盘。
- **出口代理热切换**：进程级换代理（HTTP/HTTPS/SOCKS5 可选认证，
  故障不回退直连），新请求立即走新代理、在途请求沿用旧连接。
- **视频缓存外部托管**：VPS worker 注册后 core 不再自己 prune
  `src` 缓存，淘汰归 worker，附缓存条目锁供外部删文件。

**结论：本波没有必须同步的修复，未改任何代码。** VPS 全套是多租户
方向，与本项目单实例自托管定位不符，不同步；出口代理热切换同理
（单实例下改环境重启即可，无热切换需求）。主要值得记一笔的是
observer 的 outcome 分类（按服务 × outcome、熔断拒绝不计入传输
总量），与 `docs/OPERATIONS.md` §9 登记的未提供项「上游错误分类」
同题，做该项时可作规格参考、独立实现；
设备池熔断停重试的思路可借，但本项目目前没有熔断层，单实例场景
收益小，排后面。段评回复头像兼容（上游 `ed9fc40`）已在上一波
处理，见 §3.3。

### 1.10 novel-core 增量审计（2027-01-02，`2965df6..3f83207`）

`ui70/novel-core` main 推进到 `3f83207`（2027-01-02），15 个提交、
36 文件：漫画章节完整性攻坚（缺页保全、CDN 逐页重试、空响应与
章节拒绝区分、双空回退图文 reader）、设备就绪（身份复用、自动
注册失败退避、写盘后发布、拒绝隔离）、短剧弹幕改走视频面
transport。本项目三路只读审计后跟进三项，借鉴行为规格、代码
自写，登记见 §3.3：

- **短剧弹幕 transport**（上游 `4b68c51`）：阅读面打弹幕列表
  Code=110001 无数据，改 aid=8662 播放袋 + fqnovela host；
  沙箱真实验证 code=0（非空弹幕样本待补）。
- **漫画页完整性**（上游 `091b502`/`33c13a8` 等）：CDN 网关失败
  逐页重试、缺页标记 incomplete 不再静默变短、skeleton 保位置、
  缓存长度校验、HEIF 识别。
- **设备补池退避**（上游 `3907382`）：注册失败指数退避封顶
  60 秒、ready 计数、secret_key 32-hex 严格校验。

未跟进：后台熔断继承、health 两字段契约、章节 deadline 跨
server、诊断追踪——上游 VPS 多实例场景，本项目单实例不适用。
同期本项目自有修复：漫画主面老袋（version_code=66.9）被上游
回空 body，DH picInfos 升主路、老袋请求删除、明确拒绝透传
不回退（真实验证 23 页完整）。基线计数 identical 60 /
deviates 47 / not_ported 5 / local_only 34。

## 2. 同步方式（已冻结）

上游没有提供可用的 crate 依赖（`publish = false`），历史同步采用**源码复制 + 差异登记**。
公开上游已删除 `rust/`，不能再通过 clone 公开仓库取得新源码；`11f463a9` 是冻结基线。
后续协议变化只能依据真实响应、公开绑定、live probe 与维护者保存的本地快照推断，
任何核心改动都按新偏离登记。

重新生成 baseline 需要维护者本地的 `11f463a9` 快照。日常验证只依赖仓库内的
`scripts/upstream-baseline.json` 与 `scripts/check_upstream_blobs.py`，不需要上游检出。

**当前判断标准**：完整门禁通过，64 个登记为 identical 的文件仍与基线一致，偏离、
未搬运与本地独有文件均已分类。`tests/` 已包含本地独有的 gzip 签名输入测试，
不能再要求整个 `tests/` 与上游逐字节一致。

---

## 3. 相对上游的偏离

本节同时记录 Phase 0 的骨架调整与后续增量偏离；§3.3 是当前登记表。

### 3.1 删除的文件

| 文件 | 上游行数 | 原因 |
|---|---:|---|
| `src/api/mod.rs` | — | FFI 门面；baseline 中记为 not_ported。改名后的 `src/runtime/mod.rs` 记为 local_only |
| `src/frb_generated.rs` | ~2,000 | flutter_rust_bridge 生成代码，服务端无 FFI |
| `src/desktop_media.rs` | 481 | Windows libmpv 桌面播放器专用（`#[cfg(windows)]`） |
| `src/desktop_fetch.rs` | — | 桌面下载器，服务端不使用 |
| `src/network_proxy_tests.rs` | — | 桌面代理测试，引用已删除的 FFI 门面 |
| `build.rs` | 27 | 仅为 `desktop_media` 编译 C 解密核心（`cc` 构建依赖）；不在 baseline 文件范围内 |

### 3.2 重命名的模块

| 上游 | 本项目 | 说明 |
|---|---|---|
| `src/api/mod.rs` | `src/runtime/mod.rs` | 模块改名，并有日志安装、`server()`、`init_core` 可见性与禁用 loopback 等登记改动，见 §3.3；不是逻辑零改动 |

### 3.3 修改的文件

| 阶段 | 文件 | 改动 | 行为影响 |
|---|---|---|---|
| 0 | `src/lib.rs` | 删 `mod frb_generated;`、`#[cfg(target_os = "windows")] mod desktop_media;`；`pub mod api` → `pub mod runtime`；文档注释改写 | 无 |
| 0 | `src/runtime/mod.rs` | ① 模块文档改写；② `set_device_pool_key` 文档改写（同时修掉上游"Backend core version."的错位文档）；③ `init` 中 `core_log::install` 去掉 `#[cfg(target_os = "android")]` 门禁 | **有**：非 Android 构建现在也会写 `rust.log` |
| 1 | `src/runtime/mod.rs` | ④ 新增 `pub async fn server() -> Option<Arc<Server>>`（9 行，含文档）。`request()` 会把响应体读进内存且上限 64 MiB，`/src/*` 媒体必须流式 | 无（只暴露既有字段） |
| 2 | `src/runtime/mod.rs` | ⑤ `init_core` 由 `pub(crate)` 改为 `pub`，并按 `ListenMode::Disabled` 跳过监听；⑥ 日志安装从 `init` 移进 `init_core`（否则直接调 `init_core` 的调用方拿不到任何日志） | 无（`init` 行为不变） |
| 2 | `src/server.rs` | 新增 `ListenMode::Disabled` 变体；`serve()` 对该变体返回错误（正常路径不会到达） | 无 |
| 2 | `src/device/mod.rs` | 新增 `pub async fn persist()`（3 行）：显式触发一次 `save`，用于密钥刚就绪时立刻把明文池迁移成加密 | 无（只是把 `save` 暴露出来） |
| 6 | `src/device/mod.rs` | 新增 `pub async fn devices()`（5 行）：返回池内设备的副本，供管理页展示 | 无（只读拷贝，`secret_key` 由调用方脱敏） |
| 增量 | `src/endpoints/video.rs` | `apply_cenc_index` 由 `pub(crate)` 改为 `pub` | 无（同一实现；上游只在同 crate 的 `server.rs` 里调用，本项目的 `fqapi-server` 需要跨 crate 流式解密） |
| 增量 | `src/endpoints/video.rs` | 解密输出把 `senc` / `saiz` / `saio` 一并 blank 成同尺寸的 `free`（新增 `blank_box`）。上游只 blank 了 `sinf`，但这三个盒子描述的仍是密文，严格解析器（mediainfo 等）会据此误判文件仍加密 | 无（尺寸不变，`stco`/`co64` 偏移全部有效；索引在打补丁前从磁盘上的密文构建，不受影响） |
| 增量 | `src/server.rs` | `handler()` 里的 `use crate::api::{race_dispatch, RaceOutcome}` 改为 `use crate::runtime::…` | 无（§3.2 重命名的连带影响：上游 `5b536cf` 新增的引用要跟着改路径） |
| 增量 | `src/server.rs` | `is_port_in_use` 拆成 `#[cfg(windows)]` / `#[cfg(not(windows))]` 两个单表达式函数。上游写成一个 `if` 链 + 结尾 `false`；在 Linux 上 `#[cfg(windows)]` 臂被裁掉后它退化成 `if cond { return true; } false`，被 clippy 1.100 的 `needless_bool` 判为错误（CI 的 clippy 跑在 ubuntu） | 无（两平台行为等价） |
| 0 | `src/core_log.rs` | 删 `android_logger` 分支：`LOGCAT_TAG` 常量、`CoreLogger.android` 字段、`new()` 中的初始化、`log()` 中的镜像、`flush()` 中的转发；文档注释同步 | **有**：不再镜像到 logcat（服务端没有 logcat） |
| 增量 | `src/upstream/playback_routes.rs` | 新增只读的 `door_snapshot()` 与 `DoorStatus`，供 `/metrics` 报告播放门健康度。遍历 `routes()` 而非健康表，所以从未被探测过的门也会列出（否则刚启动的进程会显示成「所有门都失败」） | 无（只读快照，不参与门的选择与冷却） |
| 增量 | `src/endpoints/base.rs` | 删除三个常量：`HOST_FQNOVELB`（与 `HOST_FQNOVEL` 同值，唯一使用处改指后者）、`HOST_READING_SNSSDK` 与 `HOST_FANQIENOVEL`（全工作区零使用） | 无（`HOST_FQNOVELB` 的请求 URL 逐字节不变；另两个从未被引用） |
| 增量 | `src/upstream/mod.rs` | `pub use playback_routes::{door_snapshot, DoorStatus};` —— 模块本身仍是 `pub(crate)`，只把这两项导出到 crate 外 | 无 |
| 4 | `src/core_log.rs` | `log()` 写完文件后把同一行 `println!` 到 stdout（3 行） | **有**：容器只采集 stdout，否则 `docker logs` 里看不到任何核心诊断 |
| 增量 | `src/core_log.rs` | stdout 镜像改为终端呈现层：级别颜色（E 红/W 黄/I 青/D 暗，`NO_COLOR`/`TERM=dumb`/非 TTY 自动关，Windows 启用 VT 处理）+ 连续重复行折叠 `[xN]`（10 秒强制汇总）；新增 `color_enabled`/`paint`/`print_terminal_tagged`/`log_access`/`flush_terminal` 供 server 横幅与 HTTP 日志共用同一终端 sink：core/HTTP 统一 term 风格行形 `[级别] <iso> core:|access: 消息`、来源着色、单锁串行打印防交错乱序；HTTP 另落盘 `access.log`（与 `rust.log` 分开、同轮换，plain 全量无 ANSI 不折叠）。`rust.log` 文件副本保持 plain 全量与 Dart 解析形状不变 | **有**：终端上重复行不再逐条刷屏、级别/来源带颜色、两流同窗交错；访问日志新增落盘文件 |
| 0 | `Cargo.toml` | 删 `flutter_rust_bridge`、`android_logger`、`[build-dependencies] cc`、`crate-type` 改为 `["rlib"]`；第 8 批恢复 `reqwest` 的 `socks` feature 与 `[target.'cfg(any(windows, target_os = "linux"))'.dependencies] reqwest/blocking`（`network.rs` 需要） | 无 |
| 0 | 根 `Cargo.toml` | 新增 workspace；`[profile.*]` 从成员清单移到根（Cargo 只认根 profile） | 无 |
| 增量 | `src/config.rs` | 删掉 `the_shipped_config_json_still_parses`：上游读 APK 资产 `../assets/config/config.json`，而本项目没有随仓库发布的配置文件（`data/` 是运行时目录，被 `.gitignore` 忽略，CI 检出后不存在）。同一份默认配置的解析已由 `an_absent_upstream_section_falls_back_to_the_previous_constants` 覆盖；"首次启动写出的配置仍能解析"移到 `crates/fqapi-server/src/main.rs` 的 `the_seeded_config_parses`，直接解析 `prepare_data_dir` 写出的文件 | 无（守卫从"读一个不存在的文件"改为"解析真正写出的文件"） |
| 增量 | `src/lib.rs` | 加 `mod network;`（上游写在 `pub mod json;` 之后，同一位置） | 无（模块私有，同上游） |
| 增量 | `src/network.rs` | `Policy::configure_blocking` 加 `#[allow(dead_code)]` 与一行注释 | 无（唯一调用方 `desktop_fetch` 未搬，服务端永远不走 blocking 客户端） |
| 独立维护 | `src/endpoints/video.rs`、`src/endpoints/base.rs` | 新增 `series_batch` handler、参数解析与 body 构造（`series_id` 逗号字符串 + 同单条的 `biz_param`，2026-12-13 真实验证 code=0；`series_ids` 数组/字符串、`series_id` 数组均被上游拒绝）、`multi_video_detail_url()` | **有**：新增批量详情路由 |
| 独立维护 | `src/endpoints/comments.rs`、`src/endpoints/router.rs` | 新增段评正文 `paragraph_reviews` handler 与 `paragraphs/{para_id}/comments` 路由：直查 comment/list（group_type=15、comment_source=2、comment_type=1、server_channel=38、para_index=段落 ID，2026-12-13 真实验证 total 与 idea 计数一致）；旧 reviews/short-reviews 计数 map 不变；2026-12-19 comment/list 整面 110001 后新增 ugc idea/comment_list 自动回退（实测 code=0）；书评/剧评同日回退 ugc novel_comment/book（实测 code=0）。契约测试为本地独有 `tests/paragraph_reviews_contract.rs` | **有**：新增段评正文路由 |
| 独立维护 | `src/endpoints/search.rs` | 新增 `search_predict` handler：上游 `GET /reading/bookapi/search/suggest/v?q=`（2026-12-13 候选试探命中，`predict/v` 均 500、`keyword` 参数名回 100103）；契约测试为本地独有 `tests/search_suggest_contract.rs` | **有**：`search/suggest` 由未实现变为可用 |
| 独立维护 | `src/endpoints/router.rs` | `match_series` 新增保留段 `batch` → `series_batch`（批量剧集详情，转发官方 `multi_video_detail`）；此前 `series/batch` 被吞成 `series_id=batch` 落单条详情，上游回 100001。路由契约测试为本地独有 `tests/series_batch_contract.rs`（含 mock 上游钉住 POST 路径/body） | **有**：新增 `GET /api/v1/series/batch`；`series/{id}` 及子路由不变 |
| 独立维护 | `src/dispatch.rs` | 账号写（2026-12-18）：dispatch 新增账号实验路径分发（`account_write::Action::from_path` 命中后转 `account_write::handle`），与既有 account library/history 特殊路径并列；开关关时 handler 回 403。handler 本体为本地独有 `src/endpoints/account_write.rs`，契约测试为本地独有 `tests/account_write_contract.rs` | **有**：新增默认关闭的账号路由（书架增删/分组、进度同步、评论发表、Cookie 个性化推荐三面，共 9 条） |
| 独立维护 | `src/endpoints/mod.rs` | 账号写：`Ctx` 新增 `account_write: AtomicBool` 与 `account_write_pacing_ms: u64` 字段，注册 `account_write` 模块 | 无（字段默认关/1000ms；开关由 fqapi-server 显式打开才生效） |
| 独立维护 | `src/endpoints/shuqi/tests.rs` | 账号写连带：测试构造 `Ctx` 时补 `account_write` / `account_write_pacing_ms` 字段 | 无（仅测试构造补字段） |
| 独立维护 | `src/endpoints/video/unsigned_get_cap.rs` | 账号写连带：测试构造 `Ctx` 时补 `account_write` / `account_write_pacing_ms` 字段 | 无（仅测试构造补字段） |
| 独立维护 | `tests/common/mod.rs` | 账号写连带：契约测试脚手架构造 `Ctx` 时补账号写开关字段（默认关）与 `account_write_pacing_ms: 0`（契约测试关限速） | 无（仅测试脚手架补字段） |
| 独立维护 | `src/sign/abogus.rs`、`src/sign/gorgon.rs` | 签名向量测试（2026-12-19）：各抽一个确定性入口 `generate_a_bogus_at` / `generate_x_gorgon_at`（调用方供随机字节与时间戳），原入口改为薄包装；向量在本地独有 `tests/sign_vectors.rs`，SM3/RC4 为标准向量，组合输出为独立 Python 转写交叉算出的快照（自证强度与两处已知参考分歧见测试文件头注释） | 无（同输入同输出，随机/时间来源不变） |
| 独立维护 | `src/runtime/mod.rs` | 账号写连带：构造 `Ctx` 时补 `account_write`（默认关）与 `account_write_pacing_ms: 1000` 字段；fqapi-server 按 `--account=write` 置位 | 无（默认关；显式开启才放行账号路由） |
| 独立维护 | `src/upstream/playback_routes.rs`、`src/upstream/mod.rs`、`tests/playback_recovery.rs` | 修负载敏感 flaky（2026-12-19）：播放门时钟新增测试专用确定性模式（每读一次前进 1ms，`use_deterministic_clock_for_tests`，生产永不启用），`reset_state_for_tests` 同步重定基；集成测试 `exclusive()` 显式启用。失败先后顺序保留（后失败时间戳更大），但冷却窗口不再随宿主机真实耗时过期 | 无（生产仍走真实单调时钟；仅测试进程内的门冷却判定改为确定性） |

| 独立维护 | `src/sign/v5.rs`、`src/endpoints/video.rs`、`tests/playback_recovery.rs`、`tests/video_codec_gate.rs` | 短剧播放对齐 Novel Sound core +217（2026-12-19，预编译 core 字符串 diff + 反汇编逐字段实证）：V5 UA `com.phoenix.read/73932`→`74332`（与 query 版本 7.4.3.32/74332 对齐）；model 门 path `/novel/player/video_model/v1/`→`/novel/player/multi_video_model/v1/`，pooled 门 query `resolution`/`dpi` `1312*2848`/`480`→`1920*1080`/`280`（+217 中旧串消失、与 anon 门共用常量，强推断）；model 门请求体由单集形（`video_id`/`content_type: 1004`、`video_platform: 3`、`source: 9`、`from_video_id`）改为 mixed-map 形（`mixed_video_id_map: {"1004": [vid]}`、`video_platform: 1024`，保留 `device_level: 3`，无 `dr_scene`/`disable_video_relate_book`），mock/单测同步；第三轮续查：pooled 门签名全信封化（新增真 x-gorgon/x-argus/x-ladon，aid 8662、argus license、大写 stub、install_id 进 bean field 16），anon argus/ladon 假值换真值，pooled medusa 扩成 anon enhanced 形且 FLAGS 改零（anon 同步），model host 顺序对调 c 先 a 后（`src/upstream/playback_routes.rs` 同步） | **有**：model 两门改走 multi 路径与 mixed-map 请求体且尝试顺序对调，五门签名信封与 medusa 形态变化，V5 请求 UA 版本段变化 |
| 独立维护 | `src/endpoints/content.rs`、`src/upstream/client.rs`、`src/endpoints/base.rs`、`src/sign/v5.rs` | 章节信封（2026-12-19 实测）：reader/full 与 batch_full 改 aid=8662/7.4.5.32 袋（channel vivo_8662_64）+ x-gorgon/x-helios/x-medusa 全信封（medusa field21=312 与 74532 配对，anonymous_medusa 版本名参数化）；多章 batch 上游 content="Invalid" 透传；2026-12-20 单章同守卫（出版书哨兵走 full→DH 回退、crypt_status=2 明文直通），digg 补 service_id 缺省 1（实测仍未生效）。画像事实引 superhuluwa/hongguoTV（GPL-3.0）与 POf-L 公开 Issue，代码自写 | **有**：章节正文/batch 上游请求画像与签名头变化 |

| 独立维护 | `src/endpoints/comments.rs`、`src/dispatch.rs`、`src/endpoints/mod.rs`、`src/endpoints/base.rs`、`src/upstream/client.rs`、`tests/playlet_interaction_contract.rs`、`tests/upstream_retry.rs` | 登录绑定写（2026-12-20 实测上游无登录态拒绝剧评/弹幕/回复/digg）：四面随 `--account=write` 门控、注入已保存 Cookie（内部 param，调用方 query 剥离）、参数本地有界、非幂等写 `no_retry` 只尝试一次（瞬时重试与设备替换均跳过）；剧评 score 默认 5（不带/0 实测 103001，5 code=0）。段评回复走本地独有 account_write（15/1/8，2026-12-20 实测 code=0） | **有**：四面默认关、无 Cookie 本地拒绝、超界本地 400、失败不自动重发 |
| 独立维护 | `src/endpoints/comments.rs`、`tests/paragraph_reviews_contract.rs`、`tests/response_fixtures.rs`、`tests/fixtures/ugc_paragraph_comments.json`（均 local_only） | 段评回退信封归一化（2026-12-24）：legacy `data.comments[]` 逐条原样装入主路由形状 `data.data_list[].comment` 并合成 `common_list_info`（cursor 空、offset/next_offset、total 仅 legacy 自带时透传、has_more 满页判定），回退也失败保留主错误，`book_reviews` 的 `group_type=15` 分支走段评回退不再错落书评回退。行为规格参考 ui70/novel-core `a99b699`（GPL-3.0）的回退重塑思路，独立实现未抄代码；请求侧保持 2026-12-19 实测配方不换上游配方。comments.rs 原已是 deviates，计数不变 | **有（破坏性）**：段评回退响应不再透传 `data.comments[]`，与主路由同形；回退失败改回主错误 |
| 独立维护 | `src/device/mod.rs`、`src/dispatch.rs` | 设备补池失败退避 + ready 计数（2027-01-02 上游审计跟进）：自动补池失败指数退避封顶 60 秒、成功清零，`status()` 暴露 `retry_after_seconds`；`usable()` 要求 `secret_key` 恰 32 位十六进制，`count()`/`status()`/health `devices` 改报可用数，补池需求按可用数算。行为参考 ui70/novel-core `3907382`（GPL-3.0），独立实现未抄代码；device/mod.rs、dispatch.rs 原已是 deviates；`tests/device_pool.rs` 断言随 ready 计数语义更新，由 identical 转 deviates（identical 63→62、deviates 44→45） | **有**：注册失败不再每请求重试；health `devices` 语义改为可用设备数 |
| 独立维护 | `src/endpoints/account_library.rs` | Cookie 探测可测性（2026-12-20）：书架采集 origin 对齐 account_write 的 `account_origin_override` 测试接缝（生产不设、仍走真实 origin），使管理页手动粘贴 Cookie 保存后的只读 shelf_list 探测可走 mock 全链测试 | 无（生产 origin 不变） |
| 独立维护 | `src/endpoints/manga.rs` | 漫画解密优先（2026-12-20 实测：reader/full 主路正文变 materials 明文 web_uri、无 key，novel DH 正文仍带 picInfos+encrypt_key 且 AES-256-GCM 解密真实验证通过）：materials/空下载时先经 novel DH 解密落地 `/src/img_`，失败回退远程直链 | **有**：漫画通常返回本地 `/src/img_` 而非远程 URL，多一次 DH 请求 |
| 独立维护 | `src/endpoints/manga.rs`、`src/endpoints/manga/download.rs` | 漫画页完整性（2027-01-02 上游审计跟进）：逐页 CDN 网关/传输失败有限重试（整章共享预算）、缺页响应带 incomplete/missing_pages/total_pages 不再静默变短、skeleton 保位置与缺口计数、缓存命中验长度、HEIC/HEIF 识别。完整性语义借鉴 ui70/novel-core 091b502/33c13a8 等漫画提交（GPL-3.0），代码自写 | **有**：缺页章节响应新增 incomplete/missing_pages/total_pages 字段，完整章节形状不变 |
| 独立维护 | `src/endpoints/manga.rs` | 漫画主路修复（2027-01-02，含 tests/manga_end_to_end.rs 转 deviates 实测：老袋 reader/full+batch_full version_code=66.9 上游回空 body 致 500）：novel DH picInfos 解密落地升主路，空/解析/传输失败回退 full/mget 同章副本（picInfos 或 materials 远程链接，须带 book_id），明确拒绝信封透传不回退，老袋请求删除 | **有**：漫画章节恢复可用；无 book_id 且 DH 失败时明确报错；api_type 忽略 |

| 独立维护 | `src/core_log.rs`、`src/dispatch.rs`、`src/endpoints/account_write.rs`（local_only）、`src/endpoints/account_library.rs`、`src/endpoints/account_history.rs`、`src/endpoints/comments.rs`、`src/endpoints/content.rs`、`src/endpoints/manga.rs`、`src/endpoints/audio.rs`、`src/endpoints/shuqi/toc.rs`、`src/endpoints/video.rs`、`src/upstream/client.rs`、`src/upstream/http.rs`、`src/upstream/cm.rs`、`src/upstream/playback_trace.rs`、`src/device/register.rs`、`src/device/mod.rs` | core 日志审计全修（2026-12-24，P1+P2）：dispatch 信封嗅探业务码（只打日志不改透传）、账号三路由补失败日志（code:0 包装不变）、400/500 分级与 error 档；http 错误串 `without_url` 去完整 URL/query、register 响应体改信封摘要、`{secret_key}` 占位告警；core_log 消息净化（ESC/CR/LF）、install 失败终端兜底、轮换失败截断兜底、文件/终端同锁同时间戳（Z）、折叠定时 flush、`RUST_LOG` 开 debug；重试/换设备/回退结构化 warn、漫画 debug 升 warn；取流 trace 降 debug 治理 info 量。新增 7 个 deviates（identical 77→70、deviates 30→37） | **有**：日志面变化（业务拒绝/回退/重试可见、trace 默认不再刷屏、错误串不再带 URL）；接口响应语义不变 |
| 独立维护 | `src/endpoints/video.rs` | 视频 variants 可选字段（2026-12-24）：`mode=stream` 的 `variants[]` 每档纯增可选 `backup_urls` / `bitrate_bps` / `size_bytes`。行为规格引 ui70/novel-core `30c3a69` + `3206f64`（GPL-3.0，2026-12-24 +217→+224 审计第 2 项），实现独立自写、未抄上游代码：backup 取同档 `backup_url` / `backup_url_1` 经与主 URL 相同解密后，仅主 URL 为 https 且备用链为 https、无 userinfo、无非默认端口、无 fragment、与主 URL 及彼此解析后不等价时下发（2026-12-25 按 ui70/novel-core 校验收紧，显式默认端口 `:443` 仍放行），原始签名串原样转发不重序列化；码率（`bitrate` / `real_bitrate`，`video_meta` 优先）与大小（`size` / `file_size` / `video_size` / `data_size`，同优先序）只认完整正整数（整数 JSON 数或纯数字串，前缀解析不复用，`1.6Mbps` 不下发），坏值回退同组别名、全坏或缺失整字段省略。`video.rs` 本已是 deviates，基线计数不变 | **有**：variants 纯增可选字段，缺失时行形状与旧版一致，旧客户端忽略即可 |

| 独立维护 | `src/endpoints/util.rs`、`tests/related_cdid_contract.rs`（local_only） | `{cdid}`/`{openudid}` 占位符还原（2026-12-24）：`restore_placeholders` 此前只还原 device_id/install_id/secret_key，related 把 `cdid={cdid}` 放进参数袋经 `encode_query` 编码后 `substitute_device` 匹配不到、一直发百分号编码的假 cdid（签名自洽静默错误）；现补齐五占位符还原，非占位符花括号仍转义。缺口由 ui70/novel-core 提交 `52254d9`（GPL-3.0）同款修复指出，实现与测试（util 单测 + related mock 契约）自写、未抄代码。新增 1 个 deviates + 1 个 local_only（identical 70→69、deviates 37→38、local_only 18→19） | **有**：related 上游 query 的 cdid 改为池内设备真实值；其余路由参数袋若带 `{openudid}` 同步受益，响应形状不变 |

| 独立维护 | `src/endpoints/book.rs`、`src/endpoints/router.rs` | 批量只读 `chapter_infos`（2026-12-24）：协议事实引 ui70/novel-core（GPL-3.0）提交 `8828951` 的静态审计——官方 `directory/all_infos/v` 50 章/片，DeviceSigned + reading724 参数袋 + Cronet 头 + cdid；实现独立重写，未抄上游代码或字面值。与上游有意不同：总上限 100 个 id（≤2 片、顺序请求，上游无总上限）、不发送 `klink_egdi`（实机 code=0 证明可省）、参数白名单本地校验（纯数字、去重保序、超限 400）、部分片失败保留成功片并标记 `partial`/`failed_slices`、`data` 非数组/对象或片间形状不一致显式记失败不静默丢。`infos` 为静态保留段先于 id 段拦截。契约测试为本地独有 `tests/batch_read_contract.rs`（mock 上游）。**实机状态**：`chapters/infos` 2026-12-24 code=0 已验证，capabilities 签名路由表暂不登记。同批的 `books/batch`（官方 `bookapi/multi-detail/v`）多配方（单数 `book_id`+五固定参数、params 三 host 回退、批准抄入的 `klink_egdi`）与已保存 Cookie 注入后上游仍空响应，已于 2026-12-25 砍除（路由显式 404、klink 常量与 stored-cookie 特殊处理一并移除，登录绑定写注入保留） | **有**：新增 `GET /api/v1/chapters/infos`；`books/batch` 不存在（404）；单本/单章路由不变 |

| 独立维护 | `src/endpoints/account_bookmark.rs`、`tests/account_bookmark_contract.rs`（均 local_only）、`src/dispatch.rs`、`src/endpoints/mod.rs` | 账号书签/划线/笔记 + 划线历史（2026-12-26）：配方来自官方 com.dragon.read 7.4.7.32 APK 静态分析（dex 中 KMP RPC 路径字符串 `$GET/$POST /reading/reader/bookmark/list|personal_list|add|del|del_book|sync/`、`$GET /reading/bookapi/excerpt/history/v:version/`，请求模型字段/@SerializedName/枚举值；只取接口事实、未抄代码）。只读三面默认开启、写四面随 `--account=write` 门控并与 account_write 共用串行+pacing 门（`ACCOUNT_GATE` 上提为 pub(crate) 共享，`numeric`/`valid_cookie` 同步共享）；参数本地有界（limit 1..100 默认 20、offset ≤100000、条目 ≤20、id 列表 ≤100、枚举只接受官方值、notes ≤500 字/para_content ≤2000 字），不接受 `item_info`/`position_info_v2` 嵌套回显结构；history 官方请求零字段故不接受分页参数。新增 2 个 local_only（local_only 20→22，identical/deviates 不变）。2026-12-26 真实账号实测：只读 list/personal-list code=0、add/delete 与 sync add 侧闭环（position_info_v2 服务端派生）；excerpts/history 上游恒 101116 判定坏/已下线、sync del 侧 no-op、delete-book 未测 | **有**：新增 7 条 account 路由（3 只读默认开、4 写默认关） |
| 独立维护 | `src/endpoints/video.rs` | 短剧 `codec_fallback=1` 换 AVC（2026-12-25）：解码失败客户端带参重请求时强制 generic AVC ladder（fallback URL 字段级改写 `codec_type=3`、去 `encode_user_tag`），兼容性优先选流，`variants[]` 每档新增固定字段 `codec`；拿不到 AVC 保持原选流。行为规格引 ui70/novel-core `04329a5`+`cec451c`+`3a22ba4`（GPL-3.0），独立实现。`video.rs` 本已是 deviates，基线计数不变。已真实探测验证：一集回 h264 1080P、一集无 AVC 时保持原选流 | **有**：新增可选参数与 variants 字段，不带参行为不变 |
| 独立维护 | `src/endpoints/account_library.rs`、`src/endpoints/account_write.rs`（local_only）、`tests/account_write_contract.rs`（local_only） | 订阅/催更 + 短剧书架（2026-12-26）：只读面进 library resource（subscribe_list/urge_get/video_shelf_list/video_shelf_info），写面三条默认关闭须 `--account=write`（subscribe/delete、urge/add、video-shelf/update，串行 + 1 秒 pacing、参数本地有界、订阅删除 all_select 写死 false）。配方源自官方 APK 7.4.7.32 静态事实（RpcOperation 路径、请求模型 SerializedName 字段、枚举值与调用点赋值，只取接口事实、实现自写、未抄代码）；`video/episode/add|del` 与 `video/series/upsert` 为创作者上传面不做。两文件本已是 deviates/local_only，基线计数不变。2026-12-26 真实账号实测：只读四面 code=0、video-shelf/update 闭环验证；subscribe/delete、urge/add 未测 | **有**：新增 4 个只读 resource 与 3 条默认关闭的账号写路由（文档路径 88→91） |

| 独立维护 | `src/endpoints/account_library.rs`、`src/endpoints/account_write.rs`（local_only）、`tests/account_write_contract.rs`（local_only） | 追更/书架辅助/阅读进度面（2026-12-26）：library 新增 6 个只读 resource（chase_list/chase_shelf/shelf_check/shelf_panel/progress_recent/progress_read_items），account_write 新增默认关闭的 chase/update 单本写面。配方事实引官方 App com.dragon.read 7.4.7.32 静态检查（RpcOperation 注解路径/方法 + 请求模型 SerializedName 字段；只取接口事实、未抄代码、未运行 App）；APK 字符串 `/bookshelf/count|exist` 经引用点核查为 App 本地 WiFi 传书服务器（DragonServer）路由而非上游接口，故不实现。两文件本已是 deviates/local_only，基线计数不变。mock 契约测试钉住形状；2026-12-26 真实账号实测六个只读 resource code=0、chase/update toggle+恢复（book_type 须 JSON 数字） | **有**：新增 6 个只读 resource 与 1 条默认关闭的账号写路径（文档路径 87→88） |

| 独立维护 | `src/endpoints/discovery.rs`、`tests/discovery_contract.rs`（均 local_only）、`src/endpoints/router.rs`、`src/endpoints/mod.rs`、`src/endpoints/account_write.rs`（local_only） | P2 分类/榜单+书单+书籍辅助（2026-12-26）：19 条只读（category list/newbooklist/newlist/daily-ranklist/landing/cell/video-info/booklist、ranklist random/sequence、ugc booklist/get、detail rank/related_book、book_update/query、book_extra、last_page/detail、good_comment/book、widgets/book、bookname）+ 3 条书单账号写（booklist add/info/update/relation/update，随 --account=write 门控）。上游路径为官方 7.4.7.32 APK dex 字符串静态事实（未运行、未抄代码）；参数按 APK 请求模型映射、本地有界，mock 契约钉住形状。2026-12-26 真实探测复核：list/daily-ranklist/landing/video-info/name 等 code=0；newlist 101101、cell/rank 100103、good-comments 101116、书单 add 404 为上游坏面/已下线如实标注，书单 info/relation 未测。新增 2 个 local_only（local_only 22→24），router/mod/account_write 原已登记、计数不变 | **有**：新增 22 条本地路径（文档 91→113、注册 API 57→76）；`category` 未知尾段由原先落分类首页改 404，`rank/random|sequence` 为保留段不再作 rank_id |

| 独立维护 | `src/endpoints/media_extra.rs`、`tests/media_extra_contract.rs`（均 local_only）、`src/endpoints/router.rs`、`src/endpoints/mod.rs`、`src/endpoints/audio.rs` | 漫画增强 + 听书/TTS 增强十一面（P2 #16/#17，2026-12-26）：上游路径事实来自 Maicy 本机 fanqie.apk 7.4.7.32 静态逆向报告（只抽 dex 字符串路径、未运行、未抄代码）——`comic_tab/comic_detail/`、`reader/comic/conf/`、`reader/multi_full_image/`、`reader/book/recommend_comic/`、`bookapi/audio/batch_play|playurl/`、`reader/ttsinfo/`、`media/streamtts/item|template/`、`reader/font/get|get_font_types/`；参数按 APK 请求模型映射（`book_id`/`item_id(s)`/`tone_id`），reading724 参数袋 + DeviceSigned；2026-12-26 真实探测漫画四面/batch-play/ttsinfo/streamtts-template/font-types/playurl（真实 tone_id）code=0，streamtts/item 真实 tone 回 102034、reader/font 未验证，响应透传信封（播放类三面复用 audio.rs 的 `key_hex` 补丁，形状不符 no-op；audio.rs 仅两函数改 `pub(crate)`）。本地有界校验（id 纯数字 ≤19 位、批量去重保序 ≤20、分页有界、超界 400）、参数白名单、不注入 Cookie；router 保留段先于 id 段拦截。新增 2 个 local_only（local_only 24→26），identical/deviates 计数不变 | **有**：新增 11 条本地路由（文档路径 113→124、注册 API 76→87）；既有漫画/听书路由不变 |

| 独立维护 | `src/endpoints/interact.rs`、`tests/interact_video_contract.rs`（均 local_only）、`src/endpoints/router.rs`、`src/endpoints/mod.rs`、`src/dispatch.rs`、`src/endpoints/comments.rs` | 互动小说 + 短剧增强（P2 #19/#20，2026-12-26）：上游路径引 7.4.7.32 APK 静态字符串审计（`interact_novel/list|conf|multi_info`、`interactive/series[/point|/backpack_panel|/ad_strategy|/action|/progress/reset]`、`video_tab/continue_watch_ab|video_recommend_book`、`reader/related_video`、`feedback/video_info`），只取接口事实、未运行 APK、未抄代码；参数按请求模型映射且本地有界（id 纯数字、offset/count/book_ids/action_type 本地限界，超界 400 不打上游），mock 契约钉住形状。2026-12-26 真实探测：列表/conf/multi-info/continue-watch-ab/recommend-book/related-video code=0；普通剧 interactive/point/backpack/ad-strategy 与 feedback-info 回 101116/100103，无合法互动剧集 id、互动成功路径与 action/进度重置未真实验证。只读 11 条 DeviceSigned + reading724 参数袋转发；互动 action/进度重置为登录绑定写（dispatch 双名单登记，shell 随 `--account=write` 门控 + 注入已保存 Cookie、POST only、`no_retry`、与剧评写共用串行限速与 Cookie 校验 helper，comments.rs 五个 helper 提为 `pub(crate)`）。`videos/continue-watch-ab` 为保留段不落取流，互动未知子段显式 404 不落剧集详情。新增 2 个 local_only（local_only 26→28），identical/deviates 计数不变 | **有**：新增 13 条路径（文档路径 124→137、注册 API 87→100），其中 2 条默认关闭的登录绑定写 |
| 独立维护 | `src/endpoints/reader_tools.rs`（local_only）、`src/endpoints/account_write.rs`（local_only）、`src/endpoints/mod.rs`、`src/endpoints/router.rs`、`tests/reader_tools_contract.rs`（local_only） | 阅读器工具（P2 #18，2026-12-26）：只读词典/书卡/高亮三面（设备签名）+ 账号写 correction/typo/unlock/read-end 四面（`--account=write` 门控、串行限速，unlock 可能消耗权益）。上游路径/方法引 fanqie.apk 7.4.7.32 静态字符串（只取接口事实，未运行、未抄代码）；参数本地有界（id 纯数字正数 ≤19 位、word ≤64 字、text ≤500 字、para_index ≤100000），mock 契约钉住形状。2026-12-26 真实探测：只读三面 code=0、typo code=0、read-end 101115 达业务层未落账；correction/unlock 未测。新增 2 个 local_only（local_only 28→30，identical/deviates 不变） | **有**：新增 7 条文档路径（137→144）；写面默认关 |

| 独立维护 | `src/endpoints/search.rs`、`src/endpoints/router.rs`、`src/dispatch.rs`、`tests/search_ai_contract.rs`（local_only） | P2 #11 AI 搜索 + #12 搜索增强（2026-12-26）：20 条新路由转发官方 `bookapi/search/{full_content,reader_content,after_read,hot-tag,topic/suggest,vision,baike_landing,user-info}/v:version/`、`ai_search_stream/{common,conversation_info,get_latest_messages,load_more_messages,post_chat_event,im_chat_event,clear_messages,delete_chat_message_range,update_chat_message_feedback}/v:version/`、`ai_answer_card_stream/v:version/`、`bookapi/ai_dict/{guess_your_query,content_feedback}/v:version/`。路径/方法事实引 fanqie.apk 7.4.7.32 静态注解字符串（`common`/`im_chat_event`/`ai_answer_card_stream` 无方法注解，GET/POST/POST 为推断），未抄代码。2026-12-26 真实探测：reader-content/after-read/hot-tag/topic-suggest/user-info/ai-common/guess-query/content-feedback/answer-card（补齐必填组合）code=0；full-content 404、baike 101116、post-chat-event HTTP 400 为坏面如实标注，vision/会话类无合法 id 未测。参数按请求模型映射（GET query / POST JSON body），白名单有界校验、超界 400 不打上游；上游 POST 面入 `DEVICE_BOUND_POST_APIS`（GET 405、capability/token 门控；不注入 Cookie 故不绑 `--account=write`，shell 账号门控只认登录绑定写子集），写面 `no_retry`；流式三面整包聚合 SSE/NDJSON 为 `data.events[]`（现有架构无增量透传通道，限制写进 API.md）。search/router/dispatch 原已是 deviates，计数不变；新增 1 个 local_only 测试（local_only 30→31） | **有**：新增 20 条文档路径（144→164）；既有搜索路由不变 |

| 独立维护 | `src/endpoints/comments.rs` | 段评回复头像兼容（2026-12-27）：`comment_replies` 在 `comment_source=503` 时 query 画像降 `os_api` 36→28、`os_version` 16→9，避免上游按新 Android 画像下发 HEIC 头像导致客户端裂图；501 书评回复不变。行为规格参考 ui70/novel-core `ed9fc40`（GPL-3.0），独立实现未抄代码；段评列表面未动（上游未改、无实测证据）。comments.rs 原已是 deviates，计数不变 | **有**：段评回复头像 URL 格式改 JPEG/PNG，响应形状不变 |

| 独立维护 | `src/endpoints/comments.rs`、`tests/book_series_comments_fallback.rs`（local_only） | 书评/段评回复 cursor 分页（2026-12-31）：`comment_replies` 透传上游不透明 `cursor`（本地有界校验 ≤512、无空白/控制字符，超限 400 不打上游），非空时写入 body 且 `business_param.need_count=false`，首页面不带 cursor 字段、need_count=true，与旧请求形状一致。行为规格参考 ui70/novel-core `16f1e47`（GPL-3.0），独立实现未抄代码；mock 契约钉住首页面/翻页/超限三态；2026-12-31 维护者实机真实翻页验证（cursor 1→2，total 157）。comments.rs 原已是 deviates，测试文件原已是 local_only，计数不变 | **有**：回复列表可翻页，响应形状不变 |

| 独立维护 | `src/endpoints/router.rs` | 删除上游遗留死路由 `articles/{item_id}` → `toutiao_article`（2026-12-26）：从未注册 handler、恒 `404 unsupported api type`，维护者决定删除而非实现；router 分支与契约测试用例移除，`scripts/check_api_doc.py` 的 `KNOWN_UNIMPLEMENTED` 清空。router 原已是 deviates；契约测试删死路由用例后由 identical 转 deviates（identical 68→67、deviates 39→40） | **有**：`GET /api/v1/articles/{item_id}` 不再存在（未知路径 404）；文档路径 164→163 |
| 独立维护 | `src/endpoints/discovery.rs`、`tests/discovery_contract.rs`（均 local_only）、`src/endpoints/router.rs`、`src/endpoints/book.rs` | 阅读器策略 `reader_strategy`（2026-12-31）：新增 `GET /api/v1/books/{book_id}/strategy` 转发官方 `reader/strategy/v`（c 机、DeviceSigned + reading724 参数袋 + Cronet 列表头 + cdid 占位符，完结页推荐开关 `data.book_end_strategy.enable_recommend`，响应原样透传）。配方事实引 ui70/novel-core `reader_strategy`（rust/src/endpoints/book.rs，GPL-3.0）静态审计，独立重写未抄代码；与上游有意不同：不发送 `klink_egdi`（chapters/infos 2026-12-24 实机 code=0 已证明列表面可省，常量已移除不重新引入）、book_id 纯数字有界校验（1–19 位正整数，非法本地 400 不打上游，上游仅判空）。`novel_detail_headers` 由私有改 `pub(crate)` 供 discovery 复用同一套 Cronet 头。mock 契约钉住 method/path/query/头与无 klink_egdi；2026-12-31 维护者实机 code=0（enable_recommend=true），省 klink 在此面成立。discovery/契约测试原已 local_only、router/book 原已 deviates，基线计数不变（identical 67 / deviates 40 / local_only 31） | **有**：新增 1 条只读路径（文档 163→164、注册 API 123→124）；既有路由不变 |

| 独立维护 | `src/sign/gorgon.rs`、`src/sign/v5.rs` | V5 gorgon 风险标志清零（2026-12-31）：`generate_v5_gorgon` 前缀的 legacy risk flags `0x40,0x01` 改 `0,0`，与已清零的 medusa FLAGS 对齐；番茄上游 2026-12-02 收紧后拒绝这两个标志、播放门回 HTTP 200 空 body，行为规格参考 ui70/novel-core `bc7b9ed`（GPL-3.0），独立实现未抄代码。legacy `generate_x_gorgon` 未动（仅设备注册用，上游亦未改）。v5.rs 测试向量同步（`840434124001…` → `840434120000…`）。两文件原已是 deviates，基线计数不变。2026-12-31 维护者实机短剧取流验证通过 | **有**：播放/章节信封的 x-gorgon 前缀标志字节清零，响应形状不变 |
| 独立维护 | `src/sign/argus.rs` | argus bean 子消息 23 字段 1（device_type）取 query 真值（2026-12-31）：此前写死 `NX551J`，与播放 query 的 `PGT-AN10`、reading724 袋的 `25053RT47C` 等各袋画像不一致，信封自相矛盾；现从 query_string 解析 `device_type` 非空则用之，缺失/为空回退 `NX551J`（registerkey 袋无此字段，行为不变）。行为规格参考 ui70/novel-core `bc7b9ed`（GPL-3.0），独立实现未抄代码；单测钉住真值/回退/dragon_device_type 不误匹配。argus.rs 由 identical 转 deviates（identical 67→66、deviates 40→41）。2026-12-31 维护者实机验证搜索/评论/详情/取流均 code=0 | **有**：所有带 device_type 的签名请求 x-argus bean 设备型号改为与 query 袋一致；响应形状不变 |

| 独立维护 | `src/endpoints/home.rs`、`src/endpoints/router.rs`、`tests/progress_recommend_contract.rs`（local_only） | 继续阅读推荐 `progress_recommend`（2026-12-31）：新增 `GET /api/v1/recommend/read-progress` 转发官方 `read_progress/recommend/`（c 域、DeviceSigned、reading724 参数袋 + cdid、`landing_tab_type` 默认 16、`client_ab_group=1`、`latest_launch_time` 秒级缺省当前时间，匿名可拉、响应透传）。配方事实引 ui70/novel-core（GPL-3.0）`rust/src/endpoints/home.rs` 静态审计，独立实现未抄代码；与上游有意不同：不发送 `klink_egdi`（chapters/infos 已实机证明可省、常量已移除）、`landing_tab_type` 本地限 0–100、`latest_launch_time` 限 2000–2100 年间纯数字秒级值，超界 400 不打上游。mock 契约测试钉住 method/path/query 与无 klink；2026-12-31 维护者实机 code=0，省 klink 在此面成立。home.rs 由 identical 转 deviates（identical 66→65、deviates 41→42），新增 1 个 local_only 测试（local_only 31→32），router 原已是 deviates | **有**：新增 `GET /api/v1/recommend/read-progress`（文档路径 164→165、注册 API 124→125）；既有 recommend 路由不变 |

| 独立维护 | `src/sign/v041003.rs`（local_only）、`src/sign/mod.rs`、`src/sign/v5.rs`、`src/sign/gorgon.rs`、`src/device/register.rs` | 主链签名 v04.10.03 profile（2026-12-31）：`FQ_SIGN_PROFILE=v041003` 可选启用 APK 7.4.7.32 新 6 头信封（短 argus/gorgon/helios/短 ladon/medusa，license 1394812046、fanqie SIGN_KEY、marker 0x99），配方来自维护者 fanqie-apk 逆向成果（libmetasec_ml.so v04.10.03 Unicorn 仿真 4/4 样本逐字节复现），独立实现；medusa 信封层与播放 profile 共用 `medusa_envelope`（播放输出逐字节不变），设备字段接真实 profile。缺省旧签名不变（仅作回退），未切默认。第三轮全覆盖（fanqie-apk §9，2027-01-01）：注册 URL 带 aid 同走 6 头（无注册专属链，注册样本向量钉住，registerkey stub 新 profile 下大写）；aid=8662 按 app profile 切 8662 常数（v5.rs 共用 SIGN_KEY/license/gorgon/marker，argus/ladon 全 bean，f21 按 version_name 选 369/312）；无 aid 只发 per-app X-Neptune 常量 + 大写 stub。8662 旧袋与新注册流程待真实请求验证。黄金向量钉住 5 头与 medusa 信封；2026-12-31~2027-01-01 沙箱真实请求三轮全 code=0（含账号面）。x-ladon 掩码 M 已定案（2027-01-01 维护者确认）：本地熵无唯一正确值，按结构公式随机 19-bit V + p 交替生成，不再逆 PRNG；POST gorgon body 段（推断 md5(body)[:4]）与 device 字段映射经实测接受。medusa f13 第二轮（fanqie-apk §8）：公共尾字与 branch 5/12 已解，生产 ts ±16 秒轮询到 branch∈{5,12} 使 f13 全对，剩余 14 分支参数未逆出、被轮询绕过。f13 十六分支全解（2027-01-02，fanqie-apk §10）：family0 SHA/family1 Whirlpool 类/family2 MD5 三族纯算 byte-exact，ts 轮询退役，计数不变（实现并入既有 local_only 的 v041003.rs）。sign/mod.rs 由 identical 转 deviates（identical 65→64、deviates 42→43），新增 1 个 local_only（local_only 32→33），v5/gorgon/register 原已 deviates | **有**（仅开关启用时）：含 aid 请求的签名头换代，响应形状不变 |

| 独立维护 | `src/upstream/ecdh.rs`（local_only）、`src/endpoints/dhcontent.rs`、`src/upstream/mod.rs` | 章节内容 ECDH 路线（2027-01-02）：官方 App 7.4.7.32 dex 静态逆向（`novel/encrypt/ecdh/ECDH` secp256r1、`EncryptSetting.useECDH` Gson 名 `advanced`、设置键 `novel_encrypt_config` 默认关；只取协议事实、实现自写，见 fanqie-apk `ecdh-content-findings.md`）。`FQ_CONTENT_ECDH=1` 时图文正文面以 `advanced=1` 声明 ECDH，y 头同构（65B 未压缩点经 dh_aes_token AES-128-CBC 包裹），响应 c=1/y 点 AES-256-CBC 解密，失败回退 DH；默认 DH 不变。P-256 算术复用 num-bigint 零新依赖，服务端点 on-curve 校验。2027-01-02 真实请求 code=0 正文解密成功（连续两次、无回退）。dhcontent.rs 由 identical 转 deviates（identical 64→63、deviates 43→44），新增 1 个 local_only（local_only 33→34），upstream/mod.rs 原已 deviates | **有**（仅开关启用时）：正文面密钥交换换 ECDH，响应形状不变 |

### 3.4 与上游一致的源文件（逐字节一致）

比对基准是**已同步到的上游提交**（当前 `11f463a9`，2026-12-05；这是上游最后一个含
`rust/` 的提交，见 §1.7）。这个基准之后上游不再有 Rust 源码，那些差异属于"上游不再发布"，
不是本项目的偏离。

判定方法（blob 哈希，不受行尾符影响）：

```bash
cd crates/fqapi-core
for p in $(git -C /path/to/fqapp ls-tree -r --name-only 11f463a9 rust/src rust/tests rust/testdata); do
  rel=${p#rust/}
  [ "$(git -C /path/to/fqapp rev-parse 11f463a9:$p)" = "$(git hash-object $rel)" ] || echo "DIFF: $rel"
done
```

当前本地 `src/` 有 93 个文件：45 个 identical、37 个 deviates、11 个 local_only。
`tests/` 有 42 个文件：12 个 identical、7 个 deviates、23 个 local_only；`testdata/` 6 个文件全部
identical。identical 合计 62 个。上游 `rust/src` 共 87 个 `.rs` 文件，其中 5 个
not_ported 文件未进入本地 `src/`。

**这份一致性由 CI 强制。** `scripts/upstream-baseline.json` 按 blob 哈希钉住
`11f463a9` 的 62 个一致文件，并登记 45 个偏离、5 个不搬、34 个本地独有
（`src/runtime/mod.rs`、`src/endpoints/account_{write,bookmark}.rs`、`src/endpoints/reader_tools.rs`、`src/endpoints/interact.rs`、`src/endpoints/media_extra.rs`、`src/endpoints/discovery.rs`、`src/endpoints/video/{cache_sweep,cenc_sample_entry}.rs`、`src/sign/v041003.rs`、`src/upstream/ecdh.rs`、`tests/{account_write_contract,account_bookmark_contract,batch_read_contract,book_series_comments_fallback,discovery_contract,gzip_signature_input,interact_video_contract,media_extra_contract,paragraph_reviews_contract,parser_fuzz,progress_recommend_contract,reader_tools_contract,related_cdid_contract,response_fixtures,search_ai_contract,search_suggest_contract,series_batch_contract,sign_vectors}.rs` 与 `tests/fixtures/` 下 5 个 JSON）；
`scripts/check_upstream_blobs.py` 只凭工作树复核（不需要网络，也不需要上游检出），
在 CI 的 `api doc + client` job 里与文档契约检查并列运行。它会在四种情况下失败：
应一致的文件被改动或消失、不搬清单里的文件出现、登记的偏离消失、以及
`src/`/`tests/`/`testdata/` 下出现基线未提及的新文件 —— 新文件必须被**有意识地**归类，
否则这个锚点会悄悄失去意义。

上游删除源码之后，这是本项目唯一剩下的外部锚点，因此不再只是手动脚本。
需要重新生成基线时用 `python scripts/gen_upstream_baseline.py --upstream <本地 11f463a9 快照>`；公开上游已无 `rust/` 可 clone。
基线放在 `scripts/` 而非 `docs/`，是因为 CI 的 `paths-ignore` 忽略 `docs/**` 与 `**.md`，
而"只改基线"恰恰最该被验证。

**A. 与上游同路径但内容偏离的文件（baseline 的 deviates，共 44 个），外加改名后的
`runtime/mod.rs`（baseline 的 local_only）**：

```
src/config.rs  src/core_log.rs  src/device/mod.rs
src/device/register.rs  src/dispatch.rs  src/endpoints/account_history.rs
src/endpoints/account_library.rs  src/endpoints/audio.rs  src/endpoints/base.rs
src/endpoints/book.rs  src/endpoints/comments.rs  src/endpoints/content.rs  src/endpoints/dhcontent.rs
src/endpoints/home.rs  src/endpoints/manga.rs  src/endpoints/mod.rs  src/endpoints/router.rs
src/endpoints/search.rs  src/endpoints/shuqi/tests.rs  src/endpoints/shuqi/toc.rs
src/endpoints/util.rs  src/endpoints/video.rs  src/endpoints/video/unsigned_get_cap.rs
src/lib.rs  src/network.rs  src/server.rs
src/sign/abogus.rs  src/sign/argus.rs  src/sign/gorgon.rs  src/sign/mod.rs
src/sign/v5.rs
src/upstream/client.rs  src/upstream/cm.rs  src/upstream/http.rs
src/upstream/mod.rs  src/upstream/playback_routes.rs  src/upstream/playback_trace.rs
tests/common/mod.rs  tests/full_content_json_snapshot.rs  tests/playback_recovery.rs
tests/playlet_interaction_contract.rs  tests/router_contract.rs  tests/upstream_retry.rs
tests/video_codec_gate.rs
```

（逐文件偏离原因见 §3.3 登记表；本清单以 `scripts/upstream-baseline.json` 为准，计数 identical 60 / deviates 47 / not_ported 5 / local_only 34。）

（`runtime/mod.rs` 在上游叫 `api/mod.rs`，所以它不出现在逐字节比对的 DIFF 里，
但比对时按 §3.2 的模块名换算；`network.rs` 的偏离只有一行 `#[allow(dead_code)]`。）

**B. 上游有、本项目不搬的文件（不算偏离）**：

| 文件 | 原因 |
|---|---|
| `src/api/mod.rs`、`src/frb_generated.rs` | FFI 门面（本项目用 `runtime`） |
| `src/desktop_media.rs`、`src/desktop_fetch.rs` | 桌面播放器 / 下载器 |
| `src/network_proxy_tests.rs` | 桌面代理测试，引用了 `crate::api` |

第 8 批（§1.5）完成当时，`endpoints/{base,video,spade_vectors}.rs`、`sign/**`、
`upstream/**` 及所列测试曾与上游逐字节一致；此后 `endpoints/base.rs`、
`upstream/mod.rs` 与 `upstream/playback_routes.rs` 已成为登记偏离，以 baseline 为准。

Phase 0 时 47 个源文件逐字节一致；Phase 2 之后 `server.rs` 与 `device/mod.rs` 各有一处
小改动，降为 45 个。第 4 批之后 `video.rs`/`device/mod.rs` 的测试都移进了独立文件，
所以到第 5a 批为止**偏离文件是六个**：`lib.rs` / `runtime/mod.rs` / `server.rs` /
`device/mod.rs` / `core_log.rs` / `endpoints/video.rs`（见 §3.3），
`sign/`（约 1,300 行）始终未动。`src/endpoints/video/**` 与
`src/device/persistence_tests.rs` 与上游逐字节一致。

2026-11-21 的第三、四批（§1.4 / §1.5）把偏离文件定为八个：上面六个加 `config.rs`
（删掉读 APK 资产的单测，见 §3.3 / §4.12）与 `network.rs`（一行 `allow`）。
`upstream/client.rs` 的临时小改已随上游文件覆盖而消失。

2026-12-05 的第五批（§1.7）没有新增偏离文件：第 9 批重打了 `device/mod.rs` 与
`server.rs` 的既有偏离，第 10 批重打了 `endpoints/video.rs` 的 `apply_cenc_index`。
当时偏离文件仍是八个；随后 metrics 与技术债清理新增
`upstream/mod.rs`、`upstream/playback_routes.rs`、`endpoints/base.rs` 三个 deviates，
当时为 10 个 deviates，另有改名后的 `runtime/mod.rs` 记为 local_only；独立维护阶段新增 `series/batch` 后 `endpoints/router.rs` 成为第 11 个 deviates（见 §3.3），新增段评正文后 `endpoints/comments.rs`、新增搜索联想后 `endpoints/search.rs` 先后成为 deviates，此后账号写（2026-12-18）新增 `dispatch.rs`、`endpoints/mod.rs` 等 5 个 deviates 与 2 个 local_only，短剧播放对齐（2026-12-19）新增 `sign/v5.rs` 与 2 个播放测试 deviates，签名向量测试（2026-12-19）新增 `sign/abogus.rs`、`sign/gorgon.rs` 2 个 deviates（仅抽确定性入口）与 1 个 local_only，章节信封（2026-12-19）新增 `endpoints/content.rs`、`upstream/client.rs` 2 个 deviates，漫画解密优先（2026-12-20）新增 `endpoints/manga.rs` 1 个 deviates，Cookie 探测（2026-12-20）新增 `endpoints/account_library.rs` 1 个 deviates，core 日志审计全修（2026-12-24）新增 `device/register.rs`、`endpoints/account_history.rs`、`endpoints/audio.rs`、`endpoints/shuqi/toc.rs`、`upstream/cm.rs`、`upstream/http.rs`、`upstream/playback_trace.rs` 7 个 deviates，`{cdid}`/`{openudid}` 占位符还原（2026-12-24）新增 `endpoints/util.rs` 1 个 deviates 与 `tests/related_cdid_contract.rs` 1 个 local_only，批量只读（2026-12-24）新增 `endpoints/book.rs` 1 个 deviates 与 `tests/batch_read_contract.rs` 1 个 local_only，账号书签/划线（2026-12-26）新增 `endpoints/account_bookmark.rs` 与 `tests/account_bookmark_contract.rs` 2 个 local_only，P2 分类/榜单/书单/书籍辅助（2026-12-26）新增 `endpoints/discovery.rs` 与 `tests/discovery_contract.rs` 2 个 local_only，漫画/TTS 增强（2026-12-26）新增 `endpoints/media_extra.rs` 与 `tests/media_extra_contract.rs` 2 个 local_only，互动小说/短剧增强（2026-12-26）新增 `endpoints/interact.rs` 与 `tests/interact_video_contract.rs` 2 个 local_only，阅读器工具（2026-12-26）新增 `endpoints/reader_tools.rs` 与 `tests/reader_tools_contract.rs` 2 个 local_only，搜索增强/AI 搜索（2026-12-26）新增 `tests/search_ai_contract.rs` 1 个 local_only，删除死路由后 tests/router_contract.rs 转 deviates，argus device_type 取 query 真值（2026-12-31）新增 `sign/argus.rs` 1 个 deviates，继续阅读推荐（2026-12-31）新增 `endpoints/home.rs` 1 个 deviates 与 `tests/progress_recommend_contract.rs` 1 个 local_only，主链签名 v04.10.03 profile（2026-12-31）新增 `sign/mod.rs` 1 个 deviates 与 `sign/v041003.rs` 1 个 local_only，章节 ECDH 路线（2027-01-02）新增 `endpoints/dhcontent.rs` 1 个 deviates 与 `upstream/ecdh.rs` 1 个 local_only，漫画页完整性（2027-01-02）新增 `endpoints/manga/download.rs` 1 个 deviates，漫画主路修复（2027-01-02）新增 `tests/manga_end_to_end.rs` 1 个 deviates，设备补池退避（2027-01-02）新增 `tests/device_pool.rs` 1 个 deviates，当前 identical 60 / deviates 47 / local_only 34。
---

## 4. Phase 0 验证记录

> 本节是历史验证记录。后续表格中“67 条文档路径全部非 404”的说法不准确：
> e2e 跳过 2 条已知未实现路径，只探测 65 条已实现路径。

执行时间：2026-10-25

| 检查 | 命令 | 结果 |
|---|---|---|
| 严格编译 | `cargo check --all-targets` | 通过，零警告 |
| 严格 lint | `cargo clippy --all-targets -- -D warnings` | 通过 |
| 全量测试 | `cargo test --workspace` | **225 passed / 0 failed**（core 182 + server 43） |
| 测试资产一致性 | 见下方脚本 | 19 个文件逐字节一致 |
| 未改动源码一致性 | 见下方脚本 | 45 个文件逐字节一致 |
| 真实上游端到端 | 见 §4.2 | 搜索、目录均返回真实数据 |
| 加密与监听 | 见 §4.3 | 明文池启动即加密；只有一个监听端口 |
| 媒体鉴权与 Range | 见 §4.4 | 401 / 200 / 206 / 416 全部符合预期 |
| 镜像构建与运行 | 见 §4.5 | 139 MB，非 root，HEALTHCHECK healthy，日志在 stdout |

一致性检查必须比对**上游仓库内容**，不能比对上游工作树：Windows 上
`core.autocrlf=true` 会把上游 checkout 成 CRLF，直接 `diff -r` 会得到满屏假差异。
本项目用 `.gitattributes` 把 `*.rs` 与 `testdata/**` 钉死为 LF，工作树、索引、仓库三者
一致。

```bash
cd crates/fqapi-core
# 基准必须钉在"已同步到的上游提交"，不能用 HEAD —— HEAD 已跑在前面
UPSTREAM_REF=4c7bc6d

# 测试资产：应输出 19 个文件、无 DIFF
for f in $(find tests testdata -type f | sort); do
  git -C /path/to/fqapp show "$UPSTREAM_REF:rust/$f" | cmp -s - "$f" || echo "DIFF: $f"
done

# 未改动源码：跳过 §3.3 登记的全部偏离文件
for f in $(find src -name '*.rs' | sort); do
  rel=${f#src/}
  case "$rel" in
    runtime/mod.rs|core_log.rs|lib.rs|server.rs|device/mod.rs|endpoints/video.rs) continue;;
  esac
  git -C /path/to/fqapp show "$UPSTREAM_REF:rust/src/$rel" | cmp -s - "$f" || echo "DIFF: $rel"
done
```

跑出来只应剩下 §3.4 表里那 6 个"因为对应提交未搬"的文件（`dispatch.rs`、
`account_history.rs`、`account_library.rs`、`endpoints/mod.rs`、`router.rs`、
`tests/static_and_loopback.rs`）。多出来的就是搬错了。

测试分布：

```
fqapi_core  unittests (src/lib.rs)   80
            crypto_vectors           13
            device_pool               9
            device_pool_encrypted     1
            device_pool_no_key        1
            filter_config             4
            loopback_guard           13
            manga_end_to_end          3
            mock_upstream_contract    7
            playlet_interaction      23
            router_contract           2
            static_and_loopback      17
            video_codec_gate          9
fqapi_server unittests (lib)         25
             unittests (main)         2
             tests/http.rs           16
```

### 4.2 真实上游端到端（Phase 1 验收）

2026-10-25，本机 Windows，`--data-dir target/e2e --token <t> --listen 127.0.0.1:19021`：

| 请求 | 结果 |
|---|---|
| `GET /healthz`（无 token） | `200 {"devices":0,"status":"ok"}` |
| `GET /readyz`（池空） | `503 {"status":"starting","devices":0}` |
| `GET /api/v1/search?query=剑来`（无 token） | `401 {"success":false,...}` |
| `GET /api/v1/search?query=剑来`（带 token） | `200`，返回真实搜索结果（含 `book_data`） |
| `GET /readyz`（注册后） | `200 {"devices":5,"status":"ok"}` |
| `GET /api/v1/books/<id>/directory`（带 token） | `200`，659 KB JSON |

冷启动耗时约 20 秒（5 个设备 × 注册流程内的 2 秒停顿），期间 `readyz` 一直是 503 ——
这正是 `/readyz` 存在的原因。

**本次验证暴露的缺口**：池文件当时以**明文**写入（`rust.log` 有
`saving device pool unencrypted: no pool key provisioned` 警告），里面是 5 个真实设备的
`secret_key`。这是 Phase 2 的第一项，在完成前**不适合部署到任何真实环境**。

### 4.3 Phase 2 端到端（离线，不访问上游）

2026-10-25，用一个预置了 5 个**明文**设备的池启动服务端：

| 检查 | 结果 |
|---|---|
| `pool.key` 自动生成 | 64 个 hex 字符 |
| 启动后池文件头部 | `FQPOOL1`（明文已被迁移为加密） |
| 该进程的监听端口 | 只有 `--listen` 指定的一个（隐藏的 loopback 适配器已不再启动） |
| `rust.log` | `core init: port=0 mode=Disabled` |
| 明文池的告警 | 无（密钥已就绪，不再走明文分支） |
| `GET /readyz` | `200 {"devices":5}` |
| 删掉 `pool.key` 再启动 | 退出码 1，提示 "encrypted but no key is available…" |

最后一项是刻意设计的：密钥缺失时**拒绝启动**，而不是悄悄生成新密钥。新密钥打不开旧池，
池会以空状态加载，然后重新注册 5 个设备——旧身份就永久丢了。

### 4.4 Phase 3 媒体（真实二进制 + 真实 socket）

`--data-dir target/e2e4`（预置 5 个设备 + `src/clip.mp4` 16 字节），`--token media-token`：

| 请求 | 结果 |
|---|---|
| `GET /src/clip.mp4`（无凭证） | `401` |
| `GET /src/clip.mp4?token=media-token` | `200`，`content-type: video/mp4`、`accept-ranges: bytes`、`referrer-policy: no-referrer`、`cache-control: private, max-age=3600` |
| `Range: bytes=0-3` | `206`，`content-range: bytes 0-3/16`，body `0123` |
| `Range: bytes=4-7` | `206`，body `4567` |
| `Range: bytes=99-` | `416` |
| `GET /api/v1/search?query=x&token=media-token` | `401`（query 凭证仅限媒体） |

**Phase 3 没有改动任何 core 文件。** 媒体服务、Range/416、缓存预算（512 MiB，LRU）
上游已经实现并且有测试（`video.rs` 的 `prune_src_cache_with_budget` 单测、`static_files`
的 Range 测试）。这一阶段只补了两件 server 侧的事：媒体路径的凭证策略，以及响应头加固。

### 4.5 Phase 4 镜像与日志

2026-10-25，Docker 29.9.2（linux/amd64），`docker build -t fqapi-lite-api:local .`：

| 检查 | 结果 |
|---|---|
| 构建耗时 | 2 分 27 秒（release 编译 1 分 02 秒，LTO + codegen-units=1） |
| 镜像大小 | 139 MB |
| 运行身份 | `uid=10001(fqapi)`，非 root |
| 合规文件 | `/usr/share/doc/fqapi-server/{LICENSE,NOTICE}` 均在 |
| `docker ps` | `Up (healthy)` —— HEALTHCHECK 打 `/healthz` 通过 |
| `scripts/smoke.sh` | 6 项全过 |

`scripts/smoke.sh` 的实际输出（容器内真实完成设备注册与上游调用）：

```
ok   /healthz 200 without a token
ok   /api/v1/search 401 without a token
ok   /api/v1/search 200 with a token
ok   /src/* 401 without a token
ok   ?token= does not open API routes
info /readyz 200 (200 = the device pool registered upstream)
```

`docker logs` 的实际输出（当时输出，现访问日志另落盘 `access.log`），确认两条出口都通、且**没有记录 query string**：

```
[I] 2026-10-25T03:21:43 core: fqapi_core::runtime: core init: port=0 mode=Disabled config=/data/config/config.json
fqapi-server listening on http://0.0.0.0:18921
[I] 2026-10-25T03:21:48 access: GET /healthz 200 0ms
[I] 2026-10-25T03:21:57 access: GET /api/v1/search 401 0ms
[I] 2026-10-25T03:21:59 access: GET /api/v1/search 200 2211ms
```

最后一行 2211 ms 是首次调用触发的设备注册；同一进程内后续请求回到毫秒级。

**构建时踩到的两个环境问题**（不是项目问题，记录备查）：

1. `docker` 与 `docker-credential-desktop` 都不在默认 PATH（本机装在
   `F:\Tools\Docker\resources\bin`），后者缺失会让 `docker build` 在解析
   `# syntax=docker/dockerfile:1` 时报 "error getting credentials"。
2. `scripts/smoke.sh` 里 `export MSYS_NO_PATHCONV=1`：Git Bash 会把 `-v ...:/data`
   里的 `/data` 改写成 Windows 路径，容器内就找不到挂载点。

### 4.6 Phase 5 接口文档与契约检查

`docs/API.md` 是手写的，所以配了 `scripts/check_api_doc.py` 做双向比对。基准全部来自
源码，不来自文档自身：

| 文档声称 | 基准 |
|---|---|
| 路径段 | `endpoints/router.rs` 的 `"x" =>` 分支与 `== "x"` 守卫 |
| 已实现的端点 | 各模块的 `add_route("...")` |
| query 参数 | 各模块的 `params.get_str("...")` |
| body 参数 | 账号采集模块的 `CaptureRequest` 字段 |
| 必填参数 | 各模块 `BadRequest("...")` 里的标识符 |

首次运行报了 31 条，其中**三条是文档的真错误**，其余是检查器自身的建模问题（已修）：

1. `/api/v1/search/suggest` —— 路由存在，但**没有任何模块注册 `search_predict`**，
   实际返回 `404 unsupported api type`。
2. `/api/v1/articles/{id}` —— 同上，`toutiao_article` 从未注册。
3. `/api/v1/books/{id}/chapters/{id}/summary` —— 路径写错了。真实形态是
   `/api/v1/books/{id}/chapters/summary`，章节 id 走 query 的 `item_ids`。
   这条**只有靠 `--base-url` 的真实探测才能发现**：静态检查看到 `chapters`、`summary`
   两个段都存在，就放行了。

前两条在**上游 fqapp 里就是死的**（`grep search_predict` 只命中 `router.rs`），不是移植
漏掉的。检查器把这两个洞钉成 `KNOWN_UNIMPLEMENTED`：多一个死路由会失败，修好其中一个
也会失败（要求同步更新清单和文档）。

> **2026-12-13 更正**：`search/suggest` 已独立实现（候选试探命中上游
> `search/suggest/v?q=`），`KNOWN_UNIMPLEMENTED` 只剩 `toutiao_article`；
> 上文是当时记录。
>
> **2026-12-26 更新**：`toutiao_article` 死路由已删除（router 分支、文档标注、
> 检查器清单一并清理，`KNOWN_UNIMPLEMENTED` 现为空集），文档路径 164→163。

**检查器有牙齿的证明**：往文档里插一条
`| GET | /api/v1/search/fake | query | paginate | ... |`，检查器报三条并退出 1：

```
- documented segment `fake` is not in router.rs
- GET /api/v1/search/fake: parameter `paginate` is read by no module
- GET /api/v1/search/fake: `paginate` is not read by search.rs (section `搜索与分类`)
```

客户端与端到端：

| 检查 | 结果 |
|---|---|
| `clients/python` 单测（假服务器） | 8 passed |
| `clients/python/e2e.py`（真二进制 + 模拟上游） | 7 项全过 |
| e2e 内置的文档探测 | 58 条文档路径全部非 404 |
| GitHub Actions（5 个 job） | 全绿 |

**CI 第一次跑挂了，原因值得记下**：GitHub 的 `stable` 是 1.99，本地是 1.96，新版多出
`clippy::result_large_err`。`health.rs` 原本返回 `Result<(u64, Vec<u8>), Response>`，
而 `Response` 有 128 字节以上，被要求换掉。改成 `Option` 后五个 job 全绿。

教训：**本地 lint 干净不等于 CI 干净**——工具链版本会引入新 lint。这类问题只有让 CI
真跑一遍才会暴露。

### 4.7 Phase 7 管理页（真实二进制）

计划里原本写的是"管理后台：先用 /healthz + 日志，不做"。实际做下来，设备池、令牌、
请求历史本来都是**服务端的状态**，做成页面比给每个客户端加设置页更省事，也更符合
"多平台前端"的目标。

2026-10-25，`--token admin-token --listen 127.0.0.1:19028`：

| 请求 | 结果 |
|---|---|
| `GET /admin` | `200`，12.8 KB HTML |
| `GET /admin/api/state`（无会话） | `401 {"error":"需要先登录"}` |
| `POST /admin/login`（正确令牌） | `204` + `Set-Cookie` |
| `GET /admin/api/state`（带会话） | `200`，5 个设备、缓存 1 文件 2048 字节、令牌列表 |
| 页面添加令牌后用它调 API | `200` |
| 删除启动参数提供的令牌 | `400`，"启动参数提供的令牌不能在这里删除" |
| 删除运行时令牌 | `200`，该令牌立刻变成 `401` |
| `tokens.json` | `{"tokens":[]}`（删除已落盘） |

设计上的四个决定：

1. **会话是 HttpOnly Cookie，且不含令牌本身**——泄露的 cookie 不能当 API 凭证复用；
   会话存在内存里，进程重启即失效。
2. **启动参数提供的令牌不可删**——它是令牌被误删光之后的退路。
3. **`secret_key` 从不出现在页面上**，只给 `has_key` 布尔值。它是能解密上游内容的密钥。
4. **`/admin/*` 的请求写日志但不进历史**——页面每 5 秒轮询一次状态，否则会把操作员
   真正想看的 API 流量冲掉。

### 4.8 增量同步验证（`07cfb22..5b536cf`）

执行时间：2026-11-07

| 检查 | 命令 | 结果 |
|---|---|---|
| 严格编译 | `cargo check --all-targets` | 通过 |
| 严格 lint | `cargo clippy --all-targets -- -D warnings` | 通过 |
| 全量测试 | `cargo test --workspace` | **278 passed / 0 failed**（同步前 225） |
| 逐字节一致性 | §3.4 的脚本，基准换成 `5b536cf` | 仅 §3.3 / §3.4 列出的文件有差异 |

三处需要记住的坑：

1. **`677182e` 单独不编译**：它把 `unsigned_get` 改成四个参数，却漏改下载回退的调用点，
   由紧随其后的 `f3ad756` 补上。两个提交必须成对搬。
2. **`server.rs` 里的 `crate::api::`**：上游 `5b536cf` 在 `handler()` 新增
   `use crate::api::{race_dispatch, RaceOutcome}`，本项目是 `runtime`，搬完必须改路径。
3. **`loopback_guard::lan_mode_refuses…` 曾偶发一次 500**：全量并发跑时出现，
   单独跑与重跑全量均稳定通过；`22f73de` 之后该用例从 6s 降到 0.4s。判为改动前的
   时序抖动，若再次出现需按设备池竞态排查。

### 4.9 第二批同步验证（第 4 / 5c / 5a 批）

执行时间：2026-11-07

| 检查 | 命令 | 结果 |
|---|---|---|
| 严格编译 | `cargo check --all-targets` | 通过 |
| 严格 lint | `CARGO_INCREMENTAL=0 cargo clippy --all-targets -- -D warnings` | 通过，零警告 |
| 格式 | `cargo fmt --all -- --check` | 通过 |
| 全量测试 | `cargo test --workspace` | **312 passed / 0 failed**（本轮前 278） |
| 接口文档契约 | `python scripts/check_api_doc.py` | OK：65 条路径 / 52 个路由段 / 51 个注册 api |
| 活体书旗测试 | `cargo test -p fqapi_core --test shuqi_live` | 2 个 `#[ignore]`，不打真网 |
| 逐字节一致性 | §3.4 脚本，基准 `4c7bc6d` | 仅 6 个文件有差异，全部对应未搬提交 |

`clippy -D warnings` 在增量编译开启时会输出一串
`error deleting lock file for incremental compilation session directory … 拒绝访问 (os error 5)`
并以 exit 0 结束。这是本机安全策略锁住 `target/debug/incremental` 的告警，不是 lint 诊断
（`-->` 行数为 0）。用 `CARGO_INCREMENTAL=0` 重跑即可拿到干净输出，本项目脚本已采用。

第 5a 批之后，`scripts/check_api_doc.py` 有三处必要改动，都属于「不改就检查不通过」，
不是重构：`registered_apis` 改 `rglob`、`module_params` 识别 `pick` 别名数组、
`routed_apis` 识别计算出的 api 名。最后一项做了负向验证：把 `shuqi/mod.rs` 里 4 个
`add_route` 临时改名后，离线检查能准确报出 4 条"router references … but no module
registers it"；还原后检查恢复通过。注意 `register_all` 漏调 `shuqi::register(s)`
属于另一类故障（`add_route` 还在，离线检查抓不到），由 e2e 的活体探测兜底。

### 4.10 第三批同步验证（L0/L1/L2，2026-11-21）

| 检查 | 命令 | 结果 |
|---|---|---|
| 严格编译 | `CARGO_INCREMENTAL=0 cargo check --all-targets` | 通过 |
| 严格 lint | `CARGO_INCREMENTAL=0 cargo clippy --all-targets -- -D warnings` | 通过，零警告 |
| 格式 | `cargo fmt --all -- --check` | 通过 |
| 全量测试 | `CARGO_INCREMENTAL=0 cargo test --workspace` | **339 passed / 0 failed**（本轮前 312） |
| 接口文档契约 | `python scripts/check_api_doc.py` | OK：67 条路径 / 54 个路由段 / 53 个注册 api |
| 逐字节一致性 | §3.4 的 blob 脚本 | 81 个一致；差异只落在 §3.3（8 个）与 §3.4-B（V5 未搬） |

本轮只有一处测试需要改动：`config.rs` 的 `the_shipped_config_json_still_parses` 改写路径后
在 CI 上读不到文件，随后被删除并改成 `fqapi-server` 的 `the_seeded_config_parses`
（见 §3.3 / §4.12）。其余 `tests/**` 与 `testdata/**`
仍然与上游逐字节一致 —— 新增的 27 个用例全部来自上游文件本身
（`device/persistence_tests.rs` 的版本退役与严格模式、`tests/static_and_loopback.rs`
的 body 转发、`endpoints/config.rs` 的严格解析）。

真机上游未验证：本批不触碰签名与播放，`chapters/{id}`、`directory`、`search` 的信道不变；
`/api/v1/books/{id}/video-match` 与 `/api/v1/recommend/ugc-stories` 是新增只读路由，
可在有令牌的环境用 `scripts/smoke.sh` 之外的手工 curl 验证。

### 4.11 第四批同步验证（L3 短剧 V5，2026-11-21）

| 检查 | 命令 | 结果 |
|---|---|---|
| 严格编译 | `CARGO_INCREMENTAL=0 cargo check --all-targets` | 通过 |
| 严格 lint | `CARGO_INCREMENTAL=0 cargo clippy --all-targets -- -D warnings` | 通过，零警告 |
| 格式 | `cargo fmt --all -- --check` | 通过 |
| 全量测试 | `CARGO_INCREMENTAL=0 cargo test --workspace` | **371 passed / 0 failed**（本轮前 339；新增 32 个来自 `tests/playback_recovery.rs` 与 4 个被更新的既有测试） |
| 接口文档契约（静态） | `python scripts/check_api_doc.py` | OK：67 条路径 / 54 个路由段 / 53 个注册 api |
| 接口文档契约（活体） | `python clients/python/e2e.py --binary <bin>` | 通过：mock 上游 + 真实二进制，**文档里每条路径都非 404** |
| 真实上游抽查 | 手工 curl（真实 `fqapi-server`） | `/healthz` 200；无 token 401；`/books/{id}/video-match` 200；`/recommend/ugc-stories` 200（真实 feed）；未知路由 404；`/videos/{id}?mode=stream` 500（上游空门，见下） |
| 逐字节一致性 | §3.4 的 blob 脚本 | **99 个一致**；差异只落在 §3.3 登记的 7 个文件与 §3.4-B 的 5 个不搬文件 |

**文档发现的一处真错误（已修）**：`/api/v1/manga/videos/{pseries_id}` 原本记录
`offset`/`count`/`total`/`pseries_type` 四个分页参数，上游已把该路由改成直接返回
剧集目录（与 `/books/{id}/directory` 同形），四个参数不再被读取。静态检查与活体探测
同时报出，`docs/API.md` 已改为"返回目录、参数不再生效"。这正是"文档必须跟着代码走"
的价值：搬运本身没出错，是文档落后了。

**签名链的真机结论（A/B 对照）**：本机没有可播的短剧出口，但对照能说明问题。
用同一个 `vid` 分别打第 8 批前后两个二进制（`fa6b911` 与当前）：

| 版本 | 结果 |
|---|---|
| 第 8 批之前 | V5 门 `200` + 空 body 被当 JSON 解析 → `500 parse upstream json: EOF while parsing a value` |
| 第 8 批之后 | 识别为"空 body 门"，转 `video_tab` 回退门 → 上游 `200` + 业务码 `101114` → `500 视频取流失败,请稍后重试` |

结论：**不是搬迁引入的回归**，两条路都被上游挡在同一处（`200` 空 body / 业务错误），
差别只是第 8 批把"JSON 解析失败"换成了可读的错误与完整的门打点。服务端能做到的
（识别空门、回退、冷却、换身份）都已在 `rust.log` 里可观测；剩下的是出口 IP / 身份
被上游风控挡住，属 `docs/archive/PORTING-ANALYSIS.md` §9.2（风控登记已摘入 UPSTREAM-PROFILE §4） 已登记的边界，不是代码问题。
离线契约由 `tests/playback_recovery.rs`（32 个用例，mock 上游）覆盖。

### 4.12 CI 首跑失败与修复（2026-11-22）

第 7/8 批推送后，`ci` 的 `cargo test` job 连续两次失败（run `44913492131` / `44914356524`）；
`fmt + clippy`、`api doc + client`、`container` 均通过，`end-to-end` 因 `needs: test` 被跳过。

```
---- config::tests::the_shipped_config_json_still_parses stdout ----
thread 'config::tests::the_shipped_config_json_still_parses' panicked at
crates/fqapi-core/src/config.rs:370:69:
read .../crates/fqapi-core/../../data/config/config.json:
No such file or directory (os error 2)
test result: FAILED. 159 passed; 1 failed
```

根因：`data/` 是运行时目录（`.gitignore` 的 `/data/`），CI 检出后没有
`data/config/config.json`；该单测照搬自上游（上游读 APK 资产 `assets/config/config.json`），
改路径后仍然依赖一个不进仓库的文件。本地通过只是因为工作区里恰好有这个文件。

修复：删除该单测。同一份默认配置的解析已由
`an_absent_upstream_section_falls_back_to_the_previous_constants` 用相同字节覆盖；
"首次启动写出的文件仍能解析"这个真正会让发布起不来的守卫移到 `fqapi-server` ——
`the_seeded_config_parses` 先让 `prepare_data_dir` 生成文件，再用 `Config::load` 解析。
负向验证：把 seed 字符串改成非法 JSON，该用例失败；还原后通过。

本机验证（rustc 1.98.1）：

| 检查 | 命令 | 结果 |
|---|---|---|
| 格式 | `cargo fmt --all -- --check` | 通过 |
| 严格 lint | `cargo clippy --workspace --all-targets --locked -- -D warnings` | 通过，零警告 |
| 全量测试 | `cargo test --workspace --locked` | **372 passed / 0 failed / 2 ignored** |
| 接口文档契约 | `python scripts/check_api_doc.py` | OK：67 条路径 / 54 个路由段 / 53 个注册 api |
| 客户端单测 | `python -m unittest`（`clients/python`） | 8 passed |
| 端到端 | `python clients/python/e2e.py --binary target/debug/fqapi-server` | 7 项全过，文档 67 条路径全部非 404 |

本机跑 e2e 时 `find_binary` 优先取 `target/release/`；如果那个二进制早于新增路由，
活体探测会误报 404。CI 只构建 debug，不受影响；本机复现请显式传 `--binary target/debug/...`。

### 4.13 第五批同步验证（第 9 / 10 批，2026-12-05）

| 检查 | 命令 | 结果 |
|---|---|---|
| 严格编译 | `CARGO_INCREMENTAL=0 cargo check --all-targets` | 通过（第 9、10 批各一次） |
| 严格 lint | `CARGO_INCREMENTAL=0 cargo clippy --all-targets -- -D warnings` | 通过，零警告 |
| 格式 | `cargo fmt --all -- --check` | 通过 |
| 全量测试 | `CARGO_INCREMENTAL=0 cargo test --workspace` | **375 → 376（第 9 批）→ 393（第 10 批）passed / 0 failed / 2 ignored** |
| 接口文档契约（静态） | `python scripts/check_api_doc.py` | OK：67 条路径 / 54 个路由段 / 53 个注册 api（routed 55） |
| 接口文档契约（活体） | `python clients/python/e2e.py --binary target/debug/fqapi-server.exe` | 7 项全过，文档 67 条路径全部非 404 |
| 客户端单测 | `python -m unittest -v test_client`（`clients/python`） | 8 passed |
| 逐字节一致性 | §3.4 的 blob 脚本，基准 `11f463a9` | `tests/` + `testdata/` 25 个文件 **0 差异**；`src/` 83 个中 75 个一致，8 个为 §3.3 登记偏离 |

第 9 批只新增 1 个测试（上游 `server.rs` 的 `occupied_ports_are_skipped_in_order`）；
第 10 批新增 17 个，分布为 `tests/playback_recovery.rs` 10 → 18（+8）、
`src/sign/v5.rs` 新增 7 个匿名签名参考向量单测、`tests/video_codec_gate.rs` 9 → 10（+1）、
`src/upstream/playback_routes.rs` 9 → 10（+1）。**没有任何测试需要为了通过而改断言** —— 两批的
`tests/` 与 `testdata/` 与上游逐字节一致。

**契约检查器的一处必要改动**（`scripts/check_api_doc.py` 的 `module_params`）：
新增模块级常量解析。第 10 批引入的 `transcode` 参数在上游写成
`const TRANSCODE_PARAM: &str = "transcode";` + `params.get_str(TRANSCODE_PARAM)`，
检查器原先只扫 `get_str("字面量")`，于是把文档里的 `transcode` 误报成
"read by no module"。改动只解析**本模块内定义**的 `&str` 常量；从别处 import 的常量
（如 `home.rs` 的 `INTERNAL_DEVICE_PIN_KEY = "_pinned_device"`，由 `dispatch` 注入的内部
参数）保持不解析，因为那不是公开 query 参数。负向验证：临时往文档插入 `fake_param` 后，
检查器仍准确报出 2 条（"read by no module" 与 "not read by video.rs/book.rs/comments.rs"），
还原后恢复通过。这属于"不改就检查不通过"，不是放宽检查。

**本轮未做**：真实上游抽查未做（本轮新增的是匿名播放门，需可播的短剧出口，
`/api/v1/videos/{id}?mode=stream` 的上游空门风险已登记在 `docs/archive/PORTING-ANALYSIS.md` §9.2（风控登记已摘入 UPSTREAM-PROFILE §4））。
第 11 批的三个提交没有单独成批，代码已随整文件搬运进入，仅 `network_proxy_tests.rs` 未搬，
出处问题见 §1.7。

### 4.14 CI 首跑失败与 zlib 后端切换（2026-12-05）

第 9/10 批推送后 CI 在 `fmt + clippy` 失败（run 47511890067），报：

```
error: this `if` guard returns a bool literal and is followed by another
  --> crates/fqapi-core/src/server.rs:84:5
   = help: ... index.html#needless_bool
```

**根因是工具链与目标平台的组合，不是代码逻辑错。** 该 job 跑在 `ubuntu-latest`；
`is_port_in_use` 上游写成 `if AddrInUse { return true; } #[cfg(windows)] if … { return true; } false`，
在 Linux 上 `#[cfg(windows)]` 臂被裁掉，函数退化成 `if cond { return true; } false`，
正好命中 clippy 1.100 新增的 `needless_bool`。本机是 Windows + rustc 1.99.1，两个条件都不满足，
所以本地一直是通过的。

最小复现（临时 crate，linux 目标）确认：旧写法 `error[needless_bool]`，新写法两平台均 exit 0。
修法是把 `is_port_in_use` 拆成两个平台各自的**单表达式**函数，见 §3.3。

**工具链已对齐 CI**：本机 `rustup update stable` 从 1.99.1 升到 **1.100.1**（2026-11-25），
与 `dtolnay/rust-toolchain@stable` 当前解析到的版本一致。此后本地门禁按 CI 的命令跑：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

**同时把 `flate2` 换成 zlib 后端**（上游 `9cf54b2a`）。理由不是性能：`sign/v5.rs` 明确对
"将要发送的 gzip 字节"做哈希，`video.rs` 有 3 处 `GzEncoder` 压缩播放请求体后再签名，
所以 deflate 实现本身是签名输入的一部分。此前本项目用 miniz_oxide、上游用 C zlib，
两者的字节流都合法但并不相同。

换后复核：`ffi/mod.rs` 的 `any_c_zlib` 优先于 `miniz_oxide`，实际链接的是 `libz-sys`；
`target/debug/fqapi-server.exe` 体积由 17,881,088 变为 17,674,240，确认重新链接。

| 检查 | 命令 | 结果 |
|---|---|---|
| 工具链 | `rustc --version` | 1.100.1（与 CI 一致） |
| 格式 | `cargo fmt --all -- --check` | 通过 |
| 严格 lint | `cargo clippy --workspace --all-targets --locked -- -D warnings` | 通过，零警告 |
| 全量测试 | `cargo test --workspace` | **393 passed / 0 failed / 2 ignored**（与换后端前一致） |
| 接口文档契约 | `python scripts/check_api_doc.py` | OK：67 路径 / 54 段 / 53 api |
| 端到端 | `python clients/python/e2e.py --binary target/debug/fqapi-server.exe` | 7 项全过，67 条文档路径全部非 404 |
| 客户端单测 | `python -m unittest test_client` | 8 passed |

**已由 `tests/gzip_signature_input.rs` 补上**（2026-12-05）。该测试按 `video.rs` 的
`v5_playback_body` / `anonymous_playback_body` 形状构造固定 body，用与生产完全相同的
`GzEncoder::new(Vec::new(), Compression::default())` 压缩，钉住两者的 gzip 长度与 SHA256，
并断言签名结果里的 `x-ss-stub` 等于压缩体的 MD5。签名本身含 per-process nonce 与时间戳，
不可钉，故钉的是它的**输入**。

负向验证：把 `flate2` 临时换回默认的 miniz_oxide 后，identified body 长度由 207 变 206、
anonymous body 的 SHA256 改变，测试立即失败 —— 证明后端确实会改变签名输入，且现在被钉住。
这也说明换后端时"测试全绿"并不等于"行为没变"，此前正是缺这一层。

> **2026-12-13 文档审计更正**：本节及前文多处把 e2e 写成“67 条文档路径全部非 404”。
> 实际 e2e 跳过 2 条已知未实现路径，只探测 65 条已实现路径；历史表格保留当时记录，
> 当前口径以本更正与 `docs/API.md` 为准。

---

## 5. 待办偏离（Phase 6 及以后）

按 `docs/archive/PORTING-ANALYSIS.md` 的计划，以下改动尚未实施。每实施一项，**必须**在 §3 追加记录。

| # | 内容 | 阶段 | 状态 |
|---|---|---|---|
| 1 | `device/mod.rs::get()` / `get_by_id()` 的写盘改为脏标记 + 后台 flush | — | **不做（撤回）**，理由见下 |
| 2 | 公开监听层（鉴权 / CORS / 限流 / 探针） | Phase 1 | **已完成**，见 `crates/fqapi-server`（未改 `server.rs` 的既有行为） |
| 3 | 设备池 key 来源改为 `<data-dir>/pool.key` | Phase 2 | **已完成**，见 §4.3 |
| 4 | 媒体代理模式（`--media-proxy`）与签名 URL + TTL | Phase 3 | **不做（重新定义）**，理由见下 |
| 5 | `core_log` 增加 stdout 输出 | Phase 4 | **已完成**，见 §3.3 |
| 6 | `error.rs` 增加可选 `code` 字段 | 延后 | 暂无消费方，避免加入未被使用的抽象 |
| 7 | `video.rs::handle_pseries` 的 `eprintln!` | — | **已随上游同步消失**，当前核心无此调用 |
| 8 | 让初始化支持不启动 loopback 适配器 | Phase 2 | **已完成**（`ListenMode::Disabled`），见 §4.3 |

**为什么撤回第 1 项。** 我最初把它列为"必修"，理由是"每个请求写一次盘"。复核后这个
判断站不住：

- 池文件 5–20 个设备约 5 KB，`save()` 没有 `fsync`，只是一次页缓存写 + rename；
- 每个请求真正的耗时是上游 HTTP 往返（几十到几百毫秒），写盘占比不到 1%；
- 改它必须修改上游测试 `concurrent_gets_do_not_corrupt_the_pool_file`（它断言
  `get()` 之后文件里的 `use_count >= 1`），而"测试零改动"是判断移植是否忠实的主要依据。

用扩大偏离面 + 改上游测试，去换一个在真实负载下测不出来的收益，不划算。如果将来压测
证明它是瓶颈，再按脏标记 + 后台 flush 重做，并同步更新该测试。

**为什么第 4 项改成"不做"。** 计划里写的是"新增 `/media/v/{id}`、`/media/img/{hash}`，
URL 带 HMAC 签名和 24 小时 TTL"。落地时发现两件事：

1. **代理已经存在。** `/src/*` 就是代理：核心把解密后的视频与漫画图写进 `src_dir`，
   `static_files::serve` 带 Range/HEAD/416 提供出去。再加一套 `/media/*` 只是同一份
   能力的第二个名字，属于"为了形式上的单一职责制造包装层"。
2. **签名 URL 需要改写响应，而改写会打断现有客户端。** 客户端靠前缀识别媒体
   （`fqapp/lib/services/episode_source_cache.dart` 的 `_extractVideoUrl` 只认
   `http(s)://` 与 `/src/`）。把响应里的 `/src/` 换成 `/media/...?s=...`，客户端会
   直接丢掉这个 URL。要做得对，得同时改客户端——那不是移植期该做的事。

所以采用最小方案：`/src/*` 额外接受 `?token=` 查询参数（`<img>`/`<video>` 发不了
header），并给媒体响应加 `Referrer-Policy: no-referrer` 与 `Cache-Control: private, max-age=3600`。
代价是 token 可能出现在浏览器历史或代理日志里；这是明确的取舍，不是疏忽。

**将来真需要"把媒体链接交给第三方"时**再做签名 URL，届时的前提是客户端能接受
`/media/*` 前缀——那是一次协议变更，必须和客户端一起改。

**明确不做**（登记为技术债，不在移植期清理）：

- ~~`reading724_params` 的四份拷贝（`home.rs` / `comments.rs` / `audio.rs` / `book.rs`）~~
  —— 已由上游 `29ba20f` 收进 `endpoints::base`，随 2026-11-07 同步消除
- ~~`HOST_FQNOVEL` 与 `HOST_FQNOVELB` 值相同~~ —— 已删除后者及两个零使用 host 常量
- ~~`config.admin` 字段从未被使用~~ —— 已删除
- `filter.rs` 只做配置开关校验，JS 过滤能力未实现（路由启用且 `js` 非空时启动失败）
- `version_code=66.9` 等刻意的非法值

理由见 `docs/archive/PORTING-ANALYSIS.md` §4.2 / §10：移植期混入重构，出问题时无法区分
"搬错了"还是"改坏了"。

---

## 6. 上游换密钥时需要改的常量

上游一旦轮换签名材料，请求会稳定 403。此时按下表逐项核对：

| # | 位置 | 常量 | 用途 |
|---|---|---|---|
| 1 | `sign/argus.rs` | `ARGUS_SIGN_KEY_HEX` | x-argus 的 Simon 密钥（32B） |
| 2 | `sign/argus.rs` | `ARGUS_AES_KEY_HEX` / `ARGUS_AES_IV_HEX` | x-argus 外层 AES-128-CBC |
| 3 | `sign/argus.rs` | bean 内 `f1 = 1077940818`、`f8 = "v04.04.05-ov-android"`、`f9 = 134744640`、`f23 = {<query device_type，缺失回退 NX551J>, 8196, 0x80E0D800}` | bean 版本指纹 |
| 4 | `sign/mod.rs` | `Manager::new()` 的 `aid = 1967`、`license_id = 1_611_921_764` | 应用标识 |
| 5 | `device/crypto.rs` | `REGISTER_KEY_MASTER_HEX` | registerkey 响应解密主密钥 |
| 6 | `device/crypto.rs` | `TT_FIXED_STRING_B64` / `TT_MAGIC` | device_register 请求加密 |
| 7 | `device/crypto.rs` | `REGISTER_KEY_REQ_KEY_B64` | registerkey 请求加密 |
| 8 | `device/register.rs` | `SDK_VERSION`、`PKG_NAME` | 注册指纹 |
| 9 | `sign/v5.rs` | `APP_ID = 8662`、`VERSION_CODE = "74332"`、`LICENSE = 646_637_794`、`SIGN_KEY`、`MAGIC`；`sign/v5_tables.rs` 的 `HASH_TABLE` / `SBOX` | 短剧 V5 播放签名（`v04.10.03`），与上面的番茄签名链相互独立 |

播放链失效（`/api/v1/videos/{id}` 稳定 500 或空 body）时先核对第 9 项；它是第 8 批新增的
独立协议版本，不随 `sign/argus.rs` 的常量一起更新。

验证方式：`rust/testdata/vectors.json` 与 `crypto_vectors.rs` 是独立参考实现产出的
黄金向量。换常量后先跑 `cargo test --test crypto_vectors`，确认签名算法本身没被改坏，
再用真实上游请求验证。V5 的离线契约在 `tests/playback_recovery.rs`（mock 上游）。
