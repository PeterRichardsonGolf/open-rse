//! Getting out of a line of fire and away from a grenade: from what a member knows of a shot
//! that came from no one he sees, and of a grenade near him, it says whether he runs, steps
//! aside, or looks away. Plain numbers only.

type V3 = [f32; 3];

/// Ours: a grenade landing near is heard from this far (units), whether or not it is in view
pub const GRENADE_HEARD: f32 = 400.0;

/// Ours: a frag is run from when it is within this many blast radii
pub const FLEE_WITHIN: f32 = 1.2;

/// Ours: the way away from a frag is as long as this many blast radii
pub const FLEE_REACH: f32 = 1.5;

/// Ours: a frag with less fuse than this (seconds) is not run from: there is no time left for it
/// to help, and the member keeps to what he was doing
pub const FUSE_TOO_SHORT: f32 = 0.3;

/// Ours: how far (units) a member goes to get out of a line of fire
pub const STEP_OUT: f32 = 160.0;

/// Ours: the score of getting out of the way: the highest, as it cannot wait
pub const REACT_SCORE: f32 = 1.0;

/// A grenade a member knows of
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrenadeView {
    pub at: V3,
    /// Seconds before it goes off
    pub fuse_left: f32,
    /// How far its blast reaches (units), from its file
    pub radius: f32,
    pub frag: bool,
    pub flash: bool,
    /// A frag the member's own team threw into a room as its entry, while he stands on the stack
    /// side of that doorway: he does not run from it
    pub own_entry_frag: bool,
}

/// What a member knows that may make him move
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReactSituation {
    pub hit_now: bool,
    pub shot_at_now: bool,
    /// Whether he sees whoever shoots at him (then he fights)
    pub sees_shooter: bool,
    /// The way the shot came from (a unit vector from his eye), if known
    pub from_dir: Option<V3>,
    pub grenade: Option<GrenadeView>,
    pub feet: V3,
}

/// What he does about it
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reaction {
    /// Run away from `from`
    Flee { from: V3 },
    /// Get out of the line and face `face`, the way the shot came from (a unit vector)
    StepOutOfLine { face: V3 },
    /// Turn away from `from`
    LookAway { from: V3 },
}

/// Whether a member who is `dist` from a grenade knows of it: he sees it (`seen`: in his view with
/// a clear line), or it is within `GRENADE_HEARD`
pub fn perceives(dist: f32, seen: bool) -> bool {
    seen || dist <= GRENADE_HEARD
}

/// How far (meters) a frag's blast does harm, from its file's numbers: where the kill energy
/// (`kill_energy` less `kill_lin` a meter and `kill_sq` a meter squared) has run out, no more than
/// `kill_range`, and at least as far as it stuns (`stun_range`)
pub fn harm_reach(kill_range: f32, kill_energy: f32, kill_sq: f32, kill_lin: f32, stun_range: f32) -> f32 {
    let spent = if kill_sq > 1e-6 {
        (-kill_lin + (kill_lin * kill_lin + 4.0 * kill_sq * kill_energy).sqrt()) / (2.0 * kill_sq)
    } else if kill_lin > 1e-6 {
        kill_energy / kill_lin
    } else {
        kill_range
    };
    spent.min(kill_range).max(stun_range)
}

