//! Waits and post ends a plan file has no words for, from its orders file (`orders_file`), laid into the
//! steps a mission plays: a meeting point, a time, or until it is quiet. Each is kept in the step's go code
//! as a number below every code a plan file names, so it goes where the step goes.

use std::path::Path;

use super::orders::{Kept, Order, PlanPoint, Target, Trigger, What, Who};
use super::orders_file;
use super::steps::{Grenade, Step};
use super::{write, Start};

/// The meeting points, and the seconds a time or a quiet spell may be
pub const MOST_MEET: u8 = 9;
pub const MOST_SECONDS: u16 = 120;

/// What a wait or a post without a go code waits for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// Meeting point `n`, the team's `nth` visit of that number, from 0
    Meet { n: u8, nth: u16 },
    Time(u16),
    Quiet(u16),
}

/// The step between one kind and the next in a go code
const KIND: i32 = 1_000_000;

impl Hold {
    /// The go code that stands for it
    pub fn code(self) -> i32 {
        let (kind, value) = match self {
            Hold::Meet { n, nth } => (1, i32::from(nth) * 16 + i32::from(n)),
            Hold::Time(s) => (2, i32::from(s)),
            Hold::Quiet(s) => (3, i32::from(s)),
        };
        -(kind * KIND + value)
    }

    pub fn of(code: i32) -> Option<Hold> {
        let code = code.checked_neg().filter(|&c| c >= KIND)?;
        let value = code % KIND;
        match code / KIND {
            1 => Some(Hold::Meet { n: (value % 16) as u8, nth: u16::try_from(value / 16).ok()? }),
            2 => u16::try_from(value).ok().map(Hold::Time),
            3 => u16::try_from(value).ok().map(Hold::Quiet),
            _ => None,
        }
    }

    /// What `step` waits for, when it is one of these
    pub fn on(step: &Step) -> Option<Hold> {
        match step {
            Step::WaitFor { code } | Step::Cover { code, .. } | Step::Defend { code, .. } | Step::Snipe { code, .. } => Hold::of(*code),
            _ => None,
        }
    }
}

/// What starts a line of `Extra`: no line of a plan file has it
const EXTRA: &str = "\u{1}";

/// An order's step a plan file has no line for, carried as a line kept as written (`Step::Other`), so that the plan's
/// steps and what reads them stay as they are
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Extra {
    /// From `at`, a grenade thrown at `spot`, with no doorway
    Throw { grenade: Grenade, at: [f32; 3], spot: [f32; 3] },
    /// Through the door by `door`, the way said; the room behind is then `Extra::Clear`
    Way { way: Way, door: [f32; 3] },
    /// The clear of the room behind the door by `door`
    Clear { door: [f32; 3] },
    /// The team's search from here, until the go code or the hold `code` (-1: until nothing is left)
    Search { code: i32 },
}

/// How a door is taken
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Open,
    Breach,
    Flash,
}

impl Extra {
    pub fn step(self) -> Step {
        let line = match self {
            Extra::Throw { grenade, at, spot } => {
                let kind = if grenade == Grenade::Flashbang { "flash" } else { "frag" };
                format!("{EXTRA}throw {kind} {} {}", words(at), words(spot))
            }
            Extra::Way { way, door } => {
                let way = match way {
                    Way::Open => "open",
                    Way::Breach => "breach",
                    Way::Flash => "flash",
                };
                format!("{EXTRA}door {way} {}", words(door))
            }
            Extra::Clear { door } => format!("{EXTRA}clear - {}", words(door)),
            Extra::Search { code } => format!("{EXTRA}search {code}"),
        };
        Step::Other(line)
    }

