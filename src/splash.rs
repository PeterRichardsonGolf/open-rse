//! A mission's splash list (`.spl`): three quoted lines naming the loading picture, the picture of
//! the debrief of a failed mission and the one of a won mission. The list is the mission file's base
//! name with `.spl` (a campaign mission's is the one `mission.lst` names), looked up through the
//! data search path in `text/splash`.
//!
//! - No file of the name: the list of `test.spl` stands in for it.
//! - The debrief, when the mission's own list is not found, reads `DefaultSplash.spl`.
//! - The debrief's picture is line 2 for a failure, line 3 for a win, and it is loaded only for a
//!   win: a failed or aborted mission's debrief shows none. A name left empty is `R6BO_DbFail.bmp`
//!   or `R6BO_DbWin.bmp`.
//! - The loading screen's picture is line 1; with none it is `r6bo_loading.bmp`.
//!
//! Those fallback names are each game's own: the ones its program names (`exe_tables`), else its
//! `GameSpec`'s (`gamespec::SplashDefaults`, Black Ops's). A game with none shows no picture for an
//! empty name.

use crate::datapath::DataPath;
use crate::gamespec::SplashDefaults;
use std::borrow::Cow;
use std::path::Path;

pub const FOLDER: &str = "text/splash";
pub const TEST_LIST: &str = "test.spl";
pub const DEFAULT_LIST: &str = "DefaultSplash.spl";

/// The fallback pictures of the game whose files `dp` reads: those its program names, else its
/// `GameSpec`'s, none for a game that is neither
pub fn defaults_of(dp: &DataPath) -> SplashDefaults {
    defaults_from(dp, &crate::exe_tables::for_root(&dp.root))
}

/// `defaults_of` with the program's tables given
pub fn defaults_from(dp: &DataPath, exe: &crate::exe_tables::ExeTables) -> SplashDefaults {
    let spec = crate::gamespec::detect(&dp.root).map_or(NONE, |g| g.splash.clone());
    let (loading, fail, win) = exe.splash_pictures();
    let pick = |own: Option<&str>, spec: Option<Cow<'static, str>>| own.map(|s| Cow::Owned(s.to_string())).or(spec);
    SplashDefaults { loading: pick(loading, spec.loading), debrief_fail: pick(fail, spec.debrief_fail), debrief_win: pick(win, spec.debrief_win) }
}

/// The names of the lists that stand in for a mission's own: the program's (`test`, `default`),
/// else the engine's `TEST_LIST` and `DEFAULT_LIST`
fn stand_ins(dp: &DataPath) -> (String, String) {
    let exe = crate::exe_tables::for_root(&dp.root);
    (exe.test_list.clone().unwrap_or_else(|| TEST_LIST.to_string()), exe.default_list.clone().unwrap_or_else(|| DEFAULT_LIST.to_string()))
}

const NONE: SplashDefaults = SplashDefaults { loading: None, debrief_fail: None, debrief_win: None };

/// The three names of a list, as written (with their `.bmp`); empty when the list has none there
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Splash {
    pub loading: String,
    pub fail: String,
    pub win: String,
}

impl Splash {
    /// The quoted lines of a list's text, in order
    pub fn parse(text: &str) -> Splash {
        let mut q = text.lines().filter(|l| l.trim_start().starts_with('"')).map(|l| l.split('"').nth(1).unwrap_or("").to_string());
        Splash { loading: q.next().unwrap_or_default(), fail: q.next().unwrap_or_default(), win: q.next().unwrap_or_default() }
    }

    /// The loading screen's picture, as a bitmap name without its extension; an empty name is the
    /// game's fallback (`defaults`), none when it has none
    pub fn loading_picture(&self, defaults: &SplashDefaults) -> Option<String> {
        Some(stem(if self.loading.is_empty() { defaults.loading.as_deref()? } else { &self.loading }))
    }

    /// The debrief's picture, as a bitmap name without its extension: only for a win
    pub fn debrief_picture(&self, won: bool, defaults: &SplashDefaults) -> Option<String> {
        if !won {
            return None;
        }
        Some(stem(if self.win.is_empty() { defaults.debrief_win.as_deref()? } else { &self.win }))
    }
}

