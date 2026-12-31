//! Holding a team's leg under fire (ours): from when a man was last shot at from afar, it says
//! whether he holds where he is, and for how long a team may be held so before its leg goes on.
//! Plain numbers only, so that another side's brain can use it (only the elite operatives do).
//! par+: rainbow_ai

use super::fire::AT_ONCE;

/// Ours (owner 2026-12-25): the longest a team's leg is held under fire at a stretch, seconds, and
/// how long after that it is not held again: his own hold time for a post with no go code
/// par+: rainbow_ai
pub const HOLD_CAP: f32 = 20.0;

/// Whether fire from `dist` units away holds a man: from nearer he pushes on
pub fn from_afar(dist: f32) -> bool {
    dist > AT_ONCE
}

/// Whether a man last shot at from afar at `last` is under fire at `now`, `quiet` seconds without a
/// shot ending it
pub fn under_fire(last: Option<f32>, now: f32, quiet: f32) -> bool {
    last.is_some_and(|t| now - t <= quiet)
}

/// A team's hold: how long it has been held in this stretch, and until when it is not held again.
/// A stretch ends only with `HOLD_CAP` unheld, so that fire with short pauses counts as one
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hold {
    since: Option<f32>,
    spent: f32,
    ended: f32,
    rest_until: f32,
}

impl Hold {
    /// A stretch left off, not run out (the step it held was called off or put by): the time since is not held time
    pub fn break_off(&mut self) {
        self.since = None;
    }

    /// Whether the team holds at `now`, one of its men being under fire or not (`wanted`)
    pub fn step(&mut self, wanted: bool, now: f32) -> bool {
        if now < self.rest_until {
            return false;
        }
        if !wanted {
            if let Some(since) = self.since.take() {
                self.spent += now - since;
                self.ended = now;
            }
            return false;
        }
        if self.since.is_none() && now - self.ended >= HOLD_CAP {
            self.spent = 0.0;
        }
        let since = *self.since.get_or_insert(now);
        if self.spent + (now - since) >= HOLD_CAP {
            (self.since, self.spent, self.rest_until) = (None, 0.0, now + HOLD_CAP);
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stretch_broken_off_does_not_count_when_the_next_begins() {
        let mut hold = Hold::default();
        assert!(hold.step(true, HOLD_CAP));
        hold.break_off();
        assert!(hold.step(true, 3.0 * HOLD_CAP), "the time between is not held time");
    }

    #[test]
    fn fire_from_nearer_than_at_once_does_not_hold_a_man() {
        assert!(!from_afar(AT_ONCE) && from_afar(AT_ONCE + 1.0));
        assert!(!under_fire(None, 1.0, 4.0));
        assert!(under_fire(Some(1.0), 5.0, 4.0) && !under_fire(Some(1.0), 5.1, 4.0));
    }

    #[test]
    fn a_hold_ends_with_the_fire() {
        let mut h = Hold::default();
        assert!(h.step(true, 0.0) && h.step(true, 3.0) && !h.step(false, 4.0) && h.step(true, 5.0));
    }

    #[test]
    fn bursts_a_little_apart_hold_no_longer_than_one_long_one() {
        // fire 4 s on, a second off: the team must still be let go on
        let (mut h, mut held, mut t) = (Hold::default(), 0.0, 0.0);
        while t < 40.0 {
            if h.step(t % 5.0 < 4.0, t) {
                held += 0.125;
            }
            t += 0.125;
        }
        assert!(held <= HOLD_CAP + 1.0, "held {held} s of 40");
    }

    #[test]
    fn a_pause_as_long_as_the_cap_begins_the_count_again() {
        let mut h = Hold::default();
        assert!(h.step(true, 0.0) && h.step(true, 15.0) && !h.step(false, 15.0));
        assert!(h.step(true, 15.0 + HOLD_CAP) && h.step(true, 15.0 + HOLD_CAP + 19.0));
    }

    #[test]
    fn a_hold_lasts_the_cap_at_most_and_is_not_taken_up_again_for_as_long() {
        let mut h = Hold::default();
        assert!(h.step(true, 10.0) && h.step(true, 10.0 + HOLD_CAP - 0.1));
        assert!(!h.step(true, 10.0 + HOLD_CAP));
        assert!(!h.step(true, 10.0 + HOLD_CAP * 2.0 - 0.1));
        assert!(h.step(true, 10.0 + HOLD_CAP * 2.0));
    }
}
