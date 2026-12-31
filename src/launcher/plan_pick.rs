//! The plans the launcher offers for a picked mission: its own default, the one last played, and the
//! saved ones. The launcher's own feature: which plans belong to a mission is decided here by the
//! rule below, not claimed to be the original's.
//!
//! A plan file belongs to a mission when its first three lines (the map, the map's folder, the mission file)
//! say so: the map and folder are the ones the mission is played on (when the level is known), and the mission
//! file's name, a folder before it dropped, is the mission's name or the one the mission's default plan has,
//! with that plan's kind of file. The rest of a file is read only for a file that belongs, so an unrelated or
//! broken file costs a few lines; a file that belongs but does not read is listed greyed with the reason.
//! With `map_plans`, the plans of the same map made for other kinds of mission follow (see `plan::maps`).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::plan::Plan;

/// The multiplayer plan is never offered
pub const MULTIPLAYER: &str = "multiplayer.pln";
/// The plan the last game was started from
pub const LAST_PLAYED: &str = "mileston.pln";

/// The level a mission is played on: its map file's name without extension, and the folder it is in
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    pub map: String,
    pub dir: String,
}

/// Why a parsed plan cannot be played as a picked plan (the men it holds fit no team size the team_size setting
/// offers, or a team with men has nowhere to start), or None. PLAY asks the size chosen (`launch_plan::fit_said`)
pub fn problem(plan: &Plan) -> Option<String> {
    problem_free(plan, None)
}

/// `problem`, a team with men and no start given one in the zones `free` (the launcher_free_start setting)
pub fn problem_free(plan: &Plan, free: Option<&[crate::mission::Zone]>) -> Option<String> {
    super::launch_plan::fit_free(plan, &plan.members, crate::plan::MOST_TEAM_SIZE, None, &super::launch_plan::no_start, free).err()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The mission's own plan (what `rr` plays when none is given)
    Default,
    /// The PLAN tab's own changes, not saved under a name
    Draft,
    /// The plan the last game was started from
    Last,
    Saved,
    /// Shipped or saved for another kind of mission on this map (`map_plans`)
    Map,
    /// The mission's map and file with no men, routes or orders (Start fresh)
    Fresh,
}

#[derive(Clone, Debug)]
pub struct PlanEntry {
    pub kind: Kind,
    /// What the list shows
    pub name: String,
    pub path: Option<PathBuf>,
    pub modified: Option<SystemTime>,
    /// The parsed plan, or why it could not be read
    pub plan: Result<Plan, String>,
}

impl PlanEntry {
    /// The men on each team that has any, in team order
    pub fn men_per_team(&self) -> Vec<usize> {
        let Ok(plan) = &self.plan else { return Vec::new() };
        (0..4).map(|t| plan.members.iter().filter(|m| m.team == t).count()).filter(|n| *n > 0).collect()
    }

    /// "2 teams · 3+2 men", or "no squad" for a plan with no men in it
    pub fn summary(&self) -> String {
        let men = self.men_per_team();
        if men.is_empty() {
            return "no squad".to_string();
        }
        let teams = men.len();
        let split: Vec<String> = men.iter().map(|n| n.to_string()).collect();
        format!("{teams} team{} · {} men", if teams == 1 { "" } else { "s" }, split.join("+"))
    }

    /// Whether the entry can be picked: the default always can, a file only when it read
    pub fn usable(&self) -> bool {
        self.plan.is_ok() || (self.kind == Kind::Default && self.path.is_none())
    }
}

/// A file's time as `YYYY-MM-DD HH:MM UTC`
pub fn date_text(t: SystemTime) -> String {
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Days since 1970-01-01 to a calendar date
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02} UTC", rest / 3_600, rest % 3_600 / 60)
}

fn read_plan(path: &Path) -> Result<Plan, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    // Latin-1, as the plan reader has it
    let text: String = bytes.iter().map(|&b| b as char).collect();
    crate::plan::parse(&text).map_err(|e| format!("{e:#}"))
}

