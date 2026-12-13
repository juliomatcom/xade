#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A phone for the Remote Relay flow: an in-process `str0m` peer that behaves like the browser
//! (answers with `a=setup:active`, sends no candidates) and records what the desktop sends.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use str0m::channel::{ChannelConfig, ChannelId};
use str0m::config::Fingerprint;
use str0m::ice::IceCreds;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use xade_remote::{
    sas_code, AnswerPayload, Chunker, ClientMsg, HostMsg, OfferPayload, Reassembler, QR_BASE_URL,
};

enum Ctl {
    Send(Vec<u8>),
    Close,
}

pub struct Phone {
    pub offer: OfferPayload,
    pub answer: AnswerPayload,
    pub sas: u16,
    cert: str0m::config::DtlsCert,
    inbox: Arc<Mutex<Vec<HostMsg>>>,
    ctl: mpsc::UnboundedSender<Ctl>,
    chunker: Chunker,
    runner: Option<Runner>,
}

struct Runner {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    channel: ChannelId,
    ctl_rx: mpsc::UnboundedReceiver<Ctl>,
    inbox: Arc<Mutex<Vec<HostMsg>>>,
}

impl Phone {
    /// Reads the QR link and builds the answer, as the web page would.
    pub fn scan(rt: &tokio::runtime::Handle, qr_url: &str) -> Phone {
        let provider = Arc::new(str0m::crypto::from_feature_flags());
        let cert = provider.dtls_provider.generate_certificate().unwrap();
        Self::scan_with_cert(rt, qr_url, cert)
    }

    /// Rebuilds a fresh connection using the same pinned DTLS certificate (like IndexedDB on the
    /// phone browser) so reconnect proves the same device.
    pub fn reconnect_from(&self, rt: &tokio::runtime::Handle, qr_url: &str) -> Phone {
        Self::scan_with_cert(rt, qr_url, self.cert.clone())
    }

    fn scan_with_cert(
        rt: &tokio::runtime::Handle,
        qr_url: &str,
        cert: str0m::config::DtlsCert,
    ) -> Phone {
        let offer = OfferPayload::unpack(qr_url.strip_prefix(QR_BASE_URL).unwrap()).unwrap();
        let socket = rt
            .block_on(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)))
            .unwrap();
        let local = socket.local_addr().unwrap();
        let mut rtc = Rtc::builder()
            .set_crypto_provider(Arc::new(str0m::crypto::from_feature_flags()))
            .set_dtls_cert(cert.clone())
            .build(Instant::now());
        rtc.add_local_candidate(Candidate::host(local, "udp").unwrap());
        let (creds, fingerprint, channel);
        {
            let mut api = rtc.direct_api();
            api.set_ice_controlling(false);
            creds = api.local_ice_credentials();
            fingerprint = api.local_dtls_fingerprint().clone();
            api.set_remote_ice_credentials(IceCreds {
                ufrag: String::from_utf8_lossy(&offer.ufrag).into_owned(),
                pass: String::from_utf8_lossy(&offer.pwd).into_owned(),
            });
            api.set_remote_fingerprint(Fingerprint {
                hash_func: "sha-256".into(),
                bytes: offer.fingerprint.to_vec(),
            });
            api.start_dtls(true).unwrap();
            api.start_sctp(true);
            channel = api.create_data_channel(ChannelConfig {
                label: "xade-v1".into(),
                negotiated: Some(0),
                ..ChannelConfig::default()
            });
        }
        for ip in &offer.lan_ips {
            let addr = SocketAddr::new((*ip).into(), offer.udp_port);
            rtc.add_remote_candidate(Candidate::host(addr, "udp").unwrap());
        }
        let answer = AnswerPayload {
            fingerprint: fingerprint.bytes.as_slice().try_into().unwrap(),
            ufrag: creds.ufrag,
            pwd: creds.pass,
            candidates: vec![],
        };
        let sas = sas_code(&offer.fingerprint, &answer.fingerprint);
        let (ctl, ctl_rx) = mpsc::unbounded_channel();
        let inbox = Arc::new(Mutex::new(Vec::new()));
        Phone {
            offer,
            answer,
            sas,
            cert,
            inbox: inbox.clone(),
            ctl,
            chunker: Chunker::new(),
            runner: Some(Runner {
                rtc,
                socket,
                local,
                channel,
                ctl_rx,
                inbox,
            }),
        }
    }

    /// Opens the desktop's `/pair` link, as tapping Connect does.
    pub fn open_pair_link(&self) -> String {
        self.open_link_with_token(&self.offer.token_hex())
    }

    /// Opens the desktop's `/pair` link using the session's reconnect token, as tapping Reconnect
    /// does after the phone browser was suspended or killed.
    pub fn open_reconnect_link(&self, reconnect_token: &str) -> String {
        self.open_link_with_token(reconnect_token)
    }

    fn open_link_with_token(&self, token: &str) -> String {
        let path = format!("/pair?t={token}&ans={}", self.answer.pack().unwrap());
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, self.offer.http_port)).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    /// Starts the connection; call once the desktop has the answer.
    pub fn connect(&mut self, rt: &tokio::runtime::Handle) {
        if let Some(r) = self.runner.take() {
            rt.spawn(r.run());
        }
    }

    pub fn send(&mut self, msg: &ClientMsg) {
        let bytes = serde_json::to_vec(msg).unwrap();
        for c in self.chunker.split(&bytes).unwrap() {
            let _ = self.ctl.send(Ctl::Send(c));
        }
    }

    pub fn close(&self) {
        let _ = self.ctl.send(Ctl::Close);
    }

    /// Explicitly disconnects (like clicking Disconnect in the phone menu), telling the desktop
    /// to end sharing instead of waiting for a reconnect.
    pub fn disconnect(&mut self) {
        self.send(&ClientMsg::Disconnect);
    }

    /// Everything received so far, oldest first.
    pub fn inbox(&self) -> Vec<HostMsg> {
        self.inbox.lock().unwrap().clone()
    }
}

