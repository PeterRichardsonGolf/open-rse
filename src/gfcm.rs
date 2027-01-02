//! The gunfire combat model (`data/kit/gfcm.txt`): what a bullet does to whoever it hits, as the
//! original works it out. Each kind of ammunition (a name, and whether it is fired through a
//! suppressor) leaves the muzzle with so much kill energy, which falls off with the distance
//! flown. The energy that reaches the target, held to the kill chart's lowest and highest, picks a
//! row of the chart, and a roll out of 100 picks, for the part of the body hit, what it does:
//! nothing, a wound, or incapacitating or killing them. A shot to the face rolls twice as high
//! (but on a face in heavy armor), and one from the side half as high again, except to the legs.
//!
//! Body armor (`BodyArmor`, from the kit's armor file) takes a share of the kill energy that
//! reaches the part of the body it covers, before the chart is read: each kind of ammunition
//! lists, for standard and for heavy armor, the share each part's armor takes. Light armor takes
//! none, and so does any part a list leaves out (the legs and arms, in the game's file).
//!
//! What the result does to a person is the wound rule (`wound_limit`): a wound adds to their
//! wounds, and so many of them, by their Stamina, put them down.
//!
//! A bullet has a stun energy too, from the kill energy it did not leave in them and the stun energy of its
//! ammunition, to which armor gives back part of what it takes; the stun chart, read with the same roll, says
//! whether it stuns, dazes or wounds (`stun_worn`; what that does to a person is `sim::bullet_stun`).

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::combat::{BodyPart, Facing};
use crate::ecm::Stun;
use crate::mission::Difficulty;

/// One kind of ammunition, as the chart's list has it
#[derive(Clone, Debug, PartialEq)]
pub struct Ammo {
    /// As weapon files name it: `9mmP(FMJ)`
    pub name: String,
    /// Fired through a suppressor: the chart lists most kinds twice, plain and suppressed
    pub suppressed: bool,
    /// How hard a door stops it, the first number of its record: a door takes its resistance
    /// times this from the bullet's energy (see `crate::door::pierces`). 0.26 for 9mm FMJ, 3.0
    /// for 9mm JHP: a hollow point spends far more of itself on the door.
    pub penetration: f32,
    pub kill_energy: f32,
    /// How far, in meters, it can kill
    pub max_kill_range: f32,
    /// The energy lost over `d` meters is `d * range_loss + d * d * range_loss_squared`
    pub range_loss: f32,
    pub range_loss_squared: f32,
    /// The stun energy it leaves the muzzle with, and how far, in meters, it can stun
    pub stun_energy: f32,
    pub max_stun_range: f32,
    /// The share of the kill energy not spent on the target that becomes stun energy
    pub kill_to_stun: f32,
    /// The stun energy lost over `d` meters is `d * stun_loss + d * d * stun_loss_squared`
    pub stun_loss: f32,
    pub stun_loss_squared: f32,
    /// For each kind of armor (`Armor`, light first) and each part of the body (head, chest,
    /// abdomen, legs, arms): the share of the kill energy the armor takes, and how much of that
    /// share becomes stun energy. None for a part or a kind the list leaves out (light armor, in
    /// the game's file).
    pub armor: [[(f32, f32); 5]; 3],
}

/// A kind of body armor, as the chart names them: "light armor", "standard armor", "heavy armor"
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Armor {
    #[default]
    Light,
    Standard,
    Heavy,
}

impl Armor {
    /// The kind the chart or an armor file names, in any case; none for another name
    pub fn from_name(name: &str) -> Option<Armor> {
        [Armor::Light, Armor::Standard, Armor::Heavy].into_iter().find(|a| a.name().eq_ignore_ascii_case(name.trim()))
    }

    pub fn name(self) -> &'static str {
        match self {
            Armor::Light => "light armor",
            Armor::Standard => "standard armor",
            Armor::Heavy => "heavy armor",
        }
    }
}

/// What a person wears on each part of the body, as an armor file (`medium_black.eq`, a type
/// `BodyArmor`) lists it: the chest, the stomach, the legs (which cover the arms too) and the head
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BodyArmor {
    pub chest: Armor,
    pub abdomen: Armor,
    pub legs: Armor,
    pub head: Armor,
}

impl BodyArmor {
    /// Light armor all over: what the chart lists nothing for, so a bullet keeps all its energy
    pub const LIGHT: BodyArmor = BodyArmor { chest: Armor::Light, abdomen: Armor::Light, legs: Armor::Light, head: Armor::Light };

    /// The armor on the `part` of the body struck: an arm is the legs' armor
    pub fn on(&self, part: BodyPart) -> Armor {
        match part {
            BodyPart::Head => self.head,
            BodyPart::Torso => self.chest,
            BodyPart::Abdomen => self.abdomen,
            BodyPart::LeftLeg | BodyPart::RightLeg | BodyPart::LeftArm | BodyPart::RightArm => self.legs,
        }
    }
}

/// What a bullet does to a person
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Effect {
    Nothing,
    Wounded,
    Incapacitated,
    Dead,
}

/// A row of the kill chart: for energy between `min` and `max`, the rolls out of 100 that do
/// each thing to each part of the body (head, chest, abdomen, legs, arms)
#[derive(Clone, Debug, PartialEq)]
struct Row {
    min: f32,
    max: f32,
    /// What it does to a thing not a person, a pane of glass (the kill chart's "non-human damage
    /// amount"; 0 in the stun chart)
    thing: u32,
    parts: [Vec<(Effect, u32, u32)>; 5],
}

/// A row of the stun chart: for stun energy between `min` and `max`, the rolls out of 100 that do each thing to
/// each part of the body
#[derive(Clone, Debug, PartialEq)]
struct StunRow {
    min: f32,
    max: f32,
    parts: [Vec<(Stun, u32, u32)>; 5],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gunfire {
    pub ammo: Vec<Ammo>,
    stun: Vec<StunRow>,
    kill: Vec<Row>,
}

/// The chart's words, with quoted ones ("no effect") kept whole and comments left out
pub(crate) fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("");
        let mut rest = line.trim();
        while !rest.is_empty() {
            if let Some(quoted) = rest.strip_prefix('"') {
                let end = quoted.find('"').unwrap_or(quoted.len());
                out.push(quoted[..end].to_string());
                rest = quoted.get(end + 1..).unwrap_or("").trim_start();
            } else {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                out.push(rest[..end].to_string());
                rest = rest[end..].trim_start();
            }
        }
    }
    out
}

