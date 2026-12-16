# 04 · 同步面

> **这篇讲什么**：设备的一个同步请求，从到达 obsync 到转发给 CouchDB，要经过哪些检查；哪些请求放行、哪些拒绝；怎么防暴力破解和流量过载。
> **谁该读**：改动同步面代码的人；排查“LiveSync 报 403 / 429 / 503”的人可以直接查 §1 的状态码表和 §4。
> **前置**：[03 §4](03-security.md) 设备认证。

同步面只服务 LiveSync 插件。对插件而言，它就像一个“只有一个数据库的 CouchDB”：协议、错误格式都和 CouchDB 一样，只是看不到别的数据库，也做不了管理操作。

## 1. 处理管线

每个请求按顺序通过下面 11 步，任何一步不通过就立即返回，后面的步骤不再执行。看到某个状态码时，可以用这张表反查是哪一步拦下的：

| 步骤 | 处理 | 失败时 |
|---|---|---|
| 1 | CORS：预检请求直接应答 | —— |
| 2 | 解析客户端 IP | —— |
| 3 | 失败预算预检：IP 或 (login, IP) 已被锁定 | `401`（与认证失败一致，凭据不被校验，见 §6） |
| 4 | 设备认证（见 [03 §4](03-security.md)） | `401` |
| 5 | 授权：设备、仓库、用户状态 | `401`（与认证失败一致） |
| 6 | 数据库绑定 | `403` |
| 7 | 请求范围策略 | `403` / `400` / `413` |
| 8 | 单设备限流与并发 | `429` + `Retry-After` |
| 9 | 熔断 | `503` + `Retry-After` |
| 10 | 流式转发 | 见 §5 |
| 11 | 记录在线状态与指标 | —— |

按状态码速查：

| 看到 | 原因 | 详见 |
|---|---|---|
| `401` | 凭据错误，或设备 / 用户被停用、仓库未就绪，或被失败预算锁定（对外不区分） | §6、[03 §4.3](03-security.md) |
| `403` | 访问的不是绑定的数据库，或操作不在白名单内 | §3、§4 |
| `400` / `413` | 查询参数不在白名单内 / 请求体太大 | §4.4 |
| `429` | 单设备请求太快或并发太多 | §7 |
| `502` / `503` / `504` | CouchDB 出错、不可达、熔断打开或超时 | §5.2、§8 |

网关自己产生的错误都使用 CouchDB 的错误格式 `{"error": "...", "reason": "..."}`，让插件按熟悉的方式处理。

## 2. 客户端 IP

失败预算按 IP 计数，所以先要知道真正的客户端是谁。经过反向代理时，TCP 对端是代理，真实地址在 `X-Forwarded-For` 里，但这个头谁都能伪造，所以只信任配置过的代理：

- 默认使用 TCP 对端地址。
- 只有当对端地址在 `sync.trusted_proxies` 中时才读取 `X-Forwarded-For`，从右向左取第一个不在可信列表中的地址。
- 客户端 IP 用于失败预算、在线状态展示和审计。

## 3. 数据库绑定

每台设备只能访问自己绑定的那一个数据库：

- 设备绑定的数据库名在连接信息中直接下发，网关不改写数据库名，因此也不需要改写响应体。
- 路径第一段按百分号编码解码一次后，必须**完全等于**绑定的数据库名。
- 拒绝包含空段、`.`、`..` 的路径，以及数据库名中出现编码后的 `/`。

## 4. 请求范围策略

**默认拒绝**：只有下面白名单里列出的请求会被放行，其余一律拒绝。路径解码一次后匹配，转发时使用原始路径。

白名单分两级：只读设备能做的（§4.1），读写设备额外能做的（§4.2）。

### 4.1 `read_only` 与 `read_write` 都允许

