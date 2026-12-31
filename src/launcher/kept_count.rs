//! The number of terrorists the player last set on the MISSION page, kept in `launcher-counts.txt` beside the launcher's
//! options, so it is there the next time, whether or not a game was started with it.

use std::path::{Path, PathBuf};

const KEY: &str = "terrorists";

/// The file the number is kept in: beside the launcher's options
pub fn path() -> Option<PathBuf> {
    super::options::path().and_then(|p| p.parent().map(|d| d.join("launcher-counts.txt")))
}

/// The number kept in `file`, within what a hunt takes; none when there is no such file or it does not say
pub fn load(file: &Path) -> Option<u32> {
    let text = super::keep_file::read(file).ok()?;
    let n = text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == KEY)?.1.trim().parse::<u32>().ok()?;
    Some(n.clamp(crate::shell::TERRORISTS.0, crate::mission::HUNT_MOST as u32))
}

/// Writes the number to `file`; the lines this launcher does not know stay
pub fn save(file: &Path, terrorists: u32) -> std::io::Result<()> {
    let known = |line: &str| line.split_once('=').is_some_and(|(k, _)| k.trim() == KEY);
    super::keep_file::save(file, |old| format!("{KEY}={terrorists}\n") + &super::keep_file::others(old, known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_number_comes_back_and_other_lines_stay() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub").join("launcher-counts.txt");
        assert_eq!(load(&file), None, "no file");
        save(&file, 50).unwrap();
        assert_eq!(load(&file), Some(50));
        std::fs::write(&file, "terrorists=50\nlater=7\n").unwrap();
        save(&file, 35).unwrap();
        assert_eq!((load(&file), std::fs::read_to_string(&file).unwrap().contains("later=7")), (Some(35), true));
        for (text, want) in [("terrorists=many\n", None), ("", None), ("terrorists=0\n", Some(crate::shell::TERRORISTS.0)), ("terrorists=9999\n", Some(crate::mission::HUNT_MOST as u32))] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(load(&file), want, "{text:?}");
        }
    }
}
