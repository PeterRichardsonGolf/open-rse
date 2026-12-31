//! How a character waits in its stance until something happens, as the original's terrorists
//! do. Each stance rests in a short loop. Now and then the character
//! fidgets, picked by chance from the stance's own, and then rests in the pose the fidget ends
//! in (that fidget's `r` motion) until the next. The wait is counted while resting, in
//! world frames (one to each actor update); here they run at the 30 a second the
//! motions play at.
//!
//! What a character is doing is worked out afresh from when it started and its seed, so every
//! copy of the game poses it the same without being told.

use crate::equipment::MotionClass;
use crate::mission::Stance;

/// One of a stance's fidgets, the rest it ends in, and the chance of it and those before it
/// (the original's tables)
struct Fidget {
    motion: &'static str,
    rest: &'static str,
    below: f32,
}

struct Idle {
    /// What the stance rests in before its first fidget
    rest: &'static str,
    fidgets: &'static [Fidget],
    /// The fewest and most motion frames of rest between fidgets
    wait: (u32, u32),
}

const fn fidget(motion: &'static str, rest: &'static str, below: f32) -> Fidget {
    Fidget { motion, rest, below }
}

// tib_2 is in the table twice, and the original's tib_4 is "NotInYet"
const STAND: &[Fidget] = &[
    fidget("tib_3", "tib_3r", 0.15), fidget("tib_2", "tib_2r", 0.45), fidget("tib_4a", "tib_4ar", 0.6),
    fidget("tib_5", "tib_5r", 0.65), fidget("tib_6", "tib_6r", 0.7), fidget("tib_7", "tib_7r", 0.75),
    fidget("tib_8", "tib_8r", 0.8), fidget("tib_9", "tib_9r", 0.85), fidget("tib_10", "tib_10r", 2.0),
];
const LEAN: &[Fidget] = &[fidget("til_1", "til_1r", 0.3), fidget("til_2", "til_2r", 0.6), fidget("til_3", "til_3r", 2.0)];
// Standing in a room whose breath shows, and standing once roused
const COLD: &[Fidget] = &[
    fidget("tib_c1", "tib_c1r", 0.16), fidget("tib_c2", "tib_c2r", 0.32), fidget("tib_c3", "tib_c3r", 0.48),
    fidget("tib_c4", "tib_c4r", 0.64), fidget("tib_c5", "tib_c5r", 0.8), fidget("tib_c6", "tib_c6r", 2.0),
];
const ROUSED: &[Fidget] = &[fidget("tib_10", "tib_10r", 0.3), fidget("tib_9", "tib_9r", 0.6), fidget("tia_1", "tia_1r", 2.0)];
const SQUAT: &[Fidget] = &[fidget("tic_1", "tic_1r", 0.33), fidget("tic_2", "tic_2r", 0.66), fidget("tic_3", "tic_3r", 2.0)];
const KNEEL: &[Fidget] = &[fidget("hik_1", "hik_1r", 0.33), fidget("hik_2", "hik_2r", 0.66), fidget("hik_3", "hik_3r", 2.0)];
const SLOUCH: &[Fidget] = &[fidget("tis_1", "tis_1r", 2.0)];

// Between 120 and 400 counts, and then 120 more, or 95 to 300 and 95 more
const LONG_WAIT: (u32, u32) = (240, 520);
const SHORT_WAIT: (u32, u32) = (190, 395);

/// The motion and the rest it ends in of a standing or leaning terrorist's turn from the stance's
/// own table, `r` a number from 0 to 1
pub(crate) fn turn(stance: Stance, air: Air, r: f32) -> (&'static str, &'static str) {
    let fidgets = of_class(stance, MotionClass::Terrorist, air).fidgets;
    let f = fidgets.iter().find(|f| r < f.below).unwrap_or(&fidgets[0]);
    (f.motion, f.rest)
}

/// What a stance rests in before its first fidget, and the frames of rest before a turn of its table
pub(crate) fn start_of(stance: Stance) -> (&'static str, (u32, u32)) {
    let idle = of(stance);
    (idle.rest, idle.wait)
}

