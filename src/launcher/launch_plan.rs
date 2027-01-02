//! The squad the OPERATORS and GEAR screens built, as a plan `rr` can be started with (`--plan`):
//! the mission's own plan (its teams, where they start, their routes) with the roster's members
//! (their teams, order and kit) in place of its own.

use crate::plan::Plan;
use crate::plan::Member;
use crate::mission::Difficulty;
use super::keep_file;
use crate::plan::orders::{Kept, PlanDoc};
use crate::plan::orders_file;
use std::path::{Path, PathBuf};

/// Whether `members` can be seated by the plan `base`: no more men than the roster and its teams hold, every man on a
/// team of the four, and a start for every team with men in the team's first definition (the one the game starts from).
/// The reason when they cannot
pub fn fit(base: &Plan, members: &[Member]) -> Result<(), String> {
    fit_said(base, members, crate::plan::TEAM_SIZE, None, &no_start)
}

/// Our words for a team with men that the plan has no start for (`fit`'s, where the game's text is not at hand)
pub fn no_start(team: usize) -> String {
    format!("This mission has no start for team {}", team + 1)
}

/// `fit` for teams of `size` (the team_size setting; the roster then holds `roster_cap` of it), a team with men and no
/// start refused in `no_start`'s words for that team
pub fn fit_said(base: &Plan, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String) -> Result<(), String> {
    fit_free(base, members, size, level, no_start, None)
}

/// `fit_said`, a team with men and no start fitted when `free` (the mission's zones) can start it
pub fn fit_free(base: &Plan, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String, free: Option<&[crate::mission::Zone]>) -> Result<(), String> {
    let men = fit_counts(members, size, level)?;
    for (team, n) in men.iter().enumerate() {
        if *n > 0 && !can_start(base, team) && !free.is_some_and(|z| !z.is_empty()) {
            return Err(no_start(team));
        }
    }
    Ok(())
}

/// The men each team takes of `members`, refused when the squad or a team holds more than it may
fn fit_counts(members: &[Member], size: usize, level: Option<usize>) -> Result<[usize; crate::shell::roster_page::TEAMS], String> {
    use crate::shell::roster_page::{roster_cap, MOST_ON_ROSTER, TEAMS};
    // The level's own cap (MaxOperatives, LONE WOLF's one) holds at any size
    let most = level.map_or(roster_cap(size, MOST_ON_ROSTER), |c| c.min(size * TEAMS));
    if members.len() > most {
        return Err(format!("A squad holds at most {most} men, this one has {}", members.len()));
    }
    let mut men = [0usize; TEAMS];
    for m in members {
        match usize::try_from(m.team).ok().filter(|t| *t < TEAMS) {
            Some(t) => men[t] += 1,
            None => return Err(format!("{} is on no team", m.name)),
        }
    }
    for (team, n) in men.iter().enumerate() {
        if *n > size {
            return Err(format!("A team holds at most {size} men, team {} has {n}", team + 1));
        }
    }
    Ok(men)
}

/// The plan the game's planning is handed: `with_base_free`, but a team with men and no start goes as it is, there to
/// be planned (PLAY still refuses it)
pub fn with_base_for_planning(mut base: Plan, members: &[Member], size: usize, level: Option<usize>, free: Option<&[crate::mission::Zone]>) -> Result<Plan, String> {
    if let Some(zones) = free {
        give_free_starts(&mut base, members, zones);
    }
    let men = fit_counts(members, size, level)?;
    for (team, n) in men.iter().enumerate() {
        if *n > 0 && !base.teams.iter().any(|t| t.number as usize == team) {
            base.teams.push(crate::plan::Team { number: team as u32, ..Default::default() });
        }
    }
    base.members = members.to_vec();
    if let Some(team) = crate::shell::plan_pages::player_team(&base) {
        crate::shell::plan_pages::lead_team(&mut base, team);
    }
    Ok(base)
}

/// Whether the plan `base` can start `team`: the team's first definition (the one the game starts from) has a start
pub fn can_start(base: &Plan, team: usize) -> bool {
    base.teams.iter().find(|t| t.number as usize == team).is_some_and(|t| !t.starts.is_empty())
}

/// Which of the four teams the plan `base` can start (`can_start`)
pub fn starts(base: &Plan) -> [bool; crate::shell::roster_page::TEAMS] {
    std::array::from_fn(|team| can_start(base, team))
}

/// The mission's plan `base` with `members` as its roster; the player leads the first team with a man.
/// An error says why the squad cannot be carried by this mission (a team it has no start for)
pub fn with_base(base: Plan, members: &[Member]) -> Result<Plan, String> {
    with_base_said(base, members, crate::plan::TEAM_SIZE, None, &no_start)
}

/// `with_base`, a team with men and no start refused in `no_start`'s words
pub fn with_base_said(base: Plan, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String) -> Result<Plan, String> {
    with_base_free(base, members, size, level, no_start, None)
}

/// A start for a team with men that the plan has none for, in the first of `zones` with the fewest teams; None
/// when there is no zone. The point is on the zone's floor, its centre or beside the teams there, the heading 0, no route.
/// The launcher's own feature (`launcher_free_start`), not a rule of the game
pub fn free_start(base: &Plan, _team: usize, zones: &[crate::mission::Zone]) -> Option<([f32; 3], i32)> {
    crate::plan::maps::free_start(base, zones)
}

/// Gives each team that has men in `members` and no start in `base` one from `free_start`, in team order, no route.
/// A team the mission has no zone for is left as it is (the fit then refuses it)
fn give_free_starts(base: &mut Plan, members: &[Member], zones: &[crate::mission::Zone]) {
    for team in 0..crate::shell::roster_page::TEAMS {
        if !members.iter().any(|m| usize::try_from(m.team) == Ok(team)) || can_start(base, team) {
            continue;
        }
        let Some(start) = free_start(base, team, zones) else { continue };
        match base.teams.iter_mut().find(|t| t.number as usize == team) {
            Some(t) => t.starts.push(start),
            None => base.teams.push(crate::plan::Team { number: team as u32, starts: vec![start], ..Default::default() }),
        }
    }
}

/// `with_base_said`; `free` is the mission's insertion zones when the launcher gives a team with men and no start one
/// (`launcher_free_start` on), None when it refuses such a team
pub fn with_base_free(mut base: Plan, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String, free: Option<&[crate::mission::Zone]>) -> Result<Plan, String> {
    if members.is_empty() {
        return Err("The roster is empty".to_string());
    }
    if let Some(zones) = free {
        give_free_starts(&mut base, members, zones);
    }
    fit_said(&base, members, size, level, no_start)?;
    base.members = members.to_vec();
    if let Some(team) = crate::shell::plan_pages::player_team(&base) {
        crate::shell::plan_pages::lead_team(&mut base, team);
    }
    Ok(base)
}

/// The one rule PLAY follows on every screen: the plan to start the mission from, or None to start it as `rr` would
/// (its own plan, nobody put on a squad). `picked` is the plan chosen in the launcher, `default` the mission's own plan
/// (read only when nothing was picked), `members` the roster. A picked plan or a roster makes a plan; a roster alone goes
/// into the mission's own plan; a picked plan with an emptied roster is refused (one with no men of its own is played as it is)
pub fn squad_for(picked: Option<Plan>, default: impl FnOnce() -> Option<Plan>, members: &[Member]) -> Result<Option<Plan>, String> {
    squad_for_said(picked, default, members, crate::plan::TEAM_SIZE, None, &no_start)
}

/// `squad_for`, a team with men and no start refused in `no_start`'s words (the game's own status prompt, PLAY's)
pub fn squad_for_said(picked: Option<Plan>, default: impl FnOnce() -> Option<Plan>, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String) -> Result<Option<Plan>, String> {
    squad_for_free(picked, default, members, size, level, no_start, None)
}

