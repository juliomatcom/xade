//! Two in-process str0m peers on 127.0.0.1. The "phone" is a real SDP answerer fed only by
//! our synthesized offer SDP, and it sends zero candidates so the host must learn its
//! address as peer-reflexive.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use str0m::change::SdpOffer;
use str0m::channel::{ChannelConfig, ChannelId};
use str0m::config::Fingerprint;
use str0m::ice::IceCreds;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;
use xade_remote::*;

const LO: Ipv4Addr = Ipv4Addr::LOCALHOST;
const STEP: Duration = Duration::from_secs(10);

enum PhoneCtl {
    Send(Vec<u8>),
    Close,
}

struct Phone {
    ctl: mpsc::UnboundedSender<PhoneCtl>,
    frames: mpsc::UnboundedReceiver<Vec<u8>>,
    closed: mpsc::UnboundedReceiver<()>,
    chunker: Chunker,
    sas: u16,
}

impl Phone {
    fn send(&mut self, msg: &ClientMsg) {
        let bytes = serde_json::to_vec(msg).unwrap();
        for c in self.chunker.split(&bytes).unwrap() {
            self.ctl.send(PhoneCtl::Send(c)).unwrap();
        }
    }
}

/// Builds the phone from the QR url and returns its answer.
async fn phone_from_qr(qr: &str) -> (AnswerPayload, Phone, PhoneRunner) {
    phone_with_cert(qr, vec![], None).await
}

/// The phone, answering with `candidates` instead of none.
async fn phone_advertising(
    qr: &str,
    candidates: Vec<(Ipv4Addr, u16)>,
) -> (AnswerPayload, Phone, PhoneRunner) {
    phone_with_cert(qr, candidates, None).await
}

async fn phone_with_cert(
    qr: &str,
    candidates: Vec<(Ipv4Addr, u16)>,
    cert: Option<str0m::config::DtlsCert>,
) -> (AnswerPayload, Phone, PhoneRunner) {
    let packed = qr.strip_prefix(QR_BASE_URL).unwrap();
    let offer = OfferPayload::unpack(packed).unwrap();
    let sdp = offer_to_sdp(&offer);

    // Our synthesized offer SDP must be acceptable to a real SDP stack.
    let provider = Arc::new(str0m::crypto::from_feature_flags());
    let mut scratch = Rtc::builder()
        .set_crypto_provider(provider.clone())
        .build(Instant::now());
    scratch
        .sdp_api()
        .accept_offer(SdpOffer::from_sdp_string(&sdp).unwrap())
        .unwrap();

    // The phone itself behaves like a browser answerer (`a=setup:active`): DTLS and SCTP
    // client, controlled ICE, and no candidates advertised.
    let socket = UdpSocket::bind((LO, 0)).await.unwrap();
    let local = socket.local_addr().unwrap();
    let mut builder = Rtc::builder().set_crypto_provider(provider);
    if let Some(c) = cert {
        builder = builder.set_dtls_cert(c);
    }
    let mut rtc = builder.build(Instant::now());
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
        candidates, // none forces peer-reflexive discovery on the host
    };
    // The synthesized answer SDP for this payload must itself be well-formed.
    assert!(answer_to_sdp(&answer).contains("a=setup:active"));

    let (ctl, ctl_rx) = mpsc::unbounded_channel();
    let (frames_tx, frames) = mpsc::unbounded_channel();
    let (closed_tx, closed) = mpsc::unbounded_channel();
    let sas = sas_code(&offer.fingerprint, &answer.fingerprint);
    let runner = PhoneRunner {
        rtc,
        socket,
        local,
        channel,
        ctl_rx,
        frames_tx,
        closed_tx,
    };
    (
        answer,
        Phone {
            ctl,
            frames,
            closed,
            chunker: Chunker::new(),
            sas,
        },
        runner,
    )
}

struct PhoneRunner {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    channel: ChannelId,
    ctl_rx: mpsc::UnboundedReceiver<PhoneCtl>,
    frames_tx: mpsc::UnboundedSender<Vec<u8>>,
    closed_tx: mpsc::UnboundedSender<()>,
}

