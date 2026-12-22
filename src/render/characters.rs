//! Drawing the characters: those at the spawn points, the other players, the player's own body,
//! the dead, and the grenades in the air.

use std::collections::HashMap;
use rogue_reborn::{blastlight, body, equipment, casings, combat, crp, map, motion, sim};
use rogue_reborn::lighting::CharacterLight;
use rogue_reborn::net::animation::Doing;
use rogue_reborn::net::client::{Frame, Seen};
use rogue_reborn::sim::characters::{Characters, Npc, Rig};
use rogue_reborn::sim::movement::{Movement, Reloading};
use rogue_reborn::sim::peek::Peek;
use crate::args::Args;
use crate::opengl::*;
use crate::player::{BodyKey, BodyState};
use crate::render::assets::{Assets, Uniform};
use crate::render::shadows::{Lamp, Shadows};
use crate::render::draw::{CharacterArrays, FlashSpot, WeaponDraw, draw_character, draw_weapon, draw_wounds};
use crate::render::world::WorldDrawn;
use crate::scene::{NPC_OWNERS, Scene};
use crate::session::Session;
use crate::state::{Timing, Toggles};
use crate::view::PlayerView;

// What the frame's drawing notes as it goes, for the passes after it: where the muzzle flashes
// are and where the guns of those that fired are, and the dice for the flashes' pictures
pub struct FrameOutput {
    pub flash_spots: Vec<FlashSpot>,
    pub casing_spots: Vec<(usize, casings::Ejector, [f32; 16])>,
    /// What the frame drew, for the test run's behaviour checks
    pub drawn: rogue_reborn::drawn::Drawn,
    /// The feet of the men posed this frame, for the footprints they leave (see render/footprints.rs)
    pub feet: Vec<FootSample>,
    flash_rng: u64,
}

/// A man's feet this frame: his key (as the footprints tell men apart), and for each foot, left then
/// right, its height over his floor and where it is in the level's space
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FootSample {
    pub key: u32,
    pub height: [f32; 2],
    pub at: [[f32; 3]; 2],
}

impl FrameOutput {
    pub fn new() -> FrameOutput {
        FrameOutput { flash_spots: Vec::new(), casing_spots: Vec::new(), drawn: Default::default(), feet: Vec::new(), flash_rng: 0x9E37_79B9_7F4A_7C15u64 }
    }

    pub fn flash_roll(&mut self) -> f32 {
        let x = rogue_reborn::util::next_rng(&mut self.flash_rng);
        (x >> 40) as f32 / (1u64 << 24) as f32
    }
}

// What the characters' drawing reads besides the scene and the view
pub struct CharacterPass<'a> {
    pub args: &'a Args,
    pub assets: &'a Assets,
    pub level: &'a map::Map,
    pub sim: &'a sim::Sim,
    pub session: &'a Session,
    pub toggles: &'a Toggles,
    pub timing: &'a Timing,
    pub drawn: &'a WorldDrawn,
    pub frame: Option<&'a Frame>,
    pub me: usize,
    pub game_time: f32,
    pub step_dt: f32,
    pub npc_actor: &'a [Option<usize>],
    pub player_flash: &'a [bool],
    pub npc_flash: &'a [bool],
    pub watched_body: Option<usize>,
    pub draw_feet: [f32; 3],
    pub player_ejector: Option<&'a casings::Ejector>,
}

// What the pass draws with: its reads, the blasts that light characters, and the rounds fired
struct Stage<'a> {
    pass: &'a CharacterPass<'a>,
    // The gunshot wounds on the characters' bodies
    wounds: &'a rogue_reborn::wound::Wounds,
    blast_lights: &'a [blastlight::BlastLight],
    casing_pending: &'a HashMap<usize, u32>,
    shadows: &'a Shadows,
}

// The keys of the characters' lights: a player's is its slot, and the rest start here, so that no
// two characters share a fade
const NPC_LIGHTS: u32 = 1000;
const CORPSE_LIGHTS: u32 = 2000;
const GHOST_LIGHTS: u32 = 3000;

fn owner_key(slot: usize) -> u32 {
    GHOST_LIGHTS + slot as u32
}

// What one posed body is doing, as `Stage::draw_body` draws it
// `reloading` is the reload they are in the middle of, if any: its motion and frame
// follow its progress, on the beats of its sound. `firing` says the gun is firing,
// which the arms show whatever the legs do. `crouched` kneels the body for what is
// done in place, and a change of stance plays crouching down or standing up. `flinch`
// is a wound's flinch, its frame and when it began. It takes the whole body standing
// in place and the upper body walking. `hip_turn` is how far the hips would turn
// toward a side step (see `movement::hip_turn`). `peek` takes the whole body while it
// lasts, except that a held lean that walks keeps the legs' cycle.
struct BodyDraw<'a> {
    side: Option<sim::Side>,
    movement: Movement,
    frame: f32,
    feet: [f32; 3],
    yaw_deg: f32,
    scale: [f32; 3],
    face: Option<u32>,
    hand: Option<&'a Option<WeaponDraw>>,
    grenade: bool,
    flash: bool,
    owner: usize,
    reloading: Option<Reloading>,
    firing: bool,
    crouched: bool,
    limp: bool,
    hip_turn: f32,
    flinch: Option<(&'a motion::Motion, f32, f32)>,
    peek: Option<Peek>,
    /// Posed and followed but not drawn: the man whose eyes the view is, or the player in first person
    hidden: bool,
}

/// The light of the room at `room_at`, weighed at `weigh_at`, in the level's space
pub fn room_light(lighting: &rogue_reborn::lighting::Lighting, level: &map::Map, visibility: &rogue_reborn::visibility::Visibility, room_at: [f32; 3], weigh_at: [f32; 3]) -> CharacterLight {
    let room = level.rooms.locate(room_at, None).and_then(|i| visibility.number_of(i));
    lighting.character(room, weigh_at)
}

