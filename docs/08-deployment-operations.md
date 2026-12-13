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

```
$ docker run --rm -it -v ./obsync:/out ghcr.io/<org>/obsync init
  ? 设备访问同步服务使用的地址：https://sync.example.com
  ? 管理入口开放方式：private / public
  ? （private）允许访问管理入口的网络：127.0.0.1/32
  ? （public）管理入口地址：https://admin.example.com
  ? 前置代理地址（没有可留空）：
  ? 管理员用户名：admin
  ? 管理员密码：********（强度检查）
  → ./obsync/config.toml
  → ./obsync/secrets/couchdb_admin_password
  → ./obsync/secrets/master_key
  → ./obsync/secrets/admin_password
  → ./obsync/compose.yaml
$ cd obsync && docker compose up -d
$ docker compose exec obsync obsync doctor
```

首次启动创建管理员后，`init` 会提示删除 `secrets/admin_password`。

主密钥文件的内容是 32 个随机字节的标准 Base64 编码（可以带结尾换行），不使用 `init` 时可用 `openssl rand -base64 32 > secrets/master_key` 生成。

### 2.1 参考 `compose.yaml`

```yaml
services:
  couchdb:
    image: couchdb:3.5
    restart: unless-stopped
    environment:
      COUCHDB_USER: admin
      COUCHDB_PASSWORD_FILE: /run/secrets/couchdb_admin_password
    secrets: [couchdb_admin_password]
    volumes: [couchdb-data:/opt/couchdb/data]
    networks: [internal]
    healthcheck:
      test: ["CMD", "curl", "-fsS", "http://127.0.0.1:5984/_up"]
      interval: 10s
      retries: 6

  obsync:
    image: ghcr.io/<org>/obsync:1
    restart: unless-stopped
    depends_on:
      couchdb: { condition: service_healthy }
    environment:
      OBSYNC_CONFIG: /etc/obsync/config.toml
      OBSYNC_ADMIN_USERNAME: admin
      OBSYNC_ADMIN_PASSWORD_FILE: /run/secrets/admin_password
    secrets: [couchdb_admin_password, master_key, admin_password]
    volumes:
      - ./config.toml:/etc/obsync/config.toml:ro
      - obsync-data:/data
    ports:
      - "8080:8080"
      - "127.0.0.1:8081:8081"
    networks: [internal]

networks:
  internal: {}
volumes:
  couchdb-data: {}
  obsync-data: {}
secrets:
  couchdb_admin_password: { file: ./secrets/couchdb_admin_password }
  master_key:             { file: ./secrets/master_key }
  admin_password:         { file: ./secrets/admin_password }
```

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
admin_password_file = "/run/secrets/couchdb_admin_password"

[storage]
path              = "/data/obsync.db"
master_key_file   = "/run/secrets/master_key"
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
- 主密钥文件缺失、内容不是 32 字节的 Base64 编码，或与控制存储中的校验值不匹配。
- 没有管理员，且未提供初始管理员配置。

以下情况**启动但告警**：

- `sync.public_url` 不是 `https://`。
- `public` 模式下 `admin.trusted_proxies` 为空。
- 仍然提供了初始管理员配置，但管理员已存在。

## 4. 命令行

| 命令 | 说明 |
|---|---|
| `obsync serve` | 运行服务（容器默认命令） |
| `obsync init` | 交互式生成配置、机密与 `compose.yaml` |
| `obsync admin create` | 创建管理员 |
| `obsync admin reset-password <用户名>` | 重置密码并使其会话失效 |
| `obsync admin list` | 列出管理员 |
| `obsync doctor` | 检查配置、机密、控制存储、CouchDB 连接与配置、CouchDB 是否从外部可达、监听地址 |
| `obsync backup <输出路径>` | 生成控制存储一致性快照并打包清单 |
| `obsync migrate` | 只执行迁移（`serve` 启动时也会自动执行） |
| `obsync version` | 版本与构建信息 |

## 5. CouchDB 要求

- 版本：3.3 及以上，推荐 3.5。
- 单节点模式。
- 调和器负责保持以下配置：

| 配置 | 值 | 原因 |
|---|---|---|
| `chttpd/require_valid_user` | `true` | 拒绝匿名访问 |
| `chttpd_auth/require_valid_user` | `true` | 同上 |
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