impl PhoneRunner {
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
                        if let Ok(Some(f)) = reasm.push(&cd.data) {
                            let _ = self.frames_tx.send(f);
                        }
                    }
                    Ok(Output::Event(Event::Closed))
                    | Ok(Output::Event(Event::IceConnectionStateChange(
                        IceConnectionState::Disconnected,
                    ))) => {
                        let _ = self.closed_tx.send(());
                        let _ = self.rtc.close();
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
                    let (n, src) = r.unwrap();
                    if let Ok(rx) = Receive::new(Protocol::Udp, src, self.local, &buf[..n]) {
                        let _ = self.rtc.handle_input(Input::Receive(Instant::now(), rx));
                    }
                }
                _ = tokio::time::sleep(wait) => {
                    let _ = self.rtc.handle_input(Input::Timeout(Instant::now()));
                }
                c = self.ctl_rx.recv() => match c {
                    Some(PhoneCtl::Send(b)) => out.push_back(b),
                    Some(PhoneCtl::Close) | None => {
                        let _ = self.rtc.close();
                    }
                },
            }
        }
    }
}

async fn next(host: &mut RemoteHost) -> HostEvent {
    tokio::time::timeout(STEP, host.next_event())
        .await
        .expect("host event in time")
        .expect("host event stream open")
}

async fn http_get(port: u16, path: &str) -> String {
    let mut s = TcpStream::connect((LO, port)).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    out
}

fn big_snapshot() -> HostMsg {
    let messages = (0..40)
        .map(|i| RemoteMessage {
            id: format!("m{i}"),
            seq: i,
            role: RemoteRole::Assistant,
            text: format!("{i}:{}", "x".repeat(3000)),
            thinking: None,
            tool_name: None,
            tool_use_id: None,
            tool_payload: None,
            is_error: false,
            created_at: 1,
            sender_handle: None,
        })
        .collect();
    HostMsg::SessionSnapshot {
        id: "s".into(),
        kind: SessionKind::Single,
        messages,
        live_text: Some("live".into()),
        live_thinking: None,
        pending_permissions: vec![],
        team_messages: vec![],
        member_snapshots: vec![],
        broadcast_paused: None,
    }
}

async fn recv_frame(phone: &mut Phone) -> Vec<u8> {
    tokio::time::timeout(STEP, phone.frames.recv())
        .await
        .expect("phone frame in time")
        .expect("phone open")
}

