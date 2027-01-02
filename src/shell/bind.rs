//! The shell's code knows the options and campaign controls by the numbers Black Ops's menus file
//! gives them. Another game's file numbers the same controls differently, so its controls are
//! found by their text keys and given those numbers as the file is taken in.

use std::collections::{BTreeMap, BTreeSet};

use super::layout::{Kind, Menus, Screen, Widget};

/// Added to the number of a control that stands where the shell looks for another one; below the
/// numbers of the controls the engine adds
const ASIDE: i64 = 500;

/// The options controls the shell's code knows by number: page, text key, Black Ops's number. A
/// dropdown has no text of its own: its key is the label's on its row
#[rustfmt::skip]
const OPTIONS: [(&str, &str, i64); 51] = [
    ("game", "OMW_AUTO_TARGETING", 0), ("game", "OMW_BLOOD", 1), ("game", "OMW_MOUSE_LOOK", 2),
    ("game", "OMW_INVERT_MOUSE", 3), ("game", "OMW_RECORD_MISSION", 4), ("game", "OMW_UNLIMITED_PRACTICE", 5),
    ("game", "OMW_ALWAYS_RUN", 6), ("game", "OMW_FORCE_FEEDBACK_MOUSE", 7), ("game", "OMW_FORCE_FEEDBACK_JOYSTICK", 8),
    ("game", "OMW_MOUSE_SENSITIVITY_LEFT", 55), ("game", "OMW_PREFERRED_MAP_ZOOM", 93),
    ("game", "OMW_PREFERRED_RATE_OF_FIRE", 94), ("game", "OMW_PREFERRED_ACTION_DISPLAY", 95),
    ("mods", "OMW_DISABLE_DEFAULT_PRIMARY_ITEMS", 13), ("mods", "OMW_DISABLE_DEFAULT_SECONDARY_ITEMS", 14),
    ("mods", "OMW_DISABLE_DEFAULT_SPECIAL_ITEMS", 15), ("mods", "OMW_DISABLE_DEFAULT_UNIFORM_ITEMS", 16),
    ("sound", "OMW_MASTER_SOUND", 17), ("sound", "OMW_AMBIENT_SOUND", 18), ("sound", "OMW_GUNSHOT_SOUND", 19),
    ("sound", "OMW_FOOTSTEP_SOUND", 20), ("sound", "OMW_RADIO_SOUND", 21), ("sound", "OMW_SHELL_SOUND", 22),
    ("sound", "OMW_ACTION_MUSIC", 23), ("sound", "OMW_CD_MUSIC", 24), ("sound", "OMW_MAXIMAL_SOUNDS", 25),
    ("sound", "OMW_MS_LEFT", 57), ("sound", "OMW_AS_LEFT", 59), ("sound", "OMW_GS_LEFT", 61),
    ("sound", "OMW_FS_LEFT", 63), ("sound", "OMW_RS_LEFT", 65), ("sound", "OMW_SS_LEFT", 67),
    ("sound", "OMW_AM_LEFT", 69),
    ("graphics", "OMW_FORCE_SOFTWARE", 26), ("graphics", "OMW_USE_ACTION_GAMMA", 27),
    ("graphics", "OMW_SHOW_TOOLTIPS", 28), ("graphics", "OMW_AG_LEFT", 71),
    ("graphics", "OMW_VIDEO_RESOLUTION", 98), ("graphics", "OMW_DETAIL_LEVEL", 100),
    ("advanced", "OMW_SHOW_FOG", 29), ("advanced", "OMW_SHOW_WEATHERFX", 30), ("advanced", "OMW_SHOW_SKY", 31),
    ("advanced", "OMW_LOD_SKIP", 32), ("advanced", "OMW_MIP_SKIP", 33), ("advanced", "OMW_DYNAMIC_LIGHTING", 34),
    ("advanced", "OMW_CHARACTER_SHADOWS", 35), ("advanced", "OMW_PROJECTED_TEXTURES", 36),
    ("advanced", "OMW_WEAPON_MODELS", 37), ("advanced", "OMW_BH_LEFT", 73),
    ("advanced", "OMW_TEXTURE_FILTERING", 99), ("all", "OMW_REMAP_CONTROLS", 91),
];

