//! Night vision for the elite operatives (par+: the `elite_night_dark` and `elite_night_hold` settings):
//! each AI-driven man puts it on in a dark place and takes it off in a light one. It only drives
//! the view, so nothing here is simulation state: the sim's gadgets, the recordings and the
//! checksum do not see it, and how well anyone sees in the dark is not changed.

use std::collections::HashMap;

/// The setting `elite_night_dark` as it starts
pub const DARK_DEFAULT: f32 = 0.4;

/// Whether the level's sky (`mission::sky`) is a night's
pub fn night_sky(sky: Option<&str>) -> bool {
    sky.is_some_and(|model| model.to_ascii_lowercase().contains("night"))
}

/// How bright the light on a man is: the mean of his light's colour
pub fn light_level(tint: [f32; 3]) -> f32 {
    tint.iter().sum::<f32>() / tint.len() as f32
}

/// How bright the place a man stands in is: the light on him, or how bright his room is drawn when that is more. A
/// hall whose walls the lamps light is no dark place, though no lamp reaches the man himself.
pub fn place_level(man: f32, room: Option<f32>) -> f32 {
    man.max(room.unwrap_or(0.0))
}

/// How dark a place must be for night vision, given the level's sky (`mission::sky`) and the
/// setting `dark`. A level under a day sky (any sky model whose name does not say night) is lit by
/// its sun, whatever the light on the man measures (the level's ambient light and its lamps do not
/// tell day from night: bright-day levels measure as low as the night ones), so no place there asks
/// for night vision (0, the setting's "never"). A night sky keeps the setting. A level with no sky
/// (the indoor ones) keeps it too: a room there with no light is dark.
pub fn dark_limit(sky: Option<&str>, dark: f32) -> f32 {
    match sky {
        Some(model) if !model.to_ascii_lowercase().contains("night") => 0.0,
        _ => dark,
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Eye {
    on: bool,
    /// How long the place has called for the other state, in seconds
    against: f32,
}

/// Whether the view shows night vision: the man's own key's, or, when the player only watches, the
/// state of the elite man watched (`elite_on`). A man the player plays is shown by his own key alone.
pub fn view_night(own: bool, observing: bool, elite_on: bool) -> bool {
    own || (observing && elite_on)
}

/// Which elite men have night vision on, by slot
#[derive(Clone, Debug, Default)]
pub struct EliteEyes {
    eyes: HashMap<usize, Eye>,
}

impl EliteEyes {
    /// Whether the man in `slot` has it on now
    pub fn on(&self, slot: usize) -> bool {
        self.eyes.get(&slot).is_some_and(|e| e.on)
    }

    /// Lets `dt` seconds pass for the man in `slot`, in light of `level` (see `light_level`). He
    /// wants it on below `dark` and off at or above it; he changes only once the place has asked
    /// for the change for `hold` seconds running, so a light's edge does not flicker it. Gives
    /// whether it is on.
    pub fn step(&mut self, slot: usize, level: f32, dark: f32, hold: f32, dt: f32) -> bool {
        let eye = self.eyes.entry(slot).or_default();
        if (level < dark) == eye.on {
            eye.against = 0.0;
        } else {
            eye.against += dt;
            if eye.against >= hold {
                eye.on = !eye.on;
                eye.against = 0.0;
            }
        }
        eye.on
    }

    /// Everyone not in `slots` puts it away (a man who is down, or is the player's now)
    pub fn keep_only(&mut self, slots: &[usize]) {
        self.eyes.retain(|s, _| slots.contains(s));
    }

    /// Everyone puts it away
    pub fn clear(&mut self) {
        self.eyes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: f32 = 0.3;
    const HOLD: f32 = 1.0;
    const DT: f32 = 0.25;

    fn run(eyes: &mut EliteEyes, level: f32, seconds: f32) -> bool {
        let mut on = eyes.on(0);
        for _ in 0..(seconds / DT) as usize {
            on = eyes.step(0, level, DARK, HOLD, DT);
        }
        on
    }

    #[test]
    fn a_man_in_a_dark_room_turns_it_on_and_off_again_in_a_lit_one() {
        let mut eyes = EliteEyes::default();
        assert!(!eyes.on(0));
        assert!(run(&mut eyes, 0.1, 2.0), "on in the dark");
        assert!(run(&mut eyes, 0.9, 0.5), "kept for the hold");
        assert!(!run(&mut eyes, 0.9, 1.5), "off in the light");
    }

    #[test]
    fn the_hold_stops_it_flickering_at_a_light_edge() {
        let mut eyes = EliteEyes::default();
        run(&mut eyes, 0.1, 2.0);
        for _ in 0..8 {
            run(&mut eyes, 0.9, 0.75);
            assert!(eyes.on(0), "a short stretch of light does not switch it off");
            run(&mut eyes, 0.1, 0.25);
        }
        let mut eyes = EliteEyes::default();
        for _ in 0..8 {
            run(&mut eyes, 0.1, 0.75);
            run(&mut eyes, 0.9, 0.25);
        }
        assert!(!eyes.on(0), "nor a short stretch of dark switch it on");
    }

    #[test]
    fn each_man_has_his_own_and_a_man_put_away_starts_off() {
        let mut eyes = EliteEyes::default();
        for _ in 0..8 {
            eyes.step(1, 0.0, DARK, HOLD, DT);
            eyes.step(2, 1.0, DARK, HOLD, DT);
        }
        assert!(eyes.on(1) && !eyes.on(2) && !eyes.on(3));
        eyes.keep_only(&[2]);
        assert!(!eyes.on(1));
    }

    #[test]
    fn the_view_follows_the_man_watched_and_not_a_man_played() {
        let mut eyes = EliteEyes::default();
        run(&mut eyes, 0.1, 2.0);
        assert!(view_night(false, true, eyes.on(0)), "watching him, the view has it on");
        assert!(!view_night(false, false, eyes.on(0)), "playing him, his own key decides");
        assert!(view_night(true, false, false), "the player's own key still works");
        run(&mut eyes, 0.9, 2.0);
        assert!(!view_night(false, true, eyes.on(0)), "and off again in the light");
    }

    /// Light values measured on the retail levels (the mean of a man's light colour on a grid of
    /// places in every room) and the setting's default
    const DEFAULT: f32 = 0.4;

    #[test]
    fn no_place_under_a_day_sky_asks_for_night_vision() {
        // CL01 (a foggy Venice day): every place is 0.380 or more, the bare ambient light; the F2 dump's
        // street is 0.380, and so is room 102's lit hallway (0:34 dump, feet 27320.7, 32767.0, 33013.2: no lamp reaches the chest there, so the room is at the bare ambient). RM18 (clear day) has places at 0.235, and CL09 (clear day) at 0.216.
        for (sky, level) in [("sky_venice_foggy.qob", 0.380), ("sky_day_clear_cliffs.qob", 0.235), ("sky_day_clear_mint.qob", 0.216), ("Sky_SP02.qob", 0.275)] {
            assert_eq!(dark_limit(Some(sky), DEFAULT), 0.0);
            let mut eyes = EliteEyes::default();
            for _ in 0..40 {
                eyes.step(0, level, dark_limit(Some(sky), DEFAULT), HOLD, DT);
            }
            assert!(!eyes.on(0), "{sky} at {level}");
        }
    }

    #[test]
    fn the_dark_places_of_a_night_level_still_do() {
        // CL11 (night): 0.235 where no light reaches, 0.371 at its dark street's edge, 0.408 and up
        // where a lamp is
        for (level, wants) in [(0.235, true), (0.371, true), (0.408, false), (0.655, false)] {
            let mut eyes = EliteEyes::default();
            for _ in 0..40 {
                eyes.step(0, level, dark_limit(Some("sky_night_cloudy_mountains.qob"), DEFAULT), HOLD, DT);
            }
            assert_eq!(eyes.on(0), wants, "{level}");
        }
        assert_eq!(dark_limit(Some("Sky_NIGHT_clear.qob"), DEFAULT), DEFAULT, "the name's case does not matter");
    }

    #[test]
    fn a_lit_hall_asks_for_none_though_no_lamp_reaches_the_man() {
        assert_eq!(place_level(0.1, None), 0.1);
        assert_eq!(place_level(0.5, Some(0.1)), 0.5);
        if crate::test_data_missing() {
            return;
        }
        // The light on a man in the middle of a room, and how bright the room is drawn
        let measured = |file: &str, room: u32, chest: [f32; 3]| {
            let path = std::path::Path::new(file);
            let level = crate::map::read(path).unwrap();
            let light = crate::lighting::of_level(path, crate::lighting::DEFAULT_GAMMA);
            let drawn = light.bake(&level).room_levels(&level, &crate::visibility::Visibility::new(&level));
            (light_level(light.character(Some(room), chest).tint), drawn.get(&room).copied())
        };
        // BT08's lit hall with the posters
        let (man, room) = measured("data/map/bt08/bt08.map", 224, [37225.2, 33377.0, 34876.0]);
        assert!(man < DEFAULT, "{man}");
        assert!(place_level(man, room) >= DEFAULT, "{room:?}");
        // CL02's night has no lit room to speak of: it stays dark
        let path = std::path::Path::new("data/map/cl02/cl02.map");
        let level = crate::map::read(path).unwrap();
        let light = crate::lighting::of_level(path, crate::lighting::DEFAULT_GAMMA);
        let drawn = light.bake(&level).room_levels(&level, &crate::visibility::Visibility::new(&level));
        let dark = drawn.values().filter(|&&l| l < DEFAULT).count();
        assert!(dark * 2 > drawn.len() && !drawn.is_empty(), "{dark} of {}", drawn.len());
    }

    #[test]
    fn a_level_with_no_sky_keeps_the_setting() {
        // CL12 is indoors: 0.220 where no light reaches
        assert_eq!(dark_limit(None, DEFAULT), DEFAULT);
        assert_eq!(dark_limit(None, 0.0), 0.0, "never stays never");
    }

    #[test]
    fn a_light_is_the_mean_of_its_colour() {
        assert_eq!(light_level([0.0, 0.3, 0.6]), 0.3);
    }
}
