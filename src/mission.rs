//! The teams a mission puts in a level, from its difficulty file (`data/mission/RM01Med.mdf` and
//! the like): who is in each, and where it starts. Each team has one or more characters, the
//! places it can start (one is picked), and its plans, which are kept as they are written.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use crate::level::Level;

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
    /// The way when a `PlanTrack` runs as the original runs it (`Sim::track_loops`), when the plan
    /// has one: the track is a loop of its steps in file order and then reversed, in which a move
    /// and a guard put themselves at the end again. None when the plan has no track, or one the
    /// rule does not cover (a loop or a track inside it)
    pub track_route: Option<Vec<Step>>,
    /// The ROE words as the original reads them (`Sim::heard_reaction`): the mode word's number in
    /// `MODE_WORDS`, and the speed word, each none when the plan names none
    pub mode: Option<u8>,
    pub pace: Option<crate::sim::original_ai::Pace>,
    /// The way as recordings before version 89 had it, for a plan holding another plan (an `EscortHostage` walk): the
    /// plan then ended at the walk's end and the walk's steps were its own. None when the plan holds none.
    pub before_89: Option<Box<(Vec<Step>, Option<Vec<Step>>)>>,
}

/// The original's ROE mode words, each at its number: 0 to 3 the operatives' modes, 4 to 7 the
/// terrorists', 8 and 9 the hostages'
pub const MODE_WORDS: [&str; 10] = ["engage", "silentengage", "recon", "escort", "investigate", "defend", "advance", "terroristescort", "hostage", "hostagecaptive"];

/// A terrorist team's ROE before any plan names one: Investigate (mode 4), at Normal
pub const TERRORIST_ROE: (u8, crate::sim::original_ai::Pace) = (4, crate::sim::original_ai::Pace::Normal);

/// The ROE a team has once `plan` is its plan, from the ROE it had (`now`): the plan's mode word
/// only when it is of the same class as the mode it had (0-3, 4-7, 8-9), else the mode it had; the
/// plan's speed word, else the speed it had
pub fn roe_after(now: (u8, crate::sim::original_ai::Pace), plan: &Plan) -> (u8, crate::sim::original_ai::Pace) {
    let class = |m: u8| match m {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    let mode = plan.mode.filter(|&m| class(m) == class(now.0)).unwrap_or(now.0);
    (mode, plan.pace.unwrap_or(now.1))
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
    /// Say a line (`PlaySound`): its number in `original_ai::PLAY_SOUNDS`, none for a word the table
    /// lacks. A step the recordings before version 88 leave out.
    Say(Option<usize>),
    /// Go for a named character and stay on them (`TargetActor`)
    Target(String),
    /// The whole team dies, of the wound at this number in `original_ai::KILL_SELF_WOUNDS` (`KillSelf`)
    KillTeam(u8),
    /// Play an animation once and wait for it to end (`PlayAnimation`): the input action it presses,
    /// none for a word the table lacks
    Animate(Option<u8>),
    /// Radio the other teams' leaders now and then (`RadioCheckIn`): the mission seconds one of which is its first
    /// call (drawn when the step starts), and the seconds between rounds. A step the recordings before version 89 leave out.
    CheckIn { times: Vec<f32>, interval: f32 },
    /// Go to a named hostage, take them along on a walk, and let them go at its end (`EscortHostage`)
    Escort { hostage: String, walk: Vec<Step> },
    /// The team's carrier of a breaching charge puts it on the doorway nearest the point (`SetBreachingCharge`)
    Charge(V3),
    /// Set off the charges it put down (`DetonateBreachingCharge`)
    Detonate,
    /// Give up (`Surrender`)
    Surrender,
    /// Wake every inactive team of this name (`ActivateTeam`); takes no time
    Activate(String),
}

/// The way a plan's steps take a team: where it goes, round again or once, and where it stops.
/// A track (`PlanTrack`) is a way taken once; the steps with nothing to walk or do yet (`RadioCheckIn`
/// and the like) are left out.
fn route(steps: &[String]) -> Vec<Step> {
    steps::parse(steps).into_iter().flat_map(route_of).collect()
}

/// The route steps a parsed plan step gives the terrorist: none for the ones the route leaves out
fn route_of(step: steps::Step) -> Vec<Step> {
    use steps::Step as S;
    match step {
        S::MoveTo { at, .. } => vec![Step::Move(at)],
        S::PatrolPath(points) => points.into_iter().map(Step::Move).collect(),
        S::PlanLoop => vec![Step::Loop],
        S::EndLoop => vec![Step::EndLoop],
        S::ChangeSpeed(v) => vec![Step::Speed(v)],
        S::GuardSpot { seconds, .. } => vec![Step::Guard(seconds)],
        S::AddZone(z) => vec![Step::AddZone(z)],
        S::ClearZones => vec![Step::ClearZones],
        S::PatrolZones => vec![Step::PatrolZones],
        S::Cover { watch, at } => vec![Step::Cover { watch, at }],
        S::SearchAndDestroy(name) => vec![Step::Hunt(name)],
        S::EngageHostages(on) => vec![Step::EngageHostages(on)],
        S::Defend { at } => vec![Step::Defend(at)],
        S::Snipe { target, at } => vec![Step::Snipe { watch: target, at }],
        S::GrenadeLocation { grenade, target, from } => vec![Step::Throw { grenade, target, from: Some(from) }],
        S::GrenadeRoom { grenade, at } => vec![Step::Throw { grenade, target: at, from: None }],
        S::ManipulateObject(name) => vec![Step::Manipulate(name)],
        S::UseRadio => vec![Step::UseRadio],
        S::PlaySound(word) => vec![Step::Say(crate::sim::original_ai::PLAY_SOUNDS.iter().position(|(name, _)| *name == word))],
        S::TargetActor(name) => vec![Step::Target(name)],
        S::KillSelf(word) => vec![Step::KillTeam(crate::sim::original_ai::kill_self_wound(&word))],
        S::PlayAnimation(word) => vec![Step::Animate(crate::sim::original_ai::play_animation(&word))],
        S::RadioCheckIn { times, interval } => vec![Step::CheckIn { times, interval }],
        S::EscortHostage { name, walk } => vec![Step::Escort { hostage: name, walk: walk.into_iter().flat_map(route_of).collect() }],
        S::SetBreachingCharge(at) => vec![Step::Charge(at)],
        S::DetonateBreachingCharge => vec![Step::Detonate],
        S::Surrender => vec![Step::Surrender],
        S::ActivateTeam(name) => vec![Step::Activate(name)],
        _ => Vec::new(),
    }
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
    /// Whether that radio is a cell phone, which it holds as one (else an earpiece)
    pub phone: bool,
    /// Whether the mission marks this character as a primary objective
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Team {
    pub name: String,
    /// Terrorists, or hostages
    pub terrorists: bool,
    /// Whether the team's location is known at planning time ("Is Location Known?")
    pub location_known: bool,
    /// Whether the team shows an icon on the planning map ("Is Icon Shown?")
    pub icon_shown: bool,
    /// Whether the team is in play from the start ("Starts Active"); else a plan step `ActivateTeam` wakes it
    pub active: bool,
    /// Group on the planning map: true when the first member's character type is Terrorist, else Hostage
    pub first_member_terrorist: bool,
    pub members: Vec<Member>,
    /// Where the team can start, and which way it faces there, in 256ths of a turn
    pub starts: Vec<(V3, f32)>,
    /// Its plan, and the plans it turns to when they are set off
    pub plan: Plan,
    pub reactions: Vec<Reaction>,
    /// Whether its start is a point of the level's walking graph (a hunt's terrorist, see
    /// `start_hunt`), whose own height is the floor it stands on, rather than a place a mission file
    /// names
    pub at_node: bool,
    /// The fire team a hunt's terrorist started in (`sim::hunt_spawn`); none otherwise
    pub fire_team: Option<usize>,
    /// For such a team, whether its man started in plain sight and how far from the zones (`hunt_spawn::Spawn`)
    pub start_sight: Option<(bool, f32)>,
}

/// A plan's lines between `BeginPlan` and `EndPlan`
fn plan(lines: &[String]) -> Plan {
    let mut plan = Plan::default();
    // A plan inside it (an `EscortHostage` walk) ends the ROE the plan reads: what follows is not read for it
    let nested = lines.iter().any(|l| l == "BeginPlan");
    let cut = if nested { lines.iter().position(|l| l == "EndPlan").unwrap_or(lines.len()) } else { lines.len() };
    for (at, line) in lines.iter().enumerate() {
        if at >= cut {
            plan.steps.push(line.clone());
            continue;
        }
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some("ROE"), Some(word)) => {
                // As the original reads it: a mode by its number, or a speed (Cautious is one)
                use crate::sim::original_ai::Pace;
                let lower = word.to_ascii_lowercase();
                if let Some(m) = MODE_WORDS.iter().position(|w| *w == lower) {
                    plan.mode = Some(m as u8);
                }
                match lower.as_str() {
                    "cautious" => plan.pace = Some(Pace::Cautious),
                    "normal" => plan.pace = Some(Pace::Normal),
                    "blitz" => plan.pace = Some(Pace::Blitz),
                    _ => {}
                }
                // As ours always has (the old rules)
                match lower.as_str() {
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
                }
            }
            _ => plan.steps.push(line.clone()),
        }
    }
    plan.route = route(&plan.steps);
    plan.track_route = track_route(&plan.steps);
    if nested {
        // The walk's lines in the plan's own way, and nothing after them
        let flat: Vec<String> = lines[..cut].iter().filter(|l| *l != "BeginPlan" && !l.starts_with("EscortHostage") && !is_roe_line(l)).cloned().collect();
        plan.before_89 = Some(Box::new((route(&flat), track_route(&flat))));
    }
    plan
}

fn is_roe_line(line: &str) -> bool {
    steps::is_roe(line)
}

/// The way of a plan whose `PlanTrack` runs as the original's: a copy of the track's steps in file
/// order and one in reverse make a `PlanLoop`, in which a move puts a copy of itself at the end of
/// the loop unless the end is a move to the same place (each axis within 0.0001), and a guard puts
/// one there always; any other step runs once. The way is what that does, step by step, up to the
/// round that comes again and again (`Step::Loop` .. `Step::EndLoop`); what follows the track is
/// never reached. None when the plan has no track, or the track holds a loop or a track, or is
/// itself in a loop.
fn track_route(lines: &[String]) -> Option<Vec<Step>> {
    use steps::Step as S;
    let parsed = steps::parse(lines);
    let start = parsed.iter().position(|s| *s == S::PlanTrack)?;
    let mut out: Vec<Step> = Vec::new();
    let mut open = 0usize;
    for step in &parsed[..start] {
        match step {
            S::PlanLoop => open += 1,
            S::EndLoop => open = open.saturating_sub(1),
            S::PlanTrack | S::EndTrack => return None,
            _ => {}
        }
        out.extend(route_of(step.clone()));
    }
    if open > 0 {
        return None;
    }
    let mut body: Vec<Step> = Vec::new();
    for step in &parsed[start + 1..] {
        match step {
            S::EndTrack => break,
            S::PlanLoop | S::EndLoop | S::PlanTrack => return None,
            _ => body.extend(route_of(step.clone())),
        }
    }
    let mut queue: Vec<Step> = body.iter().cloned().chain(body.iter().rev().cloned()).collect();
    let mut walked: Vec<Step> = Vec::new();
    // The queue after each step, to find the round that repeats: it only ever keeps its length or
    // loses a step, so it comes back to a state within its length squared
    let mut states: Vec<Vec<Step>> = vec![queue.clone()];
    let rounds = queue.len() * queue.len() + queue.len();
    for _ in 0..=rounds {
        if queue.is_empty() {
            out.extend(walked);
            return Some(out);
        }
        let head = queue.remove(0);
        let again = match (&head, queue.last()) {
            (Step::Move(at), Some(Step::Move(end))) => !at.iter().zip(end).all(|(a, b)| (a - b).abs() < TRACK_SAME_POINT),
            (Step::Move(_) | Step::Guard(_), _) => true,
            _ => false,
        };
        if again {
            queue.push(head.clone());
        }
        walked.push(head);
        if let Some(at) = states.iter().position(|s| *s == queue) {
            // The steps from the state's first time to here are the round
            out.extend(walked[..at].iter().cloned());
            out.push(Step::Loop);
            out.extend(walked[at..].iter().cloned());
            out.push(Step::EndLoop);
            return Some(out);
        }
        states.push(queue.clone());
    }
    None
}

/// How near two points of a loop are to be the same, on each axis, for a move not to put itself at
/// the end again
const TRACK_SAME_POINT: f32 = 0.0001;

/// Whether the terrorists' route keeps a plan step the parser understood (`route` drops the rest)
pub fn step_is_kept(step: &steps::Step) -> bool {
    !route_of(step.clone()).is_empty()
}

/// Whether `plan` does something with the word after `ROE`
pub fn roe_word_known(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    MODE_WORDS.contains(&lower.as_str()) || ["cautious", "normal", "blitz"].contains(&lower.as_str())
}

/// The condition a `Trigger` line's words name, if it names one
pub fn condition_of(rest: &str) -> Option<Condition> {
    let mut w = rest.split_whitespace();
    match w.next().unwrap_or("") {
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
    }
}

