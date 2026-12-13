import assert from "node:assert/strict";
import test from "node:test";
import { ATTEMPT_MS, BACKOFF_MS, ReconnectLoop, WAKE_RESTART_AGE_MS, backoffDelay } from "./reconnect.ts";

function fakeClock() {
  let now = 0;
  let nextId = 1;
  /** @type {Map<number, { at: number; fn: () => void; delay: number }>} */
  const timers = new Map();
  return {
    get now() {
      return now;
    },
    clock: {
      now() {
        return now;
      },
      setTimeout(fn, ms) {
        const id = nextId++;
        timers.set(id, { at: now + ms, fn, delay: ms });
        return id;
      },
      clearTimeout(id) {
        timers.delete(id);
      },
    },
    async advance(ms) {
      const target = now + ms;
      while (true) {
        let earliestId = null;
        let earliest = null;
        for (const [id, t] of timers) {
          if (t.at <= target && (earliest === null || t.at < earliest.at)) {
            earliest = t;
            earliestId = id;
          }
        }
        if (earliestId === null || earliest === null) break;
        timers.delete(earliestId);
        now = earliest.at;
        earliest.fn();
        for (let i = 0; i < 6; i++) await Promise.resolve();
      }
      now = target;
    },
    pendingCount() {
      return timers.size;
    },
  };
}

async function flush() {
  for (let i = 0; i < 6; i++) await Promise.resolve();
}

test("backoff sequence follows 2s, 5s, 10s, 30s and caps at 30s", async () => {
  assert.deepEqual(
    [1, 2, 3, 4, 5, 6].map((n) => backoffDelay(n)),
    [2_000, 5_000, 10_000, 30_000, 30_000, 30_000],
  );

  const fc = fakeClock();
  const closed = [];
  let starts = 0;
  const loop = new ReconnectLoop({
    clock: fc.clock,
    onState: () => {},
    startAttempt: async (id) => {
      starts += 1;
      return {
        close: () => closed.push(id),
        inspect: async () => "no_reply",
      };
    },
  });

  loop.start();
  await flush();
  assert.equal(starts, 1);

  const expectedBackoffs = [...BACKOFF_MS, 30_000];
  for (let i = 0; i < expectedBackoffs.length; i++) {
    await fc.advance(ATTEMPT_MS);
    assert.equal(loop.snapshot().status, "waiting");
    await fc.advance(expectedBackoffs[i] - 1);
    assert.equal(starts, i + 1);
    await fc.advance(1);
    assert.equal(starts, i + 2);
  }
  assert.equal(closed.length, expectedBackoffs.length);
  loop.stop();
});

test("visible and online events reset backoff; young in-flight attempts ignore network wakes", async () => {
  const fc = fakeClock();
  let starts = 0;
  const loop = new ReconnectLoop({
    clock: fc.clock,
    onState: () => {},
    startAttempt: async () => {
      starts += 1;
      return {
        close: () => {},
        inspect: async () => "no_reply",
      };
    },
  });

  loop.start();
  await flush();
  assert.equal(starts, 1);

  // Flaky online/connection.change early in a healthy attempt (< 10 s) must NOT cut it off.
  await fc.advance(WAKE_RESTART_AGE_MS - 1);
  loop.onNetworkWake();
  await flush();
  assert.equal(starts, 1);
  assert.equal(loop.snapshot().status, "retrying");

  // Once the attempt is >= 10 s old, a network wake restarts it immediately.
  await fc.advance(1);
  loop.onNetworkWake();
  await flush();
  assert.equal(starts, 2);

  // Push backoff up to 10 s (3 failures: 2 s, 5 s, 10 s).
  await fc.advance(ATTEMPT_MS + 2_000);
  await fc.advance(ATTEMPT_MS + 5_000);
  await fc.advance(ATTEMPT_MS);
  assert.equal(loop.snapshot().status, "waiting");
  assert.equal(starts, 4);

  // Hiding pauses retries; returning to visible resets backoff and launches immediately.
  loop.setHidden(true);
  assert.equal(loop.snapshot().status, "paused_hidden");
  assert.equal(fc.pendingCount(), 0);
  await fc.advance(60_000);
  assert.equal(starts, 4);

  loop.setHidden(false);
  await flush();
  assert.equal(starts, 5);
  assert.equal(loop.snapshot().status, "retrying");

  // Next failure after visible reset uses 2 s backoff, and online while waiting retries immediately.
  await fc.advance(ATTEMPT_MS);
  assert.equal(loop.snapshot().status, "waiting");
  loop.onNetworkWake();
  await flush();
  assert.equal(starts, 6);
  assert.equal(loop.snapshot().status, "retrying");

  loop.stop();
});

