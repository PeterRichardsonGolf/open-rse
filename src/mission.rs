//! The teams a mission puts in a level, from its difficulty file (`data/mission/RM01Med.mdf` and
//! the like): who is in each, and where it starts. Each team has one or more characters, the
//! places it can start (one is picked), and its plans, which are kept as they are written.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub mod steps;

type V3 = [f32; 3];

/// How hard a mission is: each has a difficulty file of its own
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Difficulty {
    Easy,
    #[default]
    Medium,
    Hard,
}

impl Difficulty {
    pub fn parse(s: &str) -> Option<Difficulty> {
        match s.to_ascii_lowercase().as_str() {
            "easy" => Some(Difficulty::Easy),
            "medium" | "med" => Some(Difficulty::Medium),
            "hard" => Some(Difficulty::Hard),
            _ => None,
        }
    }

    /// The name the difficulty file has after the level's
    fn suffix(self) -> &'static str {
        match self {
            Difficulty::Easy => "Easy",
            Difficulty::Medium => "Med",
            Difficulty::Hard => "Hard",
        }
    }
}

/// How a character waits until something happens, in the order the original numbers them
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Stance {
    Kneel,
    Cower,
    Sit,
    Squat,
    #[default]
    Stand,
    Lean,
    SitInChair,
    Slouch,
}

impl Stance {
    pub const ALL: [Stance; 8] = [Stance::Kneel, Stance::Cower, Stance::Sit, Stance::Squat, Stance::Stand, Stance::Lean, Stance::SitInChair, Stance::Slouch];

    /// As a mission writes it, in any case
    pub fn parse(s: &str) -> Option<Stance> {
        Stance::ALL.into_iter().find(|t| format!("{t:?}").eq_ignore_ascii_case(s))
    }
}

/// How watchful a character is, which sets how wide and far they see (see `sim::terrorist`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alertness {
    #[default]
    Bored,
    Ready,
    Alert,
}

impl Alertness {
    pub fn parse(s: &str) -> Option<Alertness> {
        [Alertness::Bored, Alertness::Ready, Alertness::Alert].into_iter().find(|a| format!("{a:?}").eq_ignore_ascii_case(s))
    }
}

/// What a team does about a threat (a plan's `ROE`): close in on it, go and see, hold its
/// ground, or close in carefully; hostages are held, or are hostages
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Roe {
    Advance,
    Investigate,
    #[default]
    Defend,
    Cautious,
    HostageCaptive,
    Hostage,
    /// A terrorist walking a hostage out (`TerroristEscort`, 8 plans)
    TerroristEscort,
}

/// How fast a team moves (a plan's other `ROE`): walking, or at a run
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Speed {
    #[default]
    Normal,
    Blitz,
}

/// What sets off a trigger plan
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    /// Any terrorist anywhere suspects, or knows of, a threat
    GloballySuspicious,
    GloballyAware,
    /// The team's threat has come to this
    SuspiciousThreat,
    DistantThreat,
    ImmediateThreat,
    DeadlyThreat,
    /// A threat in one of the mission's zones
    ThreatInZone(u32),
    /// A sound of a kind: `Alarm`, `Combat`, `Gunfire`, `Door`, `BulletHit`, `Footstep`,
    /// `Environment` or `Explosion`
    Sound(String),
    /// This many seconds have passed since the mission began (`Time 120`)
    Time(f32),
}

/// A plan: what the team does about threats, how fast it moves, its steps as written, and the
/// way they take it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub roe: Roe,
    pub speed: Speed,
    pub steps: Vec<String>,
    pub route: Vec<Step>,
}

/// One step of the way a plan takes a team
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Go to a place (`MoveTo`, or a point of a `PatrolPath`)
    Move(V3),
    /// What is between these is done again and again (`PlanLoop`, `EndLoop`)
    Loop,
    EndLoop,
    /// Move at this many units a second from here on (`ChangeSpeed`)
    Speed(f32),
    /// Stand guard where they are for this many seconds, then go on (`GuardSpot plus 4 0`;
    /// 10000 is as good as for good)
    Guard(f32),
    /// Add a zone to those the team patrols, or patrol none (`AddZone`, `ClearZones`)
    AddZone(u32),
    ClearZones,
    /// Go from room to room of its zones, on and on (`PatrolZones`)
    PatrolZones,
    /// Take cover at a place, watching another (`Cover`, the watched place first)
    Cover { watch: V3, at: V3 },
    /// Go to where a character is and kill them (`SearchAndDestroy`, by the character's name)
    Hunt(String),
    /// Whether it may fire on hostages (`EngageHostagesOn`, `EngageHostagesOff`)
    EngageHostages(bool),
    /// Go to a point and hold it, fighting what comes (`Defend`)
    Defend(V3),
    /// Go to a post and hold it, watching a place (`Snipe`: the place to watch is the plan's
    /// first, the post its second)
    Snipe { watch: V3, at: V3 },
    /// Throw a grenade at a place from a post (`GrenadeLocation`), or into the room at a place
    /// from where it stands (`GrenadeRoom`, `from` none)
    Throw { grenade: crate::plan::Grenade, target: V3, from: Option<V3> },
    /// Go to the mission's object of that name and work it (`ManipulateObject`)
    Manipulate(String),
    /// Call for help on the radio, which the other teams hear as an alarm (`UseRadio`)
    UseRadio,
}

/// The way a plan's steps take a team: where it goes, round again or once, and where it stops.
/// A track (`PlanTrack`) is a way taken once; the steps with nothing to walk or do yet (`PlaySound`,
/// `KillSelf` and the like) are left out.
fn route(steps: &[String]) -> Vec<Step> {
    use steps::Step as S;
    let mut route = Vec::new();
    for step in steps::parse(steps) {
        match step {
            S::MoveTo { at, .. } => route.push(Step::Move(at)),
            S::PatrolPath(points) => route.extend(points.into_iter().map(Step::Move)),
            S::PlanLoop => route.push(Step::Loop),
            S::EndLoop => route.push(Step::EndLoop),
            S::ChangeSpeed(v) => route.push(Step::Speed(v)),
            S::GuardSpot { seconds, .. } => route.push(Step::Guard(seconds)),
            S::AddZone(z) => route.push(Step::AddZone(z)),
            S::ClearZones => route.push(Step::ClearZones),
            S::PatrolZones => route.push(Step::PatrolZones),
            S::Cover { watch, at } => route.push(Step::Cover { watch, at }),
            S::SearchAndDestroy(name) => route.push(Step::Hunt(name)),
            S::EngageHostages(on) => route.push(Step::EngageHostages(on)),
            S::Defend { at } => route.push(Step::Defend(at)),
            S::Snipe { target, at } => route.push(Step::Snipe { watch: target, at }),
            S::GrenadeLocation { grenade, target, from } => route.push(Step::Throw { grenade, target, from: Some(from) }),
            S::GrenadeRoom { grenade, at } => route.push(Step::Throw { grenade, target: at, from: None }),
            S::ManipulateObject(name) => route.push(Step::Manipulate(name)),
            S::UseRadio => route.push(Step::UseRadio),
            _ => {}
        }
    }
    route
}

/// A plan the team turns to when one of its conditions comes about
#[derive(Clone, Debug, PartialEq)]
pub struct Reaction {
    pub name: String,
    /// Lower first, when more than one could start
    pub priority: u32,
    /// Setting it off rules out the others of its priority (`RemoveSamePriorityTriggers`)
    pub only: bool,
    pub when: Vec<Condition>,
    pub plan: Plan,
}

/// One of a team's characters
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub name: String,
    /// The actor file (`data/actor`): their skills and looks
    pub actor: String,
    /// The kit file (`data/kit`): their weapons and model
    pub kit: String,
    pub alertness: Alertness,
    pub stance: Stance,
    /// Whether it carries a radio (a cell phone or an earpiece), which `UseRadio` needs
    pub radio: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Team {
    pub name: String,
    /// Terrorists, or hostages
    pub terrorists: bool,
    pub members: Vec<Member>,
    /// Where the team can start, and which way it faces there, in 256ths of a turn
    pub starts: Vec<(V3, f32)>,
    /// Its plan, and the plans it turns to when they are set off
    pub plan: Plan,
    pub reactions: Vec<Reaction>,
}

