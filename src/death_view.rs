//! What the player's own view does when their operative is hurt and when it falls, as the
//! original's does it.
//!
//! - Every wound turns the 3D view red for a tenth of a second: the picture is multiplied by
//!   (0.5, 0, 0), so the red is halved and the green and blue go.
//! - Fallen, the eye is a little over the head of the body as its death motion plays, so the view goes down with it to the
//!   floor, and the aim he was hit with turns as the head does. In third person the view is centred on the head and the aim
//!   stays as it was. Nothing else holds the eye in the level: the fall itself keeps the head off the walls.
//! - When the fall is within 2 frames of its end the view starts to darken: over 3 seconds its
//!   brightness goes from 1 down to a quarter, in a straight line, and stays there.
//! - The next living member of the team, after the fallen man in its order, takes over only when the fall is over and he has
//!   been down for more than 4 seconds, at a key: any keyboard key but
//!   those bound to what changes the view or the team (night vision, the sniper mode, the camera
//!   view, the 3D view's size, the full-screen map and its zoom, the previous or next team), which
//!   keep their own work; the team keys wait the 4 seconds as well. With no one of the team up,
//!   the next team's leader takes over, as the team keys do, and with no one at all up the view stays. (Added here: a pad's
//!   buttons count as keys too; the original has no pad.)
//!
//! - Watching, no key takes over: 3 seconds after the man watched went down the view goes to the next living man of his team,
//!   or else to the next team's leader.
//! - What he held stays in the hand of his body, unless SHOW WEAPONS AFTER DEATH is off: then a gun goes when the fall ends.
//!
//! The HUD is not darkened or tinted.

use crate::binds::Input;
use crate::blood::FRAMES_BEFORE_END;
use crate::combat::Placement;
use crate::equipment::ItemKind;
use crate::console::{ClientCommand, Target};
use crate::map_view::MapOrder;
use crate::motion::quat_rotate;
use crate::sim::movement::forward;
use crate::sim::squad::Command as SquadCommand;

/// The colour a wound multiplies the view by
pub const HIT_TINT: [f32; 3] = [0.5, 0.0, 0.0];
/// How long a wound's red lasts, in seconds
pub const HIT_TINT_SECONDS: f32 = 0.1;
/// How long the view takes to darken once the body has fallen, in seconds
pub const DIM_SECONDS: f32 = 3.0;
/// How much of the brightness the darkening takes away at its end
pub const DIM_DEPTH: f32 = 0.75;
/// The body's bone the fallen view is at
pub const EYE_BONE: &str = "Head";

/// The colour the view is multiplied by `now` for a wound taken at `hit_start` (none if it is
/// over, or there was none)
pub fn hit_tint(now: f32, hit_start: Option<f32>) -> Option<[f32; 3]> {
    hit_start.filter(|&s| now >= s && now - s < HIT_TINT_SECONDS).map(|_| HIT_TINT)
}

/// How the player's view is drawn now
#[derive(Debug, PartialEq)]
pub struct ViewState {
    /// How far night vision has come in, 0 when it is not seen
    pub night_fade: f32,
    /// Everything is drawn with no light on it, and the fog black
    pub unlit: bool,
    /// The colour the 3D view is multiplied by (the HUD is drawn over it as it is)
    pub filter: Option<[f32; 3]>,
}

/// The view `now`, for a man last hit at `hit_start` whose body finished falling at `fallen`,
/// whose night vision stands at `night`. `own` says the view is out of the player's own man's eyes.
pub fn view_state(now: f32, hit_start: Option<f32>, fallen: Option<f32>, own: bool, night: f32) -> ViewState {
    let dim = fallen_dim(now, fallen).map(|b| [b; 3]);
    let hurt = dim.or_else(|| hit_tint(now, hit_start));
    let night_fade = if own && hurt.is_none() { night } else { 0.0 };
    // A wound's red is laid over the unlit picture, as night vision's green is; a fallen man's dark
    // over the lit one
    let red = own && dim.is_none() && hurt.is_some();
    ViewState { night_fade, unlit: night_fade > 0.0 || red, filter: hurt.filter(|_| own) }
}

