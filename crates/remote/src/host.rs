//! `str0m` host driver: one DataChannel (`"xade-v1"`, negotiated, id 0) between the desktop
//! and one browser, gated by the user's approval of the 4-digit code.
//!
//! The host uses str0m's direct API, so no SDP is parsed on this side: the offer payload
//! carries the credentials and the answer payload supplies the peer's. The browser gets
//! equivalent SDPs from [`crate::sdp`].

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use str0m::channel::{ChannelConfig, ChannelId};
use str0m::config::Fingerprint;
use str0m::ice::IceCreds;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::chunk::{Chunker, Reassembler};
use crate::pair::PairListener;
use crate::payload::{AnswerPayload, OfferPayload};
use crate::proto::{ClientMsg, HostMsg};
use crate::stun::{discover_srflx, DEFAULT_STUN_SERVER};
use crate::{sas_code, RemoteError};

pub const CHANNEL_LABEL: &str = "xade-v1";
/// Negotiated (out-of-band) stream id; the browser creates it with `negotiated: true, id: 0`.
pub const CHANNEL_ID: u16 = 0;
/// How long the public-address lookup may delay the QR code.
const STUN_WAIT: Duration = Duration::from_millis(800);
const WRITE_RETRY: Duration = Duration::from_millis(5);
/// A rejected datagram is logged at most this often.
const INPUT_WARN_EVERY: Duration = Duration::from_secs(10);
const MAX_IDLE: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, PartialEq)]
pub enum HostEvent {
    /// DTLS is up: show the code and wait for the user. Nothing flows until `approve()`.
    AwaitingApproval {
        sas_code: u16,
    },
    ClientMessage(ClientMsg),
    Disconnected(String),
}

fn rtc_err(e: impl std::fmt::Display) -> RemoteError {
    RemoteError::Rtc(e.to_string())
}

fn random_alnum<const N: usize>() -> [u8; N] {
    const ALPHABET: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut out = [0u8; N];
    let mut pool = Vec::with_capacity(N + 16);
    while pool.len() < N {
        pool.extend_from_slice(Uuid::new_v4().as_bytes());
    }
    for (o, b) in out.iter_mut().zip(pool) {
        *o = ALPHABET[usize::from(b) % ALPHABET.len()];
    }
    out
}

/// Cloneable handle for the manual "paste answer" path.
#[derive(Clone)]
pub struct AnswerSender(mpsc::Sender<AnswerPayload>);

impl AnswerSender {
    pub fn submit(&self, answer: AnswerPayload) -> Result<(), RemoteError> {
        self.0.try_send(answer).map_err(|_| RemoteError::Closed)
    }
}

/// What the host's `Rtc` is made from, kept until an answer arrives.
struct LocalRtc {
    provider: Arc<str0m::crypto::CryptoProvider>,
    cert: str0m::config::DtlsCert,
    creds: IceCreds,
    lan_ips: Vec<Ipv4Addr>,
    udp_port: u16,
    srflx: Option<SocketAddrV4>,
}

impl LocalRtc {
    /// Builds the `Rtc` with the certificate the offer's fingerprint came from, its
    /// candidates and the negotiated data channel.
    fn build(self) -> Result<(Rtc, ChannelId), RemoteError> {
        let mut rtc = Rtc::builder()
            .set_crypto_provider(self.provider)
            .set_dtls_cert(self.cert)
            .set_local_ice_credentials(self.creds)
            .build(Instant::now());
        for ip in &self.lan_ips {
            let cand = Candidate::host(SocketAddr::new((*ip).into(), self.udp_port), "udp")
                .map_err(rtc_err)?;
            rtc.add_local_candidate(cand);
        }
        if let Some(public) = self.srflx {
            let base = SocketAddr::new(self.lan_ips[0].into(), self.udp_port);
            match Candidate::server_reflexive(SocketAddr::V4(public), base, "udp") {
                Ok(cand) => {
                    rtc.add_local_candidate(cand);
                }
                Err(e) => tracing::debug!("remote: public address not usable: {e}"),
            }
        }
        let channel = {
            let mut api = rtc.direct_api();
            api.set_ice_controlling(true);
            api.create_data_channel(ChannelConfig {
                label: CHANNEL_LABEL.into(),
                negotiated: Some(CHANNEL_ID),
                ..ChannelConfig::default()
            })
        };
        Ok((rtc, channel))
    }
}

/// Offer published, waiting for the phone's answer.
pub struct PendingHost {
    offer: OfferPayload,
    qr_url: String,
    pair: PairListener,
    pair_port: u16,
    socket: UdpSocket,
    local: LocalRtc,
    manual_tx: mpsc::Sender<AnswerPayload>,
    manual_rx: mpsc::Receiver<AnswerPayload>,
}

