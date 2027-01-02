//! A mission's victory and failure conditions: the file its definition names
//! (`data/mission/VicCond_CL01_HRC.txt`), read into typed conditions, and a tracker that says
//! from what happens in the level which are met, which have failed, and how the mission ends.
//!
//! A file is a list of conditions in order, each starting at one of its header lines
//! (`HUMAN_CLASS_CONDITION TERRORISTS`, `OBJECT_CONDITION`, ...) with its lines under it, and
//! the links between them by number (`COMPLETES 1 0`: when 1 is met, so is 0).
//!
//! How the conditions play, as the files lay it out:
//! - The mission is won when a condition with `RESULT SUCCESS` is met, or when there is a condition
//!   with `RESULT PARTIAL_SUCCESS` that can be met and every one of those is. Being a goal
//!   (`GOAL_TYPE`) only says how a condition is listed.
//! - A condition with `RESULT FAILURE` that comes about loses the mission.
//! - `PREDECESSOR a b`: b cannot be met before a is. `COMPLETES a b`: when a is met, so is b.
//!   `FAILS_CONDITION a b`: when a is met and b is not,
//!   b is marked as failed in the lists. It can still be met and still counts. `DISABLES a b`: when a is met, b can no
//!   longer come about. `TRIGGERS a b`: when a is met, so is b (unless it is disabled).
//! - Older games (`Tracker::verdicts` off) are won by the goals being met, and a goal that is failed
//!   loses them.
//! - Where the file leaves it open we play the likeliest, and say so where it is: see
//!   `Tracker::fire`.

use std::collections::HashSet;
use std::path::Path;

type V3 = [f32; 3];

/// The conditions of a mission that has none of its own: kill every terrorist
pub const KILL_ALL: &str = "HUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION VC_GEN_KILL_ALL_TERRORISTS\nHAS_BEEN_KILLED 1\nNUMBER ALL\nGOAL_TYPE PRIMARY_GOAL\nRESULT SUCCESS\n";

/// Who a human condition is about
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    Terrorists,
    Hostages,
    /// The player's operatives, all teams
    TeamMembers,
}

/// What happens to them
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happening {
    Killed,
    /// Reached the extraction zone
    Extracted,
    /// Every one still alive has reached it
    ExtractedIfAlive,
    Seen,
    /// A team game's bases
    EnemyBase,
    OwnBase,
}

/// How many it takes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    All,
    Any,
    /// At least this many
    AtLeast(u32),
}

impl Count {
    /// Whether `n` of `total` is enough
    pub fn met(self, n: u32, total: u32) -> bool {
        match self {
            Count::All => total > 0 && n >= total,
            Count::Any => n >= 1,
            Count::AtLeast(k) => n >= k,
        }
    }
}

/// Who did it, for casualty counts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Team,
    Enemy,
}

/// What a condition looks for
#[derive(Clone, Debug, PartialEq)]
pub enum Test {
    /// A class of characters, so many of them (`HUMAN_CLASS_CONDITION`)
    Humans { class: Class, happening: Option<Happening>, number: Count },
    /// One character by name (`SPECIFIC_HUMAN_CONDITION`)
    Actor { name: String, happening: Option<Happening> },
    /// An object of the mission used: planted on, disarmed, bugged, switched (`OBJECT_CONDITION`)
    Object { name: String },
    /// A character, by name, within a distance of a place (`ACTOR_LOCATION_CONDITION`)
    ActorAt { name: String, at: V3, within: f32 },
    /// A count of the dead (`TERRORIST_CASUALTY_COUNT`, `HOSTAGE_CASUALTY_COUNT`)
    Casualties { class: Class, threshold: Count, above: bool, by: Option<Who> },
}

/// What kind of objective or failure a condition is, for counting and for the HUD
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// Neutralise the terrorists
    KillTerrorists,
    /// Bring the hostages to the extraction zone
    RescueHostages,
    /// A hostage is killed
    HostageKilled,
    /// The team reaches the extraction zone
    TeamExtraction,
    /// The team is seen
    TeamSeen,
    /// Operatives killed
    TeamKilled,
    /// A named character is killed
    ActorKilled,
    /// A named character (a hostage) reaches the extraction zone
    ActorExtracted,
    /// A named character reaches a place
    ActorAt,
    /// An object is used
    Object,
    /// Terrorists killed, as a failure to avoid (recon) or a count to reach
    TerroristCasualties,
    /// A team game's base reached
    Base,
    /// Anything else
    Other,
}

/// What a condition does to the mission when it comes about
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Verdict {
    Success,
    PartialSuccess,
    Failure,
    #[default]
    NoResult,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cond {
    pub test: Test,
    /// The string table's id of what it says (`VC_GEN_RESCUE_ALL_HOSTAGES`)
    pub description: String,
    /// What it says when it fails the mission
    pub failure_text: Option<String>,
    pub sound: Option<String>,
    /// The seconds it may take from the moment it can be met, when the file times it (`IS_TIMED`, `TIME_LIMIT`)
    pub limit: Option<f32>,
    /// An objective of the mission
    pub primary: bool,
    /// A goal the planning pages list (its GOAL_TYPE is PRIMARY_GOAL or ADDITIONAL_GOAL: not NOT_GOAL,
    /// and none at all reads as NOT_GOAL)
    pub listed: bool,
    pub verdict: Verdict,
    /// The side of a team game it is for
    pub side: Option<u32>,
    /// A hostages' condition with no line saying what happens to them (Take Down's files). The lists take it for
    /// their rescue
    pub unsaid: bool,
}

impl Cond {
    pub fn kind(&self) -> Kind {
        match &self.test {
            Test::Humans { class: Class::Terrorists, happening: Some(Happening::Killed), .. } => Kind::KillTerrorists,
            Test::Humans { class: Class::Hostages, happening: Some(Happening::Killed), .. } => Kind::HostageKilled,
            Test::Humans { class: Class::Hostages, happening: Some(Happening::Extracted | Happening::ExtractedIfAlive), .. } => Kind::RescueHostages,
            Test::Humans { class: Class::TeamMembers, happening: Some(Happening::Extracted | Happening::ExtractedIfAlive), .. } => Kind::TeamExtraction,
            Test::Humans { class: Class::TeamMembers, happening: Some(Happening::Seen), .. } => Kind::TeamSeen,
            Test::Humans { class: Class::TeamMembers, happening: Some(Happening::Killed), .. } => Kind::TeamKilled,
            Test::Humans { happening: Some(Happening::EnemyBase | Happening::OwnBase), .. } => Kind::Base,
            Test::Actor { happening: Some(Happening::Killed), .. } => Kind::ActorKilled,
            Test::Actor { happening: Some(Happening::Extracted | Happening::ExtractedIfAlive), .. } => Kind::ActorExtracted,
            Test::ActorAt { .. } => Kind::ActorAt,
            Test::Object { .. } => Kind::Object,
            Test::Casualties { class: Class::Terrorists, .. } => Kind::TerroristCasualties,
            Test::Casualties { class: Class::Hostages, .. } => Kind::HostageKilled,
            _ => Kind::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Predecessor,
    Completes,
    Fails,
    Disables,
    Triggers,
}

/// `COMPLETES 1 0` and the like: a condition and the one it acts on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub kind: LinkKind,
    pub from: usize,
    pub to: usize,
}

/// A mission's conditions, as the file has them
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VicCond {
    pub conds: Vec<Cond>,
    pub links: Vec<Link>,
    /// What the file says that is not understood: a keyword, or a link to no condition
    pub problems: Vec<String>,
}

/// One condition as its lines are read
#[derive(Default)]
struct Draft {
    header: String,
    class: Option<Class>,
    happening: Option<Happening>,
    number: Option<Count>,
    actor: Option<String>,
    object: Option<String>,
    location: Option<V3>,
    distance: f32,
    threshold: Option<Count>,
    above: bool,
    by: Option<Who>,
    timed: bool,
    limit: Option<f32>,
    description: String,
    failure_text: Option<String>,
    sound: Option<String>,
    primary: bool,
    listed: bool,
    verdict: Verdict,
    side: Option<u32>,
}

fn class_of(word: &str) -> Option<Class> {
    match word.to_ascii_uppercase().as_str() {
        "TERRORISTS" => Some(Class::Terrorists),
        "HOSTAGES" => Some(Class::Hostages),
        "TEAM_MEMBERS" => Some(Class::TeamMembers),
        _ => None,
    }
}

fn count_of(word: &str) -> Option<Count> {
    match word.to_ascii_uppercase().as_str() {
        "ALL" => Some(Count::All),
        "ANY" => Some(Count::Any),
        n => n.parse().ok().map(Count::AtLeast),
    }
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches('"').to_string()
}

impl Draft {
    fn finish(self, problems: &mut Vec<String>) -> Cond {
        let test = match self.header.as_str() {
            "HUMAN_CLASS_CONDITION" => {
                let class = self.class.unwrap_or_else(|| {
                    problems.push("a human class condition with no class".to_string());
                    Class::TeamMembers
                });
                // Take Down's files leave out what happens to hostages: the lists take it for their rescue
                let happening = self.happening.or(match class {
                    Class::Hostages => Some(Happening::Extracted),
                    _ => None,
                });
                Test::Humans { class, happening, number: self.number.unwrap_or(Count::All) }
            }
            "SPECIFIC_HUMAN_CONDITION" => Test::Actor { name: self.actor.unwrap_or_default(), happening: self.happening },
            "OBJECT_CONDITION" => Test::Object { name: self.object.unwrap_or_default() },
            "ACTOR_LOCATION_CONDITION" => Test::ActorAt { name: self.actor.unwrap_or_default(), at: self.location.unwrap_or_default(), within: self.distance },
            "HOSTAGE_CASUALTY_COUNT" => Test::Casualties { class: Class::Hostages, threshold: self.threshold.unwrap_or(Count::Any), above: self.above, by: self.by },
            _ => Test::Casualties { class: Class::Terrorists, threshold: self.threshold.unwrap_or(Count::Any), above: self.above, by: self.by },
        };
        // Nothing is below no threshold, so such a count is met by a link only, like hostages with nothing said
        let countless = matches!(test, Test::Casualties { above: false, .. }) && self.threshold.is_none();
        let unsaid = countless || (self.class == Some(Class::Hostages) && self.happening.is_none());
        Cond { unsaid, test, description: self.description, failure_text: self.failure_text, sound: self.sound, limit: self.timed.then_some(self.limit).flatten(), primary: self.primary, listed: self.listed, verdict: self.verdict, side: self.side }
    }
}

impl VicCond {
    /// The file at `path`
    pub fn read(path: &Path) -> std::io::Result<VicCond> {
        Ok(VicCond::parse(&String::from_utf8_lossy(&crate::gamedata::read(path)?)))
    }

    pub fn parse(text: &str) -> VicCond {
        let mut out = VicCond::default();
        let mut draft: Option<Draft> = None;
        let flush = |draft: &mut Option<Draft>, out: &mut VicCond| {
            if let Some(d) = draft.take() {
                let cond = d.finish(&mut out.problems);
                out.conds.push(cond);
            }
        };
        for raw in text.lines() {
            let line = raw.split("//").next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let (key, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(k, r)| (k, r.trim()));
            let upper = key.to_ascii_uppercase();
            let link = match upper.as_str() {
                "PREDECESSOR" => Some(LinkKind::Predecessor),
                "COMPLETES" => Some(LinkKind::Completes),
                "FAILS_CONDITION" => Some(LinkKind::Fails),
                "DISABLES" => Some(LinkKind::Disables),
                "TRIGGERS" => Some(LinkKind::Triggers),
                _ => None,
            };
            if let Some(kind) = link {
                let n: Vec<usize> = rest.split_whitespace().filter_map(|w| w.parse().ok()).collect();
                match n[..] {
                    [from, to] => out.links.push(Link { kind, from, to }),
                    _ => out.problems.push(format!("a link that is not two numbers: {line}")),
                }
                continue;
            }
            if matches!(upper.as_str(), "HUMAN_CLASS_CONDITION" | "SPECIFIC_HUMAN_CONDITION" | "OBJECT_CONDITION" | "ACTOR_LOCATION_CONDITION" | "TERRORIST_CASUALTY_COUNT" | "HOSTAGE_CASUALTY_COUNT") {
                flush(&mut draft, &mut out);
                draft = Some(Draft { header: upper.clone(), class: class_of(rest), ..Draft::default() });
                continue;
            }
            let Some(d) = draft.as_mut() else {
                out.problems.push(format!("a line outside any condition: {line}"));
                continue;
            };
            let flag = rest.split_whitespace().next() != Some("0");
            match upper.as_str() {
                "DESCRIPTION" => d.description = rest.to_string(),
                "\"FAILURE" => d.failure_text = rest.split_once('"').map(|(_, t)| t.trim().to_string()),
                "SOUND_FILE" => d.sound = Some(rest.to_string()),
                "GOAL_TYPE" => {
                    d.primary = rest.eq_ignore_ascii_case("PRIMARY_GOAL");
                    d.listed = d.primary || rest.eq_ignore_ascii_case("ADDITIONAL_GOAL");
                }
                "RESULT" => {
                    d.verdict = match rest.to_ascii_uppercase().as_str() {
                        "SUCCESS" => Verdict::Success,
                        "PARTIAL_SUCCESS" => Verdict::PartialSuccess,
                        "FAILURE" => Verdict::Failure,
                        _ => Verdict::NoResult,
                    }
                }
                "NUMBER" => d.number = count_of(rest),
                "THRESHOLD" => {
                    d.threshold = count_of(rest);
                    // As the original: ANY and ALL are counts to be reached; a number is one to stay below,
                    // unless the file says it is to be reached
                    d.above |= matches!(d.threshold, Some(Count::Any | Count::All));
                }
                "IS_ABOVE_THRESHOLD" => d.above = flag,
                "KILLED_BY_TEAM" => d.by = flag.then_some(Who::Team),
                "KILLED_BY_ENEMY" => d.by = flag.then_some(Who::Enemy),
                "HAS_BEEN_KILLED" => d.happening = flag.then_some(Happening::Killed),
                "HAS_REACHED_EXTRACTION_ZONE" => d.happening = flag.then_some(Happening::Extracted),
                "HAS_REACHED_EXTRACTION_ZONE_IF_ALIVE" => d.happening = flag.then_some(Happening::ExtractedIfAlive),
                "HAS_BEEN_SEEN" => d.happening = flag.then_some(Happening::Seen),
                "HAS_REACHED_ENEMY_BASE" => d.happening = flag.then_some(Happening::EnemyBase),
                "HAS_REACHED_OWN_BASE" => d.happening = flag.then_some(Happening::OwnBase),
                "ACTOR" => d.actor = Some(unquote(rest)),
                "OBJECT" => d.object = Some(unquote(rest)),
                "LOCATION" => {
                    let v: Vec<f32> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
                    if let [x, y, z] = v[..] {
                        d.location = Some([x, y, z]);
                    }
                }
                "DISTANCE" => d.distance = rest.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0.0),
                "SIDE" => d.side = rest.parse().ok(),
                "IS_TIMED" => d.timed = flag,
                "TIME_LIMIT" => d.limit = rest.parse().ok(),
                // A class named on a line of its own, as the team games' files have it
                "TEAM_MEMBERS" | "TERRORISTS" | "HOSTAGES" => d.class = class_of(&upper),
                _ => out.problems.push(format!("a line not understood: {line}")),
            }
        }
        flush(&mut draft, &mut out);
        let n = out.conds.len();
        for l in out.links.clone() {
            if l.from >= n || l.to >= n {
                out.problems.push(format!("{:?} {} {} names a condition the file does not have ({n})", l.kind, l.from, l.to));
            }
        }
        out
    }

    /// The names of the characters the conditions want to know the place of
    pub fn watched_actors(&self) -> Vec<String> {
        self.conds.iter().filter_map(|c| match &c.test {
            Test::ActorAt { name, .. } => Some(name.clone()),
            _ => None,
        }).collect()
    }
}

/// Where a condition is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not yet
    Pending,
    /// It has come about
    Met,
    /// Something else made it fail, so it cannot be met; or its time ran out. The goal lists also give
    /// this for an unmet goal a `FAILS_CONDITION` link has marked, which can still be met (`Tracker::real_goals`)
    Failed,
    /// Something else made it no longer count
    Disabled,
}

