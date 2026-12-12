//! Rewind: putting a session back to just before one of its messages. The files the later turns
//! changed are restored from what each turn recorded (`chat::turn_files`), then the runtime
//! erases the messages and the provider's copy of them. Turn records live in memory only, so a
//! restart ends the chance to rewind older turns.

use super::*;
use crate::chat::turn_files::{
    apply_rewind, plan_rewind, read_state, RewindPlan, RewindReport, TurnChanges,
};

/// Rewind bookkeeping of one session.
#[derive(Default)]
pub struct RewindState {
    /// This run's finished turns, oldest first, ones that changed nothing too.
    pub log: Vec<TurnChanges>,
    /// The message that started the running turn.
    pub turn_prompt: Option<uuid::Uuid>,
    /// A send is waiting for the snapshot taken before it: later sends queue behind it.
    pub sending: bool,
    /// The rewind button of this message was clicked; the app opens the dialog.
    pub clicked: Option<uuid::Uuid>,
    /// A rewind is being planned, applied or erased.
    pub busy: bool,
    /// The turn that just ended is still being compared with its snapshot; a queued message
    /// waits for that, and starts from the snapshot it took.
    pub settling: bool,
}

impl SessionVm {
    /// The user messages that can be rewound to: those of tracked turns, while the session is
    /// idle and Xade's own.
    pub fn rewindable(&self) -> HashSet<uuid::Uuid> {
        let idle = self.status == SessionStatus::Idle && !self.rewind.busy && !self.rewind.sending;
        if !idle
            || self.session.origin != xade_core::SessionOrigin::Xade
            || self.session.multi_session_id.is_some()
        {
            return HashSet::new();
        }
        // Past the last turn with no record of its edits, rewinding would erase a turn's
        // messages and leave its edits in the files.
        let from = self
            .rewind
            .log
            .iter()
            .rposition(|t| t.untracked)
            .map_or(0, |gap| gap + 1);
        self.rewind.log[from..]
            .iter()
            .filter_map(|t| t.prompt_id)
            .collect()
    }
}

/// What sends need to take the working tree's snapshot before a turn starts.
pub struct PreSnap {
    pub rt: Handle,
    pub bridge: Bridge,
}

/// The longest a prompt waits for its snapshot. A slower one is dropped and the turn takes its
/// own once it starts, so a big repo never delays a send noticeably.
const SNAPSHOT_WAIT: Duration = Duration::from_millis(300);

/// The longest a queued prompt waits for the ended turn's comparison before going out anyway.
const COMPARE_WAIT: Duration = Duration::from_secs(10);

/// Sends `cmd` once the working tree has been snapshotted, so a fast edit cannot beat the
/// snapshot; while it waits, the session reads as busy.
pub fn send_after_snapshot(
    pre: &PreSnap,
    cmd_tx: &UnboundedSender<ManagerCmd>,
    vm: &mut SessionVm,
    cmd: ManagerCmd,
) {
    vm.rewind.sending = true;
    let (dir, bridge, cmd_tx, session) = (
        vm.cwd.clone(),
        pre.bridge.clone(),
        cmd_tx.clone(),
        vm.session.id,
    );
    pre.rt.spawn(async move {
        let snap = tokio::time::timeout(SNAPSHOT_WAIT, crate::chat::turn_files::snapshot(&dir));
        if let Ok(base) = snap.await {
            bridge.send(UiMsg::TurnBase {
                session,
                base,
                before_send: true,
            });
        }
        let _ = cmd_tx.send(cmd);
    });
}

/// A turn ended (finished, failed or stopped): compares the tree with the snapshot its start took,
/// and answers with `UiMsg::TurnFiles`. Without a snapshot the turn is logged as untracked.
pub fn finish_turn(vm: &mut SessionVm, rt: &Handle, bridge: &Bridge) {
    vm.turn_snapshotting = false;
    let prompt_id = vm.rewind.turn_prompt.take();
    let base = vm.turn_base.take();
    let anchor = vm.messages.last().map(|m| m.id);
    match (base, anchor) {
        (Some(base), Some(anchor)) => {
            vm.rewind.settling = true;
            let (dir, bridge, session) = (vm.cwd.clone(), bridge.clone(), vm.session.id);
            rt.spawn(async move {
                // A comparison that panics or hangs must not strand the queued prompts waiting
                // on it: the turn is logged as untracked and they go out without a base.
                let job =
                    tokio::spawn(async move { crate::chat::turn_files::since(&base, &dir).await });
                let done = tokio::time::timeout(COMPARE_WAIT, job).await;
                let (changes, next_base) = match done {
                    Ok(Ok((files, next_base))) => (
                        TurnChanges {
                            prompt_id,
                            files,
                            ..Default::default()
                        },
                        next_base,
                    ),
                    _ => (
                        TurnChanges {
                            prompt_id,
                            untracked: true,
                            ..Default::default()
                        },
                        None,
                    ),
                };
                bridge.send(UiMsg::TurnFiles {
                    session,
                    anchor,
                    changes,
                    next_base,
                });
            });
        }
        _ if prompt_id.is_some() => vm.rewind.log.push(TurnChanges {
            prompt_id,
            untracked: true,
            ..Default::default()
        }),
        _ => {}
    }
}

