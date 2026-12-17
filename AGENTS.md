# AGENTS.md

给在本仓库工作的 AI 代理与协作者的说明。

## 项目是什么

obsync：自托管的 Obsidian 同步服务端。Rust 网关把 CouchDB 封装在内部，对外提供同步面（LiveSync 设备）与管理面（Web 控制台）。完整设计在 `docs/`，**设计文档是实现的依据**；实现与文档冲突时，先修改文档并说明原因，再修改代码。

## 目录

- `crates/obsync/` — 网关：同步面、管理面、调和器、命令行（单一二进制，内嵌 `web/` 构建产物）
- `web/` — 控制台前端（React + Vite + TypeScript）
- `deploy/` — 参考部署
- `docs/` — 设计文档（入口：`docs/README.md`）
- `tests/e2e/` — 经 obsync 的 PouchDB 端到端复制
- `scripts/` — 发布附件的生成
- `.github/workflows/` — CI 与发布（`docs/08-deployment-operations.md` §2.5）

## 不可违背的安全约束

1. **CouchDB 永不暴露**：不映射端口，只在容器内部网络可达；一切外部访问必须经过 obsync。
2. **设备认证只用 HTTP Basic**：login + token；token 由服务端生成，只存 SHA-256 摘要，常量时间比较。没有 JWT、没有 Cookie 会话、没有任何认证回退。
3. **身份隔离**：同步面与管理面是两个监听、两棵路由树。设备凭据只在同步面有效，管理员凭据只在管理面有效。
4. **CouchDB 管理员凭据只用于调和器与管理面的运维逻辑**，绝不出现在同步面的代码路径中；同步转发只使用仓库的存储账号。
5. 转发时**移除客户端的 `Authorization` / `Cookie` 等认证信息**，注入存储账号凭据；移除上游的 `Set-Cookie`。
6. 同步面请求范围**默认拒绝**，只放行 `docs/04-sync-plane.md` 中的白名单。
7. **永不记录**机密：token、密码、Authorization、Cookie、存储账号密码、主密钥。唯一例外：自动生成的初始管理员密码在首次启动时直接写到 stderr 一次（不进结构化日志），且首次登录必须修改。
8. 认证与授权失败对外表现一致（统一 401），真实原因只写审计。
9. **管理员认证只用用户名 + 密码**（Argon2id），不使用 Passkey / WebAuthn。管理入口的开放方式由 `admin.access`（`private` / `public`）决定；`public` 必须经可信代理走 HTTPS。
10. **机密只通过文件提供**（`*_file` 配置项）；唯一例外是初始管理员密码（`OBSYNC_ADMIN_PASSWORD`）。主密钥与 CouchDB 管理员密码缺失时自动生成，但**已初始化的控制存储缺少主密钥时必须拒绝启动**，绝不生成替代密钥。
11. 管理操作只修改控制存储中的期望状态，CouchDB 的变更由调和器完成。

## 约定

- Rust：`cargo fmt`、`cargo clippy --all-targets -- -D warnings` 必须通过；库代码错误用 `thiserror`，入口用 `anyhow`。
- 依赖方向：`plane / cli → service → domain / policy`，`service → store / couch`；`policy` 与 `domain` 不依赖 HTTP 与 IO。
- 部署平台相关的信息只能来自 `config`，不得在业务模块中判断部署环境。
- 前端：TypeScript strict；API 类型由 obsync 生成的 OpenAPI 生成，不手写。
- 语言：
  - 设计文档使用中文。
  - 控制台界面至少支持中文与英文：文案全部走翻译资源，不在组件中硬编码；两种语言的资源必须同步更新。
  - 命令行输出、日志、API 错误的 `message` 一律使用英文；API 错误用稳定的 `code` 供控制台本地化。
  - 代码标识符、代码注释与提交信息使用英文。
- TLS、域名、反向代理不属于本产品，不要为此编写代码。

## 常用命令

```sh
cargo build                                   # 构建
cargo test                                    # 全部测试
# 针对真实 CouchDB 的测试（未设置变量时自动跳过）：
docker run -d --name obsync-couch-dev -p 127.0.0.1:15984:5984 \
  -e COUCHDB_USER=admin -e COUCHDB_PASSWORD=devpass couchdb:3.5
OBSYNC_TEST_COUCHDB_URL=http://admin:devpass@127.0.0.1:15984 cargo test
# 经 obsync 的 PouchDB 端到端复制（需要 Node；会占用 127.0.0.1:18080/18081）：
OBSYNC_TEST_COUCHDB_URL=http://admin:devpass@127.0.0.1:15984 tests/e2e/run.sh
cargo fmt --all --check                       # 格式检查
cargo clippy --all-targets -- -D warnings     # 静态检查（必须零警告）
cargo run -p obsync -- serve --config deploy/config.example.toml   # 本地运行
# 控制台（在 web/ 下，需要 pnpm）：
pnpm install && pnpm build    # 构建到 web/dist，之后重新构建 obsync 即可内嵌
pnpm dev                      # 开发服务器，/api 代理到 OBSYNC_ADMIN_URL（默认 http://127.0.0.1:8081）
pnpm check                    # API 类型是否最新、tsc、Biome、Vitest
# 控制台浏览器测试（需要真实 CouchDB 与 Playwright 的 Chromium；会占用 127.0.0.1:18082/18083）：
OBSYNC_TEST_COUCHDB_URL=http://admin:devpass@127.0.0.1:15984 pnpm e2e   # 首次需 pnpm exec playwright install chromium
cargo run -p obsync -- openapi > web/openapi.json && (cd web && pnpm gen:api)   # 管理 API 变更后
```

示例配置见 `deploy/config.example.toml`；任何配置项都可以用 `OBSYNC__<SECTION>__<KEY>` 环境变量覆盖。
