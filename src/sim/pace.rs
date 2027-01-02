//! A team keeps the pace of its slowest man (`Sim::team_pace`): each tick the lowest full speed of those of a team who
//! mean to walk forward or back is the cap of every man of it who does, the man the player plays aside.

use std::collections::BTreeSet;

use super::rules::{Care, MissionRules};
use super::squad::follow::{RUN_AT, RUN_AT_AFTER_RUN};
use super::{Input, Sim, V3, movement};
use crate::eventlog::Actor;

/// What one man keeps for his team's pace, operative, terrorist or hostage
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TeamPace {
    /// The full speed of the move forward or back he means to make, for his load, wounds and fatigue, and whether it
    /// is a run. A character's is set as he walks, and counts for his team in the next tick.
    pub want: Option<f32>,
    pub run: bool,
    /// The most he walks forward or back this tick, none when nothing holds him
    pub cap: Option<f32>,
    /// The speed he goes at, for the man behind him as he catches up
    pub went: f32,
    /// Set by his team's AI: on a move the cap does not hold (cover, a grenade, a line of fire)
    pub free: bool,
    /// Set where his follow step runs: only such a man is free for being far behind
    pub follows: bool,
    /// The share of his own speed the cap left him, for his motion
    share: Option<f32>,
}

impl TeamPace {
    /// The speed a character walks at this tick, whose own is `full`
    pub fn walk(&mut self, full: f32, run: bool) -> f32 {
        (self.want, self.run) = (Some(full), run);
        let speed = self.cap.map_or(full, |cap| cap.min(full));
        self.went = speed;
        self.hold(speed, full);
        speed
    }

    /// Notes how much of his own speed the cap leaves him, who goes `speed` of `full`
    pub fn hold(&mut self, speed: f32, full: f32) {
        self.share = (speed < full).then(|| speed / full);
    }

    /// The share of his own speed the cap left him
    pub fn share(&self) -> f32 {
        self.share.unwrap_or(1.0)
    }
}

