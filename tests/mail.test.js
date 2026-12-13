// node --test tests/   (npm test)
import test from "node:test";
import assert from "node:assert/strict";
import {
  parseAddress, parseAddresses, formatPerson, shortName, peopleLine, initials, stripPrefixes, replySubject, forwardSubject,
  quoteLines, replyBody, forwardBody, replyRecipients, replyAllRecipients, withSignature, swapSignature, when, fileSize,
  highlight, linkify, parseMailto, dedupe, fileIcon, picturesAllowed, frameCsp
} from "../src/lib/mail.js";

const ME = ["ana@example.org", "Ana.Beridze@gmail.com"];
const nino = { name: "Nino Abashidze", email: "nino@example.org" };
const dato = { name: "Dato Gelashvili", email: "dato@example.org" };
const me = { name: "Ana Beridze", email: "ana@example.org" };
const list = { name: "The List", email: "list@example.org" };

test("addresses: every spelling of one person", () => {
  assert.deepEqual(parseAddress("Nino Abashidze <nino@example.org>"), nino);
  assert.deepEqual(parseAddress("nino@example.org"), { name: "", email: "nino@example.org" });
  assert.deepEqual(parseAddress("<nino@example.org>"), { name: "", email: "nino@example.org" });
  assert.deepEqual(parseAddress('"Abashidze, Nino" <nino@example.org>'), { name: "Abashidze, Nino", email: "nino@example.org" });
  assert.deepEqual(parseAddress("nino@example.org (Nino)"), { name: "Nino", email: "nino@example.org" });
  assert.equal(parseAddress("not an address"), null);
  assert.equal(parseAddress(""), null);
});

test("addresses: a typed line becomes chips, no duplicates", () => {
  const got = parseAddresses('Nino Abashidze <nino@example.org>, dato@example.org; "Lomidze, Giorgi" <g@l.studio> nino@example.org');
  assert.deepEqual(
    got.map((p) => p.email),
    ["nino@example.org", "dato@example.org", "g@l.studio"]
  );
  assert.equal(got[2].name, "Lomidze, Giorgi");
  assert.deepEqual(parseAddresses("a@b.org b@c.org"), [{ name: "", email: "a@b.org" }, { name: "", email: "b@c.org" }]);
  assert.deepEqual(parseAddresses(""), []);
});

test("formatPerson quotes what needs quoting", () => {
  assert.equal(formatPerson(nino), "Nino Abashidze <nino@example.org>");
  assert.equal(formatPerson({ name: "", email: "x@y.z" }), "x@y.z");
  assert.equal(formatPerson({ name: "Abashidze, Nino", email: "n@y.z" }), '"Abashidze, Nino" <n@y.z>');
  assert.deepEqual(parseAddress(formatPerson({ name: "Abashidze, Nino", email: "n@y.z" })), { name: "Abashidze, Nino", email: "n@y.z" });
});

test("names on a row: first names, me last, never twice", () => {
  assert.equal(peopleLine([nino], ME), "Nino Abashidze");
  assert.equal(peopleLine([me], ME), "me");
  assert.equal(peopleLine([nino, dato, me], ME), "Nino, Dato, me");
  assert.equal(peopleLine([nino, { name: "", email: "x@y.org" }], ME), "Nino, x");
  assert.equal(peopleLine([nino, dato, list, me, { name: "Luka", email: "l@e.org" }], ME), "Nino, Dato, The +2");
  assert.equal(shortName({ name: "", email: "salome@l.studio" }), "salome");
});

test("initials never uppercase Georgian", () => {
  assert.equal(initials("nino abashidze"), "NA");
  assert.equal(initials("Giorgi"), "G");
  assert.equal(initials("მარიამ კაპანაძე"), "მკ");
  assert.equal(initials("", "dato@example.org"), "D");
  assert.equal(initials("", ""), "");
});

test("Re: and Fwd: never pile up", () => {
  assert.equal(stripPrefixes("Re: Re: RE: Dinner"), "Dinner");
  assert.equal(stripPrefixes("Fwd: FW: Fw: AW: Dinner"), "Dinner");
  assert.equal(stripPrefixes("Re[2]: Dinner"), "Dinner");
  assert.equal(replySubject("Dinner on Friday"), "Re: Dinner on Friday");
  assert.equal(replySubject("Re: Dinner on Friday"), "Re: Dinner on Friday");
  assert.equal(replySubject("Fwd: Dinner"), "Re: Dinner");
  assert.equal(forwardSubject("Re: Dinner"), "Fwd: Dinner");
  assert.equal(forwardSubject("Fwd: Dinner"), "Fwd: Dinner");
  assert.equal(replySubject(""), "Re:");
  assert.equal(stripPrefixes("Reply to this"), "Reply to this");
  assert.equal(stripPrefixes("Resume"), "Resume");
});

const msg = {
  from: nino,
  to: [me, dato],
  cc: [list, { name: "Dato again", email: "DATO@example.org" }],
  reply_to: [],
  subject: "Dinner on Friday",
  date: new Date(2026, 10, 26, 14, 20).getTime(),
  text: "Are we still on?\n> an old quote\nSee you.\n\n"
};

