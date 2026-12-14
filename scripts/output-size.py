#!/usr/bin/env python3
# Make cage's headless output W×H (it is 1280×720; Mail's window is
# 1180×760): a custom mode through wlr-output-management, on the Wayland
# wire (no wlr-randr or pywayland here). Run it inside cage, before the app.
# The client is mock-shot.py's (the reference shooter's), copied.
#
#   python3 -I scripts/output-size.py W H
import os
import socket
import struct
import sys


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


if __name__ == "__main__":
    w, h = int(sys.argv[1]), int(sys.argv[2])
    ok = set_output_size(w, h)
    print('{"ok": %s, "width": %d, "height": %d}' % ("true" if ok else "false", w, h))
