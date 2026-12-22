use rogue_reborn::{blastlight, casings, glass, grenade, impact, lobby, sim, sound, stp, voice, wound};
use rogue_reborn::impact::Surface;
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
/// The sound a bullet hit on `texture` asks for: the one the map's `.stp` code for the texture
/// gives (see `stp::bullet_hit_sound`), none for a texture the file does not list
fn hit_sound_of(surfaces: &stp::Surfaces, texture: &str, seed: u64) -> Option<&'static str> {
    stp::bullet_hit_sound(surfaces.material_of(texture), seed)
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
fn wound_character(scene: &mut Scene, sim: &sim::Sim, npc: usize, zone: u8, from: [f32; 3], struck: Option<[f32; 3]>, now: f32) {
    let (Some(chars), Some(body)) = (sim.characters.as_ref(), sim.npcs.get(npc)) else { return };
    let (model, Some(rig)) = chars.body(body) else { return };
    let idle = sim::characters::Characters::idle_frame(body, now);
    let Some(bones) = chars.bones(body, now, sim.fall_clock(), idle) else { return };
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
    if let Some((at, dir)) = found {
        scene.wounds.add(npc, wound::lay_wound(model, at, dir));
    }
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
        .filter(|(_, npc)| npc.health.is_dead())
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
fn wound_operative(scene: &mut Scene, sim: &sim::Sim, assets: &Assets, slot: usize, zone: u8, from: [f32; 3], struck: Option<[f32; 3]>) {
    let Some(chars) = sim.characters.as_ref() else { return };
    let Some((bones, place)) = sim.hit_pose(slot) else { return };
    let Some(players) = chars.rig.as_ref() else { return };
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
    if let Some((at, dir)) = found {
        scene.wounds.add_player(slot, wound::lay_wound(model, at, dir));
    }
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

/// The original's light patch of a blast (its FX_spotlight picture) on what is round it, for the
/// effect's first phase (see `impact::spotlight`)
fn lay_spotlight(scene: &mut Scene, sim: &sim::Sim, point: [f32; 3], normal: [f32; 3], kind: BlastKind, scale: f32) {
    let (half, seconds) = impact::spotlight(kind, scale);
    let n = unit3(normal);
    let at = [point[0] + n[0] * 6.0, point[1] + n[1] * 6.0, point[2] + n[2] * 6.0];
    scene.spotlights.push(blastlight::BlastLight::spotlight(at, &sim.world.solid_tris_near(at, half * 1.5), half, seconds));
}

/// A flashbang's own effect, its soot and (ours, the setting `dynamic_blast_light`) its light
fn flash_effects(scene: &mut Scene, sim: &sim::Sim, point: [f32; 3], normal: [f32; 3], seed: u64) {
    scene.effects.flash_burst(point, normal, seed);
    let reach = sim.world.local_raycaster(point, 1500.0);
    // The light sits `FLASH_LIFT` along the direction of the blast, whatever is there
    let n = unit3(normal);
    let at = [point[0] + n[0] * blastlight::FLASH_LIFT, point[1] + n[1] * blastlight::FLASH_LIFT, point[2] + n[2] * blastlight::FLASH_LIFT];
    let blocked = |from: [f32; 3], to: [f32; 3]| {
        let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        dist > 4.0 && reach(from, [d[0] / dist, d[1] / dist, d[2] / dist], dist - 4.0).is_some()
    };
    scene.blast_lights.push(blastlight::BlastLight::flash(at, &sim.world.solid_tris_near(at, blastlight::FLASH_RADIUS), &blocked));
    if scene.blast_lights.len() > blastlight::MOST {
        scene.blast_lights.remove(0);
    }
    // The soot on the surface it went off against: `normal` is the nearest surface's, within 80 units
    if let Some(hit) = sim.world.raycast_hit(point, [-n[0], -n[1], -n[2]], 80.0) {
        let on = [point[0] - n[0] * hit.dist, point[1] - n[1] * hit.dist, point[2] - n[2] * hit.dist];
        let roll = ((seed >> 20) & 0xFFFF) as f32 / 65536.0;
        let near = sim.world.local_raycaster(on, impact::SCORCH_SIZE);
        let mark = impact::Decal::scorch(on, hit.normal, impact::SCORCH_SIZE, (seed >> 33) as usize % SCORCH_VARIANTS, roll).laid_on(&*near);
        impact::push_scorch(&mut scene.decals, mark);
    }
}

/// How many of the latest log lines a debug dump shows
const RECENT_LOG: usize = 60;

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
    /// Whether a fall is said: a line in the kill feed, and a teammate's man-down call. Always in a
    /// server's game; alone only with the `sp_feed` setting, since the original neither shows nor
    /// calls anything when an operative falls
    pub says_falls: bool,
    /// The `man_down_call` setting: a teammate calls out a fall (ours, not the original's)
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

/// Whether the kill feed's line for a fall joins the modern HUD's messages at the top centre.
/// Playing alone, a fall the player is in (their kill, their death) is said there by the player's
/// own status line in other words (KILLED BY A TERRORIST), so its feed line is not said again; one
/// in the same words (`same_words`: friendly fire) joins, and the stack makes the two one line that
/// lasts as long as the feed's.
pub fn feed_joins_messages(killer: Option<usize>, victim: usize, me: usize, alone: bool, same_words: bool) -> bool {
    !(alone && (killer == Some(me) || victim == me)) || same_words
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
        (None, _) => format!("{victim_name} KILLED THEMSELVES"),
    }
}

/// What a blast leaves the player with besides the shake and the knock of the head: a white veil
/// over the view, a ring and a thump in the ears and dulled sound for a while. All of it is ours,
/// the setting `blast_whiteout` (off by default): what the original does to the view and the ears
/// of a player near a blast is not known, and these look and sound as a flashbang does.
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

/// Whose body a bullet struck
#[derive(Clone, Copy)]
enum Struck {
    Character(usize),
    Operative(usize),
}

#[allow(clippy::too_many_arguments)]
fn lay_wound(scene: &mut Scene, sim: &sim::Sim, assets: &Assets, who: Struck, zone: u8, from: [f32; 3], at: Option<[f32; 3]>, now: f32) {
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
        _ => (name, None),
    })
}