impl Runner {
    async fn run(mut self) {
        let mut reasm = Reassembler::new();
        let mut out: VecDeque<Vec<u8>> = VecDeque::new();
        let mut buf = vec![0u8; 2048];
        loop {
            while let Some(front) = out.front() {
                let Some(mut ch) = self.rtc.channel(self.channel) else {
                    break;
                };
                match ch.write(true, front) {
                    Ok(true) => {
                        out.pop_front();
                    }
                    _ => break,
                }
            }
            let timeout = loop {
                match self.rtc.poll_output() {
                    Ok(Output::Timeout(t)) => break t,
                    Ok(Output::Transmit(t)) => {
                        let _ = self.socket.try_send_to(&t.contents, t.destination);
                    }
                    Ok(Output::Event(Event::ChannelData(cd))) => {
                        if let Ok(Some(frame)) = reasm.push(&cd.data) {
                            if let Ok(m) = serde_json::from_slice::<HostMsg>(&frame) {
                                self.inbox.lock().unwrap().push(m);
                            }
                        }
                    }
                    Ok(Output::Event(_)) => {}
                    Err(_) => return,
                }
                if !self.rtc.is_alive() {
                    return;
                }
            };
            let mut wait = timeout.saturating_duration_since(Instant::now());
            if !out.is_empty() {
                wait = wait.min(Duration::from_millis(5));
            }
            tokio::select! {
                r = self.socket.recv_from(&mut buf) => {
                    let Ok((n, src)) = r else { return };
                    if let Ok(rx) = Receive::new(Protocol::Udp, src, self.local, &buf[..n]) {
                        let _ = self.rtc.handle_input(Input::Receive(Instant::now(), rx));
                    }
                }
                _ = tokio::time::sleep(wait) => {
                    let _ = self.rtc.handle_input(Input::Timeout(Instant::now()));
                }
                c = self.ctl_rx.recv() => match c {
                    Some(Ctl::Send(b)) => out.push_back(b),
                    Some(Ctl::Close) | None => { let _ = self.rtc.close(); }
                },
            }
        }
    }
}
