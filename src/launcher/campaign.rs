//! The launcher's campaigns: each campaign pack of the install, the campaigns saved in it (the same `.cmp` files the
//! shell's campaign screen lists), and every mission of its campaign with the ones each has reached.

use std::collections::HashMap;
use std::path::Path;

use crate::campaign_save::{self as save, SaveRoots};
use crate::datapath::DataPath;
use crate::gamedata::Play;
use crate::shell::content;

/// A campaign of a pack as the CAMPAIGN page lists it: its record, whether it is the install's own (shipped, read
/// only) or the player's, and every mission of the pack's campaign in the list's order with the ones it reached
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Campaign {
    pub pack: String,
    /// The campaign's folder (its `.cmp` file's base name, `camp0000`)
    pub folder: String,
    /// Its `.cmp` file's base name, as on disk: the record itself, for a delete to check it is still the one asked about
    pub stem: String,
    pub name: String,
    /// 0, 1 or 2: recruit, veteran, elite
    pub difficulty: u32,
    /// The record is the install's own, not the player's
    pub shipped: bool,
    pub missions: Vec<MissionRow>,
    /// How many missions it has reached, of the `total` in the pack's campaign
    pub reached: usize,
    pub total: usize,
}

/// One mission of a campaign's list
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissionRow {
    /// The mission file (`cl01.mis`) and its briefing file, as the mission list names them
    pub file: String,
    pub brf: String,
    /// The map's name (its hunt mission's title without the code), the game the code names, and the campaign
    /// mission's own name
    pub name: super::names::LevelName,
    /// The campaign has a save for it
    pub reached: bool,
    /// The newest mission it reached: the one RESUME plays
    pub newest: bool,
}

/// Every campaign pack of the install at `root` (`gamedata::campaign_names`, in its order) with its campaigns: every
/// `.cmp` of its save area (the user data folder's under `user_dir` hiding the install's of the same name), sorted
/// as the save area lists them, each with the pack's campaign missions in the mission list's order. A pack with no
/// campaign is listed with none.
pub fn load(root: &Path, user_dir: &Path, strings: &HashMap<String, String>) -> Vec<(String, Vec<Campaign>)> {
    let mut out = Vec::new();
    for pack in crate::gamedata::campaign_names(root) {
        let dp = DataPath::made_for(root, Play::Campaign(&pack));
        // The pack's own list, whatever listed mod is searched before it
        let Some(text) = crate::gamedata::campaign_list(root, &pack).and_then(|p| std::fs::read(p).ok()) else { continue };
        let list = content::campaign_missions(&String::from_utf8_lossy(&text));
        let files: Vec<String> = list.iter().map(|(m, _)| m.clone()).collect();
        let names = mission_names(&dp, &list, strings);
        let roots = SaveRoots::for_pack(root, &pack, user_dir);
        let campaigns = save::list_campaigns(&roots).into_iter().map(|k| {
            let reached = save::reached_missions(&roots, &k, &files);
            let newest = save::newest_reached(&reached);
            let missions = list.iter().zip(&names).enumerate().map(|(at, ((file, brf), name))| MissionRow {
                file: file.clone(),
                brf: brf.clone(),
                name: name.clone(),
                reached: reached.contains(&at),
                newest: newest == Some(at),
            }).collect();
            Campaign {
                pack: pack.clone(),
                folder: k.record.folder.clone(),
                stem: k.stem.clone(),
                name: k.record.name.clone(),
                difficulty: k.record.difficulty,
                shipped: save::is_shipped(&roots, &k),
                missions,
                reached: reached.len(),
                total: list.len(),
            }
        }).collect();
        out.push((pack, campaigns));
    }
    out
}

