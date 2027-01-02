//! The PLAN page's flat map: the view over the level's plane (pan, zoom to the cursor, turning,
//! fitting), the floor shown, and what is under the cursor. Plain numbers and ids; no drawing.
//!
//! The level's plane is (x, z). Screen up is the way the game's planning camera looks and screen
//! right its right (`shell::plan_map::Camera`), so the flat map and the 3D view agree.

use super::ops_layout::R;
use crate::pad::math::shape_stick;
use crate::shell::plan_map;

/// Zoom limits and the first view's zoom, pixels a unit at u = 1
pub const ZOOM_OUT: f32 = 0.05;
pub const ZOOM_IN: f32 = 1.2;
pub const ZOOM_FIRST: f32 = 0.36;
/// A held zoom's share of the zoom a second, as a power of e: at first, at most, and the seconds held to get there
const HELD_RATE: f32 = 0.9;
const HELD_RATE_MOST: f32 = 1.5;
const HELD_RATE_RAMP: f32 = 1.0;
/// How far inside the edge the first view keeps the chosen point, at u = 1
pub const KEEP: f32 = 48.0;
/// The cursor sticks to an aim, a point or a sign within this, then to the route within the second, at u = 1
pub const POINT_REACH: f32 = 18.0;
pub const ROUTE_REACH: f32 = 10.0;
/// Full stick crosses the map's width in this long, seconds
pub const CROSS: f32 = 1.6;
/// In this share of the map at each edge the map follows the cursor
pub const FOLLOW_BAND: f32 = 0.15;

type P = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The map's box on the page
    pub rect: R,
    pub u: f32,
    /// The level's point (x, z) in the middle of the box
    pub centre: P,
    /// Radians, as the game's map turns
    pub yaw: f32,
    /// Pixels a unit, at the spot looked at
    pub ppu: f32,
    /// Radians off straight down; 0: the flat map
    pub pitch: f32,
    /// The shown floor's height, which the tilted view looks at
    pub ground: f32,
    /// Looking from a point, in the tilted view's place
    pub look: Option<LookCam>,
    /// The level's least and greatest (x, z), where the map stops following the pad's cursor; none: it follows on and on
    pub level: Option<(P, P)>,
}

/// A camera at a man's eyes
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookCam {
    pub eye: [f32; 3],
    /// Radians, as the game's map turns: ahead is (-sin, cos)
    pub yaw: f32,
    /// Up of level, radians
    pub rise: f32,
    /// How much it sees from top to bottom, radians
    pub fov: f32,
}

impl LookCam {
    pub fn forward(&self) -> [f32; 3] {
        let (s, c) = self.yaw.sin_cos();
        let (up, along) = self.rise.sin_cos();
        [-s * along, up, c * along]
    }
}

/// A perspective camera: where it is, its axes, the tangent of half what it sees from top to
/// bottom, and how near it sees
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub eye: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub half: f32,
    pub near: f32,
}

/// The rounds in which a tilted fit settles
const SETTLE: usize = 8;
/// How near LOOK sees: a man stands close to his walls
pub const LOOK_NEAR: f32 = 8.0;

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Lens {
    fn new(eye: [f32; 3], forward: [f32; 3], fov: f32, near: f32) -> Lens {
        // Right is the height axis crossed with forward, as the game map's camera has it
        let long = forward[0].hypot(forward[2]).max(1e-6);
        let right = [forward[2] / long, 0.0, -forward[0] / long];
        let up = [
            forward[1] * right[2] - forward[2] * right[1],
            forward[2] * right[0] - forward[0] * right[2],
            forward[0] * right[1] - forward[1] * right[0],
        ];
        Lens { eye, right, up, forward, half: (fov / 2.0).tan(), near }
    }

    /// Where a place lies from the camera: right, up, ahead
    fn seen(&self, p: [f32; 3]) -> [f32; 3] {
        let v = [p[0] - self.eye[0], p[1] - self.eye[1], p[2] - self.eye[2]];
        [dot3(v, self.right), dot3(v, self.up), dot3(v, self.forward)]
    }

    fn pixel(&self, rect: R, v: [f32; 3]) -> P {
        let aspect = rect.w / rect.h;
        let (x, y) = (v[0] / v[2] / (self.half * aspect), v[1] / v[2] / self.half);
        [rect.x + (x + 1.0) * 0.5 * rect.w, rect.y + (1.0 - y) * 0.5 * rect.h]
    }
}

impl View {
    pub fn new(rect: R, u: f32, centre: P, yaw: f32) -> View {
        View { rect, u, centre, yaw, ppu: ZOOM_FIRST * u, pitch: 0.0, ground: 0.0, look: None, level: None }
    }
    fn middle(&self) -> P {
        [self.rect.x + self.rect.w / 2.0, self.rect.y + self.rect.h / 2.0]
    }

