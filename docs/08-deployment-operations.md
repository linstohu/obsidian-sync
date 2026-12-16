# 08 · 部署与运维

## 1. 网络约定

obsync 只监听 HTTP。TLS、域名、反向代理、VPN 由部署者提供；产品只规定以下约定，并由 `obsync doctor` 尽可能检查。

| 端口 | 用途 | 部署者需要保证 |
|---|---|---|
| 8080 | 同步面 | 设备可以访问；对外开放时在前面提供 TLS |
| 8081 | 管理面 | 与 `admin.access` 一致：`private` 时只让指定网络访问；`public` 时通过 TLS 代理对外开放 |
| 5984 | CouchDB | **不映射到宿主机，不对任何网络开放**，只在容器内部网络中可达 |

### 1.1 常见部署方式

**云主机，管理入口不公开**

```
互联网 ──443──▶ 部署者的 TLS 代理 ──▶ obsync:8080
管理员 ──ssh -L 8081:127.0.0.1:8081──▶ obsync:8081（只绑定 127.0.0.1）
admin.access = "private"，allowed_cidrs = ["127.0.0.1/32", "172.31.253.1/32"]
```

使用参考 compose 时，发布在宿主机 `127.0.0.1:8081` 上的连接由 Docker 转发，obsync 看到的来源是 compose 网络的网关 `172.31.253.1`，因此要把它加入 `allowed_cidrs`；否则连接会被直接关闭，浏览器只显示无法连接。8081 只绑定宿主机的 127.0.0.1，加入网关地址不会让外部可达（8081 发布到所有网卡时不再成立，见 §3.2）。直接在宿主机上运行 obsync（不经 Docker）时只需要 `127.0.0.1/32`。

**云主机，管理入口公开**

```
互联网 ──443──▶ 部署者的 TLS 代理 ──┬─ sync.example.com  ──▶ obsync:8080
                                   └─ admin.example.com ──▶ obsync:8081
admin.access = "public"，public_url = "https://admin.example.com"，trusted_proxies = [代理地址]
```

**家庭服务器 / 内网**

```
局域网设备 ──▶ obsync:8080
局域网浏览器 ──▶ obsync:8081
admin.access = "private"，allowed_cidrs = ["192.168.1.0/24"]
```

## 2. 安装

部署者只需要决定两件事：**设备访问同步服务的地址**和**管理入口的开放方式**。其余机密全部在首次启动时自动生成。

```
$ mkdir obsync && cd obsync
$ curl -fsSLO https://<发布地址>/compose.yaml
$ curl -fsSLO https://<发布地址>/config.toml     # 修改 sync.public_url 与 admin.access
$ docker compose up -d
$ docker compose logs obsync                    # 首次启动时显示一次初始管理员密码
```

也可以用 `obsync init` 交互式生成 `config.toml` 与 `compose.yaml`（只生成配置，不生成机密）。

### 2.1 首次启动时自动生成的内容

| 内容 | 默认位置 | 规则 |
|---|---|---|
| CouchDB 管理员密码 | `/secrets/couchdb_admin_password`（共享卷） | 文件不存在时生成 32 字节随机数（URL 安全 Base64）。CouchDB 容器从同一个卷读取 |
| 主密钥 | `/data/master_key` | 文件不存在**且控制存储从未记录过主密钥**时生成 32 字节随机数（标准 Base64）。控制存储已经记录过主密钥而文件缺失时**拒绝启动**，绝不生成替代密钥 |
| 初始管理员 | 控制存储 | 控制存储中没有任何管理员时创建，见下文 |

生成的文件权限为 `0600`，所在目录为 `0700`；生成是排他的（`O_EXCL`），并发启动不会互相覆盖。

**初始管理员**：

- 用户名取 `OBSYNC_ADMIN_USERNAME`，默认 `admin`。
- 部署者设定了 `OBSYNC_ADMIN_PASSWORD` 或 `OBSYNC_ADMIN_PASSWORD_FILE`（二者只能设其一）：按密码策略检查后使用，不满足策略则拒绝启动。
- 没有设定：生成一个 20 位的易输入密码（如 `k7m2q-x9tfa-3hwze-p4nrb`，约 99 bit 熵），**只在首次启动时向标准错误输出显示一次**（不经过结构化日志），并要求首次登录时修改。
- 已经存在管理员时，上述环境变量被忽略并告警，建议从环境中移除。

