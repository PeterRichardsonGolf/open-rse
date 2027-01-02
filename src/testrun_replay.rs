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

/// The elite rules a scene was made under (the parts `push` and `clearwait`, and whether the guns
/// handled as modern, whatever made them so). A scene with none was made before they were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EliteRules {
    pub push: bool,
    pub modern_handling: bool,
    pub clearwait: bool,
    /// The elite `fire` part, which picks the modes of a shot (`Sim::fire_select` presses the key by it), and whether the team's AI
    /// was the elite one; none in a scene that did not keep them, which goes by the settings
    pub fire: Option<bool>,
    pub elite: Option<bool>,
    /// The `friendly_fire` setting and the elite `friends` part a scene of the gun handling rule was made under, which decide
    /// whom an Elite man's rounds hurt and hold for; none in a scene without them, which goes by the settings
    pub friendly_fire: Option<bool>,
    pub friends: Option<bool>,
}

impl EliteRules {
    /// The rules a scene plays under: those it was made under, else (an older scene) the rules of
    /// before them: no `push`, no `clearwait`, and the handling as the setting
    /// (`setting_modern`) alone gave it
    pub fn for_replay(made: Option<EliteRules>, setting_modern: bool) -> EliteRules {
        made.unwrap_or(EliteRules { push: false, modern_handling: setting_modern, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None })
    }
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
    /// The elite rules it was made under (none: made before they were)
    pub elite: Option<EliteRules>,
    /// The recording version whose rules the scene was played under (`recording::VERSION`); 0 in a scene recorded before it
    /// was kept, whose rules are those of before the rules that came with it
    pub rules: u8,
    /// The rules it was played by that have a bit of their own (`recording::RuleFlags`); none in a scene recorded before
    /// they were kept
    pub rule_flags: crate::recording::RuleFlags,
    /// Whether its hunt's terrorists ran the rules of engagement drawn for their teams, as the scene was played (a card
    /// may turn the rule off); none in a scene recorded before it was kept, which goes by its version (`hunt_rule`)
    pub hunt_roe: Option<bool>,
    /// What the guns started in (`recording::Rules::start_modes`, as `StartModes::codes`, then `start_global`) as the scene was played, the PREFERRED
    /// RATE OF FIRE and its class rows in one; none in a scene recorded before it was kept, which goes by the settings
    pub start_modes: Option<[u8; 5]>,
    /// Whether the doors were free for the player's hand (`recording::Rules::free_doors`); not so in a scene without
    /// the line
    pub free_doors: bool,
}