/// The light on a character standing at `feet`: its room is found just above the floor, and
/// the light is weighed at the chest
#[cfg_attr(not(feature = "viewmodel"), allow(dead_code))]
pub fn standing_light(lighting: &rogue_reborn::lighting::Lighting, level: &map::Map, visibility: &rogue_reborn::visibility::Visibility, feet: [f32; 3]) -> CharacterLight {
    room_light(lighting, level, visibility, [feet[0], feet[1] + 10.0, feet[2]], [feet[0], feet[1] + 100.0, feet[2]])
}

/// What a player on `side` is drawn with: their side's uniform, or else the players' model
pub(crate) fn dress<'a>(side: Option<sim::Side>, sides: &'a [Option<Uniform>], model: &'a crp::Crp, arrays: &'a CharacterArrays,
             textures: &'a [Option<u32>], skin: Option<&'a crp::Skin>) -> (&'a crp::Crp, &'a CharacterArrays, &'a [Option<u32>], Option<&'a crp::Skin>) {
    match side.and_then(|s| sides.get(s.index())).and_then(Option::as_ref) {
        Some(u) => (&u.model, &u.arrays, &u.textures, Some(&u.skin)),
        None => (model, arrays, textures, skin),
    }
}

/// The plan's uniform the player in `slot` wears, as drawn: its body's index, model, corners,
/// textures and rig. None for a player the plan does not dress.
pub(crate) fn worn<'a>(chars: &'a Characters, assets: &'a Assets, slot: usize) -> Option<(usize, &'a crp::Crp, &'a CharacterArrays, &'a [Option<u32>], &'a Rig)> {
    let &b = chars.worn.get(&slot)?;
    let body = chars.bodies.get(b)?;
    let (arrays, textures) = assets.body_draws.get(b)?;
    Some((b, &body.model, arrays, textures.as_slice(), body.rig.as_ref()?))
}

/// A pose of the players' skeleton `players` made again on another one, `own`, a uniform's of
/// another build: the same rotations, the hips raised or lowered by the difference of their
/// heights so the feet stay on the floor. The pose comes back twice: in `own`'s order of bones,
/// for its skin, and in `players`' order, for what holds the gun and casts the shadow.
fn pose_on(own: &rogue_reborn::skeleton::Skeleton, players: &rogue_reborn::skeleton::Skeleton, root_y: f32, rotations: &[[f32; 4]]) -> (Vec<rogue_reborn::skeleton::Transform>, Vec<rogue_reborn::skeleton::Transform>) {
    let hips = |s: &rogue_reborn::skeleton::Skeleton| s.bones.iter().find(|b| b.parent.is_none()).map_or(0.0, |b| b.bind_pos[1]);
    let posed = own.pose([0.0, root_y + hips(own) - hips(players), 0.0], rotations);
    let fallback = players.pose([0.0, root_y, 0.0], rotations);
    let mapped = players.bones.iter().enumerate()
        .map(|(i, b)| own.bones.iter().position(|o| o.name == b.name).map_or(fallback[i], |o| posed[o]))
        .collect();
    (posed, mapped)
}

/// The face and build of the player in `slot`: the plan's actor for them, or else one of the
/// actors dealt out in turn
fn look_of(assets: &Assets, slot: usize) -> ((Option<u32>, Option<u32>), [f32; 3]) {
    match assets.player_looks.get(&slot) {
        Some(l) => (l.face, l.scale),
        None => {
            let n = assets.actors.len().max(1);
            (assets.face_textures.get(slot % n).copied().unwrap_or((None, None)), assets.actors.get(slot % n).map_or([1.0; 3], |a| a.scale))
        }
    }
}

/// The flinch a living player's latest wound plays at `now`, while it lasts
fn flinch_at<'a>(chars: &'a Characters, p: &sim::PlayerState, now: f32) -> Option<(&'a motion::Motion, f32, f32)> {
    let hit = p.hit.filter(|_| p.respawn_at.is_none())?;
    motion_at(chars, hit.motion, hit.start, now)
}

fn motion_at<'a>(chars: &'a Characters, name: &str, began: f32, now: f32) -> Option<(&'a motion::Motion, f32, f32)> {
    let m = chars.motions.get(name)?;
    let frame = (now - began) * 30.0;
    (0.0..m.frames as f32).contains(&frame).then_some((m, frame, began))
}

/// The least light a grenade in the air is drawn in
pub const FLIGHT_LIGHT_MIN: f32 = 0.85;

/// The whole-body motion a player climbing plays. On a ladder it is the climbing cycle, `cl_up` or
/// `cl_dn`, at the frame that matches how high the feet are (the original's cycle travels
/// `ladder::UNITS_PER_FRAME` a frame), so the hands and feet go as far as the body does
fn climb_at<'a>(chars: &'a Characters, p: &sim::PlayerState, now: f32) -> Option<(&'a motion::Motion, f32, f32)> {
    // A climb onto a ledge plays the motion of its band, at the frame the climb is at
    if let Some((c, l)) = p.climbing.and_then(|c| c.ledge.map(|l| (c, l))) {
        let m = chars.motions.get(l.band.motion())?;
        return Some((m, l.frame().min(m.frames.max(1) as f32 - 1.0), c.start));
    }
    let on = p.ladder.filter(|on| rogue_reborn::ladder::climbing_pose(on.phase, now))?;
    let m = chars.motions.get(if on.going_up { "cl_up" } else { "cl_dn" })?;
    let frame = rogue_reborn::ladder::climb_frame(p.player.pos[1], on.going_up, m.frames.max(1) as f32);
    Some((m, frame, if on.going_up { 0.0 } else { 1.0 }))
}

/// The yaw (as the body is drawn: the look's, negated) of a body on a ladder: turned toward the
/// ladder's face as it mounts, whichever way it looks, and back as it steps off
fn ladder_yaw(sim: &sim::Sim, p: &sim::PlayerState, yaw_deg: f32, now: f32) -> f32 {
    let Some((on, l)) = p.ladder.and_then(|on| sim.ladders.get(on.index).map(|l| (on, l))) else { return yaw_deg };
    rogue_reborn::ladder::blend_yaw(yaw_deg, -rogue_reborn::ladder::face_yaw(l.out), rogue_reborn::ladder::engaged(on.phase, now))
}

