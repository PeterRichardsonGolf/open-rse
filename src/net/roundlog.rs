//! par+: splitscreen
//! The record a server keeps of a round, to judge the AI by: the noises that woke terrorists, every
//! living man once a second, shots as bursts, hits, kills, grenades, what each team is ordered to do
//! and what the AI says of itself. It reads the game after each tick and changes nothing in it; the
//! lines are written by a thread of their own (`eventlog::Writer`).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::eventlog::{Actor, Limits, Trace};
use crate::sim::squad::{Order, Squad};
use crate::sim::{Sim, dequantize};
use crate::telemetry::Sink;

type V3 = [f32; 3];

/// Seconds between the lines that say where every man is (engine: a reading of the file, not a rule)
const MEN_EVERY: f32 = 1.0;
/// A pause this long ends a burst, in seconds (engine: a reading of the file, not a rule)
const BURST_GAP: f32 = 0.5;
/// Seconds between the lines that say what the record costs (engine: a reading of the file)
const COST_EVERY: f32 = 60.0;

/// The rounds one man has fired without a pause, at one man, with one gun
struct Burst {
    start: f32,
    last: f32,
    gun: String,
    at: Option<Actor>,
    from: V3,
    rounds: u32,
}

impl Burst {
    fn line(&self, by: Actor) -> String {
        format!("{{\"t\":{:.2},\"event\":\"burst\",\"by\":\"{}\",\"gun\":{},\"rounds\":{},\"at\":{},\"from\":{},\"to\":{:.2}}}",
            self.start, by.id(), quote(&self.gun), self.rounds, self.at.map_or("null".to_string(), |a| format!("\"{}\"", a.id())), place(self.from), self.last)
    }
}

/// Shots of a round gathered into bursts
#[derive(Default)]
struct Bursts(BTreeMap<Actor, Burst>);

impl Bursts {
    /// A round fired at `t`: the line of the burst it ends, when it begins another
    fn shot(&mut self, t: f32, by: Actor, gun: &str, at: Option<Actor>, from: V3) -> Option<String> {
        if let Some(b) = self.0.get_mut(&by).filter(|b| t - b.last < BURST_GAP && b.gun == gun && b.at == at) {
            (b.last, b.rounds) = (t, b.rounds + 1);
            return None;
        }
        self.0.insert(by, Burst { start: t, last: t, gun: gun.to_string(), at, from, rounds: 1 }).map(|b| b.line(by))
    }

    /// The lines of the bursts that are over at `now`
    fn over(&mut self, now: f32) -> Vec<String> {
        let over: Vec<Actor> = self.0.iter().filter(|(_, b)| now - b.last >= BURST_GAP).map(|(&a, _)| a).collect();
        over.into_iter().filter_map(|a| self.0.remove(&a).map(|b| b.line(a))).collect()
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.chars().map(|c| if c == '"' || c == '\\' || (c as u32) < 0x20 { ' ' } else { c }).collect::<String>())
}

fn place(p: V3) -> String {
    format!("[{:.0},{:.0},{:.0}]", p[0], p[1], p[2])
}

/// What of a team's orders makes a new line when it changes
fn team_words(sim: &Sim, team: &Squad) -> String {
    let line = team.line(sim, None);
    let (order, point) = match team.order() {
        Order::Follow => ("Follow", None),
        Order::Hold => ("Hold", None),
        Order::Go { point, .. } => ("Go", Some(point)),
        Order::Stack { point, .. } => ("Stack", Some(point)),
    };
    let men: Vec<String> = team.members().iter().map(|m| format!("\"p{}\"", m.slot)).collect();
    format!("\"team\":{},\"step\":{},\"doing\":{},\"mode\":\"{:?}\",\"speed\":\"{:?}\",\"follow\":{},\"search\":{},\"order\":\"{order}\",\"to\":{},\"waypoint\":{},\"of\":{},\"men\":[{}]",
        line.number, quote(&line.step), quote(&line.action), line.mode, line.speed, team.team.follow, team.team.search.is_some(),
        point.map_or("null".to_string(), place), team.team.finished, team.team.planned, men.join(","))
}

/// The record of one server's game
pub struct RoundLog {
    sink: Sink,
    bursts: Bursts,
    next_men: f32,
    next_cost: f32,
    /// Each team's last line of orders, in `Squad::teams`'s order
    teams: Vec<String>,
    /// The ticks since the last line of cost, the time they took and the longest
    cost: (u32, Duration, Duration),
    last: f32,
}

impl RoundLog {
    pub fn create(path: &Path) -> std::io::Result<RoundLog> {
        let sink = Sink::to_file_with(path, Limits::default(), Some("{\"record\":\"split\"}".to_string()))?;
        Ok(RoundLog { sink, bursts: Bursts::default(), next_men: 0.0, next_cost: COST_EVERY, teams: Vec::new(), cost: (0, Duration::ZERO, Duration::ZERO), last: 0.0 })
    }

    fn line(&mut self, t: f32, line: String) {
        self.sink.line(t, line, false);
    }

