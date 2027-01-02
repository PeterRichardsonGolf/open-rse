//! A round that goes on through a man (`Sim::through_people`), the turn it takes after anything it went through,
//! the man who is still falling, and what an elite member looks for behind his target

use super::*;
use crate::sim::brain::perceive::pass_distance;

/// How far ahead the new way of a turned round is laid out, against offsets of up to one to each side
const TURN_AHEAD: f32 = 100.0;

/// How many surfaces the look past a target goes through before it gives up
const SURFACES_PAST: usize = 16;

impl Sim {
    /// Whether `body`, dead or down, is still falling: a round meets him until his fall is over
    pub fn still_falling(&self, body: &characters::Npc) -> bool {
        let Some(chars) = self.characters.as_ref().filter(|_| self.through_people) else { return false };
        matches!(body.health.state, combat::NpcState::Dead { motion, start } if characters::fall_frame(body, self.time, start, self.fall_clock()) < chars.frames(motion))
    }

    /// Where a round from `eye` along `dir` strikes player `i`, who is down and still falling: how far along, and the
    /// part
    pub(super) fn falling_hit(&self, i: usize, eye: V3, dir: V3) -> Option<(f32, combat::BodyPart, Option<u8>)> {
        let body = self.fallen(i).filter(|b| self.still_falling(b))?;
        let chars = self.characters.as_ref()?;
        let hit = if self.body_clearance {
            let feet = [body.pos[0], body.floor, body.pos[2]];
            let mut first = true;
            chars.raycast_where(&body, self.time, self.fall_clock(), eye, dir, |b, p| self.counts_point(feet, b, p, &mut first))
        } else {
            chars.raycast(&body, self.time, self.fall_clock(), eye, dir)
        }?;
        Some((hit.distance, hit.part, Some(hit.zone)))
    }

    /// What a round of `ammo` that set out with `energy` (its muzzle energy if none) has left after the man it strikes
    /// `flown` from the gun, none where it stops in him
    pub(super) fn pierce_man(&self, ammo: Option<&(String, bool)>, part: combat::BodyPart, from: combat::Facing, armor: crate::gfcm::BodyArmor, energy: Option<f32>, flown: f32) -> Option<f32> {
        let gunfire = self.gunfire.as_ref().filter(|_| self.through_people)?;
        let (name, suppressed) = ammo?;
        let ammo = gunfire.ammo(name, *suppressed)?;
        gunfire.past_person(ammo, energy.unwrap_or(ammo.kill_energy), flown / grenade::UNITS_PER_METER, part, from, armor.on(part))
    }

    /// The energy a stretch of a round's flight set out with: `energy`, or its muzzle energy if none
    pub(super) fn set_out(&self, ammo: Option<&(String, bool)>, energy: Option<f32>) -> f32 {
        energy.or_else(|| {
            let (name, suppressed) = ammo?;
            Some(self.gunfire.as_ref()?.ammo(name, *suppressed)?.kill_energy)
        }).unwrap_or(0.0)
    }

    /// The way a round flies on after something that left it `left` of the `before` it set out with: off its way by up
    /// to the share it spent, to each side, against `TURN_AHEAD`
    pub(super) fn turned(&mut self, dir: V3, before: f32, left: f32) -> V3 {
        if !self.through_people || before <= 0.0 {
            return dir;
        }
        let most = (1.0 - left / before).clamp(0.0, 1.0);
        let mut aside = || {
            next_rng(&mut self.rng);
            most * (2.0 * ((self.rng >> 33) as f32 / (1u32 << 31) as f32) - 1.0)
        };
        let (x, y) = (aside(), aside());
        onto(crate::util::unit3([x, y, TURN_AHEAD]), dir)
    }

    /// A round went through `man`, met `dist` along from `eye`, keeping `left` of its energy: it flies on from there,
    /// among the rooms it flew through, and does not meet him again
    pub(super) fn through_man(&mut self, by: Shooter, eye: V3, dir: V3, (man, dist, left): (Actor, f32, f32), crossed: &[u32], so_far: Pierced, ev: &mut Vec<Event>) {
        let at = [0, 1, 2].map(|k| eye[k] + dir[k] * dist);
        let on = self.turned(dir, so_far.energy, left);
        ev.push(Event::Log(format!("t={:.2} shot went through {man:?} with {left:.0} energy left", self.time)));
        let mut men = so_far.men;
        men.push(man);
        self.bullet_on(at, on, by, ev, Some(Pierced { flown: so_far.flown + dist, energy: left, rooms: crossed.to_vec(), men, ..so_far }));
    }

