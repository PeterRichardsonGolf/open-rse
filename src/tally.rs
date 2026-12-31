//! Keeping the logs short and saying what repeats: the sound and door lines of `events.jsonl`, the
//! check for the same thing happening over and over, and the dump's latest log lines.

use std::collections::{HashMap, VecDeque};

/// Repeats of one thing from one source within this many seconds are one line with a count
pub const FOLD_SECONDS: f64 = 1.0;
/// The same thing from the same source more than this many times ...
pub const REPEAT_TIMES: usize = 10;
/// ... in this many seconds is written as `repeating`, once
pub const REPEAT_SECONDS: f64 = 2.0;
/// ... and again only after it has stopped for this many seconds
pub const REPEAT_REARM_SECONDS: f64 = 5.0;
/// The most lines the dump's latest log keeps
pub const RECENT_LOG: usize = 60;

/// One sound or door thing that happened
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    /// `sound` or `door`
    pub event: &'static str,
    /// The sound's file, or the door's name
    pub name: String,
    /// Who or what made it
    pub by: String,
    /// What it was (`start`, `open`, ...): notes of one name and source fold only with the same
    pub what: String,
    /// The rest of the line's fields, as JSON (`"distance":10,"loop":false`)
    pub fields: String,
    /// Gun-fire and footsteps, which repeat by nature: never `repeating`
    pub periodic: bool,
    /// Whether it counts towards `repeating` (a loop's stop does not: its start has)
    pub counts: bool,
}

