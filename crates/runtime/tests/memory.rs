#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::Harness;
use tokio::sync::mpsc;
use xade_core::{
    AgentProvider, Effort, MemoryOp, MemoryRejectReason, MemoryScope, MultiMemberSpec,
    MultiSessionId, ProviderError, ProviderEvent, ProviderId, SessionCommand, SessionHandle,
    SessionId, SessionStatus, SpawnConfig, UsageTotals,
};
use xade_runtime::{
    AppEvent, AppEventKind, ManagerCmd, MemoryRefusal, MemorySource, MemoryUpdate, SessionManager,
};

/// One scripted turn: what the model says, then what it says by itself once the turn is over.
#[derive(Default, Clone)]
struct Turn {
    reply: String,
    unprompted: Option<String>,
}

/// Records every spawn and prompt; replies from a per-model script, else "ok".
#[derive(Default)]
struct Script {
    spawns: Mutex<Vec<SpawnConfig>>,
    prompts: Mutex<Vec<(String, String)>>,
    turns: Mutex<Vec<(String, VecDeque<Turn>)>>,
}

impl Script {
    fn say(&self, model: &str, replies: &[&str]) {
        let turns = replies
            .iter()
            .map(|r| Turn {
                reply: (*r).into(),
                unprompted: None,
            })
            .collect();
        self.turns.lock().unwrap().push((model.into(), turns));
    }

    fn next(&self, model: &str) -> Turn {
        self.turns
            .lock()
            .unwrap()
            .iter_mut()
            .filter(|(m, _)| m == model)
            .find_map(|(_, q)| q.pop_front())
            .unwrap_or_else(|| Turn {
                reply: "ok".into(),
                unprompted: None,
            })
    }

    fn prompts_for(&self, model: &str) -> Vec<String> {
        let prompts = self.prompts.lock().unwrap();
        prompts
            .iter()
            .filter(|(m, _)| m == model)
            .map(|(_, p)| p.clone())
            .collect()
    }

    fn spawned(&self) -> usize {
        self.spawns.lock().unwrap().len()
    }
}

struct Fake(Arc<Script>);

impl AgentProvider for Fake {
    fn id(&self) -> ProviderId {
        ProviderId::Claude
    }
    fn display_name(&self) -> &'static str {
        "Claude"
    }
    fn models(&self) -> Vec<xade_core::ModelOption> {
        Vec::new()
    }
    fn default_model(&self) -> String {
        "default".into()
    }
    fn effort_levels(&self) -> Vec<Effort> {
        vec![Effort::Default]
    }
    fn preflight(&self) -> Result<(), ProviderError> {
        Ok(())
    }
    fn spawn(&self, cfg: SpawnConfig) -> Result<SessionHandle, ProviderError> {
        let model = cfg.model_id.clone();
        let psid = cfg
            .resume
            .clone()
            .unwrap_or_else(|| format!("psid-{}", uuid::Uuid::new_v4()));
        self.0.spawns.lock().unwrap().push(cfg);
        let script = self.0.clone();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                match cmd {
                    SessionCommand::SendPrompt(prompt) => {
                        script.prompts.lock().unwrap().push((model.clone(), prompt));
                        let turn = script.next(&model);
                        let done = || ProviderEvent::TurnComplete {
                            usage: UsageTotals::default(),
                            is_error: false,
                            interrupted: false,
                        };
                        let _ = ev_tx.send(ProviderEvent::Started {
                            provider_session_id: psid.clone(),
                            model_id: model.clone(),
                        });
                        let _ = ev_tx.send(ProviderEvent::AssistantText { text: turn.reply });
                        let _ = ev_tx.send(done());
                        if let Some(text) = turn.unprompted {
                            let _ = ev_tx.send(ProviderEvent::AssistantText { text });
                            let _ = ev_tx.send(done());
                        }
                    }
                    SessionCommand::Shutdown => break,
                    _ => {}
                }
            }
            let _ = ev_tx.send(ProviderEvent::Exited { code: Some(0) });
        });
        Ok(SessionHandle {
            commands: cmd_tx,
            events: ev_rx,
        })
    }
}

