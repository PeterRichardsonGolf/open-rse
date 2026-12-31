//! A door under fire and in a blast (`Sim::door_destroyed`): its lock shot out and it is kicked
//! open; blown up, its leaf is gone, its doorway stays open and it throws its pieces.

use super::*;
use crate::debris::{self, Piece};
use crate::door::{Breaking, Toughness};

/// A piece striking a pane at this speed or more gives it a hit of this much
const PIECE_PANE_SPEED: f32 = 900.0;
const PIECE_PANE_HIT: u32 = 2;
/// The kill energy a pane's strength is matched against, for a piece's speed squared
const PIECE_PANE_SHARE: f32 = 0.0001;
/// The surface file's code for mud
const MUD: u32 = 20;
/// How far above a charge on a door its blast is
const CHARGE_BLAST_UP: f32 = 0.5;
/// How far out from the leaf's middle a charge is seated, past half the leaf's thickness
pub(super) const CHARGE_OFF_LEAF: f32 = 3.0;
/// How many times a shotgun's pellets take from a lock what another bullet of their energy would
const SHOTGUN_ON_LOCK: u32 = 4;

/// How a door that was destroyed threw its pieces (`Event::DoorDebris`), and when
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoorThrow {
    pub door: usize,
    pub open: f32,
    pub from: V3,
    pub damage: u32,
    pub seed: u64,
    pub count: u8,
    pub at: f32,
}

impl Sim {
    /// What door `i` takes and throws
    fn door_breaking_of(&self, i: usize) -> Breaking {
        self.door_breaking.get(i).cloned().unwrap_or_default()
    }

    /// Door `i`'s leaf is destroyed
    pub fn door_gone(&self, i: usize) -> bool {
        self.door_states.get(i).is_some_and(|s| s.gone)
    }

    /// Where a charge of the class `record` set on a door blows from, and the way it faces
    pub(super) fn charge_blast(&self, c: &crate::gadget::Placed) -> (V3, V3) {
        let up = if self.door_destroyed && c.door.is_some() { CHARGE_BLAST_UP } else { 0.0 };
        let axis = if c.door.is_some() { c.normal.map(|v| -v) } else { c.facing };
        // By the original's rules one on the ground lies on the face itself: its blast starts clear of it
        let lift = if self.charge_rules && c.door.is_none() { super::gadgets::OFF_SURFACE } else { 0.0 };
        let at = [0, 1, 2].map(|k| c.pos[k] + c.normal[k] * lift);
        ([at[0], at[1] + up, at[2]], unit3(axis))
    }

    /// Whether door `i` takes no harm at all: a jammed one
    fn door_jammed(&self, i: usize) -> bool {
        self.locked_doors && self.gadgets.jammed.contains(&i)
    }

    /// Door `i`'s points and its lock's as they stand
    fn door_points(&self, i: usize, toughness: Toughness) -> (i32, i32) {
        self.door_states[i].points.unwrap_or_else(|| toughness.points())
    }

    /// Whether a blast's walk through the doorways gets to door `i`: to either side of its doorway, or to the room it
    /// is in; to a door in neither, always
    fn walk_reaches_door(&self, walk: &super::BlastWalk, i: usize) -> bool {
        let rooms = match self.doors[i].portal.and_then(|p| self.level.portals().get(p)) {
            Some(p) => vec![p.room, p.opposite_room],
            None => crate::map::object_room(&self.doors[i].name).filter(|&n| self.visibility.is_room(n)).into_iter().collect(),
        };
        rooms.is_empty() || rooms.iter().any(|&r| walk.reaches_room(r))
    }

