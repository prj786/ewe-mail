#!/usr/bin/env bash
# How fast a build of ewe Mail paints its window, and how much memory it holds
# once it has. Works for 0.1's Tauri app (the tag `tauri-final`) and the libewe
# one (target/release/ewe-mail-app): it only looks at the screen and at /proc.
# ewe Settings' scripts/measure.sh, with ewe Mail's back end fenced off.
#
#   scripts/measure.sh <binary> <xdg-config-dir> [app args…]
#
# <xdg-config-dir> is an XDG_CONFIG_HOME holding quickshell/theme-tokens.json
# (scripts/shots.sh makes app-theme-dark/). It is COPIED into the fixture home
# and never written; when it has no ewe/ewe.conf the copy gets one naming the
# tokens' scheme, so the Tauri app (`ewe-theme show`) wears the same theme.
#
# Every run is the app launched in a headless cage (nothing on the screen)
# under its own session bus (one instance never reaches the desktop's ewe
# Mail), with `env -i` and a throwaway home: HOME=$PERF_HOME, the XDG dirs
# inside it, a fresh short XDG_RUNTIME_DIR, no HYPRLAND_INSTANCE_SIGNATURE.
# Nothing the app runs can reach the person's mail or this computer:
#   - stand-ins first on PATH print "refused in a measurement run" and exit 1:
#     secret-tool xdg-open ewe-sync notify-send curl pkexec sudo qs hyprctl
#     (no keyring read, no browser, no account change);
#   - ewe Mail finds the ewe tools in ~/.config/quickshell/../../bin (= the
#     fixture's bin/) before /usr/bin and runs them through python3: the
#     fixture's bin/ has Python stand-ins — ewe-auth says signed out,
#     ewe-mail lists no account, ewe-conf passes `get` to the real one (the
#     fixture's ewe.conf), ewe-theme passes `show`; every other verb is refused.
# So both builds open on "No mail accounts yet" with no server to reach, which
# makes their numbers comparable. With `--shot=<scene>` the libewe build runs on
# its demo's mail instead (no tool at all): `--shot=heavy` opens a heavy HTML
# newsletter, and its trace marks (EWE_APPS_TRACE=1: list, body-first,
# body-done) are read from its log.
#
# What a run measures, in ms from the moment the binary is started:
#   first    the first frame that is not one flat colour (something drawn);
#   painted  the first frame that already looks like the settled window: it
#            differs from the frame at +PERF_SETTLE s in at most 2 % of its
#            pixels;
#   marks    the app's own trace marks, when it prints them;
# and at +PERF_SETTLE s the RSS and PSS (kB, /proc/<pid>/smaps_rollup) of the
# app and every process under it (WebKitWebProcess, WebKitNetworkProcess…).
#
# Env: PERF_RUNS (default 5) measured runs after PERF_WARMUP (default 1)
# unmeasured ones; PERF_HOME (default: a new temp dir, printed); PERF_SETTLE
# (default 5) seconds; PERF_KEEP=<dir> keeps each run's log and frames.
set -euo pipefail
[ $# -ge 2 ] || { echo "usage: $0 <binary> <xdg-config-dir> [app args…]" >&2; exit 1; }
bin=$(command -v "$1" || true); cfg_src=$2; shift 2
[ -n "$bin" ] && [ -x "$bin" ] || { echo "no binary $1" >&2; exit 1; }
[ -d "$cfg_src" ] || { echo "no config dir $cfg_src" >&2; exit 1; }
runs=${PERF_RUNS:-5}
warmup=${PERF_WARMUP:-1}
settle=${PERF_SETTLE:-5}
pages=""
page_secs=2
home=${PERF_HOME:-}
if [ -z "$home" ]; then home=$(mktemp -d /tmp/perf-home.XXXXXX); echo "fixture home: $home" >&2; fi
mkdir -p "$home"
home=$(realpath "$home")
keep=${PERF_KEEP:-}
[ -z "$keep" ] || { mkdir -p "$keep"; keep=$(realpath "$keep"); }

# ── the fixture home ──
mkdir -p "$home/.local/share" "$home/.cache" "$home/.local/state" "$home/bin"
cfg="$home/.config"
rm -rf "$cfg"
cp -a "$(realpath "$cfg_src")" "$cfg"
mkdir -p "$cfg/quickshell"   # ewe_tool's $HOME/.config/quickshell/../../bin needs it to exist
if [ ! -e "$cfg/ewe/ewe.conf" ] && [ -f "$cfg/quickshell/theme-tokens.json" ]; then
  slug=$(python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))["input"]["scheme_slug"])' \
    "$cfg/quickshell/theme-tokens.json" 2>/dev/null || true)
  if [ -n "$slug" ]; then
    mkdir -p "$cfg/ewe"
    printf '[desktop.theme]\nscheme = "%s"\n' "$slug" > "$cfg/ewe/ewe.conf"
  fi