impl Header {
    /// Whether the scene's hunt terrorists run their teams' drawn rules of engagement: as it was played, or by its version
    pub fn hunt_rule(&self) -> bool {
        self.hunt_roe.unwrap_or_else(|| crate::recording::hunt_roe_in(self.rules))
    }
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

/// A scene's flags word holds the aim assist's capture in its bits 16 to 23 and the scope presses in bits 24 to 28 (a scene of
/// a game without `Sim::gun_handling` has neither), AUTO-TARGETING's cone in bits 32 to 39, the hand on a door in bits 40 to 47, and the five keys' press in bits 48 to 55
fn flags(i: &Input) -> u64 {
    BITS.iter().enumerate().map(|(n, f)| u64::from(f(i)) << n).sum::<u64>() | u64::from(i.assist) << 16 | u64::from(i.zoom) << 24 | u64::from(i.auto) << 32 | u64::from(i.door as u8) << 40 | u64::from(i.select) << 48
}

fn from_flags(yaw: u16, pitch: u16, f: u64, observer: Option<[f32; 3]>) -> Input {
    let b = |n: usize| f & (1 << n) != 0;
    Input {
        item: false,
        detonate: false,
        yaw, pitch, forward: b(0), back: b(1), left: b(2), right: b(3), run: b(4), crouch: b(5), peek_left: b(6), peek_right: b(7),
        fire: b(8), use_key: b(9), reload: b(10), gun: b(11), grenade: b(12), toggle_culling: b(13), firemode: b(14), observer, stick: 0,
        assist: (f >> 16 & 0xFF) as u8, zoom: (f >> 24 & u64::from(crate::sim::ZOOM_ALL)) as u8, auto: (f >> 32 & 0xFF) as u8, door: (f >> 40 & 0xFF) as u8 as i8, select: (f >> 48 & 0xFF) as u8,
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
        self.try_to_text().expect("a scene of a version this writes")
    }

    /// The text, unless the header's version names rules this build lacks
    pub fn try_to_text(&self) -> Result<String, String> {
        let h = &self.header;
        check_rules(h)?;
        let mut out = format!("{MAGIC}\nlist {}\ntest {}\nrev {}\nseed {}\nbuild {}\nexact {}\nticks {}\nchecksum {:016x}\nrules {}\n--\n",
            h.list, h.test, h.rev, h.seed, h.build, if h.exact { "yes" } else { "no" }, h.ticks, h.checksum, h.rules);
        if let Some(r) = h.elite {
            let more = match (r.fire, r.elite, r.friendly_fire, r.friends) {
                (Some(f), Some(e), Some(ff), Some(fr)) => format!(" {} {} {} {}", u8::from(f), u8::from(e), u8::from(ff), u8::from(fr)),
                (Some(f), Some(e), _, _) => format!(" {} {}", u8::from(f), u8::from(e)),
                _ => String::new(),
            };
            out.insert_str(out.len() - "--\n".len(), &format!("elite {} {} {}{more}\n", u8::from(r.push), u8::from(r.modern_handling), u8::from(r.clearwait)));
        }
        if h.rule_flags.bits() != 0 {
            out.insert_str(out.len() - "--\n".len(), &format!("flags {}\n", h.rule_flags.bits()));
        }
        if let Some(on) = h.hunt_roe {
            out.insert_str(out.len() - "--\n".len(), &format!("hunt_roe {}\n", u8::from(on)));
        }
        if h.free_doors {
            out.insert_str(out.len() - "--\n".len(), "free_doors 1\n");
        }
        if let Some(c) = h.start_modes {
            out.insert_str(out.len() - "--\n".len(), &format!("start_modes {} {} {} {} {}\n", c[0], c[1], c[2], c[3], c[4]));
        }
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
        Ok(out)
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
                "rules" => h.rules = value.parse().map_err(|_| bad("rules"))?,
                "flags" => h.rule_flags = crate::recording::RuleFlags::from_bits(value.parse().map_err(|_| bad("flags"))?).map_err(|e| e.to_string())?,
                "hunt_roe" => h.hunt_roe = Some(value == "1"),
                "free_doors" => h.free_doors = value == "1",
                "start_modes" => {
                    let mut codes: Vec<u8> = value.split(' ').filter_map(|c| c.parse().ok()).collect();
                    // Four rows, and the option itself after them (a scene of the four alone has the option in its rows)
                    if codes.len() == 4 {
                        codes.push(0);
                    }
                    h.start_modes = Some(<[u8; 5]>::try_from(codes).map_err(|_| format!("the recording's start modes are four or five numbers: {value:?}"))?);
                }
                "elite" => {
                    let bits: Vec<bool> = value.split(' ').map(|b| b == "1").collect();
                    // Three, then the `fire` part and the team's AI after them (a scene of the three keeps neither: the settings say)
                    let (push, modern_handling, clearwait, fire, elite, friendly_fire, friends) = match bits[..] {
                        [a, b, c] => (a, b, c, None, None, None, None),
                        [a, b, c, d, e] => (a, b, c, Some(d), Some(e), None, None),
                        [a, b, c, d, e, f, g] => (a, b, c, Some(d), Some(e), Some(f), Some(g)),
                        _ => return Err(format!("the recording's elite rules are three, five or seven 0 or 1: {value:?}")),
                    };
                    h.elite = Some(EliteRules { push, modern_handling, clearwait, fire, elite, friendly_fire, friends });
                }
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
                    let input = from_flags(yaw.parse().map_err(|_| wrong())?, pitch.parse().map_err(|_| wrong())?, u64::from_str_radix(bits, 16).map_err(|_| wrong())?, observer);
                    entries.push(Entry::Ticks(input, count));
                }
                [""] => {}
                _ => return Err(wrong()),
            }
        }
        check_rules(&h)?;
        if counted != h.ticks {
            return Err(format!("the recording says {} ticks and holds {counted}: it is cut short", h.ticks));
        }
        Ok(SceneLog { header: h, entries })
    }
}

