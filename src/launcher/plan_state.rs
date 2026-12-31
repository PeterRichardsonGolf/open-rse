//! What the PLAN page holds and what its edits do: the plan with its undo, the team, point and
//! floor shown, and the ways asked of the worker. No drawing and no level: the worker's answers
//! come in through `answer`.

use std::collections::HashMap;

use super::plan_worker::{Answer, Leg, Request, Why};
use crate::plan::edit::{self, Refusal, Router};
use crate::plan::history::{History, Snapshot};
use crate::plan::orders::{Kept, Order, PlanDoc, PlanPoint, PointId, Target, Trigger, What, Who};
use crate::plan::holds::{Way, way_of};
use crate::plan::orders_file::MOST_ORDERS;
use crate::plan::steps::{RoeMode, RoeSpeed};
use crate::plan::write::{self, Action};
use crate::shell::plan_orders;

type V3 = [f32; 3];

pub const TEAMS: usize = 4;

/// An edit that may need ways from the worker before it can be made
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A new point at `at`, after the chosen one (on its leg when one follows)
    Add { at: V3 },
    /// A new point at `at` on the leg that ends at point `k`
    Insert { k: usize, at: V3 },
    Move { k: usize, at: V3 },
    Delete { k: usize },
    DeleteFrom { k: usize },
    Draw { stroke: Vec<V3> },
}

/// What a step did
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Done,
    /// The worker must be asked this first; the edit is made when its answer comes
    Ask(Request),
    /// Not made, and why
    Said(String),
    /// The plan has lines this page cannot edit: the player is asked before the first edit
    Confirm,
    Nothing,
}

/// A spot's place in the table of ways
type Key = [u32; 6];

fn key(from: V3, to: V3) -> Key {
    [from[0], from[1], from[2], to[0], to[1], to[2]].map(f32::to_bits)
}

/// The ways already answered; one not there is noted and taken as straight
struct Known<'a> {
    legs: &'a HashMap<Key, Result<Leg, Why>>,
    missing: Option<(V3, V3)>,
}

impl Router for Known<'_> {
    fn route(&mut self, from: V3, to: V3) -> Option<Vec<V3>> {
        match self.legs.get(&key(from, to)) {
            Some(leg) => leg.as_ref().ok().map(|l| l.way.clone()),
            None => {
                self.missing.get_or_insert((from, to));
                Some(Vec::new())
            }
        }
    }
}

/// How far the mode and speed buttons set: this many points after the chosen one
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SetFor {
    #[default]
    This,
    /// Up to the point at this place among the team's points
    Through(usize),
    End,
}

pub struct Editor {
    pub doc: PlanDoc,
    /// 0..3
    pub team: usize,
    /// The chosen point of the team shown, by id
    pub point: Option<PointId>,
    /// The floor shown, as a place in the level's list
    pub floor: usize,
    /// The floor to show when the change asked for is made
    pub follow: Option<usize>,
    pub set_for: SetFor,
    /// Which of the page's plan files the plan is of (`PlanPage::current`): undo past the opening of another goes back
    pub of: usize,
    history: History,
    legs: HashMap<Key, Result<Leg, Why>>,
    /// The change waiting for a way, and the pair asked
    pending: Option<(Change, V3, V3)>,
    asked: u64,
    /// The player has agreed to drop the lines this page cannot edit
    agreed: bool,
    /// A draft is on disk that the first edit of this plan would replace
    pub replaces: bool,
}

/// What a plan file's words say of a point changed from `was` to `now`, worked into its orders: the
/// order that stood for the changed words takes the change, and every other stays in its place
fn reworded(old: &[Kept], was: &write::Point, now: &write::Point, id: PointId) -> Vec<Kept> {
    let words = |k: &Kept| match k {
        Kept::Known(o) => o.words(),
        Kept::Unknown { .. } => None,
    };
    let action = old.iter().position(|k| words(k).is_some_and(|w| w.0 != Action::Go));
    let wait = old.iter().position(|k| words(k).is_some_and(|w| w.0 == Action::Go));
    // The go code shown is the wait's when the action names none of its own
    let code_of_wait = wait.filter(|_| action.and_then(|a| words(&old[a])).is_none_or(|w| w.2 < 0));
    let fresh = |code: i32| PlanPoint::from_plain(&write::Point { code, ..now.clone() }, id).orders.pop();
    let code = u8::try_from(now.code).ok().map(Trigger::GoCode);
    let recode = now.code != was.code;
    let mut out = old.to_vec();
    let mut gone = Vec::new();
    // The wait takes the code, or goes with it
    let mut wait_code = |out: &mut Vec<Kept>, gone: &mut Vec<usize>, w: usize| match (code, &mut out[w]) {
        (Some(c), Kept::Known(o)) => o.start = c,
        _ => gone.push(w),
    };
    if now.action == was.action {
        if recode {
            match (code_of_wait, action) {
                (Some(w), _) => wait_code(&mut out, &mut gone, w),
                (None, Some(a)) => {
                    if let Kept::Known(o) = &mut out[a] {
                        let to = code.unwrap_or(Trigger::Now);
                        if matches!(o.what, What::Snipe | What::Cover | What::Defend) {
                            o.end = Some(to);
                        } else {
                            o.start = to;
                        }
                    }
                }
                (None, None) => out.extend(fresh(now.code)),
            }
        }
        if let Some(Kept::Known(o)) = action.filter(|_| now.aim != was.aim && matches!(now.action, Action::Snipe | Action::Cover)).map(|a| &mut out[a]) {
            o.target = Target::Spot(now.aim);
        }
    } else if now.action == Action::Go {
        // The action is taken away; a go code left is a wait
        match (action, wait) {
            (a, Some(w)) => {
                gone.extend(a);
                if recode || code_of_wait.is_none() {
                    wait_code(&mut out, &mut gone, w);
                }
            }
            (Some(a), None) => match fresh(now.code) {
                Some(k) => out[a] = k,
                None => gone.push(a),
            },
            (None, None) => out.extend(fresh(now.code)),
        }
    } else {
        // Another action in the old one's place, or in the wait's; a wait beside it keeps the code
        let beside = action.and(code_of_wait);
        if let Some(new) = fresh(if beside.is_some() { -1 } else { now.code }) {
            match action.or(wait) {
                Some(k) => out[k] = new,
                None => out.push(new),
            }
        }
        if let Some(w) = beside.filter(|_| recode) {
            wait_code(&mut out, &mut gone, w);
        }
    }
    out.into_iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, k)| k).collect()
}