fi
shims="$home/.measure-shims"
mkdir -p "$shims"
for t in secret-tool xdg-open ewe-sync notify-send curl pkexec sudo qs hyprctl; do
  printf '#!/bin/sh\necho "%s: refused in a measurement run" >&2\nexit 1\n' "$t" > "$shims/$t"
  chmod +x "$shims/$t"
done
# the ewe tools ewe Mail looks up in ~/bin first (run as `python3 <tool>`)
for t in ewe-auth ewe-mail ewe-conf ewe-theme; do
  cat > "$home/bin/$t" <<PY
#!/usr/bin/env python3
import json, os, sys
tool, args = "$t", sys.argv[1:]
if tool == "ewe-auth" and args[:1] == ["status"]:
    print(json.dumps({"ok": True, "configured": False, "signed_in": False, "mail": "none", "scopes": []}))
    sys.exit(0)
if tool == "ewe-mail" and args[:1] == ["accounts"]:
    print(json.dumps({"ok": True, "accounts": []}))
    sys.exit(0)
ok = (tool == "ewe-theme" and args[:1] == ["show"]) or (tool == "ewe-conf" and args[:1] == ["get"])
if not ok:
    print(f"{tool} {' '.join(args)}: refused in a measurement run", file=sys.stderr)
    sys.exit(1)
real = "/usr/bin/" + tool
os.execv(sys.executable, [sys.executable, "-I", real, *args])
PY
  chmod +x "$home/bin/$t"
done

# ── one run: launch, grab frames until +settle, read memory, open the pages,
#    read memory again, close (runs inside cage; $FRAMES is a tmpfs dir) ──
driver='
set -u
mkdir -p "$FRAMES"
start=${EPOCHREALTIME/./}
"$0" "$@" > "$FRAMES/app.log" 2>&1 &
app=$!
end=$((start + SETTLE * 1000000))
i=0
while :; do
  ts=${EPOCHREALTIME/./}
  grim -t ppm "$FRAMES/$i.ppm" 2>/dev/null || rm -f "$FRAMES/$i.ppm"
  te=${EPOCHREALTIME/./}
  [ -e "$FRAMES/$i.ppm" ] && echo "$i $((ts - start)) $((te - start))" >> "$FRAMES/index"
  [ "$te" -ge "$end" ] && break
  i=$((i + 1))
done
descendants() { for c in $(pgrep -P "$1"); do echo "$c"; descendants "$c"; done; }
memory() {
  for p in $app $(descendants $app); do
    [ -r /proc/$p/smaps_rollup ] || continue
    rss=$(awk "/^Rss:/ {print \$2}" /proc/$p/smaps_rollup)
    pss=$(awk "/^Pss:/ {print \$2}" /proc/$p/smaps_rollup)
    name=$(tr "\0" " " < /proc/$p/cmdline | cut -c1-90)
    printf "%s\t%s\t%s\t%s\t%s\n" "$p" "$(cat /proc/$p/comm)" "$rss" "$pss" "$name" >> "$FRAMES/$1"
  done
}
memory memory
if [ -n "$PAGES" ]; then
  for pg in $PAGES; do
    "$0" --page "$pg" > /dev/null 2>&1 &
    second=$!
    sleep "$PAGE_SECS"
    kill $second 2>/dev/null || true
    grim -t ppm "$FRAMES/page-$pg.ppm" 2>/dev/null || true
  done
  sleep 2
  memory memory-pages
