# ewe Mail — the plan and the contracts

> **Since 0.2.0-beta the window is native** (libewe, `app/`) and the engine is
> `crates/mail-core` — docs/MAIL-LIBEWE.md. Where this plan says Svelte,
> `src/lib`, `src-tauri/src` or `invoke`, read the native app and mail-core;
> the contracts (commands, events, files, flags, the plugin's JSON) are
> unchanged. 0.1's Tauri build is at the tag `tauri-final`.

Owner's brief (2026-11-27): "new ewe app, ewe mail … same stack, same UI [as
ewe Sync] … we already have Gmail and Google Cloud connection using the
Google JSON auth file. Also if I set up any email it should be the same, so I
will receive new emails, respond and send messages."

Owner's picks (2026-11-27):

- **any number of accounts** — Gmail plus as many IMAP/SMTP mailboxes as you
  like, one inbox for all of them;
- **accounts are added in ewe Sync** (rule 6: ewe Sync owns accounts) —
  ewe Mail's "Add account" opens `ewe-sync --pane mail`;
- **plain text first** — compose is plain text (quoted replies,
  attachments, signature); rich text is a later version.

This file is the contract between the pieces. Each section names its owner.
Change a contract here first, then tell the other owners.

---

## 1 · The pieces

```
Google ── Gmail API ──┐                        ┌── ewe.mail plugin (shell): envelope, Inbox page,
                      │                        │   notifications — opens ewe Mail (§6)
ewe-auth (core) ──────┤                        │
 token --json         ├── ewe-mail-app (Rust) ─┴── invoke / events ── the window (Svelte)
IMAP / SMTP servers ──┤      src-tauri/src/
                      │
ewe-mail (core CLI) ──┘  accounts (records in ewe.conf, passwords in the keyring)
ewe Sync ── Mail page: add / change / remove accounts (§5)
```

| piece | repo | what changes |
|---|---|---|
| **ewe Mail** (`ewe-mail-app`) | `ewe-mail` (new) | everything in §2–§4 |
| `ewe-mail` CLI, `ewe-auth`, `ewe-conf` | `ewe` (core) | multiple accounts, SMTP, autoconfig, the Gmail scope (§5) |
| ewe Sync's Mail page | `ewe-sync` | a list of accounts, email-first add sheet (§5.4) |
| `ewe.mail` plugin | `ewe-plugin-mail` | rows open ewe Mail; every account counted (§6) |

Names: the package and repo are **`ewe-mail`**, the binary is
**`ewe-mail-app`** (the core already ships `/usr/bin/ewe-mail`, the CLI —
same precedent as ewe Files' `ewe-files-app`), the app id is
`io.github.prj786.ewe-mail`, the window class `ewe-mail-app`, the product
name "ewe Mail". The app is the `mailto:` handler.

Not resident (decision 59): closing the window ends the process. New-mail
notifications while the window is closed are the plugin's (it already polls
and notifies); the app never notifies on its own, so nothing is told twice.

---

## 2 · Accounts — what the app reads

The app never adds, changes or removes an account. It reads:

