//! Teams that search do not walk to their houses as one crowd. A team's ways cost more along the
//! ground a team before it in number is walking or is about to walk; and where it takes that
//! ground all the same, it lets the men ahead get clear first. No wait outlasts `WAIT`. All of
//! it is for the open air: in the houses the doorways are already one team's at a time.

use std::collections::HashSet;
use std::sync::Arc;

use super::danger::stretch;
use super::search::CONTACT_BAND;
use crate::sim::nav::Grid;

type V3 = [f32; 3];

/// Men of two teams this near each other walk as one crowd; so do their ways
pub const NEAR: f32 = 300.0;
/// How much of its way a team is taken to be about to walk, and how far apart the points kept
pub const AHEAD: f32 = 2000.0;
pub const EVERY: f32 = 200.0;
/// The longest a team waits for another to get clear, and how long it then waits for none
pub const WAIT: f32 = 8.0;
pub const REST: f32 = 20.0;

/// Where a searching team is and is going
#[derive(Clone, Debug, Default)]
pub struct Road {
    pub team: u32,
    pub men: Vec<V3>,
    /// The leader's way still to walk
    pub way: Vec<V3>,
    /// The sector it is going to
    pub target: Option<usize>,
    /// The team it is waiting for
    pub waits: Option<u32>,
}

/// The roads of every searching team
#[derive(Clone, Debug, Default)]
pub struct Roads {
    roads: Vec<Road>,
}

fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn close(a: V3, b: V3) -> bool {
    flat(a, b) <= NEAR && (a[1] - b[1]).abs() <= CONTACT_BAND
}

/// The points every `EVERY` along `feet` and then `way`, `AHEAD` of it
pub fn about_to(feet: V3, way: impl Iterator<Item = V3>) -> Vec<V3> {
    let (mut points, mut from, mut left, mut walked) = (vec![feet], feet, EVERY, 0.0);
    for to in way {
        let leg = flat(from, to);
        let mut along = left;
        while along <= leg && walked + along <= AHEAD && leg > 0.0 {
            let t = along / leg;
            points.push([0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * t));
            along += EVERY;
        }
        left = along - leg;
        walked += leg;
        from = to;
        if walked >= AHEAD {
            break;
        }
    }
    points
}

impl Roads {
    pub fn put(&mut self, road: Road) {
        self.roads.retain(|r| r.team != road.team);
        self.roads.push(road);
    }

    /// The way team `team` last had
    pub fn way_of(&self, team: u32) -> Option<Vec<V3>> {
        self.roads.iter().find(|r| r.team == team).map(|r| r.way.clone())
    }

    /// Only the roads of the teams in `searching` stay
    pub fn keep(&mut self, searching: &[u32]) {
        self.roads.retain(|r| searching.contains(&r.team));
    }

    pub fn drop_team(&mut self, team: u32) {
        self.roads.retain(|r| r.team != team);
    }

    /// The teams before `team` in number and where each is going: a change asks for a new way
    pub fn before(&self, team: u32) -> Vec<(u32, Option<usize>)> {
        let mut before: Vec<_> = self.roads.iter().filter(|r| r.team < team && !r.way.is_empty()).map(|r| (r.team, r.target)).collect();
        before.sort_unstable();
        before
    }

    /// The places near where those teams are and are about to walk, in the rooms `open` to the sky
    pub fn crowded(&self, grid: &Grid, team: u32, open: &[u32]) -> Arc<HashSet<u32>> {
        Arc::new(self.roads.iter().filter(|r| r.team < team).flat_map(|r| r.men.iter().chain(&r.way))
            .flat_map(|&at| grid.within(at, NEAR, CONTACT_BAND))
            .filter(|&i| open.contains(&grid.room_of(i))).collect())
    }

    /// Whether `from`'s wait goes back to `team`, at first or second hand
    fn waits_for(&self, from: u32, team: u32) -> bool {
        let mut at = from;
        for _ in 0..self.roads.len() {
            match self.roads.iter().find(|r| r.team == at).and_then(|r| r.waits) {
                Some(next) if next == team => return true,
                Some(next) => at = next,
                None => return false,
            }
        }
        false
    }

    /// The team that team `team` lets get clear now, its leader at `feet` with `way` to walk and
    /// its men at `men`: one with a man on the next stretch of the way. Of two on each other's way
    /// the one of the higher number waits, and none waits for a team that waits for it.
    pub fn in_front(&self, team: u32, feet: V3, way: &[V3], men: &[V3]) -> Option<u32> {
        let next = stretch(feet, way.iter().copied());
        self.roads.iter().filter(|r| r.team != team).find(|r| {
            let on_mine = r.men.iter().any(|&m| next.iter().any(|&p| close(m, p)));
            let on_theirs = || {
                let theirs = r.men.first().map_or_else(Vec::new, |&lead| stretch(lead, r.way.iter().copied()));
                men.iter().any(|&m| theirs.iter().any(|&p| close(m, p)))
            };
            on_mine && (r.team < team || !on_theirs()) && !self.waits_for(r.team, team)
        }).map(|r| r.team)
    }
}

