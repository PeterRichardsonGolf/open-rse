//! The game's string table (`text/interface/<language>/r6_string_table.txt`, `KEY  "text"`) and
//! colour table (`text/r6_color_table.txt`, `RSC_KEY  R G B`), as the shell looks its keys up.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::datapath::DataPath;

pub type Rgb = [u8; 3];

pub(crate) fn string_path(language: &str) -> String {
    format!("data/text/interface/{language}/r6_string_table.txt")
}

/// The next bare or quoted value, skipping whitespace and comments. A quoted value ends at the
/// next quote or with its line, whichever comes first
pub(crate) fn next_token<'a>(input: &mut &'a str) -> Option<&'a str> {
    loop {
        *input = input.trim_start_matches([' ', '\t', '\r', '\n']);
        if let Some(rest) = input.strip_prefix("//") {
            *input = rest.split_once('\n')?.1;
        } else if let Some(rest) = input.strip_prefix("/*") {
            *input = rest.split_once("*/")?.1;
        } else {
            break;
        }
    }
    if let Some(rest) = input.strip_prefix('"') {
        let end = rest.find(['"', '\r', '\n']).unwrap_or(rest.len());
        let (value, rest) = rest.split_at(end);
        *input = rest.strip_prefix('"').unwrap_or(rest);
        return Some(value);
    }
    if input.is_empty() {
        return None;
    }
    let end = input.find([' ', '\t', '\r', '\n']).unwrap_or(input.len());
    let (value, rest) = input.split_at(end);
    *input = rest;
    Some(value)
}

/// The keys and their text, with later values replacing earlier ones.
pub fn parse_strings(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    merge_strings(&mut out, text);
    out
}

/// One table's keys and texts over `out`'s. Of a key the table gives twice, the last text counts,
/// or with `first_stays` the first
fn merge_table(out: &mut HashMap<String, String>, mut text: &str, first_stays: bool) {
    let mut own = HashSet::new();
    while let Some(key) = next_token(&mut text) {
        if key == "STRING_TABLE_END" {
            break;
        }
        let Some(value) = next_token(&mut text) else { break };
        if own.insert(key) || !first_stays {
            out.insert(key.to_string(), value.to_string());
        }
    }
}

pub fn merge_strings(out: &mut HashMap<String, String>, text: &str) {
    merge_table(out, text, false);
}

/// Whether the game in `root` keeps the first text of a key its table gives twice, as Rogue
/// Spear does; Black Ops keeps the last
fn first_stays(root: &Path) -> bool {
    // The program the tables file is read from says which game it is; without one, the files do
    match crate::gamespec::program_entry(root) {
        Some((program, _)) => program == "RogueSpear.exe",
        None => crate::gamespec::detect(root).is_some_and(|g| g.id == crate::gamespec::GameId::RogueSpear),
    }
}

/// As `layered_strings`, but a blank text (empty or only spaces) never replaces a text an earlier (lower) table
/// gave: the launcher shows the stock text where a mod blanks one
pub(crate) fn layered_strings_filled(tables: Vec<Vec<u8>>, first_stays: bool) -> HashMap<String, String> {
    let mut strings: HashMap<String, String> = HashMap::new();
    for bytes in tables.iter().rev() {
        let text: String = bytes.iter().map(|&b| b as char).collect();
        let mut layer = HashMap::new();
        merge_table(&mut layer, &text, first_stays);
        for (key, value) in layer {
            if value.trim().is_empty() && strings.get(&key).is_some_and(|old| !old.trim().is_empty()) {
                continue;
            }
            strings.insert(key, value);
        }
    }
    strings
}

/// How many texts the mod in `dir` blanks that `shown` (the launcher's filled tables) has text for,
/// read by the rule of the game in `root`
pub fn blanked_by(root: &std::path::Path, dir: &std::path::Path, shown: &HashMap<String, String>) -> usize {
    let own = layers_merged(string_layers(&crate::langpath::folder(), |path| crate::gamedata::read_every_from(&[dir.to_path_buf()], path)), first_stays(root));
    own.iter().filter(|(key, value)| value.trim().is_empty() && shown.get(*key).is_some_and(|t| !t.trim().is_empty())).count()
}

/// The tables arrive in file search order. Load the base first so a mod replaces only its own keys.
pub(crate) fn layered_strings(tables: Vec<Vec<u8>>) -> HashMap<String, String> {
    layers_merged(tables, false)
}

