//! The record of a game kept on disk: what the sim did (shots, hits, kills, rounds), as lines of
//! JSON, and the writer that keeps them in `events.jsonl` without ever holding up a frame.
//! `docs/telemetry.md` says what each line holds.
//!
//! The sim notes what happens as `Trace` values (only when `Sim::trace_on` is set, which the game
//! sets and a server or a test does not). The client turns them into lines, a background thread
//! writes the lines, and the game goes on.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

type V3 = [f32; 3];

/// Lines the writer's queue holds before a line is dropped (and counted) rather than wait
pub const QUEUE: usize = 16384;
/// Seconds between flushes of what the writer has buffered
pub const FLUSH_EVERY: Duration = Duration::from_secs(1);
/// The most bytes of one file of a session's events, before it is rotated
pub const SEGMENT_BYTES: u64 = 8 << 20;
/// The files a session keeps: `events.jsonl` and the older `events.1.jsonl` ...
pub const SEGMENTS: usize = 4;
/// The sessions kept in the `sessions` folder
pub const KEEP_SESSIONS: usize = 20;
/// Seconds a failed rotation waits before it is tried again
const RETRY_AFTER: Duration = Duration::from_secs(5);
/// How long the end of a game waits for the writer's thread to finish
const JOIN_WAIT: Duration = Duration::from_secs(2);

// ---------------------------------------------------------------------------------------------
// The sim's records

/// Who: an operative or a player (`p3`, by slot), or a character (`n7`, by its number in the level)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Actor {
    Player(usize),
    Npc(usize),
}

impl Actor {
    pub fn id(self) -> String {
        match self {
            Actor::Player(s) => format!("p{s}"),
            Actor::Npc(i) => format!("n{i}"),
        }
    }
}

/// What a bullet met
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The level: where, what the face is made of, the way it flew
    Wall { at: V3, material: String, surface: String, dist: f32 },
    /// A pane it broke and went through
    Glass { pane: String, at: V3 },
    /// A person: which part, how far
    Actor { who: Actor, part: String, dist: f32 },
    /// A door's leaf it went through: the door, where, the leaf's material, the energy it kept, how far
    Door { name: String, at: V3, material: String, left: f32, dist: f32 },
    /// Nothing within range
    Miss,
}

/// What a bullet went through on its way, before what stopped it
#[derive(Clone, Debug, PartialEq)]
pub enum Passed {
    /// A face bullets pass (a chain fence, foliage): its material, how far along
    Face { material: String, dist: f32 },
    /// A door's doorway (its portal), the door's name and how far open it was (0 shut, 1 open)
    Door { name: String, open: f32, dist: f32 },
}

impl Passed {
    pub fn to_json(&self) -> String {
        match self {
            Passed::Face { material, dist } => format!("{{\"kind\":\"face\",\"material\":{},\"dist\":{dist:.0}}}", text(material)),
            Passed::Door { name, open, dist } => format!("{{\"kind\":\"door\",\"name\":{},\"open\":{open:.2},\"dist\":{dist:.0}}}", text(name)),
        }
    }
}

/// The line a bullet was fired along, and how its shooter came to fire it: to answer "how did he
/// see me" from the record. Worked out only when the game keeps the record.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Line {
    /// The shooter's eye, where the bullet left
    pub eye: V3,
    /// Whom the shooter was after (a terrorist's target or prey), when it had one
    pub aimed_at: Option<Actor>,
    /// The chest of that one (a shot), or of the one struck (a hit, a kill)
    pub chest: Option<V3>,
    /// A terrorist's alertness (`Bored`, `Ready`, `Alert`) and awareness (0 to 2)
    pub alertness: Option<String>,
    pub awareness: Option<u8>,
    /// How a terrorist had the one it was after: `seen` (this moment), `glimpsed`, `heard`, `remembered`
    pub knows: Option<&'static str>,
    /// The sight test's verdict: `clear`, `blocked`, `out of view` (a terrorist's own test), or
    /// `smoke` (the record's)
    pub sight: Option<&'static str>,
    /// Whose test `sight` is: `ai` (the terrorist's own, of `aimed_at`, that tick) or `chest` (the
    /// record's, from the eye to the victim's chest, for a player's bullet)
    pub sight_test: Option<&'static str>,
    /// What the bullet went through before it stopped, nearest first
    pub passed: Vec<Passed>,
    /// Where it stopped: the face or the body it struck (none when it met nothing)
    pub end: Option<V3>,
    /// A player's shot: where he pointed (a unit vector, after any aim assist), how wide the spread was when the round
    /// left, and how far off that the round went, both in degrees. A wide spread and a moving aim read apart.
    pub aim: Option<V3>,
    pub spread: Option<f32>,
    pub off: Option<f32>,
    /// And how he stood as it left
    pub stood: Option<Stood>,
    /// An operative's round: which part of `aimed_at` he meant it for (`chest`, `head`, `low`)
    pub meant_part: Option<&'static str>,
    /// The living terrorists an operative's round went close by and did not strike
    pub near: Vec<Near>,
}

