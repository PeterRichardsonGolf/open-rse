//! The team's store of what it sensed. Contacts come only from what a member saw, heard, was shot
//! from, or a teammate's radio; a heard or shot-from contact never carries a terrorist's identity.

type V3 = [f32; 3];

/// How long a teammate's sighting takes to reach the others (ours: a call out and a reply, about
/// half a second)
pub const RADIO_DELAY: f32 = 0.5;
/// How long a report takes to reach another team (ours: it is relayed, so twice a teammate's)
pub const TEAM_RADIO_DELAY: f32 = 1.0;
/// How long a contact may go unsensed before it is lost (ours: the squad's own lose-sight time)
pub const LOST_AFTER: f32 = 0.5;
/// How long a seen contact is remembered (ours: long enough to clear a room, no longer)
pub const FORGET_SEEN: f32 = 30.0;
/// How long a heard contact is remembered (ours: a sound says little, so it fades sooner)
pub const FORGET_HEARD: f32 = 10.0;
/// How long a shot-from contact is remembered (ours: between a sound and a sighting)
pub const FORGET_SHOT: f32 = 15.0;
/// How near a sound must be to an earlier one to be the same contact (ours: about a room's width)
pub const MERGE_HEARD: f32 = 300.0;
/// How many contacts are kept (ours: more than a team can track at once)
pub const MAX_CONTACTS: usize = 16;
/// The least time between two samples of a contact from one member (ours: keeps four samples
/// covering about a second)
const SAMPLE_EVERY: f32 = 0.25;
/// How many samples a contact keeps
const SAMPLES: usize = 4;

/// How a member sensed a contact
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sense {
    Seen,
    Heard,
    ShotFrom,
}

/// One sensing, by member `by`; `npc` only for `Seen`; `room` the room it was in, when the
/// sense says so (a sound's)
#[derive(Clone, Copy, Debug)]
pub struct Sensed {
    pub by: usize,
    pub how: Sense,
    pub npc: Option<usize>,
    pub at: V3,
    pub now: f32,
    pub room: Option<u32>,
}

/// A contact: something the team sensed. Its samples are `(time, place, member)`, newest last.
/// A relayed contact came over another team's radio and has one sample.
#[derive(Clone, Debug)]
pub struct Contact {
    pub id: u32,
    pub npc: Option<usize>,
    pub how: Sense,
    pub first: f32,
    pub last: f32,
    pub lost: bool,
    pub samples: Vec<(f32, V3, usize)>,
    pub relayed: bool,
    /// For a relayed contact, its id in the store it came from
    pub src: Option<u32>,
    /// The room its newest sample was sensed in, when that sense says so (a sound's). For a heard
    /// contact the room is the place: its point is only a hint, the middle of a coarse cell that
    /// may lie in another room, in a wall or off the floor.
    pub room: Option<u32>,
}

