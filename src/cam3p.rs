//! The modern over-the-shoulder camera (an addition: the older third-person camera, in
//! `net::watch`, stays the default). The camera sits behind and above the head, off to one
//! shoulder; the view's middle is what the man aims at (his aim turns to the point the camera
//! looks at), and shots still leave his head along that aim. Render and input only: nothing
//! here is simulation state.

use crate::net::watch::Pose;
use crate::sim::Sim;

type V3 = [f32; 3];

/// The tuning the player sets: units from the head, back along the view, up, and to the side
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub back: f32,
    pub up: f32,
    pub side: f32,
}

/// The settings' starting values
pub const DEFAULT_BACK: f32 = 125.0;
pub const DEFAULT_UP: f32 = 36.0;
pub const DEFAULT_SIDE: f32 = 12.0;
/// Fully aimed, the camera keeps this much of its distance and shifts this many times as far
/// to the side
pub const AIM_BACK_KEEP: f32 = 0.5;
pub const AIM_SIDE_GAIN: f32 = 1.5;
/// A shoulder swap takes this many seconds
pub const SWAP_SECONDS: f32 = 0.2;
/// How near a wall the camera may come, in units
pub const WALL_MARGIN: f32 = 10.0;
/// How fast a camera that was pulled in by a wall comes back out, per second
pub const PULL_RECOVER: f32 = 6.0;
/// How far the camera's look is followed to find the point it aims at
pub const AIM_REACH: f32 = 20000.0;
/// A point the head's line stops this far short of is blocked
pub const BLOCK_STEP: f32 = 10.0;
/// par+: cam3p_modern
/// How near, over the ground, a point the camera rests on no longer turns the man toward it, and from where on it does in
/// full: a wall he stands against would turn him far aside, and his forward with him
pub const TURN_NEAR: [f32; 2] = [100.0, 200.0];
/// A man whose middle is this near the camera to the side, and who is as high, fills the view: the next man of a file
/// walks about where the camera is
pub const MAN_NEAR: f32 = 60.0;
/// How far over a man's feet the camera still looks through him
pub const MAN_TALL: f32 = 240.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    /// -1 over the left shoulder to 1 over the right, moving at the swap's speed
    pub shoulder: f32,
    /// How much of the way out to its place a wall lets the camera go, 0 to 1
    pub pull: f32,
    /// The head cannot reach the point the camera aims at
    pub blocked: bool,
}

impl State {
    pub const fn new() -> State {
        State { shoulder: 1.0, pull: 1.0, blocked: false }
    }

    /// `dt` seconds: the shoulder moves toward the side wanted, and the wall's pull-in follows
    /// `reach` at once in and eases out
    pub fn step(&mut self, dt: f32, side_wanted: f32, reach: f32) {
        let travel = 2.0 / SWAP_SECONDS * dt;
        self.shoulder += (side_wanted - self.shoulder).clamp(-travel, travel);
        self.pull = if reach < self.pull { reach } else { self.pull + (reach - self.pull) * (1.0 - (-PULL_RECOVER * dt).exp()) };
    }

    /// The shoulder as the camera uses it: eased between the sides
    pub fn eased(&self) -> f32 {
        let t = ((self.shoulder + 1.0) / 2.0).clamp(0.0, 1.0);
        (t * t * (3.0 - 2.0 * t)) * 2.0 - 1.0
    }
}

/// The side the camera wants: over the shoulder a lean goes to (right is true), else the one the
/// player picked
pub fn side_wanted(lean_right: Option<bool>, prefers_left: bool) -> f32 {
    match lean_right {
        Some(true) => 1.0,
        Some(false) => -1.0,
        None if prefers_left => -1.0,
        None => 1.0,
    }
}

/// Whether the camera is in use: the player has it on and a host (when there is one) allows it
pub fn active(own: bool, host: Option<bool>) -> bool {
    own && host.unwrap_or(true)
}

/// Where the map's right is, for a heading
fn right_of(yaw: f32) -> V3 {
    let y = yaw.to_radians();
    [y.cos(), 0.0, y.sin()]
}

