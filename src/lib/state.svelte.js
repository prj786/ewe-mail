// Everything the window knows, and everything it can do.
//
// Rust is the source of truth; this is a reading of it. Commands ask
// (api.js), the `mail` event says when to ask again (onEvent). Nothing here
// outlives the window except unsent drafts (drafts.js, local storage).

import * as api from "./api.js";
import * as drafts from "./drafts.js";
import { toast, fail, dismissToast } from "./toast.svelte.js";
import {
  parseAddresses, replySubject, forwardSubject, replyBody, forwardBody, replyRecipients, replyAllRecipients,
  withSignature, swapSignature, dedupe, fullName, shortName, emailKey, isMine, peopleLine
} from "./mail.js";

export const ROLES = ["inbox", "starred", "sent", "drafts", "archive", "all", "spam", "trash", "important"];
export const ROLE_ICON = {
  inbox: "inbox", starred: "star", sent: "send", drafts: "fileText", archive: "archive", all: "mails",
  spam: "spam", trash: "trash", important: "flag", "": "folder"
};
const UNDO_SEND_MS = 5000;
const FOCUS_REFRESH_MS = 30000;

export const app = $state({
  boot: "starting", // starting | ready | failed
  error: "",
  accounts: [],
  google: { client: false, signed_in: false, mail: "none" },
  syncApp: true,
  folders: {}, // account id → [Folder]
  route: "mail", // mail | settings
  now: Date.now(),

  // the list
  sel: { account: null, folder: "inbox" }, // account null = every account; folder a role or an id
  query: "",
  rows: [],
  cursor: null,
  source: "live",
  offline: false,
  listReady: false,
  listBusy: false,
  moreBusy: false,
  hilite: null, // the row key the keys point at

  // the reading pane
  open: null, // { key, account, folder, thread, messages, loading, error }
  expanded: {}, // message id → open or collapsed, when chosen by hand
  shown: {}, // message id → pictures shown this once
  trusted: {}, // sender → pictures always (what trust_sender was told this session)

  // writing
  compose: null, // see newCompose()
  outbox: [], // sent, held for Undo: { id, draft, compose, timer, at }
  localDrafts: [], // unsent, from local storage

  settings: { remote_images: "ask", mark_read: "open", signatures: {} },
  settingsReady: false,
  dropping: false
});

// ── reading the state ──────────────────────────────────────────────────────

const myEmails = $derived(app.accounts.map((a) => a.email));
const current = $derived(app.sel.account ? app.accounts.find((a) => a.id === app.sel.account) ?? null : null);

