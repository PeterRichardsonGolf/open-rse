//! The custom mission levels' own rules, one copy for the launcher's MISSION page and rr's custom
//! mission screen: which levels are open, how many operatives and terrorists a level takes, and
//! the medal its row shows.

use std::path::{Path, PathBuf};

use crate::datapath::DataPath;

/// The medal strip's row a level's row shows for its wins at easy, medium and hard
pub use crate::shell::rewards::medal_row as medal_frame;

/// Whether the level whose mission file is `file_stem` (`CL04_ASL`, `CL04_ASL.MIS`) can be played:
/// a multiplayer level (`MP`, `mp`) or a training one (`M00`, `m00`) always; any other once a
/// campaign save of its mission (`<name up to its first '_' or '.'>*.sav`) is in a `camp????`
/// folder of one of `save_dirs`
pub fn is_open(file_stem: &str, save_dirs: &[PathBuf]) -> bool {
    if ALWAYS_OPEN.iter().any(|p| file_stem.starts_with(p)) {
        return true;
    }
    let mission = file_stem.split(['_', '.']).next().unwrap_or_default();
    let save = format!("{mission}*.sav");
    save_dirs.iter().any(|dir| {
        entries(dir).filter(|(name, path)| matches(CAMPAIGN_FOLDER, name) && path.is_dir()).any(|(_, camp)| entries(&camp).any(|(name, path)| matches(&save, &name) && path.is_file()))
    })
}

/// The file name prefixes of the levels that are never locked, in the two spellings each is
/// matched in
const ALWAYS_OPEN: [&str; 4] = ["MP", "mp", "M00", "m00"];

/// The name of a campaign's save folder, as a file pattern
const CAMPAIGN_FOLDER: &str = "camp????";

/// The names and paths in `dir` (none when it cannot be read)
fn entries(dir: &Path) -> impl Iterator<Item = (String, PathBuf)> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
}

/// Whether `name` fits the file pattern `pattern` (`?` one character, `*` any run), whatever the
/// case
fn matches(pattern: &str, name: &str) -> bool {
    fn fit(p: &[char], n: &[char]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some(('*', rest)) => (0..=n.len()).any(|k| fit(rest, &n[k..])),
            Some(('?', rest)) => !n.is_empty() && fit(rest, &n[1..]),
            Some((c, rest)) => n.first().is_some_and(|d| d.eq_ignore_ascii_case(c)) && fit(rest, &n[1..]),
        }
    }
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    fit(&p, &n)
}

/// The save folders `is_open` looks in: the `save` folder of every folder of the search path the
/// menus use for the install at `root` (data, the campaign packs, the listed mods), then the user
/// data folder's save folder of every campaign pack (where rr writes its campaigns)
pub fn save_dirs(root: &Path, user_dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = crate::gamedata::sources_of(root).iter().filter_map(|dir| crate::util::find_path(dir, "save")).filter(|p| p.is_dir()).collect();
    for pack in crate::gamedata::campaign_names(root) {
        out.push(crate::campaign_save::SaveRoots::for_pack(root, &pack, user_dir).user);
    }
    out
}

/// The per-level limits of `mission/MaxOperatives.txt` and `mission/MaxTerrorists.txt`: each
/// mission file's name as the files spell it and its count, in the order first read
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Caps {
    pub operatives: Vec<(String, i32)>,
    pub terrorists: Vec<(String, i32)>,
}

impl Caps {
    /// Every `MaxOperatives.txt` and `MaxTerrorists.txt` of the search path, `data/` first and
    /// the most important folder last: a name spelt exactly as an earlier one replaces its count;
    /// any other spelling, other case included, is a new entry after the others
    pub fn load(dp: &DataPath) -> Caps {
        let mut caps = Caps::default();
        for root in dp.roots.iter().rev() {
            for (file, table) in [("mission/MaxOperatives.txt", &mut caps.operatives), ("mission/MaxTerrorists.txt", &mut caps.terrorists)] {
                if let Some(bytes) = crate::util::find_path(root, file).filter(|p| p.is_file()).and_then(|p| std::fs::read(p).ok()) {
                    read_counts(table, &bytes);
                }
            }
        }
        caps
    }

