// Unsent drafts, kept in the webview's local storage so a closed window loses
// nothing typed (PLAN §3.4). A per-viewer convenience: server drafts are a
// later version. Every access is wrapped — a private window, a full disk or
// a blocked store leave the app working without it.

export const KEY = "ewe-mail.drafts";

const store = (s) => s ?? (typeof localStorage !== "undefined" ? localStorage : null);

/** what is kept of a compose: never the attachment tokens (they die with the process) */
export function toSaved(c) {
  return {
    id: c.id,
    mode: c.mode,
    account: c.account,
    to: c.to,
    cc: c.cc,
    bcc: c.bcc,
    subject: c.subject,
    text: c.text,
    reply: c.reply ?? null,
    forward: !!c.forward,
    attachments: (c.attachments || []).map((a) => ({ name: a.name, size: a.size })),
    saved: c.saved || Date.now()
  };
}

/** does this draft say anything worth keeping? */
export const worthKeeping = (c) =>
  !!(String(c.text ?? "").trim() || String(c.subject ?? "").trim() || (c.to || []).length || (c.cc || []).length || (c.bcc || []).length);

export function load(s) {
  try {
    const raw = store(s)?.getItem(KEY);
    const list = raw ? JSON.parse(raw) : [];
    return Array.isArray(list) ? list.filter((d) => d && d.id) : [];
  } catch {
    return [];
  }
}

function write(list, s) {
  try {
    const st = store(s);
    if (!st) return false;
    if (list.length) st.setItem(KEY, JSON.stringify(list));
    else st.removeItem(KEY);
    return true;
  } catch {
    return false;
  }
}

/** keep this draft (replacing one with the same id); an empty one is dropped */
export function save(c, s) {
  const list = load(s).filter((d) => d.id !== c.id);
  if (worthKeeping(c)) list.unshift(toSaved({ ...c, saved: Date.now() }));
  return write(list.slice(0, 20), s);
}

export function remove(id, s) {
  return write(
    load(s).filter((d) => d.id !== id),
    s
  );
}