export const view = {
  get myEmails() {
    return myEmails;
  },
  get account() {
    return current;
  },
  account(id) {
    return app.accounts.find((a) => a.id === id) ?? null;
  },
  /** the folder record for an id or a role in that account */
  folder(account, idOrRole) {
    const list = app.folders[account] || [];
    return list.find((f) => f.id === idOrRole) || list.find((f) => f.role === idOrRole && idOrRole) || null;
  },
  /** what the list is: "All inboxes", "Inbox · me@example.org" */
  get title() {
    if (!app.sel.account) return "All inboxes";
    const f = this.folder(app.sel.account, app.sel.folder);
    return f ? f.name : app.sel.folder;
  },
  get subtitle() {
    if (!app.sel.account) return app.accounts.length > 1 ? `${app.accounts.length} accounts` : "";
    return current ? current.email : "";
  },
  get unreadTotal() {
    return app.accounts.reduce((n, a) => n + (a.unread || 0), 0);
  },
  /** accounts a message can go out from */
  get senders() {
    return app.accounts.filter((a) => a.can_send);
  },
  get hasAccounts() {
    return app.accounts.length > 0;
  },
  /** the row that is open, from the list (null once it moved away) */
  get openRow() {
    return app.open ? app.rows.find((r) => r.key === app.open.key) ?? null : null;
  },
  isMine: (email) => isMine(email, myEmails),
  names: (people) => peopleLine(people, myEmails),
  /** may this message load its pictures from the web? */
  picturesAllowed(m) {
    if (!m || !m.remote) return true;
    if (app.settings.remote_images === "always") return true;
    if (m.trusted) return true;
    if (m.from && app.trusted[emailKey(m.from.email)]) return true;
    return !!app.shown[m.id];
  },
  /** is this message shown in full (the newest and the unread ones are, by default) */
  isExpanded(m, i, n) {
    if (m.id in app.expanded) return app.expanded[m.id];
    return i === n - 1 || !!m.unread;
  },
  /** the account states worth a banner, with what fixes them */
  get banners() {
    const out = [];
    // every account out of reach is one fact, said once
    const allOffline = app.accounts.length > 0 && app.accounts.every((a) => a.state === "offline");
    if (allOffline) out.push({ id: "offline", tone: "", icon: "wifiOff", title: "Offline", desc: "Showing what was here last.", action: null });
    for (const a of app.accounts) {
      if (a.state === "ok" || a.state === "connecting") continue;
      const who = a.email;
      if (a.state === "offline") {
        if (!allOffline) out.push({ id: a.id, tone: "", icon: "wifiOff", title: `Offline — ${who}`, desc: a.message || "Showing what was here last.", action: null });
      }
      else if (a.state === "auth") out.push({ id: a.id, tone: "warning", icon: "key", title: a.message || `Sign in again for ${who}`, desc: "", action: { label: "Open ewe Sync", run: () => openSync(a.kind === "gmail" ? "google" : "mail") } });
      else if (a.state === "keyring") out.push({ id: a.id, tone: "warning", icon: "key", title: a.message || `No password for ${who}`, desc: "", action: { label: "Open ewe Sync", run: () => openSync("mail") } });
      else if (a.state === "scope") out.push({ id: a.id, tone: "info", icon: "shieldAlert", title: a.message || `Google is read-only for ${who}`, desc: "", action: { label: "Reconnect Google", run: () => openSync("google") } });
      else if (a.state === "error") out.push({ id: a.id, tone: "danger", icon: "alert", title: a.message || `${who} isn’t answering`, desc: "", action: { label: "Try again", run: () => refreshAccounts() } });
    }
    return out;
  }
};

// ── start ──────────────────────────────────────────────────────────────────

let accountsSeq = 0;
let accountsAt = 0;
async function readAccounts(refresh = false) {
  const mine = ++accountsSeq;
  const r = refresh ? await api.refreshAccounts() : await api.accounts();
  if (mine !== accountsSeq) return false;
  accountsAt = Date.now();
  const list = r?.accounts || [];
  const before = app.accounts.map((a) => a.id).join("\n");
  app.accounts = list;
  app.google = r?.google || app.google;
  app.syncApp = r?.sync_app !== false;
  // an account that left takes its selection with it
  if (app.sel.account && !list.some((a) => a.id === app.sel.account)) {
    app.sel = { account: null, folder: "inbox" };
    closeThread();
  }
  for (const a of list) if (!app.folders[a.id]) loadFolders(a.id);
  for (const id of Object.keys(app.folders)) if (!list.some((a) => a.id === id)) delete app.folders[id];
  // Another set of accounts is another list. This also settles the start:
  // a read the `accounts` event started can overtake boot's own, and then
  // boot lists before any account is known (seen live, 2026-11-27).
  if (app.boot === "ready" && list.map((a) => a.id).join("\n") !== before) loadRows();
  return true;
}

export async function refreshAccounts() {
  try {
    await readAccounts(true);
    loadRows();
  } catch (e) {
    fail(e, "Couldn’t read the accounts.");
  }
}

/** the window came back: look again when the list is older than 30 s */
export function onFocus() {
  if (app.boot !== "ready") return;
  if (Date.now() - accountsAt < FOCUS_REFRESH_MS) return;
  readAccounts(false)
    .then((ok) => ok && loadRows())
    .catch(() => {});
}

export async function loadFolders(account) {
  try {
    const list = await api.folders(account);
    if (app.accounts.some((a) => a.id === account)) app.folders[account] = list;
  } catch (e) {
    console.warn("folders", account, e);
  }
}

export async function loadSettings() {
  try {
    const s = await api.settings();
    app.settings = { remote_images: "ask", mark_read: "open", signatures: {}, ...(s || {}) };
    if (!app.settings.signatures) app.settings.signatures = {};
  } catch (e) {
    console.warn("settings", e);
  } finally {
    app.settingsReady = true;
  }
}

