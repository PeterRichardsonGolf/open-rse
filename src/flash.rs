//! What a flashbang does to the view and the ears of the man it reaches.
//!
//! First the whole view goes white for a tenth of a second. Then the scene comes back from black,
//! evenly, over 5 s; with night vision on, the green comes up from nothing instead. The ears ring
//! for 15 to 30 s (30 to 60 s after the stronger level), from the file's full volume down to
//! nothing in a straight line. An afterimage, the picture `blind_spot_03`, lies over the view at
//! the place on the screen where the blast was, and fades from blue through yellow to nothing.
//! Only a flash looked at with nothing in between leaves one, and it shows when a white ends: one
//! left by a flash that gave no white waits for the next that does.
//!
//! Each man has his own state (`Sight`), so the view shows whoever it is on. The short pale wash of
//! a flash not looked at is an addition, shown only with the setting `flash_wash` (off by default).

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
/// How long the scene (or night vision's green) then takes to come back, in a straight line
pub const RETURN_SECONDS: f32 = 5.0;
/// How long the ears ring, at least and at most, after the weaker and the stronger level
pub const RINGING_WEAK: [f32; 2] = [15.0, 30.0];
pub const RINGING_STRONG: [f32; 2] = [30.0, 60.0];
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
        on.then_some(Afterimage { at, half, age: 0.0, seconds: SECONDS })
    }

    /// Goes on `dt` seconds. False once it is gone: its time is up, or it has shrunk away.
    pub fn update(&mut self, dt: f32) -> bool {
        self.age += dt;
        self.half = self.half.map(|h| h - SHRINK_PER_SECOND * dt);
        self.age < self.seconds && self.half[0] > 0.0 && self.half[1] > 0.0
    }

    /// Its color and opacity: from blue through yellow, to none (the original blends two
    /// rectangles of four numbers, (0, 0, 1, 1) and (1, 1, 0, 0), by the fraction of its time
    /// gone, and lays the result over the picture: the four are red, green, blue and opacity)
    pub fn color(&self) -> [f32; 4] {
        let t = (self.age / self.seconds).clamp(0.0, 1.0);
        [t, t, 1.0 - t, 1.0 - t]
    }
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How long the ears ring after a flash of the stronger or the weaker level, `roll` (0 to 1) of
/// the way from the least to the most
pub fn ringing_seconds(strong: bool, roll: f32) -> f32 {
    let [least, most] = if strong { RINGING_STRONG } else { RINGING_WEAK };
    least + (most - least) * roll
}

/// Something that goes on for `seconds`, `age` of them gone
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    pub age: f32,
    pub seconds: f32,
}

impl Ramp {
    pub fn new(seconds: f32) -> Ramp {
        Ramp { age: 0.0, seconds }
    }

    /// How far it has got, 0 to 1
    pub fn done(&self) -> f32 {
        (self.age / self.seconds).clamp(0.0, 1.0)
    }
}

/// How the 3D view is shaded by what the man it is on is going through
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    /// How bright the level and the models are drawn, 0 to 1
    pub dark: f32,
    /// The colour a wound multiplies everything by
    pub red: Option<[f32; 3]>,
}

/// The first that holds: a fallen man's dark (`fallen`, his brightness), a wound's red (`hurt`), night vision (`night`),
/// the picture coming back from black (`light` of the way)
pub fn shade(fallen: Option<f32>, hurt: Option<[f32; 3]>, night: bool, light: Option<f32>) -> Shade {
    match (fallen, hurt) {
        (Some(dark), _) => Shade { dark, red: None },
        (None, Some(red)) => Shade { dark: 1.0, red: Some(red) },
        (None, None) => Shade { dark: light.filter(|_| !night).unwrap_or(1.0), red: None },
    }
}

/// What one man's eyes and ears are going through
#[derive(Clone, Debug, Default)]
pub struct Sight {
    white_left: f32,
    night_on: bool,
    green: f32,
    /// How long the green's present fade-in takes, when it is not night vision's own
    green_seconds: Option<f32>,
    back: Option<Ramp>,
    ringing: Option<Ramp>,
    /// Where a flash looked at went off, yet to be placed on the screen
    pub blast: Option<V3>,
    /// The afterimage waiting for a white to end, then the one on the screen
    pub pending: Option<Afterimage>,
    pub afterimage: Option<Afterimage>,
    wash_age: Option<f32>,
}

