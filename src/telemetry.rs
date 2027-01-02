//! What the teammates and the terrorists did, as lines for a file (`events.jsonl`) that whoever
//! tests the AI reads: who died and how, who saw whom first, who got stuck, what orders did, and
//! who fell behind. The squad notes the events only it can see; `AiWatch` reads the rest from
//! the game's state after each tick.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use crate::sim::squad::Squad;
use crate::sim::{Event, Sim, dequantize};

type V3 = [f32; 3];

/// The most lines kept for `recent` and `tail`, however busy the time: a bound on memory, far more than a mark saves
const TAIL_LINES: usize = 4096;

/// How far behind the one ahead a member is when it counts as left behind
pub const GAP_AT: f32 = 800.0;
/// How many seconds of events a mark keeps
pub const TAIL_SECONDS: f32 = 30.0;

#[derive(Clone, Debug, PartialEq)]
pub enum AiEvent {
    /// A mission's vehicle: `what` is "boarded", "started", "step", "braking", "stopped",
    /// "passenger_out" or "man_killed", `man` the character it concerns, `why` its reason
    Vehicle { t: f32, vehicle: String, what: &'static str, man: Option<usize>, why: &'static str, step: usize },
    /// An inactive team was woken: its name, and the character whose plan step did it
    TeamWoken { t: f32, team: String, by: usize },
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
    Team { t: f32, team: u32, step: String, what: &'static str, detail: String, point: [usize; 2], leader: Option<V3> },
    /// The team's record of what it sensed changed: `what` is "new", "lost", "shot_at",
    /// "man_down" or "forgot"; `contact` the record's number, `npc` the terrorist only when one
    /// was seen, `by` the member who sensed it (or was shot at, or fell), `how` "seen", "heard"
    /// or "shot_from" for a new contact, and `at` where (for "forgot", where it was last)
    Contact { t: f32, team: u32, what: &'static str, contact: Option<u32>, npc: Option<usize>, by: Option<usize>, how: Option<&'static str>, at: V3 },
    /// An elite operative's legs changed what they do: "follow", "entry", "take_cover", "evade"
    /// or "cover_mate" (see `brain::utility::Behaviour`); or "shooter" when he begins to answer a
    /// shooter he does not see, and the behaviour his legs hold when that ends
    Behaviour { t: f32, slot: usize, what: &'static str },
    /// An elite member's new contact beyond today's reach: how far the terrorist is, how far this man could have
    /// made it, and what set that ("range", "130m", "far_clip" or "fog")
    Sight { t: f32, slot: usize, npc: usize, distance: f32, reach: f32, cap: &'static str },
    /// An elite team's stop on its plan for a terrorist far off: who had him first, and `what` happened ("start",
    /// "leave", or why it ended: "down", "lost", "no_shot", "cap" or "order")
    FarStop { t: f32, slot: usize, npc: usize, what: &'static str },
    /// Rounds an elite member fired: `path` is what pulled the trigger ("fight", "push", "suppression" or "other"), `range`
    /// and `spread` (the radius at that range) in units, `head_only` whether no round could reach the man's chest, `stopped`
    /// whether he stood to fire
    Rounds { t: f32, slot: usize, rounds: u32, path: &'static str, range: f32, spread: f32, head_only: bool, stopped: bool },
    /// A man passing people (`Sim::human_collision`): `what` is "yield" (`who` steps aside for `whom`) or
    /// "collision_off" (`who`, stuck against someone, walks through people for a while). Men are "p<slot>" or
    /// "n<character>".
    People { t: f32, tick: u32, what: &'static str, who: String, whom: Option<String> },
    /// A hostage with a man to follow who has not moved for a while (`moved` false), and the same one going on (`moved`
    /// true): where she is, the area she is followed in, whether the stuck rule is on and has her, whether the last way
    /// looked for was found and its first point, and where the man is
    Hostage { t: f32, npc: usize, moved: bool, at: V3, area: Option<(usize, usize)>, stuck_rule: bool, stuck: bool, way: Option<V3>, man: V3 },
    /// A following hostage gets on (`gets_on`) or off a ladder, at its top or foot
    HostageLadder { t: f32, npc: usize, gets_on: bool, top: bool, ladder: String, at: V3 },
    /// A team's file, every `FILE_EVERY` seconds: its point man (the player on his own team, else the first man up),
    /// the terrorist the team is fighting if any, and each man's distance ahead of the point man along the way the
    /// point man faces (behind is below 0), his distance from him, and his line of fire to that terrorist:
    /// "clear", "wall", or "friend p<slot>" (a friend stands across it); none with no terrorist
    File { t: f32, point: usize, threat: Option<usize>, men: Vec<FileMan> },
    /// A man came from behind the point man to ahead of him; `why` is what the point man was doing:
    /// "shooting", "reloading", "stalled" (he had not moved) or "none"
    PassedPoint { t: f32, point: usize, who: usize, why: &'static str },
    /// A friend stood across a shot an operative fired: how far along the shot and how far off its line
    FireLine { t: f32, shooter: usize, blocker: usize, along: f32, off: f32 },
}

/// One man of a team's file (`AiEvent::File`)
#[derive(Clone, Debug, PartialEq)]
pub struct FileMan {
    pub slot: usize,
    pub ahead: f32,
    pub apart: f32,
    pub line: Option<&'static str>,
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
            AiEvent::MemberDeath { t, .. } | AiEvent::FirstContact { t, .. } | AiEvent::MemberStuck { t, .. } | AiEvent::Order { t, .. } | AiEvent::MemberGap { t, .. } | AiEvent::Takeover { t, .. } | AiEvent::LbTap { t, .. } | AiEvent::Team { t, .. } | AiEvent::Contact { t, .. } | AiEvent::Behaviour { t, .. } | AiEvent::Sight { t, .. } | AiEvent::FarStop { t, .. } | AiEvent::Rounds { t, .. } | AiEvent::People { t, .. } | AiEvent::File { t, .. } | AiEvent::PassedPoint { t, .. } | AiEvent::FireLine { t, .. } | AiEvent::Hostage { t, .. } | AiEvent::HostageLadder { t, .. } | AiEvent::Vehicle { t, .. } | AiEvent::TeamWoken { t, .. } => *t,
        }
    }

    /// One line of JSON
    pub fn to_json(&self) -> String {
        match self {
            AiEvent::TeamWoken { t, team, by } => format!("{{\"t\":{t:.2},\"event\":\"team_woken\",\"team\":{},\"by\":{by}}}", text(team)),
            AiEvent::Vehicle { t, vehicle, what, man, why, step } => format!(
                "{{\"t\":{t:.2},\"event\":\"vehicle\",\"vehicle\":{},\"what\":{},\"man\":{},\"why\":{},\"step\":{step}}}",
                text(vehicle), text(what), man.map_or("null".to_string(), |m| text(&format!("n{m}"))), text(why)),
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
            AiEvent::Team { t, team, step, what, detail, point, leader } => format!(
                "{{\"t\":{t:.2},\"event\":\"team_step\",\"team\":{team},\"step\":{},\"what\":{},\"detail\":{},\"point\":[{},{}],\"leader\":{}}}",
                text(step), text(what), text(detail), point[0], point[1], leader.map_or("null".to_string(), at)),
            AiEvent::Contact { t, team, what, contact, npc, by, how, at: p } => format!(
                "{{\"t\":{t:.2},\"event\":\"contact\",\"team\":{team},\"what\":{},\"contact\":{},\"npc\":{},\"by\":{},\"how\":{},\"at\":{}}}",
                text(what), contact.map_or("null".to_string(), |c| c.to_string()), npc.map_or("null".to_string(), |n| text(&format!("n{n}"))),
                by.map_or("null".to_string(), |b| text(&format!("p{b}"))), how.map_or("null".to_string(), text), at(*p)),
            AiEvent::Rounds { t, slot, rounds, path, range, spread, head_only, stopped } => format!(
                "{{\"t\":{t:.2},\"event\":\"rounds\",\"slot\":{},\"rounds\":{rounds},\"path\":{},\"range\":{range:.0},\"spread\":{spread:.0},\"head_only\":{head_only},\"stopped\":{stopped}}}", text(&format!("p{slot}")), text(path)),
            AiEvent::Sight { t, slot, npc, distance, reach, cap } => format!(
                "{{\"t\":{t:.2},\"event\":\"team_sight\",\"who\":{},\"whom\":{},\"distance\":{distance:.0},\"reach\":{reach:.0},\"cap\":{}}}", text(&format!("p{slot}")), text(&format!("n{npc}")), text(cap)),
            AiEvent::FarStop { t, slot, npc, what } => format!(
                "{{\"t\":{t:.2},\"event\":\"far_stop\",\"who\":{},\"whom\":{},\"what\":{}}}", text(&format!("p{slot}")), text(&format!("n{npc}")), text(what)),
            AiEvent::Behaviour { t, slot, what } => format!(
                "{{\"t\":{t:.2},\"event\":\"behaviour\",\"slot\":{},\"what\":{}}}", text(&format!("p{slot}")), text(what)),
            AiEvent::People { t, tick, what, who, whom } => format!(
                "{{\"t\":{t:.2},\"event\":\"people\",\"tick\":{tick},\"what\":{},\"who\":{},\"whom\":{}}}",
                text(what), text(who), whom.as_deref().map_or("null".to_string(), text)),
            AiEvent::Hostage { t, npc, moved, at: p, area, stuck_rule, stuck, way, man } => format!(
                "{{\"t\":{t:.2},\"event\":{},\"hostage\":{},\"at\":{},\"area\":{},\"stuck_rule\":{stuck_rule},\"stuck\":{stuck},\"way\":{},\"first\":{},\"man\":{}}}",
                text(if *moved { "hostage_moves" } else { "hostage_stop" }), text(&format!("n{npc}")), at(*p),
                area.map_or("null".to_string(), |(r, a)| format!("[{r},{a}]")), way.is_some(), way.map_or("null".to_string(), at), at(*man)),
            AiEvent::HostageLadder { t, npc, gets_on, top, ladder, at: p } => format!(
                "{{\"t\":{t:.2},\"event\":{},\"hostage\":{},\"ladder\":{},\"end\":{},\"at\":{}}}",
                text(if *gets_on { "hostage_gets_on_ladder" } else { "hostage_gets_off_ladder" }), text(&format!("n{npc}")), text(ladder), text(if *top { "top" } else { "foot" }), at(*p)),
            AiEvent::File { t, point, threat, men } => {
                let men: Vec<String> = men.iter().map(|m| format!(
                    "{{\"who\":{},\"ahead\":{:.0},\"apart\":{:.0},\"line\":{}}}",
                    text(&format!("p{}", m.slot)), m.ahead, m.apart, m.line.map_or("null".to_string(), |l| text(l)))).collect();
                format!("{{\"t\":{t:.2},\"event\":\"file\",\"point\":{},\"threat\":{},\"men\":[{}]}}",
                    text(&format!("p{point}")), threat.map_or("null".to_string(), |n| text(&format!("n{n}"))), men.join(","))
            }
            AiEvent::PassedPoint { t, point, who, why } => format!(
                "{{\"t\":{t:.2},\"event\":\"passed_point\",\"point\":{},\"who\":{},\"why\":{}}}",
                text(&format!("p{point}")), text(&format!("p{who}")), text(why)),
            AiEvent::FireLine { t, shooter, blocker, along, off } => format!(
                "{{\"t\":{t:.2},\"event\":\"fire_line\",\"shooter\":{},\"blocker\":{},\"along\":{along:.0},\"off\":{off:.0}}}",
                text(&format!("p{shooter}")), text(&format!("p{blocker}"))),
        }
    }
}

/// The most lines of the round's kill feed that are kept
pub const FEED_LINES: usize = 400;

/// A line for each man a hunt started in a fire team (`sim::hunt_spawn`): his team and where he started
pub fn fire_team_lines(t: f32, npcs: &[crate::sim::characters::Npc]) -> Vec<String> {
    npcs.iter().filter_map(|n| n.fire_team.map(|team| format!("{{\"t\":{t:.2},\"event\":\"fire_team\",\"man\":{},\"team\":{team},\"start\":{}}}", text(&n.name), at(n.pos)))).collect()
}

/// How a hunt's fire teams were started
pub fn hunt_start_line(t: f32, npcs: &[crate::sim::characters::Npc]) -> Option<String> {
    let men: Vec<(bool, f32)> = npcs.iter().filter_map(|n| n.start_sight).collect();
    let shown = men.iter().filter(|m| m.0).count();
    let clear = men.iter().map(|m| m.1).reduce(f32::min)?;
    Some(format!("{{\"t\":{t:.2},\"event\":\"hunt_start\",\"hidden\":{},\"in_sight\":{shown},\"zone_clear_m\":{:.0}}}", men.len() - shown, clear / crate::waypoint::UNITS_PER_METRE))
}

/// The mark's name in a line: a path under the data folder as its last two parts, so no line holds
/// a home folder
pub fn mark_label(stem: &str) -> String {
    let path = Path::new(stem);
    if !path.is_absolute() {
        return stem.to_string();
    }
    let mut last: Vec<String> = path.components().rev().take(2).map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    last.reverse();
    last.join("/")
}

/// A mark or a dump was asked for, to be written as `<stem>.png` and `.txt`
pub fn mark_line(t: f32, stem: &str) -> String {
    format!("{{\"t\":{t:.2},\"event\":\"mark\",\"stem\":{}}}", text(&mark_label(stem)))
}

/// What of a mark's files were written
pub fn mark_saved_line(t: f32, stem: &str, ok: &[&str], failed: &[String]) -> String {
    let ok: Vec<String> = ok.iter().map(|s| text(s)).collect();
    let failed: Vec<String> = failed.iter().map(|s| text(s)).collect();
    format!("{{\"t\":{t:.2},\"event\":\"mark_saved\",\"stem\":{},\"ok\":[{}],\"failed\":[{}]}}", text(&mark_label(stem)), ok.join(","), failed.join(","))
}

/// par+: rainbow_ai
/// One press of a key bound to a team order, and what became of it
struct OrderPress {
    key: &'static str,
    order: &'static str,
    outcome: &'static str,
}

/// How many presses an F2 dump shows
const PRESSES_SHOWN: usize = 10;

/// par+: rainbow_ai
/// The presses of the keys that give the teams orders: each ends as one line of the events file, whether the order reached the
/// squad or was dropped on the way, with the reason
#[derive(Default)]
pub struct OrderPresses {
    /// Given, and not yet taken by the squad
    waiting: Vec<OrderPress>,
    /// Settled, and not yet written
    settled: Vec<OrderPress>,
    /// The last written, with their times
    recent: VecDeque<(f32, OrderPress)>,
}

impl OrderPresses {
    /// A press whose order waits for the squad
    pub fn pressed(&mut self, key: &'static str, order: &'static str) {
        self.waiting.push(OrderPress { key, order, outcome: "" });
    }

    /// A press that goes no further, for this reason
    pub fn dropped(&mut self, key: &'static str, order: &'static str, outcome: &'static str) {
        self.settled.push(OrderPress { key, order, outcome });
    }

    /// The oldest press waiting with `order` comes to this. None waits for an order no key gave.
    pub fn taken(&mut self, order: &str, outcome: &'static str) {
        if let Some(at) = self.waiting.iter().position(|p| p.order == order) {
            let press = self.waiting.remove(at);
            self.settled.push(OrderPress { outcome, ..press });
        }
    }

    /// The keys went to another owner: every order waiting is dropped
    pub fn let_go(&mut self, outcome: &'static str) {
        self.settled.extend(self.waiting.drain(..).map(|p| OrderPress { outcome, ..p }));
    }

    /// The lines of JSON for the presses settled since the last call, at the time `now`
    pub fn lines(&mut self, now: f32) -> Vec<String> {
        let mut out = Vec::new();
        for p in self.settled.drain(..) {
            out.push(format!("{{\"t\":{now:.2},\"event\":\"order_key\",\"key\":{},\"order\":{},\"outcome\":{}}}", text(p.key), text(p.order), text(p.outcome)));
            if self.recent.len() == PRESSES_SHOWN {
                self.recent.pop_front();
            }
            self.recent.push_back((now, p));
        }
        out
    }

    /// The last presses, oldest first, as an F2 dump writes them
    pub fn dump_lines(&self) -> Vec<String> {
        self.recent.iter().map(|(t, p)| format!("{t:.2} {} {}: {}", p.key, p.order, p.outcome)).collect()
    }
}

/// `stem`, or `stem-2`, `stem-3`, ...: the first that has no files and was not handed out before
pub fn unique_stem(stem: &str) -> String {
    static GIVEN: std::sync::Mutex<Option<HashSet<String>>> = std::sync::Mutex::new(None);
    let mut given = GIVEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let given = given.get_or_insert_with(HashSet::new);
    let taken = |s: &str| ["png", "txt"].iter().any(|ext| Path::new(&format!("{s}.{ext}")).exists());
    let mut name = stem.to_string();
    let mut n = 1;
    while given.contains(&name) || taken(&name) {
        n += 1;
        name = format!("{stem}-{n}");
    }
    given.insert(name.clone());
    name
}

/// Where the events go: the last `TAIL_SECONDS` in memory, for a mark, and all of them in a file,
/// which a thread of its own writes (see `eventlog::Writer`), so that a frame never waits for the disk
#[derive(Default)]
pub struct Sink {
    tail: VecDeque<(f32, String)>,
    file: Option<crate::eventlog::Writer>,
    /// The sound and door lines, folded, and watched for what repeats: sounds by real seconds,
    /// doors by game time
    sounds: crate::tally::Tally,
    doors: crate::tally::Tally,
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
            if self.tail.len() > TAIL_LINES {
                self.tail.pop_front();
            }
        }
        if let Some(file) = self.file.as_ref() {
            file.send(line);
        }
        self.count += 1;
    }

    /// Sounds that started, stopped or were refused, at `clock` real seconds and game time `t`
    pub fn heard(&mut self, clock: f64, t: f32, notes: &[crate::sound::SoundNote]) {
        for note in notes {
            let lines = self.sounds.add(clock, t, note.note());
            self.tallied(t, lines);
        }
    }

    /// What a door was told, at game time `t`
    pub fn door(&mut self, t: f32, note: crate::tally::Note) {
        let lines = self.doors.add(f64::from(t), t, note);
        self.tallied(t, lines);
    }

    /// Writes the lines whose second is over
    pub fn tick_tallies(&mut self, clock: f64, t: f32) {
        let mut lines = self.sounds.tick(clock);
        lines.extend(self.doors.tick(f64::from(t)));
        self.tallied(t, lines);
    }

    /// Writes every line still held: before a mark and at the end
    pub fn finish_tallies(&mut self, t: f32) {
        let mut lines = self.sounds.finish();
        lines.extend(self.doors.finish());
        self.tallied(t, lines);
    }

    /// Writes a tally's lines; a `repeating` is also kept among the recent events
    fn tallied(&mut self, t: f32, lines: Vec<String>) {
        for line in lines {
            let recent = line.contains("\"event\":\"repeating\"");
            self.line(t, line, recent);
        }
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
    /// When the next files are written
    next_file: f32,
    /// Each follower's side of his point man, for `PassedPoint`
    passes: PassWatch,
    /// Each point man's facing at the last look, and where he last moved and when
    point_yaw: HashMap<usize, f32>,
    point_moved: HashMap<usize, (V3, f32)>,
    /// When each operative last fired
    last_shot: HashMap<usize, f32>,
    /// When a shooter and a friend across his fire were last written, so a burst writes one line
    fire_lines: HashMap<(usize, usize), f32>,
}

/// How often each team's file is written, in seconds (engine: a reading of the file, not a rule)
pub const FILE_EVERY: f32 = 1.0;
/// How far off a shot's line a friend's body counts as across it (engine: about a body's radius)
pub const FIRE_LINE_OFF: f32 = 40.0;
/// More turn than this (degrees) by the point man between two looks and a follower crossing his front is no pass
/// (engine: a turn, not a walk past)
pub const PASS_TURN: f32 = 45.0;
/// A point man who fired this recently (seconds) counts as shooting (engine: reading of a burst)
pub const SHOOTING_FOR: f32 = 1.0;
/// A point man who moved less than `STALL_MOVE` units in `STALL_SECS` seconds counts as stalled (engine: readings)
pub const STALL_SECS: f32 = 2.0;
pub const STALL_MOVE: f32 = 20.0;
/// A shooter and a friend across his fire are written once in this many seconds (engine: one line a burst)
pub const FIRE_LINE_EVERY: f32 = 1.0;

/// How far `at` is ahead of a man at `point` facing `yaw` degrees (0 along +z, 90 along +x), across the floor;
/// behind is below 0
pub fn ahead(point: V3, yaw: f32, at: V3) -> f32 {
    let (s, c) = yaw.to_radians().sin_cos();
    (at[0] - point[0]) * s + (at[2] - point[2]) * c
}

/// Whether a body standing at `feet`, `height` tall, is across the shot from `start` to `end`: how far along the
/// shot (across the floor) and how far off its line, when the shot passes him within `FIRE_LINE_OFF` between his
/// feet and his height
pub fn across_shot(start: V3, end: V3, feet: V3, height: f32) -> Option<(f32, f32)> {
    let d = [end[0] - start[0], end[2] - start[2]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    if len2 < 1e-6 {
        return None;
    }
    let k = ((feet[0] - start[0]) * d[0] + (feet[2] - start[2]) * d[1]) / len2;
    if k <= 0.0 || k >= 1.0 {
        return None;
    }
    let near = [start[0] + d[0] * k, start[2] + d[1] * k];
    let off = ((feet[0] - near[0]).powi(2) + (feet[2] - near[1]).powi(2)).sqrt();
    let y = start[1] + (end[1] - start[1]) * k;
    (off <= FIRE_LINE_OFF && y >= feet[1] && y <= feet[1] + height).then(|| (k * len2.sqrt(), off))
}

/// Which side of their point man the followers were on at the last look
#[derive(Default)]
pub struct PassWatch {
    side: HashMap<usize, f32>,
}

impl PassWatch {
    /// Follower `slot` is now `ahead` of his point man, who turned `turn` degrees since the last look and is doing
    /// `why`: the reason when this look finds him passed from behind to ahead
    pub fn step(&mut self, slot: usize, ahead: f32, turn: f32, why: &'static str) -> Option<&'static str> {
        let before = self.side.insert(slot, ahead);
        (before.is_some_and(|b| b < 0.0) && ahead > 0.0 && turn <= PASS_TURN).then_some(why)
    }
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
        self.teams(sim, squad, human, events, &mut out);
        out
    }

    /// The team readings: who stood across whose fire, who passed his point man, and each team's file
    fn teams(&mut self, sim: &Sim, squad: &Squad, human: usize, events: &[Event], out: &mut Vec<AiEvent>) {
        let now = sim.time;
        let up = |s: usize| sim.players.get(s).is_some_and(|p| p.active && p.hp > 0.0);
        let height = |s: usize| sim.world.params().body_height(sim.players[s].player.crouched);
        let operatives: Vec<usize> = (0..sim.players.len()).filter(|&s| up(s)).collect();
        for event in events {
            let Event::Shot { player, start, end, .. } = event else { continue };
            let (player, start, end) = (*player, *start, *end);
            self.last_shot.insert(player, now);
            for &s in operatives.iter().filter(|&&s| s != player) {
                let Some((along, off)) = across_shot(start, end, sim.players[s].player.pos, height(s)) else { continue };
                let last = self.fire_lines.entry((player, s)).or_insert(f32::NEG_INFINITY);
                if now - *last >= FIRE_LINE_EVERY {
                    *last = now;
                    out.push(AiEvent::FireLine { t: now, shooter: player, blocker: s, along, off });
                }
            }
        }
        // The teams: the player's own (he is its point man while he is up), then the others in their files
        let teams = teams_of(squad, human, sim.players.len());
        let write = now >= self.next_file;
        if write {
            self.next_file = now + FILE_EVERY;
        }
        for (slots, targets) in teams {
            let Some(point) = slots.iter().copied().find(|&s| up(s)) else { continue };
            let p = &sim.players[point];
            let yaw = dequantize(p.look.0);
            let turn = self.point_yaw.insert(point, yaw).map_or(0.0, |b| off(b, yaw));
            let moved = self.point_moved.entry(point).or_insert((p.player.pos, now));
            if dist(moved.0, p.player.pos) >= STALL_MOVE {
                *moved = (p.player.pos, now);
            }
            let why = if p.reload_until.is_some() {
                "reloading"
            } else if self.last_shot.get(&point).is_some_and(|&t| now - t <= SHOOTING_FOR) {
                "shooting"
            } else if now - moved.1 >= STALL_SECS {
                "stalled"
            } else {
                "none"
            };
            for &s in slots.iter().filter(|&&s| s != point && up(s)) {
                let a = ahead(p.player.pos, yaw, sim.players[s].player.pos);
                if dist(p.player.pos, sim.players[s].player.pos) <= GAP_AT && let Some(why) = self.passes.step(s, a, turn, why) {
                    out.push(AiEvent::PassedPoint { t: now, point, who: s, why });
                }
            }
            if !write {
                continue;
            }
            out.push(file_of(sim, point, &slots, &targets));
        }
    }
}

/// The teams of `squad` (the player's own first, with `human` its point man while he is up): each man's slot in
/// file order, and each AI member's target
fn teams_of(squad: &Squad, human: usize, players: usize) -> Vec<(Vec<usize>, Vec<Option<usize>>)> {
    let own: Vec<usize> = (human < players).then_some(human).into_iter().chain(squad.members().iter().map(|m| m.slot)).collect();
    std::iter::once((own, squad.members().iter().map(|m| m.target()).collect()))
        .chain(squad.other_teams().iter().map(|o| (o.members().iter().map(|m| m.slot).collect(), o.members().iter().map(|m| m.target()).collect())))
        .collect()
}

/// A team's file now (`AiEvent::File`): `point` its point man, `slots` its men, `targets` its AI members' targets
fn file_of(sim: &Sim, point: usize, slots: &[usize], targets: &[Option<usize>]) -> AiEvent {
    let up = |s: usize| sim.players.get(s).is_some_and(|p| p.active && p.hp > 0.0);
    let height = |s: usize| sim.world.params().body_height(sim.players[s].player.crouched);
    let p = &sim.players[point];
    let yaw = dequantize(p.look.0);
    let threat = targets.iter().flatten().copied().find(|&n| sim.npcs.get(n).is_some_and(|n| !n.health.is_dead()));
    let chest = threat.and_then(|n| sim.chest_of(crate::eventlog::Actor::Npc(n))).map(|c| c.0);
    let men = slots.iter().copied().filter(|&s| up(s)).map(|s| {
        let at = sim.players[s].player.pos;
        let line = chest.map(|c| {
            let eye = sim.eye(s);
            if sim.shot_reach(eye, c) < dist(eye, c) - 6.0 {
                "wall"
            } else {
                (0..sim.players.len()).filter(|&f| f != s && up(f)).find(|&f| across_shot(eye, c, sim.players[f].player.pos, height(f)).is_some())
                    .map_or("clear", friend_name)
            }
        });
        FileMan { slot: s, ahead: ahead(p.player.pos, yaw, at), apart: dist(p.player.pos, at), line }
    }).collect();
    AiEvent::File { t: sim.time, point, threat, men }
}

/// Every team's file now, for a dump (F2, a mark)
pub fn files(sim: &Sim, squad: &Squad, human: usize) -> Vec<AiEvent> {
    teams_of(squad, human, sim.players.len()).into_iter().filter_map(|(slots, targets)| {
        let point = slots.iter().copied().find(|&s| sim.players.get(s).is_some_and(|p| p.active && p.hp > 0.0))?;
        Some(file_of(sim, point, &slots, &targets))
    }).collect()
}

/// "friend p<slot>", kept for the life of the program so a file line can point at it
fn friend_name(slot: usize) -> &'static str {
    static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| (0..64).map(|k| &*Box::leak(format!("friend p{k}").into_boxed_str())).collect())
        .get(slot).copied().unwrap_or("friend")
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_press_of_an_order_key_ends_as_one_line_with_what_became_of_it() {
        let mut p = OrderPresses::default();
        p.pressed("KP1", "teamflash");
        p.dropped("KP2", "teamfrag", "the console is open");
        p.pressed("KP3", "teambreach");
        assert_eq!(p.lines(1.0), ["{\"t\":1.00,\"event\":\"order_key\",\"key\":\"KP2\",\"order\":\"teamfrag\",\"outcome\":\"the console is open\"}"], "one still waits");
        p.taken("teamflash", "given to the squad");
        p.let_go("keys handed over");
        let told = p.lines(2.0);
        assert_eq!(told.len(), 2);
        assert!(told[0].contains("\"KP1\"") && told[0].contains("given to the squad"), "{told:?}");
        assert!(told[1].contains("\"KP3\"") && told[1].contains("keys handed over"), "{told:?}");
        assert!(p.lines(3.0).is_empty(), "each press is told once");
        // An order no key gave (a typed line, a scene's) is nothing to tell
        p.taken("teamflash", "given to the squad");
        assert!(p.lines(3.0).is_empty());
    }

    #[test]
    fn the_dump_shows_the_last_ten_order_keys() {
        let mut p = OrderPresses::default();
        assert!(p.dump_lines().is_empty());
        for i in 0..13 {
            p.dropped("KP1", "teamflash", "the quick menu is open");
            p.lines(i as f32);
        }
        let shown = p.dump_lines();
        assert_eq!(shown.len(), 10);
        assert!(shown[0].starts_with("3.00 ") && shown[9].starts_with("12.00 KP1 teamflash: the quick menu is open"), "{shown:?}");
    }

    use super::*;

    // A hunt started in fire teams names each man's team and start; men of none have no line
    #[test]
    fn each_man_of_a_fire_team_has_a_line_with_his_team_and_start() {
        use crate::sim::characters::Npc;
        let npcs = [Npc { name: "a".into(), pos: [1.0, 2.0, 3.4], fire_team: Some(0), ..Npc::default() }, Npc { name: "set".into(), ..Npc::default() }];
        assert_eq!(fire_team_lines(1.5, &npcs), ["{\"t\":1.50,\"event\":\"fire_team\",\"man\":\"a\",\"team\":0,\"start\":[1,2,3]}"]);
    }

    // One line says how many of the fire teams' men started out of sight, how many in it, and the distance kept
    #[test]
    fn a_hunt_says_how_many_started_in_sight_and_how_far_from_the_zones() {
        use crate::sim::characters::Npc;
        let man = |seen, clear| Npc { start_sight: Some((seen, clear)), ..Npc::default() };
        let npcs = [man(false, 3000.0), man(false, 2000.0), man(true, 3000.0), Npc::default()];
        assert_eq!(hunt_start_line(1.5, &npcs).as_deref(), Some("{\"t\":1.50,\"event\":\"hunt_start\",\"hidden\":2,\"in_sight\":1,\"zone_clear_m\":20}"));
        assert_eq!(hunt_start_line(1.5, &[Npc::default()]), None);
    }

    #[test]
    fn the_recent_lines_are_bounded_however_busy_the_time() {
        let mut sink = Sink::default();
        for k in 0..TAIL_LINES + 10 {
            sink.line(1.0, k.to_string(), true);
        }
        assert_eq!(sink.tail.len(), TAIL_LINES);
        assert_eq!(sink.recent(1), [(TAIL_LINES + 9).to_string()]);
    }

    #[test]
    fn a_marks_lines_name_the_mark_and_what_was_written_with_no_home_folder() {
        assert_eq!(mark_label("debug/dump-17"), "debug/dump-17");
        assert_eq!(mark_label("/srv/data/test-runs/marks/0001-a-b/mark"), "0001-a-b/mark");
        assert_eq!(mark_line(1.5, "debug/dump-17"), "{\"t\":1.50,\"event\":\"mark\",\"stem\":\"debug/dump-17\"}");
        assert_eq!(mark_saved_line(1.5, "debug/dump-17", &["png"], &["txt: disk full".to_string()]),
            "{\"t\":1.50,\"event\":\"mark_saved\",\"stem\":\"debug/dump-17\",\"ok\":[\"png\"],\"failed\":[\"txt: disk full\"]}");
    }

    #[test]
    fn two_marks_in_one_second_get_different_stems() {
        let dir = std::env::temp_dir().join(format!("rr-stems-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("dump-1").display().to_string();
        let first = unique_stem(&base);
        // The second is asked for before the first's files are there
        let second = unique_stem(&base);
        assert_eq!((first.as_str(), second.as_str()), (base.as_str(), format!("{base}-2").as_str()));
        std::fs::write(format!("{base}-3.txt"), "").unwrap();
        assert_eq!(unique_stem(&base), format!("{base}-4"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sounds_and_doors_reach_the_file_folded_and_a_loop_is_said_to_repeat() {
        let dir = std::env::temp_dir().join(format!("rr-tallies-{}", std::process::id()));
        let path = dir.join("events.jsonl");
        let mut sink = Sink::to_file(&path).unwrap();
        let n = crate::sound::SoundNote { name: "s.wav".into(), by: "n4".into(), state: "start", why: None, distance: 10.0, looped: false, periodic: false };
        for k in 0..30 {
            sink.heard(k as f64 * 0.05, 1.0, std::slice::from_ref(&n));
        }
        sink.door(1.0, crate::tally::Note { event: "door", name: "d".into(), by: "n4".into(), what: "open".into(), fields: String::new(), periodic: false, counts: true });
        sink.tick_tallies(1.6, 1.0);
        sink.finish_tallies(1.6);
        sink.flush();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().filter(|l| l.contains("\"event\":\"sound\"")).count(), 2, "one a second: {text}");
        assert_eq!(text.matches("\"event\":\"repeating\"").count(), 1, "{text}");
        assert_eq!(text.matches("\"event\":\"door\"").count(), 1, "{text}");
        assert_eq!(sink.recent(10).len(), 1, "only the repeating is among the recent events: {:?}", sink.recent(10));
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
        let e = AiEvent::Contact { t: 4.5, team: 1, what: "new", contact: Some(3), npc: Some(4), by: Some(2), how: Some("seen"), at: [1.4, -2.6, 3.0] };
        assert_eq!(e.to_json(), "{\"t\":4.50,\"event\":\"contact\",\"team\":1,\"what\":\"new\",\"contact\":3,\"npc\":\"n4\",\"by\":\"p2\",\"how\":\"seen\",\"at\":[1,-3,3]}");
        let e = AiEvent::Contact { t: 5.0, team: 2, what: "man_down", contact: None, npc: None, by: Some(1), how: None, at: [0.0; 3] };
        assert_eq!(e.to_json(), "{\"t\":5.00,\"event\":\"contact\",\"team\":2,\"what\":\"man_down\",\"contact\":null,\"npc\":null,\"by\":\"p1\",\"how\":null,\"at\":[0,0,0]}");
        assert_eq!(e.time(), 5.0);
        let e = AiEvent::Rounds { t: 7.0, slot: 2, rounds: 3, path: "push", range: 812.4, spread: 40.6, head_only: true, stopped: false };
        assert_eq!(e.to_json(), "{\"t\":7.00,\"event\":\"rounds\",\"slot\":\"p2\",\"rounds\":3,\"path\":\"push\",\"range\":812,\"spread\":41,\"head_only\":true,\"stopped\":false}");
        assert_eq!(e.time(), 7.0);
        let e = AiEvent::Behaviour { t: 6.0, slot: 2, what: "take_cover" };
        assert_eq!(e.to_json(), "{\"t\":6.00,\"event\":\"behaviour\",\"slot\":\"p2\",\"what\":\"take_cover\"}");
        assert_eq!(e.time(), 6.0);
        let e = AiEvent::People { t: 7.5, tick: 750, what: "yield", who: "p2".into(), whom: Some("p0".into()) };
        assert_eq!(e.to_json(), "{\"t\":7.50,\"event\":\"people\",\"tick\":750,\"what\":\"yield\",\"who\":\"p2\",\"whom\":\"p0\"}");
        let e = AiEvent::People { t: 8.0, tick: 800, what: "collision_off", who: "n3".into(), whom: None };
        assert_eq!(e.to_json(), "{\"t\":8.00,\"event\":\"people\",\"tick\":800,\"what\":\"collision_off\",\"who\":\"n3\",\"whom\":null}");
        assert_eq!(e.time(), 8.0);
    }

    #[test]
    fn team_steps_carry_the_point_cursor_and_leader_position() {
        let event = AiEvent::Team { t: 7.0, team: 1, step: "MoveTo".into(), what: "done", detail: String::new(), point: [3, 9], leader: Some([101.0, 202.0, 303.0]) };
        let json = event.to_json();
        assert!(json.contains("\"point\":[3,9]"), "{json}");
        assert!(json.contains("\"leader\":[101,202,303]"), "{json}");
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
    fn a_man_is_ahead_of_the_point_man_along_the_way_he_faces() {
        // Facing 0 degrees looks along +z (the bearing is atan2(dx, dz))
        assert!((ahead([0.0, 0.0, 0.0], 0.0, [0.0, 0.0, 150.0]) - 150.0).abs() < 1e-3);
        assert!((ahead([0.0, 0.0, 0.0], 0.0, [0.0, 0.0, -80.0]) + 80.0).abs() < 1e-3);
        // Facing 90 degrees looks along +x
        assert!((ahead([10.0, 0.0, 0.0], 90.0, [110.0, 50.0, 0.0]) - 100.0).abs() < 1e-3);
        assert!(ahead([0.0, 0.0, 0.0], 90.0, [0.0, 0.0, 300.0]).abs() < 1e-3, "beside him is neither ahead nor behind");
    }

    #[test]
    fn a_friend_standing_across_a_shot_is_in_its_line_of_fire() {
        let (start, end) = ([0.0, 150.0, 0.0], [0.0, 150.0, 1000.0]);
        // Feet on the floor at 400 ahead, 20 to the side, body up to 180: in the line
        let (along, off) = across_shot(start, end, [20.0, 0.0, 400.0], 180.0).expect("in the line");
        assert!((along - 400.0).abs() < 1e-3 && (off - 20.0).abs() < 1e-3);
        // Too far to the side
        assert_eq!(across_shot(start, end, [100.0, 0.0, 400.0], 180.0), None);
        // Behind the shooter, or past where the shot ended
        assert_eq!(across_shot(start, end, [0.0, 0.0, -50.0], 180.0), None);
        assert_eq!(across_shot(start, end, [0.0, 0.0, 1200.0], 180.0), None);
        // The shot passes over his head
        assert_eq!(across_shot([0.0, 300.0, 0.0], [0.0, 300.0, 1000.0], [0.0, 0.0, 400.0], 180.0), None);
    }

    #[test]
    fn a_follower_who_comes_from_behind_the_point_man_to_ahead_of_him_passed_him() {
        let mut p = PassWatch::default();
        // Behind, then ahead: a pass, with the point man's state as its reason
        assert_eq!(p.step(3, -120.0, 0.0, "none"), None);
        assert_eq!(p.step(3, 40.0, 5.0, "shooting"), Some("shooting"));
        // Staying ahead is no new pass; falling back and coming past again is
        assert_eq!(p.step(3, 90.0, 0.0, "none"), None);
        assert_eq!(p.step(3, -60.0, 0.0, "none"), None);
        assert_eq!(p.step(3, 30.0, 0.0, "reloading"), Some("reloading"));
        // The point man turning round (more than PASS_TURN degrees since the last look) is no pass
        assert_eq!(p.step(4, -50.0, 0.0, "none"), None);
        assert_eq!(p.step(4, 50.0, 170.0, "none"), None);
    }

    #[test]
    fn the_file_line_names_the_point_man_the_threat_and_each_man() {
        let e = AiEvent::File { t: 9.0, point: 2, threat: Some(24), men: vec![
            FileMan { slot: 2, ahead: 0.0, apart: 0.0, line: Some("clear") },
            FileMan { slot: 4, ahead: 135.6, apart: 140.2, line: Some("friend p2") },
            FileMan { slot: 6, ahead: -80.0, apart: 90.0, line: None },
        ] };
        assert_eq!(e.to_json(), "{\"t\":9.00,\"event\":\"file\",\"point\":\"p2\",\"threat\":\"n24\",\"men\":[{\"who\":\"p2\",\"ahead\":0,\"apart\":0,\"line\":\"clear\"},{\"who\":\"p4\",\"ahead\":136,\"apart\":140,\"line\":\"friend p2\"},{\"who\":\"p6\",\"ahead\":-80,\"apart\":90,\"line\":null}]}");
        assert_eq!(e.time(), 9.0);
        let e = AiEvent::PassedPoint { t: 10.0, point: 2, who: 4, why: "shooting" };
        assert_eq!(e.to_json(), "{\"t\":10.00,\"event\":\"passed_point\",\"point\":\"p2\",\"who\":\"p4\",\"why\":\"shooting\"}");
        let e = AiEvent::FireLine { t: 11.0, shooter: 2, blocker: 5, along: 61.6, off: 12.2 };
        assert_eq!(e.to_json(), "{\"t\":11.00,\"event\":\"fire_line\",\"shooter\":\"p2\",\"blocker\":\"p5\",\"along\":62,\"off\":12}");
    }

    #[test]
    fn the_game_writes_the_file_a_pass_of_the_point_man_and_a_friend_across_his_fire() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        sim.respawn = false;
        let me = sim.add_player(crate::demo::player_spawns(1)[0]).unwrap();
        let mut squad = Squad::new(None);
        let spawns = crate::demo::player_spawns(crate::sim::MAX_PLAYERS);
        let mate = squad.enlist(&mut sim, me, &spawns, 1)[0];
        let base = sim.players[me].player.pos;
        sim.players[me].look.0 = crate::sim::quantize(0.0);
        sim.players[mate].player.pos = [base[0], base[1], base[2] - 100.0];
        let mut watch = AiWatch::default();
        let first = watch.observe(&sim, &squad, me, &[]);
        let file = first.iter().find_map(|e| match e { AiEvent::File { point, men, .. } => Some((*point, men.clone())), _ => None }).expect("a file line");
        assert_eq!(file.0, me, "the player is his own team's point man");
        assert!(file.1.iter().any(|m| m.slot == mate && (m.ahead + 100.0).abs() < 1.0 && m.line.is_none()), "{file:?}");
        // The mate comes past the player while the player fires through him
        sim.time += 0.5;
        sim.players[mate].player.pos = [base[0], base[1], base[2] + 100.0];
        let eye = sim.eye(me);
        let shot = Event::Shot { player: me, start: eye, end: [eye[0], eye[1], eye[2] + 500.0], hit_character: false, burst: 0 };
        let next = watch.observe(&sim, &squad, me, &[shot]);
        assert!(next.contains(&AiEvent::PassedPoint { t: sim.time, point: me, who: mate, why: "shooting" }), "{next:?}");
        assert!(next.iter().any(|e| matches!(e, AiEvent::FireLine { shooter, blocker, .. } if *shooter == me && *blocker == mate)), "{next:?}");
        assert!(!next.iter().any(|e| matches!(e, AiEvent::File { .. })), "a file is written once a second");
        // A dump reads the files now, with the mate ahead of the player
        let now = files(&sim, &squad, me);
        assert!(matches!(&now[0], AiEvent::File { point, men, .. } if *point == me && men.iter().any(|m| m.slot == mate && (m.ahead - 100.0).abs() < 1.0)), "{now:?}");
    }

    #[test]
    fn headings_are_compared_round_the_circle() {
        assert_eq!(off(10.0, 350.0), 20.0);
        assert_eq!(off(-170.0, 170.0), 20.0);
        assert_eq!(off(0.0, 180.0), 180.0);
        assert_eq!(off(90.0, 90.0), 0.0);
    }
}
