//! How long a reload and a change of what is held last, and the magazines of a gun (`Sim::reload_rules`). Both last as
//! their motions, stretched by what the man carries, his wounds and his moving, tick by tick.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use super::arms::{Hand, Stance, gun_motions};
use super::{Actor, RELOAD_SECONDS, Sim, movement};

/// Frames each motion of a change of guns ends short of its file
const CUT_FRAMES: u32 = 5;

/// How much longer the motions of a man take while he moves
const MOVING: f32 = 1.05;

/// A motion's time left under this is over: what a run of ticks leaves by rounding
const OVER: f32 = 1e-3;

/// The rounds in each magazine of a gun, and which one is in it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mags {
    pub rounds: Vec<u32>,
    pub at: usize,
}

impl Mags {
    /// Takes the count of the gun in the hand: the rounds in it, and the others' sum. A list that says another sum (a
    /// gun just taken up, or one filled again) is made anew, every spare full and the rest in the last
    pub fn sync(&mut self, ammo: u32, reserve: u32, capacity: u32) {
        if let Some(r) = self.rounds.get_mut(self.at) {
            *r = ammo;
            if self.rounds.iter().sum::<u32>() == ammo + reserve {
                return;
            }
        }
        self.rounds = vec![ammo];
        self.at = 0;
        let mut left = reserve;
        while left > 0 {
            let n = left.min(capacity.max(1));
            self.rounds.push(n);
            left -= n;
        }
    }

    /// Spare magazines with a round in them
    pub fn spares(&self) -> u32 {
        self.rounds.iter().enumerate().filter(|&(k, &n)| k != self.at && n > 0).count() as u32
    }

    /// Puts another magazine in: going round from the one in the gun, the first full one, else the fullest. The one
    /// taken out keeps its rounds
    pub fn swap(&mut self, capacity: u32) {
        let n = self.rounds.len();
        let mut best = self.at;
        for step in 1..n {
            let k = (self.at + step) % n;
            if self.rounds[k] >= capacity {
                best = k;
                break;
            }
            if self.rounds[k] > self.rounds[best] {
                best = k;
            }
        }
        self.at = best;
    }

    /// Puts one shell of the last magazine that has one into the one in the gun
    pub fn load_shell(&mut self, capacity: u32) {
        let from = self.rounds.iter().enumerate().rposition(|(k, &n)| k != self.at && n > 0);
        if let (Some(k), Some(&held)) = (from, self.rounds.get(self.at)) {
            if held < capacity {
                self.rounds[k] -= 1;
                self.rounds[self.at] += 1;
            }
        }
    }
}

/// A reload or a change of guns under way
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Running {
    /// A reload, or anything else that ends when a reload would (a sidearm drawn); else a change of what is held
    pub reload: bool,
    /// The motions' own seconds, whole and left
    pub total: f32,
    pub left: f32,
    /// When the time left was last counted, and the stretch it has run at since
    pub mark: f32,
    pub stretch: f32,
    /// When it ends at that stretch, as written to the man's own time: another writer of that time ends this
    pub until: f32,
}

impl Running {
    pub fn new(reload: bool, motion: f32, now: f32, stretch: f32) -> Running {
        Running { reload, total: motion, left: motion, mark: now, stretch, until: now + motion * stretch }
    }

    /// Counts the time gone at the stretch it had, and takes the stretch of now
    pub fn advance(&mut self, now: f32, stretch: f32) {
        self.left -= (now - self.mark) / self.stretch;
        (self.mark, self.stretch) = (now, stretch);
        self.until = if self.left <= OVER { now } else { now + self.left * stretch };
    }

    /// How long the whole lasts at the stretch of now
    pub fn seconds(&self) -> f32 {
        self.total * self.stretch
    }
}

/// How much longer a man's motions take: by his load and wounds (none for the load: the wounds alone), a twentieth more
/// while he moves, never more than 1.4 in all
pub fn stretch(load: Option<u32>, wounds: u8, fatigued: bool, moving: bool) -> f32 {
    let slow = 1.0 / movement::slowdown_tired(load, wounds, fatigued);
    let factor = match load {
        Some(load) => movement::load_factor_tired(load, wounds, fatigued),
        None => slow,
    };
    (factor * if moving { MOVING } else { 1.0 }).min(1.4)
}

/// The motion of a reload, by the gun's reload class, the man's stance and side, and whether the magazine is empty
pub fn motion(class: &str, crouched: bool, empty: bool, terrorist: bool) -> &'static str {
    match (class, crouched) {
        ("pistol", false) if terrorist => "ter_pis_mag_change",
        ("pistol", false) => "mg_w1_up",
        ("pistol", true) => "mg_w1_cr",
        ("shotgun", _) => "twm_shu_loop",
        ("bolt action", false) => "twm_shu",
        ("bolt action", true) => "twm_snc",
        (_, false) if terrorist => "ter_mag_change",
        (_, true) if terrorist => "twm_mp3",
        (_, false) if empty => "twm_mp1",
        (_, false) => "twm_mp2",
        (_, true) if empty => "twm_mp3",
        (_, true) => "twm_mp4",
    }
}

pub(super) fn frames(name: &'static str) -> Option<u32> {
    static FRAMES: OnceLock<Mutex<HashMap<&'static str, Option<u32>>>> = OnceLock::new();
    let mut frames = FRAMES.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner);
    *frames.entry(name).or_insert_with(|| super::characters::load_motion(name).map(|m| m.frames as u32))
}

