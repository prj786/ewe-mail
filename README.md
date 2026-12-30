# Mail

Your mail on the ewe desktop: Gmail and any other account, in one inbox.
Read, reply, forward, write, archive, star and search — one ewe window.
Write with bold, italic, links, lists and quotes; a message with none of them
goes out as plain text, one with any goes out as both.

- **Gmail** works through your own Google client (the JSON file from the
  Google Cloud console, connected in Sync → Google). ewe ships no
  Google client.
- **Any other mailbox** — your Nextcloud provider's, one you host, a work
  account — is added in Sync → Mail with its address and password; the
  servers are found for you.

Mail comes with the ewe desktop (a dependency of the `ewe` package from
0.51) and opens every `mailto:` link. The bar's envelope, the Inbox page and
new-mail notifications are the
[`ewe.mail`](https://github.com/prj786/ewe-plugin-mail) plugin, in the shell:
it reads them from Mail (`ewe-mail-app --inbox`) and opens Mail at
the message.

```
ewe-mail-app                         the window (a second launch focuses it)
ewe-mail-app mailto:… | --compose    a new message
ewe-mail-app --open <account> <folder> <id>
ewe-mail-app --inbox [--limit N]     every inbox, looked at now — one JSON line
ewe-mail-app --status | --version    one JSON line
```

A crash says why in the journal: `journalctl -t ewe-mail-app -p crit`.

A native ewe window since 0.2.0-beta: built on
[libewe](https://github.com/prj786/libewe) (ewe's toolkit on iced), a mail's
HTML drawn by [Blitz](https://github.com/DioxusLabs/blitz) on the CPU behind
one gate that asks the web for nothing until you say Show — no web view, one
process. The plan and the contracts between the pieces: `docs/PLAN.md`; the
port from 0.1's Tauri build (the tag `tauri-final`): `docs/MAIL-LIBEWE.md`.

## Build

```
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
(cd app && cargo ewe lint)                         # libewe's devkit: tokens only
tests/mail.sh                                      # the back end against stand-ins
cargo build --release --locked -p ewe-mail-app     # → target/release/ewe-mail-app
tests/smoke.sh
```

UI work on the demo's mail: `target/release/ewe-mail-app --demo`;
screenshots of every scene: `scripts/shots.sh` (headless, in cage).

MIT. Geist and Geist Mono are OFL (`packaging/licenses/GEIST-LICENSE`); the
icons are Lucide (ISC, `packaging/licenses/LUCIDE-LICENSE`). The app icon (`packaging/ewe-mail.svg`) is from Papirus (GPL-3.0).
