//! What the teammates and the terrorists did, as lines for a file (`events.jsonl`) that whoever
//! tests the AI reads: who died and how, who saw whom first, who got stuck, what orders did, and
//! who fell behind. The squad notes the events only it can see; `AiWatch` reads the rest from
//! the game's state after each tick.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use crate::sim::squad::Squad;
use crate::sim::{Event, Sim, dequantize};

type V3 = [f32; 3];

/// How far behind the one ahead a member is when it counts as left behind
pub const GAP_AT: f32 = 800.0;
/// How many seconds of events a mark keeps
pub const TAIL_SECONDS: f32 = 30.0;

#[derive(Clone, Debug, PartialEq)]
pub enum AiEvent {
    /// A member died: who killed them (a terrorist's number), from how far, whether the member
    /// had seen that terrorist before, how long it had been fighting, the shots it fired in
    /// that time, and how far off the terrorist its view was turned (degrees)
    MemberDeath { t: f32, slot: usize, killer: Option<usize>, distance: f32, saw_first: bool, engaged: f32, shots: u32, off_angle: f32 },
    /// A terrorist and a member each first knew of the other: `by` says which did first, or both
    FirstContact { t: f32, by: &'static str, slot: usize, npc: usize, distance: f32 },
    /// A member made no progress for `secs`, and was put back near the one it follows or not
    MemberStuck { t: f32, slot: usize, at: V3, secs: f32, put_back: bool },
    /// An order was given, finished, or refused
    Order { t: f32, order: &'static str, done: bool, refused: bool, why: String },
    /// A member is more than `GAP_AT` behind the one it follows
    MemberGap { t: f32, slot: usize, distance: f32 },
    /// The player's control passed from one operative to another, because the first fell
    /// ("death") or the player chose to ("switch")
    Takeover { t: f32, from: usize, to: usize, why: &'static str, team: u32 },
    /// A tap or a double tap of the smart-command button was read, and what the crosshair was on:
    /// "teammate", "door", "floor", "nothing" or "refused"; the order event says if it was refused (no way to it)
    LbTap { t: f32, tap_kind: &'static str, picked: &'static str },
    /// A team's step was ordered, carried out, given up or noted: `what` says which ("ordered",
    /// "done", "skipped", "info"; "given" for a go code)
    Team { t: f32, team: u32, step: String, what: &'static str, detail: String },
}

fn text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn at(p: V3) -> String {
    format!("[{:.0},{:.0},{:.0}]", p[0], p[1], p[2])
}

impl AiEvent {
    /// The game time it happened
    pub fn time(&self) -> f32 {
        match self {
            AiEvent::MemberDeath { t, .. } | AiEvent::FirstContact { t, .. } | AiEvent::MemberStuck { t, .. } | AiEvent::Order { t, .. } | AiEvent::MemberGap { t, .. } | AiEvent::Takeover { t, .. } | AiEvent::LbTap { t, .. } | AiEvent::Team { t, .. } => *t,
        }
    }

    /// One line of JSON
    pub fn to_json(&self) -> String {
        match self {
            AiEvent::MemberDeath { t, slot, killer, distance, saw_first, engaged, shots, off_angle } => format!(
                "{{\"t\":{t:.2},\"event\":\"member_death\",\"member\":{slot},\"killer\":{},\"distance\":{distance:.0},\"saw_first\":{saw_first},\"engaged\":{engaged:.1},\"shots\":{shots},\"off_angle\":{off_angle:.0}}}",
                killer.map_or("null".to_string(), |k| k.to_string())),
            AiEvent::FirstContact { t, by, slot, npc, distance } => format!(
                "{{\"t\":{t:.2},\"event\":\"first_contact\",\"first\":{},\"member\":{slot},\"terrorist\":{npc},\"distance\":{distance:.0}}}", text(by)),
            AiEvent::MemberStuck { t, slot, at: p, secs, put_back } => format!(
                "{{\"t\":{t:.2},\"event\":\"member_stuck\",\"member\":{slot},\"at\":{},\"seconds\":{secs:.0},\"put_back\":{put_back}}}", at(*p)),
            AiEvent::Order { t, order, done, refused, why } => format!(
                "{{\"t\":{t:.2},\"event\":\"order\",\"order\":{},\"done\":{done},\"refused\":{refused},\"why\":{}}}", text(order), text(why)),
            AiEvent::MemberGap { t, slot, distance } => format!(
                "{{\"t\":{t:.2},\"event\":\"member_gap\",\"member\":{slot},\"distance\":{distance:.0}}}"),
            AiEvent::Takeover { t, from, to, why, team } => format!(
                "{{\"t\":{t:.2},\"event\":\"takeover\",\"from\":{from},\"to\":{to},\"why\":{},\"team\":{team}}}", text(why)),
            AiEvent::LbTap { t, tap_kind, picked } => format!(
                "{{\"t\":{t:.2},\"event\":\"lb_tap\",\"tap_kind\":{},\"picked\":{}}}", text(tap_kind), text(picked)),
            AiEvent::Team { t, team, step, what, detail } => format!(
                "{{\"t\":{t:.2},\"event\":\"team_step\",\"team\":{team},\"step\":{},\"what\":{},\"detail\":{}}}", text(step), text(what), text(detail)),
        }
    }
}

/// The most lines of the round's kill feed that are kept
pub const FEED_LINES: usize = 400;

/// Where the events go: the last `TAIL_SECONDS` in memory, for a mark, and all of them in a file,
/// which a thread of its own writes (see `eventlog::Writer`), so that a frame never waits for the disk
#[derive(Default)]
pub struct Sink {
    tail: VecDeque<(f32, String)>,
    file: Option<crate::eventlog::Writer>,
    /// The round's kills, a line each, for the F2 dump
    feed: Vec<String>,
    pub count: usize,
}

impl Sink {
    /// A sink that also writes every event to `path`, as `limits` say, with `header` (a JSON
    /// object) naming the session in each file after the first
    pub fn to_file_with(path: &Path, limits: crate::eventlog::Limits, header: Option<String>) -> std::io::Result<Sink> {
        Ok(Sink { file: Some(crate::eventlog::Writer::open(path, limits, header)?), ..Sink::default() })
    }

    /// A sink that also writes every event to `path`
    pub fn to_file(path: &Path) -> std::io::Result<Sink> {
        Sink::to_file_with(path, crate::eventlog::Limits::default(), None)
    }

    pub fn push(&mut self, event: &AiEvent) {
        self.line(event.time(), event.to_json(), true);
    }

    /// A line of the file, whole. With `recent` it is also kept for `recent` and `tail` (the AI
    /// events, kills and the like, not every shot).
    pub fn line(&mut self, t: f32, line: String, recent: bool) {
        if recent {
            self.tail.push_back((t, line.clone()));
        }
        if let Some(file) = self.file.as_ref() {
            file.send(line);
        }
        self.count += 1;
    }

    /// Adds a kill to the round's feed
    pub fn feed(&mut self, line: String) {
        if self.feed.len() >= FEED_LINES {
            self.feed.remove(0);
        }
        self.feed.push(line);
    }

    /// The round's kills so far, oldest first
    pub fn kill_feed(&self) -> &[String] {
        &self.feed
    }

    /// A new round: the feed starts again
    pub fn clear_feed(&mut self) {
        self.feed.clear();
    }

    /// Whether it writes a file
    pub fn writes(&self) -> bool {
        self.file.is_some()
    }

    /// Waits until what was sent is on disk (a second at most): before the game ends
    pub fn flush(&self) {
        if let Some(file) = self.file.as_ref() {
            file.flush();
        }
    }

    /// The last `n` events as lines of JSON, oldest first
    pub fn recent(&self, n: usize) -> Vec<String> {
        let skip = self.tail.len().saturating_sub(n);
        self.tail.iter().skip(skip).map(|(_, l)| l.clone()).collect()
    }

    /// The events of the last `TAIL_SECONDS` before `now`, a line each
    pub fn tail(&mut self, now: f32) -> String {
        while self.tail.front().is_some_and(|(t, _)| now - t > TAIL_SECONDS) {
            self.tail.pop_front();
        }
        self.tail.iter().map(|(_, l)| format!("{l}\n")).collect()
    }
}

/// What it tracks of each member between ticks
#[derive(Default)]
struct Track {
    /// When it began fighting what it fights, and the shots it has fired since
    engaged: Option<(f32, u32)>,
    /// The terrorists it has seen
    seen: HashSet<usize>,
    dead: bool,
}

/// Reads the game after each tick for the events the squad does not note itself
#[derive(Default)]
pub struct AiWatch {
    tracks: HashMap<usize, Track>,
    /// The terrorists already met
    met: HashSet<usize>,
}

fn dist(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The angle between two headings, in degrees, 0 to 180
fn off(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    if d > 180.0 { 360.0 - d } else { d }
}

impl AiWatch {
    /// What the tick that `events` came from changed: first contacts and member deaths
    pub fn observe(&mut self, sim: &Sim, squad: &Squad, human: usize, events: &[Event]) -> Vec<AiEvent> {
        let now = sim.time;
        let mut out = Vec::new();
        for m in squad.members() {
            let tr = self.tracks.entry(m.slot).or_default();
            if tr.dead {
                continue;
            }
            tr.seen.extend(m.seen().iter().copied());
            match (m.target(), tr.engaged) {
                (Some(_), None) => tr.engaged = Some((now, 0)),
                (None, Some(_)) => tr.engaged = None,
                _ => {}
            }
            if let Some((_, shots)) = tr.engaged.as_mut() {
                *shots += events.iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == m.slot)).count() as u32;
            }
        }
        // Who knew of whom first: a member saw the terrorist, or the terrorist took a team
        // member for its target
        let friends: Vec<usize> = squad.members().iter().map(|m| m.slot).chain([human]).collect();
        for (i, n) in sim.npcs.iter().enumerate() {
            let Some(mind) = n.mind.as_ref() else { continue };
            if n.health.is_dead() || self.met.contains(&i) {
                continue;
            }
            let seen_by = squad.members().iter().find(|m| m.seen().contains(&i) || m.target() == Some(i));
            let sees = mind.target.filter(|t| friends.contains(t));
            let (by, slot) = match (seen_by, sees) {
                (None, None) => continue,
                (Some(m), None) => ("member", m.slot),
                (None, Some(t)) => ("terrorist", t),
                (Some(m), Some(_)) => ("both", m.slot),
            };
            self.met.insert(i);
            let feet = [n.pos[0], n.floor, n.pos[2]];
            out.push(AiEvent::FirstContact { t: now, by, slot, npc: i, distance: dist(feet, sim.players[slot].player.pos) });
        }
        for event in events {
            let Event::Kill { victim, .. } = event else { continue };
            if !squad.members().iter().any(|m| m.slot == *victim) {
                continue;
            }
            let Some(tr) = self.tracks.get_mut(victim) else { continue };
            if std::mem::replace(&mut tr.dead, true) {
                continue;
            }
            let at = sim.players[*victim].player.pos;
            // The terrorist whose shot ended near them, else the one that had them as its target
            let killer = events.iter().find_map(|e| match e {
                Event::CharacterShot { npc, end, .. } if dist(*end, [at[0], at[1] + 90.0, at[2]]) < 150.0 => Some(*npc),
                _ => None,
            }).or_else(|| {
                sim.npcs.iter().enumerate().filter(|(_, n)| n.mind.as_ref().is_some_and(|k| k.target == Some(*victim)))
                    .min_by(|a, b| dist(a.1.pos, at).total_cmp(&dist(b.1.pos, at))).map(|(i, _)| i)
            });
            let (distance, bearing) = killer.and_then(|k| sim.npcs.get(k)).map_or((0.0, None), |n| {
                let d = [n.pos[0] - at[0], n.pos[2] - at[2]];
                (dist(n.pos, at), Some(d[0].atan2(d[1]).to_degrees()))
            });
            let facing = dequantize(sim.players[*victim].look.0);
            let (engaged, shots) = tr.engaged.map_or((0.0, 0), |(start, shots)| (now - start, shots));
            out.push(AiEvent::MemberDeath {
                t: now, slot: *victim, killer, distance,
                saw_first: killer.is_some_and(|k| tr.seen.contains(&k)),
                engaged, shots,
                off_angle: bearing.map_or(0.0, |b| off(facing, b)),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_json_lines() {
        let e = AiEvent::MemberDeath { t: 12.345, slot: 2, killer: Some(5), distance: 812.4, saw_first: false, engaged: 3.26, shots: 14, off_angle: 97.0 };
        assert_eq!(e.to_json(), "{\"t\":12.35,\"event\":\"member_death\",\"member\":2,\"killer\":5,\"distance\":812,\"saw_first\":false,\"engaged\":3.3,\"shots\":14,\"off_angle\":97}");
        let e = AiEvent::Order { t: 1.0, order: "go", done: false, refused: true, why: "no \"floor\"\nthere".to_string() };
        assert_eq!(e.to_json(), "{\"t\":1.00,\"event\":\"order\",\"order\":\"go\",\"done\":false,\"refused\":true,\"why\":\"no \\\"floor\\\" there\"}");
        let e = AiEvent::MemberStuck { t: 2.0, slot: 1, at: [1.4, -2.6, 3.0], secs: 5.0, put_back: true };
        assert!(e.to_json().contains("\"at\":[1,-3,3]") && e.to_json().contains("\"put_back\":true"));
        let e = AiEvent::MemberDeath { t: 0.0, slot: 1, killer: None, distance: 0.0, saw_first: true, engaged: 0.0, shots: 0, off_angle: 0.0 };
        assert!(e.to_json().contains("\"killer\":null"));
        assert!(AiEvent::FirstContact { t: 0.0, by: "both", slot: 1, npc: 2, distance: 3.0 }.to_json().contains("\"first\":\"both\""));
        assert!(AiEvent::MemberGap { t: 0.0, slot: 1, distance: 900.0 }.to_json().contains("member_gap"));
        assert_eq!(AiEvent::LbTap { t: 1.0, tap_kind: "double", picked: "floor" }.to_json(), "{\"t\":1.00,\"event\":\"lb_tap\",\"tap_kind\":\"double\",\"picked\":\"floor\"}");
        assert_eq!(AiEvent::Takeover { t: 3.0, from: 0, to: 1, why: "death", team: 2 }.to_json(), "{\"t\":3.00,\"event\":\"takeover\",\"from\":0,\"to\":1,\"why\":\"death\",\"team\":2}");
    }

    #[test]
    fn the_sink_keeps_the_last_thirty_seconds_and_writes_them_all() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("events.jsonl");
        let mut sink = Sink::to_file(&path).unwrap();
        for t in [1.0, 10.0, 45.0] {
            sink.push(&AiEvent::MemberGap { t, slot: 1, distance: 900.0 });
        }
        assert_eq!(sink.tail(30.0).lines().count(), 3);
        let tail = sink.tail(50.0);
        assert_eq!(tail.lines().count(), 1, "{tail}");
        assert!(tail.contains("\"t\":45.00"));
        sink.flush();
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 3);
        assert_eq!(sink.count, 3);
        assert_eq!(sink.recent(2).len(), 1, "only the last thirty seconds are kept");
        assert!(sink.recent(2)[0].contains("\"t\":45.00"));
    }

    #[test]
    fn headings_are_compared_round_the_circle() {
        assert_eq!(off(10.0, 350.0), 20.0);
        assert_eq!(off(-170.0, 170.0), 20.0);
        assert_eq!(off(0.0, 180.0), 180.0);
        assert_eq!(off(90.0, 90.0), 0.0);
    }
}
