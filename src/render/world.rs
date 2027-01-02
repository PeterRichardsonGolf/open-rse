//! Drawing the level: the view, the rooms the portals show, and their objects.

use std::collections::HashMap;
use rogue_reborn::{casings, door, sim};
use rogue_reborn::fov::vertical_fov;
use rogue_reborn::net::watch::{BEHIND, Pose, RISE, behind};
use rogue_reborn::visibility::{PlanNode, RectRoom};
use crate::args::Args;
use crate::camera::{Camera, apply_camera};
use crate::opengl::*;
use crate::render::draw::{Which, draw_plan, room_color};
use crate::render::level::{Instance, LevelDraw};
use crate::session::Session;
use crate::state::Toggles;
use crate::textures::ensure_texture;
use crate::view::PlayerView;

// What the world pass reads besides the toggles and the view
pub struct WorldPass<'a> {
    pub args: &'a Args,
    pub level: &'a dyn rogue_reborn::level::Level,
    pub sim: &'a sim::Sim,
    pub session: &'a Session,
    pub level_draw: &'a LevelDraw,
    pub me: usize,
    pub game_time: f32,
    /// The frame's time, which the third-person camera glides by
    pub step_dt: f32,
    pub aspect: f32,
    pub z_near: f32,
    pub z_far: f32,
    pub watch_pose: Option<Pose>,
    pub camera_feet: [f32; 3],
    pub current_rooms: &'a [&'a str],
}

// What the rest of the frame needs from the world's drawing
pub struct WorldDrawn {
    pub view_to_map: Option<casings::Mat4>,
    pub visible_rooms: Vec<u32>,
    /// The room or rooms the view is drawn from
    pub eye_rooms: Vec<u32>,
    pub drawn_rooms: Vec<String>,
    // Culling is off, or the player is in no room
    pub plan_empty: bool,
    // The mission's fog as drawn (start and end as the settings scale them), when it is on at all
    pub fog: Option<([f32; 3], f32, f32)>,
    // Whether the view's own room is one the fog is drawn in: then everything drawn is fogged
    pub eye_fogged: bool,
    // The rooms the fog is drawn in
    pub fog_rooms: Vec<u32>,
}

impl WorldDrawn {
    /// Whether a thing held by these rooms shows: one of them is drawn, or culling is off
    pub fn shows_in(&self, rooms: &[u32]) -> bool {
        self.visible_rooms.is_empty() || rooms.iter().any(|r| self.visible_rooms.contains(r))
    }

    /// Whether something at `feet` (in map space) shows: the level overlaps itself, and on rm05 a
    /// character on the plane's upper deck pokes out of the top of the hull. It shows only when
    /// a room it is in is drawn: one that holds him, or one whose floor he stands on (as the player's own
    /// view is drawn from, so open ground held by one room but floored by another is drawn with him on
    /// it). With no rooms drawn (culling off) everyone shows.
    pub fn shows(&self, sim: &sim::Sim, level: &dyn rogue_reborn::level::Level, feet: [f32; 3]) -> bool {
        self.visible_rooms.is_empty() || in_any(sim, level, feet, &self.visible_rooms)
    }

    /// Turns the fog on or off for someone standing at `feet`: fogged when the view's room is
    /// fogged, or when a room he is in is one the fog is drawn in
    pub fn fog_at(&self, sim: &sim::Sim, level: &dyn rogue_reborn::level::Level, feet: [f32; 3]) {
        let on = self.fog.is_some() && (self.eye_fogged || in_any(sim, level, feet, &self.fog_rooms));
        fog_state(if on { self.fog } else { None });
    }
}

/// Whether someone at `feet` is in one of `rooms`: one that holds him, or one whose floor he stands on
fn in_any(sim: &sim::Sim, level: &dyn rogue_reborn::level::Level, feet: [f32; 3], rooms: &[u32]) -> bool {
    sim.visibility.rooms_holding(level, [feet[0], feet[1] + 10.0, feet[2]], None).iter().any(|r| rooms.contains(r))
        || sim.standing_rooms(feet, None).0.iter().any(|r| rooms.contains(r))
}

// What drawing some of the level's objects reads, and the textures it loads
struct ObjectDraw<'a> {
    args: &'a Args,
    level: &'a dyn rogue_reborn::level::Level,
    sim: &'a sim::Sim,
    session: &'a Session,
    level_draw: &'a LevelDraw,
    toggles: &'a Toggles,
    current_rooms: &'a [&'a str],
    textures: &'a mut HashMap<String, Option<u32>>,
}

/// How a layer of faces is drawn, as (polygon offset, whether it draws color) for each pass. A
/// soft sprite is drawn for its color, then once more for its depth alone, a layer nearer.
fn sprite_passes(layer: u8, soft: bool) -> [Option<(f32, bool)>; 2] {
    let offset = f32::from(layer) + if soft { 2.0 } else { 0.0 };
    [Some((offset, true)), soft.then_some((offset + 1.0, false))]
}

