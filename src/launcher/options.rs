//! The launcher's own options, kept beside the game's config file (never in the game's files).

use std::path::{Path, PathBuf};

use crate::cvar::Origin;
use crate::mission::Difficulty;

/// How the launcher starts the game
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Start the game fullscreen (`--fullscreen`)
    pub fullscreen: bool,
    /// A game started from the launcher ends the program, so the launcher shows again (`--exit-after`)
    pub return_to_launcher: bool,
    /// Tell the player when Steam Input has turned the pad into keys
    pub pad_over_steam: bool,
    /// Every custom mission level can be played, whatever the campaign saves hold. An enhancement the
    /// player turns on: off by default, so a level opens as the game opens it
    pub unlock_all_levels: bool,
    /// The difficulty a level not played yet is picked at (None: the last pick stays, as the game's screen keeps it)
    pub difficulty_default: Option<Difficulty>,
    /// The launcher opens with watch mode on
    pub watch_default: bool,
    /// AUTO squad runs (kept, no preview) when a level is chosen and the bar is empty. A launcher feature: on from
    /// the start (owner 2026-12-20, par+: auto_squad_on_pick)
    pub auto_squad_on_pick: bool,
    /// Going on from BRIEFING asks whether to start from a plan. A launcher feature: on from the start
    /// (par+: ask_for_plan)
    pub ask_for_plan: bool,
    /// Which button pictures the prompts show: one of `PROMPTS`
    pub prompts: &'static str,
    /// The crosshair page takes its stage's backgrounds with rr the first time it opens. An enhancement, on: off, the
    /// stage shows each view's briefing picture
    pub crosshair_frames: bool,
    /// GEAR shows AUTO KIT (the plan's kits, the game's default kits by specialty, or one man's kit to all). A
    /// launcher feature: on from the start (owner 2026-12-20, par+: auto_kit)
    pub auto_kit: bool,
    /// A man who changes weapon or takes it again keeps the kind of ammunition he had, when the new one takes it
    /// (par+: keep_ammo)
    pub keep_ammo: bool,
    /// A game the launcher starts keeps the extra stats RESULTS shows (`--results-stats`). A launcher feature: on from
    /// the start (owner 2026-12-20, par+: results_stats)
    pub results_stats: bool,
    /// A team with men whose plan has no start is given one when the launcher starts the mission. A launcher feature:
    /// on from the start (owner 2026-12-21, par+: launcher_free_start)
    pub free_start: bool,
    /// Each list (operators, weapons, uniforms, missions) opens in the order the player last picked for it (`sorts.rs`). A
    /// launcher feature: on from the start (owner 2026-12-22, par+: keep_sort)
    pub keep_sort: bool,
    /// The Terrorist Hunt list also holds the added hunts, on the maps that have a Lone Wolf mission and no hunt. A
    /// launcher feature: on from the start (par+: hunt_extra_maps)
    pub hunt_extra_maps: bool,
    /// A later game's maps have a Walk button (par+: walk_later_levels)
    pub walk_later_levels: bool,
    /// The PLAN tab's 3D view shows every team's route, not only the chosen team's (par+: plan_all_routes)
    pub all_routes: bool,
}

/// The words of the button prompts' choice: follow the last device used, or one set
pub const PROMPTS: [&str; 4] = ["auto", "xbox", "playstation", "keys"];

/// The enhancements that start at their enhanced value, not at Stock
/// (the owner's rulings: coming back here and the Steam notice; 2026-12-20, the launcher's own features)
pub const ON_FROM_THE_START: [&str; 11] = ["pad_pointer", "map_plans", "return_to_launcher", "pad_over_steam", "auto_squad_on_pick", "ask_for_plan", "auto_kit", "results_stats", "launcher_free_start", "keep_sort", "hunt_extra_maps"];

/// The word `difficulty_default` is kept as when it is None (the last pick stays)
pub const STOCK: &str = "stock";

/// The difficulties' words in the file, the ones mission files and `--difficulty` use
pub const DIFFICULTY_WORDS: [&str; 3] = ["easy", "medium", "hard"];

impl Default for Options {
    fn default() -> Options {
        Options {
            fullscreen: true,
            return_to_launcher: true,
            pad_over_steam: true,
            unlock_all_levels: false,
            difficulty_default: None,
            watch_default: false,
            auto_squad_on_pick: true,
            ask_for_plan: true,
            prompts: PROMPTS[0],
            crosshair_frames: true,
            auto_kit: true,
            keep_ammo: false,
            results_stats: true,
            free_start: true,
            keep_sort: true,
            hunt_extra_maps: true,
            walk_later_levels: false,
            all_routes: false,
        }
    }
}

