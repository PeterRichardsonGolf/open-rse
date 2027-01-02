//! What a man is dealt before a mission, read from the files his plan names: guns with their rounds, grenades, armor,
//! items, and what his actor is good at.

use std::path::Path;
use std::rc::Rc;

use super::{Event, Input, Sim};
use crate::equipment::{GrenadeDef, ItemDef};
use crate::gfcm::BodyArmor;
use crate::weapon::Weapon;

/// Everything one man carries, read once and dealt as often as he starts afresh
#[derive(Clone, Debug, Default)]
pub struct Load {
    pub guns: Vec<(Rc<Weapon>, u32)>,
    pub grenades: Vec<(Rc<GrenadeDef>, u32)>,
    pub armor: BodyArmor,
    pub armor_weight: u32,
    pub items: Vec<(Rc<ItemDef>, u32)>,
    pub order: Vec<String>,
}

impl Load {
    /// The load of a man with these guns, the round chosen for each, and this equipment
    pub fn read(kit: &[(String, u32)], rounds: &[String], gear: &[(String, u32)]) -> Load {
        let dir = Path::new("data/kit");
        Load {
            guns: crate::weapon::read_kit_loaded(dir, kit, rounds),
            grenades: crate::equipment::read_grenades(dir, gear),
            armor: crate::equipment::read_armor(dir, gear).unwrap_or_default(),
            armor_weight: crate::equipment::armor_weight(dir, gear),
            items: crate::equipment::read_items(dir, gear),
            order: crate::equipment::item_order(dir, gear),
        }
    }

    /// Gives it to the man in `slot`. One whose guns could not be read keeps what he has in hand
    pub fn give(&self, sim: &mut Sim, slot: usize) {
        if !self.guns.is_empty() {
            sim.arm(slot, &self.guns);
        }
        sim.equip(slot, &self.grenades);
        sim.wear(slot, self.armor);
        sim.carry_armor(slot, self.armor_weight);
        sim.give_items(slot, &self.items);
        sim.set_item_order(slot, self.order.clone());
    }
}

/// par+: splitscreen
/// A player's place in a network game with a plan: where he starts, the way he faces (a view's yaw in degrees), what he
/// carries and who he is
#[derive(Clone, Debug, Default)]
pub struct Seated {
    pub at: [f32; 3],
    pub yaw: f32,
    pub team: u32,
    pub load: Load,
    pub actor: Option<crate::actor::Actor>,
}

impl Sim {
    /// Puts a new player on his feet in the place `slot` of a game with seats. False if there is no such place or someone has it
    pub fn seat_player(&mut self, slot: usize) -> bool {
        let Some(at) = self.seats.get(slot).map(|s| s.at) else { return false };
        if self.players.get(slot).is_some_and(|p| p.active) {
            return false;
        }
        self.joins += 1;
        self.activate_slot(slot, at);
        self.forget_slot(slot);
        self.players[slot].joined = self.joins;
        true
    }

    /// Whether the man in `slot`, who is down in a game with seats, goes back in now: once his fall is over and he has been
    /// down as long as a man alone is before he may leave his body, at a fresh press of the use key (`key`: it is down)
    pub(super) fn asks_back(&mut self, slot: usize, key: bool) -> bool {
        let p = &mut self.players[slot];
        let fresh = key && !p.back_key;
        // One who has just gone down lets go of the key first
        p.back_key = key || p.respawn_at.is_none();
        if p.respawn_at.is_none() || !self.may_leave(slot) {
            return false;
        }
        if !fresh && !self.men_go_on && self.players[slot].message.1 <= self.time {
            self.announce(slot, "PRESS USE TO GO BACK IN", 1.0);
        }
        fresh
    }

