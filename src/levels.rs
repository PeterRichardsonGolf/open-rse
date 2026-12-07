//! Finding levels and their spawn points in the game data.

use std::path::{Path, PathBuf};
use crate::collision::CollisionWorld;

// Spawn at the center of a named zone from the multiplayer mission file
// (data/mission/<MAP>_MUL.mis). Zones appear there as two MAP-space points
// followed by the quoted zone name, e.g. "ZONE_RM11_COURTYARD". Returns the
// feet position in MAP space, standing on the floor under the zone's center.
pub fn find_zone_spawn(map_path: &Path, zone: &str, world: &CollisionWorld) -> Option<[f32; 3]> {
    let stem = map_path.file_stem()?.to_string_lossy().to_uppercase();
    let mission = Path::new("data/mission").join(format!("{stem}_MUL.mis"));
    let text = crate::gamedata::read_to_string(mission).ok()?;
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let name = format!("\"ZONE_{stem}_{zone}\"");
    let at = lines.iter().position(|l| l.starts_with(&name))?;
    if at < 2 {
        return None;
    }
    let point = |l: &str| -> Option<[f32; 3]> {
        let v: Vec<f32> = l.split_whitespace().map_while(|n| n.parse().ok()).collect();
        (v.len() >= 3).then(|| [v[0], v[1], v[2]])
    };
    let (a, b) = (point(lines[at - 2])?, point(lines[at - 1])?);
    let (x, y, z) = ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0);
    let floor = world.ground_at(x, z, y + 100.0).unwrap_or(y);
    Some([x, floor, z])
}

// Collect the adversarial spawn points (MAP space) from every mission file in
// data/mission that names this map. The "Number of spawn points" line is
// followed by that many "x y z" lines. Variants of a mission (_MUL, _MULT)
// repeat the same points, so duplicates are dropped. A map whose missions have
// none starts where its plans start their teams.
pub fn find_mission_spawns(map_path: &Path) -> Vec<[f32; 3]> {
    let points = multiplayer_spawns(map_path);
    if points.is_empty() { plan_starts(map_path) } else { points }
}

// The spawn points the missions list, for multiplayer
fn multiplayer_spawns(map_path: &Path) -> Vec<[f32; 3]> {
    let mut points: Vec<[f32; 3]> = Vec::new();
    for text in missions_of(map_path) {
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        let Some(at) = lines.iter().position(|l| l.contains("Number of spawn points")) else { continue };
        let count: usize = lines[at].split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0);
        for l in lines.iter().skip(at + 1).take(count) {
            let v: Vec<f32> = l.split_whitespace().map_while(|n| n.parse().ok()).collect();
            if v.len() >= 3 {
                let p = [v[0], v[1], v[2]];
                if !points.contains(&p) {
                    points.push(p);
                }
            }
        }
    }
    points
}

// Where the plans for this map start their teams (MAP space), for a map whose missions have no
// spawn points, such as the training maps. A plan is for the map when one of its missions names
// it as the default plan, or when the plan's first two lines are the map's file and folder. The
// missions' own plans come first.
fn plan_starts(map_path: &Path) -> Vec<[f32; 3]> {
    let defaults: Vec<String> = missions_of(map_path).iter().filter_map(|t| default_plan(t)).collect();
    let mut plans: Vec<(bool, String)> = crate::gamedata::list_every("data/plan").into_iter()
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln")))
        .filter_map(|p| {
            let named = defaults.contains(&p.file_name()?.to_string_lossy().to_lowercase());
            let text = String::from_utf8_lossy(&crate::gamedata::read(&p).ok()?).into_owned();
            (named || plan_is_for(&text, map_path)).then_some((!named, text))
        })
        .collect();
    plans.sort_by_key(|(later, _)| *later);
    let mut points: Vec<[f32; 3]> = Vec::new();
    for p in plans.iter().flat_map(|(_, text)| plan_start_points(text)) {
        if !points.contains(&p) {
            points.push(p);
        }
    }
    points
}

// The plan a mission starts with ("TM09_mis.pln" // Default Plan), in lower case
fn default_plan(mission: &str) -> Option<String> {
    let line = mission.lines().find(|l| l.contains("// Default Plan"))?;
    let name = line.split('"').nth(1)?.to_lowercase();
    (!name.is_empty() && name != "none").then_some(name)
}

