// Browser-only stand-in for the Tauri backend, so the UI can be opened (and
// screenshotted) with `npm run dev`: http://localhost:5178/?mock=1
// Never loaded inside Tauri. Everyone in here is made up.
//
//   scene=empty       no accounts at all
//   scene=one         one account (Gmail)
//   scene=scope       the Gmail account is read-only (gmail.readonly)
//   scene=offline     both accounts out of reach: cached rows
//   scheme=ewe-dark|ewe-light|a11y   the theme_tokens reply to serve — real
//                     `ewe-theme show` output in .dev-mock/ (git-ignored);
//                     without it tokens.css stands
//   open=<n>          open the n-th conversation of the list (1 = newest)
//   view=compose|settings|reply|replyall|forward   a moment to look at
//   still             no transitions or animations (screenshots); no scripted mail
//   slow=<command>    that command never answers (loading states)
//   trace=1           every command the page sends, on the console

const MIN = 60000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

const svg = (body, w, h) =>
  "data:image/svg+xml;utf8," +
  encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}">${body}</svg>`);
const banner = svg(
  `<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#f6c36a"/><stop offset="1" stop-color="#4b3a5c"/></linearGradient></defs>` +
    `<rect width="600" height="180" fill="url(#g)"/><text x="30" y="105" font-family="sans-serif" font-size="44" font-weight="700" fill="#fff">The Wool Weekly</text>`,
  600,
  180
);
const parcel = svg(
  `<rect width="120" height="120" rx="16" fill="#eef1f5"/><path d="M20 45 L60 25 L100 45 L100 85 L60 105 L20 85 Z" fill="#c9a66b"/><path d="M20 45 L60 65 L100 45" fill="none" stroke="#7a5c2e" stroke-width="3"/><path d="M60 65 V105" stroke="#7a5c2e" stroke-width="3"/>`,
  120,
  120
);

const ME_G = { name: "Ana Beridze", email: "ana.beridze@gmail.com" };
const ME_W = { name: "Ana Beridze", email: "ana@lomidze.studio" };
const NINO = { name: "Nino Abashidze", email: "nino@example.org" };
const DATO = { name: "Dato Gelashvili", email: "dato.gelashvili@example.org" };
const GIORGI = { name: "Giorgi Lomidze", email: "giorgi@lomidze.studio" };
const SALOME = { name: "Salome Kiknadze", email: "salome@lomidze.studio" };
const MARIAM = { name: "მარიამ კაპანაძე", email: "mariam@example.org" };
const WOOL = { name: "The Wool Weekly", email: "hello@woolweekly.example" };
const SHOP = { name: "Shop Sakartvelo", email: "orders@shop.example" };
const AIR = { name: "Georgian Airways", email: "no-reply@airways.example" };
const GOOGLE = { name: "Google", email: "no-reply@accounts.google.com" };
const GITHUB = { name: "GitHub", email: "notifications@github.com" };
const LUKA = { name: "Luka Meskhi", email: "luka@example.org" };

const G = "google:ana.beridze@gmail.com";
const W = "imap:ana@lomidze.studio";

