//! par+: rainbow_ai
//! Our own rule for what of a man can be seen (`Sim::shown_parts`), one rule for Rainbow and terrorists alike: a man is
//! seen by whatever part of him shows, the top of his head included. Where only that top shows, it is a small thing to
//! notice: it has to stay in view for a time that grows with how far off it is.

type V3 = [f32; 3];

/// How long, seconds for each unit of distance, the top of a head has to show before it is noticed: a second at 50 m
const NOTICE_PER_UNIT: f32 = 0.0002;

/// Longer than this, seconds, out of view and the noticing begins again: a few looks of either side
const LOOKED_AWAY: f32 = 0.25;

/// The shares of a man's height, from his feet, at which a hit man is looked for beyond his chest (`any_shows`): the head,
/// a low part and the top
const OTHER_PARTS: [f32; 3] = [0.94, 0.3, 1.0];

/// What one viewer has had the top of in view: who, since when, and when last
#[derive(Clone, Debug, Default)]
pub(crate) struct TopSeen(Vec<(usize, f32, f32)>);

impl TopSeen {
    /// Whether `who`, only the top of whose head shows `dist` off at `now`, is noticed by now
    pub fn noticed(&mut self, who: usize, dist: f32, now: f32) -> bool {
        let need = dist * NOTICE_PER_UNIT;
        let since = match self.0.iter_mut().find(|e| e.0 == who) {
            Some(e) => {
                if now - e.2 > LOOKED_AWAY {
                    e.1 = now;
                }
                e.2 = now;
                e.1
            }
            None => {
                self.0.push((who, now, now));
                now
            }
        };
        now - since >= need
    }

    /// Whether `who`, in view at `now`, `dt` after the viewer's last look, has been so for `need` seconds in all, and
    /// whether this look is the first of this viewing. Only the time he is in view counts; a gap over `LOOKED_AWAY` starts
    /// anew. Between looks the entry's start is moved on by the time out of view.
    pub fn sighted_for(&mut self, who: usize, need: f32, now: f32, dt: f32) -> (bool, bool) {
        let mut first = false;
        let since = match self.0.iter_mut().find(|e| e.0 == who) {
            Some(e) => {
                let gap = now - e.2;
                if gap > LOOKED_AWAY {
                    e.1 = now;
                    first = true;
                } else if gap > 1.5 * dt {
                    e.1 += gap - dt;
                }
                e.2 = now;
                e.1
            }
            None => {
                self.0.push((who, now, now));
                first = true;
                now
            }
        };
        (now - since >= need - 0.5 * dt, first)
    }

    /// Nothing remembered of `who`
    pub fn forget(&mut self, who: usize) {
        self.0.retain(|e| e.0 != who);
    }
}

/// Where a man of whom the top of the head shows is aimed at: a man with his feet at `feet`, `height` tall, his head's
/// middle `head` above them. Between the head and the top where a line is clear there (`clear`), else the top; none
/// where the top does not show.
pub(crate) fn shown_top(feet: V3, head: f32, height: f32, clear: impl Fn(V3) -> bool) -> Option<V3> {
    let at = |up: f32| [feet[0], feet[1] + up, feet[2]];
    if !clear(at(height)) {
        return None;
    }
    let between = at((head + height) / 2.0);
    Some(if clear(between) { between } else { at(height) })
}

/// Whether the head, a low part or the top of a man with his feet at `feet`, `height` tall, shows (`clear`)
pub(crate) fn any_shows(feet: V3, height: f32, clear: impl Fn(V3) -> bool) -> bool {
    OTHER_PARTS.iter().any(|share| clear([feet[0], feet[1] + share * height, feet[2]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_of_a_head_is_noticed_later_the_further_off_it_is() {
        let notices_after = |dist: f32| {
            let mut seen = TopSeen::default();
            (0..600).map(|k| k as f32 / 60.0).find(|&t| seen.noticed(0, dist, t)).expect("noticed")
        };
        assert!(notices_after(770.0) < notices_after(4500.0));
        assert!(notices_after(2000.0) <= 0.5);
    }

    #[test]
    fn looking_away_begins_the_noticing_again() {
        let mut seen = TopSeen::default();
        assert!(!seen.noticed(0, 2000.0, 0.0));
        assert!(!seen.noticed(0, 2000.0, 1.0));
    }
}