impl ObjectDraw<'_> {
    // Draws some of the level's objects, and only the part beyond `plane`.
    // An object belongs to the room its name starts with ("204", "20_doormetal").
    fn draw(&mut self, which: Which, planes: &[[f32; 4]]) {
        let ObjectDraw { args, level, sim, session, level_draw, toggles, current_rooms, textures } = self;
        unsafe {
            set_clip_planes(planes);
            // A sprite's depth-only pass puts the colour writes back as they were: off, when the
            // room is drawn for its depth alone (restore_wiped_depth)
            let mut writemask = [1i32; 4];
            glGetIntegerv(GL_COLOR_WRITEMASK, writemask.as_mut_ptr());
            let colors_on = u8::from(writemask[0] != 0);
            let indices: &[usize] = match which {
                Which::All => &level_draw.all_objects,
                Which::Room(n) => sim.visibility.objects_of(n),
                Which::Unowned => sim.visibility.unowned_objects(),
            };
            // The doors of these rooms are drawn along with them, each leaf where
            // its door is
            let room_doors: &[usize] = match which {
                Which::All => &level_draw.all_doors,
                Which::Room(n) => level_draw.doors_by_room.get(&n).map(Vec::as_slice).unwrap_or_default(),
                Which::Unowned => &level_draw.unowned_doors,
            };
            // Doors seen through are drawn after everything behind them (`draw_see_through_leaves`)
            let room_objects: Vec<usize> = match which {
                Which::All => (0..level_draw.map_objects.len()).collect(),
                Which::Room(n) => level_draw.objects_by_room.get(&n).cloned().unwrap_or_default(),
                Which::Unowned => (0..level_draw.map_objects.len()).filter(|&k| level_draw.map_objects[k].room.is_none()).collect(),
            };
            let items: Vec<(usize, Instance)> = indices.iter().filter(|&&i| !level_draw.record_models[i]).map(|&i| (i, Instance::Plain))
                .chain(room_doors.iter().filter(|&&d| !sim.door_gone(d) && !level_draw.see_through.get(d).copied().unwrap_or(false)).map(|&d| (sim.doors[d].model_index, Instance::Door(d))))
                .chain(room_objects.iter().filter_map(|&k| {
                    // Destroyed it is gone; broken it shows the model it broke into, where that one stands
                    let (o, stage) = (&level_draw.map_objects[k], sim.object_stage(k));
                    let model = if stage == 1 { o.broken_model.or(o.model) } else { o.model };
                    model.filter(|_| stage < rogue_reborn::collision::GONE).map(|m| (m, Instance::Record(k, stage == 1)))
                }))
                .collect();
            // Opaque and cut-out faces first, then the soft sprites over them
            for pass in 0..2 {
                for &(object_index, instance) in &items {
                    let door = match instance {
                        Instance::Door(d) => Some(d),
                        _ => None,
                    };
                    let object = &level.drawn().objects[object_index];
                    // Panes are drawn in place below, and door leaves with their doors
                    if level_draw.pane_objects[object_index] || (level_draw.door_leaf[object_index] && door.is_none()) {
                        continue;
                    }
                    let room = match instance {
                        Instance::Record(k, _) => level_draw.map_objects[k].room,
                        _ => sim.visibility.room_of_object(object_index),
                    };
                    if room.is_some_and(|n| args.hide_rooms.contains(&n)) {
                        continue;
                    }
                    let stands = match instance {
                        Instance::Plain => None,
                        Instance::Door(d) => Some(sim.doors[d].matrix(sim.door_states[d].open)),
                        // Where it stands now: it may have fallen
                        Instance::Record(k, broken) => Some(sim.object_matrix(k, broken)),
                    };
                    if let Some(m) = stands {
                        glPushMatrix();
                        glMultMatrixf(m.as_ptr());
                    }
                    if toggles.room_debug {
                        let [r, g, b] = room_color(&object.name, current_rooms.iter().any(|n| *n == object.name));
                        glColor3f(r, g, b);
                    }
                    for (od_index, od) in object.object_datas.iter().enumerate() {
                        let mat_index = od.material as usize;
                        let blend = if toggles.textured { level_draw.sprite_blends.get(mat_index).copied().flatten() } else { None };
                        if blend.is_some() != (pass == 1) {
                            continue;
                        }
                        match blend {
                            Some(_) => {
                                // The sprite writes depth, so that a room drawn again through another
                                // portal does not blend it a second time (a shadow twice as dark, a
                                // light twice as bright). The alpha test keeps its clear pixels out
                                // of the depth buffer.
                                glEnable(GL_ALPHA_TEST);
                                glAlphaFunc(GL_GREATER, BLEND_ALPHA);
                                glEnable(GL_BLEND);
                                glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
                                glDepthMask(u8::from(toggles.sprite_mode != 2));
                            }
                            None => {
                                glDepthMask(1);
                                glDisable(GL_BLEND);
                                if toggles.textured {
                                    glEnable(GL_ALPHA_TEST);
                                    glAlphaFunc(GL_GREATER, 0.5);
                                }
                            }
                        }
                        // A face is seen from the side its normal points to (its corners in
                        // order turn counterclockwise there), as in the original engine; the
                        // mirrored z makes that clockwise on screen. Two-sided materials (glass,
                        // foliage, nets) show both. Most impossible geometry is a room's surfaces
                        // seen from behind (rm05's cabin walls from outside, rm11's hall's stairs
                        // from inside 119), and this hides it.
                        if !args.no_cull_backs {
                            if level.drawn().materials.materials.get(mat_index).is_some_and(|m| m.two_sided) {
                                glDisable(GL_CULL_FACE);
                            } else {
                                glEnable(GL_CULL_FACE);
                                glCullFace(GL_BACK);
                                glFrontFace(GL_CW);
                            }
                        }
                        // Room colors replace the textures, so they show even where textures are missing
                        let tex_id = if toggles.room_debug { Some(0) } else { ensure_texture(&level.drawn().materials, mat_index, &session.map_num, textures) };
                        if let Some(tex_id) = tex_id {
                            // TODO put all faces with same tex-id together so I can bind once
                            if !toggles.room_debug {
                                glBindTexture(GL_TEXTURE_2D, tex_id);
                            }

                            // Faces and UVs are parallel arrays
                            let face_count = od.faces.face_indices.len().min(od.faces.texture_indices.len());
                            if face_count == 0 {
                                continue;
                            }

                            // Each face corner's light, baked at load, for every material (a glowing texture's
                            // corners are its glow); nothing is lit in night vision (the picture is the textures
                            // alone, then turned green)
                            let lit = toggles.textured && !toggles.room_debug && !toggles.night;
                            let shades = match instance {
                                Instance::Record(k, broken) => session.baked.as_ref().filter(|_| lit).and_then(|b| b.objects.get(k)?[usize::from(broken)].get(od_index).map(Vec::as_slice)),
                                _ => crate::render::level::face_shades(session.baked.as_ref(), lit, door, object_index, od_index),
                            };
                            if shades.is_none() && toggles.textured && !toggles.room_debug {
                                glColor3f(1.0, 1.0, 1.0);
                            }

                            // A later level's second picture (its baked light) over the first
                            let second = level_draw.second_uv.zip(session.later.as_ref().filter(|_| toggles.textured && !toggles.room_debug && !toggles.night))
                                .and_then(|(set_uv, walk)| {
                                    let layer = walk.level.second_layers().get(object_index)?.get(od_index)?.as_ref()?;
                                    let id = (*textures.get(&level.drawn().materials.materials.get(layer.material)?.filename)?)?;
                                    Some((set_uv, layer, id))
                                });
                            if let Some((_, _, id)) = second {
                                crate::later_walk::bind_second(Some(id));
                            }

                            // Faces over others in their plane come after, each layer nearer
                            let layers = &level_draw.coplanar_layers[object_index];
                            let scrolled = !toggles.room_debug && crate::textures::begin_scroll(&level.drawn().materials.materials[mat_index].filename);
                            for layer in 0..=layers.max {
                                // Most groups have faces in only one of their object's layers
                                if !layers.per_face[od_index][..face_count].contains(&layer) {
                                    continue;
                                }
                                // A sprite's faces come nearer than the surface they lie on. A room is
                                // drawn again for each way it is cut (`draw_plan`), over pixels the cuts
                                // share, and depth testing alone does not stop a sprite blending in again:
                                // the cuts clip it differently, and its depth comes out a hair either
                                // side. So a sprite leaves its depth a layer nearer, and the second
                                // blend loses by a whole layer.
                                let soft = blend.is_some() && toggles.sprite_mode == 0;
                                for &(offset, colored) in sprite_passes(layer, soft).iter().flatten() {
                                    if offset > 0.0 {
                                        glEnable(GL_POLYGON_OFFSET_FILL);
                                        glPolygonOffset(-offset, -offset);
                                    }
                                    if !colored {
                                        glColorMask(0, 0, 0, 0);
                                    }
                                    glBegin(GL_TRIANGLES);
                                    for i in 0..face_count {
                                        if layers.per_face[od_index][i] != layer {
                                            continue;
                                        }
                                        let (i0, i1, i2) = od.faces.face_indices[i];
                                        let (t0, t1, t2) = od.faces.texture_indices[i];

                                        let p0 = &object.vertices[i0 as usize];
                                        let p1 = &object.vertices[i1 as usize];
                                        let p2 = &object.vertices[i2 as usize];

                                        let uv0 = &od.texture_vertices.uv_coords[t0 as usize];
                                        let uv1 = &od.texture_vertices.uv_coords[t1 as usize];
                                        let uv2 = &od.texture_vertices.uv_coords[t2 as usize];

                                        // The second layer's coordinates go with the picture's, corner by corner
                                        let second_uv = |t: u16| {
                                            if let Some((set_uv, layer, _)) = second && let Some(&[u, v]) = layer.uvs.get(t as usize) {
                                                crate::later_walk::set_second_uv(set_uv, u, v);
                                            }
                                        };
                                        if toggles.textured {
                                            let c = shades.map_or([[1.0; 3]; 3], |s| s[i]);
                                            if shades.is_some() { glColor3f(c[0][0], c[0][1], c[0][2]); }
                                            glTexCoord2f(uv0.u, uv0.v); second_uv(t0); glVertex3f(p0.x, p0.y, p0.z);
                                            if shades.is_some() { glColor3f(c[1][0], c[1][1], c[1][2]); }
                                            glTexCoord2f(uv1.u, uv1.v); second_uv(t1); glVertex3f(p1.x, p1.y, p1.z);
                                            if shades.is_some() { glColor3f(c[2][0], c[2][1], c[2][2]); }
                                            glTexCoord2f(uv2.u, uv2.v); second_uv(t2); glVertex3f(p2.x, p2.y, p2.z);
                                        } else {
                                            glVertex3f(p0.x, p0.y, p0.z);
                                            glVertex3f(p1.x, p1.y, p1.z);
                                            glVertex3f(p2.x, p2.y, p2.z);
                                        }
                                    }
                                    glEnd();
                                    if !colored {
                                        glColorMask(colors_on, colors_on, colors_on, colors_on);
                                    }
                                }
                            }
                            crate::textures::end_scroll(scrolled);
                            if second.is_some() {
                                crate::later_walk::bind_second(None);
                            }
                            if layers.max > 0 || blend.is_some() {
                                glDisable(GL_POLYGON_OFFSET_FILL);
                            }
                        }
                    }
                    if stands.is_some() {
                        glPopMatrix();
                    }
                }
            }
            glDisable(GL_CULL_FACE);
            glDisable(GL_ALPHA_TEST);
            glDisable(GL_BLEND);
            glDepthMask(1);
        }
    }
}

