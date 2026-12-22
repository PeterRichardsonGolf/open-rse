//! What the player's own view does when their operative is hurt and when it falls, as the
//! original's does it.
//!
//! - Every wound turns the 3D view red for a tenth of a second: the picture is multiplied by
//!   (0.5, 0, 0), so the red is halved and the green and blue go.
//! - Fallen, the eye is the head of the body as its death motion plays, so the view goes down
//!   with it to the floor.
//! - When the fall is within 2 frames of its end the view starts to darken: over 3 seconds its
//!   brightness goes from 1 down to a quarter, in a straight line, and stays there.
//! - The next living member of the team takes over only then, at a key: any keyboard key but
//!   those bound to what changes the view or the team (night vision, the sniper mode, the camera
//!   view, the 3D view's size, the full-screen map and its zoom, the previous or next team), which
//!   keep their own work. With no one of the team up,
//!   the next team's leader takes over, as the team keys do. (Ours: a pad's buttons count as
//!   keys too; the original has no pad.)
//!
//! The HUD is not darkened or tinted.

use crate::binds::Input;
use crate::blood::FRAMES_BEFORE_END;
use crate::console::{ClientCommand, Target};
use crate::map_view::MapOrder;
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

/// When a fall that began at `start` with a death motion `frames` long (at 30 a second) counts as
/// finished: 2 frames before its end, as a body's pool of blood starts (see blood.rs)
pub fn fallen_at(start: f32, frames: f32) -> f32 {
    start + (frames - FRAMES_BEFORE_END).max(0.0) / 30.0
}

/// How bright the view is `now`, for a body that finished falling at `fallen` (1 before that)
pub fn brightness(now: f32, fallen: f32) -> f32 {
    1.0 - DIM_DEPTH * ((now - fallen) / DIM_SECONDS).clamp(0.0, 1.0)
}

/// Whether a key pressed `now` takes over the next one of the team, the body having finished
/// falling at `fallen`: a key pressed before then does nothing
pub fn takes_over(now: f32, fallen: f32, key: bool) -> bool {
    key && now >= fallen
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binds::Action;

    #[test]
    fn a_wound_is_red_for_a_tenth_of_a_second() {
        assert_eq!(hit_tint(5.0, Some(5.0)), Some([0.5, 0.0, 0.0]));
        assert_eq!(hit_tint(5.09, Some(5.0)), Some([0.5, 0.0, 0.0]));
        assert_eq!(hit_tint(5.11, Some(5.0)), None);
        assert_eq!(hit_tint(4.9, Some(5.0)), None, "not before it");
        assert_eq!(hit_tint(5.0, None), None);
    }

    #[test]
    fn the_fall_is_over_two_frames_before_its_end() {
        // 62 frames: the 60th is 2 s in
        assert!((fallen_at(10.0, 62.0) - 12.0).abs() < 1e-5);
        assert_eq!(fallen_at(10.0, 1.0), 10.0, "a motion shorter than that is over at once");
    }

    #[test]
    fn the_view_darkens_to_a_quarter_over_three_seconds_and_stays() {
        assert_eq!(brightness(1.0, 2.0), 1.0, "not while it falls");
        assert_eq!(brightness(2.0, 2.0), 1.0);
        assert!((brightness(3.5, 2.0) - 0.625).abs() < 1e-6);
        assert!((brightness(5.0, 2.0) - 0.25).abs() < 1e-6);
        assert!((brightness(60.0, 2.0) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn a_key_takes_over_only_once_the_body_is_down() {
        assert!(!takes_over(1.9, 2.0, true), "a key while it falls does nothing");
        assert!(takes_over(2.0, 2.0, true));
        assert!(!takes_over(9.0, 2.0, false), "nothing happens without a key");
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