fn stem(line: &str) -> &str {
    line.rsplit_once('.').map_or(line, |(s, _)| s)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The plans on offer for `mission`: the default first (`default` is its file, when the mission names one),
/// then the last played, then the saved ones, newest first. `dirs` are the plan folders, the user's first;
/// the default's own file, `multiplayer.pln` and other missions' plans are left out
pub fn list(mission: &str, default: Option<&Path>, level: Option<&Level>, dirs: &[PathBuf]) -> Vec<PlanEntry> {
    list_with(mission, default, level, dirs, &[])
}

/// The saved plans of a mission, the player's and the game's, for "open a saved plan"
pub fn saved(mission: &str, default: Option<&Path>, level: Option<&Level>, dirs: &[PathBuf]) -> Vec<PlanEntry> {
    list(mission, default, level, dirs).into_iter().filter(|e| e.kind == Kind::Saved).collect()
}

/// A listed plan opened in the PLAN tab, with its orders
pub fn open(entry: &PlanEntry) -> Result<crate::plan::orders_file::Loaded, String> {
    let path = entry.path.as_deref().ok_or_else(|| format!("{} has no file", entry.name))?;
    crate::plan::orders_file::load(path).map_err(|e| format!("{e:#}"))
}

/// The first man of `plan` whom the game's operatives (`ops`, none known: nothing checked) do not include
fn unknown_man(plan: &Plan, ops: &[crate::shell::roster_page::Operative]) -> Option<String> {
    if ops.is_empty() {
        return None;
    }
    plan.members.iter().find(|m| crate::shell::roster_page::operative_of(ops, m).is_none()).map(|m| format!("{} is not one of this game's operatives", m.name))
}

/// `list`, a plan naming a man who is not among `ops` greyed with that reason. Where a file name is in several folders
/// the first folder's copy that is this mission's is the one (another mission's copy hides nothing); two names for one
/// file are one entry; a link to the multiplayer plan is the multiplayer plan, a link to the plan last played is the plan
/// last played; the file the mission's own plan name stands for is the default
pub fn list_with(mission: &str, default: Option<&Path>, level: Option<&Level>, dirs: &[PathBuf], ops: &[crate::shell::roster_page::Operative]) -> Vec<PlanEntry> {
    list_free(mission, default, level, dirs, ops, None)
}

/// What the list needs to offer the plans made for the same map's other kinds of mission (`map_plans`)
#[derive(Clone, Debug, Default)]
pub struct MapPlans {
    /// Each kind's extension, lower case, and what a row of it is called
    pub names: Vec<(String, String)>,
    /// The mission file line, used when the mission names no default plan that says it
    pub line: String,
    /// The mission's insertion zones
    pub zones: Vec<crate::mission::Zone>,
    /// Whether a team that starts outside them is moved into one (`launcher_free_start`)
    pub relocate: bool,
    /// Whether the mission takes one operative
    pub alone: bool,
}

/// `list_free`, then (`maps`, on a level that is known) the plans of the same map made for another kind of mission, each
/// named by its kind (a file not named as the game names its own has its name too), by that name
#[allow(clippy::too_many_arguments)]
pub fn list_maps(mission: &str, default: Option<&Path>, level: Option<&Level>, dirs: &[PathBuf], ops: &[crate::shell::roster_page::Operative], free: Option<&[crate::mission::Zone]>, maps: Option<&MapPlans>) -> Vec<PlanEntry> {
    let mut out = list_free(mission, default, level, dirs, ops, free);
    let (Some(maps), Some(level)) = (maps, level) else { return out };
    let own = out[0].plan.as_ref().ok().map_or_else(|| maps.line.clone(), |p| p.mission.clone());
    let (mut names, mut files_seen) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    let listed: Vec<PathBuf> = out.iter().filter_map(|e| e.path.clone()).collect();
    let mut group: Vec<PlanEntry> = Vec::new();
    for path in dirs.iter().flat_map(|d| plan_files(d)) {
        let file = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let real = path.canonicalize().ok();
        let real_name = real.as_ref().and_then(|r| r.file_name()).map(|f| f.to_string_lossy().to_ascii_lowercase());
        // The multiplayer plan and the plan last played are not plans made for a kind of mission
        let not_one = [MULTIPLAYER, LAST_PLAYED, crate::plan::last_played::FILE].iter().any(|n| file.eq_ignore_ascii_case(n) || real_name.as_deref() == Some(*n));
        let lower = file.to_ascii_lowercase();
        if not_one || listed.iter().any(|l| same_file(l, &path)) || real.as_ref().is_some_and(|r| files_seen.contains(r)) {
            continue;
        }
        let (mut name, mut made_for) = (None, String::new());
        let read = read_if(&path, |head| {
            let Some(head) = head.filter(|h| crate::plan::maps::other_type(h, &level.map, &level.dir, &own)) else { return false };
            let kind = crate::plan::maps::kind(&head.2);
            made_for.clone_from(&kind);
            name = maps.names.iter().find(|(k, _)| *k == kind).map(|(_, label)| {
                let (line, file) = (stem(base_name(&head.2)).to_ascii_lowercase(), stem(&lower));
                if file == line || file == format!("{line}_{kind}") {
                    label.clone()
                } else {
                    format!("{label} ({})", stem(&path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default()))
                }
            });
            name.is_some()
        });
        let (Some((plan, modified)), Some(name)) = (read, name) else { continue };
        // A name is taken by the first folder's copy made for the same kind of mission
        if !names.insert((lower, made_for)) {
            continue;
        }
        if let Some(r) = real {
            files_seen.insert(r);
        }
        let plan = plan.and_then(|mut p| {
            crate::plan::maps::adopt(&mut p, &own, &maps.zones, maps.alone, maps.relocate)?;
            match problem_free(&p, free).or_else(|| unknown_man(&p, ops)) {
                Some(why) => Err(why),
                None => Ok(p),
            }
        });
        group.push(PlanEntry { kind: Kind::Map, name, path: Some(path), modified, plan });
    }
    group.sort_by(|a, b| a.name.cmp(&b.name));
    out.extend(group);
    out
}

/// The plan files of `dir`, by name
fn plan_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln"))).collect();
    files.sort();
    files
}