主密钥和 CouchDB 管理员密码也可以由部署者预先放置（例如指向 `/run/secrets/...`），此时 obsync 只读取不生成。主密钥文件的格式是 32 字节的标准 Base64（可用 `openssl rand -base64 32` 生成）。

### 2.2 参考 `compose.yaml`

参考部署在仓库的 `deploy/compose.yaml`，要点：

- 两个服务：`obsync`（镜像由仓库根目录的 `Dockerfile` 构建）与官方 `couchdb:3.5`。
- CouchDB **不发布任何端口**，只在 `backend` 网络上被 obsync 访问。
- obsync 必须先于 CouchDB 启动：它负责生成 CouchDB 管理员密码；CouchDB 容器用 `sh -c` 等待共享卷中的密码文件出现，再交给官方入口脚本（`tini -- /docker-entrypoint.sh`）完成初始化。obsync 在连接 CouchDB 时最多等待 120 秒。
- 三个命名卷：`obsync-data`（控制存储与主密钥）、`obsync-secrets`（与 CouchDB 共享，CouchDB 只读挂载）、`couchdb-data`。
- 同步面 `8080` 对外发布；管理面 `8081` 只发布到本机回环地址。

obsync 镜像基于 distroless（无 shell），以 uid 65532 运行；`/data` 与 `/secrets` 在镜像中预建为该用户所有、权限 `0700`，命名卷首次创建时继承。CouchDB 容器的入口脚本以 root 读取密码文件后再降权运行。

在镜像发布之前，用 `docker compose -f deploy/compose.yaml up -d --build` 在本机构建。

### 2.3 从源码部署（镜像发布之前）

在镜像发布之前，用仓库中的 `Dockerfile` 与 `deploy/compose.yaml` 在部署机器上构建。需要 Docker（Engine 24 及以上，含 Compose v2）与 git；机器至少 2 GB 可用内存。

1. 获取代码：

   ```sh
   git clone https://github.com/linstohu/obsidian-sync.git
   cd obsidian-sync
   ```

2. 生成配置，并把 `sync.public_url` 改为**设备访问同步服务的地址**。设备与服务端不在同一台机器时，填服务端的局域网 IP 或域名，不能填 `localhost`。下面的 `sed -i.bak` 在 Linux 与 macOS 上通用：

   ```sh
   cp deploy/config.example.toml deploy/config.toml
   sed -i.bak 's#^public_url = "https://sync.example.com"#public_url = "http://192.168.1.10:8080"#' deploy/config.toml
   sed -i.bak 's#^format = "json".*#format = "pretty"#' deploy/config.toml   # 可选：日志改为便于阅读的格式
   rm deploy/config.toml.bak
   grep -E '^(public_url|access|allowed_cidrs|format)' deploy/config.toml
   ```

   管理入口默认 `access = "private"`，只有 `allowed_cidrs` 中的地址能访问；compose 也只把 `8081` 发布到本机回环地址。经 Docker 发布的端口，连接到达容器时的来源地址是 compose 网络的网关而不是 `127.0.0.1`，所以参考 compose 把网络固定为 `172.31.253.0/24`，示例配置的 `allowed_cidrs` 同时包含网关 `172.31.253.1/32`。该网段与宿主机已有网络冲突时，两处一起修改。

3. 构建并启动。首次构建需要编译 Rust，视机器性能约 5～15 分钟；内存小于 4 GB 时先执行 `export CARGO_BUILD_JOBS=1` 并改用 `docker compose -f deploy/compose.yaml build --build-arg CARGO_BUILD_JOBS=1`，再执行 `up -d`：

   ```sh
   docker compose -f deploy/compose.yaml up -d --build
   ```

4. 确认两个容器都是 `running`（`couchdb` 不应出现 `Restarting`），并从日志中记下只显示一次的初始管理员密码：

   ```sh
   docker compose -f deploy/compose.yaml ps
   docker compose -f deploy/compose.yaml logs obsync
   ```

   日志中出现 `CouchDB is ready` 与 `obsync started` 即启动完成。

5. 创建用户、仓库与设备（管理控制台完成之前用命令行）：

   ```sh
   docker compose -f deploy/compose.yaml exec obsync obsync user create alice
   docker compose -f deploy/compose.yaml exec obsync obsync vault create Notes --user alice
   docker compose -f deploy/compose.yaml exec obsync obsync device create "Alice Mac" --vault Notes --user alice
   ```

   最后一条命令输出 LiveSync 的连接信息（URI、Username、Password、Database name）。设备 token 只显示一次。

