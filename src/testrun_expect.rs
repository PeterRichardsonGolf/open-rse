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
    /// How many panes of glass are broken
    pub panes_broken: usize,
    /// The caption on the player's screen, if one shows
    pub caption: String,
    /// The kill feed's lines on screen now
    pub feed: Vec<String>,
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
    /// The sound files bullet hits asked for in the scene (`C_BLMUD.WAV`), in order
    pub hit_sounds: Vec<String>,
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
    /// How far (metres, in a straight line) the nearest armed terrorist still up stands from the
    /// player, if there is one
    pub nearest_terrorist: Option<f32>,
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
    /// Where the player's feet are
    pub player_pos: [f32; 3],
    /// What the player holds: `gun1` or `gun2` (the first or the second gun), `grenade` or `gadget`
    pub hand: String,
    /// The in-game quick menu: what it shows now (`quick_menu`, `prompt`, `options`, `none`), what
    /// it has shown in the scene, the longest the game stood still under it (wall seconds), and the
    /// words the game would have started the shell with on leaving (`quit` for the program's end)
    pub menu: MenuFacts,
    /// Where each team's search stands, by the team's number: `searching`, `careful`, `swept`, `done`, `escort`,
    /// `stopped` or `none`
    pub search: Vec<(u32, &'static str)>,
    /// How many sectors of the mission's search are swept
    pub sectors_swept: usize,
    /// How many sectors two or more teams' searches are going to at once
    pub search_shared: usize,
    /// Each door of the level: its name (lower case), how far open it is (0 to 1) and whether it is locked
    pub doors: Vec<(String, f32, bool)>,
    /// How the mission's plan started each team, and where each of its operatives stood and looked
    /// as the game's first tick began, whether he is up now or not
    pub files: Vec<TeamFile>,
}

/// A team the mission's plan started: its start point and heading (256ths of a turn), and each of
/// its operatives as the game's first tick began
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TeamFile {
    pub number: u32,
    pub at: [f32; 3],
    pub heading: i32,
    /// (his place in the team's file, none for one the start could not put in it; his feet; his
    /// view's yaw)
    pub members: Vec<(Option<usize>, [f32; 3], f32)>,
}

/// How far across the floor from a place of the file an operative may stand for `team_file`, in
/// map units
pub const FILE_REACH: f32 = 15.0;

/// How far from the start's way an operative may face for `team_file`, in degrees
pub const FILE_FACING: f32 = 10.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuFacts {
    pub now: String,
    pub shown: Vec<String>,
    pub paused: f32,
    pub leaves: Vec<String>,
    /// The settings the scene's `setting` lines ask about, and their values now
    pub settings: Vec<(String, String)>,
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
    /// Where its feet are
    pub pos: [f32; 3],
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
    PanesBroken(usize),
    Caption(String),
    /// A line of the kill feed on screen has these words (lower case)
    Feed(String),
    /// No kill feed line has been on screen
    NoFeed,
    /// These voice files were started, in this order (not always one right after the other)
    Voices(Vec<String>),
    /// These music files were started, in this order (a `/` between names is any of them)
    Music(Vec<String>),
    /// No music file was started
    NoMusic,
    /// Bullet hits asked for these sound files, in this order (a `/` between names is any of them)
    HitSounds(Vec<String>),
    /// Team n's status caption is this (lower case)
    TeamAction(u32, String),
    /// The mission has exactly this many terrorists still up, and this many hostages
    TerroristsLeft(usize),
    /// Every terrorist still up stands at least this many metres from the player (and there is one)
    TerroristsClear(f32),
    HostagesTotal(usize),
    /// A grenade was drawn inside the view on this many frames in a row
    GrenadeVisible(u32),
    /// A frag blast took health off the player
    PlayerHurtByFrag,
    /// Something took health off the player
    PlayerHurt,
    /// The player's health has not run out
    PlayerUp,
    /// A smoke cloud is in the air
    SmokeCloud,
    /// The player's action bar shows this action (1 to 20), filled to at least this much (0 to 1)
    ActionBar(u8, f32),
    /// The HUD's waypoint was this point of the route (from 1)
    Waypoint(usize),
    /// A living member of the player's team has stood within this far (the last) of this point
    MemberNear([f32; 3], f32),
    /// The player has stood within this far (the last) of this point
    PlayerNear([f32; 3], f32),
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
    /// A shell card: the pop-up tip showing has these words (lower case), or `none` shows
    Tooltip(String),
    /// A shell card: a pop-up tip with these words (lower case) showed at some time in the card
    TooltipShown(String),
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
    /// A setting (a console variable) has this value now, as the console prints it (`0`, `1`)
    Setting(String, String),
    /// Team n's search stands so (`searching`, `careful`, `swept`, `done`, `escort`, `stopped`, `none`)
    Search(u32, String),
    /// This many sectors of the mission's search are swept, or more
    SectorsSwept(usize),
    /// No two teams' searches are going to the same sector
    SearchApart,
    /// The door of this name (lower case) is open
    DoorOpen(String),
    /// The door of this name (lower case) stands locked
    DoorLocked(String),
    /// Team n (the plan's number) started in file behind its start point and faced its heading
    /// (`stood_in_file`)
    TeamFile(u32),
}