/// The rules a scene's header names: rule flags only from the version that holds them, and the fire mode's rule only with a hunt
/// that had its rules of engagement (the chain the rule follows)
fn check_rules(h: &Header) -> Result<(), String> {
    if h.rule_flags.bits() != 0 && h.rules < crate::recording::RULE_FLAGS_FROM {
        return Err(format!("rule flags come with rules {} or later, and the scene's are {}", crate::recording::RULE_FLAGS_FROM, h.rules));
    }
    if h.rule_flags.has(crate::recording::RuleFlags::FIRE_SELECTION) && !h.hunt_rule() {
        return Err("the fire mode's rule comes with a hunt's rules of engagement, and the scene says it had none".to_string());
    }
    if h.rule_flags.has(crate::recording::RuleFlags::TERRORIST_PACE) && !h.hunt_rule() {
        return Err("the terrorists' pace rule comes with a hunt's rules of engagement, and the scene says it had none".to_string());
    }
    Ok(())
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
    fn rv_a_scene_keeps_the_elite_rules_it_was_made_under_and_an_old_one_plays_without_them() {
        let mut l = log();
        let made = EliteRules { push: false, modern_handling: true, clearwait: true, fire: None, elite: None, friendly_fire: None, friends: None };
        l.header.elite = Some(made);
        let text = l.to_text();
        assert!(text.contains("\nelite 0 1 1\n"), "{text}");
        assert_eq!(SceneLog::from_text(&text).unwrap().header.elite, Some(made));
        // A scene of before: no line, and it plays as it was made
        let old = log().to_text();
        assert!(!old.contains("elite"), "{old}");
        assert_eq!(SceneLog::from_text(&old).unwrap().header.elite, None);
        assert_eq!(EliteRules::for_replay(None, true), EliteRules { push: false, modern_handling: true, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None });
        assert_eq!(EliteRules::for_replay(None, false), EliteRules { push: false, modern_handling: false, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None });
        // One that has them plays with them, whatever the settings are now
        assert_eq!(EliteRules::for_replay(Some(made), false), made);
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
    fn a_scene_keeps_whether_the_doors_were_free() {
        for free_doors in [false, true] {
            let log = SceneLog::new(Header { free_doors, ..Header::default() });
            assert_eq!(SceneLog::from_text(&log.to_text()).unwrap().header.free_doors, free_doors);
        }
        assert!(!SceneLog::from_text(&SceneLog::new(Header::default()).to_text()).unwrap().header.free_doors, "a scene without the line");
    }

    #[test]
    fn a_ticks_aim_help_is_kept_in_the_text() {
        let mut l = SceneLog::new(Header::default());
        l.tick(Input { fire: true, assist: 143, auto: 180, zoom: crate::sim::ZOOM_IN, ..Input::default() });
        l.tick(Input { door: -10, ..Input::default() });
        l.tick(Input { door: 100, ..Input::default() });
        assert_eq!(SceneLog::from_text(&l.to_text()).unwrap().entries, l.entries);
    }

    #[test]
    fn a_log_goes_to_text_and_back() {
        let l = log();
        let text = l.to_text();
        assert!(text.starts_with("rr-scene-replay 1\nlist ai-teammates\ntest hold\nrev 2\nseed 77\nbuild abc\nexact yes\nticks 7\nchecksum deadbeef01234567\nrules 0\n--\n"), "{text}");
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

    #[test]
    fn a_scene_keeps_the_rules_it_was_played_under_and_an_old_one_has_none() {
        let mut l = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: 91, exact: true, ..Header::default() });
        l.tick(Input::default());
        let back = SceneLog::from_text(&l.to_text()).unwrap();
        assert_eq!(back.header.rules, 91);
        assert!(crate::recording::escort_sight_in(back.header.rules));
        // A scene recorded before the line was kept reads as the rules of before the rule
        let old = l.to_text().replace("rules 91\n", "");
        let back = SceneLog::from_text(&old).unwrap();
        assert_eq!(back.header.rules, 0);
        assert!(!crate::recording::escort_sight_in(back.header.rules));
    }

    // A scene keeps the rules that have a bit of their own as one number; one without it has none, and a bit this build
    // does not know is refused
    #[test]
    fn a_scene_keeps_its_rule_flags_and_refuses_a_bit_it_does_not_know() {
        use crate::recording::RuleFlags;
        let mut l = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: 104, exact: true, rule_flags: RuleFlags::from_bits(RuleFlags::HUMAN_COLLISION).unwrap(), ..Header::default() });
        l.header.ticks = 0;
        let text = l.to_text();
        assert!(text.contains("\nflags 1\n"), "{text}");
        assert_eq!(SceneLog::from_text(&text).unwrap().header.rule_flags, RuleFlags::from_bits(1).unwrap());
        // None is not written, and a scene without the line has none
        let none = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: 104, exact: true, ..Header::default() }).to_text();
        assert!(!none.contains("flags"), "{none}");
        assert_eq!(SceneLog::from_text(&none).unwrap().header.rule_flags, RuleFlags::default());
        let bad = text.replace("flags 1\n", &format!("flags {}\n", 1 | 1 << 31));
        assert!(SceneLog::from_text(&bad).is_err());
    }

    #[test]
    fn a_scene_with_the_fire_mode_flag_whose_hunt_had_no_rules_of_engagement_is_neither_read_nor_written() {
        let fire = crate::recording::RuleFlags::from_bits(crate::recording::RuleFlags::FIRE_SELECTION).unwrap();
        let mut l = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: 104, rule_flags: fire, exact: true, hunt_roe: Some(false), ..Header::default() });
        l.tick(Input::default());
        assert!(l.try_to_text().is_err());
        l.header.hunt_roe = Some(true);
        let text = l.to_text();
        assert!(SceneLog::from_text(&text).is_ok());
        assert!(SceneLog::from_text(&text.replace("hunt_roe 1", "hunt_roe 0")).is_err());
        // The same card with the bit clear is a scene of its own kind
        assert!(SceneLog::from_text(&text.replace("hunt_roe 1", "hunt_roe 0").replace("flags 2", "flags 0")).is_ok());
    }

    #[test]
    fn a_scene_keeps_bit_1_for_the_fire_mode_and_no_flag_is_written_below_104() {
        use crate::recording::RuleFlags;
        let both = RuleFlags::from_bits(RuleFlags::HUMAN_COLLISION | RuleFlags::FIRE_SELECTION).unwrap();
        let mut l = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: 104, rule_flags: both, exact: true, ..Header::default() });
        l.tick(Input::default());
        let text = l.to_text();
        assert!(text.contains("\nflags 3\n"), "{text}");
        assert_eq!(SceneLog::from_text(&text).unwrap().header.rule_flags, both);
        // A scene of a version before the flags has none to keep
        l.header.rules = 103;
        assert!(l.try_to_text().is_err());
        assert!(SceneLog::from_text(&text.replace("rules 104", "rules 103")).is_err());
        // One with only bit 0 reads as the fire mode off
        assert!(!SceneLog::from_text(&text.replace("flags 3", "flags 1")).unwrap().header.rule_flags.has(RuleFlags::FIRE_SELECTION));
    }

    #[test]
    fn a_scene_keeps_the_elite_fire_part_and_the_team_ai_and_an_old_line_keeps_neither() {
        let made = EliteRules { push: true, modern_handling: false, clearwait: true, fire: Some(false), elite: Some(true), friendly_fire: None, friends: None };
        let mut l = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: 104, exact: true, elite: Some(made), ..Header::default() });
        l.tick(Input::default());
        let text = l.to_text();
        assert!(text.contains("\nelite 1 0 1 0 1\n"), "{text}");
        assert_eq!(SceneLog::from_text(&text).unwrap().header.elite, Some(made));
        // The three numbers of before: the settings say, whatever the scene's team had
        let old = text.replace("elite 1 0 1 0 1", "elite 1 0 1");
        assert_eq!(SceneLog::from_text(&old).unwrap().header.elite, Some(EliteRules { fire: None, elite: None, ..made }));
        assert!(SceneLog::from_text(&text.replace("elite 1 0 1 0 1", "elite 1 0 1 0")).is_err());
    }

    // A scene of the gun handling rule pins the friendly fire setting and the elite `friends` part it was made under: they decide whom an
    // elite man's rounds hurt and hold for, so a replay under other settings would play another game (review)
    #[test]
    fn a_scene_keeps_friendly_fire_and_the_friends_part_review() {
        let made = EliteRules { push: true, modern_handling: false, clearwait: true, fire: Some(false), elite: Some(true), friendly_fire: Some(true), friends: Some(false) };
        let mut l = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: 104, exact: true, elite: Some(made), ..Header::default() });
        l.tick(Input::default());
        let text = l.try_to_text().unwrap();
        assert!(text.contains("\nelite 1 0 1 0 1 1 0\n"), "{text}");
        assert_eq!(SceneLog::from_text(&text).unwrap().header.elite, Some(made));
        let old = text.replace("elite 1 0 1 0 1 1 0", "elite 1 0 1 0 1");
        assert_eq!(SceneLog::from_text(&old).unwrap().header.elite, Some(EliteRules { friendly_fire: None, friends: None, ..made }));
        assert!(SceneLog::from_text(&text.replace("elite 1 0 1 0 1 1 0", "elite 1 0 1 0 1 1")).is_err());
    }

    #[test]
    fn a_scene_keeps_what_its_guns_started_in_and_an_old_one_has_none() {
        let starts = crate::sim::arms::StartModes([crate::sim::arms::StartPref::Safety, crate::sim::arms::StartPref::Single, crate::sim::arms::StartPref::Inherit, crate::sim::arms::StartPref::Burst]);
        let mut l = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: 104, exact: true, start_modes: Some([starts.codes()[0], starts.codes()[1], starts.codes()[2], starts.codes()[3], crate::sim::arms::StartPref::Auto as u8]), ..Header::default() });
        l.tick(Input::default());
        let back = SceneLog::from_text(&l.to_text()).unwrap();
        let kept = back.header.start_modes.unwrap();
        assert_eq!((crate::sim::arms::StartModes::from_codes([kept[0], kept[1], kept[2], kept[3]]), kept[4]), (Some(starts), crate::sim::arms::StartPref::Auto as u8));
        // A scene recorded before the line was kept goes by the settings
        let old = l.to_text().replace("start_modes 4 1 0 2 3\n", "");
        assert_eq!(SceneLog::from_text(&old).unwrap().header.start_modes, None);
        assert!(SceneLog::from_text(&l.to_text().replace("start_modes 4 1 0 2 3", "start_modes 4 1")).is_err());
    }

    // A scene keeps whether its hunt's terrorists ran their drawn rules of engagement as it was played (a card may
    // have turned the rule off); one made before the line was kept goes by its version
    #[test]
    fn a_scene_keeps_its_hunt_rule_and_an_old_one_goes_by_its_version() {
        for kept in [false, true] {
            let mut l = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: 96, exact: true, hunt_roe: Some(kept), ..Header::default() });
            l.tick(Input::default());
            let back = SceneLog::from_text(&l.to_text()).unwrap();
            assert_eq!(back.header.hunt_roe, Some(kept));
            assert_eq!(back.header.hunt_rule(), kept);
        }
        for (version, on) in [(0, false), (94, false), (95, false), (96, true)] {
            let l = SceneLog::new(Header { list: "l".into(), test: "t".into(), rules: version, exact: true, ..Header::default() });
            let back = SceneLog::from_text(&l.to_text()).unwrap();
            assert_eq!((back.header.hunt_roe, back.header.hunt_rule()), (None, on), "version {version}");
        }
    }
}
