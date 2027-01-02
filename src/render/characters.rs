//! Drawing the characters: those at the spawn points, the other players, the player's own body,
//! the dead, and the grenades in the air.

use std::collections::HashMap;
use rogue_reborn::sim::{idle, idle_life};
use rogue_reborn::work_anim::NPC_KEY;
use rogue_reborn::{blastlight, body, equipment, casings, combat, crp, motion, sim};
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
use crate::render::draw::{CharacterArrays, FlashSpot, WeaponDraw, draw_character, draw_weapon, draw_weapon_own, draw_wounds, draw_model_solid, file_shade};
use crate::render::world::WorldDrawn;
use crate::scene::{NPC_OWNERS, Scene};
use crate::session::Session;
use crate::state::{Timing, Toggles};
use crate::view::PlayerView;

/// A gun drawn this frame that owes casings: the gun and the right hand that holds it, each from
/// its own space to the view's, and the gun's muzzle
pub struct CasingSpot {
    pub owner: usize,
    pub ejector: casings::Ejector,
    pub gun: [f32; 16],
    pub hand: [f32; 16],
    pub muzzle: [f32; 3],
}

// What the frame's drawing notes as it goes, for the passes after it: where the muzzle flashes
// are and where the guns of those that fired are, and the dice for the flashes' pictures
pub struct FrameOutput {
    pub flash_spots: Vec<FlashSpot>,
    pub casing_spots: Vec<CasingSpot>,
    /// The muzzles that smoke: whose, the gun's matrix, and the muzzle in the gun
    pub smoke_spots: Vec<(usize, [f32; 16], [f32; 3])>,
    /// What the frame drew, for the test run's behaviour checks
    pub drawn: rogue_reborn::drawn::Drawn,
    /// The feet of the men posed this frame, for the footprints they leave (see render/footprints.rs)
    pub feet: Vec<FootSample>,
    /// Where a breath showed this frame, in the level's space
    pub breaths: Vec<[f32; 3]>,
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
        FrameOutput { flash_spots: Vec::new(), casing_spots: Vec::new(), smoke_spots: Vec::new(), drawn: Default::default(), feet: Vec::new(), breaths: Vec::new(), flash_rng: 0x9E37_79B9_7F4A_7C15u64 }
    }

    pub fn flash_roll(&mut self) -> f32 {
        let x = rogue_reborn::util::next_rng(&mut self.flash_rng);
        (x >> 40) as f32 / (1u64 << 24) as f32
    }
}

// A man as his breath is drawn: the skeleton his pose is of, the seed of his own breathing and where he stands
struct Breather<'a> {
    skeleton: &'a rogue_reborn::skeleton::Skeleton,
    seed: u64,
    feet: [f32; 3],
    yaw: f32,
    scale: [f32; 3],
}

// What the characters' drawing reads besides the scene and the view
pub struct CharacterPass<'a> {
    pub args: &'a Args,
    pub assets: &'a Assets,
    pub level: &'a dyn rogue_reborn::level::Level,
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
    /// The arms of the men at work, told from the sim
    pub work: &'a rogue_reborn::work_anim::WorkArms,
}

// What the pass draws with: its reads, the blasts that light characters, and the rounds fired
struct Stage<'a> {
    pass: &'a CharacterPass<'a>,
    // The gunshot wounds on the characters' bodies
    wounds: &'a rogue_reborn::wound::Wounds,
    blast_lights: &'a [blastlight::BlastLight],
    casing_pending: &'a HashMap<usize, u32>,
    muzzle_smoke: &'a HashMap<usize, u32>,
    shadows: &'a Shadows,
    // Where the camera is, and how many degrees across it sees, for which model of a character is drawn
    eye: [f32; 3],
    fov: f32,
}

// The keys of the characters' lights: a player's is its slot, and the rest start here, so that no
// two characters share a fade
const NPC_LIGHTS: u32 = 1000;
const CORPSE_LIGHTS: u32 = 2000;
const GHOST_LIGHTS: u32 = 3000;

fn owner_key(slot: usize) -> u32 {
    GHOST_LIGHTS + slot as u32
}

/// The place of the bone called `name` in a skeleton
fn bone_of(skel: &rogue_reborn::skeleton::Skeleton, name: &str) -> Option<usize> {
    skel.bones.iter().position(|b| b.name == name)
}