fn stem(name: &str) -> String {
    Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string())
}

fn read(dp: &DataPath, name: &str) -> Option<String> {
    let path = dp.find(&format!("{FOLDER}/{name}"))?;
    std::fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The name of a mission's list: a campaign mission's own (`mission.lst`'s 4th line of its record),
/// else its file's base name with `.spl`
pub fn list_name(dp: &DataPath, mission: &str) -> String {
    let base = Path::new(mission).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| mission.to_string());
    dp.find("mission/mission.lst").and_then(|p| std::fs::read(p).ok())
        .and_then(|b| campaign_list(&String::from_utf8_lossy(&b), &base))
        .unwrap_or_else(|| format!("{base}.spl"))
}

/// The list named by the `mission.lst` record of the mission `base` (its file, then its briefing,
/// intel and list, each on a line of its own)
pub fn campaign_list(lst: &str, base: &str) -> Option<String> {
    let quoted: Vec<String> = lst.lines().map(|l| l.split("//").next().unwrap_or("").trim())
        .filter(|l| l.starts_with('"') && l.ends_with('"') && l.matches('"').count() == 2)
        .map(|l| l.trim_matches('"').to_string()).collect();
    let at = quoted.iter().position(|q| {
        let p = Path::new(q);
        p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mis") || e.eq_ignore_ascii_case("pln"))
            && p.file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(base))
    })?;
    quoted.get(at + 3).filter(|n| n.to_ascii_lowercase().ends_with(".spl")).cloned()
}

/// The list the builder makes for a mission: its own file's, else `test.spl`'s
pub fn for_mission(dp: &DataPath, mission: &str) -> Splash {
    read(dp, &list_name(dp, mission)).or_else(|| read(dp, &stand_ins(dp).0)).map(|t| Splash::parse(&t)).unwrap_or_default()
}

