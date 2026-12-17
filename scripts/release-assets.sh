#!/usr/bin/env bash
# Write the files attached to a GitHub Release into OUT_DIR: a compose.yaml
# that runs the published image instead of building it, the helper scripts,
# the example configuration and SHA256SUMS. See
# docs/08-deployment-operations.md §2.5.
#
#   scripts/release-assets.sh IMAGE_REF OUT_DIR
#
# IMAGE_REF names the image by tag and digest, e.g.
# ghcr.io/linstohu/obsync:1.2.3@sha256:<64 hex digits>.
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $0 IMAGE_REF OUT_DIR" >&2; exit 2; }
image_ref="$1"
out="$2"
[[ "$image_ref" =~ ^[a-z0-9.-]+(:[0-9]+)?/[a-z0-9./_-]+:[A-Za-z0-9._-]+@sha256:[0-9a-f]{64}$ ]] \
  || { echo "release-assets: IMAGE_REF must be name:tag@sha256:digest, got: $image_ref" >&2; exit 2; }

root="$(cd "$(dirname "$0")/.." && pwd)"
deploy="$root/deploy"
mkdir -p "$out"

# The reference compose builds obsync from source; the released one pulls
# the published image, pinned by digest.
awk -v image="$image_ref" '
  /^    build:$/ { skip = 1; next }
  skip && /^      / { next }
  { skip = 0 }
  /^    image: obsync:local$/ { print "    image: " image; replaced = 1; next }
  /docker compose up -d --build/ { sub(/ --build/, "") }
  { print }
  END { if (!replaced) { print "release-assets: obsync image line not found" > "/dev/stderr"; exit 1 } }
' "$deploy/compose.yaml" > "$out/compose.yaml"
if grep -qE '^\s+build:|obsync:local' "$out/compose.yaml"; then
  echo "release-assets: compose.yaml still builds from source" >&2
  exit 1
fi

for file in config.example.toml obsync init.sh backup.sh restore.sh; do
  cp "$deploy/$file" "$out/$file"
done
chmod 0755 "$out/obsync" "$out/init.sh" "$out/backup.sh" "$out/restore.sh"

(cd "$out" && sha256sum compose.yaml config.example.toml obsync init.sh backup.sh restore.sh > SHA256SUMS)