/// The insertion zones of `mission` at `difficulty` (none when the mission or its zones are not found)
pub fn zones_for(mission: &str, difficulty: crate::mission::Difficulty) -> Vec<crate::mission::Zone> {
    crate::mission::named(mission, difficulty).map(|f| crate::mission::layout(&f).insertions).unwrap_or_default()
}

/// `starts` when the launcher gives a team with no start one (`free` the mission's zones, see `with_base_free`): every
/// team can start when the mission has a zone
pub fn starts_free(base: &Plan, free: Option<&[crate::mission::Zone]>) -> [bool; crate::shell::roster_page::TEAMS] {
    let free = free.is_some_and(|z| !z.is_empty());
    std::array::from_fn(|team| free || can_start(base, team))
}

/// `squad_for_said`, a team with men and no start given one in `free`'s zones when `free` is Some (see `with_base_free`)
pub fn squad_for_free(picked: Option<Plan>, default: impl FnOnce() -> Option<Plan>, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String, free: Option<&[crate::mission::Zone]>) -> Result<Option<Plan>, String> {
    if picked.is_none() && members.is_empty() {
        return Ok(None);
    }
    let base = match picked {
        Some(p) => p,
        None => default().ok_or_else(|| "This mission has no plan to put your squad in".to_string())?,
    };
    if members.is_empty() {
        // The roster is the player's once a plan is picked: emptied, it stays empty
        return if base.members.is_empty() { Ok(Some(base)) } else { Err("The roster is empty: put men on it, or pick the plan again".to_string()) };
    }
    with_base_free(base, members, size, level, no_start, free).map(Some)
}

/// Writes the plan a launch starts from under the launcher's data folder `data`: the file `rr` is given with `--plan`
pub fn write_launched(plan: &Plan, data: &std::path::Path, mission: &str) -> Result<std::path::PathBuf, String> {
    write(plan, &data.join("launch-plans"), mission)
}

/// Keeps `plan` as the plan last played (`plan/mileston.pln` under `data`, where the list of plans looks for it, and our
/// copy of it beside, which the game's menus never delete), once the
/// game is running: written whole beside it under a name of this launch's own (never another launcher's file), then
/// moved over it, so the file is the old one or the new one, never half of either. What could not be done is said, and
/// nothing of it is left
pub fn record_last_played(plan: &Plan, data: &std::path::Path) -> Result<(), String> {
    let last = crate::plan::write::milestone_in(data);
    let dir = last.parent().ok_or_else(|| format!("{}: no folder", last.display()))?;
    let part = write_new(plan, dir, "mileston", "pln.part")?;
    std::fs::rename(&part, &last).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("{}: {e}", last.display())
    })?;
    // An orders file left by an earlier game's plan is not this one's
    orders_file::remove_beside(&last);
    orders_file::remove_beside(&crate::plan::last_played::path(data));
    // The copy, which outlives the game's menus deleting the milestone plan: written from the plan itself, so it
    // never hangs on the milestone plan still being there. One that cannot be put in place is taken away, so it
    // never names an older plan
    let copy = crate::plan::last_played::path(data);
    let part = write_new(plan, dir, crate::plan::last_played::FILE, "part")?;
    std::fs::rename(&part, &copy).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&copy);
        format!("{}: {e}", copy.display())
    })
}

/// A plan with nothing in it for the mission of `file` (an added hunt goes by its own name, its map is its Lone Wolf
/// mission's)
fn empty_plan(file: &std::path::Path) -> Option<Plan> {
    let (from, own) = match crate::mission::extra_hunt_source(file) {
        Some(lone) => (lone, file.to_path_buf()),
        None => crate::mission::definition(file).map(|d| (d.clone(), d))?,
    };
    let text = String::from_utf8_lossy(&std::fs::read(from).ok()?).into_owned();
    let (map, dir, _) = crate::shell::content::mission_header(&text)?;
    Some(Plan { map, dir, mission: own.file_name()?.to_string_lossy().into_owned(), ..Plan::default() })
}

/// The mission's own plan at `difficulty`, as `rr` would start it. One that names none has an empty one for its squad,
/// as the game's own planning opens it
pub fn base_for(mission: &str, difficulty: crate::mission::Difficulty) -> Option<Plan> {
    crate::plan::planner::Planner::enter(mission, difficulty, None).map(|p| p.plan)
        .or_else(|| empty_plan(&crate::mission::named(mission, difficulty)?))
}

/// Writes the squad's plan for `mission` into `dir` (the launcher's own folder) under a name of this launch's own, so
/// two launchers never hand their games one file, and gives its path
pub fn write(plan: &Plan, dir: &std::path::Path, mission: &str) -> Result<std::path::PathBuf, String> {
    write_new(plan, dir, &format!("squad-{}", mission.to_ascii_lowercase()), "pln")
}

/// Writes `plan` (Latin-1, as `plan::write::save` does) to a new file `<stem>.<this launch's tag>.<ext>` in `dir`, made
/// only when no file has that name, and flushed to the disk before its path is given. A write that fails leaves nothing
fn write_new(plan: &Plan, dir: &std::path::Path, stem: &str, ext: &str) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let bytes: Vec<u8> = crate::plan::write::plan_text(plan).chars().map(|c| u8::try_from(c as u32).unwrap_or(b'?')).collect();
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let file = dir.join(format!("{stem}.{}-{n}.{ext}", std::process::id()));
        let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
            Ok(f) => f,
            // Left by an earlier program that had this process's number: the next count
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        return match f.write_all(&bytes).and_then(|_| f.sync_all()) {
            Ok(()) => Ok(file),
            Err(e) => {
                drop(f);
                let _ = std::fs::remove_file(&file);
                Err(format!("{}: {e}", file.display()))
            }
        };
    }
}

// ---- the PLAN tab's files

/// How long after the last edit the draft is written, in seconds
pub const DRAFT_WAIT: f64 = 0.6;
/// The longest name a plan is saved under, in characters: what the game's own name box holds with the file's `.pln`
pub const MOST_NAME: usize = crate::shell::plan_pages::NAME_MAX - ".pln".len();
/// Said when PLAY is stopped
pub const CANNOT_SAVE: &str = "Your plan could not be saved, so the mission would use the old one. Free some disk space and try again.";

const LEVELS: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard];

/// Where the draft of a mission at a difficulty is kept under the launcher's data folder
pub fn draft_path(data: &Path, mission: &str, difficulty: Difficulty) -> PathBuf {
    let level = format!("{difficulty:?}").to_lowercase();
    data.join("plan-drafts").join(format!("{}_{level}.pln", mission.to_ascii_lowercase()))
}

/// The file beside a draft that names the saved plan it is worked on from
fn current_file(draft: &Path) -> PathBuf {
    draft.with_extension("saved")
}

fn read_current(draft: &Path) -> Option<Current> {
    let text = keep_file::read(&current_file(draft)).ok()?;
    let (mark, name) = text.lines().next()?.split_once(' ')?;
    Some(Current { name: plan_name(name)?.to_string(), mark: u64::from_str_radix(mark, 16).ok()? })
}

/// The plan of one mission and difficulty as the PLAN tab has it, kept on disk as it changes
#[derive(Debug)]
pub struct Draft {
    pub doc: PlanDoc,
    /// The saved plan it is worked on from, kept beside it (`current_file`)
    pub current: Option<Current>,
    file: PathBuf,
    /// When it was last changed, while that is not on disk yet
    changed: Option<f64>,
    /// What could not be read when it was opened
    pub problem: Option<String>,
}

