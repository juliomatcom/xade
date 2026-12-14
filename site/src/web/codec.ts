// Compact offer/answer payloads: the byte layout of crates/remote/src/payload.rs. URL-safe
// Base64 without padding, big-endian integers, strict about lengths and trailing bytes.

export const VERSION = 1;
export const QR_BASE_URL = "https://xadecode.com/remote/#";
/// The worker a one-byte offer field names; the same constant as the default URL in the Rust crate.
export const DEFAULT_WORKER_URL = "https://relay.xadecode.workers.dev";
const MAX_WORKER_URL = 200;

export interface Offer {
  fingerprint: Uint8Array; // 32
  ufrag: string; // 4 alphanumeric
  pwd: string; // 22 alphanumeric
  sessionToken: Uint8Array; // 16
  httpPort: number;
  udpPort: number;
  lanIps: string[]; // 1..=3 dotted IPv4, the first is the /pair target
  srflx: { ip: string; port: number } | null; // the public address a STUN server saw, if known
  worker: string | null; // where the sealed answer is posted, if the desktop listens on one
}

export interface Candidate {
  ip: string;
  port: number;
}

export interface Answer {
  fingerprint: Uint8Array; // 32
  ufrag: string; // 4..=32 printable ASCII
  pwd: string; // 22..=64 printable ASCII
  candidates: Candidate[]; // 0..=4
}

export class CodecError extends Error {}

const fail = (msg: string): never => {
  throw new CodecError(msg);
};

