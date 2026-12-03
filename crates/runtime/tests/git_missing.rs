//! Without `git` on the PATH, the git helpers report it instead of failing. This is the only
//! test in this file because it rewrites the process environment.
#![allow(clippy::unwrap_used)]

use xade_runtime::git::{git_status, toplevel, GitState};

#[tokio::test]
async fn a_missing_git_is_reported_not_fatal() {
    let empty = std::env::temp_dir().join(format!("xade-nogit-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&empty).unwrap();
    // SAFETY: the only test in this process, so nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("PATH", &empty) };
    assert_eq!(git_status(&empty).await, GitState::GitMissing);
    assert_eq!(toplevel(&empty).await, None);
    let _ = std::fs::remove_dir_all(&empty);
}