fn layers_merged(tables: Vec<Vec<u8>>, first_stays: bool) -> HashMap<String, String> {
    let mut strings = HashMap::new();
    for bytes in tables.iter().rev() {
        let text: String = bytes.iter().map(|&b| b as char).collect();
        merge_table(&mut strings, &text, first_stays);
    }
    strings
}

/// The string tables of the language folder `folder`, then those of the english one, each as
/// `read` gives them (the first the most important): a key the language's tables lack is english
fn string_layers(folder: &str, read: impl Fn(&str) -> Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut layers = read(&string_path(folder));
    if !crate::gamedata::same_name(folder, crate::langpath::BASE) {
        layers.extend(read(&string_path(crate::langpath::BASE)));
    }
    layers
}

/// The selected language's strings from all active folders, read again when the game's files
/// change (a language, a mod switched, a campaign picked: `gamedata::changes`).
pub(crate) fn game_strings() -> std::sync::Arc<HashMap<String, String>> {
    static STRINGS: crate::gamedata::ByChanges<HashMap<String, String>> = crate::gamedata::ByChanges::new();
    STRINGS.get(|| layers_merged(string_layers(&crate::langpath::folder(), |path| crate::gamedata::read_every(path)), first_stays(&crate::gamedata::root_or_here())))
}

/// `RSC_KEY R G B` lines (the kit page's list title is keyed `RCS_PMK_LIST_TITLE_TEXT`, so that spelling too)
pub fn parse_colours(text: &str) -> HashMap<String, Rgb> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let mut w = line.split_whitespace();
        let Some(key) = w.next().filter(|k| k.starts_with("RSC_") || k.starts_with("RCS_")) else { continue };
        let n: Vec<u8> = w.take(3).filter_map(|v| v.parse().ok()).collect();
        if let [r, g, b] = n[..] {
            out.insert(key.to_string(), [r, g, b]);
        }
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Tables {
    pub strings: HashMap<String, String>,
    pub colours: HashMap<String, Rgb>,
}

impl Tables {
    /// The active layers' tables, with later layers replacing individual values.
    pub fn load(dp: &DataPath) -> Tables {
        let strings = layers_merged(string_layers(&crate::langpath::folder(), |path| crate::gamedata::read_every_from(&dp.roots, path)), first_stays(&dp.root));
        let mut colours = HashMap::new();
        for bytes in crate::gamedata::read_every_from(&dp.roots, "data/text/r6_color_table.txt").iter().rev() {
            colours.extend(parse_colours(&String::from_utf8_lossy(bytes)));
        }
        Tables { strings, colours }
    }

    /// As `load`, for the launcher: a text a mod blanks is the stock text
    pub fn load_filled(dp: &DataPath) -> Tables {
        let mut t = Tables::load(dp);
        t.strings = layered_strings_filled(string_layers(&crate::langpath::folder(), |path| crate::gamedata::read_every_from(&dp.roots, path)), first_stays(&dp.root));
        t
    }

    /// The text of a key, or the key itself when the table has none
    pub fn text(&self, key: &str) -> String {
        self.strings.get(key).cloned().unwrap_or_else(|| key.to_string())
    }

    pub fn colour(&self, key: Option<&str>) -> Rgb {
        key.and_then(|k| self.colours.get(k)).copied().unwrap_or([255, 255, 255])
    }