fi
kids=$(descendants $app)
kill $app 2>/dev/null
for _ in 1 2 3 4 5 6 7 8 9 10; do kill -0 $app 2>/dev/null || break; sleep 0.2; done
kill -9 $app 2>/dev/null
wait $app 2>/dev/null
for k in $kids; do kill $k 2>/dev/null; done
true
'

# reads a run's frames: prints one JSON line {first, painted, grab, frames, memory, memory_pages}
cat > "$home/.measure-analyse.py" <<'PY'
import glob, json, os, shutil, sys
from PIL import Image, ImageChops
d, keep, tag = sys.argv[1], sys.argv[2], sys.argv[3]
frames = [(int(i), int(ts) / 1000, int(te) / 1000) for i, ts, te in (l.split() for l in open(os.path.join(d, "index")))]
load = lambda i: Image.open(os.path.join(d, f"{i}.ppm")).convert("RGB")
def changed(a, b):
    diff = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v else 0)
    return diff.histogram()[255] / (a.width * a.height)
last = frames[-1]
settled = load(last[0])
first = painted = None
for i, ts, te in frames:
    im = load(i)
    if first is None:
        lo, hi = zip(*im.getextrema())
        if lo != hi:
            first = (i, te)
    if first is not None and changed(im, settled) <= 0.02:
        painted = (i, te)
        break
grabs = sorted(te - ts for _, ts, te in frames)
def mem(name):
    out = []
    p = os.path.join(d, name)
    if os.path.exists(p):
        for l in open(p):
            pid, comm, rss, pss, cmd = l.rstrip("\n").split("\t")
            out.append({"pid": int(pid), "comm": comm, "rss": int(rss), "pss": int(pss), "cmd": cmd})
    return out
if keep:
    for name, f in (("first", first), ("painted", painted), ("settled", (last[0], last[2]))):
        if f:
            load(f[0]).save(os.path.join(keep, f"{tag}-{name}.png"))
    for p in sorted(glob.glob(os.path.join(d, "page-*.ppm"))):
        Image.open(p).convert("RGB").save(os.path.join(keep, f"{tag}-{os.path.basename(p)[:-4]}.png"))
    shutil.copy(os.path.join(d, "app.log"), os.path.join(keep, f"{tag}-app.log"))
marks = {}
for l in open(os.path.join(d, "app.log"), errors="replace"):
    try:
        m = json.loads(l)
    except ValueError:
        continue
    if isinstance(m, dict) and "mark" in m:
        marks.setdefault(m["mark"], m["ms"])