/// How the mission stands
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    #[default]
    Going,
    Complete,
    /// Failed by the condition of this number (or none: the whole team down)
    Failed(Option<usize>),
}

/// What the level looks like to the conditions, as the game finds it each tick
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub terrorists_total: u32,
    pub terrorists_down: u32,
    /// Of those, the ones an operative killed, and the ones who gave up
    pub terrorists_by_team: u32,
    pub hostages_total: u32,
    pub hostages_dead: u32,
    /// Of those, the ones not the team's: by a terrorist's bullet or blast, or by nobody (a fall)
    pub hostages_dead_by_enemy: u32,
    /// Hostages that are out, at the extraction zone alive
    pub hostages_rescued: u32,
    pub team_total: u32,
    pub team_alive: u32,
    /// Operatives alive at the extraction zone
    pub team_extracted: u32,
    /// Whether one of the operatives has been seen: by a terrorist, or in games made now by a hostage too
    pub team_seen: bool,
    /// Characters by name now dead, in lowercase
    pub dead: HashSet<String>,
    /// Characters by name who have reached the extraction zone alive, in lowercase
    pub extracted: HashSet<String>,
    /// Where characters of these names are, for the conditions that watch them
    pub places: Vec<(String, V3)>,
}

/// What the screen says and the narrator reads when something of the mission comes about
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The string table's ids of the first line, joined as they stand
    pub title: [&'static str; 2],
    /// The id of the second line
    pub text: String,
    /// The sound files, played one after the other; an empty name is passed over
    pub sounds: [String; 2],
}

const GOAL_TITLE: [&str; 2] = ["VC_GEN_OBJECTIVE", "VC_GEN_SUCCESS"];
const WON_TITLE: [&str; 2] = ["VC_GEN_MISSION", "VC_GEN_SUCCESS"];
const LOST_TITLE: [&str; 2] = ["VC_GEN_MISSION", "VC_GEN_FAILURE"];
const WON_SOUND: &str = "na_succ.wav";
const LOST_SOUND: &str = "na_fail.wav";
const DEAD_SOUND: &str = "na_dead.wav";
const TEAM_DEAD_TEXT: &str = "VC_GEN_ENTIRE_TEAM_HAS_BEEN_KILLED";

/// Which conditions are met and which are failed, as the level goes on
#[derive(Clone, Debug)]
pub struct Tracker {
    pub file: VicCond,
    pub states: Vec<State>,
    pub outcome: Outcome,
    /// Seconds into the mission each condition came about
    pub met_at: Vec<Option<f32>>,
    /// Whether time limits are kept (`Rules::timed_goals`)
    pub timed: bool,
    /// Whether the mission is decided by the conditions' results (`Rules::mission_verdicts`)
    pub verdicts: bool,
    /// Which unmet conditions a `FAILS_CONDITION` link has marked
    marked: Vec<bool>,
    /// Every winning condition has a link and no `FAILS_CONDITION`: switched off once met they could never win,
    /// so in such a file they are not
    keeps_win: bool,
    /// Under `verdicts`, the conditions switched off: met, with their links done
    off: Vec<bool>,
    /// The conditions whose links have acted
    acted: Vec<bool>,
    /// Made active by a link, though they wait for a predecessor
    woken: Vec<bool>,
    /// Lose the mission while active and not met
    triggered: Vec<bool>,
    /// Met by a link: that stays, whatever the level shows
    linked: Vec<bool>,
    /// Under `verdicts`, the objects worked since the last tick, in lowercase
    worked: Vec<String>,
    /// The objects destroyed, for good
    gone: Vec<String>,
    /// The goal to be won that came about this tick
    fresh: Option<usize>,
    /// Seconds into the mission each timed condition could first be met: its clock runs from then
    since: Vec<Option<f32>>,
    now: f32,
    won: bool,
    lost: Option<usize>,
    notices: Vec<Notice>,
    /// The mission's verdict has been told: nothing is after it
    told: bool,
}

impl Tracker {
    pub fn new(file: VicCond) -> Tracker {
        let n = file.conds.len();
        let done_with = |i: usize| {
            file.links.iter().any(|l| l.from == i) && !file.links.iter().any(|l| l.from == i && l.kind == LinkKind::Fails)
        };
        let keeps_win = (0..n).filter(|&i| matches!(file.conds[i].verdict, Verdict::PartialSuccess | Verdict::Success)).all(done_with);
        Tracker { keeps_win, file, states: vec![State::Pending; n], outcome: Outcome::Going, met_at: vec![None; n], timed: false, verdicts: false, marked: vec![false; n], off: vec![false; n], acted: vec![false; n], woken: vec![false; n], triggered: vec![false; n], linked: vec![false; n], worked: Vec::new(), gone: Vec::new(), fresh: None, since: vec![None; n], now: 0.0, won: false, lost: None, notices: Vec::new(), told: false }
    }

    fn predecessors_met(&self, i: usize) -> bool {
        self.file.links.iter().filter(|l| l.kind == LinkKind::Predecessor && l.to == i).all(|l| self.states.get(l.from) == Some(&State::Met))
    }

