//! The cheat words, typed at the console alone. One line may hold several, in any
//! case; each accepted word prints its message and marks the mission as cheated.
//!
//! A word whose effect the engine does not model prints its message and changes nothing else.

/// One cheat word. The order is the bit each takes in a `Line`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    AvatarGod,
    TeamGod,
    Stumpy,
    NoBrainer,
    Explore,
    FiveFingerDiscount,
    BigNoggin,
    MegaNoggin,
    Clodhopper,
    HeavyBreathing,
    TurnPunchKick,
    Monocle,
    FastActionResponseTeam,
    SilentButDeadly,
    DebugKeys,
    TheShadowKnows,
    TeamShadow,
    Death,
    Wound,
    ObstacleWalls,
    ObjectWalls,
    PathPoints,
    CoverPoints,
    PathPointLinks,
    DrawPlan,
    TestPlan,
    LevelMaps,
    AiPlanColors,
    AlertnessStateColors,
    AwarenessStateColors,
    ThreatAwarenessColors,
    PsychStateColors,
    BehaviorColors,
    CombatStateColors,
    RoeSpeedColors,
    RoeStateColors,
    PanickedColors,
    NormalColors,
    /// A dev word for lab runs that keeps the hostages unhurt
    HostageGod,
}

use Code::*;

/// Every word, as typed, and the message it prints when it switches on and when it switches
/// off (a word with only one message, or none, has the same text twice or empty)
const WORDS: &[(&str, Code, &str, &str)] = &[
    ("avatargod", AvatarGod, "Avatar God Mode On", "Avatar God Mode Off"),
    ("teamgod", TeamGod, "Team God Mode On", "Team God Mode Off"),
    ("stumpy", Stumpy, "Stumpy Mode On", "Stumpy Mode Off"),
    // The word switches the brains off: their message says the state of the brains
    ("nobrainer", NoBrainer, "Turning Brains Off", "Turning Brains On"),
    ("explore", Explore, "Victory Conditions Off", "Victory Conditions On"),
    ("5fingerdiscount", FiveFingerDiscount, "Inventory Refilled", "Inventory Refilled"),
    ("bignoggin", BigNoggin, "Big Head Mode On", "Big Head Mode Off"),
    ("meganoggin", MegaNoggin, "Mega Head Mode On", "Mega Head Mode Off"),
    ("clodhopper", Clodhopper, "Clodhopper Mode On", "Clodhopper Mode Off"),
    ("1-900", HeavyBreathing, "Heavy Breathing Mode On", "Heavy Breathing Mode Off"),
    ("turnpunchkick", TurnPunchKick, "Side Scroller Mode On", "Side Scroller Mode Off"),
    ("monocle", Monocle, "Monocle Mode On", "Monocle Mode Off"),
    ("fastactionresponseteam", FastActionResponseTeam, "", ""),
    ("silentbutdeadly", SilentButDeadly, "", ""),
    ("debugkeys", DebugKeys, "Debug keys activated.", "Debug keys activated."),
    ("theshadowknows", TheShadowKnows, "Invisible Mode On", "Invisible Mode Off"),
    ("teamshadow", TeamShadow, "Team Invisible Mode On", "Team Invisible Mode Off"),
    ("death", Death, "", ""),
    ("wound", Wound, "", ""),
    ("obstaclewalls", ObstacleWalls, "Map Draw Obstacle Walls On", "Map Draw Obstacle Walls Off"),
    ("objectwalls", ObjectWalls, "Map Draw Object Walls On", "Map Draw Object Walls Off"),
    ("pathpoints", PathPoints, "Map Draw Path Points On", "Map Draw Path Points Off"),
    ("coverpoints", CoverPoints, "Map Draw Cover Points On", "Map Draw Cover Points Off"),
    ("pathpointlinks", PathPointLinks, "Map Draw Path Point Links On", "Map Draw Path Point Links Off"),
    ("drawplan", DrawPlan, "Map Draw Plan On", "Map Draw Plan Off"),
    ("testplan", TestPlan, "Map Draw Test Plan On", "Map Draw Test Plan Off"),
    ("levelmaps", LevelMaps, "Map Draw Level Maps On", "Map Draw Level Maps Off"),
    // The colour words have no Off message; their texts are the next scheme's, shifted by one
    ("aiplancolors", AiPlanColors, "Map Draw AI Alertness Colors On", ""),
    ("alertnessstatecolors", AlertnessStateColors, "Map Draw AI Aware Colors On", ""),
    ("awarenessstatecolors", AwarenessStateColors, "Map Draw AI Threat Awareness Colors On", ""),
    ("threatawarenesscolors", ThreatAwarenessColors, "Map Draw AI Psycological State Colors On", ""),
    ("psychstatecolors", PsychStateColors, "Map Draw AI Psycological State Colors On", ""),
    ("behaviorcolors", BehaviorColors, "Map Draw AI Behavior Colors On", ""),
    ("combatstatecolors", CombatStateColors, "Map Draw AI Combat State Colors On", ""),
    ("roespeedcolors", RoeSpeedColors, "Map Draw AI ROE Colors On", ""),
    ("roestatecolors", RoeStateColors, "Map Draw AI ROE Colors On", ""),
    ("panickedcolors", PanickedColors, "Map Draw AI Panicked Colors On", ""),
    ("normalcolors", NormalColors, "Map Draw AI Panicked Colors On", ""),
    // A dev tool for lab runs, in no menu
    ("hostagegod", HostageGod, "Hostage God Mode On", "Hostage God Mode Off"),
];