    /// The most operatives `level` (its mission file's name) takes: the count of the first entry
    /// of that name in any case, at most a full team (no least); a level not listed takes a full team
    pub fn operatives(&self, level: &str) -> i32 {
        first(&self.operatives, level).map_or(MOST_OPERATIVES, |n| n.min(MOST_OPERATIVES))
    }

    /// The count MaxOperatives gives `level` (first entry of that name in any case, at most a full team), None when no
    /// file lists it
    pub fn listed_operatives(&self, level: &str) -> Option<usize> {
        first(&self.operatives, level).map(|n| n.clamp(0, MOST_OPERATIVES) as usize)
    }

    /// The most terrorists `level` takes: the count of the first entry of that name in any case,
    /// never above `global` (the game's own most, compared as unsigned numbers); a level not
    /// listed takes `global`
    /// An added hunt (`x_lwf_tht`, see `mission::EXTRA_HUNT`) with no line of its own takes its
    /// Lone Wolf mission's: the level holds as many
    pub fn terrorists(&self, level: &str, global: u32) -> u32 {
        let count = first(&self.terrorists, level).or_else(|| {
            let cut = level.len().checked_sub("_tht.tht".len())?;
            let lone = level.get(..cut).filter(|l| l.to_ascii_lowercase().ends_with("_lwf"))?;
            first(&self.terrorists, &format!("{lone}.lwf"))
        });
        count.map_or(global, |n| (n as u32).min(global))
    }
}

/// The count of the first entry of `table` named `level` in any case
fn first(table: &[(String, i32)], level: &str) -> Option<i32> {
    table.iter().find(|(name, _)| name.eq_ignore_ascii_case(level)).map(|&(_, n)| n)
}

/// The most operatives a custom mission takes
const MOST_OPERATIVES: i32 = 8;

/// The `"name" count` pairs of one file into `table`: a name spelt exactly as a known one gets
/// the new count, any other is added at the end. A name with no count after it ends the file and
/// is not kept: the original's own bug is fixed here (the game keeps the name without a count,
/// so every name added after it is paired with the wrong count)
fn read_counts(table: &mut Vec<(String, i32)>, bytes: &[u8]) {
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let mut rest = text.as_str();
    while let Some(name) = crate::shell::tables::next_token(&mut rest) {
        let Some(count) = crate::shell::tables::next_token(&mut rest) else { break };
        let count = number(count);
        match table.iter_mut().find(|(known, _)| known == name) {
            Some(entry) => entry.1 = count,
            None => table.push((name.to_string(), count)),
        }
    }
}

