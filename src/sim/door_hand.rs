//! The hand on a door (the setting `fluid_doors`): the player moves the door he looks at by small amounts, through
//! `Input::door`. A plain use press still opens or shuts it all the way

use super::*;
use crate::binds;

/// The steps of `Input::door` in a door's whole way (par+: fluid_doors)
pub const DOOR_STEPS: i32 = 100;
/// One notch of the wheel or the d-pad, in those steps: a tenth of the way (par+: fluid_doors)
pub const DOOR_NOTCH: i8 = 10;
/// How far the mouse moves up or down for one step (par+: fluid_doors)
pub const DOOR_PIXELS_PER_STEP: f32 = 4.0;
/// How far the mouse may move under a tap of the use key before it moves the door (par+: fluid_doors)
pub const DOOR_DRAG_DEAD: f32 = 8.0;

/// Whether the player's hand may be used in this game, as far as the doors being free does not say it (`Sim::free_doors`,
/// read by `Sim::door_hand`): joined to a game, the host's rule is the whole of it; alone it takes the player's own
/// setting, as the elite team frees the doors without him
pub fn hand_allowed(joined: bool, own_setting: bool) -> bool {
    joined || own_setting
}

/// Which of the player's controls the door ahead takes now
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoorHandAt {
    /// The door the d-pad's taps move
    pub pad: Option<usize>,
    /// The use key held with the wheel or the mouse moves it: a plain press would open or shut it
    pub key: bool,
}

impl Sim {
    /// What of the hand the door ahead of `slot` takes
    pub fn door_hand(&self, slot: usize) -> DoorHandAt {
        let Some(i) = self.door_in_hand(slot) else { return DoorHandAt::default() };
        let Some(p) = self.players.get(slot) else { return DoorHandAt::default() };
        let (yaw, pitch) = Input { yaw: p.look.0, pitch: p.look.1, ..Input::default() }.look();
        let forward_cam = forward(yaw, pitch);
        let (eye, look) = (self.eye(slot), self.gaze(slot));
        // The key is the hand's where a press would open or shut that very door, or do nothing (the door is past the
        // use key's own reach); a ladder, a hostage, a lock and another door in its reach keep the press as it was
        let free = match self.use_action(slot, forward_cam, false) {
            Some((crate::hud_modern::UseAction::OpenDoor | crate::hud_modern::UseAction::CloseDoor, crate::hud_modern::Reach::Own)) => self.door_to_use(slot, eye, look) == Some(i),
            // A press that works nothing climbs the ledge in reach
            what => what.is_none() && !self.ledge_in_front(slot),
        };
        // A mission object nearer than the door is the use key's to work, as in `use_door`
        let object = self.mission_objects && self.object_to_use(slot, eye, look).is_some_and(|(_, far)| {
            far < dist3(eye, self.doors[i].center(0.0)).min(dist3(eye, self.doors[i].center(self.door_states[i].open)))
        });
        DoorHandAt { pad: Some(i), key: free && !object && self.door_refused(i).is_none() }
    }

    /// Whether the man in `slot` has a hand for a door: alive, and neither on a ladder nor climbing
    pub fn hand_stands(&self, slot: usize) -> bool {
        self.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0 && p.ladder.is_none() && p.climbing.is_none())
    }

    /// The door the hand of `slot` can be on: free doors, a man standing (`hand_stands`) who is not stunned, and the
    /// door ahead of him (`door_ahead`)
    fn door_in_hand(&self, slot: usize) -> Option<usize> {
        if !self.free_doors || !self.hand_stands(slot) || self.held_by_stun(Actor::Player(slot)) {
            return None;
        }
        self.door_ahead(slot)
    }

    /// The hand's move of a tick for `slot`: the door ahead, and with `double_doors` its linked leaves, aim for the
    /// opening `steps` on from where they were aimed, or from where the leaf stands when the hand turns back. A door
    /// that is locked, jammed, blown or sealed is not moved
    pub(super) fn hand_door(&mut self, slot: usize, steps: i8, ev: &mut Vec<Event>) {
        if steps == 0 {
            return;
        }
        let Some(i) = self.door_in_hand(slot).filter(|&i| self.door_refused(i).is_none()) else { return };
        let state = self.door_states[i];
        let from = match state.aim {
            Some(aim) if (aim - state.open) * f32::from(steps) >= 0.0 => aim,
            _ => state.open,
        };
        let to = ((from * DOOR_STEPS as f32).round() as i32 + i32::from(steps)).clamp(0, DOOR_STEPS);
        let mut leaves = if self.double_doors { self.linked_leaves(i) } else { Vec::new() };
        leaves.push(i);
        let to = to as f32 / DOOR_STEPS as f32;
        for k in leaves {
            // The other leaf of a pair is never moved against the hand's way, shut while it opens or open while it shuts
            let against = k != i && (to - self.door_states[k].open) * f32::from(steps) < 0.0;
            // A shut leaf pushed shut stays as it was
            if !against && self.door_refused(k).is_none() && !self.door_sealed(k) && !(to <= 0.0 && self.door_states[k].closed()) {
                self.aim_leaf(slot, k, to);
                self.hand_leaves.insert(k);
            }
        }
        ev.append(&mut self.queued);
    }
}

