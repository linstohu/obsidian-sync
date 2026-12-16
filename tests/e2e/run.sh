#!/usr/bin/env bash
# End-to-end replication through obsync against a real CouchDB.
#
#   OBSYNC_TEST_COUCHDB_URL=http://admin:devpass@127.0.0.1:15984 tests/e2e/run.sh
#
# Starts obsync on 127.0.0.1:18080/18081 with a fresh control store in a
# temporary directory, provisions a vault with a read-write and a read-only
# device, and replicates through the gateway with PouchDB.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
couch="${OBSYNC_TEST_COUCHDB_URL:?set OBSYNC_TEST_COUCHDB_URL, e.g. http://admin:devpass@127.0.0.1:15984}"

couch_user="$(node -e 'console.log(decodeURIComponent(new URL(process.argv[1]).username))' "$couch")"
couch_password="$(node -e 'console.log(decodeURIComponent(new URL(process.argv[1]).password))' "$couch")"
couch_base="$(node -e 'const u=new URL(process.argv[1]);u.username="";u.password="";console.log(u.href)' "$couch")"

work="$(mktemp -d)"
mkdir -m 700 "$work/secrets"
printf '%s\n' "$couch_password" > "$work/secrets/couchdb_admin_password"
chmod 600 "$work/secrets/couchdb_admin_password"
cat > "$work/config.toml" <<TOML
[sync]
listen = "127.0.0.1:18080"
public_url = "http://127.0.0.1:18080"
[admin]
listen = "127.0.0.1:18081"
access = "private"
allowed_cidrs = ["127.0.0.1/32"]
[couchdb]
url = "$couch_base"
admin_user = "$couch_user"
admin_password_file = "$work/secrets/couchdb_admin_password"
[storage]
path = "$work/data/obsync.db"
master_key_file = "$work/data/master_key"
[log]
format = "pretty"
TOML

(cd "$root" && cargo build -q)
obsync="$root/target/debug/obsync"
export OBSYNC_CONFIG="$work/config.toml"

"$obsync" serve > "$work/serve.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; echo "logs: $work/serve.log"' EXIT
# Listening comes before CouchDB is ready (docs/02 §4.5): wait for both.
for _ in $(seq 1 120); do
  grep -q "obsync ready" "$work/serve.log" && break
  sleep 0.5
done
grep -q "obsync ready" "$work/serve.log" || { echo "obsync did not become ready" >&2; exit 1; }

"$obsync" user create e2e > /dev/null
"$obsync" vault create Notes > /dev/null
field() { awk -v key="$2" '$1 == key { print $NF }' "$1"; }
"$obsync" device create "E2E Writer" --vault Notes > "$work/rw.txt"
"$obsync" device create "E2E Reader" --vault Notes --read-only > "$work/ro.txt"
"$obsync" vault create Fresh > /dev/null
"$obsync" device create "E2E Rebuilder" --vault Fresh > "$work/fresh.txt"
wait_ready() {
  for _ in $(seq 1 40); do
    "$obsync" vault list | grep -qE ' (provisioning|resetting) ' || return 0
    sleep 0.5
  done
  echo "vaults did not become ready" >&2
  return 1
}
wait_ready

(cd "$here" && [ -d node_modules ] || npm install --no-audit --no-fund --ignore-scripts > /dev/null)
node "$here/replicate.js" http://127.0.0.1:18080 \
  "$(field "$work/rw.txt" Database)" \
  "$(field "$work/rw.txt" Username:)" "$(field "$work/rw.txt" Password:)" \
  "$(field "$work/ro.txt" Username:)" "$(field "$work/ro.txt" Password:)"
node "$here/limits.js" http://127.0.0.1:18080 \
  "$(field "$work/rw.txt" Database)" \
  "$(field "$work/rw.txt" Username:)" "$(field "$work/rw.txt" Password:)" \
  "$(field "$work/ro.txt" Username:)" "$(field "$work/ro.txt" Password:)"
node "$here/rebuild.js" http://127.0.0.1:18080 \
  "$(field "$work/fresh.txt" Database)" \
  "$(field "$work/fresh.txt" Username:)" "$(field "$work/fresh.txt" Password:)" \
  "$(field "$work/rw.txt" Database)" \
  "$(field "$work/rw.txt" Username:)" "$(field "$work/rw.txt" Password:)" \
  "$(field "$work/ro.txt" Username:)" "$(field "$work/ro.txt" Password:)"

# An administrator resets a vault that holds data.
"$obsync" vault reset Notes > /dev/null 2>&1 && { echo "FAIL vault reset without --yes accepted"; exit 1; }
"$obsync" vault reset Notes --yes > /dev/null
wait_ready
count="$(curl -fsS -u "$(field "$work/rw.txt" Username:):$(field "$work/rw.txt" Password:)" \
  "http://127.0.0.1:18080/$(field "$work/rw.txt" Database)" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>console.log(JSON.parse(s).doc_count))')"
if [ "$count" = 0 ]; then echo "PASS administrator reset empties the vault"; else echo "FAIL administrator reset — doc_count=$count"; exit 1; fi
