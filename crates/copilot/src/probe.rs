//! The preflight catalog probe: one short `copilot --acp` run that opens a session only to read
//! the `configOptions` it advertises, then closes it. No prompt is sent, so no premium request is
//! spent.
//!
//! `session/new` writes a session folder, so the probe runs with `COPILOT_HOME` and its cwd in a
//! temp dir that is removed afterwards: the user's `~/.copilot` never sees it. Sign-in still
//! resolves (the system keychain or `gh auth token`). A user signed in only through a token in
//! `~/.copilot` reads as signed out here; their catalog comes from the first live session.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use xade_acp::rpc::{self, Incoming, RpcError};
use xade_core::proc::LeadGroup;

use crate::models::{model_option, option_id, Catalog};
use crate::process::APPROVAL_ENV;

/// What one probe found.
#[derive(Debug, PartialEq, Eq)]
pub enum Probe {
    /// The advertised models, each with the effort levels advertised while it was current.
    Catalog(Catalog),
    /// Signed in, but no `model` option (a Free plan).
    NoModels,
    /// `session/new` asked for sign-in.
    NotSignedIn,
    Failed(String),
}

/// Runs the probe within `budget`. Per-model effort reads stop when the budget runs out; the
/// models not reached keep no levels.
pub fn probe(binary: &Path, budget: Duration) -> Probe {
    let tmp = match tempfile::Builder::new()
        .prefix("xade-copilot-probe")
        .tempdir()
    {
        Ok(t) => t,
        Err(e) => return Probe::Failed(format!("temp dir: {e}")),
    };
    let (home, cwd) = (tmp.path().join("home"), tmp.path().join("cwd"));
    for d in [&home, &cwd] {
        if let Err(e) = std::fs::create_dir_all(d) {
            return Probe::Failed(format!("temp dir: {e}"));
        }
    }
    let mut command = Command::new(binary);
    command
        .arg("--acp")
        .current_dir(&cwd)
        .env("COPILOT_HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for var in APPROVAL_ENV {
        command.env_remove(var);
    }
    let mut child = match command.lead_group().spawn() {
        Ok(c) => c,
        Err(e) => return Probe::Failed(format!("spawn: {e}")),
    };
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        stop(&mut child);
        return Probe::Failed("child stdio unavailable".into());
    };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut conv = Conversation {
        stdin: Some(stdin),
        lines: rx,
        next_id: 1,
        deadline: Instant::now() + budget,
    };
    let found = conv.run(&cwd);
    conv.stdin = None;
    stop(&mut child);
    // The temp dir goes only after the child (and its group) are gone.
    drop(tmp);
    found
}

/// Closes stdin (already dropped by the caller), gives the child a moment to leave, then kills
/// its group.
fn stop(child: &mut Child) {
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    xade_core::proc::kill_group(child.id(), true);
    let _ = child.kill();
    let _ = child.wait();
}

struct Conversation {
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next_id: u64,
    deadline: Instant,
}

enum CallError {
    Rpc(RpcError),
    /// Timed out, or the child went away.
    Gone(String),
}

impl Conversation {
    fn run(&mut self, cwd: &Path) -> Probe {
        let init = json!({
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": {"readTextFile": false, "writeTextFile": false},
                "terminal": false,
                "_meta": {"github.com/copilot": {"interactive": true}},
            },
            "clientInfo": {"name": "xade", "version": env!("CARGO_PKG_VERSION")},
        });
        match self.call("initialize", init) {
            Ok(r) if r.get("protocolVersion").and_then(Value::as_u64) == Some(1) => {}
            Ok(_) => return Probe::Failed("unsupported ACP version".into()),
            Err(e) => return failed("initialize", e),
        }
        let cwd = cwd.to_string_lossy();
        let session = match self.call("session/new", json!({"cwd": cwd, "mcpServers": []})) {
            Ok(r) => r,
            Err(CallError::Rpc(e))
                if e.code == -32000 || e.message.to_lowercase().contains("auth") =>
            {
                return Probe::NotSignedIn
            }
            Err(e) => return failed("session/new", e),
        };
        let options = session.get("configOptions").cloned().unwrap_or(Value::Null);
        let Some(mut catalog) = Catalog::from_options(&options) else {
            return Probe::NoModels;
        };
        if let Some(sid) = session.get("sessionId").and_then(Value::as_str) {
            // Best effort, and skipped once copilot stopped answering: the temp home goes anyway.
            if self.read_levels(sid, &options, &mut catalog) {
                let _ = self.call("session/close", json!({"sessionId": sid}));
            }
        }
        Probe::Catalog(catalog)
    }

    /// Makes each other model current in turn and reads the effort levels it advertises. False
    /// when copilot stopped answering (timed out or exited).
    fn read_levels(&mut self, sid: &str, options: &Value, catalog: &mut Catalog) -> bool {
        let Some(config_id) = model_option(options).and_then(option_id).map(String::from) else {
            return true;
        };
        let current = catalog.default_model.clone();
        let others: Vec<String> = catalog
            .models
            .iter()
            .map(|m| m.id.clone())
            .filter(|id| Some(id) != current.as_ref())
            .collect();
        for model in others {
            let params = json!({"sessionId": sid, "configId": config_id, "value": model});
            match self.call("session/set_config_option", params) {
                Ok(r) => {
                    if let Some(opts) = r.get("configOptions") {
                        catalog.set_levels(&model, opts);
                    }
                }
                Err(CallError::Rpc(e)) => {
                    tracing::debug!(model, error = %e.message, "copilot probe: model not settable")
                }
                Err(CallError::Gone(why)) => {
                    tracing::debug!(why, "copilot probe stopped reading effort levels");
                    return false;
                }
            }
        }
        true
    }

    /// Sends one request and waits for its answer; requests from copilot are refused so it never
    /// blocks, notifications are skipped.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        let id = self.next_id;
        self.next_id += 1;
        self.write(&rpc::request(id, method, params))?;
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(l) => l,
                Err(RecvTimeoutError::Timeout) => {
                    return Err(CallError::Gone(format!("{method} timed out")))
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(CallError::Gone(format!("copilot exited during {method}")))
                }
            };
            match rpc::parse_line(&line) {
                Some(Incoming::Response { id: got, result }) if got.as_u64() == Some(id) => {
                    return result.map_err(CallError::Rpc)
                }
                Some(Incoming::Request { id: req, .. }) => {
                    self.write(&rpc::method_not_found(&req))?;
                }
                _ => {}
            }
        }
    }

    fn write(&mut self, line: &str) -> Result<(), CallError> {
        let w = self
            .stdin
            .as_mut()
            .ok_or_else(|| CallError::Gone("stdin closed".into()))?;
        w.write_all(line.as_bytes())
            .and_then(|()| w.flush())
            .map_err(|e| CallError::Gone(format!("write: {e}")))
    }
}

fn failed(what: &str, e: CallError) -> Probe {
    Probe::Failed(match e {
        CallError::Rpc(e) => format!("{what}: {}", e.message),
        CallError::Gone(why) => why,
    })
}
