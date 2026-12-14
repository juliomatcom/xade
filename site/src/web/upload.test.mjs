import assert from "node:assert/strict";
import test from "node:test";
import { handleCompletions, setTargetPrefix } from "./team.ts";
import { MAX_UPLOAD, UPLOAD_PIECE, Uploads, toBase64 } from "./upload.ts";

const HANDLES = ["opus-1", "neon-1", "sonnet-2"];

test("# at the start offers matching handles until a colon or space", () => {
  assert.deepEqual(handleCompletions("#", HANDLES), HANDLES);
  assert.deepEqual(handleCompletions("  #N", HANDLES), ["neon-1"]);
  assert.deepEqual(handleCompletions("#neon-1: hi", HANDLES), []);
  assert.deepEqual(handleCompletions("#ne hi", HANDLES), []);
  assert.deepEqual(handleCompletions("hi #ne", HANDLES), []);
  assert.deepEqual(handleCompletions("#zz", HANDLES), []);
});

test("picking a handle sets the target and keeps the message body", () => {
  assert.equal(setTargetPrefix("#ne", HANDLES, "neon-1"), "#neon-1: ");
  assert.equal(setTargetPrefix("#opus-1: review this", HANDLES, "neon-1"), "#neon-1: review this");
  assert.equal(setTargetPrefix("review this", HANDLES, "opus-1"), "#opus-1: review this");
});

function fakeLink() {
  const sent = [];
  return { sent, send: (m) => sent.push(m), drain: async () => {} };
}

test("a file goes in ordered base64 pieces and resolves with the desktop's mention", async () => {
  const u = new Uploads();
  const link = fakeLink();
  const bytes = new Uint8Array(UPLOAD_PIECE * 2 + 10).map((_, i) => i % 251);
  const done = u.upload(link, "pic.jpg", bytes, "id1");
  await new Promise((r) => setImmediate(r));
  assert.deepEqual(link.sent.map((m) => [m.index, m.total, m.name]), [[0, 3, "pic.jpg"], [1, 3, "pic.jpg"], [2, 3, "pic.jpg"]]);
  const joined = Buffer.concat(link.sent.map((m) => Buffer.from(m.data, "base64")));
  assert.deepEqual(new Uint8Array(joined), bytes);
  assert.equal(u.settle({ type: "uploaded", upload_id: "id1", mention: "@/tmp/x/ab-pic.jpg" }), true);
  assert.equal(await done, "@/tmp/x/ab-pic.jpg");
});

test("a refused upload rejects with the desktop's reason and stops sending", async () => {
  const u = new Uploads();
  const link = fakeLink();
  let release;
  link.drain = () => new Promise((r) => (release = r));
  const done = u.upload(link, "a.bin", new Uint8Array(UPLOAD_PIECE * 3), "id2");
  release();
  await new Promise((r) => setImmediate(r));
  u.settle({ type: "upload_failed", upload_id: "id2", error: "file is over 50 MB" });
  release();
  await assert.rejects(done, /over 50 MB/);
  assert.equal(link.sent.length, 1);
});

test("too large a file and a closed link fail without hanging", async () => {
  const u = new Uploads();
  await assert.rejects(u.upload(fakeLink(), "big", new Uint8Array(MAX_UPLOAD + 1)), /over/);
  const closed = fakeLink();
  closed.drain = async () => {
    throw new Error("the link closed");
  };
  await assert.rejects(u.upload(closed, "a", new Uint8Array(4)), /closed/);
  assert.equal(toBase64(new Uint8Array([104, 105])), "aGk=");
});