export function b64urlEncode(bytes: Uint8Array): string {
  let bin = "";
  for (const b of bytes) bin += String.fromCharCode(b);
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function b64urlDecode(text: string): Uint8Array {
  if (!/^[A-Za-z0-9_-]*$/.test(text) || text.length % 4 === 1) return fail("bad base64");
  const padded = text.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat((4 - (text.length % 4)) % 4);
  const bin = atob(padded);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  // Only the canonical spelling of a payload is accepted, as in Rust.
  if (b64urlEncode(out) !== text) return fail("bad base64");
  return out;
}

class Reader {
  private pos = 0;
  private readonly bytes: Uint8Array;
  constructor(bytes: Uint8Array) {
    this.bytes = bytes;
  }
  take(n: number): Uint8Array {
    if (this.bytes.length - this.pos < n) return fail("truncated");
    const out = this.bytes.slice(this.pos, this.pos + n);
    this.pos += n;
    return out;
  }
  u8(): number {
    return this.take(1)[0];
  }
  u16(): number {
    const b = this.take(2);
    return (b[0] << 8) | b[1];
  }
  done(): boolean {
    return this.pos === this.bytes.length;
  }
  finish(): void {
    if (this.pos !== this.bytes.length) fail("trailing bytes");
  }
}

const ascii = (b: Uint8Array): string => String.fromCharCode(...b);
const isAlnum = (s: string): boolean => /^[A-Za-z0-9]*$/.test(s);
const isIceText = (s: string): boolean => /^[\x21-\x7e]*$/.test(s);
const ip4 = (b: Uint8Array): string => Array.from(b).join(".");

function ip4Bytes(ip: string): number[] {
  const parts = ip.split(".");
  const nums = parts.map((p) => (/^\d{1,3}$/.test(p) ? Number(p) : NaN));
  if (nums.length !== 4 || nums.some((n) => !(n >= 0 && n <= 255))) return fail("bad ip");
  return nums;
}

function pushU16(out: number[], n: number): void {
  if (!Number.isInteger(n) || n < 0 || n > 0xffff) fail("bad port");
  out.push(n >> 8, n & 0xff);
}

const checkVersion = (r: Reader): void => {
  if (r.u8() !== VERSION) fail("unsupported version");
};

export function unpackOfferBytes(bytes: Uint8Array): Offer {
  const r = new Reader(bytes);
  checkVersion(r);
  const fingerprint = r.take(32);
  const ufrag = ascii(r.take(4));
  const pwd = ascii(r.take(22));
  if (!isAlnum(ufrag) || !isAlnum(pwd)) fail("ufrag/pwd must be alphanumeric");
  const sessionToken = r.take(16);
  const httpPort = r.u16();
  const udpPort = r.u16();
  const count = r.u8();
  if (count < 1 || count > 3) fail("lan ip count");
  const lanIps: string[] = [];
  for (let i = 0; i < count; i++) lanIps.push(ip4(r.take(4)));
  // Offers made before STUN end here; read them as having no public address.
  let srflx: Offer["srflx"] = null;
  if (!r.done()) {
    const flag = r.u8();
    if (flag === 1) srflx = { ip: ip4(r.take(4)), port: r.u16() };
    else if (flag !== 0) fail("bad srflx flag");
  }
  // Offers from desktops without a worker end here.
  let worker: string | null = null;
  if (!r.done()) {
    const flag = r.u8();
    if (flag === 1) worker = DEFAULT_WORKER_URL;
    else if (flag === 2) {
      const len = r.u8();
      if (len < 1 || len > MAX_WORKER_URL) fail("worker url length");
      try {
        worker = new TextDecoder("utf-8", { fatal: true }).decode(r.take(len));
      } catch {
        fail("worker url");
      }
    } else fail("bad worker flag");
  }
  r.finish();
  return { fingerprint, ufrag, pwd, sessionToken, httpPort, udpPort, lanIps, srflx, worker };
}

export function packOfferBytes(o: Offer): Uint8Array {
  if (o.lanIps.length < 1 || o.lanIps.length > 3) fail("lan ip count");
  if (o.fingerprint.length !== 32 || o.sessionToken.length !== 16) fail("bad length");
  if (o.ufrag.length !== 4 || o.pwd.length !== 22 || !isAlnum(o.ufrag) || !isAlnum(o.pwd)) {
    fail("ufrag/pwd must be alphanumeric");
  }
  const out: number[] = [VERSION, ...o.fingerprint];
  for (const c of o.ufrag + o.pwd) out.push(c.charCodeAt(0));
  out.push(...o.sessionToken);
  pushU16(out, o.httpPort);
  pushU16(out, o.udpPort);
  out.push(o.lanIps.length);
  for (const ip of o.lanIps) out.push(...ip4Bytes(ip));
  if (o.srflx) {
    out.push(1, ...ip4Bytes(o.srflx.ip));
    pushU16(out, o.srflx.port);
  } else {
    out.push(0);
  }
  if (o.worker === DEFAULT_WORKER_URL) {
    out.push(1);
  } else if (o.worker !== null) {
    const url = new TextEncoder().encode(o.worker);
    if (url.length < 1 || url.length > MAX_WORKER_URL) fail("worker url length");
    out.push(2, url.length, ...url);
  }
  return Uint8Array.from(out);
}

export const unpackOffer = (text: string): Offer => unpackOfferBytes(b64urlDecode(text.trim()));
export const packOffer = (o: Offer): string => b64urlEncode(packOfferBytes(o));

export function unpackAnswerBytes(bytes: Uint8Array): Answer {
  const r = new Reader(bytes);
  checkVersion(r);
  const fingerprint = r.take(32);
  const ufragLen = r.u8();
  if (ufragLen < 4 || ufragLen > 32) fail("ufrag length");
  const ufrag = ascii(r.take(ufragLen));
  const pwdLen = r.u8();
  if (pwdLen < 22 || pwdLen > 64) fail("pwd length");
  const pwd = ascii(r.take(pwdLen));
  if (!isIceText(ufrag)) fail("ufrag");
  if (!isIceText(pwd)) fail("pwd");
  const count = r.u8();
  if (count > 4) fail("candidate count");
  const candidates: Candidate[] = [];
  for (let i = 0; i < count; i++) candidates.push({ ip: ip4(r.take(4)), port: r.u16() });
  r.finish();
  return { fingerprint, ufrag, pwd, candidates };
}

export function packAnswerBytes(a: Answer): Uint8Array {
  if (a.fingerprint.length !== 32) fail("bad length");
  if (a.ufrag.length < 4 || a.ufrag.length > 32 || !isIceText(a.ufrag)) fail("ufrag");
  if (a.pwd.length < 22 || a.pwd.length > 64 || !isIceText(a.pwd)) fail("pwd");
  if (a.candidates.length > 4) fail("candidate count");
  const out: number[] = [VERSION, ...a.fingerprint, a.ufrag.length];
  for (const c of a.ufrag) out.push(c.charCodeAt(0));
  out.push(a.pwd.length);
  for (const c of a.pwd) out.push(c.charCodeAt(0));
  out.push(a.candidates.length);
  for (const c of a.candidates) {
    out.push(...ip4Bytes(c.ip));
    pushU16(out, c.port);
  }
  return Uint8Array.from(out);
}

export const unpackAnswer = (text: string): Answer => unpackAnswerBytes(b64urlDecode(text.trim()));
export const packAnswer = (a: Answer): string => b64urlEncode(packAnswerBytes(a));

export const tokenHex = (o: Offer): string =>
  Array.from(o.sessionToken, (b) => b.toString(16).padStart(2, "0")).join("");

/** `u32::from_be_bytes(SHA256(offer_fp || answer_fp)[0..4]) % 10_000`. */
export async function sasCode(offerFp: Uint8Array, answerFp: Uint8Array): Promise<number> {
  const both = new Uint8Array(64);
  both.set(offerFp, 0);
  both.set(answerFp, 32);
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", both));
  return new DataView(digest.buffer).getUint32(0, false) % 10_000;
}

export const formatSas = (code: number): string => String(code).padStart(4, "0");
