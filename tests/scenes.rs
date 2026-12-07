//! Every test card's scene is staged without anyone looking (`rr --testrun-setup`), and a scene
//! that cannot be staged fails the suite: a start spot with no floor ("no floor at"), a character
//! or mission the level does not have. Testers used to find these. Waits and walks are cut to a
//! fraction of a second, since only the staging is judged here; the cards are split between a few
//! workers. It needs the game's data and a display (the window is hidden); without either the
//! test says SKIPPED and goes on.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use rogue_reborn::testrun::List;

/// The lists of `test-runs/`, but for the regression folder, as files
fn lists() -> Vec<PathBuf> {
    let Ok(dir) = std::fs::read_dir("test-runs") else { return Vec::new() };
    let mut files: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect();
    files.sort();
    files
}

/// The list's text with every wait and walk cut to `SHORT` seconds
const SHORT: &str = "0.2";

fn shortened(text: &str) -> String {
    text.lines().map(|line| {
        if !line.trim_start().starts_with("steps") {
            return line.to_string();
        }
        // The odd pieces between quotes are the steps
        line.split('"').enumerate().map(|(i, piece)| {
            if i % 2 == 0 {
                return piece.to_string();
            }
            let mut words = piece.split_whitespace();
            match words.next() {
                Some("wait") => format!("wait {SHORT}"),
                Some("walk") => {
                    let rest: Vec<&str> = words.skip(1).collect();
                    format!("walk {SHORT} {}", rest.join(" "))
                }
                _ => piece.to_string(),
            }
        }).collect::<Vec<_>>().join("\"")
    }).collect::<Vec<_>>().join("\n")
}

#[test]
fn waits_and_walks_are_cut_and_nothing_else_is_touched() {
    let text = "id = \"x\"\n[[test]]\nsteps = [\"pos 1,2,3 180\", \"wait 50\", \"key SPACE down\", \"walk 14.3 W\", \"walk 2 W S\"]\ntitle = \"wait 5\"\n";
    let cut = shortened(text);
    assert!(cut.contains("[\"pos 1,2,3 180\", \"wait 0.2\", \"key SPACE down\", \"walk 0.2 W\", \"walk 0.2 W S\"]"), "{cut}");
    assert!(cut.contains("title = \"wait 5\""));
}

#[test]
fn every_test_card_stages_its_scene() {
    let files = lists();
    // With RR_REQUIRE_SCENES set (tools/remote.sh test sets it) a skip is a failure
    let required = std::env::var_os("RR_REQUIRE_SCENES").is_some_and(|v| v == "1");
    let skip = |why: &str| {
        println!("SKIPPED: {why}");
        assert!(!required, "RR_REQUIRE_SCENES=1 and the scene test skipped: {why}");
    };
    if files.is_empty() || !Path::new("data/map").is_dir() {
        skip("the card scenes need test-runs/ and the game's data in data/");
        return;
    }
    let started = std::time::Instant::now();
    let folder = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let mut cards: Vec<(String, String)> = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let list = List::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        std::fs::write(folder.path().join(file.file_name().unwrap()), shortened(&text)).unwrap();
        cards.extend(list.tests.iter().map(|t| (list.id.clone(), t.id.clone())));
    }
    let next = Mutex::new(0usize);
    let problems = Mutex::new(Vec::<String>::new());
    let no_display = Mutex::new(false);
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| loop {
                let i = {
                    let mut n = next.lock().unwrap();
                    *n += 1;
                    *n - 1
                };
                let Some((list, test)) = cards.get(i) else { return };
                if *no_display.lock().unwrap() {
                    return;
                }
                let picture = scratch.path().join(format!("{i}.png"));
                let out = Command::new(env!("CARGO_BIN_EXE_rr"))
                    .args(["--testrun-setup", list, test, "--screenshot", &picture.display().to_string()])
                    .env("RR_TEST_RUNS", folder.path())
                    .env("XDG_DATA_HOME", scratch.path().join(format!("data{i}")))
                    .env("RR_SOUND_NULL", "1")
                    .output()
                    .expect("rr starts");
                let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
                if stderr.contains("panicked") && (stderr.contains("window.rs") || stderr.contains("GLFW")) {
                    *no_display.lock().unwrap() = true;
                    return;
                }
                if !out.status.success() {
                    let why = stderr.lines().chain(stdout.lines()).find(|l| l.contains("could not be set up")).unwrap_or("did not finish").to_string();
                    problems.lock().unwrap().push(format!("{list}/{test}: {why}"));
                }
            });
        }
    });
    if *no_display.lock().unwrap() {
        skip("no display to open the hidden window on (set DISPLAY)");
        return;
    }
    let mut problems = problems.into_inner().unwrap();
    problems.sort();
    println!("scenes: {} cards staged in {:.0} s, {} could not be", cards.len(), started.elapsed().as_secs_f32(), problems.len());
    assert!(problems.is_empty(), "{} of {} cards cannot stage their scene:\n{}", problems.len(), cards.len(), problems.join("\n"));
}
