# ewe Mail

Your mail on the ewe desktop: Gmail and any other account, in one inbox.
Read, reply, forward, write, archive, star and search — one ewe window.

- **Gmail** works through your own Google client (the JSON file from the
  Google Cloud console, connected in ewe Sync → Google). ewe ships no
  Google client.
- **Any other mailbox** — your Nextcloud provider's, one you host, a work
  account — is added in ewe Sync → Mail with its address and password; the
  servers are found for you.

The bar's envelope, the Inbox page and new-mail notifications are the
[`ewe.mail`](https://github.com/prj786/ewe-plugin-mail) plugin, in the shell;
it opens ewe Mail for everything it has no room for.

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
