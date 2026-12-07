//! The voices: what the team says to orders and events, and what terrorists shout.
//!
//! The team's lines are in `data/sound/<language>/` as `tm_*.wav` (a man's voice) and `tf_*.wav`
//! (a woman's); the original builds a name from a template `tx_<line>.wav` and puts `m` or `f`
//! in place of `x` by the speaker's sex (the `Sex` line of the actor's file). Terrorists' lines
//! are `data/sound/t2/t2_*.wav`. No transcripts are in the data, so what a line says is read
//! from its name (`tm_mndn1`: man down) and may be a word off.
//!
//! The original's radio says a line by its number in a table of 116 templates
//! (`KINDS`, in the original's order): `Line::Kind(n)` is that number. `Radio` is its queue: a line
//! already waiting or playing is not said twice, a line may carry a second that follows when
//! the first is done (a team's colour, then what it is doing), and one is heard at a time.
//!
//! The team build asks `team_line` for a file and plays it; `Event::Sound` with the name from
//! `team_path` does it through the ordinary sound path.

use crate::actor::Sex;

/// The radio's templates (`tx_<name>.wav`), in the order of the original's table: a
/// message is its index here
pub static KINDS: [&str; 116] = [
    "stat", "go_a", "go_b", "go_c", "go_d", "hldup", "stnby", "roger", "ack", "watch", "esc", "esc1", "esc2", "waito", "inpos", "bmdis", "gndis", "bugpl", "chrgp", "brch",
    "pick", "cmpac", "under", "takin", "back2", "back1", "quiet", "notn1", "notn2", "stk", "clr", "clrcv", "eyes", "fire", "mkwy", "bingo", "bmneu", "gnneu", "body", "bugac",
    "chrgr", "cmpdn", "cont", "down", "dry", "heavy", "hstdn", "mndn1", "mndn2", "mur", "objrc", "tkcv", "tngd1", "tngd2", "tngd3", "chk", "objcm", "sec1", "sec2", "algo",
    "alhld", "mvng", "brech", "cover", "def", "flash", "frag", "snfr", "snhld", "snipe", "blue", "gold", "grn", "red", "alsng", "cvrng", "dfnd", "fall", "hldng", "inf",
    "rec", "snpng", "exp1", "cam1", "snblu", "sngld", "sngrn", "snred", "trac1", "trac2", "lost1", "lost2", "cam2", "exp2", "sight", "stay1", "stay2", "come1", "come2", "come3",
    "end", "cmon", "gogo", "mvit", "clos1", "clos2", "wnd1", "wnd2", "wnd3", "wnd4", "wnd5", "inc1", "inc2", "inc3", "cant1", "cant2",
];

/// The radio message with the template `name`
pub fn kind_of(name: &str) -> Option<u8> {
    KINDS.iter().position(|k| *k == name).map(|i| i as u8)
}

/// The messages the code says by name
pub const K_STAT: u8 = 0;
pub const K_HOLD_UP: u8 = 5;
pub const K_STANDING_BY: u8 = 6;
pub const K_ROGER: u8 = 7;
pub const K_ACK: u8 = 8;
pub const K_WATCH: u8 = 9;
pub const K_ESCORTING: u8 = 10;
pub const K_WAITING: u8 = 13;
pub const K_IN_POSITION: u8 = 14;
pub const K_HOSTAGE_DOWN: u8 = 46;
pub const K_TANGO_DOWN: u8 = 52;
pub const K_CHECK: u8 = 55;
pub const K_MOVING: u8 = 61;
pub const K_BLUE: u8 = 70;
pub const K_GOLD: u8 = 71;
pub const K_GREEN: u8 = 72;
pub const K_RED: u8 = 73;
pub const K_ASSAULTING: u8 = 74;
pub const K_COVERING: u8 = 75;
pub const K_DEFENDING: u8 = 76;
pub const K_HOLDING: u8 = 78;
pub const K_INFILTRATING: u8 = 79;
pub const K_RECON: u8 = 80;
pub const K_SNIPING: u8 = 81;
pub const K_BREACHING: u8 = 19;

/// The message that names team colour `number` (0 blue, 1 red, 2 green, 3 gold), as the original's
/// status report picks it
pub fn colour_kind(number: u32) -> u8 {
    [K_BLUE, K_RED, K_GREEN, K_GOLD][(number % 4) as usize]
}