| 方法 | 路径 | 约束 |
|---|---|---|
| GET, HEAD | `/` | 不转发，obsync 返回最小欢迎文档，见 §4.5；不接受查询参数 |
| GET, HEAD | `/{db}`、`/{db}/` | |
| GET | `/{db}/_changes` | 见 §4.4 |
| POST | `/{db}/_changes` | `filter` 只能是 `_doc_ids` 或 `_selector` |
| GET, POST | `/{db}/_all_docs` | |
| POST | `/{db}/_bulk_get` | |
| POST | `/{db}/_revs_diff` | |
| GET, HEAD | `/{db}/{docid}`、`/{db}/{docid}/{attachment}` | `docid` 不以 `_` 开头 |
| GET, PUT | `/{db}/_local/{id}` | 复制检查点。只读设备也必须能写检查点才能完成复制 |

### 4.2 仅 `read_write` 允许

| 方法 | 路径 | 约束 |
|---|---|---|
| POST | `/{db}/_bulk_docs` | body 中任何文档的 `_id` 都不能以 `_design/` 开头 |
| PUT, DELETE | `/{db}/{docid}`、`/{db}/{docid}/{attachment}` | `docid` 不以 `_` 开头 |
| DELETE | `/{db}/_local/{id}` | |
| PUT | `/{db}` | 不转发，obsync 直接返回 `412 file_exists`（数据库始终存在） |
| DELETE | `/{db}` | 不转发，视为重置请求：仓库没有数据时由调和器重置，否则拒绝，见 §4.6 |

### 4.3 其他一律拒绝

凡是不在 §4.1、§4.2 中的请求都会被拒绝，包括但不限于：`POST /` 等对 `/` 的其他方法、`/_session`、`/_utils`（Fauxton）、`/_up`、`/_all_dbs`、`/_dbs_info`、`/_node/*`、`/_config`、`/_users`、`/_replicator`、`/_replicate`、`/_active_tasks`、`/_scheduler/*`、`/_uuids`、`/{db}/_security`、`/{db}/_purge`、`/{db}/_compact`、`/{db}/_view_cleanup`、`/{db}/_design/*`、`/{db}/_find`、`/{db}/_index`、`/{db}/_explain`，以及其他任何以 `_` 开头的段。

```
403 {"error":"forbidden","reason":"This operation is not permitted."}
```

被拒绝的请求按路由类别计入指标，并记录到设备维度，**不计入**认证失败预算。

### 4.4 参数与 body 约束

路由放行之后，还要检查查询参数和请求体：

- 每条白名单路由有允许的查询参数集合，出现未知参数返回 `400`。集合按 PouchDB 9 HTTP 适配器与 LiveSync 实际发送的参数整理，以 `crates/obsync/src/policy/route.rs` 为准。拒绝时日志记录目标路由与参数名；参数名不在任何白名单中时记为 `other`，不回显客户端提供的名称。
- `_changes`：`feed` 只能是 `normal`、`longpoll`、`continuous`；`timeout` 与 `heartbeat` 以毫秒为单位（CouchDB 的约定），最大 60000，`heartbeat=true` 视为 60000；`limit` 最大 100000；`filter` 只能是 `_doc_ids` 或 `_selector`（GET 与 POST 相同），不接受 `view`。
- body 大小上限 `sync.max_request_body`（默认 64 MiB）：先检查 `Content-Length`，转发过程中继续计数，超限立即中断并返回 `413`。
- `_bulk_docs`：在大小上限内读取 body，只解析每个文档的 `_id`（其余字段跳过、不构造），检查通过后再转发。同一对象中出现重复的 `_id` 键时拒绝（`400`），避免网关与 CouchDB 对 `_id` 的理解不一致。其他请求的 body 不缓冲。

> 白名单依据 PouchDB 复制协议与 LiveSync 的行为整理，实现时以真实插件流量校验（见 [09](09-roadmap.md)）。

### 4.5 与 LiveSync 的兼容性

这一节记录白名单为什么这样定，以及 LiveSync 哪些功能会被拒绝但不影响同步。依据 LiveSync 及其公共库（livesync-commonlib 0.10）的源码与 PouchDB 9 端到端测试：

