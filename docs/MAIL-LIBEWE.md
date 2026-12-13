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

## The contract inventory

## Status

- 2026-12-13: plan written; worktree `.wt/mail-libewe` (`feat/mail-libewe` from main `75f848c`).