/// Turns the mission's linear fog on or off for what is drawn next. It is on only with the `r_fog`
/// setting and a mission that has fog; black while the view is drawn unlit (night vision, a wound's red).
pub fn set_fog(level_draw: &LevelDraw, toggles: &Toggles, on: bool) {
    fog_state(fog_of(level_draw, toggles).filter(|_| on));
}

/// The mission's fog as it is drawn, when it is drawn at all: the `r_fog` setting, the mission's
/// fog on and textured; start and end as `fog_distance` scales them
pub fn fog_of(level_draw: &LevelDraw, toggles: &Toggles) -> Option<([f32; 3], f32, f32)> {
    fog_for(level_draw.renderer.as_ref().and_then(|r| r.fog), toggles.fog && toggles.textured, toggles.night, toggles.fog_scale())
}

/// The fog drawn for a mission's `fog` (colour, start, end): none unless the settings have it `on`,
/// the distances times `scale`, black in an unlit view
fn fog_for(fog: Option<([f32; 3], f32, f32)>, on: bool, night: bool, scale: f32) -> Option<([f32; 3], f32, f32)> {
    fog.filter(|_| on).map(|(color, start, end)| (if night { [0.0; 3] } else { color }, start * scale, end * scale))
}

/// Linear fog on with `fog` (colour, start, end), or off
pub fn fog_state(fog: Option<([f32; 3], f32, f32)>) {
    unsafe {
        match fog {
            Some(fog) => {
                // (toward black with the picture, where it is drawn dark)
                let (color, start, end) = crate::render::dark::dim_fog(fog, crate::render::dark::level());
                glFogi(GL_FOG_MODE, GL_LINEAR_FOG as i32);
                glFogf(GL_FOG_START, start);
                glFogf(GL_FOG_END, end);
                glFogfv(GL_FOG_COLOR, [color[0], color[1], color[2], 1.0].as_ptr());
                glEnable(GL_FOG);
            }
            None => glDisable(GL_FOG),
        }
    }
}