// Whether a plan's first two lines are this map's file and folder ("BT08.map", "BT08")
fn plan_is_for(plan: &str, map_path: &Path) -> bool {
    let name = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut lines = plan.lines().map(str::trim);
    let (file, folder) = (lines.next().unwrap_or(""), lines.next().unwrap_or(""));
    file.eq_ignore_ascii_case(&name(map_path.file_name())) && folder.eq_ignore_ascii_case(&name(map_path.parent().and_then(Path::file_name)))
}

/// Where each team in a plan starts: the "x y z n" line before each BeginPlan
pub fn plan_start_points(plan: &str) -> Vec<[f32; 3]> {
    let lines: Vec<&str> = plan.lines().map(str::trim).collect();
    lines.iter().enumerate().filter(|(_, l)| **l == "BeginPlan").filter_map(|(i, _)| {
        let v: Vec<f32> = lines[..i].iter().rev().find(|l| !l.is_empty())?.split_whitespace().map_while(|n| n.parse().ok()).collect();
        (v.len() >= 3).then(|| [v[0], v[1], v[2]])
    }).collect()
}

// The text of every mission file that is for this map, in file name order
fn missions_of(map_path: &Path) -> Vec<String> {
    mission_files_of(map_path).into_iter().map(|(_, text)| text).collect()
}

/// Every mission file that is for this map, with its text, in file name order
pub fn mission_files_of(map_path: &Path) -> Vec<(PathBuf, String)> {
    crate::gamedata::list("data/mission").into_iter()
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mis")))
        .filter_map(|file| {
            let text = String::from_utf8_lossy(&crate::gamedata::read(&file).ok()?).into_owned();
            mission_is_for(&text, map_path).then_some((file, text))
        })
        .collect()
}

/// Whether a mission file is for the level at `map_path`. Its first quoted value is the map's
/// file. Most also name the map's folder (`"RM01" // Map Directory`), which must match too:
/// Black Ops has a `rm01.map` of its own in another folder.
pub fn mission_is_for(text: &str, map_path: &Path) -> bool {
    let quoted = |l: &str| l.split('"').nth(1).map(str::to_string);
    let name = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (file, folder) = (name(map_path.file_name()), name(map_path.parent().and_then(Path::file_name)));
    let named = text.lines().map(str::trim).find(|l| l.starts_with('"')).and_then(quoted);
    let named_folder = text.lines().find(|l| l.contains("// Map Directory")).and_then(quoted);
    named.is_some_and(|n| n.eq_ignore_ascii_case(&file)) && named_folder.is_none_or(|d| d.eq_ignore_ascii_case(&folder))
}

/// A side's base in a multiplayer mission: a box between two corners (map space), and its name
/// in the game's text (`ZONE_KDBL_TOP` is "Top of Building")
#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    pub name: String,
    pub corners: [[f32; 3]; 2],
}

impl Base {
    /// Where a side's players start, in turn: the two corners given, which are
    /// opposite, then the other two, then the middles of the four edges. All but the first two
    /// are at the height of the higher corner. Feet go on the floor below.
    pub fn starts(&self) -> [[f32; 3]; 8] {
        let [a, b] = self.corners;
        let y = a[1].max(b[1]);
        let (mx, mz) = ((a[0] + b[0]) / 2.0, (a[2] + b[2]) / 2.0);
        [a, b, [a[0], y, b[2]], [b[0], y, a[2]], [mx, y, a[2]], [mx, y, b[2]], [a[0], y, mz], [b[0], y, mz]]
    }
}

/// The two bases a match on this level can start from, Blue's and Gold's, and the pair's name
#[derive(Clone, Debug, PartialEq)]
pub struct BasePair {
    pub name: String,
    pub blue: Base,
    pub gold: Base,
}

