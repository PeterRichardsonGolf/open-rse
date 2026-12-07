//! Auto-checks for a test's scene: the `expect` lines of a list, measured while the scene plays.
//!
//! A line is a name, its argument, and when it counts: `team_within 400 after 6`,
//! `terrorists_down 1 within 10`. The game gives the checks a `Facts` (what the scene looks like
//! now, read from the sim and the AI's events), and the tracker says for each line whether it is
//! met, not met, or not yet decided. The checks are beside the tester's verdict, not instead of
//! it: both are written to the results.
//!
//! Time is in seconds since the scene's steps began to run the game (its first `wait`, `walk`,
//! `order` or fall). The three kinds of line:
//! - a state (`team_within`, `team_still`, `team_crouched`, `members_alive`) holds or not at this
//!   moment, from its `after` on; it is what it is when the tester answers;
//! - a steady line (`no_stuck`, `no_deaths`, `no_gaps`) fails for good the moment its event
//!   happens, from its `after` on, and otherwise holds;
//! - a reaching line (`order`, `terrorists_down`, `caption`) is met for good the first moment it
//!   is true (from its `after` on); with `within` it fails for good when that time passes first.

/// What the scene looks like at one moment
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// Seconds since the scene's steps began to run the game
    pub t: f32,
    /// The team members still up
    pub members: Vec<MemberFacts>,
    /// The squad's order: `follow`, `hold` or `go`
    pub order: String,
    pub terrorists_down: usize,
    /// How the mission stands: `going`, `complete` or `failed`, and how many hostages are out
    pub mission: String,
    pub hostages_out: usize,
    /// How many grenades the terrorists have thrown, and how many living ones have noticed the players
    /// (are suspicious or aware)
    pub grenades_thrown: usize,
    pub terrorists_aware: usize,
    /// The caption on the player's screen, if one shows
    pub caption: String,
    /// How many times, so far in the scene, a member was stuck, a member died, and a member
    /// fell behind
    pub stuck: u32,
    pub deaths: u32,
    pub gaps: u32,
    /// What each team of the mission is doing, the player's first
    pub teams: Vec<TeamFacts>,
    /// The voice files the team's radio started in the scene, in order (`tm_stat.wav`)
    pub voices: Vec<String>,
    /// The music files started in the scene (`track31.wav`), in order
    pub music: Vec<String>,
    /// The player's health when the scene began, and the lowest it has been since
    pub hp_before: f32,
    pub hp_after: f32,
    /// How many frag blasts have shaken the player so far in the scene
    pub blasts_on_player: u32,
    /// Smoke clouds in the air now
    pub smoke_clouds: usize,
    /// The player's action bar now: the action's number (1 to 20) and its fill
    pub action_bar: Option<(u8, f32)>,
    /// The mission's terrorists still up, and how many hostages it has (0 without mission rules)
    pub terrorists_left: usize,
    pub hostages_total: usize,
    /// What the renderer drew, summed over the scene's frames (`drawn.rs`): the longest run of
    /// consecutive frames with a grenade drawn inside the view, the frames with a character in
    /// view and the characters in view that were not drawn, and the frames with a body drawn on a
    /// ladder and the most any of them faced away from its ladder, in degrees
    pub grenade_run: u32,
    pub in_view_frames: u32,
    pub missed_draws: u32,
    pub ladder_frames: u32,
    pub ladder_worst: f32,
    /// The room order of the player's team (a flashbang, a frag, a breach), once one is given:
    /// see `RoomTrack`
    pub room: RoomFacts,
    /// The waypoint the HUD shows now, as its number along the route (from 1), if it shows one
    pub waypoint: Option<usize>,
    /// What the player holds: `gun1` or `gun2` (the first or the second gun), `grenade` or `gadget`
    pub hand: String,
    /// The in-game quick menu: what it shows now (`quick_menu`, `prompt`, `options`, `none`), what
    /// it has shown in the scene, the longest the game stood still under it (wall seconds), and the
    /// words the game would have started the shell with on leaving (`quit` for the program's end)
    pub menu: MenuFacts,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuFacts {
    pub now: String,
    pub shown: Vec<String>,
    pub paused: f32,
    pub leaves: Vec<String>,
}

/// Whether the words a game was started with hold these, whole and in this order (`--terrorists
/// 2` is not `--terrorists 20`)
pub fn has_args(started: &[String], words: &str) -> bool {
    let want: Vec<&str> = words.split_whitespace().collect();
    !want.is_empty() && started.windows(want.len()).any(|w| w.iter().zip(&want).all(|(a, b)| a == b))
}

/// What the player's last room order did to its room, for the room lines
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RoomFacts {
    /// Whether a room order has a doorway yet
    pub known: bool,
    /// Whether its door (all its leaves) is open now
    pub door_open: bool,
    /// Living members past its doorway, into the room, now
    pub inside: usize,
    /// The deepest a grenade has gone off past the doorway, into the room
    pub bang_depth: Option<f32>,
    /// When the door began to open: the members beside the doorway on its two sides, and those
    /// standing in front of it, on the team's side
    pub stack: Option<(u32, u32, u32)>,
    /// How many times a member lost health in the scene
    pub hurt: u32,
}

/// A room order's doorway as the room lines read it: its middle, the unit along it, the unit out
/// of it to the team's side, its width, and its door's state
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomView {
    pub centre: [f32; 3],
    pub along: [f32; 3],
    pub normal: [f32; 3],
    pub width: f32,
    pub opening: bool,
    pub open: bool,
}

impl RoomView {
    fn depth(&self, p: [f32; 3]) -> f32 {
        -((p[0] - self.centre[0]) * self.normal[0] + (p[2] - self.centre[2]) * self.normal[2])
    }

    fn across(&self, p: [f32; 3]) -> f32 {
        (p[0] - self.centre[0]) * self.along[0] + (p[2] - self.centre[2]) * self.along[2]
    }
}

/// How far past the doorway a member counts as in the room
pub const INSIDE: f32 = 30.0;
/// How far out in front of the doorway a member counts as standing in it
pub const IN_FRONT: f32 = 120.0;

/// Follows the player's room order over the scene's ticks, for `RoomFacts`
#[derive(Clone, Debug, Default)]
pub struct RoomTrack {
    facts: RoomFacts,
    hp: Vec<(usize, f32)>,
}