/// The rooms drawing starts from for player `me`: those of the floor he stands on, and on a ladder
/// also the rooms the ladder passes through. A person's room is the one of the floor he is on, and
/// on a ladder that is the ladder's: a ladder up the outside of a building is in the building's
/// room (its rungs and wall) while the ground under the climber is outdoors, so drawing from the
/// ground alone leaves out the ladder and the wall he climbs.
pub fn climber_draw_rooms(sim: &sim::Sim, level: &dyn rogue_reborn::level::Level, me: usize) -> Vec<u32> {
    let p = &sim.players[me];
    let mut rooms = p.render_rooms.clone();
    if let Some(l) = p.ladder.and_then(|on| sim.ladders.get(on.index)) {
        for r in l.climber_rooms(&sim.visibility, level, p.player.pos) {
            if !rooms.contains(&r) {
                rooms.push(r);
            }
        }
    }
    rooms
}

/// The world pass starts with the ordinary depth comparison, regardless of what a later pass in
/// the previous frame needed for a coplanar overlay.
fn begin_world_depth() {
    unsafe { glDepthFunc(GL_LESS) };
}

/// Clears the frame, sets the view, and draws the level through the portals the player sees
pub fn draw_world(pass: WorldPass, toggles: &Toggles, pview: &mut PlayerView, textures: &mut HashMap<String, Option<u32>>) -> WorldDrawn {
    let WorldPass { args, level, sim, session, level_draw, me, game_time, step_dt, aspect, z_near, z_far, watch_pose, camera_feet, current_rooms } = pass;
    let view_to_map: Option<casings::Mat4>;
    let drawn_rooms: Vec<String>;
    let visible_rooms: Vec<u32>;
    let eye_rooms: Vec<u32>;
    let plan_empty: bool;
    let fog: Option<([f32; 3], f32, f32)>;
    let fog_rooms: Vec<u32>;
    let eye_fogged: bool;
    unsafe {
        begin_world_depth();
        glClearStencil(1);
        let [r, g, b] = level_draw.renderer.as_ref().map_or([0.0; 3], |r| r.background);
        let dim = crate::render::dark::level();
        glClearColor(r * dim, g * dim, b * dim, 1.0);
        glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT | GL_STENCIL_BUFFER_BIT);
        // The HUD leaves the depth test off
        glEnable(GL_DEPTH_TEST);
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        glu_perspective(vertical_fov(toggles.world_fov(pview.aim)), aspect, z_near, z_far);

        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        // A blast shakes the view: a quick tremble that dies away
        if pview.shake > 0.002 && watch_pose.is_none() {
            let t = game_time;
            let s = pview.shake.min(1.0);
            glRotatef(5.0 * s * (t * 47.0).sin(), 0.0, 0.0, 1.0);
            glTranslatef(9.0 * s * (t * 61.0 + 1.0).sin(), 7.0 * s * (t * 53.0 + 2.0).sin(), 0.0);
            glRotatef(2.5 * s * (t * 39.0 + 3.0).sin(), 1.0, 0.0, 0.0);
        }
        // Third person: pull the view back behind and above the player's eyes
        // A dev camera: --view-fixed's place, or --view-actor's at a character or player, with
        // the feet the view's rooms start from
        let fixed = fixed_camera(args, sim);
        // The ears are at the camera that draws the view: the man's eyes, unless it is behind him
        pview.set_ears(None);
        let view = if let Some(([x, y, z, yaw, pitch], _)) = fixed {
            Camera { position: [x, y, -z], yaw, pitch }
        } else if toggles.first_person && toggles.behind() && watch_pose.is_none() {
            // The original's third-person camera, orbited round the player if asked
            let p = crate::view::third_person_pose(sim, &pview.camera, toggles, args.view_dist, Some((me, step_dt)));
            let own = sim.players[me].current_room;
            let room = level.rooms().locate(p.eye, own).or(own);
            pview.set_ears(Some((Camera { position: [p.eye[0], p.eye[1], -p.eye[2]], yaw: p.yaw, pitch: p.pitch }, room)));
            Camera { position: [p.eye[0], p.eye[1], -p.eye[2]], yaw: p.yaw, pitch: p.pitch }
        } else {
            crate::view::third_person_rest(sim, &pview.camera, me, step_dt);
            Camera { position: pview.camera.position, yaw: pview.camera.yaw, pitch: pview.camera.pitch }
        };
        apply_camera(&view);
        glScalef(1.0, 1.0, -1.0);
        let mut world_view = [0f32; 16];
        glGetFloatv(GL_MODELVIEW_MATRIX, world_view.as_mut_ptr());
        view_to_map = casings::invert_affine(&world_view);
        if let (true, true, Some(sky)) = (toggles.textured, toggles.sky, &level_draw.sky) {
            sky.draw(&world_view);
        }

        // What the portals show from here, as the original walks them: from ONE room, the one the
        // view is in, through the portals the eye looks into (see visibility::walk)
        let cam_eye = [view.position[0], view.position[1], -view.position[2]];
        let mut plan: Vec<PlanNode> = Vec::new();
        // Each visible room once, with its screen rectangle and depth (unless --portal-paths)
        let mut rect_plan: Vec<RectRoom> = Vec::new();
        let (starts, cull_body) = view_start(sim, level, me, camera_feet, pview, watch_pose.is_some(), session.net.is_some() && sim.players[me].respawn_at.is_some(), cam_eye, fixed.map(|f| (f.1, args.view_fixed.is_some())));
        // The fog: when the view's own room is one the mission fogs, everything drawn this frame is
        // fogged; otherwise only the rooms it fogs, each as it is drawn
        fog = fog_of(level_draw, toggles);
        fog_rooms = level_draw.fog_rooms.clone();
        eye_fogged = fog.is_some() && starts.iter().any(|r| fog_rooms.contains(r));
        let room_fog = |room: u32| fog_state(if eye_fogged || fog_rooms.contains(&room) { fog } else { None });
        fog_state(if eye_fogged { fog } else { None });
        eye_rooms = starts.clone();
        let cull_rooms = starts;
        if sim.culling && !cull_rooms.is_empty() {
            let (mut modelview, mut projection) = ([0f32; 16], [0f32; 16]);
            glGetFloatv(GL_MODELVIEW_MATRIX, modelview.as_mut_ptr());
            glGetFloatv(GL_PROJECTION_MATRIX, projection.as_mut_ptr());
            let clip = |v: [f32; 3]| mul_mat4(&projection, mul_mat4(&modelview, [v[0], v[1], v[2], 1.0]));
            if args.portal_paths {
                // Sight and the characters keep every shut door as a wall. This older drawing does
                // so only where the door fills its doorway and stands in its plane.
                let blocked = door::blocked_for_drawing(&sim.blocked_portals, &level_draw.portal_covered, &level_draw.portal_see_through);
                plan = cull_rooms.iter().map(|&r| sim.visibility.plan(level, r, &cull_body, cam_eye, &blocked, &clip)).collect();
            } else {
                let mut viewport = [0i32; 4];
                glGetIntegerv(GL_VIEWPORT, viewport.as_mut_ptr());
                rect_plan = sim.visibility.walk(&cull_rooms, cam_eye, &clip, [viewport[2] as f32, viewport[3] as f32]);
            }
        }
        let mut rooms: Vec<u32> = rect_plan.iter().map(|rr| rr.room).collect();
        for node in &plan {
            node.rooms(&mut rooms);
        }
        rooms.sort();
        rooms.dedup();
        drawn_rooms = rooms.iter().map(|n| n.to_string()).collect();
        visible_rooms = rooms;
        plan_empty = plan.is_empty() && rect_plan.is_empty();

        // Combined
        {
            // Textured mode
            if toggles.textured {
                glEnable(GL_TEXTURE_2D);
                glPolygonMode(GL_FRONT_AND_BACK, GL_FILL);
            } else {
                glDisable(GL_TEXTURE_2D);
                glPolygonMode(GL_FRONT_AND_BACK, GL_LINE);
            }
            let level_mode = if toggles.textured { GL_FILL } else { GL_LINE };

            // Iterate map geometry by material groups
            if toggles.room_debug {
                glDisable(GL_TEXTURE_2D);
            }

            let mut objects = ObjectDraw { args, level, sim, session, level_draw, toggles, current_rooms, textures };

            if !rect_plan.is_empty() {
                // Every room in view whole, deepest first and the view's own room last, each
                // within its screen rectangle (the original's 4 planes through the eye and the
                // rectangle cut the same pixels as a scissor box), and the depth test sorts the
                // rooms out. The view's room is in the full viewport, never cut at its portals.
                objects.draw(Which::Unowned, &[]);
                let mut viewport = [0i32; 4];
                glGetIntegerv(GL_VIEWPORT, viewport.as_mut_ptr());
                glEnable(GL_SCISSOR_TEST);
                for rr in &rect_plan {
                    let r = rr.rect;
                    let x0 = viewport[0] + ((r[0].max(-1.0) + 1.0) / 2.0 * viewport[2] as f32).floor() as i32;
                    let y0 = viewport[1] + ((r[1].max(-1.0) + 1.0) / 2.0 * viewport[3] as f32).floor() as i32;
                    let x1 = viewport[0] + ((r[2].min(1.0) + 1.0) / 2.0 * viewport[2] as f32).ceil() as i32;
                    let y1 = viewport[1] + ((r[3].min(1.0) + 1.0) / 2.0 * viewport[3] as f32).ceil() as i32;
                    glScissor(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0));
                    room_fog(rr.room);
                    objects.draw(Which::Room(rr.room), &[]);
                }
                glDisable(GL_SCISSOR_TEST);
            } else if plan.is_empty() {
                objects.draw(Which::All, &[]);
            } else {
                // Things that belong to no room first, then each room through its portals
                objects.draw(Which::Unowned, &[]);
                glEnable(GL_STENCIL_TEST);
                for node in &plan {
                    draw_plan(node, 1, level_mode, toggles.textured && !toggles.room_debug, &mut |room, planes| {
                        room_fog(room);
                        objects.draw(Which::Room(room), planes)
                    });
                }
                glDisable(GL_STENCIL_TEST);
            }
            set_clip_planes(&[]);
            glColor3f(1.0, 1.0, 1.0);
        }
        // The rooms drawn, the fog goes off: what is drawn after them sets its own
        fog_state(None);
    }
    WorldDrawn { view_to_map, visible_rooms, eye_rooms, drawn_rooms, plan_empty, fog, eye_fogged, fog_rooms }
}