/// A team's plan and its trigger plans, from the lines after its starting places
fn orders(lines: &[String]) -> Result<(Plan, Vec<Reaction>)> {
    let mut base = Plan::default();
    let mut reactions = Vec::new();
    let mut i = 0;
    let between = |i: &mut usize, end: &str| -> Result<Vec<String>> {
        let from = *i;
        // A plan inside the plan (an `EscortHostage` walk) has its own end
        let mut inner = 0;
        loop {
            let line = lines.get(*i).context("a plan ends early")?;
            if line == end && inner == 0 {
                break;
            }
            match line.as_str() {
                "BeginPlan" => inner += 1,
                "EndPlan" => inner -= 1,
                _ => {}
            }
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
                            let condition = condition_of(rest);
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
    /// The difficulty it is played at, which weakens or hardens its terrorists
    /// (`gfcm::terrorist_skill`): Medium unless the game says
    pub difficulty: Difficulty,
    /// Whether its terrorists' skills follow the difficulty (`recording::Rules::difficulty_skills`);
    /// off by default, so a game that does not ask has them as their files say
    pub scaled_skills: bool,
    /// Whether its terrorists speak Russian (its "Terrorists speak Russian?" line), which picks
    /// their voice (`voice::TerroristVoice`)
    pub russian: bool,
    /// Whether a hunt's terrorists stand at the height of the walking-graph point they start on
    /// (`recording::Rules::node_height_starts`); off by default, so they are put on the highest
    /// floor within a step above it, as before version 46
    pub node_height_starts: bool,
    /// Whether a hunt's terrorists run the rules of engagement drawn for their teams
    /// (`recording::Rules::hunt_roe`); off by default, so that they all run Investigate, as before
    /// version 96
    pub hunt_roe: bool,
    /// Whether a team's men start in file behind its start place (`recording::Rules::file_starts`); off by default,
    /// so that they stand side by side, as before version 125
    pub file_starts: bool,
}

impl Default for Setting {
    fn default() -> Setting {
        Setting { sight: 4000.0, zones: Default::default(), objects: Default::default(), difficulty: Difficulty::Medium, scaled_skills: false, russian: false, node_height_starts: false, hunt_roe: false, file_starts: false }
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
/// The actor skill named by an `.mso` file's `Skill required` line
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsoSkill {
    Demolitions,
    Electronics,
}

/// The `Minimum Time` of an `.mso` file, in seconds
pub fn mso_seconds(text: &str) -> Option<f32> {
    text.lines().find(|l| l.contains("// Minimum Time")).and_then(|l| l.split("//").next()?.trim().parse().ok())
}

/// The `Skill required` of an `.mso` file ("demolitions" or "electronics")
pub fn mso_skill(text: &str) -> Option<MsoSkill> {
    let raw = text.lines()
        .find(|l| l.to_ascii_lowercase().contains("// skill required"))
        .and_then(|l| l.split("//").next())?
        .trim().trim_matches('"');
    match raw.to_ascii_lowercase().as_str() {
        "demolitions" => Some(MsoSkill::Demolitions),
        "electronics" => Some(MsoSkill::Electronics),
        _ => None,
    }
}

/// The `Objective completed sound` of an `.mso` file (None when empty or "none.wav")
pub fn mso_done_sound(text: &str) -> Option<String> {
    let raw = text.lines()
        .find(|l| l.to_ascii_lowercase().contains("// objective completed sound"))
        .and_then(|l| l.split("//").next())?
        .trim().trim_matches('"');
    (!raw.is_empty() && !raw.eq_ignore_ascii_case("none.wav") && !raw.eq_ignore_ascii_case("none")).then(|| raw.to_string())
}

/// What a mission's text says of each room in `RoomFlags` (a line a room and its flags), by room number
pub fn room_flags_in(text: &str) -> std::collections::HashMap<u32, u32> {
    let mut lines = text.lines().map(str::trim).skip_while(|l| *l != "RoomFlags").skip(1);
    let mut out = std::collections::HashMap::new();
    for line in lines.by_ref().take_while(|l| *l != "End") {
        let v: Vec<u32> = line.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        if let [room, flags] = v[..] {
            out.insert(room, flags);
        }
    }
    out
}

/// The `RoomFlags` bit that makes a room count as flagged for what a sound in it does to the
/// reverb heard in another room, and for the occlusion of a sound between two flagged rooms
pub const SOUND_ROOM_FLAG: u32 = 2;

/// The rooms a mission's text flags `RoomFlags` with bit value 4 (a line a room and its flags):
/// what a heartbeat sensor does not sense in
pub fn quiet_rooms_in(text: &str) -> Vec<u32> {
    let mut lines = text.lines().map(str::trim).skip_while(|l| *l != "RoomFlags").skip(1);
    let mut out = Vec::new();
    for line in lines.by_ref().take_while(|l| *l != "End") {
        let v: Vec<u32> = line.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        if let [room, flags] = v[..] {
            if flags & 4 != 0 {
                out.push(room);
            }
        }
    }
    out
}

/// Whether a mission file says the mission is under surveillance (`Is under surveillance?`): the maps then mark
/// every terrorist and hostage from the start
pub fn surveillance_of(text: &str) -> bool {
    text.lines().find(|l| l.contains("Is under surveillance?")).and_then(|l| l.split("//").next()?.trim().parse::<i32>().ok()).is_some_and(|v| v != 0)
}

/// The same of the mission file at `path`
pub fn surveillance(path: &Path) -> bool {
    crate::gamedata::read(path).is_ok_and(|b| surveillance_of(&String::from_utf8_lossy(&b)))
}

/// The `RoomFlags` bit of a room whose breath shows
pub const COLD_ROOM_FLAG: u32 = 8;

/// The rooms of a difficulty file's mission whose breath shows
pub fn cold_rooms(difficulty_file: &Path) -> Vec<u32> {
    room_flags(difficulty_file).into_iter().filter(|&(_, f)| f & COLD_ROOM_FLAG != 0).map(|(room, _)| room).collect()
}

/// The text of the mission being played: the one `name` names, else the one found for the map
pub fn text_of(map_path: &Path, name: Option<&str>, difficulty: Difficulty) -> String {
    let file = match name {
        Some(name) => named(name, difficulty),
        None => find(map_path, difficulty),
    };
    file.and_then(|f| definition(&f))
        .and_then(|p| crate::gamedata::read(p).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// The text a plate's file holds, in the language in use: none where the file is not found
pub fn text_of_plate(file: &str) -> Option<String> {
    // A name of a file in the folder, nothing that leads out of it
    if file.is_empty() || file.contains(['/', '\\']) || file.contains("..") {
        return None;
    }
    let data = crate::datapath::DataPath::current();
    let path = crate::langpath::find_with(&format!("text/mission/english/{file}"), |r| data.find(r))?;
    // The files are of one byte a character
    let text: String = std::fs::read(path).ok()?.iter().map(|&c| c as char).collect();
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

/// The `RoomFlags` of the mission beside a difficulty file, by room number
pub fn room_flags(difficulty_file: &Path) -> std::collections::HashMap<u32, u32> {
    definition(difficulty_file).and_then(|p| std::fs::read(p).ok()).map_or_else(Default::default, |b| room_flags_in(&String::from_utf8_lossy(&b)))
}

/// The rooms the mission beside a difficulty file hides from a heartbeat sensor
pub fn quiet_rooms(difficulty_file: &Path) -> Vec<u32> {
    definition(difficulty_file).and_then(|p| std::fs::read(p).ok()).map_or_else(Vec::new, |b| quiet_rooms_in(&String::from_utf8_lossy(&b)))
}

/// Whether a mission file's "Terrorists speak Russian?" line says they do (not 0)
fn russian_in(text: &str) -> bool {
    text.lines().find(|l| l.to_ascii_lowercase().contains("// terrorists speak russian"))
        .and_then(|l| l.split("//").next()?.trim().parse::<i32>().ok()).is_some_and(|v| v != 0)
}

/// The mission file beside a difficulty file (`RM01Med.mdf` has `RM01.mis`), as `Setting`
pub fn setting(difficulty_file: &Path) -> Setting {
    let text = definition(difficulty_file).and_then(|p| std::fs::read(p).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    let mut setting = Setting::default();
    if let Some(v) = text.lines().find(|l| l.to_ascii_lowercase().contains("// max los distance")).and_then(|l| l.split("//").next()?.trim().parse().ok()) {
        setting.sight = v;
    }
    setting.russian = russian_in(&text);
    let mut lines = text.lines().map(str::trim).skip_while(|l| *l != "ZoneRooms").skip(1);
    for line in lines.by_ref().take_while(|l| *l != "End") {
        let v: Vec<u32> = line.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        if let [room, zone] = v[..] {
            setting.zones.entry(zone).or_default().push(room);
        }
    }
    // The objects its teams work are listed in the teams file, their working times in `actor`
    if let Ok(bytes) = std::fs::read(source_of(difficulty_file)) {
        setting.objects = objects(&String::from_utf8_lossy(&bytes), |file| {
            let path = beside(difficulty_file, "actor", file)?;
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
        return Some(source_of(difficulty_file));
    }
    let stem = difficulty_file.file_stem()?.to_string_lossy().into_owned();
    let lower = stem.to_lowercase();
    // A file with no difficulty in its name (`BT08_THT.mdf`) is one name throughout
    let cut = ["easy", "med", "hard"].iter().find_map(|d| lower.strip_suffix(d)).map_or(stem.len(), str::len);
    let name = &stem[..cut];
    let dir = difficulty_file.parent().unwrap_or(Path::new("."));
    // The name as it is, with each extension, then Take Down's "tm01_mis" as "tm01.mis"
    let plain = name.to_lowercase().strip_suffix("_mis").map(|s| name[..s.len()].to_string());
    [name].into_iter().chain(plain.as_deref())
        .flat_map(|n| ["mis", "hrc", "asl", "def", "rcn", "lwf", "tht"].map(|e| (n, e)))
        .find_map(|(n, e)| beside(difficulty_file, dir.file_name().and_then(|f| f.to_str()).unwrap_or("mission"), &format!("{n}.{e}")))
}

/// The folders the game searches for files laid out like data/, the first first, that belong to the
/// install the file is in (none when it is in no install)
fn layer_dirs(file: &Path) -> Vec<PathBuf> {
    let Some(root) = install_root(file) else { return Vec::new() };
    crate::gamedata::search_path().into_iter().filter(|d| d.starts_with(&root)).collect()
}

/// A file in the folder `folder` of the layers the game searches (a mod over data), looked for as
/// the game looks for any data file, so a mod that ships only a difficulty file still gets the
/// files below it; else in the folder of that name beside the file's own folder
pub(crate) fn beside(file: &Path, folder: &str, name: &str) -> Option<PathBuf> {
    beside_in(&layer_dirs(file), file, folder, name)
}

fn beside_in(layers: &[PathBuf], file: &Path, folder: &str, name: &str) -> Option<PathBuf> {
    let layered = (!layers.is_empty()).then(|| crate::gamedata::resolve_from(layers, &Path::new("data").join(folder).join(name))).flatten();
    layered.or_else(|| {
        let dir = file.parent().unwrap_or(Path::new("."));
        let own = if dir.file_name().is_some_and(|f| f.eq_ignore_ascii_case(folder)) { dir.to_path_buf() } else { dir.join("..").join(folder) };
        crate::util::find_named(&own, name)
    })
}

/// The plan the mission's definition file names as its default (`cl01_hrc.pln`, which is
/// `data/plan/CL01_Hrc.pln` in any case): looked for as the game looks for any data file, in every
/// place its search path holds (a Black Ops mission names a plan the Rainbow Six pack holds), else
/// in the folder beside the mission folder
pub fn default_plan(difficulty_file: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(definition(difficulty_file)?).ok()?;
    let name = default_plan_name(&String::from_utf8_lossy(&bytes))?.to_string();
    beside(difficulty_file, "plan", &name)
}

/// The install a file in a data folder belongs to: the folder holding `data/`, or `mods/` for a
/// file in a mod (`<install>/mods/NAME/mission/x.mis`)
fn install_root(file: &Path) -> Option<PathBuf> {
    let layer = file.parent()?.parent()?;
    let above = layer.parent()?;
    let named = |p: &Path, n: &str| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(n));
    if named(layer, "data") {
        Some(above.to_path_buf())
    } else if named(above, "mods") {
        above.parent().map(Path::to_path_buf)
    } else {
        None
    }
}

/// The plan file a mission definition's text names as its default, as written: the line marked
/// `// Default Plan` (`"TM09_mis.pln" // Default Plan`; some hunt and lone-wolf files write
/// `// Default plan file name`). None when it names none: a multiplayer one's "" or "NONE".
pub fn default_plan_name(definition: &str) -> Option<&str> {
    let named = definition.lines().find(|l| l.to_ascii_lowercase().contains("// default plan"))?;
    // Some files write the name without quotes
    let text = named.split("//").next().unwrap_or("").trim();
    let name = match text.split_once('"') {
        Some((_, quoted)) => quoted.split('"').next(),
        None => text.split_whitespace().next(),
    };
    name.filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case("none"))
}

/// Where the player's team starts the mission on the level at `map_path`, from the plan its
/// definition names, and the plan's teams, started by `rule`: None when the level has no mission,
/// no plan, or a plan with no start for the player
pub fn insertion(map_path: &Path, difficulty: Difficulty, rule: crate::plan::StartRule) -> Option<crate::plan::Start> {
    insertion_of(&find(map_path, difficulty)?, rule)
}

/// The same for a mission's teams file (a difficulty file, or a definition with its own teams)
pub fn insertion_of(teams_file: &Path, rule: crate::plan::StartRule) -> Option<crate::plan::Start> {
    insertion_from(&default_plan(teams_file)?, rule)
}

/// The same from a plan file given (the milestone plan the planning pages wrote)
pub fn insertion_from(path: &Path, rule: crate::plan::StartRule) -> Option<crate::plan::Start> {
    match crate::plan::read(path) {
        Ok(plan) => plan.start(rule),
        Err(e) => {
            eprintln!("{e:#}");
            None
        }
    }
}

/// What the name of an added hunt adds to the Lone Wolf mission's (the launcher setting
/// `hunt_extra_maps`): "x_lwf" gives the hunt "x_lwf_tht", so that its results and records are kept
/// apart and it is read as a hunt by its name
pub const EXTRA_HUNT: &str = "_tht";

/// The Lone Wolf mission an added hunt `file` is set up from. Such a hunt is a name only,
/// `x_lwf_tht.tht` beside `x_lwf.lwf`, with no file of its own: its map, insertion zones and
/// terrorists are read from the `.lwf`. None for a file that is there, or any other name
pub fn extra_hunt_source(file: &Path) -> Option<PathBuf> {
    if !file.extension()?.eq_ignore_ascii_case("tht") || crate::gamedata::resolve(file).is_some() {
        return None;
    }
    let stem = file.file_stem()?.to_str()?;
    crate::util::find_file(file.parent()?, lone_wolf_of(stem)?, "lwf")
}

/// "x_lwf" of the name "x_lwf_tht"
fn lone_wolf_of(name: &str) -> Option<&str> {
    let cut = name.len().checked_sub(EXTRA_HUNT.len())?;
    let (lone, end) = (name.get(..cut)?, name.get(cut..)?);
    (end.eq_ignore_ascii_case(EXTRA_HUNT) && lone.to_ascii_lowercase().ends_with("_lwf")).then_some(lone)
}

/// The file that holds a mission file's text: itself, or for an added hunt its Lone Wolf mission
fn source_of(file: &Path) -> PathBuf {
    extra_hunt_source(file).unwrap_or_else(|| file.to_path_buf())
}

/// The file a mission's terrorists and hostages come from, by the mission's name: its difficulty
/// file at `difficulty` ("cl01_hrc" is cl01_hrcMed.mdf, Take Down's "tm01" tm01_misMed.mdf), or
/// else its definition when that holds its own teams, as a training scenario's does
pub fn named(name: &str, difficulty: Difficulty) -> Option<PathBuf> {
    named_over(&mission_dirs(&crate::gamedata::search_path()), name, difficulty)
        .or_else(|| named_in(Path::new("data/mission"), name, difficulty))
}

/// The mission folder of each of `roots` that has one
pub fn mission_dirs(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots.iter().filter_map(|r| crate::util::find_path(r, "mission")).collect()
}

/// `named_in` over mission folders, the first one over the others: a plain name is a campaign mission of any of
/// them before a one-shot of any
pub fn named_over(dirs: &[PathBuf], name: &str, difficulty: Difficulty) -> Option<PathBuf> {
    let plain = typed_name(name).is_none();
    let campaign = || dirs.iter().filter_map(|dir| named_in(dir, name, difficulty))
        .find(|f| !f.extension().is_some_and(|e| ONE_SHOT.iter().any(|t| e.eq_ignore_ascii_case(t))));
    plain.then(campaign).flatten().or_else(|| dirs.iter().find_map(|dir| named_in(dir, name, difficulty)))
}

/// The name a mission file called `file` (with or without folders) goes by among the mission folders `dirs`: its
/// base name, or with its type where one of them has a file of an earlier type with the same base name, which the
/// plain name finds first
pub fn name_in(dirs: &[PathBuf], file: &str) -> String {
    let base = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let Some((stem, ext)) = base.rsplit_once('.') else { return base.to_string() };
    let shadowed = ONE_SHOT.iter().any(|t| ext.eq_ignore_ascii_case(t))
        && ["mis", "hrc", "asl", "def", "rcn", "lwf", "tht"].iter().take_while(|e| !e.eq_ignore_ascii_case(ext)).any(|e| dirs.iter().any(|d| crate::util::find_file(d, stem, e).is_some()));
    if shadowed { base.to_string() } else { stem.to_string() }
}

pub fn named_in(dir: &Path, name: &str, difficulty: Difficulty) -> Option<PathBuf> {
    let holds_teams = |p: &PathBuf| std::fs::read(p).is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| l.trim() == "BeginTeams"));
    // A name that carries its type is that file
    if let Some((stem, ext)) = typed_name(name) {
        return crate::util::find_file(dir, stem, ext).filter(holds_teams);
    }
    let mdf = [String::new(), "_mis".to_string()].into_iter()
        .find_map(|kind| crate::util::find_named(dir, &format!("{name}{kind}{}.mdf", difficulty.suffix())))
        // Black Ops' `BT08_THT.mdf` names no difficulty: it is the one for each
        .or_else(|| crate::util::find_named(dir, &format!("{name}.mdf")));
    mdf.or_else(|| {
        ["mis", "hrc", "asl", "def", "rcn", "lwf", "tht"].into_iter()
            .filter_map(|e| crate::util::find_file(dir, name, e))
            .find(holds_teams)
    })
    // An added hunt, set up from a Lone Wolf mission
    .or_else(|| {
        let lone = crate::util::find_file(dir, lone_wolf_of(name)?, "lwf").filter(holds_teams)?;
        Some(lone.with_file_name(format!("{}{EXTRA_HUNT}.tht", lone.file_stem()?.to_str()?)))
    })
}

/// The mission file types whose files share a campaign mission's base name (Rogue Spear's one-shot missions), so
/// that a mission of one keeps its type in its name: "rm01.tht" beside the campaign's "rm01"
const ONE_SHOT: [&str; 2] = ["lwf", "tht"];

/// The base name and type of a mission name that carries its type
pub fn typed_name(name: &str) -> Option<(&str, &str)> {
    name.rsplit_once('.').filter(|(_, ext)| ONE_SHOT.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// `name_in` of a mission file, over the game's mission folders and its own
pub fn name_for(file: &Path) -> String {
    let mut dirs = mission_dirs(&crate::gamedata::search_path());
    dirs.push(file.parent().unwrap_or(Path::new(".")).to_path_buf());
    name_in(&dirs, &file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

/// The random terrorists of the first hunt file, by name, that has any
pub fn borrowed_roster(missions: &[PathBuf]) -> Vec<Team> {
    let name = |p: &Path| p.file_name().map_or_else(String::new, |n| n.to_string_lossy().to_lowercase());
    let mut hunts: Vec<&PathBuf> = missions.iter().filter(|p| name(p).ends_with(".tht")).collect();
    hunts.sort_by_key(|p| name(p));
    hunts.into_iter().filter_map(|p| parse(&String::from_utf8_lossy(&crate::gamedata::read(p).ok()?)).ok())
        .map(|teams| teams.into_iter().filter(is_random).collect::<Vec<_>>())
        .find(|random| !random.is_empty()).unwrap_or_default()
}

/// The roster a later level's hunt borrows where the game reads this install's data; with no install, the folder's own
pub fn hunt_roster_of(install: Option<&Path>) -> Vec<Team> {
    let dirs = crate::gamedata::search_order(install.unwrap_or_else(|| Path::new(".")), crate::gamedata::Play::Menus);
    borrowed_roster(&crate::gamedata::list_from(&dirs, "data/mission"))
}

/// A team of a random terrorist a hunt places: one of its file's roster lines, with no place
fn is_random(team: &Team) -> bool {
    team.terrorists && team.starts.is_empty()
}

/// An insertion zone at the first of a level's spawn points, when the mission has none
fn zone_at_spawn(layout: &mut Layout, spawns: &[V3]) {
    if layout.insertions.is_empty() {
        layout.insertions.extend(spawns.first().map(|&p| Zone::new(p, p)));
        layout.insertion = layout.insertions.first().copied();
    }
}

/// The spawn points the multiplayer missions list for the level the mission at `file` is played on
fn spawns_of(file: &Path) -> Vec<V3> {
    // Every multiplayer mission's text, read once for all the levels
    static TEXTS: crate::gamedata::ByChanges<Vec<String>> = crate::gamedata::ByChanges::new();
    let Some(map) = map_of(file) else { return Vec::new() };
    let texts = TEXTS.get(|| {
        crate::gamedata::list("data/mission").into_iter()
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mis")))
            .filter_map(|p| Some(String::from_utf8_lossy(&crate::gamedata::read(p).ok()?).into_owned()))
            .collect()
    });
    crate::levels::spawn_points(texts.iter().map(String::as_str).filter(|t| crate::levels::mission_is_for(t, &map)))
}

/// Whether the level at `map` has places a hunt's terrorists can start at
pub fn has_hunt_places(map: &Path) -> bool {
    let graph = crate::map::read(map).and_then(|level| level.graph());
    graph.is_ok_and(|g| g.is_some_and(|g| crate::sim::rules::hunt_points(&g, &crate::sim::rules::StartRules::original()) > 0))
}

/// Whether an added hunt can be set up from the Lone Wolf mission `lone`: the team has an
/// insertion zone or a spawn point of the level to start at, and there are terrorists to place,
/// the mission's own random ones or (`borrow`) a hunt's
pub fn carries_hunt(lone: &Path, borrow: bool) -> bool {
    let Ok(teams) = read(lone) else { return false };
    (borrow || teams.iter().any(is_random)) && (!layout(lone).insertions.is_empty() || !spawns_of(lone).is_empty())
}

/// The level a mission's definition `text` names: its map file and the folder that is in
pub fn level_named(text: &str) -> Option<(&str, &str)> {
    let mut quoted = text.lines().filter(|l| l.trim_start().starts_with('"')).filter_map(|l| l.split('"').nth(1));
    Some((quoted.next()?, quoted.next()?))
}

/// The level a mission is played on: the map its definition names, in the folder it names
pub fn map_of(teams_file: &Path) -> Option<PathBuf> {
    map_of_in(Path::new("data/map"), teams_file)
}

fn map_of_in(maps: &Path, teams_file: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(definition(teams_file)?).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let (file, folder) = level_named(&text)?;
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
    let source = extra_hunt_source(path);
    let file = source.as_deref().unwrap_or(path);
    let bytes = crate::gamedata::read(file).with_context(|| format!("could not read {}", path.display()))?;
    let mut teams = parse(&String::from_utf8_lossy(&bytes)).with_context(|| format!("{}", path.display()))?;
    // An added hunt on a Lone Wolf mission that names no terrorist takes a hunt's: the game's, or
    // with none of those, one beside the mission
    if source.is_some() && !teams.iter().any(is_random) {
        let mut roster = borrowed_roster(&crate::gamedata::list("data/mission"));
        if roster.is_empty() {
            let beside = file.parent().and_then(|d| std::fs::read_dir(d).ok());
            roster = borrowed_roster(&beside.into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>());
        }
        teams.extend(roster);
    }
    Ok(teams)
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
            let member = Member { name: name.clone(), actor, kit, alertness: Alertness::Bored, stance: Stance::Stand, radio: false, phone: false, primary: false };
            teams.push(Team { name, terrorists: true, location_known: false, icon_shown: false, active: true, first_member_terrorist: true, members: vec![member], starts: Vec::new(), plan: Plan::default(), reactions: Vec::new(), at_node: false, fire_team: None, start_sight: None });
            continue;
        }
        let name = unquote(first);
        let terrorists = match next("the team's type")? {
            "Terrorist" => true,
            "Hostage" => false,
            other => bail!("team {name} is of no type the game has: {other}"),
        };
        // Starts active, whether its place is known, whether its icon is shown
        let active = next("whether it starts active")? != "0";
        let location_known = next("whether its place is known")? == "1";
        let icon_shown = next("whether its icon is shown")? == "1";
        let mut members = Vec::new();
        let mut first_member_terrorist = terrorists;
        loop {
            let line = next("a character or BeginTeamPlan")?;
            if line == "BeginTeamPlan" {
                break;
            }
            if members.is_empty() {
                first_member_terrorist = unquote(line).eq_ignore_ascii_case("Terrorist");
            }
            // The character's type comes first, then the rest of them
            let mut field = |what: &str| next(what).map(unquote);
            let name = field("the character's name")?;
            let actor = field("the actor file")?;
            let kit = field("the kit file")?;
            let primary = field("whether they are a primary objective")? == "1";
            let alertness = field("their alertness")?;
            let alertness = Alertness::parse(&alertness).unwrap_or_default();
            let radio = field("their radio")?;
            let phone = radio.eq_ignore_ascii_case("cellphone");
            let radio = !radio.eq_ignore_ascii_case("none");
            let stance = field("their stance")?;
            // The original stands a character whose stance it does not know
            let stance = Stance::parse(&stance).unwrap_or_default();
            members.push(Member { name, actor, kit, alertness, stance, radio, phone, primary });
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
        teams.push(Team { name, terrorists, active, location_known, icon_shown, first_member_terrorist, members, starts, plan, reactions, at_node: false, fire_team: None, start_sight: None });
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

/// The far clipping distance of the text of a mission file and the distance where its fog has taken half the
/// picture, each infinite where it has none
pub fn sight_limits_in(text: &str) -> (f32, f32) {
    let clip = text.lines().find(|l| l.contains("Far hardware clipping distance")).and_then(|l| l.split("//").next()?.trim().parse().ok());
    let fog = renderer_of(text).and_then(|r| r.fog).map(|(_, start, end)| start + (end - start) / 2.0);
    (clip.unwrap_or(f32::INFINITY), fog.unwrap_or(f32::INFINITY))
}

/// `sight_limits_in` of the mission file beside a difficulty file, as `setting` reads it
pub fn sight_limits(difficulty_file: &Path) -> (f32, f32) {
    let text = definition(difficulty_file).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    sight_limits_in(&text)
}

/// The renderer block of the mission on the level at `map_path`
pub fn renderer(map_path: &Path) -> Option<Renderer> {
    missions_drawn(map_path).iter().find_map(|text| renderer_of(text))
}

/// The rooms of the mission on the level at `map_path` its fog is drawn in: those whose `RoomFlags`
/// value has the fog bit, read from the same file as the fog itself (`renderer`)
pub fn fog_rooms(map_path: &Path) -> Vec<u32> {
    let Some(text) = missions_drawn(map_path).into_iter().find(|text| renderer_of(text).is_some()) else { return Vec::new() };
    let mut rooms: Vec<u32> = room_flags_in(&text).into_iter().filter(|(_, f)| f & FOG_ROOM_FLAG != 0).map(|(r, _)| r).collect();
    rooms.sort();
    rooms
}

/// Whether a mission file says its gore is off (`Is gore disabled?` under `Gore info`)
pub fn gore_disabled_of(text: &str) -> bool {
    text.lines().find(|l| l.contains("Is gore disabled?")).and_then(|l| l.split("//").next()?.trim().parse::<i32>().ok()).is_some_and(|v| v != 0)
}

/// The same of the mission file at `path`
pub fn gore_disabled(path: &Path) -> bool {
    crate::gamedata::read(path).is_ok_and(|b| gore_disabled_of(&String::from_utf8_lossy(&b)))
}

/// The `RoomFlags` bit of an infected room
pub const INFECTED_ROOM_FLAG: u32 = 16;

/// The `RoomFlags` bit of a room the mission's fog is drawn in
pub const FOG_ROOM_FLAG: u32 = 1;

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
    if extra_hunt_source(teams_file).is_some() {
        return Kind::TerroristHunt;
    }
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

/// A door's starting state from a mission file's `DoorStates` block
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorStateKind {
    /// 1: locked at the start (with its linked leaves)
    Locked,
    /// 2: locked, never opens, takes no damage
    Jammed,
    /// 3: starts swinging open at the start without sound
    Open,
}

/// A planning-map landmark from the mission's Landmarks block
#[derive(Clone, Debug, PartialEq)]
pub struct Landmark {
    pub name: String,
    pub at: V3,
    pub primary: bool,
}

/// A vehicle from the mission's Vehicle Data block, with its icon/primary flags and PatrolPath points
#[derive(Clone, Debug, PartialEq)]
pub struct Vehicle {
    pub name: String,
    pub icon_shown: bool,
    pub primary: bool,
    pub path: Vec<V3>,
    /// What the game drives it by
    pub drive: Drive,
}

/// The rest of a vehicle's record
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drive {
    /// Its type word is `car`
    pub car: bool,
    /// Whether it brakes for a man ahead
    pub avoids_humans: bool,
    /// Its own file, in `data/actor`
    pub file: String,
    /// The mission's characters who ride in it, by name
    pub passengers: Vec<String>,
    /// The seconds it waits once they are aboard
    pub delay: f32,
    /// Where it stands at the start, and its heading in 256ths of a turn
    pub at: V3,
    pub heading: u8,
    pub steps: Vec<CarStep>,
}

/// A step of a vehicle's plan
#[derive(Clone, Debug, PartialEq)]
pub enum CarStep {
    ChangeSpeed(f32),
    /// Its points, driven once in order
    PatrolPath(Vec<V3>),
}

/// Titles and descriptions read from a mission's `.mtd` text file (`text/mission/<language>/`)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MissionText {
    pub landmarks: Vec<(String, String, String)>,
    pub teams: Vec<(String, String, String)>,
    pub vehicles: Vec<(String, String, String)>,
}

impl MissionText {
    pub fn landmark(&self, name: &str) -> Option<(&str, &str)> {
        self.landmarks.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(name)).map(|(_, t, d)| (t.as_str(), d.as_str()))
    }

    pub fn team(&self, name: &str) -> Option<(&str, &str)> {
        self.teams.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(name)).map(|(_, t, d)| (t.as_str(), d.as_str()))
    }

    pub fn vehicle(&self, name: &str) -> Option<(&str, &str)> {
        self.vehicles.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(name)).map(|(_, t, d)| (t.as_str(), d.as_str()))
    }
}

/// Whether a mission file loads a `.mtd` text file (skipped for multiplayer, terrorist hunt and lone wolf)
pub fn mtd_eligible(path: &Path) -> bool {
    let lower = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    !lower.ends_with("_mul.mis") && !lower.ends_with("_mult.mis") && !lower.ends_with("_tht.tht") && !lower.ends_with("_lwf.lwf")
}

/// Split quoted strings (`"a" "b" "c"`) out of a line
fn quoted_strings(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('"') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('"') else { break };
        out.push(rest[..end].to_string());
        rest = &rest[end + 1..];
    }
    out
}

/// Parse a `.mtd` mission text file: landmarks block, teams block, and optional vehicles block,
/// each led by its count followed by `"name" "title" "description"` lines
pub fn parse_mtd(text: &str) -> MissionText {
    let mut lines = text.lines()
        .map(|l| l.split("//").next().unwrap_or("").trim())
        .filter(|l| !l.is_empty());
    let mut read_block = |lines: &mut dyn Iterator<Item = &str>| -> Vec<(String, String, String)> {
        let Some(count_line) = lines.next() else { return Vec::new() };
        let count: usize = count_line.split_whitespace().next().and_then(|w| w.parse().ok()).unwrap_or(0);
        let mut out = Vec::new();
        for _ in 0..count {
            let Some(line) = lines.next() else { break };
            let q = quoted_strings(line);
            if q.len() >= 3 {
                out.push((q[0].clone(), q[1].clone(), q[2].clone()));
            } else if q.len() == 2 {
                out.push((q[0].clone(), q[1].clone(), String::new()));
            }
        }
        out
    };
    let landmarks = read_block(&mut lines);
    let teams = read_block(&mut lines);
    let vehicles = read_block(&mut lines);
    MissionText { landmarks, teams, vehicles }
}

/// What a mission's file says of the way it is won, apart from its teams
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// The victory conditions file's name (`VicCond_CL01_HRC.txt`)
    pub viccond: Option<String>,
    pub objects: Vec<ObjectiveObject>,
    pub landmarks: Vec<Landmark>,
    pub vehicles: Vec<Vehicle>,
    pub extraction: Option<Zone>,
    /// Whether the mission cannot end before the team is there
    pub extraction_required: bool,
    pub insertion: Option<Zone>,
    /// Every insertion zone of the file (`insertion` is the first)
    pub insertions: Vec<Zone>,
    /// Door starting states from the `DoorStates ... End` block
    pub door_states: Vec<(String, DoorStateKind)>,
    /// The plates of the "Touchplate Data" block
    pub plates: Vec<MissionPlate>,
    /// The sounds of the "Sound Emitter Data" block
    pub emitters: Vec<SoundEmitter>,
}

/// A plate of the mission file's "Touchplate Data"
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MissionPlate {
    pub name: String,
    /// A pressure plate fires at each new entry, a plain one once
    pub pressure: bool,
    pub not_hostages: bool,
    pub not_terrorists: bool,
    pub not_team: bool,
    /// The file of its text ("None" or empty: no file)
    pub text: String,
    /// The middle of its box, and half its size each way
    pub at: V3,
    pub half: V3,
    /// The people it names, by their Character Name
    pub people: Vec<String>,
    /// The objects it names
    pub objects: Vec<String>,
}

/// A sound of the mission file's "Sound Emitter Data"
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundEmitter {
    pub name: String,
    pub at: V3,
    /// Whether it plays from the start
    pub starts: bool,
    /// What people hear it as: a bit for each kind of noise, the lowest set deciding
    pub kinds: u32,
    /// 0 once, 1 again and again at random, 2 round and round
    pub playback: u32,
    pub file: String,
    /// The least and the most seconds between two starts of one that comes at random
    pub interval: [f32; 2],
}

/// The victory conditions file, the objects, and the extraction and insertion zones of a
/// mission's teams file
pub fn layout(teams_file: &Path) -> Layout {
    let source = extra_hunt_source(teams_file);
    let text = std::fs::read(source.as_deref().unwrap_or(teams_file)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut layout = layout_of(&text);
    // An added hunt is played by the hunts' rule, all terrorists killed: the Lone Wolf mission's
    // conditions and its extraction zone are not the hunt's
    if source.is_some() {
        layout.viccond = None;
        layout.extraction = None;
        layout.extraction_required = false;
        // and with no insertion zone the team starts at one of the level's spawn points
        if layout.insertions.is_empty() {
            zone_at_spawn(&mut layout, &spawns_of(teams_file));
        }
    }
    layout
}

/// One record of the "Touchplate Data" block from its values, in the file's order
fn plate_of<'a>(it: &mut impl Iterator<Item = &'a str>, place: impl Fn(&str) -> Option<V3>) -> Option<MissionPlate> {
    let q = |s: &str| s.trim_matches('"').to_string();
    let name = q(it.next()?);
    let mut flag = || it.next().map(|v| v.split_whitespace().next() == Some("1"));
    let (pressure, not_hostages, not_terrorists, not_team) = (flag()?, flag()?, flag()?, flag()?);
    let text = q(it.next()?);
    let (at, half) = (place(it.next()?)?, place(it.next()?)?);
    let mut names = || -> Option<Vec<String>> {
        let n: usize = it.next()?.split_whitespace().next()?.parse().ok()?;
        (0..n).map(|_| it.next().map(q)).collect()
    };
    let (people, objects) = (names()?, names()?);
    Some(MissionPlate { name, pressure, not_hostages, not_terrorists, not_team, text, at, half, people, objects })
}

/// One record of the "Sound Emitter Data" block from its values, in the file's order: the two intervals only for a sound that
/// comes at random
fn emitter_of<'a>(it: &mut impl Iterator<Item = &'a str>, place: impl Fn(&str) -> Option<V3>) -> Option<SoundEmitter> {
    let q = |s: &str| s.trim_matches('"').to_string();
    let name = q(it.next()?);
    let at = place(it.next()?)?;
    let mut number = || it.next()?.split_whitespace().next()?.parse::<u32>().ok();
    let (starts, kinds, playback) = (number()? == 1, number()?, number()?);
    let file = q(it.next()?);
    let mut interval = [0.0; 2];
    if playback == 1 {
        for v in &mut interval {
            *v = it.next()?.split_whitespace().next()?.parse().ok()?;
        }
    }
    Some(SoundEmitter { name, at, starts, kinds, playback, file, interval })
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
    if let Some(i) = at("number of landmarks") {
        let n: usize = rows[i].0.parse().unwrap_or(0);
        let mut it = after(i);
        for _ in 0..n {
            let (Some(name), Some(pos), Some(prim)) = (it.next(), it.next().and_then(place), it.next()) else { break };
            out.landmarks.push(Landmark {
                name: name.trim_matches('"').to_string(),
                at: pos,
                primary: prim.split_whitespace().next() == Some("1"),
            });
        }
    }
    if let Some(i) = at("number of vehicles") {
        let n: usize = rows[i].0.parse().unwrap_or(0);
        let mut it = after(i);
        for _ in 0..n {
            let Some(kind) = it.next() else { break };
            let mut drive = Drive { car: kind.eq_ignore_ascii_case("car"), ..Drive::default() };
            let icon_shown = it.next().is_some_and(|v| v.split_whitespace().next() == Some("1"));
            let primary = it.next().is_some_and(|v| v.split_whitespace().next() == Some("1"));
            let Some(avoid) = it.next() else { break };
            drive.avoids_humans = avoid.split_whitespace().next() == Some("1");
            let Some(name_line) = it.next() else { break };
            let mut names = quoted_strings(name_line).into_iter();
            let name = names.next().unwrap_or_else(|| name_line.trim_matches('"').to_string());
            drive.file = names.next().unwrap_or_default();
            let passengers: usize = it.next().and_then(|v| v.split_whitespace().next()?.parse().ok()).unwrap_or(0);
            for _ in 0..passengers {
                let Some(line) = it.next() else { break };
                drive.passengers.push(line.trim_matches('"').to_string());
            }
            // The target vehicle's name
            it.next();
            drive.delay = it.next().and_then(|v| v.split_whitespace().next()?.parse().ok()).unwrap_or(0.0);
            let stand: Vec<f32> = it.next().map(|v| v.split_whitespace().filter_map(|n| n.parse().ok()).collect()).unwrap_or_default();
            if let [x, y, z, heading] = stand[..] {
                (drive.at, drive.heading) = ([x, y, z], heading as i64 as u8);
            }
            // The SOP
            it.next();
            let steps: usize = it.next().and_then(|v| v.split_whitespace().next()?.parse().ok()).unwrap_or(0);
            let mut path = Vec::new();
            for _ in 0..steps {
                let Some(step) = it.next() else { break };
                let mut words = step.split_whitespace();
                let word = words.next().unwrap_or("");
                if word.eq_ignore_ascii_case("PatrolPath") {
                    let count: usize = words.last().and_then(|w| w.parse().ok()).unwrap_or(0);
                    let mut points = Vec::new();
                    for _ in 0..count {
                        let Some(pt_line) = it.next() else { break };
                        let nums: Vec<f32> = pt_line.split_whitespace().filter_map(|w| w.parse().ok()).collect();
                        if nums.len() >= 3 {
                            points.push([nums[0], nums[1], nums[2]]);
                        }
                    }
                    path.extend(&points);
                    drive.steps.push(CarStep::PatrolPath(points));
                } else if word.eq_ignore_ascii_case("ChangeSpeed")
                    && let Some(v) = words.next().and_then(|w| w.parse::<f32>().ok())
                {
                    drive.steps.push(CarStep::ChangeSpeed(v.trunc()));
                }
            }
            out.vehicles.push(Vehicle { name, icon_shown, primary, path, drive });
        }
    }
    if let Some(i) = at("number of mission objective objects") {
        let n: usize = rows[i].0.parse().unwrap_or(0);
        let mut it = after(i);
        for _ in 0..n {
            let (Some(action), Some(name), Some(model), Some(pos)) = (it.next(), it.next(), it.next(), it.next().and_then(place)) else { break };
            // The turn, then the prerequisite count and that many prerequisite names
            it.next();
            let prereqs: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            for _ in 0..prereqs {
                it.next();
            }
            let q = |s: &str| s.trim_matches('"').to_string();
            out.objects.push(ObjectiveObject { action: q(action), name: q(name), model: q(model), at: pos });
        }
    }
    if let Some(i) = at("number of touchplates") {
        let n: usize = rows[i].0.parse().unwrap_or(0);
        let mut it = after(i);
        for _ in 0..n {
            match plate_of(&mut it, place) {
                Some(p) => out.plates.push(p),
                None => break,
            }
        }
    }
    if let Some(i) = at("number of sound emitters") {
        let n: usize = rows[i].0.parse().unwrap_or(0);
        let mut it = after(i);
        for _ in 0..n {
            match emitter_of(&mut it, place) {
                Some(e) => out.emitters.push(e),
                None => break,
            }
        }
    }
    if let Some(i) = at("number of insertion zones") {
        let n = rows[i].0.parse::<usize>().unwrap_or(0);
        if n > 0 {
            let mut it = after(i).filter_map(place);
            for _ in 0..n {
                let Some((a, b)) = it.next().zip(it.next()) else { break };
                out.insertions.push(Zone::new(a, b));
            }
            out.insertion = out.insertions.first().copied();
        }
    }
    if let Some(i) = at("extraction zone defined").or_else(|| at("has extraction zone")) {
        if rows[i].0.parse::<u32>().unwrap_or(0) > 0 {
            let mut it = after(i);
            out.extraction_required = it.next().is_some_and(|v| v.split_whitespace().next() == Some("1"));
            let mut corners = it.filter_map(place);
            out.extraction = corners.next().zip(corners.next()).map(|(a, b)| Zone::new(a, b));
        }
    }
    if let Some(i) = rows.iter().position(|(v, _)| v.eq_ignore_ascii_case("DoorStates")) {
        for &(v, _) in &rows[i + 1..] {
            if v.eq_ignore_ascii_case("End") {
                break;
            }
            if let Some(rest) = v.strip_prefix('"') {
                if let Some((name, after_name)) = rest.split_once('"') {
                    let kind = match after_name.trim().parse::<u32>() {
                        Ok(1) => Some(DoorStateKind::Locked),
                        Ok(2) => Some(DoorStateKind::Jammed),
                        Ok(3) => Some(DoorStateKind::Open),
                        _ => None,
                    };
                    if let Some(k) = kind {
                        out.door_states.push((name.to_string(), k));
                    }
                }
            }
        }
    }
    out
}

/// The victory conditions file of a mission's teams file: the one its definition names, found in
/// `mission/` of the folders the game searches, the top one first (a mod's mission may name a file
/// that a pack or `data/` holds), else in the teams file's own folder
pub fn viccond(teams_file: &Path) -> Option<PathBuf> {
    viccond_in(&layer_dirs(teams_file), teams_file)
}

fn viccond_in(layers: &[PathBuf], teams_file: &Path) -> Option<PathBuf> {
    let name = layout(teams_file).viccond?;
    beside_in(layers, teams_file, "mission", &name).or_else(|| {
        // Rogue Spear's own missions name `VicCond_RM01_mis.txt`, which the data does not have:
        // it has the file of the kind each is, `VicCond_RM01_hrc.txt`
        let (stem, rest) = name.split_once("_mis").map(|(a, b)| (a.to_string(), b.to_string()))?;
        ["hrc", "asl", "rcn", "def"].iter().find_map(|kind| beside_in(layers, teams_file, "mission", &format!("{stem}_{kind}{rest}")))
    })
}

/// The victory conditions a mission plays by. Every kind but the hunts has a file of its own that
/// it cannot be played without (what the hostages, the extraction, the objects and the failures
/// are): when it is missing or will not read, that is an error to say at launch, and not a game
/// that quietly asks for the terrorists to be killed. Only a file that names none (a hunt's, a
/// multiplayer scenario's) plays by that rule.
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
    // The multiplayer scenarios (`BT08_MUL.mdf`) and a hunt's file that names none: kill them all
    // is all there is. A file that is named and missing is never made up for.
    if named.is_none() && (kind.random_terrorists() || kind == Kind::Classic) {
        eprintln!("no victory conditions for {}: the terrorists are to be killed ({why})", teams_file.display());
        return Ok(crate::objectives::VicCond::parse(crate::objectives::KILL_ALL));
    }
    Err(format!("cannot start {} ({kind:?}): its victory conditions are missing: {why}", teams_file.display()))
}

/// In a recording's mission place: a Terrorist Hunt on a later game's level, which has no mission file of the game
/// played. The later game's mission file follows it
pub const LATER_HUNT: &str = "<later hunt>";

/// The name a hunt's roster gives each of its random terrorists' teams: `"Random1Team" ...`
const RANDOM_TEAM: &str = "Random";

/// The random terrorists of a Terrorist Hunt or Lone Wolf, made as the game makes them from the
/// file's roster: the first `count` of its `Random...` lines, in the file's order (fewer when the
/// file has fewer), each a team of one named `<team>Member`, ready, standing 74 times in 100
/// or else squatting, its rules of engagement Investigate 24 times in 100 or else Defend, and
/// holding where it starts. The draws come from `rng`, the stance then the rules for each in turn.
/// They have no start yet: `sim::rules::hunt_starts` gives them theirs (see `start_hunt`).
pub fn hunt(roster: &[Team], count: usize, rng: &mut u64) -> Vec<Team> {
    hunt_with(roster, count, rng, false)
}

/// `hunt`, and with `again` (ours, `hunt_uncapped`) a count past the roster's random lines goes
/// on from its first line again: the second time round a line's team is `<team>2` (its member
/// `<team>2Member`), the third `<team>3`, and so on, so that every name is its own. Up to the
/// roster's own lines, the terrorists and the draws are `hunt`'s.
pub fn hunt_with(roster: &[Team], count: usize, rng: &mut u64, again: bool) -> Vec<Team> {
    use crate::sim::rules::draw;
    let lines: Vec<&Team> = roster.iter().filter(|t| t.starts.is_empty() && t.name.starts_with(RANDOM_TEAM) && !t.members.is_empty()).collect();
    let count = if again { count } else { count.min(lines.len()) };
    (0..count).map_while(|k| lines.get(k % lines.len().max(1)).map(|t| (k / lines.len(), *t))).map(|(round, t)| {
        let mut team = t.clone();
        if round > 0 {
            team.name = format!("{}{}", team.name, round + 1);
        }
        team.members.truncate(1);
        let member = &mut team.members[0];
        member.name = format!("{}Member", team.name);
        member.alertness = Alertness::Ready;
        member.radio = false;
        member.stance = if draw(rng, 1, 100) < 75 { Stance::Stand } else { Stance::Squat };
        // Its plan is the one ROE step the game gives it, read as a mission file's is: its mode is the
        // drawn one (`Setting::hunt_roe` decides whether its terrorists run it)
        let word = if draw(rng, 1, 100) < 25 { "Investigate" } else { "Defend" };
        team.terrorists = true;
        team.plan = plan(&[format!("ROE {word}")]);
        team
    }).collect()
}

/// The hunt's terrorists each at the start the game picked for it, in turn; one left without a
/// start (the level had too few) is not placed
pub fn start_hunt(teams: Vec<Team>, starts: &[(V3, f32)]) -> Vec<Team> {
    teams.into_iter().zip(starts).map(|(mut team, &start)| {
        team.starts = vec![start];
        team.at_node = true;
        team
    }).collect()
}

/// The state a hunt's draws start from for `seed` (ours): the seed mixed through splitmix64's
/// finaliser, so every seed draws its own placement, and never zero, which the generator
/// (`util::next_rng`) would never leave
pub fn hunt_rng(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) | 1
}

/// How many terrorists a hunt places when it is not asked (the game's own when no count is set)
pub const HUNT_TERRORISTS: usize = 30;

/// The most terrorists a hunt's menu offers (the Black Ops listing: up to 30)
pub const HUNT_MENU_MOST: usize = 30;

/// Ours: the most terrorists a hunt takes with `hunt_uncapped` on. Four times the menu's 30, past
/// the game's 99 starts; the walking graph of a small level may hold fewer points than this.
pub const HUNT_MOST: usize = 120;

/// Ours: how far apart (map units, 3 m) a hunt's starts are kept when its start rules are spaced
pub const HUNT_APART: f32 = 300.0;

/// How far apart a hunt's terrorists are kept when they start (ours)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spacing {
    /// The game's own draw, which only refuses the very same point
    Off,
    /// At least `HUNT_APART` (recordings of version 32 and 33)
    Fixed,
    /// The widest gap at which every terrorist still starts (`sim::rules::hunt_starts_scaled`)
    Scaled,
}

impl Spacing {
    /// The spacing a game's rules ask for
    pub fn of(spaced: bool, scaled: bool) -> Spacing {
        match (spaced, scaled) {
            (false, _) => Spacing::Off,
            (true, false) => Spacing::Fixed,
            (true, true) => Spacing::Scaled,
        }
    }
}

/// The distances `hunt_safe_distance` offers, in metres ("0" is off: the game's own placement)
pub const SAFE_DISTANCES: [&str; 4] = ["0", "10", "20", "30"];

/// Map units in a metre
pub const UNITS_PER_METRE: f32 = 100.0;

/// Our two hunt settings, additions to the game's placement, both off by default. They go into a
/// recording, so that a replay places what was played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HuntOptions {
    /// `hunt_safe_distance`: no terrorist starts within this many metres (in a straight line) of
    /// where the team starts; 0 is off. The game's own rule (its "team areas", not known in single
    /// player) is not this, and stays as it is.
    pub safe_metres: u32,
    /// `hunt_uncapped`: a hunt may take more terrorists than the menu's 30 and the game's 99 starts,
    /// up to `HUNT_MOST`; past the roster's random lines they go round it again (`hunt_with`)
    pub uncapped: bool,
}