// The names of each campaign mission of `list` (mission file, briefing file): the map's name from the title of the
// hunt mission on the same map, the game its code names, the mission's own name (`names::level_name`). A mission
// whose map has no hunt mission has no map name and no game.
fn mission_names(dp: &DataPath, list: &[(String, String)], strings: &HashMap<String, String>) -> Vec<super::names::LevelName> {
    let read = |p: &Path| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    let exe = crate::exe_tables::for_root(&dp.root);
    let hunt = exe.mission_types().iter().find(|t| t.key == HUNT_TYPE).map(|t| format!(".{}", t.ext.to_ascii_lowercase()));
    // The hunt missions' titles by their map file (lower case)
    let mut titles: HashMap<String, String> = HashMap::new();
    if let Some(ext) = hunt {
        for path in crate::gamedata::list_from(&dp.roots, "data/mission") {
            let is_hunt = path.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().ends_with(&ext));
            if let Some((map, _, key)) = is_hunt.then(|| read(&path).as_deref().and_then(content::mission_header)).flatten() {
                titles.entry(map.to_ascii_lowercase()).or_insert_with(|| strings.get(&key).cloned().unwrap_or(key));
            }
        }
    }
    list.iter().map(|(file, brf)| {
        let stem = Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let map = dp.find(&format!("mission/{file}")).and_then(|p| read(&p)).as_deref().and_then(content::mission_header).map(|(map, _, _)| map.to_ascii_lowercase());
        let title = map.and_then(|m| titles.get(&m).cloned()).unwrap_or_default();
        let key = dp.find(&format!("text/briefing/{brf}")).and_then(|p| read(&p)).as_deref().and_then(content::briefing_name_key);
        super::names::level_name(&stem, &title, strings, key.as_deref())
    }).collect()
}

/// The mission files of the campaign of the pack `pack` of the install at `root`, in its own list's order
pub fn mission_files(root: &Path, pack: &str) -> Vec<String> {
    let Some(text) = crate::gamedata::campaign_list(root, pack).and_then(|p| std::fs::read(p).ok()) else { return Vec::new() };
    content::campaign_missions(&String::from_utf8_lossy(&text)).into_iter().map(|(m, _)| m).collect()
}

/// Of `ids` (one custom mission type's missions, each the file `<id>.<ext>`), the first on the map of the campaign
/// mission file `mission` (a mission file's map is its first value)
pub fn on_same_map(dp: &DataPath, mission: &str, ext: &str, ids: &[String]) -> Option<String> {
    let map = |rel: String| {
        let text = dp.find(&format!("mission/{rel}")).and_then(|p| std::fs::read(p).ok())?;
        content::mission_header(&String::from_utf8_lossy(&text)).map(|(map, _, _)| map.to_ascii_lowercase())
    };
    let want = map(mission.to_string())?;
    ids.iter().find(|id| map(format!("{id}.{ext}")).as_deref() == Some(want.as_str())).cloned()
}

/// A campaign mission the launcher's flow is for: the campaign (its pack, folder and difficulty), the mission file, the
/// roster the mission's save holds, and the five default kits of the mission's mission.lst record
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub pack: String,
    pub folder: String,
    pub mission: String,
    pub roster: Vec<save::RosterEntry>,
    /// 0, 1 or 2: recruit, veteran, elite
    pub difficulty: u32,
    pub kits: Vec<String>,
}

/// The start of rr's state that plays a campaign mission from a plan: `campaign:play:PACK:FOLDER:MISSION`, the plan
/// file after one more `:` (`run::command_line` adds it once the launch thread has written the plan)
pub const PLAY_STATE: &str = "campaign:play:";
/// The same, the mission started in watch mode
pub const WATCH_STATE: &str = "campaign:watch:";

impl Session {
    /// The mission file's name without its extension: the mission rr plays
    pub fn stem(&self) -> String {
        Path::new(&self.mission).file_stem().map_or_else(|| self.mission.clone(), |s| s.to_string_lossy().into_owned())
    }

    /// The campaign's difficulty as rr's missions take it (any value above 1 is ELITE's)
    pub fn level(&self) -> crate::mission::Difficulty {
        use crate::mission::Difficulty;
        [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard][self.difficulty.min(2) as usize]
    }

    /// rr's state for PLAY, without the plan file; `watch`: the mission starts in watch mode
    pub fn play_state(&self, watch: bool) -> String {
        format!("{}{}:{}:{}", if watch { WATCH_STATE } else { PLAY_STATE }, self.pack, self.folder, self.mission)
    }
}

