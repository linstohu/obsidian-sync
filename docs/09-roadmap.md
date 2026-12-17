# 09 · 路线图

> **这篇讲什么**：做到哪一步了、接下来做什么、还有哪些要用真实流量确认的事、主要风险。
> **谁该读**：想了解进度的人；准备参与开发、想挑一件事做的人。

**当前进度一览**：

| 里程碑 | 内容 | 状态 |
|---|---|---|
| M1 | 同步打通 | 已完成（2026-12-15） |
| M2 | 管理面（API） | 已实现，待部署验证 |
| M3 | 控制台 | 已实现，待部署验证 |
| M4 | 防护与运维 | 已实现，待部署验证 |
| M5 | 交付：`init` / `doctor` / `backup`、指标、镜像、部署文档 | 已实现，待第一次发布与真实 LiveSync 端到端测试 |

## 1. 里程碑

### M1 · 同步打通（已完成，2026-12-15）

- Cargo 工程、配置加载与启动校验、日志
- 控制存储与迁移、主密钥校验
- 首次启动自动初始化：CouchDB 管理员密码、主密钥、初始管理员
- 应用服务层与命令行：管理员（创建、重置密码、列出）、用户、仓库、设备（创建、轮换 token、列出）；设备 token 生成与 SHA-256 摘要
- 调和器：数据库、存储账号、`_security`、节点配置
- 同步面：设备认证、授权、数据库绑定、请求范围策略、请求头处理、流式转发、CORS
- 集成测试：针对真实 CouchDB 的调和器测试；`tests/e2e` 用 LiveSync 所用的 PouchDB 模块经 obsync 完成完整复制（推送、只读拉取、附件、检查点、`_selector` 过滤、长轮询、拒绝路径）
- **验收**：LiveSync 桌面端与移动端经 obsync 正常同步；CouchDB 没有映射任何端口
- **验收结果**：参考部署经 HTTPS 反向代理，macOS 桌面端与手机均为 LiveSync 模式：新设备从服务器拉取完整 vault；双向编辑约 5–6 秒到达对端；两端空闲 5 分钟以上后实时同步仍然有效；CouchDB 未映射端口。验收中发现拉取时 `_changes` 带 `revs` 参数被拒，已修复（[04 §4.5](04-sync-plane.md)）

### M2 · 管理面（已实现，待部署验证）

- 入口守卫（private / public）、管理员登录、会话、重新验证、CSRF、安全响应头、登录失败预算
- 全部管理 API、审计、告警、SSE 事件
- OpenAPI 生成：`obsync openapi`，规范提交在 `web/openapi.json`
- 仓库删除也在 M2 实现（调和器已支持删除）

### M3 · 控制台（已实现，待部署验证）

- 前端工程、API 类型生成、内嵌进二进制
- 中英双语：翻译资源、语言切换、按 `code` 本地化错误
- 登录、概览与开始使用清单、创建仓库、添加设备（二维码 + 等待连接）
- 用户 / 仓库 / 设备的列表与详情
- 审计时间线、管理员管理、系统信息
- Playwright 覆盖关键流程（[06 §5](06-admin-console.md)）

### M4 · 防护与运维（已实现，待部署验证）

- 同步面失败预算、锁定、单设备限流与并发、熔断
- 安全页、告警处理、令牌轮换、仓库维护（压缩、存储账号轮换；重置与删除已在 M2 提供；新增账号与设备更换账号不再提供，见 [05 §7.2](05-admin-plane.md)）
- 命令面板、深色模式、移动端布局；axe 检查 WCAG 2.2 AA（[06 §5](06-admin-console.md)）
- 测试：失败预算、限流、熔断与轮换各有单元测试与真实 CouchDB 测试；`tests/e2e/limits.js` 用 PouchDB 验证 429 后的恢复；Playwright 覆盖锁定与解除、泄露告警的确认与经轮换解决、压缩、存储账号轮换期间同步不中断
- **待验证**：真实 LiveSync 遇到 `429` / `503` 与 `Retry-After` 时的表现（见 §2）

### M5 · 交付

- `init` 命令（已实现：`deploy/init.sh`，见 [08 §4.2](08-deployment-operations.md)）
- `doctor` 命令（已实现，见 [08 §4.1](08-deployment-operations.md)）
- 备份与恢复：`obsync backup` / `restore` 与 `deploy/backup.sh` / `restore.sh`，运行中备份控制存储与 CouchDB 数据（已实现，见 [08 §7](08-deployment-operations.md)）
- 指标与健康检查（已实现：`/healthz`、`/readyz`、`/metrics`，见 [08 §8](08-deployment-operations.md)）
- 审计清理（已实现：按 `storage.audit_retention` 每天清理，见 [07 §5](07-data-model.md)）
- 多架构镜像、SBOM 与签名、参考 `compose.yaml`（发布流程与 CI 已实现，见 [08 §2.5](08-deployment-operations.md)；待第一次发布验证）
- 端到端测试：
  - Playwright 覆盖控制台关键流程、PouchDB 覆盖复制路径（已实现，在 CI 中运行，见 [08 §2.5](08-deployment-operations.md)）
  - 真实 LiveSync 流量（未开始）。可用 LiveSync 官方的命令行版本 `ghcr.io/vrtmrz/livesync-cli`：它与插件共用同一套同步核心，可以在 CI 中完成写入、`rebuild`、`fetch`、双向同步与端到端加密
