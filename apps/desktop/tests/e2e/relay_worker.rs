#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A stand-in for the relay worker: every WebSocket that connects is reported by its path and
//! sent whatever bodies are queued for that path, so a test can post the phone's sealed answer.

use std::net::Ipv4Addr;
use std::sync::mpsc as std_mpsc;
use std::time::Duration;

use futures_util::SinkExt;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::Message;
use xade_remote::{worker, AnswerPayload};

pub struct FakeWorker {
    pub url: String,
    paths: std_mpsc::Receiver<String>,
    bodies: mpsc::UnboundedSender<(String, String)>,
}

impl FakeWorker {
    /// Listens on a loopback port from a thread of its own, so it outlives any one test runtime.
    pub fn start() -> Self {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let (path_tx, paths) = std_mpsc::channel();
        let (bodies, mut body_rx) = mpsc::unbounded_channel::<(String, String)>();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let mut sockets = Vec::new();
                loop {
                    tokio::select! {
                        Ok((stream, _)) = listener.accept() => {
                            let mut path = String::new();
                            #[allow(clippy::result_large_err)] // tungstenite's handshake error type.
                            let ws = tokio_tungstenite::accept_hdr_async(stream, |req: &Request, resp: Response| {
                                path = req.uri().path().to_string();
                                Ok(resp)
                            })
                            .await
                            .unwrap();
                            let _ = path_tx.send(path.clone());
                            sockets.push((path, ws));
                        }
                        Some((path, body)) = body_rx.recv() => {
                            for (p, ws) in &mut sockets {
                                if *p == path {
                                    let _ = ws.send(Message::text(body.clone())).await;
                                }
                            }
                        }
                    }
                }
            });
        });
        FakeWorker { url, paths, bodies }
    }

    /// Waits until the desktop has opened the worker channel of every one of `tokens`.
    pub fn listening(&self, tokens: &[[u8; 16]]) {
        let mut want: Vec<String> = tokens.iter().map(channel_path).collect();
        while !want.is_empty() {
            let p = self
                .paths
                .recv_timeout(Duration::from_secs(10))
                .expect("the desktop opens the worker channel");
            want.retain(|w| *w != p);
        }
    }

    /// Posts `answer` sealed under `token`, as the phone page does.
    pub fn post(&self, token: &[u8; 16], answer: &AnswerPayload) {
        let ch = worker::Channel::new(token);
        let body = ch.seal(answer, worker::now_ms(), [9; 12]).unwrap();
        self.bodies.send((channel_path(token), body)).unwrap();
    }
}

fn channel_path(token: &[u8; 16]) -> String {
    format!("/m/{}", worker::Channel::new(token).id)
}

/// The 16 bytes of a 32-char hex token.
pub fn token_bytes(hex: &str) -> [u8; 16] {
    let mut t = [0u8; 16];
    for (i, b) in t.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap();
    }
    t
}