    /// Whether the blast of the class `record` at `blast`, in `room` where that is known, is about to destroy door `i`
    /// (`blast_doors`): such a leaf shields nobody from it
    pub(super) fn blast_breaks_door(&self, i: usize, blast: V3, room: Option<u32>, record: &str) -> bool {
        if !self.door_destroyed || self.door_gone(i) || self.door_jammed(i) || self.doors[i].anim.is_some_and(|a| a.object) {
            return false;
        }
        let toughness = self.door_breaking_of(i).toughness;
        if toughness == Toughness::Indestructible {
            return false;
        }
        let points = self.door_points(i, toughness).0;
        let at = self.doors[i].center(self.door_states[i].open);
        let damage = self.ecm.thing_at(record, blast, None, at);
        points > 0 && damage as i32 >= points
            && self.walk_reaches_door(&self.blast_walk(blast, record, room), i)
            && self.blast_path(room, blast, at, 6.0, Some(i))
    }

    /// The blast of the class `record` at `blast`, in `room` where that is known, on every door it reaches, each judged with every
    /// leaf still in place
    pub(super) fn blast_doors(&mut self, blast: V3, room: Option<u32>, axis: Option<V3>, record: &str, by: Occupant, ev: &mut Vec<Event>) {
        if !self.door_destroyed {
            return;
        }
        let mut hit = Vec::new();
        let walk = self.blast_walk(blast, record, room);
        for i in 0..self.doors.len().min(self.door_states.len()) {
            if self.door_gone(i) || self.door_jammed(i) || self.doors[i].anim.is_some_and(|a| a.object) {
                continue;
            }
            if !self.walk_reaches_door(&walk, i) {
                continue;
            }
            let at = self.doors[i].center(self.door_states[i].open);
            let damage = self.ecm.thing_at(record, blast, axis, at);
            if damage == 0 {
                continue;
            }
            // Nothing in the way but the door itself
            self.world.set_door_ray(i, false);
            let clear = self.blast_path(room, blast, at, 6.0, Some(i));
            self.world.set_door_ray(i, true);
            if clear {
                hit.push((i, damage));
            }
        }
        for (i, damage) in hit {
            // Another leaf's kick or fall may have reached it first
            if self.door_gone(i) {
                continue;
            }
            let toughness = self.door_breaking_of(i).toughness;
            let (points, lock) = self.door_points(i, toughness);
            let left = if points > 0 { points - damage as i32 } else { points };
            if points > 0 && left <= 0 && toughness != Toughness::Indestructible {
                self.destroy_door(i, blast, damage, by, ev);
                continue;
            }
            let lock = lock - damage as i32;
            if lock > 0 {
                self.door_states[i].points = Some((left, lock));
            } else {
                // The kick gives the lock back its points, and the door keeps what it had
                self.door_states[i].points = Some((points, toughness.points().1));
                self.kick_door(i, by, ev);
            }
        }
        // The other charges on a destroyed leaf go off with it
        while let Some(k) = self.gadgets.placed.iter().position(|c| c.door.is_some_and(|d| self.door_gone(d))) {
            self.set_off(k, ev);
        }
    }

    /// A bullet of the kill chart's damage `damage` on door `i`'s leaf: only the lock takes it
    pub(super) fn shoot_door(&mut self, i: usize, damage: u32, by: Shooter, at: V3, ev: &mut Vec<Event>) {
        if i >= self.door_states.len() || self.door_gone(i) {
            return;
        }
        let brk = self.door_breaking_of(i);
        if !brk.hit_sound.is_empty() {
            ev.push(Event::HitSound { name: brk.hit_sound.clone(), at, by: Some(by.into()), time: self.time });
        }
        if self.door_jammed(i) || brk.toughness == Toughness::Indestructible || self.doors[i].anim.is_some_and(|a| a.object) {
            return;
        }
        let shotgun = match by {
            Shooter::Player(s) => self.players[s].arms.weapon().is_some_and(|w| w.reload_class == "shotgun"),
            Shooter::Character(k) => self.npcs[k].weapon.and_then(|w| self.characters.as_ref()?.weapons.get(w)).is_some_and(|(_, w)| w.reload_class == "shotgun"),
        };
        let damage = damage * if shotgun { SHOTGUN_ON_LOCK } else { 1 };
        if damage == 0 {
            return;
        }
        let (points, lock) = self.door_points(i, brk.toughness);
        let lock = lock - damage as i32;
        if lock > 0 {
            self.door_states[i].points = Some((points, lock));
        } else {
            self.door_states[i].points = Some((points, brk.toughness.points().1));
            let by = match by {
                Shooter::Player(s) => Occupant { slot: s, joined: self.players[s].joined },
                Shooter::Character(_) => Occupant { slot: usize::MAX, joined: 0 },
            };
            self.kick_door(i, by, ev);
        }
    }