print(json.dumps({"marks": marks, "first": round(first[1]) if first else None,
                  "painted": round(painted[1]) if painted else None,
                  "settled_at": round(last[2]), "frames": len(frames),
                  "grab": round(grabs[len(grabs) // 2]), "memory": mem("memory"),
                  "memory_pages": mem("memory-pages")}))
PY
# prints a run (one JSON line of the results file), or with --medians all of them
cat > "$home/.measure-report.py" <<'PY'
import json, statistics, sys
mb = lambda kb: f"{kb / 1024:.1f} MB"
tot = lambda m, k: sum(p[k] for p in m)
def per_comm(mem):
    out = {}
    for p in mem:
        o = out.setdefault(p["comm"], {"rss": 0, "pss": 0, "n": 0})
        o["rss"] += p["rss"]; o["pss"] += p["pss"]; o["n"] += 1
    return out
if sys.argv[1] != "--medians":
    r = json.loads(sys.argv[1]); d = r["data"]
    if "error" in d:
        print(f"{r['run']:8} {d['error']}"); sys.exit()
    m, mp = d["memory"], d.get("memory_pages") or []
    print(f"{r['run']:8} first {d['first']} ms  painted {d['painted']} ms  "
          f"pss {mb(tot(m, 'pss'))}  rss {mb(tot(m, 'rss'))}"
          + (f"  after the pages: pss {mb(tot(mp, 'pss'))}  rss {mb(tot(mp, 'rss'))}" if mp else "")
          + (f"  marks {d.get('marks')}" if d.get("marks") else "")
          + f"  ({d['frames']} frames, a grab {d['grab']} ms)")
    for p in m:
        print(f"           pid {p['pid']:<8} {p['comm']:<16} rss {p['rss']:>8} kB  pss {p['pss']:>8} kB  {p['cmd'][:70]}")
    sys.exit()
rows = [json.loads(l) for l in open(sys.argv[2])]
rows = [r["data"] for r in rows if r["run"].startswith("run") and "error" not in r["data"]]
if not rows:
    print("no measured run"); sys.exit(1)
med = lambda xs: statistics.median(xs) if xs else None
first = [r["first"] for r in rows if r["first"] is not None]
painted = [r["painted"] for r in rows if r["painted"] is not None]
print(f"\n{len(rows)} runs of {sys.argv[3]}")
print(f"  first   {first} -> median {med(first)} ms")
print(f"  painted {painted} -> median {med(painted)} ms")
print(f"  total   pss median {mb(med([tot(r['memory'], 'pss') for r in rows]))}, "
      f"rss median {mb(med([tot(r['memory'], 'rss') for r in rows]))}")
pg = [r["memory_pages"] for r in rows if r.get("memory_pages")]
if pg:
    ps = sorted(tot(m, "pss") for m in pg)
    print(f"  after every page: pss median {mb(med(ps))} ({mb(ps[0])}–{mb(ps[-1])}), "
          f"rss median {mb(med([tot(m, 'rss') for m in pg]))}")
comms = {}
for r in rows:
    for c, v in per_comm(r["memory"]).items():
        comms.setdefault(c, []).append(v)
for c, vs in comms.items():
    print(f"    {c:<16} in {len(vs)}/{len(rows)} runs: pss median {mb(med([v['pss'] for v in vs]))}, "
          f"rss median {mb(med([v['rss'] for v in vs]))}")
print(f"  a grab  median {med([r['grab'] for r in rows])} ms (the marks' resolution)")
names = sorted({k for r in rows for k in (r.get("marks") or {})})
for k in names:
    vs = [r["marks"][k] for r in rows if k in (r.get("marks") or {})]
    print(f"  mark {k:<12} {[round(v) for v in vs]} -> median {round(med(vs))} ms")
PY

results="$home/.measure-results.jsonl"; : > "$results"
total=$((warmup + runs))
for n in $(seq 1 "$total"); do
  rt=$(mktemp -d /tmp/pm.XXXXXX); chmod 700 "$rt"
  if [ "$n" -le "$warmup" ]; then tag="warmup$n"; else tag="run$((n - warmup))"; fi
  env -i HOME="$home" PATH="$shims${PERF_STUBS:+:$PERF_STUBS}:/usr/bin:/bin" LANG="${LANG:-C.UTF-8}" \
    XDG_RUNTIME_DIR="$rt" XDG_CONFIG_HOME="$cfg" XDG_DATA_HOME="$home/.local/share" \
    XDG_CACHE_HOME="$home/.cache" XDG_STATE_HOME="$home/.local/state" ${EWE_APPS_TRACE:+EWE_APPS_TRACE="$EWE_APPS_TRACE"} TZ=Asia/Tbilisi \
    WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
    FRAMES="$rt/frames" SETTLE="$settle" PAGES="$pages" PAGE_SECS="$page_secs" \
    dbus-run-session -- cage -- bash -c "$driver" "$bin" "$@" > "$rt/cage.log" 2>&1 || true
  if [ -s "$rt/frames/index" ]; then
    line=$(python3 -I "$home/.measure-analyse.py" "$rt/frames" "$keep" "$tag")
  else
    line='{"error": "no frames"}'
    [ -z "$keep" ] || cp "$rt/cage.log" "$keep/$tag-cage.log"
  fi
  # the document portal and gvfs mount fuse dirs inside the run's runtime dir
  for m in "$rt/doc" "$rt/gvfs"; do fusermount3 -uz "$m" 2>/dev/null || true; done
  rm -rf "$rt"
  echo "{\"run\": \"$tag\", \"data\": $line}" >> "$results"
  python3 -I "$home/.measure-report.py" "$(tail -1 "$results")"
done

# ── the medians of the measured runs ──
python3 -I "$home/.measure-report.py" --medians "$results" "$bin"
echo "every run: $results" >&2
