//! The recording of a test scene, so that a mark can be played again without anyone playing it.
//!
//! The recording system of recording.rs holds the inputs of a game alone; a test scene has a
//! team and steps that put things where they are, which it does not hold. So a scene's log is
//! everything that came into the sim from outside, in order: the steps that took no game time
//! (`pos`, `team`, `terrorist`...), the orders given to the team, and the player's input of each
//! tick (the same input recording.rs stores, and the keys and the mouse already in it). The
//! level, the difficulty, the team and the seed come from the test, which the log names. Played
//! again, the scene is staged the same, the log feeds the game, and the sim's checksum at the end
//! is compared with the one the log kept: they match when the game is deterministic.
//!
//! It is a text file, `replay.txt`, in the mark's folder:
//!
//! ```text
//! rr-scene-replay 1
//! list ai-teammates
//! test follow-corridor
//! rev 1
//! seed 123
//! build 1a2b3c4
//! exact yes
//! ticks 540
//! checksum 00ab12cd34ef5678
//! --
//! step pos 42060,31967,37460 180
//! order hold
//! tick 60 12345 0 10 (60 ticks with this input)
//! ```

use std::collections::VecDeque;

use crate::sim::Input;
use crate::sim::squad::Command;

pub const MAGIC: &str = "rr-scene-replay 1";
/// The file a mark's recording is in
pub const FILE: &str = "replay.txt";

/// One thing that came into the game from outside
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A step of the scene that took no time, as a list writes it
    Step(String),
    /// An order to the team, given before the tick that follows
    Order(Command),
    /// The player's input for `n` ticks in a row
    Ticks(Input, u32),
}

/// Who the log is of, and how it ended
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    pub list: String,
    pub test: String,
    pub rev: u32,
    pub seed: u64,
    pub build: String,
    /// Whether the scene began with a game of its own: false when it carried on a level that the
    /// test before it left, which cannot be played again alone
    pub exact: bool,
    pub ticks: u64,
    /// The sim's checksum after the last tick
    pub checksum: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneLog {
    pub header: Header,
    pub entries: Vec<Entry>,
}

// The input's buttons, as bits
const BITS: [fn(&Input) -> bool; 15] = [
    |i| i.forward, |i| i.back, |i| i.left, |i| i.right, |i| i.run, |i| i.crouch, |i| i.peek_left,
    |i| i.peek_right, |i| i.fire, |i| i.use_key, |i| i.reload, |i| i.gun, |i| i.grenade, |i| i.toggle_culling,
    |i| i.firemode,
];

fn flags(i: &Input) -> u32 {
    BITS.iter().enumerate().map(|(n, f)| u32::from(f(i)) << n).sum()
}

fn from_flags(yaw: u16, pitch: u16, f: u32, observer: Option<[f32; 3]>) -> Input {
    let b = |n: usize| f & (1 << n) != 0;
    Input {
        yaw, pitch, forward: b(0), back: b(1), left: b(2), right: b(3), run: b(4), crouch: b(5), peek_left: b(6), peek_right: b(7),
        fire: b(8), use_key: b(9), reload: b(10), gun: b(11), grenade: b(12), toggle_culling: b(13), firemode: b(14), observer,
    }
}

impl SceneLog {
    pub fn new(header: Header) -> SceneLog {
        SceneLog { header, entries: Vec::new() }
    }

    pub fn step(&mut self, line: String) {
        self.entries.push(Entry::Step(line));
    }

    pub fn order(&mut self, command: Command) {
        self.entries.push(Entry::Order(command));
    }

    /// The input of one tick: the same as the last tick's makes a longer run
    pub fn tick(&mut self, input: Input) {
        self.header.ticks += 1;
        if let Some(Entry::Ticks(last, n)) = self.entries.last_mut() {
            if *last == input {
                *n += 1;
                return;
            }
        }
        self.entries.push(Entry::Ticks(input, 1));
    }

