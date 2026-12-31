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
    spawn_points(missions_of(map_path).iter().map(String::as_str))
}

/// The multiplayer spawn points these mission texts list
pub(crate) fn spawn_points<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<[f32; 3]> {
    let mut points: Vec<[f32; 3]> = Vec::new();
    for text in texts {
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
    let defaults: Vec<String> = missions_of(map_path).iter().filter_map(|t| crate::mission::default_plan_name(t)).map(crate::gamedata::fold).collect();
    let mut plans: Vec<(bool, crate::plan::Plan)> = crate::gamedata::list_every("data/plan").into_iter()
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln")))
        .filter_map(|p| {
            let named = defaults.contains(&crate::gamedata::fold(&p.file_name()?.to_string_lossy()));
            // A plan the reader cannot read is said, with its file, and left out
            let plan = crate::plan::read(&p).inspect_err(|e| eprintln!("no start places from this plan: {e:#}")).ok()?;
            (named || plan_is_for(&plan, map_path)).then_some((!named, plan))
        })
        .collect();
    plans.sort_by_key(|(later, _)| *later);
    let mut points: Vec<[f32; 3]> = Vec::new();
    for p in plans.iter().flat_map(|(_, plan)| plan_start_points(plan)) {
        if !points.contains(&p) {
            points.push(p);
        }
    }
    points
}

// Whether a plan's header names this map's file and folder ("BT08.map", "BT08")
fn plan_is_for(plan: &crate::plan::Plan, map_path: &Path) -> bool {
    let name = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    crate::gamedata::same_name(&plan.map, &name(map_path.file_name())) && crate::gamedata::same_name(&plan.dir, &name(map_path.parent().and_then(Path::file_name)))
}

/// Where the teams in a plan start, team by team: for each team with a plan block, the last place
/// listed before it (the one written just above its BeginPlan)
pub fn plan_start_points(plan: &crate::plan::Plan) -> Vec<[f32; 3]> {
    plan.teams.iter().filter(|t| t.has_plan).filter_map(|t| t.starts.last().map(|(at, _)| *at)).collect()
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
    named.is_some_and(|n| crate::gamedata::same_name(&n, &file)) && named_folder.is_none_or(|d| crate::gamedata::same_name(&d, &folder))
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
    missions_of(map_path).iter().map(|text| bases_in(text)).find(|pairs| !pairs.is_empty()).unwrap_or_default()
}

/// The base pairs one mission file's text lists (none when it has no complete pair)
pub fn bases_in(text: &str) -> Vec<BasePair> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let Some(at) = lines.iter().position(|l| l.contains("Number of base pairs")) else { return Vec::new() };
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
    pairs.unwrap_or_default()
}

/// The base (either side of any pair) whose first `count` start places are farthest from every one
/// of `from`, and that distance in map units
pub fn farthest_base<'a>(pairs: &'a [BasePair], count: usize, from: &[[f32; 3]]) -> Option<(&'a Base, f32)> {
    let near = |b: &Base| b.starts().iter().take(count).flat_map(|s| from.iter().map(move |f| (0..3).map(|k| (s[k] - f[k]).powi(2)).sum::<f32>().sqrt())).fold(f32::INFINITY, f32::min);
    pairs.iter().flat_map(|p| [&p.blue, &p.gold]).map(|b| (b, near(b))).max_by(|a, b| a.1.total_cmp(&b.1))
}

/// The game's text for a string ID, from the selected language's active tables.
pub fn game_text(id: &str) -> Option<String> {
    crate::shell::tables::game_strings().get(id).cloned()
}

