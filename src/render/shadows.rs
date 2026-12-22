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
/// A shadow's length is kept to this much, where a light is low and the ray from it runs far
pub const MAX_LENGTH: f32 = 300.0;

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

/// Where the ray from the light through `upper` meets the floor at height `floor`, as a step from
/// `from` (both on the floor). With no light, or a ray that does not come down, None.
pub fn cast(lamp: Option<Lamp>, upper: V3, from: V3, floor: f32) -> Option<[f32; 2]> {
    let l = lamp?.position;
    let drop = upper[1] - l[1];
    if drop >= -1e-3 {
        return None;
    }
    let t = (floor - l[1]) / drop;
    if t <= 0.0 {
        return None;
    }
    let hit = [l[0] + t * (upper[0] - l[0]), l[2] + t * (upper[2] - l[2])];
    let step = [hit[0] - from[0], hit[1] - from[2]];
    let length = (step[0] * step[0] + step[1] * step[1]).sqrt();
    Some(if length > MAX_LENGTH { step.map(|c| c * MAX_LENGTH / length) } else { step })
}

/// The shadow's step moved toward `target`: all the way, or no further than `max(1, dt * 100)` a frame
pub fn smooth(now: [f32; 2], target: [f32; 2], dt: f32) -> [f32; 2] {
    let reach = (dt * 100.0).max(1.0);
    let d = [target[0] - now[0], target[1] - now[1]];
    let length = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if length <= reach {
        target
    } else {
        [now[0] + d[0] * reach / length, now[1] + d[1] * reach / length]
    }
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

/// The triangle of a foot at `foot` (on the floor) reaching `step` along the floor: its base is the
/// foot and fifteen units either side of it across the step, its tip the foot plus the step, all
/// lifted off the floor.
pub fn triangle(foot: V3, step: [f32; 2], lamp: Option<Lamp>) -> Triangle {
    let length = (step[0] * step[0] + step[1] * step[1]).sqrt();
    let dir = if length > 1e-4 { [step[0] / length, step[1] / length] } else { [1.0, 0.0] };
    let across = [-dir[1], dir[0]];
    let y = foot[1] + LIFT;
    let a = [foot[0] + across[0] * FOOT_HALF, y, foot[2] + across[1] * FOOT_HALF];
    let b = [foot[0] - across[0] * FOOT_HALF, y, foot[2] - across[1] * FOOT_HALF];
    let apex = [foot[0] + step[0], y, foot[2] + step[1]];
    Triangle { corners: [a, b, apex], strength: strength(apex, lamp) }
}

/// The two triangles under a character with its feet at `feet` (on the floor), a bone above them at
/// `upper`, and its first light. `step` is the smoothed step of the shadow from last frame, or None
/// for a character not seen before. Returns the triangles and the step to keep.
pub fn foot_triangles(feet: [V3; 2], upper: V3, lamp: Option<Lamp>, step: Option<[f32; 2]>, dt: f32) -> ([Triangle; 2], [f32; 2]) {
    let mid = [(feet[0][0] + feet[1][0]) / 2.0, (feet[0][1] + feet[1][1]) / 2.0, (feet[0][2] + feet[1][2]) / 2.0];
    match cast(lamp, upper, mid, mid[1]) {
        Some(target) => {
            let step = step.map_or(target, |s| smooth(s, target, dt));
            ([triangle(feet[0], step, lamp), triangle(feet[1], step, lamp)], step)
        }
        // With no light the shadow is half the way to the other foot
        None => {
            let half = |from: V3, to: V3| [(to[0] - from[0]) / 2.0, (to[2] - from[2]) / 2.0];
            ([triangle(feet[0], half(feet[0], feet[1]), lamp), triangle(feet[1], half(feet[1], feet[0]), lamp)], [0.0; 2])
        }
    }
}

/// The shadows' picture, and each character's step from the last frame
#[derive(Default)]
pub struct Shadows {
    texture: RefCell<Option<Option<u32>>>,
    steps: RefCell<HashMap<u32, ([f32; 2], u64)>>,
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
    /// the floor, `upper` a bone above them, `lamp` its first light
    pub fn draw(&self, key: u32, feet: [V3; 2], upper: V3, lamp: Option<Lamp>, dt: f32) {
        let Some(texture) = self.texture() else { return };
        let (last, again) = match self.steps.borrow().get(&key) {
            Some(&(step, frame)) => (Some(step), frame == self.frame.get()),
            None => (None, false),
        };
        // The same frame's second look keeps what the first made
        let (triangles, step) = foot_triangles(feet, upper, lamp, last, if again { 0.0 } else { dt });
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
        self.steps.borrow_mut().insert(key, ([0.0; 2], self.frame.get()));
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

    fn length(v: [f32; 2]) -> f32 {
        (v[0] * v[0] + v[1] * v[1]).sqrt()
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

    #[test]
    fn a_light_straight_over_the_hips_leaves_no_shadow() {
        let feet = [[-10.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
        let (tris, step) = foot_triangles(feet, [0.0, 100.0, 0.0], lamp([0.0, 300.0, 0.0]), None, 0.016);
        assert!(length(step) < 1e-3, "{step:?}");
        // The triangles collapse to their bases: the tip is the foot itself
        for (t, foot) in tris.iter().zip(feet) {
            assert!((t.corners[2][0] - foot[0]).abs() < 1e-3 && (t.corners[2][2] - foot[2]).abs() < 1e-3);
        }
    }

    #[test]
    fn a_light_at_forty_five_degrees_throws_the_shadow_as_far_as_the_bone_is_high() {
        // The light is 200 up and 100 along, and the hip 100 up over the middle: the ray comes down
        // at 45 degrees, to the floor 100 further along
        let step = cast(lamp([-100.0, 200.0, 0.0]), [0.0, 100.0, 0.0], [0.0; 3], 0.0).unwrap();
        assert!((step[0] - 100.0).abs() < 1e-3 && step[1].abs() < 1e-3, "{step:?}");
    }

    #[test]
    fn no_light_or_a_light_below_the_bone_gives_half_the_way_to_the_other_foot() {
        let feet = [[0.0, 0.0, 0.0], [20.0, 0.0, 0.0]];
        for l in [None, lamp([0.0, 50.0, 0.0])] {
            let (tris, step) = foot_triangles(feet, [10.0, 100.0, 0.0], l, None, 0.016);
            assert_eq!(step, [0.0; 2]);
            assert!((tris[0].corners[2][0] - 10.0).abs() < 1e-4 && (tris[1].corners[2][0] - 10.0).abs() < 1e-4);
        }
    }

    #[test]
    fn a_triangle_is_fifteen_either_side_of_the_foot_and_lifted_five() {
        let t = triangle([100.0, 0.0, 50.0], [60.0, 0.0], None);
        // The step runs along x, so the base lies along z
        assert_eq!(t.corners[0], [100.0, 5.0, 65.0]);
        assert_eq!(t.corners[1], [100.0, 5.0, 35.0]);
        assert_eq!(t.corners[2], [160.0, 5.0, 50.0]);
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
    fn the_step_moves_a_little_at_a_time() {
        // At 60 frames a second a hundred a second is under two a frame
        let s = smooth([0.0, 0.0], [100.0, 0.0], 1.0 / 60.0);
        assert!((s[0] - 100.0 / 60.0).abs() < 1e-4);
        // A small change lands at once
        assert_eq!(smooth([0.0, 0.0], [0.5, 0.0], 1.0 / 60.0), [0.5, 0.0]);
        // A long frame reaches further
        assert!((smooth([0.0, 0.0], [100.0, 0.0], 0.5)[0] - 50.0).abs() < 1e-3);
    }

    #[test]
    fn a_new_character_takes_its_step_at_once() {
        let feet = [[-10.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
        let (_, first) = foot_triangles(feet, [0.0, 100.0, 0.0], lamp([-100.0, 200.0, 0.0]), None, 0.016);
        assert!(length(first) > 90.0);
        let (_, held) = foot_triangles(feet, [0.0, 100.0, 0.0], lamp([-100.0, 200.0, 0.0]), Some([0.0; 2]), 0.016);
        assert!(length(held) < 3.0);
    }

    #[test]
    fn a_very_long_shadow_is_kept_short() {
        let step = cast(lamp([0.0, 101.0, 0.0]), [0.0, 100.0, 500.0], [0.0; 3], 0.0).unwrap();
        assert!(length(step) <= MAX_LENGTH + 1e-3);
    }
}
