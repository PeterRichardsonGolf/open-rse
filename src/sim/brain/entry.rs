//! How a team goes through a doorway: one pure choice from the team's size, the orders' mode and
//! speed, the room's shape, the gear carried and the door. No game state comes in, so each rule
//! is tested on its own.

use super::dominate::FRIEND_NEAR;
use crate::plan::{RoeMode, RoeSpeed};
use crate::sim::tactical::doorway::Side;
use crate::sim::tactical::rooms::{Feed, Traces};

/// A room whose floor is larger than this (units squared, about 25 square metres) is more than
/// a pair can dominate. Ours: the size a two-man entry still covers with each man holding half.
pub const TWO_HOLD_AREA: f32 = 250_000.0;

/// A room whose floor is smaller than this is short: two men fill it. Ours: about 9 square
/// metres, where a third man inside only gets in the way.
pub const SHORT_AREA: f32 = 90_000.0;

/// A door onto a room that runs across it and is shallower than this is a hall, crossed and not
/// entered. Ours: a hall is a corridor's width deep.
pub const HALL_DEEP: f32 = 400.0;

/// How a team takes a room
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Straight in, each man to his spot along a wall
    Dynamic,
    /// A look from the threshold first, then straight in
    ThresholdThenDynamic,
    /// A look from the threshold first, then a shallow entry
    ThresholdThenLimited,
    /// A shallow entry: a step or two in, each man covering his half
    Limited,
    /// A look from the threshold and no entry
    ThresholdOnly,
    /// A hall across the door: crossed, not entered
    Hallway,
}

/// The grenade thrown before the team goes in
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bang {
    None,
    Flash,
    Frag,
}

/// What the team knows of the room behind the door
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomFacts {
    pub feed: Feed,
    pub traces: Traces,
    /// The floor's area
    pub area: f32,
    /// Open ground, with no doorway into it
    pub open: bool,
    /// A hall running across the door (see `HALL_DEEP`)
    pub hall: bool,
    pub hostages_possible: bool,
    /// Terrorists known or heard inside
    pub contacts_inside: bool,
}

impl RoomFacts {
    /// Whether a door onto a room of this feed and depth is a hall across it
    pub fn is_hall(feed: Feed, traces: &Traces) -> bool {
        feed == Feed::CentreFed && traces.deep < HALL_DEEP
    }
}

/// The grenades and tools the team carries
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gear {
    pub flash: bool,
    pub frag: bool,
    pub breach: bool,
}

/// The door as the team stands at it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoorFacts {
    /// The side of the doorway the leaf hangs on, none for a sliding leaf, no door, or leaves on both sides
    pub hinge: Option<Side>,
    /// Whether the leaf swings out to the team's side
    pub swings_toward: bool,
    pub shut: bool,
    pub locked: bool,
}

/// What one man of the team does at the door
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryRole {
    First,
    Second,
    Third,
    Fourth,
    /// Holds the hallway behind the entry
    Hallway,
    /// Stays out
    Hold,
}

/// The choice: how to go in, with what first, and who does what (one role for each man, in the
/// team's order, the human's place included)
#[derive(Clone, Debug, PartialEq)]
pub struct EntryPlan {
    pub family: Family,
    pub bang: Bang,
    /// Open a shut door a crack and look, instead of pushing it wide
    pub crack: bool,
    /// The side of the doorway the first man stacks on
    pub first_side: Side,
    pub roles: Vec<EntryRole>,
    pub call_for_help: bool,
}

/// The team's size at a door: its living AI members, and the human as the second man when he is
/// in this team and within `FRIEND_NEAR` of the door
pub fn team_size(ai_living: usize, human_dist: Option<f32>) -> usize {
    ai_living + usize::from(human_second(human_dist))
}

/// Whether the human counts as the second man: he is in the team and within `FRIEND_NEAR` of the door
pub fn human_second(human_dist: Option<f32>) -> bool {
    human_dist.is_some_and(|d| d <= FRIEND_NEAR)
}

/// The roles of the AI members only: the human is never given a sector, so the second man's
/// place is left out when the human holds it
pub fn ai_roles(plan: &EntryPlan, human_second: bool) -> Vec<EntryRole> {
    // With the human as the only member there is no AI man to give a role to
    if human_second && plan.roles.len() < 2 {
        return Vec::new();
    }
    plan.roles.iter().enumerate().filter(|&(i, _)| !(human_second && i == 1)).map(|(_, r)| *r).collect()
}

