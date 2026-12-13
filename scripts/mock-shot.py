#!/usr/bin/env python3
# Screenshot ewe Mail's dev mock (index.html?mock=1, src/lib/devmock.js) the
# way the Tauri window shows it: a GTK 3 window with one WebKitGTK view, inside
# a headless compositor, grabbed with grim. Run it INSIDE cage
# (scripts/mock-shots.sh does):
#
#   WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
#     dbus-run-session -- cage -- python3 -I scripts/mock-shot.py --jobs FILE
#
# Jobs: one JSON object per line —
#   {"url": …, "out": …, "width": 1180, "height": 760, "wait": 0.5,
#    "pre": ["code", …], "js": ["code", …], "step": 0.6, "hover": "code",
#    "expect": "code", "retry": ["code", …], "version": "0.1.0-beta"}
# Every job is a fresh load of the page in the same window (the mock keeps no
# state outside the page; local storage is the ephemeral session's and the
# mock clears its drafts on every load unless the URL says `keepdrafts`).
#
# ewe Settings' shooter (ewe-settings, tag tauri-final), adapted to Mail:
#   * the output is made big enough first: cage's headless output is
#     1280×720 and Mail's window is 1180×760, so the shooter sets a custom
#     mode on it through wlr-output-management (by hand, on the Wayland wire:
#     no wlr-randr or pywayland here);
#   * before the page's own scripts run (a user script at document start):
#     the clock is pinned and frozen — 2026-12-13 10:30:00, TZ=Asia/Tbilisi
#     from mock-shots.sh — so "14 min", "Yesterday" and every date in the
#     list come out the same on every run (a ticking clock read "13 min": the
#     page reads now before the mock does); the mock's
#     window.__EWE_MAIL_MOCK__ assignment is trapped and its invoke wrapped, so
#     a scene can change any answer before boot() reads it (`pre`); the
#     helpers below (window.__shot) are defined; window.__TAURI_INTERNALS__
#     answers only `plugin:app|version` (the rail's version line, as the
#     released app shows it), set once the mock is installed so main.js still
#     takes the mock path;
#   * a hover is a real pointer: a wlr virtual pointer moved over the point
#     (`hover`: an expression giving "x,y" in the page), so CSS :hover is the
#     page's own; it is parked outside the page after the shot;
#   * no network: the web context's proxy is a dead local port (127.0.0.1:9)
#     with localhost and 127.0.0.1 left direct, a content filter blocks every
#     http(s)/ws(s) load that is not 127.0.0.1/localhost, and navigations
#     anywhere else are refused. The mock's remote pictures
#     (img.woolweekly.example, cdn.airways.example) are never fetched: they
#     show broken in the "pictures shown" scene. Every refused request is
#     logged ("refused: …").
#
# A shot is taken when the page is ready and has stopped changing:
#   1. the load finished, .ewe-appwin is there, the theme reply has been
#      applied (<html data-variant>), Geist and the Lucide icon font are
#      loaded and the page's `load` event has run;
#   2. `wait` more seconds;
#   3. each `js` snippet runs, `step` seconds apart; a Promise is awaited and a
#      snippet that throws fails the shot (it would show something else);
#   4. `hover`, when given: the pointer goes there;
#   5. `expect` (a JS expression) is true — the page is in the state the shot
#      is of; a state that never comes within 10 s fails the shot. `retry`
#      snippets run once a second while it is false;
#   6. every image in the page and in its mail frames has loaded (or failed);
#   7. grim grabs the output every 0.25 s until it has not changed for
#      --still-for seconds (default 2; "changed" = 0.05 % of the pixels or
#      more), at most --settle seconds (12); the last grab is saved if
#      `expect` is still true after it.
# The window fills cage's output; the web view sits at its top left at the
# job's size and the shot is cropped to it, so the page lays itself out for a
# window that size (1180×760, or a narrow 900/700/560).
# Prints one JSON line per shot: {"out", "ok", "ms", "settled", "width",
# "height"}, or {"out", "ok": false, "error"} and no file. MOCK_SHOT_DEBUG=1
# logs every change it waited out.
import argparse
import io
import json
import os
import socket
import struct
import subprocess
import sys
import time

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gtk, WebKit2  # noqa: E402

