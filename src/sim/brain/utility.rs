//! What an elite operative's legs do: each behaviour scores itself from 0 to 1, the best wins,
//! and a choice is held a while so that a member does not flicker between two of near the same
//! worth. The gun is not chosen here: it fights over whatever the legs do.

/// What a member's legs are doing
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Behaviour {
    /// Keeping his place in the file, or carrying out the team's order
    Follow,
    /// Going into a room by the team's entry plan
    Entry,
    /// Going to cover from a threat
    TakeCover,
    /// Getting out of a line of fire or away from a grenade
    Evade,
    /// Covering a teammate who is down or crossing
    CoverMate,
}

impl Behaviour {
    /// Every behaviour, in the order a tie goes by
    pub const ALL: [Behaviour; 5] = [Behaviour::Follow, Behaviour::Entry, Behaviour::TakeCover, Behaviour::Evade, Behaviour::CoverMate];

    /// Its name in the telemetry
    pub fn name(self) -> &'static str {
        match self {
            Behaviour::Follow => "follow",
            Behaviour::Entry => "entry",
            Behaviour::TakeCover => "take_cover",
            Behaviour::Evade => "evade",
            Behaviour::CoverMate => "cover_mate",
        }
    }
}

/// The behaviour a member holds, and since when (game seconds)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub what: Behaviour,
    pub since: f32,
}

/// Ours: how long a new choice is held against one only a little better, seconds. About the
/// time a move to cover or out of a line takes, so a member finishes what it started.
pub const HOLD: f32 = 2.0;

/// Ours: what the held choice gets added to its score while it is held
pub const HOLD_BONUS: f32 = 0.15;

/// Ours: a score at least this high beats any hold: a threat that cannot wait (a grenade at the
/// feet, fire from an unseen shooter)
pub const INTERRUPT: f32 = 0.9;

/// The behaviour a member takes at `now`, from each behaviour's score (one that does not score
/// is not open to him). The highest score wins. Following is always open, at 0 at least. The
/// held choice gets `HOLD_BONUS` until it has been held `HOLD` seconds, unless another scores
/// `INTERRUPT` or more. A tie goes to the behaviour earlier in `Behaviour`'s order.
pub fn choose(scores: &[(Behaviour, f32)], held: Option<Held>, now: f32) -> Held {
    let score_of = |b: Behaviour| -> Option<f32> {
        let own = scores.iter().filter(|(w, _)| *w == b).map(|(_, s)| *s).fold(None, |m: Option<f32>, s| Some(m.map_or(s, |m| m.max(s))));
        if b == Behaviour::Follow { Some(own.unwrap_or(0.0).max(0.0)) } else { own }
    };
    let holding = held.filter(|h| now - h.since < HOLD);
    let interrupted = Behaviour::ALL.iter().any(|&b| holding.is_none_or(|h| h.what != b) && score_of(b).is_some_and(|s| s >= INTERRUPT));
    let mut best: Option<(Behaviour, f32)> = None;
    for b in Behaviour::ALL {
        let Some(mut s) = score_of(b) else { continue };
        if !interrupted && holding.is_some_and(|h| h.what == b) {
            s += HOLD_BONUS;
        }
        if best.is_none_or(|(_, top)| s > top) {
            best = Some((b, s));
        }
    }
    let what = best.map_or(Behaviour::Follow, |(b, _)| b);
    match held {
        Some(h) if h.what == what => h,
        _ => Held { what, since: now },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::brain::hash01;

    #[test]
    fn the_best_score_wins_from_nothing() {
        let h = choose(&[(Behaviour::TakeCover, 0.4), (Behaviour::Evade, 0.7), (Behaviour::CoverMate, 0.2)], None, 5.0);
        assert_eq!(h, Held { what: Behaviour::Evade, since: 5.0 });
        // With nothing scoring, it follows
        assert_eq!(choose(&[], None, 1.0).what, Behaviour::Follow);
        // A negative score never beats following
        assert_eq!(choose(&[(Behaviour::Entry, -0.5)], None, 1.0).what, Behaviour::Follow);
    }

    #[test]
    fn a_held_choice_keeps_against_a_slightly_better_one_for_two_seconds() {
        let scores = [(Behaviour::Follow, 0.5), (Behaviour::TakeCover, 0.6)];
        let held = Some(Held { what: Behaviour::Follow, since: 0.0 });
        assert_eq!(choose(&scores, held, 1.0), Held { what: Behaviour::Follow, since: 0.0 });
        assert_eq!(choose(&scores, held, 2.1), Held { what: Behaviour::TakeCover, since: 2.1 });
    }

    #[test]
    fn an_interrupt_breaks_the_hold() {
        // Held cover with its bonus (0.85 + 0.15) is above the evasion, which interrupts all the same
        let held = Some(Held { what: Behaviour::TakeCover, since: 0.0 });
        let h = choose(&[(Behaviour::TakeCover, 0.85), (Behaviour::Evade, 0.95)], held, 0.1);
        assert_eq!(h, Held { what: Behaviour::Evade, since: 0.1 });
        // Below the interrupt, the hold keeps
        let h = choose(&[(Behaviour::TakeCover, 0.85), (Behaviour::Evade, 0.89)], held, 0.1);
        assert_eq!(h.what, Behaviour::TakeCover);
    }

    #[test]
    fn ties_go_to_the_earlier_behaviour() {
        let h = choose(&[(Behaviour::CoverMate, 0.5), (Behaviour::TakeCover, 0.5), (Behaviour::Entry, 0.5)], None, 0.0);
        assert_eq!(h.what, Behaviour::Entry);
        // Following at 0 against another at 0
        assert_eq!(choose(&[(Behaviour::Evade, 0.0)], None, 0.0).what, Behaviour::Follow);
    }

    #[test]
    fn hash01_is_the_same_for_the_same_inputs_and_in_range() {
        assert_eq!(hash01(3, 120, 7), hash01(3, 120, 7));
        assert_ne!(hash01(3, 120, 7), hash01(3, 121, 7));
        assert_ne!(hash01(3, 120, 7), hash01(4, 120, 7));
        assert_ne!(hash01(3, 120, 7), hash01(3, 120, 8));
        let draws: Vec<f32> = (0..10_000u64).map(|k| hash01(k % 8, k, 0xabc)).collect();
        assert!(draws.iter().all(|v| (0.0..1.0).contains(v)));
        // Spread over the range, not bunched
        let mean = draws.iter().sum::<f32>() / draws.len() as f32;
        assert!((mean - 0.5).abs() < 0.02, "mean {mean}");
        assert!(draws.iter().filter(|v| **v < 0.1).count() > 800);
    }
}