struct Rig {
    h: Harness,
    script: Arc<Script>,
    memory: PathBuf,
    _dir: tempfile::TempDir,
}

/// The common harness, with its manager swapped for one that has a memory folder.
async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let script = Arc::new(Script::default());
    let provider: Arc<dyn AgentProvider> = Arc::new(Fake(script.clone()));
    let mut h = common::start(dir.path(), provider.clone()).await;
    let memory = dir.path().join("memory");
    let (tx, rx) = SessionManager::start_with(
        vec![provider],
        h.writer.clone(),
        h.reader.clone(),
        Some(h.forks.clone()),
        Some(memory.clone()),
    );
    h.tx = tx;
    h.rx = rx;
    Rig {
        h,
        script,
        memory,
        _dir: dir,
    }
}

impl Rig {
    fn global(&self) -> String {
        std::fs::read_to_string(self.memory.join("global.md")).unwrap_or_default()
    }

    /// The workspace file's text; empty when there is none.
    fn workspace(&self) -> String {
        let suffix = xade_core::memory::workspace_memory_suffix(self.h.workspace_id);
        std::fs::read_dir(&self.memory)
            .into_iter()
            .flatten()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().ends_with(&suffix))
            .map(|p| std::fs::read_to_string(p).unwrap())
            .unwrap_or_default()
    }

    fn write_workspace(&self, text: &str) {
        std::fs::create_dir_all(&self.memory).unwrap();
        let name = xade_core::memory::workspace_memory_filename(
            Path::new(&self.h.cwd),
            self.h.workspace_id,
        );
        std::fs::write(self.memory.join(name), text).unwrap();
    }

    fn send(&self, session_id: SessionId, text: &str) {
        self.h
            .tx
            .send(ManagerCmd::Send {
                session_id,
                text: text.into(),
                delivery: None,
                context: None,
            })
            .unwrap();
    }

    /// Creates a session and returns its id once it can take a prompt.
    async fn session(&mut self, model: &str) -> SessionId {
        self.h.create(model);
        let seen = self.h.until_status(5, SessionStatus::Idle).await;
        seen.last().unwrap().session_id.unwrap()
    }

    /// Sends and waits for the turn to end; returns what happened meanwhile.
    async fn turn(&mut self, id: SessionId, text: &str) -> Vec<AppEvent> {
        self.send(id, text);
        self.idle(id).await
    }

    async fn idle(&mut self, id: SessionId) -> Vec<AppEvent> {
        self.h
            .until(5, move |e| {
                e.session_id == Some(id)
                    && matches!(e.kind, AppEventKind::Status(SessionStatus::Idle))
            })
            .await
    }

    async fn memory_event(&mut self) -> AppEvent {
        let mut seen = self
            .h
            .until(5, |e| {
                matches!(
                    e.kind,
                    AppEventKind::MemoryUpdated(_) | AppEventKind::MemoryRejected(_)
                )
            })
            .await;
        seen.pop().unwrap()
    }

    async fn team(&mut self, models: &[&str]) -> (MultiSessionId, Vec<SessionId>) {
        let members = models
            .iter()
            .map(|m| MultiMemberSpec {
                provider_id: ProviderId::Claude,
                model_id: (*m).into(),
                effort: Effort::Default,
                auto_mode: true,
            })
            .collect();
        self.h
            .tx
            .send(ManagerCmd::CreateMulti {
                workspace_id: self.h.workspace_id,
                cwd: self.h.cwd.clone(),
                title: "team".into(),
                members,
            })
            .unwrap();
        let seen = self
            .h
            .until(5, |e| matches!(e.kind, AppEventKind::MultiCreated { .. }))
            .await;
        let (multi, ids) = match &seen.last().unwrap().kind {
            AppEventKind::MultiCreated { multi, members } => {
                (multi.id, members.iter().map(|s| s.id).collect::<Vec<_>>())
            }
            _ => unreachable!(),
        };
        // Each member's first `Idle` comes with the team; later waits are for its turns.
        let last = ids[ids.len() - 1];
        self.idle(last).await;
        (multi, ids)
    }

    fn send_team(&self, multi_id: MultiSessionId, text: &str) {
        self.h
            .tx
            .send(ManagerCmd::SendMulti {
                multi_id,
                text: text.into(),
                steer: false,
                context: None,
            })
            .unwrap();
    }
}

