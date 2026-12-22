//! What a flashbang does to the view of the one who sees it go off.
//!
//! First the whole view goes white for a tenth of a second, whoever the flash reaches. Then the
//! original keeps an afterimage: the picture `blind_spot_03` laid over the view at the place
//! on the screen where the blast was, fixed there while it fades. It is blue to begin with and
//! turns through yellow to nothing. Only a flash looked at with nothing in between leaves one
//! (the sim's rule, `Event::PlayerFlash`), and it lasts 30 s, unless it shrinks away first. A
//! flash not looked at leaves none. Whether the scene goes dark after the white, and how, and
//! the wash of a flash not looked at are still not known: the numbers marked "set" below are guesses, and both are ours, shown
//! only with the setting `flash_wash` (off by default).

type V3 = [f32; 3];

/// The afterimage's radius in map units: the size the blast is projected at (200.0,
/// divided by the distance to the blast)
pub const RADIUS: f32 = 200.0;
/// How long it lasts, in seconds. (The original also knows 5 s, for a flash of no level, which no
/// flashbang gives.)
pub const SECONDS: f32 = 30.0;
/// Its half sizes (as fractions of the view) shrink by this much each second
pub const SHRINK_PER_SECOND: f32 = 0.005;
/// Any flash that reaches the player, looked at or not, whites the whole view out for this long:
/// nothing of the world shows, only the reticle. The afterimage shows when it ends.
pub const WHITE_SECONDS: f32 = 0.1;
/// It appears this long after the flash: when the white is over
pub const DELAY_SECONDS: f32 = WHITE_SECONDS;

/// How much of the scene is left in the dark that follows a flash looked at (the original's
/// dimming is not known: this is set from a picture of the retail game,
/// where the scene is all but black): a guess
pub const DARK_LEFT: f32 = 0.06;
/// The wash of a flash that was not looked at, as its peak opacity and how long it takes to
/// clear, in seconds (the original's is not known: set from a description, a short
/// dim flash): guesses
pub const WASH_PEAK: f32 = 0.35;
pub const WASH_SECONDS: f32 = 0.8;

/// The afterimage on the screen. `at` and `half` are fractions of the view's width and height
/// (0 to 1, from the top left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Afterimage {
    pub at: [f32; 2],
    pub half: [f32; 2],
    /// Seconds left before it shows
    pub delay: f32,
    pub age: f32,
    pub seconds: f32,
}

impl Afterimage {
    /// The afterimage of a blast that lies `view` = (across, up, ahead) of the eye (see
    /// `hud_layout::view_vector`), through a view whose half height is `half_tan_y` of its distance
    /// and half width `half_tan_y * aspect`. None when the blast is behind the view or the
    /// picture would lie off the screen.
    pub fn project(view: V3, half_tan_y: f32, aspect: f32) -> Option<Afterimage> {
        let dist = dot(view, view).sqrt();
        let z = view[2];
        if dist < 1.0 || z <= 0.0 || half_tan_y <= 0.0 {
            return None;
        }
        let half_tan_x = half_tan_y * aspect;
        let at = [view[0] / z / (2.0 * half_tan_x) + 0.5, 0.5 - view[1] / z / (2.0 * half_tan_y)];
        let reach = RADIUS / dist;
        let half = [reach / (2.0 * half_tan_x), reach / (2.0 * half_tan_y)];
        let on = at[0] + half[0] > 0.0 && at[0] - half[0] < 1.0 && at[1] + half[1] > 0.0 && at[1] - half[1] < 1.0;
        on.then_some(Afterimage { at, half, delay: DELAY_SECONDS, age: 0.0, seconds: SECONDS })
    }

    pub fn showing(&self) -> bool {
        self.delay <= 0.0
    }

    /// Goes on `dt` seconds. False once it is gone: its time is up, or it has shrunk away.
    pub fn update(&mut self, dt: f32) -> bool {
        if self.delay > 0.0 {
            self.delay -= dt;
            return true;
        }
        self.age += dt;
        self.half = self.half.map(|h| h - SHRINK_PER_SECOND * dt);
        self.age < self.seconds && self.half[0] > 0.0 && self.half[1] > 0.0
    }

