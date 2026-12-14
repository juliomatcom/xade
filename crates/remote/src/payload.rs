//! Compact binary offer/answer payloads (URL-safe Base64, no padding). Big-endian integers.

use std::net::Ipv4Addr;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

use crate::RemoteError;

pub const VERSION: u8 = 0x01;
pub const QR_BASE_URL: &str = "https://xadecode.com/remote/#";

fn bad<T>(msg: &'static str) -> Result<T, RemoteError> {
    Err(RemoteError::Payload(msg))
}

/// Sequential reader that fails instead of panicking on truncation.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], RemoteError> {
        if self.0.len() < n {
            return bad("truncated");
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], RemoteError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, RemoteError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, RemoteError> {
        Ok(u16::from_be_bytes(self.array::<2>()?))
    }

    fn finish(self) -> Result<(), RemoteError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            bad("trailing bytes")
        }
    }
}

fn check_version(r: &mut Reader<'_>) -> Result<(), RemoteError> {
    if r.u8()? == VERSION {
        Ok(())
    } else {
        bad("unsupported version")
    }
}

fn is_alnum(b: &[u8]) -> bool {
    b.iter().all(u8::is_ascii_alphanumeric)
}

fn is_ice_text(b: &[u8]) -> bool {
    b.iter().all(u8::is_ascii_graphic)
}

/// What the desktop shows in its QR code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferPayload {
    pub fingerprint: [u8; 32],
    pub ufrag: [u8; 4],
    pub pwd: [u8; 22],
    pub session_token: [u8; 16],
    /// No longer used: the `/pair` listener is gone. Kept so older saved offers still parse;
    /// always 0 in offers made now.
    pub http_port: u16,
    pub udp_port: u16,
    /// 1..=3 private IPv4 addresses.
    pub lan_ips: Vec<Ipv4Addr>,
    /// The public address a STUN server saw the UDP socket from, if it could be learned. It
    /// lets the phone reach the computer across NATs once paired.
    pub srflx: Option<(Ipv4Addr, u16)>,
    /// The worker the phone posts its sealed answer to, when the desktop listens on one.
    pub worker: Option<String>,
}

/// Longest custom worker URL an offer carries; the default one costs a single byte.
const MAX_WORKER_URL: usize = 200;

impl OfferPayload {
    pub fn pack_bytes(&self) -> Result<Vec<u8>, RemoteError> {
        if !(1..=3).contains(&self.lan_ips.len()) {
            return bad("lan ip count");
        }
        if !is_alnum(&self.ufrag) || !is_alnum(&self.pwd) {
            return bad("ufrag/pwd must be alphanumeric");
        }
        let mut out = Vec::with_capacity(92);
        out.push(VERSION);
        out.extend_from_slice(&self.fingerprint);
        out.extend_from_slice(&self.ufrag);
        out.extend_from_slice(&self.pwd);
        out.extend_from_slice(&self.session_token);
        out.extend_from_slice(&self.http_port.to_be_bytes());
        out.extend_from_slice(&self.udp_port.to_be_bytes());
        out.push(self.lan_ips.len() as u8);
        for ip in &self.lan_ips {
            out.extend_from_slice(&ip.octets());
        }
        match self.srflx {
            None => out.push(0),
            Some((ip, port)) => {
                out.push(1);
                out.extend_from_slice(&ip.octets());
                out.extend_from_slice(&port.to_be_bytes());
            }
        }
        match self.worker.as_deref() {
            None => {}
            Some(crate::worker::DEFAULT_URL) => out.push(1),
            Some(url) => {
                if url.is_empty() || url.len() > MAX_WORKER_URL {
                    return bad("worker url length");
                }
                out.push(2);
                out.push(url.len() as u8);
                out.extend_from_slice(url.as_bytes());
            }
        }
        Ok(out)
    }