/// The player's own controls of the door ahead: the use key held with the wheel or the mouse, and the pad's notches
#[derive(Debug, Default)]
pub struct DoorControl {
    /// What the door ahead takes, as the last frame found it
    pub at: DoorHandAt,
    /// Zoomed in or aiming down the sights: the wheel, the mouse and the d-pad are the zoom's
    pub zoomed: bool,
    /// The use key the door has, and whether it has moved the door
    held: Option<(binds::Input, bool)>,
    /// The mouse's way not yet made into steps, up the screen counted as opening
    drag: f32,
    /// The hand's move not yet taken by a tick
    steps: i32,
    /// The wheel's part of a step not yet a notch
    turn: f32,
    /// The man whose hand it is
    man: Option<usize>,
}

impl DoorControl {
    /// The frame's finding: what the door ahead takes, the man the player plays where the hand is his to use, and
    /// whether he is zoomed in
    /// Another man, or none (observing, dead, on a ladder, climbing), lets go of a held use key without a press
    pub fn frame(&mut self, at: DoorHandAt, man: Option<usize>, zoomed: bool) {
        if man != self.man {
            (self.held, self.drag, self.turn, self.steps) = (None, 0.0, 0.0, 0);
            self.man = man;
        }
        (self.at, self.zoomed) = (at, zoomed);
    }

    /// The d-pad's tap for `door`, read as it went down
    /// With another door ahead at the release, or none, nothing happens
    pub fn pad_notch(&mut self, open: bool, door: usize) {
        if self.at.pad == Some(door) {
            self.notch(open);
        }
    }

    /// A key bound to use went down: whether the door has it, so that nothing is pressed yet. A pad's button keeps its
    /// press
    pub fn use_down(&mut self, input: binds::Input) -> bool {
        match self.held {
            Some((held, _)) => held == input,
            None if self.at.key && !self.zoomed && !input.is_pad() => {
                self.held = Some((input, false));
                (self.drag, self.turn) = (0.0, 0.0);
                true
            }
            None => false,
        }
    }

    /// It came up: None for a key the door did not have, else whether it was a plain tap, to be pressed now. A tap whose
    /// door is no longer there is dropped
    pub fn use_up(&mut self, input: binds::Input) -> Option<bool> {
        let (_, moved) = self.held.take_if(|h| h.0 == input)?;
        Some(!moved && self.at.key)
    }

    /// The wheel turned by `y` steps, up counted as opening: whether the door took it. A step is a notch, and a smooth
    /// wheel's part steps add up to one
    pub fn wheel(&mut self, y: f32) -> bool {
        match &mut self.held {
            Some((_, moved)) if !self.zoomed => {
                *moved = true;
                self.turn += y;
                let whole = self.turn.trunc();
                self.turn -= whole;
                self.steps += whole as i32 * i32::from(DOOR_NOTCH);
                true
            }
            _ => false,
        }
    }

    /// The mouse moved `dy` pixels down: whether the door has the mouse, and the view stands still
    pub fn mouse(&mut self, dy: f32) -> bool {
        let Some((_, moved)) = &mut self.held else { return false };
        if self.zoomed {
            return false;
        }
        self.drag -= dy;
        if !*moved {
            if self.drag.abs() < DOOR_DRAG_DEAD {
                return true;
            }
            *moved = true;
        }
        let whole = (self.drag / DOOR_PIXELS_PER_STEP).trunc();
        self.drag -= whole * DOOR_PIXELS_PER_STEP;
        self.steps += whole as i32;
        true
    }

    /// A notch, open or shut
    pub fn notch(&mut self, open: bool) {
        self.steps += i32::from(DOOR_NOTCH) * if open { 1 } else { -1 };
    }

