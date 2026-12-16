#!/usr/bin/env bash
# Restore a backup written by deploy/backup.sh into a reference compose
# deployment. See docs/08-deployment-operations.md §7.2.
#
#   deploy/restore.sh <backup directory> [--master-key <file>] [--couchdb-only]
#
# Overwrites the control store and the CouchDB data. The services are
# stopped first; start them afterwards with `docker compose up -d`.
set -euo pipefail

usage() {
    echo "usage: $0 <backup directory> [--master-key <file>] [--couchdb-only]" >&2
    exit 2
}

backup=""
master_key=""
couchdb_only=false
while [ $# -gt 0 ]; do
    case "$1" in
        --master-key) [ $# -ge 2 ] || usage; master_key="$2"; shift 2 ;;
        --couchdb-only) couchdb_only=true; shift ;;
        -h|--help) usage ;;
        -*) usage ;;
        *) [ -z "$backup" ] || usage; backup="$1"; shift ;;
    esac
done
[ -n "$backup" ] || usage
backup="$(cd "$backup" && pwd)"

script_dir="$(cd "$(dirname "$0")" && pwd)"
compose=(docker compose -f "$script_dir/compose.yaml")
[ -f "$script_dir/compose.override.yaml" ] && compose+=(-f "$script_dir/compose.override.yaml")

sha256_check() { if command -v sha256sum >/dev/null; then sha256sum -c --quiet "$@"; else shasum -a 256 -c --quiet "$@"; fi; }

# 1. Verify every file before touching anything.
echo "==> verifying $backup"
[ -f "$backup/SHA256SUMS" ] || { echo "error: $backup/SHA256SUMS not found; not a backup.sh backup" >&2; exit 1; }
(cd "$backup" && sha256_check SHA256SUMS)

# 2. Stop the services; create the containers if they do not exist yet
#    (restoring onto a new machine).
echo "==> stopping obsync and CouchDB"
"${compose[@]}" create >/dev/null 2>&1 || "${compose[@]}" create
"${compose[@]}" stop

# 3. Control store, with obsync restore in a one-off container. It runs as
#    root to read the backup; obsync restore hands the files back to the
#    owner of the data directory.
if ! $couchdb_only; then
    echo "==> restoring the control store"
    args=(run --rm --no-deps --user 0:0 -v "$backup/control:/restore:ro")
    restore_args=(restore /restore)
    if [ -n "$master_key" ]; then
        args+=(-v "$(cd "$(dirname "$master_key")" && pwd)/$(basename "$master_key"):/restore-key/master_key:ro")
        restore_args+=(--master-key /restore-key/master_key)
    fi
    "${compose[@]}" "${args[@]}" obsync "${restore_args[@]}"
fi

# 4. CouchDB data: empty the volume, then unpack the database files and
#    the indexes, keeping file owners.
echo "==> restoring CouchDB data"
couchdb_id="$("${compose[@]}" ps -aq couchdb)"
docker run --rm --volumes-from "$couchdb_id" -v "$backup/couchdb:/in:ro" --entrypoint sh \
    "$(docker inspect -f '{{.Config.Image}}' "$couchdb_id")" -c '
        set -e
        cd /opt/couchdb/data
        find . -mindepth 1 -delete
        tar --same-owner -xpf /in/data.tar
        tar --same-owner -xpf /in/indexes.tar'

echo
echo "restore complete. Start the services with:"
echo "  cd $script_dir && docker compose up -d"
