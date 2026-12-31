//! What the renderer drew in a frame, as facts for the test run's `expect` lines.
//!
//! The sim knows a grenade is in the air or a character is standing in view, but only the
//! renderer knows it was drawn. The character pass notes into a `Drawn` as it draws (a grenade
//! with where it lands on the screen, each character that could be seen and each that was
//! drawn, and the way each body was turned), and a `Tally` reads one frame's `Drawn` against
//! the sim and keeps what the scene adds up to: consecutive frames with a grenade drawn in view,
//! characters in view that were not drawn, and how far off its ladder a climber faced.

use crate::sim::Sim;

/// The camera as the character pass has it: the two matrices as OpenGL holds them (column
/// major), which turn a point of the level into the screen
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub modelview: [f32; 16],
    pub projection: [f32; 16],
}

fn times(m: &[f32; 16], p: [f32; 4]) -> [f32; 4] {
    let mut out = [0.0; 4];
    for (row, o) in out.iter_mut().enumerate() {
        *o = (0..4).map(|col| m[col * 4 + row] * p[col]).sum();
    }
    out
}

impl View {
    /// Where the camera is, its modelview being a turn and a move only
    pub fn eye(&self) -> [f32; 3] {
        let m = &self.modelview;
        [0, 1, 2].map(|k| -(0..3).map(|row| m[k * 4 + row] * m[12 + row]).sum::<f32>())
    }

    /// Where a point lands on the screen, in -1 to 1 on each side, if it is in front of the camera
    pub fn project(&self, at: [f32; 3]) -> Option<[f32; 2]> {
        let eye = times(&self.modelview, [at[0], at[1], at[2], 1.0]);
        let clip = times(&self.projection, eye);
        (clip[3] > 1e-4).then(|| [clip[0] / clip[3], clip[1] / clip[3]])
    }

    /// The yaw in degrees a body is finally drawn at, from the modelview matrix `current` set up for
    /// it (this view's, then its translation, turn and scale): the way the model's forward (+z) points
    /// in the level, flat, as `atan2(x, z)`, so yaw 0 faces +z and 180 faces -z. This is the
    /// orientation as drawn, after every adjustment the drawing makes to it.
    pub fn drawn_yaw(&self, current: &[f32; 16]) -> f32 {
        // The model's z axis in eye space, taken to the level with the transpose of the view's turn
        let z = [current[8], current[9], current[10]];
        let v = &self.modelview;
        let world = |i: usize| v[i * 4] * z[0] + v[i * 4 + 1] * z[1] + v[i * 4 + 2] * z[2];
        world(0).atan2(world(2)).to_degrees()
    }

    /// Whether the point is inside the view's frustum (the sides; near and far need no test here)
    pub fn sees(&self, at: [f32; 3]) -> bool {
        self.project(at).is_some_and(|p| p[0].abs() <= 1.0 && p[1].abs() <= 1.0)
    }
}

/// One grenade the pass drew
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrenadeDrawn {
    /// Where it lands on the screen, or none when it is behind the camera
    pub screen: Option<[f32; 2]>,
}

impl GrenadeDrawn {
    pub fn in_view(&self) -> bool {
        self.screen.is_some_and(|p| p[0].abs() <= 1.0 && p[1].abs() <= 1.0)
    }
}

/// How a drawn body was turned: the model's own yaw in degrees (a `glRotatef` about the up axis)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyDrawn {
    pub slot: usize,
    pub yaw_deg: f32,
}

/// What one frame drew
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// Whether anyone reads it (a test run): the line-of-sight work is skipped when not
    pub on: bool,
    pub view: Option<View>,
    /// The grenades in the air that were drawn
    pub grenades: Vec<GrenadeDrawn>,
    /// Characters that could be seen: their key, and whether they are in the frustum with a clear line from the eye
    pub candidates: Vec<(u32, bool)>,
    /// The keys of the characters that were drawn
    pub drawn: Vec<u32>,
    /// The players' bodies that were drawn
    pub bodies: Vec<BodyDrawn>,
}

/// A character the eye has a clear line to, this far
const SIGHT_SLACK: f32 = 10.0;

impl Drawn {
    /// A new frame: forget the last, and take the camera
    pub fn begin(&mut self, view: Option<View>) {
        self.view = view;
        self.grenades.clear();
        self.candidates.clear();
        self.drawn.clear();
        self.bodies.clear();
    }

