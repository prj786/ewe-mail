#!/usr/bin/env bash
# Launch ewe-mail-next (or any binary) inside a headless cage compositor
# (nothing appears on the real screen), under its own session bus (single
# instance never reaches the live desktop), with a given theme, and
# screenshot it with grim. Prints the RSS/PSS of the app, then closes it.
# ewe Settings' scripts/shot.sh, for Mail: cage's output is made OUT_W×OUT_H
# first (default 1280×800: Mail's window is 1180×760).
#
#   HOME=<fixture> scripts/shot.sh <binary> <theme-dir|-> <out.png> [app args…]
#
# <theme-dir> is an XDG_CONFIG_HOME holding quickshell/theme-tokens.json
# (scripts/shots.sh makes them with ewe-theme build); `-` keeps the real one
# (read-only). Always give it a throwaway HOME: XDG_DATA_HOME, XDG_CACHE_HOME
# and XDG_STATE_HOME are put under it, so nothing of the person's is read or
# written. With --shot=<scene> the app runs on the demo's mail and reaches
# nothing at all. SHOT_WAIT (seconds, default 2) is how long the window gets
# to settle; ICED_BACKEND and EWE_APPS_TRACE pass through.
set -euo pipefail
bin=$1; theme=$2; out=$3; shift 3
[ -x "$bin" ] || { echo "no binary $bin" >&2; exit 1; }
here=$(dirname "$(realpath "$0")")
rt=$(mktemp -d "/tmp/ms.XXXXXX")   # short: a Wayland socket path is at most 108 bytes
chmod 700 "$rt"
cleanup() {
  for m in "$rt/doc" "$rt/gvfs"; do fusermount3 -uz "$m" 2>/dev/null || true; done
  rm -rf "$rt" 2>/dev/null || true
}
trap cleanup EXIT
cfg_env=()
if [ "$theme" != "-" ]; then cfg_env=(XDG_CONFIG_HOME="$theme"); fi

env -i HOME="$HOME" PATH="$PATH" XDG_RUNTIME_DIR="$rt" WLR_BACKENDS=headless WLR_RENDERER=pixman \
  WLR_LIBINPUT_NO_DEVICES=1 LANG="${LANG:-en_US.UTF-8}" TZ="${TZ:-Asia/Tbilisi}" "${cfg_env[@]}" \
  XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache" XDG_STATE_HOME="$HOME/.local/state" \
  SHOT_WAIT="${SHOT_WAIT:-2}" OUT="$out" SIZER="$here/output-size.py" OUT_W="${OUT_W:-1280}" OUT_H="${OUT_H:-800}" \
  ${ICED_BACKEND:+ICED_BACKEND="$ICED_BACKEND"} ${EWE_APPS_TRACE:+EWE_APPS_TRACE="$EWE_APPS_TRACE"} \
  dbus-run-session -- cage -- bash -c '
    python3 -I "$SIZER" "$OUT_W" "$OUT_H" > /dev/null
    "$0" "$@" > "$OUT.log" 2>&1 &
    app=$!
    sleep "$SHOT_WAIT"
    grim "$OUT" && echo "shot: $OUT"
    echo "memory (kB) of $(basename "$0"):"
    if [ -r /proc/$app/smaps_rollup ]; then
      rss=$(awk "/^Rss:/ {print \$2}" /proc/$app/smaps_rollup)
      pss=$(awk "/^Pss:/ {print \$2}" /proc/$app/smaps_rollup)
      printf "  pid %-7s rss %-9s pss %-9s\n" "$app" "$rss" "$pss"
    fi
    kill $app 2>/dev/null; wait $app 2>/dev/null || true
  ' "$bin" "$@"
