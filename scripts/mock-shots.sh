#!/usr/bin/env bash
# Every view and state of ewe Mail 0.1.0-beta, as its dev mock shows it
# (index.html?mock=1, src/lib/devmock.js), screenshotted in both themes at the
# Tauri window's size (1180×760), plus narrow windows (one pane at a time below
# 980 px, the rail icons only below 720). These are the reference shots: the
# libewe app's `--shot=<scene>` of the same scene is compared with them side
# by side (docs/MAIL-LIBEWE.md, phase 0).
#
#   scripts/mock-shots.sh <out-dir> [dark|light …]
#   scripts/mock-shots.sh --list            the scene list as Markdown (scripts/scenes.md)
#
# Files: <out-dir>/<scene>-<theme>.png and <out-dir>/shots.log (one JSON line
# per shot: settled = the page stopped changing in time). Every scene says
# what must be on the page (`expect`); a shot whose state did not come is
# taken once more in a fresh session, and the run fails if it still did not.
#
# MOCK_SCENES="thread html" shoots only those scenes (and adds to shots.log
# instead of starting it again). MOCK_STILL_FOR (seconds, default 2) is how
# long a page must not change before its shot; MOCK_SHOT_DEBUG=1 logs each
# change it waited out (<out-dir>/.cage-<theme>-<pass>.log). MOCK_PORT
# (default 5186) is the Vite dev server's port: one already listening there is
# used as it is, else one is started for the run (scripts/vite.mock.config.js:
# no file watching, no HMR) and stopped after it. The themes are shot one
# after the other (the machine is shared); MOCK_PARALLEL=1 shoots them side
# by side, one cage each.
#
# .dev-mock/ (git-ignored) is made the first time (MOCK_REFRESH=1 makes it
# again): the theme replies the mock serves (`ewe-theme show ewe` for Ewe Dark
# and Ewe Light, built from a throwaway XDG_CONFIG_HOME) from the ewe checkout
# next to this repo (EWE_DIR names another).
#
# Needs: `npm ci` (Vite), cage, grim, dbus-run-session, python3 with GTK 3 +
# WebKit2 4.1 (gi) and PIL. Nothing appears on the screen: every theme is one
# headless cage session with its own session bus, a private runtime dir and a
# throwaway HOME and XDG dirs, a clean environment, the clock pinned
# (2026-12-13 10:30:00, Asia/Tbilisi, frozen) and no network (the page reaches only the
# Vite server on 127.0.0.1) — no Tauri, nothing installed, read or changed
# anywhere. scripts/mock-shot.py is the shooter; its header says how and when
# a shot is taken.
set -euo pipefail
cd "$(dirname "$0")/.."
repo=$PWD

