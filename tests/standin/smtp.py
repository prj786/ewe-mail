#!/usr/bin/env python3
"""A loopback SMTP sink for ewe Mail's tests: EHLO, AUTH PLAIN (inline or
challenged) and AUTH LOGIN for tester/mail-pass, MAIL, RCPT, DATA, RSET,
NOOP, QUIT. No TLS (the app sends plain only to loopback with
EWE_MAIL_INSECURE=1). Every accepted message is written to <outdir>/<n>.eml
with the envelope beside it as <n>.json.

Usage: smtp.py <port> <outdir>
"""
import base64
import json
import os
import socket
import sys
import threading

PORT = int(sys.argv[1])
OUT = sys.argv[2]
USER, PW = "tester", "mail-pass"
LOCK = threading.Lock()
COUNT = 0
os.makedirs(OUT, exist_ok=True)


def serve(conn):
    global COUNT
    f = conn.makefile("rwb", buffering=0)

    def send(line):
        f.write(line.encode() + b"\r\n")

    send("220 standin ESMTP")
    authed = False
    sender, rcpts = None, []
    while True:
        raw = f.readline()
        if not raw:
            break
        line = raw.rstrip(b"\r\n").decode("utf-8", "replace")
        verb = line.split(" ", 1)[0].upper()
        arg = line[len(verb):].strip()
        if verb in ("EHLO", "HELO"):
            send("250-standin greets you")
            send("250-AUTH PLAIN LOGIN")
            send("250-8BITMIME")
            send("250 SIZE 26214400")
        elif verb == "AUTH":
            mech, _, initial = arg.partition(" ")
            mech = mech.upper()
            ok = False
            if mech == "PLAIN":
                if not initial:
                    send("334 ")
                    initial = f.readline().strip().decode()
                try:
                    parts = base64.b64decode(initial).split(b"\0")
                    ok = parts[-2].decode() == USER and parts[-1].decode() == PW
                except Exception:
                    ok = False
            elif mech == "LOGIN":
                send("334 " + base64.b64encode(b"Username:").decode())
                u = base64.b64decode(f.readline().strip()).decode()
                send("334 " + base64.b64encode(b"Password:").decode())
                p = base64.b64decode(f.readline().strip()).decode()
                ok = u == USER and p == PW
            if ok:
                authed = True
                send("235 2.7.0 Authentication successful")
            else:
                send("535 5.7.8 Authentication credentials invalid")
        elif verb == "MAIL":
            if not authed:
                send("530 5.7.0 Authentication required")
                continue
            sender = arg.split(":", 1)[1].strip().strip("<>").split(" ")[0]
            rcpts = []
            send("250 2.1.0 Ok")
        elif verb == "RCPT":
            if not authed:
                send("530 5.7.0 Authentication required")
                continue
            rcpts.append(arg.split(":", 1)[1].strip().strip("<>").split(" ")[0])
            send("250 2.1.5 Ok")
        elif verb == "DATA":
            if not authed or sender is None or not rcpts:
                send("503 5.5.1 Bad sequence")
                continue
            send("354 End data with <CR><LF>.<CR><LF>")
            body = bytearray()
            while True:
                l = f.readline()
                if not l or l == b".\r\n":
                    break
                if l.startswith(b".."):
                    l = l[1:]
                body += l
            with LOCK:
                COUNT += 1
                n = COUNT
            with open(os.path.join(OUT, "%d.eml" % n), "wb") as fh:
                fh.write(bytes(body))
            with open(os.path.join(OUT, "%d.json" % n), "w") as fh:
                json.dump({"from": sender, "to": rcpts}, fh)
            sender, rcpts = None, []
            send("250 2.0.0 Ok: queued as %d" % n)
        elif verb == "RSET":
            sender, rcpts = None, []
            send("250 2.0.0 Ok")
        elif verb == "NOOP":
            send("250 2.0.0 Ok")
        elif verb == "QUIT":
            send("221 2.0.0 Bye")
            break
        else:
            send("502 5.5.2 Command not implemented")
    try:
        conn.close()
    except OSError:
        pass


if __name__ == "__main__":
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", PORT))
    s.listen(8)
    print(json.dumps({"ok": True, "port": PORT, "out": OUT}), flush=True)
    while True:
        c, _ = s.accept()
        threading.Thread(target=serve, args=(c,), daemon=True).start()