/// The seconds a time and a quiet spell start on, at a new post or a wait
pub const HOLD_SECONDS: u16 = 20;
pub const QUIET_SECONDS: u16 = 5;

fn is_post(what: What) -> bool {
    matches!(what, What::Snipe | What::Cover | What::Defend)
}

fn hold_trigger(t: Trigger) -> bool {
    matches!(t, Trigger::Meet(_) | Trigger::Seconds(_) | Trigger::Clear { .. })
}

/// The meeting point, time or quiet a point waits for: of a wait before its action, else its post's end
pub fn held_of(orders: &[Kept]) -> Option<Trigger> {
    let known = || orders.iter().filter_map(|k| match k {
        Kept::Known(o) => Some(o),
        Kept::Unknown { .. } => None,
    });
    known().filter(|o| o.what == What::Wait).map(|o| o.start).find(|&t| hold_trigger(t))
        .or_else(|| known().filter(|o| is_post(o.what)).filter_map(|o| o.end).find(|&t| hold_trigger(t)))
}

/// The action number and the spot of a point's throw at a spot
pub fn spot_throw_of(orders: &[Kept]) -> Option<(u8, V3)> {
    orders.iter().find_map(|k| match k {
        Kept::Known(Order { what: What::Flashbang, target: Target::Spot(at), .. }) => Some((1, *at)),
        Kept::Known(Order { what: What::Frag, target: Target::Spot(at), .. }) => Some((2, *at)),
        _ => None,
    })
}

fn is_search(k: &Kept) -> bool {
    matches!(k, Kept::Known(o) if o.what == What::Search)
}

/// The way a point's orders take a door, and the door
fn way_in(orders: &[Kept]) -> Option<(Way, V3)> {
    let known = orders.iter().filter_map(|k| match k {
        Kept::Known(o) if o.who == Who::Team => Some(o),
        _ => None,
    });
    way_of(known).map(|(_, way, door)| (way, door))
}

/// The orders without what a plan file has no words for: a throw at a spot, and a door's way with its clear
fn without_ours(orders: &[Kept]) -> Vec<Kept> {
    orders.iter().filter(|k| !is_search(k) && !matches!(k, Kept::Known(o) if o.what == What::ClearRoom
        || matches!((o.what, &o.target), (What::Flashbang | What::Frag, Target::Spot(_)) | (What::OpenDoor | What::Breach | What::Flashbang, Target::Door(_))))).cloned().collect()
}

/// The orders without an action and without what a plan file has no words for; a go code stays as a wait
fn bare(point: &PlanPoint) -> Vec<Kept> {
    let was = point.plain();
    if was.action == Action::Go {
        return without_ours(&point.orders);
    }
    without_ours(&reworded(&point.orders, &was, &write::Point { action: Action::Go, ..was.clone() }, point.id))
}

/// The orders without that wait, a post that ended by one left with no end
fn unheld(orders: &[Kept]) -> Vec<Kept> {
    orders.iter().filter(|k| !matches!(k, Kept::Known(o) if o.what == What::Wait && hold_trigger(o.start))).map(|k| match k {
        Kept::Known(o) if o.end.is_some_and(hold_trigger) => Kept::Known(Order { end: Some(Trigger::Now), ..o.clone() }),
        k => k.clone(),
    }).collect()
}

/// Gives the point's post the end `t`, or else puts a wait for it before the point's action
fn hold(orders: &mut Vec<Kept>, t: Trigger) {
    let post = orders.iter_mut().find_map(|k| match k {
        Kept::Known(o) if is_post(o.what) => Some(o),
        _ => None,
    });
    match post {
        Some(o) => o.end = Some(t),
        None => orders.insert(0, Kept::Known(Order { what: What::Wait, target: Target::None, start: t, end: None, who: Who::Team })),
    }
}

fn has_post(orders: &[Kept]) -> bool {
    orders.iter().any(|k| matches!(k, Kept::Known(o) if is_post(o.what)))
}

/// The mission's first points must stand in a start zone; every spot is in one when it has none
pub type Zone<'a> = &'a dyn Fn(V3) -> bool;

impl Editor {
    pub fn new(doc: PlanDoc) -> Editor {
        let mut e = Editor { doc, team: 0, point: None, floor: 0, follow: None, set_for: SetFor::This, of: 0, history: Default::default(), legs: HashMap::new(), pending: None, asked: 0, agreed: false, replaces: false };
        e.choose_team(0);
        e
    }