export async function boot() {
  app.boot = "starting";
  app.error = "";
  app.localDrafts = drafts.load();
  try {
    await Promise.all([readAccounts(false), loadSettings()]);
    app.boot = "ready";
  } catch (e) {
    app.error = String(e?.message ?? e);
    app.boot = "failed";
    return;
  }
  loadRows();
  takeLaunch();
}

// ── the list ───────────────────────────────────────────────────────────────

let rowsSeq = 0;
/** read the chosen folder's first page (or the next one with `more`) */
export async function loadRows(more = false) {
  if (app.boot !== "ready" && app.boot !== "starting") return;
  if (!app.accounts.length) {
    app.rows = [];
    app.cursor = null;
    app.listReady = true;
    return;
  }
  const mine = ++rowsSeq;
  const { account, folder } = app.sel;
  const cursor = more ? app.cursor : null;
  if (more) app.moreBusy = true;
  else app.listBusy = true;
  try {
    const r = await api.conversations(account, folder, app.query.trim(), cursor);
    if (mine !== rowsSeq) return;
    const rows = r?.rows || [];
    if (more) {
      const have = new Set(app.rows.map((x) => x.key));
      app.rows = [...app.rows, ...rows.filter((x) => !have.has(x.key))];
    } else {
      app.rows = rows;
    }
    app.cursor = r?.cursor ?? null;
    app.source = r?.source || "live";
    app.offline = !!r?.offline;
    app.listReady = true;
    if (app.hilite && !app.rows.some((x) => x.key === app.hilite)) app.hilite = app.open?.key ?? null;
  } catch (e) {
    if (mine !== rowsSeq) return;
    app.listReady = true;
    fail(e, "Couldn’t read the mail list.");
  } finally {
    if (mine === rowsSeq) {
      app.listBusy = false;
      app.moreBusy = false;
    }
  }
}

export const loadMore = () => app.cursor && !app.moreBusy && loadRows(true);

let queryTimer = null;
export function setQuery(q) {
  app.query = q;
  clearTimeout(queryTimer);
  queryTimer = setTimeout(() => loadRows(), 250);
}

export function selectFolder(account, folder) {
  if (app.sel.account === account && app.sel.folder === folder && app.route === "mail") {
    loadRows();
    return;
  }
  parkCompose();
  app.sel = { account, folder };
  app.route = "mail";
  app.rows = [];
  app.cursor = null;
  app.listReady = false;
  app.hilite = null;
  closeThread();
  loadRows();
}

export function openSettings() {
  app.route = app.route === "settings" ? "mail" : "settings";
}

// ── the reading pane ───────────────────────────────────────────────────────

let openSeq = 0;
export async function openRow(row) {
  if (!row) return;
  if (app.compose && !app.compose.inline) return; // a new message is being written in the pane
  parkCompose();
  const mine = ++openSeq;
  app.hilite = row.key;
  app.open = { key: row.key, account: row.account, folder: row.folder, thread: row.thread, messages: [], loading: true, error: "" };
  app.expanded = {};
  try {
    const r = await api.thread(row.account, row.folder, row.thread);
    if (mine !== openSeq) return;
    app.open.messages = r?.messages || [];
    app.open.loading = false;
    if (app.settings.mark_read === "open") markOpenRead();
  } catch (e) {
    if (mine !== openSeq) return;
    app.open.loading = false;
    app.open.error = String(e?.message ?? e) || "Couldn’t open this conversation.";
  }
}

export function closeThread() {
  openSeq++;
  app.open = null;
  app.expanded = {};
}

/** the open conversation's unread messages become read */
export async function markOpenRead() {
  const o = app.open;
  if (!o) return;
  const ids = o.messages.filter((m) => m.unread).map((m) => m.id);
  if (!ids.length) return;
  for (const m of o.messages) if (ids.includes(m.id)) m.unread = false;
  const row = app.rows.find((r) => r.key === o.key);
  if (row) row.unread = false;
  bumpUnread(o.account, o.folder, -ids.length);
  try {
    await api.mark(o.account, o.folder, ids, "read");
  } catch (e) {
    fail(e, "Couldn’t mark it read.");
  }
}