// The base pairs of the level's multiplayer mission (`_MUL.mis`), as the original reads them
//: after "Number of base pairs", each pair is its quoted name, then for each side two
// corners and the base's quoted name. The game picks one at random, or the host names one.
pub fn find_bases(map_path: &Path) -> Vec<BasePair> {
    for text in missions_of(map_path) {
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let Some(at) = lines.iter().position(|l| l.contains("Number of base pairs")) else { continue };
        let count: usize = lines[at].split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let quoted = |l: &str| -> Option<String> {
            let rest = l.strip_prefix('"')?;
            Some(rest[..rest.find('"')?].to_string())
        };
        let point = |l: &str| -> Option<[f32; 3]> {
            let v: Vec<f32> = l.split_whitespace().map_while(|n| n.parse().ok()).collect();
            (v.len() >= 3).then(|| [v[0], v[1], v[2]])
        };
        let base = |l: &[&str]| -> Option<Base> { Some(Base { corners: [point(l[0])?, point(l[1])?], name: quoted(l[2])? }) };
        let pairs: Option<Vec<BasePair>> = (0..count).map(|i| {
            let l = lines.get(at + 1 + i * 7..at + 8 + i * 7)?;
            Some(BasePair { name: quoted(l[0])?, blue: base(&l[1..4])?, gold: base(&l[4..7])? })
        }).collect();
        if let Some(pairs) = pairs.filter(|p| !p.is_empty()) {
            return pairs;
        }
    }
    Vec::new()
}

/// The game's text for one of its string IDs (`ZONE_CSL_GROUP_1_DESC` is "Upper Floors"), from
/// its English string table
pub fn game_text(id: &str) -> Option<String> {
    let bytes = crate::gamedata::read("data/text/interface/english/r6_string_table.txt").ok()?;
    // Latin-1, as the game's fonts are
    let text: String = bytes.iter().map(|&b| b as char).collect();
    text.lines().find_map(|line| {
        let (key, rest) = line.trim().split_once(char::is_whitespace)?;
        let rest = rest.trim().strip_prefix('"')?;
        (key == id).then(|| rest[..rest.find('"').unwrap_or(rest.len())].to_string())
    })
}

/// A level's mission name as the original shows it ("City Street Large"), from the multiplayer
/// mission file (`data/mission/*_MUL.mis`) whose map is `map`, the level's file
pub fn mission_name(map: &str) -> Option<String> {
    crate::gamedata::list("data/mission").into_iter().find_map(|path| {
        let stem = path.file_name()?.to_string_lossy().to_lowercase();
        if !stem.ends_with("_mul.mis") {
            return None;
        }
        // Latin-1, as the string table is. The first quoted values are the map, its folder and
        // the mission's name in the string table.
        let text: String = crate::gamedata::read(&path).ok()?.iter().map(|&b| b as char).collect();
        let quoted: Vec<&str> = text.split('"').skip(1).step_by(2).take(3).collect();
        let [_, _, name] = quoted.as_slice() else { return None };
        mission_is_for(&text, Path::new(map)).then(|| game_text(name)).flatten()
    })
}

// Pick an index in 0..n; random unless a seed is given (splitmix64)
pub fn pick_index(n: usize, seed: Option<u64>) -> usize {
    let seed = seed.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64)
    });
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z % n as u64) as usize
}

// Extract the map number (e.g., "m00") from a map path like data/map/m00/citystreet_large.map
// Every level under data/map as (directory, name, path), sorted by directory then name.
// The name is the file name without .map, whatever its case.
pub fn list_levels() -> Vec<(String, String, PathBuf)> {
    // The game's maps and its mods' (Black Thorn's are in mods/Black Thorn/map). Each is named
    // under data/, wherever the install is, so a client finds it in its own.
    let dirs = crate::gamedata::list("data/map").into_iter().filter(|d| d.is_dir()).collect();
    levels_in(dirs, Some(Path::new("data/map")))
}

// The same, for the map folder `maps`
#[cfg(test)]
fn list_levels_in(maps: &Path) -> Vec<(String, String, PathBuf)> {
    let dirs = std::fs::read_dir(maps).into_iter().flatten().flatten().map(|d| d.path()).filter(|d| d.is_dir()).collect();
    levels_in(dirs, None)
}

