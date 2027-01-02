# 文档索引

现行手册直接放在 `docs/` 下；历史方案与分析归档在
[`archive/`](archive/)，**已冻结，勿按此实现**，仅作决策背景与
溯源参考。

## 现行手册

| 文档 | 是什么 | 给谁看 |
|---|---|---|
| [API.md](API.md) | 全部接口明细（165 条文档路径，check_api_doc 钉住与代码同步） | 调用方 / 前端 |
| [OPERATIONS.md](OPERATIONS.md) | 部署、参数与环境变量、数据目录与备份、排障 | 部署者 |
| [ACCOUNT-WRITE-API.md](ACCOUNT-WRITE-API.md) | 账号接口族状态与验证记录 | 调用方 / 维护者 |
| [DEVELOPMENT.md](DEVELOPMENT.md) | 开发流程、分支与完整门禁、发布流程 | 贡献者 / 代理 |
| [CODING.md](CODING.md) | 编码原则 | 贡献者 / 代理 |
| [UPSTREAM.md](UPSTREAM.md) | 上游基线与逐文件偏离登记（唯一权威，GPL-3.0 声明） | 维护者 |
| [UPSTREAM-PROFILE.md](UPSTREAM-PROFILE.md) | 协议异常定位与风控登记、常量清单 | 维护者排障 |
| [PLUGIN-PROTOCOL.md](PLUGIN-PROTOCOL.md) | 插件协议阶段 0–1 契约（阶段 2–5 已决定不做） | 调用方 / 维护者 |

## 归档（冻结）

| 文档 | 是什么 |
|---|---|
| [archive/PORTING-ANALYSIS.md](archive/PORTING-ANALYSIS.md) | 移植期方案分析（历史） |
| [archive/backend-analysis.md](archive/backend-analysis.md) | 移植前后端分析快照（历史） |
| [archive/CLIENT-MIGRATION.md](archive/CLIENT-MIGRATION.md) | 客户端双模式未实施方案（前端已拆独立仓库） |