    /// The step's order, when it is one of these
    pub fn of(step: &Step) -> Option<Extra> {
        let Step::Other(line) = step else { return None };
        let mut w = line.strip_prefix(EXTRA)?.split(' ');
        let (what, kind) = (w.next()?, w.next()?);
        let mut point = || -> Option<[f32; 3]> { Some([w.next()?.parse().ok()?, w.next()?.parse().ok()?, w.next()?.parse().ok()?]) };
        match what {
            "throw" => {
                let grenade = if kind == "flash" { Grenade::Flashbang } else { Grenade::FragGrenade };
                Some(Extra::Throw { grenade, at: point()?, spot: point()? })
            }
            "door" => {
                let way = match kind {
                    "open" => Way::Open,
                    "breach" => Way::Breach,
                    _ => Way::Flash,
                };
                Some(Extra::Way { way, door: point()? })
            }
            "search" => Some(Extra::Search { code: kind.parse().ok()? }),
            "clear" => Some(Extra::Clear { door: point()? }),
            _ => None,
        }
    }
}

fn words(p: [f32; 3]) -> String {
    format!("{} {} {}", p[0], p[1], p[2])
}

/// The trigger of a wait or a post's end that the mission plays
fn played(t: Trigger) -> bool {
    matches!(t, Trigger::Meet(_) | Trigger::Seconds(_) | Trigger::Clear { .. })
}

/// The grenade and the spot of a throw at a spot that the mission plays
fn thrown(o: &Order) -> Option<(Grenade, [f32; 3])> {
    let kind = match o.what {
        What::Flashbang => Grenade::Flashbang,
        What::Frag => Grenade::FragGrenade,
        _ => return None,
    };
    let starts = played(o.start) || matches!(o.start, Trigger::Now | Trigger::GoCode(_));
    match o.target {
        Target::Spot(spot) if starts => Some((kind, spot)),
        _ => None,
    }
}

/// The way to take a door that a point's orders say, with the clear after it: the order, the way and the door
pub fn way_of<'a>(known: impl Iterator<Item = &'a Order> + Clone) -> Option<(&'a Order, Way, [f32; 3])> {
    if !known.clone().any(|o| o.what == What::ClearRoom) {
        return None;
    }
    known.into_iter().find_map(|o| {
        let way = match o.what {
            What::OpenDoor => Way::Open,
            What::Breach => Way::Breach,
            What::Flashbang => Way::Flash,
            _ => return None,
        };
        let starts = played(o.start) || matches!(o.start, Trigger::Now | Trigger::GoCode(_));
        match o.target {
            Target::Door(door) if starts => Some((o, way, door)),
            _ => None,
        }
    })
}

fn is_post(what: What) -> bool {
    matches!(what, What::Cover | What::Defend | What::Snipe)
}

