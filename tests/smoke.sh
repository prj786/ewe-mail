#!/usr/bin/env bash
# The command-line contract (docs/PLAN.md §4.8): `--version` and `--status`
# print one JSON line and exit 0 (rule 5); neither opens a window or goes
# on the network.
#
#   tests/smoke.sh [path-to-binary]      default: src-tauri/target/release/ewe-mail-app
set -euo pipefail
cd "$(dirname "$0")/.."
bin="${1:-src-tauri/target/release/ewe-mail-app}"
[ -x "$bin" ] || { echo "no binary at $bin — build it with: npm run tauri build -- --no-bundle" >&2; exit 2; }
fail=0
ok()   { echo "ok    $1"; }
bad()  { echo "FAIL  $1"; fail=1; }
json() { python3 -I -c 'import json,sys; v=json.loads(sys.stdin.read()); print(eval(sys.argv[1]))' "$1"; }

out="$("$bin" --version)" && ok "--version exits 0" || bad "--version exits 0"
[ "$(printf '%s' "$out" | wc -l)" -eq 0 ] && ok "--version is one line" || bad "--version is one line"
[ "$(printf '%s' "$out" | json 'v["ok"] and v["name"] == "ewe-mail-app" and v["product"] == "ewe Mail" and bool(v["version"])')" = "True" ] \
  && ok "--version names the app" || bad "--version names the app: $out"

# --status in a sandbox: no accounts anywhere, no tools that answer
work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
out="$(env HOME="$work" XDG_CONFIG_HOME="$work/config" XDG_CACHE_HOME="$work/cache" EWE_REPO="$work/none" "$bin" --status)" \
  && ok "--status exits 0" || bad "--status exits 0"
[ "$(printf '%s' "$out" | json 'v["ok"] is True and isinstance(v["accounts"], list)')" = "True" ] \
  && ok "--status lists accounts" || bad "--status: $out"

out="$(env HOME="$work" XDG_CONFIG_HOME="$work/config" XDG_CACHE_HOME="$work/cache" EWE_REPO="$work/none" "$bin" --inbox)" \
  && ok "--inbox exits 0" || bad "--inbox exits 0"
[ "$(printf '%s' "$out" | json 'v["ok"] is True and v["accounts"] == [] and v["list"] == [] and v["unread"] == 0')" = "True" ] \
  && ok "--inbox with no accounts: empty, said in JSON" || bad "--inbox: $out"

[ "$fail" = 0 ] && echo "all good"
exit $fail
