//! Ephemeral single-use HTTP/1.1 `/pair` listener: the phone opens
//! `http://<lan-ip>:<port>/pair?t=<token>&ans=<answer>` and the desktop collects the answer.
//! Raw `tokio` TCP on purpose: no HTTP framework for one GET.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::{timeout, timeout_at, Instant};

use crate::payload::AnswerPayload;
use crate::RemoteError;

pub const PAIR_TTL: Duration = Duration::from_secs(60);
const MAX_REQUEST: usize = 8 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(1);
const OK_BODY: &str = "<!doctype html><script>window.close();</script>";

pub struct PairListener {
    listener: TcpListener,
    token: [u8; 16],
    deadline: Instant,
}

impl PairListener {
    /// Binds `ip:0`; the TTL starts now.
    pub async fn bind(ip: Ipv4Addr, token: [u8; 16], ttl: Duration) -> Result<Self, RemoteError> {
        let listener = TcpListener::bind(SocketAddr::from((ip, 0))).await?;
        Ok(Self {
            listener,
            token,
            deadline: Instant::now() + ttl,
        })
    }

    pub fn port(&self) -> Result<u16, RemoteError> {
        Ok(self.listener.local_addr()?.port())
    }

    /// Serves until one valid request arrives, then drops the listener. Invalid requests get
    /// an error response and do not end the wait. `Err(Expired)` once the TTL passes.
    pub async fn accept_pair(self) -> Result<AnswerPayload, RemoteError> {
        self.accept_pair_ref().await
    }

    /// Like [`accept_pair`](Self::accept_pair), borrowing `self` so the caller can later convert
    /// the bound listener into a [`ReconnectListener`] once the user approves the pairing.
    pub async fn accept_pair_ref(&self) -> Result<AnswerPayload, RemoteError> {
        loop {
            let (mut stream, peer) = match timeout_at(self.deadline, self.listener.accept()).await {
                Err(_) => return Err(RemoteError::Expired),
                Ok(Err(e)) => {
                    tracing::debug!("pair accept failed: {e}");
                    continue;
                }
                Ok(Ok(c)) => c,
            };
            let outcome = match timeout(READ_TIMEOUT, read_head(&mut stream)).await {
                Ok(Ok(head)) => handle(&head, &self.token, None, None),
                Ok(Err(e)) => {
                    tracing::debug!("pair read from {peer} failed: {e}");
                    Err(400)
                }
                Err(_) => Err(400),
            };
            match outcome {
                Ok(answer) => {
                    respond(&mut stream, 200, "OK", OK_BODY).await;
                    return Ok(answer);
                }
                Err(code) => {
                    tracing::debug!("pair request from {peer} rejected: {code}");
                    respond(&mut stream, code, reason(code), "").await;
                }
            }
        }
    }

    /// Reuses the bound TCP port for reconnects authenticated with `tokens` and pinned to the
    /// approved phone's DTLS `expected_fingerprint` (no TTL).
    pub fn into_reconnect(
        self,
        tokens: watch::Receiver<ReconnectTokens>,
        expected_fingerprint: [u8; 32],
    ) -> ReconnectListener {
        ReconnectListener {
            listener: self.listener,
            tokens,
            expected_fingerprint,
        }
    }
}

/// Active reconnect token plus the previous one while the phone has not yet confirmed receipt.
#[derive(Clone, Copy)]
pub struct ReconnectTokens {
    pub current: [u8; 16],
    pub previous: Option<[u8; 16]>,
}

/// Keeps the `/pair` port open for an already-approved phone to re-establish WebRTC using the
/// session's rotating reconnect token and pinned DTLS fingerprint. Dropping it closes the port.
pub struct ReconnectListener {
    listener: TcpListener,
    tokens: watch::Receiver<ReconnectTokens>,
    expected_fingerprint: [u8; 32],
}

impl ReconnectListener {
    /// Waits for the next valid reconnect answer. Invalid requests are rejected without stopping.
    pub async fn accept(&self) -> Result<AnswerPayload, RemoteError> {
        loop {
            let (mut stream, peer) = match self.listener.accept().await {
                Ok(c) => c,
                Err(e) => {
                    tracing::debug!("reconnect accept failed: {e}");
                    continue;
                }
            };
            let outcome = match timeout(READ_TIMEOUT, read_head(&mut stream)).await {
                Ok(Ok(head)) => {
                    let tokens = *self.tokens.borrow();
                    handle(
                        &head,
                        &tokens.current,
                        tokens.previous.as_ref(),
                        Some(&self.expected_fingerprint),
                    )
                }
                Ok(Err(e)) => {
                    tracing::debug!("reconnect read from {peer} failed: {e}");
                    Err(400)
                }
                Err(_) => Err(400),
            };
            match outcome {
                Ok(answer) => {
                    respond(&mut stream, 200, "OK", OK_BODY).await;
                    return Ok(answer);
                }
                Err(code) => {
                    tracing::debug!("reconnect request from {peer} rejected: {code}");
                    respond(&mut stream, code, reason(code), "").await;
                }
            }
        }
    }
}

fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Bad Request",
    }
}

async fn respond(stream: &mut TcpStream, code: u16, reason: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if let Err(e) = stream.write_all(resp.as_bytes()).await {
        tracing::debug!("pair response failed: {e}");
    }
    let _ = stream.shutdown().await;
}

/// Reads up to the blank line ending the request head.
async fn read_head(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            return Ok(buf);
        }
        if buf.len() > MAX_REQUEST {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
    }
}

