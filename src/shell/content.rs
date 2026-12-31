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
    /// For each course, whether mission.lst lists it as a mission (`.mis`), which opens planning, and not as a plan
    pub planned: Vec<bool>,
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

pub use crate::exe_tables::MissionType;

/// The custom mission types of the game the engine reads, in the program's list order (a view of
/// the tables read for the install, as a slice)
pub struct MissionTypes(std::sync::Arc<crate::exe_tables::ExeTables>);

impl std::ops::Deref for MissionTypes {
    type Target = [MissionType];

    fn deref(&self) -> &[MissionType] {
        self.0.mission_types()
    }
}

pub fn mission_types() -> MissionTypes {
    MissionTypes(crate::exe_tables::current())
}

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

/// The strings a mission takes in mission.lst: its mission, briefing, intel and splash files, then
/// five default kit files
const MISSION_STRINGS: usize = 9;

/// The tutorial groups of a mission.lst: each a list of mission files (`.pln` or `.mis`). The
/// layout: all missions, the campaign's count and its missions (9 strings each), the tutorials'
/// count, the groups' count, then each group's count and its missions (9 strings each).
pub fn tutorial_groups(text: &str) -> Vec<Vec<String>> {
    let t = tokens(text);
    let num = |i: usize| t.get(i).and_then(|s| s.parse::<usize>().ok());
    let mut at = 1;
    let Some(campaign) = num(at) else { return Vec::new() };
    at += 1 + campaign * MISSION_STRINGS;
    // The tutorials' count, then the groups'
    let Some(groups) = num(at + 1) else { return Vec::new() };
    at += 2;
    let mut out = Vec::new();
    for _ in 0..groups {
        let Some(n) = num(at) else { break };
        at += 1;
        let files: Vec<String> = (0..n).filter_map(|k| t.get(at + k * MISSION_STRINGS).map(|s| s.trim_start_matches('"').to_string())).collect();
        at += n * MISSION_STRINGS;
        out.push(files);
    }
    out
}

/// The campaign's missions of a mission.lst: each one's mission file and briefing file, in the
/// file's order (the layout `tutorial_groups` reads: the count of all, the campaign's count, then
/// a mission's strings each)
pub fn campaign_missions(text: &str) -> Vec<(String, String)> {
    let t = tokens(text);
    let Some(count) = t.get(1).and_then(|s| s.parse::<usize>().ok()) else { return Vec::new() };
    let plain = |s: Option<&String>| s.map(|s| s.trim_start_matches('"').to_string()).unwrap_or_default();
    (0..count).map(|k| (plain(t.get(2 + k * MISSION_STRINGS)), plain(t.get(2 + k * MISSION_STRINGS + 1)))).filter(|(m, _)| !m.is_empty()).collect()
}

/// Each campaign mission's record of a mission.lst, in the file's order: its mission, briefing, intel and splash files,
/// then its default kit files (recon, assault, demolitions, electronics, sniper, as the file's header names them)
pub fn campaign_records(text: &str) -> Vec<Vec<String>> {
    let t = tokens(text);
    let Some(count) = t.get(1).and_then(|s| s.parse::<usize>().ok()) else { return Vec::new() };
    let plain = |i: usize| t.get(i).map(|s| s.trim_start_matches('"').to_string()).unwrap_or_default();
    (0..count).map(|k| (0..MISSION_STRINGS).map(|i| plain(2 + k * MISSION_STRINGS + i)).collect()).collect()
}

/// The intel files of the campaign missions before `mission` (a mission file, any case) in a mission.lst's text, in
/// the list's order: what a campaign mission's INTEL lists after its own file. None before the first, or for a
/// mission the campaign does not list.
pub fn earlier_intel(text: &str, mission: &str) -> Vec<String> {
    let records = campaign_records(text);
    let Some(at) = records.iter().position(|r| r.first().is_some_and(|m| m.eq_ignore_ascii_case(mission))) else { return Vec::new() };
    records[..at].iter().map(|r| r.get(2).cloned().unwrap_or_default()).collect()
}