    /// Whether a hostage can die of player `me`'s round behind the man he fires at: the round from `eye` at `aim` goes
    /// through the terrorist it meets there, whichever part it strikes, and a hostage stands within `radius` of the rest
    /// of its way, from `short` before `aim` to the first wall that stops it
    pub(crate) fn hostage_past_target(&self, me: usize, eye: V3, aim: V3, short: f32, radius: f32) -> bool {
        let hostages = || self.npcs.iter().filter(|n| n.mind.is_none() && n.in_play() && !n.health.is_dead());
        if !self.through_people || hostages().next().is_none() {
            return false;
        }
        let Some(gunfire) = self.gunfire.as_ref() else { return false };
        let round = self.round_of(me);
        let Some(ammo) = gunfire.ammo(&round.0, round.1) else { return false };
        let dist = dist3(eye, aim);
        if dist < 1.0 {
            return false;
        }
        let dir = [0, 1, 2].map(|k| (aim[k] - eye[k]) / dist);
        let at = |d: f32| [0, 1, 2].map(|k| eye[k] + dir[k] * d);
        let height = self.world.params().body_height(false);
        let flat = (dir[0] * dir[0] + dir[2] * dir[2]).max(1e-9);
        // The terrorist the round meets first, no farther than the target
        let man = self.npcs.iter().enumerate()
            .filter(|(_, n)| n.mind.is_some() && n.in_play() && !n.health.is_dead())
            .filter(|(_, n)| pass_distance(eye, at(dist + HIT_RADIUS), [n.pos[0], n.floor, n.pos[2]], height) < HIT_RADIUS)
            .map(|(i, n)| (i, ((n.pos[0] - eye[0]) * dir[0] + (n.pos[2] - eye[2]) * dir[2]) / flat))
            .filter(|&(_, along)| along > 0.0)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, along)) = man else { return false };
        let n = &self.npcs[i];
        let placed = self.characters.as_ref().map_or_else(|| combat::Placement { pos: n.pos, yaw_deg: n.yaw, scale: n.scale }, |c| c.placement(n));
        let armor = self.armor_of(Actor::Npc(i));
        let Some(mut energy) = gunfire.past_person_at_most(ammo, ammo.kill_energy, along / grenade::UNITS_PER_METER, placed.facing_of_shot(dir), armor) else { return false };
        // On from where the look short of the target ends, through what the round would go through
        let from = (dist - short).max(0.0);
        let reach = ammo.max_kill_range * grenade::UNITS_PER_METER;
        let mut rooms = self.portal_shots().then(|| self.flight(eye, dir, &self.start_rooms(Shooter::Player(me), eye)));
        let (mut d, mut gone_through) = (from, (None, None));
        for _ in 0..SURFACES_PAST {
            let p = at(d);
            let hit = match &rooms {
                Some(rooms) => self.world.bullet_hit_in(p, dir, (reach - d).max(0.0), rooms),
                None => self.world.bullet_hit(p, dir, (reach - d).max(0.0)),
            };
            let Some(hit) = hit else {
                d = reach;
                break;
            };
            let met = (hit.door, hit.thing);
            // The far face of the leaf or object just gone through
            if met != (None, None) && met == gone_through {
                d += hit.dist + 0.5;
                continue;
            }
            let walls = rooms.as_deref();
            let left = self.pierce(p, dir, Some(&round), Some(energy), d, walls).or_else(|| self.pierce_object(p, dir, Some(&round), Some(energy), d, walls));
            let Some((_, _, left)) = left else {
                d += hit.dist;
                break;
            };
            (energy, gone_through, d) = (left, met, d + hit.dist + 0.5);
            if let (Some(door), Some(rooms)) = (hit.door.and_then(|k| self.doors.get(k)), rooms.as_mut()) {
                for &r in &door.rooms {
                    if !rooms.contains(&r) {
                        rooms.push(r);
                    }
                }
            }
        }
        hostages().any(|n| pass_distance(at(from), at(d.max(from)), [n.pos[0], n.floor, n.pos[2]], height) < radius)
    }
}

/// `v`, laid out about the way forward along z, turned the shortest way that takes forward onto the unit vector `dir`
fn onto(v: V3, dir: V3) -> V3 {
    let axis = [-dir[1], dir[0], 0.0];
    let along = dir[2];
    // Straight back: half a turn about the upright
    if along < -0.9999 {
        return [-v[0], v[1], -v[2]];
    }
    let cross = [axis[1] * v[2] - axis[2] * v[1], axis[2] * v[0] - axis[0] * v[2], axis[0] * v[1] - axis[1] * v[0]];
    let about = (axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2]) / (1.0 + along);
    [0, 1, 2].map(|k| v[k] * along + cross[k] + axis[k] * about)
}
