//! A level's names as the launcher lists them: the map's name, the game it comes from and the
//! campaign operation it belongs to.

use std::collections::HashMap;

/// Map code prefix -> the game it comes from, longest prefix first so a multiplayer code
/// (`RSMP05`) is not read as its game's campaign one (`RS`). The games are named as the Black Ops
/// readme names them; training (`M00`) names no game. Black Ops's own maps carry the code alone
/// (`BO Arena War`), with no digits. The one list of game words kept in code (the owner's
/// ruling): every other name comes from the loaded game's files.
pub const PACKS: &[(&str, &str)] = &[
    ("RSMP", "Rogue Spear"),
    ("UOMP", "Urban Operations"),
    ("COMP", "Covert Ops Essentials"),
    ("BTMP", "Black Thorn"),
    ("UOK", "Take Down"),
    ("CL", "Rainbow Six"),
    ("EW", "Eagle Watch"),
    ("RS", "Rogue Spear"),
    ("UO", "Urban Operations"),
    ("CO", "Covert Ops Essentials"),
    ("BT", "Black Thorn"),
    ("TM", "Take Down"),
    ("TD", "Take Down"),
    ("TT", "Take Down"),
    ("BO", "Black Ops"),
];

/// The codes that stand alone, with no digits after them
const BARE_CODES: &[&str] = &["BO"];

/// A level's names: the map's name without its code, the game it comes from (empty when its code
/// names none) and the campaign operation (empty when the game's files name none)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelName {
    pub map: String,
    pub game: String,
    pub op: String,
}

/// The training maps' code: this letter and digits (`M00`); it names no game
const TRAINING: &str = "M";

/// The game a map code (`RS01`, `RSMP05`, `BO`) comes from: the first prefix whose rest is all digits, or a bare code
/// alone. A training code is a code with no game (an empty word); None when it is no code
fn game_of(code: &str) -> Option<&'static str> {
    let code = code.to_ascii_uppercase();
    let digits = |prefix: &str| code.strip_prefix(prefix).is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()));
    let bare = |prefix: &str| BARE_CODES.contains(&prefix) && code == prefix;
    PACKS.iter().find(|(prefix, _)| digits(prefix) || bare(prefix)).map(|(_, game)| *game).or_else(|| digits(TRAINING).then_some(""))
}

/// The names of the level in the mission file `stem` (`RM01_ASL`) whose title is `title` (the
/// string table's text for the mission file's title key: its code, then the map's name). The
/// operation is the string `MSN_NAME_<the stem's code>` as the game writes it, else the text of
/// the briefing's first key `brf_name_key`.
pub fn level_name(stem: &str, title: &str, strings: &HashMap<String, String>, brf_name_key: Option<&str>) -> LevelName {
    let title = title.trim_start();
    let (code, name) = title.split_once(' ').unwrap_or((title, ""));
    let name = name.trim();
    let game = game_of(code);
    let map = match game {
        Some(_) if !name.is_empty() => name,
        _ => title,
    };
    let stem_code = stem.split('_').next().unwrap_or(stem).to_ascii_uppercase();
    let op = strings.get(&format!("MSN_NAME_{stem_code}")).filter(|t| !t.is_empty())
        .or_else(|| brf_name_key.and_then(|k| strings.get(k)))
        .cloned().unwrap_or_default();
    LevelName { map: map.to_string(), game: game.unwrap_or("").to_string(), op }
}

/// "ASSAULT" -> "Assault", "TERRORIST HUNT" -> "Terrorist Hunt"
pub fn title_case(s: &str) -> String {
    s.split_whitespace().map(|w| {
        let mut c = w.chars();
        c.next().map(|f| f.to_uppercase().chain(c.flat_map(|x| x.to_lowercase())).collect::<String>()).unwrap_or_default()
    }).collect::<Vec<_>>().join(" ")
}