/// From a hand's wrist to where the grenade is in it, whose model has its middle at `middle`
unsafe fn to_palm(middle: [f32; 3]) {
    let [x, y, z] = rogue_reborn::body::GRENADE_IN_HAND;
    unsafe { glTranslatef(x - middle[0], y - middle[1], z - middle[2]) };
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
pub fn room_light(lighting: &rogue_reborn::lighting::Lighting, level: &dyn rogue_reborn::level::Level, visibility: &rogue_reborn::visibility::Visibility, room_at: [f32; 3], weigh_at: [f32; 3]) -> CharacterLight {
    let room = level.rooms().locate(room_at, None).and_then(|i| visibility.number_of(i));
    lighting.character(room, weigh_at)
}

/// The number of the room a thing standing at `feet` is in, found just above the floor
pub fn room_at(level: &dyn rogue_reborn::level::Level, visibility: &rogue_reborn::visibility::Visibility, feet: [f32; 3]) -> Option<u32> {
    level.rooms().locate([feet[0], feet[1] + 10.0, feet[2]], None).and_then(|i| visibility.number_of(i))
}

/// The light on a character standing at `feet`: its room is found just above the floor, and
/// the light is weighed at the chest
#[cfg_attr(not(feature = "viewmodel"), allow(dead_code))]
pub fn standing_light(lighting: &rogue_reborn::lighting::Lighting, level: &dyn rogue_reborn::level::Level, visibility: &rogue_reborn::visibility::Visibility, feet: [f32; 3]) -> CharacterLight {
    room_light(lighting, level, visibility, [feet[0], feet[1] + 10.0, feet[2]], [feet[0], feet[1] + 100.0, feet[2]])
}

/// The light on a man standing at `feet`, where no fade is kept for him: the first-person view's own gun
#[cfg_attr(not(feature = "viewmodel"), allow(dead_code))]
pub fn man_light(lighting: &rogue_reborn::lighting::Lighting, level: &dyn rogue_reborn::level::Level, sim: &sim::Sim, feet: [f32; 3]) -> CharacterLight {
    lighting.man(room_at(level, &sim.visibility, feet), feet, sim.world.params().radius)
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
    drawn_as(chars, assets, *chars.worn.get(&slot)?)
}

/// The body numbered `b` as drawn, as `worn` gives a player's
fn drawn_as<'a>(chars: &'a Characters, assets: &'a Assets, b: usize) -> Option<(usize, &'a crp::Crp, &'a CharacterArrays, &'a [Option<u32>], &'a Rig)> {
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
fn flinch_at<'a>(chars: &'a Characters, p: &sim::PlayerState, now: f32, clock: bool) -> Option<(&'a motion::Motion, f32, f32)> {
    let hit = p.hit.filter(|_| p.respawn_at.is_none())?;
    let m = chars.motions.get(hit.motion)?;
    let frame = (now - hit.start) * motion::pose_rate(clock);
    (0.0..m.frames as f32).contains(&frame).then_some((m, frame, hit.start))
}

fn motion_at<'a>(chars: &'a Characters, name: &str, began: f32, now: f32) -> Option<(&'a motion::Motion, f32, f32)> {
    let m = chars.motions.get(name)?;
    let frame = (now - began) * 30.0;
    (0.0..m.frames as f32).contains(&frame).then_some((m, frame, began))
}

/// The least light a vehicle or a thing thrown away is drawn in
pub const FLIGHT_LIGHT_MIN: f32 = 0.85;

/// The whole-body motion of a living player's fall from high, or of his landing from it (`sim::airfall`): the air's
/// runs round
fn fall_at<'a>(chars: &'a Characters, p: &sim::PlayerState, now: f32, clock: bool) -> Option<(&'a motion::Motion, f32, f32)> {
    let (name, frame) = p.plunge.motion(now, clock).filter(|_| p.respawn_at.is_none())?;
    let m = chars.motions.get(name)?;
    let began = p.plunge.air.map(|a| a.since).or(p.plunge.landed.map(|l| l.0))?;
    Some((m, frame % m.frames.max(1) as f32, began))
}

