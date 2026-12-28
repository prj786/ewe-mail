# ewe Mail on libewe — the port (2026-12-13)

> **Switched 2026-12-14: ewe Mail 0.2.0-beta is this app** (`ewe-mail-app`; the Tauri build is
> at the tag `tauri-final`). Where this file says `ewe-mail-next`, `src-tauri` or the Svelte
> page, that was before the switch (Status, Phase 4).

Owner, 2026-12-13: "start viewer, mail and player ports too". RFC-014 §6: Mail and Player last.
ewe Mail (`ewe-mail`, 0.1.0-beta, Tauri + Svelte; preinstalled since ewe 0.51; the Mail plugin
reads `--inbox`) becomes a native app on libewe. The spike: branch `spike/html-body`
(`docs/SPIKE-HTML.md`, prototype `spikes/html-body/`, worktree `.wt/spike-mail-html`).

## The rules of every libewe port (read `ewe-settings/docs/SETTINGS-LIBEWE.md` first — the newest finished port: phases, shared parts, the review's lessons; and `ewe-apps/docs/FILES-LIBEWE.md`)

1. **The design does not change.** Same views, sizes, spacing, colours (tokens), words, icons, states, keys and behaviour as the released app; the old page is the spec; English verbatim; reference shots of the old app (dark + light, every view and state, narrow widths) beside the new app's `--shot=` scenes before a view is done; tokens only (house rule 8, `cargo ewe lint`).
2. **Faster and sturdier, measured** against the installed build (first frame, PSS, the heavy cases below). Nothing blocks the UI thread; every async answer carries a sequence/target check so a late one never lands on something shown again; busy guards; re-picking a select's shown value does nothing.
3. **Same contracts.** Binary, app id = `StartupWMClass`, desktop entry + MimeType list, single instance with argument hand-over, every launch flag (`--key=value`), `--version` JSON exit 0, the files on disk. Until the switch the new binary/app id is `<name>-next`. Nothing in ewe or other apps changes.
4. Safety: never the owner's files, `~/.config`, ewe.conf, the live Hyprland/Quickshell (headless cage or the nested harness with a sandboxed HOME — `driver.sh spawn` does NOT sandbox HOME: pass `env HOME=…`); never install packages; libewe pinned at main `ddb04cb` (PR #12: Hyprland drops + the text clipboard on one data device; `0fa4886` through phase 3) (+ `[patch.crates-io] iced_tiny_skia` and `clipboard_wayland` at the same rev, tiny-skia opt-level 3); missing libewe pieces are built app-side and listed as libewe asks.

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

## Architecture (phase 3: one app)

`int/mail-phase2` merged the three slices (`mail/settings` 2592488, `mail/compose` e21fd80,
`mail/find` 96feed4 → merge `6ca438f`) and made them one app. Phase 1's map above still holds;
what the slices added and what phase 3 joined:

### The module map, as merged (`app/src`)

```
app.rs          + Message::Compose(compose::Msg), SettingsPage(settings::Msg), Find(find::Msg);
                  MailApp.compose / .settings_page / .find. `update` = `step` then
                  `after_route`: whenever the Settings page goes by ANY way (the rail, Esc, a
                  folder, a draft continued, a launch handed over through `activate`), a
                  signature still being typed is written at once (settings::page_left; a
                  second flush writes nothing: a value equal to the one shown is never written)
compose.rs      Compose.svelte + AddressField.svelte + drafts.js: ways in (Compose, c, New
                  message, mailto:/--compose, Reply/Reply all/Forward + r/a/f under the thread,
                  a kept draft), From (senders; the signature follows it, looked up by
                  settings::signature), To/Cc/Bcc chips + `suggest`, Subject, the text, attach
                  (ewe::dialog open → attach_offer; ewe::transfer drops → attach_dropped), Send
                  held UNDO_SEND with Undo, Discard (asks), parkCompose/discardIfEmpty, the drop
                  veil, `closing` (the window's close: what is held is sent, sends in flight
                  waited for ≤ CLOSE_WAIT 130 s, a failure kept as a draft)
compose/view.rs the form (pane or inline), the suggestion list (libewe Menu look), Unsent
                  drafts (libewe List look, as the Settings page's wells), the veil, "Discard
                  this message?"
compose/chips.rs the chips box (`.ewe-input--chips`: tags + a bare input that wrap, focus-within)
compose/store.rs drafts.json ($XDG_STATE_HOME/<App::ID>/, atomic, 0600, ≤ 20, never attachment
                  tokens); 0.1.0's WebKit localStorage drafts imported once from a private copy
settings.rs     Settings.svelte: Reading (remote_images, mark_read), a signature per account
                  (a text editor in `Leave`: iced reports no blur), Accounts (ewe Sync's: no
                  secret field), Keys; one `set_setting` per change, one write per setting in
                  flight, the newest wish next, a failure restores only its own setting;
                  `signature(&Settings, email)` (exact, else lower-cased) is THE lookup —
                  compose uses it
find.rs         the find bar (Ctrl+F; with nothing open the list's search), n of m, Enter /
                  Shift+Enter, F3, Ctrl+G; one selection in the conversation (Sel::Html |
                  Sel::Plain); Ctrl+C; the current match revealed (Reveal operation)
find/plain.rs   a plain body that selects and finds: phase 1's rich text paragraph drawn by
                  the app's widget with marks behind the words (libewe rich text has none)
body/worker.rs  the painter is an ACTOR: it keeps a few live Blitz documents (the oldest
                  dropped), paints tiles on demand as they scroll into view (64 MB budget),
                  answers hit tests, selection, copy and find; generations unique for the app's
                  life, a superseded drag/find skipped
body/text.rs    a live document's words: positions per inline root (Parley), Blitz's selection,
                  the selected text (inline runs on, a tab between cells, a newline between
                  blocks), find boxes
body/view.rs    the paper widget: tiles in view only, marks in their own layer (iced draws quads
                  before images within one layer), links on release, press/drag/double/triple/
                  Shift+click, which part is in view
body/prepare.rs + `tame` (nesting ≤ MAX_DEPTH 200, elements counted: > MAX_ELEMENTS 25 000 →
                  its text; text counted: > MAX_TEXT_BYTES 2 MiB → its text; the <style>s
                  together ≤ MAX_STYLE_BYTES 512 KiB and MAX_RULES 4 000, whole rules, the
                  rest dropped), trackers ≤ 3 px, URLs parsed as the painter parses them,
                  `data-ewe-pic` ties an <img> to its URL; `attr_at` reads a tag attribute
                  by attribute (the src is spliced by its own byte range)
body/engine.rs  + `Why` (TooBig | Broke | Slow) / `Piece::Failed`; the fetch list from the laid-out
                  DOM (`laid_pictures`: <img>s not tiny by computed style + backgrounds on shown,
                  not-tiny elements; an axis computed `auto` beside a length judged by the
                  laid-out box); the height held to MAX_TILES; `Live::weight` = `weigh`
                  (pictures × 8 + elements × 2 KB + HTML × 4 + text × TEXT_WEIGHT 200)
body/gate.rs    + every picture sized by its header first (`mail_core::pictures::sniff`): ≤ 4096²,
                  ≤ DOC_PIXELS per document, known formats only; fonts compared as parsed URLs
body/link.rs    `deceptive` (a one-word address: that host or under it; an address among
                  words: the same registrable domain), `site_and_rest` / `bubble` (the hover
                  bubble: the site whole, the path cut)
body/worker.rs  + STACK 256 MiB, catch_unwind per command, a fresh painter after a panic or a
                  death, documents within DOCS_BUDGET 384 MB; the queue shared (PAINTER +
                  condvars), each answer a `Reply` the watchdog can take: a command past
                  SLOW (5 s; a minute unoptimised) → its asker `Failed(Slow)`, the queue to
                  a fresh painter, the slow thread abandoned (its answers go nowhere)
mail-core       pictures::`svg_draws_alone`: an SVG parsed (roxmltree 0.21, as usvg parses it)
                  and refused with an `image`/`feImage` element (any prefix, namespace, case)
                  or a `data:` href, or when it does not parse
view/mod.rs     + `rule()`: THE 1px border-subtle rule (the reader's head, the find bar, the
                  compact rail's accounts, compose's fields) — no module builds its own
```

