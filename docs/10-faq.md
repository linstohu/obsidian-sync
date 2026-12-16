# 10 · 常见问题（FAQ）

> **这篇讲什么**：部署 obsync、在 Obsidian 中配置 Self-hosted LiveSync 时的常见问题和处理方法。
> **怎么用**：先在下面的“按现象查找”里找到你看到的情况，直接跳到对应小节。
>
> 测试环境：服务端 Linux + Docker；客户端 Obsidian macOS 桌面版与 iOS。

**阅读前须知**：

- LiveSync 的界面文字随版本变化较大。下文给出英文界面中常见的按钮名，找不到时按含义寻找。
- `<域名>`、`<login>`、`<token>`、`<数据库名>` 是占位符，换成添加设备时（控制台或 `obsync device create`）显示的连接信息。**不要把 token 贴到聊天、工单或截图中**；泄露后按 §2.3 轮换。
- 服务端命令都在仓库的 `deploy/` 目录中执行（`cd <仓库>/deploy`）：`docker compose` 不带 `-f`，obsync 命令写成 `./obsync <命令>`。约定的原因见 [08 开头](08-deployment-operations.md)。

## 按现象查找

服务端出了问题、又不确定从哪里查起时，先执行 `./obsync doctor`（obsync 没在运行时改用 `docker compose run --rm --no-deps obsync doctor`）。它逐项检查配置、机密、CouchDB 连接、仓库状态，并为每个问题给出下一步，见 [08 §4.1](08-deployment-operations.md)。

| 我看到…… | 去看 |
|---|---|
| 日志反复出现 `CouchDB is not ready`（旧版本：容器反复重启，日志有 `CouchDB did not become ready`），同步返回 `503` | 先看同一行的原因和 `hint`（[08 §3.1](08-deployment-operations.md)）；另见 §1.2（macOS）、§1.5（`cannot be resolved` / `dns error`） |
| 浏览器打开同步地址，显示 `{"error":"unauthorized",...}` | §1.6 |
| 控制台打不开（无法连接） | §1.7 |
| 控制台登录页能打开，但登录失败 | §1.7 |
| 不知道 `sync.public_url` 填什么 | §1.3 |
| 找不到初始管理员密码 | §1.4 |
| LiveSync 报 `No replicator has been activated` | §4.2 |
| 初始化后修改没有上传 | §4.3 |
| 覆盖服务器报 403 `This vault already holds data` | §4.4 |
| 顶部红框 `Network Error: Failed to fetch` | §6.1 |
| 弹出 `the request may have failed ... 403` | §6.2 |
| “检查数据库配置”失败 | §3.4 |
| `doc_count` 一直在涨 | §6.3 |
| token 泄露了 | §2.3 |

都对不上时，用 §7 的命令收集日志。

## 目录

