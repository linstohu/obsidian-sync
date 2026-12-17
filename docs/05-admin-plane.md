# 05 · 管理面

> **这篇讲什么**：管理入口怎么挡住无关来源；管理 API 的约定和全部接口；事件推送；初始管理员怎么来；仓库的生命周期。
> **谁该读**：改动管理面或控制台的人；写脚本调用管理 API 的人。部署者只需要读 §2（入口守卫）和 §6（初始管理员）。
> **前置**：认证与会话的安全规则见 [03 §5](03-security.md)。

管理面（默认监听 `8081`）服务管理员，提供控制台页面、管理 API、事件流、健康检查与指标。它和同步面是两套完全独立的路由，设备凭据在这里无效。

## 1. 路由总览

除了登录、控制台页面和存活检查，其余路径都要先登录：

| 路径 | 需要登录 | 说明 |
|---|---|---|
| `/`、`/assets/*` | 否 | 控制台（内嵌的单页应用）；未知路径回退到 `index.html` |
| `/api/auth/login` | 否 | 登录 |
| `/healthz` | 否 | 进程存活 |
| `/readyz` | 是 | 控制存储与 CouchDB 可用、首次调和已完成；未就绪时返回 `503` 与原因代码（[02 §4.5](02-architecture.md)） |
| `/metrics` | 是 | Prometheus 指标（[08 §8](08-deployment-operations.md)） |
| `/api/*`（其余） | 是 | 管理 API |
| `/api/events` | 是 | SSE 事件流 |

`/readyz` 与 `/metrics` 也可以通过配置 `admin.metrics_cidrs` 允许指定网络免登录访问，便于接入监控系统。

## 2. 入口守卫

**一句话**：入口守卫在任何路由之前执行，决定一个请求能不能进入管理面。`private` 模式下，不在允许范围内的来源会被直接断开，连登录页都看不到。

部署时这几个配置项怎么填、怎么验证，见 [08 §3.2](08-deployment-operations.md)。这里是规则本身：

- `admin.access = "private"`：客户端 IP（按 `admin.trusted_proxies` 解析）不在 `admin.allowed_cidrs` 中时，直接关闭连接，不返回任何内容。TCP 对端既不在 `allowed_cidrs` 也不是可信代理时，在读取请求之前就关闭；经可信代理到达的请求逐个按 `X-Forwarded-For` 解析出的客户端判断。为了能"不响应地关闭"，管理面不使用 `axum::serve`，而是自己的接受循环（hyper 服务返回错误即断开连接）。
- `admin.access = "public"`：不检查来源；但请求必须来自 `admin.trusted_proxies` 且带 `X-Forwarded-Proto: https`（取最近一跳，即最后一个值），否则返回 `421 https_required`，并在日志中提示配置错误。
- 请求是否经 HTTPS 到达：TCP 对端是可信代理且 `X-Forwarded-Proto` 为 `https`。直接连接的客户端声明的该头一律忽略。HTTPS 时发送 HSTS，会话 Cookie 使用 `__Host-` 前缀与 `Secure`。
- 管理入口的源（CSRF 检查用，见 [03 §5.5](03-security.md)）：配置了 `admin.public_url` 时为其源；否则为浏览器实际使用的协议加 `Host` 头。

## 3. API 约定

所有管理 API 共同遵守的规则。写客户端代码时，先看这一节：

- 前缀 `/api`，请求与响应均为 JSON。
- 错误格式：`{"error": {"code": "vault_name_taken", "message": "…", "details": {}}}`；`code` 稳定，供控制台本地化；`message` 固定为英文，只用于排障与命令行。
- 列表：游标分页（`?cursor=&limit=`），支持过滤参数。响应为 `{"items": [...], "next_cursor": "…" | null}`；按创建顺序排列（ID 为 UUIDv7），`next_cursor` 是本页最后一项的 ID；`limit` 默认 50，最大 200。管理员列表不分页。
- 请求体字段严格校验：未知字段、未知枚举值返回 `400 invalid_body`；查询参数错误返回 `400 invalid_query`；字段内容不合规返回 `400 invalid_field`（`details.field`）。
- 业务规则拒绝的修改返回 `409`，`code` 说明原因：`already_exists`、`last_admin`、`cannot_delete_self`、`user_has_vaults`、`vault_state`（仓库当前状态不允许该操作）、`not_due`（备份提醒未到期或已关闭，不能暂不提醒）。
- 需要重新验证的操作：添加与删除管理员、删除用户、重置仓库、删除仓库。
- 写操作返回完整的最新对象；涉及调和的写操作返回 `202` 与过程状态。
- 需要重新验证的操作在验证过期时返回 `403 {"error":{"code":"reauth_required"}}`，前端弹出密码框后重试。
- OpenAPI 规范由网关从代码生成（utoipa，处理函数上的注解），前端类型由规范生成。规范提交在 `web/openapi.json`，用 `obsync openapi > web/openapi.json` 重新生成；测试会检查提交的规范与代码一致，并检查每个 `/api` 路由都有文档。
- 控制台静态资源由 rust-embed 在编译时嵌入（`web/dist`）。`/api` 之外的 GET 请求返回控制台：`assets/` 下带哈希的文件缓存一年，其余文件与回落的 `index.html` 每次重新验证（ETag）；像文件名的路径不存在时返回 404，其余路径回落到 `index.html`，以支持前端路由。编译时没有 `web/dist` 也能构建，页面会提示控制台未构建，API 不受影响。`/api` 下的未知路径仍返回 JSON 的 `404 not_found`。

