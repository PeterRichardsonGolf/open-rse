use rogue_reborn::{blastlight, casings, glass, grenade, impact, lobby, sim, sound, stp, voice, wound};
use rogue_reborn::impact::{HoleArt, Surface};
use rogue_reborn::hud_modern::{StatusKind, sentence_case};
use rogue_reborn::sim::BlastKind;
use rogue_reborn::net::watch::Pose;
use rogue_reborn::util::unit3;
use crate::args::Args;
use crate::audio::Audio;
use crate::camera::listener_of;
use crate::overlay::Overlay;
use crate::render::assets::{Assets, SCORCH_VARIANTS, HOLE_VARIANTS};
use crate::scene::{NPC_OWNERS, Scene};
use crate::view::PlayerView;

/// The sound of a bullet passing close by (the `near_miss_whiz` setting); its volume and range are
/// its `soundvol.txt` line's
const WHIZ_SOUND: &str = "C_BLWHIZ.WAV";

/// Stick a hole on the level (or on the door it is in) and keep the ring: the original holds
/// `BULLET_NUMBER` holes and replaces the oldest; the `bullet_holes` setting (read at mission
/// start into `scene.hole_cap`) can keep more
fn stick_hole(scene: &mut Scene, sim: &sim::Sim, mut decal: impact::Decal, point: [f32; 3], normal: [f32; 3]) {
    let cap = if scene.hole_cap == 0 { impact::BULLET_NUMBER } else { scene.hole_cap };
    // A hole in a door goes where the door goes
    if let Some(i) = sim.world.door_struck(point, normal) {
        if let (Some(door), Some(state)) = (sim.doors.get(i), sim.door_states.get(i)) {
            decal = decal.on_door(i, door, state.open);
        }
    }
    impact::push_hole_ring(&mut scene.decals, decal, cap);
}
/// The man who fired the shot `event` tells of and the gun behind it: a player's by his slot, a terrorist's by
/// `NPC_OWNERS` and his number
fn shot_gun<'a>(sim: &'a sim::Sim, event: &sim::Event) -> Option<(usize, Option<&'a rogue_reborn::weapon::Weapon>)> {
    match *event {
        sim::Event::Shot { player, .. } => Some((player, sim.players.get(player).and_then(|p| p.arms.weapon()))),
        sim::Event::CharacterShot { npc, .. } => Some((NPC_OWNERS + npc, sim.characters.as_ref().zip(sim.npcs.get(npc)).and_then(|(c, n)| Some(&c.weapons.get(n.weapon?)?.1)))),
        _ => None,
    }
}

/// For each of `events`, the pellets a shot of the gun behind it fires: a bullet's hit on the level comes before its
/// own shot, so the next shot is its own. 1 where none follows.
fn pellets_of(sim: &sim::Sim, events: &[sim::Event]) -> Vec<u32> {
    let mut next = 1;
    let mut out: Vec<u32> = events.iter().rev().map(|e| {
        if let Some((_, weapon)) = shot_gun(sim, e) {
            next = weapon.map_or(1, |w| sim.fires(w).1);
        }
        next
    }).collect();
    out.reverse();
    out
}

/// Who fired a gun that smokes at its muzzle in `events`: the shotgun alone
fn smoke_owners(sim: &sim::Sim, events: &[sim::Event]) -> Vec<usize> {
    events.iter().filter_map(|e| shot_gun(sim, e)).filter(|(_, w)| w.is_some_and(|w| w.shells.is_some())).map(|(who, _)| who).collect()
}

/// The sound a bullet hit on `texture` asks for: the one the map's `.stp` code for the texture
/// gives (see `stp::bullet_hit_sound`), none for a texture the file does not list
fn hit_sound_of(surfaces: &stp::Surfaces, texture: &str, seed: u64) -> Option<&'static str> {
    stp::bullet_hit_sound(surfaces.material_of(texture), seed)
}

/// What the original throws up where a bullet strikes: smoke, grains, chips, a jet of steam or sparks, by the
/// material's number
fn throw_up(scene: &mut Scene, record: i32, face: Option<&str>, room: Option<u32>, at: [f32; 3], normal: [f32; 3], seed: u64) {
    scene.effects.hits.throw(scene.effects.sizes.pool, record, face, at, normal, seed);
    scene.sprays.hit(record, at, normal, room, seed);
}

/// The way a pane's face turns toward where a bullet going `dir` came from; none for a pane with no face
fn pane_normal(faces: &[glass::PaneTri], dir: [f32; 3]) -> Option<[f32; 3]> {
    let face = faces.first()?.p;
    let [u, v] = [1, 2].map(|i| [0, 1, 2].map(|k| face[i][k] - face[0][k]));
    let n = unit3([u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]);
    let side = if n[0] * dir[0] + n[1] * dir[1] + n[2] * dir[2] > 0.0 { -1.0 } else { 1.0 };
    Some(n.map(|x| x * side))
}

/// A bullet's strike on a pane, which takes the glass's own record and has no texture to throw. Each strike throws up
/// its own way, two at one point too.
fn throw_up_pane(scene: &mut Scene, sim: &sim::Sim, pane: usize, at: [f32; 3], dir: [f32; 3]) {
    scene.pane_strikes = scene.pane_strikes.wrapping_add(1);
    if let Some(normal) = pane_normal(&sim.pane_faces(pane), dir) {
        let seed = shot_seed(at, [pane as f32, scene.pane_strikes as f32, 0.0]);
        throw_up(scene, PANE_RECORD, None, None, at, normal, seed);
    }
}

/// The room of the face a bullet going `dir` struck at `point`, and, where it is a face of an object with a record, the
/// texture on it: the event names no texture for an object
fn struck_face<'a>(sim: &'a sim::Sim, point: [f32; 3], dir: [f32; 3]) -> (Option<u32>, Option<&'a str>) {
    let from = [0, 1, 2].map(|k| point[k] - dir[k] * 2.0);
    let Some(hit) = sim.world.bullet_hit(from, dir, 4.0) else { return (None, None) };
    (hit.room, hit.thing.and(hit.material).and_then(|m| sim.level.picture(m)))
}

/// The material number a strike on a pane goes by
const PANE_RECORD: i32 = 12;

/// What a pane's cut is drawn by: from the pane and where it was struck, so that a replay and
/// every client cut it the same
fn crack_seed(pane: usize, at: [f32; 3]) -> u64 {
    shot_seed(at, [pane as f32; 3])
}

/// The material number a bullet's hit on the level goes by: the one the map's `.stp` code for
/// the texture gives, -1 with no such code. An object has no texture in the event ("?"): `surface`,
/// which its record's material word gave, says what it is (see `record_of_surface`).
fn hit_record(surfaces: &stp::Surfaces, texture: &str, surface: Surface) -> i32 {
    if texture == "?" {
        return record_of_surface(surface);
    }
    surfaces.material_of(texture).map_or(-1, |n| n as i32)
}

/// A material number for a surface, where there is no texture to read one from: an object's wood
/// or metal (the thin and thick metals share metal's picture), or `--decal-surface`
fn record_of_surface(surface: Surface) -> i32 {
    match surface {
        Surface::Wood => 2,
        Surface::Metal => 3,
        Surface::Earth => 5,
        Surface::Soft => 10,
        Surface::Concrete | Surface::Glass | Surface::Scorch | Surface::Wound => -1,
    }
}