    /// The camera of the tilted view or of LOOK; none on the flat map. The tilted one is the game
    /// map's: 45 degrees wide, looking at the middle of the box on the shown floor from where that
    /// floor has the flat map's zoom
    pub fn lens(&self) -> Option<Lens> {
        if let Some(l) = self.look {
            return Some(Lens::new(l.eye, l.forward(), l.fov, LOOK_NEAR));
        }
        if self.pitch <= 0.0 {
            return None;
        }
        let fov = plan_map::FOV.to_radians();
        let far = self.rect.h / (2.0 * (fov / 2.0).tan() * self.ppu);
        let ((sp, cp), (sy, cy)) = (self.pitch.sin_cos(), self.yaw.sin_cos());
        let forward = [-sp * sy, -cp, sp * cy];
        let eye = [self.centre[0] - forward[0] * far, self.ground - forward[1] * far, self.centre[1] - forward[2] * far];
        Some(Lens::new(eye, forward, fov, plan_map::NEAR))
    }

    /// Where the camera is; none on the flat map
    pub fn eye(&self) -> Option<[f32; 3]> {
        self.lens().map(|l| l.eye)
    }

    /// A place of the level on the screen, its height told only by the tilted view. Behind the eye
    /// it is far off the screen
    pub fn screen_of(&self, p: [f32; 3]) -> P {
        match self.lens() {
            Some(l) => {
                let v = l.seen(p);
                if v[2] < l.near { [-1.0e6; 2] } else { l.pixel(self.rect, v) }
            }
            None => self.to_screen([p[0], p[2]]),
        }
    }

    /// The part of a line of the level that is in front of the eye, on the screen
    pub fn line_of(&self, a: [f32; 3], b: [f32; 3]) -> Option<(P, P)> {
        let Some(l) = self.lens() else { return Some((self.screen_of(a), self.screen_of(b))) };
        let (mut p, mut q) = (l.seen(a), l.seen(b));
        if p[2] < l.near && q[2] < l.near {
            return None;
        }
        let cut = |from: [f32; 3], to: [f32; 3]| {
            let k = (l.near - from[2]) / (to[2] - from[2]);
            [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * k)
        };
        if p[2] < l.near {
            p = cut(p, q);
        } else if q[2] < l.near {
            q = cut(q, p);
        }
        Some((l.pixel(self.rect, p), l.pixel(self.rect, q)))
    }

    /// The ray from the camera through a place of the screen: where it starts and its direction
    pub fn ray(&self, s: P) -> Option<([f32; 3], [f32; 3])> {
        let l = self.lens()?;
        let nx = (s[0] - self.rect.x) / self.rect.w * 2.0 - 1.0;
        let ny = 1.0 - (s[1] - self.rect.y) / self.rect.h * 2.0;
        let dir = [0, 1, 2].map(|i| l.forward[i] + l.right[i] * nx * l.half * self.rect.w / self.rect.h + l.up[i] * ny * l.half);
        let long = dot3(dir, dir).sqrt();
        Some((l.eye, dir.map(|d| d / long)))
    }

    /// The level's ways that are right and up on the screen
    fn axes(&self) -> (P, P) {
        let (sin, cos) = self.yaw.sin_cos();
        ([cos, sin], [-sin, cos])
    }

    /// `change` the view with the level's point under `at` staying there
    fn keeping(&mut self, at: P, change: impl FnOnce(&mut View)) {
        let held = self.to_map(at);
        change(self);
        let now = self.to_map(at);
        self.centre = [self.centre[0] + held[0] - now[0], self.centre[1] + held[1] - now[1]];
    }