    /// A grenade in the air was drawn at `at`
    pub fn grenade(&mut self, at: [f32; 3]) {
        let screen = self.view.and_then(|v| v.project(at));
        self.grenades.push(GrenadeDrawn { screen });
    }

    /// A character stands at `feet` and the pass is deciding whether to draw it. It counts as
    /// in view when its chest is in the frustum and the eye of player `me` has a clear line to it.
    pub fn candidate(&mut self, sim: &Sim, me: usize, key: u32, feet: [f32; 3]) {
        let (true, Some(view)) = (self.on, self.view) else { return };
        let chest = [feet[0], feet[1] + 100.0, feet[2]];
        let eye = sim.eye(me);
        // A clear line (the sim's own sight test: walls and smoke stop it) to the head, chest or knees is enough
        let clear = [160.0, 100.0, 40.0].iter().any(|up| {
            let at = [feet[0], feet[1] + up, feet[2]];
            let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
            let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            sim.bot_sight_reach(eye, at) >= dist - SIGHT_SLACK
        });
        self.candidates.push((key, view.sees(chest) && clear));
    }

    /// The character `key` was drawn
    pub fn character(&mut self, key: u32) {
        self.drawn.push(key);
    }

    /// Player `slot`'s body is about to be drawn with `current` as the modelview matrix: its yaw is
    /// read from that, not from what the drawing was asked for
    pub fn body_matrix(&mut self, slot: usize, current: &[f32; 16]) {
        if let Some(view) = self.view {
            self.bodies.push(BodyDrawn { slot, yaw_deg: view.drawn_yaw(current) });
        }
    }

    /// The characters in view that were not drawn
    pub fn missing(&self) -> Vec<u32> {
        self.candidates.iter().filter(|(k, in_view)| *in_view && !self.drawn.contains(k)).map(|(k, _)| *k).collect()
    }
}

/// The angle in degrees between the way a body drawn at `yaw_deg` faces (model forward is +z, so
/// yaw 0 faces +z and 180 faces -z) and the flat direction `want`
pub fn facing_error(yaw_deg: f32, want: [f32; 2]) -> f32 {
    let (s, c) = yaw_deg.to_radians().sin_cos();
    let len = (want[0] * want[0] + want[1] * want[1]).sqrt().max(1e-6);
    ((s * want[0] + c * want[1]) / len).clamp(-1.0, 1.0).acos().to_degrees()
}

/// The flat direction from player `slot` to the rungs of the ladder it is climbing: a body on a
/// ladder is on its `out` side, and faces the rungs
pub fn toward_ladder(sim: &Sim, slot: usize) -> Option<[f32; 2]> {
    let on = sim.players.get(slot)?.ladder.filter(|l| l.phase.height().is_some())?;
    let ladder = sim.ladders.get(on.index)?;
    Some([-ladder.out[0], -ladder.out[1]])
}

/// What a scene's frames add up to
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    /// Consecutive frames, up to now, with a grenade drawn in view, and the best run of the scene
    pub grenade_run: u32,
    pub grenade_best: u32,
    /// Frames with a character in view, and characters in view that were not drawn
    pub in_view_frames: u32,
    pub missed: u32,
    /// Frames with a body drawn climbing, and the most any faced away from its ladder, in degrees
    pub ladder_frames: u32,
    pub ladder_worst: f32,
    /// The slot of the body that faced furthest off its ladder
    pub ladder_slot: Option<usize>,
}

