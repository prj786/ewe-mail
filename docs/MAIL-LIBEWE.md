# ewe Mail on libewe — the port (2026-12-13)

Owner, 2026-12-13: "start viewer, mail and player ports too". RFC-014 §6: Mail and Player last.
ewe Mail (`ewe-mail`, 0.1.0-beta, Tauri + Svelte; preinstalled since ewe 0.51; the Mail plugin
reads `--inbox`) becomes a native app on libewe. The spike: branch `spike/html-body`
(`docs/SPIKE-HTML.md`, prototype `spikes/html-body/`, worktree `.wt/spike-mail-html`).

## The rules of every libewe port (read `ewe-settings/docs/SETTINGS-LIBEWE.md` first — the newest finished port: phases, shared parts, the review's lessons; and `ewe-apps/docs/FILES-LIBEWE.md`)

1. **The design does not change.** Same views, sizes, spacing, colours (tokens), words, icons, states, keys and behaviour as the released app; the old page is the spec; English verbatim; reference shots of the old app (dark + light, every view and state, narrow widths) beside the new app's `--shot=` scenes before a view is done; tokens only (house rule 8, `cargo ewe lint`).
2. **Faster and sturdier, measured** against the installed build (first frame, PSS, the heavy cases below). Nothing blocks the UI thread; every async answer carries a sequence/target check so a late one never lands on something shown again; busy guards; re-picking a select's shown value does nothing.
3. **Same contracts.** Binary, app id = `StartupWMClass`, desktop entry + MimeType list, single instance with argument hand-over, every launch flag (`--key=value`), `--version` JSON exit 0, the files on disk. Until the switch the new binary/app id is `<name>-next`. Nothing in ewe or other apps changes.
4. Safety: never the owner's files, `~/.config`, ewe.conf, the live Hyprland/Quickshell (headless cage or the nested harness with a sandboxed HOME — `driver.sh spawn` does NOT sandbox HOME: pass `env HOME=…`); never install packages; libewe pinned at main `0fa4886` (+ `[patch.crates-io] iced_tiny_skia` at the same rev, tiny-skia opt-level 3); missing libewe pieces are built app-side and listed as libewe asks.

## Decisions (lead, 2026-12-13)

