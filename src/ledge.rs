//! The original's ledge climb: the use key, with no object or ladder wall to take the press, pulls a
//! body up onto a floor a little ahead of it that is higher than a step and lower than a head.
//!
//! The finder (`CollisionWorld::ledge_ahead`) looks for a floor two body radii ahead of the feet,
//! from 175 above them downward, and says how high it is over the feet (`h`). Five motions go with
//! five bands of `h`; the ends of the bands start nothing. This module holds the bands, the motions'
//! travel read from the game's files, and the climb's progress; the sim moves the body by it.


/// The least a floor may be over the feet to be climbed to (a step is walked)
pub const LEAST: f32 = 61.0;
/// A floor this high or higher over the feet is out of reach of a climb
pub const MOST: f32 = 175.0;

/// The ends between the five bands of height, the first and the last being `LEAST` and `MOST`
pub const ENDS: [f32; 6] = [LEAST, 75.0, 120.0, 155.0, 170.0, MOST];
/// The ends of the old measure (before recording version 58): the fourth band's end was 170.5
pub const OLD_ENDS: [f32; 6] = [LEAST, 75.0, 120.0, 155.0, 170.5, MOST];
/// How far below the feet a ledge's height is measured from
pub const DROP: f32 = 10.0;

/// The five motions a climb plays, by the height of the ledge
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    SuKnee,
    Tmcl9,
    ClamLow,
    Tmcl15,
    ClamHi,
}

impl Band {
    pub const ALL: [Band; 5] = [Band::SuKnee, Band::Tmcl9, Band::ClamLow, Band::Tmcl15, Band::ClamHi];

    /// The band a ledge `h` over the measuring point is in. Each band has its low end and not its
    /// high end (`ENDS`): 61 is the first band's, 75 the second's, 175 none's. With `measured` off
    /// (a recording before version 58) the ends are open at both ends and the fourth band's is 170.5.
    pub fn of(h: f32, measured: bool) -> Option<Band> {
        if !measured {
            return Band::ALL.into_iter().enumerate().find(|&(i, _)| h > OLD_ENDS[i] && h < OLD_ENDS[i + 1]).map(|(_, b)| b);
        }
        Band::ALL.into_iter().enumerate().find(|&(i, _)| h >= ENDS[i] && h < ENDS[i + 1]).map(|(_, b)| b)
    }

    /// The name of the motion (a `.dam` in `data/motion`)
    pub fn motion(self) -> &'static str {
        match self {
            Band::SuKnee => "su_knee",
            Band::Tmcl9 => "tmcl_9",
            Band::ClamLow => "clam_low",
            Band::Tmcl15 => "tmcl_15",
            Band::ClamHi => "clam_hi",
        }
    }

    fn index(self) -> usize {
        Band::ALL.iter().position(|&b| b == self).unwrap_or(0)
    }

    /// The count the lift's offset goes by (`LIFT_PER_N` times it is taken off the ledge's height)
    pub fn n(self) -> f32 {
        match self {
            Band::SuKnee => 18.0,
            Band::Tmcl9 | Band::ClamLow => 40.0,
            Band::Tmcl15 | Band::ClamHi => 59.0,
        }
    }

    /// The share of the lift's offset added each frame
    pub fn k(self) -> f32 {
        match self {
            Band::SuKnee => 1.0 / 40.0,
            Band::Tmcl9 | Band::ClamLow => 1.0 / 55.0,
            Band::Tmcl15 | Band::ClamHi => 1.0 / 85.0,
        }
    }
}

/// How many frames of a motion play each second of the game clock: the root channel's rate,
/// 1 / 0.03 (the original's, unless a gait slows it)
pub const RATE: f32 = 1.0 / 0.03;
/// The frames at the end of a motion that the climb does not run: the climb is over when the next
/// tick would reach the frame count less these (the original's constant of 5, which also starts
/// each motion with a blend of as many frames)
pub const END_FRAMES: f32 = 5.0;
/// What the lift's offset takes of the ledge's height for each of a band's `Band::n`
pub const LIFT_PER_N: f32 = 2.75;
/// The body's scale, in the lift's offset and the motions' travel: 1.0 for every body here. The
/// trace reads it from the body object's scale fields and tags that reading likely, not settled.
pub const BODY_SCALE: f32 = 1.0;