impl Tally {
    /// Reads one frame. `toward_ladder` says, for a player's slot, the flat direction to the rungs
    /// of the ladder it is climbing, or none when it is not climbing.
    pub fn frame(&mut self, drawn: &Drawn, toward_ladder: impl Fn(usize) -> Option<[f32; 2]>) {
        if drawn.grenades.iter().any(GrenadeDrawn::in_view) {
            self.grenade_run += 1;
            self.grenade_best = self.grenade_best.max(self.grenade_run);
        } else {
            self.grenade_run = 0;
        }
        if drawn.candidates.iter().any(|(_, in_view)| *in_view) {
            self.in_view_frames += 1;
        }
        self.missed += drawn.missing().len() as u32;
        for b in &drawn.bodies {
            let Some(toward) = toward_ladder(b.slot) else { continue };
            self.ladder_frames += 1;
            let error = facing_error(b.yaw_deg, toward);
            if error > self.ladder_worst || self.ladder_slot.is_none() {
                self.ladder_worst = self.ladder_worst.max(error);
                self.ladder_slot = Some(b.slot);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera at the origin looking down -z with a 90 degree view and a square screen
    fn view() -> View {
        let mut modelview = [0.0; 16];
        for i in 0..4 {
            modelview[i * 4 + i] = 1.0;
        }
        let mut projection = [0.0; 16];
        projection[0] = 1.0;
        projection[5] = 1.0;
        projection[10] = -1.002;
        projection[11] = -1.0;
        projection[14] = -0.2;
        View { modelview, projection }
    }

    #[test]
    fn the_view_says_where_the_eye_is() {
        // Turned a quarter about the height, then moved: the eye is what the matrix takes to the middle
        let modelview = [0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -30.0, -5.0, 7.0, 1.0];
        let view = View { modelview, projection: [0.0; 16] };
        let [x, y, z] = view.eye();
        assert_eq!(times(&modelview, [x, y, z, 1.0]), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_point_ahead_is_projected_and_one_to_the_side_or_behind_is_not_in_view() {
        let v = view();
        let ahead = v.project([0.0, 0.0, -100.0]).unwrap();
        assert!(ahead[0].abs() < 1e-5 && ahead[1].abs() < 1e-5);
        assert!(v.sees([50.0, 20.0, -100.0]));
        assert!(!v.sees([150.0, 0.0, -100.0]), "outside the 90 degree view");
        assert!(!v.sees([0.0, 150.0, -100.0]));
        assert_eq!(v.project([0.0, 0.0, 100.0]), None, "behind the camera");
        assert!(!v.sees([0.0, 0.0, 100.0]));
    }

    #[test]
    fn a_grenade_counts_in_view_only_when_drawn_inside_the_frame() {
        let mut d = Drawn::default();
        d.begin(Some(view()));
        d.grenade([10.0, 0.0, -200.0]);
        d.grenade([900.0, 0.0, -200.0]);
        d.grenade([0.0, 0.0, 200.0]);
        let seen: Vec<bool> = d.grenades.iter().map(GrenadeDrawn::in_view).collect();
        assert_eq!(seen, [true, false, false]);
        d.begin(None);
        assert!(d.grenades.is_empty());
        d.grenade([0.0, 0.0, -10.0]);
        assert!(!d.grenades[0].in_view(), "without a camera there is nowhere on the screen");
    }

    #[test]
    fn a_character_in_view_that_was_not_drawn_is_missing() {
        let mut d = Drawn::default();
        d.begin(Some(view()));
        d.candidates = vec![(1, true), (2, true), (3, false)];
        d.character(1);
        assert_eq!(d.missing(), vec![2], "3 is out of view and need not be drawn");
        d.character(2);
        assert!(d.missing().is_empty());
    }

    #[test]
    fn the_tally_keeps_runs_misses_and_the_worst_ladder_facing() {
        let mut t = Tally::default();
        let mut d = Drawn::default();
        let on_screen = |d: &mut Drawn, at: f32| {
            d.begin(Some(view()));
            d.grenade([at, 0.0, -200.0]);
        };
        for _ in 0..3 {
            on_screen(&mut d, 0.0);
            t.frame(&d, |_| None);
        }
        on_screen(&mut d, 5000.0);
        t.frame(&d, |_| None);
        assert_eq!((t.grenade_run, t.grenade_best), (0, 3), "a frame with it off the screen ends the run");
        for _ in 0..2 {
            on_screen(&mut d, 0.0);
            t.frame(&d, |_| None);
        }
        assert_eq!((t.grenade_run, t.grenade_best), (2, 3));
        d.begin(Some(view()));
        d.candidates = vec![(7, true)];
        t.frame(&d, |_| None);
        assert_eq!((t.in_view_frames, t.missed), (1, 1));
        d.character(7);
        t.frame(&d, |_| None);
        assert_eq!((t.in_view_frames, t.missed), (2, 1));
        // A climber facing 20 degrees off the rungs, and one facing them
        d.begin(Some(view()));
        d.bodies.push(BodyDrawn { slot: 1, yaw_deg: 160.0 });
        d.bodies.push(BodyDrawn { slot: 2, yaw_deg: 180.0 });
        t.frame(&d, |slot| (slot != 3).then_some([0.0, -1.0]));
        assert_eq!(t.ladder_frames, 2);
        assert!((t.ladder_worst - 20.0).abs() < 0.01, "{}", t.ladder_worst);
        d.begin(Some(view()));
        d.bodies.push(BodyDrawn { slot: 3, yaw_deg: 0.0 });
        t.frame(&d, |slot| (slot != 3).then_some([0.0, -1.0]));
        assert_eq!(t.ladder_frames, 2, "a body not on a ladder is not measured");
    }

    /// The modelview of a body at `at` turned `yaw` degrees about up (what glTranslatef then glRotatef
    /// leave), seen from `view`
    fn drawn_at(view: &View, at: [f32; 3], yaw: f32) -> [f32; 16] {
        let (s, c) = yaw.to_radians().sin_cos();
        // Column major model matrix: x' = x c + z s, z' = -x s + z c
        let model = [c, 0.0, -s, 0.0, 0.0, 1.0, 0.0, 0.0, s, 0.0, c, 0.0, at[0], at[1], at[2], 1.0];
        let mut out = [0.0; 16];
        for col in 0..4 {
            let v = times(&view.modelview, [model[col * 4], model[col * 4 + 1], model[col * 4 + 2], model[col * 4 + 3]]);
            out[col * 4..col * 4 + 4].copy_from_slice(&v);
        }
        out
    }

    /// A camera turned 30 degrees about up, so the view's own turn has to be undone
    fn turned_view() -> View {
        let (s, c) = 30f32.to_radians().sin_cos();
        let mut v = view();
        v.modelview = [c, 0.0, -s, 0.0, 0.0, 1.0, 0.0, 0.0, s, 0.0, c, 0.0, -5.0, -100.0, -300.0, 1.0];
        v
    }

    #[test]
    fn the_yaw_a_body_is_drawn_at_is_read_from_its_matrix() {
        for v in [view(), turned_view()] {
            for yaw in [0.0f32, 45.0, 90.0, 180.0, -120.0] {
                let got = v.drawn_yaw(&drawn_at(&v, [10.0, 0.0, -50.0], yaw));
                let diff = (got - yaw).rem_euclid(360.0);
                assert!(diff < 0.01 || diff > 359.99, "yaw {yaw} read as {got}");
            }
        }
    }

    #[test]
    fn a_body_drawn_at_a_wrong_yaw_fails_the_ladder_check() {
        let v = turned_view();
        let toward = |_: usize| Some([0.0, -1.0]);
        // Facing the rungs (-z): 180
        let mut t = Tally::default();
        let mut d = Drawn::default();
        d.begin(Some(v));
        d.body_matrix(4, &drawn_at(&v, [0.0, 0.0, -50.0], 180.0));
        t.frame(&d, toward);
        assert!(t.ladder_frames == 1 && t.ladder_worst < 0.01, "{t:?}");
        // Drawn turned 90 degrees away, whatever the look says
        d.begin(Some(v));
        d.body_matrix(4, &drawn_at(&v, [0.0, 0.0, -50.0], 90.0));
        t.frame(&d, toward);
        assert!((t.ladder_worst - 90.0).abs() < 0.1, "{t:?}");
        assert_eq!(t.ladder_slot, Some(4));
        let check = crate::testrun_expect::Expect::parse("facing_ladder 1").unwrap();
        let facts = crate::testrun_expect::Facts { ladder_frames: t.ladder_frames, ladder_worst: t.ladder_worst, t: 3.0, ..Default::default() };
        let mut tracker = crate::testrun_expect::Tracker::new(&[check]);
        tracker.update(&facts);
        assert!(tracker.failed(), "a body drawn 90 degrees off must fail facing_ladder 1");
    }

    #[test]
    fn facing_is_the_angle_to_the_wanted_direction() {
        assert!(facing_error(180.0, [0.0, -1.0]) < 0.01, "yaw 180 faces -z");
        assert!(facing_error(0.0, [0.0, 1.0]) < 0.01);
        assert!((facing_error(90.0, [0.0, 1.0]) - 90.0).abs() < 0.01);
        assert!((facing_error(0.0, [0.0, -1.0]) - 180.0).abs() < 0.01, "turned right round");
        assert!((facing_error(135.0, [0.0, -1.0]) - 45.0).abs() < 0.01);
    }
}
