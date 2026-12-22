//! `rrlab --tactical-bake` keeps the squad's maps the game asks for: a level's missions baked into
//! an empty cache, then one of them started alone with the tactical maps on (`rr --screenshot`,
//! hidden), which says it loaded them from the cache instead of building them. It needs the
//! game's data and a display (the window is hidden); without either the test says SKIPPED and
//! goes on, unless RR_REQUIRE_SCENES=1.

use std::path::Path;
use std::process::Command;

/// A level whose missions have plans, with door and pane probes, and the mission started on it
const LEVEL: &str = "cl04";
const MISSION: &str = "cl04_HRC";

#[test]
fn a_baked_mission_loads_its_maps_from_the_cache() {
    let required = std::env::var_os("RR_REQUIRE_SCENES").is_some_and(|v| v == "1");
    let skip = |why: &str| {
        println!("SKIPPED: {why}");
        assert!(!required, "RR_REQUIRE_SCENES=1 and the bake test skipped: {why}");
    };
    if !Path::new(&format!("data/map/{LEVEL}")).is_dir() {
        skip("the bake test needs the game's data in data/");
        return;
    }
    // Never the user's cache, settings or results
    let scratch = tempfile::tempdir().unwrap();
    let cache = scratch.path().join("cache");
    let config = scratch.path().join("rr.cfg");
    std::fs::write(&config, "tactical_maps 1\n").unwrap();
    let bake = Command::new(env!("CARGO_BIN_EXE_rrlab"))
        .args(["--tactical-bake", "--only", LEVEL])
        .env("XDG_CACHE_HOME", &cache)
        .output()
        .expect("rrlab starts");
    let baked = String::from_utf8_lossy(&bake.stdout);
    assert!(bake.status.success(), "the bake failed:\n{baked}\n{}", String::from_utf8_lossy(&bake.stderr));
    assert!(baked.lines().any(|l| l.ends_with(" built")), "nothing was baked:\n{baked}");
    let picture = scratch.path().join("shot.png");
    let out = Command::new(env!("CARGO_BIN_EXE_rr"))
        .args(["--mission", MISSION, "--difficulty", "medium", "--config", &config.display().to_string(), "--screenshot", &picture.display().to_string()])
        .env("XDG_CACHE_HOME", &cache)
        .env("XDG_DATA_HOME", scratch.path().join("data"))
        .env("RR_SOUND_NULL", "1")
        .output()
        .expect("rr starts");
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if stderr.contains("panicked") && (stderr.contains("window.rs") || stderr.contains("GLFW")) {
        skip("no display to open the hidden window on");
        return;
    }
    assert!(out.status.success(), "rr failed:\n{stdout}\n{stderr}");
    let line = stdout.lines().find(|l| l.starts_with("tactical maps ")).unwrap_or_else(|| panic!("no tactical maps line:\n{stdout}"));
    assert!(line.contains("loaded from the cache"), "the game built maps the bake did not keep: {line}\nbake:\n{baked}");
}
