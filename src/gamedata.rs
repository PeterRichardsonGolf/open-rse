//! Finding the game's install and opening its files whatever the case of their names. The game
//! came from Windows, where case does not matter, so its files ask for `l_eairni.wav` when the
//! file is `L_EAIRNI.wav`.
//!
//! The code names game files as `data/...`. With an install chosen, those paths are read from
//! the install's `data` folder instead of the one in the current folder.

use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

// The install the game reads from, if not the current folder
static ROOT: OnceLock<PathBuf> = OnceLock::new();

// The games whose data we read, in the order we prefer them, with their default folder names
const GAMES: [&str; 2] = ["Rogue Spear", "Rainbow Six Black Ops"];

// A case repair slower than this is worth a warning
const SLOW: Duration = Duration::from_millis(5);

/// The path as it is on disk, matching each part of it in any case. An exact match wins over
/// one that differs only in case, and among those the first in sorted order.
pub fn resolve(path: &Path) -> Option<PathBuf> {
    let path = &rooted(ROOT.get().map(PathBuf::as_path), path);
    if path.exists() {
        return Some(path.to_path_buf());
    }
    let start = Instant::now();
    let mut real = PathBuf::new();
    for part in path.components() {
        let tried = real.join(part);
        real = if tried.exists() {
            tried
        } else {
            let want = part.as_os_str().to_str()?;
            let dir = if real.as_os_str().is_empty() { Path::new(".") } else { real.as_path() };
            let mut names: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name()).collect();
            names.sort();
            let found = names.into_iter().find(|n| n.to_str().is_some_and(|n| n.eq_ignore_ascii_case(want)))?;
            real.join(found)
        };
    }
    let took = start.elapsed();
    if took > SLOW {
        eprintln!("warning: finding {} took {:.1} ms", path.display(), took.as_secs_f64() * 1000.0);
    }
    Some(real)
}

/// Reads `data/...` from this install from now on. Only the first call counts.
pub fn set_root(dir: PathBuf) {
    let _ = ROOT.set(dir);
}

/// The install chosen with set_root, if any
pub fn root() -> Option<&'static Path> {
    ROOT.get().map(PathBuf::as_path)
}

// A path under data/ moves into the install
fn rooted(root: Option<&Path>, path: &Path) -> PathBuf {
    match (root, path.components().next()) {
        (Some(root), Some(Component::Normal(first))) if first.eq_ignore_ascii_case("data") => root.join(path),
        _ => path.to_path_buf(),
    }
}

/// Whether the folder holds a game's data: its maps and textures
pub fn is_install(dir: &Path) -> bool {
    ["data/map", "data/texture"].iter().all(|sub| {
        let path = dir.join(sub);
        path.is_dir() || resolve_here(&path).is_some_and(|p| p.is_dir())
    })
}

// resolve, without moving data/ into the chosen install
fn resolve_here(path: &Path) -> Option<PathBuf> {
    let mut real = PathBuf::new();
    for part in path.components() {
        let tried = real.join(part);
        real = if tried.exists() {
            tried
        } else {
            let want = part.as_os_str().to_str()?;
            let names = std::fs::read_dir(&real).ok()?.flatten().map(|e| e.file_name());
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
    fn data_paths_move_into_the_install() {
        let root = Path::new("/games/rs");
        assert_eq!(rooted(Some(root), Path::new("data/kit/a.wpn")), root.join("data/kit/a.wpn"));
        assert_eq!(rooted(Some(root), Path::new("Data/kit")), root.join("Data/kit"));
        assert_eq!(rooted(Some(root), Path::new("debug/shot.png")), Path::new("debug/shot.png"));
        assert_eq!(rooted(None, Path::new("data/kit")), Path::new("data/kit"));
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
