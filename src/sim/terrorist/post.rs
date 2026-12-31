//! A terrorist's post, Defend, Cover and Snipe (`Sim::terrorist_posts`): the leader walks to it, and once his men have
//! closed up he hands each his spot and what he does there. The spots, the looks and a sniper's scan are the operatives'
//! (`squad::team`). It goes with the team following its leader (`Sim::team_follow`).

use super::*;
use crate::net::bot::angle_between;
use crate::sim::squad::team::{floor_of, post_spot, post_way_clear, snipe_list, snipe_scan_point, snipe_spot, spot_floor, SnipeHand, SNIPE_GUARD_GLANCE, SNIPE_PLACED, SNIPE_SCAN_WAIT, SNIPE_TURN_TOL};

/// How sure and how fresh a threat must be for a man at his post to look its way
const POST_THREAT: u8 = 3;
const POST_THREAT_FRESH: f32 = 2.5;
/// When a lone defender turns about, seconds: the first time, then each time after
const LONE_TURN_FIRST: (f32, f32) = (3.0, 7.0);
const LONE_TURN_EVERY: (f32, f32) = (3.0, 8.0);

/// What a man does at the post he was handed
#[derive(Clone, Debug)]
pub struct Post {
    /// The plan and the step it is of
    key: (Option<usize>, usize),
    /// Where he stands
    pub(crate) spot: V3,
    /// The way he looks (x, z); a sniper who shoots looks about `aim` instead
    look: [f32; 2],
    aim: Option<V3>,
    /// A Snipe's place, which he goes back to if he is moved off it
    snipe: bool,
    /// The men who take their places before him
    after: Vec<usize>,
    /// A lone defender, and when he next turns about
    lone: bool,
    turn_at: Option<f32>,
    /// A shooter's scan: its phase (-1 before he has turned to the aim) and when it ends
    phase: i8,
    scan_next: f32,
}

/// Whether he is near enough across to a place at a post to count as there
pub(super) fn placed(feet: V3, spot: V3) -> bool {
    (feet[0] - spot[0]).hypot(feet[2] - spot[2]) <= SNIPE_PLACED
}

impl Mind {
    /// A man with no plan, for a test
    #[cfg(test)]
    pub(crate) fn test_new() -> Mind {
        Mind::new(Alertness::Bored, 0.25, 0.3, 1000.0, crate::sim::aim::MP5K, 30, 3)
    }

    /// He gives up, for a test
    #[cfg(test)]
    pub(crate) fn test_give_up(&mut self) {
        self.spent = Some(Spent::Surrendered);
    }

    /// A sniper's post at `spot`, held, for a test of what keeps him on it
    #[cfg(test)]
    pub(crate) fn test_snipe_post(&mut self, spot: V3) {
        let post = Post { key: (self.active, self.step), spot, look: [1.0, 0.0], aim: None, snipe: true, after: Vec::new(), lone: false, turn_at: None, phase: -1, scan_next: 0.0 };
        (self.posts_rule, self.covering, self.post) = (true, true, Some(post));
    }

    /// Whether he counts as at his post, standing at `feet`, and holds it
    #[cfg(test)]
    pub(crate) fn test_at_post(&self, feet: V3) -> bool {
        self.covering && self.post().is_some_and(|p| placed(feet, p.spot))
    }

    /// The post he was handed, while his plan is on its step
    pub(crate) fn post(&self) -> Option<&Post> {
        self.post.as_ref().filter(|p| p.key == (self.active, self.step))
    }

    /// Whether he holds the post of his step, standing
    pub(super) fn holds_post(&self) -> bool {
        self.posts_rule && self.covering && self.path.is_empty() && matches!(self.route().get(self.step), Some(Step::Defend(_) | Step::Cover { .. } | Step::Snipe { .. }))
    }

    /// No way to his place at a post: he holds it where he stands, and that is his place from then on
    pub(super) fn hold_here(&mut self, feet: V3) {
        self.covering = true;
        if let Some(post) = self.post.as_mut() {
            post.spot = feet;
        }
    }

    /// Takes the post handed to him: he walks to its spot unless he stands on it
    pub(super) fn take_post(&mut self, post: Option<Post>, feet: V3) {
        let mut post = post;
        let stays = self.stays == Some((self.active, self.step));
        if let Some(p) = post.as_mut().filter(|_| stays) {
            p.spot = feet;
        }
        self.covering = stays || post.as_ref().is_some_and(|p| placed(feet, p.spot));
        (self.post, self.glance_at) = (post, None);
    }
}

