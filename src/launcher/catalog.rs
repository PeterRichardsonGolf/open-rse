//! What can be played: the custom-mission lists by mission type and the training courses, taken
//! from `shell::content::Content`, the same lists the in-game shell shows.

use std::collections::HashMap;
use std::path::Path;
use crate::datapath::DataPath;
use crate::shell::content::{Content, Entry};
use super::library::Install;
use super::run::ViewerSpec;

mod later;

/// A kind of mission the launcher offers, in the custom-mission list's order, then training
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Assault,
    LoneWolf,
    TerroristHunt,
    HostageRescue,
    Defend,
    Recon,
    Training,
    Later,
}

impl Mode {
    /// The custom-mission types in `content::mission_types` order
    pub const CUSTOM: [Mode; 6] = [Mode::Assault, Mode::LoneWolf, Mode::TerroristHunt, Mode::HostageRescue, Mode::Defend, Mode::Recon];

    /// Whether the mode takes a number of terrorists instead of the mission's own (the type's `terrorists` flag)
    pub fn takes_terrorists(self, exe: &crate::exe_tables::ExeTables) -> bool {
        Mode::CUSTOM.iter().position(|m| *m == self).is_some_and(|i| exe.mission_types().get(i).is_some_and(|t| t.terrorists))
    }
}

/// One mission the launcher can start
#[derive(Clone, Debug, PartialEq)]
pub struct MissionRef {
    /// The mission file's name without extension, as `rr --mission` takes it
    pub id: String,
    /// The name the game's lists show
    pub title: String,
    pub mode: Mode,
    /// The briefing's first picture, a bitmap name without extension, when the mission has one
    pub picture: Option<String>,
    pub viewer: Option<ViewerSpec>,
}

/// Everything the launcher lists
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    /// Each custom-mission type with its missions, in the game's order and sorting
    pub custom: Vec<(Mode, Vec<MissionRef>)>,
    /// The training groups' names with their courses
    pub training: Vec<(String, Vec<MissionRef>)>,
    /// A later game's packs with their missions
    pub later: Vec<(String, Vec<MissionRef>)>,
    /// The training courses whose file in the mission list is a plan (`.pln`), by lower-case name: they start at once,
    /// where a course with a mission file opens the planning pages
    pub plan_courses: std::collections::HashSet<String>,
    /// The added hunts, on the maps that have a Lone Wolf mission and no Terrorist Hunt
    pub extra_hunts: Vec<MissionRef>,
    /// Whether they are on the Terrorist Hunt list now
    extras_listed: bool,
}

/// The training courses of a mission list whose file is a plan (`.pln`, any case), by lower-case name without extension
pub fn plan_courses(lst: &str) -> std::collections::HashSet<String> {
    crate::shell::content::tutorial_groups(lst)
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let p = std::path::Path::new(&f);
            let plan = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln"));
            plan.then(|| p.file_stem().map(|s| s.to_string_lossy().to_lowercase())).flatten()
        })
        .collect()
}

impl Catalog {
    /// The catalog from the game's data and its string table
    pub fn load(dp: &DataPath, strings: &HashMap<String, String>) -> Catalog {
        Catalog::load_with(dp, strings, &crate::exe_tables::for_root(&dp.root))
    }

    /// `load` with the program's tables given
    pub fn load_with(dp: &DataPath, strings: &HashMap<String, String>, exe: &crate::exe_tables::ExeTables) -> Catalog {
        Catalog::load_placing(dp, strings, exe, &crate::mission::has_hunt_places)
    }

