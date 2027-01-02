//! What each elite member senses: his looks round, by the team's own reach and field scaled by how
//! visible each terrorist is and by how he himself stands and moves, and what he hears, by how far
//! each noise carries. Under the `sight` and `hearing` switches off, as the
//! original bot does: its field of view and reach, and the nearest member turning to a sound.

use super::super::{FIELD, LISTEN_FOR, Pace, SHOT_AT_WITHIN, SIGHT, Sighting, Squad, alive, can_hit, dist3, end_looks, heard_place, in_reach, length, scan, sighting, start_look, sub, yaw_of};
use super::aim::{Mark, Marks};
use super::ELITE_SCAN_EVERY;
use crate::net::bot::horizontal;
use crate::sim::brain::perceive::{self, HeardNoise, Maker, SCAN_CANDIDATES, ViewRule};
use crate::sim::shows::{self, TopSeen};
use crate::sim::tactical::sightings::{Sense, Sensed};
use crate::sim::terrorist::{self, Noise, kneels};
use crate::sim::{Event, Sim, SoundBy, dequantize};

type V3 = [f32; 3];

/// What a member's senses keep between ticks
#[derive(Default)]
pub(in crate::sim::squad) struct SenseState {
    /// The direction (a unit vector, from his eye) the last shot that passed near him came from,
    /// and when it did
    pub shot_dir: Option<V3>,
    pub shot_at: f32,
    /// The terrorists he has had only the top of the head of in view (`Sim::shown_parts`)
    pub top: TopSeen,
    /// The terrorists beyond today's reach he has or is noticing (`far`)
    pub far: Vec<super::far::Far>,
    /// His look beyond today's reach waits for the next tick's sight lines
    pub far_due: bool,
    /// The far contact he fights, if he does
    pub far_target: Option<usize>,
    /// par+: rainbow_ai
    /// The way (a unit vector over the floor) he looks for a man of ours who was hit, and until when (`teamwork`)
    pub alert: Option<(V3, f32)>,
}

/// A view's yaw as the terrorists' sight rule takes it: a terrorist's yaw is the opposite of a
/// player's (the same way of facing, the sign turned)
pub(super) fn terrorist_yaw(yaw: f32) -> f32 {
    -yaw
}

/// The reach an elite member's look starts from, before how he stands and how visible a target is
/// scale it: the larger of the mission's sight and the team's own (`SIGHT`), so a mission that
/// lets the terrorists see further lets the team see as far, and one that sets less never shortens
/// it. The alertness share is the original's, at the alert one an elite member always looks with.
pub(super) fn reach(sim: &Sim) -> f32 {
    terrorist::view_of(crate::mission::Alertness::Alert, sim.sight.max(SIGHT)).1
}

/// An elite member's view: his reach (`reach`) and the team's field of view (`FIELD`), as the
/// original bot's look has them, before how he stands and how visible a target is scale it
pub(super) fn view(sim: &Sim) -> ViewRule {
    perceive::operative_view(reach(sim), FIELD)
}

/// How far the operative at `slot` sees as he stands and moves (`perceive::viewer_factor`):
/// crouched or not, running when he moves at more than a walk, and stunned by a flash.
pub(super) fn viewer_factor(sim: &Sim, slot: usize) -> f32 {
    let p = &sim.players[slot];
    let pace = Pace::of(sim, p);
    perceive::viewer_factor(p.player.crouched, pace.moving && !pace.walking, sim.operative_stunned(slot))
}

/// How many times the scope the operative at `slot` looks through magnifies, 1 with none up
fn scope(sim: &Sim, slot: usize) -> f32 {
    if sim.weapon_zooms { sim.magnification(slot) } else { 1.0 }
}

/// Where a terrorist aims at and how visible it is to a look: the middle of its body, and the
/// terrorists' own scale for how it stands and moves
pub(super) fn target_of(sim: &Sim, i: usize) -> Option<(usize, V3, f32)> {
    let n = sim.npcs.get(i)?;
    // One that has given up is no target
    if n.mind.is_none() || !n.in_play() || n.health.is_dead() || n.surrendered() {
        return None;
    }
    let height = sim.world.params().body_height(kneels(n.stance));
    Some((i, [n.pos[0], n.floor + 0.65 * height, n.pos[2]], terrorist::visibility(kneels(n.stance), n.walking)))
}

