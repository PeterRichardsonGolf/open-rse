//! Drawing the light of blasts, bullet holes, debris, glass, casings, muzzle flashes and the
//! debug outlines.

use rogue_reborn::doorlight::{self, DoorLight};
use rogue_reborn::halo::{self, Halo};
use std::collections::HashMap;
use rogue_reborn::{blastlight, casings, glass, impact, map, sim};
use rogue_reborn::util::unit3;
use crate::camera::{Camera, listener_of};
use crate::opengl::*;
use crate::render::assets::Assets;
use crate::render::characters::{CasingSpot, FLIGHT_LIGHT_MIN, FrameOutput, room_light};
use crate::render::draw::{FlashDraw, draw_flash, draw_glass, draw_pieces, draw_model_solid};
use crate::textures::ensure_texture;
use crate::render::world::WorldDrawn;
use crate::scene::Scene;
use crate::session::Session;
use crate::state::Toggles;

pub const MOST_CASINGS_A_FRAME: u32 = 4;

// A blast's embers: how wide they are, and the width of a pixel for each unit of distance
// (a 60 degree view about a thousand pixels high)
const EMBER_SIZE: f32 = 2.0;
const ONE_PIXEL_PER_UNIT: f32 = 0.0012;
/// The breaching charge's blast model where the charge went off, facing the way it faces,
/// stretched along that way and fading as `impact::breach_model_look` says; the model's z is
/// turned that way
fn draw_breach_model(model: &FlashDraw, puff: &impact::Puff) {
    let (stretch, opacity) = impact::breach_model_look(puff.age);
    let out = puff.axis.map_or([0.0, 0.0, 1.0], unit3);
    let up0 = if out[1].abs() > 0.95 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] };
    let across = unit3([up0[1] * out[2] - up0[2] * out[1], up0[2] * out[0] - up0[0] * out[2], up0[0] * out[1] - up0[1] * out[0]]);
    let up = [out[1] * across[2] - out[2] * across[1], out[2] * across[0] - out[0] * across[2], out[0] * across[1] - out[1] * across[0]];
    // The model's x, y and z are the charge's across, up and out; z is stretched
    let p = puff.pos;
    let m = [
        across[0], across[1], across[2], 0.0,
        up[0], up[1], up[2], 0.0,
        out[0] * stretch, out[1] * stretch, out[2] * stretch, 0.0,
        p[0], p[1], p[2], 1.0,
    ];
    unsafe {
        glPushMatrix();
        glMultMatrixf(m.as_ptr());
        glDisable(GL_CULL_FACE);
        glEnable(GL_TEXTURE_2D);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glColor4f(1.0, 1.0, 1.0, opacity);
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

/// The light of a blast, over what it reaches
pub fn draw_blast_lights(lights: &mut Vec<blastlight::BlastLight>, assets: &Assets, textured: bool, step_dt: f32) {
    for l in lights.iter_mut() {
        l.update(step_dt);
    }
    lights.retain(|l| !l.done());
    if let (true, Some(id)) = (textured && !lights.is_empty(), assets.light_tex) {
        unsafe {
            set_clip_planes(&[]);
            glEnable(GL_TEXTURE_2D);
            glBindTexture(GL_TEXTURE_2D, id);
            glEnable(GL_BLEND);
            glBlendFunc(GL_ONE, GL_ONE); // It adds to what is there
            glDisable(GL_CULL_FACE);
            glEnable(GL_POLYGON_OFFSET_FILL); // The light lies on the surface it lights
            glPolygonOffset(-1.0, -1.0);
            glDepthFunc(GL_LEQUAL);
            glDepthMask(0);
            glBegin(GL_TRIANGLES);
            for l in lights.iter() {
                let (k, c) = (l.intensity(), l.color());
                for lit in &l.lit {
                    for ((corner, uv), strength) in lit.corners.iter().zip(&lit.uv).zip(&lit.strength) {
                        let s = k * strength;
                        glColor3f(c[0] * s, c[1] * s, c[2] * s);
                        glTexCoord2f(uv[0], uv[1]);
                        glVertex3f(corner[0], corner[1], corner[2]);
                    }
                }
            }
            glEnd();
            glDepthFunc(GL_LESS);
            glDepthMask(1);
            glDisable(GL_POLYGON_OFFSET_FILL);
            glDisable(GL_BLEND);
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }
}

/// The doorways a flashbang has lit (`doorlight`): a flat sheet with no picture over each, seen from the room
/// beyond and drawn with it. `shows` says whether a room is drawn, and sets its fog.
pub fn draw_door_lights(lights: &mut Vec<DoorLight>, eye: [f32; 3], step_dt: f32, shows: &dyn Fn(u32) -> bool) {
    if !lights.is_empty() {
        unsafe {
            set_clip_planes(&[]);
            glDisable(GL_TEXTURE_2D);
            glDisable(GL_BLEND);
            glDisable(GL_CULL_FACE);
            glColor3f(doorlight::COLOR[0], doorlight::COLOR[1], doorlight::COLOR[2]);
            for l in lights.iter().filter(|l| l.seen_from(eye) && shows(l.room)) {
                glBegin(GL_QUADS);
                for c in &l.corners {
                    glVertex3f(c[0], c[1], c[2]);
                }
                glEnd();
            }
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }
    // Aged after it is drawn, so it is seen once whatever the frame's length
    lights.retain_mut(|l| l.update(step_dt));
}

/// What the glows are looked at from
pub struct HaloView<'a> {
    pub level: &'a dyn rogue_reborn::level::Level,
    pub sim: &'a sim::Sim,
    pub drawn: &'a WorldDrawn,
    /// DETAIL LEVEL: 0 low, 1 medium, 2 high
    pub detail: usize,
    /// The man whose eyes the view is, who hides no glow from it
    pub own: Option<usize>,
}

/// The glows at the lamps (`halo`): squares turned to the eye with the flare picture, each drawn with its
/// room. `shows` says whether a room is drawn, and sets its fog.
pub fn draw_halos(halos: &mut Option<Vec<Halo>>, assets: &Assets, view: HaloView, shows: &dyn Fn(u32) -> bool) {
    let HaloView { level, sim, drawn, detail, own } = view;
    let (Some(tex), Some(m), true) = (assets.halo_tex, drawn.view_to_map, detail > 0) else { return };
    let halos = halos.get_or_insert_with(|| level.halos());
    if halos.is_empty() {
        return;
    }
    let axis = |k: usize| [m[k * 4], m[k * 4 + 1], m[k * 4 + 2]];
    let (right, up, back, eye) = (axis(0), axis(1), axis(2), axis(3));
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    unsafe {
        let mut projection = [0f32; 16];
        glGetFloatv(GL_PROJECTION_MATRIX, projection.as_mut_ptr());
        // How wide and how high the view is for each unit ahead
        let (wide, high) = (1.0 / projection[0], 1.0 / projection[5]);
        set_clip_planes(&[]);
        glEnable(GL_TEXTURE_2D);
        glBindTexture(GL_TEXTURE_2D, tex);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glDisable(GL_CULL_FACE);
        glDepthMask(0);
        if detail > 1 {
            glDisable(GL_DEPTH_TEST);
        }
        for halo in halos.iter() {
            // One out of the picture needs no ray
            let to = [halo.pos[0] - eye[0], halo.pos[1] - eye[1], halo.pos[2] - eye[2]];
            let ahead = -dot(to, back);
            if ahead <= 0.0 || dot(to, right).abs() > ahead * wide + halo.size || dot(to, up).abs() > ahead * high + halo.size {
                continue;
            }
            if !drawn.visible_rooms.is_empty() && !drawn.visible_rooms.contains(&halo.room) {
                continue;
            }
            let man = |way, distance| sim.man_before(eye, way, distance, own);
            let Some(half) = halo::shows(halo, detail, eye, &drawn.eye_rooms, &sim.visibility, &sim.world, &man) else { continue };
            shows(halo.room);
            let [r, g, b, a] = halo.color;
            glColor4f(r, g, b, a);
            glBegin(GL_QUADS);
            for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                let (x, y) = ((2.0 * u - 1.0) * half, (1.0 - 2.0 * v) * half);
                glTexCoord2f(u, v);
                glVertex3f(halo.pos[0] + right[0] * x + up[0] * y, halo.pos[1] + right[1] * x + up[1] * y, halo.pos[2] + right[2] * x + up[2] * y);
            }
            glEnd();
        }
        if detail > 1 {
            glEnable(GL_DEPTH_TEST);
        }
        glDepthMask(1);
        glDisable(GL_BLEND);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
}

/// The bullet holes (and wound stains) for which `drawn` says yes of the door they are on (None for
/// the level)
fn draw_holes(scene: &Scene, assets: &Assets, blood: bool, drawn: impl Fn(Option<usize>) -> bool) {
    crate::render::dark::pass("draw_holes");
    unsafe {
        if !scene.decals.is_empty() {
            glEnable(GL_TEXTURE_2D);
            glEnable(GL_BLEND);
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            glEnable(GL_POLYGON_OFFSET_FILL); // Keeps the hole from flickering against the wall
            glPolygonOffset(-2.0, -2.0);
            glDepthMask(0);
            glColor4f(1.0, 1.0, 1.0, 1.0);
            for d in scene.decals.iter().filter(|d| drawn(d.door())) {
                // The stain of a wound is blood: no blood, no stain
                if d.surface == impact::Surface::Wound && !blood {
                    continue;
                }
                let Some(&id) = assets.hole_tex.get(&(d.surface, d.variant)) else { continue };
                glBindTexture(GL_TEXTURE_2D, id);
                glBegin(GL_QUADS);
                // The top row of the picture is its top edge; a scorch mark only where its surface is
                d.each_piece(|corners, uvs| {
                    for (c, uv) in corners.iter().zip(uvs) {
                        glTexCoord2f(uv[0], uv[1]);
                        glVertex3f(c[0], c[1], c[2]);
                    }
                });
                glEnd();
            }
            glDepthMask(1);
            glDisable(GL_POLYGON_OFFSET_FILL);
            glDisable(GL_BLEND);
        }
    }
}

/// The frame's step of the smoke grenades' clouds: each grenade's canister, in the air or lying, as the sim has it
/// (drawing only: the cloud hides nothing from anyone but what is drawn behind it), flown on here once the sim lets it go
pub fn step_smoke(scene: &mut Scene, sim: &sim::Sim, level: &dyn rogue_reborn::level::Level, dt: f32) {
    let canister = |grenade: &rogue_reborn::grenade::Grenade, flying: &sim::Flying| impact::Canister { id: flying.id, pos: grenade.pos, vel: grenade.vel, rolling: flying.rolling, age: flying.age };
    let thrown = sim.thrown.iter().filter(|t| t.flying.id != 0 && t.def.as_ref().is_some_and(|d| d.is_smoke())).map(|t| canister(&t.grenade, &t.flying));
    // With `smoke_cloud` the sim flies it on itself, for what its cloud hides: the drawn one goes with that
    let seen: Vec<impact::Canister> = thrown.chain(sim.canisters.iter().map(|c| canister(&c.grenade, &c.flying))).collect();
    let mut fly = |g: &mut rogue_reborn::grenade::Grenade, rolling: &mut bool, dt: f32| {
        let mut flight = rogue_reborn::grenade::Flight { rolling, gives: &|_, _| false, stops: false, touched: false, men: &|_, _, _| None, rng: None, turn: None };
        g.fly_original(dt, &sim.world, false, &mut flight);
    };
    let drift_rooms = &scene.drift_rooms;
    let drift = |at: [f32; 3]| {
        let room = level.rooms().locate(at, None).and_then(|i| level.rooms().rooms[i].section_name.parse::<u32>().ok());
        if room.is_some_and(|r| drift_rooms.contains(&r)) { impact::ROOM_DRIFT } else { [0.0; 3] }
    };
    scene.effects.smoke_step(dt, &seen, &mut fly, &drift);
}

/// The holes in the doors seen through (`late`, by door), drawn after their leaves
pub fn draw_door_holes(scene: &Scene, assets: &Assets, textured: bool, late: &[bool], blood: bool) {
    if textured {
        draw_holes(scene, assets, blood, |door| door.is_some_and(|i| late.get(i).copied().unwrap_or(false)));
    }
}

/// Bullet holes on the walls, but for those in the doors seen through (`late`, by door: drawn
/// after their leaves, `draw_door_holes`), then the debris thrown from them, but for what stands in
/// front of a leaf seen through (`front`: drawn after the leaves, `draw_front_effects`)
pub fn draw_marks(scene: &mut Scene, assets: &Assets, textured: bool, camera: &Camera, step_dt: f32, game_time: f32, blood: bool, late: &[bool], front: &dyn Fn([f32; 3]) -> bool) {
    scene.effects.update(step_dt);
    if textured {
        draw_holes(scene, assets, blood, |door| !door.is_some_and(|i| late.get(i).copied().unwrap_or(false)));
    }
    draw_pools(scene, assets, textured, game_time, blood);
    draw_effects(scene, assets, camera, blood, &|p| !front(p));
    draw_sprays(scene, assets, camera, &|p| !front(p));
}

/// The debris, dust, smoke and sparks that stand in front of a leaf seen through (`front`), over it
pub fn draw_front_effects(scene: &Scene, assets: &Assets, camera: &Camera, blood: bool, front: &dyn Fn([f32; 3]) -> bool) {
    draw_effects(scene, assets, camera, blood, front);
    draw_sprays(scene, assets, camera, front);
}

/// Up the screen, in the world
fn screen_up(camera: &Camera) -> [f32; 3] {
    let listener = listener_of(camera);
    let (r, f) = (listener.right, listener.forward);
    let up = [r[1] * f[2] - r[2] * f[1], r[2] * f[0] - r[0] * f[2], r[0] * f[1] - r[1] * f[0]];
    if up[1] < 0.0 { up.map(|v| -v) } else { up }
}

/// The sparks and smoke of broken objects: squares upright on the screen, their pictures blended where the game's
/// texture properties say so
fn draw_sprays(scene: &Scene, assets: &Assets, camera: &Camera, keep: &dyn Fn([f32; 3]) -> bool) {
    crate::render::dark::pass("draw_sprays");
    let squares = scene.sprays.squares(listener_of(camera).pos);
    if squares.is_empty() {
        return;
    }
    let (r, up) = (listener_of(camera).right, screen_up(camera));
    unsafe {
        glEnable(GL_TEXTURE_2D);
        glDepthMask(0);
        for s in squares.iter().filter(|s| keep(s.at)) {
            let Some((id, blended)) = assets.spray_tex[usize::from(s.smoke)] else { continue };
            if blended {
                glEnable(GL_BLEND);
                glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            } else {
                glDisable(GL_BLEND);
            }
            glBindTexture(GL_TEXTURE_2D, id);
            let [red, green, blue, alpha] = s.colour;
            glColor4f(red, green, blue, alpha);
            glBegin(GL_QUADS);
            for (dx, dy, u, v) in [(-1.0, -1.0, 0.0, 1.0), (1.0, -1.0, 1.0, 1.0), (1.0, 1.0, 1.0, 0.0), (-1.0, 1.0, 0.0, 0.0)] {
                glTexCoord2f(u, v);
                let p: [f32; 3] = std::array::from_fn(|k| s.at[k] + (r[k] * dx + up[k] * dy) * s.half);
                glVertex3f(p[0], p[1], p[2]);
            }
            glEnd();
        }
        glColor4f(1.0, 1.0, 1.0, 1.0);
        glDisable(GL_BLEND);
        glDepthMask(1);
    }
}

/// How bright a pool of blood is drawn: its polygons' grey, as the original sets it
const POOL_SHADE: f32 = 0.5;

fn draw_pools(scene: &Scene, assets: &Assets, textured: bool, game_time: f32, blood: bool) {
    crate::render::dark::pass("draw_pools");
    unsafe {
        // The pools of blood lie on the floor under the corpses, under the holes' blend
        if let (true, Some(tex), false) = (textured, assets.pool_tex, scene.pools.shown(blood).is_empty() && scene.player_pools.shown(blood).is_empty()) {
            glEnable(GL_TEXTURE_2D);
            glEnable(GL_BLEND);
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            glEnable(GL_POLYGON_OFFSET_FILL);
            glPolygonOffset(-2.0, -2.0);
            glDepthMask(0);
            // The original gives a pool's polygons the colour (0.5, 0.5, 0.5, 1), so the picture is
            // drawn at half its brightness
            glColor4f(POOL_SHADE, POOL_SHADE, POOL_SHADE, 1.0);
            glBindTexture(GL_TEXTURE_2D, tex);
            for pool in scene.pools.shown(blood).iter().chain(scene.player_pools.shown(blood)) {
                if pool.half_side(game_time) <= 0.0 {
                    continue;
                }
                for piece in &pool.pieces {
                    glBegin(GL_TRIANGLE_FAN);
                    for c in piece {
                        let uv = pool.uv(*c, game_time);
                        glTexCoord2f(uv[0], uv[1]);
                        glVertex3f(c[0], c[1] + 0.4, c[2]);
                    }
                    glEnd();
                }
            }
            glDepthMask(1);
            glDisable(GL_POLYGON_OFFSET_FILL);
            glDisable(GL_BLEND);
        }
    }
}

/// The puffs and particles at the places `keep` says yes to
fn draw_effects(scene: &Scene, assets: &Assets, camera: &Camera, blood: bool, keep: &dyn Fn([f32; 3]) -> bool) {
    crate::render::dark::pass("draw_effects");
    unsafe {
        if !scene.effects.particles.is_empty() || !scene.effects.puffs.is_empty() || !scene.effects.hits.smoke.is_empty() {
            let right = listener_of(camera).right;
            let screen_up = screen_up(camera);
            glEnable(GL_BLEND);
            glDepthMask(0);
            // Soft clouds and the flash of a spark, as sprites facing the camera
            for puff in scene.effects.puffs.iter().chain(&scene.effects.hits.smoke).filter(|p| p.shown() && keep(p.pos)) {
                if puff.kind == impact::PuffKind::BreachModel {
                    if let Some(model) = assets.breach_draw.as_ref() {
                        crate::render::dark::pass("breach_model");
                        draw_breach_model(model, puff);
                        crate::render::dark::pass("draw_effects");
                    }
                    continue;
                }
                // Plain alpha, all of them, as the original blends these pictures: none adds light.
                // The original's own sprites keep their opacity (in `alpha`); our dust is faint.
                let strength = if puff.kind == impact::PuffKind::Dust { 0.55 } else { 1.0 };
                let Some(&id) = assets.puff_tex.get(&puff.kind) else { continue };
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, id);
                glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
                // A blast fades quickly at first, then lingers; the rest fade steadily
                let [r, g, b, fade] = puff.rgba();
                glColor4f(r, g, b, fade * strength);
                let h = puff.half_side();
                // Facing the camera, or lying in the surface for a shockwave ring
                let (r, u) = match puff.axis {
                    Some(n) => {
                        let across = if n[1].abs() > 0.95 { [1.0, 0.0, 0.0] } else { unit3([n[2], 0.0, -n[0]]) };
                        (across, [n[1] * across[2] - n[2] * across[1], n[2] * across[0] - n[0] * across[2], n[0] * across[1] - n[1] * across[0]])
                    }
                    // The original's squares lie along the screen's own axes, facing the eye looking up
                    // or down too
                    None => (right, if puff.rule.is_some() { screen_up } else { [0.0, 1.0, 0.0] }),
                };
                // Dust hugs the ground as a low bank and smoke sits on it as a ball, so
                // neither is cut off by the floor where the flat sprite meets it
                let (squash, lift) = match (puff.kind, puff.axis) {
                    (_, Some(_)) => (1.0, 0.0),
                    (impact::PuffKind::Dust, _) => (0.55, 0.55),
                    _ => (1.0, 0.0),
                };
                let p = [puff.pos[0], puff.pos[1] + lift * h, puff.pos[2]];
                glBegin(GL_QUADS);
                for (dx, dy, tu, tv) in [(-1.0, -1.0, 0.0, 1.0), (1.0, -1.0, 1.0, 1.0), (1.0, 1.0, 1.0, 0.0), (-1.0, 1.0, 0.0, 0.0)] {
                    glTexCoord2f(tu, tv);
                    let dy = dy * squash;
                    glVertex3f(p[0] + r[0] * dx * h + u[0] * dy * h, p[1] + r[1] * dx * h + u[1] * dy * h, p[2] + r[2] * dx * h + u[2] * dy * h);
                }
                glEnd();
            }
            // Splinters, then sparks that glow over everything, then chips
            glDisable(GL_TEXTURE_2D);
            for sparks in [false, true] {
                glBlendFunc(GL_SRC_ALPHA, if sparks { GL_ONE } else { GL_ONE_MINUS_SRC_ALPHA });
                glLineWidth(if sparks { 1.5 } else { 2.0 });
                glBegin(GL_LINES);
                for pt in scene.effects.particles.iter().filter(|p| keep(p.pos) && matches!(p.kind, impact::Kind::Spark | impact::Kind::Flare) == sparks && p.kind != impact::Kind::Chip && p.kind != impact::Kind::Ember && p.kind != impact::Kind::Droplet) {
                    let (a, b) = (pt.tail(), pt.pos);
                    // The line a fragment crossed since the last frame fades behind it
                    let tail = if pt.kind == impact::Kind::Flare { 0.12 } else { 1.0 };
                    glColor4f(pt.color[0], pt.color[1], pt.color[2], pt.alpha() * tail);
                    glVertex3f(a[0], a[1], a[2]);
                    glColor4f(pt.color[0], pt.color[1], pt.color[2], pt.alpha());
                    glVertex3f(b[0], b[1], b[2]);
                }
                glEnd();
                if sparks {
                    glPointSize(3.0);
                    glBegin(GL_POINTS);
                    for pt in scene.effects.particles.iter().filter(|p| p.kind == impact::Kind::Flare && keep(p.pos)) {
                        glColor4f(pt.color[0], pt.color[1], pt.color[2], pt.alpha());
                        glVertex3f(pt.pos[0], pt.pos[1], pt.pos[2]);
                    }
                    glEnd();
                    // Embers are small things in the world, not a number of pixels: a couple
                    // of units across, but never less than a pixel or so
                    let eye = listener_of(camera).pos; // in the map's space, like the embers
                    glBegin(GL_QUADS);
                    for pt in scene.effects.particles.iter().filter(|p| p.kind == impact::Kind::Ember && keep(p.pos)) {
                        let away = ((pt.pos[0] - eye[0]).powi(2) + (pt.pos[1] - eye[1]).powi(2) + (pt.pos[2] - eye[2]).powi(2)).sqrt();
                        let h = EMBER_SIZE.max(away * ONE_PIXEL_PER_UNIT) / 2.0;
                        glColor4f(pt.color[0], pt.color[1], pt.color[2], pt.alpha());
                        for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                            glVertex3f(pt.pos[0] + right[0] * dx * h, pt.pos[1] + dy * h, pt.pos[2] + right[2] * dx * h);
                        }
                    }
                    glEnd();
                }
            }
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            glPointSize(2.5);
            glBegin(GL_POINTS);
            for pt in scene.effects.particles.iter().filter(|p| p.kind == impact::Kind::Chip && keep(p.pos)) {
                glColor4f(pt.color[0], pt.color[1], pt.color[2], pt.alpha());
                glVertex3f(pt.pos[0], pt.pos[1], pt.pos[2]);
            }
            glEnd();
            // Drops of blood, with the game's picture in the original's dark red, each its own size
            if let (true, Some(tex)) = (blood, assets.droplet_tex) {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, tex);
                glBegin(GL_QUADS);
                for pt in scene.effects.particles.iter().filter(|p| p.kind == impact::Kind::Droplet && keep(p.pos)) {
                    let h = pt.len / 2.0;
                    glColor4f(pt.color[0], pt.color[1], pt.color[2], pt.alpha());
                    for (dx, dy, tu, tv) in [(-1.0, -1.0, 0.0, 1.0), (1.0, -1.0, 1.0, 1.0), (1.0, 1.0, 1.0, 0.0), (-1.0, 1.0, 0.0, 0.0)] {
                        glTexCoord2f(tu, tv);
                        let p: [f32; 3] = std::array::from_fn(|k| pt.pos[k] + (right[k] * dx + screen_up[k] * dy) * h);
                        glVertex3f(p[0], p[1], p[2]);
                    }
                }
                glEnd();
                glDisable(GL_TEXTURE_2D);
            }
            glLineWidth(1.0);
            glDepthMask(1);
            glDisable(GL_BLEND);
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }
}

