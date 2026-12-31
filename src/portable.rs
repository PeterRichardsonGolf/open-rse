//! The portable package. A file `portable.txt` beside the running program (or in the folder above,
//! when the program is in the package's `bin`) makes everything the engine writes go to a folder
//! `userdata` beside that file. Without the file nothing is different. Every program of the package
//! finds the same folder, from where it is itself.
//!
//! Also here: where the package's programs and `addons` are, as the launcher is on top and the
//! others are in `bin`.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
#[cfg(not(test))]
use std::sync::OnceLock;

/// The file that makes a copy portable
pub const MARKER: &str = "portable.txt";
/// The folder everything is written to, beside the marker
pub const FOLDER: &str = "userdata";
/// The folder of the package's other programs
const BIN: &str = "bin";

/// The folder the marker is in, for the program at `exe`
pub fn root_for(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let above = dir.parent().filter(|_| in_bin(dir));
    [Some(dir), above].into_iter().flatten().find(|d| d.join(MARKER).is_file()).map(Path::to_path_buf)
}

fn in_bin(dir: &Path) -> bool {
    dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case(BIN))
}

/// `userdata` under `root`, made and tried by writing a file in it
pub fn userdata_in(root: &Path) -> Result<PathBuf, String> {
    let dir = root.join(FOLDER);
    let tried = dir.join(format!(".rr-write-{}", std::process::id()));
    let done = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&tried, b""));
    let _ = std::fs::remove_file(&tried);
    done.map(|()| dir.clone()).map_err(|e| format!("{}: {e}", dir.display()))
}

#[derive(Clone)]
struct Found {
    root: PathBuf,
    written: bool,
}

fn look(root: PathBuf) -> Found {
    let written = userdata_in(&root).is_ok();
    Found { root, written }
}

/// The portable copy this program is in, looked at once
#[cfg(not(test))]
fn here() -> Option<Found> {
    static HERE: OnceLock<Option<Found>> = OnceLock::new();
    HERE.get_or_init(|| std::env::current_exe().ok().and_then(|e| root_for(&e)).map(look)).clone()
}

#[cfg(test)]
fn here() -> Option<Found> {
    TEST_ROOT.with(|r| r.borrow().clone()).map(look)
}

/// The portable copy's folder, None when this is none or its `userdata` cannot be written
pub fn root() -> Option<PathBuf> {
    here().filter(|c| c.written).map(|c| c.root)
}

/// The line to say when the copy is portable and `userdata` cannot be written
pub fn warning() -> Option<String> {
    here().filter(|c| !c.written).map(|_| format!("Portable: the {FOLDER} folder cannot be written, so your user folders are used."))
}

fn userdata() -> Option<PathBuf> {
    root().map(|r| r.join(FOLDER))
}

/// The base folder of one kind of file in a portable copy: what the caller set `xdg` to, else
/// `userdata/<sub>`. None when the copy is not portable, and the usual rule holds
pub fn base(var: &dyn Fn(&str) -> Option<OsString>, xdg: &str, sub: &str) -> Option<PathBuf> {
    let user = userdata()?;
    Some(var(xdg).map(PathBuf::from).filter(|d| d.is_absolute()).unwrap_or_else(|| user.join(sub)))
}

/// A path with its links followed where it can be (the nearest part that is there)
#[cfg(unix)]
fn real(path: &Path) -> PathBuf {
    let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let found = whole.ancestors().find_map(|a| Some((std::fs::canonicalize(a).ok()?, whole.strip_prefix(a).ok()?.to_path_buf())));
    match found {
        Some((there, rest)) if rest.as_os_str().is_empty() => there,
        Some((there, rest)) => there.join(rest),
        None => whole,
    }
}