6. 在 Self-hosted LiveSync 中选择远端类型 CouchDB，填入上一步的四项。桌面端可以使用 `http://`；移动端（iOS / Android）只能连接 HTTPS，需要部署者自己的反向代理（见 §1）。

   - **第一台设备**：在 LiveSync 设置的维护（Maintenance）页执行"用本机覆盖服务器"（`Overwrite Server Data with This Device's Files`，旧版为 `Rebuild everything`），再在同步设置中选择 LiveSync 模式。新建的仓库没有数据，obsync 允许这次覆盖（见 [04 §4.6](04-sync-plane.md)）。
   - **其他设备**：在第一台设备上用 `Copy settings as a new Setup URI` 生成 Setup URI，在新设备上导入；或者手动填写该设备自己的四项连接信息后，选择从服务器拉取（Fetch）。每台设备使用自己的 login 与 token。
   - 设置向导中的"检查数据库配置"（Check database configuration）会显示失败：它读取 CouchDB 管理员配置，obsync 不对设备开放。服务端配置由 obsync 自动维护，忽略即可。

清理（删除容器与全部数据，不可恢复）：

```sh
docker compose -f deploy/compose.yaml down -v
```

接入过程中的常见问题见 [10 · 常见问题](10-faq.md)。

### 2.4 平台支持与已知问题

| 平台 | 状态 |
|---|---|
| Linux x86_64，Docker Engine（Debian 13 实测） | 已验证：compose 部署、PouchDB 端到端复制 |
| macOS Intel，OrbStack | **不可用**：CouchDB 反复重启，见下文 |
| macOS（Apple Silicon 或 Docker Desktop）、Linux arm64、Windows | 未验证 |

**macOS 上 CouchDB 反复重启（退出码 134）**

现象：`couchdb` 容器处于 `Restarting (134)`；`docker compose logs couchdb` 中反复出现

```
OS monotonic time stepped backwards!
```

obsync 日志中随之出现 `CouchDB did not become ready`。

原因：CouchDB 运行在 Erlang 虚拟机上。Erlang 每次读取操作系统的单调时钟都会检查它是否倒退，发现倒退立即中止进程；该检查在 Erlang 编译时固定启用（`erl_time.h` 中的 `ERTS_CHECK_MONOTONIC_TIME`），没有运行参数可以关闭。macOS 上的容器运行在一个 Linux 虚拟机中，当这个虚拟机的时钟源是不稳定的 `tsc` 时，单调时钟会出现亚毫秒级的倒退，CouchDB 随即崩溃。这是宿主环境的限制，修改 obsync 或 CouchDB 的配置都无法绕过。

检查容器所在虚拟机的时钟源：

```sh
docker run --rm alpine sh -c 'echo current: $(cat /sys/devices/system/clocksource/clocksource0/current_clocksource); echo available: $(cat /sys/devices/system/clocksource/clocksource0/available_clocksource)'
```

- `current` 是 `kvm-clock`、`hpet` 等非 `tsc` 时钟源：不受此问题影响。
- `current` 是 `tsc`，但 `available` 中还有 `kvm-clock` 或 `hpet`：可以临时切换（重启 Docker 运行环境后恢复）：

  ```sh
  docker run --rm --privileged alpine sh -c 'echo kvm-clock > /sys/devices/system/clocksource/clocksource0/current_clocksource'
  ```

- `available` 中只有 `tsc`（Intel Mac 上的 OrbStack 实测如此）：这个环境无法稳定运行 CouchDB。

在 macOS 上测试时的建议：

- **推荐**：把服务端部署在 Linux 机器上（局域网中的机器或云服务器），Mac 上的 Obsidian 只作为客户端连接。这与真实部署一致。
- 尝试其他 Docker 运行环境（例如 Docker Desktop），先用上面的命令检查时钟源，不是只有 `tsc` 再部署。此组合未经验证。

## 3. 配置参考

优先级：内置默认值 < `config.toml` < 环境变量（`OBSYNC__<SECTION>__<KEY>`）< 命令行参数。