/// The record of the mission file `file` in a mission.lst: its briefing and its five kit files. None for a record
/// that is cut off, whose places hold the next one's strings
fn record(lst: &str, file: &str) -> Option<(String, [String; 5])> {
    let t = tokens(lst);
    let at = t.iter().position(|s| s.strip_prefix('"').is_some_and(|s| s.eq_ignore_ascii_case(file)))?;
    let of = |string: &String, ext: &str| string.strip_prefix('"').filter(|s| s.to_ascii_lowercase().ends_with(ext)).map(str::to_string);
    let brief = of(t.get(at + 1)?, ".brf")?;
    let mut kits: [String; 5] = Default::default();
    // the kits end the record's strings
    let first = at + MISSION_STRINGS - kits.len();
    for (kit, string) in kits.iter_mut().zip(t.get(first..at + MISSION_STRINGS)?) {
        *kit = of(string, ".kit")?;
    }
    Some((brief, kits))
}

/// The five kit files the record of the mission file `mission` names, campaign or not
pub fn record_kits(text: &str, mission: &str) -> Option<[String; 5]> {
    record(text, mission).map(|(_, kits)| kits)
}

/// The default kits of each campaign mission of a mission.lst: its mission file and its five kit files (recon, assault,
/// demolitions, electronics, sniper)
pub fn default_kits(text: &str) -> Vec<(String, [String; 5])> {
    campaign_records(text).into_iter().filter_map(|r| {
        let mut kits: [String; 5] = Default::default();
        let at = r.len().checked_sub(kits.len()).filter(|at| *at > 0)?;
        kits.clone_from_slice(&r[at..]);
        Some((r[0].clone(), kits))
    }).collect()
}

/// The text key on the first line of a briefing file: the mission's name
pub fn briefing_name_key(text: &str) -> Option<String> {
    text.lines().map(|l| l.split("//").next().unwrap_or("").trim()).find(|l| !l.is_empty()).map(str::to_string)
}

/// The first three values of a mission file: its map, the map's folder, its name key.
pub fn mission_header(mut text: &str) -> Option<(String, String, String)> {
    use super::tables::next_token;
    Some((next_token(&mut text)?.into(), next_token(&mut text)?.into(), next_token(&mut text)?.into()))
}

/// The first "mission specific bitmap" of a briefing file, without its extension. The file is read
/// by position, as the game reads it, not by its comments (which differ between files: "mission
/// specific bitmaps", "mission-specific pictures"): after the mission's text keys, the first line
/// that holds only a number is the count of mission pictures, and the next quoted name is the first
pub fn briefing_picture(text: &str) -> Option<String> {
    let mut lines = text.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty());
    let n: usize = lines.find_map(|l| l.parse().ok())?;
    if n == 0 {
        return None;
    }
    let pic = lines.find_map(|l| l.split('"').nth(1).map(str::to_string))?;
    Some(Path::new(&pic).file_stem()?.to_string_lossy().into_owned())
}

