#!/usr/bin/env bash
# Every --shot scene of the app, in Ewe Dark and Ewe Light, into one folder —
# under the names of 0.1.0's reference shots (scripts/mock-shots.sh,
# scripts/scenes.md), so the two sets go side by side (side.py: the
# references as ref/, these as new/).
#
#   scripts/shots.sh <binary> <folder> [scene…]
#
# <folder> gets app-theme-<dark|light>/ (XDG_CONFIG_HOMEs with a
# quickshell/theme-tokens.json from ewe-theme build, from the ewe checkout
# beside this repo or EWE_DIR), new/ and a throwaway home/. A scene is laid
# out at 1180×760 (the window's size) inside cage's output, <scene>-w<W> at
# W×760; side.py crops to it. SHOTS_PARALLEL=N runs N cages at once.
set -euo pipefail
bin=$(realpath "$1"); dir=$(realpath -m "$2"); shift 2
here=$(dirname "$(realpath "$0")")
repo=$(realpath "$here/..")
scenes=("$@")
if [ ${#scenes[@]} -eq 0 ]; then
  # the rows of "## The scenes" (the table above it lists the mock's threads)
  mapfile -t scenes < <(sed -n '/^## The scenes/,$ s/^| `\([a-z0-9-]*\)` |.*/\1/p' "$here/scenes.md")
fi
ewe=${EWE_DIR:-}
if [ -z "$ewe" ]; then
  for d in "$repo/../ewe" "$repo/../../ewe"; do [ -x "$d/bin/ewe-theme" ] && { ewe=$(realpath "$d"); break; }; done
fi
mkdir -p "$dir/new" "$dir/home"
for v in dark light; do
  t="$dir/app-theme-$v"
  [ -f "$t/quickshell/theme-tokens.json" ] && continue
  [ -n "$ewe" ] || { echo "no ewe checkout for ewe-theme (EWE_DIR=…/ewe)" >&2; exit 1; }
  mkdir -p "$t/quickshell" "$t/ewe"
  printf '[desktop.theme]\nscheme = "ewe-%s"\n' "$v" > "$t/ewe/ewe.conf"
  env -i HOME="$dir/home" XDG_CONFIG_HOME="$t" PATH=/usr/bin:/bin LANG=C.UTF-8 python3 -I "$ewe/bin/ewe-theme" \
    build --conf "$t/ewe/ewe.conf" --json "$t/quickshell/theme-tokens.json" --css /dev/null >/dev/null
done
one() {
  local scene=$1 v=$2 w=1180 h=760
  if [[ "$scene" =~ -w([0-9]+)$ ]]; then w=${BASH_REMATCH[1]}; fi
  HOME="$dir/home" "$here/shot.sh" "$bin" "$dir/app-theme-$v" "$dir/new/$scene-$v.png" \
    --shot="$scene" --shot-width="$w" --shot-height="$h" >/dev/null
  echo "$scene-$v"
}
export -f one
export dir here bin
printf '%s\n' "${scenes[@]}" | while read -r s; do printf '%s dark\n%s light\n' "$s" "$s"; done \
  | xargs -P "${SHOTS_PARALLEL:-1}" -L 1 bash -c 'one "$0" "$1"'