/// The list the debrief reads: the mission's own, else `DefaultSplash.spl`
pub fn for_debrief(dp: &DataPath, mission: &str) -> Splash {
    read(dp, &list_name(dp, mission)).or_else(|| read(dp, &stand_ins(dp).1)).map(|t| Splash::parse(&t)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn black_ops() -> SplashDefaults {
        SplashDefaults { loading: Some("r6bo_loading.bmp".into()), debrief_fail: Some("R6BO_DbFail.bmp".into()), debrief_win: Some("R6BO_DbWin.bmp".into()) }
    }
    const LIST: &str = "// loading\n\"R6BO_Loading.bmp\"\n// fail\n\"R6BO_DbFail.bmp\"\n\"RM14_DbWin.bmp\"\n";

    #[test]
    fn a_list_has_its_three_quoted_lines() {
        let s = Splash::parse(LIST);
        assert_eq!((s.loading.as_str(), s.fail.as_str(), s.win.as_str()), ("R6BO_Loading.bmp", "R6BO_DbFail.bmp", "RM14_DbWin.bmp"));
        assert_eq!(s.loading_picture(&black_ops()).as_deref(), Some("R6BO_Loading"));
    }

    #[test]
    fn only_a_win_has_a_debrief_picture_and_an_empty_name_has_the_default() {
        let s = Splash::parse(LIST);
        assert_eq!(s.debrief_picture(true, &black_ops()).as_deref(), Some("RM14_DbWin"));
        assert_eq!(s.debrief_picture(false, &black_ops()), None);
        let empty = Splash::default();
        assert_eq!(empty.debrief_picture(true, &black_ops()).as_deref(), Some("R6BO_DbWin"));
        assert_eq!(empty.loading_picture(&black_ops()).as_deref(), Some("r6bo_loading"));
    }

    #[test]
    fn a_game_with_no_fallback_shows_no_picture_for_an_empty_name() {
        use crate::gamespec::{spec_of, GameId};
        let retail = spec_of(GameId::RogueSpear).splash.clone();
        assert_eq!((Splash::default().loading_picture(&retail), Splash::default().debrief_picture(true, &retail)), (None, None));
        assert_eq!(Splash::parse(LIST).debrief_picture(true, &retail).as_deref(), Some("RM14_DbWin"), "a name the list gives is used");
    }

    #[test]
    fn a_black_ops_install_has_black_ops_fallbacks_and_a_retail_one_has_none() {
        let tree = |files: &[&str]| {
            let dir = tempfile::tempdir().unwrap();
            for f in files {
                let p = dir.path().join(f);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, "").unwrap();
            }
            dir
        };
        let retail = tree(&["data/map/a.rsb", "data/texture/a.rsb"]);
        let bo = tree(&["data/map/a.rsb", "data/texture/a.rsb", "mods/Black Ops/ModsContents.txt"]);
        assert_eq!(defaults_of(&DataPath::plain(retail.path())), NONE);
        assert_eq!(defaults_of(&DataPath::plain(bo.path())), black_ops());
    }

    #[test]
    fn a_retail_game_has_the_pictures_its_program_names() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("data/map")).unwrap();
        std::fs::create_dir_all(dir.path().join("data/texture")).unwrap();
        std::fs::write(dir.path().join("data/map/a.rsb"), "").unwrap();
        std::fs::write(dir.path().join("data/texture/a.rsb"), "").unwrap();
        let exe = crate::exe_tables::ExeTables::parse("[splash]\nloading = \"rmxx_loading.bmp\"\nwin = \"RMxx_DbWin.bmp\"\n").unwrap();
        let got = defaults_from(&DataPath::plain(dir.path()), &exe);
        assert_eq!((got.loading.as_deref(), got.debrief_fail.as_deref(), got.debrief_win.as_deref()), (Some("rmxx_loading.bmp"), None, Some("RMxx_DbWin.bmp")));
        assert_eq!(Splash::default().debrief_picture(true, &got).as_deref(), Some("RMxx_DbWin"));
        // Black Ops: the program's pictures first, its own entry for what the file lacks
        let bo = tempfile::tempdir().unwrap();
        for f in ["data/map/a.rsb", "data/texture/a.rsb", "mods/Black Ops/ModsContents.txt"] {
            let p = bo.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        let got = defaults_from(&DataPath::plain(bo.path()), &exe);
        assert_eq!((got.loading.as_deref(), got.debrief_fail.as_deref()), (Some("rmxx_loading.bmp"), Some("R6BO_DbFail.bmp")));
    }

    #[test]
    fn a_campaign_mission_names_its_list_on_the_fourth_line_of_its_record() {
        let lst = "// h\n2\n\n1\n\"uok01.mis\"\n\"uok01.brf\"\n\"uok01.int\"\n\"UOk01.spl\"\n\"k1.kit\"\t\"k2.kit\"\n\"b.mis\"\n\"b.brf\"\n\"b.int\"\n\"B.spl\"\n";
        assert_eq!(campaign_list(lst, "UOK01").as_deref(), Some("UOk01.spl"));
        assert_eq!(campaign_list(lst, "b").as_deref(), Some("B.spl"));
        assert_eq!(campaign_list(lst, "rm15_tht"), None);
    }

    #[test]
    fn the_lookup_goes_by_the_mission_files_base_name_and_falls_back() {
        let dir = std::env::temp_dir().join(format!("rr-splash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("data/text/splash");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Rm15_THT.spl"), "\"R6BO_Loading.bmp\"\n\"A_fail.bmp\"\n\"A_win.bmp\"\n").unwrap();
        std::fs::write(folder.join("test.spl"), "\"T_load.bmp\"\n\"T_fail.bmp\"\n\"T_win.bmp\"\n").unwrap();
        std::fs::write(folder.join("DefaultSplash.spl"), "\"D_load.bmp\"\n\"D_fail.bmp\"\n\"D_win.bmp\"\n").unwrap();
        let dp = DataPath::plain(&dir);
        // The mission file's name, not the level's: the file's list, in any case
        assert_eq!(for_mission(&dp, "rm15_tht").win, "A_win.bmp");
        assert_eq!(for_debrief(&dp, "RM15_THT").win, "A_win.bmp");
        // No list of that name: the builder's is test.spl, the debrief's DefaultSplash.spl
        assert_eq!(for_mission(&dp, "zz99_lwf").loading, "T_load.bmp");
        assert_eq!(for_debrief(&dp, "zz99_lwf").win, "D_win.bmp");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