// The levels in these level folders, each named under `named_under` if given. Data copied from a
// case-insensitive filesystem may have links giving a map more names ("cl08/cl08.map" for
// "CL08/CL08.map"): each file is listed once, under the path with the fewest links.
fn levels_in(dirs: Vec<PathBuf>, named_under: Option<&Path>) -> Vec<(String, String, PathBuf)> {
    let is_link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    let mut by_file: std::collections::HashMap<PathBuf, (usize, (String, String, PathBuf))> = Default::default();
    for dir in dirs {
        let Some(dir_name) = dir.file_name() else { continue };
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        for f in files.flatten() {
            let path = f.path();
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")) {
                let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let links = is_link(&dir) as usize + is_link(&path) as usize;
                let named = match named_under {
                    Some(under) => under.join(dir_name).join(f.file_name()),
                    None => path.clone(),
                };
                let level = (dir_name.to_string_lossy().into_owned(), name, named);
                let file = std::fs::canonicalize(&path).unwrap_or(path);
                match by_file.get(&file) {
                    Some((fewest, kept)) if (*fewest, &kept.2) <= (links, &level.2) => {}
                    _ => { by_file.insert(file, (links, level)); }
                }
            }
        }
    }
    let mut out: Vec<_> = by_file.into_values().map(|(_, level)| level).collect();
    out.sort_by(|a, b| (a.0.to_lowercase(), a.1.to_lowercase()).cmp(&(b.0.to_lowercase(), b.1.to_lowercase())));
    out
}

// Find a level by name, ignoring case; "rm11" and "rm11/rm11" both work. The error
// says what was available.
pub fn find_level(name: &str) -> Result<PathBuf, String> {
    pick_level(list_levels(), name)
}

#[cfg(test)]
fn find_level_in(maps: &Path, name: &str) -> Result<PathBuf, String> {
    pick_level(list_levels_in(maps), name)
}

fn pick_level(levels: Vec<(String, String, PathBuf)>, name: &str) -> Result<PathBuf, String> {
    let want = name.trim().trim_end_matches(".map").to_lowercase().replace('\\', "/");
    let found: Vec<&(String, String, PathBuf)> = levels.iter()
        .filter(|(dir, n, _)| want == n.to_lowercase() || want == format!("{}/{}", dir.to_lowercase(), n.to_lowercase()))
        .collect();
    match found.as_slice() {
        [one] => Ok(one.2.clone()),
        [] => {
            let names: Vec<&str> = levels.iter().map(|l| l.1.as_str()).collect();
            Err(format!("no level named {name:?}; available: {}", names.join(", ")))
        }
        many => {
            let paths: Vec<String> = many.iter().map(|l| l.2.display().to_string()).collect();
            Err(format!("{name:?} matches several levels, use --map: {}", paths.join(", ")))
        }
    }
}

