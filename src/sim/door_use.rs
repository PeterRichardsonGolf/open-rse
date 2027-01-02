//! A door's use by any man: a use works every linked leaf, a pressed leaf is busy a while, and an AI man opens the
//! leaf in his way and walks back off one he holds (`Sim::double_doors`)

use super::*;
use super::doornote::{DoorBy, DoorNotes};
use crate::door::BUSY_SECONDS;

/// The doors and what a press of one needs, apart from the rest of the sim: a character's own tick holds him while
/// he works a door
pub(super) struct Leaves<'a> {
    pub rule: bool,
    pub animated: bool,
    pub auto_doors: bool,
    pub locked_doors: bool,
    pub doors: &'a [Door],
    pub states: &'a mut [DoorState],
    pub blown: &'a [usize],
    pub locked: &'a [usize],
    pub jammed: &'a [usize],
    pub notes: &'a mut DoorNotes,
    pub time: f32,
}

/// `Leaves` of the sim `$s`, borrowing only the fields it needs
macro_rules! leaves {
    ($s:expr) => {
        $crate::sim::door_use::Leaves { rule: $s.double_doors, animated: $s.animated_doors, auto_doors: $s.auto_doors, locked_doors: $s.locked_doors, doors: &$s.doors, states: &mut $s.door_states, blown: &$s.gadgets.blown, locked: &$s.gadgets.locked, jammed: &$s.gadgets.jammed, notes: &mut $s.door_notes, time: $s.time }
    };
}
pub(super) use leaves;

/// The other leaves of a double door with door `i`: the doors of its room whose leaf boxes meet its own as they
/// stand shut, as `gone` leaves them
pub(super) fn linked(doors: &[Door], states: &[DoorState], i: usize) -> Vec<usize> {
    let object = |d: &Door| d.anim.is_some_and(|a| a.object);
    let Some(one) = doors.get(i).filter(|d| !object(d)) else { return Vec::new() };
    let room = crate::map::object_room(&one.name);
    (0..doors.len()).filter(|&k| {
        let other = &doors[k];
        k != i && !object(other) && !states.get(k).is_some_and(|s| s.gone) && crate::map::object_room(&other.name) == room && crate::door::leaves_overlap(one, other)
    }).collect()
}

/// Of a doorway's `leaves`, the ones a man walking from `feet` to `next` waits at. Where none stands open, every
/// leaf not open; where one does, only one that is in his way, as the original's man opens the door he walks into
pub(super) fn wanted(rule: bool, states: &[DoorState], world: &CollisionWorld, mut leaves: Vec<usize>, feet: V3, next: V3) -> Vec<usize> {
    if rule {
        let one_open = leaves.iter().any(|&k| states[k].open >= 1.0);
        leaves.retain(|&k| states[k].open < 1.0 && (!one_open || !world.door_path_clear(feet, next, k)));
    }
    leaves
}

impl Leaves<'_> {
    fn object(&self, k: usize) -> bool {
        self.doors[k].anim.is_some_and(|a| a.object)
    }

    /// Why a press cannot work door `k`, as `Sim::door_refused` has it
    fn refused(&self, k: usize) -> bool {
        self.blown.contains(&k) || self.locked.contains(&k) || self.locked_doors && self.jammed.contains(&k)
    }

    /// A leaf just pressed takes no other press for a while. An automatic door and an animated object never do
    pub fn make_busy(&mut self, k: usize) {
        if self.rule && !self.doors[k].auto && !self.object(k) {
            self.states[k].busy = BUSY_SECONDS;
        }
    }

    /// What a use or a plate edge does to door `k`: see `DoorState::press`. Under `animated_doors` only; before, a
    /// repeating animation was no door and a press reversed it as any leaf
    pub fn press(&mut self, k: usize) -> bool {
        // A later door turned by hand waits afresh
        if self.doors[k].leaf.track.is_some() {
            (self.states[k].blocked, self.states[k].wait) = (false, None);
        }
        self.make_busy(k);
        if self.animated {
            self.states[k].press(&self.doors[k])
        } else {
            let opening = !self.states[k].opening;
            self.states[k].head(opening);
            opening
        }
    }

    /// One leaf of a press: locked, jammed, destroyed or busy it is left out, else it turns its own way. The way it
    /// now heads
    pub fn toggle(&mut self, k: usize) -> Option<bool> {
        if self.states[k].gone || self.refused(k) || self.states[k].busy > 0.0 {
            return None;
        }
        Some(self.press(k))
    }

    /// An AI man wants leaf `k` open: the leaves that turned, each with the way it heads, noted as `by`'s. Under
    /// `double_doors` he presses it once it stands shut, and the linked leaves that are not open or on their way
    /// open turn with it. A linked leaf that is stays: a press that shut it would put it in his way, and the next one
    /// would shut the first again, for ever. Before the rule, the one leaf was sent open
    pub fn ai_open(&mut self, k: usize, by: Option<DoorBy>) -> Vec<(usize, bool)> {
        let note = |of: &mut Self, j: usize| {
            if let Some(by) = by {
                of.notes.push(of.time, j, &of.states[j], by, "open");
            }
        };
        if !self.rule {
            note(self, k);
            self.states[k].head(true);
            return vec![(k, true)];
        }
        let s = self.states[k];
        // On its way (held too) it is not pressed again
        if !s.wants_opening() || s.open != s.target() || s.busy > 0.0 || self.auto_doors && self.doors[k].auto || self.refused(k) {
            return Vec::new();
        }
        // One held part open by an aim only needs sending on
        if s.open > 0.0 {
            note(self, k);
            self.states[k].head(true);
            return vec![(k, true)];
        }
        let mut leaves = linked(self.doors, self.states, k);
        leaves.push(k);
        let mut turned = Vec::new();
        for j in leaves {
            if !self.states[j].wants_opening() {
                continue;
            }
            note(self, j);
            turned.extend(self.toggle(j).map(|opening| (j, opening)));
        }
        turned
    }
}