    /// Whether what the level shows is what the condition looks for
    fn holds(&self, i: usize, f: &Facts) -> bool {
        // As the original: with nothing said about the hostages there is nothing to look for, and only a link meets it
        if self.verdicts && self.file.conds[i].unsaid {
            return false;
        }
        match &self.file.conds[i].test {
            Test::Humans { class, happening, number } => {
                let (n, total) = match (class, happening) {
                    (Class::Terrorists, Some(Happening::Killed)) => (f.terrorists_down, f.terrorists_total),
                    (Class::Hostages, Some(Happening::Killed)) => (f.hostages_dead, f.hostages_total),
                    (Class::Hostages, Some(Happening::Extracted | Happening::ExtractedIfAlive)) => (f.hostages_rescued, f.hostages_total),
                    (Class::TeamMembers, Some(Happening::Killed)) => (f.team_total - f.team_alive.min(f.team_total), f.team_total),
                    (Class::TeamMembers, Some(Happening::Extracted)) => (f.team_extracted, f.team_total),
                    // Every one still alive: they are the whole
                    (Class::TeamMembers, Some(Happening::ExtractedIfAlive)) => (f.team_extracted, f.team_alive),
                    (Class::TeamMembers, Some(Happening::Seen)) => (u32::from(f.team_seen), 1),
                    _ => return false,
                };
                number.met(n, total)
            }
            Test::Actor { name, happening: Some(Happening::Killed) } => f.dead.contains(&name.to_ascii_lowercase()),
            Test::Actor { name, happening: Some(Happening::Extracted | Happening::ExtractedIfAlive) } => f.extracted.contains(&name.to_ascii_lowercase()),
            Test::ActorAt { name, at, within } => f.places.iter().any(|(who, p)| {
                // Older games take no height
                let height = if self.verdicts { p[1] - at[1] } else { 0.0 };
                who.eq_ignore_ascii_case(name) && ((p[0] - at[0]).powi(2) + height.powi(2) + (p[2] - at[2]).powi(2)).sqrt() <= *within
            }),
            Test::Object { name, .. } => {
                let named = |all: &[String]| all.iter().any(|w| w.eq_ignore_ascii_case(name));
                named(&self.gone) || (self.verdicts && named(&self.worked))
            }
            Test::Casualties { class, threshold, above, by } => {
                // Older games give every terrorist down to the team (they were taken not to shoot each other)
                let n = match (class, by) {
                    (Class::Terrorists, Some(Who::Enemy)) if self.verdicts => f.terrorists_down - f.terrorists_by_team.min(f.terrorists_down),
                    (Class::Terrorists, Some(Who::Enemy)) => 0,
                    (Class::Terrorists, Some(Who::Team)) if self.verdicts => f.terrorists_by_team,
                    (Class::Terrorists, _) => f.terrorists_down,
                    (_, Some(Who::Enemy)) => f.hostages_dead_by_enemy,
                    (_, Some(Who::Team)) => f.hostages_dead - f.hostages_dead_by_enemy.min(f.hostages_dead),
                    (_, None) => f.hostages_dead,
                };
                if self.verdicts && !*above {
                    return n < match threshold {
                        Count::AtLeast(k) => *k,
                        _ => 1,
                    };
                }
                match (threshold, above) {
                    (Count::AtLeast(k), true) if self.verdicts => n >= *k,
                    (Count::AtLeast(k), true) => n > *k,
                    (t, _) => t.met(n, if *class == Class::Terrorists { f.terrorists_total } else { f.hostages_total }),
                }
            }
            _ => false,
        }
    }

    /// Something happens to the mission's object of this name: it is used. The conditions that
    /// look for it, with their predecessors met, come about.
    pub fn object_event(&mut self, name: &str, now: f32) {
        // Under `verdicts` nothing between two ticks decides: the next tick's tests find it
        if self.verdicts {
            self.worked.push(name.to_ascii_lowercase());
            return;
        }
        self.now = now;
        for i in 0..self.states.len() {
            let hit = matches!(&self.file.conds[i].test, Test::Object { name: n, .. } if n.eq_ignore_ascii_case(name));
            if hit && self.states[i] == State::Pending && self.predecessors_met(i) {
                self.fire(i);
            }
        }
        self.start_clocks();
        self.decide();
    }

    /// Whether work on the object of this name waits for the next tick
    #[cfg(test)]
    pub(crate) fn worked_has(&self, name: &str) -> bool {
        self.worked.iter().any(|w| w.eq_ignore_ascii_case(name))
    }

    /// The mission's object of this name is destroyed: the conditions that look for it are met in the first tick they
    /// are looked at
    pub fn object_gone(&mut self, name: &str) {
        self.gone.push(name.to_ascii_lowercase());
    }

    /// Looks at the level, and lets whatever has come about act
    pub fn update(&mut self, f: &Facts, now: f32) -> Outcome {
        self.now = now;
        if self.outcome != Outcome::Going {
            return self.outcome;
        }
        self.start_clocks();
        if self.verdicts {
            self.tick(f);
            return self.outcome;
        }
        loop {
            let next = (0..self.states.len()).find(|&i| self.states[i] == State::Pending && self.predecessors_met(i) && self.holds(i, f));
            match next {
                Some(i) => self.fire(i),
                None => break,
            }
        }
        self.start_clocks();
        self.out_of_time();
        self.decide();
        self.outcome
    }

    /// Whether condition `i` is still looked at under `verdicts`: not switched off, and its turn come
    fn active(&self, i: usize) -> bool {
        !self.off[i] && self.states[i] != State::Disabled && (self.woken[i] || self.predecessors_met(i))
    }

    /// Whether condition `i` is asked anew each tick, met or not: who is in a zone, and a count to stay below
    fn anew(&self, i: usize) -> bool {
        match &self.file.conds[i].test {
            Test::Humans { happening, .. } | Test::Actor { happening, .. } => matches!(happening, Some(Happening::Extracted | Happening::ExtractedIfAlive)),
            Test::Casualties { above, .. } => !above,
            _ => false,
        }
    }

    /// One tick under `verdicts`, as the original: each active condition in the file's order has its own test
    /// and then its links; only then is the one verdict taken
    fn tick(&mut self, f: &Facts) {
        self.fresh = None;
        for i in 0..self.states.len() {
            if !self.active(i) {
                continue;
            }
            if self.states[i] == State::Met && !self.linked[i] && self.anew(i) && !self.holds(i, f) {
                self.states[i] = State::Pending;
            }
            if self.states[i] == State::Pending && self.holds(i, f) {
                self.meet(i);
            }
            if self.states[i] == State::Met && !self.acted[i] {
                self.act(i);
            }
        }
        self.worked.clear();
        self.start_clocks();
        self.verdict();
    }

    fn meet(&mut self, i: usize) {
        self.states[i] = State::Met;
        let first = self.met_at[i].is_none();
        self.met_at[i] = Some(self.now);
        let c = &self.file.conds[i];
        if c.verdict == Verdict::PartialSuccess {
            self.fresh = Some(i);
            if first {
                let (text, sound) = (c.description.clone(), c.sound.clone().unwrap_or_default());
                self.tell(GOAL_TITLE, text, ["".to_string(), sound], false);
            }
        }
    }

    /// The links of condition `i`, met: they act once. It is then done with, unless one of them only marks
    fn act(&mut self, i: usize) {
        self.acted[i] = true;
        let n = self.states.len();
        let of = |kind: LinkKind| self.file.links.iter().filter(move |l| l.from == i && l.to < n && l.kind == kind).map(|l| l.to).collect::<Vec<_>>();
        let (triggers, completes, fails, disables) = (of(LinkKind::Triggers), of(LinkKind::Completes), of(LinkKind::Fails), of(LinkKind::Disables));
        let linked = self.file.links.iter().any(|l| l.from == i);
        for to in triggers {
            if self.states[to] != State::Disabled {
                (self.woken[to], self.triggered[to]) = (true, true);
            }
        }
        for to in completes {
            if self.states[to] != State::Disabled {
                (self.woken[to], self.linked[to]) = (true, true);
                if self.states[to] == State::Pending {
                    self.meet(to);
                }
            }
        }
        for &to in &fails {
            if self.states[to] != State::Met {
                self.marked[to] = true;
            }
        }
        for to in disables {
            self.disable(to);
        }
        self.off[i] = linked && fails.is_empty() && !(self.keeps_win && self.wins(i));
    }

    fn wins(&self, i: usize) -> bool {
        matches!(self.file.conds[i].verdict, Verdict::PartialSuccess | Verdict::Success)
    }

    /// Switches off for good an unmet condition, and what waits for it
    fn disable(&mut self, i: usize) {
        if matches!(self.states[i], State::Met | State::Disabled) {
            return;
        }
        self.states[i] = State::Disabled;
        let n = self.states.len();
        let after: Vec<usize> = self.file.links.iter().filter(|l| l.kind == LinkKind::Predecessor && l.from == i && l.to < n).map(|l| l.to).collect();
        for to in after {
            self.disable(to);
        }
    }

    /// The tick's verdict, from the active conditions in the file's order: a loss beats a win
    fn verdict(&mut self) {
        let (mut won, mut lost) = (None, None);
        for i in 0..self.states.len() {
            if !self.active(i) {
                continue;
            }
            let c = &self.file.conds[i];
            let met = self.states[i] == State::Met;
            let ran_out = self.timed && !met && matches!((c.limit, self.since[i]), (Some(limit), Some(since)) if self.now - since >= limit);
            if ran_out || (self.triggered[i] && !met) || (c.verdict == Verdict::Failure && met) {
                if ran_out {
                    self.states[i] = State::Failed;
                }
                lost = Some(i);
                break;
            }
            if c.verdict == Verdict::Success && met {
                won = won.or(Some(i));
            }
        }
        let told = |i: usize| (self.file.conds[i].description.clone(), self.file.conds[i].sound.clone().unwrap_or_default());
        if let Some(i) = lost {
            let (text, sound) = told(i);
            self.tell(LOST_TITLE, text, [LOST_SOUND.to_string(), sound], true);
            self.outcome = Outcome::Failed(Some(i));
        } else if let Some(i) = won {
            let (text, sound) = told(i);
            self.tell(WON_TITLE, text, [WON_SOUND.to_string(), sound], true);
            self.outcome = Outcome::Complete;
        } else if self.partial_successes_met() {
            // A goal met again after it was told of once is told again, so the win is heard
            if let Some(i) = self.fresh.filter(|_| !self.notices.iter().any(|n| n.title == GOAL_TITLE)) {
                let (text, sound) = told(i);
                self.tell(GOAL_TITLE, text, ["".to_string(), sound], false);
            }
            self.won_by_goals();
        }
    }

    /// The mission is won by its goals: the last goal's notice stays, with the mission's own sound
    fn won_by_goals(&mut self) {
        self.outcome = Outcome::Complete;
        if !self.told {
            if let Some(last) = self.notices.last_mut().filter(|n| n.title == GOAL_TITLE) {
                last.sounds = ["".to_string(), WON_SOUND.to_string()];
                self.told = true;
            }
        }
    }

    /// Starts the clock of each timed condition that has just become one that can be met
    fn start_clocks(&mut self) {
        for i in 0..self.states.len() {
            if self.since[i].is_none() && self.file.conds[i].limit.is_some() && self.states[i] == State::Pending && (self.woken[i] || self.predecessors_met(i)) {
                self.since[i] = Some(self.now);
            }
        }
    }

    /// A timed condition still not met when its time is over loses the mission
    fn out_of_time(&mut self) {
        if !self.timed {
            return;
        }
        for i in 0..self.states.len() {
            let c = &self.file.conds[i];
            let (Some(limit), Some(since)) = (c.limit, self.since[i]) else { continue };
            if self.states[i] == State::Pending && self.now - since >= limit {
                let (text, sound) = (c.description.clone(), c.sound.clone().unwrap_or_default());
                self.states[i] = State::Failed;
                self.lost = self.lost.or(Some(i));
                self.tell(LOST_TITLE, text, [LOST_SOUND.to_string(), sound], true);
            }
        }
    }