impl PendingHost {
    /// Binds the UDP and `/pair` sockets on `bind_ip` and builds the offer advertising
    /// `lan_ips` (each at the UDP port). Pass `lan_ips = [bind_ip]` unless every advertised
    /// address reaches this socket.
    pub async fn start(
        bind_ip: Ipv4Addr,
        lan_ips: Vec<Ipv4Addr>,
        pair_ttl: Duration,
    ) -> Result<Self, RemoteError> {
        if !(1..=3).contains(&lan_ips.len()) {
            return Err(RemoteError::Payload("lan ip count"));
        }
        let socket = UdpSocket::bind((bind_ip, 0)).await?;
        let udp_port = socket.local_addr()?.port();
        // The public address of this socket, for reaching it across NATs. Never asked on
        // loopback, so tests and offline machines make no network call.
        let srflx = if bind_ip.is_loopback() {
            None
        } else {
            discover_srflx(&socket, DEFAULT_STUN_SERVER, STUN_WAIT).await
        };
        let token = *Uuid::new_v4().as_bytes();
        let pair = PairListener::bind(bind_ip, token, pair_ttl).await?;
        let pair_port = pair.port()?;

        let ufrag = random_alnum::<4>();
        let pwd = random_alnum::<22>();
        let creds = IceCreds {
            ufrag: String::from_utf8_lossy(&ufrag).into_owned(),
            pass: String::from_utf8_lossy(&pwd).into_owned(),
        };
        // The certificate is made now so the QR can carry its fingerprint, but the `Rtc` (whose
        // DTLS handshake clock starts when it is built) only exists once an answer arrives:
        // pasting an answer can take far longer than the handshake allows.
        let provider = Arc::new(str0m::crypto::from_feature_flags());
        let cert = provider
            .dtls_provider
            .generate_certificate()
            .ok_or_else(|| RemoteError::Rtc("could not make a dtls certificate".into()))?;
        let fingerprint: [u8; 32] = Sha256::digest(&cert.certificate).into();
        let local = LocalRtc {
            provider,
            cert,
            creds,
            lan_ips: lan_ips.clone(),
            udp_port,
            srflx,
        };

        let offer = OfferPayload {
            fingerprint,
            ufrag,
            pwd,
            session_token: token,
            http_port: pair_port,
            udp_port,
            lan_ips,
            srflx: srflx.map(|a| (*a.ip(), a.port())),
        };
        let qr_url = offer.to_qr_url()?;
        let (manual_tx, manual_rx) = mpsc::channel(1);
        Ok(Self {
            offer,
            qr_url,
            pair,
            pair_port,
            socket,
            local,
            manual_tx,
            manual_rx,
        })
    }

    pub fn offer(&self) -> &OfferPayload {
        &self.offer
    }

    pub fn qr_url(&self) -> &str {
        &self.qr_url
    }

    pub fn pair_port(&self) -> u16 {
        self.pair_port
    }

    pub fn udp_port(&self) -> u16 {
        self.offer.udp_port
    }

    /// Handle for submitting a pasted answer while [`wait_for_answer`](Self::wait_for_answer) runs.
    pub fn answer_sender(&self) -> AnswerSender {
        AnswerSender(self.manual_tx.clone())
    }

    /// Waits for the first answer from `/pair` or the manual path, drops the loser, then
    /// connects. `Err(Expired)` when the pairing TTL passes first.
    pub async fn wait_for_answer(self) -> Result<RemoteHost, RemoteError> {
        let Self {
            offer,
            pair,
            socket,
            local,
            manual_tx,
            mut manual_rx,
            ..
        } = self;
        drop(manual_tx);
        let answer = tokio::select! {
            r = pair.accept_pair() => r?,
            Some(a) = manual_rx.recv() => a,
        };
        connect(offer, answer, socket, local)
    }

    /// Connects with an answer already in hand, closing the `/pair` listener.
    pub fn submit_answer(self, answer: AnswerPayload) -> Result<RemoteHost, RemoteError> {
        let Self {
            offer,
            socket,
            local,
            ..
        } = self;
        connect(offer, answer, socket, local)
    }
}

enum Control {
    Approve,
    Reject,
    Shutdown,
    Send(Vec<u8>),
}

/// A paired phone. Frames flow only after [`approve`](Self::approve).
pub struct RemoteHost {
    sas: u16,
    approved: Arc<AtomicBool>,
    ctl: mpsc::UnboundedSender<Control>,
    events: mpsc::UnboundedReceiver<HostEvent>,
    _task: JoinHandle<()>,
}