    /// Whether no edit was ever made here
    pub fn untouched(&self) -> bool {
        self.history.is_empty() && self.pending.is_none()
    }

    /// The plan read again in this one's place, its file changed: no undo step
    pub fn reload(&mut self, doc: PlanDoc) {
        let point = self.point;
        self.doc = doc;
        if self.chosen().is_none() || point.is_none() {
            self.point = None;
            self.choose(0);
        }
    }

    /// The team's chain of points (placed and route points)
    pub fn chain(&self, team: usize) -> &[PlanPoint] {
        self.doc.route(team as u32).unwrap_or_default()
    }

    /// The team's placed points, in order
    pub fn placed(&self, team: usize) -> Vec<&PlanPoint> {
        self.chain(team).iter().filter(|p| !p.route).collect()
    }

    /// The chosen point's place among the team's placed points
    pub fn chosen(&self) -> Option<usize> {
        let id = self.point?;
        self.placed(self.team).iter().position(|p| p.id == id)
    }

    pub fn chosen_point(&self) -> Option<&PlanPoint> {
        self.chosen().map(|k| self.placed(self.team)[k])
    }

    /// Choose point `k` of the team shown (kept within its points)
    pub fn choose(&mut self, k: usize) {
        let at = self.placed(self.team);
        let point = at.get(k.min(at.len().saturating_sub(1))).map(|p| p.id);
        if point != self.point {
            self.set_for = SetFor::This;
            // A change that waits for its way was asked of the point left
            self.pending = None;
        }
        self.point = point;
    }

    /// Show a team, its first point chosen when the one chosen is not its own
    pub fn choose_team(&mut self, team: usize) {
        let team = team.min(TEAMS - 1);
        if team != self.team {
            self.pending = None;
        }
        self.team = team;
        if self.chosen().is_none() {
            self.point = None;
            self.choose(0);
        }
    }

    /// The next or previous point, staying at the ends
    pub fn step_point(&mut self, forward: bool) {
        let k = self.chosen().map_or(0, |k| if forward { k + 1 } else { k.saturating_sub(1) });
        self.choose(k);
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot { doc: self.doc.clone(), team: self.team as u32, floor: self.floor as i32, point: self.point, of: self.of }
    }

    fn restore(&mut self, s: Snapshot) {
        self.doc = s.doc;
        self.team = s.team as usize;
        self.floor = s.floor.max(0) as usize;
        self.point = s.point;
        self.of = s.of;
        self.set_for = SetFor::This;
    }

    pub fn undo(&mut self) -> bool {
        self.pending = None;
        let now = self.snapshot();
        self.history.undo(&now).map(|s| self.restore(s)).is_some()
    }

    pub fn redo(&mut self) -> bool {
        self.pending = None;
        let now = self.snapshot();
        self.history.redo(&now).map(|s| self.restore(s)).is_some()
    }

    /// Whether edits must wait for the player's word first
    pub fn must_ask(&self) -> bool {
        self.replaces || (self.doc.odd > 0 && !self.agreed)
    }

    pub fn agree(&mut self) {
        // One question at a time: the draft first, then the lines dropped
        if self.replaces {
            self.replaces = false;
        } else {
            self.agreed = true;
        }
    }

    /// Another plan in this one's place as one undo step: opened, come back from the game's planning, or
    /// taken from another difficulty
    pub fn take_plan(&mut self, doc: PlanDoc) -> Step {
        self.take_plan_of(doc, self.of)
    }

    /// `take_plan`, the plan then being of the page's plan file `of`
    pub fn take_plan_of(&mut self, doc: PlanDoc, of: usize) -> Step {
        if doc == self.doc {
            self.of = of;
            return Step::Nothing;
        }
        if self.must_ask() {
            return Step::Confirm;
        }
        self.pending = None;
        let before = self.snapshot();
        self.history.begin(&before);
        let (team, point) = (self.team, self.point);
        (self.doc, self.of) = (doc, of);
        self.point = point;
        self.choose_team(team);
        self.set_for = SetFor::This;
        let now = self.snapshot();
        self.history.commit(&now);
        Step::Done
    }

    /// The change that waits for the worker: the spot it is about, for the dashed line
    pub fn waiting(&self) -> Option<&Change> {
        self.pending.as_ref().map(|p| &p.0)
    }

