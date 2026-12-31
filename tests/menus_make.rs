//! The menus made in Rust against tools/menus_extract.py, with real program files.
//! `RR_PROGRAMS` names them (files or folders, `:`-separated); without it these tests skip.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use rogue_reborn::menus_make::{extract, make};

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

fn name_of(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

#[test]
fn the_same_bytes_as_the_python_or_the_same_refusal() {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/menus_extract.py");
    for program in programs() {
        let data = std::fs::read(&program).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("menus.toml");
        let python = Command::new("python3").arg("-I").arg(&tool).arg("--exe").arg(&program).arg("--out").arg(&out).arg("--check").output().unwrap();
        let start = Instant::now();
        let rust = extract(&data, &name_of(&program));
        println!("{}: {:?} in Rust", name_of(&program), start.elapsed());
        match rust {
            Ok(r) => {
                assert_eq!(python.status.code(), Some(0), "{}: Python: {}", name_of(&program), String::from_utf8_lossy(&python.stderr));
                let theirs = std::fs::read(&out).unwrap();
                let at = theirs.iter().zip(r.text.as_bytes()).position(|(a, b)| a != b);
                assert!(theirs == r.text.as_bytes(), "{}: first difference at {at:?}, {} against {} bytes", name_of(&program), theirs.len(), r.text.len());
                assert_eq!(r.differs, Vec::<String>::new());
                println!("{}: {} bytes, the same, --check passes", name_of(&program), theirs.len());
            }
            Err(refusal) => {
                assert_ne!(python.status.code(), Some(0), "{}: Rust alone refuses it: {}", name_of(&program), refusal.report("it"));
                assert!(!out.exists());
                let theirs = String::from_utf8_lossy(&python.stderr);
                // Python's own crash on a file that is no program says nothing to compare
                if python.status.code() == Some(2) {
                    assert_eq!(theirs.trim_end(), refusal.report(&program.display().to_string()), "{}", name_of(&program));
                }
                println!("{}: refused by both", name_of(&program));
            }
        }
    }
}

/// What the programs on hand must give: Black Ops's file as it has always been, and every screen of
/// Black Thorn
#[test]
fn black_ops_is_as_it_was_and_black_thorn_has_every_screen() {
    for program in programs() {
        let data = std::fs::read(&program).unwrap();
        let name = name_of(&program);
        let out = || extract(&data, &name).unwrap_or_else(|r| panic!("{}", r.report(&name)));
        if rogue_reborn::sha256::hex(&data) == rogue_reborn::exe_tables::BLACK_OPS_SHA256 {
            let sha = rogue_reborn::sha256::hex(out().text.as_bytes());
            assert!(sha.starts_with("44c16827"), "{sha}");
        } else if name.starts_with("BlackThorn") {
            assert_eq!(out().screens.len(), 23);
        }
    }
}

/// Rogue Spear's program is taken as Black Ops's is, and its file is the same from both makers
#[test]
fn rogue_spears_program_makes_its_own_menus() {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/menus_extract.py");
    for program in programs() {
        let name = name_of(&program);
        if !name.starts_with("RogueSpear") {
            continue;
        }
        let data = std::fs::read(&program).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("menus.toml");
        let python = Command::new("python3").arg("-I").arg(&tool).arg("--exe").arg(&program).arg("--out").arg(&out).arg("--check").output().unwrap();
        // the demo lacks one thing the retail program's recipes look for
        if name.contains("Demo") {
            assert!(extract(&data, &name).is_err() && python.status.code() == Some(2), "{name}");
            continue;
        }
        let made = extract(&data, &name).unwrap_or_else(|r| panic!("{}", r.report(&name)));
        assert_eq!(python.status.code(), Some(0), "{name}: {}", String::from_utf8_lossy(&python.stderr));
        assert!(std::fs::read(&out).unwrap() == made.text.as_bytes(), "{name}: the two makers differ");
        assert_eq!((made.screens.len(), made.differs), (21, Vec::new()), "{name}");
        assert!(!made.text.contains("FILE:"), "{name}");
        let menus = rogue_reborn::shell::layout::Menus::parse(&made.text).unwrap();
        let screen = |n: &str| menus.screen(n).unwrap();
        assert_eq!((screen("main_menu").music, screen("credits").music), (Some((2, true)), Some((6, true))), "{name}");
        assert!(made.text.contains("music = { settings_offset = 1332, cd_track = 6, loop = true }"), "{name}");
        let training = screen("training");
        let shown: Vec<(&str, i32, i32)> = training.surfaces.iter().map(|(b, x, y)| (b.as_str(), *x, *y)).collect();
        assert_eq!(shown, [("mm_bg", 0, 0), ("sp_camp_list", 164, 60), ("sp_image_box", 379, 160)], "{name}");
        let places: Vec<(&str, [i32; 2])> = training.places.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert_eq!(places, [("courses", [268, 194]), ("preview", [386, 175]), ("skill_sets", [268, 72]), ("title", [27, 20])], "{name}");
        assert_eq!(screen("results").flow.get(&5).map(String::as_str), Some("view_replay"), "{name}");
        assert_eq!(screen("quick_menu").flow.get(&3).map(String::as_str), Some("prompt PROMPT_ABORT_MISSION abort"), "{name}");
    }
}

#[test]
fn cut_and_bent_real_programs_end_quickly() {
    for program in programs() {
        let data = std::fs::read(&program).unwrap();
        if extract(&data, "x.exe").is_err() {
            continue;
        }
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut roll = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut variants: Vec<Vec<u8>> = (1..8).map(|k| data[..data.len() * k / 8].to_vec()).collect();
        for hurt in [1, 16, 256, 4096] {
            for _ in 0..3 {
                let mut bent = data.clone();
                for _ in 0..hurt {
                    let at = roll(bent.len());
                    bent[at] = roll(256) as u8;
                }
                variants.push(bent);
            }
        }
        // the code section's bytes all random, headers kept
        let mut scrambled = data.clone();
        for b in scrambled.iter_mut().skip(0x1000).take(data.len() / 2) {
            *b = roll(256) as u8;
        }
        variants.push(scrambled);
        for (k, v) in variants.iter().enumerate() {
            let start = Instant::now();
            let _ = extract(v, "x.exe");
            let took = start.elapsed();
            assert!(took < Duration::from_secs(60), "{}: variant {k} took {took:?}", name_of(&program));
        }
    }
}

#[test]
fn a_start_makes_the_menus_in_the_cache_and_by_hand_in_the_game_folder() {
    use rogue_reborn::menus_make::ensure;
    use rogue_reborn::shell::layout::Menus;
    for program in programs() {
        if extract(&std::fs::read(&program).unwrap(), "x.exe").is_err() {
            continue;
        }
        let (root, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for d in ["data/map", "data/texture", "data/mission"] {
            std::fs::create_dir_all(root.path().join(d)).unwrap();
        }
        std::fs::write(root.path().join("data/mission/mission.lst"), "").unwrap();
        std::fs::copy(&program, root.path().join(name_of(&program))).unwrap();
        let start = Instant::now();
        let made = ensure(root.path(), Some(cache.path())).unwrap().unwrap().expect("made");
        println!("first start: {:?}", start.elapsed());
        assert!(made.file.starts_with(cache.path()), "{}", made.says());
        assert!(!root.path().join("data/menus.toml").exists(), "the game folder is the player's");
        assert!(Menus::read(&made.file).unwrap().screen("main_menu").is_some());
        assert_eq!(Menus::file_in(root.path(), Some(cache.path())), made.file);
        let written = std::fs::metadata(&made.file).unwrap().modified().unwrap();
        let start = Instant::now();
        assert!(ensure(root.path(), Some(cache.path())).unwrap().unwrap().is_none(), "kept, not made again");
        println!("start with the cache's own: {:?}", start.elapsed());
        assert_eq!(std::fs::metadata(&made.file).unwrap().modified().unwrap(), written);
        let by_hand = make(root.path(), &root.path().join(name_of(&program)), Some(cache.path())).unwrap();
        assert_eq!(by_hand.file, root.path().join("data/menus.toml"));
        let start = Instant::now();
        assert!(ensure(root.path(), Some(cache.path())).is_none());
        println!("start with good menus: {:?}", start.elapsed());
        assert_eq!(Menus::file_in(root.path(), Some(cache.path())), by_hand.file);
    }
}
