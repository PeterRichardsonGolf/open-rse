//! PLAY in the 3D view: a walk along the chosen team's route as its legs are drawn. In LOOK the
//! camera goes at a man's eye height; on the tilted view a marker does. A leg whose way is not
//! found is walked straight.

use super::plan_mesh::V3;
use super::plan_page::PlanPage;
use crate::plan::orders::PlanPoint;
use crate::plan::write::Action;

/// The walk's pace, units a second
pub const WALK_PACE: f32 = 600.0;
/// No leg takes longer than this, seconds
pub const LEG_MOST: f32 = 4.0;
/// The stop at a point with an aim, seconds
pub const AIM_STOP: f32 = 1.0;

/// The time the walk takes to turn most of the way to a new heading, seconds
const TURN_EASE: f32 = 0.25;

/// One point of the walk's line: a point of the chain, on the floor
struct Vert {
    feet: V3,
    /// Its place among the team's points; none for a route point
    k: Option<usize>,
    /// Where its man looks, when the point has an aim
    aim: Option<V3>,
    /// The pace from here to the next point
    pace: f32,
}

/// A walk under way, or stopped part way
pub struct Walk {
    team: usize,
    /// The chain walked: an edit leaves it behind
    chain: Vec<PlanPoint>,
    line: Vec<Vert>,
    /// The part of the line walked now, and how far along it
    at: usize,
    along: f32,
    /// The stop still to stand
    wait: f32,
    /// The walk's own heading: the player's turn is over and above it
    heading: f32,
    /// The point last passed
    k: usize,
}

