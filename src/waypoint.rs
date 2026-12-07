//! The next point of the player's team's plan, for the HUD's waypoint: which points the plan
//! has, their action words, and how far along the plan the player is. Pure: the drawing is the
//! modern HUD's (`hud_modern`).

use crate::plan::steps::{Grenade, Step};

type V3 = [f32; 3];

/// A point is drawn this far above where it is on the floor (plan points sit about 10 over it):
/// a little under eye height (165), so the dot is at about crosshair level but not on the
/// crosshair (2026-12-07)
pub const LIFT: f32 = 130.0;
/// The player has reached a point within this far across the floor, and this far up or down
pub const REACH_ACROSS: f32 = 120.0;
pub const REACH_VERTICAL: f32 = 150.0;
/// How many points ahead of the cursor are looked at for one the player has reached
pub const LOOK_AHEAD: usize = 4;
/// A move of more than this in a frame is a jump (a teleport, a respawn, a load): the cursor is
/// placed again
pub const JUMP: f32 = 400.0;
/// A plan point stands this far over the floor it is on, where the plan's own height is not to be
/// trusted (see `on_floor`)
pub const PLAN_RISE: f32 = 20.0;
/// How many map units to a metre
pub const UNITS_PER_METRE: f32 = 100.0;

/// What the team does at a point, as the HUD says it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionWord {
    /// Wait for go code 0 to 3, Alpha to Delta
    Wait(u8),
    Flashbang,
    Frag,
    Breach,
    Snipe,
    Cover,
    Defend,
    Object,
}

impl ActionWord {
    /// The word over the dot: WAIT ALPHA, BREACH
    pub fn text(self) -> String {
        match self {
            ActionWord::Wait(c) => format!("WAIT {}", code_word(c)),
            ActionWord::Flashbang => "FLASHBANG".to_string(),
            ActionWord::Frag => "FRAG".to_string(),
            ActionWord::Breach => "BREACH".to_string(),
            ActionWord::Snipe => "SNIPE".to_string(),
            ActionWord::Cover => "COVER".to_string(),
            ActionWord::Defend => "DEFEND".to_string(),
            ActionWord::Object => "OBJECT".to_string(),
        }
    }

    /// The caption while the player is on the point: WAIT - ALPHA, BREACH
    pub fn caption(self) -> String {
        match self {
            ActionWord::Wait(c) => format!("WAIT - {}", code_word(c)),
            other => other.text(),
        }
    }

    /// The go code that releases it, if it waits for one
    pub fn code(self) -> Option<usize> {
        match self {
            ActionWord::Wait(c) => Some(c as usize),
            _ => None,
        }
    }
}

fn code_word(c: u8) -> &'static str {
    ["ALPHA", "BRAVO", "CHARLIE", "DELTA"][(c as usize).min(3)]
}

/// One point of the route
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waypoint {
    pub at: V3,
    pub action: Option<ActionWord>,
    /// The plan step that gave the point
    pub step: usize,
}

/// The route a plan makes. A `MoveTo`, `Cover`, `Defend`, `Snipe` or `BreachDoor` gives a point at
/// its place; a `WaitFor`, `GrenadeRoom` or `ManipulateObject` gives none: it is the action of the
/// point before it. A point's word is its own step's, else its first following action step's.
pub fn route(steps: &[Step]) -> Vec<Waypoint> {
    let mut out: Vec<Waypoint> = Vec::new();
    // Whether the last point still has no word
    let mut open = false;
    for (i, step) in steps.iter().enumerate() {
        let (at, own) = match step {
            Step::MoveTo { at, .. } => (Some(*at), None),
            Step::Cover { at, .. } => (Some(*at), Some(ActionWord::Cover)),
            Step::Defend { at, .. } => (Some(*at), Some(ActionWord::Defend)),
            Step::Snipe { at, .. } => (Some(*at), Some(ActionWord::Snipe)),
            Step::BreachDoor { at, .. } => (Some(*at), Some(ActionWord::Breach)),
            _ => (None, None),
        };
        if let Some(at) = at {
            out.push(Waypoint { at, action: own, step: i });
            open = own.is_none();
            continue;
        }
        let word = match step {
            Step::WaitFor { code } if (0..=3).contains(code) => Some(ActionWord::Wait(*code as u8)),
            Step::GrenadeRoom { grenade: Grenade::Flashbang, .. } => Some(ActionWord::Flashbang),
            Step::GrenadeRoom { grenade: Grenade::FragGrenade, .. } => Some(ActionWord::Frag),
            Step::ManipulateObject { .. } => Some(ActionWord::Object),
            _ => None,
        };
        if let (Some(word), true, Some(last)) = (word, open, out.last_mut()) {
            last.action = Some(word);
            open = false;
        }
    }
    out
}