/// The campaign buttons' Black Ops numbers
const CAMPAIGN: [(&str, i64); 15] = [
    ("SPM_RESUME_CAMPAIGN", 0), ("SPM_NEW_CAMPAIGN", 1), ("SPM_DELETE_CAMPAIGN", 2), ("SPM_BRANCH_CAMPAIGN", 3),
    ("SPM_PRACTICE_MISSION", 4), ("SPM_VIEW_RESULTS", 5), ("SPM_LONE_WOLF", 6), ("SPM_TERRORIST_HUNT", 7),
    ("SPM_RECRUIT", 8), ("SPM_VETERAN", 9), ("SPM_ELITE", 10), ("SPM_ENTER", 11), ("SPM_CANCEL", 12),
    ("SPM_MAIN_MENU", 13), ("SPM_OPTIONS", 14),
];

/// Black Ops's lists: the games, the campaigns, the missions
const CAMPAIGN_LISTS: [i64; 3] = [16, 17, 18];

/// Gives a file's options and campaign controls the numbers the shell knows them by. A file that
/// numbers them as Black Ops does is left as it is
pub(super) fn fit(menus: &mut Menus) {
    // Rogue Spear's main menu builds a TEST button and hides it each time it is shown. The version
    // number the engine writes is Black Ops's, so a menu with that button gets no version line
    if let Some(s) = menus.screens.get_mut("main_menu") {
        if s.widgets.iter().any(|w| w.text_key.as_deref() == Some("MMW_TEST")) {
            s.widgets.retain(|w| w.text_key.as_deref() != Some("MMW_TEST") && w.colour.as_deref() != Some("RSC_MM_TEXT_VERSION"));
        }
    }
    if let Some(s) = menus.screens.get_mut("options") {
        let moved = renumber(s, |w, all| {
            let key = w.text_key.as_deref().or_else(|| row_name(w, all))?;
            let page = w.page.as_deref()?;
            OPTIONS.iter().find(|o| o.0 == page && o.1 == key).map(|o| o.2)
        }, &OPTIONS.map(|o| o.2));
        for p in &mut s.pages {
            p.tab = p.tab.map(|t| moved.get(&t).copied().unwrap_or(t));
        }
    }
    if let Some(s) = menus.screens.get_mut("campaign") {
        let button = |w: &Widget| {
            let key = w.text_key.as_deref().filter(|_| w.kind.is_button())?;
            CAMPAIGN.iter().find(|c| c.0 == key).map(|c| c.1)
        };
        let other = s.widgets.iter().any(|w| button(w).is_some_and(|n| n != w.id));
        renumber(s, |w, _| button(w), &CAMPAIGN.map(|c| c.1));
        if other {
            fit_lists(s);
        }
    }
}

/// A dropdown's name: the text of the label on its row
fn row_name<'a>(w: &Widget, all: &'a [Widget]) -> Option<&'a str> {
    if w.kind != Kind::Dropdown {
        return None;
    }
    all.iter().find(|l| l.kind == Kind::Label && l.page == w.page && l.y == w.y)?.text_key.as_deref()
}