/// A number from where a shot left and where it ended, the same on every machine: it picks the
/// spread of the blood a hit throws
fn shot_seed(start: [f32; 3], end: [f32; 3]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for v in start.into_iter().chain(end) {
        h = (h ^ v.to_bits() as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// The blood of a bullet that struck character `npc` in `zone`, fired from `from` (see `wound`):
/// drops thrown from the zone's bone along the side of the body the bullet went out of (its wound
/// is `wound_character`'s, laid when the shot's own event tells where it struck). Nothing when the
/// character's model or that bone is not there.
///
/// Ours, not settled from the original: that a shot by a player or a teammate bleeds the same way
/// as a terrorist's does (a terrorist's shot bleeds from the zone's bone; how the original bleeds
/// a player's shot is not known), and the zones it gets (ours number the trunk 1 and 2 only, never
/// the collar zones 5 and 9). See `wound::zone_bone` for the head.
fn bleed(scene: &mut Scene, sim: &sim::Sim, npc: usize, zone: u8, from: [f32; 3], now: f32) {
    let (Some(chars), Some(body), Some(name)) = (sim.characters.as_ref(), sim.npcs.get(npc), wound::zone_bone(zone)) else { return };
    let (_, Some(rig)) = chars.body(body) else { return };
    let Some(bone) = rig.skeleton.bones.iter().position(|b| b.name == name) else { return };
    let idle = sim::characters::Characters::idle_frame(body, now);
    let Some(bones) = chars.bones(body, now, sim.fall_clock(), idle) else { return };
    let Some(local) = bones.get(bone).map(|b| b.pos) else { return };
    let place = chars.placement(body);
    let at = place.to_world(local);
    let toward = unit3([from[0] - at[0], from[1] - at[1], from[2] - at[2]]);
    let heading = wound::drop_heading(place.forward(), [-toward[0], -toward[1], -toward[2]]);
    scene.effects.blood_spray(at, heading, 1, shot_seed(from, at));
}

/// The wound of a bullet that struck character `npc` in `zone` from `from`, at `struck` where the
/// shot's own event puts it (None: not known, the zone's bone stands for it). It is laid on the
/// face of the body the bullet struck, so it is where the bullet went in; the body then carries it
/// wherever it moves.
fn wound_character(scene: &mut Scene, sim: &sim::Sim, npc: usize, zone: u8, from: [f32; 3], struck: Option<[f32; 3]>, now: f32) -> bool {
    let (Some(chars), Some(body)) = (sim.characters.as_ref(), sim.npcs.get(npc)) else { return false };
    let (model, Some(rig)) = chars.body(body) else { return false };
    let idle = sim::characters::Characters::idle_frame(body, now);
    let Some(bones) = chars.bones(body, now, sim.fall_clock(), idle) else { return false };
    let place = chars.placement(body);
    let found = struck.and_then(|point| {
        let toward = unit3(place.dir_to_local([from[0] - point[0], from[1] - point[1], from[2] - point[2]]));
        wound::shot_at_point(model, &rig.skin.apply(&bones), place.to_local(point), toward)
    });
    let found = found.or_else(|| {
        let bone = rig.skeleton.bones.iter().position(|b| Some(b.name.as_str()) == wound::zone_bone(zone))?;
        let at = place.to_world(bones.get(bone)?.pos);
        let toward = unit3([from[0] - at[0], from[1] - at[1], from[2] - at[2]]);
        wound::shot_on_built(&rig.skeleton, &bones, bone, unit3(place.dir_to_local(toward)))
    });
    let Some((at, dir)) = found else { return false };
    let tris = match body.body {
        Some(b) => wound::lay_on_all(chars.models_of(b), at, dir),
        None => wound::lay_wound(model, at, dir),
    };
    let marked = !tris.is_empty();
    scene.wounds.add(npc, tris);
    marked
}

/// The dead body nearest `start` that the shot from `start` to `end` crosses, and where: the
/// sim's bullets pass through the dead, so this is only what is drawn (the `corpse_wounds` setting)
fn corpse_struck(sim: &sim::Sim, start: [f32; 3], end: [f32; 3], now: f32) -> Option<(usize, u8, [f32; 3])> {
    let chars = sim.characters.as_ref()?;
    let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len <= 0.0 {
        return None;
    }
    let dir = [d[0] / len, d[1] / len, d[2] / len];
    sim.npcs.iter().enumerate()
        .filter(|(_, npc)| npc.in_play() && npc.health.is_dead() && !sim.still_falling(npc))
        .filter_map(|(i, npc)| chars.raycast(npc, now, sim.fall_clock(), start, dir).filter(|h| h.distance <= len).map(|h| (i, h)))
        .min_by(|a, b| a.1.distance.total_cmp(&b.1.distance))
        .map(|(i, h)| (i, h.zone, h.point))
}

/// The blood of a bullet that struck operative `slot` in `zone`, fired from `from`: the same as
/// `bleed` for a character (one path for both), on the body the operative wears, posed as a hit
/// poses it. Nothing when the model or that bone is not there.
fn bleed_operative(scene: &mut Scene, sim: &sim::Sim, slot: usize, zone: u8, from: [f32; 3]) {
    let (Some(chars), Some(name)) = (sim.characters.as_ref(), wound::zone_bone(zone)) else { return };
    let Some((bones, place)) = sim.hit_pose(slot) else { return };
    let Some(players) = chars.rig.as_ref() else { return };
    let Some(pbone) = players.skeleton.bones.iter().position(|b| b.name == name) else { return };
    let Some(local) = bones.get(pbone).map(|b| b.pos) else { return };
    let at = place.to_world(local);
    let toward = unit3([from[0] - at[0], from[1] - at[1], from[2] - at[2]]);
    let heading = wound::drop_heading(place.forward(), [-toward[0], -toward[1], -toward[2]]);
    scene.effects.blood_spray(at, heading, 1, shot_seed(from, at));
}

/// The wound of a bullet that struck operative `slot`, as `wound_character` lays a character's, on
/// the model drawn (the plan's uniform, or the side's dress), posed as the hit posed it.
fn wound_operative(scene: &mut Scene, sim: &sim::Sim, assets: &Assets, slot: usize, zone: u8, from: [f32; 3], struck: Option<[f32; 3]>) -> bool {
    let Some(chars) = sim.characters.as_ref() else { return false };
    let Some((bones, place)) = sim.hit_pose(slot) else { return false };
    let Some(players) = chars.rig.as_ref() else { return false };
    let side = sim.players.get(slot).and_then(|p| p.side);
    let (model, skeleton, skin) = match crate::render::characters::worn(chars, assets, slot) {
        Some((_, model, _, _, rig)) => (model, &rig.skeleton, &rig.skin),
        None => {
            let (model, ..) = crate::render::characters::dress(side, &assets.side_dress, &chars.model, &assets.character_arrays, &assets.part_textures, None);
            (model, &players.skeleton, &players.skin)
        }
    };
    // The players' pose on the worn skeleton, bone by bone by name (its own bind place for a bone
    // the players have not)
    let rest = skeleton.pose([0.0, 0.0, 0.0], &vec![[0.0, 0.0, 0.0, 1.0]; skeleton.bones.len()]);
    let pose: Vec<_> = skeleton.bones.iter().enumerate()
        .map(|(i, b)| players.skeleton.bones.iter().position(|o| o.name == b.name).and_then(|o| bones.get(o)).copied().unwrap_or(rest[i]))
        .collect();
    let found = struck.and_then(|point| {
        let toward = unit3(place.dir_to_local([from[0] - point[0], from[1] - point[1], from[2] - point[2]]));
        wound::shot_at_point(model, &skin.apply(&pose), place.to_local(point), toward)
    });
    let found = found.or_else(|| {
        let bone = skeleton.bones.iter().position(|b| Some(b.name.as_str()) == wound::zone_bone(zone))?;
        let at = place.to_world(bones.get(players.skeleton.bones.iter().position(|b| b.name == skeleton.bones[bone].name)?)?.pos);
        let toward = unit3([from[0] - at[0], from[1] - at[1], from[2] - at[2]]);
        wound::shot_on_built(skeleton, &pose, bone, unit3(place.dir_to_local(toward)))
    });
    let Some((at, dir)) = found else { return false };
    let tris = match crate::render::characters::worn(chars, assets, slot) {
        Some((b, ..)) => wound::lay_on_all(chars.models_of(b), at, dir),
        None => wound::lay_wound(model, at, dir),
    };
    let marked = !tris.is_empty();
    scene.wounds.add_player(slot, tris);
    marked
}

/// Ours, with the `fx_extras` setting (the original leaves no stain on the level): a stain on the
/// level behind a body that was hit at `point`, the first surface within `wound::WOUND_REACH` along
/// the shot, `WOUND_SIZE` across, with the game's wound picture. None when nothing is in reach.
fn stick_wound(scene: &mut Scene, sim: &sim::Sim, point: [f32; 3], dir: [f32; 3]) {
    let Some(hit) = sim.world.bullet_hit(point, dir, wound::WOUND_REACH) else { return };
    let at = [point[0] + dir[0] * hit.dist, point[1] + dir[1] * hit.dist, point[2] + dir[2] * hit.dist];
    let mut decal = impact::Decal::wound(at, hit.normal);
    // A stain on a door goes where the door goes
    if let Some(i) = sim.world.door_struck(at, hit.normal) {
        if let (Some(door), Some(state)) = (sim.doors.get(i), sim.door_states.get(i)) {
            decal = decal.on_door(i, door, state.open);
        }
    }
    impact::push_wound(&mut scene.decals, decal);
}

// Where in its range a flash's ringing falls, 0 to 1: the view's own roll, not the sim's
fn flash_roll(point: [f32; 3], time: f32, player: usize) -> f32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (point.map(f32::to_bits), time.to_bits(), player).hash(&mut h);
    f32::from(h.finish() as u16) / f32::from(u16::MAX)
}

/// The original's light patch of a blast (its FX_spotlight picture) on what is round it, for the
/// effect's first phase (see `impact::spotlight`)
fn lay_spotlight(scene: &mut Scene, sim: &sim::Sim, point: [f32; 3], normal: [f32; 3], kind: BlastKind, scale: f32, projected: bool) {
    let (half, seconds) = impact::spotlight(kind, scale);
    let n = unit3(normal);
    let at = [point[0] + n[0] * 6.0, point[1] + n[1] * 6.0, point[2] + n[2] * 6.0];
    scene.blast_patch(sim.light_patch(at, half, seconds), projected);
}

/// A flashbang's own effect, its soot and (ours, the setting `dynamic_blast_light`) its light
fn flash_effects(scene: &mut Scene, sim: &sim::Sim, point: [f32; 3], normal: [f32; 3], seed: u64, projected: bool) {
    scene.effects.flash_burst(point, normal, seed);
    scene.door_lights.extend(sim.door_lights(point));
    // The light sits `FLASH_LIFT` along the direction of the blast, whatever is there
    let n = unit3(normal);
    let at = [point[0] + n[0] * blastlight::FLASH_LIFT, point[1] + n[1] * blastlight::FLASH_LIFT, point[2] + n[2] * blastlight::FLASH_LIFT];
    scene.blast_lights.push(blastlight::BlastLight::flash(at, &sim.world.solid_tris_near(at, blastlight::FLASH_RADIUS), &blastlight::shaded(&sim.world)));
    if scene.blast_lights.len() > blastlight::MOST {
        scene.blast_lights.remove(0);
    }
    // The soot on the surface it went off against: `normal` is the nearest surface's, within 80 units
    if let Some(hit) = sim.world.raycast_hit(point, [-n[0], -n[1], -n[2]], 80.0) {
        let on = [point[0] - n[0] * hit.dist, point[1] - n[1] * hit.dist, point[2] - n[2] * hit.dist];
        let roll = ((seed >> 20) & 0xFFFF) as f32 / 65536.0;
        let near = sim.world.solid_tris_near(on, impact::SCORCH_SIZE);
        let mark = impact::Decal::scorch(on, hit.normal, impact::SCORCH_SIZE, (seed >> 33) as usize % SCORCH_VARIANTS, roll).laid_on_faces(&near);
        scene.blast_scorch(mark, projected);
    }
}


// What the events pass reads besides the loop's structs
pub struct EventPass<'a> {
    pub args: &'a Args,
    pub assets: &'a Assets,
    pub me: usize,
    /// The slots of the player's team, the player's among them; empty when there is no team
    pub team: &'a [usize],
    /// The other teams' slots by team number, the leader first, and the voice of each operative
    /// (empty with no squad): who calls out a fall of theirs
    pub others: &'a [(u32, Vec<usize>)],
    pub sex_of: &'a dyn Fn(usize) -> rogue_reborn::actor::Sex,
    /// Each operative's radio voice pitch, from his actor file
    pub pitch_of: &'a dyn Fn(usize) -> Option<f32>,
    pub game_time: f32,
    pub watch_pose: Option<Pose>,
    pub player_ejector: Option<&'a casings::Ejector>,
    /// The blood setting: with it off, a hit throws no blood and leaves no stain
    pub blood: bool,
    // PROJECTED TEXTURES: off, a blast lays no light patch and leaves no scorch mark
    pub projected: bool,
    /// The `fx_extras` setting: the debris of a blast and of a bullet hit that is ours, not the original's
    pub fx_extras: bool,
    /// The `blast_whiteout` setting: a blast near the player whites out the view and rings in the
    /// ears (ours, see `blast_feel`)
    pub blast_whiteout: bool,
    /// The `near_miss_whiz` setting: a terrorist's bullet that passes close by the player without
    /// hitting whizzes (ours: the original never plays its whiz sound)
    pub near_miss_whiz: bool,
    /// The `corpse_wounds` setting (ours): a shot that crosses a dead body leaves a wound on it
    /// par+: corpse_wounds
    pub corpse_wounds: bool,
    /// Whether a fall is said in lines (the kill feed, the messages): always in a server's game,
    /// alone only with `man_down` at lines
    pub says_falls: bool,
    /// `man_down` at voice or lines: a teammate calls out a fall (par+: man_down)
    pub man_down_call: bool,
    /// Playing alone, not in a server's game
    pub alone: bool,
}

/// How long a fall's line and a chat line stay in the kill feed and among the modern HUD's messages
const FALL_SHOWN: f32 = 6.0;
const CHAT_SHOWN: f32 = 8.0;

/// A line the game says to the player in the message lines (yellow, as a chat line), kept as long
/// as one
pub fn said_line(overlay: &mut Overlay, line: &str, game_time: f32) {
    overlay.status.get_mut().push_kind(line, game_time + CHAT_SHOWN, game_time, StatusKind::Said);
    overlay.feed.push((game_time + CHAT_SHOWN, line.to_string(), [0.95, 0.78, 0.2]));
    if overlay.feed.len() > 5 {
        overlay.feed.remove(0);
    }
}

/// The text of a mission plate, when its file is found: on the classic HUD's lines at the top left and among the modern HUD's
/// messages
fn plate_said(overlay: &mut Overlay, file: &str, game_time: f32) {
    let Some(text) = rogue_reborn::mission::text_of_plate(file) else { return };
    println!("plate text: {text}");
    let now = overlay.plate_clock.elapsed().as_secs_f64();
    overlay.plate_lines.get_mut().push(&text, now);
    overlay.status.get_mut().push_kind(&text, game_time + CHAT_SHOWN, game_time, StatusKind::Text);
}

/// Whether the kill feed's line for a fall joins the modern HUD's messages at the top centre.
/// Playing alone, a fall the player is in (their kill, their death) is said there by the player's
/// own status line in other words (KILLED BY A TERRORIST), so its feed line is not said again; one
/// in the same words (`same_words`: friendly fire) joins, and the stack makes the two one line that
/// lasts as long as the feed's.
pub fn feed_joins_messages(killer: Option<usize>, victim: usize, me: usize, alone: bool, same_words: bool) -> bool {
    !(alone && (killer == Some(me) || victim == me)) || same_words
}

/// Who calls man down for `victim`'s fall, with the call on or off (`Toggles::calls_man_down`)
pub fn fall_call(calls: bool, team: &[usize], others: &[(u32, Vec<usize>)], victim: usize, up: &dyn Fn(usize) -> bool) -> Option<voice::ManDownCall> {
    calls.then(|| voice::man_down_call(team, others, victim, up)).flatten()
}

/// The kill feed's line for a kill, the names as the game had them when it happened. `team` is
/// the slots of the player's team, the player's among them.
pub fn feed_text(killer: Option<usize>, victim: usize, cause: sim::Cause, killer_name: &str, victim_name: &str, team: &[usize]) -> String {
    // A team kill alone with the team is no kill: it is said as friendly fire
    let teamkill = killer.is_some_and(|k| k != victim && team.contains(&k)) && team.contains(&victim);
    match (killer, cause) {
        _ if teamkill => format!("Friendly fire: {victim_name} down"),
        (Some(_), sim::Cause::HeadShot) => format!("{killer_name} HEAD SHOT {victim_name}"),
        (Some(_), sim::Cause::Shot) => format!("{killer_name} SHOT {victim_name}"),
        (Some(_), sim::Cause::Grenade) => format!("{killer_name} BLEW UP {victim_name}"),
        (_, sim::Cause::Terrorist) => format!("A TERRORIST SHOT {victim_name}"),
        (_, sim::Cause::Vehicle) => format!("{victim_name} down"),
        (None, _) => format!("{victim_name} KILLED THEMSELVES"),
    }
}

/// What a near blast leaves the player with besides the shake and the knock of the head: a white veil
/// over the view, a ring and a thump in the ears and dulled sound for a while. All of it is added
/// by the setting `blast_whiteout`, off by default, as the shake and the knock are. What the original does
/// is the sim's (`Sim::blast_senses`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlastFeel {
    pub veil: f32,
    /// The ring's seconds and loudness
    pub ring: Option<(f32, f32)>,
    pub thump: Option<f32>,
    pub deaf: f32,
    /// How dull the sound goes (see `sound::stunned_after`)
    pub stunned: f32,
}

