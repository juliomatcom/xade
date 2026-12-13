//! Minimal WebRTC DataChannel SDPs synthesized from the compact payloads. The browser side
//! mirrors this byte for byte (shared golden fixtures).

use std::fmt::Write;
use std::net::Ipv4Addr;

use crate::payload::{AnswerPayload, OfferPayload};
use crate::RemoteError;

fn fingerprint_line(fp: &[u8; 32]) -> String {
    let mut s = String::from("a=fingerprint:sha-256 ");
    for (i, b) in fp.iter().enumerate() {
        if i > 0 {
            s.push(':');
        }
        let _ = write!(s, "{b:02X}");
    }
    s
}

/// A server-reflexive candidate: the public address and the local one it maps.
struct Srflx {
    addr: (Ipv4Addr, u16),
    base: (Ipv4Addr, u16),
}

fn build(
    setup: &str,
    ufrag: &str,
    pwd: &str,
    fp: &[u8; 32],
    candidates: &[(Ipv4Addr, u16)],
    srflx: Option<Srflx>,
) -> String {
    let mut lines = vec![
        "v=0".to_string(),
        "o=- 0 0 IN IP4 0.0.0.0".to_string(),
        "s=-".to_string(),
        "t=0 0".to_string(),
        "a=group:BUNDLE 0".to_string(),
        "m=application 9 UDP/DTLS/SCTP webrtc-datachannel".to_string(),
        "c=IN IP4 0.0.0.0".to_string(),
        format!("a=ice-ufrag:{ufrag}"),
        format!("a=ice-pwd:{pwd}"),
        fingerprint_line(fp),
        format!("a=setup:{setup}"),
        "a=mid:0".to_string(),
        "a=sctp-port:5000".to_string(),
        "a=max-message-size:262144".to_string(),
    ];
    for (i, (ip, port)) in candidates.iter().enumerate() {
        let prio = 2_130_706_431u32 - i as u32;
        lines.push(format!(
            "a=candidate:{} 1 udp {prio} {ip} {port} typ host",
            i + 1
        ));
    }
    if let Some(Srflx { addr, base }) = srflx {
        lines.push(format!(
            "a=candidate:{} 1 udp 1694498815 {} {} typ srflx raddr {} rport {}",
            candidates.len() + 1,
            addr.0,
            addr.1,
            base.0,
            base.1
        ));
    }
    let mut out = lines.join("\r\n");
    out.push_str("\r\n");
    out
}

pub fn offer_to_sdp(o: &OfferPayload) -> String {
    let cands: Vec<_> = o.lan_ips.iter().map(|ip| (*ip, o.udp_port)).collect();
    build(
        "actpass",
        &String::from_utf8_lossy(&o.ufrag),
        &String::from_utf8_lossy(&o.pwd),
        &o.fingerprint,
        &cands,
        o.srflx.map(|addr| Srflx {
            addr,
            base: (o.lan_ips[0], o.udp_port),
        }),
    )
}

pub fn answer_to_sdp(a: &AnswerPayload) -> String {
    build(
        "active",
        &a.ufrag,
        &a.pwd,
        &a.fingerprint,
        &a.candidates,
        None,
    )
}

