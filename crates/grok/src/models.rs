//! The model list and sign-in state from `grok models`.
//!
//! The text is only read for what it says best: whether the CLI is signed in, the default model
//! and the model ids. Effort levels per model come from the live ACP `configOptions` instead (see
//! `process.rs`); until a session exists every model offers Low..XHigh.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use xade_core::proc::LeadGroup;

use xade_core::ModelOption;

/// What `grok models` says about the sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    SignedIn,
    SignedOut,
    /// Neither line was present (a failed run, a different CLI version).
    Unknown,
}

/// `You are logged in with grok.com.` / `You are not authenticated.`
pub fn auth_state(stdout: &str) -> Auth {
    let t = stdout.to_lowercase();
    if t.contains("not authenticated") || t.contains("not logged in") {
        Auth::SignedOut
    } else if t.contains("you are logged in") {
        Auth::SignedIn
    } else {
        Auth::Unknown
    }
}

/// `grok-4.7-build-fast` -> `Grok 4.7 Build Fast`.
fn label(id: &str) -> String {
    id.split('-')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parses the `Available models:` list of `grok models`: lines `  * <id> (default)` and `  - <id>`.
/// The default model comes first, the rest keep their order. Anything else is ignored.
pub fn parse_models(stdout: &str) -> Vec<ModelOption> {
    let mut default: Option<ModelOption> = None;
    let mut rest = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        let (marker, body) = match line.split_at_checked(1) {
            Some((m @ ("*" | "-"), body)) => (m, body.trim()),
            _ => continue,
        };
        let Some(id) = body.split_whitespace().next() else {
            continue;
        };
        let model = ModelOption {
            id: id.to_string(),
            label: label(id),
            description: String::new(),
            effort_levels: Vec::new(),
        };
        if marker == "*" && default.is_none() {
            default = Some(model);
        } else if !rest.iter().any(|m: &ModelOption| m.id == model.id) {
            rest.push(model);
        }
    }
    default.into_iter().chain(rest).collect()
}

/// Outcome of one `grok models` run.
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

/// Runs `grok models` (see [`run_grok`]).
pub fn run_models(binary: &Path, timeout: Duration) -> Fetch {
    run_grok(binary, &["models"], timeout)
}

/// Runs `grok <args>` from `/` with stdin closed and a deadline. The child leads its own process group so a
/// timeout kills it along with anything it started.
pub fn run_grok(binary: &Path, args: &[&str], timeout: Duration) -> Fetch {
    // Grok reads project `.grok/` config, hooks and plugins from its cwd; ours is arbitrary.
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

/// True when output reads like a missing login. Case-insensitive.
pub fn mentions_auth(text: &str) -> bool {
    let t = text.to_lowercase();
    ["auth", "sign in", "sign-in", "log in", "login"]
        .iter()
        .any(|k| t.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `grok models` listing in the shape of the recorded output.
    const SIGNED_IN: &str = "You are logged in with grok.com.

Default model: grok-4.7

Available models:
  * grok-4.7 (default)
  - grok-4.7-build-fast
  - grok-4.6
  - grok-4.5
";

    #[test]
    fn any_logged_in_host_counts_as_signed_in() {
        // Recorded on 2.0.9 [unified]; the host named after "with" is a label, not a sign-in method.
        let out = "You are logged in with cursor.com.\n\nDefault model: grok-4.7\n";
        assert_eq!(auth_state(out), Auth::SignedIn);
        assert_eq!(
            auth_state("You are not authenticated.\n\nDefault model: default\n"),
            Auth::SignedOut
        );
    }

    fn ids(models: &[ModelOption]) -> Vec<&str> {
        models.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn parses_the_recorded_model_list_default_first() {
        let m = parse_models(SIGNED_IN);
        assert_eq!(
            ids(&m),
            ["grok-4.7", "grok-4.7-build-fast", "grok-4.6", "grok-4.5"]
        );
        assert_eq!(m[0].label, "Grok 4.7");
        assert_eq!(m[1].label, "Grok 4.7 Build Fast");
        assert!(m[0].effort_levels.is_empty(), "no thinking levels on 2.x");
    }

    #[test]
    fn a_default_that_is_not_listed_first_still_leads() {
        let m = parse_models(
            "Available models:
  - a
  * b (default)
  - c
",
        );
        assert_eq!(ids(&m), ["b", "a", "c"]);
    }

    #[test]
    fn other_lines_and_duplicates_are_ignored() {
        let m = parse_models(
            "Default model: x
-
* 
- a
- a
not a model
",
        );
        assert_eq!(ids(&m), ["a"]);
        assert!(parse_models("").is_empty());
    }

    #[test]
    fn the_sign_in_line_is_read_case_insensitively() {
        assert_eq!(auth_state(SIGNED_IN), Auth::SignedIn);
        assert_eq!(
            auth_state("You are not authenticated.\n\nDefault model: x\n"),
            Auth::SignedOut
        );
        assert_eq!(auth_state("Error: network unreachable"), Auth::Unknown);
    }

    #[test]
    fn auth_hints_are_found_case_insensitively() {
        assert!(mentions_auth("Error: Please Sign In first"));
        assert!(mentions_auth("not authenticated"));
        assert!(!mentions_auth("network unreachable"));
    }
}