/// What a blast that shakes the player `shake` hard and veils the view `veil` leaves, with the
/// setting `blast_whiteout` `on` or off. It takes less of a blast to stun the ears than to shake
/// the view.
pub fn blast_feel(on: bool, shake: f32, veil: f32) -> BlastFeel {
    if !on {
        return BlastFeel { veil: 0.0, ring: None, thump: None, deaf: 0.0, stunned: 0.0 };
    }
    let s = shake.min(1.0);
    if shake <= 0.1 {
        return BlastFeel { veil, ring: None, thump: None, deaf: 0.0, stunned: 0.0 };
    }
    BlastFeel { veil, ring: Some((3.5 * s + 1.0, 0.2 * s)), thump: Some(s), deaf: s, stunned: (shake * 2.0).min(1.0) }
}

/// A near blast's shake, squint and knock of the head, `on` with the setting `blast_whiteout`, and what else it
/// leaves
fn blast_knock(pview: &mut PlayerView, on: bool, shake: f32, veil: f32, seed: u64) -> BlastFeel {
    let most = pview.pitch_limit();
    let feel = blast_feel(on, shake, veil);
    if on {
        pview.shake = pview.shake.max(shake);
        // The blast knocks the head: where the player points jumps, and drops
        if let Some((turn, drop)) = pview.concussion.hit(shake, seed) {
            pview.camera.yaw += turn;
            pview.camera.pitch = (pview.camera.pitch - drop).clamp(-most, most);
        }
    }
    feel
}

/// Turns the view by a stun's kick
fn kick_view(pview: &mut PlayerView, kick: [f32; 2]) {
    let most = pview.pitch_limit();
    // A view that watches takes the man's own look, his kick with it
    if pview.watching {
        return;
    }
    pview.camera.yaw += kick[0];
    pview.camera.pitch = (pview.camera.pitch + kick[1]).clamp(-most, most);
}

/// A bullet's stun as the setting `blast_whiteout` shows it: a shake, and what else it leaves
fn stun_shake(pview: &mut PlayerView, on: bool, level: u8) -> BlastFeel {
    let (shake, veil) = sim::stun_show(level);
    if on {
        pview.shake = pview.shake.max(shake);
    }
    blast_feel(on, shake, veil)
}

/// The view and the ears take what a blast or a stun leaves
fn feel_blast(pview: &mut PlayerView, audio: &mut Audio, feel: BlastFeel) {
    pview.veil = pview.veil.max(feel.veil);
    pview.deaf = pview.deaf.max(feel.deaf);
    // Heard at the frame's end, once (`PlayerView::due_ring`)
    if let Some(ring) = feel.ring {
        pview.ring_later(ring);
    }
    if let Some(snd) = audio.sound.as_mut() {
        if let Some(strength) = feel.thump {
            snd.thump(strength);
        }
        // Never less stunned than what is left of an earlier blast
        if feel.stunned > 0.0 && feel.stunned >= sound::stunned_after(pview.stun.0, pview.stun.1) {
            pview.stun = (feel.stunned, 0.0);
        }
    }
}

/// Whose body a bullet struck
#[derive(Clone, Copy, Debug)]
pub(crate) enum Struck {
    Character(usize),
    Operative(usize),
}

#[allow(clippy::too_many_arguments)]
fn lay_wound(scene: &mut Scene, sim: &sim::Sim, assets: &Assets, who: Struck, zone: u8, from: [f32; 3], at: Option<[f32; 3]>, now: f32) -> bool {
    match who {
        Struck::Character(npc) => wound_character(scene, sim, npc, zone, from, at, now),
        Struck::Operative(slot) => wound_operative(scene, sim, assets, slot, zone, from, at),
    }
}

/// What a sound of the game is played as, and its own priority if it has one: a woman's landing
/// and hit grunt are her own sounds, the grunt has its priority, and an operative's 3-D cry is
/// not played in a game played alone (the man a player controls grunts, an AI man's line is the
/// radio's); `None` when it is not played
fn sound_to_play(name: String, by: Option<sim::SoundBy>, sex_of: &dyn Fn(usize) -> rogue_reborn::actor::Sex, alone: bool) -> Option<(String, Option<u8>)> {
    use rogue_reborn::actor::Sex;
    if alone && sim::is_operative_cry(&name) {
        return None;
    }
    let female = matches!(by, Some(sim::SoundBy::Player(slot)) if sex_of(slot) == Sex::Female);
    Some(match name.as_str() {
        sim::LANDING_SOUND if female => (sim::LANDING_SOUND_FEMALE.to_string(), None),
        sim::HIT_GRUNT if female => (sim::HIT_GRUNT_FEMALE.to_string(), Some(sound::HIT_GRUNT_PRIORITY)),
        sim::HIT_GRUNT => (name, Some(sound::HIT_GRUNT_PRIORITY)),
        // A thrown door piece's sound is nobody's
        "C_GRMET.WAV" | "C_GRWOD.WAV" | "C_GRCON.WAV" | "C_GREAR.WAV" | "F_GRMUD1.WAV" if by.is_none() => (name, Some(sound::PIECE_PRIORITY)),
        _ => (name, None),
    })
}

/// A new round leaves nothing of the last: nor do glass events of the last, still waiting to be drawn, do anything
pub(crate) fn leave_round(scene: &mut Scene, events: &mut Vec<sim::Event>) {
    scene.decals.clear();
    scene.pools.clear();
    scene.player_pools.clear();
    scene.wounds.clear();
    scene.corpses.clear();
    scene.cracks.clear();
    scene.fractures.clear();
    scene.wounding = None;
    scene.muzzle_smoke.clear();
    scene.sprays.new_round();
    events.retain(|e| !matches!(e, sim::Event::Glass { .. } | sim::Event::Crack { .. }));
}

/// The shots of these events owe their puffs at the muzzle
fn owe_smoke(scene: &mut Scene, sim: &sim::Sim, events: &[sim::Event]) {
    for owner in smoke_owners(sim, events) {
        *scene.muzzle_smoke.entry(owner).or_default() += 1;
    }
}

/// What the drawing of hits and broken panes goes by this frame
pub(crate) struct Marks<'a> {
    pub blood: bool,
    pub fx_extras: bool,
    pub realistic: bool,
    pub decal_surface: Option<Surface>,
    pub surfaces: &'a stp::Surfaces,
    pub has_hole: &'a dyn Fn(Surface, usize) -> bool,
    pub now: f32,
}

/// Lays a wound on a man, where his shot struck if that is known
pub(crate) type Lay<'a> = dyn FnMut(&mut Scene, &sim::Sim, Struck, u8, [f32; 3], Option<[f32; 3]>) -> bool + 'a;

/// A hit on a man that waits for the shot that tells where it struck
#[derive(Clone, Copy, Debug)]
pub struct Wounding {
    who: Struck,
    /// The hit zone, or `NO_ZONE`
    zone: u8,
    from: [f32; 3],
    /// With blood off the hit is drawn at once, and only its shot is still to come
    drawn: bool,
}

/// No hit zone was found for the man
const NO_ZONE: u8 = 0;

/// The place of the part of a man hit in `zone`, how far the part reaches out to its side, and the way he faces
fn struck_part(sim: &sim::Sim, who: Struck, zone: u8, now: f32) -> Option<([f32; 3], f32, [f32; 3])> {
    let chars = sim.characters.as_ref()?;
    let name = wound::zone_bone(zone)?;
    let (model, skeleton, bones, place) = match who {
        Struck::Character(npc) => {
            let body = sim.npcs.get(npc)?;
            let (model, rig) = chars.body(body);
            let bones = chars.bones(body, now, sim.fall_clock(), sim::characters::Characters::idle_frame(body, now))?;
            (model, &rig?.skeleton, bones, chars.placement(body))
        }
        Struck::Operative(slot) => {
            let (bones, place) = sim.hit_pose(slot)?;
            (&chars.model, &chars.rig.as_ref()?.skeleton, bones, place)
        }
    };
    let bone = skeleton.bones.iter().position(|b| b.name == name)?;
    Some((place.to_world(bones.get(bone)?.pos), model.bone_reach(skeleton, bone), place.forward()))
}

