//! What the shell's lists hold, from the game's data: the training skill sets and courses
//! (`mission/mission.lst`), the custom mission's levels by mission type (the mission folder's
//! files of that type), and the briefing picture shown for each.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::datapath::DataPath;

/// One mission a list offers: the name `rr --mission` takes, the text shown, and its picture
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub mission: String,
    pub name: String,
    pub picture: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub courses: Vec<Entry>,
}

/// The custom mission's types, in the original's list order (as the retail screen lists them),
/// each with its string key, the extension of its mission files, and whether it takes a number
/// of terrorists (CMW_TERRORISTS_HELP: Lone Wolf and Terrorist Hunt)
pub const MISSION_TYPES: [(&str, &str, bool); 6] = [
    ("CMW_ASSAULT", "asl", false),
    ("CMW_LONE_WOLF", "lwf", true),
    ("CMW_TERRORIST_HUNT", "tht", true),
    ("CMW_HOSTAGE_RESCUE", "hrc", false),
    ("CMW_DEFEND", "def", false),
    ("CMW_RECON", "rcn", false),
];

/// The difficulty list's keys, with the difficulty `rr --difficulty` takes
pub const DIFFICULTIES: [(&str, &str); 3] = [("CMW_RECRUIT", "easy"), ("CMW_VETERAN", "medium"), ("CMW_ELITE", "hard")];

/// The tutorial groups' names, by their place in mission.lst (the string table lists them in this
/// order: assumed that the group's number picks its key)
pub const TUTORIAL_GROUPS: [&str; 6] = [
    "TUT_GRP_FIRE_AND_MOVEMENT",
    "TUT_GRP_ROOM_CLEARING",
    "TUT_GRP_HOSTAGE_RESCUE",
    "TUT_GRP_OPEN_TRAINING",
    "TUT_GRP_TERRORIST_HUNT",
    "TUT_GRP_LONE_WOLF",
];

/// The numbers and quoted strings of a listing file, in order, comments left out
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("");
        let mut rest = line;
        while let Some(start) = rest.find(|c: char| c == '"' || c.is_ascii_digit()) {
            let tail = &rest[start..];
            if let Some(body) = tail.strip_prefix('"') {
                let end = body.find('"').unwrap_or(body.len());
                out.push(format!("\"{}", &body[..end]));
                rest = body.get(end + 1..).unwrap_or("");
            } else {
                let end = tail.find(|c: char| !c.is_ascii_digit()).unwrap_or(tail.len());
                out.push(tail[..end].to_string());
                rest = &tail[end..];
            }
        }
    }
    out
}

/// The tutorial groups of a mission.lst: each a list of mission files (`.pln` or `.mis`). The
/// layout: all missions, the campaign's count and its missions (9 strings each), the tutorials'
/// count, the groups' count, then each group's count and its missions (9 strings each).
pub fn tutorial_groups(text: &str) -> Vec<Vec<String>> {
    let t = tokens(text);
    let num = |i: usize| t.get(i).and_then(|s| s.parse::<usize>().ok());
    let mut at = 1;
    let Some(campaign) = num(at) else { return Vec::new() };
    at += 1 + campaign * 9;
    // The tutorials' count, then the groups'
    let Some(groups) = num(at + 1) else { return Vec::new() };
    at += 2;
    let mut out = Vec::new();
    for _ in 0..groups {
        let Some(n) = num(at) else { break };
        at += 1;
        let files: Vec<String> = (0..n).filter_map(|k| t.get(at + k * 9).map(|s| s.trim_start_matches('"').to_string())).collect();
        at += n * 9;
        out.push(files);
    }
    out
}

/// The first three quoted values of a mission file: its map, the map's folder, its name key
pub fn mission_header(text: &str) -> Option<(String, String, String)> {
    let mut q = text.lines().filter(|l| l.trim_start().starts_with('"')).filter_map(|l| l.split('"').nth(1));
    Some((q.next()?.to_string(), q.next()?.to_string(), q.next()?.to_string()))
}

/// The first "mission specific bitmap" of a briefing file, without its extension
pub fn briefing_picture(text: &str) -> Option<String> {
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        if l.contains("number of mission specific bitmaps") {
            let n: usize = l.split_whitespace().next()?.parse().ok()?;
            if n == 0 {
                return None;
            }
            let pic = lines.find_map(|l| l.split('"').nth(1).map(str::to_string))?;
            return Some(Path::new(&pic).file_stem()?.to_string_lossy().into_owned());
        }
    }
    None
}

fn read(path: &Path) -> String {
    std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// The mission files of the data path's mission folders, by lower-case name (a mod's first)
fn mission_files(dp: &DataPath) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    for root in &dp.roots {
        let Some(dir) = crate::util::find_path(root, "mission") else { continue };
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            out.entry(e.file_name().to_string_lossy().to_lowercase()).or_insert(e.path());
        }
    }
    out
}

fn picture(dp: &DataPath, stem: &str) -> Option<String> {
    dp.find(&format!("text/briefing/{stem}.brf")).and_then(|p| briefing_picture(&read(&p)))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub training: Vec<Group>,
    /// By mission type (the place in MISSION_TYPES): the levels, sorted by the name shown
    pub levels: Vec<Vec<Entry>>,
}

