// Run with `node --test site/src/web/worker.test.mjs` (Node type stripping, no extra packages).
import assert from "node:assert/strict";
import test from "node:test";
import { b64urlDecode } from "./codec.ts";
import { postAnswer, sealAnswer, tokenFromHex, workerChannel } from "./worker.ts";

// The known answer crates/remote pins as well.
const token = Uint8Array.from({ length: 16 }, (_, i) => i);
const answer = b64urlDecode(
  "Af_-_fz7-vn49_b19PPy8fDv7u3s6-rp6Ofm5eTj4uHgBHd4eXoYQUJDREVGR0hJSktMTU5PUFFSU1R1disvAcCoAU2cQQ",
);
const ID = "f078a3836a24299521c5e4745dfa8ec39490b26a9cbf7841115d449774d48dc0";
const SEALED =
  "ERERERERERERERERfjNVj1eYlp9tauh7Y5O5eG2KpxPmfeqOq1M4QX3l82qnFnozOKLJMvaDMcjjvJt02GAX9lgwD8zoIeqxEGEg2BNqgLHADPmRZH3pUuEbQ1BzxvP2bRXeAWX0o-dQMg";

test("channel id matches the Rust known answer", async () => {
  const { id, key } = await workerChannel(token);
  assert.equal(id, ID);
  assert.equal(key.algorithm.name, "AES-GCM");
  assert.equal(key.algorithm.length, 256);
});

test("sealed answer matches the Rust known answer", async () => {
  const body = await sealAnswer(token, answer, 1_800_000_000_000, new Uint8Array(12).fill(0x11));
  assert.equal(body, SEALED);
  assert.match(body, /^[A-Za-z0-9_-]+$/);
  assert.ok(body.length <= 1024);
});

test("a reconnect token in hex becomes its 16 bytes", () => {
  assert.deepEqual(tokenFromHex("000102030405060708090a0b0c0d0e0f"), token);
  assert.equal(tokenFromHex("0102"), null);
  assert.equal(tokenFromHex("zz".repeat(16)), null);
});

const withFetch = async (stub, run) => {
  const real = globalThis.fetch;
  globalThis.fetch = stub;
  try {
    await run();
  } finally {
    globalThis.fetch = real;
  }
};

test("postAnswer posts the sealed body and is true only on 202", async () => {
  const calls = [];
  await withFetch(
    async (url, init) => {
      calls.push({ url, init });
      return new Response(null, { status: 202 });
    },
    async () => {
      assert.equal(await postAnswer("https://relay.example.dev/", token, answer), true);
    },
  );
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url, `https://relay.example.dev/m/${ID}`);
  assert.equal(calls[0].init.method, "POST");
  assert.deepEqual(calls[0].init.headers, { "Content-Type": "text/plain" });
  assert.equal(calls[0].init.keepalive, true);
  assert.ok(calls[0].init.signal instanceof AbortSignal);
  assert.match(calls[0].init.body, /^[A-Za-z0-9_-]+$/);
  // Fresh nonce each time: the body is the nonce, then ciphertext of 8 + 100-odd bytes and a tag.
  assert.equal(b64urlDecode(calls[0].init.body).length, 12 + 8 + answer.length + 16);
});

test("postAnswer is false on any other status or a failure, and never throws", async () => {
  for (const status of [200, 400, 404, 429, 500]) {
    await withFetch(
      async () => new Response(null, { status }),
      async () => assert.equal(await postAnswer("https://relay.example.dev", token, answer), false, `${status}`),
    );
  }
  await withFetch(
    async () => {
      throw new TypeError("network down");
    },
    async () => assert.equal(await postAnswer("https://relay.example.dev", token, answer), false),
  );
});