/// The puff of a hit that marks no wound: at the struck part, moved out of the struck side by the part's own reach and
/// blown that way. The struck side is the one of the body's four that is nearest the way to the shooter.
fn part_puff(sim: &sim::Sim, w: Wounding, now: f32) -> Option<impact::Puff> {
    let (part, reach, forward) = struck_part(sim, w.who, w.zone, now)?;
    let way = wound::drop_heading(forward, [w.from[0] - part[0], w.from[1] - part[1], w.from[2] - part[2]]);
    let at = [0, 1, 2].map(|k| part[k] + way[k] * reach);
    Some(impact::wound_puff(at, way, shot_seed(w.from, at)))
}

/// The puff of a hit with no zone found, where the shot ended, blown toward the side he was shot from
fn point_puff(sim: &sim::Sim, w: Wounding, end: [f32; 3]) -> impact::Puff {
    let toward = unit3([w.from[0] - end[0], 0.0, w.from[2] - end[2]]);
    let way = match w.who {
        Struck::Operative(slot) => sim.hit_pose(slot).map_or(toward, |(_, place)| wound::drop_heading(place.forward(), toward)),
        Struck::Character(_) => toward,
    };
    impact::wound_puff(end, way, shot_seed(w.from, end))
}

/// The shot of the hit `w`, ending at `end`: the wound is laid, and a hit that marks none puffs
fn shot_of(scene: &mut Scene, sim: &sim::Sim, marks: &Marks, lay: &mut Lay, w: Wounding, end: [f32; 3]) {
    if w.zone == NO_ZONE {
        scene.effects.puffs.push(point_puff(sim, w, end));
    } else if !w.drawn && !lay(scene, sim, w.who, w.zone, w.from, Some(end)) {
        scene.effects.puffs.extend(part_puff(sim, w, marks.now));
    }
}

/// A hit on a man: its blood, and with blood off its puff, no wound being laid
fn man_hit(scene: &mut Scene, sim: &sim::Sim, marks: &Marks, who: Struck, zone: u8, from: [f32; 3]) {
    let w = Wounding { who, zone, from, drawn: !marks.blood };
    if marks.blood {
        match who {
            Struck::Character(npc) => bleed(scene, sim, npc, zone, from, marks.now),
            Struck::Operative(slot) => bleed_operative(scene, sim, slot, zone, from),
        }
    } else {
        scene.effects.puffs.extend(part_puff(sim, w, marks.now));
    }
    scene.wounding = Some(w);
}

/// What one event draws of the hits on men, on the level and on panes. True when a hit on the level threw the
/// debris of `fx_extras`.
pub(crate) fn drawn_event(scene: &mut Scene, sim: &sim::Sim, marks: &Marks, lay: &mut Lay, event: &sim::Event, pellets: u32) -> bool {
    let &Marks { blood, fx_extras, .. } = marks;
    // The body hit holds only for the shot that comes right after it, which may come with the next packet
    if !matches!(event, sim::Event::Shot { .. } | sim::Event::CharacterShot { .. }) {
        no_shot_came(scene, sim, marks, lay);
    }
    match *event {
        sim::Event::BodyHit { npc, zone, from } => man_hit(scene, sim, marks, Struck::Character(npc), zone, from),
        sim::Event::OperativeHit { player, zone, from } => man_hit(scene, sim, marks, Struck::Operative(player), zone, from),
        sim::Event::ManHit { player, from } => scene.wounding = Some(Wounding { who: Struck::Operative(player), zone: NO_ZONE, from, drawn: false }),
        // The shots' own events say where the bullet struck
        sim::Event::Shot { start, end, hit_character, .. } => {
            let hit = scene.wounding.take();
            // A round that went through a man ends past him: no blood at its end
            let passed = std::mem::take(&mut scene.round_passed);
            if let Some(w) = hit {
                shot_of(scene, sim, marks, lay, w, end);
            }
            // A hit on a player's body (a character's bled with its `BodyHit`): drops of blood
            // thrown on the way the bullet was going (class 1, a bullet). Ours, with
            // `fx_extras`: a stain on the level behind any body hit.
            if hit_character && blood {
                let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                if len > 1e-3 {
                    let dir = [d[0] / len, d[1] / len, d[2] / len];
                    if !passed && hit.is_none_or(|w| w.zone == NO_ZONE) {
                        scene.effects.blood_spray(end, dir, 1, shot_seed(start, end));
                    }
                    if fx_extras {
                        stick_wound(scene, sim, end, dir);
                    }
                }
            }
        }
        sim::Event::CharacterShot { end, .. } => {
            scene.round_passed = false;
            if let Some(w) = scene.wounding.take() {
                shot_of(scene, sim, marks, lay, w, end);
            }
        }
        // The bullet struck the level: leave a hole, and with the `fx_extras` setting (ours,
        // off by default) throw some debris
        sim::Event::BulletHit { point, normal, dir, surface, ref material, seed, pane, .. } => {
            let record = marks.decal_surface.map_or_else(|| hit_record(marks.surfaces, material, surface), record_of_surface);
            let surface = marks.decal_surface.unwrap_or(surface);
            let mut sparked = false;
            if fx_extras {
                sparked = scene.effects.impact(surface, point, normal, dir, seed);
            } else if !pane {
                // A pane's own comes with its strike (`Event::Crack`, `Event::Glass`)
                let (room, object) = struck_face(sim, point, dir);
                let face = (material != "?").then_some(material.as_str()).or(object);
                throw_up(scene, record, face, room, point, normal, seed);
            }
            if marks.realistic {
                let variant = (seed >> 33) as usize % HOLE_VARIANTS;
                if surface != Surface::Glass && (marks.has_hole)(surface, variant) {
                    let roll = ((seed >> 20) & 0xFFFF) as f32 / 65536.0;
                    let decal = impact::Decal::new(point, normal, surface, true, variant, roll);
                    stick_hole(scene, sim, decal, point, normal);
                }
            } else {
                // The original's table picks by the material number: wood, metal, glass and
                // plain holes, or none
                // A pane's hole comes with its crack (`Event::Crack`), and only for glass that
                // holds against bullets
                let art = impact::hole_for_code(record).filter(|_| !pane);
                if let Some(art) = art.filter(|a| (marks.has_hole)(a.surface(), 0)) {
                    for hole in impact::holes_of_hit(point, normal, art, pellets, seed) {
                        stick_hole(scene, sim, hole, point, normal);
                    }
                }
            }
            return sparked;
        }
        // A pane was struck and holds: it is cut at its first strike and keeps the pieces
        sim::Event::Crack { pane, at, dir, by } if pane < sim.panes.len() => {
            let faces = sim.pane_faces(pane);
            let detail = scene.detail();
            scene.cracks.strike_with(pane, || glass::Cut::new(&faces, at, by, detail, crack_seed(pane, at)));
            // Glass that holds against bullets takes a bullet hole too
            if by == glass::Strike::Bullet && sim.panes[pane].kind != glass::Kind::Standard && (marks.has_hole)(Surface::Glass, 0) {
                if let Some(normal) = pane_normal(&faces, dir) {
                    for mut hole in impact::holes_of_hit(at, normal, HoleArt::Glass, pellets, crack_seed(pane, at)) {
                        hole.pane = Some(pane);
                        stick_hole(scene, sim, hole, at, normal);
                    }
                }
            }
            if by == glass::Strike::Bullet && !fx_extras {
                throw_up_pane(scene, sim, pane, at, dir);
            }
        }
        sim::Event::Glass { pane, at, dir, seed, by, damage } if pane < sim.panes.len() => {
            // The holes in the pane go with it
            let panes = &sim.panes[pane];
            scene.decals.retain(|d| d.pane != Some(pane));
            // The pieces it was cut into, else cut now, fly
            let faces = sim.pane_faces(pane);
            let detail = scene.detail();
            let cut = scene.cracks.take(pane).unwrap_or_else(|| glass::Cut::new(&faces, at, by, detail, crack_seed(pane, at)));
            scene.fractures.push(glass::Fracture::new(panes.material, panes.opacity, &cut.pieces(&faces), by, at, damage, detail == 0, seed));
            if by == glass::Strike::Bullet && !fx_extras {
                throw_up_pane(scene, sim, pane, at, dir);
            }
        }
        _ => {}
    }
    false
}

/// No shot followed the hit that waits for one: the zone's bone stands for its place
fn no_shot_came(scene: &mut Scene, sim: &sim::Sim, marks: &Marks, lay: &mut Lay) {
    let Some(w) = scene.wounding.take().filter(|w| w.zone != NO_ZONE) else { return };
    // The round went on past him
    scene.round_passed = true;
    if w.drawn {
        return;
    }
    if !lay(scene, sim, w.who, w.zone, w.from, None) {
        scene.effects.puffs.extend(part_puff(sim, w, marks.now));
    }
}