impl Sight {
    /// A flash of a level reaches him: white, and `ringing` seconds of ringing
    pub fn hit(&mut self, ringing: f32) {
        self.white_left = WHITE_SECONDS;
        self.ringing = Some(Ramp::new(ringing));
    }

    /// A flash he did not look at goes off in sight
    pub fn washed(&mut self) {
        self.wash_age = Some(0.0);
    }

    /// Whether his night vision is on
    pub fn set_night(&mut self, on: bool) {
        if on != self.night_on {
            self.night_on = on;
            self.green_seconds = None;
            // On, the green comes up from nothing; off, it ends at once and the picture comes up
            self.green = 0.0;
            self.back = (!on).then(|| Ramp::new(crate::gadget::NIGHT_FADE_SECONDS));
        }
    }

    pub fn white(&self) -> bool {
        self.white_left > 0.0
    }

    /// Whether night vision is on
    pub fn night(&self) -> bool {
        self.night_on
    }

    /// How far night vision's green has come, 0 to 1
    pub fn green(&self) -> f32 {
        self.green
    }

    /// How much of the normal picture's light shows, while it comes back from black
    pub fn light(&self) -> Option<f32> {
        self.back.map(|r| r.done())
    }

    /// Whether his ringing has started since the last step
    pub fn just_rung(&self) -> bool {
        self.ringing.is_some_and(|r| r.age == 0.0)
    }

    /// How loud the ringing is, 0 to 1
    pub fn ringing(&self) -> f32 {
        self.ringing.map_or(0.0, |r| 1.0 - r.done())
    }

    pub fn wash(&self) -> f32 {
        self.wash_age.map_or(0.0, wash)
    }

    /// Goes on `dt` seconds
    pub fn update(&mut self, dt: f32) {
        // What the white starts begins at its end, not in the step that ends it
        let was_white = self.white();
        if let Some(a) = self.afterimage.as_mut() {
            if !a.update(dt) {
                self.afterimage = None;
            }
        }
        advance(&mut self.ringing, dt);
        advance(&mut self.back, dt);
        if let Some(age) = self.wash_age.as_mut() {
            *age += dt;
        }
        let step = dt / self.green_seconds.unwrap_or(crate::gadget::NIGHT_FADE_SECONDS);
        if self.night_on {
            self.green = (self.green + step).min(1.0);
        }
        if was_white {
            self.white_left -= dt;
            // A hundred steps of a hundredth leave the sum a hair over
            if self.white_left <= 1e-4 {
                self.white_left = 0.0;
                if self.night_on {
                    (self.green, self.green_seconds) = (0.0, Some(RETURN_SECONDS));
                } else {
                    self.back = Some(Ramp::new(RETURN_SECONDS));
                }
                if let Some(a) = self.pending.take() {
                    self.afterimage = Some(a);
                }
            }
        }
    }
}