    /// Where the man in `slot` starts in a game with seats: his place, or a clear spot beside it while someone stands there
    pub(super) fn seat_spot(&self, slot: usize) -> Option<[f32; 3]> {
        let at = self.seats.get(slot)?.at;
        let others: Vec<[f32; 3]> = self.players.iter().enumerate().filter(|(i, p)| *i != slot && p.active && p.respawn_at.is_none()).map(|(_, p)| p.player.pos)
            .chain(self.npcs.iter().filter(|n| n.in_play() && !n.health.is_dead()).map(|n| n.pos)).collect();
        let free = |p: [f32; 3]| others.iter().all(|o| crate::net::seats::apart(*o, p) >= crate::net::seats::APART);
        if free(at) {
            return Some(at);
        }
        Some(crate::net::seats::around(at).find_map(|p| crate::net::seats::stands_beside(&self.world, at, p).filter(|&p| free(p))).unwrap_or(at))
    }

    /// With `elite_balance` the one who takes a left player's slot is a man nobody has seen
    pub(super) fn forget_slot(&mut self, slot: usize) {
        if self.elite_balance.is_some() {
            for mind in self.npcs.iter_mut().filter_map(|n| n.mind.as_mut()) {
                mind.forget_player(slot);
            }
        }
    }

    /// The keys of a man's items: the gun's and the grenade's put the item away, the item key takes out the next, and
    /// the last one sets off what he put down
    pub fn item_keys(&mut self, slot: usize, gun_or_grenade: bool, item: bool, detonate: bool, ev: &mut Vec<Event>) {
        if gun_or_grenade {
            self.put_away_gadget(slot);
        }
        if item {
            self.select_gadget(slot);
        }
        if detonate {
            self.detonate(slot, ev);
        }
    }

    /// One tick of a network game: in one with seats each player works the items he carries, as a man playing alone does
    pub fn tick_seats(&mut self, inputs: &[Input], dt: f32) -> Vec<Event> {
        if self.seats.is_empty() {
            return self.tick(inputs, dt);
        }
        let (mut inputs, mut ev) = (inputs.to_vec(), Vec::new());
        let mut works = vec![false; inputs.len()];
        for (slot, i) in inputs.iter_mut().enumerate() {
            // The AI's men use their items themselves
            if self.players.get(slot).is_none_or(|p| !p.active || p.ai_played || p.respawn_at.is_some()) {
                continue;
            }
            self.item_keys(slot, i.gun || i.grenade, i.item, i.detonate, &mut ev);
            // An item in hand takes the fire button, and the gun stays quiet
            works[slot] = self.gadgets.in_hand(slot) && std::mem::take(&mut i.fire);
        }
        ev.extend(self.tick(&inputs, dt));
        for (slot, fire) in works.into_iter().enumerate() {
            if self.players.get(slot).is_some_and(|p| p.active && !p.ai_played) {
                self.gadget_tick(slot, fire, dt, &mut ev);
            }
        }
        ev
    }

    /// Deals the man in `slot` what his seat has, in a game with seats: whoever starts afresh carries his whole load again
    pub fn deal_seat(&mut self, slot: usize) {
        let Some(seat) = self.seats.get(slot).cloned() else { return };
        seat.load.give(self, slot);
        self.players[slot].look = (super::quantize(seat.yaw), 0);
        let Some(actor) = &seat.actor else { return };
        let st = crate::sim::brain::skill::Stats::of(actor);
        let p = &mut self.players[slot];
        p.electronics = actor.electronics;
        p.grenades_skill = actor.grenades / 100.0;
        p.demolitions = actor.demolitions;
        p.stamina = actor.stamina.round() as i32;
        p.own_skill = Some([actor.assault, actor.sniper]);
        p.operative = Some(super::original_ai::Operative { stealth: st.stealth, self_control: st.self_control, team: seat.team, alert: None, leadership: st.leadership });
    }

    /// Puts a man down as a blast does, for a test
    #[cfg(test)]
    pub fn put_down(&mut self, slot: usize) {
        let at = self.players[slot].player.pos;
        self.hurt_player(slot, None, 1000.0, at, super::Wound::Blast(crate::combat::Facing::Front), super::Cause::Grenade, &mut Vec::new());
    }
}