fn flip(s: Side) -> Side {
    match s {
        Side::Minus => Side::Plus,
        Side::Plus => Side::Minus,
    }
}

/// Chooses the entry. Read as words:
///
/// - Recon and Escort never enter: a look from the threshold.
/// - A hall across the door is crossed, not entered.
/// - A team of one or two that meets a room larger than two can dominate (`TWO_HOLD_AREA`), or one
///   with terrorists inside and no grenade to throw first, holds at the door and calls for help.
///   A lone operative always calls.
/// - Assault at Blitz goes in dynamically, with a bang if one is carried. A team of two without a
///   bang looks first and enters shallow. At Normal a team of three or four looks, then goes in;
///   a pair looks, then enters shallow. At Cautious a team of two or more enters shallow, one man
///   looks and calls.
/// - Infiltrate looks first at every speed and then goes in (shallow at Normal for a pair, and at
///   Cautious a team of one or two stays at the threshold, marks the room and calls), and throws only a flash.
/// - Hostages possible: never a frag. Terrorists known inside and a grenade allowed: a bang first,
///   whatever the speed.
/// - A short room (`Feed::Short`, or under `SHORT_AREA`) takes two in and the rest hold the hallway.
///   Three men also leave the third at the hallway in a room larger than two can dominate, and in
///   a dynamic entry.
/// - The first man goes away from the hinge of an inward door and toward it for an outward door;
///   with no hinge, to the plus side. In a room fed by a corner he goes to the hidden side, where
///   the room runs on out of sight, whatever the hinge.
///
/// The first four men are First to Fourth in the team's order, any more hold.
pub fn entry_plan(size: usize, roe: RoeMode, speed: RoeSpeed, room: &RoomFacts, gear: &Gear, door: &DoorFacts) -> EntryPlan {
    let silent = roe == RoeMode::SilentEngage;
    let may_bang = matches!(roe, RoeMode::Engage | RoeMode::SilentEngage);
    let bang = if may_bang && (room.contacts_inside || speed == RoeSpeed::Blitz) {
        if gear.frag && !room.hostages_possible && !silent {
            Bang::Frag
        } else if gear.flash {
            Bang::Flash
        } else {
            Bang::None
        }
    } else {
        Bang::None
    };

    let mut family = match roe {
        RoeMode::Recon | RoeMode::Escort => Family::ThresholdOnly,
        _ if room.hall => Family::Hallway,
        RoeMode::Engage => match speed {
            RoeSpeed::Blitz if size >= 3 || (size == 2 && bang != Bang::None) => Family::Dynamic,
            RoeSpeed::Normal if size >= 3 => Family::ThresholdThenDynamic,
            RoeSpeed::Cautious if size >= 2 => Family::Limited,
            _ => Family::ThresholdThenLimited,
        },
        RoeMode::SilentEngage => match (speed, size) {
            (RoeSpeed::Blitz, 2..) | (RoeSpeed::Normal, 3..) => Family::ThresholdThenDynamic,
            (RoeSpeed::Cautious, 1..=2) => Family::ThresholdOnly,
            _ => Family::ThresholdThenLimited,
        },
    };
    if size == 0 {
        family = Family::ThresholdOnly;
    }

    // A pair or a lone man holds at a room too big to dominate, or one with terrorists in it and
    // nothing to throw first. A lone man always calls.
    let hold = size <= 2 && size > 0 && matches!(family, Family::Dynamic | Family::ThresholdThenDynamic | Family::ThresholdThenLimited | Family::Limited)
        && (room.area > TWO_HOLD_AREA || (room.contacts_inside && bang == Bang::None));
    if hold {
        family = Family::ThresholdOnly;
    }
    let call_for_help = hold || (size == 1 && family != Family::Hallway && roe != RoeMode::Recon && roe != RoeMode::Escort);

    let entering = matches!(family, Family::Dynamic | Family::ThresholdThenDynamic | Family::ThresholdThenLimited | Family::Limited);
    // Nothing is thrown into a room nobody goes into
    let bang = if entering { bang } else { Bang::None };
    let short = room.feed == Feed::Short || room.area < SHORT_AREA;
    let roles = (0..size)
        .map(|i| match (hold, entering, i) {
            (true, _, _) => EntryRole::Hold,
            (_, false, 0) => EntryRole::First,
            (_, false, _) => EntryRole::Hold,
            (_, true, 0) => EntryRole::First,
            (_, true, 1) => EntryRole::Second,
            (_, true, _) if short => EntryRole::Hallway,
            (_, true, 2) if size == 3 && (room.area > TWO_HOLD_AREA || family == Family::Dynamic) => EntryRole::Hallway,
            (_, true, 2) => EntryRole::Third,
            (_, true, 3) => EntryRole::Fourth,
            _ => EntryRole::Hold,
        })
        .collect();

    // A door that is shut is opened a crack for the look, unless the team goes in at a rush
    let looks = matches!(family, Family::ThresholdOnly | Family::ThresholdThenDynamic | Family::ThresholdThenLimited);
    let crack = door.shut && !door.locked && looks && (silent || speed != RoeSpeed::Blitz);

    let first_side = match (room.feed, door.hinge) {
        (Feed::CornerFed { hidden }, _) => hidden,
        (_, None) => Side::Plus,
        (_, Some(h)) if door.swings_toward => h,
        (_, Some(h)) => flip(h),
    };
    EntryPlan { family, bang, crack, first_side, roles, call_for_help }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> RoomFacts {
        RoomFacts {
            feed: Feed::CentreFed,
            traces: Traces { minus: 300.0, plus: 300.0, deep: 600.0 },
            area: 180_000.0,
            open: false,
            hall: false,
            hostages_possible: false,
            contacts_inside: false,
        }
    }

    fn gear() -> Gear {
        Gear { flash: true, frag: true, breach: false }
    }

    fn door() -> DoorFacts {
        DoorFacts { hinge: Some(Side::Minus), swings_toward: false, shut: false, locked: false }
    }

    fn plan(size: usize, roe: RoeMode, speed: RoeSpeed, r: &RoomFacts, g: &Gear) -> EntryPlan {
        entry_plan(size, roe, speed, r, g, &door())
    }

    // Assault is RoeMode::Engage, infiltrate is RoeMode::SilentEngage.

    #[test]
    fn assault_blitz_four_goes_dynamic_with_a_frag_when_no_hostages() {
        let p = plan(4, RoeMode::Engage, RoeSpeed::Blitz, &room(), &gear());
        assert_eq!((p.family, p.bang, p.call_for_help), (Family::Dynamic, Bang::Frag, false));
        assert_eq!(p.roles, vec![EntryRole::First, EntryRole::Second, EntryRole::Third, EntryRole::Fourth]);
    }

    #[test]
    fn assault_blitz_with_hostages_uses_a_flash() {
        let r = RoomFacts { hostages_possible: true, ..room() };
        let p = plan(4, RoeMode::Engage, RoeSpeed::Blitz, &r, &gear());
        assert_eq!((p.family, p.bang), (Family::Dynamic, Bang::Flash));
        let none = Gear { flash: false, ..gear() };
        assert_eq!(plan(4, RoeMode::Engage, RoeSpeed::Blitz, &r, &none).bang, Bang::None);
    }

    #[test]
    fn assault_normal_four_looks_first_then_goes_dynamic() {
        let p = plan(4, RoeMode::Engage, RoeSpeed::Normal, &room(), &gear());
        assert_eq!((p.family, p.bang), (Family::ThresholdThenDynamic, Bang::None));
    }

    #[test]
    fn assault_normal_two_looks_then_enters_shallow() {
        let p = plan(2, RoeMode::Engage, RoeSpeed::Normal, &room(), &gear());
        assert_eq!(p.family, Family::ThresholdThenLimited);
        assert!(!p.call_for_help);
    }

    #[test]
    fn assault_cautious_four_enters_shallow() {
        let p = plan(4, RoeMode::Engage, RoeSpeed::Cautious, &room(), &gear());
        assert_eq!((p.family, p.bang), (Family::Limited, Bang::None));
    }

    #[test]
    fn a_lone_operative_looks_and_calls() {
        for speed in [RoeSpeed::Blitz, RoeSpeed::Normal, RoeSpeed::Cautious] {
            let p = plan(1, RoeMode::Engage, speed, &room(), &gear());
            assert_eq!(p.family, Family::ThresholdThenLimited, "{speed:?}");
            assert!(p.call_for_help, "{speed:?}");
            assert_eq!(p.roles, vec![EntryRole::First]);
        }
    }

    #[test]
    fn infiltrate_never_frags() {
        // The flash is thrown at Blitz; the frag stays in the pouch even with terrorists inside
        let p = plan(4, RoeMode::SilentEngage, RoeSpeed::Blitz, &room(), &gear());
        assert_eq!((p.family, p.bang), (Family::ThresholdThenDynamic, Bang::Flash));
        let r = RoomFacts { contacts_inside: true, ..room() };
        for speed in [RoeSpeed::Blitz, RoeSpeed::Normal, RoeSpeed::Cautious] {
            assert_ne!(plan(4, RoeMode::SilentEngage, speed, &r, &gear()).bang, Bang::Frag, "{speed:?}");
        }
        let only_frag = Gear { flash: false, ..gear() };
        assert_eq!(plan(4, RoeMode::SilentEngage, RoeSpeed::Blitz, &r, &only_frag).bang, Bang::None);
    }

    #[test]
    fn recon_never_enters() {
        for speed in [RoeSpeed::Blitz, RoeSpeed::Normal, RoeSpeed::Cautious] {
            let p = plan(4, RoeMode::Recon, speed, &room(), &gear());
            assert_eq!((p.family, p.bang), (Family::ThresholdOnly, Bang::None), "{speed:?}");
        }
    }

    #[test]
    fn escort_never_enters() {
        for speed in [RoeSpeed::Blitz, RoeSpeed::Normal, RoeSpeed::Cautious] {
            let p = plan(4, RoeMode::Escort, speed, &room(), &gear());
            assert_eq!((p.family, p.bang), (Family::ThresholdOnly, Bang::None), "{speed:?}");
        }
    }

    #[test]
    fn terrorists_inside_get_a_bang_at_any_speed() {
        let r = RoomFacts { contacts_inside: true, ..room() };
        assert_eq!(plan(4, RoeMode::Engage, RoeSpeed::Normal, &r, &gear()).bang, Bang::Frag);
        assert_eq!(plan(4, RoeMode::Engage, RoeSpeed::Cautious, &r, &gear()).bang, Bang::Frag);
        let h = RoomFacts { hostages_possible: true, ..r };
        assert_eq!(plan(4, RoeMode::Engage, RoeSpeed::Normal, &h, &gear()).bang, Bang::Flash);
    }

    #[test]
    fn a_pair_holds_and_calls_at_a_big_room() {
        let r = RoomFacts { area: TWO_HOLD_AREA + 1.0, ..room() };
        let p = plan(2, RoeMode::Engage, RoeSpeed::Normal, &r, &gear());
        assert!(p.call_for_help);
        assert_eq!((p.family, p.roles), (Family::ThresholdOnly, vec![EntryRole::Hold, EntryRole::Hold]));
        // Four can dominate it
        let p = plan(4, RoeMode::Engage, RoeSpeed::Normal, &r, &gear());
        assert!(!p.call_for_help);
        assert_eq!(p.family, Family::ThresholdThenDynamic);
    }

    #[test]
    fn a_short_room_takes_two_and_the_rest_hold_the_hallway() {
        let r = RoomFacts { feed: Feed::Short, area: 50_000.0, ..room() };
        let p = plan(4, RoeMode::Engage, RoeSpeed::Normal, &r, &gear());
        assert_eq!(p.roles, vec![EntryRole::First, EntryRole::Second, EntryRole::Hallway, EntryRole::Hallway]);
        let small = RoomFacts { area: SHORT_AREA - 1.0, ..room() };
        let p = plan(3, RoeMode::Engage, RoeSpeed::Blitz, &small, &gear());
        assert_eq!(p.roles, vec![EntryRole::First, EntryRole::Second, EntryRole::Hallway]);
    }

    #[test]
    fn a_hall_across_the_door_is_crossed_not_entered() {
        let t = Traces { minus: 500.0, plus: 500.0, deep: 200.0 };
        assert!(RoomFacts::is_hall(Feed::CentreFed, &t));
        assert!(!RoomFacts::is_hall(Feed::Corridor, &t));
        assert!(!RoomFacts::is_hall(Feed::CentreFed, &Traces { deep: HALL_DEEP, ..t }));
        let r = RoomFacts { traces: t, hall: true, ..room() };
        let p = plan(4, RoeMode::Engage, RoeSpeed::Blitz, &r, &gear());
        assert_eq!((p.family, p.bang), (Family::Hallway, Bang::None));
    }

    #[test]
    fn the_first_man_goes_away_from_the_hinge_of_an_inward_door_and_toward_an_outward_ones() {
        let side = |hinge, toward| {
            let d = DoorFacts { hinge, swings_toward: toward, shut: false, locked: false };
            entry_plan(4, RoeMode::Engage, RoeSpeed::Normal, &room(), &gear(), &d).first_side
        };
        assert_eq!(side(Some(Side::Minus), false), Side::Plus);
        assert_eq!(side(Some(Side::Plus), false), Side::Minus);
        assert_eq!(side(Some(Side::Minus), true), Side::Minus);
        assert_eq!(side(Some(Side::Plus), true), Side::Plus);
    }

    #[test]
    fn the_player_counts_as_the_second_man_but_holds_no_sector() {
        assert_eq!(team_size(1, Some(FRIEND_NEAR - 1.0)), 2);
        assert_eq!(team_size(1, Some(FRIEND_NEAR + 1.0)), 1);
        assert_eq!(team_size(3, None), 3);
        let p = plan(team_size(2, Some(100.0)), RoeMode::Engage, RoeSpeed::Normal, &room(), &gear());
        assert_eq!(p.roles.len(), 3);
        assert_eq!(ai_roles(&p, true), vec![EntryRole::First, EntryRole::Third]);
        assert_eq!(ai_roles(&p, false), p.roles);
    }

    #[test]
    fn a_lone_infiltrator_at_cautious_looks_and_calls_without_going_in() {
        let p = plan(1, RoeMode::SilentEngage, RoeSpeed::Cautious, &room(), &gear());
        assert_eq!((p.family, p.call_for_help), (Family::ThresholdOnly, true));
        assert_eq!(plan(2, RoeMode::SilentEngage, RoeSpeed::Cautious, &room(), &gear()).family, Family::ThresholdOnly);
    }

    #[test]
    fn a_pair_holds_at_terrorists_it_cannot_bang() {
        let r = RoomFacts { contacts_inside: true, ..room() };
        let none = Gear { flash: false, frag: false, breach: false };
        let p = plan(2, RoeMode::Engage, RoeSpeed::Normal, &r, &none);
        assert_eq!((p.family, p.call_for_help), (Family::ThresholdOnly, true));
        // With a bang to throw they go in
        assert!(!plan(2, RoeMode::Engage, RoeSpeed::Normal, &r, &gear()).call_for_help);
    }

    #[test]
    fn three_in_a_dynamic_entry_leave_the_third_at_the_hallway() {
        let p = plan(3, RoeMode::Engage, RoeSpeed::Blitz, &room(), &gear());
        assert_eq!(p.family, Family::Dynamic);
        assert_eq!(p.roles, vec![EntryRole::First, EntryRole::Second, EntryRole::Hallway]);
        let p = plan(3, RoeMode::Engage, RoeSpeed::Normal, &room(), &gear());
        assert_eq!(p.roles, vec![EntryRole::First, EntryRole::Second, EntryRole::Third]);
    }

    #[test]
    fn a_corner_fed_room_sends_the_first_man_to_its_hidden_side_whatever_the_hinge() {
        for hidden in [Side::Minus, Side::Plus] {
            let r = RoomFacts { feed: Feed::CornerFed { hidden }, ..room() };
            for hinge in [Some(Side::Minus), Some(Side::Plus), None] {
                for swings_toward in [false, true] {
                    let d = DoorFacts { hinge, swings_toward, shut: false, locked: false };
                    assert_eq!(entry_plan(4, RoeMode::Engage, RoeSpeed::Normal, &r, &gear(), &d).first_side, hidden, "{hinge:?} {swings_toward}");
                }
            }
        }
    }

    #[test]
    fn a_door_with_no_hinge_sends_the_first_man_to_the_plus_side() {
        let d = DoorFacts { hinge: None, swings_toward: false, shut: false, locked: false };
        assert_eq!(entry_plan(4, RoeMode::Engage, RoeSpeed::Normal, &room(), &gear(), &d).first_side, Side::Plus);
    }

    #[test]
    fn a_human_alone_leaves_no_role_for_the_ai() {
        let p = plan(1, RoeMode::Engage, RoeSpeed::Normal, &room(), &gear());
        assert_eq!(ai_roles(&p, true), Vec::<EntryRole>::new());
    }

    #[test]
    fn a_shut_door_is_cracked_when_the_team_looks_first() {
        let shut = DoorFacts { shut: true, ..door() };
        let p = entry_plan(4, RoeMode::Engage, RoeSpeed::Normal, &room(), &gear(), &shut);
        assert!(p.crack);
        let p = entry_plan(4, RoeMode::Engage, RoeSpeed::Blitz, &room(), &gear(), &shut);
        assert!(!p.crack);
        assert!(!plan(4, RoeMode::Engage, RoeSpeed::Normal, &room(), &gear()).crack);
    }
}
