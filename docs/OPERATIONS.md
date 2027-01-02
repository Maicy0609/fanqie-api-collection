# 运维手册

本文覆盖**单实例部署**的日常操作：数据在哪、怎么备份、坏了怎么办、哪些事不能做。
路径与行为均取自当前实现，不是约定 —— 与代码不一致时以代码为准，并请修正本文。

多实例横向扩展**不在支持范围内**：设备注册量会成倍放大，风控更容易触发。

---

## 1. 数据目录布局

| 路径 | 内容 | 备份必须 |
|---|---|---|
| `<data-dir>/pool.key` | 设备池主密钥，32 字节的十六进制（64 字符）；Unix 下以 `0600` 创建，外部注入时可不存在 | 与加密池成对 |
| `<data-dir>/config/device_pool.json` | 设备池；首次保存后出现，有密钥时整体加密写入 | 与密钥成对 |
| `<data-dir>/cookie.enc` | 管理页保存的番茄 Cookie，pool key 加密（AES-256-CBC+HMAC）；Unix 下 `0600`，与 `pool.key` 成对才可解 | 要保留已保存 Cookie 时是 |
| `<data-dir>/tokens.json` | 管理页添加的运行时 token，明文 JSON；Unix 下 `0600` | 要保留运行时 token 时是 |
| `<data-dir>/config/config.json` | 首次启动种子化的配置；自定义 `upstream` 身份后影响注册 | 自定义过则建议是 |
| `<data-dir>/config/filter.json` | 首次启动种子化的过滤器配置 | 自定义过则建议是 |
| `<data-dir>/src/` | 媒体缓存：CENC 密文、clear 视频、解密漫画图、sidecar 与迁移标记 | 否（可重新下载） |
| `<data-dir>/rust.log` / `rust.log.1` | 核心日志及上一份轮转日志 | 否 |
| `<data-dir>/access.log` / `access.log.1` | HTTP 访问日志及上一份轮转日志（不含 query string） | 否 |

启动参数 token（`--token` / `FQ_API_TOKENS`）不在数据目录里，必须单独记录；
管理页添加的运行时 token 在 `tokens.json`，该文件本身就是凭据存储（见 §5）。

`pool.key` 与加密的 `device_pool.json` **必须成对备份**。只有加密池、完全没有可用
密钥时服务拒绝启动；密钥存在但不正确时，旧池会被改名备份，服务可能以空池启动。

## 2. 备份与恢复

备份前先停服务，或使用能提供一致性快照的存储层；不要在池、token 或缓存正在写入时
直接打包。需要保留运行时 token 与自定义配置时，把它们一并纳入，并按凭据文件保护备份包。

```bash
# 停服务后备份；pool.key、device_pool.json、tokens.json、config/*.json
# 都按实际存在情况增删。FQ_POOL_KEY 外部注入的密钥需在数据目录外另行备份。
tar czf fqapi-backup-$(date +%F).tar.gz -C "$DATA_DIR" \
  pool.key config/device_pool.json tokens.json config/config.json config/filter.json

# 恢复：解到目标 data-dir，然后正常启动
tar xzf fqapi-backup-YYYY-MM-DD.tar.gz -C "$DATA_DIR"
```

**演练**（建议每季度一次，在测试机做）：

1. 记录当前 `GET /readyz` 的 `devices` 数量，并从管理页记录 device_id 与 `has_key`。
2. 停服务，备份，按上面的命令解到**另一个空目录**。
3. 用 `--data-dir <新目录>` 启动，确认 device_id 集合与 `has_key` 一致，而不只是数量一致。
4. 跑一次 `clients/python/live_probe.py --token … --compare <上次的 probe.json>`，
   确认无漂移。

`devices` 只是池中条目数，包含 `secret_key` 为空的条目，不能单独证明身份可用。

## 3. `pool.key` 丢了会发生什么

已有加密池且完全没有可用密钥时，**服务拒绝启动**，并给出明确报错。
没有池文件或池仍是明文时，启动会生成新密钥。

> `… is encrypted but no key is available. Restore pool.key or set FQ_POOL_KEY;
> generating a new key here would discard every device identity in the pool.`

这是刻意的：生成新密钥会让池读成空，全部设备身份被新注册的替换掉。
所以恢复只有两条路：

1. 从备份恢复 `pool.key`（首选）。
2. 用 `FQ_POOL_KEY=<64 位十六进制>` 提供同一个密钥。**环境变量优先于文件**，
   且文件不会被创建。

