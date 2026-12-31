//! The one way the launcher reads and writes the small files it keeps (the options, the lists' orders, the favourites, the
//! player's crosshairs): a file that cannot be read is held, never replaced by what little the launcher knows; the lines it
//! does not know (a newer launcher's) stay; and a file is written whole beside its place first, then moved over it, so it
//! is the old text or the new one, never half of either.

use std::io::{Error, Result};
use std::path::{Path, PathBuf};

/// The text of `file`, empty when there is no such file; an error when it is there and does not read as text
pub fn read(file: &Path) -> Result<String> {
    match std::fs::read(file) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|_| Error::other("the file there does not read, so it is left as it is")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(Error::new(e.kind(), format!("the file there does not read, so it is left as it is ({e})"))),
    }
}

/// Writes what `make` makes of the file's text now to `file`; a file that cannot be read is left as it is, with an error
pub fn save(file: &Path, make: impl FnOnce(&str) -> String) -> Result<()> {
    let old = read(file)?;
    write(file, &make(&old))
}

/// Writes `text` to `file`, making its folder when needed: whole or not at all
pub fn write(file: &Path, text: &str) -> Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = named(file, |name| format!(".{name}.{}", std::process::id()))?;
    std::fs::write(&part, text).and_then(|_| std::fs::rename(&part, file)).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

/// The lines of `text` that `known` does not take, as they are
pub fn others(text: &str, mut known: impl FnMut(&str) -> bool) -> String {
    text.lines().filter(|l| !known(l)).map(|l| format!("{l}\n")).collect()
}

/// Moves `file` beside itself to a name no file has yet ("options.txt.old", then "options.txt.old2"): where it went
pub fn set_aside(file: &Path) -> Result<PathBuf> {
    for n in 1usize.. {
        let to = named(file, |name| if n == 1 { format!("{name}.old") } else { format!("{name}.old{n}") })?;
        if std::fs::symlink_metadata(&to).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            std::fs::rename(file, &to)?;
            return Ok(to);
        }
    }
    unreachable!("a folder holds fewer files than numbers there are")
}

fn named(file: &Path, name: impl FnOnce(&str) -> String) -> Result<PathBuf> {
    let own = file.file_name().ok_or_else(|| Error::other("no file name"))?.to_string_lossy();
    Ok(file.with_file_name(name(&own)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_made_changed_and_held_when_it_does_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub").join("f.txt");
        save(&file, |old| format!("{old}a=1\n")).unwrap();
        save(&file, |old| format!("{old}b=2\n")).unwrap();
        assert_eq!(read(&file).unwrap(), "a=1\nb=2\n");
        std::fs::write(&file, b"\xff").unwrap();
        assert!(read(&file).is_err());
        assert!(save(&file, |_| panic!("made nothing of a file that does not read")).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"\xff");
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "no part file is left");
    }

    #[test]
    fn files_put_aside_never_take_each_others_place() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f.txt");
        let put = |text: &str| {
            std::fs::write(&file, text).unwrap();
            set_aside(&file).unwrap()
        };
        let (a, b) = (put("first"), put("second"));
        assert!(!file.exists());
        assert_eq!((std::fs::read_to_string(a).unwrap(), std::fs::read_to_string(b).unwrap()), ("first".to_string(), "second".to_string()));
    }
}