    /// The colour key of the bitmaps' clear pixels
    pub fn transparent(&self) -> Rgb {
        self.colours.get("RSC_TRANSPARENT").copied().unwrap_or([248, 0, 128])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_text_and_colours() {
        let s = parse_strings("// head\nMMW_QUIT\t\t\"QUIT\"\nTUT_GRP_FIRE_AND_MOVEMENT\t\"Fire & Movement\"\t\nMMW_QUIT \"again\"\nEMPTY \"\"\n");
        assert_eq!(s.get("MMW_QUIT").map(String::as_str), Some("again"));
        assert_eq!(s.get("TUT_GRP_FIRE_AND_MOVEMENT").map(String::as_str), Some("Fire & Movement"));
        assert_eq!(s.get("EMPTY").map(String::as_str), Some(""));
        let c = parse_colours("// x\nRSC_TRANSPARENT\t\t\t\t\t\t\t248 0 128\nRSC_BAD 1 2\n");
        assert_eq!(c.get("RSC_TRANSPARENT"), Some(&[248, 0, 128]));
        assert!(!c.contains_key("RSC_BAD"));
    }

    #[test]
    fn string_tokens_keep_quoted_comments_and_stop_at_the_end_marker() {
        let strings = parse_strings("/* comment */ \"KEY\" \"first // still text\"\nSTRING_TABLE_END\nKEY ignored");
        assert_eq!(strings.get("KEY").map(String::as_str), Some("first // still text"));
    }

    #[test]
    fn a_quoted_text_without_its_closing_quote_ends_with_its_line() {
        let strings = parse_strings("A \"spa spring\r\nB \"two  \nC \"\" D x\"/y\nE \"five\" F six\nSTRING_TABLE_END\n");
        let of = |k: &str| strings.get(k).map(String::as_str);
        assert_eq!([of("A"), of("B"), of("C")], [Some("spa spring"), Some("two  "), Some("")]);
        assert_eq!([of("D"), of("E"), of("F")], [Some("x\"/y"), Some("five"), Some("six")]);
    }

    #[test]
    fn a_key_given_twice_keeps_rogue_spears_first_text_and_black_ops_last() {
        let tables = |black_ops: bool| {
            let dir = tempfile::tempdir().unwrap();
            let write = |place: &str, text: &str| {
                let p = dir.path().join(place);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            };
            write("data/map/a.rsb", "");
            write("data/texture/a.rsb", "");
            if black_ops {
                write("mods/Black Ops/ModsContents.txt", "");
            }
            write("data/text/interface/english/r6_string_table.txt", "A \"first\"\nA \"second\"\nB \"base\"\n");
            write("over/text/interface/english/r6_string_table.txt", "B \"over one\"\nB \"over two\"\n");
            let dp = DataPath::from_parts(["over", "data"].map(|p| dir.path().join(p)).to_vec(), Vec::new(), dir.path().to_path_buf());
            let t = Tables::load(&dp);
            [t.text("A"), t.text("B")]
        };
        // a table over another still replaces its texts, whichever of its own lines counts
        assert_eq!(tables(false), ["first", "over one"]);
        assert_eq!(tables(true), ["second", "over two"]);
    }

    #[test]
    fn a_languages_table_is_over_the_english_one_key_by_key() {
        let read = |path: &str| match path {
            "data/text/interface/polish/r6_string_table.txt" => vec![b"A \"pl a\"\n".to_vec()],
            "data/text/interface/english/r6_string_table.txt" => vec![b"A \"en a\"\nB \"en b\"\n".to_vec()],
            _ => Vec::new(),
        };
        let strings = layered_strings(string_layers("polish", read));
        assert_eq!((strings["A"].as_str(), strings["B"].as_str()), ("pl a", "en b"));
        let english = layered_strings(string_layers("english", read));
        assert_eq!(english["A"], "en a");
    }

    #[test]
    fn every_places_string_table_is_read_and_the_most_important_wins_key_by_key() {
        let dir = std::env::temp_dir().join(format!("rr-tables-layers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |place: &str, text: &str| {
            let d = dir.join(place).join("text/interface/english");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("r6_string_table.txt"), text).unwrap();
        };
        // A full table in a pack, a pack that changes one key, a mod that adds one; data has none
        std::fs::create_dir_all(dir.join("data")).unwrap();
        write("pack", "A \"pack a\"\nB \"pack b\"\nC \"pack c\"\n");
        write("over", "B \"over b\"\n");
        write("mod", "D \"mod d\"\n");
        std::fs::write(dir.join("pack/text/r6_color_table.txt"), "RSC_FIRST 9 8 7\nRSC_SECOND 6 5 4").unwrap();
        std::fs::write(dir.join("mod/text/r6_color_table.txt"), "RSC_SECOND 3 2 1").unwrap();
        let dp = DataPath::from_parts(["mod", "over", "pack", "data"].map(|p| dir.join(p)).to_vec(), Vec::new(), dir.clone());
        let t = Tables::load(&dp);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(["A", "B", "C", "D", "E"].map(|k| t.text(k)), ["pack a", "over b", "pack c", "mod d", "E"]);
        assert_eq!(t.colours["RSC_FIRST"], [9, 8, 7]);
        assert_eq!(t.colours["RSC_SECOND"], [3, 2, 1]);
    }

    fn blanking_mod(dir: &std::path::Path) -> DataPath {
        let write = |place: &str, text: &str| {
            let d = dir.join(place).join("text/interface/english");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("r6_string_table.txt"), text).unwrap();
        };
        write("data", "MMW_SINGLE_PLAYER \"CAMPAIGN MODE\"\nMMW_CUSTOM_MISSION \"CUSTOM MISSION\"\nMMW_QUIT \"QUIT\"\n");
        write("mod", "MMW_SINGLE_PLAYER \"\"\nMMW_CUSTOM_MISSION \"   \"\nMMW_QUIT \"LEAVE\"\nMOD_ONLY \"\"\n");
        DataPath::from_parts(["mod", "data"].map(|p| dir.join(p)).to_vec(), Vec::new(), dir.to_path_buf())
    }