/// `Err` carries the HTTP status to answer with.
fn handle(
    head: &[u8],
    token: &[u8; 16],
    previous_token: Option<&[u8; 16]>,
    expected_fingerprint: Option<&[u8; 32]>,
) -> Result<AnswerPayload, u16> {
    let text = std::str::from_utf8(head).map_err(|_| 400u16)?;
    let line = text.lines().next().ok_or(400u16)?;
    let mut parts = line.split(' ');
    let (method, target, version) = (parts.next(), parts.next(), parts.next());
    let (Some(method), Some(target), Some(version)) = (method, target, version) else {
        return Err(400);
    };
    if method != "GET" || !version.starts_with("HTTP/1.") {
        return Err(400);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/pair" {
        return Err(404);
    }
    let (mut t, mut ans) = (None, None);
    for kv in query.split('&') {
        match kv.split_once('=') {
            Some(("t", v)) => t = Some(v),
            Some(("ans", v)) => ans = Some(v),
            _ => {}
        }
    }
    let presented = t.and_then(decode_token).ok_or(403u16)?;
    let matches_current = ct_eq(&presented, token);
    let matches_prev = previous_token.is_some_and(|prev| ct_eq(&presented, prev));
    if !matches_current && !matches_prev {
        return Err(403);
    }
    let answer = AnswerPayload::unpack(ans.ok_or(400u16)?).map_err(|_| 400u16)?;
    if let Some(expected) = expected_fingerprint {
        if !ct_eq_slice(&answer.fingerprint, expected) {
            return Err(403);
        }
    }
    Ok(answer)
}

fn decode_token(s: &str) -> Option<[u8; 16]> {
    let b = s.as_bytes();
    if b.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, pair) in b.chunks(2).enumerate() {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out[i] = (hi * 16 + lo) as u8;
    }
    Some(out)
}

/// Constant-time equality for the 128-bit token.
fn ct_eq(a: &[u8; 16], b: &[u8; 16]) -> bool {
    ct_eq_slice(a, b)
}

fn ct_eq_slice(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::fixtures::sample_answer;

    const TOKEN: [u8; 16] = [0xab; 16];
    const TOKEN_HEX: &str = "abababababababababababababababab";

    async fn request(port: u16, raw: &str) -> String {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        s.write_all(raw.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    fn get(token: &str, ans: &str) -> String {
        format!("GET /pair?t={token}&ans={ans} HTTP/1.1\r\nHost: x\r\n\r\n")
    }

    async fn start(
        ttl: Duration,
    ) -> (
        u16,
        tokio::task::JoinHandle<Result<AnswerPayload, RemoteError>>,
    ) {
        let l = PairListener::bind(Ipv4Addr::LOCALHOST, TOKEN, ttl)
            .await
            .unwrap();
        let port = l.port().unwrap();
        (port, tokio::spawn(l.accept_pair()))
    }

    #[tokio::test]
    async fn valid_pair_returns_answer_and_closes_listener() {
        let (port, task) = start(PAIR_TTL).await;
        let a = sample_answer();
        let resp = request(port, &get(TOKEN_HEX, &a.pack().unwrap())).await;
        assert!(resp.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(resp.contains("Content-Type: text/html; charset=utf-8"));
        assert!(resp.ends_with("<!doctype html><script>window.close();</script>"));
        assert_eq!(task.await.unwrap().unwrap(), a);
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn bad_requests_are_rejected_and_listener_survives() {
        let (port, task) = start(PAIR_TTL).await;
        let ans = sample_answer().pack().unwrap();
        let wrong = "00".repeat(16);
        assert!(request(port, &get(&wrong, &ans))
            .await
            .starts_with("HTTP/1.1 403"));
        assert!(request(port, &get("zz", &ans))
            .await
            .starts_with("HTTP/1.1 403"));
        assert!(
            request(port, &format!("GET /pair?ans={ans} HTTP/1.1\r\n\r\n"))
                .await
                .starts_with("HTTP/1.1 403")
        );
        assert!(request(
            port,
            &format!("GET /other?t={TOKEN_HEX}&ans={ans} HTTP/1.1\r\n\r\n")
        )
        .await
        .starts_with("HTTP/1.1 404"));
        assert!(request(
            port,
            &format!("POST /pair?t={TOKEN_HEX}&ans={ans} HTTP/1.1\r\n\r\n")
        )
        .await
        .starts_with("HTTP/1.1 400"));
        assert!(request(port, &get(TOKEN_HEX, "!!!"))
            .await
            .starts_with("HTTP/1.1 400"));
        assert!(
            request(port, &format!("GET /pair?t={TOKEN_HEX} HTTP/1.1\r\n\r\n"))
                .await
                .starts_with("HTTP/1.1 400")
        );
        assert!(request(port, "garbage\r\n\r\n")
            .await
            .starts_with("HTTP/1.1 400"));
        assert!(!task.is_finished());
        let resp = request(port, &get(TOKEN_HEX, &ans)).await;
        assert!(resp.starts_with("HTTP/1.1 200"));
        assert_eq!(task.await.unwrap().unwrap(), sample_answer());
        // single-use: nothing listens any more
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn expired_ttl_closes_cleanly() {
        let (port, task) = start(Duration::from_millis(100)).await;
        assert!(matches!(task.await.unwrap(), Err(RemoteError::Expired)));
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_err());
    }

    #[test]
    fn constant_time_compare_and_token_decode() {
        assert!(ct_eq(&TOKEN, &[0xab; 16]));
        let mut other = TOKEN;
        other[15] ^= 1;
        assert!(!ct_eq(&TOKEN, &other));
        assert_eq!(decode_token(TOKEN_HEX), Some(TOKEN));
        assert_eq!(
            decode_token("ABABABABABABABABABABABABABABABAB"),
            Some(TOKEN)
        );
        assert_eq!(decode_token(&TOKEN_HEX[..31]), None);
    }
}
