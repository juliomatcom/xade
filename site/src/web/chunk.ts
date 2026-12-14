// 16 KiB chunking of crates/remote/src/chunk.rs: msg_id u32 | chunk_index u16 | chunk_count u16 |
// flags u8 | payload, big-endian.

/// Largest DataChannel message we send, header included: 16 KiB is what every browser takes.
export const MAX_MESSAGE = 16_384;
export const HEADER_LEN = 9;
/// Payload of one sent chunk, so a whole message stays within MAX_MESSAGE.
export const MAX_CHUNK_PAYLOAD = MAX_MESSAGE - HEADER_LEN;
/// Payload accepted from a peer: older peers filled the payload to 16 KiB before the header.
const MAX_RECV_PAYLOAD = MAX_MESSAGE;
export const MAX_FRAME_SIZE = 4 * 1024 * 1024;
export const STALE_AFTER_MS = 30_000;
const MAX_IN_FLIGHT = 8;
const MAX_CHUNKS = Math.ceil(MAX_FRAME_SIZE / MAX_CHUNK_PAYLOAD);

export class ChunkError extends Error {}

const bad = (msg: string): never => {
  throw new ChunkError(msg);
};

export class Chunker {
  private nextId = 0;

  split(data: Uint8Array): Uint8Array[] {
    if (data.length > MAX_FRAME_SIZE) bad("frame too large");
    const id = this.nextId;
    this.nextId = (this.nextId + 1) >>> 0;
    const count = Math.max(1, Math.ceil(data.length / MAX_CHUNK_PAYLOAD));
    const out: Uint8Array[] = [];
    for (let i = 0; i < count; i++) {
      const payload = data.subarray(i * MAX_CHUNK_PAYLOAD, (i + 1) * MAX_CHUNK_PAYLOAD);
      const chunk = new Uint8Array(HEADER_LEN + payload.length);
      const view = new DataView(chunk.buffer);
      view.setUint32(0, id, false);
      view.setUint16(4, i, false);
      view.setUint16(6, count, false);
      chunk[8] = 0;
      chunk.set(payload, HEADER_LEN);
      out.push(chunk);
    }
    return out;
  }
}

interface Partial {
  count: number;
  parts: (Uint8Array | undefined)[];
  received: number;
  bytes: number;
  /** When the last chunk arrived: a slow link is fine, a stalled one is dropped. */
  started: number;
}

export class Reassembler {
  private partials = new Map<number, Partial>();

  get pending(): number {
    return this.partials.size;
  }

  /** The largest frame still arriving, and when any chunk last arrived: what a long load shows. */
  get progress(): { received: number; count: number; at: number } | null {
    let best: Partial | null = null;
    let at = 0;
    for (const p of this.partials.values()) {
      if (!best || p.count > best.count) best = p;
      at = Math.max(at, p.started);
    }
    return best ? { received: best.received, count: best.count, at } : null;
  }

  /** The whole message once its last chunk arrives, else null. A bad chunk throws and drops its frame. */
  push(chunk: Uint8Array, now: number = Date.now()): Uint8Array | null {
    for (const [id, p] of this.partials) {
      if (now - p.started >= STALE_AFTER_MS) this.partials.delete(id);
    }
    if (chunk.length < HEADER_LEN) bad("short header");
    const view = new DataView(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    const id = view.getUint32(0, false);
    const index = view.getUint16(4, false);
    const count = view.getUint16(6, false);
    if (chunk[8] !== 0) bad("unknown flags");
    if (count === 0 || count > MAX_CHUNKS) bad("bad chunk count");
    if (index >= count) bad("chunk index out of bounds");
    const payload = chunk.subarray(HEADER_LEN);
    if (payload.length > MAX_RECV_PAYLOAD) bad("chunk too large");
    if (!this.partials.has(id) && this.partials.size >= MAX_IN_FLIGHT) bad("too many incomplete frames");
    let p = this.partials.get(id);
    if (!p) {
      p = { count, parts: new Array(count), received: 0, bytes: 0, started: now };
      this.partials.set(id, p);
    }
    try {
      if (p.count !== count) bad("chunk count mismatch");
      if (p.parts[index]) bad("duplicate chunk");
      p.bytes += payload.length;
      if (p.bytes > MAX_FRAME_SIZE) bad("frame too large");
    } catch (e) {
      this.partials.delete(id);
      throw e;
    }
    p.started = now;
    p.parts[index] = payload.slice();
    p.received += 1;
    if (p.received < p.count) return null;
    this.partials.delete(id);
    const out = new Uint8Array(p.bytes);
    let at = 0;
    for (const part of p.parts) {
      out.set(part!, at);
      at += part!.length;
    }
    return out;
  }
}
