# 07 · 数据模型

> **这篇讲什么**：obsync 的数据分别存在哪里，控制存储有哪些表和字段，告警和审计记录些什么。
> **谁该读**：改动存储层或迁移的人；需要直接查询控制存储排障的人；想知道审计里有哪些动作的人。

## 1. 存放位置

**一句话**：需要长期保存的都在控制存储（一个 SQLite 文件）里；锁定、限流这类安全计数只在内存中，重启就清零；笔记本身只在 CouchDB 里。

| 数据 | 位置 | 生命周期 |
|---|---|---|
| 用户、仓库、存储账号、设备、管理员、会话、告警、审计 | 控制存储（SQLite，WAL） | 持久 |
| 失败预算、锁定、限流、熔断 | 进程内存 | 重启后清空 |
| 在线状态、聚合审计的待写入部分 | 进程内存，每 30 秒批量写入控制存储 | 正常退出时写入 |
| 笔记数据 | CouchDB | 持久 |

ID 使用 UUIDv7 文本；时间使用 UTC 毫秒时间戳。所有表都是 SQLite `STRICT` 表，列类型被严格检查；外键约束在每个连接上开启。迁移记录保存在 sqlx 的 `_sqlx_migrations` 表中，实际 DDL 以 `crates/obsync/migrations/` 为准。

## 2. 表结构

先看各表之间的关系，再看具体字段：

```
users ──1:N── vaults ──1:N── storage_accounts
                 │                  │
                 └──1:N── devices ──┘   （每台设备使用本仓库的一个存储账号）

admins ──1:N── admin_sessions
       └─1:N── admin_known_ips

meta · alerts · audit_events   （独立的表）
```

字段说明写在 SQL 注释里。实际建表语句以 `crates/obsync/migrations/` 为准：