impl HuntOptions {
    /// The most terrorists a hunt may be asked for under these settings
    pub fn most(&self) -> usize {
        if self.uncapped { HUNT_MOST } else { HUNT_MENU_MOST }
    }

    /// The rules the starts are picked by: the game's, with ours added where they are on.
    /// `away_from` is where the team starts (map space).
    pub fn start_rules(&self, away_from: &[V3]) -> crate::sim::rules::StartRules {
        let original = crate::sim::rules::StartRules::original();
        crate::sim::rules::StartRules {
            most: if self.uncapped { HUNT_MOST.max(original.most) } else { original.most },
            away_from: if self.safe_metres > 0 { away_from.to_vec() } else { Vec::new() },
            clear: self.safe_metres as f32 * UNITS_PER_METRE,
            apart: 0.0,
            zones: Vec::new(),
            boxes: Vec::new(),
            flagged: Vec::new(),
        }
    }
}

/// A hunt's teams as the game starts them, in place of `teams` (the hunt file's roster): its set
/// teams as they are, and `count` of its random lines (`hunt`), each started at a point of the
/// level's walking graph (`Level::graph`; `sim::rules::hunt_starts`), every draw from `seed`. How many were started comes back; when the
/// walking graph cannot be read none is, and the error says why.
pub fn place_hunt(teams: &mut Vec<Team>, count: usize, level: &dyn Level, seed: u64) -> Result<usize> {
    place_hunt_with(teams, count, level, seed, &HuntOptions::default(), &[], Spacing::Off, &[], None)
}