/// The grains and chips of bullets' hits: squares of the struck face's texture, else of the flare's picture
pub fn draw_hit_bits(scene: &Scene, assets: &Assets, level: &dyn rogue_reborn::level::Level, map_num: &str, textures: &mut HashMap<String, Option<u32>>, textured: bool, camera: &Camera) {
    let bits = scene.effects.hits.bits();
    if bits.is_empty() || !textured {
        return;
    }
    let (right, up) = (listener_of(camera).right, screen_up(camera));
    let materials = level.drawn().materials;
    // Each face texture looked for once a frame: by its name, the level's material
    let mut found: HashMap<&str, Option<u32>> = HashMap::new();
    unsafe {
        glEnable(GL_TEXTURE_2D);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glDepthMask(0);
        for bit in &bits {
            let id = match bit.face {
                Some(name) => *found.entry(name).or_insert_with(|| {
                    let material = materials.materials.iter().position(|m| m.filename == name)?;
                    ensure_texture(&materials, material, map_num, textures)
                }),
                None => assets.spray_tex[0].map(|t| t.0),
            };
            // With no picture it is not drawn
            let Some(id) = id else { continue };
            let (r, u) = match bit.turn {
                Some((axis, angle)) => chip_sides(axis, angle),
                None => (right, up),
            };
            glBindTexture(GL_TEXTURE_2D, id);
            let [red, green, blue, alpha] = bit.colour;
            glColor4f(red, green, blue, alpha);
            glBegin(GL_QUADS);
            for (dx, dy, tu, tv) in [(-1.0, -1.0, 0.0, 1.0), (1.0, -1.0, 1.0, 1.0), (1.0, 1.0, 1.0, 0.0), (-1.0, 1.0, 0.0, 0.0)] {
                glTexCoord2f(tu, tv);
                let p: [f32; 3] = std::array::from_fn(|k| bit.at[k] + (r[k] * dx + u[k] * dy) * bit.half);
                glVertex3f(p[0], p[1], p[2]);
            }
            glEnd();
        }
        glColor4f(1.0, 1.0, 1.0, 1.0);
        glDepthMask(1);
        glDisable(GL_BLEND);
    }
}

