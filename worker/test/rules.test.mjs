import test from "node:test";
import assert from "node:assert/strict";
import {
  allowRequest,
  bodyError,
  corsHeaders,
  isAllowedOrigin,
  isFresh,
  isValidChannel,
  oldestBeyondCap,
} from "../src/rules.ts";

test("channel must be 64 lowercase hex chars", () => {
  assert.equal(isValidChannel("a".repeat(64)), true);
  assert.equal(isValidChannel("0123456789abcdef".repeat(4)), true);
  assert.equal(isValidChannel("a".repeat(63)), false);
  assert.equal(isValidChannel("a".repeat(65)), false);
  assert.equal(isValidChannel("A".repeat(64)), false);
  assert.equal(isValidChannel("g".repeat(64)), false);
  assert.equal(isValidChannel(`${"a".repeat(63)}\n`), false);
  assert.equal(isValidChannel(""), false);
});

test("body: base64url charset, 1024 max", () => {
  assert.equal(bodyError("abcXYZ019-_"), null);
  assert.equal(bodyError("a".repeat(1024)), null);
  assert.equal(bodyError("a".repeat(1025)), 413);
  assert.equal(bodyError(""), 400);
  assert.equal(bodyError("abc="), 400);
  assert.equal(bodyError("ab c"), 400);
  assert.equal(bodyError("ab+c"), 400);
  assert.equal(bodyError("abc\n"), 400);
  assert.equal(bodyError("é"), 400);
});

test("origin allow-list", () => {
  for (const ok of [
    "https://xadecode.com",
    "https://www.xadecode.com",
    "http://localhost:5173",
    "http://127.0.0.1:8080",
  ]) {
    assert.equal(isAllowedOrigin(ok), true, ok);
  }
  for (const bad of [
    null,
    "",
    "http://xadecode.com",
    "https://evil.com",
    "https://xadecode.com.evil.com",
    "https://sub.xadecode.com",
    "http://localhost",
    "http://localhost:80/x",
    "https://localhost:5173",
    "http://localhost.evil.com:5173",
  ]) {
    assert.equal(isAllowedOrigin(bad), false, String(bad));
  }
});

test("cors headers echo only allowed origins", () => {
  const h = corsHeaders("https://xadecode.com");
  assert.equal(h["Access-Control-Allow-Origin"], "https://xadecode.com");
  assert.equal(h["Access-Control-Allow-Headers"], "Content-Type");
  assert.deepEqual(corsHeaders("https://evil.com"), {});
  assert.deepEqual(corsHeaders(null), {});
});

test("rate limit: 20 per minute, window slides", () => {
  const hits = [];
  for (let i = 0; i < 20; i++) assert.equal(allowRequest(hits, 1000 + i), true);
  assert.equal(allowRequest(hits, 5000), false);
  assert.equal(hits.length, 20);
  // The first hit (t=1000) leaves the window at t=61000.
  assert.equal(allowRequest(hits, 60_999), false);
  assert.equal(allowRequest(hits, 61_000), true);
  assert.equal(allowRequest(hits, 61_000), false);
});

test("pending freshness is 120 s", () => {
  assert.equal(isFresh(0, 119_999), true);
  assert.equal(isFresh(0, 120_000), false);
});

test("socket cap closes the oldest beyond 4", () => {
  const s = (id, at) => ({ id, at });
  assert.deepEqual(oldestBeyondCap([s(1, 1), s(2, 2), s(3, 3), s(4, 4)]), []);
  assert.deepEqual(oldestBeyondCap([s(3, 3), s(1, 1), s(2, 2), s(4, 4), s(5, 5)]).map((x) => x.id), [1]);
  assert.deepEqual(oldestBeyondCap([s(1, 1), s(2, 2), s(3, 3), s(4, 4), s(5, 5), s(6, 6)]).map((x) => x.id), [1, 2]);
  // Same millisecond: the last item (the newest) is kept.
  assert.deepEqual(oldestBeyondCap([s(1, 7), s(2, 7), s(3, 7), s(4, 7), s(5, 7)]).map((x) => x.id), [1]);
});
