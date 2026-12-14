// Pure helpers for mail: addresses, subjects, quoting, times. No DOM, no
// state — tests/mail.test.js runs them in node.

// ── people ───────────────────────────────────────────────────────────────────

const EMAIL = /[^\s<>,;"()]+@[^\s<>,;"()]+\.[^\s<>,;"()]+/;

/** lower-cased, trimmed: what two spellings of one address share */
export const emailKey = (email) => String(email ?? "").trim().toLowerCase();
export const sameEmail = (a, b) => !!emailKey(a) && emailKey(a) === emailKey(b);

/**
 * "Nino Abashidze <nino@example.org>" · "nino@example.org" · "<nino@example.org>"
 * · "\"Abashidze, Nino\" <nino@example.org>" → { name, email }; null when there
 * is no address in it.
 */
export function parseAddress(s) {
  const raw = String(s ?? "").trim();
  if (!raw) return null;
  const angled = raw.match(/^(.*?)\s*<\s*([^<>]+?)\s*>\s*$/);
  if (angled) {
    const email = angled[2].trim();
    if (!EMAIL.test(email)) return null;
    let name = angled[1].trim();
    if (/^".*"$/.test(name) || /^'.*'$/.test(name)) name = name.slice(1, -1).trim();
    name = name.replace(/\\"/g, '"');
    return { name, email };
  }
  const m = raw.match(EMAIL);
  if (!m) return null;
  const email = m[0];
  // "nino@example.org (Nino)" — the old comment form
  const paren = raw.match(/\(([^)]*)\)/);
  return { name: paren ? paren[1].trim() : "", email };
}

/**
 * A typed line of recipients → [Person]. Commas and semicolons separate,
 * except inside quotes; a bare run of addresses separated by spaces works too.
 */
export function parseAddresses(s) {
  const out = [];
  const seen = new Set();
  let buf = "";
  let quoted = false;
  const flush = () => {
    const p = parseAddress(buf);
    buf = "";
    if (p && !seen.has(emailKey(p.email))) {
      seen.add(emailKey(p.email));
      out.push(p);
    }
  };
  // a complete address: "a@b" alone, or "Name <a@b>" closed
  const complete = (b) => /<[^<>]+@[^<>]+>\s*$/.test(b) || (EMAIL.test(b) && !/</.test(b));
  for (const ch of String(s ?? "")) {
    if (ch === '"') quoted = !quoted;
    if (!quoted && (ch === "," || ch === ";" || ch === "\n")) flush();
    else if (!quoted && /\s/.test(ch) && complete(buf)) flush();
    else buf += ch;
  }
  flush();
  return out;
}

/** { name, email } → "Name <email>" (or the address alone) */
export function formatPerson(p) {
  if (!p) return "";
  const name = String(p.name ?? "").trim();
  if (!name) return p.email;
  const safe = /[,;<>"()]/.test(name) ? `"${name.replace(/"/g, '\\"')}"` : name;
  return `${safe} <${p.email}>`;
}

/** the word a person goes by: their name, else the part before the @ */
export function shortName(p) {
  if (!p) return "";
  const name = String(p.name ?? "").trim();
  if (name) return name.split(/\s+/)[0];
  return String(p.email ?? "").split("@")[0] || p.email || "";
}
export const fullName = (p) => (p ? String(p.name ?? "").trim() || String(p.email ?? "") : "");

export const isMine = (email, mine = []) => mine.some((m) => sameEmail(m, email));

/** people without duplicates (by address) and without my own addresses */
export function dedupe(people, mine = []) {
  const out = [];
  const seen = new Set();
  for (const p of people || []) {
    if (!p || !p.email) continue;
    const k = emailKey(p.email);
    if (seen.has(k) || isMine(p.email, mine)) continue;
    seen.add(k);
    out.push({ name: String(p.name ?? ""), email: p.email });
  }
  return out;
}

/**
 * The line of names on a list row: who wrote, newest first, "me" for my own
 * addresses, never twice: "Nino, Dato, me". Alone it is the full name.
 */
export function peopleLine(people, mine = [], max = 3) {
  const list = people || [];
  if (list.length === 1) return isMine(list[0].email, mine) ? "me" : fullName(list[0]);
  const names = [];
  for (const p of list) {
    const n = isMine(p.email, mine) ? "me" : shortName(p);
    if (!names.includes(n)) names.push(n);
  }
  if (names.length <= max) return names.join(", ");
  return `${names.slice(0, max).join(", ")} +${names.length - max}`;
}

/**
 * The letters an avatar shows: the first letter of the first two words.
 * Never uppercased by force — Georgian has no capitals (uppercasing turns
 * Mkhedruli into Mtavruli). An address has one letter.
 */
export function initials(name, email = "") {
  const n = String(name ?? "").trim();
  if (!n) {
    const ch = Array.from(String(email ?? "").trim())[0] || "";
    return /\p{L}/u.test(ch) ? ch.toLocaleUpperCase() : "";
  }
  const words = n.split(/\s+/).filter((w) => /\p{L}/u.test(w));
  const first = (w) => {
    const ch = Array.from(w).find((c) => /\p{L}/u.test(c)) || "";
    return /[ა-ჿᲐ-Ჿ]/.test(ch) ? ch : ch.toLocaleUpperCase();
  };
  return words.slice(0, 2).map(first).join("");
}

// ── subjects ─────────────────────────────────────────────────────────────────

const PREFIX = /^\s*((re|aw|sv|antw|ref|fwd?|fw|wg|tr|vs)\s*(\[\d+\])?\s*:\s*)+/i;

/** "Re: Re: Fwd: Dinner" → "Dinner" */
export const stripPrefixes = (s) => String(s ?? "").replace(PREFIX, "").trim();

/** a subject that never piles up: "Re: Dinner", whatever it was before */
export function replySubject(subject) {
  const base = stripPrefixes(subject);
  return base ? `Re: ${base}` : "Re:";
}
export function forwardSubject(subject) {
  const base = stripPrefixes(subject);
  return base ? `Fwd: ${base}` : "Fwd:";
}

// ── quoting ──────────────────────────────────────────────────────────────────

/** "Thu, 27 Nov 2026 at 14:20" — the date in a quote header */
export function quoteDate(ts, locale = "en-GB") {
  const d = new Date(ts);
  const day = new Intl.DateTimeFormat(locale, { weekday: "short", day: "numeric", month: "short", year: "numeric" }).format(d);
  const time = new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" }).format(d);
  return `${day} at ${time}`;
}

/** every line of the text behind "> " ("> " again in front of a quoted one) */
export const quoteLines = (text) =>
  String(text ?? "")
    .replace(/\r\n?/g, "\n")
    .replace(/\s+$/, "")
    .split("\n")
    .map((l) => (l.startsWith(">") ? `>${l}` : `> ${l}`))
    .join("\n");

/** the body of a reply: two empty lines to write in, then the quote */
export function replyBody(msg, locale) {
  const who = fullName(msg.from) || "they";
  return `\n\nOn ${quoteDate(msg.date, locale)}, ${who} wrote:\n${quoteLines(msg.text)}`;
}

/** the body of a forward: a header block over the message as it was */
export function forwardBody(msg, locale) {
  const line = (k, v) => (v ? `${k}: ${v}\n` : "");
  const list = (people) => (people || []).map(formatPerson).join(", ");
  const head =
    "---------- Forwarded message ----------\n" +
    line("From", formatPerson(msg.from)) +
    line("Date", quoteDate(msg.date, locale)) +
    line("Subject", msg.subject) +
    line("To", list(msg.to)) +
    line("Cc", list(msg.cc));
  return `\n\n${head}\n${String(msg.text ?? "").replace(/\r\n?/g, "\n").replace(/\s+$/, "")}\n`;
}

// ── who a reply goes to ──────────────────────────────────────────────────────

/** Reply: to Reply-To, else From; a message I sent myself goes back to its To */
export function replyRecipients(msg, mine = []) {
  const from = msg.from ? [msg.from] : [];
  if (msg.from && isMine(msg.from.email, mine)) return { to: dedupe(msg.to, mine), cc: [] };
  const target = msg.reply_to && msg.reply_to.length ? msg.reply_to : from;
  return { to: dedupe(target, mine), cc: [] };
}

/**
 * Reply all: the sender (or Reply-To) plus everyone in To, minus my own
 * addresses, no duplicates; Cc keeps its people, minus mine and anyone in To.
 */
export function replyAllRecipients(msg, mine = []) {
  const target = msg.reply_to && msg.reply_to.length ? msg.reply_to : msg.from ? [msg.from] : [];
  let to = dedupe([...target, ...(msg.to || [])], mine);
  if (!to.length) to = dedupe(msg.to, []); // I wrote to myself: keep it
  const inTo = new Set(to.map((p) => emailKey(p.email)));
  const cc = dedupe(msg.cc, mine).filter((p) => !inTo.has(emailKey(p.email)));
  return { to, cc };
}

// ── the signature ────────────────────────────────────────────────────────────

const SIG_SEP = "\n\n-- \n";

/** the signature under the text, once: a text that already carries it is left */
export function withSignature(text, signature) {
  const sig = String(signature ?? "").replace(/\s+$/, "");
  const body = String(text ?? "");
  if (!sig) return body;
  if (body.includes(`${SIG_SEP}${sig}`)) return body;
  // a reply puts the signature between what I write and the quote
  const q = body.search(/\n\nOn .+ wrote:\n|\n\n-{5,} Forwarded message -{5,}\n/);
  if (q >= 0) return body.slice(0, q) + SIG_SEP + sig + body.slice(q);
  return body.replace(/\s+$/, "") + SIG_SEP + sig;
}

/** the From account changed: its signature replaces the old one (or is added) */
export function swapSignature(text, oldSig, newSig) {
  const body = String(text ?? "");
  const old = String(oldSig ?? "").replace(/\s+$/, "");
  const next = String(newSig ?? "").replace(/\s+$/, "");
  if (old && body.includes(`${SIG_SEP}${old}`)) {
    return body.replace(`${SIG_SEP}${old}`, next ? `${SIG_SEP}${next}` : "");
  }
  return withSignature(body, next);
}

// ── times ────────────────────────────────────────────────────────────────────

const sameDay = (a, b) => a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
const daysApart = (a, b) =>
  Math.round((new Date(b.getFullYear(), b.getMonth(), b.getDate()) - new Date(a.getFullYear(), a.getMonth(), a.getDate())) / 86400000);

/** the time of day, by the person's locale (12 or 24 hours) */
export const clock = (ts, locale = undefined) => new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" }).format(new Date(ts));

/** a short "when" for a list row: now · 5 min · 14:20 · Yesterday · Mon · 17 Nov · 17 Nov 2025 */
export function when(ts, now = Date.now(), locale = undefined) {
  if (!ts) return "";
  const d = new Date(ts);
  const n = new Date(now);
  const mins = Math.floor((now - ts) / 60000);
  if (mins < 1 && mins > -5) return "now";
  if (mins >= 1 && mins < 60) return `${mins} min`;
  if (sameDay(d, n)) return clock(ts, locale);
  const days = daysApart(d, n);
  if (days === 1) return "Yesterday";
  if (days > 1 && days < 7) return new Intl.DateTimeFormat(locale, { weekday: "short" }).format(d);
  const opts = { day: "numeric", month: "short" };
  if (d.getFullYear() !== n.getFullYear()) opts.year = "numeric";
  return new Intl.DateTimeFormat(locale, opts).format(d);
}

/** the full date over an open message: "Thursday, 27 November 2026 · 14:20" */
export function fullDate(ts, locale = undefined) {
  const d = new Date(ts);
  const day = new Intl.DateTimeFormat(locale, { weekday: "long", day: "numeric", month: "long", year: "numeric" }).format(d);
  return `${day} · ${clock(ts, locale)}`;
}

// ── sizes ────────────────────────────────────────────────────────────────────

/** 123456 → "123 KB"; one decimal under 10: "2.1 MB" (Writing guide) */
export function fileSize(bytes) {
  const b = Math.max(0, Number(bytes) || 0);
  if (b < 1000) return `${b} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = b;
  let i = -1;
  do {
    v /= 1000;
    i++;
  } while (v >= 1000 && i < units.length - 1);
  const s = v < 10 ? v.toFixed(1).replace(/\.0$/, "") : String(Math.round(v));
  return `${s} ${units[i]}`;
}

// ── search ───────────────────────────────────────────────────────────────────

/** text → [{ text, hit }]: the query's words lit, case-insensitively */
export function highlight(text, query) {
  const s = String(text ?? "");
  const words = String(query ?? "")
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  if (!s || !words.length) return s ? [{ text: s, hit: false }] : [];
  const re = new RegExp(`(${words.join("|")})`, "gi");
  const out = [];
  let last = 0;
  let m;
  while ((m = re.exec(s))) {
    if (m.index > last) out.push({ text: s.slice(last, m.index), hit: false });
    out.push({ text: m[0], hit: true });
    last = m.index + m[0].length;
    if (!m[0]) re.lastIndex++;
  }
  if (last < s.length) out.push({ text: s.slice(last), hit: false });
  return out;
}

// ── links ────────────────────────────────────────────────────────────────────

/** text → [{ text }, { text, url }]: web links become links, nothing else does */
export function linkify(text) {
  const out = [];
  const re = /https?:\/\/[^\s<>"']+/g;
  const s = String(text ?? "");
  let last = 0;
  let m;
  while ((m = re.exec(s))) {
    let url = m[0];
    const trail = url.match(/[.,;:!?)\]}]+$/);
    if (trail) url = url.slice(0, -trail[0].length);
    if (!url) continue;
    if (m.index > last) out.push({ text: s.slice(last, m.index) });
    out.push({ text: url, url });
    last = m.index + url.length;
    re.lastIndex = last;
  }
  if (last < s.length) out.push({ text: s.slice(last) });
  return out;
}

/** "mailto:a@b?cc=c@d&subject=Hi&body=Hello" → { to, cc, bcc, subject, body } */
export function parseMailto(url) {
  const s = String(url ?? "");
  if (!/^mailto:/i.test(s)) return null;
  const rest = s.slice(7);
  const q = rest.indexOf("?");
  const dec = (x) => {
    try {
      return decodeURIComponent(x.replace(/\+/g, "%20"));
    } catch {
      return x;
    }
  };
  const out = { to: parseAddresses(dec(q >= 0 ? rest.slice(0, q) : rest)), cc: [], bcc: [], subject: "", body: "" };
  if (q >= 0) {
    for (const part of rest.slice(q + 1).split("&")) {
      const [k, ...v] = part.split("=");
      const val = dec(v.join("="));
      const key = k.toLowerCase();
      if (key === "to") out.to.push(...parseAddresses(val));
      else if (key === "cc") out.cc.push(...parseAddresses(val));
      else if (key === "bcc") out.bcc.push(...parseAddresses(val));
      else if (key === "subject") out.subject = val;
      else if (key === "body") out.body = val;
    }
  }
  out.to = dedupe(out.to);
  out.cc = dedupe(out.cc);
  out.bcc = dedupe(out.bcc);
  return out;
}

/** which Lucide glyph says this attachment */
export function fileIcon(mime, name = "") {
  const m = String(mime ?? "").toLowerCase();
  const n = String(name ?? "").toLowerCase();
  if (m.startsWith("image/")) return "image";
  if (m === "application/pdf" || n.endsWith(".pdf")) return "fileText";
  if (m.startsWith("text/")) return "fileText";
  return "file";
}

// ── pictures ─────────────────────────────────────────────────────────────────

/**
 * May this message load pictures from the web? Only when the person said so:
 * Show for this message (`shown`), Always for this sender (`m.trusted`, or
 * `trusted` this session), or the setting `remote_images = "always"`.
 *
 * `m.remote` does NOT decide this. It is the back end's text scan of the
 * cleaned HTML and a scan can miss what the engine still fetches (CSS
 * escapes, a leading space, a line continuation — 0.1.0 trusted it and a
 * "local" mail loaded its tracking picture unasked). `remote` only decides
 * whether the "Pictures are hidden" bar is worth showing.
 */
export function picturesAllowed(m, { remoteImages = "ask", trusted = {}, shown = {} } = {}) {
  if (!m) return false;
  if (remoteImages === "always") return true;
  if (m.trusted) return true;
  if (m.from && trusted[emailKey(m.from.email)]) return true;
  return !!shown[m.id];
}

/**
 * The CSP an HTML message's frame starts with: no network at all, pictures
 * from the web only when `pictures` (picturesAllowed) is true. Inline data:
 * pictures always show; fonts only as data:, CSS only inline.
 */
export function frameCsp(pictures) {
  const img = pictures === true ? "img-src data: https: http:" : "img-src data:";
  return `default-src 'none'; style-src 'unsafe-inline'; ${img}; font-src data:`;
}
