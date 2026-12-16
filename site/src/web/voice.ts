// Voice input on the phone: record the microphone, turn it into the 16 kHz mono 16-bit WAV the
// desktop validates (apps/desktop/src/voice/wav.rs), send it in pieces and get text back. The
// pure parts (gating, resampling, WAV, pieces, levels) are plain functions the node tests drive;
// only `Recorder` touches the browser.

import { toBase64 } from "./upload.ts";
import type { ClientMsg, HostMsg } from "./types.ts";

/// The first protocol that carries `voice_ready` and `transcribe`.
export const VOICE_PROTOCOL = 4;
/// Samples per second of the WAV, whatever the microphone runs at.
export const VOICE_RATE = 16_000;
/// Longest recording, as on the desktop.
export const MAX_SECONDS = 300;
export const MAX_SAMPLES = MAX_SECONDS * VOICE_RATE;
/// Bytes of audio in the longest recording (9.6 MB); the WAV adds its header.
export const MAX_PCM_BYTES = MAX_SAMPLES * 2;
export const WAV_HEADER = 44;
/// Raw bytes per piece (a multiple of 3, so every piece is base64 on its own).
export const VOICE_PIECE = 384 * 1024;
/// Shorter than this is a stray tap, not speech.
export const MIN_SAMPLES = VOICE_RATE / 5;

export type VoiceMode = "off" | "setup" | "ready";

/**
 * What the composer offers: nothing for a desktop before protocol 4 or one that never said
 * whether voice works, the mic with a setup hint when its voice is not ready, the full flow when it is.
 */
export function voiceMode(protocol: number, ready: boolean | null | undefined): VoiceMode {
  if (protocol < VOICE_PROTOCOL || ready === null || ready === undefined) return "off";
  return ready ? "ready" : "setup";
}

// ---- WAV ----

/** The canonical 44-byte header of `samples` 16 kHz mono 16-bit samples. */
export function wavHeader(samples: number): Uint8Array {
  const dataLen = samples * 2;
  const out = new Uint8Array(WAV_HEADER);
  const v = new DataView(out.buffer);
  const tag = (at: number, s: string) => {
    for (let i = 0; i < s.length; i++) out[at + i] = s.charCodeAt(i);
  };
  tag(0, "RIFF");
  v.setUint32(4, 36 + dataLen, true);
  tag(8, "WAVE");
  tag(12, "fmt ");
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true); // PCM
  v.setUint16(22, 1, true); // mono
  v.setUint32(24, VOICE_RATE, true);
  v.setUint32(28, VOICE_RATE * 2, true); // byte rate
  v.setUint16(32, 2, true); // block align
  v.setUint16(34, 16, true); // bits per sample
  tag(36, "data");
  v.setUint32(40, dataLen, true);
  return out;
}

export function buildWav(pcm: Int16Array): Uint8Array {
  const out = new Uint8Array(WAV_HEADER + pcm.length * 2);
  out.set(wavHeader(pcm.length), 0);
  const v = new DataView(out.buffer);
  for (let i = 0; i < pcm.length; i++) v.setInt16(WAV_HEADER + i * 2, pcm[i], true);
  return out;
}

const toI16 = (x: number): number => {
  const c = x > 1 ? 1 : x < -1 ? -1 : x;
  // NaN compares false both ways; keep it out of the file.
  return c === c ? Math.round(c * 32767) : 0;
};

/**
 * Turns mono float frames at any rate into 16 kHz samples, a block at a time: every output sample
 * is the average of the source span it covers (a box filter, fractional edges weighted), which
 * keeps the aliasing of a plain decimation out. State carries across `push` calls.
 */
export class Downsampler {
  private readonly step: number;
  private acc = 0;
  private filled = 0;

  constructor(srcRate: number) {
    this.step = Math.max(srcRate, 1) / VOICE_RATE;
  }

  push(input: Float32Array): Int16Array {
    const out = new Int16Array(Math.ceil((this.filled + input.length) / this.step) + 1);
    let n = 0;
    for (let i = 0; i < input.length; i++) {
      const x = input[i];
      let left = 1;
      while (left > 1e-9) {
        const take = Math.min(left, this.step - this.filled);
        this.acc += x * take;
        this.filled += take;
        left -= take;
        if (this.step - this.filled <= 1e-9) {
          out[n++] = toI16(this.acc / this.step);
          this.acc = 0;
          this.filled = 0;
        }
      }
    }
    return out.subarray(0, n);
  }
}

/** The recording so far, held to the five-minute cap. */
export class PcmBuffer {
  private chunks: Int16Array[] = [];
  private n = 0;

  get samples(): number {
    return this.n;
  }

  get full(): boolean {
    return this.n >= MAX_SAMPLES;
  }

  /** Adds samples up to the cap, dropping the rest; true once the cap is reached. */
  push(chunk: Int16Array): boolean {
    const take = chunk.subarray(0, Math.max(0, Math.min(chunk.length, MAX_SAMPLES - this.n)));
    if (take.length > 0) {
      this.chunks.push(take);
      this.n += take.length;
    }
    return this.full;
  }