/// The terrorists seen from `eye`, standing at `feet` (in the room `room`), facing `facing`, his
/// own stance and movement scaling his reach by `factor` (`viewer_factor`): in the operative's view
/// (`view`, its range scaled by `factor` and by how each terrorist stands and moves, all round when
/// close or `all_round`; and through a scope that magnifies `zoom` times, further), at most `SCAN_CANDIDATES` of them, nearest first, with a clear line to the
/// body or the head. Each is aimed at the body, or with `aim_at_seen_part` at the head when only
/// the head's line is clear. With `Sim::shown_parts` the top of the head alone is enough, once
/// noticed (`top`, what this viewer has had in view so).
#[allow(clippy::too_many_arguments)]
fn look(sim: &Sim, slot: usize, marks: &Marks, eye: V3, feet: V3, room: Option<usize>, (facing, pitch): (f32, f32), all_round: bool, factor: f32, zoom: f32, mut top: Option<&mut TopSeen>) -> Vec<Sighting> {
    // Along his gun, up or down as it points
    let (level, tilt) = (horizontal(facing), pitch.to_radians());
    let along = [level[0] * tilt.cos(), tilt.sin(), level[2] * tilt.cos()];
    let facing = terrorist_yaw(facing);
    let view = ViewRule { range: view(sim).range * factor, ..view(sim) };
    let targets: Vec<(usize, V3, f32)> = (0..sim.npcs.len()).filter_map(|i| target_of(sim, i)).collect();
    let mut near = perceive::candidates(&view, eye, facing, all_round, &targets);
    if zoom > 1.0 && !all_round {
        // Through his scope he sees further, in the narrow cone it shows (`terrorist::view_through`), beside what he sees without it
        let (half, range) = terrorist::view_through(crate::mission::Alertness::Alert, sim.sight.max(SIGHT), zoom);
        let mut far: Vec<(f32, usize)> = targets.iter().filter(|t| !near.contains(&t.0) && terrorist::sees_along(half, range * factor, eye, along, t.1, t.2)).map(|t| (dist3(eye, t.1), t.0)).collect();
        far.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        near.extend(far.into_iter().map(|f| f.1).take(SCAN_CANDIDATES));
    }
    if near.is_empty() {
        return Vec::new();
    }
    let mine = sim.line_rooms(feet, room);
    near.into_iter()
        .filter_map(|i| {
            let n = &sim.npcs[i];
            let theirs = sim.line_rooms([n.pos[0], n.floor, n.pos[2]], None);
            let clear = |to: V3| sim.sees_by(crate::sim::Shooter::Player(slot), eye, &mine, to, &theirs);
            // Where on him he is aimed at: as he stands now, by shooting at his model
            let mark = marks.of(sim, i);
            let body = mark.chest_at(n);
            let aim = if clear(body) {
                body
            } else if mark.head_at(n).is_some_and(&clear) {
                if sim.aim_at_seen_part { mark.head_at(n).unwrap_or(body) } else { body }
            } else if sim.aim_at_seen_part && clear(mark.low_at(n)) {
                mark.low_at(n)
            } else if let Some(shown) = top_of(sim, i, mark, clear) {
                if !top.as_mut().is_some_and(|t| t.noticed(i, dist3(eye, body), sim.time)) {
                    return None;
                }
                shown
            } else {
                return None;
            };
            Some(Sighting { npc: i, aim, dist: dist3(eye, body), floor: n.floor })
        })
        .collect()
}

/// Where terrorist `i` is aimed at when only the top of his head shows (`Sim::shown_parts`), by his `mark`'s head (its
/// chest with no head to aim at)
fn top_of(sim: &Sim, i: usize, mark: Mark, clear: impl Fn(V3) -> bool) -> Option<V3> {
    if !(sim.shown_parts && sim.aim_at_seen_part) {
        return None;
    }
    let n = &sim.npcs[i];
    let height = sim.world.params().body_height(kneels(n.stance)) * n.scale[1];
    let top = mark.head_at(n).unwrap_or_else(|| mark.chest_at(n));
    shows::shown_top([top[0], n.floor, top[2]], top[1] - n.floor, height, clear)
}

