//! The spread a gun's shots leave in, as the original's reticle has it (docs/terrorist-ai.md). How wide it can be comes from the
//! shooter's skill, the gun, how they move and their stance. Whenever how they move or their
//! stance changes it opens as wide, and then closes over a time the gun sets. Each shot opens it
//! further: with the trigger held it stays open between shots and opens by less each time, and
//! let go it closes again. Turning widens it too.

/// What a gun's file says of how it aims (after its ammunition's name, `data/kit/*.wpn`)
#[derive(Clone, Copy, Debug)]
pub struct Gun {
    /// How wide the spread is for each way of moving: stopped, shuffling (a slow walk, backing
    /// up, a side step), walking, walking fast and running
    pub moving: [f32; 5],
    /// Times that when crouched
    pub crouched: f32,
    /// How much the first shot opens the spread
    pub recoil: f32,
    /// Twice the time, in seconds, the spread takes to close
    pub close: f32,
}

/// The MP5K (pw_mp5k.wpn)
pub const MP5K: Gun = Gun { moving: [1.26, 1.75, 5.16, 7.59, 13.44], crouched: 0.70, recoil: 1.51, close: 0.76 };

/// A player's skill with a gun, out of 1: the original's operatives' Assault is mostly 80 to 100
pub const PLAYER_SKILL: f32 = 0.9;

/// How a shooter's handling bends what the gun's file says: each number is a factor on the gun's
/// own, so that every factor at 1 leaves the gun as its file has it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handling {
    /// On the gun's spread for each way of moving (`Gun::moving`)
    pub moving: [f32; 5],
    /// On the gun's crouched factor
    pub crouched: f32,
    /// On how much more than 1 the first shot opens the spread: it opens by `1 + (gun.recoil - 1) * recoil`
    pub recoil: f32,
    /// On the time the spread takes to close
    pub close: f32,
    /// On how much turning widens it (the square of how fast)
    pub turn: f32,
    /// On how much more than 1 a wound widens it: by `1 + 2 * wounded`, three times as wide at 1
    pub wounded: f32,
    /// Par+ (handling, rule `Rules::tap_growth`): on, a let-go trigger leaves the growth a shot opens the spread by
    /// (`Aim::growth`, lessened by each shot of a held trigger) to climb back to its full value as the spread closes
    pub keep_growth: bool,
}

impl Handling {
    /// The gun's file as it is, every factor 1: as the original plays
    pub const ORIGINAL: Handling = Handling { moving: [1.0; 5], crouched: 1.0, recoil: 1.0, close: 1.0, turn: 1.0, wounded: 1.0, keep_growth: false };

    /// Ours, not the original's, tuned with the owner: a gun handled as in newer tactical
    /// shooters, where walking and running cost less accuracy, each shot opens the spread by half
    /// as much and it closes in 0.6 of the time, and turning and a wound widen it by half as much;
    /// the slow walk (shuffle) takes 0.5, the owner's choice (2026-12-08)
    pub const MODERN: Handling = Handling { moving: [1.0, 0.5, 0.5, 0.45, 0.4], crouched: 1.0, recoil: 0.5, close: 0.6, turn: 0.5, wounded: 0.5, keep_growth: true };

    /// `MODERN` without its kept growth: how a game played before that rule has it
    pub const MODERN_RESET: Handling = Handling { keep_growth: false, ..Handling::MODERN };

    /// `MODERN` when `modern`, else `ORIGINAL`
    pub fn of(modern: bool) -> &'static Handling {
        if modern { &Handling::MODERN } else { &Handling::ORIGINAL }
    }

    /// `of`, with `MODERN`'s kept growth only where the game has its rule (`tap_growth`)
    pub fn of_rule(modern: bool, tap_growth: bool) -> &'static Handling {
        if modern && !tap_growth { &Handling::MODERN_RESET } else { Handling::of(modern) }
    }
}

