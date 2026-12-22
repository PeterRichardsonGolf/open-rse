//! The game as it installs (RR_BO_INSTALL: its data/ and mods/ and a ModsSettings.txt): every mod
//! switched on alone, then the install's own set, and the custom mission's lists with every mission
//! in them opened. Skips without the install. Nothing is written into it: each run is a temporary
//! folder of links to its data/ and mods/ with a ModsSettings.txt of its own.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rogue_reborn::datapath::DataPath;
use rogue_reborn::gamedata::{self, Play};
use rogue_reborn::mission::{self, Difficulty};
use rogue_reborn::shell::content::{Content, MISSION_TYPES};
use rogue_reborn::shell::kit_page::Catalogue;
use rogue_reborn::shell::layout::Menus;
use rogue_reborn::shell::roster_page;
use rogue_reborn::shell::tables::Tables;

// The engine's search path is one for the process: the tests take turns
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn install() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("RR_BO_INSTALL")?);
    dir.join("data").is_dir().then_some(dir)
}

// A game folder of links to the install's data/ and mods/, listing these mods (None: the install's
// own list, copied)
fn game_with(install: &Path, listed: Option<&[&str]>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for name in ["data", "mods"] {
        std::os::unix::fs::symlink(install.join(name), dir.path().join(name)).unwrap();
    }
    let text = match listed {
        Some(names) => names.iter().fold(String::from("// MODS SETTINGS - LIST OF MODS ACTIVE ON THIS SYSTEM\n"), |t, n| t + &format!("\"\\mods\\{n}\"\n")),
        None => std::fs::read_to_string(install.join("ModsSettings.txt")).unwrap_or_default(),
    };
    std::fs::write(dir.path().join("ModsSettings.txt"), text).unwrap();
    dir
}

// What is wrong with the game folder's set: menus, strings, kit lists, roster, one map
fn problems(game: &Path) -> Vec<String> {
    gamedata::set_root(game.to_path_buf(), Play::Menus);
    let dp = DataPath::open(game);
    let mut bad = Vec::new();
    if let Err(e) = Menus::read(&game.join("data/menus.toml")) {
        bad.push(format!("menus: {e}"));
    }
    let tables = Tables::load(&dp);
    for key in ["MMW_QUIT", "OMW_MODS", "CMW_ASSAULT"] {
        if tables.text(key) == key {
            bad.push(format!("strings: no text for {key}"));
        }
    }
    let cat = Catalogue::load(&dp);
    for (list, items, ) in [("primary", &cat.primary), ("secondary", &cat.secondary), ("special", &cat.special), ("uniforms", &cat.uniforms)] {
        if items.is_empty() {
            bad.push(format!("kit: the {list} list is empty"));
        }
        for item in items.iter().filter(|i| !i.file.is_empty() && !i.file.eq_ignore_ascii_case("none.wpn") && !i.file.eq_ignore_ascii_case("none.eq")) {
            if dp.find(&format!("kit/{}", item.file)).is_none() {
                bad.push(format!("kit: {list} {} names {}, which is in no folder", item.token, item.file));
            }
        }
    }
    if roster_page::load(&dp).is_empty() {
        bad.push("roster: no operatives".to_string());
    }
    let content = Content::load(&dp, &tables.strings);
    if content.levels.iter().any(|l| l.is_empty()) {
        bad.push("custom mission: a type has no levels".to_string());
    }
    match gamedata::resolve(Path::new("data/map/rm13/rm13.map")) {
        Some(path) => {
            if let Err(e) = rogue_reborn::map::read(&path) {
                bad.push(format!("map: rm13 does not read: {e:#}"));
            }
        }
        None => bad.push("map: rm13 is in no folder".to_string()),
    }
    bad
}

