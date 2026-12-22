//! The games Open-RSE can recognise, as a table: each game's data-file signature (files that must
//! exist, in any letter case), its engine family and the names of the folders and files the code
//! reads. An install is recognised by its files alone, never by its program's name. The most
//! specific signature that holds wins, so Black Ops (a Rogue Spear tree with its own mods) is told
//! apart from a retail Rogue Spear.

use std::path::Path;

/// A game in the table
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameId {
    RogueSpear,
    BlackOps,
    GhostRecon,
    SumOfAllFears,
}

/// Which engine generation reads the game's files
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineFamily {
    /// Rogue Spear and what is built on it (Black Ops, Urban Operations, Covert Ops, Black Thorn)
    RogueSpear,
    /// The later Red Storm engine (Ghost Recon, The Sum of All Fears)
    Later,
}

/// The pictures a game's loading screen and debrief fall back on, as bitmap file names, when a
/// mission's splash list names none; None for a game with no fallback listed (the screen
/// then shows none)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplashDefaults {
    pub loading: Option<std::borrow::Cow<'static, str>>,
    pub debrief_fail: Option<std::borrow::Cow<'static, str>>,
    pub debrief_win: Option<std::borrow::Cow<'static, str>>,
}

/// One row of the table
#[derive(Debug)]
pub struct GameSpec {
    pub id: GameId,
    /// What the player sees for the game
    pub title: &'static str,
    pub family: EngineFamily,
    /// Paths, relative to the install, that must all exist (any letter case)
    pub signature: &'static [&'static str],
    /// The base data folder, in the install
    pub data_root: &'static str,
    /// The texture folder: in the data folder (Rogue Spear family) or beside it (later engine)
    pub textures: &'static str,
    /// The folder holding the maps, in the data folder (Rogue Spear family) or in each pack
    /// folder (later engine)
    pub maps: &'static str,
    /// The folder holding the missions, placed like `maps`
    pub missions: &'static str,
    /// The folder holding the mods or packs, in the install
    pub mods_dir: &'static str,
    /// The file in a mod's folder that names it
    pub mod_manifest: &'static str,
    /// The file in the install that lists the active mods, when the game has one
    pub active_mods_file: Option<&'static str>,
    /// The mission list in the base data folder, for a game that keeps its campaign there
    pub base_mission_list: Option<&'static str>,
    /// The name of the game's key under `Red Storm Entertainment` in the registry (and in a Wine
    /// prefix), where its program keeps its settings; None for a game whose key is not listed (none is read)
    pub registry_name: Option<&'static str>,
    /// The pictures its splash lists fall back on
    pub splash: SplashDefaults,
    /// Whether rr can play this game (the other family is only viewed)
    pub playable: bool,
}

/// No fallback pictures
const NO_SPLASH: SplashDefaults = SplashDefaults { loading: None, debrief_fail: None, debrief_win: None };

const ROGUE_SPEAR_FILES: &[&str] = &["data/map", "data/texture"];