/// `place_hunt` with our settings `options`, `away_from` being where the team starts (map space),
/// and `zones` the mission's insertion zones when terrorists face away from them (none: a random
/// way, as before recording version 39). `refused` is the zones whose grown boxes keep the starts
/// out, with the mission's `RoomFlags` (none: they may start anywhere, as before version 41).
/// With both off it is `place_hunt`. When the safe distance leaves fewer points than terrorists,
/// as many as fit are started (none nearer than the distance) and the rest are left out, and it
/// says so.
pub fn place_hunt_with(teams: &mut Vec<Team>, count: usize, level: &dyn Level, seed: u64, options: &HuntOptions, away_from: &[V3], spacing: Spacing, zones: &[Zone], refused: Option<(&[Zone], &std::collections::HashMap<u32, u32>)>) -> Result<usize> {
    let mut rng = hunt_rng(seed);
    let random = hunt_with(teams, count, &mut rng, options.uncapped);
    let graph = level.graph().and_then(|g| g.with_context(|| format!("{} has no .sht beside it", level.source().map.display())));
    // Ours: fixed, no two terrorists start nearer than `HUNT_APART`; scaled, the widest gap that fits all
    let mut rules = options.start_rules(away_from);
    if spacing == Spacing::Fixed {
        rules.apart = HUNT_APART;
    }
    rules.zones = zones.iter().map(|z| [(z.min[0] + z.max[0]) / 2.0, (z.min[2] + z.max[2]) / 2.0]).collect();
    if let (Ok(graph), Some((boxes, flags))) = (&graph, refused) {
        let corners: Vec<(V3, V3)> = boxes.iter().map(|z| (z.min, z.max)).collect();
        rules.refuse_zones(graph, &corners, flags);
    }
    let (starts, gap) = match &graph {
        Ok(graph) if spacing == Spacing::Scaled => crate::sim::rules::hunt_starts_scaled(graph, random.len(), &mut rng, &rules),
        Ok(graph) => (crate::sim::rules::hunt_starts_with(graph, random.len(), &mut rng, &rules), rules.apart),
        Err(_) => (Vec::new(), 0.0),
    };
    let gap_note = if gap > 0.0 { format!(", at least {:.1} m apart", gap / UNITS_PER_METRE) } else { String::new() };
    if let Ok(graph) = &graph {
        if starts.len() >= random.len() && gap > 0.0 {
            println!("hunt: {} of {} terrorists started{gap_note}", starts.len(), random.len());
        }
        if starts.len() < random.len() {
            let all = crate::sim::rules::hunt_points(graph, &crate::sim::rules::StartRules::original());
            let clear = crate::sim::rules::hunt_points(graph, &rules);
            if options.safe_metres > 0 {
                println!("hunt: {} of {} terrorists started{gap_note}: {clear} of the level's {all} starting points are at least {} m from the team's start (hunt_safe_distance); the rest are left out", starts.len(), random.len(), options.safe_metres);
            } else {
                println!("hunt: {} of {} terrorists started{gap_note}: the level has {all} starting points, and at most {} are taken", starts.len(), random.len(), rules.most);
            }
        }
    }
    let placed = start_hunt(random, &starts);
    teams.retain(|t| !t.starts.is_empty());
    let n = placed.len();
    teams.extend(placed);
    graph.map(|_| n)
}