1. [部署与运行](#1-部署与运行)
2. [用户、仓库与设备](#2-用户仓库与设备)
3. [配置 LiveSync](#3-配置-livesync)
4. [第一台设备](#4-第一台设备)
5. [其他设备与 iOS](#5-其他设备与-ios)
6. [同步中的现象](#6-同步中的现象)
7. [排障命令](#7-排障命令)

---

## 1. 部署与运行

### 1.1 为什么有两个端口？

一个进程（`obsync serve`）监听两个端口，路由与凭据互相隔离（见 [03](03-security.md)）：

| 端口 | 平面 | 使用者 |
|---|---|---|
| `8080` | 同步面 | LiveSync 设备，HTTP Basic（login + token） |
| `8081` | 管理面 | 管理员（控制台、管理 API） |

参考 compose 只把 `8081` 发布到本机回环地址。CouchDB 不发布任何端口，只有 obsync 能访问。

### 1.2 Intel Mac + OrbStack：CouchDB 一直 `Restarting (134)`

`docker compose logs couchdb` 反复出现 `OS monotonic time stepped backwards!`，obsync 日志随之反复出现 `CouchDB is not ready`。

Erlang 发现系统单调时钟倒退时会立即中止，这项检查无法关闭；Docker 的 Linux 虚拟机只有不稳定的 `tsc` 时钟源时就会触发。按 [08 §2.4](08-deployment-operations.md) 检查时钟源。若只有 `tsc`（Intel Mac + OrbStack 实测如此），把服务端部署到 Linux 机器上，Mac 只做客户端。

### 1.3 `sync.public_url` 填什么？

设备实际访问同步面的地址，它会写进 `device create` 的输出：

| 场景 | 填写 |
|---|---|
| Obsidian 与服务端在同一台机器 | `http://localhost:8080` |
| 局域网内其他设备 | `http://<服务端局域网 IP>:8080` |
| 经部署者自己的反向代理以 HTTPS 访问 | `https://<域名>` |

**移动端（iOS / Android）只能连接 HTTPS。** obsync 不处理 TLS 与域名，需要部署者在 `8080` 前放置自己的反向代理。修改后执行 `docker compose restart obsync`。

### 1.4 初始管理员密码在哪？

未设置 `OBSYNC_ADMIN_PASSWORD` 时，obsync 首次启动生成密码，在 `docker compose logs obsync` 的 `initial administrator created` 一段中显示**一次**，首次登录必须修改。它只用于管理控制台，与设备同步无关。

### 1.5 更新后无法同步，日志显示 `cannot be resolved` 或 `dns error`

obsync 日志反复出现 `` CouchDB is not ready: the host name `couchdb` cannot be resolved ``（更早的版本为 `CouchDB did not become ready` 或 `dns error: failed to lookup address information`，且同步与管理入口都打不开）：重建后的 obsync 容器解析不了 `couchdb`。执行 `docker compose down`（不要加 `-v`）再 `docker compose up -d`，数据全部保留。以后更新时一律整体重建，见 [08 §6.1](08-deployment-operations.md)。

### 1.6 浏览器打开同步地址，显示 `{"error":"unauthorized","reason":"Name or password is incorrect."}`

正常，说明 obsync 在运行、请求也到达了同步面。同步地址是给 LiveSync 用的，浏览器访问时没有带设备凭据，所以返回 401（见 [03 §4.3](03-security.md)）。要验证凭据是否可用，用 §7.4 的命令。

### 1.7 控制台打不开，或登录页能打开但登录失败

先在服务器上执行 §7.1 和下面的命令，确认 obsync 本身在运行：

```sh
curl -s -o /dev/null -w 'admin %{http_code}\n' http://127.0.0.1:8081/
```

| 现象 | 原因 | 处理 |
|---|---|---|
| 上面的命令返回 `000` | obsync 没有在监听 | 看 `docker compose logs obsync` 的最后几行，常见是 §1.5 |
| 本机能打开，其他机器“无法连接” | 来源地址不在 `admin.allowed_cidrs`，或 8081 只发布在本机回环地址 | 按 [08 §3.2](08-deployment-operations.md) 观察来源地址后调整；8081 的发布方式见 [08 §6.1](08-deployment-operations.md) |
| 登录页能打开，点登录返回 `403` | `admin.public_url` 与浏览器地址栏的地址不一致 | 改成地址栏中的地址，或在 `private` 模式下删掉这一项，然后 `docker compose restart obsync` |
| 返回 `421` | `public` 模式下请求没有经过可信的 HTTPS 代理 | 检查 `admin.trusted_proxies` 与代理的 `X-Forwarded-Proto` |

---

## 2. 用户、仓库与设备

关系是：用户拥有仓库，每个仓库下可以有多台设备，每台设备有自己的凭据（见 [01 §6](01-overview.md)）。

### 2.1 怎么创建？

**推荐用控制台**：登录后按概览页的“开始使用”清单，创建仓库 → 添加设备。添加设备时会显示连接信息和二维码，手机可以直接扫码导入（§3.2）。

也可以用命令行（适合脚本或排障）：

```sh
./obsync user create alice
./obsync vault create Notes --user alice
./obsync device create "Alice Mac" --vault Notes --user alice
./obsync vault list        # STATE 为 ready 后即可同步
```

`device create` 输出 LiveSync 需要的四项：URI、Username（login）、Password（token）、Database name。token 只显示一次。

### 2.2 多台设备能共用凭据吗？

不建议。每台设备单独创建，才能单独停用、轮换，并在审计中区分设备。同一仓库的设备访问同一个数据库。

### 2.3 token 丢失或泄露

在控制台的设备详情中点“轮换令牌”，或者用命令行：

```sh
./obsync device rotate-token <login>
```

旧 token 立即失效。把新 token 填入该设备的连接配置。

---

## 3. 配置 LiveSync

在 Obsidian 里安装插件并填入连接信息。第一次接入建议先用测试 vault 走一遍。

### 3.1 准备

- 先用新建的测试 vault 验证。接入正式笔记前，把 vault 文件夹**复制**一份备份。
- 同一个 vault 不要同时使用 Obsidian Sync、iCloud 等其他同步方式。
- 安装插件：设置 → 第三方插件 → 关闭安全模式 → 浏览 → `Self-hosted LiveSync` → 安装并启用。

### 3.2 填写连接信息

入口因版本而异：

- 较新版本：点启用插件后出现的 `Welcome to Self-hosted LiveSync` 通知；错过时在命令面板执行 `Rerun Onboarding Wizard`。
- 较早版本：插件设置 🧙‍♂️ 页的 `Setup wizard`。
- 任何版本都可以跳过向导，直接在 🛰️ `Remote Configuration` 页填写。

没有从其他设备导出的 Setup URI 时，不要选 `Use a Setup URI`。

从控制台添加设备时，可以用手机相机扫描向导中的二维码并在 Obsidian 中打开（电脑上直接点"在这台电脑的 Obsidian 中打开"），插件会列出要导入的连接设置请你确认，确认后再按下文选择覆盖或拉取。扫码无反应时（插件版本过旧），照下表手动填写。

远端类型选 **CouchDB**：

| 字段 | 填写 |
|---|---|
| URL / URI | `https://<域名>`（即 `sync.public_url`） |
| Username | `<login>` |
| Password | `<token>` |
| Database Name | `<数据库名>`（`v_` 开头） |

- Custom Headers 与 JWT 留空：obsync 只接受 HTTP Basic。
- 较新版本在 `Saved connections` 中点 `+` 新建连接，保存后确认它是当前使用（active）的连接。

### 3.3 要不要启用端到端加密（E2EE）？

建议启用，服务器上只存密文。

- 在第一次上传前决定，之后启用或修改口令需要重建服务器数据。
- 所有设备使用同一个口令。口令丢失后，服务器上的数据无法解密。

### 3.4 "检查数据库配置"失败或 403

预期行为，忽略即可，不要点其中的修复按钮。该面板需要 CouchDB 管理员权限，obsync 不向设备开放；CouchDB 配置由调和器维护（见 [04 §4.5](04-sync-plane.md)）。

---

## 4. 第一台设备

**第一台设备负责把笔记上传到服务器**（覆盖服务器），之后的设备都从服务器拉取。顺序不能反。

### 4.1 初始化服务器

保存连接后状态为 `uninitialized`。第一台设备需要用本机文件初始化服务器：

1. 🎛️ `Maintenance` → `Overwrite Server Data with This Device's Files`（较早版本为 `Rebuild everything` / `Overwrite remote`）。
2. 🔄 `Sync Settings` → 同步模式选 `LiveSync`。

过程中的提示都属正常：

- `The selected remote has no saved synchronisation settings`：选 `Use this device's settings`。
- `Customisation Sync and Hidden File Sync will all be disabled`：点 `OK`，同步正常后可重新开启。

不要在第一台设备上选 `Fetch`（从服务器拉取）：服务器是空的，拉取会让本机以为没有笔记。

### 4.2 报错 `No replicator has been activated or has not been initialised yet.`

插件自身的提示，请求还没有发出。依次检查：

1. 🛰️ `Remote Configuration` 中的连接是否为 active。
2. 彻底退出 Obsidian 后重新打开，再执行 §4.1。
3. 仍然出现时改用设置向导（§3.2）。

### 4.3 初始化后，新的修改没有上传

`doc_count` 不变、服务端日志中没有 `changes` 请求（§7.2），说明插件没有启动同步：

1. 🔄 `Sync Settings` → 同步模式选 `LiveSync`；关闭 `Suspend file watching`、`Suspend database reflecting`；有 `Apply` 按钮时点击。
2. 命令面板执行 `Replicate now`。

之后日志中应出现 `changes`（实时同步的长连接）与 `bulk_docs`（上传）。

### 4.4 覆盖服务器报 403：`This vault already holds data, so a device cannot reset it.`

保护机制：仓库已有数据时，设备不能清空它，避免内容不全的设备抹掉所有笔记（见 [04 §4.6](04-sync-plane.md)）。确需重建时：

1. 管理员重置仓库（删除服务器数据，设备凭据不变）：`./obsync vault reset <仓库名> --yes`。
2. 在保存着完整笔记的设备上执行 §4.1。
3. 其他设备执行 `Fetch`。

只读设备不能覆盖服务器。

---

## 5. 其他设备与 iOS

第一台设备同步成功后，再添加其他设备。

### 5.1 添加设备

1. 为它单独创建凭据（§2.1）。
2. 安装插件，填入**这台设备自己的**连接信息（§3.2）。也可以导入第一台设备执行 `Copy settings as a new Setup URI` 生成的 Setup URI，再改成这台设备的用户名和密码。
3. 选 `Fetch` 从服务器拉取，**不要**覆盖服务器。
4. 启用了 E2EE 时，填入相同的口令。

### 5.2 iOS 注意事项

- 只能连接 HTTPS（§1.3）。
- 命令面板：在编辑器中下拉，或点工具栏中的命令按钮。
- Obsidian 退到后台后会被 iOS 挂起，后台不同步。离开前手动同步一次：点左侧边栏的 LiveSync 图标，或执行 `Replicate now`。
- 信号差时照常编辑。修改先存在本机，网络恢复后的下一次同步会上传。

### 5.3 iOS 推荐的同步设置

手机网络不稳定，`LiveSync` 模式一断网就报错（§6.1）。在 🔄 `Sync Settings` 中改用定期加事件触发：

| 设置 | 建议 |
|---|---|
| Sync Mode | `Periodic and On events`（想报错最少：`On events`） |
| Periodic Sync interval | 300–600 秒 |
| Sync on Startup | 开 |
| Sync on Save | 网络差时关 |
| Sync on File Open | 关 |

这些设置只影响本设备，电脑端可以继续用 `LiveSync` 模式。启用了 Customization Sync 时，确认这些设置没有被同步到其他设备。

---

## 6. 同步中的现象

同步已经能用，但看到某些提示或数字不确定是否正常时查这里。大部分是预期行为。

### 6.1 顶部红框：`Network Error: Failed to fetch ... Failed to initialise the encryption key, preventing replication.`

LiveSync 在本机产生的提示，不是 obsync 返回的。`Failed to fetch` 表示请求没有收到任何响应（断网、超时、TLS 中断）；服务器拒绝请求时，插件显示的是状态码。插件同步前要先读取服务器上的同步参数，这一步失败就跳过本次同步。数据不受影响，网络恢复后自动继续，服务端日志中通常查不到这次请求。

- 减少：按 §5.3 改用定期同步。
- 隐藏：在插件设置中关闭 `Show status inside the editor`，或开启 `Show status as icons only`。隐藏后其他错误也看不到，建议只在手机上这样设置。

### 6.2 弹出 `the request may have failed, the reason sent by the server: 403`

obsync 拒绝了设备允许范围以外的请求；同步所需的请求不会被拒绝。用 §7.3 查看类别：

- `GET server`：来自"检查数据库配置"面板（§3.4），预期。
- `POST special`：来自 Garbage Collection 的压缩步骤（§6.4），预期。
- `DELETE db_reset`：试图覆盖已有数据的仓库（§4.4）。
- 其他类别：插件用到了 obsync 尚未支持的功能，请附上插件版本与操作步骤反馈。

### 6.3 `doc_count` 随编辑持续增长

正常，与 obsync 无关。LiveSync 把笔记存成一个元数据文档加若干按内容寻址的数据块（ID 以 `h:` 开头）。每次保存后，变化的部分生成新数据块；旧数据块不会自动删除，因为其他设备的历史版本可能仍引用它们。日常增长缓慢，无需处理。

### 6.4 清理数据块时，压缩步骤报 403

🎛️ `Maintenance` → `Garbage Collection V3` → `Perform Garbage Collection` 分两步：

1. 把未被引用的数据块标记为删除：obsync 允许，完成后它们不再计入 `doc_count`。
2. 压缩数据库（`_compact`）：obsync 不允许设备执行，报 403，可以忽略。CouchDB 的后台自动压缩默认开启，会自行回收磁盘空间。

### 6.5 右下角有一个红色的同步图标

通常是 Obsidian 内置的 **Obsidian Sync** 核心插件（未登录时为红色），不是 LiveSync。确认后在 设置 → 核心插件 中关闭 **Sync**，避免与 LiveSync 同时同步同一个 vault。

### 6.6 vault 文件夹移走或删除后，Obsidian 只显示 Quick Start

Obsidian 找不到上次的 vault 文件夹，与 LiveSync 无关：

- 被移动：选 `Open folder as vault` 重新打开。LiveSync 配置保存在 vault 内的 `.obsidian` 中，会随文件夹移动。
- 被误删：从废纸篓放回原处。
- 新建 vault：需要重新安装插件并配置连接。

---

## 7. 排障命令

在服务器的 `deploy/` 目录执行，用于确认 obsync 状态和设备请求情况。

### 7.1 服务状态与启动日志

```sh
docker compose ps
docker compose logs --since 10m obsync | grep -E "obsync started|CouchDB is ready|obsync ready|WARN|ERROR"
./obsync vault list
./obsync device list
```

### 7.2 按"方法 + 路由 + 状态码"统计设备请求

```sh
docker compose logs --since 15m obsync | grep "request completed" \
  | sed -nE 's/.*method=([A-Z]+).*route="([a-z_]+)".*status=([0-9]+).*/\1 \2 \3/p' | sort | uniq -c
```

常见路由：`db_info`（连接检查）、`server_info`（读取服务器 UUID）、`changes`（拉取与实时同步的长连接）、`bulk_docs`（上传）、`bulk_get`、`revs_diff`、`local`（检查点与同步参数）、`db_reset`（覆盖服务器）。

### 7.3 只看被拒绝的请求

```sh
docker compose logs --since 30m obsync | grep "status=403" \
  | sed -nE 's/.*method=([A-Z]+).*route="([a-z_]+)".*/\1 \2/p' | sort | uniq -c
```

| 类别 | 含义 |
|---|---|
| `server` | 服务器级路径（如 `/_node/_local/_config`） |
| `special` | 白名单外的特殊接口（`_purge`、`_compact`、`_find` 等） |
| `design` | 设计文档 |
| `changes_filter` | `_changes` 使用了不允许的过滤方式 |
| `method` | 路径不支持该 HTTP 方法 |
| `read_only` | 只读设备试图写入 |
| `db_reset` | 试图覆盖已有数据的仓库（§4.4） |
| `other_db` | 访问了不属于该设备的数据库 |

### 7.4 检查仓库中的文档数

在 Obsidian 所在的机器上（或在服务端改用 `http://127.0.0.1:8080`）：

```sh
curl -sS -u '<login>:<token>' https://<域名>/<数据库名> | grep -o '"doc_count":[0-9]*'
```

返回 `401` 时检查 login 与 token。