/// How bright the view of a man is whose body finished falling at `fallen`: none before that
pub fn fallen_dim(now: f32, fallen: Option<f32>) -> Option<f32> {
    fallen.filter(|&f| now >= f).map(|f| brightness(now, f))
}

/// When a fall that began at `start` with a death motion `frames` long (at 30 a second) counts as
/// finished: 2 frames before its end, as a body's pool of blood starts (see blood.rs)
pub fn fallen_at(start: f32, frames: f32) -> f32 {
    over_at(start, frames - FRAMES_BEFORE_END)
}

/// When a fall that began at `start` with a death motion `frames` long is over: its last frame shown
pub fn over_at(start: f32, frames: f32) -> f32 {
    start + frames.max(0.0) / 30.0
}

/// How far over the floor the fallen eye stayed by the rules before `Sim::rainbow_deaths`, and how far over a standing man's
/// eye that floor is looked for from
const LEGACY_EYE_ABOVE: f32 = 10.0;
pub const LEGACY_EYE_SEARCH: f32 = 20.0;

/// The fallen eye by the rules before `Sim::rainbow_deaths`: at the head of the body as it falls, but never nearer than
/// `LEGACY_EYE_ABOVE` to the floor under it (`floor`, none where there is none)
pub fn legacy_eye(head: [f32; 3], floor: Option<f32>) -> [f32; 3] {
    [head[0], floor.map_or(head[1], |f| head[1].max(f + LEGACY_EYE_ABOVE)), head[2]]
}

/// How bright the view is `now`, for a body that finished falling at `fallen` (1 before that)
pub fn brightness(now: f32, fallen: f32) -> f32 {
    1.0 - DIM_DEPTH * ((now - fallen) / DIM_SECONDS).clamp(0.0, 1.0)
}

/// The run's log line of the view of a man who is down: whose it is, the motion he falls with, the room the view is drawn
/// from, whether it is from behind him or out of his eyes, whether the player plays or watches him, and whether he lies
pub fn view_json(t: f32, slot: usize, motion: &str, room: Option<u32>, behind: bool, watched: bool, lies: bool) -> String {
    let room = room.map_or("null".to_string(), |r| r.to_string());
    format!(
        "{{\"t\":{t:.2},\"event\":\"death_view\",\"member\":{slot},\"motion\":\"{motion}\",\"room\":{room},\"view\":\"{}\",\"by\":\"{}\",\"lies\":{lies}}}",
        if behind { "third_person" } else { "first_person" }, if watched { "watched" } else { "played" })
}

/// The player leaves a man who is down only after more than this many seconds (see `Sim::may_leave`)
pub const LEAVE_SECONDS: f32 = 4.0;
/// Watching, the view goes on from a man who is down after this many seconds (see `Squad::watch_on`)
pub const WATCH_ON_SECONDS: f32 = 3.0;

/// Whether what a man held is still drawn in the hand of his body: `ended` whether his fall is over, `keep_guns` the setting
/// SHOW WEAPONS AFTER DEATH, `held` what he had in hand
pub fn hand_shows(ended: bool, keep_guns: bool, held: crate::sim::Held) -> bool {
    !ended || keep_guns || matches!(held, crate::sim::Held::Gadget(ItemKind::Charge(_) | ItemKind::Binoculars))
}

/// Whether pressing `input`, bound to `target`, is a key that ends the wait over a fallen body.
/// The original leaves out the keys bound to what changes the view or the team: night vision, the
/// sniper mode (ours: the zoom command), the camera view, the previous and next team (which switch
/// the team themselves), the 3D view's size steps, the full-screen map and the map's zoom (the map's
/// next member is not left out). A mouse button ends the wait like a key, with the same exclusions by
/// what it is bound to (owner's observation of the original, 2026-12-12). The wheel does not: whether
/// the original's does is not known.
/// A pad's buttons ending it is ours (the original has no pad); its stick does not, so that a
/// nudge or a drifting stick does not take over.
pub fn ends_the_wait(target: Option<Target>, input: Input) -> bool {
    !input.is_wheel() && !input.is_stick() && !matches!(
        target,
        Some(Target::Client(ClientCommand::Night | ClientCommand::Zoom | ClientCommand::ZoomIn | ClientCommand::ZoomOut | ClientCommand::View | ClientCommand::Squad(SquadCommand::TeamNext | SquadCommand::TeamPrev)))
            | Some(Target::Client(ClientCommand::Map(MapOrder::Toggle | MapOrder::Close | MapOrder::ZoomIn | MapOrder::ZoomOut)))
            | Some(Target::ViewSize(_))
    )
}

