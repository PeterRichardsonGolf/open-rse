//! When the menus file is made and where it goes. By itself (at a start) the engine makes it only
//! when the game has none that can be read, and writes it only to its own cache folder. Only
//! `rr --make-menus` writes the game folder's `data/menus.toml`. The program file is only read.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::shell::layout::{Menus, CACHE_FILE, OWN_CACHE_FILE};

/// A menus file that was made
#[derive(Debug)]
pub struct Made {
    pub program: PathBuf,
    pub file: PathBuf,
    pub screens: Vec<(String, usize)>,
}

impl Made {
    /// What was done, for the player
    pub fn says(&self) -> String {
        format!("Made the game's menus ({} screens) from {}: {}", self.screens.len(), name_of(&self.program), self.file.display())
    }
}

/// Why none could be made, as one plain sentence
#[derive(Debug, PartialEq, Eq)]
pub struct Missing(pub String);

/// The line about a menus file that is there and cannot be read
pub fn unread_line(root: &Path) -> Option<String> {
    let file = Menus::local_file(root);
    (file.exists() && Menus::read(&file).is_err()).then(|| format!("{} could not be read, so it is not used.", file.display()))
}

/// What was read from the program, if a start may keep it: nothing the Python's `--check` would
/// report as wrong
fn usable(out: super::Extracted, name: &str) -> Result<super::Extracted, Missing> {
    if out.differs.is_empty() {
        return Ok(out);
    }
    for wrong in &out.differs {
        eprintln!("menus: {wrong}");
    }
    Err(Missing(format!("The game's menus could not be made from {name}: what was read does not match what its code makes.")))
}

/// What a start finds by looking at the files, with no program read
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    /// Nothing to do: the menus are there, or the folder is not one they can be made for
    Fine,
    /// The game folder has no menus file that can be read: the program's may be in the cache, or is
    /// to be made from this program file
    Make(PathBuf),
    /// There are none and no program file to make them from
    NoProgram(Missing),
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl Status {
    pub fn of(root: &Path) -> Status {
        // a later engine's game has menus of its own kind
        if crate::gamespec::detect(root).is_some_and(|g| g.family == crate::gamespec::EngineFamily::Later) {
            return Status::Fine;
        }
        if Menus::read(&Menus::local_file(root)).is_ok() {
            return Status::Fine;
        }
        match crate::exe_tables::program_of(root) {
            Some(program) => Status::Make(program),
            None if crate::gamedata::is_install(root) => Status::NoProgram(Missing("The game folder has no program file (the game's .exe), so the game's own menus cannot be made.".to_string())),
            None => Status::Fine,
        }
    }
}

/// The program's bytes and their sha256
fn read_program(program: &Path) -> Result<(Vec<u8>, String), Missing> {
    crate::exe_tables::read_and_remember(program, crate::exe_tables::read_plain).ok_or_else(|| Missing(format!("The game's menus could not be made: {} could not be read as a program file of the game.", name_of(program))))
}

fn extract(data: &[u8], program: &Path) -> Result<super::Extracted, Missing> {
    let name = name_of(program);
    let out = super::extract(data, &name).map_err(|r| {
        let why = match &r {
            super::Refusal::Unreadable(why) => why.clone(),
            super::Refusal::NotFound { .. } => "it is not a build of the game they can be read from".to_string(),
        };
        Missing(format!("The game's menus could not be made from {name}: {why}."))
    })?;
    usable(out, &name)
}

/// What a start does with a program: nothing (None) when the cache has its menus already, else they
/// are made into the cache
fn by_itself(program: &Path, cache: Option<&Path>) -> Result<Option<Made>, Missing> {
    let cache = cache.ok_or_else(|| Missing("The game's menus could not be saved: there is no cache folder.".to_string()))?;
    let (data, sha) = read_program(program)?;
    let folder = cache.join(&sha);
    if [CACHE_FILE, OWN_CACHE_FILE].iter().any(|n| Menus::read(&folder.join(n)).is_ok()) {
        return Ok(None);
    }
    let out = extract(&data, program)?;
    let file = folder.join(OWN_CACHE_FILE);
    std::fs::create_dir_all(&folder).and_then(|()| replace(&file, &out.text)).map_err(|e| Missing(format!("The game's menus could not be saved ({}: {e}).", file.display())))?;
    Ok(Some(Made { program: program.to_path_buf(), file, screens: out.screens }))
}

/// `rr --make-menus`: the menus of the game in `root` made from `program`
pub fn make(root: &Path, program: &Path, cache: Option<&Path>) -> Result<Made, Missing> {
    let (data, sha) = read_program(program)?;
    let out = extract(&data, program)?;
    let file = write(root, cache, &sha, &out.text)?;
    Ok(Made { program: program.to_path_buf(), file, screens: out.screens })
}