impl RoomTrack {
    /// One tick: the room order's doorway, if one is given; each living member (slot, feet,
    /// health); the points grenades went off at this tick
    pub fn update(&mut self, room: Option<RoomView>, members: &[(usize, [f32; 3], f32)], bangs: &[[f32; 3]]) {
        for &(slot, _, hp) in members {
            match self.hp.iter_mut().find(|(s, _)| *s == slot) {
                Some((_, was)) => {
                    if hp < *was - 0.01 {
                        self.facts.hurt += 1;
                    }
                    *was = hp;
                }
                None => self.hp.push((slot, hp)),
            }
        }
        let Some(r) = room else { return };
        self.facts.known = true;
        self.facts.door_open = r.open;
        self.facts.inside = members.iter().filter(|m| r.depth(m.1) > INSIDE).count();
        for &b in bangs {
            let d = r.depth(b);
            self.facts.bang_depth = Some(self.facts.bang_depth.map_or(d, |was: f32| was.max(d)));
        }
        if r.opening && self.facts.stack.is_none() {
            let (mut minus, mut plus, mut front) = (0, 0, 0);
            for m in members {
                let (depth, across) = (r.depth(m.1), r.across(m.1));
                if depth > 0.0 || depth < -IN_FRONT * 2.0 {
                    continue;
                }
                if across.abs() <= r.width * 0.5 {
                    front += (depth > -IN_FRONT) as u32;
                } else if across < 0.0 {
                    minus += 1;
                } else {
                    plus += 1;
                }
            }
            self.facts.stack = Some((minus, plus, front));
        }
    }

    pub fn facts(&self) -> RoomFacts {
        self.facts
    }
}

/// One team's caption as the original's team status has it (`WAIT-A`, `ASSAULTING`, `HOLDING`,
/// `COVERING`...), in lower case, and its step
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TeamFacts {
    pub number: u32,
    pub action: String,
    pub step: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MemberFacts {
    /// Distance from the player, in map units
    pub dist: f32,
    /// How fast it moves, in units a second
    pub speed: f32,
    pub crouched: bool,
}

/// How far off its ladder a climbing body may face for `facing_ladder` with no number
pub const DEFAULT_LADDER_DEGREES: f32 = 30.0;

/// A member counts as standing still below this speed, in units a second
pub const STILL_SPEED: f32 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    TeamWithin(f32),
    TeamStill,
    TeamCrouched,
    MembersAlive(usize),
    NoStuck,
    NoDeaths,
    NoGaps,
    Order(String),
    TerroristsDown(usize),
    /// The mission is `complete` or `failed`
    Mission(String),
    HostagesOut(usize),
    GrenadesThrown(usize),
    TerroristsAware(usize),
    Caption(String),
    /// These voice files were started, in this order (not always one right after the other)
    Voices(Vec<String>),
    /// These music files were started, in this order (a `/` between names is any of them)
    Music(Vec<String>),
    /// No music file was started
    NoMusic,
    /// Team n's status caption is this (lower case)
    TeamAction(u32, String),
    /// The mission has exactly this many terrorists still up, and this many hostages
    TerroristsLeft(usize),
    HostagesTotal(usize),
    /// A grenade was drawn inside the view on this many frames in a row
    GrenadeVisible(u32),
    /// A frag blast took health off the player
    PlayerHurtByFrag,
    /// A smoke cloud is in the air
    SmokeCloud,
    /// The player's action bar shows this action (1 to 20), filled to at least this much (0 to 1)
    ActionBar(u8, f32),
    /// The HUD's waypoint was this point of the route (from 1)
    Waypoint(usize),
    /// The player held this: `gun1`, `gun2`, `grenade` or `gadget`
    Hand(String),
    /// Every body drawn climbing a ladder faces it within this many degrees
    FacingLadder(f32),
    /// No character in view is ever left undrawn
    DrawnEveryFrame,
    /// A shell card: the shell shows this screen (`options` while its window is open)
    Screen(String),
    /// A shell card: this widget has the focus (its text key, lower case, or its id)
    Focus(String),
    /// A shell card: the shell asked to start the game with these words on its command line
    Starts(String),
    /// The room order's door is open
    RoomDoorOpen,
    /// Every living member is in the room order's room
    TeamInside,
    /// A grenade went off at least this far past the room order's doorway
    BangInside(f32),
    /// When the room's door began to open the team stood on both sides of the doorway, none in it
    StackBothSides,
    /// No member lost health
    NoTeamHurt,
    /// The quick menu shows this now (`quick_menu`, `prompt`, `options`, `none`)
    Menu(String),
    /// The quick menu has shown this in the scene
    MenuShown(String),
    /// The game stood still under the quick menu for at least this many seconds
    Paused(f32),
    /// The game asked to leave with these words (the shell's, or `quit`)
    Leaves(String),
}

/// Whether an expect line is a shell card's
pub fn shell_kind(kind: &Kind) -> bool {
    matches!(kind, Kind::Screen(_) | Kind::Focus(_) | Kind::Starts(_))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    State,
    Steady,
    Reach,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expect {
    pub kind: Kind,
    /// Seconds into the scene before the line counts
    pub after: f32,
    /// For a reaching line, the time by which it has to be met
    pub within: Option<f32>,
    /// The line, as written in a normalised form: what the card and the results show
    pub text: String,
}

/// Where a line stands
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Pending,
    Pass,
    Fail,
}

impl Check {
    pub fn name(self) -> &'static str {
        match self {
            Check::Pending => "pending",
            Check::Pass => "pass",
            Check::Fail => "fail",
        }
    }

    pub fn parse(s: &str) -> Option<Check> {
        [Check::Pending, Check::Pass, Check::Fail].into_iter().find(|c| c.name() == s)
    }
}

/// The names the lines may begin with, for the lint and the README
pub const NAMES: [&str; 40] = ["waypoint", "hand", "menu", "menu_shown", "paused", "leaves", "room_door_open", "team_inside", "bang_inside", "stack_both_sides", "no_team_hurt", "team_within", "team_still", "team_crouched", "members_alive", "no_stuck", "no_deaths", "no_gaps", "order", "terrorists_down", "mission", "hostages_out", "grenades_thrown", "terrorists_aware", "caption", "team_action", "terrorists_left", "hostages_total", "grenade_visible", "player_hurt_by_frag", "smoke_cloud", "action_bar", "facing_ladder", "drawn_every_frame", "screen", "focus", "starts", "voice", "music", "no_music"];

fn mode(kind: &Kind) -> Mode {
    match kind {
        Kind::TeamWithin(_) | Kind::TeamStill | Kind::TeamCrouched | Kind::MembersAlive(_) | Kind::TerroristsLeft(_) | Kind::HostagesTotal(_) | Kind::Screen(_) | Kind::Focus(_)
        | Kind::RoomDoorOpen | Kind::TeamInside | Kind::Menu(_) => Mode::State,
        Kind::NoMusic | Kind::NoStuck | Kind::NoDeaths | Kind::NoGaps | Kind::FacingLadder(_) | Kind::DrawnEveryFrame | Kind::NoTeamHurt => Mode::Steady,
        Kind::Order(_) | Kind::TerroristsDown(_) | Kind::Mission(_) | Kind::HostagesOut(_) | Kind::GrenadesThrown(_) | Kind::TerroristsAware(_) | Kind::Caption(_) | Kind::TeamAction(..) | Kind::Voices(_) | Kind::Music(_)
        | Kind::GrenadeVisible(_) | Kind::PlayerHurtByFrag | Kind::SmokeCloud | Kind::ActionBar(..) | Kind::Waypoint(_) | Kind::Hand(_) | Kind::Starts(_) | Kind::BangInside(_) | Kind::StackBothSides
        | Kind::MenuShown(_) | Kind::Paused(_) | Kind::Leaves(_) => Mode::Reach,
    }
}

