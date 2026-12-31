//! The missions the launcher started last, newest first, kept beside the game's config file.

use std::path::{Path, PathBuf};
use crate::mission::Difficulty;
use super::catalog::Mode;

/// How many recent missions the launcher keeps, and as many training courses besides
pub const KEEP: usize = 5;

/// A mission started from the launcher, as it was started: HOME's START plays it again the same way
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recent {
    pub mission: String,
    pub difficulty: Difficulty,
    /// The game type it was played as (the launcher's word for the mission type; empty in an older launcher's line)
    pub kind: String,
    /// The plan chosen in the launcher (None: the mission's own)
    pub plan: Option<PathBuf>,
    /// The launcher's copy of the plan the game was started from, the squad in it (None: none was made)
    pub squad_plan: Option<PathBuf>,
    /// Started in watch mode
    pub observe: bool,
    /// The number of terrorists, for the types that take one
    pub terrorists: Option<u32>,
}

/// The file the list is kept in: beside the game's config file
pub fn path() -> Option<PathBuf> {
    crate::config::default_path().ok()?.parent().map(|d| d.join("launcher-recent.txt"))
}

/// `list` with `r` put first, an older entry for the same mission dropped, and at most `KEEP` of each kept (`shortened`)
pub fn push(list: &[Recent], r: Recent) -> Vec<Recent> {
    let mission = r.mission.clone();
    let mut out = vec![r];
    out.extend(list.iter().filter(|o| o.mission != mission).cloned());
    shortened(out)
}

/// `list` cut to its first `KEEP` missions and first `KEEP` training courses: courses never push a mission off
fn shortened(list: Vec<Recent>) -> Vec<Recent> {
    let (mut courses, mut missions) = (0, 0);
    list.into_iter().filter(|r| {
        let n = if kind_mode(&r.kind) == Some(Mode::Training) { &mut courses } else { &mut missions };
        *n += 1;
        *n <= KEEP
    }).collect()
}

/// The difficulty's word in the file: the one mission files and `--difficulty` use
fn word(d: Difficulty) -> &'static str {
    crate::shell::content::DIFFICULTIES.iter().map(|(_, w)| *w).find(|w| Difficulty::parse(w) == Some(d)).unwrap_or("medium")
}

/// The list in `file` (empty when it is missing or unreadable): one mission a line, then tab-separated its
/// difficulty's word, the game type, the plan file, the squad's plan file, `observe` or nothing, and the number of
/// terrorists (an empty field: none). A line of an older launcher, with the mission and the difficulty only, loads
/// with the rest empty
pub fn load(file: &Path) -> Vec<Recent> {
    let Ok(text) = std::fs::read_to_string(file) else { return Vec::new() };
    shortened(text.lines().filter_map(line).collect())
}

/// The `observe` field's word
const OBSERVE: &str = "observe";

fn line(l: &str) -> Option<Recent> {
    let mut f = l.split('\t');
    let mission = f.next()?.to_string();
    let difficulty = Difficulty::parse(f.next()?.trim())?;
    let mut next = || f.next().unwrap_or("");
    let path = |t: &str| (!t.is_empty()).then(|| crate::portable::expand(t));
    let kind = next().to_string();
    let plan = path(next());
    let squad_plan = path(next());
    let observe = next() == OBSERVE;
    let terrorists = next().trim().parse().ok();
    Some(Recent { mission, difficulty, kind, plan, squad_plan, observe, terrorists })
}

/// The word the file keeps for a mission type (fixed, whatever the code calls the type)
pub fn kind_word(mode: Mode) -> &'static str {
    KINDS.iter().find(|(m, _, _)| *m == mode).map_or("", |(_, w, _)| *w)
}

/// Each mission type with its word in the file and the name an older launcher wrote for it
const KINDS: [(Mode, &str, &str); 7] = [
    (Mode::Assault, "assault", "Assault"),
    (Mode::LoneWolf, "lone_wolf", "LoneWolf"),
    (Mode::TerroristHunt, "terrorist_hunt", "TerroristHunt"),
    (Mode::HostageRescue, "hostage_rescue", "HostageRescue"),
    (Mode::Defend, "defend", "Defend"),
    (Mode::Recon, "recon", "Recon"),
    (Mode::Training, "training", "Training"),
];

