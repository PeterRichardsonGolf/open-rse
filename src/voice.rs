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

/// How a teammate stands when a hit lands on him
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitState {
    Whole,
    Wounded,
    Incapacitated,
    Dead,
}

/// The radio line a hit teammate says, by how he stood and a roll: whole, one time in five, clos1
/// or clos2; wounded or dead, one of wnd1-5; incapacitated, one of inc1-3
pub fn team_hit_kind(state: HitState, roll: u32) -> Option<u8> {
    let pick = roll / 100;
    match state {
        HitState::Whole => (roll % 100 < 20).then(|| K_CLOSE + (pick % 2) as u8),
        HitState::Wounded | HitState::Dead => Some(K_WOUNDED + (pick % 5) as u8),
        HitState::Incapacitated => Some(K_INCAPACITATED + (pick % 3) as u8),
    }
}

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
/// What a teammate says when hit: clos1/2 whole, wnd1-5 wounded, inc1-3 incapacitated
pub const K_CLOSE: u8 = 104;
pub const K_WOUNDED: u8 = 106;
pub const K_INCAPACITATED: u8 = 111;
pub const K_ESCORTING: u8 = 10;
/// An Escort team's status answer while it holds a hostage (esc1), or the mission's primary-objective one (esc2)
pub const K_ESCORT_HOSTAGE: u8 = 11;
pub const K_ESCORT_PRIMARY: u8 = 12;
/// A rescuer's lines to a hostage: stay1, stay2 when it is left, come1 to come3 when it joins
pub const K_STAY: u8 = 95;
pub const K_COME: u8 = 97;
pub const K_WAITING: u8 = 13;
pub const K_IN_POSITION: u8 = 14;
pub const K_HOSTAGE_DOWN: u8 = 46;
pub const K_TANGO_DOWN: u8 = 52;
pub const K_CHECK: u8 = 55;
/// The room-clear call (`clr`): what a team says when the room it cleared, or the area it searched, is clear
pub const K_CLEAR: u8 = 30;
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

/// The radio message for starting (`finish == false`) or completing (`finish == true`) a mission
/// objective action (ManipulateObject)
pub fn mission_action_kind(action: &str, finish: bool) -> Option<u8> {
    let name = match (action.to_ascii_lowercase().as_str(), finish) {
        ("deactivate security", false) => "sec1",
        ("deactivate security", true) => "sec2",
        ("download files", false) => "cmpac",
        ("download files", true) => "cmpdn",
        ("place camera", false) => "cam1",
        ("place camera", true) => "cam2",
        ("place explosives", false) => "exp1",
        ("place explosives", true) => "exp2",
        ("plant bug", false) => "bugpl",
        ("plant bug", true) => "bugac",
        ("disarm bomb", false) => "bmdis",
        ("disarm bomb", true) => "bmneu",
        ("disarm gun", false) => "gndis",
        ("disarm gun", true) => "gnneu",
        _ => return None,
    };
    kind_of(name)
}

/// The message a Snipe shooter opens a report with, naming the team's colour (`snblu`, `snred`,
/// `sngrn`, `sngld` for teams 0 to 3)
pub fn sniper_colour_kind(number: u32) -> u8 {
    let name = ["snblu", "snred", "sngrn", "sngld"][(number % 4) as usize];
    kind_of(name).unwrap_or(K_SNIPING)
}

/// The message a Snipe shooter follows its colour with: `trac1` or `trac2` with a target,
/// `lost1` or `lost2` without, `coin` choosing the one
pub fn sniper_target_kind(has_target: bool, coin: bool) -> u8 {
    let name = match (has_target, coin) {
        (true, false) => "trac1",
        (true, true) => "trac2",
        (false, false) => "lost1",
        (false, true) => "lost2",
    };
    kind_of(name).unwrap_or(K_SNIPING)
}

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

/// The lines with no number of their own, in the order the network numbers them
const PLAIN: [Line; 19] = [
    Line::Roger, Line::Ack, Line::Standby, Line::Cant, Line::Hold, Line::Regroup, Line::Go, Line::Follow, Line::Status, Line::SnipersHold, Line::SnipersFire,
    Line::ManDown, Line::Flash, Line::Frag, Line::Breach, Line::Snipe, Line::Cover, Line::Defend, Line::Proceed,
];

