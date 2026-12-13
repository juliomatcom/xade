// The browser end of the pairing: answers the desktop's offer over a negotiated DataChannel and
// speaks the chunked JSON protocol on it. The only outside call is one STUN lookup of this
// device's public address; no session data goes through any server.

import { formatSas, packAnswer, sasCode, tokenHex } from "./codec.ts";
import type { Offer } from "./codec.ts";
import { Chunker, Reassembler } from "./chunk.ts";
import { offerToSdp, parseAnswerSdp } from "./sdp.ts";
import type { ClientMsg, HostMsg } from "./types.ts";

const GATHER_CAP_MS = 1500;
const BUFFER_HIGH = 1 << 20;
/// How long the desktop has to answer before the pairing is given up.
const OPEN_TIMEOUT_MS = 5 * 60 * 1000;
/// The desktop pings every 10 s; this long without any traffic means the link is dead.
export const LIVENESS_MS = 25_000;

export interface Prepared {
  pc: RTCPeerConnection;
  dc: RTCDataChannel;
  packedAnswer: string;
  pairUrl: string;
  /// The 4 digits both screens must show.
  sas: string;
}

function iceGathered(pc: RTCPeerConnection): Promise<void> {
  return new Promise((resolve) => {
    if (pc.iceGatheringState === "complete") return resolve();
    const done = () => {
      clearTimeout(timer);
      pc.removeEventListener("icegatheringstatechange", onChange);
      resolve();
    };
    const onChange = () => {
      if (pc.iceGatheringState === "complete") done();
    };
    const timer = setTimeout(done, GATHER_CAP_MS);
    pc.addEventListener("icegatheringstatechange", onChange);
  });
}

/** Builds the connection and the answer to hand to the desktop. */
export async function prepare(offer: Offer): Promise<Prepared> {
  const pc = new RTCPeerConnection({ iceServers: [{ urls: "stun:stun.cloudflare.com:3478" }] });
  // Negotiated on both sides (the host never announces it), and made before the answer so the
  // SDP carries the application section either way.
  const dc = pc.createDataChannel("xade-v1", { negotiated: true, id: 0 });
  dc.binaryType = "arraybuffer";
  await pc.setRemoteDescription({ type: "offer", sdp: offerToSdp(offer) });
  await pc.setLocalDescription(await pc.createAnswer());
  await iceGathered(pc);
  const sdp = pc.localDescription?.sdp;
  if (!sdp) throw new Error("no local description");
  const answer = parseAnswerSdp(sdp);
  const packedAnswer = packAnswer(answer);
  const sas = formatSas(await sasCode(offer.fingerprint, answer.fingerprint));
  const pairUrl = `http://${offer.lanIps[0]}:${offer.httpPort}/pair?t=${tokenHex(offer)}&ans=${packedAnswer}`;
  return { pc, dc, packedAnswer, pairUrl, sas };
}

export interface LinkHandlers {
  onOpen(): void;
  onMessage(msg: HostMsg): void;
  onClose(): void;
}

/** The protocol over the open channel: chunk out, reassemble in. */
export class Link {
  private readonly chunker = new Chunker();
  private readonly reasm = new Reassembler();
  /// The page was told the link ended (at most once per life of the link).
  private closed = false;
  /// `close()` was called here: the only state that makes `send` refuse by itself.
  private manuallyClosed = false;
  private opened = false;
  private giveUp: ReturnType<typeof setTimeout> | undefined;
  private watchdog: ReturnType<typeof setTimeout> | undefined;
  private readonly p: Prepared;
  private readonly end: () => void;

  /** Re-arms the liveness timer: silence for `LIVENESS_MS` ends the link. */
  private alive(): void {
    clearTimeout(this.watchdog);
    this.watchdog = setTimeout(() => {
      this.end();
      this.close();
    }, LIVENESS_MS);
  }

  constructor(p: Prepared, h: LinkHandlers) {
    this.p = p;
    const end = () => {
      clearTimeout(this.watchdog);
      if (this.closed) return;
      this.closed = true;
      h.onClose();
    };
    this.end = end;
    p.dc.onopen = () => {
      if (this.manuallyClosed) return;
      this.opened = true;
      this.closed = false;
      clearTimeout(this.giveUp);
      this.alive();
      h.onOpen();
    };
    // Until the channel has opened, a failure is not final: pasting the answer by hand can take
    // longer than the browser's ICE checks last, and they resume once the desktop answers.
    p.dc.onclose = () => this.opened && end();
    p.dc.onerror = () => this.opened && end();
    p.pc.onconnectionstatechange = () => {
      // "disconnected" can heal (a Wi-Fi blip); only a final state ends the session.
      const state = p.pc.connectionState;
      if (state === "closed" || (state === "failed" && this.opened)) end();
    };
    this.giveUp = setTimeout(() => this.opened || end(), OPEN_TIMEOUT_MS);
    p.dc.onmessage = (ev: MessageEvent) => {
      if (!(ev.data instanceof ArrayBuffer)) return;
      // Any traffic, even half a large frame, shows the link is alive.
      if (this.opened) this.alive();
      try {
        const frame = this.reasm.push(new Uint8Array(ev.data));
        if (!frame) return;
        const msg = JSON.parse(new TextDecoder().decode(frame)) as HostMsg;
        if (msg.type === "ping") return;
        if (msg.type === "disconnect") {
          // The desktop ended it on purpose: no waiting for the transport to notice.
          end();
          this.close();
          return;
        }
        h.onMessage(msg);
      } catch (e) {
        // A frame that does not parse is skipped, like an unknown field on the desktop.
        console.warn("remote rx error:", e);
      }
    };
    if (p.dc.readyState === "open") queueMicrotask(() => p.dc.onopen?.(new Event("open")));
  }

  send(msg: ClientMsg): void {
    // The channel itself is the truth: a flag set while it was still connecting must not mute it.
    if (this.manuallyClosed || this.p.dc.readyState !== "open") {
      console.warn("remote: message not sent, the channel is", this.manuallyClosed ? "closed" : this.p.dc.readyState);
      return;
    }
    for (const c of this.chunker.split(new TextEncoder().encode(JSON.stringify(msg)))) {
      this.p.dc.send(c as Uint8Array<ArrayBuffer>);
    }
    // Large sends queue in the browser; the next send waits behind them in order.
    if (this.p.dc.bufferedAmount > BUFFER_HIGH) console.debug("remote: send buffer is large");
  }

  close(): void {
    this.manuallyClosed = true;
    this.closed = true;
    clearTimeout(this.giveUp);
    clearTimeout(this.watchdog);
    this.p.dc.close();
    this.p.pc.close();
  }
}