pub fn read(path: &Path) -> Result<Gunfire> {
    let bytes = crate::gamedata::read(path).with_context(|| format!("could not read {}", path.display()))?;
    parse(&String::from_utf8_lossy(&bytes)).with_context(|| format!("{}", path.display()))
}

/// The chart from every place of the search path that has one (the most important first, as `gamedata::read_every` gives
/// them), read from the least important up. A kind of ammunition in more than one is as the last has it. A file that ends
/// after its ammunition, as a mod's that only brings more kinds, leaves the charts the files before it gave. None without a
/// kill chart in any.
pub fn layered(files: &[Vec<u8>]) -> Option<Gunfire> {
    let mut all = Gunfire { ammo: Vec::new(), stun: Vec::new(), kill: Vec::new() };
    for file in files.iter().rev() {
        let mut one = Gunfire { ammo: Vec::new(), stun: Vec::new(), kill: Vec::new() };
        let whole = parse_into(&String::from_utf8_lossy(file), &mut one);
        for a in one.ammo {
            match all.ammo.iter_mut().find(|b| b.suppressed == a.suppressed && b.name.eq_ignore_ascii_case(&a.name)) {
                Some(b) => *b = a,
                None => all.ammo.push(a),
            }
        }
        if whole.is_ok() {
            (all.stun, all.kill) = (one.stun, one.kill);
        }
    }
    (!all.kill.is_empty()).then_some(all)
}

pub fn parse(text: &str) -> Result<Gunfire> {
    let mut all = Gunfire { ammo: Vec::new(), stun: Vec::new(), kill: Vec::new() };
    parse_into(text, &mut all)?;
    Ok(all)
}

/// Reads the chart `text` into `out`, which keeps the ammunition read before an error
fn parse_into(text: &str, out: &mut Gunfire) -> Result<()> {
    let words = words(text);
    let mut at = 0;
    let mut next = || -> Result<&str> {
        let w = words.get(at).context("the chart ends early")?;
        at += 1;
        Ok(w.as_str())
    };
    let number = |w: &str| -> Result<f32> { w.parse().with_context(|| format!("{w} is not a number")) };
    if next()? != "BeginList" {
        bail!("no list of ammunition");
    }
    // Each kind: its name, whether suppressed, a special effect, then how much a door it meets
    // takes from it (the file's own format comment leaves this number out), the kill and stun
    // energy, the ranges they reach, and how they fall off
    loop {
        let name = next()?.to_string();
        if name == "EndList" {
            break;
        }
        let suppressed = number(next()?)? != 0.0;
        next()?;
        let mut v = [0.0; 10];
        for x in &mut v {
            *x = number(next()?)?;
        }
        // The armor list: each kind's name, then a list of the parts it covers, each with the
        // share of the kill energy it takes and how much of that becomes stun
        let mut armor = [[(0.0, 0.0); 5]; 3];
        if next()? != "BeginList" {
            bail!("{name}: no list of armor");
        }
        loop {
            let kind = next()?;
            if kind == "EndList" {
                break;
            }
            // A kind the game does not name (a mod's) is no armor anyone can wear: its list is passed over
            let kind = Armor::from_name(kind);
            if next()? != "BeginList" {
                bail!("{name}: no list of parts for an armor");
            }
            loop {
                let part = next()?;
                if part == "EndList" {
                    break;
                }
                let i = PARTS.iter().position(|p| p.eq_ignore_ascii_case(part)).with_context(|| format!("{name}: no body part {part}"))?;
                let share = (number(next()?)?, number(next()?)?);
                if let Some(kind) = kind {
                    armor[kind as usize][i] = share;
                }
            }
        }
        out.ammo.push(Ammo { name, suppressed, penetration: v[0], kill_energy: v[1], stun_energy: v[2], max_kill_range: v[3], max_stun_range: v[4], range_loss_squared: v[5], range_loss: v[6], kill_to_stun: v[7], stun_loss_squared: v[8], stun_loss: v[9], armor });
    }
    // The stun chart, then the kill chart, whose rows have one more number
    out.stun = chart(&mut next, false, |state| match state {
        "stunned" => Stun::Stunned,
        "dazed" => Stun::Dazed,
        "wounded" => Stun::Wounded,
        _ => Stun::Nothing,
    })?
    .into_iter()
    .map(|(min, max, _, parts)| StunRow { min, max, parts })
    .collect();
    out.kill = chart(&mut next, true, |state| match state {
        "wounded" => Effect::Wounded,
        "incapacitated" => Effect::Incapacitated,
        "dead" => Effect::Dead,
        _ => Effect::Nothing,
    })?
    .into_iter()
    .map(|(min, max, thing, parts)| Row { min, max, thing, parts })
    .collect();
    Ok(())
}

/// The chart's parts of the body, in its order
const PARTS: [&str; 5] = ["head", "chest", "abdomen", "legs", "arms"];

/// A chart's rows: the energies each spans, its number for a thing not a person (the kill chart's), and each
/// part's states, as `state` names them, with their rolls
#[allow(clippy::type_complexity)]
fn chart<'a, T>(next: &mut impl FnMut() -> Result<&'a str>, kill: bool, state: impl Fn(&str) -> T) -> Result<Vec<(f32, f32, u32, [Vec<(T, u32, u32)>; 5])>> {
    if next()? != "BeginChart" {
        bail!("no chart");
    }
    let number = |w: &str| -> Result<f32> { w.parse().with_context(|| format!("{w} is not a number")) };
    let mut rows = Vec::new();
    loop {
        let first = next()?;
        if first == "EndChart" {
            return Ok(rows);
        }
        let (min, max) = (number(first)?, number(next()?)?);
        // What it does to something not a person
        let thing = if kill { number(next()?)? as u32 } else { 0 };
        next()?; // BeginList
        let mut parts: [Vec<(T, u32, u32)>; 5] = std::array::from_fn(|_| Vec::new());
        loop {
            let part = next()?;
            if part == "EndList" {
                break;
            }
            let i = PARTS.iter().position(|p| p.eq_ignore_ascii_case(part))
                .with_context(|| format!("no body part {part}"))?;
            next()?; // BeginList
            loop {
                let word = next()?;
                if word == "EndList" {
                    break;
                }
                let state = state(&word.to_ascii_lowercase());
                let (lo, hi) = (number(next()?)? as u32, number(next()?)? as u32);
                parts[i].push((state, lo, hi));
            }
        }
        rows.push((min, max, thing, parts));
    }
}