    /// What the last tick did. `me` is the slot of the player who leads the first team
    pub fn tick(&mut self, sim: &mut Sim, squad: Option<&mut Squad>, me: usize) {
        let began = Instant::now();
        let now = sim.time;
        // A new round: the clock starts again
        if now < self.last {
            for line in self.bursts.over(f32::INFINITY) {
                self.line(self.last, line);
            }
            (self.next_men, self.next_cost) = (0.0, COST_EVERY);
            self.teams.clear();
        }
        self.last = now;

        for note in std::mem::take(&mut sim.door_notes.list) {
            let note_at = note.t;
            self.sink.door(note_at, crate::sim::doornote::tally_note(sim, me, &note));
        }
        self.sink.tick_tallies(f64::from(now), now);
        for trace in std::mem::take(&mut sim.trace) {
            let (t, line) = match trace {
                Trace::Shot { t, shooter, from, weapon, line, .. } => (t, self.bursts.shot(t, shooter, &weapon, line.and_then(|l| l.aimed_at), from)),
                // The shooter's line is long, and the burst and the men's lines say most of it
                Trace::Hit { t, shooter, victim, weapon, dist, part, effect, result, hp, .. } => (t, Some(Trace::Hit { t, shooter, victim, weapon, dist, part, effect, result, hp, line: None }.to_json())),
                other => (other.time(), Some(other.to_json())),
            };
            if let Some(line) = line {
                self.line(t, line);
            }
        }
        for line in self.bursts.over(now) {
            self.line(now, line);
        }

        if let Some(squad) = squad {
            // Every team's own events are handed to the first team's list each tick
            for e in squad.events.drain(..) {
                self.sink.push(&e);
            }
            // (the stand-in of a team nobody is in has no number)
            for (k, team) in squad.teams().enumerate().filter(|(_, t)| t.team.number != u32::MAX) {
                let words = team_words(sim, team);
                if self.teams.get(k) != Some(&words) {
                    self.sink.line(now, format!("{{\"t\":{now:.2},\"event\":\"team_orders\",{words}}}"), false);
                    self.teams.resize(self.teams.len().max(k + 1), String::new());
                    self.teams[k] = words;
                }
            }
        }

        if now >= self.next_men {
            self.next_men = now + MEN_EVERY;
            self.men(sim);
        }

        let took = began.elapsed();
        self.cost = (self.cost.0 + 1, self.cost.1 + took, self.cost.2.max(took));
        if now >= self.next_cost {
            self.next_cost = now + COST_EVERY;
            self.cost_line(now);
        }
    }

    /// A short line for every living operative and every living terrorist
    fn men(&mut self, sim: &Sim) {
        let now = sim.time;
        let man = |id: Actor, at: V3, face: f32, hp: f32, gun: &str, rounds: u32| {
            format!("{{\"t\":{now:.2},\"man\":\"{}\",\"at\":{},\"face\":{:.0},\"hp\":{hp:.0},\"gun\":{},\"rounds\":{rounds}}}", id.id(), place(at), face.rem_euclid(360.0), quote(gun))
        };
        for (slot, p) in sim.players.iter().enumerate().filter(|(_, p)| p.active && p.respawn_at.is_none() && p.hp > 0.0) {
            let gun = p.arms.weapon().map_or("default", |w| if w.file.is_empty() { &w.id } else { &w.file });
            let line = man(Actor::Player(slot), p.player.pos, dequantize(p.look.0), p.hp, gun, p.ammo);
            self.line(now, line);
        }
        for (i, n) in sim.npcs.iter().enumerate().filter(|(i, n)| n.in_play() && !n.health.is_dead() && !sim.is_hostage(*i)) {
            if !n.terrorist && n.mind.is_none() {
                continue;
            }
            let gun = n.weapon.and_then(|w| sim.characters.as_ref()?.weapons.get(w)).map_or("unarmed", |w| w.0.trim_end_matches(".wpn"));
            let line = man(Actor::Npc(i), [n.pos[0], n.floor, n.pos[2]], n.yaw, n.health.hp, gun, n.mind.as_ref().map_or(0, |m| m.ammo));
            self.line(now, line);
        }
    }

    fn cost_line(&mut self, now: f32) {
        let (ticks, total, most) = std::mem::replace(&mut self.cost, (0, Duration::ZERO, Duration::ZERO));
        if ticks > 0 {
            let mean = total.as_secs_f64() * 1e6 / f64::from(ticks);
            let line = format!("{{\"t\":{now:.2},\"event\":\"log_cost\",\"ticks\":{ticks},\"mean_us\":{mean:.0},\"max_us\":{}}}", most.as_micros());
            self.line(now, line);
        }
    }

    /// Writes what is still held, and waits (a second at most) until it is on disk
    pub fn flush(&mut self) {
        let now = self.last;
        for line in self.bursts.over(f32::INFINITY) {
            self.line(now, line);
        }
        self.sink.finish_tallies(now);
        self.cost_line(now);
        self.sink.flush();
    }
}

impl Drop for RoundLog {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_without_a_pause_at_one_man_are_one_burst() {
        let mut b = Bursts::default();
        let (me, him) = (Actor::Player(2), Some(Actor::Npc(7)));
        for k in 0..5 {
            assert_eq!(b.shot(1.0 + k as f32 * 0.1, me, "m4", him, [1.0, 2.0, 3.0]), None);
        }
        assert!(b.over(1.6).is_empty(), "the burst may still go on");
        assert_eq!(b.over(2.0), ["{\"t\":1.00,\"event\":\"burst\",\"by\":\"p2\",\"gun\":\"m4\",\"rounds\":5,\"at\":\"n7\",\"from\":[1,2,3],\"to\":1.40}"]);
        // Another man to shoot at, or another gun, is another burst
        b.shot(3.0, me, "m4", him, [0.0; 3]);
        let ended = b.shot(3.1, me, "m4", None, [0.0; 3]).expect("the first ends");
        assert!(ended.contains("\"rounds\":1") && ended.contains("\"at\":\"n7\""), "{ended}");
        assert!(b.shot(3.2, me, "pistol", None, [0.0; 3]).is_some_and(|l| l.contains("\"at\":null")));
    }
}