impl Options {
    /// Where each option comes from, by its name in the file, in the file's order: stock (`Original`: its default is
    /// the stock value), or an enhancement with the value that plays as stock and the one the enhanced settings choose.
    /// The launcher's own behaviour that the game alone never had (starting fullscreen, prompts following the device) is
    /// its stock. Coming back here and the Steam notice are enhancements that start on (`ON_FROM_THE_START`, the owner's
    /// ruling): their rows show CHANGED from Stock (off) out of the box
    pub const ORIGINS: [(&'static str, Origin); 18] = [
        ("fullscreen", Origin::Original),
        ("return_to_launcher", Origin::Enhancement { original: "off", enhanced: "on" }),
        ("pad_over_steam", Origin::Enhancement { original: "off", enhanced: "on" }),
        ("unlock_all_levels", Origin::Enhancement { original: "off", enhanced: "off" }),
        ("difficulty_default", Origin::Enhancement { original: STOCK, enhanced: STOCK }),
        ("watch_default", Origin::Enhancement { original: "off", enhanced: "off" }),
        ("auto_squad_on_pick", Origin::Enhancement { original: "off", enhanced: "on" }),
        ("ask_for_plan", Origin::Enhancement { original: "off", enhanced: "on" }),
        ("prompts", Origin::Original),
        ("crosshair_frames", Origin::Enhancement { original: "on", enhanced: "on" }),
        ("auto_kit", Origin::Enhancement { original: "off", enhanced: "on" }),
        ("keep_ammo", Origin::Enhancement { original: "off", enhanced: "off" }),
        ("results_stats", Origin::Enhancement { original: "off", enhanced: "on" }),
        ("launcher_free_start", Origin::Enhancement { original: "off", enhanced: "on" }),
        ("keep_sort", Origin::Enhancement { original: "off", enhanced: "on" }),
        ("hunt_extra_maps", Origin::Enhancement { original: "off", enhanced: "on" }),
        ("walk_later_levels", Origin::Enhancement { original: "off", enhanced: "off" }),
        ("plan_all_routes", Origin::Enhancement { original: "off", enhanced: "on" }),
    ];

    /// The option `name` as the file writes it (None: no such option)
    pub fn word(&self, name: &str) -> Option<String> {
        let on = |b: bool| Some(if b { "on" } else { "off" }.to_string());
        match name {
            "fullscreen" => on(self.fullscreen),
            "return_to_launcher" => on(self.return_to_launcher),
            "pad_over_steam" => on(self.pad_over_steam),
            "unlock_all_levels" => on(self.unlock_all_levels),
            "difficulty_default" => Some(self.difficulty_default.map_or(STOCK, difficulty_word).to_string()),
            "watch_default" => on(self.watch_default),
            "auto_squad_on_pick" => on(self.auto_squad_on_pick),
            "ask_for_plan" => on(self.ask_for_plan),
            "prompts" => Some(self.prompts.to_string()),
            "crosshair_frames" => on(self.crosshair_frames),
            "auto_kit" => on(self.auto_kit),
            "keep_ammo" => on(self.keep_ammo),
            "results_stats" => on(self.results_stats),
            "launcher_free_start" => on(self.free_start),
            "keep_sort" => on(self.keep_sort),
            "hunt_extra_maps" => on(self.hunt_extra_maps),
            "walk_later_levels" => on(self.walk_later_levels),
            "plan_all_routes" => on(self.all_routes),
            _ => None,
        }
    }

    /// Sets the option `name` from its file word; false (nothing set) for a name or a word it does not take
    pub fn set_word(&mut self, name: &str, word: &str) -> bool {
        let word = word.trim();
        match name {
            "difficulty_default" => {
                if word == STOCK {
                    self.difficulty_default = None;
                    return true;
                }
                match DIFFICULTY_WORDS.iter().find(|d| **d == word).and_then(|d| Difficulty::parse(d)) {
                    Some(d) => self.difficulty_default = Some(d),
                    None => return false,
                }
                return true;
            }
            "prompts" => {
                match PROMPTS.iter().find(|p| **p == word) {
                    Some(p) => self.prompts = p,
                    None => return false,
                }
                return true;
            }
            _ => {}
        }
        let flag = match name {
            "fullscreen" => &mut self.fullscreen,
            "return_to_launcher" => &mut self.return_to_launcher,
            "pad_over_steam" => &mut self.pad_over_steam,
            "unlock_all_levels" => &mut self.unlock_all_levels,
            "watch_default" => &mut self.watch_default,
            "auto_squad_on_pick" => &mut self.auto_squad_on_pick,
            "ask_for_plan" => &mut self.ask_for_plan,
            "crosshair_frames" => &mut self.crosshair_frames,
            "auto_kit" => &mut self.auto_kit,
            "keep_ammo" => &mut self.keep_ammo,
            "results_stats" => &mut self.results_stats,
            "launcher_free_start" => &mut self.free_start,
            "keep_sort" => &mut self.keep_sort,
            "hunt_extra_maps" => &mut self.hunt_extra_maps,
            "walk_later_levels" => &mut self.walk_later_levels,
            "plan_all_routes" => &mut self.all_routes,
            _ => return false,
        };
        match word {
            "on" => *flag = true,
            "off" => *flag = false,
            _ => return false,
        }
        true
    }
}

fn difficulty_word(d: Difficulty) -> &'static str {
    DIFFICULTY_WORDS.iter().copied().find(|w| Difficulty::parse(w) == Some(d)).unwrap_or(STOCK)
}