/// A thing a teammate says
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Line {
    /// "Roger"
    Roger,
    /// "Acknowledged"
    Ack,
    /// "Standing by"
    Standby,
    /// "Can't do that"
    Cant,
    /// Hold position
    Hold,
    /// Fall in, regroup on the leader
    Regroup,
    /// Go, move out
    Go,
    /// Follow me: the team keeps to the leader
    Follow,
    /// The team's status report
    Status,
    /// The snipers are told to hold their fire
    SnipersHold,
    /// The snipers are told to fire at will
    SnipersFire,
    /// A go-code: 0 alpha to 3 delta
    GoCode(u8),
    /// A teammate is down
    ManDown,
    /// Flashbang through the door
    Flash,
    Frag,
    Breach,
    Snipe,
    Cover,
    Defend,
    /// The hold released: the leader says they are moving
    Proceed,
    /// A radio message by its number in `KINDS`
    Kind(u8),
}

/// The names (without `tm_`/`tf_` and `.wav`) a line can be spoken as, one picked by the roll
fn names(line: Line) -> &'static [&'static str] {
    match line {
        Line::Roger => &["roger"],
        Line::Ack => &["ack"],
        Line::Standby => &["stnby"],
        Line::Cant => &["cant1", "cant2"],
        Line::Hold => &["hldup", "stnby"],
        Line::Regroup => &["follw", "form", "come1", "come2", "come3"],
        Line::Go => &["gogo", "move", "mvng"],
        Line::Follow => &["follw"],
        Line::Status => &["stat"],
        Line::SnipersHold => &["snhld"],
        Line::SnipersFire => &["snfr"],
        Line::GoCode(0) => &["go_a"],
        Line::GoCode(1) => &["go_b"],
        Line::GoCode(2) => &["go_c"],
        Line::GoCode(_) => &["go_d"],
        Line::ManDown => &["mndn1", "mndn2", "down"],
        Line::Flash => &["flash"],
        Line::Frag => &["frag"],
        Line::Breach => &["brech"],
        Line::Snipe => &["snipe"],
        Line::Cover => &["cover"],
        Line::Defend => &["def"],
        Line::Proceed => &["mvng"],
        Line::Kind(k) => std::slice::from_ref(&KINDS[(k as usize).min(KINDS.len() - 1)]),
    }
}

/// The file (no folder) a speaker of `sex` says `line` in, `roll` (any number) picking among a
/// line's variants. `has` says whether a file exists: a woman's line the data lacks is said in
/// the man's voice, and a variant that is missing gives way to one that is there. `None` when
/// no voice has the line.
pub fn team_line(line: Line, sex: Sex, roll: u32, has: &dyn Fn(&str) -> bool) -> Option<String> {
    let names = names(line);
    let prefixes: [&str; 2] = if sex == Sex::Female { ["tf_", "tm_"] } else { ["tm_", "tf_"] };
    for prefix in prefixes {
        for i in 0..names.len() {
            let name = format!("{prefix}{}.wav", names[(roll as usize + i) % names.len()]);
            if has(&name) {
                return Some(name);
            }
        }
    }
    None
}

/// The path a team line is played by: `<language>/<file>`, from `data/sound`
pub fn team_path(language: &str, file: &str) -> String {
    format!("{language}/{file}")
}

/// A thing a terrorist shouts
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bark {
    /// He has seen or heard someone
    Alert,
    /// Shot at, or a shot near him
    Startled,
    Wounded,
    Death,
    /// A grenade
    Grenade,
    Panic,
    Surrender,
    /// Searching or looking into a noise
    Search,
    Investigate,
}

fn bark_names(bark: Bark) -> &'static [&'static str] {
    match bark {
        Bark::Alert => &["alrt1", "alrt2"],
        Bark::Startled => &["strt1", "strt2", "strt3"],
        Bark::Wounded => &["wnd1", "wnd2", "wnd3"],
        Bark::Death => &["ded1", "ded2"],
        Bark::Grenade => &["gren1", "gren2"],
        Bark::Panic => &["pan1", "pan2", "pan3", "pan4", "pan5"],
        Bark::Surrender => &["sur1", "sur2", "sur3"],
        Bark::Search => &["srch1", "srch2", "srch3", "srch4"],
        Bark::Investigate => &["inv1", "inv2", "inv3", "inv4", "inv5"],
    }
}