/// The mission `m` of the campaign `c` as RESUME enters it: the roster its save holds (the install at `root`, the
/// player's saves under `user_dir`). The reason when the save cannot be read (the game then enters no planning)
pub fn session(root: &Path, user_dir: &Path, c: &Campaign, m: &MissionRow) -> Result<Session, String> {
    let roots = SaveRoots::for_pack(root, &c.pack, user_dir);
    let k = save::list_campaigns(&roots).into_iter().find(|k| k.record.folder.eq_ignore_ascii_case(&c.folder)).ok_or_else(|| format!("The campaign {} is gone", c.name))?;
    let file = save::read_sav(&roots, &k, &m.file).map_err(|e| format!("The save of {} could not be read: {e}", m.file))?;
    let kits = crate::gamedata::campaign_list(root, &c.pack).and_then(|p| std::fs::read(p).ok()).and_then(|b| mission_kits(&String::from_utf8_lossy(&b), &m.file)).unwrap_or_default();
    Ok(Session { pack: c.pack.clone(), folder: c.folder.clone(), mission: m.file.clone(), roster: file.roster, difficulty: c.difficulty, kits })
}

/// The default kits of the campaign mission `mission` (a mission file, any case) in a mission.lst's text: its record's
/// last strings, one for each specialty in the specialties' order (recon, assault, demolitions, electronics, sniper)
pub fn mission_kits(text: &str, mission: &str) -> Option<Vec<String>> {
    content::default_kits(text).into_iter().find(|(m, _)| m.eq_ignore_ascii_case(mission)).map(|(_, kits)| kits.to_vec())
}

/// The intel files of the campaign missions before `mission` (a mission file, any case) in a mission.lst's text, in
/// the list's order: what a campaign mission's INTEL lists after its own file. None before the first, or for a
/// mission the campaign does not list.
pub fn earlier_intel(text: &str, mission: &str) -> Vec<String> {
    let records = content::campaign_records(text);
    let Some(at) = records.iter().position(|r| r.first().is_some_and(|m| m.eq_ignore_ascii_case(mission))) else { return Vec::new() };
    records[..at].iter().map(|r| r.get(2).cloned().unwrap_or_default()).collect()
}

/// The plan rr's planning would load for the campaign mission `stem` at `difficulty` in the pack's data path `dp`: the
/// campaign's copy `milestone` when it names this mission, else the mission's default plan (as `Planner::enter`, on the
/// pack's own files)
pub fn base_plan(dp: &DataPath, stem: &str, difficulty: crate::mission::Difficulty, milestone: &Path) -> Option<crate::plan::Plan> {
    let file = dp.roots.iter().find_map(|r| crate::util::find_path(r, "mission").and_then(|d| crate::mission::named_in(&d, stem, difficulty)))?;
    let source = crate::plan::planner::Planner::pick_source(Some(milestone), crate::mission::default_plan(&file))?;
    crate::plan::read(&source).ok()
}

/// The squad's plan for a campaign mission: its plan `base` with the roster `members`. Why when there is none
pub fn squad(base: Option<crate::plan::Plan>, members: &[crate::plan::Member], size: usize) -> Result<crate::plan::Plan, String> {
    squad_free(base, members, size, None)
}

/// `squad`, a team with men and no start given one in the zones `free` (the launcher_free_start setting)
pub fn squad_free(base: Option<crate::plan::Plan>, members: &[crate::plan::Member], size: usize, free: Option<&[crate::mission::Zone]>) -> Result<crate::plan::Plan, String> {
    if members.is_empty() {
        return Err("The roster is empty: put men on it".to_string());
    }
    let base = base.ok_or_else(|| "This mission has no plan to put your squad in".to_string())?;
    super::launch_plan::with_base_free(base, members, size, None, &super::launch_plan::no_start, free)
}

/// The custom mission type whose title names a campaign mission's map: TERRORIST HUNT's
const HUNT_TYPE: &str = "CMW_TERRORIST_HUNT";