    /// Make a change, or say what stands in its way. `words` names a team ("Blue")
    pub fn change(&mut self, change: Change, zone: Zone, team_word: &str) -> Step {
        if self.must_ask() {
            return Step::Confirm;
        }
        self.pending = None;
        let mut known = Known { legs: &self.legs, missing: None };
        // A spot is first stood on the floor: the way from it to itself says where
        let mut spot = |at: V3, known: &mut Known| -> Result<V3, Result<(V3, V3), Why>> {
            match known.legs.get(&key(at, at)) {
                Some(Ok(leg)) => Ok(leg.to),
                Some(Err(why)) => Err(Err(*why)),
                None => Err(Ok((at, at))),
            }
        };
        let stood = match &change {
            Change::Add { at } | Change::Insert { at, .. } | Change::Move { at, .. } => spot(*at, &mut known).map(|p| vec![p]),
            Change::Draw { stroke } => stroke.iter().map(|&p| spot(p, &mut known)).collect(),
            Change::Delete { .. } | Change::DeleteFrom { .. } => Ok(Vec::new()),
        };
        let stood = match stood {
            Ok(s) => s,
            Err(Ok((from, to))) => return self.wait(change, from, to),
            Err(Err(why)) => return Step::Said(why.words(&format!("{team_word} {}", self.next_number(&change)), "")),
        };
        let chosen = self.chosen();
        let team = self.team;
        let mut doc = self.doc.clone();
        let out = doc.edit(team as u32, |pts| match &change {
            Change::Add { .. } => edit::try_add(pts, chosen, stood[0], &mut known, zone).map(Some),
            Change::Insert { k, .. } => edit::try_add(pts, k.checked_sub(1), stood[0], &mut known, zone).map(Some),
            Change::Move { k, .. } => edit::move_to(pts, *k, stood[0], &mut known, zone).map(|()| Some(*k)),
            Change::Delete { k } => edit::try_delete(pts, *k, true, &mut known),
            Change::DeleteFrom { k } => {
                let placed = edit::waypoints(pts);
                let &from = placed.get(*k).ok_or(Refusal::NoPoint)?;
                // The route points that led to the first one deleted go with it
                let end = k.checked_sub(1).map_or(from, |p| placed[p] + 1);
                pts.truncate(end);
                Ok(k.checked_sub(1))
            }
            Change::Draw { .. } => edit::draw(pts, chosen, &stood, &mut known, zone).map(Some),
        });
        if let Some((from, to)) = known.missing {
            return self.wait(change, from, to);
        }
        match out {
            Ok(k) => {
                let before = self.snapshot();
                self.history.begin(&before);
                self.doc = doc;
                self.floor = self.follow.take().unwrap_or(self.floor);
                self.point = None;
                if let Some(k) = k {
                    self.choose(k);
                }
                let now = self.snapshot();
                self.history.commit(&now);
                Step::Done
            }
            Err(why) => Step::Said(self.refusal_words(why, &change, team_word)),
        }
    }

    fn wait(&mut self, change: Change, from: V3, to: V3) -> Step {
        self.asked += 1;
        self.pending = Some((change, from, to));
        Step::Ask(Request::Leg { id: self.asked, from, to })
    }

    /// The number the change's point would have
    fn next_number(&self, change: &Change) -> usize {
        match change {
            Change::Move { k, .. } | Change::Insert { k, .. } => k + 1,
            _ => self.chosen().map_or(self.placed(self.team).len(), |k| k + 1) + 1,
        }
    }

    fn refusal_words(&self, why: Refusal, change: &Change, team_word: &str) -> String {
        let number = |at: V3| self.placed(self.team).iter().position(|p| p.at == at).map(|k| k + 1);
        let n = self.next_number(change);
        match why {
            Refusal::NoFloor(_) => Why::NoFloor.words(&format!("{team_word} {n}"), ""),
            Refusal::NoWay { from, to } => match (number(from), number(to)) {
                (Some(a), Some(b)) => format!("No way leads from {team_word} {a} to {team_word} {b}. Move one of them first."),
                (Some(a), None) => Why::NoWay.words("", &format!("{team_word} {a}")),
                _ => Why::NoWay.words("", &format!("{team_word} {n}")),
            },
            Refusal::NotInStartZone => format!("{team_word} has no route yet. Its first point goes in the start zone."),
            Refusal::FirstPoint => format!("{team_word} 1 cannot be deleted while other points follow it."),
            Refusal::NoPoint => String::new(),
            Refusal::TooMany => format!("{team_word} has no room for another point."),
        }
    }

    /// An answer of the worker: a leg asked for goes in the table and the waiting change is tried
    /// again
    pub fn answer(&mut self, answer: &Answer, zone: Zone, team_word: &str) -> Step {
        let Answer::Leg { id, result } = answer else { return Step::Nothing };
        let Some((change, from, to)) = self.pending.take() else { return Step::Nothing };
        if *id != self.asked {
            self.pending = Some((change, from, to));
            return Step::Nothing;
        }
        self.legs.insert(key(from, to), result.clone());
        // A leg that cannot be walked from a spot to itself is a spot with no floor
        self.change(change, zone, team_word)
    }

    /// Forget a change that waits (the player left the page or let go)
    pub fn drop_pending(&mut self) {
        self.pending = None;
    }

    /// One step that needs no way: the chosen team's chain is changed by `f`
    fn set(&mut self, f: impl FnOnce(&mut Vec<PlanPoint>)) -> Step {
        if self.must_ask() {
            return Step::Confirm;
        }
        let before = self.snapshot();
        self.history.begin(&before);
        self.doc.edit(self.team as u32, f);
        let now = self.snapshot();
        if self.history.commit(&now) { Step::Done } else { Step::Nothing }
    }

    /// The mode, the speed or both of the points `set_for` covers
    pub fn set_roe(&mut self, mode: Option<RoeMode>, speed: Option<RoeSpeed>) -> Step {
        let Some(k) = self.chosen() else { return Step::Nothing };
        let to = match self.set_for {
            SetFor::This => k,
            SetFor::Through(n) => n.max(k),
            SetFor::End => usize::MAX,
        };
        self.set(|pts| {
            // Only `k` not being a point fails, and it is one
            let _ = edit::set_roe(pts, k, to, mode, speed);
        })
    }

