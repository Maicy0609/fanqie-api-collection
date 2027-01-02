# fanqie-api-collection

[![CI](https://github.com/Maicy0609/fanqie-api-collection/actions/workflows/ci.yml/badge.svg)](https://github.com/Maicy0609/fanqie-api-collection/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Maicy0609/fanqie-api-collection)](https://github.com/Maicy0609/fanqie-api-collection/releases)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue.svg)](LICENSE)

**把番茄小说/短剧/漫画/听书的后端能力变成一个自己能跑的 HTTP 服务**：165 条文档路径，统一走 `http://127.0.0.1:18921/api/v1/...` + Bearer token，任何前端或脚本都能接。移植自 fqapp（现 [novel-sound](https://github.com/ch6vip/novel-sound)）的 Rust 核心，独立维护。当前发布版本 **v1.3.0**，变更见 [`CHANGELOG.md`](CHANGELOG.md)。

主链签名为逆向自番茄小说 Android 版（7.4.7.32）的 metasec v04.10.03 六神签名（x-khronos / x-argus / x-gorgon / x-helios / x-ladon / x-medusa，含 aid=1967/8662 两套常数与设备注册同链），逆向记录、配方与样本全公开在 [fanqie-apk](https://github.com/Maicy0609/fanqie-apk)（CC BY-NC-SA 4.0）。

## 现在支持什么功能

| 领域 | 接口 |
|---|---|
| 小说 | 搜索、联想词、AI 搜索、分类、榜单、书单、详情、目录、正文、批量章节、章节摘要、本章说、互动小说、继续阅读推荐 |
| 短剧 | 详情、批量详情、取流、清晰度列表、备用直链、AVC 换流、剧评、弹幕、续看、关联推荐 |
| 漫画 | 详情、阅读配置、多图正文、图片解密、相关推荐 |
| 听书 | 音频播放、批量播放、播放地址、TTS、流式 TTS、音色列表 |
| 评论 | 段评、书评、剧评、弹幕、回复列表、段评发表、段评回复 |
| 账号 | 书架、历史、阅读进度、追更、书签、划线、订阅、催更、短剧书架、个性化推荐 |
| 账号写 | 书架增删、分组移动、进度同步、追更增删、书签增删、订阅删除、催更、短剧书架更新、书单增改、纠错反馈 |
| 阅读器 | 词典、书卡、高亮、字体、阅读策略 |
| 其它源 | 书旗独立源 |
| 服务 | 管理页、深色模式、Cookie 网页登录、健康检查、Prometheus 指标、Docker 部署、插件能力声明 |

正文、漫画图片直接解密，短剧直接取流；登录 Cookie 后书架、进度、推荐全同步。全部接口明细见 [`docs/API.md`](docs/API.md)。

## 快速开始

需要 Rust 1.100.1（`rust-toolchain.toml` 钉死，rustup 自动切换）或 Docker。运行时需要能访问上游的网络，首次启动会在后台注册设备池。

```bash
git clone https://github.com/Maicy0609/fanqie-api-collection.git
cd fanqie-api-collection
cargo build --release --workspace --locked
./target/release/fqapi-server --token change-me --data-dir ./data
```

另开终端验证（`healthz` 不需要 token，设备池还没注册完时 `devices` 为 0 也正常）：

```bash
curl http://127.0.0.1:18921/healthz
# {"devices":0,"status":"ok"}
curl -H "Authorization: Bearer change-me" \
     "http://127.0.0.1:18921/api/v1/search?query=%E5%89%91%E6%9D%A5"
```

没给 token（`--token` / `FQ_API_TOKENS`）会直接拒绝启动。账号功能在管理页 `/admin` 登录 Cookie（网页登录或手动粘贴），细节见 [`docs/ACCOUNT-WRITE-API.md`](docs/ACCOUNT-WRITE-API.md)；数据目录、备份、参数与环境变量见 [`docs/OPERATIONS.md`](docs/OPERATIONS.md)。

Docker：

```bash
export FQ_API_TOKENS=$(openssl rand -hex 32)
docker compose -f deploy/docker-compose.yml up -d --build
```

### 五分钟上手链路

搜索 → 详情 → 目录 → 正文 → 段评（下例 token 用 `fqtest`，正式部署换自己的）。响应多为上游形状透传，关键字段在每步注明；业务错误可能 HTTP 200 且 `code != 0`，客户端必须看 body 的 `code`。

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

Python 参考客户端在 `clients/python/`（纯标准库，覆盖常用子集）：

```bash
export FQ_API_TOKEN=your-token
python clients/python/fqapi_client.py search 剑来
```

## 部署前必须知道

- **单实例设计，适合个人/小团队**：多实例各自注册设备、放大上游风控风险。
- **上游随时可能改协议或轮换签名密钥**，届时接口会失效，只能更新本项目；要改的常量清单在 [`docs/UPSTREAM.md`](docs/UPSTREAM.md) §6。
- **`pool.key` 与加密的 `device_pool.json` 必须成对备份**，整份数据目录按凭据保护（见 [`docs/OPERATIONS.md`](docs/OPERATIONS.md)）。
- 账号路由默认 `read` 档（只读采集），账号写与个性化推荐须 `--account=write` 开启；不需要采集时 `--account=off`。
- 核心与上游冻结基线 `11f463a9` 的关系以文件为单位登记（identical 60 / deviates 47 / not_ported 5 / local_only 34），见 [`docs/UPSTREAM.md`](docs/UPSTREAM.md) §3。

## 仓库结构

```
crates/fqapi-core/    # 移植核心：签名、设备池、上游、解密、端点分发
crates/fqapi-server/  # HTTP 外壳：鉴权、管理页、健康/指标、配置
clients/python/       # 参考客户端 + e2e
scripts/              # smoke、API 文档与上游基线检查
deploy/               # docker-compose 示例
docs/                 # API / OPERATIONS / DEVELOPMENT / UPSTREAM 等手册
```

## 文档导航

- **使用者**：接口怎么调 → [`docs/API.md`](docs/API.md)；部署排障 → [`docs/OPERATIONS.md`](docs/OPERATIONS.md)；账号写 → [`docs/ACCOUNT-WRITE-API.md`](docs/ACCOUNT-WRITE-API.md)
- **开发者**：开发合并与完整门禁 → [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md)（代理/贡献者先读 [`AGENTS.md`](AGENTS.md)）；编码原则 → [`docs/CODING.md`](docs/CODING.md)
- **上游与协议**：偏离登记 → [`docs/UPSTREAM.md`](docs/UPSTREAM.md)；协议异常定位 → [`docs/UPSTREAM-PROFILE.md`](docs/UPSTREAM-PROFILE.md)；插件协议 → [`docs/PLUGIN-PROTOCOL.md`](docs/PLUGIN-PROTOCOL.md)
- 全部文档索引 → [`docs/README.md`](docs/README.md)；历史方案与分析（冻结，勿按此实现）→ [`docs/archive/`](docs/archive/)

## 许可

GPL-3.0，ch6vip/fqapp 衍生作品，见 `NOTICE` 与 `LICENSE`；分发二进制/镜像须按 GPL-3.0 §6 提供对应源码。与内容提供方无隶属关系；不内置内容库，部署者自行评估缓存存储与分发责任。

## Star History

[![Star History Chart](https://api.star-history.com/svg?repos=Maicy0609/fanqie-api-collection&type=Date)](https://www.star-history.com/#Maicy0609/fanqie-api-collection&Date)