/// The values of the `handling` setting: the gun's file as it is, or `Handling::MODERN`
pub const HANDLINGS: [&str; 2] = ["original", "modern"];

/// The widest a spread can be, in radians (15 degrees)
const WIDEST: f32 = 0.2617994;

/// How a shooter moves, as the gun's spread goes
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Pace {
    #[default]
    Stopped,
    Shuffle,
    Walk,
    WalkFast,
    Run,
}

/// The spread (radians) a gun settles at for a shooter of `skill` moving as `pace`, standing or
/// `crouched`, whole or `wounded`: what `Aim::step` closes to, read without stepping one
pub fn settled(gun: &Gun, h: &Handling, skill: f32, pace: Pace, crouched: bool, wounded: bool) -> f32 {
    let p = pace as usize;
    let size = (6.0 - 5.0 * skill) * (gun.moving[p] * h.moving[p]) * if crouched { gun.crouched * h.crouched } else { 1.0 } * if wounded { 1.0 + 2.0 * h.wounded } else { 1.0 };
    size * 0.00083
}

/// A shooter's spread
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Aim {
    /// The angle shots leave within, in radians
    pub angle: f32,
    /// What it closes from and to, and how long it has been closing
    pub from: f32,
    pub to: f32,
    pub since: f32,
    /// How much the next shot opens it, while the trigger is held
    pub growth: f32,
    /// How the shooter moved and stood when it last opened
    pub pace: Pace,
    pub crouched: bool,
    pub started: bool,
    /// Which way they faced, as an `Input`'s yaw, last time: how fast they turn widens it
    pub look: u16,
}

impl Aim {
    /// The spread `dt` seconds on, facing `look` (an `Input`'s yaw): opened afresh if how the
    /// shooter moves or stands has changed, held open while the trigger is, and otherwise
    /// closing. Turning widens it, by `1 + v^2` for `v` radians a second (a hundredth of that,
    /// tick by tick, with the trigger held). `wounded` makes it three times as wide. `h` bends
    /// each of the gun's numbers (`Handling::ORIGINAL` leaves them as they are).
    pub fn step(&mut self, gun: &Gun, h: &Handling, skill: f32, pace: Pace, crouched: bool, wounded: bool, trigger: bool, look: u16, dt: f32) {
        self.step_by(gun, h, Aim::skill_part(skill), pace, crouched, wounded, trigger, look, dt);
    }

    /// `step` with the skill's part of the spread given as it is (`base`, 6 for the worst shot):
    /// a teammate's comes from its stats by the original's rule (`original_ai::spread_scale`)
    #[allow(clippy::too_many_arguments)]
    pub fn step_by(&mut self, gun: &Gun, h: &Handling, base: f32, pace: Pace, crouched: bool, wounded: bool, trigger: bool, look: u16, dt: f32) {
        let turned = if self.started { look.wrapping_sub(self.look) as i16 as f32 * std::f32::consts::TAU / 65536.0 } else { 0.0 };
        let turn = turned / dt.max(1e-6);
        self.look = look;
        let p = pace as usize;
        let size = base * (gun.moving[p] * h.moving[p]) * if crouched { gun.crouched * h.crouched } else { 1.0 } * if wounded { 1.0 + 2.0 * h.wounded } else { 1.0 };
        // How much over 1 the first shot opens it, bent by the handling (as the file has it at 1)
        let recoil = if h.recoil == 1.0 { gun.recoil } else { 1.0 + (gun.recoil - 1.0) * h.recoil };
        if !self.started || pace != self.pace || crouched != self.crouched {
            *self = Aim { from: (size * 0.02).max(self.angle).min(WIDEST), to: size * 0.00083, since: 0.0, growth: recoil, pace, crouched, started: true, ..*self };
            self.angle = self.from;
            return;
        }
        self.to = size * 0.00083;
        if trigger {
            self.angle = (self.angle * (1.0 + 0.01 * h.turn * turn * turn)).min(WIDEST);
            self.from = self.angle;
            return;
        }
        let time = gun.close * h.close * 0.5;
        let was = self.since;
        self.since = (self.since + dt).min(time);
        if !h.keep_growth || self.since >= time {
            // The gun's full value again as soon as the trigger is let go or, kept, once the spread has closed
            self.growth = recoil;
        } else {
            // Kept, it comes back in step with the closing: a straight line from what it was when the trigger was let go to the
            // full value, taken tick by tick from the growth it has now (the share of what is left that this tick covers)
            self.growth += (recoil - self.growth) * ((self.since - was) / time) / (1.0 - was / time);
        }
        let left = 1.0 - self.since / time;
        self.angle = (((self.from - self.to) * left * left + self.to) * (1.0 + h.turn * turn * turn)).min(WIDEST);
    }