/// How far every living man's chest has swelled at `clock` seconds, his own start `phase` (see `breath_phase`): one breath
/// in 1.571 s, as in the original
pub fn breath(clock: f32, phase: f32) -> f32 {
    0.02 * (4.0 * (clock + phase)).cos()
}

/// Where in his breathing a man starts: his own 0 to 5 s, made from `seed` so that it moves none of the game's draws
pub fn breath_phase(seed: u64) -> f32 {
    let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    crate::util::next_rng(&mut rng);
    (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32 * 5.0
}

/// The scale of the chest bone at a breath `a` (see `breath`), as in the original
pub fn breath_scale(a: f32) -> [f32; 3] {
    [1.0 + a, 1.0 + 0.8 * a, 1.0 + a]
}

/// Whether a breath was at its fullest in the `dt` seconds up to `clock`
pub fn breath_peak(clock: f32, dt: f32, phase: f32) -> bool {
    let breaths = |t: f32| ((t + phase) * 4.0 / std::f32::consts::TAU).floor();
    breaths(clock) != breaths(clock - dt)
}

/// The air a standing terrorist waits in, which picks what he fidgets with: an ordinary room's, a
/// room whose breath shows, or neither once something has roused him
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Air {
    #[default]
    Plain,
    Cold,
    Roused,
}

/// The line that comes with a fidget: its name before the number
pub fn line_of(motion: &str) -> Option<&'static str> {
    match motion {
        "tib_1" | "tib_3" => Some("ywn"),
        "tib_c1" => Some("cgh"),
        _ => None,
    }
}

/// What a stance plays for a body of `class`: a hostage's own where it has them, else the
/// terrorists'
fn of_class(stance: Stance, class: MotionClass, air: Air) -> Idle {
    if let Some(own) = (class == MotionClass::Hostage).then(|| hostage_of(stance)).flatten() {
        return own;
    }
    let idle = of(stance);
    match air {
        Air::Cold if class == MotionClass::Terrorist && stance == Stance::Stand => Idle { fidgets: COLD, ..idle },
        Air::Roused if class == MotionClass::Terrorist && stance == Stance::Stand => Idle { fidgets: ROUSED, ..idle },
        _ => idle,
    }
}

/// A standing hostage's yawn, played on the chest alone over its rest
pub const CHEST_FIDGET: &str = "tib_3";

// A hostage's own: its rests are the rest loops of its posture, and a fidget ends back in that
// rest.
const HOSTAGE_STAND: &[Fidget] = &[fidget("hiu_1", "hst_up_cyc", 0.5), fidget("hiu_2", "hst_up_cyc", 0.8), fidget(CHEST_FIDGET, "hst_up_cyc", 2.0)];
// Without `Sim::stock_ai_rest` the yawn is not played: the rest goes on
const HOSTAGE_STAND_BEFORE: &[Fidget] = &[fidget("hiu_1", "hst_up_cyc", 0.5), fidget("hiu_2", "hst_up_cyc", 0.8), fidget("", "hst_up_cyc", 2.0)];
const HOSTAGE_KNEEL: &[Fidget] = &[fidget("hik_1", "hst_kneel_cyc", 0.33), fidget("hik_2", "hst_kneel_cyc", 0.66), fidget("hik_3", "hst_kneel_cyc", 2.0)];
const HOSTAGE_SQUAT: &[Fidget] = &[fidget("tic_1", "rmrc_base", 0.33), fidget("tic_2", "rmrc_base", 0.66), fidget("tic_3", "rmrc_base", 2.0)];