impl Line {
    /// The line as two bytes of the network
    pub fn code(self) -> [u8; 2] {
        match self {
            Line::GoCode(n) => [PLAIN.len() as u8, n],
            Line::Kind(k) => [PLAIN.len() as u8 + 1, k],
            line => [PLAIN.iter().position(|l| *l == line).unwrap_or(0) as u8, 0],
        }
    }

    pub fn from_code([which, n]: [u8; 2]) -> Option<Line> {
        match (which as usize).checked_sub(PLAIN.len()) {
            None => PLAIN.get(which as usize).copied(),
            Some(0) => (n < 4).then_some(Line::GoCode(n)),
            Some(1) => ((n as usize) < KINDS.len()).then_some(Line::Kind(n)),
            Some(_) => None,
        }
    }

    /// Whether the player's own operative says it when he gives the order (go codes, the status
    /// call, hold, the sniper calls and the order lines), as the original's do: the teammate who
    /// carries the order out does not
    pub fn players_own(self) -> bool {
        matches!(self, Line::GoCode(_) | Line::Status | Line::Hold | Line::Standby | Line::SnipersHold | Line::SnipersFire
            | Line::Flash | Line::Frag | Line::Breach | Line::Snipe | Line::Cover | Line::Defend)
    }
}

/// The names (without `tm_`/`tf_` and `.wav`) a line can be spoken as, one picked by the roll
fn names(line: Line) -> &'static [&'static str] {
    match line {
        Line::Roger => &["roger"],
        Line::Ack => &["ack"],
        Line::Standby => &["stnby"],
        Line::Cant => &["cant1", "cant2"],
        Line::Hold => &["hldup", "stnby"],
        // The "come" lines are a rescuer's words to a hostage he picks up, never a team order
        Line::Regroup => &["follw", "form"],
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

/// Who says "man down" when `victim` falls (ours: the original has no such call)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManDownCall {
    /// The player's own team: a teammate's call, with no colour in front
    Own,
    /// Another team: its leader (or the next one up) says the team's colour, then the call
    Other { colour: u8, speaker: usize },
}

/// The call for a fall. `own` is the slots of the player's team; `others` the other teams by
/// number, each in file (the leader first); `alive` says whether a slot is on its feet. Another
/// team's call is said by its first member still up (never the one who fell), and by no one when
/// the whole team is down.
pub fn man_down_call(own: &[usize], others: &[(u32, Vec<usize>)], victim: usize, alive: &dyn Fn(usize) -> bool) -> Option<ManDownCall> {
    if own.contains(&victim) {
        return Some(ManDownCall::Own);
    }
    let (number, members) = others.iter().find(|(_, members)| members.contains(&victim))?;
    let speaker = members.iter().copied().find(|&s| s != victim && alive(s))?;
    Some(ManDownCall::Other { colour: colour_kind(*number), speaker })
}

/// The path a team line is played by: `<language>/<file>`, from `data/sound`
pub fn team_path(language: &str, file: &str) -> String {
    format!("{language}/{file}")
}

/// Whether a sound the sim asks for by name is a character's voice: the wound and death cries
/// are asked for under a voice folder (`English/re_inc1.wav`, `t2/t2_ded1.wav`); every other
/// sound the sim asks for is a bare file name
pub fn is_spoken(name: &str) -> bool {
    name.contains(['/', '\\'])
}

/// A thing a terrorist shouts
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bark {
    /// His team is put on alert ("Intruders", "Sound the alarm")
    Alert,
    /// Shot at, or a shot near him
    Startled,
    Wounded,
    /// Hurt so badly he goes down
    Incapacitated,
    /// He has just shot an operative down
    Death,
    /// A grenade
    Grenade,
    Panic,
    Surrender,
    /// Searching or looking into a noise
    Search,
    /// Something makes him suspicious ("What was that?")
    Investigate,
}

impl Bark {
    /// Every bark, for the checks that each has its files
    pub const ALL: [Bark; 10] = [Bark::Alert, Bark::Startled, Bark::Wounded, Bark::Incapacitated, Bark::Death, Bark::Grenade, Bark::Panic, Bark::Surrender, Bark::Search, Bark::Investigate];

    /// The names of its lines, in the order the original numbers them
    pub fn names(self) -> &'static [&'static str] {
        match self {
            Bark::Alert => &["alrt1", "alrt2"],
            Bark::Startled => &["strt1", "strt2", "strt3"],
            Bark::Wounded => &["wnd1", "wnd2", "wnd3"],
            Bark::Incapacitated => &["inc1", "inc2", "inc3"],
            Bark::Death => &["ded1", "ded2"],
            Bark::Grenade => &["gren1", "gren2"],
            Bark::Panic => &["pan1", "pan2", "pan3", "pan4", "pan5"],
            Bark::Surrender => &["sur1", "sur2", "sur3"],
            Bark::Search => &["srch1", "srch2", "srch3", "srch4"],
            Bark::Investigate => &["inv1", "inv2", "inv3", "inv4", "inv5"],
        }
    }
}

