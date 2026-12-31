//! The PLAN tab's checks: what in a plan will not work, read from the plan, the men and their kits,
//! the mission and the level worker's answers. They do not play the mission, and none of them
//! stops PLAY.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::plan_worker::{Answer, DoorAt, Kind, Request, Throw, Why};
use crate::equipment::{ChargeKind, Class, ItemKind};
use crate::mission::{Layout, Zone};
use crate::objectives::{Test, VicCond};
use crate::plan::orders::{Check, Kept, Order, PlanDoc, PlanPoint, PointId, Target, Trigger, What};
use crate::plan::steps::Grenade;
use crate::plan::Member;
use crate::shell::plan_map::ReconMarker;

type V3 = [f32; 3];

/// Said under the list
pub const NOTE: &str = "These checks read the plan and the map. They do not play the mission.";

/// What a team's men carry
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Carried {
    pub men: usize,
    pub flashbangs: u32,
    pub frags: u32,
    pub charges: u32,
    /// Some file of an item was found nowhere: what is not counted may still be carried
    pub unread: bool,
}

/// A kit file through the data path, a mod's before the one in data/
pub fn kit_file(dp: &crate::datapath::DataPath, file: &str) -> Option<std::path::PathBuf> {
    dp.find(&format!("kit/{}", file.to_ascii_lowercase()))
}

/// What each team carries: its men's kit items, each read from its own file
pub fn carried_from(dp: &crate::datapath::DataPath, members: &[Member]) -> [Carried; 4] {
    let find = |file: &str| kit_file(dp, file);
    let mut out = [Carried::default(); 4];
    for man in members {
        let Some(team) = usize::try_from(man.team).ok().and_then(|t| out.get_mut(t)) else { continue };
        team.men += 1;
        for (file, count) in &man.equipment {
            let Some(path) = find(file) else {
                // "none" is an empty place, not an item
                team.unread |= !file.to_ascii_lowercase().starts_with("none");
                continue;
            };
            let Some(dir) = path.parent() else { continue };
            let one = [(file.clone(), *count)];
            for (def, n) in crate::equipment::read_grenades(dir, &one) {
                // Smoke goes off as a frag does: the two are told apart by name
                if def.class == Class::Flashbang {
                    team.flashbangs += n;
                } else if def.name.eq_ignore_ascii_case(&crate::equipment::GrenadeDef::frag().name) {
                    team.frags += n;
                }
            }
            for (def, n) in crate::equipment::read_items(dir, &one) {
                if def.kind == ItemKind::Charge(ChargeKind::Breaching) {
                    team.charges += n;
                }
            }
        }
    }
    out
}

/// How far a frag's blast reaches, from the game's explosion table
pub fn frag_reach(ecm: &crate::ecm::Ecm, modern_handling: bool) -> f32 {
    // Under modern handling a hand frag reaches as a real one does
    if modern_handling {
        return crate::sim::frag_reach_meters() * crate::grenade::UNITS_PER_METER;
    }
    ecm.explosion(&crate::equipment::GrenadeDef::frag().explosion).map_or(0.0, |class| {
        let chart = class.zone.kill_range.max(class.zone.stun_range);
        // The chart is tried only within the blast radius, where the table gives one
        let metres = if class.blast_radius > 0.0 { chart.min(class.blast_radius) } else { chart };
        metres * crate::grenade::UNITS_PER_METER
    })
}

/// An object a goal of the mission needs used
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub action: String,
    pub name: String,
}

/// The objects the listed goals of `conditions` need used
pub fn needed(layout: &Layout, conditions: &VicCond) -> Vec<Need> {
    conditions.conds.iter().filter(|c| c.listed).filter_map(|c| {
        let Test::Object { name, .. } = &c.test else { return None };
        let object = layout.objects.iter().find(|o| o.name.eq_ignore_ascii_case(name))?;
        Some(Need { action: object.action.clone(), name: object.name.clone() })
    }).collect()
}

/// A goal sign the planning map shows, and the room it stands in
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoalSign {
    pub title: String,
    pub room: u32,
}

/// The goal signs among the map's recon groups (vehicles are in no room)
pub fn goal_signs(groups: &[Vec<ReconMarker>; 3], room_of: &dyn Fn(V3) -> Option<u32>) -> Vec<GoalSign> {
    groups.iter().flatten().filter(|m| m.primary && !m.vehicle).filter_map(|m| {
        let room = room_of(*m.points.first()?)?;
        Some(GoalSign { title: m.title.clone(), room })
    }).collect()
}

/// What the level worker has answered. A question's id is made from what it asks, so an answer
/// never stands for a point that has moved since
#[derive(Debug, Default)]
pub struct Answers {
    broken: HashSet<u64>,
    doors: HashMap<u64, Vec<DoorAt>>,
    throws: HashMap<u64, Result<Throw, Why>>,
    /// The legs last asked about
    asked: Option<u64>,
}

impl Answers {
    pub fn take(&mut self, answer: &Answer) {
        match answer {
            Answer::Check(broken) => self.broken = broken.iter().map(|b| b.0).collect(),
            Answer::Doors { id, doors } => {
                self.doors.insert(*id, doors.clone());
            }
            Answer::Throw { id, result } => {
                self.throws.insert(*id, result.clone());
            }
            // A single leg is the page's own, asked while it edits
            Answer::Leg { .. } => {}
        }
    }

    /// The answer for a throw from `from` at `spot` of the grenade of action `kind`, once it has come
    pub fn throw(&self, from: V3, spot: V3, kind: u8) -> Option<&Result<Throw, Why>> {
        self.throws.get(&throw_id(from, spot, if kind == 1 { Grenade::Flashbang } else { Grenade::FragGrenade }))
    }