pub fn handle_events(events: Vec<sim::Event>, pass: EventPass, sim: &mut sim::Sim, audio: &mut Audio, pview: &mut PlayerView,
                     overlay: &mut Overlay, scene: &mut Scene) {
    let EventPass { args, assets, me, team, others, sex_of, pitch_of, game_time, watch_pose, player_ejector, blood, fx_extras, blast_whiteout, near_miss_whiz, corpse_wounds, says_falls, man_down_call, alone, projected: _ } = pass;
    // Who fires in these events: what sounds with a shot of theirs is gun-fire, for the session log
    let fired: Vec<sim::SoundBy> = events.iter().filter_map(|e| match e {
        sim::Event::Shot { player, .. } => Some(sim::SoundBy::Player(*player)),
        sim::Event::CharacterShot { npc, .. } => Some(sim::SoundBy::Npc(*npc)),
        _ => None,
    }).collect();
    let pellets = pellets_of(sim, &events);
    if !overlay.gate.showing() {
        owe_smoke(scene, sim, &events);
    }
    let has_hole = |surface: Surface, variant: usize| assets.hole_tex.contains_key(&(surface, variant));
    let mut lay = |scene: &mut Scene, sim: &sim::Sim, who, zone, from, at| lay_wound(scene, sim, assets, who, zone, from, at, game_time);
    // (a burst whose rounds left together sounds once)
    for (event, pellets) in events.into_iter().zip(pellets) {
        let marks = Marks { blood, fx_extras, realistic: args.realistic_decals, decal_surface: args.decal_surface, surfaces: audio.footsteps.surfaces(), has_hole: &has_hole, now: game_time };
        let sparked = drawn_event(scene, sim, &marks, &mut lay, &event, pellets);
        match event {
            sim::Event::Sound { name, at, gain, by } => {
                let Some((name, priority)) = sound_to_play(name, by, sex_of, alone) else { continue };
                if let Some(snd) = audio.sound.as_mut() {
                    let (maker, gunfire) = sound::maker(by, &fired);
                    let snd = if gunfire { snd.from(maker).gunfire() } else { snd.from(maker) };
                    // A character's shot is a sound like any other here: it is told by its gun's lines
                    let shot = sim.characters.as_ref().is_some_and(|c| c.weapons.iter().any(|(_, w)| rogue_reborn::foley::is_gun_line(w, &name)));
                    let snd = if shot { snd.weapon() } else { snd };
                    match at {
                        Some(p) if voice::is_spoken(&name) => snd.play_speech_at(&name, p, listener_of(pview.ears()), gain),
                        Some(p) => match priority.or_else(|| sim.door_sound_priority(&name)).or_else(|| sim.small_sounds.then(|| sim::small_sounds::priority(&name, by, me)).flatten()) {
                            Some(priority) => snd.play_at_priority(&name, p, listener_of(pview.ears()), gain, priority),
                            None => snd.play_at(&name, p, listener_of(pview.ears()), gain),
                        },
                        None => snd.play(&name, gain),
                    }
                }
            }
            sim::Event::CharacterLanding { name, at, by } => {
                if let Some(snd) = audio.sound.as_mut() {
                    let (maker, _) = sound::maker(by, &fired);
                    match sim::small_sounds::priority(&name, by, me) {
                        Some(priority) => snd.from(maker).play_at_priority(&name, at, listener_of(pview.ears()), 1.0, priority),
                        None => snd.from(maker).play_at(&name, at, listener_of(pview.ears()), 1.0),
                    }
                }
            }
            sim::Event::HitSound { name, at, by, time } => {
                let Some((name, _)) = sound_to_play(name, by, sex_of, alone) else { continue };
                if let Some(snd) = audio.sound.as_mut() {
                    let (maker, gunfire) = sound::maker(by, &fired);
                    let snd = if gunfire { snd.from(maker).gunfire() } else { snd.from(maker) };
                    snd.play_hit(&name, at, listener_of(pview.ears()), time, sim.time);
                }
            }
            sim::Event::Bounce { flight, name, at, gain, by } => {
                let Some((name, _)) = sound_to_play(name, by, sex_of, alone) else { continue };
                if let Some(snd) = audio.sound.as_mut() {
                    snd.play_bounce(flight, &name, at, listener_of(pview.ears()), gain);
                }
            }
            sim::Event::BlastSound { name, heard_at, room, gain, by, .. } => {
                let Some((name, _)) = sound_to_play(name, by, sex_of, alone) else { continue };
                if let Some(snd) = audio.sound.as_mut() {
                    let (maker, gunfire) = sound::maker(by, &fired);
                    let snd = if gunfire { snd.from(maker).gunfire() } else { snd.from(maker) };
                    snd.play_at_in_room(&name, heard_at, room, listener_of(pview.ears()), gain);
                }
            }
            sim::Event::PlacedSound { key, name, at, range, on } => {
                if let Some(snd) = audio.sound.as_mut() {
                    // A start over takes the place of the one still playing
                    snd.stop_placed(key);
                    if on {
                        snd.play_placed(key, &name, at, range, listener_of(pview.ears()));
                    }
                }
            }
            sim::Event::PlateText(file) => plate_said(overlay, &file, game_time),
            sim::Event::Gear(cue) => {
                if alone {
                    audio.gear_cue(sim, me, &cue, listener_of(pview.ears()));
                }
            }
            sim::Event::Log(line) => {
                println!("{line}");
                // The latest, for the debug dump
                overlay.recent_log.push(line);
            }
            sim::Event::Shot { player, start, end, hit_character, .. } => {
                if corpse_wounds && blood {
                    if let Some((npc, zone, at)) = corpse_struck(sim, start, end, game_time) {
                        wound_character(scene, sim, npc, zone, start, Some(at), game_time);
                    }
                }
                if player == me {
                    pview.hit_marker_until = if hit_character { game_time + 0.1 } else { 0.0 };
                }
                // The gun's place is known only when it is drawn, so the casings wait for that
                if player_ejector.is_some() && !overlay.gate.showing() {
                    *scene.casing_pending.entry(player).or_default() += 1;
                }
                let gun = sim.players.get(player).and_then(|p| p.arms.weapon()).or(assets.weapon_def.as_ref());
                audio.fired(rogue_reborn::body_fall::Who::Player(player), gun.and_then(|w| w.shell_sound.clone()));
                if let (Some((name, at)), Some(snd)) = (sim.heard_shot(&event, me, alone), audio.sound.as_mut()) {
                    // The player's own gun plays as the full-auto loop does, unpanned: the mixer's
                    // pan would make a single shot or a burst quieter than the loop (not his body
                    // while he watches: the AI plays it, and it is heard where it is)
                    let snd = snd.from(format!("p{player}"));
                    if rogue_reborn::foley::is_own(sim, me, player) {
                        snd.play_as(rogue_reborn::sound::Class::Gunshot, &name, 1.0);
                    } else {
                        snd.play_3d(rogue_reborn::sound::Class::Gunshot, &name, at, Some(rogue_reborn::sound::Follow::Player(player)), listener_of(pview.ears()), 1.0);
                    }
                }
            }
            // A character fired: its muzzle flashes, here as on the server
            sim::Event::CharacterShot { npc, start, end } => {
                let gun = sim.npcs.get(npc).and_then(|n| n.weapon).and_then(|w| sim.characters.as_ref()?.weapons.get(w));
                audio.fired(rogue_reborn::body_fall::Who::Npc(npc), gun.and_then(|(_, w)| w.shell_sound.clone()));
                if corpse_wounds && blood {
                    if let Some((body, zone, at)) = corpse_struck(sim, start, end, game_time) {
                        wound_character(scene, sim, body, zone, start, Some(at), game_time);
                    }
                }
                // A bullet passing close by the player that did not hit them whizzes
                if near_miss_whiz && sim.players.get(me).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0) {
                    let feet = sim.players[me].player.pos;
                    if let Some(at) = sim::original_ai::near_miss_point(start, end, feet) {
                        if let Some(snd) = audio.sound.as_mut() {
                            snd.from(format!("n{npc}")).gunfire().play_at(WHIZ_SOUND, at, listener_of(pview.ears()), 1.0);
                        }
                    }
                }
                if let Some(n) = sim.npcs.get_mut(npc) {
                    n.last_shot = game_time;
                    if n.weapon.and_then(|w| assets.held_ejectors.get(w)).is_some_and(Option::is_some) && !overlay.gate.showing() {
                        *scene.casing_pending.entry(NPC_OWNERS + npc).or_default() += 1;
                    }
                }
            }
            sim::Event::BulletHit { point, surface, material, dist, seed, .. } => {
                let surface = args.decal_surface.unwrap_or(surface);
                // The sound is the one the map's .stp code for the texture gives (`Surface` above is
                // only for the realistic hole and the debris); with no code, none
                let surfaces = audio.footsteps.surfaces();
                let hit_sound = hit_sound_of(surfaces, &material, seed);
                let code = surfaces.code_of(&material).unwrap_or("-").to_string();
                println!("t={game_time:.2} shot hit {surface:?} ({material}, {code}) at {dist:.0} units{}, sound {}", if sparked { ", sparks" } else { "" }, hit_sound.unwrap_or("none"));
                if let Some(name) = hit_sound {
                    audio.note_hit_sound(name);
                    if let Some(snd) = audio.sound.as_mut() {
                        snd.from("bullet").gunfire().play_at(name, point, listener_of(pview.ears()), 1.0);
                    }
                }
            }
            // Drawn above (`drawn_event`)
            sim::Event::Crack { .. } | sim::Event::Glass { .. } | sim::Event::BodyHit { .. } | sim::Event::OperativeHit { .. } | sim::Event::ManHit { .. } => {}
            sim::Event::Blast { point, normal, surface, on_surface, seed, kind, scale } => {
                // The original's light patch, whatever the effect
                lay_spotlight(scene, sim, point, normal, kind, scale, pass.projected);
                match kind {
                    BlastKind::Flash => flash_effects(scene, sim, point, normal, seed, pass.projected),
                    BlastKind::Breach => scene.effects.puffs.extend(impact::breach_effect(point, normal, seed, scene.effects.sizes)),
                    BlastKind::Frag | BlastKind::Fuel => {
                        let reach = blastlight::reach(&sim.world);
                        scene.effects.explosion(point, normal, seed, on_surface, fx_extras, scale, &reach);
                        // Ours (the setting `dynamic_blast_light`): the light sits a little off
                        // the surface, as far as there is room
                        let n = unit3(normal);
                        let lift = reach(point, n, 60.0).map_or(60.0, |hit| hit * 0.5);
                        let at = [point[0] + n[0] * lift, point[1] + n[1] * lift, point[2] + n[2] * lift];
                        scene.blast_lights.push(blastlight::BlastLight::new(at, &sim.world.solid_tris_near(at, blastlight::RADIUS), &blastlight::shaded(&sim.world)));
                        if scene.blast_lights.len() > blastlight::MOST {
                            scene.blast_lights.remove(0);
                        }
                        // The scorch mark: a breaching charge leaves none
                        if on_surface && surface != Surface::Glass {
                            let roll = ((seed >> 20) & 0xFFFF) as f32 / 65536.0;
                            let near = sim.world.solid_tris_near(point, impact::SCORCH_SIZE);
                            let mark = impact::Decal::scorch(point, normal, impact::SCORCH_SIZE, (seed >> 33) as usize % SCORCH_VARIANTS, roll).laid_on_faces(&near);
                            scene.blast_scorch(mark, pass.projected);
                        }
                    }
                }
            }
            // A smoke grenade's cloud is drawn from its canister (`Effects::smoke_step`)
            sim::Event::Smoke { .. } => {}
            // A flash and a bang: the flashbang's own effect, and nothing else of a blast
            sim::Event::Flash { point, normal, seed } => {
                lay_spotlight(scene, sim, point, normal, BlastKind::Flash, 1.0, pass.projected);
                flash_effects(scene, sim, point, normal, seed, pass.projected);
            }
            // A flashbang before a man's eyes, whoever he is: his view and ears keep it, and the view
            // shows it while it is on him (see flash.rs), and while he is watched through his eyes
            sim::Event::PlayerFlash { player, seconds, whiteout, point } => {
                let roll = flash_roll(point, game_time, player);
                let ringing = rogue_reborn::flash::ringing_seconds(seconds >= grenade::BLIND_SECONDS, roll);
                pview.flashed(player, seconds, whiteout, point, sim.flash_in_sight(player, point), ringing);
            }
            // A bullet's stun kicks where he points, and shows and sounds as a blast's stun does
            sim::Event::Stunned { player, level, kick } if player == me && watch_pose.is_none() => {
                kick_view(pview, kick);
                if level > 0 {
                    let feel = stun_shake(pview, blast_whiteout, level);
                    feel_blast(pview, audio, feel);
                }
            }
            sim::Event::Stunned { .. } => {}
            // Not while watching: the view and the ears are elsewhere
            sim::Event::PlayerBlast { player, shake: s, veil: v } if player == me && watch_pose.is_none() => {
                let feel = blast_knock(pview, blast_whiteout, s, v, (game_time * 1000.0) as u64);
                feel_blast(pview, audio, feel);
            }
            // What happened to other players, or near the body of one watching, is not felt
            // here
            sim::Event::PlayerBlast { .. } => {}
            // The sim has the pieces; the frame draws them from there
            sim::Event::DoorDebris { .. } => {}
            // Named as they were when it happened, whoever has their slots now
            sim::Event::Kill { killer, victim, cause, killer_name, victim_name, .. } => {
                if says_falls {
                    let text = feed_text(killer, victim, cause, &killer_name, &victim_name, team);
                    let color = if victim == me { [1.0, 0.35, 0.3] } else if killer == Some(me) { [1.0, 0.85, 0.3] } else { [1.0, 1.0, 1.0] };
                    // The modern HUD's one place for messages (the original's style draws the feed)
                    let said = &sim.players[me].message.0;
                    if feed_joins_messages(killer, victim, me, alone, said.eq_ignore_ascii_case(&text)) {
                        overlay.status.get_mut().push_kind(&sentence_case(&text), game_time + FALL_SHOWN, game_time, StatusKind::Fall);
                    }
                    overlay.feed.push((game_time + FALL_SHOWN, text, color));
                    if overlay.feed.len() > 5 {
                        overlay.feed.remove(0);
                    }
                }
                if victim == me {
                    pview.killed_by = Some(killer);
                }
                // Anyone falls: a teammate of his says so (ours: the original has no such call).
                // On another team, its leader says its colour first, as in a status report.
                {
                    let up = |s: usize| sim.players.get(s).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0);
                    match fall_call(man_down_call, team, others, victim, &up) {
                        Some(voice::ManDownCall::Own) => audio.say(voice::Line::ManDown, rogue_reborn::actor::Sex::Male, None, victim as u32),
                        Some(voice::ManDownCall::Other { colour, speaker }) => {
                            audio.say_then(voice::Line::Kind(colour), Some(voice::Line::ManDown), sex_of(speaker), pitch_of(speaker), victim as u32);
                        }
                        None => {}
                    }
                }
            }
            // His own team's man to him: the server sends it to no one else
            sim::Event::Radio { to, said, sex, pitch } if to == me => {
                if said.idle {
                    audio.say_when_idle(said.line, said.then, sex, pitch, said.roll);
                } else {
                    audio.say_then(said.line, said.then, sex, pitch, said.roll);
                }
            }
            sim::Event::Radio { .. } => {}
            // Said in the lobby or the round: in the chat, and in the feed for a while
            sim::Event::Chat { name, text, dead, .. } => {
                let line = format!("{}: {text}", lobby::speaker(&name, dead));
                println!("{line}");
                overlay.status.get_mut().push_kind(&line, game_time + CHAT_SHOWN, game_time, StatusKind::Chat);
                overlay.feed.push((game_time + CHAT_SHOWN, line, [0.95, 0.78, 0.2]));
                if overlay.feed.len() > 5 {
                    overlay.feed.remove(0);
                }
                overlay.chat.said(&name, &text, dead);
            }
        }
    }
    // One added ring for all of the frame's blasts
    if let (Some((seconds, gain)), Some(snd)) = (pview.due_ring(), audio.sound.as_mut()) {
        snd.ring(seconds, gain);
    }
}

