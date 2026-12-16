// Voice input: the WAV the desktop validates, the resampler, the cap, the pieces, the gating and the wire.
import assert from "node:assert/strict";
import test from "node:test";
import { Chunker, Reassembler } from "./chunk.ts";
import { initialState, reduce } from "./store.ts";
import {
  appendTranscript,
  buildWav,
  captureErrorKey,
  Downsampler,
  failureKey,
  formatElapsed,
  MAX_PCM_BYTES,
  MAX_SAMPLES,
  PcmBuffer,
  pieceAt,
  pieceCount,
  reduceLevels,
  retryable,
  VOICE_PIECE,
  VoiceJobs,
  voiceMode,
  wavHeader,
} from "./voice.ts";

const u32 = (n) => [n & 255, (n >> 8) & 255, (n >> 16) & 255, (n >>> 24) & 255];
const u16 = (n) => [n & 255, (n >> 8) & 255];
const ascii = (s) => [...s].map((c) => c.charCodeAt(0));

test("the WAV header is byte-exact for N samples", () => {
  const n = 1000;
  const want = [
    ...ascii("RIFF"), ...u32(36 + 2 * n), ...ascii("WAVE"),
    ...ascii("fmt "), ...u32(16), ...u16(1), ...u16(1), ...u32(16000), ...u32(32000), ...u16(2), ...u16(16),
    ...ascii("data"), ...u32(2 * n),
  ];
  assert.equal(want.length, 44);
  assert.deepEqual([...wavHeader(n)], want);
  const wav = buildWav(Int16Array.from({ length: n }, (_, i) => i - 500));
  assert.equal(wav.length, 44 + 2 * n);
  assert.deepEqual([...wav.subarray(0, 44)], want);
  // Samples are little-endian, signed.
  assert.deepEqual([...wav.subarray(44, 48)], [...u16(0x10000 - 500), ...u16(0x10000 - 499)]);
  assert.equal(buildWav(new Int16Array(0)).length, 44);
});

function sine(rate, hz, seconds, amp = 0.5) {
  return Float32Array.from({ length: Math.round(rate * seconds) }, (_, i) => amp * Math.sin((2 * Math.PI * hz * i) / rate));
}
const peak = (pcm) => pcm.reduce((m, v) => Math.max(m, Math.abs(v)), 0);

for (const rate of [44100, 48000, 16000, 8000]) {
  test(`${rate} Hz downsamples to 16 kHz keeping a sine's level, in any block size`, () => {
    const input = sine(rate, 440, 2);
    const whole = new Downsampler(rate).push(input);
    assert.ok(Math.abs(whole.length - 32000) <= 1, `length ${whole.length}`);
    const body = whole.subarray(200);
    assert.ok(peak(body) > 0.45 * 32767 && peak(body) <= 0.5 * 32767 + 2, `peak ${peak(body)}`);
    // The same audio in odd blocks gives the same samples.
    const d = new Downsampler(rate);
    const parts = [];
    for (let at = 0, size = 97; at < input.length; at += size, size = (size * 7) % 997 + 1) parts.push(...d.push(input.subarray(at, at + size)));
    assert.ok(Math.abs(parts.length - whole.length) <= 1);
    for (let i = 0; i < Math.min(parts.length, whole.length); i++) assert.ok(Math.abs(parts[i] - whole[i]) <= 1);
  });
}

test("a tone above 8 kHz is attenuated instead of folding into the band", () => {
  const out = new Downsampler(48000).push(sine(48000, 15000, 1));
  assert.ok(peak(out.subarray(100)) < 0.1 * 32767);
});

test("full scale and NaN stay inside 16 bits", () => {
  const out = new Downsampler(16000).push(Float32Array.from([2, -2, NaN, 1, -1]));
  assert.deepEqual([...out], [32767, -32767, 0, 32767, -32767]);
});

test("the recording is capped at five minutes, 9.6 MB of audio", () => {
  assert.equal(MAX_PCM_BYTES, 9_600_000);
  assert.equal(MAX_SAMPLES * 2, MAX_PCM_BYTES);
  const buf = new PcmBuffer();
  assert.equal(buf.push(new Int16Array(MAX_SAMPLES - 10).fill(1)), false);
  assert.equal(buf.full, false);
  assert.equal(buf.push(new Int16Array(100).fill(2)), true);
  assert.equal(buf.samples, MAX_SAMPLES);
  assert.equal(buf.push(new Int16Array(50).fill(3)), true);
  assert.equal(buf.samples, MAX_SAMPLES);
  const wav = buf.toWav();
  assert.equal(wav.length, 44 + MAX_PCM_BYTES);
  assert.ok(wav.length <= 10 * 1024 * 1024);
  assert.equal(new DataView(wav.buffer).getUint32(40, true), MAX_PCM_BYTES);
  // The last kept sample is the cap's, not a dropped one.
  assert.equal(new DataView(wav.buffer).getInt16(wav.length - 2, true), 2);
});

