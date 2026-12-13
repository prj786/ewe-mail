#!/usr/bin/env bash
# The backend end to end against the stand-ins (docs/PLAN.md §7): a loopback
# IMAP server, an SMTP sink and a fake Gmail API from tests/standin/, fake
# ewe-mail / ewe-auth / ewe-conf on a temp EWE_REPO, everything in a sandbox
# (HOME and the XDG dirs in a temp dir, a fake keyring, EWE_MAIL_INSECURE=1).
# Never the owner's mail, ewe.conf, keyring or Google account. The checks
# themselves are crates/mail-core/tests/e2e.rs, driven through the plain engine —
# no window.
#
#   tests/mail.sh            run it
#   KEEP=1 tests/mail.sh     keep the work dir for a look
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
work="$(mktemp -d)"
pids=()
cleanup() {
  for p in "${pids[@]:-}"; do [ -n "$p" ] && kill "$p" 2>/dev/null || true; done
  if [ "${KEEP:-0}" = 1 ]; then echo "work dir kept: $work"; else rm -rf "$work"; fi
}
trap cleanup EXIT

port() { python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }
wait_port() {
  for _ in $(seq 1 100); do
    python3 -I -c 'import socket,sys; s=socket.socket(); s.settimeout(0.2); s.connect(("127.0.0.1",int(sys.argv[1])))' "$1" 2>/dev/null && return 0
    sleep 0.1
  done
  echo "stand-in on port $1 did not come up" >&2; return 1
}

IMAP="$(port)"; IMAPCTL="$(port)"; SMTP="$(port)"; GMAIL="$(port)"
mkdir -p "$work/home" "$work/config" "$work/cache" "$work/data" "$work/run" "$work/sent"
chmod 700 "$work/run"
python3 -I tests/standin/imap.py "$IMAP" "$IMAPCTL" >"$work/imap.log" 2>&1 & pids+=($!)
python3 -I tests/standin/smtp.py "$SMTP" "$work/sent" >"$work/smtp.log" 2>&1 & pids+=($!)
python3 -I tests/standin/gmail.py "$GMAIL" >"$work/gmail.log" 2>&1 & pids+=($!)
wait_port "$IMAP"; wait_port "$IMAPCTL"; wait_port "$SMTP"; wait_port "$GMAIL"

# the fake keyring, in the CLI's format
printf '{"127.0.0.1\\ntester": "mail-pass"}' >"$work/keyring.json"

# cargo keeps its toolchain where it is; only the app's HOME moves
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export HOME="$work/home"
export XDG_CONFIG_HOME="$work/config" XDG_CACHE_HOME="$work/cache" XDG_DATA_HOME="$work/data" XDG_RUNTIME_DIR="$work/run"
export EWE_REPO="$root/tests/standin"
export EWE_MAIL_FAKE_KEYRING="$work/keyring.json" EWE_MAIL_INSECURE=1 EWE_MAIL_GMAIL_API="http://127.0.0.1:$GMAIL"
export EWE_STANDIN_IMAP_PORT="$IMAP" EWE_STANDIN_SMTP_PORT="$SMTP" EWE_STANDIN_IMAP_CTL="$IMAPCTL" EWE_STANDIN_SMTP_OUT="$work/sent"
export EWE_MAIL_POLL_SECS=1 EWE_MAIL_E2E=1

fail=0
echo "stand-ins: imap $IMAP (control $IMAPCTL), smtp $SMTP, gmail $GMAIL"
cargo test -p mail-core --test e2e -- --nocapture --test-threads=1 2>&1 | tee "$work/test.log" || fail=1

# `--inbox`, the Mail plugin's source, through the real binary when one is
# built (CI runs no release build): every account, rows, a count, one line
bin="$root/src-tauri/target/release/ewe-mail-app"
if [ -x "$bin" ]; then
  out="$("$bin" --inbox --limit 5 2>>"$work/test.log")"
  printf '%s\n' "$out" >>"$work/test.log"
  if printf '%s' "$out" | python3 -I -c '
import json, sys
v = json.loads(sys.stdin.read())
ids = sorted(a["id"] for a in v["accounts"])
assert v["ok"] is True, v
assert ids == ["google:me@gmail.example", "imap:tester@example.org"], ids
assert 0 < len(v["list"]) <= 5, v["list"]
assert all(r["account"] in ids and r["id"] and r["folder"] for r in v["list"]), v["list"]
assert v["unread"] >= 1, v["unread"]
assert [r["date"] for r in v["list"]] == sorted((r["date"] for r in v["list"]), reverse=True)
'; then echo "ok    --inbox: both accounts, newest rows first, a count"; else echo "FAIL  --inbox: $out"; fail=1; fi
else
  echo "skip  --inbox (no release build)"
fi

# the password and the token never show in any output, log or the cache
if grep -rqa "mail-pass" "$work/cache" "$work/test.log" "$work/smtp.log" "$work/imap.log" "$work/gmail.log" "$work/data" 2>/dev/null; then
  echo "FAIL  the password leaked into an output, a log or the cache"; fail=1
else
  echo "ok    the password is in no output, log or cache file"
fi
if grep -qa "fake-token" "$work/test.log"; then
  echo "FAIL  the token showed in the test output"; fail=1
else
  echo "ok    the token is in no output"
fi
[ -f "$work/cache/ewe-mail/mail.sqlite" ] && echo "ok    the cache lives under XDG_CACHE_HOME/ewe-mail" || { echo "FAIL  no cache file"; fail=1; }
# the settings went through the (fake) ewe-conf, not into any file of ours
grep -q '"remote_images": "always"' "$work/config/ewe/standin-conf.json" && echo "ok    settings went through ewe-conf" || { echo "FAIL  settings not in ewe-conf"; fail=1; }

[ "$fail" = 0 ] && echo "all good"
exit $fail
