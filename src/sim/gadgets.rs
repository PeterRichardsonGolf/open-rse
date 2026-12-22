//! The kit's gadgets in play (the rules are in `crate::gadget`): taking an item out, the timed
//! action on an object or a door, putting a charge down and setting it off, the heartbeat
//! sensor's blips. The client calls `gadget_tick` once a tick with the fire button, as a gadget
//! in hand takes the place of the gun, and reads `gadgets.events` for what was done.
//!
//! A single-player feature: it is not in the checksum and not on the wire.

use super::*;
use crate::equipment::{ChargeKind, ItemDef, ItemKind};
use crate::action_bar::{ActionBar, ActionId};
use crate::gadget::{self, Blip, GadgetEvent, Hold, Placed, Target};

/// Eye-to-door-origin distance (units) that cancels a player's lockpick while moving
const PICK_CANCEL_DIST: f32 = 350.0;
/// Flat look-angle offset (radians) that cancels a player's lockpick while standing still
const PICK_CANCEL_ANGLE: f32 = 1.0;
/// Maximum 3D eye-to-object distance (units) to work a mission objective object
pub const OBJECT_USE_REACH: f32 = 125.0;
/// Maximum flat look-angle offset (radians) either way to work a mission objective object
pub const OBJECT_USE_ANGLE: f32 = 0.78707;
/// Maximum random delay (seconds) before a Switch-triggered Disarm Bomb detonates
const SWITCH_BOMB_MAX: f32 = 5.0;

/// How far a placed charge sits off the surface it is on, so that it is in the air of the room
const OFF_SURFACE: f32 = 4.0;
const UNLOCK_NOTICE: f32 = 1.5;