## 4. API 清单

按资源分组列出。对象字段都写在各小节表格下方；完整的请求与响应结构以 `web/openapi.json` 为准。

### 4.1 认证与管理员

| 方法 | 路径 | 说明 |
|---|---|---|
| POST | `/api/auth/login` | 用户名 + 密码 |
| POST | `/api/auth/logout` | |
| POST | `/api/auth/reauth` | 重新输入密码 |
| GET | `/api/auth/me` | 当前管理员 |
| POST | `/api/auth/password` | 修改自己的密码（需要当前密码） |
| GET | `/api/auth/sessions` | 自己的活跃会话 |
| DELETE | `/api/auth/sessions/{id}` | 强制下线 |
| GET | `/api/admins` | 管理员列表 |
| POST | `/api/admins` | 添加管理员（重新验证） |
| DELETE | `/api/admins/{id}` | 删除管理员（重新验证；不能删除最后一个） |

- 登录、`me` 与重新验证返回当前管理员：`{id, username, must_change_password, session: {id, created_at, reauth_until}}`；`reauth_until` 为空表示重新验证已过期。登录成功同时下发会话 Cookie。
- 登录失败统一为 `401 invalid_credentials`；来源 IP 被锁定时为 `429 login_locked`，带 `Retry-After` 与 `details.retry_after_seconds`。未登录或会话失效为 `401 unauthenticated`，并清除 Cookie。
- 会话列表中的 `id` 是会话摘要前 16 字节的十六进制，只用于展示和强制下线，无法据此构造 Cookie。
- 重新验证与修改密码时输错当前密码，与登录失败一样计入来源 IP 的失败预算。

### 4.2 概览与事件

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/overview` | 健康状态、熔断状态、未确认告警数、仓库与设备统计、在线设备、备份提醒 |
| POST | `/api/backup/reminder/dismiss` | 暂不提醒备份：一个提醒间隔之内不再提醒；返回新的 `backup`。提醒未到期或已关闭时返回 `409 not_due` |
| GET | `/api/events` | SSE，见 §5 |

- 备份：`backup` 为 `{last_at, due, reminder_days}`。`last_at` 是上次成功备份的时间（毫秒，从未备份为 `null`）；`due` 表示应当提醒；`reminder_days` 是提醒间隔（天），`0` 表示提醒已关闭。规则见 [06 §3.1](06-admin-console.md)。概览与系统信息都包含它；系统信息在控制存储不可读时省略它。
- 概览：`{health: {control_store, couchdb, not_ready}, backup, breaker, unacknowledged_alerts, vaults: {total, provisioning, ready, disabled, resetting, deleting, failing}, devices: {total, active, disabled, online, never_seen}, online_devices}`；`breaker` 为 `{state, until, level}`：`state` 为 `closed`、`open` 或 `half_open`，`until` 是打开状态结束的时间（毫秒），`level` 是连续打开的次数；`online_devices` 最多 20 台。`not_ready` 在 obsync 就绪之前为 `{code, message, hint}`，就绪后为 `null`：`code` 是稳定的原因代码（列表见 [02 §4.5](02-architecture.md)），供控制台本地化；`message` 与 `hint` 是英文原文，与日志相同。

### 4.3 用户

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/users` | 列表（含仓库数、设备数） |
| POST | `/api/users` | 创建 |
| GET | `/api/users/{id}` | 详情 |
| PATCH | `/api/users/{id}` | 修改名称、备注；停用或启用 |
| DELETE | `/api/users/{id}` | 删除（重新验证；名下不能有仓库） |