  toWav(): Uint8Array {
    const pcm = new Int16Array(this.n);
    let at = 0;
    for (const c of this.chunks) {
      pcm.set(c, at);
      at += c.length;
    }
    return buildWav(pcm);
  }
}

// ---- pieces and jobs ----

export const pieceCount = (len: number): number => Math.max(1, Math.ceil(len / VOICE_PIECE));

/** Base64 of piece `index`; pieces are decoded on their own and joined in order. */
export const pieceAt = (bytes: Uint8Array, index: number): string => toBase64(bytes.subarray(index * VOICE_PIECE, (index + 1) * VOICE_PIECE));

export interface VoiceLink {
  send(m: ClientMsg): void;
  /** Resolves once the channel's send buffer has room again; rejects when the channel closed. */
  drain(): Promise<void>;
}

export class TranscribeError extends Error {
  code: string;
  constructor(code: string) {
    super(code);
    this.code = code;
  }
}

/** Transcriptions in flight, settled by the desktop's `transcribed` / `transcribe_failed`. */
export class VoiceJobs {
  private readonly waiting = new Map<string, { resolve(text: string): void; reject(e: TranscribeError): void }>();

  /** Feeds a host message; true when it was a transcription reply. */
  settle(m: HostMsg): boolean {
    if (m.type !== "transcribed" && m.type !== "transcribe_failed") return false;
    const w = this.waiting.get(m.job_id);
    this.waiting.delete(m.job_id);
    if (w) m.type === "transcribed" ? w.resolve(m.text) : w.reject(new TranscribeError(m.error));
    return true;
  }

  /** Fails every job (the link ended). */
  failAll(code = "link"): void {
    for (const w of this.waiting.values()) w.reject(new TranscribeError(code));
    this.waiting.clear();
  }

  /** Sends `wav` in ordered pieces under a fresh job id; `result` is the text. */
  start(link: VoiceLink, wav: Uint8Array, jobId: string = crypto.randomUUID()): { jobId: string; result: Promise<string> } {
    const result = new Promise<string>((resolve, reject) => this.waiting.set(jobId, { resolve, reject }));
    result.catch(() => {});
    const total = pieceCount(wav.length);
    void (async () => {
      for (let index = 0; index < total; index++) {
        await link.drain();
        if (!this.waiting.has(jobId)) return; // cancelled, or the desktop already answered
        link.send({ type: "transcribe", job_id: jobId, index, total, data: pieceAt(wav, index) });
      }
    })().catch(() => {
      // drain() rejects when the channel closed
      const w = this.waiting.get(jobId);
      this.waiting.delete(jobId);
      w?.reject(new TranscribeError("link"));
    });
    return { jobId, result };
  }

  /** Drops the job here and on the desktop. */
  cancel(link: VoiceLink, jobId: string): void {
    const w = this.waiting.get(jobId);
    this.waiting.delete(jobId);
    w?.reject(new TranscribeError("cancelled"));
    try {
      link.send({ type: "cancel_transcribe", job_id: jobId });
    } catch {
      // the link is gone, and the desktop with it
    }
  }
}

// ---- text ----

export type VoiceKey =
  | "voice_setup"
  | "voice_busy"
  | "voice_nothing"
  | "voice_invalid"
  | "voice_too_large"
  | "voice_failed"
  | "voice_denied"
  | "voice_no_mic"
  | "voice_capture_failed";

/** The message for a `transcribe_failed` code; an unknown code is a plain failure, never shown raw. */
export function failureKey(code: string): VoiceKey {
  switch (code) {
    case "not_ready":
      return "voice_setup";
    case "busy":
      return "voice_busy";
    case "nothing_heard":
      return "voice_nothing";
    case "invalid_audio":
      return "voice_invalid";
    case "too_large":
      return "voice_too_large";
    default:
      return "voice_failed";
  }
}

/** Whether a failed recording is worth keeping for Retry: not when it was empty or the desktop refused it as it is. */
export function retryable(code: string): boolean {
  return code !== "nothing_heard" && code !== "invalid_audio" && code !== "too_large";
}

export function captureErrorKey(e: unknown): VoiceKey {
  const name = e instanceof Error || (typeof e === "object" && e !== null && "name" in e) ? String((e as { name: unknown }).name) : "";
  if (name === "NotAllowedError") return "voice_denied";
  if (name === "NotFoundError") return "voice_no_mic";
  return "voice_capture_failed";
}

/** The transcript after what is typed already, one space between, never auto-sent. */
export function appendTranscript(prev: string, text: string): string {
  const add = text.trim();
  if (!add) return prev;
  return `${prev}${prev && !/\s$/.test(prev) ? " " : ""}${add}`;
}