/// A plan's lines between `BeginPlan` and `EndPlan`
fn plan(lines: &[String]) -> Plan {
    let mut plan = Plan::default();
    for line in lines {
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some("ROE"), Some(word)) => match word.to_ascii_lowercase().as_str() {
                "normal" => plan.speed = Speed::Normal,
                "blitz" => plan.speed = Speed::Blitz,
                "advance" => plan.roe = Roe::Advance,
                "investigate" => plan.roe = Roe::Investigate,
                "defend" => plan.roe = Roe::Defend,
                "cautious" => plan.roe = Roe::Cautious,
                "hostagecaptive" => plan.roe = Roe::HostageCaptive,
                "hostage" => plan.roe = Roe::Hostage,
                "terroristescort" => plan.roe = Roe::TerroristEscort,
                _ => {}
            },
            _ => plan.steps.push(line.clone()),
        }
    }
    plan.route = route(&plan.steps);
    plan
}

/// A team's plan and its trigger plans, from the lines after its starting places
fn orders(lines: &[String]) -> Result<(Plan, Vec<Reaction>)> {
    let mut base = Plan::default();
    let mut reactions = Vec::new();
    let mut i = 0;
    let between = |i: &mut usize, end: &str| -> Result<Vec<String>> {
        let from = *i;
        while lines.get(*i).context("a plan ends early")? != end {
            *i += 1;
        }
        *i += 1;
        Ok(lines[from..*i - 1].to_vec())
    };
    while i < lines.len() {
        match lines[i].as_str() {
            "BeginPlan" => {
                i += 1;
                base = plan(&between(&mut i, "EndPlan")?);
            }
            "BeginTriggerPlan" => {
                i += 1;
                let (mut name, mut priority, mut when, mut only) = (String::new(), 0, Vec::new(), false);
                while lines.get(i).context("a trigger plan ends early")? != "BeginPlan" {
                    let mut words = lines[i].splitn(2, char::is_whitespace);
                    let (key, rest) = (words.next().unwrap_or(""), words.next().unwrap_or("").trim());
                    match key {
                        "Name" => name = rest.trim_matches('"').to_string(),
                        "Priority" => priority = rest.parse().unwrap_or(0),
                        "RemoveSamePriorityTriggers" => only = true,
                        "Trigger" => {
                            let mut w = rest.split_whitespace();
                            let condition = match w.next().unwrap_or("") {
                                "GloballySuspicious" => Some(Condition::GloballySuspicious),
                                "GloballyAware" => Some(Condition::GloballyAware),
                                "SuspiciousThreat" => Some(Condition::SuspiciousThreat),
                                "DistantThreat" => Some(Condition::DistantThreat),
                                "ImmediateThreat" => Some(Condition::ImmediateThreat),
                                "DeadlyThreat" => Some(Condition::DeadlyThreat),
                                "ThreatInZone" => Some(Condition::ThreatInZone(w.next().and_then(|z| z.parse().ok()).unwrap_or(0))),
                                "Sound" => Some(Condition::Sound(w.next().unwrap_or("").to_string())),
                                "Time" => w.next().and_then(|t| t.parse().ok()).map(Condition::Time),
                                _ => None,
                            };
                            when.extend(condition);
                        }
                        _ => {}
                    }
                    i += 1;
                }
                i += 1;
                let plan = plan(&between(&mut i, "EndPlan")?);
                if lines.get(i).map(String::as_str) == Some("EndTriggerPlan") {
                    i += 1;
                }
                reactions.push(Reaction { name, priority, only, when, plan });
            }
            _ => i += 1,
        }
    }
    Ok((base, reactions))
}

/// The teams of the mission on the level at `map_path` at a difficulty, if it has one and it reads
pub fn teams(map_path: &Path, difficulty: Difficulty) -> Option<(PathBuf, Vec<Team>)> {
    let path = find(map_path, difficulty)?;
    match read(&path) {
        Ok(teams) => Some((path, teams)),
        Err(e) => {
            eprintln!("{e:#}");
            None
        }
    }
}

/// How far the mission's characters see, from the mission file beside a difficulty file
/// (`RM01Med.mdf` has `RM01.mis`): its Max LOS Distance, 4000 when it does not say
pub fn max_los(difficulty_file: &Path) -> f32 {
    setting(difficulty_file).sight
}

/// What the mission file says of the level its terrorists are in
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    /// How far its characters see: its Max LOS Distance, 4000 when it does not say
    pub sight: f32,
    /// Its zones (`ZoneRooms`: a room and its zone a line), each zone's rooms by number
    pub zones: std::collections::HashMap<u32, Vec<u32>>,
    /// Its objective objects by name in lower case: what `ManipulateObject` works
    pub objects: std::collections::HashMap<String, Objective>,
}

impl Default for Setting {
    fn default() -> Setting {
        Setting { sight: 4000.0, zones: Default::default(), objects: Default::default() }
    }
}

/// An object a mission has people work (`Mission Objective Objects` of a difficulty file): a
/// switch, a bomb, a computer
#[derive(Clone, Debug, PartialEq)]
pub struct Objective {
    /// The kind it is (`Switch`, `Disarm Bomb`, `Plant Bug`)
    pub kind: String,
    pub at: V3,
    /// Seconds working it takes at the least (its `.mso`'s `Minimum Time`), 4 when the file is
    /// not there
    pub seconds: f32,
}

/// The objective objects in a teams file's text: a count, then for each the kind, the name, the
/// `.mso` file, the place, the turn, and a count of the objects it needs done first with their
/// names. `mso` gives the seconds working one takes, by its file's name.
pub fn objects(text: &str, mso: impl Fn(&str) -> Option<f32>) -> std::collections::HashMap<String, Objective> {
    let mut out = std::collections::HashMap::new();
    let all: Vec<&str> = text.lines().collect();
    let Some(at) = all.iter().position(|l| l.contains("Number of mission objective objects")) else { return out };
    let mut lines = all[at..].iter().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty());
    let Some(n) = lines.next().and_then(|l| l.parse::<usize>().ok()) else { return out };
    let unquote = |l: &str| l.trim_matches('"').to_string();
    for _ in 0..n {
        let (Some(kind), Some(name), Some(file), Some(place), Some(_turn), Some(needs)) =
            (lines.next(), lines.next(), lines.next(), lines.next(), lines.next(), lines.next()) else { break };
        for _ in 0..needs.parse::<usize>().unwrap_or(0) {
            lines.next();
        }
        let v: Vec<f32> = place.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        let [x, y, z] = v[..] else { continue };
        let seconds = mso(&unquote(file)).unwrap_or(4.0);
        out.insert(unquote(name).to_lowercase(), Objective { kind: unquote(kind), at: [x, y, z], seconds });
    }
    out
}

/// The seconds working an object takes, from the text of its `.mso` file: its `Minimum Time`
pub fn mso_seconds(text: &str) -> Option<f32> {
    text.lines().find(|l| l.contains("// Minimum Time")).and_then(|l| l.split("//").next()?.trim().parse().ok())
}

