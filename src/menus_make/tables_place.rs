//! When the tables file is made (`exe_tables` reads it): in the engine's own process, into the
//! cache folder the engine reads. The program file is only read.

use std::path::Path;

use crate::exe_tables::{is_black_ops, needed, program_of, read_and_remember, read_plain, valid};
use crate::shell::layout::menus_cache_dir;

/// Makes the tables file of the program in `root` when its cache lacks a good one (none, one that
/// does not read, or one made from another program), under the hash of the bytes read. Returns what
/// the player should be told: nothing when a good file is there or was made, else why not (never
/// silent).
pub fn ensure(root: &Path, cache: Option<&Path>) -> Option<String> {
    ensure_with(root, cache, make)
}

fn ensure_with(root: &Path, cache: Option<&Path>, make: impl FnOnce(&Path, &str, &Path) -> Result<(), String>) -> Option<String> {
    let program = program_of(root)?;
    let cache = cache?;
    if valid(root, cache) {
        return None;
    }
    let name = program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match make(&program, &name, cache) {
        Ok(()) if valid(root, cache) => None,
        Ok(()) => Some(format!("The tables of {name} were not read: the program changed while they were made, or the file made does not read.")),
        // another start may have put a good file there while this one failed to
        Err(_) if valid(root, cache) => None,
        Err(why) => {
            let instead = if is_black_ops(root, None) { "The Black Ops values are used." } else { "The game runs without them." };
            Some(format!("The tables of {name} were not read: {why}. {instead}"))
        }
    }
}

/// The tables file of `program` (named `name`) written into `cache`
fn make(program: &Path, name: &str, cache: &Path) -> Result<(), String> {
    let (data, sha) = read_and_remember(program, read_plain).ok_or("it could not be read as a program file of the game")?;
    let text = super::tables(&data, name).map_err(|why| format!("the program cannot be read ({why})"))?;
    let folder = cache.join(&sha);
    let file = folder.join("tables.toml");
    std::fs::create_dir_all(&folder).and_then(|()| super::replace(&file, &text)).map_err(|e| format!("{} could not be written ({e})", file.display()))
}

/// Makes the tables of the game in `root` on a thread when it has none good yet (`needed`): what the player should be told
/// comes when they are made. None when there is nothing to make
pub fn start_job(root: &Path) -> Option<std::sync::mpsc::Receiver<Option<String>>> {
    needed(root).then(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        let there = root.to_path_buf();
        std::thread::spawn(move || {
            let _ = tx.send(ensure_here(&there));
        });
        rx
    })
}

/// `ensure` with the cache folder the engine reads. Reads the whole program: run it on a thread.
pub fn ensure_here(root: &Path) -> Option<String> {
    ensure(root, menus_cache_dir().as_deref())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::exe_tables::needed_in;

    /// A made-up program with one table
    fn program() -> Vec<u8> {
        super::super::MadeUpProgram::new().file()
    }

    #[test]
    fn the_tables_are_made_once_into_the_cache_the_engine_reads() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("R6BO.exe"), program()).unwrap();
        assert_eq!(ensure(root.path(), Some(cache.path())), None);
        let file = cache.path().join(crate::sha256::hex(&program())).join("tables.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains(&crate::sha256::hex(&program())) && text.contains("build = \"R6BO.exe\""), "{text}");
        std::fs::write(&file, format!("{text}# ours\n")).unwrap();
        assert_eq!(ensure(root.path(), Some(cache.path())), None);
        assert!(std::fs::read_to_string(&file).unwrap().ends_with("# ours\n"), "with the file there, nothing is made");
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "no temporary file left");
    }

    #[test]
    fn a_file_that_is_no_program_is_a_note_and_no_tables_file() {
        let noise: Vec<u8> = (0..50_000u32).map(|k| (k.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        for data in [&b""[..], &noise, &program()[..0x100]] {
            let root = tempfile::tempdir().unwrap();
            let cache = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join("R6BO.exe"), data).unwrap();
            let said = ensure(root.path(), Some(cache.path())).expect("a note");
            assert!(said.contains("R6BO.exe") && said.contains("cannot be read"), "{said}");
            assert!(!said.contains("python") && !said.contains("script"), "{said}");
            assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 0);
        }
    }

    fn put(cache: &Path, program: &[u8], text: &str) -> PathBuf {
        let folder = cache.join(crate::sha256::hex(program));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("tables.toml"), text).unwrap();
        folder.join("tables.toml")
    }

    #[test]
    fn a_note_names_black_ops_values_only_for_black_ops() {
        for (exe, black_ops) in [("R6BO.exe", true), ("RogueSpear.exe", false)] {
            let root = tempfile::tempdir().unwrap();
            let cache = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join(exe), b"no program").unwrap();
            let said = ensure(root.path(), Some(cache.path())).expect("a note");
            assert_eq!(said.contains("Black Ops"), black_ops, "{said}");
            assert!(black_ops || said.contains("runs without them"), "{said}");
        }
    }

    #[test]
    fn a_writer_who_loses_to_a_good_file_says_nothing() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Game.exe"), b"program").unwrap();
        let text = format!("[source]\nexe_sha256 = \"{}\"\n", crate::sha256::hex(b"program"));
        let lost = |_: &Path, _: &str, cache: &Path| {
            put(cache, b"program", &text);
            Err("tables.toml could not be written (in use)".to_string())
        };
        assert_eq!(ensure_with(root.path(), Some(cache.path()), lost), None);
    }

    #[test]
    fn a_cache_that_does_not_read_is_made_again() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Game.exe"), program()).unwrap();
        for bad in ["", "[splash\nloading = = \"", "[splash]\nloading = \"a.bmp\"\n"] {
            let file = put(cache.path(), &program(), bad);
            assert!(needed_in(root.path(), Some(cache.path())), "{bad:?}");
            assert_eq!(ensure(root.path(), Some(cache.path())), None, "{bad:?} is made again");
            assert!(!needed_in(root.path(), Some(cache.path())));
            std::fs::remove_file(file).unwrap();
        }
    }
}
