import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";

// Outside Tauri (a plain browser with `?mock=1`) src/lib/devmock.js answers.
// Every command here is docs/PLAN.md §3; keep the two in step.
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
