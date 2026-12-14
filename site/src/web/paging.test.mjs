import assert from "node:assert/strict";
import test from "node:test";
import { applyOlder, olderCursors } from "./store.ts";

const msg = (seq, id = `m${seq}`) => ({ id, seq, role: "user", text: String(seq), created_at: seq });
const thread = (messages, hasOlder) => ({ status: "idle", messages, liveText: "", liveThinking: null, permissions: [], hasOlder });
const opened = (o) => ({ id: "s", kind: "single", thread: thread([], false), teamMessages: [], members: {}, paused: null, error: null, teamHasOlder: false, loadingOlder: true, ...o });

test("a single session pages back from its oldest stored message, never a live echo", () => {
  const o = opened({ thread: thread([msg(0, "live"), msg(51), msg(52)], true) });
  assert.deepEqual(olderCursors(o, null), [{ before_seq: 51 }]);
  assert.deepEqual(olderCursors(opened({ thread: thread([msg(51)], false) }), null), []);
});

test("the Team tab pages back the feed and every member; a member tab only that member", () => {
  const o = opened({
    kind: "multi",
    teamMessages: [msg(10)],
    teamHasOlder: true,
    members: { a: { handle: "a", thread: thread([msg(5)], true) }, b: { handle: "b", thread: thread([msg(7)], false) } },
  });
  assert.deepEqual(olderCursors(o, "team"), [{ before_seq: 10 }, { thread: "a", before_seq: 5 }]);
  assert.deepEqual(olderCursors(o, "a"), [{ thread: "a", before_seq: 5 }]);
  assert.deepEqual(olderCursors(o, "b"), []);
});

test("older pages go before what is held, once, and clear the loading flag", () => {
  const o = opened({ thread: thread([msg(3), msg(4)], true) });
  const next = applyOlder(o, [{ messages: [msg(1), msg(2), msg(3)], has_older: false }]);
  assert.deepEqual(next.thread.messages.map((m) => m.seq), [1, 2, 3, 4]);
  assert.equal(next.thread.hasOlder, false);
  assert.equal(next.loadingOlder, false);
  const multi = opened({ kind: "multi", teamMessages: [msg(9)], members: { a: { handle: "a", thread: thread([msg(5)], true) } } });
  const after = applyOlder(multi, [
    { team_messages: [msg(8)], has_older: true },
    { thread: "a", messages: [msg(4)], has_older: false },
  ]);
  assert.deepEqual(after.teamMessages.map((m) => m.seq), [8, 9]);
  assert.equal(after.teamHasOlder, true);
  assert.deepEqual(after.members.a.thread.messages.map((m) => m.seq), [4, 5]);
});

test("a page that adds nothing, or no pages at all, ends paging so nothing asks again in a loop", () => {
  const o = opened({ thread: thread([msg(3)], true) });
  const same = applyOlder(o, [{ messages: [msg(3)], has_older: true }]);
  assert.equal(same.thread.hasOlder, false);
  assert.deepEqual(olderCursors(same, null), []);
  const multi = opened({ kind: "multi", teamMessages: [msg(9)], teamHasOlder: true, members: { a: { handle: "a", thread: thread([msg(5)], true) } } });
  const failed = applyOlder(multi, []);
  assert.deepEqual(olderCursors(failed, "team"), []);
  assert.equal(failed.loadingOlder, false);
});
