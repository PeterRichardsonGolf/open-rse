//! A scene played through without anyone looking (`rr --testrun-check qa mission-complete-kill
//! --telemetry`) leaves `sessions/<time>-<pid>/events.jsonl` with the shot, hit, kill, mission end
//! and roster lines in it (see docs/telemetry.md). It needs the game's data and a display (the
//! window is hidden); without either the test says SKIPPED and goes on, unless RR_REQUIRE_SCENES=1.

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_events(dir: &Path) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = find_events(&p) {
                return Some(found);
            }
        } else if p.file_name().is_some_and(|n| n == "events.jsonl") {
            return Some(p);
        }
    }
    None
}

#[test]
fn a_hidden_run_without_the_flag_writes_no_events_file() {
    let required = std::env::var_os("RR_REQUIRE_SCENES").is_some_and(|v| v == "1");
    if !Path::new("data/map").is_dir() || !Path::new("test-runs/qa.toml").is_file() {
        println!("SKIPPED: needs test-runs/ and the game's data in data/");
        assert!(!required, "RR_REQUIRE_SCENES=1 and the telemetry test skipped");
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rr"))
        .args(["--testrun-check", "qa", "mission-complete-kill"])
        .env("XDG_DATA_HOME", scratch.path())
        .env("XDG_CACHE_HOME", scratch.path().join("cache"))
        .env("RR_SOUND_NULL", "1")
        .output()
        .expect("rr starts");
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("panicked") && (stderr.contains("window.rs") || stderr.contains("GLFW")) {
        println!("SKIPPED: no display to open the hidden window on");
        assert!(!required, "RR_REQUIRE_SCENES=1 and the telemetry test skipped");
        return;
    }
    assert!(out.status.success(), "the scene did not hold:\n{}\n{stderr}", String::from_utf8_lossy(&out.stdout));
    assert!(find_events(&scratch.path().join("rogue-reborn").join("sessions")).is_none(), "a hidden run without --telemetry left an events file");
}

#[test]
fn a_played_scene_leaves_its_shots_hits_kills_roster_and_end_in_events_jsonl() {
    let required = std::env::var_os("RR_REQUIRE_SCENES").is_some_and(|v| v == "1");
    let skip = |why: &str| {
        println!("SKIPPED: {why}");
        assert!(!required, "RR_REQUIRE_SCENES=1 and the telemetry test skipped: {why}");
    };
    if !Path::new("data/map").is_dir() || !Path::new("test-runs/qa.toml").is_file() {
        skip("the telemetry scene needs test-runs/ and the game's data in data/");
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rr"))
        .args(["--testrun-check", "qa", "mission-complete-kill", "--telemetry"])
        .env("XDG_DATA_HOME", scratch.path())
        .env("XDG_CACHE_HOME", scratch.path().join("cache"))
        .env("RR_SOUND_NULL", "1")
        .output()
        .expect("rr starts");
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if stderr.contains("panicked") && (stderr.contains("window.rs") || stderr.contains("GLFW")) {
        skip("no display to open the hidden window on");
        return;
    }
    assert!(out.status.success(), "the scene did not hold:\n{stdout}\n{stderr}");
    let events = find_events(&scratch.path().join("rogue-reborn").join("sessions")).expect("a sessions/<time>/events.jsonl");
    let text = std::fs::read_to_string(&events).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.iter().all(|l| l.starts_with('{') && l.ends_with('}')), "every line is one JSON object");
    let named = |event: &str| lines.iter().copied().filter(|l| l.contains(&format!("\"event\":\"{event}\""))).collect::<Vec<_>>();
    for event in ["session", "mission_start", "shot", "hit", "kill", "mission_end", "roster"] {
        assert!(!named(event).is_empty(), "no {event} line in {}:\n{text}", events.display());
    }
    let shot = named("shot")[0];
    for field in ["\"shooter\":\"p0\"", "\"from\":[", "\"dir\":[", "\"weapon\":\"", "\"hits\":[{\"kind\":\""] {
        assert!(shot.contains(field), "{field} is not in {shot}");
    }
    let kill = named("kill")[0];
    for field in ["\"killer\":\"p0\"", "\"victim\":\"n", "\"distance\":", "\"part\":\"", "\"effect\":", "\"cause\":\""] {
        assert!(kill.contains(field), "{field} is not in {kill}");
    }
    assert!(named("mission_end")[0].contains("\"outcome\":\"complete\""));
    let roster = named("roster")[0];
    for field in ["\"kind\":\"operative\"", "\"kind\":\"terrorist\"", "\"kind\":\"hostage\"", "\"ai\":\"player\"", "\"ai\":\"plan\"", "\"ai\":\"hostage\""] {
        assert!(roster.contains(field), "{field} is not in the roster line");
    }
    // A snapshot a second: a scene of a dozen seconds has about that many
    assert!(named("roster").len() >= 5, "{} roster lines", named("roster").len());
}