/// A later game's leaf standing open across a man's way from `feet` toward `next`, or being shut there, no farther
/// than a man's width ahead: it leaves no way past itself, so he shuts it and waits to get by
pub(super) fn leaf_to_shut(doors: &[crate::door::Door], states: &[crate::door::DoorState], world: &crate::collision::CollisionWorld, feet: V3, next: V3) -> Option<usize> {
    let (dx, dz) = (next[0] - feet[0], next[2] - feet[2]);
    let far = dx.hypot(dz);
    if far <= 0.0 {
        return None;
    }
    let part = (2.0 * crate::door::ACTOR_RADIUS).min(far) / far;
    let to = [feet[0] + dx * part, feet[1], feet[2] + dz * part];
    (0..doors.len()).find(|&k| {
        let s = &states[k];
        doors[k].leaf.track.is_some() && !s.gone && (s.open >= 1.0 || !s.opening && s.open > 0.0) && !world.door_path_clear(feet, to, k)
    })
}

/// How long a man who has shut or opened a later level's leaf leaves it be: past the time a leaf held by someone in
/// its way waits before it comes back (`LATER_BLOCK_SECONDS`), so that he does not send it at him again at once
pub(super) const LET_BE_SECONDS: f32 = 2.0 * crate::door::LATER_BLOCK_SECONDS;

/// Whether the man `by` may shut leaf `k` at `now`: not one he shut or opened less than `LET_BE_SECONDS` ago
pub(super) fn may_shut(hands: &[(usize, DoorBy, f32)], now: f32, k: usize, by: DoorBy) -> bool {
    !hands.iter().any(|&(door, man, at)| door == k && man == by && now - at < LET_BE_SECONDS)
}

impl Sim {

    /// The man `by` has turned leaf `k` of a later level
    fn hand_on(&mut self, k: usize, by: DoorBy) {
        if self.doors[k].leaf.track.is_some() {
            self.leaf_hands.retain(|&(door, man, _)| (door, man) != (k, by));
            self.leaf_hands.push((k, by, self.time));
        }
    }

    /// The man `by` shuts leaf `k` where it stands open: one press, with its sound, heard as `from`'s. Its partners
    /// go with it, as with a press by hand
    pub(super) fn shut_leaf(&mut self, k: usize, by: DoorBy, from: SoundBy) {
        if self.door_states[k].open < 1.0 || self.door_states[k].busy > 0.0 || !may_shut(&self.leaf_hands, self.time, k, by) {
            return;
        }
        if !self.wait_for_hand(by, k, door_wait::Work::Shut(from)) {
            self.shut_leaf_now(k, by, from);
        }
    }

    /// `shut_leaf`, the man's hand past its work
    pub(super) fn shut_leaf_now(&mut self, k: usize, by: DoorBy, from: SoundBy) {
        if self.double_doors {
            for j in self.linked_leaves(k) {
                if self.door_states[j].opening {
                    // One still busy going the other way goes with it all the same
                    self.door_states[j].busy = 0.0;
                    self.shut_one(j, by, from);
                }
            }
        }
        self.shut_one(k, by, from);
    }

