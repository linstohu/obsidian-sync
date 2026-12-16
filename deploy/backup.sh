#!/usr/bin/env bash
# Back up a reference compose deployment while it runs.
# See docs/08-deployment-operations.md §7.1.
#
#   deploy/backup.sh <destination> [--master-key-to <file>]
#
# Creates <destination>/obsync-backup-<UTC time>/ with
#   control/obsync.db, control/manifest.json   (obsync backup)
#   couchdb/indexes.tar, couchdb/data.tar      (CouchDB volume, indexes first)
#   SHA256SUMS
# The master key is never written into the backup; --master-key-to exports
# it to a separate file.
set -euo pipefail

usage() {
    echo "usage: $0 <destination> [--master-key-to <file>]" >&2
    exit 2
}

destination=""
master_key_to=""
while [ $# -gt 0 ]; do
    case "$1" in
        --master-key-to) [ $# -ge 2 ] || usage; master_key_to="$2"; shift 2 ;;
        -h|--help) usage ;;
        -*) usage ;;
        *) [ -z "$destination" ] || usage; destination="$1"; shift ;;
    esac
done
[ -n "$destination" ] || usage

script_dir="$(cd "$(dirname "$0")" && pwd)"
compose=(docker compose -f "$script_dir/compose.yaml")
[ -f "$script_dir/compose.override.yaml" ] && compose+=(-f "$script_dir/compose.override.yaml")

# Paths inside the obsync container (reference compose.yaml and config).
container_backups=/data/backups/cli
container_master_key=/data/master_key

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

obsync_id="$("${compose[@]}" ps -q obsync)"
couchdb_id="$("${compose[@]}" ps -q couchdb)"
[ -n "$obsync_id" ] && [ -n "$couchdb_id" ] \
    || { echo "error: obsync and couchdb must be running (docker compose up -d)" >&2; exit 1; }

umask 077
mkdir -p "$destination"
destination="$(cd "$destination" && pwd)"

# 1. Control store: a consistent snapshot written inside the data volume.
echo "==> backing up the control store"
inner="$("${compose[@]}" exec -T obsync obsync backup "$container_backups" | tee /dev/stderr | tail -n 1)"
name="$(basename "$inner")"
case "$name" in obsync-backup-*) ;; *) echo "error: unexpected output from obsync backup" >&2; exit 1 ;; esac
out="$destination/$name"
mkdir "$out"
"${compose[@]}" cp "obsync:$inner" "$out/control" >/dev/null
# The distroless obsync image has no shell: remove the copy in the volume
# with a helper container that shares obsync's volumes.
docker run --rm --volumes-from "$obsync_id" --entrypoint rm \
    "$(docker inspect -f '{{.Config.Image}}' "$couchdb_id")" -rf "$inner"

# 2. CouchDB: copy the volume while it runs. Indexes first, then the
#    database files (docs.couchdb.org, "Backing up CouchDB").
echo "==> backing up CouchDB data"
mkdir "$out/couchdb"
docker run --rm --volumes-from "$couchdb_id:ro" -v "$out/couchdb:/out" \
    -e OWNER="$(id -u):$(id -g)" --entrypoint sh \
    "$(docker inspect -f '{{.Config.Image}}' "$couchdb_id")" -c '
        set -e
        cd /opt/couchdb/data
        if [ -d .shards ]; then tar -cf /out/indexes.tar .shards; else tar -cf /out/indexes.tar --files-from /dev/null; fi
        tar -cf /out/data.tar --exclude=./.shards .
        chown "$OWNER" /out/indexes.tar /out/data.tar
        chmod 600 /out/indexes.tar /out/data.tar'

# 3. Checksums.
(cd "$out" && sha256 control/obsync.db control/manifest.json couchdb/indexes.tar couchdb/data.tar > SHA256SUMS)
chmod -R go-rwx "$out"

# 4. Optional: export the master key to a separate file.
if [ -n "$master_key_to" ]; then
    case "$(cd "$(dirname "$master_key_to")" && pwd)/" in
        "$out"/*) echo "error: --master-key-to must be outside the backup directory" >&2; exit 1 ;;
    esac
    [ -e "$master_key_to" ] && { echo "error: $master_key_to already exists" >&2; exit 1; }
    "${compose[@]}" cp "obsync:$container_master_key" "$master_key_to" >/dev/null
    chmod 600 "$master_key_to"
    echo "==> master key exported to $master_key_to"
fi

echo
echo "backup written to $out"
du -sh "$out" | cut -f1 | sed 's/^/  size: /'
[ -n "$master_key_to" ] || echo "  the master key is not included; export it once with --master-key-to"