/// Numbers the controls `known` names as the shell knows them, when the screen numbers any of
/// them otherwise, and puts aside every other control standing on one of the shell's numbers.
/// No two controls are left with one number. Gives the numbers that changed
fn renumber(s: &mut Screen, known: impl Fn(&Widget, &[Widget]) -> Option<i64>, shells: &[i64]) -> BTreeMap<i64, i64> {
    let mut moved = BTreeMap::new();
    let all = s.widgets.clone();
    // labels lend their keys to the dropdowns of their rows
    let named: Vec<Option<i64>> = all.iter().map(|w| known(w, &all).filter(|_| w.kind != Kind::Label)).collect();
    let differs = all.iter().zip(&named).any(|(w, n)| n.is_some_and(|n| n != w.id));
    let mut taken = BTreeSet::new();
    let mut given: Vec<Option<i64>> = vec![None; all.len()];
    // the controls with names first: of two with one name, the first has the shell's number
    for (k, w) in all.iter().enumerate() {
        given[k] = named[k].filter(|&n| w.id >= 0 && taken.insert(n));
    }
    let in_file: BTreeSet<i64> = all.iter().map(|w| w.id).collect();
    for (k, w) in all.iter().enumerate() {
        if w.id < 0 || given[k].is_some() {
            continue;
        }
        let stands = differs && shells.contains(&w.id);
        let want = if stands { w.id.checked_add(ASIDE) } else { Some(w.id) };
        // a number another control has in the file is that one's
        let to = want.filter(|&n| (n == w.id || !in_file.contains(&n)) && taken.insert(n)).unwrap_or_else(|| {
            let free = unused(&taken, &in_file, shells);
            taken.insert(free);
            free
        });
        given[k] = Some(to);
    }
    for (w, to) in s.widgets.iter_mut().zip(given) {
        if let Some(to) = to {
            // of two that had one number, a page's tab follows the first
            moved.entry(w.id).or_insert(to);
            w.id = to;
        }
    }
    moved
}

/// The first number from `ASIDE` on that no control has and the shell does not look for
fn unused(taken: &BTreeSet<i64>, in_file: &BTreeSet<i64>, shells: &[i64]) -> i64 {
    (ASIDE..).find(|n| !taken.contains(n) && !in_file.contains(n) && !shells.contains(n)).unwrap_or(ASIDE)
}

/// A campaign screen without the GAME list's header has no GAME list: the first of its lists is
/// the campaigns', the second the missions'. Any other is never shown and is left out
fn fit_lists(s: &mut Screen) {
    if s.texts.contains_key("mods") {
        return;
    }
    // by their places: a malformed file may give two lists one number
    let mut lists: Vec<(i64, usize)> = s.widgets.iter().enumerate().filter(|(_, w)| w.kind == Kind::List).map(|(k, w)| (w.id, k)).collect();
    lists.sort_unstable();
    let shown: BTreeMap<usize, i64> = lists.iter().map(|l| l.1).zip(CAMPAIGN_LISTS.into_iter().skip(1)).collect();
    let in_file: BTreeSet<i64> = s.widgets.iter().map(|w| w.id).collect();
    let mut taken: BTreeSet<i64> = shown.values().copied().collect();
    for (k, w) in s.widgets.iter_mut().enumerate() {
        match shown.get(&k) {
            Some(&id) => w.id = id,
            // another control on a list's number gives it up
            None if w.kind != Kind::List && taken.contains(&w.id) => w.id = unused(&taken, &in_file, &CAMPAIGN_LISTS),
            None => {}
        }
        taken.insert(w.id);
    }
    let mut k = 0;
    s.widgets.retain(|w| {
        k += 1;
        w.kind != Kind::List || shown.contains_key(&(k - 1))
    });
}

#[cfg(test)]
mod tests {
    use super::super::{Cvar, Shell};
    use super::*;
    use crate::datapath::DataPath;

