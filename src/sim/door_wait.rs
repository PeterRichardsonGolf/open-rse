//! A man's use of a door: his arm works first, then the leaf turns (`Sim::operating_door`). One use for a man at
//! most; every way a man has to a door by hand starts it here, and `step_door_uses` alone ends it, by turning the
//! leaves as the use itself does. The player's hand on a door (`door_hand`) keeps its own way, and no lock pick,
//! charge or shot waits

use super::*;
use super::doornote::DoorBy;
use crate::work_anim::{Stance, door_motion};

/// What is done to the door when the motion is past
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Work {
    /// The use key's press
    Press,
    /// A terrorist's or a hostage's opening on his way
    Npc,
    /// A team's opening past the use key
    Team,
    /// A door set to an opening (`Sim::set_door_aim`)
    Aim(f32),
    /// A leaf shut out of the way
    Shut(SoundBy),
}

/// One man's use under way
#[derive(Clone, Debug)]
pub(crate) struct DoorUse {
    pub by: DoorBy,
    pub door: usize,
    /// When his motion began, and how long it lasts
    pub began: f32,
    pub seconds: f32,
    pub motion: &'static str,
    work: Work,
}

impl Sim {
    /// How the man `by` stands, for the motion his arm plays: a terrorist has his own, every other man the one of
    /// his stance
    fn door_stance(&self, by: DoorBy) -> Option<Stance> {
        match by {
            DoorBy::Slot(s) => self.players.get(s).map(|p| Stance { crouched: p.player.crouched, terrorist: false }),
            DoorBy::Npc(i) => self.npcs.get(i).map(|n| Stance { crouched: terrorist::kneels(n.stance), terrorist: n.mind.is_some() }),
            DoorBy::Blast(_) | DoorBy::Plate(..) | DoorBy::MissionPlate(..) => None,
        }
    }

    /// Whether the use of `door` by `by` waits: begun now, or he is at one already, when he does nothing else
    /// (a door set to another opening keeps the latest). Not for an animated object, which is used at the press,
    /// nor without the motion's own file
    pub(super) fn wait_for_hand(&mut self, by: DoorBy, door: usize, work: Work) -> bool {
        if !self.operating_door {
            return false;
        }
        if let Some(u) = self.door_uses.iter_mut().find(|u| u.by == by) {
            if u.door == door && matches!(work, Work::Aim(_)) && matches!(u.work, Work::Aim(_)) {
                u.work = work;
            }
            return true;
        }
        if self.doors[door].anim.is_some_and(|a| a.object) {
            return false;
        }
        let Some(at) = self.door_stance(by) else { return false };
        let motion = door_motion(at);
        let seconds = arms::door_seconds(motion, self.motion_clock);
        if seconds <= 0.0 {
            return false;
        }
        self.door_uses.push(DoorUse { by, door, began: self.time, seconds, motion, work });
        true
    }

    /// The use `by` is at
    pub(crate) fn door_use(&self, by: DoorBy) -> Option<&DoorUse> {
        self.door_uses.iter().find(|u| u.by == by)
    }

    /// Whether the man in `slot` has his hand at a door: he fires, throws, reloads and changes nothing, and uses
    /// nothing else
    pub fn door_busy(&self, slot: usize) -> bool {
        self.door_use(DoorBy::Slot(slot)).is_some()
    }

    /// The seconds left of `slot`'s motion at a door
    pub(crate) fn door_wait_left(&self, slot: usize) -> f32 {
        self.door_use(DoorBy::Slot(slot)).map_or(0.0, |u| (u.began + u.seconds - self.time).max(0.0))
    }

    /// `slot` takes the leaf with his own hand: a use of his under way is let go
    pub(super) fn drop_door_use(&mut self, slot: usize) {
        self.door_uses.retain(|u| u.by != DoorBy::Slot(slot));
    }

    fn door_man_down(&self, by: DoorBy) -> bool {
        match by {
            DoorBy::Slot(s) => !self.players.get(s).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0),
            DoorBy::Npc(i) => !self.npcs.get(i).is_some_and(|n| n.in_play() && !n.health.is_dead()),
            DoorBy::Blast(_) | DoorBy::Plate(..) | DoorBy::MissionPlate(..) => true,
        }
    }

    /// The player's own man, walking, has gone as far from the door as ends a lock pick too
    fn walked_off(&self, u: &DoorUse) -> bool {
        let DoorBy::Slot(s) = u.by else { return false };
        let p = &self.players[s];
        !p.ai_played && p.moved_speed > 0.0 && dist3(self.eye(s), self.doors[u.door].center(self.door_states[u.door].open)) >= gadgets::PICK_CANCEL_DIST
    }

    /// The uses under way, a tick on: those whose motion is past its last frame turn their leaves. A man who has
    /// changed his stance begins the other motion from its start
    /// A terrorist's or hostage's own doors are told in `theirs`: their sounds are no noise for the terrorists to
    /// walk to, as when they open at once
    pub(super) fn step_door_uses(&mut self, ev: &mut Vec<Event>, theirs: &mut Vec<Event>) {
        if self.door_uses.is_empty() {
            return;
        }
        let mut done = Vec::new();
        for mut u in std::mem::take(&mut self.door_uses) {
            let Some(at) = self.door_stance(u.by).filter(|_| !self.door_man_down(u.by) && !self.walked_off(&u)) else { continue };
            let motion = door_motion(at);
            if motion != u.motion {
                (u.motion, u.seconds, u.began) = (motion, arms::door_seconds(motion, self.motion_clock), self.time);
            }
            if self.time - u.began > u.seconds {
                done.push(u);
            } else {
                self.door_uses.push(u);
            }
        }
        for u in done {
            match (u.work, u.by) {
                (Work::Press, DoorBy::Slot(s)) => self.press_door_now(s, u.door, ev),
                (Work::Npc, DoorBy::Npc(i)) => self.npc_open_now(i, u.door, theirs),
                (Work::Team, DoorBy::Slot(s)) => self.team_open_now(u.door, s),
                (Work::Aim(amount), DoorBy::Slot(s)) => {
                    // A leaf another man has moved meanwhile is left as he put it
                    if (amount > 0.0) == self.door_states[u.door].closed() && self.door_refused(u.door).is_none() {
                        self.hand_leaves.remove(&u.door);
                        self.aim_leaf(s, u.door, amount);
                    }
                }
                (Work::Shut(from), DoorBy::Npc(i)) => {
                    ev.append(&mut self.queued);
                    self.shut_leaf_now(u.door, DoorBy::Npc(i), from);
                    theirs.append(&mut self.queued);
                }
                (Work::Shut(from), by) => self.shut_leaf_now(u.door, by, from),
                _ => {}
            }
        }
        ev.append(&mut self.queued);
    }
}