/// The chart's part of the body for a part struck: head, chest, abdomen, legs, arms
fn region(part: BodyPart) -> usize {
    match part {
        BodyPart::Head => 0,
        BodyPart::Torso => 1,
        BodyPart::Abdomen => 2,
        BodyPart::LeftLeg | BodyPart::RightLeg => 3,
        BodyPart::LeftArm | BodyPart::RightArm => 4,
    }
}

/// How much more of a round a person's part takes by the side it comes in from (front, left, behind, right), for
/// each part of the body in the chart's order
const SIDE_FACTOR: [[f32; 4]; 5] = [[1.0, 0.8, 1.0, 0.8], [1.0, 1.25, 1.0, 1.25], [1.0, 1.15, 1.0, 1.15], [1.0; 4], [1.0; 4]];

/// How thick each part of the body is to a round, in light, standard and heavy armor, in the chart's order of parts
const THICKNESS: [[f32; 3]; 5] = [[600.0, 650.0, 675.0], [650.0, 675.0, 700.0], [450.0, 600.0, 650.0], [400.0; 3], [350.0; 3]];

/// The side's place in `SIDE_FACTOR`
fn side(from: Facing) -> usize {
    match from {
        Facing::Front => 0,
        Facing::Left => 1,
        Facing::Back => 2,
        Facing::Right => 3,
    }
}

/// The roll out of 100 a shot to the `part` of someone, from the side `from`, goes on the chart
/// with: twice the `roll` for one to the head from in front, unless the `armor` on the part
/// struck is heavy, half as much again for one from either side to anything but the legs, never
/// above 100
pub fn roll_for(roll: u32, part: BodyPart, from: Facing, armor: Armor) -> u32 {
    let roll = match (region(part), from) {
        (0, Facing::Front) if armor != Armor::Heavy => roll * 2,
        (0, Facing::Front) => roll,
        (3, _) => roll,
        (_, Facing::Left | Facing::Right) => (roll as f32 * 1.5) as u32,
        _ => roll,
    };
    roll.min(100)
}

impl Gunfire {
    /// The kind of ammunition a weapon fires: the one of its name fired through a suppressor,
    /// or not, as the weapon is
    pub fn ammo(&self, name: &str, suppressed: bool) -> Option<&Ammo> {
        self.ammo.iter().find(|a| a.name.eq_ignore_ascii_case(name) && a.suppressed == suppressed)
    }

    /// The loud round a quiet rifle round is the subsonic kind of, by the chart's own names: the quiet one is the loud
    /// one's name with `SS` before the kind (`5.56x45mmSS(FMJ)` beside `5.56x45mm(FMJ)`). None for any other round, and
    /// where the chart lacks either of the two
    pub fn loud_of(&self, name: &str) -> Option<&str> {
        let at = name.to_ascii_lowercase().find("ss(")?;
        self.ammo(name, true)?;
        let loud = format!("{}{}", &name[..at], &name[at + 2..]);
        self.ammo(&loud, false).map(|a| a.name.as_str())
    }

    /// The kill energy `ammo` still has after `meters`, none past its reach
    pub fn energy(ammo: &Ammo, meters: f32) -> f32 {
        Self::energy_from(ammo, ammo.kill_energy, meters)
    }

    /// As `energy`, for a bullet that set out with `start` instead of its muzzle energy: one
    /// that went through a door goes on with what the door left it, and loses as much over the
    /// distance flown as any other. Not held to the chart: see `held_energy`.
    pub fn energy_from(ammo: &Ammo, start: f32, meters: f32) -> f32 {
        if meters > ammo.max_kill_range {
            return 0.0;
        }
        start - (meters * ammo.range_loss + meters * meters * ammo.range_loss_squared)
    }

    /// The energy a bullet of `ammo` that set out with `start` has after `meters`, as a door it
    /// strikes takes from it: none past its reach; within it, `energy_from` held at or above the
    /// kill chart's lowest energy and at or below `start`. A round nearly spent still has that least
    /// energy, so a door of no resistance lets it through.
    pub fn held_energy(&self, ammo: &Ammo, start: f32, meters: f32) -> f32 {
        if meters > ammo.max_kill_range {
            return 0.0;
        }
        let lowest = self.kill.iter().map(|r| r.min).fold(f32::INFINITY, f32::min);
        if !lowest.is_finite() {
            return 0.0;
        }
        let e = Self::energy_from(ammo, start, meters);
        if e < lowest { lowest } else { e.min(start) }
    }

    /// What a bullet of `ammo` that set out with `start` has left after going through the `part` of a person it
    /// strikes after `meters`, from the side `from`, wearing `armor` there: the energy it has at him (`held_energy`),
    /// less the ammunition's door number times the side's factor times the part's thickness. None where that leaves
    /// nothing: it stops in him.
    pub fn past_person(&self, ammo: &Ammo, start: f32, meters: f32, part: BodyPart, from: Facing, armor: Armor) -> Option<f32> {
        let taken = ammo.penetration * SIDE_FACTOR[region(part)][side(from)] * THICKNESS[region(part)][armor as usize];
        let left = self.held_energy(ammo, start, meters) - taken;
        (left > 0.0).then_some(left)
    }

    /// As `past_person`, for whichever part of the body takes the least
    pub fn past_person_at_most(&self, ammo: &Ammo, start: f32, meters: f32, from: Facing, armor: BodyArmor) -> Option<f32> {
        [BodyPart::Head, BodyPart::Torso, BodyPart::Abdomen, BodyPart::LeftLeg, BodyPart::LeftArm]
            .into_iter()
            .filter_map(|part| self.past_person(ammo, start, meters, part, from, armor.on(part)))
            .reduce(f32::max)
    }

    /// What a bullet of `ammo` that set out with `start` does to a thing not a person (a pane of
    /// glass) it strikes after `meters`: the number of the kill chart's row whose energies, from
    /// its least up to but not its most, hold the energy it has there, held to the chart's lowest
    /// and highest; the last such row's where rows overlap. None at or past its reach, or where no
    /// row holds it.
    pub fn thing_damage(&self, ammo: &Ammo, start: f32, meters: f32) -> u32 {
        if meters >= ammo.max_kill_range {
            return 0;
        }
        let lowest = self.kill.iter().map(|r| r.min).fold(f32::INFINITY, f32::min);
        let highest = self.kill.iter().map(|r| r.max).fold(f32::NEG_INFINITY, f32::max);
        if lowest > highest {
            return 0;
        }
        let e = Self::energy_from(ammo, start, meters).clamp(lowest, highest);
        self.kill.iter().rev().find(|r| r.min <= e && e < r.max).map_or(0, |r| r.thing)
    }