/// The two sides of a flat chip turned by `angle` about `axis`: two directions across the axis
fn chip_sides(axis: [f32; 3], angle: f32) -> ([f32; 3], [f32; 3]) {
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let across = unit3(cross(axis, if axis[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }));
    let other = cross(axis, across);
    let (sin, cos) = angle.sin_cos();
    // One side turns about the axis, the other stays along it
    (std::array::from_fn(|k| across[k] * cos + other[k] * sin), unit3(axis))
}

// What drawing the glass reads
pub struct GlassPass<'a> {
    pub sim: &'a sim::Sim,
    pub level: &'a dyn rogue_reborn::level::Level,
    pub session: &'a Session,
    pub drawn: &'a WorldDrawn,
    pub textured: bool,
    pub step_dt: f32,
}

/// Glass: intact panes (a cracked one as its pieces), then the pieces of broken ones falling away
pub fn draw_panes(pass: GlassPass, fractures: &mut Vec<glass::Fracture>, cracks: &glass::Cracks, textures: &mut HashMap<String, Option<u32>>) {
    let GlassPass { sim, level, session, drawn, textured, step_dt } = pass;
    // Where a piece's way first meets something solid
    let hit = |from: [f32; 3], to: [f32; 3]| {
        let way = [0, 1, 2].map(|k| to[k] - from[k]);
        let far = way.iter().map(|x| x * x).sum::<f32>().sqrt();
        if far <= 0.0 {
            return None;
        }
        let dir = way.map(|x| x / far);
        let h = sim.world.bullet_hit(from, dir, far)?;
        Some(([0, 1, 2].map(|k| from[k] + dir[k] * h.dist), h.normal))
    };
    for f in fractures.iter_mut() {
        f.update(step_dt, &hit);
    }
    fractures.retain(|f| !f.done());
    // A pane shows only with its room. Some maps glaze a window on the inside alone and
    // give the outside a solid one: from outside, the room and its glass are not drawn.
    let pane_shows = |pane: &glass::Pane| drawn.plan_empty
        || map::object_room(&pane.name).is_none_or(|n| drawn.visible_rooms.contains(&n));
    for (i, (pane, _)) in sim.panes.iter().zip(&sim.broken_at).enumerate().filter(|(_, (p, b))| b.is_none() && pane_shows(p)) {
        // A door's glass (an attachment of its record) moves with its leaf
        let faces = sim.pane_faces(i);
        match cracks.get(i) {
            Some(cut) => draw_pieces(&level.drawn().materials, pane.material, &session.map_num, textures, textured, pane.opacity, cut.pieces(&faces).iter().map(|p| (p.p, p.uv, p.grey))),
            None => draw_glass(&level.drawn().materials, pane.material, &session.map_num, textures, textured, pane.opacity, faces.iter().map(|t| (t.p, t.uv))),
        }
    }
    for f in fractures.iter() {
        draw_pieces(&level.drawn().materials, f.material, &session.map_num, textures, textured, f.opacity, f.shards.iter().map(|s| (s.corners(), s.uv, s.grey)));
    }
}