    /// The next choice of "Set for", `by` one way or the other
    pub fn turn_set_for(&mut self, by: i32) {
        let Some(k) = self.chosen() else { return };
        let count = self.placed(self.team).len();
        let mut all = vec![SetFor::This];
        all.extend((k + 1..count.saturating_sub(1)).map(SetFor::Through));
        if k + 1 < count {
            all.push(SetFor::End);
        }
        let at = all.iter().position(|s| *s == self.set_for).unwrap_or(0) as i32;
        self.set_for = all[(at + by).rem_euclid(all.len() as i32) as usize];
    }

    /// The chosen point as a plan file has it
    pub fn plain(&self) -> Option<write::Point> {
        self.chosen_point().map(PlanPoint::plain)
    }

    /// Change what the plan file says of the chosen point, as the game's planning changes it: the
    /// orders a plan file cannot say stay
    fn set_words(&mut self, f: impl FnOnce(&mut Vec<write::Point>, usize)) -> Step {
        self.set_words_in(false, f)
    }

    /// As `set_words`, for an action chosen: it takes the place of a throw at a spot and of a door's way
    fn set_action_words(&mut self, f: impl FnOnce(&mut Vec<write::Point>, usize)) -> Step {
        self.set_words_in(true, f)
    }

    fn set_words_in(&mut self, action: bool, f: impl FnOnce(&mut Vec<write::Point>, usize)) -> Step {
        let Some(id) = self.point else { return Step::Nothing };
        if self.must_ask() {
            return Step::Confirm;
        }
        let chain = self.chain(self.team);
        let Some(i) = chain.iter().position(|p| p.id == id && !p.route) else { return Step::Nothing };
        let mut plain: Vec<write::Point> = chain.iter().map(PlanPoint::plain).collect();
        let ours = action && (way_in(&chain[i].orders).is_some() || spot_throw_of(&chain[i].orders).is_some() || chain[i].orders.iter().any(is_search));
        let base = if ours { bare(&chain[i]) } else { chain[i].orders.clone() };
        if ours {
            plain[i] = PlanPoint { orders: base.clone(), ..chain[i].clone() }.plain();
        }
        let was = plain[i].clone();
        f(&mut plain, i);
        if plain[i] == was && !ours {
            return Step::Nothing;
        }
        // A throw at a spot has no words: a plain file's action beside it takes its place
        let mine = if plain[i].action != was.action { without_ours(&base) } else { base };
        let recoded = plain[i].code != was.code;
        let held = held_of(&mine);
        // A go code takes the place of a meeting point, a time or quiet
        let old = if recoded && plain[i].code >= 0 { unheld(&mine) } else { mine };
        let mut orders = reworded(&old, &was, &plain[i], id);
        // A post is never made with no end: the point's wait goes to it, else it starts on a time
        if (recoded || plain[i].action != was.action) && plain[i].code < 0 && has_post(&orders) {
            orders = unheld(&orders);
            hold(&mut orders, held.unwrap_or(Trigger::Seconds(HOLD_SECONDS)));
        }
        if orders.len() > MOST_ORDERS {
            return Step::Said(format!("A point holds at most {MOST_ORDERS} orders."));
        }
        let new = PlanPoint { orders, ..PlanPoint::from_plain(&plain[i], id) };
        self.set(|pts| pts[i] = new)
    }

    /// Wait for go code `code` at the chosen point, or no longer; a post stays, and ends after a time
    pub fn toggle_code(&mut self, code: u8) -> Step {
        self.set_words(|pts, i| {
            if pts[i].code != i32::from(code) {
                plan_orders::set_code(pts, i, i32::from(code));
            } else if matches!(pts[i].action, Action::Snipe | Action::Cover | Action::Defend) {
                pts[i].code = -1;
            } else {
                plan_orders::set_code(pts, i, -1);
            }
        })
    }

    /// The meeting point, time or quiet the chosen point waits for
    pub fn held(&self) -> Option<Trigger> {
        self.chosen_point().and_then(|p| held_of(&p.orders))
    }

    /// Makes the chosen point wait for `to`, in place of any go code; none takes its wait away (a post
    /// then ends after a time)
    pub fn set_held(&mut self, to: Option<Trigger>) -> Step {
        let Some(id) = self.point else { return Step::Nothing };
        if self.must_ask() {
            return Step::Confirm;
        }
        let Some(point) = self.chain(self.team).iter().find(|p| p.id == id && !p.route) else { return Step::Nothing };
        let was = point.plain();
        let mut orders = point.orders.clone();
        if was.code >= 0 {
            orders = reworded(&orders, &was, &write::Point { code: -1, ..was.clone() }, id);
        }
        let mut orders = unheld(&orders);
        match to {
            Some(t) => hold(&mut orders, t),
            None if has_post(&orders) => hold(&mut orders, Trigger::Seconds(HOLD_SECONDS)),
            None => {}
        }
        if orders == point.orders {
            return Step::Nothing;
        }
        if orders.len() > MOST_ORDERS {
            return Step::Said(format!("A point holds at most {MOST_ORDERS} orders."));
        }
        self.set(|pts| {
            if let Some(p) = pts.iter_mut().find(|p| p.id == id && !p.route) {
                p.orders = orders;
            }
        })
    }

    /// Whether the chosen point searches from there
    pub fn searches(&self) -> bool {
        self.chosen_point().is_some_and(|p| p.orders.iter().any(is_search))
    }