#[test]
fn install_every_mod_alone_and_the_installs_own_set_load() {
    let Some(install) = install() else {
        println!("SKIPPED: no install (RR_BO_INSTALL)");
        return;
    };
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut mods = gamedata::mods_available(&install);
    mods.sort();
    let mut table = Vec::new();
    for name in &mods {
        let game = game_with(&install, Some(&[name.as_str()]));
        let bad = problems(game.path());
        table.push((name.clone(), bad));
    }
    let own = game_with(&install, None);
    table.push(("(the install's own list)".to_string(), problems(own.path())));
    for (name, bad) in &table {
        println!("{name:34} {}", if bad.is_empty() { "loads".to_string() } else { bad.join("; ") });
    }
    let failing: Vec<&(String, Vec<String>)> = table.iter().filter(|(_, bad)| !bad.is_empty()).collect();
    assert!(failing.is_empty(), "{} of {} sets do not load: {failing:#?}", failing.len(), table.len());
}

// The files of a kind in the mission folders of the active folders, by lower-case stem
fn mission_files(dp: &DataPath, ext: &str) -> std::collections::BTreeSet<String> {
    dp.roots.iter().filter_map(|r| rogue_reborn::util::find_path(r, "mission")).filter(|d| d.is_dir())
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .filter_map(|n| n.strip_suffix(&format!(".{ext}")).map(str::to_string))
        .collect()
}

#[test]
fn install_the_custom_mission_lists_hold_every_mission_file_and_every_one_opens() {
    let Some(install) = install() else {
        println!("SKIPPED: no install (RR_BO_INSTALL)");
        return;
    };
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let game = game_with(&install, None);
    gamedata::set_root(game.path().to_path_buf(), Play::Menus);
    let dp = DataPath::open(game.path());
    let tables = Tables::load(&dp);
    let content = Content::load(&dp, &tables.strings);
    let mut maps: std::collections::HashMap<PathBuf, Result<(), String>> = std::collections::HashMap::new();
    let mut failed: Vec<(String, String, String)> = Vec::new();
    let mut total = 0;
    for (t, (key, ext, _)) in MISSION_TYPES.iter().enumerate() {
        let wanted = mission_files(&dp, ext);
        let rows: std::collections::BTreeSet<String> = content.levels[t].iter().map(|e| e.mission.to_lowercase()).collect();
        println!("{key}: {} mission files in the active folders, {} rows", wanted.len(), rows.len());
        assert_eq!(rows, wanted, "{key}: the list holds exactly the mission files of the active folders (missing, extra)");
        for entry in &content.levels[t] {
            total += 1;
            let what = |why: String| (key.to_string(), entry.mission.clone(), why);
            let Some(file) = mission::named(&entry.mission, Difficulty::Medium).or_else(|| gamedata::resolve(&Path::new("data/mission").join(format!("{}.{ext}", entry.mission)))) else {
                failed.push(what("no mission file".into()));
                continue;
            };
            let Some(map) = mission::map_of(&file) else {
                failed.push(what(format!("{}: names no map in the data", file.display())));
                continue;
            };
            let read = maps.entry(map.clone()).or_insert_with(|| rogue_reborn::map::read(&map).map(|_| ()).map_err(|e| format!("{e:#}")));
            if let Err(e) = read {
                failed.push(what(format!("map {}: {e}", map.display())));
            }
            if let Err(e) = mission::read(&file) {
                failed.push(what(format!("terrorists: {e:#}")));
            }
            match mission::default_plan(&file) {
                None => failed.push(what("no plan".into())),
                Some(plan) => match rogue_reborn::plan::read(&plan) {
                    Err(e) => failed.push(what(format!("plan {}: {e:#}", plan.display()))),
                    Ok(p) => {
                        let rule = rogue_reborn::plan::StartRule::Original { seed: 1, heading: true, leader_first: true };
                        // A plan with no start (Take Down's TM01_HRC.pln names two men and no route) starts the
                        // team at one of the level's spawn points, as the game's start does
                        if p.start(rule).is_none() {
                            if rogue_reborn::levels::find_mission_spawns(&map).is_empty() {
                                failed.push(what("neither the plan nor the level has a start point".into()));
                            } else {
                                println!("note {key} {}: the plan has no start point; the level's spawn points start the team", entry.mission);
                            }
                        }
                    }
                },
            }
        }
    }
    println!("{total} missions opened, {} failed", failed.len());
    for (kind, mission, why) in &failed {
        println!("FAIL {kind} {mission}: {why}");
    }
    assert!(failed.is_empty(), "{} of {total} missions in the lists do not open", failed.len());
}
