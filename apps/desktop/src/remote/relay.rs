//! Translates between the app's events and commands and the Remote Relay wire protocol.
//! Pure state plus `async` store reads: it returns the frames to send and never touches the
//! network, so the pairing task owns the connection.

use std::collections::{HashMap, HashSet};

use uuid::Uuid;
use xade_core::computer::{holds_screenshot, is_computer_call, stored_input, stored_output};
use xade_core::{
    Delivery, Message, MultiSessionId, ProviderEvent, Role, Session, SessionId, SessionStatus,
    TeamMessage, TeamMessageKind,
};
use xade_remote::{
    ClientMsg, HostMsg, RemoteDelta, RemoteMemberSnapshot, RemoteMemberSummary, RemoteMessage,
    RemotePermission, RemoteRole, RemoteSessionSummary, RemoteStatus, RemoteTeamMessage,
    SessionKind, PROTOCOL_VERSION,
};
use xade_runtime::{AppEvent, AppEventKind, ManagerCmd};
use xade_store::{SessionCard, StoreReader, WriterHandle};

/// Most recent messages a snapshot carries.
const SNAPSHOT_MESSAGES: usize = 300;
/// Stay well under the 4 MiB frame cap.
const SNAPSHOT_BYTES: usize = 3 * 1024 * 1024;
const LIST_SIZE: u32 = 100;

/// A session the desktop already had open when sharing started.
pub struct SeedSession {
    pub id: SessionId,
    pub status: SessionStatus,
    pub pending: Option<RemotePermission>,
}

pub struct SeedMulti {
    pub id: MultiSessionId,
    /// Each member with its team handle.
    pub members: Vec<(SeedSession, String)>,
}

#[derive(Default)]
pub struct Seed {
    pub singles: Vec<SeedSession>,
    pub multis: Vec<SeedMulti>,
}

#[derive(Clone)]
pub struct Deps {
    pub reader: StoreReader,
    pub writer: WriterHandle,
    pub cmd_tx: tokio::sync::mpsc::UnboundedSender<ManagerCmd>,
}

struct Live {
    status: SessionStatus,
    live_text: String,
    live_thinking: Option<u32>,
    pending: Vec<RemotePermission>,
    /// The team and handle of a multi-session member.
    member_of: Option<(MultiSessionId, String)>,
    /// Calls of the `computer` tool in flight: their results hold screenshots.
    computer_calls: HashSet<String>,
}

impl Live {
    fn new(status: SessionStatus) -> Self {
        Self {
            status,
            live_text: String::new(),
            live_thinking: None,
            pending: Vec::new(),
            member_of: None,
            computer_calls: HashSet::new(),
        }
    }
}

#[derive(Default)]
struct MultiLive {
    members: Vec<SessionId>,
    paused: Option<u32>,
}

pub struct Relay {
    deps: Deps,
    live: HashMap<SessionId, Live>,
    multis: HashMap<MultiSessionId, MultiLive>,
    subscribed: Option<(Uuid, SessionKind)>,
    /// Keys of messages the last snapshot already holds, by session, so their live echo is not
    /// sent twice. A session's keys go when its turn ends or a new prompt starts one.
    skip: HashSet<(Uuid, String)>,
    dirty: bool,
}

fn status_of(live: Option<&Live>) -> RemoteStatus {
    live.map_or(RemoteStatus::Closed, |l| RemoteStatus::from(&l.status))
}

fn role(r: Role) -> RemoteRole {
    match r {
        Role::User => RemoteRole::User,
        Role::Assistant => RemoteRole::Assistant,
        Role::ToolCall => RemoteRole::ToolCall,
        Role::ToolResult => RemoteRole::ToolResult,
        Role::System => RemoteRole::System,
    }
}

/// Wire form of a stored message, exactly as persisted.
pub fn remote_message(m: &Message) -> RemoteMessage {
    RemoteMessage {
        id: m.id.to_string(),
        seq: m.seq,
        role: role(m.role),
        text: m.content_text.clone(),
        thinking: m.thinking_text.clone(),
        tool_name: m.tool_name.clone(),
        tool_use_id: m.tool_use_id.clone(),
        tool_payload: m.tool_payload_json.clone(),
        is_error: m.is_error,
        created_at: m.created_at.unix_timestamp(),
        sender_handle: m.sender_handle.clone(),
    }
}