    /// A condition has come about: what that does to the mission and to the others
    fn fire(&mut self, i: usize) {
        self.states[i] = State::Met;
        self.met_at[i] = Some(self.now);
        let c = &self.file.conds[i];
        let (text, sound) = (c.description.clone(), c.sound.clone().unwrap_or_default());
        match c.verdict {
            Verdict::PartialSuccess => self.tell(GOAL_TITLE, text, ["".to_string(), sound], false),
            Verdict::Success => self.tell(WON_TITLE, text, [WON_SOUND.to_string(), sound], true),
            Verdict::Failure => self.tell(LOST_TITLE, text, [LOST_SOUND.to_string(), sound], true),
            Verdict::NoResult => {}
        }
        let c = &self.file.conds[i];
        match c.verdict {
            Verdict::Failure => self.lost = self.lost.or(Some(i)),
            Verdict::Success => self.won = true,
            _ => {}
        }
        let primary = c.primary;
        let n = self.states.len();
        let links: Vec<Link> = self.file.links.iter().copied().filter(|l| l.from == i && l.to < n).collect();
        for l in links {
            let to = l.to;
            if self.states[to] != State::Pending {
                continue;
            }
            match l.kind {
                LinkKind::Completes | LinkKind::Triggers => self.fire(to),
                LinkKind::Disables => self.states[to] = State::Disabled,
                LinkKind::Fails => {
                    let target = &self.file.conds[to];
                    if target.primary {
                        self.states[to] = State::Failed;
                        self.lost = self.lost.or(Some(to));
                    } else if !(primary && target.verdict == Verdict::Failure) {
                        // A condition that would fail the mission is done with. But when an objective
                        // met "fails" one of those (met a bug, and being seen no longer counts?) the
                        // files read both ways, and we keep the failure: it is the harder game.
                        self.states[to] = State::Failed;
                    }
                }
                LinkKind::Predecessor => {}
            }
        }
    }

    fn decide(&mut self) {
        if self.outcome != Outcome::Going {
            return;
        }
        let won = self.won || self.goals_met();
        self.outcome = if let Some(i) = self.lost {
            Outcome::Failed(Some(i))
        } else if won {
            Outcome::Complete
        } else {
            Outcome::Going
        };
        // The last goal's notice stays, and the mission's own sound takes the place of the goal's
        if self.outcome == Outcome::Complete && !self.told {
            if let Some(last) = self.notices.last_mut().filter(|n| n.title == GOAL_TITLE) {
                last.sounds = ["".to_string(), WON_SOUND.to_string()];
                self.told = true;
            }
        }
    }

    /// Whether every goal is met, and there is one
    fn goals_met(&self) -> bool {
        let mut goals = (0..self.states.len()).filter(|&i| self.file.conds[i].primary).peekable();
        goals.peek().is_some() && goals.all(|i| self.states[i] == State::Met)
    }

    /// Whether every active `PARTIAL_SUCCESS` condition is met, and there is one
    fn partial_successes_met(&self) -> bool {
        let mut active = (0..self.states.len()).filter(|&i| self.file.conds[i].verdict == Verdict::PartialSuccess && self.active(i)).peekable();
        active.peek().is_some() && active.all(|i| self.states[i] == State::Met)
    }