    pub fn to_screen(&self, p: P) -> P {
        if self.pitch > 0.0 || self.look.is_some() {
            return self.screen_of([p[0], self.ground, p[1]]);
        }
        let (right, ahead) = self.axes();
        let d = [p[0] - self.centre[0], p[1] - self.centre[1]];
        let mid = self.middle();
        [mid[0] + dot(d, right) * self.ppu, mid[1] - dot(d, ahead) * self.ppu]
    }
    /// The point of the plane at a place of the screen; on the tilted view that of the shown
    /// floor's height
    pub fn to_map(&self, s: P) -> P {
        if let Some((eye, dir)) = self.ray(s) {
            // A way that would not come down (none within the tilt's limits) is taken far off
            let t = (self.ground - eye[1]) / dir[1].min(-0.02);
            return [eye[0] + dir[0] * t, eye[2] + dir[2] * t];
        }
        let (right, ahead) = self.axes();
        let mid = self.middle();
        let (a, b) = ((s[0] - mid[0]) / self.ppu, (mid[1] - s[1]) / self.ppu);
        [self.centre[0] + right[0] * a + ahead[0] * b, self.centre[1] + right[1] * a + ahead[1] * b]
    }
    /// The map follows a drag of `by` pixels
    pub fn drag(&mut self, by: P) {

        let mid = self.middle();
        self.centre = self.to_map([mid[0] - by[0], mid[1] - by[1]]);
    }
    /// Zoom to `ppu` (kept within the limits), the level's point under `at` staying there
    pub fn zoom_about(&mut self, at: P, ppu: f32) {

        self.keeping(at, |v| v.ppu = ppu.clamp(ZOOM_OUT * v.u, ZOOM_IN * v.u));
    }
    /// One frame of a zoom held for `held` seconds: by a share of the zoom, the same near and far, or
    /// at the game map's pace where that is the faster
    pub fn zoom_step(&mut self, at: P, held: f32, closer: bool, dt: f32) {

        // The game's camera at the distance that shows the box's height at this zoom
        let tan = (plan_map::FOV.to_radians() / 2.0).tan();
        let far = self.rect.h / (2.0 * tan * self.ppu);
        let by = plan_map::ramp(held, plan_map::ZOOM_START, plan_map::ZOOM_GROW, plan_map::ZOOM_MAX) * dt;
        let to = (far + if closer { -by } else { by }).max(plan_map::NEAR);
        let game = self.rect.h / (2.0 * tan * to);
        let rate = HELD_RATE + (HELD_RATE_MOST - HELD_RATE) * (held / HELD_RATE_RAMP).min(1.0);
        let share = self.ppu * (if closer { rate } else { -rate } * dt).exp();
        self.zoom_about(at, if closer { share.max(game) } else { share.min(game) });
    }
    /// One frame of a turn held for `held` seconds, at the game map's rates, about the box's middle
    pub fn turn_step(&mut self, held: f32, right: bool, dt: f32) {

        let by = plan_map::ramp(held, plan_map::ROTATE_START, plan_map::ROTATE_GROW, plan_map::ROTATE_MAX) * dt;
        self.turn_about(self.middle(), if right { by } else { -by });
    }
    /// Turn by `by` radians keeping the level's point under `at` there
    pub fn turn_about(&mut self, at: P, by: f32) {

        self.keeping(at, |v| v.yaw = (v.yaw + by).rem_euclid(std::f32::consts::TAU));
    }
    /// Show all of `points` (a route, or the level's outline), `margin` pixels inside the edges
    pub fn fit(&mut self, points: &[P], margin: f32) {

        if points.is_empty() {
            return;
        }
        let (right, ahead) = self.axes();
        let (lo, hi) = bounds(points.iter().map(|&p| [dot(p, right), dot(p, ahead)]));
        let room = [(self.rect.w - 2.0 * margin).max(1.0), (self.rect.h - 2.0 * margin).max(1.0)];
        self.ppu = (room[0] / (hi[0] - lo[0])).min(room[1] / (hi[1] - lo[1])).clamp(ZOOM_OUT * self.u, ZOOM_IN * self.u);
        let (a, b) = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
        self.centre = [right[0] * a + ahead[0] * b, right[1] * a + ahead[1] * b];
        // Tilted, the floor is foreshortened and its near side larger: move and zoom until the
        // points' own box on the screen fills the room
        for _ in 0..SETTLE {
            if self.pitch <= 0.0 {
                break;
            }
            let shown = |v: &View| bounds(points.iter().map(|&p| v.to_screen(p)));
            let (lo, hi) = shown(self);
            let mid = self.middle();
            self.drag([mid[0] - (lo[0] + hi[0]) / 2.0, mid[1] - (lo[1] + hi[1]) / 2.0]);
            let (lo, hi) = shown(self);
            let by = (room[0] / (hi[0] - lo[0])).min(room[1] / (hi[1] - lo[1]));
            self.ppu = (self.ppu * by).clamp(ZOOM_OUT * self.u, ZOOM_IN * self.u);
        }
        // And step out until all are inside
        let inside = self.rect.grown(-margin + 1.0);
        while self.pitch > 0.0 && self.ppu > ZOOM_OUT * self.u && !points.iter().all(|&p| inside.contains_point(self.to_screen(p))) {
            self.ppu = (self.ppu * 0.95).max(ZOOM_OUT * self.u);
        }
    }
    /// The first view: the chosen point and its neighbours, the chosen one kept off the edge
    pub fn first(&mut self, chosen: P, neighbours: &[P]) {

        let (lo, hi) = bounds(neighbours.iter().copied().chain([chosen]));
        self.centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        self.ppu = ZOOM_FIRST * self.u;
        let at = self.to_screen(chosen);
        let keep = self.rect.grown(-KEEP * self.u);
        self.drag([at[0].clamp(keep.x, keep.right()) - at[0], at[1].clamp(keep.y, keep.bottom()) - at[1]]);
    }
    /// The pad's cursor after a frame of the stick (x right, y down, dead zone and curve applied
    /// here); the map follows in the outer part until the level's edge is there, then the cursor goes on. Off
    /// the map's box only the cursor moves
    pub fn cursor_step(&mut self, cursor: P, stick: P, dt: f32) -> P {

        // The engine's own stick settings: the walk's dead zone and the cursor's response curve
        let pad = crate::pad::MapperCfg::default();
        let (x, y) = shape_stick(stick[0], stick[1], pad.move_dead_zone, pad.look_exponent);
        let speed = self.rect.w / CROSS;
        if !self.rect.contains_point(cursor) {
            return [cursor[0] + x * speed * dt, cursor[1] + y * speed * dt];
        }
        let band = [self.rect.w * FOLLOW_BAND, self.rect.h * FOLLOW_BAND];
        let lo = [self.rect.x + band[0], self.rect.y + band[1]];
        let hi = [self.rect.right() - band[0], self.rect.bottom() - band[1]];
        let edge = self.level_on_screen();
        let mut out = cursor;
        let mut over = [0.0; 2];
        for (k, push) in [x, y].into_iter().enumerate() {
            let to = cursor[k] + push * speed * dt;
            // Outward past the band's edge the cursor stops and the map goes under it, as far as there is more level
            let past = if push > 0.0 { to - to.min(hi[k].max(cursor[k])) } else if push < 0.0 { to - to.max(lo[k].min(cursor[k])) } else { 0.0 };
            over[k] = match edge {
                Some((_, far)) if push > 0.0 => past.min((far[k] - hi[k]).max(0.0)),
                Some((near, _)) if push < 0.0 => past.max((near[k] - lo[k]).min(0.0)),
                _ => past,
            };
            out[k] = to - over[k];
        }
        if over != [0.0; 2] {
            self.drag([-over[0], -over[1]]);
        }
        out
    }