    /// The spread as it would be had the skill's part been `factor` times what it was all along: what it is, what it
    /// closes from and what it closes to
    pub fn rebase(&mut self, factor: f32) {
        self.angle = (self.angle * factor).min(WIDEST);
        self.from = (self.from * factor).min(WIDEST);
        self.to *= factor;
    }

    /// The skill's part of the spread for `skill` (out of 1): 6 for the worst shot
    pub fn skill_part(skill: f32) -> f32 {
        6.0 - 5.0 * skill
    }

    /// A shot opens the spread, by less with each while the trigger stays down
    pub fn fired(&mut self) {
        self.angle = (self.angle * self.growth).min(WIDEST);
        self.growth = (self.growth - 1.0) * 0.7 + 1.0;
        self.from = self.angle;
        self.since = 0.0;
    }

    /// How far off the aim a shot goes, in radians, and which way round it, from three numbers
    /// each between 0 and 1. Most go out toward the edge: on average at three quarters of it.
    pub fn throw(&self, u: [f32; 3]) -> (f32, f32) {
        ((1.0 - u[0] * u[1]) * self.angle, u[2] * std::f32::consts::TAU)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn settled(pace: Pace, crouched: bool) -> Aim {
        settled_with(&Handling::ORIGINAL, pace, crouched, false)
    }

    fn settled_with(h: &Handling, pace: Pace, crouched: bool, wounded: bool) -> Aim {
        let mut a = Aim::default();
        for _ in 0..120 {
            a.step(&MP5K, h, PLAYER_SKILL, pace, crouched, wounded, false, 0, DT);
        }
        a
    }

    #[test]
    fn the_settled_spread_is_what_a_gun_closes_to() {
        for h in [&Handling::ORIGINAL, &Handling::MODERN] {
            for pace in PACES {
                for (crouched, wounded) in [(false, false), (true, false), (false, true)] {
                    let a = settled_with(h, pace, crouched, wounded);
                    assert_eq!(super::settled(&MP5K, h, PLAYER_SKILL, pace, crouched, wounded).to_bits(), a.angle.to_bits(), "{pace:?} {crouched} {wounded}");
                }
            }
        }
    }

    const PACES: [Pace; 5] = [Pace::Stopped, Pace::Shuffle, Pace::Walk, Pace::WalkFast, Pace::Run];

    #[test]
    fn original_handling_leaves_the_spread_unchanged() {
        // Settled, at each pace, standing and crouched, whole and wounded: what the gun's file says
        for pace in PACES {
            for crouched in [false, true] {
                for wounded in [false, true] {
                    let size = (6.0 - 5.0 * PLAYER_SKILL) * MP5K.moving[pace as usize] * if crouched { MP5K.crouched } else { 1.0 } * if wounded { 3.0 } else { 1.0 };
                    let a = settled_with(&Handling::ORIGINAL, pace, crouched, wounded);
                    assert_eq!(a.angle.to_bits(), (size * 0.00083).to_bits(), "{pace:?} crouched {crouched} wounded {wounded}");
                }
            }
        }
        // The first shot opens it by the gun's own recoil, to the bit
        let mut a = settled(Pace::Stopped, false);
        let before = a.angle;
        a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, true, 0, DT);
        assert_eq!(a.growth.to_bits(), MP5K.recoil.to_bits());
        a.fired();
        assert_eq!(a.angle.to_bits(), (before * MP5K.recoil).to_bits());
        // Let go, it is still open a tick before the gun's close time and closed at it
        a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, false, 0, DT);
        let ticks = (MP5K.close * 0.5 / DT).ceil() as usize;
        for _ in 1..ticks - 1 {
            a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, false, 0, DT);
        }
        assert!(a.angle > before * 1.0001, "{} against {before}", a.angle);
        a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, false, 0, DT);
        assert_eq!(a.angle.to_bits(), before.to_bits());
    }

    #[test]
    fn modern_handling_narrows_the_walking_and_running_spread() {
        for (pace, k) in PACES.into_iter().zip([1.0, 0.5, 0.5, 0.45, 0.4]) {
            for crouched in [false, true] {
                let (original, modern) = (settled_with(&Handling::ORIGINAL, pace, crouched, false), settled_with(&Handling::MODERN, pace, crouched, false));
                assert!((modern.angle / original.angle - k).abs() < 1e-5, "{pace:?}: {} of the original", modern.angle / original.angle);
            }
        }
        // Walking 0.5 and running 0.4 of the original
        assert!((settled_with(&Handling::MODERN, Pace::Walk, false, false).angle / settled(Pace::Walk, false).angle - 0.5).abs() < 1e-5);
        assert!((settled_with(&Handling::MODERN, Pace::Run, false, false).angle / settled(Pace::Run, false).angle - 0.4).abs() < 1e-5);
    }

    /// The spread after `n` rounds fired `spacing` seconds apart, a tick with the trigger down for each (`held`: the trigger
    /// stays down between them), the shot taken in the tick as the sim takes it: the step, then the round
    fn after_rounds(h: &Handling, gun: &Gun, n: usize, spacing: f32, held: bool) -> (f32, Vec<f32>) {
        let mut a = Aim::default();
        for _ in 0..120 {
            a.step(gun, h, PLAYER_SKILL, Pace::Stopped, false, false, false, 0, DT);
        }
        let (mut next, mut t) = (0.0f32, 0.0f32);
        let mut opened = Vec::new();
        let mut rounds = 0;
        while rounds < n {
            let due = t >= next;
            a.step(gun, h, PLAYER_SKILL, Pace::Stopped, false, false, due || held, 0, DT);
            if due {
                let before = a.angle;
                a.fired();
                // A spread at its widest says nothing of what a round opens it by
                if a.angle < WIDEST {
                    opened.push(a.angle / before);
                }
                next = t + spacing;
                rounds += 1;
            }
            t += DT;
        }
        (a.angle, opened)
    }

    /// The M4's own numbers where the data is, else the MP5K's
    fn m4() -> (Gun, f32) {
        match crate::weapon::read(std::path::Path::new("data/kit/pw_m4.wpn")) {
            Ok(w) => (w.gun.unwrap_or(MP5K), w.cycle()),
            Err(_) => (MP5K, 0.075),
        }
    }

    // Ten taps on Single, 0.15 s apart, bloom no more than ten rounds on auto at the gun's own cycle, under modern handling
    #[test]
    fn under_modern_handling_taps_on_single_bloom_no_more_than_auto() {
        let (gun, cycle) = m4();
        let (auto, _) = after_rounds(&Handling::MODERN, &gun, 10, cycle, true);
        // One careful shot from a settled spread: spamming taps must not end narrower than it
        let (careful, _) = after_rounds(&Handling::MODERN, &gun, 1, 1.0, false);
        for spacing in [0.15, 0.1] {
            let (taps, _) = after_rounds(&Handling::MODERN, &gun, 10, spacing, false);
            assert!(taps <= auto, "taps {spacing} s apart {taps} against auto {auto}");
            assert!(taps >= careful, "taps {spacing} s apart {taps} against one careful shot {careful}");
        }
        // The gun that shows the next rule is the M4 (the MP5K's taps stay under its auto either way)
        if !std::path::Path::new("data/kit/pw_m4.wpn").exists() {
            eprintln!("SKIPPED: the reset growth, no M4 data");
            return;
        }
        // And the growth coming back as the spread closes is what keeps them so: let go, it came back at once, and taps 0.1 s
        // apart bloomed past auto
        let (reset, _) = after_rounds(&Handling::MODERN_RESET, &gun, 10, 0.1, false);
        assert!(reset > auto, "reset taps {reset} against auto {auto}");
    }

    // Taps further apart than the spread takes to close open it as before: the growth is the gun's full value again by then
    #[test]
    fn under_modern_handling_taps_spaced_past_the_close_time_open_it_as_before() {
        let (gun, _) = m4();
        let spacing = gun.close * Handling::MODERN.close * 0.5 + 0.2;
        let (kept, opens) = after_rounds(&Handling::MODERN, &gun, 6, spacing, false);
        let (reset, _) = after_rounds(&Handling::MODERN_RESET, &gun, 6, spacing, false);
        assert_eq!(kept.to_bits(), reset.to_bits());
        let full = 1.0 + (gun.recoil - 1.0) * Handling::MODERN.recoil;
        assert!(!opens.is_empty() && opens.iter().all(|o| (o - full).abs() < 1e-5), "{opens:?} against {full}");
    }

    // Original handling resets the growth as soon as the trigger is let go: each tap opens it by the gun's whole recoil
    #[test]
    fn under_original_handling_each_tap_opens_it_by_the_guns_full_recoil() {
        let (gun, _) = m4();
        assert!(!Handling::ORIGINAL.keep_growth && !Handling::MODERN_RESET.keep_growth && Handling::MODERN.keep_growth);
        let (_, opens) = after_rounds(&Handling::ORIGINAL, &gun, 10, 0.15, false);
        assert!(!opens.is_empty() && opens.iter().all(|o| (o - gun.recoil).abs() < 1e-5), "{opens:?} against {}", gun.recoil);
        // The rule off, modern handling is as it was
        assert_eq!(Handling::of_rule(true, false), &Handling::MODERN_RESET);
        assert_eq!(Handling::of_rule(true, true), &Handling::MODERN);
        assert_eq!(Handling::of_rule(false, true), &Handling::ORIGINAL);
    }

    #[test]
    fn modern_handling_opens_less_per_shot_and_closes_sooner() {
        let h = &Handling::MODERN;
        let mut a = settled_with(h, Pace::Stopped, false, false);
        let start = a.angle;
        a.step(&MP5K, h, PLAYER_SKILL, Pace::Stopped, false, false, true, 0, DT);
        a.fired();
        // Half as much over 1 as the gun's recoil: 1.255 for the MP5K's 1.51
        let open = 1.0 + (MP5K.recoil - 1.0) * 0.5;
        assert!((a.angle / start - open).abs() < 1e-5, "{}", a.angle / start);
        // Each next shot by less, as with the original
        let first = a.angle;
        a.step(&MP5K, h, PLAYER_SKILL, Pace::Stopped, false, false, true, 0, DT);
        a.fired();
        assert!(a.angle / first < open && a.angle / first > 1.0, "{}", a.angle / first);
        // Let go, it closes in 0.6 of the gun's time: closed then, where the original's is still open
        let mut original = a;
        let ticks = (MP5K.close * 0.5 * 0.6 / DT).ceil() as usize;
        for _ in 0..ticks {
            a.step(&MP5K, h, PLAYER_SKILL, Pace::Stopped, false, false, false, 0, DT);
            original.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, false, 0, DT);
        }
        assert!((a.angle - start).abs() < 1e-6, "{} against {start}", a.angle);
        assert!(original.angle > start * 1.01, "{} against {start}", original.angle);
    }

    #[test]
    fn modern_handling_widens_less_turning_and_wounded() {
        let h = &Handling::MODERN;
        // A wound makes it twice as wide, not three times
        let (whole, wounded) = (settled_with(h, Pace::Stopped, false, false), settled_with(h, Pace::Stopped, false, true));
        assert!((wounded.angle / whole.angle - 2.0).abs() < 1e-5, "{}", wounded.angle / whole.angle);
        // Turning widens it by 1 and half the square of how fast
        let mut a = whole;
        let step = (65536.0 / std::f32::consts::TAU * DT) as u16;
        a.step(&MP5K, h, PLAYER_SKILL, Pace::Stopped, false, false, false, step, DT);
        let turn = step as f32 * std::f32::consts::TAU / 65536.0 / DT;
        assert!((a.angle / whole.angle - (1.0 + 0.5 * turn * turn)).abs() < 1e-3, "{}", a.angle / whole.angle);
    }

    #[test]
    fn the_spread_closes_standing_still_and_is_widest_running() {
        let still = settled(Pace::Stopped, false);
        assert!((still.angle - 1.5 * 1.26 * 0.00083).abs() < 1e-5, "{}", still.angle);
        let crouched = settled(Pace::Stopped, true);
        assert!((crouched.angle - still.angle * 0.7).abs() < 1e-5);
        assert!(settled(Pace::Run, false).angle > 10.0 * still.angle);
        // Starting to move opens it at once, as wide as the new way of moving makes it
        let mut a = still;
        a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Run, false, false, false, 0, DT);
        assert_eq!(a.angle, WIDEST);
    }

    #[test]
    fn shots_open_the_spread_by_less_each_time_until_the_trigger_is_let_go() {
        let mut a = settled(Pace::Stopped, false);
        let start = a.angle;
        let mut widths = vec![a.angle];
        for _ in 0..4 {
            a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, true, 0, DT);
            a.fired();
            widths.push(a.angle);
        }
        let growths: Vec<f32> = widths.windows(2).map(|w| w[1] / w[0]).collect();
        assert!((growths[0] - MP5K.recoil).abs() < 1e-4 && growths.windows(2).all(|g| g[1] < g[0]), "{growths:?}");
        // Held, it stays open; let go, it closes again in the gun's time
        a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, true, 0, DT);
        assert_eq!(a.angle, *widths.last().unwrap());
        for _ in 0..30 {
            a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, false, 0, DT);
        }
        assert!((a.angle - start).abs() < 1e-5, "{} against {start}", a.angle);
    }

    #[test]
    fn turning_widens_the_spread_by_one_and_the_square_of_how_fast() {
        let still = settled(Pace::Stopped, false);
        // About a radian a second, which is twice as wide
        let mut a = still;
        let step = (65536.0 / std::f32::consts::TAU * DT) as u16;
        a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, false, step, DT);
        let turn = step as f32 * std::f32::consts::TAU / 65536.0 / DT;
        assert!((a.angle / still.angle - (1.0 + turn * turn)).abs() < 1e-3, "{} against {}", a.angle / still.angle, 1.0 + turn * turn);
        // Turning back counts the same, and stopping lets it close again
        a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, false, 0, DT);
        assert!(a.angle > 1.9 * still.angle);
        a.step(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false, false, 0, DT);
        assert!((a.angle - still.angle).abs() < 1e-6);
    }

    #[test]
    fn shots_go_out_mostly_toward_the_edge() {
        let a = Aim { angle: 1.0, ..Aim::default() };
        let mut sum = 0.0;
        let n = 20;
        for i in 0..n {
            for j in 0..n {
                sum += a.throw([(i as f32 + 0.5) / n as f32, (j as f32 + 0.5) / n as f32, 0.0]).0;
            }
        }
        assert!((sum / (n * n) as f32 - 0.75).abs() < 0.01);
    }
}