    /// `load_with`, `places` saying whether a level (its map file) has places for a hunt's terrorists
    fn load_placing(dp: &DataPath, strings: &HashMap<String, String>, exe: &crate::exe_tables::ExeTables, places: &dyn Fn(&Path) -> bool) -> Catalog {
        let content = Content::load_with(dp, strings, exe);
        let to_ref = |mode: Mode, e: &Entry| MissionRef {
            id: e.mission.clone(),
            title: e.name.clone(),
            mode,
            picture: e.picture.clone(),
            viewer: None,
        };
        let custom = Mode::CUSTOM.iter().zip(content.levels.iter()).map(|(m, list)| (*m, list.iter().map(|e| to_ref(*m, e)).collect())).collect();
        let training = content.training.iter().map(|g| (g.name.clone(), g.courses.iter().map(|e| to_ref(Mode::Training, e)).collect())).collect();
        let lst = dp.find("mission/mission.lst").and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let lone = Mode::CUSTOM.iter().position(|m| *m == Mode::LoneWolf).and_then(|at| content.levels.get(at));
        let extra_hunts = lone.map(|l| Content::extra_hunts(dp, l, places).iter().map(|e| to_ref(Mode::TerroristHunt, e)).collect()).unwrap_or_default();
        Catalog { custom, training, plan_courses: plan_courses(&lst), extra_hunts, ..Catalog::default() }
    }

    /// Puts the added hunts on the Terrorist Hunt list, or takes them off it (the setting `hunt_extra_maps`)
    pub fn set_extra_hunts(&mut self, on: bool) {
        if self.extras_listed == on {
            return;
        }
        self.extras_listed = on;
        let Some((_, hunts)) = self.custom.iter_mut().find(|(m, _)| *m == Mode::TerroristHunt) else { return };
        hunts.retain(|m| !self.extra_hunts.iter().any(|x| x.id == m.id));
        if on {
            hunts.extend(self.extra_hunts.iter().cloned());
            hunts.sort_by_key(|m| m.title.to_lowercase());
        }
    }

    pub fn load_later(install: &Install) -> Catalog {
        Catalog { later: later::groups(install), ..Catalog::default() }
    }

    pub fn groups(&self, mode: Mode) -> &[(String, Vec<MissionRef>)] {
        match mode {
            Mode::Training => &self.training,
            Mode::Later => &self.later,
            _ => &[],
        }
    }

    /// The missions of `mode` (empty when it has none)
    pub fn of(&self, mode: Mode) -> Vec<&MissionRef> {
        if matches!(mode, Mode::Training | Mode::Later) {
            return self.groups(mode).iter().flat_map(|(_, l)| l.iter()).collect();
        }
        self.custom.iter().filter(|(m, _)| *m == mode).flat_map(|(_, l)| l.iter()).collect()
    }

    /// Whether the mission `id` belongs to the mission type `mode`
    pub fn pick_matches_mode(&self, id: &str, mode: Mode) -> bool {
        self.of(mode).iter().any(|m| m.id == id)
    }

    /// The courses of the training skill set at `set` (empty when there is no such set)
    pub fn courses(&self, set: usize) -> Vec<&MissionRef> {
        self.group(Mode::Training, set)
    }

    pub fn group(&self, mode: Mode, set: usize) -> Vec<&MissionRef> {
        self.groups(mode).get(set).map(|(_, l)| l.iter().collect()).unwrap_or_default()
    }

    /// Whether the training course `id` is a plan that starts at once (not a mission file that opens the planning pages)
    pub fn plays_at_once(&self, id: &str) -> bool {
        self.plan_courses.contains(&id.to_lowercase())
    }

