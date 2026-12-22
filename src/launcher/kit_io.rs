//! Saving a user kit to its slot without losing the kit already there: the new text is written to
//! a file beside the slot, read back and checked, and only then moved over the slot. A slot that is
//! a link is replaced, not written through.

use std::io;
use std::path::{Path, PathBuf};

use crate::shell::kit_page;

/// Whether a slot holds a kit
pub fn is_used(root: &Path, n: usize) -> bool {
    root.join(kit_page::user_kit_file(n)).symlink_metadata().is_ok()
}

/// Whether `text` is a whole kit: its seven values
fn whole(text: &str) -> bool {
    kit_page::words(text).len() >= 7
}

/// Saves `text` as slot `n` of `root`, writing the beside-file with `write`
pub fn save_with(root: &Path, n: usize, text: &str, write: &dyn Fn(&Path, &str) -> io::Result<()>) -> Result<(), String> {
    if !whole(text) {
        return Err("the kit is not whole".to_string());
    }
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let file = kit_page::user_kit_file(n);
    let slot: PathBuf = root.join(&file);
    let beside = root.join(format!(".{file}.part"));
    let done = (|| -> Result<(), String> {
        write(&beside, text).map_err(|e| e.to_string())?;
        let back = std::fs::read_to_string(&beside).map_err(|e| e.to_string())?;
        if back != text || !whole(&back) {
            return Err("the kit did not read back as written".to_string());
        }
        // A rename puts the new file where the slot's own entry is: a link there is replaced, never written through
        std::fs::rename(&beside, &slot).map_err(|e| e.to_string())
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    done
}

/// Saves `text` as slot `n` of `root`
pub fn save(root: &Path, n: usize, text: &str) -> Result<(), String> {
    save_with(root, n, text, &|p, t| std::fs::write(p, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIT: &str = "\"u.eq\"\n\"pw_a.wpn\"\n\"556\"\n\"none.wpn\"\n\"\"\n\"none.eq\"\n\"none.eq\"\n";

    fn slot(root: &Path) -> PathBuf {
        root.join(kit_page::user_kit_file(0))
    }

    #[test]
    fn a_write_that_fails_half_way_leaves_the_old_kit_whole() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(slot(dir.path()), KIT).unwrap();
        let failing = |p: &Path, t: &str| -> io::Result<()> {
            std::fs::write(p, &t[..5])?;
            Err(io::Error::other("disk full"))
        };
        let new = KIT.replace("pw_a", "pw_b");
        assert!(save_with(dir.path(), 0, &new, &failing).is_err());
        assert_eq!(std::fs::read_to_string(slot(dir.path())).unwrap(), KIT);
    }

    #[test]
    fn a_kit_that_reads_back_short_is_refused_and_the_old_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(slot(dir.path()), KIT).unwrap();
        assert!(save(dir.path(), 0, "\"u.eq\"\n").is_err());
        assert_eq!(std::fs::read_to_string(slot(dir.path())).unwrap(), KIT);
    }

    #[test]
    fn a_slot_that_is_a_link_is_replaced_and_its_target_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("elsewhere.txt");
        std::fs::write(&target, "keep").unwrap();
        std::os::unix::fs::symlink(&target, slot(dir.path())).unwrap();
        save(dir.path(), 0, KIT).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
        assert_eq!(std::fs::read_to_string(slot(dir.path())).unwrap(), KIT);
        assert!(!slot(dir.path()).symlink_metadata().unwrap().file_type().is_symlink());
    }

    #[test]
    fn a_save_leaves_no_beside_file_and_a_slot_reads_as_used() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_used(dir.path(), 0));
        save(dir.path(), 0, KIT).unwrap();
        assert!(is_used(dir.path(), 0));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
