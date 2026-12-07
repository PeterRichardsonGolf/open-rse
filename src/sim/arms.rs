//! The guns a player carries: a primary and a secondary, each with its magazine and reserve and
//! the way it is set to fire, from the weapon's file (`data/kit/*.wpn`, see `weapon`). A player
//! with none carries the MP5K as before, firing full auto at 800 rounds a minute.

use std::rc::Rc;

use super::PlayerState;
use super::aim::{Gun, MP5K};
use crate::equipment::{Class, GrenadeDef};
use crate::weapon::{Mode, Weapon};

/// Rounds in a burst
pub const BURST: u8 = 3;

/// How long taking out the other gun takes before it can fire, in seconds
pub const DRAW_SECONDS: f32 = 0.6;

/// How long a burst's last round waits before the next burst can begin, over the gun's own gap
pub const BURST_PAUSE: f32 = 0.2;

/// Kits the console's `arm` hands out, to try the guns without a plan: the first gun is in the hand
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Mp5,
    Shotgun,
    Sniper,
    Pistol,
    /// Any one weapon file of `data/kit` (`arm file pw_m4`), with a spare gun of the other slot
    File(Stem),
}

/// A weapon file's name without its extension (at most 24 letters, digits and underscores), small and
/// `Copy` so a console command can carry it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stem([u8; 24], u8);

impl Stem {
    pub fn new(name: &str) -> Option<Stem> {
        let ok = !name.is_empty() && name.len() <= 24 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        ok.then(|| {
            let mut bytes = [0u8; 24];
            bytes[..name.len()].copy_from_slice(name.as_bytes());
            Stem(bytes, name.len() as u8)
        })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0[..self.1 as usize]).unwrap_or("")
    }
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Mp5, Preset::Shotgun, Preset::Sniper, Preset::Pistol];

    pub fn name(self) -> &'static str {
        match self { Preset::Mp5 => "mp5", Preset::Shotgun => "shotgun", Preset::Sniper => "sniper", Preset::Pistol => "pistol", Preset::File(_) => "file" }
    }

    pub fn from_name(name: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name))
    }

    /// The console line that gives it
    pub fn line(self) -> &'static str {
        match self { Preset::Mp5 => "arm mp5", Preset::Shotgun => "arm shotgun", Preset::Sniper => "arm sniper", Preset::Pistol => "arm pistol", Preset::File(_) => "arm file" }
    }

    /// The weapon files, primary first, each with its spare magazines
    pub fn kit(self) -> Vec<(String, u32)> {
        let (a, b) = match self {
            Preset::Mp5 => ("pw_mp5.wpn".to_string(), "sw_45.wpn"),
            Preset::Shotgun => ("pw_shotgun.wpn".to_string(), "sw_9mm.wpn"),
            Preset::Sniper => ("pw_psg1.wpn".to_string(), "sw_45.wpn"),
            Preset::Pistol => ("sw_45.wpn".to_string(), "pw_mp5.wpn"),
            Preset::File(f) => (format!("{}.wpn", f.as_str()), if f.as_str().starts_with("sw_") { "pw_mp5.wpn" } else { "sw_45.wpn" }),
        };
        vec![(a, 6), (b.to_string(), 3)]
    }
}

/// Grenade kits the console's `gear` hands out, to try the grenades without a plan
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GearPreset {
    Flash,
    Frag,
    Smoke,
    /// Three flashbangs, then two frag grenades
    Mixed,
}

impl GearPreset {
    pub const ALL: [GearPreset; 4] = [GearPreset::Flash, GearPreset::Frag, GearPreset::Smoke, GearPreset::Mixed];