/// `place_hunt_with` for the setting `hunt_teams`: the same terrorists, started in fire teams spread over the level
/// and off `zones`, the mission's insertion zones (`sim::hunt_spawn::spawns`); `alone` for a Lone Wolf, `seen` whether
/// a point is in plain sight of a zone, `team_seen` of a place the team starts at (none: the starts of before recording
/// version 182). `options` and `away_from` as there.
#[allow(clippy::too_many_arguments)]
pub fn place_hunt_teams(teams: &mut Vec<Team>, count: usize, level: &dyn Level, seed: u64, options: &HuntOptions, away_from: &[V3], zones: &[Zone], alone: bool, seen: &dyn Fn(V3) -> bool, team_seen: Option<&dyn Fn(V3) -> bool>) -> Result<usize> {
    let mut rng = hunt_rng(seed);
    let random = hunt_with(teams, count, &mut rng, options.uncapped);
    let graph = level.graph().and_then(|g| g.with_context(|| format!("{} has no .sht beside it", level.source().map.display())));
    let corners: Vec<(V3, V3)> = zones.iter().map(|z| (z.min, z.max)).collect();
    let place = crate::sim::hunt_spawn::Place { zones: &corners, seen, team_seen, alone, away_from, clear: options.safe_metres as f32 * UNITS_PER_METRE };
    let spawns = graph.as_ref().map_or_else(|_| Vec::new(), |graph| crate::sim::hunt_spawn::spawns(graph, random.len(), &mut rng, &place));
    if graph.is_ok() && spawns.len() < random.len() {
        println!("hunt: {} of {} terrorists started in fire teams: the level has no more room for them", spawns.len(), random.len());
    }
    let shown = spawns.iter().filter(|s| s.in_sight).count();
    let clear = spawns.iter().map(|s| s.clear).fold(f32::MAX, f32::min);
    if !spawns.is_empty() {
        println!("hunt: {} terrorists in fire teams started out of sight and {shown} in plain sight, none nearer than {:.0} m to an insertion zone", spawns.len() - shown, clear / UNITS_PER_METRE);
    }
    let placed: Vec<Team> = random.into_iter().zip(&spawns).map(|(mut team, spawn)| {
        team.starts = vec![(spawn.at, spawn.heading)];
        team.at_node = true;
        team.fire_team = Some(spawn.team);
        team.start_sight = Some((spawn.in_sight, spawn.clear));
        team
    }).collect();
    teams.retain(|t| !t.starts.is_empty());
    let n = placed.len();
    teams.extend(placed);
    graph.map(|_| n)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every seed starts a hunt's draws apart, neighbours too, and none at zero
    // The launcher looks where `rr` will read: the install's own search order
    #[test]
    fn a_later_hunts_roster_is_looked_for_where_the_game_reads() {
        let empty = tempfile::tempdir().unwrap();
        assert!(hunt_roster_of(Some(empty.path())).is_empty());
        if Path::new("data/mission").is_dir() {
            assert!(!hunt_roster_of(Some(Path::new("."))).is_empty());
            assert!(!hunt_roster_of(None).is_empty());
        }
    }

    #[test]
    fn a_mission_file_says_whether_its_gore_is_off() {
        let file = |v: &str| format!("// Gore info\r\n{v}\t// Is gore disabled?\r\n\r\n// Plan map info.\r\n");
        assert!(gore_disabled_of(&file("1")));
        assert!(!gore_disabled_of(&file("0")));
        assert!(!gore_disabled_of("// no such line\n"));
    }

    #[test]
    fn the_number_after_a_teams_kind_says_whether_it_starts_active() {
        let team = |name: &str, first: &str| format!("\"{name}\"\nTerrorist\n{first}\n0\n0\n\"Terrorist\"\n\"A\"\n\"a.ter\"\n\"a.kit\"\n0\nBored\nNone\nStand\nBeginTeamPlan\n0\nEndTeamPlan\n");
        let text = format!("BeginTeams\n{}{}\"Random1Team\" \"a.ter\" \"a.kit\"\nEndTeams\n", team("Waits", "0"), team("Goes", "1"));
        let active: Vec<bool> = parse(&text).unwrap().iter().map(|t| t.active).collect();
        assert_eq!(active, [false, true, true]);
    }

    #[test]
    fn room_flags_are_read_by_room_number_and_the_sound_bit_is_value_two() {
        let flags = room_flags_in("Other\n1 4\nEnd\nRoomFlags\n\t1\t11\n\t200\t34\n\t5\t4\nEnd\nZoneRooms\n3 4\nEnd\n");
        assert_eq!(flags.len(), 3);
        assert_eq!(flags[&1], 11);
        assert!(flags[&1] & SOUND_ROOM_FLAG != 0, "11 has the 2 bit");
        assert!(flags[&200] & SOUND_ROOM_FLAG != 0, "34 has the 2 bit");
        assert!(flags[&5] & SOUND_ROOM_FLAG == 0, "4 does not");
        assert!(room_flags_in("Foo\n").is_empty());
    }

    #[test]
    fn each_seed_starts_its_own_hunt_draws() {
        let states: Vec<u64> = (0..4096u64).chain([u64::MAX, u64::MAX - 1]).map(hunt_rng).collect();
        assert!(states.iter().all(|&s| s != 0));
        let mut sorted = states.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), states.len(), "two seeds share a start");
        assert_ne!(hunt_rng(2), hunt_rng(3));
    }

    #[test]
    fn a_missing_conditions_file_is_a_launch_error_for_every_kind() {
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
        // Kill them all is the hunts' own rule when their file names none, never a stand-in for
        // a file that is named and missing
        for kind in [Kind::TerroristHunt, Kind::LoneWolf] {
            let v = conditions_with(kind, None, &silent).unwrap();
            assert_eq!(v.conds.len(), 1);
            let e = conditions_with(kind, None, &naming).unwrap_err();
            assert!(e.contains("VicCond_X_HRC.txt is not in the data") && e.contains("x_hrcMed.mdf"), "{kind:?}: {e}");
            let e = conditions_with(kind, Some(&dir.join("gone.txt")), &naming).unwrap_err();
            assert!(e.contains("cannot be read"), "{kind:?}: {e}");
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
        // A teams file with no difficulty in its name is the one for every difficulty
        std::fs::write(missions.join("BT08_THT.tht"), def("bt08.map", "bt08", false)).unwrap();
        std::fs::write(missions.join("BT08_THT.mdf"), b"BeginTeams\r\nEndTeams\r\n").unwrap();
        for d in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard] {
            assert_eq!(named("bt08_tht", d).as_deref(), Some("BT08_THT.mdf"));
        }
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
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), text).unwrap();
        }
        dir
    }

    #[test]
    fn a_mod_with_only_a_difficulty_file_gets_the_files_below_it() {
        let dir = std::env::temp_dir().join(format!("rr-mission-layers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["data/mission", "data/actor", "data/plan", "mods/M/mission", "mods/M/actor"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        std::fs::write(dir.join("mods/M/mission/rm01Med.mdf"), "").unwrap();
        std::fs::write(dir.join("data/mission/RM01.mis"), "").unwrap();
        std::fs::write(dir.join("data/actor/a.mso"), "data").unwrap();
        std::fs::write(dir.join("data/actor/b.mso"), "data").unwrap();
        std::fs::write(dir.join("mods/M/actor/b.mso"), "mod").unwrap();
        std::fs::write(dir.join("data/plan/RM01.pln"), "").unwrap();
        let layers = vec![dir.join("mods/M"), dir.join("data")];
        let mdf = dir.join("mods/M/mission/rm01Med.mdf");
        assert_eq!(beside_in(&layers, &mdf, "mission", "RM01.mis"), Some(dir.join("data/mission/RM01.mis")));
        assert_eq!(beside_in(&layers, &mdf, "actor", "a.mso"), Some(dir.join("data/actor/a.mso")));
        // The mod's own copy wins over data's
        assert_eq!(beside_in(&layers, &mdf, "actor", "b.mso"), Some(dir.join("mods/M/actor/b.mso")));
        assert_eq!(beside_in(&layers, &mdf, "plan", "rm01.PLN"), Some(dir.join("data/plan/RM01.pln")));
        // With every file in one folder, the folder beside the file's own is read
        let one = mission_dir("one-folder", &[("mission/cl01_hrcMed.mdf", ""), ("plan/CL01_Hrc.PLN", "")]);
        let mdf = one.join("mission").join("cl01_hrcMed.mdf");
        assert_eq!(beside_in(&[], &mdf, "plan", "cl01_hrc.pln"), Some(one.join("mission").join("..").join("plan").join("CL01_Hrc.PLN")));
        std::fs::remove_dir_all(&one).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_mods_mission_reads_the_conditions_file_another_layer_holds() {
        // A mod's hunt names a conditions file it does not ship: the game finds it wherever the
        // search path has it, the top layer first
        let dir = mission_dir("mod-viccond", &[
            ("mods/Added/mission/x_tht.tht", "VicCondTHT.txt\n"), ("mods/Added/mission/y_tht.tht", "VicCond_y.txt\n"),
            ("mods/Added/mission/VicCond_y.txt", ""), ("mods/Pack/mission/VicCondTHT.txt", ""), ("data/mission/VicCondTHT.txt", ""),
        ]);
        let layers = [dir.join("mods/Added"), dir.join("mods/Pack"), dir.join("data")];
        let found = |name: &str| viccond_in(&layers, &dir.join("mods/Added/mission").join(name));
        assert_eq!(found("x_tht.tht"), Some(dir.join("mods/Pack/mission/VicCondTHT.txt")));
        assert_eq!(found("y_tht.tht"), Some(dir.join("mods/Added/mission/VicCond_y.txt")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_hunt_of_our_own_is_set_up_from_a_maps_lone_wolf_mission() {
        let lone = "\"m.map\"\n\"m\"\n\"NAME\"\n\"m_lwf.pln\"\nVicCondLW.txt\nBeginTeams\n\"Random1Team\" \"a.ter\" \"a.kit\"\nEndTeams\n\
            1 // Number of Insertion Zones\n0 0 0\n10 10 10\n1 // Extraction Zone Defined\n0 // Extraction Zone Required for Game End\n1 2 3\n4 5 6\n";
        let dir = mission_dir("extra-hunt", &[("mission/X_LWF.lwf", lone), ("mission/y_lwf.lwf", lone), ("mission/y_lwf_tht.tht", lone)]);
        let m = dir.join("mission");
        let hunt = named_in(&m, "x_lwf_tht", Difficulty::Medium).expect("a hunt from the lone wolf file");
        assert!(!hunt.exists(), "no file is made");
        assert_eq!(hunt.file_stem().unwrap(), "X_LWF_tht");
        assert_eq!(extra_hunt_source(&hunt), Some(m.join("X_LWF.lwf")));
        assert_eq!(definition(&hunt), Some(m.join("X_LWF.lwf")));
        assert_eq!(kind_of(&hunt), Kind::TerroristHunt);
        assert_eq!(read(&hunt).unwrap().len(), 1, "the lone wolf file's terrorists");
        let l = layout(&hunt);
        assert_eq!((l.insertions.len(), l.viccond, l.extraction, l.extraction_required), (1, None, None, false));
        assert_eq!(conditions(&hunt).unwrap().conds.len(), 1, "kill them all");
        // The lone wolf mission itself is as it was
        assert_eq!(kind_of(&m.join("X_LWF.lwf")), Kind::LoneWolf);
        assert!(layout(&m.join("X_LWF.lwf")).extraction.is_some());
        // A real file of that name is the mission
        assert_eq!(named_in(&m, "y_lwf_tht", Difficulty::Medium), Some(m.join("y_lwf_tht.tht")));
        assert_eq!(extra_hunt_source(&m.join("y_lwf_tht.tht")), None);
        assert_eq!(named_in(&m, "z_lwf_tht", Difficulty::Medium), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // The extra map pack's Lone Wolf missions name no terrorist and no insertion zone: they are
    // for walking the map
    #[test]
    fn a_hunt_of_our_own_borrows_terrorists_and_starts_at_a_spawn_point_when_the_file_has_neither() {
        let teams = |roster: &str| format!("BeginTeams\n{roster}EndTeams\n");
        let dir = mission_dir("borrow", &[
            ("mission/b_tht.tht", &teams("\"Random1Team\" \"b.ter\" \"b.kit\"\n")), ("mission/A_tht.tht", &teams("")),
            ("mission/c_tht.tht", &teams("\"Random1Team\" \"c.ter\" \"c.kit\"\n")), ("mission/a_lwf.lwf", &teams("")),
        ]);
        let m = dir.join("mission");
        let files: Vec<PathBuf> = ["c_tht.tht", "a_lwf.lwf", "b_tht.tht", "A_tht.tht"].iter().map(|f| m.join(f)).collect();
        let roster = borrowed_roster(&files);
        assert_eq!(roster.iter().map(|t| t.members[0].actor.as_str()).collect::<Vec<_>>(), ["b.ter"], "the first by name that has any");
        let hunt = named_in(&m, "a_lwf_tht", Difficulty::Medium).unwrap();
        assert!(!read(&hunt).unwrap().is_empty(), "terrorists to hunt");
        assert!(read(&m.join("a_lwf.lwf")).unwrap().is_empty(), "the lone wolf mission is as it was");

        let mut l = Layout::default();
        zone_at_spawn(&mut l, &[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]);
        assert_eq!(l.insertions, [Zone::new([1.0, 2.0, 3.0], [1.0, 2.0, 3.0])]);
        assert_eq!(l.insertion, l.insertions.first().copied());
        zone_at_spawn(&mut l, &[[9.0, 9.0, 9.0]]);
        assert_eq!(l.insertions.len(), 1, "the file's own zones stay");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_difficulty_file_has_its_definition_file_of_any_kind() {
        let dir = mission_dir("definition", &[
            ("mission/RM05Med.mdf", ""), ("mission/RM05.mis", ""), ("mission/rm05_hrcMed.mdf", ""), ("mission/RM05_HRC.hrc", ""),
            ("mission/tm01_misMed.mdf", ""), ("mission/tm01.mis", ""), ("mission/BT03_ASLEasy.mdf", ""), ("mission/BT03_ASL.asl", ""),
            ("mission/CL09_DEFMed.mdf", ""), ("mission/cl09_def.def", ""), ("mission/ew01_rcnHard.mdf", ""), ("mission/EW01_RCN.rcn", ""),
            ("mission/none_hrcMed.mdf", ""), ("mission/BT08_THT.mdf", ""), ("mission/BT08_THT.tht", ""),
            ("mission/BT08_LWF.mdf", ""), ("mission/BT08_LWF.lwf", ""),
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
        // A file with no difficulty in its name has the definition of its own name
        assert_eq!(name(definition(&m.join("BT08_THT.mdf"))).as_deref(), Some("BT08_THT.tht"));
        assert_eq!(name(definition(&m.join("BT08_LWF.mdf"))).as_deref(), Some("BT08_LWF.lwf"));
        assert_eq!(kind_of(&m.join("BT08_THT.mdf")), Kind::TerroristHunt);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missions_install_is_the_folder_over_its_data_or_mods_folder() {
        let at = |p: &str| install_root(Path::new(p));
        assert_eq!(at("/g/data/mission/cl01.mis"), Some(PathBuf::from("/g")));
        assert_eq!(at("/g/mods/Black Ops/mission/cl01_hrcMed.mdf"), Some(PathBuf::from("/g")));
        assert_eq!(at("/g/MODS/Take Down/Mission/tm01.mis"), Some(PathBuf::from("/g")));
        assert_eq!(at("/tmp/x/mission/cl01.mis"), None);
    }

    #[test]
    fn a_mission_flags_the_rooms_a_sensor_cannot_sense_in() {
        // Bit value 4 hides the room: 34 (32 + 2) does not, 7 and 4 do
        let text = "Other\n1 4\nEnd\nRoomFlags\n\t200\t34\n\t201\t34\n\t5\t7\n\t9\t4\nEnd\nZoneRooms\n3 4\nEnd\n";
        assert_eq!(quiet_rooms_in(text), vec![5, 9]);
        assert!(quiet_rooms_in("no flags here\n").is_empty());
        let dir = mission_dir("quiet", &[("mission/rm09Med.mdf", ""), ("mission/rm09.mis", "RoomFlags\n6\t4\nEnd\n")]);
        assert_eq!(quiet_rooms(&dir.join("mission").join("rm09Med.mdf")), vec![6]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_game_mission_flags_its_hidden_rooms() {
        let path = Path::new("data/mission/BO_BioCorp_MUL.mis");
        if path.exists() {
            assert_eq!(quiet_rooms(path), vec![305, 306, 314, 313]);
        }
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
        // A multiplayer definition names no plan: it has none (not the plan folder)
        let mul = "\"cl01.map\"\t// Map Filename\n\"cl01\"\t// Map Directory\n\"MSN_NAME_MUL_CL01\"\t// Mission Name\n\"\"\t// Default Plan\n";
        let dir = mission_dir("no-plan", &[("mission/cl01_MUL.mis", mul), ("plan/CL01_Hrc.PLN", "")]);
        assert_eq!(default_plan(&dir.join("mission").join("cl01_MUL.mis")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // Rogue Spear's hunt and lone-wolf files mark the plan "// Default plan file name"; a file
    // with no such line names none, whatever its other quoted lines say
    #[test]
    fn the_default_plan_is_the_line_marked_so_in_any_case() {
        let tht = "\"RM05.map\"\t\t// Map file name\n\"RM05\"\t\t\t// Map directory\n\"MSN_NAME_TERRHUNT_RM05\"\t// Name of mission\n\"RM05_tht.pln\"\t\t// Default plan file name\n\"jcf_gen1.wav\"\t\t// Sound to play at mission start\n";
        assert_eq!(default_plan_name(tht), Some("RM05_tht.pln"));
        assert_eq!(default_plan_name("\"TM09_mis.pln\"\t// Default Plan\n"), Some("TM09_mis.pln"));
        assert_eq!(default_plan_name("\"NONE\"\t// Default Plan\n"), None);
        assert_eq!(default_plan_name("\"a.map\"\n\"A\"\n\"NAME\"\n\"a.pln\"\n"), None);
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
            let level = crate::map::read(&path).unwrap();
            let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
            let room_of = |p: [f32; 3]| crate::sim::room_with_floor(&level, &world, p);
            // As before the start in file, and as a live game starts the team now
            let mut spots = Vec::new();
            for rule in [crate::plan::StartRule::Before, crate::plan::StartRule::live(1)] {
                let Some(start) = insertion(&path, Difficulty::Medium, rule) else {
                    missing.push(format!("{name}: no start in its plan"));
                    break;
                };
                let p = start.own_spot(room_of);
                let floor = world.ground_at(p[0], p[2], p[1] + 100.0);
                let clear = floor.map(|y| world.wall_clearance(&crate::collision::Player::new([p[0], y, p[2]])));
                println!("{name} ({rule:?}): team {} at {p:?}, floor {floor:?}, wall clearance {clear:?}, {} mates", start.team, start.mates.len());
                // The plans give points up to a few hundred units above the floor (a landing, a stair)
                if !floor.is_some_and(|y| (y - p[1]).abs() < 350.0) || clear.is_some_and(|c| c < -5.0) {
                    missing.push(format!("{name} ({rule:?}): floor {floor:?}, clearance {clear:?} at {p:?}"));
                }
                spots.push((p, start.at));
            }
            // Where the player's start moved with the start in file: from his place side by side
            // to his place in file, and how far behind the start point he now stands
            if let [(before, _), (now, at)] = spots[..] {
                let flat = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                println!("{name}: the player's start moved {:.0} ({:.0} from the start point)", flat(before, now), flat(now, at));
            }
        }
        assert!(levels == 0 || levels >= 59, "{levels} levels with a mission");
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn the_far_clip_and_the_fogs_half_are_read_from_the_mission_file() {
        let text = "35000\t// Far hardware clipping distance\n20000\t// Far software clipping distance\n1\t// Is fog on?\n42 50 50 \t// Fog Color\n4000\t// Fog Start\n11000\t// Fog End\n20 20 100 \t// Background color\n";
        assert_eq!(sight_limits_in(text), (35000.0, 7500.0));
        assert_eq!(sight_limits_in(&text.replace("1\t// Is fog", "0\t// Is fog")), (35000.0, f32::INFINITY));
        assert_eq!(sight_limits_in(""), (f32::INFINITY, f32::INFINITY));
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

    // An escort's walk is a plan of its own inside the plan: the plan goes on after it (what recordings before version 89 did not
    // read), and those recordings' way is the walk's steps alone
    #[test]
    fn an_escort_step_holds_its_walk_and_the_plan_goes_on_after_it() {
        let text = TEAM.replace("BeginPlan\nROE Investigate\nPlanLoop\nMoveTo 1 2 3 0\nEndLoop\nEndPlan\n",
            "BeginPlan\nROE Investigate\nEscortHostage \"General\"\nBeginPlan\nMoveTo 1 2 3 0\nROE Defend\nEndPlan\nMoveTo 4 5 6 0\nEndPlan\n");
        let teams = parse(&text).unwrap();
        let plan = &teams[0].plan;
        assert_eq!(plan.route, [Step::Escort { hostage: "General".into(), walk: vec![Step::Move([1.0, 2.0, 3.0])] }, Step::Move([4.0, 5.0, 6.0])]);
        assert_eq!(plan.before_89.as_ref().map(|o| o.0.clone()), Some(vec![Step::Move([1.0, 2.0, 3.0])]));
        assert_eq!(teams[0].reactions.len(), 1, "the trigger plan after it is read");
        // A plan with no walk in it has no old way of its own
        assert!(parse(TEAM).unwrap()[0].plan.before_89.is_none());
    }

    // `EngageHostagesOn` is read from the difficulty files and from the definitions that hold their own teams (a training
    // scenario's `.mis`, a `.hrc` with its plans)
    #[test]
    fn engage_hostages_on_is_read_from_every_kind_of_teams_file() {
        for name in ["MP_CR04_HRC.hrc", "MP_CR06_HRC.hrc", "m00_ot_office.mis", "m00_hr_office_1.mis"] {
            let Some(path) = crate::gamedata::resolve(&Path::new("data/mission").join(name)) else {
                assert!(std::env::var_os("RR_REQUIRE_SCENES").is_none_or(|v| v != "1"), "RR_REQUIRE_SCENES=1 and {name} is not there");
                continue;
            };
            let teams = read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            let on = |p: &Plan| p.route.iter().any(|s| matches!(s, Step::EngageHostages(true)));
            assert!(teams.iter().any(|t| on(&t.plan) || t.reactions.iter().any(|r| on(&r.plan))), "{name}");
        }
    }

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
            Step::Say(Some(31)),
            Step::KillTeam(0),
        ]);
    }

    // The four steps the route used to drop are in it now: a sound by its number, a target by its name, the death by its
    // number, an animation by its action, and a word the tables lack by none (a kill word the table lacks is the first)
    #[test]
    fn a_sound_a_target_a_kill_and_an_animation_are_route_steps() {
        let lines = ["PlaySound Intruders", "PlaySound Nonsense", "TargetActor \"Hostage 1\"", "KillSelf ExplosionToChestBack", "KillSelf Nonsense",
                     "PlayAnimation GenericStartle", "PlayAnimation Salute", "PlayAnimation Nonsense"];
        assert_eq!(route(&lines.map(String::from)), [
            Step::Say(Some(31)), Step::Say(None), Step::Target("Hostage 1".into()), Step::KillTeam(9), Step::KillTeam(0),
            Step::Animate(Some(crate::sim::original_ai::GENERIC_STARTLE)), Step::Animate(Some(0xad)), Step::Animate(None),
        ]);
    }

    /// The plan of these lines, as a team's plan is read
    fn plan_of(lines: &[&str]) -> Plan {
        plan(&lines.iter().map(|l| l.to_string()).collect::<Vec<_>>())
    }

    fn mv(x: f32) -> Step {
        Step::Move([x, 0.0, 0.0])
    }

    #[test]
    fn a_track_is_a_loop_of_the_way_there_and_back_with_no_doubled_end_points() {
        let p = plan_of(&["PlanTrack", "MoveTo 1 0 0 0", "MoveTo 2 0 0 0", "MoveTo 3 0 0 0", "EndTrack"]);
        // The old reading drops the markers and takes the moves once
        assert_eq!(p.route, [mv(1.0), mv(2.0), mv(3.0)]);
        // 1, 2, 3, then 3 again (there already) and back: 2, 1, and on 2, 3, 2, 1, ... to and fro,
        // each end point once a round
        assert_eq!(p.track_route.as_deref(), Some(&[mv(1.0), mv(2.0), mv(3.0), mv(3.0), Step::Loop, mv(2.0), mv(1.0), mv(2.0), mv(3.0), Step::EndLoop][..]));
    }

    #[test]
    fn a_track_of_two_points_goes_to_and_fro() {
        let p = plan_of(&["PlanTrack", "MoveTo 1 0 0 0", "MoveTo 2 0 0 0", "EndTrack"]);
        assert_eq!(p.track_route.as_deref(), Some(&[mv(1.0), mv(2.0), mv(2.0), Step::Loop, mv(1.0), mv(2.0), Step::EndLoop][..]));
    }

    #[test]
    fn a_guard_of_a_track_is_kept_each_round_and_the_steps_that_run_once_run_once() {
        let p = plan_of(&["PlanTrack", "MoveTo 1 0 0 0", "GuardSpot plus 5 0", "MoveTo 2 0 0 0", "EndTrack"]);
        let g = Step::Guard(5.0);
        assert_eq!(p.track_route.as_deref(), Some(&[mv(1.0), g.clone(), mv(2.0), mv(2.0), Step::Loop, g.clone(), mv(1.0), g.clone(), mv(2.0), Step::EndLoop][..]));
        // Not a walking step: it is done once in each copy, on the first pass only (the way back
        // has its own, last), and never again
        let q = plan_of(&["PlanTrack", "AddZone 3", "MoveTo 1 0 0 0", "MoveTo 2 0 0 0", "EndTrack"]);
        let z = Step::AddZone(3);
        assert_eq!(q.track_route.as_deref(), Some(&[z.clone(), mv(1.0), mv(2.0), mv(2.0), mv(1.0), z, mv(1.0), Step::Loop, mv(2.0), mv(1.0), Step::EndLoop][..]));
    }

    #[test]
    fn nothing_after_a_track_is_reached_and_a_plan_without_one_has_no_track_route() {
        let p = plan_of(&["MoveTo 9 0 0 0", "PlanTrack", "MoveTo 1 0 0 0", "MoveTo 2 0 0 0", "EndTrack", "MoveTo 7 0 0 0"]);
        assert_eq!(p.track_route.as_deref(), Some(&[mv(9.0), mv(1.0), mv(2.0), mv(2.0), Step::Loop, mv(1.0), mv(2.0), Step::EndLoop][..]));
        assert_eq!(plan_of(&["PlanLoop", "MoveTo 1 0 0 0", "EndLoop"]).track_route, None);
        // A track with a track or a loop inside is not told how it runs: the old reading stands
        assert_eq!(plan_of(&["PlanTrack", "PlanLoop", "MoveTo 1 0 0 0", "EndLoop", "EndTrack"]).track_route, None);
        assert_eq!(plan_of(&["PlanLoop", "PlanTrack", "MoveTo 1 0 0 0", "EndTrack", "EndLoop"]).track_route, None);
    }

    #[test]
    fn a_terrorist_plan_naming_no_mode_is_investigate_at_normal() {
        use crate::sim::original_ai::{Mode, Pace};
        let p = plan_of(&["MoveTo 1 2 3 0"]);
        assert_eq!((p.mode, p.pace), (None, None));
        let roe = roe_after(TERRORIST_ROE, &p);
        assert_eq!((Mode::of(roe.0), roe.1), (Some(Mode::Investigate), Pace::Normal));
        // A trigger plan naming none keeps the team's
        let defend = roe_after(TERRORIST_ROE, &plan_of(&["ROE Defend", "ROE Blitz"]));
        assert_eq!((Mode::of(defend.0), defend.1), (Some(Mode::Defend), Pace::Blitz));
        assert_eq!(roe_after(defend, &plan_of(&["GuardSpot plus 4 0"])), defend);
        // The old fields read as before
        assert_eq!((p.roe, p.speed), (Roe::Defend, Speed::Normal));
    }

    #[test]
    fn cautious_is_a_pace() {
        use crate::sim::original_ai::{Mode, Pace};
        let p = plan_of(&["ROE Advance", "ROE Cautious"]);
        assert_eq!((p.mode, p.pace), (Some(6), Some(Pace::Cautious)));
        let roe = roe_after(TERRORIST_ROE, &p);
        assert_eq!((Mode::of(roe.0), roe.1), (Some(Mode::Advance), Pace::Cautious));
        // Alone, it leaves the mode as it was
        let roe = roe_after(TERRORIST_ROE, &plan_of(&["ROE Cautious"]));
        assert_eq!((Mode::of(roe.0), roe.1), (Some(Mode::Investigate), Pace::Cautious));
    }

    #[test]
    fn a_mode_word_of_another_class_is_ignored() {
        use crate::sim::original_ai::Mode;
        for word in ["Engage", "SilentEngage", "Recon", "Escort", "Hostage", "HostageCaptive"] {
            let roe = roe_after(TERRORIST_ROE, &plan_of(&[&format!("ROE {word}")]));
            assert_eq!(Mode::of(roe.0), Some(Mode::Investigate), "{word}");
        }
        let roe = roe_after(TERRORIST_ROE, &plan_of(&["ROE TerroristEscort"]));
        assert_eq!(Mode::of(roe.0), Some(Mode::TerroristEscort));
        // A hostage's team keeps to the hostages' modes
        assert_eq!(roe_after((8, crate::sim::original_ai::Pace::Normal), &plan_of(&["ROE HostageCaptive"])).0, 9);
        assert_eq!(roe_after((8, crate::sim::original_ai::Pace::Normal), &plan_of(&["ROE Defend"])).0, 8);
    }

    #[test]
    fn a_plan_reads_time_triggers_and_the_sound_kinds_and_a_members_radio() {
        let text = "BeginTeams\n\"T\"\nTerrorist\n1\n0\n0\n\n\"Terrorist\"\n\"A\"\n\"a.ter\"\n\"a.kit\"\n0\nBored\nEarpiece\nStand\n\
            \"Terrorist\"\n\"B\"\n\"a.ter\"\n\"a.kit\"\n0\nBored\nNone\nStand\nBeginTeamPlan\n1\n1 2 3 0\n\
            BeginPlan\nROE TerroristEscort\nEndPlan\nBeginTriggerPlan\nName \"t\"\nPriority 0\nTrigger Time 120\nTrigger Sound Alarm\nTrigger Sound Door\nEndTriggers\n\
            BeginPlan\nROE Advance\nEndPlan\nEndTriggerPlan\nEndTeamPlan\nEndTeams\n";
        let teams = parse(text).unwrap();
        assert_eq!(teams[0].members.iter().map(|m| (m.radio, m.phone)).collect::<Vec<_>>(), [(true, false), (false, false)]);
        let phone = parse(&text.replace("Earpiece", "CellPhone")).unwrap();
        assert_eq!(phone[0].members.iter().map(|m| (m.radio, m.phone)).collect::<Vec<_>>(), [(true, true), (false, false)]);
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
    fn a_mission_says_whether_its_terrorists_speak_russian() {
        assert!(russian_in("2500\t// Max LOS Distance\r\n1\t// Terrorists speak Russian?\r\n"));
        assert!(!russian_in("2500\t// Max LOS Distance\n0\t// Terrorists speak Russian?\n"));
        assert!(!russian_in("2500\t// Max LOS Distance\n"));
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
    fn every_insertion_zone_of_a_file_is_read_and_the_first_is_the_insertion() {
        let l = layout_of("2\t// Number of Insertion Zones\r\n\r\n1 2 3\r\n4 5 6\r\n7 8 9\r\n10 11 12\r\n0\t// Extraction Zone Defined\r\n");
        assert_eq!(l.insertions, [Zone::new([1.0, 2.0, 3.0], [4.0, 5.0, 6.0]), Zone::new([7.0, 8.0, 9.0], [10.0, 11.0, 12.0])]);
        assert_eq!(l.insertion, l.insertions.first().copied());
        assert!(layout_of("0\t// Number of Insertion Zones\r\n").insertions.is_empty());
    }

    // The embassy hunt has one insertion zone, two corners of three floats
    #[test]
    fn the_embassy_hunt_file_has_one_insertion_zone() {
        let Some(file) = named("cl01_tht", Difficulty::Medium) else {
            eprintln!("skipping: no game data");
            return;
        };
        let l = layout(&file);
        assert_eq!(l.insertions, [Zone::new([24278.2, 32662.7, 29974.8], [23876.8, 32680.6, 30234.5])]);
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
    fn a_hunt_takes_the_first_random_lines_in_order_as_teams_of_one() {
        let roster = parse("BeginTeams\n\"Random1Team\" \"a.ter\" \"a.kit\"\n\"Random2Team\" \"b.ter\" \"b.kit\"\n\"Random3Team\" \"c.ter\" \"c.kit\"\nEndTeams\n").unwrap();
        let mut rng = 5u64;
        let teams = hunt(&roster, 2, &mut rng);
        assert_eq!(teams.len(), 2);
        assert_eq!((teams[0].name.as_str(), teams[1].members[0].actor.as_str()), ("Random1Team", "b.ter"));
        assert_eq!(teams[0].members[0].name, "Random1TeamMember");
        assert!(teams.iter().all(|t| t.terrorists && t.starts.is_empty() && t.plan.route.is_empty()));
        assert!(teams.iter().all(|t| t.members[0].alertness == Alertness::Ready));
        // No more than the file has
        assert_eq!(hunt(&roster, 30, &mut rng).len(), 3);
        // Only the roster's random lines
        let other = parse("BeginTeams\n\"Guards\" \"a.ter\" \"a.kit\"\nEndTeams\n").unwrap();
        assert!(hunt(&other, 5, &mut rng).is_empty());
    }

    #[test]
    fn a_hunts_stances_and_rules_are_drawn_74_and_24_in_100() {
        let line = "\"Random1Team\" \"a.ter\" \"a.kit\"\n";
        let roster = parse(&format!("BeginTeams\n{}EndTeams\n", line.repeat(4000))).unwrap();
        let mut rng = 11u64;
        let teams = hunt(&roster, 4000, &mut rng);
        let standing = teams.iter().filter(|t| t.members[0].stance == Stance::Stand).count();
        let squatting = teams.iter().filter(|t| t.members[0].stance == Stance::Squat).count();
        let investigating = teams.iter().filter(|t| t.plan.roe == Roe::Investigate).count();
        assert_eq!(standing + squatting, 4000);
        assert!((2800..3120).contains(&standing), "{standing} of 4000 standing");
        assert!((850..1100).contains(&investigating), "{investigating} of 4000 investigating");
        assert!(teams.iter().all(|t| matches!(t.plan.roe, Roe::Investigate | Roe::Defend)));
        // The same seed, the same lot
        let mut again = 11u64;
        let names = |ts: &[Team]| ts.iter().map(|t| (t.members[0].stance, t.plan.roe)).collect::<Vec<_>>();
        assert_eq!(names(&hunt(&roster, 4000, &mut again)), names(&teams));
    }

    // A hunt team's drawn rules of engagement are its plan's ROE step: read as a mission file's
    // `ROE` line is, so that Defend is the mode its terrorists run (5) and Investigate 4
    #[test]
    fn a_hunts_drawn_rules_are_the_mode_its_plan_reads() {
        use crate::sim::original_ai::Mode;
        let line = "\"Random1Team\" \"a.ter\" \"a.kit\"\n";
        let roster = parse(&format!("BeginTeams\n{}EndTeams\n", line.repeat(40))).unwrap();
        let mut rng = 7u64;
        let teams = hunt(&roster, 40, &mut rng);
        let mut seen = [false; 2];
        for t in &teams {
            let word = if t.plan.roe == Roe::Investigate { "ROE Investigate" } else { "ROE Defend" };
            assert_eq!(t.plan, plan(&[word.to_string()]), "{}", t.name);
            let mode = Mode::of(roe_after(TERRORIST_ROE, &t.plan).0);
            match t.plan.roe {
                Roe::Investigate => (assert_eq!(mode, Some(Mode::Investigate)), seen[0] = true),
                _ => (assert_eq!(mode, Some(Mode::Defend)), seen[1] = true),
            };
        }
        assert_eq!(seen, [true, true], "both rules drawn");
    }

    // Ours (hunt_uncapped): past the roster's random lines the count goes round them again, each
    // name its own; up to them, and with the setting off, the game's own lot and draws
    #[test]
    fn an_uncapped_hunt_goes_round_its_roster_again() {
        let roster = parse("BeginTeams\n\"Random1Team\" \"a.ter\" \"a.kit\"\n\"Guards\" \"g.ter\" \"g.kit\"\n\"Random2Team\" \"b.ter\" \"b.kit\"\n\"Random3Team\" \"c.ter\" \"c.kit\"\nEndTeams\n").unwrap();
        let (mut a, mut b) = (5u64, 5u64);
        let teams = hunt_with(&roster, 7, &mut a, true);
        let names: Vec<&str> = teams.iter().map(|t| t.members[0].name.as_str()).collect();
        assert_eq!(names, ["Random1TeamMember", "Random2TeamMember", "Random3TeamMember", "Random1Team2Member", "Random2Team2Member", "Random3Team2Member", "Random1Team3Member"]);
        assert_eq!((teams[3].name.as_str(), teams[4].members[0].actor.as_str()), ("Random1Team2", "b.ter"));
        // The first three as the game's, drawn the same
        let theirs = hunt(&roster, 3, &mut b);
        assert_eq!(teams[..3], theirs[..]);
        let (mut c, mut d) = (9u64, 9u64);
        assert_eq!(hunt_with(&roster, 3, &mut c, true), hunt(&roster, 3, &mut d));
        assert_eq!(c, d);
        // Off: no more than the roster has
        assert_eq!(hunt_with(&roster, 7, &mut c, false).len(), 3);
        // A roster with no random lines has none to go round
        let other = parse("BeginTeams\n\"Guards\" \"a.ter\" \"a.kit\"\nEndTeams\n").unwrap();
        assert!(hunt_with(&other, 5, &mut c, true).is_empty());
    }

    #[test]
    fn the_hunt_settings_are_the_games_own_when_off() {
        let off = HuntOptions::default();
        assert_eq!((off.safe_metres, off.uncapped, off.most()), (0, false, HUNT_MENU_MOST));
        assert_eq!(off.start_rules(&[[1.0; 3]]), crate::sim::rules::StartRules::original());
        let on = HuntOptions { safe_metres: 20, uncapped: true };
        let rules = on.start_rules(&[[1.0; 3]]);
        assert_eq!((on.most(), rules.most, rules.clear, rules.away_from.len()), (HUNT_MOST, HUNT_MOST, 2000.0, 1));
        assert!(HUNT_MOST > crate::sim::rules::HUNT_STARTS);
    }

    #[test]
    fn a_hunts_terrorists_take_their_starts_in_turn() {
        let roster = parse("BeginTeams\n\"Random1Team\" \"a.ter\" \"a.kit\"\n\"Random2Team\" \"b.ter\" \"b.kit\"\nEndTeams\n").unwrap();
        let mut rng = 5u64;
        let teams = hunt(&roster, 2, &mut rng);
        let starts = [([1.0, 2.0, 3.0], 40.0), ([4.0, 5.0, 6.0], 200.0)];
        let placed = start_hunt(teams.clone(), &starts);
        assert_eq!(placed[1].starts, [starts[1]]);
        assert_eq!(start_hunt(teams, &starts[..1]).len(), 1, "one without a start is left out");
    }

    #[test]
    fn the_extension_of_a_definition_says_the_kind_of_mission() {
        for (ext, kind) in [("asl", Kind::Assault), ("HRC", Kind::HostageRescue), ("def", Kind::Defend), ("rcn", Kind::Recon), ("lwf", Kind::LoneWolf), ("tht", Kind::TerroristHunt), ("mis", Kind::Classic)] {
            assert_eq!(Kind::of_extension(ext), kind);
        }
        assert!(Kind::LoneWolf.alone() && Kind::TerroristHunt.random_terrorists() && !Kind::Assault.random_terrorists());
    }

    #[test]
    fn layout_of_skips_objective_prerequisites_and_keeps_following_objects() {
        let text = "\
2 // Number of mission objective objects
\"Deactivate Security\"
\"Keypad\"
\"keypad.mso\"
10 20 30
0 0 0 1
2
\"PrereqA\"
\"PrereqB\"
\"Plant Bug\"
\"Phone\"
\"phone.mso\"
40 50 60
0 0 0 1
0
";
        let l = layout_of(text);
        assert_eq!(l.objects.len(), 2);
        assert_eq!((l.objects[0].action.as_str(), l.objects[0].name.as_str(), l.objects[0].at), ("Deactivate Security", "Keypad", [10.0, 20.0, 30.0]));
        assert_eq!((l.objects[1].action.as_str(), l.objects[1].name.as_str(), l.objects[1].at), ("Plant Bug", "Phone", [40.0, 50.0, 60.0]));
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

    #[test]
    fn door_states_block_parses_locked_jammed_open_and_ignores_others() {
        let text = "
DoorStates
\"132_door01\"\t3
\"131_door03\"\t1
\"152_door100\"\t2
\"99_ignored\"\t4
\"98_zero\"\t0
End
";
        let l = layout_of(text);
        assert_eq!(l.door_states, vec![
            ("132_door01".to_string(), DoorStateKind::Open),
            ("131_door03".to_string(), DoorStateKind::Locked),
            ("152_door100".to_string(), DoorStateKind::Jammed),
        ]);
        if let Some(p) = crate::util::find_named(Path::new("data/mission"), "RM06.mis") {
            let rm06 = layout(&p);
            assert_eq!(rm06.door_states.iter().filter(|(_, k)| *k == DoorStateKind::Locked).count(), 8);
            assert_eq!(rm06.door_states.iter().filter(|(_, k)| *k == DoorStateKind::Open).count(), 3);
        }
        if let Some(p) = crate::util::find_named(Path::new("data/mission"), "TM09_hrc.hrc") {
            let tm09 = layout(&p);
            assert!(tm09.door_states.iter().any(|(n, k)| n.eq_ignore_ascii_case("152_door100") && *k == DoorStateKind::Jammed));
        }
    }

    #[test]
    fn mtd_parser_reads_landmarks_teams_vehicles_and_skips_mp_hunt_files() {
        assert!(mtd_eligible(Path::new("cl01_hrc.hrc")));
        assert!(mtd_eligible(Path::new("RM05.mis")));
        assert!(!mtd_eligible(Path::new("cl01_mul.mis")));
        assert!(!mtd_eligible(Path::new("cl01_MULT.MIS")));
        assert!(!mtd_eligible(Path::new("cl01_tht.tht")));
        assert!(!mtd_eligible(Path::new("cl01_lwf.lwf")));
        let mtd = parse_mtd(r#"
// Landmarks
2 // Number of landmarks
"landmark0" "Front Door" "Barricaded."
"landmark1" "Foyer" "Death trap."

// Teams
1 // Number of teams
"Ambassador" "Ambassador" "Hiding nearby."

// Vehicles
1 Number of vehicles
"FuelTruck" "Fuel Truck" "Planned route."
"#);
        assert_eq!(mtd.landmark("LANDMARK1"), Some(("Foyer", "Death trap.")));
        assert_eq!(mtd.team("ambassador"), Some(("Ambassador", "Hiding nearby.")));
        assert_eq!(mtd.vehicle("fueltruck"), Some(("Fuel Truck", "Planned route.")));
    }

    #[test]
    fn layout_parses_landmarks_and_vehicles_with_patrol_paths() {
        let text = r#"
2 // Number of landmarks
"landmark0"
10 20 30
0 // Is Primary Objective
"landmark1"
40 50 60
1 // Is Primary Objective

1 // Number of Vehicles
car
1 // Is icon shown
1 // Is primary objective
0 // Does avoid humans
"FuelTruck" "fuel_truck.vcl"
1 // Number of actors passengers
    "Driver"
NONE // Target vehicle name
0 // Time delay
100 200 300 64
NONE // No SOP
2
    ChangeSpeed 377.9 // cut to a whole number
    PatrolPath Once 2
        100 200 300 0
        400 200 500 0
"#;
        let l = layout_of(text);
        assert_eq!(l.landmarks.len(), 2);
        assert_eq!(l.landmarks[0], Landmark { name: "landmark0".into(), at: [10.0, 20.0, 30.0], primary: false });
        assert_eq!(l.landmarks[1], Landmark { name: "landmark1".into(), at: [40.0, 50.0, 60.0], primary: true });
        assert_eq!(l.vehicles.len(), 1);
        assert_eq!(l.vehicles[0], Vehicle {
            name: "FuelTruck".into(),
            icon_shown: true,
            primary: true,
            path: vec![[100.0, 200.0, 300.0], [400.0, 200.0, 500.0]],
            drive: Drive {
                car: true,
                avoids_humans: false,
                file: "fuel_truck.vcl".into(),
                passengers: vec!["Driver".into()],
                delay: 0.0,
                at: [100.0, 200.0, 300.0],
                heading: 64,
                steps: vec![CarStep::ChangeSpeed(377.0), CarStep::PatrolPath(vec![[100.0, 200.0, 300.0], [400.0, 200.0, 500.0]])],
            },
        });
    }
}

#[cfg(test)]
mod plate_tests {
    use super::*;

    #[test]
    fn the_touchplate_block_reads_record_by_record() {
        let text = concat!(
            "//-- Touchplate Data ---\r\n\r\n2\t// Number of Touchplates\r\n\r\n",
            "\"start\"\r\n1\t// Is pressure plate\r\n0\t// hostages\r\n0\t// terrorists\r\n0\t// team\r\n\"Hello.txt\"\r\n100.5 200 300\r\n10 40 20.25\r\n",
            "0\t// Number of humans to trigger\r\n0\t// Number of objects to trigger\r\n\r\n",
            "\"wake\"\r\n0\t// Is pressure plate\r\n1\t// hostages\r\n1\t// terrorists\r\n0\t// team\r\n\"None\"\r\n1 2 3\r\n4 5 6\r\n",
            "2\t// Number of humans to trigger\r\n\t\"support_1\"\r\n\t\"Tower Guard\"\r\n1\t// Number of objects to trigger\r\n\t\"a_switch\"\r\n\r\n",
            "//-- Sound Emitter Data ---\r\n0\t// Number of Sound Emitters\r\n",
        );
        let plates = layout_of(text).plates;
        assert_eq!(plates.len(), 2);
        assert_eq!(plates[0], MissionPlate { name: "start".into(), pressure: true, text: "Hello.txt".into(), at: [100.5, 200.0, 300.0], half: [10.0, 40.0, 20.25], ..Default::default() });
        assert_eq!(plates[1], MissionPlate { name: "wake".into(), not_hostages: true, not_terrorists: true, text: "None".into(), at: [1.0, 2.0, 3.0], half: [4.0, 5.0, 6.0], people: vec!["support_1".into(), "Tower Guard".into()], objects: vec!["a_switch".into()], ..Default::default() });
    }
}

#[cfg(test)]
mod emitter_tests {
    use super::*;

    #[test]
    fn the_sound_emitter_block_reads_record_by_record() {
        let text = concat!(
            "//-- Sound Emitter Data ---\r\n\r\n2\t// Number of Sound Emitters\r\n\r\n",
            "\"bell\"\t// Unique Name\r\n1 2 3\t// Location\r\n1\t// Starts Playing\r\n2\t// Sound Types\r\n2\t// Playback Type\r\n\"L_bell.wav\"\t// Sound Filename\r\n\r\n",
            "\"bird\"\r\n4 5 6\r\n0\r\n1\r\n1\r\n\"bird.wav\"\r\n2.5\t// Min\r\n8\t// Max\r\n\r\n",
            "//-- Single Player Insertion Zones ---\r\n0\t// Number of Insertion Zones\r\n",
        );
        let e = layout_of(text).emitters;
        assert_eq!(e.len(), 2);
        assert_eq!(e[0], SoundEmitter { name: "bell".into(), at: [1.0, 2.0, 3.0], starts: true, kinds: 2, playback: 2, file: "L_bell.wav".into(), interval: [0.0; 2] });
        assert_eq!(e[1], SoundEmitter { name: "bird".into(), at: [4.0, 5.0, 6.0], starts: false, kinds: 1, playback: 1, file: "bird.wav".into(), interval: [2.5, 8.0] });
    }
}

#[cfg(test)]
mod named_by_type {
    use super::*;

    // Where a campaign mission has the same base name, the other types' files are named with their type; the
    // name then finds that file, and the plain name stays the campaign mission
    #[test]
    fn a_hunt_beside_a_campaign_mission_of_its_name_keeps_its_type() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["rm01.mis", "rm01.lwf", "rm01.tht", "yard.tht", "bt02_tht.tht", "bt02_thtmed.mdf"] {
            std::fs::write(dir.path().join(f), "BeginTeams\nEndTeams\n").unwrap();
        }
        let of = |f: &str| name_for(&dir.path().join(f));
        assert_eq!(["rm01.mis", "rm01.lwf", "rm01.tht", "yard.tht", "bt02_tht.tht"].map(of), ["rm01", "rm01.lwf", "rm01.tht", "yard", "bt02_tht"]);
        let found = |n: &str| named_in(dir.path(), n, Difficulty::Medium).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(["rm01.tht", "RM01.LWF", "rm01", "rm02.tht"].map(found), [Some("rm01.tht".into()), Some("rm01.lwf".into()), Some("rm01.mis".to_string()), None]);
    }
}

#[cfg(test)]
mod named_over_roots {
    use super::*;

    fn dir(files: &[&str]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for f in files {
            std::fs::write(d.path().join(f), "BeginTeams\nEndTeams\n").unwrap();
        }
        d
    }

    // A mod with a hunt or lone wolf alone does not take the plain name from the campaign mission under it
    #[test]
    fn a_plain_name_is_the_campaign_mission_of_any_folder_before_a_one_shot_of_any() {
        let (over, base) = (dir(&["rm01.tht", "rm02.lwf", "yard.tht"]), dir(&["rm01.mis", "rm02.mis"]));
        let dirs = [over.path().to_path_buf(), base.path().to_path_buf()];
        let found = |n: &str| named_over(&dirs, n, Difficulty::Medium).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(["rm01", "rm02", "rm01.tht", "yard"].map(found), ["rm01.mis", "rm02.mis", "rm01.tht", "yard.tht"].map(|f| Some(f.to_string())));
        assert_eq!(["mission\\rm01.tht", "rm02.lwf", "yard.tht", "rm01.mis"].map(|f| name_in(&dirs, f)), ["rm01.tht", "rm02.lwf", "yard", "rm01"]);
    }

    #[test]
    fn a_default_plans_name_is_read_with_or_without_quotes() {
        let of = |line: &str| default_plan_name(&format!("a\n{line}\n")).map(str::to_string);
        assert_eq!(of("rm01_lwf.pln\t\t// Default plan file name"), Some("rm01_lwf.pln".into()));
        assert_eq!(of("\"rm02_lwf.pln\"\t// Default Plan"), Some("rm02_lwf.pln".into()));
        assert_eq!([of("\"\" // default plan"), of("none // default plan"), of("// default plan")], [None, None, None]);
    }
}

#[cfg(test)]
mod extraction_heading {
    use super::*;

    // Rogue Spear's first lone wolf file heads the zone's count "Has Extraction Zone"
    #[test]
    fn a_zone_headed_has_extraction_zone_is_read() {
        let l = layout_of("1\t// Has Extraction Zone\n1\t// Entire team must reach extraction zone\n35255.2 32727 30570\n35029.9 32727 30944\n");
        assert!(l.extraction.is_some() && l.extraction_required);
    }
}