/// Puts each point of `route` on the floor the teams walk to for it: the highest walkable surface at
/// or below 100 above the plan's height, as the teams' own moves find their goal (`ground` gives
/// that surface for a place and a top height). The plans of some levels set a point 140 to 210 above
/// its floor (the Japanese embassy's upper floors), so a player standing on the floor was never
/// within `REACH_VERTICAL` of it and the cursor stopped there for good. A point with no floor
/// keeps its own height.
pub fn on_floor(route: &mut [Waypoint], ground: impl Fn(f32, f32, f32) -> Option<f32>) {
    for p in route {
        if let Some(y) = ground(p.at[0], p.at[2], p.at[1] + 100.0) {
            p.at[1] = y + PLAN_RISE;
        }
    }
}

/// Whether feet at `feet` have reached `at`
pub fn reached(feet: V3, at: V3) -> bool {
    let (dx, dz) = (feet[0] - at[0], feet[2] - at[2]);
    (dx * dx + dz * dz).sqrt() <= REACH_ACROSS && (feet[1] - at[1]).abs() <= REACH_VERTICAL
}

/// "6m": the distance in metres, rounded, at least 1
pub fn distance_text(units: f32) -> String {
    format!("{}m", ((units / UNITS_PER_METRE).round() as i64).max(1))
}

/// How far along the route the player is
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Cursor {
    /// The point to go to now (past the end: the plan is done)
    pub next: usize,
    /// When the player came to the point `next`, while on it
    pub arrived: Option<f32>,
    /// Where the player was last time
    pub at: Option<V3>,
}

impl Cursor {
    /// Moves on for feet at `feet` at time `now`: the furthest point reached among the next
    /// `LOOK_AHEAD` is passed (never back, except after a jump). A point with an action holds the cursor while the
    /// player is on it, until they leave or its go code is given (`codes`, when each go code was
    /// last given); a plain move is passed at once.
    pub fn advance(&mut self, route: &[Waypoint], feet: V3, now: f32, codes: [f32; 4]) {
        // The first look, and after a jump: the nearest point of the whole route
        let jumped = self.at.is_none_or(|p| (p[0] - feet[0]).hypot(p[2] - feet[2]) > JUMP || (p[1] - feet[1]).abs() > JUMP);
        self.at = Some(feet);
        if jumped {
            let d = |w: &Waypoint| (w.at[0] - feet[0]).powi(2) + (w.at[1] - feet[1]).powi(2) + (w.at[2] - feet[2]).powi(2);
            self.next = route.iter().enumerate().min_by(|a, b| d(a.1).total_cmp(&d(b.1))).map_or(0, |(i, _)| i);
            self.arrived = None;
        }
        // Left a point they were on: on to the next
        if let (Some(_), Some(p)) = (self.arrived, route.get(self.next)) {
            if !reached(feet, p.at) {
                self.next += 1;
                self.arrived = None;
            }
        }
        let end = (self.next + LOOK_AHEAD + 1).min(route.len());
        let Some(i) = (self.next..end).rev().find(|&i| reached(feet, route[i].at)) else { return };
        if route[i].action.is_none() {
            self.next = i + 1;
            self.arrived = None;
            return;
        }
        // On an action point
        if i != self.next || self.arrived.is_none() {
            self.next = i;
            self.arrived = Some(now);
        }
        if let (Some(code), Some(since)) = (route[i].action.and_then(ActionWord::code), self.arrived) {
            if codes[code] >= since {
                self.next = i + 1;
                self.arrived = None;
            }
        }
    }

    /// The player skips the point being gone to: the cursor goes on to the next (past the last
    /// there is nothing to skip: the plan is done), whether or not the player has reached it
    pub fn skip(&mut self, route: &[Waypoint]) {
        if self.next < route.len() {
            self.next += 1;
        }
        self.arrived = None;
    }