/// Sends the oldest queued message as a turn of its own. `base` is the snapshot the previous
/// turn ended with, if there is one: it is this turn's start too, so nothing is taken twice.
pub fn send_queued(
    vm: &mut SessionVm,
    base: Option<crate::chat::turn_files::Snapshot>,
    (rt, bridge, cmd_tx): (&Handle, &Bridge, &UnboundedSender<ManagerCmd>),
    context: Option<String>,
) {
    let Some(text) = vm.queued.pop_front() else {
        return;
    };
    let delivery = Some(Delivery::Queued);
    let message_id = push_user_message(vm, text.clone(), delivery);
    vm.error = None;
    let cmd = ManagerCmd::Send {
        message_id: Some(message_id),
        session_id: vm.session.id,
        text,
        delivery,
        context,
    };
    match base {
        Some(base) => {
            vm.turn_base = Some(base);
            vm.turn_snapshotting = true;
            let _ = cmd_tx.send(cmd);
        }
        None => {
            let pre = PreSnap {
                rt: rt.clone(),
                bridge: bridge.clone(),
            };
            send_after_snapshot(&pre, cmd_tx, vm, cmd);
        }
    }
}

/// The dialog's content: what rewinding to `message_id` would do.
pub struct PendingRewind {
    pub session: SessionId,
    pub message_id: uuid::Uuid,
    /// The user messages erased.
    pub erased: usize,
    pub plan: RewindPlan,
    /// The plan changed after the user first saw it.
    pub replanned: bool,
}

impl App {
    /// Starts the rewinds whose button was clicked this frame.
    pub(crate) fn start_clicked_rewinds(&mut self) {
        let clicked: Vec<(SessionId, uuid::Uuid)> = self
            .sessions
            .iter_mut()
            .filter_map(|(id, vm)| vm.rewind.clicked.take().map(|m| (*id, m)))
            .collect();
        for (id, message_id) in clicked {
            self.start_rewind(id, message_id);
        }
    }