pub fn handle_events(events: Vec<sim::Event>, pass: EventPass, sim: &mut sim::Sim, audio: &mut Audio, pview: &mut PlayerView,
                     overlay: &mut Overlay, scene: &mut Scene) {
    let EventPass { args, assets, me, team, others, sex_of, pitch_of, game_time, watch_pose, player_ejector, blood, fx_extras, blast_whiteout, near_miss_whiz, corpse_wounds, says_falls, man_down_call, alone } = pass;
    // A hit on a character comes as a `BodyHit` and then its shot: the blood is the body hit's
    let mut bled = false;
    // The wound of the body hit, laid when the shot that comes right after it says where it struck
    let mut wounding: Option<(Struck, u8, [f32; 3])> = None;
    for event in events {
        // The body hit holds only for the shot that comes right after it
        if !matches!(event, sim::Event::BodyHit { .. } | sim::Event::Shot { .. } | sim::Event::CharacterShot { .. }) {
            bled = false;
            // No shot followed: the zone's bone stands for the place
            if let Some((who, zone, from)) = wounding.take() {
                lay_wound(scene, sim, assets, who, zone, from, None, game_time);
            }
        }
        // The shots' own events say where the bullet struck
        if let sim::Event::Shot { end, .. } | sim::Event::CharacterShot { end, .. } = event {
            if let Some((who, zone, from)) = wounding.take() {
                lay_wound(scene, sim, assets, who, zone, from, Some(end), game_time);
            }
        }
        match event {
            sim::Event::BodyHit { npc, zone, from } => {
                if blood {
                    bleed(scene, sim, npc, zone, from, game_time);
                    wounding = Some((Struck::Character(npc), zone, from));
                }
                bled = true;
            }
            sim::Event::OperativeHit { player, zone, from } => {
                if blood {
                    bleed_operative(scene, sim, player, zone, from);
                    wounding = Some((Struck::Operative(player), zone, from));
                }
                bled = true;
            }
            sim::Event::Sound { name, at, gain, by } => {
                let Some((name, priority)) = sound_to_play(name, by, sex_of, alone) else { continue };
                if let Some(snd) = audio.sound.as_mut() {
                    match at {
                        Some(p) if voice::is_spoken(&name) => snd.play_speech_at(&name, p, listener_of(&pview.camera), gain),
                        Some(p) => match priority.or_else(|| sim.door_sound_priority(&name)) {
                            Some(priority) => snd.play_at_priority(&name, p, listener_of(&pview.camera), gain, priority),
                            None => snd.play_at(&name, p, listener_of(&pview.camera), gain),
                        },
                        None => snd.play(&name, gain),
                    }
                }
            }
            sim::Event::BlastSound { name, heard_at, room, gain, by, .. } => {
                let Some((name, _)) = sound_to_play(name, by, sex_of, alone) else { continue };
                if let Some(snd) = audio.sound.as_mut() {
                    snd.play_at_in_room(&name, heard_at, room, listener_of(&pview.camera), gain);
                }
            }
            sim::Event::Log(line) => {
                println!("{line}");
                // The latest, for the debug dump
                if overlay.recent_log.len() >= RECENT_LOG {
                    overlay.recent_log.pop_front();
                }
                overlay.recent_log.push_back(line);
            }
            sim::Event::Shot { player, start, end, hit_character } => {
                if corpse_wounds && blood {
                    if let Some((npc, zone, at)) = corpse_struck(sim, start, end, game_time) {
                        wound_character(scene, sim, npc, zone, start, Some(at), game_time);
                    }
                }
                // A hit on a player's body (a character's bled with its `BodyHit`): drops of blood
                // thrown on the way the bullet was going (class 1, a bullet). Ours, with
                // `fx_extras`: a stain on the level behind any body hit.
                let on_player = hit_character && !std::mem::take(&mut bled);
                if hit_character && blood {
                    let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    if len > 1e-3 {
                        let dir = [d[0] / len, d[1] / len, d[2] / len];
                        if on_player {
                            scene.effects.blood_spray(end, dir, 1, shot_seed(start, end));
                        }
                        if fx_extras {
                            stick_wound(scene, sim, end, dir);
                        }
                    }
                }
                if player == me {
                    pview.hit_marker_until = if hit_character { game_time + 0.1 } else { 0.0 };
                }
                // The gun's place is known only when it is drawn, so the casings wait for that
                if player_ejector.is_some() && !overlay.gate.showing() {
                    *scene.casing_pending.entry(player).or_default() += 1;
                }
                if let (Some((name, at)), Some(snd)) = (sim.heard_shot(&event, me, alone), audio.sound.as_mut()) {
                    // The player's own gun plays as the full-auto loop does, unpanned: the mixer's
                    // pan would make a single shot or a burst quieter than the loop (not his body
                    // while he watches: the AI plays it, and it is heard where it is)
                    if rogue_reborn::foley::is_own(sim, me, player) {
                        snd.play_as(rogue_reborn::sound::Class::Gunshot, &name, 1.0);
                    } else {
                        snd.play_3d(rogue_reborn::sound::Class::Gunshot, &name, at, Some(rogue_reborn::sound::Follow::Player(player)), listener_of(&pview.camera), 1.0);
                    }
                }
            }
            // A character fired: its muzzle flashes, here as on the server
            sim::Event::CharacterShot { npc, start, end } => {
                bled = false;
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
                            snd.play_at(WHIZ_SOUND, at, listener_of(&pview.camera), 1.0);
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
            sim::Event::BulletHit { point, normal, dir, surface, material, dist, seed } => {
                // The bullet struck the level: leave a hole, and with the `fx_extras` setting (ours,
                // off by default) throw some debris
                let surface = args.decal_surface.unwrap_or(surface);
                let mut sparked = false;
                if fx_extras {
                    sparked = scene.effects.impact(surface, point, normal, dir, seed);
                }
                // The sound is the one the map's .stp code for the texture gives (`Surface` above is
                // only for the hole and the debris); with no code, none
                let surfaces = audio.footsteps.surfaces();
                let hit_sound = hit_sound_of(surfaces, &material, seed);
                let code = surfaces.code_of(&material).unwrap_or("-").to_string();
                println!("t={game_time:.2} shot hit {surface:?} ({material}, {code}) at {dist:.0} units{}, sound {}", if sparked { ", sparks" } else { "" }, hit_sound.unwrap_or("none"));
                if args.realistic_decals {
                    if surface != Surface::Glass && assets.hole_tex.contains_key(&(surface, (seed >> 33) as usize % HOLE_VARIANTS)) {
                        let variant = (seed >> 33) as usize % HOLE_VARIANTS;
                        let roll = ((seed >> 20) & 0xFFFF) as f32 / 65536.0;
                        let decal = impact::Decal::new(point, normal, surface, true, variant, roll);
                        stick_hole(scene, sim, decal, point, normal);
                    }
                } else {
                    // The original's table: wood, metal, glass and plain holes
                    let art = surface.original_hole();
                    if let Some(art) = art.filter(|a| assets.hole_tex.contains_key(&(a.surface(), 0))) {
                        for hole in impact::holes_of_hit(point, normal, art) {
                            stick_hole(scene, sim, hole, point, normal);
                        }
                    }
                }
                if let Some(name) = hit_sound {
                    audio.note_hit_sound(name);
                    if let Some(snd) = audio.sound.as_mut() {
                        snd.play_at(name, point, listener_of(&pview.camera), 1.0);
                    }
                }
            }
            sim::Event::Glass { pane, at, dir, seed } => {
                // The holes in the pane go with it
                let panes = &sim.panes[pane];
                scene.decals.retain(|d| d.surface != Surface::Glass || panes.raycast([d.pos[0] + d.normal[0] * 5.0, d.pos[1] + d.normal[1] * 5.0, d.pos[2] + d.normal[2] * 5.0], [-d.normal[0], -d.normal[1], -d.normal[2]]).is_none_or(|t| t > 10.0));
                scene.fractures.push(glass::shatter(&sim.panes[pane], at, dir, seed));
            }
            sim::Event::Blast { point, normal, surface, on_surface, seed, kind, scale } => {
                // The original's light patch, whatever the effect
                lay_spotlight(scene, sim, point, normal, kind, scale);
                match kind {
                    BlastKind::Flash => flash_effects(scene, sim, point, normal, seed),
                    BlastKind::Breach => scene.effects.puffs.extend(impact::breach_effect(point, normal, seed)),
                    BlastKind::Frag | BlastKind::Fuel => {
                        let reach = sim.world.local_raycaster(point, 1500.0);
                        scene.effects.explosion(point, normal, seed, on_surface, fx_extras, scale, &*reach);
                        // Ours (the setting `dynamic_blast_light`): the light sits a little off
                        // the surface, as far as there is room
                        let n = unit3(normal);
                        let lift = reach(point, n, 60.0).map_or(60.0, |hit| hit * 0.5);
                        let at = [point[0] + n[0] * lift, point[1] + n[1] * lift, point[2] + n[2] * lift];
                        let blocked = |from: [f32; 3], to: [f32; 3]| {
                            let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
                            let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                            dist > 4.0 && reach(from, [d[0] / dist, d[1] / dist, d[2] / dist], dist - 4.0).is_some()
                        };
                        scene.blast_lights.push(blastlight::BlastLight::new(at, &sim.world.solid_tris_near(at, blastlight::RADIUS), &blocked));
                        if scene.blast_lights.len() > blastlight::MOST {
                            scene.blast_lights.remove(0);
                        }
                        // The scorch mark: a breaching charge leaves none
                        if on_surface && surface != Surface::Glass {
                            let roll = ((seed >> 20) & 0xFFFF) as f32 / 65536.0;
                            let near = sim.world.local_raycaster(point, impact::SCORCH_SIZE);
                            let mark = impact::Decal::scorch(point, normal, impact::SCORCH_SIZE, (seed >> 33) as usize % SCORCH_VARIANTS, roll).laid_on(&*near);
                            impact::push_scorch(&mut scene.decals, mark);
                        }
                    }
                }
            }
            // A smoke grenade's cloud (the `smoke_cloud` option): puffs, no light
            sim::Event::Smoke { point, seed } => {
                scene.effects.smoke_cloud(point, seed);
            }
            // A flash and a bang: the flashbang's own effect, and nothing else of a blast
            sim::Event::Flash { point, normal, seed } => {
                lay_spotlight(scene, sim, point, normal, BlastKind::Flash, 1.0);
                flash_effects(scene, sim, point, normal, seed);
            }
            // Blinded and deafened, for as long as it says. Not while watching.
            sim::Event::PlayerFlash { player, seconds, whiteout, point } if player == me && watch_pose.is_none() => {
                // Looked at, with nothing in between: the afterimage where it was (and, ours, the dark).
                // Otherwise no afterimage; ours, a short wash if it went off in sight, in the player's room.
                // What is already running stays if it lasts longer.
                pview.flashed(seconds, whiteout, point, sim.flash_in_sight(me, point));
                let s = (seconds / grenade::BLIND_SECONDS).min(1.0);
                pview.deaf = pview.deaf.max(s);
                // A flash that gave only the afterimage (an operative takes one level less) rings no ears
                if let Some(snd) = audio.sound.as_mut().filter(|_| seconds > 0.0) {
                    snd.ringing(seconds, s);
                    if s >= sound::stunned_after(pview.stun.0, pview.stun.1) {
                        pview.stun = (s, 0.0);
                    }
                }
            }
            sim::Event::PlayerFlash { .. } => {}
            // Not while watching: the view and the ears are elsewhere
            sim::Event::PlayerBlast { player, shake: s, veil: v } if player == me && watch_pose.is_none() => {
                pview.shake = pview.shake.max(s);
                // The blast knocks the head: where the player points jumps, and drops
                if let Some((turn, drop)) = pview.concussion.hit(s, (game_time * 1000.0) as u64) {
                    pview.camera.yaw += turn;
                    pview.camera.pitch = (pview.camera.pitch - drop).clamp(-89.0, 89.0);
                }
                let feel = blast_feel(blast_whiteout, s, v);
                pview.veil = pview.veil.max(feel.veil);
                pview.deaf = pview.deaf.max(feel.deaf);
                if let Some(snd) = audio.sound.as_mut() {
                    if let Some((seconds, gain)) = feel.ring {
                        snd.ring(seconds, gain);
                    }
                    if let Some(strength) = feel.thump {
                        snd.thump(strength);
                    }
                    // Never less stunned than what is left of an earlier blast
                    if feel.stunned > 0.0 && feel.stunned >= sound::stunned_after(pview.stun.0, pview.stun.1) {
                        pview.stun = (feel.stunned, 0.0);
                    }
                }
            }
            // What happened to other players, or near the body of one watching, is not felt
            // here
            sim::Event::PlayerBlast { .. } => {}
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
                if says_falls && man_down_call {
                    let up = |s: usize| sim.players.get(s).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0);
                    match voice::man_down_call(team, others, victim, &up) {
                        Some(voice::ManDownCall::Own) => audio.say(voice::Line::ManDown, rogue_reborn::actor::Sex::Male, None, victim as u32),
                        Some(voice::ManDownCall::Other { colour, speaker }) => {
                            audio.say_then(voice::Line::Kind(colour), Some(voice::Line::ManDown), sex_of(speaker), pitch_of(speaker), victim as u32);
                        }
                        None => {}
                    }
                }
            }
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
    if let Some((who, zone, from)) = wounding.take() {
        lay_wound(scene, sim, assets, who, zone, from, None, game_time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // An operative's hit: the man a player controls grunts, a woman with her own file, at its
    // priority; the 3-D cry the game makes of the hit is not played alone (the radio has the AI
    // man's line), online it is as before. Other sounds pass as they are.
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
}