/// The nearest terrorist glimpsed from `eye` (seen only out to `GLIMPSE` times as far, in the
/// cone, his reach scaled by `factor` as `look`'s is) with nothing in the way, where it is
fn glimpse(sim: &Sim, slot: usize, eye: V3, facing: f32, factor: f32) -> Option<V3> {
    let facing = terrorist_yaw(facing);
    let view = ViewRule { range: view(sim).range * factor, ..view(sim) };
    let wide = ViewRule { range: view.range * terrorist::GLIMPSE, ..view };
    let targets: Vec<(usize, V3, f32)> = (0..sim.npcs.len()).filter_map(|i| target_of(sim, i)).collect();
    perceive::candidates(&wide, eye, facing, false, &targets)
        .into_iter()
        .filter_map(|i| targets.iter().find(|t| t.0 == i))
        .find(|t| perceive::glimpsed(&view, eye, facing, t.1, t.2) && sim.own_look_at(crate::sim::Shooter::Player(slot), eye, t.1, Some(crate::sim::Actor::Npc(t.0))).unwrap_or_else(|| sim.sees_clear(eye, t.1) && sim.round_reaches_man(crate::sim::Shooter::Player(slot), eye, t.1, Some(crate::sim::Actor::Npc(t.0)))))
        .map(|t| t.1)
}