/// The mission type a word of the file names: the fixed words, and an older launcher's names of the types
pub fn kind_mode(word: &str) -> Option<Mode> {
    KINDS.iter().find(|(_, w, old)| *w == word || *old == word).map(|(m, _, _)| *m)
}

/// Where the launcher keeps its copy of the squad's plan of one launch of `mission`, under its data folder `data`: a file
/// of that launch's own (the mission's whole name, this program's id, the time and a count), which no other launch writes,
/// recorded with its recent entry
pub fn squad_file(data: &Path, mission: &str) -> Option<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = Path::new(mission).file_name()?.to_string_lossy().into_owned();
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Some(data.join("recent").join(format!("{name}-{}-{nanos}-{n}.pln", std::process::id())))
}

/// Puts `r` first on the recent list kept in `file` (`mem`: the list this launcher holds) and saves it; the squad files
/// (in `dir`) of the entries let go are taken away. The list as it is now, and how the save went
/// The list is read again first (another launcher may have saved since) and written whole; squad files are taken away
/// only after it was saved, and only those no entry of it names
pub fn publish(file: &Path, mem: &[Recent], r: Recent, dir: &Path) -> (Vec<Recent>, std::io::Result<()>) {
    let base = if file.exists() { load(file) } else { mem.to_vec() };
    let list = push(&base, r);
    let saved = save(file, &list);
    if saved.is_ok() {
        let seen: Vec<Recent> = base.iter().chain(mem).cloned().collect();
        drop_squads(&seen, &list, dir);
    }
    (list, saved)
}

/// `f` as a whole path (a relative one is read from the folder the launcher and rr run in)
pub fn absolute(f: &Path) -> PathBuf {
    std::path::absolute(f).unwrap_or_else(|_| f.to_path_buf())
}

/// Takes away the squad files (in the folder `dir` only) of the entries of `old` that `new` no longer has
pub fn drop_squads(old: &[Recent], new: &[Recent], dir: &Path) {
    let kept: Vec<&PathBuf> = new.iter().filter_map(|r| r.squad_plan.as_ref()).collect();
    for f in old.iter().filter_map(|r| r.squad_plan.as_ref()) {
        if !kept.contains(&f) && f.parent() == Some(dir) {
            let _ = std::fs::remove_file(f);
            crate::plan::orders_file::remove_beside(f);
        }
    }
}

/// Keeps the plan `file` as `keep`: written whole beside it first, then moved over it, so `keep` is the old plan or
/// the new one, never half of either
pub fn keep_squad(file: &Path, keep: &Path) -> std::io::Result<()> {
    let dir = keep.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(dir)?;
    let part = keep.with_extension(format!("pln.{}", std::process::id()));
    std::fs::copy(file, &part).and_then(|_| std::fs::rename(&part, keep)).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    crate::plan::orders_file::carry(file, keep)
}