/** `m:ss`. */
export function formatElapsed(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** Bar heights (0 to 1) for the live waveform: the peak of each slice of an analyser's byte time-domain data. */
export function reduceLevels(data: Uint8Array, bars: number): number[] {
  const out: number[] = [];
  for (let b = 0; b < bars; b++) {
    const from = Math.floor((b * data.length) / bars);
    const to = Math.max(from + 1, Math.floor(((b + 1) * data.length) / bars));
    let peak = 0;
    for (let i = from; i < to && i < data.length; i++) peak = Math.max(peak, Math.abs(data[i] - 128));
    out.push(Math.min(1, peak / 128));
  }
  return out;
}

// ---- the microphone ----

/** Where the worklet processor is served from (site/public/remote/voice-worklet.js). */
const WORKLET_URL = "/remote/voice-worklet.js";

declare const __XADE_VERSION__: string;

type AudioCtor = typeof AudioContext;

/**
 * One recording. Construct it inside the tap handler: the context is made and resumed before any
 * await, which iOS Safari only allows within the gesture. Every path out (`finish`, `cancel`,
 * an error in `start`) calls `release`, which stops each track and closes the context.
 */
export class Recorder {
  readonly ctx: AudioContext;
  /** Called once when the five-minute cap is reached. */
  onFull: (() => void) | null = null;
  private analyser: AnalyserNode | null = null;
  private scratch = new Uint8Array(1024);
  private stream: MediaStream | null = null;
  private nodes: AudioNode[] = [];
  private pcm = new PcmBuffer();
  private down: Downsampler | null = null;
  private released = false;
  private capped = false;

  constructor() {
    const Ctor: AudioCtor | undefined = window.AudioContext ?? (window as unknown as { webkitAudioContext?: AudioCtor }).webkitAudioContext;
    if (!Ctor) throw new Error("no AudioContext");
    this.ctx = new Ctor();
    void this.ctx.resume().catch(() => {});
  }

  get seconds(): number {
    return this.pcm.samples / VOICE_RATE;
  }

  /** Asks for the microphone and starts capturing; rejects with the browser's error. */
  async start(): Promise<void> {
    if (!navigator.mediaDevices?.getUserMedia) throw new Error("no microphone API");
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    if (this.released) {
      for (const track of stream.getTracks()) track.stop();
      return;
    }
    this.stream = stream;
    const ctx = this.ctx;
    await ctx.resume();
    this.down = new Downsampler(ctx.sampleRate);
    const source = ctx.createMediaStreamSource(stream);
    const analyser = ctx.createAnalyser();
    analyser.fftSize = this.scratch.length;
    source.connect(analyser);
    // The capture node is pulled by the graph's end; the silent gain keeps the mic out of the speakers.
    const sink = ctx.createGain();
    sink.gain.value = 0;
    sink.connect(ctx.destination);
    // WebKit only runs an analyser that reaches the destination.
    analyser.connect(sink);
    let capture: AudioNode;
    if (ctx.audioWorklet) {
      await ctx.audioWorklet.addModule(`${WORKLET_URL}?v=${__XADE_VERSION__}`);
      const node = new AudioWorkletNode(ctx, "xade-capture", { numberOfInputs: 1, numberOfOutputs: 1, outputChannelCount: [1], channelCount: 1, channelCountMode: "explicit" });
      node.port.onmessage = (e: MessageEvent<Float32Array>) => this.feed(e.data);
      capture = node;
    } else {
      // Safari before 14.1 has no worklets.
      const node = ctx.createScriptProcessor(4096, 1, 1);
      node.onaudioprocess = (e) => this.feed(new Float32Array(e.inputBuffer.getChannelData(0)));
      capture = node;
    }
    source.connect(capture);
    capture.connect(sink);
    this.nodes = [source, analyser, capture, sink];
    this.analyser = analyser;
    if (this.released) this.release();
  }

  private feed(frames: Float32Array): void {
    if (this.released || this.capped || !this.down) return;
    if (this.pcm.push(this.down.push(frames))) {
      this.capped = true;
      this.onFull?.();
    }
  }

  /** Bar heights for the waveform right now (all zero before the microphone is on). */
  levels(bars: number): number[] {
    if (!this.analyser || this.released) return new Array<number>(bars).fill(0);
    this.analyser.getByteTimeDomainData(this.scratch as Uint8Array<ArrayBuffer>);
    return reduceLevels(this.scratch, bars);
  }

  /** Ends the recording and returns its WAV. */
  finish(): { wav: Uint8Array; samples: number } {
    const samples = this.pcm.samples;
    const wav = this.pcm.toWav();
    this.release();
    return { wav, samples };
  }

  cancel(): void {
    this.release();
  }

  private release(): void {
    if (this.released) return;
    this.released = true;
    for (const n of this.nodes) {
      if (n instanceof AudioWorkletNode) n.port.onmessage = null;
      if ("onaudioprocess" in n) (n as ScriptProcessorNode).onaudioprocess = null;
      try {
        n.disconnect();
      } catch {
        // already disconnected
      }
    }
    this.nodes = [];
    this.analyser = null;
    for (const track of this.stream?.getTracks() ?? []) track.stop();
    this.stream = null;
    void this.ctx.close().catch(() => {});
  }
}