/// The look at the files, with the line about a file that cannot be read said
fn look(root: &Path) -> Status {
    let status = Status::of(root);
    if let Some(line) = unread_line(root) {
        eprintln!("{line}");
    }
    status
}

/// What a start does, on the calling thread: None when there was nothing to do
pub fn ensure(root: &Path, cache: Option<&Path>) -> Option<Result<Option<Made>, Missing>> {
    match look(root) {
        Status::Fine => None,
        Status::Make(program) => Some(by_itself(&program, cache)),
        Status::NoProgram(why) => Some(Err(why)),
    }
}

/// As `ensure`, with the program read on a thread: what became of it comes through the channel. None
/// when there is nothing to do
pub fn start_job(root: &Path) -> Option<std::sync::mpsc::Receiver<Result<Option<Made>, Missing>>> {
    let status = look(root);
    if status == Status::Fine {
        return None;
    }
    let cache = crate::shell::layout::menus_cache_dir();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let done = match status {
            Status::Make(program) => by_itself(&program, cache.as_deref()),
            Status::NoProgram(why) => Err(why),
            Status::Fine => return,
        };
        let _ = tx.send(done);
    });
    Some(rx)
}

/// Writes `text` whole or not at all: through a new file nobody else has (never through a link),
/// synced, then renamed over `file`
pub(super) fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = file.with_file_name(format!(".menus-{}-{now}-{next}.rr-new", std::process::id()));
    let mut new = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    let done = new.write_all(text.as_bytes()).and_then(|()| new.sync_all());
    drop(new);
    let done = done.and_then(|()| std::fs::rename(&temporary, file));
    if done.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    done
}