如果两者都没有，只能接受"全部身份重新注册"：先把旧池文件移出数据目录留档，再启动，
让服务生成新密钥并重新注册。代价是重新注册全部设备，且短时间内上游风控概率上升。
若密钥文件存在但值不正确，不要直接覆盖旧池；先保留被改名备份的旧池和错误密钥记录，
确认哪一份才是正确配对。

**不支持密钥轮换。** `pool_crypto.rs` 有 `*_with_key` 变体，但没有任何轮换命令：
用旧密钥解密全部身份、再用新密钥重加密，属于核心改动，需要单独立项。
在此之前，"换密钥"等同于"丢弃全部身份"。

## 4. 设备池异常处置

| 现象 | 处置 |
|---|---|
| `/readyz` 长期 503、`devices: 0` | 冷启动会在后台把池补到最少 5 台可用设备（`devices` 只数 `secret_key` 为 32 位十六进制的条目），readyz 在第一台可用设备出现后即可转绿。补池失败自动退避（指数增长、封顶 60 秒，管理页 `retry_after_seconds` 可见），不会每请求重试注册。长期为 0 时看 `rust.log` 的注册错误，按 `docs/UPSTREAM-PROFILE.md` §2 定位 |
| 池文件损坏 | 无法解析或无法解密的池通常会被改名备份，服务以空池继续并重新注册。先保留备份文件，再恢复成对的 `pool.key` + `device_pool.json` |
| 部分设备失效 | 行为取决于端点、错误分类、是否 pin 设备及播放身份：部分 401/403 会替换或隔离设备，429/5xx/传输错误通常先重试。不要只凭状态码判断，观察 `rust.log` 与管理页 `has_key` |
| 按版本号批量退役 | `device/mod.rs` 在加载时退役"用别的 `version_code` 注册"的设备。升级上游版本号后出现批量退役是预期行为；旧池该字段为空表示未知，会被保留 |
| 池文件是明文而密钥已就位 | 公开服务启动时检测到明文池后会立即调用 `persist()` 迁移为加密文件；迁移失败会阻止启动完成 |

## 5. token

- 来源分两类：启动参数 token（`--token` / `FQ_API_TOKENS`，不落盘、不能在管理页删除）
  与管理页添加的运行时 token（明文存 `<data-dir>/tokens.json`，重启仍有效）。
  没有启动参数 token 时服务拒绝启动，即使 `tokens.json` 里已有运行时 token。
- 校验：Bearer；`/src/*` 另外接受 `?token=<token>`（浏览器媒体标签发不了 header，
  代价是这些 URL 本身就是凭据 —— 不要把它们写进日志或贴到工单里）。同时带无效
  Bearer token 时不会回落到 query token；畸形或非 Bearer header 会继续尝试 query token。
- `--anonymous-read` 按路径放行：account、媒体和设备绑定写路由仍要 token，但
  `/metrics`、核心 `/health` 与未知路径会免 token；它不按方法判断只读。
- **轮换 / 吊销**：启动参数 token 改参数后重启；运行时 token 在管理页删除，删除会更新
  内存与 `tokens.json`。运行时 token 至少 8 字符且不能含控制字符，启动参数 token 没有
  同等长度限制。增删先改内存再落盘，落盘失败时 API 会报错，但内存状态可能已经变化。
- `tokens.json` 损坏或形状不对时，运行时 token 按空列表读取，启动参数 token 仍可登录；
  应从备份恢复或重新添加，不要假设文件损坏会阻止启动。
- 删除运行时 token 不会注销已登录的管理页会话。会话只按随机 session id 与 12 小时 TTL
  校验；怀疑会话泄漏时重启进程，使全部会话失效。

## 6. 部署基线

- **默认只监听 `127.0.0.1`。** 要对外提供服务，必须放在反向代理后面并启用 TLS。
- 进程自建 axum listener，核心的 loopback adapter 以 `ListenMode::Disabled` 启动 ——
  否则它的读路由会在公开的、带鉴权的 listener 旁边开一个免鉴权的侧门。
- `/api/v1/account/*` 会把用户的**上游 Cookie** 转发出去。账号档位
  `--account=off|read|write`（默认 `read`，环境变量 `FQ_ACCOUNT`；旧开关
  `--no-account-routes`/`--account-write` 已删除、传了报错，旧环境变量
  `FQ_ACCOUNT_ROUTES=0`/`FQ_ACCOUNT_WRITE=1` 仅在未设新开关时生效）：
  `read` 只开只读采集（library/history/书签只读三面），`write` 另开
  24 条默认关闭路由（21 条账号写 + Cookie 个性化推荐三面）与登录绑定写。
  **除非确实需要账号采集，否则用 `--account=off` 关掉它** —— 关闭后这组路由
  直接返回 `403`，持有有效 token 也进不去。默认 `read` 是为了兼容既有部署；启动时会打印提示。
