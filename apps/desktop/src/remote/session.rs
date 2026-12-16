//! One sharing run: pair a phone, wait for the user's Allow, then relay until it ends.

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedReceiver;
use xade_remote::{
    ClientMsg, HostEvent, HostMsg, NetOptions, PendingHost, RemoteError, RemoteHost, PAIR_TTL,
};
use xade_runtime::AppEvent;

use super::relay::{Deps, Relay, Seed};
use super::sleep::SleepGuard;
use super::{Ctl, Failure, Phase, Tee};

pub(super) struct Args {
    pub phase: Arc<Mutex<Option<Phase>>>,
    pub ctx: egui::Context,
    pub ctl_rx: UnboundedReceiver<Ctl>,
    pub tee_rx: UnboundedReceiver<AppEvent>,
    pub tee: Tee,
    pub deps: Deps,
    pub seed: Seed,
    pub launch: tokio::sync::watch::Receiver<super::Launch>,
    pub bind: Option<Ipv4Addr>,
    pub net: NetOptions,
    /// Where a first picked UDP port is saved, so it stays the same from then on.
    pub settings: Option<std::path::PathBuf>,
    /// The desktop's voice input, which transcribes the phone's recordings.
    pub voice: super::voice::VoiceLink,
}

struct Run {
    phase: Arc<Mutex<Option<Phase>>>,
    ctx: egui::Context,
    ctl_rx: UnboundedReceiver<Ctl>,
    tee_rx: UnboundedReceiver<AppEvent>,
    relay: Relay,
    /// Wakes the link when what the phone can start sessions with changed.
    launch: tokio::sync::watch::Receiver<super::Launch>,
    net: NetOptions,
    settings: Option<std::path::PathBuf>,
    /// The phone's transcriptions as they finish.
    voice_rx: UnboundedReceiver<HostMsg>,
    /// Wakes the link when voice input became ready or stopped being.
    voice_state: tokio::sync::watch::Receiver<super::voice::VoiceState>,
}

impl Run {
    fn set(&self, p: Phase) {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
        self.ctx.request_repaint();
    }
}

pub(super) async fn run(a: Args) {
    let (voice_tx, voice_rx) = tokio::sync::mpsc::unbounded_channel();
    let voice_state = a.voice.state.clone();
    let dictations = super::voice::Dictations::new(a.voice, voice_tx);
    let mut r = Run {
        phase: a.phase,
        ctx: a.ctx,
        ctl_rx: a.ctl_rx,
        tee_rx: a.tee_rx,
        relay: Relay::new(a.deps, a.seed, a.launch.clone()).with_voice(dictations),
        launch: a.launch,
        net: a.net,
        settings: a.settings,
        voice_rx,
        voice_state,
    };
    let end = go(&mut r, a.bind).await;
    *a.tee.lock().unwrap_or_else(|e| e.into_inner()) = None;
    r.set(end);
}

/// How long the secure link may take to come up once a phone has answered. Generous: the usual
/// delay is the phone's browser sitting in the background. With UDP blocked (a firewall, AP
/// isolation) it never comes up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(120);
/// How often the connecting stage is re-read for the dialog.
const CONNECT_PROGRESS: Duration = Duration::from_millis(250);

fn failure(e: RemoteError) -> Phase {
    Phase::Failed(match e {
        RemoteError::NoLan => Failure::NoLan,
        e => Failure::Other(e.to_string()),
    })
}

async fn go(r: &mut Run, bind: Option<Ipv4Addr>) -> Phase {
    let ip = match bind {
        Some(ip) => ip,
        None => match xade_remote::primary_lan_ipv4() {
            Ok(ip) => ip,
            Err(e) => return failure(e),
        },
    };
    let mut host = match pair(r, ip).await {
        Ok(Some(h)) => h,
        Ok(None) => return Phase::Idle,
        Err(RemoteError::Expired) => return Phase::Expired,
        Err(e) => return failure(e),
    };
    match approval(r, &mut host).await {
        Approval::Allowed => {}
        Approval::Stopped => {
            host.shutdown();
            return Phase::Idle;
        }
        Approval::Lost => {
            host.shutdown();
            return Phase::Disconnected;
        }
        Approval::TimedOut => {
            host.shutdown();
            return Phase::Failed(Failure::Unreachable);
        }
    }
    host.approve();
    let reconnect_token = host.enable_reconnect();
    // Held until this function returns: the computer stays awake while sharing is active.
    let _awake = SleepGuard::acquire();
    let lost = connected(r, &mut host, &reconnect_token).await;
    if lost {
        host.shutdown();
    } else {
        farewell(&mut host).await;
    }
    if lost {
        Phase::Disconnected
    } else {
        Phase::Idle
    }
}