    /// A search from the chosen point in place of its action; the lit one again takes it away
    pub fn toggle_search(&mut self) -> Step {
        let Some(id) = self.point else { return Step::Nothing };
        if self.must_ask() {
            return Step::Confirm;
        }
        let Some(point) = self.chain(self.team).iter().find(|p| p.id == id && !p.route) else { return Step::Nothing };
        // A post's end goes with the post
        let held = held_of(&point.orders).filter(|_| !has_post(&point.orders));
        let lit = point.orders.iter().any(is_search);
        let mut orders = unheld(&bare(point));
        if !lit {
            orders.push(Kept::Known(Order { what: What::Search, target: Target::None, start: Trigger::Now, end: None, who: Who::Team }));
        }
        if let Some(t) = held {
            hold(&mut orders, t);
        }
        self.put_orders(id, orders)
    }

    /// The way the chosen point takes a door, and the door
    pub fn way(&self) -> Option<(Way, V3)> {
        self.chosen_point().and_then(|p| way_in(&p.orders))
    }

    /// The way the chosen point takes the door by `door`, with the clear after it, in place of its action;
    /// the lit one again takes it away
    pub fn toggle_way(&mut self, way: Way, door: V3) -> Step {
        let Some(id) = self.point else { return Step::Nothing };
        if self.must_ask() {
            return Step::Confirm;
        }
        let Some(point) = self.chain(self.team).iter().find(|p| p.id == id && !p.route) else { return Step::Nothing };
        // A post's end goes with the post
        let held = held_of(&point.orders).filter(|_| !has_post(&point.orders));
        let lit = way_in(&point.orders).is_some_and(|w| w.0 == way);
        let mut orders = unheld(&bare(point));
        if !lit {
            let what = match way {
                Way::Open => What::OpenDoor,
                Way::Breach => What::Breach,
                Way::Flash => What::Flashbang,
            };
            let order = |what, target| Kept::Known(Order { what, target, start: Trigger::Now, end: None, who: Who::Team });
            orders.extend([order(what, Target::Door(door)), order(What::ClearRoom, Target::None)]);
        }
        if let Some(t) = held {
            hold(&mut orders, t);
        }
        self.put_orders(id, orders)
    }

    /// The chosen point's throw at a spot: the action number of its grenade, and the spot
    pub fn spot_throw(&self) -> Option<(u8, V3)> {
        self.chosen_point().and_then(|p| spot_throw_of(&p.orders))
    }

    /// Orders a grenade of action `kind` (1 flashbang, 2 frag) thrown at `spot` from the chosen point, in place
    /// of its action
    pub fn set_spot_throw(&mut self, kind: u8, spot: V3) -> Step {
        let Some(id) = self.point else { return Step::Nothing };
        if self.must_ask() {
            return Step::Confirm;
        }
        let Some(point) = self.chain(self.team).iter().find(|p| p.id == id && !p.route) else { return Step::Nothing };
        // A post's end goes with the post
        let held = held_of(&point.orders).filter(|_| !has_post(&point.orders));
        let mut orders = unheld(&bare(point));
        let what = if kind == 1 { What::Flashbang } else { What::Frag };
        orders.push(Kept::Known(Order { what, target: Target::Spot(spot), start: Trigger::Now, end: None, who: Who::Team }));
        if let Some(t) = held {
            hold(&mut orders, t);
        }
        self.put_orders(id, orders)
    }

    /// The door order of grenade action `kind` at the chosen point, a throw at a spot taken away
    pub fn set_door_throw(&mut self, kind: u8) -> Step {
        if self.spot_throw().is_none() && self.way().is_none() && self.plain().is_some_and(|p| plan_orders::action_type(&p.action) == kind) {
            return Step::Nothing;
        }
        self.set_action_words(|pts, i| plan_orders::set_action(pts, i, kind))
    }

    fn put_orders(&mut self, id: PointId, orders: Vec<Kept>) -> Step {
        if orders.len() > MOST_ORDERS {
            return Step::Said(format!("A point holds at most {MOST_ORDERS} orders."));
        }
        self.set(|pts| {
            if let Some(p) = pts.iter_mut().find(|p| p.id == id && !p.route) {
                p.orders = orders;
            }
        })
    }

    /// Give or take away action `kind` (1 flashbang .. 6 defend) at the chosen point
    pub fn toggle_action(&mut self, kind: u8) -> Step {
        // A lit throw at a spot is taken away
        if let (Some(id), Some((lit, _))) = (self.point, self.spot_throw()) {
            if lit == kind {
                if self.must_ask() {
                    return Step::Confirm;
                }
                let orders = self.chosen_point().map(|p| without_ours(&p.orders)).unwrap_or_default();
                return self.put_orders(id, orders);
            }
        }
        // A way, a search and a throw at a spot light no button: the plan file's line beside one is not lit
        let unlit = self.way().is_some() || self.searches() || self.spot_throw().is_some();
        self.set_action_words(|pts, i| {
            let lit = !unlit && plan_orders::action_type(&pts[i].action) == kind;
            plan_orders::set_action(pts, i, if lit { 0 } else { kind });
        })
    }

    /// Give or take away the mission action on the object `name`
    pub fn toggle_object(&mut self, name: &str) -> Step {
        let name = name.to_string();
        self.set_words(move |pts, i| {
            let lit = matches!(&pts[i].action, Action::Object(n, _) if *n == name);
            pts[i].action = if lit { Action::Go } else { Action::Object(name, 0) };
        })
    }