/// What a motion gives a climb: its length in frames, and the root's constant travel each frame
/// (the trailing numbers of the `.dam`, not its root keys), forward and up
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Travel {
    pub frames: f32,
    pub forward: f32,
    pub up: f32,
}

/// The five motions' travel, read from the game's files the first time it is asked for; none for
/// one that cannot be read (a game without its data cannot climb)
pub fn travel(band: Band) -> Option<Travel> {
    #[cfg(test)]
    if let Some(t) = TEST_TRAVEL.with(|t| t.get()) {
        return Some(t);
    }
    static READ: crate::gamedata::ByChanges<[Option<Travel>; 5]> = crate::gamedata::ByChanges::new();
    READ.get(|| Band::ALL.map(|b| {
        let m = crate::sim::characters::load_motion(b.motion())?;
        Some(Travel { frames: m.frames as f32, forward: m.velocity[2], up: m.velocity[1] })
    }))[band.index()]
}

#[cfg(test)]
thread_local! {
    /// A test's own travel for every band, so that a climb can be tried without the game's files
    pub static TEST_TRAVEL: std::cell::Cell<Option<Travel>> = const { std::cell::Cell::new(None) };
}

/// One tick of a climb: the flat step the root's forward travel makes, the rise of the feet, and
/// how far the body is still to rise (the walls are tried at that raised height)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub flat: [f32; 2],
    pub rise: f32,
    pub still_to_rise: f32,
}

/// A climb under way, as the original's: each tick the body goes forward by the root's travel and
/// up by the root's rise plus a lift of `(h - 2.75 N scale) k` a frame, for the motion's frames
/// less five. The feet do not end exactly on the floor (su_knee ends above it, the others
/// below): the normal mover steps up onto it or lets the body fall to the floor below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ledge {
    pub band: Band,
    pub travel: Travel,
    /// The flat direction the body faces, a unit step across the floor
    pub facing: [f32; 2],
    /// The lift's offset, `h - 2.75 N scale`
    pub lift: f32,
    /// How far into the motion the climb is, in frames
    pub done: f32,
}

impl Ledge {
    pub fn new(band: Band, travel: Travel, facing: [f32; 2], h: f32) -> Ledge {
        Ledge { band, travel, facing, lift: h - LIFT_PER_N * band.n() * BODY_SCALE, done: 0.0 }
    }

    /// The frames the climb runs for
    pub fn length(&self) -> f32 {
        (self.travel.frames - END_FRAMES).max(1.0)
    }

    /// Whether the climb has run its frames
    pub fn over(&self) -> bool {
        self.done >= self.length()
    }

    /// Move the climb on by `dt` seconds of the game clock (a last tick runs only the frames left)
    pub fn advance(&mut self, dt: f32) -> Step {
        let frames = (RATE * dt).min(self.length() - self.done).max(0.0);
        self.done += frames;
        let ahead = self.travel.forward * BODY_SCALE * frames;
        Step {
            flat: [self.facing[0] * ahead, self.facing[1] * ahead],
            rise: self.travel.up * BODY_SCALE * frames + self.lift * self.band.k() * frames,
            still_to_rise: (self.travel.frames - self.done).max(0.0) * self.travel.up * BODY_SCALE,
        }
    }

