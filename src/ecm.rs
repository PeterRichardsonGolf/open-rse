//! The explosion combat model (`data/kit/ecm.txt`): what a blast does to a person, as the
//! original works it out. Each explosion
//! class (a grenade's `.eq` file names one) has kill energy that falls off with the distance in
//! meters, and stun energy likewise. A roll out of 100 picks, from the chart row the energy falls
//! in, what happens to the person: for the kill chart nothing, a wound, incapacitated or dead;
//! for the stun chart nothing, stunned, dazed or wounded.
//!
//! The file, in order: the list of classes (each a name, whether it is directional, the visual
//! type, the overall blast and flash radii, then a block of range data, and for a directional
//! class the back blast radii, ten numbers of frame data and three more blocks of range data),
//! then the stun chart, then the kill chart. See the file's own header for the block.

use std::path::Path;

use anyhow::{Context, Result, bail};

pub use crate::gfcm::Effect;

/// A kind of body armor: the share of the kill energy it takes off, and how much of that comes
/// back as stun energy
#[derive(Clone, Debug, PartialEq)]
pub struct Armor {
    pub name: String,
    pub percent: f32,
    pub ratio: f32,
}

/// One block of range data: how far a blast kills and stuns, and how its energy falls off
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Zone {
    /// Meters
    pub kill_range: f32,
    pub stun_range: f32,
    pub kill_energy: f32,
    pub stun_energy: f32,
    /// The kill energy lost over `r` meters is `r * kill_lin + r * r * kill_sq`
    pub kill_sq: f32,
    pub kill_lin: f32,
    /// The share of the kill energy not spent that is added to the stun energy
    pub kill_to_stun: f32,
    pub stun_sq: f32,
    pub stun_lin: f32,
    pub armor: Vec<Armor>,
    /// A flashed person is dazed within this, and stunned within the second (meters)
    pub dazed_range: f32,
    pub stunned_range: f32,
    /// The reach of the blast's push: full, killing, wounding, stunning (meters)
    pub full_blast: f32,
    pub blast_kill: f32,
    pub blast_wounded: f32,
    pub blast_stunned: f32,
}

