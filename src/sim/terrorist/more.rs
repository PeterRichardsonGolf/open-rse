//! Four more plan steps of the terrorists (`Sim::plan_steps_more`, recording version 89): `RadioCheckIn`, `EscortHostage`,
//! `SetBreachingCharge` with `DetonateBreachingCharge` (which end at once), and `Surrender`. The state each keeps is `More`; what a step does
//! to others is done by `PlanAct`s, when each terrorist has had its tick.

use super::*;
use crate::sim::Sim;

/// Seconds a call waits for its answer before the next is made (RadioCheckIn: state 2)
pub const CHECK_IN_WAIT: f32 = 5.0;
/// Seconds from the radio being pressed to its being at the ear, when a line may be said
pub const RADIO_EAR: f32 = 1.0;
/// Tries to get an answer from a team before it is given up on
pub const CHECK_IN_TRIES: u8 = 3;
/// The highest level a threat copied over the radio is kept at
const RADIO_COPY_LEVEL: u8 = 2;
/// The salt of a radio line's draw (`Sim::voice_draw`): its own, so it moves no other draw
const RADIO_DRAW: u64 = 0x2500;
/// The threat levels at which a man's plan is not run for the radio: Immediate and Deadly
const BUSY_THREAT: u8 = 3;
/// Seconds between the escorting terrorist's moves to where the hostage now stands
pub const ESCORT_REPUSH: f32 = 10.0;
/// How near, in 3D, the escorting terrorist must be to take the hostage into his team
pub const ESCORT_TAKE: f32 = 150.0;
/// The radio's lines by their cue (`Sim::radio_lines`): a call's tries (0, 1 the first; 2, 3 the second; 4, 5 the third),
/// a round's end with every call answered (6, 7) and with one given up on (8, 9), and the answers (10..13 all clear, 14 and
/// 15 suspicious, 16..19 a threat far off, 20..22 a threat near). Each is a template: `radio_file` makes the file names.
pub const RADIO_LINES: [&str; 23] = [
    "rxn_chk1", "rxn_chk2", "rxn_urg1", "rxn_urg2", "rxn_rpt1", "rxn_rpt2", "rxn_ok1", "rxn_ok2", "rxn_prb1", "rxn_prb2",
    "rxn_clr1", "rxn_clr2", "rxn_clr3", "rxn_clr4", "rxn_sps1", "rxn_sps2", "rxn_dst1", "rxn_dst2", "rxn_dst3", "rxn_dst4",
    "rxn_imm1", "rxn_imm2", "rxn_imm3",
];

/// The file of a radio line's `template` (`rxn_chk1`): the voice's letter second, `r` when the mission's terrorists speak
/// Russian, else `e`; and `f` third for the copy heard on every other radio (`far`), else `n` for the speaker's own
pub fn radio_file(template: &str, russian: bool, far: bool) -> String {
    let rest = template.get(3..).unwrap_or("");
    format!("English/r{}{}{rest}.wav", if russian { 'r' } else { 'e' }, if far { 'f' } else { 'n' })
}

/// Whether the radio pressed to be at the ear at `ear` is there at `now`: only once more than its second has passed
pub fn at_ear(now: f32, ear: f32) -> bool {
    now > ear
}

/// The caller's line for try `attempt` (1 to 3), the first or the second of the pair by `coin`
pub fn call_cue(attempt: u8, coin: bool) -> usize {
    (attempt.clamp(1, CHECK_IN_TRIES) as usize - 1) * 2 + coin as usize
}

/// The caller's line at its round's end: "ok" with every call answered, else "problem", the first or the second by `coin`
pub fn round_end_cue(all_answered: bool, coin: bool) -> usize {
    (if all_answered { 6 } else { 8 }) + coin as usize
}

/// The answer's line by the answerer's threat awareness `threat` (0 to 3), his alert word `alert` and a draw `u` (0 to 1):
/// near (thirds), far off (quarters), suspicious, Ready with nothing, else all clear (quarters)
pub fn answer_cue(threat: u8, alert: u8, u: f32) -> usize {
    let quarter = ((u * 4.0) as usize).min(3);
    match threat {
        3.. => 20 + (u >= 0.33) as usize + (u >= 0.67) as usize,
        2 => 16 + quarter,
        1 => 14,
        _ if alert == 1 => 15,
        _ => 10 + quarter,
    }
}