impl Sim {
    /// Hands every man his cap for this tick, `inputs` being what the players' men are given: theirs is the move their
    /// keys ask for now, a character's the one he walked by in the last tick
    pub(super) fn team_caps(&mut self, inputs: &[Input]) {
        // Who ran in the tick before, a player's man by slot and then a character
        let mut ran = Vec::with_capacity(self.players.len() + self.npcs.len());
        for slot in 0..self.players.len() {
            ran.push(self.players[slot].pace.run);
            let input = inputs.get(slot).copied().unwrap_or_default();
            let (want, run) = self.keys_want(slot, &input);
            let went = self.players[slot].moved_speed / self.speed_scale.max(f32::MIN_POSITIVE);
            let pace = &mut self.players[slot].pace;
            *pace = TeamPace { want, run, went, free: pace.free, follows: pace.follows, ..TeamPace::default() };
        }
        let mut walked = Vec::with_capacity(self.npcs.len());
        for n in &mut self.npcs {
            ran.push(n.pace.run);
            walked.push(n.pace);
            n.pace = TeamPace::default();
        }
        if !self.team_pace {
            return;
        }
        for file in self.files() {
            let of = |who: Actor| match who {
                Actor::Player(s) => self.players[s].pace,
                Actor::Npc(i) => walked[i],
            };
            let lowest = file.iter().filter_map(|&(who, _)| of(who).want).filter(|&w| w > 0.0).min_by(f32::total_cmp);
            let at = |who: Actor| match who {
                Actor::Player(s) => self.players[s].player.pos,
                Actor::Npc(i) => [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]],
            };
            // Who is catching up, of those already gone through
            let mut catching: Vec<Actor> = Vec::new();
            let mut caps = Vec::with_capacity(file.len());
            for &(who, front) in &file {
                let ran = match who {
                    Actor::Player(s) => ran[s],
                    Actor::Npc(i) => ran[self.players.len() + i],
                };
                // Only a man who follows is catching up: one on his way to a post of his own is not. A character with no
                // mind of a terrorist is a hostage, in a file only as he follows
                let follows = match who {
                    Actor::Player(s) => self.players[s].pace.follows,
                    Actor::Npc(i) => self.npcs[i].mind.as_ref().is_none_or(|m| m.following.is_some()),
                };
                let beyond = if ran { RUN_AT_AFTER_RUN } else { RUN_AT };
                let behind = follows && front.is_some_and(|f| super::dist3(at(who), at(f)) > beyond);
                if behind {
                    catching.push(who);
                }
                let played = matches!(who, Actor::Player(s) if self.pace_played.contains(&s));
                let speed = front.filter(|f| catching.contains(f)).map(|f| of(f).went).filter(|&went| went > 0.0 && lowest.is_some());
                let cap = if behind || played || of(who).free { None } else { speed.or(lowest) };
                caps.push((who, cap));
            }
            for (who, cap) in caps {
                match who {
                    Actor::Player(s) => self.players[s].pace.cap = cap,
                    Actor::Npc(i) => self.npcs[i].pace.cap = cap,
                }
            }
        }
    }

    /// The full speed of the move player `slot`'s keys ask for, and whether it is a run: forward or back, and for the
    /// man the player plays a side step at the speed he has
    fn keys_want(&self, slot: usize, input: &Input) -> (Option<f32>, bool) {
        let p = &self.players[slot];
        let stands = !p.active || p.respawn_at.is_some() || p.ladder.is_some() || input.observer.is_some() || (!self.lean_move && (input.peek_left || input.peek_right));
        if stands {
            return (None, false);
        }
        if input.forward != input.back {
            let run = self.plays_run(slot, input.forward, input.back, input.run);
            let way = movement::movement_from_keys(input.forward, input.back, false, false, run);
            let load = self.paced_load(Actor::Player(slot));
            let fatigued = self.tired(slot);
            let up = movement::slowdown_sloped(load, p.wounds, fatigued, p.climb.factor()) / movement::slowdown_tired(load, p.wounds, fatigued);
            (Some(movement::loaded_pace(way, input.crouch, load, p.wounds, p.leg_wounds, fatigued) * up * crate::motion::scale(self.motion_clock)), run)
        } else if self.pace_played.contains(&slot) && input.left != input.right {
            (Some(p.moved_speed / self.speed_scale.max(f32::MIN_POSITIVE)), input.run)
        } else {
            (None, false)
        }
    }

    /// Every team's men up, in file, each with the man he goes after: the operative teams with the hostages in their
    /// files, then the terrorists' teams with the hostages they have
    fn files(&self) -> Vec<Vec<(Actor, Option<Actor>)>> {
        let in_file = |men: Vec<Actor>| {
            let mut front = None;
            men.into_iter().map(|who| (who, std::mem::replace(&mut front, Some(who)))).collect::<Vec<_>>()
        };
        let mut files = Vec::new();
        for team in &self.escort_teams {
            let up: Vec<usize> = team.members.iter().copied().filter(|&s| self.players.get(s).is_some_and(|p| p.active && p.respawn_at.is_none())).collect();
            files.push(in_file(match &self.rules {
                Some(rules) => self.file_men(rules, &up, team.number),
                None => up.into_iter().map(Actor::Player).collect(),
            }));
        }
        let teams: BTreeSet<usize> = self.npcs.iter().filter_map(|n| n.mind.as_ref().map(|m| m.team)).collect();
        for team in teams {
            let men = self.team_terrorists(team);
            let file = match &self.rules {
                Some(rules) => self.captors_file(rules, team),
                None => men.clone(),
            };
            // A captor goes after the captor before him, a hostage after the one it walks to
            files.push(file.into_iter().map(|i| {
                let front = match men.iter().position(|&m| m == i) {
                    Some(place) => place.checked_sub(1).map(|p| men[p]),
                    None => self.rules.as_ref().and_then(|rules| match rules.hostages.iter().find(|h| h.npc == i)?.care {
                        Care::Taken(t) => Some(self.captive_front(rules, t, i)),
                        _ => None,
                    }),
                };
                (Actor::Npc(i), front.map(Actor::Npc))
            }).collect());
        }
        files
    }

    /// The terrorists of team `team` up, in file
    fn team_terrorists(&self, team: usize) -> Vec<usize> {
        let mut men: Vec<(usize, usize)> = self.npcs.iter().enumerate()
            .filter(|(_, n)| n.in_play() && !n.health.is_dead())
            .filter_map(|(i, n)| n.mind.as_ref().filter(|m| m.team == team && !m.surrendered()).map(|m| (m.member, i)))
            .collect();
        men.sort_unstable();
        men.into_iter().map(|(_, i)| i).collect()
    }

    /// Team `team`'s file with the hostages it has: each goes into the middle of it, behind the leader at least
    pub(super) fn captors_file(&self, rules: &MissionRules, team: usize) -> Vec<usize> {
        let mut file = self.team_terrorists(team);
        if file.is_empty() {
            return file;
        }
        for h in &rules.hostages {
            if matches!(h.care, Care::Taken(t) if self.npcs.get(t).and_then(|n| n.mind.as_ref()).is_some_and(|m| m.team == team)) && !self.npcs[h.npc].health.is_dead() {
                file.insert((file.len() / 2).max(1), h.npc);
            }
        }
        file
    }

    /// The captive that walks just before terrorist `i` in his `team`'s file, where the team goes in file
    pub(super) fn captive_before(&self, team: usize, i: usize) -> Option<usize> {
        let rules = self.rules.as_ref().filter(|_| self.team_follow && self.team_pace)?;
        let file = self.captors_file(rules, team);
        let at = file.iter().position(|&k| k == i)?;
        let before = file[at.checked_sub(1)?];
        self.is_hostage(before).then_some(before)
    }

    /// Whom the hostage who is character `i`, with the team of terrorist `t`, walks after: the one in front of it in the
    /// team's file where the team goes in file, else its captor
    pub(super) fn captive_front(&self, rules: &MissionRules, t: usize, i: usize) -> usize {
        if !(self.team_follow && self.team_pace) {
            return t;
        }
        let Some(team) = self.npcs.get(t).and_then(|n| n.mind.as_ref()).map(|m| m.team) else { return t };
        let file = self.captors_file(rules, team);
        file.iter().position(|&k| k == i).and_then(|at| at.checked_sub(1)).map_or(t, |at| file[at])
    }
}