    /// What to ask next: at most one question of each kind, none of a kind still pending
    pub fn next(&mut self, doc: &PlanDoc, pending: impl Fn(Kind) -> bool) -> Vec<Request> {
        let mut out = Vec::new();
        let legs: Vec<(u64, V3, V3)> = doc.routes.iter().flat_map(|r| waypoints(&r.points).windows(2).map(|w| (leg_id(w[0].at, w[1].at), w[0].at, w[1].at)).collect::<Vec<_>>()).collect();
        let all = key(&legs.iter().flat_map(|l| l.0.to_le_bytes()).collect::<Vec<_>>());
        if !pending(Kind::Check) && self.asked != Some(all) && !legs.is_empty() {
            self.asked = Some(all);
            out.push(Request::Check(legs));
        }
        let points = || doc.routes.iter().flat_map(|r| &r.points);
        if !pending(Kind::Throw) {
            let throw = points().flat_map(|p| known(p).filter_map(|o| spot_throw(o).map(|(spot, kind)| (throw_id(p.at, spot, kind), p.at, spot, kind))))
                .find(|t| !self.throws.contains_key(&t.0));
            out.extend(throw.map(|(id, from, spot, kind)| Request::Throw { id, from, spot, kind }));
        }
        if !pending(Kind::Doors) {
            let door = points().filter(|p| known(p).any(needs_door)).map(|p| (door_id(p.at), p.at)).find(|d| !self.doors.contains_key(&d.0));
            out.extend(door.map(|(id, from)| Request::Doors { id, from }));
        }
        out
    }
}

/// The points that stand on the one before them: told, and no problem
pub fn on_one_spot(doc: &PlanDoc) -> usize {
    doc.routes.iter().map(|r| waypoints(&r.points).windows(2).filter(|w| w[0].at == w[1].at).count()).sum()
}

/// What the checks read
pub struct Input<'a> {
    pub doc: &'a PlanDoc,
    /// The teams' names, by team number
    pub names: [&'a str; 4],
    pub teams: [Carried; 4],
    /// Whether a point is in a start zone; always true when the mission has none
    pub start_zone: &'a dyn Fn(V3) -> bool,
    pub needs: &'a [Need],
    pub signs: &'a [GoalSign],
    pub room_of: &'a dyn Fn(V3) -> Option<u32>,
    /// The extraction zone, only when a main goal needs it
    pub extraction: Option<Zone>,
    /// `frag_reach`
    pub frag_reach: f32,
    pub answers: &'a Answers,
}

/// What pressing an item does
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Goes to the item's team and point
    Go,
    /// Chooses the item's team
    Team,
    /// Lists the orders that lost their point (`PlanDoc::lost`)
    Lost,
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub words: String,
    pub team: Option<u32>,
    pub point: Option<PointId>,
    pub press: Press,
}

