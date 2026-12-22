//! How much the level between the listener and a sound muffles it.
//!
//! For each sound the player hears, a ray from the listener to the sound is cast through the
//! level's geometry. What it meets, which rooms the two are in and how many portals the sound
//! came through give four numbers in the units of EAX 2's buffer properties (millibels and
//! ratios): an obstruction, an occlusion with its low-frequency ratio and its room ratio, and a
//! room level. `render` turns them into what the mixer does: a shelf on the direct path (the
//! highs cut by the sum, the lows by the sum weighted by the ratios) and a scale on the send
//! to the room's reverb.
//!
//! The rules are the original's. The inputs that come from the portals a sound travelled (the
//! hops, whether a closed portal was crossed) and from the rooms (the flag) are worked out in
//! `propagation`; a caller that has none of them leaves them at their neutral value.

/// What the ray from the listener to the sound found
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ray {
    /// It reached the sound
    Open,
    /// It was stopped by a surface with this material number (the `.stp` record index; -1 when
    /// the file lists none), or by one with no material at all
    Blocked(Option<i32>),
}

/// What the rule reads
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    pub ray: Ray,
    /// The sound and the listener are in one room
    pub same_room: bool,
    /// The sound's room has the flag, and the listener's
    pub emitter_flag: bool,
    pub listener_flag: bool,
    /// The flag of the portal the sound came through
    pub portal_flag: bool,
    /// How many portals it came through
    pub hops: i32,
    /// The sound is where the listener is
    pub at_listener: bool,
}

/// EAX 2's buffer properties for one sound
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Out {
    pub obstruction: i32,
    pub obstruction_lf: f32,
    pub occlusion: i32,
    pub occlusion_lf: f32,
    pub occlusion_room_ratio: f32,
    pub room: i32,
}

impl Out {
    /// Where every sound starts: nothing in the way
    pub const NEUTRAL: Out = Out { obstruction: 0, obstruction_lf: 0.0, occlusion: 0, occlusion_lf: 0.25, occlusion_room_ratio: 0.5, room: 0 };
}

/// The occlusion (millibels) and low-frequency ratio of a surface, by its material number. A number
/// outside -1..=21 is not a surface the original knows
pub fn surface(id: i32) -> Option<(i32, f32)> {
    Some(match id {
        -1 => (-5000, 0.4),
        0 => (-1200, 0.15),
        2 | 10 => (-4000, 0.5),
        16 => (-1800, 0.71),
        17 | 18 | 19 | 21 => (-5000, 0.4),
        1 | 3..=9 | 11..=15 | 20 => (-6000, 0.68),
        _ => return None,
    })
}

/// What a ray that is blocked by nothing known, or is open through a flagged portal, counts as
const UNKNOWN_SURFACE: (i32, f32) = (-4400, 0.64);
/// The room level of a sound in a flagged room heard from an unflagged one
const FLAGGED_ROOM: i32 = -3000;

/// The properties of one sound, by the original's rule
pub fn compute(i: &Inputs) -> Out {
    let mut o = Out::NEUTRAL;
    if i.at_listener {
        return o;
    }
    if i.emitter_flag && !i.listener_flag {
        o.room = FLAGGED_ROOM;
    }
    let (occ, lf) = match i.ray {
        Ray::Blocked(Some(id)) => match surface(id) {
            Some(s) => s,
            None => return o,
        },
        Ray::Blocked(None) => UNKNOWN_SURFACE,
        Ray::Open if i.portal_flag => UNKNOWN_SURFACE,
        // An open ray through an ordinary portal: nothing but the volume
        Ray::Open => return o,
    };
    if i.same_room || (i.emitter_flag && i.listener_flag) {
        o.obstruction = occ / 6;
        o.occlusion_lf = 0.0;
    } else {
        let mut occlusion = i.hops * occ / 3;
        if !i.portal_flag {
            occlusion /= 2;
        }
        o.occlusion = occlusion;
        o.occlusion_lf = lf;
    }
    o
}

/// A level in millibels as a gain (0 at -100 dB and below)
pub fn mb_to_gain(mb: f32) -> f32 {
    if mb <= -10_000.0 { 0.0 } else { 10f32.powf(mb.min(0.0) / 2000.0) }
}

/// What the mixer does for a sound: the gain of its highs and of its lows on the direct path,
/// and the scale of what it sends to the room. All 1 is a sound nothing is in the way of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Render {
    pub hf: f32,
    pub lf: f32,
    pub send: f32,
    /// How much of its volume the sound keeps after the portals it came through (1: all of it, 0:
    /// it is not heard at all). The mixer takes it through the volume curve with the rest
    pub volume: f32,
}

impl Render {
    pub const NEUTRAL: Render = Render { hf: 1.0, lf: 1.0, send: 1.0, volume: 1.0 };
    /// A sound that does not reach the listener
    pub const MUTED: Render = Render { hf: 1.0, lf: 1.0, send: 1.0, volume: 0.0 };
}