/// The radio lines the game has, in both voices: for each cue the near copy's length in seconds, `None` when either copy's
/// file is missing (that line is not said)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RadioFiles {
    seconds: [[Option<f32>; RADIO_LINES.len()]; 2],
}

impl RadioFiles {
    /// The lines whose copies (near, far) last `seconds(near, far)`
    pub fn from_fn(seconds: impl Fn(&str, &str) -> Option<f32>) -> RadioFiles {
        let mut files = RadioFiles::default();
        for (v, russian) in [false, true].into_iter().enumerate() {
            for (cue, template) in RADIO_LINES.iter().enumerate() {
                files.seconds[v][cue] = seconds(&radio_file(template, russian, false), &radio_file(template, russian, true));
            }
        }
        files
    }

    /// Where the file of a voice line (`English/ren_chk1.wav`) is: looked up as the other voice lines are, in the language
    /// in use's folder first, then the english one, under `data/sound`
    pub fn find(name: &str) -> Option<std::path::PathBuf> {
        crate::langpath::find_with(name, |r| crate::gamedata::resolve(&std::path::Path::new("data/sound").join(r)))
    }

    /// The lines of the game's data: both copies must be there, the near one's length counts
    pub fn load() -> RadioFiles {
        RadioFiles::from_fn(|near, far| {
            RadioFiles::find(far)?;
            let mut file = crate::gamedata::open(RadioFiles::find(near)?).ok()?;
            let len = file.metadata().ok()?.len() as usize;
            let mut head = vec![0u8; WAV_HEAD.min(len)];
            std::io::Read::read_exact(&mut file, &mut head).ok()?;
            crate::sound::wav_seconds_of(&head, len).or_else(|| {
                // Chunks before the data past the first bytes: the whole file
                let mut all = Vec::new();
                std::io::Read::read_to_end(&mut crate::gamedata::open(RadioFiles::find(near)?).ok()?, &mut all).ok()?;
                crate::sound::wav_seconds(&all)
            })
        })
    }

    /// A hash of every line's length (and of which lines there are), which a recording keeps to know the same files again
    pub fn hash(&self) -> u64 {
        // FNV-1a over each line's length bits, a missing line as all ones
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for s in self.seconds.iter().flatten() {
            for b in s.map_or(u32::MAX, f32::to_bits).to_le_bytes() {
                h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
            }
        }
        h
    }

    /// The line of `cue` in the Russian voice or not: its near and far files and its length
    pub fn line(&self, russian: bool, cue: usize) -> Option<(String, String, f32)> {
        let seconds = (*self.seconds[russian as usize].get(cue)?)?;
        let template = RADIO_LINES[cue];
        Some((radio_file(template, russian, false), radio_file(template, russian, true), seconds))
    }
}

/// How much of a wav is read first for its length: its chunks before the data are in it
const WAV_HEAD: usize = 4096;

/// How a team's call round goes (`RadioCheckIn`), by its states 0..3
#[derive(Clone, Debug)]
pub struct CheckIn {
    /// The plan and step it runs for
    pub key: (Option<usize>, usize),
    /// The mission second of its next round
    pub first: f32,
    /// The teams whose leaders have radios, listed once
    pub leaders: Vec<usize>,
    pub state: u8,
    pub attempt: u8,
    pub all_answered: bool,
    /// The teams to call this round, the one being called, those that did not answer, and those given up on
    pub targets: Vec<usize>,
    pub at: usize,
    pub retry: Vec<usize>,
    pub given_up: Vec<usize>,
    /// When the radio is at the ear, once pressed
    pub ear_at: Option<f32>,
    pub deadline: f32,
    /// When the line of this state ends, once said (`Sim::radio_lines`)
    pub line_end: Option<f32>,
}

/// A call to answer: who made it, and when the radio is at the ear
#[derive(Clone, Debug)]
pub struct Answer {
    pub caller: usize,
    pub ear_at: Option<f32>,
    /// When its line ends, once said (`Sim::radio_lines`)
    pub line_end: Option<f32>,
}

/// An escort: the hostage, whether he is in the team, the steps of the walk with him, and where the plan stood
#[derive(Clone, Debug)]
pub struct Escort {
    pub key: (Option<usize>, usize),
    pub hostage: usize,
    pub taken: bool,
    pub walk: Vec<Step>,
    pub main_step: usize,
    pub main_loop: Option<usize>,
    /// The mission second of the next move to where the hostage stands
    pub next_push: f32,
}