```sql
-- 元数据
CREATE TABLE meta (
  key     TEXT PRIMARY KEY,   -- master_key_check、installation_id、installed_at、last_backup_at、backup_reminder_snoozed_until
  value   TEXT NOT NULL
);

-- 管理员
CREATE TABLE admins (
  id                  TEXT PRIMARY KEY,
  username            TEXT NOT NULL UNIQUE,
  password_hash       TEXT NOT NULL,          -- Argon2id PHC 字符串
  must_change_password INTEGER NOT NULL DEFAULT 0,  -- 1：首次登录必须修改（密码由系统生成）
  password_changed_at INTEGER NOT NULL,
  created_at          INTEGER NOT NULL,
  last_login_at       INTEGER
);

CREATE TABLE admin_sessions (
  id_sha256     BLOB PRIMARY KEY CHECK (length(id_sha256) = 32),
  admin_id      TEXT NOT NULL REFERENCES admins(id) ON DELETE CASCADE,
  created_at    INTEGER NOT NULL,
  last_seen_at  INTEGER NOT NULL,
  reauth_at     INTEGER,
  ip            TEXT NOT NULL,
  user_agent    TEXT
);

CREATE TABLE admin_known_ips (               -- 用于"新 IP 登录"告警
  admin_id      TEXT NOT NULL REFERENCES admins(id) ON DELETE CASCADE,
  ip            TEXT NOT NULL,
  first_seen_at INTEGER NOT NULL,
  PRIMARY KEY (admin_id, ip)
);

-- 用户
CREATE TABLE users (
  id            TEXT PRIMARY KEY,
  name          TEXT NOT NULL UNIQUE,         -- ^[a-z0-9][a-z0-9-]{1,31}$，用于生成 login
  display_name  TEXT NOT NULL,
  note          TEXT,
  status        TEXT NOT NULL CHECK (status IN ('active','disabled')),
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL
);

-- 仓库（期望状态）
CREATE TABLE vaults (
  id               TEXT PRIMARY KEY,
  user_id          TEXT NOT NULL REFERENCES users(id),
  name             TEXT NOT NULL,
  couch_db         TEXT NOT NULL UNIQUE,      -- v_<uuid 去掉连字符>
  state            TEXT NOT NULL CHECK (state IN
                     ('provisioning','ready','disabled','resetting','deleting')),
  last_reconciled_at INTEGER,
  last_error       TEXT,
  retry_count      INTEGER NOT NULL DEFAULT 0,
  created_at       INTEGER NOT NULL,
  updated_at       INTEGER NOT NULL,
  UNIQUE (user_id, name)
);

-- 存储账号
CREATE TABLE storage_accounts (
  id            TEXT PRIMARY KEY,
  vault_id      TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE,
  username      TEXT NOT NULL UNIQUE,         -- sa_<短 ID>
  password_enc  BLOB NOT NULL,                -- nonce(24) || XChaCha20-Poly1305 密文
  created_at    INTEGER NOT NULL,
  rotated_at    INTEGER,
  -- active：设备正在使用；pending：轮换中的新账号，调和器建好并验证后接替旧账号；
  -- retiring：已被接替，宽限期（retire_after）后从 CouchDB 与控制存储中删除
  state         TEXT NOT NULL DEFAULT 'active' CHECK (state IN ('active','pending','retiring')),
  replaces      TEXT,                         -- pending 账号接替的账号 ID
  retire_after  INTEGER                       -- retiring 账号的删除时间
);

-- 设备
CREATE TABLE devices (
  id                 TEXT PRIMARY KEY,
  vault_id           TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE,
  storage_account_id TEXT NOT NULL REFERENCES storage_accounts(id),
  name               TEXT NOT NULL,
  platform           TEXT CHECK (platform IN
                       ('iphone','ipad','android','mac','windows','linux','other')),
  login              TEXT NOT NULL UNIQUE,
  token_sha256       BLOB NOT NULL CHECK (length(token_sha256) = 32),
  access             TEXT NOT NULL CHECK (access IN ('read_write','read_only')),
  status             TEXT NOT NULL CHECK (status IN ('active','disabled')),
  created_at         INTEGER NOT NULL,
  token_rotated_at   INTEGER NOT NULL,
  first_seen_at      INTEGER,
  last_seen_at       INTEGER,
  last_ip            TEXT,
  last_user_agent    TEXT
);
CREATE INDEX devices_vault ON devices(vault_id);

-- 告警
CREATE TABLE alerts (
  id            TEXT PRIMARY KEY,
  kind          TEXT NOT NULL,                -- 见 §3
  severity      TEXT NOT NULL CHECK (severity IN ('info','warning','critical')),
  target_kind   TEXT,
  target_id     TEXT,
  dedupe_key    TEXT NOT NULL,
  message       TEXT NOT NULL,
  detail        TEXT,                         -- JSON，不含机密
  first_at      INTEGER NOT NULL,
  last_at       INTEGER NOT NULL,
  count         INTEGER NOT NULL DEFAULT 1,
  resolved_at   INTEGER,                      -- 条件消失时自动解决
  acked_at      INTEGER,
  acked_by      TEXT
);
CREATE UNIQUE INDEX alerts_open ON alerts(dedupe_key) WHERE resolved_at IS NULL;

-- 审计（只追加）
CREATE TABLE audit_events (
  id            TEXT PRIMARY KEY,
  ts            INTEGER NOT NULL,
  actor_kind    TEXT NOT NULL CHECK (actor_kind IN ('admin','device','system','cli','anonymous')),
  actor_id      TEXT,
  action        TEXT NOT NULL,                -- 见 §4
  target_kind   TEXT,
  target_id     TEXT,
  ip            TEXT,
  request_id    TEXT,
  detail        TEXT                          -- JSON，不含机密
);
CREATE INDEX audit_ts ON audit_events(ts);
CREATE INDEX audit_target ON audit_events(target_kind, target_id, ts);
```

## 3. 告警类型

告警表示“需要管理员关注的情况”。大多数告警在条件消失后自动解决，不需要手动处理；管理员也可以手动确认，表示“已知悉”。

