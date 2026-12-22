//! What a card's scene turned out to hold once its steps were done, set against what the card asked
//! for. A card that asks for no team must not have teammates standing in the scene, and one that
//! places terrorists must have them; when the scene is not the one the card describes the tester
//! would judge the wrong picture, so the run skips the card with the reason (see `setup_faults`).

use crate::testrun::{Step, Test};

/// The scene as it stands when the steps are done
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Staged {
    /// The level that is loaded
    pub level: String,
    /// Teammates on the player's squad
    pub members: usize,
    /// The player's own operative is alive
    pub player_alive: bool,
    /// `terrorist` steps that were carried out
    pub terrorists_placed: usize,
    /// `hostage` steps that were carried out
    pub hostages_placed: usize,
    /// The list the card is in
    pub list: String,
    /// The player takes no harm
    pub god: bool,
    /// Armed terrorists alive
    pub terrorists_alive: usize,
    /// Where the card's last `look` point lies against the player's view, when the card has one
    pub sight: Option<Sight>,
    /// The nearest of the mission's objective objects, hostages and extraction zone to the player's
    /// feet: its place and the distance, when the mission has any
    pub objective: Option<([f32; 3], f32)>,
}

/// How far from its objective a card may start the player: a short walk, in map units (100 a metre)
/// The lists that test a mode's rules and objectives: the objective rule is theirs only (a card
/// of another list may load a mission just for its plan's teams)
pub const MODE_LISTS: [&str; 5] = ["missions", "hunts", "hunt-options", "elite", "teams"];

pub const SHORT_WALK: f32 = 1500.0;

/// The widest the player's view is taken to be, each side of where he faces, in degrees
pub const HALF_VIEW_YAW: f32 = 50.0;
/// The most the view is taken to reach up or down from where he faces, in degrees
pub const HALF_VIEW_PITCH: f32 = 35.0;

/// A point against the player's view
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sight {
    /// How far the point is to one side of where the player faces, in degrees (0 to 180)
    pub off_yaw: f32,
    /// How far above or below, in degrees
    pub off_pitch: f32,
    /// Nothing solid lies between the eye and the point
    pub clear: bool,
}

impl Sight {
    /// `point` seen from `eye` by a player facing `yaw` and `pitch` (degrees, as the camera has them)
    pub fn of(eye: [f32; 3], yaw: f32, pitch: f32, point: [f32; 3], clear: bool) -> Sight {
        let d = [point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]];
        let to_yaw = (-d[0]).atan2(d[2]).to_degrees();
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
        let to_pitch = (d[1] / len).clamp(-1.0, 1.0).asin().to_degrees();
        let off_yaw = (to_yaw - yaw + 540.0).rem_euclid(360.0) - 180.0;
        Sight { off_yaw: off_yaw.abs(), off_pitch: (to_pitch - pitch).abs(), clear }
    }

    pub fn in_view(&self) -> bool {
        self.clear && self.off_yaw <= HALF_VIEW_YAW && self.off_pitch <= HALF_VIEW_PITCH
    }
}

/// Why the scene is not the card's, one plain line each (none when it is): every rule, as a
/// precheck's check applies them
pub fn setup_faults(test: &Test, s: &Staged) -> Vec<String> {
    faults(test, s, true)
}

/// Things worth a look that do not hold a card (`setup warning: ...`): a `look` step only aims
/// the camera, so its point out of view may be on purpose
pub fn warnings(test: &Test, s: &Staged) -> Vec<String> {
    let mut out = Vec::new();
    if let (Some(sight), true) = (s.sight, test.steps.iter().any(|s| matches!(s, Step::Look(_)))) {
        if !sight.in_view() {
            out.push(if sight.clear { format!("look point out of view at the start ({:.0} degrees to the side, {:.0} up or down)", sight.off_yaw, sight.off_pitch) } else { "look point behind a wall at the start".to_string() });
        }
    }
    out
}

