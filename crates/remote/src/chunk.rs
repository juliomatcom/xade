//! 16 KiB chunking for DataChannel messages: `msg_id u32 | chunk_index u16 | chunk_count u16 |
//! flags u8 | payload`, big-endian.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::RemoteError;

/// Largest DataChannel message we send, header included: 16 KiB is what every browser takes.
pub const MAX_MESSAGE: usize = 16_384;
pub const HEADER_LEN: usize = 9;
/// Payload of one sent chunk, so a whole message stays within [`MAX_MESSAGE`].
pub const MAX_CHUNK_PAYLOAD: usize = MAX_MESSAGE - HEADER_LEN;
/// Payload accepted from a peer: older peers filled the payload to 16 KiB before the header.
const MAX_RECV_PAYLOAD: usize = MAX_MESSAGE;
pub const MAX_FRAME_SIZE: usize = 4 * 1024 * 1024;
pub const STALE_AFTER: Duration = Duration::from_secs(30);
/// Incomplete frames held at once; bounds memory to `MAX_IN_FLIGHT * MAX_FRAME_SIZE`.
const MAX_IN_FLIGHT: usize = 8;
const MAX_CHUNKS: usize = MAX_FRAME_SIZE.div_ceil(MAX_CHUNK_PAYLOAD);

fn bad<T>(msg: &'static str) -> Result<T, RemoteError> {
    Err(RemoteError::Chunk(msg))
}

/// Splits outgoing messages; `msg_id` is monotonic per sender.
#[derive(Debug, Default)]
pub struct Chunker {
    next_id: u32,
}

impl Chunker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn split(&mut self, data: &[u8]) -> Result<Vec<Vec<u8>>, RemoteError> {
        if data.len() > MAX_FRAME_SIZE {
            return bad("frame too large");
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let pieces: Vec<&[u8]> = if data.is_empty() {
            vec![data]
        } else {
            data.chunks(MAX_CHUNK_PAYLOAD).collect()
        };
        let count = pieces.len() as u16;
        Ok(pieces
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                let mut c = Vec::with_capacity(HEADER_LEN + p.len());
                c.extend_from_slice(&id.to_be_bytes());
                c.extend_from_slice(&(i as u16).to_be_bytes());
                c.extend_from_slice(&count.to_be_bytes());
                c.push(0);
                c.extend_from_slice(p);
                c
            })
            .collect())
    }
}

struct Partial {
    count: usize,
    parts: Vec<Option<Vec<u8>>>,
    received: usize,
    bytes: usize,
    /// When the last chunk arrived: a slow link is fine, a stalled one is dropped.
    started: Instant,
}

/// Reassembles incoming chunks, possibly interleaved across messages.
#[derive(Default)]
pub struct Reassembler {
    partials: HashMap<u32, Partial>,
}

impl Reassembler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pending(&self) -> usize {
        self.partials.len()
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<Option<Vec<u8>>, RemoteError> {
        self.push_at(chunk, Instant::now())
    }

    /// Like [`push`](Self::push) with an explicit clock, for stale-frame tests.
    pub fn push_at(&mut self, chunk: &[u8], now: Instant) -> Result<Option<Vec<u8>>, RemoteError> {
        self.partials
            .retain(|_, p| now.saturating_duration_since(p.started) < STALE_AFTER);
        if chunk.len() < HEADER_LEN {
            return bad("short header");
        }
        let id = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let index = usize::from(u16::from_be_bytes([chunk[4], chunk[5]]));
        let count = usize::from(u16::from_be_bytes([chunk[6], chunk[7]]));
        let flags = chunk[8];
        let payload = &chunk[HEADER_LEN..];
        if flags != 0 {
            return bad("unknown flags");
        }
        if count == 0 || count > MAX_CHUNKS {
            return bad("bad chunk count");
        }
        if index >= count {
            return bad("chunk index out of bounds");
        }
        if payload.len() > MAX_RECV_PAYLOAD {
            return bad("chunk too large");
        }
        if !self.partials.contains_key(&id) && self.partials.len() >= MAX_IN_FLIGHT {
            return bad("too many incomplete frames");
        }
        let p = self.partials.entry(id).or_insert_with(|| Partial {
            count,
            parts: vec![None; count],
            received: 0,
            bytes: 0,
            started: now,
        });
        p.started = now;
        let result = Self::insert(p, index, count, payload);
        match result {
            Ok(true) => {
                let done = self.partials.remove(&id);
                Ok(done.map(|p| p.parts.into_iter().flatten().flatten().collect()))
            }
            Ok(false) => Ok(None),
            Err(e) => {
                self.partials.remove(&id);
                Err(e)
            }
        }
    }