impl Draft {
    /// The draft kept for the mission, else the plan `from` gives (none: nothing to plan with)
    pub fn open(data: &Path, mission: &str, difficulty: Difficulty, from: impl FnOnce() -> Option<PlanDoc>) -> Option<Draft> {
        let file = draft_path(data, mission, difficulty);
        let mut problem = None;
        if file.is_file() {
            match orders_file::load(&file) {
                Ok(loaded) => {
                    let problem = loaded.problem.map(|e| format!("{e:?}"));
                    return Some(Draft { doc: loaded.doc, current: read_current(&file), file, changed: None, problem });
                }
                // Kept beside, never written over
                Err(e) => {
                    let orders = orders_file::path_of(&file);
                    for f in [&file, &orders].into_iter().filter(|f| f.is_file()) {
                        if let Err(e) = keep_file::set_aside(f) {
                            eprintln!("{}: {e}", f.display());
                        }
                    }
                    problem = Some(format!("{e:#}"));
                }
            }
        }
        Some(Draft { doc: from()?, current: None, file, changed: None, problem })
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The plan is now `doc`, changed at `now` (seconds, any steady count)
    pub fn set(&mut self, doc: PlanDoc, now: f64) {
        self.doc = doc;
        self.changed = Some(now);
    }

    /// Writes the draft once `DRAFT_WAIT` has passed since the last change; call every frame
    pub fn tick(&mut self, now: f64) -> Result<(), String> {
        if self.changed.is_none_or(|at| now - at < DRAFT_WAIT) {
            return Ok(());
        }
        // One that fails is tried again after the same wait
        self.flush().inspect_err(|_| self.changed = Some(now))
    }

    /// Writes what is not on disk yet: before a tab change, PLAY, another mission and exit
    pub fn flush(&mut self) -> Result<(), String> {
        if self.changed.is_none() {
            return Ok(());
        }
        let dir = self.file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        orders_file::save(&self.doc, &self.file).map_err(|e| format!("{e:#}"))?;
        let beside = current_file(&self.file);
        match &self.current {
            Some(c) => keep_file::write(&beside, &format!("{:016x} {}\n", c.mark, c.name)),
            None => std::fs::remove_file(&beside).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        }.map_err(|e| format!("{}: {e}", beside.display()))?;
        self.changed = None;
        Ok(())
    }

    /// What is not on disk is not to be written
    pub fn discard(&mut self) {
        self.changed = None;
    }

    /// `flush` for PLAY: the words to stop it with when the draft cannot be written
    pub fn before_play(&mut self) -> Result<(), &'static str> {
        self.flush().map_err(|e| {
            eprintln!("the draft was not written: {e}");
            CANNOT_SAVE
        })
    }
}

/// Another mission taking its place, or the program ending: what is not on disk is written
impl Drop for Draft {
    fn drop(&mut self) {
        if let Err(e) = self.flush() {
            eprintln!("the draft was not written: {e}");
        }
    }
}

/// The other difficulties this mission has a draft for
pub fn other_drafts(data: &Path, mission: &str, difficulty: Difficulty) -> Vec<Difficulty> {
    LEVELS.into_iter().filter(|&l| l != difficulty && draft_path(data, mission, l).is_file()).collect()
}

/// The offer made when the difficulty changes; `name` is the game's word for the other one
pub fn use_here_words(name: &str) -> String {
    format!("Use your {name} plan here too.")
}

/// `doc` with the routes and orders of `from`: the plan of another difficulty used here, or a
/// saved one opened
pub fn take_routes(doc: &PlanDoc, from: &PlanDoc) -> PlanDoc {
    let mut out = doc.clone();
    out.routes = from.routes.clone();
    out.lost = from.lost.clone();
    out.next = doc.next.max(from.next);
    // A team the other plan has no route for has none here either
    for team in doc.routes.iter().map(|r| r.team).chain(doc.base.teams.iter().map(|t| t.number)) {
        if out.route(team).is_none() {
            out.edit(team, |_| ());
        }
    }
    out
}

/// Keeps the plan file the game's planning left at `file`, and its orders file, beside the draft under
/// a name no file has; that name
pub fn keep_returned(file: &Path, data: &Path, mission: &str, difficulty: Difficulty) -> std::io::Result<String> {
    let draft = draft_path(data, mission, difficulty);
    let stem = draft.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let dir = draft.parent().unwrap_or(data);
    std::fs::create_dir_all(dir)?;
    let mut n = 1u32;
    loop {
        let name = if n == 1 { format!("{stem}-returned.pln") } else { format!("{stem}-returned{n}.pln") };
        let to = dir.join(&name);
        if !to.exists() && !orders_file::path_of(&to).exists() {
            std::fs::copy(file, &to)?;
            orders_file::carry(file, &to).or_else(|_| std::fs::copy(orders_file::path_of(file), orders_file::path_of(&to)).map(|_| ()))?;
            return Ok(name);
        }
        n += 1;
    }
}

/// Where the player's saved plans are
pub fn saved_dir(data: &Path) -> PathBuf {
    data.join("plan")
}

/// The names the game's and the launcher's own plan files have
const OWN_NAMES: [&str; 3] = ["mileston", "multiplayer", "last-played"];

/// A name a plan can be saved under, as typed
fn plan_name(name: &str) -> Option<&str> {
    let name = name.trim();
    let fits = !name.is_empty() && name.chars().count() <= MOST_NAME && !name.starts_with('.');
    let plain = !name.contains(|c: char| c == '/' || c == '\\' || c.is_control());
    (fits && plain && !OWN_NAMES.iter().any(|n| name.eq_ignore_ascii_case(n))).then_some(name)
}

fn saved_file(data: &Path, name: &str) -> PathBuf {
    saved_dir(data).join(format!("{name}.pln"))
}

/// The name the save-as field starts with: the map's, the mission's type, and the first number no plan has. A name too long
/// loses the end of the mission's
pub fn ready_name(data: &Path, mission_title: &str, kind: &str) -> String {
    let title: String = mission_title.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '-' } else { c }).collect();
    let title = title.trim().trim_start_matches('.');
    free_name(data, without_code(title), kind, 1)
}

/// A map's title without the code it starts with ("GRMP06 Castle"); a code alone stays
fn without_code(title: &str) -> &str {
    let Some((code, name)) = title.split_once(' ') else { return title };
    let digits = code.trim_start_matches(|c: char| c.is_ascii_uppercase());
    let is_code = digits.len() < code.len() && !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit());
    if is_code && !name.trim().is_empty() { name.trim() } else { title }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    BadName,
    /// A plan has that name: ask `replace_question`
    Exists,
    Write(String),
}

pub fn replace_question(name: &str) -> String {
    format!("Replace {name}?")
}

/// The saved plan the player is working on, and `mark` of what it holds
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Current {
    pub name: String,
    pub mark: u64,
}

/// What tells one plan from another as a file holds them: the teams' points and orders, whoever the men are
pub fn mark(doc: &PlanDoc) -> u64 {
    let mut plan = doc.plain_plan();
    plan.members.clear();
    let orders: Vec<_> = doc.routes.iter().flat_map(|r| r.points.iter().filter(|p| !p.route).map(|p| (r.team, &p.orders))).collect();
    crate::buildid::fnv(&[crate::plan::write::plan_text(&plan).as_bytes(), format!("{orders:?}{:?}", doc.lost).as_bytes()])
}

/// The name of the player's own saved plan at `path`; none when it is another folder's or one the launcher or the game
/// writes itself
pub fn saved_name(data: &Path, path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let name = plan_name(stem).filter(|n| *n == stem)?;
    let own = saved_file(data, name).canonicalize().ok()?;
    (own == path.canonicalize().ok()?).then(|| name.to_string())
}

/// Whether `path` is a saved plan of the player's that may be deleted: a real file, by that name, right in the folder
/// plans are saved to, and that folder no link
pub fn can_delete(data: &Path, path: &Path) -> bool {
    let dir = saved_dir(data);
    saved_name(data, path).is_some()
        && path.parent() == Some(dir.as_path())
        && std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_dir())
        && std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

/// Deletes the saved plan at `path` with the orders kept beside it, when it may be (`can_delete`)
pub fn delete_saved(data: &Path, path: &Path) -> Result<(), String> {
    if !can_delete(data, path) {
        return Err(format!("{} is not a saved plan of yours", path.display()));
    }
    std::fs::remove_file(path).map_err(|e| e.to_string())?;
    orders_file::remove_beside(path);
    Ok(())
}

