//! The fixed camera of a replay: put at a place from which the man viewed is seen, and left there, turning to
//! keep him in the middle, until he is too far or too near, something stands between, or some seconds pass.
//! The farther he is from it, the narrower its view.

use crate::net::watch::Pose;
use crate::sim::Sim;

type V3 = [f32; 3];

/// A new place is wanted when the man is farther than this from the camera, or nearer than this ...
const TOO_FAR: f32 = 1500.0;
const TOO_NEAR: f32 = 100.0;
/// ... or this long after the last one; it is looked for only this long after it
const STALE: f32 = 10.0;
const HOLD_OFF: f32 = 1.0;
/// The view goes down toward him by this much for each unit across
const DIP: f32 = 0.3;
/// The sine and cosine of an eighth of a turn
const EIGHTH: f32 = 0.7071;
/// How far a place is looked for, and the nearest a face may be for one in front of it
const REACH: f32 = 800.0;
const NEAREST_FACE: f32 = 150.0;
const OFF_THE_FACE: f32 = 50.0;
const SECOND_REACH: f32 = 795.0;
/// How far the place is kept out of the level
const KEPT_OUT: f32 = 8.0;
/// The width's measure: this up to the near distance, then less, by the distance squared
const WIDTH: f32 = 1.8;
const WIDTH_LOST: f32 = 0.9;
const NEAR_SQUARED: f32 = 250_000.0;
const SPAN_SQUARED: f32 = 2_000_000.0;

#[derive(Clone, Debug)]
pub struct Fixed {
    slot: Option<usize>,
    at: V3,
    /// The direction last taken
    number: usize,
    placed_at: f32,
    /// A new place is owed: the mode was just chosen, or the man viewed changed
    asked: bool,
}

impl Default for Fixed {
    fn default() -> Self {
        Fixed { slot: None, at: [0.0; 3], number: 6, placed_at: 0.0, asked: false }
    }
}

/// The five directions tried from the man, by his look in map space; straight down is the sixth. The fourth
/// and fifth are the second and third again: the original turns them upward only in some rooms, and which
/// rooms is not read here.
fn directions(look: V3) -> [V3; 6] {
    let back = [-look[0], -DIP, -look[2]];
    let long = length(back);
    let [x, y, z] = back.map(|v| v / long);
    let one = [EIGHTH * (x - z), y, EIGHTH * (z + x)];
    let other = [EIGHTH * (z + x), y, EIGHTH * (z - x)];
    [[x, y, z], one, other, one, other, [0.0, -1.0, 0.0]]
}

/// The width of the view from `at` of a man whose head is at `head`, as a share of the normal one
pub fn width(at: V3, head: V3) -> f32 {
    let far = length(sub(at, head));
    let squared = far * far;
    if squared < NEAR_SQUARED { 1.0 } else { (WIDTH - WIDTH_LOST * (squared - NEAR_SQUARED) / SPAN_SQUARED) / WIDTH }
}

/// The place along `way` from the head, or none when a face is too near or the line ends in no room
fn place(sim: &Sim, head: V3, way: V3) -> Option<V3> {
    let out = |far: f32| [0, 1, 2].map(|k| head[k] - way[k] * far);
    if let Some(hit) = sim.world.raycast(head, way.map(|v| -v), REACH) {
        return (hit > NEAREST_FACE).then(|| out(hit - OFF_THE_FACE));
    }
    let rooms = sim.level.rooms();
    let room = rooms.locate(out(REACH), None)?;
    if rooms.locate(head, None) != Some(room) && rooms.locate(out(SECOND_REACH), None).is_some_and(|r| r != room) {
        return Some(out(SECOND_REACH));
    }
    Some(out(REACH))
}

impl Fixed {
    /// The mode left: the next time it is chosen asks for a new place
    pub fn leave(&mut self) {
        self.slot = None;
    }