#[cfg(not(unix))]
fn real(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Whether two paths are on one drive, and whether that is the drive the system or the user's home
/// is on
#[cfg(unix)]
fn drives(root: &Path, path: &Path) -> (bool, bool) {
    use std::os::unix::fs::MetadataExt;
    let drive = |p: &Path| p.ancestors().find_map(|a| std::fs::metadata(a).ok()).map(|m| m.dev());
    let of = drive(root);
    let home = std::env::var_os("HOME").and_then(|h| drive(Path::new(&h)));
    let system = of == drive(Path::new("/")) || of == home;
    // The unit tests' folders are on the system's drive: there they stand for a stick
    (of.is_some() && of == drive(path), system && !cfg!(test))
}

#[cfg(not(unix))]
fn drives(root: &Path, path: &Path) -> (bool, bool) {
    let drive = |p: &Path| match p.components().next() {
        Some(Component::Prefix(p)) => Some(p.as_os_str().to_ascii_lowercase()),
        _ => None,
    };
    let of = drive(root);
    let system = ["SystemDrive", "HOMEDRIVE"].iter().filter_map(std::env::var_os).any(|d| drive(Path::new(&d)) == of);
    (of.is_some() && of == drive(path), system && !cfg!(test))
}

/// Whether a path outside the copy's folder is kept from that folder: one on the same drive,
/// unless that is the system's
fn carried(same_drive: bool, system_drive: bool) -> bool {
    same_drive && !system_drive
}

fn same_part(a: Component, b: Component) -> bool {
    if cfg!(windows) {
        a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
    } else {
        a == b
    }
}

/// `path` as it is kept in a portable copy whose folder is `root`: from that folder (with `/`, so
/// that both systems read it) when it lies inside it or is carried with it, else as it is
pub fn shorten_in(root: &Path, path: &Path) -> String {
    let whole = path.to_string_lossy().into_owned();
    if !path.is_absolute() {
        return whole;
    }
    let (from, to) = (real(root), real(path));
    let a: Vec<Component> = from.components().collect();
    let b: Vec<Component> = to.components().collect();
    let common = a.iter().zip(&b).take_while(|(a, b)| same_part(**a, **b)).count();
    let ups = a.len() - common;
    if ups > 0 {
        let (same, system) = drives(&from, &to);
        if !carried(same, system) {
            return whole;
        }
    }
    let mut parts: Vec<String> = vec!["..".to_string(); ups];
    if ups == 0 {
        parts.push(".".to_string());
    }
    parts.extend(b[common..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    parts.join("/")
}

/// What a kept word names, `root` being the portable copy's folder: one that starts at that folder
/// ("." or "..") is read from it, any other is as it stands
pub fn expand_in(root: &Path, word: &str) -> PathBuf {
    if !matches!(word.split('/').next(), Some("." | "..")) {
        return PathBuf::from(word);
    }
    let mut out = real(root);
    for part in word.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                out.pop();
            }
            name => out.push(name),
        }
    }
    out
}

/// `shorten_in` for this program's copy; the path as it is when it is not portable
pub fn shorten(path: &Path) -> String {
    match root() {
        Some(root) => shorten_in(&root, path),
        None => path.to_string_lossy().into_owned(),
    }
}

/// `expand_in` for this program's copy; the word as it is when it is not portable
pub fn expand(word: &str) -> PathBuf {
    match root() {
        Some(root) => expand_in(&root, word),
        None => PathBuf::from(word),
    }
}

/// The package's program `name` for the program at `exe`: beside it, else in `bin`
pub fn program_for(exe: &Path, name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let beside = exe.with_file_name(&file);
    let below = beside.parent().map(|d| d.join(BIN).join(&file));
    below.filter(|b| !beside.is_file() && b.is_file()).unwrap_or(beside)
}

/// The folders a program's files are looked for in: its own, and the one above it when it is `bin`
fn program_folders(program: &Path) -> impl Iterator<Item = &Path> {
    let dir = program.parent();
    let above = dir.filter(|d| in_bin(d)).and_then(Path::parent);
    [dir, above].into_iter().flatten()
}

/// The `addons` folder that goes with the program at `program`: beside it, else above its `bin`
pub fn addons_of(program: &Path) -> PathBuf {
    let found = program_folders(program).map(|d| d.join("addons")).find(|d| d.is_dir());
    found.unwrap_or_else(|| program.parent().unwrap_or(Path::new(".")).join("addons"))
}

/// An add-on file or folder named from the game's folder ("addons/..."): there when it is, else
/// beside the program at `exe`, else above its `bin`
pub fn addon_for(exe: &Path, rel: &str) -> PathBuf {
    let named = PathBuf::from(rel);
    if named.exists() {
        return named;
    }
    program_folders(exe).map(|d| d.join(rel)).find(|p| p.exists()).unwrap_or(named)
}