    /// Every options row the shell binds, with Black Ops's number, its text key, Rogue Spear's number
    /// (none: it has no such row) and the setting the row sets
    #[rustfmt::skip]
    const OPTION_ROWS: [(&str, i64, &str, Option<i64>, &str); 46] = [
        ("game", 55, "OMW_MOUSE_SENSITIVITY_LEFT", Some(45), "sensitivity"),
        ("mods", 13, "OMW_DISABLE_DEFAULT_PRIMARY_ITEMS", None, "disable_default_primary"),
        ("mods", 14, "OMW_DISABLE_DEFAULT_SECONDARY_ITEMS", None, "disable_default_secondary"),
        ("mods", 15, "OMW_DISABLE_DEFAULT_SPECIAL_ITEMS", None, "disable_default_special"),
        ("mods", 16, "OMW_DISABLE_DEFAULT_UNIFORM_ITEMS", None, "disable_default_uniforms"),
        ("game", 1, "OMW_BLOOD", Some(1), "blood"),
        ("sound", 17, "OMW_MASTER_SOUND", Some(7), "master_sound"),
        ("sound", 57, "OMW_MS_LEFT", Some(47), "master_sound_volume"),
        ("sound", 18, "OMW_AMBIENT_SOUND", Some(8), "ambient_sound"),
        ("sound", 59, "OMW_AS_LEFT", Some(49), "ambient_sound_volume"),
        ("sound", 19, "OMW_GUNSHOT_SOUND", Some(9), "gunshot_sound"),
        ("sound", 61, "OMW_GS_LEFT", Some(51), "gunshot_sound_volume"),
        ("sound", 20, "OMW_FOOTSTEP_SOUND", Some(10), "footstep_sound"),
        ("sound", 63, "OMW_FS_LEFT", Some(53), "footstep_sound_volume"),
        ("sound", 21, "OMW_RADIO_SOUND", Some(11), "radio_sound"),
        ("sound", 65, "OMW_RS_LEFT", Some(55), "radio_sound_volume"),
        ("sound", 23, "OMW_ACTION_MUSIC", Some(13), "music"),
        ("sound", 69, "OMW_AM_LEFT", Some(59), "music_volume"),
        ("sound", 22, "OMW_SHELL_SOUND", Some(12), "shell_sound"),
        ("sound", 67, "OMW_SS_LEFT", Some(57), "shell_sound_volume"),
        ("sound", 24, "OMW_CD_MUSIC", Some(14), "menu_music"),
        ("sound", 25, "OMW_MAXIMAL_SOUNDS", Some(15), "max_sounds"),
        ("graphics", 71, "OMW_AG_LEFT", Some(61), "gamma"),
        ("advanced", 31, "OMW_SHOW_SKY", Some(21), "r_sky"),
        ("advanced", 29, "OMW_SHOW_FOG", Some(19), "r_fog"),
        ("advanced", 34, "OMW_DYNAMIC_LIGHTING", Some(24), "r_dynamiclighting"),
        ("advanced", 35, "OMW_CHARACTER_SHADOWS", Some(25), "character_shadows"),
        ("graphics", 28, "OMW_SHOW_TOOLTIPS", Some(18), "show_tooltips"),
        ("advanced", 73, "OMW_BH_LEFT", Some(63), "bullet_holes"),
        ("graphics", 100, "OMW_DETAIL_LEVEL", Some(85), "detail_level"),
        ("game", 94, "OMW_PREFERRED_RATE_OF_FIRE", None, "rate_of_fire"),
        ("game", 6, "OMW_ALWAYS_RUN", Some(6), "always_run"),
        ("game", 0, "OMW_AUTO_TARGETING", Some(0), "auto_targeting"),
        ("graphics", 27, "OMW_USE_ACTION_GAMMA", Some(17), "use_action_gamma"),
        ("advanced", 36, "OMW_PROJECTED_TEXTURES", Some(26), "projected_textures"),
        ("advanced", 30, "OMW_SHOW_WEATHERFX", Some(20), "show_weatherfx"),
        ("advanced", 33, "OMW_MIP_SKIP", Some(23), "mip_skip"),
        ("advanced", 99, "OMW_TEXTURE_FILTERING", Some(84), "texture_filtering"),
        ("advanced", 32, "OMW_LOD_SKIP", Some(22), "lod_skip"),
        ("advanced", 37, "OMW_WEAPON_MODELS", Some(27), "retain_gun_models"),
        ("graphics", 98, "OMW_VIDEO_RESOLUTION", Some(83), "video_resolution"),
        ("game", 2, "OMW_MOUSE_LOOK", Some(2), "mouse_look"),
        ("game", 3, "OMW_INVERT_MOUSE", Some(3), "invert_mouse"),
        ("game", 5, "OMW_UNLIMITED_PRACTICE", Some(5), "unlimited_practice"),
        ("game", 93, "OMW_PREFERRED_MAP_ZOOM", None, "map_zoom"),
        ("game", 95, "OMW_PREFERRED_ACTION_DISPLAY", None, "action_display"),
    ];

