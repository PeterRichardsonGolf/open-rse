//! A mission's victory and failure conditions: the file its definition names
//! (`data/mission/VicCond_CL01_HRC.txt`), read into typed conditions, and a tracker that says
//! from what happens in the level which are met, which have failed, and how the mission ends.
//!
//! A file is a list of conditions in order, each starting at one of its header lines
//! (`HUMAN_CLASS_CONDITION TERRORISTS`, `OBJECT_CONDITION`, ...) with its lines under it, and
//! the links between them by number (`COMPLETES 1 0`: when 1 is met, so is 0).
//!
//! How the conditions play, as the files lay it out:
//! - A condition that is a goal (`GOAL_TYPE PRIMARY_GOAL`) is an objective: the mission is won
//!   when all of them are met, or when a condition with `RESULT SUCCESS` is.
//! - A condition with `RESULT FAILURE` that comes about loses the mission. A goal that is failed
//!   (`FAILS_CONDITION`) loses it too.
//! - `PREDECESSOR a b`: b cannot be met before a is. `COMPLETES a b`: when a is met, so is b.
//!   `FAILS_CONDITION a b`: when a is met, b is failed. `DISABLES a b`: when a is met, b can no
//!   longer come about. `TRIGGERS a b`: when a is met, so is b (unless it is disabled).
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
    /// An object of the mission used: planted on, disarmed, bugged, switched (`OBJECT_CONDITION`),
    /// and the seconds it takes when it says (`IS_TIMED`, `TIME_LIMIT`)
    Object { name: String, secs: Option<f32> },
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
    /// An objective of the mission
    pub primary: bool,
    /// A goal the planning pages list (its GOAL_TYPE is PRIMARY_GOAL or ADDITIONAL_GOAL: not NOT_GOAL,
    /// and none at all reads as NOT_GOAL)
    pub listed: bool,
    pub verdict: Verdict,
    /// The side of a team game it is for
    pub side: Option<u32>,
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
                // Take Down's files leave out what happens to hostages: they are rescued
                let happening = self.happening.or(match class {
                    Class::Hostages => Some(Happening::Extracted),
                    _ => None,
                });
                Test::Humans { class, happening, number: self.number.unwrap_or(Count::All) }
            }
            "SPECIFIC_HUMAN_CONDITION" => Test::Actor { name: self.actor.unwrap_or_default(), happening: self.happening },
            "OBJECT_CONDITION" => Test::Object { name: self.object.unwrap_or_default(), secs: self.timed.then_some(self.limit).flatten() },
            "ACTOR_LOCATION_CONDITION" => Test::ActorAt { name: self.actor.unwrap_or_default(), at: self.location.unwrap_or_default(), within: self.distance },
            "HOSTAGE_CASUALTY_COUNT" => Test::Casualties { class: Class::Hostages, threshold: self.threshold.unwrap_or(Count::Any), above: self.above, by: self.by },
            _ => Test::Casualties { class: Class::Terrorists, threshold: self.threshold.unwrap_or(Count::Any), above: self.above, by: self.by },
        };
        Cond { test, description: self.description, failure_text: self.failure_text, sound: self.sound, primary: self.primary, listed: self.listed, verdict: self.verdict, side: self.side }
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
                "THRESHOLD" => d.threshold = count_of(rest),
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
    /// Something else made it fail, so it cannot be met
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
    pub hostages_total: u32,
    pub hostages_dead: u32,
    /// Of those, the ones a terrorist's bullet felled (the rest fell to the team, or to the level)
    pub hostages_dead_by_enemy: u32,
    /// Hostages that are out, at the extraction zone alive
    pub hostages_rescued: u32,
    pub team_total: u32,
    pub team_alive: u32,
    /// Operatives alive at the extraction zone
    pub team_extracted: u32,
    /// Whether a terrorist has seen one of the operatives
    pub team_seen: bool,
    /// Characters by name now dead, in lowercase
    pub dead: HashSet<String>,
    /// Characters by name who have reached the extraction zone alive, in lowercase
    pub extracted: HashSet<String>,
    /// Where characters of these names are, for the conditions that watch them
    pub places: Vec<(String, V3)>,
}

/// Which conditions are met and which are failed, as the level goes on
#[derive(Clone, Debug)]
pub struct Tracker {
    pub file: VicCond,
    pub states: Vec<State>,
    pub outcome: Outcome,
    /// Seconds into the mission each condition came about
    pub met_at: Vec<Option<f32>>,
    now: f32,
    won: bool,
    lost: Option<usize>,
}

impl Tracker {
    pub fn new(file: VicCond) -> Tracker {
        let n = file.conds.len();
        Tracker { file, states: vec![State::Pending; n], outcome: Outcome::Going, met_at: vec![None; n], now: 0.0, won: false, lost: None }
    }