- PouchDB 每次开始复制前调用 `id()`，读取 `GET /` 中的服务器 `uuid` 来命名检查点；被拒绝时它会退回使用数据库 URL，同步不受影响，但 LiveSync 会把每次 `403` 显示为"the request may have failed ... 403"。因此 obsync 对已认证设备的 `GET /` 直接返回 `{"couchdb":"Welcome","version":"3.5.0","uuid":…,"vendor":{"name":"obsync",…}}`：不转发，不暴露 CouchDB 的真实版本与 UUID；`uuid` 由安装 ID 派生（SHA-256 前 16 字节），重启后不变，检查点因此保持稳定。未认证的 `GET /` 仍为 `401`。
- 同步所需的请求全部在白名单内：连接测试为 `GET /{db}`；复制使用 `_changes`（含 `_selector` 过滤的 POST）、`_bulk_get`、`_revs_diff`、`_bulk_docs`、`_all_docs`；检查点与里程碑文档写在 `_local/*`。
- 新设备从服务器拉取（Fetch，或 "Reset synchronisation on this device"）时，LiveSync 发出 `GET /{db}/_changes?…&revs=…`。`revs` 不是 CouchDB `_changes` 的文档化参数，CouchDB 会忽略它，但缺少它时 obsync 返回 `400`，拉取会直接中止，设备上不出现任何文件。因此 `_changes` 的参数白名单包含 `revs`。
- 以下两个功能会被拒绝，不影响同步：
  - 设置向导中可选的"检查 CouchDB 配置"面板读取 `/_node/_local/_config`（需要 CouchDB 管理员）。服务端配置由调和器负责，面板中显示失败即可。
  - 维护功能"清理未使用的 chunk"会创建 `_design/chunks` 视图并调用 `_purge`。`_purge` 不可逆且影响所有设备，不对设备开放；空间回收由管理面的压缩功能负责。
- "用本机覆盖服务器"（首台设备初始化、重建）会先 `DELETE /{db}` 再重新连接，处理方式见 §4.6。

### 4.6 设备发起的仓库重置

**一句话**：设备可以清空一个**还没有数据**的仓库（首台设备初始化需要这样做）；仓库里已有笔记时，只有管理员能重置，以免一台空设备误操作清掉所有人的笔记。

背景：
LiveSync 的"用本机覆盖服务器"（`Overwrite Server Data with This Device's Files`，旧版为 `Rebuild everything` / `Overwrite remote`）依次：在 `_local` 写入锁定标记 → `DELETE /{db}` → 重新连接（`GET /{db}`，返回 `404` 时 `PUT /{db}`）→ 上传本机全部数据。

如果设备可以无条件删除数据库，一台目录为空或内容不全的设备执行一次"覆盖"，就会清空所有设备同步过的笔记。因此：

| 仓库状态 | 读写设备的 `DELETE /{db}` |
|---|---|
| **没有数据**：`_all_docs` 中除 LiveSync 的系统文档（`obsydian_livesync_version`、`syncinfo`）外没有任何文档 | 仓库置为 `resetting`，由调和器删除并重建数据库、恢复 `_security`；网关等待仓库回到 `ready`（最多 30 秒，通常不到 1 秒）后返回 `200 {"ok":true}`。超时返回 `503` |
| **有数据** | 拒绝：`403`，`reason` 说明"仓库已有数据，需由管理员重置"，写审计 `vault.reset_refused` |

- 只读设备的 `DELETE /{db}` 一律 `403`。
- 判断用存储账号读取 `_all_docs?limit=3`；CouchDB 管理员凭据不进入同步面，删除与重建只由调和器执行（安全约束 4、11）。
- `_local` 文档（检查点、锁定标记、同步参数）不出现在 `_all_docs` 中，不算数据；已删除的文档也不算。
- 判断与重置之间存在极短的竞争窗口：另一台设备恰好在这期间上传的数据会随重置一起删除。只有多台设备同时初始化同一个空仓库时才可能发生。
- 有数据的仓库由管理员重置（控制台的仓库维护页，或命令行 `./obsync vault reset <仓库> --yes`，见 [08 §4](08-deployment-operations.md)），之后仓库为空，设备即可执行"覆盖"。这一步是有意的人工确认点。
- 成功的重置写审计 `vault.reset`（发起者为设备），并经过 `vault.state_changed`（`resetting → ready`）。

