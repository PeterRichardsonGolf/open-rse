//! The shadow under a character, as the original draws it: one triangle on the floor for each foot,
//! made from the foot, the character's first light and a bone above (see `foot_triangles`), with the
//! game's `FX_shadow` picture over it. It has nothing to do with the baked shadows of the level.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use rogue_reborn::{impact, rsb};
use rogue_reborn::util::find_file;

use crate::opengl::*;

/// How far each side of a foot a triangle's base reaches
pub const FOOT_HALF: f32 = 15.0;
/// How far off the floor the shadow is lifted, so that it does not fight the floor in depth
pub const LIFT: f32 = 5.0;
/// The shadow never fades below this
pub const MIN_STRENGTH: f32 = 0.7;
/// A shadow's tip is never farther than this from its foot
pub const MAX_LENGTH: f32 = 50.0;

type V3 = [f32; 3];

/// Where a light is and how far it reaches
#[derive(Clone, Copy, Debug)]
pub struct Lamp {
    pub position: V3,
    pub range: f32,
}

/// One foot's triangle: its three corners and how dark it is
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Triangle {
    pub corners: [V3; 3],
    pub strength: f32,
}

fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn add(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn times(a: V3, k: f32) -> V3 { a.map(|c| c * k) }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
fn length(a: V3) -> f32 { dot(a, a).sqrt() }

/// The point of the floor's plane, through `on` with the unit normal `normal`, nearest to `p`
pub fn on_plane(p: V3, on: V3, normal: V3) -> V3 {
    sub(p, times(normal, dot(sub(p, on), normal)))
}

/// Where the ray from the light through `leg` meets the floor's plane (through `foot`, with the unit normal
/// `normal`), as a step from `foot`, no longer than `MAX_LENGTH`. With no light, or one not above the leg, None.
pub fn cast(lamp: Option<Lamp>, leg: V3, foot: V3, normal: V3) -> Option<V3> {
    let l = lamp?.position;
    if l[1] <= leg[1] {
        return None;
    }
    let way = sub(leg, l);
    let toward = dot(way, normal);
    if toward >= -1e-3 {
        return None;
    }
    let t = dot(sub(foot, l), normal) / toward;
    if t <= 0.0 {
        return None;
    }
    let step = sub(add(l, times(way, t)), foot);
    let long = length(step);
    Some(if long > MAX_LENGTH { times(step, MAX_LENGTH / long) } else { step })
}

/// The shadow's step moved toward `target`: all the way, or no further than `max(1, dt * 100)` a frame
pub fn smooth(now: V3, target: V3, dt: f32) -> V3 {
    let reach = (dt * 100.0).max(1.0);
    let d = sub(target, now);
    let long = length(d);
    if long <= reach { target } else { add(now, times(d, reach / long)) }
}

/// How dark a triangle is whose tip is at `apex`: full by the light, and never below 0.7
pub fn strength(apex: V3, lamp: Option<Lamp>) -> f32 {
    let Some(lamp) = lamp else { return MIN_STRENGTH };
    let d = [apex[0] - lamp.position[0], apex[1] - lamp.position[1], apex[2] - lamp.position[2]];
    let reach = lamp.range * lamp.range;
    if reach <= 0.0 {
        return MIN_STRENGTH;
    }
    (1.0 - (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) / reach).clamp(MIN_STRENGTH, 1.0)
}

/// The triangle of a foot at `foot` (on the floor, whose unit normal is `normal`) reaching `step` along it: its
/// base is the foot and fifteen units either side of it across the step, its tip the foot plus the step, all
/// lifted off the floor along the normal.
pub fn triangle(foot: V3, normal: V3, step: V3, lamp: Option<Lamp>) -> Triangle {
    let mut across = cross(normal, step);
    if length(across) <= 1e-4 {
        across = cross(normal, [1.0, 0.0, 0.0]);
    }
    let side = times(across, -FOOT_HALF / length(across));
    let base = add(foot, times(normal, LIFT));
    let apex = add(base, step);
    Triangle { corners: [add(base, side), sub(base, side), apex], strength: strength(apex, lamp) }
}

/// The two triangles under a character with its feet at `feet` (on the floor, whose unit normal is `normal`),
/// each by the lower bone of its own leg in `legs`, and its first light. `steps` are the smoothed steps of the
/// shadows from last frame, or None for a character not seen before. Returns the triangles and the steps to keep.
pub fn foot_triangles(feet: [V3; 2], legs: [V3; 2], normal: V3, lamp: Option<Lamp>, steps: Option<[V3; 2]>, dt: f32) -> ([Triangle; 2], [V3; 2]) {
    let step = [0, 1].map(|k| {
        // With no light the shadow is half the way to the other foot
        let target = cast(lamp, legs[k], feet[k], normal).unwrap_or_else(|| times(sub(feet[1 - k], feet[k]), 0.5));
        steps.map_or(target, |s| smooth(s[k], target, dt))
    });
    ([0, 1].map(|k| triangle(feet[k], normal, step[k], lamp)), step)
}

/// The shadows' picture, and each character's step from the last frame
#[derive(Default)]
pub struct Shadows {
    texture: RefCell<Option<Option<u32>>>,
    steps: RefCell<HashMap<u32, ([V3; 2], u64)>>,
    frame: std::cell::Cell<u64>,
}

impl Shadows {
    /// The shadow picture: `texture/TGAFX_shadow.rsb`, with its see-through edge
    fn texture(&self) -> Option<u32> {
        *self.texture.borrow_mut().get_or_insert_with(|| {
            let dir = Path::new("data/texture");
            let path = find_file(dir, "TGAFX_shadow", "rsb").or_else(|| find_file(dir, "FX_shadow", "rsb"))?;
            let t = rsb::read(&path).ok()?;
            let mut px = t.to_rgba8();
            if px.chunks_exact(4).all(|p| p[3] == 255) {
                impact::key_alpha(&mut px, t.width as usize, t.height as usize);
            }
            let id = upload_world_rgba_to_gl(t.width, t.height, &px)?;
            unsafe {
                glBindTexture(GL_TEXTURE_2D, id);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as i32);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as i32);
            }
            Some(id)
        })
    }

    /// Starts a frame, so that a character drawn twice in it moves its shadow once
    pub fn begin_frame(&self) {
        self.frame.set(self.frame.get() + 1);
    }

    /// Draws the shadow of the character `key`, in the level's space: `feet` are its two feet on
    /// the floor, whose unit normal is `normal`, `legs` the lower bone of each leg, `lamp` its first light
    pub fn draw(&self, key: u32, feet: [V3; 2], legs: [V3; 2], normal: V3, lamp: Option<Lamp>, dt: f32) {
        let Some(texture) = self.texture() else { return };
        let (last, again) = match self.steps.borrow().get(&key) {
            Some(&(step, frame)) => (Some(step), frame == self.frame.get()),
            None => (None, false),
        };
        // The same frame's second look keeps what the first made
        let (triangles, step) = foot_triangles(feet, legs, normal, lamp, last, if again { 0.0 } else { dt });
        self.steps.borrow_mut().insert(key, (step, self.frame.get()));
        unsafe {
            glEnable(GL_TEXTURE_2D);
            glBindTexture(GL_TEXTURE_2D, texture);
            glEnable(GL_BLEND);
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            glDepthMask(0);
            glDisable(GL_CULL_FACE);
            glEnable(GL_POLYGON_OFFSET_FILL);
            glPolygonOffset(-2.0, -2.0);
            glBegin(GL_TRIANGLES);
            // The base is v = 1 and the tip v = 0
            for t in &triangles {
                for (c, uv) in t.corners.iter().zip([[0.0, 1.0], [1.0, 1.0], [0.5, 0.0]]) {
                    glColor4f(1.0, 1.0, 1.0, t.strength);
                    glTexCoord2f(uv[0], uv[1]);
                    glVertex3f(c[0], c[1], c[2]);
                }
            }
            glEnd();
            glDisable(GL_POLYGON_OFFSET_FILL);
            glDepthMask(1);
            glDisable(GL_BLEND);
            glColor4f(1.0, 1.0, 1.0, 1.0);
            glDisable(GL_TEXTURE_2D);
        }
    }

    /// Forgets a character that is gone
    #[cfg_attr(not(feature = "viewmodel"), allow(dead_code))]
    pub fn forget(&self, key: u32) {
        self.steps.borrow_mut().remove(&key);
    }

    /// The shadows for a scene started over: the picture kept, no character's step remembered
    pub fn restart(self) -> Shadows {
        Shadows { texture: self.texture, ..Default::default() }
    }

    /// Remembers a step for character `key`, as a frame drawing it does
    #[cfg(test)]
    pub fn remember(&self, key: u32) {
        self.steps.borrow_mut().insert(key, ([[0.0; 3]; 2], self.frame.get()));
    }

    /// How many characters' steps are remembered
    #[cfg(test)]
    pub fn remembered(&self) -> usize {
        self.steps.borrow().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(at: V3) -> Option<Lamp> {
        Some(Lamp { position: at, range: 400.0 })
    }

    #[test]
    fn a_restarted_scene_keeps_the_picture_and_forgets_the_steps() {
        let shadows = Shadows::default();
        *shadows.texture.borrow_mut() = Some(Some(7));
        shadows.remember(3);
        let shadows = shadows.restart();
        assert_eq!(*shadows.texture.borrow(), Some(Some(7)), "the picture is not loaded again");
        assert_eq!(shadows.remembered(), 0);
    }

    const UP: V3 = [0.0, 1.0, 0.0];
    const FEET: [V3; 2] = [[-10.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
    const LEGS: [V3; 2] = [[-10.0, 30.0, 0.0], [10.0, 30.0, 0.0]];

    fn close(a: V3, b: V3) -> bool {
        length(sub(a, b)) < 1e-2
    }

    #[test]
    fn a_low_light_puts_the_tip_at_fifty_and_no_farther() {
        let step = cast(lamp([-1000.0, 40.0, 0.0]), LEGS[0], FEET[0], UP).unwrap();
        assert!((length(step) - 50.0).abs() < 1e-2 && step[0] > 49.0, "{step:?}");
    }

    #[test]
    fn a_light_over_the_head_throws_a_short_shadow_by_the_leg() {
        // Each light is 200 over the floor: the ray through a leg 30 up lands 30/170 of the way past it
        let (_, steps) = foot_triangles(FEET, LEGS, UP, lamp([0.0, 200.0, 0.0]), None, 0.016);
        for k in 0..2 {
            assert!(close(steps[k], [LEGS[k][0] * 30.0 / 170.0, 0.0, 0.0]), "{steps:?}");
        }
    }

    #[test]
    fn a_leg_put_forward_throws_its_own_step() {
        let legs = [[-10.0, 30.0, 20.0], [10.0, 30.0, 0.0]];
        let (tris, steps) = foot_triangles(FEET, legs, UP, lamp([0.0, 200.0, -100.0]), None, 0.016);
        assert!(steps[0][2] > steps[1][2] + 10.0, "{steps:?}");
        for k in 0..2 {
            assert!(close(tris[k].corners[2], add(FEET[k], add(steps[k], [0.0, LIFT, 0.0]))));
        }
    }

    #[test]
    fn no_light_or_a_light_not_above_the_leg_gives_half_the_way_to_the_other_foot() {
        for l in [None, lamp([0.0, 30.0, 500.0])] {
            let (tris, steps) = foot_triangles(FEET, LEGS, UP, l, None, 0.016);
            assert_eq!(steps, [[10.0, 0.0, 0.0], [-10.0, 0.0, 0.0]]);
            assert!(close(tris[0].corners[2], [0.0, LIFT, 0.0]) && close(tris[1].corners[2], [0.0, LIFT, 0.0]));
        }
    }

    #[test]
    fn a_triangle_is_fifteen_either_side_of_the_foot_and_lifted_five() {
        let t = triangle([100.0, 0.0, 50.0], UP, [40.0, 0.0, 0.0], None);
        // The step runs along x, so the base lies along z
        assert!(close(t.corners[0], [100.0, 5.0, 65.0]) && close(t.corners[1], [100.0, 5.0, 35.0]), "{t:?}");
        assert!(close(t.corners[2], [140.0, 5.0, 50.0]));
    }

    #[test]
    fn on_a_slope_the_base_the_tip_and_the_lift_lie_by_its_normal() {
        let (s, c) = 20f32.to_radians().sin_cos();
        let normal = [-s, c, 0.0];
        let feet = [[0.0, 0.0, -10.0], [0.0, 0.0, 10.0]];
        let legs = [[0.0, 30.0, -10.0], [0.0, 30.0, 10.0]];
        let (tris, steps) = foot_triangles(feet, legs, normal, lamp([-200.0, 200.0, 0.0]), None, 0.016);
        for k in 0..2 {
            assert!(dot(steps[k], normal).abs() < 1e-3, "the step leaves the slope: {steps:?}");
            assert!(length(steps[k]) > 1.0);
            for corner in tris[k].corners {
                assert!((dot(sub(corner, feet[k]), normal) - LIFT).abs() < 1e-3, "{corner:?}");
            }
        }
        assert!(close(on_plane([3.0, 8.0, 1.0], [0.0; 3], normal), add([3.0, 8.0, 1.0], times(normal, 3.0 * s - 8.0 * c))));
    }

    #[test]
    fn the_shadow_is_darkest_by_the_light_and_never_below_seventy_percent() {
        let l = lamp([0.0, 0.0, 0.0]);
        assert!((strength([0.0, 0.0, 0.0], l) - 1.0).abs() < 1e-6);
        // At half the range: 1 - 1/4
        assert!((strength([200.0, 0.0, 0.0], l) - 0.75).abs() < 1e-6);
        assert_eq!(strength([400.0, 0.0, 0.0], l), MIN_STRENGTH);
        assert_eq!(strength([900.0, 0.0, 0.0], l), MIN_STRENGTH);
        assert_eq!(strength([0.0; 3], None), MIN_STRENGTH);
    }

    #[test]
    fn each_step_moves_a_little_at_a_time() {
        // At 60 frames a second a hundred a second is under two a frame
        let s = smooth([0.0; 3], [100.0, 0.0, 0.0], 1.0 / 60.0);
        assert!((s[0] - 100.0 / 60.0).abs() < 1e-4);
        // A small change lands at once
        assert_eq!(smooth([0.0; 3], [0.5, 0.0, 0.0], 1.0 / 60.0), [0.5, 0.0, 0.0]);
        // A long frame reaches further, in any direction
        assert!((smooth([0.0; 3], [0.0, 100.0, 0.0], 0.5)[1] - 50.0).abs() < 1e-3);
        let (_, first) = foot_triangles(FEET, LEGS, UP, lamp([-1000.0, 40.0, 0.0]), None, 0.016);
        assert!(length(first[0]) > 49.0, "a man not seen before takes his steps at once");
        let (_, held) = foot_triangles(FEET, LEGS, UP, lamp([-1000.0, 40.0, 0.0]), Some([[0.0; 3]; 2]), 0.016);
        assert!(length(held[0]) < 3.0 && length(held[1]) < 3.0);
    }
}
