#!/bin/sh
set -eu

# Starter ISOLinear dynamic mcp_tool chip: disk-usage-analyzer
# Inspects mounted filesystem usage available inside the isolated Bubblewrap Holodeck
# and outputs deterministic JSON (no host credentials or network required).

targets="/ /tmp"
if [ -d /nix/store ]; then
  targets="$targets /nix/store"
fi

args_json="${ISOLINEAR_TOOL_ARGS:-}"
if [ -z "$args_json" ]; then
  args_json="{}"
fi
printf '{"tool":"disk_usage_analyzer","args":%s,"mounts":[' "$args_json"

first=1
for t in $targets; do
  line="$(df -Pk "$t" 2>/dev/null | tail -n 1 || true)"
  if [ -z "$line" ]; then
    continue
  fi
  set -- $line
  fs="${1:-unknown}"
  total_kb="${2:-0}"
  used_kb="${3:-0}"
  avail_kb="${4:-0}"
  pct_raw="${5:-0%}"
  pct="${pct_raw%%%}"
  mount_pt="${6:-$t}"

  case "$total_kb" in ''|*[!0-9]*) total_kb=0 ;; esac
  case "$used_kb" in ''|*[!0-9]*) used_kb=0 ;; esac
  case "$avail_kb" in ''|*[!0-9]*) avail_kb=0 ;; esac
  case "$pct" in ''|*[!0-9]*) pct=0 ;; esac

  if [ "$first" -eq 0 ]; then
    printf ','
  fi
  first=0
  printf '{"target":"%s","filesystem":"%s","mount":"%s","total_kb":%s,"used_kb":%s,"avail_kb":%s,"used_pct":%s}' \
    "$t" "$fs" "$mount_pt" "$total_kb" "$used_kb" "$avail_kb" "$pct"
done

printf ']}\n'