enum Approval {
    Allowed,
    /// The user rejected or stopped.
    Stopped,
    /// The phone went away first.
    Lost,
    /// The secure link did not come up in time.
    TimedOut,
}

/// Keeps a picked UDP port once a phone has connected over it: saved as `remote.udp_port`, so the router's forward (or the
/// user's own rule) and the phone's saved address stay valid across shares and restarts.
fn remember_port(r: &mut Run, port: u16) {
    if r.net.udp_port != 0 {
        return;
    }
    r.net.udp_port = port;
    if let Some(path) = r.settings.clone() {
        tokio::task::spawn_blocking(move || {
            match crate::settings::config::save_remote_udp_port(&path, port) {
                Ok(()) => tracing::info!("remote: udp port {port} saved as remote.udp_port"),
                Err(e) => tracing::warn!("remote: could not save udp port {port}: {e}"),
            }
        });
    }
}

/// Publishes offers until a phone answers. `Ok(None)` when the user stops.
async fn pair(r: &mut Run, ip: Ipv4Addr) -> Result<Option<RemoteHost>, RemoteError> {
    'offer: loop {
        let pending = PendingHost::start_with(ip, vec![ip], PAIR_TTL, r.net.clone()).await?;
        r.set(Phase::Waiting {
            qr_url: pending.qr_url().to_string(),
            expires_at: Instant::now() + PAIR_TTL,
            paste_until: pending.manual_deadline(),
            net: pending.net_info(),
        });
        let sender = pending.answer_sender();
        let wait = pending.wait_for_answer();
        tokio::pin!(wait);
        loop {
            tokio::select! {
                res = &mut wait => return res.map(Some),
                Some(ev) = r.tee_rx.recv() => { r.relay.on_event(ev); }
                c = r.ctl_rx.recv() => match c {
                    None | Some(Ctl::Stop) => return Ok(None),
                    Some(Ctl::Regenerate) => continue 'offer,
                    Some(Ctl::Manual(a)) => {
                        if sender.submit(a).is_err() {
                            tracing::debug!("remote: answer arrived after pairing ended");
                        }
                    }
                    Some(_) => {}
                },
            }
        }
    }
}

/// Waits for the secure link, shows the code, then waits for Allow.
async fn approval(r: &mut Run, host: &mut RemoteHost) -> Approval {
    let mut ready = false;
    let since = Instant::now();
    let deadline = since + CONNECT_TIMEOUT;
    let connect = tokio::time::sleep(CONNECT_TIMEOUT);
    tokio::pin!(connect);
    // The dialog shows how far the link has come and the time left; refresh it.
    let mut progress = tokio::time::interval(CONNECT_PROGRESS);
    let mut shown = None;
    loop {
        tokio::select! {
            _ = progress.tick(), if !ready => {
                let stage = host.link_stage();
                if shown != Some(stage) {
                    shown = Some(stage);
                    r.set(Phase::Connecting { since, deadline, stage });
                }
            }
            ev = host.next_event() => match ev {
                Some(HostEvent::AwaitingApproval { sas_code }) => {
                    ready = true;
                    // The handshake worked over this port: keep it.
                    remember_port(r, host.net_info().udp_port);
                    r.set(Phase::Awaiting { code: sas_code });
                }
                Some(HostEvent::Disconnected(_)) | None => return Approval::Lost,
                Some(HostEvent::Reconnecting | HostEvent::Reconnected { .. }) => {}
                Some(HostEvent::ClientMessage(_)) => {}
            },
            _ = &mut connect, if !ready => return Approval::TimedOut,
            Some(ev) = r.tee_rx.recv() => { r.relay.on_event(ev); }
            c = r.ctl_rx.recv() => match c {
                None | Some(Ctl::Stop) | Some(Ctl::Reject) => return Approval::Stopped,
                Some(Ctl::Approve) if ready => return Approval::Allowed,
                Some(_) => {}
            },
        }
    }
}

/// How long the goodbye gets to reach the phone before the link is torn down.
const FAREWELL_FLUSH: Duration = Duration::from_millis(100);
const FAREWELL_WAIT: Duration = Duration::from_millis(200);
/// Quiet links are pinged this often so the page can tell silence from a dead link.
const PING_EVERY: Duration = Duration::from_secs(10);
/// How often live transport metrics are copied into `Phase::Connected` for the modal.
const METRICS_POLL: Duration = Duration::from_secs(2);