/// `addon_for` this program
pub fn addon(rel: &str) -> PathBuf {
    match std::env::current_exe() {
        Ok(exe) => addon_for(&exe, rel),
        Err(_) => PathBuf::from(rel),
    }
}

/// The folder F2's dumps and clips go to: `debug` where the game runs, in a portable copy
/// `userdata/debug`
pub fn debug_dir() -> String {
    match userdata() {
        Some(user) => user.join("debug").display().to_string(),
        None => "debug".to_string(),
    }
}

/// Where short-lived files go: the system's temporary folder, in a portable copy `userdata/tmp`
pub fn temp_dir() -> PathBuf {
    match userdata() {
        Some(user) => user.join("tmp"),
        None => std::env::temp_dir(),
    }
}

#[cfg(test)]
thread_local! {
    static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Test only: this thread's programs are the portable copy in `root` until the guard is dropped
#[cfg(test)]
pub(crate) fn for_test(root: &Path) -> TestRoot {
    TEST_ROOT.with(|r| *r.borrow_mut() = Some(root.to_path_buf()));
    TestRoot
}

#[cfg(test)]
pub(crate) struct TestRoot;

#[cfg(test)]
impl Drop for TestRoot {
    fn drop(&mut self) {
        TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x").unwrap();
    }

    fn none(_: &str) -> Option<OsString> {
        None
    }

    #[test]
    fn the_marker_is_beside_the_program_or_above_its_bin() {
        let d = tempfile::tempdir().unwrap();
        let top = d.path();
        assert_eq!(root_for(&top.join("open-rse")), None);
        touch(&top.join(MARKER));
        assert_eq!(root_for(&top.join("open-rse")), Some(top.to_path_buf()));
        assert_eq!(root_for(&top.join("bin").join("rr")), Some(top.to_path_buf()));
        assert_eq!(root_for(&top.join("other").join("rr")), None, "only above bin");
    }

    #[test]
    fn userdata_is_made_and_one_that_cannot_be_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let made = userdata_in(d.path()).unwrap();
        assert_eq!(made, d.path().join(FOLDER));
        assert!(made.is_dir());
        assert_eq!(std::fs::read_dir(&made).unwrap().count(), 0, "the file it tried is gone");
        let blocked = tempfile::tempdir().unwrap();
        touch(&blocked.path().join(FOLDER));
        assert!(userdata_in(blocked.path()).is_err());
    }

    #[test]
    fn a_copy_that_cannot_be_written_uses_the_usual_folders_and_says_so() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(warning(), None);
        touch(&d.path().join(FOLDER));
        let _copy = for_test(d.path());
        assert_eq!(root(), None);
        assert_eq!(base(&none, "XDG_DATA_HOME", "data"), None);
        let said = warning().expect("a line");
        assert!(said.contains(FOLDER) && !said.contains('\n'), "{said}");
    }

    #[test]
    fn the_callers_xdg_folder_still_wins() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(base(&none, "XDG_DATA_HOME", "data"), None, "not portable");
        let _copy = for_test(d.path());
        assert_eq!(base(&none, "XDG_DATA_HOME", "data"), Some(d.path().join("userdata/data")));
        let set = |n: &str| (n == "XDG_DATA_HOME").then(|| OsString::from(if cfg!(windows) { r"C:\x" } else { "/x" }));
        assert_eq!(base(&set, "XDG_DATA_HOME", "data"), Some(PathBuf::from(set("XDG_DATA_HOME").unwrap())));
        let relative = |_: &str| Some(OsString::from("x"));
        assert_eq!(base(&relative, "XDG_DATA_HOME", "data"), Some(d.path().join("userdata/data")), "a relative one counts as unset");
    }

    #[test]
    fn all_four_folders_are_under_userdata() {
        let d = tempfile::tempdir().unwrap();
        let _copy = for_test(d.path());
        let user = d.path().join(FOLDER);
        let all = |_: &str| None;
        for windows in [false, true] {
            let env = |n: &str| (n == "APPDATA" || n == "HOME").then(|| d.path().join("home").into_os_string());
            assert_eq!(crate::config::path_for(windows, env), Ok(user.join("config/rogue-reborn/config.cfg")));
        }
        assert_eq!(crate::gamedata::user_data_dir_for(all), Some(user.join("data/rogue-reborn")));
        assert_eq!(crate::shell::layout::menus_cache_dir_for(all), Some(user.join("cache/open-rse")));
        assert_eq!(crate::sim::tactical::cache::dir_for(all), Some(user.join("cache/rogue-reborn/tactical")));
        assert_eq!(debug_dir(), user.join("debug").display().to_string());
        assert_eq!(temp_dir(), user.join("tmp"));
    }

    #[test]
    fn without_the_marker_dumps_and_short_lived_files_are_where_they_were() {
        assert_eq!(debug_dir(), "debug");
        assert_eq!(temp_dir(), std::env::temp_dir());
        assert_eq!(shorten(&std::env::temp_dir()), std::env::temp_dir().display().to_string());
        assert_eq!(expand("../x"), PathBuf::from("../x"));
    }

    #[test]
    fn a_path_on_the_copys_drive_is_kept_from_the_copys_folder() {
        let stick = tempfile::tempdir().unwrap();
        let root = stick.path().join("open-rse");
        std::fs::create_dir_all(root.join("games/inside")).unwrap();
        std::fs::create_dir_all(stick.path().join("Games/Black Ops")).unwrap();
        assert_eq!(shorten_in(&root, &root.join("games/inside")), "./games/inside");
        assert_eq!(shorten_in(&root, &stick.path().join("Games/Black Ops")), "../Games/Black Ops");
        assert_eq!(shorten_in(&root, &root), ".");
        assert_eq!(expand_in(&root, "./games/inside"), root.join("games").join("inside"));
        assert_eq!(expand_in(&root, "../Games/Black Ops"), stick.path().join("Games").join("Black Ops"));
        assert_eq!(expand_in(&root, "."), root);
        // Another drive, and a whole path kept by an older copy
        if cfg!(target_os = "linux") {
            assert_eq!(shorten_in(&root, Path::new("/proc/self")), "/proc/self");
        }
        let old = stick.path().join("Games/Black Ops");
        assert_eq!(expand_in(&root, &old.display().to_string()), old);
    }

    #[test]
    fn on_the_systems_own_drive_only_what_is_in_the_copys_folder_is_kept_from_it() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("open-rse");
        std::fs::create_dir_all(root.join("games")).unwrap();
        std::fs::create_dir_all(d.path().join("Games")).unwrap();
        assert!(!carried(true, true), "the system's drive never changes its name");
        assert!(carried(true, false));
        assert!(!carried(false, false), "another drive");
    }

    /// The stick is unplugged and comes back under another name: the game folder is still found, and
    /// the saves kept for it are still its saves
    #[test]
    fn a_stick_with_another_name_keeps_its_game_folder_and_its_saves() {
        let d = tempfile::tempdir().unwrap();
        let (first, second) = (d.path().join("e"), d.path().join("f"));
        std::fs::create_dir_all(first.join("Games/BO")).unwrap();
        std::fs::create_dir_all(first.join("open-rse")).unwrap();
        let cfg = first.join("open-rse/userdata/config/rogue-reborn/config.cfg");
        let (key, recent) = {
            let _copy = for_test(&first.join("open-rse"));
            crate::config::set_values(&cfg, &[("game_dir", &first.join("Games/BO").display().to_string())]).unwrap();
            assert!(std::fs::read_to_string(&cfg).unwrap().contains("../Games/BO"));
            assert_eq!(crate::config::saved_game_dir(&cfg), Some(first.join("Games").join("BO")));
            let plan = first.join("open-rse/userdata/data/rogue-reborn/plan/a.pln");
            let file = cfg.with_file_name("launcher-recent.txt");
            let entry = crate::launcher::recent::Recent {
                mission: "cl01".into(), difficulty: crate::mission::Difficulty::Medium, kind: String::new(), plan: Some(plan.clone()),
                squad_plan: None, observe: false, terrorists: None,
            };
            crate::launcher::recent::save(&file, &[entry]).unwrap();
            assert!(!std::fs::read_to_string(&file).unwrap().contains(&first.display().to_string()));
            assert_eq!(crate::launcher::recent::load(&file)[0].plan, Some(plan));
            (crate::datapath::install_key(&first.join("Games/BO")), file.strip_prefix(&first).unwrap().to_path_buf())
        };
        std::fs::rename(&first, &second).unwrap();
        let _copy = for_test(&second.join("open-rse"));
        let cfg = second.join("open-rse/userdata/config/rogue-reborn/config.cfg");
        assert_eq!(crate::config::saved_game_dir(&cfg), Some(second.join("Games").join("BO")));
        assert_eq!(crate::datapath::install_key(&second.join("Games/BO")), key);
        assert_eq!(crate::launcher::recent::load(&second.join(recent))[0].plan, Some(second.join("open-rse/userdata/data/rogue-reborn/plan/a.pln")));
    }

    #[test]
    fn an_old_whole_path_line_still_reads() {
        let d = tempfile::tempdir().unwrap();
        let _copy = for_test(d.path());
        let cfg = d.path().join("config.cfg");
        let game = std::env::temp_dir().join("Black Ops");
        std::fs::write(&cfg, format!("game_dir \"{}\"\n", game.display().to_string().replace('\\', "\\\\"))).unwrap();
        assert_eq!(crate::config::saved_game_dir(&cfg), Some(game));
    }

    #[test]
    fn the_launcher_finds_the_game_beside_itself_or_in_bin() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("open-rse");
        let rr = format!("rr{}", std::env::consts::EXE_SUFFIX);
        assert_eq!(program_for(&exe, "rr"), d.path().join(&rr), "neither there: beside, to be named in the failure");
        touch(&d.path().join("bin").join(&rr));
        assert_eq!(program_for(&exe, "rr"), d.path().join("bin").join(&rr));
        touch(&d.path().join(&rr));
        assert_eq!(program_for(&exe, "rr"), d.path().join(&rr));
    }

    #[test]
    fn addons_are_found_beside_the_programs_folder_above_bin() {
        let d = tempfile::tempdir().unwrap();
        let top = d.path();
        let rr = top.join("bin/rr");
        assert_eq!(addons_of(&rr), top.join("bin/addons"), "none: where it was looked for before");
        touch(&top.join("addons/rr-test-only/a.png"));
        assert_eq!(addons_of(&rr), top.join("addons"));
        assert_eq!(addon_for(&rr, "addons/rr-test-only/a.png"), top.join("addons/rr-test-only/a.png"));
        assert_eq!(addon_for(&top.join("open-rse"), "addons/rr-test-only"), top.join("addons/rr-test-only"));
        assert_eq!(addon_for(&rr, "addons/rr-test-only/none"), PathBuf::from("addons/rr-test-only/none"), "none anywhere: as named");
        touch(&top.join("bin/addons/rr-test-only/a.png"));
        assert_eq!(addons_of(&rr), top.join("bin/addons"));
    }

    /// An update as a launcher makes one: the new release's files are copied over the old ones and
    /// the rest stays
    #[test]
    fn an_update_over_a_portable_copy_keeps_its_settings_and_saves() {
        fn over(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for e in std::fs::read_dir(from).unwrap().flatten() {
                let dest = to.join(e.file_name());
                if e.path().is_dir() {
                    over(&e.path(), &dest);
                } else {
                    std::fs::copy(e.path(), dest).unwrap();
                }
            }
        }
        let d = tempfile::tempdir().unwrap();
        let (old, new) = (d.path().join("installed"), d.path().join("release"));
        for (dir, what) in [(&old, "old"), (&new, "new")] {
            for f in [MARKER, "open-rse", "bin/rr"] {
                touch(&dir.join(f));
                std::fs::write(dir.join(f), what).unwrap();
            }
        }
        let _copy = for_test(&old);
        let none = |_: &str| None;
        let cfg = crate::config::path_for(false, none).unwrap();
        crate::config::set_values(&cfg, &[("hud_scale", "1.5")]).unwrap();
        let save = crate::gamedata::user_data_dir_for(none).unwrap().join("saves/x/pack/camp0001.cmp");
        touch(&save);
        assert!(!new.join(FOLDER).exists(), "a release carries no userdata");
        over(&new, &old);
        assert_eq!(std::fs::read_to_string(old.join("bin/rr")).unwrap(), "new");
        assert_eq!(crate::config::saved_value(&Ok(cfg), "hud_scale").as_deref(), Some("1.5"));
        assert_eq!(std::fs::read_to_string(save).unwrap(), "x");
    }
}
