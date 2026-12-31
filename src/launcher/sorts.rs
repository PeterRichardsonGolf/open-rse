//! The order the player last picked for each of the launcher's lists (operators, weapons, uniforms, missions), kept in
//! `launcher-sorts.txt` beside the launcher's options while the option `keep_sort` is on. One `list=word` a line; a missing
//! file, line or word leaves that list in its first order.

use std::path::{Path, PathBuf};

use super::gear_model::GearSort;
use super::app::mission_page::Sort;
use super::roster_model::OpsSort;
use crate::shell::roster_page::STATS;

/// The lists' orders
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sorts {
    pub operators: OpsSort,
    pub weapons: GearSort,
    pub uniforms: GearSort,
    pub missions: Sort,
}

const GEAR: [(&str, GearSort); 4] = [("list", GearSort::ListOrder), ("magazine", GearSort::Magazine), ("rate", GearSort::Rate), ("name", GearSort::Name)];
const MISSIONS: [(&str, Sort); 3] = [("game", Sort::Game), ("name", Sort::Name), ("medals", Sort::Medal)];

fn word_of<T: PartialEq>(all: &[(&'static str, T)], s: T) -> &'static str {
    all.iter().find(|(_, t)| *t == s).map_or("", |(w, _)| w)
}

fn sort_of<T: Copy>(all: &[(&'static str, T)], word: &str) -> Option<T> {
    all.iter().find(|(w, _)| *w == word).map(|(_, t)| *t)
}

fn operators_word(s: OpsSort) -> &'static str {
    match s {
        OpsSort::Order => "roster",
        OpsSort::Rating => "rating",
        OpsSort::Stat(k) => STATS.get(k).map_or("roster", |(key, _)| key),
    }
}

/// The file the orders are kept in: beside the launcher's options
pub fn path() -> Option<PathBuf> {
    super::options::path().and_then(|p| p.parent().map(|d| d.join("launcher-sorts.txt")))
}

pub fn load(file: &Path) -> Sorts {
    let mut out = Sorts::default();
    let Ok(text) = std::fs::read_to_string(file) else { return out };
    for (list, word) in text.lines().filter_map(|l| l.split_once('=')) {
        let word = word.trim();
        match list.trim() {
            "operators" => out.operators = OpsSort::all().into_iter().find(|s| operators_word(*s) == word).unwrap_or_default(),
            "weapons" => out.weapons = sort_of(&GEAR, word).unwrap_or_default(),
            // A uniform has no magazine or rate to go by
            "uniforms" => out.uniforms = sort_of(&GEAR, word).filter(|s| *s == GearSort::Name).unwrap_or_default(),
            "missions" => out.missions = sort_of(&MISSIONS, word).unwrap_or_default(),
            _ => {}
        }
    }
    out
}

/// Writes the orders to `file`, making its folder when needed; the lines of lists this launcher does not know stay, and a
/// file that cannot be read is left as it is (`keep_file::save`)
pub fn save(file: &Path, s: &Sorts) -> std::io::Result<()> {
    let text = format!("operators={}\nweapons={}\nuniforms={}\nmissions={}\n", operators_word(s.operators), word_of(&GEAR, s.weapons), word_of(&GEAR, s.uniforms), word_of(&MISSIONS, s.missions));
    let known = |line: &str| line.split_once('=').is_some_and(|(list, _)| ["operators", "weapons", "uniforms", "missions"].contains(&list.trim()));
    super::keep_file::save(file, |old| text + &super::keep_file::others(old, known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_order_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub").join("launcher-sorts.txt");
        assert_eq!(load(&file), Sorts::default());
        for operators in OpsSort::all() {
            for (_, weapons) in GEAR {
                for (_, missions) in MISSIONS {
                    let s = Sorts { operators, weapons, uniforms: GearSort::Name, missions };
                    save(&file, &s).unwrap();
                    assert_eq!(load(&file), s);
                }
            }
        }
    }

    #[test]
    fn a_save_keeps_the_lines_it_does_not_know_and_never_replaces_a_file_it_cannot_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.txt");
        std::fs::write(&file, "maps=name\nweapons=rate\n").unwrap();
        save(&file, &Sorts::default()).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("maps=name\n") && text.contains("weapons=list\n") && !text.contains("weapons=rate"), "{text}");
        std::fs::write(&file, b"\xff\xfe").unwrap();
        assert!(save(&file, &Sorts::default()).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"\xff\xfe");
    }

    #[test]
    fn a_word_a_list_cannot_take_leaves_its_first_order() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.txt");
        std::fs::write(&file, "operators=luck\nweapons=name\nuniforms=magazine\nnonsense\nmissions=\n").unwrap();
        assert_eq!(load(&file), Sorts { weapons: GearSort::Name, ..Sorts::default() });
    }
}