impl Out {
    /// EAX 2's reading of the properties: the highs of the direct path are cut by obstruction
    /// plus occlusion, the lows by those each weighted by its low-frequency ratio, and the room
    /// send by the room level and the occlusion weighted by its room ratio
    pub fn render(&self) -> Render {
        let (obs, occ) = (self.obstruction as f32, self.occlusion as f32);
        Render {
            hf: mb_to_gain(obs + occ),
            lf: mb_to_gain(obs * self.obstruction_lf + occ * self.occlusion_lf),
            send: mb_to_gain(self.room as f32 + occ * self.occlusion_room_ratio),
            volume: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(ray: Ray) -> Inputs {
        Inputs { ray, same_room: false, emitter_flag: false, listener_flag: false, portal_flag: false, hops: 0, at_listener: false }
    }

    #[test]
    fn the_surface_table_is_the_originals() {
        assert_eq!(surface(-1), Some((-5000, 0.4)));
        assert_eq!(surface(0), Some((-1200, 0.15)));
        assert_eq!(surface(2), Some((-4000, 0.5)));
        assert_eq!(surface(10), Some((-4000, 0.5)));
        assert_eq!(surface(16), Some((-1800, 0.71)));
        for id in [17, 18, 19, 21] {
            assert_eq!(surface(id), Some((-5000, 0.4)), "{id}");
        }
        for id in [1, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 20] {
            assert_eq!(surface(id), Some((-6000, 0.68)), "{id}");
        }
        assert_eq!(surface(22), None);
        assert_eq!(surface(-2), None);
    }

    #[test]
    fn a_sound_nothing_is_in_the_way_of_is_untouched() {
        assert_eq!(compute(&inputs(Ray::Open)), Out::NEUTRAL);
        assert_eq!(Out::NEUTRAL.render(), Render::NEUTRAL);
        // At the listener: nothing, whatever else says
        let mut i = inputs(Ray::Blocked(Some(1)));
        i.at_listener = true;
        assert_eq!(compute(&i), Out::NEUTRAL);
    }

    #[test]
    fn a_wall_in_one_room_obstructs_by_a_sixth_cut_toward_zero() {
        let mut i = inputs(Ray::Blocked(Some(1)));
        i.same_room = true;
        let o = compute(&i);
        assert_eq!((o.obstruction, o.occlusion, o.occlusion_lf), (-1000, 0, 0.0));
        // Truncated toward zero, not floored
        i.ray = Ray::Blocked(Some(16));
        assert_eq!(compute(&i).obstruction, -300);
        i.ray = Ray::Blocked(Some(0));
        assert_eq!(compute(&i).obstruction, -200);
        i.ray = Ray::Blocked(None);
        assert_eq!(compute(&i).obstruction, -733);
        // Two flagged rooms count as one
        let mut f = inputs(Ray::Blocked(Some(1)));
        f.emitter_flag = true;
        f.listener_flag = true;
        assert_eq!(compute(&f).obstruction, -1000);
    }

    #[test]
    fn through_portals_the_occlusion_is_hops_times_a_third_halved_without_the_portal_flag() {
        let mut i = inputs(Ray::Blocked(Some(1)));
        i.hops = 2;
        i.portal_flag = true;
        let o = compute(&i);
        assert_eq!((o.occlusion, o.obstruction, o.occlusion_lf), (-4000, 0, 0.68));
        // The flag clear: halved, truncating
        i.portal_flag = false;
        assert_eq!(compute(&i).occlusion, -2000);
        i.hops = 1;
        i.ray = Ray::Blocked(Some(16));
        // -1800 / 3 = -600, halved -300
        assert_eq!(compute(&i).occlusion, -300);
        i.ray = Ray::Blocked(Some(0));
        i.hops = 3;
        // 3 * -1200 / 3 = -1200, halved -600
        assert_eq!(compute(&i).occlusion, -600);
        // An odd value truncates toward zero: 1 hop of -5000 is -1666, halved -833
        i.ray = Ray::Blocked(Some(17));
        i.hops = 1;
        assert_eq!(compute(&i).occlusion, -833);
    }

    #[test]
    fn an_open_ray_through_a_flagged_portal_counts_as_an_unknown_surface() {
        let mut i = inputs(Ray::Open);
        i.portal_flag = true;
        i.hops = 3;
        let o = compute(&i);
        assert_eq!((o.occlusion, o.occlusion_lf), (-4400, 0.64));
        i.same_room = true;
        assert_eq!(compute(&i).obstruction, -733);
    }

    #[test]
    fn a_flagged_room_heard_from_an_unflagged_one_sends_less_to_the_room() {
        let mut i = inputs(Ray::Open);
        i.emitter_flag = true;
        assert_eq!(compute(&i).room, -3000);
        i.listener_flag = true;
        assert_eq!(compute(&i).room, 0);
    }

    #[test]
    fn the_surface_a_blocked_ray_meets_that_the_original_has_no_number_for_changes_nothing() {
        assert_eq!(compute(&inputs(Ray::Blocked(Some(99)))), Out::NEUTRAL);
    }

    #[test]
    fn the_mixer_cuts_the_highs_by_the_millibels_and_the_lows_by_their_ratio() {
        let o = Out { obstruction: -1000, obstruction_lf: 0.0, ..Out::NEUTRAL };
        let r = o.render();
        assert!((r.hf - 10f32.powf(-0.5)).abs() < 1e-6, "{}", r.hf);
        assert_eq!(r.lf, 1.0);
        assert_eq!(r.send, 1.0);
        let o = Out { occlusion: -4000, occlusion_lf: 0.5, occlusion_room_ratio: 0.5, ..Out::NEUTRAL };
        let r = o.render();
        assert!((r.hf - 0.01).abs() < 1e-6);
        assert!((r.lf - 0.1).abs() < 1e-6);
        assert!((r.send - 0.1).abs() < 1e-6);
        assert_eq!(mb_to_gain(-10_000.0), 0.0);
        assert_eq!(mb_to_gain(500.0), 1.0);
    }
}