## 5. 转发

通过所有检查后，请求被转发给 CouchDB。核心是**换掉身份**：去掉设备带来的认证信息，换成仓库的存储账号。

### 5.1 请求

- **移除**：`Authorization`、`Cookie`、`Proxy-Authorization`、所有 `X-Auth-CouchDB-*`、`X-Forwarded-*`、`Forwarded`、`X-Real-IP`、`Host`、客户端的 `X-Request-Id`，以及 hop-by-hop 头（含 `Connection` 中列出的头）。
- **注入**：`Authorization: Basic base64(存储账号:密码)`；`X-Request-Id`（网关生成）。
- 存储账号密码在每个请求认证时解密（XChaCha20-Poly1305，微秒级），不在内存中缓存明文。

### 5.2 响应

- **移除**：`Set-Cookie`、hop-by-hop 头。
- 状态码、其余响应头、body 原样透传，不重新压缩。
- 无法连接 CouchDB：`503` + `Retry-After: 5`；等待响应头超时：`504`；其他转发错误：`502`。
- 启动后、obsync 就绪之前（CouchDB 尚不可用或第一次调和未完成，[02 §4.5](02-architecture.md)）：需要转发的请求不转发，直接返回 `503` + `Retry-After: 5`，不计入熔断。
- 上游返回 `401` 或 `403`：说明存储账号或 `_security` 与期望状态不一致。网关向设备返回 `502`，立即触发该仓库的调和，并产生告警。这类错误**不计入**设备的失败预算，也**不计入**熔断。

### 5.3 流式与超时

请求和响应都边收边转，不在内存里攒完整个 body，所以大附件也不会撑爆内存：

- 请求与响应体全程流式（`_bulk_docs` 的检查除外），依赖 hyper 的背压。
- 客户端断开时立即取消上游请求。
- 上游连接池复用 keep-alive 连接。

| 阶段 | 普通请求 | `_changes`（longpoll / continuous） |
|---|---|---|
| 建立上游连接 | 5 秒 | 5 秒 |
| 等待响应头 | 60 秒 | `max(timeout, heartbeat, 60 秒)` + 10 秒 |
| body 空闲间隔 | 60 秒 | 同上 |
| 总时长 | 不限 | 不限 |

## 6. 认证失败预算

**一句话**：同一来源短时间内认证失败太多次，就暂时拒绝它，拖慢暴力破解；但不会因为别人乱试而把真实设备锁在外面。

| 维度 | 默认规则 | 结果 |
|---|---|---|
| 客户端 IP | 10 分钟内 20 次失败 | 锁定该 IP |
| (login, 客户端 IP) | 10 分钟内 5 次失败 | 锁定该组合 |
| login | 1 小时内来自 3 个以上不同 IP 的失败 | **不锁定**，产生"token 可能泄露"告警 |

- 锁定时长从 1 分钟开始，再次触发时翻倍，最长 1 小时。
- 认证成功后清空该 (login, IP) 的计数和锁定级别。
- login 不存在时只计入 IP 维度，避免攻击者用随意编造的 login 影响真实设备。
- 不按 login 单独锁定，避免知道 login 的人把真实设备锁在外面。
- 控制台可查看并解除锁定。
- 计入失败的只有证明调用方没有有效凭据的情况：凭据格式错误、login 不存在（只计 IP）、token 错误。没有 `Authorization` 头不计入（不构成尝试）；凭据正确但设备、用户被停用或仓库未就绪也不计入（不是攻击）。
- 已被锁定的请求在检查凭据之前直接返回同样的 `401`，凭据不被校验；审计中原因记为 `locked_out`。
- "token 可能泄露"告警按设备去重；轮换该设备的 token 后自动解决，轮换之前的失败不再计入。
- 锁定键：`sync_ip:<IP>`、`sync_login:<login>@<IP>`。规则可用配置项 `sync.auth_budget` 调整。

