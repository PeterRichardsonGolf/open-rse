//! How a man of the original's AI fights on the move (`Sim::fight_on_the_move`): what he does at the sight of an enemy,
//! when he walks at him, at what pace, and which way he faces as he walks

use super::original_ai::{Mode, Pace};
use super::V3;

/// From this far in all three axes he walks at the man he fights
pub const WALK_FROM: f32 = 500.0;
/// Nearer than this he stands; between the two he goes on only if he walked in the last think
pub const STAND_WITHIN: f32 = 200.0;
/// The longest a run to cover lasts, seconds
pub const COVER_RUN: f32 = 10.0;
/// The cosine from which the man aimed at counts as straight ahead of the way or straight behind it
const AHEAD: f32 = 0.95;
/// How far off the way the middle of the diagonal band is, radians, and half its width in cosine
const DIAGONAL: f32 = std::f32::consts::PI * 0.15;
const BAND: f32 = 0.05;

/// What a man does this think with an enemy in sight
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Walks at him
    At,
    /// Goes on with the way he is on, and fires from it
    Walk,
    /// Stands, turns and fires
    Stand,
}

/// What a calm or patrolling terrorist does at the sight of an enemy
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtSight {
    /// Goes for him: walks at him and fires
    Engage,
    /// His plan or patrol goes on
    KeepOn,
    /// Takes cover from him, himself
    Cover,
    /// Takes cover from him, and his team's first sends the whole team
    TeamCover,
}

/// What a terrorist of a team of `mode` at speed `pace` does at the sight of an enemy, with a step of its plan left or
/// not; `patrolling`, with the man in one of the team's zones (`in_zone`) or not
pub fn at_sight(mode: Mode, pace: Pace, step_left: bool, patrolling: bool, in_zone: bool) -> AtSight {
    let cautious = pace == Pace::Cautious;
    if patrolling {
        return match mode {
            Mode::Investigate if in_zone => AtSight::Engage,
            Mode::Investigate => AtSight::KeepOn,
            Mode::Advance if !cautious && step_left => AtSight::KeepOn,
            _ => AtSight::TeamCover,
        };
    }
    match mode {
        Mode::Investigate if cautious => AtSight::Cover,
        Mode::Advance if cautious => AtSight::Cover,
        Mode::Advance if step_left => AtSight::KeepOn,
        _ => AtSight::Engage,
    }
}

/// Whether a man `dist` from the one he fights walks at him, `walking` if he did in the last think
pub fn walks_at(dist: f32, walking: bool) -> bool {
    dist >= WALK_FROM || (walking && dist >= STAND_WITHIN)
}

/// Which way a walking body steps, of the way it faces
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stride {
    #[default]
    Forward,
    Side,
    Back,
}

/// Which way a man walking toward `way` faces and steps while he aims at a man toward `aim` (both yaws, degrees): the
/// way's yaw unless the man is nearly ahead or behind, square to it, or a little off it
pub fn walk_facing(way: f32, aim: f32) -> (f32, Stride) {
    let wrap = |a: f32| (a + 540.0).rem_euclid(360.0) - 180.0;
    let off = wrap(aim - way);
    let c = off.to_radians().cos();
    let (yaw, stride) = if c >= AHEAD {
        (way, Stride::Forward)
    } else if c <= -AHEAD {
        (way + 180.0, Stride::Back)
    } else if (c.abs() - DIAGONAL.cos()).abs() <= BAND {
        let (base, stride) = if c > 0.0 { (way, Stride::Forward) } else { (way + 180.0, Stride::Back) };
        (base + DIAGONAL.to_degrees().copysign(wrap(aim - base)), stride)
    } else if c.abs() < BAND {
        (way + 90.0f32.copysign(off), Stride::Side)
    } else {
        (way, Stride::Forward)
    };
    (yaw.rem_euclid(360.0), stride)
}

