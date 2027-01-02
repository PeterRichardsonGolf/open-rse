//! Waits and post ends without a go code (`plan::holds`): teams wait for each other at numbered meeting
//! points, and a post or a wait holds for a time or until it is quiet. A team comes to one as its steps run
//! (or as the player walks its plan); once a tick `Squad::judge_waits` says which are over, so that teams
//! that met go on in the same tick.

use super::*;
use crate::plan::holds::{Extra, Hold};

/// How long after its leader is there a team counts as in place, though a man is still not on his spot
const IN_PLACE_BY: f32 = 15.0;

/// The wait a team has come to
#[derive(Clone, Copy, Debug)]
struct At {
    code: i32,
    arrived: f32,
    /// When its men were in place
    since: Option<f32>,
    /// When one of them last saw or heard a terrorist
    contact: f32,
    told: bool,
}

/// What a team waits for now
#[derive(Clone, Debug, Default)]
pub struct Waits {
    at: Option<At>,
    /// The wait judged over, until its step takes it
    over: Option<i32>,
    /// What the log is to say of the plan's orders file, once
    pub notes: Vec<String>,
}

impl Waits {
    fn stand(&mut self, code: i32, now: f32) {
        if self.at.is_none_or(|a| a.code != code) {
            self.at = Some(At { code, arrived: now, since: None, contact: f32::NEG_INFINITY, told: false });
            self.over = None;
        }
    }

    fn take(&mut self, code: i32) -> bool {
        let over = self.over == Some(code);
        if over {
            (self.at, self.over) = (None, None);
        }
        over
    }

    pub(super) fn clear(&mut self) {
        (self.at, self.over) = (None, None);
    }
}

impl TeamState {
    /// `may_go` for a search's end, which also counts a code given since the team set out, however old
    pub(super) fn search_may_go(&mut self, codes: &[f32; 4], code: i32, now: f32, since: f32, set_out: f32, original: bool) -> bool {
        if Hold::of(code).is_none() {
            return Squad::released(codes, code, now, self.code_since(since), set_out, original, true);
        }
        self.may_go(codes, code, now, since, set_out, original)
    }

    /// Whether a step's go code, or the wait that stands in its place, lets it go on
    #[allow(clippy::too_many_arguments)]
    pub(super) fn may_go(&mut self, codes: &[f32; 4], code: i32, now: f32, since: f32, set_out: f32, original: bool) -> bool {
        if Hold::of(code).is_none() {
            return Squad::released(codes, code, now, self.code_since(since), set_out, original, self.early_codes);
        }
        self.waits.stand(code, now);
        self.waits.take(code)
    }

    /// The HUD's word for what `step` waits for, when it is a meeting point, a time or quiet
    pub(super) fn hold_word(&self, step: &Step, now: f32) -> Option<String> {
        let hold = Hold::on(step)?;
        let word = match step {
            Step::Cover { .. } => "COVERING",
            Step::Defend { .. } => "DEFENDING",
            Step::Snipe { .. } => "SNIPING",
            _ => "WAIT",
        };
        Some(match hold {
            Hold::Meet { n, .. } => format!("MEET-{n}"),
            Hold::Quiet(_) => format!("{word}-QUIET"),
            Hold::Time(s) => {
                let since = self.waits.at.filter(|a| a.code == hold.code()).and_then(|a| a.since);
                let left = since.map_or(f32::from(s), |t| (f32::from(s) - (now - t)).max(0.0));
                format!("{word}-{:.0}", left.ceil())
            }
        })
    }

    /// The code of the wait the plan is at or walking to: the plan's step under way, else its next
    fn current_hold(&self) -> Option<i32> {
        // A plan's search has the team at its own end
        if let Some(until) = self.search.as_ref().and_then(|s| s.until) {
            return Hold::of(until).map(Hold::code);
        }
        let step = self.cur.as_ref().filter(|r| !r.item.order).map(|r| &r.item.step).or_else(|| self.queue.iter().find(|q| !q.order).map(|q| &q.step))?;
        Hold::on(step).map(Hold::code)
    }