    /// One frame at time `now` for the man `slot` with his head at `head`, looking `look`: where the camera
    /// stands, turned to him, and the width of its view
    pub fn frame(&mut self, sim: &Sim, slot: usize, head: V3, look: V3, now: f32) -> (Pose, f32) {
        if self.slot.is_none() {
            self.at = head;
        }
        if self.slot != Some(slot) {
            (self.slot, self.asked, self.placed_at) = (Some(slot), true, 0.0);
        }
        // A replay begun again
        if now < self.placed_at {
            self.placed_at = 0.0;
        }
        let width = width(self.at, head);
        let line = sub(head, self.at);
        let far = length(line);
        let wanted = self.asked || !(TOO_NEAR..=TOO_FAR).contains(&far) || now - self.placed_at > STALE
            || sim.world.raycast(self.at, line.map(|v| v / far), far).is_some();
        if wanted && now - self.placed_at > HOLD_OFF {
            let all = directions(look);
            let start = (self.number + 1) % 6;
            let found = (0..5).map(|k| (start + k) % 5).chain([5]).find_map(|n| Some((n, place(sim, head, all[n])?)));
            if let Some((number, at)) = found {
                (self.number, self.at, self.placed_at, self.asked) = (number, sim.world.push_out(at, KEPT_OUT), now, false);
            }
        }
        let to = sub(head, self.at);
        let pose = Pose { eye: self.at, yaw: (-to[0]).atan2(to[2]).to_degrees(), pitch: to[1].atan2(to[0].hypot(to[2])).to_degrees() };
        (pose, width)
    }
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(a: V3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::lab::demo_setup;

    const HEAD: V3 = [0.0, 165.0, 0.0];
    const AHEAD: V3 = [0.0, 0.0, 1.0];

    fn sim() -> Sim {
        crate::net::setup::build_sim(&demo_setup()).unwrap()
    }

    fn apart(a: V3, b: V3) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    #[test]
    fn the_directions_are_back_along_the_look_dipped_and_turned_an_eighth_each_way() {
        let d = directions([0.0, 0.5, 1.0]);
        let long = (1.0f32 + 0.09).sqrt();
        let (y, z) = (-0.3 / long, -1.0 / long);
        assert!(apart(d[0], [0.0, y, z]) < 1e-4, "{:?}", d[0]);
        assert!(apart(d[1], [-0.7071 * z, y, 0.7071 * z]) < 1e-4, "{:?}", d[1]);
        assert!(apart(d[2], [0.7071 * z, y, 0.7071 * z]) < 1e-4, "{:?}", d[2]);
        assert_eq!((d[3], d[4], d[5]), (d[1], d[2], [0.0, -1.0, 0.0]));
    }

    #[test]
    fn the_view_narrows_with_the_distance_to_half_at_the_farthest() {
        assert_eq!(width([0.0, 0.0, 499.0], [0.0; 3]), 1.0);
        assert!((width([0.0, 0.0, 1500.0], [0.0; 3]) - 0.5).abs() < 1e-4);
        assert!((width([0.0, 0.0, 1000.0], [0.0; 3]) - (1.8 - 0.9 * 750_000.0 / 2_000_000.0) / 1.8).abs() < 1e-4);
    }

    #[test]
    fn it_is_put_where_he_is_seen_from_above_turned_to_him_and_stays_there() {
        let sim = sim();
        let mut cam = Fixed::default();
        let (first, _) = cam.frame(&sim, 0, HEAD, AHEAD, 2.0);
        assert!(apart(first.eye, HEAD) > 100.0 && first.eye[1] > HEAD[1], "{:?}", first.eye);
        // turned to him
        let to = [HEAD[0] - first.eye[0], HEAD[2] - first.eye[2]];
        assert!((first.yaw - (-to[0]).atan2(to[1]).to_degrees()).abs() < 0.01 && first.pitch < 0.0);
        let moved = [30.0, 165.0, 0.0];
        let (second, _) = cam.frame(&sim, 0, moved, AHEAD, 5.0);
        assert_eq!(second.eye, first.eye, "it does not follow him");
        assert!(second.yaw != first.yaw, "it turns after him");
        let (third, _) = cam.frame(&sim, 0, HEAD, AHEAD, 13.0);
        assert!(third.eye != first.eye, "after ten seconds, the next direction");
    }

    #[test]
    fn a_new_place_is_not_looked_for_within_a_second_and_another_man_gets_one_at_once() {
        let sim = sim();
        let mut cam = Fixed::default();
        let (first, _) = cam.frame(&sim, 0, HEAD, AHEAD, 2.0);
        cam.at = [HEAD[0], HEAD[1], HEAD[2] + 50.0];
        assert_eq!(cam.frame(&sim, 0, HEAD, AHEAD, 2.5).0.eye, cam.at, "too near, but only just placed");
        assert!(apart(cam.frame(&sim, 0, HEAD, AHEAD, 3.5).0.eye, HEAD) > 100.0, "too near");
        let (other, _) = cam.frame(&sim, 1, HEAD, AHEAD, 3.6);
        assert!(apart(other.eye, HEAD) > 100.0);
        cam.leave();
        assert!(apart(cam.frame(&sim, 1, HEAD, AHEAD, 3.7).0.eye, HEAD) > 100.0, "chosen again, placed at once");
    }
}