/// Where the camera sits and which way it looks, with the wall's reach (0 to 1) it is going
/// toward. `orbit` turns the view round the man (a watcher's mouse); `aim` is how far the gun is
/// raised, 0 to 1, which brings the camera in and over.
pub fn place(sim: &Sim, head: V3, yaw: f32, pitch: f32, orbit: (f32, f32), p: &Params, st: &State, aim: f32) -> (Pose, f32) {
    let (yaw, pitch) = (yaw + orbit.0, (pitch + orbit.1).clamp(-89.0, 89.0));
    let aim = aim.clamp(0.0, 1.0);
    let back = p.back * (1.0 + (AIM_BACK_KEEP - 1.0) * aim);
    let side = p.side * (1.0 + (AIM_SIDE_GAIN - 1.0) * aim) * st.eased();
    let look = crate::net::watch::aim_vector(yaw, pitch);
    let right = right_of(yaw);
    let want = [0, 1, 2].map(|k| head[k] - look[k] * back + right[k] * side + if k == 1 { p.up } else { 0.0 });
    let line = [0, 1, 2].map(|k| want[k] - head[k]);
    let length = (line[0] * line[0] + line[1] * line[1] + line[2] * line[2]).sqrt();
    let reach = if length < 1e-3 {
        1.0
    } else {
        let dir = line.map(|v| v / length);
        sim.world.raycast(head, dir, length).map_or(1.0, |hit| ((hit - WALL_MARGIN).max(0.0) / length).min(1.0))
    };
    let go = st.pull.min(reach);
    (Pose { eye: [0, 1, 2].map(|k| head[k] + line[k] * go), yaw, pitch }, reach)
}

/// Whether the man whose feet are at `feet` stands where the camera is, `eye`, and is left out of the picture
pub fn in_the_way(eye: V3, feet: V3) -> bool {
    let (x, z) = (eye[0] - feet[0], eye[2] - feet[2]);
    x * x + z * z < MAN_NEAR * MAN_NEAR && (0.0..MAN_TALL).contains(&(eye[1] - feet[1]))
}

/// What the man aims at: the heading and pitch from his head to the point the camera aims at
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub yaw: f32,
    pub pitch: f32,
    pub point: V3,
    pub blocked: bool,
}