- `config/filter.json` 不是可用的 JS 过滤器：路由 `enabled=true` 且 `js` 非空时，
  服务会因没有 JS 运行时而启动失败；保持出厂禁用状态。
- `config/config.json` 的 `anti_crawler` 只影响未知路径：`enabled` 且
  `redirect_url` 非空时返回 302 重定向，不改写上游请求。
- 主链签名 profile：缺省新签名 v04.10.03（APK 7.4.7.32 的 6 头
  信封，含 `aid` 的普通/账号/注册请求，aid=8662 切 8662 常数，
  无 `aid` 请求只发 X-Neptune 常量；见 CHANGELOG Unreleased）。
  2026-12-31~2027-01-01 已真实请求验证匿名/账号/注册/8662 面。
  上游异常（空 body/拒绝）时先设 `FQ_SIGN_PROFILE=legacy` 回旧
  签名（v04.04.05 长 argus/ladon）对照，重启生效。
- 签名健康自检：设备池就绪后、之后每 6 小时，服务用一条匿名只读
  搜索请求探测当前签名是否被上游接受（串行单请求，不影响正常流量；
  `FQ_UPSTREAM_ORIGIN` 重定向时不探测）。连续 3 次被拒（空 body 或
  非零 code，间隔 60 秒确认）后日志警告并提示试
  `FQ_SIGN_PROFILE=legacy`，`/healthz` 与 `/readyz` 的 `sign_health`
  字段变为 `degraded`（`unknown`=尚未测出结论，`ok`=正常）。网络
  错误不判死，保留原结论。
- 章节内容 ECDH：图文正文面默认 DH；设 `FQ_CONTENT_ECDH=1` 改走
  secp256r1 ECDH（query `advanced=1`，与官方 App 服务端下发配置
  `novel_encrypt_config.advanced` 同义），ECDH 失败自动回退 DH 一次。
  2027-01-02 真实请求验证服务端已支持；上游若下发 advanced 或关停
  DH，打开此开关即可。范围结论（2027-01-02 三路探索）：ECDH 只存在于
  小说图文单章面 `reader/content/v1`，`full`/`batch_full`/`full/mget`
  与漫画、听书、短剧均无 ECDH 变体，不必为其他面预留开关。官方开关
  经字节 settings/v3 下发 `novel_encrypt_config.advanced`（默认
  false、冷启动生效、灰度推进）；本服务的 `FQ_CONTENT_ECDH` 与之
  等价但由运维手动控制，不跟随官方灰度。
- 管理页（`/admin`）用 token 登录换取 HttpOnly session cookie
  （`Path=/admin; SameSite=Strict`，cookie 里不含 token 本身，会话随进程结束）。
  cookie 在请求带 `X-Forwarded-Proto: https`（TLS 反代）时自动加
  `Secure` 属性，纯本地 http 不加（否则浏览器不回传）；代理不发该头时
  可设 `FQ_ADMIN_COOKIE_SECURE=1` 强制。经 TLS 反代时仍应在代理层限制
  来源并避免明文入口。
  **管理页不要直接暴露到公网**。

- 启动参数与环境变量：`--data-dir`（`FQ_DATA_DIR`，默认 `./data`）、
  `--listen`（`FQ_LISTEN`，默认 `127.0.0.1:18921`）、`--token`
  （`FQ_API_TOKENS`，可重复或逗号分隔，与命令行合并）、
  `--anonymous-read`（`FQ_ANONYMOUS_READ`，免 token 放行非例外路由，
  同时公开 `/metrics`）、`--cors-origin`（`FQ_CORS_ORIGINS`，可重复或
  逗号分隔）、`--gzip-json`（`FQ_GZIP_JSON`，按 `Accept-Encoding`
  gzip >256 字节响应）。仅环境变量：`FQ_MAX_CONCURRENCY`（默认 60，
  dispatch 并发上限）、`FQ_TIMEOUT_SECS`（默认 60）、
  `FQ_UPSTREAM_ORIGIN`（离线测试/mock 改写上游，account 路由不改写）、
  `FQ_BROWSER`（网页登录指定 Chrome/Edge/Chromium 路径，覆盖自动发现
  且路径无效直接报错不回退；管理页与 `login` 子命令共用，子命令另有
  `--browser` 且优先）、`FQ_POOL_KEY`（外部注入池密钥）。
