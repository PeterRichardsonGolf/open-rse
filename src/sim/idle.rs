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
const SQUAT: &[Fidget] = &[fidget("tic_1", "tic_1r", 0.33), fidget("tic_2", "tic_2r", 0.66), fidget("tic_3", "tic_3r", 2.0)];
const KNEEL: &[Fidget] = &[fidget("hik_1", "hik_1r", 0.33), fidget("hik_2", "hik_2r", 0.66), fidget("hik_3", "hik_3r", 2.0)];
const SLOUCH: &[Fidget] = &[fidget("tis_1", "tis_1r", 2.0)];

// Between 120 and 400 counts, and then 120 more, or 95 to 300 and 95 more
const LONG_WAIT: (u32, u32) = (240, 520);
const SHORT_WAIT: (u32, u32) = (190, 395);

/// What a stance plays for a body of `class`: a hostage's own where it has them, else the
/// terrorists'
fn of_class(stance: Stance, class: MotionClass) -> Idle {
    (class == MotionClass::Hostage).then(|| hostage_of(stance)).flatten().unwrap_or_else(|| of(stance))
}

// A hostage's own: its rests are the rest loops of its posture, and a fidget ends back in that
// rest. A fidget with no motion here is one the original plays on one bone's channel only (the
// chest and what hangs from it), which is not played; the rest goes on.
const HOSTAGE_STAND: &[Fidget] = &[fidget("hiu_1", "hst_up_cyc", 0.5), fidget("hiu_2", "hst_up_cyc", 0.8), fidget("", "hst_up_cyc", 2.0)];
const HOSTAGE_KNEEL: &[Fidget] = &[fidget("hik_1", "hst_kneel_cyc", 0.33), fidget("hik_2", "hst_kneel_cyc", 0.66), fidget("hik_3", "hst_kneel_cyc", 2.0)];
const HOSTAGE_SQUAT: &[Fidget] = &[fidget("tic_1", "rmrc_base", 0.33), fidget("tic_2", "rmrc_base", 0.66), fidget("tic_3", "rmrc_base", 2.0)];