pub fn checks(input: &Input) -> Vec<Item> {
    let doc = input.doc;
    let name = |team: u32| input.names.get(team as usize).copied().unwrap_or("?");
    let men = |team: u32| input.teams.get(team as usize).map_or(0, |t| t.men);
    let mut out = Vec::new();
    let item = |words: String, team: u32, point: PointId| Item { words, team: Some(team), point: Some(point), press: Press::Go };
    let team_item = |words: String, team: u32| Item { words, team: Some(team), point: None, press: Press::Team };
    let mission = |words: String| Item { words, team: None, point: None, press: Press::Nothing };
    // Every placed point, as (team, its number on the team's route, point)
    let points: Vec<(u32, usize, &PlanPoint)> = doc.routes.iter().flat_map(|r| waypoints(&r.points).into_iter().enumerate().map(|(n, p)| (r.team, n + 1, p))).collect();

    for team in 0..input.teams.len() as u32 {
        let routed = points.iter().any(|p| p.0 == team);
        if men(team) > 0 && !routed {
            out.push(team_item(format!("{} has men but no route", name(team)), team));
        } else if men(team) == 0 && routed {
            out.push(team_item(format!("{} has a route but no men", name(team)), team));
        }
    }
    for &(team, _, p) in points.iter().filter(|p| p.1 == 1) {
        if !(input.start_zone)(p.at) {
            out.push(item(format!("{} starts outside the start zone", name(team)), team, p.id));
        }
    }
    let legs = || points.windows(2).filter(|w| w[0].0 == w[1].0);
    for w in legs() {
        let (team, n, p) = w[1];
        if input.answers.broken.contains(&leg_id(w[0].2.at, p.at)) {
            out.push(item(format!("No way leads from {0} {1} to {0} {n}", name(team), w[0].1), team, p.id));
        }
    }
    let throws = || points.iter().flat_map(|&(team, n, p)| known(p).filter_map(move |o| {
        let (spot, kind) = spot_throw(o)?;
        let answer = input.answers.throws.get(&throw_id(p.at, spot, kind))?;
        Some((team, n, p, kind, answer))
    }));
    for (team, n, p, _, answer) in throws() {
        if answer.is_err() {
            out.push(item(format!("{} {n} cannot throw to that spot", name(team)), team, p.id));
        }
    }
    for (team, n, p, kind, answer) in throws() {
        let Ok(throw) = answer else { continue };
        let apart = (0..3).map(|k| (throw.lands[k] - p.at[k]).powi(2)).sum::<f32>().sqrt();
        if kind == Grenade::FragGrenade && throw.exposed && apart < input.frag_reach {
            out.push(item(format!("{0} {n}'s frag would hurt {0}", name(team)), team, p.id));
        }
    }
    for &(team, n, p) in &points {
        let Some(doors) = input.answers.doors.get(&door_id(p.at)) else { continue };
        for o in known(p).filter(|o| needs_door(o)) {
            let there = doors.iter().any(|d| !d.automatic && match o.target {
                // As the mission takes it: the point may have been moved away from it
                Target::Door(at) => (0..3).all(|k| (d.at[k] - at[k]).abs() < 1.0) && crate::sim::squad::team::step_reaches(at, p.at).is_some(),
                _ => true,
            });
            if !there {
                let what = match o.what {
                    What::Flashbang => "for its flashbang",
                    What::Frag => "for its frag",
                    What::OpenDoor => "to open",
                    _ => "to breach",
                };
                out.push(item(format!("{} {n} has no door {what}", name(team)), team, p.id));
            }
        }
    }
    for &(team, n, p) in &points {
        if known(p).any(|o| matches!(o.what, What::Snipe | What::Cover) && !matches!(o.target, Target::Spot(_))) {
            out.push(item(format!("{} {n} has no direction to watch", name(team)), team, p.id));
        }
    }
    for &(team, n, p) in &points {
        if men(team) == 0 {
            continue;
        }
        let has = input.teams[team as usize];
        for o in known(p) {
            let short = match o.what {
                What::Breach if has.charges == 0 && !has.unread => "breaches a door, but nobody carries a charge",
                What::Flashbang if has.flashbangs == 0 && !has.unread => "throws a flashbang, but nobody carries one",
                What::Frag if has.frags == 0 && !has.unread => "throws a frag, but nobody carries one",
                _ => continue,
            };
            out.push(item(format!("{} {n} {short}", name(team)), team, p.id));
        }
    }

    let found = doc.checks();
    let spot = |team: u32, point: PointId| points.iter().find(|p| p.0 == team && p.2.id == point).map_or_else(|| name(team).to_string(), |p| format!("{} {}", name(team), p.1));
    for check in &found {
        let Check::Circle(at) = check else { continue };
        let Some(&(team, point)) = at.first() else { continue };
        let named: Vec<String> = at.iter().map(|&(t, p)| spot(t, p)).collect();
        let words = match named.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last} wait for each other", rest.join(", ")),
            _ => format!("{} waits for itself", named[0]),
        };
        out.push(item(words, team, point));
    }
    // A wait for a team with no men, which the data alone cannot see
    let mut unmanned = Vec::new();
    for &(team, n, p) in &points {
        for t in known(p).flat_map(|o| [Some(o.start), o.end]).flatten() {
            if let Trigger::After { team: named, .. } = t {
                if men(named) == 0 {
                    unmanned.push((team, p.id));
                    out.push(item(format!("{} {n} waits for {}, which has no men", name(team), name(named)), team, p.id));
                }
            }
        }
    }
    for check in &found {
        let Check::Missing { team, point, .. } = *check else { continue };
        if !unmanned.contains(&(team, point)) {
            out.push(item(format!("{} waits for a point that is not there", spot(team, point)), team, point));
        }
    }

    // A meeting point of one team only is waited at for no one
    for n in 1..=crate::plan::holds::MOST_MEET {
        let mut at: Vec<(u32, PointId)> = points.iter().filter(|p| meets_of(p.2).any(|m| m == n)).map(|p| (p.0, p.2.id)).collect();
        let first = at.first().copied();
        at.dedup_by_key(|p| p.0);
        if let (Some((team, point)), 1) = (first, at.len()) {
            out.push(item(format!("Only {} waits at meeting point {n}", name(team)), team, point));
        }
    }
    for &(team, n, p) in &points {
        for t in known(p).flat_map(|o| [Some(o.start), o.end]).flatten() {
            let what = match t {
                Trigger::Seconds(s) if !(1..=crate::plan::holds::MOST_SECONDS).contains(&s) => "time",
                Trigger::Clear { seconds } if !(1..=crate::plan::holds::MOST_SECONDS).contains(&seconds) => "quiet time",
                _ => continue,
            };
            out.push(item(format!("{} {n}: the {what} is not 1 to {} s", name(team), crate::plan::holds::MOST_SECONDS), team, p.id));
        }
    }

    for need in input.needs {
        let told = points.iter().flat_map(|p| known(p.2)).any(|o| o.what == What::Object && matches!(&o.target, Target::Object(t) if t.eq_ignore_ascii_case(&need.name)));
        if !told {
            let (verb, thing) = need.action.split_once(' ').unwrap_or((&need.action, "object"));
            let words = mission(format!("No team is told to {} the {}", verb.to_lowercase(), thing.to_lowercase()));
            // Two bombs are one line
            if !out.contains(&words) {
                out.push(words);
            }
        }
    }
    for (title, teams) in reached(doc, input.signs, input.room_of) {
        if teams.is_empty() {
            out.push(mission(format!("No route enters {title}'s room")));
        }
    }
    if let Some(zone) = input.extraction {
        // The height is not asked: the zone covers every floor, as a start zone does
        let inside = |p: V3| [0, 2].iter().all(|&k| p[k] >= zone.min[k] && p[k] <= zone.max[k]);
        if !doc.routes.iter().filter_map(|r| waypoints(&r.points).last().copied()).any(|p| inside(p.at)) {
            out.push(mission("No route ends in the extraction zone".to_string()));
        }
    }
    match doc.lost.len() {
        0 => {}
        n => {
            let words = if n == 1 { "1 order lost its point".to_string() } else { format!("{n} orders lost their point") };
            out.push(Item { words, team: None, point: None, press: Press::Lost });
        }
    }
    if doc.odd > 0 {
        out.push(mission(format!("{} cannot be edited here", orders(doc.odd))));
    }
    out
}