/// The sound for a terrorist's bark, `roll` picking among its variants: a name under
/// `data/sound`, as `Sound::play` takes it
pub fn bark(bark: Bark, roll: u32) -> String {
    let names = bark_names(bark);
    format!("t2/t2_{}.wav", names[roll as usize % names.len()])
}

/// A message the radio has to say: its number, its file, and the message that follows it
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub kind: u8,
    pub file: String,
    pub then: Option<Box<Message>>,
}

/// The original's radio message manager: messages are said one at a
/// time, in the order they came; a message of a kind that is already waiting or playing is
/// dropped; a message with a follower says it when its own is done (the colour of a team, then
/// what it is doing)
#[derive(Default)]
pub struct Radio {
    queue: std::collections::VecDeque<Message>,
    playing: Option<(Message, f32)>,
    /// The time of the last `update`: a clock that goes back (a new mission, a restart) empties
    /// the radio, so no voice waits for a time that will not come
    last: f32,
}

/// The kind of a message that is not in the table (a line of ours): it is never dropped as a repeat
pub const NO_KIND: u8 = u8::MAX;

impl Radio {
    /// Whether anything is waiting or playing
    pub fn busy(&self) -> bool {
        self.playing.is_some() || !self.queue.is_empty()
    }

    /// Whether `kind` is waiting or playing now
    pub fn has(&self, kind: u8) -> bool {
        fn chain(m: &Message, kind: u8) -> bool {
            m.kind == kind || m.then.as_ref().is_some_and(|t| chain(t, kind))
        }
        self.playing.as_ref().is_some_and(|(m, _)| chain(m, kind)) || self.queue.iter().any(|m| chain(m, kind))
    }

    /// Put `message` in line; false when its kind is already there and it was dropped
    pub fn say(&mut self, message: Message) -> bool {
        if message.kind != NO_KIND && self.has(message.kind) {
            return false;
        }
        self.queue.push_back(message);
        true
    }

    /// Move to time `now`: the files to start playing at this moment, in order. `length` is how
    /// long a file plays, in seconds.
    pub fn update(&mut self, now: f32, length: &mut dyn FnMut(&str) -> f32) -> Vec<String> {
        let mut start = Vec::new();
        if now < self.last {
            self.queue.clear();
            self.playing = None;
        }
        self.last = now;
        loop {
            if let Some((message, until)) = self.playing.take() {
                if now < until {
                    self.playing = Some((message, until));
                    break;
                }
                if let Some(next) = message.then {
                    start.push(next.file.clone());
                    let until = now + length(&next.file);
                    self.playing = Some((*next, until));
                    continue;
                }
            }
            let Some(message) = self.queue.pop_front() else { break };
            start.push(message.file.clone());
            let until = now + length(&message.file);
            self.playing = Some((message, until));
        }
        start
    }
}