/// The seconds of a reload before the stretch: none without its motion's file
pub fn seconds(class: &str, crouched: bool, empty: bool, terrorist: bool) -> Option<f32> {
    frames(motion(class, crouched, empty, terrorist)).map(|n| n as f32 / crate::motion::MOTION_FPS)
}

/// The seconds of a change from what is in hand to what is taken, before the stretch: the one put away and the other
/// drawn. None for an item that stays in hand, or without a motion's file
pub fn change_seconds(from: Hand, to: Hand, at: Stance) -> Option<f32> {
    let away = frames(gun_motions(from, at)?[0])?;
    let draw = frames(gun_motions(to, at)?[1])?;
    Some((away.saturating_sub(CUT_FRAMES) + draw.saturating_sub(CUT_FRAMES)) as f32 / crate::motion::MOTION_FPS)
}

impl Sim {
    /// Whether `slot`'s reloads and changes go by `Sim::reload_rules`: not with the modern handling, nor for an Elite
    /// teammate, who keeps the times he had
    /// par+: rainbow_ai
    pub(crate) fn ruled_hands(&self, slot: usize) -> bool {
        self.reload_rules && !self.modern_handling && !self.players[slot].elite_played
    }

    pub(crate) fn player_stretch(&self, slot: usize) -> f32 {
        let p = &self.players[slot];
        stretch(self.paced_load(Actor::Player(slot)), p.wounds, self.tired(slot), p.moved_speed > 0.0)
    }

    /// Starts the reload of the gun in `slot`'s hand
    pub(crate) fn begin_reload(&mut self, slot: usize) {
        let now = self.time;
        let stretch = self.player_stretch(slot);
        let ruled = self.ruled_hands(slot);
        let p = &mut self.players[slot];
        let class = p.arms.weapon().map_or("subgun", |w| w.reload_class.as_str());
        let run = seconds(class, p.player.crouched, p.ammo == 0, false).filter(|_| ruled).map(|m| Running::new(true, m, now, stretch));
        p.reload_until = Some(run.map_or(now + RELOAD_SECONDS, |r| r.until));
        p.reload_for = run.map_or(RELOAD_SECONDS, |r| r.seconds());
        p.hands = run;
    }

    /// Holds `slot`'s hands for the change from `from` to `to`, under the rule: no shot, reload or mode key until it is
    /// over. Without the rule what the swap itself set stands
    pub(crate) fn begin_change(&mut self, slot: usize, from: Hand, to: Hand) {
        self.begin_change_at(slot, from, to, self.time);
    }

    /// `begin_change` that starts at `now`, which may be a moment still to come
    pub(super) fn begin_change_at(&mut self, slot: usize, from: Hand, to: Hand, now: f32) {
        if !self.ruled_hands(slot) {
            return;
        }
        // The held trigger's pull ends here: once the change is over it is a new one
        self.let_go(slot, now);
        let stretch = self.player_stretch(slot);
        let p = &mut self.players[slot];
        let at = Stance { crouched: p.player.crouched, terrorist: false };
        let Some(motion) = change_seconds(from, to, at) else { return };
        let run = Running::new(false, motion, now, stretch);
        p.reload_until = None;
        (p.arms.draw_until, p.next_shot, p.hands) = (run.until, run.until, Some(run));
    }

    /// Whether `slot` is putting one thing away and drawing another, under the rule
    pub(crate) fn changing(&self, slot: usize) -> bool {
        let p = &self.players[slot];
        p.hands.is_some_and(|r| !r.reload) && p.arms.draw_until > self.time
    }

    /// One tick of what `slot`'s hands do: its end moves with the stretch of now, and the count of spare magazines is
    /// the list's
    pub(crate) fn step_hands(&mut self, slot: usize) {
        let ruled = self.ruled_hands(slot);
        let now = self.time;
        let stretch = if self.players[slot].hands.is_some() { self.player_stretch(slot) } else { 1.0 };
        let capacity = self.players[slot].arms.magazine(self.magazine);
        let p = &mut self.players[slot];
        if ruled && !p.mags.rounds.is_empty() {
            p.mags.sync(p.ammo, p.reserve, capacity);
            p.spare_mags = Some(p.mags.spares());
        } else {
            p.spare_mags = None;
        }
        let Some(mut run) = p.hands else { return };
        let written = if run.reload { p.reload_until == Some(run.until) } else { p.arms.draw_until == run.until };
        if !written {
            p.hands = None;
            return;
        }
        let before = run.until;
        run.advance(now, stretch);
        if run.reload {
            p.reload_until = Some(run.until);
            p.reload_for = run.seconds();
        } else {
            p.arms.draw_until = run.until;
            p.next_shot = if p.next_shot == before { run.until } else { p.next_shot.max(run.until) };
        }
        p.hands = (run.reload || run.until > now).then_some(run);
    }

    /// The end of a reload under the rule: a shotgun takes one shell, any other gun another of its magazines
    pub(crate) fn fill_by_magazines(&mut self, slot: usize) {
        let capacity = self.players[slot].arms.magazine(self.magazine);
        let p = &mut self.players[slot];
        p.mags.sync(p.ammo, p.reserve, capacity);
        let all = p.ammo + p.reserve;
        if p.arms.weapon().is_some_and(|w| w.reload_class == "shotgun") {
            p.mags.load_shell(capacity);
        } else {
            p.mags.swap(capacity);
        }
        p.ammo = p.mags.rounds[p.mags.at];
        p.reserve = all - p.ammo;
        p.spare_mags = Some(p.mags.spares());
    }
}