/// "1 order", "3 orders"
fn orders(n: usize) -> String {
    format!("{n} order{}", if n == 1 { "" } else { "s" })
}

fn waypoints(points: &[PlanPoint]) -> Vec<&PlanPoint> {
    points.iter().filter(|p| !p.route).collect()
}

/// The point's orders this version knows
fn known(p: &PlanPoint) -> impl Iterator<Item = &Order> {
    p.orders.iter().filter_map(|k| match k {
        Kept::Known(o) => Some(o),
        Kept::Unknown { .. } => None,
    })
}

/// Where a throw at a spot goes, and of what
fn spot_throw(o: &Order) -> Option<(V3, Grenade)> {
    let Target::Spot(spot) = o.target else { return None };
    match o.what {
        What::Flashbang => Some((spot, Grenade::Flashbang)),
        What::Frag => Some((spot, Grenade::FragGrenade)),
        _ => None,
    }
}

/// Whether an order is worked through a door
fn needs_door(o: &Order) -> bool {
    matches!(o.what, What::Breach | What::OpenDoor) || (matches!(o.what, What::Flashbang | What::Frag) && !matches!(o.target, Target::Spot(_)))
}

fn key(bytes: &[u8]) -> u64 {
    crate::buildid::fnv(&[bytes])
}

fn places(points: &[V3]) -> Vec<u8> {
    points.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
}

fn leg_id(from: V3, to: V3) -> u64 {
    key(&places(&[from, to]))
}

fn door_id(from: V3) -> u64 {
    key(&places(&[from]))
}

fn throw_id(from: V3, spot: V3, kind: Grenade) -> u64 {
    let mut bytes = places(&[from, spot]);
    bytes.push(u8::from(kind == Grenade::Flashbang));
    key(&bytes)
}

/// Who waits for which go code, a line for each code in use: "A: Blue 4, Red 6"
pub fn waiting(doc: &PlanDoc, names: [&str; 4]) -> Vec<String> {
    let mut codes: [Vec<String>; 4] = Default::default();
    for r in &doc.routes {
        for (n, p) in waypoints(&r.points).into_iter().enumerate() {
            for c in codes_of(p) {
                if let Some(line) = codes.get_mut(usize::from(c)) {
                    line.push(format!("{} {}", names.get(r.team as usize).copied().unwrap_or("?"), n + 1));
                }
            }
        }
    }
    let mut meets: std::collections::BTreeMap<u8, Vec<String>> = Default::default();
    for r in &doc.routes {
        for (n, p) in waypoints(&r.points).into_iter().enumerate() {
            for m in meets_of(p) {
                meets.entry(m).or_default().push(format!("{} {}", names.get(r.team as usize).copied().unwrap_or("?"), n + 1));
            }
        }
    }
    codes.iter().zip(["A", "B", "C", "D"]).filter(|c| !c.0.is_empty()).map(|(at, letter)| format!("{letter}: {}", at.join(", ")))
        .chain(meets.iter().map(|(m, at)| format!("Meet {m}: {}", at.join(", ")))).collect()
}

/// The meeting points a point waits for
fn meets_of(p: &PlanPoint) -> impl Iterator<Item = u8> + '_ {
    known(p).flat_map(|o| [Some(o.start), o.end]).filter_map(|t| match t {
        Some(Trigger::Meet(n)) => Some(n),
        _ => None,
    })
}

/// The go codes a point waits for
fn codes_of(p: &PlanPoint) -> impl Iterator<Item = u8> + '_ {
    known(p).flat_map(|o| [Some(o.start), o.end]).filter_map(|t| match t {
        Some(Trigger::GoCode(c)) => Some(c),
        _ => None,
    })
}

/// A team's number of points and of go codes it waits for
pub fn team_counts(doc: &PlanDoc, team: u32) -> (usize, usize) {
    let points = doc.route(team).map(waypoints).unwrap_or_default();
    let codes: HashSet<u8> = points.iter().flat_map(|p| codes_of(p)).collect();
    (points.len(), codes.len())
}

