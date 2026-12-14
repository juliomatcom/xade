//! Relay worker: the phone posts its sealed answer over HTTPS and the desktop hears it on a
//! WebSocket, so a phone on mobile data reaches the computer without a router port forward. The
//! worker only ever relays ciphertext keyed by the pairing or reconnect token, which it never sees.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use hkdf::Hkdf;
use sha2::Sha256;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

use crate::host::ReconnectTokens;
use crate::payload::AnswerPayload;

/// The worker Xade Code uses unless `remote.worker_url` names another.
pub const DEFAULT_URL: &str = "https://relay.xadecode.workers.dev";
/// A sealed answer older or newer than this is dropped (clock skew allowance included).
const MAX_AGE_MS: u64 = 5 * 60 * 1000;
/// The largest body the worker relays.
const MAX_BODY: usize = 1024;
/// A wire constant: changing it breaks pairing with pages that use the old one.
const SALT: &[u8] = b"xade-mailbox-v1";
const NONCE_LEN: usize = 12;
/// AAD suffix for the phone-to-desktop direction.
const TO_DESKTOP: u8 = 0x01;
/// Keeps the WebSocket and the routers in front of it from timing out an idle link.
const PING_EVERY: Duration = Duration::from_secs(30);
const RETRY_MIN: Duration = Duration::from_secs(2);
const RETRY_MAX: Duration = Duration::from_secs(60);

/// One worker channel: its public id and the key only the phone and this computer hold.
pub struct Channel {
    pub id: String,
    key: [u8; 32],
}

impl Channel {
    pub fn new(token: &[u8; 16]) -> Self {
        let hk = Hkdf::<Sha256>::new(Some(SALT), token);
        let mut id = [0u8; 32];
        let mut key = [0u8; 32];
        // 32 bytes is far below HKDF-SHA256's output limit.
        let _ = hk.expand(b"channel", &mut id);
        let _ = hk.expand(b"key", &mut key);
        Self {
            id: id.iter().map(|b| format!("{b:02x}")).collect(),
            key,
        }
    }

    fn aad(&self) -> Vec<u8> {
        let mut aad = self.id.as_bytes().to_vec();
        aad.push(TO_DESKTOP);
        aad
    }

    /// The answer in a body the phone posted, if it is ours, intact and fresh.
    pub fn open(&self, body: &str, now_ms: u64) -> Option<AnswerPayload> {
        if body.len() > MAX_BODY {
            return None;
        }
        let sealed = URL_SAFE_NO_PAD.decode(body.trim()).ok()?;
        if sealed.len() <= NONCE_LEN {
            return None;
        }
        let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
        let cipher = Aes256Gcm::new_from_slice(&self.key).ok()?;
        let plain = cipher
            .decrypt(
                &Nonce::try_from(nonce).ok()?,
                Payload {
                    msg: ciphertext,
                    aad: &self.aad(),
                },
            )
            .ok()?;
        if plain.len() < 8 {
            return None;
        }
        let (ts, answer) = plain.split_at(8);
        let ts = u64::from_be_bytes(ts.try_into().ok()?);
        if ts.abs_diff(now_ms) > MAX_AGE_MS {
            return None;
        }
        AnswerPayload::unpack_bytes(answer).ok()
    }

    /// What the phone sends: the desktop never seals, the tests do, as the phone would.
    pub fn seal(
        &self,
        answer: &AnswerPayload,
        ts_ms: u64,
        nonce: [u8; NONCE_LEN],
    ) -> Option<String> {
        let mut plain = ts_ms.to_be_bytes().to_vec();
        plain.extend_from_slice(&answer.pack_bytes().ok()?);
        let cipher = Aes256Gcm::new_from_slice(&self.key).ok()?;
        let ct = cipher
            .encrypt(
                &Nonce::try_from(&nonce[..]).ok()?,
                Payload {
                    msg: &plain,
                    aad: &self.aad(),
                },
            )
            .ok()?;
        let mut sealed = nonce.to_vec();
        sealed.extend_from_slice(&ct);
        Some(URL_SAFE_NO_PAD.encode(sealed))
    }
}

/// Milliseconds since the Unix epoch, the clock sealed answers are stamped with.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
/// Opens the WebSocket with an explicit TLS setup, so it never depends on which rustls crypto
/// backend other crates in the build happen to enable.
async fn connect(
    url: &str,
) -> Result<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    tokio_tungstenite::tungstenite::Error,
> {
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| tokio_tungstenite::tungstenite::Error::Tls(e.into()))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let connector = tokio_tungstenite::Connector::Rustls(Arc::new(tls));
    let (ws, _) =
        tokio_tungstenite::connect_async_tls_with_config(url, None, false, Some(connector)).await?;
    Ok(ws)
}

/// The WebSocket address of a channel on the worker at `base` (`https` becomes `wss`).
pub fn ws_url(base: &str, channel: &str) -> Option<String> {
    let base = base.trim_end_matches('/');
    let rest = base
        .strip_prefix("https://")
        .map(|r| ("wss://", r))
        .or_else(|| base.strip_prefix("http://").map(|r| ("ws://", r)))?;
    Some(format!("{}{}/m/{channel}", rest.0, rest.1))
}

