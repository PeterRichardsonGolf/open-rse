//! A custom mission's rating files (`*.rat` in a save folder): each holds up to ten finished games of one mission, a
//! line each, nine ';' fields a line. The game reads and clears them on its MISSION RATINGS window; nothing writes them
//! (the game has no writer either), so a player has them only when copied from another install.

use std::path::{Path, PathBuf};

/// One rating file: where it is, its mission's title, the string table key of its mission type (from the last four
/// letters of its name) and its records
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RatFile {
    pub path: PathBuf,
    pub title: String,
    pub suffix_key: Option<&'static str>,
    pub records: Vec<[String; FIELDS]>,
}

/// The fields of a record, and the most records a file keeps
pub const FIELDS: usize = 9;
pub const MOST_RECORDS: usize = 10;

/// The field separator of a record line
const SEPARATOR: char = ';';

/// The file's extension
const EXTENSION: &str = "rat";

/// The last letters of a file's name that name its mission type, with the type's string table key
const SUFFIXES: [(&str, &str); 6] = [
    ("_asl", "CMW_ASSAULT"),
    ("_lwf", "CMW_LONE_WOLF"),
    ("_tht", "CMW_TERRORIST_HUNT"),
    ("_hrc", "CMW_HOSTAGE_RESCUE"),
    ("_def", "CMW_DEFEND"),
    ("_rcn", "CMW_RECON"),
];

/// How many letters at the end of the name the type is read from
const SUFFIX_LEN: usize = 4;

/// Between the title and the type's word in a file's row
const TITLE_GAP: &str = " - ";

/// The detail list's header: the space runs before and between its five words
const HEADER_GAPS: [&str; 5] = ["           ", "            ", "    ", "     ", "   "];
/// The detail list's header words, in their order
pub const HEADER_KEYS: [&str; 5] = ["MRW_DATE_TIME", "MRW_OPERATIVE", "MRW_TOTAL_ACCURACY", "MRW_ELAPSED_TIME", "MRW_MISSION_RATING"];
/// A record's row: what stands between fields 1 and 2, 2 and 3, ... 7 and 8 (field 0 is not shown)
const RECORD_GAPS: [&str; 7] = ["      ", "   ", "/", "/", "      ", "      ", "      "];

impl RatFile {
    /// The file's row in the left list: its title, then " - " and its type's word when its name gives a type
    pub fn row(&self, word: impl Fn(&str) -> String) -> String {
        match self.suffix_key {
            Some(key) => format!("{}{TITLE_GAP}{}", self.title, word(key)),
            None => self.title.clone(),
        }
    }
}

/// The type's string table key the file name `stem` (without its extension) gives: its last four letters, any case
pub fn suffix_key(stem: &str) -> Option<&'static str> {
    let chars: Vec<char> = stem.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(SUFFIX_LEN)..].iter().collect::<String>().to_lowercase();
    SUFFIXES.iter().find(|(s, _)| *s == tail).map(|(_, key)| *key)
}

/// Every `*.rat` file of `save_dir` (any case of the extension), in name order, each with the title `title_of` gives its
/// name (without the extension) and its records
pub fn list(save_dir: &Path, title_of: impl Fn(&str) -> String) -> Vec<RatFile> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(save_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION)))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            RatFile { title: title_of(&stem), suffix_key: suffix_key(&stem), records: read(&path), path }
        })
        .collect()
}

/// The records of the rating file `path`: its first ten lines, each split at ';' into nine fields (a field past the
/// ninth is dropped, a missing one is empty). None for a file that cannot be read
pub fn read(path: &Path) -> Vec<[String; FIELDS]> {
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    let text = String::from_utf8_lossy(&bytes);
    text.lines()
        .take(MOST_RECORDS)
        .map(|line| {
            let mut fields: [String; FIELDS] = Default::default();
            for (slot, field) in fields.iter_mut().zip(line.trim_end_matches('\r').split(SEPARATOR)) {
                *slot = field.to_string();
            }
            fields
        })
        .collect()
}

/// Deletes the rating file `path`
pub fn clear(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path)
}