    pub fn unpack_bytes(bytes: &[u8]) -> Result<Self, RemoteError> {
        let mut r = Reader(bytes);
        check_version(&mut r)?;
        let fingerprint = r.array::<32>()?;
        let ufrag = r.array::<4>()?;
        let pwd = r.array::<22>()?;
        if !is_alnum(&ufrag) || !is_alnum(&pwd) {
            return bad("ufrag/pwd must be alphanumeric");
        }
        let session_token = r.array::<16>()?;
        let http_port = r.u16()?;
        let udp_port = r.u16()?;
        let count = usize::from(r.u8()?);
        if !(1..=3).contains(&count) {
            return bad("lan ip count");
        }
        let mut lan_ips = Vec::with_capacity(count);
        for _ in 0..count {
            lan_ips.push(Ipv4Addr::from(r.array::<4>()?));
        }
        // Offers made before STUN end here; read them as having no public address.
        let srflx = if r.0.is_empty() {
            None
        } else {
            match r.u8()? {
                0 => None,
                1 => Some((Ipv4Addr::from(r.array::<4>()?), r.u16()?)),
                _ => return bad("bad srflx flag"),
            }
        };
        // Offers from desktops without a worker end here.
        let worker = if r.0.is_empty() {
            None
        } else {
            match r.u8()? {
                1 => Some(crate::worker::DEFAULT_URL.to_string()),
                2 => {
                    let len = usize::from(r.u8()?);
                    if len == 0 || len > MAX_WORKER_URL {
                        return bad("worker url length");
                    }
                    let url = std::str::from_utf8(r.take(len)?)
                        .map_err(|_| RemoteError::Payload("worker url"))?;
                    Some(url.to_string())
                }
                _ => return bad("bad worker flag"),
            }
        };
        r.finish()?;
        Ok(Self {
            fingerprint,
            ufrag,
            pwd,
            session_token,
            http_port,
            udp_port,
            lan_ips,
            srflx,
            worker,
        })
    }

    pub fn pack(&self) -> Result<String, RemoteError> {
        Ok(URL_SAFE_NO_PAD.encode(self.pack_bytes()?))
    }

    pub fn unpack(s: &str) -> Result<Self, RemoteError> {
        let bytes = URL_SAFE_NO_PAD
            .decode(s.trim())
            .map_err(|_| RemoteError::Payload("bad base64"))?;
        Self::unpack_bytes(&bytes)
    }

    pub fn to_qr_url(&self) -> Result<String, RemoteError> {
        Ok(format!("{QR_BASE_URL}{}", self.pack()?))
    }

    /// The token as the 32 lowercase hex chars used for the worker channel and reconnects.
    pub fn token_hex(&self) -> String {
        self.session_token
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

/// What the browser sends back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerPayload {
    pub fingerprint: [u8; 32],
    /// 4..=32 printable ASCII chars.
    pub ufrag: String,
    /// 22..=64 printable ASCII chars.
    pub pwd: String,
    /// 0..=4 IPv4 host candidates (`0` when the browser hides its LAN IP behind mDNS).
    pub candidates: Vec<(Ipv4Addr, u16)>,
}

impl AnswerPayload {
    pub fn pack_bytes(&self) -> Result<Vec<u8>, RemoteError> {
        if !(4..=32).contains(&self.ufrag.len()) || !is_ice_text(self.ufrag.as_bytes()) {
            return bad("ufrag");
        }
        if !(22..=64).contains(&self.pwd.len()) || !is_ice_text(self.pwd.as_bytes()) {
            return bad("pwd");
        }
        if self.candidates.len() > 4 {
            return bad("candidate count");
        }
        let mut out = Vec::with_capacity(96);
        out.push(VERSION);
        out.extend_from_slice(&self.fingerprint);
        out.push(self.ufrag.len() as u8);
        out.extend_from_slice(self.ufrag.as_bytes());
        out.push(self.pwd.len() as u8);
        out.extend_from_slice(self.pwd.as_bytes());
        out.push(self.candidates.len() as u8);
        for (ip, port) in &self.candidates {
            out.extend_from_slice(&ip.octets());
            out.extend_from_slice(&port.to_be_bytes());
        }
        Ok(out)
    }

    pub fn unpack_bytes(bytes: &[u8]) -> Result<Self, RemoteError> {
        let mut r = Reader(bytes);
        check_version(&mut r)?;
        let fingerprint = r.array::<32>()?;
        let ufrag_len = usize::from(r.u8()?);
        if !(4..=32).contains(&ufrag_len) {
            return bad("ufrag length");
        }
        let ufrag = r.take(ufrag_len)?;
        if !is_ice_text(ufrag) {
            return bad("ufrag");
        }
        let ufrag = String::from_utf8_lossy(ufrag).into_owned();
        let pwd_len = usize::from(r.u8()?);
        if !(22..=64).contains(&pwd_len) {
            return bad("pwd length");
        }
        let pwd = r.take(pwd_len)?;
        if !is_ice_text(pwd) {
            return bad("pwd");
        }
        let pwd = String::from_utf8_lossy(pwd).into_owned();
        let count = usize::from(r.u8()?);
        if count > 4 {
            return bad("candidate count");
        }
        let mut candidates = Vec::with_capacity(count);
        for _ in 0..count {
            let ip = Ipv4Addr::from(r.array::<4>()?);
            candidates.push((ip, r.u16()?));
        }
        r.finish()?;
        Ok(Self {
            fingerprint,
            ufrag,
            pwd,
            candidates,
        })
    }