/// What a member does in `s`, if anything: run from a frag within `FLEE_WITHIN` blast radii with
/// time left (not from his own team's entry frag), look away from a flash within its radius, or,
/// hit or shot at by one he does not see, step out of the line and face where it came from
pub fn react(s: &ReactSituation) -> Option<Reaction> {
    if let Some(g) = s.grenade {
        let d = ((g.at[0] - s.feet[0]).powi(2) + (g.at[1] - s.feet[1]).powi(2) + (g.at[2] - s.feet[2]).powi(2)).sqrt();
        if g.frag && !g.own_entry_frag && d <= FLEE_WITHIN * g.radius && g.fuse_left > FUSE_TOO_SHORT {
            return Some(Reaction::Flee { from: g.at });
        }
        if g.flash && d <= g.radius {
            return Some(Reaction::LookAway { from: g.at });
        }
    }
    match s.from_dir {
        Some(face) if (s.hit_now || s.shot_at_now) && !s.sees_shooter => Some(Reaction::StepOutOfLine { face }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn situation() -> ReactSituation {
        ReactSituation { hit_now: false, shot_at_now: false, sees_shooter: false, from_dir: None, grenade: None, feet: [0.0; 3] }
    }

    fn frag(distance: f32, fuse_left: f32) -> GrenadeView {
        GrenadeView { at: [distance, 0.0, 0.0], fuse_left, radius: 500.0, frag: true, flash: false, own_entry_frag: false }
    }

    #[test]
    fn a_frag_inside_its_reach_with_time_left_sends_it_away() {
        let s = ReactSituation { grenade: Some(frag(400.0, 2.0)), ..situation() };
        assert_eq!(react(&s), Some(Reaction::Flee { from: [400.0, 0.0, 0.0] }));
        // Beyond 1.2 radii it is left alone
        let s = ReactSituation { grenade: Some(frag(650.0, 2.0)), ..situation() };
        assert_eq!(react(&s), None);
    }

    #[test]
    fn a_frag_about_to_go_is_not_run_from() {
        let s = ReactSituation { grenade: Some(frag(100.0, 0.2)), ..situation() };
        assert_eq!(react(&s), None);
    }

    #[test]
    fn a_flash_turns_it_away() {
        let g = GrenadeView { at: [200.0, 0.0, 0.0], fuse_left: 1.0, radius: 500.0, frag: false, flash: true, own_entry_frag: false };
        let s = ReactSituation { grenade: Some(g), ..situation() };
        assert_eq!(react(&s), Some(Reaction::LookAway { from: [200.0, 0.0, 0.0] }));
        // Out of its radius, nothing
        let far = GrenadeView { at: [600.0, 0.0, 0.0], ..g };
        assert_eq!(react(&ReactSituation { grenade: Some(far), ..situation() }), None);
    }

    #[test]
    fn a_frag_the_team_threw_into_a_room_is_not_run_from_from_the_stack_side() {
        let g = GrenadeView { own_entry_frag: true, ..frag(100.0, 2.0) };
        assert_eq!(react(&ReactSituation { grenade: Some(g), ..situation() }), None);
        // The same frag, not the entry's, is run from
        assert!(react(&ReactSituation { grenade: Some(frag(100.0, 2.0)), ..situation() }).is_some());
    }

    #[test]
    fn hit_with_no_one_seen_steps_out_and_faces_the_shot() {
        let dir = [0.0, 0.0, 1.0];
        let s = ReactSituation { hit_now: true, from_dir: Some(dir), ..situation() };
        assert_eq!(react(&s), Some(Reaction::StepOutOfLine { face: dir }));
        let s = ReactSituation { shot_at_now: true, from_dir: Some(dir), ..situation() };
        assert_eq!(react(&s), Some(Reaction::StepOutOfLine { face: dir }));
        // Nothing to face, nothing to do
        assert_eq!(react(&ReactSituation { hit_now: true, ..situation() }), None);
        // Not hit, not shot at
        assert_eq!(react(&ReactSituation { from_dir: Some(dir), ..situation() }), None);
    }

    #[test]
    fn hit_by_one_it_sees_does_not_step_out() {
        let s = ReactSituation { hit_now: true, sees_shooter: true, from_dir: Some([0.0, 0.0, 1.0]), ..situation() };
        assert_eq!(react(&s), None);
    }

    #[test]
    fn a_frag_outranks_a_shot_and_a_smoke_is_ignored() {
        let s = ReactSituation { hit_now: true, from_dir: Some([0.0, 0.0, 1.0]), grenade: Some(frag(100.0, 2.0)), ..situation() };
        assert!(matches!(react(&s), Some(Reaction::Flee { .. })));
        let smoke = GrenadeView { frag: false, flash: false, ..frag(100.0, 2.0) };
        assert_eq!(react(&ReactSituation { grenade: Some(smoke), ..situation() }), None);
    }

    #[test]
    fn the_harm_reach_is_where_the_kill_energy_runs_out() {
        // 900 less 60 a meter and 10 a meter squared is spent at about 6.95 m; the stun reaches 6.6
        let m = harm_reach(15.0, 900.0, 10.0, 60.0, 6.6);
        assert!((m - 6.95).abs() < 0.01, "{m}");
        // Never past the kill range, never short of the stun range
        assert_eq!(harm_reach(5.0, 900.0, 10.0, 60.0, 2.0), 5.0);
        assert_eq!(harm_reach(15.0, 100.0, 10.0, 60.0, 6.6), 6.6);
        // No falloff: the kill range
        assert_eq!(harm_reach(8.0, 900.0, 0.0, 0.0, 1.0), 8.0);
    }

    #[test]
    fn a_grenade_is_known_when_seen_or_within_hearing() {
        assert!(perceives(399.0, false));
        assert!(!perceives(401.0, false));
        assert!(perceives(900.0, true));
    }
}