/// The name "Save as new" offers for a copy of the plan `name`: the next number no plan has
pub fn next_name(data: &Path, name: &str) -> String {
    let (base, last) = name.rsplit_once(' ').and_then(|(b, n)| Some((b, n.parse::<u32>().ok()?))).unwrap_or((name, 1));
    free_name(data, base, "", last.saturating_add(1))
}

/// `base` and `kind` with the first number from `n` on that no plan has. A name too long loses the end of `base`
fn free_name(data: &Path, base: &str, kind: &str, mut n: u32) -> String {
    loop {
        let number = if kind.is_empty() { format!(" {n}") } else { format!(" {kind} {n}") };
        let room = MOST_NAME.saturating_sub(number.chars().count());
        let name = format!("{}{number}", base.chars().take(room).collect::<String>().trim_end());
        if !saved_file(data, name.trim()).exists() {
            return name.trim().to_string();
        }
        n += 1;
    }
}

/// Where the version of the saved plan `name` before its last save is kept: apart from the plans, so no list shows it
pub fn backup_of(data: &Path, name: &str) -> PathBuf {
    data.join("plan-backups").join(format!("{name}.pln"))
}

/// Keeps the saved plan at `file` as it is now, with its orders (`backup_of`)
pub(crate) fn keep_last(file: &Path, data: &Path, name: &str) -> std::io::Result<()> {
    let to = backup_of(data, name);
    std::fs::create_dir_all(to.parent().unwrap_or(data))?;
    std::fs::copy(file, &to)?;
    // Orders that do not read are kept as they are
    orders_file::carry(file, &to).or_else(|_| std::fs::copy(orders_file::path_of(file), orders_file::path_of(&to)).map(|_| ()))
}

/// Saves `doc` under the player's `name`, over a plan of that name only with `replace`, its last version kept
pub fn save_as(doc: &PlanDoc, data: &Path, name: &str, replace: bool) -> Result<PathBuf, SaveError> {
    let name = plan_name(name).ok_or(SaveError::BadName)?;
    let file = saved_file(data, name);
    let failed = |e: String| SaveError::Write(e);
    if file.exists() {
        if !replace {
            return Err(SaveError::Exists);
        }
        keep_last(&file, data, name).map_err(|e| failed(format!("{}: {e}", backup_of(data, name).display())))?;
    } else {
        // An orders file left without its plan is not this plan's
        let orders = orders_file::path_of(&file);
        if orders.is_file() {
            keep_file::set_aside(&orders).map_err(|e| failed(e.to_string()))?;
        }
    }
    std::fs::create_dir_all(saved_dir(data)).map_err(|e| failed(e.to_string()))?;
    orders_file::save(doc, &file).map_err(|e| failed(format!("{e:#}")))?;
    Ok(file)
}

/// What PLAY says first of orders of a newer version the plan makes no sense without
pub fn skipped_words(doc: &PlanDoc, names: [&str; 4]) -> Vec<String> {
    let must = |k: &Kept| matches!(k, Kept::Unknown { must: true, .. });
    doc.routes.iter().filter(|r| r.points.iter().any(|p| p.orders.iter().any(must))).map(|r| {
        let team = names.get(r.team as usize).copied().unwrap_or("?");
        format!("This plan has an order this version cannot do. {team} will skip it.")
    }).collect()
}

/// `write_launched` for a plan of the PLAN tab, with its orders file
pub fn write_launched_doc(doc: &PlanDoc, data: &Path, mission: &str) -> Result<PathBuf, String> {
    let file = write_launched(&doc.plain_plan(), data, mission)?;
    if doc.needs_orders_file() {
        orders_file::save(doc, &file).map_err(|e| {
            remove_launched(&file);
            format!("{e:#}")
        })?;
    }
    Ok(file)
}

/// Takes away a launch's own plan file and its orders file
pub fn remove_launched(file: &Path) {
    let _ = std::fs::remove_file(file);
    orders_file::remove_beside(file);
}

/// `record_last_played` for a plan of the PLAN tab, with its orders file
pub fn record_last_played_doc(doc: &PlanDoc, data: &Path) -> Result<(), String> {
    record_last_played(&doc.plain_plan(), data)?;
    if doc.needs_orders_file() {
        for file in [crate::plan::write::milestone_in(data), crate::plan::last_played::path(data)] {
            orders_file::save(doc, &file).map_err(|e| format!("{e:#}"))?;
        }
    }
    Ok(())
}