/// `list_with`, a plan whose team with men has no start kept usable when `free` (the mission's zones) can start it
pub fn list_free(mission: &str, default: Option<&Path>, level: Option<&Level>, dirs: &[PathBuf], ops: &[crate::shell::roster_page::Operative], free: Option<&[crate::mission::Zone]>) -> Vec<PlanEntry> {
    let default_name = default.and_then(|d| d.file_name()).map(|f| f.to_string_lossy().to_ascii_lowercase());
    let (mut names, mut files_seen) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    let default_plan = default.map(read_plan);
    let mission_dirs = crate::mission::mission_dirs(&crate::gamedata::search_path());
    let default_line = default_plan.as_ref().and_then(|p| p.as_ref().ok()).map(|p| p.mission.clone());
    let default_map = default_plan.as_ref().and_then(|p| p.as_ref().ok()).map(|p| p.map.clone());
    let mut out = vec![PlanEntry {
        kind: Kind::Default,
        name: "Default plan".to_string(),
        path: default.map(Path::to_path_buf),
        modified: default.and_then(|d| d.metadata().ok()).and_then(|m| m.modified().ok()),
        plan: default_plan.unwrap_or_else(|| Err("This mission names no plan".to_string())),
    }];
    let (mut last, mut last_copy) = (None, None);
    // A copy of any mission's plan means the milestone plan is not the one last played
    let has_copy = dirs.iter().any(|d| d.join(crate::plan::last_played::FILE).is_file());
    let mut saved: Vec<PlanEntry> = Vec::new();
    for dir in dirs {
        for path in plan_files(dir) {
            let file = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            let real = path.canonicalize().ok();
            let real_name = real.as_ref().and_then(|r| r.file_name()).map(|f| f.to_string_lossy().to_ascii_lowercase());
            if file.eq_ignore_ascii_case(MULTIPLAYER) || real_name.as_deref() == Some(MULTIPLAYER) || default.is_some_and(|d| same_file(d, &path)) {
                continue;
            }
            let lower = file.to_ascii_lowercase();
            // A name or a file is taken by the first copy that is this mission's: another mission's file of the same name
            // in an earlier folder hides nothing
            if default_name.as_deref() == Some(lower.as_str()) || names.contains(&lower) || real.as_ref().is_some_and(|r| files_seen.contains(r)) {
                continue;
            }
            // A file with no readable header is attributed by its name alone: it starts with the mission's name
            let read = read_if(&path, |head| match head {
                Some(head) => belongs(head, mission, default_line.as_deref(), default_map.as_deref(), level, &mission_dirs),
                None => file.to_ascii_lowercase().starts_with(&mission.to_ascii_lowercase()),
            });
            let Some((plan, modified)) = read else { continue };
            names.insert(lower);
            if let Some(r) = real {
                files_seen.insert(r);
            }
            let plan = plan.and_then(|p| match problem_free(&p, free).or_else(|| unknown_man(&p, ops)) {
                Some(why) => Err(why),
                None => Ok(p),
            });
            // Another name for the plan last played is still the plan last played. The copy of it (which outlives the
            // game's menus deleting the milestone plan, and follows every milestone plan rr writes) is read first, the
            // milestone plan only when there is no copy at all; two of one kind: the first folder's
            let copy = file.eq_ignore_ascii_case(crate::plan::last_played::FILE) || real_name.as_deref() == Some(crate::plan::last_played::FILE);
            if copy || file.eq_ignore_ascii_case(LAST_PLAYED) || real_name.as_deref() == Some(LAST_PLAYED) {
                let entry = PlanEntry { kind: Kind::Last, name: "Last played".to_string(), path: Some(path), modified, plan };
                if copy {
                    last_copy.get_or_insert(entry);
                } else if !has_copy {
                    last.get_or_insert(entry);
                }
            } else {
                saved.push(PlanEntry { kind: Kind::Saved, name: stem(&file).to_string(), path: Some(path), modified, plan });
            }
        }
    }
    // Newest first, whichever folder a file is in, then by name
    saved.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    out.extend(last_copy.or(last));
    out.extend(saved);
    out
}

/// The plan in `path` and its time, when `mine` says its first three lines (None: none could be read) are of the mission.
/// The file is opened once: the header, the rest and the time are all of the file that was opened, even when another
/// program puts a new file in its place meanwhile
fn read_if(path: &Path, mine: impl FnOnce(Option<&(String, String, String)>) -> bool) -> Option<(Result<Plan, String>, Option<SystemTime>)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path);
    let mut buf = Vec::new();
    let head = match &mut file {
        Ok(f) => f.by_ref().take(HEADER_BYTES).read_to_end(&mut buf).ok().and_then(|_| crate::plan::header(&latin1(&buf))),
        Err(_) => None,
    };
    if !mine(head.as_ref()) {
        return None;
    }
    let mut f = match file {
        Ok(f) => f,
        Err(e) => return Some((Err(e.to_string()), None)),
    };
    let modified = f.metadata().ok().and_then(|m| m.modified().ok());
    let plan = f.read_to_end(&mut buf).map_err(|e| e.to_string()).and_then(|_| crate::plan::parse(&latin1(&buf)).map_err(|e| format!("{e:#}")));
    Some((plan, modified))
}

/// Bytes as text, Latin-1, as the plan reader has it
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// The most of a file looked at for its header
const HEADER_BYTES: u64 = 2048;

/// The last part of a path as a plan names it (`mission\\BT02_ASL.asl` is `BT02_ASL.asl`)
fn base_name(line: &str) -> &str {
    line.rsplit(['/', '\\']).next().unwrap_or(line)
}