### Keys, Escape, subscriptions (one order)

- **Escape** (keys.rs `Key::Back`): an open menu → the find bar (find::Close: its current match
  becomes the selection) → compose's rule (an untouched draft goes, a written inline reply is
  parked, a new message stays) → the conversation → Settings → a toast. Inside a field Escape
  is the field's (the find field closes the bar; a chips field clears its text, then Discard;
  the editor leaves).
- **Subscriptions**: the engine's events, toasts, the 30 s tick, window focus/resize/scale,
  the page's keys (keys.rs), compose's (`ewe::transfer::drops` always; Ctrl+Enter while a
  draft is open and no field took it), find's (Ctrl+F, Ctrl+G, F3; Ctrl+C when no field took
  it). Ctrl+C in a field is the field's own copy.
- **Portals**: one path each, both libewe's `ewe::dialog` — `open_file` (Attach, multiple) in
  compose, `save_file` (Save attachment → attachment_write) in app.rs. Nothing prints (0.1.0
  had no print either).

### The gate after the merge (tested, `app/tests/together.rs`)

Find, selection, copy and tiles painted on demand ask nothing of the web; Show on the heavy
newsletter asks for exactly its eight pictures and never its tracking pixel, web font or
`@import`; a find over the painted pictures asks nothing more. `flows.rs`' gate tests and
`body/gate.rs`' unit tests pass unchanged on the merge.

### The review's fixes (phase 3, Fable review of `6ca438f`: BLOCK, 3 HIGH — all fixed)

Each finding has a regression test built from the review probe's crafted inputs.

