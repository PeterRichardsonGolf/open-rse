//! This program's copy of the plan last played. The game's menus delete the milestone plan each time a mode
//! is started from them; the copy kept here first is what the launcher's "Last played" row reads
//! once the milestone plan is gone.

use std::io;
use std::path::{Path, PathBuf};

/// The copy's file name, in the plan folder under our user data folder
pub const FILE: &str = "last-played.pln";

/// Where the copy is kept under our user data folder `data_dir`
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join("plan").join(FILE)
}

/// Copies `milestone` whole to the copy under `data_dir`: written beside it under a name of this
/// program's own, then moved over it, so the copy is the old one or the new one, never half of
/// either. A copy that fails leaves the old copy as it was and nothing else behind
pub fn keep(milestone: &Path, data_dir: &Path) -> io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let copy = path(data_dir);
    let dir = copy.parent().unwrap_or(data_dir);
    let bytes = std::fs::read(milestone)?;
    std::fs::create_dir_all(dir)?;
    loop {
        let part = dir.join(format!("{FILE}.{}-{}.part", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&part) {
            Ok(f) => f,
            // Left by an earlier program that had this process's number: the next count
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let done = f.write_all(&bytes).and_then(|()| f.sync_all());
        drop(f);
        let done = done.and_then(|()| std::fs::rename(&part, &copy)).and_then(|()| super::orders_file::carry(milestone, &copy));
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        return done;
    }
}

/// Deletes the milestone plan under `data_dir`, as the game's menus do when a mode is started from
/// them, keeping our copy of it first. A copy that cannot be made leaves the old copy; the delete
/// happens either way
pub fn forget(data_dir: &Path) {
    let milestone = super::write::milestone_in(data_dir);
    if milestone.is_file() {
        let _ = keep(&milestone, data_dir);
    }
    let _ = std::fs::remove_file(&milestone);
    super::orders_file::remove_beside(&milestone);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_is_the_milestone_plan_whole() {
        let dir = tempfile::tempdir().unwrap();
        let milestone = crate::plan::write::milestone_in(dir.path());
        std::fs::create_dir_all(milestone.parent().unwrap()).unwrap();
        std::fs::write(&milestone, b"the plan").unwrap();
        keep(&milestone, dir.path()).unwrap();
        assert_eq!(path(dir.path()), dir.path().join("plan").join(FILE));
        assert_eq!(std::fs::read(path(dir.path())).unwrap(), b"the plan");
        let left: Vec<_> = std::fs::read_dir(dir.path().join("plan")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(left.len(), 2, "the milestone plan and the copy, nothing half written: {left:?}");
    }

    #[test]
    fn a_failed_copy_leaves_the_old_copy_whole() {
        let dir = tempfile::tempdir().unwrap();
        let milestone = crate::plan::write::milestone_in(dir.path());
        std::fs::create_dir_all(milestone.parent().unwrap()).unwrap();
        std::fs::write(&milestone, b"the new plan").unwrap();
        // A folder with something in it where the copy goes: the part is written, the move over it fails
        let copy = path(dir.path());
        std::fs::create_dir_all(copy.join("held")).unwrap();
        assert!(keep(&milestone, dir.path()).is_err());
        assert!(copy.join("held").is_dir(), "what was there is as it was");
        let mut left: Vec<_> = std::fs::read_dir(copy.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        assert_eq!(left, [FILE, "mileston.pln"], "no part is left: {left:?}");
    }

    #[test]
    fn no_milestone_plan_leaves_the_old_copy_whole() {
        let dir = tempfile::tempdir().unwrap();
        let copy = path(dir.path());
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(&copy, b"the older plan").unwrap();
        assert!(keep(&crate::plan::write::milestone_in(dir.path()), dir.path()).is_err());
        assert_eq!(std::fs::read(&copy).unwrap(), b"the older plan");
    }

    #[test]
    fn the_copy_has_the_milestone_plans_orders_file() {
        let dir = tempfile::tempdir().unwrap();
        let milestone = crate::plan::write::milestone_in(dir.path());
        std::fs::create_dir_all(milestone.parent().unwrap()).unwrap();
        std::fs::write(&milestone, "plan").unwrap();
        std::fs::write(crate::plan::orders_file::path_of(&milestone), "orders").unwrap();
        keep(&milestone, dir.path()).unwrap();
        let orders = crate::plan::orders_file::path_of(&path(dir.path()));
        assert_eq!(std::fs::read_to_string(&orders).unwrap(), "orders");
        std::fs::remove_file(crate::plan::orders_file::path_of(&milestone)).unwrap();
        keep(&milestone, dir.path()).unwrap();
        assert!(!orders.exists(), "a plan with no orders has none left from before");
    }
}
