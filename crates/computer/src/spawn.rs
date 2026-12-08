//! Every `cua-driver` command line, built in one place: telemetry and update checks are off on
//! each, and the cursor overlay is off on macOS and Linux.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use xade_core::proc::LeadGroup;

use crate::install::Driver;

const ENV: [(&str, &str); 2] = [
    ("CUA_DRIVER_RS_TELEMETRY_ENABLED", "0"),
    ("CUA_DRIVER_RS_UPDATE_CHECK", "0"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Linux,
    Windows,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }
}

#[derive(Debug)]
pub(crate) struct Invocation {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

impl Invocation {
    fn driver(driver: &Driver, args: Vec<OsString>) -> Self {
        let prefix = driver.prefix.iter().map(OsString::from);
        Invocation {
            program: driver.program.clone(),
            args: prefix.chain(args).collect(),
        }
    }

    /// A command with silent stdio; the caller opens what it needs.
    pub fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args)
            .envs(ENV)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .lead_group();
        cmd
    }
}

fn words(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

fn overlay_flag(platform: Platform, args: &mut Vec<OsString>) {
    if platform != Platform::Windows {
        args.push("--no-overlay".into());
    }
}

/// `open` does not pass our environment on, so it is given explicitly.
fn open_with_env() -> Vec<OsString> {
    let mut args = words(&["-n", "-g"]);
    for (name, value) in ENV {
        args.push("--env".into());
        args.push(format!("{name}={value}").into());
    }
    args
}

/// The private daemon. It exits when its stdin ends: the pipe we hold, or on macOS (launched
/// through the app) the FIFO at `liveness`.
pub(crate) fn serve(
    platform: Platform,
    driver: &Driver,
    socket: &str,
    liveness: Option<&Path>,
) -> Invocation {
    let mut serve = words(&["serve", "--embedded", "--parent-liveness-stdio", "--socket"]);
    serve.push(socket.into());
    // The user already approves each call at the provider (Auto off); the driver refuses
    // `unrestricted` without the acknowledgement flag.
    serve.extend(words(&[
        "--no-permissions-gate",
        "--permission-mode",
        "unrestricted",
        "--dangerously-bypass-approvals",
    ]));
    overlay_flag(platform, &mut serve);
    match (&driver.app, liveness) {
        (Some(app), Some(fifo)) => {
            let mut args = open_with_env();
            args.extend(["--stdin".into(), fifo.into(), "-a".into(), app.into()]);
            args.push("--args".into());
            args.extend(serve);
            Invocation {
                program: "/usr/bin/open".into(),
                args,
            }
        }
        _ => Invocation::driver(driver, serve),
    }
}

/// The long-lived MCP client of that daemon.
pub(crate) fn mcp(platform: Platform, driver: &Driver, socket: &str) -> Invocation {
    let mut args = words(&["mcp", "--embedded", "--socket"]);
    args.push(socket.into());
    overlay_flag(platform, &mut args);
    Invocation::driver(driver, args)
}

pub(crate) fn status(driver: &Driver, socket: &str) -> Invocation {
    Invocation::driver(
        driver,
        vec!["status".into(), "--socket".into(), socket.into()],
    )
}

pub(crate) fn stop(driver: &Driver, socket: &str) -> Invocation {
    Invocation::driver(
        driver,
        vec!["stop".into(), "--socket".into(), socket.into()],
    )
}

/// A fresh instance of the app that reports its own macOS permissions into `result`, raising
/// the system prompt for a missing one when `prompt` is set. Internal to the pinned release.
pub(crate) fn permissions(app: &Path, result: &Path, prompt: bool) -> Invocation {
    let mut args = open_with_env();
    args.push("-W".into());
    args.push(app.into());
    args.extend(words(&[
        "--args",
        "__permissions-host-request",
        "--result-file",
    ]));
    args.push(result.into());
    if !prompt {
        args.push("--status-only".into());
    }
    Invocation {
        program: "/usr/bin/open".into(),
        args,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn driver(app: bool) -> Driver {
        Driver {
            program: "/d/cua-driver".into(),
            prefix: Vec::new(),
            app: app.then(|| "/d/CuaDriver.app".into()),
        }
    }

    fn line(i: &Invocation) -> String {
        let args: Vec<_> = i.args.iter().map(|a| a.to_string_lossy()).collect();
        args.join(" ")
    }

    fn has_env(i: &Invocation) -> bool {
        let cmd = i.command();
        ENV.iter().all(|(name, value)| {
            cmd.get_envs()
                .any(|(k, v)| k == *name && v.is_some_and(|v| v == *value))
        })
    }

    #[test]
    fn every_command_turns_telemetry_and_update_checks_off() {
        let d = driver(false);
        let all = [
            serve(Platform::Linux, &d, "s", None),
            mcp(Platform::Windows, &d, "s"),
            status(&d, "s"),
            stop(&d, "s"),
        ];
        assert!(all.iter().all(has_env));
    }

    #[test]
    fn the_overlay_is_off_except_on_windows() {
        let d = driver(false);
        for (platform, off) in [
            (Platform::MacOs, true),
            (Platform::Linux, true),
            (Platform::Windows, false),
        ] {
            for i in [serve(platform, &d, "s", None), mcp(platform, &d, "s")] {
                assert_eq!(line(&i).contains("--no-overlay"), off, "{platform:?}");
            }
        }
    }

    #[test]
    fn the_macos_daemon_is_launched_through_the_app_with_its_environment() {
        let i = serve(
            Platform::MacOs,
            &driver(true),
            "/tmp/s.sock",
            Some(Path::new("/tmp/s.live")),
        );
        assert_eq!(i.program, PathBuf::from("/usr/bin/open"));
        assert_eq!(
            line(&i),
            "-n -g --env CUA_DRIVER_RS_TELEMETRY_ENABLED=0 --env CUA_DRIVER_RS_UPDATE_CHECK=0 \
             --stdin /tmp/s.live -a /d/CuaDriver.app --args serve --embedded \
             --parent-liveness-stdio --socket /tmp/s.sock --no-permissions-gate \
             --permission-mode unrestricted --dangerously-bypass-approvals --no-overlay"
        );
    }

    #[test]
    fn a_status_check_never_prompts() {
        let app = Path::new("/d/CuaDriver.app");
        let quiet = permissions(app, Path::new("/t/r.json"), false);
        assert!(line(&quiet).ends_with("--result-file /t/r.json --status-only"));
        assert!(!line(&permissions(app, Path::new("/t/r.json"), true)).contains("--status-only"));
    }
}
