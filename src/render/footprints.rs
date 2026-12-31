//! Footprints in snow, from the feet the frame posed (see footprint.rs for the rules). Looks
//! only: nothing here reads or writes the sim.

use std::path::Path;
use rogue_reborn::footprint::{Foot, Ground, Print, Prints};
use rogue_reborn::footsteps::Footsteps;
use rogue_reborn::stp::Floor;
use rogue_reborn::util::find_file;
use rogue_reborn::{map, sim};
use crate::opengl::*;
use crate::render::assets::effect_from_model;
use crate::render::characters::FootSample;
use crate::render::draw::FlashDraw;

/// The original's two print models. It lays the right foot's for both feet, a plain defect; ours
/// lays the left foot's for the left foot.
pub struct FootprintArt {
    left: Option<FlashDraw>,
    right: Option<FlashDraw>,
}

impl FootprintArt {
    pub fn load() -> FootprintArt {
        let read = |stem: &str| {
            let path = find_file(Path::new("data/model"), stem, "qob").unwrap_or_else(|| Path::new("data/model").join(format!("{stem}.qob")));
            map::read_model(&path).ok().and_then(|m| effect_from_model(stem, &m))
        };
        FootprintArt { left: read("footp_snoL"), right: read("footp_snoR") }
    }
}

/// Lets the prints fade, and lays the ones the frame's steps leave: `feet` are the men posed this
/// frame (every one of them leaves prints: operatives, terrorists, hostages, the man watched)
pub fn track(prints: &mut Prints, feet: &mut Vec<FootSample>, sim: &sim::Sim, level: &dyn rogue_reborn::level::Level, footsteps: &mut Footsteps, dt: f32) {
    prints.update(dt);
    for s in feet.drain(..) {
        for (foot, i) in [(Foot::Left, 0), (Foot::Right, 1)] {
            let at = s.at[i];
            prints.foot(s.key, foot, s.height[i], || {
                let (floor, place) = footsteps.floor_hit(sim, level, at);
                let (point, normal) = place?;
                Some(Ground { point, normal, snow: floor == Floor::Snow })
            });
        }
    }
}

/// How much of the snow's light a print takes away at full texture alpha and full print alpha. The
/// original's print is the light picture lit as the floor is and blended over it; read off the
/// owner's screenshot (footprints-snow.png), the snow in a print is 0.91 of the snow beside it, and
/// the picture's alpha there is about a half.
const DARKEN: f32 = 0.18;

/// Draws the prints on the floor, over it and under what stands in front: tested against the level,
/// never written, blended by their alpha
pub fn draw(prints: &Prints, art: &FootprintArt) {
    if prints.is_empty() {
        return;
    }
    unsafe {
        glEnable(GL_TEXTURE_2D);
        glEnable(GL_BLEND);
        // A print darkens what is under it by its texture's alpha, as the lit snow around it goes
        // (see DARKEN)
        glBlendFunc(GL_ZERO, GL_ONE_MINUS_SRC_ALPHA);
        glDisable(GL_CULL_FACE);
        glEnable(GL_DEPTH_TEST);
        glDepthFunc(GL_LEQUAL);
        glDepthMask(0);
    }
    for p in prints.iter() {
        let model = match p.foot {
            Foot::Left => art.left.as_ref().or(art.right.as_ref()),
            Foot::Right => art.right.as_ref(),
        };
        let Some(model) = model else { continue };
        unsafe {
            glPushMatrix();
            glMultMatrixf(basis(p).as_ptr());
            glColor4f(0.0, 0.0, 0.0, p.alpha * DARKEN);
            for part in &model.parts {
                glBindTexture(GL_TEXTURE_2D, part.texture);
                glBegin(GL_TRIANGLES);
                for (v, uv) in part.verts.iter().zip(&part.uvs) {
                    glTexCoord2f(uv[0], uv[1]);
                    glVertex3f(v[0], v[1], v[2]);
                }
                glEnd();
            }
            glPopMatrix();
        }
    }
    unsafe {
        glDepthMask(1);
        glDisable(GL_BLEND);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
}

/// The matrix laying a print: up along the floor's normal, forward along the way walked, at its spot
fn basis(p: &Print) -> [f32; 16] {
    let up = p.normal;
    let (s, c) = p.yaw.to_radians().sin_cos();
    // The way walked, flattened onto the floor
    let want: [f32; 3] = [s, 0.0, c];
    let d = up[0] * want[0] + up[1] * want[1] + up[2] * want[2];
    let mut fwd: [f32; 3] = [want[0] - up[0] * d, want[1] - up[1] * d, want[2] - up[2] * d];
    let len = (fwd[0] * fwd[0] + fwd[1] * fwd[1] + fwd[2] * fwd[2]).sqrt().max(1e-6);
    fwd = [fwd[0] / len, fwd[1] / len, fwd[2] / len];
    // right = up x fwd, so that a flat print turned yaw 0 has x as its right (as a character's model has)
    let right = [up[1] * fwd[2] - up[2] * fwd[1], up[2] * fwd[0] - up[0] * fwd[2], up[0] * fwd[1] - up[1] * fwd[0]];
    [right[0], right[1], right[2], 0.0, up[0], up[1], up[2], 0.0, fwd[0], fwd[1], fwd[2], 0.0, p.at[0], p.at[1], p.at[2], 1.0]
}