/// The view's look, as (yaw, pitch) in the camera's degrees, out of the eyes of a man who is down: `held` is the aim he
/// was hit with, `body_yaw` the way his body faces, `head` the turn of his head in the body's own frame as it falls and
/// `standing` the same in the pose he stands in, which counts as no turn. The view tips the way the head does whatever
/// way he faces (the original forgets which way the body faces, and tips it right for one heading only), and keeps the
/// horizon level: there is no roll. A look straight up or down has no heading, and is shown as heading 0's.
pub fn fallen_look(held: (f32, f32), body_yaw: f32, head: [f32; 4], standing: [f32; 4]) -> (f32, f32) {
    let place = Placement { pos: [0.0; 3], yaw_deg: body_yaw, scale: [1.0; 3] };
    let [turn_x, turn_y, turn_z, turn_w] = standing;
    let [x, y, z] = forward(held.0, held.1);
    // The camera's z runs against the map's
    let aim = place.dir_to_local([x, y, -z]);
    let back = [-turn_x, -turn_y, -turn_z, turn_w];
    let [x, y, z] = place.to_world(quat_rotate(head, quat_rotate(back, aim)));
    let flat = x.hypot(z);
    if flat < LOOK_VERTICAL {
        return (0.0, if y > 0.0 { 90.0 } else { -90.0 });
    }
    ((-x).atan2(z).to_degrees(), y.atan2(flat).to_degrees())
}