/// Which voice a terrorist shouts in. An actor file that says `alternatevoice` and then 1 takes
/// the second voice (`data/sound/t2/t2_*`); any other terrorist the mission's voice, the Russian
/// one (`rr_*`) when its mission file says its terrorists speak Russian, else the usual one
/// (`re_*`), both in the language's folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TerroristVoice {
    #[default]
    Usual,
    Russian,
    Second,
}

impl TerroristVoice {
    /// The voice of a terrorist whose actor file says `alternate` (`alternatevoice` 1), in a
    /// mission whose terrorists speak Russian or not
    pub fn of(alternate: bool, russian: bool) -> TerroristVoice {
        match (alternate, russian) {
            (true, _) => TerroristVoice::Second,
            (false, true) => TerroristVoice::Russian,
            (false, false) => TerroristVoice::Usual,
        }
    }

    /// The file of the line `name` (`ded1`) in this voice: a name under `data/sound`, as
    /// `Sound::play` takes it
    pub fn file(self, name: &str) -> String {
        match self {
            TerroristVoice::Usual => format!("English/re_{name}.wav"),
            TerroristVoice::Russian => format!("English/rr_{name}.wav"),
            TerroristVoice::Second => format!("t2/t2_{name}.wav"),
        }
    }
}

impl TerroristVoice {
    /// The file of a hostage's line, as a terrorist of this voice says it (`PlaySound` of a hostage cue): the
    /// template (`hxh_esc1`, `hx_pan2`) takes the voice's letter in its second place, or `t2` over its first two for
    /// the second voice
    pub fn hostage_file(self, template: &str) -> String {
        let rest = &template[2..];
        match self {
            TerroristVoice::Usual => format!("English/he{rest}.wav"),
            TerroristVoice::Russian => format!("English/hr{rest}.wav"),
            TerroristVoice::Second => format!("t2/t2{rest}.wav"),
        }
    }
}

/// The sound for a terrorist's bark in `voice`, the `variant`th of its lines (wrapping round)
pub fn bark(voice: TerroristVoice, bark: Bark, variant: usize) -> String {
    let names = bark.names();
    voice.file(names[variant % names.len()])
}

/// Which of five lines a draw `u` (0 to 1) picks, a fifth each, as the original's investigate
/// and panic barks split it (below 0.2, 0.4, 0.6, 0.8, and the rest)
pub fn fifth(u: f32) -> usize {
    [0.2, 0.4, 0.6, 0.8].iter().take_while(|&&edge| u >= edge).count()
}

/// A message the radio has to say: its number, its file, the message that follows it, and the
/// rate it plays at (its speaker's radio pitch, see `radio_rate`)
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub kind: u8,
    pub file: String,
    pub then: Option<Box<Message>>,
    pub rate: f32,
}

/// A message on the radio: the line it says now, and the game time that line ends (none until it
/// has started)
#[derive(Debug)]
struct Node {
    message: Message,
    until: Option<f32>,
}

/// The radio message manager. A message plays at once, beside any others playing: it is dropped
/// only when a message on the radio is saying a line of the same kind now. A message with a
/// follow-up says it when its own line ends (the colour of a team, then what it is doing), at the
/// same rate, and leaves the radio when its last line ends. A line at a rate below 1 ends later. The messages that wait for an idle
/// radio (the status answers) start one at a time, each when nothing is on the radio.
#[derive(Default)]
pub struct Radio {
    nodes: Vec<Node>,
    idle_wait: std::collections::VecDeque<Message>,
    /// The time of the last `update`: a clock that goes back (a new mission, a restart) empties
    /// the radio, so no voice waits for a time that will not come
    last: f32,
}

