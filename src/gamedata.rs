//! Opening the game's files whatever the case of their names. The game came from Windows, where
//! case does not matter, so its files ask for `l_eairni.wav` when the file is `L_EAIRNI.wav`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// A case repair slower than this is worth a warning
const SLOW: Duration = Duration::from_millis(5);

/// The path as it is on disk, matching each part of it in any case. An exact match wins over
/// one that differs only in case, and among those the first in sorted order.
pub fn resolve(path: &Path) -> Option<PathBuf> {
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