    /// Raises a notice, unless the mission's verdict has been told or it is over
    fn tell(&mut self, title: [&'static str; 2], text: String, sounds: [String; 2], verdict: bool) {
        if !self.told && self.outcome == Outcome::Going {
            self.told = verdict;
            self.notices.push(Notice { title, text, sounds });
        }
    }

    /// The notices raised since the last call, the oldest first
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// The whole team is down: the mission is lost, whatever the file says
    pub fn team_lost(&mut self) {
        if self.outcome == Outcome::Going {
            self.tell(LOST_TITLE, TEAM_DEAD_TEXT.to_string(), [LOST_SOUND.to_string(), DEAD_SOUND.to_string()], true);
            self.outcome = Outcome::Failed(None);
        }
    }

    /// Where condition `i` stands for the goal lists: unmet with the failed mark, it reads as failed
    fn shown(&self, i: usize) -> State {
        match self.states[i] {
            State::Pending if self.marked[i] => State::Failed,
            s => s,
        }
    }

    /// The objectives, in the file's order, with where each stands
    pub fn goals(&self) -> Vec<(usize, &Cond, State)> {
        self.file.conds.iter().enumerate().filter(|(_, c)| c.primary).map(|(i, c)| (i, c, self.shown(i))).collect()
    }

    /// The goals the planning pages list (objectives and additional goals), in the file's order, with where each stands
    pub fn listed(&self) -> Vec<(usize, &Cond, State)> {
        self.file.conds.iter().enumerate().filter(|(_, c)| c.listed).map(|(i, c)| (i, c, self.shown(i))).collect()
    }

    /// The active conditions that win the mission and are not met, goals or not
    pub fn win_needs(&self) -> Vec<usize> {
        (0..self.states.len())
            .filter(|&i| matches!(self.file.conds[i].verdict, Verdict::PartialSuccess | Verdict::Success))
            .filter(|&i| self.states[i] == State::Pending && self.active(i))
            .collect()
    }

    /// The objectives with where each really stands, for whoever goes to do them: a failed mark is not in it
    pub fn real_goals(&self) -> Vec<(usize, &Cond, State)> {
        self.file.conds.iter().enumerate().filter(|(_, c)| c.primary).map(|(i, c)| (i, c, self.states[i])).collect()
    }

    /// Whether an active condition still waits for the team to be seen
    pub fn waits_to_be_seen(&self) -> bool {
        (0..self.states.len()).any(|i| {
            matches!(self.file.conds[i].test, Test::Humans { happening: Some(Happening::Seen), .. }) && self.states[i] == State::Pending && self.active(i)
        })
    }

    /// The objective to show now: the first not met that can be (its predecessors are met)
    pub fn current(&self) -> Option<&Cond> {
        self.goals().into_iter()
            .find(|&(i, _, _)| self.states[i] == State::Pending && self.predecessors_met(i))
            .map(|(_, c, _)| c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HRC: &str = "// Condition 0: Rescue the hostages\r\nHUMAN_CLASS_CONDITION HOSTAGES\r\nDESCRIPTION VC_GEN_RESCUE_ALL_HOSTAGES\r\n\"FAILURE CONDITION TEXT\" VC_GEN_HOSTAGE_KILLED\r\nSOUND_FILE na_comp.wav\r\n  GOAL_TYPE PRIMARY_GOAL\r\n  HAS_REACHED_EXTRACTION_ZONE 1\r\n  NUMBER ALL\r\n  RESULT PARTIAL_SUCCESS\r\n\r\n// Condition 1\r\nHUMAN_CLASS_CONDITION TERRORISTS\r\nDESCRIPTION VC_GEN_KILL_ALL_TERRORISTS\r\n  HAS_BEEN_KILLED 1\r\n  NUMBER ALL\r\n  RESULT NO_RESULT\r\nCOMPLETES 1 0\r\n\r\n// Condition 2\r\nHUMAN_CLASS_CONDITION HOSTAGES\r\nDESCRIPTION VC_GEN_HOSTAGE_KILLED\r\n  HAS_BEEN_KILLED 1\r\n  NUMBER 1\r\n  RESULT FAILURE\r\nFAILS_CONDITION 2 0\r\n";

    const RECON: &str = "OBJECT_CONDITION\n DESCRIPTION VC_GEN_BUG_PHONE\n OBJECT \"Telephone\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
        HUMAN_CLASS_CONDITION TEAM_MEMBERS\n DESCRIPTION VC_GEN_REACH_EXTRACTION_ZONE\n GOAL_TYPE PRIMARY_GOAL\n HAS_REACHED_EXTRACTION_ZONE 1\n NUMBER ALL\n RESULT PARTIAL_SUCCESS\nPREDECESSOR 0 1\n\
        HUMAN_CLASS_CONDITION TEAM_MEMBERS\n DESCRIPTION VC_GEN_DONT_BE_SEEN\n HAS_BEEN_SEEN 1\n NUMBER ANY\n RESULT FAILURE\nFAILS_CONDITION 2 0\nFAILS_CONDITION 2 1\n\
        TERRORIST_CASUALTY_COUNT\n DESCRIPTION VC_GEN_AVOID_TERRORISTS\n THRESHOLD ANY\n KILLED_BY_TEAM 1\n RESULT FAILURE\nFAILS_CONDITION 3 0\n";

    fn facts() -> Facts {
        Facts { terrorists_total: 4, hostages_total: 2, team_total: 3, team_alive: 3, ..Facts::default() }
    }

    #[test]
    fn a_file_is_read_into_conditions_and_links() {
        let v = VicCond::parse(HRC);
        assert!(v.problems.is_empty(), "{:?}", v.problems);
        assert_eq!(v.conds.iter().map(Cond::kind).collect::<Vec<_>>(), [Kind::RescueHostages, Kind::KillTerrorists, Kind::HostageKilled]);
        assert_eq!(v.conds[0].description, "VC_GEN_RESCUE_ALL_HOSTAGES");
        assert_eq!(v.conds[0].failure_text.as_deref(), Some("VC_GEN_HOSTAGE_KILLED"));
        assert!(v.conds[0].primary && !v.conds[1].primary);
        assert_eq!(v.conds[2].verdict, Verdict::Failure);
        assert_eq!(v.conds[2].test, Test::Humans { class: Class::Hostages, happening: Some(Happening::Killed), number: Count::AtLeast(1) });
        assert_eq!(v.links, [Link { kind: LinkKind::Completes, from: 1, to: 0 }, Link { kind: LinkKind::Fails, from: 2, to: 0 }]);
    }

    #[test]
    fn objects_places_actors_and_times_are_read() {
        let text = "OBJECT_CONDITION\n DESCRIPTION X\n OBJECT \"BombA\"\n IS_TIMED 1\n TIME_LIMIT 30.0\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
            ACTOR_LOCATION_CONDITION\n DESCRIPTION Y\n RESULT FAILURE\n ACTOR \"Bus\"\n LOCATION 10 20.5 30\n DISTANCE 200.0 // cm\n\
            SPECIFIC_HUMAN_CONDITION\n DESCRIPTION Z\n ACTOR ramon\n HAS_BEEN_KILLED 1\n";
        let v = VicCond::parse(text);
        assert!(v.problems.is_empty(), "{:?}", v.problems);
        assert_eq!((&v.conds[0].test, v.conds[0].limit), (&Test::Object { name: "BombA".into() }, Some(30.0)));
        assert_eq!(v.conds[1].test, Test::ActorAt { name: "Bus".into(), at: [10.0, 20.5, 30.0], within: 200.0 });
        assert_eq!(v.conds[2].test, Test::Actor { name: "ramon".into(), happening: Some(Happening::Killed) });
        assert_eq!(v.watched_actors(), ["Bus"]);
    }

    #[test]
    fn a_team_games_class_on_a_line_of_its_own_is_read() {
        let v = VicCond::parse("HUMAN_CLASS_CONDITION\n DESCRIPTION D\n SIDE 1\n RESULT SUCCESS\n GOAL_TYPE PRIMARY_GOAL\n TEAM_MEMBERS\n NUMBER 1\n HAS_REACHED_ENEMY_BASE 1\n");
        assert!(v.problems.is_empty(), "{:?}", v.problems);
        assert_eq!(v.conds[0].kind(), Kind::Base);
        assert_eq!(v.conds[0].side, Some(1));
    }

    #[test]
    fn what_is_not_understood_is_kept() {
        let v = VicCond::parse("OBJECT_CONDITION\n WHATEVER 1\nCOMPLETES 0 5\n");
        assert_eq!(v.problems.len(), 2, "{:?}", v.problems);
    }

    #[test]
    fn killing_every_terrorist_wins_a_hostage_mission_and_a_dead_hostage_loses_it() {
        let mut t = Tracker::new(VicCond::parse(HRC));
        let mut f = facts();
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
        f.terrorists_down = 3;
        assert_eq!(t.update(&f, 2.0), Outcome::Going);
        f.terrorists_down = 4;
        assert_eq!(t.update(&f, 3.0), Outcome::Complete);
        assert_eq!(t.states, [State::Met, State::Met, State::Pending]);
        // The other way: a hostage dies first
        let mut t = Tracker::new(VicCond::parse(HRC));
        f.terrorists_down = 1;
        f.hostages_dead = 1;
        assert_eq!(t.update(&f, 2.0), Outcome::Failed(Some(2)));
        assert_eq!(t.states[0], State::Failed);
    }

    #[test]
    fn rescuing_every_hostage_completes_the_objective() {
        let mut t = Tracker::new(VicCond::parse(HRC));
        let mut f = facts();
        f.hostages_rescued = 1;
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
        f.hostages_rescued = 2;
        assert_eq!(t.update(&f, 2.0), Outcome::Complete);
    }

    #[test]
    fn recon_needs_the_object_then_the_zone_and_is_lost_when_seen() {
        let mut t = Tracker::new(VicCond::parse(RECON));
        let mut f = facts();
        f.team_extracted = 3;
        // The zone first does nothing: its predecessor is not met
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
        assert_eq!(t.current().unwrap().description, "VC_GEN_BUG_PHONE");
        t.object_event("telephone", 2.0);
        assert_eq!(t.states[0], State::Met);
        assert_eq!(t.current().unwrap().description, "VC_GEN_REACH_EXTRACTION_ZONE");
        assert_eq!(t.update(&f, 3.0), Outcome::Complete);
        // Seen before the zone
        let mut t = Tracker::new(VicCond::parse(RECON));
        t.object_event("Telephone", 2.0);
        f.team_extracted = 0;
        f.team_seen = true;
        assert_eq!(t.update(&f, 3.0), Outcome::Failed(Some(2)));
    }

    #[test]
    fn killing_a_terrorist_in_recon_is_a_failure() {
        let mut t = Tracker::new(VicCond::parse(RECON));
        let mut f = facts();
        f.terrorists_down = 1;
        assert_eq!(t.update(&f, 1.0), Outcome::Failed(Some(3)));
    }

    #[test]
    fn an_object_used_out_of_order_does_nothing() {
        let mut t = Tracker::new(VicCond::parse("OBJECT_CONDITION\n DESCRIPTION A\n OBJECT \"Computer\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
            OBJECT_CONDITION\n DESCRIPTION B\n OBJECT \"Bomb\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\nPREDECESSOR 0 1\n"));
        t.object_event("Bomb", 1.0);
        assert_eq!(t.states, [State::Pending, State::Pending]);
        t.object_event("Computer", 2.0);
        t.object_event("Bomb", 3.0);
        assert_eq!(t.outcome, Outcome::Complete);
    }

    #[test]
    fn triggers_and_disables_work_as_the_virus_mission_has_them() {
        // The computer disables the toxin failure; an alarm triggers it
        let text = "OBJECT_CONDITION\n DESCRIPTION C\n OBJECT \"Computer\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
            OBJECT_CONDITION\n DESCRIPTION T\n OBJECT \"Bomb\"\n RESULT FAILURE\n\
            OBJECT_CONDITION\n DESCRIPTION A\n OBJECT \"Alarm\"\n RESULT NO_RESULT\nDISABLES 0 1\nTRIGGERS 2 1\n";
        let mut t = Tracker::new(VicCond::parse(text));
        t.object_event("Alarm", 1.0);
        assert_eq!(t.outcome, Outcome::Failed(Some(1)));
        // With the computer first the toxin no longer counts
        let mut t = Tracker::new(VicCond::parse(text));
        t.object_event("Computer", 1.0);
        t.object_event("Alarm", 2.0);
        assert_eq!(t.outcome, Outcome::Complete);
        assert_eq!(t.states[1], State::Disabled);
    }

    #[test]
    fn a_named_character_killed_or_at_a_place_comes_about() {
        let text = "SPECIFIC_HUMAN_CONDITION\n DESCRIPTION K\n ACTOR Ramon\n HAS_BEEN_KILLED 1\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
            ACTOR_LOCATION_CONDITION\n DESCRIPTION E\n RESULT FAILURE\n ACTOR \"Bus\"\n LOCATION 100 0 100\n DISTANCE 50\nFAILS_CONDITION 1 0\n";
        let mut t = Tracker::new(VicCond::parse(text));
        let mut f = facts();
        f.places.push(("bus".into(), [500.0, 0.0, 100.0]));
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
        f.places[0].1 = [120.0, 0.0, 130.0];
        assert_eq!(t.update(&f, 2.0), Outcome::Failed(Some(1)));
        let mut t = Tracker::new(VicCond::parse(text));
        f.places.clear();
        f.dead.insert("ramon".into());
        assert_eq!(t.update(&f, 1.0), Outcome::Complete);
    }

    #[test]
    fn the_whole_team_down_ends_the_mission() {
        let mut t = Tracker::new(VicCond::parse(HRC));
        t.team_lost();
        assert_eq!(t.outcome, Outcome::Failed(None));
        // And it stays so
        let mut f = facts();
        f.terrorists_down = 4;
        assert_eq!(t.update(&f, 5.0), Outcome::Failed(None));
    }

    #[test]
    fn extraction_of_those_still_alive_counts_the_living() {
        let text = "HUMAN_CLASS_CONDITION TEAM_MEMBERS\n DESCRIPTION R\n GOAL_TYPE PRIMARY_GOAL\n HAS_REACHED_EXTRACTION_ZONE_IF_ALIVE 1\n NUMBER ALL\n RESULT PARTIAL_SUCCESS\n";
        let mut t = Tracker::new(VicCond::parse(text));
        let mut f = Facts { team_total: 4, team_alive: 2, team_extracted: 1, ..Facts::default() };
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
        f.team_extracted = 2;
        assert_eq!(t.update(&f, 2.0), Outcome::Complete);
        // Without "if alive" the dead are missing
        let strict = "HUMAN_CLASS_CONDITION TEAM_MEMBERS\n DESCRIPTION R\n GOAL_TYPE PRIMARY_GOAL\n HAS_REACHED_EXTRACTION_ZONE 1\n NUMBER ALL\n RESULT PARTIAL_SUCCESS\n";
        let mut t = Tracker::new(VicCond::parse(strict));
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
    }

    /// A tracker that keeps the time limits, as games made now do
    fn timed(text: &str) -> Tracker {
        let mut t = Tracker::new(VicCond::parse(text));
        t.timed = true;
        t
    }

    const VIRUS: &str = "OBJECT_CONDITION\n DESCRIPTION C\n OBJECT \"Computer\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
        OBJECT_CONDITION\n DESCRIPTION B\n SOUND_FILE na_toxn.wav\n \"FAILURE CONDITION TEXT\" X\n OBJECT \"BombB\"\n IS_TIMED 1\n TIME_LIMIT 30.0\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\nPREDECESSOR 0 1\n";

    #[test]
    fn the_virus_missions_capsule_must_be_off_thirty_seconds_after_the_console() {
        let Ok(text) = std::fs::read("data/mission/VicCond_CL15_aslMed.txt") else {
            eprintln!("SKIPPED: no data, so CL15's file is not read");
            return;
        };
        let text = String::from_utf8_lossy(&text);
        let bomb_b = VicCond::parse(&text).conds.iter().position(|c| matches!(&c.test, Test::Object { name, .. } if name == "BombB")).expect("BombB");
        let mut t = timed(&text);
        let f = facts();
        t.update(&f, 0.1);
        t.object_event("Computer", 5.0);
        t.take_notices();
        assert_eq!(t.update(&f, 34.9), Outcome::Going);
        assert_eq!(t.update(&f, 35.0), Outcome::Failed(Some(bomb_b)));
        let told = said(&mut t);
        assert_eq!((told.len(), told[0].0.as_str(), told[0].2[0].as_str()), (1, LOST, "na_fail.wav"));
    }

    #[test]
    fn a_capsule_disabled_in_time_stops_its_clock() {
        let mut t = timed(VIRUS);
        let f = facts();
        t.update(&f, 0.1);
        t.object_event("Computer", 5.0);
        assert_eq!(t.update(&f, 34.9), Outcome::Going);
        t.object_event("BombB", 34.9);
        assert_eq!(t.states[1], State::Met);
        assert_eq!(t.update(&f, 400.0), Outcome::Complete);
    }

    #[test]
    fn no_clock_runs_before_the_condition_is_active() {
        let mut t = timed(VIRUS);
        let f = facts();
        t.update(&f, 0.1);
        assert_eq!(t.update(&f, 400.0), Outcome::Going);
        // It starts when the console goes off, however late
        t.object_event("Computer", 500.0);
        assert_eq!(t.update(&f, 529.9), Outcome::Going);
        assert_eq!(t.update(&f, 530.0), Outcome::Failed(Some(1)));
        assert_eq!(t.states[1], State::Failed);
    }

    #[test]
    fn a_timed_condition_with_no_predecessor_counts_from_the_start() {
        let text = "OBJECT_CONDITION\n DESCRIPTION B\n OBJECT \"Bomb\"\n IS_TIMED 1\n TIME_LIMIT 30.0\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n";
        let mut t = timed(text);
        let f = facts();
        assert_eq!(t.update(&f, 0.0), Outcome::Going);
        assert_eq!(t.update(&f, 29.9), Outcome::Going);
        assert_eq!(t.update(&f, 30.0), Outcome::Failed(Some(0)));
    }

    #[test]
    fn without_the_rule_no_time_runs_out() {
        let mut t = Tracker::new(VicCond::parse(VIRUS));
        let f = facts();
        t.update(&f, 0.1);
        t.object_event("Computer", 5.0);
        assert_eq!(t.update(&f, 400.0), Outcome::Going);
    }

    /// The notices raised since the last look: the first line's ids, the second's, the two sounds
    fn said(t: &mut Tracker) -> Vec<(String, String, [String; 2])> {
        t.take_notices().into_iter().map(|n| (n.title.join(" "), n.text, n.sounds)).collect()
    }

    fn line(title: &str, text: &str, first: &str, second: &str) -> (String, String, [String; 2]) {
        (title.to_string(), text.to_string(), [first.to_string(), second.to_string()])
    }

    const GOAL: &str = "VC_GEN_OBJECTIVE VC_GEN_SUCCESS";
    const WON: &str = "VC_GEN_MISSION VC_GEN_SUCCESS";
    const LOST: &str = "VC_GEN_MISSION VC_GEN_FAILURE";

    const THREE: &str = "OBJECT_CONDITION\n DESCRIPTION A\n SOUND_FILE na_comp.wav\n OBJECT \"A\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
        OBJECT_CONDITION\n DESCRIPTION B\n SOUND_FILE na_bars.wav\n OBJECT \"B\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
        HUMAN_CLASS_CONDITION TEAM_MEMBERS\n DESCRIPTION R\n SOUND_FILE na_holt.wav\n GOAL_TYPE PRIMARY_GOAL\n HAS_REACHED_EXTRACTION_ZONE 1\n NUMBER ALL\n RESULT PARTIAL_SUCCESS\n";

    #[test]
    fn each_goal_met_is_told_once_and_the_last_one_has_the_missions_sound() {
        let mut t = Tracker::new(VicCond::parse(THREE));
        t.object_event("A", 1.0);
        assert_eq!(said(&mut t), [line(GOAL, "A", "", "na_comp.wav")]);
        t.object_event("A", 1.5);
        assert!(said(&mut t).is_empty(), "once each");
        t.object_event("B", 2.0);
        assert_eq!(said(&mut t), [line(GOAL, "B", "", "na_bars.wav")]);
        let mut f = facts();
        f.team_extracted = 3;
        assert_eq!(t.update(&f, 3.0), Outcome::Complete);
        assert_eq!(said(&mut t), [line(GOAL, "R", "", "na_succ.wav")]);
    }

    #[test]
    fn a_goal_met_through_another_is_told_once() {
        let mut t = Tracker::new(VicCond::parse(HRC));
        let mut f = facts();
        f.terrorists_down = 4;
        t.update(&f, 1.0);
        t.update(&f, 2.0);
        assert_eq!(said(&mut t), [line(GOAL, "VC_GEN_RESCUE_ALL_HOSTAGES", "", "na_succ.wav")]);
    }

    #[test]
    fn a_condition_that_wins_the_mission_outright_says_so() {
        let mut t = Tracker::new(VicCond::parse(KILL_ALL));
        let mut f = facts();
        f.terrorists_down = 4;
        t.update(&f, 1.0);
        assert_eq!(said(&mut t), [line(WON, "VC_GEN_KILL_ALL_TERRORISTS", "na_succ.wav", "")]);
    }

    #[test]
    fn a_failure_is_told_once_and_nothing_after_it() {
        let text = HRC.replace("DESCRIPTION VC_GEN_HOSTAGE_KILLED\r\n", "DESCRIPTION VC_GEN_HOSTAGE_KILLED\r\nSOUND_FILE na_host.wav\r\n");
        let mut t = Tracker::new(VicCond::parse(&text));
        let mut f = facts();
        f.hostages_dead = 1;
        t.update(&f, 1.0);
        assert_eq!(said(&mut t), [line(LOST, "VC_GEN_HOSTAGE_KILLED", "na_fail.wav", "na_host.wav")]);
        f.terrorists_down = 4;
        t.update(&f, 2.0);
        t.team_lost();
        assert!(said(&mut t).is_empty());
    }

    #[test]
    fn a_goal_met_after_the_mission_is_decided_is_not_told() {
        let mut t = Tracker::new(VicCond::parse(THREE));
        t.team_lost();
        said(&mut t);
        t.object_event("A", 2.0);
        assert!(said(&mut t).is_empty());
    }

    #[test]
    fn the_whole_team_down_is_told_with_its_own_line_and_sound() {
        let mut t = Tracker::new(VicCond::parse(HRC));
        t.team_lost();
        t.team_lost();
        assert_eq!(said(&mut t), [line(LOST, "VC_GEN_ENTIRE_TEAM_HAS_BEEN_KILLED", "na_fail.wav", "na_dead.wav")]);
    }

    // Every narrator file the games' conditions name is in the sounds' language folder, but for the few listed here
    #[test]
    fn every_sound_a_condition_names_is_a_sound_of_the_game_or_is_listed() {
        let (Ok(missions), Ok(sounds)) = (std::fs::read_dir("data/mission"), std::fs::read_dir("data/sound/english")) else {
            eprintln!("SKIPPED: no data, so the conditions' sounds are not checked");
            return;
        };
        let have: HashSet<String> = sounds.flatten().map(|e| e.file_name().to_string_lossy().to_ascii_lowercase()).collect();
        let mut missing = std::collections::BTreeSet::new();
        for e in missions.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.ends_with(".txt") && name.contains("viccond") {
                for c in VicCond::read(&e.path()).unwrap().conds {
                    let sound = c.sound.unwrap_or_default().to_ascii_lowercase();
                    if !sound.is_empty() && !have.contains(&sound) {
                        missing.insert(sound);
                    }
                }
            }
        }
        assert_eq!(missing.into_iter().collect::<Vec<_>>(), ["l_ares.wav", "na_abrt.wav", "none.wav"]);
    }

    #[test]
    fn casualty_conditions_count_who_did_it() {
        let team = "HOSTAGE_CASUALTY_COUNT\n DESCRIPTION T\n KILLED_BY_TEAM 1\n THRESHOLD ANY\n RESULT FAILURE\n";
        let enemy = "HOSTAGE_CASUALTY_COUNT\n DESCRIPTION E\n KILLED_BY_ENEMY 1\n THRESHOLD ANY\n RESULT FAILURE\n";
        let mut f = facts();
        f.hostages_dead = 1;
        f.hostages_dead_by_enemy = 1;
        assert_eq!(Tracker::new(VicCond::parse(team)).update(&f, 1.0), Outcome::Going, "a terrorist's kill is not the team's");
        assert!(matches!(Tracker::new(VicCond::parse(enemy)).update(&f, 1.0), Outcome::Failed(_)));
        f.hostages_dead_by_enemy = 0;
        assert!(matches!(Tracker::new(VicCond::parse(team)).update(&f, 1.0), Outcome::Failed(_)));
        assert_eq!(Tracker::new(VicCond::parse(enemy)).update(&f, 1.0), Outcome::Going);
    }

    #[test]
    fn the_games_own_casualty_conditions_say_who() {
        // Double Bluff's hostage failure for the enemy's kill, and its bravo one for the team's
        let Ok(text) = std::fs::read("data/mission/DoubleBluffVicCond.txt") else { return };
        let v = VicCond::parse(&String::from_utf8_lossy(&text));
        let bys: Vec<Option<Who>> = v.conds.iter().filter_map(|c| match c.test { Test::Casualties { class: Class::Hostages, by, .. } => Some(by), _ => None }).collect();
        assert!(bys.contains(&Some(Who::Enemy)) && bys.contains(&Some(Who::Team)), "{bys:?}");
    }

    // Every condition file of the game reads whole, and the kinds are as many as the files have
    #[test]
    fn every_victory_condition_file_of_the_game_is_read() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        let mut counts: std::collections::BTreeMap<Kind, usize> = Default::default();
        let (mut files, mut bad) = (0, Vec::new());
        let mut seen = HashSet::new();
        for e in dir.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !(name.ends_with(".txt") && name.contains("viccond")) || !seen.insert(name.clone()) {
                continue;
            }
            let v = VicCond::read(&e.path()).unwrap();
            files += 1;
            if !v.problems.is_empty() || v.conds.is_empty() {
                bad.push(format!("{name}: {:?}", v.problems));
            }
            for c in &v.conds {
                *counts.entry(c.kind()).or_default() += 1;
            }
        }
        if files == 0 {
            return;
        }
        println!("{files} files: {counts:?}");
        assert!(bad.is_empty(), "{bad:#?}");
        assert!(files >= 180, "{files} files");
        for kind in [Kind::KillTerrorists, Kind::RescueHostages, Kind::HostageKilled, Kind::TeamExtraction, Kind::TeamSeen, Kind::ActorKilled, Kind::ActorExtracted, Kind::ActorAt, Kind::Object, Kind::TerroristCasualties] {
            assert!(counts.get(&kind).copied().unwrap_or(0) > 0, "no {kind:?}: {counts:?}");
        }
        assert_eq!(counts.get(&Kind::Other), None, "{counts:?}");
    }

