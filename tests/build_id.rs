//! The build's ID names our code, not the commit a build machine's clone happens to sit at.

use std::process::Command;

fn vcs(args: &[&str]) -> Option<String> {
    Command::new("git").args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

#[test]
fn a_build_with_a_patch_is_not_stamped_with_the_commit_under_it() {
    let id = option_env!("GIT_HASH").expect("build.rs stamps an ID");
    assert!(!id.is_empty() && id != "unknown");
    let Some(head) = vcs(&["rev-parse", "--short", "HEAD"]) else {
        println!("SKIPPED: nothing to compare the ID with");
        return;
    };
    if vcs(&["status", "--porcelain"]).is_none_or(|s| s.is_empty()) {
        println!("SKIPPED: the tree has no changes over its commit");
        return;
    }
    assert_ne!(id, head, "a tree with changes over {head} was stamped with {head}");
}
