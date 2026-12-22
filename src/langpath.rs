//! Files kept in a folder per language (`text/kit/english/pw_m4.txt`, `sound/english/tm_hold.wav`):
//! asked for by their english path, they are looked for in the folder of the language in use
//! first, then in the english one. The folder of each language is the install's own list
//! (`text/languages.dir`, one quoted name a line, the language's number the line it is on); an
//! install with no list has the five names Black Ops's language tool offers.

use std::path::PathBuf;
use std::sync::Arc;

/// The folder every language falls back to
pub const BASE: &str = "english";

/// The folder names a `languages.dir` lists, lower-case, in order: its quoted lines (a leading
/// count and the `//` comments are not names)
pub fn parse_languages(text: &str) -> Vec<String> {
    text.lines().map(str::trim_start).filter(|l| l.starts_with('"'))
        .filter_map(|l| l.split('"').nth(1)).map(|n| crate::gamedata::fold(n.trim())).filter(|n| !n.is_empty()).collect()
}

/// The language folders of the install in use, by language number; read again when its files
/// change
pub fn names() -> Arc<Vec<String>> {
    static NAMES: crate::gamedata::ByChanges<Vec<String>> = crate::gamedata::ByChanges::new();
    NAMES.get(|| names_with(|path| crate::gamedata::read(path).ok()))
}

