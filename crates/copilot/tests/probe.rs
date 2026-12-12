//! Drives the preflight catalog probe against the fake `copilot` (tests/fake_copilot.py) with
//! synthetic fixtures (`tests/fake/probe_*`). No network, no quota.
#![cfg(unix)] // the fake CLI is a Python script reached through a symlink
#![allow(clippy::expect_used)]

mod common;

use std::time::{Duration, Instant};

use common::*;
use xade_copilot::probe::{probe, Probe};
use xade_core::Effort;

const BUDGET: Duration = Duration::from_secs(20);

fn run(f: &Fake, budget: Duration) -> Probe {
    probe(&f.dir.path().join("copilot"), budget)
}

#[test]
fn a_paid_plan_lists_every_model_with_the_levels_each_advertises() {
    let f = fake("fake/probe_paid");
    let Probe::Catalog(c) = run(&f, BUDGET) else {
        panic!("no catalog");
    };
    assert_eq!(c.default_model.as_deref(), Some("auto"));
    let got: Vec<(&str, &str, &[Effort])> = c
        .models
        .iter()
        .map(|m| (m.id.as_str(), m.label.as_str(), m.effort_levels.as_slice()))
        .collect();
    assert_eq!(
        got,
        [
            ("auto", "Auto", &[][..]),
            (
                "claude-sonnet-5.5",
                "Claude Sonnet 5.5",
                &[
                    Effort::Low,
                    Effort::Medium,
                    Effort::High,
                    Effort::XHigh,
                    Effort::Max
                ][..]
            ),
            // Refused by the account: listed, with no levels.
            ("gpt-6-luna", "GPT-6 Luna", &[][..]),
        ]
    );
    assert_eq!(
        f.methods(),
        [
            "initialize",
            "session/new",
            "session/set_config_option",
            "session/set_config_option",
            "session/close"
        ],
        "never a prompt, so never a premium request"
    );
    let sent = f.sent();
    assert_eq!(sent[2]["params"]["configId"], "model");
    assert_eq!(sent[2]["params"]["value"], "claude-sonnet-5.5");
    assert_eq!(sent[3]["params"]["value"], "gpt-6-luna");
    assert_eq!(sent[4]["params"]["sessionId"], "p1");
    assert_eq!(
        sent[0]["params"]["clientCapabilities"]["_meta"]["github.com/copilot"]["interactive"],
        true
    );
    // The session lived under a temp COPILOT_HOME, never the user's ~/.copilot.
    let env = std::fs::read_to_string(f.dir.path().join("env.log")).expect("env.log");
    let home = env.trim().strip_prefix("COPILOT_HOME=").expect("set");
    assert!(home.contains("xade-copilot-probe"), "{home}");
    assert!(!std::path::Path::new(home).exists(), "removed afterwards");
}

#[test]
fn a_free_plan_has_no_models_and_asks_nothing_more() {
    let f = fake("fake/probe_free");
    assert_eq!(run(&f, BUDGET), Probe::NoModels);
    assert_eq!(f.methods(), ["initialize", "session/new"]);
}

#[test]
fn signed_out_is_told_apart() {
    let f = fake("fake/probe_signed_out");
    assert_eq!(run(&f, BUDGET), Probe::NotSignedIn);
}

#[test]
fn a_silent_copilot_is_given_up_on_within_the_budget() {
    let f = fake("fake/probe_hang");
    let started = Instant::now();
    let got = run(&f, Duration::from_secs(1));
    assert!(
        matches!(&got, Probe::Failed(why) if why.contains("session/new")),
        "{got:?}"
    );
    // The budget, plus at most the 2 s grace before the group is killed.
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_binary_that_is_not_copilot_fails_fast() {
    let f = fake("fake/probe_free");
    let got = probe(&f.dir.path().join("missing"), BUDGET);
    assert!(
        matches!(got, Probe::Failed(ref why) if why.starts_with("spawn")),
        "{got:?}"
    );
}

#[test]
fn a_stall_while_reading_levels_keeps_the_models_and_skips_the_close() {
    let f = fake("fake/probe_stall");
    let started = Instant::now();
    let Probe::Catalog(c) = run(&f, Duration::from_secs(1)) else {
        panic!("the list was already read");
    };
    assert_eq!(c.models.len(), 3);
    assert!(c.models.iter().all(|m| m.effort_levels.is_empty()));
    assert!(
        !f.methods().iter().any(|m| m == "session/close"),
        "no close into a dead pipe"
    );
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "{:?}",
        started.elapsed()
    );
}