#[cfg(test)]
mod tests {
    const SHOTGUN: &str = "ST_EQP_SHOT\n\"i.rsb\"\n\"a.rsb\"\n7\n1\n1\t1\t0\t0\n\"s.wav\"\n\"NONE\"\n\"NONE\"\n\"r.wav\"\n\"m.wav\"\n\"NONE\"\n\"long arm\"\n\"shotgun\"\n\"long arm\"\n\"rsw_shotgun.qob\"\n0.00\t-76.00\t11.00\n1.00\n1\n\"12ga. 00 Buckshot\" 4\n\"12ga. 00 Buckshot\"\n2.33\n2.96\n7.38\n10.53\n18.09\n0.80\n2.89\n1.57\n0.33\n1\n1.25\n0\n31\n\"shotgun sight\"\n";

    #[test]
    fn a_hit_on_the_level_takes_the_pellets_of_the_shot_that_follows_it() {
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        for p in &rogue_reborn::demo::player_spawns(2) {
            sim.add_player(*p).unwrap();
        }
        // Slot 1 carries a gun of four pellets a shot, slot 0 the bare gun
        let text = SHOTGUN;
        sim.arm(1, &[(std::rc::Rc::new(rogue_reborn::weapon::parse(text).unwrap()), 3)]);
        let hit = sim::Event::BulletHit { point: [0.0; 3], normal: [0.0, 1.0, 0.0], dir: [0.0, -1.0, 0.0], surface: Surface::Metal, material: String::new(), dist: 1.0, seed: 1, pane: false };
        let shot = |player| sim::Event::Shot { player, start: [0.0; 3], end: [0.0; 3], hit_character: false, burst: 0 };
        assert_eq!(pellets_of(&sim, &[hit.clone(), shot(1), hit.clone(), shot(0), hit.clone()]), [4, 4, 1, 1, 1]);
        // The shotgun smokes, the bare gun does not
        assert_eq!(smoke_owners(&sim, &[shot(1), shot(0)]), [1]);
        // A terrorist's shotgun too
        let shotgun = sim.players[1].arms.weapon().unwrap().clone();
        let Some(mut chars) = sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        chars.weapons.push((String::new(), shotgun));
        sim.npcs = vec![sim::characters::Npc { weapon: Some(chars.weapons.len() - 1), ..Default::default() }];
        sim.characters = Some(chars);
        assert_eq!(smoke_owners(&sim, &[sim::Event::CharacterShot { npc: 0, start: [0.0; 3], end: [0.0; 3] }]), [NPC_OWNERS]);
    }

    use super::*;

    fn surfaces() -> stp::Surfaces {
        let codes = ["SNW", "GRS", "SND", "BRU", "MUD", "ICE", "MWT", "STE", "ELE", "RUG", "MET", "WOD", "GLA"];
        stp::Surfaces::parse(&codes.iter().map(|c| format!("{c}_wall.bmp\t{c}\r\n")).chain(["x_metal.bmp\tRUG\r\n".to_string()]).collect::<String>())
    }

    #[test]
    fn the_hole_goes_by_the_maps_code_for_the_texture_not_its_name() {
        let s = surfaces();
        let art = |texture: &str| impact::hole_for_code(hit_record(&s, texture, Surface::classify(texture)));
        assert_eq!(art("x_metal.bmp"), Some(HoleArt::Simple), "the code is a rug's, whatever the name says");
        assert_eq!(art("MET_wall.bmp"), Some(HoleArt::Metal));
        assert_eq!(art("WOD_wall.bmp"), Some(HoleArt::Wood));
        assert_eq!(art("GLA_wall.bmp"), Some(HoleArt::Glass));
        for code in ["SNW", "GRS", "SND", "BRU", "MUD", "ICE", "MWT", "STE", "ELE"] {
            assert_eq!(art(&format!("{code}_wall.bmp")), None, "{code}");
        }
        assert_eq!(art("not_listed_wood.bmp"), Some(HoleArt::Simple));
    }

    // An object has no texture in the event ("?"): its record's material word says what it is
    #[test]
    fn an_objects_hole_goes_by_its_material_word() {
        let s = surfaces();
        for (word, art) in [("wood", HoleArt::Wood), ("thinmetal", HoleArt::Metal), ("thickmetal", HoleArt::Metal)] {
            let (surface, _) = rogue_reborn::mapobject::material_class(word).unwrap();
            assert_eq!(impact::hole_for_code(hit_record(&s, "?", surface)), Some(art), "{word}");
        }
        assert_eq!(hit_record(&s, "?", Surface::Concrete), -1);
    }

    #[test]
    fn a_shotguns_pair_is_two_of_the_picked_picture() {
        let s = surfaces();
        let art = impact::hole_for_code(hit_record(&s, "MET_wall.bmp", Surface::Concrete)).unwrap();
        let pair = impact::holes_of_hit([0.0; 3], [0.0, 0.0, 1.0], art, 4, 1);
        assert_eq!(pair.iter().map(|h| h.surface).collect::<Vec<_>>(), [Surface::Metal, Surface::Metal]);
    }

    // An operative's hit: the man a player controls grunts, a woman with her own file, at its
    // priority; the 3-D cry the game makes of the hit is not played alone (the radio has the AI
    // man's line), online it is as before. Other sounds pass as they are.
    #[test]
    fn a_piece_of_a_door_striking_the_floor_takes_a_voice_of_its_own_priority() {
        let sex = |_: usize| rogue_reborn::actor::Sex::Male;
        for name in ["C_GRMET.WAV", "C_GRWOD.WAV", "C_GRCON.WAV", "C_GREAR.WAV", "F_GRMUD1.WAV"] {
            assert_eq!(sound_to_play(name.to_string(), None, &sex, true), Some((name.to_string(), Some(sound::PIECE_PRIORITY))));
            // A grenade's bounce has its thrower
            assert_eq!(sound_to_play(name.to_string(), Some(sim::SoundBy::Player(0)), &sex, true), Some((name.to_string(), None)));
        }
    }

    #[test]
    fn an_operatives_hit_is_played_as_the_grunt_of_his_sex_and_the_cry_is_not_played_alone() {
        use rogue_reborn::actor::Sex;
        let by = Some(sim::SoundBy::Player(3));
        let woman = |_: usize| Sex::Female;
        let man = |_: usize| Sex::Male;
        assert_eq!(sound_to_play(sim::HIT_GRUNT.to_string(), by, &man, true), Some((sim::HIT_GRUNT.to_string(), Some(sound::HIT_GRUNT_PRIORITY))));
        assert_eq!(sound_to_play(sim::HIT_GRUNT.to_string(), by, &woman, true), Some((sim::HIT_GRUNT_FEMALE.to_string(), Some(sound::HIT_GRUNT_PRIORITY))));
        assert_eq!(sound_to_play("English/tm_wnd2.wav".to_string(), by, &man, true), None);
        assert_eq!(sound_to_play("English/tm_inc1.wav".to_string(), by, &man, true), None);
        assert_eq!(sound_to_play("English/tm_inc1.wav".to_string(), by, &man, false), Some(("English/tm_inc1.wav".to_string(), None)));
        assert_eq!(sound_to_play("English/re_wnd1.wav".to_string(), by, &man, true), Some(("English/re_wnd1.wav".to_string(), None)));
        assert_eq!(sound_to_play(sim::LANDING_SOUND.to_string(), by, &woman, true), Some((sim::LANDING_SOUND_FEMALE.to_string(), None)));
    }