// The names a `languages.dir` as `read` gives it lists, or Black Ops's five when it is missing or
// lists none
fn names_with(read: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<String> {
    let listed = read("data/text/languages.dir").map(|b| parse_languages(&String::from_utf8_lossy(&b))).unwrap_or_default();
    if listed.is_empty() { crate::gamedata::LANGUAGE_NAMES.iter().map(|n| n.to_string()).collect() } else { listed }
}

/// `rel` with its `english` folder (any case, either slash) named for `language` (a number in
/// `names`); None for English, or when `rel` has no english folder
pub fn localized_for(language: usize, rel: &str) -> Option<String> {
    localized_in(&names(), language, rel)
}

fn localized_in(names: &[String], language: usize, rel: &str) -> Option<String> {
    let name = names.get(language).filter(|n| language > 0 && **n != BASE)?;
    let mut found = false;
    let parts: Vec<&str> = rel.split(['/', '\\']).map(|p| {
        if !found && crate::gamedata::same_name(p, BASE) {
            found = true;
            name.as_str()
        } else {
            p
        }
    }).collect();
    found.then(|| parts.join("/"))
}

/// The file at `rel` for `language`: its language folder's if `find` has the file there, else the
/// english path's
pub fn find_for(language: usize, rel: &str, find: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    find_in(&names(), language, rel, find)
}

fn find_in(names: &[String], language: usize, rel: &str, find: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    localized_in(names, language, rel).and_then(|r| find(&r)).or_else(|| find(rel))
}

/// `find_for` the language in use
pub fn find_with(rel: &str, find: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    find_for(crate::gamedata::language(), rel, find)
}

/// The language in use's folder name (`english`, `french`, ...)
pub fn folder() -> String {
    names().get(crate::gamedata::language()).cloned().unwrap_or_else(|| BASE.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_english_folder_becomes_the_languages() {
        assert_eq!(localized_for(1, "text/kit/english/pw_m4.txt").as_deref(), Some("text/kit/french/pw_m4.txt"));
        assert_eq!(localized_for(2, "English/tm_hold.wav").as_deref(), Some("german/tm_hold.wav"));
        assert_eq!(localized_for(1, "ENGLISH\\tm_hold.wav").as_deref(), Some("french/tm_hold.wav"));
        assert_eq!(localized_for(0, "text/kit/english/a.txt"), None);
        assert_eq!(localized_for(1, "text/kit/a.txt"), None);
        assert_eq!(localized_for(99, "english/a.txt"), None);
    }

    #[test]
    fn the_installs_own_language_list_names_the_folders() {
        let text = "// Dictates folder names\n\n3\t\t//Number\n\"English\"\t// English\n  \"Polish\"\t// Polish\n\"Fran\u{c7}ais\"\n";
        let names = parse_languages(text);
        assert_eq!(names, ["english", "polish", "fran\u{e7}ais"]);
        assert_eq!(localized_in(&names, 1, "text/kit/English/a.txt").as_deref(), Some("text/kit/polish/a.txt"));
        assert_eq!(localized_in(&names, 2, "sound/english/a.wav").as_deref(), Some("sound/fran\u{e7}ais/a.wav"));
        // Six lines of Black Ops's list, the sixth the UK's english: no folder of its own
        let six = parse_languages("6\n\"English\"\n\"French\"\n\"German\"\n\"Spanish\"\n\"Italian\"\n\"English\"\n");
        assert_eq!(six.len(), 6);
        assert_eq!(localized_in(&six, 5, "english/a.wav"), None);
        assert_eq!(localized_in(&six, 1, "english/a.wav").as_deref(), Some("french/a.wav"));
    }

    #[test]
    fn a_second_language_folder_of_an_install_is_read_first_then_english() {
        let dir = std::env::temp_dir().join(format!("rr-langpath-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in [("data/text/languages.dir", "2\n\"English\"\n\"Polish\"\n"), ("data/text/kit/english/a.txt", "en"),
            ("data/text/kit/english/b.txt", "en"), ("data/text/kit/polish/a.txt", "pl"), ("data/map/x.map", ""), ("data/texture/x.rsb", "")] {
            let at = dir.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
        let names = parse_languages(&std::fs::read_to_string(dir.join("data/text/languages.dir")).unwrap());
        let root = dir.join("data");
        let read = |rel: &str| find_in(&names, 1, rel, |r| crate::util::find_path(&root, r).filter(|p| p.is_file())).map(|p| std::fs::read_to_string(p).unwrap());
        let got = (names[1].clone(), read("text/kit/english/a.txt"), read("text/kit/english/b.txt"), read("text/kit/english/none.txt"));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got, ("polish".to_string(), Some("pl".to_string()), Some("en".to_string()), None));
    }

    #[test]
    fn the_language_list_is_read_through_the_data_view_or_defaults_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let roots = [dir.path().join("data")];
        let read = |path: &str| crate::gamedata::read_every_from(&roots, path).into_iter().next();
        assert_eq!(names_with(read), crate::gamedata::LANGUAGE_NAMES.iter().map(|n| n.to_string()).collect::<Vec<_>>(), "no file: Black Ops's five names");
        std::fs::create_dir_all(dir.path().join("data/Text")).unwrap();
        std::fs::write(dir.path().join("data/Text/LANGUAGES.DIR"), "2\n\"English\"\n\"Polish\"\n").unwrap();
        assert_eq!(names_with(read), ["english", "polish"], "the file's names, found whatever its case");
        std::fs::write(dir.path().join("data/Text/LANGUAGES.DIR"), "// nothing listed\n").unwrap();
        assert_eq!(names_with(read).len(), 5, "a file that lists none is as missing");
    }

    #[test]
    fn a_french_layer_with_the_file_uses_it_else_english() {
        let dir = std::env::temp_dir().join(format!("rr-langpath-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["english", "french"] {
            std::fs::create_dir_all(dir.join("text/kit").join(d)).unwrap();
        }
        std::fs::write(dir.join("text/kit/english/a.txt"), "en").unwrap();
        std::fs::write(dir.join("text/kit/english/b.txt"), "en").unwrap();
        std::fs::write(dir.join("text/kit/french/a.txt"), "fr").unwrap();
        let find = |rel: &str| crate::util::find_path(&dir, rel).filter(|p| p.is_file());
        assert_eq!(find_for(1, "text/kit/english/a.txt", find), Some(dir.join("text/kit/french/a.txt")));
        assert_eq!(find_for(1, "text/kit/english/b.txt", find), Some(dir.join("text/kit/english/b.txt")));
        assert_eq!(find_for(0, "text/kit/english/a.txt", find), Some(dir.join("text/kit/english/a.txt")));
        assert_eq!(find_for(1, "text/kit/english/none.txt", find), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