/// Where the view is drawn from: the room (or rooms, on a ladder) the walk starts in, and the points
/// (feet, eyes) the older `--portal-paths` drawing treats as standing in a portal. One room, as the
/// original: in first person, and for a man watched, his own room as he is followed from area to
/// area through the links he crosses (the floor's room only where that cannot be told), a man who
/// is down from where his head is (`Sim::fallen_view_room`); behind him,
/// the room the line from his head reaches at the camera, through the portals it crosses.
#[allow(clippy::too_many_arguments)]
/// The dev camera of `--view-fixed` (its place, and that place again as the eye the view's rooms
/// start from) or `--view-actor` (at a character or player, and its feet), if one is asked
pub fn fixed_camera(args: &Args, sim: &sim::Sim) -> Option<([f32; 5], [f32; 3])> {
    args.view_fixed.map(|v| (v, [v[0], v[1], v[2]]))
        .or_else(|| args.view_actor.and_then(|(npc, i, top)| sim.actor_camera(npc, i, top)))
}

fn view_start(sim: &sim::Sim, level: &dyn rogue_reborn::level::Level, me: usize, camera_feet: [f32; 3], pview: &mut PlayerView, watching: bool, dead_online: bool, cam_eye: [f32; 3], fixed: Option<([f32; 3], bool)>) -> (Vec<u32>, [[f32; 3]; 2]) {
    let head;
    let mut starts: Vec<u32>;
    let body;
    if let Some((at, free)) = fixed {
        if free {
            // `--view-fixed`: a free camera, drawn from the room its eye is in
            head = at;
            starts = sim.view_rooms(at, None).0;
            body = [at, at];
        } else {
            // `--view-actor`: drawn from the rooms where the character's feet stand, not the player's
            let rooms = sim.standing_rooms(at, None).0;
            head = sim.eye_at(at, false, None, 0);
            starts = sim.view_room(at, head, &rooms).into_iter().collect();
            body = [[at[0], at[1] + 10.0, at[2]], cam_eye];
        }
    } else if dead_online && pview.fallen_head.is_none() {
        // Dead on a server by the older rules: drawn from where the camera's man stands (a head that falls takes the view along,
        // as it does alone: below)
        let (rooms, room) = sim.standing_rooms(camera_feet, pview.camera_room);
        pview.camera_room = room;
        head = sim.eye_at(camera_feet, false, None, 0);
        starts = sim.view_room(camera_feet, head, &rooms).into_iter().collect();
        body = [[camera_feet[0], camera_feet[1] + 10.0, camera_feet[2]], cam_eye];
    } else if watching {
        let rooms = sim.standing_rooms(camera_feet, None).0;
        head = sim.eye_at(camera_feet, false, None, 0);
        let (area, room) = sim.followed_view_room(pview.view_area, camera_feet, head, head);
        pview.view_area = area;
        starts = room.or_else(|| sim.view_room(camera_feet, head, &rooms)).into_iter().collect();
        body = [[camera_feet[0], camera_feet[1] + 10.0, camera_feet[2]], head];
    } else {
        // On a ladder the rooms of the ladder as well, as before
        let around = climber_draw_rooms(sim, level, me);
        let p = &sim.players[me];
        let down = pview.fallen_head.and_then(|(head, ended)| {
            let base = sim.eye_at(p.player.pos, p.player.crouched, None, p.look.0);
            let (area, room) = sim.fallen_view_room(pview.view_area, p.player.pos, base, head, ended);
            pview.view_area = area;
            pview.fallen_room = room;
            room
        });
        starts = if let Some(room) = down {
            vec![room]
        } else if p.ladder.is_some() {
            pview.view_area = None;
            around
        } else {
            let base = sim.eye_at(p.player.pos, p.player.crouched, None, p.look.0);
            let (area, room) = sim.followed_view_room(pview.view_area, p.player.pos, base, sim.eye(me));
            pview.view_area = area;
            room.or_else(|| sim.view_room(p.player.pos, sim.eye(me), &around)).into_iter().collect()
        };
        head = [pview.camera.position[0], pview.camera.position[1], -pview.camera.position[2]];
        body = sim.players[me].body;
    }
    for r in &mut starts {
        *r = sim.visibility.room_reached(*r, head, cam_eye);
    }
    starts.dedup();
    (sim.view_starts_past(starts, cam_eye), body)
}