/// What comes back from the planning pages on `handed`, which they were given at `file`: the plan
/// as it was left, or none when nothing changed
pub fn returned(handed: &PlanDoc, file: &Path) -> Result<Option<PlanDoc>, String> {
    let loaded = orders_file::load(file).map_err(|e| format!("{e:#}"))?;
    if let Some(why) = loaded.problem {
        return Err(format!("its orders file: {why:?}"));
    }
    let left = loaded.doc;
    // The handed plan as a file holds it
    let was = crate::plan::parse(&crate::plan::write::plan_text(&handed.plain_plan())).map_err(|e| format!("{e:#}"))?;
    let lines = crate::plan::write::plan_text(&left.plain_plan()) != crate::plan::write::plan_text(&was);
    let said = |d: &PlanDoc| {
        let orders: Vec<_> = d.routes.iter().flat_map(|r| r.points.iter().filter(|p| !p.route).map(|p| (r.team, p.orders.clone()))).collect();
        (orders, d.lost.clone())
    };
    Ok((lines || said(&left) != said(handed)).then_some(left))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plan of two teams, each with a place to start and a route, and one member of its own
    fn base() -> Plan {
        crate::plan::parse("a.map\nA\nA.THT\n1\n\"TeamMember0\" \"Own, Man\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap()
    }

    fn man(name: &str, team: i32, slot: i32, primary: &str) -> Member {
        Member { id: format!("TeamMember{slot}{team}"), name: name.to_string(), actor: format!("{name}.act"), face: "x.bmp".to_string(), team, slot, kit: "Custom Kit".to_string(), kind: "TEAM MEMBER".to_string(), designation: "[ No Designation ]".to_string(), rating: "3".to_string(), tail: vec!["0".to_string(); 3], head_lines: vec!["none.bmp".to_string(), "dummy.txt".to_string()], labels: vec!["Primary+".to_string(), "Secondary+".to_string()], weapons: vec![primary.to_string(), "none.wpn".to_string()], magazines: vec![5, 0], ammo: vec!["556".to_string(), String::new()], uniform: "team_hrt".to_string(), models: vec!["black_M_a".to_string()], equipment: vec![("medium_black.eq".to_string(), 1), ("ex_frag.eq".to_string(), 3), ("none.eq".to_string(), 1)], ..Member::default() }
    }

    use crate::mission::Zone;

    /// Two zones: the first holds `base()`'s start (1, 2, 3), the second is far off
    fn zones() -> [Zone; 2] {
        [Zone::new([-10.0, 0.0, -10.0], [10.0, 0.0, 10.0]), Zone::new([1000.0, 40.0, 2000.0], [1100.0, 40.0, 2200.0])]
    }

    fn start_of(plan: &Plan, team: u32) -> Option<Vec<([f32; 3], i32)>> {
        plan.teams.iter().find(|t| t.number == team).map(|t| t.starts.clone())
    }

    #[test]
    fn only_the_players_own_saved_plan_file_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let (data, other) = (dir.path().join("data"), dir.path().join("game"));
        std::fs::create_dir_all(saved_dir(&data)).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let outside = other.join("Shipped.pln");
        std::fs::write(&outside, "x").unwrap();
        assert!(delete_saved(&data, &outside).is_err() && outside.is_file(), "a plan of the game's or a mod's");
        #[cfg(unix)]
        {
            let link = saved_dir(&data).join("Linked.pln");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(delete_saved(&data, &link).is_err() && outside.is_file() && link.exists(), "a link");
        }
        let own = saved_dir(&data).join("Mine.pln");
        std::fs::write(&own, "x").unwrap();
        let dotted = saved_dir(&data).join("..").join("plan").join("Mine.pln");
        assert!(delete_saved(&data, &dotted).is_err() && own.is_file());
        assert_eq!(delete_saved(&data, &own), Ok(()));
        assert!(!own.exists());
    }

    #[test]
    fn a_hunt_of_our_own_with_no_plan_starts_the_squad_from_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let lone = dir.path().join("a_lwf.lwf");
        std::fs::write(&lone, "\"a.map\"\t// Map Filename\n\"A\"\n\"NAME\"\n\"NONE\"\n").unwrap();
        let plan = empty_plan(&dir.path().join("a_lwf_tht.tht")).expect("a plan to put the squad in");
        assert_eq!((plan.map.as_str(), plan.dir.as_str(), plan.mission.as_str()), ("a.map", "A", "a_lwf_tht.tht"));
        assert!(plan.teams.is_empty() && plan.members.is_empty());
    }

    #[test]
    fn a_mission_that_names_no_plan_starts_the_squad_from_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let hunt = dir.path().join("mp_a_THT.tht");
        std::fs::write(&hunt, "\"a.map\"\t// Map file name\n\"A\"\n\"NAME\"\n\"NONE\"\n").unwrap();
        let plan = empty_plan(&hunt).expect("a plan to put the squad in");
        assert_eq!((plan.map.as_str(), plan.dir.as_str(), plan.mission.as_str()), ("a.map", "A", "mp_a_THT.tht"));
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let zone = crate::mission::Zone { min: [0.0, 0.0, 0.0], max: [10.0, 5.0, 10.0] };
        let made = squad_for_free(None, || Some(plan), &squad, 8, None, &no_start, Some(&[zone])).expect("it starts").expect("with the squad");
        assert_eq!(made.members.len(), 2);
        assert!(can_start(&made, 0) && can_start(&made, 2));
    }

    #[test]
    fn a_staffed_team_with_no_start_starts_in_a_free_insertion_zone() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let z = zones();
        let plan = with_base_free(base(), &squad, 4, None, &no_start, Some(&z)).unwrap();
        // Team 0 stands in the first zone, so team 2 goes to the second, at its centre on its floor
        assert_eq!(start_of(&plan, 2), Some(vec![([1050.0, 40.0, 2100.0], 0)]));
        assert!(can_start(&plan, 2));
        assert_eq!(start_of(&plan, 0), base().teams[0].starts.clone().into(), "the team that had a start keeps it");
    }

    #[test]
    fn with_every_zone_taken_it_starts_beside_the_team_in_the_first_zone() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let one = [zones()[0]];
        let plan = with_base_free(base(), &squad, 4, None, &no_start, Some(&one)).unwrap();
        let beside = |plan: &Plan| start_of(plan, 2).is_some_and(|s| matches!(s[..], [(at, 0)] if zones()[0].contains(at) && at != [0.0, 0.0, 0.0]));
        assert!(beside(&plan), "{:?}", start_of(&plan, 2));
        // Two new teams do not share a zone while another is free
        let squad = [man("A", 1, 0, "pw_m4.wpn"), man("B", 2, 0, "pw_m4.wpn")];
        let z = zones();
        let plan = with_base_free(base(), &squad, 4, None, &no_start, Some(&z)).unwrap();
        assert_eq!(start_of(&plan, 1), Some(vec![([1050.0, 40.0, 2100.0], 0)]));
        assert!(beside(&plan), "all zones taken: the first, {:?}", start_of(&plan, 2));
    }

    #[test]
    fn a_mission_with_no_insertion_zones_still_refuses_the_team() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let err = with_base_free(base(), &squad, 4, None, &no_start, Some(&[])).unwrap_err();
        assert_eq!(err, no_start(2));
        assert_eq!(free_start(&base(), 2, &[]), None);
    }

    #[test]
    fn a_picked_plan_is_started_for_a_team_it_has_no_start_for_when_the_setting_is_on() {
        let picked = base();
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let z = zones();
        assert!(squad_for_free(Some(picked.clone()), || None, &squad, 4, None, &no_start, None).is_err());
        let plan = squad_for_free(Some(picked), || None, &squad, 4, None, &no_start, Some(&z)).unwrap().unwrap();
        assert!(can_start(&plan, 2));
        // The mission's own plan too
        let plan = squad_for_free(None, || Some(base()), &squad, 4, None, &no_start, Some(&z)).unwrap().unwrap();
        assert!(can_start(&plan, 2));
    }

    #[test]
    fn with_launcher_free_start_off_the_launch_is_refused_as_before() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let err = with_base_free(base(), &squad, 4, None, &no_start, None).unwrap_err();
        assert_eq!(err, no_start(2));
    }

    #[test]
    fn the_new_team_gets_no_route() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let z = zones();
        let plan = with_base_free(base(), &squad, 4, None, &no_start, Some(&z)).unwrap();
        let t = plan.teams.iter().find(|t| t.number == 2).unwrap();
        assert!(t.steps.is_empty() && t.orders.is_empty() && !t.has_plan, "{t:?}");
        assert_eq!(plan.teams.iter().find(|t| t.number == 0).unwrap().steps, base().teams[0].steps, "the other team's route stays");
        // And it is written and read back as a team that holds at its start
        let back = crate::plan::parse(&crate::plan::write::plan_text(&plan)).unwrap();
        let t = back.teams.iter().find(|t| t.number == 2).unwrap();
        assert_eq!(t.starts.len(), 1);
        assert!(t.steps.is_empty());
    }

    // A mission whose own plan gives some teams no start: with every team staffed, each team gets one in the mission's zones
    #[test]
    fn real_missions_give_the_teams_their_plans_have_no_start_for_a_start_in_their_zones() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        let (mut seen, mut checked) = (0, 0);
        for e in dir.flatten() {
            let path = e.path();
            if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("mdf")) {
                continue;
            }
            let Some(plan) = crate::mission::default_plan(&path).and_then(|p| crate::plan::read(&p).ok()) else { continue };
            let zones = crate::mission::layout(&path).insertions;
            if zones.is_empty() || starts(&plan).iter().all(|s| *s) {
                continue;
            }
            seen += 1;
            let squad: Vec<Member> = (0..4).map(|t| man("M", t, 0, "pw_m4.wpn")).collect();
            let got = with_base_free(plan, &squad, 4, None, &no_start, Some(&zones));
            let got = got.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(starts(&got).iter().all(|s| *s), "{}", path.display());
            checked += 1;
        }
        println!("{seen} missions with a team the plan has no start for, {checked} started");
        assert_eq!(seen, checked);
    }

    #[test]
    fn the_squad_is_the_missions_plan_with_the_rosters_men_and_kits() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 0, 1, "pw_g36k.wpn")];
        let plan = with_base(base(), &squad).unwrap();
        // Written by the engine's writer and read back by its reader
        let back = crate::plan::parse(&crate::plan::write::plan_text(&plan)).unwrap();
        let names: Vec<&str> = back.members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Chavez", "Price"]);
        assert_eq!(back.members[1].weapons[0], "pw_g36k.wpn");
        assert_eq!(back.members[0].equipment[1], ("ex_frag.eq".to_string(), 3));
        assert_eq!((back.members[0].team, back.members[1].team), (0, 0));
        assert_eq!(back.teams.len(), 1);
        assert!(back.teams[0].has_plan, "the mission's route stays");
        assert_eq!(back.teams[0].starts.len(), 1);
        assert_eq!(back.mission, "A.THT");
        assert_eq!(back.members.iter().filter(|m| m.avatar).count(), 1, "one man is the player");
        assert!(back.members[0].avatar, "the leader of the first team with a man");
    }

    #[test]
    fn a_team_the_mission_has_no_start_for_cannot_be_carried() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let err = with_base(base(), &squad).unwrap_err();
        assert!(err.contains("team 3") || err.contains("GREEN"), "{err}");
    }

    #[test]
    fn nothing_picked_and_nobody_on_the_roster_starts_the_mission_as_it_is() {
        assert_eq!(squad_for(None, || panic!("not read"), &[]), Ok(None));
    }

    #[test]
    fn a_roster_alone_goes_into_the_missions_own_plan() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn")];
        let plan = squad_for(None, || Some(base()), &squad).unwrap().unwrap();
        assert_eq!(plan.members[0].name, "Chavez");
        assert!(plan.teams[0].has_plan);
    }

    #[test]
    fn an_emptied_roster_does_not_bring_the_picked_plans_men_back() {
        let mut picked = base();
        picked.teams[0].steps.push("x".to_string());
        let err = squad_for(Some(picked.clone()), || panic!("not read"), &[]).unwrap_err();
        assert!(err.to_lowercase().contains("empty"), "{err}");
        // A picked plan that has no men of its own is played as it is
        picked.members.clear();
        assert_eq!(squad_for(Some(picked.clone()), || panic!("not read"), &[]).unwrap(), Some(picked));
    }

    #[test]
    fn a_picked_plan_is_the_base_for_the_rosters_men() {
        let mut picked = base();
        picked.teams[0].steps.push("x".to_string());
        let squad = [man("Price", 0, 0, "pw_m4.wpn")];
        let with = squad_for(Some(picked.clone()), || panic!("not read"), &squad).unwrap().unwrap();
        assert_eq!(with.members[0].name, "Price");
        assert_eq!(with.teams, picked.teams, "the picked plan's routes stay");
    }

    #[test]
    fn a_squad_the_mission_cannot_carry_is_an_error_for_a_picked_plan_too() {
        let squad = [man("Price", 2, 0, "pw_m4.wpn")];
        assert!(squad_for(Some(base()), || None, &squad).is_err());
        assert!(squad_for(None, || None, &[man("A", 0, 0, "pw_m4.wpn")]).unwrap_err().contains("no plan"));
    }

    #[test]
    fn the_teams_a_plan_can_start_are_those_whose_first_definition_has_a_start() {
        let mut b = base();
        assert_eq!(starts(&b), [true, false, false, false]);
        let mut third = b.teams[0].clone();
        third.number = 2;
        b.teams.push(third);
        assert_eq!(starts(&b), [true, false, true, false]);
        b.teams[0].starts.clear();
        assert_eq!(starts(&b), [false, false, true, false]);
    }

    #[test]
    fn no_men_is_no_squad() {
        assert!(with_base(base(), &[]).is_err());
    }

    #[test]
    fn a_team_whose_first_definition_has_no_start_cannot_be_carried() {
        // The engine starts a team from the first definition of its number
        let mut b = base();
        let second = b.teams[0].clone();
        b.teams[0].starts.clear();
        b.teams.push(second);
        assert!(with_base(b, &[man("Chavez", 0, 0, "pw_m4.wpn")]).is_err());
    }

    #[test]
    fn a_roster_the_game_cannot_seat_is_refused() {
        let five: Vec<Member> = (0..5).map(|i| man("A", 0, i, "pw_m4.wpn")).collect();
        let err = with_base(base(), &five).unwrap_err();
        assert!(err.contains('4') || err.to_lowercase().contains("team"), "{err}");
        let mut b = base();
        for n in 1..4 {
            let mut t = b.teams[0].clone();
            t.number = n;
            b.teams.push(t);
        }
        let nine: Vec<Member> = (0..9).map(|i| man("A", i % 4, i / 4, "pw_m4.wpn")).collect();
        assert!(with_base(b, &nine).is_err());
    }

    #[test]
    fn a_squad_takes_the_team_size_it_is_played_at() {
        let mut b = base();
        for n in 1..4 {
            let mut t = b.teams[0].clone();
            t.number = n;
            b.teams.push(t);
        }
        let six: Vec<Member> = (0..6).map(|i| man("A", 0, i, "pw_m4.wpn")).collect();
        assert!(with_base_said(b.clone(), &six, 6, None, &no_start).is_ok(), "six a team at six");
        let err = with_base_said(b.clone(), &six, 4, None, &no_start).unwrap_err();
        assert!(err.contains("at most 4"), "{err}");
        let all: Vec<Member> = (0..24).map(|i| man("A", i % 4, i / 4, "pw_m4.wpn")).collect();
        assert!(with_base_said(b.clone(), &all, 6, None, &no_start).is_ok(), "24 in all at six");
        assert!(with_base_said(b.clone(), &all[..20], 5, None, &no_start).is_ok(), "20 in all at five");
        // The level's own cap (MaxOperatives, LONE WOLF's one) holds at any size
        for size in [4, 6] {
            let err = with_base_said(b.clone(), &all[..3], size, Some(2), &no_start).unwrap_err();
            assert!(err.contains("at most 2"), "size {size}: {err}");
            assert!(with_base_said(b.clone(), &all[..2], size, Some(2), &no_start).is_ok());
            assert!(with_base_said(b.clone(), &all[..2], size, Some(1), &no_start).is_err(), "LONE WOLF: one");
        }
        assert!(squad_for_said(None, || Some(b.clone()), &all, 6, None, &no_start).is_ok_and(|p| p.is_some_and(|p| p.members.len() == 24)));
        // A picked plan is offered when some team size the setting has seats it; PLAY then asks the size chosen
        let mut picked = b.clone();
        picked.members = six.clone();
        assert_eq!(crate::launcher::plan_pick::problem(&picked), None);
        picked.members = (0..7).map(|i| man("A", 0, i, "pw_m4.wpn")).collect();
        assert!(crate::launcher::plan_pick::problem(&picked).is_some(), "seven a team fits no size");
    }

    #[test]
    fn the_plan_a_launch_wrote_is_the_one_listed_as_last_played() {
        let dir = tempfile::tempdir().unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        let file = write_launched(&plan, dir.path(), "A").unwrap();
        record_last_played(&plan, dir.path()).unwrap();
        assert!(file.is_file());
        let listed = crate::launcher::plan_pick::list("A", None, None, &[dir.path().join("plan")]);
        let last = listed.iter().find(|e| e.kind == crate::launcher::plan_pick::Kind::Last).expect("a last played plan");
        assert_eq!(last.plan.as_ref().unwrap().members[0].name, "Chavez");
    }

    #[test]
    fn the_last_played_row_reads_our_copy_after_the_delete() {
        let dir = tempfile::tempdir().unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        record_last_played(&plan, dir.path()).unwrap();
        // The game's menus delete the milestone plan when a mode is started
        std::fs::remove_file(crate::plan::write::milestone_in(dir.path())).unwrap();
        let listed = crate::launcher::plan_pick::list("A", None, None, &[dir.path().join("plan")]);
        let last: Vec<_> = listed.iter().filter(|e| e.kind == crate::launcher::plan_pick::Kind::Last).collect();
        assert_eq!(last.len(), 1, "one last played row: {:?}", listed.iter().map(|e| &e.name).collect::<Vec<_>>());
        assert_eq!(last[0].path.as_deref(), Some(crate::plan::last_played::path(dir.path()).as_path()));
        assert_eq!(last[0].plan.as_ref().unwrap().members[0].name, "Chavez");
        assert!(!listed.iter().any(|e| e.kind == crate::launcher::plan_pick::Kind::Saved), "our copy is no saved plan");
    }

    #[test]
    fn a_mission_played_from_the_planning_pages_after_a_launch_leaves_the_launched_one_no_last_played_row() {
        let dir = tempfile::tempdir().unwrap();
        // The launcher plays A
        let a = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        record_last_played(&a, dir.path()).unwrap();
        // Then the planning pages play B
        let b_file = dir.path().join("b.pln");
        std::fs::write(&b_file, crate::plan::write::plan_text(&a).replace("A.THT", "B.THT")).unwrap();
        let b = crate::plan::planner::Planner::load("B", crate::mission::Difficulty::Medium, &b_file).unwrap();
        b.write_milestone(dir.path()).unwrap();
        let kind = |m: &str| crate::launcher::plan_pick::list(m, None, None, &[dir.path().join("plan")]).iter().filter(|e| e.kind == crate::launcher::plan_pick::Kind::Last).count();
        assert_eq!(kind("A"), 0, "A was not the mission last played");
        assert_eq!(kind("B"), 1);
        // An older milestone plan of A in another plan folder (an install's) is not the plan last played either
        let install = dir.path().join("install-plan");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::write(install.join("mileston.pln"), crate::plan::write::plan_text(&a)).unwrap();
        let listed = crate::launcher::plan_pick::list("A", None, None, &[dir.path().join("plan"), install]);
        assert!(!listed.iter().any(|e| e.kind == crate::launcher::plan_pick::Kind::Last));
    }

    #[test]
    fn the_plan_last_played_is_moved_over_the_old_one_whole() {
        let dir = tempfile::tempdir().unwrap();
        let last = crate::plan::write::milestone_in(dir.path());
        std::fs::create_dir_all(last.parent().unwrap()).unwrap();
        std::fs::write(&last, b"older plan").unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        record_last_played(&plan, dir.path()).unwrap();
        assert_eq!(crate::plan::parse(&std::fs::read_to_string(&last).unwrap()).unwrap().members[0].name, "Chavez");
        let mut left: Vec<_> = std::fs::read_dir(last.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        assert_eq!(left, [crate::plan::last_played::FILE, "mileston.pln"]);
    }

    #[test]
    fn each_launch_gets_a_squad_plan_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        let first = write_launched(&plan, dir.path(), "A").unwrap();
        let second = write_launched(&plan, dir.path(), "A").unwrap();
        assert_ne!(first, second, "two launchers would hand their games one file");
        assert!(first.is_file() && second.is_file());
    }

    #[test]
    fn another_launchers_half_written_plan_last_played_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let last = crate::plan::write::milestone_in(dir.path());
        std::fs::create_dir_all(last.parent().unwrap()).unwrap();
        // What the old shared name held while another launcher wrote it
        let theirs = last.with_extension("pln.part");
        std::fs::write(&theirs, b"another launcher, half way").unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        record_last_played(&plan, dir.path()).unwrap();
        assert_eq!(std::fs::read(&theirs).unwrap(), b"another launcher, half way");
        assert_eq!(crate::plan::parse(&std::fs::read_to_string(&last).unwrap()).unwrap().members[0].name, "Chavez");
    }

    #[test]
    fn a_plan_last_played_that_cannot_be_put_in_place_says_so_and_leaves_no_part() {
        let dir = tempfile::tempdir().unwrap();
        let last = crate::plan::write::milestone_in(dir.path());
        // A folder with something in it where the file goes: the move cannot replace it
        std::fs::create_dir_all(last.join("held")).unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        assert!(record_last_played(&plan, dir.path()).is_err());
        let left: Vec<_> = std::fs::read_dir(last.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(left, ["mileston.pln"], "{left:?}");
    }

    // ---- the PLAN tab's files

    use crate::plan::orders::{Order, Target, Trigger, What, Who};

    fn search() -> Kept {
        Kept::Known(Order { what: What::Search, target: Target::None, start: Trigger::Now, end: None, who: Who::Team })
    }

    /// The test plan as the PLAN tab holds it, with a search at its point
    fn doc(orders: bool) -> PlanDoc {
        let mut doc = PlanDoc::from_plan(base());
        if orders {
            doc.edit(0, |p| p[0].orders.push(search()));
        }
        doc
    }

    fn moved(x: f32) -> PlanDoc {
        let mut d = doc(true);
        d.edit(0, |p| p[0].at = [x, 2.0, 3.0]);
        d
    }

    fn kept_at(file: &Path) -> f32 {
        crate::plan::orders_file::load(file).unwrap().doc.route(0).unwrap()[0].at[0]
    }

    #[test]
    fn a_draft_is_written_a_moment_after_the_last_change_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let file = draft_path(data, "CL01", Difficulty::Hard);
        assert_ne!(file, draft_path(data, "CL01", Difficulty::Medium));
        assert!(!file.starts_with(saved_dir(data)), "no saved plan of the list");
        let mut d = Draft::open(data, "CL01", Difficulty::Hard, || Some(doc(false))).unwrap();
        d.tick(100.0).unwrap();
        assert!(!file.exists(), "nothing changed, nothing written");
        d.set(moved(5.0), 10.0);
        d.set(moved(6.0), 10.5);
        d.tick(11.0).unwrap();
        assert!(!file.exists(), "0.6 s from the last change, not the first");
        d.tick(11.2).unwrap();
        assert_eq!(kept_at(&file), 6.0);
        assert!(crate::plan::orders_file::path_of(&file).exists());
        let back = Draft::open(data, "CL01", Difficulty::Hard, || panic!("the draft is there")).unwrap();
        assert_eq!((back.doc.route(0), &back.problem), (d.doc.route(0), &None));
        assert!(Draft::open(data, "CL02", Difficulty::Hard, || None).is_none());
    }

    #[test]
    fn a_draft_is_written_when_it_is_left_however_it_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let file = draft_path(dir.path(), "CL01", Difficulty::Easy);
        let mut d = Draft::open(dir.path(), "CL01", Difficulty::Easy, || Some(doc(false))).unwrap();
        d.set(moved(7.0), 0.0);
        d.flush().unwrap();
        assert_eq!(kept_at(&file), 7.0);
        d.set(moved(8.0), 1.0);
        // Another mission takes its place, or the program ends
        drop(d);
        assert_eq!(kept_at(&file), 8.0);
    }

    #[test]
    fn play_stops_with_the_designs_words_when_the_draft_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::write(&data, "a file, so no folder can be made").unwrap();
        let mut d = Draft::open(&data, "CL01", Difficulty::Easy, || Some(doc(false))).unwrap();
        assert_eq!(d.before_play(), Ok(()), "unchanged: the plan it came from is what would play");
        d.set(moved(7.0), 0.0);
        assert_eq!(d.before_play(), Err(CANNOT_SAVE));
        assert!(d.tick(5.0).is_err(), "still to be written");
        assert!(d.tick(5.1).is_ok(), "and tried again only after the wait");
        std::fs::remove_file(&data).unwrap();
        assert_eq!(d.before_play(), Ok(()));
    }

    #[test]
    fn a_draft_that_cannot_be_read_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let file = draft_path(dir.path(), "CL01", Difficulty::Easy);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "nonsense").unwrap();
        let d = Draft::open(dir.path(), "CL01", Difficulty::Easy, || Some(doc(false))).unwrap();
        assert!(d.problem.is_some());
        assert_eq!(d.doc, doc(false));
        let aside = file.with_file_name(format!("{}.old", file.file_name().unwrap().to_string_lossy()));
        assert_eq!(std::fs::read_to_string(aside).unwrap(), "nonsense");
    }

    #[test]
    fn another_difficultys_plan_can_be_used_here() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(other_drafts(dir.path(), "CL01", Difficulty::Hard), []);
        let mut d = Draft::open(dir.path(), "CL01", Difficulty::Medium, || Some(doc(false))).unwrap();
        d.set(moved(9.0), 0.0);
        d.flush().unwrap();
        assert_eq!(other_drafts(dir.path(), "CL01", Difficulty::Hard), [Difficulty::Medium]);
        assert_eq!(other_drafts(dir.path(), "CL01", Difficulty::Medium), []);
        assert_eq!(use_here_words("Veteran"), "Use your Veteran plan here too.");
        let mut here = doc(false);
        here.edit(3, |p| p.push(here_point()));
        let got = take_routes(&here, &d.doc);
        assert_eq!(got.route(0), d.doc.route(0));
        assert!(got.route(3).is_none_or(|r| r.is_empty()));
        assert_eq!(got.base, here.base);
        assert!(got.next >= d.doc.next);
    }

    fn here_point() -> crate::plan::orders::PlanPoint {
        crate::plan::orders::PlanPoint::from_plain(&crate::plan::write::Point::go([4.0; 3], crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal), 0)
    }

    #[test]
    fn save_as_asks_before_writing_over_a_plan_and_keeps_to_the_plan_folder() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        assert_eq!(ready_name(data, "Embassy", "Terrorist Hunt"), "Embassy Terrorist Hunt 1");
        let file = save_as(&doc(true), data, " Embassy 1 ", false).unwrap();
        assert_eq!(file, saved_dir(data).join("Embassy 1.pln"));
        assert!(crate::plan::orders_file::path_of(&file).exists());
        assert_eq!(ready_name(data, "Embassy", ""), "Embassy 2");
        assert_eq!(save_as(&moved(5.0), data, "Embassy 1", false), Err(SaveError::Exists));
        assert_eq!(kept_at(&file), 1.0);
        assert_eq!(save_as(&moved(5.0), data, "Embassy 1", true), Ok(file.clone()));
        assert_eq!(kept_at(&file), 5.0);
        assert_eq!(replace_question("Embassy night entry"), "Replace Embassy night entry?");
        for bad in ["", "   ", "a/b", "..", ".hidden", "a\\b", "a\nb", "mileston", "Multiplayer", "last-played", &"x".repeat(47)] {
            assert_eq!(save_as(&doc(false), data, bad, true), Err(SaveError::BadName), "{bad:?}");
        }
        assert!(save_as(&doc(false), data, &"é".repeat(46), false).is_ok(), "46 characters, not bytes");
        assert_eq!(ready_name(data, &"m".repeat(60), "").chars().count(), 46);
        assert_eq!(ready_name(data, &"m".repeat(60), "Terrorist Hunt"), format!("{} Terrorist Hunt 1", "m".repeat(29)), "a long title is cut, not the type");
        // A plan gone, its orders file left: it is not taken as the new plan's, nor removed
        std::fs::remove_file(&file).unwrap();
        let left = std::fs::read(crate::plan::orders_file::path_of(&file)).unwrap();
        save_as(&doc(false), data, "Embassy 1", false).unwrap();
        assert!(!crate::plan::orders_file::path_of(&file).exists());
        assert_eq!(std::fs::read(saved_dir(data).join("Embassy 1.orders.json.old")).unwrap(), left);
    }

    #[test]
    fn a_ready_name_leaves_out_the_maps_code_and_a_copys_name_counts_on() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        assert_eq!(ready_name(data, "GRMP06 Castle (Dawn)", "Terrorist Hunt"), "Castle (Dawn) Terrorist Hunt 1");
        assert_eq!(ready_name(data, "M16", "Mission"), "M16 Mission 1", "a code alone is the name");
        assert_eq!(ready_name(data, "Zone 51 Hangar", ""), "Zone 51 Hangar 1", "a word is no code");
        save_as(&doc(false), data, "Castle 1", false).unwrap();
        save_as(&doc(false), data, "Night", false).unwrap();
        save_as(&doc(false), data, "Castle 2", false).unwrap();
        assert_eq!(next_name(data, "Castle 1"), "Castle 3");
        assert_eq!(next_name(data, "Night"), "Night 2");
        let long = "m".repeat(46);
        assert_eq!(next_name(data, &long), format!("{} 2", "m".repeat(44)));
    }

    #[test]
    fn a_plan_saved_over_leaves_its_last_version_apart_from_the_plans() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let file = save_as(&doc(true), data, "Night", false).unwrap();
        let kept = backup_of(data, "Night");
        assert!(!kept.exists(), "nothing was there before");
        save_as(&moved(5.0), data, "Night", true).unwrap();
        assert_eq!((kept_at(&file), kept_at(&kept)), (5.0, 1.0));
        assert_eq!(crate::plan::orders_file::load(&kept).unwrap().doc.route(0).unwrap()[0].orders, [search()], "with its orders");
        assert_eq!(std::fs::read_dir(saved_dir(data)).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pln")).count(), 1);
        save_as(&doc(false), data, "Night", true).unwrap();
        assert_eq!((kept_at(&file), kept_at(&kept)), (1.0, 5.0));
        save_as(&moved(6.0), data, "Night", true).unwrap();
        assert_eq!((kept_at(&file), kept_at(&kept)), (6.0, 1.0));
        assert!(!crate::plan::orders_file::path_of(&kept).exists(), "that version had none");
    }

    #[test]
    fn a_plan_whose_last_version_cannot_be_kept_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let file = save_as(&doc(false), data, "Night", false).unwrap();
        std::fs::write(data.join("plan-backups"), "in the way").unwrap();
        assert!(matches!(save_as(&moved(5.0), data, "Night", true), Err(SaveError::Write(_))));
        assert_eq!(kept_at(&file), 1.0);
    }

    #[test]
    fn play_says_first_what_it_will_skip() {
        let mut d = doc(false);
        assert_eq!(skipped_words(&d, ["Blue", "Red", "Green", "Gold"]), [""; 0]);
        d.edit(0, |p| p[0].orders = vec![Kept::Unknown { raw: "{}".into(), must: false }, Kept::Unknown { raw: "{}".into(), must: true }]);
        assert_eq!(skipped_words(&d, ["Blue", "Red", "Green", "Gold"]), ["This plan has an order this version cannot do. Blue will skip it."]);
    }

    #[test]
    fn a_launch_of_the_tabs_plan_writes_its_orders_and_the_last_played_copy_has_them() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let file = write_launched_doc(&doc(true), data, "A").unwrap();
        let orders = crate::plan::orders_file::path_of(&file);
        assert!(file.starts_with(data.join("launch-plans")) && orders.exists());
        assert_ne!(write_launched_doc(&doc(true), data, "A").unwrap(), file, "each launch its own");
        remove_launched(&file);
        assert!(!file.exists() && !orders.exists());
        let milestone = crate::plan::write::milestone_in(data);
        let copy = crate::plan::last_played::path(data);
        record_last_played_doc(&doc(true), data).unwrap();
        for f in [&milestone, &copy] {
            assert_eq!(crate::plan::orders_file::load(f).unwrap().doc.route(0).unwrap()[0].orders, [search()], "{}", f.display());
        }
        // A later game without the tab's orders leaves none behind
        record_last_played(&base(), data).unwrap();
        assert!(!crate::plan::orders_file::path_of(&milestone).exists() && !crate::plan::orders_file::path_of(&copy).exists());
    }

    #[test]
    fn what_the_games_planning_left_comes_back_with_its_orders_only_when_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        for orders in [false, true] {
            let handed = doc(orders);
            let file = write_launched_doc(&handed, dir.path(), "A").unwrap();
            assert_eq!(returned(&handed, &file), Ok(None), "{orders}");
            let mut left = handed.clone();
            left.edit(0, |p| p[0].speed = crate::plan::RoeSpeed::Blitz);
            crate::plan::orders_file::save(&left, &file).unwrap();
            let back = returned(&handed, &file).unwrap().expect("changed");
            assert_eq!(back.route(0).unwrap()[0].speed, crate::plan::RoeSpeed::Blitz);
            assert_eq!(back.route(0).unwrap()[0].orders.len(), usize::from(orders));
        }
        // Only the orders changed
        let file = write_launched_doc(&doc(true), dir.path(), "A").unwrap();
        crate::plan::orders_file::save(&doc(false), &file).unwrap();
        assert!(returned(&doc(true), &file).unwrap().is_some());
        assert!(returned(&doc(true), &dir.path().join("none.pln")).is_err());
    }

}