/// The file the options are kept in: beside the game's config file
pub fn path() -> Option<PathBuf> {
    crate::config::default_path().ok()?.parent().map(|d| d.join("launcher-options.txt"))
}

/// The options in `file`: one `name=word` a line; a missing file, line or word leaves the default (an older launcher's
/// file, with fewer names, loads with the rest at their defaults)
pub fn load(file: &Path) -> Options {
    let mut out = Options::default();
    let Ok(text) = std::fs::read_to_string(file) else { return out };
    for line in text.lines() {
        if let Some((name, value)) = line.split_once('=') {
            out.set_word(name.trim(), value);
        }
    }
    out
}

/// Writes the options to `file`, making its folder when needed; the lines it has for names this launcher does not know (a
/// newer launcher's) stay, and a file that cannot be read is left as it is (`keep_file::save`)
pub fn save(file: &Path, o: &Options) -> std::io::Result<()> {
    let text: String = Options::ORIGINS.iter().filter_map(|(name, _)| o.word(name).map(|w| format!("{name}={w}\n"))).collect();
    let known = |line: &str| line.split_once('=').is_some_and(|(name, _)| Options::ORIGINS.iter().any(|(n, _)| *n == name.trim()));
    super::keep_file::save(file, |old| text + &super::keep_file::others(old, known))
}

#[cfg(test)]
mod tests {

    #[test]
    fn all_teams_routes_is_off_as_stock_and_on_with_the_enhanced_settings() {
        let origin = Options::ORIGINS.iter().find(|o| o.0 == "plan_all_routes").map(|o| o.1);
        assert_eq!(origin, Some(Origin::Enhancement { original: "off", enhanced: "on" }));
        assert_eq!(Options::default().word("plan_all_routes").as_deref(), Some("off"));
    }

    #[test]
    fn keep_ammo_is_off_in_every_preset() {
        let mut o = Options::default();
        assert_eq!(o.word("keep_ammo").as_deref(), Some("off"));
        assert!(Options::ORIGINS.contains(&("keep_ammo", Origin::Enhancement { original: "off", enhanced: "off" })));
        assert!(o.set_word("keep_ammo", "on") && o.keep_ammo);
    }

    #[test]
    fn the_launchers_own_features_start_on_and_the_play_changing_ones_off() {
        let o = Options::default();
        assert!(o.results_stats && o.auto_kit && o.auto_squad_on_pick && o.ask_for_plan && o.free_start, "{o:?}");
        assert_eq!(o.word("hunt_extra_maps").as_deref(), Some("on"));
        assert!(ON_FROM_THE_START.contains(&"hunt_extra_maps"), "starts on");
        for k in ["keep_sort", "launcher_free_start", "results_stats", "auto_kit", "auto_squad_on_pick", "return_to_launcher", "pad_over_steam"] {
            assert!(ON_FROM_THE_START.contains(&k), "{k} starts on");
        }
        assert!(!o.watch_default && !o.unlock_all_levels);
        assert_eq!(o.word("results_stats").as_deref(), Some("on"));
        let mut off = o;
        assert!(off.set_word("results_stats", "off") && !off.results_stats);
    }
    use super::*;
    use crate::mission::Difficulty;