    /// Where the chosen point's Snipe or Cover looks
    pub fn set_aim(&mut self, at: V3) -> Step {
        self.set_words(|pts, i| {
            if matches!(pts[i].action, Action::Snipe | Action::Cover) {
                pts[i].aim = at;
            }
        })
    }

    /// The go codes waited for by the chosen team's points, or none
    pub fn waits(&self) -> Option<Trigger> {
        self.plain().filter(|p| p.code >= 0).map(|p| Trigger::GoCode(p.code as u8))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::orders::tests::plan;

    fn anywhere(_: V3) -> bool {
        true
    }

    /// Answer every ask with a straight way, the spot standing where it is
    fn run(e: &mut Editor, change: Change) -> Step {
        let mut step = e.change(change, &anywhere, "Blue");
        for _ in 0..600 {
            let Step::Ask(Request::Leg { id, to, .. }) = step else { return step };
            step = e.answer(&Answer::Leg { id, result: Ok(Leg { to, way: Vec::new() }) }, &anywhere, "Blue");
        }
        panic!("the worker was asked without end");
    }

    fn xs(e: &Editor) -> Vec<f32> {
        e.placed(e.team).iter().map(|p| p.at[0]).collect()
    }

    fn three() -> Editor {
        Editor::new(PlanDoc::from_plan(plan(&[(0, "MoveTo 0 0 0 0\nMoveTo 100 0 0 0\nMoveTo 200 0 0 0")])))
    }

    #[test]
    fn a_new_point_waits_for_its_way_and_is_then_made_and_chosen() {
        let mut e = three();
        e.choose(2);
        let step = e.change(Change::Add { at: [300.0, 0.0, 0.0] }, &anywhere, "Blue");
        assert!(matches!(step, Step::Ask(Request::Leg { .. })), "{step:?}");
        assert_eq!(xs(&e), [0.0, 100.0, 200.0], "nothing changes before the answer");
        assert!(e.waiting().is_some());
        assert_eq!(run(&mut e, Change::Add { at: [300.0, 0.0, 0.0] }), Step::Done);
        assert_eq!(xs(&e), [0.0, 100.0, 200.0, 300.0]);
        assert_eq!((e.chosen(), e.waiting()), (Some(3), None));
        assert!(e.undo());
        assert_eq!(xs(&e), [0.0, 100.0, 200.0]);
        assert!(e.redo());
        assert_eq!(xs(&e), [0.0, 100.0, 200.0, 300.0]);
    }

    #[test]
    fn a_spot_with_no_floor_is_refused_in_the_designs_words() {
        let mut e = three();
        e.choose(2);
        let Step::Ask(Request::Leg { id, .. }) = e.change(Change::Add { at: [300.0, 0.0, 0.0] }, &anywhere, "Blue") else { panic!() };
        let step = e.answer(&Answer::Leg { id, result: Err(Why::NoFloor) }, &anywhere, "Blue");
        assert_eq!(step, Step::Said("There is no floor here. Blue 4 cannot stand on this spot.".to_string()));
        assert_eq!(xs(&e).len(), 3);
    }

    #[test]
    fn move_insert_and_delete_change_the_chain_and_each_is_one_undo_step() {
        let mut e = three();
        assert_eq!(run(&mut e, Change::Move { k: 1, at: [150.0, 0.0, 0.0] }), Step::Done);
        assert_eq!(xs(&e), [0.0, 150.0, 200.0]);
        assert_eq!(run(&mut e, Change::Insert { k: 1, at: [50.0, 0.0, 0.0] }), Step::Done);
        assert_eq!(xs(&e), [0.0, 50.0, 150.0, 200.0]);
        assert_eq!(run(&mut e, Change::Delete { k: 2 }), Step::Done);
        assert_eq!(xs(&e), [0.0, 50.0, 200.0]);
        assert_eq!(run(&mut e, Change::DeleteFrom { k: 1 }), Step::Done);
        assert_eq!(xs(&e), [0.0]);
        for _ in 0..4 {
            assert!(e.undo());
        }
        assert_eq!(xs(&e), [0.0, 100.0, 200.0]);
        assert!(!e.undo());
    }

    #[test]
    fn the_first_point_stays_while_others_follow() {
        let mut e = three();
        assert_eq!(run(&mut e, Change::Delete { k: 0 }), Step::Said("Blue 1 cannot be deleted while other points follow it.".to_string()));
    }

    #[test]
    fn mode_and_speed_go_to_this_point_a_stretch_or_the_end() {
        let mut e = three();
        e.set_roe(Some(RoeMode::Recon), None);
        let modes = |e: &Editor| e.placed(0).iter().map(|p| p.mode).collect::<Vec<_>>();
        assert_eq!(modes(&e), [RoeMode::Recon, RoeMode::Engage, RoeMode::Engage]);
        e.turn_set_for(1);
        assert_eq!(e.set_for, SetFor::Through(1));
        e.turn_set_for(1);
        assert_eq!(e.set_for, SetFor::End);
        e.turn_set_for(1);
        assert_eq!(e.set_for, SetFor::This);
        e.turn_set_for(-1);
        e.set_roe(None, Some(RoeSpeed::Blitz));
        assert!(e.placed(0).iter().all(|p| p.speed == RoeSpeed::Blitz));
        e.choose(1);
        assert_eq!(e.set_for, SetFor::This, "another point starts again at this one");
    }

    #[test]
    fn actions_and_go_codes_follow_the_games_planning_rules() {
        let mut e = three();
        e.choose(1);
        assert_eq!(e.toggle_action(1), Step::Done);
        assert_eq!(e.plain().unwrap().action, Action::Grenade(crate::plan::steps::Grenade::Flashbang));
        assert_eq!(e.toggle_action(1), Step::Done);
        assert_eq!(e.plain().unwrap().action, Action::Go);
        e.toggle_code(0);
        e.toggle_action(4);
        assert_eq!((e.plain().unwrap().code, e.plain().unwrap().action), (0, Action::Snipe));
        assert_eq!(e.set_aim([9.0, 0.0, 9.0]), Step::Done);
        assert_eq!(e.plain().unwrap().aim, [9.0, 0.0, 9.0]);
        assert!(!e.doc.needs_orders_file(), "a plan file says all of it");
        // Without its go code a post stays and ends after a time, which only the orders file says
        e.toggle_code(0);
        assert_eq!((e.plain().unwrap().code, e.plain().unwrap().action), (-1, Action::Snipe));
        assert!(e.doc.needs_orders_file());
    }

    #[test]
    fn a_plan_with_lines_the_page_cannot_hold_asks_before_the_first_edit() {
        let mut doc = PlanDoc::from_plan(plan(&[(0, "MoveTo 1 0 0 0\nMoveTo 1 100 0 0")]));
        doc.odd = 3;
        let mut e = Editor::new(doc);
        assert_eq!(e.set_roe(Some(RoeMode::Recon), None), Step::Confirm);
        assert_eq!(e.change(Change::Delete { k: 1 }, &anywhere, "Blue"), Step::Confirm);
        e.agree();
        assert_eq!(e.set_roe(Some(RoeMode::Recon), None), Step::Done);
    }

    #[test]
    fn choosing_a_team_and_stepping_points() {
        let mut e = three();
        assert_eq!(e.chosen(), Some(0));
        e.step_point(false);
        assert_eq!(e.chosen(), Some(0));
        e.step_point(true);
        e.step_point(true);
        e.step_point(true);
        assert_eq!(e.chosen(), Some(2));
        e.choose_team(1);
        assert_eq!((e.team, e.point), (1, None));
        e.choose_team(0);
        assert_eq!(e.chosen(), Some(0));
    }

    fn searching(n: usize) -> Kept {
        let _ = n;
        Kept::Known(crate::plan::orders::tests::order(crate::plan::orders::What::Search, crate::plan::orders::Target::None, Trigger::Now, None))
    }

    #[test]
    fn a_go_code_that_would_pass_the_most_orders_of_a_point_is_refused() {
        let mut e = three();
        let id = e.point;
        e.doc.edit(0, |p| p[0].orders = (0..6).map(searching).collect());
        let was = e.doc.clone();
        assert_eq!(e.toggle_code(0), Step::Said("A point holds at most 6 orders.".to_string()));
        assert_eq!(e.doc, was);
        assert_eq!(e.point, id);
    }

    fn kinds(e: &Editor) -> Vec<(crate::plan::orders::What, Trigger)> {
        e.chosen_point().unwrap().orders.iter().filter_map(|k| match k {
            Kept::Known(o) => Some((o.what, o.start)),
            Kept::Unknown { .. } => None,
        }).collect()
    }

    #[test]
    fn a_go_code_or_action_changes_its_order_and_keeps_the_others_in_their_sequence() {
        use crate::plan::orders::{tests::order, Target, What};
        let now = |what| Kept::Known(order(what, Target::None, Trigger::Now, None));
        let mut e = three();
        e.doc.edit(0, |p| p[0].orders = vec![now(What::Flashbang), now(What::Breach)]);
        e.toggle_code(1);
        assert_eq!(kinds(&e), [(What::Flashbang, Trigger::GoCode(1)), (What::Breach, Trigger::Now)]);
        e.toggle_code(1);
        assert_eq!(kinds(&e), [(What::Flashbang, Trigger::Now), (What::Breach, Trigger::Now)]);
        // Another action in the first one's place, then taken away
        e.toggle_action(2);
        assert_eq!(kinds(&e), [(What::Frag, Trigger::Now), (What::Breach, Trigger::Now)]);
        e.toggle_action(2);
        assert_eq!(kinds(&e), [(What::Breach, Trigger::Now)]);
    }

    #[test]
    fn a_change_waiting_for_a_way_is_dropped_when_the_team_or_point_changes() {
        let mut e = Editor::new(PlanDoc::from_plan(plan(&[(0, "MoveTo 0 0 0 0\nMoveTo 100 0 0 0"), (1, "MoveTo 0 0 50 0\nMoveTo 100 0 50 0")])));
        let was = e.doc.clone();
        for switch in [(|e: &mut Editor| e.choose_team(1)) as fn(&mut Editor), |e| e.choose(0)] {
            e.choose_team(0);
            e.choose(1);
            let Step::Ask(Request::Leg { id, to, .. }) = e.change(Change::Move { k: 1, at: [200.0, 0.0, 0.0] }, &anywhere, "Blue") else { panic!() };
            switch(&mut e);
            assert_eq!(e.waiting(), None);
            assert_eq!(e.answer(&Answer::Leg { id, result: Ok(Leg { to, way: Vec::new() }) }, &anywhere, "Blue"), Step::Nothing);
            assert_eq!(e.doc, was);
        }
    }
}
