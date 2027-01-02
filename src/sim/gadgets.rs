//! The kit's gadgets in play (the rules are in `crate::gadget`): taking an item out, the timed
//! action on an object or a door, putting a charge down and setting it off, the heartbeat
//! sensor's blips. The client calls `gadget_tick` once a tick with the fire button, as a gadget
//! in hand takes the place of the gun, and reads `gadgets.events` for what was done.
//!
//! A single-player feature: it is not in the checksum and not on the wire.

use super::*;
use crate::equipment::{ChargeKind, DropKind, ItemDef, ItemKind};
use crate::action_bar::{ActionBar, ActionId};
use crate::gadget::{self, Blip, GadgetEvent, Hold, Placed, Target};

/// Eye-to-door-origin distance (units) that cancels a player's lockpick while moving
pub(super) const PICK_CANCEL_DIST: f32 = 350.0;
/// Flat look-angle offset (radians) that cancels a player's lockpick while standing still
const PICK_CANCEL_ANGLE: f32 = 1.0;
/// Maximum 3D eye-to-object distance (units) to work a mission objective object
pub const OBJECT_USE_REACH: f32 = 125.0;
/// Maximum flat look-angle offset (radians) either way to work a mission objective object
pub const OBJECT_USE_ANGLE: f32 = 0.78707;
/// Maximum random delay (seconds) before a Switch-triggered Disarm Bomb detonates
const SWITCH_BOMB_MAX: f32 = 5.0;

/// How far a placed charge sits off the surface it is on, so that it is in the air of the room
pub(super) const OFF_SURFACE: f32 = 4.0;
const UNLOCK_NOTICE: f32 = 1.5;

/// How far all round a heartbeat sensor finds people, in map units (a distance the original fixes)
pub const SENSE_RANGE: f32 = 1000.0;
/// How far it finds them within `SENSE_CONE` of the way it faces (a distance the original fixes)
pub const SENSE_FAR: f32 = 3000.0;
/// The cosine of the half angle, 30 degrees, of the cone it reaches farther in (fixed by the original)
const SENSE_CONE: f32 = 0.866_025_4;
/// Seconds a man who went down is still found (fixed by the original)
const SENSE_DOWN: f32 = 0.5;

impl Sim {
    /// Gives a player the gadgets of a kit, replacing what they had
    pub fn give_items(&mut self, slot: usize, items: &[(Rc<ItemDef>, u32)]) {
        if self.players.get(slot).is_some() {
            let night = self.gadgets.night(slot);
            *self.gadgets.loadout(slot) = gadget::Loadout::new(items);
            self.gadgets.loadout(slot).night = night;
        }
    }

    /// Records the plan's order of a player's items, grenades among them
    pub fn set_item_order(&mut self, slot: usize, order: Vec<String>) {
        if self.players.get(slot).is_some() {
            self.gadgets.loadout(slot).order = order;
        }
    }

    /// The inventory's item key: takes out the next gadget, putting a grenade away first, or
    /// after the last puts the gadget away. Returns whether one is in hand now.
    pub fn select_gadget(&mut self, slot: usize) -> bool {
        if self.in_a_fall(slot) {
            return false;
        }
        let Some(p) = self.players.get_mut(slot) else { return false };
        if p.throw.is_none() {
            p.equipped_grenade = false;
        }
        self.gadgets.set_hold(slot, None);
        self.gadgets.loadout(slot).select_next()
    }

    /// Whether man `slot` is in a fall or landing from one, or has his hand at a door, when he does nothing else
    fn in_a_fall(&self, slot: usize) -> bool {
        self.players.get(slot).is_some_and(|p| p.plunge.holds(self.time)) || self.door_busy(slot)
    }

    /// The gun's or the grenade's key: the gadget goes away
    pub fn put_away_gadget(&mut self, slot: usize) {
        if self.gadgets.in_hand(slot) && !self.in_a_fall(slot) {
            self.gadgets.loadout(slot).put_away();
            self.gadgets.set_hold(slot, None);
        }
    }

    /// Takes back what a door entry that was stopped had begun, for each of `slots`: a grenade being
    /// wound up or swung is not thrown and the one in hand is put away, a gadget in hand is put away,
    /// and a charge they put on one of `doors` is taken off it and given back. A grenade already let
    /// go is out of anyone's hands and goes off as it was thrown.
    pub fn disarm_entry(&mut self, slots: &[usize], doors: &[usize]) {
        for &slot in slots {
            let Some(p) = self.players.get_mut(slot) else { continue };
            p.charge_from = None;
            p.throw_guard = None;
            if p.throw.is_some_and(|t| !t.thrown) {
                p.throw = None;
            }
            if p.throw.is_none() {
                p.equipped_grenade = false;
            }
            self.put_away_gadget(slot);
            let mine: Vec<usize> = self.gadgets.placed.iter().enumerate().filter(|(_, c)| c.by == slot && c.door.is_some_and(|d| doors.contains(&d))).map(|(i, _)| i).collect();
            for &i in mine.iter().rev() {
                let c = self.gadgets.placed.remove(i);
                // By the original's rules its count has not dropped: its record is free again
                match self.gadgets.loadout(slot).items.iter_mut().find(|item| item.out == Some(c.id)) {
                    Some(item) => item.out = None,
                    None => self.gadgets.loadout(slot).give_back(crate::equipment::ItemKind::Charge(c.kind)),
                }
            }
        }
    }

    /// Where the player looks, in map space
    pub(super) fn gaze(&self, slot: usize) -> V3 {
        let p = &self.players[slot];
        let (yaw, pitch) = Input { yaw: p.look.0, pitch: p.look.1, ..Input::default() }.look();
        let f = forward(yaw, pitch);
        [f[0], f[1], -f[2]]
    }

    /// The door the player is looking at and in reach of
    pub(super) fn door_ahead(&self, slot: usize) -> Option<usize> {
        self.usable_door_target(self.eye(slot), self.gaze(slot), DOOR_REACH)
    }

    /// The mission object a use press of `slot` works, and how far it is
    pub(super) fn object_to_use(&self, slot: usize, eye: V3, look: V3) -> Option<(usize, f32)> {
        if !self.charge_rules {
            return self.object_ahead(eye, look);
        }
        match self.use_target(Some(slot), eye, look)? {
            UseTarget::Object(i) => Some((i, dist3(eye, self.gadgets.objects[i].pos))),
            UseTarget::Door(_) => None,
        }
    }

    /// Locks the door ahead, which a lockpick then opens
    pub fn lock_door_ahead(&mut self, slot: usize) -> Option<usize> {
        if self.in_a_fall(slot) {
            return None;
        }
        let Some(i) = self.door_ahead(slot) else {
            self.announce(slot, "NO DOOR IN REACH", 1.5);
            return None;
        };
        if !self.gadgets.locked.contains(&i) && !self.gadgets.blown.contains(&i) {
            self.door_states[i].head(false);
            self.gadgets.locked.push(i);
        }
        let why = self.door_refused(i).unwrap_or("DOOR LOCKED");
        self.announce(slot, why, 1.5);
        Some(i)
    }

    /// The other leaves of a double door with door `i`. Under `double_doors`, the doors of its room whose leaf boxes
    /// meet its own as they stand shut; before, those in its doorway
    pub fn linked_leaves(&self, i: usize) -> Vec<usize> {
        if self.double_doors {
            return super::door_use::linked(&self.doors, &self.door_states, i);
        }
        let Some(portal) = self.doors.get(i).and_then(|d| d.portal) else { return Vec::new() };
        (0..self.doors.len()).filter(|&k| k != i && self.doors[k].portal == Some(portal) && !self.door_gone(k)).collect()
    }

    /// Locks every door whose map record carries the locked flag (0x8), under `locked_doors`
    pub fn apply_map_locks(&mut self) {
        if !self.locked_doors {
            return;
        }
        for i in 0..self.doors.len() {
            if self.doors[i].start_locked && !self.gadgets.locked.contains(&i) {
                self.gadgets.locked.push(i);
            }
        }
    }

    /// Applies a mission file's `DoorStates` entries, under `locked_doors`:
    /// 1 = locked (with linked leaves), 2 = jammed (locked, never opens, takes no damage),
    /// 3 = starts swinging open without sound
    pub fn apply_door_states(&mut self, states: &[(String, crate::mission::DoorStateKind)]) {
        if !self.locked_doors {
            return;
        }
        use crate::mission::DoorStateKind;
        for (name, kind) in states {
            let matches: Vec<usize> = (0..self.doors.len()).filter(|&i| self.doors[i].name.eq_ignore_ascii_case(name)).collect();
            for i in matches {
                match kind {
                    DoorStateKind::Locked => {
                        let mut leaves = self.linked_leaves(i);
                        leaves.push(i);
                        for d in leaves {
                            if !self.gadgets.locked.contains(&d) {
                                self.gadgets.locked.push(d);
                            }
                        }
                    }
                    DoorStateKind::Jammed => {
                        if !self.gadgets.jammed.contains(&i) {
                            self.gadgets.jammed.push(i);
                        }
                        if !self.gadgets.locked.contains(&i) {
                            self.gadgets.locked.push(i);
                        }
                    }
                    DoorStateKind::Open => {
                        if let Some(s) = self.door_states.get_mut(i) {
                            s.head(true);
                            super::door_use::leaves!(self).make_busy(i);
                        }
                    }
                }
            }
        }
    }

    /// Whether `slot` is currently picking a locked door
    pub fn is_picking(&self, slot: usize) -> bool {
        matches!(self.gadgets.hold_of(slot), Some(Hold { target: Target::Lock(_), .. }))
    }

    /// Whether `slot` is currently holding use on a locked door or a mission objective object
    pub fn is_working(&self, slot: usize) -> bool {
        matches!(self.gadgets.hold_of(slot), Some(Hold { target: Target::Lock(_) | Target::Object(_), .. }))
    }

    /// Whether the line from `eye` to the middle of `o`'s model meets the object before any face of the level. The line goes
    /// through the room's own grid cell by cell and ends in the first cell where it meets anything, so a face in an earlier
    /// cell than the object's hides it whatever number the object gives
    pub(super) fn object_in_sight(&self, o: &gadget::MissionObject, eye: V3) -> bool {
        // Without the shapes' rule the line goes to the object's origin, and only the level's faces stand in its way
        let to = if self.object_shapes { o.middle() } else { o.pos };
        let far = dist3(eye, to);
        if far <= 1e-4 {
            return true;
        }
        let dir = [(to[0] - eye[0]) / far, (to[1] - eye[1]) / far, (to[2] - eye[2]) / far];
        let face = self.world.raycast_hit(eye, dir, far);
        if o.body.is_none() || !self.object_shapes {
            return face.is_none_or(|h| h.dist >= far - 1.0);
        }
        match (o.met_at(eye, dir), face) {
            (None, _) => false,
            (Some(gadget::Met::At(n) | gadget::Met::End(n, _)), None) => n <= far,
            (Some(gadget::Met::At(n)), Some(face)) => n < face.dist,
            (Some(gadget::Met::End(n, _)), Some(face)) => n < face.dist && self.sht.as_ref().is_some_and(|sht| {
                let room = sht.rooms.iter().find(|r| face.room.is_some() && crate::map::object_room(&r.name) == face.room);
                room.and_then(|r| r.cell_from(eye, dir, o.pos)).is_some_and(|begins| begins <= face.dist)
            }),
        }
    }

    /// Nearest active, undone mission objective object within 125 units (3D) and 0.78707 rad flat
    /// of `(eye, look)` that the use key's line meets first (`object_in_sight`)
    pub(super) fn object_ahead(&self, eye: V3, look: V3) -> Option<(usize, f32)> {
        let look_len = look[0].hypot(look[2]);
        let mut best: Option<(usize, f32)> = None;
        for (i, o) in self.gadgets.objects.iter().enumerate() {
            if !o.workable() {
                continue;
            }
            let dist = dist3(eye, o.pos);
            if dist >= OBJECT_USE_REACH {
                continue;
            }
            let (dx, dz) = (o.pos[0] - eye[0], o.pos[2] - eye[2]);
            let flat_len = dx.hypot(dz);
            if flat_len > 1e-4 && look_len > 1e-4 {
                let cos = ((look[0] * dx + look[2] * dz) / (look_len * flat_len)).clamp(-1.0, 1.0);
                if cos.acos() > OBJECT_USE_ANGLE {
                    continue;
                }
            }
            if dist > 1e-4 && !self.object_in_sight(o, eye) {
                continue;
            }
            if best.is_none_or(|(_, b)| dist < b) {
                best = Some((i, dist));
            }
        }
        best
    }

    /// Begins picking locked door `door` for `slot` (playing the locked sound)
    pub(super) fn start_lockpick(&mut self, slot: usize, door: usize, ev: &mut Vec<Event>) {
        self.start_lockpick_by(slot, door, true, ev);
    }

    fn start_lockpick_by(&mut self, slot: usize, door: usize, from_use: bool, ev: &mut Vec<Event>) {
        if self.gadgets.blown.contains(&door) || !self.gadgets.locked.contains(&door) {
            return;
        }
        let electronics = self.players.get(slot).map_or(crate::actor::DEFAULT_SKILL, |p| p.electronics);
        let has_kit = self.gadgets.loadout_of(slot).is_some_and(|l| l.count(ItemKind::LockpickKit) > 0);
        let duration = gadget::pick_seconds(electronics, has_kit);
        self.gadgets.set_hold(slot, Some(Hold { target: Target::Lock(door), elapsed: -self.put_away_wait(slot), duration }));
        if let Some(p) = self.players.get_mut(slot) {
            p.use_holding = from_use;
        }
        if self.door_sounds {
            self.play_door_sound(door, crate::door::LOCKED_SOUND.to_string(), SoundBy::Player(slot), ev);
        }
    }

    /// Begins working active mission objective object `oi` for `slot` (Switch finishes at once)
    pub(super) fn start_object_work(&mut self, slot: usize, oi: usize, from_use: bool, ev: &mut Vec<Event>) {
        let Some(o) = self.gadgets.objects.get(oi).filter(|o| o.workable()) else { return };
        let (demo, elec) = self.players.get(slot).map_or((crate::actor::DEFAULT_SKILL, crate::actor::DEFAULT_SKILL), |p| (p.demolitions, p.electronics));
        let has_demo = self.gadgets.loadout_of(slot).is_some_and(|l| l.count(ItemKind::DemolitionsKit) > 0);
        let has_elec = self.gadgets.loadout_of(slot).is_some_and(|l| l.count(ItemKind::ElectronicsKit) > 0);
        let duration = o.work_seconds(demo, elec, has_demo, has_elec);
        if duration <= 0.0 {
            self.finish_object_work(Some(SoundBy::Player(slot)), oi, ev);
            return;
        }
        self.gadgets.set_hold(slot, Some(Hold { target: Target::Object(oi), elapsed: -self.put_away_wait(slot), duration }));
        if let Some(p) = self.players.get_mut(slot) {
            p.use_holding = from_use;
        }
    }

    /// How long work just begun waits under the load rule for `slot`'s gun to be put away: its time and its bar stand
    /// still till then (`Hold::elapsed` below none)
    fn put_away_wait(&self, slot: usize) -> f32 {
        if !self.load_pace {
            return 0.0;
        }
        let crouched = self.players.get(slot).is_some_and(|p| p.player.crouched);
        super::arms::away_seconds(super::arms::hand_of(self, slot), super::arms::Stance { crouched, terrorist: false }, self.motion_clock)
    }

    /// Whether the player's own lockpick on `door` is cancelled by walking too far while moving
    /// (>= 350 from eye to door origin) or turning too far away while standing (> 1.0 rad flat)
    fn lockpick_cancelled(&self, slot: usize, door: usize, moving: bool) -> bool {
        let Some(p) = self.players.get(slot) else { return true };
        if p.ai_played {
            return false;
        }
        let Some(d) = self.doors.get(door) else { return true };
        let eye = self.eye(slot);
        // Under the load rule to the middle of the leaf as it stands, not to the hinge
        let pt = if self.load_pace { d.center(self.door_states[door].open) } else { d.origin };
        if moving {
            let d2 = (pt[0] - eye[0]).powi(2) + (pt[1] - eye[1]).powi(2) + (pt[2] - eye[2]).powi(2);
            d2 >= PICK_CANCEL_DIST * PICK_CANCEL_DIST
        } else {
            let to_x = pt[0] - eye[0];
            let to_z = pt[2] - eye[2];
            let to_len = to_x.hypot(to_z);
            if to_len <= 1e-4 {
                return false;
            }
            let look = self.gaze(slot);
            let look_len = look[0].hypot(look[2]);
            if look_len <= 1e-4 {
                return false;
            }
            let cos = ((look[0] * to_x + look[2] * to_z) / (look_len * to_len)).clamp(-1.0, 1.0);
            cos.acos() > PICK_CANCEL_ANGLE
        }
    }

    /// Advances or cancels a `use_key`-driven hold (locked door or mission object) for `slot`;
    /// returns whether still holding
    pub(super) fn step_use_hold(&mut self, slot: usize, held: bool, moving: bool, dt: f32, ev: &mut Vec<Event>) -> bool {
        if !self.players.get(slot).is_some_and(|p| p.use_holding) {
            return false;
        }
        self.advance_use_hold(slot, held, moving, dt, ev)
    }

    fn advance_use_hold(&mut self, slot: usize, held: bool, moving: bool, dt: f32, ev: &mut Vec<Event>) -> bool {
        // The work's time stands while his gun is put away or drawn
        let drawing = self.load_pace && self.players.get(slot).is_some_and(|p| p.arms.draw_until > self.time);
        let dt = if drawing { 0.0 } else { dt };
        match self.gadgets.hold_of(slot).map(|h| h.target.clone()) {
            Some(Target::Lock(door)) => {
                if !held || !self.gadgets.locked.contains(&door) || self.gadgets.blown.contains(&door) || self.lockpick_cancelled(slot, door, moving) {
                    self.gadgets.set_hold(slot, None);
                    return false;
                }
                let mut hold = self.gadgets.hold_of(slot).cloned().unwrap();
                if hold.advance(dt) {
                    self.gadgets.set_hold(slot, None);
                    self.finish_lockpick(slot, door, ev);
                    return false;
                }
                self.gadgets.set_hold(slot, Some(hold));
                true
            }
            Some(Target::Object(oi)) => {
                if !held || !self.gadgets.objects.get(oi).is_some_and(|o| o.workable()) {
                    self.gadgets.set_hold(slot, None);
                    return false;
                }
                let mut hold = self.gadgets.hold_of(slot).cloned().unwrap();
                if hold.advance(dt) {
                    self.gadgets.set_hold(slot, None);
                    self.finish_object_work(Some(SoundBy::Player(slot)), oi, ev);
                    return false;
                }
                self.gadgets.set_hold(slot, Some(hold));
                true
            }
            _ => false,
        }
    }

    /// Completes working mission object `oi`: marks it done, activates linked objects (or schedules
    /// a 0..5 s detonation when a Switch links to an undone Disarm Bomb), plays completed sound,
    /// and notifies victory conditions. With `Sim::object_links` a link that names a placed sound starts it, or stops it
    /// if it plays. `by` is the man who worked it; none when a plate did
    pub(super) fn finish_object_work(&mut self, by: Option<SoundBy>, oi: usize, ev: &mut Vec<Event>) {
        let now = self.time;
        let slot = match by {
            Some(SoundBy::Player(s)) => Some(s),
            _ => None,
        };
        let (object, action, text, linked, done_sound, pos) = {
            let o = &mut self.gadgets.objects[oi];
            o.done = true;
            (o.name.clone(), o.action.clone(), o.done_text(), o.linked.clone(), o.done_sound.clone(), o.pos)
        };
        let is_switch = action.eq_ignore_ascii_case("switch");
        if let Some(slot) = slot {
            self.gadgets.bar_done = Some((slot, ActionId::of_object(&action), now));
        }
        ev.push(Event::Log(format!("t={now:.2} {action}: {object} done by {}", match by {
            Some(SoundBy::Player(s)) => format!("player {s}"),
            Some(SoundBy::Npc(i)) => format!("character {i}"),
            None => "a plate".to_string(),
        })));
        self.objective_event(&object);
        for other in linked {
            let mut scheduled_bomb = false;
            let mut activated_obj = false;
            let destroyed = self.gadgets.all_gone(&other);
            for target in self.gadgets.objects.iter_mut().filter(|o| o.name.eq_ignore_ascii_case(&other) && !o.wear.gone) {
                if is_switch && target.action.eq_ignore_ascii_case("disarm bomb") && !target.done {
                    let u = (next_rng(&mut self.rng) >> 40) as f32 / (1u32 << 24) as f32;
                    let due = now + u * SWITCH_BOMB_MAX;
                    self.pending_bombs.push((target.name.clone(), target.pos, due));
                    scheduled_bomb = true;
                } else {
                    target.active = true;
                    activated_obj = true;
                }
            }
            if !scheduled_bomb && !activated_obj && !destroyed {
                if !self.object_links {
                    self.objective_event(&other);
                } else if let Some(k) = self.emitters.iter().position(|e| e.def.name == other) {
                    self.toggle_sound(k, by, ev);
                }
            }
        }
        if let Some(sound) = done_sound {
            ev.push(Event::Sound { name: sound, at: Some(pos), gain: 1.0, by });
        }
        if let Some(slot) = slot {
            self.gadgets.events.push(GadgetEvent::ObjectDone { object, action, by: slot });
            self.announce(slot, text, 2.0);
        }
    }

    /// Fires any Switch-triggered bombs whose random 0..5 s fuse has elapsed
    pub(super) fn tick_pending_bombs(&mut self, ev: &mut Vec<Event>) {
        if self.pending_bombs.is_empty() {
            return;
        }
        let now = self.time;
        let mut due = Vec::new();
        self.pending_bombs.retain(|item| {
            if now >= item.2 {
                due.push((item.0.clone(), item.1));
                false
            } else {
                true
            }
        });
        for (name, pos) in due {
            // Only detonate if still not disarmed
            if self.gadgets.objects.iter().any(|o| o.name.eq_ignore_ascii_case(&name) && o.done) {
                continue;
            }
            // The bomb is destroyed as by anything else, once and however tough
            if self.objective_objects {
                ev.push(Event::Log(format!("t={now:.2} bomb {name} set off by switch")));
                for i in 0..self.gadgets.objects.len() {
                    if self.gadgets.objects[i].name.eq_ignore_ascii_case(&name) {
                        self.destroy_objective(i, Occupant { slot: usize::MAX, joined: 0 }, ev);
                    }
                }
                continue;
            }
            let mut destroyed = crate::gadget::Destroyed::default();
            for o in self.gadgets.objects.iter_mut().filter(|o| o.name.eq_ignore_ascii_case(&name)) {
                o.done = true;
                destroyed = o.destroyed.clone();
            }
            ev.push(Event::Log(format!("t={now:.2} bomb {name} detonated by switch: {}", destroyed.effect)));
            self.objective_event(&name);
            let by = Occupant { slot: usize::MAX, joined: 0 };
            // Recordings from before devices broke have a C4's blast for every bomb
            if !self.objects_break {
                self.blast(pos, by, None, "C4", None, None, ev);
                continue;
            }
            if let Some(name) = destroyed.sound {
                ev.push(Event::Sound { name, at: Some(pos), gain: 1.0, by: None });
            }
            self.effect_blast(&destroyed.effect, pos, by, ev);
        }
    }