/// What RESUME plays, as HOME says it: the last campaign listed (packs in order) that reached a mission, and the newest
/// mission it reached
pub fn resume(packs: &[(String, Vec<Campaign>)]) -> Option<(&Campaign, &MissionRow)> {
    packs.iter().flat_map(|(_, cs)| cs.iter()).rev().find_map(|c| c.missions.iter().find(|m| m.newest).map(|m| (c, m)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campaign_save::{new_campaign, write_sav, SaveFile};

    #[test]
    fn a_campaign_squad_with_a_team_the_plan_has_no_start_for_gets_one_in_a_zone() {
        let base = crate::plan::parse("a.map\nA\nA.THT\n0\nA.THT\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap();
        let man = |team: i32| crate::plan::Member { name: "M".into(), team, ..Default::default() };
        let squad = [man(0), man(2)];
        let zones = [crate::mission::Zone::new([100.0, 0.0, 100.0], [200.0, 0.0, 200.0])];
        assert!(squad_free(Some(base.clone()), &squad, 4, None).is_err(), "off: refused");
        assert!(squad_free(Some(base.clone()), &squad, 4, Some(&[])).is_err(), "no zones: refused");
        let plan = squad_free(Some(base), &squad, 4, Some(&zones)).unwrap();
        let t = plan.teams.iter().find(|t| t.number == 2).unwrap();
        assert_eq!(t.starts, vec![([150.0, 0.0, 150.0], 0)]);
    }

    #[test]
    fn a_campaign_missions_kits_are_its_records_five_in_the_specialties_order() {
        let text = "// h\n3\t// total\n2\t// campaign\n\"a.mis\"\n\"a.brf\"\n\"a.int\"\n\"a.spl\"\n\"k1\"\t\"k2\"\t\"k3\"\t\"k4\"\t\"k5\"\n\"b.mis\"\n\"b.brf\"\n\"b.int\"\n\"b.spl\"\n\"r.kit\" \"a.kit\" \"d.kit\" \"e.kit\" \"s.kit\"\n";
        assert_eq!(mission_kits(text, "B.MIS"), Some(["r.kit", "a.kit", "d.kit", "e.kit", "s.kit"].map(String::from).to_vec()), "the mission in any case");
        assert_eq!(mission_kits(text, "c.mis"), None);
    }

    #[test]
    fn a_campaign_missions_earlier_intel_is_the_records_before_its_own() {
        let text = "// h\n4\t// total\n3\t// campaign\n\"a.mis\"\n\"a.brf\"\n\"a.int\"\n\"a.spl\"\n\"k1\" \"k2\" \"k3\" \"k4\" \"k5\"\n\"b.mis\"\n\"b.brf\"\n\"b.int\"\n\"b.spl\"\n\"k1\" \"k2\" \"k3\" \"k4\" \"k5\"\n\"c.mis\"\n\"c.brf\"\n\"c.int\"\n\"c.spl\"\n\"k1\" \"k2\" \"k3\" \"k4\" \"k5\"\n";
        assert_eq!(earlier_intel(text, "C.MIS"), ["a.int", "b.int"]);
        assert!(earlier_intel(text, "a.mis").is_empty());
        assert!(earlier_intel(text, "x.mis").is_empty());
    }

    #[test]
    fn lone_wolf_and_hunt_find_the_custom_mission_on_the_campaign_missions_map() {
        let root = tempfile::tempdir().unwrap();
        let write = |rel: &str, text: &str| {
            let p = root.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write("data/mission/cl01.mis", "\"zoo\" \"x\" \"MSN\"\n");
        write("data/mission/aa_lwf.lwf", "\"mill\" \"x\" \"MSN\"\n");
        write("data/mission/cl01_lwf.lwf", "\"ZOO\" \"x\" \"MSN\"\n");
        let dp = DataPath::plain(root.path());
        let ids = ["aa_lwf", "cl01_lwf", "missing"].map(String::from);
        assert_eq!(on_same_map(&dp, "cl01.mis", "lwf", &ids).as_deref(), Some("cl01_lwf"));
        assert_eq!(on_same_map(&dp, "cl02.mis", "lwf", &ids), None, "no such campaign mission");
        assert_eq!(on_same_map(&dp, "cl01.mis", "lwf", &ids[..1]), None, "none on its map");
    }

    // A pack "Alpha" whose campaign lists cl02, cl01, cl03 in that order (not the order of their names), each with
    // its briefing and a hunt file on the same map, and the string table's names for them
    fn listed_install() -> (tempfile::TempDir, tempfile::TempDir, HashMap<String, String>) {
        let root = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        let write = |rel: &str, text: &str| {
            let p = root.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let kits = "\"k1.kit\"\t\"k2.kit\"\t\"k3.kit\"\t\"k4.kit\"\t\"k5.kit\"\n";
        let order = ["cl02", "cl01", "cl03"];
        let mut lst = format!("// h\n{}\t// total\n{}\t// campaign\n", order.len(), order.len());
        let mut strings = HashMap::new();
        for (m, (op, map)) in order.iter().zip([("M01 First", "Zoo"), ("M02 Second", "Airport"), ("M03 Third", "Mill")]) {
            let code = m.to_uppercase();
            lst += &format!("\"{m}.mis\"\n\"{m}.brf\"\n\"{m}.int\"\n\"{m}.spl\"\n{kits}");
            write(&format!("mods/Alpha/mission/{m}.mis"), &format!("\"{m}.map\"\t// Map Filename\n\"{m}\"\t// Map Directory\n\"MSN_NAME_{code}\"\t// Mission Name\n"));
            write(&format!("mods/Alpha/mission/{m}_tht.tht"), &format!("\"{m}.map\"\n\"{m}\"\n\"MSN_NAME_TERRHUNT_{code}\"\n"));
            write(&format!("mods/Alpha/text/briefing/{m}.brf"), &format!("MSN_NAME_{code}\n"));
            strings.insert(format!("MSN_NAME_{code}"), op.to_string());
            strings.insert(format!("MSN_NAME_TERRHUNT_{code}"), format!("{code} {map}"));
        }
        write("mods/Alpha/mission/mission.lst", &lst);
        write("ModsSettings.txt", "\"\\mods\\Alpha\"\n");
        (root, user, strings)
    }

    #[test]
    fn shipped_and_own_campaigns_are_both_listed_with_reached_counts() {
        let (root, user, strings) = listed_install();
        // The install's own campaign, with two missions reached
        let shipped = save::CampaignRecord { name: "RAINBOW".into(), folder: "camp0000".into(), difficulty: 2, flag: true, tail: "0".into() };
        let save_dir = root.path().join("mods/Alpha/save");
        std::fs::create_dir_all(save_dir.join("camp0000")).unwrap();
        std::fs::write(save_dir.join("camp0000.cmp"), shipped.to_text()).unwrap();
        for f in ["CL02.sav", "CL01.sav"] {
            std::fs::write(save_dir.join("camp0000").join(f), b"x").unwrap();
        }
        // The player's own, with one
        let roots = SaveRoots::for_pack(root.path(), "Alpha", user.path());
        let own = new_campaign(&roots, "TAKEDOWN", 0).unwrap();
        assert_eq!(own.stem, "camp0001", "the install's camp0000 is taken");
        let file = SaveFile { mission: "CL02.MIS".into(), campaign_file: "camp0001.cmp".into(), roster_second: 0, roster: Vec::new(), results: None };
        write_sav(&roots, &own, "cl02.mis", &file).unwrap();

        let packs = load(root.path(), user.path(), &strings);
        assert_eq!(packs.len(), 1, "{packs:?}");
        let (pack, campaigns) = &packs[0];
        assert_eq!(pack, "Alpha");
        let summary: Vec<(&str, &str, u32, bool, usize, usize)> = campaigns.iter().map(|c| (c.name.as_str(), c.folder.as_str(), c.difficulty, c.shipped, c.reached, c.total)).collect();
        assert_eq!(summary, [("RAINBOW", "camp0000", 2, true, 2, 3), ("TAKEDOWN", "camp0001", 0, false, 1, 3)]);
        assert!(campaigns.iter().all(|c| c.pack == "Alpha"));
        // The newest mission each reached
        let newest = |c: &Campaign| c.missions.iter().position(|m| m.newest);
        assert_eq!(newest(&campaigns[0]), Some(1));
        assert_eq!(newest(&campaigns[1]), Some(0));
        let lit: Vec<bool> = campaigns[0].missions.iter().map(|m| m.reached).collect();
        assert_eq!(lit, [true, true, false]);
    }

    #[test]
    fn a_built_in_packs_campaign_is_its_own_list_with_a_listed_campaign_mod_on() {
        let (root, user, strings) = listed_install();
        // Rainbow Six has its own one-mission list; the listed mod Alpha's list is searched before it
        let kits = "\"k1.kit\"\t\"k2.kit\"\t\"k3.kit\"\t\"k4.kit\"\t\"k5.kit\"\n";
        let lst = format!("// h\n1\t// total\n1\t// campaign\n\"rs01.mis\"\n\"rs01.brf\"\n\"rs01.int\"\n\"rs01.spl\"\n{kits}");
        std::fs::create_dir_all(root.path().join("mods/Rainbow Six/mission")).unwrap();
        std::fs::write(root.path().join("mods/Rainbow Six/mission/mission.lst"), lst).unwrap();
        let roots = SaveRoots::for_pack(root.path(), "Rainbow Six", user.path());
        new_campaign(&roots, "RAINBOW", 1).unwrap();
        let packs = load(root.path(), user.path(), &strings);
        let rs = packs.iter().find(|(p, _)| p == "Rainbow Six").expect("Rainbow Six is a pack");
        let files: Vec<&str> = rs.1[0].missions.iter().map(|m| m.file.as_str()).collect();
        assert_eq!(files, ["rs01.mis"], "Rainbow Six's own campaign");
    }

    #[test]
    fn missions_follow_the_list_order_not_the_name_order() {
        let (root, user, strings) = listed_install();
        let roots = SaveRoots::for_pack(root.path(), "Alpha", user.path());
        new_campaign(&roots, "RAINBOW", 1).unwrap();
        let packs = load(root.path(), user.path(), &strings);
        let c = &packs[0].1[0];
        let files: Vec<(&str, &str)> = c.missions.iter().map(|m| (m.file.as_str(), m.brf.as_str())).collect();
        assert_eq!(files, [("cl02.mis", "cl02.brf"), ("cl01.mis", "cl01.brf"), ("cl03.mis", "cl03.brf")]);
        // Each row: the map's name from its hunt title, the game from the title's code, the campaign mission's own name
        let names: Vec<(&str, &str, &str)> = c.missions.iter().map(|m| (m.name.map.as_str(), m.name.game.as_str(), m.name.op.as_str())).collect();
        assert_eq!(names, [("Zoo", "Rainbow Six", "M01 First"), ("Airport", "Rainbow Six", "M02 Second"), ("Mill", "Rainbow Six", "M03 Third")]);
        assert!(c.missions.iter().all(|m| !m.reached && !m.newest), "a new campaign with no save reached nothing");
        assert_eq!((c.reached, c.total, c.shipped), (0, 3, false));
    }

    #[test]
    fn a_pack_with_no_campaign_is_listed_empty_and_a_mission_with_no_hunt_file_has_no_map_name() {
        let (root, user, strings) = listed_install();
        std::fs::remove_file(root.path().join("mods/Alpha/mission/cl01_tht.tht")).unwrap();
        let packs = load(root.path(), user.path(), &strings);
        assert_eq!(packs, vec![("Alpha".to_string(), Vec::new())]);
        let roots = SaveRoots::for_pack(root.path(), "Alpha", user.path());
        new_campaign(&roots, "RAINBOW", 1).unwrap();
        let packs = load(root.path(), user.path(), &strings);
        let m = &packs[0].1[0].missions[1];
        assert_eq!((m.file.as_str(), m.name.map.as_str(), m.name.op.as_str()), ("cl01.mis", "", "M02 Second"));
    }

    #[test]
    fn resume_is_the_newest_mission_of_the_last_campaign_that_reached_one() {
        let (root, user, strings) = listed_install();
        let roots = SaveRoots::for_pack(root.path(), "Alpha", user.path());
        let c = new_campaign(&roots, "Steel", 1).unwrap();
        assert_eq!(resume(&load(root.path(), user.path(), &strings)), None, "a campaign that reached nothing");
        for m in ["cl02.mis", "cl01.mis"] {
            let file = SaveFile { mission: m.to_uppercase(), campaign_file: format!("{}.cmp", c.stem), roster_second: 0, roster: Vec::new(), results: None };
            write_sav(&roots, &c, m, &file).unwrap();
        }
        new_campaign(&roots, "Zed", 0).unwrap();
        let packs = load(root.path(), user.path(), &strings);
        let (campaign, mission) = resume(&packs).expect("Steel reached two");
        assert_eq!((campaign.name.as_str(), mission.file.as_str(), mission.name.op.as_str()), ("Steel", "cl01.mis", "M02 Second"), "the later in the list's order, not by name");
    }
}