/// The number a count's text starts with, as the C library reads one (a sign, then digits; none
/// is 0), within the range of a 32-bit signed number
fn number(text: &str) -> i32 {
    let text = text.trim_start();
    let (minus, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits = &digits[..digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len())];
    let value = digits.parse::<i64>().map_or(if digits.is_empty() { 0 } else { i64::MAX }, |v| v);
    let value = if minus { -value } else { value };
    value.clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }

    #[test]
    fn a_hunt_of_our_own_takes_the_lone_wolf_missions_terrorist_cap() {
        let caps = Caps { operatives: vec![("A_LWF.LWF".into(), 1)], terrorists: vec![("A_LWF.LWF".into(), 12), ("B_LWF_THT.THT".into(), 5), ("B_LWF.LWF".into(), 12)] };
        assert_eq!(caps.terrorists("a_lwf_tht.THT", 50), 12);
        assert_eq!(caps.terrorists("B_LWF_THT.THT", 50), 5, "its own line first");
        assert_eq!(caps.listed_operatives("A_LWF_THT.THT"), None, "a team, not one man");
    }

    #[test]
    fn mp_and_m00_levels_are_never_locked() {
        for stem in ["MP_GRCASTLE_DEF", "mp_vale01_def", "M00_TRAIN", "m00_train.mis"] {
            assert!(is_open(stem, &[]), "{stem}");
        }
        assert!(!is_open("CL04_ASL", &[]));
        assert!(!is_open("Mp_odd", &[]), "only the two spellings of each prefix");
    }

    #[test]
    fn a_level_opens_with_a_save_in_any_camp_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        touch(&b.join("CAMP0002").join("cl04.SAV"));
        touch(&a.join("camp0001").join("CL03.sav"));
        touch(&a.join("other").join("CL05.sav"));
        let dirs = [a, b];
        assert!(is_open("CL04_ASL", &dirs), "a save in the second folder, any case");
        assert!(is_open("CL03.MIS", &dirs), "the name ends at the '.'");
        assert!(!is_open("CL05_ASL", &dirs), "a folder not named camp????");
        assert!(!is_open("CL07_ASL", &dirs));
    }

    #[test]
    fn shipped_saves_open_levels_without_any_rr_save() {
        let root = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        let pack = root.path().join("mods").join("Rainbow Six");
        std::fs::create_dir_all(pack.join("mission")).unwrap();
        std::fs::write(pack.join("mission").join("mission.lst"), b"0\n").unwrap();
        touch(&pack.join("save").join("camp0000").join("CL04.sav"));
        let dirs = save_dirs(root.path(), user.path());
        assert!(is_open("CL04_ASL", &dirs));
        assert!(!is_open("CL05_ASL", &dirs));
    }

    #[test]
    fn every_search_path_folder_with_a_save_folder_counts() {
        let root = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        let r = root.path();
        touch(&r.join("data").join("save").join("camp0000").join("CL08.sav"));
        touch(&r.join("mods").join("Extra").join("save").join("camp0001").join("CL09.sav"));
        touch(&r.join("mods").join("Other").join("save").join("camp0000").join("CL10.sav"));
        std::fs::write(r.join("ModsSettings.txt"), "// MODS SETTINGS - LIST OF MODS ACTIVE ON THIS SYSTEM\n\"\\mods\\Extra\"\n").unwrap();
        let dirs = save_dirs(r, user.path());
        assert!(is_open("CL08_ASL", &dirs), "data's own save folder");
        assert!(is_open("CL09_ASL", &dirs), "a listed mod with no mission list");
        assert!(!is_open("CL10_ASL", &dirs), "a mod not listed");
    }

    fn layers(files: &[(&str, &str, &str)]) -> (tempfile::TempDir, DataPath) {
        let dir = tempfile::tempdir().unwrap();
        let mut roots = Vec::new();
        for (layer, name, text) in files {
            let root = dir.path().join(layer);
            std::fs::create_dir_all(root.join("mission")).unwrap();
            std::fs::write(root.join("mission").join(name), text).unwrap();
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        // The search path lists the most important folder first: the files above are earliest first
        roots.reverse();
        let dp = DataPath::from_parts(roots, Vec::new(), dir.path().to_path_buf());
        (dir, dp)
    }

    #[test]
    fn a_later_layer_wins_and_a_name_without_value_ends_the_file() {
        let (_dir, dp) = layers(&[
            ("data", "MaxOperatives.txt", "// men\n\"CL04_ASL.MIS\" 5\n\"CL05_ASL.MIS\" 3\n\"cl04.mis\" 3\n\"CL03.MIS\" 1\n"),
            ("mod", "MaxOperatives.txt", "\"cl04_asl.mis\" 2\n\"CL04.MIS\" 5\n\"CL03.MIS\" 4\n\"CL06_ASL.MIS\"\n"),
            ("data", "MaxTerrorists.txt", "\"CL04_THT.THT\" 12\n"),
            ("mod", "MaxTerrorists.txt", "/* more */ \"CL04_THT.THT\" 9\n"),
        ]);
        let caps = Caps::load(&dp);
        assert_eq!(caps.operatives("CL04_ASL.MIS"), 5, "a name in another case is a second entry; the first is found");
        assert_eq!(caps.operatives("CL05_ASL.MIS"), 3);
        assert_eq!(caps.operatives("CL04.MIS"), 3, "the earlier spelling is found first");
        assert_eq!(caps.operatives("CL03.MIS"), 4, "the same spelling later replaces the count");
        assert_eq!(caps.operatives("CL06_ASL.MIS"), 8, "a name with no count is not kept");
        assert_eq!(caps.terrorists("CL04_THT.THT", 50), 9);
    }

    #[test]
    fn operatives_above_seven_are_eight() {
        let (_dir, dp) = layers(&[("data", "MaxOperatives.txt", "\"A.MIS\" 12\n\"B.MIS\" 8\n\"C.MIS\" 7\n\"D.MIS\" 0\n\"N.MIS\" -2\n")]);
        let caps = Caps::load(&dp);
        assert_eq!(caps.operatives("A.MIS"), 8);
        assert_eq!(caps.operatives("B.MIS"), 8);
        assert_eq!(caps.operatives("c.mis"), 7);
        assert_eq!(caps.operatives("D.MIS"), 0, "no lower limit");
        assert_eq!(caps.operatives("N.MIS"), -2, "a negative count stays negative");
        assert_eq!(caps.operatives("E.MIS"), 8, "a level not in the file");
    }

    #[test]
    fn terrorists_never_exceed_the_global_cap() {
        let (_dir, dp) = layers(&[("data", "MaxTerrorists.txt", "\"A.THT\" 30\n\"B.THT\" 80\n")]);
        let caps = Caps::load(&dp);
        assert_eq!(caps.terrorists("A.THT", 50), 30);
        assert_eq!(caps.terrorists("A.THT", 20), 20);
        assert_eq!(caps.terrorists("b.tht", 50), 50);
        assert_eq!(caps.terrorists("C.THT", 50), 50, "a level not in the file has the global cap");
    }

    #[test]
    fn medals_and_locks_are_independent() {
        let rewards = crate::shell::rewards::Rewards::parse("CL04_ASL.MIS;1;0;0;\n");
        let frame = medal_frame(rewards.wins("CL04_ASL.MIS"));
        assert!(frame > 0, "the win shows its medal");
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("camp0000").join("CL03.sav"));
        assert!(!is_open("CL04_ASL", &[dir.path().to_path_buf()]), "and the level stays locked");
    }

    /// The install the build check reads: `RR_BO_INSTALL`, else `~/rr-bo-install`
    fn install() -> Option<PathBuf> {
        std::env::var_os("RR_BO_INSTALL")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("rr-bo-install")))
            .filter(|p| p.join("mods").is_dir())
    }

    #[test]
    fn cl04_lock_follows_the_saves_not_the_medals() {
        let Some(root) = install() else {
            eprintln!("SKIPPED: no install with mods/ (RR_BO_INSTALL)");
            return;
        };
        let user = tempfile::tempdir().unwrap();
        let dirs = save_dirs(&root, user.path());
        let open = is_open("CL04_ASL", &dirs);
        // Every CL04*.sav in a camp???? folder of the save folders, listed one by one
        let mut saves = Vec::new();
        for dir in &dirs {
            for (_, camp) in entries(dir).filter(|(n, p)| matches(CAMPAIGN_FOLDER, n) && p.is_dir()) {
                saves.extend(entries(&camp).filter(|(n, p)| matches("CL04*.sav", n) && p.is_file()).map(|(_, p)| p));
            }
        }
        // rr's own MissionRewards.txt: the medals rr's custom missions have won
        let rewards = crate::shell::rewards::path().map(|p| crate::shell::rewards::Rewards::load(&p)).unwrap_or_default();
        let medal = medal_frame(rewards.wins("CL04_ASL.MIS"));
        eprintln!("CL04 BUILD CHECK: open={open} saves={saves:?} medal_frame={medal} (rr's own MissionRewards.txt)");
        assert_eq!(open, !saves.is_empty());
    }
}