    /// The codes of the meeting points the plan still has ahead of it or stands at; none while a search
    /// has the team off its plan
    fn meets_ahead(&self) -> Vec<i32> {
        if self.search.as_ref().is_some_and(|s| !s.from_plan()) || self.search_hold {
            return Vec::new();
        }
        let ends_search = self.search.as_ref().and_then(|s| s.until).and_then(Hold::of);
        let under_way = self.cur.as_ref().filter(|r| !r.item.order).map(|r| &r.item.step);
        under_way.into_iter().chain(self.queue.iter().filter(|q| !q.order).map(|q| &q.step))
            // A search still to come waits at its meeting point from the start
            .filter_map(|step| Hold::on(step).or_else(|| match Extra::of(step) {
                Some(Extra::Search { code }) => Hold::of(code),
                _ => None,
            }))
            .chain(ends_search).filter(|h| matches!(h, Hold::Meet { .. })).map(Hold::code).filter(|&c| self.waits.over != Some(c)).collect()
    }
}

/// How a team stands for the judging of the waits
struct Stands {
    number: u32,
    ahead: Vec<i32>,
    at: Option<i32>,
}

/// The teams that keep team `k` waiting at meeting point `code`: those with it ahead, not there yet
fn blockers(teams: &[Stands], k: usize, code: i32) -> Vec<usize> {
    teams.iter().enumerate().filter(|&(j, t)| j != k && t.ahead.contains(&code) && t.at != Some(code)).map(|(j, _)| j).collect()
}

fn meet(code: Option<i32>) -> Option<i32> {
    code.filter(|&c| matches!(Hold::of(c), Some(Hold::Meet { .. })))
}

/// Whether team `k`'s meeting can never come: every team it waits for, and every team those wait for,
/// stands at a meeting point of its own waiting
fn stuck(teams: &[Stands], k: usize) -> bool {
    let mut seen = vec![false; teams.len()];
    let mut todo = vec![k];
    while let Some(j) = todo.pop() {
        if std::mem::replace(&mut seen[j], true) {
            continue;
        }
        let Some(code) = meet(teams[j].at) else { return false };
        let next = blockers(teams, j, code);
        if next.is_empty() {
            return false;
        }
        todo.extend(next);
    }
    true
}

fn names(teams: &[u32]) -> String {
    teams.iter().map(|&n| colour(n)).collect::<Vec<_>>().join(", ")
}

impl Squad {
    /// The team of number-in-the-squad `k`: the player's own, then the others
    fn nth_team(&mut self, k: usize) -> &mut Squad {
        if k == 0 { self } else { &mut self.others[k - 1] }
    }

    /// The men of a team who are up, the player too where he leads it
    fn men_up(&self, sim: &Sim, human: Option<usize>) -> Vec<usize> {
        human.into_iter().filter(|&h| alive(sim, h)).chain(self.up(sim)).collect()
    }

    fn in_place(&self, sim: &Sim, men: &[usize]) -> bool {
        // A plan's search counts from its start
        if self.team.search.as_ref().is_some_and(|s| s.from_plan()) {
            return true;
        }
        let code = self.team.current_hold();
        let cur = self.team.cur.as_ref().filter(|r| !r.item.order);
        let post = self.team.at_post.as_deref().or(cur).filter(|r| !matches!(r.item.step, Step::WaitFor { .. }) && Hold::on(&r.item.step).map(Hold::code) == code);
        match post {
            Some(r) => match &r.snipe {
                Some(s) => s.entries.iter().all(|e| e.placed || !alive(sim, e.slot)),
                None => r.handed && Self::at_spots(sim, &r.spots),
            },
            // A wait at a point: the team has closed up
            None => matches!(self.team.cur.as_ref().map(|r| &r.item.step).or_else(|| self.team.next_step()), Some(Step::WaitFor { .. })) && Self::gathered(sim, men),
        }
    }

    fn sees_terrorist(&self, sim: &Sim, men: &[usize]) -> bool {
        let alert = if self.ai == super::super::RainbowAi::Elite { crate::mission::Alertness::Alert } else { self.watch.alert };
        men.iter().any(|&m| !super::super::knows(sim, m, alert).is_empty())
    }