/// The wait of a team for one in front, and the rest after it
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Gap {
    since: Option<f32>,
    /// When a team was last in front: a wait broken off for less than `BROKEN` is the same wait
    last: f32,
    rest: f32,
}

/// The longest a wait is broken off and is still the same one, its time still counting
const BROKEN: f32 = 2.0;

impl Gap {
    /// Whether it was standing at the last look
    pub fn standing(&self, now: f32) -> bool {
        self.since.is_some() && now - self.last < crate::sim::TICK * 1.5
    }

    /// Whether the team stands at `now`, `ahead` the team in front if one is and `may` whether it
    /// may wait at all (not under fire, not with a contact)
    pub fn stand(&mut self, ahead: Option<u32>, may: bool, now: f32) -> bool {
        if ahead.is_none() || !may || now < self.rest {
            if now - self.last >= BROKEN {
                self.since = None;
            }
            return false;
        }
        self.last = now;
        if now - *self.since.get_or_insert(now) >= WAIT {
            (self.since, self.rest) = (None, now + REST);
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn road(team: u32, men: &[V3], way: &[V3]) -> Road {
        Road { team, men: men.to_vec(), way: way.to_vec(), ..Road::default() }
    }

    #[test]
    fn a_way_is_kept_as_points_as_far_ahead_as_the_team_is_about_to_walk() {
        let points = about_to([0.0; 3], [[300.0, 0.0, 0.0], [300.0, 0.0, 5000.0]].into_iter());
        assert_eq!(points[1], [EVERY, 0.0, 0.0]);
        assert_eq!(points[2], [300.0, 0.0, 100.0]);
        assert_eq!(points.len(), (AHEAD / EVERY) as usize + 1);
    }

    #[test]
    fn a_team_waits_for_men_on_its_way_and_not_for_men_behind_it() {
        let mut roads = Roads::default();
        roads.put(road(1, &[[500.0, 0.0, 0.0]], &[[2000.0, 0.0, 0.0]]));
        let way = [[2000.0, 0.0, 0.0]];
        // Behind the men of team 1, on the same road
        assert_eq!(roads.in_front(2, [200.0, 0.0, 0.0], &way, &[[200.0, 0.0, 0.0]]), Some(1));
        // Team 1, asked about team 2 behind it, goes on
        roads.put(road(2, &[[200.0, 0.0, 0.0]], &way));
        assert_eq!(roads.in_front(1, [500.0, 0.0, 0.0], &way, &[[500.0, 0.0, 0.0]]), None);
    }

    #[test]
    fn of_two_teams_on_each_others_way_one_waits_and_no_ring_of_waits_is_made() {
        let mut roads = Roads::default();
        let way = [[2000.0, 0.0, 0.0]];
        roads.put(road(1, &[[0.0, 0.0, 50.0]], &way));
        roads.put(road(2, &[[0.0, 0.0, -50.0]], &way));
        assert_eq!(roads.in_front(1, [0.0, 0.0, 50.0], &way, &[[0.0, 0.0, 50.0]]), None);
        assert_eq!(roads.in_front(2, [0.0, 0.0, -50.0], &way, &[[0.0, 0.0, -50.0]]), Some(1));
        // A team that waits for this one is not waited for
        let mut waiting = road(3, &[[300.0, 0.0, 0.0]], &[]);
        waiting.waits = Some(4);
        roads.put(waiting);
        let mut back = road(4, &[[9000.0, 0.0, 0.0]], &[]);
        back.waits = Some(2);
        roads.put(back);
        roads.drop_team(1);
        assert_eq!(roads.in_front(2, [0.0, 0.0, -50.0], &way, &[[0.0, 0.0, -50.0]]), None);
    }

    #[test]
    fn a_wait_ends_and_is_not_taken_up_again_at_once() {
        let mut gap = Gap::default();
        // A team that comes and goes in front does not start the wait's time over
        for k in 0..(WAIT as u32) {
            assert!(gap.stand(Some(1), true, 100.0 + k as f32));
            assert!(!gap.stand(None, true, 100.5 + k as f32));
        }
        assert!(!gap.stand(Some(1), true, 100.0 + WAIT));
        assert!(!gap.stand(Some(1), true, 100.0 + WAIT + 1.0));
        assert!(gap.stand(Some(1), true, 100.0 + WAIT + REST));
        assert!(!gap.stand(Some(1), false, 100.0 + WAIT + REST), "not under fire or with a contact");
    }
}