/// The state of the steps of recording version 89
#[derive(Clone, Debug, Default)]
pub struct More {
    /// Set each tick from `Sim::plan_steps_more`
    pub on: bool,
    pub check: Option<CheckIn>,
    /// The calls to answer, the newest last (it is answered first)
    pub answers: Vec<Answer>,
    /// Whether the call it made was answered (set by the answerer)
    pub answered: bool,
    pub escort: Option<Escort>,
    /// Whether its radio is a cell phone
    pub phone: bool,
    /// Set while it holds the radio's key, and taken each tick (`Sim::radio_motions`)
    pub keyed: bool,
}

impl Sim {
    /// The leader of `team`: its member 0, if it stands
    fn leader_of(&self, team: usize) -> Option<usize> {
        self.npcs.iter().position(|n| n.mind.as_ref().is_some_and(|m| m.team == team && m.member == 0))
    }

    /// A path from `feet` to `to`, if there is one
    fn path_to(&self, feet: V3, rooms: &[u32], to: V3) -> Option<Vec<(V3, Option<u32>)>> {
        let there = self.visibility.player_rooms(&self.level, to, None);
        let floor = super::super::nav::Grid::floor(&self.world, to, &there);
        let there = floor.map(|f| self.world.floor_rooms(f)).unwrap_or(there);
        floor.and_then(|f| self.nav.as_ref()?.path(&self.world, feet, rooms, f, &there, &self.blocked_portals))
    }