/// The line under a level's name: its game and its operation, a dot between, each left out when empty
pub fn sub_line(n: &LevelName) -> String {
    [n.game.as_str(), n.op.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

/// A level's map and game on one line ("Mansion · Rainbow Six"): the right end of BRIEFING's place line
/// (briefing-1-advisors.png)
pub fn map_and_game(n: &LevelName) -> String {
    [n.map.as_str(), n.game.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn briefings_place_line_names_the_map_and_its_game() {
        let n = LevelName { map: "Mansion".into(), game: "Rainbow Six".into(), op: "M02 Cold Thunder".into() };
        assert_eq!(map_and_game(&n), "Mansion \u{b7} Rainbow Six");
        assert_eq!(map_and_game(&LevelName { map: "Killhouse".into(), ..LevelName::default() }), "Killhouse");
    }

    fn strings(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn level_names_come_from_the_title_not_the_file() {
        let s = strings(&[("MSN_NAME_RM01", "M01 Steel Wind")]);
        assert_eq!(level_name("RM01_ASL", "RS01 The Met", &s, None), LevelName { map: "The Met".into(), game: "Rogue Spear".into(), op: "M01 Steel Wind".into() });
        assert_eq!(level_name("CR01_THT", "CO01 Jungle", &s, None).game, "Covert Ops Essentials");
        assert_eq!(level_name("MP05_THT", "RSMP05 Chalet", &s, None).game, "Rogue Spear");
        assert_eq!(sub_line(&LevelName { map: "Mansion".into(), game: "Rainbow Six".into(), op: String::new() }), "Rainbow Six");
    }

    #[test]
    fn a_black_ops_level_names_its_game_by_the_code_alone() {
        let s = strings(&[]);
        let l = level_name("BO_Arena_MUL", "BO Arena War", &s, None);
        assert_eq!((l.map.as_str(), l.game.as_str()), ("Arena War", "Black Ops"));
        assert_eq!(sub_line(&l), "Black Ops");
        // Only the code: the title whole; a code of letters after it is no code
        let b = level_name("BO_X_MUL", "BOX Arena", &s, None);
        assert_eq!((b.map.as_str(), b.game.as_str()), ("BOX Arena", ""));
    }

    #[test]
    fn the_operation_falls_back_to_the_briefings_first_key_and_parts_left_empty_are_left_out() {
        let s = strings(&[("BRF_CR01", "Op Jungle")]);
        let n = level_name("CR01_THT", "CO01 Jungle", &s, Some("BRF_CR01"));
        assert_eq!(n.op, "Op Jungle");
        assert_eq!(sub_line(&n), "Covert Ops Essentials \u{b7} Op Jungle");
        // A code whose rest is not digits names no game, and the title is kept whole
        let t = level_name("M00_TRN", "Training Range", &s, None);
        assert_eq!((t.map.as_str(), t.game.as_str(), t.op.as_str()), ("Training Range", "", ""));
        assert_eq!(sub_line(&t), "");
    }

    #[test]
    fn a_code_is_cut_from_the_map_for_training_any_case_and_leading_spaces_and_only_a_code_is() {
        let s = strings(&[]);
        let t = level_name("M00_TRN", "M00 Training Range", &s, None);
        assert_eq!((t.map.as_str(), t.game.as_str()), ("Training Range", ""), "the training code names no game but is a code");
        let l = level_name("RM01_ASL", "rs01 the met", &s, None);
        assert_eq!((l.map.as_str(), l.game.as_str()), ("the met", "Rogue Spear"));
        let x = level_name("MP05_THT", "RSMPX1 Chalet", &s, None);
        assert_eq!((x.map.as_str(), x.game.as_str()), ("RSMPX1 Chalet", ""), "not a code: the title whole");
        let e = level_name("RM01_ASL", "", &s, None);
        assert_eq!((e.map.as_str(), e.game.as_str()), ("", ""));
        let sp = level_name("RM01_ASL", "  RS01 The Met", &s, None);
        assert_eq!((sp.map.as_str(), sp.game.as_str()), ("The Met", "Rogue Spear"));
    }

    #[cfg(feature = "launcher")]
    #[test]
    fn take_down_training_names_come_from_the_mods_string_table() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("data/text/interface/english")).unwrap();
        std::fs::write(root.join("data/text/interface/english/r6_string_table.txt"), "MSN_NAME_RM01 \"base\"\nMSN_NAME_TT01 \"data's\"\n").unwrap();
        let td = root.join("mods/Take Down/text/interface/english");
        std::fs::create_dir_all(&td).unwrap();
        std::fs::write(td.join("r6_string_table.txt"), "MSN_NAME_TT01 \"Obstacle Course\"\n").unwrap();
        let l = super::super::app::Launcher::new(root.join("no-such-rr"), None, root);
        assert_eq!(l.strings().get("MSN_NAME_TT01").map(String::as_str), Some("Obstacle Course"));
        assert_eq!(l.strings().get("MSN_NAME_RM01").map(String::as_str), Some("base"));
    }
}