/// Whether an expect line is a shell card's
pub fn shell_kind(kind: &Kind) -> bool {
    matches!(kind, Kind::Screen(_) | Kind::Focus(_) | Kind::Starts(_) | Kind::Tooltip(_) | Kind::TooltipShown(_))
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
pub const NAMES: [&str; 58] = ["team_file", "member_near", "player_near", "search", "sectors_swept", "search_apart", "door_open", "door_locked", "waypoint", "hand", "menu", "menu_shown", "paused", "leaves", "setting", "room_door_open", "team_inside", "bang_inside", "stack_both_sides", "no_team_hurt", "team_within", "team_still", "team_crouched", "members_alive", "no_stuck", "no_deaths", "no_gaps", "order", "terrorists_down", "mission", "hostages_out", "grenades_thrown", "terrorists_aware", "panes_broken", "caption", "feed", "no_feed", "team_action", "terrorists_left", "terrorists_clear", "hostages_total", "grenade_visible", "player_hurt_by_frag", "player_hurt", "player_up", "smoke_cloud", "action_bar", "facing_ladder", "drawn_every_frame", "screen", "focus", "starts", "tooltip", "tooltip_shown", "voice", "music", "no_music", "hit_sound"];

fn mode(kind: &Kind) -> Mode {
    match kind {
        Kind::TeamWithin(_) | Kind::TeamStill | Kind::TeamCrouched | Kind::MembersAlive(_) | Kind::TerroristsLeft(_) | Kind::TerroristsClear(_) | Kind::HostagesTotal(_) | Kind::Screen(_) | Kind::Focus(_) | Kind::Tooltip(_)
        | Kind::RoomDoorOpen | Kind::DoorLocked(_) | Kind::TeamInside | Kind::Menu(_) | Kind::Setting(..) | Kind::TeamFile(_) => Mode::State,
        Kind::SearchApart | Kind::NoMusic | Kind::NoStuck | Kind::NoDeaths | Kind::NoGaps | Kind::FacingLadder(_) | Kind::DrawnEveryFrame | Kind::NoTeamHurt | Kind::NoFeed | Kind::PlayerUp => Mode::Steady,
        Kind::Order(_) | Kind::TerroristsDown(_) | Kind::Mission(_) | Kind::HostagesOut(_) | Kind::GrenadesThrown(_) | Kind::TerroristsAware(_) | Kind::PanesBroken(_) | Kind::Caption(_) | Kind::Feed(_) | Kind::TeamAction(..) | Kind::Voices(_) | Kind::Music(_) | Kind::HitSounds(_)
        | Kind::GrenadeVisible(_) | Kind::PlayerHurtByFrag | Kind::PlayerHurt | Kind::SmokeCloud | Kind::ActionBar(..) | Kind::Waypoint(_) | Kind::MemberNear(..) | Kind::PlayerNear(..) | Kind::Hand(_) | Kind::Starts(_) | Kind::TooltipShown(_) | Kind::BangInside(_) | Kind::StackBothSides
        | Kind::MenuShown(_) | Kind::Paused(_) | Kind::Leaves(_) | Kind::Search(..) | Kind::SectorsSwept(_) | Kind::DoorOpen(_) => Mode::Reach,
    }
}

/// Whether a team stood in file behind its start point and faced its heading (`team_file`): each
/// operative, in the order of his place in the file, within `FILE_REACH` across the floor of a
/// place of the file table turned by the heading (`plan::file_point`) that is his own or a later
/// one (a place in another room is passed over) and after the one before him took, or of the start
/// point once the table is used up; and facing the heading within `FILE_FACING`. One the start
/// could not put in the file fails it, and so does a team with no one seen.
fn stood_in_file(t: &TeamFile) -> bool {
    if t.members.is_empty() || t.members.iter().any(|m| m.0.is_none()) {
        return false;
    }
    let yaw = crate::plan::heading_yaw(t.heading);
    let mut members: Vec<&(Option<usize>, [f32; 3], f32)> = t.members.iter().collect();
    members.sort_by_key(|m| m.0);
    let places = crate::plan::FILE_OFFSETS.len();
    let mut next = 0;
    for &&(place, feet, look) in &members {
        let off = (look - yaw).rem_euclid(360.0);
        if off.min(360.0 - off) > FILE_FACING {
            return false;
        }
        let across = |p: [f32; 3]| ((p[0] - feet[0]).powi(2) + (p[2] - feet[2]).powi(2)).sqrt();
        let from = place.unwrap_or(0).max(next);
        match (from..places).find(|&c| across(crate::plan::file_point(t.at, t.heading, c)) <= FILE_REACH) {
            Some(c) => next = c + 1,
            None if from >= places && across(t.at) <= FILE_REACH => {}
            None => return false,
        }
    }
    true
}

fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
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
            "terrorists_clear" => match args[..] {
                [m] => Kind::TerroristsClear(m.parse::<f32>().ok().filter(|m| m.is_finite() && *m > 0.0).ok_or("terrorists_clear is terrorists_clear <metres above 0>")?),
                _ => return Err("terrorists_clear is terrorists_clear <metres above 0>".to_string()),
            },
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
            "player_hurt" => none(&args).map(|_| Kind::PlayerHurt)?,
            "player_up" => none(&args).map(|_| Kind::PlayerUp)?,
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
            "member_near" | "player_near" => {
                let usage = format!("{name} is {name} x,y,z <radius above 0>");
                let [at, r] = args[..] else { return Err(usage) };
                let p: Vec<f32> = at.split(',').filter_map(|v| v.parse().ok().filter(|v: &f32| v.is_finite())).collect();
                let Some(r) = r.parse::<f32>().ok().filter(|r| r.is_finite() && *r > 0.0) else { return Err(usage) };
                if p.len() != 3 || at.split(',').count() != 3 {
                    return Err(usage);
                }
                if name == "member_near" { Kind::MemberNear([p[0], p[1], p[2]], r) } else { Kind::PlayerNear([p[0], p[1], p[2]], r) }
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
            "no_feed" => none(&args).map(|_| Kind::NoFeed)?,
            "bang_inside" => match args[..] {
                [d] => Kind::BangInside(d.parse::<f32>().ok().filter(|d| d.is_finite() && *d > 0.0).ok_or("bang_inside is bang_inside <units past the doorway, above 0>")?),
                _ => return Err("bang_inside is bang_inside <units past the doorway, above 0>".to_string()),
            },
            "terrorists_aware" => Kind::TerroristsAware(at_least_one(count("number")?, name)?),
            "panes_broken" => Kind::PanesBroken(at_least_one(count("number")?, name)?),
            "caption" if !args.is_empty() => Kind::Caption(args.join(" ").to_ascii_lowercase()),
            "caption" => return Err("caption is caption <words the caption has>".to_string()),
            "feed" if !args.is_empty() => Kind::Feed(args.join(" ").to_ascii_lowercase()),
            "feed" => return Err("feed is feed <words a line of the kill feed has>".to_string()),
            "screen" if args.len() == 1 => Kind::Screen(args[0].to_ascii_lowercase()),
            "screen" => return Err("screen is screen <main_menu|custom_mission|training|options|credits>".to_string()),
            "focus" if !args.is_empty() => Kind::Focus(args.join(" ").to_ascii_lowercase()),
            "focus" => return Err("focus is focus <the widget's text key or id>".to_string()),
            "tooltip" if !args.is_empty() => Kind::Tooltip(args.join(" ").to_ascii_lowercase()),
            "tooltip" => return Err("tooltip is tooltip <words the tip showing has, or none>".to_string()),
            "tooltip_shown" if !args.is_empty() => Kind::TooltipShown(args.join(" ").to_ascii_lowercase()),
            "tooltip_shown" => return Err("tooltip_shown is tooltip_shown <words a tip that showed in the card had>".to_string()),
            "voice" if !args.is_empty() => Kind::Voices(args.iter().map(|a| a.to_ascii_lowercase()).collect()),
            "voice" => return Err("voice is voice <file> [<file> ...]: the radio started these voice files (tm_stat.wav) in this order".to_string()),
            "music" if !args.is_empty() => Kind::Music(args.iter().map(|a| a.to_ascii_lowercase()).collect()),
            "music" => return Err("music is music <file> [<file> ...]: the music started these files (track31.wav) in this order; track31/track32 is either".to_string()),
            "no_music" => Kind::NoMusic,
            "hit_sound" if !args.is_empty() => Kind::HitSounds(args.iter().map(|a| a.to_ascii_lowercase()).collect()),
            "hit_sound" => return Err("hit_sound is hit_sound <file> [<file> ...]: bullet hits asked for these sound files (c_blmud.wav) in this order; c_blcon/c_blric1 is either".to_string()),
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
            "setting" => match args[..] {
                [n, v] => Kind::Setting(n.to_ascii_lowercase(), v.to_string()),
                _ => return Err("setting is setting <name> <value>".to_string()),
            },
            "search" => match args[..] {
                [n, state] if n.parse::<u32>().is_ok() && ["searching", "careful", "swept", "done", "escort", "stopped", "none"].contains(&state.to_ascii_lowercase().as_str()) => Kind::Search(n.parse().unwrap(), state.to_ascii_lowercase()),
                _ => return Err("search is search <team number> searching|careful|swept|done|escort|stopped|none".to_string()),
            },
            "sectors_swept" => Kind::SectorsSwept(at_least_one(count("number")?, name)?),
            "search_apart" => none(&args).map(|_| Kind::SearchApart)?,
            "door_open" | "door_locked" => match args[..] {
                [door] => if name == "door_open" { Kind::DoorOpen(door.to_ascii_lowercase()) } else { Kind::DoorLocked(door.to_ascii_lowercase()) },
                _ => return Err(format!("{name} is {name} <the door's name in the level, 106_door01>")),
            },
            "team_file" => match args[..] {
                [n] if n.parse::<u32>().is_ok() => Kind::TeamFile(n.parse().unwrap()),
                _ => return Err("team_file is team_file <team number>".to_string()),
            },
            _ => return Err(format!("{name} is not an expect line (they are {})", NAMES.join(", "))),
        };
        if within.is_some() && mode(&kind) != Mode::Reach {
            return Err(format!("{name} has no within: only order, search, sectors_swept, door_open, terrorists_down, mission, hostages_out, grenades_thrown, terrorists_aware, panes_broken, caption, feed, voice, music, hit_sound, team_action, grenade_visible, player_hurt_by_frag, player_hurt, smoke_cloud, action_bar, waypoint, member_near, player_near, hand, bang_inside and stack_both_sides do"));
        }
        if let Some(w) = within.filter(|w| *w < after) {
            return Err(format!("within {w} comes before after {after}"));
        }
        let mut text = name.to_string();
        if !args.is_empty() {
            text.push(' ');
            // An order's name and a caption's words are compared without regard to case
            text.push_str(&if matches!(kind, Kind::Order(_) | Kind::Mission(_) | Kind::Search(..) | Kind::DoorOpen(_) | Kind::DoorLocked(_) | Kind::Caption(_) | Kind::Feed(_) | Kind::TeamAction(..) | Kind::Voices(_) | Kind::Music(_) | Kind::HitSounds(_)) { args.join(" ").to_ascii_lowercase() } else { args.join(" ") });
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
            Kind::TerroristsClear(m) => f.nearest_terrorist.is_some_and(|d| d >= *m),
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
            Kind::PanesBroken(n) => f.panes_broken >= *n,
            Kind::GrenadeVisible(n) => f.grenade_run >= *n,
            Kind::PlayerHurtByFrag => f.blasts_on_player > 0 && f.hp_after < f.hp_before,
            Kind::PlayerHurt => f.hp_after < f.hp_before,
            Kind::PlayerUp => f.hp_after > 0.0,
            Kind::SmokeCloud => f.smoke_clouds > 0,
            Kind::ActionBar(id, min) => f.action_bar.is_some_and(|(a, fill)| a == *id && fill >= *min),
            Kind::Waypoint(n) => f.waypoint == Some(*n),
            Kind::MemberNear(at, r) => f.members.iter().any(|m| dist3(m.pos, *at) <= *r),
            Kind::PlayerNear(at, r) => dist3(f.player_pos, *at) <= *r,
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
            Kind::HitSounds(files) => {
                let mut asked = f.hit_sounds.iter().map(|v| v.to_ascii_lowercase());
                files.iter().all(|want| asked.any(|v| want.split('/').any(|w| w.trim_end_matches(".wav") == v.trim_end_matches(".wav"))))
            }
            Kind::Caption(words) => !f.caption.is_empty() && f.caption.to_ascii_lowercase().contains(words.as_str()),
            Kind::Feed(words) => f.feed.iter().any(|l| l.to_ascii_lowercase().contains(words.as_str())),
            Kind::NoFeed => f.feed.is_empty(),
            // The room lines: nothing to judge before a room order has a doorway
            Kind::RoomDoorOpen => f.room.known && f.room.door_open,
            Kind::TeamInside => f.room.known && !f.members.is_empty() && f.room.inside == f.members.len(),
            Kind::BangInside(d) => f.room.bang_depth.is_some_and(|b| b >= *d),
            Kind::StackBothSides => f.room.stack.is_some_and(|(minus, plus, front)| minus > 0 && plus > 0 && front == 0),
            Kind::NoTeamHurt => f.room.hurt == 0,
            // A shell card's lines are judged by the shell (shell_run.rs), not in a game
            Kind::Screen(_) | Kind::Focus(_) | Kind::Starts(_) | Kind::Tooltip(_) | Kind::TooltipShown(_) => false,
            Kind::Menu(m) => f.menu.now == *m,
            Kind::MenuShown(m) => f.menu.shown.contains(m),
            Kind::Paused(s) => f.menu.paused >= *s,
            Kind::Leaves(words) => has_args(&f.menu.leaves, words),
            Kind::Setting(n, v) => f.menu.settings.iter().any(|(sn, sv)| sn == n && sv == v),
            Kind::Search(n, state) => f.search.iter().any(|(t, s)| t == n && s == state),
            Kind::SectorsSwept(n) => f.sectors_swept >= *n,
            Kind::SearchApart => f.search_shared == 0,
            Kind::DoorOpen(name) => f.doors.iter().any(|(n, open, _)| n == name && *open >= 0.5),
            Kind::DoorLocked(name) => f.doors.iter().any(|(n, _, locked)| n == name && *locked),
            // A team the plan did not start, or one with no one up, does not pass
            Kind::TeamFile(n) => f.files.iter().any(|t| t.number == *n && stood_in_file(t)),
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
        MemberFacts { dist, speed: 0.0, crouched: false, pos: [0.0; 3] }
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
        let all = |crouched: [bool; 2], speed: f32| Facts { members: crouched.iter().map(|c| MemberFacts { dist: 100.0, speed, crouched: *c, pos: [0.0; 3] }).collect(), ..facts(1.0) };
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
        let broke = |t, n| Facts { panes_broken: n, ..facts(t) };
        assert_eq!(one("panes_broken 1 within 6", &[broke(1.0, 0), broke(2.0, 1)]), Check::Pass);
        assert_eq!(one("panes_broken 1 within 6", &[broke(1.0, 0), broke(7.0, 0)]), Check::Fail);
        let order = |t, o: &str| Facts { order: o.to_string(), ..facts(t) };
        assert_eq!(one("order hold", &[order(1.0, "follow")]), Check::Pending);
        assert_eq!(one("order hold", &[order(1.0, "follow"), order(2.0, "hold"), order(3.0, "follow")]), Check::Pass);
        let say = |t, c: &str| Facts { caption: c.to_string(), ..facts(t) };
        assert_eq!(one("caption team holds within 3", &[say(0.5, ""), say(1.0, "Team holds")]), Check::Pass);
        assert_eq!(one("caption team holds within 3", &[say(0.5, "Moving out"), say(3.5, "")]), Check::Fail);
        // The kill feed: any line on screen, without regard to case
        assert_eq!(Expect::parse("feed Shot  Santiago Arnavisca").unwrap().kind, Kind::Feed("shot santiago arnavisca".to_string()));
        assert!(Expect::parse("feed").is_err());
        let fed = |t, lines: &[&str]| Facts { feed: lines.iter().map(|l| l.to_string()).collect(), ..facts(t) };
        assert_eq!(one("feed shot santiago arnavisca within 3", &[fed(0.5, &[]), fed(1.0, &["A TERRORIST SHOT Santiago Arnavisca"])]), Check::Pass);
        assert_eq!(one("feed shot santiago arnavisca within 3", &[fed(1.0, &["A TERRORIST SHOT PLAYER 2"]), fed(3.5, &["A TERRORIST SHOT PLAYER 2"])]), Check::Fail);
        // No line at all: holds until one shows, then fails for good
        assert_eq!(Expect::parse("no_feed").unwrap().kind, Kind::NoFeed);
        assert!(Expect::parse("no_feed x").is_err());
        assert_eq!(one("no_feed", &[fed(0.5, &[]), fed(1.0, &[])]), Check::Pass);
        assert_eq!(one("no_feed", &[fed(0.5, &[]), fed(1.0, &["A TERRORIST SHOT Timothy Hanley"]), fed(8.0, &[])]), Check::Fail);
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
    fn hit_sound_lines_follow_the_files_bullet_hits_asked_for() {
        let hits = |t, v: &[&str]| Facts { hit_sounds: v.iter().map(|s| s.to_string()).collect(), ..facts(t) };
        assert_eq!(one("hit_sound c_blmud", &[hits(1.0, &["C_BLWOD.WAV"])]), Check::Pending);
        assert_eq!(one("hit_sound c_blmud.wav c_blwod within 6", &[hits(2.0, &["C_BLMUD.WAV", "C_BLEAR.WAV", "C_BLWOD.WAV"])]), Check::Pass, "in order, others between, any case");
        assert_eq!(one("hit_sound c_blcon/c_blric1/c_blric2", &[hits(1.0, &["C_BLRIC2.WAV"])]), Check::Pass, "any of the alternatives");
        assert_eq!(one("hit_sound c_blwod c_blmud", &[hits(4.0, &["C_BLMUD.WAV", "C_BLWOD.WAV"])]), Check::Pending, "the wrong order does not count");
        assert!(Expect::parse("hit_sound").is_err());
        let e = Expect::parse("hit_sound C_BLMTTK/C_BLRIC1 within 5").unwrap();
        assert_eq!(Expect::parse(&e.text).unwrap(), e, "written back as read");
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
        let at = |p: [f32; 3]| Facts { members: vec![MemberFacts { dist: 100.0, speed: 0.0, crouched: false, pos: p }], player_pos: p, ..facts(1.0) };
        assert!(Expect::parse("member_near 100,200,300 50 within 100").unwrap().holds(&at([110.0, 200.0, 310.0])));
        assert!(!Expect::parse("member_near 100,200,300 50").unwrap().holds(&at([100.0, 280.0, 300.0])));
        assert!(Expect::parse("player_near 100,200,300 50 after 3 within 100").unwrap().holds(&at([110.0, 200.0, 310.0])));
        assert!(!Expect::parse("player_near 100,200,300 50").unwrap().holds(&at([100.0, 280.0, 300.0])));
        for bad in ["member_near", "member_near 1,2 5", "member_near 1,2,3 0", "member_near 1,2,3,4 5", "member_near a,b,c 5", "player_near", "player_near 1,2,3", "player_near 1,2,3 -4"] {
            assert!(Expect::parse(bad).is_err(), "{bad}");
        }
        for bad in ["waypoint", "waypoint 0", "waypoint x", "hand", "hand knife", "hand gun1 gun2"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        assert_eq!(NAMES.len(), 58);
    }

    #[test]
    fn the_team_file_line_holds_for_a_team_in_file_behind_its_start_facing_its_heading() {
        let e = Expect::parse("team_file 2 after 1").unwrap();
        assert_eq!((e.kind.clone(), e.after), (Kind::TeamFile(2), 1.0));
        assert_eq!(Expect::parse(&e.text).unwrap(), e);
        assert!(NAMES.contains(&"team_file"));
        for bad in ["team_file", "team_file x", "team_file 1 2", "team_file -1", "team_file 1 within 3"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        // Team 2 starts at (100, 200), and its members stood so as the first tick began (their
        // feet on the floor, 30 under the point)
        let at = [100.0, 30.0, 200.0];
        let team = |heading: i32, members: Vec<(Option<usize>, [f32; 3], f32)>| Facts { files: vec![
            TeamFile { number: 1, at: [0.0; 3], heading: 0, members: vec![(Some(0), [500.0, 0.0, 0.0], 0.0)] },
            TeamFile { number: 2, at, heading, members },
        ], ..facts(1.0) };
        let judge = |f: Facts| one("team_file 2", &[f]);
        // In file along -z behind the point, facing +z, within 15 and 10 degrees
        assert_eq!(judge(team(0, vec![(Some(0), [100.0, 0.0, 200.0], 0.0), (Some(1), [104.0, 0.0, 128.0], 359.0)])), Check::Pass);
        // A place passed over (another room): the third takes the table's fifth, (-80, -80)
        assert_eq!(judge(team(0, vec![(Some(0), [100.0, 0.0, 200.0], 0.0), (Some(1), [100.0, 0.0, 120.0], 0.0), (Some(2), [20.0, 0.0, 120.0], 0.0)])), Check::Pass);
        // Side by side across the point, as the old start has them: not a file
        assert_eq!(judge(team(0, vec![(Some(0), [65.0, 0.0, 200.0], 0.0), (Some(1), [135.0, 0.0, 200.0], 0.0)])), Check::Fail);
        // Two on one place, and one ahead of the point
        assert_eq!(judge(team(0, vec![(Some(0), [100.0, 0.0, 200.0], 0.0), (Some(1), [100.0, 0.0, 200.0], 0.0)])), Check::Fail);
        assert_eq!(judge(team(0, vec![(Some(0), [100.0, 0.0, 200.0], 0.0), (Some(1), [100.0, 0.0, 280.0], 0.0)])), Check::Fail);
        // 16 off a place
        assert_eq!(judge(team(0, vec![(Some(0), [100.0, 0.0, 200.0], 0.0), (Some(1), [100.0, 0.0, 136.0], 0.0)])), Check::Fail);
        // Heading 64: the file turns to -x and all face +x (yaw 270); the file left along -z fails
        assert_eq!(judge(team(64, vec![(Some(0), [100.0, 0.0, 200.0], 270.0), (Some(1), [20.0, 0.0, 200.0], 270.0)])), Check::Pass);
        assert_eq!(judge(team(64, vec![(Some(0), [100.0, 0.0, 200.0], 270.0), (Some(1), [100.0, 0.0, 40.0], 270.0)])), Check::Fail);
        assert_eq!(judge(team(64, vec![(Some(0), [100.0, 0.0, 200.0], 0.0), (Some(1), [20.0, 0.0, 200.0], 0.0)])), Check::Fail, "facing +z, not the heading");
        // Facing 11 degrees off; one the start could not put in the file
        assert_eq!(judge(team(0, vec![(Some(0), [100.0, 0.0, 200.0], 0.0), (Some(1), [100.0, 0.0, 120.0], 11.0)])), Check::Fail);
        assert_eq!(judge(team(0, vec![(Some(0), [100.0, 0.0, 200.0], 0.0), (None, [100.0, 0.0, 120.0], 0.0)])), Check::Fail);
        // Team 1 stood away from its point; there is no team 3; nothing seen yet
        assert_eq!(one("team_file 1", &[team(0, Vec::new())]), Check::Fail);
        assert_eq!(one("team_file 3", &[team(0, Vec::new())]), Check::Fail);
        assert_eq!(judge(team(0, Vec::new())), Check::Fail);
        assert_eq!(one("team_file 2 after 3", &[team(0, Vec::new())]), Check::Pending);
    }

    #[test]
    fn a_setting_line_reads_the_settings_value_now() {
        let e = Expect::parse("setting start_prompt 0").unwrap();
        assert_eq!(e.kind, Kind::Setting("start_prompt".into(), "0".into()));
        for bad in ["setting", "setting start_prompt", "setting a b c"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        let with = |t, v: &str| Facts { menu: MenuFacts { settings: vec![("start_prompt".into(), v.into())], ..MenuFacts::default() }, ..facts(t) };
        assert_eq!(one("setting start_prompt 0", &[with(1.0, "1")]), Check::Fail);
        assert_eq!(one("setting start_prompt 0", &[with(1.0, "1"), with(2.0, "0")]), Check::Pass);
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
        let with = |t, now: &str, shown: &[&str], paused, leaves: &[&str]| Facts { menu: MenuFacts { now: now.into(), shown: shown.iter().map(|s| s.to_string()).collect(), paused, leaves: leaves.iter().map(|s| s.to_string()).collect(), settings: Vec::new() }, ..facts(t) };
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
    fn the_search_line_is_read_and_holds_when_the_team_stands_so() {
        for line in ["search 1 searching within 2", "search 2 careful", "search 1 swept within 90", "search 1 stopped after 11", "search 1 none after 9", "search 0 done within 200", "search 1 escort"] {
            let e = Expect::parse(line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(Expect::parse(&e.text).unwrap(), e, "{line}");
        }
        assert_eq!(Expect::parse("search 1 SWEPT").unwrap().kind, Kind::Search(1, "swept".to_string()));
        for bad in ["search", "search 1", "search one swept", "search 1 lost", "search 1 swept extra", "search 1 swept within 2 after 5"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        let at = |t, state| Facts { search: vec![(0, "none"), (1, state)], ..facts(t) };
        assert_eq!(one("search 1 searching within 2", &[at(1.0, "none"), at(1.5, "searching")]), Check::Pass);
        assert_eq!(one("search 1 searching within 2", &[at(1.0, "none"), at(2.5, "none")]), Check::Fail);
        assert_eq!(one("search 1 stopped after 11", &[at(10.0, "stopped")]), Check::Pending, "not before its time");
        assert_eq!(one("search 1 stopped after 11", &[at(10.0, "stopped"), at(11.0, "stopped")]), Check::Pass);
        assert_eq!(one("search 1 none after 9", &[at(9.5, "searching")]), Check::Pending);
        assert_eq!(one("search 0 swept", &[at(9.5, "swept")]), Check::Pending, "another team's state is not this team's");
        assert_eq!(one("search 1 done within 20", &[at(1.0, "searching"), at(12.0, "done")]), Check::Pass);
        assert_eq!(one("search 1 escort within 20", &[at(1.0, "searching"), at(12.0, "done")]), Check::Pending);
    }

    #[test]
    fn sectors_swept_is_a_count_to_reach() {
        for bad in ["sectors_swept", "sectors_swept 0", "sectors_swept x", "sectors_swept 4 5"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        let swept = |t, n| Facts { sectors_swept: n, ..facts(t) };
        assert_eq!(one("sectors_swept 4 within 80", &[swept(10.0, 3), swept(20.0, 4)]), Check::Pass);
        assert_eq!(one("sectors_swept 4 within 80", &[swept(10.0, 3), swept(81.0, 3)]), Check::Fail);
        assert_eq!(one("sectors_swept 4 within 80", &[swept(10.0, 3)]), Check::Pending);
    }

    #[test]
    fn search_apart_holds_until_two_teams_go_to_one_sector() {
        for bad in ["search_apart 1", "search_apart within 5"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        assert!(Expect::parse("search_apart after 3").is_ok());
        let shared = |t, n| Facts { search_shared: n, ..facts(t) };
        assert_eq!(one("search_apart", &[shared(1.0, 0), shared(50.0, 0)]), Check::Pass);
        assert_eq!(one("search_apart", &[shared(1.0, 0), shared(5.0, 1), shared(6.0, 0)]), Check::Fail, "once is for good");
        assert_eq!(one("search_apart after 3", &[shared(1.0, 1), shared(4.0, 0)]), Check::Pass, "not before its time");
    }

    #[test]
    fn the_door_lines_name_a_door_and_hold_by_its_state() {
        for line in ["door_open 106_door01 within 30", "door_locked 106_door01", "door_open 106_DOOR01 after 2"] {
            let e = Expect::parse(line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(Expect::parse(&e.text).unwrap(), e, "{line}");
        }
        assert_eq!(Expect::parse("door_open 106_DOOR01").unwrap().kind, Kind::DoorOpen("106_door01".to_string()));
        for bad in ["door_open", "door_locked", "door_open a b", "door_locked 106_door01 within 3"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
        let doors = |t, open: f32, locked| Facts { doors: vec![("106_door02".to_string(), 1.0, false), ("106_door01".to_string(), open, locked)], ..facts(t) };
        assert_eq!(one("door_open 106_door01 within 30", &[doors(1.0, 0.0, false), doors(5.0, 0.6, false)]), Check::Pass);
        assert_eq!(one("door_open 106_door01 within 30", &[doors(1.0, 0.0, false), doors(31.0, 0.1, false)]), Check::Fail);
        assert_eq!(one("door_open 106_door01 within 30", &[doors(1.0, 0.4, false)]), Check::Pending, "another door's opening is not this one's");
        assert_eq!(one("door_locked 106_door01", &[doors(1.0, 0.0, true)]), Check::Pass);
        assert_eq!(one("door_locked 106_door01", &[doors(1.0, 0.0, true), doors(2.0, 1.0, false)]), Check::Fail, "a state line fails when it stops holding");
        assert_eq!(one("door_locked 106_door03", &[doors(1.0, 0.0, true)]), Check::Fail, "no such door is not locked");
    }

    #[test]
    fn terrorists_clear_needs_every_terrorist_that_far_from_the_player() {
        let near = |t, d| Facts { nearest_terrorist: d, ..facts(t) };
        assert_eq!(one("terrorists_clear 20", &[near(1.0, Some(20.5))]), Check::Pass);
        assert_eq!(one("terrorists_clear 20", &[near(1.0, Some(19.9))]), Check::Fail);
        assert_eq!(one("terrorists_clear 20", &[near(1.0, None)]), Check::Fail, "no terrorist is no proof");
        for bad in ["terrorists_clear", "terrorists_clear 0", "terrorists_clear far", "terrorists_clear 20 within 3"] {
            assert!(Expect::parse(bad).is_err(), "{bad:?} should not parse");
        }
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
        // Hurt by anything: a bullet as well as a blast
        assert_eq!(one("player_hurt within 6", &[hurt(1.0, 0, 100.0, 100.0)]), Check::Pending);
        assert_eq!(one("player_hurt within 6", &[hurt(2.0, 0, 100.0, 80.0)]), Check::Pass);
        assert_eq!(one("player_hurt within 6", &[hurt(7.0, 0, 100.0, 100.0)]), Check::Fail);
        assert!(Expect::parse("player_hurt 3").is_err());
        // Up: passes while the health has not run out, and fails for good once it has
        assert_eq!(one("player_up", &[hurt(1.0, 0, 100.0, 60.0), hurt(5.0, 0, 100.0, 20.0)]), Check::Pass);
        assert_eq!(one("player_up", &[hurt(1.0, 0, 100.0, 60.0), hurt(3.0, 0, 100.0, 0.0), hurt(5.0, 0, 100.0, 0.0)]), Check::Fail);
        assert!(Expect::parse("player_up within 4").is_err());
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