impl Code {
    /// The word for a typed word, in any case
    pub fn of_word(word: &str) -> Option<Code> {
        WORDS.iter().find(|w| w.0.eq_ignore_ascii_case(word)).map(|w| w.1)
    }

    fn entry(self) -> &'static (&'static str, Code, &'static str, &'static str) {
        WORDS.iter().find(|w| w.1 == self).expect("every code has a word")
    }

    pub fn word(self) -> &'static str {
        self.entry().0
    }

    fn bit(self) -> u64 {
        1 << self as u32
    }

    /// The words that pick the map's AI colour scheme: one at a time
    fn is_colour(self) -> bool {
        (AiPlanColors as u32..=NormalColors as u32).contains(&(self as u32))
    }

    /// The words that switch on and off. The others act once, or choose.
    fn toggles(self) -> bool {
        !matches!(self, FiveFingerDiscount | DebugKeys | Death | Wound) && !self.is_colour()
    }
}

/// The codes in one typed line, as a set
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Line(u64);

impl Line {
    /// The cheat words among `words`, whatever else the line holds; none if there is none
    pub fn of_words<'a>(words: impl IntoIterator<Item = &'a str>) -> Line {
        Line(words.into_iter().filter_map(Code::of_word).fold(0, |set, c| set | c.bit()))
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn has(self, code: Code) -> bool {
        self.0 & code.bit() != 0
    }

    /// The codes, in the order of the word list
    pub fn codes(self) -> impl Iterator<Item = Code> {
        WORDS.iter().map(|w| w.1).filter(move |&c| self.has(c))
    }
}

/// What the cheats have switched
#[derive(Clone, Copy, Debug)]
pub struct State {
    on: u64,
    /// Any code was accepted this mission: the results must not count it
    pub cheated: bool,
    /// The man played: set by the game each frame to the slot the view follows (the player,
    /// the teammate taken over, or the one watched)
    pub played: usize,
}

impl Default for State {
    /// The map's plan is drawn until its word turns it off
    fn default() -> State {
        State { on: DrawPlan.bit(), cheated: false, played: 0 }
    }
}

impl State {
    pub fn is(&self, code: Code) -> bool {
        self.on & code.bit() != 0
    }

    /// The map's AI colour scheme in force, if one was asked for
    pub fn colour_scheme(&self) -> Option<Code> {
        WORDS.iter().map(|w| w.1).filter(|c| c.is_colour()).find(|&c| self.is(c))
    }

    /// Whether `slot` takes no harm
    pub fn is_god(&self, slot: usize) -> bool {
        self.is(TeamGod) || (self.is(AvatarGod) && slot == self.played)
    }

    /// Whether the hostages take no harm (our dev word `hostagegod`)
    pub fn is_hostage_god(&self) -> bool {
        self.is(HostageGod)
    }

    /// Whether the terrorists leave `slot` out of the men they look for
    pub fn is_hidden(&self, slot: usize) -> bool {
        self.is(TeamShadow) || (self.is(TheShadowKnows) && slot == self.played)
    }