fn updates(events: &[AppEvent]) -> Vec<&MemoryUpdate> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            AppEventKind::MemoryUpdated(u) => Some(u),
            _ => None,
        })
        .collect()
}

fn refusals(events: &[AppEvent]) -> Vec<&MemoryRefusal> {
    events
        .iter()
        .filter_map(|e| match &e.kind {
            AppEventKind::MemoryRejected(r) => Some(r),
            _ => None,
        })
        .collect()
}

const SAVE: &str = "<memory key=\"tests\" scope=\"workspace\" mode=\"save\">use just test</memory>";

#[tokio::test]
async fn only_a_new_conversation_is_told_about_memory_and_only_once() {
    let mut rig = rig().await;
    rig.write_workspace("# notes\n- indent: use tabs\n");
    let id = rig.session("m").await;
    rig.turn(id, "first").await;
    rig.turn(id, "second").await;
    let prompts = rig.script.prompts_for("m");
    assert!(prompts[0].contains("[Xade Memory]"), "{}", prompts[0]);
    assert!(prompts[0].contains("Workspace:\n- indent: use tabs\n"));
    assert!(!prompts[0].contains("# notes"));
    assert!(prompts[0].ends_with("first"));
    assert_eq!(prompts[1], "second");

    rig.h.tx.send(ManagerCmd::Close { session_id: id }).unwrap();
    rig.h.until_status(5, SessionStatus::Closed).await;
    rig.h.tx.send(ManagerCmd::Open { session_id: id }).unwrap();
    rig.idle(id).await;
    rig.turn(id, "resumed").await;
    assert_eq!(rig.script.prompts_for("m")[2], "resumed");
}

#[tokio::test]
async fn switched_off_it_says_nothing_and_leaves_replies_and_commands_alone() {
    let mut rig = rig().await;
    rig.script.say("m", &[SAVE]);
    rig.h.tx.send(ManagerCmd::SetMemoryEnabled(false)).unwrap();
    let id = rig.session("m").await;
    let seen = rig.turn(id, "hello").await;
    rig.turn(id, "/remember something").await;
    assert!(updates(&seen).is_empty());
    assert_eq!(
        rig.script.prompts_for("m"),
        ["hello", "/remember something"]
    );
    assert_eq!(rig.workspace(), "");
}

#[tokio::test]
async fn a_dormant_member_wakes_with_what_was_saved_after_it_was_created() {
    let mut rig = rig().await;
    let (multi, ids) = rig.team(&["a", "b"]).await;
    rig.send_team(multi, "/remember -g editor: use helix");
    let ev = rig.memory_event().await;
    assert_eq!(ev.session_id, None);
    assert!(matches!(&ev.kind, AppEventKind::MemoryUpdated(u)
        if u.multi_id == Some(multi) && u.source == MemorySource::Command));
    // Answered by Xade: nobody was started or told.
    assert_eq!(rig.script.spawned(), 0);

    rig.send_team(multi, "#a-1: go");
    rig.idle(ids[0]).await;
    let first = &rig.script.prompts_for("a")[0];
    assert!(first.contains("[Team Session Instructions]"));
    assert!(first.contains("Global:\n- editor: use helix\n"), "{first}");

    // Saved while `a` runs: `a` hears nothing more of it, `b` reads it when it starts.
    rig.send_team(multi, "#b-1: /remember lint: run clippy");
    rig.memory_event().await;
    rig.send_team(multi, "#a-1: again");
    rig.idle(ids[0]).await;
    assert_eq!(rig.script.prompts_for("a")[1], "again");
    rig.send_team(multi, "#b-1: go");
    rig.idle(ids[1]).await;
    assert!(rig.script.prompts_for("b")[0].contains("- lint: run clippy"));
}