    /// The campaign buttons: Black Ops's number, the text key, Rogue Spear's number
    #[rustfmt::skip]
    const CAMPAIGN_BUTTONS: [(i64, &str, i64); 15] = [
        (0, "SPM_RESUME_CAMPAIGN", 0), (1, "SPM_NEW_CAMPAIGN", 1), (2, "SPM_DELETE_CAMPAIGN", 2),
        (3, "SPM_BRANCH_CAMPAIGN", 4), (4, "SPM_PRACTICE_MISSION", 3), (5, "SPM_VIEW_RESULTS", 7),
        (6, "SPM_LONE_WOLF", 5), (7, "SPM_TERRORIST_HUNT", 6), (8, "SPM_RECRUIT", 8), (9, "SPM_VETERAN", 9),
        (10, "SPM_ELITE", 10), (11, "SPM_ENTER", 11), (12, "SPM_CANCEL", 12), (13, "SPM_MAIN_MENU", 13),
        (14, "SPM_OPTIONS", 14),
    ];

    fn widget(screen: &str, kind: &str, id: i64, key: &str, page: &str, y: i64) -> String {
        let key = if key.is_empty() { String::new() } else { format!("text_key = \"{key}\"\n") };
        let page = if page.is_empty() { String::new() } else { format!("page = \"{page}\"\n") };
        format!("[[screens.{screen}.widgets]]\nkind = \"{kind}\"\nid = {id}\nx = 181\ny = {y}\nw = 13\nh = 13\n{key}{page}\n")
    }

    /// A file with every row of `OPTION_ROWS` the game has; a dropdown's name is the label on its row
    fn options(rogue_spear: bool) -> String {
        let (tabs, remap) = if rogue_spear { ([73, 74, 75, 76], 80) } else { ([83, 85, 86, 87], 91) };
        let pages = [("game", "OMW_GAME"), ("sound", "OMW_SOUND"), ("graphics", "OMW_GRAPHICS"), ("advanced", "OMW_ADVANCED")];
        let list: Vec<String> = pages.iter().zip(tabs).enumerate().map(|(n, ((p, t), tab))| format!("{{ number = {n}, name = \"{p}\", title_key = \"{t}\", tab = {tab} }}")).collect();
        let mut t = format!("[screens.options]\noverlay = true\npages = [{}]\n", list.join(", "));
        for ((_, key), tab) in pages.iter().zip(tabs) {
            t += &widget("options", "button", tab, key, "all", 83);
        }
        t += &widget("options", "button", remap, "OMW_REMAP_CONTROLS", "all", 307);
        for (k, (page, bo, key, rs, _)) in OPTION_ROWS.iter().enumerate() {
            let Some(id) = (if rogue_spear { *rs } else { Some(*bo) }) else { continue };
            let y = 500 + 20 * k as i64;
            if (*bo >= 93) && (*bo <= 100) {
                t += &widget("options", "label", -1, key, page, y);
                t += &widget("options", "dropdown", id, "", page, y);
            } else {
                t += &widget("options", "button", id, key, page, y);
            }
        }
        t
    }

    fn campaign(rogue_spear: bool) -> String {
        let mods = if rogue_spear { "" } else { "mods = \"SPM_MODS\", " };
        let mut t = format!("[screens.campaign]\ntexts = {{ {mods}campaign = \"SPM_CAMPAIGN\" }}\n");
        for (bo, key, rs) in CAMPAIGN_BUTTONS {
            t += &widget("campaign", "text_button", if rogue_spear { rs } else { bo }, key, "", 30);
        }
        for (id, y) in if rogue_spear { [(16, 84), (17, 201), (18, 160)] } else { [(16, 84), (17, 86), (18, 202)] } {
            t += &widget("campaign", "list", id, "", "", y);
        }
        t
    }

    fn shell(text: &str) -> Shell {
        let mut s = Shell::new(Menus::parse(text).unwrap(), DataPath::plain(&std::env::temp_dir().join("rr-shell-test-no-data")));
        for row in OPTION_ROWS {
            s.cvars.insert(row.4.to_string(), Cvar::Bool(false));
        }
        s
    }