// What the casings' ejecting, falling and drawing read
pub struct CasingPass<'a> {
    pub sim: &'a sim::Sim,
    pub assets: &'a Assets,
    pub level: &'a dyn rogue_reborn::level::Level,
    pub session: &'a Session,
    pub toggles: &'a Toggles,
    pub drawn: &'a WorldDrawn,
    pub camera: &'a Camera,
    pub view_to_map: Option<casings::Mat4>,
    pub me: usize,
    pub game_time: f32,
    pub step_dt: f32,
    // The lobby is up over the game
    pub gate_showing: bool,
}

/// The puffs at the muzzle of a shotgun drawn by `gun`, one for each of its `shots` of this frame
#[allow(clippy::too_many_arguments)]
pub fn smoke_muzzle(scene: &mut Scene, gun: &casings::Mat4, to_map: &casings::Mat4, muzzle: [f32; 3], widen: f32, owner: usize, game_time: f32, shots: u32) {
    let (at, dir) = casings::muzzle(gun, to_map, muzzle, widen);
    let seed = (owner as u64) << 32 | u64::from(game_time.to_bits());
    for shot in 0..shots {
        scene.effects.puffs.push(impact::muzzle_puff(at, dir, seed ^ u64::from(shot) << 48));
    }
}

/// Ejects the casings of the guns drawn this frame, lets them fall, and draws them
pub fn draw_casings(pass: CasingPass, scene: &mut Scene, out: &mut FrameOutput) {
    let CasingPass { sim, assets, level, session, toggles, drawn, camera, view_to_map, me, game_time, step_dt, gate_showing } = pass;
    if gate_showing {
        return;
    }
    let spots = std::mem::take(&mut out.casing_spots);
    for (owner, gun, muzzle) in std::mem::take(&mut out.smoke_spots) {
        if let Some(to_map) = view_to_map {
            if let Some(shots) = scene.muzzle_smoke.remove(&owner) {
                smoke_muzzle(scene, &gun, &to_map, muzzle, 1.0, owner, game_time, shots);
            }
        }
    }
    // With no first-person pass after this one, what was not drawn does not smoke
    #[cfg(not(feature = "viewmodel"))]
    scene.muzzle_smoke.clear();
    if let Some(to_map) = &view_to_map {
        for CasingSpot { owner, ejector, gun, hand, muzzle } in spots {
            let rounds = scene.casing_pending.get(&owner).copied().unwrap_or(0);
            let (gun_point, aim) = casings::muzzle(&gun, to_map, muzzle, 1.0);
            let hand = casings::mul_mat(to_map, &hand);
            for _ in 0..rounds.min(MOST_CASINGS_A_FRAME) {
                scene.casings.eject(&gun, to_map, &ejector, owner, 1.0);
                scene.casings.throw(owner, &hand, ejector.size(), aim, gun_point, &sim.world);
            }
        }
    }
    scene.casings.update(step_dt, &sim.world);
    // A cigarette or flask thrown away
    for t in sim.thrown_props.iter().filter(|t| toggles.textured && drawn.shows(sim, level, t.pos)) {
        if let Some(model) = assets.prop_draw(t.prop) {
            let at = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, t.pos[0], t.pos[1], t.pos[2], 1.0];
            let light = session.lighting.as_ref().filter(|_| !toggles.night).map_or([1.0; 3], |l| room_light(l, level, &sim.visibility, t.pos, t.pos).tint).map(|v| v.max(FLIGHT_LIGHT_MIN));
            draw_model_solid(model, &at, light);
            unsafe { glColor4f(1.0, 1.0, 1.0, 1.0) };
        }
    }
    // Which of the two is seen is the `casings` setting; either is the game's own shell model: with
    // no model or no textures, nothing
    let Some((model, shape)) = assets.casing_draw.as_ref().filter(|_| toggles.textured) else { return };
    // In first person our own casings are only heard, not seen
    let own_hidden = toggles.first_person && !toggles.behind();
    let shown = |pos: [f32; 3], owner: usize| drawn.shows(sim, level, pos) && !(own_hidden && owner == me);
    // A casing is white, with no light on it, in a dark room and a bright one
    if toggles.casings {
        for c in scene.casings.iter().filter(|c| shown(c.pos, c.owner)) {
            draw_model_solid(model, &c.model_matrix(shape), [1.0; 3]);
        }
    } else {
        for s in scene.casings.shells().filter(|s| shown(s.pos, s.owner)) {
            draw_model_solid(model, &s.model_matrix(), [1.0; 3]);
        }
    }
    unsafe { glColor4f(1.0, 1.0, 1.0, 1.0) };
}