- 部署文档（已完成：安装、`init`、`doctor`、升级、备份与恢复、发布、可观测性，见 [08](08-deployment-operations.md)）
- 来自部署验证（2026-12-16，只重建 obsync 后容器 DNS 解析不了 `couchdb`，两个入口同时不可用，见 [08 §6.1](08-deployment-operations.md)）：
  - 等待 CouchDB 时区分名称解析失败、连接被拒、超时、拒绝凭据与版本过低，并给出对应的排查提示（已实现，见 [02 §4.5](02-architecture.md)、[08 §3.1](08-deployment-operations.md)）
  - `doctor` 检查 CouchDB 主机名能否解析、能否连接（已实现）
  - CouchDB 不可用时先开始监听：同步面返回 `503`，管理面可登录并显示 CouchDB 不可达（已实现，见 [02 §4.5](02-architecture.md)）

## 2. 需要用真实流量确认的事项

无法从文档确定、必须拿真实的 LiveSync 和 CouchDB 验证的事项。已确认的写明了结论，未确认的写明了影响：

| 事项 | 影响 | 里程碑 |
|---|---|---|
| LiveSync 实际调用的端点与查询参数全集 | 校准请求范围白名单。已按 LiveSync 源码与 PouchDB 9 端到端测试校准，并经真实插件（桌面端与移动端的拉取、实时同步）验收；验收中补充了 `_changes` 的 `revs`（见 [04 §4.5](04-sync-plane.md)）。以后新出现的被拒参数会以 `unsupported query parameter` 记入日志 | M1 |
| LiveSync 是否访问 `/`、`/_session`、`/_node/_local/_config`，以及被拒绝时的表现 | 已确认：PouchDB 复制前读取 `GET /`，改为返回最小兼容响应（[04 §4.5](04-sync-plane.md)）；`/_node/_local/_config` 只由可选的配置检查面板访问，继续拒绝；不访问 `/_session` | M1 |
| LiveSync 对 `401`、`429`、`502`、`503` 与 `Retry-After` 的处理 | 失败预算、熔断与启动未就绪（[02 §4.5](02-architecture.md)）时的实际体验。已知：PouchDB 在 `429` 后能自动恢复（`tests/e2e/limits.js`）；真实 LiveSync 未验证 | M1 / M4 / M5 |
| LiveSync Setup URI 的编码格式 | 已确认：LiveSync 除加密的 Setup URI（`settings=`，需要口令，加密算法在 0.25.2 改变且与旧版不兼容）外，还接受**设置二维码**链接 `obsidian://setuplivesync?settingsQR=`，内容是按插件 `KeyIndexOfSettings` 排列、用 `encodeAnyArray`（npm `octagonal-wheels`）编码的数组，不加密。控制台二维码采用后者，只填远端类型与四项连接信息（[06 §3.3](06-admin-console.md)），编码由单元测试对照插件自带的解码器验证。待真实插件扫码验收；不支持 `settingsQR` 的旧版插件改为手动填写 | M3 |
| `_bulk_docs` 流式检查 `_id` 的性能 | 是否需要调整检查方式。M1 验收中的日常同步没有发现问题，大仓库的首次上传尚未测量 | M1 |
| 参考 compose 整体启动 | 已确认：CouchDB 等待 obsync 生成的密码文件、入口脚本以 root 读取共享卷后降权，这一启动方式成立。已在 Debian 13 上的全新安装、更新重建、从源码部署与模拟的发布安装中反复验证，也是实际部署一直使用的方式 | M5 |

## 3. 风险

可能出问题的地方，以及事先准备的应对：

| 风险 | 应对 |
|---|---|
| LiveSync 升级引入新的端点 | 白名单拒绝会在指标与审计中体现；发布说明写明经过测试的 LiveSync 版本；真实 LiveSync 端到端测试完成后，用它覆盖新版本 |
| CouchDB 行为变化 | 固定测试的 CouchDB 版本；`doctor` 检查版本 |
| 发布流程尚未真正运行过 | 工作流已用 actionlint 检查，构建、多架构清单、SBOM 与发布附件已在本地模拟；arm64 原生构建、cosign 签名与 GHCR 推送要在第一次发布时确认（[08 §2.5](08-deployment-operations.md)） |
| 部署者忽略网络约定（例如映射了 5984） | `doctor` 检查；obsync 就绪后从公开地址探测一次，CouchDB 应答时写 warn 日志与审计（[08 §3.1](08-deployment-operations.md)） |

## 4. 将来

目前不在计划内，但设计上留了余地：

- 其他部署平台的移植：只增加配置来源与打包方式，不修改业务模块。
- 中文、英文以外的界面语言。
- 按仓库的存储配额与告警。