/// Every game known, least specific first within a family (the most specific signature that
/// holds wins, whatever the order)
pub static GAMES: [GameSpec; 4] = [
    GameSpec {
        id: GameId::RogueSpear,
        title: "Rogue Spear",
        family: EngineFamily::RogueSpear,
        signature: ROGUE_SPEAR_FILES,
        data_root: "data",
        textures: "texture",
        maps: "map",
        missions: "mission",
        mods_dir: "mods",
        mod_manifest: "ModsContents.txt",
        active_mods_file: Some("ModsSettings.txt"),
        base_mission_list: Some("mission/mission.lst"),
        // No registry key or splash fallbacks are listed for it: it reads none
        registry_name: None,
        splash: NO_SPLASH,
        playable: true,
    },
    GameSpec {
        id: GameId::BlackOps,
        title: "Black Ops",
        family: EngineFamily::RogueSpear,
        signature: &["data/map", "data/texture", "mods/Black Ops/ModsContents.txt"],
        data_root: "data",
        textures: "texture",
        maps: "map",
        missions: "mission",
        mods_dir: "mods",
        mod_manifest: "ModsContents.txt",
        active_mods_file: Some("ModsSettings.txt"),
        // Its campaigns are its mods: the data folder lists none
        base_mission_list: None,
        registry_name: Some("Black Ops"),
        splash: SplashDefaults { loading: Some(std::borrow::Cow::Borrowed("r6bo_loading.bmp")), debrief_fail: Some(std::borrow::Cow::Borrowed("R6BO_DbFail.bmp")), debrief_win: Some(std::borrow::Cow::Borrowed("R6BO_DbWin.bmp")) },
        playable: true,
    },
    GameSpec {
        id: GameId::GhostRecon,
        title: "Ghost Recon",
        family: EngineFamily::Later,
        signature: &["Data/Shell/IKE.RES", "Data/Textures", "Mods/Origmiss/ModsCont.txt", "Mods/Origmiss/CommandMaps"],
        data_root: "Data",
        textures: "Textures",
        maps: "Map",
        missions: "Mission",
        mods_dir: "Mods",
        mod_manifest: "ModsCont.txt",
        active_mods_file: None,
        base_mission_list: None,
        registry_name: None,
        splash: NO_SPLASH,
        playable: false,
    },
    GameSpec {
        id: GameId::SumOfAllFears,
        title: "The Sum of All Fears",
        family: EngineFamily::Later,
        signature: &["Data/Shell/IKE.RES", "Data/Textures", "Mods/Origmiss/ModsCont.txt", "Mods/Origmiss/Outfits"],
        data_root: "Data",
        textures: "Textures",
        maps: "Map",
        missions: "Mission",
        mods_dir: "Mods",
        mod_manifest: "ModsCont.txt",
        active_mods_file: None,
        base_mission_list: None,
        registry_name: None,
        splash: NO_SPLASH,
        playable: false,
    },
];

/// The game programs that name a retail install (first named wins, so a folder holding the base
/// game's program and an expansion's is titled by the base game). The names are the programs'
/// own; a folder with none of them is named by its files (`GameSpec::title`) or its folder.
pub const PROGRAM_TITLES: [(&str, &str); 6] = [
    ("R6BO.exe", "Black Ops"),
    ("RogueSpear.exe", "Rogue Spear"),
    ("TakeDown.exe", "Take Down"),
    ("UrbanOperations.exe", "Urban Operations"),
    ("CovertOperations.exe", "Covert Operations"),
    ("BlackThorn.exe", "Black Thorn"),
];

/// The title of the first game program (see `PROGRAM_TITLES`) that `root` holds, in any letter case
pub fn program_title(root: &Path) -> Option<&'static str> {
    program_entry(root).map(|(_, title)| title)
}

/// The first game program that `root` holds, with its title
pub fn program_entry(root: &Path) -> Option<(&'static str, &'static str)> {
    PROGRAM_TITLES.iter().copied().find(|(exe, _)| crate::gamedata::exists_any_case(&root.join(exe)))
}

/// The row for a game
pub fn spec_of(id: GameId) -> &'static GameSpec {
    GAMES.iter().find(|g| g.id == id).expect("every GameId has a row")
}

/// Whether every file of the game's signature exists under `root`
pub fn holds(spec: &GameSpec, root: &Path) -> bool {
    spec.signature.iter().all(|rel| crate::gamedata::exists_any_case(&root.join(rel)))
}