test("a reply quotes with the header and > lines", () => {
  const body = replyBody(msg, "en-GB");
  assert.match(body, /^\n\nOn Thu, 26 Nov 2026 at 14:20, Nino Abashidze wrote:\n/);
  assert.ok(body.endsWith("> Are we still on?\n>> an old quote\n> See you."));
  assert.equal(quoteLines("a\r\nb"), "> a\n> b");
  assert.equal(quoteLines(""), "> ");
});

test("a forward carries a header block", () => {
  const body = forwardBody(msg, "en-GB");
  assert.match(body, /---------- Forwarded message ----------\n/);
  assert.match(body, /From: Nino Abashidze <nino@example.org>\n/);
  assert.match(body, /Date: Thu, 26 Nov 2026 at 14:20\n/);
  assert.match(body, /Subject: Dinner on Friday\n/);
  assert.match(body, /To: Ana Beridze <ana@example.org>, Dato Gelashvili <dato@example.org>\n/);
  assert.match(body, /Cc: The List <list@example.org>, "?Dato again"? <DATO@example.org>\n/);
  assert.ok(body.endsWith("\nAre we still on?\n> an old quote\nSee you.\n"));
});

test("reply goes to the sender (or Reply-To); my own mail goes back to its To", () => {
  assert.deepEqual(replyRecipients(msg, ME), { to: [nino], cc: [] });
  assert.deepEqual(replyRecipients({ ...msg, reply_to: [list] }, ME), { to: [list], cc: [] });
  assert.deepEqual(replyRecipients({ ...msg, from: me, to: [nino, dato] }, ME), { to: [nino, dato], cc: [] });
});

test("reply all: no me, no duplicates, cc minus to", () => {
  const r = replyAllRecipients(msg, ME);
  assert.deepEqual(
    r.to.map((p) => p.email),
    ["nino@example.org", "dato@example.org"]
  );
  assert.deepEqual(
    r.cc.map((p) => p.email),
    ["list@example.org"]
  );
  // Reply-To replaces the sender
  const r2 = replyAllRecipients({ ...msg, reply_to: [list] }, ME);
  assert.deepEqual(
    r2.to.map((p) => p.email),
    ["list@example.org", "dato@example.org"]
  );
  assert.deepEqual(r2.cc, []);
  // a note to myself still has someone to go to
  const r3 = replyAllRecipients({ from: me, to: [me], cc: [], reply_to: [] }, ME);
  assert.deepEqual(r3.to.map((p) => p.email), ["ana@example.org"]);
  assert.deepEqual(dedupe([nino, { name: "N", email: "NINO@example.org" }, me], ME), [nino]);
});

test("the signature is added once, above the quote", () => {
  assert.equal(withSignature("Hello", "Ana\nStudio"), "Hello\n\n-- \nAna\nStudio");
  assert.equal(withSignature("Hello\n\n-- \nAna\nStudio", "Ana\nStudio"), "Hello\n\n-- \nAna\nStudio");
  assert.equal(withSignature("Hello", ""), "Hello");
  const reply = withSignature("\n\nOn Thu, Nino wrote:\n> hi", "Ana");
  assert.equal(reply, "\n\n-- \nAna\n\nOn Thu, Nino wrote:\n> hi");
  assert.equal(withSignature(reply, "Ana"), reply);
  const fwd = withSignature("\n\n---------- Forwarded message ----------\nFrom: x\n\nbody\n", "Ana");
  assert.ok(fwd.startsWith("\n\n-- \nAna\n\n---------- Forwarded"));
});

test("changing the account swaps the signature", () => {
  assert.equal(swapSignature("Hi\n\n-- \nWork", "Work", "Home"), "Hi\n\n-- \nHome");
  assert.equal(swapSignature("Hi\n\n-- \nWork", "Work", ""), "Hi");
  assert.equal(swapSignature("Hi", "", "Home"), "Hi\n\n-- \nHome");
  // an unknown old signature is left alone; the new one is added
  assert.equal(swapSignature("Hi\n\n-- \nMine", "Other", "Home"), "Hi\n\n-- \nMine\n\n-- \nHome");
});

test("when: relative, then the day, then the date", () => {
  const now = new Date(2026, 10, 23, 15, 0, 0).getTime(); // Mon 23 Nov 2026, 15:00
  const min = 60000;
  assert.equal(when(now - 10000, now), "now");
  assert.equal(when(now - 5 * min, now), "5 min");
  assert.match(when(now - 3 * 3600000, now, "en-GB"), /^12:00/);
  assert.equal(when(now - 24 * 3600000, now), "Yesterday");
  assert.equal(when(now - 3 * 24 * 3600000, now, "en-GB"), "Fri");
  assert.equal(when(now - 10 * 24 * 3600000, now, "en-GB"), "13 Nov");
  assert.equal(when(new Date(2025, 0, 2).getTime(), now, "en-GB"), "2 Jan 2025");
  assert.equal(when(0, now), "");
});

