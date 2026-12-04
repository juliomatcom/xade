//! The model catalog and the one-shot `copilot --version` run.
//!
//! Copilot has no `models` subcommand, and a Free account's `session/new` advertises no `model`
//! option, so the catalog is the single `auto` entry (`--model auto` is the CLI's own default
//! routing). A paid plan's advertised models are not read in v1.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use xade_core::proc::LeadGroup;
use xade_core::ModelOption;

/// Id of the only offered model; the process never sets it (the CLI chooses).
pub const AUTO: &str = "auto";

pub fn catalog() -> Vec<ModelOption> {
    vec![ModelOption {
        id: AUTO.into(),
        label: "Auto".into(),
        description: String::new(),
        effort_levels: Vec::new(),
    }]
}

/// `GitHub Copilot CLI 1.0.121.` -> `1.0.121` (the banner ends in a full stop).
pub fn parse_version(stdout: &str) -> Option<String> {
    xade_core::proc::parse_cli_version(stdout).map(|v| v.trim_end_matches('.').to_string())
}

/// Outcome of one `copilot <args>` run.
#[derive(Debug)]
pub enum Fetch {
    Done {
        success: bool,
        stdout: String,
        stderr: String,
    },
    TimedOut,
    SpawnFailed(String),
}

/// Runs `copilot <args>` from `/` with stdin closed and a deadline. The child leads its own
/// process group so a timeout kills it along with anything it started.
pub fn run_copilot(binary: &Path, args: &[&str], timeout: Duration) -> Fetch {
    // Copilot reads project config from its cwd; ours is arbitrary.
    let mut child = match Command::new(binary)
        .args(args)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .lead_group()
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return Fetch::SpawnFailed(e.to_string()),
    };
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as _));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Ok(None) | Err(_) => {
                xade_core::proc::kill_group(child.id(), true);
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    match status {
        Some(st) => Fetch::Done {
            success: st.success(),
            stdout,
            stderr,
        },
        None => Fetch::TimedOut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_is_auto_only() {
        let m = catalog();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].id.as_str(), m[0].label.as_str()), ("auto", "Auto"));
        assert!(m[0].effort_levels.is_empty());
    }

    #[test]
    fn the_banner_version_loses_its_trailing_full_stop() {
        // Recorded on 1.0.121.
        assert_eq!(
            parse_version("GitHub Copilot CLI 1.0.121.\n"),
            Some("1.0.121".into())
        );
        assert_eq!(
            parse_version(
                "GitHub Copilot CLI 1.0.121.\nRun 'copilot update' to check for updates.\n"
            ),
            Some("1.0.121".into())
        );
        assert_eq!(parse_version("copilot v2.3.4"), Some("2.3.4".into()));
        assert_eq!(parse_version("no version here"), None);
    }
}