    /// Once a tick, before the teams run: which waits are over. `human` is the player's slot while he
    /// plays
    pub(in crate::sim::squad) fn judge_waits(&mut self, sim: &Sim, human: Option<usize>) {
        let now = sim.time;
        for note in std::mem::take(&mut self.team.waits.notes) {
            self.note_team(sim, "Plan", "orders", note);
        }
        let count = 1 + self.others.len();
        let mut teams = Vec::with_capacity(count);
        let mut told = Vec::new();
        for k in 0..count {
            let human = if k == 0 { human } else { self.others[k - 1].led };
            let t = self.nth_team(k);
            let up = !t.men_up(sim, human).is_empty();
            let current = t.team.current_hold();
            if let Some(a) = t.team.waits.at {
                if !up || current != Some(a.code) {
                    t.team.waits.clear();
                    told.push((t.team.number, "over", if up { "the team has left it".to_string() } else { "no one of the team is up".to_string() }));
                }
            }
            let at = t.team.waits.at.map(|a| a.code).filter(|&c| t.team.waits.over != Some(c));
            teams.push(Stands { number: t.team.number, ahead: if up { t.team.meets_ahead() } else { Vec::new() }, at });
        }
        let mut over = Vec::new();
        for k in 0..count {
            let Some(code) = teams[k].at else { continue };
            let human = if k == 0 { human } else { self.others[k - 1].led };
            let t = self.nth_team(k);
            let Some(mut a) = t.team.waits.at else { continue };
            let Some(hold) = Hold::of(code) else { continue };
            let number = t.team.number;
            let begun = !std::mem::replace(&mut a.told, true);
            let done = match hold {
                Hold::Meet { n, .. } => {
                    let waits_for = blockers(&teams, k, code);
                    if begun {
                        let for_whom: Vec<u32> = waits_for.iter().map(|&j| teams[j].number).collect();
                        let whom = if for_whom.is_empty() { "no one".to_string() } else { names(&for_whom) };
                        told.push((number, "begun", format!("meeting point {n}, waiting for {whom}")));
                    }
                    if waits_for.is_empty() {
                        let met = teams.iter().enumerate().any(|(j, t)| j != k && t.at == Some(code));
                        Some(format!("meeting point {n}: {}", if met { "all there" } else { "no one else to wait for" }))
                    } else {
                        stuck(&teams, k).then(|| format!("meeting point {n}: the teams wait for each other"))
                    }
                }
                Hold::Time(s) | Hold::Quiet(s) => {
                    let quiet = matches!(hold, Hold::Quiet(_));
                    if begun {
                        told.push((number, "begun", if quiet { format!("until quiet for {s} s") } else { format!("{s} s") }));
                    }
                    let men = t.men_up(sim, human);
                    if a.since.is_none() && (now - a.arrived >= IN_PLACE_BY || t.in_place(sim, &men)) {
                        a.since = Some(now);
                    }
                    let sees = t.sees_terrorist(sim, &men);
                    if sees {
                        a.contact = now;
                    }
                    let s = f32::from(s);
                    let time = a.since.is_some_and(|since| now - since >= s);
                    let clear = !sees && (!quiet || now - a.contact >= s);
                    (time && clear).then(|| if quiet { format!("quiet for {s:.0} s") } else { format!("{s:.0} s over") })
                }
            };
            t.team.waits.at = Some(a);
            if let Some(why) = done {
                over.push((k, code));
                told.push((number, "over", why));
            }
        }
        for (k, code) in over {
            self.nth_team(k).team.waits.over = Some(code);
        }
        for (number, what, detail) in told {
            self.note_team_number(sim, number, "Wait", what, detail);
        }
    }

    /// The terrorists' sounds of the tick that a waiting team's men heard: it is not quiet
    pub(in crate::sim::squad) fn waits_hear(&mut self, sim: &Sim, human: Option<usize>, events: &[Event]) {
        if std::iter::once(&*self).chain(&self.others).all(|t| t.team.waits.at.is_none()) {
            return;
        }
        let ours: Vec<usize> = self.teams().flat_map(|t| t.members.iter().map(|m| m.slot)).chain(human).chain(self.others.iter().filter_map(|t| t.led)).collect();
        let sounds: Vec<V3> = events.iter().filter_map(|e| match e {
            Event::CharacterShot { start, .. } => Some(*start),
            Event::Shot { player, start, .. } => (!ours.contains(player)).then_some(*start),
            _ => e.sound_point().filter(|(_, _, by)| !matches!(by, Some(crate::sim::SoundBy::Player(_))))
                .map(|(_, at, _)| at).filter(|&at| ours.iter().all(|&m| sim.players.get(m).is_none_or(|p| flat(p.player.pos, at) > 200.0))),
        }).collect();
        for k in 0..1 + self.others.len() {
            let human = if k == 0 { human } else { self.others[k - 1].led };
            let t = self.nth_team(k);
            let men = t.men_up(sim, human);
            let heard = sounds.iter().any(|&at| men.iter().any(|&m| flat(sim.players[m].player.pos, at) < super::super::HEARING));
            if let Some(a) = t.team.waits.at.as_mut().filter(|_| heard) {
                a.contact = sim.time;
            }
        }
    }
}
