//! The custom mission's medals: how many times each mission has been won at each difficulty, kept
//! in the original's own file format (`MissionRewards.txt`), and the medal its row shows in the
//! custom mission's level list.
//!
//! The file: a `// MISSION REWARDS` line, then one line a mission, its file's name in capitals and
//! its wins at easy, medium and hard, each followed by `;`, the whole in quotes:
//! `"CL01_THT.THT;1;0;0;"`. Lines end in CR LF, as the original writes them.
//!
//! A win counts when a mission started from the custom mission screen ends complete, the results
//! showing after it (not the quick menu's STATUS DISPLAY), and no cheat was used in it. The
//! counts go up by one a win; the medals only ask whether a count is above nothing.

use std::path::{Path, PathBuf};

use crate::mission::Difficulty;

/// The file's name, as the original's
pub const FILE: &str = "MissionRewards.txt";

const HEADER: &str = "// MISSION REWARDS";

/// Where rr keeps the file: in its own folder under `$XDG_DATA_HOME` (or `~/.local/share`)
pub fn path() -> Option<PathBuf> {
    crate::testrun::data_dir().map(|d| d.join(FILE))
}

/// The name a mission goes by in the file: its file's name with the extension, in capitals
/// (`cl01_tht` of the hunt type is `CL01_THT.THT`)
pub fn key(stem: &str, ext: &str) -> String {
    // A name that carries its type is not given it twice
    let stem = crate::mission::typed_name(stem).filter(|(_, e)| e.eq_ignore_ascii_case(ext)).map_or(stem, |(s, _)| s);
    format!("{stem}.{ext}").to_ascii_uppercase()
}

/// The wins, mission by mission, in the file's order
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rewards {
    /// Each mission's key and its wins at easy, medium and hard
    pub entries: Vec<(String, [u32; 3])>,
}

impl Rewards {
    /// The file's missions; none when it cannot be read
    pub fn load(path: &Path) -> Rewards {
        std::fs::read(path).map(|b| Rewards::parse(&String::from_utf8_lossy(&b))).unwrap_or_default()
    }

    pub fn parse(text: &str) -> Rewards {
        let mut out = Rewards::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("//") {
                continue;
            }
            let inner = line.trim_matches('"');
            let mut fields = inner.split(';');
            let Some(name) = fields.next().map(str::trim).filter(|n| !n.is_empty()) else { continue };
            let mut wins = [0u32; 3];
            for w in wins.iter_mut() {
                *w = fields.next().and_then(|f| f.trim().parse().ok()).unwrap_or(0);
            }
            out.entries.push((name.to_ascii_uppercase(), wins));
        }
        out
    }

    /// The file as the original writes it
    pub fn to_text(&self) -> String {
        let mut t = format!("{HEADER}\r\n");
        for (name, [e, m, h]) in &self.entries {
            t += &format!("\"{name};{e};{m};{h};\"\r\n");
        }
        t
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_text())
    }

    /// A mission's wins at easy, medium and hard (none for a mission not in the file)
    pub fn wins(&self, key: &str) -> [u32; 3] {
        self.entries.iter().find(|(n, _)| n.eq_ignore_ascii_case(key)).map_or([0; 3], |(_, w)| *w)
    }

    /// One more win of the mission at the difficulty; a mission not yet in the file is added at its end
    pub fn record(&mut self, key: &str, difficulty: Difficulty) {
        let at = match self.entries.iter().position(|(n, _)| n.eq_ignore_ascii_case(key)) {
            Some(i) => i,
            None => {
                self.entries.push((key.to_ascii_uppercase(), [0; 3]));
                self.entries.len() - 1
            }
        };
        let slot = match difficulty {
            Difficulty::Easy => 0,
            Difficulty::Medium => 1,
            Difficulty::Hard => 2,
        };
        self.entries[at].1[slot] += 1;
    }
}

/// Records a win in the file at `path`: read, counted, written back
pub fn record_win(path: &Path, key: &str, difficulty: Difficulty) -> std::io::Result<()> {
    let mut r = Rewards::load(path);
    r.record(key, difficulty);
    r.save(path)
}