fn read(path: &Path) -> String {
    std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// The mission files of the data path's mission folders, by lower-case name (a mod's first)
fn mission_files(dp: &DataPath) -> BTreeMap<String, PathBuf> {
    // The game-data listing over the data path's roots: a name in an earlier root hides it in a later one
    crate::gamedata::list_from(&dp.roots, "data/mission").into_iter()
        .filter_map(|p| Some((p.file_name()?.to_string_lossy().to_lowercase(), p)))
        .collect()
}

/// Where a file is on the data path: the place of the first root that holds it (a mod before data)
fn layer(dp: &DataPath, path: &Path) -> usize {
    dp.roots.iter().position(|root| path.starts_with(root)).unwrap_or(dp.roots.len())
}

/// The levels sorted by the name shown in any case, one to a name (names that differ only in case are one name).
/// Where two files show the same name the single-player file stays and the multiplayer copy (`MP_`
/// in front of its name) goes, not whichever the folder lists first; of the rest, the file from the
/// root first on the data path stays (each level comes with that place), as every lookup picks it.
fn one_per_name(mut entries: Vec<(usize, Entry)>) -> Vec<Entry> {
    let multiplayer = |e: &Entry| e.mission.to_lowercase().starts_with("mp_");
    entries.sort_by(|(la, a), (lb, b)| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(multiplayer(a).cmp(&multiplayer(b))).then(la.cmp(lb)).then(a.mission.to_lowercase().cmp(&b.mission.to_lowercase())));
    let mut seen = std::collections::HashSet::new();
    entries.into_iter().map(|(_, e)| e).filter(|e| seen.insert(e.name.to_lowercase())).collect()
}

fn picture(dp: &DataPath, mission: &str) -> Option<String> {
    brief_file(dp, mission).and_then(|p| briefing_picture(&read(&p)))
}

/// Why a mission file is not in the custom mission's list
#[derive(Clone, Debug, PartialEq)]
pub enum Dropped {
    /// The file has no map, folder and name at its start
    NoHeader,
    /// The level the mission names is not in the data (its folder and file)
    NoLevel(String),
    /// Another file shows the same name and stays in the list (that file's stem)
    SameName(String),
}

/// The entry the custom mission's list gives a mission file, or why it has none: the one rule
/// `Content::load` lists by, and `Content::dropped` reports by
fn list_entry(dp: &DataPath, path: &Path, strings: &HashMap<String, String>) -> Result<Entry, Dropped> {
    let (file, folder, key) = mission_header(&read(path)).ok_or(Dropped::NoHeader)?;
    let name = strings.get(&key).unwrap_or(&key).trim().to_string();
    // It must be playable: its level has to be in the data
    let map = dp.dir(&format!("map/{folder}")).and_then(|dir| crate::util::find_named(&dir, &file));
    if map.is_none() {
        return Err(Dropped::NoLevel(format!("{folder}/{file}")));
    }
    let mission = crate::mission::name_for(path);
    Ok(Entry { picture: picture(dp, &mission), mission, name })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub training: Vec<Group>,
    /// By mission type (the place in MISSION_TYPES): the levels, sorted by the name shown
    pub levels: Vec<Vec<Entry>>,
}

impl Content {
    pub fn load(dp: &DataPath, strings: &HashMap<String, String>) -> Content {
        Content::load_with(dp, strings, &crate::exe_tables::for_root(&dp.root))
    }

    /// `load` with the program's tables given
    pub fn load_with(dp: &DataPath, strings: &HashMap<String, String>, exe: &crate::exe_tables::ExeTables) -> Content {
        let files = mission_files(dp);
        let named = |stem: &str| -> Option<(String, String)> {
            let path = files.get(&format!("{}.mis", stem.to_lowercase()))?;
            let (_, _, key) = mission_header(&read(path))?;
            Some((key.clone(), strings.get(&key).cloned().unwrap_or(key)))
        };
        let lst = dp.find("mission/mission.lst").map(|p| read(&p)).unwrap_or_default();
        let training = tutorial_groups(&lst).into_iter().enumerate().map(|(g, list)| {
            // Every record of the set, whatever its type: a plan goes straight to action, any other opens planning
            let (courses, planned) = list.iter().filter_map(|f| {
                let stem = Path::new(f).file_stem()?.to_string_lossy().into_owned();
                let lower = f.to_ascii_lowercase();
                let (mission, mut name) = match files.get(&lower).filter(|_| crate::mission::typed_name(&lower).is_some()) {
                    Some(path) => {
                        let (_, _, key) = mission_header(&read(path))?;
                        (crate::mission::name_for(path), strings.get(&key).cloned().unwrap_or(key))
                    }
                    None => (stem.clone(), named(&stem)?.1),
                };
                // The row is the course's briefing name, which some courses' mission files get wrong
                if let Some(key) = brief_file(dp, &mission).and_then(|p| briefing_first_key(&read(&p))) {
                    name = strings.get(&key).cloned().unwrap_or(key);
                }
                // A title with a colon is shown by what follows it
                let name = name.split_once(':').map_or(name.as_str(), |(_, after)| after).trim().to_string();
                Some((Entry { picture: picture(dp, &mission), mission, name }, !lower.ends_with(".pln")))
            }).unzip();
            Group { name: exe.tutorial_group(g, &TUTORIAL_GROUPS).map(|k| strings.get(&k).cloned().unwrap_or(k)).unwrap_or_default(), courses, planned }
        }).collect();
        let levels = exe.mission_types().iter().map(|MissionType { ext, .. }| {
            let out: Vec<(usize, Entry)> = files.iter().filter(|(n, _)| n.ends_with(&format!(".{ext}"))).filter_map(|(_, path)| Some((layer(dp, path), list_entry(dp, path, strings).ok()?))).collect();
            one_per_name(out)
        }).collect();
        Content { training, levels }
    }

    /// The added hunts (the launcher setting `hunt_extra_maps`): one for each listed Lone Wolf
    /// mission (`lone`) on a level that no Terrorist Hunt file is played on, where the mission can
    /// carry a hunt. Each shows the Lone Wolf mission's name and picture
    pub fn extra_hunts(dp: &DataPath, lone: &[Entry], places: &dyn Fn(&Path) -> bool) -> Vec<Entry> {
        let files = mission_files(dp);
        let level = |path: &Path| mission_header(&read(path)).map(|(file, folder, _)| crate::gamedata::fold(&format!("{folder}/{file}")));
        let hunted: std::collections::HashSet<String> = files.iter().filter(|(n, _)| n.ends_with(".tht")).filter_map(|(_, p)| level(p)).collect();
        let borrow = !crate::mission::borrowed_roster(&files.values().cloned().collect::<Vec<_>>()).is_empty();
        lone.iter().filter_map(|e| {
            let base = crate::mission::typed_name(&e.mission).map_or(e.mission.as_str(), |(stem, _)| stem);
            let path = files.get(&format!("{}.lwf", base.to_lowercase()))?;
            let name = format!("{base}{}", crate::mission::EXTRA_HUNT);
            if files.contains_key(&format!("{}.tht", name.to_lowercase())) || level(path).is_none_or(|l| hunted.contains(&l)) {
                return None;
            }
            let (file, folder, _) = mission_header(&read(path))?;
            let map = crate::util::find_named(&dp.dir(&format!("map/{folder}"))?, &file)?;
            (crate::mission::carries_hunt(path, borrow) && places(&map)).then(|| Entry { mission: name, ..e.clone() })
        }).collect()
    }

    /// The mission files of each mission type that the custom mission's list leaves out, with the
    /// reason (the same rule `load` lists by): (type's place in MISSION_TYPES, mission file, why)
    pub fn dropped(dp: &DataPath, strings: &HashMap<String, String>) -> Vec<(usize, PathBuf, Dropped)> {
        let files = mission_files(dp);
        let mut out = Vec::new();
        for (t, MissionType { ext, .. }) in crate::exe_tables::for_root(&dp.root).mission_types().iter().enumerate() {
            let mut kept = Vec::new();
            for (_, path) in files.iter().filter(|(n, _)| n.ends_with(&format!(".{ext}"))) {
                match list_entry(dp, path, strings) {
                    Ok(entry) => kept.push((entry, path.clone())),
                    Err(why) => out.push((t, path.clone(), why)),
                }
            }
            let entries: Vec<(usize, Entry)> = kept.iter().map(|(e, path)| (layer(dp, path), e.clone())).collect();
            let listed = one_per_name(entries);
            for (entry, path) in kept {
                if !listed.contains(&entry) {
                    let stays = listed.iter().find(|l| l.name.to_lowercase() == entry.name.to_lowercase()).map(|l| l.mission.clone()).unwrap_or_default();
                    out.push((t, path, Dropped::SameName(stays)));
                }
            }
        }
        out
    }
}

/// The first key of a briefing file: its first line that is not a comment
fn briefing_first_key(text: &str) -> Option<String> {
    text.lines().map(|l| l.split("//").next().unwrap_or("").trim()).find(|l| !l.is_empty()).map(str::to_string)
}

/// The briefing's file name, without extension, that a mission.lst's record of the file `file` names
pub fn record_brief(lst: &str, file: &str) -> Option<String> {
    let (brief, _) = record(lst, file)?;
    Path::new(&brief).file_stem().map(|s| s.to_string_lossy().into_owned())
}

/// The name of the briefing of the mission called `name`, by the text of a mission.lst: a name that carries its
/// type reads that file's record, a plain one with no campaign mission or plan of its name its hunt's or lone
/// wolf's (a hunt course), and any other is the briefing's own name
pub fn brief_stem(lst: &str, name: &str) -> String {
    if let Some((stem, _)) = crate::mission::typed_name(name) {
        return record_brief(lst, name).unwrap_or_else(|| stem.to_string());
    }
    let of = |ext: &str| record_brief(lst, &format!("{name}.{ext}"));
    if of("mis").or_else(|| of("pln")).is_some() {
        return name.to_string();
    }
    of("tht").or_else(|| of("lwf")).unwrap_or_else(|| name.to_string())
}

/// The briefing file of the mission called `name`
pub fn brief_file(dp: &crate::datapath::DataPath, name: &str) -> Option<PathBuf> {
    brief_file_in(dp, name, None)
}

/// `brief_file` by the mission list `lst`; the data path's without one
pub fn brief_file_in(dp: &crate::datapath::DataPath, name: &str, lst: Option<&Path>) -> Option<PathBuf> {
    let lst = lst.map(Path::to_path_buf).or_else(|| dp.find("mission/mission.lst")).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    dp.find_in(&["text/briefing"], &brief_stem(&lst, name), "brf")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mod_loading_mission_header_reads_a_bare_name_before_the_plan() {
        let mission = "// Header\n\"range.map\"\n\"M00\"\nMISSION_NAME // Display name\n\"test.pln\"\n";
        assert_eq!(mission_header(mission).unwrap().2, "MISSION_NAME");
        let temp = tempfile::tempdir().unwrap();
        let dp = DataPath::plain(temp.path());
        let map = dp.roots[0].join("map/M00/range.map");
        let definition = dp.roots[0].join("mission/test.asl");
        for path in [&map, &definition] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        }
        std::fs::write(map, "").unwrap();
        std::fs::write(definition, mission).unwrap();
        let content = Content::load_with(&dp, &HashMap::new(), &crate::exe_tables::ExeTables::none_for(true));
        assert_eq!(content.levels[0][0].name, "MISSION_NAME");
    }

    #[test]
    fn a_course_is_named_by_its_briefing_file() {
        let temp = tempfile::tempdir().unwrap();
        let write = |rel: &str, text: &str| {
            let p = temp.path().join("data").join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let one = |f: &str| format!("\"{f}\" \"b\" \"i\" \"s\" \"k\" \"k\" \"k\" \"k\" \"k\"\n");
        write("mission/mission.lst", &format!("2\n0\n2\n1\n2\n{}{}", one("one.pln"), one("two.pln")));
        // The second course's mission file carries the first one's name, as three of the original's do
        for stem in ["one", "two"] {
            write(&format!("mission/{stem}.mis"), "\"r.map\"\n\"M00\"\nFIRST\n\"t.pln\"\n");
        }
        write("text/briefing/one.brf", "// head\nFIRST\nL\nD\nT\n");
        write("text/briefing/two.brf", "SECOND // name\nL\nD\nT\n");
        let strings = HashMap::from([("FIRST".to_string(), "Two Story I".to_string()), ("SECOND".to_string(), "Two Story II".to_string())]);
        let content = Content::load_with(&DataPath::plain(temp.path()), &strings, &crate::exe_tables::ExeTables::none_for(true));
        let names: Vec<&str> = content.training[0].courses.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Two Story I", "Two Story II"]);
    }

    #[test]
    fn the_campaigns_missions_are_the_lists_campaign_block_in_its_order() {
        let text = "// h\n3\t// total\n2\t// campaign\n\"a.mis\"\n\"a.brf\"\n\"a.int\"\n\"a.spl\"\n\"k1\"\t\"k2\"\t\"k3\"\t\"k4\"\t\"k5\"\n\"b.mis\"\n\"b.brf\"\n\"b.int\"\n\"b.spl\"\n\"k1\" \"k2\" \"k3\" \"k4\" \"k5\"\n\"tutorial.pln\"\n";
        assert_eq!(campaign_missions(text), [("a.mis".to_string(), "a.brf".to_string()), ("b.mis".to_string(), "b.brf".to_string())]);
        assert_eq!(briefing_name_key("//----\n// Briefing\n\nMSN_NAME_CL01\nMSN_LOCATION_CL01\n").as_deref(), Some("MSN_NAME_CL01"));
    }

    #[test]
    fn a_campaign_missions_record_is_its_files_then_its_default_kits() {
        let text = "// h\n3\t// total\n2\t// campaign\n\"a.mis\"\n\"a.brf\"\n\"a.int\"\n\"a.spl\"\n\"k1\"\t\"k2\"\t\"k3\"\t\"k4\"\t\"k5\"\n\"b.mis\"\n\"b.brf\"\n\"b.int\"\n\"b.spl\"\n\"r.kit\" \"a.kit\" \"d.kit\" \"e.kit\" \"s.kit\"\n\"tutorial.pln\"\n";
        let records = campaign_records(text);
        assert_eq!(records.len(), 2);
        assert_eq!(records[1], ["b.mis", "b.brf", "b.int", "b.spl", "r.kit", "a.kit", "d.kit", "e.kit", "s.kit"], "in the file's order");
    }

    #[test]
    fn two_files_with_one_name_list_the_single_player_one() {
        let entry = |mission: &str, name: &str| (0, Entry { picture: None, mission: mission.to_string(), name: name.to_string() });
        // The multiplayer copy first in the folder, and first in sorting by file
        let listed = one_per_name(vec![entry("MP_BT02_THT", "BT02 Hunt"), entry("BT02_THT", "BT02 Hunt"), entry("cl01_tht", "CL01 Embassy"), entry("mp_x_tht", "BT02 Hunt")]);
        let stems: Vec<&str> = listed.iter().map(|e| e.mission.as_str()).collect();
        assert_eq!(stems, ["BT02_THT", "cl01_tht"]);
        // Names that differ all stay, multiplayer ones too
        let listed = one_per_name(vec![entry("MP_BT02_THT", "BTMP02 Office Building"), entry("BT02_THT", "BT01 Japanese Embassy")]);
        assert_eq!(listed.len(), 2);
    }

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
        // Some files word the count's comment otherwise: the count is read by its place, not its comment
        let mint = "//----\n// Briefing Data\n//----\n\nMSN_TERRORIST_HUNT\nMSN_LOCATION_CL09\nMSN_DATE_CL09\nMSN_TIME_CL09\n\n3\t\t// number of mission-specific pictures\n\"cl09_briefing_video01.bmp\"\t// mission-specific pictures\n\"cl09_briefing_video02.bmp\"\n";
        assert_eq!(briefing_picture(mint).as_deref(), Some("cl09_briefing_video01"));
    }

    // A mod's mission file hides data's of the same name in any case; each folder is found in any case
    #[test]
    fn the_mission_files_are_the_mods_over_data() {
        let dir = tempfile::tempdir().unwrap();
        let (data, the_mod) = (dir.path().join("data"), dir.path().join("mods").join("New"));
        for (folder, file, text) in [(data.join("mission"), "BT01.mis", "data"), (data.join("mission"), "rm01.mis", "data"), (the_mod.join("Mission"), "bt01.MIS", "mod")] {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(file), text).unwrap();
        }
        let dp = DataPath::from_parts(vec![the_mod.clone(), data.clone()], vec!["New".to_string()], dir.path().to_path_buf());
        let files = mission_files(&dp);
        assert_eq!(files.keys().collect::<Vec<_>>(), ["bt01.mis", "rm01.mis"]);
        assert_eq!(files["bt01.mis"], the_mod.join("Mission").join("bt01.MIS"));
        assert_eq!(files["rm01.mis"], data.join("mission").join("rm01.mis"));
    }

    // Of two levels that show one name (in any case), the one in the mod that comes first on the
    // data path stays, as every other lookup picks it, whatever the files' names or their case
    #[test]
    fn of_one_name_shown_in_two_layers_the_mods_level_stays() {
        let dir = tempfile::tempdir().unwrap();
        let (data, the_mod) = (dir.path().join("data"), dir.path().join("mods").join("New"));
        let mis = |key: &str| format!("\"range.map\"\n\"M00\"\n\"{key}\"\n");
        for (folder, file, text) in [
            (data.join("map").join("M00"), "range.map".to_string(), String::new()),
            // The same file name in another case: the mod's hides data's
            (data.join("mission"), "BT01.asl".to_string(), mis("Embassy")),
            (the_mod.join("Mission"), "bt01.ASL".to_string(), mis("EMBASSY")),
            // Two file names that show one name in another case: data's sorts first by file name
            (data.join("mission"), "aa02.asl".to_string(), mis("OFFICE")),
            (the_mod.join("Mission"), "zz02.asl".to_string(), mis("Office")),
        ] {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(file), text).unwrap();
        }
        let dp = DataPath::from_parts(vec![the_mod.clone(), data.clone()], vec!["New".to_string()], dir.path().to_path_buf());
        let content = Content::load_with(&dp, &HashMap::new(), &crate::exe_tables::ExeTables::none_for(true));
        let listed: Vec<(&str, &str)> = content.levels[0].iter().map(|e| (e.mission.as_str(), e.name.as_str())).collect();
        assert_eq!(listed, [("bt01", "EMBASSY"), ("zz02", "Office")]);
        // The data path's order turned round: data's levels stay
        let dp = DataPath::from_parts(vec![data.clone(), the_mod.clone()], vec![], dir.path().to_path_buf());
        let content = Content::load_with(&dp, &HashMap::new(), &crate::exe_tables::ExeTables::none_for(true));
        let listed: Vec<(&str, &str)> = content.levels[0].iter().map(|e| (e.mission.as_str(), e.name.as_str())).collect();
        assert_eq!(listed, [("BT01", "Embassy"), ("aa02", "OFFICE")]);
        // The level left out names the one that stays
        let dropped = Content::dropped(&dp, &HashMap::new());
        assert!(dropped.iter().any(|(_, p, why)| p.ends_with("zz02.asl") && *why == Dropped::SameName("aa02".into())), "{dropped:?}");
    }

    // Every record of a skill set is a course, a hunt too: it opens planning as a mission does, and its row is its
    // own briefing's title, what follows the colon when it has one
    #[test]
    fn a_hunt_course_is_listed_and_opens_planning() {
        let temp = tempfile::tempdir().unwrap();
        let write = |rel: &str, text: &str| {
            let p = temp.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let kits = "\"a\" \"b\" \"c\" \"d\" \"e\"\n";
        let lst = format!("2\n0\n2\n1\n2\n\"yard.tht\"\n\"yardtht.brf\"\n\"\"\n\"y\"\n{kits}\"range.mis\"\n\"range.brf\"\n\"\"\n\"y\"\n{kits}");
        write("data/mission/mission.lst", &lst);
        write("data/mission/yard.tht", "\"y.map\"\n\"m00\"\nMSN_YARD\n");
        write("data/mission/range.mis", "\"y.map\"\n\"m00\"\nMSN_RANGE\n");
        write("data/text/briefing/yardtht.brf", "MSN_YARD\n");
        let strings: HashMap<String, String> = [("MSN_YARD", "Yard: Yard Hunt"), ("MSN_RANGE", "Range")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        let content = Content::load_with(&DataPath::plain(temp.path()), &strings, &crate::exe_tables::ExeTables::none_for(true));
        let group = &content.training[0];
        assert_eq!(group.courses.iter().map(|e| (e.mission.as_str(), e.name.as_str())).collect::<Vec<_>>(), [("yard", "Yard Hunt"), ("range", "Range")]);
        assert_eq!(group.planned, [true, true]);
    }

    #[test]
    fn the_games_training_has_its_four_skill_sets() {
        if !Path::new("data/mission/mission.lst").exists() {
            return;
        }
        let dp = DataPath::plain(Path::new("."));
        let tables = super::super::tables::Tables::load(&dp);
        let c = Content::load_with(&dp, &tables.strings, &crate::exe_tables::ExeTables::none_for(true));
        let names: Vec<&str> = c.training.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Fire & Movement", "Room Clearing", "Hostage Rescue", "Open Training"]);
        let fm: Vec<&str> = c.training[0].courses.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(fm, ["Shooting Range I", "Shooting Range II", "Obstacle Course", "Grenade Practice", "Door Breaching"]);
        assert_eq!(c.training[0].courses[0].mission, "m00_fm_shooting_range_1");
        // Open Training's courses are listed as missions, which open planning; the others as plans
        assert!(c.training[3].planned.iter().all(|&p| p) && !c.training[3].planned.is_empty());
        assert!(c.training[..3].iter().all(|g| !g.planned.contains(&true)));
        // Terrorist Hunt: the retail list begins with BT01 Japanese Embassy
        assert_eq!(c.levels[2].first().map(|e| e.name.as_str()), Some("BT01 Japanese Embassy"));
    }
}

#[cfg(test)]
mod brief_names {
    use super::*;

    const LST: &str = "// h\n1\t// total\n1\t// campaign\n\"rm01.mis\"\n\"rm01.brf\"\n\"a.int\"\n\"a.spl\" \"r.kit\" \"a.kit\" \"d.kit\" \"e.kit\" \"s.kit\"\n36\t// one-shot\n\
        \"rm01.lwf\"\n\"rm01lwf.brf\"\t\t\n\"\" \"a.spl\" \"r.kit\" \"a.kit\" \"d.kit\" \"e.kit\" \"s.kit\"\n\"rm01.tht\"\n\"rm01tht.brf\"\n\"\" \"a.spl\" \"r.kit\" \"a.kit\" \"d.kit\" \"e.kit\" \"s.kit\"\n\"yard.tht\"\n\"yardtht.brf\"\n\"\" \"a.spl\" \"r.kit\" \"a.kit\" \"d.kit\" \"e.kit\" \"s.kit\"\n";

    // A record names its own briefing; a name that carries its file's type reads that file's record
    #[test]
    fn a_missions_briefing_is_the_one_its_record_names() {
        assert_eq!(record_brief(LST, "RM01.THT").as_deref(), Some("rm01tht"));
        assert_eq!(record_brief(LST, "rm02.tht"), None);
        assert_eq!(["rm01.lwf", "rm01.tht", "rm01", "yard", "cl01"].map(|n| brief_stem(LST, n)), ["rm01lwf", "rm01tht", "rm01", "yardtht", "cl01"]);
    }
}

#[cfg(test)]
mod one_shot_records {
    use super::*;

    const KITS: &str = "\"r.kit\" \"a.kit\" \"d.kit\" \"e.kit\" \"s.kit\"\n";

    // A record cut off gives nothing: it never reads into the next
    #[test]
    fn a_cut_off_record_gives_nothing() {
        let next = format!("\"rm02.tht\"\n\"rm02tht.brf\"\n\"x.int\"\n\"x.spl\"\n{KITS}");
        for cut in ["\"rm01.tht\"\n", "\"rm01.tht\"\n\"rm01tht.brf\"\n\"x.int\"\n"] {
            let lst = format!("{cut}{next}");
            assert_eq!((record_brief(&lst, "rm01.tht"), record_kits(&lst, "rm01.tht")), (None, None), "{cut:?}");
            assert_eq!(record_brief(&lst, "rm02.tht").as_deref(), Some("rm02tht"));
        }
    }

    // The campaign page's one-shot reads the list that gave its button, not the data path's
    #[test]
    fn a_briefing_is_read_from_the_list_given() {
        let d = tempfile::tempdir().unwrap();
        for f in ["data/mission/mission.lst", "data/text/briefing/rm01.brf", "data/text/briefing/rm01tht.brf"] {
            std::fs::create_dir_all(d.path().join(f).parent().unwrap()).unwrap();
            std::fs::write(d.path().join(f), "").unwrap();
        }
        let pack = d.path().join("pack.lst");
        std::fs::write(&pack, format!("\"rm01.tht\"\n\"rm01tht.brf\"\n\"x.int\"\n\"x.spl\"\n{KITS}")).unwrap();
        let dp = DataPath::plain(d.path());
        let stem = |lst: Option<&Path>| brief_file_in(&dp, "rm01.tht", lst).map(|p| p.file_stem().unwrap().to_string_lossy().into_owned());
        assert_eq!([stem(Some(&pack)), stem(None)], [Some("rm01tht".to_string()), Some("rm01".to_string())]);
    }
}