    /// Completes picking `door`: plays unlock sound and unlocks every linked leaf then `door`,
    /// opening each in the same moment unless jammed
    fn finish_lockpick(&mut self, slot: usize, door: usize, ev: &mut Vec<Event>) {
        let now = self.time;
        let mut leaves = self.linked_leaves(door);
        leaves.push(door);
        for d in leaves {
            if self.door_sounds {
                self.play_door_sound(d, crate::door::UNLOCK_SOUND.to_string(), SoundBy::Player(slot), ev);
            }
            self.gadgets.locked.retain(|x| *x != d);
            self.door_notes.push(self.time, d, &self.door_states[d], crate::sim::doornote::DoorBy::Slot(slot), "unlock");
            if !self.gadgets.jammed.contains(&d) && !self.gadgets.blown.contains(&d) {
                // Under `double_doors` the pick opens each leaf with a press of its own
                let opening = if self.double_doors { super::door_use::leaves!(self).toggle(d) } else { self.door_states[d].head(true); Some(true) };
                if self.door_sounds && let Some(name) = opening.and_then(|opening| self.door_start_sound(d, opening)) {
                    self.play_door_sound(d, name, SoundBy::Player(slot), ev);
                }
            }
        }
        self.gadgets.bar_done = Some((slot, ActionId::Lock, now));
        ev.push(Event::Log(format!("t={now:.2} door {} unlocked by player {slot}", self.doors[door].name)));
        self.gadgets.events.push(GadgetEvent::DoorUnlocked { door, by: slot });
        self.announce(slot, "LOCK PICKED", UNLOCK_NOTICE);
    }