```toml
[sync]
listen            = "0.0.0.0:8080"
public_url        = "https://sync.example.com"   # 必填，写入设备连接信息
trusted_proxies   = []                            # CIDR 列表
cors_origins      = ["app://obsidian.md", "capacitor://localhost", "http://localhost"]
cors_extra_headers = []
max_request_body  = "64MiB"

[sync.limits]
rate_per_second   = 20
burst             = 200
max_in_flight     = 16
max_longpoll      = 2

[sync.auth_budget]
ip                = { failures = 20, window = "10m" }
login_ip          = { failures = 5,  window = "10m" }
leak_alert        = { distinct_ips = 3, window = "1h" }
lock_initial      = "1m"
lock_max          = "1h"

[sync.breaker]
window            = "30s"
min_requests      = 20
failure_ratio     = 0.5
consecutive_connect_failures = 5
open_initial      = "15s"
open_max          = "2m"

[admin]
listen            = "0.0.0.0:8081"
access            = "private"                     # 必填："private" | "public"
allowed_cidrs     = ["127.0.0.1/32", "172.31.253.1/32"]  # private 时必填；第二项是参考 compose 网络的网关
public_url        = "https://admin.example.com"   # public 时必填，必须为 https
trusted_proxies   = []
metrics_cidrs     = []
session_idle      = "30m"
session_max       = "12h"
reauth_window     = "5m"

[admin.login_budget]
ip                = { failures = 10, window = "10m" }
global_surge      = { failures = 30, window = "1m", max_delay = "5s" }

[couchdb]
url               = "http://couchdb:5984"
admin_user        = "admin"
admin_password_file = "/secrets/couchdb_admin_password"   # 不存在时自动生成

[storage]
path              = "/data/obsync.db"
master_key_file   = "/data/master_key"                    # 不存在时自动生成（仅新安装）
audit_retention   = "180d"

[log]
level             = "info"
format            = "json"
```

### 3.1 启动校验

以下情况**拒绝启动**：

- 存在未知配置项，或值无法解析。
- `sync.public_url` 缺失。
- `admin.access` 缺失。
- `private` 模式下 `allowed_cidrs` 为空，或包含 `0.0.0.0/0`、`::/0`。
- `public` 模式下 `public_url` 缺失或不是 `https://`。
- 两个监听地址相同。
- 主密钥文件内容不是 32 字节的 Base64 编码，或与控制存储中的校验值不匹配。
- 主密钥文件缺失，但控制存储已经记录过主密钥。
- 机密文件存在但为空。
- 需要创建初始管理员，但部署者设定的用户名或密码不满足策略。
- `couchdb.url` 不是 `http://`（CouchDB 只在内部网络访问）。
- CouchDB 在 120 秒内没有就绪，或拒绝管理员凭据（例如密码文件被替换，而 CouchDB 已用旧密码初始化）。
- CouchDB 版本低于 3.3。

以下情况**启动但告警**：

- `sync.public_url` 不是 `https://`。
- `public` 模式下 `admin.trusted_proxies` 为空。
- 仍然提供了初始管理员配置，但管理员已存在。

### 3.2 管理入口：`access`、`trusted_proxies`、`allowed_cidrs`、`public_url`

这四项共同决定谁能打开管理控制台、能否登录。设计见 [05 §2](05-admin-plane.md) 与 [03 §5.5](03-security.md)。

**obsync 如何判断一个请求**

每个到达 8081 的请求依次经过三步：

1. **确定客户端地址**。TCP 对端在 `admin.trusted_proxies` 中时，才读取 `X-Forwarded-For`：从右往左跳过可信代理，第一个不可信的地址就是客户端；对端不是可信代理时，对端地址就是客户端，它发送的 `X-Forwarded-For` 一律忽略。
2. **入口守卫**。`private` 时客户端地址必须在 `admin.allowed_cidrs` 中，否则直接关闭连接，不返回任何内容（浏览器只显示无法连接）；`public` 时不检查来源，但请求必须来自可信代理并带 `X-Forwarded-Proto: https`，否则返回 `421`。
3. **是否 HTTPS**。对端是可信代理且 `X-Forwarded-Proto` 为 `https` 时视为 HTTPS：发送 HSTS，会话 Cookie 使用 `__Host-` 前缀与 `Secure`。

之后，登录与所有修改操作还会检查浏览器发送的 `Origin`（防 CSRF）：必须等于“管理入口的源”，见下面的 `public_url`。

**如何确定各项的值**

按请求经过的路径，从外往里确定：