    // Playing alone, a fall the player is in is said by the player's own status line: the kill
    // feed's line for it does not join the messages a second time. In a server's game every line does.
    // par+: man_down. The call is the same for the player's man, a teammate and a man of a watched team
    #[test]
    fn the_man_down_call_is_the_same_for_the_player_a_teammate_and_another_team() {
        use rogue_reborn::voice::ManDownCall;
        let up = |_| true;
        let others = [(3u32, vec![4usize, 5])];
        for victim in [0, 1, 5] {
            assert_eq!(super::fall_call(false, &[0, 1], &others, victim, &up), None, "no call: {victim}");
        }
        assert_eq!(super::fall_call(true, &[0, 1], &others, 0, &up), Some(ManDownCall::Own), "the player's man");
        assert_eq!(super::fall_call(true, &[0, 1], &others, 1, &up), Some(ManDownCall::Own), "a teammate");
        assert!(matches!(super::fall_call(true, &[0, 1], &others, 5, &up), Some(ManDownCall::Other { speaker: 4, .. })), "another team's man");
    }

    #[test]
    fn a_fall_the_player_is_in_is_said_once_when_playing_alone() {
        let me = 0;
        assert!(!feed_joins_messages(Some(me), 2, me, true, false), "a kill by the player, said as KILLED");
        assert!(!feed_joins_messages(None, me, me, true, false), "the player's own death, said as KILLED BY ...");
        assert!(feed_joins_messages(Some(me), 2, me, true, true), "friendly fire: the same words, merged into one 6 s line");
        assert!(feed_joins_messages(None, 2, me, true, false), "a terrorist shot a teammate");
        assert!(feed_joins_messages(Some(1), 2, me, true, false), "a teammate shot another");
        assert!(feed_joins_messages(Some(me), 2, me, false, false), "a server's game");
    }

    // Friendly fire alone: the player's own line (2.5 s) and the feed's (6 s) are one line for 6 s
    #[test]
    fn friendly_fire_is_one_line_for_the_feeds_six_seconds() {
        let mut stack = rogue_reborn::hud_modern::StatusStack::default();
        let text = feed_text(Some(0), 2, sim::Cause::Shot, "Santiago Arnavisca", "Daniel Bogart", &[0, 1, 2]);
        assert_eq!(text, "Friendly fire: Daniel Bogart down");
        let t = 40.0;
        assert!(feed_joins_messages(Some(0), 2, 0, true, true));
        stack.push_kind(&sentence_case(&text), t + FALL_SHOWN, t, StatusKind::Fall);
        for f in 0..90 {
            stack.push(&sentence_case(&text), t + 2.5, t + f as f32 / 60.0);
        }
        assert_eq!(stack.lines(t + 1.0).len(), 1);
        assert_eq!(stack.lines(t + 5.5).len(), 1, "still up after the player's own 2.5 s");
        assert!(stack.lines(t + FALL_SHOWN).is_empty());
    }

    // A frag's blast does not look or sound as a flashbang does unless the setting asks: with
    // `blast_whiteout` off (the default) no white veil, no ring, no thump and no dulled sound
    #[test]
    fn a_blast_whites_out_and_rings_only_with_the_setting() {
        let off = blast_feel(false, 0.8, 0.6);
        assert_eq!(off, BlastFeel { veil: 0.0, ring: None, thump: None, deaf: 0.0, stunned: 0.0 });
        let on = blast_feel(true, 0.8, 0.6);
        assert_eq!(on.veil, 0.6);
        assert!(on.ring.is_some() && on.thump.is_some() && on.deaf > 0.0 && on.stunned > 0.0);
        // A faint one leaves only its veil, setting on
        assert_eq!(blast_feel(true, 0.05, 0.2), BlastFeel { veil: 0.2, ring: None, thump: None, deaf: 0.0, stunned: 0.0 });
    }

    fn pview() -> PlayerView {
        PlayerView::new(crate::camera::Camera::new(), 170.0, [0.0; 3])
    }

    // By the original nothing shakes, squints or knocks the head at a near blast: all of that goes with the setting
    #[test]
    fn a_blast_shakes_squints_and_knocks_only_with_the_setting() {
        for (on, shake) in [(false, 0.02), (false, 0.5), (false, 1.0), (true, 1.0)] {
            let mut v = pview();
            let feel = blast_knock(&mut v, on, shake, 0.6, 7);
            let moved = v.camera.yaw != 0.0 || v.camera.pitch != 0.0;
            assert_eq!((v.shake > 0.0, moved, v.concussion.daze() > 0.0, feel.ring.is_some()), (on, on, on, on), "{on} {shake}");
            assert_eq!(stun_shake(&mut v, on, 2).veil > 0.0, on);
        }
        let mut v = pview();
        stun_shake(&mut v, false, 2);
        assert_eq!(v.shake, 0.0);
    }

    // With the setting on and a blast that dazes him both happen, and he hears one ring
    #[test]
    fn our_ring_is_left_out_when_the_originals_starts() {
        let mut v = pview();
        v.flashed(0, 2.0, 0.0, [0.0; 3], false, 20.0);
        let feel = blast_knock(&mut v, true, 0.8, 0.6, 7);
        assert!(feel.thump.is_some() && feel.veil > 0.0 && v.shake > 0.0, "{feel:?}");
        v.ring_later(feel.ring.expect("the added ring"));
        assert_eq!(v.due_ring(), None);
        // A ring that has been going a while keeps no later blast's added one quiet
        v.fade_flash(1.0);
        v.ring_later(feel.ring.expect("the added ring"));
        assert_eq!(v.due_ring(), feel.ring);
    }

    // Watching in a game of his own, the view takes the man's look, his kick with it: no second turn
    #[test]
    fn a_watching_view_is_not_kicked_a_second_time() {
        let mut v = pview();
        v.watching = true;
        kick_view(&mut v, [5.0, 5.0]);
        assert_eq!((v.camera.yaw, v.camera.pitch), (0.0, 0.0));
        v.watching = false;
        kick_view(&mut v, [5.0, 5.0]);
        assert_eq!((v.camera.yaw, v.camera.pitch), (5.0, 5.0));
    }

    #[test]
    fn two_blasts_at_once_ring_once_and_not_beside_the_originals() {
        let mut v = pview();
        v.ring_later((4.5, 0.2));
        v.ring_later((2.0, 0.1));
        assert_eq!(v.due_ring(), Some((4.5, 0.2)));
        assert_eq!(v.due_ring(), None);
        // A flash's own starts later in the same frame
        v.ring_later((4.5, 0.2));
        v.flashed(0, 2.0, 0.0, [0.0; 3], false, 20.0);
        assert_eq!(v.due_ring(), None);
    }

    // The sound follows the map's .stp code for the texture, not what its name looks like
    #[test]
    fn a_bullet_hit_sounds_as_the_stp_code_says_not_as_the_texture_is_named() {
        let surfaces = stp::Surfaces::parse("wood_edge_horiz.bmp\tMUD\r\nmetal_wall.bmp\tWOD\r\ngravel.bmp\tSND\r\n");
        for seed in 0..50 {
            assert_eq!(hit_sound_of(&surfaces, "Wood_Edge_Horiz.BMP", seed), Some("C_BLMUD.WAV"));
            assert_eq!(hit_sound_of(&surfaces, "metal_wall.bmp", seed), Some("C_BLWOD.WAV"));
            assert_eq!(hit_sound_of(&surfaces, "gravel.bmp", seed), Some("C_BLEAR.WAV"));
            // A texture the file does not list has no material, and the original plays nothing
            assert_eq!(hit_sound_of(&surfaces, "concrete_wall.bmp", seed), None);
        }
    }

    // ---- Through the event handler ----------------------------------------------------------

    fn demo_sim() -> sim::Sim {
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        for p in &rogue_reborn::demo::player_spawns(2) {
            sim.add_player(*p).unwrap();
        }
        sim
    }

    /// A sim with one pane of `kind`, across z at 100
    fn pane_sim(kind: glass::Kind) -> sim::Sim {
        let mut sim = demo_sim();
        let tri = |p: [[f32; 3]; 3], uv| glass::PaneTri { p, uv };
        let q = [[-50.0, 50.0, 100.0], [50.0, 50.0, 100.0], [50.0, 150.0, 100.0], [-50.0, 150.0, 100.0]];
        let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        sim.panes = vec![glass::Pane { name: "pane0".into(), kind, object: 0, material: 0, opacity: 0.5, tris: vec![tri([q[0], q[1], q[2]], [uv[0], uv[1], uv[2]]), tri([q[0], q[2], q[3]], [uv[0], uv[2], uv[3]])] }];
        sim.broken_at = vec![None];
        sim
    }

    /// The events as a frame draws them, a wound marking its man if `marks_him`: the calls made to lay one
    fn drawn(scene: &mut Scene, sim: &sim::Sim, blood: bool, marks_him: bool, events: &[sim::Event]) -> Vec<Option<[f32; 3]>> {
        let surfaces = stp::Surfaces::default();
        let has_hole = |_: Surface, _: usize| true;
        let marks = Marks { blood, fx_extras: false, realistic: false, decal_surface: None, surfaces: &surfaces, has_hole: &has_hole, now: 1.0 };
        let mut laid = Vec::new();
        let mut lay = |_: &mut Scene, _: &sim::Sim, _, _, _, at| {
            laid.push(at);
            marks_him
        };
        let pellets = pellets_of(sim, events);
        for (event, pellets) in events.iter().zip(pellets) {
            drawn_event(scene, sim, &marks, &mut lay, event, pellets);
        }
        laid
    }

    fn crack(pane: usize, at: [f32; 3]) -> sim::Event {
        sim::Event::Crack { pane, at, dir: [0.0, 0.0, 1.0], by: glass::Strike::Bullet }
    }

    fn broke(pane: usize) -> sim::Event {
        sim::Event::Glass { pane, at: [0.0, 100.0, 100.0], dir: [0.0, 0.0, 1.0], seed: 1, by: glass::Strike::Bullet, damage: 4 }
    }

    #[test]
    fn a_new_round_takes_the_cracks_and_the_queued_glass_of_the_last() {
        let sim = pane_sim(glass::Kind::Safety);
        let mut scene = Scene::default();
        drawn(&mut scene, &sim, true, true, &[crack(0, [0.0, 100.0, 100.0])]);
        assert!(!scene.cracks.is_empty());
        let mut queued = vec![crack(0, [0.0, 100.0, 100.0]), broke(0), sim::Event::Log("kept".into())];
        leave_round(&mut scene, &mut queued);
        assert!(scene.cracks.is_empty() && scene.fractures.is_empty() && scene.decals.is_empty());
        assert_eq!(queued, [sim::Event::Log("kept".into())]);
    }

    #[test]
    fn a_pane_number_the_map_has_not_does_no_harm() {
        let sim = pane_sim(glass::Kind::Safety);
        let mut scene = Scene::default();
        drawn(&mut scene, &sim, true, true, &[crack(1, [0.0; 3]), broke(1), broke(usize::from(u16::MAX))]);
        assert!(scene.cracks.is_empty() && scene.fractures.is_empty() && scene.decals.is_empty());
    }