test("two consecutive no-reply attempts show blocked hint; slow outcome retries with slow hint", async () => {
  const fc = fakeClock();
  let nextOutcome = "no_reply";
  const loop = new ReconnectLoop({
    clock: fc.clock,
    onState: () => {},
    startAttempt: async () => ({
      close: () => {},
      inspect: async () => nextOutcome,
    }),
  });

  loop.start();
  await flush();
  assert.equal(loop.snapshot().hint, "none");

  // 1st no-reply: hint still none.
  await fc.advance(ATTEMPT_MS);
  assert.equal(loop.snapshot().noReplyStreak, 1);
  assert.equal(loop.snapshot().hint, "none");

  // 2nd no-reply: blocked hint turns on.
  await fc.advance(2_000 + ATTEMPT_MS);
  assert.equal(loop.snapshot().noReplyStreak, 2);
  assert.equal(loop.snapshot().hint, "blocked");

  // Slow outcome extends the same attempt once by ATTEMPT_MS (showing slow hint) before backing off.
  nextOutcome = "slow";
  await fc.advance(5_000 + ATTEMPT_MS);
  assert.equal(loop.snapshot().status, "retrying");
  assert.equal(loop.snapshot().noReplyStreak, 0);
  assert.equal(loop.snapshot().hint, "slow");

  // Still slow after the one-time extension -> closes and enters backoff.
  await fc.advance(ATTEMPT_MS);
  assert.equal(loop.snapshot().status, "waiting");
  assert.equal(loop.snapshot().hint, "slow");

  loop.stop();
});

test("slow attempt is extended once in place without closing or restarting", async () => {
  const fc = fakeClock();
  let starts = 0;
  let closed = 0;
  const loop = new ReconnectLoop({
    clock: fc.clock,
    onState: () => {},
    startAttempt: async () => {
      starts += 1;
      return {
        close: () => {
          closed += 1;
        },
        inspect: async () => "slow",
      };
    },
  });

  loop.start();
  await flush();
  assert.equal(starts, 1);

  // First 20 s timeout with "slow" extends the same attempt without closing it.
  await fc.advance(ATTEMPT_MS);
  assert.equal(starts, 1);
  assert.equal(closed, 0);
  assert.equal(loop.snapshot().status, "retrying");
  assert.equal(loop.snapshot().hint, "slow");

  // If the handshake finishes during the extension, it connects cleanly on attempt 1.
  loop.markConnected(1);
  assert.equal(loop.snapshot().status, "connected");
  assert.equal(closed, 0);
  assert.equal(fc.pendingCount(), 0);
});

test("refused requires two consecutive failed outcomes before stopping", async () => {
  const fc = fakeClock();
  let starts = 0;
  let closed = 0;
  const loop = new ReconnectLoop({
    clock: fc.clock,
    onState: () => {},
    startAttempt: async () => {
      starts += 1;
      return {
        close: () => {
          closed += 1;
        },
        inspect: async () => "refused",
      };
    },
  });

  loop.start();
  await flush();

  // 1st refused outcome retries with backoff instead of stopping immediately.
  await fc.advance(ATTEMPT_MS);
  assert.equal(loop.snapshot().status, "waiting");
  assert.equal(loop.snapshot().refusedStreak, 1);
  assert.equal(closed, 1);

  // 2nd consecutive refused outcome stops the loop in refused state.
  await fc.advance(2_000 + ATTEMPT_MS);
  assert.equal(loop.snapshot().status, "refused");
  assert.equal(loop.snapshot().refusedStreak, 2);
  assert.equal(closed, 2);
  assert.equal(fc.pendingCount(), 0);

  // No further attempts even after a long time or network wake.
  await fc.advance(120_000);
  loop.onNetworkWake();
  await flush();
  assert.equal(starts, 2);
});

test("stop halts the loop and ignores late callbacks from old attempts", async () => {
  const fc = fakeClock();
  let closed = 0;
  let resolveSlowStart;
  const slowStart = new Promise((r) => {
    resolveSlowStart = r;
  });

  const loop = new ReconnectLoop({
    clock: fc.clock,
    onState: () => {},
    startAttempt: async () => slowStart,
  });

  loop.start();
  assert.equal(loop.snapshot().status, "retrying");
  const firstId = 1;
  assert.equal(loop.isCurrent(firstId), true);

  loop.stop();
  assert.equal(loop.snapshot().status, "stopped");
  assert.equal(loop.isCurrent(firstId), false);
  assert.equal(fc.pendingCount(), 0);

  // Late startAttempt resolution must be closed immediately and must not restart the loop.
  resolveSlowStart({
    close: () => {
      closed += 1;
    },
    inspect: async () => "no_reply",
  });
  await flush();
  assert.equal(closed, 1);
  assert.equal(loop.snapshot().status, "stopped");
  assert.equal(fc.pendingCount(), 0);

  // Late markConnected from old attempt is ignored.
  loop.markConnected(firstId);
  assert.equal(loop.snapshot().status, "stopped");
});