    /// The caption while the player is on the point: its word; none when they are outside the
    /// reach (the dot keeps its word then) or the point is a plain move
    pub fn caption(&self, route: &[Waypoint], feet: V3) -> Option<String> {
        let p = route.get(self.next)?;
        if reached(feet, p.at) { p.action.map(ActionWord::caption) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::steps::RoeMode;
    use std::path::Path;

    fn mv(x: f32) -> Step {
        Step::MoveTo { at: [x, 0.0, 0.0], flag: 0 }
    }

    const NEVER: [f32; 4] = [f32::NEG_INFINITY; 4];

    #[test]
    fn each_move_cover_defend_snipe_and_breach_is_a_point_and_nothing_else() {
        let steps = vec![
            Step::Mode(RoeMode::Engage),
            mv(0.0),
            Step::Cover { at: [1.0, 0.0, 0.0], watch: [0.0; 3], code: 0 },
            Step::Defend { at: [2.0, 0.0, 0.0], code: 0 },
            Step::Snipe { at: [3.0, 0.0, 0.0], target: [0.0; 3], code: 0 },
            Step::BreachDoor { at: [4.0, 0.0, 0.0], n: -1 },
            Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at: [5.0, 0.0, 0.0] },
            Step::Other("x".into()),
        ];
        let r = route(&steps);
        assert_eq!(r.len(), 5, "a grenade step, a mode and an unknown line give no point");
        assert_eq!(r.iter().map(|p| p.at[0]).collect::<Vec<_>>(), vec![0.0, 1.0, 2.0, 3.0, 4.0]);
        assert_eq!(r.iter().map(|p| p.action).collect::<Vec<_>>(), vec![None, Some(ActionWord::Cover), Some(ActionWord::Defend), Some(ActionWord::Snipe), Some(ActionWord::Breach)]);
    }

    #[test]
    fn a_wait_or_a_grenade_after_a_move_is_that_points_action() {
        let r = route(&[mv(0.0), mv(1.0), Step::WaitFor { code: 0 }, mv(2.0), Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at: [9.0; 3] }, mv(3.0), Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: 0, at: [9.0; 3] }]);
        assert_eq!(r.len(), 4);
        assert_eq!(r[0].action, None);
        assert_eq!(r[1].action, Some(ActionWord::Wait(0)));
        assert_eq!(r[1].action.unwrap().text(), "WAIT ALPHA");
        assert_eq!(r[2].action, Some(ActionWord::Flashbang));
        assert_eq!(r[3].action, Some(ActionWord::Frag));
        // The first action step stays: a later one does not replace it
        let r = route(&[mv(0.0), Step::WaitFor { code: 2 }, Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at: [9.0; 3] }]);
        assert_eq!(r[0].action, Some(ActionWord::Wait(2)));
        // No point before it: ignored
        assert!(route(&[Step::WaitFor { code: 1 }]).is_empty());
        // A wait for no code named (-1) is no word
        assert_eq!(route(&[mv(0.0), Step::WaitFor { code: -1 }])[0].action, None);
    }

    #[test]
    fn the_distance_is_in_whole_metres_and_never_under_one() {
        assert_eq!(distance_text(600.0), "6m");
        assert_eq!(distance_text(640.0), "6m");
        assert_eq!(distance_text(660.0), "7m");
        assert_eq!(distance_text(10.0), "1m");
    }

    fn far_route() -> Vec<Waypoint> {
        route(&(0..10).map(|i| mv(i as f32 * 400.0)).collect::<Vec<_>>())
    }

    #[test]
    fn the_cursor_passes_a_point_reached_and_never_goes_back() {
        let r = far_route();
        let mut c = Cursor::default();
        c.advance(&r, [-1000.0, 0.0, 0.0], 0.0, NEVER);
        assert_eq!(c.next, 0, "nothing reached");
        c.advance(&r, [50.0, 0.0, 0.0], 1.0, NEVER);
        assert_eq!(c.next, 1);
        // Back at the start: the cursor stays
        c.advance(&r, [0.0, 0.0, 0.0], 2.0, NEVER);
        assert_eq!(c.next, 1);
        // The reach is 120 across and 150 up
        c.advance(&r, [400.0, 151.0, 0.0], 3.0, NEVER);
        assert_eq!(c.next, 1);
        c.advance(&r, [400.0 + 119.0, 149.0, 0.0], 3.0, NEVER);
        assert_eq!(c.next, 2);
    }

    #[test]
    fn the_cursor_skips_ahead_to_the_furthest_reached_of_the_next_four() {
        let r = far_route();
        let mut c = Cursor { at: Some([1200.0, 0.0, 0.0]), ..Cursor::default() };
        c.advance(&r, [3.0 * 400.0, 0.0, 0.0], 0.0, NEVER);
        assert_eq!(c.next, 4);
        // A point 5 ahead is not looked at
        let at = |x: f32| Cursor { at: Some([x, 0.0, 0.0]), ..Cursor::default() };
        let mut c = at(5.0 * 400.0);
        c.advance(&r, [5.0 * 400.0, 0.0, 0.0], 0.0, NEVER);
        assert_eq!(c.next, 0);
        let mut c = at(4.0 * 400.0);
        c.advance(&r, [4.0 * 400.0, 0.0, 0.0], 0.0, NEVER);
        assert_eq!(c.next, 5);
    }

    #[test]
    fn an_action_point_holds_the_cursor_while_the_player_is_on_it() {
        let r = route(&[mv(0.0), mv(400.0), Step::WaitFor { code: 0 }, mv(800.0), mv(1200.0)]);
        let mut c = Cursor::default();
        c.advance(&r, [400.0, 0.0, 0.0], 5.0, NEVER);
        assert_eq!((c.next, c.arrived), (1, Some(5.0)), "on the wait point: it stays the target");
        c.advance(&r, [420.0, 0.0, 0.0], 6.0, NEVER);
        assert_eq!(c.next, 1);
        // The go code arrives after they came
        c.advance(&r, [420.0, 0.0, 0.0], 7.0, [7.0, f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY]);
        assert_eq!(c.next, 2);
        // Or they leave it
        let mut c = Cursor::default();
        c.advance(&r, [400.0, 0.0, 0.0], 5.0, NEVER);
        c.advance(&r, [650.0, 0.0, 0.0], 6.0, NEVER);
        assert_eq!(c.next, 2);
    }

    #[test]
    fn the_caption_is_empty_two_metres_outside_the_reach_and_present_inside_it() {
        let r = route(&[mv(0.0), Step::WaitFor { code: 0 }, mv(2000.0)]);
        let mut c = Cursor::default();
        let outside = [REACH_ACROSS + 200.0, 0.0, 0.0];
        c.advance(&r, outside, 0.0, NEVER);
        assert_eq!(c.caption(&r, outside), None, "travelling to it: the word stays on the dot");
        let inside = [REACH_ACROSS - 20.0, 0.0, 0.0];
        c.advance(&r, inside, 1.0, NEVER);
        assert_eq!(c.caption(&r, inside).as_deref(), Some("WAIT - ALPHA"));
        // Leaving it hides the caption again
        c.advance(&r, outside, 2.0, NEVER);
        assert_eq!(c.caption(&r, outside), None);
        // A plain move has none even on it
        let r = route(&[mv(0.0), mv(1000.0)]);
        let c = Cursor::default();
        assert_eq!(c.caption(&r, [0.0; 3]), None);
    }

    #[test]
    fn the_first_look_and_a_jump_place_the_cursor_at_the_nearest_point() {
        let r = far_route();
        // Loaded, or put, at point 6's: the cursor is there at once (and passes it as reached)
        let mut c = Cursor::default();
        c.advance(&r, [6.0 * 400.0 + 200.0, 0.0, 0.0], 0.0, NEVER);
        assert_eq!(c.next, 6, "nearest to the first place, not yet reached");
        // A step of a few metres is walking, not a jump
        c.advance(&r, [6.0 * 400.0 + 100.0, 0.0, 0.0], 1.0, NEVER);
        assert_eq!(c.next, 7);
        // A put of 20 metres back is a jump: placed again, there
        c.advance(&r, [1.0 * 400.0 - 150.0, 0.0, 0.0], 2.0, NEVER);
        assert_eq!(c.next, 1);
    }

    #[test]
    fn a_point_set_high_over_its_floor_is_put_on_the_floor_the_teams_walk_to() {
        // The embassy's plans set points 180 and 210 over the floor: a player on it is out of reach
        let mut r = route(&[Step::MoveTo { at: [0.0, 33294.5, 0.0], flag: 0 }, Step::MoveTo { at: [10.0, 100.0, 0.0], flag: 0 }]);
        let feet = [0.0, 33114.5, 0.0];
        assert!(!reached(feet, r[0].at), "the plan's own height is out of reach");
        // The floors under the first are 33114.5 and, 170 over the point, 33465
        let ground = |x: f32, _z: f32, top: f32| if x == 0.0 { [33465.0, 33114.5].into_iter().find(|f| *f <= top) } else { None };
        on_floor(&mut r, ground);
        assert_eq!(r[0].at[1], 33114.5 + PLAN_RISE);
        assert!(reached(feet, r[0].at));
        assert_eq!(r[1].at[1], 100.0, "no floor: the point keeps its height");
    }

    #[test]
    fn skipping_goes_to_the_next_point_and_stops_at_the_end() {
        let r = far_route();
        let mut c = Cursor::default();
        c.advance(&r, [-1000.0, 0.0, 0.0], 0.0, NEVER);
        c.skip(&r);
        assert_eq!((c.next, c.arrived), (1, None));
        // Held on an action point: the skip lets go of it
        let r2 = route(&[mv(0.0), Step::WaitFor { code: 0 }, mv(400.0)]);
        let mut c = Cursor::default();
        c.advance(&r2, [0.0, 0.0, 0.0], 1.0, NEVER);
        assert_eq!((c.next, c.arrived), (0, Some(1.0)));
        c.skip(&r2);
        assert_eq!((c.next, c.arrived), (1, None));
        c.skip(&r2);
        c.skip(&r2);
        assert_eq!(c.next, 2, "past the last point there is nothing to skip");
    }

    /// The embassy levels' plans (cl01, and bt02, the Japanese embassy), played by the player: a
    /// point 140 to 210 over its floor was never reached from the floor, and the cursor stopped
    /// at the first run of five such points for good. Needs the game's data.
    #[test]
    fn every_point_of_the_embassy_plans_is_reached_from_the_floor_under_it() {
        use crate::collision::{CollisionWorld, Params};
        let Ok(dir) = std::fs::read_dir("data/plan") else { return };
        let mut files: Vec<_> = dir.flatten().map(|e| e.path()).collect();
        files.sort();
        let mut worlds: std::collections::HashMap<String, CollisionWorld> = Default::default();
        let (mut points, mut unreached_raw) = (0, 0);
        for f in files {
            let Ok(plan) = crate::plan::read(&f) else { continue };
            let level = plan.dir.to_ascii_lowercase();
            if level != "cl01" && level != "bt02" {
                continue;
            }
            if !worlds.contains_key(&level) {
                let Some(map) = crate::util::find_path(Path::new("data/map"), &format!("{level}/{level}.map")) else { return };
                worlds.insert(level.clone(), CollisionWorld::from_map(&crate::map::read(&map).unwrap(), Params::default()));
            }
            let world = &worlds[&level];
            for t in &plan.teams {
                let skip = t.orders.iter().take_while(|s| matches!(s, Step::Mode(_) | Step::Speed(_))).count();
                let raw = route(&t.orders[skip..]);
                let mut floored = raw.clone();
                on_floor(&mut floored, |x, z, top| world.ground_at(x, z, top));
                for (a, b) in raw.iter().zip(&floored) {
                    points += 1;
                    // The floor a team walks to: the player stands on it, at the point's x and z
                    let floor = world.ground_at(a.at[0], a.at[2], a.at[1] + 100.0).unwrap_or_else(|| panic!("{}: no floor under {:?}", f.display(), a.at));
                    let feet = [a.at[0], floor, a.at[2]];
                    unreached_raw += !reached(feet, a.at) as usize;
                    assert!(reached(feet, b.at), "{}: {:?} is not reached from its floor", f.display(), a.at);
                }
            }
        }
        assert!(points > 0);
        println!("{points} embassy route points, {unreached_raw} out of reach at the plan's own height");
    }
}