impl RemoteHost {
    pub fn sas_code(&self) -> u16 {
        self.sas
    }

    pub async fn next_event(&mut self) -> Option<HostEvent> {
        self.events.recv().await
    }

    pub fn approve(&self) {
        self.approved.store(true, Ordering::SeqCst);
        let _ = self.ctl.send(Control::Approve);
    }

    /// Refuses the phone and closes the connection.
    pub fn reject(&self) {
        let _ = self.ctl.send(Control::Reject);
    }

    pub fn shutdown(&self) {
        let _ = self.ctl.send(Control::Shutdown);
    }

    pub fn send(&self, msg: &HostMsg) -> Result<(), RemoteError> {
        if !self.approved.load(Ordering::SeqCst) {
            return Err(RemoteError::NotApproved);
        }
        let bytes = serde_json::to_vec(msg).map_err(rtc_err)?;
        self.ctl
            .send(Control::Send(bytes))
            .map_err(|_| RemoteError::Closed)
    }
}

fn connect(
    offer: OfferPayload,
    answer: AnswerPayload,
    socket: UdpSocket,
    local_rtc: LocalRtc,
) -> Result<RemoteHost, RemoteError> {
    let local = socket.local_addr()?;
    let (mut rtc, channel) = local_rtc.build()?;
    {
        let mut api = rtc.direct_api();
        api.set_remote_ice_credentials(IceCreds {
            ufrag: answer.ufrag.clone(),
            pass: answer.pwd.clone(),
        });
        api.set_remote_fingerprint(Fingerprint {
            hash_func: "sha-256".into(),
            bytes: answer.fingerprint.to_vec(),
        });
        // The answer is `a=setup:active`: the browser is the DTLS and SCTP client.
        api.start_dtls(false).map_err(rtc_err)?;
        api.start_sctp(false);
    }
    for (ip, port) in &answer.candidates {
        let addr = SocketAddr::new((*ip).into(), *port);
        // A public address is the phone's mapping as a STUN server saw it, not an interface of
        // the phone. Ranked as a host it would outrank the real source address that carrier NAT
        // shows us in its checks, so it is a server-reflexive candidate.
        let cand = if ip.is_private() || ip.is_loopback() {
            Candidate::host(addr, "udp")
        } else {
            Candidate::server_reflexive(addr, addr, "udp")
        }
        .map_err(rtc_err)?;
        rtc.add_remote_candidate(cand);
    }

    let sas = sas_code(&offer.fingerprint, &answer.fingerprint);
    let approved = Arc::new(AtomicBool::new(false));
    let (ctl, ctl_rx) = mpsc::unbounded_channel();
    let (ev_tx, events) = mpsc::unbounded_channel();
    let driver = Driver {
        rtc,
        socket,
        local,
        channel,
        sas,
        approved: false,
        chunker: Chunker::new(),
        reasm: Reassembler::new(),
        out: VecDeque::new(),
        events: ev_tx,
        reason: None,
        announced: false,
        write_failing: false,
        last_input_warn: None,
    };
    let task = tokio::spawn(driver.run(ctl_rx));
    Ok(RemoteHost {
        sas,
        approved,
        ctl,
        events,
        _task: task,
    })
}

struct Driver {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    channel: ChannelId,
    sas: u16,
    approved: bool,
    chunker: Chunker,
    reasm: Reassembler,
    out: VecDeque<Vec<u8>>,
    events: mpsc::UnboundedSender<HostEvent>,
    /// Set once the connection is ending; reported when the `Rtc` drains.
    reason: Option<String>,
    announced: bool,
    /// A failed channel write is logged once until a write succeeds again.
    write_failing: bool,
    last_input_warn: Option<Instant>,
}

impl Driver {
    async fn run(mut self, mut ctl: mpsc::UnboundedReceiver<Control>) {
        let mut buf = vec![0u8; 2048];
        let mut ctl_open = true;
        loop {
            self.flush();
            let timeout = self.poll();
            if !self.rtc.is_alive() {
                break;
            }
            let mut wait = timeout
                .saturating_duration_since(Instant::now())
                .min(MAX_IDLE);
            if !self.out.is_empty() {
                wait = wait.min(WRITE_RETRY);
            }
            tokio::select! {
                r = self.socket.recv_from(&mut buf) => match r {
                    Ok((n, source)) => self.receive(&buf[..n], source),
                    Err(e) => {
                        tracing::debug!("remote udp recv failed: {e}");
                        self.end("network error");
                    }
                },
                _ = tokio::time::sleep(wait) => self.timeout(),
                c = ctl.recv(), if ctl_open => match c {
                    Some(c) => self.control(c),
                    None => {
                        ctl_open = false;
                        self.end("host dropped");
                    }
                },
            }
        }
        let reason = self
            .reason
            .take()
            .unwrap_or_else(|| "connection closed".into());
        let _ = self.events.send(HostEvent::Disconnected(reason));
    }