/// How a player stood as his round left: his speed over the ground, `standing` or `crouched`, his lean (-1 left, 1 right),
/// and the spread (degrees) his gun was closing to
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stood {
    pub speed: f32,
    pub stance: &'static str,
    pub lean: i8,
    pub floor: f32,
}

/// A terrorist a round went close by: how far off the round passed the nearest point of his posed
/// body, how he stood, and the gesture or hit reaction playing on him
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    pub npc: usize,
    pub off: f32,
    /// How far from the gun the round was as it went by him
    pub along: f32,
    pub stance: &'static str,
    pub aiming: bool,
    pub motion: Option<&'static str>,
}

impl Line {
    /// The fields it adds to a line, each after a comma
    fn fields(&self) -> String {
        let opt_v3 = |p: Option<V3>| p.map_or("null".to_string(), v3);
        format!(",\"eye\":{},\"aimed_at\":{},\"chest\":{},\"alertness\":{},\"awareness\":{},\"knows\":{},\"sight\":{},\"sight_test\":{},\"passed\":[{}],\"end\":{}",
            v3(self.eye), self.aimed_at.map_or("null".to_string(), |a| text(&a.id())), opt_v3(self.chest), opt_text(&self.alertness),
            self.awareness.map_or("null".to_string(), |a| a.to_string()), self.knows.map_or("null".to_string(), text), self.sight.map_or("null".to_string(), text),
            self.sight_test.map_or("null".to_string(), text), self.passed.iter().map(Passed::to_json).collect::<Vec<_>>().join(","), opt_v3(self.end))
            + &self.aimed() + &self.harmless()
    }

    /// A player's aim, spread and how far off, when the line has them (nothing added otherwise, so other lines read as before)
    fn aimed(&self) -> String {
        let (Some(a), Some(spread), Some(off)) = (self.aim, self.spread, self.off) else { return String::new() };
        let stood = self.stood.map_or(String::new(), |s| format!(",\"speed\":{:.0},\"stance\":{},\"lean\":{},\"floor\":{:.3}", s.speed, text(s.stance), s.lean, s.floor));
        format!(",\"aim\":[{:.4},{:.4},{:.4}],\"spread\":{spread:.3},\"off\":{off:.3}{stood}", a[0], a[1], a[2])
    }
}

impl Line {
    /// The part an operative meant and the men the round went close by, each only when there is something to say
    fn harmless(&self) -> String {
        let mut out = self.meant_part.map_or(String::new(), |p| format!(",\"meant_part\":{}", text(p)));
        if !self.near.is_empty() {
            let men: Vec<String> = self.near.iter().map(|n| format!("{{\"id\":{},\"off\":{:.0},\"stance\":{},\"aiming\":{},\"motion\":{}}}",
                text(&Actor::Npc(n.npc).id()), n.off, text(n.stance), n.aiming, n.motion.map_or("null".to_string(), text))).collect();
            out += &format!(",\"near\":[{}]", men.join(","));
        }
        out
    }
}

fn line_fields(line: &Option<Box<Line>>) -> String {
    line.as_ref().map_or(String::new(), |l| l.fields())
}