impl crate::sim::Sim {
    /// The post of the leader's step handed out to the `file` of his team: each man and what he does
    pub(super) fn post_hand_out(&self, mind: &Mind, file: &[usize]) -> Vec<(usize, Post)> {
        let (at, watch, defend, snipe) = match mind.route().get(mind.step) {
            Some(Step::Defend(at)) => (*at, None, true, false),
            Some(Step::Cover { watch, at }) => (*at, Some(*watch), false, false),
            Some(Step::Snipe { watch, at }) => (*at, Some(*watch), false, true),
            _ => return Vec::new(),
        };
        let base = floor_of(self, at).unwrap_or(at);
        // The way of the post: to the place watched, or as the leader looks now
        let (sin, cos) = self.npcs[file[0]].yaw.to_radians().sin_cos();
        let d = watch.map(|w| [w[0] - at[0], w[2] - at[2]]).filter(|d| d[0].hypot(d[1]) > 1e-4).map_or([sin, cos], |d| {
            let len = d[0].hypot(d[1]);
            [d[0] / len, d[1] / len]
        });
        // A spot he can stand on and go straight to from the post
        let spot = |xz: [f32; 2]| spot_floor(self, [xz[0], base[1], xz[1]]).filter(|&s| post_way_clear(self, base, s, 0.9 * crate::sim::sweep::RADIUS));
        let post = |spot: V3, look: [f32; 2]| Post { key: (mind.active, mind.step), spot, look, aim: None, snipe, after: Vec::new(), lone: file.len() == 1 && defend, turn_at: None, phase: -1, scan_next: 0.0 };
        if !snipe {
            return file.iter().enumerate().map(|(k, &i)| {
                let (xz, look) = post_spot(base, d, k, file.len(), defend, k == 0);
                let to = if k == 0 { base } else { spot(xz).unwrap_or_else(|| self.feet_of(i)) };
                (i, post(to, look))
            }).collect();
        }
        let hands: Vec<SnipeHand> = file.iter().enumerate().map(|(k, &i)| {
            let m = self.npcs[i].mind.as_ref().filter(|_| k > 0).unwrap_or(mind);
            SnipeHand { slot: k, primary: Some((m.ammo + m.magazines > 0, m.sniper_gun)), secondary: m.sidearm.is_some(), skill: m.sniper_skill.round() as i32 }
        }).collect();
        let list = snipe_list(&hands);
        list.iter().enumerate().map(|(n, &(k, shooter))| {
            let i = file[k];
            let xz = snipe_spot(base, d, n, shooter, k == 0);
            // With no way to his spot he takes the place of the man before him
            let to = if n == 0 && k == 0 { base } else { spot(xz).unwrap_or_else(|| self.feet_of(file[k.saturating_sub(1)])) };
            let aim = if shooter { watch } else { None };
            (i, Post { aim, after: list[..n].iter().map(|&(k, _)| file[k]).collect(), ..post(to, [-d[0], -d[1]]) })
        }).collect()
    }

    /// Whether a man waits for those before him to be in their places
    pub(super) fn post_waits(&self, mind: &Mind) -> bool {
        mind.post().is_some_and(|p| p.after.iter().any(|&k| {
            let n = &self.npcs[k];
            !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| !m.surrendered() && !(m.covering && m.post.is_some()))
        }))
    }

    /// The way a man at his post turns to
    pub(super) fn post_yaw(&self, mind: &Mind, feet: V3) -> Option<f32> {
        let post = mind.post()?;
        let way = match post.aim {
            Some(aim) => {
                let eye = [feet[0], feet[1] + self.world.params().eye_height, feet[2]];
                let at = snipe_scan_point(eye, aim, post.phase, false);
                [at[0] - feet[0], at[2] - feet[2]]
            }
            None => post.look,
        };
        Some(way[0].atan2(way[1]).to_degrees())
    }

    /// A man at his post with nobody to fight: a sniper who shoots scans about his aim, the others look around, and a
    /// lone defender turns about
    pub(super) fn post_tick(&mut self, i: usize, mind: &mut Mind) {
        let Some(mut post) = mind.post().cloned() else { return };
        let now = self.time;
        if post.snipe && !placed(self.feet_of(i), post.spot) {
            mind.covering = false;
            return;
        }
        if post.aim.is_some() {
            if post.phase < 0 {
                let want = self.post_yaw(mind, self.feet_of(i)).unwrap_or(self.npcs[i].yaw);
                if angle_between(self.npcs[i].yaw, want).abs() < SNIPE_TURN_TOL {
                    (post.phase, post.scan_next) = (0, now + self.reaction_between(SNIPE_SCAN_WAIT));
                }
            } else if now >= post.scan_next {
                (post.phase, post.scan_next) = (if post.phase >= 9 { 0 } else { post.phase + 1 }, now + self.reaction_between(SNIPE_SCAN_WAIT));
            }
        } else {
            self.glance(i, mind, SNIPE_GUARD_GLANCE, SNIPE_GUARD_GLANCE);
            if post.lone {
                match post.turn_at {
                    None => post.turn_at = Some(now + self.reaction_between(LONE_TURN_FIRST)),
                    Some(at) if now >= at && !self.gesturing(i, now) => {
                        post.look = [-post.look[0], -post.look[1]];
                        post.turn_at = Some(now + self.reaction_between(LONE_TURN_EVERY));
                    }
                    Some(_) => {}
                }
            }
        }
        mind.post = Some(post);
    }

    /// The only thing a man at his post does about what he has heard or seen before: one look toward a sure, fresh threat
    pub(super) fn post_looks(&self, mind: &mut Mind, k: usize, sitting: bool) {
        let slot = mind.known[k];
        if slot.level == POST_THREAT && self.time - slot.since < POST_THREAT_FRESH && self.time > mind.look_pause_until && !sitting {
            push_heard(mind, HeardStep::Look { at: slot.at, stamp: self.time, life: original_ai::LOOK_SHORT, delay: None, looked: false });
        }
    }
}