/// The leaves of the doors seen through (`LevelDraw::see_through`, BT02's paper doors), after
/// everything else in the world behind them (rooms, characters, marks, flashes), so that what is
/// beyond shows through: first the texels the texture has solid (the frame), which hide what is
/// behind as any wall does, then the rest
/// blended over what is drawn by the texture's own alpha, writing no depth. A leaf shows where one
/// of its rooms is drawn, or everywhere with culling off.
pub fn draw_see_through_leaves(level: &dyn rogue_reborn::level::Level, sim: &sim::Sim, session: &Session, level_draw: &LevelDraw, toggles: &Toggles, drawn: &WorldDrawn, textures: &mut HashMap<String, Option<u32>>) {
    let mut doors: Vec<usize> = (0..sim.doors.len())
        .filter(|&d| !sim.door_gone(d) && level_draw.see_through.get(d).copied().unwrap_or(false) && drawn.shows_in(&sim.doors[d].rooms))
        .collect();
    // The farthest first, so that a leaf seen through another (a pair slid open) shows under it
    if let Some(m) = drawn.view_to_map {
        let eye = [m[12], m[13], m[14]];
        let far = |d: usize| {
            let c = sim.doors[d].center(sim.door_states[d].open);
            (c[0] - eye[0]).powi(2) + (c[1] - eye[1]).powi(2) + (c[2] - eye[2]).powi(2)
        };
        doors.sort_by(|&a, &b| far(b).total_cmp(&far(a)));
    }
    if doors.is_empty() || !toggles.textured || toggles.room_debug {
        return;
    }
    unsafe {
        glEnable(GL_TEXTURE_2D);
        glEnable(GL_DEPTH_TEST);
        glEnable(GL_ALPHA_TEST);
        for solid in [true, false] {
            if solid {
                glDisable(GL_BLEND);
                glDepthMask(1);
                glAlphaFunc(GL_GREATER, SOLID_ALPHA);
            } else {
                glEnable(GL_BLEND);
                glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
                glDepthMask(0);
                glAlphaFunc(GL_LEQUAL, SOLID_ALPHA);
            }
            for &d in &doors {
                let object = &level.drawn().objects[sim.doors[d].model_index];
                glPushMatrix();
                glMultMatrixf(sim.doors[d].matrix(sim.door_states[d].open).as_ptr());
                for (od_index, od) in object.object_datas.iter().enumerate() {
                    let mat_index = od.material as usize;
                    let Some(tex_id) = ensure_texture(&level.drawn().materials, mat_index, &session.map_num, textures) else { continue };
                    glBindTexture(GL_TEXTURE_2D, tex_id);
                    let scrolled = crate::textures::begin_scroll(&level.drawn().materials.materials[mat_index].filename);
                    if level.drawn().materials.materials.get(mat_index).is_some_and(|m| m.two_sided) {
                        glDisable(GL_CULL_FACE);
                    } else {
                        glEnable(GL_CULL_FACE);
                        glCullFace(GL_BACK);
                        glFrontFace(GL_CW);
                    }
                    // Lit by the door's baked corners, as every door is (a glowing material's corners are
                    // its glow), but in night vision, where the picture is the textures alone
                    let shades = session.baked.as_ref()
                        .filter(|_| !toggles.night)
                        .and_then(|b| b.doors.get(d)?.get(od_index));
                    if shades.is_none() {
                        glColor3f(1.0, 1.0, 1.0);
                    }
                    let face_count = od.faces.face_indices.len().min(od.faces.texture_indices.len());
                    glBegin(GL_TRIANGLES);
                    for i in 0..face_count {
                        let (i0, i1, i2) = od.faces.face_indices[i];
                        let (t0, t1, t2) = od.faces.texture_indices[i];
                        let corners = [(i0, t0), (i1, t1), (i2, t2)].map(|(vi, ti)| object.vertices.get(vi as usize).zip(od.texture_vertices.uv_coords.get(ti as usize)));
                        if corners.iter().any(Option::is_none) {
                            continue;
                        }
                        for (k, (p, uv)) in corners.into_iter().flatten().enumerate() {
                            if let Some(c) = shades.and_then(|s| s.get(i)) {
                                glColor3f(c[k][0], c[k][1], c[k][2]);
                            }
                            glTexCoord2f(uv.u, uv.v);
                            glVertex3f(p.x, p.y, p.z);
                        }
                    }
                    glEnd();
                    crate::textures::end_scroll(scrolled);
                }
                glPopMatrix();
            }
        }
        glDisable(GL_CULL_FACE);
        glDisable(GL_ALPHA_TEST);
        glDisable(GL_BLEND);
        glDepthMask(1);
        glColor3f(1.0, 1.0, 1.0);
    }
}