    #[test]
    fn a_missing_file_gives_every_options_default() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(&dir.path().join("missing.txt")), Options::default());
        assert_eq!((Options::default().fullscreen, Options::default().return_to_launcher), (true, true));
    }

    #[test]
    fn the_options_survive_a_save_and_a_load() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub").join("launcher-options.txt");
        let all_on = Options {
            fullscreen: false,
            return_to_launcher: true,
            pad_over_steam: true,
            unlock_all_levels: true,
            difficulty_default: Some(Difficulty::Hard),
            watch_default: true,
            auto_squad_on_pick: true,
            ask_for_plan: true,
            prompts: "playstation",
            crosshair_frames: false,
            auto_kit: true,
            keep_ammo: true,
            results_stats: false,
            free_start: false,
            keep_sort: false,
            hunt_extra_maps: false,
            walk_later_levels: true,
            all_routes: true,
        };
        for o in [all_on, Options { fullscreen: true, return_to_launcher: false, pad_over_steam: false, difficulty_default: Some(Difficulty::Easy), ..Options::default() }, Options::default()] {
            save(&file, &o).unwrap();
            assert_eq!(load(&file), o);
        }
    }

    #[test]
    fn a_save_keeps_the_lines_it_does_not_know_and_never_replaces_a_file_it_cannot_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("o.txt");
        std::fs::write(&file, "fullscreen=off\nnewer_option=7\n").unwrap();
        save(&file, &Options::default()).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("newer_option=7\n") && text.contains("fullscreen=on\n"), "{text}");
        assert_eq!(text.matches("fullscreen=").count(), 1);
        save(&file, &Options::default()).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "a second save adds nothing");
        std::fs::write(&file, b"fullscreen=off\n\xff\xfe").unwrap();
        assert!(save(&file, &Options::default()).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"fullscreen=off\n\xff\xfe");
    }

    #[test]
    fn a_line_that_is_not_understood_leaves_that_option_on() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("o.txt");
        std::fs::write(&file, "fullscreen=maybe\nreturn_to_launcher=off\nmenu_music_level=loud\nnonsense\ndifficulty_default=impossible\nprompts=gameboy\n").unwrap();
        assert_eq!(load(&file), Options { return_to_launcher: false, ..Options::default() });
    }

    #[test]
    fn every_option_in_the_file_declares_its_origin_and_unlocking_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("o.txt");
        save(&file, &Options::default()).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let names: Vec<&str> = text.lines().filter_map(|l| l.split_once('=').map(|(n, _)| n)).collect();
        assert_eq!(names, Options::ORIGINS.map(|(n, _)| n));
        assert!(text.contains("unlock_all_levels=off"));
        assert!(text.contains("auto_squad_on_pick=on"), "AUTO on a new pick is on by default, a launcher feature");
        assert!(Options::ORIGINS.contains(&("auto_squad_on_pick", Origin::Enhancement { original: "off", enhanced: "on" })));
        assert!(text.contains("auto_kit=on"), "AUTO KIT is on by default, a launcher feature");
        assert!(text.contains("results_stats=on"), "the extra stats are on by default, a launcher feature");
        assert!(Options::ORIGINS.contains(&("auto_kit", Origin::Enhancement { original: "off", enhanced: "on" })));
    }

    #[test]
    fn every_launcher_key_has_an_origin_and_defaults_to_the_original() {
        let d = Options::default();
        for (name, origin) in Options::ORIGINS {
            let word = d.word(name).unwrap_or_else(|| panic!("{name} has an origin but no value"));
            if let Origin::Enhancement { original, enhanced } = origin {
                // Coming back here and the Steam notice start on, an enhancement over Stock off
                let start = if ON_FROM_THE_START.contains(&name) { enhanced } else { original };
                assert_eq!(word, start, "{name}'s default is not the value it starts at");
                let mut o = d;
                assert!(o.set_word(name, enhanced), "{name}'s enhanced value {enhanced} is not one it takes");
            }
        }
        // The launcher's own features start on (owner 2026-12-20); watch mode starts as the game's box does
        assert_eq!((d.difficulty_default, d.watch_default, d.auto_squad_on_pick, d.prompts), (None, false, true, "auto"));
    }

    #[test]
    fn old_options_files_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("o.txt");
        // An older launcher's file: its five switches, none of the newer names
        std::fs::write(&file, "fullscreen=off\nreturn_to_launcher=on\npad_over_steam=off\nmenu_music=on\nunlock_all_levels=on\n").unwrap();
        let o = load(&file);
        assert_eq!(o, Options { fullscreen: false, pad_over_steam: false, unlock_all_levels: true, ..Options::default() });
        // Saved again, it gains the newer names at their defaults
        save(&file, &o).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("difficulty_default=stock\n"));
    }
}