fn extension(line: &str) -> &str {
    base_name(line).rsplit_once('.').map_or("", |(_, e)| e)
}

fn belongs(head: &(String, String, String), mission: &str, default_line: Option<&str>, default_map: Option<&str>, level: Option<&Level>, dirs: &[PathBuf]) -> bool {
    let (map, dir, line) = head;
    if let Some(l) = level {
        let map_stem = base_name(map).rsplit_once('.').map_or(base_name(map), |(s, _)| s);
        // One plan shared by a map's times of day names none of their levels: what is saved from it names what it does
        let shared = default_map.is_some_and(|d| base_name(d).eq_ignore_ascii_case(base_name(map)));
        if !(map_stem.eq_ignore_ascii_case(&l.map) || shared) || !base_name(dir).eq_ignore_ascii_case(&l.dir) {
            return false;
        }
    }
    // A line that names the mission's file with its type, and otherwise the name that file goes by
    if base_name(line).eq_ignore_ascii_case(mission) {
        return true;
    }
    let name = crate::mission::name_in(dirs, line);
    match default_line {
        Some(d) => base_name(d).eq_ignore_ascii_case(base_name(line)) || (name.eq_ignore_ascii_case(mission) && extension(d).eq_ignore_ascii_case(extension(line))),
        None => name.eq_ignore_ascii_case(mission),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_text(mission: &str, men: &[(i32, &str)]) -> String {
        let mut s = format!("a.map\nA\n{mission}\n{}\n", men.len());
        for (team, name) in men {
            s += &format!("\"TeamMember0\" \"{name}\" \"[ No Designation ]\" 0 x.bmp x.act avatar {team} 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n");
        }
        s + &format!("{mission}\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n")
    }

    /// The same with a start for each of `teams` (the helper above gives team 0 alone)
    fn plan_teams(mission: &str, men: &[(i32, &str)], teams: &[i32]) -> String {
        let one = plan_text(mission, men);
        let (head, _) = one.split_once(&format!("{mission}\n1\n\n0\n1\n")).unwrap();
        let mut s = format!("{head}{mission}\n{}\n", teams.len());
        for t in teams {
            s += &format!("{t}\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n");
        }
        s
    }

    fn put(dir: &Path, name: &str, text: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }

    fn names(l: &[PlanEntry]) -> Vec<String> {
        l.iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn the_list_has_the_default_the_last_played_and_the_missions_saved_plans() {
        let t = tempfile::tempdir().unwrap();
        let (user, install) = (t.path().join("user"), t.path().join("install"));
        let default = put(&install, "BT02_ASL.pln", &plan_text("BT02_ASL.ASL", &[(0, "A")]));
        put(&user, "mine.pln", &plan_teams("BT02_ASL.ASL", &[(0, "A"), (0, "B"), (1, "C")], &[0, 1]));
        put(&user, "mileston.pln", &plan_text("bt02_asl.asl", &[(0, "A")]));
        put(&install, "BT02_ASL_other.pln", &plan_text("BT02_ASL.ASL", &[(1, "A")]));
        let l = list("bt02_asl", Some(&default), None, &[user, install]);
        assert_eq!(l[0].kind, Kind::Default);
        assert_eq!(l[1].kind, Kind::Last);
        let mut rest = names(&l[2..]);
        rest.sort();
        assert_eq!(rest, ["BT02_ASL_other", "mine"], "the default's own file is not listed twice");
        let mine = l.iter().find(|e| e.name == "mine").unwrap();
        assert_eq!(mine.men_per_team(), [2, 1]);
        assert_eq!(mine.summary(), "2 teams · 2+1 men");
    }

    #[test]
    fn other_missions_and_the_multiplayer_plan_are_not_offered() {
        let t = tempfile::tempdir().unwrap();
        put(t.path(), "elsewhere.pln", &plan_text("BT03_ASL.ASL", &[(0, "A")]));
        put(t.path(), "multiplayer.pln", &plan_text("BT02_ASL.ASL", &[(0, "A")]));
        put(t.path(), "mileston.pln", &plan_text("BT03_ASL.ASL", &[(0, "A")]));
        let l = list("BT02_ASL", None, None, &[t.path().to_path_buf()]);
        assert_eq!(names(&l), ["Default plan"]);
    }

    #[test]
    fn a_plan_that_does_not_read_is_greyed_with_its_reason_for_its_own_mission_only() {
        let t = tempfile::tempdir().unwrap();
        put(t.path(), "BT02_ASL_broken.pln", "not a plan\n");
        put(t.path(), "other_broken.pln", "not a plan\n");
        let l = list("BT02_ASL", None, None, &[t.path().to_path_buf()]);
        assert_eq!(names(&l), ["Default plan", "BT02_ASL_broken"]);
        assert!(!l[1].usable());
        assert!(l[1].plan.as_ref().unwrap_err().len() > 3);
        assert!(l[0].usable());
    }

    #[test]
    fn a_plan_naming_the_defaults_mission_line_matches_whatever_the_mission_is_called() {
        let t = tempfile::tempdir().unwrap();
        let default = put(t.path(), "BT02_mis.pln", &plan_text("BT02.mis", &[(0, "A")]));
        put(t.path(), "copy.pln", &plan_text("BT02.MIS", &[(0, "A")]));
        let l = list("bt02", Some(&default), None, &[t.path().to_path_buf()]);
        assert_eq!(names(&l), ["Default plan", "copy"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_name_in_two_folders_is_the_first_ones_two_names_for_a_file_are_one_and_a_link_to_the_multiplayer_plan_is_not_offered() {
        let t = tempfile::tempdir().unwrap();
        let (user, install) = (t.path().join("user"), t.path().join("install"));
        let default = put(&install, "BT02_ASL.pln", &plan_text("BT02_ASL.ASL", &[(0, "A")]));
        put(&user, "mine.pln", &plan_text("BT02_ASL.ASL", &[(0, "UserMan")]));
        put(&install, "Mine.PLN", &plan_text("BT02_ASL.ASL", &[(0, "InstallMan")]));
        // The name the default's own file has, in another folder: the default's, not a plan of its own
        put(&user, "bt02_asl.pln", &plan_text("BT02_ASL.ASL", &[(0, "Shadow")]));
        let real = put(&install, "real.pln", &plan_text("BT02_ASL.ASL", &[(0, "A")]));
        std::os::unix::fs::symlink(&real, user.join("alias.pln")).unwrap();
        let mp = put(&install, "multiplayer.pln", &plan_text("BT02_ASL.ASL", &[(0, "A")]));
        std::os::unix::fs::symlink(&mp, user.join("other.pln")).unwrap();
        let l = list("BT02_ASL", Some(&default), None, &[user, install]);
        let mut rest = names(&l[1..]);
        rest.sort();
        assert_eq!(rest.len(), 2, "{rest:?}");
        assert!(rest.contains(&"mine".to_string()), "the user's folder is searched first: {rest:?}");
        assert!(rest.contains(&"alias".to_string()) != rest.contains(&"real".to_string()), "one entry for one file: {rest:?}");
        let mine = l.iter().find(|e| e.name == "mine").unwrap();
        assert_eq!(mine.plan.as_ref().unwrap().members[0].name, "UserMan");
    }

    #[test]
    fn a_plan_naming_a_man_the_game_does_not_have_is_greyed_with_who() {
        use crate::shell::roster_page::Operative;
        let t = tempfile::tempdir().unwrap();
        let ops = vec![Operative { name: "A".into(), actor: "a.act".into(), ..Operative::default() }];
        put(t.path(), "BT02_ASL_a.pln", &plan_text("BT02_ASL.ASL", &[(0, "A")]));
        put(t.path(), "BT02_ASL_ghost.pln", &plan_text("BT02_ASL.ASL", &[(0, "A"), (0, "Ghost")]));
        let l = list_with("BT02_ASL", None, None, &[t.path().to_path_buf()], &ops);
        let ghost = l.iter().find(|e| e.name == "BT02_ASL_ghost").unwrap();
        assert!(!ghost.usable());
        assert!(ghost.plan.as_ref().unwrap_err().contains("Ghost"), "{:?}", ghost.plan);
        assert!(l.iter().find(|e| e.name == "BT02_ASL_a").unwrap().usable());
        // With no operatives known, nothing is checked
        let l = list_with("BT02_ASL", None, None, &[t.path().to_path_buf()], &[]);
        assert!(l.iter().all(|e| e.usable()));
    }

    #[test]
    fn a_plan_with_men_on_a_team_it_has_no_start_for_is_usable_when_a_zone_can_start_it() {
        let plan = crate::plan::parse(&plan_text("BT02_ASL.ASL", &[(0, "A"), (2, "B")])).unwrap();
        let zones = [crate::mission::Zone::new([0.0; 3], [10.0; 3])];
        assert!(problem(&plan).is_some());
        assert_eq!(problem_free(&plan, None), problem(&plan), "setting off: refused as before");
        assert_eq!(problem_free(&plan, Some(&[])), problem(&plan), "no zones: refused");
        assert_eq!(problem_free(&plan, Some(&zones)), None);
        let t = tempfile::tempdir().unwrap();
        put(t.path(), "BT02_ASL_x.pln", &plan_text("BT02_ASL.ASL", &[(0, "A"), (2, "B")]));
        let dirs = [t.path().to_path_buf()];
        assert!(!list_free("BT02_ASL", None, None, &dirs, &[], None).iter().find(|e| e.name == "BT02_ASL_x").unwrap().usable());
        assert!(list_free("BT02_ASL", None, None, &dirs, &[], Some(&zones)).iter().find(|e| e.name == "BT02_ASL_x").unwrap().usable());
    }

    fn map_plans(relocate: bool) -> MapPlans {
        let names = [("hrc", "Hostage rescue plan"), ("tht", "Terrorist hunt plan"), ("mis", "Campaign plan"), ("asl", "Assault plan")];
        MapPlans { names: names.map(|(a, b)| (a.to_string(), b.to_string())).to_vec(), line: "A.mis".into(), zones: Vec::new(), relocate, alone: false }
    }

    #[test]
    fn plans_of_the_same_maps_other_kinds_of_mission_follow_the_missions_own() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("plan");
        let level = Level { map: "a".into(), dir: "A".into() };
        let man = [(0, "Chavez")];
        let default = put(&own, "a_mis.pln", &plan_text("A.mis", &man));
        put(&own, "mine.pln", &plan_text("A.mis", &man));
        put(&own, "a_tht.pln", &plan_text("A_THT.tht", &man));
        put(&own, "a_hrc.pln", &plan_text("A_HRC.HRC", &man));
        put(&own, "squad two.pln", &plan_text("A_HRC.HRC", &man));
        put(&own, "a_trn.pln", &plan_text("A_TRN.trn", &man));
        put(&own, "mileston.pln", &plan_text("A_ASL.asl", &man));
        put(&own, "far.pln", &plan_on("b.map", "B", "A_HRC.HRC", &man));
        let dirs = [own.clone()];
        let got = list_maps("A", Some(&default), Some(&level), &dirs, &[], None, Some(&map_plans(true)));
        assert_eq!(names(&got), ["Default plan", "mine", "Hostage rescue plan", "Hostage rescue plan (squad two)", "Terrorist hunt plan"]);
        let tht = &got[4];
        assert_eq!((tht.kind, tht.men_per_team()), (Kind::Map, vec![1]));
        assert_eq!(tht.plan.as_ref().unwrap().mission, "A.mis", "saved again it is this mission's");
        // Off, and on a level that is not known: the list as it was
        let off = list_maps("A", Some(&default), Some(&level), &dirs, &[], None, None);
        assert_eq!(names(&off), names(&list_free("A", Some(&default), Some(&level), &dirs, &[], None)));
        assert_eq!(names(&off), ["Default plan", "mine"]);
        assert_eq!(names(&list_maps("A", Some(&default), None, &dirs, &[], None, Some(&map_plans(true)))), names(&list_free("A", Some(&default), None, &dirs, &[], None)));
    }

    #[test]
    fn a_maps_plan_this_mission_cannot_start_is_greyed_with_why() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("plan");
        let level = Level { map: "a".into(), dir: "A".into() };
        put(&own, "a_tht.pln", &plan_text("A_THT.tht", &[(0, "Chavez")]));
        let mut m = map_plans(false);
        m.zones = vec![crate::mission::Zone::new([900.0, 0.0, 900.0], [910.0, 0.0, 910.0])];
        let got = list_maps("A", None, Some(&level), &[own.clone()], &[], None, Some(&m));
        assert_eq!(names(&got), ["Default plan", "Terrorist hunt plan"]);
        assert!(!got[1].usable() && got[1].plan.as_ref().unwrap_err().contains("insertion zone"), "{:?}", got[1].plan);
        m.relocate = true;
        let got = list_maps("A", None, Some(&level), &[own], &[], None, Some(&m));
        assert_eq!(got[1].plan.as_ref().unwrap().teams[0].starts, [([905.0, 0.0, 905.0], 0)]);
    }

    #[test]
    fn a_saved_copy_of_another_kind_does_not_hide_the_games_file_of_that_name() {
        let dir = tempfile::tempdir().unwrap();
        let (user, game) = (dir.path().join("user"), dir.path().join("game"));
        let level = Level { map: "a".into(), dir: "A".into() };
        put(&user, "a_hrc.pln", &plan_text("A.mis", &[(0, "Chavez")]));
        put(&game, "a_hrc.pln", &plan_text("A_HRC.hrc", &[(0, "Chavez")]));
        let mut m = map_plans(true);
        m.line = "A_THT.tht".into();
        let got = list_maps("A_THT", None, Some(&level), &[user, game], &[], None, Some(&m));
        assert_eq!(names(&got), ["Default plan", "Campaign plan (a_hrc)", "Hostage rescue plan"]);
    }

    #[test]
    fn a_missing_folder_lists_only_the_default() {
        let l = list("x", None, None, &[PathBuf::from("/nonexistent-plan-dir")]);
        assert_eq!(names(&l), ["Default plan"]);
    }

    #[test]
    fn dates_read_as_year_month_day_and_time() {
        let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_766_016_000 + 14 * 3_600 + 5 * 60);
        assert_eq!(date_text(t), "2025-12-18 14:05 UTC");
    }

    /// A plan text whose map, folder and mission line are given
    fn plan_on(map: &str, dir: &str, mission: &str, men: &[(i32, &str)]) -> String {
        plan_text(mission, men).replacen("a.map\nA\n", &format!("{map}\n{dir}\n"), 1)
    }

    /// One plan shared by a map's times of day names none of their levels, and so does every plan saved from it
    #[test]
    fn a_plan_saved_from_a_shared_default_plan_is_listed() {
        let t = tempfile::tempdir().unwrap();
        let own = t.path().join("own");
        std::fs::create_dir_all(&own).unwrap();
        let on = |map: &str| plan_text("FORT_THT.THT", &[(0, "A")]).replacen("a.map\nA\n", &format!("{map}\nfort\n"), 1);
        let default = t.path().join("fort_tht.pln");
        std::fs::write(&default, on("fort.map")).unwrap();
        std::fs::write(own.join("mine.pln"), on("fort.map")).unwrap();
        std::fs::write(own.join("night.pln"), on("fort_night.map")).unwrap();
        let level = Level { map: "fort_dawn".into(), dir: "fort".into() };
        let l = saved("fort_dawn_tht", Some(&default), Some(&level), &[own]);
        assert_eq!(l.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["mine"], "not the plan made on another level");
    }

    #[test]
    fn a_plan_of_another_map_is_not_offered_for_a_mission_that_shares_its_alias() {
        // Two missions name one default plan (cl09_tht.pln) but play on different levels
        let t = tempfile::tempdir().unwrap();
        let default = put(t.path(), "CL09_THT.pln", &plan_on("CL09.MAP", "CL09", "CL09_THT.tht", &[(0, "A")]));
        put(t.path(), "mine.pln", &plan_on("CL09.MAP", "CL09", "CL09_THT.tht", &[(0, "A")]));
        let mint = Level { map: "mint".into(), dir: "mint".into() };
        let l = list("MP_RS06_THT", Some(&default), Some(&mint), &[t.path().to_path_buf()]);
        assert_eq!(names(&l), ["Default plan"], "the copy's map is CL09, the mission's is mint");
        let own = Level { map: "CL09".into(), dir: "cl09".into() };
        let l = list("CL09_THT", Some(&default), Some(&own), &[t.path().to_path_buf()]);
        assert_eq!(names(&l), ["Default plan", "mine"], "on its own level the same copy is offered");
    }

    #[test]
    fn the_mission_line_is_compared_by_its_file_name_and_kind() {
        let t = tempfile::tempdir().unwrap();
        let default = put(t.path(), "BT02_ASL.pln", &plan_text("BT02_ASL.ASL", &[(0, "A")]));
        put(t.path(), "prefixed.pln", &plan_text("mission\\BT02_ASL.asl", &[(0, "A")]));
        put(t.path(), "wrongkind.pln", &plan_text("BT02_ASL.DEF", &[(0, "A")]));
        let l = list("BT02_ASL", Some(&default), None, &[t.path().to_path_buf()]);
        assert_eq!(names(&l), ["Default plan", "prefixed"]);
    }

    #[test]
    fn a_plan_whose_men_do_not_fit_is_greyed_with_the_reason() {
        let t = tempfile::tempdir().unwrap();
        // Past what the team size setting allows at its most (six a team, 24 in all): seven on a team, 25 in all
        put(t.path(), "seven.pln", &plan_text("M.THT", &(0..7).map(|_| (0, "A")).collect::<Vec<_>>()));
        put(t.path(), "many.pln", &plan_text("M.THT", &(0..25).map(|i| (i % 4, "X")).collect::<Vec<_>>()));
        put(t.path(), "none.pln", &plan_text("M.THT", &[(-1, "A")]));
        put(t.path(), "ok.pln", &plan_text("M.THT", &[(0, "A")]));
        // Five on a team is offered: PLAY asks the size chosen, and a roster at four takes it with the fifth named off
        put(t.path(), "five.pln", &plan_text("M.THT", &[(0, "A"), (0, "B"), (0, "C"), (0, "D"), (0, "E")]));
        let l = list("M", None, None, &[t.path().to_path_buf()]);
        let by = |n: &str| l.iter().find(|e| e.name == n).unwrap();
        for bad in ["seven", "many", "none"] {
            assert!(!by(bad).usable(), "{bad}");
            assert!(by(bad).plan.as_ref().unwrap_err().len() > 8, "{bad}");
        }
        assert!(by("ok").usable());
        assert!(by("five").usable());
    }

    #[test]
    fn a_team_with_men_and_no_start_in_the_plan_is_greyed() {
        let t = tempfile::tempdir().unwrap();
        // Team 2 has a man but the plan gives only team 0 a start
        put(t.path(), "nostart.pln", &plan_text("M.THT", &[(0, "A"), (2, "B")]));
        let l = list("M", None, None, &[t.path().to_path_buf()]);
        let e = l.iter().find(|e| e.name == "nostart").unwrap();
        assert!(!e.usable());
        assert!(e.plan.as_ref().unwrap_err().to_lowercase().contains("start"), "{:?}", e.plan);
    }

    #[test]
    fn a_plan_with_an_absurd_count_is_a_greyed_row_and_a_foreign_file_is_not_read_at_all() {
        let t = tempfile::tempdir().unwrap();
        let bad = plan_text("M.THT", &[(0, "A")]).replace("\"a.THT\"\n\n", "\"a.THT\"\n\"Primary+\" \"p.wpn\" 1 \"x\"\n\"u\"\n18446744073709551615\n\n");
        put(t.path(), "M_bad.pln", &bad);
        put(t.path(), "other.pln", &bad.replacen("M.THT", "Z.THT", 1));
        let l = list("M", None, None, &[t.path().to_path_buf()]);
        assert_eq!(names(&l), ["Default plan", "M_bad"]);
        assert!(!l[1].usable());
    }

    #[test]
    fn a_plan_with_an_intact_header_but_a_broken_body_is_greyed_whatever_its_name() {
        let t = tempfile::tempdir().unwrap();
        put(t.path(), "weird.pln", "a.map\nA\nM.THT\n3\ntruncated\n");
        put(t.path(), "other.pln", "a.map\nA\nZ.THT\n3\ntruncated\n");
        let l = list("M", None, None, &[t.path().to_path_buf()]);
        assert_eq!(names(&l), ["Default plan", "weird"]);
        assert!(!l[1].usable());
    }

    #[test]
    fn a_default_plan_that_does_not_read_cannot_be_picked_but_a_missing_one_can() {
        let t = tempfile::tempdir().unwrap();
        let broken = put(t.path(), "D.pln", "junk\n");
        assert!(!list("D", Some(&broken), None, &[]).remove(0).usable());
        assert!(list("D", None, None, &[]).remove(0).usable(), "the mission names no plan: rr plays it as it is");
    }

    #[test]
    fn a_plan_replaced_while_its_header_is_read_is_parsed_from_the_file_whose_header_was_read() {
        let t = tempfile::tempdir().unwrap();
        let file = put(t.path(), "mine.pln", &plan_text("M.THT", &[(0, "MissionMan")]));
        let other = put(t.path(), "next.tmp", &plan_text("N.THT", &[(0, "OtherMan")]));
        let read = read_if(&file, |head| {
            let mine = head.is_some_and(|h| belongs(h, "M", None, None, None, &[]));
            // Another program saves N's plan over the file the moment its header was taken as M's
            std::fs::rename(&other, &file).unwrap();
            mine
        });
        let (plan, _) = read.expect("the header said M");
        let plan = plan.unwrap();
        assert_eq!(plan.mission, "M.THT", "the body read is another file's");
        assert_eq!(plan.members[0].name, "MissionMan");
    }

    #[test]
    fn a_users_file_for_another_mission_does_not_hide_the_installs_file_of_the_same_name() {
        let t = tempfile::tempdir().unwrap();
        let (user, install) = (t.path().join("user"), t.path().join("install"));
        put(&user, "mine.pln", &plan_text("N.THT", &[(0, "ForN")]));
        put(&install, "Mine.PLN", &plan_text("M.THT", &[(0, "ForM")]));
        let l = list("M", None, None, &[user.clone(), install.clone()]);
        assert_eq!(names(&l), ["Default plan", "Mine"], "the install's plan for M is offered");
        assert_eq!(l[1].plan.as_ref().unwrap().members[0].name, "ForM");
        let l = list("N", None, None, &[user, install]);
        assert_eq!(names(&l), ["Default plan", "mine"], "the user's file is the one for N");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_plan_last_played_does_not_take_its_place() {
        let t = tempfile::tempdir().unwrap();
        let last = put(t.path(), LAST_PLAYED, &plan_text("M.THT", &[(0, "A")]));
        // Sorted before the milestone, so read first
        std::os::unix::fs::symlink(&last, t.path().join("another.pln")).unwrap();
        let l = list("M", None, None, &[t.path().to_path_buf()]);
        assert_eq!(l.iter().filter(|e| e.kind == Kind::Last).count(), 1, "{:?}", names(&l));
        assert_eq!(l.len(), 2, "one file, one entry: {:?}", names(&l));
    }

    #[test]
    fn dates_say_which_zone_they_are_in() {
        assert!(date_text(SystemTime::UNIX_EPOCH).ends_with("UTC"));
    }

    #[test]
    fn the_saved_plans_of_the_mission_open_with_their_orders() {
        let dir = tempfile::tempdir().unwrap();
        let (mine, game) = (dir.path().join("mine"), dir.path().join("game"));
        for d in [&mine, &game] {
            std::fs::create_dir_all(d).unwrap();
        }
        let text = "a.map\nA\nA.THT\n0\nA.THT\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n";
        for f in [mine.join("night.pln"), game.join("shipped.pln"), mine.join("mileston.pln")] {
            std::fs::write(f, text).unwrap();
        }
        std::fs::write(mine.join("other.pln"), text.replace("A.THT", "B.THT")).unwrap();
        std::fs::write(mine.join("night.orders.json"), "{\"format\":9}").unwrap();
        let got = saved("A", None, None, &[mine.clone(), game]);
        let mut names: Vec<&str> = got.iter().map(|e| e.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["night", "shipped"]);
        assert!(got.iter().all(|e| e.modified.is_some()));
        let night = got.iter().find(|e| e.name == "night").unwrap();
        let loaded = open(night).unwrap();
        assert_eq!(loaded.problem, Some(crate::plan::orders_file::Error::Newer));
        assert_eq!(loaded.doc.route(0).map(<[_]>::len), Some(1));
        let gone = PlanEntry { path: Some(mine.join("gone.pln")), ..night.clone() };
        assert!(open(&gone).is_err());
    }
}

#[cfg(test)]
mod one_shot_lines {
    use super::*;

    #[test]
    fn a_hunts_plan_is_the_hunts_and_not_the_campaign_missions() {
        let d = tempfile::tempdir().unwrap();
        for f in ["rm07.mis", "rm07.tht", "bt02_tht.tht"] {
            std::fs::write(d.path().join(f), "x").unwrap();
        }
        let dirs = [d.path().to_path_buf()];
        let of = |mission: &str, line: &str| belongs(&("a.map".into(), "A".into(), line.into()), mission, None, None, None, &dirs);
        assert!(of("rm07.tht", "RM07.THT"));
        assert!(!of("rm07", "RM07.THT"), "not the campaign's");
        assert!(of("rm07", "RM07.MIS"));
        assert!(!of("rm07.tht", "RM07.MIS"));
        assert!(of("bt02_tht", "BT02_THT.THT"), "a mission of one file of its name");
        // With the campaign's default plan as the hunt's own
        assert!(belongs(&("a.map".into(), "A".into(), "RM07.THT".into()), "rm07.tht", Some("RM07.MIS"), None, None, &dirs));
    }
}