/// Tells the phone the user ended the link, lets that frame reach the wire, then closes.
async fn farewell(host: &mut RemoteHost) {
    let _ = host.send(&HostMsg::Disconnect {
        reason: "disconnected".into(),
    });
    tokio::time::sleep(FAREWELL_FLUSH).await;
    host.shutdown();
    let _ = tokio::time::timeout(FAREWELL_WAIT, async {
        while let Some(ev) = host.next_event().await {
            if matches!(ev, HostEvent::Disconnected(_)) {
                break;
            }
        }
    })
    .await;
}

/// True when the phone explicitly disconnected or the link ended; false when the desktop user
/// stopped sharing.
async fn connected(r: &mut Run, host: &mut RemoteHost, initial_token: &str) -> bool {
    let since = Instant::now();
    let code = host.sas_code();
    let net = host.net_info();
    let first = vec![
        r.relay.hello(Some(initial_token.to_string())),
        r.relay.sessions().await,
        r.relay.launchers(),
    ];
    if !push(host, first) {
        return true;
    }
    let mut last_metrics = host.metrics();
    r.set(Phase::Connected {
        since,
        sessions: r.relay.open_count(),
        code,
        net,
        metrics: last_metrics,
    });
    let mut link_up = true;
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + PING_EVERY, PING_EVERY);
    let mut metrics_tick =
        tokio::time::interval_at(tokio::time::Instant::now() + METRICS_POLL, METRICS_POLL);
    metrics_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            ev = host.next_event() => match ev {
                Some(HostEvent::ClientMessage(ClientMsg::Disconnect)) => {
                    return true;
                }
                Some(HostEvent::ClientMessage(m)) => {
                    let out = r.relay.on_client(m).await;
                    if link_up && !push(host, out) { return true; }
                }
                Some(HostEvent::Reconnecting) => {
                    link_up = false;
                    r.relay.clear_subscription();
                    r.set(Phase::Reconnecting);
                }
                Some(HostEvent::Reconnected { reconnect_token }) => {
                    link_up = true;
                    r.relay.clear_subscription();
                    let first = vec![
                        r.relay.hello(Some(reconnect_token)),
                        r.relay.sessions().await,
                        r.relay.launchers(),
                    ];
                    if !push(host, first) { return true; }
                    last_metrics = host.metrics();
                    r.set(Phase::Connected {
                        since,
                        sessions: r.relay.open_count(),
                        code,
                        net,
                        metrics: last_metrics,
                    });
                }
                Some(HostEvent::AwaitingApproval { .. }) => {}
                Some(HostEvent::Disconnected(_)) | None => return true,
            },
            Some(ev) = r.tee_rx.recv() => {
                let out = r.relay.on_event(ev);
                if link_up && !push(host, out) { return true; }
            }
            Ok(()) = r.launch.changed() => {
                if link_up && !push(host, vec![r.relay.launchers()]) { return true; }
            }
            Some(done) = r.voice_rx.recv() => {
                if link_up && !push(host, vec![done]) { return true; }
            }
            Ok(()) = r.voice_state.changed() => {
                r.voice_state.borrow_and_update();
                // `hello` carries `voice_ready`; the bundle is what every page version handles on a reconnect.
                if link_up {
                    let bundle = vec![
                        r.relay.hello(None),
                        r.relay.sessions().await,
                        r.relay.launchers(),
                    ];
                    if !push(host, bundle) { return true; }
                }
            }
            _ = ping.tick() => {
                if link_up && !push(host, vec![HostMsg::Ping]) { return true; }
            }
            _ = metrics_tick.tick() => {
                if link_up {
                    let m = host.metrics();
                    if m != last_metrics {
                        last_metrics = m;
                        r.set(Phase::Connected {
                            since,
                            sessions: r.relay.open_count(),
                            code,
                            net,
                            metrics: m,
                        });
                    }
                }
            }
            _ = tick.tick() => {
                let failed = r.relay.expire_creates();
                if link_up && !push(host, failed) { return true; }
                if link_up && r.relay.take_dirty() {
                    let sessions = r.relay.sessions().await;
                    if !push(host, vec![sessions]) { return true; }
                    last_metrics = host.metrics();
                    r.set(Phase::Connected {
                        since,
                        sessions: r.relay.open_count(),
                        code,
                        net,
                        metrics: last_metrics,
                    });
                }
            }
            c = r.ctl_rx.recv() => match c {
                None | Some(Ctl::Stop) | Some(Ctl::Reject) => return false,
                Some(_) => {}
            },
        }
    }
}

/// False when the connection can no longer carry frames.
fn push(host: &RemoteHost, msgs: Vec<HostMsg>) -> bool {
    for m in msgs {
        if let Err(e) = host.send(&m) {
            tracing::debug!("remote: send failed: {e}");
            return false;
        }
    }
    true
}
