//! The permission-skipping environment variables never reach the child.
//!
//! Alone in its own test binary: it sets process-wide environment variables, which is only sound
//! with no other test thread running.
#![cfg(unix)]
#![allow(clippy::expect_used)]

mod common;

use std::time::{Duration, Instant};

use common::*;

#[tokio::test]
async fn copilot_allow_all_and_assisted_approval_are_removed_from_the_child_environment() {
    // With `COPILOT_ALLOW_ALL=1` Copilot ran a shell command unasked even after
    // `allow_all=off`; removing it (and `COPILOT_ASSISTED_APPROVAL`) restored the requests.
    std::env::set_var("COPILOT_ALLOW_ALL", "1");
    std::env::set_var("COPILOT_ASSISTED_APPROVAL", "1");
    std::env::set_var("COPILOT_MODEL", "kept");
    let f = fake("fake/env");
    let mut h = f.spawn("auto", false, None);
    let env_log = f.dir.path().join("env.log");
    let start = Instant::now();
    let log = loop {
        match std::fs::read_to_string(&env_log) {
            Ok(s) if s.lines().count() == 3 => break s,
            _ => {
                assert!(
                    start.elapsed() < WAIT,
                    "the fake never logged its environment"
                );
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        }
    };
    shutdown(&mut h).await;
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "COPILOT_ALLOW_ALL unset",
            "COPILOT_ASSISTED_APPROVAL unset",
            "COPILOT_MODEL=kept"
        ],
        "only the two approval variables are removed; the rest of the environment is untouched"
    );
}