impl super::Sim {
    /// Whether a man with his feet at `feet` may walk straight at one at `at`: there is floor a body's radius ahead no
    /// more than a step up or down, and no wall strip of his area stands across the line to him. The floor is looked for
    /// in one area only, the one past the first link on the whole line to the enemy, else his own: at an enemy in another
    /// area, further from the link than the radius, he stands. A level without areas has the floor under the point
    pub(crate) fn way_to_enemy(&self, feet: V3, at: V3) -> bool {
        let (dx, dz) = (at[0] - feet[0], at[2] - feet[2]);
        let len = dx.hypot(dz);
        if len < 1e-3 {
            return false;
        }
        let r = self.world.params().radius;
        let (x, z) = (feet[0] + dx / len * r, feet[2] + dz / len * r);
        let floor = match self.sht.as_ref().and_then(|s| Some((s, s.area_of(feet)?))) {
            Some((s, own)) => s.top_floor(s.step_area(own, feet, at), x, z),
            None => self.world.ground_at(x, z, feet[1] + super::sweep::STEP),
        };
        floor.is_some_and(|y| (y - feet[1]).abs() <= super::sweep::STEP) && !self.sht.as_ref().is_some_and(|s| super::sweep::strip_across(s, feet, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::original_ai::{Mode, Pace};

    // By the team's mode and speed, with no patrol under way: (cautious, step left) then (cautious, none), then at Normal
    // and Blitz with a step left and with none
    #[test]
    fn what_a_man_does_at_the_sight_of_an_enemy_goes_by_mode_speed_and_the_plan() {
        use AtSight::{Cover, Engage, KeepOn, TeamCover};
        let calm = |mode, pace, left| at_sight(mode, pace, left, false, false);
        for pace in [Pace::Normal, Pace::Blitz] {
            for left in [true, false] {
                assert_eq!(calm(Mode::Investigate, pace, left), Engage);
                assert_eq!(calm(Mode::Defend, pace, left), Engage);
                assert_eq!(calm(Mode::TerroristEscort, pace, left), Engage);
            }
            assert_eq!((calm(Mode::Advance, pace, true), calm(Mode::Advance, pace, false)), (KeepOn, Engage));
        }
        for left in [true, false] {
            assert_eq!(calm(Mode::Investigate, Pace::Cautious, left), Cover);
            assert_eq!(calm(Mode::Advance, Pace::Cautious, left), Cover);
            assert_eq!(calm(Mode::Defend, Pace::Cautious, left), Engage);
        }
        // On patrol
        let patrol = |mode, pace, left, inside| at_sight(mode, pace, left, true, inside);
        assert_eq!((patrol(Mode::Investigate, Pace::Normal, true, true), patrol(Mode::Investigate, Pace::Normal, true, false)), (Engage, KeepOn));
        assert_eq!(patrol(Mode::Defend, Pace::Normal, true, true), TeamCover);
        assert_eq!(patrol(Mode::Advance, Pace::Blitz, true, true), KeepOn);
        assert_eq!(patrol(Mode::Advance, Pace::Normal, false, true), TeamCover);
        assert_eq!(patrol(Mode::Advance, Pace::Cautious, true, true), TeamCover);
        assert_eq!(patrol(Mode::TerroristEscort, Pace::Normal, true, true), TeamCover);
    }

    #[test]
    fn he_walks_from_500_and_goes_on_walking_down_to_200() {
        assert!(!walks_at(199.0, true));
        assert!(walks_at(200.0, true) && !walks_at(200.0, false));
        assert!(walks_at(499.0, true) && !walks_at(499.0, false));
        assert!(walks_at(500.0, false));
    }

    // Walking north (yaw 0) with the man he aims at `a` degrees off the way
    #[test]
    fn the_body_faces_by_the_bands_between_the_way_and_the_man_aimed_at() {
        let near = |a: f32, want: f32| {
            let got = walk_facing(0.0, a).0;
            assert!(((got - want + 540.0).rem_euclid(360.0) - 180.0).abs() < 1e-3, "{a}: {got}, not {want}");
        };
        // Ahead he faces the way, behind he backs toward him
        use Stride::{Back, Forward, Side};
        for (a, step) in [(0.0, Forward), (170.0, Back), (88.0, Side), (25.0, Forward), (155.0, Back), (60.0, Forward)] {
            assert_eq!(walk_facing(0.0, a).1, step, "{a}");
        }
        near(0.0, 0.0);
        near(18.0, 0.0);
        near(170.0, 180.0);
        // Square to the way he faces him square on and side steps
        near(88.0, 90.0);
        near(-92.0, 270.0);
        // Between: 27 degrees off the way toward him, forward or backward
        near(25.0, 27.0);
        near(-25.0, 333.0);
        near(155.0, 153.0);
        near(-155.0, 207.0);
        // Any other angle: the way
        for a in [19.0, 40.0, 60.0, 80.0, 100.0, 140.0, 161.0] {
            near(a, 0.0);
        }
    }
}