    /// The training skill set that holds the course `id`
    pub fn set_of(&self, id: &str) -> Option<usize> {
        [Mode::Training, Mode::Later].into_iter().find_map(|mode| {
            self.groups(mode).iter().position(|(_, l)| l.iter().any(|m| m.id == id))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_campaign_order_and_map_paths_come_from_the_pack() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("Data/Shell/IKE.RES", "");
        write("Data/Textures/one.rsb", "");
        write("Mods/Origmiss/CommandMaps/one.rsb", "");
        write("Mods/Origmiss/ModsCont.txt", "NAME \"Example pack\"\n");
        write("Mods/Origmiss/Missions/Campaign.xml",
            "<Campaign><Mission><Filename>B.MIS</Filename></Mission><Mission><Filename>a.mis</Filename></Mission></Campaign>");
        let mission = "<MissionFile><Shell><Name>Briefing name</Name><Environment>level.ENV</Environment></Shell></MissionFile>";
        for name in ["b.mis", "a.mis", "extra.mis"] {
            write(&format!("Mods/Origmiss/Missions/{name}"), mission);
        }
        write("Mods/Origmiss/Map/Zone/level.env",
            r"<EnvironmentFile><MapFileName>ZONE\LEVEL.MAP</MapFileName></EnvironmentFile>");
        write("Mods/Origmiss/Map/Zone/level.map", "");
        let install = crate::launcher::library::scan(root).pop().unwrap();
        let catalog = Catalog::load_later(&install);
        let groups = catalog.groups(Mode::Later);
        assert_eq!(groups[0].0, "Example pack — Campaign");
        assert_eq!(groups[0].1.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["Origmiss/b", "Origmiss/a"]);
        assert_eq!(groups[1].1[0].id, "Origmiss/extra");
        let first = &groups[0].1[0];
        assert_eq!(first.title, "Briefing name");
        assert_eq!(first.viewer.as_ref().unwrap().map, root.join("Mods/Origmiss/Map/Zone/level.map"));
    }

    #[test]
    fn later_installed_catalogs() {
        for var in ["RR_RSE_GR_DATA", "RR_RSE_SOAF_DATA"] {
            let Some(root) = std::env::var_os(var) else {
                eprintln!("SKIPPED: {var} is unset");
                continue;
            };
            let install = crate::launcher::library::scan(Path::new(&root)).pop().unwrap();
            let catalog = Catalog::load_later(&install);
            let groups = catalog.groups(Mode::Later);
            assert!(groups.iter().any(|(name, items)| name.ends_with(" — Campaign") && !items.is_empty()));
            for (name, items) in groups {
                let maps = items.iter().filter(|item| item.viewer.is_some()).count();
                println!("{var}: {name}: {} missions, {maps} maps", items.len());
                assert!(!items.is_empty());
            }
        }
    }

    #[test]
    fn a_mission_without_plan_or_picture_still_lists() {
        let dir = tempfile::tempdir().unwrap();
        let dp = DataPath::plain(dir.path());
        let mission = dp.roots[0].join("mission");
        let map = dp.roots[0].join("map").join("tst");
        std::fs::create_dir_all(&mission).unwrap();
        std::fs::create_dir_all(&map).unwrap();
        std::fs::write(map.join("tst.map"), b"").unwrap();
        std::fs::write(mission.join("TST_THT.tht"), "\"tst.map\"\n\"tst\"\n\"TST_NAME\"\n").unwrap();
        let strings = HashMap::from([("TST_NAME".to_string(), "Test Level".to_string())]);
        let exe = crate::exe_tables::ExeTables::none_for(true);
        let c = Catalog::load_with(&dp, &strings, &exe);
        let hunts = c.of(Mode::TerroristHunt);
        assert_eq!(hunts.len(), 1, "{c:?}");
        assert_eq!(hunts[0].id, "TST_THT");
        assert_eq!(hunts[0].title, "Test Level");
        assert_eq!(hunts[0].picture, None);
        assert!(Mode::TerroristHunt.takes_terrorists(&exe) && !Mode::Assault.takes_terrorists(&exe));
    }

    #[test]
    fn a_map_with_only_a_lone_wolf_mission_gets_a_hunt_when_the_setting_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let dp = DataPath::plain(dir.path());
        let mission = dp.roots[0].join("mission");
        std::fs::create_dir_all(&mission).unwrap();
        for map in ["alone", "both", "nostart", "noterr", "nopoint"] {
            let folder = dp.roots[0].join("map").join(map);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("{map}.map")), b"").unwrap();
            let random = if map == "noterr" { "" } else { "\"Random1Team\" \"a.ter\" \"a.kit\"\n" };
            let zones = if map == "nostart" { "0 // Number of Insertion Zones\n" } else { "1 // Number of Insertion Zones\n0 0 0\n10 10 10\n" };
            let text = format!("\"{map}.map\"\n\"{map}\"\n\"{map}_NAME\"\nBeginTeams\n{random}EndTeams\n{zones}");
            std::fs::write(mission.join(format!("{map}_lwf.lwf")), &text).unwrap();
            if map == "both" {
                std::fs::write(mission.join("both_tht.tht"), &text).unwrap();
            }
        }
        let exe = crate::exe_tables::ExeTables::none_for(true);
        // A graph with no point a hunt's terrorist can start at (its areas have no links)
        let places = |map: &Path| !map.ends_with("nopoint.map");
        let mut c = Catalog::load_placing(&dp, &HashMap::new(), &exe, &places);
        let hunts = |c: &Catalog| c.of(Mode::TerroristHunt).iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        assert_eq!(hunts(&c), ["both_tht"]);
        c.set_extra_hunts(true);
        assert_eq!(hunts(&c), ["alone_lwf_tht", "both_tht", "noterr_lwf_tht"], "no terrorist of its own: a hunt's are borrowed");
        assert_eq!(c.of(Mode::TerroristHunt)[0].title, "alone_NAME", "the map's own name");
        c.set_extra_hunts(true);
        assert_eq!(hunts(&c).len(), 3, "once");
        c.set_extra_hunts(false);
        assert_eq!(hunts(&c), ["both_tht"]);
        assert_eq!(c.of(Mode::LoneWolf).len(), 5);
    }

    #[test]
    fn a_level_is_listed_once_whatever_the_case_of_its_file_or_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let dp = DataPath::plain(dir.path());
        let mission = dp.roots[0].join("mission");
        let map = dp.roots[0].join("map").join("tst");
        std::fs::create_dir_all(&mission).unwrap();
        std::fs::create_dir_all(&map).unwrap();
        std::fs::write(map.join("tst.map"), b"").unwrap();
        // One file in two spellings, as data/mission holds BO_*_MUL.mis and bo_*_mul.mis
        std::fs::write(mission.join("BO_X_LWF.lwf"), "\"tst.map\"\n\"tst\"\n\"X_NAME\"\n").unwrap();
        std::fs::write(mission.join("bo_x_lwf.lwf"), "\"tst.map\"\n\"tst\"\n\"X_NAME\"\n").unwrap();
        // Two files whose names differ only in case
        std::fs::write(mission.join("A1_LWF.lwf"), "\"tst.map\"\n\"tst\"\n\"A1_NAME\"\n").unwrap();
        std::fs::write(mission.join("MP_A2_LWF.lwf"), "\"tst.map\"\n\"tst\"\n\"A2_NAME\"\n").unwrap();
        let strings = HashMap::from([("X_NAME".to_string(), "Arena".to_string()), ("A1_NAME".to_string(), "Docks".to_string()), ("A2_NAME".to_string(), "DOCKS".to_string())]);
        let exe = crate::exe_tables::ExeTables::none_for(true);
        let c = Catalog::load_with(&dp, &strings, &exe);
        let titles: Vec<String> = c.of(Mode::LoneWolf).iter().map(|m| m.title.to_lowercase()).collect();
        assert_eq!(titles, ["arena", "docks"], "one level a name, in counts and lists");
        // Of two names that differ only in case, the single-player file stays, whatever the byte order of the names
        assert!(c.of(Mode::LoneWolf).iter().any(|m| m.id == "A1_LWF"), "{:?}", c.of(Mode::LoneWolf));
    }

    #[test]
    fn the_training_courses_come_in_their_skill_sets() {
        let course = |id: &str| MissionRef { id: id.into(), title: id.into(), mode: Mode::Training, picture: None, viewer: None };
        let c = Catalog { training: vec![("Fire".into(), vec![course("a"), course("b")]), ("Rooms".into(), vec![course("c")])], ..Catalog::default() };
        assert_eq!(c.courses(0).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(c.courses(1).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["c"]);
        assert!(c.courses(2).is_empty());
        assert_eq!((c.set_of("c"), c.set_of("a"), c.set_of("zz")), (Some(1), Some(0), None));
    }

    #[test]
    fn a_course_listed_as_a_plan_plays_at_once_and_one_listed_as_a_mission_does_not() {
        let lst = "// h\n2\n0\n3\n2\n2\n\"m00_fm_one.pln\"\n\"x\"\n\"\"\n\"y\"\n\"a\" \"b\" \"c\" \"d\" \"e\"\n\"M00_FM_Two.PLN\"\n\"x\"\n\"\"\n\"y\"\n\"a\" \"b\" \"c\" \"d\" \"e\"\n1\n\"m00_ot_three.mis\"\n\"x\"\n\"\"\n\"y\"\n\"a\" \"b\" \"c\" \"d\" \"e\"\n";
        let set = plan_courses(lst);
        assert_eq!(set.len(), 2, "{set:?}");
        let c = Catalog { plan_courses: set, ..Catalog::default() };
        assert!(c.plays_at_once("m00_fm_one"));
        assert!(c.plays_at_once("m00_fm_two"), "any case");
        assert!(!c.plays_at_once("m00_ot_three"), "a mission file opens the planning pages");
        assert!(!c.plays_at_once("nope"));
    }

    #[test]
    fn the_skill_sets_equal_the_games() {
        if !Path::new("data/mission/mission.lst").exists() {
            return;
        }
        let dp = DataPath::plain(Path::new("."));
        let tables = crate::shell::tables::Tables::load(&dp);
        let c = Catalog::load(&dp, &tables.strings);
        let sets: Vec<usize> = c.training.iter().map(|(_, l)| l.len()).collect();
        assert_eq!(sets, [5, 3, 6, 5], "{:?}", c.training.iter().map(|(n, _)| n).collect::<Vec<_>>());
        // Of the courses, those with a mission file open the planning pages; the rest are plans that start at once
        let at_once = c.training.iter().flat_map(|(_, l)| l).filter(|m| c.plays_at_once(&m.id)).count();
        assert_eq!(at_once, 14);
    }

    #[test]
    fn the_custom_lists_equal_the_originals() {
        if !Path::new("data/mission/mission.lst").exists() {
            return;
        }
        let dp = DataPath::plain(Path::new("."));
        let tables = crate::shell::tables::Tables::load(&dp);
        let c = Catalog::load(&dp, &tables.strings);
        let counts: Vec<(Mode, usize)> = c.custom.iter().map(|(m, l)| (*m, l.len())).collect();
        assert_eq!(counts, vec![(Mode::Assault, 65), (Mode::LoneWolf, 120), (Mode::TerroristHunt, 120), (Mode::HostageRescue, 53), (Mode::Defend, 23), (Mode::Recon, 29)]);
    }

    #[test]
    fn a_pick_belongs_to_its_own_mission_type_only() {
        let m = |id: &str, mode| MissionRef { id: id.to_string(), title: id.to_string(), mode, picture: None, viewer: None };
        let c = Catalog { custom: vec![(Mode::Assault, vec![m("a1", Mode::Assault)]), (Mode::Recon, vec![m("r1", Mode::Recon)])], ..Catalog::default() };
        assert!(c.pick_matches_mode("a1", Mode::Assault));
        assert!(!c.pick_matches_mode("a1", Mode::Recon));
        assert!(!c.pick_matches_mode("nothing", Mode::Assault));
    }
}