function bumpUnread(account, folder, by) {
  const f = (app.folders[account] || []).find((x) => x.id === folder);
  if (f) f.unread = Math.max(0, (f.unread || 0) + by);
  const a = app.accounts.find((x) => x.id === account);
  if (a && f && f.role === "inbox") a.unread = Math.max(0, (a.unread || 0) + by);
}

export function toggleExpanded(m) {
  const o = app.open;
  const i = o ? o.messages.indexOf(m) : -1;
  const now = view.isExpanded(m, i, o ? o.messages.length : 0);
  app.expanded[m.id] = !now;
}

/** read ⇄ unread, starred ⇄ not, for a whole row */
export async function markRow(row, what) {
  if (!row) return;
  const was = { unread: row.unread, starred: row.starred };
  if (what === "read" || what === "unread") {
    row.unread = what === "unread";
    if (was.unread !== row.unread) bumpUnread(row.account, row.folder, row.unread ? 1 : -1);
  } else row.starred = what === "star";
  if (app.open?.key === row.key) {
    for (const m of app.open.messages) {
      if (what === "read") m.unread = false;
      else if (what === "unread" && m === app.open.messages[app.open.messages.length - 1]) m.unread = true;
      else if (what === "star" || what === "unstar") m.starred = what === "star";
    }
  }
  try {
    const ids = what === "unread" ? row.ids.slice(-1) : row.ids;
    await api.mark(row.account, row.folder, ids, what);
  } catch (e) {
    Object.assign(row, was);
    fail(e, "Couldn’t change that.");
  }
}
export const toggleStar = (row) => markRow(row, row.starred ? "unstar" : "star");
export const toggleRead = (row) => markRow(row, row.unread ? "read" : "unread");

/** one message's flag (inside an open conversation) */
export async function markMessage(m, what) {
  const o = app.open;
  if (!o) return;
  if (what === "star" || what === "unstar") m.starred = what === "star";
  if (what === "read" || what === "unread") m.unread = what === "unread";
  const row = view.openRow;
  if (row) {
    row.starred = o.messages.some((x) => x.starred);
    row.unread = o.messages.some((x) => x.unread);
  }
  try {
    await api.mark(o.account, o.folder, [m.id], what);
  } catch (e) {
    fail(e, "Couldn’t change that.");
  }
}

const WORD = { archive: "Archived", trash: "Moved to Trash", spam: "Marked as spam", inbox: "Moved to Inbox" };

/** archive, delete, spam, inbox or a folder id — with Undo in the toast */
export async function moveRow(row, to, toName = "") {
  if (!row) return;
  const i = app.rows.indexOf(row);
  app.rows = app.rows.filter((r) => r !== row);
  if (app.open?.key === row.key) {
    closeThread();
    app.hilite = app.rows[Math.min(i, app.rows.length - 1)]?.key ?? null;
  }
  if (row.unread) bumpUnread(row.account, row.folder, -1);
  try {
    const r = await api.moveTo(row.account, row.folder, row.ids, to);
    const what = WORD[to] || `Moved to ${toName || to}`;
    const undo = r?.undo
      ? {
          label: "Undo",
          run: async () => {
            try {
              await api.moveTo(row.account, r.undo.folder, r.undo.ids, row.folder);
              if (row.unread) bumpUnread(row.account, row.folder, 1);
              loadRows();
            } catch (e) {
              fail(e, "Couldn’t undo that.");
            }
          }
        }
      : null;
    toast(`${what} · **${row.subject || "(no subject)"}**`, "info", undo);
  } catch (e) {
    fail(e, "Couldn’t move it.");
    loadRows();
  }
}
export const archiveRow = (row) => moveRow(row, "archive");
export const deleteRow = (row) => moveRow(row, "trash");

/** the folders a row can be moved to, from its account */
export function moveTargets(row) {
  if (!row) return [];
  return (app.folders[row.account] || []).filter((f) => f.id !== row.folder && !["sent", "drafts", "all", "starred", "important"].includes(f.role));
}

// ── attachments ────────────────────────────────────────────────────────────