// A flashing gun lights its shooter. With no falloff only the direction matters, so the
// light sits ahead of the chest, at gun height, in the character's own space.
fn flashing(lit: Option<CharacterLight>, on: bool) -> Option<CharacterLight> {
    lit.map(|l| if on { l.with_muzzle([0.0, 100.0, 60.0]) } else { l })
}

fn tint(lit: &Option<CharacterLight>) -> [f32; 3] {
    lit.as_ref().map_or([1.0; 3], |l| l.tint)
}

impl Stage<'_> {
    // A character shows only when a room it is in is drawn
    // and when it does, the fog is set for where it stands (see `WorldDrawn::fog_at`)
    fn shown(&self, feet: [f32; 3]) -> bool {
        let shows = self.pass.drawn.shows(self.pass.sim, self.pass.level, feet);
        if shows {
            self.pass.drawn.fog_at(self.pass.sim, self.pass.level, feet);
        }
        shows
    }

    // The light of a blast on a character standing at `feet`: nothing when there is none
    fn glow_on(&self, feet: [f32; 3]) -> [f32; 3] {
        // Night vision draws everything fullbright: no light is added or taken
        if self.pass.toggles.night {
            return [0.0; 3];
        }
        let sim = self.pass.sim;
        let mut sum = [0.0f32; 3];
        let chest = [feet[0], feet[1] + 100.0, feet[2]];
        let blocked = |from: [f32; 3], to: [f32; 3]| {
            let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
            let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            dist > 10.0 && sim.world.raycast(from, [d[0] / dist, d[1] / dist, d[2] / dist], dist - 10.0).is_some()
        };
        for l in self.blast_lights {
            let g = l.glow_at(chest, &blocked);
            for k in 0..3 {
                sum[k] += g[k];
            }
        }
        sum
    }

    // The level's light on a character standing at `feet`, turned `yaw` and scaled, in its own
    // space: its room's ambient light and strongest lights. None with --flat-light.
    fn lit_at(&self, key: u32, feet: [f32; 3], yaw: f32, scale: [f32; 3]) -> Option<CharacterLight> {
        self.lit_from(key, feet, feet, yaw, scale)
    }

    // The light of the room at `room_at`, on a character at `feet`: a climber takes the room at the
    // ladder's foot all the way up, as the rooms of a ladder up a wall overlap and the light would
    // jump at each change of room
    fn lit_from(&self, key: u32, room_at: [f32; 3], feet: [f32; 3], yaw: f32, scale: [f32; 3]) -> Option<CharacterLight> {
        // Night vision is fullbright: no room light on anyone in it, so none darkens them
        if self.pass.toggles.night {
            return None;
        }
        let lighting = self.pass.session.lighting.as_ref()?;
        let room = self.pass.level.rooms.locate([room_at[0], room_at[1] + 10.0, room_at[2]], None).and_then(|i| self.pass.sim.visibility.number_of(i));
        Some(lighting.character_keyed(key, room, [feet[0], feet[1] + 100.0, feet[2]]).local(feet, yaw, scale))
    }

    // The foot shadow under the character `key`, whose skeleton is posed as `pose` (in its own
    // space), standing at `feet`, turned `yaw` and scaled. It is drawn in the level's space, so
    // outside the character's own matrix, and from the character's first light. It is the
    // `character_shadows` setting's.
    fn shadow(&self, key: u32, skeleton: &rogue_reborn::skeleton::Skeleton, pose: &[rogue_reborn::skeleton::Transform], feet: [f32; 3], yaw: f32, scale: [f32; 3], lit: Option<&CharacterLight>) {
        let CharacterPass { toggles, sim, step_dt, .. } = *self.pass;
        if !toggles.character_shadows || !toggles.textured || toggles.night {
            return;
        }
        let bone = |name: &str| skeleton.bones.iter().position(|b| b.name == name).and_then(|i| pose.get(i)).map(|t| t.pos);
        let (Some(left), Some(right), Some(upper)) = (bone("LeftFoot"), bone("RightFoot"), bone("Chest")) else { return };
        let (s, c) = yaw.to_radians().sin_cos();
        // glRotatef(yaw, 0, 1, 0) after glScalef: x' = x c + z s, z' = -x s + z c
        let world = |p: [f32; 3]| {
            let p = [p[0] * scale[0], p[1] * scale[1], p[2] * scale[2]];
            [feet[0] + p[0] * c + p[2] * s, feet[1] + p[1], feet[2] - p[0] * s + p[2] * c]
        };
        let on_floor = |p: [f32; 3]| {
            let w = world(p);
            [w[0], sim.world.ground_at(w[0], w[2], feet[1] + 60.0).unwrap_or(feet[1]), w[2]]
        };
        let lamp = lit.and_then(|l| l.first_light).map(|(position, range)| Lamp { position, range });
        self.shadows.draw(key, [on_floor(left), on_floor(right)], world(upper), lamp, step_dt);
    }

    // Where the feet of the character `key`, posed as `pose` in its skeleton's space and standing at
    // `feet`, turned `yaw` and scaled, are: for the footprints
    fn note_feet(&self, key: u32, skeleton: &rogue_reborn::skeleton::Skeleton, pose: &[rogue_reborn::skeleton::Transform], feet: [f32; 3], yaw: f32, scale: [f32; 3], out: &mut FrameOutput) {
        let bone = |name: &str| skeleton.bones.iter().position(|b| b.name == name).and_then(|i| pose.get(i)).map(|t| t.pos);
        let (Some(left), Some(right)) = (bone("LeftFoot"), bone("RightFoot")) else { return };
        let (s, c) = yaw.to_radians().sin_cos();
        let world = |p: [f32; 3]| {
            let p = [p[0] * scale[0], p[1] * scale[1], p[2] * scale[2]];
            [feet[0] + p[0] * c + p[2] * s, feet[1] + p[1], feet[2] - p[0] * s + p[2] * c]
        };
        out.feet.push(FootSample { key, height: [left[1] * scale[1], right[1] * scale[1]], at: [world(left), world(right)] });
    }

    fn note_flash(&self, wd: &WeaponDraw, out: &mut FrameOutput) {
        let roll = out.flash_roll();
        out.flash_spots.push(FlashSpot::here(wd, roll));
    }

    fn note_casings(&self, owner: usize, ejector: &casings::Ejector, out: &mut FrameOutput) {
        if self.casing_pending.contains_key(&owner) {
            let mut matrix = [0f32; 16];
            unsafe { glGetFloatv(GL_MODELVIEW_MATRIX, matrix.as_mut_ptr()) };
            out.casing_spots.push((owner, *ejector, matrix));
        }
    }

    // Characters at the spawn points, posed for what they are doing
    fn draw_npcs(&self, out: &mut FrameOutput) {
        let CharacterPass { args, assets, sim, toggles, timing, frame, game_time, npc_actor, npc_flash, .. } = *self.pass;
        let Some(chars) = &sim.characters else { return };
        unsafe {
            let c = &chars.model;
            glDisable(GL_TEXTURE_2D);
            let clock = if timing.fixed_step { game_time as f32 } else { timing.start_time.elapsed().as_secs_f32() };
            for (i, spot) in sim.npcs.iter().enumerate() {
                let mut moved;
                let spot = match frame.and_then(|v| v.npcs.get(i)) {
                    Some(&(pos, yaw)) => {
                        moved = spot.clone();
                        (moved.pos[0], moved.pos[2], moved.yaw) = (pos[0], pos[2], yaw);
                        // The clip of the same displayed moment as the place (the hit test stays at the server's newest time)
                        moved.legs = frame.and_then(|v| v.legs.get(i).copied()).flatten();
                        &moved
                    }
                    None => spot,
                };
                out.drawn.candidate(sim, self.pass.me, NPC_LIGHTS + i as u32, [spot.pos[0], spot.floor, spot.pos[2]]);
                if !self.shown([spot.pos[0], spot.floor, spot.pos[2]]) {
                    continue;
                }
                out.drawn.character(NPC_LIGHTS + i as u32);
                let idle = args.anim_frame.unwrap_or_else(|| game_time * args.anim_fps.unwrap_or(30.0) + spot.stagger * 9.0);
                let (model, arrays, textures) = match spot.body.and_then(|b| chars.bodies.get(b).zip(assets.body_draws.get(b))) {
                    Some((b, (arrays, textures))) => (&b.model, arrays, textures.as_slice()),
                    None => (c, &assets.character_arrays, assets.part_textures.as_slice()),
                };
                let bones = chars.bones(spot, game_time, sim.fall_clock(), idle);
                let (posed, turns) = match (&bones, chars.body(spot).1) {
                    (Some(bones), Some(rig)) => (rig.skin.apply(bones), rig.skin.turns(bones)),
                    (None, Some(_)) => (model.vertices.clone(), Vec::new()),
                    (_, None) => (Vec::new(), Vec::new()),
                };
                let verts: &[[f32; 3]] = if posed.is_empty() { &model.vertices } else { &posed };
                let y = if posed.is_empty() { spot.pos[1] } else { spot.floor };
                glPushMatrix();
                glTranslatef(spot.pos[0], y, spot.pos[2]);
                glRotatef(spot.yaw, 0.0, 1.0, 0.0);
                glScalef(spot.scale[0], spot.scale[1], spot.scale[2]);
                // Eyes shut for 0.15 s every 4 s, staggered per model; the dead keep them shut
                let blinking = args.eyes_closed || spot.health.is_dead()
                    || (toggles.blink_enabled && (clock + spot.stagger) % 4.0 < 0.15);
                let face = npc_actor[i].map(|a| assets.face_textures[a]).and_then(|(main, blink)| {
                    if blinking { blink.or(main) } else { main }
                });
                let held = spot.weapon.and_then(|w| assets.held_draws.get(w)).and_then(Option::as_ref);
                let glowing = npc_flash.get(i).copied().unwrap_or(false) && held.is_some_and(|w| w.flash_scale > 0.0) && !spot.health.is_dead();
                let lit = flashing(self.lit_at(NPC_LIGHTS + i as u32, [spot.pos[0], y, spot.pos[2]], spot.yaw, spot.scale), glowing && toggles.dynamic_blast_light);
                draw_character(model, arrays, verts, &turns, textures, face, toggles.textured, self.glow_on([spot.pos[0], y, spot.pos[2]]), lit.as_ref());
                // The gunshot wounds on the body, with blood on
                if let (true, true, Some(tex)) = (toggles.textured, toggles.blood, assets.wound_tex) {
                    draw_wounds(model, arrays, verts, self.wounds.of(i), tex, lit.is_some());
                }
                // Their weapon in the right hand, as the players hold theirs, or on the
                // floor once they have dropped it dying
                if let (Some(bones), Some(wd), Some((hand, off))) = (&bones, held, &assets.weapon_attach) {
                    glPushMatrix();
                    let lying = match chars.dropped_weapon(spot, game_time, sim.fall_clock(), *hand, off) {
                        Some(lying) => {
                            glMultMatrixf(lying.as_ptr());
                            true
                        }
                        None => {
                            glMultMatrixf(bones[*hand].matrix().as_ptr());
                            glMultMatrixf(off.matrix().as_ptr());
                            false
                        }
                    };
                    draw_weapon(wd, toggles.textured, tint(&lit));
                    if !lying && npc_flash.get(i).copied().unwrap_or(false) {
                        self.note_flash(wd, out);
                    }
                    if let (false, Some(e)) = (lying, spot.weapon.and_then(|w| assets.held_ejectors.get(w)).and_then(Option::as_ref)) {
                        self.note_casings(NPC_OWNERS + i, e, out);
                    }
                    glPopMatrix();
                }
                glPopMatrix();
                // The dead have no shadow
                if let (Some(bones), Some(rig), false) = (&bones, chars.body(spot).1, spot.health.is_dead()) {
                    self.shadow(NPC_LIGHTS + i as u32, &rig.skeleton, bones, [spot.pos[0], y, spot.pos[2]], spot.yaw, spot.scale, lit.as_ref());
                    self.note_feet(NPC_LIGHTS + i as u32, &rig.skeleton, bones, [spot.pos[0], y, spot.pos[2]], spot.yaw, spot.scale, out);
                }
            }
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    // How a posed body is drawn, for the other players and for the player's own
    // `body` is what the drawing remembers of this body from frame to frame.
    fn draw_body(&self, chars: &Characters, d: BodyDraw, body: &mut BodyState, out: &mut FrameOutput) -> bool {
        let CharacterPass { assets, toggles, game_time, player_ejector, sim, .. } = *self.pass;
        let BodyDraw { side, movement, frame, feet, yaw_deg, scale, face, hand, grenade, flash, owner, reloading, firing, crouched, limp, hip_turn, flinch, peek, hidden } = d;
        if !hidden {
            out.drawn.character(owner_key(owner));
        }
        // Each player's gun ejects its own casings
        let player_ejector = match sim.players.get(owner).filter(|_| owner < crate::scene::NPC_OWNERS).and_then(|p| p.arms.weapon()).and_then(|w| assets.carried.get(&w.model)) {
            Some(c) => c.ejector.as_ref(),
            None => player_ejector,
        };
        let Some(Rig { skeleton: skel, skin }) = &chars.rig else { return false };
        let flinch = flinch.or_else(|| {
            let player = sim.players.get(owner).filter(|p| p.ai_played && movement == Movement::Idle)?;
            let (name, began) = player.room_look?;
            motion_at(chars, name, began, game_time)
        });
        let moving = assets.player_motions.moving(movement);
        // Crouching down or standing up plays in place, at its own pace; moving cuts it short
        let since = body.since_stance_change(crouched, game_time);
        let changing = since.filter(|_| !moving)
            .and_then(|t| assets.player_motions.stance_change(crouched).map(|m| (m, t * 30.0)))
            .filter(|(m, f)| *f < m.frames.saturating_sub(1) as f32);
        // Standing in place, the feet step round once the body has turned far enough
        let shuffle = body.shuffle(yaw_deg, !moving && changing.is_none(), game_time)
            .and_then(|at| assets.player_motions.turn(crouched).map(|m| (m, (game_time - at) * 30.0, at)))
            .filter(|(m, f, _)| *f < m.frames.saturating_sub(1) as f32);
        let turn = body.turn_hips(if moving { hip_turn } else { 0.0 }, game_time);
        let doing = body::Doing {
            movement, frame, crouched, limp, reloading, firing, flinch: flinch.map(|(m, f, _)| (m, f)), peek, hip_turn: turn,
            changing, shuffle: shuffle.map(|(m, f, _)| (m, f)), clock: game_time,
        };
        let Some(body::Pose { mut root, rotations: mut rots, aiming, peeking, shuffling }) = body::pose(&assets.player_motions, skel, &doing) else { return false };
        // Raising the gun to fire is a cut, as in the original, so the first shots never
        // leave a gun still on its way up. Once firing, the legs still ease.
        let raising = aiming && !body.fade.key().is_some_and(|k| k.aiming);
        let ease = if raising { 0.0 } else { motion::CROSSFADE_SECONDS };
        let key = BodyKey { movement, reload: reloading.map(|r| r.empty), aiming, crouched, changing: changing.is_some(), flinch: flinch.map(|f| f.2.to_bits()), shuffle: shuffle.filter(|_| shuffling).map(|s| s.2.to_bits()), peek: peeking };
        body.fade.apply(key, game_time, ease, &mut root, &mut rots);
        let (model, arrays, textures, worn_skin, own_pose, pose) = match worn(chars, assets, owner) {
            // The plan's uniform, posed on its own skeleton
            Some((_, model, arrays, textures, rig)) => {
                let (own, mapped) = pose_on(&rig.skeleton, skel, root[1], &rots);
                (model, arrays, textures, Some(&rig.skin), Some(own), mapped)
            }
            None => {
                let (model, arrays, textures, worn) = dress(side, &assets.side_dress, &chars.model, &assets.character_arrays, &assets.part_textures, Some(skin));
                (model, arrays, textures, worn, None, skel.pose([0.0, root[1], 0.0], &rots))
            }
        };
        let skin_pose = own_pose.as_ref().unwrap_or(&pose);
        self.note_feet(owner_key(owner), skel, &pose, feet, yaw_deg, scale, out);
        if hidden {
            return true;
        }
        let verts = worn_skin.unwrap_or(skin).apply(skin_pose);
        let turns = worn_skin.unwrap_or(skin).turns(skin_pose);
        unsafe {
            glPushMatrix();
            glTranslatef(feet[0], feet[1], feet[2]);
            // The body faces where the player looks (model forward is +Z)
            glRotatef(yaw_deg, 0.0, 1.0, 0.0);
            glScalef(scale[0], scale[1], scale[2]);
            let glowing = flash && hand.and_then(Option::as_ref).is_some_and(|w| w.flash_scale > 0.0);
            let room_at = sim.players.get(owner).filter(|_| owner < crate::scene::NPC_OWNERS).and_then(|p| p.ladder).and_then(|on| sim.ladders.get(on.index)).map_or(feet, |l| l.stand(l.bottom, 0.0));
            let lit = flashing(self.lit_from(owner as u32, room_at, feet, yaw_deg, scale), glowing && toggles.dynamic_blast_light);
            // The yaw it is drawn at, read from the matrix after every adjustment of it
            out.drawn.body_matrix(owner, &crate::render::seen::current_modelview());
            draw_character(model, arrays, &verts, &turns, textures, face, toggles.textured, self.glow_on(feet), lit.as_ref());
            // The gunshot wounds on the body, with blood on, as on a character's
            if let (true, true, Some(tex)) = (toggles.textured, toggles.blood, assets.wound_tex) {
                draw_wounds(model, arrays, &verts, self.wounds.of_player(owner), tex, lit.is_some());
            }
            // What bullets hit (B): the players' model posed alike, whatever the uniform,
            // outlined over it
            if toggles.show_hitboxes {
                let verts = skin.apply(&pose);
                glDisable(GL_TEXTURE_2D);
                glDisable(GL_DEPTH_TEST);
                glColor3f(1.0, 0.85, 0.0);
                glBegin(GL_LINES);
                for t in chars.model.parts.iter().flat_map(|p| &p.triangles) {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        let (a, b) = (verts[a as usize], verts[b as usize]);
                        glVertex3f(a[0], a[1], a[2]);
                        glVertex3f(b[0], b[1], b[2]);
                    }
                }
                glEnd();
                glEnable(GL_DEPTH_TEST);
                glColor4f(1.0, 1.0, 1.0, 1.0);
            }

            // The MP5K in the right hand, or a grenade until it is thrown
            if let (Some(Some(wd)), Some((hand, off))) = (hand, &assets.weapon_attach) {
                glPushMatrix();
                glMultMatrixf(pose[*hand].matrix().as_ptr());
                glMultMatrixf(off.matrix().as_ptr());
                if grenade {
                    glTranslatef(-wd.center[0], -wd.center[1], -wd.center[2]);
                }
                draw_weapon(wd, toggles.textured, tint(&lit));
                if flash {
                    self.note_flash(wd, out);
                }
                if let (false, Some(e)) = (grenade, player_ejector) {
                    self.note_casings(owner, e, out);
                }
                glPopMatrix();
            }
            glPopMatrix();
            glColor4f(1.0, 1.0, 1.0, 1.0);
            self.shadow(owner as u32, skel, &pose, feet, yaw_deg, scale, lit.as_ref());
        }
        true
    }

    // The other players on the server, moving and handling their weapons as they are seen to
    fn draw_others(&self, remote_anim: &mut rogue_reborn::net::animation::Animators, bodies: &mut HashMap<usize, BodyState>, out: &mut FrameOutput) {
        let CharacterPass { args, assets, sim, toggles, frame: view, me, game_time, step_dt, player_flash, watched_body, .. } = *self.pass;
        let Some(chars) = &sim.characters else { return };
        unsafe {
            glDisable(GL_TEXTURE_2D);
            let others = view.map_or(&[][..], |v| &v.players[..]);
            // Alive or dead as the view has them, at the moment it shows, not as the newest snapshot says
            let view_time = view.map_or(game_time, |v| v.time);
            for &Seen { slot, feet: pos, look, dead, crouched, peek, .. } in others.iter().filter(|s| s.slot != me) {
                // The one watched, through whose eyes the view is, is posed (his feet leave prints) but not drawn
                let watched = Some(slot) == watched_body;
                if !watched {
                    out.drawn.candidate(sim, me, owner_key(slot), pos);
                }
                let p = &sim.players[slot];
                // A body on a ladder spans rooms that overlap outdoors (cl01's ladder is held by room 1 at its foot
                // and by 107 up the middle, and only 1 is drawn): it shows if any room it or the ladder's ends touch does
                let visible = watched || match p.ladder.and_then(|on| sim.ladders.get(on.index)) {
                    Some(l) => self.pass.drawn.shows_in(&l.climber_rooms(&sim.visibility, self.pass.level, pos)),
                    None => self.shown(pos),
                };
                let yaw = sim::dequantize(look.0);
                let (faces, scale) = look_of(assets, slot);
                let face = faces.0;
                if dead.is_none() {
                    let doing = Doing {
                        throwing: p.throw.map(|t| (game_time - t.start) / sim::THROW_SECONDS),
                        reloading: p.reloading(game_time),
                        // The server sends others' trigger only while their gun has rounds
                        firing: p.gun_trigger || sim.zoom_shouldered(slot),
                        crouched,
                        wounds: p.wounds,
                        leg_wounds: p.leg_wounds,
                    };
                    let limp = p.leg_wounds > 0;
                    let frames = |m: Movement| assets.player_motions.get(m, doing.crouched, limp).map_or(1, |m| m.frames.max(1)) as f32;
                    let (movement, frame) = remote_anim.update(slot, pos, yaw, step_dt, doing, frames, args.speed_scale.unwrap_or(1.0), args.anim_scale.unwrap_or(1.0));
                    let climb = climb_at(chars, p, game_time);
                    // The climbing motion is the whole body's: never the legs of a run under it
                    let movement = if climb.is_some() { Movement::Idle } else { movement };
                    // On a ladder both hands are on it: the gun is stowed
                    let hand = if climb.is_some() { None } else if p.equipped_grenade { p.throw.is_none_or(|t| !t.thrown).then(|| assets.grenade_in_hand(p)) } else { Some(assets.draw_in_hand(p)) };
                    let flash = player_flash[slot] && climb.is_none();
                    // Hidden, the animation still follows them
                    let flinch = climb.or_else(|| flinch_at(chars, p, view_time));
                    let hip_turn = remote_anim.hip_turn(slot, yaw);
                    let body = BodyDraw {
                        side: p.side, movement, frame, feet: pos, yaw_deg: ladder_yaw(sim, p, -yaw, game_time), scale, face, hand, grenade: p.equipped_grenade, flash, owner: slot,
                        reloading: doing.reloading, firing: doing.firing, crouched: doing.crouched, limp, hip_turn, flinch, peek, hidden: watched,
                    };
                    if !visible || self.draw_body(chars, body, bodies.entry(slot).or_default(), out) || watched {
                        continue;
                    }
                } else {
                    // Dead, they are drawn where they fell, with the bodies
                    remote_anim.forget(slot);
                    bodies.remove(&slot);
                    continue;
                }
                if !visible || watched {
                    continue;
                }
                out.drawn.character(owner_key(slot));
                // Without the player animations: a character, idling where they are
                let ghost = Npc {
                    health: combat::Health::new(),
                    pos,
                    floor: pos[1],
                    yaw: -yaw,
                    scale: [1.0; 3],
                    stagger: slot as f32 * 0.73,
                    ..Npc::default()
                };
                let idle = game_time * 30.0 + ghost.stagger * 9.0;
                let ghost = Npc { body: worn(chars, assets, slot).map(|w| w.0), ..ghost };
                let (model, arrays, textures, skin) = match worn(chars, assets, slot) {
                    Some((_, model, arrays, textures, rig)) => (model, arrays, textures, Some(&rig.skin)),
                    None => dress(p.side, &assets.side_dress, &chars.model, &assets.character_arrays, &assets.part_textures, chars.rig.as_ref().map(|r| &r.skin)),
                };
                let (posed, turns) = chars.bones(&ghost, view_time, 1.0, idle).zip(skin).map(|(b, s)| (s.apply(&b), s.turns(&b))).unwrap_or_default();
                let verts: &[[f32; 3]] = if posed.is_empty() { &model.vertices } else { &posed };
                glPushMatrix();
                glTranslatef(ghost.pos[0], ghost.pos[1], ghost.pos[2]);
                glRotatef(ghost.yaw, 0.0, 1.0, 0.0);
                let lit = self.lit_at(owner_key(slot), ghost.pos, ghost.yaw, ghost.scale);
                draw_character(model, arrays, verts, &turns, textures, face, toggles.textured, self.glow_on(ghost.pos), lit.as_ref());
                if let (true, true, Some(tex)) = (toggles.textured, toggles.blood, assets.wound_tex) {
                    draw_wounds(model, arrays, verts, self.wounds.of_corpse(slot), tex, lit.is_some());
                }
                glPopMatrix();
            }
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    // The player's own body, shown in third person
    fn draw_own(&self, pview: &PlayerView, bodies: &mut HashMap<usize, BodyState>, out: &mut FrameOutput) {
        let CharacterPass { args, assets, sim, toggles, timing, me, game_time, player_flash, draw_feet, .. } = *self.pass;
        let Some(chars) = &sim.characters else { return };
        // In first person the body is posed all the same, for the prints its feet leave, but not drawn
        let hidden = !(toggles.first_person && toggles.third_person);
        let clock = if timing.fixed_step { game_time as f32 } else { timing.start_time.elapsed().as_secs_f32() };
        let blinking = args.eyes_closed || (toggles.blink_enabled && clock % 4.0 < 0.15);
        // The plan's operative's own face and build, else the first actor's
        let ((main, blink), scale) = match assets.player_looks.get(&me) {
            Some(l) => (l.face, l.scale),
            None => (assets.face_textures.first().copied().unwrap_or((None, None)), assets.actors.first().map_or([1.0; 3], |a| a.scale)),
        };
        let face = if blinking { blink.or(main) } else { main };
        let mine = &sim.players[me];
        let climb = climb_at(chars, mine, game_time);
        let hand = if climb.is_some() { None } else if mine.equipped_grenade { mine.throw.is_none_or(|t| !t.thrown).then(|| assets.grenade_in_hand(mine)) } else { Some(assets.draw_in_hand(mine)) };
        let flash = player_flash[me] && climb.is_none();
        if mine.respawn_at.is_none() {
            let flinch = climb.or_else(|| flinch_at(chars, mine, game_time));
            let body = BodyDraw {
                side: mine.side, movement: if climb.is_some() { Movement::Idle } else { pview.movement }, frame: pview.player_frame, feet: draw_feet, yaw_deg: ladder_yaw(sim, mine, -pview.camera.yaw, game_time), scale, face, hand,
                grenade: mine.equipped_grenade, flash, owner: me, reloading: mine.reloading(game_time), firing: sim.firing(me) || sim.zoom_shouldered(me), crouched: mine.player.crouched,
                limp: mine.leg_wounds > 0, hip_turn: pview.player_hip_turn, flinch, peek: mine.peek, hidden,
            };
            self.draw_body(chars, body, bodies.entry(me).or_default(), out);
        }
    }

    // The bodies of the players who died, falling where they did with the motion the
    // server picked, and lying there for as long as the fall plays or they wait to come back
    fn draw_corpses(&self, corpses: &mut HashMap<usize, (f32, Npc)>) {
        let CharacterPass { assets, sim, toggles, frame: view, me, game_time, .. } = *self.pass;
        let Some(chars) = &sim.characters else { return };
        for (slot, p) in sim.players.iter().enumerate().filter(|(_, p)| p.active) {
            if let (Some(_), Some(hit)) = (p.respawn_at, p.hit) {
                // Where the game has the body now: its fall is held off the walls as it plays
                if let Some(body) = fallen_body(sim, assets, slot) {
                    corpses.insert(slot, (hit.start, Npc { body: None, ..body }));
                }
            }
        }
        let view_time = view.map_or(game_time, |v| v.time);
        // The others as the view shows them
        let now_for = |slot: usize| if slot == me { game_time } else { view_time };
        // A body stays while its player is dead, and for a while after they come back
        corpses.retain(|&slot, (start, body)| {
            let combat::NpcState::Dead { motion, .. } = body.health.state else { return false };
            sim.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_some())
                || now_for(slot) - *start < sim::RESPAWN_SECONDS.max(chars.frames(motion) / 30.0)
        });
        unsafe {
            glDisable(GL_TEXTURE_2D);
            for (&slot, (start, body)) in corpses.iter() {
                // The player's own body only from outside it
                let now = now_for(slot);
                if (slot == me && !(toggles.first_person && toggles.third_person)) || now < *start || !self.shown(body.pos) {
                    continue;
                }
                let face = look_of(assets, slot).0.0;
                let side = sim.players.get(slot).and_then(|p| p.side);
                let (model, arrays, textures, skin) = match worn(chars, assets, slot) {
                    Some((_, model, arrays, textures, rig)) => (model, arrays, textures, Some(&rig.skin)),
                    None => dress(side, &assets.side_dress, &chars.model, &assets.character_arrays, &assets.part_textures, chars.rig.as_ref().map(|r| &r.skin)),
                };
                // Fallen in the plan's uniform, on its own skeleton
                let dressed = worn(chars, assets, slot).map(|w| Npc { body: Some(w.0), ..body.clone() });
                let (posed, turns) = chars.bones(dressed.as_ref().unwrap_or(body), now, 1.0, 0.0).zip(skin).map(|(b, s)| (s.apply(&b), s.turns(&b))).unwrap_or_default();
                let verts: &[[f32; 3]] = if posed.is_empty() { &model.vertices } else { &posed };
                glPushMatrix();
                glTranslatef(body.pos[0], body.pos[1], body.pos[2]);
                glRotatef(body.yaw, 0.0, 1.0, 0.0);
                glScalef(body.scale[0], body.scale[1], body.scale[2]);
                let lit = self.lit_at(CORPSE_LIGHTS + slot as u32, body.pos, body.yaw, body.scale);
                draw_character(model, arrays, verts, &turns, textures, face, toggles.textured, self.glow_on(body.pos), lit.as_ref());
                if let (true, true, Some(tex)) = (toggles.textured, toggles.blood, assets.wound_tex) {
                    draw_wounds(model, arrays, verts, self.wounds.of_player(slot), tex, lit.is_some());
                }
                glPopMatrix();
            }
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    // Grenades in the air
    fn draw_grenades(&self, out: &mut FrameOutput) {
        let CharacterPass { assets, sim, session, level, toggles, frame: view, .. } = *self.pass;
        let frag = equipment::GrenadeDef::frag().model;
        let flying: Vec<([f32; 3], f32, String)> = match view {
            // What kind it is, where this game's own sim has the same grenade in the air (a game with a
            // team draws from a frame of its own sim, and so lists them in the same order)
            Some(v) => v.grenades.iter().map(|&(_, pos, spin, kind)| (pos, spin, equipment::GrenadeDef::from_wire_kind(kind).model)).collect(),
            None => sim.thrown.iter().map(|t| (t.grenade.pos, t.grenade.spin, t.def.as_ref().map_or(frag.clone(), |d| d.model.clone()))).collect(),
        };
        unsafe {
            for (pos, spin, model) in flying {
                let Some(gd) = assets.grenade_model(&model) else { continue };
                out.drawn.grenade(pos);
                glPushMatrix();
                glTranslatef(pos[0], pos[1], pos[2]);
                glRotatef(spin, 1.0, 0.3, 0.0);
                // Model space (forward -Y, up +Z) turned so its length runs the way it spins
                // A night level's light on a grenade in the air is nearly black: it is kept at least
                // that bright, so that it can be followed
                let light = session.lighting.as_ref().filter(|_| !toggles.night).map_or([1.0; 3], |l| room_light(l, level, &sim.visibility, pos, pos).tint).map(|c| c.max(FLIGHT_LIGHT_MIN));
                // Grenades in the world are always the game's own models: addon models are for the first
                // person view only
                glTranslatef(-gd.center[0], -gd.center[1], -gd.center[2]);
                draw_weapon(gd, toggles.textured, light);
                glPopMatrix();
            }
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }
}

/// The body of player `slot`, who is down, as it falls and lies where they fell: the death motion
/// the hit picked, from when it began, in their uniform. None while they stand.
pub fn fallen_body(sim: &sim::Sim, assets: &Assets, slot: usize) -> Option<Npc> {
    // The game's own body, as it holds it off the walls, in the actor's size
    let scale = assets.actors.get(slot % assets.actors.len().max(1)).map_or([1.0; 3], |a| a.scale);
    Some(Npc { scale, stagger: 0.0, ..sim.fallen(slot)? })
}

/// Where the eye of player `slot`, who is down, is `now`, in map space: the head of their body as
/// it falls (see death_view.rs). None while they stand, or without the body's skeleton.
pub fn fallen_eye(sim: &sim::Sim, assets: &Assets, slot: usize, now: f32) -> Option<[f32; 3]> {
    let chars = sim.characters.as_ref()?;
    let body = fallen_body(sim, assets, slot)?;
    let skeleton = &chars.body(&body).1?.skeleton;
    let head = skeleton.bones.iter().position(|b| b.name == rogue_reborn::death_view::EYE_BONE)?;
    let bones = chars.bones(&body, now, 1.0, 0.0)?;
    Some(chars.placement(&body).to_world(bones.get(head)?.pos))
}

/// Draws the characters, the dead and the grenades in the air, noting into `out` where the
/// muzzle flashes and the casings' guns are
pub fn draw_characters(pass: &CharacterPass, pview: &PlayerView, scene: &mut Scene, out: &mut FrameOutput) {
    let Scene { blast_lights, casing_pending, bodies, remote_anim, corpses, shadows, wounds, .. } = scene;
    shadows.begin_frame();
    out.drawn.begin(Some(crate::render::seen::current_view()));
    // Without dynamic_blast_light a blast lights nothing: the original's flashes are sprites
    let blast_lights: &[blastlight::BlastLight] = if pass.toggles.dynamic_blast_light { blast_lights } else { &[] };
    let stage = Stage { pass, wounds, blast_lights, casing_pending, shadows };
    stage.draw_npcs(out);
    stage.draw_others(remote_anim, bodies, out);
    stage.draw_own(pview, bodies, out);
    stage.draw_corpses(corpses);
    stage.draw_grenades(out);
}