/// Whether a place stands in front of a leaf seen through, from the eye (`door::in_front_of_leaf`),
/// among those whose rooms are drawn: what does, and writes no depth, is drawn after the leaves
pub fn paper_front<'a>(sim: &'a sim::Sim, level_draw: &'a LevelDraw, drawn: &WorldDrawn) -> impl Fn([f32; 3]) -> bool + 'a {
    let eye = drawn.view_to_map.map(|m| [m[12], m[13], m[14]]);
    let doors: Vec<usize> = (0..sim.doors.len())
        .filter(|&d| !sim.door_gone(d) && level_draw.see_through.get(d).copied().unwrap_or(false) && drawn.shows_in(&sim.doors[d].rooms))
        .collect();
    move |p| eye.is_some_and(|e| doors.iter().any(|&d| {
        level_draw.leaf_boxes.get(d).is_some_and(|&leaf| door::in_front_of_leaf(&sim.doors[d], sim.door_states[d].open, leaf, e, p))
    }))
}

/// Where a muzzle flash is in the map, from the model-view it was kept with
pub fn flash_place(spot: &crate::render::draw::FlashSpot, drawn: &WorldDrawn) -> Option<[f32; 3]> {
    let to_map = drawn.view_to_map?;
    let apply = |m: &[f32; 16], p: [f32; 3]| -> [f32; 3] { std::array::from_fn(|r| m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]) };
    Some(apply(&to_map, apply(&spot.matrix, spot.muzzle)))
}