    pub fn name(self) -> &'static str {
        match self { GearPreset::Flash => "flash", GearPreset::Frag => "frag", GearPreset::Smoke => "smoke", GearPreset::Mixed => "mixed" }
    }

    pub fn from_name(name: &str) -> Option<GearPreset> {
        GearPreset::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name))
    }

    /// The equipment files, as a plan lists them, each with its count
    pub fn kit(self) -> Vec<(String, u32)> {
        let list: &[(&str, u32)] = match self {
            GearPreset::Flash => &[("ex_flash.eq", 3)],
            GearPreset::Frag => &[("ex_frag.eq", 3)],
            GearPreset::Smoke => &[("ex_smoke.eq", 2)],
            GearPreset::Mixed => &[("ex_flash.eq", 3), ("ex_frag.eq", 2)],
        };
        list.iter().map(|(f, n)| (f.to_string(), *n)).collect()
    }
}

/// A gun a player carries. While it is the one in the hand its rounds are counted in the
/// `PlayerState`'s `ammo` and `reserve`, and this holds them for when it is put away.
#[derive(Clone, Debug)]
pub struct Held {
    pub weapon: Rc<Weapon>,
    pub ammo: u32,
    pub reserve: u32,
    pub mode: Mode,
    /// The spare magazines it started with, for a player who comes back
    pub spare: u32,
}

/// What a player carries
#[derive(Clone, Debug, Default)]
pub struct Arms {
    /// The primary, then the secondary. Empty means the MP5K.
    pub held: Vec<Held>,
    /// Which is in the hand
    pub current: usize,
    /// How many rounds of a burst are still to fire
    pub burst: u8,
    /// Whether the trigger was down at the last tick: single shots and bursts need it let go
    pub down: bool,
}

impl Arms {
    /// The gun in the hand, if the player carries any
    pub fn weapon(&self) -> Option<&Weapon> {
        self.held.get(self.current).map(|h| &*h.weapon)
    }

    /// How the gun in the hand fires: full auto for the default MP5K
    pub fn mode(&self) -> Option<Mode> {
        self.held.get(self.current).map(|h| h.mode)
    }

    /// The numbers of its spread
    pub fn gun(&self) -> Gun {
        self.weapon().and_then(|w| w.gun).unwrap_or(MP5K)
    }

    /// Rounds in its magazine, given what the sim says of the default's
    pub fn magazine(&self, default: u32) -> u32 {
        self.weapon().map_or(default, |w| w.magazine)
    }

    /// Seconds from one round to the next
    pub fn cycle(&self) -> f32 {
        self.weapon().map_or(60.0 / 800.0, Weapon::cycle)
    }
}

impl PlayerState {
    /// The count of rounds the gun in the hand has, written back to what is carried
    fn stow(&mut self) {
        let (ammo, reserve, at) = (self.ammo, self.reserve, self.arms.current);
        if let Some(h) = self.arms.held.get_mut(at) {
            (h.ammo, h.reserve) = (ammo, reserve);
        }
    }

    /// Takes out the other gun, if they carry two and it can be done now. A reload or a burst
    /// under way is given up, and the gun cannot fire until it is drawn.
    pub fn switch_gun(&mut self, now: f32) -> bool {
        if self.arms.held.len() < 2 || self.throw.is_some() {
            return false;
        }
        self.stow();
        self.arms.current = (self.arms.current + 1) % self.arms.held.len();
        let h = &self.arms.held[self.arms.current];
        (self.ammo, self.reserve) = (h.ammo, h.reserve);
        self.reload_until = None;
        self.arms.burst = 0;
        self.next_shot = now + DRAW_SECONDS;
        true
    }

    /// Sets the gun in the hand to its next way of firing, if it has more than one
    pub fn cycle_mode(&mut self) -> Option<Mode> {
        let h = self.arms.held.get_mut(self.arms.current)?;
        h.mode = h.weapon.modes.next(h.mode);
        self.arms.burst = 0;
        Some(h.mode)
    }

    /// Takes on `kit`, each gun with how many spare magazines it has: the first in the hand,
    /// loaded, each in the mode it fires fastest in. At most a primary and a secondary.
    pub fn arm(&mut self, kit: &[(Rc<Weapon>, u32)]) {
        self.arms = Arms {
            held: kit.iter().take(2).map(|(w, spare)| Held { weapon: w.clone(), ammo: w.magazine, reserve: spare * w.magazine, mode: w.modes.first(), spare: *spare }).collect(),
            ..Arms::default()
        };
        if let Some(h) = self.arms.held.first() {
            (self.ammo, self.reserve) = (h.ammo, h.reserve);
        }
    }