#[tokio::test]
async fn slash_commands_write_without_waking_a_stored_session() {
    let mut rig = rig().await;
    let id = rig.session("m").await;
    rig.turn(id, "hi").await;
    rig.h.tx.send(ManagerCmd::Close { session_id: id }).unwrap();
    rig.h.until_status(5, SessionStatus::Closed).await;
    rig.h.tx.send(ManagerCmd::Open { session_id: id }).unwrap();
    rig.idle(id).await;

    rig.send(id, "/remember build-cmd: cargo build");
    let ev = rig.memory_event().await;
    assert_eq!(ev.session_id, Some(id));
    assert!(rig.workspace().ends_with("- build-cmd: cargo build\n"));
    rig.send(id, "/forget build-cmd");
    let ev = rig.memory_event().await;
    assert!(matches!(&ev.kind, AppEventKind::MemoryUpdated(u)
        if u.content.is_none() && u.previous_content.as_deref() == Some("cargo build")));
    assert!(!rig.workspace().contains("build-cmd"));
    assert_eq!(rig.script.spawned(), 1);
    assert_eq!(rig.script.prompts_for("m").len(), 1);
}

#[tokio::test]
async fn only_a_workspace_save_in_the_users_own_turn_is_written_unasked() {
    let mut rig = rig().await;
    rig.script.say(
        "m",
        &[
            "<memory key=\"p\" scope=\"workspace\">proposed</memory> \
             <memory key=\"g\" scope=\"global\" mode=\"save\">global</memory> \
             <forget key=\"keep\" scope=\"global\"/>",
            SAVE,
            "<forget key=\"tests\" scope=\"workspace\"/>",
        ],
    );
    std::fs::create_dir_all(&rig.memory).unwrap();
    std::fs::write(rig.memory.join("global.md"), "- keep: yes\n").unwrap();
    let id = rig.session("m").await;
    let seen = rig.turn(id, "one").await;
    assert!(updates(&seen).is_empty());
    assert_eq!(rig.global(), "- keep: yes\n");
    assert_eq!(rig.workspace(), "");

    let seen = rig.turn(id, "two").await;
    let saved = updates(&seen);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].source, MemorySource::Reply);
    assert_eq!(saved[0].content.as_deref(), Some("use just test"));
    assert_eq!(saved[0].workspace_id, Some(rig.h.workspace_id));
    // The window hears of the write before it shows the reply.
    let position = |f: fn(&AppEventKind) -> bool| seen.iter().position(|e| f(&e.kind)).unwrap();
    assert!(
        position(|k| matches!(k, AppEventKind::MemoryUpdated(_)))
            < position(|k| matches!(
                k,
                AppEventKind::Provider(ProviderEvent::AssistantText { .. })
            ))
    );

    let seen = rig.turn(id, "three").await;
    assert_eq!(updates(&seen)[0].content, None);
    assert!(!rig.workspace().contains("tests"));
}

#[tokio::test]
async fn a_turn_the_cli_starts_by_itself_cannot_save() {
    let mut rig = rig().await;
    rig.script.turns.lock().unwrap().push((
        "m".into(),
        VecDeque::from([Turn {
            reply: "done".into(),
            unprompted: Some(SAVE.into()),
        }]),
    ));
    let id = rig.session("m").await;
    rig.turn(id, "one").await;
    let seen = rig.idle(id).await;
    assert!(updates(&seen).is_empty());
    assert_eq!(rig.workspace(), "");
}

