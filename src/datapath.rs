//! Where the game's files are found: the active mods over `data/`, as the original's file finder
//! does.
//!
//! The original reads the active mods
//! from `ModsSettings.txt` in the game folder: a comment line, then one quoted `"\mods\<name>"` a
//! line. Each mod folder mirrors `data/` (`bitmap/`, `shell/`, `text/`...). Its file finder walks
//! the search path from the last path added to the first and takes the first hit, so a path added
//! later wins; the mods are added after `data/`, a line at a time in the file's order. So the
//! search order here is: the last mod listed, ..., the first mod listed, then `data/`. (The file's
//! reader and its line loop are read in the code; that the order of the lines is the order of
//! precedence is judged from the finder's last-first walk.)
//!
//! Names are matched whatever their case, folder by folder: the data mixes `RSB` and `rsb`.

use std::path::{Path, PathBuf};

use crate::util::find_path;

/// The file that lists the active mods, in the game folder
pub const MODS_SETTINGS: &str = "ModsSettings.txt";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataPath {
    /// The folders searched, the first first: the active mods, newest first, then `data/`
    pub roots: Vec<PathBuf>,
    /// The active mods' names, as `ModsSettings.txt` lists them
    pub mods: Vec<String>,
    /// The game folder: the one holding `data/` (and `music/`, `mods/`)
    pub root: PathBuf,
}

/// The mod a `ModsSettings.txt` line names: `"\mods\<name>"` (either slash), the name one folder
/// of `mods/`. Anything else (a path that climbs out with `..`, an absolute or drive path, a name
/// with folders in it) is refused, with the reason.
pub fn mod_entry(line: &str) -> Result<Option<String>, String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with("//") {
        return Ok(None);
    }
    // One quoted folder, closed, with nothing after it but a comment
    let (inner, after) = line.strip_prefix('"').and_then(|l| l.split_once('"')).ok_or_else(|| format!("{line:?} is not a quoted mod folder"))?;
    let after = after.trim();
    if !(after.is_empty() || after.starts_with("//")) {
        return Err(format!("{line:?} has more after its quoted folder"));
    }
    let parts: Vec<&str> = inner.split(['\\', '/']).collect();
    match parts.as_slice() {
        ["", m, name] | [m, name] if m.eq_ignore_ascii_case("mods") => {
            let name = name.trim();
            if name.is_empty() || name == "." || name == ".." || name.contains(':') {
                return Err(format!("{inner:?} does not name a folder of mods/"));
            }
            Ok(Some(name.to_string()))
        }
        _ => Err(format!("{inner:?} is not \\mods\\<a folder>: refused")),
    }
}

/// The mods a `ModsSettings.txt` lists, in its order; a line that names none is left out
pub fn read_mods_settings(text: &str) -> Vec<String> {
    text.lines().filter_map(|line| match mod_entry(line) {
        Ok(name) => name,
        Err(e) => {
            eprintln!("{MODS_SETTINGS}: {e}");
            None
        }
    }).collect()
}

impl DataPath {
    /// The search path of the game in `root` (the folder holding `data/`, and `mods/` and
    /// `ModsSettings.txt` when there are mods). A mod listed whose folder is missing is left out.
    pub fn open(root: &Path) -> DataPath {
        let listed = std::fs::read(root.join(MODS_SETTINGS)).map(|b| read_mods_settings(&String::from_utf8_lossy(&b))).unwrap_or_default();
        let mut roots = Vec::new();
        let mut mods = Vec::new();
        for name in listed.iter().rev() {
            match find_path(root, &format!("mods/{name}")) {
                Some(dir) if dir.is_dir() => {
                    roots.push(dir);
                    mods.push(name.clone());
                }
                _ => eprintln!("{MODS_SETTINGS} names the mod {name:?}, which is not in {}", root.join("mods").display()),
            }
        }
        mods.reverse();
        roots.push(root.join("data"));
        DataPath { roots, mods, root: root.to_path_buf() }
    }