    /// The frame of the motion to show the body in
    pub fn frame(&self) -> f32 {
        self.done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_band_has_its_low_end_and_not_its_high_end() {
        for (h, band) in [(61.0, Some(Band::SuKnee)), (74.9, Some(Band::SuKnee)), (75.0, Some(Band::Tmcl9)), (119.9, Some(Band::Tmcl9)), (120.0, Some(Band::ClamLow)), (154.9, Some(Band::ClamLow)), (155.0, Some(Band::Tmcl15)), (169.9, Some(Band::Tmcl15)), (170.0, Some(Band::ClamHi)), (174.9, Some(Band::ClamHi)), (175.0, None), (60.9, None), (300.0, None)] {
            assert_eq!(Band::of(h, true), band, "h {h}");
        }
    }

    #[test]
    fn before_version_58_the_bands_were_open_at_both_ends_and_the_fourth_ended_at_170_5() {
        assert_eq!(Band::of(61.0, false), None);
        assert_eq!(Band::of(75.0, false), None);
        assert_eq!(Band::of(157.5, false), Some(Band::Tmcl15));
        assert_eq!(Band::of(170.4, false), Some(Band::Tmcl15));
        assert_eq!(Band::of(170.5, false), None);
        assert_eq!(Band::of(170.6, false), Some(Band::ClamHi));
        assert_eq!(Band::of(175.0, false), None);
    }

    /// The whole climb of a band's motion at `h`: the ticks it takes, the flat travel and the rise
    fn whole(band: Band, frames: f32, forward: f32, up: f32, h: f32) -> (usize, f32, f32) {
        let mut c = Ledge::new(band, Travel { frames, forward, up }, [0.0, 1.0], h);
        let (mut ticks, mut flat, mut rise) = (0, 0.0, 0.0);
        while !c.over() {
            let s = c.advance(1.0 / 60.0);
            flat += s.flat[1];
            rise += s.rise;
            ticks += 1;
            assert!(ticks < 2000);
        }
        (ticks, flat, rise)
    }

    #[test]
    fn a_climb_runs_the_motions_frames_less_five_at_33_frames_a_second() {
        // clam_low: 60 frames, so 55 run, in 1.65 s; k matches its length, so it ends 7.2 under
        // the top of a ledge 130 high (the root's 1.869 a frame and a lift of 130 - 110)
        let (ticks, flat, rise) = whole(Band::ClamLow, 60.0, 1.41, 1.869, 130.0);
        assert!((ticks as f32 / 60.0 - 1.65).abs() < 0.03, "{ticks} ticks");
        assert!((flat - 1.41 * 55.0).abs() < 0.01, "{flat}");
        assert!((rise - (130.0 - 7.2)).abs() < 0.2, "{rise}");
    }

    #[test]
    fn the_other_bands_miss_the_ledge_top_as_the_original_does() {
        // With the .dam's numbers: su_knee ends 10 to 26 above, tmcl_9 25 to 38 below, tmcl_15 21 to 26 below
        for (h, lo, hi) in [(62.0, 8.0, 12.0), (74.0, 24.0, 28.0)] {
            let over = whole(Band::SuKnee, 92.0, 1.19, 0.528, h).2 - h;
            assert!((lo..=hi).contains(&over), "su_knee at {h} ends {over} above");
        }
        for (h, lo, hi) in [(76.0, 36.0, 40.0), (119.0, 24.0, 28.0)] {
            let under = h - whole(Band::Tmcl9, 76.0, 1.07, 1.157, h).2;
            assert!((lo..=hi).contains(&under), "tmcl_9 at {h} ends {under} below");
        }
        for (h, lo, hi) in [(156.0, 25.0, 28.0), (170.0, 20.0, 23.0)] {
            let under = h - whole(Band::Tmcl15, 116.0, 0.99, 1.246, h).2;
            assert!((lo..=hi).contains(&under), "tmcl_15 at {h} ends {under} below");
        }
    }

    #[test]
    fn the_five_motions_are_in_the_game() {
        if !std::path::Path::new("data/motion").is_dir() {
            return;
        }
        for b in Band::ALL {
            let t = travel(b).unwrap_or_else(|| panic!("{} reads", b.motion()));
            assert!(t.frames > 30.0 && t.forward > 0.5 && t.up > 0.4, "{}: {t:?}", b.motion());
        }
    }
}