/// The man's aim for a camera at `eye` looking along `yaw`, `pitch`, from his `head`: the look is
/// followed from the camera's place level with the head (never nearer, so what the camera could
/// see round a corner is not aimed at), to the level or the end of its reach
pub fn man_aim(sim: &Sim, head: V3, eye: V3, yaw: f32, pitch: f32) -> Aim {
    let look = crate::net::watch::aim_vector(yaw, pitch);
    let ahead = (0..3).map(|k| (head[k] - eye[k]) * look[k]).sum::<f32>().max(0.0);
    let start = [0, 1, 2].map(|k| eye[k] + look[k] * ahead);
    let far = sim.world.raycast(start, look, AIM_REACH).unwrap_or(AIM_REACH);
    let point = [0, 1, 2].map(|k| start[k] + look[k] * far);
    let line = [0, 1, 2].map(|k| point[k] - head[k]);
    let length = (line[0] * line[0] + line[1] * line[1] + line[2] * line[2]).sqrt();
    if length < 1.0 {
        return Aim { yaw, pitch, point, blocked: false };
    }
    let dir = line.map(|v| v / length);
    let blocked = sim.world.raycast(head, dir, length).is_some_and(|hit| hit < length - BLOCK_STEP);
    let turn = {
        let to_point = (-dir[0]).atan2(dir[2]).to_degrees() - yaw;
        to_point - (to_point / 360.0).round() * 360.0
    };
    let share = ((line[0].hypot(line[2]) - TURN_NEAR[0]) / (TURN_NEAR[1] - TURN_NEAR[0])).clamp(0.0, 1.0);
    Aim { yaw: yaw + turn * share, pitch: dir[1].clamp(-1.0, 1.0).asin().to_degrees(), point, blocked }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::lab::demo_setup;
    use crate::net::setup::build_sim;
    use crate::net::watch::aim_vector;

    const P: Params = Params { back: DEFAULT_BACK, up: DEFAULT_UP, side: DEFAULT_SIDE };

    fn sim() -> Sim {
        build_sim(&demo_setup()).unwrap()
    }

    fn dist(a: V3, b: V3) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    #[test]
    fn the_modern_camera_aims_the_man_at_the_crosshair_point() {
        let sim = sim();
        let head = [0.0, 165.0, 0.0];
        let (pose, _) = place(&sim, head, 0.0, 0.0, (0.0, 0.0), &P, &State::new(), 0.0);
        // Over the right shoulder, behind and above the head
        assert!(pose.eye[0] > 5.0 && pose.eye[2] < -100.0 && pose.eye[1] > head[1] + 20.0, "{:?}", pose.eye);
        let aim = man_aim(&sim, head, pose.eye, pose.yaw, pose.pitch);
        // The camera looks straight down +z and ends on the far wall; the man looks at that point
        assert!((aim.point[2] - crate::demo::DEPTH / 2.0).abs() < 1.0, "{:?}", aim.point);
        let along = aim_vector(aim.yaw, aim.pitch);
        let len = dist(head, aim.point);
        let reached = [0, 1, 2].map(|k| head[k] + along[k] * len);
        assert!(dist(reached, aim.point) < 0.5, "the man's aim {aim:?} reaches {reached:?}, not {:?}", aim.point);
        // The camera is to his right, so he turns right of straight on (a smaller heading), and the
        // camera is above, so he looks up to the same point
        assert!(aim.yaw < -0.1 && aim.pitch > 0.1 && !aim.blocked, "{aim:?}");
    }

    #[test]
    fn against_a_wall_he_faces_as_the_view_does_on_either_shoulder() {
        let sim = sim();
        let wall = crate::demo::DEPTH / 2.0;
        for (shoulder, side) in [(-1.0, P.side), (1.0, P.side), (-1.0, 45.0), (1.0, 45.0)] {
            let p = Params { side, ..P };
            let st = State { shoulder, ..State::new() };
            let turned = |off: f32| {
                let head = [0.0, 165.0, wall - off];
                let (pose, _) = place(&sim, head, 720.0, 0.0, (0.0, 0.0), &p, &st, 0.0);
                man_aim(&sim, head, pose.eye, pose.yaw, pose.pitch).yaw - 720.0
            };
            // Pressed against it: forward goes straight on, not along the wall
            assert!(turned(39.0).abs() < 0.01, "{shoulder}: {}", turned(39.0));
            // Away from it he aims at the crosshair's point in full, to the camera's side
            let full = (side / 300.0).atan().to_degrees();
            assert!((turned(300.0) + shoulder * full).abs() < 0.2, "{shoulder}: {} for {full}", turned(300.0));
            // Between the two nothing jumps
            let steps: Vec<f32> = (39..300).map(|d| turned(d as f32)).collect();
            assert!(steps.windows(2).all(|w| (w[1] - w[0]).abs() < 0.5), "{steps:?}");
        }
    }

    #[test]
    fn the_crosshair_shows_blocked_when_the_head_cannot_reach_the_point() {
        let sim = sim();
        let head = [-490.0, 165.0, 0.0];
        // A camera outside the west wall looks along +z past the room: the point is far off the
        // wall's other side, and the head's line meets the north wall first
        let aim = man_aim(&sim, head, [-520.0, 165.0, -100.0], 0.0, 0.0);
        assert!(aim.blocked, "{aim:?}");
        let clear = man_aim(&sim, [0.0, 165.0, 0.0], [0.0, 165.0, -100.0], 0.0, 0.0);
        assert!(!clear.blocked, "{clear:?}");
    }

    #[test]
    fn a_shoulder_swap_blends_over_0_2_s() {
        let mut st = State::new();
        assert_eq!(st.eased(), 1.0);
        st.step(0.1, -1.0, 1.0);
        assert!(st.eased().abs() < 0.01, "halfway after 0.1 s: {}", st.eased());
        st.step(0.1, -1.0, 1.0);
        assert_eq!(st.eased(), -1.0);
        st.step(1.0, -1.0, 1.0);
        assert_eq!(st.eased(), -1.0, "it stops at the side");
    }

    #[test]
    fn leaning_left_puts_the_camera_over_the_left_shoulder() {
        assert_eq!(side_wanted(Some(false), false), -1.0);
        assert_eq!(side_wanted(Some(true), true), 1.0);
        assert_eq!(side_wanted(None, true), -1.0);
        assert_eq!(side_wanted(None, false), 1.0);
        let sim = sim();
        let head = [0.0, 165.0, 0.0];
        let left = State { shoulder: -1.0, ..State::new() };
        let (pose, _) = place(&sim, head, 0.0, 0.0, (0.0, 0.0), &P, &left, 0.0);
        assert!(pose.eye[0] < -5.0, "{:?}", pose.eye);
    }

    #[test]
    fn a_host_that_forbids_it_gives_the_original_camera() {
        assert!(active(true, None), "alone");
        assert!(active(true, Some(true)));
        assert!(!active(true, Some(false)), "the host's rule is off");
        assert!(!active(false, Some(true)) && !active(false, None), "the player's own setting is off");
    }

    #[test]
    fn orbiting_a_watched_man_does_not_turn_him() {
        let sim = sim();
        let head = [0.0, 165.0, 0.0];
        let (plain, _) = place(&sim, head, 20.0, 0.0, (0.0, 0.0), &P, &State::new(), 0.0);
        let (orbited, _) = place(&sim, head, 20.0, 0.0, (40.0, 10.0), &P, &State::new(), 0.0);
        // The view swings round him; his own heading is the one passed in and nothing here changes it
        assert!((orbited.yaw - plain.yaw - 40.0).abs() < 0.01 && (orbited.pitch - plain.pitch - 10.0).abs() < 0.01);
        assert!(dist(orbited.eye, plain.eye) > 50.0, "the camera moved round the man");
        assert!(dist(orbited.eye, head) > 100.0 && dist(plain.eye, head) > 100.0);
    }

    #[test]
    fn the_next_man_of_the_file_does_not_fill_the_view() {
        let sim = sim();
        let head = [0.0, 165.0, 0.0];
        let (pose, _) = place(&sim, head, 20.0, 0.0, (0.0, 0.0), &P, &State::new(), 0.0);
        let level = (pose.eye[0] * pose.eye[0] + pose.eye[2] * pose.eye[2]).sqrt();
        let behind = |far: f32| [pose.eye[0] / level * far, 0.0, pose.eye[2] / level * far];
        assert!(in_the_way(pose.eye, behind(130.0)), "a file's step behind the man");
        assert!(!in_the_way(pose.eye, [0.0; 3]), "the man himself is seen");
        assert!(!in_the_way(pose.eye, behind(260.0)), "the one after him is behind the camera");
        assert!(!in_the_way(pose.eye, [pose.eye[0], -300.0, pose.eye[2]]), "a man on the floor below");
    }

    #[test]
    fn the_camera_is_pulled_in_by_a_wall_and_eases_back_out() {
        let sim = sim();
        // Close to the south wall, looking north (toward -z... the camera's back is the wall)
        let head = [0.0, 165.0, -450.0];
        let (pose, reach) = place(&sim, head, 0.0, 0.0, (0.0, 0.0), &P, &State::new(), 0.0);
        let (hx, hz) = (crate::demo::WIDTH / 2.0, crate::demo::DEPTH / 2.0);
        assert!(reach < 1.0 && pose.eye[2] > -hz + WALL_MARGIN * 0.9 && pose.eye[0].abs() < hx, "{:?} {reach}", pose.eye);
        // A camera that was in comes out gradually, not at once
        let mut st = State::new();
        st.step(0.1, 1.0, reach);
        assert!((st.pull - reach).abs() < 1e-5, "in at once");
        st.step(0.1, 1.0, 1.0);
        assert!(st.pull > reach && st.pull < 1.0, "{}", st.pull);
        // Aiming brings the camera nearer the head
        let (hip, _) = place(&sim, [0.0, 165.0, 0.0], 0.0, 0.0, (0.0, 0.0), &P, &State::new(), 0.0);
        let (aimed, _) = place(&sim, [0.0, 165.0, 0.0], 0.0, 0.0, (0.0, 0.0), &P, &State::new(), 1.0);
        assert!(dist(aimed.eye, [0.0, 165.0, 0.0]) < dist(hip.eye, [0.0, 165.0, 0.0]) - 30.0);
    }
}
