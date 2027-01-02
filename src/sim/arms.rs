//! The guns a player carries: a primary and a secondary, each with its magazine and reserve and
//! the way it is set to fire, from the weapon's file (`data/kit/*.wpn`, see `weapon`). A player
//! with none carries the MP5K as before, firing full auto at 800 rounds a minute.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock, PoisonError};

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

/// What a player wants a gun to start in, per class of gun: the stock option's own value
/// (`Inherit`), or one chosen for the class. A gun without the chosen mode starts in the fastest it has;
/// a safety is chosen for any gun, with or without the safety flag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartPref {
    #[default]
    Inherit,
    Single,
    Burst,
    Auto,
    Safety,
}

/// The names of the `StartPref`s, as the settings take them
pub const START_PREFS: [&str; 5] = ["inherit", "single", "burst", "auto", "safety"];

impl StartPref {
    pub fn name(self) -> &'static str {
        START_PREFS[self as usize]
    }

    pub fn from_code(c: u8) -> Option<StartPref> {
        [StartPref::Inherit, StartPref::Single, StartPref::Burst, StartPref::Auto, StartPref::Safety].get(c as usize).copied()
    }

    pub fn from_name(n: &str) -> Option<StartPref> {
        START_PREFS.iter().position(|p| *p == n).and_then(|i| StartPref::from_code(i as u8))
    }

    /// What the original's PREFERRED RATE OF FIRE (0 full auto, 1 three round burst, 2 single round,
    /// 3 safety) asks of a gun: a gun without the mode starts in its fastest, which is
    /// the original's own fallback. Full auto is the gun's fastest, so it is `Inherit`.
    pub fn of_rate_of_fire(code: usize) -> StartPref {
        match code {
            1 => StartPref::Burst,
            2 => StartPref::Single,
            3 => StartPref::Safety,
            _ => StartPref::Inherit,
        }
    }
}

/// The classes of gun a player sets a start mode for (the class is the weapon file's own, see
/// `fov::GunClass::of`): assault rifles, submachine guns, shotguns and pistols
pub const START_CLASSES: [crate::fov::GunClass; 4] = [crate::fov::GunClass::Rifle, crate::fov::GunClass::Smg, crate::fov::GunClass::Shotgun, crate::fov::GunClass::Pistol];

/// The names the settings carry for `START_CLASSES`
pub const START_CLASS_NAMES: [&str; 4] = ["rifle", "smg", "shotgun", "pistol"];

/// A player's start mode for each of `START_CLASSES`. The default is the original's (every gun
/// in its own first mode), which the settings start at too (Legacy); `ENHANCED` is what the
/// Enhanced preset sets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartModes(pub [StartPref; 4]);

impl StartModes {
    /// The four rows as the codes a file keeps them by
    pub fn codes(&self) -> [u8; 4] {
        self.0.map(|p| p as u8)
    }

    /// The rows kept as `codes`, if every code is one
    pub fn from_codes(codes: [u8; 4]) -> Option<StartModes> {
        Some(StartModes([StartPref::from_code(codes[0])?, StartPref::from_code(codes[1])?, StartPref::from_code(codes[2])?, StartPref::from_code(codes[3])?]))
    }

    /// What the Enhanced preset sets: rifles and subguns on single, the rest as the original
    pub const ENHANCED: StartModes = StartModes([StartPref::Single, StartPref::Single, StartPref::Inherit, StartPref::Inherit]);

    /// The mode `w` starts in. With `select` (`Sim::fire_select`) the original's own rule: the chosen mode where the gun has
    /// it, else its fastest (auto, burst, single, safety); a safety for any gun. A gun of a class with no row of its own (a
    /// sniper rifle, a machine gun) takes `global`, the option itself. Without `select` the rule before recording version 105,
    /// which has no safety and keeps the rows for the four classes only.
    pub fn of(&self, w: &Weapon, select: bool, global: StartPref) -> Mode {
        let class = w.gun_class();
        let row = START_CLASSES.iter().position(|c| *c == class).map(|i| self.0[i]);
        let wanted = row.unwrap_or(if select { global } else { StartPref::Inherit });
        Self::pick(w.modes, wanted, select)
    }

