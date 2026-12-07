//! Finding the game's install and opening its files whatever the case of their names. The game
//! came from Windows, where case does not matter, so its files ask for `l_eairni.wav` when the
//! file is `L_EAIRNI.wav`.
//!
//! The code names game files as `data/...`. With an install chosen, those paths are read from
//! the install's `data` folder instead of the one in the current folder.

use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

// The install the game reads from, and where its data/ paths are looked for
struct Install {
    root: Option<PathBuf>,
    sources: Vec<Source>,
}

// A folder laid out like data/, and the folders in it (kit, mission, texture), as named on disk
struct Source {
    dir: PathBuf,
    folders: Vec<std::ffi::OsString>,
}

static INSTALL: OnceLock<Install> = OnceLock::new();

// The games whose data we read, in the order we prefer them, with their default folder names
const GAMES: [&str; 2] = ["Rogue Spear", "Rainbow Six Black Ops"];

// The mod whose files come first after the game's own: Black Ops keeps Rogue Spear's missions and
// kits in it
const FIRST_MOD: &str = "Rainbow Six";

// A lookup slower than this is worth a warning
const SLOW: Duration = Duration::from_millis(5);

/// Reads `data/...` from this install from now on, its mods included. It has to come before any
/// file is read: after that the current folder has been chosen and this does nothing.
pub fn set_root(dir: PathBuf) {
    let sources = sources_of(&dir);
    let _ = INSTALL.set(Install { root: Some(dir), sources });
}

/// The install chosen with set_root, if any
pub fn root() -> Option<&'static Path> {
    install().root.as_deref()
}

fn install() -> &'static Install {
    INSTALL.get_or_init(|| Install { root: None, sources: sources_of(Path::new("")) })
}

// Where a data/ path can be, in order. With a ModsSettings.txt in the install, the original's
// order: the listed mods, the last listed first, then the install's data folder. The mods it does
// not list come after the data folder, the first mod ("Rainbow Six") before the rest in name
// order. A mod's folders are like data's: mods/NAME/kit.
fn sources_of(root: &Path) -> Vec<Source> {
    let folders_in = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()
    };
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut mods = resolve_here(&root.join("mods")).map(|d| folders_in(&d)).unwrap_or_default();
    mods.sort_by_key(|p| {
        let name = name_of(p);
        (name != FIRST_MOD.to_lowercase(), name)
    });
    let listed = resolve_here(&root.join(crate::datapath::MODS_SETTINGS)).and_then(|p| std::fs::read(p).ok())
        .map(|b| crate::datapath::read_mods_settings(&String::from_utf8_lossy(&b))).unwrap_or_default();
    let mut active: Vec<PathBuf> = Vec::new();
    for name in listed.iter().rev() {
        if let Some(i) = mods.iter().position(|p| name_of(p) == name.to_lowercase()) {
            active.push(mods.remove(i));
        }
    }
    let data = resolve_here(&root.join("data")).unwrap_or_else(|| root.join("data"));
    active.into_iter().chain(std::iter::once(data)).chain(mods).map(|dir| {
        let folders = folders_in(&dir).iter().filter_map(|p| p.file_name().map(|n| n.to_os_string())).collect();
        Source { dir, folders }
    }).collect()
}

// The rest of a path under data/, if it is one
fn under_data(path: &Path) -> Option<&Path> {
    let mut parts = path.components();
    match parts.next() {
        Some(Component::Normal(first)) if first.eq_ignore_ascii_case("data") => Some(parts.as_path()),
        _ => None,
    }
}

// Where a path can be: for a data/ path, the same path in each source that has its first folder
fn places_of(sources: &[Source], path: &Path) -> Vec<PathBuf> {
    let Some(rest) = under_data(path) else { return vec![path.to_path_buf()] };
    let mut parts = rest.components();
    let Some(Component::Normal(first)) = parts.next() else {
        return sources.iter().map(|s| s.dir.clone()).collect();
    };
    sources.iter().filter_map(|s| {
        let folder = s.folders.iter().find(|f| f.eq_ignore_ascii_case(first))?;
        Some(s.dir.join(folder).join(parts.as_path()))
    }).collect()
}