/// `s` as a JSON string
pub fn quote(s: &str) -> String {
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

/// A line held for its second
struct Held {
    since: f64,
    t: f32,
    note: Note,
    count: u32,
}

/// How often one thing from one source has happened lately
#[derive(Default)]
struct Watch {
    times: VecDeque<f64>,
    last: f64,
    raised: bool,
}

/// Folds notes into lines and raises `repeating`
#[derive(Default)]
pub struct Tally {
    held: VecDeque<Held>,
    watched: HashMap<(&'static str, String, String), Watch>,
    raised: Vec<(&'static str, String, String)>,
}

fn line(h: &Held) -> String {
    let n = &h.note;
    let fields = if n.fields.is_empty() { String::new() } else { format!(",{}", n.fields) };
    let count = if h.count > 1 { format!(",\"count\":{}", h.count) } else { String::new() };
    format!("{{\"t\":{:.2},\"event\":\"{}\",\"name\":{},\"by\":{}{fields}{count}}}", h.t, n.event, quote(&n.name), quote(&n.by))
}

impl Tally {
    /// Takes a note at `clock` seconds (what folding and repeats are timed by), game time `t`; the
    /// lines now due
    pub fn add(&mut self, clock: f64, t: f32, note: Note) -> Vec<String> {
        let mut out = self.tick(clock);
        if note.counts && !note.periodic {
            out.extend(self.watch(clock, t, &note));
        }
        match self.held.iter_mut().find(|h| h.note.event == note.event && h.note.name == note.name && h.note.by == note.by && h.note.what == note.what) {
            Some(h) => h.count += 1,
            None => self.held.push_back(Held { since: clock, t, note, count: 1 }),
        }
        out
    }

    fn watch(&mut self, clock: f64, t: f32, note: &Note) -> Option<String> {
        let key = (note.event, note.name.clone(), note.by.clone());
        let w = self.watched.entry(key.clone()).or_default();
        if clock - w.last >= REPEAT_REARM_SECONDS || clock < w.last {
            (w.raised, w.times) = (false, VecDeque::new());
        }
        w.last = clock;
        if w.raised {
            return None;
        }
        w.times.push_back(clock);
        while w.times.front().is_some_and(|&first| clock - first > REPEAT_SECONDS) {
            w.times.pop_front();
        }
        if w.times.len() <= REPEAT_TIMES {
            return None;
        }
        w.raised = true;
        let text = format!("{{\"t\":{t:.2},\"event\":\"repeating\",\"what\":\"{}\",\"name\":{},\"by\":{},\"count\":{}}}", key.0, quote(&key.1), quote(&key.2), w.times.len());
        if !self.raised.contains(&key) {
            self.raised.push(key);
        }
        Some(text)
    }

    /// The lines whose second is over at `clock`
    pub fn tick(&mut self, clock: f64) -> Vec<String> {
        // A watch quiet for long enough would start again: it need not be kept
        self.watched.retain(|_, w| clock >= w.last && clock - w.last < REPEAT_REARM_SECONDS);
        let mut out = Vec::new();
        // They are held in the order they were first noted
        // A clock that went back (a restart) holds nothing over
        while self.held.front().is_some_and(|h| clock - h.since >= FOLD_SECONDS || clock < h.since) {
            out.extend(self.held.pop_front().map(|h| line(&h)));
        }
        out
    }

    /// Every line still held: before a dump and at the end
    pub fn finish(&mut self) -> Vec<String> {
        self.held.drain(..).map(|h| line(&h)).collect()
    }

    /// Every `repeating` raised so far, as (event, name, by)
    pub fn repeating(&self) -> &[(&'static str, String, String)] {
        &self.raised
    }
}

/// One line of the latest log, and how often it was said
struct Said {
    line: String,
    /// Its first and last time, when it starts with one (`t=1.00 `); the rest of it
    times: Option<(f64, f64)>,
    body: String,
    count: u32,
}

/// The dump's latest log: lines that differ only in their time are one, with a count and the first
/// and last time
#[derive(Default)]
pub struct RecentLog {
    said: VecDeque<Said>,
}

impl RecentLog {
    pub fn push(&mut self, line: String) {
        let timed = line.strip_prefix("t=").and_then(|r| r.split_once(' ')).and_then(|(t, body)| Some((t.parse::<f64>().ok()?, body.to_string())));
        let (at, body) = match timed {
            Some((at, body)) => (Some(at), body),
            None => (None, line.clone()),
        };
        let mut said = match self.said.iter().position(|s| s.body == body && s.times.is_some() == at.is_some()).and_then(|i| self.said.remove(i)) {
            Some(s) => s,
            None => Said { line, times: at.map(|t| (t, t)), body, count: 0 },
        };
        said.count += 1;
        if let (Some(times), Some(at)) = (said.times.as_mut(), at) {
            times.1 = at;
        }
        self.said.push_back(said);
        if self.said.len() > RECENT_LOG {
            self.said.pop_front();
        }
    }

    /// Oldest (by last time said) first
    pub fn lines(&self) -> Vec<String> {
        self.said.iter().map(|s| match (s.count, s.times) {
            (1, _) => s.line.clone(),
            (n, Some((first, last))) => format!("t={first:.2}..{last:.2} x{n} {}", s.body),
            (n, None) => format!("x{n} {}", s.body),
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(name: &str, by: &str, what: &str) -> Note {
        Note { event: "door", name: name.into(), by: by.into(), what: what.into(), fields: "\"action\":\"open\"".into(), periodic: false, counts: true }
    }

    #[test]
    fn a_long_session_keeps_one_of_each_repeat_and_no_quiet_watch() {
        let mut t = Tally::default();
        for round in 0..3 {
            let start = 100.0 * f64::from(round);
            for k in 0..=REPEAT_TIMES {
                t.add(start + k as f64 * 0.01, 0.0, note("d1", "n4", "open"));
            }
        }
        assert_eq!(t.repeating().len(), 1);
        t.tick(1000.0);
        assert!(t.watched.is_empty());
    }

    #[test]
    fn repeats_within_a_second_are_one_line_with_a_count() {
        let mut t = Tally::default();
        assert!(t.add(10.0, 10.0, note("d1", "n4", "open")).is_empty(), "held for its second");
        assert!(t.add(10.3, 10.3, note("d1", "n4", "open")).is_empty());
        assert!(t.add(10.6, 10.6, note("d1", "n4", "open")).is_empty());
        assert!(t.tick(10.9).is_empty());
        assert_eq!(t.tick(11.0), vec!["{\"t\":10.00,\"event\":\"door\",\"name\":\"d1\",\"by\":\"n4\",\"action\":\"open\",\"count\":3}".to_string()]);
        assert!(t.finish().is_empty());
    }

    #[test]
    fn another_source_or_another_action_is_its_own_line_and_one_alone_has_no_count() {
        let mut t = Tally::default();
        for n in [note("d1", "n4", "open"), note("d1", "n5", "open"), note("d1", "n4", "close")] {
            t.add(1.0, 1.0, n);
        }
        let lines = t.finish();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines.iter().all(|l| !l.contains("count")), "{lines:?}");
    }

    fn repeats(lines: &[String]) -> usize {
        lines.iter().filter(|l| l.contains("\"event\":\"repeating\"")).count()
    }

    #[test]
    fn more_than_ten_in_two_seconds_is_repeating_once_and_again_only_after_five_quiet() {
        let mut t = Tally::default();
        let mut out = Vec::new();
        for k in 0..10 {
            out.extend(t.add(k as f64 * 0.1, 0.0, note("d1", "n4", "open")));
        }
        assert_eq!(repeats(&out), 0, "ten is not more than ten");
        out.extend(t.add(1.0, 7.0, note("d1", "n4", "open")));
        assert_eq!(out.iter().filter(|l| l.contains("repeating")).cloned().collect::<Vec<_>>(),
            vec!["{\"t\":7.00,\"event\":\"repeating\",\"what\":\"door\",\"name\":\"d1\",\"by\":\"n4\",\"count\":11}".to_string()]);
        // It goes on for a long while: said once
        for k in 0..100 {
            out.extend(t.add(1.1 + k as f64 * 0.1, 0.0, note("d1", "n4", "open")));
        }
        assert_eq!(repeats(&out), 1);
        assert_eq!(t.repeating(), [("door", "d1".to_string(), "n4".to_string())]);
        // A pause under five seconds is not a stop
        let mut again = Vec::new();
        for k in 0..20 {
            again.extend(t.add(15.0 + k as f64 * 0.05, 0.0, note("d1", "n4", "open")));
        }
        assert_eq!(repeats(&again), 0);
        for k in 0..20 {
            again.extend(t.add(30.0 + k as f64 * 0.05, 0.0, note("d1", "n4", "open")));
        }
        assert_eq!(repeats(&again), 1, "after five seconds stopped, it is said again");
    }

    #[test]
    fn opening_and_closing_in_turn_counts_as_one_thing_repeating() {
        let mut t = Tally::default();
        let mut out = Vec::new();
        for k in 0..12 {
            out.extend(t.add(k as f64 * 0.1, 0.0, note("d1", "plate", if k % 2 == 0 { "open" } else { "close" })));
        }
        assert_eq!(repeats(&out), 1, "{out:?}");
    }

    #[test]
    fn gunfire_and_footsteps_and_stops_never_raise_it() {
        let mut t = Tally::default();
        let mut out = Vec::new();
        for k in 0..60 {
            out.extend(t.add(k as f64 * 0.07, 0.0, Note { periodic: true, ..note("shot.wav", "p0", "start") }));
            out.extend(t.add(k as f64 * 0.07, 0.0, Note { counts: false, ..note("loop.wav", "p1", "stop") }));
        }
        assert_eq!(repeats(&out), 0);
    }

    #[test]
    fn a_clock_that_goes_back_as_at_a_restart_holds_nothing_and_counts_afresh() {
        let mut t = Tally::default();
        for k in 0..12 {
            t.add(500.0 + k as f64 * 0.1, 500.0, note("d1", "n4", "open"));
        }
        assert_eq!(t.tick(0.5).len(), 1, "what was held goes out");
        let mut out = Vec::new();
        for k in 0..12 {
            out.extend(t.add(1.0 + k as f64 * 0.1, 1.0, note("d1", "n4", "open")));
        }
        assert_eq!(repeats(&out), 1, "{out:?}");
    }

    #[test]
    fn the_latest_log_folds_lines_equal_but_for_their_time() {
        let mut log = RecentLog::default();
        log.push("t=1.00 character 18 opens door a".into());
        log.push("t=1.03 character 55 opens door a".into());
        log.push("t=1.07 character 18 opens door a".into());
        log.push("no time here".into());
        log.push("t=2.73 character 18 opens door a".into());
        assert_eq!(log.lines(), vec![
            "t=1.03 character 55 opens door a".to_string(),
            "no time here".to_string(),
            "t=1.00..2.73 x3 character 18 opens door a".to_string(),
        ]);
        for k in 0..100 {
            log.push(format!("t=3.00 line {k}"));
        }
        assert_eq!(log.lines().len(), RECENT_LOG);
    }
}