/// The whole-body motion a player climbing plays. On a ladder it is the climbing cycle, `cl_up` or
/// `cl_dn`, at the frame that matches how high the feet are (the original's cycle travels
/// `ladder::UNITS_PER_FRAME` a frame), so the hands and feet go as far as the body does
fn climb_at<'a>(chars: &'a Characters, p: &sim::PlayerState, now: f32, clock: bool) -> Option<(&'a motion::Motion, f32, f32)> {
    // A climb onto a ledge plays the motion of its band, at the frame the climb is at
    if let Some((c, l)) = p.climbing.and_then(|c| c.ledge.map(|l| (c, l))) {
        let m = chars.motions.get(l.band.motion())?;
        return Some((m, l.frame().min(m.frames.max(1) as f32 - 1.0), c.start));
    }
    let on = p.ladder?;
    let (name, frame) = rogue_reborn::ladder::pose_of(on, now, clock)?;
    let m = chars.motions.get(name)?;
    let frames = m.frames.max(1) as f32;
    let frame = frame.map_or_else(|| rogue_reborn::ladder::climb_frame(p.player.pos[1], on.going_up, frames), |f| f.min(frames - 1.0));
    // One key for each motion, so that each eases into the next
    let key = match name { "cl_up" => 0.0, "cl_dn" => 1.0, "bg_cl_up" => 2.0, "bg_cl_dn" => 3.0, "ed_cl_up" => 4.0, "ed_cl_dn" => 5.0, _ => 6.0 };
    Some((m, frame, key))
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

// Draws what takes the colour of a man's light: lit, the dark is in the light and is not laid on a second time
fn lit_draw(lit: &Option<CharacterLight>, draw: impl FnOnce()) {
    crate::render::dark::lit(lit.is_some());
    draw();
    crate::render::dark::lit(false);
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
        let room = self.pass.level.rooms().locate([room_at[0], room_at[1] + 10.0, room_at[2]], None).and_then(|i| self.pass.sim.visibility.number_of(i));
        Some(lighting.man_keyed(key, room, feet, self.pass.sim.world.params().radius).local(feet, yaw, scale).darkened(crate::render::dark::level()))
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
        let (Some(left), Some(right)) = (bone("LeftFoot"), bone("RightFoot")) else { return };
        let (Some(left_leg), Some(right_leg)) = (bone("LeftLowLeg"), bone("RightLowLeg")) else { return };
        let (s, c) = yaw.to_radians().sin_cos();
        // glRotatef(yaw, 0, 1, 0) after glScalef: x' = x c + z s, z' = -x s + z c
        let world = |p: [f32; 3]| {
            let p = [p[0] * scale[0], p[1] * scale[1], p[2] * scale[2]];
            [feet[0] + p[0] * c + p[2] * s, feet[1] + p[1], feet[2] - p[0] * s + p[2] * c]
        };
        // The floor's plane under him; a flat one where no floor is found
        let on = [feet[0], sim.world.ground_at(feet[0], feet[2], feet[1] + 60.0).unwrap_or(feet[1]), feet[2]];
        let normal = sim.world.ground_below([feet[0], feet[1] + 60.0, feet[2]], 200.0).map(|(_, n, _)| n).filter(|n| n[1] > 0.5).unwrap_or([0.0, 1.0, 0.0]);
        let on_floor = |p: [f32; 3]| crate::render::shadows::on_plane(world(p), on, normal);
        let lamp = lit.and_then(|l| l.first_light).map(|(position, range)| Lamp { position, range });
        self.shadows.draw(key, [on_floor(left), on_floor(right)], [world(left_leg), world(right_leg)], normal, lamp, step_dt);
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

    // A living man's posed model, his chest swelling with his breath; in a cold room each breath's fullest shows at his
    // mouth. `seed` is his own (`idle::breath_phase`), `shown` whether he is seen from outside
    fn breathe(&self, man: Breather, pose: &[rogue_reborn::skeleton::Transform], skin: &rogue_reborn::crp::Skin, out: &mut FrameOutput) -> Vec<[f32; 3]> {
        let CharacterPass { sim, game_time, step_dt, .. } = *self.pass;
        let Breather { skeleton, seed, feet, yaw, scale } = man;
        let bone = |name: &str| skeleton.bones.iter().position(|b| b.name == name);
        let phase = idle::breath_phase(seed);
        let Some(chest) = bone("Chest") else { return skin.apply(pose) };
        if idle::breath_peak(game_time, step_dt, phase) && step_dt > 0.0 && !sim.cold_rooms.is_empty() {
            let room = sim.room_number([feet[0], feet[1] + 50.0, feet[2]]);
            if let (true, Some(head)) = (room.is_some_and(|r| sim.cold_rooms.contains(&r)), bone("Head").and_then(|b| pose.get(b))) {
                let (s, c) = yaw.to_radians().sin_cos();
                let p: [f32; 3] = std::array::from_fn(|k| head.pos[k] * scale[k]);
                // Ten units along the way he faces
                out.breaths.push([feet[0] + p[0] * c + p[2] * s + 10.0 * s, feet[1] + p[1], feet[2] - p[0] * s + p[2] * c + 10.0 * c]);
            }
        }
        skin.apply_scaled(pose, chest, idle::breath_scale(idle::breath(game_time, phase)))
    }

    fn note_flash(&self, wd: &WeaponDraw, out: &mut FrameOutput) {
        let roll = out.flash_roll();
        out.flash_spots.push(FlashSpot::here(wd, roll));
    }

    fn note_muzzle(&self, owner: usize, wd: &WeaponDraw, out: &mut FrameOutput) {
        if self.muzzle_smoke.contains_key(&owner) {
            let mut matrix = [0f32; 16];
            unsafe { glGetFloatv(GL_MODELVIEW_MATRIX, matrix.as_mut_ptr()) };
            out.smoke_spots.push((owner, matrix, wd.muzzle));
        }
    }

    // The matrix at the hand, before the gun is placed in it, for one that owes casings
    fn casing_hand(&self, owner: usize) -> Option<[f32; 16]> {
        self.casing_pending.contains_key(&owner).then(|| {
            let mut matrix = [0f32; 16];
            unsafe { glGetFloatv(GL_MODELVIEW_MATRIX, matrix.as_mut_ptr()) };
            matrix
        })
    }

    fn note_casings(&self, owner: usize, ejector: &casings::Ejector, hand: Option<[f32; 16]>, wd: &WeaponDraw, out: &mut FrameOutput) {
        if let Some(hand) = hand {
            let mut gun = [0f32; 16];
            unsafe { glGetFloatv(GL_MODELVIEW_MATRIX, gun.as_mut_ptr()) };
            out.casing_spots.push(CasingSpot { owner, ejector: *ejector, gun, hand, muzzle: wd.muzzle });
        }
    }

    // Which of the models of the body numbered `b` is drawn with the character at `at`: its number, and which step of detail
    fn model_for(&self, chars: &Characters, b: usize, at: [f32; 3]) -> (usize, usize) {
        let coarser = chars.bodies.get(b).map_or(&[][..], |b| &b.coarser);
        let apart = (0..3).map(|k| (at[k] - self.eye[k]).powi(2)).sum();
        let step = rogue_reborn::lod::step(coarser.len() + 1, apart, self.fov, self.pass.toggles.lod_skip);
        (step.checked_sub(1).map_or(b, |k| coarser[k]), step)
    }

    // The uniform the player in `slot` wears, as `worn` gives it, of the model drawn at `at`; and which step of detail that is
    fn worn_at<'b>(&self, chars: &'b Characters, assets: &'b Assets, slot: usize, at: [f32; 3]) -> (Option<(usize, &'b crp::Crp, &'b CharacterArrays, &'b [Option<u32>], &'b Rig)>, usize) {
        let Some(&b) = chars.worn.get(&slot) else { return (None, 0) };
        let (b, step) = self.model_for(chars, b, at);
        (drawn_as(chars, assets, b), step)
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
                let spot = match frame.and_then(|v| v.character(i, spot, game_time)) {
                    Some(at) => {
                        moved = at;
                        &moved
                    }
                    None => spot,
                };
                // A man of a team not yet woken is not drawn
                if !spot.in_play() {
                    continue;
                }
                out.drawn.candidate(sim, self.pass.me, NPC_LIGHTS + i as u32, [spot.pos[0], spot.floor, spot.pos[2]]);
                // One on a ladder shows as a player on it does: if any room it or the ladder's ends touch does
                let feet = [spot.pos[0], spot.floor, spot.pos[2]];
                let visible = match spot.ladder.and_then(|on| sim.ladders.get(on.index)) {
                    Some(l) => self.pass.drawn.shows_in(&l.climber_rooms(&sim.visibility, self.pass.level, feet)),
                    None => self.shown(feet),
                };
                if !visible {
                    continue;
                }
                out.drawn.character(NPC_LIGHTS + i as u32);
                let idle = args.anim_frame.unwrap_or_else(|| game_time * args.anim_fps.unwrap_or(30.0) + spot.stagger * 9.0);
                // The model of theirs that shows from here
                let (shown_as, step) = spot.body.map_or((None, 0), |b| {
                    let (b, step) = self.model_for(chars, b, feet);
                    (Some(b), step)
                });
                let coarser;
                let spot = if step > 0 {
                    coarser = Npc { body: shown_as, ..spot.clone() };
                    &coarser
                } else {
                    spot
                };
                let (model, arrays, textures) = match spot.body.and_then(|b| chars.bodies.get(b).zip(assets.body_draws.get(b))) {
                    Some((b, (arrays, textures))) => (&b.model, arrays, textures.as_slice()),
                    None => (c, &assets.character_arrays, assets.part_textures.as_slice()),
                };
                let work = self.work_arms(chars, NPC_KEY + i as u32).filter(|_| !spot.health.is_dead());
                let bones = chars.drawn_bones(spot, game_time, sim.fall_clock(), idle, work.map(|a| (a.motion, a.frame)));
                let (posed, turns) = match (&bones, chars.body(spot).1) {
                    (Some(bones), Some(rig)) => {
                        let man = Breather { skeleton: &rig.skeleton, seed: spot.stagger.to_bits() as u64, feet: [spot.pos[0], spot.floor, spot.pos[2]], yaw: spot.yaw, scale: spot.scale };
                        let posed = if spot.health.is_dead() { rig.skin.apply(bones) } else { self.breathe(man, bones, &rig.skin, out) };
                        (posed, rig.skin.turns(bones))
                    }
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
                let held = spot.weapon.and_then(|w| assets.held_draws.get(w)).and_then(Option::as_ref).filter(|_| !work.is_some_and(|a| a.no_gun) && !spot.habits.gun_away());
                let glowing = npc_flash.get(i).copied().unwrap_or(false) && held.is_some_and(|w| w.flash_scale > 0.0) && !spot.health.is_dead();
                let lit = flashing(self.lit_at(NPC_LIGHTS + i as u32, [spot.pos[0], y, spot.pos[2]], spot.yaw, spot.scale), glowing && toggles.dynamic_blast_light);
                draw_character(model, arrays, verts, &turns, textures, face, toggles.textured, self.glow_on([spot.pos[0], y, spot.pos[2]]), lit.as_ref());
                // The gunshot wounds on the body, with blood on
                if let (true, true, Some(tex)) = (toggles.textured, toggles.blood_on(), assets.wound_tex) {
                    draw_wounds(model, arrays, verts, self.wounds.of(i), step, tex, lit.is_some());
                }
                // A cigarette or flask in the right hand, the model at the bone's own place
                if let (Some(bones), Some(rig), Some(model)) = (&bones, chars.body(spot).1, spot.habits.prop().and_then(|p| assets.prop_draw(p)).filter(|_| toggles.textured)) {
                    if let Some(hand) = rig.skeleton.bones.iter().position(|b| b.name == "RightHand").and_then(|k| bones.get(k)) {
                        lit_draw(&lit, || draw_model_solid(model, &hand.matrix(), tint(&lit)));
                    }
                }
                // Their weapon in the right hand, as the players hold theirs, and in a dead man's as well (by the older rules on
                // the floor, once he has dropped it)
                let shows = match spot.health.state {
                    combat::NpcState::Dead { motion, start } if sim.rainbow_deaths => {
                        let ended = sim::characters::fall_frame(spot, game_time, start, sim.fall_clock()) >= chars.frames(motion);
                        rogue_reborn::death_view::hand_shows(ended, toggles.retain_gun_models, sim::Held::Gun)
                    }
                    // (on a ladder or a ledge the gun is away)
                    _ => spot.ladder.is_none() && !spot.gesture.is_some_and(|(m, _)| sim::characters::LEDGE_MOTIONS.contains(&m)),
                };
                if let (Some(bones), Some(wd), Some((hand, off)), true) = (&bones, held, &assets.weapon_attach, shows) {
                    glPushMatrix();
                    let lying = if sim.rainbow_deaths { None } else { chars.dropped_weapon(spot, game_time, sim.fall_clock(), *hand, off) };
                    let mut in_hand = None;
                    match &lying {
                        Some(lying) => glMultMatrixf(lying.as_ptr()),
                        None => {
                            glMultMatrixf(bones[*hand].matrix().as_ptr());
                            in_hand = self.casing_hand(NPC_OWNERS + i);
                            glMultMatrixf(off.matrix().as_ptr());
                        }
                    }
                    lit_draw(&lit, || draw_weapon(wd, toggles.textured, tint(&lit)));
                    if lying.is_none() && npc_flash.get(i).copied().unwrap_or(false) {
                        self.note_flash(wd, out);
                    }
                    if lying.is_none() {
                        self.note_muzzle(NPC_OWNERS + i, wd, out);
                    }
                    if let (None, Some(e)) = (&lying, spot.weapon.and_then(|w| assets.held_ejectors.get(w)).and_then(Option::as_ref)) {
                        self.note_casings(NPC_OWNERS + i, e, in_hand, wd, out);
                    }
                    glPopMatrix();
                }
                glPopMatrix();
                // The dead have no shadow
                if let (Some(bones), Some(rig), false) = (&bones, chars.body(spot).1, spot.health.is_dead() || spot.ladder.is_some()) {
                    self.shadow(NPC_LIGHTS + i as u32, &rig.skeleton, bones, [spot.pos[0], y, spot.pos[2]], spot.yaw, spot.scale, lit.as_ref());
                    self.note_feet(NPC_LIGHTS + i as u32, &rig.skeleton, bones, [spot.pos[0], y, spot.pos[2]], spot.yaw, spot.scale, out);
                }
            }
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    // What the arms of the man `key` play, when he is at work
    fn work_arms(&self, chars: &Characters, key: u32) -> Option<rogue_reborn::work_anim::Arms> {
        self.pass.work.arms(key, self.pass.game_time, |m| chars.frames_of(m).unwrap_or(0.0))
    }

    // The fidget or rest the man `owner` is drawn with: the game's own for a man the AI plays, and the drawing's for one a
    // human plays, never for his own first person
    fn idle_of(&self, chars: &Characters, owner: usize, doing: &body::Doing, hidden: bool, body: &mut BodyState) -> Option<idle_life::Shown> {
        let CharacterPass { sim, game_time, .. } = *self.pass;
        let player = sim.players.get(owner).filter(|p| sim.idle_life && owner < crate::scene::NPC_OWNERS && p.active && p.respawn_at.is_none())?;
        let free = doing.movement == Movement::Idle && !doing.firing && doing.flinch.is_none() && doing.reloading.is_none()
            && doing.peek.is_none() && doing.changing.is_none() && doing.shuffle.is_none();
        if player.ai_played {
            return player.fidget.shown().filter(|_| free);
        }
        let still = !hidden && free && player.ladder.is_none() && player.throw.is_none() && player.look_around.is_none()
            && sim.target_magnification(owner) <= 1.0;
        let outside = body.outside.get_or_insert_with(|| idle_life::Outside::new(owner as u64));
        outside.shown(game_time, still, doing.crouched, sim.idle_hold(owner), &|m| chars.frames(m))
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
        }).or_else(|| {
            // A regroup's look-around plays in place: the standing or the crouched motion of the room look
            let player = sim.players.get(owner).filter(|_| movement == Movement::Idle)?;
            let began = player.look_around?;
            motion_at(chars, crate::sim::characters::CLEAR_LOOK_MOTIONS[usize::from(crouched)], began, game_time)
        });
        let moving = assets.player_motions.moving(movement);
        // Crouching down or standing up plays in place, at its own pace; moving cuts it short
        let since = body.since_stance_change(crouched, game_time);
        let changing = since.filter(|_| !moving)
            .and_then(|t| assets.player_motions.stance_change(crouched).map(|m| (m, t * 30.0)))
            .filter(|(m, f)| *f < m.frames.saturating_sub(1) as f32);
        // A man setting a charge crouches to it, whoever plays him
        let changing = sim.setting_motion(owner).or(changing);
        // Standing in place, the feet step round once the body has turned far enough
        let shuffle = body.shuffle(yaw_deg, !moving && changing.is_none(), game_time)
            .and_then(|at| assets.player_motions.turn(crouched).map(|m| (m, (game_time - at) * 30.0, at)))
            .filter(|(m, f, _)| *f < m.frames.saturating_sub(1) as f32);
        let turn = body.turn_hips(if moving { hip_turn } else { 0.0 }, game_time);
        let doing = body::Doing {
            movement, frame, crouched, limp, reloading, firing, flinch: flinch.map(|(m, f, _)| (m, f)), peek, hip_turn: turn,
            changing, shuffle: shuffle.map(|(m, f, _)| (m, f)), clock: game_time, launcher: sim.players.get(owner).is_some_and(|p| p.arms.weapon().is_some_and(|w| w.launch.is_some())),
            throw: sim.players.get(owner).and_then(|_| sim.throw_shown(owner, game_time)).and_then(|s| s.motion),
        };
        let Some(mut posed) = body::pose(&assets.player_motions, skel, &doing) else { return false };
        if let Some(shown) = self.idle_of(chars, owner, &doing, hidden, body) {
            body::idle_over(skel, &mut posed, |m| chars.motions.get(m), shown);
        }
        let body::Pose { mut root, rotations: mut rots, aiming, peeking, shuffling } = posed;
        // Raising the gun to fire is a cut, as in the original, so the first shots never
        // leave a gun still on its way up. Once firing, the legs still ease.
        let raising = aiming && !body.fade.key().is_some_and(|k| k.aiming);
        let ease = if raising { 0.0 } else { motion::CROSSFADE_SECONDS };
        let key = BodyKey { movement, reload: reloading.map(|r| r.empty), aiming, crouched, changing: changing.is_some(), flinch: flinch.map(|f| f.2.to_bits()), shuffle: shuffle.filter(|_| shuffling).map(|s| s.2.to_bits()), peek: peeking };
        body.fade.apply(key, game_time, ease, &mut root, &mut rots);
        // At work the arms play the work's motion, and the gun is away while they do
        let work = self.work_arms(chars, owner as u32);
        if let Some((motion, a)) = work.and_then(|a| Some((chars.motions.get(a.motion)?, a))) {
            rogue_reborn::body::play_arms(skel, &mut rots, motion, a.frame);
        }
        let climber = sim.players.get(owner).filter(|_| owner < crate::scene::NPC_OWNERS);
        if let Some((name, frame)) = climber.and_then(|_| sim.ladder_arms(owner)) && let Some(motion) = chars.motions.get(name) {
            rogue_reborn::body::play_arms(skel, &mut rots, motion, frame);
        }
        // Nothing is in his hands on a ladder he has let go of, until he has landed
        let hand = hand.filter(|_| !work.is_some_and(|a| a.no_gun) && !climber.is_some_and(|p| p.ladder_let_go));
        let (uniform, step) = self.worn_at(chars, assets, owner, feet);
        let own_skeleton = uniform.map(|w| &w.4.skeleton);
        let (model, arrays, textures, worn_skin, own_pose, pose) = match uniform {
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
            // His shotgun smokes all the same: through the watched man's eyes its muzzle is where his pose holds it
            // (the player's own, hidden in first person, is the first-person pass's)
            if let (Some(Some(wd)), Some((hand, off)), false, false) = (hand, &assets.weapon_attach, grenade, owner == self.pass.me) {
                unsafe {
                    glPushMatrix();
                    glTranslatef(feet[0], feet[1], feet[2]);
                    glRotatef(yaw_deg, 0.0, 1.0, 0.0);
                    glScalef(scale[0], scale[1], scale[2]);
                    glMultMatrixf(pose[*hand].matrix().as_ptr());
                    glMultMatrixf(off.matrix().as_ptr());
                    self.note_muzzle(owner, wd, out);
                    glPopMatrix();
                }
            }
            return true;
        }
        let breathing = Breather { skeleton: own_skeleton.unwrap_or(skel), seed: owner as u64, feet, yaw: yaw_deg, scale };
        let verts = self.breathe(breathing, skin_pose, worn_skin.unwrap_or(skin), out);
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
            if let (true, true, Some(tex)) = (toggles.textured, toggles.blood_on(), assets.wound_tex) {
                draw_wounds(model, arrays, &verts, self.wounds.of_player(owner), step, tex, lit.is_some());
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

            // The gun in the right hand, or a grenade in the left until it is thrown
            if let (Some(Some(wd)), Some((hand, off))) = (hand, &assets.weapon_attach) {
                let hand = if grenade { bone_of(skel, rogue_reborn::body::grenade_hand(peek.is_some_and(|k| k.right))).unwrap_or(*hand) } else { *hand };
                glPushMatrix();
                glMultMatrixf(pose[hand].matrix().as_ptr());
                let in_hand = self.casing_hand(owner);
                if grenade {
                    to_palm(wd.center);
                } else {
                    glMultMatrixf(off.matrix().as_ptr());
                }
                lit_draw(&lit, || draw_weapon(wd, toggles.textured, tint(&lit)));
                if flash {
                    self.note_flash(wd, out);
                }
                if !grenade {
                    self.note_muzzle(owner, wd, out);
                }
                if let (false, Some(e)) = (grenade, player_ejector) {
                    self.note_casings(owner, e, in_hand, wd, out);
                }
                glPopMatrix();
            }
            glPopMatrix();
            glColor4f(1.0, 1.0, 1.0, 1.0);
            // No shadow on the floor under one on a ladder
            if !climber.is_some_and(|p| p.ladder.is_some()) {
                self.shadow(owner as u32, skel, &pose, feet, yaw_deg, scale, lit.as_ref());
            }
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
                // The one watched, through whose eyes the view is, is posed (his feet leave prints) but not drawn, nor is a
                // man the camera over the shoulder stands in
                let watched = Some(slot) == watched_body || toggles.cam3p_active && rogue_reborn::cam3p::in_the_way(self.eye, pos);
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
                    let thrown = sim.throw_shown(slot, game_time);
                    let doing = Doing {
                        throwing: thrown.map(|s| s.share),
                        reloading: p.reloading(game_time),
                        // The server sends others' trigger only while their gun has rounds
                        firing: p.gun_trigger || sim.zoom_shouldered(slot),
                        crouched,
                        wounds: p.wounds,
                        leg_wounds: p.leg_wounds,
                        load: sim.paced_load(rogue_reborn::eventlog::Actor::Player(slot)),
                        fatigued: sim.tired(slot),
                        slope: p.climb.took(),
                    };
                    let limp = p.leg_wounds > 0;
                    let frames = |m: Movement| assets.player_motions.get(m, doing.crouched, limp).map_or(1, |m| m.frames.max(1)) as f32;
                    remote_anim.motion_clock = sim.motion_clock;
                    let (movement, frame) = remote_anim.update(slot, pos, yaw, step_dt, doing, frames, args.speed_scale.unwrap_or(1.0), args.anim_scale.unwrap_or(1.0));
                    let frame = thrown.and_then(|s| s.frame).filter(|_| movement == Movement::Throw).unwrap_or(frame);
                    let climb = climb_at(chars, p, game_time, sim.motion_clock);
                    let fall = fall_at(chars, p, game_time, sim.motion_clock);
                    // The climbing motion is the whole body's: never the legs of a run under it
                    let movement = if climb.is_some() || fall.is_some() { Movement::Idle } else { movement };
                    // On a ladder both hands are on it: the gun is stowed
                    let hand = if climb.is_some() { None } else if p.equipped_grenade { p.shows_grenade().then(|| assets.grenade_in_hand(p)) } else { Some(assets.draw_in_hand(p)) };
                    let flash = player_flash[slot] && climb.is_none();
                    // Hidden, the animation still follows them
                    let flinch = climb.or(fall).or_else(|| flinch_at(chars, p, view_time, sim.motion_clock));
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
                let (uniform, step) = self.worn_at(chars, assets, slot, ghost.pos);
                let ghost = Npc { body: uniform.map(|w| w.0), ..ghost };
                let (model, arrays, textures, skin) = match uniform {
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
                if let (true, true, Some(tex)) = (toggles.textured, toggles.blood_on(), assets.wound_tex) {
                    draw_wounds(model, arrays, verts, self.wounds.of_corpse(slot), step, tex, lit.is_some());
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
        let hidden = !(toggles.first_person && toggles.behind());
        let clock = if timing.fixed_step { game_time as f32 } else { timing.start_time.elapsed().as_secs_f32() };
        let blinking = args.eyes_closed || (toggles.blink_enabled && clock % 4.0 < 0.15);
        // The plan's operative's own face and build, else the first actor's
        let ((main, blink), scale) = match assets.player_looks.get(&me) {
            Some(l) => (l.face, l.scale),
            None => (assets.face_textures.first().copied().unwrap_or((None, None)), assets.actors.first().map_or([1.0; 3], |a| a.scale)),
        };
        let face = if blinking { blink.or(main) } else { main };
        let mine = &sim.players[me];
        let climb = climb_at(chars, mine, game_time, sim.motion_clock);
        let fall = fall_at(chars, mine, game_time, sim.motion_clock);
        let hand = if climb.is_some() { None } else if mine.equipped_grenade { mine.shows_grenade().then(|| assets.grenade_in_hand(mine)) } else { Some(assets.draw_in_hand(mine)) };
        let flash = player_flash[me] && climb.is_none();
        if mine.respawn_at.is_none() {
            let flinch = climb.or(fall).or_else(|| flinch_at(chars, mine, game_time, sim.motion_clock));
            let body = BodyDraw {
                side: mine.side, movement: if climb.is_some() || fall.is_some() { Movement::Idle } else { pview.movement }, frame: pview.player_frame, feet: draw_feet, yaw_deg: ladder_yaw(sim, mine, -pview.camera.yaw, game_time), scale, face, hand,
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
                if (slot == me && !(toggles.first_person && toggles.behind())) || now < *start || !self.shown(body.pos) {
                    continue;
                }
                let face = look_of(assets, slot).0.0;
                let side = sim.players.get(slot).and_then(|p| p.side);
                let (uniform, step) = self.worn_at(chars, assets, slot, body.pos);
                let (model, arrays, textures, skin) = match uniform {
                    Some((_, model, arrays, textures, rig)) => (model, arrays, textures, Some(&rig.skin)),
                    None => dress(side, &assets.side_dress, &chars.model, &assets.character_arrays, &assets.part_textures, chars.rig.as_ref().map(|r| &r.skin)),
                };
                // Fallen in the plan's uniform, on its own skeleton
                let dressed = uniform.map(|w| Npc { body: Some(w.0), ..body.clone() });
                let bones = chars.bones(dressed.as_ref().unwrap_or(body), now, 1.0, 0.0);
                let (posed, turns) = bones.as_ref().zip(skin).map(|(b, s)| (s.apply(b), s.turns(b))).unwrap_or_default();
                let verts: &[[f32; 3]] = if posed.is_empty() { &model.vertices } else { &posed };
                glPushMatrix();
                glTranslatef(body.pos[0], body.pos[1], body.pos[2]);
                glRotatef(body.yaw, 0.0, 1.0, 0.0);
                glScalef(body.scale[0], body.scale[1], body.scale[2]);
                let lit = self.lit_at(CORPSE_LIGHTS + slot as u32, body.pos, body.yaw, body.scale);
                draw_character(model, arrays, verts, &turns, textures, face, toggles.textured, self.glow_on(body.pos), lit.as_ref());
                if let (true, true, Some(tex)) = (toggles.textured, toggles.blood_on(), assets.wound_tex) {
                    draw_wounds(model, arrays, verts, self.wounds.of_player(slot), step, tex, lit.is_some());
                }
                // What he had in his hand stays in it (by the older rules nothing does)
                let frames = if let combat::NpcState::Dead { motion, .. } = body.health.state { chars.frames(motion) } else { 0.0 };
                let ended = now >= rogue_reborn::death_view::over_at(*start, frames);
                let shown = sim.players.get(slot).filter(|p| sim.rainbow_deaths && rogue_reborn::death_view::hand_shows(ended, toggles.retain_gun_models, p.died_holding));
                let held = shown.and_then(|p| match p.died_holding {
                    sim::Held::Nothing => None,
                    sim::Held::Grenade => assets.grenade_in_hand(p).as_ref().filter(|_| p.grenades_left > 0),
                    // With a gadget in hand the living are drawn with their gun, and so are the dead
                    sim::Held::Gun | sim::Held::Gadget(_) => assets.draw_in_hand(p).as_ref(),
                });
                let own = chars.body(dressed.as_ref().unwrap_or(body)).1.map(|r| &r.skeleton);
                if let (Some(p), Some(wd), Some(bones), Some(own), Some(rig), Some((hand, off))) = (shown, held, &bones, own, &chars.rig, &assets.weapon_attach) {
                    // The hand by its name: a uniform may have its bones in another order
                    let grenade = p.died_holding == sim::Held::Grenade;
                    let name = if grenade { Some(rogue_reborn::body::grenade_hand(false)) } else { rig.skeleton.bones.get(*hand).map(|h| h.name.as_str()) };
                    if let Some(bone) = name.and_then(|n| bone_of(own, n)) {
                        glPushMatrix();
                        glMultMatrixf(bones[bone].matrix().as_ptr());
                        if grenade {
                            to_palm(wd.center);
                        } else {
                            glMultMatrixf(off.matrix().as_ptr());
                        }
                        lit_draw(&lit, || draw_weapon(wd, toggles.textured, tint(&lit)));
                        glPopMatrix();
                    }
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
        let flying: Vec<([f32; 3], f32, String, Option<f32>)> = match view {
            // What kind it is, where this game's own sim has the same grenade in the air (a game with a
            // team draws from a frame of its own sim, and so lists them in the same order)
            Some(v) => v.grenades.iter().map(|(_, pos, spin, kind, round, _)| match round {
                Some(r) => (*pos, *spin, r.model.clone(), Some(r.yaw)),
                None => (*pos, *spin, equipment::GrenadeDef::from_wire_kind(*kind).model, None),
            }).collect(),
            None => sim.thrown.iter().map(|t| (t.grenade.pos, t.grenade.spin, t.def.as_ref().map_or(frag.clone(), |d| d.model.clone()), t.flying.round.map(|r| r.yaw))).collect(),
        };
        unsafe {
            for (pos, spin, model, yaw) in flying {
                let Some(gd) = assets.grenade_model(&model) else { continue };
                out.drawn.grenade(pos);
                glPushMatrix();
                glTranslatef(pos[0], pos[1], pos[2]);
                match yaw {
                    // A round turns over across the way it was fired, its front (-Y, up +Z in the model) that way at first
                    Some(yaw) => {
                        glRotatef(yaw, 0.0, 1.0, 0.0);
                        glRotatef(spin - 90.0, 1.0, 0.0, 0.0);
                    }
                    None => glRotatef(spin, 1.0, 0.3, 0.0),
                }
                // Model space (forward -Y, up +Z) turned so its length runs the way it spins
                // No light of a room or of people reaches a grenade in flight: it shows its file's
                // colours in a dark room and a bright one, and its textures alone in night vision
                // Grenades in the world are always the game's own models: addon models are for the first
                // person view only
                glTranslatef(-gd.center[0], -gd.center[1], -gd.center[2]);
                draw_weapon_own(gd, toggles.textured, &file_shade(self.pass.session.lighting.as_ref(), toggles.night));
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

/// The head of a man who is down, as his body falls
pub struct FallenHead {
    /// Where it is, in map space
    pub at: [f32; 3],
    /// How it is turned in the body's own frame
    pub turn: [f32; 4],
    /// The same as he stands idle, before any fall
    pub standing: [f32; 4],
    /// The way the body faces, in the map's degrees
    pub yaw: f32,
}

/// The head of the body of player `slot`, who is down, as it falls or lies `now` (see death_view.rs). None while they
/// stand, or without the body's skeleton.
pub fn fallen_head(sim: &sim::Sim, assets: &Assets, slot: usize, now: f32) -> Option<FallenHead> {
    let chars = sim.characters.as_ref()?;
    let body = fallen_body(sim, assets, slot)?;
    let skeleton = &chars.body(&body).1?.skeleton;
    let head = skeleton.bones.iter().position(|b| b.name == rogue_reborn::death_view::EYE_BONE)?;
    let bone = *chars.bones(&body, now, 1.0, 0.0)?.get(head)?;
    let mut up = Npc { stance: None, ..body.clone() };
    up.health.state = rogue_reborn::combat::NpcState::Idle;
    let standing = chars.bones(&up, 0.0, 1.0, 0.0)?.get(head)?.rot;
    Some(FallenHead { at: chars.placement(&body).to_world(bone.pos), turn: bone.rot, standing, yaw: body.yaw })
}

/// Draws the characters, the dead and the grenades in the air, noting into `out` where the
/// muzzle flashes and the casings' guns are
pub fn draw_characters(pass: &CharacterPass, pview: &PlayerView, scene: &mut Scene, out: &mut FrameOutput) {
    let Scene { blast_lights, casing_pending, muzzle_smoke, bodies, remote_anim, corpses, shadows, wounds, .. } = scene;
    shadows.begin_frame();
    let view = crate::render::seen::current_view();
    out.drawn.begin(Some(view));
    // Without dynamic_blast_light a blast lights nothing: the original's flashes are sprites
    let blast_lights: &[blastlight::BlastLight] = if pass.toggles.dynamic_blast_light { blast_lights } else { &[] };
    let stage = Stage { pass, wounds, blast_lights, casing_pending, muzzle_smoke, shadows, eye: view.eye(), fov: pass.toggles.world_fov(pview.aim) };
    stage.draw_npcs(out);
    stage.draw_others(remote_anim, bodies, out);
    stage.draw_own(pview, bodies, out);
    stage.draw_corpses(corpses);
    stage.draw_grenades(out);
}
