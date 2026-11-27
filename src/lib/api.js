import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";

// Outside Tauri (a plain browser with `?mock=1`) src/lib/devmock.js answers.
// Every command here is docs/PLAN.md §3.2; keep the two in step. Arguments
// are camelCase here; Tauri maps them to the Rust side's snake_case.
const mock = () => window.__EWE_MAIL_MOCK__;
const invoke = (cmd, args) => (mock() ? mock().invoke(cmd, args) : tauriInvoke(cmd, args));

/** subscribe to a backend event; resolves to the unsubscribe function */
export const listen = (event, cb) => (mock() ? mock().listen(event, cb) : tauriListen(event, cb));
export const inTauri = () => !!window.__TAURI_INTERNALS__;

// the look
export const dePrefs = () => invoke("de_prefs");
export const themeTokens = () => invoke("theme_tokens");

// the app
/** what this launch asked for: { kind: "compose", to, cc, bcc, subject, body } | { kind: "open", account, folder, id } | null */
export const takeLaunch = () => invoke("take_launch");

// accounts and folders
/** { accounts: [Account], google: { client, signed_in, mail }, sync_app } */
export const accounts = () => invoke("accounts");
export const refreshAccounts = () => invoke("refresh_accounts");
/** [Folder], roles first */
export const folders = (account) => invoke("folders", { account });

// the lists
/** { rows: [Row], cursor, source: "live"|"cache", offline } — 50 rows a page */
export const conversations = (account, folder, query = "", cursor = null) =>
  invoke("conversations", { account, folder, query, cursor });
/** { messages: [Message] } oldest first */
export const thread = (account, folder, threadId) => invoke("thread", { account, folder, thread: threadId });
/** Message */
export const message = (account, folder, id) => invoke("message", { account, folder, id });

// flags and moves
export const mark = (account, folder, ids, what) => invoke("mark", { account, folder, ids, what });
/** { ok, undo: { folder, ids } | null } */
export const moveTo = (account, folder, ids, to) => invoke("move_to", { account, folder, ids, to });

// writing
export const send = (draft) => invoke("send", { draft });
/** [{ token, name, size }] — [] when cancelled */
export const attachPick = () => invoke("attach_pick");
export const attachDropped = (paths) => invoke("attach_dropped", { paths });
export const suggest = (prefix) => invoke("suggest", { prefix });

// attachments of a message
export const attachmentSave = (account, folder, id, index) => invoke("attachment_save", { account, folder, id, index });
export const attachmentOpen = (account, folder, id, index) => invoke("attachment_open", { account, folder, id, index });

// pictures, settings, the outside
export const trustSender = (email) => invoke("trust_sender", { email });
/** { remote_images: "ask"|"always", mark_read: "open"|"manual", signatures: { email: text } } */
export const settings = () => invoke("settings");
export const setSetting = (key, value) => invoke("set_setting", { key, value });
export const openLink = (url) => invoke("open_link", { url });
export const openSync = (pane) => invoke("open_sync", { pane });

/** files dragged onto the window (Tauri's own event; nothing in the browser) */
export async function onFileDrop(cb) {
  if (mock() || !inTauri()) return () => {};
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview().onDragDropEvent((e) => cb({ type: e.payload.type, paths: e.payload.paths || [] }));
}

/**
 * Closing the window while a message waits out its Undo: hold the close,
 * send it, then close. `pending()` says whether anything waits; `flush()`
 * sends it. Outside Tauri there is no close to hold.
 */
export async function onCloseHeld(pending, flush) {
  if (mock() || !inTauri()) return () => {};
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  const win = getCurrentWindow();
  return win.onCloseRequested(async (event) => {
    if (!pending()) return;
    event.preventDefault();
    try {
      await flush();
    } finally {
      await win.destroy();
    }
  });
}