/// The rests and fidgets a hostage has by posture; none for a posture the notes give it no rest
/// for (it has the terrorists'). A hostage never cowers: a cowering start squats.
fn hostage_of(stance: Stance) -> Option<Idle> {
    Some(match stance {
        Stance::Stand => Idle { rest: "hst_up_cyc", fidgets: HOSTAGE_STAND, wait: LONG_WAIT },
        Stance::Kneel => Idle { rest: "hst_kneel_cyc", fidgets: HOSTAGE_KNEEL, wait: LONG_WAIT },
        Stance::Squat => Idle { rest: "rmrc_base", fidgets: HOSTAGE_SQUAT, wait: LONG_WAIT },
        Stance::SitInChair => Idle { rest: "rmr_st", fidgets: &[], wait: LONG_WAIT },
        _ => return None,
    })
}

fn of(stance: Stance) -> Idle {
    match stance {
        Stance::Stand => Idle { rest: "tib_1r", fidgets: STAND, wait: SHORT_WAIT },
        Stance::Lean => Idle { rest: "til_1r", fidgets: LEAN, wait: SHORT_WAIT },
        Stance::Squat => Idle { rest: "tic_1r", fidgets: SQUAT, wait: LONG_WAIT },
        Stance::Kneel => Idle { rest: "hik_1r", fidgets: KNEEL, wait: LONG_WAIT },
        Stance::Slouch => Idle { rest: "tis_1r", fidgets: SLOUCH, wait: LONG_WAIT },
        // Hostages' stances, which only rest for now
        Stance::Cower => Idle { rest: "hrc_r", fidgets: &[], wait: LONG_WAIT },
        Stance::Sit => Idle { rest: "tmt_crsnr", fidgets: &[], wait: LONG_WAIT },
        Stance::SitInChair => Idle { rest: "tis_1r", fidgets: &[], wait: LONG_WAIT },
    }
}

/// Every motion a stance plays, to load
pub fn motions() -> Vec<&'static str> {
    Stance::ALL.into_iter().flat_map(|s| {
        let own = hostage_of(s).into_iter();
        let standing = (s == Stance::Stand).then_some([COLD, ROUSED]).into_iter().flatten().map(move |fidgets| Idle { fidgets, ..of(s) });
        std::iter::once(of(s)).chain(own).chain(standing).flat_map(|idle| {
            std::iter::once(idle.rest).chain(idle.fidgets.iter().flat_map(|f| [f.motion, f.rest]))
        })
    }).filter(|m| !m.is_empty()).collect()
}

/// The arms a still hostage holds over its rest, as the carry pick gives them
pub fn hostage_arms(stance: Stance) -> Option<&'static str> {
    match stance {
        Stance::Stand | Stance::Kneel => Some("rmr_up"),
        Stance::Squat => Some("rmr_cr"),
        Stance::Slouch => Some("rmr_s1"),
        Stance::SitInChair => Some("rmr_st"),
        _ => None,
    }
}

/// The arms a hostage held captive holds up in `stance`, over its rest and its fidgets alike; none in a posture picked
/// before it
pub fn hands_up_arms(stance: Stance) -> Option<&'static str> {
    matches!(stance, Stance::Stand | Stance::Kneel | Stance::Sit | Stance::Squat).then_some("hmr_up")
}

/// How many frames a fidget blends in over from the rest before it, and a rest from the fidget
/// (the original's blends are 5, 8 or 10 frames)
const BLEND: f32 = 8.0;

/// A motion as it plays: its frame, and whether it loops (a rest) or plays once (a fidget)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playing<'a> {
    pub motion: &'a str,
    pub frame: f32,
    pub looping: bool,
}