/// What a directional class has besides its first block: the back blast, the shape of the zones,
/// and three more blocks
#[derive(Clone, Debug, PartialEq)]
pub struct Directional {
    pub back_blast_radius: f32,
    pub back_flash_radius: f32,
    /// The frame data, as the file gives it: the killing zone's width and height, the extended
    /// zone's width, height and depth, the back blast zone's width and height, and its extended
    /// zone's width, height and depth. (The header's horizontal arc is not in the shipped file.)
    pub frame: [f32; 10],
    pub secondary: Zone,
    pub back: Zone,
    pub secondary_back: Zone,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Explosion {
    pub name: String,
    pub directional: bool,
    /// "grenade", "flashbang", "small fueled", "breaching"...
    pub visual: String,
    /// Meters
    pub blast_radius: f32,
    pub flash_radius: f32,
    pub zone: Zone,
    pub back: Option<Directional>,
}

/// What a stunned person is: a state of the stun chart
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stun {
    Nothing,
    Stunned,
    Dazed,
    /// The chart's strongest state. It is a state of stun, not damage to health.
    Wounded,
}

/// How strongly a flash takes hold of a person
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Flash {
    None,
    /// The weaker level: in range, but looking away or with something in the way
    Weak,
    /// The stronger level: looking at it, near and with nothing in the way
    Strong,
}

#[derive(Clone, Debug, PartialEq)]
struct Row<T> {
    min: f32,
    max: f32,
    /// What the kill chart says a blast does to a thing that is not a person
    non_human: u32,
    states: Vec<(T, u32, u32)>,
}

/// What one roll of a blast does to one person
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcome {
    pub health: Effect,
    pub stun: Stun,
    /// The energies the roll was made on, for the log
    pub kill_energy: f32,
    pub stun_energy: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ecm {
    pub explosions: Vec<Explosion>,
    stun: Vec<Row<Stun>>,
    kill: Vec<Row<Effect>>,
}

pub fn read(path: &Path) -> Result<Ecm> {
    let bytes = crate::gamedata::read(path).with_context(|| format!("could not read {}", path.display()))?;
    parse(&String::from_utf8_lossy(&bytes)).with_context(|| format!("{}", path.display()))
}

struct Words {
    words: Vec<String>,
    at: usize,
}

impl Words {
    fn next(&mut self) -> Result<&str> {
        let w = self.words.get(self.at).context("the chart ends early")?;
        self.at += 1;
        Ok(w.as_str())
    }

    fn number(&mut self) -> Result<f32> {
        let w = self.next()?;
        w.parse().with_context(|| format!("{w} is not a number"))
    }

    fn word(&mut self, want: &str) -> Result<()> {
        let w = self.next()?;
        if w != want {
            bail!("expected {want}, found {w}");
        }
        Ok(())
    }
}

/// The model from every place of the search path that has one, as `gfcm::layered`: an explosion in more than one is as the
/// most important has it, and a file that ends after its explosions leaves the charts of the files before it
pub fn layered(files: &[Vec<u8>]) -> Option<Ecm> {
    let mut all = Ecm { explosions: Vec::new(), stun: Vec::new(), kill: Vec::new() };
    for file in files.iter().rev() {
        let mut one = Ecm { explosions: Vec::new(), stun: Vec::new(), kill: Vec::new() };
        let whole = parse_into(&String::from_utf8_lossy(file), &mut one);
        for e in one.explosions {
            match all.explosions.iter_mut().find(|b| b.name.eq_ignore_ascii_case(&e.name)) {
                Some(b) => *b = e,
                None => all.explosions.push(e),
            }
        }
        if whole.is_ok() {
            (all.stun, all.kill) = (one.stun, one.kill);
        }
    }
    (!all.kill.is_empty()).then_some(all)
}

pub fn parse(text: &str) -> Result<Ecm> {
    let mut all = Ecm { explosions: Vec::new(), stun: Vec::new(), kill: Vec::new() };
    parse_into(text, &mut all)?;
    Ok(all)
}

/// Reads the model `text` into `out`, which keeps the explosions read before an error
fn parse_into(text: &str, out: &mut Ecm) -> Result<()> {
    let mut w = Words { words: crate::gfcm::words(text), at: 0 };
    w.word("BeginList")?;
    loop {
        let name = w.next()?.to_string();
        if name == "EndList" {
            break;
        }
        let directional = w.number()? != 0.0;
        let visual = w.next()?.to_string();
        let (blast_radius, flash_radius) = (w.number()?, w.number()?);
        let zone = read_zone(&mut w).with_context(|| format!("explosion {name}"))?;
        let back = if directional {
            let (back_blast_radius, back_flash_radius) = (w.number()?, w.number()?);
            let mut frame = [0.0; 10];
            for x in &mut frame {
                *x = w.number()?;
            }
            let (secondary, back, secondary_back) = (read_zone(&mut w)?, read_zone(&mut w)?, read_zone(&mut w)?);
            Some(Directional { back_blast_radius, back_flash_radius, frame, secondary, back, secondary_back })
        } else {
            None
        };
        out.explosions.push(Explosion { name, directional, visual, blast_radius, flash_radius, zone, back });
    }
    out.stun = chart(&mut w, false, |s| match s.to_ascii_lowercase().as_str() {
        "no effect" => Some(Stun::Nothing),
        "stunned" => Some(Stun::Stunned),
        "dazed" => Some(Stun::Dazed),
        "wounded" => Some(Stun::Wounded),
        _ => None,
    })?;
    out.kill = chart(&mut w, true, |s| match s.to_ascii_lowercase().as_str() {
        "no effect" => Some(Effect::Nothing),
        "wounded" => Some(Effect::Wounded),
        "incapacitated" => Some(Effect::Incapacitated),
        "dead" => Some(Effect::Dead),
        _ => None,
    })?;
    Ok(())
}

fn read_zone(w: &mut Words) -> Result<Zone> {
    let (kill_range, stun_range) = (w.number()?, w.number()?);
    let (kill_energy, stun_energy) = (w.number()?, w.number()?);
    let (kill_sq, kill_lin) = (w.number()?, w.number()?);
    let kill_to_stun = w.number()?;
    let (stun_sq, stun_lin) = (w.number()?, w.number()?);
    w.word("BeginList")?;
    let mut armor = Vec::new();
    loop {
        let name = w.next()?.to_string();
        if name == "EndList" {
            break;
        }
        armor.push(Armor { name, percent: w.number()?, ratio: w.number()? });
    }
    let (dazed_range, stunned_range) = (w.number()?, w.number()?);
    let (full_blast, blast_kill, blast_wounded, blast_stunned) = (w.number()?, w.number()?, w.number()?, w.number()?);
    Ok(Zone {
        kill_range, stun_range, kill_energy, stun_energy, kill_sq, kill_lin, kill_to_stun, stun_sq, stun_lin, armor,
        dazed_range, stunned_range, full_blast, blast_kill, blast_wounded, blast_stunned,
    })
}

fn chart<T: Copy>(w: &mut Words, kill: bool, state: impl Fn(&str) -> Option<T>) -> Result<Vec<Row<T>>> {
    w.word("BeginChart")?;
    let mut rows = Vec::new();
    loop {
        let first = w.next()?.to_string();
        if first == "EndChart" {
            return Ok(rows);
        }
        let min: f32 = first.parse().with_context(|| format!("{first} is not a number"))?;
        let max = w.number()?;
        let non_human = if kill { w.number()? as u32 } else { 0 };
        w.word("BeginList")?;
        let mut states = Vec::new();
        loop {
            let name = w.next()?.to_string();
            if name == "EndList" {
                break;
            }
            let s = state(&name).with_context(|| format!("no state {name}"))?;
            states.push((s, w.number()? as u32, w.number()? as u32));
        }
        rows.push(Row { min, max, non_human, states });
    }
}

fn pick<T: Copy>(rows: &[Row<T>], energy: f32, roll: u32, none: T) -> T {
    let lowest = rows.iter().map(|r| r.min).fold(f32::INFINITY, f32::min);
    let highest = rows.iter().map(|r| r.max).fold(0.0, f32::max);
    let energy = energy.clamp(lowest, highest);
    rows.iter().find(|r| (r.min..=r.max).contains(&energy))
        .and_then(|r| r.states.iter().find(|(_, lo, hi)| (*lo..=*hi).contains(&roll)))
        .map_or(none, |(s, _, _)| *s)
}

impl Ecm {
    pub fn explosion(&self, name: &str) -> Option<&Explosion> {
        self.explosions.iter().find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// The kill energy `meters` from a blast of `zone`, none at or past its reach
    pub fn kill_energy(zone: &Zone, meters: f32) -> f32 {
        if meters >= zone.kill_range {
            return 0.0;
        }
        zone.kill_energy - (meters * zone.kill_lin + meters * meters * zone.kill_sq)
    }

    /// What the blast of `zone` does to a person `meters` from it, for a `roll` from 1 to 100
    /// (higher rolls do worse; the one roll serves both charts), wearing the armor named
    /// `armor` (none, if it is not in the zone's list). A person at or past both ranges is
    /// untouched. Inside the blast's killing reach they are at least stunned.
    pub fn evaluate(&self, zone: &Zone, meters: f32, armor: Option<&str>, roll: u32) -> Outcome {
        let (percent, ratio) = armor
            .and_then(|a| zone.armor.iter().find(|x| x.name.eq_ignore_ascii_case(a)))
            .map_or((0.0, 0.0), |a| (a.percent, a.ratio));
        let mut energy = Self::kill_energy(zone, meters);
        // The armor takes its share, part of which comes back as stun
        let turned = energy.max(0.0) * percent;
        energy -= turned;
        let converted = turned * ratio;
        let health = if meters < zone.kill_range { pick(&self.kill, energy, roll, Effect::Nothing) } else { Effect::Nothing };
        let mut stun_energy = 0.0;
        let mut stun = Stun::Nothing;
        if meters < zone.stun_range {
            let spent = zone.kill_energy - energy.max(0.0);
            stun_energy = (1.0 - percent) * (spent * zone.kill_to_stun + zone.stun_energy - (meters * zone.stun_lin + meters * meters * zone.stun_sq)) + converted;
            stun = pick(&self.stun, stun_energy, roll, Stun::Nothing);
        }
        if meters < zone.blast_kill && stun == Stun::Nothing {
            stun = Stun::Stunned;
        }
        Outcome { health, stun, kill_energy: energy, stun_energy }
    }

    /// What a blast of `zone` does to something that is not a person, `meters` away: the
    /// kill chart's damage for the energy there, held to the chart, from the row whose energies,
    /// from its least up to but not its most, hold it (the last such row); none at or past the
    /// reach
    pub fn non_human_damage(&self, zone: &Zone, meters: f32) -> u32 {
        if meters >= zone.kill_range {
            return 0;
        }
        let energy = Self::kill_energy(zone, meters);
        let lowest = self.kill.iter().map(|r| r.min).fold(f32::INFINITY, f32::min);
        let highest = self.kill.iter().map(|r| r.max).fold(0.0, f32::max);
        let energy = energy.clamp(lowest, highest);
        self.kill.iter().rev().find(|r| r.min <= energy && energy < r.max).map_or(0, |r| r.non_human)
    }
}

impl Ecm {
    /// What a blast of the class `record` at `blast` does to a thing at `point` (both in map units),
    /// a directional class facing the unit vector `axis`: none outside its blast radius. In front of
    /// a directional class and behind it there is a zone that widens with the distance, and outside
    /// it the weaker range data.
    pub fn thing_at(&self, record: &str, blast: [f32; 3], axis: Option<[f32; 3]>, point: [f32; 3]) -> u32 {
        let Some(class) = self.explosion(record) else { return 0 };
        let v: [f32; 3] = std::array::from_fn(|i| (point[i] - blast[i]) / crate::grenade::UNITS_PER_METER);
        let meters = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        let (zone, radius) = class.zone_at(blast, axis, point);
        if meters >= radius { 0 } else { self.non_human_damage(zone, meters) }
    }
}

impl Explosion {
    /// The range data that hold at `point` of a blast of this class at `blast` (both in map units), facing the unit vector
    /// `axis` if it is directional, and how far the blast reaches there, in meters: the same for a man, a door and a pane
    pub fn zone_at(&self, blast: [f32; 3], axis: Option<[f32; 3]>, point: [f32; 3]) -> (&Zone, f32) {
        let v: [f32; 3] = std::array::from_fn(|i| (point[i] - blast[i]) / crate::grenade::UNITS_PER_METER);
        let (mut radius, mut zone) = (self.blast_radius, &self.zone);
        if let (Some(more), Some(d)) = (&self.back, axis) {
            let along = v[0] * d[0] + v[1] * d[1] + v[2] * d[2];
            let behind = along < 0.0;
            // The zone's frame: the two axes across the blast's own, the second one up
            let flat = (d[0] * d[0] + d[2] * d[2]).sqrt();
            let right = if flat > 1e-4 { [d[2] / flat, 0.0, -d[0] / flat] } else { [1.0, 0.0, 0.0] };
            let up = [d[1] * right[2] - d[2] * right[1], d[2] * right[0] - d[0] * right[2], d[0] * right[1] - d[1] * right[0]];
            let f = &more.frame;
            let at = if behind { 5 } else { 0 };
            let [w, h, far_w, far_h, depth] = [f[at], f[at + 1], f[at + 2], f[at + 3], f[at + 4]];
            let t = if depth > 0.0 { along.abs() / depth } else { 0.0 };
            let across = |a: [f32; 3]| (v[0] * a[0] + v[1] * a[1] + v[2] * a[2]).abs();
            let inside = across(right) <= (w + (far_w - w) * t) / 2.0 && across(up) <= (h + (far_h - h) * t) / 2.0;
            if behind {
                radius = more.back_blast_radius;
            }
            zone = match (behind, inside) {
                (false, true) => &self.zone,
                (false, false) => &more.secondary,
                (true, true) => &more.back,
                (true, false) => &more.secondary_back,
            };
        }
        (zone, radius)
    }
}

/// How a flash of `zone` takes a person `meters` from it, who looks `toward` it (within half
/// their field of view of it) or not, with nothing in the way (`clear`) or not. Nothing past the
/// stunned range. Within the dazed range, looking at it with nothing in the way, the strong
/// level; any other person in range, the weak one.
pub fn flash(zone: &Zone, meters: f32, toward: bool, clear: bool) -> Flash {
    if meters >= zone.stunned_range {
        Flash::None
    } else if meters < zone.dazed_range && toward && clear {
        Flash::Strong
    } else {
        Flash::Weak
    }
}

/// Where a person stands against a flashbang's room (`flash_in_room`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlashPlace {
    /// In the room it went off in, of this flash space
    SameRoom(crate::map::FlashSpace),
    /// In another room the flash reaches through the doorways within its range; `clear` is whether
    /// nothing at all is in the way between the blast and the person
    OtherRoom { clear: bool },
}

/// How a flash of `zone` takes a person `meters` from it as the original's does, who looks `toward`
/// it (within half their field of view, 0.9 radians each side) or not.
/// - In the room it went off in, the room's flash space decides, and no wall counts: in a small room
///   everyone in it, strong within the stunned range and weak beyond; in an enclosed one, strong
///   within the dazed range, weak within the stunned range, and beyond it weak for one who looks at
///   it and nothing for one who does not; in an open one, only those within the stunned range, strong
///   within the dazed range if they look at it and weak if not, weak beyond that if they look at it
///   and nothing if not.
/// - In another room, anything in the way is nothing; otherwise strong within the dazed range, weak
///   within the stunned range, and looking does not matter.
/// The ranges are the original's two steps, inclusive.
pub fn flash_in_room(zone: &Zone, meters: f32, toward: bool, place: FlashPlace) -> Flash {
    use crate::map::FlashSpace;
    let (dazed, stunned) = (meters <= zone.dazed_range, meters <= zone.stunned_range);
    match place {
        FlashPlace::OtherRoom { clear } => match (clear, dazed, stunned) {
            (false, _, _) => Flash::None,
            (true, true, _) => Flash::Strong,
            (true, false, true) => Flash::Weak,
            _ => Flash::None,
        },
        FlashPlace::SameRoom(FlashSpace::Small) => if stunned { Flash::Strong } else { Flash::Weak },
        FlashPlace::SameRoom(FlashSpace::Enclosed) => match (dazed, stunned, toward) {
            (true, _, _) => Flash::Strong,
            (false, true, _) | (false, false, true) => Flash::Weak,
            _ => Flash::None,
        },
        FlashPlace::SameRoom(FlashSpace::Open) => match (dazed, stunned, toward) {
            (true, _, true) => Flash::Strong,
            (true, _, false) => Flash::Weak,
            (false, true, true) => Flash::Weak,
            _ => Flash::None,
        },
    }
}

/// The level an operative, a player or a teammate, takes of the level the flash gave: one less
pub fn operative_level(level: Flash) -> Flash {
    match level {
        Flash::Strong => Flash::Weak,
        _ => Flash::None,
    }
}

/// A model of ours, for a game with no `kit/ecm.txt` to read: a frag that kills near and
/// wounds to the edge of its reach, and a flash that harms no one. Not the original's numbers.
const FALLBACK: &str = "
BeginList
\"Grenade\" 0 \"grenade\"
  10.0 0.0
  10.0 6.0
  800.0 800.0
  8.0 50.0
  0.3
  10.0 2.0
  BeginList
  EndList
  0.0 0.0
  1.5 4.0 8.0 10.0
\"Flashbang\" 0 \"flashbang\"
  1.0 12.0
  0.5 12.0
  300.0 800.0
  20.0 300.0
  0.1
  10.0 1.0
  BeginList
  EndList
  5.0 12.0
  0.01 0.2 0.5 1.0
EndList
BeginChart
1 400 BeginList \"no effect\" 1 40 stunned 41 100 EndList
400 1000 BeginList stunned 1 40 dazed 41 100 EndList
EndChart
BeginChart
1 300 10 BeginList \"no effect\" 1 60 wounded 61 100 EndList
300 600 50 BeginList wounded 1 40 dead 41 100 EndList
600 1000 100 BeginList wounded 1 10 dead 11 100 EndList
EndChart
";

impl Ecm {
    /// The model without the game's file
    pub fn fallback() -> Ecm {
        parse(FALLBACK).expect("the built-in explosion model reads")
    }

    /// The game's model from `data/kit/ecm.txt`, or ours if it is not there
    pub fn load() -> Ecm {
        read(Path::new("data/kit/ecm.txt")).unwrap_or_else(|_| Ecm::fallback())
    }

    /// As `load`, from every `ecm.txt` of the search path (`layered`)
    pub fn load_layers() -> Ecm {
        layered(&crate::gamedata::read_every("data/kit/ecm.txt")).unwrap_or_else(Ecm::fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRENADE: &str = "
BeginList
\"Grenade\" 0 \"grenade\"
  15.0 0.0
  15.0 6.6
  900.0 900.0
  10.0 60.0
  0.35
  13.33 2.0
  BeginList
    \"standard armor\" 0.1 0.5
    \"heavy armor\" 0.2 0.5
  EndList
  0.0 0.0
  1.5 5.0 10.0 15.0
\"Flashbang\" 0 \"flashbang\"
  1.0 13.0
  1.0 13.0
  500.0 900.0
  20.0 300.0
  0.1
  10.0 1.0
  BeginList
    \"standard armor\" 0.4 0.5
    \"heavy armor\" 0.4 0.5
  EndList
  5.0 13.0
  0.01 0.2 0.5 1.0
\"Breaching Charge\" 1 \"breaching\"
  7.0 0.0
  7.0 7.0
  1000.0 1000.0
  20.0 0.5
  0.03
  20.0 1.0
  BeginList
    \"standard armor\" 0.2 0.5
  EndList
  0.0 0.0
  1.0 3.0 5.0 7.0
  1.0 0.0
  1.0 2.0
  9.1 3.0 7.0
  0.5 1.05
  1.6 1.05 2.0
  5.0 7.0
  500.0 750.0
  20.0 0.5
  0.05
  13.33 1.0
  BeginList
    \"standard armor\" 0.2 0.5
  EndList
  0.0 0.0
  0.5 1.0 3.0 5.0
  1.0 2.0
  700.0 700.0
  333.33 10.0
  0.01
  133.33 1.0
  BeginList
    \"standard armor\" 0.2 0.5
  EndList
  0.0 0.0
  0.25 0.5 1.0 2.0
  1.0 2.0
  500.0 600.0
  333.33 10.0
  0.01
  133.33 1.0
  BeginList
    \"standard armor\" 0.2 0.5
  EndList
  0.0 0.0
  0.05 0.1 0.5 1.0
EndList
BeginChart
1 99 BeginList \"no effect\" 1 90 stunned 91 100 EndList
99 149 BeginList \"no effect\" 1 70 stunned 71 100 EndList
149 199 BeginList \"no effect\" 1 59 stunned 60 100 EndList
199 249 BeginList \"no effect\" 1 54 stunned 55 94 dazed 95 100 EndList
249 349 BeginList \"no effect\" 1 39 stunned 40 89 dazed 90 100 EndList
349 449 BeginList \"no effect\" 1 19 stunned 20 70 dazed 80 100 EndList
449 549 BeginList stunned 1 59 dazed 50 93 wounded 94 100 EndList
549 699 BeginList stunned 1 30 dazed 31 90 wounded 91 100 EndList
699 1000 BeginList stunned 1 20 dazed 21 84 wounded 85 100 EndList
EndChart
BeginChart
1 99 10 BeginList \"no effect\" 1 95 wounded 96 100 EndList
99 149 15 BeginList \"no effect\" 1 90 wounded 91 100 EndList
149 199 20 BeginList \"no effect\" 1 85 wounded 86 100 EndList
199 249 25 BeginList \"no effect\" 1 80 wounded 81 100 EndList
249 299 30 BeginList \"no effect\" 1 75 wounded 76 100 EndList
299 349 35 BeginList \"no effect\" 1 70 wounded 71 100 EndList
349 399 40 BeginList \"no effect\" 1 50 wounded 51 95 incapacitated 96 100 EndList
399 449 45 BeginList \"no effect\" 1 30 wounded 31 90 incapacitated 91 95 dead 96 100 EndList
449 499 50 BeginList \"no effect\" 1 15 wounded 16 70 incapacitated 71 90 dead 91 100 EndList
499 549 55 BeginList wounded 1 50 incapacitated 51 80 dead 81 100 EndList
549 599 60 BeginList wounded 1 30 incapacitated 31 70 dead 71 100 EndList
599 649 65 BeginList wounded 1 25 incapacitated 26 65 dead 66 100 EndList
649 699 70 BeginList wounded 1 20 incapacitated 21 60 dead 61 100 EndList
699 749 75 BeginList wounded 1 15 incapacitated 16 55 dead 56 100 EndList
749 799 80 BeginList wounded 1 10 incapacitated 11 50 dead 51 100 EndList
799 849 85 BeginList wounded 1 9 incapacitated 10 45 dead 46 100 EndList
849 899 90 BeginList wounded 1 7 incapacitated 8 40 dead 41 100 EndList
899 949 95 BeginList wounded 1 5 incapacitated 6 35 dead 36 100 EndList
949 1000 100 BeginList wounded 1 3 incapacitated 4 30 dead 31 100 EndList
EndChart
";

    fn inline() -> Ecm {
        parse(GRENADE).unwrap()
    }

    fn game() -> Option<Ecm> {
        match read(Path::new("data/kit/ecm.txt")) {
            Ok(e) => Some(e),
            Err(e) => {
                eprintln!("SKIPPED: no game data for the explosion chart: {e}");
                None
            }
        }
    }

    /// How many of the rolls 1 to 100 give each health outcome: dead, incapacitated, wounded
    fn odds(e: &Ecm, name: &str, meters: f32) -> (u32, u32, u32) {
        let zone = &e.explosion(name).unwrap().zone;
        let mut n = (0, 0, 0);
        for roll in 1..=100 {
            match e.evaluate(zone, meters, None, roll).health {
                Effect::Dead => n.0 += 1,
                Effect::Incapacitated => n.1 += 1,
                Effect::Wounded => n.2 += 1,
                Effect::Nothing => {}
            }
        }
        n
    }

    #[test]
    fn a_mods_file_of_one_more_explosion_adds_to_the_games_and_leaves_its_charts() {
        let game = FALLBACK.as_bytes().to_vec();
        let list = &GRENADE[..GRENADE.find("BeginChart").unwrap_or(GRENADE.len())];
        let more = list.replace("Grenade", "SGrenade").into_bytes();
        assert!(parse(&String::from_utf8_lossy(&more)).is_err(), "by itself it is no model");
        let (both, alone) = (layered(&[more.clone(), game]).expect("the game's charts are there"), Ecm::fallback());
        let names: Vec<&str> = both.explosions.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Grenade", "Flashbang", "SGrenade", "Breaching Charge"], "its Flashbang takes the place of the game's");
        assert_eq!((both.stun, both.kill), (alone.stun, alone.kill));
        assert!(layered(&[more]).is_none());
    }

    #[test]
    fn reads_the_classes_with_their_zones_and_the_two_charts() {
        let e = inline();
        assert_eq!(e.explosions.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Grenade", "Flashbang", "Breaching Charge"]);
        let g = e.explosion("grenade").unwrap();
        assert!(!g.directional && g.back.is_none());
        assert_eq!((g.visual.as_str(), g.blast_radius, g.flash_radius), ("grenade", 15.0, 0.0));
        let z = &g.zone;
        assert_eq!((z.kill_range, z.stun_range, z.kill_energy, z.stun_energy), (15.0, 6.6, 900.0, 900.0));
        assert_eq!((z.kill_sq, z.kill_lin, z.kill_to_stun, z.stun_sq, z.stun_lin), (10.0, 60.0, 0.35, 13.33, 2.0));
        assert_eq!(z.armor, [Armor { name: "standard armor".into(), percent: 0.1, ratio: 0.5 }, Armor { name: "heavy armor".into(), percent: 0.2, ratio: 0.5 }]);
        assert_eq!((z.dazed_range, z.stunned_range, z.full_blast, z.blast_kill, z.blast_wounded, z.blast_stunned), (0.0, 0.0, 1.5, 5.0, 10.0, 15.0));
        let f = &e.explosion("Flashbang").unwrap().zone;
        assert_eq!((f.kill_range, f.stun_range, f.dazed_range, f.stunned_range), (1.0, 13.0, 5.0, 13.0));
        assert_eq!((e.kill.len(), e.stun.len()), (19, 9));
        assert_eq!(e.kill[0].non_human, 10);
    }

    #[test]
    fn a_directional_class_has_its_frame_and_three_more_zones() {
        let e = inline();
        let b = e.explosion("Breaching Charge").unwrap();
        assert!(b.directional);
        let d = b.back.as_ref().unwrap();
        assert_eq!((d.back_blast_radius, d.back_flash_radius), (1.0, 0.0));
        assert_eq!(d.frame, [1.0, 2.0, 9.1, 3.0, 7.0, 0.5, 1.05, 1.6, 1.05, 2.0]);
        assert_eq!((d.secondary.kill_energy, d.back.kill_energy, d.secondary_back.kill_energy), (500.0, 700.0, 500.0));
        assert_eq!(d.secondary_back.blast_stunned, 1.0);
    }

    #[test]
    fn a_chart_that_ends_early_or_has_a_bad_state_is_refused() {
        assert!(parse("BeginList \"Grenade\" 0 \"grenade\" 15.0").is_err());
        let bad = GRENADE.replace("wounded 1 3 incapacitated 4 30", "sleeping 1 3 incapacitated 4 30");
        assert!(parse(&bad).is_err());
    }

    // The odds the original's data gives a frag, with no armor (the notes' table)
    #[test]
    fn a_frags_odds_at_half_a_metre_two_four_and_five() {
        let e = inline();
        assert_eq!(odds(&e, "Grenade", 0.5), (60, 33, 7));
        assert_eq!(odds(&e, "Grenade", 2.0), (45, 40, 15));
        assert_eq!(odds(&e, "Grenade", 4.0), (20, 30, 50));
        assert_eq!(odds(&e, "Grenade", 5.0), (0, 5, 45));
        // Out to its reach every person keeps a 5 in 100 chance of a wound, and past it, none
        assert_eq!(odds(&e, "Grenade", 7.0), (0, 0, 5));
        assert_eq!(odds(&e, "Grenade", 14.9), (0, 0, 5));
        assert_eq!(odds(&e, "Grenade", 15.0), (0, 0, 0));
    }

    #[test]
    fn the_kill_energy_falls_with_the_distance_and_ends_at_the_reach() {
        let e = inline();
        let z = &e.explosion("Grenade").unwrap().zone;
        assert_eq!(Ecm::kill_energy(z, 0.0), 900.0);
        assert!((Ecm::kill_energy(z, 2.0) - 740.0).abs() < 1e-3);
        assert_eq!(Ecm::kill_energy(z, 15.0), 0.0);
        assert!(Ecm::kill_energy(z, 14.0) < 0.0);
    }

    #[test]
    fn armor_takes_some_kill_energy_and_gives_some_back_as_stun() {
        let e = inline();
        let z = &e.explosion("Grenade").unwrap().zone;
        let bare = e.evaluate(z, 2.0, None, 50);
        let heavy = e.evaluate(z, 2.0, Some("heavy armor"), 50);
        assert!((bare.kill_energy - 740.0).abs() < 1e-3);
        assert!((heavy.kill_energy - 592.0).abs() < 1e-3, "{}", heavy.kill_energy);
        // Stun: (1 - 0.2) * ((900 - 592) * 0.35 + 900 - 4 - 53.32) + 740 * 0.2 * 0.5
        let want = 0.8 * (308.0 * 0.35 + 900.0 - 4.0 - 53.32) + 74.0;
        assert!((heavy.stun_energy - want).abs() < 0.01, "{} {want}", heavy.stun_energy);
        assert_eq!(e.evaluate(z, 2.0, Some("no such armor"), 50), bare);
    }

    #[test]
    fn the_stun_chart_stuns_a_frags_survivors_within_its_stun_range() {
        let e = inline();
        let z = &e.explosion("Grenade").unwrap().zone;
        let stuns = |meters: f32| (1..=100).filter(|&r| e.evaluate(z, meters, None, r).stun != Stun::Nothing).count();
        assert!(stuns(2.0) > 90, "{}", stuns(2.0));
        // Beyond the stun range, and past the blast's killing reach, nothing
        assert_eq!(stuns(8.0), 0);
        // Within the killing reach each is at least stunned
        assert_eq!(stuns(4.0), 100);
    }

    #[test]
    fn a_flashbang_blast_only_harms_within_a_metre_and_stuns_by_its_chart() {
        let e = inline();
        let (dead, incapacitated, wounded) = odds(&e, "Flashbang", 0.5);
        assert!(dead + incapacitated + wounded > 0);
        assert_eq!(odds(&e, "Flashbang", 1.5), (0, 0, 0));
        let z = &e.explosion("Flashbang").unwrap().zone;
        // 5 m: 900 + 50 - 5 - 250 = 695, in the 549 to 699 row
        let o = e.evaluate(z, 5.0, None, 1);
        assert!((o.stun_energy - 695.0).abs() < 1e-3, "{}", o.stun_energy);
        assert_eq!(o.stun, Stun::Stunned);
        assert_eq!(e.evaluate(z, 5.0, None, 50).stun, Stun::Dazed);
        assert_eq!(e.evaluate(z, 5.0, None, 100).stun, Stun::Wounded);
        assert_eq!(e.evaluate(z, 13.0, None, 100).stun, Stun::Nothing);
    }

    #[test]
    fn the_flash_levels_go_by_range_and_by_looking() {
        let e = inline();
        let z = &e.explosion("Flashbang").unwrap().zone;
        assert_eq!(flash(z, 2.0, true, true), Flash::Strong);
        assert_eq!(flash(z, 4.9, true, true), Flash::Strong);
        // Facing away, or with something in the way: the weak level
        assert_eq!(flash(z, 2.0, false, true), Flash::Weak);
        assert_eq!(flash(z, 2.0, true, false), Flash::Weak);
        // Past the dazed range, however they look, at most the weak level
        assert_eq!(flash(z, 5.0, true, true), Flash::Weak);
        assert_eq!(flash(z, 12.9, true, true), Flash::Weak);
        assert_eq!(flash(z, 13.0, true, true), Flash::None);
        assert!(Flash::Strong > Flash::Weak && Flash::Weak > Flash::None);
    }

    // The original's table: the room's flash space, 3 m / 10 m / 20 m, facing and not
    #[test]
    fn the_flash_in_the_room_goes_by_its_flash_space() {
        use crate::map::FlashSpace::{Enclosed, Open, Small};
        let e = inline();
        let z = &e.explosion("Flashbang").unwrap().zone;
        let at = |space, m, toward| flash_in_room(z, m, toward, FlashPlace::SameRoom(space));
        // Small: everyone in the room, facing or not, strong in range and weak beyond
        for toward in [true, false] {
            assert_eq!(at(Small, 3.0, toward), Flash::Strong);
            assert_eq!(at(Small, 10.0, toward), Flash::Strong);
            assert_eq!(at(Small, 20.0, toward), Flash::Weak);
        }
        // Enclosed: by range alone within the stunned range; past it, only one who looks at it
        for toward in [true, false] {
            assert_eq!(at(Enclosed, 3.0, toward), Flash::Strong);
            assert_eq!(at(Enclosed, 10.0, toward), Flash::Weak);
        }
        assert_eq!(at(Enclosed, 20.0, true), Flash::Weak);
        assert_eq!(at(Enclosed, 20.0, false), Flash::None);
        // Open: facing matters; nothing beyond the stunned range
        assert_eq!(at(Open, 3.0, true), Flash::Strong);
        assert_eq!(at(Open, 3.0, false), Flash::Weak);
        assert_eq!(at(Open, 10.0, true), Flash::Weak);
        assert_eq!(at(Open, 10.0, false), Flash::None);
        assert_eq!(at(Open, 20.0, true), Flash::None);
        assert_eq!(at(Open, 20.0, false), Flash::None);
        // The steps are inclusive and have no fall-off between
        assert_eq!(at(Open, 5.0, true), Flash::Strong);
        assert_eq!(at(Open, 4.99, true), at(Open, 0.5, true));
    }

    #[test]
    fn the_flash_in_another_room_needs_nothing_in_the_way_and_ignores_looking() {
        let e = inline();
        let z = &e.explosion("Flashbang").unwrap().zone;
        let other = |m, clear| flash_in_room(z, m, false, FlashPlace::OtherRoom { clear });
        assert_eq!((other(3.0, true), other(10.0, true), other(20.0, true)), (Flash::Strong, Flash::Weak, Flash::None));
        assert_eq!((other(3.0, false), other(10.0, false), other(20.0, false)), (Flash::None, Flash::None, Flash::None));
        assert_eq!(flash_in_room(z, 3.0, true, FlashPlace::OtherRoom { clear: true }), Flash::Strong);
    }

    #[test]
    fn an_operative_takes_one_level_less() {
        assert_eq!(operative_level(Flash::Strong), Flash::Weak);
        assert_eq!(operative_level(Flash::Weak), Flash::None);
        assert_eq!(operative_level(Flash::None), Flash::None);
    }

    #[test]
    fn something_not_a_person_takes_the_charts_damage_for_the_energy() {
        let e = inline();
        let z = &e.explosion("Grenade").unwrap().zone;
        assert_eq!(e.non_human_damage(z, 0.0), 95);
        assert_eq!(e.non_human_damage(z, 7.0), 10);
        assert_eq!(e.non_human_damage(z, 15.0), 0);
    }

    #[test]
    fn the_built_in_model_reads_and_has_both_classes() {
        let e = Ecm::fallback();
        assert!(e.explosion("Grenade").is_some() && e.explosion("Flashbang").is_some());
    }

    #[test]
    fn the_games_file_reads_and_has_the_classes_the_items_name() {
        let Some(e) = game() else { return };
        for name in ["Grenade", "Flashbang", "Small Spherical", "Medium Spherical", "Large Spherical", "Breaching Charge", "C4", "Proximity Mine", "claymore"] {
            assert!(e.explosion(name).is_some(), "no {name}");
        }
        assert_eq!(e.explosions.len(), 9);
        assert!(e.explosions.iter().filter(|x| x.directional).all(|x| x.back.is_some()));
        assert!(e.explosions.iter().filter(|x| !x.directional).all(|x| x.back.is_none()));
        assert_eq!((e.kill.len(), e.stun.len()), (19, 9));
        // The frag's numbers as the notes have them
        let g = e.explosion("Grenade").unwrap();
        assert_eq!(g.zone.kill_energy, 900.0);
        assert_eq!(odds(&e, "Grenade", 0.5), (60, 33, 7));
        assert_eq!(odds(&e, "Grenade", 5.0), (0, 5, 45));
        // Every grenade item's class is in the file
        if let Ok(dir) = std::fs::read_dir("data/kit") {
            for f in dir.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("eq"))) {
                if let Some(def) = std::fs::read(&f).ok().and_then(|b| crate::equipment::parse(&String::from_utf8_lossy(&b))) {
                    assert!(e.explosion(def.class_name()).is_some(), "{}: no class {}", f.display(), def.class_name());
                }
            }
        }
    }
}