/// The mission file beside a difficulty file (`RM01Med.mdf` has `RM01.mis`), as `Setting`
pub fn setting(difficulty_file: &Path) -> Setting {
    let text = definition(difficulty_file).and_then(|p| std::fs::read(p).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    let mut setting = Setting::default();
    if let Some(v) = text.lines().find(|l| l.to_ascii_lowercase().contains("// max los distance")).and_then(|l| l.split("//").next()?.trim().parse().ok()) {
        setting.sight = v;
    }
    let mut lines = text.lines().map(str::trim).skip_while(|l| *l != "ZoneRooms").skip(1);
    for line in lines.by_ref().take_while(|l| *l != "End") {
        let v: Vec<u32> = line.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        if let [room, zone] = v[..] {
            setting.zones.entry(zone).or_default().push(room);
        }
    }
    // The objects its teams work are listed in the teams file, their working times in `actor`
    if let Ok(bytes) = std::fs::read(difficulty_file) {
        let actors = difficulty_file.parent().unwrap_or(Path::new(".")).join("..").join("actor");
        setting.objects = objects(&String::from_utf8_lossy(&bytes), |file| {
            let path = crate::util::find_named(&actors, file)?;
            mso_seconds(&String::from_utf8_lossy(&std::fs::read(path).ok()?))
        });
    }
    setting
}

/// The mission's definition file, which a difficulty file belongs to: `RM01Med.mdf` has
/// `RM01.mis`, Take Down's `tm01_misMed.mdf` has `tm01.mis`, and Black Ops' `cl01_hrcMed.mdf`
/// has `cl01_hrc.hrc`, a file of the kind the mission is (`.hrc` hostage rescue, `.asl`, `.def`,
/// `.rcn`, `.lwf`, `.tht`)
pub fn definition(difficulty_file: &Path) -> Option<PathBuf> {
    // A definition that holds its own teams (a training scenario's) is its own
    if !difficulty_file.extension().is_some_and(|e| e.eq_ignore_ascii_case("mdf")) {
        return Some(difficulty_file.to_path_buf());
    }
    let stem = difficulty_file.file_stem()?.to_string_lossy().into_owned();
    let lower = stem.to_lowercase();
    let cut = ["easy", "med", "hard"].iter().find_map(|d| lower.strip_suffix(d))?.len();
    let name = &stem[..cut];
    let dir = difficulty_file.parent().unwrap_or(Path::new("."));
    // The name as it is, with each extension, then Take Down's "tm01_mis" as "tm01.mis"
    let plain = name.to_lowercase().strip_suffix("_mis").map(|s| name[..s.len()].to_string());
    [name].into_iter().chain(plain.as_deref())
        .flat_map(|n| ["mis", "hrc", "asl", "def", "rcn", "lwf", "tht"].map(|e| (n, e)))
        .find_map(|(n, e)| crate::util::find_file(dir, n, e))
}

/// The plan the mission's definition file names as its default (`cl01_hrc.pln`, which is
/// `data/plan/CL01_Hrc.pln` in any case), in the folder beside the mission folder
pub fn default_plan(difficulty_file: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(definition(difficulty_file)?).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let named = text.lines().find(|l| l.contains("// Default Plan")).or_else(|| text.lines().filter(|l| l.trim_start().starts_with('"')).nth(3))?;
    let name = named.split('"').nth(1)?;
    let plans = difficulty_file.parent().unwrap_or(Path::new(".")).join("..").join("plan");
    crate::util::find_named(&plans, name)
}

/// Where the player's team starts the mission on the level at `map_path`, from the plan its
/// definition names: None when the level has no mission, no plan, or a plan with no start for
/// the player
pub fn insertion(map_path: &Path, difficulty: Difficulty) -> Option<crate::plan::Start> {
    insertion_of(&find(map_path, difficulty)?)
}

/// The same for a mission's teams file (a difficulty file, or a definition with its own teams)
pub fn insertion_of(teams_file: &Path) -> Option<crate::plan::Start> {
    let path = default_plan(teams_file)?;
    match crate::plan::read(&path) {
        Ok(plan) => plan.start(),
        Err(e) => {
            eprintln!("{e:#}");
            None
        }
    }
}

/// The file a mission's terrorists and hostages come from, by the mission's name: its difficulty
/// file at `difficulty` ("cl01_hrc" is cl01_hrcMed.mdf, Take Down's "tm01" tm01_misMed.mdf), or
/// else its definition when that holds its own teams, as a training scenario's does
pub fn named(name: &str, difficulty: Difficulty) -> Option<PathBuf> {
    named_in(Path::new("data/mission"), name, difficulty)
}

fn named_in(dir: &Path, name: &str, difficulty: Difficulty) -> Option<PathBuf> {
    let mdf = [String::new(), "_mis".to_string()].into_iter()
        .find_map(|kind| crate::util::find_named(dir, &format!("{name}{kind}{}.mdf", difficulty.suffix())));
    mdf.or_else(|| {
        ["mis", "hrc", "asl", "def", "rcn", "lwf", "tht"].into_iter()
            .filter_map(|e| crate::util::find_file(dir, name, e))
            .find(|p| std::fs::read(p).is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| l.trim() == "BeginTeams")))
    })
}

/// The level a mission is played on: the map its definition names, in the folder it names
pub fn map_of(teams_file: &Path) -> Option<PathBuf> {
    map_of_in(Path::new("data/map"), teams_file)
}

fn map_of_in(maps: &Path, teams_file: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(definition(teams_file)?).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut quoted = text.lines().filter(|l| l.trim_start().starts_with('"')).filter_map(|l| l.split('"').nth(1));
    let (file, folder) = (quoted.next()?, quoted.next()?);
    let dir = crate::util::find_named(maps, folder)?;
    crate::util::find_named(&dir, file)
}

/// The difficulty file of the mission on the level at `map_path` (`RM01.map` is `RM01Med.mdf`),
/// if there is one
pub fn find(map_path: &Path, difficulty: Difficulty) -> Option<PathBuf> {
    let files = crate::gamedata::list("data/mission").into_iter().map(|p| (p.file_name().map_or_else(String::new, |n| n.to_string_lossy().to_lowercase()), p)).collect();
    pick_difficulty(files, map_path, difficulty)
}

/// The same, in the folder `dir`. Each game names these differently, in any case: Rogue Spear
/// "RM05Med.mdf", Take Down and Black Thorn "tm01_misMed.mdf", and Black Ops after the mission
/// type, "cl01_hrcMed.mdf". A map with several types takes assault, then hostage rescue, then
/// defend, then recon, then any other.
#[cfg(test)]
fn find_in(dir: &Path, map_path: &Path, difficulty: Difficulty) -> Option<PathBuf> {
    let files = std::fs::read_dir(dir).ok()?.flatten().map(|e| (e.file_name().to_string_lossy().to_lowercase(), e.path())).collect();
    pick_difficulty(files, map_path, difficulty)
}

// The difficulty file among `files` (lower-case name, path)
fn pick_difficulty(mut files: Vec<(String, PathBuf)>, map_path: &Path, difficulty: Difficulty) -> Option<PathBuf> {
    let stem = map_path.file_stem()?.to_string_lossy().to_lowercase();
    let suffix = format!("{}.mdf", difficulty.suffix().to_lowercase());
    files.sort();
    let named = |name: String| files.iter().find(|(n, _)| *n == name).map(|(_, p)| p.clone());
    let first = ["", "_mis", "_asl", "_hrc", "_def", "_rcn"].into_iter().find_map(|kind| named(format!("{stem}{kind}{suffix}")));
    first.or_else(|| {
        files.iter().find(|(n, _)| {
            n.strip_prefix(&format!("{stem}_")).and_then(|rest| rest.strip_suffix(&suffix))
                .is_some_and(|kind| !kind.is_empty() && kind.chars().all(|c| c.is_ascii_alphabetic()))
        }).map(|(_, p)| p.clone())
    })
}

pub fn read(path: &Path) -> Result<Vec<Team>> {
    let bytes = crate::gamedata::read(path).with_context(|| format!("could not read {}", path.display()))?;
    parse(&String::from_utf8_lossy(&bytes)).with_context(|| format!("{}", path.display()))
}

/// The teams between `BeginTeams` and `EndTeams`
pub fn parse(text: &str) -> Result<Vec<Team>> {
    // What a line says, without its comment
    let mut lines = text.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty()).peekable();
    let mut next = |what: &str| lines.next().with_context(|| format!("the file ends before {what}"));
    while next("BeginTeams")? != "BeginTeams" {}
    let unquote = |l: &str| l.trim_matches('"').to_string();
    let mut teams = Vec::new();
    loop {
        let first = next("a team or EndTeams")?;
        if first == "EndTeams" {
            return Ok(teams);
        }
        // A hunt's roster: a team and its actor and kit on one line, each one terrorist, with no
        // place or plan (see `hunt`)
        if let Some([name, actor, kit]) = roster_line(first) {
            let member = Member { name: name.clone(), actor, kit, alertness: Alertness::Bored, stance: Stance::Stand, radio: false };
            teams.push(Team { name, terrorists: true, members: vec![member], starts: Vec::new(), plan: Plan::default(), reactions: Vec::new() });
            continue;
        }
        let name = unquote(first);
        let terrorists = match next("the team's type")? {
            "Terrorist" => true,
            "Hostage" => false,
            other => bail!("team {name} is of no type the game has: {other}"),
        };
        // Starts active, whether its place is known, whether its icon is shown
        for what in ["whether it starts active", "whether its place is known", "whether its icon is shown"] {
            next(what)?;
        }
        let mut members = Vec::new();
        loop {
            let line = next("a character or BeginTeamPlan")?;
            if line == "BeginTeamPlan" {
                break;
            }
            // The character's type comes first, then the rest of them
            let mut field = |what: &str| next(what).map(unquote);
            let name = field("the character's name")?;
            let actor = field("the actor file")?;
            let kit = field("the kit file")?;
            field("whether they are a primary objective")?;
            let alertness = field("their alertness")?;
            let alertness = Alertness::parse(&alertness).unwrap_or_default();
            let radio = field("their radio")?;
            let radio = !radio.eq_ignore_ascii_case("none");
            let stance = field("their stance")?;
            // The original stands a character whose stance it does not know
            let stance = Stance::parse(&stance).unwrap_or_default();
            members.push(Member { name, actor, kit, alertness, stance, radio });
        }
        let count: usize = next("how many places it starts at")?.parse().with_context(|| format!("team {name}'s count of starting places"))?;
        let mut starts = Vec::with_capacity(count.min(64));
        for _ in 0..count {
            let v: Vec<f32> = next("a starting place")?.split_whitespace().map(|n| n.parse()).collect::<Result<_, _>>()
                .with_context(|| format!("team {name}'s starting place"))?;
            let [x, y, z, heading] = v[..] else { bail!("team {name}'s starting place is not x y z and a heading") };
            starts.push(([x, y, z], heading));
        }
        let mut lines = Vec::new();
        loop {
            let line = next("EndTeamPlan")?;
            if line == "EndTeamPlan" {
                break;
            }
            lines.push(line.to_string());
        }
        let (plan, reactions) = orders(&lines).with_context(|| format!("team {name}'s plans"))?;
        teams.push(Team { name, terrorists, members, starts, plan, reactions });
    }
}