    /// Door `i` is kicked open, with the leaves that share its doorway: each that is not open is
    /// unlocked and swings at twice its speed. An automatic door stays.
    fn kick_door(&mut self, i: usize, by: Occupant, ev: &mut Vec<Event>) {
        if self.doors[i].auto && self.auto_doors {
            return;
        }
        let mut leaves = vec![i];
        leaves.extend(self.linked_leaves(i));
        for k in leaves {
            if self.door_jammed(k) || self.door_gone(k) || self.door_states[k].open >= 1.0 {
                continue;
            }
            self.gadgets.locked.retain(|d| *d != k);
            // Inside its second after a press it does not swing
            if self.door_states[k].busy > 0.0 {
                self.door_states[k].fast = true;
                continue;
            }
            self.door_states[k].head(true);
            self.door_states[k].fast = true;
            super::door_use::leaves!(self).make_busy(k);
            self.sound_of_door(k, true, by, ev);
            ev.push(Event::Log(format!("t={:.2} door {} kicked open", self.time, self.doors[k].name)));
        }
    }

    fn sound_of_door(&mut self, i: usize, opening: bool, by: Occupant, ev: &mut Vec<Event>) {
        if self.door_sounds && let Some(name) = self.door_start_sound(i, opening) {
            let by = self.sound_by(by);
            self.play_door_sound_opt(i, name, by, ev);
        }
    }

    /// Door `i` is blown apart by the blast at `from` doing `damage`
    fn destroy_door(&mut self, i: usize, from: V3, damage: u32, by: Occupant, ev: &mut Vec<Event>) {
        // The leaves sharing its doorway are unlocked and sent the other way at twice their speed
        for k in self.linked_leaves(i) {
            let s = self.door_states[k];
            if self.door_jammed(k) || s.gone {
                continue;
            }
            // Inside its second after a press it loses its lock all the same, and does not swing
            if s.busy > 0.0 {
                self.gadgets.locked.retain(|d| *d != k);
                self.door_states[k].fast = true;
                continue;
            }
            if s.open != s.target() {
                continue;
            }
            self.gadgets.locked.retain(|d| *d != k);
            let opening = !s.opening;
            self.door_states[k].head(opening);
            self.door_states[k].fast = true;
            super::door_use::leaves!(self).make_busy(k);
            self.sound_of_door(k, opening, by, ev);
        }
        let open = self.door_states[i].open;
        next_rng(&mut self.rng);
        let (seed, count) = (self.rng, self.debris_count);
        self.throw_debris(DoorThrow { door: i, open, from, damage, seed, count, at: self.time });
        ev.push(Event::DoorDebris { door: i, open, from, damage, seed, count });
        ev.push(Event::Log(format!("t={:.2} door {} destroyed", self.time, self.doors[i].name)));
        self.set_door_gone(i, true);
        self.gadgets.locked.retain(|d| *d != i);
        if !self.gadgets.blown.contains(&i) {
            self.gadgets.blown.push(i);
        }
    }

    /// Takes door `i`'s leaf out of the game, or puts it back: nothing to strike, see, use or
    /// move, and the doorway open
    pub fn set_door_gone(&mut self, i: usize, gone: bool) {
        let Some(s) = self.door_states.get_mut(i) else { return };
        s.gone = gone;
        if gone {
            (s.open, s.opening, s.aim, s.fast, s.still) = (1.0, true, None, false, false);
            self.world.set_door_open(i, 1.0);
        }
        self.world.set_door_gone(i, gone);
        if let Some(p) = self.doors[i].portal.filter(|&p| p < self.blocked_portals.len()) {
            self.blocked_portals[p] = crate::door::portal_shut(&self.doors, &self.door_states, p);
            self.doors_moved = self.time;
        }
    }