/// The SHA-256 DTLS fingerprint named by an SDP's `a=fingerprint` line.
pub fn parse_sdp_fingerprint(sdp: &str) -> Result<[u8; 32], RemoteError> {
    const PREFIX: &str = "a=fingerprint:sha-256 ";
    let line = sdp
        .lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix(PREFIX))
        .ok_or(RemoteError::Sdp("no sha-256 fingerprint"))?;
    let mut out = [0u8; 32];
    let mut parts = line.trim().split(':');
    for slot in out.iter_mut() {
        let p = parts.next().ok_or(RemoteError::Sdp("short fingerprint"))?;
        if p.len() != 2 {
            return Err(RemoteError::Sdp("bad fingerprint byte"));
        }
        *slot = u8::from_str_radix(p, 16).map_err(|_| RemoteError::Sdp("bad fingerprint byte"))?;
    }
    if parts.next().is_some() {
        return Err(RemoteError::Sdp("long fingerprint"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::fixtures::*;

    #[test]
    fn offer_sdp_matches_golden_and_shape() {
        let o = sample_offer();
        let sdp = offer_to_sdp(&o);
        assert_eq!(golden("offer.sdp", sdp.as_bytes()), sdp.as_bytes());
        assert!(sdp.contains("a=setup:actpass\r\n"));
        assert!(sdp.contains("m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n"));
        assert!(sdp.contains("a=sctp-port:5000\r\n"));
        assert!(sdp.contains("a=max-message-size:262144\r\n"));
        assert!(sdp.contains("a=mid:0\r\n"));
        assert_eq!(sdp.matches("typ host").count(), 2);
        assert!(sdp.contains(
            "a=candidate:3 1 udp 1694498815 203.0.113.42 51234 typ srflx raddr 192.168.1.23 rport 50000\r\n"
        ));
        let no_srflx = OfferPayload {
            srflx: None,
            ..o.clone()
        };
        assert!(!offer_to_sdp(&no_srflx).contains("typ srflx"));
        assert!(sdp.contains(" 192.168.1.23 50000 typ host"));
        assert!(sdp.contains(" 10.0.0.5 50000 typ host"));
        assert!(sdp.contains("a=ice-ufrag:aB3x\r\n"));
        assert_eq!(parse_sdp_fingerprint(&sdp).unwrap(), o.fingerprint);
    }

    #[test]
    fn answer_sdp_matches_golden_and_shape() {
        let a = sample_answer();
        let sdp = answer_to_sdp(&a);
        assert_eq!(golden("answer.sdp", sdp.as_bytes()), sdp.as_bytes());
        assert!(sdp.contains("a=setup:active\r\n"));
        assert!(sdp.contains(" 192.168.1.77 40001 typ host"));
        assert_eq!(parse_sdp_fingerprint(&sdp).unwrap(), a.fingerprint);
        let none = AnswerPayload {
            candidates: vec![],
            ..a
        };
        assert!(!answer_to_sdp(&none).contains("a=candidate"));
    }

    #[test]
    fn fingerprint_is_uppercase_colon_hex() {
        let sdp = offer_to_sdp(&sample_offer());
        assert!(sdp.contains("a=fingerprint:sha-256 00:01:02:03:"));
        assert!(sdp.contains(":1E:1F\r\n"));
    }

    #[test]
    fn parse_fingerprint_rejects_garbage() {
        assert!(parse_sdp_fingerprint("v=0\r\n").is_err());
        assert!(parse_sdp_fingerprint("a=fingerprint:sha-256 00:11\r\n").is_err());
        let long = format!("a=fingerprint:sha-256 {}:00\r\n", vec!["00"; 32].join(":"));
        assert!(parse_sdp_fingerprint(&long).is_err());
        let bad = format!("a=fingerprint:sha-256 {}\r\n", vec!["zz"; 32].join(":"));
        assert!(parse_sdp_fingerprint(&bad).is_err());
    }

    #[test]
    fn site_fixtures_stay_in_sync() {
        assert_eq!(
            include_bytes!("../fixtures/offer.bin").as_slice(),
            include_bytes!("../../../site/src/web/fixtures/offer.bin").as_slice()
        );
        assert_eq!(
            include_bytes!("../fixtures/offer.sdp").as_slice(),
            include_bytes!("../../../site/src/web/fixtures/offer.sdp").as_slice()
        );
        assert_eq!(
            include_bytes!("../fixtures/answer.bin").as_slice(),
            include_bytes!("../../../site/src/web/fixtures/answer.bin").as_slice()
        );
        assert_eq!(
            include_bytes!("../fixtures/answer.sdp").as_slice(),
            include_bytes!("../../../site/src/web/fixtures/answer.sdp").as_slice()
        );
    }
}