/// A level's mission name as the original shows it ("City Street Large"), from the multiplayer
/// mission file (`data/mission/*_MUL.mis`) whose map is `map`, the level's file
pub fn mission_name(map: &str) -> Option<String> {
    crate::gamedata::list("data/mission").into_iter().find_map(|path| {
        let stem = crate::gamedata::fold(&path.file_name()?.to_string_lossy());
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

/// The same for the folders `roots` laid out like data/ (the first searched first), not the install in use
pub fn list_levels_from(roots: &[PathBuf]) -> Vec<(String, String, PathBuf)> {
    let dirs = crate::gamedata::list_from(roots, "data/map").into_iter().filter(|d| d.is_dir()).collect();
    levels_in(dirs, Some(Path::new("data/map")))
}

// The same, for the map folder `maps`
#[cfg(test)]
fn list_levels_in(maps: &Path) -> Vec<(String, String, PathBuf)> {
    let dirs = std::fs::read_dir(maps).into_iter().flatten().flatten().map(|d| d.path()).filter(|d| d.is_dir()).collect();
    levels_in(dirs, None)
}

// The levels in these level folders, each named under `named_under` if given. A level is one
// folder and file name under the data's one folding rule (`gamedata::fold`): data copied from a
// case-insensitive filesystem that holds a map under more cases ("cl08/cl08.map" and
// "CL08/CL08.map") lists it once, the first in name order.
fn levels_in(mut dirs: Vec<PathBuf>, named_under: Option<&Path>) -> Vec<(String, String, PathBuf)> {
    use crate::gamedata::fold;
    dirs.sort();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for dir in dirs {
        let Some(dir_name) = dir.file_name() else { continue };
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<_> = files.flatten().map(|f| f.file_name()).collect();
        files.sort();
        for file in files {
            let path = dir.join(&file);
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")) {
                continue;
            }
            let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !seen.insert((fold(&dir_name.to_string_lossy()), fold(&file.to_string_lossy()))) {
                continue;
            }
            let named = match named_under {
                Some(under) => under.join(dir_name).join(&file),
                None => path,
            };
            out.push((dir_name.to_string_lossy().into_owned(), name, named));
        }
    }
    out.sort_by(|a, b| (fold(&a.0), fold(&a.1)).cmp(&(fold(&b.0), fold(&b.1))));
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
    let want = crate::gamedata::fold(name.trim().trim_end_matches(".map"));
    let found: Vec<&(String, String, PathBuf)> = levels.iter()
        .filter(|(dir, n, _)| want == crate::gamedata::fold(n) || want == format!("{}/{}", crate::gamedata::fold(dir), crate::gamedata::fold(n)))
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
    #[test]
    fn a_keys_text_is_its_last_line_in_a_table() {
        let strings = crate::shell::tables::parse_strings("A \"one\"\nB \"bee\"\nA \"two\"\n");
        assert_eq!(strings.get("A").map(String::as_str), Some("two"));
        assert_eq!(strings.get("B").map(String::as_str), Some("bee"));
        assert!(!strings.contains_key("C"));
    }

    use super::*;

    // Data copied to Linux with links giving each map its name in other cases ("cl08" for "CL08",
    // "cl08.map" for "CL08.map"), or a copy holding a map under two cases, lists a level once
    #[cfg(unix)]
    #[test]
    fn a_map_under_other_cases_is_one_level() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("rr-levels-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let map = root.join("map");
        std::fs::create_dir_all(map.join("CL08")).unwrap();
        std::fs::write(map.join("CL08").join("CL08.map"), b"").unwrap();
        symlink("CL08.map", map.join("CL08").join("cl08.map")).unwrap();
        symlink("CL08", map.join("cl08")).unwrap();
        // A copy that holds the map under two cases as two files (no link) is one level too
        for dir in ["CL09", "cl09"] {
            std::fs::create_dir_all(map.join(dir)).unwrap();
            std::fs::write(map.join(dir).join(format!("{dir}.map")), b"").unwrap();
        }
        // Two maps of the same name that are different files are still two levels
        for dir in ["a", "b"] {
            std::fs::create_dir_all(map.join(dir)).unwrap();
            std::fs::write(map.join(dir).join("twin.map"), b"").unwrap();
        }
        let levels = list_levels_in(&map);
        assert_eq!(levels.iter().filter(|l| l.1.eq_ignore_ascii_case("cl08")).count(), 1, "{levels:?}");
        assert_eq!(levels.iter().filter(|l| l.1.eq_ignore_ascii_case("cl09")).count(), 1, "{levels:?}");
        assert_eq!(find_level_in(&map, "cl08"), Ok(map.join("CL08").join("CL08.map")));
        assert!(find_level_in(&map, "twin").is_err_and(|e| e.contains("matches several")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_mission_and_a_level_match_under_the_one_folding_rule() {
        let map = Path::new("data/map/CL\u{c9}/\u{c9}CLAIR.map");
        assert!(mission_is_for("\"\u{e9}clair.map\"\n\"cl\u{e9}\" // Map Directory\n", map), "a non-ASCII capital matches its lower case");
        assert!(!mission_is_for("\"other.map\"\n", map));
        let levels = vec![("CL\u{c9}".to_string(), "\u{c9}CLAIR".to_string(), PathBuf::from("x"))];
        assert!(pick_level(levels, "cl\u{e9}\\\u{e9}clair").is_ok(), "a backslash names the folder like a slash");
    }

    // The fallback once scanned plan text for the line above each BeginPlan, and named plans by
    // their first two lines as written. Reading with the plan reader must give the same places
    // in the same order (`--spawn N` counts in it), so the old scan is kept here as the measure.
    #[test]
    fn the_plan_reader_gives_the_fallback_the_places_the_text_scan_gave() {
        let plans: Vec<std::path::PathBuf> = crate::gamedata::list_every("data/plan").into_iter()
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln"))).collect();
        if plans.is_empty() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let scan = |text: &str| -> Vec<[f32; 3]> {
            let lines: Vec<&str> = text.lines().map(str::trim).collect();
            lines.iter().enumerate().filter(|(_, l)| **l == "BeginPlan").filter_map(|(i, _)| {
                let v: Vec<f32> = lines[..i].iter().rev().find(|l| !l.is_empty())?.split_whitespace().map_while(|n| n.parse().ok()).collect();
                (v.len() >= 3).then(|| [v[0], v[1], v[2]])
            }).collect()
        };
        let text_of = |p: &Path| String::from_utf8_lossy(&crate::gamedata::read(p).unwrap()).into_owned();
        // Every plan: the same places. Black Ops' 500 plans give each team one place; a team with
        // several (another game's or a mod's plans) is checked here too when the data has one, and
        // always by a_plan_says_where_each_team_starts.
        let mut several = 0;
        for p in &plans {
            let plan = crate::plan::read(p).unwrap_or_else(|e| panic!("{e:#}"));
            assert_eq!(plan_start_points(&plan), scan(&text_of(p)), "{}", p.display());
            several += plan.teams.iter().any(|t| t.has_plan && t.starts.len() > 1) as usize;
        }
        // Every map that falls back: the same list, so the same place for each --spawn N
        let old_is_for = |text: &str, map: &Path| {
            let name = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut lines = text.lines().map(str::trim);
            crate::gamedata::same_name(lines.next().unwrap_or(""), &name(map.file_name())) && crate::gamedata::same_name(lines.next().unwrap_or(""), &name(map.parent().and_then(Path::file_name)))
        };
        let mut fallbacks = 0;
        for (_, _, map) in list_levels() {
            if !multiplayer_spawns(&map).is_empty() {
                continue;
            }
            let defaults: Vec<String> = missions_of(&map).iter().filter_map(|t| {
                let name = t.lines().find(|l| l.contains("// Default Plan"))?.split('"').nth(1).map(crate::gamedata::fold)?;
                (!name.is_empty() && name != "none").then_some(name)
            }).collect();
            let mut mine: Vec<(bool, String)> = plans.iter().filter_map(|p| {
                let named = defaults.contains(&crate::gamedata::fold(&p.file_name()?.to_string_lossy()));
                let text = text_of(p);
                (named || old_is_for(&text, &map)).then_some((!named, text))
            }).collect();
            mine.sort_by_key(|(later, _)| *later);
            let mut old: Vec<[f32; 3]> = Vec::new();
            for p in mine.iter().flat_map(|(_, t)| scan(t)) {
                if !old.contains(&p) {
                    old.push(p);
                }
            }
            assert_eq!(plan_starts(&map), old, "{}", map.display());
            fallbacks += 1;
            if mine.iter().any(|(_, t)| crate::plan::parse(t).is_ok_and(|p| p.teams.iter().any(|t| t.has_plan && t.starts.len() > 1))) {
                println!("falls back with a team of several places: {} ({} places)", map.display(), old.len());
            }
        }
        assert!(fallbacks > 0, "no map falls back to its plans");
        println!("{} plans ({several} with a team of several places), {fallbacks} maps that fall back", plans.len());
    }

    #[test]
    fn a_plan_says_where_each_team_starts() {
        // Read by the plan reader. Each team with a plan block starts at the place written just
        // above its BeginPlan: the second team's last of two. The third has no plan block, so none.
        let plan = crate::plan::parse("BT08.map\nBT08 // the folder\nBT08.mis\n1\n\
            \"TeamMember0\" \"X\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\n\
            BT08.mis\n3\n0\n1\n30828.1 32724 37687.4 0\nBeginPlan\nMoveTo 30828.1 32724 37687.4 0\nMoveTo 31164.5 32724 37559.3 1\nEndPlan\n\
            1\n2\n29688 31952 33387.7 64\n29000 31952 33000 0\n\nBeginPlan\nEndPlan\n2\n1\n1 2 3 0\n").unwrap();
        assert_eq!(plan_start_points(&plan), [[30828.1, 32724.0, 37687.4], [29000.0, 31952.0, 33000.0]]);
        assert!(plan_is_for(&plan, Path::new("data/map/bt08/bt08.map")));
        assert!(!plan_is_for(&plan, Path::new("data/map/other/bt08.map")));
        // The missions' own plans, named the way the mission reader names them
        let named = |text: &str| crate::mission::default_plan_name(text).map(crate::gamedata::fold);
        assert_eq!(named("\"sp02.map\"\t// Map Filename\n\"TM09_mis.pln\"\t// Default Plan\n"), Some("tm09_mis.pln".to_string()));
        assert_eq!(named("\"NONE\"\t// Default Plan\n"), None);
        assert_eq!(named("\"\"\t// Default Plan\n"), None);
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
        let map = Path::new("data/map/m00/killhouse_2story_dbl.map");
        if !map.exists() {
            eprintln!("SKIPPED: no {}", map.display());
            return;
        }
        let pairs = find_bases(map);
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
    fn a_hunt_starts_at_the_base_farthest_from_the_terrorists() {
        let base = |name: &str, x: f32| Base { name: name.to_string(), corners: [[x, 0.0, 0.0], [x + 100.0, 0.0, 100.0]] };
        let pairs = [BasePair { name: "one".into(), blue: base("near", 0.0), gold: base("far", 9000.0) }, BasePair { name: "two".into(), blue: base("middle", 3000.0), gold: base("near too", 200.0) }];
        let (got, at) = farthest_base(&pairs, 4, &[[0.0, 0.0, 0.0]]).unwrap();
        assert_eq!(got.name, "far");
        assert_eq!(at, 9000.0);
        assert!(farthest_base(&[], 4, &[]).is_none());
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