    /// The mode a gun with `modes` starts in for `wanted`
    fn pick(modes: crate::weapon::Modes, wanted: StartPref, select: bool) -> Mode {
        let mode = match wanted {
            StartPref::Inherit => return if select { modes.fastest() } else { modes.first() },
            StartPref::Single => Mode::Single,
            StartPref::Burst => Mode::Burst,
            StartPref::Auto => Mode::Auto,
            StartPref::Safety if select => return Mode::Safety,
            StartPref::Safety => return modes.first(),
        };
        if modes.has(mode) { mode } else if select { modes.fastest() } else { modes.first() }
    }

    /// The mode the gun every man has when his kit gives none starts in (`BARE_MODES`), by `global`
    pub fn of_bare(global: StartPref) -> Mode {
        Self::pick(BARE_MODES, global, true)
    }
}

/// The modes of the gun a man carries when his kit gives none (the weapon file of the MP5's has all four)
pub const BARE_MODES: crate::weapon::Modes = crate::weapon::Modes { safety: true, single: true, burst: true, auto: true };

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
    /// The mode the player left it in when he went to another man, for when he comes back to this one (see `Sim::make_own`)
    pub left: Option<Mode>,
    /// Its magazines while it is put away (`Sim::reload_rules`); the one in the hand has them in `PlayerState::mags`
    pub mags: super::reload::Mags,
}

/// What a player carries
#[derive(Clone, Debug)]
pub struct Arms {
    /// The primary, then the secondary. Empty means the MP5K.
    pub held: Vec<Held>,
    /// Which is in the hand
    pub current: usize,
    /// How the implicit gun is set when the kit gives none (`Sim::fire_select`); the held guns keep their own
    pub bare: Mode,
    /// As `Held::left`, for the implicit gun
    pub bare_left: Option<Mode>,
    /// How many rounds of a burst are still to fire
    pub burst: u8,
    /// Until when the gun just taken out is being drawn (`Sim::fire_select`: the fire mode key waits)
    pub draw_until: f32,
    /// Whether the trigger was down at the last tick: single shots and bursts need it let go
    pub down: bool,
}