| # | finding | the fix | commit | test |
|---|---|---|---|---|
| 1 HIGH | pictures fetched on open, no bar: `pictures_allowed()` was true when the engine's text scan (`names_remote`) saw no remote URL — CSS escapes (`url(\68ttp://…)`), a space before the URL, a CSS line continuation, an escaped `@font-face` slip past it | permission is ONLY Show / Always for the sender / `remote_images = always`; the bar shows when the scan says so OR the gate saw the body ask the web (`asks_for_pictures`); the first paint never shows pictures | `5c90f3c` | `tests/privacy.rs`: 8 spellings, a 127.0.0.1 listener that hears nothing, the bar up |
| 2 HIGH | 1 000 nested `<div>`s (6 KB) overflowed the painter's 2 MiB stack → SIGABRT, and the newest message re-opens it | the painter thread's stack is 256 MiB (virtual); `prepare::tame` drops tags nested deeper than 200; `clean::cap_depth` holds the raw mail to 200 levels before ammonia's parser (quadratic in depth: 6.8 s → 13 ms for 10 000 divs) | `bc14e0c`, `7dc19d6` | `tests/bombs.rs` (10 000-deep divs, tables, inline-blocks), `prepare`, `clean` |
| 3 HIGH | 70 000 `<span>`s in one block panic in Parley ("too many styles") under `panic = "abort"`; the painter dead, every body "Painting" for ever | release unwinds; every painter command under `catch_unwind`; a body that panicked answers `Failed` → shown as its text ("Shown as text"), never laid out again; the thread hands its queue to a fresh painter (fresh font context); a painter gone for any reason is restarted by the next command; bodies over 25 000 elements are not laid out at all | `bc14e0c` | `tests/bombs.rs`: a forced panic ×3, 70 000 runs, the window showing a bomb as text, Taffy's own assertion on `height: calc(1px / 0)` caught |
| 4 MED-HIGH | decompression bombs (one 470 KB `data:` PNG = 11 000² → 970 MB), a 600² table (9.7 s, 2.1 GB), documents kept by count | `mail_core::pictures::sniff` (PNG/JPEG/GIF/WebP/BMP/SVG headers): the gate (`data:` and fetched) and the fetcher refuse > 4096², formats that can't be sized first, SVGs with pictures of their own, and more than two such per document; > 25 000 elements or > 32 MB → its text; the painter keeps ≤ 384 MB of documents by weight | `bc14e0c` | gate, mail-core pictures, `tests/bombs.rs` |
| 5 MED | the real URL never shown (phishing) | the href under the pointer at the conversation's bottom left; a link whose text is itself an address on another host asks "Open this link?" (`body::deceptive`) | `d6578c5` | `body` unit cases, `tests/privacy.rs` through the window |
| 6 MED | font refusal by raw string (`HTTP://` fetched as a picture) | the fetch list is the laid-out document's own: prepare's `<img>`s (URLs parsed as the painter parses them) + the CSS backgrounds Stylo resolved on shown elements — a font is never on it; the gate compares fonts as parsed URLs | `bc14e0c` | `tests/bombs.rs` |
| 7 MED | tracker holes with pictures on (`style="width:2px"`, `width=3`, a 1×1 `div` background) | a tracker is a box of ≤ 3 px by attributes, its own style, or its computed width/height (a stylesheet's class); CSS backgrounds on such or hidden elements are never fetched | `bc14e0c` | `prepare`, `tests/bombs.rs` |
| 8 LOW-MED | `height: calc(1px / 0)` → an infinite layout into iced | the height is held to `MAX_TILES` tiles, non-finite link boxes dropped | `bc14e0c` | `tests/bombs.rs` |
| 9 LOW | the close hold wrote the drafts file once, at the end (a kill → a sent message kept as unsent → sent twice) | written after each message that went | `f4272ff` | `tests/compose.rs` (a spy back end reads the file at each send) |
| 10 LOW | `~/.cache/ewe-mail` 0755, `mail.sqlite` 0644 | folder and `open/` 0700, the database and its `-wal`/`-shm` 0600, narrowed on open (shared mail-core: the Tauri build on this branch too) | `f4272ff` | `cache.rs` |

### The re-review's fixes (Fable re-review of `7e58a2f`: 1 HIGH, 2 MED, 3 LOW — all fixed)

Each has a regression test in `app/tests/bombs.rs` built from the re-review probe's inputs
(kept tiny: headers, not decoded bombs).

| # | finding | the fix | commit | test |
|---|---|---|---|---|
| 1 HIGH | `shown_safely` searched the text for `<image`: `<svg:svg xmlns:svg=…><svg:image xlink:href="data:image/png;…">` passed and Blitz decoded the 8000² PNG in it (523 MB from a 60 KB mail, charged to no budget) | `pictures::svg_draws_alone`: the SVG parsed (roxmltree 0.21, UTF-8, entities expanded, ≤ 200 000 nodes) and refused when it does not parse, has an `image`/`feImage` element by local name (any prefix/namespace/case) or any `href` to `data:` — the gate (`data:` and fetched) and the fetcher both | `83b6781` | mail-core (10 spellings; the fetcher against a 127.0.0.1 listener), bombs.rs (as `<img>` data: and as a fetched picture) |
| 2 MED | a 4 MB `<style>` (200 000 rules) × 5 000 divs: 37.8 s in one layout, the queue (a Forget, the next message) behind it, no deadline | `tame` keeps ≤ 512 KiB / 4 000 rules of `<style>` (whole rules; quotes end at a newline as in CSS, so none hide rules); a watchdog gives up on a command past `SLOW`: `Failed(Why::Slow)` → shown as text, the queue to a fresh painter, the stuck thread's answers taken (`Reply`) | `338190a` | bombs.rs: the review's input lays out (2.0 s, debug); a stalled layout answered in ~0.3 s while a Forget and the next body are served, nothing it made lands; the window shows it as text |
| 3 MED | 8 M words (24 MB) laid out at 3.6 GB while weighed at 96 MB | > `MAX_TEXT_BYTES` 2 MiB of text → `TooBig` before parsing (3 MB measured 290 MB resident, 470 MB peak; ~1 MB already fills MAX_TILES); `weigh` counts text × 200 | `37a7135` | bombs.rs (8 M words, one 2 MiB+1 word), engine (weight) |
| 4 LOW | `tag.replacen(src, …, 1)` put the blank into an `alt`/`title` holding the same URL; the web URL stayed in `src` and the painter asked for it with pictures off | `attr_at` reads the tag as HTML does and returns the value's range; the src is spliced by it | `4067b2f` | prepare, bombs.rs (pictures off: nothing asked) |
| 5 LOW | a 1×400 `<img>` was a tracker, a 400×1 not (the paper's `img{height:auto}` drops the height attribute) | an axis computed `auto` beside a length takes the laid-out box's (an `<img>` or a non-inline box; with pictures off the blank keeps the declared box) | `cfcbe7c` | bombs.rs (the review's thin.html, stylesheet pixels) |
| 6 LOW | the hover bubble ellipsised a long host away; "Sign in at paypal.com" → evil host opened at once | `link::bubble`: the site whole, the path after it cut (one text that wraps); `deceptive` also holds every plain address among words (a scheme, `www.`, a path, or a known top level) to the href's registrable domain | `c113a58` | link (16 cases), bombs.rs through the window; shot `link-hover-long` |

Limits kept: Blitz cannot be stopped inside a layout, so a thread given up on runs to its own
end (CPU, its memory) — the caps bound that to seconds; nothing limits how many such threads
run at once (one per body given up on). Without the public suffix list a shared host's users
(`*.github.io`) count as one site in a sentence (a one-word address keeps the stricter rule).
A body shown as text was laid out as plain text on the UI thread with no size limit of its own
(as a plain mail was): both are cut at `find::plain::SHOWN_TEXT` (256 KiB, after a line) with a
line saying the rest is left out, and a folded message's line (`glance`) reads only its first
words (`tests/bombs.rs`: a 10 MB plain body and one shown as text; 3.2 s laid out in a debug
build, the window's whole view).

Noted, not changed: "Always for <sender>" keys on the From address, which a sender can spoof
(inherited from 0.1.0: a spoofed From can borrow a trusted sender's pictures permission). The
released 0.1.0 has finding 1 too (its frame's CSP allows http(s) pictures when `!m.remote`): the
lead hotfixes it on `main`, separately.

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

## Known differences from 0.1.0 (final, phase 3)

Every scene of `scripts/scenes.md` (53) and the slices' nine new ones, both themes, shot from
the merged build beside 0.1.0 and looked at (`…/scratchpad/mail-port/int/report.md`). The merged
build's shots are pixel-identical to the slices' own and to phase 1's for every scene no slice
touched (phase 3 changed no look). What still differs, deduplicated across phase 1 and the
three slices:

**Fixes of 0.1.0 bugs (shot as 0.1.0 draws them; the libewe app does what 0.1.0 meant)**
- **The More menus float** (thread-menu, message-menu): 0.1.0's Menu.svelte gives the menu
  classes no CSS (`menu-floating`, `menu-button`), so the menu sat in the header's flow and the
  header grew to its height. Here it opens under its ⋯, end-aligned (Menu.svelte's own comment).
- **The list fits one pane** (inbox-w900/-w700/-w560): 0.1.0's `.split__list` (`flex: 1`, `min-width:
  auto`) grew to the unwrapped snippets (~1230 px) and the pane cut off the times, the search's
  end and the pane's right edge.
- **Settings writes**: a failed write puts back only its own setting (0.1.0 reverted the whole
  settings object); one write per setting at a time, the newest wish next (0.1.0 could finish
  two `ewe-conf` runs out of order and keep the older value); a signature is saved when its
  field is left — a click elsewhere, Tab, Esc, the window losing focus, or the page going by
  any way, a launch's hand-over included; a mixed-case account address finds its signature
  (0.1.0 looked up the exact key only, the engine reads them back lower-cased).

**Intended (new, or decided)**
- **Find in a message** (Ctrl+F, the bar under the conversation's header, n of m, Enter /
  Shift+Enter, F3, Ctrl+G, Esc): new — 0.1.0 had no find bar. With no
  conversation open Ctrl+F is the list's search (`/`). Closing the bar makes the current match
  the selection (as a browser does).
- **Selection and copy** are the app's (0.1.0's were WebKit's): press and drag, double click
  (word), triple click (paragraph), Shift+click, Ctrl+C. Its limits: an inline-block's text is
  skipped in a selection; one newline between paragraphs (WebKit: a blank line); no auto-scroll
  while dragging at the pane's edge; CJK words are selected by Unicode word breaks (no
  dictionary); blank lines of a plain text are not highlighted; a relayout (a width change,
  pictures shown, the theme) clears the selection.
- **Links open on release**, not on press, so text inside a link can be selected.
- **A link's address shows** at the conversation's bottom left while the pointer is on it (0.1.0
  showed none) — its site always whole, only the path cut — and **a link whose text is itself
  another address** ("paypal.com" going to evil.example), or names another site among its words
  ("Sign in at paypal.com"), asks "Open this link?" first (review finding 5, re-review 6;
  `link-hover`, `link-hover-long`, `link-ask`).
- **Pictures only when the person says so** (Show, Always for the sender, Always show pictures).
  0.1.0 (and this port before the review) loaded them at once for a message its text scan
  thought had none — a scan that CSS escapes and stray spaces fool; the bar now also shows when
  the painter saw the body ask the web.
- **Remote pictures** come from Mail's own fetcher through the back end, never from the painter
  (0.1.0: WebKit under a CSP); shots show the demo's fixtures (0.1.0's shooter had no network:
  broken pictures). A tracking pixel — a box of 3 px or less by its attributes, its own style or
  a stylesheet's computed width/height — and a hidden picture are never fetched even with
  pictures on (0.1.0 fetched any `<img>` once allowed); a CSS background is fetched once
  pictures are allowed, as before, except on an element hidden or 3 px or less (and, a limit, on
  an element whose size its stylesheet does not give as a length: never judged tiny, fetched);
  `@font-face` web fonts and stylesheets/`@import` are refused as before. A picture whose header
  says more than 4096 × 4096 px, a format that cannot be sized from its header (AVIF, TIFF, ICO,
  …), an SVG with pictures of its own, or past two such per message stays blank. A list of
  known tracker hosts: later (open question 4).
- **A body too big or too odd to lay out** (> 25 000 elements, > 2 MiB of text or > 32 MB,
  one the painter failed on, or one it gave up on after 5 s) is shown as its text under
  "Shown as text" (`html-too-big`) — 0.1.0's WebKit
  would have tried (and could hang its web process). Nesting deeper than 200 levels loses its
  tags (its text stays); `<style>`s past 512 KiB or 4 000 rules together lose their later rules
  (whole rules; the body stays).
- **A text past 256 KiB** (a plain mail, or a body shown as its text) shows its first 256 KiB,
  cut after a line, and the line "The rest of this message is too long to show here." under
  it; the find, the selection and Ctrl+C see what is shown (0.1.0's WebKit laid out all of it).
  The text is shaped on the UI thread, so this bounds the window's work to ~0.3 MB whatever the
  mail; a reply quotes and a forward carries the whole text, as before.
- **Drafts** live in the app's own state file; 0.1.0's (WebKit localStorage) are imported once,
  read-only, at the first start. A message waiting out Undo stays in the drafts file until it
  has gone (a close or a crash mid-way loses nothing); Undo while another message is being
  written keeps that one (parked, as 0.1.0's parkCompose).
- **The window closes at once** while held sends finish in the background (≤ 130 s); 0.1.0
  held the window open until they went. A message that could not go is kept as a draft.
- **Chips** are made when an address field is left by Tab/Enter/a comma/a space after a whole
  address, when another field takes the keyboard, and on Send (0.1.0: also on the input's
  blur, which iced does not report).

**Accepted (the toolkit)**
- **Text** is cosmic-text's, not WebKit's: ~2 % wider, glyphs ~1 px higher, so a line near its
  edge wraps a word earlier (the empty pane's "j and k move"); no letter-spacing (the rail's
  account lines, Settings' overlines: `tracking-wide`).
- **Scrollbars** are iced's, shown while the conversation, a long draft or the Settings page
  overflows (WebKit's overlay hid them).
- **Focus rings and the caret** show at once on programmatic focus (the reply's text, the To
  field, the find field): WebKit's `:focus-visible` waited for a key.
- **From** is libewe's select (the design system's: a chevron, its own open list), not the
  page's native `<select>` with its triangle.
- **The text** of a long message scrolls inside iced's text editor (its own scrollbar); the
  signature box in Settings grows with its text to 10 lines, then scrolls (0.1.0's was two rows
  the person could drag taller).
- **libewe's switch** draws the knob's ✓/✕ with more contrast than 0.1.0's (as in ewe Settings).
- **The paper's top corners**: the painted tile is square (tiny-skia ignores an image's radius)
  over the paper's `secondary` corners.
- Highlighted search words in a row end without "…" (rich text has no ellipsis: clipped).
- A shot's hover is drawn by the scene (`row-hover`), not by a pointer.
- The toast sits ~4 px lower (libewe's toaster: `window-gap` − `slide-offset` from the bottom,
  the page's `space-s + space-xs`) and its timer line runs in a shot (no `still`).
- "Load more" is the list's last row (a virtual list's rows are one height): the list ends a few
  px lower than the page's button under its rows.
- **Drops from other apps** on Hyprland need libewe `ddb04cb` (PR #12: one data device per app,
  the text clipboard served by libewe's transfer worker), which 0.2.0 pins; before it a drop never
  arrived (Attach always worked). Not yet tried on a real Hyprland desktop.

## 0.3.0: formatting, and a click that opens (2026-12-28)

- **A click on a row opens it.** The list is libewe's virtual list: it takes the press to select,
  so a `mouse_area` or button inside a row never saw the click (0.2.0-beta: only Enter opened).
  The list now takes its picks through `.selection(…).on_select(…)`: a click opens, the arrows
  move the point. A second click on the open row does nothing. A new message being written in the
  pane is kept as a draft and the mail opens.
- **The text of a message is still plain text** (`Draft.text`); beside it `Marks`, byte ranges
  of bold, italic and links (`crates/mail-core/src/rich.rs`), moved with every edit by a diff of the
  text before and after. Lists ("• ", "1. ") and quotes ("> ") are lines of the text itself, so the
  plain part of the mail reads as it was written.
- **What is sent**: no mark, list or quote written → plain text as before; otherwise
  `multipart/alternative`, the plain text first, then HTML made by `rich::to_html` (escaped; a link
  only to http, https, mailto or tel). Drafts keep the marks (`drafts.json`: `marks`, optional).
- **Keys**: Ctrl+B, Ctrl+I, Ctrl+K (link), Ctrl+Shift+7 / 8 / 9 (numbers, bullets, quote), by
  physical key, so they work on a Georgian layout.
- **Limits**: no underline — iced's editor draws a colour and a font per range, nothing else, so it
  could not be shown while writing. cosmic-text 0.15 draws an ASCII word in the one style it starts
  with: with "Saturday" marked, the comma after it looks bold while writing; the HTML is exact.

## Open questions (for the lead; phase 3's state)

1. **Done at the switch.** At the switch the binary and App::ID become **`ewe-mail-app`** (the class is load-bearing:
   dock, focus-or-launch, markLaunch); the journal identifier follows (libewe logs panics under
   App::ID). — Phase 4's checklist assumes yes.
2. ~~Unsent drafts in WebKit's localStorage: import or let go?~~ **Built** (compose): imported
   once at the first start, read-only, from a private copy; WebKit's files untouched.
3. The 0.1.0 bugs fixed rather than copied (floating menus, the narrow list, the Settings
   writes: a failure restores only its own setting, one write per setting, the mixed-case
   signature lookup) — agreed?
4. The picture fetcher's agent is a bare `Mozilla/5.0` (no app name), redirects ≤ 5, no Referer,
   no cookies; a tracking pixel is a box ≤ 3 px (attributes, own style, computed style) or a
   hidden picture (review finding 7) — enough, or also known tracker hosts (a list: later, not
   built)?
5. `--version` prints libewe's shape (`name` = App::ID, `product`, `toolkit`, `version`); only
   `tests/smoke.sh` reads it, and it passes after the rename.
6. *(Moot since the switch: one binary.)* `ewe-mail-next` and an installed `ewe-mail-app` share `$XDG_CACHE_HOME/ewe-mail/mail.sqlite`
   (the same engine code, so the same schema) — fine for a dev build on a real account, but the
   two would each run watchers.
7. **New (phase 3)** — the window now closes at once while held sends finish in the background
   (≤ 130 s, the process lives on without a window); 0.1.0 held the window open. Keep, or hold
   the window as 0.1.0 did?
8. **New (phase 3)** — the version at the switch: 0.2.0-beta (find in a message is a feature)?
   **Owner, 2026-12-14: release it** ("yes release everything that are missing, i will test it
   on my laptop") — 0.2.0-beta.
9. **New (review)** — release is `panic = "unwind"` (the painter survives a panic in Blitz,
   a beta); a caught panic still writes one crit line to the journal (libewe's hook). Keep?
10. **New (review)** — "Always for <sender>" keys on the From address, which can be spoofed
    (0.1.0 the same). Leave, or key it on the account + a verified sender (DKIM) later?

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
- **Within one layer iced draws every quad before every image**: the find's marks and the
  selection over the paper's tiles need a layer of their own (`body/view.rs`), else they lie
  under the pictures.
- **iced's text editor and text input report no blur**: the Settings signature sits in a
  `Leave` widget that watches the focus inside it (and the window's Unfocused); compose commits
  chips when another field takes the keyboard and on Send. Leaving the Settings page by any
  route is caught once in `MailApp::update`/`activate` (`after_route`), not per caller.
- **libewe's textarea counts its padding twice into `min_rows`** (16 px too tall): Settings
  builds the signature box from iced's text editor directly.
- **The painter is one per process**: tests that fill its documents evict each other's —
  `tests/find.rs` and `tests/together.rs` serialise behind a lock (other test binaries are other
  processes).
- **Seeding a worktree's `target/`**: `cp -a --reflink=auto` from another worktree's
  `target/<profile>` (btrfs: instant) reuses every registry/git crate (Blitz/Stylo) — only the
  workspace members rebuild. Phase 3 seeded `debug` from `mail-find` and `src-tauri/target`
  from `mail-libewe`.
- **Blitz asks for pictures and fonts alike** (no `Accept` header; stylesheets say `text/css`):
  the gate cannot tell a font request from a picture's, so what is fetched is decided from the
  laid-out DOM (`ElementData::background_images`, `<img>`s), never from what the gate saw asked.
- **Judge a tracker by computed style, not by its laid-out box**: a `width:100%` picture in a
  shrinking table cell lays out 0 × 0 with pictures off (the heavy newsletter's three products);
  `node.layout_style()` + `taffy::CoreStyle::size` gives the declared lengths
  (`Dimension::into_option`). Stylo's `clone_display` is a trait method the app can't name: use
  `CoreStyle::box_generation_mode`.
- **Blitz cannot be stopped inside a layout** (no cancellation in Stylo/Taffy/Parley): the
  watchdog abandons the thread instead — its `Reply`s taken, its documents dropped on its own
  thread when it ends (a Blitz document is not `Send`). A test stalls a layout with
  `engine::stall_next_layout` and lowers the limit with `worker::set_slow_limit`.
- **The paper's `img{height:auto}` drops an `<img>`'s height attribute** from the computed
  style (author CSS beats a presentational hint): judge an `auto` axis by the laid-out box.
- **An SVG is judged by parsing it, never by searching it**: `<svg:image>`, a default namespace
  on the element or an entity hide the name from a string search; usvg resolves them.
- **A caught panic still logs**: libewe's panic hook writes the crit journal line before
  `catch_unwind` returns — `journalctl -t ewe-mail-app -p crit` shows a painter panic even
  though the window lived.
- **`panic = "unwind"` rebuilds every release dependency** (a different panic strategy): the
  first release build after the switch is a cold one (~10+ min for Stylo).
- **A rare shot flake** (1 of ~30 `html` shots under 3 parallel cages): the conversation
  header's subject was not drawn (everything else was); 16 reshoots, 4 at a time, never showed
  it again. Suspect libewe's `ellipsis` or the damage tracking of the patched tiny-skia; look
  again if it recurs.

## libewe asks (from this port, for the lead — deduplicated in phase 3)

Built app-side for now (libewe pinned at `ddb04cb` since the switch); each would let Mail drop its own copy.
Several are ewe Settings' and Komble's asks too (their numbers in brackets).

1. ~~**Drops from other apps on Hyprland** (`ewe::transfer::drops`)~~ — **done**: libewe
   `ddb04cb` (PR #12), pinned at the switch with `[patch.crates-io] clipboard_wayland`.
2. **A body view** (the HTML paper): Blitz tiles painted on demand, link boxes, selection and
   find marks over the tiles, the pointer's press/drag/double/triple/Shift+click — as a libewe
   widget, shared with ewe Viewer (EPUB, DOCX, Markdown). Today `app/src/body/` (view.rs +
   worker.rs + text.rs + engine.rs).
3. **rich_text**: selection + copy (`find/plain.rs` draws phase 1's paragraph itself with the
   marks behind the words), find marks, and an ellipsis for one-line rich text (lit search words
   in a row end clipped).
4. **Blur** for `textarea` / `text_editor` and `text_input` (`on_blur`): the Settings signature
   is wrapped in a `Leave` widget that watches the focus; compose's chips are made when another
   field takes the keyboard and on Send.
5. **textarea**: `min_rows` counts the padding twice (16 px too tall: Settings' signature box is
   the text editor built directly); grow with the text to a maximum of rows.
6. **A chips field**: libewe's input frame (`widget::input::Frame`) is crate-private and its
   Combobox's tags do not wrap (`compose/chips.rs` draws the box: tags + a bare input that wrap,
   focus-within ring).
7. **inline_alert**: actions beside the text (a bar), and a banner whose title and description
   share a line (`view::alert` builds Mail's own). [Settings 6]
8. **icon_button**: a destructive look (`.is-danger`) and a toggled tint (`.is-starred`)
   (`view::icon_btn`).
9. **virtual_list**: a gap between rows; the hovered index (or a hover look the row can draw) so
   a row can show its actions without iced's `hover`; rows of measured height (a list row's
   baseline-grown line).
10. **side_nav** with free content (accounts as headings with a state, nested items, counts in
    two looks, a primary action under the brand) and CSS flex-shrink when it is taller than the
    window. [Settings 8]
11. **image**: a corner radius tiny-skia honours (the paper's tiles). [Settings 19]
12. **Text**: letter-spacing (tracking) for overlines and the rail's account lines.
13. **Focus**: programmatic focus without a ring until a key is pressed (the reply's text, the
    find field). [Settings 17]
14. **switch**: the knob's mark as quiet as the design's; **toast**: hold/pause the timer (shots,
    hover; the Undo toast). [Settings 15, 19]
15. **scrollable**: auto-scroll while a drag selects past the edge (body and plain text).
16. **Layers**: within one layer iced draws every quad before every image, so marks over
    picture tiles need a layer of their own (`body/view.rs`) — a documented helper or a
    z-ordered overlay would do.

## Measured

**Phase 3, 2026-12-14** — `scripts/measure.sh`, headless cage 1280×720, Ewe Dark, the fixture home
of phase 1 (stand-in tools, no account), 1 warm-up + 5 runs each, back to back: the release build
of `int/mail-phase2` after the review's fixes (fat LTO, opt "s", tiny-skia/vello_cpu at 3,
stripped, **`panic = "unwind"`**) against the installed `/usr/bin/ewe-mail-app` 0.1.0-beta, and
against phase 1's release build (`3e76f54`) for the demo scenes. The box was busy (other ports
compiling: load 3–7 on 8 cores).

| | 0.1.0 (Tauri + WebKitGTK) | ewe-mail-next, phase 3 |
|---|---|---|
| first frame ("No mail accounts yet") | 828 ms (778–860) | **215 ms** (182–234) |
| PSS at +5 s | 273.4 MB (ewe-mail-app 111.6 + WebKitWebProcess 136.1 + WebKitNetworkProcess 19.0 + glycin-svg 6.7 + bwrap 0.3) | **36.5 MB** (one process) |
| RSS at +5 s | 507.7 MB | 46.0 MB |
| processes | 5 | 1 |
| binary | 11.9 MB + webkit2gtk-4.1 + gtk3 | 34.9 MB stripped (phase 1: 31.0; unwind tables ≈ +3 MB); links libfontconfig/libfreetype (Blitz's system fonts) |

On the demo (`--shot=`), merged vs phase 1, back to back:

| | phase 1 (`3e76f54`) | phase 3 |
|---|---|---|
| the heavy newsletter: list | 189 ms | 216 ms |
| … its first screen of tiles | 374 ms (185 ms after the list) | 403 ms (187 ms after the list) |
| … settled frame | 459 ms | 458 ms |
| … PSS with it open | 40.2 MB | **51.7 MB** |
| a plain conversation open (`thread`): PSS | 35.3 MB | 37.4 MB |

The heavy newsletter's +11.5 MB is the find slice's design: the laid-out Blitz document stays
alive on the painter's thread (find, selection, copy, tiles painted on demand) where phase 1
dropped it after painting; the review's fix bounds it (≤ 384 MB of documents by weight, ≤ 6).
The plain conversation's +2 MB is the larger binary (unwinding). The first frame is the same as
phase 1's when both run back to back (444 vs 449 ms on a box at load 13; 215 vs ~200 ms at load
5); phase 1's 151 ms was a quieter box. The `clean` pre-pass costs nothing on ordinary mail (it
returns the text borrowed).

Build: the release build after the switch to `unwind` rebuilt every dependency (another panic
strategy); an app-only change links in 4 min 39 s (fat LTO, load ~10).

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

## Phase 4: the switch — checklist

**Done 2026-12-14** on `mail/switch` (Status has the commits) — all but item 4 of *Before*
(the VM pass: the owner tests 0.2.0-beta on his laptop instead) and the Vault (the lead's).

The merged app is `ewe-mail-next` beside the Tauri build. The switch makes it **`ewe-mail-app`**
in the same package (`ewe-mail`), with the same contracts (the inventory above). ewe Settings'
"Phase 4" (`ewe-settings/docs/SETTINGS-LIBEWE.md`) is the model. In order:

**Before**

1. The owner's go, and the version (0.1.0-beta → **0.2.0-beta**: find in a message is new).
   Tag the last Tauri commit **`tauri-final`** (0.1.0's reference shots are regenerated from
   it: `scripts/mock-shots.sh` needs the Svelte page and the dev mock).
2. The Fable review ran in phase 3 (BLOCK, 3 HIGH) and its ten findings are fixed (the table
   in "Architecture (phase 3)"): a re-review of the fixes — `body/gate.rs`, `body/prepare.rs`,
   `body/engine.rs` (`laid_pictures`), `body/worker.rs` (catch_unwind, restart),
   `mail_core::pictures::sniff`, `clean::cap_depth`, `body::deceptive`, the close hold, the
   cache modes — before the switch.
3. libewe's pin moved to the rev that carries `fix/hyprland-drops` (drops onto compose; ask 1),
   with the `[patch.crates-io] iced_tiny_skia` rev beside it; shots and tests again.
4. A real pass on a throwaway VM (`ewe-os/run-iso.sh`), never the dev box and never the owner's
   account: a test account added through ewe Sync (or tests/standin's IMAP/SMTP/Gmail stand-ins
   on the VM), then read, search, find/select/copy, pictures Show / Always, reply with a
   signature, attach through the portal, save an attachment, send + Undo, close while a send is
   held, a `mailto:` from ewe Web, the Mail plugin's rows and notification clicks (`--open`)
   and its 2-minute `--inbox`, a real 0.1.0 profile with unsent drafts (the import), the window
   class (dock icon, focus-or-launch, markLaunch). Fix what it finds on a `mail/vm-fixes` branch.
5. The open questions above (the owner's calls).

**The names**

- `app/Cargo.toml`: package and `[[bin]]` `ewe-mail-next` → **`ewe-mail-app`** (the lib stays
  `ewe_mail`); `app.rs` `App::ID` `"ewe-mail-next"` → `"ewe-mail-app"` — the Wayland app id =
  `StartupWMClass=ewe-mail-app` (load-bearing: dock, focus-or-launch, markLaunch), the
  single-instance bus name (`org.ewe.ewe_mail_app`), the journal tag (`journalctl -t
  ewe-mail-app -p crit`: libewe logs panics under `App::ID`) and the state folder. `App::NAME`
  stays **`ewe Mail`**. `--version` then prints `"name":"ewe-mail-app"` (`tests/smoke.sh`'s
  check passes; only its default path changes to `target/release/ewe-mail-app`).
- **Drafts**: `$XDG_STATE_HOME/ewe-mail-next/drafts.json` → `$XDG_STATE_HOME/ewe-mail-app/
  drafts.json` (it follows `App::ID` through `ewe::desktop::app_state`). **The import at first
  start**: `ewe-mail-app` reads 0.1.0's WebKit localStorage once, read-only, from a private copy
  (`$XDG_DATA_HOME/io.github.prj786.ewe-mail/`, both WebKit layouts) and marks it done in its
  own state file whatever it found; WebKit's files are never touched and stay where they are
  (removing them is not ours to do). A dev box that ran `-next` imports again under the new
  id — harmless (once).
- **The shared mail cache**: `$XDG_CACHE_HOME/ewe-mail/mail.sqlite` (WAL) — the same path, the
  same mail-core code, so the same schema: 0.1.0's cache is read as it is, nothing migrates. It
  has no schema version: add one in mail-core before the first change to its tables. It stays
  shared by the window and every `--inbox` (two processes, no cross-process notice: Risks).
  `open/` (opened attachments) still piles up.
- The scripts and this file's recipes: `target/*/ewe-mail-next` → `ewe-mail-app`
  (`scripts/shots.sh`, `shot.sh`, `measure.sh` usage lines).

**The package** (`PKGBUILD`)

- `build()`: `cargo build --release --locked -p ewe-mail-app` from the workspace root — no
  `npm ci`, no Tauri CLI (the "never bare cargo build" comment goes). Keep `options=(!lto
  !debug)` (Rust's fat LTO stays in `[profile.release]`). **Build time**: a cold release build
  is Blitz/Stylo-heavy — 10 min 25 s on this box at 3 jobs (phase 1), the fat-LTO link of the
  app alone ~5 min under load (phase 3); expect 20–30 min on a 4-core GitHub runner and in
  makepkg on a laptop. Stylo's build script needs nothing extra; rusqlite is `bundled` (a C
  compiler: base-devel).
- `package()`: `install -Dm755 target/release/ewe-mail-app "$pkgdir/usr/bin/ewe-mail-app"`;
  `packaging/io.github.prj786.ewe-mail.desktop` **unchanged** (`Exec=ewe-mail-app %u`,
  `MimeType=x-scheme-handler/mailto;`, `Actions=compose` → `--compose`, `StartupWMClass=
  ewe-mail-app`; the mailto: default and Settings → Default apps keep working by its file
  name); the SVG; the PNG icons come from `src-tauri/icons/{32,64,128,256}x*.png` today — move
  them to `packaging/icons/` first and point `scripts/gen-icons.sh` there; LICENSE; the bundled
  faces' licences move from `src/assets/` to `packaging/licenses/` (libewe compiles Geist (OFL)
  and its Lucide-drawn icons into the binary: keep shipping `GEIST-LICENSE` and
  `LUCIDE-LICENSE`).
- `depends`: drop `webkit2gtk-4.1`, `gtk3`; add `wayland`, `libxkbcommon` (winit opens them with
  dlopen, as ewe Files and ewe Settings list them) and `fontconfig` (Blitz's system fonts:
  fontique → yeslogic-fontconfig-sys); keep `python` (the ewe tools), `libsecret`
  (`secret-tool`), `xdg-utils` (`xdg-open`). The ICU data for dates is compiled in (no `icu`).
- `makedepends`: `rust cargo git` (libewe is a git dependency) — no `nodejs`, `npm`.
- `release.yml`: the Arch container's `pacman -S` list loses `nodejs npm webkit2gtk-4.1 gtk3
  librsvg`; the `_tag`/`pkgver` rewrite and the release asset's name (ewe-repo's
  `publish.yml` and Komble's `first_party.rs` fetch it by name) stay.

**CI** (`.github/workflows/ci.yml`): no WebKit stack, no Node, no "Tauri npm and Rust versions
agree" step; from the workspace root `cargo fmt --all --check`, `cargo clippy --workspace
--all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (the UI tests need no
display; find's run one at a time behind their own lock), `tests/mail.sh` (mail-core's e2e
against the stand-ins), `cargo ewe lint` in `app/` (libewe's devkit), `bash -n PKGBUILD` and
the scripts. `npm test` goes: `tests/mail.test.js`' cases live in `mail_core::text`'s tests,
`tests/drafts.test.js`' in `app/tests/compose.rs` (store + import). The rust-cache key is the
root workspace, not `src-tauri`.

**What goes, what stays**

- Goes: `src-tauri/` (and the workspace's `exclude`; the `pub use mail_core::{…}` shims go with
  it), the Svelte page (`src/`, after moving `src/assets/*-LICENSE`), `index.html`,
  `package.json`, `package-lock.json`, `vite.config.js`, `svelte.config.js`, `jsconfig.json`,
  `tests/*.test.js`, `scripts/mock-shots.sh`, `scripts/mock-shot.py`,
  `scripts/vite.mock.config.js` (0.1.0's references stay in the scratch folders; regenerate
  from `tauri-final`). `src/lib/devmock.js` lives on as `app/src/demo.rs`.
- Stays: `crates/mail-core` (+ `tests/e2e.rs`), `app/` (+ `app/demo/`), `packaging/`,
  `tests/{mail.sh,smoke.sh,standin/}`, `scripts/{shot.sh,shots.sh,side.py,measure.sh,
  output-size.py,scenes.md,gen-icons.sh}`.

**What ewe and the other apps need: nothing.** Same `/usr/bin/ewe-mail-app`, the same desktop
entry and icon, app id `ewe-mail-app`, the same flags (`mailto:…`, `--compose`, `--open
<account> <folder> <id>` handed to the running window; `--inbox [--limit N]`, `--status`,
`--version` answered before any window — tested in phase 3 with a window running), the same
cache file, the same ewe.conf keys through `ewe-conf`. Check each caller on the VM:

- **The Mail plugin** (`ewe.mail`, ewe-plugin-mail, vendored in ewe): `--inbox` every 2 min (5
  on battery) and on its triggers — the same JSON (`mail_core::tools::inbox_json`, the same
  code); its rows and notification clicks exec `--open`; "Open ewe Mail" =
  `Shell.launch("io.github.prj786.ewe-mail")`; `manifest.json` (`requires.packages
  ["ewe-mail"]`, `commands ["ewe-mail-app","notify-send"]`) unchanged.
- **ewe Sync owns the account**: Mail still has no secret field; Add a mail account / Sign in /
  Reconnect / Connect Google run `ewe-sync --pane mail|google`; accounts come from `ewe-mail
  accounts` and `ewe-auth` (the ewe tools, never PATH); passwords from `secret-tool` (SMTP's
  own entry, else IMAP's). Unchanged.
- ewe's `PKGBUILD` depends on `ewe-mail` and `phases/20-packages.sh` installs it (unchanged);
  `warmup.sh` does not pre-read `/usr/bin/ewe-mail-app` (a risk found in phase 0: add it in ewe
  if the cold start matters); Komble's `first_party.rs` and ewe-repo publish by the release
  asset's name (unchanged); Shaun's app-name table still does not know ewe Mail.

**Vault** (same change): `03-Components` (ewe Mail: native on libewe, the measured numbers),
`01-Overview/Roadmap and Status.md` + `Version Ledger.md` (ewe-mail 0.2.0-beta), the Decision
Index for the intended changes under Known differences (find in a message, links on release,
tracking pixels never fetched, a failed setting restores only itself, the window closes at once
while held sends finish), `Troubleshooting Knowledge.md` + `03-Components/libewe.md`'s Build
guard (quads before images within a layer; iced reports no blur; drops on Hyprland need libewe
`ddb04cb`+ and the `clipboard_wayland` patch), `ewe-facts.json` (ewe-mail's toolkit); `project-map/.vault/vault-check.sh` green.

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
- 2026-12-13/14, **phase 2 done** (three slices, each in its own worktree off `5a2cc48`):
  settings `2592488`, compose `e21fd80`, find `3c395f5` + `96feed4`.
- 2026-12-14, **phase 3** on `int/mail-phase2`: merges `5510f57` (settings), `8428c49` (compose),
  `6ca438f` (find: Escape order, subscriptions, scenes, `Cargo.lock` regenerated); `603c06e` one
  app (compose asks settings for the signature, a typed signature written whenever Settings is
  left, `view::rule`, libewe's Menu/List looks, `tests/together.rs`). Every scene (53 + the
  slices' 9 + 3 new) shot in both themes and looked at: pixel-identical to the slices' and phase
  1's shots, the former placeholders at parity (Known differences, final). The Fable review of
  `6ca438f` (BLOCK, 3 HIGH) fixed: `5c90f3c`, `bc14e0c`, `d6578c5`, `f4272ff`, `7dc19d6` (the
  table above); every scene shot again after them: unchanged. `cargo fmt --check`, `clippy
  --workspace --all-targets -D warnings`, `cargo test --workspace --locked` (mail-core 65 + e2e;
  app 29 unit + bombs 7, compose 15, find 9, flows 12, privacy 4, settings 12, together 4),
  `cargo ewe lint`, `cargo check` in `src-tauri` green. Next: the lead's decisions (open
  questions 1, 3, 4, 7–10), a Fable re-review of the fixes, then Phase 4 only when the owner
  says.
- 2026-12-14, **the re-review's fixes** (Fable re-review of `7e58a2f`: 1 HIGH, 2 MED, 3 LOW):
  `83b6781`, `338190a`, `37a7135`, `4067b2f`, `cfcbe7c`, `c113a58` (the table under "The
  re-review's fixes"); `roxmltree` 0.21 added to mail-core (both locks). `cargo fmt --check`,
  `clippy --workspace --all-targets -D warnings`, `cargo test --workspace --locked` (mail-core
  67 + e2e; app 35 unit + bombs 15, compose 15, find 9, flows 12, privacy 4, settings 12,
  together 4), `cargo ewe lint`, `cargo check` in `src-tauri` green. Next: a look at the
  fixes by the reviewer, then the lead's decisions and Phase 4 only when the owner says.
- 2026-12-14, **phase 4: the switch → 0.2.0-beta** on `mail/switch` (owner: "yes release everything
  that are missing, i will test it on my laptop"). `b8d3c12` a plain body / a body shown as text
  lays out at most its first 256 KiB (`find::plain::SHOWN_TEXT`, cut after a line; "The rest of
  this message is too long to show here.") and `glance` stops at its limit — `tests/bombs.rs`
  with a 10 MB body; `6ba0555` main merged (0.1.1's `names_remote` applied to mail-core's
  `clean.rs`, the Tauri side's `picturesAllowed`/CSP kept until removed); `61c836d` libewe
  `ddb04cb` (PR #12) + `[patch.crates-io] clipboard_wayland` — tagged **`tauri-final`** (the last
  commit with the Tauri app); `fed6dcd` the switch (`ewe-mail-app`, src-tauri + the page + npm
  gone, packaging/icons + licenses, PKGBUILD, release.yml, ci.yml). `cargo fmt --check`, `clippy
  --workspace --all-targets --locked -D warnings`, `cargo test --workspace --locked` (mail-core 71
  + e2e; app 38 unit + bombs 16, compose 15, find 9, flows 12, privacy 4, settings 12, together
  4), `cargo ewe lint` (ddb04cb), `tests/mail.sh` green; CI green on the PR. The package built as
  release.yml builds it (podman `archlinux:base-devel`, `git archive HEAD`, `makepkg -d` as a
  non-root user, 2 jobs on 2 CPUs, the box at load ~8): **17 min 07 s** cold, a 15.3 MB package
  (binary 35.1 MB; NEEDED libfontconfig, libgcc_s, libm, libc); the packaged `--version`
  (`{"name":"ewe-mail-app",…,"toolkit":"libewe 0.1.0-alpha.1","version":"0.2.0-beta"}`),
  `--status` in a throwaway HOME (`{"accounts":[],"ok":true}`) and `tests/smoke.sh` pass; one
  headless `--shot=heavy` in cage: window 391 ms, the newsletter's first tiles 524 ms, PSS 57 MB at
  +3 s (niced on the busy box). Not done: the VM pass (the owner tests on his laptop) and the
  vault (the lead's).