/// Something the sim did that is worth a line
#[derive(Clone, Debug, PartialEq)]
pub enum Trace {
    /// A bullet fired, from where, along what, and what it met in order (a pane or two, then a wall or a person)
    Shot { t: f32, shooter: Actor, from: V3, dir: V3, weapon: String, hits: Vec<Target>, line: Option<Box<Line>> },
    /// A bullet struck a person: `effect` is what the kill chart (gfcm) rolled, `result` what it did to them
    Hit { t: f32, shooter: Actor, victim: Actor, weapon: String, dist: f32, part: String, effect: Option<String>, result: String, hp: f32, line: Option<Box<Line>> },
    /// A person died. `killer` is none for one who did it to themselves.
    Kill { t: f32, killer: Option<Actor>, victim: Actor, weapon: String, dist: f32, part: String, effect: Option<String>, cause: String, line: Option<Box<Line>> },
    /// A round began, was opened to count, or was decided
    Round { t: f32, what: &'static str },
    /// A grenade was thrown, came to rest, or went off (`what`), whose (none for a terrorist's),
    /// of what kind, where
    Grenade { t: f32, what: &'static str, by: Option<Actor>, kind: String, at: V3 },
    /// A bullet's hit under `Sim::bullet_stun`: what the stun chart said of it, the level it leaves him at (0 to 2),
    /// and whether it is the chart's second `wounded`, which wounds
    Stun { t: f32, victim: Actor, stun: &'static str, level: u8, wound: bool },
    /// A blast or a flash of the record `kind` at `at`, whose (none for a terrorist's): the men it
    /// reached and left unhurt, and the stuns it gave
    Blast { t: f32, by: Option<Actor>, kind: String, at: V3, unhurt: Vec<Actor>, stunned: Vec<(Actor, &'static str)> },
    /// A noise that woke terrorists: whose, when it is known, what kind of sound, where, and the
    /// characters who had heard nothing before it
    Noise { t: f32, by: Option<Actor>, kind: &'static str, at: V3, woke: Vec<usize> },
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

fn opt_text(s: &Option<String>) -> String {
    s.as_deref().map_or_else(|| "null".to_string(), text)
}

fn v3(p: V3) -> String {
    format!("[{:.0},{:.0},{:.0}]", p[0], p[1], p[2])
}

fn dir3(p: V3) -> String {
    format!("[{:.3},{:.3},{:.3}]", p[0], p[1], p[2])
}

impl Target {
    pub fn to_json(&self) -> String {
        match self {
            Target::Wall { at, material, surface, dist } => format!("{{\"kind\":\"wall\",\"at\":{},\"material\":{},\"surface\":{},\"dist\":{dist:.0}}}", v3(*at), text(material), text(surface)),
            Target::Glass { pane, at } => format!("{{\"kind\":\"glass\",\"pane\":{},\"at\":{}}}", text(pane), v3(*at)),
            Target::Actor { who, part, dist } => format!("{{\"kind\":\"actor\",\"id\":{},\"part\":{},\"dist\":{dist:.0}}}", text(&who.id()), text(part)),
            Target::Door { name, at, material, left, dist } => format!("{{\"kind\":\"door\",\"name\":{},\"at\":{},\"material\":{},\"left\":{left:.0},\"dist\":{dist:.0}}}", text(name), v3(*at), text(material)),
            Target::Miss => "{\"kind\":\"miss\"}".to_string(),
        }
    }
}

impl Trace {
    pub fn time(&self) -> f32 {
        match self {
            Trace::Shot { t, .. } | Trace::Hit { t, .. } | Trace::Kill { t, .. } | Trace::Round { t, .. } | Trace::Grenade { t, .. } | Trace::Stun { t, .. } | Trace::Blast { t, .. } | Trace::Noise { t, .. } => *t,
        }
    }

    /// The event's name in the file
    pub fn name(&self) -> &'static str {
        match self {
            Trace::Shot { .. } => "shot",
            Trace::Hit { .. } => "hit",
            Trace::Kill { .. } => "kill",
            Trace::Round { .. } => "round",
            Trace::Grenade { .. } => "grenade",
            Trace::Stun { .. } => "stun",
            Trace::Blast { .. } => "blast",
            Trace::Noise { .. } => "noise",
        }
    }

    /// One line of JSON
    pub fn to_json(&self) -> String {
        match self {
            Trace::Shot { t, shooter, from, dir, weapon, hits, line } => format!(
                "{{\"t\":{t:.2},\"event\":\"shot\",\"shooter\":{},\"from\":{},\"dir\":{},\"weapon\":{},\"hits\":[{}]{}}}",
                text(&shooter.id()), v3(*from), dir3(*dir), text(weapon), hits.iter().map(Target::to_json).collect::<Vec<_>>().join(","), line_fields(line)),
            Trace::Hit { t, shooter, victim, weapon, dist, part, effect, result, hp, line } => format!(
                "{{\"t\":{t:.2},\"event\":\"hit\",\"shooter\":{},\"victim\":{},\"weapon\":{},\"distance\":{dist:.0},\"part\":{},\"effect\":{},\"result\":{},\"hp\":{hp:.0}{}}}",
                text(&shooter.id()), text(&victim.id()), text(weapon), text(part), opt_text(effect), text(result), line_fields(line)),
            Trace::Kill { t, killer, victim, weapon, dist, part, effect, cause, line } => format!(
                "{{\"t\":{t:.2},\"event\":\"kill\",\"killer\":{},\"victim\":{},\"weapon\":{},\"distance\":{dist:.0},\"part\":{},\"effect\":{},\"cause\":{}{}}}",
                killer.map_or("null".to_string(), |k| text(&k.id())), text(&victim.id()), text(weapon), text(part), opt_text(effect), text(cause), line_fields(line)),
            Trace::Round { t, what } => format!("{{\"t\":{t:.2},\"event\":\"round\",\"what\":{}}}", text(what)),
            Trace::Grenade { t, what, by, kind, at } => format!("{{\"t\":{t:.2},\"event\":\"grenade\",\"what\":{},\"by\":{},\"kind\":{},\"at\":{}}}", text(what), by.map_or("null".to_string(), |b| text(&b.id())), text(kind), v3(*at)),
            Trace::Blast { t, by, kind, at, unhurt, stunned } => format!("{{\"t\":{t:.2},\"event\":\"blast\",\"by\":{},\"kind\":{},\"at\":{},\"unhurt\":[{}],\"stunned\":[{}]}}",
                by.map_or("null".to_string(), |b| text(&b.id())), text(kind), v3(*at), unhurt.iter().map(|a| text(&a.id())).collect::<Vec<_>>().join(","),
                stunned.iter().map(|(a, s)| format!("{{\"id\":{},\"stun\":{}}}", text(&a.id()), text(s))).collect::<Vec<_>>().join(",")),
            Trace::Noise { t, by, kind, at, woke } => format!("{{\"t\":{t:.2},\"event\":\"noise\",\"by\":{},\"kind\":{},\"at\":{},\"woke\":[{}]}}",
                by.map_or("null".to_string(), |b| text(&b.id())), text(kind), v3(*at), woke.iter().map(|&i| text(&Actor::Npc(i).id())).collect::<Vec<_>>().join(",")),
            Trace::Stun { t, victim, stun, level, wound } => format!("{{\"t\":{t:.2},\"event\":\"stun\",\"victim\":{},\"stun\":{},\"level\":{level},\"wound\":{wound}}}", text(&victim.id()), text(stun)),
        }
    }

    /// A line of the round's kill feed, for the F2 dump, when this is a kill
    pub fn feed_line(&self, name_of: &dyn Fn(Actor) -> String) -> Option<String> {
        let Trace::Kill { t, killer, victim, weapon, dist, part, effect, cause, .. } = self else { return None };
        let who = killer.map_or_else(|| "(no one)".to_string(), |k| format!("{} ({})", k.id(), name_of(k)));
        Some(format!("{t:7.2}  {who} killed {} ({}) with {weapon} at {dist:.0} units, {part}, {} [{cause}]", victim.id(), name_of(*victim), effect.as_deref().unwrap_or("no chart")))
    }
}

// ---------------------------------------------------------------------------------------------
// The writer

enum Msg {
    Line(String),
    Flush(SyncSender<()>),
}

/// What a writer keeps
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// A file is rotated when it passes this many bytes
    pub segment: u64,
    /// How many files are kept: the newest `events.jsonl`, and older ones numbered
    pub segments: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { segment: SEGMENT_BYTES, segments: SEGMENTS }
    }
}

/// Writes lines to a file from a thread of its own. `send` never waits: when the queue is full (the
/// disk is stuck) the line is dropped, and the next line written says how many were.
pub struct Writer {
    tx: Option<SyncSender<Msg>>,
    thread: Option<std::thread::JoinHandle<()>>,
    finished: mpsc::Receiver<()>,
    dropped: Arc<AtomicU64>,
    /// The file written (the newest of a session's)
    pub path: PathBuf,
}

fn segment_path(base: &Path, n: usize) -> PathBuf {
    if n == 0 {
        return base.to_path_buf();
    }
    let stem = base.file_stem().map_or_else(String::new, |s| s.to_string_lossy().to_string());
    let ext = base.extension().map_or_else(String::new, |s| format!(".{}", s.to_string_lossy()));
    base.with_file_name(format!("{stem}.{n}{ext}"))
}

/// Moves `events.jsonl` to `events.1.jsonl`, that to `events.2.jsonl` and so on, and drops the oldest
fn rotate(base: &Path, keep: usize) {
    let _ = std::fs::remove_file(segment_path(base, keep.saturating_sub(1)));
    for n in (0..keep.saturating_sub(1)).rev() {
        let _ = std::fs::rename(segment_path(base, n), segment_path(base, n + 1));
    }
}

struct Sink {
    out: std::io::BufWriter<std::fs::File>,
    base: PathBuf,
    bytes: u64,
    limits: Limits,
    /// The first line of each file after the first
    header: Option<String>,
    segment: u32,
    /// After a rotation failed (a full disk), no new one is tried before this
    retry_at: Option<Instant>,
}

impl Sink {
    fn write(&mut self, line: &str) {
        if self.bytes >= self.limits.segment && self.retry_at.is_none_or(|t| Instant::now() >= t) {
            // The new file is made first: if that fails, the current one stays and is written on, and
            // nothing is tried again for a few seconds
            let next = self.base.with_extension("jsonl.new");
            match std::fs::File::create(&next) {
                Ok(f) => {
                    let _ = self.out.flush();
                    rotate(&self.base, self.limits.segments.max(1));
                    let _ = std::fs::rename(&next, &self.base);
                    self.out = std::io::BufWriter::new(f);
                    self.bytes = 0;
                    self.segment += 1;
                    self.retry_at = None;
                    if let Some(h) = &self.header {
                        let h = format!("{{\"event\":\"segment\",\"n\":{},\"of\":{}}}", self.segment, h);
                        if writeln!(self.out, "{h}").is_ok() {
                            self.bytes += h.len() as u64 + 1;
                        }
                    }
                }
                Err(_) => self.retry_at = Some(Instant::now() + RETRY_AFTER),
            }
        }
        if writeln!(self.out, "{line}").is_ok() {
            self.bytes += line.len() as u64 + 1;
        }
    }
}

impl Writer {
    /// A writer to `path` (made, with its folder, empty), rotating as `limits` say. `header` is a
    /// piece of JSON (an object) that each file after the first names the session by.
    pub fn open(path: &Path, limits: Limits, header: Option<String>) -> std::io::Result<Writer> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = std::fs::File::create(path)?;
        let (tx, rx) = mpsc::sync_channel::<Msg>(QUEUE);
        let dropped = Arc::new(AtomicU64::new(0));
        let lost = dropped.clone();
        let (done, finished) = mpsc::channel::<()>();
        let mut sink = Sink { out: std::io::BufWriter::new(file), base: path.to_path_buf(), bytes: 0, limits, header, segment: 0, retry_at: None };
        let thread = std::thread::Builder::new().name("events-writer".into()).spawn(move || {
            let mut last = Instant::now();
            loop {
                match rx.recv_timeout(FLUSH_EVERY) {
                    Ok(Msg::Line(l)) => {
                        let n = lost.swap(0, Ordering::Relaxed);
                        if n > 0 {
                            sink.write(&format!("{{\"event\":\"dropped\",\"lines\":{n}}}"));
                        }
                        sink.write(&l);
                    }
                    Ok(Msg::Flush(ack)) => {
                        let _ = sink.out.flush();
                        last = Instant::now();
                        let _ = ack.send(());
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if last.elapsed() >= FLUSH_EVERY {
                    let _ = sink.out.flush();
                    last = Instant::now();
                }
            }
            let _ = sink.out.flush();
            let _ = done.send(());
        })?;
        Ok(Writer { tx: Some(tx), thread: Some(thread), finished, dropped, path: path.to_path_buf() })
    }

    /// Queues a line, and returns at once
    pub fn send(&self, line: String) {
        let Some(tx) = &self.tx else { return };
        if let Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) = tx.try_send(Msg::Line(line)) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Waits (a second at most) until what was sent is on disk: for the end of a game
    pub fn flush(&self) {
        let Some(tx) = &self.tx else { return };
        let (ack, wait) = mpsc::sync_channel(1);
        if tx.send_timeout_compat(Msg::Flush(ack)) {
            let _ = wait.recv_timeout(Duration::from_secs(1));
        }
    }

    /// Lines dropped since the last was written
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// `SyncSender` has no send with a timeout: try a few times for a second
trait SendCompat {
    fn send_timeout_compat(&self, m: Msg) -> bool;
}

impl SendCompat for SyncSender<Msg> {
    fn send_timeout_compat(&self, mut m: Msg) -> bool {
        let until = Instant::now() + Duration::from_secs(1);
        loop {
            match self.try_send(m) {
                Ok(()) => return true,
                Err(TrySendError::Disconnected(_)) => return false,
                Err(TrySendError::Full(back)) => {
                    if Instant::now() >= until {
                        return false;
                    }
                    m = back;
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.tx = None;
        // A stuck disk must not hold the game at its end: after a short wait the thread is left to finish alone
        if self.finished.recv_timeout(JOIN_WAIT).is_ok() {
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
        self.thread = None;
    }
}

/// Whether a folder name is a session's: eight digits, a dash, six digits, a dash, and the pid
pub fn is_session_name(name: &str) -> bool {
    let b = name.as_bytes();
    let digits = |s: &[u8]| !s.is_empty() && s.iter().all(u8::is_ascii_digit);
    b.len() > 16 && digits(&b[..8]) && b[8] == b'-' && digits(&b[9..15]) && b[15] == b'-' && digits(&b[16..])
}

/// Removes the oldest session folders of `sessions` until `keep` are left, never `current`. The
/// folders are named by their start time, so by name is by age.
pub fn prune_sessions(sessions: &Path, keep: usize, current: Option<&Path>) -> usize {
    let Ok(read) = std::fs::read_dir(sessions) else { return 0 };
    // Only the folders a game made: `yyyymmdd-hhmmss-pid`, real folders (a link is not followed)
    let mut dirs: Vec<PathBuf> = read.filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && is_session_name(&e.file_name().to_string_lossy()))
        .map(|e| e.path()).collect();
    dirs.sort();
    let extra = dirs.len().saturating_sub(keep);
    let mut removed = 0;
    for d in dirs.iter().take(extra).filter(|d| Some(d.as_path()) != current) {
        if std::fs::remove_dir_all(d).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot() -> Trace {
        Trace::Shot {
            t: 12.345, shooter: Actor::Npc(4), from: [100.4, 50.0, -20.6], dir: [0.5, 0.0, -0.8660254], weapon: "mp5".into(),
            hits: vec![Target::Glass { pane: "glass_1".into(), at: [1.0, 2.0, 3.0] }, Target::Actor { who: Actor::Player(0), part: "Head".into(), dist: 812.4 }],
            line: None,
        }
    }

    #[test]
    fn a_shot_says_who_from_where_along_what_and_what_it_met() {
        assert_eq!(shot().to_json(),
            "{\"t\":12.35,\"event\":\"shot\",\"shooter\":\"n4\",\"from\":[100,50,-21],\"dir\":[0.500,0.000,-0.866],\"weapon\":\"mp5\",\"hits\":[{\"kind\":\"glass\",\"pane\":\"glass_1\",\"at\":[1,2,3]},{\"kind\":\"actor\",\"id\":\"p0\",\"part\":\"Head\",\"dist\":812}]}");
        let wall = Trace::Shot { t: 1.0, shooter: Actor::Player(2), from: [0.0; 3], dir: [0.0, 0.0, 1.0], weapon: "pw \"x\"".into(), hits: vec![Target::Wall { at: [5.0, 6.0, 7.0], material: "brick.bmp".into(), surface: "Concrete".into(), dist: 99.6 }], line: None };
        assert!(wall.to_json().contains("\"weapon\":\"pw \\\"x\\\"\"") && wall.to_json().contains("{\"kind\":\"wall\",\"at\":[5,6,7],\"material\":\"brick.bmp\",\"surface\":\"Concrete\",\"dist\":100}"));
        let miss = Trace::Shot { t: 1.0, shooter: Actor::Player(2), from: [0.0; 3], dir: [0.0, 0.0, 1.0], weapon: "w".into(), hits: vec![Target::Miss], line: None };
        assert!(miss.to_json().ends_with("\"hits\":[{\"kind\":\"miss\"}]}"));
    }

    // How a shooter came to fire: its eye, whom it was after and their chest, how alert it was, how
    // it had them, the sight line's verdict, and what the bullet went through on its way
    #[test]
    fn a_shot_hit_and_kill_carry_the_line_they_were_fired_along() {
        let line = Line {
            eye: [100.4, 50.0, -20.6], aimed_at: Some(Actor::Player(4)), chest: Some([900.0, 40.0, -20.0]),
            alertness: Some("Alert".into()), awareness: Some(2), knows: Some("seen"), sight: Some("clear"), sight_test: Some("ai"),
            passed: vec![Passed::Door { name: "11_doorGate02".into(), open: 1.0, dist: 401.6 }, Passed::Face { material: "chainlink.bmp".into(), dist: 500.0 }],
            end: Some([912.0, 41.0, -20.0]),
            ..Line::default()
        };
        let tail = ",\"eye\":[100,50,-21],\"aimed_at\":\"p4\",\"chest\":[900,40,-20],\"alertness\":\"Alert\",\"awareness\":2,\"knows\":\"seen\",\"sight\":\"clear\",\"sight_test\":\"ai\",\"passed\":[{\"kind\":\"door\",\"name\":\"11_doorGate02\",\"open\":1.00,\"dist\":402},{\"kind\":\"face\",\"material\":\"chainlink.bmp\",\"dist\":500}],\"end\":[912,41,-20]}";
        let Trace::Shot { t, shooter, from, dir, weapon, hits, .. } = shot() else { unreachable!() };
        let with = Trace::Shot { t, shooter, from, dir, weapon, hits, line: Some(Box::new(line.clone())) };
        assert_eq!(with.to_json(), shot().to_json().trim_end_matches('}').to_string() + tail);
        let k = Trace::Kill { t: 3.0, killer: Some(Actor::Npc(2)), victim: Actor::Player(0), weapon: "mp5".into(), dist: 700.0, part: "Torso".into(), effect: None, cause: "Terrorist".into(), line: Some(Box::new(line.clone())) };
        assert!(k.to_json().ends_with(tail), "{}", k.to_json());
        // A player has no alertness and no knowledge of a target; those are null
        let mine = Line { eye: [0.0; 3], ..Line::default() };
        let h = Trace::Hit { t: 3.0, shooter: Actor::Player(1), victim: Actor::Npc(7), weapon: "pw_m4".into(), dist: 450.0, part: "Head".into(), effect: None, result: "Killed".into(), hp: 0.0, line: Some(Box::new(mine)) };
        assert!(h.to_json().ends_with(",\"eye\":[0,0,0],\"aimed_at\":null,\"chest\":null,\"alertness\":null,\"awareness\":null,\"knows\":null,\"sight\":null,\"sight_test\":null,\"passed\":[],\"end\":null}"), "{}", h.to_json());
    }

    #[test]
    fn a_hit_and_a_kill_say_the_part_the_effect_and_the_distance() {
        let h = Trace::Hit { t: 3.0, shooter: Actor::Player(1), victim: Actor::Npc(7), weapon: "pw_m4".into(), dist: 450.0, part: "Head".into(), effect: Some("Dead".into()), result: "Killed".into(), hp: 0.0, line: None };
        assert_eq!(h.to_json(), "{\"t\":3.00,\"event\":\"hit\",\"shooter\":\"p1\",\"victim\":\"n7\",\"weapon\":\"pw_m4\",\"distance\":450,\"part\":\"Head\",\"effect\":\"Dead\",\"result\":\"Killed\",\"hp\":0}");
        let k = Trace::Kill { t: 3.0, killer: Some(Actor::Npc(2)), victim: Actor::Player(0), weapon: "mp5".into(), dist: 700.0, part: "Torso".into(), effect: None, cause: "Terrorist".into(), line: None };
        assert_eq!(k.to_json(), "{\"t\":3.00,\"event\":\"kill\",\"killer\":\"n2\",\"victim\":\"p0\",\"weapon\":\"mp5\",\"distance\":700,\"part\":\"Torso\",\"effect\":null,\"cause\":\"Terrorist\"}");
        let own = Trace::Kill { t: 1.0, killer: None, victim: Actor::Player(0), weapon: "grenade".into(), dist: 0.0, part: "blast".into(), effect: None, cause: "Grenade".into(), line: None };
        assert!(own.to_json().contains("\"killer\":null"));
        let line = k.feed_line(&|a| if a == Actor::Player(0) { "Chavez".into() } else { "terrorist".into() }).unwrap();
        assert!(line.contains("n2 (terrorist) killed p0 (Chavez) with mp5 at 700 units, Torso, no chart [Terrorist]"), "{line}");
        assert!(h.feed_line(&|_| String::new()).is_none());
        assert_eq!(Trace::Round { t: 0.0, what: "new" }.to_json(), "{\"t\":0.00,\"event\":\"round\",\"what\":\"new\"}");
    }

    #[test]
    fn a_noise_says_who_made_it_what_it_was_where_and_whom_it_woke() {
        let n = Trace::Noise { t: 0.32, by: Some(Actor::Player(3)), kind: "gunfire", at: [1.0, 2.0, 3.0], woke: vec![4, 17] };
        assert_eq!(n.to_json(), "{\"t\":0.32,\"event\":\"noise\",\"by\":\"p3\",\"kind\":\"gunfire\",\"at\":[1,2,3],\"woke\":[\"n4\",\"n17\"]}");
        let n = Trace::Noise { t: 2.0, by: None, kind: "door", at: [0.0; 3], woke: vec![0] };
        assert!(n.to_json().contains("\"by\":null"));
    }

    #[test]
    fn the_writer_gets_lines_to_disk_without_waiting_and_flushes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("events.jsonl");
        let w = Writer::open(&path, Limits::default(), None).unwrap();
        for i in 0..1000 {
            w.send(format!("{{\"i\":{i}}}"));
        }
        w.flush();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 1000);
        assert_eq!(text.lines().last(), Some("{\"i\":999}"));
        // Without a flush call it is on disk soon after all the same (a busy disk may take many seconds)
        w.send("{\"late\":true}".into());
        let on_disk = || std::fs::read_to_string(&path).unwrap().ends_with("{\"late\":true}\n");
        for _ in 0..300 {
            if on_disk() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(on_disk());
        drop(w);
    }

    #[test]
    fn a_full_queue_drops_lines_and_says_so_instead_of_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let w = Writer::open(&path, Limits::default(), None).unwrap();
        let began = Instant::now();
        // Far more than the queue holds, as fast as it can be sent
        for i in 0..(QUEUE * 8) {
            w.send(format!("{{\"i\":{i}}}"));
        }
        assert!(began.elapsed() < Duration::from_secs(5), "sending waited for the disk");
        w.flush();
        let text = std::fs::read_to_string(&path).unwrap();
        let kept = text.lines().filter(|l| l.starts_with("{\"i\"")).count();
        let said: u64 = text.lines().filter(|l| l.contains("\"dropped\"")).filter_map(|l| l.split("\"lines\":").nth(1)?.trim_end_matches('}').parse::<u64>().ok()).sum();
        assert_eq!(kept as u64 + said + w.dropped(), (QUEUE * 8) as u64, "every line is either written or counted as dropped");
    }

    #[test]
    fn a_session_is_capped_by_rotating_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let limits = Limits { segment: 1000, segments: 3 };
        let w = Writer::open(&path, limits, Some("{\"session\":\"x\"}".into())).unwrap();
        for i in 0..400 {
            w.send(format!("{{\"line\":{i:04}}}"));
            if i % 50 == 49 {
                w.flush();
            }
        }
        w.flush();
        drop(w);
        let names: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert!(names.contains(&"events.jsonl".to_string()) && names.contains(&"events.1.jsonl".to_string()) && names.contains(&"events.2.jsonl".to_string()), "{names:?}");
        assert!(!names.contains(&"events.3.jsonl".to_string()), "{names:?}");
        let total: u64 = names.iter().map(|n| std::fs::metadata(dir.path().join(n)).unwrap().len()).sum();
        assert!(total < 3 * 1000 + 3 * 200, "the session is capped, not {total} bytes");
        let newest = std::fs::read_to_string(&path).unwrap();
        assert!(newest.starts_with("{\"event\":\"segment\""), "a rotated file says what it is part of: {newest}");
        assert!(newest.contains("{\"line\":0399}"), "the newest lines are kept");
    }

    #[test]
    fn a_rotation_that_cannot_make_its_file_leaves_the_current_one_to_go_on() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        // A folder where the new file would go: making the file fails every time
        std::fs::create_dir(dir.path().join("events.jsonl.new")).unwrap();
        let w = Writer::open(&path, Limits { segment: 100, segments: 3 }, None).unwrap();
        let began = Instant::now();
        for i in 0..300 {
            w.send(format!("{{\"line\":{i:04}}}"));
        }
        w.flush();
        assert!(began.elapsed() < Duration::from_secs(3));
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 300, "no line is lost, and the file is not rotated away");
        assert!(!dir.path().join("events.1.jsonl").exists());
    }

    #[test]
    fn a_link_named_like_a_session_is_not_followed_or_removed() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::fs::write(elsewhere.path().join("keep.txt"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("19980101-000000-9")).unwrap();
        for i in 0..3 {
            std::fs::create_dir_all(dir.path().join(format!("20261207-0000{i:02}-1"))).unwrap();
        }
        prune_sessions(dir.path(), 1, None);
        assert!(elsewhere.path().join("keep.txt").exists());
        assert!(is_session_name("20261207-070844-2428924") && !is_session_name("20261207-070844-") && !is_session_name("notes"));
    }

    #[test]
    fn old_sessions_are_pruned_but_the_last_ones_and_the_current_stay() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..25 {
            std::fs::create_dir_all(dir.path().join(format!("20261207-0000{i:02}-1"))).unwrap();
        }
        std::fs::write(dir.path().join("stray.txt"), "x").unwrap();
        // Folders that are not a session's, and sort oldest, are left alone
        std::fs::create_dir_all(dir.path().join("0-notes")).unwrap();
        std::fs::create_dir_all(dir.path().join("19990101-000000-1x")).unwrap();
        let removed = prune_sessions(dir.path(), 20, None);
        assert_eq!(removed, 5);
        assert!(dir.path().join("0-notes").is_dir() && dir.path().join("19990101-000000-1x").is_dir(), "folders that are not sessions stay");
        let mut left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).filter(|n| n != "stray.txt" && n != "0-notes" && n != "19990101-000000-1x").collect();
        left.sort();
        assert_eq!(left.len(), 20);
        assert_eq!(left[0], "20261207-000005-1");
        assert!(dir.path().join("stray.txt").exists());
        // The current one is never taken, even when it sorts old
        let keep = dir.path().join("20261207-000005-1");
        prune_sessions(dir.path(), 10, Some(&keep));
        assert!(keep.exists());
    }
}
