//! Drawing the level, characters, glass and weapons.

use rogue_reborn::lighting::Lighting;
use std::cell::RefCell;
use std::collections::HashMap;
use rogue_reborn::{map, crp, glass, visibility, wound};
use rogue_reborn::lighting::CharacterLight;
use crate::opengl::*;
use crate::textures::{ensure_texture, is_tga};

// The weapon model as flat triangle corner arrays, ready to draw
pub struct WeaponDraw {
    pub verts: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub texture: Option<u32>,
    pub muzzle: [f32; 3],
    /// Middle of the model's bounding box, and its longest side
    pub center: [f32; 3],
    #[cfg_attr(not(feature = "viewmodel"), allow(dead_code))]
    pub length: f32,
    /// Zero means no muzzle flash
    pub flash_scale: f32,
    /// The faces of the model's other materials, each with its own texture (a grenade's body, its top
    /// and its lever): `verts` and `texture` are the main material's alone then
    pub others: Vec<(Option<u32>, Vec<[f32; 3]>, Vec<[f32; 2]>)>,
    /// The colours the model's file gives the corners, for the main material and then for each of
    /// `others`: kept for a grenade, which shows them in the air
    pub colors: Vec<Vec<[f32; 3]>>,
}

/// `light` is the color the level's light gives the gun
pub fn draw_weapon(wd: &WeaponDraw, textured: bool, light: [f32; 3]) {
    draw_weapon_colored(wd, textured, &|_| light);
}

/// A model that takes no light (a grenade in the air): each corner in its file's colour, as `shade` shows it
pub fn draw_weapon_own(wd: &WeaponDraw, textured: bool, shade: &dyn Fn([f32; 3]) -> [f32; 3]) {
    draw_weapon_colored(wd, textured, &|own| shade(own));
}

/// How a corner of a model that takes no light shows its file's colour: through the level's gamma table, and white
/// (the texture alone) in night vision
pub fn file_shade(lighting: Option<&Lighting>, night: bool) -> impl Fn([f32; 3]) -> [f32; 3] + '_ {
    move |own| if night { [1.0; 3] } else { lighting.map_or(own, |l| l.through_table(own)) }
}

fn draw_weapon_colored(wd: &WeaponDraw, textured: bool, shade: &dyn Fn([f32; 3]) -> [f32; 3]) {
    let parts = std::iter::once((wd.texture, &wd.verts, &wd.uvs)).chain(wd.others.iter().map(|(t, v, u)| (*t, v, u)));
    unsafe {
        for (n, (texture, verts, uvs)) in parts.enumerate() {
            let shown = matches!((textured, texture), (true, Some(_)));
            if let (true, Some(tex)) = (textured, texture) {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, tex);
            } else {
                glDisable(GL_TEXTURE_2D);
                glColor4f(0.7, 0.7, 0.75, 1.0);
            }
            glBegin(GL_TRIANGLES);
            for (k, (v, uv)) in verts.iter().zip(uvs).enumerate() {
                if shown {
                    let c = shade(wd.colors.get(n).and_then(|c| c.get(k)).copied().unwrap_or([1.0; 3]));
                    glColor4f(c[0], c[1], c[2], 1.0);
                }
                glTexCoord2f(uv[0], uv[1]);
                glVertex3f(v[0], v[1], v[2]);
            }
            glEnd();
        }
    }
}

pub struct FlashDraw {
    pub parts: Vec<FlashPart>,
}

pub struct FlashPart {
    pub verts: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// The colour the model's file gives each corner
    pub colors: Vec<[f32; 3]>,
    pub texture: u32,
}

impl FlashPart {
    /// The colour the file gives corner `k`
    pub fn color(&self, k: usize) -> [f32; 3] {
        self.colors.get(k).copied().unwrap_or([1.0; 3])
    }
}

pub struct FlashSpot {
    pub matrix: [f32; 16],
    pub muzzle: [f32; 3],
    pub scale: f32,
}

impl FlashSpot {
    pub fn here(wd: &WeaponDraw, roll: f32) -> Self {
        let mut matrix = [0.0f32; 16];
        unsafe { glGetFloatv(GL_MODELVIEW_MATRIX, matrix.as_mut_ptr()); }
        Self { matrix, muzzle: wd.muzzle, scale: wd.flash_scale * (0.8 + 0.4 * roll) }
    }
}