1. **Gmail** — `ewe-auth status` (JSON). `signed_in: true` + an `email` in
   the profile ⇒ one account, id `google:<email>`. Tokens: `ewe-auth token
   --json` → `{ok, access_token, expires_at}`; kept in memory only, asked
   again 60 s before `expires_at`. **Scope**: `ewe-auth status` now reports
   `mail: "none" | "read" | "full"` (§5.2). `read` ⇒ the account works but
   `can_send: false` and its state is `scope` ("Reconnect Google in ewe Sync
   to send and organise mail"). A 403 `insufficientPermissions` from Gmail
   means the same.
2. **IMAP/SMTP** — `ewe-mail accounts` (JSON, §5.1): each record is one
   account, id `imap:<email>`. The password: `secret-tool lookup service
   ewe-mail host <host> user <user>` (the SMTP password: the same lookup
   with `smtp_host`/`smtp_user`, falling back to the IMAP one). Tests set
   `EWE_MAIL_FAKE_KEYRING=<file>` (the CLI's format: a JSON object,
   `"<host>\n<user>": "<secret>"`) and the app reads that instead — only
   then.

Tools are found the way every ewe app finds them (`tools::ewe_tool`:
`$EWE_REPO/bin`, `~/.local/share/ewe/bin`, `/usr/bin`) and run with
`python3 <path>` (they are Python). Every run has a time limit.

The account list is read at start, on window focus when older than 30 s,
and after a `refresh_accounts` call (ewe Sync may have changed it).

---

## 3 · The window ⇄ Rust contract (`src/lib/api.js` ⇄ `src-tauri/src`)

Owner: the backend (Rust) implements, the window (Svelte) consumes, the
dev mock (`src/lib/devmock.js`) imitates. All three follow this section
exactly. Names are snake_case on the Rust side; Tauri maps camelCase
arguments from JS (`api.js` passes camelCase keys).

### 3.1 Shapes

```js
Account = {
  id: "google:me@gmail.com" | "imap:me@example.org",   // stable, the key everywhere
  kind: "gmail" | "imap",
  email: "me@example.org",
  name: "Me Myself",          // the From name ("" when none)
  state: "ok" | "connecting" | "offline" | "auth" | "keyring" | "scope" | "error",
  message: "",                // one sentence when state is not ok
  can_send: true,
  unread: 3                   // the inbox's unread count (0 while unknown)
}

Folder = {
  account: "imap:me@example.org",
  id: "INBOX",                // IMAP: the mailbox name; Gmail: the label id
  name: "Inbox",              // shown
  role: "inbox" | "starred" | "sent" | "drafts" | "archive" | "all" | "spam" | "trash" | "important" | "",
  unread: 3,
  total: 120,                 // -1 while unknown
  depth: 0                    // nesting level for display (IMAP delimiter / Gmail "a/b")
}

Person = { name: "Nino", email: "nino@example.org" }

Row = {                       // one conversation in a list
  key: "imap:me@example.org|INBOX|<thread>",   // unique in the whole app
  account: "imap:me@example.org",
  folder: "INBOX",            // the folder (Gmail: label) it was listed in
  thread: "<thread id>",      // Gmail threadId; IMAP: see §4.4
  subject: "Dinner on Friday",
  snippet: "Are we still on for…",   // ≤ 200 chars, one line
  people: [Person],           // who wrote in it, newest first, no duplicates, "me" included last
  count: 3,                   // messages in the thread (in this folder for IMAP)
  date: 1764230000000,        // ms, the newest message
  unread: true,               // any unread
  starred: false,             // any starred
  attachments: true,          // any real attachment
  ids: ["101", "103"]         // the messages' ids in this folder, oldest first
}

Message = {                   // one message, opened
  account, folder, id,        // id: Gmail message id; IMAP: the UID as a string
  thread: "<thread id>",
  message_id: "<abc@x>",      // the header, for replies
  in_reply_to: "", references: ["<…>"],
  from: Person, to: [Person], cc: [Person], bcc: [Person], reply_to: [Person],
  subject, date, unread, starred,
  text: "…",                  // always: text/plain, or the HTML as text
  html: "…" | null,           // CLEANED in Rust (§4.5); null for text-only mail
  remote: true,               // the HTML asks for pictures/fonts from the web
  attachments: [{ index: 0, name: "photo.jpg", mime: "image/jpeg", size: 123456, inline: false }],
  unsubscribe: "https://…" | "mailto:…" | "",  // List-Unsubscribe, first usable
  trusted: false              // CHANGED (window): the sender is in trusted senders (§4.7) — the
                              // window shows pictures without asking; `remote` keeps its meaning
}

Draft = {                     // what Send sends
  account: "google:me@gmail.com",
  to: [Person], cc: [Person], bcc: [Person],
  subject: "Re: Dinner on Friday",
  text: "…",                  // plain text; the signature is already in it
  reply: null | { account, folder, id },   // the message this answers or forwards
  forward: false,             // true: the reply's attachments go along
  attachments: ["<token>"]    // from attach_pick / attach_dropped, never paths
}
```

### 3.2 Commands

| invoke | arguments | returns |
|---|---|---|
| `take_launch` | — | `{kind:"compose", to, cc, bcc, subject, body}` \| `{kind:"open", account, folder, id}` \| `null` (built) |
| `de_prefs`, `theme_tokens` | — | the look (built) |
| `accounts` | — | `{accounts: [Account], google: {client: bool, signed_in: bool, mail: "none"\|"read"\|"full"}, sync_app: bool}` — `sync_app`: ewe Sync is installed |
| `refresh_accounts` | — | same as `accounts`, read again from the tools |
| `folders` | `account` | `[Folder]`, roles first in the order of `role` above, then the rest by name |
| `conversations` | `account` (null = every account), `folder` (a role when `account` is null, e.g. `"inbox"`; else a folder id or a role), `query` ("" = none), `cursor` (null = the newest) | `{rows: [Row], cursor: string\|null, source: "live"\|"cache", offline: bool}` — 50 rows a page, newest first |
| `thread` | `account`, `folder`, `thread` | `{messages: [Message]}` oldest first |
| `message` | `account`, `folder`, `id` | `Message` (the `--open` launch and the plugin's rows land here) |
| `mark` | `account`, `folder`, `ids: [id]`, `what: "read"\|"unread"\|"star"\|"unstar"` | `{ok: true}` |
| `move_to` | `account`, `folder`, `ids: [id]`, `to: "archive"\|"trash"\|"inbox"\|"spam"\|<folder id>` | `{ok: true, undo: {folder, ids} \| null}` — `undo` = where they are now, for a `move_to` back to `folder` |
| `send` | `draft: Draft` | `{ok: true}` — a sent message is in Sent when this returns |
| `attach_pick` | — | `[{token, name, size}]` — ewe's file picker (portal), several files; `[]` = cancelled |
| `attach_dropped` | `paths: [string]` | `[{token, name, size}]` — only paths the window system reported dropped on this window |
| `attachment_save` | `account`, `folder`, `id`, `index` | `{ok: true, path}` \| `{ok: false}` (cancelled) — Save through the portal |
| `attachment_open` | `account`, `folder`, `id`, `index` | `{ok: true}` — written under `$XDG_CACHE_HOME/ewe-mail/open/`, opened with `xdg-open`; refused for runnable types (§4.6) |
| `suggest` | `prefix` | `[Person]`, ≤ 8 — people from mail seen (sent-to ranks first) |
| `trust_sender` | `email` | `{ok: true}` — this sender's pictures load from now on |
| `settings` | — | `{remote_images: "ask"\|"always", mark_read: "open"\|"manual", signatures: {<email>: "text"}}` |
| `set_setting` | `key`, `value` | `{ok: true}` — through `ewe-conf` (§4.7) |
| `open_link` | `url` | `{ok: true}` — `http`/`https` only, `xdg-open` |
| `open_sync` | `pane: "mail"\|"google"` | `{ok: true}` — runs `ewe-sync --pane <pane>` |

Errors: a command that fails returns `Err(String)` — one sentence a person
can read ("The server rejected the password for me@example.org."). Never a
stack trace, never a password, never a token.

### 3.3 Events (Rust → window)

| event | payload | when |
|---|---|---|
| `launch` | — | a second launch left something for `take_launch` |
| `mail` | `{kind: "accounts"}` | the account list or an account's `state`/`unread` changed |
| `mail` | `{kind: "folders", account}` | an account's folders or their counts changed |
| `mail` | `{kind: "changed", account, folder}` | something in that folder changed (new mail, flags from elsewhere) |
| `mail` | `{kind: "new", account, count}` | `count` new messages arrived in the inbox while the window was open |

### 3.4 What the window does with it (the UI contract)

- **Layout** — the ewe app shell (`ewe-appwin`): the rail on the left
  (brand, **Compose**, *All inboxes*, then each account with its folders and
  unread counts, a gear for Settings, the version), the conversation list,
  the reading pane. Below ~980 px the reading pane replaces the list; below
  720 px the rail is icons only (ewe Mobile's rule).
- **List** — search box on top (`query`), rows with the people, subject,
  snippet, time, unread weight + dot, star, paperclip; hover actions
  (archive, delete, read/unread, star); "Load more" by `cursor`.
- **Reading** — the thread's messages stacked, the newest open, older ones
  collapsed to one line; per message: avatar (initials), from, to/cc on
  demand, date, the body, attachments as chips (Open, Save). The body is the
  cleaned HTML in a **sandboxed iframe** (§4.5) or the text in a `pre-wrap`
  block. "Pictures are hidden — Show / Always for <sender>" when
  `remote` and not trusted.
- **Actions** — Reply, Reply all, Forward, Archive, Delete, Mark unread,
  Star, Move to…; Undo in a toast for move/delete (`undo`).
- **Compose** — in the pane (a new message) or under the thread (a reply):
  From (accounts with `can_send`), To/Cc/Bcc as chips with `suggest`,
  Subject, the text, attachments (button + drop), the signature added once,
  Send (Ctrl+Enter), Discard. **Undo send**: the window holds a sent message
  for 5 s with an Undo toast before it calls `send`. Unsent drafts survive a
  closed window in the webview's local storage (per-viewer convenience;
  server drafts are a later version).
- **Keys** — `c` compose, `/` search, `j`/`k` next/previous, `Enter` open,
  `e` archive, `#`/`Delete` delete, `r` reply, `a` reply all, `f` forward,
  `s` star, `u` unread, `Escape` back; Ctrl+Enter sends.
- **States** — no accounts: an Empty with "Connect Google" (`open_sync
  google`) and "Add a mail account" (`open_sync mail`). Per account: a
  banner for `auth`, `keyring`, `scope` (with the button that fixes it),
  `offline` (cached rows, "Offline — showing what was here last").
- **Follows the ewe theme** (`lib/theme.js`, built) and the design system's
  `ewe-*` classes; no raw colours or sizes (tokens only).
- **Dev mock** — `npm run dev` + `?mock=1` serves the UI with made-up
  accounts and mail; scenes `scene=empty|scope|offline|one`, `still`,
  `trace=1`, `slow=<command>` (ewe Mobile's devmock is the model).

---

## 4 · The backend (src-tauri/src)

Owner: the backend agent. Suggested modules: `accounts.rs`, `imap.rs`,
`smtp.rs`, `gmail.rs`, `mime.rs` (parse + build), `clean.rs` (HTML),
`threads.rs`, `cache.rs`, `sync.rs`, `commands.rs`, `settings.rs`,
`tools.rs`, `launch.rs` (built).

### 4.1 Crates

`async-imap` (tokio runtime, IDLE), `tokio-rustls` + `rustls` +
`webpki-roots` (or `rustls-native-certs`), `lettre` (tokio1 + rustls, SMTP
and the message builder — one builder for SMTP and for Gmail's `raw`),
`mail-parser` (parsing), `ammonia` (the HTML cleaner), `reqwest` (rustls,
json — Gmail REST), `rusqlite` (bundled — the cache). Versions: current
stable; keep `cargo clippy --all-targets -- -D warnings` green.

### 4.2 Gmail (REST, `https://gmail.googleapis.com/gmail/v1/users/me/`)

- Folders = labels (`labels.list` + `labels.get` for counts): system labels
  map to roles (INBOX→inbox, STARRED→starred, SENT→sent, DRAFT→drafts,
  SPAM→spam, TRASH→trash, IMPORTANT→important; "All mail" = role `all`,
  listed without a label); user labels by name, nested by `/`.
- List = `threads.list` (labelIds / q, maxResults 50, pageToken = cursor),
  then `threads.get format=metadata` (From, To, Subject, Date) with bounded
  concurrency (≤ 8 at once).
- Open = `messages.get format=raw` → the same MIME path as IMAP (§4.5).
- mark = `messages.batchModify` (UNREAD, STARRED); archive = remove INBOX;
  trash = `messages.trash`; inbox = add INBOX / untrash; spam = add SPAM.
- send = `messages.send` with `raw` (base64url RFC 5322 from lettre) and
  `threadId` for a reply.
- New mail = `history.list` from the stored `historyId` every 60 s while
  the window is open (404 → re-baseline quietly), + on window focus.
- The base URL is overridable for tests: `EWE_MAIL_GMAIL_API`.

### 4.3 IMAP / SMTP

- TLS always (993 implicit, or STARTTLS when the record says so); plain is
  refused except to loopback with `EWE_MAIL_INSECURE=1` (tests — the CLI's
  rule).
- Folders = `LIST "" "*"` with SPECIAL-USE (`\Sent \Drafts \Trash \Junk
  \Archive \All \Flagged`) → roles; without it, common names (Sent, Sent
  Items, Sent Messages, Drafts, Trash, Deleted Items, Junk, Spam, Archive).
  Counts via `STATUS (MESSAGES UNSEEN)`.
- List = the newest 50 by UID (`UID FETCH … (UID FLAGS INTERNALDATE
  RFC822.SIZE BODYSTRUCTURE ENVELOPE BODY.PEEK[HEADER.FIELDS (REFERENCES
  IN-REPLY-TO)])`), older pages by cursor (the lowest UID seen); search =
  `UID SEARCH TEXT "<q>"` (or `X-GM-RAW` on Gmail-hosted IMAP).
- Open = `UID FETCH <uid> BODY.PEEK[]`; mark = `UID STORE ±FLAGS
  (\Seen | \Flagged)`; move = `UID MOVE` when the server has MOVE, else
  COPY + `\Deleted` + `UID EXPUNGE`; COPYUID gives the undo ids.
- New mail = IDLE on INBOX (re-issued every 25 min) on its own connection;
  a server without IDLE is polled every 2 min.
- send = lettre SMTP (465 implicit TLS or 587 STARTTLS, AUTH with the
  password) and then `APPEND` to the Sent folder with `\Seen` — **not** for
  servers that file sent mail themselves (gmail.com, googlemail.com,
  outlook.com, hotmail.com, live.com, office365.com hosts).
- Connections: one command connection per account, kept while the window
  is open, re-opened on error; the IDLE one beside it.

### 4.4 Threads for IMAP

Group the folder's listed messages by References / In-Reply-To / Message-ID
(a simplified JWZ: the root id of each chain is the thread key; a message
whose parent is not in the folder starts its own thread, joined by a
normalised subject only when the parent id is missing **and** the subject
matches and the dates are within 30 days). The thread key is the root
Message-ID (or `uid:<uid>` without one). `thread` re-reads the folder's
members of that thread; replies the user sent live in Sent and are shown
when the thread is opened (look them up by Message-ID in the Sent folder,
`UID SEARCH HEADER Message-ID`). Pure functions, unit-tested.

### 4.5 MIME and the HTML (security)

- Parse with mail-parser: decoded headers (RFC 2047), text/html/plain
  alternatives, attachments (name, mime, size, inline/cid).
- `cid:` images inside the HTML become `data:` URLs (≤ 5 MB each).
- The HTML is cleaned with **ammonia**: no `script`, `iframe`, `object`,
  `embed`, `form`, `input`, `button`, `link`, `meta`, `base`; no `on*`
  attributes; no `javascript:`/`vbscript:`/`data:` (except images) URLs;
  `style` attributes and `<style>` blocks may stay (the frame's CSP limits
  what CSS can fetch). Links keep `href` (http, https, mailto).
- `remote` = the cleaned HTML still names an http(s) picture, font or
  background — read as the engine reads it (entities undone, CSS escapes
  and line continuations decoded, the spaces a URL parser drops skipped).
  It only decides whether the "Pictures are hidden" bar is offered.
- **Pictures load only when the person said so**: Show for this message,
  Always for this sender, or `remote_images = always`. Never because
  `remote` is false — a text scan can miss what the engine still fetches
  (0.1.0 did: `url(\68ttp://…)`, `src=" http://…"`, `url("\⏎http://…")`
  loaded unasked; fixed in 0.1.1). A mail called local gets `img-src
  data:` like any other.
- The window shows the HTML in `<iframe sandbox="allow-same-origin"
  srcdoc=…>` — **never `allow-scripts`** — with its own CSP meta first in
  the document: `default-src 'none'; style-src 'unsafe-inline'; img-src
  data:` (plus `https: http:` only when the person allowed pictures);
  `font-src data:`.
  The parent catches clicks inside the frame (same origin, no script in
  it): http(s) → `open_link`, `mailto:` → compose, anything else nothing.
  The app's own CSP (`tauri.conf.json`) is the outer limit: it already
  allows `img-src https:` and `frame-src 'self'` for this.

### 4.6 What it takes on trust, and what it doesn't

- Passwords and tokens stay in Rust memory: never sent to the window, never
  logged, never on a command line, never on disk.
- Ids from the window are checked: an `account` must be one in the list, a
  `folder` one of its folders, an IMAP id digits only, a Gmail id
  `[0-9a-f]{1,32}`.
- Attachments go out only by token (a file the picker or a drop gave).
  Opening one writes it under `$XDG_CACHE_HOME/ewe-mail/open/<random>/` with
  a cleaned file name (no `/`, no leading `.`) and mode 0600; types that
  run (`.desktop`, `.sh`, `.exe`, `.AppImage`, `application/x-executable`,
  `x-shellscript`, `x-desktop`, `x-msdownload`, `.jar`, `.py`) are Save-only.
- Every network operation has a time limit (connect 15 s, a command 60 s,
  sending 120 s); a hung server is an error on the page.
- Nothing goes through a shell; tools run with argument lists.

### 4.7 What it keeps

- The cache: `$XDG_CACHE_HOME/ewe-mail/mail.sqlite` — rows (the list's
  fields), the Gmail `historyId` / IMAP `UIDVALIDITY` + highest UID per
  folder, the last 500 opened messages' parsed form, people seen (for
  `suggest`), trusted senders. It is a cache: deleting it loses nothing but
  time. An account that left the list has its rows deleted at the next
  start. A `UIDVALIDITY` change drops that folder's rows.
- `conversations` answers from the cache at once when there is one
  (`source: "cache"`), refreshes in the background, then emits `changed`;
  with no cache it fetches live. Offline: the cache with `offline: true`.
- Settings in ewe.conf through `ewe-conf` (rule 1), domain **`[mail]`**
  (store-only, §5.3): `mail.remote_images` = ask | always (default ask),
  `mail.mark_read` = open | manual (default open),
  `mail.signatures."<email>"` = text. Nothing secret.

### 4.8 The command line (rule 5)

`--version`, `--status` and `--inbox` print one JSON line and exit 0;
none opens a window. `--status` is `{ok, accounts: [{id, kind, email, state,
can_send}]}` from the tools alone (no network). `--inbox [--limit N]` (N
1–50, default 10) is the Mail plugin's source (§6): every account's inbox
looked at now — Gmail by its history (one request when nothing moved), IMAP
by the inbox's newest window — then read from the cache the window shares:

```js
{ ok: true, unread: 3,                       // the inboxes' unread, summed
  accounts: [{ id, kind, email, name, state, message, can_send, unread,
               host?, user? }],              // host/user: IMAP accounts only
  google: { client, signed_in, mail },
  list: [{ account, folder, id, thread, from, subject, snippet, date, unread }],
                                             // newest first; id = the thread's newest message
  fetched_at: 1764230000000 }
```

Whatever goes wrong is said in the JSON (`{ok: false, error, message}`), a
hung server costs that account its fresh look (30 s), never the answer (50 s
in all). `tests/smoke.sh` checks all three verbs; `tests/mail.sh` runs
`--inbox` against the stand-ins.

---

## 5 · The core and ewe Sync (owner: the core agent)

### 5.1 `ewe-mail` — many accounts

`[accounts.mail]` becomes a **list of records** (`[[accounts.mail]]`). A
single table (what 0.50 writes) still reads as a list of one, and the next
write turns it into a list. A record:

```toml
[[accounts.mail]]
email = "me@example.org"        # the id is "imap:" + email (lowercase)
name = "Me Myself"              # the From name (may be "")
host = "imap.example.org"       # incoming — the old key names stay
port = 993
starttls = false
user = "me@example.org"
smtp_host = "smtp.example.org"
smtp_port = 465
smtp_security = "tls"           # tls (implicit) | starttls
smtp_user = "me@example.org"    # omitted = user
```

Passwords stay in the keyring: `service ewe-mail host <host> user <user>`
(as today); a different SMTP password, when one is given, under `service
ewe-mail host <smtp_host> user <smtp_user>`.

Verbs (all JSON, exit 0):

| verb | does | prints |
|---|---|---|
| `accounts` | — | `{ok, accounts: [{id, email, name, host, port, starttls, user, smtp_host, smtp_port, smtp_security, smtp_user, keyring: bool}]}` |
| `login <host> <user> [--port N] [--starttls] [--email E] [--name N] [--smtp-host H] [--smtp-port N] [--smtp-security tls\|starttls] [--smtp-user U]` | password on stdin line 1; an optional line 2 = a different SMTP password. Tests IMAP **and** SMTP (EHLO + AUTH, no mail sent) before storing anything; adds, or replaces the record with the same id. `--email` defaults to `user` when it has an `@`. Without `--smtp-host`: autoconfig's answer for the domain, else `smtp.` + the host minus `imap.` | `{ok, account: {…as above}}` or `{ok: false, error: "auth-failed"\|"smtp-auth-failed"\|"network"\|"smtp-network"\|…, message}` |
| `logout [<id>]` | removes that account (keyring + record). No id: with one account, that one; with several, `{ok:false, error:"which"}` | `{ok}` |
| `set <id> name <value>` | the From name (no secret) | `{ok}` |
| `status` | **unchanged fields** for the first account (configured, host, user, port, starttls, keyring) + `count` | as today + `count` |
| `unseen [--limit N] [--account ID \| --all]` | default the first account (unchanged); `--all` sums every account and merges the rows newest first, each row with `account` | as today (+ `account` per row with `--all`, + `accounts: [{id, unread, error?}]`) |
| `autoconfig <email>` | the servers for an address: a built-in table (gmail, outlook/hotmail/live, yahoo, icloud, fastmail, gmx, mail.ru, yandex, zoho, proton bridge = none), then Mozilla's ISPDB (`https://autoconfig.thunderbird.net/v1.1/<domain>`), then `https://autoconfig.<domain>/mail/config-v1.1.xml`, then a guess (`imap.<domain>`/`smtp.<domain>`) — 10 s total | `{ok, source: "builtin"\|"ispdb"\|"domain"\|"guess", imap: {host, port, security}, smtp: {host, port, security}, user: "email"\|"local", note: ""}` — `note` for providers that want an app password (gmail, yahoo, icloud, outlook) |

Tests extend `tests/ewe-mail-test.sh` + `tests/mock-imap.py`, and add a
loopback SMTP mock (`tests/mock-smtp.py`, AUTH PLAIN/LOGIN). Every test
runs in a sandbox (XDG_* in a temp dir, `EWE_MAIL_FAKE_KEYRING`,
`EWE_MAIL_INSECURE=1`) — never the real ewe.conf or keyring.

### 5.2 `ewe-auth` — the Gmail scope

- `MAIL_SCOPE` for personal clients (`ewe`, `legacy`, `env`) becomes
  **`https://www.googleapis.com/auth/gmail.modify`** (read, label, archive,
  trash, send — no permanent delete). The shipped project client keeps
  `gmail.readonly` behind `--with-mail` (restricted-tier rules, unchanged).
- The scopes Google granted are recorded (non-secret) in `auth.json` as
  `scopes` at login and refreshed from each token response's `scope`.
- `status` adds `scopes: [...]` and `mail: "none" | "read" | "full"`
  (`full` = gmail.modify or mail.google.com; `read` = gmail.readonly only).
  Unknown (an old auth.json) → `"read"` if signed in.
- Reconnecting in ewe Sync (Disconnect → Connect, or a new "Allow sending"
  button) is how an existing user gets `full`.

### 5.3 `ewe-conf` — two store-only domains

`_domain`: `accounts` → `"accounts"`, `mail` → `"mail"`, both applying
nothing (like `safe` and `companion`) — a mail setting must never rebuild
the theme or reload Hyprland. `SECTION_NOTES` for `accounts.mail` and
`mail`. `docs/EWE-CONF.md` documents both (it lacked `accounts.mail`).

### 5.4 ewe Sync's Mail page (repo `ewe-sync`)

- A list of accounts (email, name, servers, keyring state), each with
  Change… / Remove… (asks first, naming it); **Add account** opens the
  sheet.
- The sheet is email-first: Email + Password → `ewe-mail autoconfig` fills
  the servers (shown folded under "Servers", editable: incoming host/port/
  security, outgoing host/port/security, user) → Name → Add (the CLI tests
  both servers). A Gmail address gets a hint: "Gmail works best through the
  Google page — no app password" with a button to the Google page; the
  provider `note` shows when there is one.
- The Google page gains the Gmail permission line: `mail` read →
  "Read only — reconnect to send" with a Reconnect button.
- Its dev mock gets the same states.

**CHANGED (core)** — what the shipped `ewe-mail` / `ewe-auth` do beyond or
differently from §5 (2026-11-27, branch `feat/ewe-mail-accounts`):

- **`login` without `--smtp-host`** (the installed ewe Sync's call) must keep
  working: SMTP is autoconfig's answer (when `--email` is known and its IMAP
  host matches), else the guess; a SMTP test that fails then does **not**
  stop the login — the account is stored and the answer carries
  `smtp: {ok:false, error:"smtp-auth-failed"|"smtp-network", message}`. With an
  explicit `--smtp-host` a failing SMTP test refuses the login (as §5.1).
  The answer also keeps the old top-level `host, user, port, starttls`.
- **Accounts without an address** (old records, user like `tester`):
  `email` is `""` and the id is `imap:<user>@<host>`.
- **`accounts[].smtp_user`** is always the effective user (the IMAP `user`
  when the record omits it); `smtp_*` of an old record are guessed (no network).
- **`logout <id>`** unknown id -> `{ok:false,error:"not-found"}`; several
  accounts and no id -> `{ok:false,error:"which",accounts:[ids]}`; none -> `{ok:true}`.
- **`unseen`**: every answer has `account` (id) at the top level; `--all`
  adds `accounts:[{id, unread, error?, message?}]` and succeeds when any
  account answered (all failed -> `{ok:false}` + `accounts`). Unknown
  `--account` -> `not-found`. `list` is capped at `--limit` after merging.
- **`autoconfig`**: Proton returns `source:"builtin"` with empty hosts
  (`imap.host == ""`) and a note (no server to reach); bad address ->
  `{ok:false,error:"bad-email"}`. `security` is `tls` | `starttls`. Test
  overrides: `EWE_MAIL_ISPDB` (base URL) and `EWE_MAIL_AUTOCONFIG_URL`
  (template with `{domain}`).
- **`ewe-auth status`** reports `scopes: []` when unknown (and `mail: "read"`
  when signed in); `mail: "none"` when signed out or no mail scope granted.
- **Store**: `[[accounts.mail]]` is written by `ewe-conf set accounts.mail
  '<json list>'`; a short list may be emitted as an inline array, which reads
  the same.

---

## 6 · The plugin (`ewe.mail` 2.0.0)

Owner (2026-11-27, "email plugin should be using ewe mail as source"): the
plugin's one source is ewe Mail, preinstalled with ewe from 0.51.

- It runs `ewe-mail-app --inbox --limit 10` (§4.8) every 2 min (5 on
  battery), on a stale Quick settings, when ewe.conf or `auth.json` changes,
  after a resume — and no longer polls Gmail (History API, its own token
  plumbing) or IMAP (`ewe-mail unseen`). One engine, one cache, one Gmail
  poller; no token or password in the shell.
- Rows and new-mail notifications open `ewe-mail-app --open <account>
  <folder> <id>`; the head button is "Open ewe Mail"; "Reconnect Google"
  (`ewe-sync --pane google`) shows while a Gmail account is `scope`.
- `mail status` keeps the 1.x field set and order; the values come from
  ewe Mail's accounts. Notifications once per `account/id`; 2.0's first look
  marks what is there as seen (no storm on upgrade).
- Without ewe Mail (it is a dependency of ewe, but a plugin can outlive a
  removal) the page says so and offers nothing else.

---

## 7 · Testing and running

- `npm test` (node --test, plain functions in `src/lib/*.js`), `npm run
  build`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test`, `tests/smoke.sh` (release binary), `tests/mail.sh` (the
  backend against `tests/standin/` — a loopback IMAP + SMTP server and a
  fake Gmail API + fake `ewe-auth`/`ewe-mail` on a temp `EWE_REPO`).
- **Never** against the owner's real mail, ewe.conf, keyring or Google
  account in automated tests. A live run against real mail is the owner's
  call, made by hand.
- UI work: `npm run dev`, then `http://localhost:5178/?mock=1`.

## 8 · Status

| part | owner | state |
|---|---|---|
| skeleton (build, launch args, theme, icon, packaging) | orchestrator | done 2026-11-27 |
| backend §4 | backend agent + orchestrator | built 2026-11-27 — all of §3.2/§3.3; unit tests, `tests/mail.sh` (IMAP + SMTP + Gmail stand-ins) and `tests/smoke.sh` green; the agent stopped at its usage limit, the orchestrator finished the gate (attachment names, content-sniffed Save-only, Tauri 2.12) |
| window §3.4 + dev mock | window agent | built 2026-11-27: rail, list, reading pane (sandboxed HTML frame), compose + inline reply/forward, settings, keys, undo move/send, local drafts; `npm test` + `npm run build` green; run inside Tauri 2026-11-27 (headless cage against the stand-ins; four fixes, commit 34c1b4c) |
| core §5.1–5.3 | core agent | built 2026-11-27 — `ewe` branch `feat/ewe-mail-accounts` (d3cabb9 ewe-auth, 15ee36d ewe-conf, a2fd16b ewe-mail); `tests/ewe-mail-test.sh`, `ewe-auth-test.sh`, `ewe-conf-*` green |
| ewe Sync §5.4 | core agent | built 2026-11-27 — `ewe-sync` branch `feat/mail-accounts` (07333ea, 8982205, 7410c22); build, clippy, cargo test green |
| plugin §6 | orchestrator | 2.0.0 built 2026-11-27 — `ewe-plugin-mail` branch `feat/ewe-mail-app` (abcbb6d): ewe Mail is the one source; checked in the nested shell (envelope, page, a notification, status); vendored into `ewe` `feat/ewe-mail-accounts` |
| preinstalled (ewe 0.51) | orchestrator | `ewe` depends on `ewe-mail`, phase 20 installs it, the mailto: default (ae6faeb); `ewe-repo` `feat/ewe-mail` carries the package; Komble `feat/ewe-mail` names and finds it; website `feat/ewe-mail` |
| vault | orchestrator | written 2026-11-27 — `project-map` branch `docs/ewe-mail` (a4d643b), decision 83, vault-check green |
| release | orchestrator | waits: after the 0.50.2-beta wave and ISO; GitHub repo and its visibility are the owner's call |