/// The muzzle flashes of the guns drawn this frame
/// The muzzle flashes `now` says yes to, which are then done with; the others wait for a later call
/// (those in front of a leaf seen through are drawn after it)
pub fn draw_flashes(assets: &Assets, textured: bool, out: &mut FrameOutput, now: &dyn Fn(&crate::render::draw::FlashSpot) -> bool) {
    let flash = assets.flash_draw.as_ref().filter(|_| textured);
    out.flash_spots.retain(|spot| {
        if !now(spot) {
            return true;
        }
        if let Some(flash) = flash {
            draw_flash(flash, spot);
        }
        false
    });
    unsafe { glColor4f(1.0, 1.0, 1.0, 1.0) };
}

// What the debug outlines read
pub struct OutlinePass<'a> {
    pub level: &'a dyn rogue_reborn::level::Level,
    pub sim: &'a sim::Sim,
    pub frame: Option<&'a rogue_reborn::net::client::Frame>,
    pub me: usize,
    pub draw_feet: [f32; 3],
    /// The squad's tactical maps, once built, and every team's record of what it sensed
    pub tactical: Option<&'a sim::tactical::TacticalState>,
    pub sightings: Vec<&'a sim::tactical::sightings::SightingStore>,
}

/// The portals, what bullets hit and the collision hints, and the tactical maps' debug views, as
/// lines, when asked for
pub fn draw_outlines(pass: OutlinePass, toggles: &Toggles) {
    let OutlinePass { level, sim, frame: view, me, draw_feet, tactical, sightings } = pass;
    if let Some(maps) = tactical {
        let feet = sim.players.get(me).map_or(draw_feet, |p| p.player.pos);
        let lines = crate::render::tactical::tactical_lines(sim, maps, &sightings, toggles, feet);
        if !lines.is_empty() {
            unsafe {
                use crate::render::tactical::{TRACE, on_top};
                glDisable(GL_TEXTURE_2D);
                // The floor's lines behind what stands in front, then the few over everything; the
                // wall traces thin, the rest a little wider
                for top in [false, true] {
                    if top {
                        glDisable(GL_DEPTH_TEST);
                    }
                    for (width, thin) in [(2.0, false), (1.0, true)] {
                        glLineWidth(width);
                        glBegin(GL_LINES);
                        for (a, b, c) in lines.iter().filter(|l| on_top(l.2) == top && (l.2 == TRACE) == thin) {
                            glColor3f(c[0], c[1], c[2]);
                            glVertex3f(a[0], a[1], a[2]);
                            glVertex3f(b[0], b[1], b[2]);
                        }
                        glEnd();
                    }
                }
                glEnable(GL_DEPTH_TEST);
                glLineWidth(1.0);
                glColor3f(1.0, 1.0, 1.0);
            }
        }
    }
    unsafe {
        // Render portals overlay when toggled
        if toggles.show_portals {
            glDisable(GL_TEXTURE_2D);
            glColor3f(0.0, 1.0, 0.0);
            for portal in level.portals() {
                if portal.coordinates.len() >= 2 {
                    glBegin(GL_LINE_LOOP);
                    for v in &portal.coordinates {
                        glVertex3f(v.x, v.y, v.z);
                    }
                    glEnd();
                }
            }
            glColor3f(1.0, 1.0, 1.0); // restore default for next pass
        }

        // What bullets hit of each player, as yellow outlines: the player's own only when
        // their body is seen, in third person or flying free. With the players' model, that
        // is the posed body, outlined where it is drawn; without, these cylinders.
        if toggles.show_hitboxes && sim.characters.as_ref().is_none_or(|c| c.rig.is_none()) {
            glDisable(GL_TEXTURE_2D);
            glColor3f(1.0, 0.85, 0.0);
            let others = view.map_or(&[][..], |v| &v.players[..]);
            let mut standing: Vec<(usize, [f32; 3])> = others.iter().filter(|s| s.slot != me && s.dead.is_none()).map(|s| (s.slot, s.feet)).collect();
            if sim.players[me].respawn_at.is_none() && (toggles.behind() || !toggles.first_person) {
                standing.push((me, draw_feet));
            }
            const SIDES: usize = 24;
            let ring = |c: [f32; 3], y: f32| {
                glBegin(GL_LINE_LOOP);
                for k in 0..SIDES {
                    let a = k as f32 / SIDES as f32 * std::f32::consts::TAU;
                    glVertex3f(c[0] + a.cos() * sim::HIT_RADIUS, y, c[2] + a.sin() * sim::HIT_RADIUS);
                }
                glEnd();
            };
            for (slot, feet) in standing {
                let p = &sim.players[slot];
                for part in sim.hit_parts(feet, p.player.crouched, sim.peek_lean(slot)) {
                    let b = part.bottom;
                    ring(b, b[1]);
                    ring(b, part.top);
                    glBegin(GL_LINES);
                    for k in 0..4 {
                        let a = k as f32 * std::f32::consts::FRAC_PI_2;
                        let (x, z) = (b[0] + a.cos() * sim::HIT_RADIUS, b[2] + a.sin() * sim::HIT_RADIUS);
                        glVertex3f(x, b[1], z);
                        glVertex3f(x, part.top, z);
                    }
                    glEnd();
                }
            }
            glColor3f(1.0, 1.0, 1.0);
        }

        // Brushes and some collision hints that augment level geometry
        if toggles.show_collisions {
            glDisable(GL_TEXTURE_2D);
            glColor3f(1.0, 0.0, 0.0);
            for object in level.drawn().objects {
                glPointSize(7.5);
                glBegin(GL_POINTS);
                for v in &object.collisions.vertices {
                    glVertex3f(v.x, v.y, v.z)
                }
                glEnd();
            }
            glColor3f(1.0, 1.0, 1.0); // restore default for next pass
        }
    }
}