/// How far the eye of a man who is down lies over the head bone of his body
pub const EYE_OVER_HEAD: f32 = 10.0;
/// How little of a look may be level for it to count as straight up or down
const LOOK_VERTICAL: f32 = 1e-4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wounds_red_draws_the_view_unlit_for_its_tenth_of_a_second() {
        let state = |now: f32, night: f32| view_state(now, Some(10.0), None, true, night);
        let red = ViewState { night_fade: 0.0, unlit: true, filter: Some(HIT_TINT) };
        assert_eq!(state(10.05, 0.0), red, "by day");
        assert_eq!(state(10.05, 1.0), red, "in night vision the wound's colour wins");
        assert_eq!(state(10.15, 0.0), ViewState { night_fade: 0.0, unlit: false, filter: None });
        assert_eq!(state(10.15, 1.0), ViewState { night_fade: 1.0, unlit: true, filter: None });
    }

    #[test]
    fn the_dark_of_a_fallen_man_and_another_mans_view_stay_lit() {
        let dim = view_state(14.0, Some(10.0), Some(11.0), true, 1.0);
        assert!(!dim.unlit && dim.night_fade == 0.0 && dim.filter.is_some(), "{dim:?}");
        let watching = view_state(10.05, Some(10.0), None, false, 0.0);
        assert_eq!(watching, ViewState { night_fade: 0.0, unlit: false, filter: None });
    }

    use crate::binds::Action;

    /// A turn of `deg` about `axis`
    fn turn(axis: [f32; 3], deg: f32) -> [f32; 4] {
        let (s, c) = (deg.to_radians() / 2.0).sin_cos();
        [axis[0] * s, axis[1] * s, axis[2] * s, c]
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        ((a.0 - b.0 + 540.0).rem_euclid(360.0) - 180.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05
    }

    #[test]
    fn the_log_says_how_he_falls_and_where_the_view_is_from() {
        assert_eq!(view_json(12.345, 3, "thdu_1", Some(310), false, false, true),
            "{\"t\":12.35,\"event\":\"death_view\",\"member\":3,\"motion\":\"thdu_1\",\"room\":310,\"view\":\"first_person\",\"by\":\"played\",\"lies\":true}".replace("12.35", &format!("{:.2}", 12.345)));
        assert!(view_json(0.0, 0, "x", None, true, true, false).contains("\"room\":null,\"view\":\"third_person\",\"by\":\"watched\",\"lies\":false"));
    }

    // The head tips back 40 degrees: the view goes up 40, whichever way the man faces; tipped to a side it turns that way
    #[test]
    fn the_view_tips_as_the_head_does_whatever_way_he_faces() {
        let none = [0.0, 0.0, 0.0, 1.0];
        for yaw in [0.0, 90.0, 180.0, 270.0] {
            let body = -yaw;
            let back = turn([1.0, 0.0, 0.0], -40.0);
            let got = fallen_look((yaw, 0.0), body, back, none);
            assert!(near(got, (yaw, 40.0)), "facing {yaw}, head back: {got:?}");
            let down = turn([1.0, 0.0, 0.0], 50.0);
            let got = fallen_look((yaw, 10.0), body, down, none);
            assert!(near(got, (yaw, -40.0)), "facing {yaw}, head forward: {got:?}");
            // About the up axis the map's turn is the camera's the other way round
            let got = fallen_look((yaw, 0.0), body, turn([0.0, 1.0, 0.0], 30.0), none);
            assert!(near(got, (yaw - 30.0, 0.0)), "facing {yaw}, head turned: {got:?}");
        }
    }

    // The head as it stands is no turn, so the view does not jump at the hit
    #[test]
    fn the_view_does_not_jump_at_the_hit() {
        let standing = turn([0.6, 0.0, 0.8], 25.0);
        assert!(near(fallen_look((123.0, -17.0), -123.0, standing, standing), (123.0, -17.0)));
        assert!(!near(fallen_look((123.0, -17.0), -123.0, turn([1.0, 0.0, 0.0], 60.0), standing), (123.0, -17.0)));
    }

    // Straight up or down there is no heading left in the look: the horizon is the one of heading 0
    #[test]
    fn a_look_straight_up_has_heading_none() {
        for tip in [-90.0, 90.0] {
            let got = fallen_look((90.0, 0.0), -90.0, turn([1.0, 0.0, 0.0], tip), [0.0, 0.0, 0.0, 1.0]);
            assert!(near(got, (0.0, -tip)), "{got:?}");
        }
    }

    #[test]
    fn a_wound_is_red_for_a_tenth_of_a_second() {
        assert_eq!(hit_tint(5.0, Some(5.0)), Some([0.5, 0.0, 0.0]));
        assert_eq!(hit_tint(5.09, Some(5.0)), Some([0.5, 0.0, 0.0]));
        assert_eq!(hit_tint(5.11, Some(5.0)), None);
        assert_eq!(hit_tint(4.9, Some(5.0)), None, "not before it");
        assert_eq!(hit_tint(5.0, None), None);
    }

    #[test]
    fn by_the_older_rules_the_fallen_eye_stays_off_the_floor() {
        assert_eq!(legacy_eye([1.0, 55.0, 2.0], Some(0.0)), [1.0, 55.0, 2.0]);
        assert_eq!(legacy_eye([1.0, 3.0, 2.0], Some(0.0)), [1.0, 10.0, 2.0]);
        assert_eq!(legacy_eye([1.0, 3.0, 2.0], None), [1.0, 3.0, 2.0]);
    }

    #[test]
    fn the_fall_is_over_two_frames_before_its_end() {
        // 62 frames: the 60th is 2 s in
        assert!((fallen_at(10.0, 62.0) - 12.0).abs() < 1e-5);
        assert_eq!(fallen_at(10.0, 1.0), 10.0, "a motion shorter than that is over at once");
        assert_eq!(over_at(10.0, 60.0), 12.0, "all of it");
    }

    #[test]
    fn the_view_darkens_to_a_quarter_over_three_seconds_and_stays() {
        assert_eq!(brightness(1.0, 2.0), 1.0, "not while it falls");
        assert_eq!(brightness(2.0, 2.0), 1.0);
        assert!((brightness(3.5, 2.0) - 0.625).abs() < 1e-6);
        assert!((brightness(5.0, 2.0) - 0.25).abs() < 1e-6);
        assert!((brightness(60.0, 2.0) - 0.25).abs() < 1e-6);
    }

    // The gun stays in the hand through the fall and after it; with the setting off it goes when the fall ends, but not a charge
    // or the binoculars
    #[test]
    fn the_gun_stays_in_a_dead_mans_hand_unless_the_setting_takes_it_when_he_lies() {
        use crate::equipment::{ChargeKind, ItemKind};
        use crate::sim::Held;
        for held in [Held::Gun, Held::Grenade, Held::Gadget(ItemKind::LockpickKit)] {
            assert!(hand_shows(false, true, held) && hand_shows(true, true, held) && hand_shows(false, false, held));
            assert!(!hand_shows(true, false, held), "{held:?}");
        }
        for held in [Held::Gadget(ItemKind::Binoculars), Held::Gadget(ItemKind::Charge(ChargeKind::Breaching)), Held::Gadget(ItemKind::Charge(ChargeKind::Claymore))] {
            assert!(hand_shows(true, false, held), "{held:?}");
        }
    }

    #[test]
    fn every_mouse_input_is_one() {
        for &i in Input::ALL {
            assert_eq!(i.is_mouse(), i.name().starts_with("MOUSE") || i.name().starts_with("MWHEEL"), "{}", i.name());
        }
    }

    #[test]
    fn the_view_and_team_keys_do_not_end_the_wait() {
        let client = |c| Some(Target::Client(c));
        assert!(!ends_the_wait(client(ClientCommand::Night), Input::Num5));
        assert!(!ends_the_wait(client(ClientCommand::Zoom), Input::Z));
        assert!(!ends_the_wait(client(ClientCommand::View), Input::F1));
        assert!(!ends_the_wait(client(ClientCommand::Squad(SquadCommand::TeamNext)), Input::PageDown));
        assert!(!ends_the_wait(client(ClientCommand::Squad(SquadCommand::TeamPrev)), Input::PageUp));
        // The full-screen map and its zoom keep their work, and so do the 3D view's size steps; the
        // map's next member is a key like any other
        use crate::map_view::MapOrder;
        assert!(!ends_the_wait(client(ClientCommand::Map(MapOrder::Toggle)), Input::T));
        assert!(!ends_the_wait(client(ClientCommand::Map(MapOrder::ZoomIn)), Input::RightBracket));
        assert!(!ends_the_wait(client(ClientCommand::Map(MapOrder::ZoomOut)), Input::LeftBracket));
        assert!(!ends_the_wait(Some(Target::ViewSize(crate::viewport::Step::Bigger)), Input::Equals));
        assert!(ends_the_wait(client(ClientCommand::Map(MapOrder::WatchNext)), Input::Backslash));
        // Bound to zoom, any key is left out; no key is left out by itself
        assert!(!ends_the_wait(client(ClientCommand::Zoom), Input::Mouse2));
        assert!(ends_the_wait(Some(Target::Hold(Action::Walk)), Input::LeftShift));
        // A mouse button ends it as a key does (owner's observation of the original, 2026-12-12), but
        // not one bound to what is left out; the wheel does not, whatever it is bound to
        assert!(ends_the_wait(Some(Target::Hold(Action::Attack)), Input::Mouse1));
        assert!(ends_the_wait(Some(Target::Hold(Action::Walk)), Input::Mouse2));
        assert!(ends_the_wait(None, Input::Mouse4));
        assert!(!ends_the_wait(Some(Target::Client(ClientCommand::Zoom)), Input::Mouse1));
        assert!(!ends_the_wait(None, Input::WheelUp));
        assert!(!ends_the_wait(Some(Target::Hold(Action::Attack)), Input::WheelDown));
        // Nor does the pad's stick; its buttons do
        assert!(!ends_the_wait(Some(Target::Hold(Action::Forward)), Input::PadLUp));
        assert!(!ends_the_wait(Some(Target::Hold(Action::MoveLeft)), Input::PadLLeft));
        assert!(ends_the_wait(Some(Target::Client(ClientCommand::Use)), Input::PadA));
        assert!(ends_the_wait(Some(Target::Hold(Action::Attack)), Input::PadRt));
        // Any other key does: a move, a reload, a key bound to nothing
        assert!(ends_the_wait(Some(Target::Hold(Action::Forward)), Input::W));
        assert!(ends_the_wait(client(ClientCommand::Reload), Input::R));
        assert!(ends_the_wait(client(ClientCommand::Squad(SquadCommand::Next)), Input::Tab));
        assert!(ends_the_wait(None, Input::Space));
    }
}