    // The hit says it is a pane's: its own comes with its strike, whatever has become of the pane since; one that
    // does not say so is the level's, however near a pane it lies
    #[test]
    fn a_panes_hit_is_told_by_the_hit_itself() {
        let sim = pane_sim(glass::Kind::Safety);
        let hit = |pane| sim::Event::BulletHit { point: [0.0, 100.0, 100.0], normal: [0.0, 0.0, -1.0], dir: [0.0, 0.0, 1.0], surface: Surface::Metal, material: String::new(), dist: 1.0, seed: 1, pane };
        let mut gone = pane_sim(glass::Kind::Safety);
        gone.broken_at = vec![Some(0.0)];
        let mut scene = Scene::default();
        drawn(&mut scene, &gone, true, true, &[hit(true)]);
        assert!(scene.effects.hits.smoke.is_empty() && scene.decals.is_empty(), "a pane's");
        let mut scene = Scene::default();
        drawn(&mut scene, &sim, true, true, &[hit(false)]);
        assert!(!scene.effects.hits.smoke.is_empty(), "the level's");
    }

    #[test]
    fn two_strikes_at_one_point_throw_up_each_in_its_own_way() {
        let sim = pane_sim(glass::Kind::Safety);
        let mut scene = Scene::default();
        drawn(&mut scene, &sim, true, true, &[crack(0, [0.0, 100.0, 100.0]), crack(0, [0.0, 100.0, 100.0])]);
        let v: Vec<[f32; 3]> = scene.effects.hits.smoke.iter().map(|p| p.vel()).collect();
        assert_eq!(v.len(), 2);
        assert_ne!(v[0], v[1]);
    }

    #[test]
    fn a_pellet_guns_hit_on_glass_that_holds_leaves_two_holes_which_go_with_the_pane() {
        let sim = pane_sim(glass::Kind::Safety);
        let mut scene = Scene::default();
        let surfaces = stp::Surfaces::default();
        let has_hole = |_: Surface, _: usize| true;
        let marks = Marks { blood: true, fx_extras: false, realistic: false, decal_surface: None, surfaces: &surfaces, has_hole: &has_hole, now: 1.0 };
        let mut lay = |_: &mut Scene, _: &sim::Sim, _, _, _, _| true;
        // At the pane's very edge: one hole of the pair lies beside the glass
        for at in [[0.0, 100.0, 100.0], [49.0, 100.0, 100.0]] {
            drawn_event(&mut scene, &sim, &marks, &mut lay, &crack(0, at), 4);
        }
        assert_eq!(scene.decals.len(), 4);
        assert!(scene.decals.iter().all(|d| d.pane == Some(0)));
        drawn_event(&mut scene, &sim, &marks, &mut lay, &broke(0), 1);
        assert!(scene.decals.is_empty(), "{:?}", scene.decals.len());
    }

    #[test]
    fn every_shot_of_a_shotgun_in_a_frame_owes_its_puff() {
        let mut sim = demo_sim();
        sim.arm(1, &[(std::rc::Rc::new(rogue_reborn::weapon::parse(SHOTGUN).unwrap()), 3)]);
        let shot = |player| sim::Event::Shot { player, start: [0.0; 3], end: [0.0; 3], hit_character: false, burst: 0 };
        let mut scene = Scene::default();
        owe_smoke(&mut scene, &sim, &[shot(1), shot(0), shot(1)]);
        assert_eq!(scene.muzzle_smoke.get(&1), Some(&2));
        assert_eq!(scene.muzzle_smoke.len(), 1);
    }

    /// A sim with a terrorist who stands at the origin, and its player 0
    fn man_sim() -> sim::Sim {
        let mut sim = demo_sim();
        sim.characters = Some(sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc").unwrap());
        sim.npcs = vec![sim::characters::Npc { pos: [0.0; 3], floor: 0.0, yaw: 0.0, ..Default::default() }];
        sim
    }

    /// Where the man's chest is, how far it reaches to its side, and the way he faces
    fn chest(sim: &sim::Sim) -> ([f32; 3], f32, [f32; 3]) {
        let chars = sim.characters.as_ref().unwrap();
        let body = &sim.npcs[0];
        let (model, rig) = chars.body(body);
        let rig = rig.unwrap();
        let bone = rig.skeleton.bones.iter().position(|b| b.name == "Chest").unwrap();
        let bones = chars.bones(body, 1.0, sim.fall_clock(), sim::characters::Characters::idle_frame(body, 1.0)).unwrap();
        let place = chars.placement(body);
        (place.to_world(bones[bone].pos), model.bone_reach(&rig.skeleton, bone), place.forward())
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 0.01)
    }

    // His facing for a hit from the front, the reverse from behind, a quarter turn toward the shooter from a side:
    // the puff starts that far out from the part's place, and flies that way
    #[test]
    fn a_mans_puff_starts_at_the_struck_part_and_goes_out_of_the_struck_side() {
        if rogue_reborn::test_data_missing() {
            return;
        }
        let sim = man_sim();
        let (part, reach, f) = chest(&sim);
        assert!(reach > 1.0);
        let left = [-f[2], 0.0, f[0]];
        for way in [f, [-f[0], 0.0, -f[2]], left, [-left[0], 0.0, -left[2]]] {
            let from = [0, 1, 2].map(|k| part[k] + way[k] * 500.0);
            let mut scene = Scene::default();
            drawn(&mut scene, &sim, true, false, &[sim::Event::BodyHit { npc: 0, zone: 2, from }, sim::Event::CharacterShot { npc: 1, start: from, end: part }]);
            let [puff] = &scene.effects.puffs[..] else { panic!("{} puffs", scene.effects.puffs.len()) };
            let want = [0, 1, 2].map(|k| part[k] + way[k] * reach);
            assert!(close(puff.pos, want), "{:?} for {want:?} of way {way:?}", puff.pos);
            let v = puff.vel();
            let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            assert!((16.0..=24.0).contains(&speed) && close(v.map(|x| x / speed), way), "{v:?} of way {way:?}");
        }
    }

    #[test]
    fn with_blood_off_no_wound_is_laid_and_the_hit_puffs_at_once() {
        if rogue_reborn::test_data_missing() {
            return;
        }
        let sim = man_sim();
        let (part, ..) = chest(&sim);
        let from = [part[0], part[1], part[2] + 500.0];
        let mut scene = Scene::default();
        assert!(drawn(&mut scene, &sim, false, true, &[sim::Event::BodyHit { npc: 0, zone: 2, from }]).is_empty());
        assert_eq!(scene.effects.puffs.len(), 1);
        assert!(drawn(&mut scene, &sim, false, true, &[sim::Event::CharacterShot { npc: 1, start: from, end: part }]).is_empty());
        assert_eq!(scene.effects.puffs.len(), 1, "and no more for its shot");
    }

    // A packet may end between the body hit and its shot
    #[test]
    fn a_body_hit_at_the_end_of_a_batch_waits_for_its_shot() {
        if rogue_reborn::test_data_missing() {
            return;
        }
        let sim = man_sim();
        let (part, ..) = chest(&sim);
        let from = [part[0], part[1], part[2] + 500.0];
        let hit = sim::Event::BodyHit { npc: 0, zone: 2, from };
        let shot = sim::Event::CharacterShot { npc: 1, start: from, end: part };
        for marks_him in [true, false] {
            let mut scene = Scene::default();
            assert!(drawn(&mut scene, &sim, true, marks_him, std::slice::from_ref(&hit)).is_empty());
            assert!(scene.effects.puffs.is_empty());
            assert_eq!(drawn(&mut scene, &sim, true, marks_him, std::slice::from_ref(&shot)), [Some(part)]);
            assert_eq!(scene.effects.puffs.len(), usize::from(!marks_him));
        }
    }

    #[test]
    fn a_hit_on_a_man_with_no_zone_found_puffs_where_the_shot_ends() {
        let sim = demo_sim();
        let end = [0.0, 100.0, 200.0];
        for blood in [true, false] {
            let mut scene = Scene::default();
            let events = [sim::Event::ManHit { player: 1, from: [0.0; 3] }, sim::Event::CharacterShot { npc: 0, start: [0.0; 3], end }];
            assert!(drawn(&mut scene, &sim, blood, true, &events).is_empty(), "no wound to lay");
            let [puff] = &scene.effects.puffs[..] else { panic!("{} puffs", scene.effects.puffs.len()) };
            assert_eq!(puff.pos, end);
        }
    }

    // A round that went on past a man ends elsewhere: no blood where it ends
    #[test]
    fn no_blood_at_the_end_of_a_round_that_went_past_a_man() {
        let sim = demo_sim();
        let shot = sim::Event::Shot { player: 0, start: [0.0; 3], end: [0.0, 100.0, 200.0], hit_character: true, burst: 0 };
        let cry = sim::Event::Sound { name: "C_BHTHT.WAV".to_string(), at: None, gain: 1.0, by: None };
        let mut scene = Scene::default();
        drawn(&mut scene, &sim, true, false, &[cry.clone(), shot.clone()]);
        assert!(!scene.effects.particles.is_empty(), "a hit with no man told sprays at its end");
        let mut scene = Scene::default();
        drawn(&mut scene, &sim, true, false, &[sim::Event::OperativeHit { player: 1, zone: 2, from: [0.0; 3] }, cry, shot]);
        assert!(scene.effects.particles.is_empty());
    }

    // A crate's face has a texture, which its chips show
    #[test]
    fn a_hit_on_an_objects_face_throws_that_faces_texture() {
        let Some((point, sim)) = object_face() else { return };
        let hit = sim::Event::BulletHit { point, normal: [0.0, 1.0, 0.0], dir: [0.0, -1.0, 0.0], surface: Surface::Wood, material: "?".into(), dist: 1.0, seed: 1, pane: false };
        let mut scene = Scene::default();
        drawn(&mut scene, &sim, true, true, &[hit]);
        scene.effects.hits.update(0.05);
        assert!(scene.effects.hits.bits().iter().any(|b| b.face.is_some()), "no chip with the face's texture");
    }

    /// A point on a face with a texture of an object with a record, on the first map that has one, with that map's sim
    fn object_face() -> Option<([f32; 3], sim::Sim)> {
        let maps = std::fs::read_dir("data/map").ok()?.filter_map(|d| d.ok()).flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten()).filter_map(|f| f.ok()).map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "map"));
        let mut maps: Vec<_> = maps.collect();
        maps.sort();
        for map in maps {
            let setup = rogue_reborn::net::proto::Setup { map: map.to_string_lossy().into_owned(), ..rogue_reborn::net::lab::demo_setup() };
            let Ok(sim) = rogue_reborn::net::setup::build_sim(&setup) else { continue };
            for (k, o) in sim.objects.iter().enumerate() {
                let at = [o.at[12], o.at[13] + 500.0, o.at[14]];
                let found = sim.world.bullet_hit(at, [0.0, -1.0, 0.0], 1000.0).filter(|h| h.thing == Some(k) && h.material.and_then(|m| sim.level.picture(m)).is_some());
                if let Some(h) = found {
                    return Some(([at[0], at[1] - h.dist, at[2]], sim));
                }
            }
        }
        None
    }
}
