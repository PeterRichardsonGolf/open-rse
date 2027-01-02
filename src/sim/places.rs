//! The five keys for weapons and items (`Input::select`): the ten places a man carries things in, and the change to the
//! one asked for, made once his hands are free

use super::*;
use super::arms::Hand;

/// The places a man's guns and items are counted in
const PLACES: usize = 10;
/// The first place of the items, after the primary and the secondary
const FIRST_ITEM: usize = 2;

/// What is in a place
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// Among `Arms::held`, or the one gun of a man without a kit
    Gun(usize),
    /// Among `Gear::items`
    Grenade(usize),
    /// Among the items of his `Loadout`
    Gadget(usize),
}

impl Sim {
    /// The places of `slot`: the primary, the secondary, then his items in the plan's order, gadgets first where
    /// there is none
    fn places(&self, slot: usize) -> [Option<Place>; PLACES] {
        let p = &self.players[slot];
        let loadout = self.gadgets.loadout_of(slot);
        let mut places = [None; PLACES];
        for (g, place) in places.iter_mut().enumerate().take(FIRST_ITEM) {
            *place = (g < p.arms.held.len().max(1)).then_some(Place::Gun(g));
        }
        let mut items: Vec<(&str, Place)> = loadout.into_iter().flat_map(|l| l.items.iter().enumerate().map(|(k, i)| (i.def.name.as_str(), Place::Gadget(k)))).collect();
        items.extend(p.gear.items.iter().enumerate().map(|(k, i)| (i.def.name.as_str(), Place::Grenade(k))));
        // Grenades given to a man with no kit are one item
        if items.is_empty() && (p.grenades_left > 0 || p.equipped_grenade) {
            items.push(("", Place::Grenade(0)));
        }
        let order = loadout.map_or(&[][..], |l| l.order.as_slice());
        items.sort_by_key(|(name, _)| order.iter().position(|n| n.eq_ignore_ascii_case(name)).unwrap_or(usize::MAX));
        for (place, (_, item)) in places.iter_mut().skip(FIRST_ITEM).zip(items) {
            *place = Some(item);
        }
        places
    }

    /// The place of what `slot` has in his hand
    fn place_in_hand(&self, slot: usize, places: &[Option<Place>; PLACES]) -> usize {
        let p = &self.players[slot];
        let held = match self.gadgets.loadout_of(slot).and_then(|l| l.selected) {
            Some(k) => Place::Gadget(k),
            None if p.equipped_grenade => Place::Grenade(p.gear.current),
            None => Place::Gun(p.arms.current),
        };
        places.iter().position(|&x| x == Some(held)).unwrap_or(0)
    }

    /// One of the five keys was pressed: the last one counts. An empty place asks for nothing
    pub(super) fn ask_for(&mut self, slot: usize, select: u8) {
        let places = self.places(slot);
        let at = match select {
            // One further from what is in the hand, past the empty places
            SELECT_NEXT => {
                let from = self.place_in_hand(slot, &places);
                (1..PLACES).map(|k| (from + k) % PLACES).find(|&k| places[k].is_some())
            }
            _ => usize::from(select).checked_sub(1).filter(|&k| places.get(k).is_some_and(Option::is_some)),
        };
        self.players[slot].wanted = at.map(|k| k as u8);
    }

    /// Whether `slot` can begin a change now
    fn free_to_change(&self, slot: usize) -> bool {
        let p = &self.players[slot];
        !self.held_by_stun(Actor::Player(slot)) && !self.door_busy(slot) && p.ladder.is_none() && !self.ladder_hands_full(slot)
            && p.climbing.is_none() && !p.use_holding && p.plunge.air.is_none() && !p.plunge.holds(self.time)
            && p.charge_from.is_none() && p.throw.is_none() && p.reload_until.is_none() && p.arms.draw_until <= self.time && p.next_shot <= self.time
    }

    /// Takes out what was asked for, if he is free; whether he did
    pub(super) fn change_to_wanted(&mut self, slot: usize) -> bool {
        let Some(wanted) = self.players[slot].wanted else { return false };
        let places = self.places(slot);
        let Some(place) = places.get(usize::from(wanted)).copied().flatten().filter(|_| usize::from(wanted) != self.place_in_hand(slot, &places)) else {
            self.players[slot].wanted = None;
            return false;
        };
        if !self.free_to_change(slot) {
            return false;
        }
        self.players[slot].wanted = None;
        let from = super::arms::hand_of(self, slot);
        // The zoom ends as the change begins
        if self.weapon_zooms {
            self.reset_zoom(slot);
        }
        let item = match place {
            Place::Gadget(k) => Some(k),
            _ => None,
        };
        if self.gadgets.loadout_of(slot).is_some() {
            self.gadgets.set_hold(slot, None);
            self.gadgets.loadout(slot).take_out(item);
        }
        let now = self.time;
        let fresh = self.gun_handling;
        let p = &mut self.players[slot];
        p.equipped_grenade = false;
        let to = match place {
            Place::Gun(g) => {
                if g != p.arms.current {
                    p.switch_gun(now, fresh);
                }
                Hand::Gun
            }
            Place::Grenade(k) => {
                p.hold_grenade(k);
                p.equipped_grenade = true;
                Hand::Grenade
            }
            Place::Gadget(_) => Hand::Item,
        };
        self.begin_change(slot, from, to);
        true
    }
}