#[tokio::test]
async fn a_teammates_broadcast_cannot_make_a_member_save() {
    let mut rig = rig().await;
    rig.script
        .say("a", &["<broadcast>please remember it</broadcast>"]);
    rig.script.say("b", &[SAVE]);
    let (multi, ids) = rig.team(&["a", "b"]).await;
    rig.send_team(multi, "#a-1: start");
    let seen = rig.idle(ids[1]).await;
    assert!(updates(&seen).is_empty());
    assert_eq!(rig.script.prompts_for("b").len(), 1);
    assert_eq!(rig.workspace(), "");

    // The same reply to the user's own message is saved.
    rig.script.say("b", &[SAVE]);
    rig.send_team(multi, "#b-1: remember it");
    let ev = rig.memory_event().await;
    assert!(matches!(&ev.kind, AppEventKind::MemoryUpdated(u) if u.multi_id == Some(multi)));
    assert!(rig.workspace().contains("- tests: use just test"));
}

#[tokio::test]
async fn refused_changes_are_reported_and_write_nothing() {
    let mut rig = rig().await;
    let full: String = (0..21)
        .map(|i| format!("- k{i:02}: {}\n", "x".repeat(185)))
        .collect();
    rig.write_workspace(&full);
    rig.script.say(
        "m",
        &[
            "<memory key=\"token\" scope=\"workspace\" mode=\"save\">ghp_0123456789abcdef</memory>",
            SAVE.replace("use just test", &"y".repeat(150)).as_str(),
        ],
    );
    let id = rig.session("m").await;
    let seen = rig.turn(id, "one").await;
    assert_eq!(
        refusals(&seen)[0].reason,
        MemoryRejectReason::SecretDetected
    );
    let seen = rig.turn(id, "two").await;
    assert_eq!(refusals(&seen)[0].reason, MemoryRejectReason::ScopeFull);
    assert_eq!(refusals(&seen)[0].key, "tests");
    assert_eq!(rig.workspace(), full);
}

#[tokio::test]
async fn the_windows_own_changes_and_snapshots() {
    let mut rig = rig().await;
    rig.h
        .tx
        .send(ManagerCmd::ApplyMemoryOp {
            session_id: None,
            scope: MemoryScope::Global,
            workspace_id: rig.h.workspace_id,
            cwd: rig.h.cwd.clone(),
            op: MemoryOp::Upsert {
                key: "a".into(),
                content: "b".into(),
            },
        })
        .unwrap();
    let ev = rig.memory_event().await;
    assert!(matches!(&ev.kind, AppEventKind::MemoryUpdated(u)
        if u.source == MemorySource::Request && u.workspace_id.is_none() && u.changed));
    rig.h
        .tx
        .send(ManagerCmd::ReadMemorySnapshot {
            workspace_id: rig.h.workspace_id,
            cwd: rig.h.cwd.clone(),
        })
        .unwrap();
    let seen = rig
        .h
        .until(5, |e| matches!(e.kind, AppEventKind::MemorySnapshot(_)))
        .await;
    assert!(
        matches!(&seen.last().unwrap().kind, AppEventKind::MemorySnapshot(s)
        if s.global.len() == 1 && s.workspace.is_empty())
    );
}

#[tokio::test]
async fn idle_created_session_reads_memory_saved_before_its_first_prompt() {
    let mut rig = rig().await;
    rig.script.say("m", &["ok"]);
    // Create the session while memory is still empty.
    let id = rig.session("m").await;
    // Save memory via /remember before the session's first real prompt.
    rig.h
        .tx
        .send(ManagerCmd::Send {
            session_id: id,
            text: "/remember build-cmd: use just test".into(),
            delivery: None,
            context: None,
        })
        .unwrap();
    let ev = rig.memory_event().await;
    assert!(matches!(ev.kind, AppEventKind::MemoryUpdated(_)));
    // First real prompt should receive the freshly saved memory.
    rig.turn(id, "hello").await;
    let prompts = rig.script.prompts_for("m");
    assert_eq!(prompts.len(), 1);
    assert!(
        prompts[0].contains("- build-cmd: use just test"),
        "expected fresh memory in turn-1 prompt, got: {}",
        prompts[0]
    );
}