/// The file as it is on disk. A data/ path is looked for in the install's data folder, then in
/// its mods. Each part of the path matches in any case. An exact match wins over one that
/// differs only in case, and among those the first in sorted order.
pub fn resolve(path: &Path) -> Option<PathBuf> {
    let start = Instant::now();
    let found = resolve_in(&install().sources, path);
    warn_if_slow(start, "finding", path);
    found
}

fn resolve_in(sources: &[Source], path: &Path) -> Option<PathBuf> {
    places_of(sources, path).iter().find_map(|p| resolve_here(p))
}

/// Every file in a data folder, from the install and its mods. A name in an earlier source hides
/// the same name, in any case, in a later one. Sorted by name, ignoring case.
pub fn list(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let dir = dir.as_ref();
    let start = Instant::now();
    let files = list_in(&install().sources, dir, true);
    warn_if_slow(start, "listing", dir);
    files
}

/// Every file in a data folder, from the install and its mods, keeping files that share a name.
/// Black Ops mods have plans of the same name for different maps. In source order, then by name.
pub fn list_every(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let dir = dir.as_ref();
    let start = Instant::now();
    let files = list_in(&install().sources, dir, false);
    warn_if_slow(start, "listing", dir);
    files
}

fn list_in(sources: &[Source], dir: &Path, hide_repeats: bool) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    for place in places_of(sources, dir).iter().filter_map(|p| resolve_here(p)) {
        let Ok(entries) = std::fs::read_dir(&place) else { continue };
        let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if !hide_repeats || seen.insert(path.file_name().map(|n| n.to_string_lossy().to_lowercase())) {
                files.push(path);
            }
        }
    }
    if hide_repeats {
        files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    }
    files
}

fn warn_if_slow(start: Instant, what: &str, path: &Path) {
    let took = start.elapsed();
    if took > SLOW {
        eprintln!("warning: {what} {} took {:.1} ms", path.display(), took.as_secs_f64() * 1000.0);
    }
}

/// Whether the folder holds a game's data: its maps and textures
pub fn is_install(dir: &Path) -> bool {
    ["data/map", "data/texture"].iter().all(|sub| resolve_here(&dir.join(sub)).is_some_and(|p| p.is_dir()))
}

// The path as it is on disk, matching each part in any case
fn resolve_here(path: &Path) -> Option<PathBuf> {
    if path.exists() {
        return Some(path.to_path_buf());
    }
    let mut real = PathBuf::new();
    for part in path.components() {
        let tried = real.join(part);
        real = if tried.exists() {
            tried
        } else {
            let want = part.as_os_str().to_str()?;
            let dir = if real.as_os_str().is_empty() { Path::new(".") } else { real.as_path() };
            let names = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name());
            real.join(names.filter(|n| n.to_str().is_some_and(|n| n.eq_ignore_ascii_case(want))).min()?)
        };
    }
    Some(real)
}

/// Where to read the game from, and why. `None` reads ./data, as when no install is chosen.
/// In order: --game-dir, ./data, the folder saved in the config, then the usual install places,
/// Rogue Spear before Black Ops.
pub fn find_install(flag: Option<&Path>, saved: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if let Some(dir) = flag {
        return if is_install(dir) {
            Ok(Some(dir.to_path_buf()))
        } else {
            Err(format!("--game-dir {}: no game data there (it needs data/map and data/texture)", dir.display()))
        };
    }
    if Path::new("data").is_dir() {
        return Ok(None);
    }
    let found = saved.map(Path::to_path_buf).into_iter().chain(install_places()).find(|d| is_install(d));
    if found.is_none() {
        eprintln!("warning: no game data found. Copy the game's data folder here, or pass --game-dir with the game's install folder.");
    }
    Ok(found)
}