## 7. 单设备限流与并发

**一句话**：防止某台设备（例如失控的插件）占满服务器。和失败预算不同，这里限制的是**已认证**设备的请求量。

| 项 | 默认值 |
|---|---|
| 请求速率 | 令牌桶，每秒 20 个，突发 200 |
| 同时处理中的请求 | 16 |
| 同时挂起的 `_changes` 长连接 | 2 |

超出时返回 `429` + `Retry-After`（CouchDB 风格的 `{"error":"too_many_requests"}`），与认证失败预算无关。

- 只计通过认证与请求范围检查的请求；被拒绝的请求不占用名额。
- `_changes` 的 `longpoll` 与 `continuous` 视为长连接。
- 并发名额一直占用到响应体发送完毕或客户端断开，而不只是到处理函数返回。
- 已用 PouchDB 端到端测试确认：带 `retry: true` 的实时复制（LiveSync 的用法）遇到 `429` 会退避重试，不会停止同步（`tests/e2e/limits.js`）。
- 规则可用配置项 `sync.limits` 调整。

## 8. 熔断

**一句话**：CouchDB 出故障时，obsync 暂时直接拒绝请求，让 CouchDB 有机会恢复，而不是让所有设备继续堆积请求。原理和家里的空气开关一样：电流异常就跳闸，过一会儿试着合闸。

| 项 | 默认值 |
|---|---|
| 统计窗口 | 30 秒滑动窗口 |
| 打开条件 | 窗口内至少 20 个请求且失败率 ≥ 50%，或连续 5 次连接失败 |
| 打开时长 | 15 秒；再次打开时翻倍，最长 2 分钟 |
| 半开 | 放行少量探测请求；成功则关闭，失败则重新打开 |

- 计为失败：连接失败、连接超时、等待响应头超时、`5xx`。
- 不计为失败：`4xx`、客户端断开、长轮询的正常结束。
- 熔断状态变化通过 SSE 推送（`breaker.changed`）并产生告警 `breaker_open`，关闭后自动解决；控制台显示全局横幅。
- 打开期间，需要转发的请求立即返回 `503` + `Retry-After`（剩余的打开时间，至少 1 秒）；由 obsync 自己应答的请求（`GET /` 等）不受影响。
- 半开时一次只放行一个探测请求；探测结果为 `4xx` 也视为 CouchDB 恢复。探测请求在得到结果前中断（如客户端断开）时，下一个请求成为新的探测。
- 成功关闭后打开时长恢复为初始值。规则可用配置项 `sync.breaker` 调整。

## 9. CORS

Obsidian 移动端和部分桌面环境以“网页”的身份发请求，浏览器要求服务端声明允许哪些来源（CORS）。默认值已覆盖 Obsidian 的各个平台，一般不需要修改：

- 允许的来源：`sync.cors_origins`，默认 `app://obsidian.md`、`capacitor://localhost`、`http://localhost`，精确匹配后回显。
- `Access-Control-Allow-Credentials: true`。
- 允许的方法：`GET, HEAD, POST, PUT, DELETE, OPTIONS`。
- 允许的请求头：`Authorization, Content-Type, Accept`，以及配置项追加的头。
- 暴露的响应头：`ETag, Content-Type, Retry-After, X-Request-Id, X-Couch-Request-ID`。
- 预检缓存 600 秒。
- CouchDB 自身的 CORS 由调和器保持关闭。

## 10. 在线状态

控制台里设备的“在线 / 最近活动”是这样来的：

- 每次认证成功时在内存中更新设备的最近活动时间、IP、User-Agent；每 30 秒批量写入控制存储。
- 设备第一次认证成功时立即写入 `first_seen_at` 并推送 `device.connected` 事件。
- 最近 3 分钟内有请求的设备视为在线（见 [05 §4.5](05-admin-plane.md)）。
