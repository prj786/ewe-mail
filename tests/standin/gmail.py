#!/usr/bin/env python3
"""A fake Gmail REST API for ewe Mail's tests, on 127.0.0.1 (the app points
at it with EWE_MAIL_GMAIL_API=http://127.0.0.1:<port>). Under
/gmail/v1/users/me/: labels, labels/{id}, threads (labelIds, q, maxResults,
pageToken), threads/{id} (format=metadata|minimal), messages/{id}?format=raw,
messages/batchModify, messages/{id}/trash|untrash, messages/send, history
(startHistoryId; 404 for one it no longer has). Every call needs
`Authorization: Bearer fake-token`, else 401. With READONLY set (control),
every write answers 403 insufficientPermissions.

Control, under /_control/: POST new (a message lands in INBOX), GET dump,
GET sent (what messages.send took, raw decoded), POST readonly/{0|1}.

Usage: gmail.py <port>
"""
import base64
import email
import email.policy
import json
import sys
import threading
import time
from email.message import EmailMessage
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

PORT = int(sys.argv[1])
TOKEN = "fake-token"
LOCK = threading.Lock()
STATE = {
    "labels": [
        ("INBOX", "INBOX", "system"), ("SENT", "SENT", "system"), ("STARRED", "STARRED", "system"),
        ("TRASH", "TRASH", "system"), ("SPAM", "SPAM", "system"), ("DRAFT", "DRAFT", "system"),
        ("IMPORTANT", "IMPORTANT", "system"), ("UNREAD", "UNREAD", "system"),
        ("CATEGORY_PROMOTIONS", "CATEGORY_PROMOTIONS", "system"),
        ("Label_1", "Lists/ewe", "user"),
    ],
    "messages": {},  # id -> dict
    "history": [],   # {"id": n, "messagesAdded": [...]}
    "history_floor": 1,
    "next_id": 0x1000,
    "next_history": 100,
    "sent": [],
    "readonly": False,
}


def build(from_, to, subject, text, msgid, date, in_reply_to=None):
    m = EmailMessage(policy=email.policy.SMTP)
    m["From"] = from_
    m["To"] = to
    m["Subject"] = subject
    m["Date"] = date
    m["Message-ID"] = msgid
    if in_reply_to:
        m["In-Reply-To"] = in_reply_to
        m["References"] = in_reply_to
    m.set_content(text)
    return m.as_bytes()


def add_message(raw, labels, thread=None, internal=None, record=True):
    STATE["next_id"] += 1
    mid = "%x" % STATE["next_id"]
    STATE["next_history"] += 1
    msg = email.message_from_bytes(raw, policy=email.policy.SMTP)
    body = msg.get_body(preferencelist=("plain",))
    snippet = (body.get_content() if body else "").strip().replace("\n", " ")[:100]
    STATE["messages"][mid] = {
        "id": mid, "threadId": thread or mid, "labelIds": list(labels), "raw": raw,
        "internalDate": str(internal or int(time.time() * 1000)), "historyId": str(STATE["next_history"]),
        "snippet": snippet.replace("&", "&amp;").replace("'", "&#39;"),
        "headers": {k: msg[k] for k in ("From", "To", "Subject", "Date", "Message-ID") if msg[k]},
    }
    if record:
        STATE["history"].append({"id": str(STATE["next_history"]), "messagesAdded": [
            {"message": {"id": mid, "threadId": thread or mid, "labelIds": list(labels)}}]})
    return mid


with LOCK:
    t1 = add_message(build("Nino Berað <nino@example.org>", "me@gmail.example", "Dinner on Friday",
                           "Are we still on for dinner?", "<g-dinner-1@example.org>",
                           "Wed, 02 Sep 2026 10:15:00 +0400"), ["INBOX", "UNREAD"], internal=1788329700000, record=False)
    add_message(build("Gio <gio@example.org>", "me@gmail.example", "Re: Dinner on Friday",
                      "Count me in.", "<g-dinner-2@example.org>", "Wed, 02 Sep 2026 11:00:00 +0400",
                      in_reply_to="<g-dinner-1@example.org>"), ["INBOX"], thread=t1, internal=1788332400000, record=False)
    add_message(build("Shop <shop@example.org>", "me@gmail.example", "Your order",
                      "It shipped & it's on the way.", "<g-order@example.org>", "Tue, 01 Sep 2026 09:00:00 +0400"),
                ["INBOX", "STARRED", "CATEGORY_PROMOTIONS"], internal=1788238800000, record=False)
    add_message(build("me@gmail.example", "nino@example.org", "Notes",
                      "Here are the notes.", "<g-notes@example.org>", "Mon, 31 Aug 2026 09:00:00 +0400"),
                ["SENT"], internal=1788152400000, record=False)
    # Like Gmail: any historyId the API has handed out (a thread's, a
    # message's) is a valid start; only ids older than the record are not.
    STATE["history_floor"] = 101
