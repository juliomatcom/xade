// The minimal DataChannel SDPs of crates/remote/src/sdp.rs, byte for byte, and the reading of
// the browser's own answer into the compact answer payload.

import type { Answer, Candidate, Offer } from "./codec.ts";

const hexFingerprint = (fp: Uint8Array): string =>
  Array.from(fp, (b) => b.toString(16).toUpperCase().padStart(2, "0")).join(":");

function build(setup: string, ufrag: string, pwd: string, fp: Uint8Array, candidates: Candidate[]): string {
  const lines = [
    "v=0",
    "o=- 0 0 IN IP4 0.0.0.0",
    "s=-",
    "t=0 0",
    "a=group:BUNDLE 0",
    "m=application 9 UDP/DTLS/SCTP webrtc-datachannel",
    "c=IN IP4 0.0.0.0",
    `a=ice-ufrag:${ufrag}`,
    `a=ice-pwd:${pwd}`,
    `a=fingerprint:sha-256 ${hexFingerprint(fp)}`,
    `a=setup:${setup}`,
    "a=mid:0",
    "a=sctp-port:5000",
    "a=max-message-size:262144",
  ];
  candidates.forEach((c, i) => {
    lines.push(`a=candidate:${i + 1} 1 udp ${2_130_706_431 - i} ${c.ip} ${c.port} typ host`);
  });
  return lines.join("\r\n") + "\r\n";
}

export function offerToSdp(o: Offer): string {
  return build(
    "actpass",
    o.ufrag,
    o.pwd,
    o.fingerprint,
    o.lanIps.map((ip) => ({ ip, port: o.udpPort })),
  );
}

export const answerToSdp = (a: Answer): string => build("active", a.ufrag, a.pwd, a.fingerprint, a.candidates);

export class SdpError extends Error {}

const IPV4 = /^(\d{1,3})(\.\d{1,3}){3}$/;

/** What the browser's answer says, as the compact payload: SHA-256 fingerprint, ICE credentials
 * and up to four IPv4 host candidates (mDNS `.local` and IPv6 candidates are left out). */
export function parseAnswerSdp(sdp: string): Answer {
  const lines = sdp.split(/\r?\n/).map((l) => l.trim());
  const value = (prefix: string): string | undefined =>
    lines.find((l) => l.startsWith(prefix))?.slice(prefix.length).trim();
  const fp = value("a=fingerprint:sha-256 ");
  if (!fp) throw new SdpError("no sha-256 fingerprint");
  const parts = fp.split(":");
  if (parts.length !== 32 || parts.some((p) => !/^[0-9A-Fa-f]{2}$/.test(p))) {
    throw new SdpError("bad fingerprint");
  }
  // The host is the DTLS server, so a browser that answers passive could never connect.
  if (value("a=setup:") !== "active") throw new SdpError("answer is not a DTLS client");
  const ufrag = value("a=ice-ufrag:");
  const pwd = value("a=ice-pwd:");
  if (!ufrag || !pwd) throw new SdpError("no ice credentials");
  const candidates: Candidate[] = [];
  for (const l of lines) {
    if (!l.startsWith("a=candidate:")) continue;
    // foundation component protocol priority address port typ type ...
    const f = l.slice("a=candidate:".length).split(/\s+/);
    if (f.length < 8 || f[2].toLowerCase() !== "udp" || f[6] !== "typ" || f[7] !== "host") continue;
    const [ip, port] = [f[4], Number(f[5])];
    if (!IPV4.test(ip) || ip.split(".").some((n) => Number(n) > 255)) continue;
    if (!Number.isInteger(port) || port < 1 || port > 65535) continue;
    if (candidates.some((c) => c.ip === ip && c.port === port)) continue;
    candidates.push({ ip, port });
  }
  return {
    fingerprint: Uint8Array.from(parts, (p) => parseInt(p, 16)),
    ufrag,
    pwd,
    candidates: candidates.slice(0, 4),
  };
}