    fn start_rewind(&mut self, id: SessionId, message_id: uuid::Uuid) {
        let Some(vm) = self.sessions.get_mut(&id) else {
            return;
        };
        if !vm.rewindable().contains(&message_id) || self.pending_rewind.is_some() {
            return;
        }
        let Some((turns, erased)) = turns_from(vm, message_id) else {
            return;
        };
        vm.rewind.busy = true;
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let plan = tokio::task::spawn_blocking(move || {
                let refs: Vec<&TurnChanges> = turns.iter().rev().collect();
                plan_rewind(&refs, read_state)
            })
            .await
            .unwrap_or_default();
            bridge.send(UiMsg::RewindPlanned {
                session: id,
                message_id,
                erased,
                plan,
                replanned: false,
            });
        });
    }

    pub(super) fn on_rewind_planned(&mut self, pending: PendingRewind) {
        if let Some(vm) = self.sessions.get_mut(&pending.session) {
            vm.rewind.busy = false;
            self.pending_rewind = Some(pending);
        }
    }

    pub(crate) fn cancel_rewind(&mut self) {
        self.pending_rewind = None;
    }

    /// Confirmed: plans again from the disk as it is now. If that finds files changed by
    /// something else that the dialog did not list, the dialog is shown again; otherwise the
    /// files are restored.
    pub(crate) fn confirm_rewind(&mut self) {
        let Some(pending) = self.pending_rewind.take() else {
            return;
        };
        let Some(vm) = self.sessions.get_mut(&pending.session) else {
            return;
        };
        // A turn may have started while the dialog was open.
        if !vm.rewindable().contains(&pending.message_id) {
            return;
        }
        let Some((turns, erased)) = turns_from(vm, pending.message_id) else {
            return;
        };
        vm.rewind.busy = true;
        let (bridge, id, message_id) = (self.bridge.clone(), pending.session, pending.message_id);
        let shown: HashSet<PathBuf> = pending
            .plan
            .external_edits()
            .into_iter()
            .map(Path::to_path_buf)
            .collect();
        self.rt.spawn(async move {
            let done = tokio::task::spawn_blocking(move || {
                let refs: Vec<&TurnChanges> = turns.iter().rev().collect();
                let fresh = plan_rewind(&refs, read_state);
                if fresh.external_edits().iter().any(|p| !shown.contains(*p)) {
                    return Err(fresh);
                }
                Ok(apply_rewind(&fresh))
            })
            .await;
            match done {
                Ok(Ok(report)) => bridge.send(UiMsg::RewindApplied {
                    session: id,
                    message_id,
                    report,
                }),
                Ok(Err(plan)) => bridge.send(UiMsg::RewindPlanned {
                    session: id,
                    message_id,
                    erased,
                    plan,
                    replanned: true,
                }),
                Err(e) => bridge.send(UiMsg::RewindApplied {
                    session: id,
                    message_id,
                    report: RewindReport {
                        restored: Vec::new(),
                        failed: vec![(PathBuf::new(), e.to_string())],
                    },
                }),
            }
        });
    }

    /// The files are back: erase the chat, unless some could not be restored.
    pub(super) fn on_rewind_applied(
        &mut self,
        id: SessionId,
        message_id: uuid::Uuid,
        report: RewindReport,
    ) {
        let t = &crate::i18n::t().app;
        if !report.failed.is_empty() {
            if let Some(vm) = self.sessions.get_mut(&id) {
                vm.rewind.busy = false;
            }
            let failed = report
                .failed
                .iter()
                .map(|(p, e)| format!("{} ({e})", p.display()))
                .collect::<Vec<_>>()
                .join(", ");
            self.report(ErrorReport::new(
                t.rewind_title,
                (t.rewind_apply_failed)(report.restored.len(), &failed),
            ));
            return;
        }
        self.rewinding.insert(id);
        let _ = self.cmd_tx.send(ManagerCmd::RewindSession {
            session_id: id,
            from_message_id: message_id,
        });
        if let Some(vm) = self.sessions.get(&id) {
            let dir = vm.cwd.clone();
            self.refresh_git(dir);
        }
    }

    pub(super) fn on_session_rewound(&mut self, id: SessionId, messages: Vec<Message>) {
        self.rewinding.remove(&id);
        let Some(vm) = self.sessions.get_mut(&id) else {
            return;
        };
        let kept: HashSet<uuid::Uuid> = messages.iter().map(|m| m.id).collect();
        vm.turn_files.retain(|anchor, _| kept.contains(anchor));
        vm.rewind
            .log
            .retain(|t| t.prompt_id.is_some_and(|p| kept.contains(&p)));
        vm.rewind.busy = false;
        vm.rewind.turn_prompt = None;
        if messages.is_empty() {
            vm.sent_model.clear();
        }
        vm.session.provider_session_id = None;
        vm.messages = messages;
        vm.changes = Default::default();
        vm.pending_permission = None;
        vm.live_text.clear();
        vm.pre_steer_assistant.clear();
        vm.diff = None;
        vm.error = None;
        vm.scroll_to_end = true;
        let dir = vm.cwd.clone();
        self.refresh_git(dir);
        self.refresh_cards();
    }

    pub(super) fn on_rewind_failed(&mut self, id: SessionId, error: String) {
        self.rewinding.remove(&id);
        if let Some(vm) = self.sessions.get_mut(&id) {
            vm.rewind.busy = false;
        }
        let t = &crate::i18n::t().app;
        self.report(ErrorReport::new(
            t.rewind_title,
            (t.rewind_history_failed)(&error),
        ));
    }
}

/// The turns from the one `message_id` started to the latest, oldest first, and how many user
/// messages they cover.
fn turns_from(vm: &SessionVm, message_id: uuid::Uuid) -> Option<(Vec<TurnChanges>, usize)> {
    let at = vm
        .rewind
        .log
        .iter()
        .position(|t| t.prompt_id == Some(message_id))?;
    let erased = vm
        .messages
        .iter()
        .skip_while(|m| m.id != message_id)
        .filter(|m| m.role == Role::User)
        .count();
    Some((vm.rewind.log[at..].to_vec(), erased))
}