/// Writes the list to `file`, whole or not at all (`keep_file::write`)
pub fn save(file: &Path, list: &[Recent]) -> std::io::Result<()> {
    let path = |p: &Option<PathBuf>| p.as_ref().map(|p| crate::portable::shorten(p)).unwrap_or_default();
    let text: String = list.iter().map(|r| {
        let observe = if r.observe { OBSERVE } else { "" };
        let terrorists = r.terrorists.map(|n| n.to_string()).unwrap_or_default();
        format!("{}\t{}\t{}\t{}\t{}\t{observe}\t{terrorists}\n", r.mission, word(r.difficulty), r.kind, path(&r.plan), path(&r.squad_plan))
    }).collect();
    super::keep_file::write(file, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(m: &str, d: Difficulty) -> Recent {
        Recent { mission: m.into(), difficulty: d, ..Default::default() }
    }

    #[test]
    fn the_newest_mission_comes_first_once_and_the_list_stays_short() {
        let mut list = Vec::new();
        for m in ["A", "B", "C", "D", "E", "F"] {
            list = push(&list, r(m, Difficulty::Medium));
        }
        list = push(&list, r("C", Difficulty::Hard));
        let names: Vec<&str> = list.iter().map(|r| r.mission.as_str()).collect();
        assert_eq!(names, vec!["C", "F", "E", "D", "B"]);
        assert_eq!(list[0].difficulty, Difficulty::Hard);
    }

    #[test]
    fn training_courses_never_push_a_custom_mission_off_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("launcher-recent.txt");
        let of = |m: &str, mode| Recent { kind: kind_word(mode).into(), ..r(m, Difficulty::Medium) };
        let custom = Recent { squad_plan: Some(snap(dir.path(), "a.pln")), ..of("A", Mode::Assault) };
        let mut list = vec![custom.clone()];
        save(&file, &list).unwrap();
        for m in ["t1", "t2", "t3", "t4", "t5", "t6", "t7"] {
            list = publish(&file, &list, of(m, Mode::Training), &dir.path().join("recent")).0;
        }
        assert!(list.contains(&custom), "{list:?}");
        assert!(custom.squad_plan.as_ref().unwrap().exists(), "its squad file was taken away");
        assert_eq!(list.iter().filter(|r| r.kind == "training").count(), KEEP, "the courses keep their own five");
        assert_eq!(load(&file), list, "a restart reads them all back");
        for m in ["B", "C", "D", "E", "F"] {
            list = push(&list, of(m, Mode::Assault));
        }
        assert_eq!(list.iter().filter(|r| r.kind != "training").count(), KEEP);
        assert!(!list.contains(&custom), "a sixth custom mission takes the oldest off");
    }

    #[test]
    fn the_list_survives_a_save_and_a_load() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("launcher-recent.txt");
        let list = vec![r("BT02_ASL", Difficulty::Hard), r("CL16_THT", Difficulty::Easy)];
        save(&file, &list).unwrap();
        assert_eq!(load(&file), list);
        assert_eq!(load(&dir.path().join("missing.txt")), Vec::new());
    }

    #[test]
    fn old_recent_lines_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("launcher-recent.txt");
        std::fs::write(&file, "BT02_ASL\thard\nCL16_THT\teasy\n").unwrap();
        assert_eq!(load(&file), vec![r("BT02_ASL", Difficulty::Hard), r("CL16_THT", Difficulty::Easy)]);
    }

    #[test]
    fn recent_keeps_the_squad_and_plan_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("launcher-recent.txt");
        let full = Recent {
            mission: "BT02_ASL".into(),
            difficulty: Difficulty::Hard,
            kind: "TerroristHunt".into(),
            plan: Some(dir.path().join("my plans").join("night run.pln")),
            squad_plan: Some(dir.path().join("recent").join("BT02_ASL.pln")),
            observe: true,
            terrorists: Some(25),
        };
        let list = vec![full.clone(), r("CL16_THT", Difficulty::Easy)];
        save(&file, &list).unwrap();
        assert_eq!(load(&file), list);
        // The squad's plan and the plan chosen are kept each on their own
        let only_plan = Recent { squad_plan: None, observe: false, terrorists: None, ..full };
        save(&file, std::slice::from_ref(&only_plan)).unwrap();
        assert_eq!(load(&file), vec![only_plan]);
    }

    #[test]
    fn kind_words_are_fixed_and_old_type_names_still_read() {
        let all = [Mode::Assault, Mode::LoneWolf, Mode::TerroristHunt, Mode::HostageRescue, Mode::Defend, Mode::Recon, Mode::Training];
        let words: Vec<&str> = all.iter().map(|m| kind_word(*m)).collect();
        assert_eq!(words, ["assault", "lone_wolf", "terrorist_hunt", "hostage_rescue", "defend", "recon", "training"]);
        for m in all {
            assert_eq!(kind_mode(kind_word(m)), Some(m));
        }
        // An older launcher wrote the types' names
        for (old, m) in [("Assault", Mode::Assault), ("LoneWolf", Mode::LoneWolf), ("TerroristHunt", Mode::TerroristHunt), ("HostageRescue", Mode::HostageRescue), ("Defend", Mode::Defend), ("Recon", Mode::Recon), ("Training", Mode::Training)] {
            assert_eq!(kind_mode(old), Some(m), "{old}");
        }
        assert_eq!(kind_mode(""), None);
        assert_eq!(kind_mode("Later"), None);
    }

    #[test]
    fn each_launch_keeps_its_squad_in_a_file_of_its_own() {
        let data = Path::new("data");
        let a = squad_file(data, "arena.v1_ASL").unwrap();
        let b = squad_file(data, "arena.v2_ASL").unwrap();
        let again = squad_file(data, "arena.v1_ASL").unwrap();
        assert_ne!(a, b, "two mods' missions share one file");
        assert_ne!(a, again, "two launches of one mission share one file");
        for f in [&a, &b, &again] {
            assert_eq!(f.parent(), Some(data.join("recent").as_path()));
            assert_eq!(f.extension().and_then(|e| e.to_str()), Some("pln"), "{f:?}");
        }
        assert!(a.file_name().unwrap().to_string_lossy().starts_with("arena.v1_ASL"), "{a:?}");
    }

    fn snap(dir: &Path, name: &str) -> PathBuf {
        let f = dir.join("recent").join(name);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, b"squad").unwrap();
        f
    }

    #[test]
    fn a_failed_save_keeps_the_squad_files_the_list_on_disk_names() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("launcher-recent.txt");
        let a0 = Recent { squad_plan: Some(snap(dir.path(), "a0.pln")), ..r("A", Difficulty::Medium) };
        save(&file, std::slice::from_ref(&a0)).unwrap();
        // The list cannot be written now (its place is a folder)
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let a1 = Recent { squad_plan: Some(snap(dir.path(), "a1.pln")), ..r("A", Difficulty::Medium) };
        let (_, saved) = publish(&file, std::slice::from_ref(&a0), a1, &dir.path().join("recent"));
        assert!(saved.is_err());
        assert!(a0.squad_plan.as_ref().unwrap().exists(), "a squad file the saved list names was taken away");
    }

    #[test]
    fn two_launchers_publishing_in_turn_keep_both_entries() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("launcher-recent.txt");
        let squads = dir.path().join("recent");
        let a0 = Recent { squad_plan: Some(snap(dir.path(), "a0.pln")), ..r("A", Difficulty::Medium) };
        save(&file, std::slice::from_ref(&a0)).unwrap();
        // Both windows loaded [A0]; the first plays A again, the second then plays B
        let first = vec![a0.clone()];
        let second = vec![a0.clone()];
        let a1 = Recent { squad_plan: Some(snap(dir.path(), "a1.pln")), ..r("A", Difficulty::Hard) };
        publish(&file, &first, a1.clone(), &squads).1.unwrap();
        let b = Recent { squad_plan: Some(snap(dir.path(), "b.pln")), ..r("B", Difficulty::Easy) };
        let (list, saved) = publish(&file, &second, b.clone(), &squads);
        saved.unwrap();
        assert_eq!(load(&file), list);
        assert_eq!(list, vec![b.clone(), a1.clone()], "the first launcher's A was lost");
        assert!(a1.squad_plan.as_ref().unwrap().exists() && b.squad_plan.as_ref().unwrap().exists());
        assert!(!a0.squad_plan.as_ref().unwrap().exists(), "the entry both let go kept its file");
        // The list is written whole or not at all: no part file is left beside it
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("launcher-recent")).collect();
        assert_eq!(left, vec!["launcher-recent.txt".to_string()]);
    }

    #[test]
    fn a_kept_squad_plan_takes_its_orders_file_and_loses_it_with_the_entry() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("launch.pln");
        std::fs::write(&file, "plan").unwrap();
        std::fs::write(crate::plan::orders_file::path_of(&file), "orders").unwrap();
        let keep = dir.path().join("recent").join("k.pln");
        keep_squad(&file, &keep).unwrap();
        let orders = crate::plan::orders_file::path_of(&keep);
        assert_eq!(std::fs::read_to_string(&orders).unwrap(), "orders");
        let entry = Recent { mission: "A".into(), difficulty: crate::mission::Difficulty::Medium, kind: Default::default(), plan: None, squad_plan: Some(keep.clone()), observe: false, terrorists: None };
        drop_squads(&[entry], &[], keep.parent().unwrap());
        assert!(!keep.exists() && !orders.exists());
    }
}