    /// The hand's move since it was last taken, for the next tick's input
    pub fn take(&mut self) -> i8 {
        std::mem::take(&mut self.steps).clamp(-DOOR_STEPS, DOOR_STEPS) as i8
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use binds::Input::{PadA, Space};

    fn at_a_door() -> DoorControl {
        DoorControl { at: DoorHandAt { pad: Some(0), key: true }, ..DoorControl::default() }
    }

    #[test]
    fn a_plain_tap_at_a_door_presses_use_when_it_is_let_go() {
        let mut c = at_a_door();
        assert!(c.use_down(Space));
        assert!(c.use_down(Space), "a repeat");
        assert_eq!(c.use_up(Space), Some(true));
        assert_eq!((c.use_up(Space), c.take()), (None, 0));
    }

    #[test]
    fn away_from_a_door_zoomed_in_and_on_the_pad_the_use_key_is_as_it_was() {
        let mut c = at_a_door();
        c.at.key = false;
        assert!(!c.use_down(Space));
        let mut c = at_a_door();
        c.zoomed = true;
        assert!(!c.use_down(Space));
        let mut c = at_a_door();
        assert!(!c.use_down(PadA));
    }

    #[test]
    fn the_wheel_with_use_held_notches_the_door_and_the_release_presses_nothing() {
        let mut c = at_a_door();
        assert!(!c.wheel(1.0), "without the use key the wheel stays the zoom's");
        c.use_down(Space);
        assert!(c.wheel(1.0) && c.wheel(1.0) && c.wheel(-1.0));
        assert_eq!(c.take(), DOOR_NOTCH);
        assert_eq!(c.take(), 0);
        assert_eq!(c.use_up(Space), Some(false));
    }

    #[test]
    fn the_mouse_pushed_forward_opens_the_door_and_a_taps_jitter_does_not() {
        let mut c = at_a_door();
        assert!(!c.mouse(-100.0), "without the use key the mouse turns the view");
        c.use_down(Space);
        assert!(c.mouse(3.0) && c.mouse(-4.0));
        assert_eq!(c.take(), 0);
        assert_eq!(c.use_up(Space), Some(true));
        c.use_down(Space);
        // Up the screen is forward
        assert!(c.mouse(-DOOR_DRAG_DEAD - 40.0));
        assert_eq!(f32::from(c.take()), ((DOOR_DRAG_DEAD + 40.0) / DOOR_PIXELS_PER_STEP).trunc());
        // Once it moves the door, every pixel counts, the part steps kept
        for _ in 0..8 {
            assert!(c.mouse(DOOR_PIXELS_PER_STEP / 4.0));
        }
        assert_eq!(c.take(), -2);
        assert_eq!(c.use_up(Space), Some(false));
    }

    #[test]
    fn the_hosts_rule_gives_a_joined_player_the_hand_and_alone_it_takes_his_setting() {
        // (the doors being free or not is `Sim::free_doors`, which `Sim::door_hand` reads: the host's in a joined game)
        assert!(hand_allowed(true, false) && hand_allowed(true, true));
        assert!(hand_allowed(false, true) && !hand_allowed(false, false));
    }

    #[test]
    fn a_held_use_is_let_go_without_a_press_when_the_man_changes_or_loses_the_hand() {
        for next in [Some(1), None] {
            let mut c = at_a_door();
            c.frame(c.at, Some(0), false);
            assert!(c.use_down(Space));
            c.notch(true);
            c.frame(c.at, next, false);
            assert!(!c.mouse(-200.0) && !c.wheel(1.0), "the mouse and the wheel are free at once: {next:?}");
            assert_eq!((c.use_up(Space), c.take()), (None, 0), "{next:?}");
        }
    }

    #[test]
    fn a_dpad_tap_belongs_to_the_door_it_went_down_at() {
        let mut c = at_a_door();
        c.pad_notch(true, 1);
        assert_eq!(c.take(), 0, "another door is ahead at the release");
        c.at.pad = None;
        c.pad_notch(true, 0);
        assert_eq!(c.take(), 0, "no door is");
        c.at.pad = Some(0);
        c.pad_notch(true, 0);
        assert_eq!(c.take(), DOOR_NOTCH);
    }

    #[test]
    fn a_wheel_event_of_several_steps_gives_as_many_notches_and_part_steps_add_up() {
        let mut c = at_a_door();
        assert!(c.use_down(Space));
        assert!(c.wheel(3.0));
        assert_eq!(c.take(), 3 * DOOR_NOTCH);
        assert!(c.wheel(-0.4) && c.wheel(-0.4));
        assert_eq!(c.take(), 0);
        assert!(c.wheel(-0.4));
        assert_eq!(c.take(), -DOOR_NOTCH);
        assert_eq!(c.use_up(Space), Some(false), "a smooth wheel's part step is no tap");
    }
}