    pub fn to_text(&self) -> String {
        let h = &self.header;
        let mut out = format!("{MAGIC}\nlist {}\ntest {}\nrev {}\nseed {}\nbuild {}\nexact {}\nticks {}\nchecksum {:016x}\n--\n",
            h.list, h.test, h.rev, h.seed, h.build, if h.exact { "yes" } else { "no" }, h.ticks, h.checksum);
        for e in &self.entries {
            match e {
                Entry::Step(line) => out.push_str(&format!("step {line}\n")),
                Entry::Order(c) => out.push_str(&format!("order {}\n", c.name())),
                Entry::Ticks(i, n) => {
                    out.push_str(&format!("tick {n} {} {} {:x}", i.yaw, i.pitch, flags(i)));
                    if let Some(o) = i.observer {
                        out.push_str(&format!(" {},{},{}", o[0], o[1], o[2]));
                    }
                    out.push('\n');
                }
            }
        }
        out
    }

    pub fn from_text(text: &str) -> Result<SceneLog, String> {
        let mut lines = text.lines();
        if lines.next() != Some(MAGIC) {
            return Err(format!("not a scene recording: the first line is {MAGIC:?}"));
        }
        let mut h = Header::default();
        for line in lines.by_ref() {
            if line == "--" {
                break;
            }
            let (key, value) = line.split_once(' ').ok_or_else(|| format!("a header line is `key value`, not {line:?}"))?;
            let bad = |what: &str| format!("the recording's {what} is not a number: {value:?}");
            match key {
                "list" => h.list = value.to_string(),
                "test" => h.test = value.to_string(),
                "rev" => h.rev = value.parse().map_err(|_| bad("rev"))?,
                "seed" => h.seed = value.parse().map_err(|_| bad("seed"))?,
                "build" => h.build = value.to_string(),
                "exact" => h.exact = value == "yes",
                "ticks" => h.ticks = value.parse().map_err(|_| bad("ticks"))?,
                "checksum" => h.checksum = u64::from_str_radix(value, 16).map_err(|_| bad("checksum"))?,
                _ => {}
            }
        }
        let mut entries = Vec::new();
        let mut counted = 0u64;
        for (n, line) in lines.enumerate() {
            let words: Vec<&str> = line.split(' ').collect();
            let wrong = || format!("recording line {} is not understood: {line:?}", n + 1);
            match words[..] {
                ["step", ..] => entries.push(Entry::Step(line["step ".len()..].to_string())),
                ["order", name] => entries.push(Entry::Order(Command::from_name(name).ok_or_else(wrong)?)),
                ["tick", count, yaw, pitch, bits, ref rest @ ..] if rest.len() <= 1 => {
                    let observer = match rest {
                        [o] => {
                            let v: Vec<f32> = o.split(',').map(|x| x.parse::<f32>()).collect::<Result<_, _>>().map_err(|_| wrong())?;
                            Some(<[f32; 3]>::try_from(v).map_err(|_| wrong())?)
                        }
                        _ => None,
                    };
                    let count: u32 = count.parse().map_err(|_| wrong())?;
                    counted += u64::from(count);
                    let input = from_flags(yaw.parse().map_err(|_| wrong())?, pitch.parse().map_err(|_| wrong())?, u32::from_str_radix(bits, 16).map_err(|_| wrong())?, observer);
                    entries.push(Entry::Ticks(input, count));
                }
                [""] => {}
                _ => return Err(wrong()),
            }
        }
        if counted != h.ticks {
            return Err(format!("the recording says {} ticks and holds {counted}: it is cut short", h.ticks));
        }
        Ok(SceneLog { header: h, entries })
    }
}

/// A log being played back into the game
#[derive(Debug)]
pub struct SceneReplay {
    pub header: Header,
    entries: VecDeque<Entry>,
    played: u64,
}

impl SceneReplay {
    pub fn new(log: SceneLog) -> SceneReplay {
        SceneReplay { header: log.header, entries: log.entries.into(), played: 0 }
    }

    /// The steps that come next, before the tick that follows them
    pub fn steps_due(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(Entry::Step(_)) = self.entries.front() {
            if let Some(Entry::Step(line)) = self.entries.pop_front() {
                out.push(line);
            }
        }
        out
    }

    /// The order that comes next, if the tick that follows it is the next thing
    pub fn order_due(&mut self) -> Option<Command> {
        match self.entries.front() {
            Some(Entry::Order(c)) => {
                let c = *c;
                self.entries.pop_front();
                Some(c)
            }
            _ => None,
        }
    }