NEW_COUNT = 0


def b64url(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def unb64url(s):
    s += "=" * (-len(s) % 4)
    return base64.urlsafe_b64decode(s)


def threads_of(label, q):
    out = {}
    for m in STATE["messages"].values():
        if label and label not in m["labelIds"]:
            continue
        if label is None and ("TRASH" in m["labelIds"] or "SPAM" in m["labelIds"]):
            continue
        if q and q.lower() not in m["raw"].decode("utf-8", "replace").lower():
            continue
        t = out.setdefault(m["threadId"], [])
        t.append(m)
    items = sorted(out.items(), key=lambda kv: -max(int(m["internalDate"]) for m in kv[1]))
    return items


def meta(m, fmt):
    d = {"id": m["id"], "threadId": m["threadId"], "labelIds": m["labelIds"], "snippet": m["snippet"],
         "historyId": m["historyId"], "internalDate": m["internalDate"]}
    if fmt == "metadata":
        d["payload"] = {"mimeType": "text/plain", "headers": [{"name": k, "value": v} for k, v in m["headers"].items()]}
    return d


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def reply(self, code, obj):
        data = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def error(self, code, reason, message):
        self.reply(code, {"error": {"code": code, "message": message, "errors": [{"reason": reason, "message": message}]}})

    def body(self):
        n = int(self.headers.get("Content-Length") or 0)
        return json.loads(self.rfile.read(n) or b"{}") if n else {}

    def authed(self):
        if self.headers.get("Authorization") != "Bearer " + TOKEN:
            self.error(401, "authError", "Invalid Credentials")
            return False
        return True

    def do_GET(self):
        u = urlparse(self.path)
        q = {k: v[0] if len(v) == 1 else v for k, v in parse_qs(u.query).items()}
        path = u.path
        if path == "/_control/dump":
            with LOCK:
                return self.reply(200, {mid: {"labels": m["labelIds"], "thread": m["threadId"]} for mid, m in STATE["messages"].items()})
        if path == "/_control/sent":
            with LOCK:
                return self.reply(200, STATE["sent"])
        if not path.startswith("/gmail/v1/users/me/"):
            return self.error(404, "notFound", "no such path")
        if not self.authed():
            return
        rest = path[len("/gmail/v1/users/me/"):]
        with LOCK:
            if rest == "labels":
                return self.reply(200, {"labels": [{"id": i, "name": n, "type": t} for i, n, t in STATE["labels"]]})
            if rest.startswith("labels/"):
                lid = rest.split("/", 1)[1]
                for i, n, t in STATE["labels"]:
                    if i == lid:
                        ts = threads_of(lid, "")
                        unread = sum(1 for _, ms in ts if any("UNREAD" in m["labelIds"] for m in ms))
                        return self.reply(200, {"id": i, "name": n, "type": t, "threadsTotal": len(ts), "threadsUnread": unread,
                                                "messagesTotal": sum(len(ms) for _, ms in ts)})
                return self.error(404, "notFound", "no such label")
            if rest == "threads":
                label = q.get("labelIds")
                if isinstance(label, list):
                    label = label[0]
                items = threads_of(label, q.get("q", ""))
                size = int(q.get("maxResults", 100))
                start = int(q.get("pageToken", 0) or 0)
                page = items[start:start + size]
                out = {"threads": [{"id": t, "snippet": ms[-1]["snippet"], "historyId": ms[-1]["historyId"]} for t, ms in page],
                       "resultSizeEstimate": len(items)}
                if start + size < len(items):
                    out["nextPageToken"] = str(start + size)
                return self.reply(200, out)
            if rest.startswith("threads/"):
                tid = rest.split("/", 1)[1]
                ms = sorted((m for m in STATE["messages"].values() if m["threadId"] == tid), key=lambda m: int(m["internalDate"]))
                if not ms:
                    return self.error(404, "notFound", "Requested entity was not found.")
                fmt = q.get("format", "full")
                return self.reply(200, {"id": tid, "historyId": max(m["historyId"] for m in ms), "messages": [meta(m, fmt) for m in ms]})
            if rest.startswith("messages/"):
                mid = rest.split("/", 1)[1]
                m = STATE["messages"].get(mid)
                if not m:
                    return self.error(404, "notFound", "Requested entity was not found.")
                d = meta(m, q.get("format", "full"))
                if q.get("format") == "raw":
                    d["raw"] = b64url(m["raw"])
                return self.reply(200, d)
            if rest == "history":
                start = int(q.get("startHistoryId", 0))
                if start < STATE["history_floor"]:
                    return self.error(404, "notFound", "Start history id is too old")
                items = [h for h in STATE["history"] if int(h["id"]) > start]
                return self.reply(200, {"history": items, "historyId": str(STATE["next_history"])})
        return self.error(404, "notFound", "no such path")

    def do_POST(self):
        global NEW_COUNT
        u = urlparse(self.path)
        path = u.path
        if path == "/_control/new":
            with LOCK:
                NEW_COUNT += 1
                mid = add_message(build("Fresh <fresh%d@example.org>" % NEW_COUNT, "me@gmail.example",
                                        "New Gmail %d" % NEW_COUNT, "Just arrived.", "<g-fresh-%d@example.org>" % NEW_COUNT,
                                        email.utils.formatdate(usegmt=True)), ["INBOX", "UNREAD"])
            return self.reply(200, {"ok": True, "id": mid})
        if path.startswith("/_control/readonly/"):
            with LOCK:
                STATE["readonly"] = path.endswith("/1")
            return self.reply(200, {"ok": True})
        if not path.startswith("/gmail/v1/users/me/"):
            return self.error(404, "notFound", "no such path")
        if not self.authed():
            return
        rest = path[len("/gmail/v1/users/me/"):]
        body = self.body()
        with LOCK:
            if STATE["readonly"]:
                return self.error(403, "insufficientPermissions", "Request had insufficient authentication scopes.")
            if rest == "messages/batchModify":
                for mid in body.get("ids", []):
                    m = STATE["messages"].get(mid)
                    if not m:
                        continue
                    for l in body.get("addLabelIds", []):
                        if l not in m["labelIds"]:
                            m["labelIds"].append(l)
                    for l in body.get("removeLabelIds", []):
                        if l in m["labelIds"]:
                            m["labelIds"].remove(l)
                STATE["next_history"] += 1
                STATE["history"].append({"id": str(STATE["next_history"]), "labelsChanged": True})
                self.send_response(204)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            if rest.endswith("/trash") or rest.endswith("/untrash"):
                mid = rest.split("/")[1]
                m = STATE["messages"].get(mid)
                if not m:
                    return self.error(404, "notFound", "Requested entity was not found.")
                if rest.endswith("/untrash"):
                    if "TRASH" in m["labelIds"]:
                        m["labelIds"].remove("TRASH")
                else:
                    m["labelIds"] = [l for l in m["labelIds"] if l not in ("INBOX", "SPAM")] + ["TRASH"]
                return self.reply(200, meta(m, "minimal"))
            if rest == "messages/send":
                raw = unb64url(body.get("raw", ""))
                mid = add_message(raw, ["SENT"], thread=body.get("threadId"))
                STATE["sent"].append({"id": mid, "threadId": body.get("threadId"), "raw": raw.decode("utf-8", "replace")})
                return self.reply(200, meta(STATE["messages"][mid], "minimal"))
        return self.error(404, "notFound", "no such path")


if __name__ == "__main__":
    import email.utils
    srv = ThreadingHTTPServer(("127.0.0.1", PORT), H)
    print(json.dumps({"ok": True, "port": PORT}), flush=True)
    srv.serve_forever()