export async function openAttachment(m, a) {
  try {
    await api.attachmentOpen(m.account, m.folder, m.id, a.index);
  } catch (e) {
    fail(e, "Couldn’t open that file.");
  }
}
export async function saveAttachment(m, a) {
  try {
    const r = await api.attachmentSave(m.account, m.folder, m.id, a.index);
    if (r?.ok) toast(`Saved **${a.name}**`, "success");
  } catch (e) {
    fail(e, "Couldn’t save that file.");
  }
}

// ── pictures ───────────────────────────────────────────────────────────────

export function showPictures(m) {
  app.shown[m.id] = true;
}
export async function trustSender(m) {
  const email = m?.from?.email;
  if (!email) return;
  app.trusted[emailKey(email)] = true;
  try {
    await api.trustSender(email);
  } catch (e) {
    fail(e, "Couldn’t remember that sender.");
  }
}

// ── writing ────────────────────────────────────────────────────────────────

let composeSeq = 0;
const newId = () => `d${Date.now().toString(36)}${(++composeSeq).toString(36)}`;

function signatureFor(accountId) {
  const a = view.account(accountId);
  return a ? app.settings.signatures?.[a.email] || "" : "";
}

function defaultSender(preferred = null) {
  const list = view.senders;
  if (!list.length) return app.accounts[0]?.id ?? "";
  if (preferred && list.some((a) => a.id === preferred)) return preferred;
  if (app.sel.account && list.some((a) => a.id === app.sel.account)) return app.sel.account;
  return list[0].id;
}

function newCompose(fields = {}) {
  const account = fields.account || defaultSender();
  const c = {
    id: fields.id || newId(),
    mode: fields.mode || "new", // new | reply | replyAll | forward
    inline: fields.mode && fields.mode !== "new" ? true : false,
    account,
    to: fields.to || [],
    cc: fields.cc || [],
    bcc: fields.bcc || [],
    subject: fields.subject || "",
    text: fields.text ?? "",
    attachments: fields.attachments || [],
    reply: fields.reply || null,
    forward: !!fields.forward,
    showCc: !!(fields.cc?.length || fields.bcc?.length),
    busy: false,
    restored: !!fields.restored
  };
  if (!fields.restored) c.text = withSignature(c.text, signatureFor(account));
  return c;
}

/** a new message in the pane (Compose, `c`, a mailto: link, a launch) */
export function startCompose(fields = {}) {
  if (!view.senders.length && app.accounts.length) {
    toast("No account can send right now.", "warning");
    return;
  }
  if (app.compose && !discardIfEmpty()) {
    // something is being written: keep it rather than lose it
    if (app.compose.inline) parkCompose();
    else {
      toast("Finish or discard the message you’re writing first.", "warning");
      return;
    }
  }
  app.route = "mail";
  app.compose = newCompose({ ...fields, mode: "new" });
  if (!app.compose.inline) closeThread();
  saveDraft();
}

/** reply, reply all or forward the message, under the thread */
export function replyTo(m, mode = "reply") {
  if (!m || !app.open) return;
  if (!view.senders.length) {
    toast("No account can send right now.", "warning");
    return;
  }
  if (app.compose && !discardIfEmpty()) parkCompose();
  const who = mode === "replyAll" ? replyAllRecipients(m, myEmails) : mode === "forward" ? { to: [], cc: [] } : replyRecipients(m, myEmails);
  app.compose = newCompose({
    mode,
    account: defaultSender(m.account),
    to: who.to,
    cc: who.cc,
    subject: mode === "forward" ? forwardSubject(m.subject) : replySubject(m.subject),
    text: mode === "forward" ? forwardBody(m) : replyBody(m),
    reply: { account: m.account, folder: m.folder, id: m.id },
    forward: mode === "forward"
  });
  saveDraft();
}

/** the From account changed: the signature follows */
export function setComposeAccount(id) {
  const c = app.compose;
  if (!c || c.account === id) return;
  c.text = swapSignature(c.text, signatureFor(c.account), signatureFor(id));
  c.account = id;
  saveDraft();
}