test("file sizes read like the writing guide", () => {
  assert.equal(fileSize(512), "512 B");
  assert.equal(fileSize(84213), "84 KB");
  assert.equal(fileSize(2100000), "2.1 MB");
  assert.equal(fileSize(3412000), "3.4 MB");
  assert.equal(fileSize(412_000_000_000), "412 GB");
  assert.equal(fileIcon("image/jpeg"), "image");
  assert.equal(fileIcon("", "a.pdf"), "fileText");
  assert.equal(fileIcon("application/zip", "a.zip"), "file");
});

test("search highlighting lights every word, case-insensitively", () => {
  assert.deepEqual(highlight("Dinner on Friday", "fri"), [
    { text: "Dinner on ", hit: false },
    { text: "Fri", hit: true },
    { text: "day", hit: false }
  ]);
  assert.deepEqual(highlight("a b a", "a"), [
    { text: "a", hit: true },
    { text: " b ", hit: false },
    { text: "a", hit: true }
  ]);
  assert.deepEqual(highlight("Dinner", ""), [{ text: "Dinner", hit: false }]);
  assert.deepEqual(highlight("", "x"), []);
  assert.deepEqual(highlight("a.b", "."), [{ text: "a", hit: false }, { text: ".", hit: true }, { text: "b", hit: false }]);
});

test("links in text, nothing else", () => {
  assert.deepEqual(linkify("see https://example.org/a. ok"), [{ text: "see " }, { text: "https://example.org/a", url: "https://example.org/a" }, { text: ". ok" }]);
  assert.deepEqual(linkify("plain"), [{ text: "plain" }]);
});

test("mailto: links become a message", () => {
  const m = parseMailto("mailto:nino@example.org?cc=dato@example.org&subject=Issue%2042&body=Hello%20there");
  assert.deepEqual(m.to, [{ name: "", email: "nino@example.org" }]);
  assert.deepEqual(m.cc, [{ name: "", email: "dato@example.org" }]);
  assert.equal(m.subject, "Issue 42");
  assert.equal(m.body, "Hello there");
  assert.equal(parseMailto("https://x.org"), null);
  assert.deepEqual(parseMailto("mailto:").to, []);
});

// 0.1.1: pictures load only when the person said so. 0.1.0 let a mail the
// back end's scan called local (`remote: false`) load anything — and the
// scan missed `url(\68ttp://…)`, `src=" http://…"`, `url("\<newline>http…")`.
test("pictures: a mail the scan calls local still loads nothing from the web", () => {
  const ask = { remoteImages: "ask", trusted: {}, shown: {} };
  const local = { id: "m1", remote: false, trusted: false, from: { name: "News", email: "news@example.org" } };
  assert.equal(picturesAllowed(local, ask), false);
  assert.equal(picturesAllowed({ ...local, remote: undefined }, ask), false);
  assert.equal(picturesAllowed(local), false, "no settings read yet = ask");
  assert.equal(picturesAllowed(null, ask), false);
  assert.equal(picturesAllowed(undefined, ask), false);
  // and its frame's CSP lets only inline data: pictures through
  const csp = frameCsp(picturesAllowed(local, ask));
  assert.match(csp, /img-src data:;/);
  assert.doesNotMatch(csp, /https?:/);
  assert.match(csp, /^default-src 'none';/);
  assert.match(csp, /font-src data:$/);
});

test("pictures: a remote mail waits for Show, Always for the sender, or the setting", () => {
  const m = { id: "m2", remote: true, trusted: false, from: { name: "Shop", email: "Deals@Shop.example" } };
  assert.equal(picturesAllowed(m, { remoteImages: "ask" }), false);
  assert.equal(picturesAllowed(m, { remoteImages: "ask", shown: { m3: true } }), false, "Show is per message");
  assert.equal(picturesAllowed(m, { remoteImages: "ask", trusted: { "other@shop.example": true } }), false);
  assert.equal(picturesAllowed(m, { remoteImages: "never" }), false, "an unknown setting is not always");
});

test("pictures: Show, Always and always each let them load — local or not", () => {
  for (const remote of [true, false]) {
    const m = { id: "m4", remote, trusted: false, from: { name: "Nino", email: "Nino@Example.org" } };
    assert.equal(picturesAllowed(m, { remoteImages: "ask", shown: { m4: true } }), true, `Show (remote ${remote})`);
    assert.equal(picturesAllowed(m, { remoteImages: "ask", trusted: { "nino@example.org": true } }), true, `Always this session (remote ${remote})`);
    assert.equal(picturesAllowed({ ...m, trusted: true }, { remoteImages: "ask" }), true, `Always, remembered (remote ${remote})`);
    assert.equal(picturesAllowed(m, { remoteImages: "always" }), true, `the setting (remote ${remote})`);
  }
  assert.equal(frameCsp(true), "default-src 'none'; style-src 'unsafe-inline'; img-src data: https: http:; font-src data:");
  assert.equal(frameCsp(false), "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:");
  assert.equal(frameCsp("yes"), frameCsp(false), "only a real true opens the web");
});
