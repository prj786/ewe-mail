# ewe Mail — the reference scenes

The reference shots of ewe Mail 0.1.0-beta (Tauri + Svelte) from its dev mock, for the
libewe port (`docs/MAIL-LIBEWE.md`, phase 0). The native app's `--shot=<scene>` sets
up the same state from the same data and is compared with `<scene>-dark.png` /
`<scene>-light.png` side by side. Made by `scripts/mock-shots.sh` (this file is its
`--list`; do not edit it by hand: change the scene table and run
`scripts/mock-shots.sh --list > scripts/scenes.md`).

## How every shot is taken

- **Window**: 1180×760 (the Tauri window's inner size) unless the name ends in
  `-w<W>` (W×760). Below 980 px one pane at a time (an open conversation or a new
  message replaces the list, a back arrow shows); below 720 px the rail is icons only.
- **Themes**: `ewe-dark` and `ewe-light` — the `theme_tokens` reply is the real
  `ewe-theme show ewe` output for Ewe Dark / Ewe Light (default accent, no
  accessibility modes), from the ewe checkout, applied by `src/lib/theme.js`.
- **Clock**: 2026-12-13 10:30:00 local, frozen (`Date` replaced before the page's
  scripts run; `Date.now()` is always 1797143400000), `TZ=Asia/Tbilisi` (UTC+4),
  `LANG=en_US.UTF-8` (12-hour times: "07:18 AM"). The mock makes every date relative
  to now, so a message 14 minutes old is 10:16 AM and its row says "14 min".
- **URL**: `/?mock=1&still&scheme=ewe-<theme>` plus the scene's query. `still`: no
  transitions or animations (spinners stand still, a toast's timer bar stays full) and
  no scripted new mail.
- **Version line**: the rail's foot shows "ewe Mail 0.1.0-beta", as the released app does
  (the shooter answers `plugin:app|version`; nothing else of Tauri exists).
- **No network**: the page reaches only the Vite server; remote pictures
  (img.woolweekly.example, cdn.airways.example) are never fetched.
- **Fonts**: Geist, Geist Mono and Lucide from `src/assets`; Georgian falls back to
  the system's face (fontconfig).
- A scene is shot once the page stopped changing for 2 s; nothing is focused or
  hovered unless the scene says so.

## The mock's data (`src/lib/devmock.js`)

Accounts (both `state: ok`, `can_send: true`):

| id | kind | email | name |
|---|---|---|---|
| `google:ana.beridze@gmail.com` | gmail | ana.beridze@gmail.com | Ana Beridze |
| `imap:ana@lomidze.studio` | imap | ana@lomidze.studio | Ana Beridze |

Folders: Gmail `INBOX` Inbox, `STARRED` Starred, `SENT` Sent, `DRAFT` Drafts, `ALL`
All mail, `SPAM` Spam, `TRASH` Trash, `IMPORTANT` Important (not in the rail),
`Label_12` Receipts, `Label_14` Travel, `Label_15` 2026 (depth 1); work `INBOX` Inbox,
`Sent`, `Drafts`, `Archive`, `Junk` (spam), `Trash`, `Clients`, `Clients/Lomidze`
Lomidze (depth 1), `Newsletters`. Unread counts follow the mail.

Conversations in the inboxes (thread id · folder · subject · newest message's age · marks):

| thread | account · folder | subject | newest | marks |
|---|---|---|---|---|
| `t-dinner` | Gmail · INBOX | Dinner on Friday (3 messages: Nino, Ana, Nino) | 14 min | unread (the newest, cc Dato) |
| `w-invoice` | work · INBOX | Invoice 0412 — October | 55 min | unread, Lomidze-Studio-0412.pdf |
| `t-wool` | Gmail · INBOX | The Wool Weekly — issue 42 | 3 h 12 min | unread, HTML, remote pictures, unsubscribe |
| `t-order` | Gmail · INBOX (+ Label_12) | Your order has shipped | 7 h | HTML (data: picture), invoice-48213.pdf |
| `w-lunch` | work · INBOX | Lunch? | 8 h | |
| `w-wifi` | work · INBOX | Studio Wi‑Fi password changes on Monday | 1 d 30 min | |
| `t-lake` | Gmail · INBOX | Photos from the lake | 1 d 3 h | starred, 3 pictures attached |
| `t-flight` | Gmail · INBOX (+ Label_14) | Booking confirmed — TBS → KUT, 5 December | 2 d 5 h | HTML, remote picture, e-ticket-A7K2QX.pdf |
| `w-drawings` | work · INBOX | Second version of the drawings (4 messages) | 2 d 8 h | vake-v2.pdf |
| `t-alert` | Gmail · INBOX | Security alert | 3 d 1 h | HTML, unsubscribe (mailto:) |
| `t-gh` | Gmail · INBOX | [prj786/ewe-os] Release 2026.11 published | 4 d 2 h | plain text with links |
| `t-mariam` | Gmail · INBOX | ბათუმიდან | 5 d 7 h | starred, Georgian |
| `t-long` | Gmail · INBOX | Re: The garden plan | 6 d 9 h | long plain text, quotes |
| `t-fill-0`…`t-fill-51` | Gmail · INBOX | eight filler subjects in turn | 7 d … 58 d | (a second page) |

All inboxes lists 65 conversations, 50 a page. Settings: remote_images "ask",
mark_read "open", one signature (ana@lomidze.studio: "Ana Beridze⏎Lomidze Studio ·
Tbilisi").

## What the set-up words mean

- **openRow(the row whose thread is X)**: the row of the list as shown (All inboxes
  unless the scene chose a folder) whose `thread` is X, opened as a click on it does:
  `thread` is read; mark_read is "open", so its unread messages are marked read; the
  mock's change events make the list, the folder counts and the thread be read again.
  The shot waits for all of that.
- **selectFolder(account, id)**: a click on that folder in the rail.
- **setQuery(q)**: the search field's input; the list is read again 250 ms later.
- **`<command>` answers / fails / never answers**: the mock's answer to that backend
  command (`src/lib/api.js`, PLAN §3.2) is replaced for the scene, before the page
  starts; every other command is the mock's own.

## The scenes

| scene | URL query | on screen | set-up (data, state, clicks) |
|---|---|---|---|
| `inbox` | — | All inboxes (both accounts, newest first: Nino's "Dinner on Friday" 14 min ago on top), nothing open: "Choose a conversation" with New message; the rail with Compose, All inboxes (unread badge), both accounts' folders, Settings and "ewe Mail 0.1.0-beta" | none: the mock as it boots |
| `starting` | `slow=accounts` | Before the accounts answer: the large spinner and "Reading your accounts…" in the pane; the rail without accounts | `accounts` never answers (`slow=accounts`) |
| `failed` | — | The accounts could not be read: "Couldn’t read the accounts", "The mail tools didn’t answer." and Try again | `accounts` fails with the error "The mail tools didn’t answer." (boot's own read) |
| `empty` | `scene=empty` | No accounts: "No mail accounts yet" with Connect Google, Add a mail account and "I’ve added one"; the rail has Compose (disabled) and Settings only | `scene=empty`: `accounts` answers no accounts, google { client: false, signed_in: false, mail: none }, sync_app true |
| `empty-nosync` | `scene=empty` | No accounts and no ewe Sync: both buttons disabled and "ewe Sync isn’t installed. Install it with Komble, then come back." | `scene=empty`, and the `accounts` answer has `sync_app: false` |
| `one` | `scene=one` | One account (Gmail): All inboxes over its folders, no second account; the list subtitle is empty | `scene=one`: only google:ana.beridze@gmail.com |
| `scope` | `scene=scope` | Gmail read-only: the info banner "Reconnect Google in ewe Sync to send and organise mail." with Reconnect Google; the rail says "Read-only" under the Gmail address | `scene=scope`: the Gmail account is { state: scope, can_send: false, message: "Reconnect Google in ewe Sync to send and organise mail." }, google.mail = read |
| `offline` | `scene=offline` | Both accounts offline: one banner "Offline · Showing what was here last.", the list's note "Offline — showing what was here last", "Offline" under each address | `scene=offline`: both accounts { state: offline, message: "Showing what was here last." }; `conversations` answers source cache, offline true |
| `auth` | — | The work account needs signing in again: the warning banner "Sign in again for ana@lomidze.studio" with Open ewe Sync; "Sign in again" under the address | `accounts` (and `refresh_accounts`) answer the imap:ana@lomidze.studio account with { state: "auth", message: "" } |
| `error-account` | — | The work account isn't answering: the danger banner "imap.lomidze.studio isn’t answering." with Try again; "Not answering" under the address | `accounts` (and `refresh_accounts`) answer the imap:ana@lomidze.studio account with { state: "error", message: "imap.lomidze.studio isn’t answering." } |
| `list-loading` | `slow=conversations` | The list before it is read: "Reading mail…" with a spinner under the search field; the rail's folders are there | `conversations` never answers (`slow=conversations`) |
| `folders-loading` | `slow=folders` | The rail before the folders are read: "Reading folders…" under each address; the list is read | `folders` never answers (`slow=folders`) |
| `folder` | — | The work account's Inbox: title "Inbox", subtitle ana@lomidze.studio, its four conversations (Giorgi's unread invoice on top) | selectFolder("imap:ana@lomidze.studio", "INBOX") (= a click on that Inbox in the rail) |
| `folder-labels` | — | A Gmail label: "Receipts" (Label_12) with its one conversation, "Your order has shipped" | selectFolder("google:ana.beridze@gmail.com", "Label_12") |
| `folder-empty` | — | An empty folder: Gmail's Drafts, "Nothing in Drafts" / "Messages moved here will be listed." | selectFolder("google:ana.beridze@gmail.com", "DRAFT") |
| `inbox-empty` | — | All inboxes with nothing in them: "Inbox is empty" / "New mail shows up here as it arrives." with Write a message; the rail's counts are the mock's | `conversations` for All inboxes (no account in the call) answers { rows: [], cursor: null, source: "live", offline: false }; folder lists unchanged |
| `search` | — | Search: "dinner" in the field (not focused), the one match with the word lit (mark) in its subject | setQuery("dinner") (the search field's input handler), All inboxes |
| `search-none` | — | Search that finds nothing: "Nothing matches “zzzz”" / "Try another word, or a sender’s name."; the clear button in the field | setQuery("zzzz") |
| `more` | — | The list scrolled to its end: the 50th row and "Load more" (65 conversations, 50 a page) | the list (.split__scroll) scrolled to its end (scrollTop = scrollHeight) |
| `row-hover` | — | The pointer over the 2nd row (Giorgi's "Invoice 0412 — October", w-invoice): its hover fill and its quick actions (Archive, Delete, Mark read, Star) where the time was | a real pointer at the middle of the 2nd row of All inboxes |
| `thread` | — | "Dinner on Friday" open (t-dinner, Gmail Inbox, 3 messages): the header with Archive, Delete, Star, More; the two older messages folded to a line, Nino's newest open (to me, cc Dato); Reply, Reply all, Forward; its row selected and now read | openRow(the row whose thread is "t-dinner") (= a click on it); mark_read is "open", so its unread message is marked read and the list and thread are read again |
| `thread-expanded` | — | The same, the first message (Nino, "Are we still on for Friday?…") unfolded too | as `thread`, then toggleExpanded(the first message) (= a click on its folded header) |
| `thread-details` | — | The newest message's "to me, cc Dato Gelashvili" line clicked: the details grid (From, To, Cc, Date, Subject) under its header | as `thread`, then a click on the newest message's "to …" button (.message__to) |
| `thread-menu` | — | The conversation header's More menu open: Star, Mark unread, Mark as spam, then Move to Spam, Trash, Receipts, Travel, 2026 (focus on the first item, no ring: as after a mouse click). As 0.1.0-beta really draws it: the menu is NOT floating — no CSS gives .menu-floating a position, so it sits in the header's flow, the header grows to its height and the labels are centred (Menu.svelte's menu-floating / menu-button classes are styled nowhere) | as `thread`, then a click on the header's More (⋯) button |
| `message-menu` | — | The open message's own More menu: Reply all, Forward, Star, Mark unread (focus on the first item, no ring). As 0.1.0-beta draws it: in the message header's flow, not floating (see `thread-menu`): the header grows, the sender's name and address are cut short | as `thread`, then a click on the newest message's More (⋯) button |
| `html` | — | "The Wool Weekly — issue 42" open (t-wool): the "Pictures are hidden" bar with Show and "Always for The Wool Weekly", the HTML body on white paper with its two web pictures kept as blank boxes of their declared size | openRow(the row whose thread is "t-wool") |
| `html-pictures` | — | The same after Show: no bar; the web pictures are asked for and — no network here — show broken (their alt text); the layout is the one with pictures allowed | as `html`, then a click on the bar's Show (showPictures(the message)) |
| `html-receipt` | — | "Your order has shipped" open (t-order): a receipt in HTML with its data: picture (the parcel), the table and a link; the invoice-48213.pdf chip (84 KB) | openRow(the row whose thread is "t-order") |
| `html-flight` | — | "Booking confirmed — TBS → KUT, 5 December" open (t-flight): the pictures bar (its logo is a web picture), the booking card on paper, the e-ticket-A7K2QX.pdf chip | openRow(the row whose thread is "t-flight") |
| `plain-long` | — | "Re: The garden plan" open (t-long): a long plain-text message with "> " quoted lines | openRow(the row whose thread is "t-long") |
| `attachments` | — | "Photos from the lake" open (t-lake, starred): three picture chips (IMG_2041.jpg 3.4 MB, IMG_2044.jpg 3 MB, IMG_2052.jpg 4.1 MB) with Open and Save | openRow(the row whose thread is "t-lake") |
| `georgian` | — | "ბათუმიდან" open (t-mariam, starred): Georgian subject, sender and text (the system's Georgian face; Geist has none) | openRow(the row whose thread is "t-mariam") |
| `link-plain` | — | The GitHub release mail open (t-gh, "[prj786/ewe-os] Release 2026.11 published"): plain text with its address made a link | openRow(the row whose thread is "t-gh") |
| `thread-loading` | `slow=thread` | A conversation being opened: its header with the subject from the row (no message count) and "Opening…" with a spinner; its row selected | `thread` never answers (`slow=thread`); openRow(the row whose thread is "t-dinner") |
| `thread-error` | `scene=offline` | Offline, The Wool Weekly opened: "Couldn’t open this conversation" / "Offline — this message isn’t in the cache yet." with Try again, under the offline banner | `scene=offline` (the mock's `thread` fails for t-wool offline); openRow(the row whose thread is "t-wool") |
| `toast-archived` | — | "Dinner on Friday" archived from the list: its row gone, the rail's counts follow (Gmail Inbox 1, All mail 1: the mock files it there unread), the toast "Archived · Dinner on Friday" with Undo and close at the bottom (its timer bar held full: `still` stops the animation) | archiveRow(the row whose thread is "t-dinner") (= its row's Archive button): `move_to` to "archive" (Gmail: All mail) |
| `drafts` | `keepdrafts` | Nothing open, two unsent drafts under "Choose a conversation": "Saturday" (To Nino Abashidze · 25 min) and "Studio key" (To Salome Kiknadze · Yesterday), each with Discard | local storage "ewe-mail.drafts" holds two drafts before the page starts (`keepdrafts` keeps them): { id: "d-shot-1", mode: "new", account: "google:ana.beridze@gmail.com", to: [Nino Abashidze <nino@example.org>], subject: "Saturday", text: "Nino,⏎⏎Are you around on Saturday? Dato has the boat from nine.⏎⏎", saved: 10:05 today } and { id: "d-shot-2", mode: "new", account: "imap:ana@lomidze.studio", to: [Salome Kiknadze <salome@lomidze.studio>], subject: "Studio key", text: "Salome, I left the key with Giorgi.⏎⏎Ana", saved: 18:40 yesterday }; cc, bcc, attachments empty, reply null, forward false |
| `compose` | `view=compose` | A new message in the pane: From (two accounts can send: Gmail chosen), To with Nino's chip, Cc / Bcc, Subject "Saturday", the text, Send, attach, "Ctrl+Enter sends", Discard | `view=compose`: startCompose({ to: [Nino Abashidze <nino@example.org>], subject: "Saturday", text: "Nino,⏎⏎Are you around on Saturday? Dato has the boat from nine.⏎⏎" }) once the list is read (From: the first account that can send, Gmail, no signature) |
| `reply` | — | Reply under "Dinner on Friday": the thread scrolled to the reply form (To Nino, Subject "Re: Dinner on Friday", the quoted message, the cursor in the text) | as `thread`, then replyTo(the newest message, "reply") (= its Reply button) |
| `replyall` | — | Reply all under "Dinner on Friday": To Nino, Cc Dato | as `thread`, then replyTo(the newest message, "replyAll") |
| `forward` | — | Forward under "Dinner on Friday": To empty, Subject "Fwd: Dinner on Friday", the forwarded message, "The original message’s attachments go along." | as `thread`, then replyTo(the newest message, "forward") |
| `compose-rich` | — (0.3.0) | `compose` with bold, italic, a link and both lists, the formatting toolbar over the foot | the scene's draft and its marks |
| `compose-link` | — (0.3.0) | `compose-rich` with the link row open on "the pier" | as `compose-rich`, then Ctrl+K |
| `compose-suggest` | — | A new, empty message with "ni" typed in To (focused): the suggestion list under it (Nino Abashidze, nino@example.org) | startCompose() (= Compose in the rail), then the To field typed "ni" (`suggest` answers the mock's people matching "ni") |
| `settings` | `view=settings` | Settings: Reading (Always show pictures off, Mark as read when opened on), Signatures (the work account's two lines), Accounts (Gmail and IMAP, Connected), Keys | `view=settings`: the route is "settings" (= Settings in the rail) |
| `inbox-w900` | — | `inbox` in a 900×760 window — as 0.1.0-beta really draws it: the list alone does not fit the pane (.split__list is flex: 1 with min-width auto, so the unwrapped snippets make it ~1230 px wide; the pane clips it): the times, the search field's right end and the pane's right border are cut off, no snippet ellipsis | as `inbox` |
| `thread-w900` | — | `thread` in a 900×760 window — the conversation replaces the list, a back arrow before the subject | as `thread` |
| `html-w900` | — | `html` in a 900×760 window — the conversation replaces the list, a back arrow before the subject | as `html` |
| `compose-w900` | `view=compose` | `compose` in a 900×760 window — the new message replaces the list; "Ctrl+Enter sends" is hidden below 980 px | as `compose` |
| `inbox-w700` | — | `inbox` in a 700×760 window — as 0.1.0-beta really draws it: the list alone does not fit the pane (.split__list is flex: 1 with min-width auto, so the unwrapped snippets make it ~1230 px wide; the pane clips it): the times, the search field's right end and the pane's right border are cut off, no snippet ellipsis — the rail icons only (badges on the icons) | as `inbox` |
| `thread-w700` | — | `thread` in a 700×760 window — the rail icons only; the conversation replaces the list, a back arrow | as `thread` |
| `empty-w700` | `scene=empty` | `empty` in a 700×760 window — the rail icons only | as `empty` |
| `settings-w700` | `view=settings` | `settings` in a 700×760 window — the rail icons only, Settings selected | as `settings` |
| `inbox-w560` | — | `inbox` in a 560×760 window — as 0.1.0-beta really draws it: the list alone does not fit the pane (.split__list is flex: 1 with min-width auto, so the unwrapped snippets make it ~1230 px wide; the pane clips it): the times, the search field's right end and the pane's right border are cut off, no snippet ellipsis — the rail icons only | as `inbox` |
| `thread-w560` | — | `thread` in a 560×760 window — the rail icons only; the conversation replaces the list, a back arrow | as `thread` |

53 scenes, each in dark and light: 106 shots.