    /// Only `data/` under `root`, with no mods
    pub fn plain(root: &Path) -> DataPath {
        DataPath { roots: vec![root.join("data")], mods: Vec::new(), root: root.to_path_buf() }
    }

    /// The file at `rel` (such as `bitmap/mm_bg.rsb`) in the first root that has it
    pub fn find(&self, rel: &str) -> Option<PathBuf> {
        self.roots.iter().find_map(|r| find_path(r, rel).filter(|p| p.is_file()))
    }

    /// A file by its stem and extension in one of `dirs` (the first that has it), searched root by
    /// root: a mod's file in any of the folders wins over `data/`'s
    pub fn find_in(&self, dirs: &[&str], stem: &str, ext: &str) -> Option<PathBuf> {
        let name = format!("{stem}.{ext}");
        self.roots.iter().find_map(|r| dirs.iter().find_map(|d| find_path(r, &format!("{d}/{name}")).filter(|p| p.is_file())))
    }

    /// The folder `rel` of the first root that has it
    pub fn dir(&self, rel: &str) -> Option<PathBuf> {
        self.roots.iter().find_map(|r| find_path(r, rel).filter(|p| p.is_dir()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mods_file_is_read_as_the_original_writes_it() {
        let text = "// MODS SETTINGS - LIST OF MODS ACTIVE ON THIS SYSTEM\n\"\\mods\\Playable John Clark\"\n\"\\mods\\UI #3 Rogue Spear\"\n\n";
        assert_eq!(read_mods_settings(text), ["Playable John Clark", "UI #3 Rogue Spear"]);
    }

    #[test]
    fn a_mod_line_names_one_folder_of_mods_and_nothing_else() {
        assert_eq!(mod_entry(r#""\mods\UI #3 Rogue Spear""#), Ok(Some("UI #3 Rogue Spear".to_string())));
        assert_eq!(mod_entry(r#""/mods/Take Down""#), Ok(Some("Take Down".to_string())));
        assert_eq!(mod_entry(r#""\mods\A"	// a note"#), Ok(Some("A".to_string())));
        assert_eq!(mod_entry("// MODS SETTINGS"), Ok(None));
        for bad in [r#""\mods\..""#, r#""\mods\..\..\etc""#, r#""C:\Windows""#, r#""\mods\a\b""#, r#""/etc/passwd""#, r#""\data""#, r#""\mods\C:x""#, r#""\mods\""#, "no quotes", r#""\mods\Unclosed"#, r#""\mods\A" trailing"#] {
            assert!(mod_entry(bad).is_err(), "{bad} must be refused");
        }
        assert_eq!(read_mods_settings("\"\\mods\\..\"\n\"\\mods\\Good\"\n"), ["Good"]);
    }

    #[test]
    fn the_newest_mod_wins_over_the_older_and_over_data() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (folder, text) in [("data/bitmap", "data"), ("mods/Old/bitmap", "old"), ("mods/New/bitmap", "new")] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join("mm_bg.RSB"), text).unwrap();
        }
        std::fs::write(root.join("data/bitmap/only_data.rsb"), "d").unwrap();
        std::fs::write(root.join(MODS_SETTINGS), "// list\n\"\\mods\\Old\"\n\"\\mods\\New\"\n\"\\mods\\Gone\"\n").unwrap();
        let dp = DataPath::open(root);
        assert_eq!(dp.mods, ["Old", "New"]);
        let read = |p: Option<PathBuf>| std::fs::read_to_string(p.unwrap()).unwrap();
        assert_eq!(read(dp.find("bitmap/mm_bg.rsb")), "new", "the last listed is added last, and the finder takes the last added first");
        assert_eq!(read(dp.find_in(&["shell", "bitmap"], "only_data", "RSB")), "d");
        assert_eq!(read(DataPath::plain(root).find("bitmap/MM_BG.rsb")), "data");
    }
}