    /// A tracker that decides by the conditions' results, as games made now do
    /// The object is used, and the tick after it looks
    fn worked(t: &mut Tracker, name: &str, now: f32) {
        t.object_event(name, now);
        t.update(&facts(), now);
    }

    fn judged(text: &str) -> Tracker {
        let mut t = Tracker::new(VicCond::parse(text));
        t.verdicts = true;
        t
    }

    fn shown(t: &Tracker, i: usize) -> State {
        t.listed().into_iter().find(|g| g.0 == i).map(|g| g.2).expect("a listed goal")
    }

    /// Two goals to be won, only the first of them a primary one, as the mission of hostages has them
    const RESCUE: &str = "HUMAN_CLASS_CONDITION HOSTAGES\n DESCRIPTION H\n GOAL_TYPE PRIMARY_GOAL\n HAS_REACHED_EXTRACTION_ZONE 1\n NUMBER ALL\n RESULT PARTIAL_SUCCESS\n\
        HUMAN_CLASS_CONDITION TERRORISTS\n DESCRIPTION K\n HAS_BEEN_KILLED 1\n NUMBER ALL\n RESULT PARTIAL_SUCCESS\nCOMPLETES 1 0\n";

    #[test]
    fn every_partial_success_is_needed_whether_or_not_it_is_a_goal() {
        for (verdicts, held) in [(true, Outcome::Going), (false, Outcome::Complete)] {
            let mut t = Tracker::new(VicCond::parse(RESCUE));
            t.verdicts = verdicts;
            let mut f = facts();
            (f.hostages_rescued, f.terrorists_down) = (2, 2);
            assert_eq!(t.update(&f, 1.0), held, "verdicts {verdicts}");
        }
        let mut t = judged(RESCUE);
        let mut f = facts();
        f.hostages_rescued = 2;
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
        f.terrorists_down = 4;
        assert_eq!(t.update(&f, 2.0), Outcome::Complete);
        assert_eq!(said(&mut t).last().map(|n| n.2[1].clone()), Some("na_succ.wav".to_string()));
        // The terrorists down and no hostage in the zone: the link meets the other
        let mut t = judged(RESCUE);
        let mut f = facts();
        f.terrorists_down = 4;
        assert_eq!(t.update(&f, 1.0), Outcome::Complete);
    }

    #[test]
    fn take_downs_hostages_with_no_happening_are_met_only_through_a_link() {
        let text = "HUMAN_CLASS_CONDITION HOSTAGES\n DESCRIPTION H\n GOAL_TYPE PRIMARY_GOAL\n NUMBER ALL\n RESULT PARTIAL_SUCCESS\n\
            HUMAN_CLASS_CONDITION TERRORISTS\n DESCRIPTION K\n HAS_BEEN_KILLED 1\n NUMBER ALL\n RESULT SUCCESS\nCOMPLETES 1 0\n";
        let mut f = facts();
        f.hostages_rescued = 2;
        assert_eq!(judged(text).update(&f, 1.0), Outcome::Going);
        assert_eq!(Tracker::new(VicCond::parse(text)).update(&f, 1.0), Outcome::Complete, "older games take it for a rescue");
        let mut older = Tracker::new(VicCond::parse(text));
        older.update(&f, 1.0);
        assert_eq!(older.states[0], State::Met);
        f.terrorists_down = 4;
        let mut t = judged(text);
        assert_eq!(t.update(&f, 2.0), Outcome::Complete);
        assert_eq!(t.states[0], State::Met);
    }