/// What a character in `stance` waits through from its start: each rest and fidget in turn, as
/// the second it begins, how long it lasts and what plays. A fidget with no motion is left out,
/// its rest going on.
fn turns<'a>(idle: Idle, seed: u64, frames: impl Fn(&str) -> f32 + 'a) -> impl Iterator<Item = (f32, f32, Playing<'static>)> + 'a {
    let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = move || (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
    let (mut rest, mut start, mut fidgeting) = (idle.rest, 0.0, None::<&Fidget>);
    std::iter::from_fn(move || {
        if let Some(f) = fidgeting.take() {
            let length = frames(f.motion).max(1.0) / 30.0;
            let turn = (start, length, Playing { motion: f.motion, frame: length * 30.0, looping: false });
            start += length;
            rest = f.rest;
            return Some(turn);
        }
        if idle.fidgets.is_empty() {
            let turn = (start, f32::INFINITY, Playing { motion: rest, frame: 0.0, looping: true });
            start = f32::INFINITY;
            return Some(turn);
        }
        let (began, mut wait) = (start, 0.0);
        // One the original plays on one bone only: the rest goes on
        let f = loop {
            let more = (idle.wait.0 as f32 + next() * (idle.wait.1 - idle.wait.0) as f32) / 30.0;
            (start, wait) = (start + more, wait + more);
            let r = next();
            let f = idle.fidgets.iter().find(|f| r < f.below).unwrap_or(&idle.fidgets[0]);
            if !f.motion.is_empty() {
                break f;
            }
        };
        fidgeting = Some(f);
        Some((began, wait, Playing { motion: rest, frame: wait * 30.0, looping: true }))
    })
}

/// What a character in `stance` plays `t` seconds after it started, and what it is still
/// blending from and how much (1 at the start of the blend). `frames` says how long each
/// motion is.
pub fn at(stance: Stance, class: MotionClass, air: Air, seed: u64, t: f32, frames: impl Fn(&str) -> f32) -> (Playing<'static>, Option<(Playing<'static>, f32)>) {
    plays(of_class(stance, class, air), seed, t, frames)
}

/// What `idle` plays `t` seconds after it started (see `at`)
fn plays(idle: Idle, seed: u64, t: f32, frames: impl Fn(&str) -> f32) -> (Playing<'static>, Option<(Playing<'static>, f32)>) {
    // What played before this, as it was when it ended
    let mut before = None;
    for (start, length, whole) in turns(idle, seed, frames) {
        if t < start + length {
            let now = Playing { frame: (t - start) * 30.0, ..whole };
            let from = before.filter(|_| now.frame < BLEND).map(|b| (b, 1.0 - now.frame / BLEND));
            return (now, from);
        }
        before = Some(whole);
    }
    unreachable!("the turns have no end")
}

/// `at` for a hostage as it waited before the chair's rest and the chest's yawn (`Sim::stock_ai_rest` off)
pub fn at_before(stance: Stance, class: MotionClass, air: Air, seed: u64, t: f32, frames: impl Fn(&str) -> f32) -> (Playing<'static>, Option<(Playing<'static>, f32)>) {
    let idle = match (class, stance) {
        (MotionClass::Hostage, Stance::SitInChair) => of(stance),
        (MotionClass::Hostage, Stance::Stand) => Idle { fidgets: HOSTAGE_STAND_BEFORE, ..of_class(stance, class, air) },
        _ => of_class(stance, class, air),
    };
    plays(idle, seed, t, frames)
}