// Where Rogue Spear and Black Ops are usually installed on this machine
fn install_places() -> Vec<PathBuf> {
    let mut places = Vec::new();
    if cfg!(windows) {
        places.extend(registry(r"HKLM\SOFTWARE\WOW6432Node\Red Storm Entertainment\Rogue Spear", "InstallationPath"));
        places.extend(uninstall_entries("Black Ops"));
        let program_files = ["ProgramFiles(x86)", "ProgramFiles"].iter().filter_map(|v| std::env::var_os(v)).map(PathBuf::from).collect();
        places.extend(game_folders(program_files));
    } else {
        // Wine prefixes: the chosen one, the default, Lutris's and Bottles'
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut prefixes: Vec<PathBuf> = std::env::var_os("WINEPREFIX").map(PathBuf::from).into_iter().collect();
        if let Some(home) = &home {
            prefixes.push(home.join(".wine"));
            for dir in [home.join("Games"), home.join(".local/share/bottles/bottles")] {
                let mut found: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
                found.sort();
                prefixes.extend(found);
            }
        }
        let program_files = prefixes.iter().flat_map(|p| [p.join("drive_c/Program Files (x86)"), p.join("drive_c/Program Files")]).collect();
        places.extend(game_folders(program_files));
    }
    places
}

// Each game's default folder under each Program Files folder, the preferred game first
fn game_folders(program_files: Vec<PathBuf>) -> Vec<PathBuf> {
    GAMES.iter().flat_map(|game| program_files.iter().map(move |pf| pf.join("Red Storm Entertainment").join(game))).collect()
}

// The install folders of the programs whose name in Windows' list of installed programs has
// these words in it. Installers differ in where they put the entry, so all three lists are read.
fn uninstall_entries(name: &str) -> Vec<PathBuf> {
    let lists = [
        r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ];
    lists.iter()
        .flat_map(|list| keys_named(&reg(&["query", list, "/s", "/f", name, "/d"]), name))
        .filter_map(|key| registry(&key, "InstallLocation"))
        .collect()
}

// The keys in `reg query /s` output whose DisplayName has these words in it
fn keys_named(text: &str, name: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut key = None;
    for line in text.lines() {
        if line.starts_with("HKEY_") {
            key = Some(line.trim().to_string());
        } else if let (Some(k), Some(shown)) = (&key, registry_value(line, "DisplayName")) {
            if shown.to_string_lossy().contains(name) && !keys.contains(k) {
                keys.push(k.clone());
            }
        }
    }
    keys
}

// A text value from the Windows registry
fn registry(key: &str, value: &str) -> Option<PathBuf> {
    registry_value(&reg(&["query", key, "/v", value]), value)
}

// What `reg` prints
fn reg(args: &[&str]) -> String {
    let mut command = std::process::Command::new("reg");
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashes up
        command.creation_flags(0x0800_0000);
    }
    command.output().map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default()
}

// The value in `reg query` output: "    InstallationPath    REG_SZ    C:\Games\Rogue Spear"
fn registry_value(text: &str, value: &str) -> Option<PathBuf> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(value)?.trim_start().strip_prefix("REG_SZ")?.trim();
        (!rest.is_empty()).then(|| PathBuf::from(rest))
    })
}

// The error to give when no case of the path exists
fn not_found(path: &Path) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, format!("{}: no such file in any case", path.display()))
}

pub fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let path = path.as_ref();
    std::fs::read(resolve(path).ok_or_else(|| not_found(path))?)
}

pub fn read_to_string(path: impl AsRef<Path>) -> std::io::Result<String> {
    let path = path.as_ref();
    std::fs::read_to_string(resolve(path).ok_or_else(|| not_found(path))?)
}

pub fn read_dir(path: impl AsRef<Path>) -> std::io::Result<std::fs::ReadDir> {
    let path = path.as_ref();
    std::fs::read_dir(resolve(path).ok_or_else(|| not_found(path))?)
}