    #[test]
    fn a_primary_goal_with_no_result_wins_nothing() {
        let mut t = judged("OBJECT_CONDITION\n DESCRIPTION A\n OBJECT \"A\"\n GOAL_TYPE PRIMARY_GOAL\n");
        worked(&mut t, "A", 1.0);
        assert_eq!((t.states[0], t.outcome), (State::Met, Outcome::Going));
    }

    #[test]
    fn a_disabled_partial_success_and_one_behind_an_unmet_predecessor_are_not_active() {
        let goal = |n: &str, r: &str| format!("OBJECT_CONDITION\n DESCRIPTION {n}\n OBJECT \"{n}\"\n RESULT {r}\n");
        let mut t = judged(&format!("{}{}DISABLES 0 1\n", goal("A", "PARTIAL_SUCCESS"), goal("B", "PARTIAL_SUCCESS")));
        worked(&mut t, "A", 1.0);
        assert_eq!((t.states[1], t.outcome), (State::Disabled, Outcome::Going), "the one is gone and the other passed over");
        // Met before it was to be disabled, the other stays and wins
        let mut t = judged(&format!("{}{}DISABLES 0 1\n", goal("A", "PARTIAL_SUCCESS"), goal("B", "PARTIAL_SUCCESS")));
        worked(&mut t, "B", 1.0);
        worked(&mut t, "A", 2.0);
        assert_eq!(t.outcome, Outcome::Complete);
        // A file every winning condition of which has such a link keeps its win
        let mut t = judged(&format!("{}{}DISABLES 0 1\n", goal("A", "SUCCESS"), goal("B", "NO_RESULT")));
        worked(&mut t, "A", 1.0);
        assert_eq!(t.outcome, Outcome::Complete);
        let mut t = judged(&format!("{}{}{}PREDECESSOR 1 2\n", goal("A", "PARTIAL_SUCCESS"), goal("B", "NO_RESULT"), goal("C", "PARTIAL_SUCCESS")));
        worked(&mut t, "A", 1.0);
        assert_eq!(t.outcome, Outcome::Complete);
        // Behind a goal just met it is active at once
        let mut t = judged(&format!("{}{}PREDECESSOR 0 1\n", goal("A", "PARTIAL_SUCCESS"), goal("B", "PARTIAL_SUCCESS")));
        worked(&mut t, "A", 1.0);
        assert_eq!(t.outcome, Outcome::Going);
    }

    /// Two goals, the first marking the second as failed, as the recon with a bomb and a console has it
    const MARKS: &str = "OBJECT_CONDITION\n DESCRIPTION P\n OBJECT \"Painting\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
        OBJECT_CONDITION\n DESCRIPTION C\n OBJECT \"Console\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\nFAILS_CONDITION 0 1\n";

    #[test]
    fn a_failing_link_marks_a_goal_and_loses_nothing() {
        let mut t = judged(MARKS);
        worked(&mut t, "Painting", 1.0);
        assert_eq!(t.outcome, Outcome::Going);
        assert_eq!(shown(&t, 1), State::Failed);
        assert_eq!(t.goals()[1].2, State::Failed);
        assert_eq!(t.current().map(|c| c.description.as_str()), Some("C"), "it can still be met");
        assert_eq!(said(&mut t), [line(GOAL, "P", "", "")], "the mark is not told");
        worked(&mut t, "Console", 2.0);
        assert_eq!((shown(&t, 1), t.outcome), (State::Met, Outcome::Complete));
        // Met before the other, it takes no mark
        let mut t = judged(MARKS);
        worked(&mut t, "Console", 1.0);
        worked(&mut t, "Painting", 2.0);
        assert_eq!((shown(&t, 1), t.outcome), (State::Met, Outcome::Complete));
        // Older games: the goal is failed and the mission with it
        let mut t = Tracker::new(VicCond::parse(MARKS));
        worked(&mut t, "Painting", 1.0);
        assert_eq!(t.outcome, Outcome::Failed(Some(1)));
    }

    #[test]
    fn a_marked_condition_that_is_no_goal_still_counts() {
        let text = "OBJECT_CONDITION\n DESCRIPTION A\n OBJECT \"A\"\n\
            OBJECT_CONDITION\n DESCRIPTION F\n OBJECT \"F\"\n RESULT FAILURE\nFAILS_CONDITION 0 1\n";
        let mut t = judged(text);
        worked(&mut t, "A", 1.0);
        worked(&mut t, "F", 2.0);
        assert_eq!(t.outcome, Outcome::Failed(Some(1)));
    }

    #[test]
    fn a_count_above_the_threshold_is_met_at_it() {
        let text = "TERRORIST_CASUALTY_COUNT\n DESCRIPTION T\n THRESHOLD 3\n IS_ABOVE_THRESHOLD 1\n KILLED_BY_TEAM 1\n RESULT SUCCESS\n";
        for (verdicts, at_three) in [(true, Outcome::Complete), (false, Outcome::Going)] {
            let mut t = Tracker::new(VicCond::parse(text));
            t.verdicts = verdicts;
            let mut f = facts();
            (f.terrorists_down, f.terrorists_by_team) = (2, 2);
            assert_eq!(t.update(&f, 1.0), Outcome::Going);
            (f.terrorists_down, f.terrorists_by_team) = (3, 3);
            assert_eq!(t.update(&f, 2.0), at_three, "verdicts {verdicts}");
        }
    }

    #[test]
    fn a_terrorist_counts_as_the_teams_only_when_the_team_brought_him_down() {
        let team = "TERRORIST_CASUALTY_COUNT\n DESCRIPTION T\n THRESHOLD ANY\n KILLED_BY_TEAM 1\n RESULT FAILURE\n";
        let mut f = facts();
        (f.terrorists_down, f.terrorists_by_team) = (1, 0);
        assert_eq!(judged(team).update(&f, 1.0), Outcome::Going);
        // Killing them all goes on counting everyone who is down
        f.terrorists_down = 4;
        assert_eq!(judged(KILL_ALL).update(&f, 1.0), Outcome::Complete);
        f.terrorists_by_team = 1;
        assert!(matches!(judged(team).update(&f, 1.0), Outcome::Failed(_)));
    }

    fn mission(name: &str) -> Option<String> {
        let text = std::fs::read(format!("data/mission/{name}")).ok();
        if text.is_none() {
            eprintln!("SKIPPED: no data, so {name} is not read");
        }
        text.map(|t| String::from_utf8_lossy(&t).into_owned())
    }

    #[test]
    fn black_stars_hostages_in_the_zone_do_not_win_it_with_terrorists_up() {
        let Some(text) = mission("VicCond_CL14_hrc.txt") else { return };
        let mut f = facts();
        f.hostages_rescued = 2;
        f.terrorists_down = 2;
        let mut t = judged(&text);
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
        f.terrorists_down = 4;
        assert_eq!(t.update(&f, 2.0), Outcome::Complete);
        f.hostages_rescued = 0;
        assert_eq!(judged(&text).update(&f, 1.0), Outcome::Complete);
        f.hostages_dead = 1;
        f.terrorists_down = 0;
        assert!(matches!(judged(&text).update(&f, 1.0), Outcome::Failed(_)), "a dead hostage loses it");
    }

    #[test]
    fn the_recon_with_the_painting_is_not_lost_by_doing_the_painting_first() {
        let Some(text) = mission("VicCond_BT08_RCN.txt") else { return };
        let mut t = judged(&text);
        let mut f = facts();
        f.team_extracted = 3;
        t.update(&f, 0.5);
        t.object_event("painting", 1.0);
        assert_eq!(t.update(&f, 1.5), Outcome::Going);
        t.object_event("security", 2.0);
        t.object_event("phone", 3.0);
        assert_eq!(t.update(&f, 4.0), Outcome::Complete, "{:?}", t.states);
    }