    /// The options window's rows as they stand: each one's number, page and setting
    fn bound(s: &mut Shell, key: &str, page: &str) -> Option<(i64, Option<String>)> {
        s.open_options();
        let ws = s.options_widgets.clone();
        let named = |w: &&super::super::Widget| w.page.as_deref() == Some(page) && w.text_key.as_deref() == Some(key);
        let mut w = ws.iter().find(named)?;
        if w.kind == super::super::Kind::Label {
            w = ws.iter().find(|d| d.kind == super::super::Kind::Dropdown && d.page == w.page && d.y == w.y)?;
        }
        Some((w.id, s.cvar_of(w)))
    }

    #[test]
    fn black_ops_controls_keep_their_numbers_and_settings() {
        let text = options(false) + &campaign(false);
        let mut fitted = Menus::parse(&text).unwrap();
        fit(&mut fitted);
        assert!(fitted == Menus::parse(&text).unwrap(), "Black Ops's file is taken as it is");
        let mut s = shell(&text);
        // PREFERRED ACTION DISPLAY is on the HUD page (`pages::trim_game_page`)
        for (page, id, key, _, cvar) in OPTION_ROWS.into_iter().filter(|r| r.4 != "action_display") {
            assert_eq!(bound(&mut s, key, page), Some((id, Some(cvar.to_string()))), "{key}");
        }
    }

    #[test]
    fn rogue_spears_rows_set_the_settings_of_their_names() {
        let mut s = shell(&options(true));
        for (page, id, key, rs, cvar) in OPTION_ROWS {
            let want = rs.map(|_| (id, Some(cvar.to_string())));
            assert_eq!(bound(&mut s, key, page), want, "{key}");
        }
        // the tabs still turn the pages
        let tabs: Vec<i64> = s.menus.screen("options").unwrap().pages.iter().filter_map(|p| p.tab).collect();
        for (tab, key) in tabs.iter().zip(["OMW_GAME", "OMW_SOUND", "OMW_GRAPHICS", "OMW_ADVANCED"]) {
            assert!(s.options_widgets.iter().any(|w| w.id == *tab && w.text_key.as_deref() == Some(key)), "{key}");
        }
        assert_eq!(bound(&mut s, "OMW_REMAP_CONTROLS", "all").map(|x| x.0), Some(91));
    }

    #[test]
    fn rogue_spears_campaign_buttons_and_lists_get_the_shells_numbers() {
        let s = shell(&campaign(true));
        let ws = &s.menus.screen("campaign").unwrap().widgets;
        for (id, key, _) in CAMPAIGN_BUTTONS {
            assert_eq!(ws.iter().find(|w| w.text_key.as_deref() == Some(key)).map(|w| w.id), Some(id), "{key}");
        }
        // no GAME list: the campaigns, then the missions; the third list, never shown, is left out
        let lists: Vec<(i64, i32)> = ws.iter().filter(|w| w.kind == super::super::Kind::List).map(|w| (w.id, w.y)).collect();
        assert_eq!(lists, [(17, 84), (18, 201)]);
        let mut s = s;
        s.goto("campaign");
        let texts: Vec<String> = s.draw().into_iter().filter_map(|d| match d { super::super::Draw::Text { text, .. } => Some(text), _ => None }).collect();
        assert!(!texts.iter().any(|t| t == "mods"), "no GAME list, no header over it: {texts:?}");
        assert!(texts.iter().any(|t| t == "SPM_CAMPAIGN"), "{texts:?}");
    }

    /// The fitted campaign screen's controls by number, each one once
    fn fitted_numbers(text: &str) -> Vec<(i64, i32)> {
        let mut menus = Menus::parse(text).unwrap();
        fit(&mut menus);
        let ws = &menus.screen("campaign").unwrap().widgets;
        let out: Vec<(i64, i32)> = ws.iter().filter(|w| w.id >= 0).map(|w| (w.id, w.y)).collect();
        let ids: std::collections::BTreeSet<i64> = out.iter().map(|w| w.0).collect();
        assert_eq!(ids.len(), out.len(), "a number given twice: {out:?}");
        out
    }

