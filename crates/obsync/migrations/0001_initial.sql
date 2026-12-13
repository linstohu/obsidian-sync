-- Initial control store schema. See docs/07-data-model.md.
-- IDs are UUIDv7 text; timestamps are UTC milliseconds since the Unix epoch.

CREATE TABLE meta (
  key     TEXT PRIMARY KEY,
  value   TEXT NOT NULL
) STRICT;

-- Administrators --------------------------------------------------------------

CREATE TABLE admins (
  id                  TEXT PRIMARY KEY,
  username            TEXT NOT NULL UNIQUE,
  password_hash       TEXT NOT NULL,
  must_change_password INTEGER NOT NULL DEFAULT 0 CHECK (must_change_password IN (0, 1)),
  password_changed_at INTEGER NOT NULL,
  created_at          INTEGER NOT NULL,
  last_login_at       INTEGER
) STRICT;

CREATE TABLE admin_sessions (
  id_sha256     BLOB PRIMARY KEY CHECK (length(id_sha256) = 32),
  admin_id      TEXT NOT NULL REFERENCES admins(id) ON DELETE CASCADE,
  created_at    INTEGER NOT NULL,
  last_seen_at  INTEGER NOT NULL,
  reauth_at     INTEGER,
  ip            TEXT NOT NULL,
  user_agent    TEXT
) STRICT;
CREATE INDEX admin_sessions_admin ON admin_sessions(admin_id);

CREATE TABLE admin_known_ips (
  admin_id      TEXT NOT NULL REFERENCES admins(id) ON DELETE CASCADE,
  ip            TEXT NOT NULL,
  first_seen_at INTEGER NOT NULL,
  PRIMARY KEY (admin_id, ip)
) STRICT;

-- Users, vaults, storage accounts, devices -------------------------------------

CREATE TABLE users (
  id            TEXT PRIMARY KEY,
  name          TEXT NOT NULL UNIQUE,
  display_name  TEXT NOT NULL,
  note          TEXT,
  status        TEXT NOT NULL CHECK (status IN ('active', 'disabled')),
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL
) STRICT;

CREATE TABLE vaults (
  id                 TEXT PRIMARY KEY,
  user_id            TEXT NOT NULL REFERENCES users(id),
  name               TEXT NOT NULL,
  couch_db           TEXT NOT NULL UNIQUE,
  state              TEXT NOT NULL CHECK (state IN
                       ('provisioning', 'ready', 'disabled', 'resetting', 'deleting')),
  last_reconciled_at INTEGER,
  last_error         TEXT,
  retry_count        INTEGER NOT NULL DEFAULT 0,
  created_at         INTEGER NOT NULL,
  updated_at         INTEGER NOT NULL,
  UNIQUE (user_id, name)
) STRICT;

CREATE TABLE storage_accounts (
  id            TEXT PRIMARY KEY,
  vault_id      TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE,
  username      TEXT NOT NULL UNIQUE,
  password_enc  BLOB NOT NULL,
  created_at    INTEGER NOT NULL,
  rotated_at    INTEGER
) STRICT;
CREATE INDEX storage_accounts_vault ON storage_accounts(vault_id);

CREATE TABLE devices (
  id                 TEXT PRIMARY KEY,
  vault_id           TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE,
  storage_account_id TEXT NOT NULL REFERENCES storage_accounts(id),
  name               TEXT NOT NULL,
  platform           TEXT CHECK (platform IN
                       ('iphone', 'ipad', 'android', 'mac', 'windows', 'linux', 'other')),
  login              TEXT NOT NULL UNIQUE,
  token_sha256       BLOB NOT NULL CHECK (length(token_sha256) = 32),
  access             TEXT NOT NULL CHECK (access IN ('read_write', 'read_only')),
  status             TEXT NOT NULL CHECK (status IN ('active', 'disabled')),
  created_at         INTEGER NOT NULL,
  token_rotated_at   INTEGER NOT NULL,
  first_seen_at      INTEGER,
  last_seen_at       INTEGER,
  last_ip            TEXT,
  last_user_agent    TEXT
) STRICT;
CREATE INDEX devices_vault ON devices(vault_id);
CREATE INDEX devices_storage_account ON devices(storage_account_id);

-- Alerts and audit -------------------------------------------------------------

CREATE TABLE alerts (
  id            TEXT PRIMARY KEY,
  kind          TEXT NOT NULL,
  severity      TEXT NOT NULL CHECK (severity IN ('info', 'warning', 'critical')),
  target_kind   TEXT,
  target_id     TEXT,
  dedupe_key    TEXT NOT NULL,
  message       TEXT NOT NULL,
  detail        TEXT,
  first_at      INTEGER NOT NULL,
  last_at       INTEGER NOT NULL,
  count         INTEGER NOT NULL DEFAULT 1,
  resolved_at   INTEGER,
  acked_at      INTEGER,
  acked_by      TEXT
) STRICT;
CREATE UNIQUE INDEX alerts_open ON alerts(dedupe_key) WHERE resolved_at IS NULL;

CREATE TABLE audit_events (
  id            TEXT PRIMARY KEY,
  ts            INTEGER NOT NULL,
  actor_kind    TEXT NOT NULL CHECK (actor_kind IN
                  ('admin', 'device', 'system', 'cli', 'anonymous')),
  actor_id      TEXT,
  action        TEXT NOT NULL,
  target_kind   TEXT,
  target_id     TEXT,
  ip            TEXT,
  request_id    TEXT,
  detail        TEXT
) STRICT;
CREATE INDEX audit_ts ON audit_events(ts);
CREATE INDEX audit_target ON audit_events(target_kind, target_id, ts);
