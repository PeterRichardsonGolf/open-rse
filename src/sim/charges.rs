//! Charges and mines set and fired as the original sets and fires them (`Sim::charge_rules`): the fire
//! button sets one and, with its device out, sets that device off. Nothing here depends on who plays
//! the man or watches him.

use super::*;
use crate::equipment::{ChargeKind, DropKind, ItemKind};
use crate::gadget::{self, Hold, Target};

impl Sim {
    /// Man `slot` has let go of fire: the next set or fire may come, and the time held is lost
    pub fn release_fire(&mut self, slot: usize) {
        if !self.charge_rules {
            return;
        }
        self.gadgets.trigger(slot).used = false;
        if matches!(self.gadgets.hold_of(slot), Some(Hold { target: Target::Place { .. } | Target::Drop { .. }, .. })) {
            self.gadgets.set_hold(slot, None);
        }
    }

    /// Whether the work `h` is still man `slot`'s: by the original's rules a charge's only with a charge in hand
    pub(super) fn hold_in_hand(&self, slot: usize, h: &Hold) -> bool {
        let held = self.gadgets.loadout_of(slot).and_then(|l| l.kind());
        match h.target {
            Target::Place { .. } => !self.charge_rules || matches!(held, Some(ItemKind::Charge(_))),
            Target::Drop { .. } => held == Some(ItemKind::Drop),
            _ => true,
        }
    }

    /// One tick of fire held with a charge in hand: with its device out that device goes off, else one is being set
    pub(super) fn charge_tick(&mut self, slot: usize, kind: ChargeKind, dt: f32, ev: &mut Vec<Event>) {
        let Some(item) = self.gadgets.loadout_of(slot).and_then(|l| l.in_hand()) else { return };
        if item.left == 0 {
            return;
        }
        if item.out.is_some() {
            self.charge_fire(slot, ev);
            return;
        }
        if self.gadgets.trigger(slot).used {
            return;
        }
        // A tick with nowhere to put it adds nothing and clears nothing
        let Some((target, duration)) = self.charge_place(slot, kind) else { return };
        self.set_down(slot, target, duration, kind == ChargeKind::Breaching, dt, ev);
    }

    /// One tick of fire held with a remote sensor, a jammer or a decoy in hand: it goes on the floor as C4 does
    pub(super) fn drop_tick(&mut self, slot: usize, kind: DropKind, dt: f32, ev: &mut Vec<Event>) {
        let Some(item) = self.gadgets.loadout_of(slot).and_then(|l| l.in_hand()) else { return };
        let (left, model) = (item.left, item.def.model.clone());
        if left == 0 || self.gadgets.trigger(slot).used {
            return;
        }
        let Some((pos, normal, seconds)) = self.ground_spot(slot) else { return };
        self.set_down(slot, Target::Drop { kind, pos, normal, model }, seconds, false, dt, ev);
    }

    /// One more tick of the work on `target`, which takes `duration` seconds and is done past them, or with
    /// `on_time` at them
    fn set_down(&mut self, slot: usize, target: Target, duration: f32, on_time: bool, dt: f32, ev: &mut Vec<Event>) {
        let held = match self.gadgets.hold_of(slot) {
            Some(Hold { target: Target::Place { .. } | Target::Drop { .. }, elapsed, .. }) => *elapsed,
            _ => 0.0,
        };
        let elapsed = held + dt;
        if elapsed > duration || on_time && elapsed >= duration {
            self.gadgets.set_hold(slot, None);
            self.gadgets.trigger(slot).used = true;
            self.finish(slot, target, ev);
        } else {
            self.gadgets.set_hold(slot, Some(Hold { target, elapsed, duration }));
        }
    }