- 上游身份（可选）：`<data-dir>/config/config.json` 的 `upstream` 段
  调整设备注册指纹，`version_name`/`version_code` 必须成对（只配一个
  拒绝启动），缺失回落内置 `6.5.1.32`/`65132`；`user_agent` 支持
  `{version_code}`、`{os_version}`、`{device_type}` 占位符。改版本号
  后旧版本设备下次启动退役重注册；书籍/搜索/视频端点仍带各自固定版本号。

## 7. 安全现状

**已做到的：**

- **token 比较逐项无早退**：`TokenStore::contains` 对同长度候选逐字节比较并 OR 结果，
  命中位置不因早退而泄漏；长度不同会直接返回不匹配。
- **管理页登录有暴力破解限速**：60 秒窗口内 5 次失败后返回 `429` 并带 `Retry-After`；
  成功登录清空窗口。计数是全进程共享而非按 IP/账号，攻击者也可能把正常运维暂时锁住；
  重启即清零。
- **管理页会话**：`HttpOnly` + `SameSite=Strict` + `Path=/admin`，cookie 里不含 token，
  12 小时 TTL，随进程结束。
- **account 路由三档**：`--account=off|read|write`（默认 `read` 只读采集）；
  `off` 时 `/api/v1/account/*` 与登录绑定写直接返回 `403` —— 持有有效 token 也进不去。
  `write` 会改账号状态，开启前评估 token 持有者范围。启动时会打印一行提示。

**仍然没有的（需要单独立项）：**

- **除管理页登录与账号写 pacing 外没有通用限速**：账号写/推荐本地真串行 + 两次至少间隔 1 秒（超限 `429`），但其余 API 与管理页接口没有速率限制。公网暴露时必须在反代层做。
- **管理页没有 CSRF token**，目前靠 `SameSite=Strict` 缓解。
- **token 没有作用域**：一把万能钥匙。只读/只写/管理的分离尚未实现。

## 8. 可观测性

当前可用：

- **日志（core + HTTP 同一终端窗口、分开落盘）**：统一 term 风格行形 `[级别] <iso> core:|access: 消息`，终端单锁串行交错（不撕行、不乱序），core 行带模块路径、HTTP 行通常每个请求一行（4xx=`[W]`、5xx=`[E]`，含被拒的 401/413；CORS preflight 等外层请求可能不记录，不记 query string）。TTY 上级别/来源带颜色且连续相同行折叠为 `[xN]`，`NO_COLOR`/`TERM=dumb`/非 TTY 纯文本；落盘 `rust.log`（core）与 `access.log`（HTTP）分开、同一轮换策略（1 MiB、1 份备份），始终 plain 全量、无 ANSI、不折叠（healthz/readyz/favicon/admin 状态轮询的成功行只上终端、不进 `access.log`，失败仍落盘）。上游业务码拒绝（HTTP 200 信封内 code 非零）、账号路由失败、重试/换设备/回退都会在 core 日志留 warn（`upstream_rejected`/`fallback=` 等结构化字段）；默认 Info，`RUST_LOG=debug` 可打开取流 trace 明细。
  耗时包含排队、读请求体、dispatch 与响应对象构造，不含流式媒体传输和外层 gzip/CORS。
- **`rust.log`**：核心侧日志，含注册、退役与播放门打点；上游错误分类是否出现取决于
  具体 handler/客户端日志路径，不能当成完整分类账。
- **管理页**：最近请求列表（页面最多 100 条）、设备池视图、Cookie 状态与探测结果；深色模式三态切换与分区单页导航（桌面左栏/手机底栏）。
- **`GET /healthz`**（免 token）：进程存活 + 池中条目数。
- **`GET /readyz`**（免 token）：池中至少一个条目才 200，不验证 `secret_key`。
- **`clients/python/live_probe.py`**：手动只读探针，产出可对比的 JSON 报告。

指标化（请求数/状态码/耗时、上游错误分类、池 gauge、播放门健康度、缓存字节数）
见 §9。

## 9. 指标（`GET /metrics`）

手写 Prometheus 文本格式，不引入任何依赖。默认需要 token；但启用
`--anonymous-read` 时，当前鉴权逻辑会让 `/metrics` 免 token。它报告池数量、门健康度与
缓存大小，属于运维细节，不应在不可信网络上靠 anonymous-read 公开。