    /// Why a use press cannot work door `i`, if it cannot
    pub(super) fn door_refused(&self, i: usize) -> Option<&'static str> {
        if self.gadgets.blown.contains(&i) {
            Some("DOOR DESTROYED")
        } else if self.gadgets.locked.contains(&i) {
            Some("DOOR LOCKED")
        } else if self.locked_doors && self.gadgets.jammed.contains(&i) {
            Some("DOOR JAMMED")
        } else {
            None
        }
    }

    /// The heartbeats the sensor in `slot`'s hand picks up: the living characters in range, the
    /// nearest first. Empty unless the sensor is out.
    pub fn heartbeats(&self, slot: usize) -> Vec<Blip> {
        if self.gadgets.loadout_of(slot).and_then(|l| l.kind()) != Some(ItemKind::HeartbeatSensor) {
            return Vec::new();
        }
        let Some(p) = self.players.get(slot) else { return Vec::new() };
        let yaw = dequantize(p.look.0).to_radians();
        let (s, c) = yaw.sin_cos();
        let targets: Vec<(V3, bool)> = self.npcs.iter().filter(|n| n.in_play() && !n.health.is_dead()).map(|n| ([n.pos[0], n.floor, n.pos[2]], n.mind.is_some())).collect();
        gadget::blips(p.player.pos, [-s, c], [c, s], &targets, gadget::SENSOR_RANGE)
    }

    /// The characters (indices into `npcs`) the heartbeat sensors of `slot`'s side find, which its maps
    /// mark. Sensors: the one in the hand of any man of the side, the player or not (a sensor
    /// carried while another item or the gun is out does not sense), and the remote ones the side
    /// put down. A character is found within `SENSE_RANGE` of one, all round, or within `SENSE_FAR`
    /// the way it faces: a man's sensor the way he looks, one put down always toward +z. One who
    /// went down is found `SENSE_DOWN` seconds more; one in a room the mission hides from sensors
    /// is not. Looked at afresh each time: nothing is remembered.
    ///
    /// A jammer hides only the people of its own side from the other's sensors, so it hides nobody here.
    pub fn sensed(&self, slot: usize) -> Vec<usize> {
        let found = self.sensors_of(slot);
        (0..self.npcs.len()).filter(|&i| {
            let n = &self.npcs[i];
            let gone = matches!(n.health.state, crate::combat::NpcState::Dead { start, .. } if self.time - start >= SENSE_DOWN);
            n.in_play() && !gone && self.sensed_at(&found, [n.pos[0], n.floor, n.pos[2]])
        }).collect()
    }

    /// The decoys (indices into the devices put down) the heartbeat sensors of `slot`'s side find: each is a person to them
    pub fn sensed_decoys(&self, slot: usize) -> Vec<usize> {
        let found = self.sensors_of(slot);
        self.gadgets.pucks.iter().enumerate().filter(|(_, p)| p.kind == DropKind::Decoy && self.sensed_at(&found, p.pos)).map(|(i, _)| i).collect()
    }

    /// The heartbeat sensors of `slot`'s side: where each is and which way it faces
    fn sensors_of(&self, slot: usize) -> Vec<(V3, V3)> {
        let Some(side) = self.players.get(slot).map(|p| p.side) else { return Vec::new() };
        let ours = |i: usize| self.players.get(i).is_some_and(|p| p.side == side);
        let mut sources: Vec<(V3, V3)> = self.gadgets.pucks.iter().filter(|p| p.kind == DropKind::Sensor && ours(p.by)).map(|p| (p.pos, [0.0, 0.0, 1.0])).collect();
        sources.extend((0..self.players.len()).filter(|&i| {
            let p = &self.players[i];
            ours(i) && p.active && p.respawn_at.is_none() && self.gadgets.loadout_of(i).and_then(|l| l.kind()) == Some(ItemKind::HeartbeatSensor)
        }).map(|i| (self.players[i].player.pos, self.gaze(i))));
        sources
    }

    /// Whether one of the sensors `sources` finds a person at `at`
    fn sensed_at(&self, sources: &[(V3, V3)], at: V3) -> bool {
        let finds = |(from, faces): &(V3, V3), at: V3| {
            let d: V3 = std::array::from_fn(|k| at[k] - from[k]);
            let far = d.iter().map(|x| x * x).sum::<f32>();
            far < SENSE_RANGE * SENSE_RANGE
                || (far < SENSE_FAR * SENSE_FAR && (0..3).map(|k| d[k] * faces[k]).sum::<f32>() > SENSE_CONE * far.sqrt())
        };
        // Every room is sensed in unless the mission flags it: a character no room can be
        // found for is sensed
        sources.iter().any(|s| finds(s, at))
            && self.level.rooms().locate([at[0], at[1] + 50.0, at[2]], None).is_none_or(|r| !self.gadgets.quiet_rooms.contains(&(r as u32)))
    }

    /// Puts a remote heartbeat sensor down at the player's feet (for the lab command: the item's
    /// own way of being put down is not built)
    pub fn put_puck(&mut self, slot: usize) {
        if let Some(p) = self.players.get(slot).filter(|_| !self.in_a_fall(slot)) {
            self.gadgets.pucks.push(crate::gadget::Puck::sensor(p.player.pos, slot));
        }
    }

    /// Hides the room the player stands in from the heartbeat sensors, as a mission's room flags do
    pub fn quiet_room_here(&mut self, slot: usize) {
        let Some(p) = self.players.get(slot) else { return };
        let at = p.player.pos;
        if let Some(r) = self.level.rooms().locate([at[0], at[1] + 50.0, at[2]], None) {
            if !self.gadgets.quiet_rooms.contains(&(r as u32)) {
                self.gadgets.quiet_rooms.push(r as u32);
            }
        }
    }

    /// Advances every player's smooth zoom angle transition by `dt` seconds
    pub(super) fn tick_zooms(&mut self, dt: f32) {
        if !self.weapon_zooms {
            return;
        }
        for l in &mut self.gadgets.loadouts {
            l.step_zoom(dt);
        }
    }

    /// The zoom steps of the gun in the player's hands: every factor from the weapon file, or none
    /// for a grenade or a gun with no factors
    pub fn scope_of(&self, slot: usize) -> Vec<f32> {
        self.players.get(slot).filter(|p| !p.equipped_grenade).and_then(|p| p.arms.weapon()).map(|w| w.scope_zooms()).unwrap_or_default()
    }

    /// The gun in `slot`'s hands and the step its scope is at or moving to (0 for none); none with an item in hand or a gun
    /// with no steps
    pub fn scope_step(&self, slot: usize) -> Option<(&str, usize)> {
        let gun = self.players.get(slot).filter(|p| !p.equipped_grenade).and_then(|p| p.arms.weapon()).filter(|w| !w.zooms.is_empty())?;
        match self.gadgets.loadouts.get(slot) {
            Some(l) => l.in_hand().is_none().then_some((gun.id.as_str(), l.zoom)),
            None => Some((gun.id.as_str(), 0)),
        }
    }

    /// The zoom button: steps up and back down the scope's or binoculars' zooms (reversing if
    /// pressed while closing in), or uses the legacy wrap-around rule before version 73
    pub fn cycle_zoom(&mut self, slot: usize) {
        let scope = self.scope_of(slot);
        let timed = self.weapon_zooms;
        let l = self.gadgets.loadout(slot);
        if timed {
            l.cycle_zoom(&scope);
        } else {
            l.cycle_zoom_legacy(&scope);
        }
    }

    /// One step up the zoom list of the gun in `slot`'s hands or his binoculars, stopping at the last
    /// (from version 75)
    pub fn zoom_in(&mut self, slot: usize) {
        if !self.zoom_steps || !self.weapon_zooms {
            return;
        }
        let scope = self.scope_of(slot);
        self.gadgets.loadout(slot).zoom_in(&scope);
    }

    /// One step down the zoom list, stopping at the first (from version 75)
    pub fn zoom_out(&mut self, slot: usize) {
        if !self.zoom_steps || !self.weapon_zooms {
            return;
        }
        let scope = self.scope_of(slot);
        self.gadgets.loadout(slot).zoom_out(&scope);
    }

    /// The scope presses of `Input::zoom` (`ZOOM_*` bits) for `slot`'s man, in one order: the button's step, a step in, a step out,
    /// the first step of a held aim, the button let go
    pub fn apply_zoom_bits(&mut self, slot: usize, bits: u8) {
        if self.door_busy(slot) {
            return;
        }
        if bits & super::ZOOM_STEP != 0 {
            self.cycle_zoom(slot);
        }
        if bits & super::ZOOM_IN != 0 {
            self.zoom_in(slot);
        }
        if bits & super::ZOOM_OUT != 0 {
            self.zoom_out(slot);
        }
        if bits & super::ZOOM_FIRST != 0 {
            self.zoom_first(slot);
        }
        if bits & super::ZOOM_RELEASE != 0 {
            self.release_zoom(slot);
        }
    }

    /// A held aim's scope: the first step of the list (the binoculars' first factor), whatever step it was at and whichever way
    /// the cycle was going
    pub fn zoom_first(&mut self, slot: usize) {
        if !self.weapon_zooms {
            return;
        }
        let scope = self.scope_of(slot);
        self.gadgets.loadout(slot).zoom_first(&scope);
    }

    /// The zoom button let go, with hold-to-zoom on: the scope drops back to none
    pub fn release_zoom(&mut self, slot: usize) {
        if self.weapon_zooms {
            self.gadgets.loadout(slot).release_zoom();
        } else if self.gadgets.loadout_of(slot).is_some_and(|l| l.kind() != Some(ItemKind::Binoculars)) {
            self.gadgets.loadout(slot).reset_zoom();
        }
    }

    /// Immediately resets zoom to normal view (index 0, direction up) on item change or takeover
    pub fn reset_zoom(&mut self, slot: usize) {
        if let Some(l) = self.gadgets.loadouts.get_mut(slot) {
            l.reset_zoom();
        }
    }

    /// Moves every optic `dt` seconds on, as a tick does: a joined client's game has no tick of its own for it
    pub fn step_optics(&mut self, dt: f32) {
        self.tick_zooms(dt);
    }

    /// How many seconds `slot`'s optic still has to move (0 when it is still)
    pub fn optic_seconds(&self, slot: usize) -> f32 {
        if !self.weapon_zooms {
            return 0.0;
        }
        self.gadgets.loadout_of(slot).map_or(0.0, |l| l.zoom_seconds_left())
    }

    /// Whether `slot`'s zoom view is still moving between angles
    pub fn zoom_moving(&self, slot: usize) -> bool {
        self.weapon_zooms && self.gadgets.loadout_of(slot).is_some_and(|l| l.zoom_moving())
    }

    /// Target magnification for `slot`'s current zoom step (1.0 when unzoomed)
    pub fn target_magnification(&self, slot: usize) -> f32 {
        let scope = self.scope_of(slot);
        self.gadgets.loadout_of(slot).map_or(1.0, |l| l.target_magnification(&scope))
    }

    /// How much the player's view is magnified now (1 for none; lerped while moving from version 73)
    pub fn magnification(&self, slot: usize) -> f32 {
        let scope = self.scope_of(slot);
        let Some(l) = self.gadgets.loadout_of(slot) else { return 1.0 };
        if self.weapon_zooms {
            l.magnification(&scope)
        } else {
            l.target_magnification(&scope)
        }
    }

    /// Whether `slot` holds his gun shouldered at his eye because his requested zoom is above 1.0
    pub fn zoom_shouldered(&self, slot: usize) -> bool {
        self.weapon_zooms
            && self.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none() && !p.equipped_grenade)
            && !self.gadgets.in_hand(slot)
            && self.target_magnification(slot) > 1.0
    }

    /// Steps an AI operative's zoom toward his target factor for `raised` (last factor <= 10.0 when
    /// raised, else 1.0), not while changing items or while the view is moving
    pub fn step_ai_zoom(&mut self, slot: usize, raised: bool) {
        if !self.weapon_zooms || self.zoom_moving(slot) {
            return;
        }
        let Some(p) = self.players.get(slot) else { return };
        if !p.active || p.respawn_at.is_some() || p.equipped_grenade || p.throw.is_some() || self.gadgets.in_hand(slot) {
            return;
        }
        let scope = self.scope_of(slot);
        let want = gadget::ai_want_zoom(&scope, raised);
        let cur = self.target_magnification(slot);
        if (cur - want).abs() > 1e-4 {
            self.cycle_zoom(slot);
        }
    }

    /// What the overlay draws for the player
    pub fn gadget_view(&self, slot: usize) -> gadget::GadgetView {
        let Some(l) = self.gadgets.loadout_of(slot) else { return gadget::GadgetView { magnification: 1.0, ..Default::default() } };
        let kind = l.kind();
        gadget::GadgetView {
            night: l.night,
            night_fade: 0.0,
            magnification: self.magnification(slot),
            binoculars: kind == Some(ItemKind::Binoculars),
            sensor: (kind == Some(ItemKind::HeartbeatSensor)).then(|| self.heartbeats(slot)),
            reticle: l.in_hand().map(|i| i.def.reticle.clone()),
            range: if kind == Some(ItemKind::Binoculars) {
                self.range_ahead(slot)
            } else {
                None
            },
        }
    }

    /// How far what `slot` looks at is: a wall, a door or an object of the level, or a person
    fn range_ahead(&self, slot: usize) -> Option<f32> {
        let (eye, way) = (self.eye(slot), self.gaze(slot));
        let wall = self.world.raycast_hit(eye, way, crate::reticle::RANGE_FINDER_LIMIT).map(|h| h.dist);
        let players = (0..self.players.len())
            .filter(|&i| i != slot && self.players[i].active && self.players[i].respawn_at.is_none())
            .filter_map(|i| self.body_hit(i, 0.0, eye, way).map(|h| h.0));
        let npcs = self.characters.iter().flat_map(|c| self.npcs.iter().filter_map(move |n| c.raycast(n, self.time, self.fall_clock(), eye, way).map(|h| h.distance)));
        wall.into_iter().chain(players).chain(npcs).min_by(f32::total_cmp)
    }

    /// What the fire button would start now with the item in hand: the target and the seconds
    fn gadget_target(&self, slot: usize, kind: ItemKind) -> Option<(Target, f32)> {
        let p = &self.players[slot];
        match kind {
            ItemKind::DemolitionsKit | ItemKind::ElectronicsKit => {
                let near = |o: &gadget::MissionObject| {
                    let (dx, dz) = (o.pos[0] - p.player.pos[0], o.pos[2] - p.player.pos[2]);
                    (dx * dx + dz * dz).sqrt() <= gadget::OBJECT_REACH && (o.pos[1] - p.player.pos[1]).abs() <= 250.0
                };
                self.gadgets.objects.iter().enumerate()
                    .filter(|(_, o)| !o.done && !o.wear.gone && o.needs() == Some(kind) && near(o))
                    .min_by(|a, b| dist3(a.1.pos, p.player.pos).total_cmp(&dist3(b.1.pos, p.player.pos)))
                    .map(|(i, o)| (Target::Object(i), o.seconds()))
            }
            ItemKind::LockpickKit => {
                let i = self.door_ahead(slot).filter(|i| self.gadgets.locked.contains(i))?;
                Some((Target::Lock(i), gadget::PICK_SECONDS))
            }
            ItemKind::Charge(charge) => {
                let eye = self.eye(slot);
                let look = self.gaze(slot);
                let def = &self.gadgets.loadout_of(slot)?.in_hand()?.def;
                let (record, model) = (def.explosion.clone().unwrap_or_else(|| "Grenade".to_string()), def.model.clone());
                let facing = unit3([look[0], 0.0, look[2]]);
                let (pos, normal, door) = if charge == ChargeKind::Breaching {
                    let i = self.door_ahead(slot).filter(|i| !self.gadgets.blown.contains(i))?;
                    // On the leaf, on the side the player is on
                    let c = self.doors[i].center(self.door_states[i].open);
                    let back = unit3([eye[0] - c[0], 0.0, eye[2] - c[2]]);
                    // Ours (how the original seats it is not known): its face is the leaf's, turned
                    // to the player's side
                    let mut n = self.doors[i].normal();
                    // A door that takes damage may stand open: its leaf's face is where the leaf is
                    if self.door_destroyed {
                        let (leaf, open) = (&self.doors[i], self.door_states[i].open);
                        let (o, tip) = (leaf.carry(c, open), leaf.carry([c[0] + n[0], c[1] + n[1], c[2] + n[2]], open));
                        n = unit3([tip[0] - o[0], tip[1] - o[1], tip[2] - o[2]]);
                    }
                    let n = if n[0] * back[0] + n[2] * back[2] < 0.0 { [-n[0], -n[1], -n[2]] } else { n };
                    // Out from the leaf's middle along its face, so a steep approach does not leave it in the leaf;
                    // past half the leaf's thickness with doors that take damage
                    let out = match self.door_breaking.get(i).filter(|_| self.door_destroyed) {
                        Some(b) => b.half_thin + super::door_break::CHARGE_OFF_LEAF,
                        None => OFF_SURFACE * 2.0,
                    };
                    ([c[0] + n[0] * out, c[1] + n[1] * out, c[2] + n[2] * out], n, Some(i))
                } else {
                    let hit = self.world.raycast_hit(eye, look, gadget::PLACE_REACH)?;
                    // A mine lies on the floor
                    if charge == ChargeKind::Proximity && hit.normal[1] < 0.7 {
                        return None;
                    }
                    ([eye[0] + look[0] * hit.dist + hit.normal[0] * OFF_SURFACE, eye[1] + look[1] * hit.dist + hit.normal[1] * OFF_SURFACE, eye[2] + look[2] * hit.dist + hit.normal[2] * OFF_SURFACE], hit.normal, None)
                };
                Some((Target::Place { kind: charge, pos, facing, normal, door, record, model }, gadget::PLACE_SECONDS))
            }
            _ => None,
        }
    }

    /// One more tick of the job fire is held on. Done or lost, the next one takes a new press (`charge_rules`)
    fn held_job(&mut self, slot: usize, moving: bool, dt: f32, ev: &mut Vec<Event>) {
        let at_work = self.gadgets.hold_of(slot).is_some();
        let goes_on = self.advance_use_hold(slot, true, moving, dt, ev);
        if self.charge_rules && at_work && !goes_on {
            self.gadgets.trigger(slot).used = true;
        }
    }

    /// One tick of the player's gadget: with the fire button held, a kit works on the object by
    /// them, a lockpick on the door ahead, a charge goes down where it is aimed; let go and the
    /// work is lost. Charges and mines put down are looked after too.
    pub fn gadget_tick(&mut self, slot: usize, fire: bool, dt: f32, ev: &mut Vec<Event>) {
        if !self.charge_rules {
            self.placed_update(ev);
        }
        let alive = self.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none());
        let kind = self.gadgets.loadout_of(slot).and_then(|l| l.kind());
        // A stunned man works no device: it is as if the button were let go
        // Nor does one in a fall or landing from it: the button held here has not been through the tick's input
        let fire = fire && !self.held_by_stun(Actor::Player(slot)) && !self.in_a_fall(slot);
        // A button held for the gun is still held
        if !fire && !self.players.get(slot).is_some_and(|p| p.gun_trigger) {
            self.release_fire(slot);
        }
        if self.locked_doors || self.mission_objects {
            if self.players.get(slot).is_some_and(|p| p.use_holding) {
                return;
            }
            if self.locked_doors && kind == Some(ItemKind::LockpickKit) {
                if alive && fire {
                    if !self.is_picking(slot) && !self.gadgets.trigger(slot).used {
                        let ahead = if self.charge_rules { self.door_to_use(slot, self.eye(slot), self.gaze(slot)) } else { self.door_ahead(slot) };
                        if let Some(i) = ahead.filter(|i| self.gadgets.locked.contains(i) && !self.gadgets.blown.contains(i)) {
                            self.start_lockpick_by(slot, i, false, ev);
                        }
                    }
                    let moving = self.players.get(slot).is_some_and(|p| p.moved_speed > 0.0);
                    self.held_job(slot, moving, dt, ev);
                } else if self.is_picking(slot) {
                    self.gadgets.set_hold(slot, None);
                }
                return;
            }
            if self.mission_objects && matches!(kind, Some(ItemKind::DemolitionsKit | ItemKind::ElectronicsKit)) {
                if alive && fire {
                    let cur_obj = matches!(self.gadgets.hold_of(slot), Some(Hold { target: Target::Object(_), .. }));
                    if !cur_obj && !self.gadgets.trigger(slot).used {
                        let eye = self.eye(slot);
                        let look = self.gaze(slot);
                        if let Some((oi, _)) = self.object_to_use(slot, eye, look) {
                            if self.gadgets.objects[oi].matching_kit() == kind {
                                self.start_object_work(slot, oi, false, ev);
                            }
                        }
                    }
                    let moving = self.players.get(slot).is_some_and(|p| p.moved_speed > 0.0);
                    self.held_job(slot, moving, dt, ev);
                } else if matches!(self.gadgets.hold_of(slot), Some(Hold { target: Target::Object(_), .. })) {
                    self.gadgets.set_hold(slot, None);
                }
                return;
            }
        }
        if let Some(ItemKind::Charge(charge)) = kind.filter(|_| self.charge_rules) {
            if alive && fire {
                self.charge_tick(slot, charge, dt, ev);
            }
            return;
        }
        if let Some(drop) = self.gadgets.loadout_of(slot).and_then(|l| l.in_hand()).and_then(|i| i.def.drop_kind()).filter(|_| self.charge_rules) {
            if alive && fire {
                self.drop_tick(slot, drop, dt, ev);
            }
            return;
        }
        let aimed = if alive && fire { kind.and_then(|k| self.gadget_target(slot, k)) } else { None };
        let before = self.gadgets.hold_of(slot).cloned();
        let mut hold = match (aimed, before) {
            (None, _) => None,
            // On a door that moves meanwhile the charge goes where it is aimed now
            (Some((t @ Target::Place { door: Some(_), .. }, _)), Some(h)) if self.door_destroyed && h.target.same(&t) => Some(Hold { target: t, ..h }),
            (Some((t, _)), Some(h)) if h.target.same(&t) => Some(h),
            (Some((t, seconds)), _) => Some(Hold { target: t, elapsed: 0.0, duration: seconds }),
        };
        if let Some(h) = hold.as_mut() {
            if h.advance(dt) {
                let done = hold.take().unwrap();
                self.finish(slot, done.target, ev);
            }
        }
        self.gadgets.set_hold(slot, hold);
    }

    /// The action a timed hold is, for the action bar
    fn hold_action(&self, target: &Target) -> ActionId {
        match target {
            Target::Object(i) => ActionId::of_object(&self.gadgets.objects[*i].action),
            Target::Lock(_) => ActionId::Lock,
            Target::Place { kind: ChargeKind::C4, .. } => ActionId::C4,
            Target::Place { .. } => ActionId::Charge,
            Target::Drop { kind: DropKind::Sensor, .. } => ActionId::Sensor,
            Target::Drop { kind: DropKind::Jammer, .. } => ActionId::Jammer,
            Target::Drop { kind: DropKind::Decoy, .. } => ActionId::Decoy,
        }
    }

    /// The player's own timed action for the action bar, the first of: a grenade wound up (its
    /// fill is the throw's power), a gadget's hold (lock, charge, an objective object), a door
    /// under `operating_door`, a reload, a climb over a ledge. None for a player who is out.
    /// Ladders are not timed per player in this sim, so they show no bar.
    pub fn action_bar(&self, slot: usize) -> Option<ActionBar> {
        let p = self.players.get(slot).filter(|p| p.active && p.respawn_at.is_none())?;
        if let Some(from) = p.charge_from.filter(|_| p.equipped_grenade) {
            return Some(ActionBar { id: ActionId::of_grenade(&p.gear.def().name), fill: ((self.time - from) / crate::grenade::CHARGE_SECONDS).clamp(0.0, 1.0) });
        }
        if let Some(h) = self.gadgets.hold_of(slot).filter(|h| h.elapsed >= 0.0 && self.hold_in_hand(slot, h)) {
            return Some(ActionBar { id: self.hold_action(&h.target), fill: h.progress() });
        }
        if let Some(u) = self.door_use(crate::sim::doornote::DoorBy::Slot(slot)) {
            return Some(ActionBar { id: ActionId::Door, fill: ((self.time - u.began) / u.seconds).clamp(0.0, 1.0) });
        }
        if let Some(until) = p.reload_until {
            return Some(ActionBar { id: ActionId::Reload, fill: (1.0 - (until - self.time) / p.reload_for).clamp(0.0, 1.0) });
        }
        if let Some(c) = p.climbing {
            let fill = match c.ledge {
                Some(l) => l.done / l.length(),
                None => (self.time - c.start) / CLIMB_SECONDS,
            };
            return Some(ActionBar { id: ActionId::Climb, fill: fill.clamp(0.0, 1.0) });
        }
        None
    }

    /// Which kind of action `action_bar` shows, for the dump
    pub fn action_source(&self, slot: usize) -> &'static str {
        let Some(p) = self.players.get(slot) else { return "none" };
        if p.charge_from.is_some() && p.equipped_grenade {
            "grenade"
        } else if self.gadgets.hold_of(slot).is_some() {
            "hold"
        } else if self.door_busy(slot) {
            "door"
        } else if p.reload_until.is_some() {
            "reload"
        } else if p.climbing.is_some() {
            "climb"
        } else {
            "none"
        }
    }

    /// The bar of an action that ran to its end less than `ACT_HOLD` seconds ago, full: the
    /// modern bar keeps it up for a moment
    pub fn action_bar_done(&self, slot: usize) -> Option<ActionBar> {
        let (by, id, at) = self.gadgets.bar_done?;
        (by == slot && self.time >= at && self.time - at < crate::action_bar::ACT_HOLD).then_some(ActionBar { id, fill: 1.0 })
    }

    /// A mission object has been worked, by an operative or by a terrorist: it is done, the mission's
    /// objectives hear of it by its name (as its VicCond names it), and what it works on comes
    /// about with it: a detonator's bomb goes off, a switch's mines are off. A linked mission object
    /// is done too, and the objectives hear of each linked name.
    pub fn object_worked(&mut self, name: &str, ev: &mut Vec<Event>) {
        let now = self.time;
        // A destroyed object is not found by its name
        if self.gadgets.all_gone(name) {
            return;
        }
        let mut linked: Vec<String> = Vec::new();
        for o in self.gadgets.objects.iter_mut().filter(|o| o.name.eq_ignore_ascii_case(name)) {
            o.done = true;
            linked.extend(o.linked.iter().cloned());
        }
        self.objective_event(name);
        for other in linked {
            if self.gadgets.all_gone(&other) {
                continue;
            }
            for o in self.gadgets.objects.iter_mut().filter(|o| o.name.eq_ignore_ascii_case(&other)) {
                o.done = true;
            }
            ev.push(Event::Log(format!("t={now:.2} {name} acts on {other}")));
            self.objective_event(&other);
        }
    }

    /// The objects the terrorists have worked since the last look. With `Sim::object_links` an object of the mission's is
    /// finished as an operative's work finishes it, if it can still be worked; else it is worked by its name
    pub fn report_worked_objects(&mut self, ev: &mut Vec<Event>) {
        while self.tally.reported < self.tally.objects.len() {
            let (name, man) = (self.tally.objects[self.tally.reported].0.clone(), self.tally.objects[self.tally.reported].1);
            self.tally.reported += 1;
            let named = |o: &gadget::MissionObject| o.name.eq_ignore_ascii_case(&name);
            if self.object_links && self.gadgets.objects.iter().any(named) {
                if let Some(oi) = self.gadgets.objects.iter().position(|o| named(o) && o.workable()) {
                    self.finish_object_work(Some(SoundBy::Npc(man)), oi, ev);
                }
            } else {
                self.object_worked(&name, ev);
            }
        }
    }

    /// One of what man `slot` holds is gone. Out of them, the gun comes back
    fn use_one_up(&mut self, slot: usize) {
        self.gadgets.loadout(slot).spend();
        if self.gadgets.loadout_of(slot).and_then(|l| l.in_hand()).is_some_and(|i| i.left == 0) {
            self.gadgets.loadout(slot).put_away();
        }
    }

    /// The work is done
    pub(super) fn finish(&mut self, slot: usize, target: Target, ev: &mut Vec<Event>) {
        let now = self.time;
        self.gadgets.bar_done = Some((slot, self.hold_action(&target), now));
        match target {
            Target::Object(i) => {
                let o = &self.gadgets.objects[i];
                let (object, action, text) = (o.name.clone(), o.action.clone(), o.done_text());
                ev.push(Event::Log(format!("t={now:.2} {action}: {object} done by player {slot}")));
                self.object_worked(&object, ev);
                self.gadgets.events.push(GadgetEvent::ObjectDone { object, action, by: slot });
                self.announce(slot, text, 2.0);
            }
            Target::Lock(door) => {
                self.gadgets.locked.retain(|d| *d != door);
                self.door_notes.push(self.time, door, &self.door_states[door], crate::sim::doornote::DoorBy::Slot(slot), "unlock");
                if self.door_sounds {
                    self.play_door_sound(door, crate::door::UNLOCK_SOUND.to_string(), SoundBy::Player(slot), ev);
                }
                ev.push(Event::Log(format!("t={now:.2} door {} unlocked by player {slot}", self.doors[door].name)));
                self.gadgets.events.push(GadgetEvent::DoorUnlocked { door, by: slot });
                self.announce(slot, "LOCK PICKED", UNLOCK_NOTICE);
            }
            Target::Drop { kind, pos, normal, model } => {
                self.use_one_up(slot);
                let way = if self.objects_fall { gadget::device_way(self.gaze(slot), normal) } else { normal };
                self.gadgets.pucks.push(gadget::Puck { kind, pos, normal, way, made: now, by: slot, model, points: gadget::DEVICE_POINTS, fall: None });
                ev.push(Event::Log(format!("t={now:.2} remote {kind:?} put down at ({:.0}, {:.0}, {:.0}) by player {slot}", pos[0], pos[1], pos[2])));
            }
            Target::Place { kind, pos, facing, normal, door, record, model } => {
                let id = if self.charge_rules {
                    self.gadgets.devices += 1;
                    self.gadgets.devices
                } else {
                    0
                };
                // By the original's rules the count drops when the device goes off, a mine's when it is set
                if self.charge_rules && kind != ChargeKind::Proximity {
                    let l = self.gadgets.loadout(slot);
                    if let Some(item) = l.selected.and_then(|s| l.items.get_mut(s)) {
                        item.out = Some(id);
                    }
                } else {
                    self.use_one_up(slot);
                }
                if self.charge_rules && kind == ChargeKind::Proximity {
                    ev.push(Event::Sound { name: crate::sound::MINE_SOUND.to_string(), at: Some(pos), gain: 1.0, by: Some(SoundBy::Player(slot)) });
                }
                // A door that takes damage carries what is on it (older recordings left it where it was put); by the
                // original's rules it always does
                let leaf = door.filter(|_| self.door_destroyed || self.charge_rules).map(|i| {
                    let (leaf, open) = (&self.doors[i], self.door_states[i].open);
                    (leaf.unplace(pos, open), leaf.unplace([pos[0] + normal[0], pos[1] + normal[1], pos[2] + normal[2]], open))
                });
                self.gadgets.placed.push(Placed { kind, pos, facing, normal, door, by: slot, record, model, leaf, id, set_at: now });
                self.tally_count(slot, |m| &mut m.charges);
                ev.push(Event::Log(format!("t={now:.2} {kind:?} placed at ({:.0}, {:.0}, {:.0}) by player {slot}", pos[0], pos[1], pos[2])));
                self.gadgets.events.push(GadgetEvent::Placed { kind, pos, by: slot });
                self.announce(slot, "CHARGE PLACED", 1.5);
            }
        }
    }

    /// The charges on the doors go where their leaves are now. One on a leaf that is gone stays where the leaf was.
    pub(super) fn charges_follow_leaves(&mut self) {
        for c in &mut self.gadgets.placed {
            let (Some(i), Some((at, tip))) = (c.door, c.leaf) else { continue };
            let Some(s) = self.door_states.get(i).filter(|s| !s.gone) else { continue };
            c.pos = self.doors[i].place(at, s.open);
            let tip = self.doors[i].place(tip, s.open);
            c.normal = unit3([tip[0] - c.pos[0], tip[1] - c.pos[1], tip[2] - c.pos[2]]);
        }
    }

    /// The mines, once a tick (`charge_rules`). One at a time: the next one goes on the next tick, if its man still stands
    pub(super) fn mines_tick(&mut self, ev: &mut Vec<Event>) {
        if !self.charge_rules {
            return;
        }
        if let Some(i) = (0..self.gadgets.placed.len()).find(|&i| self.mine_tripped(&self.gadgets.placed[i])) {
            self.set_off(i, ev);
        }
    }

    /// Mines and claymores go off at those who come in reach, by the older rules
    fn placed_update(&mut self, ev: &mut Vec<Event>) {
        if self.gadgets.placed.is_empty() {
            return;
        }
        // Every one that is tripped goes off, though the first kills the man who tripped them all. A blast may take
        // other charges with it, so each is found again as itself, not by its place in the list
        let tripped: Vec<_> = self.gadgets.placed.iter().filter(|c| c.door.is_none())
            .filter(|c| self.npcs.iter().any(|n| n.in_play() && !n.health.is_dead() && c.trips([n.pos[0], n.floor, n.pos[2]])))
            .map(super::device_break::Found::charge).collect();
        for found in tripped.into_iter().rev() {
            if let Some(i) = self.gadgets.placed.iter().position(|c| c.door.is_none() && super::device_break::Found::charge(c) == found) {
                self.set_off(i, ev);
            }
        }
    }

    /// The remote's button: every charge `slot` has put down goes off
    pub fn detonate(&mut self, slot: usize, ev: &mut Vec<Event>) -> usize {
        if self.in_a_fall(slot) {
            return 0;
        }
        // By the original's rules there is no remote: it is a press of fire with the charge in hand
        if self.charge_rules {
            return usize::from(self.charge_fire(slot, ev));
        }
        let mine = self.gadgets.placed.iter().filter(|c| c.by == slot).count();
        // Looked for again each time: a charge may set off others
        while let Some(i) = self.gadgets.placed.iter().rposition(|c| c.by == slot) {
            self.set_off(i, ev);
        }
        if mine == 0 {
            self.announce(slot, "NOTHING TO DETONATE", 1.0);
        }
        mine
    }

    /// A placed charge goes off: its explosion class from `ecm.txt` at its place, and a breaching
    /// charge on a door blows the door open
    pub(super) fn set_off(&mut self, index: usize, ev: &mut Vec<Event>) {
        let c = self.gadgets.placed.remove(index);
        self.gadgets.loadout(c.by).device_gone(c.id);
        let by = Occupant { slot: c.by, joined: self.players.get(c.by).map_or(0, |p| p.joined) };
        let side = self.players.get(c.by).and_then(|p| p.side);
        let (from, axis) = self.charge_blast(&c);
        // A door that takes damage is the blast's to judge
        let rule = self.door_destroyed && self.ecm.explosion(&c.record).is_some();
        let shut = c.door.filter(|&i| rule && !self.door_gone(i) && !self.door_states[i].opening);
        if let Some(i) = c.door.filter(|_| !rule) {
            let was = self.gadgets.blown.contains(&i);
            self.blow_door(i);
            if !was && self.gadgets.blown.contains(&i) {
                self.tally_count(c.by, |m| &mut m.doors);
            }
            // The door flies open with its own opening sound
            if self.door_sounds && let Some(name) = self.door_start_sound(i, true) {
                self.play_door_sound(i, name, SoundBy::Player(c.by), ev);
            }
        }
        // Its own door is blown away: it keeps no one from the blast. Another charge may go off with this one.
        let before = std::mem::replace(&mut self.charge_door, c.door);
        self.blast(from, by, side, &c.record, Some(axis), None, ev);
        self.charge_door = before;
        if shut.is_some_and(|i| self.door_gone(i) || self.door_states[i].opening) {
            self.tally_count(c.by, |m| &mut m.doors);
        }
        self.gadgets.events.push(GadgetEvent::Detonated { kind: c.kind, pos: c.pos, door: c.door });
    }

    /// A door is blown open and stays open (a jammed door takes no damage and stays shut)
    pub(super) fn blow_door(&mut self, i: usize) {
        if self.locked_doors && self.gadgets.jammed.contains(&i) {
            return;
        }
        self.door_notes.push(self.time, i, &self.door_states[i], crate::sim::doornote::DoorBy::Blast(None), "open");
        let s = &mut self.door_states[i];
        s.open = 1.0;
        s.head(true);
        self.world.set_door_open(i, 1.0);
        self.gadgets.locked.retain(|d| *d != i);
        if !self.gadgets.blown.contains(&i) {
            self.gadgets.blown.push(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::sim::doornote::DoorBy;
    use super::*;
    use crate::collision::Params;
    use crate::door::Motion;
    use crate::equipment::parse_item;
    use crate::gadget::{MissionObject, parse_objects};
    use crate::sim::characters::Characters;

    const HB: &str = "ST_EQP_HBSENSOR\n\"HeartbeatSensor\"\nSpecial\n20\n\"a.rsb\"\n\"b.rsb\"\n\"original cross\"\n";
    const DEMO: &str = "ST_EQP_DEMOLITIONS_KIT\n\"Demolitions Kit\"\nSpecial\n30\n\"a.rsb\"\n\"b.rsb\"\n\"none\"\n";
    const ELEC: &str = "ST_EQP_ELECTRONICS_KIT\n\"Electronics Kit\"\nSpecial\n30\n\"a.rsb\"\n\"b.rsb\"\n\"none\"\n";
    const LOCK: &str = "ST_EQP_LOCKPICK_KIT\n\"LockPick Kit\"\nSpecial\n20\n\"a.rsb\"\n\"b.rsb\"\n\"none\"\n";
    const BREACH: &str = "ST_EQP_BREACHING_CHARGE\n\"BreachingCharge\"\n\"Remote Charge\"\n30\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"breach_charge.qob\"\n\"Breaching Charge\"";
    const CLAYMORE: &str = "ST_EQP_CLAYMORE\n\"Claymore Mine\"\n\"Remote Charge\"\n20\n\"a.bmp\"\n\"b.bmp\"\n\"c.rsb\"\n\"grenade\"\n\"claymore.qob\"\n\"claymore\"";
    const C4: &str = "ST_EQP_C4\n\"C4\"\n\"Remote Charge\"\n10\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"c4.rob\"\n\"C4\"";

    fn item(text: &str, n: u32) -> (Rc<ItemDef>, u32) {
        (Rc::new(parse_item(text).unwrap()), n)
    }

    /// The demo room with the player at the origin facing +z in map space (yaw 0), and a door
    /// 100 ahead of them
    fn room(items: &[(Rc<ItemDef>, u32)]) -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim.give_items(0, items);
        sim.god = true;
        let door = Door {
            name: "d".into(), model: "d".into(), model_index: 0,
            origin: [0.0, 0.0, -250.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
            seconds: 0.5, open_sound: "none".into(), close_sound: "none".into(), portal: None, rooms: vec![], center_local: [0.0, 100.0, 0.0], thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        };
        sim.doors.push(door);
        sim.door_states.push(DoorState::default());
        sim
    }

    /// Runs `seconds` with the fire button held or not, as the client does: the gadget's tick,
    /// then the sim's
    fn run(sim: &mut Sim, fire: bool, seconds: f32) -> Vec<Event> {
        let mut ev = Vec::new();
        for _ in 0..(seconds / TICK).round() as usize {
            sim.gadget_tick(0, fire, TICK, &mut ev);
            ev.extend(sim.tick(&[Input::default()], TICK));
        }
        ev
    }

    /// How far a placed charge is from where it is on the leaf at `closed`'s place, as the door stands now, and how far
    /// its face is turned from the leaf's
    fn off_its_leaf(sim: &Sim, was: &Placed) -> (f32, f32) {
        let (door, open, now) = (&sim.doors[0], sim.door_states[0].open, &sim.gadgets.placed[0]);
        let on = door.carry(was.pos, open);
        let tip = door.carry([0, 1, 2].map(|k| was.pos[k] + was.normal[k]), open);
        (dist3(on, now.pos), dist3([0, 1, 2].map(|k| tip[k] - on[k]), now.normal))
    }

    /// A charge on a door is the leaf's: it goes where the leaf goes, whoever put it there
    #[test]
    fn a_charge_goes_with_the_leaf_it_is_on() {
        for (rule, ai) in [(true, false), (true, true), (false, false)] {
            let mut sim = room(&[item(BREACH, 1)]);
            sim.door_destroyed = rule;
            sim.door_breaking = vec![crate::door::Breaking::default()];
            sim.players[0].ai_played = ai;
            sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Breaching));
            run(&mut sim, true, gadget::PLACE_SECONDS + 0.1);
            let was = sim.gadgets.placed[0].clone();
            assert_eq!(was.door, Some(0));
            sim.door_states[0].head(true);
            for seconds in [0.25, 1.0] {
                run(&mut sim, false, seconds);
                let (off, turned) = off_its_leaf(&sim, &was);
                if rule {
                    assert!(off < 0.1 && turned < 0.01, "ai {ai}, {} open: {off} off, turned {turned}", sim.door_states[0].open);
                } else {
                    assert_eq!(sim.gadgets.placed[0], was, "an older recording's stays");
                }
            }
            // Its blast is where it is now, and faces the leaf as it stands
            let (from, axis) = sim.charge_blast(&sim.gadgets.placed[0]);
            if rule {
                assert!(dist3(from, was.pos) > 4.0 && (0..3).map(|k| axis[k] * was.normal[k]).sum::<f32>().abs() < 0.01, "{from:?} {axis:?}");
            }
        }
    }

    #[test]
    fn a_charge_put_on_a_moving_leaf_is_seated_where_the_leaf_is_when_the_work_is_done() {
        let mut sim = room(&[item(BREACH, 1)]);
        sim.door_destroyed = true;
        sim.door_breaking = vec![crate::door::Breaking::default()];
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Breaching));
        run(&mut sim, true, gadget::PLACE_SECONDS * 0.5);
        sim.door_states[0] = DoorState { open: 0.2, opening: true, aim: Some(0.2), ..DoorState::default() };
        run(&mut sim, true, gadget::PLACE_SECONDS);
        let (c, open) = (&sim.gadgets.placed[0], sim.door_states[0].open);
        assert!(open > 0.0);
        // Its face is the leaf's as the leaf stands, not the one the work was begun on
        let on_leaf = |at: V3| sim.doors[0].unplace(at, open);
        let (at, tip) = (on_leaf(c.pos), on_leaf([0, 1, 2].map(|k| c.pos[k] + c.normal[k])));
        let (shut, middle) = (sim.doors[0].normal(), on_leaf(sim.doors[0].center(open)));
        let out = |v: V3| (0..3).map(|k| v[k] * shut[k]).sum::<f32>().abs();
        assert!(out([0, 1, 2].map(|k| tip[k] - at[k])) > 0.99, "{:?} facing {:?} on the leaf {open} open", c.pos, c.normal);
        assert!(out([0, 1, 2].map(|k| at[k] - middle[k])) > 1.0, "{:?} is in the leaf", c.pos);
    }

    fn bomb(at: V3) -> MissionObject {
        MissionObject { action: "Disarm Bomb".into(), name: "bomb".into(), model: "b.mso".into(), pos: at, turn: [0.0, 0.0, 0.0, 1.0], linked: vec![], done: false, minimum: None, skill: Some(crate::mission::MsoSkill::Demolitions), active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None }
    }

    /// M51 with its gun to disarm, and the place of the gun; none without the game's files
    fn bt05_gun() -> Option<(Sim, V3)> {
        let map = std::path::Path::new("data/map/bt05/bt05.map");
        let mission = std::path::Path::new("data/mission/BT05_HRCMed.mdf");
        if !map.exists() || !mission.exists() {
            return None;
        }
        let setup = crate::net::proto::Setup { map: map.display().to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        sim.load_ladder_walls();
        sim.gadgets.objects = gadget::read_objects(mission);
        sim.object_shapes = true;
        let at = sim.gadgets.objects.iter().find(|o| o.name == "DisarmGun").unwrap().pos;
        Some((sim, at))
    }

    // The gun's own faces in the level stand before it. The key finds it all the same, from a standing man's eye
    #[test]
    fn on_bt05_the_use_key_finds_the_gun_behind_its_own_faces() {
        let Some((sim, at)) = bt05_gun() else { return };
        let body = sim.gadgets.objects.iter().find(|o| o.name == "DisarmGun").unwrap().body.clone().unwrap();
        assert_eq!(body.shape, gadget::Shape::Cylinder);
        assert!((body.lo[0] + 2.0).abs() < 0.01 && (body.hi[0] - 4.576).abs() < 0.01 && body.lo[1].abs() < 0.01 && (body.hi[1] - 10.0).abs() < 0.01, "{:?} {:?}", body.lo, body.hi);
        let feet = [30559.07, 32950.9, 31423.6];
        let found = |up: f32| {
            let eye = [feet[0], feet[1] + up, feet[2]];
            sim.object_ahead(eye, [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]]).is_some()
        };
        assert!(found(150.0), "standing");
        assert!(!found(110.0), "from lower the faces are in the way");
    }

    // The use key's line starts at the head of a man the game plays, and at the eye of the man the player plays
    #[test]
    fn on_bt05_an_ai_mans_use_line_starts_at_his_head() {
        let Some((mut sim, at)) = bt05_gun() else { return };
        let feet = [30559.07, 32950.9, 31423.6];
        let me = sim.add_player(feet).unwrap();
        sim.players[me].player.pos = feet;
        (sim.mission_objects, sim.charge_rules, sim.original_brain, sim.fight_on_the_move) = (true, true, true, true);
        let eye = [feet[0], feet[1] + 110.0, feet[2]];
        let look = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
        let gun = sim.gadgets.objects.iter().position(|o| o.name == "DisarmGun").unwrap();
        for (ai, elite, rule, finds) in [(false, false, true, false), (true, false, true, true), (true, true, true, false), (true, false, false, false)] {
            (sim.players[me].ai_played, sim.players[me].elite_played, sim.fight_on_the_move) = (ai, elite, rule);
            assert_eq!(sim.use_target(Some(me), eye, look) == Some(UseTarget::Object(gun)), finds, "ai {ai} elite {elite} rule {rule}");
        }
    }

    // Seen over its end the gun counts as nearer than anything, but only from the part of the room it is in
    #[test]
    fn a_face_in_an_earlier_cell_of_the_rooms_grid_hides_an_object() {
        let room = crate::sht::Room { bounds: [0.0, 0.0, 0.0, 400.0, 200.0, 400.0], cells: [2, 1, 2], ..Default::default() };
        let (eye, east) = ([100.0, 100.0, 100.0], [1.0, 0.0, 0.0]);
        assert_eq!(room.cell_from(eye, east, [150.0, 100.0, 100.0]), Some(0.0));
        assert_eq!(room.cell_from(eye, east, [250.0, 100.0, 100.0]), Some(100.0));
        assert_eq!(room.cell_from(eye, east, [250.0, 100.0, 300.0]), None, "the line does not cross that cell");
        assert_eq!(room.cell_from(eye, east, [450.0, 100.0, 100.0]), None, "outside the room");
        assert_eq!(crate::sht::Room::default().cell_from(eye, east, [150.0, 100.0, 100.0]), None, "no grid");
    }

    #[test]
    fn without_bit_20_the_use_key_looks_to_an_objects_origin() {
        let mut sim = room(&[]);
        // A body the line never meets, its origin in the open
        let body = gadget::Body { shape: gadget::Shape::Never, lo: [-10.0, 0.0, -10.0], hi: [10.0, 30.0, 10.0], faces: Vec::new() };
        sim.gadgets.objects = vec![MissionObject { body: Some(body), ..bomb([0.0, 100.0, -300.0]) }];
        let eye = [0.0, 100.0, -370.0];
        assert!(sim.object_ahead(eye, [0.0, 0.0, 1.0]).is_some(), "an older recording takes it");
        sim.object_shapes = true;
        assert!(sim.object_ahead(eye, [0.0, 0.0, 1.0]).is_none(), "by its shape it is not met");
    }

    #[test]
    fn the_use_keys_line_meets_an_object_by_its_shape() {
        let object = |shape, turn| MissionObject { turn, body: Some(gadget::Body { shape, lo: [-10.0, 0.0, -20.0], hi: [10.0, 30.0, 20.0], faces: vec![[[0.0, 0.0, -20.0], [0.0, 30.0, 0.0], [0.0, 0.0, 20.0]]] }), ..bomb([100.0, 0.0, 0.0]) };
        let upright = [0.0, 0.0, 0.0, 1.0];
        let (half, east) = (std::f32::consts::FRAC_1_SQRT_2, [1.0, 0.0, 0.0]);
        let met = |shape, turn, up: f32| object(shape, turn).met_at([0.0, up, 0.0], east);
        let near = |a: Option<gadget::Met>, b: f32| assert!(matches!(a, Some(gadget::Met::At(a)) if (a - b).abs() < 0.01), "{a:?}, not {b}");
        near(met(gadget::Shape::Box, upright, 15.0), 90.0);
        near(met(gadget::Shape::Box, [0.0, half, 0.0, half], 15.0), 80.0);
        assert_eq!(met(gadget::Shape::Box, upright, 40.0), None);
        near(met(gadget::Shape::Faces, upright, 15.0), 100.0);
        near(met(gadget::Shape::Cylinder, upright, 15.0), 100.0);
        assert_eq!(met(gadget::Shape::Never, upright, 15.0), None);
        // Coming down it crosses the top, 2.5 from its middle, before it is nearest to the axis
        let d = [0.6, -0.8, 0.0];
        let end = object(gadget::Shape::Cylinder, upright).met_at([50.0, 100.0, 0.0], d);
        assert!(matches!(end, Some(gadget::Met::End(n, _)) if (n + 2.5).abs() < 0.01), "{end:?}");
        assert_eq!(object(gadget::Shape::Cylinder, upright).met_at([0.0, 80.0, 0.0], d), None, "it comes down before the object");
    }

    #[test]
    fn the_item_key_takes_a_gadget_out_over_a_grenade_and_the_gun_key_puts_it_away() {
        let mut sim = room(&[item(HB, 1), item(DEMO, 1)]);
        sim.players[0].equipped_grenade = true;
        assert!(sim.select_gadget(0));
        assert!(!sim.players[0].equipped_grenade, "a grenade is put away for it");
        assert_eq!(sim.gadgets.loadout_of(0).unwrap().kind(), Some(ItemKind::HeartbeatSensor));
        assert!(sim.select_gadget(0) && sim.gadgets.loadout_of(0).unwrap().kind() == Some(ItemKind::DemolitionsKit));
        assert!(!sim.select_gadget(0), "after the last the gun is back");
        sim.select_gadget(0);
        sim.put_away_gadget(0);
        assert!(!sim.gadgets.in_hand(0));
    }

    #[test]
    fn the_sensor_shows_heartbeats_in_range_only_while_it_is_out() {
        let mut sim = room(&[item(HB, 1)]);
        let mut near = Npc::default();
        near.pos = [0.0, 0.0, -350.0 + 500.0];
        let mut far = Npc::default();
        far.pos = [0.0, 0.0, -350.0 + 2500.0];
        let mut dead = Npc::default();
        dead.pos = [100.0, 0.0, -350.0 + 100.0];
        dead.health.state = crate::combat::NpcState::Dead { motion: "x", start: 0.0 };
        sim.npcs = vec![near, far, dead];
        assert!(sim.heartbeats(0).is_empty(), "not out");
        sim.select_gadget(0);
        let got = sim.heartbeats(0);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!((got[0].ahead - 500.0).abs() < 1.0 && got[0].right.abs() < 1.0 && !got[0].hostile, "{:?}", got[0]);
    }

    /// A living character at `at`, a terrorist or not
    fn person(at: V3, terrorist: bool) -> Npc {
        let mut n = Npc::default();
        n.pos = at;
        n.terrorist = terrorist;
        n
    }

    /// The demo room's one room made wide enough to hold characters a thousand units away
    fn widen(sim: &mut Sim) {
        let mut map = crate::demo::map();
        map.rooms.rooms[0].sherman_levels[0].tm_with_aabb[0].aabb = [-9000.0, 0.0, -9000.0, 9000.0, 300.0, 9000.0];
        sim.level = Rc::new(map);
    }

    #[test]
    fn the_sensor_marks_what_the_original_marks() {
        let mut sim = room(&[item(HB, 1)]);
        widen(&mut sim);
        let me = [0.0, 0.0, -350.0];
        let at = |dz: f32, dx: f32| [me[0] + dx, 0.0, me[2] + dz];
        let dead = {
            let mut n = person(at(100.0, 0.0), true);
            n.health.state = crate::combat::NpcState::Dead { motion: "x", start: 0.0 };
            n
        };
        sim.time = 10.0;
        // 0 and 1 within 1000 (ahead and behind: all round), 2 just past it behind, 3 far behind,
        // 4 a hostage, 5 dead
        sim.npcs = vec![person(at(900.0, 0.0), true), person(at(-900.0, 0.0), true), person(at(-1001.0, 0.0), true), person(at(-2500.0, 0.0), true), person(at(0.0, 600.0), false), dead];
        assert!(sim.sensed(0).is_empty(), "the sensor carried, not in hand");
        sim.select_gadget(0);
        assert_eq!(sim.sensed(0), vec![0, 1, 4]);
        // Moving one in or out of the range changes the next look: no memory
        sim.npcs[2].pos = at(-999.0, 0.0);
        sim.npcs[0].pos = at(-1200.0, 0.0);
        assert_eq!(sim.sensed(0), vec![1, 2, 4]);
        // Our round panel's range is its own
        assert_ne!(SENSE_RANGE, crate::gadget::SENSOR_RANGE);
    }

    #[test]
    fn the_sensor_reaches_farther_the_way_the_man_looks() {
        let mut sim = room(&[item(HB, 1)]);
        widen(&mut sim);
        sim.select_gadget(0);
        let me = sim.players[0].player.pos;
        // `far` units off, `deg` degrees aside of straight ahead
        let off = |far: f32, deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            [me[0] + far * s, 0.0, me[2] + far * c]
        };
        sim.npcs = vec![person(off(2900.0, 0.0), true), person(off(3100.0, 0.0), true), person(off(2000.0, 29.0), true), person(off(2000.0, 31.0), true), person(off(2000.0, -29.0), false), person(off(2000.0, 180.0), true)];
        assert_eq!(sim.sensed(0), vec![0, 2, 4]);
        // Looking the other way finds those behind; looking steeply down finds none far off
        sim.players[0].look.0 = crate::sim::quantize(dequantize(sim.players[0].look.0) + 180.0);
        assert_eq!(sim.sensed(0), vec![5]);
        sim.players[0].look.1 = crate::sim::quantize(-60.0);
        assert!(sim.sensed(0).is_empty());
    }

    #[test]
    fn a_man_just_down_is_sensed_half_a_second_more() {
        let mut sim = room(&[item(HB, 1)]);
        sim.select_gadget(0);
        let mut man = person([0.0, 0.0, 0.0], true);
        man.health.state = crate::combat::NpcState::Dead { motion: "x", start: 10.0 };
        sim.npcs = vec![man];
        sim.time = 10.4;
        assert_eq!(sim.sensed(0), vec![0]);
        sim.time = 10.6;
        assert!(sim.sensed(0).is_empty());
    }

    #[test]
    fn what_one_mans_sensor_finds_his_side_knows() {
        let mut sim = room(&[]);
        widen(&mut sim);
        let mate = sim.add_player([0.0, 0.0, 5000.0]).expect("a second man");
        sim.give_items(mate, &[item(HB, 1)]);
        sim.npcs = vec![person([0.0, 0.0, 5500.0], true)];
        assert!(sim.sensed(0).is_empty(), "his sensor is not in his hand");
        sim.select_gadget(mate);
        assert_eq!(sim.sensed(0), vec![0]);
        // A man of the other side keeps his finds to his own
        sim.players[0].side = Some(Side::Blue);
        sim.players[mate].side = Some(Side::Gold);
        assert!(sim.sensed(0).is_empty());
        assert_eq!(sim.sensed(mate), vec![0]);
    }

    #[test]
    fn a_sensor_put_away_clears_the_marks() {
        let mut sim = room(&[item(HB, 1), item(DEMO, 1)]);
        sim.npcs = vec![person([0.0, 0.0, 0.0], true)];
        sim.select_gadget(0);
        assert_eq!(sim.sensed(0), vec![0]);
        sim.put_away_gadget(0);
        assert!(sim.sensed(0).is_empty());
        // Another item in hand: still not the sensor
        sim.select_gadget(0);
        sim.select_gadget(0);
        assert!(sim.sensed(0).is_empty());
    }

    #[test]
    fn a_room_the_mission_flags_hides_its_people_from_the_sensor() {
        let mut sim = room(&[item(HB, 1)]);
        sim.npcs = vec![person([0.0, 0.0, 0.0], true)];
        sim.select_gadget(0);
        assert_eq!(sim.sensed(0), vec![0]);
        let room_of = sim.level.rooms().locate([0.0, 50.0, 0.0], None).expect("the demo room") as u32;
        sim.gadgets.quiet_rooms = vec![room_of];
        assert!(sim.sensed(0).is_empty());
        sim.gadgets.quiet_rooms = vec![room_of + 1];
        assert_eq!(sim.sensed(0), vec![0]);
    }

    #[test]
    fn a_character_no_room_holds_is_sensed() {
        let mut sim = room(&[item(HB, 1)]);
        sim.npcs = vec![person([0.0, 0.0, 0.0], true), person([90000.0, 0.0, -350.0], true)];
        sim.select_gadget(0);
        sim.players[0].player.pos = [90000.0, 0.0, -350.0 + 500.0];
        assert_eq!(sim.sensed(0), vec![1], "outside every room, still sensed");
    }

    #[test]
    fn a_placed_puck_senses_without_the_sensor_in_hand() {
        let mut sim = room(&[]);
        widen(&mut sim);
        // Both 3000 or more from the player; 500 and 2850 from the puck, which reaches farther toward +z however the
        // man who put it down looks
        sim.npcs = vec![person([0.0, 0.0, 2650.0], true), person([0.0, 0.0, 5000.0], true)];
        assert!(sim.sensed(0).is_empty());
        sim.gadgets.pucks.push(crate::gadget::Puck::sensor([0.0, 0.0, 2150.0], 0));
        sim.players[0].look.0 = crate::sim::quantize(90.0);
        assert_eq!(sim.sensed(0), vec![0, 1]);
        // One 2000 behind it is not found
        sim.npcs.push(person([0.0, 0.0, 2150.0 - 2000.0], true));
        assert_eq!(sim.sensed(0), vec![0, 1]);
        // One a man of the other side put down is not his
        let foe = sim.add_player([0.0, 0.0, -300.0]).expect("a second man");
        sim.gadgets.pucks[0].by = foe;
        assert_eq!(sim.sensed(0), vec![0, 1]);
        sim.players[0].side = Some(Side::Blue);
        sim.players[foe].side = Some(Side::Gold);
        assert!(sim.sensed(0).is_empty());
    }

    #[test]
    fn a_kit_works_on_an_object_for_its_time_then_the_object_is_done_and_the_event_comes() {
        let mut sim = room(&[item(DEMO, 1), item(ELEC, 1)]);
        sim.gadgets.objects = vec![bomb([40.0, 0.0, -350.0])];
        sim.gadgets.loadout(0).select_kind(ItemKind::DemolitionsKit);
        // Held for 3 s: part way, the bar shows it
        run(&mut sim, true, 3.0);
        let h = sim.gadgets.hold_of(0).expect("under way");
        assert!((h.progress() - 0.5).abs() < 0.03, "{}", h.progress());
        assert!(!sim.gadgets.objects[0].done);
        // Let go: the work is lost
        run(&mut sim, false, 0.1);
        assert!(sim.gadgets.hold_of(0).is_none());
        // Held for the whole 6 s
        let ev = run(&mut sim, true, 6.2);
        assert!(sim.gadgets.objects[0].done && sim.gadgets.object_done("bomb"));
        assert_eq!(sim.gadgets.take_events(), [GadgetEvent::ObjectDone { object: "bomb".into(), action: "Disarm Bomb".into(), by: 0 }]);
        assert!(ev.iter().any(|e| matches!(e, Event::Log(l) if l.contains("Disarm Bomb: bomb done"))));
        assert_eq!(sim.players[0].message.0, "BOMB DISARMED");
    }

    #[test]
    fn the_wrong_kit_or_the_wrong_place_does_nothing() {
        let mut sim = room(&[item(ELEC, 1)]);
        sim.gadgets.objects = vec![bomb([40.0, 0.0, -350.0]), bomb([900.0, 0.0, -350.0])];
        sim.gadgets.loadout(0).select_kind(ItemKind::ElectronicsKit);
        run(&mut sim, true, 1.0);
        assert!(sim.gadgets.hold_of(0).is_none(), "a bomb needs the demolitions kit");
        let mut sim = room(&[item(DEMO, 1)]);
        sim.gadgets.objects = vec![bomb([900.0, 0.0, -350.0])];
        sim.gadgets.loadout(0).select_kind(ItemKind::DemolitionsKit);
        run(&mut sim, true, 1.0);
        assert!(sim.gadgets.hold_of(0).is_none(), "nine metres off is out of reach");
        sim.gadgets.objects[0].pos = [40.0, 0.0, -350.0];
        sim.gadgets.loadout(0).put_away();
        run(&mut sim, true, 7.0);
        assert!(!sim.gadgets.objects[0].done, "not in hand");
    }

    #[test]
    fn a_locked_door_will_not_open_until_the_lock_is_picked() {
        let mut sim = room(&[item(LOCK, 1)]);
        assert_eq!(sim.lock_door_ahead(0), Some(0));
        assert_eq!(sim.door_refused(0), Some("DOOR LOCKED"));
        sim.gadgets.loadout(0).select_kind(ItemKind::LockpickKit);
        run(&mut sim, true, 2.0);
        assert!(sim.gadgets.locked.contains(&0));
        run(&mut sim, true, 2.3);
        assert!(sim.gadgets.locked.is_empty());
        assert_eq!(sim.gadgets.take_events(), [GadgetEvent::DoorUnlocked { door: 0, by: 0 }]);
        assert_eq!(sim.door_refused(0), None);
    }

    #[test]
    fn a_breaching_charge_goes_on_the_door_and_blows_it_open_when_detonated() {
        let mut sim = room(&[item(BREACH, 2)]);
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Breaching));
        assert_eq!(sim.door_states[0].open, 0.0);
        // Putting it down takes a moment, then a charge is spent
        run(&mut sim, true, 1.0);
        assert!(sim.gadgets.placed.is_empty());
        run(&mut sim, true, 0.7);
        assert_eq!(sim.gadgets.placed.len(), 1);
        assert_eq!(sim.gadgets.placed[0].door, Some(0));
        assert_eq!(sim.gadgets.placed[0].record, "Breaching Charge");
        assert_eq!(sim.gadgets.placed[0].model.as_deref(), Some("breach_charge.qob"), "the model its item file names");
        // It lies on the leaf's face, turned to the side the player is on
        let n = sim.gadgets.placed[0].normal;
        let d = sim.doors[0].normal();
        assert!((n[0] * d[0] + n[1] * d[1] + n[2] * d[2]).abs() > 0.999, "{n:?} along the leaf's face {d:?}");
        // It stands out from the leaf's middle along that face, however the door was approached
        let (c, p) = (sim.doors[0].center(0.0), sim.gadgets.placed[0].pos);
        let off: Vec<f32> = (0..3).map(|i| p[i] - c[i]).collect();
        assert!((0..3).all(|i| (off[i] - n[i] * 2.0 * OFF_SURFACE).abs() < 1e-3), "{off:?} is not along {n:?}");
        // Off to the leaf's -x side, still looking at it: the face turns to that side, and the charge
        // stands out on it
        let mut side = room(&[item(BREACH, 1)]);
        let c = side.doors[0].center(0.0);
        side.players[0].player.pos[0] = -60.0;
        side.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Breaching));
        run(&mut side, true, 1.7);
        assert_eq!(side.gadgets.placed.len(), 1, "placed from the side");
        let (n, p) = (side.gadgets.placed[0].normal, side.gadgets.placed[0].pos);
        assert!(n[0] < -0.999, "the face turned to the player's side, -x: {n:?}");
        assert!(p[0] < c[0] - 1.0, "out on the player's side: {p:?} from {c:?}");
        assert_eq!(sim.gadgets.loadout_of(0).unwrap().count(ItemKind::Charge(ChargeKind::Breaching)), 1);
        assert_eq!(sim.door_states[0].open, 0.0, "not yet");
        // The remote
        let set = sim.gadgets.placed[0].clone();
        let mut ev = Vec::new();
        assert_eq!(sim.detonate(0, &mut ev), 1);
        // The breach look comes from the explosion's record in ecm.txt
        if std::path::Path::new("data/kit/ecm.txt").exists() {
            assert!(ev.iter().any(|e| matches!(e, Event::Blast { kind: crate::sim::BlastKind::Breach, .. })), "the breach explosion goes off, drawn as a breach");
            // It is drawn at the charge, going through the door and not back at who set it
            let (at, way) = ev.iter().find_map(|e| match e { Event::Blast { point, normal, .. } => Some((*point, *normal)), _ => None }).unwrap();
            assert!(dist3(way, set.normal.map(|v| -v)) < 1e-3 && dist3(at, set.pos) < 1.0, "{at:?} {way:?} for {set:?}");
        } else {
            eprintln!("SKIPPED: no data/kit/ecm.txt, so the blast is not checked for its breach look");
        }
        assert_eq!(sim.door_states[0].open, 1.0);
        assert!(sim.gadgets.blown.contains(&0) && sim.gadgets.placed.is_empty());
        assert_eq!(sim.door_refused(0), Some("DOOR DESTROYED"));
        assert!(sim.gadgets.take_events().iter().any(|e| matches!(e, GadgetEvent::Detonated { kind: ChargeKind::Breaching, door: Some(0), .. })));
        // Nothing more to set off
        assert_eq!(sim.detonate(0, &mut ev), 0);
    }

    // The results' extra stats (`results_stats`): a charge set and the door it breached, for the man who set it
    #[test]
    fn a_breach_charge_counts_a_door() {
        let mut sim = room(&[item(BREACH, 2)]);
        // The extra counts are kept with the extra stats on
        sim.tally_on = true;
        sim.count_alone();
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Breaching));
        run(&mut sim, true, 1.7);
        assert_eq!(sim.gadgets.placed.len(), 1);
        assert_eq!((sim.extra_stats().of(0).charges, sim.extra_stats().of(0).doors), (1, 0));
        let mut ev = Vec::new();
        assert_eq!(sim.detonate(0, &mut ev), 1);
        assert_eq!(sim.door_states[0].open, 1.0);
        assert_eq!((sim.extra_stats().of(0).charges, sim.extra_stats().of(0).doors), (1, 1));
    }

    #[test]
    fn a_breaching_charge_needs_a_door_but_c4_goes_on_a_wall() {
        let mut sim = room(&[item(BREACH, 1)]);
        sim.doors.clear();
        sim.door_states.clear();
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Breaching));
        run(&mut sim, true, 2.0);
        assert!(sim.gadgets.placed.is_empty(), "no door in reach");
        // C4 put down anywhere goes off when its owner says, and takes no door with it
        let mut sim = room(&[item(C4, 1)]);
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::C4));
        let mut ev = Vec::new();
        sim.finish(0, Target::Place { kind: ChargeKind::C4, pos: [200.0, 50.0, -350.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 0.0, -1.0], door: None, record: "C4".into(), model: Some("c4.rob".into()) }, &mut ev);
        assert_eq!(sim.gadgets.placed.len(), 1);
        assert!(sim.gadgets.loadout_of(0).unwrap().selected.is_none(), "the last one spent, the gun is back");
        assert_eq!(sim.detonate(0, &mut ev), 1);
        assert!(sim.door_states[0].open == 0.0 && sim.gadgets.blown.is_empty());
    }

    #[test]
    fn a_claymore_goes_off_by_itself_at_a_terrorist_in_its_cone() {
        if !std::path::Path::new("data/kit/gfcm.txt").exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let mut sim = room(&[item(CLAYMORE, 1)]);
        let mut npc = Npc::default();
        npc.pos = [0.0, 0.0, 1000.0];
        sim.npcs = vec![npc];
        sim.gadgets.placed.push(Placed { kind: ChargeKind::Claymore, pos: [0.0, 0.0, 0.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 1.0, 0.0], door: None, by: 0, record: "claymore".into(), model: None, leaf: None, id: 0, set_at: 0.0 });
        let ev = run(&mut sim, false, 0.2);
        assert_eq!(sim.gadgets.placed.len(), 1, "he is 10 m out, beyond its reach");
        assert!(!ev.iter().any(|e| matches!(e, Event::Blast { .. })));
        sim.npcs[0].pos = [0.0, 0.0, 300.0];
        let ev = run(&mut sim, false, 0.1);
        assert!(sim.gadgets.placed.is_empty());
        assert!(ev.iter().any(|e| matches!(e, Event::Blast { .. })));
        assert!(sim.npcs[0].health.is_dead() || sim.npcs[0].health.hp < 100.0, "the claymore hurt him");
    }

    #[test]
    fn the_binoculars_show_their_reticle_and_the_range_ahead() {
        const BINOC: &str = "ST_EQP_BINOCULARS\n\"Binoculars\"\nBinocular\n20\n\"a.rsb\"\n\"b.rsb\"\n\"binocular\"\n2\n4.0\n8.0\n";
        let mut sim = room(&[item(BINOC, 1)]);
        let gun = sim.gadget_view(0);
        assert_eq!((gun.reticle, gun.range), (None, None), "the gun's own reticle, and no range");
        sim.gadgets.loadout(0).select_kind(ItemKind::Binoculars);
        let v = sim.gadget_view(0);
        assert_eq!(v.reticle.as_deref(), Some("binocular"));
        let range = v.range.expect("the demo room's wall is ahead");
        assert!(range > 0.0 && range < crate::reticle::RANGE_FINDER_LIMIT, "{range}");
        // A man standing in the way is what the range is to
        let (eye, way) = (sim.eye(0), sim.gaze(0));
        let mate = sim.add_player([eye[0] + way[0] * 100.0, sim.players[0].player.pos[1], eye[2] + way[2] * 100.0]).expect("a second man");
        let near = sim.gadget_view(0).range.expect("the man ahead");
        assert!(near < 100.0 && near > 40.0, "{near}");
        sim.players[mate].active = false;
        assert_eq!(sim.gadget_view(0).range, Some(range));
    }

    // With the gun handling rule the scope presses are an input's own, so a recording, a scene and a host's game all take them at the tick
    // they were made; without it a tick's input carries none and the frame works the scope as before
    #[test]
    fn with_gun_handling_the_scope_presses_in_an_input_work_the_scope_at_that_tick() {
        use crate::sim::{ZOOM_FIRST, ZOOM_IN, ZOOM_OUT, ZOOM_RELEASE, ZOOM_STEP};
        let g = std::path::Path::new("data/kit/pw_aws.wpn");
        if !g.exists() {
            return;
        }
        let gun = Rc::new(crate::weapon::read(g).unwrap());
        let press = |sim: &mut Sim, zoom: u8| {
            sim.tick(&[Input { zoom, ..Input::default() }], TICK);
            sim.target_magnification(0)
        };
        let mut sim = room(&[]);
        (sim.weapon_zooms, sim.zoom_steps, sim.gun_handling) = (true, true, true);
        sim.arm(0, &[(gun.clone(), 2)]);
        assert_eq!(press(&mut sim, ZOOM_STEP), 3.0, "the button's step");
        assert_eq!(press(&mut sim, ZOOM_IN), 12.0, "a step in");
        assert_eq!(press(&mut sim, ZOOM_OUT), 3.0, "a step out");
        assert_eq!(press(&mut sim, ZOOM_IN | ZOOM_OUT), 3.0, "in, then out, in the one order");
        assert_eq!(press(&mut sim, ZOOM_RELEASE), 1.0, "the button let go");
        // The rule off: an input's scope presses are not read
        let mut old = room(&[]);
        (old.weapon_zooms, old.zoom_steps, old.gun_handling) = (true, true, false);
        old.arm(0, &[(gun.clone(), 2)]);
        assert_eq!(press(&mut old, ZOOM_STEP), 1.0);
        // Hold to zoom asks for the first step whatever step the scope was at, and again changes nothing
        let mut sim = room(&[]);
        (sim.weapon_zooms, sim.zoom_steps, sim.gun_handling) = (true, true, true);
        sim.arm(0, &[(gun, 2)]);
        sim.zoom_in(0);
        sim.zoom_in(0);
        assert_eq!(sim.target_magnification(0), 12.0);
        assert_eq!(press(&mut sim, ZOOM_FIRST), 3.0, "the first step, not the next one on the cycle");
        assert_eq!(press(&mut sim, ZOOM_FIRST), 3.0, "and again it stays");
        sim.cycle_zoom(0);
        assert_eq!(press(&mut sim, ZOOM_FIRST), 3.0, "even with the cycle on its way back down");
    }

    // The binoculars keep their own list under hold to zoom: the first step is their first factor, and letting go keeps it
    #[test]
    fn the_first_scope_step_of_a_hold_is_the_binoculars_first_factor() {
        use crate::sim::{ZOOM_FIRST, ZOOM_RELEASE};
        const BINOC: &str = "ST_EQP_BINOCULARS\n\"Binoculars\"\nBinocular\n20\n\"a.rsb\"\n\"b.rsb\"\n\"binocular\"\n2\n4.0\n8.0\n";
        let mut sim = room(&[item(BINOC, 1)]);
        (sim.weapon_zooms, sim.zoom_steps, sim.gun_handling) = (true, true, true);
        sim.gadgets.loadout(0).select_kind(ItemKind::Binoculars);
        sim.zoom_in(0);
        sim.zoom_in(0);
        assert_eq!(sim.target_magnification(0), 8.0);
        sim.tick(&[Input { zoom: ZOOM_FIRST, ..Input::default() }], TICK);
        assert_eq!(sim.target_magnification(0), 4.0);
        sim.tick(&[Input { zoom: ZOOM_RELEASE, ..Input::default() }], TICK);
        assert_eq!(sim.target_magnification(0), 4.0, "the binoculars keep theirs");
    }

    // A player's shot record says where he pointed, how wide the spread was when the round left and how far off it went:
    // the record alone tells a wide spread from an aim that moved
    #[test]
    fn a_players_shot_record_holds_his_aim_the_spread_and_how_far_off_the_round_went() {
        let m4 = std::path::Path::new("data/kit/pw_m4.wpn");
        if !m4.exists() {
            return;
        }
        let mut sim = room(&[]);
        sim.arm(0, &[(Rc::new(crate::weapon::read(m4).unwrap()), 4)]);
        sim.trace_on = true;
        for _ in 0..6 {
            sim.tick(&[Input { fire: true, ..Input::default() }], TICK);
        }
        let lines: Vec<&crate::eventlog::Line> = sim.trace.iter().filter_map(|t| match t {
            crate::eventlog::Trace::Shot { shooter: crate::eventlog::Actor::Player(0), line, .. } => line.as_deref(),
            _ => None,
        }).collect();
        assert!(!lines.is_empty(), "shots were recorded");
        for l in &lines {
            let (aim, spread, off) = (l.aim.expect("his aim"), l.spread.expect("the spread"), l.off.expect("how far off"));
            assert!((aim[0] * aim[0] + aim[1] * aim[1] + aim[2] * aim[2] - 1.0).abs() < 1e-3, "a unit aim: {aim:?}");
            assert!(spread > 0.0 && spread <= 15.0 && off >= 0.0 && off <= spread + 1e-4, "degrees, off within the spread: {spread} {off}");
        }
        let json = crate::eventlog::Trace::Shot { t: 0.0, shooter: crate::eventlog::Actor::Player(0), from: [0.0; 3], dir: [0.0, 0.0, 1.0], weapon: "w".into(), hits: vec![], line: Some(Box::new(lines[0].clone())) }.to_json();
        assert!(json.contains("\"aim\":[") && json.contains("\"spread\":") && json.contains("\"off\":"), "{json}");
    }

    // A swap takes out a gun whose spread starts as a gun's does when drawn: what the one put away had opened is not carried over
    #[test]
    fn with_gun_handling_a_swap_starts_the_incoming_guns_spread_afresh() {
        let (m4, psg) = (std::path::Path::new("data/kit/pw_m4.wpn"), std::path::Path::new("data/kit/pw_psg1.wpn"));
        if !m4.exists() {
            return;
        }
        let guns = [Rc::new(crate::weapon::read(m4).unwrap()), Rc::new(crate::weapon::read(psg).unwrap())];
        let run = |gun_handling: bool, shots: bool| -> f32 {
            let mut sim = room(&[]);
            sim.gun_handling = gun_handling;
            sim.arm(0, &[(guns[0].clone(), 4), (guns[1].clone(), 4)]);
            for _ in 0..40 {
                sim.tick(&[Input { fire: shots, ..Input::default() }], TICK);
            }
            // The swap, the trigger let go: only the spread the old gun left can differ
            sim.tick(&[Input { gun: true, ..Input::default() }], TICK);
            sim.tick(&[Input::default()], TICK);
            sim.players[0].aim.angle
        };
        assert_eq!(run(true, true), run(true, false), "the new gun's spread is the same whatever the old one had been through");
        assert!(run(false, true) > run(false, false), "without the rule it was carried over, as before");
    }

    // A joined client's optic is one local timeline: the host works no scope edge a client sends, and the client's prediction (which a
    // reconcile replays) does not apply one, so that nothing applies an edge twice. The host takes a client's assist only where no player
    // fights another, and never more than the setting's highest.
    #[test]
    fn a_joined_game_keeps_the_optic_local_and_the_host_takes_no_scope_and_assist_only_in_a_hunt_from_a_client_review() {
        use crate::sim::{ZOOM_IN, ZOOM_STEP};
        let g = std::path::Path::new("data/kit/pw_aws.wpn");
        if !g.exists() {
            return;
        }
        let gun = Rc::new(crate::weapon::read(g).unwrap());
        let mut sim = room(&[]);
        (sim.weapon_zooms, sim.zoom_steps, sim.gun_handling) = (true, true, true);
        sim.arm(0, &[(gun, 2)]);
        sim.predict(0, &Input { zoom: ZOOM_STEP | ZOOM_IN, ..Input::default() }, TICK);
        assert_eq!(sim.target_magnification(0), 1.0, "prediction applies no scope edge");
        let sent = Input { fire: true, assist: 143, zoom: ZOOM_STEP, forward: true, ..Input::default() };
        let got = sent.from_client(true);
        assert_eq!((got.assist, got.zoom, got.fire, got.forward), (0, 0, true, true), "players against each other: no assist, no scope");
        assert_eq!((sent.from_client(false).assist, sent.from_client(false).zoom), (143, 0), "a hunt together: his own assist");
        assert_eq!(Input { assist: 255, ..sent }.from_client(false).assist, crate::sim::assist::most(), "never more than the highest level");
    }

    // A swap that happens starts the incoming gun's spread afresh; one that cannot happen (one gun, a throw under way) leaves the
    // spread as it was; the scripted breach swap goes the same way as the key's, since both are `switch_gun`
    #[test]
    fn the_spread_resets_at_the_swap_that_succeeds_and_nowhere_else_review() {
        let (m4, psg) = (std::path::Path::new("data/kit/pw_m4.wpn"), std::path::Path::new("data/kit/pw_psg1.wpn"));
        if !m4.exists() {
            return;
        }
        let guns = [Rc::new(crate::weapon::read(m4).unwrap()), Rc::new(crate::weapon::read(psg).unwrap())];
        let bloomed = |two: bool| {
            let mut sim = room(&[]);
            sim.gun_handling = true;
            let kit: Vec<_> = guns.iter().take(if two { 2 } else { 1 }).map(|g| (g.clone(), 4)).collect();
            sim.arm(0, &kit);
            for _ in 0..40 {
                sim.tick(&[Input { fire: true, ..Input::default() }], TICK);
            }
            sim
        };
        // The key with one gun swaps nothing: the spread is not touched, only the trigger's own growth goes on
        let mut one = bloomed(false);
        let was = one.players[0].aim.angle;
        assert!(was > 0.05, "the burst opened it: {was}");
        one.tick(&[Input { fire: true, gun: true, ..Input::default() }], TICK);
        assert!(one.players[0].aim.angle >= was * 0.99, "no swap, no reset: {} from {was}", one.players[0].aim.angle);
        // The method itself, as the scripted breach uses it
        for (fresh, two, reset) in [(true, true, true), (false, true, false), (true, false, false)] {
            let mut sim = bloomed(two);
            let before = sim.players[0].aim;
            let done = sim.players[0].switch_gun(sim.time, fresh);
            assert_eq!(done, two);
            assert_eq!(sim.players[0].aim.started, !reset && before.started, "fresh {fresh}, two guns {two}");
            assert_eq!(sim.players[0].aim.angle == 0.0, reset, "fresh {fresh}, two guns {two}");
        }
    }

    // The optic's move still to go is what the shared aim transition waits for
    #[test]
    fn one_aim_transition_knows_how_long_the_optic_has_still_to_move() {
        let g = std::path::Path::new("data/kit/pw_psg1.wpn");
        if !g.exists() {
            return;
        }
        let gun = Rc::new(crate::weapon::read(g).unwrap());
        let mut sim = room(&[]);
        sim.weapon_zooms = true;
        sim.arm(0, &[(gun, 2)]);
        assert_eq!(sim.optic_seconds(0), 0.0);
        sim.cycle_zoom(0);
        let all = sim.optic_seconds(0);
        assert!((all - 0.35).abs() < 0.03, "about a third of a second for the PSG1: {all}");
        for _ in 0..10 {
            sim.tick(&[Input::default()], TICK);
        }
        let later = sim.optic_seconds(0);
        assert!(later < all && later > 0.0, "{later}");
        for _ in 0..60 {
            sim.tick(&[Input::default()], TICK);
        }
        assert_eq!(sim.optic_seconds(0), 0.0);
    }

    #[test]
    fn zoom_in_and_out_walk_a_two_factor_guns_list_and_stop_at_both_ends() {
        let g = std::path::Path::new("data/kit/pw_aws.wpn");
        if !g.exists() {
            return;
        }
        let gun = Rc::new(crate::weapon::read(g).unwrap());
        let settle = |sim: &mut Sim| {
            for _ in 0..60 {
                sim.tick(&[Input::default()], TICK);
            }
        };
        let mut sim = room(&[]);
        sim.weapon_zooms = true;
        sim.zoom_steps = true;
        sim.arm(0, &[(gun, 2)]);
        for want in [3.0, 12.0, 12.0] {
            sim.zoom_in(0);
            settle(&mut sim);
            assert!((sim.magnification(0) - want).abs() < 1e-3, "in: want {want}, got {}", sim.magnification(0));
        }
        for want in [3.0, 1.0, 1.0] {
            sim.zoom_out(0);
            settle(&mut sim);
            assert!((sim.magnification(0) - want).abs() < 1e-3, "out: want {want}, got {}", sim.magnification(0));
        }
        // An older recording's rules leave the steps off
        sim.zoom_steps = false;
        sim.zoom_in(0);
        assert_eq!(sim.target_magnification(0), 1.0);
    }

    #[test]
    fn a_scoped_guns_zoom_button_steps_through_its_zooms_and_a_plain_gun_has_none() {
        let (psg, aws, m4) = (std::path::Path::new("data/kit/pw_psg1.wpn"), std::path::Path::new("data/kit/pw_aws.wpn"), std::path::Path::new("data/kit/pw_m4.wpn"));
        if !psg.exists() {
            return;
        }
        let gun = |p: &std::path::Path| Rc::new(crate::weapon::read(p).unwrap());
        let settle = |sim: &mut Sim| {
            for _ in 0..40 {
                sim.tick(&[Input::default()], TICK);
            }
        };
        let mut sim = room(&[]);
        sim.weapon_zooms = true;
        sim.arm(0, &[(gun(psg), 2), (gun(m4), 2)]);
        assert_eq!(sim.magnification(0), 1.0);
        assert!(!sim.zoom_shouldered(0));
        // PSG1: 1 -> 6 over ~0.35 s, shouldered immediately while requested > 1
        sim.cycle_zoom(0);
        assert!(sim.zoom_shouldered(0), "gun shouldered as soon as zoomed view is requested");
        assert!(sim.zoom_moving(0));
        assert!(sim.magnification(0) < 6.0, "moves linearly rather than snapping");
        settle(&mut sim);
        assert!((sim.magnification(0) - 6.0).abs() < 1e-3);
        assert!((sim.gadget_view(0).magnification - 6.0).abs() < 1e-3);
        assert!(!sim.gadget_view(0).binoculars);
        // Switching guns resets zoom to 1.0 (index 0, direction up)
        sim.tick(&[Input { gun: true, ..Input::default() }], TICK);
        assert_eq!(sim.magnification(0), 1.0);
        assert!(!sim.zoom_shouldered(0));
        // M4's 1.25 is a real zoom step
        sim.cycle_zoom(0);
        assert!(sim.zoom_shouldered(0));
        settle(&mut sim);
        assert!((sim.magnification(0) - 1.25).abs() < 1e-3);
        sim.cycle_zoom(0);
        settle(&mut sim);
        assert_eq!(sim.magnification(0), 1.0);
        // AWS ping-pong: 1 -> 3 -> 12 -> 3 -> 1
        sim.arm(0, &[(gun(aws), 2)]);
        for want in [3.0, 12.0, 3.0, 1.0] {
            sim.cycle_zoom(0);
            settle(&mut sim);
            assert!((sim.magnification(0) - want).abs() < 1e-3, "want {want}, got {}", sim.magnification(0));
        }
        // Equipping a grenade drops zoom back to 1.0
        sim.arm(0, &[(gun(psg), 2)]);
        sim.cycle_zoom(0);
        settle(&mut sim);
        assert!((sim.magnification(0) - 6.0).abs() < 1e-3);
        sim.tick(&[Input { grenade: true, ..Input::default() }], TICK);
        assert_eq!(sim.magnification(0), 1.0);
        assert!(!sim.zoom_shouldered(0));
    }

    #[test]
    fn the_hud_chip_shows_the_gadget_in_hand_and_the_count_of_what_is_used_up() {
        use crate::hud_modern::{Facts, IconKey};
        let mut sim = room(&[item(BREACH, 2), item(HB, 1)]);
        let before = Facts::gather(&sim, 0, &[0], None, None);
        assert!(!matches!(before.in_hand.icon, Some(IconKey::Item(_))));
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Breaching));
        let f = Facts::gather(&sim, 0, &[0], None, None);
        assert_eq!(f.in_hand.name.replace(' ', "").to_ascii_uppercase(), "BREACHINGCHARGE", "the name in the text file's own case");
        assert_eq!((f.in_hand.icon, f.in_hand.count.as_str(), f.grenade), (Some(IconKey::Item("BreachingCharge".into())), "2", None));
        sim.gadgets.loadout(0).select_kind(ItemKind::HeartbeatSensor);
        let f = Facts::gather(&sim, 0, &[0], None, None);
        assert_eq!(f.in_hand.count, "", "a sensor is not used up");
    }

    #[test]
    fn night_vision_is_the_players_own_and_survives_a_new_kit() {
        let mut sim = room(&[item(HB, 1)]);
        assert!(!sim.gadget_view(0).night);
        sim.gadgets.loadout(0).toggle_night();
        assert!(sim.gadget_view(0).night && sim.gadgets.night(0));
        sim.give_items(0, &[item(DEMO, 1)]);
        assert!(sim.gadget_view(0).night, "a new kit does not turn it off");
        sim.gadgets.loadout(0).toggle_night();
        assert!(!sim.gadget_view(0).night);
    }

    #[test]
    fn the_view_has_the_sensors_blips_and_the_action_bar_the_actions_progress() {
        let mut sim = room(&[item(HB, 1), item(DEMO, 1)]);
        let mut npc = Npc::default();
        npc.pos = [0.0, 0.0, 100.0];
        sim.npcs = vec![npc];
        sim.select_gadget(0);
        let v = sim.gadget_view(0);
        assert_eq!(v.sensor.as_ref().map(|b| b.len()), Some(1));
        assert!(sim.action_bar(0).is_none());
        sim.select_gadget(0);
        sim.gadgets.objects = vec![bomb([40.0, 0.0, -350.0])];
        run(&mut sim, true, 1.5);
        let v = sim.gadget_view(0);
        assert!(v.sensor.is_none());
        let bar = sim.action_bar(0).unwrap();
        assert!((bar.fill - 0.25).abs() < 0.03, "{bar:?}");
    }

    #[test]
    fn working_an_object_acts_on_the_objects_linked_to_it() {
        use crate::objectives::{Outcome, VicCond};
        // CL10's way: the detonator is linked to the bomb, and the bomb going off is a failure
        let text = "OBJECT_CONDITION\n DESCRIPTION VC_RM12_SHIP_BLOWN_UP\n OBJECT bomb\n RESULT FAILURE\n";
        let mut sim = room(&[item(ELEC, 1)]);
        let mut switch = bomb([40.0, 0.0, -350.0]);
        switch.action = "Switch".into();
        switch.name = "switch".into();
        switch.linked = vec!["bomb".into()];
        let mut far = bomb([900.0, 0.0, -350.0]);
        far.action = "[None]".into();
        sim.gadgets.objects = vec![switch, far];
        sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::HostageRescue, VicCond::parse(text), vec![], None));
        sim.gadgets.loadout(0).select_kind(ItemKind::ElectronicsKit);
        run(&mut sim, true, 1.0);
        assert_eq!(sim.rules.as_ref().unwrap().tracker.outcome, Outcome::Going);
        run(&mut sim, true, 2.0);
        assert!(sim.gadgets.objects[0].done && sim.gadgets.objects[1].done, "the bomb is acted on");
        assert!(matches!(sim.rules.as_ref().unwrap().tracker.outcome, Outcome::Failed(Some(0))));
    }

    #[test]
    fn objects_load_from_a_difficulty_file_into_the_gadgets() {
        let objects = parse_objects("1 // Number of mission objective objects\n\"Plant Bug\"\n\"phone\"\n\"p.mso\"\n1 2 3\n0 0 0 1\n0\n");
        let mut sim = room(&[]);
        sim.gadgets.objects = objects;
        assert_eq!(sim.gadgets.objects[0].needs(), Some(ItemKind::ElectronicsKit));
    }

    // ---- the action bar

    fn flash_and_frag(sim: &mut Sim, first: crate::equipment::GrenadeDef) {
        sim.equip(0, &[(Rc::new(first), 2)]);
        sim.players[0].equipped_grenade = true;
    }

    #[test]
    fn nothing_under_way_shows_no_bar() {
        let sim = room(&[item(LOCK, 1)]);
        assert_eq!(sim.action_bar(0), None);
        assert_eq!(sim.action_bar(5), None, "no such player");
        assert_eq!(sim.action_source(0), "none");
    }

    #[test]
    fn a_grenade_wound_up_gives_its_action_and_the_throws_power() {
        use crate::equipment::GrenadeDef;
        for (def, id) in [(GrenadeDef::frag(), ActionId::FragGrenade), (GrenadeDef::flashbang(), ActionId::StunGrenade), (GrenadeDef::smoke(), ActionId::SmokeGrenade)] {
            let mut sim = room(&[]);
            flash_and_frag(&mut sim, def);
            assert_eq!(sim.action_bar(0), None, "out but not wound up");
            sim.players[0].charge_from = Some(sim.time);
            sim.time += 0.5;
            let bar = sim.action_bar(0).unwrap();
            assert_eq!(bar.id, id);
            assert!((bar.fill - 0.3).abs() < 1e-4, "{}", bar.fill);
            sim.time += 1.0;
            assert!((sim.action_bar(0).unwrap().fill - 0.9).abs() < 1e-4);
            sim.time += 5.0;
            assert_eq!(sim.action_bar(0).unwrap().fill, 1.0, "clamped: full at 1.67 s");
            assert_eq!(sim.action_source(0), "grenade");
        }
    }

    #[test]
    fn a_throw_held_from_the_trigger_fills_and_a_full_throw_is_a_completion() {
        let mut sim = room(&[]);
        flash_and_frag(&mut sim, crate::equipment::GrenadeDef::frag());
        let fire = Input { fire: true, ..Input::default() };
        for _ in 0..(0.5 / TICK).round() as usize {
            sim.tick(&[fire], TICK);
        }
        let mid = sim.action_bar(0).unwrap();
        assert_eq!(mid.id, ActionId::FragGrenade);
        assert!((mid.fill - 0.3).abs() < 0.05, "{}", mid.fill);
        // Let go early: a cancel
        sim.tick(&[Input::default()], TICK);
        assert_eq!(sim.action_bar(0), None);
        assert_eq!(sim.action_bar_done(0), None, "an early throw is not a completion");
        // Held to the end and let go: complete
        let mut sim = room(&[]);
        flash_and_frag(&mut sim, crate::equipment::GrenadeDef::frag());
        for _ in 0..(2.0 / TICK).round() as usize {
            sim.tick(&[fire], TICK);
        }
        assert_eq!(sim.action_bar(0).unwrap().fill, 1.0);
        sim.tick(&[Input::default()], TICK);
        assert_eq!(sim.action_bar(0), None);
        assert_eq!(sim.action_bar_done(0), Some(ActionBar { id: ActionId::FragGrenade, fill: 1.0 }));
    }

    #[test]
    fn a_lock_being_picked_gives_the_lock_action_and_the_holds_progress() {
        let mut sim = room(&[item(LOCK, 1)]);
        assert_eq!(sim.lock_door_ahead(0), Some(0));
        sim.gadgets.loadout(0).select_kind(ItemKind::LockpickKit);
        run(&mut sim, true, 2.0);
        let bar = sim.action_bar(0).unwrap();
        assert_eq!(bar.id, ActionId::Lock);
        assert_eq!(bar.fill, sim.gadgets.hold_of(0).unwrap().progress());
        assert!(bar.fill > 0.3 && bar.fill < 0.7, "{}", bar.fill);
        assert_eq!(sim.action_source(0), "hold");
        // Let go: it is lost, and not a completion
        run(&mut sim, false, 0.2);
        assert_eq!(sim.action_bar(0), None);
        assert_eq!(sim.action_bar_done(0), None);
    }

    #[test]
    fn a_finished_hold_leaves_a_full_bar_for_a_moment() {
        let mut sim = room(&[item(LOCK, 1)]);
        assert_eq!(sim.lock_door_ahead(0), Some(0));
        sim.gadgets.loadout(0).select_kind(ItemKind::LockpickKit);
        while !sim.gadgets.locked.is_empty() {
            run(&mut sim, true, TICK);
        }
        assert!(sim.gadgets.locked.is_empty());
        assert_eq!(sim.action_bar(0), None);
        assert_eq!(sim.action_bar_done(0), Some(ActionBar { id: ActionId::Lock, fill: 1.0 }));
        assert_eq!(sim.action_bar_done(1), None, "only the one who did it");
        run(&mut sim, false, 0.3);
        assert_eq!(sim.action_bar_done(0), None, "gone after the hold");
    }

    #[test]
    fn charges_give_the_charge_action_and_c4_its_own() {
        let mut sim = room(&[item(BREACH, 1)]);
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Breaching));
        run(&mut sim, true, 0.8);
        let bar = sim.action_bar(0).unwrap();
        assert_eq!(bar.id, ActionId::Charge);
        assert!(bar.fill > 0.3 && bar.fill < 0.7, "{}", bar.fill);
        let mut sim = room(&[item(C4, 1)]);
        sim.gadgets.set_hold(0, Some(Hold { target: Target::Place { kind: ChargeKind::C4, pos: [0.0; 3], facing: [0.0, 0.0, 1.0], normal: [0.0, 1.0, 0.0], door: None, record: "C4".into(), model: None }, elapsed: 0.5, duration: 1.0 }));
        assert_eq!(sim.action_bar(0), Some(ActionBar { id: ActionId::C4, fill: 0.5 }));
    }

    #[test]
    fn each_objective_object_gives_its_own_action() {
        let mut sim = room(&[item(DEMO, 1)]);
        for (action, id) in [("Disarm Bomb", 13), ("Disarm Gun", 14), ("Place Explosives", 11), ("Plant Bug", 12), ("Place Camera", 10), ("Deactivate Security", 8), ("Download Files", 9), ("Switch", 15)] {
            let mut o = bomb([40.0, 0.0, -350.0]);
            o.action = action.into();
            sim.gadgets.objects = vec![o];
            sim.gadgets.set_hold(0, Some(Hold { target: Target::Object(0), elapsed: 1.0, duration: 4.0 }));
            let bar = sim.action_bar(0).unwrap();
            assert_eq!((bar.id.number(), bar.fill), (id, 0.25), "{action}");
        }
    }

    #[test]
    fn a_reload_fills_with_its_time_and_a_finished_one_is_a_completion() {
        let mut sim = room(&[]);
        sim.players[0].ammo = 1;
        sim.players[0].reload_until = Some(sim.time + RELOAD_SECONDS);
        assert_eq!(sim.action_bar(0), Some(ActionBar { id: ActionId::Reload, fill: 0.0 }));
        sim.time += RELOAD_SECONDS / 2.0;
        let bar = sim.action_bar(0).unwrap();
        assert!((bar.fill - 0.5).abs() < 1e-4);
        assert_eq!(sim.action_source(0), "reload");
        for _ in 0..(RELOAD_SECONDS / 2.0 / TICK).round() as usize + 2 {
            sim.tick(&[Input::default()], TICK);
        }
        assert_eq!(sim.action_bar(0), None);
        assert_eq!(sim.action_bar_done(0), Some(ActionBar { id: ActionId::Reload, fill: 1.0 }));
    }

    #[test]
    fn a_climb_over_a_ledge_fills_with_its_time() {
        let mut sim = room(&[]);
        let p = &mut sim.players[0];
        p.climbing = Some(Climb { from: p.player.pos, to: [0.0, 100.0, -300.0], start: sim.time, ledge: None });
        sim.time += CLIMB_SECONDS / 4.0;
        let bar = sim.action_bar(0).unwrap();
        assert_eq!(bar.id, ActionId::Climb);
        assert!((bar.fill - 0.25).abs() < 1e-4);
    }

    #[test]
    fn a_grenade_beats_a_hold_which_beats_a_reload_and_the_dead_have_none() {
        let mut sim = room(&[item(LOCK, 1)]);
        sim.players[0].reload_until = Some(sim.time + RELOAD_SECONDS);
        assert_eq!(sim.action_bar(0).unwrap().id, ActionId::Reload);
        sim.gadgets.set_hold(0, Some(Hold { target: Target::Lock(0), elapsed: 1.0, duration: 4.0 }));
        assert_eq!(sim.action_bar(0).unwrap().id, ActionId::Lock, "the hold over the reload");
        sim.players[0].equipped_grenade = true;
        sim.players[0].charge_from = Some(sim.time);
        assert_eq!(sim.action_bar(0).unwrap().id, ActionId::FragGrenade, "the grenade over the hold");
        sim.players[0].respawn_at = Some(sim.time + 5.0);
        assert_eq!(sim.action_bar(0), None, "out of the game");
    }

    #[test]
    fn the_bar_asks_for_the_door_and_ladder_nothing_the_sim_does_not_time() {
        // A door swinging or a body on a ladder is no timed action of a player's: no bar
        let mut sim = room(&[]);
        sim.door_states[0].opening = true;
        sim.door_states[0].open = 0.4;
        assert_eq!(sim.action_bar(0), None);
    }

    #[test]
    fn cl01_and_rm06_start_with_their_locked_and_open_doors() {
        let load = |map_rel: &str| -> Option<Sim> {
            let path = std::path::Path::new(map_rel);
            let level = crate::map::read(path).ok()?;
            let world = CollisionWorld::from_map(&level, Params::default());
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = Sim::new(std::rc::Rc::new(level), world, config, None, Vec::new());
            sim.locked_doors = true;
            sim.door_sounds = true;
            Some(sim)
        };
        if let Some(mut cl01) = load("data/map/cl01/cl01.map") {
            cl01.apply_map_locks();
            assert_eq!(cl01.gadgets.locked.len(), 8, "CL01 should start with 8 map-locked doors");
        }
        if let (Some(mut rm06), Some(mis)) = (load("data/map/rm06/rm06.map"), crate::util::find_named(std::path::Path::new("data/mission"), "RM06.mis")) {
            let layout = crate::mission::layout(&mis);
            rm06.apply_map_locks();
            rm06.apply_door_states(&layout.door_states);
            assert_eq!(rm06.gadgets.locked.len(), 8, "RM06 should start with 8 DoorStates locked doors");
            let opening: Vec<usize> = rm06.door_states.iter().enumerate().filter(|(_, s)| s.opening).map(|(i, _)| i).collect();
            assert_eq!(opening.len(), 3, "RM06 should have 3 DoorStates=3 doors swinging open at start");
            let ev = rm06.tick(&[], TICK);
            assert!(!ev.iter().any(|e| matches!(e, Event::Sound { .. })), "DoorStates=3 opens without a sound");
            assert!(opening.iter().all(|&i| rm06.door_states[i].open > 0.0));
        }
    }

    #[test]
    fn holding_use_picks_locked_door_without_kit_and_short_press_cancels() {
        let mut sim = room(&[]);
        sim.locked_doors = true;
        sim.door_sounds = true;
        sim.players[0].electronics = 100.0;
        sim.gadgets.locked.push(0);
        // Short press: starts pick, plays locked sound, then releasing cancels and leaves door locked
        let ev1 = sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        assert!(sim.is_picking(0));
        assert!(ev1.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == crate::door::LOCKED_SOUND)));
        let bar = sim.action_bar(0).expect("picking lock action bar");
        assert_eq!(bar.id, ActionId::Lock);
        assert!(bar.fill > 0.0 && bar.fill < 0.1);
        sim.tick(&[Input::default()], TICK);
        assert!(!sim.is_picking(0), "releasing use cancels the pick");
        assert!(sim.gadgets.locked.contains(&0), "door stays locked after short press");
        assert!(!sim.door_states[0].opening);

        // Full hold without kit (Electronics 100 -> 4.0 s): unlocks, plays unlock sound, opens immediately
        let mut all_ev = Vec::new();
        for _ in 0..(4.2 / TICK).round() as usize {
            all_ev.extend(sim.tick(&[Input { use_key: true, ..Input::default() }], TICK));
        }
        assert!(!sim.gadgets.locked.contains(&0), "door unlocked");
        assert!(sim.door_states[0].opening && sim.door_states[0].open > 0.0, "door opens itself when pick ends");
        assert!(all_ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == crate::door::LOCKED_SOUND)));
        assert!(all_ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == crate::door::UNLOCK_SOUND)));
        assert_eq!(sim.gadgets.take_events(), [GadgetEvent::DoorUnlocked { door: 0, by: 0 }]);

        // Fire with Lockpick Kit in hand does the same (half time = 2.0 s at Electronics 100)
        let mut kit_sim = room(&[item(LOCK, 1)]);
        kit_sim.locked_doors = true;
        kit_sim.door_sounds = true;
        kit_sim.players[0].electronics = 100.0;
        kit_sim.gadgets.locked.push(0);
        assert!(kit_sim.select_gadget(0));
        let ev = run(&mut kit_sim, true, 2.2);
        assert!(!kit_sim.gadgets.locked.contains(&0));
        assert!(kit_sim.door_states[0].opening);
        assert!(ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == crate::door::UNLOCK_SOUND)));
    }

    #[test]
    fn lockpick_time_scales_with_electronics_and_halves_with_carried_kit() {
        for (elec, no_kit, with_kit) in [(100.0, 4.0, 2.0), (50.0, 8.0, 4.0), (10.0, 40.0, 20.0)] {
            assert!((gadget::pick_seconds(elec, false) - no_kit).abs() < 1e-4);
            assert!((gadget::pick_seconds(elec, true) - with_kit).abs() < 1e-4);
            for (carry, want) in [(false, no_kit), (true, with_kit)] {
                let items = if carry { vec![item(LOCK, 1)] } else { vec![] };
                let mut sim = room(&items);
                sim.locked_doors = true;
                sim.players[0].electronics = elec;
                sim.gadgets.locked.push(0);
                // Carried kit is NOT selected in hand — still halves the time
                assert!(!sim.gadgets.in_hand(0));
                sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
                let hold = sim.gadgets.hold_of(0).expect("pick started");
                assert!((hold.duration - want).abs() < 1e-4, "elec {elec} carry {carry}: got {}", hold.duration);
            }
        }
    }

    #[test]
    fn a_players_walk_off_from_a_lock_is_measured_to_the_middle_of_the_leaf_under_the_load_rule() {
        let mut sim = room(&[]);
        sim.locked_doors = true;
        sim.doors[0].center_local = [80.0, 100.0, 0.0];
        let door = sim.doors[0].clone();
        let middle = door.center(0.0);
        let along = [middle[0] - door.origin[0], middle[2] - door.origin[2]];
        let half = along[0].hypot(along[1]);
        assert!(half > 15.0, "the leaf's middle is off its hinge: {half}");
        // 340 from the middle, further along the leaf: over 350 from the hinge
        let up = sim.eye(0)[1] - sim.players[0].player.pos[1];
        let out = (340.0f32.powi(2) - (up - middle[1]).powi(2)).sqrt();
        sim.players[0].player.pos = [middle[0] + along[0] / half * out, 0.0, middle[2] + along[1] / half * out];
        for on in [false, true] {
            sim.load_pace = on;
            assert_eq!(sim.lockpick_cancelled(0, 0, true), !on, "rule {on}");
        }
    }

    #[test]
    fn work_waits_under_the_load_rule_till_the_gun_is_put_away() {
        let Some(motion) = crate::sim::characters::load_motion("h_w1_up") else {
            eprintln!("SKIPPED: no game data");
            return;
        };
        let away = motion.frames as f32 / crate::motion::OLD_MOTION_FPS;
        let press = Input { use_key: true, ..Input::default() };
        for (on, ai) in [(true, false), (true, true), (false, false)] {
            let mut sim = room(&[]);
            sim.locked_doors = true;
            sim.load_pace = on;
            sim.players[0].ai_played = ai;
            sim.players[0].electronics = 100.0;
            sim.gadgets.locked.push(0);
            let mut ticks = 0;
            while sim.gadgets.locked.contains(&0) && ticks < 1000 {
                sim.tick(&[press], TICK);
                ticks += 1;
                if ticks as f32 * TICK < away - TICK {
                    assert_eq!(sim.action_bar(0).is_none(), on, "rule {on}, ai {ai}: the bar at tick {ticks}");
                    assert_eq!(sim.gadgets.hold_of(0).is_some_and(|h| h.progress() == 0.0), on, "rule {on}, ai {ai}: the time at tick {ticks}");
                }
            }
            let want = gadget::pick_seconds(100.0, false) + if on { away } else { 0.0 };
            assert!((ticks as f32 * TICK - want).abs() <= 2.0 * TICK, "rule {on}, ai {ai}: open after {} s, not {want}", ticks as f32 * TICK);
        }
        // The lockpick kit in hand: no gun to put away
        let mut sim = room(&[item(LOCK, 1)]);
        sim.locked_doors = true;
        sim.load_pace = true;
        sim.gadgets.locked.push(0);
        sim.gadgets.loadout(0).select_kind(ItemKind::LockpickKit);
        run(&mut sim, true, 2.0 * TICK);
        assert!(sim.gadgets.hold_of(0).is_some_and(|h| h.progress() > 0.0) && sim.action_bar(0).is_some());
    }

    #[test]
    fn work_on_a_lock_stands_still_while_the_gun_is_drawn_under_the_load_rule() {
        for on in [false, true] {
            let mut sim = room(&[]);
            sim.locked_doors = true;
            sim.load_pace = on;
            sim.gadgets.locked.push(0);
            sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
            let before = sim.gadgets.hold_of(0).unwrap().elapsed;
            sim.players[0].arms.draw_until = sim.time + 1.0;
            sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
            let after = sim.gadgets.hold_of(0).unwrap().elapsed;
            assert_eq!(after == before, on, "rule {on}: {before} to {after}");
        }
    }

    #[test]
    fn lockpick_cancels_past_distance_while_moving_and_past_angle_while_standing() {
        // Moving cancel: 3D eye-to-origin distance < 350 stays, >= 350 cancels
        let mut sim = room(&[]);
        sim.locked_doors = true;
        sim.players[0].electronics = 50.0;
        sim.gadgets.locked.push(0);
        sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        assert!(sim.is_picking(0));
        // Put eye at 340 away from door.origin [0, 0, -250]: eye y = 160 -> dz = sqrt(340^2 - 160^2) = 300
        let eye_y = sim.eye(0)[1];
        let dz_in = (349.0f32.powi(2) - eye_y * eye_y).sqrt();
        sim.players[0].player.pos = [0.0, 0.0, -250.0 - dz_in];
        sim.players[0].moved_speed = 100.0;
        sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        assert!(sim.is_picking(0), "at 349 while moving should stay picking");
        let dz_out = (351.0f32.powi(2) - eye_y * eye_y).sqrt();
        sim.players[0].player.pos = [0.0, 0.0, -250.0 - dz_out];
        sim.players[0].moved_speed = 100.0;
        sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        assert!(!sim.is_picking(0), "at 351 while moving should cancel");

        // Standing cancel: flat look angle <= 1.0 rad stays, > 1.0 rad cancels
        let mut sim = room(&[]);
        sim.locked_doors = true;
        sim.players[0].electronics = 50.0;
        sim.gadgets.locked.push(0);
        sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        assert!(sim.is_picking(0));
        let mut within = Input { use_key: true, ..Input::default() };
        within.set_look(0.95f32.to_degrees(), 0.0);
        sim.tick(&[within], TICK);
        assert!(sim.is_picking(0), "0.95 rad standing stays picking");
        let mut past = Input { use_key: true, ..Input::default() };
        past.set_look(1.05f32.to_degrees(), 0.0);
        sim.tick(&[past], TICK);
        assert!(!sim.is_picking(0), "1.05 rad standing cancels");
    }

    #[test]
    fn jammed_door_stays_shut_after_full_pick_and_double_door_opens_both_leaves() {
        // Jammed door: locked, full pick plays both sounds and unlocks it, stays shut, takes no blast damage
        let mut sim = room(&[]);
        sim.locked_doors = true;
        sim.door_sounds = true;
        sim.players[0].electronics = 100.0;
        sim.apply_door_states(&[("d".to_string(), crate::mission::DoorStateKind::Jammed)]);
        assert!(sim.gadgets.locked.contains(&0) && sim.gadgets.jammed.contains(&0));
        let mut ev = Vec::new();
        for _ in 0..(4.2 / TICK).round() as usize {
            ev.extend(sim.tick(&[Input { use_key: true, ..Input::default() }], TICK));
        }
        assert!(ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == crate::door::LOCKED_SOUND)));
        assert!(ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == crate::door::UNLOCK_SOUND)));
        assert!(!sim.gadgets.locked.contains(&0), "jammed door unlocked");
        assert!(!sim.door_states[0].opening && sim.door_states[0].open == 0.0, "jammed door stays shut");
        sim.blow_door(0);
        assert!(!sim.door_states[0].opening && sim.door_states[0].open == 0.0 && !sim.gadgets.blown.contains(&0), "jammed door takes no damage");

        // Double door (two leaves sharing portal Some(0)): picking one unlocks and opens BOTH leaves
        let mut dbl = room(&[]);
        dbl.locked_doors = true;
        dbl.door_sounds = true;
        dbl.players[0].electronics = 100.0;
        dbl.doors[0].portal = Some(0);
        dbl.blocked_portals.push(false);
        let mut second = dbl.doors[0].clone();
        second.name = "d2".into();
        second.origin = [80.0, 0.0, -250.0];
        dbl.doors.push(second);
        dbl.door_states.push(DoorState::default());
        dbl.apply_door_states(&[("d".to_string(), crate::mission::DoorStateKind::Locked)]);
        assert!(dbl.gadgets.locked.contains(&0) && dbl.gadgets.locked.contains(&1), "DoorStates=1 locks both linked leaves");
        for _ in 0..(4.2 / TICK).round() as usize {
            dbl.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        }
        assert!(!dbl.gadgets.locked.contains(&0) && !dbl.gadgets.locked.contains(&1), "both leaves unlocked");
        assert!(dbl.door_states[0].opening && dbl.door_states[1].opening, "both leaves open together");
    }

    #[test]
    fn rm10_keyboard_works_by_holding_use_with_electronics_skill_and_kit_and_completes_objective() {
        use crate::mission::MsoSkill;
        use crate::objectives::{Outcome, VicCond};

        // Verify real RM10Hard.mdf + keyboard.mso parse skill=Electronics, minimum=4.0, active=true
        if let Some(p) = crate::util::find_named(std::path::Path::new("data/mission"), "RM10Hard.mdf") {
            let objs = gadget::read_objects(&p);
            let kb = objs.iter().find(|o| o.name.eq_ignore_ascii_case("Keyboard")).expect("RM10 Keyboard");
            assert_eq!(kb.skill, Some(MsoSkill::Electronics));
            assert_eq!(kb.minimum, Some(4.0));
            assert!(kb.active);
            let exp = objs.iter().find(|o| o.name == "~Manipulate_Explosives").expect("RM10 ~Manipulate_Explosives");
            assert!(!exp.active, "~Manipulate object starts inactive");
        }

        let make_kb = |at: V3| MissionObject {
            action: "Download Files".into(),
            name: "Keyboard".into(),
            model: "keyboard.mso".into(),
            pos: at,
            turn: [0.0, 0.0, 0.0, 1.0],
            linked: vec![],
            done: false,
            minimum: Some(4.0),
            skill: Some(MsoSkill::Electronics),
            active: true,
            done_sound: Some("bomb.wav".into()), destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None };

        // Skill + carried kit durations: Electronics 100 -> 5 s (2.5 with kit), Electronics 50 -> 6 s (3.0 with kit)
        let kb0 = make_kb([0.0, 160.0, -250.0]);
        assert!((kb0.work_seconds(50.0, 100.0, false, false) - 5.0).abs() < 1e-4);
        assert!((kb0.work_seconds(50.0, 100.0, false, true) - 2.5).abs() < 1e-4);
        assert!((kb0.work_seconds(50.0, 50.0, false, false) - 6.0).abs() < 1e-4);
        assert!((kb0.work_seconds(50.0, 50.0, false, true) - 3.0).abs() < 1e-4);

        // No kit: holding use at RM10 Keyboard (100 units ahead of eye at [0, 160, -350]) completes Download Files
        let vc = "OBJECT_CONDITION\n DESCRIPTION VC_DOWNLOAD\n GOAL_TYPE PRIMARY_GOAL\n OBJECT Keyboard\n RESULT SUCCESS\n";
        let mut sim = room(&[]);
        sim.mission_objects = true;
        sim.players[0].electronics = 100.0;
        let eye_y = sim.eye(0)[1];
        sim.gadgets.objects = vec![make_kb([0.0, eye_y, -250.0])];
        sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::Recon, VicCond::parse(vc), vec![], None));
        // Hold for half (2.5 s), let go -> progress discarded and restarts at full 5.0 s
        for _ in 0..(2.5 / TICK).round() as usize {
            sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        }
        assert!(sim.is_working(0) && !sim.gadgets.objects[0].done);
        sim.tick(&[Input::default()], TICK);
        assert!(!sim.is_working(0), "letting go cancels");
        sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        assert!(sim.gadgets.hold_of(0).unwrap().elapsed < 0.2, "restarted from 0");
        // Hold for full 5.0 s -> completes objective
        let mut ev = Vec::new();
        for _ in 0..(5.1 / TICK).round() as usize {
            ev.extend(sim.tick(&[Input { use_key: true, ..Input::default() }], TICK));
        }
        assert!(sim.gadgets.objects[0].done);
        assert!(matches!(sim.rules.as_ref().unwrap().tracker.outcome, Outcome::Complete));
        assert!(ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "bomb.wav")));

        // Reach: 124 away works, 126 does not; flat angle 0.75 rad works, 0.82 rad does not
        for (dz, yaw_rad, want) in [(124.0f32, 0.0f32, true), (126.0, 0.0, false), (100.0, 0.75, true), (100.0, 0.82, false)] {
            let mut s = room(&[]);
            s.mission_objects = true;
            s.doors.clear();
            s.door_states.clear();
            let ey = s.eye(0)[1];
            s.gadgets.objects = vec![make_kb([0.0, ey, -350.0 + dz])];
            let mut inp = Input { use_key: true, ..Input::default() };
            inp.set_look(yaw_rad.to_degrees(), 0.0);
            s.tick(&[inp], TICK);
            assert_eq!(s.is_working(0), want, "dz={dz} yaw={yaw_rad}");
        }

        // Wrong kit in hand with FIRE does nothing; matching kit works it in half time (2.5 s)
        let mut wrong = room(&[item(DEMO, 1)]);
        wrong.mission_objects = true;
        wrong.players[0].electronics = 100.0;
        let ey = wrong.eye(0)[1];
        wrong.gadgets.objects = vec![make_kb([0.0, ey, -250.0])];
        assert!(wrong.select_gadget(0));
        run(&mut wrong, true, 3.0);
        assert!(!wrong.gadgets.objects[0].done, "DemolitionsKit + FIRE must not work Electronics Keyboard");

        let mut right = room(&[item(ELEC, 1)]);
        right.mission_objects = true;
        right.players[0].electronics = 100.0;
        let ey = right.eye(0)[1];
        right.gadgets.objects = vec![make_kb([0.0, ey, -250.0])];
        assert!(right.select_gadget(0));
        run(&mut right, true, 2.7);
        assert!(right.gadgets.objects[0].done, "ElectronicsKit + FIRE works Keyboard in 2.5 s");

        // Inactive object cannot be worked; Switch takes 0 s, activates linked object or triggers linked Disarm Bomb in 0..5 s
        let mut sw = room(&[]);
        sw.rng = 0x9e3779b97f4a7c15;
        sw.mission_objects = true;
        sw.doors.clear();
        sw.door_states.clear();
        let ey = sw.eye(0)[1];
        let mut inactive = make_kb([0.0, ey, -250.0]);
        inactive.name = "Panel".into();
        inactive.active = false;
        let mut b = bomb([0.0, ey, -100.0]);
        b.name = "LiveBomb".into();
        let switch = MissionObject {
            action: "Switch".into(), name: "Sw".into(), model: "sw.mso".into(),
            pos: [0.0, ey, -280.0], turn: [0.0, 0.0, 0.0, 1.0],
            linked: vec!["Panel".into(), "LiveBomb".into()],
            done: false, minimum: Some(2.0), skill: Some(MsoSkill::Electronics), active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None };
        sw.gadgets.objects = vec![inactive, b, switch];
        // Press use: nearest is Sw (70 away) -> Switch takes 0 s, activates Panel and queues LiveBomb in 0..5 s
        sw.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        assert!(sw.gadgets.objects[2].done, "Switch takes no time");
        assert!(sw.gadgets.objects[0].active, "linked object becomes active");
        assert_eq!(sw.pending_bombs.len(), 1, "Switch linked to undone Disarm Bomb schedules detonation");
        let due = sw.pending_bombs[0].2;
        assert!(due >= sw.time && due <= sw.time + 5.0);
        // After 5.2 s the bomb goes off
        for _ in 0..(5.2 / TICK).round() as usize {
            sw.tick(&[Input::default()], TICK);
        }
        assert!(sw.pending_bombs.is_empty() && sw.gadgets.objects[1].done, "bomb detonated after random 0..5 s");
    }

    /// A Switch's bomb goes off by the effect word of its own file: nothing for "none", its own explosion for another, and in
    /// a recording from before the rule always the blast of a C4
    #[test]
    fn a_switchs_bomb_does_what_its_own_file_says() {
        let blasts = |effect: &str, rule: bool| {
            let mut sim = room(&[]);
            sim.objects_break = rule;
            let mut b = bomb([0.0, 0.0, -100.0]);
            b.destroyed = crate::gadget::Destroyed { effect: effect.into(), sound: Some("crash.wav".into()), ..Default::default() };
            sim.gadgets.objects = vec![b];
            sim.pending_bombs = vec![("bomb".into(), [0.0, 0.0, -100.0], 0.0)];
            let mut ev = Vec::new();
            sim.tick_pending_bombs(&mut ev);
            assert!(sim.gadgets.objects[0].done);
            let heard = ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "crash.wav"));
            let seen: Vec<(f32, f32)> = ev.iter().filter_map(|e| match e { Event::Blast { point, scale, .. } => Some((point[1], *scale)), _ => None }).collect();
            (seen, heard)
        };
        assert_eq!(blasts("none", true), (vec![], true));
        assert_eq!(blasts("electrical explosion", true), (vec![], true));
        let (large, heard) = blasts("large explosion", true);
        assert_eq!((large.len(), large[0].1, heard), (1, 2.0, true));
        let (old, heard) = blasts("none", false);
        assert_eq!((old.len(), old[0].1, heard), (1, 1.0, false));
    }

    fn noted(sim: &mut Sim) -> Vec<(DoorBy, &'static str, &'static str)> {
        std::mem::take(&mut sim.door_notes.list).iter().map(|n| (n.by, n.action, n.before)).collect()
    }

    #[test]
    fn a_door_told_to_open_close_or_refused_is_noted_with_who_and_how_it_stood() {
        let mut sim = room(&[]);
        sim.door_notes.on = true;
        let press = |sim: &mut Sim| {
            sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
            sim.tick(&[Input::default()], TICK);
        };
        press(&mut sim);
        press(&mut sim);
        assert_eq!(noted(&mut sim), [(DoorBy::Slot(0), "open", "shut"), (DoorBy::Slot(0), "close", "opening")]);
        sim.gadgets.locked.push(0);
        press(&mut sim);
        assert_eq!(noted(&mut sim).iter().map(|n| n.1).collect::<Vec<_>>(), ["locked"]);
        sim.blow_door(0);
        assert_eq!(noted(&mut sim).iter().map(|n| (n.0, n.1)).collect::<Vec<_>>(), [(DoorBy::Blast(None), "open")]);
    }

    #[test]
    fn a_picked_lock_is_noted_as_an_unlock() {
        let mut sim = room(&[]);
        sim.door_notes.on = true;
        sim.locked_doors = true;
        sim.players[0].electronics = 100.0;
        sim.gadgets.locked.push(0);
        for _ in 0..(4.2 / TICK).round() as usize {
            sim.tick(&[Input { use_key: true, ..Input::default() }], TICK);
        }
        let said = noted(&mut sim);
        assert!(said.iter().any(|n| n.0 == DoorBy::Slot(0) && n.1 == "unlock"), "{said:?}");
    }

    #[test]
    fn noting_doors_changes_nothing_in_the_game_and_nothing_is_kept_unless_asked() {
        let play = |on: bool| {
            let mut sim = room(&[]);
            sim.door_notes.on = on;
            for k in 0..40 {
                sim.tick(&[Input { use_key: k % 4 == 0, ..Input::default() }], TICK);
            }
            (sim.checksum(), sim.door_notes.list.len())
        };
        let ((with, kept), (without, none)) = (play(true), play(false));
        assert_eq!(with, without);
        assert!(kept > 0 && none == 0, "{kept} {none}");
    }

    #[test]
    fn a_doors_line_names_the_door_the_man_and_his_kind() {
        let mut sim = room(&[]);
        sim.npcs.push(crate::sim::characters::Npc::default());
        let n = |by| crate::sim::doornote::DoorNote { t: 1.0, door: 0, by, action: "open", before: "shut" };
        let note = crate::sim::doornote::tally_note(&sim, 0, &n(DoorBy::Slot(0)));
        assert_eq!((note.event, note.name.as_str(), note.by.as_str(), note.what.as_str(), note.fields.as_str(), note.periodic, note.counts),
            ("door", "d", "player p0", "open", "\"action\":\"open\",\"before\":\"shut\"", false, true));
        assert_eq!(crate::sim::doornote::tally_note(&sim, 3, &n(DoorBy::Slot(0))).by, "operative p0");
        assert_eq!(crate::sim::doornote::tally_note(&sim, 0, &n(DoorBy::Npc(0))).by, "hostage n0");
        assert_eq!(crate::sim::doornote::tally_note(&sim, 0, &n(DoorBy::Blast(None))).by, "blast");
    }

    // Charges set and fired as the original's are (`Sim::charge_rules`)

    /// `room` with the door's leaf in the world too, so a ray meets it: from x -50 to 50, 0 to 200 high, 10 thick about z -250,
    /// its face 95 ahead of the player
    fn walled(items: &[(Rc<ItemDef>, u32)]) -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::floor_with_moving_door(0.0, 2000.0, &[], ([-50.0, 0.0, -255.0], [50.0, 200.0, -245.0]), Motion::Swing { angle: std::f32::consts::FRAC_PI_2 });
        let doors: Vec<Door> = world.doors().cloned().collect();
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim.give_items(0, items);
        sim.god = true;
        sim.door_states = vec![DoorState::default(); doors.len()];
        sim.doors = doors;
        sim.door_breaking = vec![crate::door::Breaking { half_thin: 5.0, ..Default::default() }];
        sim.charge_rules = true;
        sim.players[0].demolitions = 100.0;
        // Past the mission's first five seconds
        sim.time = 10.0;
        sim
    }

    fn take(sim: &mut Sim, kind: ChargeKind) {
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(kind));
    }

    fn left(sim: &Sim, kind: ChargeKind) -> u32 {
        sim.gadgets.loadout_of(0).unwrap().count(ItemKind::Charge(kind))
    }

    fn placed_kinds(sim: &Sim) -> Vec<ChargeKind> {
        sim.gadgets.placed.iter().map(|c| c.kind).collect()
    }

    /// Lets go of fire, then holds it
    fn again(sim: &mut Sim, seconds: f32) -> Vec<Event> {
        let mut ev = run(sim, false, 0.1);
        ev.extend(run(sim, true, seconds));
        ev
    }

    /// Whether a press of the use key from `feet`, looking along +z, moves the door of `sim`
    fn press_moves(sim: &mut Sim, feet: V3) -> bool {
        sim.players[0].player.pos = feet;
        let was = sim.door_states[0].opening;
        let mut ev = Vec::new();
        sim.use_door(0, [0.0, 0.0, -1.0], &mut ev);
        sim.door_states[0].opening != was
    }

    #[test]
    fn the_use_key_reaches_a_door_within_125_of_the_eye_and_no_farther() {
        assert!(press_moves(&mut walled(&[]), [0.0, 0.0, -350.0]), "100 ahead of its middle, 65 below the eye or less");
        assert!(!press_moves(&mut walled(&[]), [0.0, 0.0, -400.0]), "150 off");
        let mut older = walled(&[]);
        older.charge_rules = false;
        assert!(press_moves(&mut older, [0.0, 0.0, -400.0]), "an older recording reaches it");
    }

    #[test]
    fn someone_in_between_hides_an_object_from_the_use_key_and_never_a_door() {
        let mut sim = walled(&[]);
        sim.mission_objects = true;
        sim.add_player([0.0, 0.0, -300.0]);
        assert!(press_moves(&mut sim, [0.0, 0.0, -350.0]));
        let (eye, look) = (sim.eye(0), [0.0, 0.0, 1.0]);
        sim.gadgets.objects = vec![bomb([0.0, eye[1] - 20.0, -262.0])];
        assert_eq!(sim.use_target(Some(0), eye, look), None);
        sim.players[1].player.pos = [300.0, 0.0, -300.0];
        assert_eq!(sim.use_target(Some(0), eye, look), Some(UseTarget::Object(0)));
    }

    #[test]
    fn a_door_jammed_by_the_mission_is_no_use_target() {
        let mut sim = walled(&[]);
        sim.locked_doors = true;
        sim.gadgets.jammed.push(0);
        sim.players[0].player.pos = [0.0, 0.0, -350.0];
        assert_eq!(sim.use_target(Some(0), sim.eye(0), [0.0, 0.0, 1.0]), None);
    }

    #[test]
    fn a_leaf_sealed_for_good_is_no_use_target() {
        let mut sim = walled(&[]);
        sim.portal_lines = true;
        sim.players[0].player.pos = [0.0, 0.0, -350.0];
        assert_eq!(sim.use_target(Some(0), sim.eye(0), [0.0, 0.0, 1.0]), Some(UseTarget::Door(0)));
        sim.doors[0].name = "12_adoorsealed01".into();
        assert!(sim.door_sealed(0));
        assert_eq!(sim.use_target(Some(0), sim.eye(0), [0.0, 0.0, 1.0]), None);
    }

    #[test]
    fn a_kit_held_on_past_a_finished_job_starts_no_other_until_fire_is_let_go() {
        let mut sim = walled(&[item(DEMO, 1)]);
        sim.mission_objects = true;
        sim.players[0].player.pos = [0.0, 0.0, -350.0];
        let at = sim.eye(0)[1];
        sim.gadgets.objects = vec![bomb([0.0, at, -290.0]), bomb([20.0, at, -280.0])];
        sim.gadgets.loadout(0).select_kind(ItemKind::DemolitionsKit);
        run(&mut sim, true, 6.5);
        assert!(sim.gadgets.objects[0].done && sim.gadgets.hold_of(0).is_none(), "{:?}", sim.gadgets.hold_of(0));
        run(&mut sim, true, 7.0);
        assert!(!sim.gadgets.objects[1].done, "still held from the first");
        again(&mut sim, 6.5);
        assert!(sim.gadgets.objects[1].done);
    }

    #[test]
    fn the_nearest_of_door_and_object_is_the_use_keys_and_a_hidden_nearest_leaves_none() {
        let mut sim = walled(&[]);
        sim.mission_objects = true;
        sim.players[0].player.pos = [0.0, 0.0, -350.0];
        let (eye, look) = (sim.eye(0), [0.0, 0.0, 1.0]);
        assert_eq!(sim.use_target(Some(0), eye, look), Some(UseTarget::Door(0)));
        sim.gadgets.objects = vec![bomb([30.0, eye[1], -290.0])];
        assert_eq!(sim.use_target(Some(0), eye, look), Some(UseTarget::Object(0)), "nearer than the door's middle");
        sim.gadgets.objects[0].done = true;
        assert_eq!(sim.use_target(Some(0), eye, look), Some(UseTarget::Door(0)), "done, it no longer counts");
        // Just behind the leaf and level with the eye it is nearer than the leaf's middle, and the leaf hides it
        sim.gadgets.objects = vec![bomb([0.0, eye[1], -240.0])];
        let (door, object) = (dist3(eye, sim.doors[0].center(0.0)), dist3(eye, [0.0, eye[1], -240.0]));
        if object < door {
            assert_eq!(sim.use_target(Some(0), eye, look), None);
        } else {
            sim.players[0].player.pos[1] = 60.0;
            let eye = sim.eye(0);
            sim.gadgets.objects = vec![bomb([0.0, eye[1], -240.0])];
            assert!(dist3(eye, [0.0, eye[1], -240.0]) < dist3(eye, sim.doors[0].center(0.0)));
            assert_eq!(sim.use_target(Some(0), eye, look), None);
        }
    }

    const MINE: &str = "ST_EQP_PROXIMITY_MINE\n\"Proximity Mine\"\n\"Remote Charge\"\n20\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"claymore.qob\"\n\"claymore\"";

    #[test]
    fn a_record_has_one_device_out_and_fire_with_it_in_hand_sets_off_that_one_alone() {
        let mut sim = walled(&[item(C4, 2), item(BREACH, 2)]);
        take(&mut sim, ChargeKind::C4);
        run(&mut sim, true, 1.2);
        assert_eq!(placed_kinds(&sim), [ChargeKind::C4]);
        take(&mut sim, ChargeKind::Breaching);
        again(&mut sim, 4.2);
        assert_eq!(placed_kinds(&sim), [ChargeKind::C4, ChargeKind::Breaching], "another record sets its own");
        take(&mut sim, ChargeKind::C4);
        again(&mut sim, 0.1);
        assert_eq!(placed_kinds(&sim), [ChargeKind::Breaching], "the C4 alone");
    }

    #[test]
    fn fire_must_be_let_go_between_sets_and_fires_and_letting_go_drops_the_time_held() {
        let mut sim = walled(&[item(MINE, 3)]);
        take(&mut sim, ChargeKind::Proximity);
        run(&mut sim, true, 3.5);
        assert_eq!(sim.gadgets.placed.len(), 1, "held on: no second one");
        // Not to go off under him meanwhile
        sim.gadgets.placed[0].set_at = f32::INFINITY;
        again(&mut sim, 1.2);
        assert_eq!(sim.gadgets.placed.len(), 2, "let go and held again");
        again(&mut sim, 0.6);
        again(&mut sim, 0.6);
        assert_eq!(sim.gadgets.placed.len(), 2, "two halves are not a whole");
        let mut sim = walled(&[item(BREACH, 1)]);
        take(&mut sim, ChargeKind::Breaching);
        run(&mut sim, true, 4.2);
        run(&mut sim, true, 1.0);
        assert_eq!(sim.gadgets.placed.len(), 1, "held on: not set off");
        again(&mut sim, 0.1);
        assert!(sim.gadgets.placed.is_empty(), "a new press sets it off");
    }

    #[test]
    fn c4_and_claymores_wait_four_seconds_between_fires_and_a_breaching_charge_does_not() {
        let mut sim = walled(&[item(C4, 3)]);
        sim.time = 0.0;
        take(&mut sim, ChargeKind::C4);
        run(&mut sim, true, 1.2);
        again(&mut sim, 0.1);
        assert_eq!(sim.gadgets.placed.len(), 1, "the mission is not 5 seconds old");
        sim.time = 5.1;
        again(&mut sim, 0.1);
        assert!(sim.gadgets.placed.is_empty());
        again(&mut sim, 1.2);
        again(&mut sim, 0.1);
        assert_eq!(sim.gadgets.placed.len(), 1, "within 4 seconds of the last fire");
        run(&mut sim, false, 3.0);
        again(&mut sim, 0.1);
        assert!(sim.gadgets.placed.is_empty());
        let mut sim = walled(&[item(BREACH, 1)]);
        sim.time = 0.0;
        take(&mut sim, ChargeKind::Breaching);
        run(&mut sim, true, 4.1);
        again(&mut sim, 0.1);
        assert!(sim.gadgets.placed.is_empty(), "a breaching charge has no wait");
    }

    const REMOTE: &str = "ST_EQP_SA_HBSENSOR\n\"RemoteHeartbeatSensor\"\n\"DropItem\"\n10\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"remhbsensor.sob\"";
    const JAMMER: &str = "ST_EQP_SA_HBSENSOR_JAMMER\n\"RemoteHeartbeatSensorJammer\"\n\"DropItem\"\n10\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"remhbjammer.sob\"";
    const DECOY: &str = "ST_EQP_FALSE_HBPUCK\n\"RemoteFakeHeartbeatPuck\"\n\"DropItem\"\n10\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"none\"\n\"hbpuck.sob\"";

    #[test]
    fn fire_held_puts_a_remote_sensor_a_jammer_or_a_decoy_on_the_floor_and_uses_one_up() {
        for (text, kind, model, action) in [(REMOTE, DropKind::Sensor, "remhbsensor.sob", ActionId::Sensor), (JAMMER, DropKind::Jammer, "remhbjammer.sob", ActionId::Jammer), (DECOY, DropKind::Decoy, "hbpuck.sob", ActionId::Decoy)] {
            let mut sim = walled(&[item(text, 2)]);
            sim.gadgets.loadout(0).select_kind(ItemKind::Drop);
            run(&mut sim, true, 0.9);
            assert!(sim.gadgets.pucks.is_empty(), "not a second yet");
            assert_eq!(sim.action_bar(0).map(|b| b.id), Some(action));
            run(&mut sim, true, 0.3);
            let p = &sim.gadgets.pucks[0];
            assert_eq!((p.kind, p.model.as_deref(), p.by), (kind, Some(model), 0));
            assert!(p.pos[1].abs() < 1.0 && p.normal[1] > 0.99, "on the floor: {p:?}");
            assert_eq!(sim.gadgets.loadout_of(0).unwrap().count(ItemKind::Drop), 1, "used up at once");
            run(&mut sim, true, 3.0);
            assert_eq!(sim.gadgets.pucks.len(), 1, "held on: no second one");
            again(&mut sim, 1.2);
            assert_eq!(sim.gadgets.pucks.len(), 2);
            assert_eq!(sim.gadgets.loadout_of(0).unwrap().count(ItemKind::Drop), 0);
            // It stays, and nothing sets it off
            again(&mut sim, 5.0);
            assert_eq!(sim.gadgets.pucks.len(), 2);
        }
    }

    #[test]
    fn letting_go_or_the_older_rules_put_no_remote_device_down() {
        let mut sim = walled(&[item(REMOTE, 1)]);
        sim.gadgets.loadout(0).select_kind(ItemKind::Drop);
        run(&mut sim, true, 0.6);
        again(&mut sim, 0.6);
        assert!(sim.gadgets.pucks.is_empty(), "two halves are not a whole");
        sim.charge_rules = false;
        run(&mut sim, true, 3.0);
        assert!(sim.gadgets.pucks.is_empty(), "an older recording");
    }

    #[test]
    fn a_jammer_or_a_decoy_put_down_senses_nobody() {
        let mut sim = room(&[]);
        widen(&mut sim);
        sim.npcs = vec![person([0.0, 0.0, 2650.0], true)];
        sim.gadgets.pucks.push(crate::gadget::Puck::sensor([0.0, 0.0, 2150.0], 0));
        assert_eq!(sim.sensed(0), vec![0]);
        for kind in [DropKind::Jammer, DropKind::Decoy] {
            sim.gadgets.pucks[0].kind = kind;
            assert!(sim.sensed(0).is_empty(), "{kind:?}");
        }
    }

    /// Where a device's model's +y and +z point
    fn stands(p: &crate::gadget::Puck) -> (V3, V3) {
        let m = crate::gadget::turned_matrix([0.0; 3], p.turn());
        ([m[4], m[5], m[6]], [m[8], m[9], m[10]])
    }

    #[test]
    fn a_remote_device_put_down_stands_upright_with_its_front_where_the_man_looks() {
        // The man looks down at the floor, turned: straight on, askew, and back along -z
        for yaw in [0.0f32, 0.7, std::f32::consts::PI, -2.3] {
            for fall_rule in [true, false] {
                let mut sim = walled(&[item(DECOY, 1)]);
                sim.objects_fall = fall_rule;
                sim.players[0].look = (crate::sim::quantize(yaw.to_degrees()), crate::sim::quantize(-35.0));
                sim.gadgets.loadout(0).select_kind(ItemKind::Drop);
                run(&mut sim, true, 1.3);
                let look = sim.gaze(0);
                let flat = unit3([look[0], 0.0, look[2]]);
                let p = &sim.gadgets.pucks[0];
                assert!(p.pos[1].abs() < 1e-3, "on the floor, with no lift: {p:?}");
                let (up, front) = stands(p);
                let (want_up, want_front) = if fall_rule { ([0.0, 1.0, 0.0], flat) } else { ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]) };
                assert!(dist3(up, want_up) < 1e-3 && dist3(front, want_front) < 1e-3, "yaw {yaw} rule {fall_rule}: up {up:?} front {front:?}");
            }
        }
    }

    #[test]
    fn on_a_slope_a_devices_front_lies_in_the_slope_and_with_no_way_left_it_is_the_worlds_z() {
        let normal = [0.0, 0.8, 0.6];
        let v = crate::gadget::device_way([0.6, 0.0, 0.8], normal);
        assert!((v[0] * normal[0] + v[1] * normal[1] + v[2] * normal[2]).abs() < 1e-3 && (dist3(v, [0.0; 3]) - 1.0).abs() < 1e-3, "{v:?}");
        assert!(v[0] > 0.0, "{v:?}");
        assert_eq!(crate::gadget::device_way([0.0, -1.0, 0.0], [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
    }

    /// A device of `kind` put down now at `pos` by the player
    fn put(sim: &mut Sim, kind: ChargeKind, pos: V3) {
        let set_at = sim.time;
        sim.gadgets.placed.push(Placed { kind, pos, facing: [0.0, 0.0, 1.0], normal: [0.0, 1.0, 0.0], door: None, by: 0, record: "claymore".to_string(), model: None, leaf: None, id: 0, set_at });
    }

    #[test]
    fn a_mine_goes_off_for_any_living_person_near_it_once_it_is_three_and_a_half_seconds_old() {
        let mut sim = walled(&[]);
        // The man who put it down counts as any other
        put(&mut sim, ChargeKind::Proximity, [0.0, 0.0, -450.0]);
        run(&mut sim, false, 3.3);
        assert_eq!(sim.gadgets.placed.len(), 1, "not armed yet");
        run(&mut sim, false, 0.4);
        assert!(sim.gadgets.placed.is_empty(), "armed: it goes off");
        // 300 from him, in all three directions
        put(&mut sim, ChargeKind::Proximity, [0.0, 0.0, -652.0]);
        run(&mut sim, false, 4.0);
        assert_eq!(sim.gadgets.placed.len(), 1, "302 away");
        sim.gadgets.placed[0].pos[2] = -648.0;
        run(&mut sim, false, 0.1);
        assert!(sim.gadgets.placed.is_empty(), "298 away");
        // The dead do not
        sim.players[0].respawn_at = Some(f32::INFINITY);
        put(&mut sim, ChargeKind::Proximity, [0.0, 0.0, -450.0]);
        run(&mut sim, false, 4.0);
        assert_eq!(sim.gadgets.placed.len(), 1, "a dead man");
    }

    /// However many men work a gadget in it
    #[test]
    fn one_mine_goes_off_in_a_tick() {
        let mut sim = walled(&[]);
        for x in [0.0, 40.0, 80.0] {
            put(&mut sim, ChargeKind::Proximity, [x, 0.0, -650.0]);
            sim.gadgets.placed.last_mut().unwrap().set_at = -10.0;
        }
        sim.players[0].player.pos = [0.0, 0.0, -450.0];
        sim.god = true;
        let mut ev = Vec::new();
        for left in [2, 1, 0] {
            sim.gadget_tick(0, false, TICK, &mut ev);
            sim.gadget_tick(0, false, TICK, &mut ev);
            sim.tick(&[Input::default()], TICK);
            assert_eq!(sim.gadgets.placed.len(), left);
        }
    }

    #[test]
    fn a_mine_needs_a_clear_line_from_the_mans_eyes_and_a_claymore_never_goes_off_by_itself() {
        let mut sim = walled(&[]);
        // The leaf at -250 is between them
        put(&mut sim, ChargeKind::Proximity, [0.0, 0.0, -180.0]);
        run(&mut sim, false, 5.0);
        assert_eq!(sim.gadgets.placed.len(), 1, "behind the leaf");
        sim.players[0].player.pos = [0.0, 0.0, -100.0];
        run(&mut sim, false, 0.1);
        assert!(sim.gadgets.placed.is_empty(), "on its side");
        put(&mut sim, ChargeKind::Claymore, [0.0, 0.0, -180.0]);
        let mut man = Npc::default();
        man.pos = [0.0, 0.0, 60.0];
        sim.npcs.push(man);
        run(&mut sim, false, 5.0);
        assert_eq!(sim.gadgets.placed.len(), 1);
    }

    #[test]
    fn a_mine_is_never_set_off_by_hand() {
        let mut sim = walled(&[item(MINE, 1)]);
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Proximity));
        run(&mut sim, true, 1.2);
        // Not to go off under him meanwhile
        sim.gadgets.placed[0].set_at = f32::INFINITY;
        take(&mut sim, ChargeKind::Proximity);
        run(&mut sim, false, 6.0);
        again(&mut sim, 0.1);
        let mut ev = Vec::new();
        assert_eq!(sim.detonate(0, &mut ev), 0);
        assert_eq!(sim.gadgets.placed.len(), 1);
    }

    #[test]
    fn the_count_drops_when_the_device_goes_off_and_a_mines_when_it_is_set() {
        let mut sim = walled(&[item(C4, 2), item(MINE, 2)]);
        take(&mut sim, ChargeKind::C4);
        run(&mut sim, true, 1.2);
        assert_eq!(left(&sim, ChargeKind::C4), 2, "set, not yet gone off");
        // Set off by something else than its owner
        let mut ev = Vec::new();
        sim.set_off(0, &mut ev);
        assert_eq!(left(&sim, ChargeKind::C4), 1);
        take(&mut sim, ChargeKind::Proximity);
        let ev = again(&mut sim, 1.2);
        assert_eq!(left(&sim, ChargeKind::Proximity), 1, "a mine's at once");
        assert!(ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "C_pmine.wav")), "{ev:?}");
        let mut ev = Vec::new();
        sim.set_off(0, &mut ev);
        assert_eq!(left(&sim, ChargeKind::Proximity), 1, "not twice");
    }

    #[test]
    fn a_breaching_charge_needs_the_door_within_125_and_a_tick_off_it_clears_nothing() {
        for (z, sets) in [(-385.0, false), (-375.0, true)] {
            let mut sim = walled(&[item(BREACH, 1)]);
            sim.players[0].player.pos[2] = z;
            take(&mut sim, ChargeKind::Breaching);
            run(&mut sim, true, 4.5);
            assert_eq!(!sim.gadgets.placed.is_empty(), sets, "at {z}");
        }
        let mut sim = walled(&[item(BREACH, 1)]);
        take(&mut sim, ChargeKind::Breaching);
        run(&mut sim, true, 2.0);
        sim.players[0].player.pos[0] = 500.0;
        run(&mut sim, true, 3.0);
        assert!(sim.gadgets.placed.is_empty(), "no time passes off the door");
        sim.players[0].player.pos[0] = 0.0;
        run(&mut sim, true, 2.1);
        assert_eq!(sim.gadgets.placed.len(), 1, "what was held before counts");
    }

    #[test]
    fn a_breaching_charge_takes_four_seconds_over_the_demolitions_skill() {
        for (skill, seconds) in [(100.0, 4.0), (50.0, 8.0)] {
            let mut sim = walled(&[item(BREACH, 1)]);
            sim.players[0].demolitions = skill;
            take(&mut sim, ChargeKind::Breaching);
            run(&mut sim, true, seconds * 0.5);
            let bar = sim.action_bar(0).unwrap();
            assert!((bar.fill - 0.5).abs() < 0.02, "{skill}: {}", bar.fill);
            run(&mut sim, true, seconds * 0.5 - 0.1);
            assert!(sim.gadgets.placed.is_empty(), "{skill}: early");
            run(&mut sim, true, 0.2);
            assert_eq!(sim.gadgets.placed.len(), 1, "{skill}");
        }
    }

    #[test]
    fn a_breaching_charge_sits_past_half_the_leaf_on_the_side_looked_from_and_goes_with_it() {
        let mut sim = walled(&[item(BREACH, 1)]);
        take(&mut sim, ChargeKind::Breaching);
        run(&mut sim, true, 4.1);
        let was = sim.gadgets.placed[0].clone();
        assert!(dist3(was.pos, [0.0, 100.0, -258.0]) < 1e-3 && dist3(was.normal, [0.0, 0.0, -1.0]) < 1e-3, "{was:?}");
        // With doors that take no damage too
        assert!(!sim.door_destroyed && was.leaf.is_some());
        sim.door_states[0].head(true);
        run(&mut sim, false, 1.5);
        let (off, turned) = off_its_leaf(&sim, &was);
        assert!(off < 0.1 && turned < 0.01 && dist3(sim.gadgets.placed[0].pos, was.pos) > 50.0, "{off} {turned}");
    }

    #[test]
    fn a_man_in_a_fall_or_landing_from_one_works_no_gadget() {
        let held = |sim: &mut Sim| sim.players[0].plunge.landed = Some((sim.time, sim.time + 100.0));
        let mut sim = walled(&[item(C4, 1)]);
        take(&mut sim, ChargeKind::C4);
        held(&mut sim);
        run(&mut sim, true, 1.2);
        assert!(sim.gadgets.placed.is_empty() && sim.gadgets.hold_of(0).is_none(), "set down in a landing");
        // The keys that go round the tick's input are refused too
        sim.put_puck(0);
        assert!(sim.gadgets.pucks.is_empty());
        sim.put_away_gadget(0);
        assert!(sim.gadgets.in_hand(0));
        sim.players[0].plunge.landed = None;
        run(&mut sim, true, 1.2);
        assert_eq!(sim.gadgets.placed.len(), 1);
        run(&mut sim, false, 2.0);
        held(&mut sim);
        assert_eq!(sim.detonate(0, &mut Vec::new()), 0);
        assert_eq!(sim.gadgets.placed.len(), 1);
    }

    #[test]
    fn c4_goes_on_the_ground_30_ahead_wherever_he_looks() {
        let mut sim = walled(&[item(C4, 1)]);
        take(&mut sim, ChargeKind::C4);
        sim.players[0].look.1 = crate::sim::quantize(20.0);
        run(&mut sim, true, 1.2);
        let c = sim.gadgets.placed[0].clone();
        assert!(dist3(c.pos, [0.0, 0.0, -320.0]) < 0.5, "{:?}", c.pos);
        assert!(dist3(c.normal, [0.0, 1.0, 0.0]) < 1e-3);
        // Its forward is his look along the face
        assert!(dist3(c.facing, [0.0, 0.0, 1.0]) < 1e-3, "{:?}", c.facing);
        // Nothing under him within 250: nothing is set and no time is held
        let mut sim = walled(&[item(C4, 1)]);
        take(&mut sim, ChargeKind::C4);
        sim.players[0].player.pos[1] = 100.0;
        let mut ev = Vec::new();
        for _ in 0..(3.0 / TICK) as usize {
            sim.gadget_tick(0, true, TICK, &mut ev);
        }
        assert!(sim.gadgets.placed.is_empty() && sim.gadgets.hold_of(0).is_none());
    }

    #[test]
    fn a_face_takes_a_charge_by_its_slope_or_its_ground_flag() {
        assert!(gadget::ground_holds(1.0, false) && gadget::ground_holds(0.775398, false));
        assert!(!gadget::ground_holds(0.7753, false) && !gadget::ground_holds(0.0, false));
        assert!(gadget::ground_holds(0.2, true));
    }

    #[test]
    fn a_charge_on_the_ground_takes_a_second_without_the_motion_and_its_length_with_it() {
        let mut sim = walled(&[item(C4, 1)]);
        take(&mut sim, ChargeKind::C4);
        run(&mut sim, true, 0.9);
        assert!(sim.gadgets.placed.is_empty());
        run(&mut sim, true, 0.2);
        assert_eq!(sim.gadgets.placed.len(), 1);
        let Some(chars) = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let frames = chars.player.set_charge.as_ref().expect("tac_dn").frames as f32;
        let seconds = frames * 0.03;
        let mut sim = walled(&[item(C4, 1)]);
        sim.characters = Some(chars);
        take(&mut sim, ChargeKind::C4);
        assert!(sim.setting_motion(0).is_none());
        run(&mut sim, true, seconds * 0.5);
        let (motion, frame) = sim.setting_motion(0).expect("he plays it");
        assert_eq!(motion.name, "tac_dn");
        assert!((frame - frames * 0.5).abs() <= 2.0, "{frame} of {frames}");
        assert!((sim.action_bar(0).unwrap().fill - 0.5).abs() < 0.05);
        run(&mut sim, true, seconds * 0.5 - 0.1);
        assert!(sim.gadgets.placed.is_empty(), "early");
        run(&mut sim, true, 0.2);
        assert_eq!(sim.gadgets.placed.len(), 1);
        assert!(sim.setting_motion(0).is_none());
    }

    #[test]
    fn the_detonate_key_is_a_press_of_fire_with_the_charge_in_hand() {
        let mut sim = walled(&[item(C4, 1), item(BREACH, 1)]);
        take(&mut sim, ChargeKind::C4);
        run(&mut sim, true, 1.2);
        take(&mut sim, ChargeKind::Breaching);
        again(&mut sim, 4.2);
        run(&mut sim, false, 0.1);
        let mut ev = Vec::new();
        sim.put_away_gadget(0);
        assert_eq!(sim.detonate(0, &mut ev), 0, "nothing in hand");
        assert_eq!(sim.gadgets.placed.len(), 2);
        take(&mut sim, ChargeKind::Breaching);
        assert_eq!(sim.detonate(0, &mut ev), 1);
        assert_eq!(placed_kinds(&sim), [ChargeKind::C4]);
    }

    #[test]
    fn an_ai_man_and_the_players_set_and_fire_alike() {
        let results: Vec<(Vec<Placed>, u32)> = [false, true].into_iter().map(|ai| {
            let mut sim = walled(&[item(BREACH, 2)]);
            sim.players[0].ai_played = ai;
            take(&mut sim, ChargeKind::Breaching);
            run(&mut sim, true, 4.1);
            let placed = sim.gadgets.placed.clone();
            again(&mut sim, 0.1);
            assert!(sim.gadgets.placed.is_empty(), "ai {ai}");
            (placed, left(&sim, ChargeKind::Breaching))
        }).collect();
        assert_eq!(results[0], results[1]);
        assert_eq!(results[0].0.len(), 1);
    }
}