pub fn extract_map_num(path: &Path) -> Option<String> {
    let mut comps = path.components().map(|c| c.as_os_str());
    while let Some(c) = comps.next() {
        if c == "map" {
            if let Some(next) = comps.next() {
                return Some(next.to_string_lossy().into_owned());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // The Black Ops data copied to Linux has links giving each map its name in other cases
    // ("cl08" for "CL08", "cl08.map" for "CL08.map"); a level is still found by its name
    #[cfg(unix)]
    #[test]
    fn a_map_linked_under_other_cases_is_one_level() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("rr-levels-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let map = root.join("map");
        std::fs::create_dir_all(map.join("CL08")).unwrap();
        std::fs::write(map.join("CL08").join("CL08.map"), b"").unwrap();
        symlink("CL08.map", map.join("CL08").join("cl08.map")).unwrap();
        symlink("CL08", map.join("cl08")).unwrap();
        // Two maps of the same name that are different files are still two levels
        for dir in ["a", "b"] {
            std::fs::create_dir_all(map.join(dir)).unwrap();
            std::fs::write(map.join(dir).join("twin.map"), b"").unwrap();
        }
        let levels = list_levels_in(&map);
        assert_eq!(levels.iter().filter(|l| l.1.eq_ignore_ascii_case("cl08")).count(), 1, "{levels:?}");
        assert_eq!(find_level_in(&map, "cl08"), Ok(map.join("CL08").join("CL08.map")));
        assert!(find_level_in(&map, "twin").is_err_and(|e| e.contains("matches several")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_plan_says_where_each_team_starts() {
        let plan = "BT08.map\nBT08\nBT08.mis\n2\n\"TeamMember0\"\n\n0\n1\n30828.1 32724 37687.4 0\nBeginPlan\nMoveTo 30828.1 32724 37687.4 0\n\
            MoveTo 31164.5 32724 37559.3 1\nEndPlan\n0\n1\n29688 31952 33387.7 64\n\nBeginPlan\nEndPlan\n";
        assert_eq!(plan_start_points(plan), [[30828.1, 32724.0, 37687.4], [29688.0, 31952.0, 33387.7]]);
        assert!(plan_is_for(plan, Path::new("data/map/bt08/bt08.map")));
        assert!(!plan_is_for(plan, Path::new("data/map/other/bt08.map")));
        assert_eq!(default_plan("\"sp02.map\"\t// Map Filename\n\"TM09_mis.pln\"\t// Default Plan\n"), Some("tm09_mis.pln".to_string()));
        assert_eq!(default_plan("\"NONE\"\t// Default Plan\n"), None);
    }

    #[test]
    fn a_mission_is_for_its_map_in_its_folder() {
        let museum = "\"RM01.map\"\t// Map Filename\n\"RM01\"\t// Map Directory\n\"MSN_NAME_RM01\"\t// Mission Name\n";
        let cqc = "\"rm01.map\"\t// Map Filename\n\"cqc_battlefield\"\t// Map Directory\n";
        let no_folder = "\"RM01.map\"\t// Map Filename\n\"MSN_NAME_RM01\"\n";
        let rm01 = Path::new("data/map/rm01/rm01.map");
        let cqc_map = Path::new("data/map/CQC_Battlefield/RM01.MAP");
        assert!(mission_is_for(museum, rm01));
        assert!(!mission_is_for(cqc, rm01));
        assert!(mission_is_for(cqc, cqc_map));
        assert!(!mission_is_for(museum, cqc_map));
        assert!(mission_is_for(no_folder, rm01));
        assert!(!mission_is_for(museum, Path::new("data/map/rm02/rm02.map")));
    }

    #[test]
    fn the_double_killhouse_has_four_pairs_of_bases() {
        let pairs = find_bases(Path::new("data/map/m00/killhouse_2story_dbl.map"));
        assert_eq!(pairs.len(), 4);
        let p = &pairs[0];
        assert_eq!(p.name, "ZONE_KDBL_GROUP_4_DESC");
        assert_eq!(p.blue, Base { name: "ZONE_KDBL_TOP".to_string(), corners: [[32613.9, 33447.0, 30400.8], [32950.6, 33457.0, 30088.4]] });
        assert_eq!(p.gold.name, "ZONE_KDBL_BACK");
        assert_eq!(pairs[3].gold.corners[1], [33109.8, 33457.0, 32342.5]);
    }

    #[test]
    fn a_pair_of_bases_is_named_from_the_games_text() {
        if !Path::new("data/text").exists() {
            return;
        }
        assert_eq!(game_text("ZONE_CSL_GROUP_1_DESC").as_deref(), Some("Upper Floors"));
        assert_eq!(game_text("ZONE_NO_SUCH_THING"), None);
    }

    #[test]
    fn a_level_is_named_as_its_multiplayer_mission_names_it() {
        if !Path::new("data/mission").exists() {
            return;
        }
        assert_eq!(mission_name("data/map\\m00\\citystreet_large.map").as_deref(), Some("City Street Large"));
        assert_eq!(mission_name("no_such_level.map"), None);
    }

    #[test]
    fn a_sides_first_two_start_at_opposite_corners_and_the_rest_around_the_edges() {
        let base = Base { name: String::new(), corners: [[0.0, 10.0, 0.0], [100.0, 20.0, 40.0]] };
        let s = base.starts();
        assert_eq!(&s[..2], &base.corners);
        assert_eq!(&s[2..], &[[0.0, 20.0, 40.0], [100.0, 20.0, 0.0], [50.0, 20.0, 0.0], [50.0, 20.0, 40.0], [0.0, 20.0, 20.0], [100.0, 20.0, 20.0]]);
    }

    #[test]
    fn every_multiplayer_level_has_bases() {
        if !std::path::Path::new("data/map").exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let mut levels = 0;
        for (_, _, path) in list_levels() {
            if multiplayer_spawns(&path).is_empty() {
                continue;
            }
            let pairs = find_bases(&path);
            assert!((1..=20).contains(&pairs.len()), "{} has {} pairs", path.display(), pairs.len());
            levels += 1;
        }
        assert!(levels >= 20, "only {levels} levels with spawn points");
    }
}