/// The row of the medal strip (`shell_customlist_hilitel8`) a level's row shows for its wins at
/// easy, medium and hard: 0 none; 1 hard alone (gold), 2 medium alone (silver), 3 easy alone
/// (bronze); 4 medium and hard, 5 easy and medium, 6 easy and hard, 7 all three
pub fn medal_row(wins: [u32; 3]) -> u32 {
    match (wins[0] > 0, wins[1] > 0, wins[2] > 0) {
        (false, false, false) => 0,
        (false, false, true) => 1,
        (false, true, false) => 2,
        (true, false, false) => 3,
        (false, true, true) => 4,
        (true, true, false) => 5,
        (true, false, true) => 6,
        (true, true, true) => 7,
    }
}

/// The medal the difficulty list's row shows, in its order easy, medium, hard
pub fn difficulty_row(row: usize) -> u32 {
    match row {
        0 => 3,
        1 => 2,
        2 => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_originals_file_reads_and_writes_back_the_same() {
        let text = "// MISSION REWARDS\r\n\"CL01_THT.THT;1;0;0;\"\r\n";
        let r = Rewards::parse(text);
        assert_eq!(r.entries, vec![("CL01_THT.THT".to_string(), [1, 0, 0])]);
        assert_eq!(r.to_text(), text);
        assert_eq!(r.wins("cl01_tht.tht"), [1, 0, 0]);
        assert_eq!(r.wins("BT01_THT.THT"), [0, 0, 0]);
    }

    #[test]
    fn a_win_counts_at_its_difficulty_and_a_new_mission_goes_last() {
        let mut r = Rewards::parse("// MISSION REWARDS\n\"CL01_THT.THT;1;0;0;\"\n");
        r.record("CL01_THT.THT", Difficulty::Hard);
        r.record("CL01_THT.THT", Difficulty::Easy);
        r.record(&key("bt02_asl", "asl"), Difficulty::Medium);
        assert_eq!(r.entries, vec![("CL01_THT.THT".to_string(), [2, 0, 1]), ("BT02_ASL.ASL".to_string(), [0, 1, 0])]);
    }

    #[test]
    fn the_key_is_the_files_name_in_capitals() {
        assert_eq!(key("cl01_tht", "tht"), "CL01_THT.THT");
        assert_eq!(key("BT02_lwf", "lwf"), "BT02_LWF.LWF");
    }

    #[test]
    fn each_mix_of_wins_takes_its_medal_row() {
        assert_eq!(medal_row([0, 0, 0]), 0);
        assert_eq!(medal_row([0, 0, 3]), 1);
        assert_eq!(medal_row([0, 2, 0]), 2);
        assert_eq!(medal_row([1, 0, 0]), 3);
        assert_eq!(medal_row([0, 1, 1]), 4);
        assert_eq!(medal_row([1, 1, 0]), 5);
        assert_eq!(medal_row([1, 0, 1]), 6);
        assert_eq!(medal_row([4, 5, 6]), 7);
        // The difficulty list: easy the bronze, medium the silver, hard the gold
        assert_eq!([difficulty_row(0), difficulty_row(1), difficulty_row(2)], [3, 2, 1]);
    }

    #[test]
    fn a_win_is_written_to_the_file_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join(FILE);
        record_win(&path, "CL01_THT.THT", Difficulty::Easy).unwrap();
        record_win(&path, "CL01_THT.THT", Difficulty::Medium).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "// MISSION REWARDS\r\n\"CL01_THT.THT;1;1;0;\"\r\n");
        assert_eq!(Rewards::load(&dir.path().join("none.txt")), Rewards::default());
    }

    #[test]
    fn the_file_is_kept_in_rrs_own_folder() {
        // Only where the path ends: the folder is the data folder's (tested with it)
        assert!(path().map_or(true, |p| p.ends_with("rogue-reborn/MissionRewards.txt")));
    }
}

#[cfg(test)]
mod typed_keys {
    #[test]
    fn a_name_that_carries_its_type_is_not_given_it_twice() {
        assert_eq!([super::key("rm01.tht", "tht"), super::key("rm01", "tht"), super::key("cl01_tht", "tht")], ["RM01.THT", "RM01.THT", "CL01_THT.THT"]);
    }
}