/// The same, with the rules about what the tester can judge (god mode, a point in view, one
/// terrorist, the objective near) only when `strict`: a check holds a card for them, while the
/// run that stages every card only wants the scene itself right
pub fn faults(test: &Test, s: &Staged, strict: bool) -> Vec<String> {
    let mut faults = Vec::new();
    // A card that plays no level (a shell card) has none to differ from
    if !test.level.is_empty() && !s.level.eq_ignore_ascii_case(&test.level) {
        faults.push(format!("the level is {}, and the card asks for {}", s.level, test.level));
    }
    if test.team == 0 && !test.plan_teams && s.members > 0 {
        faults.push(format!("{} members at the start, and the card asks for no team", s.members));
    }
    let terrorists = test.steps.iter().filter(|s| matches!(s, Step::Terrorist { .. })).count();
    if s.terrorists_placed < terrorists {
        faults.push(format!("{} of {terrorists} terrorists placed", s.terrorists_placed));
    }
    let hostages = test.steps.iter().filter(|s| matches!(s, Step::Hostage(_))).count();
    if s.hostages_placed < hostages {
        faults.push(format!("{} of {hostages} hostages placed", s.hostages_placed));
    }
    if strict && !test.hurt && !s.god && test.shell.is_none() {
        faults.push("the player is not in god mode, and the card does not test damage (hurt = true)".to_string());
    }
    // A card that names one terrorist: no other armed one is alive
    let named = test.steps.iter().filter(|s| matches!(s, Step::Terrorist { .. } | Step::LastTerrorist { .. } | Step::OnlyGrenadier)).count();
    if strict && named == 1 && s.terrorists_alive > 1 {
        faults.push(format!("the card names one terrorist, and {} are alive at the start", s.terrorists_alive));
    }
    // A card tested by a person on a mission starts at its objective: no walking to it, no earlier
    // objectives to play first. One that passes by itself (judge none) needs no one to walk.
    if let (Some((at, dist)), Some(_), true, true, true) = (s.objective, test.mission.as_ref(), strict, MODE_LISTS.contains(&s.list.as_str()), test.judge != crate::testrun::Judge::None) {
        if dist > SHORT_WALK {
            faults.push(format!("the player starts {:.0} m from the nearest objective (at {:.0},{:.0},{:.0}): a card starts at the objective", dist / 100.0, at[0], at[1], at[2]));
        }
    }
    if !s.player_alive && !test.steps.iter().any(|s| matches!(s, Step::DownMe)) {
        faults.push("the player is dead, and the card has no down me step".to_string());
    }
    faults
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testrun::List;

    fn card(extra: &str, steps: &str) -> Test {
        let text = format!("id = \"l\"\nfeature = \"F\"\n[[test]]\nid = \"t\"\nrev = 1\ntitle = \"T\"\ncheck = [\"c\"]\nlevel = \"rm05\"\n{extra}\nsteps = [{steps}]\n");
        List::parse(&text).unwrap().tests.remove(0)
    }

    fn clean() -> Staged {
        Staged { level: "rm05".to_string(), members: 0, player_alive: true, terrorists_placed: 0, hostages_placed: 0, god: true, list: "missions".to_string(), terrorists_alive: 0, sight: None, objective: None }
    }

    #[test]
    fn a_member_where_none_was_asked_is_a_fault() {
        let t = card("", "\"wait 1\"");
        let s = Staged { members: 3, ..clean() };
        assert_eq!(setup_faults(&t, &s), ["3 members at the start, and the card asks for no team"]);
    }

    #[test]
    fn plan_teams_cards_may_have_members() {
        let t = card("plan_teams = true", "\"wait 1\"");
        let s = Staged { members: 3, ..clean() };
        assert!(setup_faults(&t, &s).is_empty());
        // A card that asks for a team has them too
        let t = card("team = 3", "\"team 3\"");
        assert!(setup_faults(&t, &s).is_empty());
    }

    #[test]
    fn another_level_is_a_fault() {
        let t = card("", "\"wait 1\"");
        let s = Staged { level: "CL01".to_string(), ..clean() };
        assert_eq!(setup_faults(&t, &s).len(), 1);
        let s = Staged { level: "RM05".to_string(), ..clean() };
        assert!(setup_faults(&t, &s).is_empty(), "case is ignored");
    }

    #[test]
    fn a_terrorist_not_placed_is_a_fault() {
        let t = card("", "\"terrorist 1,2,3 0\", \"terrorist 4,5,6 0\", \"hostage 7,8,9\"");
        let s = Staged { terrorists_placed: 1, hostages_placed: 0, ..clean() };
        assert_eq!(setup_faults(&t, &s), ["1 of 2 terrorists placed", "0 of 1 hostages placed"]);
    }

    #[test]
    fn a_dead_player_is_a_fault_unless_the_card_downs_them() {
        let s = Staged { player_alive: false, ..clean() };
        assert_eq!(setup_faults(&card("", "\"wait 1\""), &s).len(), 1);
        assert!(setup_faults(&card("team = 2", "\"down me\""), &s).is_empty());
    }

    #[test]
    fn no_god_mode_is_a_fault_unless_the_card_tests_damage() {
        let s = Staged { god: false, ..clean() };
        assert_eq!(setup_faults(&card("", "\"wait 1\""), &s).len(), 1);
        assert!(setup_faults(&card("hurt = true", "\"wait 1\""), &s).is_empty());
        assert!(setup_faults(&card("", "\"god on\""), &Staged { god: true, ..s }).is_empty());
    }

    #[test]
    fn a_card_naming_one_terrorist_with_more_alive_is_a_fault() {
        let one = card("", "\"terrorist 1,2,3 0\"");
        let s = Staged { terrorists_placed: 1, terrorists_alive: 4, ..clean() };
        assert_eq!(setup_faults(&one, &s).len(), 1);
        assert!(setup_faults(&one, &Staged { terrorists_alive: 1, ..s }).is_empty());
        // The card that names two, or none, says nothing about how many
        assert!(setup_faults(&card("", "\"wait 1\""), &Staged { terrorists_alive: 9, ..clean() }).is_empty());
        let grenadier = card("", "\"only-grenadier\"");
        assert_eq!(setup_faults(&grenadier, &Staged { terrorists_alive: 2, ..clean() }).len(), 1);
        assert!(setup_faults(&grenadier, &Staged { terrorists_alive: 1, ..clean() }).is_empty());
    }

    #[test]
    fn a_look_point_out_of_view_is_a_warning_not_a_fault() {
        let t = card("", "\"look 0,0,100\"");
        let eye = [0.0, 0.0, 0.0];
        let ahead = Staged { sight: Some(Sight::of(eye, 0.0, 0.0, [0.0, 0.0, 100.0], true)), ..clean() };
        assert!(warnings(&t, &ahead).is_empty());
        for (yaw, clear) in [(180.0, true), (90.0, true), (0.0, false)] {
            let s = Staged { sight: Some(Sight::of(eye, yaw, 0.0, [0.0, 0.0, 100.0], clear)), ..clean() };
            assert_eq!(warnings(&t, &s).len(), 1, "yaw {yaw} clear {clear}");
            assert!(setup_faults(&t, &s).is_empty(), "never a fault");
        }
        let behind = Staged { sight: Some(Sight::of(eye, 180.0, 0.0, [0.0, 0.0, 100.0], true)), ..clean() };
        assert!(warnings(&card("", "\"wait 1\""), &behind).is_empty(), "no look step names no point");
    }

    #[test]
    fn a_mission_card_starts_by_its_objective() {
        let t = card("mission = \"rm13\"", "\"wait 1\"");
        let far = Staged { objective: Some(([1.0, 2.0, 3.0], 5000.0)), ..clean() };
        assert_eq!(setup_faults(&t, &far).len(), 1);
        let near = Staged { objective: Some(([1.0, 2.0, 3.0], 400.0)), ..clean() };
        assert!(setup_faults(&t, &near).is_empty());
        // No objective in the mission, a card with no mission, and a card that passes by itself
        assert!(setup_faults(&t, &clean()).is_empty());
        assert!(setup_faults(&card("", "\"wait 1\""), &far).is_empty());
        // Only the mode lists: a card of the HUD's list that loads a mission for its plan's teams is not held
        assert!(setup_faults(&t, &Staged { list: "hud-original".to_string(), ..far.clone() }).is_empty());
        assert!(setup_faults(&card("mission = \"rm13\"\njudge = \"none\"", "\"wait 1\""), &far).is_empty());
    }

    #[test]
    fn the_judging_rules_hold_only_in_a_check() {
        let t = card("mission = \"rm13\"", "\"terrorist 1,2,3 0\", \"look 0,0,100\"");
        let s = Staged { god: false, terrorists_placed: 1, terrorists_alive: 5, objective: Some(([0.0; 3], 9000.0)), ..clean() };
        assert_eq!(faults(&t, &s, true).len(), 3);
        assert!(faults(&t, &s, false).is_empty());
    }

    #[test]
    fn a_clean_scene_has_no_fault() {
        let t = card("", "\"terrorist 1,2,3 0\", \"wait 1\"");
        let s = Staged { terrorists_placed: 1, ..clean() };
        assert!(setup_faults(&t, &s).is_empty());
    }
}