let draftTimer = null;
/** keep what is typed (debounced; local storage) */
export function saveDraft() {
  clearTimeout(draftTimer);
  draftTimer = setTimeout(() => {
    const c = app.compose;
    if (!c) return;
    if (keepable(c)) drafts.save(c);
    else drafts.remove(c.id); // an untouched reply is not a draft
    app.localDrafts = drafts.load();
  }, 400);
}

/** what the person typed: the text without the signature and the quoted message */
const typed = (c) =>
  String(c.text ?? "")
    .replace(/\n\n-- \n[\s\S]*$/, "")
    .replace(/\n\nOn .+ wrote:\n[\s\S]*$/, "")
    .replace(/\n\n-{5,} Forwarded message -{5,}\n[\s\S]*$/, "")
    .trim();
/** worth keeping as a draft: something typed or attached; a new message also counts its people and subject */
const keepable = (c) =>
  !!typed(c) || c.attachments.length > 0 || (c.mode === "new" && !!(String(c.subject ?? "").trim() || c.to.length || c.cc.length || c.bcc.length));
const emptyOf = (c) => !keepable(c);

/** drop a compose that says nothing; true when it was dropped (or there was none) */
function discardIfEmpty() {
  const c = app.compose;
  if (!c) return true;
  if (keepable(c)) return false;
  discardCompose(true);
  return true;
}

/** a thread or folder changes under an inline reply: it becomes a draft */
function parkCompose(any = false) {
  const c = app.compose;
  if (!c || (!c.inline && !any)) return;
  clearTimeout(draftTimer);
  if (!keepable(c)) {
    drafts.remove(c.id);
    app.localDrafts = drafts.load();
    app.compose = null;
    return;
  }
  drafts.save(c);
  app.localDrafts = drafts.load();
  app.compose = null;
  toast(c.inline ? "Your reply was kept as a draft." : "Your message was kept as a draft.", "info", {
    label: "Open",
    run: () => continueDraft(c.id)
  });
}

export function discardCompose(quiet = false) {
  const c = app.compose;
  if (!c) return;
  clearTimeout(draftTimer);
  drafts.remove(c.id);
  app.localDrafts = drafts.load();
  app.compose = null;
  if (!quiet && !emptyOf(c)) toast("Discarded", "info");
}

/** a draft from local storage comes back into the pane */
export function continueDraft(id) {
  const d = app.localDrafts.find((x) => x.id === id);
  if (!d) return;
  if (app.compose && !discardIfEmpty()) {
    toast("Finish or discard the message you’re writing first.", "warning");
    return;
  }
  app.route = "mail";
  const c = newCompose({ ...d, attachments: [], restored: true, account: defaultSender(d.account) });
  c.inline = false; // its thread may be gone: it stands on its own in the pane
  if (d.attachments?.length) toast(`${d.attachments.length === 1 ? "An attachment" : `${d.attachments.length} attachments`} didn’t survive the restart. Add ${d.attachments.length === 1 ? "it" : "them"} again.`, "warning");
  closeThread();
  app.compose = c;
}
export function dropDraft(id) {
  drafts.remove(id);
  app.localDrafts = drafts.load();
}

export async function attachPick() {
  const c = app.compose;
  if (!c) return;
  try {
    const files = await api.attachPick();
    if (!app.compose || app.compose.id !== c.id) return;
    c.attachments = [...c.attachments, ...(files || [])];
    saveDraft();
  } catch (e) {
    fail(e, "Couldn’t attach that.");
  }
}
export async function attachDropped(paths) {
  const c = app.compose;
  if (!c || !paths?.length) return;
  try {
    const files = await api.attachDropped(paths);
    if (!app.compose || app.compose.id !== c.id) return;
    c.attachments = [...c.attachments, ...(files || [])];
    saveDraft();
  } catch (e) {
    fail(e, "Couldn’t attach that.");
  }
}
export function removeAttachment(i) {
  const c = app.compose;
  if (!c) return;
  c.attachments = c.attachments.filter((_, n) => n !== i);
  saveDraft();
}

const toDraft = (c) => ({
  account: c.account,
  to: dedupe(c.to),
  cc: dedupe(c.cc),
  bcc: dedupe(c.bcc),
  subject: c.subject,
  text: c.text,
  reply: c.reply,
  forward: c.forward,
  attachments: c.attachments.map((a) => a.token)
});