    fn predecessors_met(&self, i: usize) -> bool {
        self.file.links.iter().filter(|l| l.kind == LinkKind::Predecessor && l.to == i).all(|l| self.states.get(l.from) == Some(&State::Met))
    }

    /// Whether what the level shows is what the condition looks for
    fn holds(&self, i: usize, f: &Facts) -> bool {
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
                who.eq_ignore_ascii_case(name) && ((p[0] - at[0]).powi(2) + (p[2] - at[2]).powi(2)).sqrt() <= *within
            }),
            Test::Casualties { class, threshold, above, by } => {
                // Terrorists fall to the team (they do not shoot each other); a hostage to either
                let n = match (class, by) {
                    (Class::Terrorists, Some(Who::Enemy)) => 0,
                    (Class::Terrorists, _) => f.terrorists_down,
                    (_, Some(Who::Enemy)) => f.hostages_dead_by_enemy,
                    (_, Some(Who::Team)) => f.hostages_dead - f.hostages_dead_by_enemy.min(f.hostages_dead),
                    (_, None) => f.hostages_dead,
                };
                match (threshold, above) {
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
        self.now = now;
        for i in 0..self.states.len() {
            let hit = matches!(&self.file.conds[i].test, Test::Object { name: n, .. } if n.eq_ignore_ascii_case(name));
            if hit && self.states[i] == State::Pending && self.predecessors_met(i) {
                self.fire(i);
            }
        }
        self.decide();
    }

    /// Looks at the level, and lets whatever has come about act
    pub fn update(&mut self, f: &Facts, now: f32) -> Outcome {
        self.now = now;
        if self.outcome != Outcome::Going {
            return self.outcome;
        }
        loop {
            let next = (0..self.states.len()).find(|&i| self.states[i] == State::Pending && self.predecessors_met(i) && self.holds(i, f));
            match next {
                Some(i) => self.fire(i),
                None => break,
            }
        }
        self.decide();
        self.outcome
    }

    /// A condition has come about: what that does to the mission and to the others
    fn fire(&mut self, i: usize) {
        self.states[i] = State::Met;
        self.met_at[i] = Some(self.now);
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
        let goals: Vec<usize> = (0..self.states.len()).filter(|&i| self.file.conds[i].primary).collect();
        self.outcome = if let Some(i) = self.lost {
            Outcome::Failed(Some(i))
        } else if self.won || (!goals.is_empty() && goals.iter().all(|&i| self.states[i] == State::Met)) {
            Outcome::Complete
        } else {
            Outcome::Going
        };
    }

    /// The whole team is down: the mission is lost, whatever the file says
    pub fn team_lost(&mut self) {
        if self.outcome == Outcome::Going {
            self.outcome = Outcome::Failed(None);
        }
    }

    /// The objectives, in the file's order, with where each stands
    pub fn goals(&self) -> Vec<(usize, &Cond, State)> {
        self.file.conds.iter().enumerate().filter(|(_, c)| c.primary).map(|(i, c)| (i, c, self.states[i])).collect()
    }

    /// The goals the planning pages list (objectives and additional goals), in the file's order, with where each stands
    pub fn listed(&self) -> Vec<(usize, &Cond, State)> {
        self.file.conds.iter().enumerate().filter(|(_, c)| c.listed).map(|(i, c)| (i, c, self.states[i])).collect()
    }

    /// The objective to show now: the first not met that can be (its predecessors are met)
    pub fn current(&self) -> Option<&Cond> {
        self.goals().into_iter()
            .find(|&(i, _, s)| s == State::Pending && self.predecessors_met(i))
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
        assert_eq!(v.conds[0].test, Test::Object { name: "BombA".into(), secs: Some(30.0) });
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

    // `TIME_LIMIT` is read (a condition stores IS_TIMED and the limit)
    // but what the original does with it is not worked out yet, so it changes nothing
    #[test]
    fn a_timed_objects_limit_is_read_and_not_acted_on_until_the_original_is_known() {
        let Ok(text) = std::fs::read("data/mission/VicCond_CL15_aslMed.txt") else { return };
        let v = VicCond::parse(&String::from_utf8_lossy(&text));
        let bomb_b = v.conds.iter().position(|c| matches!(&c.test, Test::Object { name, secs: Some(s) } if name == "BombB" && *s == 30.0)).expect("BombB is timed");
        let mut t = Tracker::new(v);
        let f = facts();
        t.update(&f, 1.0);
        t.object_event("Computer", 5.0);
        t.update(&f, 5.1);
        t.update(&f, 400.0);
        t.object_event("BombB", 401.0);
        assert_eq!(t.states[bomb_b], State::Met, "no deadline");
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
}