    /// What a bullet of `ammo` that flew `meters` does to the `part` of a person it hit, for a
    /// `roll` from 1 to 100 (as `roll_for` makes it): higher rolls do worse. Past its reach it
    /// does nothing; within it, the energy is held to the chart's lowest and highest.
    pub fn effect(&self, ammo: &Ammo, part: BodyPart, meters: f32, roll: u32) -> Effect {
        self.effect_from(ammo, ammo.kill_energy, part, meters, roll)
    }

    /// As `effect`, for a bullet that set out with `start` (see `energy_from`)
    pub fn effect_from(&self, ammo: &Ammo, start: f32, part: BodyPart, meters: f32, roll: u32) -> Effect {
        self.effect_worn(ammo, start, part, meters, roll, Armor::Light)
    }

    /// What the stun chart does with a bullet of `ammo` that set out with `start` to the `part` of a person it
    /// hit after `meters`, wearing `armor` there, for the kill chart's `roll`. Past its stun range, nothing. The
    /// stun energy: the share the armor does not take of the kill energy not left in the target (the kill energy
    /// of the ammunition less what the armor left of it) turned to stun, and the ammunition's stun energy, more
    /// for a bullet slowed, less what the distance takes; then what the armor gives back of what it took. It is
    /// held to the chart's lowest and highest.
    pub fn stun_worn(&self, ammo: &Ammo, start: f32, part: BodyPart, meters: f32, roll: u32, armor: Armor) -> Stun {
        if meters > ammo.max_stun_range {
            return Stun::Nothing;
        }
        let lowest = self.stun.iter().map(|r| r.min).fold(f32::INFINITY, f32::min);
        let highest = self.stun.iter().map(|r| r.max).fold(f32::NEG_INFINITY, f32::max);
        if lowest > highest {
            return Stun::Nothing;
        }
        let (share, given_back) = ammo.armor[armor as usize][region(part)];
        // What is left of the kill energy, held to its chart, and what the armor took: neither past the kill range
        let kill_lowest = self.kill.iter().map(|r| r.min).fold(f32::INFINITY, f32::min);
        let kill_highest = self.kill.iter().map(|r| r.max).fold(f32::NEG_INFINITY, f32::max);
        let (left, taken) = if meters > ammo.max_kill_range || kill_lowest > kill_highest {
            (0.0, 0.0)
        } else {
            let reaching = Self::energy_from(ammo, start, meters);
            let taken = reaching * share;
            ((reaching - taken).clamp(kill_lowest, kill_highest), taken)
        };
        let slowed = if start == 0.0 { 0.0 } else { ammo.kill_energy / start * ammo.stun_energy };
        let energy = (1.0 - share) * ((ammo.kill_energy - left) * ammo.kill_to_stun + slowed - (meters * ammo.stun_loss + meters * meters * ammo.stun_loss_squared)) + given_back * taken;
        let energy = energy.clamp(lowest, highest);
        self.stun.iter().find(|r| (r.min..=r.max).contains(&energy))
            .and_then(|r| r.parts[region(part)].iter().find(|(_, lo, hi)| (*lo..=*hi).contains(&roll)))
            .map_or(Stun::Nothing, |(s, _, _)| *s)
    }

    /// As `effect_from`, on a part of the body that wears `armor`: the armor takes its share of
    /// the kill energy that reaches it (`Ammo::armor`), and the chart is read with what is left
    pub fn effect_worn(&self, ammo: &Ammo, start: f32, part: BodyPart, meters: f32, roll: u32, armor: Armor) -> Effect {
        if meters > ammo.max_kill_range {
            return Effect::Nothing;
        }
        let lowest = self.kill.iter().map(|r| r.min).fold(f32::INFINITY, f32::min);
        let highest = self.kill.iter().map(|r| r.max).fold(f32::NEG_INFINITY, f32::max);
        if lowest > highest {
            return Effect::Nothing;
        }
        let reaching = Self::energy_from(ammo, start, meters);
        // The armor's share comes off what reaches the part; the rest is held to the chart
        let (share, _) = ammo.armor[armor as usize][region(part)];
        let energy = (reaching - reaching * share).clamp(lowest, highest);
        self.kill.iter().find(|r| (r.min..=r.max).contains(&energy))
            .and_then(|r| r.parts[region(part)].iter().find(|(_, lo, hi)| (*lo..=*hi).contains(&roll)))
            .map_or(Effect::Nothing, |(e, _, _)| *e)
    }
}

/// How many wounds put a person down (incapacitated), by their Stamina out of 100: 1 up to 30,
/// 2 up to 60, 3 up to 80, 4 up to 90 and 5 above, one more for an operative, at least 1
pub fn wound_limit(stamina: i32, operative: bool) -> u32 {
    let by_stamina = match stamina {
        s if s <= 30 => 1,
        s if s <= 60 => 2,
        s if s <= 80 => 3,
        s if s <= 90 => 4,
        _ => 5,
    };
    (by_stamina + i32::from(operative)).max(1) as u32
}

/// The original may have a limit of ten wounds that kills outright, whatever the Stamina; whether
/// it is ever used is not known. None of the other limits (6 at most) lets anyone reach it.
pub const MOST_WOUNDS: u32 = 10;

/// So many wounds to the legs put a person down, whatever the Stamina
pub const LEG_WOUNDS_TO_FALL: u32 = 3;