/** what stops this message from going, as a sentence; "" when nothing */
export function sendProblem(c) {
  if (!c) return "";
  if (!c.account || !view.senders.some((a) => a.id === c.account)) return "Choose an account that can send.";
  if (!c.to.length && !c.cc.length && !c.bcc.length) return "Add someone to send it to.";
  return "";
}

/** Send: held for five seconds with Undo, then handed to the backend */
export function sendCompose() {
  const c = app.compose;
  if (!c) return;
  const problem = sendProblem(c);
  if (problem) {
    toast(problem, "warning");
    return;
  }
  clearTimeout(draftTimer);
  const item = { id: c.id, draft: toDraft(c), compose: c, at: Date.now(), timer: null };
  item.timer = setTimeout(() => flushSend(item), UNDO_SEND_MS);
  app.outbox = [...app.outbox, item];
  app.compose = null;
  const who = c.to[0] ? (c.to.length > 1 ? `${shortName(c.to[0])} and ${c.to.length - 1} more` : fullName(c.to[0])) : "them";
  toast(
    `Sending to **${who}**`,
    "info",
    {
      label: "Undo",
      run: () => {
        clearTimeout(item.timer);
        // by id: what sits in app.outbox is the state's proxy of `item`, not `item`
        app.outbox = app.outbox.filter((x) => x.id !== item.id);
        if (app.compose && !discardIfEmpty()) parkCompose();
        app.compose = c;
        if (!c.inline) closeThread();
      }
    },
    UNDO_SEND_MS
  );
}

async function flushSend(item) {
  clearTimeout(item.timer);
  if (!app.outbox.some((x) => x.id === item.id)) return;
  app.outbox = app.outbox.filter((x) => x.id !== item.id);
  try {
    await api.send(item.draft);
    drafts.remove(item.id);
    app.localDrafts = drafts.load();
  } catch (e) {
    drafts.save(item.compose);
    app.localDrafts = drafts.load();
    toast(`Couldn’t send: ${String(e?.message ?? e).replace(/\.$/, "")}.`, "danger", {
      label: "Edit",
      run: () => {
        if (app.compose && !discardIfEmpty()) parkCompose();
        app.compose = item.compose;
        if (!item.compose.inline) closeThread();
      }
    });
  }
}

/** the window is going: whatever is held goes now (resolves when it went) */
export function flushAll() {
  return Promise.all([...app.outbox].map((item) => flushSend(item)));
}

// ── settings ───────────────────────────────────────────────────────────────

export async function saveSetting(key, value) {
  const before = JSON.parse(JSON.stringify(app.settings));
  if (key === "remote_images" || key === "mark_read") app.settings[key] = value;
  else if (key.startsWith("signatures.")) {
    const email = key.slice("signatures.".length);
    if (value) app.settings.signatures[email] = value;
    else delete app.settings.signatures[email];
  }
  try {
    await api.setSetting(key, value);
  } catch (e) {
    app.settings = before;
    fail(e, "Couldn’t save that setting.");
  }
}

// ── the outside ────────────────────────────────────────────────────────────

export function openLink(url) {
  api.openLink(url).catch((e) => fail(e, "Couldn’t open that link."));
}
export function openSync(pane) {
  api.openSync(pane).catch((e) => fail(e, "Couldn’t open ewe Sync."));
}

/** a mailto: link, from the mail itself or a second launch */
export function composeMailto(parts) {
  if (!parts) return;
  startCompose({ to: parts.to, cc: parts.cc, bcc: parts.bcc, subject: parts.subject, text: parts.body });
}

// a launch's addresses are strings ("a@b", "Nino <a@b>"), the window's are people
const asPeople = (v) =>
  Array.isArray(v) ? dedupe(v.flatMap((x) => (typeof x === "string" ? parseAddresses(x) : [x]))) : parseAddresses(v);