1. **`access`**：只有自己的设备或指定网络访问时用 `private`；管理入口要对任意网络开放、只靠管理员密码保护时用 `public`。经 VPN 或组网工具访问的部署仍属于 `private`。
2. **`trusted_proxies`**：列出**转发方**，即浏览器与 obsync 之间的反向代理、隧道或入口网关的地址。只列转发方，不要列客户端：列在这里的地址可以在 `X-Forwarded-For` 中声明任意客户端地址。浏览器直接连接 obsync 时留空。
3. **`allowed_cidrs`**（`private` 时必填）：列出**经第 1 步解析后**的客户端地址，即浏览器所在的设备或网络，而不是代理的地址。不接受 `0.0.0.0/0` 与 `::/0`，需要对任意地址开放时改用 `public`。
4. **`public_url`**：见下文。

不确定请求经过了哪些转发时，先观察再填写：临时打开入口守卫的调试日志，访问一次，再看被拒绝的连接来自哪里。

```sh
# config.toml 中临时设置 [log] level = "obsync::plane::admin=debug,info"，然后：
docker compose -f deploy/compose.yaml restart obsync
docker compose -f deploy/compose.yaml logs obsync | grep "refused by the entry guard"
```

日志中的 `peer=` 是 TCP 对端。如果它是代理的地址，把它加入 `trusted_proxies`，再看代理转发的 `X-Forwarded-For`（多数代理可以记录请求头），把其中最左边的客户端地址或其所在网段加入 `allowed_cidrs`。例如某个入口网关转发的请求头为

```
X-Forwarded-For: 2001:db8:42::7, 10.88.0.1, 10.88.0.2
X-Forwarded-Proto: https
```

右边两项是网关内部的两跳，最左边是浏览器所在的设备，相应的配置为 `trusted_proxies = ["10.88.0.0/24"]`、`allowed_cidrs = ["2001:db8:42::/48"]`。配置正确后恢复日志级别。

**经 Docker 发布端口时的来源地址**

- 从宿主机本机（含 SSH 隧道）连接发布的端口时，obsync 看到的来源是 compose 网络的网关 `172.31.253.1`，不是 `127.0.0.1`。所以参考配置的 `allowed_cidrs` 包含网关地址；其中的 `127.0.0.1/32` 只在不经 Docker、直接在宿主机上运行 obsync 时起作用。
- 把 8081 发布到所有网卡（例如为了让其他机器上的代理访问，见 §6.1）时要注意：容器网络未启用 IPv6，经宿主机 IPv6 地址到达的连接由 Docker 的用户态代理转入，来源同样显示为网关地址。此时 `allowed_cidrs` 或 `trusted_proxies` 中的 `172.31.253.1/32` 会放行这些连接。转发方的连接不经网关时（`peer=` 是代理自己的地址），从两个列表中删除网关地址；必须保留时，用宿主机防火墙阻止外部直接访问 8081。

**`public_url`：管理入口的源**

`Origin` 检查以“管理入口的源”为准：配置了 `admin.public_url` 时取它的源（协议、主机、端口），否则取浏览器实际使用的协议（第 3 步）加 `Host` 头。

- 填**浏览器地址栏中管理控制台的地址**，例如 `https://admin.example.com`。与浏览器实际地址不一致时（例如填了 `http://localhost:8081`，却经 `https://admin.example.com` 访问），登录页能打开，但登录与所有修改操作返回 `403 origin_mismatch`。
- `public` 时必填且必须是 `https://`。
- `private` 时可以不填，此时按请求推算；适合同一个入口有多个访问地址的情况，例如既经代理域名访问，又经 SSH 隧道以 `http://127.0.0.1:8081` 访问。经代理访问时，代理需要保留原始 `Host` 头，并在 HTTPS 时发送 `X-Forwarded-Proto: https`。

修改 `config.toml` 后执行 `docker compose -f deploy/compose.yaml restart obsync` 生效（§6.1）。

## 4. 命令行