    #[test]
    fn a_text_a_mod_blanks_reads_the_stock_text_in_the_launcher() {
        let dir = std::env::temp_dir().join(format!("rr-tables-blank-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dp = blanking_mod(&dir);
        let filled = Tables::load_filled(&dp);
        let plain = Tables::load(&dp);
        let blanked = blanked_by(&dir, &dir.join("mod"), &filled.strings);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(filled.text("MMW_SINGLE_PLAYER"), "CAMPAIGN MODE");
        assert_eq!(filled.text("MMW_CUSTOM_MISSION"), "CUSTOM MISSION");
        assert_eq!(filled.text("MMW_QUIT"), "LEAVE", "a mod's own text still wins");
        assert_eq!(filled.strings.get("MOD_ONLY").map(String::as_str), Some(""), "a blank with no stock text stays blank");
        assert_eq!(plain.text("MMW_SINGLE_PLAYER"), "", "the in-game tables are not changed");
        assert_eq!(blanked, 2, "only the keys stock has text for count");
    }

    #[test]
    fn a_mod_that_blanks_nothing_blanks_no_text() {
        let dir = std::env::temp_dir().join(format!("rr-tables-noblank-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dp = blanking_mod(&dir);
        std::fs::write(dir.join("mod/text/interface/english/r6_string_table.txt"), "MMW_QUIT \"LEAVE\"\n").unwrap();
        let filled = Tables::load_filled(&dp);
        let blanked = blanked_by(&dir, &dir.join("mod"), &filled.strings);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(blanked, 0);
    }

    fn install(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for f in files {
            let p = dir.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        dir
    }

    fn signature(id: crate::gamespec::GameId) -> Vec<&'static str> {
        crate::gamespec::spec_of(id).signature.to_vec()
    }

    #[test]
    fn a_string_table_follows_the_rule_of_the_game_whose_program_is_picked() {
        use crate::gamespec::GameId::{BlackOps, RogueSpear};
        let with = |programs: &[&'static str], data: crate::gamespec::GameId| {
            let mut files = signature(data);
            files.extend_from_slice(programs);
            let dir = install(&files);
            first_stays(dir.path())
        };
        assert!(with(&["RogueSpear.exe"], BlackOps), "its program says Rogue Spear");
        assert!(!with(&["R6BO.exe"], RogueSpear), "its program says Black Ops");
        assert!(!with(&["R6BO.exe", "RogueSpear.exe"], RogueSpear), "both: the program picked");
        assert!(with(&[], RogueSpear), "no program: by its files");
        assert!(!with(&[], BlackOps));
    }

    #[test]
    fn the_blanked_count_follows_the_games_rule() {
        let dir = install(&["RogueSpear.exe"]);
        let place = dir.path().join("mod/text/interface/english");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(place.join("r6_string_table.txt"), "A \"\"\nA \"text\"\n").unwrap();
        let shown = HashMap::from([("A".to_string(), "stock".to_string())]);
        assert_eq!(blanked_by(dir.path(), &dir.path().join("mod"), &shown), 1, "Rogue Spear keeps the first, the blank");
        std::fs::remove_file(dir.path().join("RogueSpear.exe")).unwrap();
        std::fs::write(dir.path().join("R6BO.exe"), "").unwrap();
        assert_eq!(blanked_by(dir.path(), &dir.path().join("mod"), &shown), 0, "Black Ops keeps the last");
    }
}