    /// Fire pressed by man `slot` with a charge in hand whose device is out: true when it went off. A mine never
    /// does, and C4 and claymores wait between fires.
    pub(super) fn charge_fire(&mut self, slot: usize, ev: &mut Vec<Event>) -> bool {
        if !self.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none()) || self.gadgets.trigger(slot).used {
            return false;
        }
        let Some(item) = self.gadgets.loadout_of(slot).and_then(|l| l.in_hand()) else { return false };
        let (ItemKind::Charge(kind), Some(id)) = (item.def.kind, item.out) else { return false };
        let waits = kind != ChargeKind::Breaching;
        let since = self.time - self.gadgets.trigger(slot).fired_at.unwrap_or(gadget::FIRST_FIRE_FROM);
        if kind == ChargeKind::Proximity || waits && since <= gadget::FIRE_WAIT {
            return false;
        }
        let Some(index) = self.gadgets.placed.iter().position(|c| c.id == id) else { return false };
        let now = self.time;
        let trigger = self.gadgets.trigger(slot);
        trigger.used = true;
        if waits {
            trigger.fired_at = Some(now);
        }
        self.gadgets.set_hold(slot, None);
        self.set_off(index, ev);
        true
    }

    /// Whether somebody sets the mine `c` off now, as the original has it: any living person of either side, the man who put
    /// it down too, near it with nothing between his eyes and it. People do not stand in that line. A claymore has no such rule
    pub(super) fn mine_tripped(&self, c: &gadget::Placed) -> bool {
        if c.kind != ChargeKind::Proximity || self.time - c.set_at <= gadget::MINE_ARMS {
            return false;
        }
        let trips = |feet: V3, eye: V3| {
            if dist3(feet, c.pos) >= gadget::MINE_REACH {
                return false;
            }
            let to = [0, 1, 2].map(|k| c.pos[k] - eye[k]);
            let far = dist3(eye, c.pos);
            far < 1e-3 || self.world.raycast_hit(eye, to.map(|v| v / far), gadget::MINE_LINE * far).is_none()
        };
        let up = |p: &PlayerState| p.active && p.respawn_at.is_none() && p.hp > 0.0 && p.controlled;
        (0..self.players.len()).any(|i| up(&self.players[i]) && trips(self.players[i].player.pos, self.eye(i)))
            || self.npcs.iter().any(|n| n.in_play() && !n.health.is_dead() && trips([n.pos[0], n.floor, n.pos[2]], self.npc_eye(n)))
    }

    /// Where man `slot` would put the charge in his hand now, and the seconds it takes
    fn charge_place(&self, slot: usize, kind: ChargeKind) -> Option<(Target, f32)> {
        let def = &self.gadgets.loadout_of(slot)?.in_hand()?.def;
        let (record, model) = (def.explosion.clone().unwrap_or_else(|| "Grenade".to_string()), def.model.clone());
        let (eye, look) = (self.eye(slot), self.gaze(slot));
        let facing = unit3([look[0], 0.0, look[2]]);
        if kind == ChargeKind::Breaching {
            let hit = self.world.raycast_hit(eye, look, gadget::BREACH_REACH)?;
            let i = hit.door?;
            let jammed = self.locked_doors && self.gadgets.jammed.contains(&i);
            if jammed || self.door_gone(i) || self.gadgets.blown.contains(&i) || self.doors.get(i)?.anim.is_some_and(|a| a.object) {
                return None;
            }
            let middle = self.doors[i].center(self.door_states[i].open);
            let out = self.door_breaking.get(i).map_or(0.0, |b| b.half_thin) + super::door_break::CHARGE_OFF_LEAF;
            let normal = hit.normal;
            let pos = [0, 1, 2].map(|k| middle[k] + normal[k] * out);
            let seconds = 100.0 / self.players[slot].demolitions.max(1.0) * gadget::BREACH_SECONDS;
            return Some((Target::Place { kind, pos, facing, normal, door: Some(i), record, model }, seconds));
        }
        let (pos, normal, seconds) = self.ground_spot(slot)?;
        // Its forward is the man's look, less the part along the face
        let along: f32 = (0..3).map(|k| look[k] * normal[k]).sum();
        let facing = unit3([0, 1, 2].map(|k| look[k] - normal[k] * along));
        Some((Target::Place { kind, pos, facing, normal, door: None, record, model }, seconds))
    }

    /// Where on the floor before him man `slot` puts something down, which way the floor faces there, and the
    /// seconds it takes
    fn ground_spot(&self, slot: usize) -> Option<(V3, V3, f32)> {
        let (eye, look) = (self.eye(slot), self.gaze(slot));
        let facing = unit3([look[0], 0.0, look[2]]);
        let from = [0, 1, 2].map(|k| eye[k] + facing[k] * gadget::GROUND_AHEAD);
        let (dist, normal, any_slope) = self.world.ground_below(from, gadget::GROUND_DOWN)?;
        if !gadget::ground_holds(normal[1], any_slope) {
            return None;
        }
        let seconds = self.set_motion().map_or(gadget::NO_MOTION_SECONDS, |m| m.frames as f32 / characters::FALL_FPS);
        Some(([from[0], from[1] - dist, from[2]], normal, seconds))
    }

    /// The motion a man plays while he sets one on the ground, when it is loaded
    fn set_motion(&self) -> Option<&crate::motion::Motion> {
        self.characters.as_ref()?.player.set_charge.as_ref()
    }

    /// The motion man `slot` plays while he sets a charge on the ground, and its frame
    pub fn setting_motion(&self, slot: usize) -> Option<(&crate::motion::Motion, f32)> {
        if !self.charge_rules || !self.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none()) {
            return None;
        }
        let h = self.gadgets.hold_of(slot).filter(|h| self.hold_in_hand(slot, h))?;
        if !matches!(h.target, Target::Place { kind, .. } if kind != ChargeKind::Breaching) && !matches!(h.target, Target::Drop { .. }) {
            return None;
        }
        let motion = self.set_motion()?;
        Some((motion, (h.elapsed * characters::FALL_FPS).min(motion.frames.saturating_sub(1) as f32)))
    }
}
