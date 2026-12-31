//! The player's favourites: operators by actor file and kit items by key ("weapon:<file>", "item:<file>",
//! "uniform:<name>", "saved:<n>"), kept in `launcher-favourites.txt` beside the launcher's options (never in the
//! game's files). A file that cannot be read, or one a newer launcher wrote, gives no favourites and is left as it is
//! until the player stars or unstars something.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The file's first line: its name and the version of its lines
const HEADER: &str = "rr-launcher-favourites";
/// The version of the lines this launcher writes
const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Favourites {
    pub operators: BTreeSet<String>,
    pub kits: BTreeSet<String>,
    /// The file on disk was not read (unreadable, or a newer launcher's): it is kept until the player changes something
    held: bool,
}

impl Favourites {
    /// Whether the operator of actor file `actor` is a favourite (any case)
    pub fn has_operator(&self, actor: &str) -> bool {
        self.operators.iter().any(|a| a.eq_ignore_ascii_case(actor))
    }

    /// Stars or unstars the operator of actor file `actor`; whether he is a favourite now
    pub fn toggle_operator(&mut self, actor: &str) -> bool {
        self.held = false;
        let before = self.operators.len();
        self.operators.retain(|a| !a.eq_ignore_ascii_case(actor));
        if self.operators.len() < before {
            return false;
        }
        self.operators.insert(actor.to_string());
        true
    }

    /// Stars or unstars the kit item of key `key` ("uniform:<name>"); whether it is a favourite now. As for an
    /// operator, the player's change takes the place of a file that could not be read
    pub fn toggle_kit(&mut self, key: &str) -> bool {
        self.held = false;
        if self.kits.remove(key) {
            return false;
        }
        self.kits.insert(key.to_string());
        true
    }

    /// Whether saving may write the file: not while an unread file is held
    pub fn writable(&self) -> bool {
        !self.held
    }
}

/// The favourites file: beside the launcher's options
pub fn path() -> Option<PathBuf> {
    super::options::path().and_then(|p| p.parent().map(|d| d.join("launcher-favourites.txt")))
}

/// The favourites in `file`: none when it is missing; none, and the file held, when it cannot be read or a newer
/// launcher wrote it
pub fn load(file: &Path) -> Favourites {
    let held = Favourites { held: true, ..Favourites::default() };
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Favourites::default(),
        Err(_) => return held,
    };
    let Ok(text) = String::from_utf8(bytes) else { return held };
    let mut lines = text.lines();
    let version = lines.next().and_then(|l| l.strip_prefix(HEADER)).and_then(|v| v.trim().parse::<u32>().ok());
    if version != Some(VERSION) {
        return held;
    }
    let mut out = Favourites::default();
    for line in lines {
        match line.split_once(' ') {
            Some(("operator", v)) => {
                out.operators.insert(v.trim().to_string());
            }
            Some(("kit", v)) => {
                out.kits.insert(v.trim().to_string());
            }
            _ => {}
        }
    }
    out
}

/// Writes the favourites to `file`, making its folder when needed; nothing while an unread file is held. A file this
/// launcher does not read is put aside under a name of its own first; the lines it does not know of one it reads stay
pub fn save(file: &Path, f: &Favourites) -> std::io::Result<()> {
    if !f.writable() {
        return Ok(());
    }
    if load(file).held {
        super::keep_file::set_aside(file)?;
    }
    let mut text = format!("{HEADER} {VERSION}\n");
    for a in &f.operators {
        text.push_str(&format!("operator {a}\n"));
    }
    for k in &f.kits {
        text.push_str(&format!("kit {k}\n"));
    }
    let known = |line: &str| line.starts_with(HEADER) || line.starts_with("operator ") || line.starts_with("kit ");
    super::keep_file::save(file, |old| text + &super::keep_file::others(old, known))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names of the files beside `file`
    fn beside(file: &Path) -> Vec<String> {
        let all = std::fs::read_dir(file.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned());
        all.filter(|n| n != "launcher-favourites.txt").collect()
    }

    #[test]
    fn lines_this_launcher_does_not_know_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f.txt");
        std::fs::write(&file, "rr-launcher-favourites 1\noperator A.act\nmap ARENA\n").unwrap();
        let mut f = load(&file);
        f.toggle_operator("B.act");
        save(&file, &f).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("map ARENA\n") && text.contains("operator B.act\n"), "{text}");
        assert_eq!(text.matches("operator A.act").count(), 1);
    }

    #[test]
    fn favourites_survive_a_restart_and_a_bad_file_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub").join("launcher-favourites.txt");
        // A missing file: none, and saving writes
        let mut f = load(&file);
        assert!(f.operators.is_empty() && f.writable());
        assert!(f.toggle_operator("Chavez.act"));
        f.kits.insert("weapon:pw_mp5.wpn".to_string());
        save(&file, &f).unwrap();
        let back = load(&file);
        assert!(back.has_operator("chavez.ACT"), "any case");
        assert_eq!(back, f, "a restart reads them back");
        // Unstarring takes him off
        let mut g = back.clone();
        assert!(!g.toggle_operator("CHAVEZ.act"));
        assert!(g.operators.is_empty());
        // A file that cannot be read gives none and stays as it was until the player changes something
        for text in [&b"\xff\xfe garbage"[..], b"rr-launcher-favourites 9\noperator Future.act\n", b"no header\n"] {
            std::fs::write(&file, text).unwrap();
            let mut held = load(&file);
            assert!(held.operators.is_empty() && held.kits.is_empty(), "{text:?}");
            assert!(!held.writable());
            save(&file, &held).unwrap();
            assert_eq!(std::fs::read(&file).unwrap(), text, "not overwritten: {text:?}");
            held.toggle_operator("Haider.act");
            assert!(held.writable(), "a star is the player's change");
            save(&file, &held).unwrap();
            assert!(load(&file).has_operator("Haider.act"));
            // The file it takes the place of is kept beside it, each under a name of its own
            let old: Vec<Vec<u8>> = beside(&file).iter().map(|n| std::fs::read(file.with_file_name(n)).unwrap()).collect();
            assert!(old.iter().any(|b| b == text), "the old file is gone: {text:?}");
        }
        // The file is written whole or not at all: a temporary file renamed over it, none left behind
        assert_eq!(beside(&file).len(), 3, "the three held files and nothing else: {:?}", beside(&file));
        // So a file that cannot be written in place (read-only) is still replaced whole
        let mut perms = std::fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&file, perms).unwrap();
        let mut f = load(&file);
        f.toggle_operator("Walther.act");
        save(&file, &f).expect("a temporary file renamed over it");
        assert!(load(&file).has_operator("Walther.act"));
    }
}