/// A terrorist's skill (its Stamina among them, out of 100) as the difficulty leaves it: four
/// fifths of it on Easy, as it is on Medium, and a fifth of the way to 100 more on Hard
pub fn terrorist_skill(value: i32, difficulty: Difficulty) -> i32 {
    match difficulty {
        Difficulty::Easy => value * 8 / 10,
        Difficulty::Medium => value,
        Difficulty::Hard => value + (100 - value) * 2 / 10,
    }
    .clamp(0, 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Option<Gunfire> {
        read(Path::new("data/kit/gfcm.txt")).ok()
    }

    /// A small chart in the file's own layout, its numbers made up: one kind of ammunition plain
    /// and suppressed, a stun chart and a kill chart of two rows
    const CHART: &str = "BeginList
        9mmX(FMJ) 0 0
            0.5
            200 400
            100 100
            0.01 1.0 0.4
            0.02 2.0
            BeginList
                \"standard armor\"
                    BeginList
                        head 0.5 0.5
                    EndList
            EndList
        9mmX(FMJ) 1 0
            0.5
            120 300
            80 80
            0.02 2.0 0.4
            0.02 2.0
            BeginList
            EndList
    EndList
    BeginChart
    1 1000
        BeginList
        head
            BeginList
            \"no effect\" 1 100
            EndList
        EndList
    EndChart
    BeginChart
    10 100
        0
        BeginList
        head
            BeginList
            wounded 1 50
            dead 51 100
            EndList
        legs
            BeginList
            \"no effect\" 1 20
            wounded 21 100
            EndList
        arms
            BeginList
            \"no effect\" 1 20
            wounded 21 100
            EndList
        EndList
    100 200
        5
        BeginList
        head
            BeginList
            dead 1 100
            EndList
        chest
            BeginList
            \"no effect\" 1 10
            wounded 11 60
            incapacitated 61 90
            dead 91 100
            EndList
        EndList
    EndChart";

    const LIST: &str = "BeginList A(FMJ) 0 0 0.5 200 400 250 250 0.1 0.2 0.4 0.1 0.2 BeginList EndList EndList";
    const CHARTS: &str = "BeginChart EndChart BeginChart 0 300 1 BeginList head BeginList dead 1 100 EndList EndList EndChart";

    // The quiet rifle rounds are named as their loud ones with SS before the kind; a quiet pistol round bears the
    // loud one's own name and is not one of them
    #[test]
    fn the_games_chart_pairs_each_quiet_rifle_round_with_the_loud_one_of_its_name() {
        let Ok(g) = read(Path::new("data/kit/gfcm.txt")) else { return };
        let mut paired: Vec<(&str, &str)> = g.ammo.iter().filter(|a| a.suppressed).filter_map(|a| Some((a.name.as_str(), g.loud_of(&a.name)?))).collect();
        paired.sort();
        let want = [("5.56x45mmSS(FMJ)", "5.56x45mm(FMJ)"), ("5.56x45mmSS(JHP)", "5.56x45mm(JHP)"), ("7.62x51mmSS(FMJ)", "7.62x51mm(FMJ)"), ("7.62x51mmSS(JHP)", "7.62x51mm(JHP)")];
        assert_eq!(paired, want);
        assert_eq!(g.loud_of("5.56X45MMSS(fmj)"), Some("5.56x45mm(FMJ)"), "in any case");
    }

    #[test]
    fn a_mods_chart_of_more_ammunition_adds_to_the_games_and_leaves_its_kill_chart() {
        let game = format!("{LIST} {CHARTS}").into_bytes();
        let more = LIST.replace("EndList EndList", "EndList b(FMJ) 1 0 0.9 300 1 250 250 0 0 0 0 0 BeginList EndList EndList").replace(" 200 400", " 210 400").into_bytes();
        assert!(parse(&String::from_utf8_lossy(&more)).is_err(), "by itself it is no chart");
        let both = layered(&[more.clone(), game.clone()]).expect("the game's kill chart is there");
        assert_eq!(both.ammo("A(FMJ)", false).unwrap().kill_energy, 210.0, "the mod's is above the game's");
        assert_eq!(both.ammo("B(FMJ)", true).unwrap().kill_energy, 300.0);
        assert_eq!(both.kill.len(), 1);
        let under = layered(&[game, more.clone()]).unwrap();
        assert_eq!(under.ammo("a(fmj)", false).unwrap().kill_energy, 200.0);
        assert!(layered(&[more]).is_none() && layered(&[]).is_none());
    }

    #[test]
    fn reads_an_ammunition_plain_and_suppressed_and_the_kill_chart() {
        let g = parse(CHART).unwrap();
        let plain = g.ammo("9mmx(fmj)", false).unwrap();
        assert_eq!((plain.kill_energy, plain.max_kill_range, plain.range_loss, plain.range_loss_squared), (200.0, 100.0, 1.0, 0.01));
        assert_eq!(plain.penetration, 0.5);
        let quiet = g.ammo("9mmX(FMJ)", true).unwrap();
        assert_eq!((quiet.kill_energy, quiet.max_kill_range, quiet.range_loss, quiet.range_loss_squared), (120.0, 80.0, 2.0, 0.02));
        assert_eq!(g.kill.len(), 2);
        assert_eq!(g.kill[1].parts[1], vec![(Effect::Nothing, 1, 10), (Effect::Wounded, 11, 60), (Effect::Incapacitated, 61, 90), (Effect::Dead, 91, 100)]);
    }

    // What a bullet does to a thing not a person (a pane of glass): the kill chart row's number for
    // the energy it has there, held to the chart; none past its reach
    #[test]
    fn a_bullets_damage_to_a_thing_is_its_kill_chart_rows_number() {
        let g = parse(CHART).unwrap();
        let plain = g.ammo("9mmX(FMJ)", false).unwrap();
        // 200 at the muzzle is held to the chart's highest, 200: no row runs past it
        assert_eq!(g.thing_damage(plain, 200.0, 0.0), 0);
        // At 5 m, 200 - 5 - 0.25 = 194.75: the 100 to 200 row, 5
        assert_eq!(g.thing_damage(plain, 200.0, 5.0), 5);
        // At 90 m, 29: the 10 to 100 row
        assert_eq!(g.thing_damage(plain, 200.0, 90.0), g.kill[0].thing);
        // Past its reach, nothing
        assert_eq!(g.thing_damage(plain, 200.0, 100.5), 0);
    }

    #[test]
    fn energy_is_held_to_the_chart_within_reach_and_none_past_it() {
        let g = parse(CHART).unwrap();
        let plain = g.ammo("9mmX(FMJ)", false).unwrap();
        // 200 at the muzzle is above the chart's highest: its top row, where a head dies
        assert_eq!(g.effect(plain, BodyPart::Head, 0.0, 1), Effect::Dead);
        // At 90 m, 200 - 90 - 81 = 29: the bottom row
        assert_eq!(g.effect(plain, BodyPart::Head, 90.0, 1), Effect::Wounded);
        // At its reach the energy is spent (200 - 100 - 100 = 0), held up to the lowest row
        assert_eq!(g.effect(plain, BodyPart::Head, 100.0, 60), Effect::Dead);
        // Past it, nothing
        assert_eq!(g.effect(plain, BodyPart::Head, 100.5, 100), Effect::Nothing);
        // A part a row does not list takes nothing
        assert_eq!(g.effect(plain, BodyPart::Torso, 90.0, 100), Effect::Nothing);
    }

    // The chart's own numbers at 10 m: what a round has left past a person, by part, side and armor
    #[test]
    fn a_round_goes_past_a_person_with_what_is_left_of_its_energy() {
        let Some(g) = game() else { return };
        let ball = g.ammo("9mmP(FMJ)", false).unwrap();
        let rifle = g.ammo("5.56x45mm(FMJ)", false).unwrap();
        let hollow = g.ammo("9mmP(JHP)", false).unwrap();
        let there = |a: &Ammo| g.held_energy(a, a.kill_energy, 10.0);
        let past = |a: &Ammo, part, from, armor| g.past_person(a, a.kill_energy, 10.0, part, from, armor);
        assert_eq!(past(ball, BodyPart::Torso, Facing::Front, Armor::Light), Some(there(ball) - ball.penetration * 650.0));
        assert_eq!(past(rifle, BodyPart::Torso, Facing::Front, Armor::Light), None);
        assert_eq!(past(rifle, BodyPart::Abdomen, Facing::Front, Armor::Light), Some(there(rifle) - rifle.penetration * 450.0));
        // From the side in standard armor both grow, and the same ball that passes from in front stops
        assert_eq!(past(ball, BodyPart::Torso, Facing::Left, Armor::Standard), None);
        assert_eq!(past(ball, BodyPart::Abdomen, Facing::Left, Armor::Standard), Some(there(ball) - ball.penetration * 1.15 * 600.0));
        assert_eq!(past(ball, BodyPart::Torso, Facing::Back, Armor::Heavy), Some(there(ball) - ball.penetration * 700.0));
        assert_eq!(past(ball, BodyPart::Head, Facing::Right, Armor::Light), Some(there(ball) - ball.penetration * 0.8 * 600.0));
        assert_eq!(past(ball, BodyPart::LeftLeg, Facing::Left, Armor::Heavy), Some(there(ball) - ball.penetration * 400.0));
        assert_eq!(past(ball, BodyPart::RightArm, Facing::Left, Armor::Heavy), Some(there(ball) - ball.penetration * 350.0));
        assert_eq!(past(hollow, BodyPart::Torso, Facing::Front, Armor::Light), None);
    }

    // With the part not known yet, the one that takes the least of it
    #[test]
    fn the_part_that_takes_the_least_leaves_the_most() {
        let Some(g) = game() else { return };
        let ball = g.ammo("9mmP(FMJ)", false).unwrap();
        let there = g.held_energy(ball, ball.kill_energy, 10.0);
        let light = BodyArmor::default();
        assert_eq!(g.past_person_at_most(ball, ball.kill_energy, 10.0, Facing::Front, light), Some(there - ball.penetration * 350.0));
    }

    #[test]
    fn a_bullet_through_a_door_goes_on_with_what_it_has_left() {
        let g = parse(CHART).unwrap();
        let plain = g.ammo("9mmX(FMJ)", false).unwrap();
        // 150 left at 10 m: 150 - 10 - 1 = 139
        assert_eq!(Gunfire::energy_from(plain, 150.0, 10.0), 139.0);
        assert_eq!(Gunfire::energy_from(plain, 150.0, 100.5), 0.0);
        // Set out with 60, at 30 m it has 60 - 30 - 9 = 21: the bottom row, where 40 wounds
        assert_eq!(g.effect_from(plain, 60.0, BodyPart::Head, 30.0, 40), Effect::Wounded);
        assert_eq!(g.effect(plain, BodyPart::Head, 30.0, 40), Effect::Dead);
    }

    #[test]
    fn a_door_meets_the_energy_held_to_the_chart() {
        let g = parse(CHART).unwrap();
        let plain = g.ammo("9mmX(FMJ)", false).unwrap();
        // 200 - 10 - 1 at 10 m, as it falls off
        assert_eq!(g.held_energy(plain, 200.0, 10.0), 189.0);
        // Spent (200 - 100 - 100 = 0 at its reach): held at the kill chart's lowest, 10
        assert_eq!(g.held_energy(plain, 200.0, 100.0), 10.0);
        assert_eq!(g.held_energy(plain, 5.0, 3.0), 10.0);
        // Past its reach, none
        assert_eq!(g.held_energy(plain, 200.0, 100.5), 0.0);
        // A chart with no kill rows holds nothing up: no energy
        let bare = Gunfire { ammo: g.ammo.clone(), stun: Vec::new(), kill: Vec::new() };
        assert_eq!(bare.held_energy(plain, 200.0, 10.0), 0.0);
    }

    #[test]
    fn reads_the_door_number_of_the_games_ammunition() {
        let Some(g) = game() else { return };
        let pen = |name: &str, suppressed| g.ammo(name, suppressed).unwrap().penetration;
        assert_eq!(pen("9mmP(FMJ)", false), 0.26);
        assert_eq!(pen("9mmP(JHP)", false), 3.0);
        assert_eq!(pen("5.56x45mm(FMJ)", false), 2.0);
    }

    #[test]
    fn a_face_shot_rolls_double_and_a_side_shot_half_again_except_to_the_legs() {
        assert_eq!(roll_for(30, BodyPart::Head, Facing::Front, Armor::Light), 60);
        assert_eq!(roll_for(70, BodyPart::Head, Facing::Front, Armor::Light), 100);
        assert_eq!(roll_for(30, BodyPart::Head, Facing::Back, Armor::Light), 30);
        assert_eq!(roll_for(31, BodyPart::Head, Facing::Left, Armor::Light), 46);
        assert_eq!(roll_for(31, BodyPart::Torso, Facing::Right, Armor::Light), 46);
        assert_eq!(roll_for(31, BodyPart::LeftArm, Facing::Left, Armor::Light), 46);
        assert_eq!(roll_for(80, BodyPart::Abdomen, Facing::Right, Armor::Light), 100);
        assert_eq!(roll_for(31, BodyPart::LeftLeg, Facing::Left, Armor::Light), 31);
        assert_eq!(roll_for(31, BodyPart::Torso, Facing::Front, Armor::Light), 31);
    }

    #[test]
    fn a_face_in_heavy_armor_does_not_roll_double() {
        assert_eq!(roll_for(30, BodyPart::Head, Facing::Front, Armor::Heavy), 30);
        assert_eq!(roll_for(30, BodyPart::Head, Facing::Front, Armor::Standard), 60);
        // From the side the heavy armor's face rolls half as high again, as any other
        assert_eq!(roll_for(31, BodyPart::Head, Facing::Left, Armor::Heavy), 46);
        assert_eq!(roll_for(31, BodyPart::Torso, Facing::Right, Armor::Heavy), 46);
    }

    #[test]
    fn reads_the_share_each_kind_of_armor_takes_off_each_part() {
        let g = parse(CHART).unwrap();
        let plain = g.ammo("9mmX(FMJ)", false).unwrap();
        // The chart lists standard armor on the head only
        assert_eq!(plain.armor[Armor::Standard as usize][0], (0.5, 0.5));
        assert_eq!(plain.armor[Armor::Standard as usize][1], (0.0, 0.0));
        assert_eq!(plain.armor[Armor::Light as usize], [(0.0, 0.0); 5]);
        assert_eq!(plain.armor[Armor::Heavy as usize], [(0.0, 0.0); 5]);
        // The suppressed kind lists none
        assert_eq!(g.ammo("9mmX(FMJ)", true).unwrap().armor, [[(0.0, 0.0); 5]; 3]);
        // An armor the game does not name is passed over, and the rest is read
        let odd = parse(&CHART.replace("\"standard armor\"", "\"paper armor\"")).unwrap();
        assert_eq!(odd.ammo("9mmX(FMJ)", false).unwrap().armor, [[(0.0, 0.0); 5]; 3]);
        assert_eq!(odd.kill, g.kill);
    }

    #[test]
    fn armor_takes_its_share_of_the_kill_energy_before_the_chart_is_read() {
        let g = parse(CHART).unwrap();
        let plain = g.ammo("9mmX(FMJ)", false).unwrap();
        // At 0 m, 200 is held to the top row, where a head dies. Standard armor on the head
        // takes half: 100, the bottom row's top, where a roll of 40 wounds
        assert_eq!(g.effect_worn(plain, plain.kill_energy, BodyPart::Head, 0.0, 40, Armor::Light), Effect::Dead);
        assert_eq!(g.effect_worn(plain, plain.kill_energy, BodyPart::Head, 0.0, 40, Armor::Standard), Effect::Wounded);
        // Heavy armor, which this kind lists nothing for, takes nothing
        assert_eq!(g.effect_worn(plain, plain.kill_energy, BodyPart::Head, 0.0, 40, Armor::Heavy), Effect::Dead);
        // Past the reach, nothing, armor or not
        assert_eq!(g.effect_worn(plain, plain.kill_energy, BodyPart::Head, 100.5, 100, Armor::Standard), Effect::Nothing);
        // Without armor it is `effect_from`
        for roll in 1..=100 {
            assert_eq!(g.effect_worn(plain, 150.0, BodyPart::Head, 20.0, roll, Armor::Light), g.effect_from(plain, 150.0, BodyPart::Head, 20.0, roll));
        }
    }

    #[test]
    fn reads_the_games_armor_shares() {
        let Some(g) = game() else { return };
        let nine = g.ammo("9mmP(FMJ)", false).unwrap();
        assert_eq!(nine.armor[Armor::Standard as usize], [(0.71, 0.5), (0.76, 0.5), (0.76, 0.5), (0.0, 0.0), (0.0, 0.0)]);
        assert_eq!(nine.armor[Armor::Heavy as usize], [(0.98, 0.5), (1.0, 0.3333), (1.0, 0.3333), (0.0, 0.0), (0.0, 0.0)]);
        assert_eq!(nine.armor[Armor::Light as usize], [(0.0, 0.0); 5]);
        let ak = g.ammo("7.62x39mm(FMJ)", false).unwrap();
        assert_eq!(ak.armor[Armor::Standard as usize][1], (0.31, 0.5));
    }

    /// The rolls from 1 to 100 that leave each result, for a hit of `ammo` on `part` at `meters`
    /// in `armor`, as (nothing, wounded, incapacitated, dead)
    fn odds(g: &Gunfire, ammo: &Ammo, part: BodyPart, meters: f32, armor: Armor) -> [usize; 4] {
        let mut n = [0; 4];
        for roll in 1..=100 {
            n[g.effect_worn(ammo, ammo.kill_energy, part, meters, roll, armor) as usize] += 1;
        }
        n
    }

    #[test]
    fn a_9mm_torso_hit_at_15_m_wounds_at_worst_in_standard_armor() {
        let Some(g) = game() else { return };
        let nine = g.ammo("9mmP(FMJ)", false).unwrap();
        // 204 - 15 * 0.238385 - 225 * 0.000326 = 200.4 reaches the chest. Bare, it is the chart's
        // 200 to 225 row: 6 rolls in 100 do nothing, 34 wound, 40 incapacitate and 20 kill
        assert_eq!(odds(&g, nine, BodyPart::Torso, 15.0, Armor::Light), [6, 34, 40, 20]);
        // Standard armor takes 76 %: 48.1 is left, the 45 to 50 row: 62 nothing, 38 a wound
        assert_eq!(odds(&g, nine, BodyPart::Torso, 15.0, Armor::Standard), [62, 38, 0, 0]);
        // Heavy armor takes all of it: held to the chart's lowest, 87 nothing, 13 a wound
        assert_eq!(odds(&g, nine, BodyPart::Torso, 15.0, Armor::Heavy), [87, 13, 0, 0]);
        // The abdomen likewise; the head's standard armor takes 71 %, which still leaves it worse
        assert_eq!(odds(&g, nine, BodyPart::Abdomen, 15.0, Armor::Standard), [58, 42, 0, 0]);
        assert_eq!(odds(&g, nine, BodyPart::Head, 15.0, Armor::Standard), [28, 35, 19, 18]);
        // An arm or a leg has no armor in the game's file
        assert_eq!(odds(&g, nine, BodyPart::LeftLeg, 15.0, Armor::Heavy), odds(&g, nine, BodyPart::LeftLeg, 15.0, Armor::Light));
    }

    #[test]
    fn a_rifle_round_goes_through_most_of_the_armor() {
        let Some(g) = game() else { return };
        let ak = g.ammo("7.62x39mm(FMJ)", false).unwrap();
        // 7.62x39 FMJ at 6 m: standard armor takes only 31 % of the chest's energy, so a hit
        // there still puts the wearer down three times in four
        assert_eq!(odds(&g, ak, BodyPart::Torso, 6.04, Armor::Light), [0, 18, 56, 26]);
        assert_eq!(odds(&g, ak, BodyPart::Torso, 6.04, Armor::Standard), [0, 24, 53, 23]);
    }

    #[test]
    fn reads_every_kind_of_ammunition_and_the_kill_chart() {
        let Some(g) = game() else { return };
        // Every weapon's ammunition is there, plain or suppressed as the weapon is, but for a
        // weapon that fires none
        for f in std::fs::read_dir("data/kit").unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wpn"))) {
            let Ok(w) = crate::weapon::read(&f) else { continue };
            if let Some(name) = w.ammo.filter(|n| !n.eq_ignore_ascii_case("none")) {
                assert!(g.ammo(&name, w.suppressed).is_some(), "{}: no {name}, suppressed {}", f.display(), w.suppressed);
            }
        }
        // The rows run on from one to the next, and every one says what each part takes
        assert!(!g.kill.is_empty());
        assert!(g.kill.windows(2).all(|r| r[0].max == r[1].min), "a gap in the kill chart");
        assert!(g.kill.iter().all(|r| r.parts.iter().all(|p| !p.is_empty())));
    }

    #[test]
    fn a_bullet_does_less_the_further_it_flies_and_the_head_is_worst() {
        let Some(g) = game() else { return };
        for a in &g.ammo {
            assert!(Gunfire::energy(a, 10.0) > Gunfire::energy(a, 50.0).min(a.kill_energy), "{}", a.name);
            assert_eq!(g.effect(a, BodyPart::Head, a.max_kill_range + 1.0, 100), Effect::Nothing, "{}", a.name);
        }
        let plain = g.ammo.iter().find(|a| !a.suppressed && a.kill_energy > 0.0).unwrap();
        let dead = |part, meters| (1..=100).filter(|&roll| g.effect(plain, part, meters, roll) == Effect::Dead).count();
        assert!(dead(BodyPart::Head, 10.0) > dead(BodyPart::Torso, 10.0));
        assert!(dead(BodyPart::Torso, 10.0) >= dead(BodyPart::Torso, plain.max_kill_range));
        // An arm or a leg is wounded at worst, close to a rifle or a pistol
        assert!((1..=100).all(|roll| g.effect(plain, BodyPart::LeftLeg, 10.0, roll) <= Effect::Wounded));
        assert!((1..=100).all(|roll| g.effect(plain, BodyPart::RightArm, 10.0, roll) <= Effect::Wounded));
    }

    #[test]
    fn a_hardier_person_takes_more_wounds_and_an_operative_one_more() {
        assert_eq!([0, 30, 31, 60, 61, 80, 81, 90, 91, 100].map(|s| wound_limit(s, false)), [1, 1, 2, 2, 3, 3, 4, 4, 5, 5]);
        assert_eq!([20, 50, 70, 85, 95].map(|s| wound_limit(s, true)), [2, 3, 4, 5, 6]);
    }

    #[test]
    fn the_difficulty_weakens_or_hardens_a_terrorist() {
        assert_eq!([30, 50, 90].map(|s| terrorist_skill(s, Difficulty::Easy)), [24, 40, 72]);
        assert_eq!([30, 50, 90].map(|s| terrorist_skill(s, Difficulty::Medium)), [30, 50, 90]);
        assert_eq!([30, 50, 90].map(|s| terrorist_skill(s, Difficulty::Hard)), [44, 60, 92]);
        // A Stamina-30 terrorist falls to one wound but on Hard, where it takes two
        assert_eq!(wound_limit(terrorist_skill(30, Difficulty::Easy), false), 1);
        assert_eq!(wound_limit(terrorist_skill(30, Difficulty::Hard), false), 2);
    }

    /// A chart whose stun energy can be worked out by hand: K0 400, S0 100, kill loss 1 a meter, C 0.5,
    /// stun loss 2 a meter, a standard head armor taking half and giving back a tenth of it
    const STUN_CHART: &str = "BeginList
        9mmX(FMJ) 0 0
            0.5
            400 100
            100 50
            0 1.0 0.5
            0 2.0
            BeginList
                \"standard armor\"
                    BeginList
                        head 0.5 0.1
                    EndList
            EndList
    EndList
    BeginChart
    10 160
        BeginList
        head
            BeginList
            \"no effect\" 1 25
            stunned 26 50
            dazed 51 75
            wounded 76 100
            EndList
        EndList
    160 1000
        BeginList
        head
            BeginList
            dazed 1 100
            EndList
        EndList
    EndChart
    BeginChart
    0 300
        0
        BeginList
        head
            BeginList
            wounded 1 100
            EndList
        EndList
    EndChart";

    #[test]
    fn a_bullets_stun_energy_picks_the_stun_charts_row() {
        let g = parse(STUN_CHART).unwrap();
        let a = g.ammo("9mmX(FMJ)", false).unwrap();
        let at = |meters, roll, armor| g.stun_worn(a, a.kill_energy, BodyPart::Head, meters, roll, armor);
        // At 10 m the kill energy left is 390, held to the kill chart's 300. Bare: (400 - 300) x 0.5 + 100 - 20
        // = 130, the low row: its roll picks
        assert_eq!([at(10.0, 25, Armor::Light), at(10.0, 26, Armor::Light), at(10.0, 51, Armor::Light), at(10.0, 76, Armor::Light)],
            [Stun::Nothing, Stun::Stunned, Stun::Dazed, Stun::Wounded]);
        // In the armor: taken 195, left 195; (400 - 195) x 0.5 + 100 - 20 = 182.5, half of it, and a tenth of
        // the 195 back: 110.75, still the low row
        assert_eq!(at(10.0, 26, Armor::Standard), Stun::Stunned);
        // Close up (1 m) the bare one has (400 - 300) x 0.5 + 100 - 2 = 148. A bullet a door has left 200 has
        // twice the stun energy of its ammunition: (400 - 199) x 0.5 + 200 - 2 = 298.5, the high row
        assert_eq!(at(1.0, 26, Armor::Light), Stun::Stunned);
        assert_eq!(g.stun_worn(a, 200.0, BodyPart::Head, 1.0, 26, Armor::Light), Stun::Dazed);
        // Past the stun range, none; a part its row does not list, none
        assert_eq!(at(50.5, 76, Armor::Light), Stun::Nothing);
        assert_eq!(g.stun_worn(a, a.kill_energy, BodyPart::Torso, 10.0, 76, Armor::Light), Stun::Nothing);
    }

    #[test]
    fn a_stun_reaches_past_the_kill_range_only_as_far_as_its_own() {
        // Kill range 5 m, stun range 50 m: past the kill range nothing is left and nothing taken
        let g = parse(&STUN_CHART.replace("100 50", "5 50")).unwrap();
        let a = g.ammo("9mmX(FMJ)", false).unwrap();
        // (400 - 0) x 0.5 + 100 - 40 = 260: the high row
        // In the armor half of it, 130, the low row
        assert_eq!(g.stun_worn(a, a.kill_energy, BodyPart::Head, 20.0, 1, Armor::Standard), Stun::Nothing);
        assert_eq!(g.stun_worn(a, a.kill_energy, BodyPart::Head, 20.0, 1, Armor::Light), Stun::Dazed);
    }
}