/// A team's steps with the holds of its points' orders, and how many orders are not played
pub fn lay(steps: &[Step], points: &[PlanPoint]) -> (Vec<Step>, usize) {
    let at = write::points_of_steps_at(steps).1;
    let mut out = Vec::new();
    let mut done = 0;
    let mut unplayed = 0;
    let mut met = [0u16; MOST_MEET as usize + 1];
    let mut hold = |t: Trigger| match t {
        Trigger::Meet(n) => {
            let nth = met[usize::from(n.min(MOST_MEET))];
            met[usize::from(n.min(MOST_MEET))] += 1;
            Some(Hold::Meet { n, nth })
        }
        Trigger::Seconds(s) => Some(Hold::Time(s)),
        Trigger::Clear { seconds } => Some(Hold::Quiet(seconds)),
        _ => None,
    };
    for (point, &line) in points.iter().zip(&at) {
        let known = || point.orders.iter().filter_map(|k| match k {
            Kept::Known(o) if o.who == Who::Team => Some(o),
            _ => None,
        });
        let throws: Vec<&Order> = known().filter(|o| thrown(o).is_some()).collect();
        // A point moved away from its door has no way through it
        let way = way_of(known()).filter(|&(_, _, door)| crate::sim::squad::team::step_reaches(door, point.at).is_some());
        // At a search from the point, what the point waits for is the search's end
        let search = known().find(|o| o.what == What::Search && o.target == Target::None && matches!(o.start, Trigger::Now));
        // Beside a throw at a spot or a door's way the go code's wait stands before it too
        let coded = |o: &Order| matches!(o.start, Trigger::GoCode(_)) && !(throws.is_empty() && way.is_none() && search.is_none());
        let taken = |o: &Order| way.is_some_and(|(w, ..)| std::ptr::eq(w, o) || o.what == What::ClearRoom) || search.is_some_and(|s| std::ptr::eq(s, o));
        let wait = |o: &&Order| o.what == What::Wait && (played(o.start) || coded(o));
        let ends = |o: &&Order| is_post(o.what) && o.end.is_some_and(played);
        unplayed += point.orders.iter().filter(|k| !matches!(k, Kept::Known(o) if o.is_original() || (o.who == Who::Team && (wait(&o) || ends(&o) || thrown(o).is_some() || taken(o))))).count();
        let mut code_of = |t: Trigger| match t {
            Trigger::GoCode(c) => Some(i32::from(c)),
            _ => hold(t).map(Hold::code),
        };
        let waits: Vec<i32> = known().filter(wait).filter_map(|o| code_of(o.start)).collect();
        let ended = search.map(|s| waits.first().copied().or_else(|| s.end.and_then(&mut code_of)).unwrap_or(-1));
        let mut spot_steps = Vec::new();
        for o in &throws {
            let Some((grenade, spot)) = thrown(o) else { continue };
            spot_steps.extend(code_of(o.start).map(|code| Step::WaitFor { code }));
            spot_steps.push(Extra::Throw { grenade, at: point.at, spot }.step());
        }
        if let Some((o, way, door)) = way {
            spot_steps.extend(code_of(o.start).map(|code| Step::WaitFor { code }));
            spot_steps.push(Extra::Way { way, door }.step());
            spot_steps.push(Extra::Clear { door }.step());
        }
        // The file's own line of a go code is said by what follows
        let said = waits.clone();
        let waits = if search.is_some() { Vec::new() } else { waits };
        spot_steps.extend(ended.map(|code| Extra::Search { code }.step()));
        // The way's own steps take the place of the plan line's door step
        let replaced = way.is_some() && matches!(steps.get(line), Some(Step::BreachDoor { .. } | Step::GrenadeRoom { .. }));
        let end = known().find(ends).and_then(|o| o.end).and_then(&mut hold);
        let Some(step) = steps.get(line) else { continue };
        out.extend_from_slice(&steps[done..line]);
        let moves = matches!(step, Step::MoveTo { .. });
        if moves {
            out.push(step.clone());
        } else if !waits.is_empty() || !spot_steps.is_empty() {
            // The action's own step would walk to the point and act at once: the walk comes first
            out.push(Step::MoveTo { at: point.at, flag: 0 });
        }
        out.extend(waits.iter().map(|&code| Step::WaitFor { code }));
        out.extend(spot_steps);
        done = line + 1;
        if !moves && !replaced {
            let mut step = step.clone();
            // A go code the file's line names is the post's end
            if let (Some(h), Step::Cover { code, .. } | Step::Defend { code, .. } | Step::Snipe { code, .. }) = (end, &mut step) {
                if *code < 0 {
                    *code = h.code();
                }
            }
            out.push(step);
        } else if moves && matches!(steps.get(done), Some(Step::WaitFor { code }) if said.contains(code)) && !matches!(steps.get(done + 1), Some(Step::ManipulateObject { .. })) {
            // The file's own line of that go code is said already
            done += 1;
        }
    }
    out.extend_from_slice(&steps[done..]);
    (out, unplayed)
}