    /// Takes one code in: its switch moves, and the message it prints is returned (empty when it
    /// prints none). The once-only effects (a refill, a death) are for the game to carry out.
    pub fn accept(&mut self, code: Code) -> &'static str {
        self.cheated = true;
        let (_, _, on, off) = *code.entry();
        if code.is_colour() {
            // One scheme at a time; the normal colours clear them all
            for c in WORDS.iter().map(|w| w.1).filter(|c| c.is_colour()) {
                self.on &= !c.bit();
            }
            if code != NormalColors {
                self.on |= code.bit();
            }
            return on;
        }
        if !code.toggles() {
            return on;
        }
        self.on ^= code.bit();
        if self.is(code) { on } else { off }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Line {
        Line::of_words(text.split_whitespace())
    }

    #[test]
    fn words_are_found_in_any_case_and_several_to_a_line() {
        let l = line("TeamGod nonsense AVATARGOD 1-900");
        assert_eq!(l.codes().collect::<Vec<_>>(), vec![AvatarGod, TeamGod, HeavyBreathing]);
        assert!(line("hello there").is_empty());
        assert!(Code::of_word("megabignoggin").is_none(), "the published spelling is not the game's");
        assert_eq!(Code::of_word("meganoggin"), Some(MegaNoggin));
    }

    #[test]
    fn every_word_is_distinct_and_fits_a_line() {
        assert_eq!(WORDS.len(), 39);
        for (i, w) in WORDS.iter().enumerate() {
            assert_eq!(w.1 as usize, i, "{} is out of order", w.0);
            assert_eq!(Code::of_word(w.0), Some(w.1));
        }
    }

    #[test]
    fn a_word_toggles_and_prints_the_state_it_made() {
        let mut s = State::default();
        assert!(!s.cheated);
        assert_eq!(s.accept(TeamGod), "Team God Mode On");
        assert!(s.cheated && s.is_god(3));
        assert_eq!(s.accept(TeamGod), "Team God Mode Off");
        assert!(!s.is_god(3));
        // The brains word says the state of the brains: the first use turns them off
        assert_eq!(s.accept(NoBrainer), "Turning Brains Off");
        assert_eq!(s.accept(NoBrainer), "Turning Brains On");
    }

    #[test]
    fn the_hostagegod_word_toggles_and_prints_its_state() {
        let mut s = State::default();
        assert!(!s.is_hostage_god());
        assert_eq!(Code::of_word("HostageGod"), Some(HostageGod));
        assert_eq!(s.accept(HostageGod), "Hostage God Mode On");
        assert!(s.cheated && s.is_hostage_god());
        assert!(!s.is_god(1), "it spares no operative");
        assert_eq!(s.accept(HostageGod), "Hostage God Mode Off");
        assert!(!s.is_hostage_god());
    }

    #[test]
    fn avatar_god_is_the_man_played_and_team_god_everyone() {
        let mut s = State { played: 2, ..State::default() };
        s.accept(AvatarGod);
        assert!(s.is_god(2) && !s.is_god(1));
        // The man played changes with a takeover, and the switch follows
        s.played = 1;
        assert!(s.is_god(1) && !s.is_god(2));
        s.accept(TheShadowKnows);
        assert!(s.is_hidden(1) && !s.is_hidden(2));
        s.accept(TeamShadow);
        assert!(s.is_hidden(2));
    }

    #[test]
    fn the_plan_is_drawn_until_its_word_turns_it_off() {
        let mut s = State::default();
        assert!(s.is(DrawPlan));
        assert_eq!(s.accept(DrawPlan), "Map Draw Plan Off");
        assert!(!s.is(DrawPlan));
    }

    #[test]
    fn one_colour_scheme_at_a_time_and_the_normal_colours_clear_it() {
        let mut s = State::default();
        assert_eq!(s.accept(CombatStateColors), "Map Draw AI Combat State Colors On");
        s.accept(BehaviorColors);
        assert_eq!(s.colour_scheme(), Some(BehaviorColors));
        assert!(!s.is(CombatStateColors));
        s.accept(NormalColors);
        assert_eq!(s.colour_scheme(), None);
    }

    #[test]
    fn once_only_words_print_without_switching() {
        let mut s = State::default();
        assert_eq!(s.accept(FiveFingerDiscount), "Inventory Refilled");
        assert_eq!(s.accept(FiveFingerDiscount), "Inventory Refilled");
        assert_eq!(s.accept(Death), "");
        assert!(s.cheated);
    }
}