export async function takeLaunch() {
  let l;
  try {
    l = await api.takeLaunch();
  } catch {
    return;
  }
  if (!l) return;
  if (l.kind === "compose") {
    startCompose({ to: asPeople(l.to), cc: asPeople(l.cc), bcc: asPeople(l.bcc), subject: l.subject || "", text: l.body || "" });
  } else if (l.kind === "open") {
    try {
      const m = await api.message(l.account, l.folder, l.id);
      // asked from outside (a notification, the plugin's row): the message
      // wins over a new one being written, which stays as a draft
      if (app.compose && !discardIfEmpty()) parkCompose(true);
      if (app.sel.account !== l.account || app.sel.folder !== l.folder) selectFolder(l.account, l.folder);
      openRow({ key: `${l.account}|${l.folder}|${m.thread}`, account: l.account, folder: l.folder, thread: m.thread });
    } catch (e) {
      fail(e, "Couldn’t open that message.");
    }
  }
}

// ── events ─────────────────────────────────────────────────────────────────

let rowsTimer = null;
function rowsSoon() {
  clearTimeout(rowsTimer);
  rowsTimer = setTimeout(() => loadRows(), 300);
}

export function onEvent(ev) {
  if (!ev || !ev.kind) return;
  switch (ev.kind) {
    case "accounts":
      readAccounts(false).catch(() => {});
      break;
    case "folders":
      if (ev.account) loadFolders(ev.account);
      break;
    case "changed": {
      const f = view.folder(ev.account, ev.folder);
      const listed =
        (!app.sel.account && f?.role === "inbox") ||
        (app.sel.account === ev.account && (app.sel.folder === ev.folder || app.sel.folder === f?.role));
      if (listed) rowsSoon();
      if (app.open && app.open.account === ev.account && app.open.folder === ev.folder) refreshOpen();
      break;
    }
    case "new":
      if (ev.count > 0) {
        const a = view.account(ev.account);
        toast(`${ev.count === 1 ? "New mail" : `${ev.count} new messages`}${a && app.accounts.length > 1 ? ` · ${a.email}` : ""}`, "info");
      }
      break;
  }
}

async function refreshOpen() {
  const o = app.open;
  if (!o || o.loading) return;
  try {
    const r = await api.thread(o.account, o.folder, o.thread);
    if (app.open !== o) return;
    const had = new Set(o.messages.map((m) => m.id));
    o.messages = r?.messages || [];
    // new in the open thread: shown and, when the setting says so, read
    if (o.messages.some((m) => !had.has(m.id)) && app.settings.mark_read === "open") markOpenRead();
  } catch {
    /* the list said something changed; the thread will be read again next time */
  }
}

// ── keys ───────────────────────────────────────────────────────────────────

/** the row the keys stand on, or the open one */
function pointed() {
  return app.rows.find((r) => r.key === app.hilite) ?? view.openRow ?? null;
}
export function moveHilite(d) {
  if (!app.rows.length) return;
  const i = app.rows.findIndex((r) => r.key === app.hilite);
  const n = i < 0 ? (d > 0 ? 0 : app.rows.length - 1) : Math.min(app.rows.length - 1, Math.max(0, i + d));
  app.hilite = app.rows[n].key;
  // reading with the keys: the open conversation follows
  if (app.open && !(app.compose && !app.compose.inline)) openRow(app.rows[n]);
}
export function keyAction(name) {
  const row = pointed();
  const newest = app.open?.messages?.[app.open.messages.length - 1] ?? null;
  switch (name) {
    case "open":
      if (row) openRow(row);
      break;
    case "archive":
      if (row) archiveRow(row);
      break;
    case "delete":
      if (row) deleteRow(row);
      break;
    case "star":
      if (row) toggleStar(row);
      break;
    case "unread":
      if (row) markRow(row, row.unread ? "read" : "unread");
      break;
    case "reply":
      if (newest) replyTo(newest, "reply");
      break;
    case "replyAll":
      if (newest) replyTo(newest, "replyAll");
      break;
    case "forward":
      if (newest) replyTo(newest, "forward");
      break;
    case "back":
      if (app.compose) {
        // Esc from outside the compose: an empty one goes, a written reply is kept
        if (emptyOf(app.compose)) discardCompose(true);
        else if (app.compose.inline) parkCompose();
      } else if (app.open) closeThread();
      else if (app.route === "settings") app.route = "mail";
      else dismissToast();
      break;
  }
}