    /// What `arm` was given
    pub fn kit(&self) -> Vec<(Rc<Weapon>, u32)> {
        self.arms.held.iter().map(|h| (h.weapon.clone(), h.spare)).collect()
    }

    /// The rounds of the gun in the hand and the other's, as the count stands now
    pub fn carried(&self) -> Vec<(u32, u32)> {
        self.arms.held.iter().enumerate().map(|(i, h)| if i == self.arms.current { (self.ammo, self.reserve) } else { (h.ammo, h.reserve) }).collect()
    }
}

/// A grenade-type item a player carries, with how many are left. While it is the one out, its
/// count is the `PlayerState`'s `grenades_left`, and this holds it for when another is out.
#[derive(Clone, Debug)]
pub struct Item {
    pub def: Rc<GrenadeDef>,
    pub left: u32,
    /// How many it started with, for a player who comes back
    pub full: u32,
}

/// The grenades a player carries: each type their kit gives, in its order. Empty means the
/// frag grenades the sim's loadout counts.
#[derive(Clone, Debug, Default)]
pub struct Gear {
    pub items: Vec<Item>,
    /// Which is out (or is next to be taken out)
    pub current: usize,
}

impl Gear {
    /// The kind in hand: what the kit's current item says, else the frag grenade
    pub fn def(&self) -> Rc<GrenadeDef> {
        self.items.get(self.current).map_or_else(|| Rc::new(GrenadeDef::frag()), |i| i.def.clone())
    }

    pub fn class(&self) -> Class {
        self.items.get(self.current).map_or(Class::Frag, |i| i.def.class)
    }
}

impl PlayerState {
    /// The count of the grenades in hand, written back to what is carried
    fn stow_grenades(&mut self) {
        let (left, at) = (self.grenades_left, self.gear.current);
        if let Some(i) = self.gear.items.get_mut(at) {
            i.left = left;
        }
    }

    /// Takes on the grenade-type items of a kit, each with its count, the first to be taken out
    pub fn equip(&mut self, kit: &[(Rc<GrenadeDef>, u32)]) {
        self.gear = Gear { items: kit.iter().map(|(def, n)| Item { def: def.clone(), left: *n, full: *n }).collect(), current: 0 };
        if let Some(i) = self.gear.items.first() {
            self.grenades_left = i.left;
        }
    }

    /// What `equip` was given, with the counts it started with
    pub fn grenade_kit(&self) -> Vec<(Rc<GrenadeDef>, u32)> {
        self.gear.items.iter().map(|i| (i.def.clone(), i.full)).collect()
    }

    /// The grenade the key takes out: with none out, the first type they have any of (or the
    /// first, if they have none left); with one out, the next type that has any left. Returns
    /// whether it changed which one is in the hand.
    pub fn pick_grenade(&mut self, out: bool) -> bool {
        self.stow_grenades();
        let n = self.gear.items.len();
        if n == 0 {
            return false;
        }
        let from = self.gear.current;
        let order: Vec<usize> = if out { (1..n).map(|k| (from + k) % n).collect() } else { (0..n).collect() };
        let next = order.iter().copied().find(|&k| self.gear.items[k].left > 0).unwrap_or(if out { from } else { 0 });
        self.gear.current = next;
        self.grenades_left = self.gear.items[next].left;
        next != from
    }

    /// The counts of each grenade type carried, as they stand now
    pub fn grenade_counts(&self) -> Vec<u32> {
        self.gear.items.iter().enumerate().map(|(k, i)| if k == self.gear.current { self.grenades_left } else { i.left }).collect()
    }

    /// What the screen says of the grenade out: its name and how many, none for the plain frag
    /// grenades of a player with no kit
    pub fn grenade_label(&self) -> Option<String> {
        self.gear.items.get(self.gear.current).map(|i| i.def.label())
    }
}
