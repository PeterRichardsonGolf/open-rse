//! Back to the first gun by itself after a grenade is thrown (`throw_to_gun`, off by default:
//! the next grenade stays in the hand). It presses the gun key for the player, so a recording holds
//! the press and a server needs to know nothing.

use crate::sim::Sim;

/// Waits for the end of a throw, and then presses the gun key until the first gun is out
#[derive(Clone, Copy, Debug, Default)]
pub struct AfterThrow {
    /// Whose throw is seen, or whose gun is on its way
    slot: Option<usize>,
    /// The player picked a place while the throw was under way: what he picked stands
    picked: bool,
}

impl AfterThrow {
    /// Looked at before each frame's ticks: whether the gun key goes down now. `mine`: the setting is
    /// on and the man is the player's own to work. `chose`: the player took something out themselves; `picked`: by one of the five keys
    pub fn step(&mut self, sim: &Sim, slot: usize, mine: bool, chose: bool, picked: bool) -> bool {
        let Some(p) = sim.players.get(slot).filter(|p| mine && p.hp > 0.0) else {
            *self = Self::default();
            return false;
        };
        let throwing = p.throw.is_some() || p.charge_from.is_some();
        self.picked = throwing && (self.picked || picked);
        if p.throw.is_some_and(|t| t.thrown) {
            self.slot = (!self.picked).then_some(slot);
            return false;
        }
        if self.slot != Some(slot) || chose || sim.gadgets.in_hand(slot) || !(p.equipped_grenade || p.arms.current != 0) {
            self.slot = None;
            return false;
        }
        // One press puts the next grenade away, and one more the second gun, when that was out before
        p.throw.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{Input, TICK};

    /// `rule`: a change of what is held lasts as its motions (`Sim::reload_rules`)
    fn thrower(grenades: u32, rule: bool) -> Sim {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        sim.add_player([0.0, 0.0, 0.0]);
        crate::foley::tests::two_guns(&mut sim, 0);
        sim.players[0].grenades_left = grenades;
        (sim.reload_rules, sim.modern_handling) = (rule, false);
        sim
    }

    /// Draws a grenade with the gun of that number out, waits until it is out, winds up, lets go, and plays on
    fn throw(sim: &mut Sim, first: usize, mine: bool, chose_at: Option<u32>) -> u32 {
        let mut after = AfterThrow::default();
        let mut presses = 0;
        for t in 0..360 {
            let chose = chose_at == Some(t);
            let gun = after.step(sim, 0, mine, chose, false);
            presses += gun as u32;
            let input = Input { gun: gun || (t == 0 && first == 1), grenade: t == 25 || chose, fire: (140..155).contains(&t), ..Input::default() };
            sim.tick(&[input], TICK);
        }
        presses
    }

    #[test]
    fn a_thrown_grenade_gives_way_to_the_first_gun() {
        for rule in [false, true] {
            let mut sim = thrower(3, rule);
            assert_eq!(throw(&mut sim, 0, true, None), 1, "{rule}");
            let p = &sim.players[0];
            assert_eq!((p.grenades_left, p.equipped_grenade, p.arms.current), (2, false, 0), "{rule}");
        }
    }

    #[test]
    fn the_first_gun_comes_out_after_a_throw_made_with_the_second_carried() {
        for (grenades, rule) in [(3, false), (1, false), (3, true), (1, true)] {
            let mut sim = thrower(grenades, rule);
            throw(&mut sim, 1, true, None);
            let p = &sim.players[0];
            assert_eq!((p.grenades_left, p.equipped_grenade, p.arms.current), (grenades - 1, false, 0), "{rule}");
        }
    }

    #[test]
    fn with_the_setting_off_the_next_grenade_stays_in_the_hand() {
        if crate::test_data_missing() {
            return;
        }
        for rule in [false, true] {
            let mut sim = thrower(3, rule);
            assert_eq!(throw(&mut sim, 0, false, None), 0);
            assert_eq!((sim.players[0].grenades_left, sim.players[0].equipped_grenade), (2, true), "{rule}");
        }
    }

    // What he picks while the throw plays, before the grenade leaves the hand and after, is what he gets
    #[test]
    fn a_place_picked_during_the_throw_is_not_wiped_out() {
        if crate::test_data_missing() {
            return;
        }
        use crate::sim::{SELECT_ITEM_1, SELECT_SECONDARY};
        for rule in [false, true] {
            for released in [false, true] {
                for (select, grenade, gun) in [(SELECT_SECONDARY, false, 1), (SELECT_ITEM_1, true, 0)] {
                    let mut sim = thrower(3, rule);
                    let mut after = AfterThrow::default();
                    let mut picked = false;
                    for t in 0..360 {
                        let now = !picked && sim.players[0].throw.is_some_and(|th| th.thrown == released);
                        picked |= now;
                        let back = after.step(&sim, 0, true, now, now);
                        let input = Input { gun: back, grenade: t == 25, fire: (140..155).contains(&t), select: if now { select } else { 0 }, ..Input::default() };
                        sim.tick(&[input], TICK);
                    }
                    let p = &sim.players[0];
                    assert!(picked);
                    assert_eq!((p.equipped_grenade, p.arms.current), (grenade, gun), "rule {rule} released {released} key {select}");
                }
            }
        }
    }

    #[test]
    fn a_grenade_taken_out_again_after_the_throw_is_left_alone() {
        if crate::test_data_missing() {
            return;
        }
        for rule in [false, true] {
            let mut sim = thrower(3, rule);
            throw(&mut sim, 0, true, Some(240));
            assert_eq!((sim.players[0].grenades_left, sim.players[0].equipped_grenade), (2, true), "{rule}");
        }
    }
}