# ── the scenes ──────────────────────────────────────────────────────────────
# scene <name> <query> <on screen> <set-up> [js snippet …]
#   query:    the mock's URL parameters (`mock=1&still&scheme=ewe-<theme>`
#             are always there);
#   on screen / set-up: the two columns of scenes.md — what the shot shows,
#             and exactly what was changed and clicked to get there;
#   js:       run in order once the page is ready, 0.6 s apart; a Promise is
#             awaited; a snippet that throws fails the shot.
# pre <name> <js snippet …>: run before the page's own scripts (the back
#   end's answers changed before boot() reads them, drafts in local storage).
# expect <name> <js expression>: what must be true before the shot.
# hover <name> <js expression giving "x,y">: a real pointer goes there last.
# narrow <name> <width>: the same scene in a <width>×760 window, named
#   <name>-w<width>.
# The helpers (window.__shot, defined in mock-shot.py before the page runs):
#   answer/wrap/fail/account — the back end's answers; drafts — local storage;
#   ready/idle/row/open/folder/query/reply/expand/archive/compose — the page's
#   own state module (src/lib/state.svelte.js); el/click/clickText/has/count/
#   type/scrollEnd/inView/center/hovered — the DOM.
names=() queries=() descs=() setups=() scripts=() pres=() widths=() heights=()
declare -A expects=() hovers=() index=()
scene() {
  local n=$1 q=$2 d=$3 s=$4; shift 4
  index[$n]=${#names[@]}
  names+=("$n") queries+=("$q") descs+=("$d") setups+=("$s") widths+=(1180) heights+=(760) pres+=("")
  local js=""; for x in "$@"; do js+="$x"$'\x1f'; done
  scripts+=("$js")
}
pre() {
  local i=${index[$1]}; shift
  local js=""; for x in "$@"; do js+="$x"$'\x1f'; done
  pres[$i]=$js
}
expect() { expects[$1]=$2; }
hover() { hovers[$1]=$2; }
narrow() {
  local n=$1 w=$2 i=${index[$1]}
  local name="$n-w$w"
  index[$name]=${#names[@]}
  names+=("$name") queries+=("${queries[$i]}") scripts+=("${scripts[$i]}") pres+=("${pres[$i]}")
  descs+=("\`$n\` in a ${w}×760 window") setups+=("as \`$n\`") widths+=("$w") heights+=(760)
  [ -z "${expects[$n]:-}" ] || expects[$name]=${expects[$n]}
  [ -z "${hovers[$n]:-}" ] || hovers[$name]=${hovers[$n]}
}
G=google:ana.beridze@gmail.com
W=imap:ana@lomidze.studio
has() { echo "__shot.has('$1', /$2/)"; }
rows() { echo "__shot.count('.split__scroll .row')"; }
open() { echo "__shot.open('$1')"; }
idle='__shot.idle()'
frame='document.querySelector(".paper__frame")?.offsetHeight > 100'
thread_ok="$idle && $(has .convhead__name '^Dinner on Friday$') && __shot.count('.message') === 3"

# ── the window: starting, failing, no accounts, account states ──
scene inbox "" "All inboxes (both accounts, newest first: Nino's \"Dinner on Friday\" 14 min ago on top), nothing open: \"Choose a conversation\" with New message; the rail with Compose, All inboxes (unread badge), both accounts' folders, Settings and \"ewe Mail 0.1.0-beta\"" \
  "none: the mock as it boots"
expect inbox "$idle && $(rows) >= 20 && !__shot.app.open && $(has .ewe-empty__title 'Choose a conversation') && $(has .ewe-sidenav__version '0.1.0-beta')"
scene starting "slow=accounts" "Before the accounts answer: the large spinner and \"Reading your accounts…\" in the pane; the rail without accounts" \
  "\`accounts\` never answers (\`slow=accounts\`)"
expect starting "$(has .center__text 'Reading your accounts')"
scene failed "" "The accounts could not be read: \"Couldn’t read the accounts\", \"The mail tools didn’t answer.\" and Try again" \
  "\`accounts\` fails with the error \"The mail tools didn’t answer.\" (boot's own read)"
pre failed "__shot.answer('accounts', () => __shot.fail('The mail tools didn’t answer.'))"
expect failed "$(has .ewe-empty__title 'Couldn.t read the accounts') && $(has .ewe-empty__desc 'The mail tools didn.t answer')"
scene empty "scene=empty" "No accounts: \"No mail accounts yet\" with Connect Google, Add a mail account and \"I’ve added one\"; the rail has Compose (disabled) and Settings only" \
  "\`scene=empty\`: \`accounts\` answers no accounts, google { client: false, signed_in: false, mail: none }, sync_app true"
expect empty "$idle && $(has .ewe-empty__title 'No mail accounts yet') && $(has .ewe-btn 'I.ve added one')"
scene empty-nosync "scene=empty" "No accounts and no ewe Sync: both buttons disabled and \"ewe Sync isn’t installed. Install it with Komble, then come back.\"" \
  "\`scene=empty\`, and the \`accounts\` answer has \`sync_app: false\`"
pre empty-nosync "__shot.wrap('accounts', (r) => ({ ...r, sync_app: false }))"
expect empty-nosync "$idle && $(has .note 'ewe Sync isn.t installed')"
scene one "scene=one" "One account (Gmail): All inboxes over its folders, no second account; the list subtitle is empty" \
  "\`scene=one\`: only google:ana.beridze@gmail.com"
expect one "$idle && __shot.count('.rail__account') === 1 && $(rows) > 10"
scene scope "scene=scope" "Gmail read-only: the info banner \"Reconnect Google in ewe Sync to send and organise mail.\" with Reconnect Google; the rail says \"Read-only\" under the Gmail address" \
  "\`scene=scope\`: the Gmail account is { state: scope, can_send: false, message: \"Reconnect Google in ewe Sync to send and organise mail.\" }, google.mail = read"
expect scope "$idle && $(has .ewe-alert--banner 'Reconnect Google in ewe Sync') && $(has .rail__state 'Read-only')"
scene offline "scene=offline" "Both accounts offline: one banner \"Offline · Showing what was here last.\", the list's note \"Offline — showing what was here last\", \"Offline\" under each address" \
  "\`scene=offline\`: both accounts { state: offline, message: \"Showing what was here last.\" }; \`conversations\` answers source cache, offline true"
expect offline "$idle && $(has .ewe-alert--banner 'Offline') && $(has .listnote--state 'Offline')"
scene auth "" "The work account needs signing in again: the warning banner \"Sign in again for ana@lomidze.studio\" with Open ewe Sync; \"Sign in again\" under the address" \
  "\`accounts\` (and \`refresh_accounts\`) answer the imap:ana@lomidze.studio account with { state: \"auth\", message: \"\" }"
pre auth "__shot.account('$W', { state: 'auth', message: '' })"
expect auth "$idle && $(has .ewe-alert--banner 'Sign in again for ana@lomidze.studio') && $(has .rail__state 'Sign in again')"
scene error-account "" "The work account isn't answering: the danger banner \"imap.lomidze.studio isn’t answering.\" with Try again; \"Not answering\" under the address" \
  "\`accounts\` (and \`refresh_accounts\`) answer the imap:ana@lomidze.studio account with { state: \"error\", message: \"imap.lomidze.studio isn’t answering.\" }"
pre error-account "__shot.account('$W', { state: 'error', message: 'imap.lomidze.studio isn’t answering.' })"
expect error-account "$idle && $(has .ewe-alert--banner 'imap.lomidze.studio isn.t answering') && $(has .rail__state 'Not answering')"
scene list-loading "slow=conversations" "The list before it is read: \"Reading mail…\" with a spinner under the search field; the rail's folders are there" \
  "\`conversations\` never answers (\`slow=conversations\`)"
expect list-loading "$(has .listnote 'Reading mail') && !document.querySelector('.rail__loading') && __shot.count('.ewe-sidenav .ewe-navitem') > 10"
scene folders-loading "slow=folders" "The rail before the folders are read: \"Reading folders…\" under each address; the list is read" \
  "\`folders\` never answers (\`slow=folders\`)"
expect folders-loading "__shot.app?.listReady && !__shot.app.listBusy && __shot.count('.rail__loading') === 2 && $(rows) > 10"

# ── the list ──
scene folder "" "The work account's Inbox: title \"Inbox\", subtitle ana@lomidze.studio, its four conversations (Giorgi's unread invoice on top)" \
  "selectFolder(\"imap:ana@lomidze.studio\", \"INBOX\") (= a click on that Inbox in the rail)" \
  "__shot.folder('$W', 'INBOX')"
expect folder "$idle && $(has .listhead__title '^Inbox$') && $(has .listhead__sub 'ana@lomidze.studio') && $(rows) === 4"
scene folder-labels "" "A Gmail label: \"Receipts\" (Label_12) with its one conversation, \"Your order has shipped\"" \
  "selectFolder(\"google:ana.beridze@gmail.com\", \"Label_12\")" \
  "__shot.folder('$G', 'Label_12')"
expect folder-labels "$idle && $(has .listhead__title '^Receipts$') && $(rows) === 1"
scene folder-empty "" "An empty folder: Gmail's Drafts, \"Nothing in Drafts\" / \"Messages moved here will be listed.\"" \
  "selectFolder(\"google:ana.beridze@gmail.com\", \"DRAFT\")" \
  "__shot.folder('$G', 'DRAFT')"
expect folder-empty "$idle && $(has .ewe-empty__title 'Nothing in Drafts')"
scene inbox-empty "" "All inboxes with nothing in them: \"Inbox is empty\" / \"New mail shows up here as it arrives.\" with Write a message; the rail's counts are the mock's" \
  "\`conversations\` for All inboxes (no account in the call) answers { rows: [], cursor: null, source: \"live\", offline: false }; folder lists unchanged"
pre inbox-empty "__shot.answer('conversations', (a) => (a.account ? undefined : { rows: [], cursor: null, source: 'live', offline: false }))"
expect inbox-empty "$idle && $(has .ewe-empty__title 'Inbox is empty')"
scene search "" "Search: \"dinner\" in the field (not focused), the one match with the word lit (mark) in its subject" \
  "setQuery(\"dinner\") (the search field's input handler), All inboxes" \
  "__shot.query('dinner')"
expect search "$idle && $(rows) >= 1 && __shot.count('.split__scroll mark') >= 1 && document.querySelector('.listhead__search input').value === 'dinner'"
scene search-none "" "Search that finds nothing: \"Nothing matches “zzzz”\" / \"Try another word, or a sender’s name.\"; the clear button in the field" \
  "setQuery(\"zzzz\")" \
  "__shot.query('zzzz')"
expect search-none "$idle && $(has .ewe-empty__title 'Nothing matches')"
scene more "" "The list scrolled to its end: the 50th row and \"Load more\" (65 conversations, 50 a page)" \
  "the list (.split__scroll) scrolled to its end (scrollTop = scrollHeight)" \
  "__shot.ready()" "__shot.scrollEnd('.split__scroll')"
expect more "$idle && $(rows) === 50 && __shot.inView('.list__more') && $(has .list__more 'Load more')"
scene row-hover "" "The pointer over the 2nd row (Giorgi's \"Invoice 0412 — October\", w-invoice): its hover fill and its quick actions (Archive, Delete, Mark read, Star) where the time was" \
  "a real pointer at the middle of the 2nd row of All inboxes" \
  "__shot.ready()"
hover row-hover "__shot.center('.split__scroll .row', 1)"
expect row-hover "$idle && __shot.hovered('.split__scroll .row', 1)"

# ── a conversation ──
scene thread "" "\"Dinner on Friday\" open (t-dinner, Gmail Inbox, 3 messages): the header with Archive, Delete, Star, More; the two older messages folded to a line, Nino's newest open (to me, cc Dato); Reply, Reply all, Forward; its row selected and now read" \
  "openRow(the row whose thread is \"t-dinner\") (= a click on it); mark_read is \"open\", so its unread message is marked read and the list and thread are read again" \
  "$(open t-dinner)"
expect thread "$thread_ok && __shot.count('.message.is-open') === 1"
scene thread-expanded "" "The same, the first message (Nino, \"Are we still on for Friday?…\") unfolded too" \
  "as \`thread\`, then toggleExpanded(the first message) (= a click on its folded header)" \
  "$(open t-dinner)" "__shot.expand(0)"
expect thread-expanded "$thread_ok && __shot.count('.message.is-open') === 2"
scene thread-details "" "The newest message's \"to me, cc Dato Gelashvili\" line clicked: the details grid (From, To, Cc, Date, Subject) under its header" \
  "as \`thread\`, then a click on the newest message's \"to …\" button (.message__to)" \
  "$(open t-dinner)" "__shot.click('.message.is-last .message__to')"
expect thread-details "$thread_ok && !!document.querySelector('.message.is-last .message__details')"
scene thread-menu "" "The conversation header's More menu open: Star, Mark unread, Mark as spam, then Move to Spam, Trash, Receipts, Travel, 2026 (focus on the first item, no ring: as after a mouse click). As 0.1.0-beta really draws it: the menu is NOT floating — no CSS gives .menu-floating a position, so it sits in the header's flow, the header grows to its height and the labels are centred (Menu.svelte's menu-floating / menu-button classes are styled nowhere)" \
  "as \`thread\`, then a click on the header's More (⋯) button" \
  "$(open t-dinner)" "__shot.click('.convhead__actions [aria-haspopup=menu]')"
expect thread-menu "$thread_ok && $(has '[role=menu]' 'Mark as spam')"
scene message-menu "" "The open message's own More menu: Reply all, Forward, Star, Mark unread (focus on the first item, no ring). As 0.1.0-beta draws it: in the message header's flow, not floating (see \`thread-menu\`): the header grows, the sender's name and address are cut short" \
  "as \`thread\`, then a click on the newest message's More (⋯) button" \
  "$(open t-dinner)" "__shot.click('.message.is-last .message__actions [aria-haspopup=menu]')"
expect message-menu "$thread_ok && $(has '[role=menu]' 'Reply all')"
scene html "" "\"The Wool Weekly — issue 42\" open (t-wool): the \"Pictures are hidden\" bar with Show and \"Always for The Wool Weekly\", the HTML body on white paper with its two web pictures kept as blank boxes of their declared size" \
  "openRow(the row whose thread is \"t-wool\")" \
  "$(open t-wool)"
expect html "$idle && $(has .pictures 'Pictures are hidden') && $frame"
scene html-pictures "" "The same after Show: no bar; the web pictures are asked for and — no network here — show broken (their alt text); the layout is the one with pictures allowed" \
  "as \`html\`, then a click on the bar's Show (showPictures(the message))" \
  "$(open t-wool)" "__shot.clickText('.pictures .ewe-btn', /^Show\$/)"
expect html-pictures "$idle && !document.querySelector('.pictures') && $frame"
scene html-receipt "" "\"Your order has shipped\" open (t-order): a receipt in HTML with its data: picture (the parcel), the table and a link; the invoice-48213.pdf chip (84 KB)" \
  "openRow(the row whose thread is \"t-order\")" \
  "$(open t-order)"
expect html-receipt "$idle && $(has .ewe-file__name 'invoice-48213.pdf') && $frame"
scene html-flight "" "\"Booking confirmed — TBS → KUT, 5 December\" open (t-flight): the pictures bar (its logo is a web picture), the booking card on paper, the e-ticket-A7K2QX.pdf chip" \
  "openRow(the row whose thread is \"t-flight\")" \
  "$(open t-flight)"
expect html-flight "$idle && $(has .pictures 'Pictures are hidden') && $(has .ewe-file__name 'e-ticket-A7K2QX.pdf') && $frame"
scene plain-long "" "\"Re: The garden plan\" open (t-long): a long plain-text message with \"> \" quoted lines" \
  "openRow(the row whose thread is \"t-long\")" \
  "$(open t-long)"
expect plain-long "$idle && $(has .message__text 'The corner by the shed')"
scene attachments "" "\"Photos from the lake\" open (t-lake, starred): three picture chips (IMG_2041.jpg 3.4 MB, IMG_2044.jpg 3 MB, IMG_2052.jpg 4.1 MB) with Open and Save" \
  "openRow(the row whose thread is \"t-lake\")" \
  "$(open t-lake)"
expect attachments "$idle && __shot.count('.message__files .ewe-file') === 3"
scene georgian "" "\"ბათუმიდან\" open (t-mariam, starred): Georgian subject, sender and text (the system's Georgian face; Geist has none)" \
  "openRow(the row whose thread is \"t-mariam\")" \
  "$(open t-mariam)"
expect georgian "$idle && $(has .convhead__name 'ბათუმიდან')"
scene link-plain "" "The GitHub release mail open (t-gh, \"[prj786/ewe-os] Release 2026.11 published\"): plain text with its address made a link" \
  "openRow(the row whose thread is \"t-gh\")" \
  "$(open t-gh)"
expect link-plain "$idle && __shot.count('.message__text .message__link') >= 1"
scene thread-loading "slow=thread" "A conversation being opened: its header with the subject from the row (no message count) and \"Opening…\" with a spinner; its row selected" \
  "\`thread\` never answers (\`slow=thread\`); openRow(the row whose thread is \"t-dinner\")" \
  "__shot.open('t-dinner', false)"
expect thread-loading "$(has .conv__note 'Opening')"
scene thread-error "scene=offline" "Offline, The Wool Weekly opened: \"Couldn’t open this conversation\" / \"Offline — this message isn’t in the cache yet.\" with Try again, under the offline banner" \
  "\`scene=offline\` (the mock's \`thread\` fails for t-wool offline); openRow(the row whose thread is \"t-wool\")" \
  "$(open t-wool)"
expect thread-error "$idle && $(has .ewe-empty__title 'Couldn.t open this conversation')"
scene toast-archived "" "\"Dinner on Friday\" archived from the list: its row gone, the rail's counts follow (Gmail Inbox 1, All mail 1: the mock files it there unread), the toast \"Archived · Dinner on Friday\" with Undo and close at the bottom (its timer bar held full: \`still\` stops the animation)" \
  "archiveRow(the row whose thread is \"t-dinner\") (= its row's Archive button): \`move_to\` to \"archive\" (Gmail: All mail)" \
  "__shot.archive('t-dinner')"
expect toast-archived "$idle && $(has .ewe-toast 'Archived') && $(has .ewe-toast__action 'Undo') && !__shot.row('t-dinner')"
scene drafts "keepdrafts" "Nothing open, two unsent drafts under \"Choose a conversation\": \"Saturday\" (To Nino Abashidze · 25 min) and \"Studio key\" (To Salome Kiknadze · Yesterday), each with Discard" \
  "local storage \"ewe-mail.drafts\" holds two drafts before the page starts (\`keepdrafts\` keeps them): { id: \"d-shot-1\", mode: \"new\", account: \"google:ana.beridze@gmail.com\", to: [Nino Abashidze <nino@example.org>], subject: \"Saturday\", text: \"Nino,⏎⏎Are you around on Saturday? Dato has the boat from nine.⏎⏎\", saved: 10:05 today } and { id: \"d-shot-2\", mode: \"new\", account: \"imap:ana@lomidze.studio\", to: [Salome Kiknadze <salome@lomidze.studio>], subject: \"Studio key\", text: \"Salome, I left the key with Giorgi.⏎⏎Ana\", saved: 18:40 yesterday }; cc, bcc, attachments empty, reply null, forward false"
pre drafts "__shot.drafts([{ id: 'd-shot-1', mode: 'new', account: '$G', to: [{ name: 'Nino Abashidze', email: 'nino@example.org' }], cc: [], bcc: [], subject: 'Saturday', text: 'Nino,\n\nAre you around on Saturday? Dato has the boat from nine.\n\n', reply: null, forward: false, attachments: [], saved: __shot.base - 25 * 60000 }, { id: 'd-shot-2', mode: 'new', account: '$W', to: [{ name: 'Salome Kiknadze', email: 'salome@lomidze.studio' }], cc: [], bcc: [], subject: 'Studio key', text: 'Salome, I left the key with Giorgi.\n\nAna', reply: null, forward: false, attachments: [], saved: __shot.base - (15 * 60 + 50) * 60000 }])"
expect drafts "$idle && __shot.count('.drafts__row') === 2"

# ── writing ──
scene compose "view=compose" "A new message in the pane: From (two accounts can send: Gmail chosen), To with Nino's chip, Cc / Bcc, Subject \"Saturday\", the text, Send, attach, \"Ctrl+Enter sends\", Discard" \
  "\`view=compose\`: startCompose({ to: [Nino Abashidze <nino@example.org>], subject: \"Saturday\", text: \"Nino,⏎⏎Are you around on Saturday? Dato has the boat from nine.⏎⏎\" }) once the list is read (From: the first account that can send, Gmail, no signature)"
expect compose "$idle && $(has .compose__title 'New message') && document.querySelector('.compose__subject input')?.value === 'Saturday'"
scene reply "" "Reply under \"Dinner on Friday\": the thread scrolled to the reply form (To Nino, Subject \"Re: Dinner on Friday\", the quoted message, the cursor in the text)" \
  "as \`thread\`, then replyTo(the newest message, \"reply\") (= its Reply button)" \
  "__shot.reply('t-dinner', 'reply')"
expect reply "$thread_ok && $(has '.compose--inline .compose__title' '^Reply$')"
scene replyall "" "Reply all under \"Dinner on Friday\": To Nino, Cc Dato" \
  "as \`thread\`, then replyTo(the newest message, \"replyAll\")" \
  "__shot.reply('t-dinner', 'replyAll')"
expect replyall "$thread_ok && $(has '.compose--inline .compose__title' '^Reply all$')"
scene forward "" "Forward under \"Dinner on Friday\": To empty, Subject \"Fwd: Dinner on Friday\", the forwarded message, \"The original message’s attachments go along.\"" \
  "as \`thread\`, then replyTo(the newest message, \"forward\")" \
  "__shot.reply('t-dinner', 'forward')"
expect forward "$thread_ok && $(has '.compose--inline .compose__title' '^Forward$')"
scene compose-suggest "" "A new, empty message with \"ni\" typed in To (focused): the suggestion list under it (Nino Abashidze, nino@example.org)" \
  "startCompose() (= Compose in the rail), then the To field typed \"ni\" (\`suggest\` answers the mock's people matching \"ni\")" \
  "__shot.compose()" "__shot.type('.compose .addr input', 'ni')"
expect compose-suggest "$idle && __shot.count('.addr__menu [role=option]') >= 1"
scene settings "view=settings" "Settings: Reading (Always show pictures off, Mark as read when opened on), Signatures (the work account's two lines), Accounts (Gmail and IMAP, Connected), Keys" \
  "\`view=settings\`: the route is \"settings\" (= Settings in the rail)"
expect settings "$idle && __shot.app.route === 'settings' && __shot.app.settingsReady && $(has .ewe-headerbar__title '^Settings$')"

# ── narrow windows: one pane at a time below 980 px, the rail icons only below 720 ──
for s in inbox thread html compose; do narrow "$s" 900; done
for s in inbox thread empty settings; do narrow "$s" 700; done
for s in inbox thread; do narrow "$s" 560; done
# what a narrow window shows beyond "the same, narrower"
note() { local i=${index[$1]}; descs[$i]+=" — $2"; }
for w in 900 700 560; do
  note "inbox-w$w" "as 0.1.0-beta really draws it: the list alone does not fit the pane (.split__list is flex: 1 with min-width auto, so the unwrapped snippets make it ~1230 px wide; the pane clips it): the times, the search field's right end and the pane's right border are cut off, no snippet ellipsis"
done
note inbox-w700 "the rail icons only (badges on the icons)"
note thread-w700 "the rail icons only; the conversation replaces the list, a back arrow"
note empty-w700 "the rail icons only"
note settings-w700 "the rail icons only, Settings selected"
note compose-w900 "the new message replaces the list; \"Ctrl+Enter sends\" is hidden below 980 px"
note thread-w900 "the conversation replaces the list, a back arrow before the subject"
note html-w900 "the conversation replaces the list, a back arrow before the subject"
note inbox-w560 "the rail icons only"
note thread-w560 "the rail icons only; the conversation replaces the list, a back arrow"

# ── --list: the scene list as Markdown ──
if [ "${1:-}" = "--list" ]; then
  version=$(python3 -I -c 'import json; print(json.load(open("src-tauri/tauri.conf.json"))["version"])')
  cat <<EOF
# ewe Mail — the reference scenes

The reference shots of ewe Mail $version (Tauri + Svelte) from its dev mock, for the
libewe port (\`docs/MAIL-LIBEWE.md\`, phase 0). The native app's \`--shot=<scene>\` sets
up the same state from the same data and is compared with \`<scene>-dark.png\` /
\`<scene>-light.png\` side by side. Made by \`scripts/mock-shots.sh\` (this file is its
\`--list\`; do not edit it by hand: change the scene table and run
\`scripts/mock-shots.sh --list > scripts/scenes.md\`).

## How every shot is taken

- **Window**: 1180×760 (the Tauri window's inner size) unless the name ends in
  \`-w<W>\` (W×760). Below 980 px one pane at a time (an open conversation or a new
  message replaces the list, a back arrow shows); below 720 px the rail is icons only.
- **Themes**: \`ewe-dark\` and \`ewe-light\` — the \`theme_tokens\` reply is the real
  \`ewe-theme show ewe\` output for Ewe Dark / Ewe Light (default accent, no
  accessibility modes), from the ewe checkout, applied by \`src/lib/theme.js\`.
- **Clock**: 2026-12-13 10:30:00 local, frozen (\`Date\` replaced before the page's
  scripts run; \`Date.now()\` is always 1797143400000), \`TZ=Asia/Tbilisi\` (UTC+4),
  \`LANG=en_US.UTF-8\` (12-hour times: "07:18 AM"). The mock makes every date relative
  to now, so a message 14 minutes old is 10:16 AM and its row says "14 min".
- **URL**: \`/?mock=1&still&scheme=ewe-<theme>\` plus the scene's query. \`still\`: no
  transitions or animations (spinners stand still, a toast's timer bar stays full) and
  no scripted new mail.
- **Version line**: the rail's foot shows "ewe Mail $version", as the released app does
  (the shooter answers \`plugin:app|version\`; nothing else of Tauri exists).
- **No network**: the page reaches only the Vite server; remote pictures
  (img.woolweekly.example, cdn.airways.example) are never fetched.
- **Fonts**: Geist, Geist Mono and Lucide from \`src/assets\`; Georgian falls back to
  the system's face (fontconfig).
- A scene is shot once the page stopped changing for 2 s; nothing is focused or
  hovered unless the scene says so.

## The mock's data (\`src/lib/devmock.js\`)

Accounts (both \`state: ok\`, \`can_send: true\`):

| id | kind | email | name |
|---|---|---|---|
| \`google:ana.beridze@gmail.com\` | gmail | ana.beridze@gmail.com | Ana Beridze |
| \`imap:ana@lomidze.studio\` | imap | ana@lomidze.studio | Ana Beridze |

Folders: Gmail \`INBOX\` Inbox, \`STARRED\` Starred, \`SENT\` Sent, \`DRAFT\` Drafts, \`ALL\`
All mail, \`SPAM\` Spam, \`TRASH\` Trash, \`IMPORTANT\` Important (not in the rail),
\`Label_12\` Receipts, \`Label_14\` Travel, \`Label_15\` 2026 (depth 1); work \`INBOX\` Inbox,
\`Sent\`, \`Drafts\`, \`Archive\`, \`Junk\` (spam), \`Trash\`, \`Clients\`, \`Clients/Lomidze\`
Lomidze (depth 1), \`Newsletters\`. Unread counts follow the mail.

Conversations in the inboxes (thread id · folder · subject · newest message's age · marks):

| thread | account · folder | subject | newest | marks |
|---|---|---|---|---|
| \`t-dinner\` | Gmail · INBOX | Dinner on Friday (3 messages: Nino, Ana, Nino) | 14 min | unread (the newest, cc Dato) |
| \`w-invoice\` | work · INBOX | Invoice 0412 — October | 55 min | unread, Lomidze-Studio-0412.pdf |
| \`t-wool\` | Gmail · INBOX | The Wool Weekly — issue 42 | 3 h 12 min | unread, HTML, remote pictures, unsubscribe |
| \`t-order\` | Gmail · INBOX (+ Label_12) | Your order has shipped | 7 h | HTML (data: picture), invoice-48213.pdf |
| \`w-lunch\` | work · INBOX | Lunch? | 8 h | |
| \`w-wifi\` | work · INBOX | Studio Wi‑Fi password changes on Monday | 1 d 30 min | |
| \`t-lake\` | Gmail · INBOX | Photos from the lake | 1 d 3 h | starred, 3 pictures attached |
| \`t-flight\` | Gmail · INBOX (+ Label_14) | Booking confirmed — TBS → KUT, 5 December | 2 d 5 h | HTML, remote picture, e-ticket-A7K2QX.pdf |
| \`w-drawings\` | work · INBOX | Second version of the drawings (4 messages) | 2 d 8 h | vake-v2.pdf |
| \`t-alert\` | Gmail · INBOX | Security alert | 3 d 1 h | HTML, unsubscribe (mailto:) |
| \`t-gh\` | Gmail · INBOX | [prj786/ewe-os] Release 2026.11 published | 4 d 2 h | plain text with links |
| \`t-mariam\` | Gmail · INBOX | ბათუმიდან | 5 d 7 h | starred, Georgian |
| \`t-long\` | Gmail · INBOX | Re: The garden plan | 6 d 9 h | long plain text, quotes |
| \`t-fill-0\`…\`t-fill-51\` | Gmail · INBOX | eight filler subjects in turn | 7 d … 58 d | (a second page) |

All inboxes lists 65 conversations, 50 a page. Settings: remote_images "ask",
mark_read "open", one signature (ana@lomidze.studio: "Ana Beridze⏎Lomidze Studio ·
Tbilisi").

## What the set-up words mean

- **openRow(the row whose thread is X)**: the row of the list as shown (All inboxes
  unless the scene chose a folder) whose \`thread\` is X, opened as a click on it does:
  \`thread\` is read; mark_read is "open", so its unread messages are marked read; the
  mock's change events make the list, the folder counts and the thread be read again.
  The shot waits for all of that.
- **selectFolder(account, id)**: a click on that folder in the rail.
- **setQuery(q)**: the search field's input; the list is read again 250 ms later.
- **\`<command>\` answers / fails / never answers**: the mock's answer to that backend
  command (\`src/lib/api.js\`, PLAN §3.2) is replaced for the scene, before the page
  starts; every other command is the mock's own.

## The scenes

| scene | URL query | on screen | set-up (data, state, clicks) |
|---|---|---|---|
EOF
  for i in "${!names[@]}"; do
    q=${queries[$i]}; [ -n "$q" ] || q="—"
    [ "$q" = "—" ] || q="\`$q\`"
    printf '| `%s` | %s | %s | %s |\n' "${names[$i]}" "$q" "${descs[$i]//|/\\|}" "${setups[$i]//|/\\|}"
  done
  printf '\n%s scenes, each in dark and light: %s shots.\n' "${#names[@]}" "$(( ${#names[@]} * 2 ))"
  exit 0
fi

[ $# -ge 1 ] || { echo "usage: $0 <out-dir> [dark|light …] | --list" >&2; exit 1; }
out=$(realpath -m "$1"); shift
themes=("$@"); [ ${#themes[@]} -gt 0 ] || themes=(dark light)
port=${MOCK_PORT:-5186}
mkdir -p "$out"
[ -f node_modules/vite/bin/vite.js ] || { echo "run npm ci first" >&2; exit 1; }
version=$(python3 -I -c 'import json; print(json.load(open("src-tauri/tauri.conf.json"))["version"])')

# ── .dev-mock/: the theme replies ──
ewe=${EWE_DIR:-}
if [ -z "$ewe" ]; then
  for d in "$repo/../ewe" "$repo/../../ewe"; do [ -x "$d/bin/ewe-theme" ] && { ewe=$(realpath "$d"); break; }; done
fi
if [ ! -f .dev-mock/theme-ewe-light.json ] || [ ! -f .dev-mock/theme-ewe-dark.json ] || [ -n "${MOCK_REFRESH:-}" ]; then
  [ -n "$ewe" ] && [ -x "$ewe/bin/ewe-theme" ] || { echo "no ewe checkout (EWE_DIR=…/ewe)" >&2; exit 1; }
  echo "making .dev-mock/ from $ewe…" >&2
  mkdir -p .dev-mock
  gen=$(mktemp -d /tmp/mailtheme.XXXXXX)
  for v in dark light; do
    mkdir -p "$gen/$v/ewe"
    printf '[desktop.theme]\nscheme = "ewe-%s"\n' "$v" > "$gen/$v/ewe/ewe.conf"
    env -i HOME="$gen" XDG_CONFIG_HOME="$gen/$v" PATH=/usr/bin:/bin LANG=C.UTF-8 \
      python3 -I "$ewe/bin/ewe-theme" show ewe > ".dev-mock/theme-ewe-$v.json"
  done
  rm -rf "$gen"
fi

# ── the Vite dev server ──
vite_pid=""
rt_dirs=()
stop() {
  if [ -n "$vite_pid" ]; then kill "$vite_pid" 2>/dev/null || true; wait "$vite_pid" 2>/dev/null || true; fi
  for d in "${rt_dirs[@]}"; do rm -rf "$d"; done
}
trap stop EXIT
up() { curl -s -o /dev/null -f "http://127.0.0.1:$port/.dev-mock/theme-ewe-dark.json" && curl -s -f "http://127.0.0.1:$port/" | grep -q 'ewe Mail'; }
if ! up; then
  node node_modules/vite/bin/vite.js --config scripts/vite.mock.config.js --port "$port" --strictPort \
    --host 127.0.0.1 > "$out/vite.log" 2>&1 &
  vite_pid=$!
  for _ in $(seq 150); do up && break; sleep 0.2; done
  up || { echo "Vite did not start (see $out/vite.log)" >&2; exit 1; }
  # the first request transforms every module; do it before a clock runs
  curl -s -o /dev/null "http://127.0.0.1:$port/src/main.js" || true
  curl -s -o /dev/null "http://127.0.0.1:$port/src/lib/devmock.js" || true
  curl -s -o /dev/null "http://127.0.0.1:$port/src/App.svelte" || true
fi

# ── the jobs: one file per theme ──
want=" ${MOCK_SCENES:-} "
log="$out/shots.log"
[ -n "${MOCK_SCENES:-}" ] && touch "$log" || : > "$log"   # a partial run adds to the log
for theme in "${themes[@]}"; do
  jobs="$out/.jobs-$theme.jsonl"; : > "$jobs"
  for i in "${!names[@]}"; do
    [ -z "${MOCK_SCENES:-}" ] || [[ "$want" == *" ${names[$i]} "* ]] || continue
    url="http://127.0.0.1:$port/?mock=1&still&scheme=ewe-$theme${queries[$i]:+&${queries[$i]}}"
    python3 -I -c 'import json, sys
url, out, width, height, js, pre, expect, hover, version = sys.argv[1:10]
job = {"url": url, "out": out, "width": int(width), "height": int(height), "version": version,
       "js": [s for s in js.split("\x1f") if s], "pre": [s for s in pre.split("\x1f") if s]}
if expect: job["expect"] = expect
if hover: job["hover"] = hover
print(json.dumps(job, ensure_ascii=False))' \
      "$url" "$out/${names[$i]}-$theme.png" "${widths[$i]}" "${heights[$i]}" "${scripts[$i]}" "${pres[$i]}" \
      "${expects[${names[$i]}]:-}" "${hovers[${names[$i]}]:-}" "$version" >> "$jobs"
  done
done

# ── one cage session per theme (one after the other unless MOCK_PARALLEL) ──
shoot() {
  local theme=$1 jobs="$out/.jobs-$1.jsonl" pass rt
  rm -f "$out/.cage-$theme-1.log" "$out/.cage-$theme-2.log"   # an older run's passes
  [ -s "$jobs" ] || return 0
  # a shot whose state did not come (mock-shot.py says why) gets one more go
  # in a fresh session; the last word on each file is the one that counts
  for pass in 1 2; do
    # short: the Wayland socket's path must fit in sun_path
    rt=$(mktemp -d /tmp/mailshot.XXXXXX); chmod 700 "$rt"
    echo "shooting $(wc -l < "$jobs") scenes in $theme (pass $pass)…" >&2
    env -i HOME="$rt" PATH=/usr/bin:/bin XDG_RUNTIME_DIR="$rt" LANG=en_US.UTF-8 TZ=Asia/Tbilisi \
      NO_AT_BRIDGE=1 XDG_CONFIG_HOME="$rt/config" XDG_DATA_HOME="$rt/data" XDG_CACHE_HOME="$rt/cache" \
      XDG_STATE_HOME="$rt/state" GTK_A11Y=none \
      WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
      MOCK_SHOT_DEBUG="${MOCK_SHOT_DEBUG:-}" \
      dbus-run-session -- cage -- python3 -I "$repo/scripts/mock-shot.py" --jobs "$jobs" \
      ${MOCK_STILL_FOR:+--still-for "$MOCK_STILL_FOR"} \
      > "$out/.cage-$theme-$pass.log" 2>&1 || true
    for m in "$rt/doc" "$rt/gvfs"; do fusermount3 -uz "$m" 2>/dev/null || true; done
    rm -rf "$rt"
    python3 -I -c 'import json, sys
failed = {json.loads(l)["out"] for l in open(sys.argv[2]) if l.startswith("{\"out\"") and not json.loads(l).get("ok")}
done = {json.loads(l)["out"] for l in open(sys.argv[2]) if l.startswith("{\"out\"")}
for l in open(sys.argv[1]):
    o = json.loads(l)["out"]
    if o in failed or o not in done: print(l, end="")' "$jobs" "$out/.cage-$theme-$pass.log" > "$jobs.again"
    mv "$jobs.again" "$jobs"
    [ -s "$jobs" ] || break
  done
  # a job the last session never reached (it died) is said in the log too
  if [ -s "$jobs" ]; then
    python3 -I -c 'import json, sys
seen = {json.loads(l)["out"] for l in open(sys.argv[2]) if l.startswith("{\"out\"")}
for l in open(sys.argv[1]):
    o = json.loads(l)["out"]
    if o not in seen: print(json.dumps({"out": o, "ok": False, "error": "never shot (the session ended first)"}))' \
      "$jobs" "$out/.cage-$theme-$pass.log" >> "$out/.cage-$theme-$pass.log" || true
  fi
  rm -f "$jobs"
}
pids=()
for theme in "${themes[@]}"; do
  if [ -n "${MOCK_PARALLEL:-}" ]; then shoot "$theme" & pids+=($!); else shoot "$theme"; fi
done
for p in "${pids[@]}"; do wait "$p" || true; done
for theme in "${themes[@]}"; do
  for pass in 1 2; do
    [ ! -f "$out/.cage-$theme-$pass.log" ] || grep '^{"out"' "$out/.cage-$theme-$pass.log" >> "$log" || true
  done
  refused=$(cat "$out/.cage-$theme-"[12].log 2>/dev/null | grep -c '^refused:' || true)
  [ "$refused" = 0 ] || echo "$theme: $refused requests off the machine refused (see .cage-$theme-*.log)" >&2
done
python3 -I -c 'import json, sys
rows = list({r["out"]: r for r in (json.loads(l) for l in open(sys.argv[1]) if l.strip())}.values())
bad = [r for r in rows if not r.get("ok")]
loose = [r["out"] for r in rows if r.get("ok") and not r.get("settled")]
print(f"{len(rows) - len(bad)} shots in {sys.argv[2]}", file=sys.stderr)
for r in bad: print("FAILED", r["out"], r.get("error"), file=sys.stderr)
for o in loose: print("never still (last grab kept):", o, file=sys.stderr)
sys.exit(1 if bad else 0)' "$log" "$out"