impl Content {
    pub fn load(dp: &DataPath, strings: &HashMap<String, String>) -> Content {
        let files = mission_files(dp);
        let named = |stem: &str| -> Option<(String, String)> {
            let path = files.get(&format!("{}.mis", stem.to_lowercase()))?;
            let (_, _, key) = mission_header(&read(path))?;
            Some((key.clone(), strings.get(&key).cloned().unwrap_or(key)))
        };
        let lst = dp.find("mission/mission.lst").map(|p| read(&p)).unwrap_or_default();
        let training = tutorial_groups(&lst).into_iter().enumerate().map(|(g, list)| Group {
            name: TUTORIAL_GROUPS.get(g).map(|k| strings.get(*k).cloned().unwrap_or_else(|| k.to_string())).unwrap_or_default(),
            courses: list.iter().filter_map(|f| {
                let stem = Path::new(f).file_stem()?.to_string_lossy().into_owned();
                let (_, name) = named(&stem)?;
                Some(Entry { picture: picture(dp, &stem), mission: stem, name })
            }).collect(),
        }).collect();
        let levels = MISSION_TYPES.iter().map(|(_, ext, _)| {
            let mut out: Vec<Entry> = files.iter().filter(|(n, _)| n.ends_with(&format!(".{ext}"))).filter_map(|(_, path)| {
                let (_, _, key) = mission_header(&read(path))?;
                // A mission whose name the string table lacks is left out (the
                // original lists missions by their names)
                let name = strings.get(&key)?.trim().to_string();
                let stem = path.file_stem()?.to_string_lossy().into_owned();
                // It must be playable: its level has to be in the data
                crate::mission::map_of(path).is_some().then(|| Entry { picture: picture(dp, &stem), mission: stem, name })
            }).collect();
            out.sort_by(|a, b| a.name.cmp(&b.name));
            out.dedup_by(|a, b| a.name == b.name);
            out
        }).collect();
        Content { training, levels }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tutorial_groups_of_a_mission_list() {
        let text = "// header\n2\t\t// total\n\n1\t// campaign\n\"a.mis\"\n\"a.brf\"\n\"a.int\"\n\"a.spl\"\n\"k1.kit\"\t\"k2.kit\"\t\"k3.kit\"\t\"k4.kit\"\t\"k5.kit\"\n\n3\t// tutorials\n2\t// groups\n\n2\t// first\n\"m00_fm_one.pln\"\n\"m00_fm_one.brf\"\n\"\"\n\"test.spl\"\n\"a\" \"b\" \"c\" \"d\" \"e\"\n\"m00_fm_two.pln\"\n\"x\"\n\"\"\n\"y\"\n\"a\" \"b\" \"c\" \"d\" \"e\"\n1\n\"m00_ot_three.mis\"\n\"x\"\n\"\"\n\"y\"\n\"a\" \"b\" \"c\" \"d\" \"e\"\n0 // tht\n";
        assert_eq!(tutorial_groups(text), vec![vec!["m00_fm_one.pln".to_string(), "m00_fm_two.pln".to_string()], vec!["m00_ot_three.mis".to_string()]]);
    }

    #[test]
    fn a_missions_header_and_its_briefing_picture() {
        let mis = "//---\n\"range.map\"\t// Map Filename\n\"M00\"\t// Map Directory\n\"MSN_NAME_FM_SHOOTING_RANGE_1\"\t// Mission Name\n";
        assert_eq!(mission_header(mis), Some(("range.map".to_string(), "M00".to_string(), "MSN_NAME_FM_SHOOTING_RANGE_1".to_string())));
        let brf = "MSN_NAME\n\n1\t\t\t\t\t// number of mission specific bitmaps\n\"m00_Fire_briefing_video01.bmp\"\t\t\t// mission specific bitmap\n";
        assert_eq!(briefing_picture(brf).as_deref(), Some("m00_Fire_briefing_video01"));
        assert_eq!(briefing_picture("0 // number of mission specific bitmaps\n"), None);
    }

    #[test]
    fn the_games_training_has_its_four_skill_sets() {
        if !Path::new("data/mission/mission.lst").exists() {
            return;
        }
        let dp = DataPath::plain(Path::new("."));
        let tables = super::super::tables::Tables::load(&dp);
        let c = Content::load(&dp, &tables.strings);
        let names: Vec<&str> = c.training.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Fire & Movement", "Room Clearing", "Hostage Rescue", "Open Training"]);
        let fm: Vec<&str> = c.training[0].courses.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(fm, ["Shooting Range I", "Shooting Range II", "Obstacle Course", "Grenade Practice", "Door Breaching"]);
        assert_eq!(c.training[0].courses[0].mission, "m00_fm_shooting_range_1");
        // Terrorist Hunt: the retail list begins with BT01 Japanese Embassy
        assert_eq!(c.levels[2].first().map(|e| e.name.as_str()), Some("BT01 Japanese Embassy"));
    }
}