test("pieces are in order, independent base64, and join back to the WAV", () => {
  const wav = buildWav(Int16Array.from({ length: 450_000 }, (_, i) => (i * 31) % 20000 - 10000));
  const total = pieceCount(wav.length);
  assert.equal(total, Math.ceil(wav.length / VOICE_PIECE));
  assert.ok(total > 1);
  assert.equal(VOICE_PIECE % 3, 0);
  const joined = Buffer.concat(Array.from({ length: total }, (_, i) => Buffer.from(pieceAt(wav, i), "base64")));
  assert.deepEqual(new Uint8Array(joined), wav);
  assert.equal(pieceCount(0), 1);
  assert.equal(pieceAt(new Uint8Array(0), 0), "");
});

test("a transcription goes out as ordered pieces and resolves with the desktop's text", async () => {
  const sent = [];
  const link = { send: (m) => sent.push(m), drain: async () => {} };
  const jobs = new VoiceJobs();
  const wav = buildWav(new Int16Array(500_000));
  const { jobId, result } = jobs.start(link, wav, "job-1");
  assert.equal(jobId, "job-1");
  await new Promise((r) => setTimeout(r, 10));
  const total = pieceCount(wav.length);
  assert.deepEqual(sent.map((m) => m.index), Array.from({ length: total }, (_, i) => i));
  for (const m of sent) assert.deepEqual([m.type, m.job_id, m.total], ["transcribe", "job-1", total]);
  assert.ok(jobs.settle({ type: "transcribed", job_id: "other", text: "x" }));
  assert.ok(jobs.settle({ type: "transcribed", job_id: "job-1", text: "hello there" }));
  assert.equal(await result, "hello there");
  assert.equal(jobs.settle({ type: "ping" }), false);
});

test("a failure carries the desktop's code; a cancel stops sending and tells the desktop", async () => {
  const sent = [];
  const link = { send: (m) => sent.push(m), drain: async () => {} };
  const jobs = new VoiceJobs();
  const a = jobs.start(link, buildWav(new Int16Array(100)), "a");
  await new Promise((r) => setTimeout(r, 5));
  jobs.settle({ type: "transcribe_failed", job_id: "a", error: "busy" });
  await assert.rejects(a.result, (e) => e.code === "busy");

  sent.length = 0;
  let release;
  const slow = { send: (m) => sent.push(m), drain: () => new Promise((r) => (release = r)) };
  const b = jobs.start(slow, buildWav(new Int16Array(500_000)), "b");
  jobs.cancel(slow, "b");
  await assert.rejects(b.result, (e) => e.code === "cancelled");
  release();
  await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual(sent, [{ type: "cancel_transcribe", job_id: "b" }]);

  const c = jobs.start(link, buildWav(new Int16Array(10)), "c");
  jobs.failAll();
  await assert.rejects(c.result, (e) => e.code === "link");
});

test("unknown failure codes never surface raw", () => {
  assert.equal(failureKey("not_ready"), "voice_setup");
  assert.equal(failureKey("busy"), "voice_busy");
  assert.equal(failureKey("nothing_heard"), "voice_nothing");
  assert.equal(failureKey("invalid_audio"), "voice_invalid");
  assert.equal(failureKey("too_large"), "voice_too_large");
  for (const code of ["bad_pieces", "failed", "link", "something_new", ""]) assert.equal(failureKey(code), "voice_failed");
  assert.equal(captureErrorKey({ name: "NotAllowedError" }), "voice_denied");
  assert.equal(captureErrorKey(new DOMException("x", "NotFoundError")), "voice_no_mic");
  assert.equal(captureErrorKey(new Error("boom")), "voice_capture_failed");
  assert.equal(captureErrorKey(undefined), "voice_capture_failed");
});