/// Hears `channel` on the worker until `tx` closes, passing on answers `accept` lets through.
/// The worker is a convenience: when it is unreachable this keeps retrying quietly while the
/// pasted answer and the direct dial-back keep working.
pub async fn listen(
    base: String,
    channel: Channel,
    tx: mpsc::Sender<AnswerPayload>,
    accept: impl Fn(&AnswerPayload) -> bool,
) {
    let Some(url) = ws_url(&base, &channel.id) else {
        tracing::warn!("remote: worker url {base:?} is not http(s); not using it");
        return;
    };
    let mut retry = RETRY_MIN;
    while !tx.is_closed() {
        match connect(&url).await {
            Ok(ws) => {
                tracing::debug!("remote: listening on the worker");
                retry = RETRY_MIN;
                let (mut sink, mut stream) = ws.split();
                let mut ping =
                    tokio::time::interval_at(tokio::time::Instant::now() + PING_EVERY, PING_EVERY);
                loop {
                    tokio::select! {
                        _ = ping.tick() => {
                            if sink.send(Message::text("ping")).await.is_err() {
                                break;
                            }
                        }
                        m = stream.next() => match m {
                            Some(Ok(Message::Text(body))) => {
                                match channel.open(body.as_str(), now_ms()) {
                                    Some(a) if accept(&a) => {
                                        if tx.send(a).await.is_err() {
                                            return;
                                        }
                                    }
                                    Some(_) => tracing::debug!("remote: worker answer from another phone ignored"),
                                    None => {
                                        if body.as_str() != "pong" {
                                            tracing::debug!("remote: worker message dropped");
                                        }
                                    }
                                }
                            }
                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                            Some(Ok(_)) => {}
                        },
                        _ = tx.closed() => return,
                    }
                }
            }
            Err(e) => tracing::debug!("remote: worker not reachable: {e}"),
        }
        tokio::select! {
            _ = tokio::time::sleep(retry) => {}
            _ = tx.closed() => return,
        }
        retry = (retry * 2).min(RETRY_MAX);
    }
}

/// Spawns [`listen`] for a first pairing on the offer's token; aborted when dropped.
pub(crate) fn spawn_pairing(
    base: String,
    token: [u8; 16],
    tx: mpsc::Sender<AnswerPayload>,
) -> Guard {
    Guard(vec![tokio::spawn(listen(
        base,
        Channel::new(&token),
        tx,
        |_| true,
    ))])
}

/// Hears the current and previous reconnect tokens, following rotations, and passes on answers
/// from the approved phone only (its pinned DTLS fingerprint).
pub(crate) fn spawn_reconnect(
    base: String,
    mut tokens: watch::Receiver<ReconnectTokens>,
    fingerprint: [u8; 32],
    tx: mpsc::Sender<AnswerPayload>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let current = *tokens.borrow_and_update();
            let listeners: Vec<JoinHandle<()>> = std::iter::once(current.current)
                .chain(current.previous)
                .map(|token| {
                    tokio::spawn(listen(
                        base.clone(),
                        Channel::new(&token),
                        tx.clone(),
                        move |a| a.fingerprint == fingerprint,
                    ))
                })
                .collect();
            let _guard = Guard(listeners);
            tokio::select! {
                r = tokens.changed() => if r.is_err() { return },
                _ = tx.closed() => return,
            }
        }
    })
}

/// Aborts its listeners when dropped.
pub(crate) struct Guard(Vec<JoinHandle<()>>);

impl Drop for Guard {
    fn drop(&mut self) {
        for t in &self.0 {
            t.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::fixtures::sample_answer;

    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn opens_what_the_phone_sealed() {
        let ch = Channel::new(&[7; 16]);
        assert_eq!(ch.id.len(), 64);
        let body = ch.seal(&sample_answer(), NOW, [1; 12]).unwrap();
        assert!(body.len() <= MAX_BODY);
        assert_eq!(ch.open(&body, NOW + 1000), Some(sample_answer()));
    }

    #[test]
    fn rejects_other_tokens_tampering_and_stale_answers() {
        let ch = Channel::new(&[7; 16]);
        let body = ch.seal(&sample_answer(), NOW, [1; 12]).unwrap();
        assert_eq!(Channel::new(&[8; 16]).open(&body, NOW), None);
        let mut bytes = URL_SAFE_NO_PAD.decode(&body).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        assert_eq!(ch.open(&URL_SAFE_NO_PAD.encode(bytes), NOW), None);
        assert_eq!(ch.open(&body, NOW + MAX_AGE_MS + 1), None);
        assert_eq!(ch.open(&body, NOW - MAX_AGE_MS - 1), None);
        assert_eq!(ch.open("not base64!", NOW), None);
        assert_eq!(ch.open("", NOW), None);
        assert_eq!(ch.open(&"A".repeat(MAX_BODY + 1), NOW), None);
    }

    /// The page derives and seals with WebCrypto; its test pins the same vector
    /// (`site/src/web/worker.test.mjs`), so both sides agree byte for byte.
    #[test]
    fn known_answer_vector() {
        let token: [u8; 16] = core::array::from_fn(|i| i as u8);
        let ch = Channel::new(&token);
        assert_eq!(
            ch.id,
            "f078a3836a24299521c5e4745dfa8ec39490b26a9cbf7841115d449774d48dc0"
        );
        let body = "ERERERERERERERERfjNVj1eYlp9tauh7Y5O5eG2KpxPmfeqOq1M4QX3l82qnFnozOKLJMvaDMcjjvJt02GAX9lgwD8zoIeqxEGEg2BNqgLHADPmRZH3pUuEbQ1BzxvP2bRXeAWX0o-dQMg";
        assert_eq!(
            ch.seal(&sample_answer(), NOW, [0x11; 12]).as_deref(),
            Some(body)
        );
        assert_eq!(ch.open(body, NOW), Some(sample_answer()));
    }

    #[test]
    fn ws_urls() {
        assert_eq!(
            ws_url("https://relay.xadecode.workers.dev/", "ab").as_deref(),
            Some("wss://relay.xadecode.workers.dev/m/ab")
        );
        assert_eq!(
            ws_url("http://127.0.0.1:8787", "ab").as_deref(),
            Some("ws://127.0.0.1:8787/m/ab")
        );
        assert_eq!(ws_url("ftp://x", "ab"), None);
    }
}