| 命令 | 说明 |
|---|---|
| `obsync serve` | 运行服务（容器默认命令） |
| `obsync init` | 交互式生成 `config.toml` 与 `compose.yaml` |
| `obsync admin create <用户名>` | 创建管理员 |
| `obsync admin reset-password <用户名>` | 重置密码并使其会话失效 |
| `obsync admin list` | 列出管理员 |
| `obsync user create <名称> [--display-name]` · `user list` | 创建 / 列出用户 |
| `obsync vault create <名称> [--user]` · `vault list` | 创建 / 列出仓库（只写期望状态，由调和器创建数据库） |
| `obsync vault reset <名称> [--user] --yes` | 删除仓库在服务器上的全部数据（调和器删除并重建数据库，设备凭据不变）。之后在保存完整笔记的设备上执行 LiveSync 的"覆盖服务器"，其他设备重新拉取 |
| `obsync device create <设备名> --vault <仓库> [--user] [--platform] [--read-only] [--login]` | 添加设备，显示一次连接信息 |
| `obsync device rotate-token <login>` · `device list` | 轮换 token（旧 token 立即失效）/ 列出设备 |
| `obsync doctor` | 检查配置、机密、控制存储、CouchDB 连接与配置、CouchDB 是否从外部可达、监听地址 |
| `obsync backup <输出路径>` | 生成控制存储一致性快照并打包清单 |
| `obsync migrate` | 只执行迁移（`serve` 启动时也会自动执行） |
| `obsync version` | 版本与构建信息 |

在容器中执行：`docker compose exec obsync obsync <命令>`。说明：

- 命令行与管理 API 调用同一套服务，写入同样的审计事件，操作者记为 `cli`。
- 密码**不接受命令行参数**（会出现在 `ps` 与 shell 历史中）：加 `--password-stdin` 从标准输入读取第一行，否则自动生成并显示一次，且首次登录必须修改。
- 只有一个用户时 `--user` 可以省略。
- 需要主密钥的命令（如创建仓库）只校验、不生成主密钥：安装必须先完整启动过一次 `serve`。
- `user`、`vault`、`device` 命令在控制台完成前用于日常管理，之后保留用于脚本与排障。

## 5. CouchDB 要求

- 版本：3.3 及以上，推荐 3.5。
- 单节点模式。
- 调和器负责保持以下配置：

| 配置 | 值 | 原因 |
|---|---|---|
| `chttpd/require_valid_user` | `true` | 拒绝匿名访问 |
| `chttpd_auth/require_valid_user` | `true` | 同上 |
| `chttpd/require_valid_user_except_for_up` | `true` | 只开放无状态的 `/_up`，供容器健康检查使用 |
| `chttpd/enable_cors` | `false` | CORS 由网关处理 |
| `chttpd/max_http_request_size` | `4294967296` | LiveSync 建议值 |
| `couchdb/max_document_size` | `50000000` | LiveSync 建议值 |
| 系统数据库 `_users`、`_replicator` | 存在 | 单节点初始化 |

## 6. 升级

- 版本号遵循语义化版本；同一主版本内保证配置与控制存储向前兼容。
- 控制存储只做前向迁移。`serve` 或 `migrate` 发现待执行的迁移时，先用 `VACUUM INTO` 在控制存储所在目录的 `backups/` 下生成快照（`obsync.db.pre-<版本>.<毫秒时间戳>`），再执行迁移；任何一步失败都拒绝启动。全新安装不生成快照。
- 控制存储的结构版本高于当前程序所支持的版本时（即降级），拒绝启动。
- 发布说明中列出经过测试的 CouchDB 与 LiveSync 版本。

### 6.1 更新参考 compose 部署

拉取新代码、修改 compose 文件或镜像之后，**整体重建**整个 compose 项目，不要只重建 obsync：

```sh
git pull
docker compose -f deploy/compose.yaml down            # 不要加 -v
docker compose -f deploy/compose.yaml up -d --build
docker compose -f deploy/compose.yaml logs -f obsync  # 出现 obsync started 后按 Ctrl+C
```

确认两个入口都在监听（在部署机器上执行；返回任意 HTTP 状态码即可，`000` 表示没有在监听）：

```sh
curl -s -o /dev/null -w 'sync  %{http_code}\n' http://127.0.0.1:8080/
curl -s -o /dev/null -w 'admin %{http_code}\n' http://127.0.0.1:8081/
```

**为什么要 `down` 再 `up`**：项目已在运行时，`up -d --build` 只重建发生变化的服务，通常只有 obsync，`backend` 网络与 CouchDB 容器保持原样。实际部署中出现过这样的情况：运行了数小时的网络与 CouchDB 保持不动，只有 obsync 被重建，新容器无法经 Docker 内置 DNS 解析 `couchdb`，日志反复出现

```
Error: CouchDB did not become ready
Caused by:
    CouchDB is unreachable: GET /: client error (Connect): dns error: failed to lookup address information: Temporary failure in name resolution
```