test("voice is offered by protocol and readiness", () => {
  assert.equal(voiceMode(3, true), "off");
  assert.equal(voiceMode(3, false), "off");
  assert.equal(voiceMode(3, null), "off");
  assert.equal(voiceMode(0, undefined), "off");
  assert.equal(voiceMode(4, undefined), "off");
  assert.equal(voiceMode(4, null), "off");
  assert.equal(voiceMode(4, false), "setup");
  assert.equal(voiceMode(4, true), "ready");
  assert.equal(voiceMode(5, true), "ready");
});

test("hello drives readiness, and a message from the future changes nothing", () => {
  const parse = (json) => JSON.parse(json);
  let s = reduce(initialState, parse('{"type":"hello","xade_version":"0.36.0","protocol_version":4,"voice_ready":false}'));
  assert.deepEqual([s.protocol, s.voiceReady, voiceMode(s.protocol, s.voiceReady)], [4, false, "setup"]);
  s = reduce(s, parse('{"type":"hello","xade_version":"0.36.0","protocol_version":4,"voice_ready":true}'));
  assert.equal(voiceMode(s.protocol, s.voiceReady), "ready");
  s = reduce(s, parse('{"type":"hello","xade_version":"0.36.0","protocol_version":4,"voice_ready":false}'));
  assert.equal(voiceMode(s.protocol, s.voiceReady), "setup");
  assert.equal(reduce(s, parse('{"type":"from_the_future"}')), s);
  const old = reduce(s, parse('{"type":"hello","xade_version":"0.35.0","protocol_version":3}'));
  assert.equal(old.voiceReady, null);
  assert.equal(voiceMode(old.protocol, old.voiceReady), "off");
  // Replies are the jobs' business, not the store's.
  assert.equal(reduce(old, parse('{"type":"transcribed","job_id":"j","text":"hi"}')), old);
  assert.equal(reduce(old, parse('{"type":"transcribe_failed","job_id":"j","error":"busy"}')), old);
});

test("the voice messages are the wire the desktop reads", () => {
  const wire = (m) => {
    const frames = new Chunker().split(new TextEncoder().encode(JSON.stringify(m)));
    const re = new Reassembler();
    let out = null;
    for (const f of frames) out = re.push(f);
    return JSON.parse(new TextDecoder().decode(out));
  };
  assert.deepEqual(wire({ type: "transcribe", job_id: "j", index: 0, total: 2, data: "AA==" }), { type: "transcribe", job_id: "j", index: 0, total: 2, data: "AA==" });
  assert.equal(JSON.stringify({ type: "cancel_transcribe", job_id: "j" }), '{"type":"cancel_transcribe","job_id":"j"}');
  // A piece is one DataChannel message of a few chunks, well inside the frame cap.
  const piece = pieceAt(new Uint8Array(VOICE_PIECE), 0);
  assert.ok(piece.length < 4 * 1024 * 1024);
  assert.deepEqual(wire({ type: "transcribe", job_id: "j", index: 3, total: 4, data: piece }).data, piece);
});

test("level bars and the timer", () => {
  assert.deepEqual(reduceLevels(new Uint8Array(1024).fill(128), 4), [0, 0, 0, 0]);
  const data = new Uint8Array(8).fill(128);
  data[0] = 255;
  data[5] = 0;
  const bars = reduceLevels(data, 4);
  assert.equal(bars.length, 4);
  assert.ok(Math.abs(bars[0] - 127 / 128) < 1e-9);
  assert.equal(bars[1], 0);
  assert.equal(bars[2], 1);
  assert.equal(bars[3], 0);
  assert.equal(reduceLevels(new Uint8Array(3), 8).length, 8);
  assert.equal(formatElapsed(0), "0:00");
  assert.equal(formatElapsed(8.9), "0:08");
  assert.equal(formatElapsed(65), "1:05");
  assert.equal(formatElapsed(300), "5:00");
  assert.equal(formatElapsed(-3), "0:00");
});

test("a transcript is appended with one space and never replaces the input", () => {
  assert.equal(appendTranscript("", " hello "), "hello");
  assert.equal(appendTranscript("fix the bug", "in the parser"), "fix the bug in the parser");
  assert.equal(appendTranscript("fix ", "it"), "fix it");
  assert.equal(appendTranscript("fix\n", "it"), "fix\nit");
  assert.equal(appendTranscript("keep", "  "), "keep");
});

test("only a transient failure keeps the recording for Retry", () => {
  for (const code of ["nothing_heard", "invalid_audio", "too_large"]) assert.equal(retryable(code), false, code);
  for (const code of ["busy", "failed", "not_ready", "bad_pieces", "something_new"]) assert.equal(retryable(code), true, code);
});