fn at_least_one(n: usize, name: &str) -> Result<usize, String> {
    if n == 0 {
        return Err(format!("{name} 0 is true of everything: give a number above 0 ({name} counts up to it)"));
    }
    Ok(n)
}

fn seconds(word: Option<&&str>, what: &str) -> Result<f32, String> {
    word.and_then(|w| w.parse::<f32>().ok()).filter(|s| s.is_finite() && *s >= 0.0).ok_or_else(|| format!("{what} is followed by a number of seconds"))
}

impl Expect {
    pub fn parse(line: &str) -> Result<Expect, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((&name, rest)) = words.split_first() else { return Err("an empty expect line".to_string()) };
        // `after N` and `within N` may stand anywhere after the name; the rest is the argument
        let (mut after, mut within) = (0.0, None);
        let mut args: Vec<&str> = Vec::new();
        let mut it = rest.iter();
        while let Some(&w) = it.next() {
            match w {
                "after" => after = seconds(it.next(), "after")?,
                "within" => within = Some(seconds(it.next(), "within")?),
                _ => args.push(w),
            }
        }
        let count = |what: &str| -> Result<usize, String> {
            match args[..] {
                [n] => n.parse::<usize>().map_err(|_| format!("{name} is {name} <{what}>")),
                _ => Err(format!("{name} is {name} <{what}>")),
            }
        };
        let none = |args: &[&str]| if args.is_empty() { Ok(()) } else { Err(format!("{name} takes no argument")) };
        let kind = match name {
            "team_within" => match args[..] {
                [d] => Kind::TeamWithin(d.parse::<f32>().ok().filter(|d| d.is_finite() && *d > 0.0).ok_or("team_within is team_within <distance above 0>")?),
                _ => return Err("team_within is team_within <distance above 0>".to_string()),
            },
            "team_still" => none(&args).map(|_| Kind::TeamStill)?,
            "team_crouched" => none(&args).map(|_| Kind::TeamCrouched)?,
            "members_alive" => Kind::MembersAlive(count("number")?),
            "no_stuck" => none(&args).map(|_| Kind::NoStuck)?,
            "no_deaths" => none(&args).map(|_| Kind::NoDeaths)?,
            "no_gaps" => none(&args).map(|_| Kind::NoGaps)?,
            "order" => match args[..] {
                [o] if ["follow", "hold", "go", "stack"].contains(&o.to_ascii_lowercase().as_str()) => Kind::Order(o.to_ascii_lowercase()),
                _ => return Err("order is order follow|hold|go|stack".to_string()),
            },
            // A count that must be reached is above 0: "0 or more" is true of everything
            "terrorists_down" => Kind::TerroristsDown(at_least_one(count("number")?, name)?),
            "hostages_out" => Kind::HostagesOut(at_least_one(count("number")?, name)?),
            "terrorists_left" => Kind::TerroristsLeft(count("number")?),
            "hostages_total" => Kind::HostagesTotal(count("number")?),
            "mission" => match args[..] {
                [m] if ["complete", "failed"].contains(&m.to_ascii_lowercase().as_str()) => Kind::Mission(m.to_ascii_lowercase()),
                _ => return Err("mission is mission complete|failed".to_string()),
            },
            "team_action" => match args[..] {
                [n, ref words @ ..] if !words.is_empty() && n.parse::<u32>().is_ok() => Kind::TeamAction(n.parse().unwrap(), words.join(" ").to_ascii_lowercase()),
                _ => return Err("team_action is team_action <team number> <its caption: wait-a, assaulting, holding...>".to_string()),
            },
            "grenades_thrown" => Kind::GrenadesThrown(at_least_one(count("number")?, name)?),
            "grenade_visible" => Kind::GrenadeVisible(count("frames in a row")?.try_into().ok().filter(|n| *n > 0).ok_or("grenade_visible is grenade_visible <frames in a row, 1 or more>")?),
            "player_hurt_by_frag" => none(&args).map(|_| Kind::PlayerHurtByFrag)?,
            "smoke_cloud" => none(&args).map(|_| Kind::SmokeCloud)?,
            "action_bar" => {
                let usage = "action_bar is action_bar <action 1 to 20> [<fill it has reached, 0 to 1>]";
                let id = args.first().and_then(|a| a.parse::<u8>().ok()).filter(|n| (1..=20).contains(n)).ok_or(usage)?;
                let min = match args.get(1) {
                    None => 0.0,
                    Some(m) => m.parse::<f32>().ok().filter(|m| (0.0..=1.0).contains(m)).ok_or(usage)?,
                };
                if args.len() > 2 {
                    return Err(usage.to_string());
                }
                Kind::ActionBar(id, min)
            }
            "waypoint" => Kind::Waypoint(at_least_one(count("point number along the route, from 1")?, name)?),
            "hand" => match args[..] {
                [what] if ["gun1", "gun2", "grenade", "gadget"].contains(&what) => Kind::Hand(what.to_string()),
                _ => return Err("hand is hand gun1|gun2|grenade|gadget".to_string()),
            },
            "facing_ladder" => match args[..] {
                [] => Kind::FacingLadder(DEFAULT_LADDER_DEGREES),
                [d] => Kind::FacingLadder(d.parse::<f32>().ok().filter(|d| d.is_finite() && *d > 0.0 && *d <= 180.0).ok_or("facing_ladder is facing_ladder [<degrees, 1 to 180>]")?),
                _ => return Err("facing_ladder is facing_ladder [<degrees, 1 to 180>]".to_string()),
            },
            "drawn_every_frame" => none(&args).map(|_| Kind::DrawnEveryFrame)?,
            "room_door_open" => none(&args).map(|_| Kind::RoomDoorOpen)?,
            "team_inside" => none(&args).map(|_| Kind::TeamInside)?,
            "stack_both_sides" => none(&args).map(|_| Kind::StackBothSides)?,
            "no_team_hurt" => none(&args).map(|_| Kind::NoTeamHurt)?,
            "bang_inside" => match args[..] {
                [d] => Kind::BangInside(d.parse::<f32>().ok().filter(|d| d.is_finite() && *d > 0.0).ok_or("bang_inside is bang_inside <units past the doorway, above 0>")?),
                _ => return Err("bang_inside is bang_inside <units past the doorway, above 0>".to_string()),
            },
            "terrorists_aware" => Kind::TerroristsAware(at_least_one(count("number")?, name)?),
            "caption" if !args.is_empty() => Kind::Caption(args.join(" ").to_ascii_lowercase()),
            "caption" => return Err("caption is caption <words the caption has>".to_string()),
            "screen" if args.len() == 1 => Kind::Screen(args[0].to_ascii_lowercase()),
            "screen" => return Err("screen is screen <main_menu|custom_mission|training|options|credits>".to_string()),
            "focus" if !args.is_empty() => Kind::Focus(args.join(" ").to_ascii_lowercase()),
            "focus" => return Err("focus is focus <the widget's text key or id>".to_string()),
            "voice" if !args.is_empty() => Kind::Voices(args.iter().map(|a| a.to_ascii_lowercase()).collect()),
            "voice" => return Err("voice is voice <file> [<file> ...]: the radio started these voice files (tm_stat.wav) in this order".to_string()),
            "music" if !args.is_empty() => Kind::Music(args.iter().map(|a| a.to_ascii_lowercase()).collect()),
            "music" => return Err("music is music <file> [<file> ...]: the music started these files (track31.wav) in this order; track31/track32 is either".to_string()),
            "no_music" => Kind::NoMusic,
            "starts" if !args.is_empty() => Kind::Starts(args.join(" ")),
            "starts" => return Err("starts is starts <words the game is started with>".to_string()),
            "menu" | "menu_shown" => match args[..] {
                [m] if ["quick_menu", "prompt", "options", "results", "select", "none"].contains(&m.to_ascii_lowercase().as_str()) => {
                    let m = m.to_ascii_lowercase();
                    if name == "menu" { Kind::Menu(m) } else { Kind::MenuShown(m) }
                }
                _ => return Err(format!("{name} is {name} quick_menu|prompt|options|results|select|none")),
            },
            "paused" => match args[..] {
                [s] => Kind::Paused(s.parse::<f32>().ok().filter(|s| s.is_finite() && *s > 0.0).ok_or("paused is paused <seconds above 0>")?),
                _ => return Err("paused is paused <seconds above 0>".to_string()),
            },
            "leaves" if !args.is_empty() => Kind::Leaves(args.join(" ")),
            "leaves" => return Err("leaves is leaves <words the shell is started with, or quit>".to_string()),
            _ => return Err(format!("{name} is not an expect line (they are {})", NAMES.join(", "))),
        };
        if within.is_some() && mode(&kind) != Mode::Reach {
            return Err(format!("{name} has no within: only order, terrorists_down, mission, hostages_out, grenades_thrown, terrorists_aware, caption, voice, music, team_action, grenade_visible, player_hurt_by_frag, smoke_cloud, action_bar, waypoint, hand, bang_inside and stack_both_sides do"));
        }
        if let Some(w) = within.filter(|w| *w < after) {
            return Err(format!("within {w} comes before after {after}"));
        }
        let mut text = name.to_string();
        if !args.is_empty() {
            text.push(' ');
            // An order's name and a caption's words are compared without regard to case
            text.push_str(&if matches!(kind, Kind::Order(_) | Kind::Mission(_) | Kind::Caption(_) | Kind::TeamAction(..) | Kind::Voices(_) | Kind::Music(_)) { args.join(" ").to_ascii_lowercase() } else { args.join(" ") });
        }
        if after > 0.0 {
            text.push_str(&format!(" after {after}"));
        }
        if let Some(w) = within {
            text.push_str(&format!(" within {w}"));
        }
        Ok(Expect { kind, after, within, text })
    }

    /// Whether the thing the line asks for is so, at this moment
    fn holds(&self, f: &Facts) -> bool {
        match &self.kind {
            // No one on the team is no one near, or still: a scene that lost its team does not pass
            Kind::TeamWithin(d) => !f.members.is_empty() && f.members.iter().all(|m| m.dist <= *d),
            Kind::TeamStill => !f.members.is_empty() && f.members.iter().all(|m| m.speed < STILL_SPEED),
            Kind::TerroristsLeft(n) => f.terrorists_left == *n,
            Kind::HostagesTotal(n) => f.hostages_total == *n,
            Kind::TeamCrouched => !f.members.is_empty() && f.members.iter().all(|m| m.crouched),
            Kind::MembersAlive(n) => f.members.len() == *n,
            Kind::NoStuck => f.stuck == 0,
            Kind::NoDeaths => f.deaths == 0,
            Kind::NoGaps => f.gaps == 0,
            Kind::Order(o) => f.order == *o,
            Kind::TerroristsDown(n) => f.terrorists_down >= *n,
            Kind::HostagesOut(n) => f.hostages_out >= *n,
            Kind::Mission(m) => f.mission == *m,
            Kind::TeamAction(n, words) => f.teams.iter().any(|t| t.number == *n && t.action.to_ascii_lowercase() == *words),
            Kind::GrenadesThrown(n) => f.grenades_thrown >= *n,
            Kind::TerroristsAware(n) => f.terrorists_aware >= *n,
            Kind::GrenadeVisible(n) => f.grenade_run >= *n,
            Kind::PlayerHurtByFrag => f.blasts_on_player > 0 && f.hp_after < f.hp_before,
            Kind::SmokeCloud => f.smoke_clouds > 0,
            Kind::ActionBar(id, min) => f.action_bar.is_some_and(|(a, fill)| a == *id && fill >= *min),
            Kind::Waypoint(n) => f.waypoint == Some(*n),
            Kind::Hand(what) => f.hand == *what,
            Kind::FacingLadder(d) => f.ladder_worst <= *d,
            Kind::DrawnEveryFrame => f.missed_draws == 0,
            Kind::Voices(files) => {
                let mut said = f.voices.iter().map(|v| v.to_ascii_lowercase());
                files.iter().all(|want| said.any(|v| want.split('/').any(|w| w.trim_end_matches(".wav") == v.trim_end_matches(".wav"))))
            }
            Kind::Music(files) => {
                let mut started = f.music.iter().map(|v| v.to_ascii_lowercase());
                files.iter().all(|want| started.any(|v| want.split('/').any(|w| w.trim_end_matches(".wav").trim_end_matches(".ogg") == v.trim_end_matches(".wav").trim_end_matches(".ogg"))))
            }
            Kind::NoMusic => f.music.is_empty(),
            Kind::Caption(words) => !f.caption.is_empty() && f.caption.to_ascii_lowercase().contains(words.as_str()),
            // The room lines: nothing to judge before a room order has a doorway
            Kind::RoomDoorOpen => f.room.known && f.room.door_open,
            Kind::TeamInside => f.room.known && !f.members.is_empty() && f.room.inside == f.members.len(),
            Kind::BangInside(d) => f.room.bang_depth.is_some_and(|b| b >= *d),
            Kind::StackBothSides => f.room.stack.is_some_and(|(minus, plus, front)| minus > 0 && plus > 0 && front == 0),
            Kind::NoTeamHurt => f.room.hurt == 0,
            // A shell card's lines are judged by the shell (shell_run.rs), not in a game
            Kind::Screen(_) | Kind::Focus(_) | Kind::Starts(_) => false,
            Kind::Menu(m) => f.menu.now == *m,
            Kind::MenuShown(m) => f.menu.shown.contains(m),
            Kind::Paused(s) => f.menu.paused >= *s,
            Kind::Leaves(words) => has_args(&f.menu.leaves, words),
        }
    }

    /// Whether the scene has shown what a steady line is about: `facing_ladder` has nothing to
    /// judge until a body is drawn climbing, `drawn_every_frame` until a character is in view
    fn evidence(&self, f: &Facts) -> bool {
        match self.kind {
            Kind::FacingLadder(_) => f.ladder_frames > 0,
            Kind::DrawnEveryFrame => f.in_view_frames > 0,
            _ => true,
        }
    }

    /// The line's standing after this moment, given where it stood
    fn judge(&self, before: Check, f: &Facts) -> Check {
        match mode(&self.kind) {
            // What is met or failed for good stays so
            Mode::Steady | Mode::Reach if before != Check::Pending && !(mode(&self.kind) == Mode::Steady && before == Check::Pass) => before,
            Mode::State => {
                if f.t < self.after {
                    Check::Pending
                } else if self.holds(f) {
                    Check::Pass
                } else {
                    Check::Fail
                }
            }
            Mode::Steady => {
                if f.t >= self.after && !self.holds(f) {
                    Check::Fail
                } else if f.t >= self.after && self.evidence(f) {
                    Check::Pass
                } else {
                    Check::Pending
                }
            }
            Mode::Reach => {
                if f.t >= self.after && self.holds(f) {
                    if self.within.is_some_and(|w| f.t > w) { Check::Fail } else { Check::Pass }
                } else if self.within.is_some_and(|w| f.t > w) {
                    Check::Fail
                } else {
                    Check::Pending
                }
            }
        }
    }

    /// The time after which the line says nothing more: when to stop watching a scene played
    /// without a tester, or none for a line with no end of its own
    pub fn horizon(&self) -> f32 {
        self.within.unwrap_or(self.after)
    }
}