    fn shut_one(&mut self, k: usize, by: DoorBy, from: SoundBy) {
        let was = self.door_states[k];
        let Some(opening) = leaves!(self).toggle(k) else { return };
        self.hand_on(k, by);
        self.door_notes.push(self.time, k, &was, by, "close");
        if let Some(name) = self.door_sounds.then(|| self.door_start_sound(k, opening)).flatten() {
            let at = self.doors[k].center(self.door_states[k].open);
            self.queued.push(Event::Sound { name: name.clone(), at: Some(at), gain: 1.0, by: Some(from) });
            self.emit_door(&name, at, from);
        }
    }

    /// `Leaves::ai_open`
    pub(crate) fn ai_open(&mut self, k: usize, by: Option<DoorBy>) -> Vec<(usize, bool)> {
        let turned = leaves!(self).ai_open(k, by);
        if let Some(by) = by {
            for &(j, _) in &turned {
                self.hand_on(j, by);
            }
        }
        turned
    }

    /// A character on his way wants leaf `k` open (`Sim::operating_door`): his arm first, where the use would turn it
    pub(super) fn npc_open(&mut self, i: usize, k: usize, ev: &mut Vec<Event>) {
        // A busy man works no door: he asks again once he is free
        if self.character_at_work(self.npcs[i].mind.as_ref()) {
            return;
        }
        let s = self.door_states[k];
        let turns = s.wants_opening() && (!self.double_doors || s.open == s.target() && s.busy <= 0.0 && self.door_refused(k).is_none());
        if !(turns && self.wait_for_hand(DoorBy::Npc(i), k, door_wait::Work::Npc)) {
            self.npc_open_now(i, k, ev);
        }
    }

    /// The character's opening of leaf `k` and its linked leaves, with their sounds as the hearing has them: a
    /// terrorist's, or a hostage's
    pub(super) fn npc_open_now(&mut self, i: usize, k: usize, ev: &mut Vec<Event>) {
        if !self.door_states[k].wants_opening() {
            return;
        }
        let hostage = self.npcs[i].mind.is_none();
        let side = if hostage { hearing::Side::Hostage } else { hearing::Side::Terrorist };
        for (k, opening) in self.ai_open(k, Some(DoorBy::Npc(i))) {
            let sound = door_sound_name(&self.doors, self.door_sounds, self.auto_doors, k, opening);
            if let Some(sound) = sound {
                let at = self.doors[k].center(self.door_states[k].open);
                ev.push(Event::Sound { name: sound.clone(), at: Some(at), gain: 1.0, by: Some(SoundBy::Npc(i)) });
                if self.original_hearing {
                    let (min, max) = self.ranges.get(&sound.to_ascii_lowercase()).copied().unwrap_or(hearing::DOOR_RANGE);
                    self.heard.push(hearing::Heard { at, min, max, kinds: hearing::Kind::Door.bit(), side, by: Some(i) });
                }
            }
            let verb = if opening { "opens" } else { "shuts" };
            let who = if hostage { format!("hostage {}", self.npcs[i].name) } else { format!("character {i}") };
            ev.push(Event::Log(format!("t={:.2} {who} {verb} door {}", self.time, self.doors[k].name)));
        }
    }

    /// `wanted`
    pub(super) fn leaves_wanted(&self, of: &[usize], feet: V3, next: V3) -> Vec<usize> {
        wanted(self.double_doors, &self.door_states, &self.world, of.to_vec(), feet, next)
    }

    /// A team's own opening of leaf `k` for the man in `slot`, past his use key. Under `double_doors` it is a press,
    /// with its sounds
    pub(super) fn team_open(&mut self, k: usize, slot: usize) {
        // A busy man works no door: he is asked again
        if self.hands_at_work(slot) {
            return;
        }
        // Only a use that would turn the leaf takes a motion
        let s = self.door_states[k];
        let turns = s.wants_opening() && (!self.double_doors || s.open == s.target() && s.busy <= 0.0 && !(self.auto_doors && self.doors[k].auto) && self.door_refused(k).is_none());
        if !(turns && self.wait_for_hand(DoorBy::Slot(slot), k, door_wait::Work::Team)) {
            self.team_open_now(k, slot);
        }
    }