impl Default for Arms {
    fn default() -> Arms {
        Arms { held: Vec::new(), current: 0, bare: Mode::Auto, bare_left: None, burst: 0, draw_until: 0.0, down: false }
    }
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
            h.mags = std::mem::take(&mut self.mags);
        }
    }

    /// Takes out the other gun, if they carry two and it can be done now. A reload or a burst
    /// under way is given up, and the gun cannot fire until it is drawn.
    ///
    /// With `fresh_aim` (the gun handling rule) the gun taken out starts its spread as a gun first drawn does, not from what the one
    /// put away had opened; nothing of it is touched when no swap happens.
    pub fn switch_gun(&mut self, now: f32, fresh_aim: bool) -> bool {
        if self.arms.held.len() < 2 || self.throw.is_some() {
            return false;
        }
        self.stow();
        self.arms.current = (self.arms.current + 1) % self.arms.held.len();
        let h = &self.arms.held[self.arms.current];
        (self.ammo, self.reserve) = (h.ammo, h.reserve);
        self.mags = h.mags.clone();
        self.spare_mags = None;
        (self.reload_until, self.hands) = (None, None);
        self.arms.burst = 0;
        self.next_shot = now + DRAW_SECONDS;
        self.arms.draw_until = now + DRAW_SECONDS;
        if fresh_aim {
            self.aim = super::aim::Aim { look: self.aim.look, ..super::aim::Aim::default() };
        }
        true
    }

    /// Sets the gun in the hand to its next way of firing, if it has more than one. With `select` (`Sim::fire_select`) the
    /// safety is in the cycle.
    pub fn cycle_mode(&mut self, select: bool) -> Option<Mode> {
        let Some(h) = self.arms.held.get_mut(self.arms.current) else {
            // The implicit gun has the four modes, and the key steps it only under the rule
            if !select {
                return None;
            }
            self.arms.bare = BARE_MODES.cycle(self.arms.bare);
            self.arms.burst = 0;
            return Some(self.arms.bare);
        };
        h.mode = if select { h.weapon.modes.cycle(h.mode) } else { h.weapon.modes.next(h.mode) };
        self.arms.burst = 0;
        Some(h.mode)
    }

    /// Takes on `kit`, each gun with how many spare magazines it has: the first in the hand,
    /// loaded, each in the mode `starts` gives it. At most a primary and a secondary.
    pub fn arm(&mut self, kit: &[(Rc<Weapon>, u32)], starts: StartModes, select: bool, global: StartPref) {
        self.arms = Arms {
            held: kit.iter().take(2).map(|(w, spare)| Held { weapon: w.clone(), ammo: w.magazine, reserve: spare.saturating_mul(w.magazine), mode: starts.of(w, select, global), spare: *spare, left: None, mags: Default::default() }).collect(),
            bare: if select { StartModes::of_bare(global) } else { Mode::Auto },
            ..Arms::default()
        };
        if let Some(h) = self.arms.held.first() {
            (self.ammo, self.reserve) = (h.ammo, h.reserve);
        }
        (self.mags, self.spare_mags) = (Default::default(), None);
    }

    /// Sets each gun carried to the mode `starts` gives it
    pub fn start_in(&mut self, starts: StartModes, select: bool, global: StartPref) {
        for h in &mut self.arms.held {
            h.mode = starts.of(&h.weapon, select, global);
        }
        if select {
            self.arms.bare = StartModes::of_bare(global);
        }
        self.arms.burst = 0;
    }

    /// The player goes to another man: each gun's mode is kept for when he comes back
    pub fn keep_modes(&mut self) {
        for h in &mut self.arms.held {
            h.left = Some(h.mode);
        }
        self.arms.bare_left = Some(self.arms.bare);
    }

    /// The player takes the man over: each gun goes to the mode the player left it in, else to the one `starts` gives it,
    /// which on full auto (no wish) is the mode it has
    pub fn take_modes(&mut self, starts: StartModes, global: StartPref) {
        let wish = global != StartPref::Inherit;
        for h in &mut self.arms.held {
            h.mode = h.left.unwrap_or(if wish { starts.of(&h.weapon, true, global) } else { h.mode });
        }
        self.arms.bare = self.arms.bare_left.unwrap_or(if wish { StartModes::of_bare(global) } else { self.arms.bare });
        self.arms.burst = 0;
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

    /// Fills every gun, its spare magazines and every grenade type to what the kit started with;
    /// with no kit, to the starting loadout's counts
    pub fn refill(&mut self, loadout: (u32, u32, u32)) {
        let current = self.arms.current;
        for (i, h) in self.arms.held.iter_mut().enumerate() {
            (h.ammo, h.reserve) = (h.weapon.magazine, h.spare * h.weapon.magazine);
            h.mags = Default::default();
            if i == current {
                (self.ammo, self.reserve) = (h.ammo, h.reserve);
            }
        }
        if self.arms.held.is_empty() {
            (self.ammo, self.reserve) = (loadout.0, loadout.1);
        }
        (self.mags, self.spare_mags) = (Default::default(), None);
        for i in &mut self.gear.items {
            i.left = i.full;
        }
        self.grenades_left = self.gear.items.get(self.gear.current).map_or(loadout.2, |i| i.left);
    }

    /// What `equip` was given, with the counts it started with
    pub fn grenade_kit(&self) -> Vec<(Rc<GrenadeDef>, u32)> {
        self.gear.items.iter().map(|i| (i.def.clone(), i.full)).collect()
    }

    /// Has the grenades of type `k` ready to be taken out
    pub fn hold_grenade(&mut self, k: usize) {
        self.stow_grenades();
        if let Some(i) = self.gear.items.get(k) {
            self.grenades_left = i.left;
            self.gear.current = k;
        }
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

    /// Whether a grenade is seen in his hand: one is out and not thrown yet, and with none left his hands are empty
    pub fn shows_grenade(&self) -> bool {
        self.equipped_grenade && self.throw.map_or(self.grenades_left > 0, |t| !t.thrown)
    }

    /// What the screen says of the grenade out: its name and how many, none for the plain frag
    /// grenades of a player with no kit
    pub fn grenade_label(&self) -> Option<String> {
        self.gear.items.get(self.gear.current).map(|i| i.def.label())
    }
}

/// What is in his hand when the work begins
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hand {
    Gun,
    Grenade,
    /// A kit or another item, which is not put away
    Item,
}

/// How a man stands, for the choice of motion
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stance {
    pub crouched: bool,
    pub terrorist: bool,
}

/// The gun put away, and drawn again, for what he holds: none for an item that stays in hand
pub fn gun_motions(hand: Hand, at: Stance) -> Option<[&'static str; 2]> {
    Some(match (hand, at.crouched) {
        (Hand::Gun, true) if at.terrorist => ["rwtc_pr2", "rwtc_pr1"],
        (Hand::Gun, true) => ["h_w1_cr", "d_w1_cr"],
        (Hand::Gun, false) => ["h_w1_up", "d_w1_up"],
        (Hand::Grenade, true) => ["gr_h_cr", "gr_rd_cr"],
        (Hand::Grenade, false) => ["gr_h_up", "gr_rd_up"],
        (Hand::Item, _) => return None,
    })
}

/// What man `slot` has in his hand
pub fn hand_of(sim: &super::Sim, slot: usize) -> Hand {
    if sim.gadgets.loadout_of(slot).and_then(|l| l.kind()).is_some() {
        Hand::Item
    } else if sim.players.get(slot).is_some_and(|p| p.equipped_grenade) {
        Hand::Grenade
    } else {
        Hand::Gun
    }
}

/// How long the putting away of what he holds lasts, by the motion's own file: no time for an item that stays in
/// hand, or with no such file
pub fn away_seconds(hand: Hand, at: Stance, clock: bool) -> f32 {
    gun_motions(hand, at).map_or(0.0, |[away, _]| motion_seconds(away)) / crate::motion::scale(clock)
}

/// How long drawing it again lasts, likewise
pub fn draw_seconds(hand: Hand, at: Stance, clock: bool) -> f32 {
    gun_motions(hand, at).map_or(0.0, |[_, draw]| motion_seconds(draw)) / crate::motion::scale(clock)
}

/// How long a man's hand is at a door before it moves, by the motion `name` he plays: the original uses the door at
/// that motion's 17th, 24th or 50th frame, whatever the file's own length. No time with no such file
pub fn door_seconds(name: &'static str, clock: bool) -> f32 {
    let frames = match name {
        "tau_opn" => 50.0,
        "tac_dr" => 24.0,
        _ => 17.0,
    };
    if motion_seconds(name) > 0.0 { frames / crate::motion::rate(clock) } else { 0.0 }
}

pub(super) fn motion_seconds(name: &'static str) -> f32 {
    static LENGTHS: OnceLock<Mutex<HashMap<&'static str, f32>>> = OnceLock::new();
    let mut lengths = LENGTHS.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner);
    *lengths.entry(name).or_insert_with(|| super::characters::load_motion(name).map_or(0.0, |m| m.frames as f32 / crate::motion::OLD_MOTION_FPS))
}