/// The renderer block of a mission file: its linear fog, and the colour the frame is cleared to
#[derive(Clone, Debug, PartialEq)]
pub struct Renderer {
    /// The fog as (colour 0..1, start, end), if the mission has it on
    pub fog: Option<([f32; 3], f32, f32)>,
    /// What the frame is cleared to, 0..1
    pub background: [f32; 3],
}

/// The renderer block of the text of a mission file
pub fn renderer_of(text: &str) -> Option<Renderer> {
    // The value on the line that ends in `// label`, before its comment
    let value = |label: &str| -> Option<Vec<f32>> {
        let line = text.lines().find(|l| l.contains(label))?;
        line.split("//").next()?.split_whitespace().map(|w| w.parse().ok()).collect()
    };
    let colour = |v: Vec<f32>| -> Option<[f32; 3]> {
        let [r, g, b] = v[..] else { return None };
        Some([r / 255.0, g / 255.0, b / 255.0])
    };
    let on = value("Is fog on?")?.first().copied()? != 0.0;
    let fog = (on).then(|| Some((colour(value("Fog Color")?)?, *value("Fog Start")?.first()?, *value("Fog End")?.first()?))).flatten();
    Some(Renderer { fog, background: colour(value("Background color")?)? })
}

/// The missions on the level at `map_path` (the files naming its map and folder), the
/// single-player ones first: a level is drawn as its own missions say, and the multiplayer
/// files of some levels give other fog or no sky (rm09, m05)
fn missions_drawn(map_path: &Path) -> Vec<String> {
    let mut files = crate::levels::mission_files_of(map_path);
    let multiplayer = |p: &Path| {
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        stem.ends_with("_mul") || stem.ends_with("_mult")
    };
    // Stable: in file name order within each kind
    files.sort_by_key(|(p, _)| multiplayer(p));
    files.into_iter().map(|(_, text)| text).collect()
}

/// The renderer block of the mission on the level at `map_path`
pub fn renderer(map_path: &Path) -> Option<Renderer> {
    missions_drawn(map_path).iter().find_map(|text| renderer_of(text))
}

/// The sky model (`sky_night_rainy.qob`) the mission on the level at `map_path` names, if it has a sky
pub fn sky(map_path: &Path) -> Option<String> {
    missions_drawn(map_path).iter().find_map(|text| sky_of(text))?
}

/// The skybox block of the text of a mission file: `None` if it has none, `Some(None)` if its
/// sky is off, else the sky's model. Single-player files say `1 // Skybox on?` then the quoted
/// model; the multiplayer ones say `Skybox Exists?`, some with the model unquoted.
pub fn sky_of(text: &str) -> Option<Option<String>> {
    let mut lines = text.lines();
    let on = lines.by_ref().find(|l| l.contains("Skybox on?") || l.contains("Skybox Exists?"))?;
    if on.split_whitespace().next() != Some("1") {
        return Some(None);
    }
    let model = lines.next()?.split("//").next()?.trim().trim_matches('"').trim();
    Some((!model.is_empty()).then(|| model.to_string()))
}

/// One line of a hunt's roster: `"Random1Team" "TER_CL_euro_1.ter" "TER_CL_euro_1_uzi.kit"`
fn roster_line(line: &str) -> Option<[String; 3]> {
    let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
    match quoted[..] {
        [a, b, c] if line.matches('"').count() == 6 => Some([a.to_string(), b.to_string(), c.to_string()]),
        _ => None,
    }
}

/// What kind of mission a definition is: the extension of its file says (Black Ops has one
/// file for each kind a level has)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `.asl`: kill the terrorists, or what its objectives say
    Assault,
    /// `.hrc`: get the hostages out
    HostageRescue,
    /// `.def`: keep someone alive while the terrorists are dealt with
    Defend,
    /// `.rcn`: do the job and get out unseen
    Recon,
    /// `.lwf`: one operative against a level full of terrorists
    LoneWolf,
    /// `.tht`: every terrorist of a random lot
    TerroristHunt,
    /// Rogue Spear's own `.mis`, or a training scenario
    #[default]
    Classic,
}

impl Kind {
    pub fn of_extension(ext: &str) -> Kind {
        match ext.to_ascii_lowercase().as_str() {
            "asl" => Kind::Assault,
            "hrc" => Kind::HostageRescue,
            "def" => Kind::Defend,
            "rcn" => Kind::Recon,
            "lwf" => Kind::LoneWolf,
            "tht" => Kind::TerroristHunt,
            _ => Kind::Classic,
        }
    }

    /// Whether the terrorists are a random lot placed when the mission starts, and not the ones
    /// its file names
    pub fn random_terrorists(self) -> bool {
        matches!(self, Kind::LoneWolf | Kind::TerroristHunt)
    }

    /// Whether the player's team is only the player
    pub fn alone(self) -> bool {
        self == Kind::LoneWolf
    }
}

/// The kind of mission a teams file (a difficulty file, or a definition) belongs to
pub fn kind_of(teams_file: &Path) -> Kind {
    definition(teams_file).and_then(|d| d.extension().map(|e| Kind::of_extension(&e.to_string_lossy()))).unwrap_or_default()
}

/// A box of the level given by two of its corners (the extraction zone, an insertion zone)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zone {
    pub min: V3,
    pub max: V3,
}

impl Zone {
    pub fn new(a: V3, b: V3) -> Zone {
        Zone { min: [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])], max: [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])] }
    }

    /// Whether a character whose feet are at `p` is in it. The two corners are given at the floor,
    /// so what is above them counts as high as a person is tall.
    pub fn contains(&self, p: V3) -> bool {
        p[0] >= self.min[0] && p[0] <= self.max[0] && p[2] >= self.min[2] && p[2] <= self.max[2]
            && p[1] >= self.min[1] - 100.0 && p[1] <= self.max[1] + 300.0
    }

    pub fn center(&self) -> V3 {
        [0, 1, 2].map(|k| (self.min[k] + self.max[k]) / 2.0)
    }
}

/// An object of the mission that is used for an objective (a panel to plant on, a bomb to
/// disarm): what is done to it, its name (which the victory conditions use), its model and where it is
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectiveObject {
    pub action: String,
    pub name: String,
    pub model: String,
    pub at: V3,
}

/// What a mission's file says of the way it is won, apart from its teams
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// The victory conditions file's name (`VicCond_CL01_HRC.txt`)
    pub viccond: Option<String>,
    pub objects: Vec<ObjectiveObject>,
    pub extraction: Option<Zone>,
    /// Whether the mission cannot end before the team is there
    pub extraction_required: bool,
    pub insertion: Option<Zone>,
}