    /// `team_open`, the man's hand past its work
    pub(super) fn team_open_now(&mut self, k: usize, slot: usize) {
        if !self.double_doors {
            self.door_states[k].head(true);
            return;
        }
        for (j, opening) in self.ai_open(k, Some(DoorBy::Slot(slot))) {
            if let Some(name) = self.door_sounds.then(|| self.door_start_sound(j, opening)).flatten() {
                let at = self.doors[j].center(self.door_states[j].open);
                self.queued.push(Event::Sound { name: name.clone(), at: Some(at), gain: 1.0, by: Some(SoundBy::Player(slot)) });
                self.emit_door(&name, at, SoundBy::Player(slot));
            }
        }
    }

    /// A character who holds up the leaf of `door` turns to its middle and walks back off it, at the pace he has: a
    /// terrorist by his own gait, a hostage `hurry`ing or not. Whether he did: a wall behind him may let him no further,
    /// and he does not step off a drop
    pub(super) fn back_off(&mut self, i: usize, door: usize, hurry: bool, dt: f32) -> bool {
        let n = &self.npcs[i];
        if !self.double_doors || !self.leaf_held_by(door, [n.pos[0], n.floor, n.pos[2]]) {
            return false;
        }
        let middle = self.doors[door].center(self.door_states[door].open);
        let (x, z) = (n.pos[0] - middle[0], n.pos[2] - middle[2]);
        let far = x.hypot(z);
        if far <= 0.0 {
            return false;
        }
        // With the legs' table (`Sim::terrorist_legs`) he has the legs and the speed of a man who walks back
        let legs = self.terrorist_legs && self.terrorist_pace && self.pace.is_some() && self.leg_pace.is_some() && n.has_terrorist_motions();
        if let Some(mind) = self.npcs[i].mind.as_mut().filter(|_| legs) {
            mind.stride = super::fight::Stride::Back;
        }
        let n = &self.npcs[i];
        let hurry = hurry && !n.wading;
        // A hostage has its own backward walk (`Sim::yield_legs`)
        let own = n.mind.is_none().then(|| self.hostage_row(i, hurry, super::terrorist::Way::Back).zip(self.hostage_row_speed(i, hurry, super::terrorist::Way::Back))).flatten();
        let full = match &n.mind {
            Some(mind) => mind.walk_speed(n, if self.terrorist_pace { self.pace } else { None }, self.leg_pace.filter(|_| self.terrorist_pace && self.terrorist_legs), self.motion_clock),
            None => own.map_or_else(|| self.hostage_speed(i, hurry), |o| o.1),
        };
        // Backing off a leaf he keeps his team's pace too (`team_pace`)
        let run = n.mind.as_ref().map_or(hurry, |mind| mind.gait == characters::Gait::Run && !n.wading);
        let step = self.npcs[i].pace.walk(full, run) * dt;
        let d = [x / far * step, z / far * step];
        let npc = &mut self.npcs[i];
        npc.yaw = (-d[0]).atan2(-d[1]).to_degrees();
        let (from, rooms) = (npc.pos, npc.walk_rooms.clone());
        let (to, own_floor) = if self.body_rooms {
            let (to, floor) = Sim::walk_in_own_rooms(&mut self.world, &mut self.applied_rooms, &self.visibility, &self.level, self.sht.as_ref(), self.culling, self.area_floors, self.link_floor, npc, d, dt);
            (to, Some(floor))
        } else {
            (characters::walk_body(&self.world, npc, d, dt).0, None)
        };
        let floor = own_floor.unwrap_or_else(|| self.world.ground_at(to[0], to[2], npc.floor + terrorist::STEP)).unwrap_or(npc.floor);
        if npc.floor - floor > terrorist::STEP || (to[0] - from[0]).hypot(to[2] - from[2]) <= step * 0.01 {
            npc.walk_rooms = rooms;
            return false;
        }
        npc.pos = [to[0], npc.pos[1] + floor - npc.floor, to[2]];
        npc.floor = floor;
        self.leaf_stepped.push(i);
        let npc = &mut self.npcs[i];
        if let Some(mind) = npc.mind.as_ref().filter(|_| legs) {
            let clip = mind.table_legs(mind.gait, npc.health.leg_wounds > 0);
            npc.legs = self.leg_pace.and_then(|t| t.speed(clip)).map(|_| clip);
        }
        if npc.mind.is_none() {
            if self.yield_legs {
                npc.legs = own.map(|o| o.0);
            }
            npc.gait = if hurry { characters::Gait::Run } else { characters::Gait::Walk };
        }
        true
    }
}
