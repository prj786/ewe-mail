#!/usr/bin/env python3
"""A loopback IMAP server for ewe Mail's tests — plain TCP on 127.0.0.1 (the
app allows that only with EWE_MAIL_INSECURE=1), several clients at once (the
command connection, the IDLE one, the test's own), the verbs the backend
sends:
  CAPABILITY (IMAP4rev1 IDLE MOVE UIDPLUS SPECIAL-USE) · LOGIN tester/mail-pass
  · LIST · STATUS · SELECT/EXAMINE · UID FETCH (UID FLAGS RFC822.SIZE
  INTERNALDATE BODYSTRUCTURE BODY[HEADER] BODY[n]<a.b> BODY[]) · UID SEARCH
  (UNSEEN, TEXT, HEADER, OR, ALL) · UID STORE · UID MOVE · UID COPY · COPY ·
  EXPUNGE · UID EXPUNGE · APPEND · IDLE/DONE · NOOP · CLOSE · LOGOUT

A control port takes one line per connection and answers one JSON line:
  NEW               a new message lands in INBOX (IDLE sessions are told)
  DUMP              every folder: uid → flags
  RAW <folder> <uid> the message's bytes, base64

Usage: imap.py <port> <control-port>
"""
import base64
import email
import email.policy
import json
import socket
import sys
import threading
import time
from email.message import EmailMessage

PORT = int(sys.argv[1])
CTL_PORT = int(sys.argv[2])
USER, PW = "tester", "mail-pass"
UIDVALIDITY = 1
LOCK = threading.RLock()


def build(from_, to, subject, text, msgid, date, in_reply_to=None, refs=None, html=None, attach=None):
    m = EmailMessage(policy=email.policy.SMTP)
    m["From"] = from_
    m["To"] = to
    m["Subject"] = subject
    m["Date"] = date
    m["Message-ID"] = msgid
    if in_reply_to:
        m["In-Reply-To"] = in_reply_to
        m["References"] = " ".join(refs or [in_reply_to])
    if html is None:
        m.set_content(text)
    else:
        m.set_content(text)
        m.add_alternative(html, subtype="html")
    if attach:
        name, mime, data = attach
        maint, sub = mime.split("/")
        m.add_attachment(data, maintype=maint, subtype=sub, filename=name)
    return m.as_bytes()


FOLDERS = {}  # name -> {"attrs": [...], "msgs": {uid: {"flags": set, "raw": bytes, "date": str}}, "next": int}


def add_folder(name, attrs):
    FOLDERS[name] = {"attrs": attrs, "msgs": {}, "next": 1}


def add_msg(folder, raw, flags=(), uid=None):
    f = FOLDERS[folder]
    if uid is None:
        uid = f["next"]
    f["next"] = max(f["next"], uid + 1)
    f["msgs"][uid] = {"flags": set(flags), "raw": raw, "date": time.strftime("%d-%b-%Y %H:%M:%S +0000", time.gmtime())}
    return uid


add_folder("INBOX", [])
add_folder("Sent", ["\\Sent"])
add_folder("Drafts", ["\\Drafts"])
add_folder("Trash", ["\\Trash"])
add_folder("Junk", ["\\Junk"])
add_folder("Archive", ["\\Archive"])
add_folder("Lists/ewe", [])

FOLDERS["INBOX"]["next"] = 101
add_msg("INBOX", build("=?utf-8?q?Nino_Bera=C3=B0?= <nino@example.org>", "tester@example.org", "Lunch on Friday?",
                       "Are we still on for lunch?\n", "<lunch-1@example.org>", "Wed, 02 Sep 2026 10:15:00 +0400"))
add_msg("INBOX", build("Newsletter <news@example.org>", "tester@example.org", "Seen already",
                       "Plain words.", "<news-1@example.org>", "Tue, 01 Sep 2026 09:00:00 +0400",
                       html='<html><head><style>p{color:red}</style></head><body><p>Rich <b>words</b></p>'
                            '<img src="https://t.example/pixel.png"><script>alert(1)</script></body></html>'),
        flags=["\\Seen"])
add_msg("INBOX", build("ops@example.org", "tester@example.org", "Re: Lunch on Friday?",
                       "Yes — noon works.\n", "<lunch-2@example.org>", "Wed, 02 Sep 2026 12:30:00 +0400",
                       in_reply_to="<lunch-1@example.org>", attach=("notes.pdf", "application/pdf", b"%PDF-1.4\n")))
NEW_COUNT = 0

IDLERS = []  # (conn, folder) of sessions in IDLE