    pub fn pack(&self) -> Result<String, RemoteError> {
        Ok(URL_SAFE_NO_PAD.encode(self.pack_bytes()?))
    }

    pub fn unpack(s: &str) -> Result<Self, RemoteError> {
        let bytes = URL_SAFE_NO_PAD
            .decode(s.trim())
            .map_err(|_| RemoteError::Payload("bad base64"))?;
        Self::unpack_bytes(&bytes)
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub fn sample_offer() -> OfferPayload {
        let mut fingerprint = [0u8; 32];
        for (i, b) in fingerprint.iter_mut().enumerate() {
            *b = i as u8;
        }
        let mut token = [0u8; 16];
        for (i, b) in token.iter_mut().enumerate() {
            *b = 0xa0 + i as u8;
        }
        OfferPayload {
            fingerprint,
            ufrag: *b"aB3x",
            pwd: *b"0123456789abcdefghijKL",
            session_token: token,
            http_port: 49152,
            udp_port: 50000,
            lan_ips: vec![Ipv4Addr::new(192, 168, 1, 23), Ipv4Addr::new(10, 0, 0, 5)],
            srflx: Some((Ipv4Addr::new(203, 0, 113, 42), 51234)),
            worker: None,
        }
    }

    pub fn sample_answer() -> AnswerPayload {
        let mut fingerprint = [0u8; 32];
        for (i, b) in fingerprint.iter_mut().enumerate() {
            *b = 0xff - i as u8;
        }
        AnswerPayload {
            fingerprint,
            ufrag: "wxyz".into(),
            pwd: "ABCDEFGHIJKLMNOPQRSTuv+/".into(),
            candidates: vec![(Ipv4Addr::new(192, 168, 1, 77), 40001)],
        }
    }

    /// Reads a golden fixture; with `XADE_UPDATE_FIXTURES=1` writes it first.
    pub fn golden(name: &str, actual: &[u8]) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(name);
        if std::env::var_os("XADE_UPDATE_FIXTURES").is_some() {
            std::fs::write(&path, actual).unwrap();
        }
        std::fs::read(&path).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    #[test]
    fn offer_round_trips_and_matches_golden() {
        let o = sample_offer();
        let bytes = o.pack_bytes().unwrap();
        assert_eq!(bytes.len(), 80 + 4 * 2 + 1 + 6);
        assert_eq!(golden("offer.bin", &bytes), bytes);
        assert_eq!(OfferPayload::unpack_bytes(&bytes).unwrap(), o);
        assert_eq!(OfferPayload::unpack(&o.pack().unwrap()).unwrap(), o);
        let url = o.to_qr_url().unwrap();
        assert!(url.starts_with("https://xadecode.com/remote/#"));
        assert!(!url.contains('='));
        assert_eq!(o.token_hex().len(), 32);
        assert!(o.token_hex().starts_with("a0a1a2"));
    }

    #[test]
    fn answer_round_trips_and_matches_golden() {
        let a = sample_answer();
        let bytes = a.pack_bytes().unwrap();
        assert_eq!(golden("answer.bin", &bytes), bytes);
        assert_eq!(AnswerPayload::unpack_bytes(&bytes).unwrap(), a);
        assert_eq!(AnswerPayload::unpack(&a.pack().unwrap()).unwrap(), a);
        let none = AnswerPayload {
            candidates: vec![],
            ..a
        };
        assert_eq!(AnswerPayload::unpack(&none.pack().unwrap()).unwrap(), none);
    }

    #[test]
    fn offer_rejects_malformed() {
        let good = sample_offer().pack_bytes().unwrap();
        // An offer cut right after the addresses is the pre-STUN format: valid, no public address.
        let legacy = 80 + 4 * 2;
        for n in (0..good.len()).filter(|n| *n != legacy) {
            assert!(OfferPayload::unpack_bytes(&good[..n]).is_err(), "len {n}");
        }
        let old = OfferPayload::unpack_bytes(&good[..legacy]).unwrap();
        assert_eq!(old.srflx, None);
        assert_eq!(old.lan_ips, sample_offer().lan_ips);
        let mut v = good.clone();
        v[legacy] = 2; // srflx flag
        assert!(OfferPayload::unpack_bytes(&v).is_err());
        let none = OfferPayload {
            srflx: None,
            ..sample_offer()
        };
        let bytes = none.pack_bytes().unwrap();
        assert_eq!(bytes.len(), legacy + 1);
        assert_eq!(OfferPayload::unpack_bytes(&bytes).unwrap(), none);
        let mut v = good.clone();
        v[0] = 2;
        assert!(OfferPayload::unpack_bytes(&v).is_err());
        let mut v = good.clone();
        v.push(0);
        assert!(OfferPayload::unpack_bytes(&v).is_err());
        let mut v = good.clone();
        v[33] = b'!'; // ufrag
        assert!(OfferPayload::unpack_bytes(&v).is_err());
        let mut v = good.clone();
        v[79] = 0; // ip count
        assert!(OfferPayload::unpack_bytes(&v).is_err());
        v[79] = 4;
        assert!(OfferPayload::unpack_bytes(&v).is_err());
        assert!(OfferPayload::unpack("not base64!!").is_err());
        assert!(OfferPayload::unpack(&"A".repeat(4000)).is_err());
        let mut o = sample_offer();
        o.lan_ips.clear();
        assert!(o.pack().is_err());
    }

    #[test]
    fn offer_carries_the_worker() {
        let base = sample_offer().pack_bytes().unwrap().len();
        let default = OfferPayload {
            worker: Some(crate::worker::DEFAULT_URL.into()),
            ..sample_offer()
        };
        let bytes = default.pack_bytes().unwrap();
        assert_eq!(bytes.len(), base + 1);
        assert_eq!(OfferPayload::unpack_bytes(&bytes).unwrap(), default);
        let custom = OfferPayload {
            worker: Some("http://127.0.0.1:8787".into()),
            ..sample_offer()
        };
        let bytes = custom.pack_bytes().unwrap();
        assert_eq!(bytes.len(), base + 2 + 21);
        assert_eq!(OfferPayload::unpack_bytes(&bytes).unwrap(), custom);
        for n in base + 1..bytes.len() {
            assert!(OfferPayload::unpack_bytes(&bytes[..n]).is_err(), "len {n}");
        }
        let mut v = bytes.clone();
        v[base] = 3;
        assert!(OfferPayload::unpack_bytes(&v).is_err());
        let too_long = OfferPayload {
            worker: Some(format!("https://{}", "a".repeat(200))),
            ..sample_offer()
        };
        assert!(too_long.pack_bytes().is_err());
    }

    #[test]
    fn answer_rejects_malformed() {
        let good = sample_answer().pack_bytes().unwrap();
        for n in 0..good.len() {
            assert!(AnswerPayload::unpack_bytes(&good[..n]).is_err(), "len {n}");
        }
        let mut v = good.clone();
        v[0] = 9;
        assert!(AnswerPayload::unpack_bytes(&v).is_err());
        let mut v = good.clone();
        v.push(1);
        assert!(AnswerPayload::unpack_bytes(&v).is_err());
        let mut v = good.clone();
        v[33] = 3; // ufrag_len too short
        assert!(AnswerPayload::unpack_bytes(&v).is_err());
        v[33] = 33;
        assert!(AnswerPayload::unpack_bytes(&v).is_err());
        let mut v = good.clone();
        v[34] = 0x80; // non-ASCII
        assert!(AnswerPayload::unpack_bytes(&v).is_err());
        let mut v = good;
        let cc = v.len() - 7;
        v[cc] = 5; // candidate count > 4
        assert!(AnswerPayload::unpack_bytes(&v).is_err());

        let mut a = sample_answer();
        a.ufrag = "abc".into();
        assert!(a.pack().is_err());
        let mut a = sample_answer();
        a.pwd = "short".into();
        assert!(a.pack().is_err());
        let mut a = sample_answer();
        a.candidates = vec![(Ipv4Addr::LOCALHOST, 1); 5];
        assert!(a.pack().is_err());
    }
}