    fn insert(
        p: &mut Partial,
        index: usize,
        count: usize,
        payload: &[u8],
    ) -> Result<bool, RemoteError> {
        if p.count != count {
            return bad("chunk count mismatch");
        }
        if p.parts[index].is_some() {
            return bad("duplicate chunk");
        }
        p.bytes += payload.len();
        if p.bytes > MAX_FRAME_SIZE {
            return bad("frame too large");
        }
        p.parts[index] = Some(payload.to_vec());
        p.received += 1;
        Ok(p.received == p.count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i % 251) as u8).collect()
    }

    fn round_trip(n: usize, expect_chunks: usize) {
        let mut c = Chunker::new();
        let d = data(n);
        let chunks = c.split(&d).unwrap();
        assert_eq!(chunks.len(), expect_chunks);
        let mut r = Reassembler::new();
        let mut out = None;
        for ch in &chunks {
            assert!(ch.len() <= MAX_MESSAGE);
            out = r.push(ch).unwrap();
        }
        assert_eq!(out.unwrap(), d);
        assert_eq!(r.pending(), 0);
    }

    #[test]
    fn sizes() {
        round_trip(0, 1);
        round_trip(1, 1);
        round_trip(MAX_CHUNK_PAYLOAD, 1);
        round_trip(MAX_CHUNK_PAYLOAD + 1, 2);
        round_trip(100 * 1024, 7);
        round_trip(MAX_FRAME_SIZE, 257);
    }

    #[test]
    fn single_chunk_has_nine_byte_overhead_and_header_layout() {
        let mut c = Chunker::new();
        let ch = c.split(b"hi").unwrap();
        assert_eq!(ch[0], [0, 0, 0, 0, 0, 0, 0, 1, 0, b'h', b'i']);
        let ch = c.split(b"x").unwrap();
        assert_eq!(&ch[0][..4], &[0, 0, 0, 1]);
    }

    #[test]
    fn oversize_input_rejected() {
        assert!(Chunker::new().split(&vec![0; MAX_FRAME_SIZE + 1]).is_err());
    }

    #[test]
    fn interleaved_and_out_of_order() {
        let mut c = Chunker::new();
        let (a, b) = (data(40_000), data(50_000));
        let ca = c.split(&a).unwrap();
        let cb = c.split(&b).unwrap();
        let mut r = Reassembler::new();
        let mut done = Vec::new();
        let order = [&cb[2], &ca[0], &cb[0], &ca[2], &cb[3], &ca[1], &cb[1]];
        for ch in order {
            if let Some(f) = r.push(ch).unwrap() {
                done.push(f);
            }
        }
        assert_eq!(done, vec![a, b]);
    }

    #[test]
    fn sent_messages_fit_16_kib_and_a_legacy_full_chunk_is_still_read() {
        let mut c = Chunker::new();
        let chunks = c.split(&data(100 * 1024)).unwrap();
        assert!(chunks.iter().all(|ch| ch.len() <= MAX_MESSAGE));
        assert_eq!(chunks[0].len(), MAX_MESSAGE);
        let mut legacy = vec![0, 0, 0, 9, 0, 0, 0, 1, 0];
        legacy.extend(vec![7; MAX_MESSAGE]);
        assert_eq!(
            Reassembler::new().push(&legacy).unwrap(),
            Some(vec![7; MAX_MESSAGE])
        );
    }

    #[test]
    fn a_slow_but_progressing_frame_is_not_stale() {
        let chunks = Chunker::new().split(&data(3 * MAX_CHUNK_PAYLOAD)).unwrap();
        let mut r = Reassembler::new();
        let t0 = Instant::now();
        assert!(r.push_at(&chunks[0], t0).unwrap().is_none());
        assert!(r
            .push_at(&chunks[1], t0 + Duration::from_secs(20))
            .unwrap()
            .is_none());
        let done = r.push_at(&chunks[2], t0 + Duration::from_secs(40)).unwrap();
        assert_eq!(done.map(|d| d.len()), Some(3 * MAX_CHUNK_PAYLOAD));
    }

    #[test]
    fn rejects_corrupt_chunks() {
        let mut r = Reassembler::new();
        assert!(r.push(&[0; 8]).is_err());
        let hdr = |id: u32, idx: u16, cnt: u16, flags: u8| {
            let mut v = id.to_be_bytes().to_vec();
            v.extend_from_slice(&idx.to_be_bytes());
            v.extend_from_slice(&cnt.to_be_bytes());
            v.push(flags);
            v
        };
        assert!(r.push(&hdr(1, 0, 0, 0)).is_err());
        assert!(r.push(&hdr(1, 2, 2, 0)).is_err());
        assert!(r.push(&hdr(1, 0, 1, 1)).is_err());
        assert!(r.push(&hdr(1, 0, 258, 0)).is_err());
        let mut big = hdr(1, 0, 1, 0);
        big.extend(vec![0; MAX_RECV_PAYLOAD + 1]);
        assert!(r.push(&big).is_err());
        // duplicate
        let mut a = hdr(2, 0, 2, 0);
        a.push(1);
        assert!(r.push(&a).unwrap().is_none());
        assert!(r.push(&a).is_err());
        assert_eq!(r.pending(), 0);
        // mismatched count
        assert!(r.push(&a).unwrap().is_none());
        let mut m = hdr(2, 1, 3, 0);
        m.push(1);
        assert!(r.push(&m).is_err());
        assert_eq!(r.pending(), 0);
    }

    #[test]
    fn caps_in_flight_frames() {
        let mut r = Reassembler::new();
        for id in 0..MAX_IN_FLIGHT as u32 {
            let mut v = id.to_be_bytes().to_vec();
            v.extend_from_slice(&[0, 0, 0, 2, 0]);
            assert!(r.push(&v).unwrap().is_none());
        }
        let mut v = 99u32.to_be_bytes().to_vec();
        v.extend_from_slice(&[0, 0, 0, 2, 0]);
        assert!(r.push(&v).is_err());
    }

    #[test]
    fn stale_frames_are_evicted() {
        let mut c = Chunker::new();
        let ch = c.split(&data(40_000)).unwrap();
        let mut r = Reassembler::new();
        let t0 = Instant::now();
        assert!(r.push_at(&ch[0], t0).unwrap().is_none());
        assert_eq!(r.pending(), 1);
        let t1 = t0 + STALE_AFTER + Duration::from_secs(1);
        // The rest of the old frame arrives late: it restarts as a new incomplete frame.
        assert!(r.push_at(&ch[1], t1).unwrap().is_none());
        assert!(r.push_at(&ch[2], t1).unwrap().is_none());
        assert_eq!(r.pending(), 1);
        // The first chunk was evicted, so the frame never completes.
        let t2 = t1 + STALE_AFTER + Duration::from_secs(1);
        assert!(r
            .push_at(&[0, 0, 0, 9, 0, 0, 0, 1, 0], t2)
            .unwrap()
            .is_some());
        assert_eq!(r.pending(), 0);
    }
}