pub fn draw_flash(flash: &FlashDraw, spot: &FlashSpot) {
    if spot.scale <= 0.0 {
        return;
    }
    unsafe {
        glPushMatrix();
        glLoadIdentity();
        glMultMatrixf(spot.matrix.as_ptr());
        draw_flash_here(flash, spot);
        glPopMatrix();
    }
}

// Needs the weapon's model-view matrix to be current
pub fn draw_flash_here(flash: &FlashDraw, spot: &FlashSpot) {
    draw_model_here(flash, spot, &|_| [1.0; 3]);
}

/// A model at `spot` of the current space, scaled as it says, blended by its textures' alpha and
/// writing no depth. `shade` gives each corner's colour from its file's
pub fn draw_model_here(flash: &FlashDraw, spot: &FlashSpot, shade: &dyn Fn([f32; 3]) -> [f32; 3]) {
    if spot.scale <= 0.0 {
        return;
    }
    unsafe {
        glPushMatrix();
        glTranslatef(spot.muzzle[0], spot.muzzle[1], spot.muzzle[2]);
        glScalef(spot.scale, spot.scale, spot.scale);
        glDisable(GL_CULL_FACE);
        glEnable(GL_TEXTURE_2D);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glDepthMask(0);
        for part in &flash.parts {
            glBindTexture(GL_TEXTURE_2D, part.texture);
            glBegin(GL_TRIANGLES);
            for (k, (v, uv)) in part.verts.iter().zip(&part.uvs).enumerate() {
                let c = shade(part.color(k));
                glColor4f(c[0], c[1], c[2], 1.0);
                glTexCoord2f(uv[0], uv[1]);
                glVertex3f(v[0], v[1], v[2]);
            }
            glEnd();
        }
        glDepthMask(1);
        glDisable(GL_BLEND);
        glPopMatrix();
    }
}

/// An effect model drawn solid, with `to_map` taking its space to the world's (the casings' model
/// matrix). Needs the world's model-view matrix to be current.
pub fn draw_model_solid(model: &FlashDraw, to_map: &[f32; 16], light: [f32; 3]) {
    unsafe {
        glPushMatrix();
        glMultMatrixf(to_map.as_ptr());
        glDisable(GL_CULL_FACE);
        glEnable(GL_TEXTURE_2D);
        glDisable(GL_BLEND);
        glColor3f(light[0], light[1], light[2]);
        for part in &model.parts {
            glBindTexture(GL_TEXTURE_2D, part.texture);
            glBegin(GL_TRIANGLES);
            for (v, uv) in part.verts.iter().zip(&part.uvs) {
                glTexCoord2f(uv[0], uv[1]);
                glVertex3f(v[0], v[1], v[2]);
            }
            glEnd();
        }
        // The casings drew untextured before; later passes expect that
        glDisable(GL_TEXTURE_2D);
        glPopMatrix();
    }
}

// The original shows each shot's flash for at least one frame.
// It stays visible until FLASH_SECONDS after the shot.
#[derive(Default)]
pub struct Flashes {
    // Per gun, the last shot time seen and whether its flash has been shown
    seen: HashMap<usize, (f32, bool)>,
}

const FLASH_SECONDS: f32 = 0.02;
// A shot older than this is not flashed when first seen
const NEW_SHOT_SECONDS: f32 = 0.25;

impl Flashes {
    pub fn shows(&mut self, gun: usize, shot: f32, now: f32) -> bool {
        let e = self.seen.entry(gun).or_insert((f32::NEG_INFINITY, true));
        if shot != e.0 {
            *e = (shot, now - shot > NEW_SHOT_SECONDS);
        }
        let show = !e.1 || now - shot <= FLASH_SECONDS;
        e.1 = true;
        show
    }