| kind | 级别 | 触发 | 自动解决 |
|---|---|---|---|
| `couchdb_unavailable` | critical | CouchDB 连续不可达 | 恢复后 |
| `breaker_open` | warning | 熔断打开 | 关闭后 |
| `reconcile_failed` | warning | 某仓库调和连续失败 | 调和成功后 |
| `upstream_auth_rejected` | critical | 同步转发时上游返回 401/403 | 调和成功且不再出现后 |
| `token_suspected_leak` | warning | 同一 login 多 IP 认证失败 | 轮换 token 后 |
| `admin_login_new_ip` | info | 管理员从新 IP 登录 | 不自动解决 |
| `admin_login_surge` | warning | 管理面全局登录失败激增 | 恢复正常后 |
| `insecure_sync_url` | warning | `sync.public_url` 不是 HTTPS | 配置修改后 |

## 4. 审计动作

审计记录“谁在什么时候对什么做了什么”，只追加不修改。`action` 字段的全部取值按对象分组如下：

| 分组 | 动作 | 说明 |
|---|---|---|
| 管理员登录 | `auth.admin.login`、`auth.admin.logout`、`auth.admin.session_revoked` | |
| | `auth.admin.login_failed` | `detail.stage` 为 `login`、`reauth` 或 `password_change`；用户名只在格式合法时记录 |
| | `auth.admin.password_changed`、`auth.admin.password_reset` | 后者为命令行重置 |
| 设备认证 | `auth.device.failed` | 按 login + IP + 原因每 30 秒聚合；login 只在格式合法时记录 |
| 安全 | `lockout.set`、`lockout.cleared`、`alert.acked` | |
| 管理员 | `admin.created`、`admin.deleted` | |
| 用户 | `user.created`、`user.updated`、`user.deleted` | |
| 仓库 | `vault.created`、`vault.updated`（改名）、`vault.state_changed`、`vault.delete_requested`、`vault.compacted`、`vault.deleted` | |
| | `vault.reset` | 管理员、命令行或设备发起；设备只能重置没有数据的仓库 |
| | `vault.reset_refused` | 设备试图重置有数据的仓库 |
| 存储账号 | `storage_account.rotated` | |
| 设备 | `device.created`、`device.updated`、`device.token_rotated`、`device.deleted`、`device.first_seen` | |
| 同步 | `sync.forbidden` | 按设备 + 路由类别每 30 秒聚合 |
| 系统 | `system.started` | `serve` 每次成功启动、两个监听都已绑定后写一条；`detail` 含 `version`、`access`、`installation_id`。本地前提不满足而退出时不写，所以反复重启不会刷满审计。CouchDB 不可用不影响写入（[02 §4.5](02-architecture.md)） |
| | `system.config_warning` | [08 §3.1](08-deployment-operations.md) 中“启动但告警”的每一项一条：配置类的告警与 `system.started` 同时写入；CouchDB 被暴露的告警在 obsync 就绪后探测到时写入；代理不在 `trusted_proxies` 中的告警在某个面第一次收到这样的请求时写入；`detail.message` 是告警原文（英文，与日志相同）。命令行的其他命令不写 |
| | `system.audit_purged` | 按保留期清理了审计事件；`detail` 含删除条数 `deleted` 与截止时间 `before`（毫秒） |
| | `system.restored` | 控制存储从备份恢复；`detail` 含备份的 `created_at` 与 `installation_id` |
| | `system.backup_completed` | `obsync backup` 成功写出一份控制存储备份；`detail` 含备份目录名 `name` 与内容计数 `counts` |
| | `system.backup_reminder_dismissed` | 管理员暂不提醒备份；`detail` 含下次提醒的时间 `until`（毫秒） |

## 5. 约束

数据库约束之外，由代码保证的规则：

- 设备的存储账号必须属于同一仓库，由领域层校验。
- 认证通过条件：设备 `active` ∧ 仓库 `ready` ∧ 用户 `active`。
- 不能删除最后一个管理员。
- 审计保留期由 `storage.audit_retention` 设定，默认 180 天，最短 1 天（更短时拒绝启动）。后台任务在启动 1 分钟后第一次清理，之后每 24 小时一次：删除时间早于“现在减去保留期”的审计事件，每批 1000 条，批与批之间让出写锁，避免长时间阻塞其他写入。删除了事件时写一条 `system.audit_purged` 并记 info 日志；没有可删的事件时什么也不写。删除不会缩小数据库文件，释放的空间由之后的写入复用。
- 设备在线信息在内存中聚合，每 30 秒批量写入。
