//! A terrorist team that follows its leader (`Sim::team_follow`): only the first man of the file has the team's plan, and
//! each later man walks behind the one right in front of him by the operatives' follow step (`squad::follow`). A man who
//! is dead or has given up is out of the file, and the man behind the leader takes the rest of his plan.

use super::*;
use crate::plan::RoeSpeed;
use crate::sim::squad::follow::{self, Man};
use crate::sim::squad::team::{CAUTIOUS_REGROUP, REGROUP_LOOK_EVERY, REGROUP_LOOK_FIRST};

/// The mark on a man's walk that it is his follow step's (`Mind::errand`), not a step of a plan
pub(super) const FOLLOWING: usize = usize::MAX;
/// How often a follower who stands looks about, seconds
const FOLLOW_GLANCE: (f32, f32) = (10.0, 40.0);
/// The follow level of a terrorist team, by any of its modes
const LEVEL: u8 = 1;
/// How near across a man counts as gathered to the one in front of him, or to his spot beside him
const GATHERED: f32 = 120.0;

fn across(a: V3, b: V3) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// Whether a step holds a post
fn is_post(step: Option<&Step>) -> bool {
    matches!(step, Some(Step::Defend(_) | Step::Cover { .. } | Step::Snipe { .. }))
}

impl crate::sim::Sim {
    pub(super) fn feet_of(&self, i: usize) -> V3 {
        [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]]
    }

    /// Each team's men in the places of its file, who is dead or has given up left out
    pub(super) fn terrorist_files(&self) -> std::collections::HashMap<usize, Vec<usize>> {
        let mut files: std::collections::HashMap<usize, Vec<(usize, usize)>> = std::collections::HashMap::new();
        for (i, n) in self.npcs.iter().enumerate().filter(|(_, n)| !n.health.is_dead()) {
            if let Some(m) = n.mind.as_ref().filter(|m| !m.surrendered()) {
                files.entry(m.team).or_default().push((m.member, i));
            }
        }
        files.into_iter().map(|(team, mut men)| {
            men.sort_unstable();
            (team, men.into_iter().map(|(_, i)| i).collect())
        }).collect()
    }

    /// Whether every man behind the leader of `file` follows, and is within `GATHERED` of the one in front of him or of
    /// his spot beside that man. With `Sim::stock_ai_rest` the captives of `team` are in the file, so the man behind one
    /// goes by the captive; a captive itself is waited for on a `regroup` alone
    pub(in crate::sim) fn terrorists_gathered(&self, team: usize, file: &[usize], regroup: bool) -> bool {
        let chain = match &self.rules {
            Some(rules) if self.stock_ai_rest && self.team_follow && self.team_pace => self.captors_file(rules, team),
            _ => file.to_vec(),
        };
        (1..chain.len()).all(|k| {
            let (i, before) = (chain[k], chain[k - 1]);
            let captive = self.is_hostage(i);
            if captive && !regroup {
                return true;
            }
            let calm = captive || self.npcs[i].mind.as_ref().is_some_and(|m| m.following.is_some() && m.target.is_none() && m.heard_steps.is_empty() && m.patrol.is_empty() && m.spent.is_none());
            let (me, at, front) = (self.feet_of(i), self.feet_of(before), &self.npcs[before]);
            let mut front_side = if k == 1 { 0 } else { front.mind.as_ref().map_or(1, |f| f.fol.side) };
            // The man behind a captive walks to the side of it that the man before the captive gives (`follow_tick`)
            if !captive && self.is_hostage(before) {
                let place = file.iter().position(|&m| m == i).unwrap_or(1);
                let side = if place == 1 { 0 } else { self.npcs[file[place - 1]].mind.as_ref().map_or(1, |m| m.fol.side) };
                front_side = follow::side(LEVEL, side, true, false);
            }
            calm && (across(me, at) <= GATHERED || across(me, follow::formation_spot(self, at, front.yaw, front_side, LEVEL, k, captive, self.is_hostage(before)).0) <= GATHERED)
        })
    }

    /// Terrorist `i`'s place in the `file` of his team this tick: the leader takes over the plan if the one before him
    /// has gone, and a later man follows the one in front of him
    pub(super) fn take_place(&self, i: usize, mind: &mut Mind, file: &[usize]) {
        let Some(place) = file.iter().position(|&k| k == i) else { return };
        // A hunt's men have no steps to hand on: they keep their own places
        if mind.orders.hunt && mind.plan().route.is_empty() {
            return;
        }
        if place == 0 {
            if !mind.leads {
                let before = self.npcs.iter().enumerate()
                    .filter_map(|(k, n)| n.mind.as_ref().filter(|m| k != i && m.team == mind.team && m.leads))
                    .max_by_key(|m| m.member);
                if let Some(before) = before {
                    self.take_over(mind, before);
                }
            }
            (mind.leads, mind.following) = (true, None);
            return;
        }
        mind.leads = false;
        let lead = self.npcs[file[0]].mind.as_ref();
        // A post reaches him by the leader's hand: he has a copy of the leader's step
        if let Some(lead) = lead.filter(|l| l.handed == Some((l.active, l.step)) && is_post(l.route().get(l.step))) {
            if mind.handed != lead.handed {
                (mind.active, mind.step, mind.loop_at, mind.handed) = (lead.active, lead.step, lead.loop_at, lead.handed);
                (mind.covering, mind.tries) = (false, 0);
                mind.path.clear();
                mind.errand = None;
                if mind.posts_rule {
                    mind.take_post(lead.hand.iter().find(|h| h.0 == i).map(|h| h.1.clone()), self.feet_of(i));
                }
            }
            mind.following = None;
            return;
        }
        // His copy of a post's step is taken back: a walk he gave up is forgotten with it
        if mind.handed.take().is_some() {
            mind.stays = None;
        }
        mind.following = Some(file[place - 1]);
    }

    /// The rest of the plan of the leader `before`, for the man behind him
    fn take_over(&self, mind: &mut Mind, before: &Mind) {
        // A trigger that went off for him after the last one the leader saw: his plan is the newer
        let newer = mind.reacted_at > before.reacted_at;
        let had = !newer && mind.handed.is_some() && mind.handed == before.handed;
        if !newer {
            (mind.active, mind.step, mind.loop_at, mind.speed, mind.pause_until) = (before.active, before.step, before.loop_at, before.speed, before.pause_until);
            mind.fired = before.fired.clone();
            mind.trigger = before.trigger.clone();
        }
        mind.zones = before.zones.clone();
        // A walk with a hostage is the plan's too, with the step it comes back to
        mind.more.escort = before.more.escort.clone();
        (mind.ready_step, mind.doing, mind.wait_since) = (None, None, None);
        (mind.walked, mind.walked_from) = (0.0, None);
        if !had {
            (mind.covering, mind.tries, mind.handed, mind.post) = (false, 0, None, None);
            mind.path.clear();
            mind.errand = None;
        }
    }

    /// The leader of `file`, each tick: at a post he hands its step to the men behind once they have closed up; a
    /// cautious one counts his walk
    pub(super) fn lead_file(&self, mind: &mut Mind, feet: V3, file: &[usize]) {
        let at_post = mind.covering && mind.path.is_empty() && is_post(mind.route().get(mind.step));
        if at_post && mind.handed != Some((mind.active, mind.step)) && self.terrorists_gathered(mind.team, file, false) {
            mind.handed = Some((mind.active, mind.step));
            if mind.posts_rule {
                mind.hand = self.post_hand_out(mind, file);
                let own = mind.hand.iter().find(|h| h.0 == file[0]).map(|h| h.1.clone());
                mind.take_post(own, feet);
            }
        }
        let before = mind.walked_from.replace(feet);
        if mind.roe.1 != original_ai::Pace::Cautious || file.len() < 2 {
            mind.walked = 0.0;
            return;
        }
        if let Some(from) = before.filter(|_| mind.walked >= 0.0 && mind.errand.is_some()) {
            mind.walked += crate::sim::dist3(feet, from);
            if mind.walked > CAUTIOUS_REGROUP {
                mind.walked = f32::MIN;
            }
        }
    }

    /// Whether a cautious leader who has come to his point stands there for his men; he looks about meanwhile, and once
    /// they have closed up his walk is counted afresh
    pub(super) fn leader_waits(&mut self, i: usize, mind: &mut Mind, file: &[usize]) -> bool {
        if !(mind.leads && mind.walked < 0.0 && mind.path.is_empty()) {
            return false;
        }
        if self.terrorists_gathered(mind.team, file, true) {
            (mind.walked, mind.glance_at) = (0.0, None);
            return false;
        }
        self.glance(i, mind, REGROUP_LOOK_FIRST, REGROUP_LOOK_EVERY);
        true
    }

    /// He looks about where he stands: the first time within `first` seconds from now, then each `every`
    pub(super) fn glance(&mut self, i: usize, mind: &mut Mind, first: (f32, f32), every: (f32, f32)) {
        let now = self.time;
        let Some(at) = mind.glance_at else {
            mind.glance_at = Some(now + self.reaction_between(first));
            return;
        };
        if now >= at && !self.gesturing(i, now) {
            let low = kneels(self.npcs[i].stance);
            let u = self.reaction_draw();
            self.npcs[i].gesture = Some((original_ai::look_around_motion(mind.alertness, low, u), now));
            mind.glance_at = Some(now + self.reaction_between(every));
        }
    }

    /// A follower's tick: he stands near the man in front, walks to his spot beside him, or walks the way he went
    #[allow(clippy::too_many_arguments)]
    pub(super) fn follow_tick(&mut self, i: usize, mind: &mut Mind, file: &[usize], rooms: &[u32], searches: &mut usize) {
        let (Some(front), Some(place)) = (mind.following, file.iter().position(|&k| k == i)) else { return };
        let feet = self.feet_of(i);
        let side = if place == 1 { 0 } else { self.npcs[front].mind.as_ref().map_or(1, |m| m.fol.side) };
        // With `Sim::stock_ai_rest` the man behind a captive walks after the captive, who is in the file, not after the
        // terrorist before it
        let captive = if self.stock_ai_rest { self.captive_before(mind.team, i) } else { None };
        let (front, side) = captive.map_or((front, side), |h| (h, follow::side(LEVEL, side, true, false)));
        let man = &self.npcs[front];
        let ctx = follow::Ctx {
            sim: self,
            feet,
            front,
            man: Man { at: self.feet_of(front), view: man.yaw, on_foot: man.drop.is_none() && man.ladder.is_none(), held: man.walking, runs: man.walking && man.gait == Gait::Run },
            front_side: side,
            followed_hostage: captive.is_some(),
            front_way: None,
            level: LEVEL,
            // A terrorist's walk behind a man is the plain one, which is the fastest team's pick
            speed: RoeSpeed::Blitz,
            place,
            count: file.len(),
            no_straight: false,
            followers_run: self.followers_run,
            me_hostage: false,
            hold: false,
        };
        let behind_a_runner = ctx.followers_run && ctx.man.runs;
        let step = follow::step(&mut mind.fol, &ctx);
        let (run, goal) = match step {
            follow::Step::Stand => {
                if mind.errand == Some(FOLLOWING) {
                    mind.path.clear();
                    mind.errand = None;
                }
                (mind.fol.forward, mind.fol.ran) = (false, false);
                self.glance(i, mind, FOLLOW_GLANCE, FOLLOW_GLANCE);
                return;
            }
            // Up or down a ledge he goes by the way over it
            follow::Step::Walk { target, run, press: false, .. } => {
                mind.path = vec![(target, None)];
                (run, None)
            }
            follow::Step::Walk { target, run, .. } => (run, Some(target)),
            follow::Step::Path { goal } => (behind_a_runner || follow::run_test(crate::sim::dist3(feet, self.feet_of(front)), mind.fol.ran), Some(goal)),
        };
        if let Some(goal) = goal {
            // A way already being walked there is kept
            let kept = mind.errand == Some(FOLLOWING) && mind.path.last().is_some_and(|&(end, _)| across(end, goal) <= GATHERED);
            if !kept {
                if *searches == 0 || self.time < mind.follow_after {
                    return;
                }
                *searches -= 1;
                let there = self.visibility.player_rooms(&self.level, goal, None);
                let floor = crate::sim::nav::Grid::floor(&self.world, goal, &there);
                let there = floor.map(|to| self.world.floor_rooms(to)).unwrap_or(there);
                mind.path = floor.and_then(|to| self.nav.as_ref()?.path(&self.world, feet, rooms, to, &there, &self.blocked_portals)).unwrap_or_default();
                // No way: he asks again in a while, and leaves the searches to others till then
                if mind.path.is_empty() {
                    mind.follow_after = self.time + ASK_AGAIN;
                }
            }
        }
        mind.errand = Some(FOLLOWING);
        mind.seek_until = None;
        mind.gait = if run { Gait::Run } else { Gait::Walk };
        (mind.fol.forward, mind.fol.ran) = (!mind.path.is_empty(), run);
        mind.glance_at = None;
    }
}
