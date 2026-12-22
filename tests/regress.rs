//! The regression tests of `test-runs/regress/`: scenes written by `rr --testrun regress LIST TEST`
//! from a failing scene that was fixed. Each is played without anyone looking (`rr --testrun-check`)
//! and has to meet every expect line. They need the game's data, and a display to open the hidden
//! window on; without either the test says SKIPPED and goes on.

use std::path::{Path, PathBuf};
use std::process::Command;

use rogue_reborn::testrun::{self, List};

fn files() -> Vec<PathBuf> {
    let Ok(dir) = std::fs::read_dir("test-runs/regress") else { return Vec::new() };
    let mut files: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect();
    files.sort();
    files
}

#[test]
fn the_regression_files_are_lists_without_problems() {
    for file in files() {
        let text = std::fs::read_to_string(&file).unwrap();
        let list = List::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        assert_eq!(list.id, testrun::REGRESS_LIST, "{}", file.display());
        assert!(list.tests.iter().all(|t| !t.expect.is_empty() && !t.steps.is_empty()), "{}: a regression test has steps and expect lines", file.display());
        let found = testrun::lint(&list, &|_| true);
        assert!(found.is_empty(), "{}: {found:?}", file.display());
    }
}

#[test]
fn the_regression_scenes_still_hold() {
    let files = files();
    if files.is_empty() {
        println!("SKIPPED: there are no regression tests in test-runs/regress");
        return;
    }
    if !Path::new("data/map").is_dir() {
        println!("SKIPPED: the regression scenes need the game's data in data/");
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    for file in files {
        let list = List::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        for test in &list.tests {
            let out = Command::new(env!("CARGO_BIN_EXE_rr"))
                .args(["--testrun", &file.display().to_string(), "--testrun-check", &list.id, &test.id])
                .env("XDG_DATA_HOME", scratch.path())
                .env("XDG_CACHE_HOME", scratch.path().join("cache"))
                .output()
                .expect("rr starts");
            let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            if stderr.contains("panicked") && (stderr.contains("window.rs") || stderr.contains("GLFW")) {
                println!("SKIPPED: {}: no display to open the hidden window on", test.id);
                continue;
            }
            assert!(out.status.success(), "{} did not hold:\n{stdout}\n{stderr}", test.id);
        }
    }
}