    /// Its color and opacity: from blue through yellow, to none (the original blends two
    /// rectangles of four numbers, (0, 0, 1, 1) and (1, 1, 0, 0), by the fraction of its time
    /// gone, and lays the result over the picture: the order of the four is read as red, green,
    /// blue and opacity: a reading of the code, not confirmed)
    pub fn color(&self) -> [f32; 4] {
        let t = (self.age / self.seconds).clamp(0.0, 1.0);
        [t, t, 1.0 - t, 1.0 - t]
    }
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How dark the scene is `age` seconds into a flash that lasts `seconds`, 0 (none) to 1 (as dark
/// as it gets): whole for the first part, then clearing smoothly
pub fn dark(seconds: f32, age: f32) -> f32 {
    if seconds <= 0.0 || age < 0.0 || age >= seconds {
        return 0.0;
    }
    let t = ((age / seconds - 0.4) / 0.6).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// The white wash of a flash not looked at, `age` seconds after it
pub fn wash(age: f32) -> f32 {
    if !(0.0..WASH_SECONDS).contains(&age) {
        return 0.0;
    }
    WASH_PEAK * (1.0 - age / WASH_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The view vector of a point 400 ahead, as the player sees it
    fn at(across: f32, up: f32, ahead: f32) -> Option<Afterimage> {
        Afterimage::project([across, up, ahead], 0.75, 4.0 / 3.0)
    }

    #[test]
    fn a_blast_dead_ahead_is_in_the_middle_and_one_up_and_right_is_up_and_right_of_it() {
        let a = at(0.0, 0.0, 400.0).unwrap();
        assert!((a.at[0] - 0.5).abs() < 1e-5 && (a.at[1] - 0.5).abs() < 1e-5);
        let b = at(100.0, 100.0, 400.0).unwrap();
        assert!(b.at[0] > 0.5 && b.at[1] < 0.5, "{b:?}");
    }

    #[test]
    fn it_is_as_big_as_the_radius_at_that_distance_and_smaller_further_off() {
        let near = at(0.0, 0.0, 400.0).unwrap();
        let far = at(0.0, 0.0, 800.0).unwrap();
        // 200 at 400 is half a unit across a view 2 * 0.75 * 4/3 = 2 units wide there: a quarter of it
        assert!((near.half[0] - 0.25).abs() < 1e-5, "{near:?}");
        assert!((far.half[0] * 2.0 - near.half[0]).abs() < 1e-5);
        // and half of 1.5 units of height across: a third of it
        assert!((near.half[1] - 1.0 / 3.0).abs() < 1e-5, "{near:?}");
    }

    #[test]
    fn a_blast_behind_the_view_or_far_off_to_the_side_leaves_none() {
        assert!(at(0.0, 0.0, -400.0).is_none());
        assert!(at(4000.0, 0.0, 400.0).is_none());
        // A little off the edge, but the picture is big enough to reach in
        assert!(at(450.0, 0.0, 400.0).is_some());
    }

    #[test]
    fn it_comes_after_a_tenth_of_a_second_then_lasts_30_seconds_unless_it_shrinks_away_first() {
        // Close: big enough to last its 30 s
        let mut a = at(0.0, 0.0, 100.0).unwrap();
        assert!(!a.showing());
        assert!(a.update(0.11) && a.showing());
        assert_eq!(a.seconds, SECONDS);
        assert!(a.update(29.8) && !a.update(0.3));
        // Ten metres off it is small, and shrinks away well before (a tenth of the view's width
        // either side of its middle, a half percent less a second: about 20 s)
        let mut far = at(0.0, 0.0, 1000.0).unwrap();
        far.update(0.11);
        let mut shown = 0.0;
        while far.update(0.1) {
            shown += 0.1;
        }
        assert!((19.0..21.0).contains(&shown), "{shown}");
    }

    #[test]
    fn it_shrinks_by_half_a_percent_of_the_view_a_second() {
        let mut a = at(0.0, 0.0, 400.0).unwrap();
        a.update(0.2);
        let before = a.half;
        for _ in 0..10 {
            a.update(0.1);
        }
        assert!((before[0] - a.half[0] - SHRINK_PER_SECOND).abs() < 1e-5);
        assert!((before[1] - a.half[1] - SHRINK_PER_SECOND).abs() < 1e-5);
    }

    #[test]
    fn it_starts_blue_and_goes_through_grey_to_yellow_and_to_nothing() {
        let mut a = at(0.0, 0.0, 400.0).unwrap();
        assert_eq!(a.color(), [0.0, 0.0, 1.0, 1.0]);
        a.age = a.seconds / 2.0;
        assert_eq!(a.color(), [0.5, 0.5, 0.5, 0.5]);
        a.age = a.seconds;
        assert_eq!(a.color(), [1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn the_dark_holds_then_clears_and_the_wash_is_short() {
        assert_eq!(dark(6.0, 0.0), 1.0);
        assert_eq!(dark(6.0, 2.3), 1.0);
        let (a, b) = (dark(6.0, 4.0), dark(6.0, 5.0));
        assert!(a > b && b > 0.0 && a < 1.0, "{a} {b}");
        assert_eq!(dark(6.0, 6.0), 0.0);
        assert_eq!(dark(0.0, 0.0), 0.0);
        assert!(wash(0.0) == WASH_PEAK && wash(0.4) < WASH_PEAK && wash(WASH_SECONDS) == 0.0);
    }
}