    #[test]
    fn two_lists_of_one_number_get_two_numbers() {
        let mut t = "[screens.campaign]\n".to_string() + &widget("campaign", "text_button", 1, "SPM_RESUME_CAMPAIGN", "", 10);
        for y in [84, 201, 260] {
            t += &widget("campaign", "list", 16, "", "", y);
        }
        let got = fitted_numbers(&t);
        assert_eq!(got.iter().filter(|w| w.1 >= 84).copied().collect::<Vec<_>>(), [(17, 84), (18, 201)]);
    }

    #[test]
    fn two_controls_of_one_number_or_one_name_are_told_apart() {
        let mut t = "[screens.campaign]\n".to_string();
        // two of one name, and two of one number that the shell has no name for, on a number it has
        t += &widget("campaign", "text_button", 1, "SPM_RESUME_CAMPAIGN", "", 10);
        t += &widget("campaign", "text_button", 2, "SPM_RESUME_CAMPAIGN", "", 20);
        t += &widget("campaign", "text_button", 0, "OTHER", "", 30);
        t += &widget("campaign", "text_button", 0, "OTHER", "", 40);
        t += &widget("campaign", "text_button", 500, "OTHER", "", 50);
        let got = fitted_numbers(&t);
        assert_eq!(got[0], (0, 10), "the first of the name keeps the shell's number");
        assert_eq!(got[4], (500, 50), "a number already in the file is not handed out again");
    }

    #[test]
    fn a_number_at_the_end_of_the_range_does_not_overflow() {
        let mut t = "[screens.campaign]\n".to_string() + &widget("campaign", "text_button", 1, "SPM_RESUME_CAMPAIGN", "", 10);
        t += &widget("campaign", "text_button", i64::MAX, "OTHER", "", 20);
        t += &widget("campaign", "text_button", i64::MAX, "OTHER", "", 30);
        t += &widget("campaign", "list", i64::MAX, "", "", 40);
        t += &widget("campaign", "list", i64::MIN, "", "", 50);
        fitted_numbers(&t);
    }

    #[test]
    fn the_main_menu_has_no_test_button() {
        let text = format!("[screens.main_menu]\n{}{}", widget("main_menu", "button", 6, "MMW_QUIT", "", 10), widget("main_menu", "button", 7, "MMW_TEST", "", 30));
        let mut menus = Menus::parse(&text).unwrap();
        fit(&mut menus);
        let keys: Vec<&str> = menus.screen("main_menu").unwrap().widgets.iter().filter_map(|w| w.text_key.as_deref()).collect();
        assert_eq!(keys, ["MMW_QUIT"]);
    }

    /// The version number written is Black Ops's: Rogue Spear's main menu gets no version line
    #[test]
    fn rogue_spears_main_menu_has_no_version_line() {
        let line = "[[screens.main_menu.widgets]]\nkind = \"label\"\nid = -1\ncolour = \"RSC_MM_TEXT_VERSION\"\n\n";
        let labels = |test: &str| {
            let text = format!("[screens.main_menu]\n{line}{test}");
            let mut menus = Menus::parse(&text).unwrap();
            fit(&mut menus);
            menus.screen("main_menu").unwrap().widgets.iter().filter(|w| w.colour.as_deref() == Some("RSC_MM_TEXT_VERSION")).count()
        };
        assert_eq!(labels(&widget("main_menu", "button", 7, "MMW_TEST", "", 30)), 0, "Rogue Spear's");
        assert_eq!(labels(""), 1, "Black Ops's");
    }

    #[test]
    fn a_game_without_the_custom_mission_screen_goes_to_the_campaign() {
        let mut s = shell("[screens.main_menu]\nshell_mode = 2\n\n[screens.campaign]\nshell_mode = 10\n");
        s.goto("custom_mission");
        assert_eq!((s.screen.as_str(), s.message.as_deref()), ("campaign", None));
    }

    #[test]
    fn a_black_ops_file_on_disk_is_taken_as_it_is() {
        let Ok(mut menus) = Menus::read(&Menus::file_for(std::path::Path::new("."))) else {
            eprintln!("SKIPPED: no menus file");
            return;
        };
        let before = menus.clone();
        fit(&mut menus);
        assert!(menus == before);
    }
}