def notify(folder):
    with LOCK:
        n = len(FOLDERS[folder]["msgs"])
        for c, f in list(IDLERS):
            if f == folder:
                try:
                    c.sendall(b"* %d EXISTS\r\n" % n)
                except OSError:
                    pass


# ── tokens ──────────────────────────────────────────────────────────────────

def tokenize(s):
    out, i = [], 0
    while i < len(s):
        c = s[i]
        if c == " ":
            i += 1
        elif c in "()[]":
            out.append(c)
            i += 1
        elif c == '"':
            j, buf = i + 1, ""
            while j < len(s) and s[j] != '"':
                if s[j] == "\\":
                    j += 1
                buf += s[j]
                j += 1
            out.append(("str", buf))
            i = j + 1
        else:
            j = i
            while j < len(s) and s[j] not in ' ()"':
                # BODY[...] and <..> belong to one atom
                if s[j] == "[":
                    k = s.index("]", j)
                    j = k + 1
                    continue
                j += 1
            out.append(s[i:j])
            i = j
    return out


def val(t):
    return t[1] if isinstance(t, tuple) else t


def qstr(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def nstr(s):
    return "NIL" if s is None else qstr(s)


# ── BODYSTRUCTURE ───────────────────────────────────────────────────────────

def params(ct):
    items = [(k.upper(), v) for k, v in ct.items() if k.lower() not in ("boundary",)] if ct else []
    if not items:
        return "NIL"
    return "(" + " ".join('%s %s' % (qstr(k), qstr(str(v))) for k, v in items) + ")"


def structure(part):
    ctype = part.get_content_type()
    maint, sub = ctype.split("/")
    if part.is_multipart():
        inner = "".join(structure(p) for p in part.iter_parts())
        bparams = '("BOUNDARY" %s)' % qstr(part.get_boundary() or "b")
        return "(%s %s %s NIL NIL)" % (inner, qstr(sub.upper()), bparams)
    payload = part.get_payload(decode=False)
    if isinstance(payload, str):
        payload = payload.encode()
    size = len(payload)
    enc = (part.get("Content-Transfer-Encoding") or "7BIT").upper()
    ps = params(dict(part.get_params(header="content-type", failobj=[])[1:] if part.get_params() else []))
    cid = part.get("Content-ID")
    disp = part.get_content_disposition()
    fname = part.get_filename()
    dispo = "NIL"
    if disp:
        dispo = "(%s %s)" % (qstr(disp.upper()), '("FILENAME" %s)' % qstr(fname) if fname else "NIL")
    if maint == "text":
        lines = payload.count(b"\n")
        return "(%s %s %s %s NIL %s %d %d NIL %s NIL NIL)" % (qstr("TEXT"), qstr(sub.upper()), ps, nstr(cid), qstr(enc), size, lines, dispo)
    return "(%s %s %s %s NIL %s %d NIL %s NIL NIL)" % (qstr(maint.upper()), qstr(sub.upper()), ps, nstr(cid), qstr(enc), size, dispo)


def section_bytes(raw, section):
    """BODY[section]: HEADER, TEXT, "", or a part path like 1.2."""
    msg = email.message_from_bytes(raw, policy=email.policy.SMTP)
    if section == "":
        return raw
    if section.upper() == "HEADER":
        return raw.split(b"\r\n\r\n", 1)[0] + b"\r\n\r\n"
    if section.upper() == "TEXT":
        return raw.split(b"\r\n\r\n", 1)[1] if b"\r\n\r\n" in raw else b""
    part = msg
    for n in section.split("."):
        n = int(n)
        if part.is_multipart():
            part = list(part.iter_parts())[n - 1]
        elif n != 1:
            return b""
    payload = part.get_payload(decode=False)
    return payload.encode() if isinstance(payload, str) else payload


# ── sets and search ─────────────────────────────────────────────────────────

def uids_of(spec, folder):
    msgs = FOLDERS[folder]["msgs"]
    if not msgs:
        return []
    hi = max(msgs)
    out = set()
    for part in spec.split(","):
        if ":" in part:
            a, b = part.split(":")
            a = hi if a == "*" else int(a)
            b = hi if b == "*" else int(b)
            lo, up = min(a, b), max(a, b)
            out.update(u for u in msgs if lo <= u <= up)
        else:
            u = hi if part == "*" else int(part)
            if u in msgs:
                out.add(u)
    return sorted(out)


def header_of(raw, name):
    msg = email.message_from_bytes(raw, policy=email.policy.SMTP)
    return (msg.get(name) or "")


def search(tokens, folder):
    """A tiny recursive evaluator over the search tokens → set of uids."""
    msgs = FOLDERS[folder]["msgs"]
    allu = set(msgs)

    def ev(i):
        t = val(tokens[i]).upper() if not isinstance(tokens[i], tuple) else val(tokens[i])
        if t == "ALL":
            return allu, i + 1
        if t == "UNSEEN":
            return {u for u in msgs if "\\Seen" not in msgs[u]["flags"]}, i + 1
        if t == "SEEN":
            return {u for u in msgs if "\\Seen" in msgs[u]["flags"]}, i + 1
        if t == "CHARSET":
            return ev(i + 2)
        if t == "TEXT":
            q = val(tokens[i + 1]).lower()
            return {u for u in msgs if q in msgs[u]["raw"].decode("utf-8", "replace").lower()}, i + 2
        if t == "HEADER":
            name, want = val(tokens[i + 1]), val(tokens[i + 2])
            return {u for u in msgs if want.lower() in header_of(msgs[u]["raw"], name).lower()}, i + 3
        if t == "OR":
            a, j = ev(i + 1)
            b, k = ev(j)
            return a | b, k
        if t == "UID":
            return set(uids_of(val(tokens[i + 1]), folder)), i + 2
        if t == "(":
            acc, j = allu, i + 1
            while val(tokens[j]) != ")":
                s, j = ev(j)
                acc &= s
            return acc, j + 1
        return allu, i + 1

    acc, i = allu, 0
    while i < len(tokens):
        s, i = ev(i)
        acc &= s
    return sorted(acc)


# ── one client ──────────────────────────────────────────────────────────────

def serve(conn):
    f = conn.makefile("rwb", buffering=0)

    def send(line):
        f.write(line + b"\r\n")

    def send_literal(prefix, data):
        f.write(prefix + b" {%d}\r\n" % len(data) + data)

    send(b"* OK ewe-mail standin ready")
    authed = False
    selected = None
    while True:
        raw = f.readline()
        if not raw:
            break
        line = raw.rstrip(b"\r\n").decode("utf-8", "replace")
        parts = line.split(" ", 1)
        tag = parts[0]
        rest = parts[1] if len(parts) > 1 else ""
        toks = tokenize(rest)
        cmd = val(toks[0]).upper() if toks else ""
        if cmd == "UID" and len(toks) > 1:
            cmd = "UID " + val(toks[1]).upper()
            toks = toks[2:]
        else:
            toks = toks[1:]

        if cmd == "CAPABILITY":
            send(b"* CAPABILITY IMAP4rev1 IDLE MOVE UIDPLUS SPECIAL-USE LIST-EXTENDED")
            send(tag.encode() + b" OK CAPABILITY completed")
        elif cmd == "NOOP":
            send(tag.encode() + b" OK NOOP completed")
        elif cmd == "LOGOUT":
            send(b"* BYE bye")
            send(tag.encode() + b" OK LOGOUT completed")
            break
        elif cmd == "LOGIN":
            u, p = val(toks[0]), val(toks[1])
            if u == USER and p == PW:
                authed = True
                send(tag.encode() + b" OK [CAPABILITY IMAP4rev1 IDLE MOVE UIDPLUS SPECIAL-USE] LOGIN completed")
            else:
                send(tag.encode() + b" NO [AUTHENTICATIONFAILED] Invalid credentials")
        elif not authed:
            send(tag.encode() + b" NO not logged in")
        elif cmd == "LIST":
            with LOCK:
                for name, fo in FOLDERS.items():
                    attrs = " ".join(fo["attrs"] + (["\\HasChildren"] if any(o.startswith(name + "/") for o in FOLDERS) else ["\\HasNoChildren"]))
                    send(('* LIST (%s) "/" %s' % (attrs, qstr(name))).encode())
            send(tag.encode() + b" OK LIST completed")
        elif cmd == "STATUS":
            name = val(toks[0])
            with LOCK:
                fo = FOLDERS.get(name)
                if fo is None:
                    send(tag.encode() + b" NO no such mailbox")
                    continue
                unseen = sum(1 for m in fo["msgs"].values() if "\\Seen" not in m["flags"])
                send(("* STATUS %s (MESSAGES %d UNSEEN %d UIDNEXT %d UIDVALIDITY %d)" % (qstr(name), len(fo["msgs"]), unseen, fo["next"], UIDVALIDITY)).encode())
            send(tag.encode() + b" OK STATUS completed")
        elif cmd in ("SELECT", "EXAMINE"):
            name = val(toks[0])
            with LOCK:
                fo = FOLDERS.get(name)
                if fo is None:
                    send(tag.encode() + b" NO no such mailbox")
                    continue
                selected = name
                send(b"* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)")
                send(b"* OK [PERMANENTFLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft \\*)] ok")
                send(b"* %d EXISTS" % len(fo["msgs"]))
                send(b"* 0 RECENT")
                send(b"* OK [UIDVALIDITY %d] ok" % UIDVALIDITY)
                send(b"* OK [UIDNEXT %d] ok" % fo["next"])
            send(tag.encode() + (b" OK [READ-WRITE] SELECT completed" if cmd == "SELECT" else b" OK [READ-ONLY] EXAMINE completed"))
        elif cmd == "CLOSE":
            selected = None
            send(tag.encode() + b" OK CLOSE completed")
        elif selected is None and cmd not in ("APPEND", "IDLE"):
            send(tag.encode() + b" BAD no mailbox selected")
        elif cmd == "UID FETCH":
            spec = val(toks[0])
            items = [val(t) for t in toks[1:] if val(t) not in ("(", ")")]
            with LOCK:
                fo = FOLDERS[selected]
                order = sorted(fo["msgs"])
                for uid in uids_of(spec, selected):
                    m = fo["msgs"][uid]
                    seq = order.index(uid) + 1
                    out = [b"UID %d" % uid]
                    literals = []
                    for it in items:
                        up = it.upper()
                        if up == "UID":
                            continue
                        if up == "FLAGS":
                            out.append(("FLAGS (%s)" % " ".join(sorted(m["flags"]))).encode())
                        elif up == "RFC822.SIZE":
                            out.append(b"RFC822.SIZE %d" % len(m["raw"]))
                        elif up == "INTERNALDATE":
                            out.append(('INTERNALDATE "%s"' % m["date"]).encode())
                        elif up == "BODYSTRUCTURE":
                            msg = email.message_from_bytes(m["raw"], policy=email.policy.SMTP)
                            out.append(b"BODYSTRUCTURE " + structure(msg).encode())
                        elif up.startswith("BODY.PEEK[") or up.startswith("BODY["):
                            inner = it[it.index("[") + 1:it.index("]")]
                            partial = it[it.index("]") + 1:]
                            data = section_bytes(m["raw"], inner.split(" ")[0] if not inner.upper().startswith("HEADER.FIELDS") else "HEADER")
                            label = "BODY[%s]" % inner
                            if partial.startswith("<"):
                                a, b = partial[1:-1].split(".")
                                data = data[int(a):int(a) + int(b)]
                                label += "<%s>" % a
                            literals.append((label.encode(), data))
                    head = b"* %d FETCH (" % seq + b" ".join(out)
                    if literals:
                        f.write(head)
                        for lab, data in literals:
                            f.write(b" " + lab + b" {%d}\r\n" % len(data) + data)
                        f.write(b")\r\n")
                    else:
                        send(head + b")")
            send(tag.encode() + b" OK UID FETCH completed")
        elif cmd == "UID SEARCH":
            with LOCK:
                found = search(toks, selected)
            send(("* SEARCH " + " ".join(str(u) for u in found)).encode().rstrip())
            send(tag.encode() + b" OK UID SEARCH completed")
        elif cmd == "UID STORE":
            spec, op = val(toks[0]), val(toks[1]).upper()
            flags = [val(t) for t in toks[2:] if val(t) not in ("(", ")")]
            with LOCK:
                fo = FOLDERS[selected]
                for uid in uids_of(spec, selected):
                    fl = fo["msgs"][uid]["flags"]
                    if op.startswith("+"):
                        fl.update(flags)
                    elif op.startswith("-"):
                        fl.difference_update(flags)
                    else:
                        fl.clear()
                        fl.update(flags)
                    if not op.endswith(".SILENT"):
                        seq = sorted(fo["msgs"]).index(uid) + 1
                        send(("* %d FETCH (UID %d FLAGS (%s))" % (seq, uid, " ".join(sorted(fl)))).encode())
            send(tag.encode() + b" OK UID STORE completed")
        elif cmd in ("UID MOVE", "UID COPY", "COPY"):
            spec, dest = val(toks[0]), val(toks[1])
            with LOCK:
                if dest not in FOLDERS:
                    send(tag.encode() + b" NO [TRYCREATE] no such mailbox")
                    continue
                fo = FOLDERS[selected]
                src = uids_of(spec, selected) if cmd != "COPY" else [sorted(fo["msgs"])[int(spec) - 1]]
                new = []
                for uid in src:
                    m = fo["msgs"][uid]
                    new.append(add_msg(dest, m["raw"], m["flags"]))
                copyuid = "[COPYUID %d %s %s]" % (UIDVALIDITY, ",".join(map(str, src)), ",".join(map(str, new)))
                if cmd == "UID MOVE":
                    send(("* OK %s moved" % copyuid).encode())
                    order = sorted(fo["msgs"])
                    for uid in sorted(src, reverse=True):
                        send(b"* %d EXPUNGE" % (order.index(uid) + 1))
                        order.remove(uid)
                        del fo["msgs"][uid]
                    send(tag.encode() + b" OK UID MOVE completed")
                else:
                    send((tag + " OK %s copy done" % copyuid).encode())
                notify(dest)
        elif cmd in ("EXPUNGE", "UID EXPUNGE"):
            with LOCK:
                fo = FOLDERS[selected]
                targets = uids_of(val(toks[0]), selected) if cmd == "UID EXPUNGE" else list(fo["msgs"])
                order = sorted(fo["msgs"])
                for uid in sorted(targets, reverse=True):
                    if "\\Deleted" in fo["msgs"][uid]["flags"]:
                        send(b"* %d EXPUNGE" % (order.index(uid) + 1))
                        order.remove(uid)
                        del fo["msgs"][uid]
            send(tag.encode() + b" OK EXPUNGE completed")
        elif cmd == "APPEND":
            name = val(toks[0])
            flags = [val(t) for t in toks[1:] if val(t) not in ("(", ")") and val(t).startswith("\\")]
            lit = rest[rest.rindex("{") + 1:rest.rindex("}")]
            n = int(lit.rstrip("+"))
            if not lit.endswith("+"):
                send(b"+ go ahead")
            data = b""
            while len(data) < n:
                chunk = f.read(n - len(data))
                if not chunk:
                    break
                data += chunk
            f.readline()  # the CRLF after the literal
            with LOCK:
                if name not in FOLDERS:
                    send(tag.encode() + b" NO [TRYCREATE] no such mailbox")
                    continue
                uid = add_msg(name, data, flags)
            send((tag + " OK [APPENDUID %d %d] APPEND completed" % (UIDVALIDITY, uid)).encode())
            notify(name)
        elif cmd == "IDLE":
            send(b"+ idling")
            with LOCK:
                IDLERS.append((conn, selected))
            try:
                done = f.readline()
            finally:
                with LOCK:
                    IDLERS[:] = [(c, fo) for c, fo in IDLERS if c is not conn]
            if not done:
                break
            send(tag.encode() + b" OK IDLE terminated")
        else:
            send(tag.encode() + b" BAD unknown command")
    try:
        conn.close()
    except OSError:
        pass


def control(conn):
    global NEW_COUNT
    f = conn.makefile("rwb", buffering=0)
    line = f.readline().decode().strip()
    parts = line.split(" ")
    with LOCK:
        if parts[0] == "NEW":
            NEW_COUNT += 1
            raw = build("Fresh <fresh%d@example.org>" % NEW_COUNT, "tester@example.org", "New mail %d" % NEW_COUNT,
                        "Just arrived.\n", "<fresh-%d@example.org>" % NEW_COUNT, email.utils.formatdate(usegmt=True))
            uid = add_msg("INBOX", raw)
            out = {"ok": True, "uid": uid}
        elif parts[0] == "DUMP":
            out = {name: {str(u): sorted(m["flags"]) for u, m in fo["msgs"].items()} for name, fo in FOLDERS.items()}
        elif parts[0] == "RAW":
            m = FOLDERS[parts[1]]["msgs"].get(int(parts[2]))
            out = {"ok": m is not None, "raw": base64.b64encode(m["raw"]).decode() if m else ""}
        else:
            out = {"ok": False}
    f.write((json.dumps(out) + "\n").encode())
    if parts[0] == "NEW":
        notify("INBOX")
    conn.close()


def listen(port, handler):
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", port))
    s.listen(16)
    while True:
        c, _ = s.accept()
        threading.Thread(target=quiet, args=(handler, c), daemon=True).start()


def quiet(handler, conn):
    """A client that vanishes mid-command is not worth a traceback."""
    try:
        handler(conn)
    except (OSError, ValueError, IndexError):
        try:
            conn.close()
        except OSError:
            pass


if __name__ == "__main__":
    import email.utils
    threading.Thread(target=listen, args=(CTL_PORT, control), daemon=True).start()
    print(json.dumps({"ok": True, "port": PORT, "control": CTL_PORT}), flush=True)
    listen(PORT, serve)
