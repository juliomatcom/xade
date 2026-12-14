// The phone's half of the blind relay: the answer is sealed with a key only this page and the
// desktop can derive from the pairing (or reconnect) token, then posted to the worker named in the
// offer. The byte layout matches the Rust crate's remote channel code; the worker only sees ciphertext.

import { b64urlEncode } from "./codec.ts";

const SALT = new TextEncoder().encode("xade-mailbox-v1");
const NONCE_LEN = 12;
/// AAD suffix for the phone-to-desktop direction.
const TO_DESKTOP = 0x01;
const POST_TIMEOUT_MS = 8_000;

const enc = new TextEncoder();
const hex = (b: Uint8Array): string => Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");

/** The channel id (public) and the AES-256-GCM key (secret) both derived from `token`. */
export async function workerChannel(token: Uint8Array): Promise<{ id: string; key: CryptoKey }> {
  const ikm = await crypto.subtle.importKey("raw", token as Uint8Array<ArrayBuffer>, "HKDF", false, ["deriveBits"]);
  const derive = (info: string) =>
    crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: SALT, info: enc.encode(info) }, ikm, 256);
  const id = hex(new Uint8Array(await derive("channel")));
  const raw = await derive("key");
  const key = await crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["encrypt"]);
  return { id, key };
}

/** The wire body: base64url of nonce || AES-GCM(u64 BE `tsMs` || answer) with its tag. */
export async function sealAnswer(
  token: Uint8Array,
  answer: Uint8Array,
  tsMs: number,
  nonce: Uint8Array = crypto.getRandomValues(new Uint8Array(NONCE_LEN)),
): Promise<string> {
  const { id, key } = await workerChannel(token);
  const plain = new Uint8Array(8 + answer.length);
  new DataView(plain.buffer).setBigUint64(0, BigInt(tsMs), false);
  plain.set(answer, 8);
  const aad = new Uint8Array([...enc.encode(id), TO_DESKTOP]);
  const ct = new Uint8Array(
    await crypto.subtle.encrypt({ name: "AES-GCM", iv: nonce as Uint8Array<ArrayBuffer>, additionalData: aad }, key, plain),
  );
  const sealed = new Uint8Array(nonce.length + ct.length);
  sealed.set(nonce, 0);
  sealed.set(ct, nonce.length);
  return b64urlEncode(sealed);
}

/** The 16 token bytes of a reconnect token saved as 32 hex chars, or null when it is not one. */
export function tokenFromHex(text: string): Uint8Array | null {
  if (!/^[0-9a-f]{32}$/i.test(text)) return null;
  return Uint8Array.from(text.match(/../g) ?? [], (h) => parseInt(h, 16));
}

/** Posts the sealed answer to the worker at `base`; true only when it accepted it (202). Never throws. */
export async function postAnswer(base: string, token: Uint8Array, answer: Uint8Array): Promise<boolean> {
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), POST_TIMEOUT_MS);
  try {
    const { id } = await workerChannel(token);
    const body = await sealAnswer(token, answer, Date.now());
    // text/plain keeps this a CORS "simple request": no preflight.
    const res = await fetch(`${base.replace(/\/+$/, "")}/m/${id}`, {
      method: "POST",
      headers: { "Content-Type": "text/plain" },
      body,
      keepalive: true,
      signal: ctl.signal,
    });
    return res.status === 202;
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
  }
}