/// The game whose files `root` holds: the row with the longest signature that holds
pub fn detect(root: &Path) -> Option<&'static GameSpec> {
    GAMES.iter().filter(|g| holds(g, root)).fold(None, |best: Option<&GameSpec>, g| match best {
        Some(b) if b.signature.len() >= g.signature.len() => Some(b),
        _ => Some(g),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for f in files {
            let p = dir.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            if !f.ends_with('/') {
                std::fs::write(p, "").unwrap();
            }
        }
        dir
    }

    fn id(root: &Path) -> Option<GameId> {
        detect(root).map(|g| g.id)
    }

    #[test]
    fn a_rogue_spear_tree_and_a_black_ops_tree_are_told_apart() {
        let retail = tree(&["data/map/a.rsb", "data/texture/a.rsb", "data/mission/mission.lst"]);
        assert_eq!(id(retail.path()), Some(GameId::RogueSpear));
        let bo = tree(&["data/map/a.rsb", "data/texture/a.rsb", "mods/Black Ops/ModsContents.txt"]);
        assert_eq!(id(bo.path()), Some(GameId::BlackOps), "the more specific signature wins");
        assert!(holds(spec_of(GameId::RogueSpear), bo.path()), "Black Ops is also a Rogue Spear tree");
    }

    #[test]
    fn letter_case_never_matters() {
        let bo = tree(&["DATA/MAP/a.rsb", "DATA/Texture/a.rsb", "MODS/black ops/modscontents.TXT"]);
        assert_eq!(id(bo.path()), Some(GameId::BlackOps));
    }

    #[test]
    fn the_later_engine_games_are_told_apart() {
        let base = ["Data/Shell/IKE.RES", "Data/Textures/a.rsb", "Mods/Origmiss/ModsCont.txt"];
        let mut gr = base.to_vec();
        gr.push("Mods/Origmiss/CommandMaps/m.rsb");
        let gr = tree(&gr);
        assert_eq!(id(gr.path()), Some(GameId::GhostRecon));
        let mut soaf = base.to_vec();
        soaf.push("Mods/Origmiss/Outfits/a.off");
        let soaf = tree(&soaf);
        assert_eq!(id(soaf.path()), Some(GameId::SumOfAllFears));
        assert!(detect(gr.path()).is_some_and(|g| g.family == EngineFamily::Later && !g.playable));
        assert_eq!(id(tree(&base).path()), None, "neither marker: not recognised");
    }

    #[test]
    fn a_folder_with_only_some_files_is_no_game() {
        assert_eq!(id(tree(&["data/map/a.rsb"]).path()), None);
        assert_eq!(id(tree(&["readme.txt"]).path()), None);
    }

    #[test]
    fn every_known_install_is_detected_as_its_game() {
        let Ok(list) = std::env::var("RR_INSTALLS") else {
            eprintln!("SKIPPED: RR_INSTALLS not set");
            return;
        };
        for entry in list.split(',').filter(|e| !e.is_empty()) {
            let (key, dir) = entry.split_once('=').expect("RR_INSTALLS is key=dir,key=dir");
            let want = match key {
                "bo" => GameId::BlackOps,
                "rs" => GameId::RogueSpear,
                "gr" => GameId::GhostRecon,
                "soaf" => GameId::SumOfAllFears,
                other => panic!("unknown install key {other}"),
            };
            let root = Path::new(dir);
            assert_eq!(id(root), Some(want), "{dir}");
            // Each signature fails on the other installs, but the Rogue Spear one, which a
            // Black Ops tree holds as well
            let holding: Vec<GameId> = GAMES.iter().filter(|g| holds(g, root)).map(|g| g.id).collect();
            let expect: Vec<GameId> = if want == GameId::BlackOps { vec![GameId::RogueSpear, GameId::BlackOps] } else { vec![want] };
            assert_eq!(holding, expect, "{dir}");
        }
    }

    #[test]
    fn a_retail_install_is_titled_by_its_program_first_in_the_table() {
        let uo = tree(&["UrbanOperations.exe", "data/map/a.rsb", "data/texture/a.rsb"]);
        assert_eq!(program_title(uo.path()), Some("Urban Operations"));
        let both = tree(&["RogueSpear.exe", "urbanoperations.EXE"]);
        assert_eq!(program_title(both.path()), Some("Rogue Spear"), "the base game's own program names the base");
        let bt = tree(&["BlackThorn.exe"]);
        assert_eq!(program_title(bt.path()), Some("Black Thorn"));
        assert_eq!(program_title(tree(&["readme.txt"]).path()), None);
    }
}