    /// Whether `p` is in a room of the level (every point of a level with no rooms is)
    pub(super) fn piece_in_room(&self, p: V3) -> bool {
        self.level.rooms().rooms.is_empty() || self.level.rooms().locate(p, None).is_some()
    }

    /// The pieces of a door that was destroyed at `t.at`, as they are now: flown on from there. A door known to have thrown
    /// them already throws none.
    pub fn throw_debris(&mut self, t: DoorThrow) {
        if self.door_throws.iter().any(|k| (k.door, k.seed) == (t.door, t.seed)) {
            return;
        }
        self.door_throws.push(t);
        let others = std::mem::take(&mut self.debris);
        self.spawn_debris(t.door, t.open, t.from, t.damage, t.seed, t.count);
        let ticks = ((self.time - t.at).clamp(0.0, debris::LIFE) / TICK).round() as usize;
        for _ in 0..ticks {
            if self.debris.iter().all(|p| p.rest) {
                break;
            }
            self.step_debris(TICK, false, &mut Vec::new());
        }
        let thrown = std::mem::replace(&mut self.debris, others);
        self.debris.extend(thrown);
    }

    /// The doors `throws` tells of, and no other, have thrown their pieces: what a client is told by a snapshot
    pub fn told_of_debris(&mut self, throws: &[DoorThrow]) {
        if self.door_throws.iter().any(|k| !throws.iter().any(|t| (k.door, k.seed) == (t.door, t.seed))) {
            self.debris.clear();
            self.door_throws.clear();
        }
        for &t in throws {
            self.throw_debris(t);
        }
    }

    /// The pieces door `door` throws (see `debris::thrown`)
    pub(super) fn spawn_debris(&mut self, door: usize, open: f32, from: V3, damage: u32, seed: u64, count: u8) {
        let Some(d) = self.doors.get(door) else { return };
        let brk = self.door_breaking_of(door);
        let thrown = debris::thrown(&brk, d, open, from, damage, count, seed, |p| self.piece_in_room(p), |name| {
            crate::util::find_named(std::path::Path::new("data/model"), name).is_some()
        });
        self.debris.extend(thrown);
    }

    /// The pieces in the air, `dt` on. With `strikes` they break the glass they meet; a client's
    /// are for show.
    pub fn step_debris(&mut self, dt: f32, strikes: bool, ev: &mut Vec<Event>) {
        let mut pieces = std::mem::take(&mut self.debris);
        pieces.retain_mut(|p| {
            if p.rest {
                return true;
            }
            self.fly_piece(p, dt, strikes, ev);
            !p.lost(self.piece_in_room(p.pos))
        });
        pieces.append(&mut self.debris);
        self.debris = pieces;
    }