    /// The box round the level as the flat map has it on the screen
    fn level_on_screen(&self) -> Option<(P, P)> {
        let (a, b) = self.level?;
        Some(bounds([a, [a[0], b[1]], b, [b[0], a[1]]].into_iter().map(|p| self.to_screen(p))))
    }
}

fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

/// The box round some points
pub(super) fn bounds(points: impl Iterator<Item = P>) -> (P, P) {
    points.fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]))
}

/// How far `p` is from the line between `a` and `b`
fn segment_far(p: P, a: P, b: P) -> f32 {
    let along = [b[0] - a[0], b[1] - a[1]];
    let from = [p[0] - a[0], p[1] - a[1]];
    let t = (dot(from, along) / dot(along, along).max(f32::EPSILON)).clamp(0.0, 1.0);
    (from[0] - along[0] * t).hypot(from[1] - along[1] * t)
}

/// The floors' places, lowest first
fn by_height(heights: &[f32]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..heights.len()).collect();
    order.sort_by(|&a, &b| heights[a].total_cmp(&heights[b]));
    order
}

/// The floor (place in `heights`) a height is on
pub fn floor_of(heights: &[f32], y: f32) -> Option<usize> {

    plan_map::floor_of(heights.iter().copied(), y)
}

/// The floors' list, top one first, as places in `heights`: `room` rows of it, scrolled from `scroll`
/// no further than keeps `shown` among them. Returns the rows and the scroll used
pub fn floor_rows(heights: &[f32], shown: usize, room: usize, scroll: usize) -> (Vec<usize>, usize) {

    let mut order = by_height(heights);
    order.reverse();
    let at = order.iter().position(|&i| i == shown).unwrap_or(0);
    let from = scroll.min(order.len().saturating_sub(room)).min(at).max((at + 1).saturating_sub(room));
    (order.into_iter().skip(from).take(room).collect(), from)
}

/// The floor above or below `shown`, none past the ends
pub fn floor_step(heights: &[f32], shown: usize, up: bool) -> Option<usize> {

    let order = by_height(heights);
    let at = order.iter().position(|&i| i == shown)?;
    order.get(if up { at + 1 } else { at.checked_sub(1)? }).copied()
}

/// What the cursor can rest on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Aim,
    Point,
    Order,
    Sign,
    /// The leg that ends at the point `id`
    Leg,
    Stairs,
    /// The 3D view's "to floor" tag
    Tag,
}

/// A thing on the screen: a spot, or a leg from `at` to `to`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub what: What,
    pub team: usize,
    pub id: u64,
    pub at: P,
    pub to: Option<P>,
}

/// Everything within reach of the cursor, the one it sticks to first: aims, points, orders and
/// signs by distance, then legs, then stairs
pub fn under(items: &[Item], cursor: P, u: f32) -> Vec<Item> {

    let mut near: Vec<(u8, f32, Item)> = items.iter().filter_map(|i| {
        let (class, reach) = match i.what {
            What::Leg => (1, ROUTE_REACH),
            What::Stairs => (2, POINT_REACH),
            What::Aim | What::Point | What::Order | What::Sign | What::Tag => (0, POINT_REACH),
        };
        let far = match i.to {
            Some(to) => segment_far(cursor, i.at, to),
            None => (cursor[0] - i.at[0]).hypot(cursor[1] - i.at[1]),
        };
        (far <= reach * u).then_some((class, far, *i))
    }).collect();
    near.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    near.into_iter().map(|n| n.2).collect()
}

