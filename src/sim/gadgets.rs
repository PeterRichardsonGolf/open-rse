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

/// How far a placed charge sits off the surface it is on, so that it is in the air of the room
const OFF_SURFACE: f32 = 4.0;

impl Sim {
    /// Gives a player the gadgets of a kit, replacing what they had
    pub fn give_items(&mut self, slot: usize, items: &[(Rc<ItemDef>, u32)]) {
        if self.players.get(slot).is_some() {
            let night = self.gadgets.night(slot);
            *self.gadgets.loadout(slot) = gadget::Loadout::new(items);
            self.gadgets.loadout(slot).night = night;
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

    /// Where the player looks, in map space
    fn gaze(&self, slot: usize) -> V3 {
        let p = &self.players[slot];
        let (yaw, pitch) = Input { yaw: p.look.0, pitch: p.look.1, ..Input::default() }.look();
        let f = forward(yaw, pitch);
        [f[0], f[1], -f[2]]
    }

    /// The door the player is looking at and in reach of
    fn door_ahead(&self, slot: usize) -> Option<usize> {
        door_target(self.eye(slot), self.gaze(slot), &self.doors, &self.door_states)
    }

    /// Locks the door ahead, which a lockpick then opens (nothing in the data locks a door)
    pub fn lock_door_ahead(&mut self, slot: usize) -> Option<usize> {
        let Some(i) = self.door_ahead(slot) else {
            self.announce(slot, "NO DOOR IN REACH", 1.5);
            return None;
        };
        if !self.gadgets.locked.contains(&i) && !self.gadgets.blown.contains(&i) {
            self.door_states[i].opening = false;
            self.gadgets.locked.push(i);
        }
        let why = self.door_refused(i).unwrap_or("DOOR LOCKED");
        self.announce(slot, why, 1.5);
        Some(i)
    }

    /// Why a use press cannot work door `i`, if it cannot
    pub(super) fn door_refused(&self, i: usize) -> Option<&'static str> {
        if self.gadgets.blown.contains(&i) {
            Some("DOOR DESTROYED")
        } else if self.gadgets.locked.contains(&i) {
            Some("DOOR LOCKED")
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

    /// The zoom steps of the gun in the player's hands: its scope's, none for a grenade or a gun
    /// with no scope
    pub fn scope_of(&self, slot: usize) -> Vec<f32> {
        self.players.get(slot).filter(|p| !p.equipped_grenade).and_then(|p| p.arms.weapon()).map(|w| w.scope_zooms()).unwrap_or_default()
    }

    /// The zoom button: the next step of the scope, or of the binoculars in hand
    pub fn cycle_zoom(&mut self, slot: usize) {
        let scope = self.scope_of(slot);
        self.gadgets.loadout(slot).cycle_zoom(&scope);
    }

    /// How much the player's view is magnified now (1 for none)
    pub fn magnification(&self, slot: usize) -> f32 {
        let scope = self.scope_of(slot);
        self.gadgets.loadout_of(slot).map_or(1.0, |l| l.magnification(&scope))
    }

    /// What the overlay draws for the player
    pub fn gadget_view(&self, slot: usize) -> gadget::GadgetView {
        let Some(l) = self.gadgets.loadout_of(slot) else { return gadget::GadgetView { magnification: 1.0, ..Default::default() } };
        let kind = l.kind();
        gadget::GadgetView {
            night: l.night,
            magnification: self.magnification(slot),
            binoculars: kind == Some(ItemKind::Binoculars),
            sensor: (kind == Some(ItemKind::HeartbeatSensor)).then(|| self.heartbeats(slot)),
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
                let record = self.gadgets.loadout_of(slot)?.in_hand()?.def.explosion.clone().unwrap_or_else(|| "Grenade".to_string());
                let facing = unit3([look[0], 0.0, look[2]]);
                let (pos, door) = if charge == ChargeKind::Breaching {
                    let i = self.door_ahead(slot).filter(|i| !self.gadgets.blown.contains(i))?;
                    // On the leaf, on the side the player is on
                    let c = self.doors[i].center(self.door_states[i].open);
                    let back = unit3([eye[0] - c[0], 0.0, eye[2] - c[2]]);
                    ([c[0] + back[0] * OFF_SURFACE * 2.0, c[1], c[2] + back[2] * OFF_SURFACE * 2.0], Some(i))
                } else {
                    let hit = self.world.raycast_hit(eye, look, gadget::PLACE_REACH)?;
                    // A mine lies on the floor
                    if charge == ChargeKind::Proximity && hit.normal[1] < 0.7 {
                        return None;
                    }
                    ([eye[0] + look[0] * hit.dist + hit.normal[0] * OFF_SURFACE, eye[1] + look[1] * hit.dist + hit.normal[1] * OFF_SURFACE, eye[2] + look[2] * hit.dist + hit.normal[2] * OFF_SURFACE], None)
                };
                Some((Target::Place { kind: charge, pos, facing, door, record }, gadget::PLACE_SECONDS))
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
            return Some(ActionBar { id: ActionId::Climb, fill: ((self.time - c.start) / CLIMB_SECONDS).clamp(0.0, 1.0) });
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
                ev.push(Event::Log(format!("t={now:.2} door {} unlocked by player {slot}", self.doors[door].name)));
                self.gadgets.events.push(GadgetEvent::DoorUnlocked { door, by: slot });
                self.announce(slot, "LOCK PICKED", 1.5);
            }
            Target::Place { kind, pos, facing, door, record } => {
                self.gadgets.loadout(slot).spend();
                // Out of them, the gun comes back
                if self.gadgets.loadout_of(slot).and_then(|l| l.in_hand()).is_some_and(|i| i.left == 0) {
                    self.gadgets.loadout(slot).put_away();
                }
                self.gadgets.placed.push(Placed { kind, pos, facing, door, by: slot, record });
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
            self.blow_door(i);
        }
        self.blast(c.pos, by, side, &c.record, ev);
        self.gadgets.events.push(GadgetEvent::Detonated { kind: c.kind, pos: c.pos, door: c.door });
    }

    /// A door is blown open and stays open
    fn blow_door(&mut self, i: usize) {
        let s = &mut self.door_states[i];
        (s.open, s.opening) = (1.0, true);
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
            seconds: 0.5, open_sound: "none".into(), close_sound: "none".into(), portal: None, rooms: vec![], center_local: [0.0, 100.0, 0.0],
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
        MissionObject { action: "Disarm Bomb".into(), name: "bomb".into(), model: "b.mso".into(), pos: at, linked: vec![], done: false, minimum: None }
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
        assert_eq!(sim.gadgets.loadout_of(0).unwrap().count(ItemKind::Charge(ChargeKind::Breaching)), 1);
        assert_eq!(sim.door_states[0].open, 0.0, "not yet");
        // The remote
        let mut ev = Vec::new();
        assert_eq!(sim.detonate(0, &mut ev), 1);
        assert!(ev.iter().any(|e| matches!(e, Event::Blast { .. })), "the breach explosion goes off");
        assert_eq!(sim.door_states[0].open, 1.0);
        assert!(sim.gadgets.blown.contains(&0) && sim.gadgets.placed.is_empty());
        assert_eq!(sim.door_refused(0), Some("DOOR DESTROYED"));
        assert!(sim.gadgets.take_events().iter().any(|e| matches!(e, GadgetEvent::Detonated { kind: ChargeKind::Breaching, door: Some(0), .. })));
        // Nothing more to set off
        assert_eq!(sim.detonate(0, &mut ev), 0);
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
        sim.finish(0, Target::Place { kind: ChargeKind::C4, pos: [200.0, 50.0, -350.0], facing: [0.0, 0.0, 1.0], door: None, record: "C4".into() }, &mut ev);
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
        sim.gadgets.placed.push(Placed { kind: ChargeKind::Claymore, pos: [0.0, 0.0, 0.0], facing: [0.0, 0.0, 1.0], door: None, by: 0, record: "claymore".into() });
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
    fn a_scoped_guns_zoom_button_steps_through_its_zooms_and_a_plain_gun_has_none() {
        let (psg, aws, m4) = (std::path::Path::new("data/kit/pw_psg1.wpn"), std::path::Path::new("data/kit/pw_aws.wpn"), std::path::Path::new("data/kit/pw_m4.wpn"));
        if !psg.exists() {
            return;
        }
        let gun = |p: &std::path::Path| Rc::new(crate::weapon::read(p).unwrap());
        let mut sim = room(&[]);
        sim.arm(0, &[(gun(psg), 2)]);
        assert_eq!(sim.magnification(0), 1.0);
        sim.cycle_zoom(0);
        assert_eq!((sim.magnification(0), sim.gadget_view(0).magnification), (6.0, 6.0));
        assert!(!sim.gadget_view(0).binoculars);
        sim.cycle_zoom(0);
        assert_eq!(sim.magnification(0), 1.0, "the next tap is back to none");
        // Two steps on the AWS, 3 then 12
        sim.arm(0, &[(gun(aws), 2)]);
        sim.cycle_zoom(0);
        sim.cycle_zoom(0);
        assert_eq!(sim.magnification(0), 12.0);
        // An assault rifle's sight is no scope
        sim.arm(0, &[(gun(m4), 2)]);
        sim.cycle_zoom(0);
        assert_eq!(sim.magnification(0), 1.0);
        // With a grenade out there is no scope either
        sim.arm(0, &[(gun(psg), 2)]);
        sim.cycle_zoom(0);
        sim.players[0].equipped_grenade = true;
        assert_eq!(sim.magnification(0), 1.0);
    }

    #[test]
    fn the_hud_chip_shows_the_gadget_in_hand_and_the_count_of_what_is_used_up() {
        use crate::hud_modern::{Facts, IconKey};
        let mut sim = room(&[item(BREACH, 2), item(HB, 1)]);
        let before = Facts::gather(&sim, 0, &[0], None, None);
        assert!(!matches!(before.in_hand.icon, Some(IconKey::Item(_))));
        sim.gadgets.loadout(0).select_kind(ItemKind::Charge(ChargeKind::Breaching));
        let f = Facts::gather(&sim, 0, &[0], None, None);
        assert_eq!(f.in_hand.name.replace(' ', ""), "BREACHINGCHARGE");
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
        sim.gadgets.set_hold(0, Some(Hold { target: Target::Place { kind: ChargeKind::C4, pos: [0.0; 3], facing: [0.0, 0.0, 1.0], door: None, record: "C4".into() }, elapsed: 0.5, duration: 1.0 }));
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
        p.climbing = Some(Climb { from: p.player.pos, to: [0.0, 100.0, -300.0], start: sim.time });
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
}