/// The fidget of `stance` that started after `from` and no later than `to`, both counted as `at`'s `t`
pub fn started(stance: Stance, class: MotionClass, air: Air, seed: u64, from: f32, to: f32, frames: impl Fn(&str) -> f32) -> Option<&'static str> {
    turns(of_class(stance, class, air), seed, frames)
        .take_while(|&(start, ..)| start <= to)
        .find(|&(start, _, playing)| start > from && !playing.looping)
        .map(|(_, _, playing)| playing.motion)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stance_rests_then_fidgets_then_rests_in_the_pose_the_fidget_ends_in() {
        let frames = |_: &str| 90.0;
        let (now, from) = at(Stance::Lean, MotionClass::Terrorist, Air::Plain, 3, 1.0, frames);
        assert_eq!((now.motion, now.looping, from), ("til_1r", true, None));
        assert!((now.frame - 30.0).abs() < 1e-3);
        // Each kind of thing in turn, in time: rest, fidget, the fidget's rest, each blending in
        // from the one before
        let mut seen = Vec::new();
        for i in 0..2000 {
            let (now, from) = at(Stance::Lean, MotionClass::Terrorist, Air::Plain, 3, i as f32 * 0.05, frames);
            if seen.last() != Some(&(now.motion, now.looping)) {
                if let Some(&(motion, _)) = seen.last() {
                    let (before, weight) = from.unwrap();
                    assert_eq!(before.motion, motion);
                    assert!(weight > 0.5, "{weight}");
                }
                seen.push((now.motion, now.looping));
            }
        }
        assert!(seen.len() >= 5, "{seen:?}");
        for w in seen.windows(2) {
            match (w[0], w[1]) {
                ((_, true), (fidget, false)) => assert!(LEAN.iter().any(|f| f.motion == fidget)),
                ((fidget, false), (rest, true)) => assert_eq!(LEAN.iter().find(|f| f.motion == fidget).unwrap().rest, rest),
                other => panic!("{other:?} in {seen:?}"),
            }
        }
    }

    #[test]
    fn standing_fidgets_come_as_often_as_the_original_picks_them() {
        // tib_2 is a fidget in three and tib_5 in twenty. Long fidgets, so that every
        // character is in its first just past the longest wait.
        let frames = |_: &str| 1.0e6;
        let mut counts = std::collections::HashMap::new();
        for seed in 0..4000 {
            let (now, _) = at(Stance::Stand, MotionClass::Terrorist, Air::Plain, seed, SHORT_WAIT.1 as f32 / 30.0 + 0.5, frames);
            if !now.looping {
                *counts.entry(now.motion).or_insert(0) += 1;
            }
        }
        let n: i32 = counts.values().sum();
        let share = |m| *counts.get(m).unwrap_or(&0) as f32 / n as f32;
        assert!((share("tib_2") - 0.3).abs() < 0.04 && (share("tib_5") - 0.05).abs() < 0.02, "{counts:?}");
        assert_eq!(share("tib_1"), 0.0);
    }

    /// What a stance plays across many characters seen just past the longest wait
    fn fidgets_seen(stance: Stance, class: MotionClass) -> std::collections::HashMap<&'static str, i32> {
        let frames = |_: &str| 1.0e6;
        let mut counts = std::collections::HashMap::new();
        for seed in 0..4000 {
            let (now, _) = at(stance, class, Air::Plain, seed, LONG_WAIT.1 as f32 / 30.0 + 0.5, frames);
            *counts.entry(now.motion).or_insert(0) += 1;
        }
        counts
    }

    #[test]
    fn a_hostage_rests_and_fidgets_in_its_own_motions_by_posture() {
        let rest = |stance, class| at(stance, class, Air::Plain, 5, 0.1, |_| 90.0).0.motion;
        for (stance, base) in [(Stance::Stand, "hst_up_cyc"), (Stance::Kneel, "hst_kneel_cyc"), (Stance::Squat, "rmrc_base"), (Stance::Sit, "tmt_crsnr")] {
            assert_eq!(rest(stance, MotionClass::Hostage), base, "{stance:?}");
        }
        // A terrorist standing rests as before, and a hostage in a posture the notes give no rest
        // for has the terrorists'
        assert_eq!(rest(Stance::Stand, MotionClass::Terrorist), "tib_1r");
        assert_eq!(rest(Stance::Slouch, MotionClass::Hostage), "tis_1r");
        // Standing: hiu_1 for a half, hiu_2 for three tenths, the chest's tib_3 for the rest
        let share = |c: &std::collections::HashMap<&str, i32>, m: &str| *c.get(m).unwrap_or(&0) as f32 / 4000.0;
        let stand = fidgets_seen(Stance::Stand, MotionClass::Hostage);
        assert!((share(&stand, "hiu_1") - 0.5).abs() < 0.05 && (share(&stand, "hiu_2") - 0.3).abs() < 0.05, "{stand:?}");
        assert!((share(&stand, "tib_3") - 0.2).abs() < 0.05, "{stand:?}");
        // Kneeling and squatting, thirds; and a fidget ends back in the class's base
        let kneel = fidgets_seen(Stance::Kneel, MotionClass::Hostage);
        assert!((share(&kneel, "hik_1") - 0.33).abs() < 0.05 && (share(&kneel, "hik_3") - 0.34).abs() < 0.05, "{kneel:?}");
        let squat = fidgets_seen(Stance::Squat, MotionClass::Hostage);
        assert!((share(&squat, "tic_1") - 0.33).abs() < 0.05 && (share(&squat, "tic_3") - 0.34).abs() < 0.05, "{squat:?}");
        for (stance, base) in [(Stance::Kneel, "hst_kneel_cyc"), (Stance::Squat, "rmrc_base")] {
            let ends: Vec<_> = (0..400).map(|i| at(stance, MotionClass::Hostage, Air::Plain, 11, i as f32 * 0.5, |_| 20.0).0).filter(|p| p.looping).map(|p| p.motion).collect();
            assert!(!ends.is_empty() && ends.iter().all(|m| *m == base), "{stance:?} {ends:?}");
        }
    }

    #[test]
    fn a_still_hostages_arms_follow_its_posture() {
        assert_eq!([Stance::Stand, Stance::Kneel, Stance::Squat, Stance::Slouch].map(hostage_arms), [Some("rmr_up"), Some("rmr_up"), Some("rmr_cr"), Some("rmr_s1")]);
        // A seated one's arms are its chair's; no arms are named for the others
        assert_eq!(hostage_arms(Stance::SitInChair), Some("rmr_st"));
        assert_eq!(at(Stance::SitInChair, MotionClass::Hostage, Air::Plain, 3, 1.0, |_| 90.0).0.motion, "rmr_st");
        assert_eq!([Stance::Sit, Stance::Cower, Stance::Lean].map(hostage_arms), [None; 3]);
        // Held captive its hands go up, but not in a posture picked before them
        assert_eq!([Stance::Stand, Stance::Kneel, Stance::Sit, Stance::Squat].map(hands_up_arms), [Some("hmr_up"); 4]);
        assert_eq!([Stance::Cower, Stance::Lean, Stance::SitInChair, Stance::Slouch].map(hands_up_arms), [None; 4]);
    }

    /// The share of each fidget across many men seen just past the longest wait, standing in `air`
    fn shares(class: MotionClass, air: Air) -> std::collections::HashMap<&'static str, f32> {
        let frames = |_: &str| 1.0e6;
        let mut counts = std::collections::HashMap::new();
        for seed in 0..4000 {
            let (now, _) = at(Stance::Stand, class, air, seed, SHORT_WAIT.1 as f32 / 30.0 + 0.5, frames);
            if !now.looping {
                *counts.entry(now.motion).or_insert(0.0) += 1.0;
            }
        }
        let n: f32 = counts.values().sum();
        counts.into_iter().map(|(m, c)| (m, c / n)).collect()
    }

    #[test]
    fn a_man_in_a_cold_room_fidgets_with_the_cold_motions() {
        let got = shares(MotionClass::Terrorist, Air::Cold);
        assert_eq!(got.len(), 6, "{got:?}");
        for m in ["tib_c1", "tib_c2", "tib_c3", "tib_c4", "tib_c5"] {
            assert!((got[m] - 0.16).abs() < 0.03, "{m} {got:?}");
        }
        assert!((got["tib_c6"] - 0.2).abs() < 0.03, "{got:?}");
    }

    #[test]
    fn a_roused_man_takes_one_of_three() {
        let got = shares(MotionClass::Terrorist, Air::Roused);
        assert_eq!(got.len(), 3, "{got:?}");
        assert!((got["tib_10"] - 0.3).abs() < 0.03 && (got["tib_9"] - 0.3).abs() < 0.03 && (got["tia_1"] - 0.4).abs() < 0.03, "{got:?}");
    }

    #[test]
    fn the_air_is_nothing_to_a_hostage() {
        for air in [Air::Cold, Air::Roused] {
            assert!(shares(MotionClass::Hostage, air).keys().all(|m| m.starts_with("hiu_") || *m == CHEST_FIDGET || *m == "hst_up_cyc"), "{air:?}");
        }
    }

    #[test]
    fn each_fidget_is_told_of_once_as_it_starts() {
        let (frames, class, step) = (|_: &str| 60.0, MotionClass::Terrorist, 1.0 / 60.0);
        for air in [Air::Plain, Air::Cold] {
            let (mut told, mut played, mut was_resting) = (Vec::new(), Vec::new(), true);
            for i in 1..12000 {
                let t = i as f32 * step;
                told.extend(started(Stance::Stand, class, air, 9, t - step, t, frames));
                let (now, _) = at(Stance::Stand, class, air, 9, t, frames);
                if !now.looping && was_resting {
                    played.push(now.motion);
                }
                was_resting = now.looping;
            }
            assert!(played.len() > 5, "{played:?}");
            assert_eq!(told, played, "{air:?}");
        }
    }

    #[test]
    fn the_yawn_and_the_cough_come_with_their_motions() {
        assert_eq!(["tib_1", "tib_3", "tib_c1"].map(line_of), [Some("ywn"), Some("ywn"), Some("cgh")]);
        assert_eq!(["tib_2", "tib_c2", "tia_1", "tib_1r"].map(line_of), [None; 4]);
    }

    #[test]
    fn every_stance_motion_is_in_the_game() {
        if !std::path::Path::new("data/motion").exists() {
            return;
        }
        for m in motions() {
            assert!(crate::util::find_file(std::path::Path::new("data/motion"), m, "dam").is_some(), "no motion {m}");
        }
    }

    #[test]
    fn every_living_man_breathes_once_in_1_571_seconds_each_from_his_own_start() {
        let at = |t| breath(t, 0.0);
        assert!((at(0.0) - 0.02).abs() < 1e-6 && (at(0.7854) + 0.02).abs() < 1e-5 && (at(1.5708) - 0.02).abs() < 1e-5);
        assert!((breath(0.3, 1.0) - at(1.3)).abs() < 1e-6);
        // Each man's own start, within 5 s
        let own: Vec<f32> = (0..50).map(breath_phase).collect();
        assert!(own.iter().all(|p| (0.0..5.0).contains(p)) && own.iter().any(|&p| p < 1.0) && own.iter().any(|&p| p > 4.0), "{own:?}");
        assert_eq!(breath_scale(0.02), [1.02, 1.016, 1.02]);
    }

    #[test]
    fn each_breaths_peak_comes_once_whatever_the_frame_time() {
        for dt in [1.0 / 30.0, 1.0 / 144.0] {
            let peaks = (1..=(10.0 / dt) as u32).filter(|&i| breath_peak(i as f32 * dt, dt, 0.4)).count();
            assert!((6..=7).contains(&peaks), "{peaks}");
        }
    }

    // Without `Sim::stock_ai_rest` a hostage waits as before: a chair rests in the slouch and a standing one never yawns
    #[test]
    fn a_hostage_waits_as_before_without_the_rule() {
        assert_eq!(at_before(Stance::SitInChair, MotionClass::Hostage, Air::Plain, 3, 1.0, |_| 90.0).0.motion, "tis_1r");
        let seen: std::collections::HashSet<&str> = (0..2000).flat_map(|seed| [200.0, 400.0, 600.0].map(|t| at_before(Stance::Stand, MotionClass::Hostage, Air::Plain, seed, t, |_| 90.0).0.motion)).collect();
        assert!(seen.contains("hiu_1") && !seen.contains(CHEST_FIDGET), "{seen:?}");
    }


    // A hostage made in mid round waits as the mission's own do
    #[test]
    fn a_hostage_made_in_mid_round_takes_the_new_pose() {
        for rule in [true, false] {
            let mut sim = crate::sim::tests::demo();
            sim.stock_ai_rest = rule;
            sim.add_npc(crate::sim::characters::Npc { class: MotionClass::Hostage, ..Default::default() });
            assert_eq!(sim.npcs.last().unwrap().stock_pose, rule);
        }
    }
}