fn remote_team_message(m: &TeamMessage) -> RemoteTeamMessage {
    let (sender_handle, targets) = match &m.kind {
        TeamMessageKind::User { target, .. } => (None, target.iter().cloned().collect()),
        TeamMessageKind::Broadcast {
            sender_handle,
            targets,
            ..
        } => (Some(sender_handle.clone()), targets.clone()),
    };
    RemoteTeamMessage {
        id: m.id.to_string(),
        seq: m.seq,
        sender_handle,
        targets,
        text: m.content_text.clone(),
        created_at: m.created_at.unix_timestamp(),
    }
}

/// Identity of a message for the snapshot/live overlap: stored messages and their live echo
/// share it (a user message by id, the rest by role, tool call and text).
fn key(m: &RemoteMessage) -> String {
    match m.role {
        RemoteRole::User => format!("id:{}", m.id),
        r => format!(
            "{r:?}|{}|{}",
            m.tool_use_id.as_deref().unwrap_or(""),
            m.text
        ),
    }
}

fn tail_keys(messages: &[RemoteMessage]) -> impl Iterator<Item = String> + '_ {
    let from = messages
        .iter()
        .rposition(|m| m.role == RemoteRole::User)
        .unwrap_or(0);
    messages[from..].iter().map(key)
}

fn live_message(role: RemoteRole, text: String, at: time::OffsetDateTime) -> RemoteMessage {
    RemoteMessage {
        id: Uuid::new_v4().to_string(),
        seq: 0,
        role,
        text,
        thinking: None,
        tool_name: None,
        tool_use_id: None,
        tool_payload: None,
        is_error: false,
        created_at: at.unix_timestamp(),
        sender_handle: None,
    }
}

/// Keeps a snapshot's messages to the newest ones that fit one frame.
fn fit(messages: &mut Vec<RemoteMessage>) {
    if messages.len() > SNAPSHOT_MESSAGES {
        messages.drain(..messages.len() - SNAPSHOT_MESSAGES);
    }
    let mut size: usize = messages.iter().map(|m| m.text.len() + 256).sum();
    while size > SNAPSHOT_BYTES && messages.len() > 1 {
        let gone = messages.remove(0);
        size -= gone.text.len() + 256;
    }
}

impl Relay {
    pub fn new(deps: Deps, seed: Seed) -> Self {
        let mut relay = Self {
            deps,
            live: HashMap::new(),
            multis: HashMap::new(),
            subscribed: None,
            skip: HashSet::new(),
            dirty: false,
        };
        for s in seed.singles {
            relay.seed(s, None);
        }
        for m in seed.multis {
            let mut live = MultiLive::default();
            for (s, handle) in m.members {
                live.members.push(s.id);
                relay.seed(s, Some((m.id, handle)));
            }
            relay.multis.insert(m.id, live);
        }
        relay
    }

    fn seed(&mut self, s: SeedSession, member_of: Option<(MultiSessionId, String)>) {
        let mut live = Live::new(s.status);
        live.pending.extend(s.pending);
        live.member_of = member_of;
        self.live.insert(s.id, live);
    }

    pub fn open_count(&self) -> usize {
        self.live.values().filter(|l| l.member_of.is_none()).count() + self.multis.len()
    }