    /// One tick of `terrorist` `i`'s four steps, with `mind` his own, standing at `feet` in `rooms`. What they do to others
    /// is pushed to `acts`. A path made takes one of `searches`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn more_tick(&self, i: usize, mind: &mut Mind, feet: V3, rooms: &[u32], searches: &mut usize, acts: &mut Vec<PlanAct>, ev: &mut Vec<super::super::Event>) {
        let now = self.time;
        let key = (mind.active, mind.step);
        // A call to answer comes first, at the head of its plan: its walk is dropped to be taken up again
        // (the newest call at the head: it is answered first)
        if let Some(mut answer) = mind.more.answers.pop() {
            if mind.threat as u8 > BUSY_THREAT {
                // Sure of a deadly threat, it does not answer; with the radio's lines the call stays at the head of its plan,
                // to be answered once it is less sure
                if self.radio_lines {
                    mind.more.answers.push(answer);
                }
                return;
            }
            if !mind.radio {
                // No radio: it never gets to say a line and the call stays on its plan
                mind.more.answers.push(answer);
                return;
            }
            mind.path.clear();
            mind.errand = None;
            mind.more.keyed = true;
            let ear = *answer.ear_at.get_or_insert(now + RADIO_EAR);
            let ready = if self.radio_lines { at_ear(now, ear) } else { now >= ear };
            if ready && self.radio_lines {
                // Its line, by how sure it is of a threat and its alertness then, said once and waited for
                let end = match answer.line_end {
                    Some(end) => end,
                    None => {
                        let cue = answer_cue(mind.threat as u8, mind.alertness as u8, self.voice_draw(i, RADIO_DRAW));
                        let end = now + self.say_radio(i, cue, acts, ev);
                        answer.line_end = Some(end);
                        end
                    }
                };
                if now < end {
                    mind.more.answers.push(answer);
                    return;
                }
            }
            if ready {
                ev.push(super::super::Event::Log(format!("t={now:.2} character {i} answers the call of character {}", answer.caller)));
                acts.push(PlanAct::Answered { caller: answer.caller, by: i });
            } else {
                mind.more.answers.push(answer);
            }
            return;
        }
        match mind.route().get(mind.step).cloned() {
            Some(Step::CheckIn { times, interval }) => self.check_in_tick(i, mind, key, &times, interval, acts, ev),
            Some(Step::Surrender) => {
                mind.finish_step();
                acts.push(PlanAct::GiveUp(i));
            }
            // Both steps end at once: nothing of them is run
            Some(Step::Charge(_) | Step::Detonate) => mind.finish_step(),
            Some(Step::Escort { hostage, .. }) => self.escort_approach(i, mind, key, &hostage, feet, rooms, searches, acts, ev),
            _ => {}
        }
    }

    /// `RadioCheckIn`: a round of calls to the other teams' leaders every interval
    #[allow(clippy::too_many_arguments)]
    fn check_in_tick(&self, i: usize, mind: &mut Mind, key: (Option<usize>, usize), times: &[f32], interval: f32, acts: &mut Vec<PlanAct>, ev: &mut Vec<super::super::Event>) {
        let now = self.time;
        // Sure of a threat, it keeps to that and starts the round over
        if mind.threat as u8 >= BUSY_THREAT {
            if let Some(c) = mind.more.check.as_mut() {
                c.state = 0;
            }
            return;
        }
        if mind.more.check.as_ref().is_none_or(|c| c.key != key) {
            // One of the times is its first call, drawn once
            let Some(first) = ({
                let mut s = self.fear_rng.rotate_left(i as u32 + 1);
                (!times.is_empty()).then(|| times[(super::super::next_rng(&mut s) >> 33) as usize % times.len()])
            }) else {
                mind.finish_step();
                return;
            };
            let leaders = (0..self.npcs.len()).filter_map(|k| self.npcs[k].mind.as_ref().filter(|m| m.team != mind.team && m.member == 0 && m.radio)).map(|m| m.team).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
            mind.more.check = Some(CheckIn { key, first, leaders, state: 0, attempt: 0, all_answered: true, targets: Vec::new(), at: 0, retry: Vec::new(), given_up: Vec::new(), ear_at: None, deadline: 0.0, line_end: None });
        }
        let mut c = mind.more.check.take().unwrap();
        match c.state {
            0 if now >= c.first => {
                c.targets = c.leaders.iter().copied().filter(|t| !c.given_up.contains(t)).collect();
                if c.targets.is_empty() {
                    mind.finish_step();
                    return;
                }
                (c.attempt, c.all_answered, c.at, c.retry, c.state, c.ear_at, c.line_end) = (1, true, 0, Vec::new(), 1, None, None);
            }
            // The radio at the ear, the line said, and the first of the round called
            1 | 3 => {
                if mind.radio {
                    mind.more.keyed = true;
                    let ear = *c.ear_at.get_or_insert(now + RADIO_EAR);
                    let ready = if self.radio_lines { at_ear(now, ear) } else { now >= ear };
                    if ready && self.radio_lines {
                        // The line of its try, or of its round's end, said once and waited for
                        let end = match c.line_end {
                            Some(end) => end,
                            None => {
                                let coin = self.voice_draw(i, RADIO_DRAW) < 0.5;
                                let cue = if c.state == 1 { call_cue(c.attempt, coin) } else { round_end_cue(c.all_answered, coin) };
                                let end = now + self.say_radio(i, cue, acts, ev);
                                c.line_end = Some(end);
                                end
                            }
                        };
                        if now < end {
                            mind.more.check = Some(c);
                            return;
                        }
                        c.line_end = None;
                    }
                    if ready {
                        c.ear_at = None;
                        if c.state == 1 {
                            ev.push(super::super::Event::Log(format!("t={now:.2} character {i} calls team {} on its radio (try {})", c.targets[c.at], c.attempt)));
                            acts.push(PlanAct::Call { caller: i, team: c.targets[c.at] });
                            mind.more.answered = false;
                            (c.state, c.deadline) = (2, now + CHECK_IN_WAIT);
                        } else {
                            if !c.all_answered {
                                ev.push(super::super::Event::Log(format!("t={now:.2} character {i} reports a problem: every radio goes on alert")));
                                acts.push(PlanAct::RaiseRadios { caller: i });
                            }
                            (c.state, c.first, c.given_up) = (0, now + interval, c.given_up);
                        }
                    }
                }
            }
            2 => {
                let answered = mind.more.answered;
                if answered || now >= c.deadline {
                    let team = c.targets[c.at];
                    if !answered {
                        if c.attempt >= CHECK_IN_TRIES {
                            c.all_answered = false;
                            c.given_up.push(team);
                        } else {
                            c.retry.push(team);
                        }
                    }
                    c.at += 1;
                    if c.at < c.targets.len() {
                        ev.push(super::super::Event::Log(format!("t={now:.2} character {i} calls team {} on its radio (try {})", c.targets[c.at], c.attempt)));
                        acts.push(PlanAct::Call { caller: i, team: c.targets[c.at] });
                        mind.more.answered = false;
                        c.deadline = now + CHECK_IN_WAIT;
                    } else {
                        c.attempt += 1;
                        if c.attempt > CHECK_IN_TRIES || c.retry.is_empty() {
                            (c.state, c.ear_at, c.line_end) = (3, None, None);
                        } else {
                            (c.targets, c.retry, c.at, c.state, c.ear_at, c.line_end) = (std::mem::take(&mut c.retry), Vec::new(), 0, 1, None, None);
                        }
                    }
                }
            }
            _ => {}
        }
        mind.more.check = Some(c);
    }

    /// `EscortHostage`: go to where the hostage stands, again every `ESCORT_REPUSH` seconds, and take him into the team within
    /// `ESCORT_TAKE`; then the walk with him is the route (`Mind::route`) until it is done
    #[allow(clippy::too_many_arguments)]
    fn escort_approach(&self, i: usize, mind: &mut Mind, key: (Option<usize>, usize), name: &str, feet: V3, rooms: &[u32], searches: &mut usize, acts: &mut Vec<PlanAct>, ev: &mut Vec<super::super::Event>) {
        let now = self.time;
        let Some(Step::Escort { walk, .. }) = mind.route().get(mind.step).cloned() else { return };
        let found = self.npcs.iter().position(|o| o.name.eq_ignore_ascii_case(name) && !o.health.is_dead());
        let hostage = found.filter(|&h| self.rules.as_ref().is_some_and(|r| r.hostages.iter().any(|x| x.npc == h)));
        let Some(h) = hostage else {
            // No such hostage, or none the rules know of: nothing to escort
            mind.finish_step();
            return;
        };
        let at = [self.npcs[h].pos[0], self.npcs[h].floor, self.npcs[h].pos[2]];
        if super::super::dist3(feet, at) < ESCORT_TAKE {
            ev.push(super::super::Event::Log(format!("t={now:.2} character {i} takes hostage {h} along")));
            mind.path.clear();
            mind.more.escort = Some(Escort { key, hostage: h, taken: true, walk, main_step: mind.step, main_loop: mind.loop_at, next_push: 0.0 });
            mind.step = 0;
            mind.loop_at = None;
            acts.push(PlanAct::Take { hostage: h, by: i });
            return;
        }
        let mut e = match mind.more.escort.take() {
            Some(e) if e.key == key => e,
            _ => Escort { key, hostage: h, taken: false, walk: Vec::new(), main_step: mind.step, main_loop: mind.loop_at, next_push: 0.0 },
        };
        if (now >= e.next_push || mind.path.is_empty()) && *searches > 0 {
            *searches -= 1;
            e.next_push = now + ESCORT_REPUSH;
            if let Some(path) = self.path_to(feet, rooms, at) {
                mind.path = path;
                mind.seek_until = None;
                mind.gait = mind.plan_gait().0;
            }
        }
        mind.more.escort = Some(e);
    }

    /// What a step did to others, done when each terrorist has had its tick
    pub(super) fn more_act(&mut self, act: PlanAct, ev: &mut Vec<super::super::Event>) {
        let now = self.time;
        let up = |n: &super::super::characters::Npc| !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| !m.surrendered());
        match act {
            // The leader of the team called answers the call at the head of its plan, unless sure of a deadly threat
            PlanAct::Call { caller, team } => {
                if let Some(l) = self.leader_of(team).filter(|&l| self.npcs[l].in_play() && up(&self.npcs[l])) {
                    let m = self.npcs[l].mind.as_mut().unwrap();
                    if m.threat != Threat::Deadly {
                        // With the radio's lines each call is one more to answer, the newest first; before, a call took the
                        // place of one not yet answered
                        if !self.radio_lines {
                            m.more.answers.clear();
                        }
                        m.more.answers.push(more::Answer { caller, ear_at: None, line_end: None });
                    }
                }
            }
            // The caller hears it; every other terrorist with a radio is raised to the answerer's alertness
            PlanAct::Answered { caller, by } => {
                if let Some(m) = self.npcs.get_mut(caller).and_then(|n| n.mind.as_mut()) {
                    m.more.answered = true;
                }
                let level = self.npcs[by].mind.as_ref().map_or(0, |m| m.alertness as u8);
                self.raise_radios(by, level);
                if self.radio_lines {
                    self.copy_threats(by);
                }
            }
            // A radio line: the speaker hears the near copy where he stands, every other body the far copy where it stands
            PlanAct::Radio { speaker, near, far } => {
                let at = self.npcs[speaker].pos;
                self.emit_voice(&near, at, self.side_of(super::super::SoundBy::Npc(speaker)), Some(speaker));
                ev.push(super::super::Event::Sound { name: near, at: Some(at), gain: 1.0, by: Some(super::super::SoundBy::Npc(speaker)) });
                let others = (0..self.npcs.len()).filter(|&k| k != speaker && !self.npcs[k].removed && self.npcs[k].in_play()).map(super::super::SoundBy::Npc)
                    .chain((0..self.players.len()).filter(|&p| self.players[p].active).map(super::super::SoundBy::Player)).collect::<Vec<_>>();
                for by in others {
                    let at = match by {
                        super::super::SoundBy::Npc(k) => self.npcs[k].pos,
                        super::super::SoundBy::Player(p) => self.players[p].player.pos,
                    };
                    self.emit_voice(&far, at, self.side_of(by), match by { super::super::SoundBy::Npc(k) => Some(k), _ => None });
                    ev.push(super::super::Event::Sound { name: far.clone(), at: Some(at), gain: 1.0, by: Some(by) });
                }
            }
            PlanAct::RaiseRadios { caller } => self.raise_radios(caller, Alertness::Alert as u8),
            PlanAct::Take { hostage, by } => {
                if let Some(h) = self.rules.as_mut().and_then(|r| r.hostages.iter_mut().find(|h| h.npc == hostage)) {
                    h.set_care(super::super::rules::Care::Taken(by));
                }
            }
            PlanAct::Release { hostage } => {
                if let Some(h) = self.rules.as_mut().and_then(|r| r.hostages.iter_mut().find(|h| h.npc == hostage)) {
                    h.set_care(super::super::rules::Care::Waiting);
                }
            }
            PlanAct::GiveUp(i) => {
                if let Some(mut mind) = self.npcs[i].mind.take() {
                    self.give_up(i, &mut mind, ev);
                    self.npcs[i].mind = Some(mind);
                }
            }
            _ => {}
        }
    }

    /// Terrorist `i` says the radio line of `cue` in his mission's voice: the seconds it lasts, 0 when the game lacks its
    /// files (nothing is said)
    fn say_radio(&self, i: usize, cue: usize, acts: &mut Vec<PlanAct>, ev: &mut Vec<super::super::Event>) -> f32 {
        let Some((near, far, seconds)) = self.radio_files.line(self.npcs[i].russian, cue) else { return 0.0 };
        ev.push(super::super::Event::Log(format!("t={:.2} character {i} says {near} on its radio", self.time)));
        acts.push(PlanAct::Radio { speaker: i, near, far });
        seconds
    }

    /// Every other man standing with a radio takes a copy of answerer `by`'s threats, each at most at level 2
    fn copy_threats(&mut self, by: usize) {
        let now = self.time;
        let Some(theirs) = self.npcs[by].mind.as_ref().map(|m| m.known.iter().filter(|k| k.level != 0).cloned().collect::<Vec<_>>()) else { return };
        for k in (0..self.npcs.len()).filter(|&k| k != by) {
            if !self.npcs[k].in_play() || self.npcs[k].health.is_dead() {
                continue;
            }
            let Some(m) = self.npcs[k].mind.as_mut().filter(|m| m.radio) else { continue };
            for t in &theirs {
                remember_slot_in(&mut m.known, t.sign, t.ty, t.level.min(RADIO_COPY_LEVEL), t.who, t.at, t.area, now);
            }
        }
    }

    /// Every terrorist with a radio, but `except`, is raised to alertness `level` with his team
    fn raise_radios(&mut self, except: usize, level: u8) {
        if level == 0 {
            return;
        }
        let teams: Vec<usize> = (0..self.npcs.len()).filter(|&k| k != except).filter(|&k| {
            let n = &self.npcs[k];
            n.in_play() && !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| m.radio && !m.surrendered())
        }).filter_map(|k| self.npcs[k].mind.as_ref().map(|m| m.team)).collect();
        for team in teams {
            self.make_aware(team, level);
        }
    }
}