fn lerp(a: V3, b: V3, t: f32) -> V3 {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn long(a: V3, b: V3) -> f32 {
    (0..3).map(|i| (b[i] - a[i]).powi(2)).sum::<f32>().sqrt()
}

/// The game map's turn towards a place: forward is (-sin, cos)
fn towards(from: V3, to: V3) -> Option<f32> {
    let (x, z) = (to[0] - from[0], to[2] - from[2]);
    (x.hypot(z) >= 1.0).then(|| (-x).atan2(z))
}

impl Walk {
    fn feet(&self) -> V3 {
        let a = &self.line[self.at];
        match self.line.get(self.at + 1) {
            Some(b) => lerp(a.feet, b.feet, (self.along / long(a.feet, b.feet).max(f32::EPSILON)).min(1.0)),
            None => a.feet,
        }
    }

    /// Where the walk looks: along the aim while it stands at one, else down the line
    fn facing(&self) -> Option<f32> {
        let here = &self.line[self.at];
        match here.aim.filter(|_| self.wait > 0.0) {
            Some(aim) => towards(here.feet, aim),
            None => self.line[self.at..].windows(2).find_map(|w| towards(w[0].feet, w[1].feet)),
        }
    }
}

impl PlanPage {
    /// The walk from the chosen point to the route's end; none when there is nowhere to go
    fn walk_from_here(&self) -> Option<Walk> {
        let team = self.ed.team;
        let k = self.ed.chosen()?;
        let id = self.ed.chosen_point()?.id;
        let chain = self.ed.chain(team).to_vec();
        let first = chain.iter().position(|q| q.id == id && !q.route)?;
        let mut placed = k;
        let mut line: Vec<Vert> = chain[first..].iter().map(|q| {
            let n = (!q.route).then(|| {
                placed += 1;
                placed - 1
            });
            let plain = q.plain();
            let aim = (!q.route && matches!(plain.action, Action::Snipe | Action::Cover)).then_some(plain.aim);
            Vert { feet: self.foot(q.at), k: n, aim, pace: WALK_PACE }
        }).collect();
        if line.len() < 2 {
            return None;
        }
        // A long leg goes faster, to take no longer than the most
        let mut from = 0;
        for to in 1..line.len() {
            if line[to].k.is_none() && to + 1 < line.len() {
                continue;
            }
            let length: f32 = line[from..=to].windows(2).map(|w| long(w[0].feet, w[1].feet)).sum();
            let pace = WALK_PACE.max(length / LEG_MOST);
            line[from..to].iter_mut().for_each(|v| v.pace = pace);
            from = to;
        }
        let wait = if line[0].aim.is_some() { AIM_STOP } else { 0.0 };
        let heading = self.solid.look.map_or(0.0, |l| l.yaw);
        Some(Walk { team, chain, line, at: 0, along: 0.0, wait, heading, k })
    }

    /// Drop a walk that an edit, another team or another point chosen has left behind
    pub(super) fn walk_keep(&mut self) {
        let Some(w) = &self.solid.walk else { return };
        if w.team != self.ed.team || self.ed.chosen() != Some(w.k) || self.ed.chain(w.team) != w.chain.as_slice() {
            (self.solid.walk, self.playing) = (None, None);
        }
    }

    /// One frame of the walk
    pub(super) fn walk_step(&mut self, dt: f32) {
        self.walk_keep();
        if self.playing.is_none() {
            return;
        }
        let Some(mut w) = self.solid.walk.take().or_else(|| self.walk_from_here()) else {
            self.playing = None;
            return;
        };
        let mut left = dt;
        while left > 0.0 {
            if w.wait > 0.0 {
                let stood = left.min(w.wait);
                (w.wait, left) = (w.wait - stood, left - stood);
                continue;
            }
            let Some(next) = w.line.get(w.at + 1) else { break };
            let rest = long(w.line[w.at].feet, next.feet) - w.along;
            let pace = w.line[w.at].pace;
            if rest > pace * left {
                w.along += pace * left;
                break;
            }
            left -= rest.max(0.0) / pace;
            (w.at, w.along) = (w.at + 1, 0.0);
            if let Some(k) = w.line[w.at].k {
                w.k = k;
                self.pass(k);
                if w.line[w.at].aim.is_some() {
                    w.wait = AIM_STOP;
                }
            }
        }
        if let Some(to) = w.facing() {
            let turn = std::f32::consts::TAU;
            let by = ((to - w.heading + turn / 2.0).rem_euclid(turn) - turn / 2.0) * (1.0 - (-dt / TURN_EASE).exp());
            w.heading += by;
            if let Some(l) = &mut self.solid.look {
                l.yaw = (l.yaw + by).rem_euclid(turn);
            }
        }
        if w.at + 1 == w.line.len() && w.wait <= 0.0 {
            self.playing = None;
        } else {
            self.solid.walk = Some(w);
        }
    }

    /// The walk passes point `k`: it is the chosen one and its floor shows. The view stays the player's
    fn pass(&mut self, k: usize) {
        self.ed.choose(k);
        if let Some(f) = self.ed.chosen_point().map(|p| p.at).and_then(|at| self.floor_of(at)) {
            self.ed.floor = f;
        }
        if let Some(l) = &mut self.solid.look {
            l.k = k;
        }
    }

    /// Where the walk's man stands (his feet)
    pub fn walker(&self) -> Option<V3> {
        self.solid.walk.as_ref().map(Walk::feet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::plan_3d::tests::walled;
    use crate::launcher::plan_input::Frame;
    use crate::launcher::plan_layout::{layout, Layout};
    use crate::launcher::plan_page::Cmd;

    const DT: f32 = 0.05;

    fn l() -> Layout {
        layout(1920.0, 1080.0, 4, 0, 4)
    }

    /// `walled` with team 0's chain at these spots, (x, z, a route point)
    fn route(spots: &[(f32, f32, bool)]) -> PlanPage {
        let mut p = walled();
        let one: PlanPoint = p.ed.chain(0)[0].clone();
        p.ed.doc.edit(0, |pts| *pts = spots.iter().map(|&(x, z, way)| PlanPoint { id: 0, at: [x, 90.0, z], route: way, orders: Vec::new(), ..one.clone() }).collect());
        p.ed.choose(0);
        p
    }

    /// The pace of `round`'s first leg, 2600 units round the wall
    const ROUND_PACE: f32 = 2600.0 / LEG_MOST;

    /// Round the wall at x = 0 by way of z = 800
    fn round() -> PlanPage {
        route(&[(-500.0, 0.0, false), (-500.0, 800.0, true), (500.0, 800.0, true), (500.0, 0.0, false), (900.0, 0.0, false)])
    }

    fn frame(p: &mut PlanPage, dt: f32) {
        p.input(&l(), &Frame { dt, ..Frame::default() });
        p.solid_step(dt, false);
    }

    fn eye(p: &PlanPage) -> V3 {
        p.view.and_then(|v| v.look).expect("looking").eye
    }

    fn yaw(p: &PlanPage) -> f32 {
        p.view.and_then(|v| v.look).expect("looking").yaw
    }

    fn turned(a: f32, b: f32) -> f32 {
        let t = std::f32::consts::TAU;
        ((a - b + t / 2.0).rem_euclid(t) - t / 2.0).abs()
    }

    fn looking(mut p: PlanPage) -> PlanPage {
        p.look_from();
        frame(&mut p, DT);
        p
    }

    /// Play on until it stops, at most `most` seconds; the eye each frame
    fn play(p: &mut PlanPage, most: f32) -> Vec<V3> {
        let mut eyes = Vec::new();
        for _ in 0..(most / DT) as usize {
            frame(p, DT);
            eyes.push(eye(p));
            if p.playing.is_none() {
                break;
            }
        }
        eyes
    }

    #[test]
    fn first_back_next_last_and_a_click_move_looks_camera() {
        let mut p = looking(round());
        assert_eq!([eye(&p)[0], eye(&p)[2]], [-500.0, 0.0]);
        for (cmd, at) in [(Cmd::Next, [500.0, 0.0]), (Cmd::Last, [900.0, 0.0]), (Cmd::Back, [500.0, 0.0]), (Cmd::First, [-500.0, 0.0])] {
            p.command(cmd);
            frame(&mut p, DT);
            assert_eq!([eye(&p)[0], eye(&p)[2]], at, "{cmd:?}");
        }
        // Chosen some other way, as a click on the map chooses
        p.ed.choose(2);
        frame(&mut p, DT);
        assert_eq!([eye(&p)[0], eye(&p)[2]], [900.0, 0.0]);
    }

    #[test]
    fn play_walks_between_the_points_round_the_wall_at_eye_height() {
        let mut p = looking(round());
        p.command(Cmd::Play);
        let eyes = play(&mut p, 30.0);
        let feet = p.foot([-500.0, 90.0, 0.0])[1];
        assert!(eyes.iter().all(|e| e[1] == feet + super::super::plan_3d::EYE), "a man's eye");
        // Never through the wall: x passes 0 only up at z = 800
        assert!(eyes.windows(2).all(|w| (w[0][0] < 0.0) == (w[1][0] < 0.0) || w[0][2] > 750.0));
        assert!(eyes.iter().any(|e| e[0] > -450.0 && e[0] < 450.0 && e[2] > 750.0), "between the points");
        // No jump, and no faster than a leg's pace
        assert!(eyes.windows(2).all(|w| (w[1][0] - w[0][0]).hypot(w[1][2] - w[0][2]) <= ROUND_PACE * DT + 1.0));
        assert_eq!([eyes[eyes.len() - 1][0], eyes[eyes.len() - 1][2]], [900.0, 0.0], "it stops at the last point");
        assert_eq!((p.ed.chosen(), p.playing), (Some(2), None));
        // Heading +x on the last leg
        assert!(turned(yaw(&p), (-1.0f32).atan2(0.0)) < 0.1, "turned into the walk: {}", yaw(&p));
    }

    #[test]
    fn play_at_the_last_point_starts_again_and_play_again_stops_where_it_is() {
        let mut p = looking(round());
        p.command(Cmd::Last);
        frame(&mut p, DT);
        p.command(Cmd::Play);
        frame(&mut p, DT);
        assert_eq!(p.ed.chosen(), Some(0));
        for _ in 0..20 {
            frame(&mut p, DT);
        }
        p.command(Cmd::Play);
        let at = eye(&p);
        frame(&mut p, DT);
        frame(&mut p, DT);
        assert_eq!((p.playing, eye(&p)), (None, at));
        assert!(at[0] != -500.0 || at[2] != 0.0, "it had set off");
        // And goes on from there
        p.command(Cmd::Play);
        frame(&mut p, DT);
        assert!((eye(&p)[2] - at[2] - ROUND_PACE * DT).abs() < 1.0, "{:?} {at:?}", eye(&p));
    }

    #[test]
    fn an_edit_stops_it_and_looking_about_does_not() {
        let mut p = looking(round());
        p.command(Cmd::Play);
        for _ in 0..10 {
            frame(&mut p, DT);
        }
        let before = yaw(&p);
        p.look_about(0.5, 0.2);
        frame(&mut p, DT);
        assert!(p.playing.is_some());
        assert!(turned(yaw(&p), before + 0.5) < 0.1, "the player's turn is added: {} {before}", yaw(&p));
        assert_eq!(p.view.unwrap().look.unwrap().rise, 0.2);
        p.ed.doc.edit(0, |pts| pts[4].at[0] += 10.0);
        frame(&mut p, DT);
        assert_eq!(p.playing, None);
    }

    #[test]
    fn a_point_with_an_aim_is_stopped_at_and_looked_along() {
        let mut p = round();
        p.ed.choose(1);
        p.ed.toggle_action(4);
        assert!(matches!(p.ed.plain().unwrap().action, Action::Snipe | Action::Cover), "{:?}", p.ed.plain());
        p.ed.set_aim([500.0, 90.0, -900.0]);
        p.ed.choose(0);
        let mut p = looking(p);
        p.command(Cmd::Play);
        let mut stood = Vec::new();
        for _ in 0..600 {
            frame(&mut p, DT);
            if eye(&p)[0] == 500.0 && eye(&p)[2] == 0.0 {
                stood.push(yaw(&p));
            }
        }
        let frames = (AIM_STOP / DT) as usize;
        assert!(stood.len() >= frames && stood.len() <= frames + 2, "{}", stood.len());
        // The aim is due -z from the point: the game map's turn for it is half round
        assert!(turned(stood[frames - 1], std::f32::consts::PI) < 0.1, "{}", stood[frames - 1]);
    }

    #[test]
    fn a_leg_with_no_way_goes_straight_and_nothing_hangs() {
        // Two points on one spot, then a very long leg with no route points
        let mut p = looking(route(&[(-500.0, 0.0, false), (-500.0, 0.0, false), (-500.0, 0.0, false), (90000.0, 0.0, false)]));
        p.command(Cmd::Play);
        let eyes = play(&mut p, LEG_MOST + 1.0);
        assert!(eyes.iter().any(|e| e[0] > 0.0 && e[0] < 89000.0 && e[2] == 0.0));
        assert_eq!((p.ed.chosen(), p.playing), (Some(3), None), "a leg takes a few seconds at most");
    }

    #[test]
    fn on_the_tilted_view_a_man_walks_and_the_camera_stays() {
        let mut p = round();
        p.set_solid(true);
        for _ in 0..20 {
            frame(&mut p, DT);
        }
        let v = p.view.unwrap();
        assert_eq!(p.walker(), None);
        p.command(Cmd::Play);
        let mut spots = Vec::new();
        for _ in 0..600 {
            frame(&mut p, DT);
            spots.extend(p.walker());
        }
        assert!(spots.iter().any(|s| s[0] > -450.0 && s[0] < 450.0 && s[2] > 750.0), "round the wall");
        let now = p.view.unwrap();
        assert_eq!((now.centre, now.ppu, now.yaw, now.pitch, now.look.is_none()), (v.centre, v.ppu, v.yaw, v.pitch, true));
        assert_eq!((p.ed.chosen(), p.playing), (Some(2), None));
    }

    #[test]
    fn the_height_and_the_shown_floor_follow_up_to_another_floor() {
        let mut p = route(&[(-500.0, 0.0, false), (2000.0, 0.0, false)]);
        p.ed.doc.edit(0, |pts| pts[1].at[1] = 490.0);
        let mut p = looking(p);
        assert_eq!(p.ed.floor, 0);
        p.command(Cmd::Play);
        let eyes = play(&mut p, 20.0);
        let (low, high) = (p.foot([-500.0, 90.0, 0.0])[1], p.foot([2000.0, 490.0, 0.0])[1]);
        assert!(high > low + 300.0);
        let eye = super::super::plan_3d::EYE;
        assert!(eyes.iter().any(|e| e[1] > low + eye + 100.0 && e[1] < high + eye - 100.0), "on the way up");
        assert_eq!(eyes[eyes.len() - 1][1], high + eye);
        assert_eq!(p.ed.floor, 1);
    }
}