/// The detail list's header row: the five header words (as `word` gives them) with their space runs
pub fn header_row(word: impl Fn(&str) -> String) -> String {
    HEADER_GAPS.iter().zip(HEADER_KEYS).map(|(gap, key)| format!("{gap}{}", word(key))).collect()
}

/// A record's row in the detail list: fields 1 to 8 with what stands between them
pub fn record_row(record: &[String; FIELDS]) -> String {
    let mut out = record[1].clone();
    for (gap, field) in RECORD_GAPS.iter().zip(&record[2..]) {
        out.push_str(gap);
        out.push_str(field);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn rat_files_take_their_suffix_from_the_last_four_letters() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a_asl.rat", "b_LWF.RAT", "c_tht.rat", "d_hrc.rat", "e_def.rat", "f_rcn.rat", "plain.rat", "asl.rat", "g_asl.txt"] {
            write(dir.path(), name, "");
        }
        let files = list(dir.path(), |stem| format!("T{stem}"));
        let got: Vec<(String, Option<&str>)> = files.iter().map(|f| (f.title.clone(), f.suffix_key)).collect();
        assert_eq!(
            got,
            vec![
                ("Ta_asl".to_string(), Some("CMW_ASSAULT")),
                ("Tasl".to_string(), None),
                ("Tb_LWF".to_string(), Some("CMW_LONE_WOLF")),
                ("Tc_tht".to_string(), Some("CMW_TERRORIST_HUNT")),
                ("Td_hrc".to_string(), Some("CMW_HOSTAGE_RESCUE")),
                ("Te_def".to_string(), Some("CMW_DEFEND")),
                ("Tf_rcn".to_string(), Some("CMW_RECON")),
                ("Tplain".to_string(), None),
            ],
            "every .rat file, any case, the type from its last four letters; other files left out"
        );
        let word = |k: &str| k.trim_start_matches("CMW_").to_string();
        assert_eq!(files[0].row(word), "Ta_asl - ASSAULT");
        assert_eq!(files[7].row(word), "Tplain", "no type: the title alone");
        assert!(list(&dir.path().join("none"), |s| s.to_string()).is_empty(), "no folder: no files");
    }

    #[test]
    fn a_rat_file_keeps_ten_records_of_nine_fields() {
        let dir = tempfile::tempdir().unwrap();
        let mut text = String::from("0;1;2;3;4;5;6;7;8;9;10\r\n");
        text.push_str("a;b\n");
        for i in 2..12 {
            text.push_str(&format!("r{i};x;x;x;x;x;x;x;x\n"));
        }
        let p = write(dir.path(), "m_asl.rat", &text);
        let recs = read(&p);
        assert_eq!(recs.len(), MOST_RECORDS, "ten lines at most");
        assert_eq!(recs[0], ["0", "1", "2", "3", "4", "5", "6", "7", "8"].map(String::from), "the fields past the ninth dropped");
        assert_eq!(recs[1], ["a", "b", "", "", "", "", "", "", ""].map(String::from), "missing fields are empty");
        assert_eq!(recs[9][0], "r9");
        assert!(read(&dir.path().join("gone.rat")).is_empty());
        assert_eq!(list(dir.path(), |s| s.to_string())[0].records, recs);
    }

    #[test]
    fn the_detail_rows_join_their_fields_with_the_games_space_runs() {
        let word = |k: &str| k.trim_start_matches("MRW_").to_string();
        assert_eq!(header_row(word), "           DATE_TIME            OPERATIVE    TOTAL_ACCURACY     ELAPSED_TIME   MISSION_RATING");
        let rec = ["0", "1", "2", "3", "4", "5", "6", "7", "8"].map(String::from);
        assert_eq!(record_row(&rec), "1      2   3/4/5      6      7      8", "field 0 not shown");
    }

    #[test]
    fn clearing_deletes_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = write(dir.path(), "m_asl.rat", "a;b\n");
        clear(&p).unwrap();
        assert!(!p.exists());
        assert!(clear(&p).is_err(), "a file already gone says so");
    }
}