    /// Every condition file under data/, each with all its goals met one by one in the file's order: which of them
    /// come to another end by the results than by the primary goals
    #[test]
    fn meeting_every_goal_in_turn_ends_each_mission_as_before_but_for_those_listed() {
        fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                let name = e.file_name().to_string_lossy().to_lowercase();
                if p.is_dir() {
                    walk(&p, out);
                } else if name.ends_with(".txt") && name.contains("viccond") {
                    out.push(p);
                }
            }
        }
        // Which goal decided it, and how
        fn end(file: &VicCond, verdicts: bool) -> Option<(usize, Outcome)> {
            let mut t = Tracker::new(file.clone());
            t.verdicts = verdicts;
            loop {
                let mut moved = false;
                for i in 0..t.states.len() {
                    // One that nothing but a link meets is left to the link
                    let by_link = verdicts && t.file.conds[i].unsaid;
                    if t.file.conds[i].listed && !by_link && t.states[i] == State::Pending && t.predecessors_met(i) && !t.off[i] {
                        if verdicts {
                            t.fresh = None;
                            t.meet(i);
                            t.act(i);
                            t.verdict();
                        } else {
                            t.fire(i);
                            t.decide();
                        }
                        moved = true;
                        if t.outcome != Outcome::Going {
                            return Some((i, t.outcome));
                        }
                    }
                }
                if !moved {
                    return None;
                }
            }
        }
        let mut files = Vec::new();
        walk(Path::new("data"), &mut files);
        if files.is_empty() {
            eprintln!("SKIPPED: no data, so no mission's end is compared");
            return;
        }
        files.sort();
        let mut changed = std::collections::BTreeSet::new();
        for p in &files {
            let file = VicCond::read(p).unwrap();
            let (old, new) = (end(&file, false), end(&file, true));
            if old != new {
                let name = p.file_name().unwrap().to_string_lossy().to_ascii_lowercase();
                println!("CHANGED {}: {old:?} -> {new:?}", p.display());
                changed.insert(name);
            }
        }
        println!("{} files", files.len());
        // M14 and its hostage rescue: the hostages out no longer win it with terrorists up. Take Down's TM06 and
        // TM08: their hostages say nothing of what happens to them, so only the kill of all the terrorists meets them
        let listed = ["viccond_cl14_hrc.txt", "viccond_cl14_mis.txt", "viccond_tm06_hrc.txt", "viccond_tm06_mis.txt", "viccond_tm08_hrc.txt", "viccond_tm08_mis.txt"];
        assert_eq!(changed.iter().filter(|n| !listed.contains(&n.as_str())).collect::<Vec<_>>(), Vec::<&String>::new());
        assert!(changed.contains("viccond_cl14_hrc.txt"), "{changed:?}");
    }

    const DEADLY: &str = "OBJECT_CONDITION\n DESCRIPTION CAPSULE\n OBJECT \"Capsule\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\n\
        HOSTAGE_CASUALTY_COUNT\n DESCRIPTION DEAD\n THRESHOLD ANY\n RESULT FAILURE\n";

    #[test]
    fn an_object_only_records_and_the_tick_takes_one_verdict() {
        let mut t = judged(DEADLY);
        t.object_event("capsule", 1.0);
        assert_eq!((t.outcome, t.states[0]), (Outcome::Going, State::Pending), "nothing between ticks decides");
        let f = Facts { hostages_dead: 1, ..facts() };
        assert_eq!(t.update(&f, 1.0), Outcome::Failed(Some(1)), "a loss beats a win of the same tick");
        // Alone, the capsule wins on the tick; and it is not kept for a later one
        let mut t = judged(DEADLY);
        t.object_event("Capsule", 1.0);
        assert_eq!(t.update(&facts(), 1.0), Outcome::Complete);
    }

    #[test]
    fn links_act_in_the_files_order_and_disabling_leaves_a_met_one_alone() {
        let kill_all = "HUMAN_CLASS_CONDITION TERRORISTS\n DESCRIPTION K\n HAS_BEEN_KILLED 1\n NUMBER ALL\n RESULT SUCCESS\n";
        let death = "SPECIFIC_HUMAN_CONDITION\n DESCRIPTION A\n ACTOR boss\n HAS_BEEN_KILLED 1\n";
        let mut f = facts();
        f.terrorists_down = 4;
        f.dead.insert("boss".into());
        let mut t = judged(&format!("{death}{kill_all}DISABLES 0 1\n"));
        assert_eq!(t.update(&f, 1.0), Outcome::Going, "disabled before its test");
        assert_eq!(t.states[1], State::Disabled);
        let mut t = judged(&format!("{kill_all}{death}DISABLES 1 0\n"));
        assert_eq!(t.update(&f, 1.0), Outcome::Complete, "met before the link acted");
    }

    /// Three object conditions: A, B behind the unworked C, and C
    fn linked(link: &str, b: &str) -> Tracker {
        judged(&format!("OBJECT_CONDITION\n DESCRIPTION A\n OBJECT \"A\"\n\
            OBJECT_CONDITION\n DESCRIPTION B\n OBJECT \"B\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT {b}\n\
            OBJECT_CONDITION\n DESCRIPTION C\n OBJECT \"C\"\n RESULT PARTIAL_SUCCESS\nPREDECESSOR 2 1\n{link}\n"))
    }

    #[test]
    fn a_link_reaches_a_target_that_waits_for_a_predecessor() {
        let mut t = linked("COMPLETES 0 1", "PARTIAL_SUCCESS");
        t.object_event("A", 1.0);
        t.update(&facts(), 1.0);
        assert_eq!(t.states[1], State::Met);
        // Triggered and not met, it loses the mission
        let mut t = linked("TRIGGERS 0 1", "NO_RESULT");
        t.object_event("A", 1.0);
        assert_eq!(t.update(&facts(), 1.0), Outcome::Failed(Some(1)));
        // Switched off before, it is out of a link's reach, and so is what waits for it
        let mut t = linked("DISABLES 0 2\nCOMPLETES 2 1", "PARTIAL_SUCCESS");
        t.object_event("A", 1.0);
        t.object_event("C", 1.0);
        t.update(&facts(), 1.0);
        assert_eq!((t.states[1], t.states[2]), (State::Disabled, State::Disabled));
    }

    #[test]
    fn a_met_condition_with_links_is_passed_over_unless_it_marks_a_failure() {
        let fail = "OBJECT_CONDITION\n DESCRIPTION F\n OBJECT \"F\"\n RESULT FAILURE\n\
            OBJECT_CONDITION\n DESCRIPTION G\n OBJECT \"G\"\n RESULT PARTIAL_SUCCESS\n";
        for (link, out) in [("DISABLES 0 1", false), ("DISABLES 0 1\nFAILS_CONDITION 0 1", true), ("", true)] {
            let mut t = judged(&format!("{fail}{link}\n"));
            t.object_event("F", 1.0);
            assert_eq!(matches!(t.update(&facts(), 1.0), Outcome::Failed(_)), out, "{link}");
        }
    }

    #[test]
    fn the_zone_is_counted_anew_and_what_a_link_completed_stays() {
        let mut t = judged(RECON);
        let mut f = facts();
        f.team_extracted = 3;
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
        // The team is not yet behind the phone's extraction: bug it, having left
        t.object_event("Telephone", 2.0);
        f.team_extracted = 3;
        assert_eq!(t.update(&f, 2.0), Outcome::Complete, "in the zone now");
        let two = "OBJECT_CONDITION\n DESCRIPTION A\n OBJECT \"A\"\n RESULT PARTIAL_SUCCESS\n\
            HUMAN_CLASS_CONDITION TEAM_MEMBERS\n DESCRIPTION OUT\n GOAL_TYPE PRIMARY_GOAL\n HAS_REACHED_EXTRACTION_ZONE 1\n NUMBER ALL\n RESULT PARTIAL_SUCCESS\n";
        let mut t = judged(two);
        t.update(&f, 1.0);
        assert_eq!(t.states[1], State::Met);
        f.team_extracted = 2;
        t.object_event("A", 2.0);
        assert_eq!(t.update(&f, 2.0), Outcome::Going, "a man has left");
        assert_eq!(t.states[1], State::Pending);
        t.take_notices();
        f.team_extracted = 3;
        assert_eq!(t.update(&f, 3.0), Outcome::Complete);
        assert_eq!(said(&mut t), [line(GOAL, "OUT", "", "na_succ.wav")], "the win is still told");
        let mut t = judged(&format!("{two}COMPLETES 0 1\n"));
        t.object_event("A", 1.0);
        f.team_extracted = 0;
        assert_eq!(t.update(&f, 1.0), Outcome::Complete, "a link's completion stays");
    }

    #[test]
    fn a_place_is_measured_in_three_dimensions_and_kept() {
        let text = "ACTOR_LOCATION_CONDITION\n DESCRIPTION Y\n RESULT FAILURE\n ACTOR \"Bus\"\n LOCATION 0 0 0\n DISTANCE 200\n";
        let at = |y: f32| Facts { places: vec![("bus".into(), [0.0, y, 0.0])], ..facts() };
        assert_eq!(judged(text).update(&at(500.0), 1.0), Outcome::Going, "far above the point");
        assert_eq!(Tracker::new(VicCond::parse(text)).update(&at(500.0), 1.0), Outcome::Failed(Some(0)), "older games take no height");
        let mut t = judged(text);
        assert_eq!(t.update(&at(100.0), 1.0), Outcome::Failed(Some(0)));
        t.update(&at(500.0), 2.0);
        assert_eq!(t.states[0], State::Met);
    }

    #[test]
    fn a_count_that_is_not_above_its_threshold_is_met_while_below_it() {
        let text = |lines: &str| format!("TERRORIST_CASUALTY_COUNT\n DESCRIPTION T\n {lines}\n RESULT NO_RESULT\nOBJECT_CONDITION\n DESCRIPTION A\n OBJECT \"A\"\n RESULT PARTIAL_SUCCESS\n");
        let state = |lines: &str, down: u32| {
            let mut t = judged(&text(lines));
            t.update(&Facts { terrorists_down: down, ..facts() }, 1.0);
            t.states[0]
        };
        assert_eq!((state("THRESHOLD 2", 1), state("THRESHOLD 2", 2)), (State::Met, State::Pending));
        assert_eq!((state("THRESHOLD 2\n IS_ABOVE_THRESHOLD 1", 1), state("THRESHOLD 2\n IS_ABOVE_THRESHOLD 1", 2)), (State::Pending, State::Met));
        // ANY says at or above by itself
        assert_eq!((state("THRESHOLD ANY", 0), state("THRESHOLD ANY", 1)), (State::Pending, State::Met));
        assert_eq!(state("", 1), State::Pending, "no threshold, and nothing is below none");
        let mut t = judged(&text("THRESHOLD 2"));
        t.update(&facts(), 1.0);
        t.update(&Facts { terrorists_down: 2, ..facts() }, 2.0);
        assert_eq!(t.states[0], State::Pending, "no longer below");
    }

    #[test]
    fn terrorists_the_team_did_not_kill_are_counted_for_the_enemy() {
        let text = "TERRORIST_CASUALTY_COUNT\n DESCRIPTION T\n THRESHOLD ANY\n KILLED_BY_ENEMY 1\n RESULT FAILURE\n";
        let f = Facts { terrorists_down: 2, terrorists_by_team: 2, ..facts() };
        assert_eq!(judged(text).update(&f, 1.0), Outcome::Going);
        let f = Facts { terrorists_down: 2, terrorists_by_team: 1, ..facts() };
        assert_eq!(judged(text).update(&f, 1.0), Outcome::Failed(Some(0)));
    }

    #[test]
    fn the_notice_is_the_final_verdicts() {
        let text = "HUMAN_CLASS_CONDITION TERRORISTS\n DESCRIPTION K\n HAS_BEEN_KILLED 1\n NUMBER ALL\n RESULT SUCCESS\n\
            HOSTAGE_CASUALTY_COUNT\n DESCRIPTION DEAD\n THRESHOLD ANY\n RESULT FAILURE\n";
        let mut t = judged(text);
        t.update(&Facts { terrorists_down: 4, hostages_dead: 1, ..facts() }, 1.0);
        assert_eq!(said(&mut t), [line(LOST, "DEAD", "na_fail.wav", "")]);
    }

    #[test]
    fn what_the_win_still_needs_is_named_goal_or_not() {
        let mut t = judged(RESCUE);
        t.update(&Facts { hostages_rescued: 2, ..facts() }, 1.0);
        assert_eq!(t.win_needs(), [1]);
    }

    #[test]
    fn a_marked_goal_keeps_its_real_state_for_whoever_does_the_job() {
        let mut t = linked("FAILS_CONDITION 0 1", "PARTIAL_SUCCESS");
        t.object_event("C", 1.0);
        t.object_event("A", 1.0);
        t.update(&facts(), 1.0);
        assert_eq!(shown(&t, 1), State::Failed);
        assert_eq!(t.real_goals()[0].2, State::Pending);
    }

    #[test]
    fn the_virus_missions_last_capsule_does_not_outrun_a_dead_civilian() {
        let Some(text) = mission("VicCond_CL15_aslHard.txt") else { return };
        for (civilian, won) in [(0, true), (1, false)] {
            let mut t = judged(&text);
            let objects: Vec<String> = t.file.conds.iter().filter_map(|c| match &c.test {
                Test::Object { name } if c.verdict == Verdict::PartialSuccess => Some(name.clone()),
                _ => None,
            }).collect();
            for (k, name) in objects.iter().enumerate() {
                t.object_event(name, k as f32);
                let f = Facts { hostages_dead: if k + 1 == objects.len() { civilian } else { 0 }, ..facts() };
                t.update(&f, k as f32);
            }
            assert_eq!(t.outcome == Outcome::Complete, won, "{:?}", t.states);
        }
    }

    #[test]
    fn a_visit_to_the_zone_does_not_win_the_recon_after_the_team_has_left() {
        let Some(text) = mission("VicCond_RM11_RCN.txt") else { return };
        let mut t = judged(&text);
        let mut f = facts();
        t.object_event("Library Phone", 1.0);
        f.team_extracted = 3;
        assert_eq!(t.update(&f, 1.0), Outcome::Going);
        f.team_extracted = 0;
        t.object_event("Upstairs Phone", 2.0);
        assert_eq!(t.update(&f, 2.0), Outcome::Going, "{:?}", t.states);
        f.team_extracted = 3;
        assert_eq!(t.update(&f, 3.0), Outcome::Complete);
    }
}
