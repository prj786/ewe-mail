// node --test tests/   (npm test)
import test from "node:test";
import assert from "node:assert/strict";
import { KEY, load, save, remove, toSaved, worthKeeping } from "../src/lib/drafts.js";

/** a stand-in for localStorage; `broken` throws on every call */
function storage(broken = false) {
  const m = new Map();
  const die = () => {
    throw new Error("QuotaExceededError");
  };
  return broken
    ? { getItem: die, setItem: die, removeItem: die }
    : { getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => m.set(k, v), removeItem: (k) => m.delete(k), map: m };
}

const draft = (over = {}) => ({
  id: "d1",
  mode: "new",
  account: "imap:me@example.org",
  to: [{ name: "Nino", email: "nino@example.org" }],
  cc: [],
  bcc: [],
  subject: "Hi",
  text: "Hello",
  reply: null,
  forward: false,
  attachments: [{ token: "tok-1", name: "a.pdf", size: 10 }],
  ...over
});

test("a draft is kept, read back, replaced and removed", () => {
  const s = storage();
  assert.ok(save(draft(), s));
  const list = load(s);
  assert.equal(list.length, 1);
  assert.equal(list[0].id, "d1");
  assert.equal(list[0].subject, "Hi");
  assert.ok(list[0].saved > 0);
  // the same id replaces, a second one goes first
  save(draft({ subject: "Changed" }), s);
  save(draft({ id: "d2", subject: "Two" }), s);
  assert.deepEqual(
    load(s).map((d) => d.subject),
    ["Two", "Changed"]
  );
  remove("d1", s);
  assert.deepEqual(
    load(s).map((d) => d.id),
    ["d2"]
  );
  remove("d2", s);
  assert.equal(load(s).length, 0);
  assert.equal(s.map.has(KEY), false);
});

test("attachment tokens never reach the store, only their names", () => {
  const saved = toSaved(draft());
  assert.deepEqual(saved.attachments, [{ name: "a.pdf", size: 10 }]);
  assert.equal("token" in saved.attachments[0], false);
  assert.equal(JSON.stringify(saved).includes("tok-1"), false);
});

test("an empty draft is not worth keeping", () => {
  assert.equal(worthKeeping(draft({ to: [], subject: "", text: "  \n" })), false);
  assert.equal(worthKeeping(draft({ to: [], subject: "", text: "a" })), true);
  assert.equal(worthKeeping(draft({ to: [], subject: "x", text: "" })), true);
  const s = storage();
  save(draft({ to: [], subject: "", text: "" }), s);
  assert.equal(load(s).length, 0);
});

test("a broken store never throws", () => {
  const s = storage(true);
  assert.deepEqual(load(s), []);
  assert.equal(save(draft(), s), false);
  assert.equal(remove("d1", s), false);
});

test("garbage in the store reads as nothing", () => {
  const s = storage();
  s.setItem(KEY, "{not json");
  assert.deepEqual(load(s), []);
  s.setItem(KEY, JSON.stringify({ a: 1 }));
  assert.deepEqual(load(s), []);
  s.setItem(KEY, JSON.stringify([null, { id: "ok" }, { noid: true }]));
  assert.deepEqual(load(s), [{ id: "ok" }]);
});
