//! Hand frags under modern handling (par+: handling). By `Sim::frag_fragments` a man is hurt only where a straight
//! line from the blast to the middle of his body or to his eyes is clear: up to 3 m he is dead, and from there to 5 m
//! fragments strike his body parts, each wounding as a pistol's round does, at a strength that falls to nothing.
//!
//! Recordings from before that rule play the table below (`Sim::real_frags` alone), in which a man in the open is
//! likely dead 5 m off and about half are hit at 15 m. The figures of both are in this file only: they are not in the
//! game's files.

use super::*;
use crate::door::{LeafStuff, leaf_stuff_of, main_material};
use crate::gfcm::{Armor, Effect};

/// Metres, then the percent of unhurt standing men in the open a blast puts down (dead or incapacitated), and
/// the percent it hurts at all, down included, each for no, standard and heavy armour. Straight lines between
/// the rows; nothing at or past the last.
const TABLE: [(f32, [f32; 3], [f32; 3]); 4] = [
    (5.0, [80.0, 70.0, 55.0], [97.0, 95.0, 90.0]),
    (10.0, [15.0, 10.0, 5.0], [75.0, 70.0, 60.0]),
    (15.0, [3.0, 2.0, 1.0], [50.0, 45.0, 35.0]),
    (20.0, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
];

/// How far a hand frag reaches a man, metres: no fragment is thrown past this
pub const REACH_METERS: f32 = 5.0;

/// How far the table of older recordings reaches, metres: its last row
const TABLE_REACH_METERS: f32 = 20.0;

/// Up to this far, metres, a man the blast has a line to is dead
const KILL_METERS: f32 = 3.0;

/// The fragments thrown at a man just past `KILL_METERS`
const FRAGMENTS: f32 = 4.0;

/// The body parts a fragment may strike, each with its chances in a hundred: about its share of the outline of a man
/// standing
const PART_ODDS: [(combat::BodyPart, u32); 7] = [
    (combat::BodyPart::Head, 8),
    (combat::BodyPart::Torso, 19),
    (combat::BodyPart::Abdomen, 13),
    (combat::BodyPart::LeftArm, 10),
    (combat::BodyPart::RightArm, 10),
    (combat::BodyPart::LeftLeg, 20),
    (combat::BodyPart::RightLeg, 20),
];

/// The weapon file of the game's standard 9 mm pistol: a fragment of full strength is one of its rounds
const PISTOL: &str = "data/kit/sw_9mm.wpn";

/// Nearer than this the chance is the game chart's or the first row's, whichever is more: at this distance the
/// line to the first row starts
const NEAR_METERS: f32 = 3.0;

/// A man hurt this near is stunned as well
const STUN_METERS: f32 = 10.0;

/// He is stunned at least as the game's stun chart stuns this near
const STUN_AS_METERS: f32 = 6.0;

/// What a shut wooden door leaves of a man's chances to be put down, killed, hurt and stunned (par+: handling)
const WOOD_SHARE: f32 = 0.5;

/// What stands between a hand frag and a point of a man
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FragLine {
    Clear,
    /// A shut wooden door, which weakens the blast
    Wood,
    Stopped,
}

/// The table's chances to be put down and to be hurt at all, 0 to 1, `meters` off in `armor`
fn table(meters: f32, armor: Armor) -> [f32; 2] {
    let k = match armor {
        Armor::Light => 0,
        Armor::Standard => 1,
        Armor::Heavy => 2,
    };
    let row = |r: &(f32, [f32; 3], [f32; 3])| [r.1[k] / 100.0, r.2[k] / 100.0];
    if meters <= TABLE[0].0 {
        return row(&TABLE[0]);
    }
    let Some(i) = TABLE.iter().position(|r| meters < r.0) else { return [0.0; 2] };
    let (a, b) = (&TABLE[i - 1], &TABLE[i]);
    let t = (meters - a.0) / (b.0 - a.0);
    [0, 1].map(|n| row(a)[n] + (row(b)[n] - row(a)[n]) * t)
}

/// What a hand frag does to one man: one roll, not one a point
pub(super) struct FragHit {
    /// His nearest point the blast has a clear line to, and how far above his feet it is
    pub at: V3,
    pub up: f32,
    /// How far that point is, map units
    pub d: f32,
    /// How many of his three points the blast reaches
    pub clear: usize,
    /// How many of those only through a shut wooden door, and how many a shut metal door kept from it
    pub wood: usize,
    pub metal: usize,
    /// The roll, 1 to 10000: low does worst
    pub roll: u32,
    pub health: Effect,
    pub stun: crate::ecm::Stun,
}

impl FragHit {
    /// What the run's log says of it
    pub fn line(&self, now: f32, who: &str, i: usize) -> Event {
        let mut door = String::new();
        if self.wood > 0 && self.wood == self.clear {
            door = ", through a shut wooden door: chances halved".to_string();
        } else if self.wood > 0 {
            door = format!(", {} of them through a shut wooden door", self.wood);
        }
        if self.metal > 0 {
            door = format!(", a shut metal door kept {} of 3 points{door}", self.metal);
        }
        Event::Log(format!("t={now:.2} frag at {who} {i}: {:.1} m, {} of 3 points clear, roll {}: {:?}, stun {:?}{door}", self.d / grenade::UNITS_PER_METER, self.clear, self.roll, self.health, self.stun))
    }
}

/// What a hand frag at `meters` from the middle of a man's body does, beyond a shut wooden door with `wood`: whether it
/// kills him, else how many fragments it throws at him and their strength; none past its reach
pub(super) fn fragments_at(meters: f32, wood: bool) -> Option<(bool, u32, f32)> {
    let share = if meters <= KILL_METERS { 1.0 } else { (REACH_METERS - meters) / (REACH_METERS - KILL_METERS) };
    if share <= 0.0 {
        return None;
    }
    if meters <= KILL_METERS && !wood {
        return Some((true, 0, share));
    }
    let share = if wood { share * WOOD_SHARE } else { share };
    Some((false, (FRAGMENTS * share).ceil() as u32, share))
}

/// The strongest of the stuns of the fragments of one burst that struck a man, with the health result and the part of
/// the fragment that had it: the burst gives him one kick to his aim, one stun and one flinch, this one's
pub(super) type FragStun = Option<(crate::ecm::Stun, crate::gfcm::Effect, combat::BodyPart)>;

fn keep_strongest(worst: &mut FragStun, stun: crate::ecm::Stun, effect: crate::gfcm::Effect, part: combat::BodyPart) {
    if worst.is_none_or(|w| (stun, effect) > (w.0, w.1)) {
        *worst = Some((stun, effect, part));
    }
}

/// What a hand frag does to one man by the rule of the fragments
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FragBurst {
    /// The middle of his body, how far above his feet it is, and how far from the blast, map units
    pub at: V3,
    pub up: f32,
    pub d: f32,
    /// Whether the line to the middle of his body and the line to his eyes are clear
    pub lines: [FragLine; 2],
    /// It kills him, whatever he wears
    pub kills: bool,
    /// The strength of each fragment, a share of a pistol's round
    pub share: f32,
    /// The part each fragment strikes, with its roll on the chart
    pub parts: Vec<(combat::BodyPart, u32)>,
    /// What a man it hurts is stunned as well
    pub stun: crate::ecm::Stun,
}

impl FragBurst {
    /// What the run's log says of it
    pub fn line(&self, now: f32, who: &str, i: usize) -> Event {
        let what = if self.kills {
            "kills".to_string()
        } else {
            let parts: Vec<String> = self.parts.iter().map(|p| format!("{:?}", p.0)).collect();
            format!("{} fragments at {:.0}%: {}", self.parts.len(), self.share * 100.0, parts.join(", "))
        };
        Event::Log(format!("t={now:.2} frag at {who} {i}: {:.1} m, body {:?}, eyes {:?}, {what}", self.d / grenade::UNITS_PER_METER, self.lines[0], self.lines[1]))
    }
}

impl Sim {
    /// Whether hand frags kill near and throw fragments farther (`Sim::frag_fragments`)
    pub fn frag_fragments_on(&self) -> bool {
        self.real_frags_on() && self.frag_fragments
    }

    /// How far a hand frag under modern handling reaches, metres
    pub(super) fn frag_reach_now(&self) -> f32 {
        if self.frag_fragments_on() { REACH_METERS } else { TABLE_REACH_METERS }
    }

    /// The two points of `who` a blast of fragments looks for: the middle of his body as he is posed, and his eyes
    pub(super) fn frag_points(&self, who: Actor) -> [V3; 2] {
        self.climbing_points(who).unwrap_or_else(|| [self.blast_samples(who)[1], self.eyes_of(who)])
    }

    /// The same two points of a man on a ledge or a ladder, of the body as it is drawn climbing, its eyes at its head.
    /// None for any other man, and without the model and the motion to pose him.
    fn climbing_points(&self, who: Actor) -> Option<[V3; 2]> {
        let chars = self.characters.as_ref()?;
        match who {
            // A character's pose has its climbing motion already
            Actor::Npc(i) => {
                self.npcs[i].ladder.and(chars.body(&self.npcs[i]).1)?;
                let [head, hips, _] = self.blast_samples(who);
                Some([hips, head])
            }
            Actor::Player(i) => {
                let p = &self.players[i];
                let (name, frame) = match (p.climbing.and_then(|c| c.ledge), p.ladder) {
                    (Some(ledge), _) => (ledge.band.motion(), Some(ledge.frame())),
                    (None, Some(on)) => crate::ladder::pose_of(on, self.time, self.motion_clock)?,
                    (None, None) => return None,
                };
                let (motion, rig) = (chars.motions.get(name)?, chars.rig.as_ref()?);
                let frames = motion.frames.max(1) as f32;
                let going_up = p.ladder.is_some_and(|on| on.going_up);
                let frame = frame.map_or_else(|| crate::ladder::climb_frame(p.player.pos[1], going_up, frames), |f| f.min(frames - 1.0));
                let (root, rots) = motion.sample(frame);
                let bones = rig.skeleton.pose([0.0, root[1], 0.0], &rots);
                // On a ladder the body is turned to the ladder's face, whichever way he looks
                let look = -dequantize(p.look.0);
                let turned = p.ladder.and_then(|on| self.ladders.get(on.index).map(|l| crate::ladder::blend_yaw(look, -crate::ladder::face_yaw(l.out), crate::ladder::engaged(on.phase, self.time))));
                let place = combat::Placement { pos: p.player.pos, yaw_deg: turned.unwrap_or(look), scale: [1.0; 3] };
                let bone = |name: &str| {
                    let k = rig.skeleton.bones.iter().position(|b| b.name.eq_ignore_ascii_case(name))?;
                    Some(place.to_world(bones.get(k)?.pos))
                };
                Some([bone("Hips")?, bone("Head")?])
            }
        }
    }

    /// The points of player `slot` a hand frag tries: what a man who sees one near him goes by
    pub(crate) fn frag_tries(&self, slot: usize) -> Vec<V3> {
        let who = Actor::Player(slot);
        if self.frag_fragments_on() { self.frag_points(who).to_vec() } else { self.blast_samples(who).to_vec() }
    }

    /// What the hand frag of the class `record` going off at `c` does to `who` by the rule of the fragments: nothing
    /// past its reach, or with no clear line to the middle of his body nor to his eyes. All its rolls are drawn here,
    /// so that every man at the same place gets the same.
    pub(super) fn frag_burst(&mut self, class: &crate::ecm::Explosion, record: &str, c: V3, from_room: Option<u32>, who: Actor) -> Option<FragBurst> {
        let points = self.frag_points(who);
        let d = dist3(c, points[0]);
        if d >= REACH_METERS * grenade::UNITS_PER_METER {
            return None;
        }
        let lines = points.map(|p| self.frag_line(record, from_room, c, p));
        if lines == [FragLine::Stopped; 2] {
            return None;
        }
        let wood = !lines.contains(&FragLine::Clear);
        let (kills, count, share) = fragments_at(d / grenade::UNITS_PER_METER, wood)?;
        let parts = (0..count).map(|_| (self.frag_part(), self.d100())).collect();
        let stun_roll = self.d100();
        let armor = self.armor_of(who).chest;
        let zone = self.blast_judged(class, c, None, points[0]).0;
        let near = self.ecm.evaluate(zone, STUN_AS_METERS, Some(armor.name()), stun_roll).stun;
        let stun = self.frag_stun(class, c, who, points[0], &[d], armor, stun_roll).max(near).max(crate::ecm::Stun::Stunned);
        let feet = match who {
            Actor::Player(i) => self.players[i].player.pos,
            Actor::Npc(i) => self.npc_placement(i).pos,
        };
        Some(FragBurst { at: points[0], up: points[0][1] - feet[1], d, lines, kills, share, parts, stun })
    }

    /// A body part drawn by `PART_ODDS`
    fn frag_part(&mut self) -> combat::BodyPart {
        let mut left = self.d100();
        for (part, odds) in PART_ODDS {
            if left <= odds {
                return part;
            }
            left -= odds;
        }
        combat::BodyPart::Abdomen
    }

    /// What a fragment of strength `share` does to the `part` it strikes from `from` through `armor`, by the roll
    /// `roll`: the charts read as for a round of the pistol that set out with that share of its energy
    fn frag_round_effect(&self, part: combat::BodyPart, from: combat::Facing, share: f32, armor: crate::gfcm::BodyArmor, roll: u32) -> (Option<crate::gfcm::Effect>, crate::ecm::Stun) {
        let round = self.frag_round.get_or_init(|| crate::weapon::read(std::path::Path::new(PISTOL)).ok().and_then(|w| w.ammo));
        let round = round.as_ref().map(|name| (name.clone(), false));
        let energy = self.gunfire.as_ref().zip(round.as_ref()).and_then(|(g, (name, suppressed))| g.ammo(name, *suppressed)).map(|a| a.kill_energy * share);
        self.bullet_effect_by(round.as_ref(), part, from, 0.0, energy, 0.0, armor, roll)
    }

    /// One fragment striking `part` of character `i` from the side `from`: it wounds him as a bullet does, and its stun
    /// is kept in `worst` for the burst's one. One the armour or the chart makes nothing of does nothing at all.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn frag_into_character(&mut self, i: usize, (part, roll): (combat::BodyPart, u32), share: f32, from: combat::Facing, c: V3, at: V3, worst: &mut FragStun, ev: &mut Vec<Event>) -> (crate::gfcm::Effect, HitResult) {
        use crate::gfcm::Effect;
        let (effect, stun) = self.frag_round_effect(part, from, share, self.armor_of(Actor::Npc(i)), roll);
        let result = if effect == Some(Effect::Nothing) {
            HitResult::Ignored
        } else {
            next_rng(&mut self.rng);
            let draw = (self.rng >> 33) as u32;
            let how = self.dying_posture(i);
            if self.spared_by_hostage_god(i) {
                HitResult::Ignored
            } else if let Some(effect) = effect {
                keep_strongest(worst, stun, effect, part);
                let hit = combat::Hit { distance: dist3(c, at), part, facing: from, point: at, zone: combat::zone_of("", part) };
                self.npcs[i].health.apply_hit(&hit, Some(effect), self.time, draw, how)
            } else {
                // With no chart to read, the health a bullet takes by the part struck, by the fragment's strength
                let amount = combat::bullet_damage(None, part, 0.0, 0.0) * share;
                self.npcs[i].health.apply_blast(amount, from, self.time, how)
            }
        };
        let health = effect.unwrap_or(if result == HitResult::Killed { Effect::Dead } else { Effect::Wounded });
        ev.push(Event::Log(format!("t={:.2} frag at character {i}: fragment to the {part:?}: {health:?}", self.time)));
        (health, result)
    }

    /// The one kick, stun and flinch of a burst's fragments on character `i`, who stood `before` it
    pub(super) fn frag_stun_character(&mut self, i: usize, (stun, effect, part): (crate::ecm::Stun, crate::gfcm::Effect, combat::BodyPart), from: combat::Facing, before: combat::NpcState, ev: &mut Vec<Event>) {
        if !self.bullet_stun || self.npcs[i].health.is_dead() {
            return;
        }
        let (_, flinch) = self.bullet_stun_hit(Actor::Npc(i), part, from, stun, Some(effect), ev);
        // A motion the game's files lack is not played
        let flinch = flinch.filter(|&m| self.characters.as_ref().is_none_or(|c| c.motions.contains_key(m)));
        self.npcs[i].health.state = flinch.map_or(before, |motion| combat::NpcState::Reacting { motion, start: self.time });
    }

    /// One fragment striking `part` of player `i` from the side `from`: what a bullet there would do, its stun kept in
    /// `worst` for the burst's one. None where there is no chart to read.
    pub(super) fn frag_into_player(&mut self, i: usize, (part, roll): (combat::BodyPart, u32), share: f32, from: combat::Facing, worst: &mut FragStun, ev: &mut Vec<Event>) -> Option<crate::gfcm::Effect> {
        let (effect, stun) = self.frag_round_effect(part, from, share, self.armor_of(Actor::Player(i)), roll);
        if let Some(effect) = effect.filter(|&e| e != crate::gfcm::Effect::Nothing) {
            keep_strongest(worst, stun, effect, part);
        }
        let what = effect.map_or("struck".to_string(), |e| format!("{e:?}"));
        ev.push(Event::Log(format!("t={:.2} frag at player {i}: fragment to the {part:?}: {what}", self.time)));
        effect
    }

    /// Whether hand frags reach as real ones do
    pub fn real_frags_on(&self) -> bool {
        self.modern_handling && self.real_frags
    }

    /// How far a hand frag can hurt a man, map units: what the men who judge a throw or run from one go by
    pub(crate) fn frag_reach_units(&self) -> f32 {
        let meters = match self.real_frags_on() {
            true => self.frag_reach_now(),
            false => self.ecm.explosion(&crate::equipment::GrenadeDef::frag().explosion).map_or(0.0, |c| c.blast_radius),
        };
        meters * grenade::UNITS_PER_METER
    }

    /// Whether shut doors stand against hand frags by what they are made of
    pub fn frag_doors_on(&self) -> bool {
        self.frag_doors && self.real_frags_on()
    }

    /// What door `d`'s leaf is made of, by the picture of its largest faces; none for an animated object, which is no
    /// door. A leaf stays what it is, so this is worked out once.
    fn leaf_of(&self, d: usize) -> Option<LeafStuff> {
        let all = self.frag_leaves.get_or_init(|| {
            self.doors.iter().map(|door| {
                (!door.anim.is_some_and(|a| a.object)).then(|| {
                    let picture = main_material(&door.leaf);
                    let code = picture.and_then(|m| self.surfaces.get(m).copied().flatten());
                    leaf_stuff_of(code, picture.and_then(|m| self.level.picture(m))).0
                })
            }).collect()
        });
        all.get(d).copied().flatten()
    }

    /// The shut door of `stuff` on the line from the hand frag of the class `record` at `from` to `to`, one that
    /// this blast does not break
    fn frag_leaf(&self, record: &str, room: Option<u32>, from: V3, to: V3, stuff: LeafStuff) -> Option<usize> {
        let found = std::cell::Cell::new(None);
        let which = |d: usize| {
            let it = self.leaf_of(d) == Some(stuff) && !self.blast_breaks_door(d, from, room, record);
            if it {
                found.set(Some(d));
            }
            it
        };
        self.shut_leaf_on_line(room, from, to, &which).then(|| found.get()).flatten()
    }

    /// What stands between the hand frag of the class `record` at `from`, in `room` where that is known, and a man's
    /// point `to`
    pub(super) fn frag_line(&self, record: &str, room: Option<u32>, from: V3, to: V3) -> FragLine {
        if !self.frag_doors_on() {
            return if self.blast_clear(room, from, to) { FragLine::Clear } else { FragLine::Stopped };
        }
        // No door rule of the other blasts speaks first: only what a leaf is made of
        if !self.blast_path_past(room, from, to, 0.0, &|_| false) {
            return FragLine::Stopped;
        }
        if self.frag_leaf(record, room, from, to, LeafStuff::Metal).is_some() {
            FragLine::Stopped
        } else if self.frag_leaf(record, room, from, to, LeafStuff::Wood).is_some() {
            FragLine::Wood
        } else {
            FragLine::Clear
        }
    }

    /// Whether a hand frag's blast gets from `from` to `to`, weakened or not: what the men who judge one go by
    pub(crate) fn frag_clear(&self, record: &str, room: Option<u32>, from: V3, to: V3) -> bool {
        self.frag_line(record, room, from, to) != FragLine::Stopped
    }

    /// For the run's log, what left `who`, within a hand frag's reach, out of it: the picture of what stopped the
    /// first of his points, or, with `walked` false, that there is no way to him through the doorways. None for a man
    /// out of reach
    pub(super) fn frag_left_out(&self, record: &str, c: V3, room: Option<u32>, who: Actor, name: &str, walked: bool) -> Option<Event> {
        let reach = self.frag_reach_now() * grenade::UNITS_PER_METER;
        let split = self.frag_fragments_on();
        let tried: Vec<V3> = if split { self.frag_points(who).to_vec() } else { self.tried_points(who).map(|p| p.0).to_vec() };
        let at = tried.iter().copied().find(|&p| dist3(c, p) < reach)?;
        let i = match who {
            Actor::Player(i) | Actor::Npc(i) => i,
        };
        let why = match (walked, split) {
            (false, _) => "no way through the doorways".to_string(),
            (true, false) => self.frag_stopper(record, room, c, at),
            (true, true) => format!("body: {}, eyes: {}", self.frag_stopper(record, room, c, tried[0]), self.frag_stopper(record, room, c, tried[1])),
        };
        Some(Event::Log(format!("t={:.2} frag at {name} {i}: left out: {why}", self.time)))
    }

    /// The picture of what stops the line from the frag at `from` to `to`
    fn frag_stopper(&self, record: &str, room: Option<u32>, from: V3, to: V3) -> String {
        let picture_of = |m: Option<usize>| m.and_then(|m| self.level.picture(m)).unwrap_or("cover").to_string();
        let dist = dist3(from, to).max(1.0);
        let dir = unit3([to[0] - from[0], to[1] - from[1], to[2] - from[2]]);
        let face = if self.blast_rules {
            self.world.blast_stopper(from, dir, dist, self.line_rooms_from(room, from, to).as_deref(), &|d| !self.frag_doors_on() && self.door_stops_blast(d))
        } else {
            self.world.raycast_hit(from, dir, dist).and_then(|h| h.material)
        };
        if face.is_some() {
            return picture_of(face);
        }
        let metal = self.frag_doors_on().then(|| self.frag_leaf(record, room, from, to, LeafStuff::Metal)).flatten();
        match metal {
            Some(d) => format!("{} (shut metal door)", picture_of(main_material(&self.doors[d].leaf))),
            // The setting that has every shut door stop a blast
            None => "a shut door".to_string(),
        }
    }

    /// Whether a hand frag lying at `at` would reach `who`, for the men who judge a throw: with shut doors standing
    /// against frags, at any of the three points the blast tries, from where it starts; else at `body` alone
    pub(crate) fn frag_would_reach(&self, at: V3, who: Actor, body: V3) -> bool {
        let from = self.frag_judged_from(at);
        if self.frag_fragments_on() {
            return self.frag_lines_reach(crate::equipment::GrenadeDef::frag().class_name(), from, self.frag_points(who));
        }
        let points = if self.frag_doors_on() { self.blast_samples(who) } else { [body; 3] };
        let frag = crate::equipment::GrenadeDef::frag();
        points.iter().any(|&p| dist3(from, p) < self.frag_reach_units() && self.frag_clear(frag.class_name(), None, from, p))
    }

    /// Whether a hand frag going off at `at` would reach the character `i` by the points and the cover the blast itself
    /// goes by, for the men who must spare him
    pub(crate) fn frag_would_reach_character(&self, at: V3, i: usize) -> bool {
        let from = self.frag_judged_from(at);
        let record = crate::equipment::GrenadeDef::frag().class_name().to_string();
        let who = Actor::Npc(i);
        if self.frag_fragments_on() {
            return self.frag_lines_reach(&record, from, self.frag_points(who));
        }
        self.tried_points(who).iter().any(|&(p, _)| {
            dist3(from, p) < self.frag_reach_units() && if self.real_frags_on() { self.frag_clear(&record, None, from, p) } else { self.blast_clear(None, from, p) }
        })
    }

    /// Where the men who judge a hand frag lying at `c` take its blast to start: where it does, with shut doors standing
    /// against frags (par+: handling)
    pub(crate) fn frag_judged_from(&self, c: V3) -> V3 {
        if self.frag_doors_on() { grenade::blast_origin(c) } else { c }
    }

    /// The chances by `frag_chances` of a man with points at `open` map units clear of cover, and at `all` of them
    /// reached, some only through wood
    pub(super) fn mixed_chances(&self, class: &crate::ecm::Explosion, open: &[f32], all: &[f32], armor: Armor) -> [f32; 3] {
        let mut chances = self.frag_chances(class, open, armor);
        if all.len() > open.len() {
            let all = self.frag_chances(class, all, armor);
            chances = [0, 1, 2].map(|k| chances[k] + (all[k] - chances[k]) * WOOD_SHARE);
        }
        chances
    }

    /// As `blast_endangers`, for a hand frag
    pub(crate) fn frag_endangers(&self, record: &str, from: V3, by: usize, man: usize, feet: V3) -> bool {
        if !self.real_frags_on() {
            return self.blast_endangers(record, from, None, by, man, feet);
        }
        if self.god || self.cheats.is_god(man) || !self.blast_hurts(man, self.occupant(by), self.players[by].side) {
            return false;
        }
        let from = self.frag_judged_from(from);
        let moved: V3 = std::array::from_fn(|k| feet[k] - self.players[man].player.pos[k]);
        if self.frag_fragments_on() {
            let points: [V3; 2] = self.frag_points(Actor::Player(man)).map(|p| std::array::from_fn(|k| p[k] + moved[k]));
            return self.frag_lines_reach(record, from, points);
        }
        self.blast_samples(Actor::Player(man)).iter().any(|p| {
            let at: V3 = std::array::from_fn(|k| p[k] + moved[k]);
            dist3(from, at) < self.frag_reach_units() && self.frag_clear(record, None, from, at)
        })
    }

    /// Whether a frag of fragments at `from` would hurt a man whose two points are `points`
    fn frag_lines_reach(&self, record: &str, from: V3, points: [V3; 2]) -> bool {
        dist3(from, points[0]) < self.frag_reach_units() && points.iter().any(|&p| self.frag_clear(record, None, from, p))
    }

    /// The game chart's chances, 0 to 1, over points of a man at `points` map units from the blast, of being put
    /// down, killed outright and hurt at all, in `armor`
    fn chart_chances(&self, class: &crate::ecm::Explosion, points: &[f32], armor: Armor) -> [f32; 3] {
        let mut spared = [1.0f32; 3];
        for &d in points {
            let (zone, reach) = self.blast_judged(class, [0.0; 3], None, [0.0; 3]);
            if d >= reach {
                continue;
            }
            let mut n = [0u32; 3];
            for roll in 1..=100 {
                let health = self.ecm.evaluate(zone, d / grenade::UNITS_PER_METER, Some(armor.name()), roll).health;
                n[0] += u32::from(matches!(health, Effect::Incapacitated | Effect::Dead));
                n[1] += u32::from(health == Effect::Dead);
                n[2] += u32::from(health != Effect::Nothing);
            }
            for k in 0..3 {
                spared[k] *= 1.0 - n[k] as f32 / 100.0;
            }
        }
        spared.map(|s| 1.0 - s)
    }

    /// The chances, 0 to 1, of the man in `armor` to be put down, killed outright and hurt at all by a hand frag that
    /// reaches his points at these distances in map units: the share of his three points scales the table's chances,
    /// and they are never less than the chart's
    fn frag_chances(&self, class: &crate::ecm::Explosion, distances: &[f32], armor: Armor) -> [f32; 3] {
        let Some(d) = distances.iter().copied().min_by(f32::total_cmp) else { return [0.0; 3] };
        let meters = d / grenade::UNITS_PER_METER;
        let share = distances.len() as f32 / 3.0;
        let [mut down, dead, mut hurt] = self.chart_chances(class, distances, armor);
        let mut ours = table(meters, armor);
        // The line from what the original does at 3 m to the first row
        if meters < TABLE[0].0 {
            let three = self.chart_chances(class, &vec![NEAR_METERS * grenade::UNITS_PER_METER; distances.len()], armor);
            let t = ((meters - NEAR_METERS) / (TABLE[0].0 - NEAR_METERS)).clamp(0.0, 1.0);
            ours = [(three[0], ours[0]), (three[2], ours[1])].map(|(near, row)| near.max(row) + (row - near.max(row)) * t);
        }
        down = down.max(ours[0] * share);
        hurt = hurt.max(ours[1] * share).max(down);
        [down, dead, hurt]
    }

    /// The most the game's stun chart gives `who` at the points of him at these distances from the blast at `c`
    fn frag_stun(&self, class: &crate::ecm::Explosion, c: V3, who: Actor, at: V3, distances: &[f32], armor: Armor, roll: u32) -> crate::ecm::Stun {
        let (zone, chart_reach) = self.blast_judged(class, c, None, at);
        let mut stun = crate::ecm::Stun::Nothing;
        for &d in distances.iter().filter(|&&d| d < chart_reach) {
            stun = stun.max(self.ecm.evaluate(zone, d / grenade::UNITS_PER_METER, Some(armor.name()), roll).stun);
            if self.load_pace {
                let front = self.faces_blast(who, c, at);
                stun = stun.max(blast_stun_floor(zone, d / grenade::UNITS_PER_METER, front));
            }
        }
        stun
    }

    /// What the hand frag of the class `record` going off at `c` does to `who`: nothing where all three of his points
    /// are out of its reach or behind cover. A point reached only through a shut wooden door counts for half.
    pub(super) fn frag_hit(&mut self, class: &crate::ecm::Explosion, record: &str, c: V3, from_room: Option<u32>, who: Actor) -> Option<FragHit> {
        let reach = TABLE_REACH_METERS * grenade::UNITS_PER_METER;
        let tried: Vec<(f32, V3, f32, FragLine)> = self.tried_points(who).into_iter()
            .map(|(at, up)| (dist3(c, at), at, up))
            .filter(|p| p.0 < reach)
            .map(|(d, at, up)| (d, at, up, self.frag_line(record, from_room, c, at)))
            .collect();
        let reached: Vec<_> = tried.iter().filter(|p| p.3 != FragLine::Stopped).collect();
        let &&(d, at, up, _) = reached.iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
        let armor = self.armor_of(who).chest;
        let meters = d / grenade::UNITS_PER_METER;
        let distances: Vec<f32> = reached.iter().map(|p| p.0).collect();
        let open: Vec<f32> = reached.iter().filter(|p| p.3 == FragLine::Clear).map(|p| p.0).collect();
        let wood = distances.len() - open.len();
        let [down, dead, hurt] = self.mixed_chances(class, &open, &distances, armor);
        let metal = if self.frag_doors_on() {
            tried.iter().filter(|p| p.3 == FragLine::Stopped && self.frag_leaf(record, from_room, c, p.1, LeafStuff::Metal).is_some()).count()
        } else {
            0
        };
        let roll = 1 + (next_rng(&mut self.rng) >> 33) as u32 % 10000;
        let u = (roll - 1) as f32 / 10000.0;
        let health = if u < dead { Effect::Dead } else if u < down { Effect::Incapacitated } else if u < hurt { Effect::Wounded } else { Effect::Nothing };
        // The stun: the chart's own at each point, and for a man hurt near, at least what it gives at 6 m
        let stun_roll = self.d100();
        let mut stun = self.frag_stun(class, c, who, at, &open, armor, stun_roll);
        // Through wood half as often: with the low half of the roll, where the harm lies too
        if wood > 0 && u < WOOD_SHARE {
            stun = stun.max(self.frag_stun(class, c, who, at, &distances, armor, stun_roll));
        }
        if health != Effect::Nothing && meters <= STUN_METERS {
            let zone = self.blast_judged(class, c, None, at).0;
            let near = self.ecm.evaluate(zone, STUN_AS_METERS, Some(armor.name()), stun_roll).stun;
            stun = stun.max(near).max(crate::ecm::Stun::Stunned);
        }
        Some(FragHit { at, up, d, clear: reached.len(), wood, metal, roll, health, stun })
    }

    /// Whether `who` faces a blast at `c` that reaches him at `at`
    fn faces_blast(&self, who: Actor, c: V3, at: V3) -> bool {
        let place = match who {
            Actor::Player(i) => self.placement(i),
            Actor::Npc(i) => self.npc_placement(i),
        };
        place.facing_of_shot(unit3([at[0] - c[0], at[1] - c[1], at[2] - c[2]])) == combat::Facing::Front
    }
}