/// The kind of a message that is not in the table (a line of ours): it is never dropped as a repeat
pub const NO_KIND: u8 = u8::MAX;

impl Radio {
    /// Whether any message is on the radio
    pub fn busy(&self) -> bool {
        !self.nodes.is_empty()
    }

    /// Whether a message on the radio is saying a line of `kind` now (a follow-up still to come
    /// does not count)
    pub fn has(&self, kind: u8) -> bool {
        self.nodes.iter().any(|n| n.message.kind == kind)
    }

    /// Put `message` on the radio, to start with the next `update`; false when its kind is
    /// being said and it was dropped
    pub fn say(&mut self, message: Message) -> bool {
        if message.kind != NO_KIND && self.has(message.kind) {
            return false;
        }
        self.nodes.push(Node { message, until: None });
        true
    }

    /// Keep `message` until the radio is idle, then say it
    pub fn say_when_idle(&mut self, message: Message) {
        self.idle_wait.push_back(message);
    }

    /// Move to time `now`: the files to start playing at this moment, in order, each with its
    /// rate. `length` is how long a file plays at its own rate, in seconds; a line holds the radio
    /// for that over its rate.
    pub fn update(&mut self, now: f32, length: &mut dyn FnMut(&str) -> f32) -> Vec<(String, f32)> {
        let mut start = Vec::new();
        if now < self.last {
            self.nodes.clear();
            self.idle_wait.clear();
        }
        self.last = now;
        loop {
            self.nodes.retain_mut(|node| loop {
                match node.until {
                    None => {
                        start.push((node.message.file.clone(), node.message.rate));
                        // At its speaker's rate a line plays for its file's length over the rate
                        node.until = Some(now + length(&node.message.file) / node.message.rate);
                    }
                    Some(until) if now < until => return true,
                    Some(_) => {
                        let Some(next) = node.message.then.take() else { return false };
                        let rate = node.message.rate;
                        node.message = *next;
                        node.message.rate = rate;
                        node.until = None;
                    }
                }
            });
            if !self.nodes.is_empty() {
                break;
            }
            let Some(message) = self.idle_wait.pop_front() else { break };
            self.say(message);
        }
        start
    }
}

/// The rate a speaker's radio lines play at, from his actor file's radio voice pitch (1000 is
/// normal): the pitch in thousandths, which changes both the pitch and the speed. With no pitch
/// given, or one of 0, below or not a number, they play as recorded (a frequency of 0 is the
/// file's own rate to the sound device).
pub fn radio_rate(pitch: Option<f32>) -> f32 {
    pitch.filter(|p| p.is_finite() && *p > 0.0).map_or(1.0, |p| p * 0.001)
}