/// What a member knows of a contact now
#[derive(Clone, Copy, Debug)]
pub struct Known {
    pub contact: u32,
    pub npc: Option<usize>,
    pub at: V3,
    pub age: f32,
    pub how: Sense,
    pub firsthand: bool,
    pub relayed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StoreEvent {
    NewContact { contact: u32, npc: Option<usize>, by: usize, how: Sense, at: V3, t: f32 },
    LostContact { contact: u32, npc: Option<usize>, t: f32 },
    ShotAt { member: usize, toward: V3, t: f32 },
    ManDown { slot: usize, at: V3, t: f32 },
    Forgot { contact: u32, t: f32 },
}

#[derive(Clone, Debug, Default)]
pub struct SightingStore {
    contacts: Vec<Contact>,
    next_id: u32,
    events: Vec<StoreEvent>,
}

fn dist(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn forget_after(how: Sense) -> f32 {
    match how {
        Sense::Seen => FORGET_SEEN,
        Sense::Heard => FORGET_HEARD,
        Sense::ShotFrom => FORGET_SHOT,
    }
}

fn latest(c: &Contact) -> V3 {
    c.samples.last().map(|s| s.1).unwrap_or([0.0; 3])
}

/// How much a sense says: a sighting most, then being shot at, then a sound
fn strength(how: Sense) -> u8 {
    match how {
        Sense::Seen => 2,
        Sense::ShotFrom => 1,
        Sense::Heard => 0,
    }
}

impl Contact {
    /// Takes a sample, if `by` has none lately; one as strong as the contact's sense (`strong`)
    /// takes the place of `by`'s own from the same moment. Whether it was taken.
    fn add_sample(&mut self, t: f32, at: V3, by: usize, strong: bool) -> bool {
        if let Some(k) = self.samples.iter().position(|s| s.2 == by && s.0 == t).filter(|_| strong) {
            self.samples.remove(k);
            self.samples.push((t, at, by));
            return true;
        }
        if self.samples.iter().any(|s| s.2 == by && t - s.0 < SAMPLE_EVERY) {
            return false;
        }
        if self.samples.len() == SAMPLES {
            self.samples.remove(0);
        }
        self.samples.push((t, at, by));
        true
    }
}

impl SightingStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn contacts(&self) -> &[Contact] {
        &self.contacts
    }

    pub fn take_events(&mut self) -> Vec<StoreEvent> {
        std::mem::take(&mut self.events)
    }

    /// A teammate went down at `at`
    pub fn man_down(&mut self, slot: usize, at: V3, now: f32) {
        self.events.push(StoreEvent::ManDown { slot, at, t: now });
    }

    /// Marks a contact lost if it has gone unsensed for `LOST_AFTER`
    fn lose(&mut self, i: usize, now: f32) {
        let c = &mut self.contacts[i];
        if !c.relayed && !c.lost && now - c.last >= LOST_AFTER {
            c.lost = true;
            self.events.push(StoreEvent::LostContact { contact: c.id, npc: c.npc, t: c.last + LOST_AFTER });
        }
    }

    /// Makes room for one more contact: the oldest `last` goes, the lower id among equals
    fn make_room(&mut self, now: f32) {
        if self.contacts.len() >= MAX_CONTACTS {
            let mut oldest = 0;
            for (i, c) in self.contacts.iter().enumerate() {
                if c.last < self.contacts[oldest].last {
                    oldest = i;
                }
            }
            let gone = self.contacts.remove(oldest);
            self.events.push(StoreEvent::Forgot { contact: gone.id, t: now });
        }
    }

    fn start(&mut self, s: &Sensed) {
        self.make_room(s.now);
        let id = self.next_id;
        self.next_id += 1;
        self.contacts.push(Contact {
            id,
            npc: s.npc,
            how: s.how,
            first: s.now,
            last: s.now,
            lost: false,
            samples: vec![(s.now, s.at, s.by)],
            relayed: false,
            src: None,
            room: s.room,
        });
        self.events.push(StoreEvent::NewContact { contact: id, npc: s.npc, by: s.by, how: s.how, at: s.at, t: s.now });
    }

    /// Takes in one sensing
    pub fn sense(&mut self, mut s: Sensed) {
        // only a sighting carries a terrorist's identity, and a sighting must carry one
        if s.how == Sense::Seen && s.npc.is_none() {
            s.how = Sense::Heard;
        }
        if s.how != Sense::Seen {
            s.npc = None;
        }
        if s.how == Sense::ShotFrom {
            self.events.push(StoreEvent::ShotAt { member: s.by, toward: s.at, t: s.now });
        }
        let found = if s.how == Sense::Seen {
            let npc = s.npc;
            self.contacts.iter().position(|c| !c.relayed && c.npc.is_some() && c.npc == npc)
        } else {
            // dropped into a seen contact sensed lately
            if self.contacts.iter().any(|c| {
                !c.relayed
                    && c.npc.is_some()
                    && s.now - c.last <= LOST_AFTER
                    && dist(latest(c), s.at) <= MERGE_HEARD
            }) {
                return;
            }
            self.contacts
                .iter()
                .position(|c| !c.relayed && c.npc.is_none() && dist(latest(c), s.at) <= MERGE_HEARD)
        };
        match found {
            Some(i) => {
                self.lose(i, s.now);
                let c = &mut self.contacts[i];
                let revived = c.lost;
                c.last = c.last.max(s.now);
                c.lost = false;
                // The stronger sense wins: a shot from where a sound was makes it a shot
                if strength(s.how) > strength(c.how) {
                    c.how = s.how;
                }
                // The room goes with the newest sample: none when that sense gave none
                if c.add_sample(s.now, s.at, s.by, strength(s.how) >= strength(c.how)) {
                    c.room = s.room;
                }
                if revived {
                    let (id, npc, how) = (c.id, c.npc, c.how);
                    self.events.push(StoreEvent::NewContact { contact: id, npc, by: s.by, how, at: s.at, t: s.now });
                }
            }
            None => self.start(&s),
        }
    }

    /// Ages the contacts: loses the unsensed and forgets the old
    pub fn tick(&mut self, now: f32) {
        for i in 0..self.contacts.len() {
            self.lose(i, now);
        }
        let mut i = 0;
        while i < self.contacts.len() {
            let c = &self.contacts[i];
            if now - c.last >= forget_after(c.how) {
                let id = c.id;
                self.contacts.remove(i);
                self.events.push(StoreEvent::Forgot { contact: id, t: now });
            } else {
                i += 1;
            }
        }
    }

    /// What `member` knows now: its own sighting at once, anyone else's once the radio has
    /// carried it, as of that sample
    pub fn known(&self, member: usize, now: f32) -> Vec<Known> {
        let mut out = Vec::new();
        for c in &self.contacts {
            let own = c.samples.iter().rev().find(|s| s.2 == member && !c.relayed);
            let (sample, firsthand) = match own {
                Some(s) if now - s.0 <= LOST_AFTER => (Some(s), true),
                _ => (c.samples.iter().rev().find(|s| now - s.0 >= RADIO_DELAY), false),
            };
            if let Some(s) = sample {
                out.push(Known {
                    contact: c.id,
                    npc: c.npc,
                    at: s.1,
                    age: now - s.0,
                    how: c.how,
                    firsthand,
                    relayed: c.relayed,
                });
            }
        }
        // one entry a terrorist: the team's own contact beats a relayed copy, and of two
        // relayed copies the fresher stays (the lower id on a tie)
        let keep: Vec<bool> = out
            .iter()
            .map(|k| {
                let Some(n) = k.npc else { return true };
                if !k.relayed {
                    return true;
                }
                !out.iter().any(|o| {
                    o.npc == Some(n)
                        && o.contact != k.contact
                        && (!o.relayed || o.age < k.age || (o.age == k.age && o.contact < k.contact))
                })
            })
            .collect();
        let mut it = keep.into_iter();
        out.retain(|_| it.next().unwrap_or(true));
        out
    }

    /// Takes in the samples of `other`'s contacts that are at least `TEAM_RADIO_DELAY` old, as
    /// relayed. Hearing the same radio again changes nothing.
    pub fn hear_radio(&mut self, other: &SightingStore, now: f32) {
        for oc in other.contacts.iter().filter(|c| !c.relayed) {
            let Some(&(t, at, by)) = oc.samples.iter().rev().find(|s| now - s.0 >= TEAM_RADIO_DELAY) else {
                continue;
            };
            if now - t >= forget_after(oc.how) {
                continue;
            }
            match self.contacts.iter().position(|c| c.src == Some(oc.id)) {
                Some(i) => {
                    let c = &mut self.contacts[i];
                    if t > c.last {
                        c.last = t;
                        c.samples = vec![(t, at, by)];
                        c.room = oc.room;
                    }
                }
                None => {
                    // Into a full store only what is newer than the one that would go for it: else the two take each
                    // other's place tick after tick
                    if self.contacts.len() >= MAX_CONTACTS && self.contacts.iter().all(|c| c.last >= t) {
                        continue;
                    }
                    self.make_room(now);
                    let id = self.next_id;
                    self.next_id += 1;
                    self.contacts.push(Contact {
                        id,
                        npc: oc.npc,
                        how: oc.how,
                        first: t,
                        last: t,
                        lost: false,
                        samples: vec![(t, at, by)],
                        relayed: true,
                        src: Some(oc.id),
                        room: oc.room,
                    });
                }
            }
        }
    }

    /// FNV-1a over the contacts in order
    pub fn fingerprint(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut put = |x: u64| {
            for b in x.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        put(self.contacts.len() as u64);
        for c in &self.contacts {
            put(c.id as u64);
            put(c.npc.map_or(u64::MAX, |n| n as u64));
            put(c.how as u64);
            put(c.first.to_bits() as u64);
            put(c.last.to_bits() as u64);
            put(c.lost as u64);
            put(c.relayed as u64);
            put(c.src.map_or(u64::MAX, |n| n as u64));
            put(c.room.map_or(u64::MAX, |n| n as u64));
            for s in &c.samples {
                put(s.0.to_bits() as u64);
                for v in s.1 {
                    put(v.to_bits() as u64);
                }
                put(s.2 as u64);
            }
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: V3 = [0.0, 0.0, 0.0];

    fn seen(by: usize, npc: usize, at: V3, now: f32) -> Sensed {
        Sensed { by, how: Sense::Seen, npc: Some(npc), at, now, room: None }
    }
    fn heard(by: usize, at: V3, now: f32) -> Sensed {
        Sensed { by, how: Sense::Heard, npc: None, at, now, room: None }
    }

    #[test]
    fn a_seen_terrorist_is_firsthand_to_its_spotter_at_once() {
        let mut s = SightingStore::new();
        s.sense(seen(2, 7, [5.0, 0.0, 5.0], 1.0));
        let k = s.known(2, 1.0);
        assert_eq!(k.len(), 1);
        assert!(k[0].firsthand && !k[0].relayed);
        assert_eq!(k[0].npc, Some(7));
        assert_eq!(k[0].age, 0.0);
    }

    #[test]
    fn a_teammate_learns_it_only_after_the_radio_delay() {
        let mut s = SightingStore::new();
        let at = [5.0, 0.0, 5.0];
        s.sense(seen(2, 7, at, 1.0));
        assert!(s.known(3, 1.49).is_empty());
        let k = s.known(3, 1.5);
        assert_eq!(k.len(), 1);
        assert!(!k[0].firsthand);
        assert_eq!(k[0].at, at);
    }

    #[test]
    fn a_contact_fires_new_once_and_lost_once() {
        let mut s = SightingStore::new();
        let mut t = 0.0f32;
        while t < 1.0 {
            s.sense(seen(0, 1, A, t));
            s.tick(t);
            t += 0.125;
        }
        // a gap of 0.3 s, then seen again
        s.tick(1.0 + 0.125);
        s.tick(1.0 + 0.25);
        s.sense(seen(0, 1, A, 1.3125));
        s.tick(1.3125);
        let ev = s.take_events();
        assert_eq!(ev.iter().filter(|e| matches!(e, StoreEvent::NewContact { .. })).count(), 1);
        assert_eq!(ev.iter().filter(|e| matches!(e, StoreEvent::LostContact { .. })).count(), 0);
        // a gap of 0.6 s
        s.tick(1.5);
        s.tick(1.9125);
        let ev = s.take_events();
        assert_eq!(ev.iter().filter(|e| matches!(e, StoreEvent::LostContact { .. })).count(), 1);
        assert_eq!(ev.iter().filter(|e| matches!(e, StoreEvent::NewContact { .. })).count(), 0);
    }

    #[test]
    fn a_heard_contact_has_no_identity_and_merges_nearby() {
        let mut s = SightingStore::new();
        s.sense(heard(0, [0.0, 0.0, 0.0], 1.0));
        s.sense(heard(1, [200.0, 0.0, 0.0], 1.1));
        assert_eq!(s.contacts().len(), 1);
        assert_eq!(s.contacts()[0].npc, None);
        s.sense(heard(1, [900.0, 0.0, 0.0], 1.2));
        assert_eq!(s.contacts().len(), 2);
    }

    #[test]
    fn a_shot_from_merging_into_a_heard_contact_makes_it_a_shot_from() {
        let mut s = SightingStore::new();
        s.sense(Sensed { by: 3, how: Sense::Heard, npc: None, at: [0.0, 0.0, 0.0], now: 2.0, room: Some(9) });
        s.sense(Sensed { by: 3, how: Sense::ShotFrom, npc: None, at: [200.0, 0.0, 0.0], now: 2.0, room: None });
        let c = s.contacts();
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(c[0].how, Sense::ShotFrom, "the stronger sense wins: {c:?}");
        assert_eq!(c[0].samples.last().unwrap().1, [200.0, 0.0, 0.0], "the line point is the newest: {c:?}");
        assert_eq!(c[0].samples.iter().filter(|x| x.2 == 3 && x.0 == 2.0).count(), 1, "one sample of that member's tick: {c:?}");
        assert_eq!(c[0].room, None, "the room of the heard sound no longer holds: {c:?}");
        // And a weaker sense never lowers it
        s.sense(Sensed { by: 4, how: Sense::Heard, npc: None, at: [100.0, 0.0, 0.0], now: 2.5, room: Some(9) });
        assert_eq!(s.contacts()[0].how, Sense::ShotFrom);
        // It is forgotten as a shot is, not as a sound
        s.tick(2.5 + FORGET_HEARD + 0.1);
        assert_eq!(s.contacts().len(), 1, "forgotten as a sound");
    }

    #[test]
    fn a_heard_contact_near_a_seen_one_is_dropped_into_it() {
        let mut s = SightingStore::new();
        s.sense(seen(0, 3, A, 1.0));
        s.sense(heard(1, [100.0, 0.0, 0.0], 1.2));
        assert_eq!(s.contacts().len(), 1);
        assert_eq!(s.contacts()[0].npc, Some(3));
    }

    #[test]
    fn contacts_are_forgotten_on_time() {
        let mut s = SightingStore::new();
        s.sense(seen(0, 1, A, 0.0));
        s.sense(heard(0, [5000.0, 0.0, 0.0], 0.0));
        s.tick(9.9);
        assert_eq!(s.contacts().len(), 2);
        s.tick(10.0);
        assert_eq!(s.contacts().len(), 1);
        s.tick(29.9);
        assert_eq!(s.contacts().len(), 1);
        s.tick(30.0);
        assert!(s.contacts().is_empty());
        let n = s.take_events().iter().filter(|e| matches!(e, StoreEvent::Forgot { .. })).count();
        assert_eq!(n, 2);
    }

    #[test]
    fn shots_are_forgotten_after_their_own_time() {
        let mut s = SightingStore::new();
        s.sense(Sensed { by: 0, how: Sense::ShotFrom, npc: None, at: A, now: 0.0, room: None });
        s.tick(14.9);
        assert_eq!(s.contacts().len(), 1);
        s.tick(15.0);
        assert!(s.contacts().is_empty());
    }

    #[test]
    fn the_oldest_goes_when_full() {
        let mut s = SightingStore::new();
        for i in 0..=MAX_CONTACTS {
            s.sense(seen(0, i, A, 1.0));
        }
        assert_eq!(s.contacts().len(), MAX_CONTACTS);
        assert!(s.contacts().iter().all(|c| c.id != 0));
        assert!(s.take_events().iter().any(|e| matches!(e, StoreEvent::Forgot { contact: 0, .. })));
    }

    #[test]
    fn another_teams_contacts_arrive_relayed_after_the_team_delay() {
        let mut a = SightingStore::new();
        let mut b = SightingStore::new();
        let at = [5.0, 0.0, 5.0];
        a.sense(seen(2, 7, at, 1.0));
        b.hear_radio(&a, 1.9);
        assert!(b.contacts().is_empty());
        b.hear_radio(&a, 2.0);
        let k = b.known(0, 2.0);
        assert_eq!(k.len(), 1);
        assert!(k[0].relayed && !k[0].firsthand);
        assert_eq!(k[0].at, at);
    }

    #[test]
    fn hearing_the_radio_twice_changes_nothing() {
        let mut a = SightingStore::new();
        let mut b = SightingStore::new();
        a.sense(seen(2, 7, A, 1.0));
        b.hear_radio(&a, 3.0);
        let f = b.fingerprint();
        b.hear_radio(&a, 3.0);
        assert_eq!(f, b.fingerprint());
        assert_eq!(b.contacts().len(), 1);
    }

    #[test]
    fn nothing_enters_the_store_but_what_was_sensed() {
        let mut s = SightingStore::new();
        s.man_down(3, A, 1.0);
        assert!(s.contacts().is_empty());
        assert!(matches!(s.take_events()[..], [StoreEvent::ManDown { slot: 3, .. }]));
    }

    #[test]
    fn a_sample_is_kept_at_most_every_quarter_second() {
        let mut s = SightingStore::new();
        for i in 0..40 {
            s.sense(seen(0, 1, A, i as f32 * (1.0 / 60.0)));
        }
        assert!(s.contacts()[0].samples.len() <= 4);
    }

    #[test]
    fn a_heard_or_shot_contact_never_carries_identity() {
        let mut s = SightingStore::new();
        s.sense(Sensed { by: 0, how: Sense::Heard, npc: Some(4), at: A, now: 1.0, room: None });
        s.sense(Sensed { by: 0, how: Sense::ShotFrom, npc: Some(5), at: [5000.0, 0.0, 0.0], now: 1.0, room: None });
        s.sense(Sensed { by: 0, how: Sense::Seen, npc: None, at: [9000.0, 0.0, 0.0], now: 1.0, room: None });
        assert!(s.contacts().iter().all(|c| c.npc.is_none()));
        // so a later sighting of that terrorist is its own contact
        s.sense(seen(0, 4, [20000.0, 0.0, 0.0], 2.0));
        assert_eq!(s.contacts().iter().filter(|c| c.npc == Some(4)).count(), 1);
    }

    #[test]
    fn known_gives_one_entry_for_a_terrorist_the_team_and_a_radio_both_report() {
        let mut a = SightingStore::new();
        let mut b = SightingStore::new();
        b.sense(seen(2, 7, [100.0, 0.0, 0.0], 1.0));
        a.sense(seen(0, 7, [200.0, 0.0, 0.0], 1.0));
        a.hear_radio(&b, 3.0);
        assert_eq!(a.contacts().len(), 2);
        let k = a.known(1, 3.0);
        assert_eq!(k.len(), 1);
        assert!(!k[0].relayed);
        assert_eq!(k[0].at, [200.0, 0.0, 0.0]);
    }

    #[test]
    fn of_two_relayed_copies_the_fresher_wins() {
        let mut b = SightingStore::new();
        let mut c = SightingStore::new();
        b.sense(seen(2, 7, [100.0, 0.0, 0.0], 1.0));
        c.sense(seen(3, 7, [300.0, 0.0, 0.0], 2.0));
        let mut a = SightingStore::new();
        a.hear_radio(&b, 4.0);
        a.hear_radio(&c, 4.0);
        let k = a.known(0, 4.0);
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].at, [300.0, 0.0, 0.0]);
    }

    #[test]
    fn a_relayed_sample_past_its_forget_time_is_not_imported() {
        let mut a = SightingStore::new();
        let mut b = SightingStore::new();
        a.sense(Sensed { by: 0, how: Sense::Heard, npc: None, at: A, now: 0.0, room: None });
        b.hear_radio(&a, 10.0);
        assert!(b.contacts().is_empty());
        b.hear_radio(&a, 10.5);
        assert!(b.contacts().is_empty());
        assert!(b.take_events().is_empty());
    }
    // A store holds `MAX_CONTACTS`. With more than that on the radio, hearing it again must not throw out one
    // contact for another and take it back the next tick
    #[test]
    fn hearing_more_than_a_store_holds_does_not_make_and_drop_contacts_tick_after_tick() {
        let (mut ours, mut theirs) = (SightingStore::new(), SightingStore::new());
        for i in 0..MAX_CONTACTS {
            ours.sense(seen(0, i, [i as f32 * 1000.0, 0.0, 0.0], 2.0 + i as f32 * 0.01));
        }
        // One older than all of ours, and one newer
        theirs.sense(seen(4, 40, [90000.0, 0.0, 0.0], 1.0));
        theirs.sense(seen(4, 41, [95000.0, 0.0, 0.0], 3.0));
        ours.hear_radio(&theirs, 4.5);
        let held: Vec<Option<usize>> = ours.contacts().iter().map(|c| c.npc).collect();
        assert!(held.contains(&Some(41)) && !held.contains(&Some(40)) && !held.contains(&Some(0)), "the newest are kept: {held:?}");
        ours.take_events();
        let before = ours.fingerprint();
        for _ in 0..10 {
            ours.hear_radio(&theirs, 4.5);
        }
        assert_eq!(ours.take_events(), Vec::new());
        assert_eq!(ours.fingerprint(), before);
    }
}
