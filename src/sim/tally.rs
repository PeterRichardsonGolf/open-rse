//! What each man did in a mission played alone beyond the results' own counts, and when things
//! happened, for the results file's extra stats (par+: results_stats). The sim only adds to it,
//! never reads it, and it is in no checksum, recording or snapshot: a game plays and replays the
//! same with it. It counts while the round's counting is open (`Sim::count_alone`), by slot.

use super::Sim;
use crate::combat::BodyPart;

/// One man's extra counts
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManTally {
    /// The hits he landed on the living, by the part struck: head, chest, stomach, legs (a hit on
    /// an arm is in none of them)
    pub parts: [u32; 4],
    /// He fired the mission's first operative shot
    pub first_contact: bool,
    /// The mission time of his first shot
    pub contact_at: Option<f32>,
    /// The mission time he first went down for good
    pub died_at: Option<f32>,
    pub flashbangs: u32,
    /// The men his flashbangs stunned: terrorists, hostages and operatives the AI plays
    pub stunned: u32,
    /// Charges he set, and the doors his breaching charges blew open
    pub charges: u32,
    pub doors: u32,
}

/// What a moment of the timeline is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happening {
    /// `who` killed `what` (an events-file id: `p3` an operative, `n4` a character)
    Kill,
    /// `who` took a wound in `what` (the body part)
    Wound,
    /// An objective came about or failed: `what` is its string id and `met` or `failed`
    Objective,
    /// `who` died; `what` is his killer's id when an operative killed him
    Death,
}

/// A moment of the mission, on its clock (sim time)
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub t: f32,
    pub kind: Happening,
    pub who: Option<usize>,
    pub what: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    /// By slot
    pub men: Vec<ManTally>,
    pub timeline: Vec<Moment>,
}

impl Tally {
    /// The counts of the man in `slot` (none yet: all zero)
    pub fn of(&self, slot: usize) -> ManTally {
        self.men.get(slot).cloned().unwrap_or_default()
    }

    /// The timeline by time, moments at one time in the order they were told
    pub fn in_order(&self) -> Vec<Moment> {
        let mut out = self.timeline.clone();
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        out
    }

    fn man(&mut self, slot: usize) -> &mut ManTally {
        if self.men.len() <= slot {
            self.men.resize(slot + 1, ManTally::default());
        }
        &mut self.men[slot]
    }
}

/// The part index of `parts` a hit on `part` counts in
pub fn part_index(part: BodyPart) -> Option<usize> {
    match part {
        BodyPart::Head => Some(0),
        BodyPart::Torso => Some(1),
        BodyPart::Abdomen => Some(2),
        BodyPart::LeftLeg | BodyPart::RightLeg => Some(3),
        BodyPart::LeftArm | BodyPart::RightArm => None,
    }
}

impl Sim {
    pub fn extra_stats(&self) -> &Tally {
        &self.stats_tally
    }

    /// How long the man in `slot` was up in the mission: from counting's start to his death, or to now
    pub fn alive_seconds(&self, slot: usize) -> f32 {
        let start = self.opened.unwrap_or(0.0);
        let end = self.stats_tally.men.get(slot).and_then(|m| m.died_at).unwrap_or(self.time);
        (end - start).max(0.0)
    }

    /// The man in `slot` landed a hit on `part` of someone living
    pub(super) fn tally_part(&mut self, slot: usize, part: BodyPart) {
        if let (true, Some(k)) = (self.tallying(), part_index(part)) {
            self.stats_tally.man(slot).parts[k] += 1;
        }
    }

    /// The man in `slot` fired a round: his first shot is his contact, and the mission's first is first contact
    pub(super) fn tally_shot(&mut self, slot: usize) {
        if !self.tallying() {
            return;
        }
        let now = self.time;
        let first = self.stats_tally.men.iter().all(|m| m.contact_at.is_none());
        let m = self.stats_tally.man(slot);
        if m.contact_at.is_none() {
            m.contact_at = Some(now);
            m.first_contact = first;
        }
    }

    /// A moment of the mission, on its clock
    pub(super) fn tally_moment(&mut self, kind: Happening, who: Option<usize>, what: String) {
        if self.tallying() {
            let t = self.time;
            self.stats_tally.timeline.push(Moment { t, kind, who, what });
        }
    }

    /// The man in `slot` died (`by`: the operative who killed him)
    pub(super) fn tally_death(&mut self, slot: usize, by: Option<usize>) {
        if !self.tallying() {
            return;
        }
        let now = self.time;
        let m = self.stats_tally.man(slot);
        m.died_at.get_or_insert(now);
        self.tally_moment(Happening::Death, Some(slot), by.map(|b| format!("p{b}")).unwrap_or_default());
    }

    /// The man in `slot` threw a flashbang (`flashbangs`), set a charge (`charges`), stunned a man with
    /// a flashbang (`stunned`) or breached a door with a charge (`doors`)
    pub(super) fn tally_count(&mut self, slot: usize, what: fn(&mut ManTally) -> &mut u32) {
        if self.tallying() && slot < self.players.len() {
            *what(self.stats_tally.man(slot)) += 1;
        }
    }

    /// Whether the extra counts are kept now: the round's counting is open in a game where they are used
    fn tallying(&self) -> bool {
        self.counting && self.tally_on
    }

    /// Counting starts again from nothing, with the round's
    pub(super) fn tally_clear(&mut self) {
        self.stats_tally = Tally::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::{CollisionWorld, Params};
    use crate::sim::Config;
    use std::rc::Rc;

    fn sim() -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim
    }

    // The extra counts are kept only where they are used: a game played alone with the extra stats on. With them off,
    // and in a server's rounds, nothing is kept, round after round
    #[test]
    fn the_tally_counts_only_with_the_extra_stats_on() {
        let mut off = sim();
        off.count_alone();
        off.tally_moment(Happening::Kill, Some(0), "n1".into());
        off.tally_count(0, |m| &mut m.flashbangs);
        assert_eq!(off.stats_tally, Tally::default(), "the setting off: nothing kept");
        let mut server = sim();
        for _ in 0..3 {
            server.open_round();
            server.tally_moment(Happening::Kill, Some(0), "n1".into());
        }
        assert!(server.stats_tally.timeline.is_empty(), "a server's rounds keep nothing");
        let mut on = sim();
        on.tally_on = true;
        on.count_alone();
        on.tally_moment(Happening::Kill, Some(0), "n1".into());
        assert_eq!(on.stats_tally.timeline.len(), 1);
    }
}