#[cfg(test)]
thread_local! {
    /// The sight lines `kept` has cast on this thread
    pub(super) static RAYS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A terrorist `i` as a target from `eye` kept in sight between looks: alive, in the line of fire
/// at the body, or with `aim_at_seen_part` at the head (`in_reach`)
pub(super) fn kept(sim: &Sim, slot: usize, marks: &Marks, eye: V3, i: usize) -> Option<Sighting> {
    kept_counting(sim, slot, marks, eye, i, &mut 0)
}

/// `kept`, the sight lines it cast added to `cast`
pub(super) fn kept_counting(sim: &Sim, slot: usize, marks: &Marks, eye: V3, i: usize, cast: &mut usize) -> Option<Sighting> {
    target_of(sim, i)?;
    let lines = std::cell::Cell::new(0);
    let n = &sim.npcs[i];
    let mark = marks.of(sim, i);
    let body = mark.chest_at(n);
    let dist = dist3(eye, body);
    if dist <= 1.0 {
        return None;
    }
    let reach = |part: V3| {
        #[cfg(test)]
        RAYS.with(|r| r.set(r.get() + 1));
        lines.set(lines.get() + 1);
        can_hit(sim, slot, eye, part, Some(crate::sim::Actor::Npc(i)))
    };
    let aim = (|| Some(if reach(body) {
        body
    } else if !sim.aim_at_seen_part {
        return None;
    } else if let Some(head) = mark.head_at(n).filter(|&h| reach(h)) {
        head
    } else if reach(mark.low_at(n)) {
        mark.low_at(n)
    } else {
        top_of(sim, i, mark, reach)?
    }))();
    *cast += lines.get();
    let aim = aim?;
    Some(Sighting { npc: i, aim, dist, floor: n.floor })
}

/// What each member (in the squad's order) sees this tick: a fresh look round every
/// `ELITE_SCAN_EVERY` ticks, on a tick of his own by his slot, and between looks the terrorists
/// of his last one that are still there to be hit. A member who was hit just now looks all round.
/// Who was hit is noted here too. With the player's senses on, the player's own look is taken the
/// same way and goes into the team's record under the player's slot.
pub(super) fn sense(sq: &mut Squad, sim: &Sim, human: usize) -> Vec<Vec<Sighting>> {
    let now = sim.time;
    let ticks = sq.ticks;
    let logging = sim.fight_log.is_some();
    let rule = sq.switches.sight;
    let Some(st) = sq.elite.as_mut() else { return Vec::new() };
    let facings: Vec<(f32, f32)> = st.minds.iter().map(|m| m.gunner.facing()).collect();
    let (marks, minds) = (&st.marks, &mut st.minds);
    let mut out = Vec::with_capacity(sq.members.len());
    for (k, m) in sq.members.iter_mut().enumerate() {
        if !alive(sim, m.slot) {
            out.push(Vec::new());
            continue;
        }
        let st = &sim.players[m.slot];
        // (His health is not known before his first look: that is no hit)
        if st.hp < m.hp - 0.01 && m.hp.is_finite() {
            m.hit_at = now;
            m.hurt_at = now;
        }
        m.hp = st.hp;
        let eye = sim.eye(m.slot);
        let all_round = now - m.hit_at < super::super::RETURN_FIRE;
        let seen: Vec<Sighting> = if (ticks + m.slot as u64) % ELITE_SCAN_EVERY == 0 {
            let factor = viewer_factor(sim, m.slot);
            let mut found = if rule { look(sim, m.slot, marks, eye, st.player.pos, st.current_room, facings[k], all_round, factor, scope(sim, m.slot), Some(&mut minds[k].sense.top)) } else { scan(sim, m.slot, eye, facings[k].0, all_round) };
            found.retain(|s| !sim.behind_armor(m.slot, s.npc, eye, s.aim));
            let ids: Vec<usize> = found.iter().map(|s| s.npc).collect();
            if logging {
                sq.sights.extend(ids.iter().filter(|i| !m.seen.contains(i)).map(|&i| (m.slot, i, true)));
                sq.sights.extend(m.seen.iter().filter(|i| !ids.contains(i)).map(|&i| (m.slot, i, false)));
            }
            // Only a glimpse of one: it turns him to look, and is no contact
            if rule && found.is_empty() && m.target.is_none() {
                if let Some(at) = glimpse(sim, m.slot, eye, facings[k].0, factor) {
                    m.listen = Some((yaw_of(sub(at, eye)), now + LISTEN_FOR));
                }
            }
            m.seen = ids;
            found
        } else if rule {
            m.seen.iter().filter_map(|&i| kept(sim, m.slot, marks, eye, i)).collect()
        } else {
            m.seen.iter().filter_map(|&i| sighting(sim, eye, i)).filter_map(|s| in_reach(sim, m.slot, eye, s)).collect()
        };
        if sq.sensing {
            sq.sensed.extend(seen.iter().map(|s| (m.slot, s.npc, [s.aim[0], s.floor, s.aim[2]])));
        }
        out.push(seen);
    }
    // The player's own look, by the same rule, when the setting has it count
    if rule && sq.sensing && sq.switches.player_senses && human < sim.players.len() && alive(sim, human) && (ticks + human as u64) % ELITE_SCAN_EVERY == 0 {
        let p = &sim.players[human];
        let seen = look(sim, human, marks, sim.eye(human), p.player.pos, p.current_room, (dequantize(p.look.0), dequantize(p.look.1)), false, viewer_factor(sim, human), scope(sim, human), None);
        sq.sensed.extend(seen.iter().map(|s| (human, s.npc, [s.aim[0], s.floor, s.aim[2]])));
    }
    // Beyond today's reach, which a man on the move only reports
    let used = super::far::look(sq, sim);
    super::far::refresh(sq, sim, used);
    if sq.sensing && let Some(st) = sq.elite.as_ref() {
        for (k, m) in sq.members.iter().enumerate().filter(|(_, m)| alive(sim, m.slot)) {
            sq.sensed.extend(st.minds[k].sense.far.iter().filter(|f| f.noticed).map(|f| (m.slot, f.npc, [f.aim[0], f.floor, f.aim[2]])));
        }
    }
    out
}

/// A terrorist's shot this tick: where it left the gun and where it ended, and the noise its gun
/// made, when it tells of him (`perceive::threat_noise`): how far it carries and of what kind
pub(in crate::sim::squad) struct TerroristShot {
    pub start: V3,
    pub end: V3,
    pub noise: Option<(f32, Noise)>,
}

/// Each shot a terrorist fired this tick (`TerroristShot`). A shot is heard from where it left the
/// gun, its maker's feet from the terrorist; the gun's own `Sound` of the same shot is the same
/// noise, and is marked in `used` so that it counts once.
pub(super) fn terrorist_shots(sim: &Sim, events: &[Event], used: &mut [bool]) -> Vec<TerroristShot> {
    let feet = |i: usize| sim.npcs.get(i).map(|n| [n.pos[0], n.floor, n.pos[2]]);
    let terrorist = |i: usize| sim.npcs.get(i).is_some_and(|n| n.mind.is_some());
    let mut out = Vec::new();
    for e in events {
        let Event::CharacterShot { npc, start, end } = e else { continue };
        let (Some(feet), true) = (feet(*npc), terrorist(*npc)) else { continue };
        // Its gun's sound, which says how far the shot carries
        let gun = events.iter().enumerate().find(|(j, s)| {
            !used[*j] && matches!(s, Event::Sound { name, at: Some(at), by: Some(SoundBy::Npc(n)), .. }
                if n == npc && ((at[0] - feet[0]).powi(2) + (at[2] - feet[2]).powi(2)).sqrt() <= perceive::MAKER_NEAR && sim.sound_noise(name).0 == Noise::Sound)
        });
        let noise = match gun {
            Some((j, Event::Sound { name, .. })) => {
                used[j] = true;
                let (noise, reach) = sim.sound_noise(name);
                perceive::threat_noise(&HeardNoise { at: *start, maker: Maker::Terrorist, maker_feet: Some(feet) }).then_some((reach, noise))
            }
            _ => None,
        };
        out.push(TerroristShot { start: *start, end: *end, noise });
    }
    out
}

/// A sound event's file, where the sim has it, and who made it: a blast's at its point, not where
/// its sound is played from
fn sound_of(e: &Event) -> Option<(&str, V3, Option<SoundBy>)> {
    e.sound_point()
}

/// Each noise this tick's events made that tells of a terrorist (`perceive::threat_noise`), where
/// it was, how far it carries and of what kind: his shots (`terrorist_shots`), and the sounds he
/// made where he stands.
fn threats(sim: &Sim, events: &[Event]) -> Vec<(V3, f32, Noise)> {
    let feet = |i: usize| sim.npcs.get(i).map(|n| [n.pos[0], n.floor, n.pos[2]]);
    let terrorist = |i: usize| sim.npcs.get(i).is_some_and(|n| n.mind.is_some());
    let mut used = vec![false; events.len()];
    let mut out: Vec<(V3, f32, Noise)> = terrorist_shots(sim, events, &mut used).into_iter().filter_map(|s| s.noise.map(|(reach, noise)| (s.start, reach, noise))).collect();
    for (j, e) in events.iter().enumerate() {
        let Some((name, at, by)) = sound_of(e) else { continue };
        if used[j] {
            continue;
        }
        let (maker, maker_feet) = match by.as_ref() {
            Some(SoundBy::Npc(i)) if terrorist(*i) => (Maker::Terrorist, feet(*i)),
            Some(SoundBy::Npc(i)) => (Maker::Hostage, feet(*i)),
            Some(SoundBy::Player(_)) => (Maker::Operative, None),
            None => (Maker::Nobody, None),
        };
        if perceive::threat_noise(&HeardNoise { at, maker, maker_feet }) {
            let (noise, reach) = sim.sound_noise(name);
            out.push((at, reach, noise));
        }
    }
    out
}

/// What the members heard of this tick's shots and sounds. Every living member, busy or not,
/// whose ear a noise that tells of a terrorist reaches (`Sim::hears`: straight, round the
/// doorways, or faintly through a wall for a loud one) hears the nearest such; if he is not
/// fighting he turns to it, and where it was goes into the team's record, roughly and never who.
/// With the player's senses on the player hears them the same way. A terrorist's shot that passes
/// near a member is also noted (`shots_at`). With `hearing` off, as the original bot hears: the
/// nearest member not fighting turns toward it, and a sound no operative made goes into the
/// record.
pub(super) fn hear(sq: &mut Squad, sim: &Sim, human: usize, events: &[Event]) {
    end_looks(sim, &mut sq.members, sq.seed);
    if !sq.switches.hearing {
        sq.hear(sim, human, events);
        return;
    }
    shots_at(sq, sim, human, events);
    let noises = threats(sim, events);
    if noises.is_empty() {
        return;
    }
    // (`turning`: the man to be turned, who is turned by no shot that is not his to answer)
    let answers = sq.elite.as_ref().map_or(&[][..], |st| &st.answers);
    let nearest = |ear: V3, turning: Option<usize>| -> Option<V3> {
        noises
            .iter()
            .filter(|n| turning.is_none_or(|s| super::shooter::turns(answers, s, n.0)))
            .filter_map(|&(at, reach, noise)| sim.hears(noise, at, reach, ear).map(|c| (c.far, at)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, at)| at)
    };
    let mut heard: Vec<(usize, V3)> = Vec::new();
    let now = sim.time;
    let half = view(sim).half.to_degrees();
    for (k, m) in sq.members.iter_mut().enumerate().filter(|(_, m)| alive(sim, m.slot)) {
        let eye = sim.eye(m.slot);
        // The record keeps all he hears; only what is his to answer turns him
        let Some(recorded) = nearest(eye, None) else { continue };
        heard.push((m.slot, recorded));
        let Some(at) = nearest(eye, Some(m.slot)) else { continue };
        if sim.heard_look {
            // By the original's rules every member that hears it looks, after a pause, not turning at once
            let facing = sq.elite.as_ref().map_or_else(|| m.gunner.facing().0, |st| st.minds[k].gunner.facing().0);
            let clearing = Squad::clearing_off_slot(&sq.team, sim, m.slot);
            start_look(sim, m, sq.seed, facing, half, clearing, at, 0.0, false);
        } else if m.target.is_none() {
            m.listen = Some((yaw_of(sub(at, sim.players[m.slot].player.pos)), now + LISTEN_FOR));
        }
    }
    if sq.switches.player_senses && human < sim.players.len() && alive(sim, human) && !sq.members.iter().any(|m| m.slot == human) {
        if let Some(at) = nearest(sim.eye(human), None) {
            heard.push((human, at));
        }
    }
    if let (true, Some(store)) = (sq.sensing, sq.sightings.as_mut()) {
        for (by, at) in heard {
            let (at, room) = heard_place(sim, at);
            store.sense(Sensed { by, how: Sense::Heard, npc: None, at, now, room });
        }
    }
}

/// The terrorists' shots this tick that passed near an operative (the nearest, a member or the
/// player when the player's senses count): a shot whose line from the gun to where it ended comes
/// within `SHOT_AT_WITHIN` of his body at its closest is a shot at him. It goes into the team's
/// record as a contact on the line from his eye back toward where it came from, as far as a shot
/// from his eye would go and no further than the mission's sight, kept on the coarse grid of what
/// is heard; and he keeps the direction it came from.
fn shots_at(sq: &mut Squad, sim: &Sim, human: usize, events: &[Event]) {
    let now = sim.time;
    let with_human = sq.switches.player_senses && human < sim.players.len();
    let ours: Vec<usize> = sq.members.iter().map(|m| m.slot).chain(with_human.then_some(human)).filter(|&s| alive(sim, s)).collect();
    for e in events {
        let Event::CharacterShot { npc, start, end } = e else { continue };
        if !sim.npcs.get(*npc).is_some_and(|n| n.mind.is_some()) {
            continue;
        }
        let near = ours
            .iter()
            .filter_map(|&s| {
                let p = &sim.players[s].player;
                let d = perceive::pass_distance(*start, *end, p.pos, sim.world.params().body_height(p.crouched));
                (d <= SHOT_AT_WITHIN).then_some((d, s))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let Some((_, by)) = near else { continue };
        let eye = sim.eye(by);
        let back = sub(*start, eye);
        let l = length(back);
        let dir = if l < 1e-3 { [0.0; 3] } else { back.map(|v| v / l) };
        let reach = sim.shot_reach(eye, *start).min(sim.sight);
        let on_line = [0, 1, 2].map(|k| eye[k] + dir[k] * reach);
        if let (true, Some(store)) = (sq.sensing, sq.sightings.as_mut()) {
            store.sense(Sensed { by, how: Sense::ShotFrom, npc: None, at: heard_place(sim, on_line).0, now, room: None });
        }
        if let Some(k) = sq.members.iter().position(|m| m.slot == by) {
            if let Some(mind) = sq.elite.as_mut().and_then(|st| st.minds.get_mut(k)) {
                mind.sense.shot_dir = Some(dir);
                mind.sense.shot_at = now;
            }
        }
    }
}

#[cfg(test)]
mod tests;