/// Of crowded things, the one after `current` (the first when `current` is not among them)
pub fn next_of(there: &[Item], current: Option<(What, usize, u64)>) -> Option<Item> {

    let after = current.and_then(|c| there.iter().position(|i| (i.what, i.team, i.id) == c)).map_or(0, |n| n + 1);
    there.get(after % there.len().max(1)).copied()
}

/// A point or sign to draw: which would cover which
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: P,
    /// How far it covers
    pub radius: f32,
    pub chosen: bool,
    /// It has a go code or an action
    pub marked: bool,
    pub number: u32,
}

/// Which are drawn whole: the chosen one first, then those with a go code or an action, then low
/// numbers; the rest, which would cover one drawn, are dots
pub fn whole(spots: &[Spot]) -> Vec<bool> {

    let mut order: Vec<usize> = (0..spots.len()).collect();
    order.sort_by_key(|&i| (!spots[i].chosen, !spots[i].marked, spots[i].number));
    let mut out = vec![false; spots.len()];
    for i in order {
        let a = spots[i];
        out[i] = !spots.iter().zip(&out).any(|(b, &drawn)| drawn && (a.at[0] - b.at[0]).hypot(a.at[1] - b.at[1]) < a.radius + b.radius);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::plan_map::{Camera, MapInfo};

    fn view() -> View {
        View::new(R::new(100.0, 50.0, 800.0, 600.0), 1.0, [1000.0, 2000.0], 0.0)
    }

    fn near(a: P, b: P) {
        assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01, "{a:?} not {b:?}");
    }

    #[test]
    fn screen_and_map_are_each_others_inverse_at_any_turn_and_zoom() {
        for yaw in [0.0, 0.7, 2.0, 4.5] {
            for ppu in [0.05, 0.36, 1.2] {
                let mut v = view();
                (v.yaw, v.ppu) = (yaw, ppu);
                near(v.to_screen(v.centre), [500.0, 350.0]);
                for p in [[0.0, 0.0], [1500.0, -300.0], [39000.0, 32000.0]] {
                    let q = v.to_map(v.to_screen(p));
                    assert!((q[0] - p[0]).abs() < 0.05 && (q[1] - p[1]).abs() < 0.05, "{q:?} not {p:?}");
                }
            }
        }
    }

    #[test]
    fn up_and_right_on_the_flat_map_are_those_of_the_games_planning_camera() {
        for degrees in [0.0, 90.0, 215.0] {
            let info = MapInfo { rotation: degrees, ..MapInfo::default() };
            let cam = Camera::new(&info, [0.0; 3]);
            let mut v = view();
            (v.yaw, v.centre) = (cam.yaw, [0.0, 0.0]);
            let rect = [0.0, 0.0, 400.0, 400.0];
            for p in [[100.0, 0.0], [0.0, 100.0], [-70.0, 40.0]] {
                let (game, _) = cam.project(rect, [p[0], 0.0, p[1]]).unwrap();
                let flat = v.to_screen(p);
                let (a, b) = ([game[0] - 200.0, game[1] - 200.0], [flat[0] - 500.0, flat[1] - 350.0]);
                assert!((a[0] > 0.5) == (b[0] > 0.5) && (a[0] < -0.5) == (b[0] < -0.5), "across at {degrees}: {a:?} {b:?}");
                assert!((a[1] > 0.5) == (b[1] > 0.5) && (a[1] < -0.5) == (b[1] < -0.5), "up at {degrees}: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn zoom_and_turn_keep_the_point_under_the_cursor_and_zoom_stays_in_its_limits() {
        let mut v = view();
        v.yaw = 1.0;
        let at = [700.0, 200.0];
        let under_it = v.to_map(at);
        v.zoom_about(at, 0.9);
        near(v.to_screen(under_it), at);
        v.turn_about(at, 0.5);
        near(v.to_screen(under_it), at);
        v.zoom_about(at, 100.0);
        assert_eq!(v.ppu, ZOOM_IN);
        v.zoom_about(at, 0.0);
        assert_eq!(v.ppu, ZOOM_OUT);
        v.u = 2.0;
        v.zoom_about(at, 100.0);
        assert_eq!(v.ppu, 2.0 * ZOOM_IN);
    }

    #[test]
    fn a_drag_takes_the_map_with_it() {
        let mut v = view();
        v.yaw = 0.4;
        let p = v.to_map([300.0, 300.0]);
        v.drag([50.0, -20.0]);
        near(v.to_screen(p), [350.0, 280.0]);
    }

    #[test]
    fn held_zoom_and_turn_start_slow_and_grow() {
        let (mut early, mut late) = (view(), view());
        early.zoom_step([500.0, 350.0], 0.0, true, 0.1);
        late.zoom_step([500.0, 350.0], 3.0, true, 0.1);
        assert!(early.ppu > view().ppu && late.ppu > early.ppu, "{} {}", early.ppu, late.ppu);
        let mut out = view();
        out.zoom_step([500.0, 350.0], 0.0, false, 0.1);
        assert!(out.ppu < view().ppu);
        let (mut a, mut b) = (view(), view());
        a.turn_step(0.0, true, 1.0);
        b.turn_step(10.0, true, 1.0);
        assert!((a.yaw - plan_map::ROTATE_START).abs() < 1e-4 && (b.yaw - plan_map::ROTATE_MAX).abs() < 1e-4);
        a.turn_step(0.0, false, 1.0);
        assert!(a.yaw.abs() < 1e-4 || (a.yaw - std::f32::consts::TAU).abs() < 1e-4);
    }

    #[test]
    fn a_fit_shows_every_point_as_large_as_it_can() {
        let mut v = view();
        v.yaw = 0.9;
        let route = [[0.0, 0.0], [2000.0, 300.0], [2500.0, 1800.0]];
        v.fit(&route, 40.0);
        let inner = v.rect.grown(-39.9);
        let on: Vec<P> = route.iter().map(|p| v.to_screen(*p)).collect();
        assert!(on.iter().all(|s| inner.contains_point(*s)), "{on:?}");
        let (xs, ys): (Vec<f32>, Vec<f32>) = on.iter().map(|s| (s[0], s[1])).unzip();
        let span = |v: &[f32]| v.iter().fold(f32::MIN, |a, b| a.max(*b)) - v.iter().fold(f32::MAX, |a, b| a.min(*b));
        assert!((span(&xs) - 720.0).abs() < 0.1 || (span(&ys) - 520.0).abs() < 0.1, "{} {}", span(&xs), span(&ys));
        // One point is centred at the closest zoom, none leaves the view
        v.fit(&[[5.0, 5.0]], 40.0);
        assert_eq!((v.centre, v.ppu), ([5.0, 5.0], ZOOM_IN));
        let before = v;
        v.fit(&[], 40.0);
        assert_eq!(v, before);
    }

    #[test]
    fn the_first_view_holds_the_chosen_point_and_its_neighbours_with_the_chosen_off_the_edge() {
        let mut v = view();
        v.first([0.0, 0.0], &[[400.0, 0.0], [0.0, 600.0]]);
        assert_eq!((v.centre, v.ppu), ([200.0, 300.0], ZOOM_FIRST));
        // Neighbours too far for the zoom: the view moves so that the chosen point stays 48 inside
        v.first([0.0, 0.0], &[[20000.0, 9000.0]]);
        let s = v.to_screen([0.0, 0.0]);
        let inner = v.rect.grown(-(KEEP - 0.1));
        assert!(inner.contains_point(s), "{s:?}");
        assert_eq!(v.ppu, ZOOM_FIRST);
    }

    #[test]
    fn full_stick_crosses_the_map_in_the_designs_time_and_the_map_follows_near_the_edge() {
        let mut v = view();
        let before = v.centre;
        let c = v.cursor_step([500.0, 350.0], [1.0, 0.0], 0.16);
        near(c, [580.0, 350.0]);
        assert_eq!(v.centre, before);
        // Inside the dead zone nothing moves
        near(v.cursor_step(c, [0.05, 0.0], 1.0), c);
        // Past 85% across the cursor stops there and the map goes under it instead
        let at = [100.0 + 800.0 * 0.85, 350.0];
        let c = v.cursor_step(at, [1.0, 0.0], 0.16);
        near(c, at);
        near(v.to_screen(before), [420.0, 350.0]);
        // Back toward the middle it moves freely
        assert!(v.cursor_step(at, [-1.0, 0.0], 0.1)[0] < at[0]);
    }

    #[test]
    fn the_map_stops_at_the_levels_edge_and_the_cursor_goes_on_over_it() {
        let mut v = view();
        // The level's edge at 820 on the screen, the cursor where the map begins to follow (780)
        let (a, b) = (v.to_map([150.0, 100.0]), v.to_map([820.0, 600.0]));
        v.level = Some(([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]));
        let before = v.centre;
        let c = v.cursor_step([780.0, 350.0], [1.0, 0.0], 0.16);
        // 80 of stick: the map goes 40, which brings the edge to 780, and the cursor the rest
        near(v.to_screen(before), [460.0, 350.0]);
        near(c, [820.0, 350.0]);
        let still = v.centre;
        let c = v.cursor_step(c, [1.0, 0.0], 0.2);
        near(c, [920.0, 350.0]);
        assert_eq!(v.centre, still);
        // Off the map it goes every way, the map still
        let c = v.cursor_step(c, [0.0, 1.0], 0.1);
        near(c, [920.0, 400.0]);
        let c = v.cursor_step(c, [-1.0, 0.0], 0.2);
        near(c, [820.0, 400.0]);
        assert_eq!(v.centre, still);
    }

    #[test]
    fn floors_are_listed_top_first_scroll_past_eight_and_stop_at_the_ends() {
        let h = [300.0, 0.0, 600.0];
        assert_eq!(floor_of(&h, 310.0), Some(0));
        assert_eq!(floor_of(&h, 250.0), Some(0));
        assert_eq!(floor_of(&h, 200.0), Some(1));
        assert_eq!(floor_of(&h, -500.0), Some(1));
        assert_eq!(floor_of(&[], 0.0), None);
        assert_eq!(floor_rows(&h, 1, 8, 0), (vec![2, 0, 1], 0));
        assert_eq!(floor_step(&h, 0, true), Some(2));
        assert_eq!(floor_step(&h, 0, false), Some(1));
        assert_eq!(floor_step(&h, 2, true), None);
        assert_eq!(floor_step(&h, 1, false), None);
        let many: Vec<f32> = (0..11).map(|k| k as f32 * 300.0).collect();
        assert_eq!(floor_rows(&many, 10, 8, 0), (vec![10, 9, 8, 7, 6, 5, 4, 3], 0));
        assert_eq!(floor_rows(&many, 0, 8, 0), (vec![7, 6, 5, 4, 3, 2, 1, 0], 3));
        assert_eq!(floor_rows(&many, 5, 8, 2), (vec![8, 7, 6, 5, 4, 3, 2, 1], 2));
    }

    fn spot(what: What, id: u64, at: P) -> Item {
        Item { what, team: 0, id, at, to: None }
    }

    #[test]
    fn the_cursor_takes_a_point_before_the_route_and_the_route_before_stairs() {
        let items = [
            Item { what: What::Leg, team: 0, id: 2, at: [0.0, 0.0], to: Some([100.0, 0.0]) },
            spot(What::Stairs, 7, [50.0, 1.0]),
            spot(What::Point, 1, [50.0, 16.0]),
            spot(What::Aim, 3, [50.0, -12.0]),
        ];
        let got: Vec<u64> = under(&items, [50.0, 0.0], 1.0).iter().map(|i| i.id).collect();
        assert_eq!(got, [3, 1, 2, 7]);
        // The route's reach is the shorter one, and both grow with the window
        assert!(under(&items[..1], [50.0, 11.0], 1.0).is_empty());
        assert_eq!(under(&items[..1], [50.0, 11.0], 2.0).len(), 1);
        assert!(under(&items[2..3], [50.0, 35.0], 1.0).is_empty());
        // Past a leg's end it is the end that counts
        assert!(under(&items[..1], [120.0, 0.0], 1.0).is_empty());
    }

    #[test]
    fn crowded_signs_are_stepped_through_in_turn() {
        let there = [spot(What::Point, 1, [0.0; 2]), spot(What::Sign, 2, [0.0; 2])];
        let id = |i: Option<Item>| i.map(|i| i.id);
        assert_eq!(id(next_of(&there, None)), Some(1));
        assert_eq!(id(next_of(&there, Some((What::Point, 0, 1)))), Some(2));
        assert_eq!(id(next_of(&there, Some((What::Sign, 0, 2)))), Some(1));
        assert_eq!(id(next_of(&[], None)), None);
    }

    #[test]
    fn of_points_that_would_cover_each_other_the_chosen_then_marked_then_low_numbers_are_whole() {
        let s = |x: f32, chosen, marked, number| Spot { at: [x, 0.0], radius: 10.0, chosen, marked, number };
        assert_eq!(whole(&[s(0.0, false, false, 1), s(5.0, false, false, 2), s(100.0, false, false, 3)]), [true, false, true]);
        assert_eq!(whole(&[s(0.0, false, false, 1), s(5.0, false, true, 2), s(10.0, true, false, 3)]), [false, false, true]);
        assert_eq!(whole(&[s(0.0, false, false, 9), s(19.0, false, true, 12)]), [false, true]);
    }

    fn tilted(degrees: f32) -> View {
        let mut v = view();
        (v.pitch, v.ground, v.yaw) = (degrees.to_radians(), 320.0, 0.8);
        v
    }

    #[test]
    fn screen_and_floor_are_each_others_inverse_at_every_tilt_of_the_3d_view() {
        for degrees in [1.0, 36.0, 60.0] {
            let v = tilted(degrees);
            near(v.to_screen(v.centre), [500.0, 350.0]);
            for p in [[1000.0, 2000.0], [1300.0, 1700.0], [600.0, 2500.0]] {
                let q = v.to_map(v.to_screen(p));
                assert!((q[0] - p[0]).abs() < 0.5 && (q[1] - p[1]).abs() < 0.5, "{degrees}: {q:?} not {p:?}");
                // What stands on the floor rises on the screen
                let (foot, head) = (v.screen_of([p[0], 320.0, p[1]]), v.screen_of([p[0], 420.0, p[1]]));
                assert!(head[1] < foot[1] || degrees < 2.0, "{degrees}: {foot:?} {head:?}");
                near(foot, v.to_screen(p));
                // The ray through a floor point's place meets the floor there
                let (eye, dir) = v.ray(foot).expect("tilted");
                let t = (320.0 - eye[1]) / dir[1];
                assert!((eye[0] + dir[0] * t - p[0]).abs() < 0.5 && (eye[2] + dir[2] * t - p[1]).abs() < 0.5);
            }
        }
    }

    #[test]
    fn the_tilted_view_is_the_game_maps_camera() {
        let v = tilted(36.0);
        let mut cam = Camera::new(&MapInfo::default(), [1000.0, 320.0, 2000.0]);
        (cam.yaw, cam.pitch) = (v.yaw, v.pitch);
        cam.distance = v.rect.h / (2.0 * (plan_map::FOV.to_radians() / 2.0).tan() * v.ppu);
        for p in [[900.0, 320.0, 2100.0], [1400.0, 500.0, 1600.0]] {
            let (game, _) = cam.project([v.rect.x, v.rect.y, v.rect.w, v.rect.h], p).expect("in front");
            near(v.screen_of(p), game);
        }
    }

    #[test]
    fn barely_tilted_the_floor_lies_where_the_flat_map_has_it() {
        let v = tilted(1.0);
        let mut flat = v;
        flat.pitch = 0.0;
        for p in [[1000.0, 2000.0], [1400.0, 1800.0]] {
            let (a, b) = (v.to_screen(p), flat.to_screen(p));
            assert!((a[0] - b[0]).abs() < 4.0 && (a[1] - b[1]).abs() < 4.0, "{a:?} {b:?}");
        }
    }

    #[test]
    fn zoom_turn_and_drag_hold_the_floor_under_the_cursor_in_the_3d_view() {
        let mut v = tilted(36.0);
        let at = [700.0, 200.0];
        let under_it = v.to_map(at);
        v.zoom_about(at, 0.9);
        near(v.to_screen(under_it), at);
        v.turn_about(at, 0.5);
        near(v.to_screen(under_it), at);
        v.drag([30.0, -20.0]);
        let moved = v.to_screen(under_it);
        assert!((moved[0] - 730.0).abs() < 12.0 && (moved[1] - 180.0).abs() < 12.0, "{moved:?}");
        // A fit keeps every point inside the box
        let route = [[0.0, 0.0], [2000.0, 300.0], [2500.0, 1800.0]];
        v.fit(&route, 40.0);
        let inner = v.rect.grown(-39.0);
        assert!(route.iter().all(|p| inner.contains_point(v.to_screen(*p))), "{:?}", route.map(|p| v.to_screen(p)));
    }

    /// Seconds a zoom held at 60 frames a second takes from one limit to the other
    fn zoom_time(closer: bool) -> f32 {
        let mut v = view();
        let (from, to) = if closer { (ZOOM_OUT, ZOOM_IN) } else { (ZOOM_IN, ZOOM_OUT) };
        v.ppu = from * v.u;
        let mut held = 0.0;
        while (v.ppu - to * v.u).abs() > 1e-5 && held < 20.0 {
            v.zoom_step([500.0, 350.0], held, closer, 1.0 / 60.0);
            held += 1.0 / 60.0;
        }
        held
    }

    #[test]
    fn a_held_zoom_crosses_the_whole_range_in_about_two_and_a_half_seconds() {
        assert!(zoom_time(true) <= 2.5, "closer {}", zoom_time(true));
        assert!(zoom_time(false) <= 2.5, "out {}", zoom_time(false));
    }

    #[test]
    fn a_held_zoom_is_never_slower_than_the_game_maps_pace_at_any_zoom() {
        let tan = (plan_map::FOV.to_radians() / 2.0).tan();
        let dt = 1.0 / 60.0;
        for i in 0..=200 {
            let ppu = ZOOM_OUT * (ZOOM_IN / ZOOM_OUT).powf(i as f32 / 200.0);
            for held in [0.0, 0.5, 1.0, 3.0, 8.0] {
                for closer in [true, false] {
                    let mut v = view();
                    v.ppu = ppu;
                    let far = v.rect.h / (2.0 * tan * ppu);
                    let by = plan_map::ramp(held, plan_map::ZOOM_START, plan_map::ZOOM_GROW, plan_map::ZOOM_MAX) * dt;
                    let game = v.rect.h / (2.0 * tan * (far + if closer { -by } else { by }).max(plan_map::NEAR));
                    let game = game.clamp(ZOOM_OUT, ZOOM_IN);
                    v.zoom_step([500.0, 350.0], held, closer, dt);
                    let ok = if closer { v.ppu >= game * 0.99999 } else { v.ppu <= game * 1.00001 };
                    assert!(ok, "ppu {ppu} held {held} closer {closer}: {} against {game}", v.ppu);
                }
            }
        }
    }
}