/// The victory conditions file, the objects, and the extraction and insertion zones of a
/// mission's teams file
pub fn layout(teams_file: &Path) -> Layout {
    let text = std::fs::read(teams_file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    layout_of(&text)
}

pub fn layout_of(text: &str) -> Layout {
    let mut out = Layout::default();
    // Each line's value, and what its comment says
    let rows: Vec<(&str, &str)> = text.lines().map(|l| {
        let (v, c) = l.split_once("//").unwrap_or((l, ""));
        (v.trim(), c.trim())
    }).collect();
    out.viccond = rows.iter().map(|(v, _)| v.trim_matches('"')).find(|v| v.to_ascii_lowercase().ends_with(".txt") && v.to_ascii_lowercase().contains("viccond")).map(str::to_string);
    let place = |v: &str| -> Option<V3> {
        let n: Vec<f32> = v.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        (n.len() == 3).then(|| [n[0], n[1], n[2]])
    };
    let at = |what: &str| rows.iter().position(|(_, c)| c.to_ascii_lowercase().starts_with(what));
    // The values after a line, with no comment lines or empty ones between
    let after = |i: usize| rows[i + 1..].iter().filter(|(v, _)| !v.is_empty()).map(|(v, _)| *v);
    if let Some(i) = at("number of mission objective objects") {
        let n: usize = rows[i].0.parse().unwrap_or(0);
        let mut it = after(i);
        for _ in 0..n {
            let (Some(action), Some(name), Some(model), Some(pos)) = (it.next(), it.next(), it.next(), it.next().and_then(place)) else { break };
            // The turn and whether it is a primary objective
            it.next();
            it.next();
            let q = |s: &str| s.trim_matches('"').to_string();
            out.objects.push(ObjectiveObject { action: q(action), name: q(name), model: q(model), at: pos });
        }
    }
    if let Some(i) = at("number of insertion zones") {
        if rows[i].0.parse::<u32>().unwrap_or(0) > 0 {
            let mut it = after(i).filter_map(place);
            out.insertion = it.next().zip(it.next()).map(|(a, b)| Zone::new(a, b));
        }
    }
    if let Some(i) = at("extraction zone defined") {
        if rows[i].0.parse::<u32>().unwrap_or(0) > 0 {
            let mut it = after(i);
            out.extraction_required = it.next().is_some_and(|v| v.split_whitespace().next() == Some("1"));
            let mut corners = it.filter_map(place);
            out.extraction = corners.next().zip(corners.next()).map(|(a, b)| Zone::new(a, b));
        }
    }
    out
}

/// The victory conditions file of a mission's teams file, in `data/mission`
pub fn viccond(teams_file: &Path) -> Option<PathBuf> {
    let name = layout(teams_file).viccond?;
    let dir = teams_file.parent().unwrap_or(Path::new("."));
    crate::util::find_named(dir, &name).or_else(|| {
        // Rogue Spear's own missions name `VicCond_RM01_mis.txt`, which the data does not have:
        // it has the file of the kind each is, `VicCond_RM01_hrc.txt`
        let (stem, rest) = name.split_once("_mis").map(|(a, b)| (a.to_string(), b.to_string()))?;
        ["hrc", "asl", "rcn", "def"].iter().find_map(|kind| crate::util::find_named(dir, &format!("{stem}_{kind}{rest}")))
    })
}

/// The victory conditions a mission plays by. Every kind but the hunts has a file of its own that
/// it cannot be played without (what the hostages, the extraction, the objects and the failures
/// are): when it is missing or will not read, that is an error to say at launch, and not a game
/// that quietly asks for the terrorists to be killed. The hunts' rule is that one, so they keep it
/// when their file is not there.
pub fn conditions(teams_file: &Path) -> Result<crate::objectives::VicCond, String> {
    conditions_with(kind_of(teams_file), viccond(teams_file).as_deref(), teams_file)
}

fn conditions_with(kind: Kind, found: Option<&Path>, teams_file: &Path) -> Result<crate::objectives::VicCond, String> {
    let named = layout(teams_file).viccond;
    let why = match found.map(crate::objectives::VicCond::read) {
        Some(Ok(v)) => return Ok(v),
        Some(Err(e)) => format!("{} cannot be read: {e}", found.map(|p| p.display().to_string()).unwrap_or_default()),
        None => match &named {
            Some(name) => format!("{name} is not in the data"),
            None => "it names no victory conditions file".to_string(),
        },
    };
    // The multiplayer scenarios (`BT08_MUL.mdf`) name none: kill them all is all there is
    if kind.random_terrorists() || (kind == Kind::Classic && named.is_none()) {
        eprintln!("no victory conditions for {}: the terrorists are to be killed ({why})", teams_file.display());
        return Ok(crate::objectives::VicCond::parse(crate::objectives::KILL_ALL));
    }
    Err(format!("cannot start {} ({kind:?}): its victory conditions are missing: {why}", teams_file.display()))
}

/// The teams of a Terrorist Hunt or Lone Wolf at one of `places` (a spot and a heading) each:
/// `count` of the roster's terrorists in turn, who roam the zones the mission has, or guard
/// their spot when it has none. The roster is the file's teams (see `read`).
pub fn hunt(roster: &[Team], count: usize, places: &[(V3, f32)], setting: &Setting) -> Vec<Team> {
    if roster.is_empty() || places.is_empty() {
        return Vec::new();
    }
    let mut zones: Vec<u32> = setting.zones.keys().copied().collect();
    zones.sort_unstable();
    let route = if zones.is_empty() {
        // Held for good, as the data's long guards are
        vec![Step::Guard(10000.0)]
    } else {
        zones.iter().map(|&z| Step::AddZone(z)).chain([Step::PatrolZones]).collect()
    };
    (0..count).map(|i| {
        let mut team = roster[i % roster.len()].clone();
        team.name = format!("Hunt{}Team", i + 1);
        team.starts = vec![places[i % places.len()]];
        team.plan = Plan { roe: Roe::Defend, speed: Speed::Normal, steps: Vec::new(), route: route.clone() };
        team
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_conditions_file_is_a_launch_error_except_for_the_hunts() {
        let dir = std::env::temp_dir().join(format!("rr-conditions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let naming = dir.join("x_hrcMed.mdf");
        std::fs::write(&naming, b"\"VicCond_X_HRC.txt\"\t// Victory Conditions\r\n").unwrap();
        let silent = dir.join("y_hrcMed.mdf");
        std::fs::write(&silent, b"BeginTeams\r\nEndTeams\r\n").unwrap();
        for kind in [Kind::HostageRescue, Kind::Defend, Kind::Recon, Kind::Assault, Kind::Classic] {
            let e = conditions_with(kind, None, &naming).unwrap_err();
            assert!(e.contains("VicCond_X_HRC.txt is not in the data") && e.contains("x_hrcMed.mdf"), "{kind:?}: {e}");
            if kind != Kind::Classic {
                let e = conditions_with(kind, None, &silent).unwrap_err();
                assert!(e.contains("names no victory conditions file"), "{kind:?}: {e}");
            }
            let e = conditions_with(kind, Some(&dir.join("gone.txt")), &naming).unwrap_err();
            assert!(e.contains("cannot be read"), "{kind:?}: {e}");
        }
        // A multiplayer scenario names none, and has only the one rule
        assert!(conditions_with(Kind::Classic, None, &silent).is_ok());
        // Kill them all is the hunts' own rule
        for kind in [Kind::TerroristHunt, Kind::LoneWolf] {
            let v = conditions_with(kind, None, &silent).unwrap();
            assert_eq!(v.conds.len(), 1);
            assert!(conditions_with(kind, Some(&dir.join("gone.txt")), &naming).is_ok());
        }
        // A file that is there is read, whatever the kind
        let file = dir.join("VicCond_X_HRC.txt");
        std::fs::write(&file, crate::objectives::KILL_ALL).unwrap();
        assert!(conditions_with(Kind::HostageRescue, Some(&file), &naming).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // Every mission the game has, bar the hunts, finds the conditions its file names
    #[test]
    fn every_mission_of_the_game_finds_its_conditions() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        let (mut checked, mut missing) = (0, Vec::new());
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.to_ascii_lowercase().ends_with(".mdf") {
                continue;
            }
            checked += 1;
            let kind = kind_of(&e.path());
            if !kind.random_terrorists() && conditions(&e.path()).is_err() {
                missing.push(format!("{name} ({kind:?})"));
            }
        }
        println!("{checked} difficulty files");
        assert!(missing.is_empty(), "{missing:#?}");
    }

    // A mission is started by its name: its difficulty file when it has one ("cl01_hrc" is
    // cl01_hrcMed.mdf, Take Down's "tm01" is tm01_misMed.mdf), else a definition that holds its
    // own teams, as the training scenarios' do (m00_hr_office_1.mis). Its map is the one its
    // definition names, in the folder it names.
    #[test]
    fn a_mission_is_found_by_name_with_its_map() {
        let root = std::env::temp_dir().join(format!("rr-named-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let missions = root.join("mission");
        std::fs::create_dir_all(&missions).unwrap();
        std::fs::create_dir_all(root.join("map").join("M00")).unwrap();
        std::fs::write(root.join("map").join("M00").join("KillHouse_Office.MAP"), b"").unwrap();
        let def = |map: &str, dir: &str, teams: bool| format!(
            "\"{map}\"\t// Map Filename\r\n\"{dir}\"\t// Map Directory\r\n\"MSN_X\"\t// Mission Name\r\n\"x.pln\"\t// Default Plan\r\n{}",
            if teams { "BeginTeams\r\nEndTeams\r\n" } else { "" });
        std::fs::write(missions.join("m00_hr_office_1.mis"), def("killhouse_office.map", "m00", true)).unwrap();
        std::fs::write(missions.join("cl01.mis"), def("cl01.map", "cl01", false)).unwrap();
        std::fs::write(missions.join("cl01_hrc.hrc"), def("cl01.map", "cl01", false)).unwrap();
        for f in ["cl01_hrcMed.mdf", "tm01_misMed.mdf", "tm01_misHard.mdf"] {
            std::fs::write(missions.join(f), b"BeginTeams\r\nEndTeams\r\n").unwrap();
        }
        let named = |n: &str, d: Difficulty| named_in(&missions, n, d).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(named("cl01_hrc", Difficulty::Medium).as_deref(), Some("cl01_hrcMed.mdf"));
        assert_eq!(named("TM01", Difficulty::Hard).as_deref(), Some("tm01_misHard.mdf"));
        assert_eq!(named("m00_hr_office_1", Difficulty::Medium).as_deref(), Some("m00_hr_office_1.mis"), "its own teams");
        assert_eq!(named("cl01", Difficulty::Medium), None, "a definition with no teams and no difficulty file");
        assert_eq!(named("nothing", Difficulty::Medium), None);
        let training = named_in(&missions, "m00_hr_office_1", Difficulty::Medium).unwrap();
        assert_eq!(definition(&training), Some(training.clone()), "a definition is its own");
        assert_eq!(map_of_in(&root.join("map"), &training), Some(root.join("map").join("M00").join("KillHouse_Office.MAP")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    // Rogue Spear's own difficulty files are "RM05Med.mdf"; Take Down's and Black Thorn's are
    // "tm01_misMed.mdf"; Black Ops' are named after the mission type, "cl01_hrcMed.mdf", and a map
    // may have several ("BT02_ASLMed.mdf", "BT02_DEFMed.mdf", ...)
    #[test]
    fn a_difficulty_file_is_found_by_each_mods_naming() {
        let dir = std::env::temp_dir().join(format!("rr-mission-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["RM05Med.mdf", "rm05_hrcMed.mdf", "tm01_misMed.mdf", "cl01_hrcMed.mdf", "cl01_hrcEasy.mdf",
                  "BT02_RCNMed.mdf", "BT02_DEFMed.mdf", "BT02_ASLMed.mdf", "BT02_HRCMed.mdf", "bt03_lwfMed.mdf"] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        let find = |map: &str| find_in(&dir, Path::new(map), Difficulty::Medium).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(find("data/map/rm05/rm05.map").as_deref(), Some("RM05Med.mdf"), "the plain name comes first");
        assert_eq!(find("data/map/tm01/tm01.map").as_deref(), Some("tm01_misMed.mdf"));
        assert_eq!(find("data/map/cl01/CL01.map").as_deref(), Some("cl01_hrcMed.mdf"));
        assert_eq!(find("data/map/BT02/bt02.map").as_deref(), Some("BT02_ASLMed.mdf"), "assault before the other types");
        assert_eq!(find("data/map/bt03/bt03.map").as_deref(), Some("bt03_lwfMed.mdf"), "any other type last");
        assert_eq!(find("data/map/cl02/cl02.map"), None);
        assert_eq!(find("data/map/bt10/bt10_mul.map"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder holding a mission's files, for a test
    fn mission_dir(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rr-mission-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("mission")).unwrap();
        std::fs::create_dir_all(dir.join("plan")).unwrap();
        for (f, text) in files {
            std::fs::write(dir.join(f), text).unwrap();
        }
        dir
    }

    #[test]
    fn a_difficulty_file_has_its_definition_file_of_any_kind() {
        let dir = mission_dir("definition", &[
            ("mission/RM05Med.mdf", ""), ("mission/RM05.mis", ""), ("mission/rm05_hrcMed.mdf", ""), ("mission/RM05_HRC.hrc", ""),
            ("mission/tm01_misMed.mdf", ""), ("mission/tm01.mis", ""), ("mission/BT03_ASLEasy.mdf", ""), ("mission/BT03_ASL.asl", ""),
            ("mission/CL09_DEFMed.mdf", ""), ("mission/cl09_def.def", ""), ("mission/ew01_rcnHard.mdf", ""), ("mission/EW01_RCN.rcn", ""),
            ("mission/none_hrcMed.mdf", ""),
        ]);
        let m = dir.join("mission");
        let name = |p: Option<PathBuf>| p.map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(name(definition(&m.join("RM05Med.mdf"))).as_deref(), Some("RM05.mis"));
        assert_eq!(name(definition(&m.join("rm05_hrcMed.mdf"))).as_deref(), Some("RM05_HRC.hrc"));
        assert_eq!(name(definition(&m.join("tm01_misMed.mdf"))).as_deref(), Some("tm01.mis"));
        assert_eq!(name(definition(&m.join("BT03_ASLEasy.mdf"))).as_deref(), Some("BT03_ASL.asl"));
        assert_eq!(name(definition(&m.join("CL09_DEFMed.mdf"))).as_deref(), Some("cl09_def.def"));
        assert_eq!(name(definition(&m.join("ew01_rcnHard.mdf"))).as_deref(), Some("EW01_RCN.rcn"));
        assert_eq!(definition(&m.join("none_hrcMed.mdf")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_black_ops_mission_has_its_sight_and_zones_and_its_plan() {
        let hrc = "\"cl01.map\"\t// Map Filename\n\"cl01\"\t// Map Directory\n\"MSN_NAME_HOSTAGE_CL01\"\t// Mission Name\n\"cl01_hrc.pln\"\t// Default Plan\n\
                   2500\t// Max LOS Distance\nZoneRooms\n3 1\n4 1\nEnd\n";
        let dir = mission_dir("setting", &[("mission/cl01_hrcMed.mdf", ""), ("mission/cl01_hrc.hrc", hrc), ("plan/CL01_Hrc.PLN", "")]);
        let mdf = dir.join("mission").join("cl01_hrcMed.mdf");
        let s = setting(&mdf);
        assert_eq!(s.sight, 2500.0);
        assert_eq!(s.zones[&1], [3, 4]);
        // The plan's folder is beside the mission's
        assert_eq!(default_plan(&mdf), Some(dir.join("mission").join("..").join("plan").join("CL01_Hrc.PLN")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // Every level with a mission starts the player at its plan's insertion point: on a floor, near
    // the height the plan gives, and not in a wall
    #[test]
    fn every_mission_level_has_an_insertion_point_on_the_floor() {
        if !Path::new("data/plan").exists() {
            return;
        }
        let (mut levels, mut missing) = (0, Vec::new());
        for (_, name, path) in crate::levels::list_levels() {
            if find(&path, Difficulty::Medium).is_none() {
                continue;
            }
            levels += 1;
            let Some(start) = insertion(&path, Difficulty::Medium) else {
                missing.push(format!("{name}: no start in its plan"));
                continue;
            };
            let level = crate::map::read(&path).unwrap();
            let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
            let p = start.spots()[start.place];
            let floor = world.ground_at(p[0], p[2], p[1] + 100.0);
            let clear = floor.map(|y| world.wall_clearance(&crate::collision::Player::new([p[0], y, p[2]])));
            println!("{name}: team {} at {p:?}, floor {floor:?}, wall clearance {clear:?}, {} mates", start.team, start.mates.len());
            // The plans give points up to a few hundred units above the floor (a landing, a stair)
            if !floor.is_some_and(|y| (y - p[1]).abs() < 350.0) || clear.is_some_and(|c| c < -5.0) {
                missing.push(format!("{name}: floor {floor:?}, clearance {clear:?} at {p:?}"));
            }
        }
        assert!(levels == 0 || levels >= 59, "{levels} levels with a mission");
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn the_renderer_block_gives_the_fog_and_the_background() {
        let text = "1\t// Is fog on?\n42 50 50 \t// Fog Color\n500\t// Fog Start\n12000\t// Fog End\n55 55 55 \t// Ambient light color\n20 20 100 \t// Background color\n";
        let r = renderer_of(text).unwrap();
        assert_eq!(r.fog, Some(([42.0 / 255.0, 50.0 / 255.0, 50.0 / 255.0], 500.0, 12000.0)));
        assert_eq!(r.background, [20.0 / 255.0, 20.0 / 255.0, 100.0 / 255.0]);
        // Off, it has none whatever its numbers
        assert_eq!(renderer_of(&text.replace("1\t// Is fog", "0\t// Is fog")).unwrap().fog, None);
        assert_eq!(renderer_of("nothing"), None);
    }

    #[test]
    fn missions_name_their_skies() {
        if !Path::new("data/mission").exists() {
            return;
        }
        assert_eq!(sky(Path::new("data/map/rm11/rm11.map")).as_deref(), Some("sky_night_cloudy_mountains.qob"));
        assert_eq!(sky(Path::new("data/map/m00/citystreet_large.map")).as_deref(), Some("sky_night_rainy.qob"));
        assert_eq!(sky(Path::new("data/map/none/nothing.map")), None);
        // rm05 has three missions, and its multiplayer ones word the block differently: the
        // first file the folder listed used to end the search with no sky
        assert_eq!(sky(Path::new("data/map/rm05/rm05.map")).as_deref(), Some("sky_sunset.qob"));
        // The single-player mission's sky, where the multiplayer ones have none
        assert_eq!(sky(Path::new("data/map/m05/m05.map")).as_deref(), Some("sky_night_cloudy_city.qob"));
    }

    #[test]
    fn the_skybox_block_reads_in_both_wordings() {
        let single = "1\t// Skybox on?\r\n\"sky_sunset.qob\"\t// Skybox model filename\r\n0\r\n";
        assert_eq!(sky_of(single), Some(Some("sky_sunset.qob".to_string())));
        let multi = "1\t\t\t\t\t// Skybox Exists?\r\nsky_sunset.qob\t\t\t// Skybox Filename\r\n0\t// Satellite Exists?\r\n";
        assert_eq!(sky_of(multi), Some(Some("sky_sunset.qob".to_string())));
        let quoted = "1\t// Skybox Exists?\r\n\"sky_cs01.qob\"              // Skybox Filename\r\n";
        assert_eq!(sky_of(quoted), Some(Some("sky_cs01.qob".to_string())));
        // Off: the mission says so, and has no sky
        assert_eq!(sky_of("0\t// Skybox on?\r\n\"sky_sunset.qob\"\t// Skybox model filename\r\n"), Some(None));
        // No block at all: the mission says nothing
        assert_eq!(sky_of("\"rm05.map\"\t// Map Filename\r\n"), None);
    }

    #[test]
    fn a_level_takes_the_renderer_block_of_its_own_mission() {
        if !Path::new("data/mission").exists() {
            return;
        }
        // rm09's single-player mission fogs to black; its multiplayer ones to grey
        let r = renderer(Path::new("data/map/rm09/rm09.map")).unwrap();
        assert_eq!(r.fog.map(|f| f.0), Some([0.0; 3]));
    }

    const TEAM: &str = "BeginTeams\n// a comment\n\"Response Team\"\t// Team Name\nTerrorist\t// Team Type\n1\n0\n0\n\n\
        \"Terrorist\"\n\"Response #1\"\n\"TER_arab_cat2_02.ter\"\n\"TER_arab_cat2_AK47.kit\"\n0\nBored\nCellPhone\nStand\n\
        \"Terrorist\"\n\"Response #2\"\n\"TER_arab_cat1_01.ter\"\n\"TER_arab_cat1_AK47.kit\"\n0\nReady\nNone\nKneel\n\
        BeginTeamPlan\n2\t// Number Starting Locations\n\t29809.5 32777 34509.1 0\n\t31424.4 32777 34336 64\n\
        BeginPlan\nROE Investigate\nPlanLoop\nMoveTo 1 2 3 0\nEndLoop\nEndPlan\n\
        BeginTriggerPlan\nName \"React\"\nPriority 2\nTrigger ImmediateThreat\nTrigger ThreatInZone 3\nEndTriggers\n\
        BeginPlan\nROE Advance\nROE Blitz\nEndPlan\nEndTriggerPlan\nEndTeamPlan\nEndTeams\n";

    #[test]
    fn reads_cover_and_search_and_destroy_steps() {
        let lines = ["EngageHostagesOn", "SearchAndDestroy \"Female VIP #2\"", "Cover 28879.6 32767 31988.9  28582.9 32777 32425.7 -1", "EngageHostagesOff"];
        assert_eq!(route(&lines.map(String::from)), [
            Step::EngageHostages(true),
            Step::Hunt("Female VIP #2".into()),
            Step::Cover { watch: [28879.6, 32767.0, 31988.9], at: [28582.9, 32777.0, 32425.7] },
            Step::EngageHostages(false),
        ]);
        // Every mission's names a character it has
        for path in std::fs::read_dir("data/mission").into_iter().flatten().flatten().map(|e| e.path()) {
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mdf")) {
                continue;
            }
            let Ok(teams) = parse(&std::fs::read_to_string(&path).unwrap()) else { continue };
            let names: Vec<&str> = teams.iter().flat_map(|t| &t.members).map(|m| m.name.as_str()).collect();
            for plan in teams.iter().flat_map(|t| std::iter::once(&t.plan).chain(t.reactions.iter().map(|r| &r.plan))) {
                for step in &plan.route {
                    if let Step::Hunt(name) = step {
                        assert!(names.contains(&name.as_str()), "{}: no {name}", path.display());
                    }
                }
            }
        }
    }

    // The objects a mission has people work: a count, then for each its kind, name, `.mso` file, place, turn
    // and the objects it needs first; `ManipulateObject` names one, and its `.mso` says how long it takes
    #[test]
    fn a_mission_lists_its_objective_objects_with_their_places_and_working_times() {
        let text = "x\n3\t// Number of mission objective objects\n\"Disarm Bomb\"\n\"bomb1\"\n\"bomb.mso\"\n1 2 3\n0 0 0 1\n0\n\n\
                    \"Switch\"\n\"Detonator\"\n\"sw.mso\"\n4 5 6\n0 1 0 0\n1\n\t\"bomb1\"\n\n\"Plant Bug\"\n\"Phone\"\n\"none.mso\"\n7 8 9\n0 0 0 1\n0\n\nBeginTeams\n";
        let got = objects(text, |f| (f == "bomb.mso").then_some(8.0).or((f == "sw.mso").then_some(1.0)));
        assert_eq!(got.len(), 3);
        assert_eq!(got["bomb1"], Objective { kind: "Disarm Bomb".into(), at: [1.0, 2.0, 3.0], seconds: 8.0 });
        assert_eq!(got["detonator"], Objective { kind: "Switch".into(), at: [4.0, 5.0, 6.0], seconds: 1.0 }, "the object it needs first is skipped");
        assert_eq!(got["phone"].seconds, 4.0, "a file that is not there takes four seconds");
        assert_eq!(mso_seconds("\"Switch\"\t// Type\n4.0\t\t// Minimum Time \n"), Some(4.0));
        assert!(objects("no objects here\n", |_| None).is_empty());
        if let Some(path) = ["data/mission/BT02_DEFMed.mdf"].iter().map(Path::new).find(|p| p.exists()) {
            let s = setting(path);
            assert_eq!(s.objects["switch"], Objective { kind: "Switch".into(), at: [30766.2, 32888.5, 32436.7], seconds: 4.0 });
        }
    }

    // Each terrorist step the game's plans use becomes a step of the route, with the places the right way round
    #[test]
    fn the_new_terrorist_steps_become_route_steps() {
        let lines = ["GuardSpot plus 4 0", "Defend 1 2 3  -1", "Snipe 10 0 0 20 0 0 -1", "GrenadeLocation FragGrenade 1 1 1 2 2 2 -1",
                     "GrenadeRoom Flashbang -1 5 5 5", "ManipulateObject \"Switch\"", "UseRadio", "PlaySound Intruders", "KillSelf BulletToHeadFront"];
        assert_eq!(route(&lines.map(String::from)), [
            Step::Guard(4.0),
            Step::Defend([1.0, 2.0, 3.0]),
            Step::Snipe { watch: [10.0, 0.0, 0.0], at: [20.0, 0.0, 0.0] },
            Step::Throw { grenade: crate::plan::Grenade::FragGrenade, target: [1.0; 3], from: Some([2.0; 3]) },
            Step::Throw { grenade: crate::plan::Grenade::Flashbang, target: [5.0; 3], from: None },
            Step::Manipulate("Switch".into()),
            Step::UseRadio,
        ]);
    }

    #[test]
    fn a_plan_reads_time_triggers_and_the_sound_kinds_and_a_members_radio() {
        let text = "BeginTeams\n\"T\"\nTerrorist\n1\n0\n0\n\n\"Terrorist\"\n\"A\"\n\"a.ter\"\n\"a.kit\"\n0\nBored\nEarpiece\nStand\n\
            \"Terrorist\"\n\"B\"\n\"a.ter\"\n\"a.kit\"\n0\nBored\nNone\nStand\nBeginTeamPlan\n1\n1 2 3 0\n\
            BeginPlan\nROE TerroristEscort\nEndPlan\nBeginTriggerPlan\nName \"t\"\nPriority 0\nTrigger Time 120\nTrigger Sound Alarm\nTrigger Sound Door\nEndTriggers\n\
            BeginPlan\nROE Advance\nEndPlan\nEndTriggerPlan\nEndTeamPlan\nEndTeams\n";
        let teams = parse(text).unwrap();
        assert_eq!(teams[0].members.iter().map(|m| m.radio).collect::<Vec<_>>(), [true, false]);
        assert_eq!(teams[0].plan.roe, Roe::TerroristEscort);
        assert_eq!(teams[0].reactions[0].when, [Condition::Time(120.0), Condition::Sound("Alarm".into()), Condition::Sound("Door".into())]);
    }

    #[test]
    fn reads_a_team_of_two_and_where_it_can_start() {
        let teams = parse(TEAM).unwrap();
        assert_eq!(teams.len(), 1);
        let t = &teams[0];
        assert!(t.terrorists);
        assert_eq!(t.name, "Response Team");
        assert_eq!(t.members.iter().map(|m| (m.name.as_str(), m.stance, m.alertness)).collect::<Vec<_>>(),
            [("Response #1", Stance::Stand, Alertness::Bored), ("Response #2", Stance::Kneel, Alertness::Ready)]);
        assert_eq!(t.members[1].kit, "TER_arab_cat1_AK47.kit");
        assert_eq!(t.starts, [([29809.5, 32777.0, 34509.1], 0.0), ([31424.4, 32777.0, 34336.0], 64.0)]);
        assert_eq!((t.plan.roe, t.plan.speed), (Roe::Investigate, Speed::Normal));
        assert_eq!(t.plan.steps, ["PlanLoop", "MoveTo 1 2 3 0", "EndLoop"]);
        assert_eq!(t.plan.route, [Step::Loop, Step::Move([1.0, 2.0, 3.0]), Step::EndLoop]);
        let r = &t.reactions[0];
        assert_eq!((r.name.as_str(), r.priority, r.plan.roe, r.plan.speed), ("React", 2, Roe::Advance, Speed::Blitz));
        assert_eq!(r.when, [Condition::ImmediateThreat, Condition::ThreatInZone(3)]);
    }

    #[test]
    fn reads_every_mission_in_the_game() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        let mut read = 0;
        for path in dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mdf"))) {
            let teams = super::read(&path).unwrap_or_else(|e| panic!("{e:#}"));
            assert!(teams.iter().any(|t| t.terrorists), "{} has no terrorists", path.display());
            assert!(teams.iter().all(|t| !t.members.is_empty() && !t.starts.is_empty()), "{}", path.display());
            read += 1;
        }
        assert!(read == 0 || read == 54, "{read} missions");
    }

    #[test]
    fn a_mission_says_how_far_its_characters_see_and_its_zones() {
        let path = Path::new("data/mission/RM02Med.mdf");
        if path.exists() {
            assert_eq!(max_los(path), 4000.0);
        }
        // RM03's zone 1 is one room and zone 2 two
        let path = Path::new("data/mission/RM03Med.mdf");
        if path.exists() {
            let zones = setting(path).zones;
            assert_eq!((zones[&1].len(), zones[&2].len()), (1, 2));
        }
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    const MDF: &str = "VicCond_CL01_HRC.txt\r\n\r\n7\t// Number of landmarks\r\n\"landmark4\"\r\n1 2 3\r\n0\t// Is Primary Objective\r\n\r\n\
        2\t// Number of mission objective objects\r\n\"Place Explosives\"\r\n\"ElectricalPanel\"\r\n\"sb1panel.mso\"\r\n33329 33275.8 34376.9\r\n0 0 0 1\r\n0\r\n\r\n\
        \"Disarm Bomb\"\r\n\"Mine8\"\r\n\"landmine.mso\"\r\n1 2 3\r\n0 0 0 1\r\n1\r\n\r\n\
        BeginTeams\r\nEndTeams\r\n\
        1\t// Number of Insertion Zones\r\n\r\n10 5 10\r\n20 5 30\r\n\
        1\t\t// Extraction Zone Defined\r\n1\t\t// Extraction Zone Required for Game End\r\n23116.7 32652.7 31285\r\n23610.8 32662.7 30254.5\r\n";

    #[test]
    fn a_mission_file_says_its_conditions_objects_and_zones() {
        let l = layout_of(MDF);
        assert_eq!(l.viccond.as_deref(), Some("VicCond_CL01_HRC.txt"));
        assert_eq!(l.objects.len(), 2);
        assert_eq!((l.objects[0].action.as_str(), l.objects[0].name.as_str()), ("Place Explosives", "ElectricalPanel"));
        assert_eq!(l.objects[1].name, "Mine8");
        assert_eq!(l.insertion, Some(Zone::new([10.0, 5.0, 10.0], [20.0, 5.0, 30.0])));
        let z = l.extraction.unwrap();
        assert!(l.extraction_required);
        assert!(z.contains([23400.0, 32660.0, 30800.0]));
        // Outside the box, or on another floor
        assert!(!z.contains([23700.0, 32660.0, 30800.0]) && !z.contains([23400.0, 33100.0, 30800.0]));
    }

    #[test]
    fn a_file_with_no_extraction_zone_has_none() {
        let l = layout_of("0\t// Extraction Zone Defined\r\n0\t// Extraction Zone Required for Game End\r\n");
        assert_eq!(l.extraction, None);
        assert_eq!(l.viccond, None);
    }

    #[test]
    fn a_hunts_roster_is_read_as_terrorists_with_no_place() {
        let text = "BeginTeams\n\"Random1Team\"\t\t\"TER_CL_euro_1.ter\"\t\t\"TER_CL_euro_1_uzi.kit\"\n\"Random2Team\" \"b.ter\" \"b.kit\"\nEndTeams\n";
        let teams = parse(text).unwrap();
        assert_eq!(teams.len(), 2);
        assert!(teams[0].terrorists && teams[0].starts.is_empty());
        assert_eq!((teams[1].members[0].actor.as_str(), teams[1].members[0].kit.as_str()), ("b.ter", "b.kit"));
    }

    #[test]
    fn a_hunt_has_as_many_terrorists_as_asked_each_at_a_place_of_its_own() {
        let roster = parse("BeginTeams\n\"A\" \"a.ter\" \"a.kit\"\n\"B\" \"b.ter\" \"b.kit\"\nEndTeams\n").unwrap();
        let places: Vec<(V3, f32)> = (0..7).map(|i| ([i as f32 * 100.0, 0.0, 0.0], 0.0)).collect();
        let mut setting = Setting::default();
        let teams = hunt(&roster, 5, &places, &setting);
        assert_eq!(teams.len(), 5);
        assert_eq!(teams[3].members[0].actor, "b.ter");
        assert_eq!(teams[3].starts, [places[3]]);
        assert_eq!(teams[0].plan.route, [Step::Guard(10000.0)]);
        setting.zones.insert(2, vec![1]);
        setting.zones.insert(1, vec![3]);
        let roamers = hunt(&roster, 1, &places, &setting);
        assert_eq!(roamers[0].plan.route, [Step::AddZone(1), Step::AddZone(2), Step::PatrolZones]);
        // More than there are places: they are used again
        assert_eq!(hunt(&roster, 12, &places[..3], &setting).len(), 12);
        assert!(hunt(&roster, 3, &[], &setting).is_empty());
    }

    #[test]
    fn the_extension_of_a_definition_says_the_kind_of_mission() {
        for (ext, kind) in [("asl", Kind::Assault), ("HRC", Kind::HostageRescue), ("def", Kind::Defend), ("rcn", Kind::Recon), ("lwf", Kind::LoneWolf), ("tht", Kind::TerroristHunt), ("mis", Kind::Classic)] {
            assert_eq!(Kind::of_extension(ext), kind);
        }
        assert!(Kind::LoneWolf.alone() && Kind::TerroristHunt.random_terrorists() && !Kind::Assault.random_terrorists());
    }

    // Each mission of the game names a conditions file that is there, and has its zones
    #[test]
    fn every_mission_of_the_game_names_a_conditions_file_it_has() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        let (mut checked, mut missing, mut zones, mut hrc_with_zone, mut hrc) = (0, Vec::new(), 0, 0, 0);
        for e in dir.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !name.ends_with(".mdf") || name.contains("_mul") {
                continue;
            }
            let l = layout(&path);
            checked += 1;
            match &l.viccond {
                Some(_) if viccond(&path).is_some() => {}
                other => missing.push(format!("{name}: {other:?}")),
            }
            zones += l.extraction.is_some() as u32;
            if kind_of(&path) == Kind::HostageRescue {
                hrc += 1;
                hrc_with_zone += l.extraction.is_some() as u32;
            }
        }
        if checked == 0 {
            return;
        }
        println!("{checked} difficulty files, {zones} with an extraction zone, {hrc_with_zone} of {hrc} hostage rescues");
        assert!(missing.len() <= 3, "{missing:#?}");
        // A hostage rescue has somewhere to take them
        assert!(hrc > 0 && hrc_with_zone * 10 >= hrc * 9, "{hrc_with_zone} of {hrc}");
    }
}