export function install(params) {
  const scene = params.get("scene") || "";
  const now = Date.now();
  const still = params.has("still");
  const slow = params.get("slow");
  const trace = params.has("trace");
  const later = (ms, fn) => setTimeout(fn, still ? 0 : ms);
  // the mock starts clean: drafts a scripted moment left behind are not mail
  if (!params.has("keepdrafts")) {
    try {
      localStorage.removeItem("ewe-mail.drafts");
    } catch {
      /* no storage: nothing to clear */
    }
  }

  // ── accounts and folders ────────────────────────────────────────────────
  let accounts = [
    { id: G, kind: "gmail", email: ME_G.email, name: ME_G.name, state: "ok", message: "", can_send: true, unread: 0 },
    { id: W, kind: "imap", email: ME_W.email, name: ME_W.name, state: "ok", message: "", can_send: true, unread: 0 }
  ];
  let google = { client: true, signed_in: true, mail: "full" };
  let offline = false;
  if (scene === "empty") {
    accounts = [];
    google = { client: false, signed_in: false, mail: "none" };
  } else if (scene === "one") {
    accounts = [accounts[0]];
  } else if (scene === "scope") {
    Object.assign(accounts[0], { state: "scope", can_send: false, message: "Reconnect Google in ewe Sync to send and organise mail." });
    google.mail = "read";
  } else if (scene === "offline") {
    offline = true;
    for (const a of accounts) Object.assign(a, { state: "offline", message: "Showing what was here last." });
  }

  const folder = (account, id, name, role, depth = 0) => ({ account, id, name, role, unread: 0, total: -1, depth });
  const folders = {
    [G]: [
      folder(G, "INBOX", "Inbox", "inbox"),
      folder(G, "STARRED", "Starred", "starred"),
      folder(G, "SENT", "Sent", "sent"),
      folder(G, "DRAFT", "Drafts", "drafts"),
      folder(G, "ALL", "All mail", "all"),
      folder(G, "SPAM", "Spam", "spam"),
      folder(G, "TRASH", "Trash", "trash"),
      folder(G, "IMPORTANT", "Important", "important"),
      folder(G, "Label_12", "Receipts", ""),
      folder(G, "Label_14", "Travel", ""),
      folder(G, "Label_15", "2026", "", 1)
    ],
    [W]: [
      folder(W, "INBOX", "Inbox", "inbox"),
      folder(W, "Sent", "Sent", "sent"),
      folder(W, "Drafts", "Drafts", "drafts"),
      folder(W, "Archive", "Archive", "archive"),
      folder(W, "Junk", "Junk", "spam"),
      folder(W, "Trash", "Trash", "trash"),
      folder(W, "Clients", "Clients", ""),
      folder(W, "Clients/Lomidze", "Lomidze", "", 1),
      folder(W, "Newsletters", "Newsletters", "")
    ]
  };

  // ── the mail ────────────────────────────────────────────────────────────
  let seq = 100;
  const trusted = new Set();
  /** one message in a folder; `thread` groups them */
  const msg = (account, folder, thread, from, to, minutesAgo, subject, text, extra = {}) => ({
    account,
    folder,
    id: String(++seq),
    thread,
    message_id: `<${seq}.${thread}@mock.example>`,
    in_reply_to: "",
    references: [],
    from,
    to,
    cc: [],
    bcc: [],
    reply_to: [],
    subject,
    date: now - minutesAgo * MIN,
    unread: false,
    starred: false,
    text,
    html: null,
    remote: false,
    attachments: [],
    unsubscribe: "",
    ...extra
  });

  const newsletterHtml = `
<style>body{margin:0;font-family:Georgia,serif;color:#222}.wrap{max-width:560px;margin:0 auto;padding:24px}.btn{display:inline-block;background:#d8523e;color:#fff;padding:10px 18px;border-radius:6px;text-decoration:none;font-weight:bold}h1{font-size:26px;margin:16px 0 8px}p{line-height:1.5}.small{color:#777;font-size:12px}</style>
<div class="wrap">
<img src="https://img.woolweekly.example/issue-42/banner.png" width="560" height="168" alt="The Wool Weekly" style="display:block;width:100%;height:auto;border-radius:8px">
<h1>Issue 42 — the shearing season</h1>
<p>Good morning. This week: why Tushetian wool felts so well, a visit to a mill above Omalo, and the pattern everyone asked for after issue 40.</p>
<img src="https://img.woolweekly.example/issue-42/mill.jpg" width="560" height="320" alt="The mill" style="display:block;width:100%;height:auto;border-radius:8px">
<p><b>The mill above Omalo.</b> Three generations, one carding machine from 1961, and a view the owners say they never get tired of. We spent a day there.</p>
<p><a class="btn" href="https://woolweekly.example/issue/42">Read the issue</a></p>
<p class="small">You get this because you signed up at woolweekly.example. <a href="https://woolweekly.example/unsubscribe?u=ana">Unsubscribe</a> · <a href="mailto:hello@woolweekly.example?subject=Issue%2042">Write to us</a></p>
</div>`;

  const receiptHtml = `
<style>body{margin:0;font-family:Helvetica,Arial,sans-serif;color:#1d1d1f}.box{max-width:520px;margin:0 auto;padding:24px}table{width:100%;border-collapse:collapse}td{padding:8px 0;border-bottom:1px solid #eee;font-size:14px}.total td{font-weight:bold;border-bottom:0}.muted{color:#6e6e73;font-size:12px}</style>
<div class="box">
<img src="${parcel}" width="60" height="60" alt="">
<h2 style="margin:12px 0 4px">Your order has shipped</h2>
<p class="muted">Order 48213 · Tracking GE2026112700431</p>
<table>
<tr><td>Chikhirtma kit, 2 servings</td><td align="right">24.00 ₾</td></tr>
<tr><td>Svan salt, 200 g</td><td align="right">6.50 ₾</td></tr>
<tr><td>Delivery</td><td align="right">5.00 ₾</td></tr>
<tr class="total"><td>Total</td><td align="right">35.50 ₾</td></tr>
</table>
<p style="margin-top:20px"><a href="https://shop.example/track/GE2026112700431" style="color:#0a66c2">Track the parcel</a></p>
<p class="muted">Shop Sakartvelo · Tbilisi</p>
</div>`;

  const flightHtml = `
<style>body{margin:0;font-family:Arial,sans-serif;color:#222;background:#f4f6f8}.card{max-width:540px;margin:0 auto;background:#fff;padding:24px;border-radius:10px}.row{display:flex;justify-content:space-between;margin:10px 0}.big{font-size:28px;font-weight:bold}.k{color:#666;font-size:12px}</style>
<div class="card">
<img src="https://cdn.airways.example/logo.png" width="140" height="36" alt="Georgian Airways">
<h2>Booking confirmed — TBS → KUT</h2>
<p class="k">Booking reference <b>A7K2QX</b></p>
<div class="row"><div><div class="big">TBS</div><div class="k">Tbilisi · Fri 5 Dec · 08:10</div></div><div><div class="big">KUT</div><div class="k">Kutaisi · Fri 5 Dec · 09:05</div></div></div>
<p>Passenger: <b>Ana Beridze</b> · Seat 12A · Cabin bag included.</p>
<p class="k">Check-in opens 24 hours before departure. Your e-ticket is attached.</p>
</div>`;

  const alertHtml = `
<style>body{font-family:Roboto,Arial,sans-serif;color:#202124;margin:0}.w{max-width:480px;margin:0 auto;padding:28px 24px}h2{font-weight:400;font-size:22px}a{color:#1a73e8}.c{color:#5f6368;font-size:12px}</style>
<div class="w">
<h2>A new sign-in on Linux</h2>
<p>ana.beridze@gmail.com — we noticed a new sign-in to your Google Account on a Linux device. If this was you, you don’t need to do anything.</p>
<p><a href="https://myaccount.google.com/notifications">Check activity</a></p>
<p class="c">You received this email to let you know about important changes to your Google Account and services. <a href="mailto:no-reply@accounts.google.com?subject=unsubscribe">Unsubscribe</a></p>
</div>`;

  const store = [];
  const push = (...list) => store.push(...list);

  // Gmail inbox
  push(
    msg(G, "INBOX", "t-dinner", NINO, [ME_G], 2 * DAY / MIN + 40, "Dinner on Friday", "Are we still on for Friday? I booked Café Litera for eight, the table by the window.\n\nNino"),
    msg(G, "INBOX", "t-dinner", ME_G, [NINO], 2 * DAY / MIN, "Re: Dinner on Friday", "Yes! Eight is perfect. Shall I bring the wine or are we doing theirs?\n\nAna", { in_reply_to: "<101.t-dinner@mock.example>" }),
    msg(G, "INBOX", "t-dinner", NINO, [ME_G], 14, "Re: Dinner on Friday", "Theirs — they have the Saperavi from Khashmi you liked. Dato is coming too, and maybe Mariam if she is back from Batumi.\n\nSee you Friday!\nNino", { unread: true, cc: [DATO] }),
    msg(G, "INBOX", "t-wool", WOOL, [ME_G], 3 * 60 + 12, "The Wool Weekly — issue 42", "THE WOOL WEEKLY\nIssue 42 — the shearing season\n\nGood morning. This week: why Tushetian wool felts so well, a visit to a mill above Omalo, and the pattern everyone asked for after issue 40.\n\nRead the issue: https://woolweekly.example/issue/42\n\nUnsubscribe: https://woolweekly.example/unsubscribe?u=ana", {
      html: newsletterHtml, remote: true, unread: true, unsubscribe: "https://woolweekly.example/unsubscribe?u=ana"
    }),
    msg(G, "INBOX", "t-order", SHOP, [ME_G], 7 * 60, "Your order has shipped", "Your order has shipped\nOrder 48213 · Tracking GE2026112700431\n\nChikhirtma kit, 2 servings 24.00 ₾\nSvan salt, 200 g 6.50 ₾\nDelivery 5.00 ₾\nTotal 35.50 ₾\n\nTrack the parcel: https://shop.example/track/GE2026112700431", {
      html: receiptHtml, attachments: [{ index: 0, name: "invoice-48213.pdf", mime: "application/pdf", size: 84213, inline: false }]
    }),
    msg(G, "INBOX", "t-lake", DATO, [ME_G, NINO], DAY / MIN + 3 * 60, "Photos from the lake", "Here are the ones from Saturday. The light at seven was unreal.\n\nThe full set is on the drive, these are just my favourites.\n\nDato", {
      starred: true,
      attachments: [
        { index: 0, name: "IMG_2041.jpg", mime: "image/jpeg", size: 3412000, inline: false },
        { index: 1, name: "IMG_2044.jpg", mime: "image/jpeg", size: 2988000, inline: false },
        { index: 2, name: "IMG_2052.jpg", mime: "image/jpeg", size: 4120000, inline: false }
      ]
    }),
    msg(G, "INBOX", "t-flight", AIR, [ME_G], 2 * DAY / MIN + 5 * 60, "Booking confirmed — TBS → KUT, 5 December", "Booking confirmed — TBS → KUT\nBooking reference A7K2QX\n\nTBS Tbilisi · Fri 5 Dec · 08:10 → KUT Kutaisi · Fri 5 Dec · 09:05\nPassenger: Ana Beridze · Seat 12A\n\nCheck-in opens 24 hours before departure. Your e-ticket is attached.", {
      html: flightHtml, remote: true, attachments: [{ index: 0, name: "e-ticket-A7K2QX.pdf", mime: "application/pdf", size: 212400, inline: false }]
    }),
    msg(G, "INBOX", "t-alert", GOOGLE, [ME_G], 3 * DAY / MIN + 60, "Security alert", "A new sign-in on Linux\n\nana.beridze@gmail.com — we noticed a new sign-in to your Google Account on a Linux device. If this was you, you don’t need to do anything.\n\nCheck activity: https://myaccount.google.com/notifications", {
      html: alertHtml, unsubscribe: "mailto:no-reply@accounts.google.com?subject=unsubscribe"
    }),
    msg(G, "INBOX", "t-gh", GITHUB, [ME_G], 4 * DAY / MIN + 2 * 60, "[prj786/ewe-os] Release 2026.11 published", "Release 2026.11 — \"Tusheti\"\n\n- Installer: a Georgian keyboard layout out of the box\n- Quick settings: Insomnia keeps the screen awake\n- 41 fixes\n\nhttps://github.com/prj786/ewe-os/releases/tag/2026.11\n\n— \nYou are receiving this because you are watching this repository.", {
      unsubscribe: "https://github.com/notifications/unsubscribe/abc"
    }),
    msg(G, "INBOX", "t-mariam", MARIAM, [ME_G], 5 * DAY / MIN + 7 * 60, "ბათუმიდან", "გამარჯობა ანა!\n\nბათუმში ჯერ კიდევ თბილა, ზღვა კი ცივი. პარასკევს ვბრუნდები — ვახშამზე მოვალ თუ ნინო დამპატიჟებს :)\n\nმარიამ", { starred: true }),
    msg(G, "INBOX", "t-long", LUKA, [ME_G], 6 * DAY / MIN + 9 * 60, "Re: The garden plan", "Hi Ana,\n\nA few thoughts on the plan, inline below.\n\n> We could put the herbs along the south wall.\n\nYes — thyme and rosemary will love it there. Keep the mint in a pot or it takes over.\n\n> And the fig in the corner by the gate?\n\nToo much shade in the afternoon. The corner by the shed gets sun until six; I'd put it there.\n\n> Compost behind the garage?\n\nFine, as long as it is not against the wooden fence.\n\nI can come by on Sunday with the spade if that helps.\n\nLuka")
  );
  // Gmail: Sent, other labels
  push(
    msg(G, "SENT", "t-dinner", ME_G, [NINO], 2 * DAY / MIN, "Re: Dinner on Friday", "Yes! Eight is perfect. Shall I bring the wine or are we doing theirs?\n\nAna"),
    msg(G, "SENT", "t-sent-2", ME_G, [DATO], 3 * DAY / MIN, "Lake photos", "Send me the ones from seven when you get a minute?\n\nAna"),
    msg(G, "Label_12", "t-order", SHOP, [ME_G], 7 * 60, "Your order has shipped", "Your order has shipped (see Inbox)", { html: receiptHtml }),
    msg(G, "Label_14", "t-flight", AIR, [ME_G], 2 * DAY / MIN + 5 * 60, "Booking confirmed — TBS → KUT, 5 December", "Booking confirmed (see Inbox)", { html: flightHtml, remote: true })
  );
  // the work account
  push(
    msg(W, "INBOX", "w-invoice", GIORGI, [ME_W], 55, "Invoice 0412 — October", "Ana,\n\nAttached is the invoice for October. The hours for the Vake project are on page two; let me know if anything is unclear.\n\nGiorgi", {
      unread: true, attachments: [{ index: 0, name: "Lomidze-Studio-0412.pdf", mime: "application/pdf", size: 148900, inline: false }]
    }),
    msg(W, "INBOX", "w-drawings", GIORGI, [ME_W, SALOME], 3 * DAY / MIN + 6 * 60, "Second version of the drawings", "Both,\n\nSecond version attached. Ana — the stair is now 90 cm wide as you asked. Salome — the north elevation needs your eye.\n\nG", { cc: [LUKA], attachments: [{ index: 0, name: "vake-v2.pdf", mime: "application/pdf", size: 5210000, inline: false }] }),
    msg(W, "INBOX", "w-drawings", SALOME, [GIORGI, ME_W], 3 * DAY / MIN + 4 * 60, "Re: Second version of the drawings", "The north elevation works. One thing: the window on the first floor is 10 cm off the grid.\n\nS"),
    msg(W, "INBOX", "w-drawings", ME_W, [GIORGI, SALOME], 3 * DAY / MIN + 3 * 60, "Re: Second version of the drawings", "Agreed on the window. Otherwise go ahead with v2.\n\nAna"),
    msg(W, "INBOX", "w-drawings", GIORGI, [ME_W, SALOME], 2 * DAY / MIN + 8 * 60, "Re: Second version of the drawings", "Fixed the window. v2 is final — sending to the client this afternoon.\n\nG"),
    msg(W, "INBOX", "w-wifi", SALOME, [ME_W, GIORGI, LUKA], DAY / MIN + 30, "Studio Wi‑Fi password changes on Monday", "The router is being replaced on Monday morning. The new password will be on the whiteboard; the network name stays “Lomidze Studio”.\n\nSalome"),
    msg(W, "INBOX", "w-lunch", SALOME, [ME_W], 8 * 60, "Lunch?", "Khinkali at 1? The place on Kostava.", { unread: false }),
    msg(W, "Sent", "w-drawings", ME_W, [GIORGI, SALOME], 3 * DAY / MIN + 3 * 60, "Re: Second version of the drawings", "Agreed on the window. Otherwise go ahead with v2.\n\nAna"),
    msg(W, "Newsletters", "w-fm", { name: "Fastmail", email: "hello@fastmail.example" }, [ME_W], 9 * DAY / MIN, "Three keyboard shortcuts you’ll use every day", "Three keyboard shortcuts…\n\nj and k move, e archives, and / searches. That’s it.", { unsubscribe: "https://fastmail.example/u/1" })
  );
  // filler, so the list has a second page
  const FILLERS = [
    [GITHUB, "[prj786/ewe] CI failed on main", "Run #4821 failed: tests/ewe-conf-test.sh — 1 failing."],
    [WOOL, "The Wool Weekly — issue", "This week: the mohair question, and a pattern for a hat with ears."],
    [SHOP, "Your order was delivered", "Order left at the door, as asked. Enjoy!"],
    [DATO, "Boat on Saturday?", "Weather says sun. I have the boat from nine."],
    [NINO, "That book", "Found it. It was behind the radiator the whole time."],
    [LUKA, "Spade", "Left it by your gate."],
    [GOOGLE, "Your storage is 80% full", "You are using 12 GB of 15 GB."],
    [MARIAM, "ფოტოები", "გამოგიგზავნე ფოტოები ბათუმიდან."]
  ];
  for (let i = 0; i < 52; i++) {
    const [from, subject, text] = FILLERS[i % FILLERS.length];
    const n = 7 + i;
    push(msg(G, "INBOX", `t-fill-${i}`, from, [ME_G], n * DAY / MIN + (i * 37) % (12 * 60), subject.includes("issue") ? `${subject} ${41 - Math.floor(i / 8)}` : subject, text));
  }

  // counts follow the mail
  function recount() {
    for (const a of accounts) {
      for (const f of folders[a.id] || []) {
        const list = store.filter((m) => m.account === a.id && m.folder === f.id);
        f.unread = list.filter((m) => m.unread).length;
        f.total = f.role === "all" ? store.filter((m) => m.account === a.id && !["SPAM", "TRASH"].includes(m.folder)).length : list.length;
      }
      a.unread = (folders[a.id] || []).find((f) => f.role === "inbox")?.unread ?? 0;
    }
  }
  recount();

  const folderFor = (account, idOrRole) => {
    const list = folders[account] || [];
    return list.find((f) => f.id === idOrRole) || list.find((f) => f.role === idOrRole && idOrRole) || null;
  };
  const snippetOf = (t) => String(t || "").replace(/\s+/g, " ").trim().slice(0, 200);
  const sameEmail = (a, b) => a.toLowerCase() === b.toLowerCase();

  /** rows of one folder: the folder's messages grouped by thread */
  function rowsOf(account, folderId) {
    const byThread = new Map();
    for (const m of store) {
      if (m.account !== account || m.folder !== folderId) continue;
      if (!byThread.has(m.thread)) byThread.set(m.thread, []);
      byThread.get(m.thread).push(m);
    }
    const me = accounts.find((a) => a.id === account)?.email || "";
    const out = [];
    for (const [thread, list] of byThread) {
      list.sort((a, b) => a.date - b.date);
      const newest = list[list.length - 1];
      const people = [];
      for (const m of [...list].reverse()) {
        if (!people.some((p) => sameEmail(p.email, m.from.email))) people.push(m.from);
      }
      const mine = people.findIndex((p) => sameEmail(p.email, me));
      if (mine >= 0) people.push(...people.splice(mine, 1));
      out.push({
        key: `${account}|${folderId}|${thread}`,
        account,
        folder: folderId,
        thread,
        subject: list[0].subject,
        snippet: snippetOf(newest.text),
        people,
        count: list.length,
        date: newest.date,
        unread: list.some((m) => m.unread),
        starred: list.some((m) => m.starred),
        attachments: list.some((m) => m.attachments.some((a) => !a.inline)),
        ids: list.map((m) => m.id)
      });
    }
    return out;
  }

  const listeners = new Map();
  const emit = (name, payload) => (listeners.get(name) || []).forEach((cb) => cb({ payload }));
  const changed = (account, folderId) => {
    recount();
    emit("mail", { kind: "folders", account });
    emit("mail", { kind: "changed", account, folder: folderId });
  };

  async function scheme() {
    const name = params.get("scheme");
    if (!name) throw new Error("no scheme asked for");
    const r = await fetch(`/.dev-mock/theme-${name}.json`);
    if (!r.ok) throw new Error("no such scheme sample");
    return r.json();
  }

  const PEOPLE = [NINO, DATO, GIORGI, SALOME, MARIAM, LUKA, WOOL, SHOP];
  const err = (s) => {
    throw new Error(s);
  };
  const account = (id) => accounts.find((a) => a.id === id) || err("That account isn’t set up.");
  const withTrust = (m) => ({ ...m, trusted: trusted.has(m.from.email.toLowerCase()) });

  const handlers = {
    de_prefs: () => ({ scheme: params.get("scheme") || "" }),
    theme_tokens: scheme,
    take_launch: () => null,
    accounts: () => ({ accounts: JSON.parse(JSON.stringify(accounts)), google, sync_app: true }),
    refresh_accounts: () => ({ accounts: JSON.parse(JSON.stringify(accounts)), google, sync_app: true }),
    folders: ({ account: id }) => JSON.parse(JSON.stringify(folders[account(id).id] || [])),
    conversations: ({ account: id, folder: f, query, cursor }) => {
      let rows = [];
      if (id) {
        const fo = folderFor(account(id).id, f) || err("No such folder.");
        rows = fo.role === "all" ? [] : rowsOf(id, fo.id);
        if (fo.role === "all") for (const x of folders[id]) if (!["SPAM", "TRASH"].includes(x.id) && x.role !== "all") rows.push(...rowsOf(id, x.id));
        if (fo.role === "starred" && fo.id === "STARRED") rows = rowsOf(id, "INBOX").filter((r) => r.starred);
        if (fo.id === "IMPORTANT") rows = rowsOf(id, "INBOX").filter((r) => r.unread || r.starred);
      } else {
        for (const a of accounts) {
          const fo = folderFor(a.id, f || "inbox");
          if (fo) rows.push(...rowsOf(a.id, fo.id));
        }
      }
      const q = String(query || "").trim().toLowerCase();
      if (q) rows = rows.filter((r) => r.subject.toLowerCase().includes(q) || r.snippet.toLowerCase().includes(q) || r.people.some((p) => (p.name + " " + p.email).toLowerCase().includes(q)));
      rows.sort((a, b) => b.date - a.date);
      const start = cursor ? Number(cursor) : 0;
      const page = rows.slice(start, start + 50);
      return { rows: page, cursor: start + 50 < rows.length ? String(start + 50) : null, source: offline ? "cache" : "live", offline };
    },
    thread: ({ account: id, folder: f, thread }) => {
      account(id);
      if (offline && thread === "t-wool") err("Offline — this message isn’t in the cache yet.");
      const list = store.filter((m) => m.account === id && m.folder === f && m.thread === thread).sort((a, b) => a.date - b.date);
      return { messages: JSON.parse(JSON.stringify(list.map(withTrust))) };
    },
    message: ({ account: id, folder: f, id: mid }) => {
      account(id);
      const m = store.find((x) => x.account === id && x.folder === f && x.id === mid) || err("That message is gone.");
      return JSON.parse(JSON.stringify(withTrust(m)));
    },
    mark: ({ account: id, folder: f, ids, what }) => {
      account(id);
      for (const m of store) {
        if (m.account !== id || m.folder !== f || !ids.includes(m.id)) continue;
        if (what === "read") m.unread = false;
        else if (what === "unread") m.unread = true;
        else if (what === "star") m.starred = true;
        else if (what === "unstar") m.starred = false;
      }
      later(100, () => changed(id, f));
      return { ok: true };
    },
    move_to: ({ account: id, folder: f, ids, to }) => {
      const a = account(id);
      if (a.state === "scope") err("Google is read-only for this account. Reconnect it in ewe Sync.");
      if (offline) err("Offline — try again when the server is back.");
      // Gmail has no Archive: archiving drops the INBOX label, the mail stays in All mail
      const target = folderFor(id, to) || (to === "archive" && a.kind === "gmail" ? folderFor(id, "all") : null) || err("No such folder.");
      const moved = [];
      for (const m of store) {
        if (m.account === id && m.folder === f && ids.includes(m.id)) {
          m.folder = target.id;
          if (target.id === f) continue;
          moved.push(m.id);
        }
      }
      later(150, () => {
        changed(id, f);
        changed(id, target.id);
      });
      return { ok: true, undo: moved.length ? { folder: target.id, ids: moved } : null };
    },
    send: ({ draft }) => {
      const a = account(draft.account);
      if (!a.can_send) err(`${a.email} can’t send right now.`);
      if (/\bfail\b/i.test(draft.text)) err("The server refused the message: too many recipients.");
      return new Promise((resolve) =>
        later(700, () => {
          const sent = folders[a.id].find((f) => f.role === "sent");
          const me = { name: a.name, email: a.email };
          let thread = `s-${seq}`;
          let inbox = null;
          if (draft.reply) {
            const orig = store.find((m) => m.account === draft.reply.account && m.folder === draft.reply.folder && m.id === draft.reply.id);
            if (orig && !draft.forward) {
              thread = orig.thread;
              inbox = orig.folder;
            }
          }
          const m = msg(a.id, sent.id, thread, me, draft.to, 0, draft.subject, draft.text, { cc: draft.cc, bcc: draft.bcc });
          store.push(m);
          // Gmail shows the reply in the conversation itself
          if (inbox && a.kind === "gmail") store.push({ ...m, id: String(++seq), folder: inbox });
          changed(a.id, sent.id);
          if (inbox) changed(a.id, inbox);
          resolve({ ok: true });
        })
      );
    },
    attach_pick: () =>
      new Promise((resolve) =>
        later(400, () =>
          resolve([
            { token: `tok-${++seq}`, name: "sketch-v3.pdf", size: 1240000 },
            { token: `tok-${++seq}`, name: "garden.jpg", size: 2410000 }
          ])
        )
      ),
    attach_dropped: ({ paths }) => paths.map((p) => ({ token: `tok-${++seq}`, name: p.split("/").pop(), size: 512000 })),
    attachment_save: ({ account: id, folder: f, id: mid, index }) => {
      const m = handlers.message({ account: id, folder: f, id: mid });
      const a = m.attachments[index] || err("No such attachment.");
      return { ok: true, path: `/home/you/Downloads/${a.name}` };
    },
    attachment_open: ({ account: id, folder: f, id: mid, index }) => {
      const m = handlers.message({ account: id, folder: f, id: mid });
      const a = m.attachments[index] || err("No such attachment.");
      if (/\.(sh|desktop|exe|AppImage|py|jar)$/i.test(a.name)) err("This kind of file can run. Save it instead.");
      return { ok: true };
    },
    suggest: ({ prefix }) => {
      const q = String(prefix || "").trim().toLowerCase();
      return PEOPLE.filter((p) => !q || p.name.toLowerCase().includes(q) || p.email.toLowerCase().includes(q)).slice(0, 8);
    },
    trust_sender: ({ email }) => {
      trusted.add(String(email).toLowerCase());
      return { ok: true };
    },
    settings: () => ({ ...settings, signatures: { ...settings.signatures } }),
    set_setting: ({ key, value }) => {
      if (key === "remote_images" || key === "mark_read") settings[key] = value;
      else if (key.startsWith("signatures.")) {
        const email = key.slice("signatures.".length);
        if (value) settings.signatures[email] = value;
        else delete settings.signatures[email];
      } else err(`Unknown setting ${key}.`);
      return { ok: true };
    },
    open_link: ({ url }) => {
      if (!/^https?:/i.test(url)) err("Only web links open.");
      console.info("open", url);
      return { ok: true };
    },
    open_sync: ({ pane }) => {
      console.info("ewe-sync --pane", pane);
      return { ok: true };
    }
  };
  const settings = { remote_images: "ask", mark_read: "open", signatures: { [ME_W.email]: "Ana Beridze\nLomidze Studio · Tbilisi" } };

  window.__EWE_MAIL_MOCK__ = {
    invoke: async (cmd, args = {}) => {
      if (trace) console.info("mock", cmd, JSON.stringify(args));
      if (slow && slow === cmd) return new Promise(() => {});
      const h = handlers[cmd];
      if (!h) throw new Error(`mock: no such command ${cmd}`);
      return h(args);
    },
    listen: async (event, cb) => {
      const list = listeners.get(event) || [];
      list.push(cb);
      listeners.set(event, list);
      return () => listeners.set(event, (listeners.get(event) || []).filter((x) => x !== cb));
    },
    emit
  };

  if (still) {
    const s = document.createElement("style");
    s.textContent = "*,*::before,*::after{animation:none!important;transition:none!important}";
    document.head.appendChild(s);
  }
  // the page's own state, for a script driving a screenshot (a module
  // imported from outside the page's graph would be a second copy of it)
  const state = import("./state.svelte.js").then((st) => (window.__EWE_MAIL_MOCK__.state = st));

  // scripted moments, once the page has read the list
  const open = Number(params.get("open") || 0);
  const view = params.get("view") || "";
  const q = params.get("q") || "";
  const ready = (st) => new Promise((resolve) => {
    const tick = () => (st.app.listReady && st.app.boot === "ready" ? resolve() : setTimeout(tick, 30));
    tick();
  });
  if (open || view || q) {
    later(50, async () => {
      const st = await state;
      await ready(st);
      if (q) st.setQuery(q);
      if (open) {
        await st.openRow(st.app.rows[open - 1]);
        await new Promise((r) => setTimeout(r, 60));
      }
      const newest = st.app.open?.messages?.[st.app.open.messages.length - 1];
      if (params.has("pics") && newest) st.showPictures(newest);
      if (view === "compose") st.startCompose({ to: [NINO], subject: "Saturday", text: "Nino,\n\nAre you around on Saturday? Dato has the boat from nine.\n\n" });
      else if (view === "reply" && newest) st.replyTo(newest, "reply");
      else if (view === "replyall" && newest) st.replyTo(newest, "replyAll");
      else if (view === "forward" && newest) st.replyTo(newest, "forward");
      else if (view === "settings") st.app.route = "settings";
    });
  }
  // mail arrives while the window is open
  if (!still && accounts.length && !offline) {
    later(12000, () => {
      store.push(msg(G, "INBOX", "t-late", DATO, [ME_G], 0, "Boat is confirmed", "Nine at the pier. Bring a jumper, it was cold last week.\n\nDato", { unread: true }));
      changed(G, "INBOX");
      emit("mail", { kind: "new", account: G, count: 1 });
    });
  }
}
