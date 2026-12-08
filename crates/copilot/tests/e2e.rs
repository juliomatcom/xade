//! End-to-end tests against the real `copilot`. Each spends a premium request of the user's
//! monthly quota, so each is `#[ignore]` and also skips unless `XADE_E2E_COPILOT=1`:
//!
//! `XADE_E2E_COPILOT=1 cargo test -p xade-copilot --test e2e -- --ignored --test-threads=1`
//!
//! Every test runs in a fresh temp dir with model `auto`. Copilot has no command to delete a
//! session, so each run leaves its conversation in `~/.copilot/session-state`.

#![allow(clippy::expect_used)]

use std::time::Duration;

use tokio::time::timeout;
use xade_copilot::CopilotProvider;
use xade_core::{AgentProvider, Effort, ProviderEvent, SessionCommand, SessionHandle, SpawnConfig};

const WAIT: Duration = Duration::from_secs(180);

fn enabled() -> bool {
    std::env::var("XADE_E2E_COPILOT").is_ok_and(|v| v == "1")
}

macro_rules! e2e {
    () => {
        if !enabled() {
            eprintln!("skipped: set XADE_E2E_COPILOT=1");
            return;
        }
    };
}

fn spawn(provider: &CopilotProvider, dir: &std::path::Path, auto: bool) -> SessionHandle {
    provider
        .spawn(SpawnConfig {
            cwd: dir.to_path_buf(),
            model_id: "auto".into(),
            effort: Effort::Default,
            auto_mode: auto,
            resume: None,
            computer_use: None,
        })
        .expect("spawn")
}

async fn until(h: &mut SessionHandle, stop: impl Fn(&ProviderEvent) -> bool) -> Vec<ProviderEvent> {
    let mut out = Vec::new();
    let res = timeout(WAIT, async {
        while let Some(ev) = h.events.recv().await {
            let done = stop(&ev);
            out.push(ev);
            if done {
                return true;
            }
        }
        false
    })
    .await;
    assert!(res == Ok(true), "no matching event ({res:?}); got {out:?}");
    out
}

fn is_turn(e: &ProviderEvent) -> bool {
    matches!(e, ProviderEvent::TurnComplete { .. })
}

fn send(h: &SessionHandle, c: SessionCommand) {
    h.commands.send(c).expect("send");
}

async fn shutdown(h: &mut SessionHandle) {
    send(h, SessionCommand::Shutdown);
    let evs = until(h, |e| matches!(e, ProviderEvent::Exited { .. })).await;
    assert!(
        matches!(evs.last(), Some(ProviderEvent::Exited { code: Some(0) })),
        "{evs:?}"
    );
}

#[tokio::test]
#[ignore = "spends Copilot quota; set XADE_E2E_COPILOT=1"]
async fn a_prompt_streams_an_answer_and_completes() {
    e2e!();
    let provider = CopilotProvider::new();
    provider.preflight().expect("copilot is installed");
    assert!(provider.cli_version().is_some());
    let dir = tempfile::tempdir().expect("tempdir");
    let mut h = spawn(&provider, dir.path(), false);
    send(
        &h,
        SessionCommand::SendPrompt("Reply with exactly: ok".into()),
    );
    let evs = until(&mut h, is_turn).await;
    assert!(
        matches!(&evs[0], ProviderEvent::Started { provider_session_id, .. } if !provider_session_id.is_empty()),
        "{evs:?}"
    );
    assert!(evs
        .iter()
        .any(|e| matches!(e, ProviderEvent::AssistantText { text } if !text.is_empty())));
    assert!(matches!(
        evs.last(),
        Some(ProviderEvent::TurnComplete {
            is_error: false,
            interrupted: false,
            ..
        })
    ));
    shutdown(&mut h).await;
}

/// The permission gate holds even with `COPILOT_ALLOW_ALL=1` in the app's environment: Xade
/// removes it from the child, and pins `allow_all=off`. With it, `touch` would run unasked.
#[tokio::test]
#[ignore = "spends Copilot quota; set XADE_E2E_COPILOT=1"]
async fn manual_mode_asks_before_a_shell_command_even_with_allow_all_in_the_environment() {
    e2e!();
    std::env::set_var("COPILOT_ALLOW_ALL", "1");
    let provider = CopilotProvider::new();
    provider.preflight().expect("copilot is installed");
    let dir = tempfile::tempdir().expect("tempdir");
    let mut h = spawn(&provider, dir.path(), false);
    send(
        &h,
        SessionCommand::SendPrompt(
            "Use your shell tool to run `touch denied.txt`. If it is denied, reply DENIED.".into(),
        ),
    );
    let evs = until(&mut h, |e| {
        matches!(e, ProviderEvent::PermissionRequest { .. })
    })
    .await;
    assert!(
        matches!(evs.last(), Some(ProviderEvent::PermissionRequest { tool_name, .. }) if tool_name == "Bash"),
        "{evs:?}"
    );
    let Some(ProviderEvent::PermissionRequest { request_id, .. }) = evs.last() else {
        unreachable!("asserted above");
    };
    send(
        &h,
        SessionCommand::RespondPermission {
            request_id: request_id.clone(),
            allow: false,
        },
    );
    until(&mut h, is_turn).await;
    assert!(
        !dir.path().join("denied.txt").exists(),
        "the rejected command ran"
    );
    shutdown(&mut h).await;
}