用户：`{id, name, display_name, note, status, created_at, updated_at, vaults, devices}`。`PATCH` 接受 `display_name`、`note`（`null` 或空字符串清除）、`status`（`active` / `disabled`）。停用用户后，其所有设备的下一个请求即被拒绝。

### 4.4 仓库

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/vaults` | 列表（含状态、大小、文档数、设备数），可按 `user_id` 过滤 |
| POST | `/api/vaults` | 创建，返回 `202` |
| GET | `/api/vaults/{id}` | 详情与 CouchDB 统计 |
| PATCH | `/api/vaults/{id}` | 改名；停用或启用 |
| POST | `/api/vaults/{id}/compact` | 压缩，返回 `202` |
| POST | `/api/vaults/{id}/reset` | 重置数据（重新验证），返回 `202` |
| POST | `/api/vaults/{id}/reconcile` | 立即调和 |
| DELETE | `/api/vaults/{id}` | 删除（重新验证，需要在请求中带上仓库名确认），返回 `202` |
| GET | `/api/vaults/{id}/storage-accounts` | 存储账号列表 |
| POST | `/api/vaults/{id}/storage-accounts/{aid}/rotate` | 轮换（换成新账号），对设备透明，返回 `202` |

仓库：`{id, user_id, user_name, name, couch_db, state, last_error, last_reconciled_at, created_at, updated_at, devices, stats}`。`stats` 取自 CouchDB 的 `GET /{db}`：`{doc_count, doc_del_count, file_size, active_size}`；仓库没有数据库（`provisioning`、`resetting`、`deleting`）或 CouchDB 不可用时为 `null`。CouchDB 不提供"最近写入时间"，控制台用设备的最近活动时间代替。

- 创建：`{user_id, name}`，返回 `202` 与 `provisioning` 状态的仓库，并立即触发调和。
- `PATCH`：`name` 改名；`state` 为 `disabled` 停用 `ready` 仓库，为 `ready` 启用 `disabled` 仓库。
- 删除：请求体 `{"confirm_name": "<仓库名>"}`，与仓库名不一致返回 `400 invalid_field`。`provisioning`、`ready`、`disabled` 状态的仓库可以删除；之后由调和器删除数据库与存储账号，再移除仓库与设备记录。

### 4.5 设备

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/devices` | 列表，可按用户、仓库、状态、在线情况过滤 |
| POST | `/api/devices` | 创建；响应中**一次性**包含连接信息与 token |
| GET | `/api/devices/{id}` | 详情（不含 token） |
| PATCH | `/api/devices/{id}` | 改名、修改访问级别、停用或启用 |
| POST | `/api/devices/{id}/rotate-token` | 轮换 token；旧 token 立即失效；一次性返回新 token |
| DELETE | `/api/devices/{id}` | 删除 |

设备：`{id, user_id, user_name, vault_id, vault_name, name, platform, login, access, status, created_at, token_rotated_at, first_seen_at, last_seen_at, last_ip, last_user_agent, online}`。`online` 表示最近 3 分钟内有请求（活动每 30 秒落盘一次，`_changes` 长轮询最长 60 秒）。列表可按 `user_id`、`vault_id`、`status`、`online` 过滤。

- 创建：`{vault_id, name, platform?, access?, login?}`，返回 `201` 与 `{device, connection}`；`access` 默认 `read_write`；不给 `login` 时由用户名与设备名生成。正在删除的仓库不能添加设备。
- 轮换 token 返回 `{device, connection}`。连接信息只在这两个响应中出现，API 响应一律 `Cache-Control: no-store`。

连接信息结构：

```json
{
  "server_url": "https://sync.example.com",
  "database": "v_0193c7…",
  "username": "alice-iphone",
  "password": "obs_…"
}
```

`server_url` 来自配置项 `sync.public_url`。端到端加密口令不由服务端生成，也不经过服务端。

