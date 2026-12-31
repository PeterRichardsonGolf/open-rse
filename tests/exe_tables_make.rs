//! The tables made in Rust against tools/exe_tables.py, with real program files. `RR_PROGRAMS`
//! names them (files or folders, `:`-separated); without it these tests skip.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use rogue_reborn::menus_make::tables;

fn programs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in std::env::var_os("RR_PROGRAMS").iter().flat_map(std::env::split_paths) {
        if p.is_dir() {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(&p).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))).collect();
            inside.sort();
            out.extend(inside);
        } else if p.is_file() {
            out.push(p);
        }
    }
    if out.is_empty() {
        eprintln!("SKIPPED: RR_PROGRAMS names no program file");
    }
    out
}

#[test]
fn the_same_tables_as_the_python() {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/exe_tables.py");
    for program in programs() {
        let name = program.file_name().unwrap().to_string_lossy().into_owned();
        let data = std::fs::read(&program).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("tables.toml");
        let python = Command::new("python3").arg("-I").arg(&tool).arg("--exe").arg(&program).arg("--out").arg(&out).output().unwrap();
        let start = Instant::now();
        let rust = tables(&data, &name);
        let took = start.elapsed();
        match rust {
            Ok(text) => {
                assert!(python.status.success(), "{name}: Python: {}", String::from_utf8_lossy(&python.stderr));
                assert_eq!(text, std::fs::read_to_string(&out).unwrap(), "{}", program.display());
                let found: Vec<&str> = text.lines().filter(|l| l.starts_with('[') && *l != "[source]").collect();
                println!("{name}: the same, {took:?} in Rust, tables {found:?}");
            }
            Err(why) => {
                assert!(!python.status.success(), "{name}: Rust alone refuses it: {why}");
                println!("{name}: refused by both ({why})");
            }
        }
    }
}