/// Gives the teams of `start`, the start of the plan file `pln`, the waits and post ends of its orders
/// file. A plan with none is as it was; one whose orders file does not read is played plain
pub fn apply(start: &mut Start, pln: &Path) {
    if !orders_file::has_orders(pln) {
        return;
    }
    let loaded = match orders_file::load(pln) {
        Ok(l) => l,
        Err(e) => return start.notes.push(format!("the orders file is not read ({e:#}): the plain plan is played")),
    };
    if let Some(problem) = loaded.problem {
        return start.notes.push(format!("the orders file is not read ({problem:?}): the plain plan is played"));
    }
    let mut unplayed = 0;
    for team in &mut start.teams {
        let Some(points) = loaded.doc.route(team.number) else { continue };
        let (steps, n) = lay(&team.orders, points);
        team.orders = steps;
        unplayed += n;
    }
    if unplayed > 0 {
        start.notes.push(format!("orders not played in a mission: {unplayed}"));
    }
    if !loaded.doc.lost.is_empty() {
        start.notes.push(format!("orders that lost their point: {}", loaded.doc.lost.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::orders::tests::{order, plan};
    use crate::plan::orders::PlanDoc;

    const TEXT: &str = "MoveTo 1 0 0 0\nMoveTo 2 0 0 0\nCover 8 0 8  3 0 0 -1\nMoveTo 4 0 0 0";

    fn doc() -> PlanDoc {
        let mut doc = PlanDoc::from_plan(plan(&[(1, TEXT)]));
        doc.edit(1, |p| {
            p[1].orders = vec![Kept::Known(order(What::Wait, Target::None, Trigger::Meet(2), None))];
            p[2].orders = vec![Kept::Known(order(What::Cover, Target::Spot([8.0, 0.0, 8.0]), Trigger::Now, Some(Trigger::Seconds(20))))];
            p[3].orders = vec![
                Kept::Known(order(What::Wait, Target::None, Trigger::Meet(2), None)),
                Kept::Known(order(What::Look, Target::None, Trigger::Now, None)),
            ];
        });
        doc
    }

    fn codes(steps: &[Step]) -> Vec<Option<Hold>> {
        steps.iter().map(Hold::on).collect()
    }

    #[test]
    fn a_hold_is_a_go_code_below_every_code_of_a_plan_file() {
        for h in [Hold::Meet { n: 9, nth: 300 }, Hold::Meet { n: 1, nth: 0 }, Hold::Time(1), Hold::Time(120), Hold::Quiet(5)] {
            assert!(h.code() < -999, "{h:?}");
            assert_eq!(Hold::of(h.code()), Some(h));
        }
        for code in [-1, 0, 3, 4, i32::MIN, -999_999] {
            assert_eq!(Hold::of(code), None, "{code}");
        }
    }

    #[test]
    fn the_orders_go_into_the_steps_at_their_points() {
        let doc = doc();
        let steps = doc.plain_plan().teams[0].orders.clone();
        let (out, unplayed) = lay(&steps, doc.route(1).unwrap());
        assert_eq!(unplayed, 1, "the look");
        let meet = |nth| Some(Hold::Meet { n: 2, nth });
        // A move, a move and its wait, the cover, a move and its wait
        assert_eq!(codes(&out), [None, None, meet(0), Some(Hold::Time(20)), None, meet(1)], "{out:?}");
        assert_eq!(out.len(), steps.len() + 2);
    }

    #[test]
    fn a_wait_before_an_action_walks_to_the_point_first() {
        let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nBreachDoor 2 0 0 -1")]));
        doc.edit(1, |p| p[1].orders.insert(0, Kept::Known(order(What::Wait, Target::None, Trigger::Clear { seconds: 5 }, None))));
        let steps = doc.plain_plan().teams[0].orders.clone();
        let (out, _) = lay(&steps, doc.route(1).unwrap());
        let n = out.len();
        assert!(matches!(out[n - 3], Step::MoveTo { at, .. } if at == [2.0, 0.0, 0.0]), "{out:?}");
        assert_eq!(Hold::on(&out[n - 2]), Some(Hold::Quiet(5)));
        assert!(matches!(out[n - 1], Step::BreachDoor { n: -1, .. }));
    }

    #[test]
    fn a_plan_is_laid_from_its_orders_file_and_played_plain_without_one() {
        let dir = tempfile::tempdir().unwrap();
        let pln = dir.path().join("a.pln");
        let start_of = || {
            let mut start = Start { teams: vec![crate::plan::TeamPlan { number: 1, orders: crate::plan::read(&pln).unwrap().teams[0].orders.clone(), ..Default::default() }], ..Default::default() };
            apply(&mut start, &pln);
            start
        };
        orders_file::save(&doc(), &pln).unwrap();
        let start = start_of();
        assert_eq!(start.teams[0].orders.iter().filter(|s| Hold::on(s).is_some()).count(), 3);
        assert_eq!(start.notes, ["orders not played in a mission: 1"]);
        std::fs::write(orders_file::path_of(&pln), "{").unwrap();
        let start = start_of();
        assert_eq!(start.teams[0].orders, crate::plan::read(&pln).unwrap().teams[0].orders);
        assert!(start.notes[0].contains("the plain plan is played"), "{:?}", start.notes);
        std::fs::remove_file(orders_file::path_of(&pln)).unwrap();
        let start = start_of();
        assert_eq!(start.teams[0].orders, crate::plan::read(&pln).unwrap().teams[0].orders);
        assert!(start.notes.is_empty());
    }

    #[test]
    fn a_throw_at_a_spot_is_a_step_after_the_walk_and_its_waits() {
        let spot = [9.0, 0.0, 9.0];
        let frag = |start| Kept::Known(order(What::Frag, Target::Spot(spot), start, None));
        let thrown = Extra::Throw { grenade: crate::plan::Grenade::FragGrenade, at: [2.0, 0.0, 0.0], spot }.step();
        assert!(matches!(Extra::of(&thrown), Some(Extra::Throw { at, spot: s, .. }) if at == [2.0, 0.0, 0.0] && s == spot));
        for (start, wait) in [(Trigger::Now, None), (Trigger::Seconds(3), Some(Hold::Time(3).code())), (Trigger::Meet(2), Some(Hold::Meet { n: 2, nth: 0 }.code())), (Trigger::Clear { seconds: 5 }, Some(Hold::Quiet(5).code())), (Trigger::GoCode(1), Some(1))] {
            let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 2 0 0 0\nMoveTo 4 0 0 0")]));
            doc.edit(1, |p| p[1].orders = vec![frag(start)]);
            let steps = doc.plain_plan().teams[0].orders.clone();
            let (out, unplayed) = lay(&steps, doc.route(1).unwrap());
            assert_eq!(unplayed, 0, "{start:?}");
            let k = out.iter().position(|s| *s == thrown).unwrap_or_else(|| panic!("{start:?} {out:?}"));
            let walk = k - 1 - usize::from(wait.is_some());
            assert!(matches!(out[walk], Step::MoveTo { at, .. } if at == [2.0, 0.0, 0.0]), "{start:?} {out:?}");
            if let Some(code) = wait {
                assert_eq!(out[k - 1], Step::WaitFor { code }, "{start:?} {out:?}");
            }
            assert_eq!(out.len(), steps.len() + 1 + usize::from(wait.is_some()), "{out:?}");
        }
    }

    // The page's go code is a wait beside the throw, which the plan file holds: it stands before the throw
    #[test]
    fn a_go_code_beside_a_throw_at_a_spot_is_waited_for_before_it() {
        let spot = [9.0, 0.0, 9.0];
        let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 2 0 0 0\nMoveTo 4 0 0 0")]));
        doc.edit(1, |p| p[1].orders = vec![
            Kept::Known(order(What::Flashbang, Target::Spot(spot), Trigger::Now, None)),
            Kept::Known(order(What::Wait, Target::None, Trigger::GoCode(2), None)),
        ]);
        let steps = doc.plain_plan().teams[0].orders.clone();
        let (out, unplayed) = lay(&steps, doc.route(1).unwrap());
        assert_eq!(unplayed, 0);
        let k = out.iter().position(|s| Extra::of(s).is_some()).unwrap();
        assert_eq!(out[k - 1], Step::WaitFor { code: 2 }, "{out:?}");
        assert_eq!(out.iter().filter(|s| matches!(s, Step::WaitFor { .. })).count(), 1, "once: {out:?}");
    }

    #[test]
    fn a_way_to_take_a_door_is_the_walk_the_way_and_the_clear() {
        let door = [2.0, 0.0, 1.0];
        let clear = Extra::Clear { door }.step();
        for (what, way, line) in [
            (What::OpenDoor, Way::Open, "MoveTo 2 0 0 0"),
            (What::Flashbang, Way::Flash, "GrenadeRoom Flashbang -1 2 0 0"),
            (What::Breach, Way::Breach, "BreachDoor 2 0 0 -1"),
        ] {
            let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 2 0 0 0\nMoveTo 4 0 0 0")]));
            doc.edit(1, |p| p[1].orders = vec![
                Kept::Known(order(what, Target::Door(door), Trigger::Now, None)),
                Kept::Known(order(What::ClearRoom, Target::None, Trigger::Now, None)),
            ]);
            let steps = doc.plain_plan().teams[0].orders.clone();
            let line = crate::plan::steps::parse_step(line);
            let k = steps.iter().position(|s| *s == line).expect("the plain plan");
            let (out, unplayed) = lay(&steps, doc.route(1).unwrap());
            assert_eq!(unplayed, 0, "{way:?}");
            let taken = Extra::Way { way, door }.step();
            let k = k + 1;
            assert!(matches!(out[k - 1], Step::MoveTo { at, .. } if at == [2.0, 0.0, 0.0]), "{way:?} {out:?}");
            assert_eq!(out[k..k + 2], [taken, clear.clone()], "{way:?} {out:?}");
            assert_eq!(out.len(), steps.len() + 2, "{way:?} {out:?}");
        }
    }

    #[test]
    fn a_go_code_of_a_way_to_take_a_door_is_waited_for_before_it() {
        let door = [2.0, 0.0, 1.0];
        let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 2 0 0 0")]));
        doc.edit(1, |p| p[1].orders = vec![
            Kept::Known(order(What::Flashbang, Target::Door(door), Trigger::Now, None)),
            Kept::Known(order(What::ClearRoom, Target::None, Trigger::Now, None)),
            Kept::Known(order(What::Wait, Target::None, Trigger::GoCode(1), None)),
        ]);
        let steps = doc.plain_plan().teams[0].orders.clone();
        let (out, _) = lay(&steps, doc.route(1).unwrap());
        let k = out.iter().position(|s| Extra::of(s).is_some()).unwrap();
        assert_eq!(out[k - 1], Step::WaitFor { code: 1 }, "{out:?}");
        assert_eq!(out.iter().filter(|s| matches!(s, Step::WaitFor { .. } | Step::GrenadeRoom { .. })).count(), 1, "{out:?}");
    }

    #[test]
    fn a_way_is_not_taken_to_a_door_the_point_has_been_moved_away_from() {
        let door = [900.0, 0.0, 0.0];
        for what in [What::OpenDoor, What::Flashbang, What::Breach] {
            let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 2 0 0 0\nMoveTo 4 0 0 0")]));
            doc.edit(1, |p| p[1].orders = vec![
                Kept::Known(order(what, Target::Door(door), Trigger::Now, None)),
                Kept::Known(order(What::ClearRoom, Target::None, Trigger::Now, None)),
            ]);
            let steps = doc.plain_plan().teams[0].orders.clone();
            let (out, unplayed) = lay(&steps, doc.route(1).unwrap());
            assert!(out.iter().all(|s| Extra::of(s).is_none()), "{what:?} {out:?}");
            assert!(unplayed > 0, "{what:?}");
        }
    }

    #[test]
    fn a_search_from_here_is_a_step_after_the_walk_and_the_points_wait_is_its_end() {
        for (start, code) in [(None, -1), (Some(Trigger::Seconds(9)), Hold::Time(9).code()), (Some(Trigger::GoCode(1)), 1)] {
            let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 2 0 0 0\nMoveTo 4 0 0 0")]));
            doc.edit(1, |p| {
                p[1].orders = vec![Kept::Known(order(What::Search, Target::None, Trigger::Now, None))];
                p[1].orders.extend(start.map(|t| Kept::Known(order(What::Wait, Target::None, t, None))));
            });
            let steps = doc.plain_plan().teams[0].orders.clone();
            let (out, unplayed) = lay(&steps, doc.route(1).unwrap());
            assert_eq!(unplayed, 0, "{start:?}");
            let k = out.iter().position(|s| *s == Extra::Search { code }.step()).unwrap_or_else(|| panic!("{start:?} {out:?}"));
            assert!(matches!(out[k - 1], Step::MoveTo { at, .. } if at == [2.0, 0.0, 0.0]), "{start:?} {out:?}");
            assert!(!out.iter().any(|s| matches!(s, Step::WaitFor { .. })), "{start:?} {out:?}");
        }
    }
}