from PIL import Image, ImageChops  # noqa: E402

DEBUG = bool(os.environ.get("MOCK_SHOT_DEBUG"))
WIDTH, HEIGHT = 1180, 760  # the Tauri window's inner size
# 2026-12-13 10:30 in Asia/Tbilisi (UTC+4)
CLOCK_MS = 1797143400000
# what the page may load: the Vite server, and nothing that leaves the machine
LOCAL = ("http://127.0.0.1:", "http://localhost:", "about:", "data:", "blob:")
FILTER_RULES = [
    {"trigger": {"url-filter": "^https?://"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^wss?://"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^ftp://"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://127\\.0\\.0\\.1[:/]"}, "action": {"type": "ignore-previous-rules"}},
    {"trigger": {"url-filter": "^https?://localhost[:/]"}, "action": {"type": "ignore-previous-rules"}},
]

# ── before the page's own scripts: the clock, the back end's wrapper, helpers ──
PRELUDE_JS = r"""
(() => {
  // frozen, not ticking: the page reads `now` when state.svelte.js loads and
  // the mock a few ms later, so a ticking clock made "14 min" read "13 min"
  const D = Date, base = @CLOCK@;
  const now = () => base;
  class Pinned extends D {
    constructor(...a) { if (a.length) super(...a); else super(now()); }
    static now() { return now(); }
  }
  Pinned.UTC = D.UTC; Pinned.parse = D.parse;
  window.Date = Pinned;

  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const HANG = { hang: true };
  const hooks = [];
  let mock;
  // devmock.js assigns window.__EWE_MAIL_MOCK__ while main.js loads, before
  // App mounts and boot() asks anything: its invoke is wrapped right there
  Object.defineProperty(window, "__EWE_MAIL_MOCK__", {
    configurable: true,
    get: () => mock,
    set(v) {
      mock = v;
      if (!v || typeof v.invoke !== "function" || v.__shotWrapped) return;
      const inner = v.invoke;
      v.__shotWrapped = true;
      v.invoke = (cmd, args = {}) => {
        let next = inner;
        for (const h of hooks) { const n = next; next = (c, a) => h(c, a, n); }
        return Promise.resolve().then(() => next(cmd, args));
      };
      // the rail's version line (@tauri-apps/api/app getVersion): set after
      // main.js chose the mock, answers nothing else
      if (!window.__TAURI_INTERNALS__) {
        window.__TAURI_INTERNALS__ = {
          invoke: (c) => (c === "plugin:app|version" ? Promise.resolve(@VERSION@) : Promise.reject(new Error("not in Tauri: " + c)))
        };
      }
    }
  });

  const state = () => window.__EWE_MAIL_MOCK__?.state || null;
  const until = async (fn, ms, what) => {
    const end = performance.now() + ms;
    while (!fn()) {
      if (performance.now() > end) throw new Error("timed out waiting for " + what);
      await sleep(30);
    }
  };
  const S = {
    HANG,
    sleep,
    base,
    // ── the back end, changed for one scene ──
    // answer(cmd, fn): fn(args) answers the command — a value, a Promise,
    // __shot.HANG (never) or undefined (the mock answers)
    answer(cmd, fn) {
      hooks.push((c, a, next) => {
        if (c !== cmd) return next(c, a);
        const r = fn(a || {});
        if (r === HANG) return new Promise(() => {});
        return r === undefined ? next(c, a) : r;
      });
      return true;
    },
    // wrap(cmd, fn): the mock answers, fn(answer, args) changes it
    wrap(cmd, fn) {
      hooks.push((c, a, next) => (c === cmd ? Promise.resolve(next(c, a)).then((r) => fn(r, a || {})) : next(c, a)));
      return true;
    },
    // the command fails the way the backend's errors do
    fail: (msg) => Promise.reject(new Error(msg)),
    // one account changed in both answers the page reads accounts from
    account(id, patch) {
      const f = (r) => ({ ...r, accounts: r.accounts.map((x) => (x.id === id ? { ...x, ...patch } : x)) });
      S.wrap("accounts", f);
      S.wrap("refresh_accounts", f);
      return true;
    },
    // unsent drafts in local storage (src/lib/drafts.js; the URL needs keepdrafts)
    drafts(list) {
      localStorage.setItem("ewe-mail.drafts", JSON.stringify(list));
      return true;
    },
    // ── the page's own state (src/lib/state.svelte.js) ──
    get state() { return state(); },
    get app() { return state()?.app || null; },
    // booted, the list read and nothing being read
    idle() {
      const a = S.app;
      return !!a && a.boot === "ready" && a.listReady && !a.listBusy && !a.moreBusy && !a.open?.loading && !document.querySelector(".rail__loading");
    },
    async ready() {
      await until(() => S.idle(), 10000, "the list");
      return state();
    },
    row(thread) { return S.app?.rows.find((r) => r.thread === thread) || null; },
    // open the conversation with that thread id the way a click on its row does
    async open(thread, wait = true) {
      const m = await S.ready();
      const r = S.row(thread);
      if (!r) throw new Error("no row for " + thread);
      const p = m.openRow(r);
      if (wait) {
        await p;
        await sleep(450); // mark read → the mock's change events → the list and thread read again
        await until(() => S.idle() && S.app.open && !S.app.open.loading, 5000, "the thread");
      }
      return true;
    },
    async folder(account, id) {
      const m = await S.ready();
      m.selectFolder(account, id);
      await sleep(60);
      await until(() => S.idle(), 5000, "the folder");
      return true;
    },
    async query(q) {
      const m = await S.ready();
      m.setQuery(q);
      await sleep(350); // setQuery waits 250 ms for more letters
      await until(() => S.idle(), 5000, "the search");
      return true;
    },
    // reply | replyAll | forward on the newest message of the open thread
    async reply(thread, mode) {
      await S.open(thread);
      const msgs = S.app.open.messages;
      state().replyTo(msgs[msgs.length - 1], mode);
      return true;
    },
    async expand(i) {
      state().toggleExpanded(S.app.open.messages[i]);
      return true;
    },
    async archive(thread) {
      const m = await S.ready();
      const r = S.row(thread);
      if (!r) throw new Error("no row for " + thread);
      await m.archiveRow(r);
      return true;
    },
    async compose(fields = {}) {
      const m = await S.ready();
      m.startCompose(fields);
      return true;
    },
    // ── the DOM ──
    el(sel, i = 0) { return typeof sel === "string" ? document.querySelectorAll(sel)[i] || null : sel; },
    click(sel, i = 0) {
      const e = S.el(sel, i);
      if (!e) throw new Error("nothing at " + sel);
      e.click();
      return true;
    },
    clickText(sel, re) {
      const e = [...document.querySelectorAll(sel)].find((x) => re.test(x.textContent.trim()));
      if (!e) throw new Error(`no ${sel} matching ${re}`);
      e.click();
      return true;
    },
    has(sel, re) { return [...document.querySelectorAll(sel)].some((e) => !re || re.test(e.textContent)); },
    count(sel) { return document.querySelectorAll(sel).length; },
    // set a field the way typing does (Svelte hears `input`)
    type(sel, text) {
      const e = S.el(sel);
      if (!e) throw new Error("nothing at " + sel);
      e.focus();
      e.value = text;
      e.dispatchEvent(new Event("input", { bubbles: true }));
      return true;
    },
    scrollEnd(sel) {
      const e = S.el(sel);
      if (!e) throw new Error("nothing at " + sel);
      e.scrollTop = e.scrollHeight;
      return true;
    },
    // wholly inside the window and inside every box that scrolls around it
    inView(sel, i = 0) {
      const e = S.el(sel, i);
      if (!e) return false;
      const r = e.getBoundingClientRect();
      if (r.top < 0 || r.bottom > innerHeight || r.left < 0 || r.right > innerWidth) return false;
      for (let p = e.parentElement; p; p = p.parentElement) {
        const q = p.getBoundingClientRect();
        if (p.scrollHeight > p.clientHeight + 1 && (r.top < q.top - 1 || r.bottom > q.bottom + 1)) return false;
      }
      return true;
    },
    // the middle of an element, for `hover`
    center(sel, i = 0) {
      const e = S.el(sel, i);
      if (!e) throw new Error("nothing at " + sel);
      const r = e.getBoundingClientRect();
      return `${Math.round(r.left + r.width / 2)},${Math.round(r.top + r.height / 2)}`;
    },
    hovered(sel, i = 0) { return !!S.el(sel, i)?.matches(":hover"); },
  };
  window.__shot = S;
})();
"""

READY_JS = r"""
(() => {
  const f = document.fonts;
  if (!window.__shotKick) {
    window.__shotKick = 1;
    // ask for every face the page uses, so "loaded" means they are in
    for (const s of ['400 13px Geist', '500 13px Geist', '600 13px Geist', '600 20px Geist', '400 12px "Geist Mono"', '16px lucide'])
      f.load(s).catch(() => {});
  }
  const nav = performance.getEntriesByType('navigation')[0];
  return !!document.querySelector('.ewe-appwin') && !!document.documentElement.dataset.variant
    && f.status === 'loaded' && f.check('400 13px Geist') && f.check('16px lucide')
    && document.readyState === 'complete' && !!nav && nav.loadEventEnd > 0;
})()
"""
# the page's pictures and the pictures of its mail frames (same origin)
IMAGES_JS = r"""
(() => {
  const docs = [document];
  for (const f of document.querySelectorAll('iframe')) {
    try { if (f.contentDocument) docs.push(f.contentDocument); } catch (e) {}
  }
  return docs.every((d) => d.readyState === 'complete' && [...d.images].every((i) => i.complete));
})()
"""


# ── a bare Wayland client: the wire protocol by hand ──────────────────────────
def _u32(v):
    return struct.pack("<I", v & 0xFFFFFFFF)


def _i32(v):
    return struct.pack("<i", v)


def _str(s):
    b = s.encode() + b"\0"
    return _u32(len(b)) + b + b"\0" * (-len(b) % 4)


def _parse_str(body, off):
    n = struct.unpack_from("<I", body, off)[0]
    s = body[off + 4:off + 4 + n - 1].decode(errors="replace")
    return s, off + 4 + n + (-n % 4)


class Wayland:
    """Just enough of a client for two wlroots protocols cage offers."""

    def __init__(self):
        disp = os.environ.get("WAYLAND_DISPLAY") or "wayland-0"
        path = disp if disp.startswith("/") else os.path.join(os.environ["XDG_RUNTIME_DIR"], disp)
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(path)
        self.last = 1
        self.buf = b""
        self.listeners = {}
        self.globals = {}
        self.registry = self.new(self._on_registry)
        self.send(1, 1, _u32(self.registry))  # wl_display.get_registry
        self.roundtrip()

    def new(self, listener=None):
        self.last += 1
        if listener:
            self.listeners[self.last] = listener
        return self.last

    def send(self, obj, op, args=b""):
        self.sock.sendall(struct.pack("<II", obj, (8 + len(args)) << 16 | op) + args)

    def read(self):
        data = self.sock.recv(65536)
        if not data:
            raise RuntimeError("the compositor closed the connection")
        self.buf += data
        while len(self.buf) >= 8:
            obj, so = struct.unpack_from("<II", self.buf)
            size, op = so >> 16, so & 0xFFFF
            if len(self.buf) < size:
                break
            body, self.buf = self.buf[8:size], self.buf[size:]
            if obj == 1 and op == 0:  # wl_display.error
                o, code = struct.unpack_from("<II", body)
                raise RuntimeError(f"wayland error on object {o}: {code} {_parse_str(body, 8)[0]}")
            fn = self.listeners.get(obj)
            if fn:
                fn(op, body)

    def roundtrip(self):
        done = []
        cb = self.new(lambda op, body: done.append(1))
        self.send(1, 0, _u32(cb))  # wl_display.sync
        while not done:
            self.read()

    def _on_registry(self, op, body):
        if op == 0:  # global(name, interface, version)
            name = struct.unpack_from("<I", body)[0]
            iface, off = _parse_str(body, 4)
            self.globals[iface] = (name, struct.unpack_from("<I", body, off)[0])

    def bind(self, iface, version, listener=None):
        if iface not in self.globals:
            raise RuntimeError(f"the compositor has no {iface}")
        name, have = self.globals[iface]
        oid = self.new(listener)
        self.send(self.registry, 0, _u32(name) + _str(iface) + _u32(min(version, have)) + _u32(oid))
        return oid

    def close(self):
        self.sock.close()


def set_output_size(w, h):
    """cage's headless output is 1280×720: a custom mode on it
    (zwlr_output_manager_v1, version 1). True when it was applied."""
    wl = Wayland()
    heads, got = [], {}

    def on_manager(op, body):
        if op == 0:  # head(new_id)
            heads.append(struct.unpack_from("<I", body)[0])
        elif op == 1:  # done(serial)
            got["serial"] = struct.unpack_from("<I", body)[0]

    mgr = wl.bind("zwlr_output_manager_v1", 1, on_manager)
    while "serial" not in got:
        wl.read()
    if not heads:
        raise RuntimeError("cage lists no output")
    cfg = wl.new(lambda op, body: got.setdefault("result", op))  # succeeded | failed | cancelled
    wl.send(mgr, 0, _u32(cfg) + _u32(got["serial"]))  # create_configuration
    head = wl.new()
    wl.send(cfg, 0, _u32(head) + _u32(heads[0]))  # enable_head
    wl.send(head, 1, _i32(w) + _i32(h) + _i32(0))  # set_custom_mode
    wl.send(cfg, 2)  # apply
    while "result" not in got:
        wl.read()
    wl.close()
    return got["result"] == 0


class Pointer:
    """A wlr virtual pointer: real motion for the page, so :hover is its own."""

    def __init__(self, out_w, out_h):
        self.wl = Wayland()
        self.w, self.h = out_w, out_h
        mgr = self.wl.bind("zwlr_virtual_pointer_manager_v1", 1)
        self.ptr = self.wl.new()
        self.wl.send(mgr, 0, _u32(0) + _u32(self.ptr))  # create_virtual_pointer(seat: default)
        self.wl.roundtrip()

    def move(self, x, y):
        t = int(time.monotonic() * 1000)
        x = max(0, min(self.w - 1, int(x)))
        y = max(0, min(self.h - 1, int(y)))
        self.wl.send(self.ptr, 1, _u32(t) + _u32(x) + _u32(y) + _u32(self.w) + _u32(self.h))  # motion_absolute
        self.wl.send(self.ptr, 4)  # frame
        self.wl.roundtrip()

    def park(self):
        """outside the web view (the window is bigger than any job)"""
        self.move(self.w - 1, self.h - 1)


# ── the screen ───────────────────────────────────────────────────────────────
def grab():
    """The whole output as a PIL image (grim → PPM on stdout)."""
    out = subprocess.run(["grim", "-t", "ppm", "-"], capture_output=True, check=True).stdout
    return Image.open(io.BytesIO(out)).convert("RGB")


def changed_fraction(a, b):
    diff = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v else 0)
    return diff.histogram()[255] / (a.width * a.height)


def local(uri):
    return not uri or uri.startswith(LOCAL)


def compile_filter():
    """The content filter that blocks every non-local load (compiled once)."""
    path = os.path.join(os.environ.get("XDG_CACHE_HOME") or GLib.get_tmp_dir(), "mock-shot-filters")
    store = WebKit2.UserContentFilterStore.new(path)
    loop = GLib.MainLoop()
    out = {}

    def done(st, res):
        try:
            out["filter"] = st.save_finish(res)
        except GLib.Error as e:
            out["error"] = e.message
        loop.quit()

    store.save("no-network", GLib.Bytes.new(json.dumps(FILTER_RULES).encode()), None, done)
    loop.run()
    if "error" in out:
        raise RuntimeError(f"the content filter did not compile: {out['error']}")
    return out["filter"]


class Shooter:
    def __init__(self, jobs, settle, still_for, out_w, out_h):
        self.jobs = list(jobs)
        self.settle = settle
        self.still_for = still_for
        self.out_w, self.out_h = out_w, out_h
        self.failures = 0
        self.pointer = None
        dm = WebKit2.WebsiteDataManager.new_ephemeral()
        # no network: every proxied request goes to a port nothing listens on
        dm.set_network_proxy_settings(
            WebKit2.NetworkProxyMode.CUSTOM,
            WebKit2.NetworkProxySettings.new("http://127.0.0.1:9", ["localhost", "127.0.0.1", "::1"]))
        ctx = WebKit2.WebContext.new_with_website_data_manager(dm)
        self.view = WebKit2.WebView.new_with_context(ctx)
        self.ucm = self.view.get_user_content_manager()
        self.ucm.add_filter(compile_filter())
        self.view.connect("decide-policy", self.on_policy)
        self.view.connect("resource-load-started", self.on_resource)
        s = self.view.get_settings()
        s.set_enable_write_console_messages_to_stdout(True)
        self.win = Gtk.Window()
        self.win.set_decorated(False)
        self.win.set_default_size(out_w, out_h)
        self.fixed = Gtk.Fixed()
        self.fixed.put(self.view, 0, 0)
        self.win.add(self.fixed)
        self.win.connect("destroy", Gtk.main_quit)
        self.view.connect("load-changed", self.on_load)
        self.win.show_all()

    # ── the network gate ──
    def on_policy(self, _view, decision, kind):
        if kind in (WebKit2.PolicyDecisionType.NAVIGATION_ACTION, WebKit2.PolicyDecisionType.NEW_WINDOW_ACTION):
            uri = decision.get_navigation_action().get_request().get_uri()
            if not local(uri):
                print(f"refused: navigation to {uri}", file=sys.stderr, flush=True)
                decision.ignore()
                return True
        return False

    def on_resource(self, _view, _resource, request):
        uri = request.get_uri()
        if not local(uri):
            print(f"refused: {uri} (content filter + dead proxy)", file=sys.stderr, flush=True)

    # ── one job at a time ──
    def next(self):
        if not self.jobs:
            Gtk.main_quit()
            return False
        self.job = self.jobs.pop(0)
        self.t0 = time.monotonic()
        # a shot that fails leaves no file behind (not an older one either)
        if os.path.exists(self.job["out"]):
            os.remove(self.job["out"])
        self.loaded = False
        prelude = (PRELUDE_JS.replace("@CLOCK@", str(CLOCK_MS))
                   .replace("@VERSION@", json.dumps(self.job.get("version") or "")))
        for code in self.job.get("pre") or []:
            prelude += "\ntry { %s; } catch (e) { console.error('pre: ' + e); }\n" % code
        self.ucm.remove_all_scripts()
        self.ucm.add_script(WebKit2.UserScript.new(
            prelude, WebKit2.UserContentInjectedFrames.TOP_FRAME,
            WebKit2.UserScriptInjectionTime.START, None, None))
        w, h = int(self.job.get("width", WIDTH)), int(self.job.get("height", HEIGHT))
        self.view.set_size_request(w, h)
        self.view.load_uri(self.job["url"])
        GLib.timeout_add(150, self.poll_ready)
        return False

    def on_load(self, _view, event):
        if event == WebKit2.LoadEvent.FINISHED:
            self.loaded = True

    def js(self, code, done=None):
        def fin(view, res):
            try:
                v = view.evaluate_javascript_finish(res)
                val = v.to_boolean() if v and v.is_boolean() else (v.to_string() if v else None)
            except GLib.Error as e:
                val = None
                print(f"js error: {e.message}", file=sys.stderr)
            if done:
                done(val)

        self.view.evaluate_javascript(code, -1, None, None, None, fin)

    def js_async(self, code, done):
        """Run a snippet; a Promise is awaited. done(value, error)."""
        # only a primitive crosses back (a module or an element would not)
        body = (f"const v = await (async () => {{ return ({code}); }})();\n"
                "return ['string', 'number', 'boolean'].includes(typeof v) ? v : (v == null ? null : true);")

        def fin(view, res):
            try:
                v = view.call_async_javascript_function_finish(res)
                done(v.to_string() if v and not v.is_undefined() else None, None)
            except GLib.Error as e:
                done(None, e.message)

        self.view.call_async_javascript_function(body, -1, None, None, None, None, fin)

    def elapsed(self):
        return time.monotonic() - self.t0

    def poll_ready(self):
        if self.elapsed() > 30:
            return self.finish(False, "the page never became ready")
        if not self.loaded:
            return True

        def got(ready):
            if ready:
                GLib.timeout_add(int(float(self.job.get("wait", 0.5)) * 1000), self.run_steps)
            else:
                GLib.timeout_add(150, self.poll_ready)

        self.js(READY_JS, got)
        return False

    def run_steps(self):
        steps = list(self.job.get("js") or [])
        step = int(float(self.job.get("step", 0.6)) * 1000)
        n = [0]

        def one():
            if not steps:
                self.do_hover()
                return False
            code = steps.pop(0)
            n[0] += 1

            def after(_v, err):
                if err:
                    self.finish(False, f"step {n[0]} threw: {err}")
                else:
                    GLib.timeout_add(step, one)

            self.js_async(code, after)
            return False

        one()
        return False

    def do_hover(self):
        where = self.job.get("hover")
        if not where:
            return self.start_expect()

        def got(v, err):
            if err or not v or "," not in v:
                return self.finish(False, f"hover: {err or v}")
            x, y = (int(float(p)) for p in v.split(","))

            def there():
                try:
                    self.pointer.move(x, y)
                except (OSError, RuntimeError) as e:
                    return self.finish(False, f"hover: {e}")
                GLib.timeout_add(250, self.start_expect)
                return False

            try:
                if self.pointer is None:
                    self.pointer = Pointer(self.out_w, self.out_h)
                    time.sleep(0.3)  # the seat gains a pointer; GTK binds it
                # come from one side, so the page sees an enter and a motion
                self.pointer.move(x - 6, y)
            except (OSError, RuntimeError) as e:
                return self.finish(False, f"hover: {e}")
            GLib.timeout_add(150, there)

        self.js_async(f"String({where})", got)
        return False

    def start_expect(self):
        self.expect_deadline = time.monotonic() + 10
        self.next_retry = time.monotonic() + 1
        GLib.timeout_add(50, self.poll_expect)
        return False

    def poll_expect(self):
        expect = self.job.get("expect")
        if not expect:
            self.img_deadline = time.monotonic() + 5
            GLib.timeout_add(100, self.poll_images)
            return False

        def got(ok):
            if ok:
                self.img_deadline = time.monotonic() + 5
                GLib.timeout_add(100, self.poll_images)
            elif time.monotonic() > self.expect_deadline:
                self.finish(False, f"never true: {expect}")
            else:
                if self.job.get("retry") and time.monotonic() > self.next_retry:
                    self.next_retry = time.monotonic() + 1
                    for code in self.job["retry"]:
                        self.js(code)
                GLib.timeout_add(200, self.poll_expect)

        self.js(f"!!({expect})", got)
        return False

    def poll_images(self):
        def got(ok):
            if ok or time.monotonic() > self.img_deadline:
                self.still_img = None
                self.settle_until = time.monotonic() + self.settle
                GLib.timeout_add(250, self.poll_settle)
            else:
                GLib.timeout_add(150, self.poll_images)

        self.js(IMAGES_JS, got)
        return False

    def poll_settle(self):
        img = grab()
        now = time.monotonic()
        if self.still_img is None or changed_fraction(self.still_img, img) >= 0.0005:
            if self.still_img is not None and DEBUG:
                print(f"  changed at {self.elapsed():.2f}s", file=sys.stderr)
            self.still_img, self.still_since = img, now
        elif now - self.still_since >= self.still_for:
            return self.save(img, True)
        if now > self.settle_until:
            return self.save(img, False)
        return True

    def save(self, img, settled):
        # `expect` once more, after the grab: a state that went away while the
        # page settled (a menu closed) is not what the shot is of
        expect = self.job.get("expect")
        if expect:
            self.js(f"!!({expect})", lambda ok: self.write(img, settled) if ok else
                    self.finish(False, f"no longer true after the grab: {expect}"))
        else:
            self.write(img, settled)
        return False

    def write(self, img, settled, report=None):
        # `report` (a JS expression, for checking a scene): its value goes in
        # the JSON line
        if self.job.get("report") and report is None:
            self.js(f"String({self.job['report']})", lambda v: self.write(img, settled, v if v is not None else ""))
            return
        w, h = int(self.job.get("width", WIDTH)), int(self.job.get("height", HEIGHT))
        if (w, h) != img.size:
            img = img.crop((0, 0, min(w, img.width), min(h, img.height)))
        img.save(self.job["out"])
        line = {"out": self.job["out"], "ok": True, "ms": round(self.elapsed() * 1000),
                "settled": settled, "width": img.width, "height": img.height}
        if report is not None:
            line["report"] = report
        print(json.dumps(line, ensure_ascii=False), flush=True)
        self.done_job()

    def finish(self, ok, why):
        self.failures += 1
        print(json.dumps({"out": self.job["out"], "ok": ok, "error": why}), flush=True)
        self.done_job()
        return False

    def done_job(self):
        if self.job.get("hover") and self.pointer is not None:
            try:
                self.pointer.park()
            except (OSError, RuntimeError) as e:
                print(f"pointer: {e}", file=sys.stderr)
        GLib.idle_add(self.next)


def main():
    p = argparse.ArgumentParser(description="screenshot ewe Mail's dev mock inside cage")
    p.add_argument("--jobs", required=True, help="a file of JSON lines, one shot each")
    p.add_argument("--settle", type=float, default=12, help="most seconds to wait for a still page")
    p.add_argument("--still-for", type=float, default=2, dest="still_for",
                   help="seconds the page must not change before the shot")
    a = p.parse_args()
    with open(a.jobs) as f:
        jobs = [json.loads(line) for line in f if line.strip()]
    if not jobs:
        return
    # the output: bigger than every job's window, so the corner stays free for
    # the parked pointer
    need_w = max(1280, max(int(j.get("width", WIDTH)) for j in jobs) + 100)
    need_h = max(800, max(int(j.get("height", HEIGHT)) for j in jobs) + 40)
    if not set_output_size(need_w, need_h):
        print(f"cage refused a {need_w}×{need_h} output", file=sys.stderr)
    first = grab()
    if first.width < need_w - 100 or first.height < need_h - 40:
        print(f"the output is {first.width}×{first.height}: too small for the jobs", file=sys.stderr)
        sys.exit(2)
    shooter = Shooter(jobs, a.settle, a.still_for, first.width, first.height)
    GLib.timeout_add(300, shooter.next)
    Gtk.main()
    sys.exit(1 if shooter.failures else 0)


if __name__ == "__main__":
    main()
