//! The original's asset files must not go unused in more places than the committed baseline allows
//! (tools/asset_coverage.py). Needs python3 and the Black Ops install (RR_BO_INSTALL, or its usual
//! place under the home folder); skips without them.

use std::path::Path;
use std::process::Command;

fn python(args: &[&str]) -> Option<(bool, String)> {
    let out = Command::new("python3").arg("-I").args(args).current_dir(env!("CARGO_MANIFEST_DIR")).output().ok()?;
    Some((out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))))
}

#[test]
fn the_classifier_passes_its_own_tests() {
    let Some((ok, text)) = python(&["tools/test_asset_coverage.py"]) else {
        println!("SKIPPED: no python3");
        return;
    };
    assert!(ok, "{text}");
}

#[test]
fn unused_originals_stay_within_the_baseline() {
    let install = std::env::var("RR_BO_INSTALL").unwrap_or_else(|_| {
        format!("{}/Games/R6BlackOps/pfx/drive_c/Games/Rainbow Six Black Ops", std::env::var("HOME").unwrap_or_default())
    });
    if !Path::new(&install).join("data").is_dir() {
        println!("SKIPPED: no Black Ops install at {install}");
        return;
    }
    let out = std::env::temp_dir().join("rr-audit-test").to_string_lossy().into_owned();
    let Some((ok, text)) = python(&["tools/asset_coverage.py", "--check", "--install", install.as_str(), "--out", out.as_str()]) else {
        println!("SKIPPED: no python3");
        return;
    };
    assert!(ok, "{text}");
}