    /// The next tick's input, unless a step or an order has to come first
    pub fn next_tick(&mut self) -> Option<Input> {
        match self.entries.front_mut() {
            Some(Entry::Ticks(input, n)) => {
                let input = *input;
                *n -= 1;
                if *n == 0 {
                    self.entries.pop_front();
                }
                self.played += 1;
                Some(input)
            }
            _ => None,
        }
    }

    pub fn played(&self) -> u64 {
        self.played
    }

    pub fn finished(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(yaw: u16) -> Input {
        Input { yaw, forward: true, run: true, ..Input::default() }
    }

    fn log() -> SceneLog {
        let mut l = SceneLog::new(Header { list: "ai-teammates".into(), test: "hold".into(), rev: 2, seed: 77, build: "abc".into(), exact: true, ..Header::default() });
        l.tick(Input::default());
        l.step("pos 1,2,3 180".to_string());
        l.step("team 3".to_string());
        l.tick(Input::default());
        l.tick(Input::default());
        l.order(Command::Hold);
        for _ in 0..3 {
            l.tick(walk(100));
        }
        l.tick(Input { observer: Some([1.5, 2.0, -3.0]), use_key: true, ..walk(101) });
        l.header.checksum = 0xdead_beef_0123_4567;
        l
    }

    #[test]
    fn a_run_of_equal_ticks_is_one_entry() {
        let l = log();
        assert_eq!(l.header.ticks, 7);
        assert_eq!(l.entries.len(), 7);
        assert_eq!(l.entries[3], Entry::Ticks(Input::default(), 2));
        assert_eq!(l.entries[5], Entry::Ticks(walk(100), 3));
    }

    #[test]
    fn a_log_goes_to_text_and_back() {
        let l = log();
        let text = l.to_text();
        assert!(text.starts_with("rr-scene-replay 1\nlist ai-teammates\ntest hold\nrev 2\nseed 77\nbuild abc\nexact yes\nticks 7\nchecksum deadbeef01234567\n--\n"), "{text}");
        assert!(text.contains("step pos 1,2,3 180\nstep team 3\ntick 2 0 0 0\norder hold\ntick 3 100 0 11"), "{text}");
        assert_eq!(SceneLog::from_text(&text).unwrap(), l);
    }

    #[test]
    fn a_log_that_is_wrong_or_cut_short_is_refused() {
        assert!(SceneLog::from_text("nothing").unwrap_err().contains("not a scene recording"));
        let text = log().to_text();
        let cut: String = text.lines().take(text.lines().count() - 1).map(|l| format!("{l}\n")).collect();
        assert!(SceneLog::from_text(&cut).unwrap_err().contains("cut short"));
        assert!(SceneLog::from_text(&text.replace("order hold", "order dance")).unwrap_err().contains("not understood"));
        assert!(SceneLog::from_text(&text.replace("tick 2 0 0 0", "tick two 0 0 0")).is_err());
    }

    #[test]
    fn a_replay_gives_the_steps_the_orders_and_the_ticks_in_the_order_they_came() {
        let mut r = SceneReplay::new(log());
        assert_eq!(r.steps_due(), Vec::<String>::new());
        assert_eq!(r.order_due(), None);
        assert_eq!(r.next_tick(), Some(Input::default()));
        // The tick after it is the steps': no tick is given before them
        assert_eq!(r.next_tick(), None);
        assert_eq!(r.steps_due(), ["pos 1,2,3 180", "team 3"]);
        assert_eq!(r.next_tick(), Some(Input::default()));
        assert_eq!(r.next_tick(), Some(Input::default()));
        assert_eq!(r.next_tick(), None, "the order comes before the next tick");
        assert_eq!(r.order_due(), Some(Command::Hold));
        for _ in 0..3 {
            assert_eq!(r.next_tick(), Some(walk(100)));
        }
        assert!(!r.finished());
        assert_eq!(r.next_tick().unwrap().observer, Some([1.5, 2.0, -3.0]));
        assert!(r.finished());
        assert_eq!((r.played(), r.next_tick()), (7, None));
    }
}
