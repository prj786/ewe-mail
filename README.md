# ewe Mail

Your mail on the ewe desktop: Gmail and any other account, in one inbox.
Read, reply, forward, write, archive, star and search — one ewe window.

- **Gmail** works through your own Google client (the JSON file from the
  Google Cloud console, connected in ewe Sync → Google). ewe ships no
  Google client.
- **Any other mailbox** — your Nextcloud provider's, one you host, a work
  account — is added in ewe Sync → Mail with its address and password; the
  servers are found for you.

ewe Mail comes with the ewe desktop (a dependency of the `ewe` package from
0.51) and opens every `mailto:` link. The bar's envelope, the Inbox page and
new-mail notifications are the
[`ewe.mail`](https://github.com/prj786/ewe-plugin-mail) plugin, in the shell:
it reads them from ewe Mail (`ewe-mail-app --inbox`) and opens ewe Mail at
the message.

```
ewe-mail-app                         the window (a second launch focuses it)
ewe-mail-app mailto:… | --compose    a new message
ewe-mail-app --open <account> <folder> <id>
ewe-mail-app --inbox [--limit N]     every inbox, looked at now — one JSON line
ewe-mail-app --status | --version    one JSON line
```

A crash says why in the journal: `journalctl -t ewe-mail-app -p crit`.

The plan and the contracts between the pieces: `docs/PLAN.md`.

## Build

```
npm ci
npm test && npm run build
(cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test)
npm run tauri build -- --no-bundle        # → src-tauri/target/release/ewe-mail-app
tests/smoke.sh
```

UI work without Tauri: `npm run dev`, then `http://localhost:5178/?mock=1`.

MIT. Geist and Geist Mono are OFL (`src/assets/GEIST-LICENSE`); the icons are
Lucide (ISC, `src/assets/LUCIDE-LICENSE`).