pub fn open(path: impl AsRef<Path>) -> std::io::Result<std::fs::File> {
    let path = path.as_ref();
    std::fs::File::open(resolve(path).ok_or_else(|| not_found(path))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A new folder where case matters, as on Linux, or None where Windows will not allow it
    fn case_sensitive_dir(name: &str) -> Option<PathBuf> {
        let dir = std::env::temp_dir().join(format!("rogue-reborn-case-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).ok()?;
        if cfg!(windows) {
            let made = std::process::Command::new("fsutil").args(["file", "setCaseSensitiveInfo"]).arg(&dir).arg("enable")
                .output().is_ok_and(|o| o.status.success());
            if !made {
                eprintln!("skipped: cannot make a case-sensitive folder here");
                return None;
            }
        }
        Some(dir)
    }

    #[test]
    fn a_path_is_found_whatever_its_case() {
        let Some(dir) = case_sensitive_dir("find") else { return };
        std::fs::create_dir_all(dir.join("Sound/English")).unwrap();
        std::fs::write(dir.join("Sound/English/L_EAIRNI.wav"), "wav").unwrap();
        let asked = dir.join("sound/english/l_eairni.wav");
        assert!(std::fs::read(&asked).is_err(), "the folder should be case-sensitive");
        assert_eq!(resolve(&asked), Some(dir.join("Sound/English/L_EAIRNI.wav")));
        assert_eq!(read_to_string(dir.join("SOUND/english/L_eairni.WAV")).unwrap(), "wav");
        assert!(read_dir(dir.join("sound")).is_ok());
        assert_eq!(resolve(&dir.join("sound/nothing.wav")), None);
        assert_eq!(read(dir.join("sound/nothing.wav")).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn data_paths_are_looked_for_in_each_source() {
        let source = |dir: &str, folders: &[&str]| Source { dir: PathBuf::from(dir), folders: folders.iter().map(|f| f.into()).collect() };
        let sources = [source("game/data", &["kit", "map"]), source("game/mods/A", &["KIT"]), source("game/mods/B", &["sound"])];
        assert_eq!(places_of(&sources, Path::new("data/kit/a.wpn")), [Path::new("game/data/kit/a.wpn"), Path::new("game/mods/A/KIT/a.wpn")]);
        assert_eq!(places_of(&sources, Path::new("Data/Kit")), [Path::new("game/data/kit"), Path::new("game/mods/A/KIT")]);
        assert_eq!(places_of(&sources, Path::new("data/map/rm01")), [Path::new("game/data/map/rm01")]);
        assert_eq!(places_of(&sources, Path::new("data/motion/a.dam")), Vec::<PathBuf>::new());
        assert_eq!(places_of(&sources, Path::new("debug/shot.png")), [Path::new("debug/shot.png")]);
    }

    // An install with a few mods, in a new folder
    fn install_with_mods(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rogue-reborn-mods-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (file, text) in [("data/kit/a.wpn", "game"), ("Mods/Take Down/kit/a.wpn", "take down"), ("Mods/Take Down/kit/b.wpn", "take down"),
            ("Mods/Rainbow Six/KIT/B.wpn", "rainbow six"), ("Mods/Rainbow Six/KIT/c.wpn", "rainbow six"), ("Mods/Black Thorn/mission/BT01.mis", "black thorn")] {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    #[test]
    fn the_game_comes_first_then_rainbow_six_then_the_other_mods() {
        let dir = install_with_mods("order");
        let names: Vec<String> = sources_of(&dir).iter().map(|s| s.dir.strip_prefix(&dir).unwrap().display().to_string().replace('\\', "/").to_lowercase()).collect();
        assert_eq!(names, ["data", "mods/rainbow six", "mods/black thorn", "mods/take down"]);
        let sources = sources_of(&dir);
        let read = |p: &str| std::fs::read_to_string(resolve_in(&sources, Path::new(p)).unwrap()).unwrap();
        assert_eq!(read("data/kit/a.wpn"), "game");
        assert_eq!(read("data/kit/b.wpn"), "rainbow six");
        assert_eq!(read("data/mission/bt01.mis"), "black thorn");
        assert_eq!(resolve_in(&sources, Path::new("data/kit/d.wpn")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_mods_the_original_lists_come_before_the_game_the_last_listed_first() {
        let dir = install_with_mods("settings");
        std::fs::write(dir.join("modssettings.txt"), "// list\n\"\\mods\\Rainbow Six\"\n\"\\mods\\Take Down\"\n\"\\mods\\Gone\"\n").unwrap();
        let sources = sources_of(&dir);
        let names: Vec<String> = sources.iter().map(|s| s.dir.strip_prefix(&dir).unwrap().display().to_string().replace('\\', "/").to_lowercase()).collect();
        assert_eq!(names, ["mods/take down", "mods/rainbow six", "data", "mods/black thorn"]);
        let read = |p: &str| std::fs::read_to_string(resolve_in(&sources, Path::new(p)).unwrap()).unwrap();
        assert_eq!(read("data/kit/a.wpn"), "take down");
        assert_eq!(read("data/kit/b.wpn"), "take down");
        assert_eq!(read("data/kit/c.wpn"), "rainbow six");
        assert_eq!(read("data/mission/bt01.mis"), "black thorn");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_listing_merges_the_sources_and_the_first_name_wins() {
        let dir = install_with_mods("list");
        let sources = sources_of(&dir);
        let kits: Vec<String> = list_in(&sources, Path::new("data/kit"), true).iter()
            .map(|p| format!("{}={}", p.file_name().unwrap().to_string_lossy(), std::fs::read_to_string(p).unwrap())).collect();
        assert_eq!(kits, ["a.wpn=game", "B.wpn=rainbow six", "c.wpn=rainbow six"]);
        assert!(list_in(&sources, Path::new("data/nothing"), true).is_empty());
        let every: Vec<String> = list_in(&sources, Path::new("data/kit"), false).iter()
            .map(|p| format!("{}={}", p.file_name().unwrap().to_string_lossy(), std::fs::read_to_string(p).unwrap())).collect();
        assert_eq!(every, ["a.wpn=game", "B.wpn=rainbow six", "c.wpn=rainbow six", "a.wpn=take down", "b.wpn=take down"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_registry_value_is_read_from_reg_output() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Red Storm Entertainment\\Rogue Spear\r\n    InstallationPath    REG_SZ    C:\\Program Files (x86)\\Red Storm Entertainment\\Rogue Spear\r\n\r\n";
        assert_eq!(registry_value(text, "InstallationPath"), Some(PathBuf::from(r"C:\Program Files (x86)\Red Storm Entertainment\Rogue Spear")));
        assert_eq!(registry_value(text, "InstallLocation"), None);
        assert_eq!(registry_value("ERROR: The system was unable to find the specified registry key or value.", "InstallLocation"), None);
    }

    #[test]
    fn programs_are_found_by_their_name_in_the_uninstall_list() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\Uninstall\\{GAME}_is1\r\n    InstallLocation    REG_SZ    D:\\Games\\R6BO\\\r\n\
            \x20   DisplayName    REG_SZ    Rainbow Six: Black Ops version 2.0\r\n\r\n\
            HKEY_LOCAL_MACHINE\\Uninstall\\Other\r\n    Comments    REG_SZ    Not Black Ops, only its notes\r\n\r\n\
            End of search: 3 match(es) found.\r\n";
        assert_eq!(keys_named(text, "Black Ops"), ["HKEY_LOCAL_MACHINE\\Uninstall\\{GAME}_is1"]);
        assert!(keys_named("\r\nEnd of search: 0 match(es) found.\r\n", "Black Ops").is_empty());
    }

    #[test]
    fn rogue_spear_is_looked_for_before_black_ops() {
        let places = game_folders(vec![PathBuf::from("A"), PathBuf::from("B")]);
        let names: Vec<String> = places.iter().map(|p| p.display().to_string().replace('\\', "/")).collect();
        assert_eq!(names, ["A/Red Storm Entertainment/Rogue Spear", "B/Red Storm Entertainment/Rogue Spear",
            "A/Red Storm Entertainment/Rainbow Six Black Ops", "B/Red Storm Entertainment/Rainbow Six Black Ops"]);
    }

    #[test]
    fn an_install_has_maps_and_textures() {
        let dir = std::env::temp_dir().join(format!("rogue-reborn-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Data/Map")).unwrap();
        assert!(!is_install(&dir));
        std::fs::create_dir_all(dir.join("Data/TEXTURE")).unwrap();
        assert!(is_install(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_exact_match_wins_then_the_first_sorted() {
        let Some(dir) = case_sensitive_dir("pick") else { return };
        for name in ["a.txt", "A.txt", "B.txt", "b.TXT"] {
            std::fs::write(dir.join(name), name).unwrap();
        }
        assert_eq!(resolve(&dir.join("a.txt")), Some(dir.join("a.txt")));
        assert_eq!(resolve(&dir.join("A.txt")), Some(dir.join("A.txt")));
        assert_eq!(resolve(&dir.join("b.txt")), Some(dir.join("B.txt")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