    /// The nearest man's body on the way from `from` along the unit `dir`, within `reach`: how far,
    /// and the normal there
    fn piece_meets_man(&self, from: V3, dir: V3, reach: f32) -> Option<(f32, V3)> {
        let players = self.players.iter().filter(|p| p.active && p.respawn_at.is_none()).map(|p| (p.player.pos, p.player.crouched));
        let npcs = self.npcs.iter().filter(|n| !n.health.is_dead() && !n.removed && n.in_play()).map(|n| ([n.pos[0], n.floor, n.pos[2]], false));
        players.chain(npcs)
            .flat_map(|(feet, crouched)| self.hit_parts(feet, crouched, [0.0; 3]))
            .filter_map(|part| {
                let t = through_part(from, dir, &part).filter(|&t| t > 0.0 && t <= reach)?;
                let out = [from[0] + dir[0] * t - part.bottom[0], 0.0, from[2] + dir[2] * t - part.bottom[2]];
                Some((t, unit3(out)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    fn fly_piece(&mut self, p: &mut Piece, dt: f32, strikes: bool, ev: &mut Vec<Event>) {
        let to = p.fly(dt);
        let way = sub3(to, p.pos);
        let reach = len3(way);
        if reach < 1e-6 {
            p.touching = false;
            return;
        }
        let dir = unit3(way);
        let face = self.world.raycast_hit(p.pos, dir, reach);
        let man = self.piece_meets_man(p.pos, dir, face.as_ref().map_or(reach, |f| f.dist));
        let at = |d: f32| [p.pos[0] + dir[0] * d, p.pos[1] + dir[1] * d, p.pos[2] + dir[2] * d];
        if let Some((dist, normal)) = man {
            let point = at(dist);
            p.contact(point, normal, false);
            return;
        }
        let Some(hit) = face else {
            p.pos = to;
            p.touching = false;
            return;
        };
        let point = at(hit.dist);
        let fast = dot3(p.vel, p.vel);
        if let Some(gi) = hit.pane.filter(|_| fast >= PIECE_PANE_SPEED * PIECE_PANE_SPEED) {
            let resistance = self.panes[gi].kind.resistance();
            if strikes {
                self.piece_on_pane(gi, point, dir, ev);
            }
            if resistance <= fast * PIECE_PANE_SHARE {
                p.pos = to;
                return;
            }
        }
        let world = hit.door.is_none() && hit.pane.is_none();
        let touched = p.touching;
        p.contact(point, hit.normal, world && hit.normal[1] >= crate::collision::FLOOR_NORMAL_Y);
        if world && !touched && strikes {
            let name = p.model.to_ascii_lowercase();
            if name.contains("wood") || name.contains("metal") {
                let mud = hit.material.and_then(|m| self.surfaces.get(m).copied().flatten()) == Some(MUD);
                let sound = if mud {
                    "F_GRMUD1.WAV"
                } else {
                    match self.surface_of(hit.material) {
                        Surface::Metal => "C_GRMET.WAV",
                        Surface::Wood => "C_GRWOD.WAV",
                        Surface::Earth | Surface::Soft => "C_GREAR.WAV",
                        _ => "C_GRCON.WAV",
                    }
                };
                ev.push(Event::Sound { name: sound.to_string(), at: Some(point), gain: 1.0, by: None });
            }
        }
    }

    fn piece_on_pane(&mut self, gi: usize, at: V3, dir: V3, ev: &mut Vec<Event>) {
        self.knock_on_pane(gi, PIECE_PANE_HIT, at, dir, None, ev);
    }

    /// A hit of `damage` by something thrown or flung, at `at` along `dir`, on pane `gi`
    pub(super) fn knock_on_pane(&mut self, gi: usize, damage: u32, at: V3, dir: V3, by: Option<SoundBy>, ev: &mut Vec<Event>) {
        if self.broken_at[gi].is_some() {
            return;
        }
        if self.pane_hits.len() < self.panes.len() {
            self.pane_hits.resize(self.panes.len(), 0);
        }
        self.pane_hits[gi] += crate::glass::strike_count(damage);
        if !self.panes[gi].kind.blast_breaks(damage, self.pane_hits[gi]) {
            ev.push(Event::Crack { pane: gi, at, dir, by: crate::glass::Strike::Thrown });
            ev.push(Event::Sound { name: "E_GBRKSM.WAV".to_string(), at: Some(at), gain: 1.0, by });
            return;
        }
        self.broken_at[gi] = Some(self.time);
        self.world.switch_off(&self.panes[gi].name);
        next_rng(&mut self.rng);
        ev.push(Event::Glass { pane: gi, at, dir, seed: self.rng, by: crate::glass::Strike::Thrown, damage });
        ev.push(Event::Sound { name: "C_GBRKMD.WAV".to_string(), at: Some(at), gain: 1.0, by });
    }
}

fn sub3(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot3(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn len3(a: V3) -> f32 {
    dot3(a, a).sqrt()
}