fn advance(ramp: &mut Option<Ramp>, dt: f32) {
    if let Some(r) = ramp.as_mut() {
        r.age += dt;
        if r.age >= r.seconds {
            *ramp = None;
        }
    }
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
    fn it_lasts_30_seconds_unless_it_shrinks_away_first() {
        // Close: big enough to last its 30 s
        let mut a = at(0.0, 0.0, 100.0).unwrap();
        assert_eq!(a.seconds, SECONDS);
        assert!(a.update(29.8) && !a.update(0.3));
        // Ten metres off it is small, and shrinks away well before (a tenth of the view's width
        // either side of its middle, a half percent less a second: about 20 s)
        let mut far = at(0.0, 0.0, 1000.0).unwrap();
        let mut shown = 0.0;
        while far.update(0.1) {
            shown += 0.1;
        }
        assert!((19.0..21.0).contains(&shown), "{shown}");
    }

    #[test]
    fn it_shrinks_by_half_a_percent_of_the_view_a_second() {
        let mut a = at(0.0, 0.0, 400.0).unwrap();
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

    fn run(s: &mut Sight, seconds: f32) {
        for _ in 0..(seconds * 100.0).round() as u32 {
            s.update(0.01);
        }
    }

    #[test]
    fn after_the_white_the_scene_comes_back_from_black_over_five_seconds_in_a_line() {
        let mut s = Sight::default();
        assert_eq!(s.light(), None);
        s.hit(20.0);
        run(&mut s, 0.09);
        assert!(s.white() && s.light().is_none());
        run(&mut s, 0.01);
        assert!(!s.white());
        assert_eq!(s.light(), Some(0.0));
        run(&mut s, 2.5);
        assert!((s.light().unwrap() - 0.5).abs() < 0.01, "{:?}", s.light());
        run(&mut s, 2.6);
        assert_eq!(s.light(), None, "full light again");
        assert_eq!(s.green(), 0.0);
    }

    #[test]
    fn night_vision_going_off_ends_the_green_at_once_and_the_picture_comes_up_from_black_in_a_second() {
        let mut s = Sight::default();
        s.set_night(true);
        run(&mut s, 0.5);
        assert!((s.green() - 0.5).abs() < 0.01, "{}", s.green());
        s.set_night(false);
        assert_eq!((s.green(), s.light()), (0.0, Some(0.0)));
        run(&mut s, 0.5);
        assert!((s.light().unwrap() - 0.5).abs() < 0.02, "{:?}", s.light());
        // A press in mid-fade starts the new fade from its beginning
        s.set_night(true);
        assert_eq!((s.green(), s.light()), (0.0, None));
        run(&mut s, 0.25);
        assert!((s.green() - 0.25).abs() < 0.02, "{}", s.green());
        s.set_night(false);
        run(&mut s, 1.1);
        assert_eq!((s.green(), s.light()), (0.0, None));
    }

    #[test]
    fn the_first_state_that_holds_sets_how_dark_and_how_red_the_view_is() {
        let shaded = |dark, red| Shade { dark, red };
        let red = Some([0.5, 0.0, 0.0]);
        // Half way through a flash's way back
        let mut s = Sight::default();
        s.hit(20.0);
        run(&mut s, 2.6);
        assert!((shade(None, None, false, s.light()).dark - 0.5).abs() < 0.01);
        // A fallen man's dark, also with a flash running
        assert_eq!(shade(Some(0.25), None, false, Some(0.5)), shaded(0.25, None));
        assert_eq!(shade(Some(0.25), red, true, None), shaded(0.25, None));
        // Hit: the red, and no dark
        assert_eq!(shade(None, red, false, Some(0.2)), shaded(1.0, red));
        // Night vision on: no dark
        assert_eq!(shade(None, None, true, Some(0.2)), shaded(1.0, None));
        assert_eq!(shade(None, None, false, None), shaded(1.0, None));
    }

    #[test]
    fn with_night_vision_on_the_green_comes_up_again_over_five_seconds_instead() {
        let mut s = Sight::default();
        s.set_night(true);
        run(&mut s, 1.5);
        assert_eq!(s.green(), 1.0);
        s.hit(20.0);
        run(&mut s, 0.1);
        assert_eq!((s.green(), s.light()), (0.0, None));
        run(&mut s, 2.5);
        assert!((s.green() - 0.5).abs() < 0.01, "{}", s.green());
        run(&mut s, 2.6);
        assert_eq!(s.green(), 1.0);
    }

    #[test]
    fn the_ringing_runs_15_to_30_s_or_30_to_60_s_and_falls_in_a_line_from_full() {
        assert_eq!([ringing_seconds(false, 0.0), ringing_seconds(false, 1.0)], [15.0, 30.0]);
        assert_eq!([ringing_seconds(true, 0.0), ringing_seconds(true, 1.0)], [30.0, 60.0]);
        let mut s = Sight::default();
        assert_eq!(s.ringing(), 0.0);
        s.hit(20.0);
        assert_eq!(s.ringing(), 1.0);
        run(&mut s, 5.0);
        assert!((s.ringing() - 0.75).abs() < 0.01, "{}", s.ringing());
        run(&mut s, 15.1);
        assert_eq!(s.ringing(), 0.0);
    }

    #[test]
    fn an_afterimage_waits_for_a_white_to_end() {
        let mut s = Sight::default();
        s.pending = at(0.0, 0.0, 100.0);
        run(&mut s, 3.0);
        assert!(s.afterimage.is_none(), "no white, none shows");
        assert_eq!(s.pending.unwrap().age, 0.0);
        s.hit(20.0);
        run(&mut s, 0.09);
        assert!(s.afterimage.is_none());
        run(&mut s, 0.01);
        assert!(s.afterimage.is_some() && s.pending.is_none());
    }

    #[test]
    fn the_wash_is_short() {
        assert!(wash(0.0) == WASH_PEAK && wash(0.4) < WASH_PEAK && wash(WASH_SECONDS) == 0.0);
    }
}