/// Each goal sign with the teams whose route enters its room
pub fn reached(doc: &PlanDoc, signs: &[GoalSign], room_of: &dyn Fn(V3) -> Option<u32>) -> Vec<(String, Vec<u32>)> {
    // Every point of a route, the ones between the placed points too: a route may only pass through
    let rooms: Vec<(u32, HashSet<u32>)> = doc.routes.iter().map(|r| (r.team, r.points.iter().filter_map(|p| room_of(p.at)).collect())).collect();
    signs.iter().map(|s| (s.title.clone(), rooms.iter().filter(|r| r.1.contains(&s.room)).map(|r| r.0).collect())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::orders::tests::{order, plan};
    use crate::plan::orders::Lost;

    const NAMES: [&str; 4] = ["Blue", "Red", "Green", "Gold"];
    const FULL: Carried = Carried { men: 4, flashbangs: 3, frags: 3, charges: 3, unread: false };

    struct Scene {
        doc: PlanDoc,
        teams: [Carried; 4],
        needs: Vec<Need>,
        signs: Vec<GoalSign>,
        extraction: Option<Zone>,
        answers: Answers,
    }

    /// Two teams of four with a route each, and nothing wrong. A room is 100 units of x
    fn scene() -> Scene {
        let doc = PlanDoc::from_plan(plan(&[(0, "MoveTo 0 0 0 0\nMoveTo 100 0 0 0\nMoveTo 200 0 0 0"), (1, "MoveTo 0 0 50 0\nMoveTo 100 0 50 0")]));
        let none = Carried::default();
        Scene { doc, teams: [FULL, FULL, none, none], needs: Vec::new(), signs: Vec::new(), extraction: None, answers: Answers::default() }
    }

    fn room(p: V3) -> Option<u32> {
        Some((p[0] / 100.0) as u32)
    }

    fn zone(p: V3) -> bool {
        p[0] < 50.0
    }

    fn items(s: &Scene) -> Vec<Item> {
        checks(&Input { doc: &s.doc, names: NAMES, teams: s.teams, start_zone: &zone, needs: &s.needs, signs: &s.signs, room_of: &room, extraction: s.extraction, frag_reach: 500.0, answers: &s.answers })
    }

    fn words(s: &Scene) -> Vec<String> {
        items(s).into_iter().map(|i| i.words).collect()
    }

    fn give(s: &mut Scene, team: u32, k: usize, o: Order) {
        s.doc.edit(team, |p| p[k].orders.push(Kept::Known(o)));
    }

    fn breach() -> Order {
        order(What::Breach, Target::None, Trigger::Now, None)
    }

    fn frag_at(spot: V3) -> Order {
        order(What::Frag, Target::Spot(spot), Trigger::Now, None)
    }

    /// Answer every question as `f` says, until none is left
    fn answer(s: &mut Scene, f: impl Fn(&Request) -> Answer) {
        for _ in 0..100 {
            let asked = s.answers.next(&s.doc, |_| false);
            if asked.is_empty() {
                return;
            }
            for r in &asked {
                s.answers.take(&f(r));
            }
        }
        panic!("asked without end");
    }

    fn thrown(lands: V3, exposed: bool) -> Result<Throw, Why> {
        Ok(Throw { path: Vec::new(), lands, miss: 0.0, door: None, exposed })
    }

    fn door(at: V3, automatic: bool) -> DoorAt {
        DoorAt { door: 0, at, walk: 1.0, locked: false, automatic }
    }

    fn level(r: &Request) -> Answer {
        match r {
            Request::Check(_) => Answer::Check(Vec::new()),
            Request::Leg { id, to, .. } => Answer::Leg { id: *id, result: Ok(super::super::plan_worker::Leg { to: *to, way: Vec::new() }) },
            Request::Doors { id, from } => Answer::Doors { id: *id, doors: vec![door(*from, false)] },
            Request::Throw { id, spot, .. } => Answer::Throw { id: *id, result: thrown(*spot, false) },
        }
    }

    #[test]
    fn a_plan_with_nothing_wrong_has_no_items() {
        let mut s = scene();
        answer(&mut s, level);
        assert_eq!(items(&s), []);
    }

    #[test]
    fn a_team_with_men_and_no_route_and_one_with_a_route_and_no_men() {
        let mut s = scene();
        s.teams = [FULL, Carried::default(), FULL, Carried::default()];
        let got = items(&s);
        assert_eq!(got, [
            Item { words: "Red has a route but no men".into(), team: Some(1), point: None, press: Press::Team },
            Item { words: "Green has men but no route".into(), team: Some(2), point: None, press: Press::Team },
        ]);
    }

    #[test]
    fn a_first_point_outside_the_start_zone() {
        let mut s = scene();
        s.doc.edit(1, |p| p[0].at = [60.0, 0.0, 50.0]);
        assert_eq!(items(&s), [Item { words: "Red starts outside the start zone".into(), team: Some(1), point: Some(4), press: Press::Go }]);
    }

    #[test]
    fn a_broken_leg_is_named_by_its_two_points_until_a_point_moves() {
        let mut s = scene();
        answer(&mut s, |r| match r {
            Request::Check(legs) => Answer::Check(vec![(legs.iter().find(|l| l.2 == [200.0, 0.0, 0.0]).unwrap().0, Why::NoWay)]),
            r => level(r),
        });
        assert_eq!(items(&s), [Item { words: "No way leads from Blue 2 to Blue 3".into(), team: Some(0), point: Some(3), press: Press::Go }]);
        // Moved: the old answer says nothing of the new leg, and the legs are asked again
        s.doc.edit(0, |p| p[2].at = [210.0, 0.0, 0.0]);
        assert_eq!(items(&s), []);
        assert!(matches!(s.answers.next(&s.doc, |_| false).as_slice(), [Request::Check(_)]));
        assert_eq!(s.answers.next(&s.doc, |_| false), [], "asked once");
    }

    #[test]
    fn nothing_is_asked_of_a_kind_still_pending() {
        let mut s = scene();
        give(&mut s, 0, 1, breach());
        give(&mut s, 0, 1, frag_at([150.0, 0.0, 0.0]));
        give(&mut s, 0, 2, frag_at([250.0, 0.0, 0.0]));
        assert_eq!(s.answers.next(&s.doc, |k| k == Kind::Check || k == Kind::Doors).len(), 1, "one throw");
        let all = s.answers.next(&s.doc, |_| false);
        assert!(matches!(all.as_slice(), [Request::Check(_), Request::Throw { .. }, Request::Doors { .. }]), "{all:?}");
    }

    #[test]
    fn a_throw_that_cannot_be_made_and_a_frag_that_would_hurt_its_team() {
        let mut s = scene();
        give(&mut s, 0, 1, frag_at([150.0, 0.0, 0.0]));
        answer(&mut s, |r| match r {
            Request::Throw { id, .. } => Answer::Throw { id: *id, result: Err(Why::Wall) },
            r => level(r),
        });
        assert_eq!(items(&s), [Item { words: "Blue 2 cannot throw to that spot".into(), team: Some(0), point: Some(2), press: Press::Go }]);
        // Within the blast's reach of the point, with a clear line to it
        for (lands, exposed, hurts) in [([150.0, 0.0, 0.0], true, true), ([150.0, 0.0, 0.0], false, false), ([900.0, 0.0, 0.0], true, false)] {
            s.answers = Answers::default();
            answer(&mut s, |r| match r {
                Request::Throw { id, .. } => Answer::Throw { id: *id, result: thrown(lands, exposed) },
                r => level(r),
            });
            let want: &[&str] = if hurts { &["Blue 2's frag would hurt Blue"] } else { &[] };
            assert_eq!(words(&s), want, "{lands:?} {exposed}");
        }
    }

    #[test]
    fn a_door_the_point_has_been_moved_away_from_is_told() {
        for (what, want) in [(What::OpenDoor, "Blue 2 has no door to open"), (What::Breach, "Blue 2 has no door to breach")] {
            let mut s = scene();
            give(&mut s, 0, 1, order(what, Target::Door([900.0, 0.0, 0.0]), Trigger::Now, None));
            answer(&mut s, |r| match r {
                Request::Doors { id, .. } => Answer::Doors { id: *id, doors: vec![door([900.0, 0.0, 0.0], false)] },
                r => level(r),
            });
            assert!(words(&s).contains(&want.to_string()), "{what:?} {:?}", words(&s));
        }
    }

    #[test]
    fn no_door_to_breach() {
        let mut s = scene();
        give(&mut s, 0, 1, breach());
        assert_eq!(words(&s), [""; 0], "not answered yet");
        answer(&mut s, |r| match r {
            Request::Doors { id, from } => Answer::Doors { id: *id, doors: vec![door(*from, true)] },
            r => level(r),
        });
        assert_eq!(words(&s), ["Blue 2 has no door to breach"]);
        // A chosen door must be one of those the point can reach
        s.answers = Answers::default();
        s.doc.edit(0, |p| p[1].orders = vec![Kept::Known(order(What::Breach, Target::Door([5.0, 0.0, 5.0]), Trigger::Now, None))]);
        answer(&mut s, level);
        assert_eq!(words(&s), ["Blue 2 has no door to breach"]);
        // A throw through a door needs one too
        s.answers = Answers::default();
        s.doc.edit(0, |p| p[1].orders = vec![Kept::Known(order(What::Flashbang, Target::None, Trigger::Now, None))]);
        answer(&mut s, |r| match r {
            Request::Doors { id, .. } => Answer::Doors { id: *id, doors: Vec::new() },
            r => level(r),
        });
        assert_eq!(words(&s), ["Blue 2 has no door for its flashbang"]);
    }

    #[test]
    fn what_an_order_needs_and_nobody_carries() {
        let mut s = scene();
        give(&mut s, 0, 1, breach());
        give(&mut s, 0, 2, frag_at([250.0, 0.0, 0.0]));
        give(&mut s, 1, 1, order(What::Flashbang, Target::None, Trigger::Now, None));
        s.teams[0] = Carried { men: 4, ..Carried::default() };
        s.teams[1] = Carried { men: 4, ..Carried::default() };
        assert_eq!(words(&s), [
            "Blue 2 breaches a door, but nobody carries a charge",
            "Blue 3 throws a frag, but nobody carries one",
            "Red 2 throws a flashbang, but nobody carries one",
        ]);
    }

    #[test]
    fn waits_in_a_circle_and_waits_for_what_is_not_there() {
        let mut s = scene();
        let after = |team, point| order(What::Wait, Target::None, Trigger::After { team, point, order: Some(0), delay: 0 }, None);
        give(&mut s, 0, 1, after(1, 5));
        give(&mut s, 1, 1, after(0, 2));
        assert_eq!(items(&s), [Item { words: "Blue 2 and Red 2 wait for each other".into(), team: Some(0), point: Some(2), press: Press::Go }]);
        s.doc.edit(0, |p| p[1].orders = vec![Kept::Known(after(1, 99))]);
        s.doc.edit(1, |p| p[1].orders = vec![Kept::Known(after(3, 1))]);
        assert_eq!(words(&s), [
            "Red 2 waits for Gold, which has no men",
            "Blue 2 waits for a point that is not there",
        ]);
    }

    #[test]
    fn a_post_with_no_direction_and_two_points_on_one_spot() {
        let mut s = scene();
        give(&mut s, 0, 1, order(What::Cover, Target::None, Trigger::Now, Some(Trigger::GoCode(0))));
        s.doc.edit(1, |p| p[1].at = p[0].at);
        assert_eq!(words(&s), ["Blue 2 has no direction to watch"]);
        assert_eq!(on_one_spot(&s.doc), 1);
    }

    #[test]
    fn goals_nobody_is_told_to_do_or_goes_to() {
        let mut s = scene();
        s.needs = vec![Need { action: "Disarm Bomb".into(), name: "bomb1".into() }, Need { action: "Disarm Bomb".into(), name: "bomb2".into() }];
        s.signs = vec![GoalSign { title: "Ambassador".into(), room: 7 }, GoalSign { title: "Cook".into(), room: 1 }];
        s.extraction = Some(Zone::new([300.0, 0.0, -10.0], [310.0, 0.0, 10.0]));
        assert_eq!(words(&s), [
            "No team is told to disarm the bomb",
            "No route enters Ambassador's room",
            "No route ends in the extraction zone",
        ]);
        for (k, name) in [(1, "BOMB1"), (2, "bomb2")] {
            give(&mut s, 0, k, order(What::Object, Target::Object(name.into()), Trigger::Now, None));
        }
        s.doc.edit(1, |p| p[1].at = [705.0, 0.0, 50.0]);
        assert_eq!(words(&s), ["No route ends in the extraction zone"]);
        s.doc.edit(0, |p| p[2].at = [305.0, 0.0, 0.0]);
        assert_eq!(words(&s), [""; 0]);
    }

    #[test]
    fn lost_orders_and_lines_the_page_cannot_edit_are_counted() {
        let mut s = scene();
        let lost = Lost { team: 1, at: [0.0; 3], order: Kept::Known(breach()) };
        s.doc.lost = vec![lost.clone()];
        s.doc.odd = 3;
        assert_eq!(items(&s), [
            Item { words: "1 order lost its point".into(), team: None, point: None, press: Press::Lost },
            Item { words: "3 orders cannot be edited here".into(), team: None, point: None, press: Press::Nothing },
        ]);
        s.doc.lost.push(lost);
        s.doc.odd = 1;
        assert_eq!(words(&s), ["2 orders lost their point", "1 order cannot be edited here"]);
    }

    #[test]
    fn who_waits_for_what_and_what_the_teams_reach() {
        let mut s = scene();
        give(&mut s, 0, 1, order(What::Wait, Target::None, Trigger::GoCode(0), None));
        give(&mut s, 0, 2, order(What::Defend, Target::None, Trigger::Now, Some(Trigger::GoCode(1))));
        give(&mut s, 1, 1, order(What::Wait, Target::None, Trigger::GoCode(0), None));
        assert_eq!(waiting(&s.doc, NAMES), ["A: Blue 2, Red 2", "B: Blue 3"]);
        assert_eq!(team_counts(&s.doc, 0), (3, 2));
        assert_eq!(team_counts(&s.doc, 3), (0, 0));
        let signs = [GoalSign { title: "Cook".into(), room: 1 }, GoalSign { title: "Safe".into(), room: 2 }];
        assert_eq!(reached(&s.doc, &signs, &room), [("Cook".to_string(), vec![0, 1]), ("Safe".to_string(), vec![0])]);
    }

    #[test]
    fn the_objects_the_listed_goals_need() {
        let conds = VicCond::parse("OBJECT_CONDITION\n DESCRIPTION X\n OBJECT \"Telephone\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT PARTIAL_SUCCESS\nOBJECT_CONDITION\n DESCRIPTION Y\n OBJECT \"Safe\"\n RESULT NO_RESULT\n");
        let object = |action: &str, name: &str| crate::mission::ObjectiveObject { action: action.into(), name: name.into(), model: String::new(), at: [0.0; 3] };
        let layout = Layout { objects: vec![object("Plant Bug", "telephone"), object("Download Files", "Safe")], ..Layout::default() };
        assert_eq!(needed(&layout, &conds), [Need { action: "Plant Bug".into(), name: "telephone".into() }]);
    }

    #[test]
    fn the_goal_signs_are_the_primary_ones_that_stand_somewhere() {
        let sign = |title: &str, primary, vehicle| ReconMarker { name: title.into(), title: title.into(), desc: String::new(), points: vec![[150.0, 0.0, 0.0]], primary, location_known: true, vehicle };
        let groups = [vec![sign("Cook", true, false), sign("Guest", false, false)], Vec::new(), vec![sign("Truck", true, true)]];
        assert_eq!(goal_signs(&groups, &room), [GoalSign { title: "Cook".into(), room: 1 }]);
    }

    #[test]
    fn a_teams_carried_items_are_counted_from_the_kit_files() {
        let dir = tempfile::tempdir().unwrap();
        let eq = |name: &str, kind: &str| format!("KEY\n\"{name}\"\n{kind}\n5\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"m.sob\"\n\"{name}\"\n");
        for (file, name, kind) in [("ex_flash.eq", "Flashbang", "Grenade"), ("ex_frag.eq", "FragGrenade", "Grenade"), ("ex_smoke.eq", "SmokeGrenade", "Grenade"), ("ex_breach.eq", "BreachingCharge", "\"Remote Charge\"")] {
            std::fs::write(dir.path().join(file), eq(name, kind)).unwrap();
        }
        let man = |team, items: &[(&str, u32)]| Member { team, equipment: items.iter().map(|(f, n)| (f.to_string(), *n)).collect(), ..Member::default() };
        let men = [man(0, &[("ex_flash.eq", 3), ("ex_smoke.eq", 2)]), man(0, &[("ex_breach.eq", 2)]), man(2, &[("ex_frag.eq", 3)])];
        // The folder that holds the kit folder is the root
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join("kit")).unwrap();
        for file in ["ex_flash.eq", "ex_frag.eq", "ex_smoke.eq", "ex_breach.eq"] {
            std::fs::copy(dir.path().join(file), root.join("kit").join(file)).unwrap();
        }
        let got = carried_from(&crate::datapath::DataPath::from_parts(vec![root.clone()], Vec::new(), root), &men);
        assert_eq!(got[0], Carried { men: 2, flashbangs: 3, frags: 0, charges: 2, unread: false });
        assert_eq!(got[2], Carried { men: 1, flashbangs: 0, frags: 3, charges: 0, unread: false });
        assert_eq!(got[1], Carried::default());
    }

    #[test]
    fn the_frags_reach_is_the_games_table_capped_by_its_blast_radius() {
        let Some(ecm) = crate::gamedata::resolve(Path::new("data/kit/ecm.txt")).and_then(|p| crate::ecm::read(&p).ok()) else {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and ecm.txt is not read");
            println!("SKIPPED: no ecm.txt under data");
            return;
        };
        let class = ecm.explosion("Grenade").unwrap();
        let zone = class.zone.kill_range.max(class.zone.stun_range);
        let metres = if class.blast_radius > 0.0 { zone.min(class.blast_radius) } else { zone };
        assert!(frag_reach(&ecm, false) > 0.0);
        assert_eq!(frag_reach(&ecm, true), 500.0);
        assert_eq!(frag_reach(&ecm, false), metres * crate::grenade::UNITS_PER_METER);
    }

    /// The data checks on every plan of the install: how often each speaks, for the report
    #[test]
    fn the_data_checks_over_the_installed_plans() {
        let files = crate::plan::orders::tests::installed();
        if files.is_empty() {
            println!("SKIPPED: no plans under data");
            return;
        }
        let mut said: HashMap<String, usize> = HashMap::new();
        let answers = Answers::default();
        for path in &files {
            let Ok(p) = crate::plan::read(path) else { continue };
            let doc = PlanDoc::from_plan(p);
            let teams = std::array::from_fn(|t| Carried { men: usize::from(doc.route(t as u32).is_some_and(|r| !r.is_empty())), ..FULL });
            let any = |_| true;
            for item in checks(&Input { doc: &doc, names: NAMES, teams, start_zone: &any, needs: &[], signs: &[], room_of: &room, extraction: None, frag_reach: 0.0, answers: &answers }) {
                let kind: String = item.words.chars().filter(|c| !c.is_ascii_digit()).collect();
                *said.entry(kind).or_default() += 1;
            }
        }
        println!("data checks over {} plans: {said:?}", files.len());
    }

    #[test]
    fn a_meeting_point_of_one_team_and_seconds_out_of_range_are_listed() {
        let mut s = scene();
        give(&mut s, 0, 1, order(What::Wait, Target::None, Trigger::Meet(2), None));
        assert!(words(&s).contains(&"Only Blue waits at meeting point 2".to_string()), "{:?}", words(&s));
        give(&mut s, 1, 1, order(What::Cover, Target::None, Trigger::Now, Some(Trigger::Meet(2))));
        assert!(!words(&s).iter().any(|w| w.contains("meeting point")), "{:?}", words(&s));
        assert_eq!(waiting(&s.doc, NAMES), ["Meet 2: Blue 2, Red 2"]);
        give(&mut s, 0, 2, order(What::Defend, Target::None, Trigger::Now, Some(Trigger::Seconds(121))));
        give(&mut s, 1, 0, order(What::Wait, Target::None, Trigger::Clear { seconds: 0 }, None));
        let w = words(&s);
        assert!(w.contains(&"Blue 3: the time is not 1 to 120 s".to_string()), "{w:?}");
        assert!(w.contains(&"Red 1: the quiet time is not 1 to 120 s".to_string()), "{w:?}");
    }

    fn kit(root: &std::path::Path, files: &[(&str, &str, &str)]) {
        std::fs::create_dir_all(root.join("kit")).unwrap();
        for (file, name, kind) in files {
            let text = format!("KEY\n\"{name}\"\n{kind}\n5\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"m.sob\"\n\"{name}\"\n");
            std::fs::write(root.join("kit").join(file), text).unwrap();
        }
    }

    #[test]
    fn what_is_carried_is_read_file_by_file_through_the_mods_and_the_games_own() {
        let dir = tempfile::tempdir().unwrap();
        let (mods, game) = (dir.path().join("mod"), dir.path().join("game"));
        kit(&mods, &[("gun.wpn", "Gun", "x")]);
        kit(&game, &[("ex_flash.eq", "Flashbang", "Grenade"), ("ex_frag.eq", "FragGrenade", "Grenade"), ("ex_breach.eq", "BreachingCharge", "\"Remote Charge\"")]);
        let dp = |roots: Vec<std::path::PathBuf>| crate::datapath::DataPath::from_parts(roots, Vec::new(), game.clone());
        let man = Member { team: 0, equipment: vec![("ex_flash.eq".into(), 3), ("EX_FLASH.EQ".into(), 1), ("ex_frag.eq".into(), 2), ("ex_breach.eq".into(), 1)], ..Member::default() };
        let men = [man];
        let got = carried_from(&dp(vec![mods.clone(), game.clone()]), &men)[0];
        assert_eq!((got.flashbangs, got.frags, got.charges), (4, 2, 1));
        // A mod's own version of a file wins
        kit(&mods, &[("ex_flash.eq", "OtherThing", "Grenade")]);
        let got = carried_from(&dp(vec![mods.clone(), game.clone()]), &men)[0];
        assert_eq!((got.flashbangs, got.frags, got.charges), (0, 2, 1));
        // No kit files anywhere: the men are counted and nothing is claimed
        let none = carried_from(&dp(vec![dir.path().join("nothing")]), &men);
        assert_eq!(none[0].men, 1);
        let mut s = scene();
        give(&mut s, 0, 1, breach());
        give(&mut s, 0, 2, frag_at([250.0, 0.0, 0.0]));
        s.teams = none;
        assert!(!words(&s).iter().any(|w| w.contains("nobody carries")), "{:?}", words(&s));
    }
}