/// The files in a language's folder, lowercase, to ask `team_line` with
pub fn files_in(dir: &std::path::Path) -> std::collections::HashSet<String> {
    std::fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_ascii_lowercase()).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(_: &str) -> bool {
        true
    }

    #[test]
    fn a_mans_and_a_womans_voice_say_the_same_line() {
        assert_eq!(team_line(Line::Roger, Sex::Male, 0, &all).as_deref(), Some("tm_roger.wav"));
        assert_eq!(team_line(Line::Roger, Sex::Female, 0, &all).as_deref(), Some("tf_roger.wav"));
        assert_eq!(team_line(Line::GoCode(2), Sex::Male, 7, &all).as_deref(), Some("tm_go_c.wav"));
    }

    #[test]
    fn the_roll_picks_among_a_lines_variants_and_wraps() {
        let a = team_line(Line::Hold, Sex::Male, 0, &all).unwrap();
        let b = team_line(Line::Hold, Sex::Male, 1, &all).unwrap();
        assert_ne!(a, b);
        assert_eq!(team_line(Line::Hold, Sex::Male, 4, &all).unwrap(), a);
        assert_eq!(team_line(Line::ManDown, Sex::Male, 0, &all).as_deref(), Some("tm_mndn1.wav"));
    }

    #[test]
    fn a_missing_file_gives_way_to_a_variant_then_to_the_other_voice() {
        let only = |n: &str| n == "tm_stnby.wav";
        assert_eq!(team_line(Line::Hold, Sex::Male, 0, &only).as_deref(), Some("tm_stnby.wav"));
        assert_eq!(team_line(Line::Hold, Sex::Female, 0, &only).as_deref(), Some("tm_stnby.wav"), "a woman without the line says it in the man's voice");
        assert_eq!(team_line(Line::Frag, Sex::Male, 0, &only), None);
    }

    #[test]
    fn every_line_has_a_name_and_terrorist_barks_a_path() {
        for line in [Line::Roger, Line::Ack, Line::Standby, Line::Cant, Line::Hold, Line::Regroup, Line::Go, Line::Follow, Line::Status, Line::SnipersHold, Line::SnipersFire, Line::GoCode(0), Line::GoCode(9), Line::ManDown, Line::Flash, Line::Frag, Line::Breach, Line::Snipe, Line::Cover, Line::Defend, Line::Proceed, Line::Kind(115)] {
            assert!(team_line(line, Sex::Male, 3, &all).is_some(), "{line:?}");
        }
        assert_eq!(bark(Bark::Death, 0), "t2/t2_ded1.wav");
        assert_eq!(bark(Bark::Death, 3), "t2/t2_ded2.wav");
        assert_eq!(team_path("english", "tm_hold.wav"), "english/tm_hold.wav");
    }

    #[test]
    fn the_kind_table_is_the_exes_order() {
        assert_eq!(KINDS.len(), 116);
        // The anchors that were read in the code: stat 0, hold-up 5, watch 9, the colours 70 to 73,
        // tango down 52 to 54, hostage down 46, moving 61, cant 114 and 115
        assert_eq!([KINDS[0], KINDS[5], KINDS[9], KINDS[46], KINDS[52], KINDS[61], KINDS[114], KINDS[115]], ["stat", "hldup", "watch", "hstdn", "tngd1", "mvng", "cant1", "cant2"]);
        assert_eq!([KINDS[70], KINDS[71], KINDS[72], KINDS[73]], ["blue", "gold", "grn", "red"]);
        assert_eq!([colour_kind(0), colour_kind(1), colour_kind(2), colour_kind(3), colour_kind(4)], [K_BLUE, K_RED, K_GREEN, K_GOLD, K_BLUE]);
        for (i, k) in KINDS.iter().enumerate() {
            assert_eq!(kind_of(k), Some(i as u8), "{k}");
        }
        for (k, name) in [(K_ROGER, "roger"), (K_ACK, "ack"), (K_CHECK, "chk"), (K_ASSAULTING, "alsng"), (K_COVERING, "cvrng"), (K_DEFENDING, "dfnd"), (K_SNIPING, "snpng"), (K_RECON, "rec"), (K_INFILTRATING, "inf"), (K_WAITING, "waito"), (K_IN_POSITION, "inpos")] {
            assert_eq!(KINDS[k as usize], name);
        }
    }

    #[test]
    fn a_kind_is_said_in_the_speakers_sex() {
        assert_eq!(team_line(Line::Kind(K_WATCH), Sex::Male, 0, &all).as_deref(), Some("tm_watch.wav"));
        assert_eq!(team_line(Line::Kind(K_WATCH), Sex::Female, 5, &all).as_deref(), Some("tf_watch.wav"));
        let only_tm = |n: &str| n == "tm_blue.wav";
        assert_eq!(team_line(Line::Kind(K_BLUE), Sex::Female, 0, &only_tm).as_deref(), Some("tm_blue.wav"));
        assert_eq!(team_line(Line::Status, Sex::Male, 3, &all).as_deref(), Some("tm_stat.wav"), "the status call is always stat");
        assert_eq!(team_line(Line::Proceed, Sex::Male, 0, &all).as_deref(), Some("tm_mvng.wav"));
    }

    fn msg(kind: u8, then: Option<Message>) -> Message {
        Message { kind, file: format!("k{kind}"), then: then.map(Box::new) }
    }

    #[test]
    fn the_radio_says_one_at_a_time_a_follower_after_its_own_and_drops_a_repeat() {
        let mut radio = Radio::default();
        let mut one_second = |_: &str| 1.0;
        assert!(radio.say(msg(0, None)));
        assert!(radio.say(msg(70, Some(msg(14, None)))));
        assert!(!radio.say(msg(70, None)), "a kind already waiting is not said twice");
        assert!(radio.say(msg(73, Some(msg(13, None)))));
        assert_eq!(radio.update(0.0, &mut one_second), ["k0"]);
        assert!(!radio.say(msg(0, None)), "nor one playing");
        assert_eq!(radio.update(0.5, &mut one_second), Vec::<String>::new());
        assert_eq!(radio.update(1.0, &mut one_second), ["k70"]);
        assert_eq!(radio.update(2.0, &mut one_second), ["k14"], "the follower plays when its leader is done");
        assert_eq!(radio.update(3.0, &mut one_second), ["k73"]);
        assert_eq!(radio.update(4.0, &mut one_second), ["k13"]);
        assert!(radio.busy());
        assert_eq!(radio.update(5.0, &mut one_second), Vec::<String>::new());
        assert!(!radio.busy());
        assert!(radio.say(msg(0, None)), "a kind that has been said can be said again");
    }

    #[test]
    fn the_radio_drops_a_kind_that_waits_as_a_follower_and_keeps_lines_of_our_own() {
        let mut radio = Radio::default();
        assert!(radio.say(msg(70, Some(msg(14, None)))));
        assert!(!radio.say(msg(14, None)), "a follower waiting counts");
        assert!(radio.say(msg(NO_KIND, None)));
        assert!(radio.say(msg(NO_KIND, None)), "lines not in the table are not repeats of each other");
    }

    #[test]
    fn a_clock_that_goes_back_empties_the_radio() {
        let mut radio = Radio::default();
        let mut long = |_: &str| 100.0;
        radio.say(msg(0, None));
        assert_eq!(radio.update(500.0, &mut long), ["k0"]);
        radio.say(msg(70, None));
        assert!(radio.busy());
        // A new mission: the clock starts again, and what waited for the old one is gone
        assert_eq!(radio.update(0.0, &mut long), Vec::<String>::new());
        assert!(!radio.busy());
        radio.say(msg(5, None));
        assert_eq!(radio.update(0.0, &mut long), ["k5"]);
    }

    #[test]
    fn the_real_voice_files_exist() {
        let dir = std::path::Path::new("data/sound/english");
        if !dir.exists() {
            eprintln!("SKIPPED: no data/sound/english, so the voice files are not checked");
            return;
        }
        let have = files_in(dir);
        let has = |n: &str| have.contains(n);
        for line in [Line::Roger, Line::Ack, Line::Standby, Line::Hold, Line::Regroup, Line::Go, Line::Follow, Line::Status, Line::SnipersHold, Line::SnipersFire, Line::GoCode(0), Line::GoCode(3), Line::ManDown, Line::Flash, Line::Frag, Line::Breach, Line::Snipe, Line::Cover, Line::Defend, Line::Cant, Line::Proceed, Line::Kind(K_WATCH), Line::Kind(K_TANGO_DOWN), Line::Kind(K_TANGO_DOWN + 1), Line::Kind(K_TANGO_DOWN + 2), Line::Kind(K_HOSTAGE_DOWN), Line::Kind(K_CHECK), Line::Kind(K_BLUE), Line::Kind(K_RED), Line::Kind(K_GREEN), Line::Kind(K_GOLD), Line::Kind(K_ASSAULTING), Line::Kind(K_INFILTRATING), Line::Kind(K_RECON), Line::Kind(K_ESCORTING), Line::Kind(K_COVERING), Line::Kind(K_DEFENDING), Line::Kind(K_SNIPING), Line::Kind(K_WAITING), Line::Kind(K_IN_POSITION)] {
            for sex in [Sex::Male, Sex::Female] {
                for roll in 0..6 {
                    let f = team_line(line, sex, roll, &has).unwrap_or_else(|| panic!("no voice for {line:?}"));
                    if sex == Sex::Female && !f.starts_with("tf_") {
                        eprintln!("note: {line:?} has no woman's file, {f} stands in");
                    }
                }
            }
        }
        let t2 = std::path::Path::new("data/sound");
        for b in [Bark::Alert, Bark::Startled, Bark::Wounded, Bark::Death, Bark::Grenade, Bark::Panic, Bark::Surrender, Bark::Search, Bark::Investigate] {
            for roll in 0..5 {
                let p = bark(b, roll);
                let (folder, file) = p.split_once('/').unwrap();
                assert!(files_in(&t2.join(folder)).contains(file), "{p}");
            }
        }
    }
}