obsync 在连上 CouchDB 并完成第一次调和之后才绑定监听（[02 §4.5](02-architecture.md)），连不上时等待 120 秒后退出、由 Docker 重启，于是同步与管理入口同时不可用，看起来像网络不通。两个容器此时都在同一个网络中，`down` 后再 `up` 即恢复；确切原因没有查明。整体重建的停机时间与只重建 obsync 相当，所以统一采用这种方式。若整体重建后仍出现上述错误，问题在宿主机的 Docker 网络（例如防火墙规则影响了容器 DNS），可以借用 busybox 在 obsync 的网络命名空间中排查（obsync 镜像没有 shell）：

```sh
docker run --rm --network container:obsync-obsync-1 busybox nslookup couchdb 127.0.0.11
```

**`down` 保留哪些东西**：`down` 删除容器与 `backend` 网络，不删除命名卷。用户、仓库、设备、管理员、主密钥（`obsync-data`），CouchDB 管理员密码（`obsync-secrets`）与笔记数据（`couchdb-data`）全部保留，设备不需要重新配置。**会删除数据的操作**：`down -v`、`docker volume prune`、`docker system prune --volumes`、`docker volume rm`。

**只改了 `config.toml`**：配置文件以只读方式挂载，`docker compose -f deploy/compose.yaml restart obsync` 即可让新配置生效。`restart` 不读取 compose 文件，端口、环境变量、镜像的改动必须用上面的步骤。

**本地修改 compose**：不要直接编辑 `deploy/compose.yaml`（之后 `git pull` 会冲突），在同一目录新建 `compose.override.yaml`，只写与参考文件不同的部分。例如让其他机器上的可信代理访问管理面：

```yaml
# deploy/compose.override.yaml
services:
  obsync:
    ports: !override
      - "8080:8080"
      - "8081:8081"   # 不再限于本机回环地址；入口仍由 admin.access 与 allowed_cidrs 控制
```

- `!override` 表示替换而不是合并列表。省略它会同时发布 `127.0.0.1:8081` 与 `8081`，启动时端口冲突。需要 Docker Compose 2.24.4 及以上。
- 在 `deploy/` 目录中执行不带 `-f` 的 `docker compose` 时，override 文件会自动合并；一旦用 `-f` 指定文件，就必须把它也列出：`docker compose -f deploy/compose.yaml -f deploy/compose.override.yaml ...`。用 `docker compose ... config` 查看合并结果。
- 不要把整个 `compose.yaml` 复制成 override 文件：复制件中的旧内容会在以后覆盖参考文件的更新。
- 与 `deploy/config.toml` 一样，`deploy/compose.override.yaml` 属于单个部署，已在 `.gitignore` 中排除。

## 7. 备份与恢复

**需要一起备份的三样东西**：

| 内容 | 方法 |
|---|---|
| 控制存储 | `obsync backup`（可在运行中执行） |
| CouchDB 数据 | 停止写入后快照数据卷，或复制到另一个 CouchDB |
| 主密钥 | 与上述备份分开保管 |

缺少控制存储，所有设备都无法认证；缺少主密钥，存储账号密码无法解密（可以通过轮换全部存储账号恢复）；缺少 CouchDB 数据，笔记需要从设备重新上传。

**恢复**：放回控制存储与 CouchDB 数据卷、放回主密钥 → 启动 → 调和器自动修复两者之间的差异。

## 8. 可观测性

**日志**：JSON；每条请求日志包含 `request_id`、`plane`、`device_id` 或 `admin_id`、`vault_id`、路由类别、状态码、耗时、上下行字节数、客户端 IP。

**指标**（`/metrics`）：

| 指标 | 说明 |
|---|---|
| `obsync_sync_requests_total{route,status}` | 同步请求 |
| `obsync_sync_request_duration_seconds{route}` | 同步请求耗时 |
| `obsync_sync_bytes_total{direction}` | 流量 |
| `obsync_sync_active_longpolls` | 挂起的长连接 |
| `obsync_auth_failures_total{plane}` | 认证失败 |
| `obsync_lockouts_active{plane}` | 当前锁定 |
| `obsync_breaker_state` | 熔断状态 |
| `obsync_reconcile_runs_total{result}` | 调和 |
| `obsync_devices_online` | 在线设备 |
| `obsync_couchdb_up` | CouchDB 可用性 |

**健康检查**：`/healthz`（存活）、`/readyz`（就绪）。
