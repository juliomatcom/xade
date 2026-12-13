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
  private closed = false;
  private readonly p: Prepared;

  constructor(p: Prepared, h: LinkHandlers) {
    this.p = p;
    let opened = false;
    const close = () => {
      if (this.closed) return;
      this.closed = true;
      h.onClose();
    };
    p.dc.onopen = () => {
      if (this.closed) return;
      opened = true;
      clearTimeout(giveUp);
      h.onOpen();
    };
    // Until the channel has opened, a failure is not final: pasting the answer by hand can take
    // longer than the browser's ICE checks last, and they resume once the desktop answers.
    p.dc.onclose = () => opened && close();
    p.dc.onerror = () => opened && close();
    p.pc.onconnectionstatechange = () => {
      // "disconnected" can heal (a Wi-Fi blip); only a final state ends the session.
      if (["failed", "closed"].includes(p.pc.connectionState) && (opened || p.pc.connectionState === "closed")) close();
    };
    const giveUp = setTimeout(() => opened || close(), OPEN_TIMEOUT_MS);
    p.dc.onmessage = (ev: MessageEvent) => {
      if (!(ev.data instanceof ArrayBuffer)) return;
      try {
        const frame = this.reasm.push(new Uint8Array(ev.data));
        if (frame) h.onMessage(JSON.parse(new TextDecoder().decode(frame)) as HostMsg);
      } catch (e) {
        // A frame that does not parse is skipped, like an unknown field on the desktop.
        console.warn("remote rx error:", e);
      }
    };
    if (p.dc.readyState === "open") queueMicrotask(() => p.dc.onopen?.(new Event("open")));
  }

  send(msg: ClientMsg): void {
    if (this.closed || this.p.dc.readyState !== "open") {
      console.warn("remote: message not sent, the channel is", this.closed ? "closed" : this.p.dc.readyState);
      return;
    }
    for (const c of this.chunker.split(new TextEncoder().encode(JSON.stringify(msg)))) {
      this.p.dc.send(c as Uint8Array<ArrayBuffer>);
    }
    // Large sends queue in the browser; the next send waits behind them in order.
    if (this.p.dc.bufferedAmount > BUFFER_HIGH) console.debug("remote: send buffer is large");
  }

  close(): void {
    this.closed = true;
    this.p.dc.close();
    this.p.pc.close();
  }
}

