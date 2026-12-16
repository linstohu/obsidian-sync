#!/usr/bin/env bash
# Ask how this deployment is reached and write deploy/config.toml (and
# deploy/compose.override.yaml when port 8081 must be published).
# See docs/08-deployment-operations.md §4.2.
#
#   deploy/init.sh            # refuses when config.toml exists
#   deploy/init.sh --force    # moves an existing config.toml aside first
#
# Builds the obsync image first, then runs `obsync init` in a throwaway
# container as the current user, so the files belong to you.
set -euo pipefail

script_dir="$(cd "$(dirname "$0")" && pwd)"
compose=(docker compose -f "$script_dir/compose.yaml")
[ -f "$script_dir/compose.override.yaml" ] && compose+=(-f "$script_dir/compose.override.yaml")

# The image named in compose.yaml for the obsync service.
image="$("${compose[@]}" config --images | grep -m1 '^obsync' || true)"
[ -n "$image" ] || { echo "init.sh: no obsync image in compose.yaml" >&2; exit 1; }

echo "Building $image (the first build takes 5-15 minutes)..." >&2
"${compose[@]}" build obsync >&2

# This host's LAN address, offered as the default answer.
host_ip="$(hostname -I 2>/dev/null | awk '{print $1}' || true)"
if [ -z "$host_ip" ] && command -v ipconfig >/dev/null; then
  host_ip="$(ipconfig getifaddr en0 2>/dev/null || true)"   # macOS
fi

tty_flags=(-i)
[ -t 0 ] && [ -t 1 ] && tty_flags=(-it)

exec docker run --rm "${tty_flags[@]}" \
  --user "$(id -u):$(id -g)" \
  -v "$script_dir:/out" \
  "$image" init --dir /out ${host_ip:+--host-ip "$host_ip"} "$@"