### 4.6 安全与审计

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/security/lockouts` | 当前锁定（同步面与管理面）：`[{key, until, level}]` |
| DELETE | `/api/security/lockouts/{key}` | 解除锁定 |
| GET | `/api/alerts` | 告警列表 |
| POST | `/api/alerts/{id}/ack` | 确认告警 |
| GET | `/api/audit` | 审计日志，按时间、操作者、对象、动作过滤 |

- 锁定的 `key` 形如 `admin_login:<IP>`（管理面登录）、`sync_ip:<IP>` 与 `sync_login:<login>@<IP>`（同步面，见 [04 §6](04-sync-plane.md)）。锁定只保存在内存中，重启后清零（见 [03 §9](03-security.md)）。
- 告警列表按时间倒序，可按 `open`（是否未解决）、`acked`（是否已确认）过滤。确认告警写审计 `alert.acked`，重复确认保留第一次的确认人与时间。
- 审计查询按时间倒序；参数 `from`（含）与 `to`（不含）为毫秒时间戳，`actor_kind`、`actor_id`、`target_kind`、`target_id` 精确匹配，`action` 为精确动作或以 `.` 结尾的前缀（如 `vault.`）。

### 4.7 系统

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/system` | 版本、配置摘要（不含机密）、CouchDB 版本与检查结果 |
| POST | `/api/system/check` | 立即执行一次完整检查与调和 |

- 系统：`{version, config, couchdb: {reachable, version, version_supported, minimum_version, node_config}, not_ready, backup}`，`not_ready` 同概览。`config` 是配置摘要，不含任何机密文件路径；CouchDB 地址去掉用户信息。`node_config` 逐项列出调和器维护的节点配置及其当前值。
- `POST /api/system/check` 请调和器立即执行一次完整调和（节点配置与所有仓库，忽略退避），并返回当前的系统信息；调和在后台进行，结果通过事件流与告警体现。

## 5. 事件流

**一句话**：控制台通过一条长连接（SSE，服务端推送事件）实时得知仓库、设备、告警的变化，不需要反复刷新。

`GET /api/events`（SSE）推送以下事件，控制台据此更新缓存，无需轮询：

| 事件 | 触发 |
|---|---|
| `vault.updated` | 仓库状态变化（创建、就绪、重置、删除进度） |
| `device.connected` | 设备第一次认证成功 |
| `device.presence` | 设备上线或离线 |
| `lockout.changed` | 锁定产生或解除 |
| `alert.raised` / `alert.resolved` | 告警变化 |
| `breaker.changed` | 熔断状态变化（M4） |
| `health.changed` | CouchDB 可用性变化 |

事件只包含对象 ID 与状态摘要，不包含机密。断线重连时使用 `Last-Event-ID` 补发，补发不了时前端整体刷新数据。

实现要点（写控制台或调试事件时才需要）：

- 事件来源：后台任务每 2 秒比较一次控制存储的快照（仓库状态与错误、设备的首次连接与在线状态、未解决告警、登录锁定），把差异作为事件发布；CouchDB 可用性每 10 秒探测一次。这样命令行（另一个进程）与调和器造成的变化也会出现，不需要每个写入点单独通知。代价是事件最多延迟约 2 秒，设备在线状态还受活动每 30 秒落盘的影响。
- 事件格式：`event:` 为事件名，`data:` 为 JSON，`id:` 为 `<启动标识>-<序号>`。仓库被移除时发送 `vault.updated`，`state` 为 `deleted`。
- 补发：保留最近 1024 个事件。`Last-Event-ID` 来自本次启动且仍在保留范围内时补发其后的事件；否则（重启过、落后太多、格式不对）先发送 `event: resync`，前端应整体刷新。订阅者处理过慢时同样收到 `resync`。
- 连接每 15 秒发送一次保活注释。每 60 秒检查一次会话，会话失效即结束；检查**不**刷新会话的活跃时间，开着的事件流不会让会话永不过期。
- 关闭进程时，事件流在 5 秒宽限期后被断开。

## 6. 管理员的初始化

**一句话**：第一次启动时 obsync 自动创建一个管理员。你可以事先指定密码；不指定的话，密码会在启动日志里显示一次，首次登录后必须修改。

具体规则：

- 网关启动时，如果控制存储中没有任何管理员，就创建初始管理员，用户名取 `OBSYNC_ADMIN_USERNAME`（默认 `admin`）：
  1. 部署者设定了 `OBSYNC_ADMIN_PASSWORD` 或 `OBSYNC_ADMIN_PASSWORD_FILE`：通过密码策略检查后使用；不满足策略则拒绝启动。
  2. 没有设定：生成一个易输入的强密码，只在首次启动时向标准错误输出显示一次，并把该管理员标记为"首次登录必须修改密码"。