/// By hand: the game folder's `data/menus.toml`; where that cannot be written, the program's cache
/// folder
fn write(root: &Path, cache: Option<&Path>, sha: &str, text: &str) -> Result<PathBuf, Missing> {
    // the data folder as the install spells it
    // (a portable copy writes nothing outside its own folder)
    let data = crate::gamedata::resolve_in(&[root.to_path_buf()], Path::new("data")).filter(|d| d.is_dir() && crate::portable::root().is_none());
    let first = match &data {
        Some(data) => {
            // over the file that is there, however it is spelled; else a new one in that folder
            let file = Some(Menus::local_file(root)).filter(|f| f.exists()).unwrap_or_else(|| data.join(CACHE_FILE));
            match replace(&file, text) {
                Ok(()) => return Ok(file),
                Err(e) => format!("{}: {e}", file.display()),
            }
        }
        None => format!("{} has no data folder", root.display()),
    };
    let fail = |why: String| Missing(format!("The game's menus could not be saved ({why})."));
    let folder = cache.ok_or_else(|| fail(first.clone()))?.join(sha);
    let file = folder.join(CACHE_FILE);
    std::fs::create_dir_all(&folder).and_then(|()| replace(&file, text)).map_err(|e| fail(format!("{first}; {}: {e}", file.display())))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENUS: &str = "[source]\nexe_sha256 = \"another\"\n\n[screens.main_menu]\n";

    fn folder() -> (tempfile::TempDir, tempfile::TempDir) {
        (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap())
    }

    /// An install (its data folders) with a program file that is none
    fn install(r: &Path) {
        for d in ["data/map", "data/texture", "data/mission"] {
            std::fs::create_dir_all(r.join(d)).unwrap();
        }
        std::fs::write(r.join("data/mission/mission.lst"), "").unwrap();
        std::fs::write(r.join("game.exe"), b"not a program").unwrap();
    }

    /// `f` on a thread of its own, given up on after a while
    fn ends<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(f()));
        rx.recv_timeout(std::time::Duration::from_secs(20)).expect("it did not end")
    }

    #[test]
    fn a_readable_file_is_used_as_it_is_whatever_program_it_came_from() {
        let (root, cache) = folder();
        install(root.path());
        std::fs::write(root.path().join("data/menus.toml"), MENUS).unwrap();
        assert!(ensure(root.path(), Some(cache.path())).is_none());
    }

    #[test]
    fn an_empty_or_broken_file_counts_as_none_is_left_there_and_is_said() {
        for broken in ["", "[screens.a\n"] {
            let (root, cache) = folder();
            install(root.path());
            let file = root.path().join("data/menus.toml");
            std::fs::write(&file, broken).unwrap();
            assert!(ensure(root.path(), Some(cache.path())).is_some(), "{broken:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
            let line = unread_line(root.path()).expect("one plain line");
            assert!(line.contains("menus.toml") && line.contains("could not be read"), "{line}");
        }
        let (root, _) = folder();
        assert_eq!(unread_line(root.path()), None, "no file, nothing to say");
    }

    #[test]
    fn a_start_with_good_menus_hashes_nothing_and_one_without_hashes_nothing_here() {
        let (root, _) = folder();
        install(root.path());
        let hashed = || crate::exe_tables::HASHED.with(|n| n.get());
        let before = hashed();
        let job = start_job(root.path());
        assert_eq!(hashed(), before, "the program is read on the worker");
        assert!(job.is_some());
        std::fs::write(root.path().join("data/menus.toml"), MENUS).unwrap();
        assert!(start_job(root.path()).is_none());
        assert_eq!(hashed(), before);
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_named_like_a_program_is_never_opened() {
        let (root, cache) = folder();
        install(root.path());
        let pipe = root.path().join("game.exe");
        std::fs::remove_file(&pipe).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let (r, c) = (root.path().to_path_buf(), cache.path().to_path_buf());
        let done = ends(move || ensure(&r, Some(&c)));
        assert!(matches!(done, Some(Err(_))));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_way_is_never_written_through() {
        let (root, _) = folder();
        let victim = root.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();
        let file = root.path().join("menus.toml");
        std::os::unix::fs::symlink(&victim, file.with_extension(format!("toml.{}.rr-new", std::process::id()))).unwrap();
        replace(&file, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    }

    #[test]
    fn many_writers_of_one_file_leave_one_whole_file_and_nothing_else() {
        let (root, _) = folder();
        let file = root.path().join("menus.toml");
        let writers: Vec<_> = (0..8)
            .map(|k| {
                let file = file.clone();
                std::thread::spawn(move || (0..40).for_each(|_| replace(&file, &k.to_string().repeat(4000)).unwrap()))
            })
            .collect();
        writers.into_iter().for_each(|w| w.join().unwrap());
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text, text[..1].repeat(4000));
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn what_the_check_reports_is_a_failure() {
        let out = |differs: &[&str]| super::super::Extracted { text: String::new(), screens: Vec::new(), differs: differs.iter().map(|s| s.to_string()).collect() };
        assert!(usable(out(&[]), "game.exe").is_ok());
        let why = usable(out(&["main_menu: a widget class of the screen is not extracted"]), "game.exe").err().expect("refused");
        assert!(why.0.starts_with("The game's menus could not be made from game.exe: "), "{}", why.0);
    }

    #[test]
    fn what_was_done_is_said_without_our_own_words() {
        let made = Made { program: "game.exe".into(), file: "menus.toml".into(), screens: vec![("main_menu".into(), 9)] };
        assert!(!made.says().contains("widget"), "{}", made.says());
    }

    #[test]
    fn a_failure_is_one_sentence_and_writes_nothing() {
        let (root, cache) = folder();
        install(root.path());
        let why = ensure(root.path(), Some(cache.path())).unwrap().err().expect("a failure");
        assert_eq!(why.0, "The game's menus could not be made from game.exe: not a PE file.");
        assert!(!root.path().join("data/menus.toml").exists());
        assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 0);
    }

    #[test]
    fn by_hand_a_folder_that_cannot_be_written_sends_the_file_to_the_cache() {
        let (root, cache) = folder();
        assert_eq!(write(root.path(), Some(cache.path()), "ab", "t").unwrap(), cache.path().join("ab/menus.toml"), "no data folder");
        // a folder where the file would go cannot be replaced by a file, on any system
        std::fs::create_dir_all(root.path().join("data/menus.toml")).unwrap();
        assert_eq!(write(root.path(), Some(cache.path()), "cd", "t").unwrap(), cache.path().join("cd/menus.toml"));
        assert_eq!(std::fs::read_dir(root.path().join("data")).unwrap().count(), 1, "no temporary file left");
        assert!(write(root.path(), None, "cd", "t").is_err());
    }

    #[test]
    fn by_hand_the_file_goes_into_the_data_folder_however_it_is_spelled() {
        let (root, cache) = folder();
        std::fs::create_dir(root.path().join("DATA")).unwrap();
        assert_eq!(write(root.path(), Some(cache.path()), "ab", "new").unwrap(), root.path().join("DATA/menus.toml"));
        assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn by_hand_the_data_folders_file_is_replaced_and_nothing_else() {
        let (root, cache) = folder();
        std::fs::create_dir(root.path().join("data")).unwrap();
        std::fs::write(root.path().join("data/menus.toml"), "old").unwrap();
        std::fs::create_dir(cache.path().join("ab")).unwrap();
        std::fs::write(cache.path().join("ab/menus.toml"), "older").unwrap();
        let file = write(root.path(), Some(cache.path()), "ab", "new").unwrap();
        assert_eq!(std::fs::read_to_string(file).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(cache.path().join("ab/menus.toml")).unwrap(), "older");
    }
}