| 序列 | 类型 | 含义 |
|---|---|---|
| `fqapi_build_info{version}` | gauge | 构建版本 |
| `fqapi_requests_total{status}` | counter | 按响应状态码计数（含被 token 层拒绝的 401/413） |
| `fqapi_request_duration_seconds_{count,sum,max}` | summary | 包含排队、读 body、dispatch 与响应对象构造；不含流式传输和外层 gzip/CORS，亚毫秒部分被截断 |
| `fqapi_devices` | gauge | 池中条目数（走核心 `/health`，与 `/readyz` 同一口径；不验证 `secret_key`） |
| `fqapi_cache_bytes` / `fqapi_cache_entries` | gauge | `src/` 顶层普通文件总字节与数量，含 sidecar、残留与无关文件；探测结果全局复用 30 秒 |
| `fqapi_playback_door_blocked{door,host}` | gauge | 该门是否正被冷却停用 |
| `fqapi_playback_door_empty{door,host}` | gauge | 该门上一次响应是否空 body |
| `fqapi_playback_door_last_success_age_seconds{door,host}` | gauge | 距上次成功的秒数，从未成功为 `-1` |

门列表遍历 `routes()` 而不是健康表：**从未被探测过的门也会出现**（显示为健康），
否则刚启动的进程会显示成"所有门都失败"。

**未提供的：上游错误分类。**`ClientError` 只有 `DeviceFailed`、`Transient`、
`EmptyPlaybackBody`、`Other` 等类别，`TooLarge` 是传输层错误并被映射为 `Other`。
`endpoints/base.rs` 在边界上把类别压成 `ApiError::Internal`，服务端拿到响应时类别已经
丢了；要按类计数需要改核心与服务端的错误传递契约。`base.rs` 本身已是登记偏离文件，
不再是逐字节一致文件。

设备序列来自当前 server 的池计数；缓存序列在拿不到媒体目录时省略。播放门列表为空时，
门序列整组省略。缓存探测结果是进程全局槽位且不按目录区分，核心在 30 秒内切换到另一
媒体目录时可能短暂报告旧目录统计。

## 10. 媒体缓存（`<data-dir>/src/`）

CENC 视频由媒体文件（可能是 `.mp4`、`.m4s` 或 `.ts`）与同名 `.key` sidecar 组成；
clear 视频不要求 sidecar，漫画图片则是解密后的明文文件。

**现状与自愈路径：**

| 情况 | 行为 |
|---|---|
| 已证明为 CENC 的文件没有有效 `.key` | 返回 **503** 并提示重新解析来源，绝不把密文当成功响应。已证明为 clear 的文件可直接服务；无法判断的文件可能走静态文件回退 |
| 缓存文件被手工删掉一半 | 能证明 clear 或带有效 key 的仍可服务；已证明 CENC 但缺 key 的返回 503 |
| 孤儿 `.key`（视频已不在） | LRU prune 会删（"它的视频没了就永远不会再被服务"） |
| 孤儿 `.part` / `.tmp` | **启动时清扫**（新增）：超过 2 小时的视为孤儿并删除。prune 刻意不碰在途文件，所以这是唯一的清理点 |
| 写入失败（磁盘满等） | 下载直接失败并清掉 `.part`（新增）；启动清扫兜底 |
| 缓存目录被整体删掉 | 启动会 `create_dir_all` 重建；内容重新下载 |
| 明文 MP4 残留（旧格式） | 启动时 `migrate_plaintext_video_cache` 只删"可证明是明文 MP4"的文件，删不掉的记进 `.cachefmt-v2-pending` 下次重试；永不阻塞启动 |

**已完成媒体预算 512 MiB**（视频与漫画图片共用）。淘汰主要按修改时间而非播放访问
时间，prune 异步且可能因并发跳过，刚下载文件在该轮被豁免；`.part` / `.tmp`、sidecar、
迁移标记和无关文件不计入预算，所以目录实际占用可能超过 512 MiB。

**手工清理**（服务停止时最安全）：

```bash
# 删除全部缓存：下次请求会重新下载
rm -rf "$DATA_DIR/src"
# 只清在途残留
find "$DATA_DIR/src" -maxdepth 1 \( -name '*.part' -o -name '*.tmp' \) -mmin +120 -delete
```

不要手工改写媒体文件或 `.key` 的内容：`cache_cenc_state` 靠解析容器判断加密状态。
无法判断的文件不会被迁移逻辑当作明文删除，服务时还可能走静态文件回退；应停服务后
整组删除并让客户端重新解析。