/// Above this a seen-through leaf's texel is solid (the paper doors' frame is 15 of 15)
pub(crate) const BLEND_ALPHA: f32 = 0.02;
pub(crate) const SOLID_ALPHA: f32 = 0.99;

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::map;

    #[test]
    fn the_world_pass_restores_the_ordinary_depth_comparison() {
        if crate::render::window::no_display() {
            return;
        }
        let args = Args { dump: true, ..Args::default() };
        let _one = crate::render::window::one_window_at_a_time();
        let (_glfw, _window, _events) = crate::render::window::open(&args);
        unsafe { glDepthFunc(GL_LEQUAL) };
        begin_world_depth();
        let mut function = 0;
        unsafe { glGetIntegerv(GL_DEPTH_FUNC, &mut function) };
        assert_eq!(function, GL_LESS as i32);
    }

    // A sprite blends once where a room is drawn again: its depth pass lies a layer nearer than
    // its color pass; other faces are drawn once, with no depth-only pass
    #[test]
    fn a_soft_sprite_leaves_its_depth_nearer_than_it_blends() {
        let [color, depth] = sprite_passes(0, true);
        let (color, depth) = (color.unwrap(), depth.unwrap());
        assert!(color.1 && !depth.1);
        assert!(depth.0 >= color.0 + 1.0, "{depth:?} {color:?}");
        assert_eq!(sprite_passes(1, false), [Some((1.0, true)), None]);
    }

    /// Where each of `calls` first comes in the frame's drawing (main.rs), after the world pass
    fn order(calls: &[&str]) -> Vec<usize> {
        let frame = include_str!("../main.rs");
        let start = frame.find("let drawn = draw_world(").expect("the world pass");
        let mut at = start;
        calls.iter().map(|c| {
            let i = frame[at..].find(c).unwrap_or_else(|| panic!("{c} not drawn after what comes before it")) + at;
            at = i + c.len();
            i
        }).collect()
    }

    // A leaf seen through comes after everything that can be behind it (the characters, marks,
    // panes, casings, muzzle flashes, objects), and its holes, the effects and flashes in front of
    // it come after it
    // EP02's alley: the open ground belongs to room 51, and its floor to 52, which is the room the
    // player's view is drawn from. A terrorist standing in the alley is held by room 51 alone, so a
    // check of the rooms holding him left him out of the picture while he stood in plain view.
    #[test]
    fn a_character_on_the_floor_of_a_drawn_room_shows_whatever_room_holds_him() {
        let path = std::path::Path::new("data/map/ep02/ep02.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let level = std::rc::Rc::new(map::read(path).expect("the level loads"));
        let world = rogue_reborn::collision::CollisionWorld::from_map(&level, rogue_reborn::collision::Params::default());
        let config = sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let sim = sim::Sim::new(level.clone(), world, config, None, Vec::new());
        let drawn = WorldDrawn { view_to_map: None, visible_rooms: vec![52, 102], eye_rooms: Vec::new(), drawn_rooms: Vec::new(), plan_empty: false, fog: None, eye_fogged: false, fog_rooms: Vec::new() };
        let alley = [30684.0, 32767.0, 33421.0];
        assert!(drawn.shows(&sim, &level, alley));
        // A room none of whose floor or volumes is drawn still stays out
        let elsewhere = WorldDrawn { visible_rooms: vec![102], ..drawn };
        assert!(!elsewhere.shows(&sim, &level, alley));
    }

    #[test]
    fn in_night_vision_the_fog_stays_at_the_days_distances_and_is_black() {
        let day = Some(([0.4, 0.5, 0.6], 500.0, 4000.0));
        assert_eq!(fog_for(day, true, false, 0.5), Some(([0.4, 0.5, 0.6], 250.0, 2000.0)));
        assert_eq!(fog_for(day, true, true, 0.5), Some(([0.0; 3], 250.0, 2000.0)));
        assert_eq!(fog_for(None, true, true, 1.0), None, "a mission without fog gets none");
        assert_eq!(fog_for(day, false, true, 1.0), None, "the setting off: no black fog either");
    }

    #[test]
    fn a_paper_leaf_is_drawn_after_what_is_behind_it_and_before_what_is_in_front() {
        let calls = [
            "draw_characters(",
            "draw_marks(",
            "draw_panes(",
            "draw_casings(",
            "draw_flashes(&assets, textured, &mut out, &|s| !flash_in_front(s))",
            "gadgets::draw_world(",
            "draw_see_through_leaves(",
            "draw_door_holes(",
            "draw_front_effects(",
            "draw_flashes(&assets, textured, &mut out, &|_| true)",
        ];
        let at = order(&calls);
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
    }
}