/// The files in a language's folder, lowercase, to ask `team_line` with
pub fn files_in(dir: &std::path::Path) -> std::collections::HashSet<String> {
    crate::gamedata::files(dir).iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().to_ascii_lowercase())).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_line_comes_back_from_its_two_bytes() {
        let all = PLAIN.into_iter().chain((0..4).map(Line::GoCode)).chain((0..KINDS.len() as u8).map(Line::Kind));
        for line in all {
            assert_eq!(Line::from_code(line.code()), Some(line));
        }
        for wrong in [[19, 4], [20, KINDS.len() as u8], [21, 0]] {
            assert_eq!(Line::from_code(wrong), None);
        }
    }

    #[test]
    fn the_rescuers_lines_are_the_come_and_stay_messages() {
        assert_eq!([K_STAY, K_STAY + 1, K_COME, K_COME + 1, K_COME + 2].map(|k| KINDS[k as usize]), ["stay1", "stay2", "come1", "come2", "come3"]);
    }

    #[test]
    fn the_fall_in_order_never_speaks_a_line_said_to_a_hostage() {
        for roll in 0..50 {
            let name = names(Line::Regroup)[roll % names(Line::Regroup).len()];
            assert!(!name.starts_with("come"), "fall in said {name}, a rescuer's line to a hostage");
        }
    }

    use super::*;

    fn all(_: &str) -> bool {
        true
    }

    #[test]
    fn a_man_down_call_is_said_by_the_team_that_lost_him() {
        let others = vec![(1, vec![4, 5, 6]), (2, vec![7, 8])];
        let up = |_: usize| true;
        assert_eq!(man_down_call(&[0, 1, 2], &others, 1, &up), Some(ManDownCall::Own), "the player's own team: no colour");
        assert_eq!(man_down_call(&[0, 1, 2], &others, 5, &up), Some(ManDownCall::Other { colour: K_RED, speaker: 4 }), "another team: its leader, its colour");
        assert_eq!(man_down_call(&[0, 1, 2], &others, 8, &up), Some(ManDownCall::Other { colour: K_GREEN, speaker: 7 }));
        assert_eq!(man_down_call(&[0, 1, 2], &others, 9, &up), None, "no team has him");
    }

    #[test]
    fn when_the_leader_falls_the_next_one_up_says_it() {
        let others = vec![(3, vec![4, 5, 6])];
        let down = |s: usize| s != 4;
        assert_eq!(man_down_call(&[0], &others, 4, &down), Some(ManDownCall::Other { colour: K_GOLD, speaker: 5 }));
        let last_up = |s: usize| s == 6;
        assert_eq!(man_down_call(&[0], &others, 4, &last_up), Some(ManDownCall::Other { colour: K_GOLD, speaker: 6 }), "a fallen member is skipped");
        let none = |_: usize| false;
        assert_eq!(man_down_call(&[0], &others, 6, &none), None, "the whole team is down: no one calls");
        let all_up = |_: usize| true;
        assert_eq!(man_down_call(&[0], &[(3, vec![4])], 4, &all_up), None, "never the man who fell");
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
        assert_eq!(bark(TerroristVoice::Second, Bark::Death, 0), "t2/t2_ded1.wav");
        assert_eq!(bark(TerroristVoice::Second, Bark::Death, 3), "t2/t2_ded2.wav");
        assert_eq!(team_path("english", "tm_hold.wav"), "english/tm_hold.wav");
    }

    #[test]
    fn the_kind_table_is_the_originals_order() {
        assert_eq!(KINDS.len(), 116);
        // The kinds whose places are known: stat 0, hold-up 5, watch 9, the colours 70 to 73,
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
        Message { kind, file: format!("k{kind}"), then: then.map(Box::new), rate: 1.0 }
    }

    /// The files an update starts, without their rates
    fn files(started: Vec<(String, f32)>) -> Vec<String> {
        started.into_iter().map(|(f, _)| f).collect()
    }

    #[test]
    fn two_lines_of_different_kinds_posted_together_both_play_at_once() {
        let mut radio = Radio::default();
        let mut one_second = |_: &str| 1.0;
        assert!(radio.say(msg(52, None)));
        assert!(radio.say(msg(104, None)));
        assert_eq!(files(radio.update(0.0, &mut one_second)), ["k52", "k104"]);
        assert!(radio.say(msg(42, None)), "a third kind posted while two play");
        assert_eq!(files(radio.update(0.5, &mut one_second)), ["k42"], "it plays at once too");
        assert_eq!(files(radio.update(1.0, &mut one_second)), Vec::<String>::new());
        assert!(radio.busy(), "the third is still on");
        assert_eq!(files(radio.update(1.5, &mut one_second)), Vec::<String>::new());
        assert!(!radio.busy());
    }

    #[test]
    fn a_second_line_of_the_same_kind_while_the_first_is_listed_is_dropped() {
        let mut radio = Radio::default();
        let mut one_second = |_: &str| 1.0;
        assert!(radio.say(msg(105, None)));
        assert!(!radio.say(msg(105, None)), "listed, not yet started");
        assert_eq!(files(radio.update(0.0, &mut one_second)), ["k105"]);
        assert!(!radio.say(msg(105, None)), "listed and playing");
        assert_eq!(files(radio.update(1.0, &mut one_second)), Vec::<String>::new());
        assert!(radio.say(msg(105, None)), "once its line is done it can be said again");
        // A waiting follow-up is not checked: only the kind a node is saying now
        assert!(radio.say(msg(70, Some(msg(14, None)))));
        assert!(radio.say(msg(14, None)), "14 only waits as a follow-up");
        assert!(radio.say(msg(NO_KIND, None)));
        assert!(radio.say(msg(NO_KIND, None)), "lines not in the table are not repeats of each other");
    }

    #[test]
    fn a_follow_up_plays_when_its_nodes_line_ends() {
        let mut radio = Radio::default();
        let mut len = |f: &str| if f == "k70" { 1.0 } else { 3.0 };
        assert!(radio.say(msg(70, Some(msg(14, None)))));
        assert!(radio.say(msg(52, None)));
        assert_eq!(files(radio.update(0.0, &mut len)), ["k70", "k52"]);
        assert_eq!(files(radio.update(0.5, &mut len)), Vec::<String>::new());
        assert_eq!(files(radio.update(1.0, &mut len)), ["k14"], "the follow-up, while the other line still plays");
        // The node now says 14: a 14 posted is dropped, a 70 is not
        assert!(!radio.say(msg(14, None)));
        assert!(radio.say(msg(70, None)));
    }

    #[test]
    fn a_follow_up_plays_at_its_nodes_rate() {
        let mut radio = Radio::default();
        let mut one_second = |_: &str| 1.0;
        let mut first = msg(70, Some(msg(14, None)));
        first.rate = 0.9;
        radio.say(first);
        assert_eq!(radio.update(0.0, &mut one_second), [("k70".to_string(), 0.9)]);
        // At 0.9 the first line of a second holds the radio for 1 / 0.9 s
        assert_eq!(radio.update(1.0, &mut one_second), Vec::<(String, f32)>::new());
        assert_eq!(radio.update(1.12, &mut one_second), [("k14".to_string(), 0.9)]);
    }

    #[test]
    fn a_low_voiced_speakers_line_holds_the_radio_longer_than_a_high_voiced_ones() {
        let mut radio = Radio::default();
        let mut one_second = |_: &str| 1.0;
        let (mut low, mut high) = (msg(70, Some(msg(14, None))), msg(71, Some(msg(13, None))));
        low.rate = radio_rate(Some(900.0));
        high.rate = radio_rate(Some(1060.0));
        radio.say(low);
        radio.say(high);
        assert_eq!(files(radio.update(0.0, &mut one_second)), ["k70", "k71"]);
        // The 1060 line ends at 1 / 1.06 s, the 900 line at 1 / 0.9 s
        assert_eq!(files(radio.update(0.95, &mut one_second)), ["k13"], "the high voice's follow-up first");
        assert_eq!(files(radio.update(1.05, &mut one_second)), Vec::<String>::new(), "the low voice still holds the radio");
        assert_eq!(files(radio.update(1.12, &mut one_second)), ["k14"]);
    }

    #[test]
    fn a_status_answer_waits_for_an_idle_radio() {
        let mut radio = Radio::default();
        let mut one_second = |_: &str| 1.0;
        assert!(radio.say(msg(0, None)));
        radio.say_when_idle(msg(71, Some(msg(14, None))));
        radio.say_when_idle(msg(72, Some(msg(13, None))));
        assert_eq!(files(radio.update(0.0, &mut one_second)), ["k0"], "the answers wait while stat plays");
        assert_eq!(files(radio.update(1.0, &mut one_second)), ["k71"], "the first answer when the radio is idle");
        assert!(radio.say(msg(52, None)), "a post still plays at once");
        assert_eq!(files(radio.update(1.5, &mut one_second)), ["k52"]);
        assert_eq!(files(radio.update(2.0, &mut one_second)), ["k14"]);
        assert_eq!(files(radio.update(2.5, &mut one_second)), Vec::<String>::new(), "52 still plays");
        assert_eq!(files(radio.update(3.0, &mut one_second)), ["k72"], "the next answer when all are done");
        assert_eq!(files(radio.update(4.0, &mut one_second)), ["k13"]);
        assert_eq!(files(radio.update(5.0, &mut one_second)), Vec::<String>::new());
        assert!(!radio.busy());
    }

    #[test]
    fn a_speakers_pitch_sets_the_rate_of_his_radio_lines() {
        assert!((radio_rate(Some(900.0)) - 0.9).abs() < 1e-6);
        assert!((radio_rate(Some(1060.0)) - 1.06).abs() < 1e-6);
        assert_eq!(radio_rate(None), 1.0, "no value: normal");
    }

    // The dead state says a wound line, as the wounded do
    #[test]
    fn a_dead_man_says_one_of_the_wound_lines() {
        let picks: Vec<u8> = (0..300).filter_map(|r| team_hit_kind(HitState::Dead, r * 100)).collect();
        assert_eq!(picks.len(), 300);
        assert!((K_WOUNDED..K_WOUNDED + 5).all(|k| picks.contains(&k)) && picks.iter().all(|k| (K_WOUNDED..K_WOUNDED + 5).contains(k)));
    }

    // A pitch of 0 plays the file at its own rate, as the sound device takes a frequency of 0; a
    // negative or unreadable one does the same
    #[test]
    fn a_pitch_of_zero_or_below_or_not_a_number_plays_as_recorded() {
        for p in [0.0, -0.0, -500.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(radio_rate(Some(p)), 1.0, "{p}");
        }
    }

    #[test]
    fn the_operatives_pitch_comes_from_their_own_actor_files() {
        let dir = std::path::Path::new("data/actor");
        if !dir.exists() {
            eprintln!("SKIPPED: no data/actor, so the actors' pitch is not checked");
            return;
        }
        let pitch = |name: &str| crate::actor::read(&crate::util::find_file(dir, name, "act").expect(name)).unwrap().radio_pitch;
        assert_eq!(pitch("Haider"), Some(900.0));
        assert_eq!(pitch("Pak"), Some(1060.0));
        assert!((radio_rate(pitch("Haider")) - 0.9).abs() < 1e-6);
        assert!((radio_rate(pitch("Pak")) - 1.06).abs() < 1e-6);
    }

    #[test]
    fn a_clock_that_goes_back_empties_the_radio() {
        let mut radio = Radio::default();
        let mut long = |_: &str| 100.0;
        radio.say(msg(0, None));
        assert_eq!(files(radio.update(500.0, &mut long)), ["k0"]);
        radio.say(msg(70, None));
        assert!(radio.busy());
        // A new mission: the clock starts again, and what waited for the old one is gone
        assert_eq!(files(radio.update(0.0, &mut long)), Vec::<String>::new());
        assert!(!radio.busy());
        radio.say(msg(5, None));
        assert_eq!(files(radio.update(0.0, &mut long)), ["k5"]);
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
        let sound = std::path::Path::new("data/sound");
        for voice in [TerroristVoice::Usual, TerroristVoice::Russian, TerroristVoice::Second] {
            for b in Bark::ALL {
                for variant in 0..b.names().len() {
                    let p = bark(voice, b, variant);
                    let (folder, file) = p.split_once('/').unwrap();
                    assert!(files_in(&sound.join(folder.to_ascii_lowercase())).contains(&file.to_ascii_lowercase()), "{p}");
                }
            }
        }
    }

    #[test]
    fn a_terrorist_shouts_in_the_second_voice_by_its_actor_else_in_the_missions() {
        assert_eq!(TerroristVoice::of(true, false), TerroristVoice::Second);
        assert_eq!(TerroristVoice::of(true, true), TerroristVoice::Second, "the actor's own voice comes first");
        assert_eq!(TerroristVoice::of(false, true), TerroristVoice::Russian);
        assert_eq!(TerroristVoice::of(false, false), TerroristVoice::Usual);
        assert_eq!(bark(TerroristVoice::Usual, Bark::Grenade, 1), "English/re_gren2.wav");
        assert_eq!(bark(TerroristVoice::Russian, Bark::Investigate, 4), "English/rr_inv5.wav");
        assert_eq!(bark(TerroristVoice::Second, Bark::Alert, 0), "t2/t2_alrt1.wav");
        assert_eq!(bark(TerroristVoice::Usual, Bark::Incapacitated, 2), "English/re_inc3.wav");
    }

    #[test]
    fn five_lines_are_picked_a_fifth_each() {
        assert_eq!([0.0, 0.19, 0.2, 0.39, 0.4, 0.59, 0.6, 0.79, 0.8, 0.999].map(fifth), [0, 0, 1, 1, 2, 2, 3, 3, 4, 4]);
    }
}