    /// Starts a graceful close; the first reason wins.
    fn end(&mut self, reason: &str) {
        if self.reason.is_none() {
            self.reason = Some(reason.into());
        }
        if let Err(e) = self.rtc.close() {
            tracing::debug!("remote close failed: {e}");
            self.rtc.disconnect();
        }
    }

    fn timeout(&mut self) {
        if let Err(e) = self.rtc.handle_input(Input::Timeout(Instant::now())) {
            tracing::debug!("remote timeout failed: {e}");
            self.end("webrtc error");
        }
    }

    fn receive(&mut self, data: &[u8], source: SocketAddr) {
        let recv = match Receive::new(Protocol::Udp, source, self.local, data) {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("remote datagram not understood: {e}");
                return;
            }
        };
        // This `Rtc` owns the socket, so every datagram is for it. A stray one (a scanner, a
        // late STUN reply) must never end the session, only be noted now and then.
        if let Err(e) = self.rtc.handle_input(Input::Receive(Instant::now(), recv)) {
            let now = Instant::now();
            if self
                .last_input_warn
                .is_none_or(|t| now.duration_since(t) >= INPUT_WARN_EVERY)
            {
                self.last_input_warn = Some(now);
                tracing::warn!("remote ignored a datagram from {source}: {e}");
            }
        }
    }

    fn control(&mut self, c: Control) {
        match c {
            Control::Approve => self.approved = true,
            Control::Reject => self.end("rejected"),
            Control::Shutdown => self.end("disconnected"),
            Control::Send(bytes) => {
                if !self.approved {
                    return;
                }
                match self.chunker.split(&bytes) {
                    Ok(chunks) => self.out.extend(chunks),
                    Err(e) => tracing::warn!("remote frame not sent: {e}"),
                }
            }
        }
    }

    /// Writes queued chunks in order until the SCTP buffer is full.
    fn flush(&mut self) {
        while let Some(front) = self.out.front() {
            let Some(mut ch) = self.rtc.channel(self.channel) else {
                break;
            };
            match ch.write(true, front) {
                Ok(true) => {
                    self.write_failing = false;
                    self.out.pop_front();
                }
                Ok(false) => break,
                Err(e) => {
                    if !self.write_failing {
                        self.write_failing = true;
                        tracing::warn!("remote channel not writable yet: {e}");
                    }
                    break;
                }
            }
        }
    }

    /// Drains `poll_output`, sending datagrams and handling events; returns the next timeout.
    fn poll(&mut self) -> Instant {
        loop {
            match self.rtc.poll_output() {
                Ok(Output::Timeout(t)) => return t,
                Ok(Output::Transmit(t)) => {
                    if let Err(e) = self.socket.try_send_to(&t.contents, t.destination) {
                        tracing::debug!("remote udp send failed: {e}");
                    }
                }
                Ok(Output::Event(e)) => self.event(e),
                Err(e) => {
                    tracing::debug!("remote poll failed: {e}");
                    self.reason.get_or_insert_with(|| "webrtc error".into());
                    self.rtc.disconnect();
                    return Instant::now();
                }
            }
            if !self.rtc.is_alive() {
                return Instant::now();
            }
        }
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Connected => {
                if !self.announced {
                    self.announced = true;
                    let _ = self
                        .events
                        .send(HostEvent::AwaitingApproval { sas_code: self.sas });
                }
            }
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                self.end("connection lost");
            }
            Event::Closed | Event::ChannelClose(_) => self.end("closed by phone"),
            Event::ChannelData(cd) => {
                if !self.approved {
                    tracing::warn!("dropped client frame before approval");
                    return;
                }
                match self.reasm.push(&cd.data) {
                    Ok(Some(frame)) => match serde_json::from_slice::<ClientMsg>(&frame) {
                        Ok(m) => {
                            let _ = self.events.send(HostEvent::ClientMessage(m));
                        }
                        Err(e) => tracing::warn!("skipped unknown client frame: {e}"),
                    },
                    Ok(None) => {}
                    Err(e) => tracing::warn!("bad client chunk: {e}"),
                }
            }
            _ => {}
        }
    }
}