- 被标记为必须修改密码的管理员登录后，除修改密码、登出与 `GET /api/auth/me` 外的所有管理 API 都返回 `403 {"error":{"code":"password_change_required"}}`，控制台直接进入修改密码页面。
- 一旦存在管理员，初始管理员配置在之后的启动中被忽略，日志中给出告警，建议从环境中移除。
- 创建初始管理员写入审计（`admin.created`，操作者为 `system`），审计中只记录密码来源（生成 / 设定），不记录密码。
- 忘记密码：在主机的 `deploy/` 目录执行 `./obsync admin reset-password <用户名>`（[08 §4](08-deployment-operations.md)），同时使该管理员的所有会话失效。

## 7. CouchDB 运维

管理面的写操作只修改控制存储中的期望状态，CouchDB 的变更全部由调和器完成（见 [02 §3](02-architecture.md)）。直接调用 CouchDB 的只有以下只读或无状态操作：

| 操作 | CouchDB 调用 |
|---|---|
| 仓库统计 | `GET /{db}` |
| 压缩 | `POST /{db}/_compact` |
| 版本与节点检查 | `GET /`、`GET /_node/_local/_config/...` |

### 7.1 仓库生命周期

仓库在任一时刻处于下图中的一个状态。日常只会看到 `ready`（正常）和 `disabled`（停用）；其他状态是创建、重置、删除过程中的过渡状态，通常几秒内结束。

```
            创建
             │
             ▼
      ┌─────────────┐   调和完成   ┌────────┐  停用   ┌──────────┐
      │ provisioning │────────────▶│ ready  │◀──────▶│ disabled │
      └─────────────┘              └───┬────┘  启用   └────┬─────┘
                                       │ 重置                │
                                       ▼                     │
                                 ┌───────────┐               │
                                 │ resetting │──▶ ready      │
                                 └───────────┘               │
                     删除（ready / disabled / provisioning）  │
                                       ▼◀────────────────────┘
                                 ┌──────────┐  调和完成
                                 │ deleting │──────────▶ 记录被移除
                                 └──────────┘
```

- 只有 `ready` 状态的仓库接受设备同步；其他状态下其设备的请求返回 `401`。
- **重置数据**：删除并重建数据库，存储账号和设备保持不变。适用于远端数据损坏、需要从某台设备重新上传的场景。仓库为空时，读写设备也可以通过 LiveSync 的"覆盖服务器"触发重置；仓库有数据时只能由管理员重置（见 [04 §4.6](04-sync-plane.md)）。
- **删除**：删除数据库、存储账号（`_users` 文档）、设备与仓库记录。

### 7.2 存储账号轮换与压缩

两个维护操作：**轮换**更换仓库访问 CouchDB 的账号（怀疑泄露时用），**压缩**回收 CouchDB 中旧版本文档占用的空间。两者都不影响设备同步。

**轮换**不在原账号上改密码：CouchDB 异步刷新认证缓存，改密码后的一小段时间里新旧密码都可能被拒绝，正在同步的设备会收到错误。因此轮换是"换成新账号"：

1. 管理面插入一个 `pending` 状态的新账号（新用户名、新随机密码），记录它接替的账号，并触发调和。
2. 调和器在 CouchDB 中创建新账号、把它加入 `_security`，并用它自己的凭据验证访问。
3. 验证通过后，在一个事务中把使用旧账号的设备全部切换到新账号；新账号变为 `active`，旧账号变为 `retiring`，宽限期 2 分钟（覆盖仍在进行的请求，如 `_changes` 长轮询）。审计 `storage_account.rotated`。
4. 宽限期过后的调和中，旧账号从 `_security` 与 `_users` 中删除，再删除记录。

整个过程中设备拿到的始终是 CouchDB 已经接受的凭据，同步不中断。同一账号已有进行中的轮换时再次请求返回 `409 conflict`。只有 `ready` 与 `disabled` 状态的仓库可以轮换。

每个仓库平时只有一个 `active` 账号。设计初稿中的"新增存储账号"与"设备更换存储账号"不再提供：存储账号凭据从不离开 obsync，同一仓库的多个账号权限完全相同，不增加隔离；需要更换账号时用轮换即可。

**压缩**：`POST /api/vaults/{id}/compact` 记录压缩前的大小后调用 CouchDB `POST /{db}/_compact`，返回 `202`。仓库统计中的 `compact_running` 表示是否仍在进行。obsync 在后台等待压缩结束（最长 30 分钟），然后写审计 `vault.compacted`（`detail` 含压缩前后的 `file_size`）。只有 `ready` 与 `disabled` 状态的仓库可以压缩；已在压缩时再次请求返回 `409 conflict`。