| question | decision |
|---|---|
| HTML bodies | **Blitz** pinned `=0.3.0-beta.7` (Stylo + Taffy + Parley), painted on the CPU into image tiles a libewe view scrolls; ONE network gate the app writes (`data:` answered, stylesheets/@import refused, remote images only when the person allows — `remote_images: ask|always` as today, the tracking pixel never fetched); `clean.rs` unchanged before it; Mail's white "paper" in both themes kept; a picture's declared box kept while pictures are off (the spike's open item); selection/copy/find in a body = a phase-2 item; one font context per worker thread |
| plain text | libewe rich text |
| layout | a root Cargo workspace: `crates/mail-core` (the back end moved out of `src-tauri/src`, no Tauri types) + `app/` (package + binary `ewe-mail-next` until the switch); `src-tauri` keeps building on mail-core until the switch. A cold Blitz build is ~11 min: the worktree's `target/` is seeded from the spike's |
| secrets | the account's credentials stay where 0.1.0 keeps them (keyring); never in logs, `{:?}`, toasts |

## Phases

| phase | what |
|---|---|
| 0 | contract inventory (`--inbox` and the plugin, accounts, IMAP/SMTP back end, files, notifications), reference shots of 0.1.0 from the dev mock (`src/lib/devmock.js`, both themes, every view and state, narrow) → `scripts/scenes.md` |
| 1 | foundation: mail-core split, window, folders, message list (virtual), the reader with the **Blitz body** + the remote-images bar, plain text, attachments listed, single instance, `--version`, `--shot=` |
| 2 | slices: compose (reply/forward, signatures, attachments, send), accounts + settings, search + find in a body + selection |
| 3 | merge, parity, measure (a big inbox, a heavy newsletter), Fable review (privacy: remote content, tracking, links, attachments) |
| 4 | switch + release — only when the owner says |

## Layout (phase 1)

```
Cargo.toml           the native workspace: crates/mail-core + app (src-tauri excluded: its own
                     lock and target, so the Tauri CLI, the PKGBUILD and CI are unchanged until
                     the switch). [patch.crates-io] iced_tiny_skia = libewe's, same rev; release:
                     fat LTO, opt "s", tiny-skia/-path/iced_tiny_skia/vello_cpu at 3; profile
                     `fast` (= the HTML spike's, so target/ seeded from it is reused).
crates/mail-core     mail-core (edition 2021, version 0.1.0-beta): the engine git-mv'ed out of
                     src-tauri/src — accounts, cache, clean (unchanged), crash, gmail, imap, launch,
                     mime, settings, smtp, sync, threads, tools, types; tests/e2e.rs (tests/mail.sh
                     runs it: `cargo test -p mail-core --test e2e`). New: api (every §3.2 command
                     as one `invoke(cmd, args)` + typed methods; `Backend` = the engine, the demo
                     or a test's fake; `Backend::pictures` = the only way a body reaches the web),
                     pictures (the fetcher: http(s), no cookies/Referer, ≤ 64 pictures of ≤ 5 MB,
                     image/* only, 15 s each, 30 s in all), text (mail.js' pure helpers), rt (the
                     engine's own tokio runtime, ewe Sync's pattern). `tools::inbox_json` moved
                     from src-tauri's lib.rs (both builds print it). Events: the engine's
                     broadcast (`Mail::subscribe`, `Backend::events`), no Tauri type anywhere.
src-tauri            the Tauri build, on mail-core by path (`pub use mail_core::{…}` under the
                     old module names; de_prefs/theme_tokens wrapped in commands.rs). Unchanged
                     otherwise; removed at the switch.
app/                 the libewe app: package + binary `ewe-mail-next`, lib `ewe_mail`.
app/demo/            the dev mock's HTML bodies (newsletter, receipt, flight, alert — devmock.js'
                     verbatim), the heavy newsletter for measuring (marketing.html, the spike's
                     02), the pictures the demo "fetches" (remote/).
scripts/             phase 0: mock-shots.sh + mock-shot.py + vite.mock.config.js (0.1.0's
                     reference shots), scenes.md (53 scenes). Phase 1: shot.sh, shots.sh (the
                     app's --shot scenes), output-size.py (cage's output to 1280×800), side.py,
                     measure.sh.
```

## Architecture (phase 1)

### The module map (`app/src`)

```
main.rs        --status / --inbox answered before the runtime (never handed to a running
               window: the plugin runs --inbox every 2 min); tiny-skia unless ICED_BACKEND;
               ewe::app::run::<MailApp>
app.rs         MailApp (state.svelte.js as one state): boot, accounts, folders, the list (sel,
               query, rows, cursor, hilite), the reading pane (open, expanded, shown, trusted,
               details, bodies, menu), settings, compose (phase-2 placeholder), toasts, the
               window's size and scale; Message; update; the sequences (accountsSeq, rowsSeq,
               openSeq, query/rowsSoon/resize debounces) so only the newest answer lands; App
               impl (1180×760, no min size, single instance + activate = a launch's ask)
view/mod.rs    the window: app_shell(rail, pane), the account banners, the start's states,
               the split (list | 1px | detail, or one pane ≤ 980 px), toasts; `alert()` (Mail's
               .ewe-alert / banner: actions beside the text), `icon_btn()` (.is-danger hover,
               .is-starred tint), `line()` / `clip()` (a class's size/line/weight/colour)
view/rail.rs   Rail.svelte: brand, Compose, All inboxes, accounts + folders + counts, Settings,
               version; compact ≤ 720 px; the page's flex-shrink computed (`heights`)
view/list.rs   MailList.svelte: head, search (query → conversations, words lit), offline note,
               a virtual list of rows (+ a Load more row), hover actions (iced `hover`), empty
               states
view/reader.rs Thread/MessageView: header + actions + More (menu_at, BelowEnd), messages open
               or folded, to/cc details, the pictures bar, the HTML paper or the plain text
               (rich text, links), attachment chips (Open, Save → portal → attachment_write),
               Reply/Reply all/Forward (phase-2 placeholders)
view/style.rs  the page's own looks from tokens (row, row actions, card, folded, paper, sunken,
               note, file, banner, alert, line, icon_look)
body/          the HTML body (below)
keys.rs        the page's keys as a subscription (by the character typed, not the shortcut
               map: `#` is Shift+3 on one layout and not on another)
events.rs      the engine's events → Message::Event (a registry keyed per window)
layout.rs      the breakpoints, the widths the body is painted at, `shrink` (CSS flex-shrink)
when.rs        list times and full dates through ICU (as the page's Intl), the demo's clock
demo.rs        devmock.js in Rust (+ Params: the scenes' switches), recording every call
shot.rs        --shot=<scene>: params + steps (scenes.md's data and clicks)
launch.rs      mailto: / --compose / --open (mail_core::launch), --shot, --shot-width/height, --demo
compose.rs     phase 2 (placeholder: every way in opens it where the page opened its compose)
settings.rs    phase 2 (placeholder page)
find.rs        phase 2 (find + select + copy in a body: notes)
trace.rs       EWE_APPS_TRACE marks: main, init, window, list, body-first, body-done
```

### The HTML body (decision 2026-12-13, built)

```
Message.html (cleaned by the engine: clean.rs, unchanged)
  → body::prepare   the paper document (HtmlBody.svelte's stylesheet, paper.css; paper and
                    ink = neutral-0/-900 from the tokens, padding space-md); every web <img>
                    → a blank SVG of its declared width × height (no size: hidden) — the box
                    is kept while pictures are off; a tracking pixel (declared ≤ 2 px, or
                    hidden by its style) → a blank always, its URL never listed; @font-face URLs
                    listed for the gate to refuse
  → body::worker    one painter thread ("ewe-mail-paint"), one Blitz font context for its life
                    (warmed after the first frame); jobs queue; Cancel stops a paint between tiles
  → body::engine    Blitz: parse (gate answers synchronously), resolve, lay out, collect a[href]
                    boxes, paint 1024-CSS-px tiles at the window's scale (vello_cpu) — streamed:
                    Laid{height, links} → Tiles(first screen) → Tiles(rest) → Done{gate log};
                    ≤ 48 tiles
  → body::gate      the only way out: data: answered; a web picture answered only from the
                    fetched set (else a transparent pixel + "wanted"); text/css (stylesheets,
                    @import), @font-face URLs and every other scheme refused. Never fetches.
  → app             Body per message id (generation: a late piece of an older paint is
                    dropped; the previous tiles stay until the new paint's first screen is in);
                    pictures allowed (Show / Always for <sender> / remote_images=always) →
                    Api::pictures(prepare's list + the gate's wanted − trackers − fonts) →
                    paint again with them; repaint on width (debounced 150 ms), scale, theme
                    (paper colour) changes
  → view            the tiles as images at their CSS size inside the paper (1px border-subtle,
                    secondary radius); mouse_area: hover → pointer cursor on a link box, press →
                    Message::Link → http(s): ewe::desktop::open (after text::web_link_ok);
                    mailto: → compose; anything else: nothing
```

Tested: the gate refuses everything but data: and fetched pictures (body/gate.rs); pictures off
keep their declared box, trackers never listed (body/prepare.rs); flows on the recording demo —
nothing asked of the web until Show, then exactly the newsletter's two pictures; with a tracker,
a hidden picture, a web font and an @import in a body only the real picture is asked for
(app/tests/flows.rs).

### The Message tree

```rust
Started(Api) | Accounts(seq, Result) | Settings(Result) | Folders(account, Result)
Rows(seq, more, Result<Page>) | Event(mail_core::sync::Event) | RowsSoon(seq) | Retry | RefreshAccounts
Select(account?, folder) | OpenLaunched(account, folder, thread)
Query(Quiet) | QueryPaused(seq) | ClearQuery | SearchKey | More
Open(row key) | Opened(seq, Result<Vec<Message>>) | Back | Expand(id) | Details(id)
MarkRow(key, Mark) | MarkMessage(id, Mark) | Marked(Result, revert?) | Move(key, to, name)
Moved(Row, to, Result<Option<Undo>>) | Undo(Row, Undo) | Undone(Result)
Body(id, BodyMsg::{Piece(gen, Piece), Pictures, Moved(Point), Left, Press})
Show(id) | Trust(id) | Trusted(Result) | Link(Quiet)
AttachmentOpen(id, i) | AttachmentSave(id, i) | SavePath(id, i, Quiet, path?) | Saved(Quiet, Result)
OpenSync(pane) | Done(Result, fallback) | Compose(compose::Msg) | ToggleSettings | Key(Key)
Menu(Option<MenuOpen>) | Toast(ToastEvent) | Resized(Size) | Scale(f32) | Repaint(seq) | Tick
Focused | Shot(shot::Step) | Nothing
```

**No mail text in `{:?}`**: `Person`, `Row`, `Message`, `Draft`, `AttachmentInfo` (mail-core
types), mime's `Parsed`/`Attachment`/`Outgoing`, threads' `Meta`, cache's `MetaRow`, gmail's
`MsgMeta`, `launch::Launch`, api's `Accounts`/`Page`/`Settings`, `Pictures`, the gate's `Log`,
the body's `Job`/`Tile`/`LinkBox`/`Prepared` print sizes and flags only; a link, a search or a
file name travels as `Quiet` (its length in `{:?}`). Tested over a whole session's messages
(`debug_prints_no_mail_text`). Secrets were never in a `Debug` type (the engine's `Secret`, the
keyring lookups).

## Phase 2: the split

Base: `feat/mail-libewe` (Status has the SHA). Each slice branches off it (`mail/<slice>`, its own
worktree `.wt/mail-<slice>`), touches only its files, commits locally; the shared API (`MailApp`'s
fields, `Message`, `view::{alert, icon_btn, line, clip}`, `style`, `Demo`, `tests/common`) changes
only additively — anything else goes to the lead's merge.

| slice | files | what (0.1.0's spec) | scenes |
|---|---|---|---|
| **compose** | `compose.rs` (+ `compose/` if it grows), `crates/mail-core/src/text.rs` (replySubject, forwardSubject, quoteDate, quoteLines, replyBody, forwardBody, replyRecipients, replyAllRecipients, withSignature, swapSignature + tests/mail.test.js' cases), `app/tests/compose.rs` | Compose.svelte + AddressField.svelte + drafts.js: From (senders), To/Cc/Bcc chips + `suggest` (≤ 8, Up/Down), Subject, the text (libewe textarea), the signature once (swapped with From), attach (portal: `attach_pick` = ewe::dialog open + `Mail::offer`; drop: ewe::transfer drops → `attach_dropped`), Send (Ctrl+Enter) held 5 s with Undo (`UNDO_SEND`), the close held while one waits (flushAll), Discard, inline reply/reply all/forward under the thread (scroll to it), drafts kept across a closed window (`$XDG_STATE_HOME/ewe-mail-next/drafts.json` via ewe::desktop::app_state; 0.1.0's are in WebKit localStorage `ewe-mail.drafts` — import once or say they are gone), the "Unsent drafts" list in the empty pane, parkCompose/discardIfEmpty rules, the drop veil | compose, reply, replyall, forward, compose-suggest, compose-w900, drafts |
| **settings** | `settings.rs`, `app/tests/settings.rs` | Settings.svelte: Reading (Always show pictures = remote_images, Mark as read when opened = mark_read), Signatures per sending account (`set_setting signatures.<email>`), Accounts (state, Open ewe Sync), Keys; trusted senders; every write through the engine (`settings::set` → ewe-conf, house rule 1) | settings, settings-w700 |
| **find** | `find.rs`, `body/` (an actor), `view/reader.rs` (only the find bar) | find in a message (Ctrl+F: the body's text, matches lit in the tiles), select + copy text in an HTML body (Blitz `selection`), plain-text selection (libewe rich text has none: ask) — the Blitz document kept alive on the painter's thread (an actor answering hit, drag, copy, find), tiles painted on demand as they scroll into view (long mails), the spike's open items | — (new) |

Shared by all three: `app.rs` only through `Message::Compose` / `Message::ToggleSettings` and
their state fields; `demo.rs`'s answers (`send`, `attach_*`, `suggest`, `set_setting` are there);
`shot.rs` (each slice fills its own scene arms).

## The contract inventory (who calls ewe Mail, what it reads, writes and runs)

Checked 2026-12-13 against `v0.1.0-beta` (= main `75f848c`) and `git grep` on HEAD of ewe
(`92ffdeb`), ewe-plugin-mail (`3f0bf87`, = ewe's vendored `plugins/ewe.mail/`), ewe-sync,
ewe-companion, komble-arch `main`, ewe-repo, ewe-settings, libewe, the site and the vault.
Installed here: ewe-mail 0.1.0beta-1, ewe 0.56.0beta-1, mailto: default
`io.github.prj786.ewe-mail.desktop`.

**The binary and the window**

| contract | who relies on it | the libewe app |
|---|---|---|
| `/usr/bin/ewe-mail-app` (package `ewe-mail`; `/usr/bin/ewe-mail` is the core's CLI) | the plugin by name (`Inbox.qml:82,90,109,174`), its `manifest.json` (`requires.packages ["ewe-mail"]`, `commands ["ewe-mail-app","notify-send"]`, checked by `ewe-plugin`), the desktop entry's Exec; ewe `PKGBUILD:53` depends, `phases/20-packages.sh:173-176`, ewe-repo publish (the release asset), Komble `first_party.rs` | `ewe-mail-next` until the switch → `ewe-mail-app` |
| Wayland class = `StartupWMClass` = **`ewe-mail-app`** | the shell links window ↔ entry only by StartupWMClass (`Globals.qml:428-432` entryForClass): focus-or-launch (`Shell.launch` → the plugin's "Open ewe Mail"), `markLaunch` (`workspaces.lua:244-255`), dock/bar/file-picker icons | App::ID `ewe-mail-app` at the switch (load-bearing) |
| desktop entry `io.github.prj786.ewe-mail.desktop`: Name, GenericName=Mail, `Exec=ewe-mail-app %u`, `Icon=io.github.prj786.ewe-mail`, Categories, `MimeType=x-scheme-handler/mailto;`, Keywords, `Actions=compose` (`--compose`), StartupWMClass | the mailto: seed (`ewe-setup:245`, `phases/60-userconfig.sh:101`), the plugin's `Shell.launch("io.github.prj786.ewe-mail")`, Shaun's "open mail" (`places.rs:263` → xdg-mime default), Settings → Default apps (needs the MimeType line) | the same file, every key |
| icon `io.github.prj786.ewe-mail` (hicolor PNGs + SVG) | the plugin's notifications (`-i`) | the same |
| title `ewe Mail`, 1180×760, undecorated, no min size | nothing (no Hyprland rule names Mail) | the same |
| one instance; a second launch's argv → `launch::parse` → one pending launch (the last wins) → raised + taken; `--version`/`--status`/`--inbox` answered before (never handed over) | the plugin execs `--open` blindly; mailto: from every app through the default handler | libewe single instance + `App::activate` = `Launch::parse(args).ask`; `main` answers the JSON verbs first |
| not resident; the close is held while a sent message waits out Undo | MANUAL, the site, decision 83 | the same (the hold: phase 2 compose) |
| panics → journal, `SYSLOG_IDENTIFIER=ewe-mail-app`, PRIORITY 2 | `journalctl -t ewe-mail-app -p crit` (README, vault) | libewe's `desktop::init` sends panics to the journal under App::ID — `ewe-mail-app` at the switch |

**Launch flags** (space-separated; no `--key=value` form; `--version` > `--status` > `--inbox` > the window)

| flag | does | callers |
|---|---|---|
| (none) | opens or focuses the window | the launcher, the plugin's fallback |
| `mailto:…` (any argument, any case) | compose (RFC 6068, 16 KiB/field, 100 addresses) | `Exec=… %u` |
| `--compose [mailto:…]` | compose | the desktop Action only |
| `--open <account> <folder> <id>` | that message's conversation (bad arguments: just the window) | the plugin's rows and notification clicks |
| `--inbox [--limit N]` | one JSON line (N 1–50, default 10; 50 s in all, 30 s an account) | the plugin every 2 min (5 on battery), on ewe.conf/auth.json changes, Quick settings, the page, resume, `mail refresh` |
| `--status` / `--version` | one JSON line | nobody outside (smoke.sh) |

`--inbox` fields read by the plugin: `ok/error/message`, `unread`, `accounts[].{id,kind,email,name,
state,message,can_send,unread,host?,user?}`, `list[].{account,folder,id,thread,from,subject,
snippet,date,unread}` (`google`, `fetched_at`, `list[].thread`: no reader). The plugin persists
`accounts` + `list[0..15]` in `~/.config/quickshell/mail-state.json`: only ever add fields.
The libewe app prints the same JSON (mail_core::tools::inbox_json, the same code).

**Accounts, environment, files, programs**

| what | how |
|---|---|
| Gmail | `python3 <ewe-auth> status` / `token --json` (in memory only) |
| IMAP/SMTP | `ewe-mail accounts`; passwords `secret-tool lookup service ewe-mail host <h> user <u>` (SMTP: its own entry, else IMAP's); tests `EWE_MAIL_FAKE_KEYRING` |
| tools | `$EWE_REPO/bin`, `~/.local/share/ewe/bin`, `~/.config/quickshell/../../bin`, `/usr/bin` — never PATH; `python3 <path>`, `LANG=C`, the last JSON line |
| env | `HOME`, `XDG_CACHE_HOME` (absolute only); `EWE_MAIL_GMAIL_API`, `EWE_MAIL_INSECURE=1`, `EWE_MAIL_POLL_SECS`, `EWE_MAIL_FAKE_KEYRING` (tests); `XDG_CONFIG_HOME` is NOT honoured for user-theme.json (the Tauri build's only) |
| `$XDG_CACHE_HOME/ewe-mail/mail.sqlite` | WAL; accounts, folders, rows, meta, folder_state, messages (raw, ≤ 500), people, trusted, gthreads; no schema version; **opened by the window and by every `--inbox`** (two processes, no cross-process notice) — the libewe app opens the same file with the same code |
| `$XDG_CACHE_HOME/ewe-mail/open/<hex>/<name>` 0600 | an opened attachment (never cleaned) |
| WebKit localStorage `ewe-mail.drafts` (≤ 20) | unsent drafts (phase 2: the native app's own file) |
| `~/.config/quickshell/user-theme.json` | the Tauri build polls it (4 s) for `ewe-theme show`; the libewe app follows `theme-tokens.json` (libewe's runtime) |
| ewe.conf `[mail]` | `remote_images` ask/always, `mark_read` open/manual, `signatures."<email>"` — `ewe-conf get mail` / `set --no-hooks` (store-only domain) |
| programs | the tools above; `xdg-open <file>` (runnable types refused) and links (the libewe app: `ewe::desktop::open` after the same http(s) check); `ewe-sync --pane mail\|google`; the FileChooser portal (Attach, Save); Gmail REST, IMAP (+ IDLE), SMTP over rustls |
| notifications | the app sends none (a toast on `new`); the plugin notifies |

**Risks found** (none changed in phase 1): the class `ewe-mail-app` is load-bearing (dock, focus,
markLaunch); `--inbox` must stay window-less; one SQLite shared by two processes with no notice
(a `--inbox` that advances Gmail's historyId leaves the open window's list behind); `keep_accounts`
drops an account's cached rows after one failed read; `run_tool` always runs `python3 <path>`
(breaks when ewe-conf becomes Rust, RFC-016); dead: `--inbox`'s `google`/`fetched_at`/`thread`,
`data_home()`, the plugin's `state == "error"` branch; `open/` piles up; Shaun's app-name table
doesn't know ewe Mail; `warmup.sh` doesn't pre-read `/usr/bin/ewe-mail-app`.

## Shots (the recipe)

```sh
S=<scratch>/mail-port      # ref/ new/ side/ app-theme-{dark,light}/ home/
npm ci                     # Vite + the page, for the dev mock (node_modules stays in the worktree)
scripts/mock-shots.sh $S/ref                       # 0.1.0: 53 scenes × 2 themes, ~8 min
MOCK_SCENES="thread html" scripts/mock-shots.sh $S/ref
cargo build --profile fast -p ewe-mail-next
SHOTS_PARALLEL=3 scripts/shots.sh target/fast/ewe-mail-next $S        # every scene, ~2 min
scripts/shots.sh target/fast/ewe-mail-next $S thread html-w900       # some
python3 -I scripts/side.py $S                      # $S/side/<scene>-<theme>.png: ref | new + diff
```

The reference: WebKitGTK 4.1 in a headless cage (its output set to the window's size through
wlr-output-management), the clock pinned (2026-12-13 10:30, Tbilisi, en-US), the dev mock's
answers wrapped per scene before the page boots, a real virtual pointer for hover, no network
(a dead proxy + a content filter). The app's `--shot=<scene>` runs the demo (devmock.js in Rust,
the same ids, the same pinned clock) and the scene's steps; `--shot-width=` lays the root out
narrower inside cage's output.

## Known differences from 0.1.0 (phase 1)

**Fixes of 0.1.0 bugs (shot as 0.1.0 draws them; the libewe app does what 0.1.0 meant)**
- **The More menus float** (thread-menu, message-menu): 0.1.0's Menu.svelte gives the menu
  classes no CSS (`menu-floating`, `menu-button`), so the menu sat in the header's flow and the
  header grew to its height. Here it opens under its ⋯, end-aligned (Menu.svelte's own comment).
- **The list fits one pane** (inbox-w900/-w700/-w560): 0.1.0's `.split__list` (`flex: 1`, `min-width:
  auto`) grew to the unwrapped snippets (~1230 px) and the pane cut off the times, the search's
  end and the pane's right edge.

**Intended**
- Pictures shown come from the demo's fixtures in shots (0.1.0's shooter has no network: broken
  pictures). Remote pictures are fetched by Mail's own fetcher through the back end, never by the
  painter (0.1.0: WebKit under a CSP).
- A tracking pixel and a hidden picture are never fetched even with pictures on (0.1.0 fetched any
  `<img>` once pictures were allowed); `@font-face` web fonts are refused as before (`font-src
  data:`); a CSS background picture is fetched once pictures are allowed, as before (`img-src`).

**Accepted (the toolkit)**
- Text is cosmic-text's, not WebKit's: ~2 % wider, so a line near its edge wraps a word earlier
  (the empty pane's "j and k move"); no letter-spacing (the rail's account lines: `tracking-wide`).
- iced's scrollbar shows while the conversation overflows (WebKit's overlay hid it).
- The paper's top corners: the painted tile is square (tiny-skia ignores an image's radius) over
  the paper's `secondary` corners.
- Highlighted search words in a row end without "…" (rich text has no ellipsis: clipped).
- A shot's hover is drawn by the scene (`row-hover`), not by a pointer.
- The body has no text selection or copy yet (phase 2 find), nor a link's URL anywhere on hover
  (0.1.0 showed none either).
- The toast sits ~4 px lower (libewe's toaster: `window-gap` − `slide-offset` from the bottom,
  the page's `space-s + space-xs`) and its timer line runs in a shot (no `still`).
- "Load more" is the list's last row (a virtual list's rows are one height): the list ends a few
  px lower than the page's button under its rows.
- The phase-2 placeholders: compose, reply, replyall, forward, compose-suggest, compose-w900,
  drafts, settings, settings-w700 show "… comes in the next part of this port" where 0.1.0 shows
  the real thing.

## Open questions (for the lead)

1. At the switch the binary and App::ID become **`ewe-mail-app`** (the class is load-bearing:
   dock, focus-or-launch, markLaunch); the journal identifier follows (libewe logs panics under
   App::ID).
2. Unsent drafts live in WebKit's localStorage (`ewe-mail.drafts`): import them once at the
   switch (reading WebKit's sqlite file) or let them go? (phase 2 compose)
3. The two 0.1.0 bugs are fixed rather than copied (floating menus, the narrow list) — agreed?
4. The picture fetcher's agent is a bare `Mozilla/5.0` (no app name), redirects ≤ 5, no Referer,
   no cookies; a tracking pixel is a declared box ≤ 2 px or a hidden picture — enough, or also
   known tracker hosts?
5. `--version` now prints libewe's shape (`name` = App::ID, + `toolkit`); nobody reads it.
6. `ewe-mail-next` and an installed `ewe-mail-app` share `$XDG_CACHE_HOME/ewe-mail/mail.sqlite`
   (the same engine code, so the same schema) — fine for a dev build on a real account, but the
   two would each run watchers.

## Gotchas

- **CSS flex-shrink in the rail**: 0.1.0's rail (a column flex, items `height: control-md` but
  shrinkable to their line) squeezes every item when the folders don't fit: at 760 px the items are
  ~24.6 px, the brand ~28.5, Compose ~25. `layout::shrink` resolves the flexible lengths the CSS
  way; `rail::heights` feeds it the page's bases and minimums.
- **Baseline alignment** grows a list row's top line by ~0.7 px (13 px and 11 px text on one
  baseline in 18 px line boxes): 74.7 px rows, not 74; over a screen the difference is 5 px
  (`list::baseline_drop`).
- **Blitz is not `Send`** and its font context is per thread: one painter thread for the app's
  life (libewe's `blocking` starts a thread per call: the system-font scan would be paid per mail).
- **A virtual list's rows can hold buttons**: the list forwards events to rows first and skips the
  pick when a row's button took the click; the rows' hover actions are iced's `hover`.
- `jiff` 1.x: `ZonedDateTime`, `to_zoned_datetime`. ICU's weekday-only fieldset is `E` (`medium()` =
  "Thu", Intl's `short`).
- `Args::value("--demo")` takes the NEXT argument for a bare `--demo`: read `--demo=` by hand.
- A `Subscription::run_with` builder returning `impl Stream` must not capture its `&D` (`+ use<>`).
- rustls 0.23.49 deprecates `ClientConfig::builder()`: the root lock pins 0.23.46 (the Tauri
  build's) so the moved code stays byte-identical and clippy stays clean.

## libewe asks (from this port)

1. **inline_alert**: actions beside the text (a bar), and a banner whose title and description
   share a line (`view::alert` builds Mail's own).
2. **icon_button**: a destructive look (`.is-danger`) and a toggled tint (`.is-starred`) (`icon_btn`).
3. **virtual_list**: a gap between rows; the hovered index (or a hover look the row can draw) so
   a row can show its actions without iced's `hover`; rows of measured height (a list row's
   baseline-grown line).
4. **rich_text**: an ellipsis for one-line rich text (lit search words); selection + copy.
5. **side_nav** with free content (accounts as headings with a state, nested items, counts in two
   looks, a primary action under the brand) and CSS flex-shrink when it is taller than the window.
6. **image**: a corner radius tiny-skia honours (the paper's tiles).
7. **A body view**: Blitz tiles + link boxes + (later) selection as a libewe widget, shared with
   ewe Viewer (EPUB, DOCX, Markdown) — today `app/src/body/`.
8. **Text**: letter-spacing (tracking) for overlines and the rail's account lines.

## Measured

**Phase 1, 2026-12-13** — `scripts/measure.sh`, headless cage 1280×720, Ewe Dark, fixture home
(the ewe tools are stand-ins: signed out of Google, no mail account; `secret-tool`, `xdg-open`,
`ewe-sync` refused), 1 warm-up + 5 runs each, back to back: the release build of
`feat/mail-libewe` @ `3e76f54` (fat LTO, opt "s", tiny-skia/vello_cpu at 3, stripped) against the
installed `/usr/bin/ewe-mail-app` 0.1.0-beta. The box was busy (load 5–12 on 8 cores).

| | 0.1.0 (Tauri + WebKitGTK) | ewe-mail-next (libewe, tiny-skia) |
|---|---|---|
| first frame | 703 ms (574–829) | **151 ms** (148–167) |
| painted (settled: "No mail accounts yet") | 716 ms | **151 ms** |
| PSS at +5 s | 297.2 MB (ewe-mail-app 123.1 + WebKitWebProcess 148.4 + WebKitNetworkProcess 19.0 + glycin-svg 6.8 + bwrap 0.3) | **34.0 MB** (one process; the painter's font context warmed) |
| RSS at +5 s | 506.8 MB | 43.6 MB |
| processes | 5 | 1 |
| binary | 11.9 MB + webkit2gtk-4.1 + gtk3 | 31.0 MB stripped (Blitz/Stylo/Parley/vello_cpu, ICU data, the mail crates; no WebKit) |

The heavy newsletter (`--shot=heavy`: the spike's 02-marketing — nested 600 px tables, bgcolor,
a web font and an @import (refused), a preheader, @media, eight web pictures and a tracking pixel)
on the demo, the same cage, 5 runs: the list at 134 ms, the newsletter's **first screen of tiles at
250 ms** after the process started (~116 ms after the list: the thread's read, the painter's
first-use font scan, parse + style + layout + paint at 1×), all tiles at 270 ms, the settled frame
at 310 ms; **PSS 40.1 MB** with it open. With its pictures (`--shot=heavy-pictures`: Show, the
demo's fetch, the second paint): all tiles at 369 ms, PSS 43.0 MB. 0.1.0 cannot be measured on
the same mail without an account (its dev mock is a browser page); WebKit's web process alone is
148 MB before any mail is open.

Build: the release build from a cold `target/release` 10 min 25 s (`CARGO_BUILD_JOBS=3`, load ~10);
an app-only change 2 min 33 s (fat LTO). The `fast` profile reuses the spike's seeded build.

## Status

- 2026-12-13: plan written; worktree `.wt/mail-libewe` (`feat/mail-libewe` from main `75f848c`).
- 2026-12-13, **phase 0 done** (`960b58c`): the contract inventory (above); 53 reference scenes of
  0.1.0 × Ewe Dark/Light = 106 shots (`scripts/mock-shots.sh`, ~8 min; scenes.md names each one's
  data and clicks). Two 0.1.0 bugs found in them (the menus' missing CSS, the narrow list's
  overflow) — fixed in the libewe app (Known differences).
- 2026-12-13, **phase 1 done** (`3fa8fa5` core split, `be79937` the app, `7a2a171`, `3e76f54`):
  mail-core + the Tauri build on it (check/clippy/fmt green); `ewe-mail-next` — window, rail,
  list, reader, the Blitz body with the gate, plain text, attachments, banners and states, keys,
  single instance + the JSON verbs, `--shot=` on the demo, live theme. Every reference scene
  shot beside 0.1.0 in both themes and looked at: at parity except the Known differences and the
  phase-2 placeholders (compose, reply/reply all/forward, compose-suggest, drafts, settings).
  `cargo fmt`, `clippy -D warnings`, `cargo test --workspace` (mail-core 53 + e2e, app 14 + 12
  flows), `cargo ewe lint` green. Next: phase 2 (the split above), then the merge, parity, the
  Fable review (privacy: remote content, tracking, links, attachments), the switch only when the
  owner says.
