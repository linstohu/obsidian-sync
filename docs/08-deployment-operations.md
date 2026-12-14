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
admin.access = "private"，allowed_cidrs = ["127.0.0.1/32"]
```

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

obsync 必须先于 CouchDB 启动：它负责生成 CouchDB 管理员密码，CouchDB 等到密码文件出现后再启动；obsync 自己在连接 CouchDB 时等待其就绪。

```yaml
services:
  obsync:
    image: ghcr.io/<org>/obsync:1
    restart: unless-stopped
    environment:
      OBSYNC_CONFIG: /etc/obsync/config.toml
      # 可选：OBSYNC_ADMIN_USERNAME、OBSYNC_ADMIN_PASSWORD(_FILE)
    volumes:
      - ./config.toml:/etc/obsync/config.toml:ro
      - obsync-data:/data            # 控制存储与主密钥
      - obsync-secrets:/secrets      # 与 CouchDB 共享的机密
    ports:
      - "8080:8080"
      - "127.0.0.1:8081:8081"
    networks: [internal]

  couchdb:
    image: couchdb:3.5
    restart: unless-stopped
    depends_on:
      obsync: { condition: service_started }
    # 等待 obsync 生成管理员密码，再交给官方入口脚本完成初始化
    entrypoint: ["/bin/sh", "-c"]
    command:
      - |
        while [ ! -s /secrets/couchdb_admin_password ]; do sleep 1; done
        export COUCHDB_PASSWORD="$$(cat /secrets/couchdb_admin_password)"
        exec tini -- /docker-entrypoint.sh /opt/couchdb/bin/couchdb
    environment:
      COUCHDB_USER: admin
    volumes:
      - couchdb-data:/opt/couchdb/data
      - obsync-secrets:/secrets:ro
    networks: [internal]             # 不映射任何端口

networks:
  internal: {}
volumes:
  obsync-data: {}
  obsync-secrets: {}
  couchdb-data: {}
```

> CouchDB 容器的入口命令依赖官方镜像的入口脚本，发布前以实际镜像验证（见 [09](09-roadmap.md)）。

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
allowed_cidrs     = ["127.0.0.1/32"]              # private 时必填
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