    /// Whether no gun's shot is remembered
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

// A character model's triangle corners laid out for glDrawArrays: one entry per corner, the
// parts one after another
#[derive(Default)]
pub struct CharacterArrays {
    // The vertex of `Crp::vertices` each corner uses
    corner_vertex: Box<[u32]>,
    // Texture coordinates, two per corner; they never change
    uvs: Box<[f32]>,
    // The first corner of each part
    first: Box<[i32]>,
    // Scratch space for the corners' positions, three per corner, refilled by each draw
    positions: RefCell<Vec<f32>>,
    // The same for the corners' colors, when the character is lit
    colors: RefCell<Vec<f32>>,
}

impl CharacterArrays {
    pub fn new(c: &crp::Crp) -> Self {
        let (mut corner_vertex, mut uvs, mut first) = (Vec::new(), Vec::new(), Vec::new());
        for part in &c.parts {
            first.push(corner_vertex.len() as i32);
            for (t, uv) in part.triangles.iter().zip(&part.corner_uvs) {
                for j in 0..3 {
                    corner_vertex.push(t[j]);
                    uvs.extend_from_slice(&uv[j]);
                }
            }
        }
        Self {
            corner_vertex: corner_vertex.into(),
            uvs: uvs.into(),
            first: first.into(),
            positions: RefCell::new(Vec::new()),
            colors: RefCell::new(Vec::new()),
        }
    }
}

// Draw one posed character: `verts` are its (possibly animated) vertex
// positions and `face` replaces the HRT placeholder face texture. `light` is the level's
// light on it, in the character's own space; with none it is drawn as it is.
pub fn draw_character(c: &crp::Crp, arrays: &CharacterArrays, verts: &[[f32; 3]], turns: &[[f32; 4]], part_textures: &[Option<u32>], face: Option<u32>, textured: bool, glow: [f32; 3], light: Option<&CharacterLight>) {
    // The posed position of every corner, gathered once for all the parts
    let mut positions = arrays.positions.borrow_mut();
    positions.clear();
    positions.extend(arrays.corner_vertex.iter().flat_map(|&i| verts[i as usize]));
    let mut colors = arrays.colors.borrow_mut();
    let lit = textured && light.is_some();
    crate::render::dark::lit(lit);
    if let (true, Some(light)) = (lit, light) {
        light.corner_colors(c, verts, turns, &mut colors);
    }
    unsafe {
    glEnableClientState(GL_VERTEX_ARRAY);
    glEnableClientState(GL_TEXTURE_COORD_ARRAY);
    glVertexPointer(3, GL_FLOAT, 0, positions.as_ptr().cast());
    glTexCoordPointer(2, GL_FLOAT, 0, arrays.uvs.as_ptr().cast());
    // Opaque parts first, then the see-through ones (.tga materials) blended over them
    for alpha_pass in [false, true] {
    for (pi, part) in c.parts.iter().enumerate() {
        // See-through surfaces, like a visor or goggles: those the material header blends
        let has_alpha = part.blend || is_tga(&part.material);
        if has_alpha != alpha_pass { continue; }
        // The face patch shows the team member's own face (or, blinking, its eyes shut)
        let is_face = face.is_some() && rogue_reborn::actor::face_slot(&part.material).is_some();
        let tex = if is_face { face } else { None }
            .or(part_textures.get(pi).copied().flatten());
        if has_alpha && textured { glEnable(GL_BLEND); glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA); }
        // Solid mode shows the texture; wireframe shows flat color lines
        if let (true, Some(id)) = (textured, tex) {
            glEnable(GL_TEXTURE_2D);
            glBindTexture(GL_TEXTURE_2D, id);
            glColor4f(1.0, 1.0, 1.0, 1.0);
            if lit {
                glEnableClientState(GL_COLOR_ARRAY);
                glColorPointer(3, GL_FLOAT, 0, colors.as_ptr().cast());
            }
        } else {
            glDisable(GL_TEXTURE_2D);
            glDisableClientState(GL_COLOR_ARRAY);
            if textured && has_alpha {
                // See-through part with no texture file: faint tinted pane
                glColor4f(0.45, 0.55, 0.65, 0.2);
            } else if textured {
                glColor4f(0.3, 0.35, 0.4, 1.0);
            } else {
                let (r, g, b) = material_color(&part.material);
                glColor4f(r, g, b, 1.0);
            }
        }
        glDrawArrays(GL_TRIANGLES, arrays.first[pi], part.triangles.len() as i32 * 3);
        if has_alpha { glDisable(GL_BLEND); }
    }
    }
    glDisableClientState(GL_COLOR_ARRAY);
    // A blast's light on the body: the opaque parts again, added over themselves
    if textured && glow.iter().any(|&g| g > 0.003) {
        glEnable(GL_BLEND);
        glBlendFunc(GL_ONE, GL_ONE);
        glDepthFunc(GL_LEQUAL); // The same triangles again
        glDepthMask(0);
        glEnable(GL_POLYGON_OFFSET_FILL);
        glPolygonOffset(-1.0, -1.0);
        glEnable(GL_TEXTURE_2D);
        // (a blast's light is a light too, dark with the rest)
        let [red, green, blue] = glow.map(|c| c * light.filter(|_| lit).map_or(1.0, |l| l.dark));
        glColor4f(red, green, blue, 1.0);
        for (pi, part) in c.parts.iter().enumerate() {
            if part.blend || is_tga(&part.material) { continue; }
            let is_face = face.is_some() && rogue_reborn::actor::face_slot(&part.material).is_some();
            let tex = if is_face { face } else { None }.or(part_textures.get(pi).copied().flatten());
            let Some(id) = tex else { continue };
            glBindTexture(GL_TEXTURE_2D, id);
            glDrawArrays(GL_TRIANGLES, arrays.first[pi], part.triangles.len() as i32 * 3);
        }
        glDisable(GL_POLYGON_OFFSET_FILL);
        glDepthMask(1);
        glDepthFunc(GL_LESS);
        glDisable(GL_BLEND);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
    glDisableClientState(GL_TEXTURE_COORD_ARRAY);
    glDisableClientState(GL_VERTEX_ARRAY);
    }
    crate::render::dark::lit(false);
}

/// The gunshot wounds on a character just drawn by `draw_character` with the same `arrays` and
/// `verts`: the triangles each wound lies on, again, with the wound picture blended over the body.
/// Only the wounds on the model drawn, `step` of the character's (see `lod`). `lit` says the body was lit, and so the wound takes the light of the corners under it.
pub fn draw_wounds(c: &crp::Crp, arrays: &CharacterArrays, verts: &[[f32; 3]], wounds: &[wound::WoundTri], step: usize, tex: u32, lit: bool) {
    if wounds.is_empty() {
        return;
    }
    let colors = arrays.colors.borrow();
    crate::render::dark::lit(lit);
    unsafe {
        glEnable(GL_TEXTURE_2D);
        glBindTexture(GL_TEXTURE_2D, tex);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glDepthFunc(GL_LEQUAL); // The same triangles again
        glDepthMask(0);
        glEnable(GL_POLYGON_OFFSET_FILL);
        glPolygonOffset(-1.0, -1.0);
        glBegin(GL_TRIANGLES);
        for w in wounds.iter().filter(|w| w.step == step) {
            let (Some(t), Some(&first)) = (c.parts.get(w.part).and_then(|p| p.triangles.get(w.tri)), arrays.first.get(w.part)) else { continue };
            for k in 0..3 {
                let corner = (first as usize + w.tri * 3 + k) * 3;
                match colors.get(corner..corner + 3) {
                    Some(rgb) if lit => glColor4f(rgb[0], rgb[1], rgb[2], 1.0),
                    _ => glColor4f(1.0, 1.0, 1.0, 1.0),
                }
                let Some(v) = verts.get(t[k] as usize) else { continue };
                glTexCoord2f(w.uv[k][0], w.uv[k][1]);
                glVertex3f(v[0], v[1], v[2]);
            }
        }
        glEnd();
        glDisable(GL_POLYGON_OFFSET_FILL);
        glDepthMask(1);
        glDepthFunc(GL_LESS);
        glDisable(GL_BLEND);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
    crate::render::dark::lit(false);
}

// Draw blended glass triangles (world space corners and UVs) with a material's texture
pub fn draw_glass(
    materials: &map::Materials,
    material: usize,
    map_num: &str,
    textures: &mut HashMap<String, Option<u32>>,
    textured: bool,
    alpha: f32,
    tris: impl Iterator<Item = ([[f32; 3]; 3], [[f32; 2]; 3])>,
) {
    unsafe {
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        match (textured, ensure_texture(materials, material, map_num, textures)) {
            (true, Some(id)) => {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, id);
                glColor4f(1.0, 1.0, 1.0, alpha);
            }
            _ => {
                glDisable(GL_TEXTURE_2D);
                glColor4f(0.6, 0.8, 0.9, alpha.max(0.3));
            }
        }
        let scrolled = textured && materials.materials.get(material).is_some_and(|m| crate::textures::begin_scroll(&m.filename));
        glBegin(GL_TRIANGLES);
        for (p, uv) in tris {
            for k in 0..3 {
                glTexCoord2f(uv[k][0], uv[k][1]);
                glVertex3f(p[k][0], p[k][1], p[k][2]);
            }
        }
        glEnd();
        crate::textures::end_scroll(scrolled);
        glDisable(GL_BLEND);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
}

// Draw the pieces of a cut pane: each the pane's texture in its grey
pub fn draw_pieces(
    materials: &map::Materials,
    material: usize,
    map_num: &str,
    textures: &mut HashMap<String, Option<u32>>,
    textured: bool,
    alpha: f32,
    pieces: impl Iterator<Item = ([[f32; 3]; 3], [[f32; 2]; 3], f32)>,
) {
    unsafe {
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        let tex = if textured { ensure_texture(materials, material, map_num, textures) } else { None };
        match tex {
            Some(id) => {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, id);
            }
            None => glDisable(GL_TEXTURE_2D),
        }
        let scrolled = textured && materials.materials.get(material).is_some_and(|m| crate::textures::begin_scroll(&m.filename));
        glBegin(GL_TRIANGLES);
        for (p, uv, grey) in pieces {
            match tex {
                Some(_) => glColor4f(grey, grey, grey, alpha),
                None => glColor4f(0.6 * grey, 0.8 * grey, 0.9 * grey, alpha.max(0.3)),
            }
            for k in 0..3 {
                glTexCoord2f(uv[k][0], uv[k][1]);
                glVertex3f(p[k][0], p[k][1], p[k][2]);
            }
        }
        glEnd();
        crate::textures::end_scroll(scrolled);
        glDisable(GL_BLEND);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
}

// Stable, distinguishable color for a material name
pub fn material_color(name: &str) -> (f32, f32, f32) {
    let h = name.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    let c = |shift: u32| 0.35 + 0.65 * ((h >> shift) & 0xff) as f32 / 255.0;
    (c(0), c(8), c(16))
}

// Bounding radius of the level's geometry, for the clip planes
pub fn level_radius(level: &dyn rogue_reborn::level::Level) -> f32 {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for v in level.drawn().objects.iter().flat_map(|o| &o.vertices) {
        for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            min[i] = min[i].min(c);
            max[i] = max[i].max(c);
        }
    }
    if min[0] > max[0] {
        return 10.0;
    }
    let d: f32 = (0..3).map(|i| (max[i] - min[i]) * 0.5).map(|h| h * h).sum();
    d.sqrt().max(1.0)
}

/// Which of the level's objects to draw
#[derive(Clone, Copy)]
pub enum Which {
    All,
    /// The objects of one room
    Room(u32),
    /// Those that belong to no room
    Unowned,
}

/// How far a room's cut at a portal's plane is moved toward the camera. Surfaces lying in the
/// portal's own plane (the riser of a stair's first step, a wall's face) must stay, and a cut
/// exactly through them keeps or loses them by rounding, one triangle or one pixel at a time.
const PLANE_SLACK: f32 = 1.0;

/// How far the box a doorway cut is limited to (see draw_plan) is moved out, for surfaces lying
/// on its edge
const BOX_SLACK: f32 = 0.25;

/// A cut that keeps the side of `plane` its normal points to, and `PLANE_SLACK` more
fn slackened(plane: [f32; 4]) -> [f32; 4] {
    [plane[0], plane[1], plane[2], plane[3] + PLANE_SLACK]
}

/// Draw a room of the plan, then the rooms seen through its portals. `level` is the
/// stencil value of the part of the screen this room owns. Each portal's opening is
/// marked in the stencil buffer where it can be seen, the depth there is wiped, and the
/// room beyond is drawn only into the mark: whatever the room in front has past the
/// portal (rooms overlap each other) cannot show in the doorway.
pub unsafe fn draw_plan(node: &visibility::PlanNode<'_>, level: i32, fill_mode: u32, textured: bool, draw: &mut dyn FnMut(u32, &[[f32; 4]])) {
    unsafe {
        glStencilFunc(GL_EQUAL, level, !0);
        glStencilOp(GL_KEEP, GL_KEEP, GL_KEEP);
        // Cut where the portal it is seen through begins, and at the portals the player is
        // standing in (on this room's side). Where the player stands in a doorway both rooms
        // are drawn whole and each is cut only where it overlaps the other: what is on the
        // near side of the plane, or outside the other room's floor plan, stays. That is a
        // union, which clip planes cannot say, so the room is drawn once for each way to stay.
        // Slackened a little too: rm08's railing over room 521's stairwell lies exactly on the
        // edge of 521's volume, and rounding cut it. A whole PLANE_SLACK brings back a hairline
        // of 121's stairs in the ceiling of rm11's 119.
        // Outside the box: past one of its sides, or above or below it (a unit short of its top,
        // as the doorway wipe did)
        let outside = |b: [f32; 4], h: Option<[f32; 2]>| {
            let mut sides = vec![[-1.0, 0.0, 0.0, b[0]], [1.0, 0.0, 0.0, -b[2]], [0.0, 0.0, -1.0, b[1]], [0.0, 0.0, 1.0, -b[3]]];
            if let Some([low, high]) = h {
                sides.push([0.0, 1.0, 0.0, -(high - 1.0)]);
                sides.push([0.0, -1.0, 0.0, low]);
            }
            sides.into_iter().map(|p| [p[0], p[1], p[2], p[3] + BOX_SLACK]).collect::<Vec<[f32; 4]>>()
        };
        let mut fixed: Vec<[f32; 4]> = Vec::new();
        let mut ways: Vec<Vec<[f32; 4]>> = Vec::new();
        match (node.plane, node.cut_in_self) {
            // Entered through a doorway the player stands in
            (Some(p), Some(b)) if node.touched => {
                ways.push(vec![slackened(p)]);
                ways.extend(outside(b, node.cut_in_self_height).into_iter().map(|o| vec![o]));
                // Seen through the other doorways into it, it is whole
                ways.extend(node.also.iter().map(|way| way.iter().map(|&a| slackened(a)).collect()));
            }
            (Some(p), _) if node.touched && !node.also.is_empty() => {
                ways.push(vec![slackened(p)]);
                ways.extend(node.also.iter().map(|way| way.iter().map(|&a| slackened(a)).collect()));
            }
            (Some(p), _) => fixed.push(slackened(p)),
            _ => {}
        }
        for child in node.children.iter().filter(|c| c.touched) {
            let Some(p) = child.plane else { continue };
            let near = slackened([-p[0], -p[1], -p[2], -p[3]]);
            match child.cut_in_parent {
                Some(b) if ways.is_empty() => {
                    ways.push(vec![near]);
                    ways.extend(outside(b, child.cut_in_parent_height).into_iter().map(|o| vec![o]));
                }
                _ => fixed.push(near),
            }
        }
        if ways.is_empty() {
            fixed.truncate(6);
            draw(node.room, &fixed);
        }
        for way in &ways {
            let mut planes = fixed.clone();
            planes.extend(way);
            planes.truncate(6);
            draw(node.room, &planes);
        }

        // Standing in the doorway: both rooms are drawn, each cut at the portal's plane. They
        // go first, as one room: the openings of the other portals must be hidden behind
        // their walls too, and nothing can draw into an opening once it is done.
        for child in node.children.iter().filter(|c| c.touched) {
            draw_plan(child, level, fill_mode, textured, draw);
        }
        for child in node.children.iter().filter(|c| !c.touched) {
            let opening = || {
                glBegin(GL_TRIANGLE_FAN);
                for p in child.polygon {
                    glVertex3f(p[0], p[1], p[2]);
                }
                glEnd();
            };
            set_clip_planes(&[]);
            glDisable(GL_TEXTURE_2D);
            glPolygonMode(GL_FRONT_AND_BACK, GL_FILL);
            glColorMask(0, 0, 0, 0);
            glDepthMask(0);

            // Mark the part of the opening that is not behind something nearer. The polygon
            // is nudged deeper, so walls lying in the portal's own plane are not wiped.
            glStencilFunc(GL_EQUAL, level, !0);
            glStencilOp(GL_KEEP, GL_KEEP, GL_INCR);
            glEnable(GL_POLYGON_OFFSET_FILL);
            glPolygonOffset(2.0, 2.0);
            opening();
            glDisable(GL_POLYGON_OFFSET_FILL);
            // Wipe the depth there, so the room beyond competes only with itself
            glStencilFunc(GL_EQUAL, level + 1, !0);
            glStencilOp(GL_KEEP, GL_KEEP, GL_KEEP);
            glDepthFunc(GL_ALWAYS);
            glDepthMask(1);
            glDepthRange(1.0, 1.0);
            opening();
            glDepthRange(0.0, 1.0);
            glDepthFunc(GL_LESS);
            glColorMask(1, 1, 1, 1);
            glPolygonMode(GL_FRONT_AND_BACK, fill_mode);
            if textured {
                glEnable(GL_TEXTURE_2D);
            }

            draw_plan(child, level + 1, fill_mode, textured, draw);

            // The opening is done: nothing else may draw into it
            set_clip_planes(&[]);
            glColorMask(0, 0, 0, 0);
            glDepthMask(0);
            glDisable(GL_DEPTH_TEST);
            glPolygonMode(GL_FRONT_AND_BACK, GL_FILL);
            glStencilFunc(GL_EQUAL, level + 1, !0);
            glStencilOp(GL_KEEP, GL_KEEP, GL_ZERO);
            opening();
            glEnable(GL_DEPTH_TEST);
            glDepthMask(1);
            glColorMask(1, 1, 1, 1);
            glPolygonMode(GL_FRONT_AND_BACK, fill_mode);
            if textured {
                glEnable(GL_TEXTURE_2D);
            }
            glStencilOp(GL_KEEP, GL_KEEP, GL_KEEP);
        }
    }
}

/// A stable color for a room's name, so the same room looks the same every run.
/// The rooms the player is standing in are drawn white.
pub fn room_color(name: &str, current: bool) -> [f32; 3] {
    if current {
        return [1.0, 1.0, 1.0];
    }
    let hash = name.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    let hue = (hash % 360) as f32 / 60.0;
    let x = 1.0 - (hue % 2.0 - 1.0).abs();
    let (r, g, b) = match hue as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    [r * 0.8 + 0.1, g * 0.8 + 0.1, b * 0.8 + 0.1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flash_shows_once_then_for_a_short_while() {
        let mut f = Flashes::default();
        assert!(!f.shows(0, f32::NEG_INFINITY, 1.0));
        assert!(!f.shows(0, 0.5, 1.0), "an old shot is not new");
        // A slow frame still shows the flash once
        assert!(f.shows(0, 1.0, 1.1));
        assert!(!f.shows(0, 1.0, 1.2));
        assert!(f.shows(0, 2.0, 2.005));
        assert!(f.shows(0, 2.0, 2.015));
        assert!(!f.shows(0, 2.0, 2.025));
        assert!(f.shows(0, 2.075, 2.08));
        assert!(f.shows(1, 2.075, 2.08));
    }
}

#[cfg(test)]
mod shade_tests {
    use super::*;
    use rogue_reborn::dmp::Dmp;
    use rogue_reborn::lighting::{Lighting, gamma_table};

    #[test]
    fn a_files_colour_is_shown_through_the_table_and_as_white_in_night_vision() {
        let lit = Lighting::new(Dmp::none(), gamma_table(0.9));
        assert_eq!(file_shade(Some(&lit), false)([0.5; 3]), [118.0 / 255.0; 3]);
        assert_eq!(file_shade(Some(&lit), true)([0.5; 3]), [1.0; 3]);
        assert_eq!(file_shade(None, false)([0.5; 3]), [0.5; 3], "no lights, no table");
    }
}