/// The rests and fidgets a hostage has by posture; none for a posture the notes give it no rest
/// for (it has the terrorists'). A hostage never cowers: a cowering start squats.
fn hostage_of(stance: Stance) -> Option<Idle> {
    Some(match stance {
        Stance::Stand => Idle { rest: "hst_up_cyc", fidgets: HOSTAGE_STAND, wait: LONG_WAIT },
        Stance::Kneel => Idle { rest: "hst_kneel_cyc", fidgets: HOSTAGE_KNEEL, wait: LONG_WAIT },
        Stance::Squat => Idle { rest: "rmrc_base", fidgets: HOSTAGE_SQUAT, wait: LONG_WAIT },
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
        std::iter::once(of(s)).chain(own).flat_map(|idle| {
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
        _ => None,
    }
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

/// What a character in `stance` plays `t` seconds after it started, and what it is still
/// blending from and how much (1 at the start of the blend). `frames` says how long each
/// motion is.
pub fn at(stance: Stance, class: MotionClass, seed: u64, t: f32, frames: impl Fn(&str) -> f32) -> (Playing<'static>, Option<(Playing<'static>, f32)>) {
    let idle = of_class(stance, class);
    let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = || (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
    let (mut rest, mut start) = (idle.rest, 0.0);
    // What played before this, as it was when it ended
    let mut before: Option<Playing> = None;
    let blend = |now: Playing<'static>, before: Option<Playing<'static>>| {
        let from = before.filter(|_| now.frame < BLEND).map(|b| (b, 1.0 - now.frame / BLEND));
        (now, from)
    };
    loop {
        let wait = (idle.wait.0 as f32 + next() * (idle.wait.1 - idle.wait.0) as f32) / 30.0;
        if t < start + wait || idle.fidgets.is_empty() {
            return blend(Playing { motion: rest, frame: (t - start) * 30.0, looping: true }, before);
        }
        start += wait;
        before = Some(Playing { motion: rest, frame: wait * 30.0, looping: true });
        let r = next();
        let f = idle.fidgets.iter().find(|f| r < f.below).unwrap_or(&idle.fidgets[0]);
        // One the original plays on one bone only: the rest goes on
        if f.motion.is_empty() {
            continue;
        }
        let length = frames(f.motion).max(1.0) / 30.0;
        if t < start + length {
            return blend(Playing { motion: f.motion, frame: (t - start) * 30.0, looping: false }, before);
        }
        start += length;
        before = Some(Playing { motion: f.motion, frame: length * 30.0, looping: false });
        rest = f.rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stance_rests_then_fidgets_then_rests_in_the_pose_the_fidget_ends_in() {
        let frames = |_: &str| 90.0;
        let (now, from) = at(Stance::Lean, MotionClass::Terrorist, 3, 1.0, frames);
        assert_eq!((now.motion, now.looping, from), ("til_1r", true, None));
        assert!((now.frame - 30.0).abs() < 1e-3);
        // Each kind of thing in turn, in time: rest, fidget, the fidget's rest, each blending in
        // from the one before
        let mut seen = Vec::new();
        for i in 0..2000 {
            let (now, from) = at(Stance::Lean, MotionClass::Terrorist, 3, i as f32 * 0.05, frames);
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
            let (now, _) = at(Stance::Stand, MotionClass::Terrorist, seed, SHORT_WAIT.1 as f32 / 30.0 + 0.5, frames);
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
            let (now, _) = at(stance, class, seed, LONG_WAIT.1 as f32 / 30.0 + 0.5, frames);
            *counts.entry(now.motion).or_insert(0) += 1;
        }
        counts
    }

    #[test]
    fn a_hostage_rests_and_fidgets_in_its_own_motions_by_posture() {
        let rest = |stance, class| at(stance, class, 5, 0.1, |_| 90.0).0.motion;
        for (stance, base) in [(Stance::Stand, "hst_up_cyc"), (Stance::Kneel, "hst_kneel_cyc"), (Stance::Squat, "rmrc_base"), (Stance::Sit, "tmt_crsnr")] {
            assert_eq!(rest(stance, MotionClass::Hostage), base, "{stance:?}");
        }
        // A terrorist standing rests as before, and a hostage in a posture the notes give no rest
        // for has the terrorists'
        assert_eq!(rest(Stance::Stand, MotionClass::Terrorist), "tib_1r");
        assert_eq!(rest(Stance::Slouch, MotionClass::Hostage), "tis_1r");
        // Standing: hiu_1 for a half, hiu_2 for three tenths; the rest is a motion of the chest up
        // only, which is not played, so the base goes on
        let share = |c: &std::collections::HashMap<&str, i32>, m: &str| *c.get(m).unwrap_or(&0) as f32 / 4000.0;
        let stand = fidgets_seen(Stance::Stand, MotionClass::Hostage);
        assert!((share(&stand, "hiu_1") - 0.5).abs() < 0.05 && (share(&stand, "hiu_2") - 0.3).abs() < 0.05, "{stand:?}");
        assert_eq!(share(&stand, "tib_3"), 0.0);
        assert!(share(&stand, "hst_up_cyc") > 0.1, "{stand:?}");
        // Kneeling and squatting, thirds; and a fidget ends back in the class's base
        let kneel = fidgets_seen(Stance::Kneel, MotionClass::Hostage);
        assert!((share(&kneel, "hik_1") - 0.33).abs() < 0.05 && (share(&kneel, "hik_3") - 0.34).abs() < 0.05, "{kneel:?}");
        let squat = fidgets_seen(Stance::Squat, MotionClass::Hostage);
        assert!((share(&squat, "tic_1") - 0.33).abs() < 0.05 && (share(&squat, "tic_3") - 0.34).abs() < 0.05, "{squat:?}");
        for (stance, base) in [(Stance::Kneel, "hst_kneel_cyc"), (Stance::Squat, "rmrc_base")] {
            let ends: Vec<_> = (0..400).map(|i| at(stance, MotionClass::Hostage, 11, i as f32 * 0.5, |_| 20.0).0).filter(|p| p.looping).map(|p| p.motion).collect();
            assert!(!ends.is_empty() && ends.iter().all(|m| *m == base), "{stance:?} {ends:?}");
        }
    }

    #[test]
    fn a_still_hostages_arms_follow_its_posture() {
        assert_eq!([Stance::Stand, Stance::Kneel, Stance::Squat, Stance::Slouch].map(hostage_arms), [Some("rmr_up"), Some("rmr_up"), Some("rmr_cr"), Some("rmr_s1")]);
        // No arms are named for the others, and none is hands up
        assert_eq!([Stance::Sit, Stance::Cower, Stance::Lean, Stance::SitInChair].map(hostage_arms), [None; 4]);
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
}