/// Every line of a test, and where each stands
#[derive(Clone, Debug, Default)]
pub struct Tracker {
    lines: Vec<(Expect, Check)>,
}

impl Tracker {
    pub fn new(expects: &[Expect]) -> Tracker {
        Tracker { lines: expects.iter().map(|e| (e.clone(), Check::Pending)).collect() }
    }

    pub fn update(&mut self, f: &Facts) {
        for (e, state) in &mut self.lines {
            *state = e.judge(*state, f);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn lines(&self) -> impl Iterator<Item = (&Expect, Check)> {
        self.lines.iter().map(|(e, c)| (e, *c))
    }

    /// Whether no line is still waiting to be decided, so a scene played without a tester may end
    pub fn settled(&self, t: f32) -> bool {
        self.lines.iter().all(|(e, c)| match (mode(&e.kind), c) {
            // A reaching line without a time of its own is only waited for until the horizon the
            // caller allows; one with `within` is decided by that time
            (Mode::Reach, Check::Pending) => e.within.is_some_and(|w| t > w),
            (Mode::State | Mode::Steady, _) => t >= e.after,
            _ => true,
        })
    }

    pub fn failed(&self) -> bool {
        self.lines.iter().any(|(_, c)| *c == Check::Fail)
    }

    /// How long a scene played without a tester has to run for every line to be decided
    pub fn horizon(&self) -> f32 {
        self.lines.iter().map(|(e, _)| e.horizon()).fold(0.0, f32::max)
    }

    /// The results' form: `line=state` for each, joined by `;`
    pub fn summary(&self) -> String {
        self.lines.iter().map(|(e, c)| format!("{}={}", e.text, c.name())).collect::<Vec<_>>().join(";")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A doorway 100 wide in the plane z = 0, the team on the -z side
    fn door(opening: bool, open: bool) -> RoomView {
        RoomView { centre: [0.0; 3], along: [1.0, 0.0, 0.0], normal: [0.0, 0.0, -1.0], width: 100.0, opening, open }
    }

    #[test]
    fn the_room_lines_parse_and_read_the_rooms_facts() {
        for line in ["room_door_open", "team_inside after 20", "bang_inside 300 within 15", "stack_both_sides", "no_team_hurt"] {
            assert!(Expect::parse(line).is_ok(), "{line}");
        }
        for bad in ["bang_inside", "bang_inside 0", "room_door_open 3", "team_inside within 3", "no_team_hurt within 2"] {
            assert!(Expect::parse(bad).is_err(), "{bad}");
        }
        let mut track = RoomTrack::default();
        let members = |ps: &[[f32; 3]]| ps.iter().enumerate().map(|(k, p)| (k + 1, *p, 100.0)).collect::<Vec<_>>();
        // No room order yet: nothing is in the room, nothing open
        track.update(None, &members(&[[0.0, 0.0, -300.0]]), &[]);
        let mut f = Facts { t: 1.0, members: vec![member(1.0), member(1.0), member(1.0)], ..Facts::default() };
        f.room = track.facts();
        assert!(!Expect::parse("room_door_open").unwrap().holds(&f));
        // The stack when the door begins to open: one on each side, none in front
        let stack = [[-110.0, 0.0, -40.0], [110.0, 0.0, -40.0], [200.0, 0.0, -40.0]];
        track.update(Some(door(true, false)), &members(&stack), &[]);
        f.room = track.facts();
        assert_eq!(f.room.stack, Some((1, 2, 0)));
        assert!(Expect::parse("stack_both_sides").unwrap().holds(&f));
        // A bang 400 in, the door open, all three in the room, one hurt
        let inside = [[0.0, 0.0, 200.0], [50.0, 0.0, 300.0], [-50.0, 0.0, 100.0]];
        track.update(Some(door(true, true)), &members(&inside), &[[0.0, 0.0, 400.0], [0.0, 0.0, 10.0]]);
        f.room = track.facts();
        assert!(Expect::parse("room_door_open").unwrap().holds(&f));
        assert!(Expect::parse("team_inside").unwrap().holds(&f));
        assert!(Expect::parse("bang_inside 300").unwrap().holds(&f));
        assert!(!Expect::parse("bang_inside 500").unwrap().holds(&f));
        assert!(Expect::parse("no_team_hurt").unwrap().holds(&f));
        track.update(Some(door(true, true)), &[(1, inside[0], 60.0), (2, inside[1], 100.0)], &[]);
        f.room = track.facts();
        assert!(!Expect::parse("no_team_hurt").unwrap().holds(&f));
        f.members.pop();
        assert!(Expect::parse("team_inside").unwrap().holds(&f), "two up, two inside");
        // A member standing in the doorway when it opens spoils the stack
        let mut track = RoomTrack::default();
        track.update(Some(door(true, false)), &members(&[[-110.0, 0.0, -40.0], [110.0, 0.0, -40.0], [0.0, 0.0, -60.0]]), &[]);
        assert_eq!(track.facts().stack, Some((1, 1, 1)));
    }

    fn facts(t: f32) -> Facts {
        Facts { t, order: "follow".to_string(), ..Facts::default() }
    }

    fn member(dist: f32) -> MemberFacts {
        MemberFacts { dist, speed: 0.0, crouched: false }
    }

    fn one(line: &str, steps: &[Facts]) -> Check {
        let mut t = Tracker::new(&[Expect::parse(line).unwrap()]);
        for f in steps {
            t.update(f);
        }
        t.lines().next().unwrap().1
    }

    #[test]
    fn every_line_of_the_set_is_read_and_written_back() {
        for line in ["team_within 400 after 6", "team_still", "team_crouched after 1.5", "members_alive 2", "no_stuck", "no_deaths", "no_gaps after 2",
            "order hold", "terrorists_down 1 within 10", "grenades_thrown 1 within 20", "terrorists_aware 2", "caption Team holds within 3"] {
            let e = Expect::parse(line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(Expect::parse(&e.text).unwrap(), e, "{line}");
        }
        assert_eq!(Expect::parse("order  HOLD").unwrap().text, "order hold");
        assert_eq!(Expect::parse("caption Team   holds").unwrap().kind, Kind::Caption("team holds".to_string()));
        assert_eq!(Expect::parse("team_within 400 after 6").unwrap().after, 6.0);
    }

    #[test]
    fn a_line_that_is_wrong_says_so() {
        for bad in ["", "nothing", "team_within", "team_within x", "team_within 0", "team_still 3", "order sideways", "order", "caption", "members_alive x",
            "no_stuck within 3", "team_within 400 after", "terrorists_down 1 within 2 after 5", "terrorists_down 1 within x"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn a_state_is_pending_until_its_time_then_follows_the_moment() {
        let near = |t| Facts { members: vec![member(200.0), member(300.0)], ..facts(t) };
        let far = |t| Facts { members: vec![member(200.0), member(900.0)], ..facts(t) };
        assert_eq!(one("team_within 400 after 6", &[far(1.0), far(5.9)]), Check::Pending);
        assert_eq!(one("team_within 400 after 6", &[far(6.0)]), Check::Fail);
        assert_eq!(one("team_within 400 after 6", &[far(6.0), near(7.0)]), Check::Pass);
        assert_eq!(one("team_within 400 after 6", &[near(7.0), far(8.0)]), Check::Fail, "a state is what it is now");
        // No one on the team is not "everyone is close"
        assert_eq!(one("team_within 400", &[facts(1.0)]), Check::Fail);
        assert_eq!(one("team_still", &[facts(1.0)]), Check::Fail);
        assert_eq!(one("team_within 400 after 6", &[facts(1.0)]), Check::Pending, "pending until its time, then fail");
    }

    #[test]
    fn crouched_and_still_look_at_every_member() {
        let all = |crouched: [bool; 2], speed: f32| Facts { members: crouched.iter().map(|c| MemberFacts { dist: 100.0, speed, crouched: *c }).collect(), ..facts(1.0) };
        assert_eq!(one("team_crouched", &[all([true, true], 0.0)]), Check::Pass);
        assert_eq!(one("team_crouched", &[all([true, false], 0.0)]), Check::Fail);
        assert_eq!(one("team_crouched", &[facts(1.0)]), Check::Fail, "no one is crouched when no one is there");
        assert_eq!(one("team_still", &[all([false, false], 2.0)]), Check::Pass);
        assert_eq!(one("team_still", &[all([false, false], 150.0)]), Check::Fail);
        assert_eq!(one("members_alive 2", &[all([false, false], 0.0)]), Check::Pass);
        assert_eq!(one("members_alive 3", &[all([false, false], 0.0)]), Check::Fail);
    }

    #[test]
    fn a_steady_line_fails_for_good_and_holds_otherwise() {
        let stuck = |t, n| Facts { stuck: n, ..facts(t) };
        assert_eq!(one("no_stuck", &[stuck(0.0, 0), stuck(5.0, 0)]), Check::Pass);
        assert_eq!(one("no_stuck", &[stuck(0.0, 0), stuck(5.0, 1), stuck(6.0, 1)]), Check::Fail);
        assert_eq!(one("no_stuck", &[stuck(5.0, 1), stuck(6.0, 0)]), Check::Fail, "an event does not un-happen");
        assert_eq!(one("no_stuck after 3", &[stuck(1.0, 1)]), Check::Pending);
        assert_eq!(one("no_deaths", &[Facts { deaths: 1, ..facts(2.0) }]), Check::Fail);
        assert_eq!(one("no_gaps", &[Facts { gaps: 1, ..facts(2.0) }]), Check::Fail);
    }

    #[test]
    fn a_reaching_line_is_met_for_good_or_fails_when_its_time_is_gone() {
        let down = |t, n| Facts { terrorists_down: n, ..facts(t) };
        assert_eq!(one("terrorists_down 1 within 10", &[down(1.0, 0), down(9.0, 1)]), Check::Pass);
        assert_eq!(one("terrorists_down 1 within 10", &[down(9.0, 1), down(11.0, 0)]), Check::Pass, "met for good");
        assert_eq!(one("terrorists_down 1 within 10", &[down(1.0, 0), down(10.5, 0)]), Check::Fail);
        assert_eq!(one("terrorists_down 1 within 10", &[down(1.0, 0), down(10.5, 1)]), Check::Fail, "too late");
        assert_eq!(one("terrorists_down 2", &[down(1.0, 1), down(50.0, 1)]), Check::Pending, "no time of its own: it waits");
        let threw = |t, n| Facts { grenades_thrown: n, terrorists_aware: n, ..facts(t) };
        assert_eq!(one("grenades_thrown 1 within 10", &[threw(1.0, 0), threw(4.0, 1)]), Check::Pass);
        assert_eq!(one("terrorists_aware 2 within 10", &[threw(1.0, 1), threw(11.0, 1)]), Check::Fail);
        let order = |t, o: &str| Facts { order: o.to_string(), ..facts(t) };
        assert_eq!(one("order hold", &[order(1.0, "follow")]), Check::Pending);
        assert_eq!(one("order hold", &[order(1.0, "follow"), order(2.0, "hold"), order(3.0, "follow")]), Check::Pass);
        let say = |t, c: &str| Facts { caption: c.to_string(), ..facts(t) };
        assert_eq!(one("caption team holds within 3", &[say(0.5, ""), say(1.0, "Team holds")]), Check::Pass);
        assert_eq!(one("caption team holds within 3", &[say(0.5, "Moving out"), say(3.5, "")]), Check::Fail);
        assert_eq!(one("order go after 2", &[order(1.0, "go")]), Check::Pending, "before its time it does not count");
        let voiced = |t, v: &[&str]| Facts { voices: v.iter().map(|s| s.to_string()).collect(), ..facts(t) };
        assert_eq!(one("voice tm_stat.wav tm_blue.wav", &[voiced(1.0, &["tm_stat.wav"])]), Check::Pending);
        assert_eq!(one("voice tm_stat tm_blue within 8", &[voiced(1.0, &["tm_stat.wav"]), voiced(4.0, &["tm_stat.wav", "tm_inpos.wav", "tm_blue.wav"])]), Check::Pass, "in order, others between");
        assert_eq!(one("voice tm_blue tm_stat", &[voiced(4.0, &["tm_stat.wav", "tm_blue.wav"])]), Check::Pending, "the wrong order does not count");
        assert_eq!(one("voice tm_roger/tm_ack/tm_chk within 4", &[voiced(2.0, &["tm_ack.wav"])]), Check::Pass, "any of the alternatives");
        assert!(Expect::parse("voice").is_err());
        let played = |t, v: &[&str]| Facts { music: v.iter().map(|s| s.to_string()).collect(), ..facts(t) };
        assert_eq!(one("music track31/track32/track33 within 5", &[played(1.0, &[]), played(3.0, &["track32.wav"])]), Check::Pass);
        assert_eq!(one("music track31/track33 within 5", &[played(1.0, &["track32.wav"]), played(6.0, &["track32.wav"])]), Check::Fail, "another sting is not either of the two");
        assert_eq!(one("music track31", &[played(1.0, &[])]), Check::Pending);
        assert_eq!(one("no_music", &[played(1.0, &[]), played(9.0, &[])]), Check::Pass);
        assert_eq!(one("no_music", &[played(1.0, &[]), played(9.0, &["track31.wav"])]), Check::Fail);
        assert!(Expect::parse("music").is_err());
    }

    #[test]
    fn the_behaviour_lines_are_read_and_written_back() {
        for line in ["grenade_visible 10 within 8", "grenade_visible 3", "player_hurt_by_frag within 6", "smoke_cloud after 3 within 9", "action_bar 3 within 6", "action_bar 3 0.9 within 6", "facing_ladder 25", "facing_ladder after 2", "drawn_every_frame after 1"] {
            let e = Expect::parse(line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(Expect::parse(&e.text).unwrap(), e, "{line}");
        }
        assert_eq!(Expect::parse("facing_ladder").unwrap().kind, Kind::FacingLadder(DEFAULT_LADDER_DEGREES));
        for bad in ["grenade_visible", "grenade_visible 0", "grenade_visible x", "player_hurt_by_frag 3", "smoke_cloud 1", "action_bar", "action_bar 0", "action_bar 21", "action_bar 3 1.5", "action_bar 3 0.5 1", "facing_ladder 0", "facing_ladder 200", "facing_ladder a b",
            "drawn_every_frame within 3", "facing_ladder 30 within 3"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        for line in ["waypoint 3 within 5", "hand gun2", "hand gadget after 2 within 6"] {
            let e = Expect::parse(line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(Expect::parse(&e.text).unwrap(), e, "{line}");
        }
        for bad in ["waypoint", "waypoint 0", "waypoint x", "hand", "hand knife", "hand gun1 gun2"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        assert_eq!(NAMES.len(), 40);
    }

    #[test]
    fn the_quick_menu_lines_read_what_it_showed_the_pause_and_the_leaving() {
        for line in ["menu none after 2", "menu_shown prompt within 5", "paused 1.5", "leaves --shell-return main_menu"] {
            let e = Expect::parse(line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(Expect::parse(&e.text).unwrap(), e, "{line}");
        }
        for bad in ["menu", "menu map", "paused", "paused 0", "leaves", "menu none within 3"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        let with = |t, now: &str, shown: &[&str], paused, leaves: &[&str]| Facts { menu: MenuFacts { now: now.into(), shown: shown.iter().map(|s| s.to_string()).collect(), paused, leaves: leaves.iter().map(|s| s.to_string()).collect() }, ..facts(t) };
        assert_eq!(one("menu_shown quick_menu", &[with(1.0, "none", &[], 0.0, &[]), with(2.0, "quick_menu", &["quick_menu"], 0.5, &[])]), Check::Pass);
        assert_eq!(one("paused 1", &[with(1.0, "quick_menu", &["quick_menu"], 0.5, &[])]), Check::Pending);
        assert_eq!(one("paused 1", &[with(1.0, "quick_menu", &["quick_menu"], 1.2, &[])]), Check::Pass);
        assert_eq!(one("menu none", &[with(3.0, "none", &["quick_menu"], 1.2, &[])]), Check::Pass);
        assert_eq!(one("leaves --shell-return main_menu", &[with(3.0, "none", &[], 0.0, &["--shell", "--shell-return", "main_menu"])]), Check::Pass);
        assert_eq!(one("leaves --shell-return main", &[with(3.0, "none", &[], 0.0, &["--shell", "--shell-return", "main_menu"])]), Check::Pending, "whole words");
    }

    #[test]
    fn a_count_to_reach_cannot_be_zero_and_the_mission_counts_are_exact() {
        for bad in ["terrorists_down 0", "hostages_out 0", "grenades_thrown 0", "terrorists_aware 0", "terrorists_down 0 within 5"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} is true of everything");
        }
        assert!(Expect::parse("members_alive 0").is_ok() && Expect::parse("terrorists_left 0").is_ok(), "exact counts may be 0");
        let at = |t, left, hostages| Facts { terrorists_left: left, hostages_total: hostages, ..facts(t) };
        assert_eq!(one("terrorists_left 12", &[at(1.0, 12, 2)]), Check::Pass);
        assert_eq!(one("terrorists_left 12", &[at(1.0, 11, 2)]), Check::Fail);
        assert_eq!(one("hostages_total 2", &[at(1.0, 12, 2)]), Check::Pass);
        assert_eq!(one("hostages_total 2", &[at(1.0, 12, 0)]), Check::Fail, "no mission rules, no hostages");
    }

    #[test]
    fn a_grenade_must_be_drawn_in_view_for_enough_frames_in_a_row() {
        let run = |t, n| Facts { grenade_run: n, ..facts(t) };
        assert_eq!(one("grenade_visible 10 within 8", &[run(1.0, 4), run(2.0, 9)]), Check::Pending);
        assert_eq!(one("grenade_visible 10 within 8", &[run(1.0, 4), run(2.0, 10)]), Check::Pass);
        assert_eq!(one("grenade_visible 10 within 8", &[run(1.0, 0), run(9.0, 3)]), Check::Fail, "never drawn in view for long enough");
    }

    #[test]
    fn frag_damage_needs_a_blast_and_health_gone() {
        let hurt = |t, blasts, before, after| Facts { blasts_on_player: blasts, hp_before: before, hp_after: after, ..facts(t) };
        assert_eq!(one("player_hurt_by_frag within 6", &[hurt(1.0, 0, 100.0, 100.0)]), Check::Pending);
        assert_eq!(one("player_hurt_by_frag within 6", &[hurt(1.0, 1, 100.0, 100.0)]), Check::Pending, "a blast that did no harm");
        assert_eq!(one("player_hurt_by_frag within 6", &[hurt(1.0, 0, 100.0, 60.0)]), Check::Pending, "hurt by something else");
        assert_eq!(one("player_hurt_by_frag within 6", &[hurt(3.0, 1, 100.0, 62.0)]), Check::Pass);
        assert_eq!(one("player_hurt_by_frag within 6", &[hurt(7.0, 0, 100.0, 100.0)]), Check::Fail);
    }

    #[test]
    fn a_smoke_cloud_line_is_met_when_one_is_in_the_air() {
        let smoke = |t, n| Facts { smoke_clouds: n, ..facts(t) };
        assert_eq!(one("smoke_cloud within 9", &[smoke(1.0, 0)]), Check::Pending);
        assert_eq!(one("smoke_cloud within 9", &[smoke(4.0, 1), smoke(5.0, 0)]), Check::Pass, "met for good");
        assert_eq!(one("smoke_cloud within 9", &[smoke(10.0, 0)]), Check::Fail);
    }

    #[test]
    fn the_ladder_and_draw_lines_wait_for_evidence_then_fail_for_good() {
        let climb = |t, frames, worst| Facts { ladder_frames: frames, ladder_worst: worst, ..facts(t) };
        assert_eq!(one("facing_ladder 30", &[climb(5.0, 0, 0.0)]), Check::Pending, "no one has climbed");
        assert_eq!(one("facing_ladder 30", &[climb(5.0, 40, 12.0)]), Check::Pass);
        assert_eq!(one("facing_ladder 30", &[climb(5.0, 40, 12.0), climb(6.0, 50, 95.0), climb(7.0, 60, 95.0)]), Check::Fail);
        assert_eq!(one("facing_ladder 30 after 3", &[climb(1.0, 40, 90.0)]), Check::Pending);
        let draws = |t, in_view, missed| Facts { in_view_frames: in_view, missed_draws: missed, ..facts(t) };
        assert_eq!(one("drawn_every_frame", &[draws(1.0, 0, 0)]), Check::Pending, "no one has been in view");
        assert_eq!(one("drawn_every_frame", &[draws(1.0, 30, 0), draws(2.0, 60, 0)]), Check::Pass);
        assert_eq!(one("drawn_every_frame", &[draws(1.0, 30, 0), draws(2.0, 31, 1), draws(3.0, 90, 1)]), Check::Fail);
    }

    #[test]
    fn the_tracker_keeps_every_line_and_says_when_the_scene_is_decided() {
        let lines: Vec<Expect> = ["team_within 400 after 6", "no_stuck", "terrorists_down 1 within 10"].iter().map(|l| Expect::parse(l).unwrap()).collect();
        let mut t = Tracker::new(&lines);
        assert_eq!(t.horizon(), 10.0);
        assert!(!t.settled(1.0));
        t.update(&Facts { terrorists_down: 1, ..facts(2.0) });
        assert!(!t.settled(2.0), "the state line is not at its time yet");
        t.update(&Facts { terrorists_down: 1, members: vec![member(100.0)], ..facts(7.0) });
        assert!(t.settled(7.0) && !t.failed());
        assert_eq!(t.summary(), "team_within 400 after 6=pass;no_stuck=pass;terrorists_down 1 within 10=pass");
        t.update(&Facts { stuck: 1, ..facts(8.0) });
        assert!(t.failed());
        assert!(Tracker::new(&[]).is_empty() && Tracker::new(&[]).settled(0.0));
    }

    #[test]
    fn a_team_action_line_is_met_when_that_team_shows_that_caption() {
        let at = |t: f32, n: u32, action: &str| Facts { teams: vec![TeamFacts { number: n, action: action.to_string(), step: String::new() }], ..facts(t) };
        assert_eq!(one("team_action 1 WAIT-A", &[at(1.0, 1, "wait-a")]), Check::Pass);
        assert_eq!(one("team_action 1 wait-a", &[at(1.0, 2, "wait-a"), at(2.0, 1, "assaulting")]), Check::Pending, "another team's, or another caption");
        assert_eq!(one("team_action 2 wait-a within 5", &[at(1.0, 2, "assaulting"), at(6.0, 2, "wait-a")]), Check::Fail);
        assert_eq!(one("team_action 1 assaulting after 3", &[at(1.0, 1, "assaulting"), at(4.0, 1, "assaulting")]), Check::Pass);
        assert_eq!(Expect::parse("team_action 1  Wait-A").unwrap().text, "team_action 1 wait-a");
        for bad in ["team_action", "team_action 1", "team_action x wait-a"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_action_bar_line_is_met_when_that_action_shows_filled_enough() {
        let bar = |t, a: Option<(u8, f32)>| Facts { action_bar: a, ..facts(t) };
        assert_eq!(one("action_bar 5 within 6", &[bar(1.0, None)]), Check::Pending);
        assert_eq!(one("action_bar 5 within 6", &[bar(1.0, Some((3, 0.5)))]), Check::Pending, "another action");
        assert_eq!(one("action_bar 5 within 6", &[bar(2.0, Some((5, 0.1))), bar(3.0, None)]), Check::Pass, "met for good");
        assert_eq!(one("action_bar 3 0.9 within 6", &[bar(1.0, Some((3, 0.5)))]), Check::Pending, "not filled enough yet");
        assert_eq!(one("action_bar 3 0.9 within 6", &[bar(1.0, Some((3, 0.5))), bar(2.0, Some((3, 0.92)))]), Check::Pass);
        assert_eq!(one("action_bar 5 within 6", &[bar(7.0, None)]), Check::Fail);
    }
}