#[tokio::test]
async fn pairs_gates_exchanges_and_disconnects() {
    let pending = PendingHost::start(LO, vec![LO], Duration::from_secs(30))
        .await
        .unwrap();
    let pair_port = pending.pair_port();
    let token = pending.offer().token_hex();
    let qr = pending.qr_url().to_string();
    let waiter = tokio::spawn(pending.wait_for_answer());

    let (answer, mut phone, runner) = phone_from_qr(&qr).await;
    let resp = http_get(
        pair_port,
        &format!("/pair?t={token}&ans={}", answer.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 200"));
    let mut host = waiter.await.unwrap().unwrap();
    tokio::spawn(runner.run());

    assert_eq!(host.sas_code(), phone.sas);
    assert_eq!(
        host.next_event().await,
        Some(HostEvent::AwaitingApproval {
            sas_code: phone.sas
        })
    );
    assert!(format_sas_code(host.sas_code()).len() == 4);

    // Gate: host cannot send, and a client frame sent before approve() is dropped.
    assert!(matches!(
        host.send(&big_snapshot()),
        Err(RemoteError::NotApproved)
    ));
    phone.send(&ClientMsg::Interrupt {
        id: "early".into(),
        kind: SessionKind::Single,
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(800), host.next_event())
            .await
            .is_err(),
        "frame leaked before approval"
    );

    host.approve();
    phone.send(&ClientMsg::Subscribe {
        id: "s".into(),
        kind: SessionKind::Single,
    });
    assert_eq!(
        next(&mut host).await,
        HostEvent::ClientMessage(ClientMsg::Subscribe {
            id: "s".into(),
            kind: SessionKind::Single
        })
    );

    // Host -> phone: > 100 KiB, many chunks.
    let snapshot = big_snapshot();
    host.send(&snapshot).unwrap();
    let frame = recv_frame(&mut phone).await;
    assert!(frame.len() > 100 * 1024);
    assert_eq!(serde_json::from_slice::<HostMsg>(&frame).unwrap(), snapshot);

    // Phone -> host: > 100 KiB.
    let big = ClientMsg::Send {
        id: "s".into(),
        kind: SessionKind::Single,
        text: "y".repeat(120 * 1024),
        steer: false,
    };
    phone.send(&big);
    assert_eq!(next(&mut host).await, HostEvent::ClientMessage(big));

    // Phone goes away.
    phone.ctl.send(PhoneCtl::Close).unwrap();
    assert!(matches!(next(&mut host).await, HostEvent::Disconnected(_)));
}

#[tokio::test]
async fn manual_answer_then_reject_closes() {
    let pending = PendingHost::start(LO, vec![LO], Duration::from_secs(30))
        .await
        .unwrap();
    let qr = pending.qr_url().to_string();
    let sender = pending.answer_sender();
    let waiter = tokio::spawn(pending.wait_for_answer());

    let (answer, mut phone, runner) = phone_from_qr(&qr).await;
    sender.submit(answer).unwrap();
    let mut host = waiter.await.unwrap().unwrap();
    tokio::spawn(runner.run());

    assert!(matches!(
        next(&mut host).await,
        HostEvent::AwaitingApproval { .. }
    ));
    host.reject();
    assert_eq!(
        next(&mut host).await,
        HostEvent::Disconnected("rejected".into())
    );
    // The phone's runner reports a close, or simply ends (dropping the sender).
    tokio::time::timeout(STEP, phone.closed.recv())
        .await
        .expect("phone notices the close");
}

#[tokio::test]
async fn pairing_expires() {
    let pending = PendingHost::start(LO, vec![LO], Duration::from_millis(100))
        .await
        .unwrap();
    assert!(matches!(
        pending.wait_for_answer().await,
        Err(RemoteError::Expired)
    ));
}

/// Carrier NAT: the phone advertises the address a STUN server saw (`P0`), but its checks and
/// data leave from another mapping. Junk datagrams from strangers arrive meanwhile.
#[tokio::test]
async fn survives_a_rebound_phone_port_and_stray_datagrams() {
    let pending = PendingHost::start(LO, vec![LO], Duration::from_secs(30))
        .await
        .unwrap();
    let pair_port = pending.pair_port();
    let udp_port = pending.udp_port();
    let token = pending.offer().token_hex();
    let qr = pending.qr_url().to_string();
    let waiter = tokio::spawn(pending.wait_for_answer());

    // `P0` is bound but never answers, like a mapping the phone's traffic does not use; the
    // second candidate is a public address nothing listens on.
    let p0 = UdpSocket::bind((LO, 0)).await.unwrap();
    let p0_port = p0.local_addr().unwrap().port();
    let (answer, mut phone, runner) = phone_advertising(
        &qr,
        vec![(LO, p0_port), (Ipv4Addr::new(203, 0, 113, 9), 40_000)],
    )
    .await;
    let resp = http_get(
        pair_port,
        &format!("/pair?t={token}&ans={}", answer.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 200"));
    let mut host = waiter.await.unwrap().unwrap();
    tokio::spawn(runner.run());

    assert!(matches!(
        next(&mut host).await,
        HostEvent::AwaitingApproval { .. }
    ));
    host.approve();

    // Strangers poke the host's socket before and during the session.
    let stranger = UdpSocket::bind((LO, 0)).await.unwrap();
    for junk in [&b"\x00\x01garbage"[..], &[0x16; 64][..], &[0xff; 5][..]] {
        stranger.send_to(junk, (LO, udp_port)).await.unwrap();
    }
    phone.send(&ClientMsg::Subscribe {
        id: "s".into(),
        kind: SessionKind::Single,
    });
    stranger.send_to(&[0u8; 20], (LO, udp_port)).await.unwrap();
    assert_eq!(
        next(&mut host).await,
        HostEvent::ClientMessage(ClientMsg::Subscribe {
            id: "s".into(),
            kind: SessionKind::Single
        })
    );
    host.send(&big_snapshot()).unwrap();
    assert!(recv_frame(&mut phone).await.len() > 100 * 1024);
}

/// The fingerprint in the offer must be the one the `Rtc` built later presents.
#[tokio::test]
async fn offer_fingerprint_matches_the_rtc_built_at_pairing() {
    let pending = PendingHost::start(LO, vec![LO], Duration::from_secs(30))
        .await
        .unwrap();
    let qr = pending.qr_url().to_string();
    let pair_port = pending.pair_port();
    let token = pending.offer().token_hex();
    let waiter = tokio::spawn(pending.wait_for_answer());
    let (answer, phone, runner) = phone_from_qr(&qr).await;
    // The phone verifies the host's DTLS certificate against the offer's fingerprint, so a
    // mismatch fails the handshake and the host never reaches the approval step.
    let resp = http_get(
        pair_port,
        &format!("/pair?t={token}&ans={}", answer.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 200"));
    let mut host = waiter.await.unwrap().unwrap();
    tokio::spawn(runner.run());
    assert_eq!(host.sas_code(), phone.sas);
    assert!(matches!(
        next(&mut host).await,
        HostEvent::AwaitingApproval { .. }
    ));
}

/// A person pasting the answer by hand takes far longer than a DTLS handshake may. The host
/// must not start that clock until the answer arrives. Slow: run with `--ignored`.
#[tokio::test]
#[ignore = "waits 50 s"]
async fn a_slow_manual_paste_still_connects() {
    let pending = PendingHost::start(LO, vec![LO], Duration::from_secs(120))
        .await
        .unwrap();
    let qr = pending.qr_url().to_string();
    tokio::time::sleep(Duration::from_secs(50)).await;
    let (answer, phone, runner) = phone_from_qr(&qr).await;
    let mut host = pending.submit_answer(answer).unwrap();
    tokio::spawn(runner.run());
    assert_eq!(host.sas_code(), phone.sas);
    assert!(matches!(
        next(&mut host).await,
        HostEvent::AwaitingApproval { .. }
    ));
}

#[tokio::test]
async fn approved_phone_reconnects_rotates_token_and_pins_fingerprint() {
    let pending = PendingHost::start(LO, vec![LO], Duration::from_secs(30))
        .await
        .unwrap();
    let pair_port = pending.pair_port();
    let qr_token = pending.offer().token_hex();
    let qr = pending.qr_url().to_string();
    let waiter = tokio::spawn(pending.wait_for_answer());

    let provider = str0m::crypto::from_feature_flags();
    let phone_cert = provider.dtls_provider.generate_certificate().unwrap();

    let (answer1, phone1, runner1) = phone_with_cert(&qr, vec![], Some(phone_cert.clone())).await;
    let resp = http_get(
        pair_port,
        &format!("/pair?t={qr_token}&ans={}", answer1.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 200"));
    let mut host = waiter.await.unwrap().unwrap();
    tokio::spawn(runner1.run());

    assert_eq!(
        next(&mut host).await,
        HostEvent::AwaitingApproval {
            sas_code: phone1.sas
        }
    );
    host.approve();
    let token1 = host.enable_reconnect();
    assert_ne!(token1, qr_token);

    // Wait briefly for EnableReconnect to spawn the reconnect listener.
    tokio::time::sleep(Duration::from_millis(20)).await;

    // 1. Original QR token is rejected.
    let (answer_qr, _, _) = phone_with_cert(&qr, vec![], Some(phone_cert.clone())).await;
    let resp = http_get(
        pair_port,
        &format!("/pair?t={qr_token}&ans={}", answer_qr.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 403"));

    // 2. Valid token with a DIFFERENT DTLS fingerprint (attacker) is rejected with 403.
    let (attacker_ans, _, _) = phone_from_qr(&qr).await;
    assert_ne!(attacker_ans.fingerprint, answer1.fingerprint);
    let resp = http_get(
        pair_port,
        &format!("/pair?t={token1}&ans={}", attacker_ans.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 403"));

    // 3. Phone 1 drops unexpectedly -> host stays alive in Reconnecting.
    phone1.ctl.send(PhoneCtl::Close).unwrap();
    assert_eq!(next(&mut host).await, HostEvent::Reconnecting);

    // 4. Same phone (same pinned DTLS cert) reconnects -> succeeds and rotates token.
    let (answer2, mut phone2, runner2) =
        phone_with_cert(&qr, vec![], Some(phone_cert.clone())).await;
    let resp = http_get(
        pair_port,
        &format!("/pair?t={token1}&ans={}", answer2.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 200"));
    tokio::spawn(runner2.run());
    let token2 = match next(&mut host).await {
        HostEvent::Reconnected { reconnect_token } => reconnect_token,
        other => panic!("expected Reconnected, got {other:?}"),
    };
    assert_ne!(token2, token1);

    // 5. Before phone2 sends its first message, old token1 is still accepted (grace window in
    //    case the phone was killed before receiving Hello), and does not knock off phone2.
    let (answer_grace, _, _) = phone_with_cert(&qr, vec![], Some(phone_cert.clone())).await;
    let resp = http_get(
        pair_port,
        &format!("/pair?t={token1}&ans={}", answer_grace.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 200"));

    phone2.send(&ClientMsg::Subscribe {
        id: "s1".into(),
        kind: SessionKind::Single,
    });
    assert_eq!(
        next(&mut host).await,
        HostEvent::ClientMessage(ClientMsg::Subscribe {
            id: "s1".into(),
            kind: SessionKind::Single
        })
    );

    // Once phone2 has sent a message on the new link, old token1 is rejected with 403.
    let (answer_stale, _, _) = phone_with_cert(&qr, vec![], Some(phone_cert.clone())).await;
    let resp = http_get(
        pair_port,
        &format!("/pair?t={token1}&ans={}", answer_stale.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 403"));

    // 6. A reconnect answer whose peer never connects must NOT knock off the live phone2.
    let (dead_ans, _dead_phone, _dead_runner) =
        phone_with_cert(&qr, vec![], Some(phone_cert.clone())).await;
    let resp = http_get(
        pair_port,
        &format!("/pair?t={token2}&ans={}", dead_ans.pack().unwrap()),
    )
    .await;
    assert!(resp.starts_with("HTTP/1.1 200"));
    phone2.send(&ClientMsg::Ping);
    assert_eq!(
        next(&mut host).await,
        HostEvent::ClientMessage(ClientMsg::Ping)
    );

    // 7. Reconnect succeeds even while the old peer is actively sending UDP traffic and the HTTP
    //    request arrives in slow chunks (exercises cancel-safety of the reconnect listener).
    let (answer3, mut phone3, runner3) =
        phone_with_cert(&qr, vec![], Some(phone_cert.clone())).await;
    let udp_port = pending_udp_port_from_qr(&qr);
    let flooder = UdpSocket::bind((LO, 0)).await.unwrap();
    let flood_task = tokio::spawn(async move {
        for _ in 0..80 {
            let _ = flooder.send_to(b"noise", (LO, udp_port)).await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let raw_req = format!(
        "GET /pair?t={token2}&ans={} HTTP/1.1\r\nHost: x\r\n\r\n",
        answer3.pack().unwrap()
    );
    let mut s = TcpStream::connect((LO, pair_port)).await.unwrap();
    let mid = raw_req.len() / 2;
    s.write_all(&raw_req.as_bytes()[..mid]).await.unwrap();
    // Wait long enough for the host's active select! loop to wake on UDP & MAX_IDLE many times.
    tokio::time::sleep(Duration::from_millis(250)).await;
    s.write_all(&raw_req.as_bytes()[mid..]).await.unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).await.unwrap();
    assert!(resp.starts_with("HTTP/1.1 200"), "got: {resp}");
    let _ = flood_task.await;

    tokio::spawn(runner3.run());
    let token3 = match next(&mut host).await {
        HostEvent::Reconnected { reconnect_token } => reconnect_token,
        other => panic!("expected Reconnected, got {other:?}"),
    };
    assert_ne!(token3, token2);

    phone3.send(&ClientMsg::Subscribe {
        id: "s2".into(),
        kind: SessionKind::Single,
    });
    assert_eq!(
        next(&mut host).await,
        HostEvent::ClientMessage(ClientMsg::Subscribe {
            id: "s2".into(),
            kind: SessionKind::Single
        })
    );

    // Explicit shutdown closes the reconnect listener too.
    host.shutdown();
    assert!(matches!(next(&mut host).await, HostEvent::Disconnected(_)));
    assert!(TcpStream::connect((LO, pair_port)).await.is_err());
}

fn pending_udp_port_from_qr(qr: &str) -> u16 {
    OfferPayload::unpack(qr.strip_prefix(QR_BASE_URL).unwrap())
        .unwrap()
        .udp_port
}
