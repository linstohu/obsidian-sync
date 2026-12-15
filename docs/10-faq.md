# 10 · 常见问题（FAQ）

部署 obsync、在 Obsidian 中配置 Self-hosted LiveSync 时遇到的问题与处理方法。条目来自真实的部署与接入过程（服务端：Linux + Docker；客户端：Obsidian macOS 桌面版）。

- LiveSync 的界面文字随版本变化较大。本文以功能描述为主，同时给出英文界面中常见的按钮名；找不到完全一致的名称时，按含义寻找。
- 下文中 `<域名>`、`<login>`、`<token>`、`<数据库名>` 均为占位符，换成 `obsync device create` 输出的实际值。**不要把 token 粘贴到聊天、工单或截图中**；一旦泄露，用 `obsync device rotate-token <login>` 轮换。

目录：

1. [部署与运行](#1-部署与运行)
2. [创建用户、仓库与设备](#2-创建用户仓库与设备)
3. [在 Obsidian（macOS）中配置 LiveSync](#3-在-obsidianmacos中配置-livesync)
4. [第一台设备的初始化](#4-第一台设备的初始化)
5. [同步过程中的现象](#5-同步过程中的现象)
6. [排障命令速查](#6-排障命令速查)

---

## 1. 部署与运行

### 1.1 obsync 是一个服务还是两个？为什么有两个端口？

一个进程（`obsync serve`），监听两个端口：

| 端口 | 平面 | 使用者 |
|---|---|---|
| `8080` | 同步面 | LiveSync 设备，HTTP Basic（login + token） |
| `8081` | 管理面 | 管理员（控制台、管理 API） |

两个端口各有一套独立的路由，设备凭据只在同步面有效，管理员凭据只在管理面有效（见 [03](03-security.md)）。参考 compose 只把 `8081` 发布到本机回环地址；CouchDB 是另一个容器，不发布任何端口，只有 obsync 能访问。

### 1.2 在 Intel Mac 上用 OrbStack 部署，CouchDB 一直 `Restarting (134)`

**现象**：`docker compose ps` 中 `couchdb` 反复重启；`docker compose logs couchdb` 反复出现：

```
OS monotonic time stepped backwards!
```

obsync 日志随之出现 `CouchDB did not become ready`。

**原因**：CouchDB 运行在 Erlang 虚拟机上，Erlang 发现系统单调时钟倒退时会立即中止进程，且该检查无法关闭。Docker 运行环境的 Linux 虚拟机只有不稳定的 `tsc` 时钟源时就会触发。这是宿主环境的限制，与 obsync 无关。

**处理**：检查时钟源并按 [08 §2.4](08-deployment-operations.md) 处理。若 `available_clocksource` 中只有 `tsc`（Intel Mac + OrbStack 实测如此），该环境无法稳定运行 CouchDB，建议把服务端部署在 Linux 机器上，Mac 只作为 Obsidian 客户端。

### 1.3 `sync.public_url` 应该填什么？

填**设备实际访问同步服务的地址**，它会写进 `obsync device create` 输出的连接信息：

| 场景 | 填写 |
|---|---|
| Obsidian 与服务端在同一台机器 | `http://localhost:8080` |
| 局域网内其他设备访问 | `http://<服务端局域网 IP>:8080`（不能填 `localhost`） |
| 经部署者自己的反向代理以 HTTPS 访问 | `https://<域名>` |

移动端（iOS / Android）的 Obsidian 只能连接 HTTPS。修改后执行 `docker compose -f deploy/compose.yaml restart obsync`。

### 1.4 初始管理员密码在哪里？

首次启动时，若未通过 `OBSYNC_ADMIN_PASSWORD` 设定，obsync 生成一个密码，在 `docker compose logs obsync` 中显示**一次**（`initial administrator created` 一段），首次登录时必须修改。它用于管理控制台，与设备同步无关。

---

## 2. 创建用户、仓库与设备

### 2.1 怎么创建？

管理控制台完成之前，使用命令行：

```sh
docker compose -f deploy/compose.yaml exec obsync obsync user create alice
docker compose -f deploy/compose.yaml exec obsync obsync vault create Notes --user alice
docker compose -f deploy/compose.yaml exec obsync obsync device create "Alice Mac" --vault Notes --user alice
docker compose -f deploy/compose.yaml exec obsync obsync vault list   # STATE 为 ready 后即可同步
```

`device create` 输出 LiveSync 需要的四项：URI、Username（login）、Password（token）、Database name。token 只显示一次。

### 2.2 多台设备可以共用一组凭据吗？

不建议。每台设备单独 `device create`，各用各的 login 与 token：可以单独停用、单独轮换，审计与在线状态也能区分设备。同一仓库的所有设备访问同一个数据库。

### 2.3 token 丢失或泄露了怎么办？

```sh
docker compose -f deploy/compose.yaml exec obsync obsync device rotate-token <login>
```

旧 token 立即失效（obsync 每个请求都直接查询控制存储，没有缓存窗口）。把新 token 填入该设备的 LiveSync 远端配置。

---

## 3. 在 Obsidian（macOS）中配置 LiveSync

### 3.1 准备工作

- **先用新建的测试 vault 验证**，确认同步正常后再接入正式笔记。接入正式笔记前，先把 vault 文件夹**复制**一份作为备份（是复制，不是移动）。
- 同一个 vault **不要同时**使用 Obsidian Sync、iCloud 或其他同步工具。
- 安装插件：设置 → 第三方插件 → 关闭安全模式 → 浏览 → 搜索 `Self-hosted LiveSync` → 安装 → 启用。

### 3.2 找不到"设置向导"或 "Onboarding"

不同版本的入口不同：

- **较新版本**：启用插件后会出现 `Welcome to Self-hosted LiveSync` 通知，点击即进入引导；通知消失后可在命令面板（`Cmd + P`）执行 `Rerun Onboarding Wizard`，或在插件设置 🧙‍♂️ 页点击 `Rerun Wizard`。
- **较早版本**：插件设置 🧙‍♂️ 页中的 `Setup wizard`（`Start` / `Minimal setup`）。
- **任何版本**都可以跳过向导，直接在 🛰️ `Remote Configuration` 页手动配置（§3.3）。

不要选择 `Use a Setup URI` / `Connect with Setup URI`，除非已经有从另一台设备导出的 Setup URI。

### 3.3 Remote Configuration 怎么填？

远端类型选 **CouchDB**，填写 `device create` 输出的四项：

| 字段 | 填写 |
|---|---|
| URL / URI | `https://<域名>`（即 `sync.public_url`） |
| Username | `<login>` |
| Password | `<token>` |
| Database Name | `<数据库名>`（`v_` 开头） |

- **Advanced Settings（Custom Headers）与 Experimental Settings（JWT）保持为空**：obsync 只接受 HTTP Basic，不支持 JWT。
- 较新版本在 `Saved connections` 中点 `+` 新建连接，保存后确认它是**当前使用（active）**的连接；较早版本直接在页面上填写，然后点 `Test`。

### 3.4 "检查数据库配置"（Check database configuration）显示失败或 403

预期行为，可以忽略。该面板读取 `/_node/_local/_config`，需要 CouchDB 管理员权限；obsync 不向设备开放 CouchDB 管理接口，CouchDB 的配置由 obsync 的调和器自动维护（见 [04 §4.5](04-sync-plane.md)）。不要点击其中的修复按钮。

### 3.5 要不要启用端到端加密（E2EE）？

建议启用：笔记内容在离开设备前加密，服务器上只有密文。需要注意：

- 在**第一次上传之前**决定。之后再启用或修改口令，需要重建服务器数据。
- 口令自己保管，所有设备使用同一个口令；丢失后服务器上的数据无法解密。

不启用时，笔记以明文存储在服务端的 CouchDB 中。

### 3.6 把 vault 文件夹移走或删除后，Obsidian 只显示 Quick Start

Obsidian 启动时打开上次的 vault 文件夹，找不到就显示 vault 选择界面，与 LiveSync 无关。

- 文件夹被移动：选"打开本地仓库（Open folder as vault）"重新打开它。LiveSync 及其连接配置保存在 vault 内的 `.obsidian` 目录中，会随文件夹一起移动。
- 文件夹被误删：先到废纸篓"放回原处"。
- 不再需要原 vault：新建一个 vault，重新安装插件并配置连接（新 vault 不会继承原来的插件配置）。

---

## 4. 第一台设备的初始化

### 4.1 连接已经创建，但笔记没有上传，状态显示 `uninitialized`

保存连接只是记录了服务器信息。第一台设备需要**用本机文件初始化服务器**：

1. 插件设置 🎛️ `Maintenance` → `Overwrite Server Data with This Device's Files`（较早版本为 `Rebuild everything` / `Overwrite remote`），按提示确认。
2. 🔄 `Sync Settings` → 同步模式选 **LiveSync**。

这一步会先删除远端数据库再上传。obsync 只在仓库**没有数据**时允许设备这样做（§4.6）；新建的仓库没有数据，可以直接执行。

**不要**在第一台设备上选择 `Fetch` / `Reset Synchronisation on This Device`（从服务器拉取）：服务器是空的，拉取会让本机以为没有任何笔记。

### 4.2 报错 `No replicator has been activated or has not been initialised yet.`

这是插件自身的提示，出现时请求还没有发到服务器：插件认为当前远端配置尚未完整生效。依次检查：

1. 🛰️ `Remote Configuration` 中，所建连接是否为当前使用（active）。
2. 彻底退出 Obsidian（`Cmd + Q`）后重新打开，再执行 §4.1。
3. 仍然出现时，改用设置向导完成配置（§3.2），向导会负责激活与初始化。

### 4.3 提示 `The selected remote has no saved synchronisation settings. This is normal for a new remote.`

正常。新仓库上还没有保存过同步设置。选择 **`Use this device's settings`**。

### 4.4 提示 `Customisation Sync and Hidden File Sync will all be disabled.`

正常，点 `OK`。初始化期间插件先关闭这两个可选功能（同步插件/主题设置、同步 `.obsidian` 等隐藏文件），确认笔记同步正常后可在设置中重新开启。

### 4.5 初始化完成了，但之后新建、修改的笔记都没有上传

**判断**：初始化后 `doc_count` 不再变化；服务端日志中没有任何 `changes` 请求（命令见 §6.2）——说明插件没有启动同步，而不是请求被拒绝。

**处理**：

1. 🔄 `Sync Settings` → 同步模式选 **LiveSync**；关闭 `Suspend file watching`、`Suspend database reflecting` 等暂停开关；有 `Apply` 按钮时点击。
2. 或在 🧙‍♂️ 页点击 `Enable LiveSync` 旁的 `Enable`。
3. 命令面板执行 `Replicate now` 手动触发一次。

之后服务端日志中应出现 `changes` 请求（实时同步保持的长连接）与 `bulk_docs` 请求（上传）。

### 4.6 覆盖服务器时报 403：`This vault already holds data, so a device cannot reset it.`

obsync 的保护机制：仓库中已经有数据时，设备不能通过"覆盖服务器"清空它，避免一台目录为空或内容不全的设备抹掉所有设备同步过的笔记（见 [04 §4.6](04-sync-plane.md)）。确实需要重建时：

1. 管理员重置仓库（删除服务器上的全部数据，设备凭据不变）：

   ```sh
   docker compose -f deploy/compose.yaml exec obsync obsync vault reset <仓库名> --yes
   ```

2. 在**保存着完整笔记**的那台设备上执行"覆盖服务器"（§4.1）。
3. 其他设备执行从服务器拉取（`Fetch`）。

只读设备在任何情况下都不能覆盖服务器。

### 4.7 如何添加第二台设备？

1. 服务端为它单独创建凭据：`obsync device create "<设备名>" --vault <仓库名> --user <用户名>`。
2. 新设备安装 LiveSync，按 §3.3 填入**这台设备自己的**四项连接信息（或在第一台设备上执行 `Copy settings as a new Setup URI` 生成 Setup URI 导入，再把用户名与密码改成这台设备的凭据）。
3. 选择从服务器拉取（`Fetch`），**不要**选覆盖服务器。
4. 启用了 E2EE 时，填入相同的口令。

---

## 5. 同步过程中的现象

### 5.1 右上角弹出 `the request may have failed, the reason sent by the server: 403`

LiveSync 会把服务器返回的每个 403 显示出来。403 表示 obsync 拒绝了某个不在设备允许范围内的请求，同步所需的请求不会被拒绝。用 §6.3 的命令查看被拒绝的类别：

- `GET server`：通常来自"检查数据库配置"面板（§3.4），属于预期。
- `POST special`：通常来自 Garbage Collection 的压缩步骤（§5.3），属于预期。
- `DELETE db_reset`：试图覆盖一个已有数据的仓库（§4.6）。
- 其他类别：说明插件使用了 obsync 尚未支持的功能，请连同插件版本与操作步骤反馈。

### 5.2 `doc_count` 随着编辑持续增长，是每输入一个字符就增加吗？

不是。LiveSync 把每个笔记存成一个元数据文档加若干数据块（chunk，ID 以 `h:` 开头）：

- 数据块按内容寻址，相同内容只存一份。
- Obsidian 在停止输入一两秒后保存文件，LiveSync 在**每次保存**后处理；内容变化的部分生成新的数据块，`doc_count` 因此增加。元数据文档只更新版本，不增加计数。
- 旧的数据块不会自动删除（其他设备的历史版本可能仍引用它们）。

这是 LiveSync 的正常设计，与 obsync 无关。日常使用增长缓慢，无需处理。

### 5.3 如何清理不再使用的数据块？Garbage Collection 的压缩步骤报 403

🎛️ `Maintenance` → `Garbage Collection V3` → `Perform Garbage Collection`：

1. **把未被引用的数据块标记为删除**：普通写入，obsync 允许；完成后这些块不再计入 `doc_count`，也不再同步。
2. **压缩数据库**（`_compact`）：obsync 不允许设备执行，报 403，可以忽略。压缩属于服务端维护，由管理面负责；CouchDB 3 的后台自动压缩（smoosh）默认开启，会在可回收空间足够多时自行回收磁盘空间。

### 5.4 右下角有一个红色的同步图标

LiveSync 在状态栏显示的是带符号的文字（例如上传/下载计数），一般不是单独的图标。单独的红色同步图标通常是 Obsidian 内置的 **Obsidian Sync** 核心插件（未登录或未连接时为红色）。鼠标悬停或点击即可确认；若是 Obsidian Sync，在 设置 → 核心插件 中关闭 **Sync**，避免与 LiveSync 同时同步同一个 vault。

### 5.5 移动端无法连接

Obsidian 移动端只能连接 HTTPS。obsync 不处理 TLS 与域名，需要部署者在前面放置自己的反向代理并以 HTTPS 提供 `8080`，再把 `sync.public_url` 设为该 HTTPS 地址（§1.3）。

---

## 6. 排障命令速查

以下命令在服务端的仓库目录（含 `deploy/compose.yaml`）中执行。

### 6.1 服务状态与启动日志

```sh
docker compose -f deploy/compose.yaml ps
docker compose -f deploy/compose.yaml logs --since 10m obsync | grep -E "obsync started|CouchDB is ready|WARN|ERROR"
docker compose -f deploy/compose.yaml exec obsync obsync vault list
docker compose -f deploy/compose.yaml exec obsync obsync device list
```

### 6.2 按"方法 + 路由 + 状态码"统计设备请求

```sh
docker compose -f deploy/compose.yaml logs --since 15m obsync | grep "request completed" \
  | sed -nE 's/.*method=([A-Z]+).*route="([a-z_]+)".*status=([0-9]+).*/\1 \2 \3/p' | sort | uniq -c
```

常见路由：`db_info`（连接检查）、`server_info`（PouchDB 读取服务器 UUID）、`changes`（拉取与实时同步的长连接）、`bulk_docs`（上传）、`bulk_get`、`revs_diff`、`local`（检查点）、`db_reset`（覆盖服务器时的重置）。

### 6.3 只看被拒绝的请求

```sh
docker compose -f deploy/compose.yaml logs --since 30m obsync | grep "status=403" \
  | sed -nE 's/.*method=([A-Z]+).*route="([a-z_]+)".*/\1 \2/p' | sort | uniq -c
```

| 类别 | 含义 |
|---|---|
| `server` | 服务器级路径（如配置检查面板读取 `/_node/_local/_config`） |
| `special` | 白名单外的特殊接口（`_purge`、`_compact`、`_find` 等） |
| `design` | 设计文档 |
| `changes_filter` | `_changes` 使用了不允许的过滤方式 |
| `method` | 路径不支持该 HTTP 方法 |
| `read_only` | 只读设备试图写入 |
| `db_reset` | 试图覆盖一个已有数据的仓库（§4.6） |
| `other_db` | 访问了不属于该设备的数据库 |

### 6.4 检查仓库中的文档数

在 Obsidian 所在的机器上（或在服务端用 `http://127.0.0.1:8080`）：

```sh
curl -sS -u '<login>:<token>' https://<域名>/<数据库名> | grep -o '"doc_count":[0-9]*'
```

返回 `401` 时检查 login 与 token。