/// How far all round a heartbeat sensor finds people, in map units (a distance the original fixes)
pub const SENSE_RANGE: f32 = 1000.0;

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
        let Some(p) = self.players.get_mut(slot) else { return false };
        if p.throw.is_none() {
            p.equipped_grenade = false;
        }
        self.gadgets.set_hold(slot, None);
        self.gadgets.loadout(slot).select_next()
    }

    /// The gun's or the grenade's key: the gadget goes away
    pub fn put_away_gadget(&mut self, slot: usize) {
        if self.gadgets.in_hand(slot) {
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
                self.gadgets.loadout(slot).give_back(crate::equipment::ItemKind::Charge(c.kind));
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

    /// Locks the door ahead, which a lockpick then opens
    pub fn lock_door_ahead(&mut self, slot: usize) -> Option<usize> {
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

    /// The other leaves sharing a double door's doorway with door `i`
    pub fn linked_leaves(&self, i: usize) -> Vec<usize> {
        let Some(portal) = self.doors.get(i).and_then(|d| d.portal) else { return Vec::new() };
        (0..self.doors.len()).filter(|&k| k != i && self.doors[k].portal == Some(portal)).collect()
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

    /// Nearest active, undone mission objective object within 125 units (3D) and 0.78707 rad flat
    /// of `(eye, look)` with a clear line of sight
    pub(super) fn object_ahead(&self, eye: V3, look: V3) -> Option<(usize, f32)> {
        let look_len = look[0].hypot(look[2]);
        let mut best: Option<(usize, f32)> = None;
        for (i, o) in self.gadgets.objects.iter().enumerate() {
            if !o.active || o.done {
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
            if dist > 1e-4 {
                let dir = [(o.pos[0] - eye[0]) / dist, (o.pos[1] - eye[1]) / dist, (o.pos[2] - eye[2]) / dist];
                if self.world.raycast_hit(eye, dir, dist).is_some_and(|h| h.dist < dist - 1.0) {
                    continue;
                }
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
        self.gadgets.set_hold(slot, Some(Hold { target: Target::Lock(door), elapsed: 0.0, duration }));
        if let Some(p) = self.players.get_mut(slot) {
            p.use_holding = from_use;
        }
        if self.door_sounds {
            self.play_door_sound(door, crate::door::LOCKED_SOUND.to_string(), SoundBy::Player(slot), ev);
        }
    }

    /// Begins working active mission objective object `oi` for `slot` (Switch finishes at once)
    pub(super) fn start_object_work(&mut self, slot: usize, oi: usize, from_use: bool, ev: &mut Vec<Event>) {
        let Some(o) = self.gadgets.objects.get(oi).filter(|o| o.active && !o.done) else { return };
        let (demo, elec) = self.players.get(slot).map_or((crate::actor::DEFAULT_SKILL, crate::actor::DEFAULT_SKILL), |p| (p.demolitions, p.electronics));
        let has_demo = self.gadgets.loadout_of(slot).is_some_and(|l| l.count(ItemKind::DemolitionsKit) > 0);
        let has_elec = self.gadgets.loadout_of(slot).is_some_and(|l| l.count(ItemKind::ElectronicsKit) > 0);
        let duration = o.work_seconds(demo, elec, has_demo, has_elec);
        if duration <= 0.0 {
            self.finish_object_work(slot, oi, ev);
            return;
        }
        self.gadgets.set_hold(slot, Some(Hold { target: Target::Object(oi), elapsed: 0.0, duration }));
        if let Some(p) = self.players.get_mut(slot) {
            p.use_holding = from_use;
        }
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
        let pt = d.origin;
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
                if !held || !self.gadgets.objects.get(oi).is_some_and(|o| o.active && !o.done) {
                    self.gadgets.set_hold(slot, None);
                    return false;
                }
                let mut hold = self.gadgets.hold_of(slot).cloned().unwrap();
                if hold.advance(dt) {
                    self.gadgets.set_hold(slot, None);
                    self.finish_object_work(slot, oi, ev);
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
    /// and notifies victory conditions
    fn finish_object_work(&mut self, slot: usize, oi: usize, ev: &mut Vec<Event>) {
        let now = self.time;
        let (object, action, text, linked, done_sound, pos) = {
            let o = &mut self.gadgets.objects[oi];
            o.done = true;
            (o.name.clone(), o.action.clone(), o.done_text(), o.linked.clone(), o.done_sound.clone(), o.pos)
        };
        let is_switch = action.eq_ignore_ascii_case("switch");
        self.gadgets.bar_done = Some((slot, ActionId::of_object(&action), now));
        ev.push(Event::Log(format!("t={now:.2} {action}: {object} done by player {slot}")));
        self.objective_event(&object);
        for other in linked {
            let mut scheduled_bomb = false;
            let mut activated_obj = false;
            for target in self.gadgets.objects.iter_mut().filter(|o| o.name.eq_ignore_ascii_case(&other)) {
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
            if !scheduled_bomb && !activated_obj {
                self.objective_event(&other);
            }
        }
        if let Some(sound) = done_sound {
            ev.push(Event::Sound { name: sound, at: Some(pos), gain: 1.0, by: Some(SoundBy::Player(slot)) });
        }
        self.gadgets.events.push(GadgetEvent::ObjectDone { object, action, by: slot });
        self.announce(slot, text, 2.0);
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
            for o in self.gadgets.objects.iter_mut().filter(|o| o.name.eq_ignore_ascii_case(&name)) {
                o.done = true;
            }
            ev.push(Event::Log(format!("t={now:.2} bomb {name} detonated by switch")));
            self.objective_event(&name);
            let by = Occupant { slot: usize::MAX, joined: 0 };
            self.blast(pos, by, None, "C4", None, ev);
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
            if !self.gadgets.jammed.contains(&d) && !self.gadgets.blown.contains(&d) {
                self.door_states[d].head(true);
                if self.door_sounds && let Some(name) = self.door_start_sound(d, true) {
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
        let targets: Vec<(V3, bool)> = self.npcs.iter().filter(|n| !n.health.is_dead()).map(|n| ([n.pos[0], n.floor, n.pos[2]], n.mind.is_some())).collect();
        gadget::blips(p.player.pos, [-s, c], [c, s], &targets, gadget::SENSOR_RANGE)
    }

    /// The characters (indices into `npcs`) the heartbeat sensors of `slot` find, which the map
    /// marks. Sensors: the one in the player's hand (a sensor carried while another item or the
    /// gun is out does not sense) and the remote ones the player put down. A living character
    /// within `SENSE_RANGE` of one, all round, is found, unless the room it is in is one the
    /// mission hides from sensors. Looked at afresh each time: nothing is remembered.
    ///
    /// The original also reaches farther in a narrow cone ahead of a sensor and lets a jammer
    /// hide people; neither is made until how they work is known, so neither is here.
    pub fn sensed(&self, slot: usize) -> Vec<usize> {
        let mut sources: Vec<V3> = self.gadgets.pucks.iter().filter(|p| p.by == slot).map(|p| p.pos).collect();
        if self.gadgets.loadout_of(slot).and_then(|l| l.kind()) == Some(ItemKind::HeartbeatSensor) {
            if let Some(p) = self.players.get(slot).filter(|p| p.active) {
                sources.push(p.player.pos);
            }
        }
        if sources.is_empty() {
            return Vec::new();
        }
        let reach = SENSE_RANGE * SENSE_RANGE;
        (0..self.npcs.len()).filter(|&i| {
            let n = &self.npcs[i];
            if n.health.is_dead() {
                return false;
            }
            let at = [n.pos[0], n.floor, n.pos[2]];
            if !sources.iter().any(|s| (0..3).map(|k| (s[k] - at[k]).powi(2)).sum::<f32>() < reach) {
                return false;
            }
            // Every room is sensed in unless the mission flags it: a character no room can be
            // found for is sensed
            self.level.rooms.locate([at[0], at[1] + 50.0, at[2]], None).is_none_or(|r| !self.gadgets.quiet_rooms.contains(&(r as u32)))
        }).collect()
    }

    /// Puts a remote heartbeat sensor down at the player's feet (for the lab command: the item's
    /// own way of being put down is not built)
    pub fn put_puck(&mut self, slot: usize) {
        if let Some(p) = self.players.get(slot) {
            self.gadgets.pucks.push(gadget::Puck { pos: p.player.pos, by: slot });
        }
    }

    /// Hides the room the player stands in from the heartbeat sensors, as a mission's room flags do
    pub fn quiet_room_here(&mut self, slot: usize) {
        let Some(p) = self.players.get(slot) else { return };
        let at = p.player.pos;
        if let Some(r) = self.level.rooms.locate([at[0], at[1] + 50.0, at[2]], None) {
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
                self.world.raycast_hit(self.eye(slot), self.gaze(slot), crate::reticle::RANGE_FINDER_LIMIT).map(|h| h.dist)
            } else {
                None
            },
        }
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
                    .filter(|(_, o)| !o.done && o.needs() == Some(kind) && near(o))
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
                    let n = self.doors[i].normal();
                    let n = if n[0] * back[0] + n[2] * back[2] < 0.0 { [-n[0], -n[1], -n[2]] } else { n };
                    // Out from the leaf's middle along its face, so a steep approach does not leave it in the leaf
                    ([c[0] + n[0] * OFF_SURFACE * 2.0, c[1] + n[1] * OFF_SURFACE * 2.0, c[2] + n[2] * OFF_SURFACE * 2.0], n, Some(i))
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

    /// One tick of the player's gadget: with the fire button held, a kit works on the object by
    /// them, a lockpick on the door ahead, a charge goes down where it is aimed; let go and the
    /// work is lost. Charges and mines put down are looked after too.
    pub fn gadget_tick(&mut self, slot: usize, fire: bool, dt: f32, ev: &mut Vec<Event>) {
        self.placed_update(ev);
        let alive = self.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none());
        let kind = self.gadgets.loadout_of(slot).and_then(|l| l.kind());
        if self.locked_doors || self.mission_objects {
            if self.players.get(slot).is_some_and(|p| p.use_holding) {
                return;
            }
            if self.locked_doors && kind == Some(ItemKind::LockpickKit) {
                if alive && fire {
                    if !self.is_picking(slot) {
                        if let Some(i) = self.door_ahead(slot).filter(|i| self.gadgets.locked.contains(i) && !self.gadgets.blown.contains(i)) {
                            self.start_lockpick_by(slot, i, false, ev);
                        }
                    }
                    let moving = self.players.get(slot).is_some_and(|p| p.moved_speed > 0.0);
                    self.advance_use_hold(slot, true, moving, dt, ev);
                } else if self.is_picking(slot) {
                    self.gadgets.set_hold(slot, None);
                }
                return;
            }
            if self.mission_objects && matches!(kind, Some(ItemKind::DemolitionsKit | ItemKind::ElectronicsKit)) {
                if alive && fire {
                    let cur_obj = matches!(self.gadgets.hold_of(slot), Some(Hold { target: Target::Object(_), .. }));
                    if !cur_obj {
                        let eye = self.eye(slot);
                        let look = self.gaze(slot);
                        if let Some((oi, _)) = self.object_ahead(eye, look) {
                            if self.gadgets.objects[oi].matching_kit() == kind {
                                self.start_object_work(slot, oi, false, ev);
                            }
                        }
                    }
                    let moving = self.players.get(slot).is_some_and(|p| p.moved_speed > 0.0);
                    self.advance_use_hold(slot, true, moving, dt, ev);
                } else if matches!(self.gadgets.hold_of(slot), Some(Hold { target: Target::Object(_), .. })) {
                    self.gadgets.set_hold(slot, None);
                }
                return;
            }
        }
        let aimed = if alive && fire { kind.and_then(|k| self.gadget_target(slot, k)) } else { None };
        let before = self.gadgets.hold_of(slot).cloned();
        let mut hold = match (aimed, before) {
            (None, _) => None,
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
        }
    }

    /// The player's own timed action for the action bar, the first of: a grenade wound up (its
    /// fill is the throw's power), a gadget's hold (lock, charge, an objective object), a reload,
    /// a climb over a ledge. None for a player who is out. Doors and ladders are not timed per
    /// player in this sim, so they show no bar.
    pub fn action_bar(&self, slot: usize) -> Option<ActionBar> {
        let p = self.players.get(slot).filter(|p| p.active && p.respawn_at.is_none())?;
        if let Some(from) = p.charge_from.filter(|_| p.equipped_grenade) {
            return Some(ActionBar { id: ActionId::of_grenade(&p.gear.def().name), fill: ((self.time - from) / crate::grenade::CHARGE_SECONDS).clamp(0.0, 1.0) });
        }
        if let Some(h) = self.gadgets.hold_of(slot) {
            return Some(ActionBar { id: self.hold_action(&h.target), fill: h.progress() });
        }
        if let Some(until) = p.reload_until {
            return Some(ActionBar { id: ActionId::Reload, fill: (1.0 - (until - self.time) / RELOAD_SECONDS).clamp(0.0, 1.0) });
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
        let mut linked: Vec<String> = Vec::new();
        for o in self.gadgets.objects.iter_mut().filter(|o| o.name.eq_ignore_ascii_case(name)) {
            o.done = true;
            linked.extend(o.linked.iter().cloned());
        }
        self.objective_event(name);
        for other in linked {
            for o in self.gadgets.objects.iter_mut().filter(|o| o.name.eq_ignore_ascii_case(&other)) {
                o.done = true;
            }
            ev.push(Event::Log(format!("t={now:.2} {name} acts on {other}")));
            self.objective_event(&other);
        }
    }

    /// The objects the terrorists have worked since the last look: each one is worked as an operative's is
    pub fn report_worked_objects(&mut self, ev: &mut Vec<Event>) {
        while self.tally.reported < self.tally.objects.len() {
            let name = self.tally.objects[self.tally.reported].0.clone();
            self.tally.reported += 1;
            self.object_worked(&name, ev);
        }
    }

    /// The work is done
    fn finish(&mut self, slot: usize, target: Target, ev: &mut Vec<Event>) {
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
                if self.door_sounds {
                    self.play_door_sound(door, crate::door::UNLOCK_SOUND.to_string(), SoundBy::Player(slot), ev);
                }
                ev.push(Event::Log(format!("t={now:.2} door {} unlocked by player {slot}", self.doors[door].name)));
                self.gadgets.events.push(GadgetEvent::DoorUnlocked { door, by: slot });
                self.announce(slot, "LOCK PICKED", UNLOCK_NOTICE);
            }
            Target::Place { kind, pos, facing, normal, door, record, model } => {
                self.gadgets.loadout(slot).spend();
                // Out of them, the gun comes back
                if self.gadgets.loadout_of(slot).and_then(|l| l.in_hand()).is_some_and(|i| i.left == 0) {
                    self.gadgets.loadout(slot).put_away();
                }
                self.gadgets.placed.push(Placed { kind, pos, facing, normal, door, by: slot, record, model });
                self.tally_count(slot, |m| &mut m.charges);
                ev.push(Event::Log(format!("t={now:.2} {kind:?} placed at ({:.0}, {:.0}, {:.0}) by player {slot}", pos[0], pos[1], pos[2])));
                self.gadgets.events.push(GadgetEvent::Placed { kind, pos, by: slot });
                self.announce(slot, "CHARGE PLACED", 1.5);
            }
        }
    }

    /// Mines and claymores go off at those who come in reach
    fn placed_update(&mut self, ev: &mut Vec<Event>) {
        if self.gadgets.placed.is_empty() {
            return;
        }
        let tripped: Vec<usize> = self.gadgets.placed.iter().enumerate()
            .filter(|(_, c)| self.npcs.iter().any(|n| !n.health.is_dead() && c.trips([n.pos[0], n.floor, n.pos[2]])))
            .map(|(i, _)| i).collect();
        for i in tripped.into_iter().rev() {
            self.set_off(i, ev);
        }
    }

    /// The remote's button: every charge `slot` has put down goes off
    pub fn detonate(&mut self, slot: usize, ev: &mut Vec<Event>) -> usize {
        let mine: Vec<usize> = self.gadgets.placed.iter().enumerate().filter(|(_, c)| c.by == slot).map(|(i, _)| i).collect();
        for &i in mine.iter().rev() {
            self.set_off(i, ev);
        }
        if mine.is_empty() {
            self.announce(slot, "NOTHING TO DETONATE", 1.0);
        }
        mine.len()
    }

    /// A placed charge goes off: its explosion class from `ecm.txt` at its place, and a breaching
    /// charge on a door blows the door open
    fn set_off(&mut self, index: usize, ev: &mut Vec<Event>) {
        let c = self.gadgets.placed.remove(index);
        let by = Occupant { slot: c.by, joined: self.players.get(c.by).map_or(0, |p| p.joined) };
        let side = self.players.get(c.by).and_then(|p| p.side);
        if let Some(i) = c.door {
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
        self.blast(c.pos, by, side, &c.record, None, ev);
        self.gadgets.events.push(GadgetEvent::Detonated { kind: c.kind, pos: c.pos, door: c.door });
    }

    /// A door is blown open and stays open (a jammed door takes no damage and stays shut)
    pub(super) fn blow_door(&mut self, i: usize) {
        if self.locked_doors && self.gadgets.jammed.contains(&i) {
            return;
        }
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
    use super::*;
    use crate::collision::Params;
    use crate::door::Motion;
    use crate::equipment::parse_item;
    use crate::gadget::{MissionObject, parse_objects};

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

    fn bomb(at: V3) -> MissionObject {
        MissionObject { action: "Disarm Bomb".into(), name: "bomb".into(), model: "b.mso".into(), pos: at, turn: [0.0, 0.0, 0.0, 1.0], linked: vec![], done: false, minimum: None, skill: Some(crate::mission::MsoSkill::Demolitions), active: true, done_sound: None }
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
        let map = Rc::make_mut(&mut sim.level);
        map.rooms.rooms[0].sherman_levels[0].tm_with_aabb[0].aabb = [-9000.0, 0.0, -9000.0, 9000.0, 300.0, 9000.0];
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
        // 0 and 1 within 1000 (ahead and behind: all round), 2 just past it, 3 far ahead (the
        // 3000-unit cone is not used), 4 a hostage, 5 dead
        sim.npcs = vec![person(at(900.0, 0.0), true), person(at(-900.0, 0.0), true), person(at(1001.0, 0.0), true), person(at(2500.0, 0.0), true), person(at(0.0, 600.0), false), dead];
        assert!(sim.sensed(0).is_empty(), "the sensor carried, not in hand");
        sim.select_gadget(0);
        assert_eq!(sim.sensed(0), vec![0, 1, 4]);
        // Moving one in or out of the range changes the next look: no memory
        sim.npcs[2].pos = at(999.0, 0.0);
        sim.npcs[0].pos = at(1200.0, 0.0);
        assert_eq!(sim.sensed(0), vec![1, 2, 4]);
        // Our round panel's range is its own
        assert_ne!(SENSE_RANGE, crate::gadget::SENSOR_RANGE);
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
        let room_of = sim.level.rooms.locate([0.0, 50.0, 0.0], None).expect("the demo room") as u32;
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
        // 3000 from the player, 500 from the puck
        sim.npcs = vec![person([0.0, 0.0, 2650.0], true), person([0.0, 0.0, 5000.0], true)];
        assert!(sim.sensed(0).is_empty());
        sim.gadgets.pucks.push(crate::gadget::Puck { pos: [0.0, 0.0, 2150.0], by: 0 });
        assert_eq!(sim.sensed(0), vec![0]);
        // Another player's puck is not this player's
        sim.gadgets.pucks[0].by = 1;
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
        let mut ev = Vec::new();
        assert_eq!(sim.detonate(0, &mut ev), 1);
        // The breach look comes from the explosion's record in ecm.txt
        if std::path::Path::new("data/kit/ecm.txt").exists() {
            assert!(ev.iter().any(|e| matches!(e, Event::Blast { kind: crate::sim::BlastKind::Breach, .. })), "the breach explosion goes off, drawn as a breach");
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
        sim.gadgets.placed.push(Placed { kind: ChargeKind::Claymore, pos: [0.0, 0.0, 0.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 1.0, 0.0], door: None, by: 0, record: "claymore".into(), model: None });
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
    // reconcile replays) does not apply one, so that nothing applies an edge twice. The host also takes no assist from a client.
    #[test]
    fn a_joined_game_keeps_the_optic_local_and_the_host_takes_no_assist_or_scope_from_a_client_review() {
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
        let got = sent.from_client();
        assert_eq!((got.assist, got.zoom, got.fire, got.forward), (0, 0, true, true), "only the assist and the scope are the host's to grant");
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
            done_sound: Some("bomb.wav".into()),
        };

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
            done: false, minimum: Some(2.0), skill: Some(MsoSkill::Electronics), active: true, done_sound: None,
        };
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
}