    /// Whether the sidebar list changed since it was last taken.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn hello() -> HostMsg {
        HostMsg::Hello {
            xade_version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: PROTOCOL_VERSION,
        }
    }

    // ---- sessions list ----

    pub async fn sessions(&self) -> HostMsg {
        let cards = self
            .deps
            .reader
            .list_sessions(None, None, 0, LIST_SIZE)
            .await
            .map(|p| p.items)
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "remote: listing sessions failed");
                Vec::new()
            });
        let workspaces: HashMap<_, _> = self
            .deps
            .reader
            .list_workspaces()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|w| (w.id, w.display_name))
            .collect();
        let mut items: Vec<RemoteSessionSummary> = cards
            .iter()
            .map(|c| {
                self.summary(
                    c,
                    workspaces.get(&c.workspace_id).cloned().unwrap_or_default(),
                )
            })
            .collect();
        // Open first, each group keeping the store's recency order.
        items.sort_by_key(|s| !s.is_open);
        HostMsg::Sessions { items }
    }

    fn summary(&self, c: &SessionCard, workspace: String) -> RemoteSessionSummary {
        let updated_at = c.updated_at.unix_timestamp();
        if let Some(mid) = c.multi_id() {
            let open = self.multis.get(&mid);
            let members: Vec<RemoteMemberSummary> = match open {
                Some(m) => m
                    .members
                    .iter()
                    .filter_map(|sid| {
                        let l = self.live.get(sid)?;
                        let (_, handle) = l.member_of.clone()?;
                        let badge = c.members.iter().find(|b| b.handle == handle);
                        Some(RemoteMemberSummary {
                            session_id: sid.0.to_string(),
                            handle,
                            provider: badge.map_or(c.provider_id, |b| b.provider_id),
                            model_id: badge.map(|b| b.model_id.clone()).unwrap_or_default(),
                            status: RemoteStatus::from(&l.status),
                        })
                    })
                    .collect(),
                None => c
                    .members
                    .iter()
                    .map(|b| RemoteMemberSummary {
                        session_id: String::new(),
                        handle: b.handle.clone(),
                        provider: b.provider_id,
                        model_id: b.model_id.clone(),
                        status: RemoteStatus::Closed,
                    })
                    .collect(),
            };
            let status = if open.is_none() {
                RemoteStatus::Closed
            } else if members
                .iter()
                .any(|m| m.status == RemoteStatus::NeedsApproval)
            {
                RemoteStatus::NeedsApproval
            } else if members.iter().any(|m| m.status == RemoteStatus::Streaming) {
                RemoteStatus::Streaming
            } else {
                RemoteStatus::Idle
            };
            let pending = open.map_or(0, |m| {
                m.members
                    .iter()
                    .filter_map(|s| self.live.get(s))
                    .map(|l| l.pending.len() as u32)
                    .sum()
            });
            return RemoteSessionSummary {
                id: mid.0.to_string(),
                kind: SessionKind::Multi,
                is_open: open.is_some(),
                title: c.title.clone(),
                workspace,
                provider: None,
                status,
                members,
                pending_permissions: pending,
                updated_at,
            };
        }
        let id = c.session_id().unwrap_or(SessionId(Uuid::nil()));
        let live = self.live.get(&id);
        RemoteSessionSummary {
            id: id.0.to_string(),
            kind: SessionKind::Single,
            is_open: live.is_some(),
            title: c.title.clone(),
            workspace,
            provider: Some(c.provider_id),
            status: status_of(live),
            members: Vec::new(),
            pending_permissions: live.map_or(0, |l| l.pending.len() as u32),
            updated_at,
        }
    }

    // ---- snapshots ----

    async fn snapshot(&mut self, id: Uuid, kind: SessionKind) -> Result<HostMsg, String> {
        xade_runtime::flush(&self.deps.writer).await;
        let mut skip = HashSet::new();
        let msg = match kind {
            SessionKind::Single => {
                let sid = SessionId(id);
                let (_, stored) = self
                    .deps
                    .reader
                    .load_session(sid)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut messages: Vec<RemoteMessage> = stored.iter().map(remote_message).collect();
                skip.extend(tail_keys(&messages).map(|k| (id, k)));
                fit(&mut messages);
                let live = self.live.get(&sid);
                HostMsg::SessionSnapshot {
                    id: id.to_string(),
                    kind,
                    messages,
                    live_text: live.map(|l| l.live_text.clone()).filter(|t| !t.is_empty()),
                    live_thinking: live.and_then(|l| l.live_thinking),
                    pending_permissions: live.map(|l| l.pending.clone()).unwrap_or_default(),
                    team_messages: Vec::new(),
                    member_snapshots: Vec::new(),
                    broadcast_paused: None,
                }
            }
            SessionKind::Multi => {
                let mid = MultiSessionId(id);
                let loaded = self
                    .deps
                    .reader
                    .load_multi_session(mid)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut member_snapshots = Vec::new();
                for (session, stored) in &loaded.members {
                    let mut messages: Vec<RemoteMessage> =
                        stored.iter().map(remote_message).collect();
                    skip.extend(tail_keys(&messages).map(|k| (session.id.0, k)));
                    fit(&mut messages);
                    let live = self.live.get(&session.id);
                    member_snapshots.push(RemoteMemberSnapshot {
                        session_id: session.id.0.to_string(),
                        handle: session.agent_handle.clone().unwrap_or_default(),
                        status: status_of(live),
                        messages,
                        live_text: live.map(|l| l.live_text.clone()).filter(|t| !t.is_empty()),
                        live_thinking: live.and_then(|l| l.live_thinking),
                        pending_permissions: live.map(|l| l.pending.clone()).unwrap_or_default(),
                    });
                }
                let mut team_messages: Vec<RemoteTeamMessage> = loaded
                    .team_messages
                    .iter()
                    .map(remote_team_message)
                    .collect();
                if team_messages.len() > SNAPSHOT_MESSAGES {
                    team_messages.drain(..team_messages.len() - SNAPSHOT_MESSAGES);
                }
                HostMsg::SessionSnapshot {
                    id: id.to_string(),
                    kind,
                    messages: Vec::new(),
                    live_text: None,
                    live_thinking: None,
                    pending_permissions: Vec::new(),
                    team_messages,
                    member_snapshots,
                    broadcast_paused: self.multis.get(&mid).and_then(|m| m.paused),
                }
            }
        };
        self.subscribed = Some((id, kind));
        self.skip = skip;
        Ok(msg)
    }

    // ---- client commands ----

    pub async fn on_client(&mut self, msg: ClientMsg) -> Vec<HostMsg> {
        match msg {
            ClientMsg::Subscribe { id, kind } => {
                let Ok(uuid) = id.parse::<Uuid>() else {
                    return vec![error_event(&id, kind, None, "unknown session")];
                };
                match self.snapshot(uuid, kind).await {
                    Ok(m) => vec![m],
                    Err(e) => {
                        tracing::warn!(error = %e, "remote: snapshot failed");
                        vec![error_event(&id, kind, None, "could not load the session")]
                    }
                }
            }
            ClientMsg::Send {
                id,
                kind,
                text,
                steer,
            } => self.send(&id, kind, text, steer),
            ClientMsg::Interrupt { id, kind } => {
                let Ok(uuid) = id.parse::<Uuid>() else {
                    return Vec::new();
                };
                let cmd = match kind {
                    SessionKind::Single => ManagerCmd::Interrupt {
                        session_id: SessionId(uuid),
                    },
                    SessionKind::Multi => ManagerCmd::InterruptMultiAll {
                        multi_id: MultiSessionId(uuid),
                    },
                };
                let _ = self.deps.cmd_tx.send(cmd);
                Vec::new()
            }
            ClientMsg::RespondPermission {
                session_id,
                request_id,
                allow,
                enable_auto,
            } => {
                if let Ok(uuid) = session_id.parse::<Uuid>() {
                    let _ = self.deps.cmd_tx.send(ManagerCmd::RespondPermission {
                        session_id: SessionId(uuid),
                        request_id,
                        allow,
                        enable_auto,
                    });
                }
                Vec::new()
            }
            ClientMsg::ResumeBroadcasts { multi_id } => {
                if let Ok(uuid) = multi_id.parse::<Uuid>() {
                    let _ = self.deps.cmd_tx.send(ManagerCmd::ResumeMultiBroadcasts {
                        multi_id: MultiSessionId(uuid),
                    });
                }
                Vec::new()
            }
        }
    }

    fn send(&mut self, id: &str, kind: SessionKind, text: String, steer: bool) -> Vec<HostMsg> {
        let Ok(uuid) = id.parse::<Uuid>() else {
            return vec![error_event(id, kind, None, "unknown session")];
        };
        if text.trim().is_empty() {
            return Vec::new();
        }
        match kind {
            SessionKind::Single => {
                let sid = SessionId(uuid);
                let live = self.live.get(&sid);
                let streaming = live.is_some_and(|l| l.status == SessionStatus::Streaming);
                if streaming && !steer {
                    return vec![error_event(
                        id,
                        kind,
                        None,
                        "a turn is running: steer it or interrupt first",
                    )];
                }
                if live.is_none() {
                    let _ = self.deps.cmd_tx.send(ManagerCmd::Open { session_id: sid });
                }
                let _ = self.deps.cmd_tx.send(ManagerCmd::Send {
                    session_id: sid,
                    text,
                    message_id: Some(Uuid::new_v4()),
                    delivery: streaming.then_some(Delivery::Steered),
                    context: None,
                });
            }
            SessionKind::Multi => {
                let mid = MultiSessionId(uuid);
                if !self.multis.contains_key(&mid) {
                    let _ = self
                        .deps
                        .cmd_tx
                        .send(ManagerCmd::OpenMulti { multi_id: mid });
                }
                let _ = self.deps.cmd_tx.send(ManagerCmd::SendMulti {
                    multi_id: mid,
                    text,
                    steer,
                    context: None,
                });
            }
        }
        Vec::new()
    }

    // ---- app events ----

    /// Frames for the subscribed session, addressed as the client knows it.
    fn event_for(
        &self,
        sid: SessionId,
        delta: impl FnOnce(Option<String>) -> RemoteDelta,
    ) -> Vec<HostMsg> {
        let Some((sub, kind)) = self.subscribed else {
            return Vec::new();
        };
        let member_of = self.live.get(&sid).and_then(|l| l.member_of.as_ref());
        let (id, member) = match (kind, member_of) {
            (SessionKind::Single, None) if sub == sid.0 => (sub, None),
            (SessionKind::Multi, Some((mid, _))) if sub == mid.0 => (sub, Some(sid.0.to_string())),
            _ => return Vec::new(),
        };
        vec![HostMsg::SessionEvent {
            id: id.to_string(),
            kind,
            event: delta(member),
        }]
    }

    fn message_event(&mut self, sid: SessionId, message: RemoteMessage) -> Vec<HostMsg> {
        if self.skip.remove(&(sid.0, key(&message))) {
            return Vec::new();
        }
        // A prompt the snapshot did not hold starts a new turn: older keys can no longer match.
        if message.role == RemoteRole::User {
            self.skip.retain(|(s, _)| *s != sid.0);
        }
        self.event_for(sid, |member_id| RemoteDelta::MessageAdded {
            member_id,
            message,
        })
    }

    fn register_session(&mut self, s: &Session) {
        let mut live = Live::new(SessionStatus::Idle);
        if let (Some(mid), Some(handle)) = (s.multi_session_id, s.agent_handle.clone()) {
            live.member_of = Some((mid, handle));
        }
        self.live.entry(s.id).or_insert(live);
    }

    fn register_multi(&mut self, id: MultiSessionId, members: &[&Session]) {
        let entry = self.multis.entry(id).or_default();
        entry.members = members.iter().map(|s| s.id).collect();
        for s in members {
            self.register_session(s);
        }
        self.dirty = true;
    }

    pub fn on_event(&mut self, ev: AppEvent) -> Vec<HostMsg> {
        let AppEvent { session_id, kind } = ev;
        match (session_id, kind) {
            (Some(sid), AppEventKind::Status(status)) => {
                self.dirty = true;
                if status == SessionStatus::Closed {
                    let is_member = self.live.get(&sid).is_some_and(|l| l.member_of.is_some());
                    if is_member {
                        if let Some(l) = self.live.get_mut(&sid) {
                            l.status = status;
                        }
                    } else {
                        self.live.remove(&sid);
                    }
                    return Vec::new();
                }
                let Some(l) = self.live.get_mut(&sid) else {
                    return Vec::new();
                };
                let mut out = Vec::new();
                let cleared: Vec<_> = if status == SessionStatus::NeedsApproval {
                    Vec::new()
                } else {
                    std::mem::take(&mut l.pending)
                };
                l.status = status.clone();
                for p in cleared {
                    out.extend(
                        self.event_for(sid, |member_id| RemoteDelta::PermissionResolved {
                            member_id,
                            request_id: p.request_id,
                        }),
                    );
                }
                out.extend(self.event_for(sid, |member_id| RemoteDelta::StatusChanged {
                    member_id,
                    status: RemoteStatus::from(&status),
                }));
                out
            }
            (Some(sid), AppEventKind::Provider(p, at)) => self.on_provider(sid, p, at),
            (Some(sid), AppEventKind::UserMessage { message }) => {
                let m = remote_message(&message);
                self.message_event(sid, m)
            }
            (Some(sid), AppEventKind::MemberMessage(message)) => {
                let m = remote_message(&message);
                self.message_event(sid, m)
            }
            (Some(sid), AppEventKind::PermissionResolved { request_id, .. }) => {
                if let Some(l) = self.live.get_mut(&sid) {
                    l.pending.retain(|p| p.request_id != request_id);
                }
                self.dirty = true;
                self.event_for(sid, |member_id| RemoteDelta::PermissionResolved {
                    member_id,
                    request_id,
                })
            }
            (Some(sid), AppEventKind::Error(message)) => {
                self.event_for(sid, |member_id| RemoteDelta::Error { member_id, message })
            }
            (_, AppEventKind::SessionCreated(s)) => {
                self.register_session(&s);
                self.dirty = true;
                Vec::new()
            }
            (_, AppEventKind::SessionOpened { session, .. }) => {
                self.register_session(&session);
                self.dirty = true;
                Vec::new()
            }
            (_, AppEventKind::MultiCreated { multi, members }) => {
                let refs: Vec<&Session> = members.iter().collect();
                self.register_multi(multi.id, &refs);
                Vec::new()
            }
            (_, AppEventKind::MultiOpened { multi, members, .. }) => {
                let refs: Vec<&Session> = members.iter().map(|(s, _)| s).collect();
                self.register_multi(multi.id, &refs);
                Vec::new()
            }
            (_, AppEventKind::MultiPromoted { multi, members, .. }) => {
                let refs: Vec<&Session> = members.iter().map(|(s, _)| s).collect();
                self.register_multi(multi.id, &refs);
                Vec::new()
            }
            (_, AppEventKind::MultiClosed { multi_id })
            | (_, AppEventKind::MultiDeleted { multi_id }) => {
                if let Some(m) = self.multis.remove(&multi_id) {
                    for s in m.members {
                        self.live.remove(&s);
                    }
                }
                self.dirty = true;
                Vec::new()
            }
            (_, AppEventKind::SessionDeleted { session_id }) => {
                self.live.remove(&session_id);
                self.dirty = true;
                Vec::new()
            }
            (_, AppEventKind::MultiTeamMessage { multi_id, message }) => {
                self.dirty = true;
                if self.subscribed != Some((multi_id.0, SessionKind::Multi)) {
                    return Vec::new();
                }
                vec![HostMsg::SessionEvent {
                    id: multi_id.0.to_string(),
                    kind: SessionKind::Multi,
                    event: RemoteDelta::TeamMessageAdded {
                        message: remote_team_message(&message),
                    },
                }]
            }
            (
                _,
                AppEventKind::MultiBroadcastPaused {
                    multi_id,
                    paused,
                    hops,
                },
            ) => {
                if let Some(m) = self.multis.get_mut(&multi_id) {
                    m.paused = paused.then_some(hops);
                }
                if self.subscribed != Some((multi_id.0, SessionKind::Multi)) {
                    return Vec::new();
                }
                vec![HostMsg::SessionEvent {
                    id: multi_id.0.to_string(),
                    kind: SessionKind::Multi,
                    event: RemoteDelta::BroadcastPaused { paused, hops },
                }]
            }
            (_, AppEventKind::SessionStored | AppEventKind::MultiRenamed { .. })
            | (_, AppEventKind::SessionRewound { .. }) => {
                self.dirty = true;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn on_provider(
        &mut self,
        sid: SessionId,
        p: ProviderEvent,
        at: time::OffsetDateTime,
    ) -> Vec<HostMsg> {
        let Some(l) = self.live.get_mut(&sid) else {
            return Vec::new();
        };
        match p {
            ProviderEvent::TextDelta(delta) => {
                l.live_text.push_str(&delta);
                self.event_for(sid, |member_id| RemoteDelta::TextDelta { member_id, delta })
            }
            ProviderEvent::ThinkingProgress { estimated_tokens } => {
                l.live_text.clear();
                let tokens = u32::try_from(estimated_tokens).unwrap_or(u32::MAX);
                l.live_thinking = Some(tokens);
                self.event_for(sid, |member_id| RemoteDelta::ThinkingDelta {
                    member_id,
                    tokens,
                })
            }
            ProviderEvent::AssistantText { text } => {
                l.live_text.clear();
                l.live_thinking = None;
                self.message_event(sid, live_message(RemoteRole::Assistant, text, at))
            }
            ProviderEvent::ToolUse {
                tool_use_id,
                name,
                input_json,
            } => {
                l.live_text.clear();
                let mut m = live_message(RemoteRole::ToolCall, String::new(), at);
                // Typed text may be a password: the live frame carries what is stored.
                m.tool_payload = Some(if is_computer_call(&name, &input_json, true) {
                    l.computer_calls.insert(tool_use_id.clone());
                    stored_input(&input_json)
                } else {
                    input_json
                });
                m.tool_name = Some(name);
                m.tool_use_id = Some(tool_use_id);
                self.message_event(sid, m)
            }
            ProviderEvent::ToolResult {
                tool_use_id,
                output,
                is_error,
                structured_json,
            } => {
                // A `computer` result holds screenshots: only its cleaned text goes out.
                let computer = l.computer_calls.remove(&tool_use_id)
                    || holds_screenshot(&output, structured_json.as_deref());
                let (text, payload) = if computer {
                    (stored_output(&output), None)
                } else {
                    (output, structured_json)
                };
                let mut m = live_message(RemoteRole::ToolResult, text, at);
                m.tool_use_id = Some(tool_use_id);
                m.is_error = is_error;
                m.tool_payload = payload;
                self.message_event(sid, m)
            }
            ProviderEvent::PermissionRequest {
                request_id,
                tool_use_id: _,
                tool_name,
                input_json,
            } => {
                let request = RemotePermission {
                    request_id,
                    session_id: sid.0.to_string(),
                    summary: crate::chat::rich::tool_card::summary(&tool_name, &input_json),
                    tool_name,
                };
                l.pending.push(request.clone());
                self.dirty = true;
                self.event_for(sid, |member_id| RemoteDelta::PermissionRequested {
                    member_id,
                    request,
                })
            }
            ProviderEvent::TurnComplete { .. } => {
                l.live_text.clear();
                l.live_thinking = None;
                l.computer_calls.clear();
                self.skip.retain(|(s, _)| *s != sid.0);
                self.dirty = true;
                self.event_for(sid, |member_id| RemoteDelta::TurnComplete { member_id })
            }
            ProviderEvent::Error(message) => {
                self.event_for(sid, |member_id| RemoteDelta::Error { member_id, message })
            }
            // Started, Status, Quota (never sent), Subagent and Exited stay on the desktop.
            _ => Vec::new(),
        }
    }
}

fn error_event(id: &str, kind: SessionKind, member_id: Option<String>, message: &str) -> HostMsg {
    HostMsg::SessionEvent {
        id: id.into(),
        kind,
        event: RemoteDelta::Error {
            member_id,
            message: message.into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay() -> (Relay, SessionId, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("dir");
        let db = dir.path().join("xade.db");
        let writer = xade_store::StoreWriter::spawn(&db).expect("writer");
        let reader = StoreReader::open(&db).expect("reader");
        let (cmd_tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut relay = Relay::new(
            Deps {
                reader,
                writer,
                cmd_tx,
            },
            Seed::default(),
        );
        let sid = SessionId(Uuid::new_v4());
        relay.live.insert(sid, Live::new(SessionStatus::Idle));
        relay.subscribed = Some((sid.0, SessionKind::Single));
        (relay, sid, dir)
    }

    fn added(frames: Vec<HostMsg>) -> Vec<RemoteMessage> {
        frames
            .into_iter()
            .filter_map(|f| match f {
                HostMsg::SessionEvent {
                    event: RemoteDelta::MessageAdded { message, .. },
                    ..
                } => Some(message),
                _ => None,
            })
            .collect()
    }

    fn provider(r: &mut Relay, sid: SessionId, p: ProviderEvent) -> Vec<RemoteMessage> {
        added(r.on_event(AppEvent {
            session_id: Some(sid),
            kind: AppEventKind::Provider(p, time::OffsetDateTime::now_utc()),
        }))
    }

    #[test]
    fn live_computer_calls_never_carry_typed_text() {
        let (mut r, sid, _dir) = relay();
        let sent = provider(
            &mut r,
            sid,
            ProviderEvent::ToolUse {
                tool_use_id: "t1".into(),
                name: "mcp__computer__computer".into(),
                input_json: r#"{"action":"type","text":"hunter2"}"#.into(),
            },
        );
        let payload = sent[0].tool_payload.clone().unwrap_or_default();
        assert!(!payload.contains("hunter2"), "{payload}");
        assert!(payload.contains("[typed 7 chars]"), "{payload}");
        // A CLI that does not name the server is told apart by the input's shape.
        let sent = provider(
            &mut r,
            sid,
            ProviderEvent::ToolUse {
                tool_use_id: "t2".into(),
                name: "ui".into(),
                input_json: r#"{"action":"type","text":"s3cret"}"#.into(),
            },
        );
        assert!(!sent[0]
            .tool_payload
            .clone()
            .unwrap_or_default()
            .contains("s3cret"));
        // Other tools pass through untouched.
        let sent = provider(
            &mut r,
            sid,
            ProviderEvent::ToolUse {
                tool_use_id: "t3".into(),
                name: "bash".into(),
                input_json: r#"{"command":"ls"}"#.into(),
            },
        );
        assert_eq!(sent[0].tool_payload.as_deref(), Some(r#"{"command":"ls"}"#));
    }

    #[test]
    fn live_screenshots_are_cut_from_results() {
        let (mut r, sid, _dir) = relay();
        let data = "A".repeat(4000);
        provider(
            &mut r,
            sid,
            ProviderEvent::ToolUse {
                tool_use_id: "t1".into(),
                name: "mcp__computer__computer".into(),
                input_json: r#"{"action":"screenshot"}"#.into(),
            },
        );
        let sent = provider(
            &mut r,
            sid,
            ProviderEvent::ToolResult {
                tool_use_id: "t1".into(),
                output: format!("[screenshot 10x10] {data}"),
                is_error: false,
                structured_json: Some(r#"{"image/png":"AAAA"}"#.into()),
            },
        );
        assert!(!sent[0].text.contains(&data));
        assert!(sent[0].tool_payload.is_none());
        // A result that holds a screenshot is cut whatever its call was named.
        let sent = provider(
            &mut r,
            sid,
            ProviderEvent::ToolResult {
                tool_use_id: "other".into(),
                output: "ok".into(),
                is_error: false,
                structured_json: Some(r#"{"type":"image/png","data":"AAAA"}"#.into()),
            },
        );
        assert!(sent[0].tool_payload.is_none());
        // A plain result keeps its payload.
        let sent = provider(
            &mut r,
            sid,
            ProviderEvent::ToolResult {
                tool_use_id: "plain".into(),
                output: "fine".into(),
                is_error: false,
                structured_json: Some(r#"{"k":1}"#.into()),
            },
        );
        assert_eq!(sent[0].tool_payload.as_deref(), Some(r#"{"k":1}"#));
    }

    #[test]
    fn a_repeated_reply_after_an_idle_snapshot_is_not_dropped() {
        let (mut r, sid, _dir) = relay();
        // The snapshot's tail held "Done." and nothing echoes it: the session was idle.
        r.skip.insert((
            sid.0,
            key(&live_message(
                RemoteRole::Assistant,
                "Done.".into(),
                time::OffsetDateTime::now_utc(),
            )),
        ));
        let sent = provider(
            &mut r,
            sid,
            ProviderEvent::TurnComplete {
                usage: Default::default(),
                is_error: false,
                interrupted: false,
            },
        );
        assert!(sent.is_empty());
        let sent = provider(
            &mut r,
            sid,
            ProviderEvent::AssistantText {
                text: "Done.".into(),
            },
        );
        assert_eq!(sent.len(), 1, "the new reply must reach the phone");
    }

    #[test]
    fn a_new_prompt_clears_stale_keys_and_a_known_echo_is_still_skipped() {
        let (mut r, sid, _dir) = relay();
        let tool = live_message(
            RemoteRole::Assistant,
            "Done.".into(),
            time::OffsetDateTime::now_utc(),
        );
        r.skip.insert((sid.0, key(&tool)));
        // The echo of a message the snapshot held is skipped once.
        assert!(added(r.message_event(sid, tool.clone())).is_empty());
        assert_eq!(added(r.message_event(sid, tool.clone())).len(), 1);
        // A prompt the snapshot did not hold ends the stale keys.
        r.skip.insert((sid.0, key(&tool)));
        let mut user = live_message(
            RemoteRole::User,
            "next".into(),
            time::OffsetDateTime::now_utc(),
        );
        user.id = Uuid::new_v4().to_string();
        assert_eq!(added(r.message_event(sid, user)).len(), 1);
        assert_eq!(added(r.message_event(sid, tool)).len(), 1);
    }
}
