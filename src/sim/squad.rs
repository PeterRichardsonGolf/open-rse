//! The player's teammates in a single-player mission: operators who follow the player in single
//! file, fight the terrorists they see, and take a few orders (hold or move on, fall in, go to
//! the point the player looks at).
//!
//! They are ordinary players of the game, added with `Sim::add_player`, so the terrorists see
//! and shoot them as they do the player, and what they kill counts toward the mission. The
//! squad gives each one the `Input` its keys would have made, once a tick, and the game does the
//! rest. Aiming and firing are the bot's (`net::bot`), and finding the way is its navigator's
//! (`net::tactics`).

use std::rc::Rc;

use crate::actor::Sex;
use crate::collision::Player;
use crate::voice::{self, Line};
use crate::net::bot::{Bot, CHEST, Skill, angle_between, horizontal, length, sub, yaw_of};
use crate::net::client::{Frame, Seen};
use crate::ladder::End;
use crate::net::tactics::{LadderMove, Navigation, Navigator, Reason};
use crate::sim::area_path;
use crate::sim::terrorist::kneels;
use crate::gesture::TapKind;
use crate::telemetry::{AiEvent, GAP_AT};
use crate::eventlog::Actor;
use crate::sim::fightlog::FightEvent;
use crate::sim::{Event, HIT_RADIUS, Input, MAX_PLAYERS, PlayerState, Sim, TICK, dequantize, movement};
use crate::sim::tactical::cover::{CoverMap, COVER_RAYS_PER_TICK};
use crate::sim::tactical::planner::{Lines, Planner, LINE_RAYS_PER_TICK};
use crate::sim::tactical::sightings::{Sense, Sensed, SightingStore, StoreEvent};
use crate::sim::tactical::{Tactical, TacticalState};
use crate::plan::{RoeMode, RoeSpeed};

pub mod team;
pub mod search;
mod houses;
mod danger;
mod roads;
mod search_run;
pub use search_run::TeamSpy;
#[cfg(test)]
pub(super) use search_run::terrorist_up;
mod late;
mod elite;
pub(super) mod follow;

pub use elite::{Crossing, ELITE_SCAN_EVERY, EntryCensus, RAINBOW_AI_NAMES, RainbowAi, Switches, TeamSettings, elite_sight_factor};
pub use search::SearchScope;

type V3 = [f32; 3];

/// How far a man's goal may move before his way round a vehicle is found afresh
const NEW_GOAL: f32 = 300.0;
/// Single file: how far behind the one ahead of it a member keeps, how far it may be before it
/// moves up, and how far before it runs (a walk or a run to match the one ahead until then)
pub(super) const GAP: f32 = 100.0;
const WAIT_WITHIN: f32 = GAP + 35.0;
const RUN_BEYOND: f32 = 2.0 * GAP;
/// An AI leader waits for a follower this far behind it. The player never does.
const STRAGGLER: f32 = 3.0 * GAP;
/// How long the one a member follows must have stood still before it crouches
const CROUCH_AFTER: f32 = 6.0;
/// A member that sees a terrorist fights where it stands unless it is farther than this from
/// the one it follows
const LEASH: f32 = 6.0 * GAP;
/// Where a member backs up, as a rear guard does, and where it turns round to run
const BACK_ENTER: f32 = 1.5 * GAP;
const BACK_EXIT: f32 = 2.2 * GAP;
/// How close to a point sent to counts as there
const POINT_ARRIVE: f32 = 70.0;
/// Ours, with `Sim::smooth_turns`: the time (s) a member's walking heading takes to close most of a
/// jump of its route's, how long (s) the last way is kept while the planner is paused, and how far
/// (degrees) off its heading a member may be and still walk while it turns
const SMOOTH_TAU: f32 = 0.25;
const WAY_KEPT: f32 = 1.2;
const WALK_TURN: f32 = 90.0;
/// Ours, with `Sim::walk_by_route`: how far (degrees) off its route's own heading (not the eased one, which lags
/// it) a member may be and still walk, so that it does not circle a point it cannot turn to in time
const WALK_BY_ROUTE_TURN: f32 = 60.0;
/// Whether a member facing `facing` walks on toward `want`, the heading its route gives it (eased with
/// `smooth_turns`): when it walks by its route's own heading `raw` it must be within `WALK_BY_ROUTE_TURN`
/// of that, else within `WALK_TURN` (smooth) or 50 degrees of `want`
fn walks_toward(facing: f32, want: f32, raw: Option<f32>, smooth: bool) -> bool {
    match raw {
        Some(raw) => angle_between(facing, raw).abs() < WALK_BY_ROUTE_TURN,
        None => angle_between(facing, want).abs() < if smooth { WALK_TURN } else { 50.0 },
    }
}

/// Ours: how much further off than its waiting distance the one a follower stands near must be
/// before it walks again (`Sim::steady_follow`), so that one walking on at its own speed is
/// followed without a stop and start every tick or two
pub(super) const FOLLOW_RESUME: f32 = 40.0;
/// A new route to the one it follows is asked for when that one has moved this far
const PURSUIT_MOVED: f32 = 100.0;
/// A member moves up to the one ahead without walking round it, no matter how fast it turns
const TURN: f32 = 270.0;

/// Stuck: a second with less than `STUCK_MOVED` of progress counts. After `STUCK_AFTER` of them,
/// more than `STUCK_FAR` from the one it follows, it asks for its route again, up to `RETRIES`
/// times, and then is put somewhere behind or beside that one if the player cannot see it.
/// How near to facing a ladder a member is before it presses use (degrees), and how often it may
const LADDER_FACE: f32 = 12.0;
const LADDER_PRESS: f32 = 1.0;

const STUCK_MOVED: f32 = 20.0;
const STUCK_AFTER: u32 = 5;
const STUCK_FAR: f32 = 300.0;
const RETRIES: u32 = 3;

/// What a member sees of the terrorists: how far, and how far to each side of where it looks
/// (degrees). A member shot in the last `RETURN_FIRE` seconds sees all round.
pub const SIGHT: f32 = 3500.0;
pub const FIELD: f32 = 140.0;
/// A member's gun: how fast its aim climbs while the trigger is held (degrees a second), and the
/// rate it settles at once let go. It never throws a grenade of its own (the team's steps do), so
/// the least time between two is past any game.
pub const RECOIL_CLIMB: f32 = 2.0;
pub const RECOIL_RECOVER: f32 = 10.0;
pub const NO_GRENADES: f32 = 1e9;
const RETURN_FIRE: f32 = 8.0;
/// Every how many ticks a member looks round for terrorists (every other one while it has a target)
pub const SCAN_EVERY: u64 = 4;
/// How long it goes on aiming at the last place it saw its target
const LOSE_AFTER: f32 = 0.5;
/// A member fires only when the spread of its shots, across at the target, is at most this
/// wide (units), and re-checks it for each shot
const FIRE_SPREAD: f32 = 10.0;
/// Rounds in a burst of a gun that is set to fire on, and the rest between bursts
const BURST_ROUNDS: u32 = 3;
const BURST_REST: f32 = 0.35;
/// How near the line of fire a friend may stand before it holds its fire
const FRIEND_RADIUS: f32 = 45.0;

/// A member stepping aside for a clear shot that has not come this far in `ASIDE_STOPPED` seconds is stopped by something
const ASIDE_ON: f32 = 10.0;
const ASIDE_STOPPED: f32 = 0.5;
/// How far it hears a shot, and how long it faces one
const HEARING: f32 = 3000.0;
const LISTEN_FOR: f32 = 2.0;
/// How long a caption stays on the screen
pub const CAPTION: f32 = 1.6;

/// Where a point looked at may be: how far above and below the player's feet, and how far the
/// look reaches. The rest are the steps off a wall (as far as the first, the second, behind it
/// by one and a half times the first, and the third), how far down to look for floor, and how
/// near the grid a point is left alone, or moved to the grid, at most.
const GO_ABOVE: f32 = 500.0;
/// How far above the player a point may be when the level has a grid, whose routes then decide: up a
/// flight of stairs or a ladder
const GO_ABOVE_ROUTED: f32 = 1500.0;
const GO_BELOW: f32 = 1000.0;
const GO_REACH: f32 = 12000.0;
const GO_STEPS: [f32; 3] = [120.0, 260.0, 600.0];
const GO_DROP: f32 = 1000.0;
const GO_ON_GRID: f32 = 700.0;
const GO_SNAP: f32 = 2400.0;
/// Surfaces at least this level count as floor
const FLOOR_NORMAL: f32 = 0.7;

/// An order to the squad
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Stop where they are, or if they were holding, move on
    Hold,
    /// Fall in on the player
    Regroup,
    /// The first goes to the floor point the player looks at and holds there, and the rest follow it
    Go,
    /// The player takes over the next living member of the team
    Next,
    /// What the player's crosshair is on decides: a teammate is selected, a door is stacked up
    /// at, a floor point is gone to, and nothing makes the team fall in
    Smart,
    /// Fall in on the player (as `Regroup`; the smart command's word for it)
    FallIn,
    /// Select the teammate the crosshair is on, or let him go if he is selected
    Select,
    /// The room orders: the team's leader gets a step of the plan's own kind at the head of its
    /// queue, aimed at what the crosshair is on (see `team`)
    TeamFlash,
    TeamFrag,
    TeamBreach,
    TeamSnipe,
    /// A post taken where the leader stands, covering what he sees along the way the player looks
    /// (the `snipe_anywhere` setting; ours)
    TeamSnipeHere,
    TeamCover,
    TeamDefend,
    /// The ACTIONS orders on a mission object, by its type (1 Deactivate Security .. 7 Disarm Gun): the
    /// team's leader, or in the player's own team its second man, goes and works it
    TeamObject(u8),
    /// Whether the team keeps to the player or runs its plan
    TeamFollow,
    /// The original's observer mode: the player's team goes on under the AI while the view watches;
    /// again, the player takes the leader of the team watched
    Observe,
    /// Cycle the team's mode (assault, infiltrate, recon, escort) and its speed (blitz, normal, cautious)
    TeamRoe,
    TeamSpeed,
    /// Set the team's mode, or its speed, to this one (the orders page's buttons)
    TeamSetMode(RoeMode),
    TeamSetSpeed(RoeSpeed),
    /// Give go code Alpha, Bravo, Charlie or Delta (0 to 3)
    GoCode(u8),
    /// Take over the leader of the previous or next team
    TeamPrev,
    TeamNext,
    /// Report what each team is doing
    TeamStatus,
    /// Flip hold control and sniper control: the flags the original's order bar has (see `Squad`)
    TeamHoldControl,
    TeamSniperControl,
    /// Skip the waypoint being gone to: a team that runs its plan gives up the point and its
    /// steps and goes to the next; for one that follows the player, its plan goes on
    TeamSkip,
    /// The team sweeps the rooms joined by open doorways, the first member leading, and says so when
    /// no room is left; the careful kind is the same for now; stop holds where they stand
    TeamSearch,
    TeamSearchCareful,
    TeamSearchStop,
    /// Search (carefully when true) or stop searching, for a team named by its colour, the teams the
    /// player is not in, or every team (`SearchScope`; the plain ones above are the player's own team's)
    TeamsSearch(SearchScope, bool),
    TeamsSearchStop(SearchScope),
}

/// Whether the mission has an object of each type, 1 to 7 (the ACTIONS orders on them)
pub fn object_types(sim: &Sim) -> [bool; 7] {
    let has = |kind: &str| sim.mission_objects && sim.gadgets.objects.iter().any(|o| !o.wear.gone && o.mso_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(kind)));
    team::OBJECT_TYPES.map(has)
}

/// The mission action orders' names and console lines, by the object's type less one
const OBJECT_NAMES: [&str; 7] = ["teamdeactivate", "teamdownload", "teamcamera", "teamexplosives", "teambug", "teamdisarmbomb", "teamdisarmgun"];
const OBJECT_LINES: [&str; 7] = ["team deactivate", "team download", "team camera", "team explosives", "team bug", "team disarmbomb", "team disarmgun"];

/// The names and console lines of the orders that set the mode or the speed
const SET_MODE_NAMES: [&str; 4] = ["teamassault", "teaminfiltrate", "teamrecon", "teamescort"];
const SET_MODE_LINES: [&str; 4] = ["team assault", "team infiltrate", "team recon", "team escort"];
const SET_SPEED_NAMES: [&str; 3] = ["teamblitz", "teamnormal", "teamcautious"];
const SET_SPEED_LINES: [&str; 3] = ["team blitz", "team normal", "team cautious"];

fn mode_at(mode: RoeMode) -> usize {
    match mode {
        RoeMode::Engage => 0,
        RoeMode::SilentEngage => 1,
        RoeMode::Recon => 2,
        RoeMode::Escort => 3,
    }
}

fn speed_at(speed: RoeSpeed) -> usize {
    match speed {
        RoeSpeed::Blitz => 0,
        RoeSpeed::Normal => 1,
        RoeSpeed::Cautious => 2,
    }
}

fn object_at(n: u8) -> usize {
    usize::from(n.clamp(1, 7)) - 1
}

/// The search orders' names, by scope (`SearchScope::index`): search, search carefully, stop
const SEARCH_NAMES: [[&str; 6]; 3] = [
    ["teamsearchblue", "teamsearchred", "teamsearchgreen", "teamsearchgold", "teamsearchothers", "teamsearchall"],
    ["teamsearchcarefulblue", "teamsearchcarefulred", "teamsearchcarefulgreen", "teamsearchcarefulgold", "teamsearchcarefulothers", "teamsearchcarefulall"],
    ["teamsearchstopblue", "teamsearchstopred", "teamsearchstopgreen", "teamsearchstopgold", "teamsearchstopothers", "teamsearchstopall"],
];

/// ... and their console lines
const SEARCH_LINES: [[&str; 6]; 3] = [
    ["team search blue", "team search red", "team search green", "team search gold", "team search others", "team search all"],
    ["team searchcareful blue", "team searchcareful red", "team searchcareful green", "team searchcareful gold", "team searchcareful others", "team searchcareful all"],
    ["team searchstop blue", "team searchstop red", "team searchstop green", "team searchstop gold", "team searchstop others", "team searchstop all"],
];

impl Command {
    pub fn from_name(name: &str) -> Option<Command> {
        match name.to_ascii_lowercase().as_str() {
            "hold" => Some(Command::Hold),
            "regroup" => Some(Command::Regroup),
            "go" => Some(Command::Go),
            "next" => Some(Command::Next),
            "smart" => Some(Command::Smart),
            "fallin" => Some(Command::FallIn),
            "select" => Some(Command::Select),
            other => Command::of_team(other),
        }
    }

    /// The team commands by the word after `team` on the console (`hold` is the squad's own)
    pub fn of_team(word: &str) -> Option<Command> {
        match word.to_ascii_lowercase().as_str() {
            "hold" => Some(Command::Hold),
            "flash" | "teamflash" => Some(Command::TeamFlash),
            "frag" | "teamfrag" => Some(Command::TeamFrag),
            "breach" | "teambreach" => Some(Command::TeamBreach),
            "snipe" | "teamsnipe" => Some(Command::TeamSnipe),
            "snipehere" | "teamsnipehere" => Some(Command::TeamSnipeHere),
            "cover" | "teamcover" => Some(Command::TeamCover),
            "defend" | "teamdefend" => Some(Command::TeamDefend),
            "deactivate" | "teamdeactivate" => Some(Command::TeamObject(1)),
            "download" | "teamdownload" => Some(Command::TeamObject(2)),
            "camera" | "teamcamera" => Some(Command::TeamObject(3)),
            "explosives" | "teamexplosives" => Some(Command::TeamObject(4)),
            "bug" | "teambug" => Some(Command::TeamObject(5)),
            "disarmbomb" | "teamdisarmbomb" => Some(Command::TeamObject(6)),
            "disarmgun" | "teamdisarmgun" => Some(Command::TeamObject(7)),
            "follow" | "teamfollow" => Some(Command::TeamFollow),
            "observe" | "teamobserve" => Some(Command::Observe),
            "roe" | "teamroe" => Some(Command::TeamRoe),
            "speed" | "teamspeed" => Some(Command::TeamSpeed),
            "assault" | "teamassault" => Some(Command::TeamSetMode(RoeMode::Engage)),
            "infiltrate" | "teaminfiltrate" => Some(Command::TeamSetMode(RoeMode::SilentEngage)),
            "recon" | "teamrecon" => Some(Command::TeamSetMode(RoeMode::Recon)),
            "escort" | "teamescort" => Some(Command::TeamSetMode(RoeMode::Escort)),
            "blitz" | "teamblitz" => Some(Command::TeamSetSpeed(RoeSpeed::Blitz)),
            "normal" | "teamnormal" => Some(Command::TeamSetSpeed(RoeSpeed::Normal)),
            "cautious" | "teamcautious" => Some(Command::TeamSetSpeed(RoeSpeed::Cautious)),
            "prev" | "teamprev" => Some(Command::TeamPrev),
            "next" | "teamnext" => Some(Command::TeamNext),
            "status" | "teamstatus" => Some(Command::TeamStatus),
            "holdcontrol" | "teamholdcontrol" => Some(Command::TeamHoldControl),
            "snipercontrol" | "teamsnipercontrol" => Some(Command::TeamSniperControl),
            "skip" | "teamskip" => Some(Command::TeamSkip),
            "search" | "teamsearch" => Some(Command::TeamSearch),
            "searchcareful" | "teamsearchcareful" => Some(Command::TeamSearchCareful),
            "searchstop" | "teamsearchstop" => Some(Command::TeamSearchStop),
            other => Command::of_scoped_search(other).or_else(|| Command::of_go_code(other.strip_prefix("gocode").unwrap_or(other))),
        }
    }

    /// A search order for other teams, as one word (`searchall`, `teamsearchcarefulred`,
    /// `searchstopothers`): the order's word and the scope's run together
    fn of_scoped_search(word: &str) -> Option<Command> {
        let word = word.strip_prefix("team").unwrap_or(word);
        // (the longer words first: `search` begins them all)
        for (kind, how) in [("searchcareful", 1), ("searchstop", 2), ("search", 0)] {
            if let Some(scope) = word.strip_prefix(kind).and_then(SearchScope::from_word) {
                return Command::search_for(how, scope);
            }
        }
        None
    }

    /// The search order `how` (0 search, 1 carefully, 2 stop) for `scope`
    fn search_for(how: usize, scope: SearchScope) -> Option<Command> {
        match how {
            0 => Some(Command::TeamsSearch(scope, false)),
            1 => Some(Command::TeamsSearch(scope, true)),
            2 => Some(Command::TeamsSearchStop(scope)),
            _ => None,
        }
    }

    /// The team order `word` for the teams `who` names (`team search red`, `team searchstop all`):
    /// only the search orders take one
    pub fn of_team_for(word: &str, who: &str) -> Option<Command> {
        let scope = SearchScope::from_word(who)?;
        let how = match Command::of_team(word)? {
            Command::TeamSearch => 0,
            Command::TeamSearchCareful => 1,
            Command::TeamSearchStop => 2,
            _ => return None,
        };
        Command::search_for(how, scope)
    }

    /// Which search order it is (0 search, 1 carefully, 2 stop) and its scope's index
    fn scoped(self) -> Option<(usize, usize)> {
        match self {
            Command::TeamsSearch(scope, careful) => Some((careful as usize, scope.index()?)),
            Command::TeamsSearchStop(scope) => Some((2, scope.index()?)),
            _ => None,
        }
    }

    /// The player's own team's order of the same kind as a search order for other teams
    fn plain(self) -> Command {
        match self {
            Command::TeamsSearch(_, true) => Command::TeamSearchCareful,
            Command::TeamsSearch(..) => Command::TeamSearch,
            Command::TeamsSearchStop(_) => Command::TeamSearchStop,
            other => other,
        }
    }

    /// A go code by its name or letter
    pub fn of_go_code(word: &str) -> Option<Command> {
        match word.to_ascii_lowercase().as_str() {
            "a" | "alpha" => Some(Command::GoCode(0)),
            "b" | "bravo" => Some(Command::GoCode(1)),
            "c" | "charlie" => Some(Command::GoCode(2)),
            "d" | "delta" => Some(Command::GoCode(3)),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Command::Hold => "hold",
            Command::Regroup => "regroup",
            Command::Go => "go",
            Command::Next => "next",
            Command::Smart => "smart",
            Command::FallIn => "fallin",
            Command::Select => "select",
            Command::TeamFlash => "teamflash",
            Command::TeamFrag => "teamfrag",
            Command::TeamBreach => "teambreach",
            Command::TeamSnipe => "teamsnipe",
            Command::TeamSnipeHere => "teamsnipehere",
            Command::TeamCover => "teamcover",
            Command::TeamDefend => "teamdefend",
            Command::TeamObject(n) => OBJECT_NAMES[object_at(n)],
            Command::TeamFollow => "teamfollow",
            Command::Observe => "teamobserve",
            Command::TeamRoe => "teamroe",
            Command::TeamSpeed => "teamspeed",
            Command::TeamSetMode(mode) => SET_MODE_NAMES[mode_at(mode)],
            Command::TeamSetSpeed(speed) => SET_SPEED_NAMES[speed_at(speed)],
            Command::GoCode(0) => "gocodea",
            Command::GoCode(1) => "gocodeb",
            Command::GoCode(2) => "gocodec",
            Command::GoCode(_) => "gocoded",
            Command::TeamPrev => "teamprev",
            Command::TeamNext => "teamnext",
            Command::TeamStatus => "teamstatus",
            Command::TeamHoldControl => "teamholdcontrol",
            Command::TeamSniperControl => "teamsnipercontrol",
            Command::TeamSkip => "teamskip",
            Command::TeamSearch => "teamsearch",
            Command::TeamSearchCareful => "teamsearchcareful",
            Command::TeamSearchStop => "teamsearchstop",
            Command::TeamsSearch(..) | Command::TeamsSearchStop(_) => match self.scoped() {
                Some((how, at)) => SEARCH_NAMES[how][at],
                None => self.plain().name(),
            },
        }
    }

    /// The console line that gives it
    pub fn line(self) -> &'static str {
        match self {
            Command::Hold => "squad hold",
            Command::Regroup => "squad regroup",
            Command::Go => "squad go",
            Command::Next => "squad next",
            Command::Smart => "squad smart",
            Command::FallIn => "squad fallin",
            Command::Select => "squad select",
            Command::TeamFlash => "team flash",
            Command::TeamFrag => "team frag",
            Command::TeamBreach => "team breach",
            Command::TeamSnipe => "team snipe",
            Command::TeamSnipeHere => "team snipehere",
            Command::TeamCover => "team cover",
            Command::TeamDefend => "team defend",
            Command::TeamObject(n) => OBJECT_LINES[object_at(n)],
            Command::TeamFollow => "team follow",
            Command::Observe => "team observe",
            Command::TeamRoe => "team roe",
            Command::TeamSpeed => "team speed",
            Command::TeamSetMode(mode) => SET_MODE_LINES[mode_at(mode)],
            Command::TeamSetSpeed(speed) => SET_SPEED_LINES[speed_at(speed)],
            Command::GoCode(0) => "gocode a",
            Command::GoCode(1) => "gocode b",
            Command::GoCode(2) => "gocode c",
            Command::GoCode(_) => "gocode d",
            Command::TeamPrev => "team prev",
            Command::TeamNext => "team next",
            Command::TeamStatus => "team status",
            Command::TeamHoldControl => "team holdcontrol",
            Command::TeamSniperControl => "team snipercontrol",
            Command::TeamSkip => "team skip",
            Command::TeamSearch => "team search",
            Command::TeamSearchCareful => "team searchcareful",
            Command::TeamSearchStop => "team searchstop",
            Command::TeamsSearch(..) | Command::TeamsSearchStop(_) => match self.scoped() {
                Some((how, at)) => SEARCH_LINES[how][at],
                None => self.plain().line(),
            },
        }
    }
}

/// What the squad is doing as a whole
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order {
    Follow,
    Hold,
    /// The first member goes to `point`, and holds there once `reached`; the rest follow it
    Go { point: V3, reached: bool },
    /// Stacked up at a door: the first member goes to `point`, beside the door on the player's
    /// side, and holds there facing it once `reached`; the rest follow it
    Stack { door: usize, point: V3, reached: bool },
}

/// What one member is doing
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Down,
    /// Where it should be, turned toward its arc
    Waiting,
    Following,
    /// Aiming at a terrorist
    Fighting,
}

/// A terrorist a member means to fight: where it last saw it, and when
#[derive(Clone, Copy, Debug)]
struct Held {
    npc: usize,
    aim: V3,
    seen_at: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Sighting {
    npc: usize,
    /// Where a member aims at him: his chest, or his head when only that is seen
    /// (`aim_at_clear_part`)
    aim: V3,
    /// How far his chest is
    dist: f32,
    /// The floor under `aim`, which the aim point is taken from
    floor: f32,
}

/// One of the player's teammates
pub struct Member {
    pub slot: usize,
    /// Where he was last sent, and how near it counts as there
    sent: Option<(V3, f32)>,
    pub doing: Doing,
    gunner: Bot,
    nav: Option<Navigator>,
    /// par+: the doorways a plan's walk keeps off for now, where a man fell
    keep_off: Vec<crate::sim::tactical::doorway::Doorway>,
    hp: f32,
    hit_at: f32,
    /// When it last lost health after it had a first reading of it: a team on recon fires only then
    hurt_at: f32,
    target: Option<Held>,
    /// The part of him the aim is at (`chest`, `head`, `low`), for the record of his rounds
    part: &'static str,
    /// The terrorists seen at the last scan, which is not made every tick
    seen: Vec<usize>,
    pursuit: Option<V3>,
    /// The corners still to walk round a vehicle it ran into
    round: Vec<V3>,
    /// Where he was going when he met it
    round_for: V3,
    /// No route is asked for before this time, after one was not found
    path_wait: f32,
    /// The way by the level's own file (`area_path`), walked where the grid has none
    way: Option<LevelWay>,
    /// Neither the grid nor the level's file had a way: until it is asked again he steps on as he faces
    lost: bool,
    /// The place of the walk grid he steps back to from one it cannot take him on (none when none was found), and until
    /// when that answer is held to
    onto: Option<(Option<V3>, f32)>,
    /// Where he last stood stuck, meaning to move, for `STUCK_AFTER` seconds
    walled: Option<V3>,
    /// Since when he has been at an end of a ladder with no room to get off (`gives_the_ladder_up`)
    no_room_since: Option<f32>,
    /// Since when the member has had no way to where it is told to go (the navigator found none, or its
    /// way is by a shut door the search leaves to its entry), if it has not
    blocked_since: Option<f32>,
    /// The way it steps aside from friends in its line of fire
    aside: Option<Aside>,
    no_direct_until: f32,
    backing: bool,
    still_since: f32,
    listen: Option<(f32, f32)>,
    /// By the original's rules a look at a sound starts after a pause: no turn before this time
    listen_from: f32,
    /// The look at a shot it heard, by the original's rules (`Sim::heard_look`), and when it may
    /// look again
    look: Option<HeardLook>,
    look_rest: f32,
    /// Whether it stood near the one it follows last tick (`near_follow`)
    close: bool,
    /// What it keeps of following by the original's team rules (`follow::step`)
    fol: follow::State,
    /// Whether it follows the man in front as of the last tick (not sent to a point or a spot, not holding, not searching)
    on_follow: bool,
    /// With `smooth_turns`: the heading it walks by, eased toward its route's, and the last way its
    /// route gave with the time (bridging the planner's pause)
    smooth: Option<f32>,
    /// With `walk_by_route`: the heading its route gave this tick, before it was eased
    raw_way: Option<f32>,
    last_way: Option<(f32, f32)>,
    check: (f32, V3),
    stuck: u32,
    retries: u32,
    /// Whether it is out of touch with the one it follows, so that it is told of once
    gap: bool,
    /// Rounds left in its magazine at the last look, rounds fired in the burst under way, and
    /// when the rest between bursts ends
    rounds: u32,
    burst: u32,
    rest_until: f32,
    fired_at: f32,
    /// When it last pressed use to get on a ladder
    ladder_press: f32,
    /// Its operative's (Assault, Sniper, Self-control), once the original's rules read them
    stats: Option<(f32, f32, f32)>,
    /// When its target last changed (to or from none): its reaction time counts from then
    on_target_since: f32,
    /// Whether its trigger was down at the last tick, which a single-shot gun needs let go
    pressed: bool,
    /// His trigger while it is down (`Sim::held_auto`), and the earliest he may pull it again
    pulled: Option<crate::sim::terrorist::Pull>,
    next_pull: f32,
    /// The terrorist that trigger was pulled on
    pulled_on: usize,
    /// A grenade it was told to look at, and until when (the original's look at a grenade)
    grenade_look: Option<(V3, f32)>,
    /// The flight number of the last grenade he noticed himself, and the one he is to run from
    noticed_grenade: u32,
    shun: Option<Shun>,
    /// The terrorists it sees, in the order it first saw them (kept while they stay in sight)
    order: Vec<usize>,
    /// A look-around gesture played in place (motion name and start time); facing stays put
    pub glance: Option<(&'static str, f32)>,
    /// Locked door on which this leader already tried an ASSAULT+BLITZ shotgun breach
    shotgun_breached: Option<usize>,
    /// His team's orders let him shoot at who he sees; under orders not to, he is in no fight and goes on with his plan
    may_fight: bool,
    /// He has stopped where he was to fight, or left the fight for cover to reload in
    fighting: bool,
    /// His gun ran empty in a fight: he leaves it to reload in cover
    refuge: Option<Refuge>,
    /// The last three cover points he took, which he does not take again
    cover_history: [Option<crate::sim::original_ai::CoverId>; 3],
    /// Under `Sim::fight_on_the_move`: whether a step that runs has had him run
    /// Under `Sim::fight_on_the_move`, the tick its man is let go: it gives no key at all
    blank: bool,
    /// Under `Sim::fight_on_the_move`, where its man was last seen and when, until it has looked there
    lost_at: Option<(V3, f32)>,
    ran: bool,
}

/// Where a man whose gun ran empty in a fight goes to reload, by the original's rules
#[derive(Clone, Copy, Debug)]
struct Refuge {
    /// Until when he runs there at the latest
    until: f32,
    /// The cover point, and where he stands for it: where he is when there is none
    point: Option<crate::sim::original_ai::CoverId>,
    at: V3,
    crouch: bool,
    /// What he faces there
    face: V3,
    /// The gun he wants in hand, until he has it
    gun: Option<usize>,
    /// There, he waits until then, and fights again as soon as he sees someone
    there: Option<f32>,
    /// He is there because of a grenade, not an empty gun
    grenade: bool,
}

/// The grenade a stock team's man is to run from, once his look at it is over
#[derive(Clone, Copy, Debug)]
struct Shun {
    /// Its flight number
    grenade: u32,
    /// Where it was when last looked at
    at: V3,
    look_until: f32,
    /// Off a ladder no sooner than this, he runs no more
    give_up: f32,
}

impl Member {
    /// Lets his held trigger go (`Sim::held_auto`) if anything ended the hold: it was not down in the tick before
    /// (his man lost, a friend in the way, a ladder, a throw, down, another's to play), he has a new man, his gun is set
    /// another way or is being reloaded, or `stunned`. The next pull waits from the release.
    fn end_hold(&mut self, sim: &Sim, stunned: bool) {
        let Some(t) = self.pulled else { return };
        let (now, p) = (sim.time, &sim.players[self.slot]);
        let set_to = p.arms.mode().or_else(|| sim.fire_select.then_some(p.arms.bare)).unwrap_or(crate::weapon::Mode::Auto);
        let same_man = self.target.is_some_and(|m| m.npc == self.pulled_on);
        let free = !stunned && p.reload_until.is_none() && p.climbing.is_none() && p.ladder.is_none() && !p.equipped_grenade;
        if !(t.down_till(now, TICK) && same_man && set_to == t.mode && free) {
            self.pulled = None;
            let (assault, ..) = self.stats.unwrap_or((50.0, 50.0, 50.0));
            self.next_pull = now.min(t.last + TICK) + crate::sim::original_ai::pull_wait(assault);
        }
    }

    /// Whether its route search found no way to where it is told to go, neither by the grid nor by the level's file, and none since
    pub(super) fn no_way(&self) -> bool {
        self.blocked_since.is_some() || self.lost
    }

    /// The point it had no way to is given up: the way to the next one is looked for afresh
    fn give_up_way(&mut self) {
        (self.blocked_since, self.lost, self.path_wait) = (None, false, 0.0);
    }

    /// Whether he is on the run to a place to reload, out of the fight and off his plan
    pub(super) fn takes_refuge(&self) -> bool {
        self.refuge.is_some_and(|r| r.there.is_none())
    }

    /// A man in a fight whose gun is empty leaves it for the nearest cover point that covers him from the one he fights, at a
    /// run, and crouches there as the point says, his back to the way he came; with no such point he crouches where he stands,
    /// facing him. He takes out his other gun when it can serve. Out of the fight he reloads as any man who is not
    /// fighting. There he waits a little, and fights as soon as he sees someone. `fights`: he may shoot at his target; `silent`: his
    /// team is to be silent; `mates`: the points the others of his team have
    fn step_refuge(&mut self, sim: &Sim, fights: bool, silent: bool, mates: &[crate::sim::original_ai::CoverId], now: f32) {
        use crate::sim::original_ai as ai;
        let p = &sim.players[self.slot];
        let feet = p.player.pos;
        if let Some(r) = self.refuge.as_mut() {
            r.gun = r.gun.filter(|&g| g != p.arms.current);
            let (dist, no_way) = (dist3(feet, r.at), self.blocked_since.is_some() || self.lost);
            if r.there.is_none() && (r.point.is_none() || dist <= ai::COVER_ARRIVE || no_way) {
                r.there = Some(now + ai::COVER_WAIT);
                if r.point.is_some() {
                    let back = horizontal(self.gunner.facing().0 + 180.0);
                    r.face = [feet[0] + back[0] * SIGHT, sim.eye(self.slot)[1], feet[2] + back[2] * SIGHT];
                }
                // Where he came to stand is his place
                r.at = feet;
                (self.blocked_since, self.lost, self.path_wait) = (None, false, 0.0);
            }
            if now >= r.there.unwrap_or(r.until) {
                self.refuge = None;
                (self.blocked_since, self.lost, self.path_wait) = (None, false, 0.0);
            }
        }
        let dry = p.ammo == 0 && !p.equipped_grenade && p.throw.is_none() && p.ladder.is_none();
        let Some(foe) = self.target.filter(|_| fights && dry && !self.takes_refuge()) else { return };
        let held = &p.arms.held;
        // (a loud gun is of no use to a silent team: he would only put it away again, over and over, and never reload)
        let loud = |h: &crate::sim::arms::Held| silent && p.reserve > 0 && !h.weapon.suppressed;
        let gun = if p.reload_until.is_some() {
            None
        } else if p.arms.current != 0 {
            held.first().filter(|h| h.reserve > 0 && h.weapon.hold != "sniper" && !loud(h)).map(|_| 0)
        } else {
            held.get(1).filter(|h| h.ammo > 0 && (h.reserve > 0 || p.reserve == 0)).map(|_| 1)
        };
        let threat = foe.aim;
        let floor = sim.npcs.get(foe.npc).map_or(threat, |n| n.pos);
        self.run_to_cover(sim, floor, threat, gun, mates, now);
    }

    /// Sends him to the nearest cover point that covers him from `floor`, to face `threat` where there is none
    fn run_to_cover(&mut self, sim: &Sim, floor: V3, threat: V3, gun: Option<usize>, mates: &[crate::sim::original_ai::CoverId], now: f32) {
        use crate::sim::original_ai as ai;
        let feet = sim.players[self.slot].player.pos;
        let found = sim.sht.as_ref().and_then(|sht| {
            let ask = ai::CoverAsk { actor: feet, area: ai::area_of(sht, feet)?, p: floor, max: ai::COVER_REACH_EMPTY, same_room: false, history: self.cover_history };
            let taken = |id| {
                mates.contains(&id) || sim.players.iter().enumerate().any(|(k, o)| k != self.slot && o.active && o.hp > 0.0 && o.cover_held == Some(id))
                    || sim.npcs.iter().any(|n| !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| m.cover_point == Some(id) || m.running().is_some_and(|r| r.point == Some(id))))
            };
            let id = ai::find_cover(sht, &ask, taken)?;
            ai::cover_point(sht, id).map(|c| (id, c.at, c.crouch))
        });
        if let Some((id, ..)) = found {
            self.cover_history = [Some(id), self.cover_history[0], self.cover_history[1]];
        }
        let (point, at, crouch) = found.map_or((None, feet, true), |(id, at, crouch)| (Some(id), at, crouch));
        self.refuge = Some(Refuge { until: now + ai::COVER_LIFE, point, at, crouch, face: threat, gun, there: None, grenade: false });
        // His way there is looked for afresh
        (self.blocked_since, self.lost, self.path_wait, self.way) = (None, false, 0.0, None);
    }

    fn skill(slot: usize) -> Skill {
        Skill {
            reaction: 0.1 + 0.2 * ((slot * 37) % 10) as f32 / 10.0,
            aim_error: 1.5,
            turn_rate: 540.0,
            sight: SIGHT,
            field: FIELD,
            grenade_every: NO_GRENADES,
            recoil_climb: RECOIL_CLIMB,
            recoil_recover: RECOIL_RECOVER,
        }
    }

    /// Its gunner's skill by the original's rules: no pause of its own (the reaction is the fire
    /// gate's), no aim wander (its spread is the gun's), and the turn cap of a computer-played body
    fn original_skill(slot: usize) -> Skill {
        Skill { reaction: 0.0, aim_error: 0.0, turn_rate: crate::sim::original_ai::TURN_CAP, ..Member::skill(slot) }
    }

    fn new(slot: usize, nav: Option<&Navigation>, now: f32, yaw: f32) -> Member {
        let skill = Member::skill(slot);
        let mut gunner = Bot::gunner(skill, 0x5ca1_ab1e ^ (slot as u64 + 1) * 0x9e37);
        gunner.face_now(yaw, 0.0);
        Member {
            sent: None,
            blank: false,
            lost_at: None,
            ran: false,
            slot,
            doing: Doing::Waiting,
            gunner,
            nav: nav.map(Navigator::new),
            keep_off: Vec::new(),
            hp: f32::INFINITY,
            hit_at: f32::NEG_INFINITY,
            hurt_at: f32::NEG_INFINITY,
            target: None,
            part: "chest",
            seen: Vec::new(),
            pursuit: None,
            round: Vec::new(),
            round_for: [0.0; 3],
            path_wait: 0.0,
            way: None,
            lost: false,
            onto: None,
            walled: None,
            no_room_since: None,
            blocked_since: None,
            aside: None,
            no_direct_until: 0.0,
            backing: false,
            still_since: now,
            listen: None,
            listen_from: 0.0,
            look: None,
            look_rest: 0.0,
            close: false,
            fol: follow::State::default(),
            on_follow: false,
            smooth: None,
            raw_way: None,
            last_way: None,
            check: (f32::NEG_INFINITY, [0.0; 3]),
            stuck: 0,
            retries: 0,
            gap: false,
            rounds: 0,
            burst: 0,
            rest_until: 0.0,
            fired_at: f32::NEG_INFINITY,
            ladder_press: f32::NEG_INFINITY,
            stats: None,
            on_target_since: now,
            pressed: false,
            pulled: None,
            next_pull: 0.0,
            pulled_on: 0,
            grenade_look: None,
            noticed_grenade: 0,
            shun: None,
            order: Vec::new(),
            glance: None,
            shotgun_breached: None,
            may_fight: true,
            fighting: false,
            refuge: None,
            cover_history: [None; 3],
        }
    }

    /// The terrorists (indices into `Sim::npcs`) it saw at its last look round
    pub fn seen(&self) -> &[usize] {
        &self.seen
    }

    /// How it looks round at `now`: the way it faces (a view's yaw, degrees), and whether it sees
    /// all round, as it does for a while after it was hit (see `SIGHT`, `FIELD`)
    pub fn view(&self, now: f32) -> (f32, bool) {
        (self.gunner.facing().0, now - self.hit_at < RETURN_FIRE)
    }

    /// The terrorist (an index into `Sim::npcs`) it is fighting, if any
    pub fn target(&self) -> Option<usize> {
        self.target.map(|t| t.npc)
    }
}

/// The one a member follows: the player, the member ahead, or the point sent to
#[derive(Clone, Copy)]
struct Pace {
    at: V3,
    yaw: f32,
    crouched: bool,
    moving: bool,
    walking: bool,
    point: bool,
}

impl Pace {
    fn of(sim: &Sim, p: &PlayerState) -> Pace {
        let moving = p.moved_speed > 20.0;
        let load = sim.load_pace.then(|| sim.carried_by(p));
        // The way up slows a run as it does a walk: the speeds he is told by are those he had on it
        let fatigued = sim.stock_ai_leftovers && p.fatigued;
        let up = movement::slowdown_sloped(load, p.wounds, fatigued, p.climb.took()) / movement::slowdown_tired(load, p.wounds, fatigued);
        let speed = |m| movement::loaded_pace(m, p.player.crouched, load, p.wounds, p.leg_wounds, fatigued) * up * crate::motion::scale(sim.motion_clock);
        // A runner held to his team's pace goes a share of his own speed, and is a runner still
        let walking = moving && p.moved_speed < p.pace.share() * (speed(movement::Movement::Walk) + speed(movement::Movement::Run)) / 2.0;
        // One on a ladder is followed to the end of it that it is going to: up on the floor
        // beyond the top, or down at the foot, and the follower queues for it
        let at = match p.ladder.and_then(|on| sim.ladders.get(on.index).map(|l| (l, on.going_up))) {
            Some((l, true)) => l.exit(End::Top, 0.0),
            Some((l, false)) => l.exit(End::Bottom, 0.0),
            None => p.player.pos,
        };
        Pace { at, yaw: dequantize(p.look.0), crouched: p.player.crouched, moving, walking, point: false }
    }

    fn at_point(at: V3, yaw: f32) -> Pace {
        Pace { at, yaw, crouched: false, moving: false, walking: false, point: true }
    }
}

/// Whether an order's answer says it was not taken
pub fn refused_answer(text: &str) -> bool {
    matches!(text, "Can't go there" | "No team" | "No one there" | "No door" | "No flashbangs" | "No frags" | "No waypoint" | "Search is off" | "Can't search here" | "Not searching")
}

/// The input of a man a step has do something: `walk` is what his own walk would have had him press, `gait` the
/// run and crouch his team's gait gives him if he leads it, `crouched` whether he crouches now
fn script_input(sc: &team::Script, walk: &Input, gait: Option<(bool, bool)>, crouched: bool) -> Input {
    let mut input = Input { run: true, grenade: sc.grenade, fire: sc.fire, gun: sc.gun, use_key: sc.use_key, reload: sc.reload, peek_left: sc.lean < 0, peek_right: sc.lean > 0, back: sc.back, forward: sc.ahead, crouch: sc.as_he_is && crouched, ..Input::default() };
    if sc.keep_pace {
        (input.run, input.crouch) = gait.unwrap_or((walk.run, walk.crouch));
    }
    input.set_look(sc.yaw, sc.pitch);
    input
}

/// A way by the level's own file: the points still ahead, where it goes, and when it is given up
struct LevelWay {
    points: std::collections::VecDeque<V3>,
    goal: V3,
    until: f32,
}

/// How long a way by the level's file is walked before it is asked for again
const LEVEL_WAY_LASTS: f32 = 20.0;

/// How far off a place of the walk grid may be for a man it cannot take on to step back to it
const BACK_REACH: f32 = 150.0;
/// How near that place counts as there
const BACK_THERE: f32 = 5.0;
/// How long he holds to it before another is looked for
const BACK_LASTS: f32 = 1.0;

/// What a member's route says for this tick
struct Route {
    /// The way it walks, if it does
    heading: Option<f32>,
    /// Where it looks, standing, and the door it presses use for
    look: Option<V3>,
    door: Option<usize>,
    direct: bool,
    /// The way's next point is up a ledge: higher than a step
    up: bool,
    /// Its next point is not walked straight to: a ladder in reach on the way there is climbed
    climb: bool,
}

impl Route {
    fn none() -> Route {
        Route { heading: None, look: None, door: None, direct: false, up: false, climb: false }
    }
}

/// What the squad decided for a tick
struct Thought {
    /// One input for each player slot; the player's is for the caller to fill
    inputs: Vec<Input>,
    /// Members on a move of their own, whom the team's pace does not hold (`Sim::team_pace`): elite only
    free: Vec<usize>,
    /// Members who go by the follow step this tick, who alone are free of that pace for being far behind
    follows: Vec<usize>,
    /// Members put somewhere else
    moves: Vec<(usize, V3)>,
    /// Doors set moving to an opening, as (slot, door, opening): elite only
    door_aims: Vec<(usize, usize, f32)>,
}

/// Who a plan's operative is, as the member page shows him: his actor's name and pictures, and
/// the name of the kit the plan gives him
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemberCard {
    /// The actor's own name ("Santiago Arnavisca")
    pub name: String,
    /// The actor's small face and the leader's portrait (bitmaps by name, no extension)
    pub small_face: Option<String>,
    pub leader_face: Option<String>,
    /// The kit's name, as the plan writes it ("Grey Light-HK MP5/10SD")
    pub kit: String,
}

impl MemberCard {
    /// The card of an actor in a kit
    pub fn of(actor: &crate::actor::Actor, kit: &str) -> MemberCard {
        MemberCard { name: actor.name.clone(), small_face: actor.small_face.clone(), leader_face: actor.leader_face.clone(), kit: kit.to_string() }
    }
}

/// How the mission's plan started a team: its start point and heading (256ths of a turn), the way
/// it faced (a view's yaw, in degrees), where it put each operative, by slot, on the floor (the
/// player too, in his own team), and each one's place in the team's file (none for one the start
/// could not put in it; side by side, each one's place in the team's order); and, from the
/// squad's first tick, where each stood and the way he looked as it began (a team moves off then,
/// its leader turning to his first move)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartFile {
    pub at: V3,
    pub heading: i32,
    pub yaw: f32,
    pub spots: Vec<(usize, V3)>,
    pub places: Vec<(usize, Option<usize>)>,
    /// (slot, feet, view's yaw), empty before the first tick
    pub seen: Vec<(usize, V3, f32)>,
}

/// The choices of the `team_search_help` setting, as the console takes them and as the menus show them
pub const SEARCH_HELP: [&str; 3] = ["off", "rough", "exact"];
pub const SEARCH_HELP_NAMES: [&str; 3] = ["Off", "Rough area", "Rough area, then exact spot"];

/// What a `team_search_help` choice gives a search: whether it is told rough areas (`search_hint`), and whether it knows
/// where the last terrorists are (`search_known`)
pub fn search_help(choice: &str) -> (bool, bool) {
    (choice != "off", choice == "exact")
}

pub struct Squad {
    nav: Option<Rc<Navigation>>,
    /// Whom each man of the side sees, by his slot, as his last look found them (`knows`)
    views: Vec<(usize, Vec<(usize, bool)>)>,
    /// Those who went down while the side knew them
    fallen: Vec<(usize, bool)>,
    members: Vec<Member>,
    order: Order,
    /// The point of the last finished go or stack that was logged: a plan's leg may give the same
    /// one again every tick. For the log only.
    done_said: Option<V3>,
    /// The way the squad faces, from which the arcs are taken: where the player looks, or when
    /// holding or sent, where they looked at the order
    front: f32,
    hurry_until: f32,
    ticks: u64,
    /// How many stuck members have been put somewhere else
    pub relocated: u32,
    /// The player watches (the original's observer mode): his team runs on under the AI, among the
    /// other teams, and this one stands in for it with no one in it
    observing: bool,
    /// The player's slot, for every team (the other teams think without it): a stuck member is not
    /// put back where the player sees it go or come (`Sim::safe_put_back`)
    viewer: usize,
    /// What it did that the telemetry reports, for the caller to take (see telemetry.rs)
    pub events: Vec<AiEvent>,
    /// The names the plan gives the operatives, by slot, for the caption of a takeover
    names: Vec<(usize, String)>,
    /// Who the plan's operatives are, by slot, as the member page shows them
    cards: Vec<(usize, MemberCard)>,
    /// The teammates the player has selected (tagged), by slot, in the order they were picked
    selected: Vec<usize>,
    /// This team's plan, orders, rules of engagement and what it is doing (see `team`)
    pub team: team::TeamState,
    /// How near the leader comes to the point of a Go order a plan leg gave, when the leg says (`None`: `POINT_ARRIVE`)
    pub(crate) go_reach: Option<f32>,
    /// Under `Sim::fight_on_the_move`, the point a step's leg sends the first man to and how near it needs him
    pub(crate) go_within: Option<(V3, f32)>,
    /// The leader of a plan leg walks straight at the leg's point this tick, nothing standing in his way, over a ledge that
    /// crosses it (`true`) or not; `None`: he goes by his route
    pub(crate) go_straight: Option<bool>,
    /// The other teams of the mission, which no one leads: each runs its own plan. Only the
    /// squad the player is in has them.
    others: Vec<Squad>,
    /// Of one of the other teams: the player who leads it, in a game of several (`Squad::lead`)
    /// par+: splitscreen
    led: Option<usize>,
    /// Which of several players gives the order being carried out
    asking: Option<usize>,
    /// The AI's teams search when a player says so, not by themselves (`Squad::set_search_on_order`), and whether one has
    search_on_order: bool,
    search_ordered: bool,
    /// par+: rainbow_ai
    /// The game has begun and no player has moved or fired yet (`hold_for_players`), and whether
    /// that holds this tick's fire
    awaits_players: bool,
    holds_fire: bool,
    /// and whether a player has had a man in it: with none of theirs left alive it is over
    players_seen: bool,
    /// What those players do this tick
    led_inputs: Vec<(usize, Input)>,
    /// When each go code (Alpha to Delta) was last given: for all teams, as the original's are
    go_codes: [f32; 4],
    /// The order to change a team's mode or speed is held off until this time (a second after the last)
    roe_ready: f32,
    /// Members acting out something rather than following or fighting: a grenade thrown
    scripts: Vec<team::Script>,
    /// Members a step puts at spots of their own, rather than in file: the stack at a doorway, the
    /// sectors of a room clear
    spots: Vec<team::Spot>,
    /// What a step did in the game this tick before the game's own tick (a charge put down or set
    /// off), for `tick` to hand on with the rest
    pending: Vec<Event>,
    /// What the members' scans this tick found that they had not before (true), or lost (false),
    /// as (slot, terrorist): for the fight log, kept only when one is attached
    sights: Vec<(usize, usize, bool)>,
    /// Whether the team goes into the room after a room order of the player's (a flashbang, a frag,
    /// a breach): a room clear after the step. Ours, a setting: the original's step ends with the
    /// bang and the team goes back to what it did before.
    pub room_entry: bool,
    /// What the team said to the player's orders, for the caller to play (see `take_said`)
    said: Vec<Said>,
    /// The same in a game several play, with the slot of the player it is for (see `take_told`)
    told: Vec<(usize, Said)>,
    /// The word of the last order, in the original's capitals, and when it stops being shown
    caption: Option<(String, f32)>,
    /// The player's message that order set, and when it ends: the HUD shows the word instead
    order_message: Option<(String, f32)>,
    /// The order bar's two toggles, hold control and sniper control (snipers told to hold their fire; none: not pressed yet,
    /// so as the team starts, see `snipers_hold`)
    hold_control: bool,
    /// The mission's first sight of a terrorist is used up
    contact_called: bool,
    snipers_hold: Option<bool>,
    /// The sex of an operative's voice, by slot; a man's when it is not known
    sexes: Vec<(usize, Sex)>,
    /// Each operative's radio voice pitch, from his actor file (none: normal)
    pitches: Vec<(usize, Option<f32>)>,
    barks: Barks,
    /// When asked for (`time_thinking`), how long the last tick's decisions took by the wall
    /// clock: every team's plan, thinking, hearing and calls, without the game's own tick or the
    /// fight log's writing. A measure of the machine, ours: it differs from run to run and nothing
    /// in the game reads it.
    thinking: Option<std::time::Duration>,
    /// Where the mission's plan started each of this team's operatives and the way it faced, when a
    /// plan started it: for the test cards to check the start by. Nothing in the game reads it.
    pub start_file: Option<StartFile>,
    /// Whether the squad builds the tactical maps and keeps the team's record of what it sensed
    /// (the `tactical_maps` setting). Ours: nothing reads them to decide anything yet, so with it on
    /// the game plays exactly as with it off.
    pub tactical_on: bool,
    /// Whether a teammate with nothing to look at faces the fixed arc of its rank, which is ours
    /// (the `team_wait_arcs` setting); off, it keeps the way it faces, as the original's does. Only
    /// read when `Sim::heard_look` is on: before it, the arcs were always there.
    pub wait_arcs: bool,
    /// Whether a Snipe order needs no point to aim at (the `snipe_anywhere` setting; ours)
    pub snipe_anywhere: bool,
    /// Whether the teammates walk through each other (the `team_walk_through` setting; the player's own squad holds it for all)
    walk_through: bool,
    /// Whether a searching team is given rough areas to clear first, once its first full recheck
    /// found nothing or an area cannot be reached, with terrorists still up (`team_search_help` rough or
    /// exact). Off, it searches without it.
    pub search_hint: bool,
    /// Whether, with two or fewer terrorists up, a searching team knows where each of them is (the
    /// `team_search_help` setting at exact). Off, it searches without it.
    pub search_known: bool,
    /// Whether the teams go on by themselves once all their plans are over, while the game is only watched (the
    /// `watch_late_finish` setting); off, they stand where their plans end.
    pub late_finish: bool,
    /// When the late finish next looks at what the teams do, and whether it has begun
    late_next: Option<f32>,
    late_on: bool,
    /// What this team is sent to do in the late finish, and until when; and what was given up, until when
    late_errand: Option<(late::Errand, f32)>,
    late_given_up: Vec<(late::Errand, f32)>,
    /// Where its leader last got on from, and when
    late_from: Option<(V3, f32)>,
    /// The maps, built the first tick `tactical_on` is (or at the mission's load): the player's
    /// squad only
    tactical: Option<TacticalState>,
    /// The maps `ready_tactical` made, until they are taken into use
    ready_maps: Option<std::rc::Rc<Tactical>>,
    /// This team's record of what its members sensed, from the first tick `tactical_on` is
    sightings: Option<SightingStore>,
    /// Whether this tick's thinking notes what the members' scans found (`sensed`)
    sensing: bool,
    /// What the members' scans (or the terrorists they keep in sight) found this tick: member,
    /// terrorist and where it was seen (its feet, under the point the scan aims at)
    sensed: Vec<(usize, usize, V3)>,
    /// Where each contact of `sightings` was last, as of the last tick, to say where one that is
    /// forgotten was
    last_places: Vec<(u32, V3)>,
    /// How many times the maps were built
    builds: u32,
    /// When asked for (`time_thinking`), how long the last tick's upkeep of the tactical maps and
    /// the record took by the wall clock: the cover scan's slice, the sensing, the record's aging
    /// and the radio. A measure of the machine; nothing in the game reads it.
    upkeep: Option<std::time::Duration>,
    /// The paths asked of the maps, worked a counted slice a tick while they are kept; turning
    /// the maps off drops every request
    planner: Planner,
    /// The exposure and cover questions asked of the maps, the same way
    lines: Lines,
    /// When asked for (`time_thinking`), how long the last tick's slice of the planner and of
    /// the lines took by the wall clock. A measure of the machine; nothing in the game reads it.
    planning: Option<(std::time::Duration, std::time::Duration)>,
    /// Who drives the teammates (the `rainbow_ai` setting), and which parts of the elite brain
    /// are on. Ours: the original's by default.
    pub ai: RainbowAi,
    pub switches: Switches,
    /// The run's seed, for the elite brain's draws
    seed: u64,
    /// The elite brain's state: built only when the team turns elite
    elite: Option<elite::EliteState>,
    /// The roster's stats of the operatives, by slot, for their elite skill
    stats: Vec<(usize, crate::sim::brain::skill::Stats)>,
    /// What the team knows and is allowed to do by the original's rules (`Sim::original_brain`)
    watch: Watch,
    /// The mission's memory of which sectors have been swept, for the team's searches: built the
    /// first time a search is ordered, in the player's squad only (see `search.rs`)
    sweep: Option<search::SweepMap>,
    /// What this tick's search has for the player's screen, once
    notice: Option<String>,
    /// Why an order of the player's was called off this tick, for the message line
    called_off: Option<String>,
    /// For the tests: the members' sight sweeps no sector, so that a search is only done by walking
    #[cfg(test)]
    search_blind: bool,
    /// For the tests: the sectors are the grid's patches, one each, and every one is priced for a pick
    /// (the door tests count on small sectors and on the order they came in)
    #[cfg(test)]
    search_as_before: bool,
    /// For the tests written before a walk past needed a line of sight: walking near a point or a
    /// one-point sector sweeps it with no line (through a wall or a shut door), as it did then
    #[cfg(test)]
    walk_sweeps_blind: bool,
    /// The inputs the last tick gave each player slot, for the tests to compare
    #[cfg(test)]
    inputs: Vec<Input>,
}

/// A team's shared state by the original's rules: one alertness for all its members, what it
/// knows of the threats (the terrorists' own table of five), and the weapons-free window
#[derive(Default)]
struct Watch {
    alert: crate::mission::Alertness,
    /// When the team became Ready
    ready_since: f32,
    known: Vec<crate::sim::terrorist::Known>,
    /// Whether a member heard something since the last look round
    heard: bool,
    /// The weapons-free window is open until this time
    free_until: f32,
    /// The grenades the team has looked at, by where they lie, so each is looked at once
    grenades: Vec<V3>,
}

/// A line the team speaks: what, and which member says it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Said {
    pub line: Line,
    pub speaker: usize,
    /// Any number, to pick among a line's variants
    pub roll: u32,
    /// What the speaker says right after, when the first is done (a team's colour, then what it
    /// is doing)
    pub then: Option<Line>,
    /// The game time it is said at: an order's answer is at once (0), the answer to a change of
    /// rules a second later
    pub due: f32,
    /// Said only when nothing is on the radio (the status answers): the radio keeps it until then
    pub idle: bool,
}

/// What the squad has seen of the world, to know what the team has cause to call out
#[derive(Default)]
struct Barks {
    /// How many hostages were down a tick ago; unknown before the first
    down: Option<usize>,
}

/// How long the word of the last order stays in the HUD's order place
pub const ORDER_SHOWN: f32 = 3.0;

/// How long after a change of the team's rules its leader answers: the original stamps the change a
/// second ahead and answers when the stamp comes
const ROE_ANSWER_AFTER: f32 = 1.0;

/// What a team's status call adds to its colour, by what the team is doing:
/// `None` when the team does not report at all. A team on the move says its mode (assaulting,
/// infiltrating, recon), one waiting for a go code says it is in position, one that has run its
/// plan or holds says it is waiting. On Escort, `held` says whether the team holds a hostage, and
/// whether one it holds is the mission's primary objective: with none it is assaulting, with one
/// it is escorting (esc1), esc2 for a primary objective.
fn state_kind(line: &team::TeamLine, held: Option<bool>) -> Option<u8> {
    use crate::plan::RoeMode;
    let by_mode = match (line.mode, held) {
        (RoeMode::Engage, _) | (RoeMode::Escort, None) => voice::K_ASSAULTING,
        (RoeMode::SilentEngage, _) => voice::K_INFILTRATING,
        (RoeMode::Recon, _) => voice::K_RECON,
        (RoeMode::Escort, Some(false)) => voice::K_ESCORT_HOSTAGE,
        (RoeMode::Escort, Some(true)) => voice::K_ESCORT_PRIMARY,
    };
    match line.step.as_str() {
        "out" => None,
        "hold" => Some(voice::K_WAITING),
        "WaitFor" => Some(voice::K_IN_POSITION),
        "waiting" => Some(voice::K_WAITING),
        "Cover" => Some(voice::K_COVERING),
        "Defend" => Some(voice::K_DEFENDING),
        "Snipe" => Some(voice::K_SNIPING),
        "BreachDoor" => Some(voice::K_BREACHING),
        _ => Some(by_mode),
    }
}

/// Whether an order to a team ends the search it is on: the orders that hold it, move it, fall it
/// in, stack it, or set its plan or room steps (go codes, status, the rules of engagement and the
/// player's own changes of place do not)
fn ends_search(command: Command) -> bool {
    matches!(command, Command::Hold | Command::Regroup | Command::FallIn | Command::Go | Command::TeamFlash | Command::TeamFrag | Command::TeamBreach | Command::TeamSnipe | Command::TeamSnipeHere
        | Command::TeamCover | Command::TeamDefend | Command::TeamObject(_) | Command::TeamFollow)
}

impl Squad {
    /// A dev line about the search where feet `at` stand, while a search runs: the sector of the
    /// walk grid's patch under them, as the search itself finds it, or that no patch is there
    pub fn search_at(&self, sim: &Sim, at: V3) -> Option<String> {
        let sweep = self.sweep.as_ref()?;
        let patch = self.nav.as_ref().and_then(|nav| nav.patch_at(sim, at));
        Some(match patch.and_then(|p| sweep.sector_of_patch(p)) {
            Some(s) => sweep.describe_sector(s),
            None => "no walk-grid patch under it: no sector holds it".to_string(),
        })
    }

    pub fn new(nav: Option<Navigation>) -> Squad {
        if let Some(nav) = &nav {
            nav.search_slots(3);
        }
        Squad { nav: nav.map(Rc::new), views: Vec::new(), fallen: Vec::new(), members: Vec::new(), order: Order::Follow, done_said: None, front: 0.0, hurry_until: 0.0, ticks: 0, relocated: 0, observing: false, viewer: usize::MAX, events: Vec::new(), names: Vec::new(), cards: Vec::new(), selected: Vec::new(), team: team::TeamState::default(), go_reach: None, go_within: None, go_straight: None, led: None, asking: None, search_on_order: false, search_ordered: false, awaits_players: false, holds_fire: false, players_seen: false, led_inputs: Vec::new(), others: Vec::new(), go_codes: [f32::NEG_INFINITY; 4], roe_ready: 0.0, scripts: Vec::new(), spots: Vec::new(), pending: Vec::new(), sights: Vec::new(), room_entry: false, said: Vec::new(), told: Vec::new(), caption: None, order_message: None, hold_control: false, contact_called: false, snipers_hold: None, sexes: Vec::new(), pitches: Vec::new(), barks: Barks::default(), thinking: None, start_file: None,
            tactical_on: false, wait_arcs: false, snipe_anywhere: false, walk_through: false, search_hint: false, search_known: false, late_finish: false, late_next: None, late_on: false, late_errand: None, late_given_up: Vec::new(), late_from: None, tactical: None, ready_maps: None, sightings: None, sensing: false, sensed: Vec::new(), last_places: Vec::new(), builds: 0, upkeep: None,
            planner: Planner::new(), lines: Lines::new(), planning: None,
            ai: RainbowAi::Original, switches: Switches::default(), seed: 0, elite: None, stats: Vec::new(), watch: Watch::default(), sweep: None, notice: None, called_off: None,
            #[cfg(test)]
            search_blind: false,
            #[cfg(test)]
            search_as_before: false,
            #[cfg(test)]
            walk_sweeps_blind: false,
            #[cfg(test)]
            inputs: Vec::new() }
    }

    /// Times the squad's decisions from the next tick on (see `thinking`)
    pub fn time_thinking(&mut self) {
        self.thinking.get_or_insert(std::time::Duration::ZERO);
    }

    /// How long the last tick's decisions took by the wall clock, when `time_thinking` asked for it
    pub fn thinking(&self) -> Option<std::time::Duration> {
        self.thinking
    }

    /// How long the last tick's upkeep of the tactical maps and the record took by the wall clock,
    /// when `time_thinking` asked for it and they are kept (see `upkeep`)
    pub fn tactical_upkeep(&self) -> Option<std::time::Duration> {
        self.upkeep
    }

    /// How long the last tick's slice of the planner and of the lines took by the wall clock,
    /// when `time_thinking` asked for it and the maps are kept (see `planning`)
    pub fn tactical_planning(&self) -> Option<(std::time::Duration, std::time::Duration)> {
        self.planning
    }

    /// The paths asked of the maps, while they are kept and built (else none: nothing is asked)
    pub fn planner(&self) -> Option<&Planner> {
        (self.tactical_on && self.tactical.is_some()).then_some(&self.planner)
    }

    pub fn planner_mut(&mut self) -> Option<&mut Planner> {
        (self.tactical_on && self.tactical.is_some()).then_some(&mut self.planner)
    }

    /// The exposure and cover questions asked of the maps, as `planner`
    pub fn lines(&self) -> Option<&Lines> {
        (self.tactical_on && self.tactical.is_some()).then_some(&self.lines)
    }

    pub fn lines_mut(&mut self) -> Option<&mut Lines> {
        (self.tactical_on && self.tactical.is_some()).then_some(&mut self.lines)
    }

    /// The tactical maps, once built (the player's squad only)
    pub fn tactical(&self) -> Option<&TacticalState> {
        self.tactical.as_ref()
    }

    /// This team's record of what its members sensed, once kept
    pub fn sightings(&self) -> Option<&SightingStore> {
        self.sightings.as_ref()
    }

    /// The characters (indices into `Sim::npcs`) the side knows of, which its maps mark, each with whether a man sees it
    /// in full (else only a glimpse, or a heartbeat sensor): whoever any man of any team has in sight
    /// now, and whoever went down while known
    pub fn known(&self) -> Vec<(usize, bool)> {
        let mut out: Vec<(usize, bool)> = Vec::new();
        for &(i, full) in self.fallen.iter().chain(self.views.iter().flat_map(|(_, v)| v)) {
            match out.iter_mut().find(|k| k.0 == i) {
                Some(k) => k.1 |= full,
                None => out.push((i, full)),
            }
        }
        out.sort_unstable_by_key(|k| k.0);
        out
    }

    /// On recon, while the team may not fire, each of its men who carries a heartbeat sensor has it in hand; else it is put away.
    /// The man who throws or sets the charge in a room step keeps his hands for that, and a pane in the way takes the gun.
    /// `player` is the man played, whose hands are his own
    fn hold_sensors(&self, sim: &mut Sim, player: Option<usize>) {
        use crate::equipment::ItemKind::HeartbeatSensor;
        let recon = self.team.mode == crate::plan::RoeMode::Recon && sim.time >= self.watch.free_until;
        let busy = self.team.room_step().and_then(|r| r.thrower);
        for slot in self.members.iter().map(|m| m.slot).filter(|&s| Some(s) != player) {
            let p = &sim.players[slot];
            let wanted = recon && busy != Some(slot) && p.pane_met.is_none() && p.hp > 0.0;
            let free = p.throw.is_none() && !p.equipped_grenade && !p.plunge.holds(sim.time);
            match sim.gadgets.loadout_of(slot).and_then(|l| l.kind()) {
                None if wanted && free => {
                    sim.gadgets.loadout(slot).select_kind(HeartbeatSensor);
                }
                Some(HeartbeatSensor) if !wanted => sim.put_away_gadget(slot),
                _ => {}
            }
        }
    }

    /// Keeps `known` for this tick: each man of the side, the player's (`human`) too, looks in his turn. For the
    /// maps only: nothing anyone does follows from it
    fn note_known(&mut self, sim: &Sim, human: usize) {
        let down = |i: usize| sim.npcs.get(i).is_some_and(|n| n.health.is_dead());
        let sensed = sim.sensed(human).into_iter().map(|i| (i, false));
        let gone: Vec<(usize, bool)> = self.known().into_iter().chain(sensed).filter(|k| down(k.0) && !self.fallen.iter().any(|f| f.0 == k.0)).collect();
        for k in gone {
            if !self.fallen.iter().any(|f| f.0 == k.0) {
                self.fallen.push(k);
            }
        }
        // An elite team is always on its guard
        let alert = |t: &Squad| if t.ai == RainbowAi::Elite { crate::mission::Alertness::Alert } else { t.watch.alert };
        let mut men: Vec<(usize, crate::mission::Alertness)> = self.teams().flat_map(|t| t.members.iter().map(move |m| (m.slot, alert(t)))).collect();
        if !men.iter().any(|m| m.0 == human) {
            men.push((human, alert(self)));
        }
        for t in &self.others {
            if let Some(slot) = t.led.filter(|&s| !men.iter().any(|m| m.0 == s)) {
                men.push((slot, alert(t)));
            }
        }
        self.views.retain(|v| men.iter().any(|m| m.0 == v.0));
        for (k, (slot, alert)) in men.into_iter().enumerate() {
            if (self.ticks + k as u64) % SCAN_EVERY != 0 {
                continue;
            }
            let sees = knows(sim, slot, alert);
            match self.views.iter_mut().find(|v| v.0 == slot) {
                Some(v) => v.1 = sees,
                None => self.views.push((slot, sees)),
            }
        }
    }

    /// Every team's record, by the team's number, the player's team first
    pub fn team_sightings(&self) -> impl Iterator<Item = (u32, &SightingStore)> {
        self.teams().filter_map(|t| t.sightings.as_ref().map(|s| (t.team.number, s)))
    }

    /// Whether the squad's walk grid was read from the cache, and how long it took to have it (ms): for reports only
    pub fn walk_grid_made(&self) -> Option<(bool, f64)> {
        self.nav.as_ref().map(|n| (n.grid_read, n.built_ms))
    }

    /// Makes the tactical maps while the game loads, not in its first tick
    pub fn ready_tactical(&mut self, sim: &Sim) {
        if self.tactical.is_none() && (self.tactical_on || self.ai == RainbowAi::Elite) {
            self.ready_maps = self.nav.as_ref().map(|nav| std::rc::Rc::new(Tactical::build(sim, &nav.grid)));
        }
    }

    /// Build the tactical maps over the squad's walk grid, the cover scan starting nearest player
    /// `human`'s feet, and start every team's record; once only, and only with a grid
    pub fn build_tactical(&mut self, sim: &Sim, human: usize) {
        let Some(nav) = self.nav.clone() else { return };
        if self.tactical.is_some() {
            return;
        }
        let maps = self.ready_maps.take().unwrap_or_else(|| std::rc::Rc::new(Tactical::build(sim, &nav.grid)));
        let origin = sim.players.get(human).filter(|p| p.active).map(|p| p.player.pos);
        let cover = CoverMap::candidates(&nav.grid, &maps.mesh, &maps.rooms, origin, &sim.world);
        self.tactical = Some(TacticalState { maps, cover, nav });
        self.builds += 1;
        self.sightings.get_or_insert_with(SightingStore::new);
        for t in &mut self.others {
            t.sightings.get_or_insert_with(SightingStore::new);
        }
    }

    /// Give every other team the maps the squad built (shared, not built again) and its cover scan
    /// as far as it has gone, so the AI-only teams and the one watched plan as the player's does
    fn share_tactical(&mut self) {
        let Some(st) = self.tactical.as_ref() else { return };
        for t in &mut self.others {
            match t.tactical.as_mut() {
                None => t.tactical = Some(TacticalState { maps: st.maps.clone(), cover: st.cover.clone(), nav: st.nav.clone() }),
                Some(own) if own.cover.progress() != st.cover.progress() => own.cover.clone_from(&st.cover),
                Some(_) => {}
            }
        }
    }

    /// A slice of this team's asked paths and lines over the maps it holds; how long each took by
    /// the wall clock when `timed`
    fn step_planning(&mut self, sim: &Sim, timed: bool) -> (std::time::Duration, std::time::Duration) {
        let (mut paths, mut lines) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
        let Some(st) = self.tactical.as_ref() else { return (paths, lines) };
        let t = timed.then(std::time::Instant::now);
        if !self.planner.idle() {
            let mut shut = vec![false; sim.level.portals().len()];
            for (d, door) in sim.doors.iter().enumerate() {
                if let Some(p) = door.portal.filter(|_| crate::door::counts_shut(&sim.door_states[d])) {
                    shut[p] = true;
                }
            }
            self.planner.set_doors(&shut);
            let budget = self.planner.per_tick;
            self.planner.step(&st.maps.mesh, &st.nav.grid, &sim.world, budget);
        }
        paths = t.map_or(paths, |t| t.elapsed());
        let t = timed.then(std::time::Instant::now);
        if self.lines.waiting() > 0 {
            let rays = self.lines.per_tick.unwrap_or(LINE_RAYS_PER_TICK);
            self.lines.step(sim, &st.cover, rays);
        }
        lines = t.map_or(lines, |t| t.elapsed());
        (paths, lines)
    }

    /// The other teams the squad runs, each as a squad of its own
    pub fn other_teams(&self) -> &[Squad] {
        &self.others
    }

    pub fn members(&self) -> &[Member] {
        &self.members
    }

    pub fn order(&self) -> Order {
        self.order
    }

    /// The selected teammates still on their feet, by slot
    pub fn selected(&self, sim: &Sim) -> Vec<usize> {
        self.selected.iter().copied().filter(|&s| alive(sim, s)).collect()
    }

    /// Say that the operative in `slot` has a woman's voice, or a man's
    pub fn set_sex(&mut self, slot: usize, sex: Sex) {
        self.sexes.retain(|(s, _)| *s != slot);
        self.sexes.push((slot, sex));
    }

    pub fn sex_of(&self, slot: usize) -> Sex {
        self.sexes.iter().find(|(s, _)| *s == slot).map_or(Sex::Male, |(_, x)| *x)
    }

    /// The radio voice pitch of the operative in `slot` (1000 is normal), none when no actor gave one
    pub fn pitch_of(&self, slot: usize) -> Option<f32> {
        self.pitches.iter().find(|(s, _)| *s == slot).and_then(|(_, p)| *p)
    }

    /// The Stealth of the operative in `slot`, of whichever team he is, if his actor's was given
    pub fn stealth_of(&self, slot: usize) -> Option<f32> {
        self.stats.iter().chain(self.others.iter().flat_map(|t| &t.stats)).find(|(s, _)| *s == slot).map(|(_, st)| st.stealth)
    }

    /// Every line the team has said since the last call, due or not
    pub fn take_said(&mut self) -> Vec<Said> {
        std::mem::take(&mut self.said)
    }

    /// The lines the team has said since the last call whose time (`now`) has come, to play
    pub fn take_said_at(&mut self, now: f32) -> Vec<Said> {
        let (due, later): (Vec<Said>, Vec<Said>) = std::mem::take(&mut self.said).into_iter().partition(|s| s.due <= now);
        self.said = later;
        due
    }

    /// The team whose team-only lines are heard: the team of the man viewed, so it follows every change
    /// of the man watched. The stand-in team of a watcher has no number of a real team.
    fn heard_room_team(&self) -> u32 {
        if !self.observing {
            return self.team.number;
        }
        self.others.iter().find(|t| t.has(self.viewer)).map_or(self.team.number, |t| t.team.number)
    }

    /// One deferred clear call when the radio is quiet.
    pub fn take_clear_when_idle(&mut self, idle: bool) -> Option<Said> {
        if !idle {
            return None;
        }
        // A call waits for a quiet radio, and only then is it asked whose team is heard: another team's is dropped
        let heard = self.heard_room_team();
        if self.team.number != heard {
            self.team.room_calls.clear();
        }
        for t in self.others.iter_mut().filter(|t| t.team.number != heard) {
            t.team.room_calls.clear();
        }
        self.team_numbered_mut(heard)?.team.room_calls.pop_front()
    }

    /// The word of the last order (FLASHBANG ROOM, GO CODE ALPHA...), while it is still shown at `now`
    pub fn order_caption(&self, now: f32) -> Option<&str> {
        self.caption.as_ref().filter(|(_, until)| now < *until).map(|(w, _)| w.as_str())
    }

    /// While the last order's word is shown at `now`: the player's message that order set, and when
    /// it ends (none when the order had no word)
    pub fn order_message(&self, now: f32) -> Option<(&str, f32)> {
        self.order_caption(now)?;
        self.order_message.as_ref().map(|(t, until)| (t.as_str(), *until))
    }

    /// The doorway of the team's last room order (or plan step) and its doors, once one is found
    pub fn room_order(&self) -> Option<(team::room::Doorway, &[usize])> {
        self.team.room.as_ref().map(|(d, doors)| (*d, doors.as_slice()))
    }

    pub fn hold_control(&self) -> bool {
        self.hold_control
    }

    pub fn snipers_hold(&self) -> bool {
        // The original AI's mission starts with the snipers on hold; an elite team's starts with them cleared
        self.snipers_hold.unwrap_or(self.ai == RainbowAi::Original)
    }

    /// Sniper control as the strip's button and the modern HUD's line show it: on while the snipers may fire
    pub fn sniper_control(&self) -> bool {
        !self.snipers_hold()
    }

    /// Say what the plan calls the operative in `slot`
    pub fn name(&mut self, slot: usize, name: &str) {
        self.names.retain(|(s, _)| *s != slot);
        self.names.push((slot, name.to_string()));
    }

    /// Say who the plan's operative in `slot` is, for the member page
    pub fn set_card(&mut self, slot: usize, card: MemberCard) {
        self.cards.retain(|(s, _)| *s != slot);
        self.cards.push((slot, card));
    }

    /// Say which actor the plan's operative in `slot` is, in a kit: his card for the member page,
    /// and the sex and pitch of the voice the radio gives him
    pub fn set_actor(&mut self, slot: usize, actor: &crate::actor::Actor, kit: &str) {
        self.set_card(slot, MemberCard::of(actor, kit));
        self.set_sex(slot, actor.sex);
        self.pitches.retain(|(s, _)| *s != slot);
        self.pitches.push((slot, actor.radio_pitch));
    }

    /// Who the plan's operative in `slot` is, if the plan says
    pub fn card_of(&self, slot: usize) -> Option<&MemberCard> {
        self.cards.iter().find(|(s, _)| *s == slot).map(|(_, c)| c)
    }

    /// The caption for taking over `slot`: the plan's name for them, in the caption font's
    /// letters, or their number
    pub fn caption(&self, _sim: &Sim, slot: usize) -> String {
        let who = self.names.iter().find(|(s, _)| *s == slot).map(|(_, n)| caption_name(n)).filter(|n| !n.is_empty());
        format!("You are {}", who.unwrap_or_else(|| format!("Member {}", slot + 1)))
    }

    /// A member's name as captions and tags show it: the plan's name, first name first and without
    /// accents, or "Member n" when he has none
    pub fn name_of(&self, slot: usize) -> String {
        self.names.iter().find(|(s, _)| *s == slot).map(|(_, n)| caption_name(n)).filter(|n| !n.is_empty())
            .unwrap_or_else(|| format!("Member {}", self.number_of(slot).unwrap_or(slot + 1)))
    }

    /// The tag over each selected member, in the order they were selected: "<1> Domingo Chavez"
    pub fn tags(&self, sim: &Sim) -> Vec<(usize, String)> {
        self.selected(sim).into_iter().enumerate().map(|(k, slot)| (slot, format!("<{}> {}", k + 1, self.name_of(slot)))).collect()
    }

    /// A member's number on the team: the first member is 1
    pub fn number_of(&self, slot: usize) -> Option<usize> {
        self.members.iter().position(|m| m.slot == slot).map(|k| k + 1)
    }

    /// The slots of the player's team, the player's and the members', in slot order
    pub fn team_slots(&self, human: usize) -> Vec<usize> {
        // Watching, the team is the one of the operative watched
        if let Some(t) = self.others.iter().find(|t| self.observing && t.has(human)) {
            let mut slots: Vec<usize> = t.members.iter().map(|m| m.slot).chain(t.led).collect();
            slots.sort_unstable();
            return slots;
        }
        let mut slots: Vec<usize> = self.members.iter().map(|m| m.slot).chain([human]).collect();
        slots.sort_unstable();
        slots
    }

    /// The slots of the members of each other team, by team number, in each team's file
    pub fn other_team_slots(&self, human: usize) -> Vec<(u32, Vec<usize>)> {
        let watched = self.watched_at(human);
        self.others.iter().enumerate().filter(|(k, _)| Some(*k) != watched).map(|(_, t)| t).map(|t| (t.team.number, t.led.into_iter().chain(t.members.iter().map(|m| m.slot)).collect())).collect()
    }

    /// Whether every operative of the team, the player's too, is down
    pub fn all_down(&self, sim: &Sim, human: usize) -> bool {
        self.team_slots(human).into_iter().all(|s| !alive(sim, s))
    }

    /// When the player at `human` has fallen, the next living member takes over: who does, if
    /// anyone. When none of their team is up, the leader of the next team with someone up. Nothing
    /// happens while the player stands.
    pub fn hand_over(&mut self, sim: &mut Sim, human: usize) -> Option<usize> {
        if self.observing || alive(sim, human) || (sim.rainbow_deaths && !sim.may_leave(human)) {
            return None;
        }
        // The whole team is down: control goes to the next team with someone up, as the team key does
        self.change(sim, human, "death").or_else(|| self.switch_team_because(sim, human, 1, "death"))
    }

    /// The player at `human` takes over the next living member of the team, and who does, if
    /// there is one. The one they leave joins the file behind the others.
    pub fn switch(&mut self, sim: &mut Sim, human: usize) -> Option<usize> {
        if ended(sim) {
            return None;
        }
        // From a man who is down it is the takeover his death brings
        if sim.rainbow_deaths && !alive(sim, human) {
            return self.hand_over(sim, human);
        }
        self.change(sim, human, "switch")
    }

    fn change(&mut self, sim: &mut Sim, human: usize, why: &'static str) -> Option<usize> {
        // After a man who fell the next up the team's file, which he led, and never one before him
        let to = if sim.rainbow_deaths && !alive(sim, human) {
            self.members.iter().map(|m| m.slot).find(|&s| alive(sim, s))?
        } else {
            next_living(&self.team_slots(human), human, |s| alive(sim, s))?
        };
        // Whoever the player takes over, the team's search ends first: nothing of it goes with them
        self.end_search(sim, "takeover");
        let k = self.members.iter().position(|m| m.slot == to)?;
        self.members.remove(k);
        let yaw = dequantize(sim.players[human].look.0);
        self.members.push(Member::new(human, self.nav.as_deref(), sim.time, yaw));
        // The squad faces as its new leader does, unless it holds or is sent somewhere
        if self.order == Order::Follow {
            self.front = dequantize(sim.players[to].look.0);
        }
        self.events.push(AiEvent::Takeover { t: sim.time, from: human, to, why, team: self.team.number });
        sim.make_own(human, to);
        sim.players[to].message = (self.caption(sim, to), sim.time + CAPTION);
        Some(to)
    }

    /// Put `count` teammates in the game near player `human`, at the spawn points nearest them,
    /// and take them on. Returns their slots.
    pub fn enlist(&mut self, sim: &mut Sim, human: usize, spawns: &[V3], count: usize) -> Vec<usize> {
        let feet = sim.players[human].player.pos;
        let mut near: Vec<V3> = spawns.iter().map(|p| {
            // A spawn point is a little above its floor
            let floor = sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
            [p[0], floor, p[2]]
        }).filter(|p| flat(*p, feet) > 60.0 || (p[1] - feet[1]).abs() > 100.0).collect();
        near.sort_by(|a, b| dist3(*a, feet).total_cmp(&dist3(*b, feet)));
        // The nearest that have a way to the player, if the level has a grid to say
        if let Some(nav) = &self.nav {
            let here = sim.standing_rooms(feet, None).0;
            let joined = |p: &V3| nav.grid.path(&sim.world, *p, &sim.standing_rooms(*p, None).0, feet, &here, &[]).is_some();
            let (reachable, cut_off): (Vec<V3>, Vec<V3>) = near.into_iter().partition(joined);
            near = reachable.into_iter().chain(cut_off).collect();
        }
        self.join(sim, human, near, count)
    }

    /// Take on `count` teammates, at `near` in order and then, if those are too few, beside the player
    fn join(&mut self, sim: &mut Sim, human: usize, mut near: Vec<V3>, count: usize) -> Vec<usize> {
        let feet = sim.players[human].player.pos;
        let yaw = dequantize(sim.players[human].look.0);
        near.truncate(count);
        // With too few points, the rest stand beside the player where there is floor
        let mut ring = 0;
        while near.len() < count && ring < 24 {
            let around = horizontal(yaw + 90.0 + 70.0 * ring as f32);
            let reach = 110.0 + 40.0 * (ring / 5) as f32;
            let at = [feet[0] + around[0] * reach, feet[1], feet[2] + around[2] * reach];
            if let Some(y) = sim.world.ground_at(at[0], at[2], feet[1] + 45.0).filter(|y| (y - feet[1]).abs() <= 45.0) {
                let spot = [at[0], y, at[2]];
                if sim.world.wall_clearance(&Player::new(spot)) >= 0.0 && near.iter().all(|p| flat(*p, spot) > 60.0) {
                    near.push(spot);
                }
            }
            ring += 1;
        }
        let mut slots = Vec::new();
        for spot in near {
            if let Some(slot) = sim.add_player(spot) {
                self.members.push(Member::new(slot, self.nav.as_deref(), sim.time, yaw));
                slots.push(slot);
            }
        }
        sim.coop |= !slots.is_empty();
        slots
    }

    /// Put `count` teammates in the game at `spots`, in order, and take them on: where a plan
    /// starts the player's team. A spot with no floor, in a wall, or on the player is left out,
    /// and teammates the spots do not hold stand beside the player. Returns their slots.
    pub fn enlist_at(&mut self, sim: &mut Sim, human: usize, spots: &[V3], count: usize) -> Vec<usize> {
        self.enlist_at_spots(sim, human, spots, count).into_iter().map(|(slot, _)| slot).collect()
    }

    /// `enlist_at`, saying for each teammate's slot which of `spots` he took, or none for one put
    /// beside the player
    pub fn enlist_at_spots(&mut self, sim: &mut Sim, human: usize, spots: &[V3], count: usize) -> Vec<(usize, Option<usize>)> {
        let feet = sim.players[human].player.pos;
        let (mut near, mut kept): (Vec<V3>, Vec<usize>) = (Vec::new(), Vec::new());
        for (i, p) in spots.iter().enumerate() {
            // A spot is a little above its floor
            let Some(floor) = sim.world.ground_at(p[0], p[2], p[1] + 100.0) else { continue };
            let spot = [p[0], floor, p[2]];
            let clear = sim.world.wall_clearance(&Player::new(spot)) >= 0.0;
            if clear && (flat(spot, feet) > 60.0 || (floor - feet[1]).abs() > 100.0) && near.iter().all(|q| flat(*q, spot) > 30.0) {
                near.push(spot);
                kept.push(i);
            }
        }
        kept.truncate(count);
        // `join` takes the kept spots in order, then puts the rest beside the player
        let slots = self.join(sim, human, near, count);
        slots.into_iter().enumerate().map(|(k, slot)| (slot, kept.get(k).copied())).collect()
    }

    /// Put a team nobody leads in the game: an operative on each of `spots` (a little above their
    /// floor), facing `yaw`, in order. Returns their slots, one for each spot the game has room for.
    pub fn raise_team(&mut self, sim: &mut Sim, spots: &[V3], yaw: f32) -> Vec<usize> {
        let mut slots = Vec::new();
        for p in spots {
            let floor = sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
            let Some(slot) = sim.add_player([p[0], floor, p[2]]) else { break };
            sim.players[slot].look.0 = crate::sim::quantize(yaw);
            self.members.push(Member::new(slot, self.nav.as_deref(), sim.time, yaw));
            slots.push(slot);
        }
        sim.coop |= !slots.is_empty();
        slots
    }

    /// The man in `slot`, who is in the game already, joins the end of the team's file
    pub fn take_in(&mut self, sim: &Sim, slot: usize) {
        self.members.push(Member::new(slot, self.nav.as_deref(), sim.time, dequantize(sim.players[slot].look.0)));
    }

    /// Put the team beside the player again, behind them where there is room: each member on
    /// floor at their level, clear of walls and of one another, with the way to the player open.
    /// They stand facing as the player does, and forget where they were going.
    pub fn place_team(&mut self, sim: &mut Sim, human: usize) {
        let feet = sim.players[human].player.pos;
        let yaw = dequantize(sim.players[human].look.0);
        let waist = [feet[0], feet[1] + 90.0, feet[2]];
        let mut taken: Vec<V3> = vec![feet];
        for k in 0..self.members.len() {
            let mut spot = None;
            'search: for reach in [120.0, 200.0, 300.0, 420.0, 560.0] {
                for turn in [180.0, 150.0, 210.0, 120.0, 240.0, 90.0, 270.0, 60.0, 300.0, 0.0] {
                    let way = horizontal(yaw + turn);
                    let at = [feet[0] + way[0] * reach, feet[1], feet[2] + way[2] * reach];
                    let Some(y) = sim.world.ground_at(at[0], at[2], feet[1] + 45.0).filter(|y| (y - feet[1]).abs() <= 45.0) else { continue };
                    let candidate = [at[0], y, at[2]];
                    let clear = sim.world.body_raycast(waist, way, reach).is_none();
                    if clear && sim.world.wall_clearance(&Player::new(candidate)) >= 0.0 && taken.iter().all(|p| flat(*p, candidate) > 70.0) {
                        spot = Some(candidate);
                        break 'search;
                    }
                }
            }
            // With no room found, it stands where the player does
            let spot = spot.unwrap_or(feet);
            taken.push(spot);
            self.put_member(sim, k, spot, yaw);
        }
        self.order = Order::Follow;
        self.front = yaw;
    }

    /// Put the `k`th member (counting from 0) at `spot`, facing `yaw`, with its route, target and
    /// trouble forgotten
    pub fn put_member(&mut self, sim: &mut Sim, k: usize, spot: V3, yaw: f32) {
        let m = &mut self.members[k];
        sim.players[m.slot].player = Player::new(spot);
        sim.players[m.slot].drop_peek();
        m.gunner.face_now(yaw, 0.0);
        if let Some(n) = m.nav.as_mut() {
            n.interrupt();
        }
        (m.pursuit, m.target, m.listen, m.stuck, m.retries, m.gap, m.backing) = (None, None, None, 0, 0, false, false);
        m.check = (f32::NEG_INFINITY, spot);
        m.path_wait = 0.0;
        m.still_since = sim.time;
    }

    /// The index in `others` of the team of the operative watched
    pub(super) fn watched_at(&self, human: usize) -> Option<usize> {
        if !self.observing {
            return None;
        }
        self.others.iter().position(|t| t.has(human))
    }

    /// Whether `slot` is a man of this team, the player who leads it too
    fn has(&self, slot: usize) -> bool {
        self.led == Some(slot) || self.members.iter().any(|m| m.slot == slot)
    }

    /// The squad the player's view is of: the team of the operative watched while watching, else this
    /// one. What the HUD shows of "my team" (name, rules, order) is read from it, so a change of the
    /// team watched changes the HUD as a change of team in play does.
    pub fn viewed(&self, human: usize) -> &Squad {
        self.watched_at(human).map_or(self, |at| &self.others[at])
    }

    /// The slots of the view's team, the man the view is of first
    pub fn own_slots(&self, human: usize) -> Vec<usize> {
        let mut slots = vec![human];
        slots.extend(self.viewed(human).members.iter().map(|m| m.slot).filter(|&s| s != human));
        slots
    }

    /// An order while watching that the team of the operative watched takes: as in play, it acts on
    /// that team, aimed where the man watched looks; its word, message and voice are the player's.
    fn watched_team_order(&mut self, sim: &mut Sim, human: usize, command: Command, aim: Option<(f32, f32)>, tap: Option<TapKind>) -> &'static str {
        let Some(at) = self.watched_at(human) else { return "none" };
        let text = self.others[at].command_aimed(sim, human, command, aim, tap);
        let t = &mut self.others[at];
        if let Some(c) = t.caption.take() {
            self.caption = Some(c);
        }
        if let Some(m) = t.order_message.take() {
            self.order_message = Some(m);
        }
        self.said.append(&mut t.said);
        text
    }

    /// The search orders while watching: the plain ones mean the team of the operative watched (the
    /// player's own team is nobody's then), the ones with a scope are as they are. Any other order
    /// is none.
    fn observer_search(&self, human: usize, command: Command) -> Option<Command> {
        let watched = || self.others.iter().find(|t| t.has(human)).map(|t| t.team.number);
        match command {
            Command::TeamSearch => Some(Command::TeamsSearch(SearchScope::Team(watched()?), false)),
            Command::TeamSearchCareful => Some(Command::TeamsSearch(SearchScope::Team(watched()?), true)),
            Command::TeamSearchStop => Some(Command::TeamsSearchStop(SearchScope::Team(watched()?))),
            Command::TeamsSearch(..) | Command::TeamsSearchStop(..) => Some(command),
            _ => None,
        }
    }

    /// The last order could not be done, said in these words instead
    pub fn unable(&mut self, sim: &mut Sim, human: usize, words: String) {
        self.caption = Some((words.clone(), sim.time + ORDER_SHOWN));
        self.order_message = Some((words.clone(), sim.time + CAPTION));
        sim.players[human].message = (words, sim.time + CAPTION);
    }

    /// An order from the player, with the view as it is. What to say about it, for the screen, comes
    /// back; it is also put on the player's screen.
    pub fn command(&mut self, sim: &mut Sim, human: usize, command: Command) -> &'static str {
        self.command_aimed(sim, human, command, None, None)
    }

    /// An order from the player. `aim` is the yaw and pitch (degrees) the order is meant for, when
    /// they are not where the view points now: the view at the press of a button whose gesture
    /// took time to tell. `tap` says which gesture it came of, for the telemetry.
    pub fn command_aimed(&mut self, sim: &mut Sim, human: usize, command: Command, aim: Option<(f32, f32)>, tap: Option<TapKind>) -> &'static str {
        // par+: rainbow_ai
        // A team a player sends in must be able to fight (`hold_for_players`)
        if matches!(command, Command::Hold | Command::Regroup | Command::FallIn | Command::Go | Command::Smart | Command::TeamFlash | Command::TeamFrag | Command::TeamBreach
            | Command::TeamSnipe | Command::TeamSnipeHere | Command::TeamCover | Command::TeamDefend | Command::TeamObject(_) | Command::TeamFollow | Command::TeamSkip
            | Command::TeamSearch | Command::TeamSearchCareful | Command::TeamsSearch(..) | Command::GoCode(_)) {
            self.awaits_players = false;
        }
        // Watching, every order is the player's as in play, and goes to the team of the man watched
        // (the original's table); the player's own body gives none. The searches, the go codes, the
        // status report and the control flags are the squad's own, the rest is the watched team's.
        let command = if self.observing {
            match command {
                Command::TeamSearch | Command::TeamSearchCareful | Command::TeamSearchStop => match self.observer_search(human, command) {
                    Some(command) => command,
                    None => return "none",
                },
                Command::TeamsSearch(..) | Command::TeamsSearchStop(..) | Command::GoCode(_) | Command::TeamStatus | Command::TeamHoldControl
                | Command::TeamSniperControl | Command::Observe | Command::Next | Command::TeamPrev | Command::TeamNext => command,
                Command::Hold | Command::Regroup | Command::FallIn | Command::TeamFlash | Command::TeamFrag | Command::TeamBreach | Command::TeamSnipe | Command::TeamSnipeHere
                | Command::TeamCover | Command::TeamDefend | Command::TeamObject(_) | Command::TeamRoe | Command::TeamSpeed | Command::TeamSetMode(_) | Command::TeamSetSpeed(_) | Command::TeamSkip => {
                    return self.watched_team_order(sim, human, command, aim, tap);
                }
                // Of a man only watched they are none; one who leads the team has them as he has them alone
                Command::Go | Command::Smart | Command::Select | Command::TeamFollow if self.led_by(human).is_some() => {
                    return self.watched_team_order(sim, human, command, aim, tap);
                }
                _ => return "none",
            }
        } else {
            command
        };
        let look = Look::new(sim, human, aim);
        let mut picked = "none";
        let mut dynamic: Option<String> = None;
        // A team held after a search is let go by the next order it is given
        if ends_search(command) || matches!(command, Command::TeamSearch | Command::TeamSearchCareful) {
            self.team.search_hold = false;
        }
        let was_searching = self.team.search.is_some();
        let text = match command {
            Command::Hold if self.order == Order::Hold => {
                self.order = Order::Follow;
                "Moving out"
            }
            Command::Hold => {
                self.order = Order::Hold;
                self.front = dequantize(sim.players[human].look.0);
                "Team holds"
            }
            Command::Regroup => {
                self.fall_in(sim);
                "Fall in"
            }
            Command::FallIn => {
                self.fall_in(sim);
                "Fall In"
            }
            // The one who takes over is the caller's to change; see `switch`
            Command::Next => "Switch",
            Command::Go => match self.go_point(sim, human, &look) {
                Ok(point) => {
                    self.send_to(sim, human, point);
                    "Moving out"
                }
                Err(_) => "Can't go there",
            },
            Command::TeamFlash => self.order_step(sim, human, &look, team::OrderKind::Flash),
            Command::TeamFrag => self.order_step(sim, human, &look, team::OrderKind::Frag),
            Command::TeamBreach => self.order_step(sim, human, &look, team::OrderKind::Breach),
            Command::TeamSnipe => self.order_step(sim, human, &look, team::OrderKind::Snipe),
            Command::TeamSnipeHere => self.order_step(sim, human, &look, team::OrderKind::SnipeHere),
            Command::TeamCover => self.order_step(sim, human, &look, team::OrderKind::Cover),
            Command::TeamDefend => self.order_step(sim, human, &look, team::OrderKind::Defend),
            Command::TeamObject(n) => self.order_object(sim, human, n),
            // The observer key is the frame's (`observe`): given here it does nothing
            Command::Observe => "none",
            Command::TeamFollow => {
                let follow = !self.team.follow;
                self.set_follow(follow);
                if follow { "Team: Follow" } else { "Team: Run plan" }
            }
            Command::TeamRoe => {
                dynamic = Some(self.cycle_mode_searching(sim.time));
                "ROE mode"
            }
            Command::TeamSpeed => {
                dynamic = Some(self.cycle_speed_searching(sim.time, sim.plan_execution));
                "ROE speed"
            }
            Command::TeamSetMode(mode) => {
                dynamic = Some(self.set_mode_searching(mode));
                "ROE mode"
            }
            Command::TeamSetSpeed(speed) => {
                dynamic = Some(self.set_speed_searching(speed));
                "ROE speed"
            }
            Command::TeamSearch => self.start_search(sim, false),
            Command::TeamSearchCareful => self.start_search(sim, true),
            Command::TeamSearchStop => self.stop_search(sim, true),
            Command::TeamsSearch(scope, careful) => {
                let text = self.search_teams(sim, scope, careful);
                dynamic = search_run::scope_name(scope).map(|who| format!("{who}: {text}"));
                text
            }
            Command::TeamsSearchStop(scope) => {
                let text = self.stop_teams(sim, scope);
                dynamic = search_run::scope_name(scope).map(|who| format!("{who}: {text}"));
                text
            }
            Command::GoCode(n) => self.give_go_code(sim, n as usize),
            Command::TeamStatus => {
                let lines = self.report(sim, human);
                dynamic = Some(lines.first().cloned().unwrap_or_default());
                for l in &lines[1.min(lines.len())..] {
                    self.events.push(AiEvent::Order { t: sim.time, order: "status", done: true, refused: false, why: l.clone() });
                }
                "Status"
            }
            Command::TeamHoldControl => {
                self.hold_control = !self.hold_control;
                if self.hold_control { "Hold control: on" } else { "Hold control: off" }
            }
            Command::TeamSniperControl => {
                let hold = !self.snipers_hold();
                self.snipers_hold = Some(hold);
                if hold { "Snipers hold" } else { "Snipers fire" }
            }
            Command::TeamSkip => {
                if self.skip_waypoint() { "Waypoint skipped" } else { "No waypoint" }
            }
            // The player changes teams: the caller's to do, as for `Next` (see `switch_team`)
            Command::TeamPrev | Command::TeamNext => "Switch team",
            Command::Select => match self.teammate_under(sim, &look) {
                Some(slot) => {
                    picked = "teammate";
                    self.toggle_selected(slot)
                }
                None => "No one there",
            },
            Command::Smart => match self.smart(sim, human, &look) {
                Smart::Refused => {
                    picked = "refused";
                    "No team"
                }
                Smart::Teammate(slot) => {
                    picked = "teammate";
                    self.toggle_selected(slot)
                }
                Smart::Door(door, point) => {
                    picked = "door";
                    // A door with no doorway to enter by (no room behind it) still stacks the team
                    match self.open_and_clear(sim, door) {
                        Some(text) => text,
                        None => self.stack_at(sim, door, point),
                    }
                }
                Smart::Floor(point) => {
                    picked = "floor";
                    self.send_to(sim, human, point);
                    "Team: Move"
                }
                Smart::Unreachable(what) => {
                    picked = what;
                    "Can't go there"
                }
                Smart::Nothing => {
                    picked = "nothing";
                    self.fall_in(sim);
                    "Fall In"
                }
            },
        };
        // A tap that came of a gesture is told, with what it picked
        if let (Some(kind), Command::Smart | Command::FallIn) = (tap, command) {
            let picked = if command == Command::FallIn { "nothing" } else { picked };
            self.events.push(AiEvent::LbTap { t: sim.time, tap_kind: kind.name(), picked });
        }
        let refused = refused_answer(text);
        let why = match text {
            "No waypoint" => "the plan has no point left to go on to",
            "No team" => "no teammate on his feet to order",
            "No one there" => "no teammate under the crosshair",
            "Can't go there" => "no floor to send them to where the player looks, or no way to it",
            "No door" => "no door where the player looks",
            "No flashbangs" => "no teammate carries a flashbang",
            "No frags" => "no teammate carries a frag grenade",
            "Search is off" => "searching is not on in this game",
            "Can't search here" => "the level has no walk grid to search by",
            "Not searching" => "no search to stop",
            other => other,
        };
        // Any other order to a team that is searching, once it is given (a refused one is not), ends
        // its search; the order has set what the team does, so it holds nothing of the search's
        if was_searching && !refused && (ends_search(command) || (command == Command::Smart && matches!(picked, "door" | "floor" | "nothing"))) {
            self.finish_search_by_order(sim);
        }
        self.events.push(AiEvent::Order { t: sim.time, order: command.name(), done: false, refused, why: why.to_string() });
        self.log_orders(sim, self.events.len() - 1);
        let shown = dynamic.unwrap_or_else(|| text.to_string());
        self.answer(sim, human, command, text, &shown, refused, picked);
        // An order with a word: the HUD shows the word, and this message is the order's
        let worded = self.caption.as_ref().is_some_and(|(_, until)| *until == sim.time + ORDER_SHOWN);
        self.order_message = worded.then(|| (shown.clone(), sim.time + CAPTION));
        sim.players[human].message = (shown, sim.time + CAPTION);
        text
    }

    /// What the team says to an order and what the HUD calls it: a refusal is said as `Cant`, an
    /// order in its own voice line, spoken by the leader of the team that obeys it
    fn answer(&mut self, sim: &Sim, human: usize, command: Command, text: &str, shown: &str, refused: bool, picked: &str) {
        // A search order for other teams is answered by the leader of the first team it is for
        let ordered = match command {
            Command::TeamsSearch(scope, _) | Command::TeamsSearchStop(scope) => self.scope_numbers(scope).into_iter().find_map(|n| self.team_numbered(n).and_then(|t| t.up(sim).first().copied())),
            _ => None,
        };
        let speaker = ordered.or_else(|| self.up(sim).first().copied()).unwrap_or(human);
        let (word, line): (Option<String>, Option<Line>) = if refused {
            // A refusal for want of an item names it; the others are the plain "can't"
            let word = match text {
                "No flashbangs" | "No frags" => text.to_ascii_uppercase(),
                _ => "CAN'T DO THAT".to_string(),
            };
            (Some(word), Some(Line::Cant))
        } else {
            match command {
                Command::Hold if text == "Team holds" => (Some("ALL HOLD".into()), Some(Line::Hold)),
                Command::Hold => (Some("ALL PROCEED".into()), Some(Line::Proceed)),
                Command::Regroup | Command::FallIn => (Some("FALL IN".into()), Some(Line::Regroup)),
                Command::Go => (Some("MOVING OUT".into()), Some(Line::Go)),
                Command::TeamFlash => (Some("FLASHBANG ROOM".into()), Some(Line::Flash)),
                Command::TeamFrag => (Some("FRAG ROOM".into()), Some(Line::Frag)),
                Command::TeamBreach => (Some("BREACH DOOR".into()), Some(Line::Breach)),
                Command::TeamSnipe | Command::TeamSnipeHere => (Some("SNIPE".into()), Some(Line::Snipe)),
                Command::TeamCover => (Some("COVER".into()), Some(Line::Cover)),
                Command::TeamDefend => (Some("DEFEND".into()), Some(Line::Defend)),
                Command::TeamObject(_) => (None, None),
                Command::TeamFollow if self.team.follow => (Some("FOLLOW ME".into()), Some(Line::Follow)),
                Command::TeamFollow => (Some("RUN PLAN".into()), Some(Line::Go)),
                // The one-second hold-off between changes says "Wait": nothing is changed, nothing said
                Command::TeamRoe | Command::TeamSpeed if shown == "Wait" => (None, None),
                Command::TeamRoe | Command::TeamSpeed | Command::TeamSetMode(_) | Command::TeamSetSpeed(_) => (Some(format!("ROE {}", shown.to_ascii_uppercase())), Some(Line::Kind(self.roe_answer(sim)))),
                Command::GoCode(n) => (Some(format!("GO CODE {}", ["ALPHA", "BRAVO", "CHARLIE", "DELTA"][(n as usize).min(3)])), Some(Line::GoCode(n))),
                Command::TeamStatus => (Some("STATUS REPORT".into()), Some(Line::Status)),
                Command::TeamHoldControl if self.ai == RainbowAi::Elite => (Some(text.to_ascii_uppercase()), Some(Line::Ack)),
                // The player's man says that he holds the go codes, or that they are let go
                Command::TeamHoldControl => (Some(text.to_ascii_uppercase()), voice::kind_of(if self.hold_control { "alhld" } else { "algo" }).map(Line::Kind)),
                Command::TeamSkip => (Some("NEXT WAYPOINT".into()), None),
                Command::TeamSearch => (Some("SEARCH".into()), Some(Line::Roger)),
                Command::TeamSearchCareful => (Some("SEARCH CAREFULLY".into()), Some(Line::Roger)),
                Command::TeamSearchStop => (Some("STOP SEARCH".into()), Some(Line::Roger)),
                Command::TeamsSearch(scope, careful) => {
                    let what = if careful { "SEARCH CAREFULLY" } else { "SEARCH" };
                    (Some(search_run::scope_name(scope).map_or(what.to_string(), |who| format!("{}: {what}", who.to_ascii_uppercase()))), Some(Line::Roger))
                }
                Command::TeamsSearchStop(scope) => (Some(search_run::scope_name(scope).map_or("STOP SEARCH".to_string(), |who| format!("{}: STOP SEARCH", who.to_ascii_uppercase()))), Some(Line::Roger)),
                Command::TeamSniperControl if self.snipers_hold() => (Some("SNIPERS HOLD".into()), Some(Line::SnipersHold)),
                Command::TeamSniperControl => (Some("SNIPERS FIRE".into()), Some(Line::SnipersFire)),
                Command::Smart => match picked {
                    // The door order given: open and clear, or the stack where it can't be opened
                    "door" => (Some(text.trim_start_matches("Team: ").to_ascii_uppercase()), Some(Line::Roger)),
                    "floor" => (Some("MOVING OUT".into()), Some(Line::Go)),
                    "nothing" => (Some("FALL IN".into()), Some(Line::Regroup)),
                    _ => (None, None),
                },
                Command::Next | Command::TeamNext | Command::TeamPrev | Command::Select | Command::Observe => (None, None),
            }
        };
        if let Some(word) = word {
            self.caption = Some((word, sim.time + ORDER_SHOWN));
        }
        let roll = (sim.time * 10.0) as u32 + speaker as u32;
        match (command, line) {
            // The status call is the player's own; each other team then answers with its colour
            // and what it is doing, in turn
            (Command::TeamStatus, Some(line)) if !refused => {
                self.said.push(Said { line, speaker: human, roll, then: None, due: 0.0, idle: false });
                self.status_answers(sim, roll);
            }
            // "Hold up" or "standing by" is the player's, and the release is the team leader's
            (Command::Hold, Some(line)) if !refused && line == Line::Hold => self.said.push(Said { line, speaker: human, roll, then: None, due: 0.0, idle: false }),
            // The answer to a change of rules comes a second after, as the original's one-second hold-off ends
            (Command::TeamRoe | Command::TeamSpeed | Command::TeamSetMode(_) | Command::TeamSetSpeed(_), Some(line)) => self.said.push(Said { line, speaker, roll, then: None, due: sim.time + ROE_ANSWER_AFTER, idle: false }),
            // The player's own calls and order lines are in his voice
            (_, Some(line)) if !refused && line.players_own() => self.said.push(Said { line, speaker: human, roll, then: None, due: 0.0, idle: false }),
            (Command::TeamHoldControl, Some(line)) if self.ai != RainbowAi::Elite => self.said.push(Said { line, speaker: human, roll, then: None, due: 0.0, idle: false }),
            (_, Some(line)) => self.said.push(Said { line, speaker, roll, then: None, due: 0.0, idle: false }),
            (_, None) => {}
        }
    }

    /// What the team leader says a second after the rules change: roger, acknowledged or check, a
    /// third of the time each (a roll of 100)
    fn roe_answer(&self, sim: &Sim) -> u8 {
        match (sim.time * 100.0) as u32 % 100 {
            0..=32 => voice::K_ROGER,
            33..=66 => voice::K_ACK,
            _ => voice::K_CHECK,
        }
    }

    /// Each other team's answer to the status call, by the teams' numbers: the leader says the
    /// team's colour and then what it is doing. A team with no one up says nothing,
    /// and the player's own team does not report to its own leader.
    fn status_answers(&mut self, sim: &Sim, roll: u32) {
        let mut teams: Vec<&Squad> = self.others.iter().collect();
        teams.sort_by_key(|t| t.team.number);
        let mut said = Vec::new();
        for t in teams {
            // A player who is all his team has left speaks for it
            let Some(leader) = t.up(sim).first().copied().or(t.led.filter(|&s| alive(sim, s))) else { continue };
            let line = t.line(sim, t.led);
            let slots: Vec<usize> = t.members.iter().map(|m| m.slot).collect();
            let held = sim.hostages_held(t.team.number, &slots);
            let held = (!held.is_empty()).then(|| held.iter().any(|&n| sim.npcs[n].primary));
            if let Some(state) = state_kind(&line, held) {
                said.push(Said { line: Line::Kind(voice::colour_kind(t.team.number)), speaker: leader, roll, then: Some(Line::Kind(state)), due: 0.0, idle: true });
            }
        }
        self.said.extend(said);
    }

    /// What the team has cause to call out, from what changed in the world this tick: a teammate
    /// the player hit says to watch the fire, a terrorist down is called, a hostage down is called.
    /// The caller plays what `take_said_at` gives.
    fn call_out(&mut self, sim: &Sim, human: usize) {
        let roll = (sim.time * 100.0) as u32;
        // Hurt this tick by the player's own shot or blast (the original's check is that the attacker is
        // the controlled actor, and it has no cooldown of its own: the radio drops a repeat while
        // the first is waiting or playing), and still on his feet. A teammate is a member, never
        // the player.
        for &(by, hit) in &sim.player_hits {
            if by == human && hit != human && self.members.iter().any(|m| m.slot == hit) && alive(sim, hit) {
                self.said.push(Said { line: Line::Kind(voice::K_WATCH), speaker: hit, roll, then: None, due: 0.0, idle: false });
            }
        }
        // An operative the AI plays this tick, of any team, the watched man included, who is hit
        // says so on the radio by how he stands after the hit, and every team hears it; the man
        // the player controls has his grunt instead (`Sim::hit_grunts`). Once per hit (the
        // original rolls every frame of a tenth of a second and fires overlapping lines: a
        // defect, fixed). The roll comes from the time and the slot, so the sim's own numbers are
        // not touched.
        for &(hit, state) in &sim.hits_taken {
            if sim.players.get(hit).is_some_and(|p| p.ai_played) {
                let mix = (sim.time * 1000.0) as u32 ^ (hit as u32).wrapping_mul(0x9E37_79B9);
                let roll = mix.wrapping_mul(0x85EB_CA6B) >> 7;
                if let Some(kind) = voice::team_hit_kind(state, roll) {
                    self.said.push(Said { line: Line::Kind(kind), speaker: hit, roll, then: None, due: 0.0, idle: false });
                }
            }
        }
        // A terrorist put down by an operative's bullet: the one who shot him says so, on any team,
        // one of three lines as the original's roll of 100 splits. The player's own operative says
        // nothing (the original's radio drops this line from the one the player controls), and a
        // terrorist felled by no operative's bullet is not called.
        for &(by, npc) in &sim.bullet_kills {
            let terrorist = sim.npcs.get(npc).is_some_and(|n| n.mind.is_some()) && !sim.is_hostage(npc);
            if by != human && terrorist && sim.players.get(by).is_some_and(|p| p.active) {
                let k = match roll % 100 {
                    0..=32 => 0,
                    33..=66 => 1,
                    _ => 2,
                };
                self.said.push(Said { line: Line::Kind(voice::K_TANGO_DOWN + k), speaker: by, roll, then: None, due: 0.0, idle: false });
            }
        }
        // An operative the AI plays who shoots a teammate down owns up to it, once: the man goes down once
        for &(by, down) in &sim.friend_downs {
            if let Some(kind) = voice::kind_of("mur").filter(|_| by != down && sim.players.get(by).is_some_and(|p| p.ai_played)) {
                self.said.push(Said { line: Line::Kind(kind), speaker: by, roll, then: None, due: 0.0, idle: false });
            }
        }
        let hostages = sim.npcs.iter().enumerate().filter(|(i, n)| n.health.is_dead() && sim.is_hostage(*i)).count();
        let seen = self.barks.down.replace(hostages);
        let Some(was_hostages) = seen else { return };
        let Some(&caller) = self.up(sim).first() else { return };
        if hostages > was_hostages {
            self.said.push(Said { line: Line::Kind(voice::K_HOSTAGE_DOWN), speaker: caller, roll, then: None, due: 0.0, idle: false });
        }
    }

    /// The first operative to see a terrorist in the mission says so on the radio, once for all teams, and every team
    /// hears it. When that is the man the player plays, `player`, nothing is said and no one says it later
    fn first_contact(&mut self, sim: &Sim, player: Option<usize>) {
        if self.contact_called {
            return;
        }
        if player.is_some_and(|h| alive(sim, h) && !scan(sim, h, sim.eye(h), dequantize(sim.players[h].look.0), false).is_empty()) {
            self.contact_called = true;
            return;
        }
        let teams = std::iter::once(&self.members).chain(self.others.iter().map(|t| &t.members));
        let Some(speaker) = teams.flatten().find(|m| alive(sim, m.slot) && !m.seen.is_empty()).map(|m| m.slot) else { return };
        self.contact_called = true;
        // (a roll from the time and the slot, so the sim's own numbers are not touched)
        let roll = ((sim.time * 1000.0) as u32 ^ (speaker as u32).wrapping_mul(0x9E37_79B9)).wrapping_mul(0x85EB_CA6B) >> 7;
        if let Some(kind) = voice::kind_of(["cont", "sight"][roll as usize % 2]) {
            self.said.push(Said { line: Line::Kind(kind), speaker, roll, then: None, due: 0.0, idle: false });
        }
    }

    /// Fall in on the player
    fn fall_in(&mut self, sim: &Sim) {
        self.cancel_orders();
        self.order = Order::Follow;
        self.hurry_until = sim.time + 8.0;
    }

    /// Logs that the `order` to `point` is done, once for the point
    pub(crate) fn say_done(&mut self, now: f32, order: &'static str, point: V3) {
        if self.done_said != Some(point) {
            self.done_said = Some(point);
            self.events.push(AiEvent::Order { t: now, order, done: true, refused: false, why: String::new() });
        }
    }

    /// The first member goes to `point` and holds there, and the rest follow it
    fn send_to(&mut self, sim: &Sim, human: usize, point: V3) {
        self.cancel_orders();
        let feet = sim.players[human].player.pos;
        self.front = yaw_of(sub(point, feet));
        self.done_said = None;
        self.order = Order::Go { point, reached: false };
        self.team.note_player_sent();
    }

    /// Stack the team up at `door`: the first member to `point`, on the player's side of it, and the
    /// rest in file behind, all facing the door
    fn stack_at(&mut self, sim: &Sim, door: usize, point: V3) -> &'static str {
        self.cancel_orders();
        self.front = yaw_of(sub(sim.doors[door].center(0.0), point));
        self.done_said = None;
        self.order = Order::Stack { door, point, reached: false };
        self.team.note_player_sent();
        "Team: Stack Up"
    }

    /// Selects `slot`, or lets him go if he is selected
    fn toggle_selected(&mut self, slot: usize) -> &'static str {
        match self.selected.iter().position(|&s| s == slot) {
            Some(i) => {
                self.selected.remove(i);
                "Deselected"
            }
            None => {
                self.selected.push(slot);
                "Selected"
            }
        }
    }

    /// The teammate on his feet that `look` has the crosshair on, if no wall is between
    fn teammate_under(&self, sim: &Sim, look: &Look) -> Option<usize> {
        let up: Vec<usize> = self.members.iter().map(|m| m.slot).filter(|&s| alive(sim, s)).collect();
        teammate_at(sim, &up, look.eye, look.dir)
    }

    /// What the smart command means for where the player looks: the first of these that holds. No
    /// teammate on his feet: nothing to order. A teammate under the crosshair. A door under it (an open door only where its leaf is). A
    /// floor point away from the player's feet. A door ahead, as a use press would find it. Else
    /// nothing, and the team falls in.
    fn smart(&mut self, sim: &Sim, human: usize, look: &Look) -> Smart {
        if !self.members.iter().any(|m| alive(sim, m.slot)) {
            return Smart::Refused;
        }
        if let Some(slot) = self.teammate_under(sim, look) {
            return Smart::Teammate(slot);
        }
        let feet = sim.players[human].player.pos;
        if let Some(door) = door_under_crosshair(sim, look.eye, look.dir) {
            return self.stack_up(sim, door, feet);
        }
        match self.go_point(sim, human, look) {
            Ok(point) if flat(point, feet) >= NEAR_FEET => return Smart::Floor(point),
            Ok(_) | Err(GoFail::NoPoint) => {}
            Err(GoFail::NoRoute) => return Smart::Unreachable("floor"),
        }
        // A door ahead that is open is no place to stack: the way through it is the floor beyond
        match sim.door_looked_at(look.eye, look.dir) {
            Some(door) if !sim.smart_aim || door_shut(sim, door) => self.stack_up(sim, door, feet),
            _ => Smart::Nothing,
        }
    }

    /// The stack point at `door` for a player at `feet`, with a way to it for the first member
    fn stack_up(&mut self, sim: &Sim, door: usize, feet: V3) -> Smart {
        let found = door_stack_point(sim, self.nav.as_deref(), door, feet);
        match found.and_then(|p| self.route_first(sim, feet, p)) {
            Some(point) => Smart::Door(door, point),
            None => Smart::Unreachable("door"),
        }
    }

    /// The floor point the player looks at, as a place to send the first member to
    fn go_point(&mut self, sim: &Sim, human: usize, look: &Look) -> Result<V3, GoFail> {
        let feet = sim.players[human].player.pos;
        let found = resolve_go_point(sim, self.nav.as_deref(), look.eye, look.dir, feet, look.yaw).ok_or(GoFail::NoPoint)?;
        self.route_first(sim, feet, found).ok_or(GoFail::NoRoute)
    }

    /// `found`, or a place on the way from `feet` to it that the first living member has a route
    /// to. None when there is no member on his feet or no such place. A level with no grid has no
    /// routes to ask about, and `found` stands.
    fn route_first(&mut self, sim: &Sim, feet: V3, found: V3) -> Option<V3> {
        let first = self.members.iter_mut().find(|m| alive(sim, m.slot))?;
        // Nothing to send the member by without a route
        let (Some(map), Some(n)) = (self.nav.as_deref(), first.nav.as_mut()) else { return Some(found) };
        let from = sim.players[first.slot].player.pos;
        let mut routed = None;
        for share in [1.0, 0.75, 0.5, 0.25] {
            let candidate = if share == 1.0 { found } else {
                let p = [0, 1, 2].map(|k| feet[k] + (found[k] - feet[k]) * share);
                match nearest_grid_floor(map, p, GO_ON_GRID) {
                    Some(p) => p,
                    None => continue,
                }
            };
            if n.route(map, sim, from, candidate, sim.time) {
                routed = Some(candidate);
                break;
            }
        }
        n.interrupt();
        routed
    }

    /// When one of the team was last hit: any of its members or the player it follows (at `human`),
    /// the dead with the living. A man's first look only gives his health.
    fn note_hurt(&mut self, sim: &Sim, human: usize) {
        let ours = self.members.iter().map(|m| m.slot).chain((human < sim.players.len()).then_some(human));
        let hps: Vec<(usize, f32)> = ours.map(|s| (s, sim.players[s].hp)).collect();
        if hps.iter().any(|&(s, hp)| self.team.hps.iter().any(|&(o, was)| o == s && hp < was - 0.01)) {
            self.team.hurt_at = sim.time;
        }
        self.team.hps = hps;
    }

    /// Whether the team was fired upon just now, which lets a team on recon fire back
    fn fired_upon(&self, now: f32) -> bool {
        now - self.team.hurt_at < RETURN_FIRE
    }

    /// Tells the sim where each of the team counts as being, for the step back (`body_clearance`)
    pub(crate) fn tell_sent(&self, sim: &mut Sim) {
        for (k, m) in self.members.iter().enumerate() {
            // His place of cover, post or stack; else where his orders or the man he follows have him
            let mut places: Vec<(V3, f32)> = self.spots.iter().filter(|s| s.slot == m.slot).map(|s| (s.at, team::SPOT_ARRIVE)).collect();
            places.extend(m.refuge.map(|r| (r.at, team::SPOT_ARRIVE)));
            places.extend(self.elite_places(k));
            if places.is_empty() {
                places.extend(m.sent);
            }
            sim.sent_to(m.slot, crate::sim::clearance::Told { places, aims: m.target.is_some() });
        }
    }

    /// Give each member its input for this tick, and say who is put somewhere else
    fn think(&mut self, sim: &Sim, human: usize) -> Thought {
        let now = sim.time;
        self.ticks += 1;
        self.team.leader_waits = false;
        self.note_hurt(sim, human);
        // A bullet's stun kicked their aim at the last tick: each gunner starts from where it now points
        for m in &mut self.members {
            m.gunner.take_kick(sim, m.slot);
        }
        if let Some(st) = self.elite.as_mut() {
            st.take_kicks(sim);
        }
        if self.ai == RainbowAi::Elite {
            return self.think_elite(sim, human);
        }
        let mut thought = Thought { inputs: vec![Input::default(); sim.players.len()], free: Vec::new(), follows: Vec::new(), moves: Vec::new(), door_aims: Vec::new() };
        let leader = sim.players.get(human).filter(|p| p.active && p.respawn_at.is_none());
        if let (Some(p), Order::Follow) = (leader, self.order) {
            self.front = dequantize(p.look.0);
        }
        let brain = sim.original_brain;
        let mut members = std::mem::take(&mut self.members);
        let up: Vec<usize> = (0..members.len()).filter(|&k| alive(sim, members[k].slot)).collect();
        // The man played leads the file, unless the team goes to a point
        let human_leads = leader.is_some() && !matches!(self.order, Order::Go { .. } | Order::Stack { .. });
        for (k, m) in members.iter_mut().enumerate() {
            if !up.contains(&k) {
                m.doing = Doing::Down;
                m.glance = None;
                // Up again he has no one in his sights, and takes aim as anew
                if sim.held_auto {
                    (m.target, m.pressed) = (None, false);
                }
                // Nor does anything of the fight he was in go with him
                if sim.fight_on_the_move {
                    (m.target, m.lost_at, m.look, m.ran, m.blank, m.fol.forward) = (None, None, None, false, false, false);
                }
            }
        }
        // By the original's rules a member reads its stats (50 where the plan gives none) and
        // plays its gunner with the original's turn cap and no wander of its own
        if brain {
            for &k in &up {
                let m = &mut members[k];
                let st = self.stats.iter().find(|(s, _)| *s == m.slot).map_or_else(crate::sim::brain::skill::Stats::default, |(_, s)| *s);
                m.stats = Some((st.assault, st.sniper, st.self_control));
                m.gunner.set_skill(Member::original_skill(m.slot));
            }
        }

        if brain && self.ai == RainbowAi::Elite {
            look_at_grenades(sim, &mut self.watch, &mut members, &up, now);
        } else if brain {
            see_grenades(sim, &mut members, &up, self.watch.alert, now);
        }

        // Who each fights: its own target while it sees it and no one before it has it, else
        // the nearest not yet taken, and only when all are taken, one that is
        let mut taken: Vec<usize> = Vec::new();
        let mut glimpsed = false;
        for &k in &up {
            // What the others of the team have as their targets now (the original asks each member)
            let theirs: Vec<usize> = if brain { up.iter().filter(|&&j| j != k).filter_map(|&j| members[j].target.map(|t| t.npc)).collect() } else { Vec::new() };
            let m = &mut members[k];
            let st = &sim.players[m.slot];
            if st.hp < m.hp - 0.01 {
                m.hit_at = now;
                if m.hp.is_finite() {
                    m.hurt_at = now;
                }
            }
            m.hp = st.hp;
            let eye = sim.eye(m.slot);
            let all_round = now - m.hit_at < RETURN_FIRE;
            // By the original's rules every man looks every tick
            let rule = brain && sim.fight_on_the_move;
            m.blank = false;
            let turn = rule || (self.ticks + k as u64) % SCAN_EVERY == 0 || (m.target.is_some() && (self.ticks + k as u64) % 2 == 0);
            let seen: Vec<Sighting> = if turn {
                let mut found = if brain {
                    let (found, glimpse) = scan_by_alert(sim, m.slot, eye, m.gunner.facing(), all_round, self.watch.alert);
                    glimpsed |= glimpse;
                    found
                } else {
                    scan(sim, m.slot, eye, m.gunner.facing().0, all_round)
                };
                // Who sits behind armor his rounds do nothing to is no one to fight
                found.retain(|s| !sim.behind_armor(m.slot, s.npc, eye, s.aim));
                let seen: Vec<usize> = found.iter().map(|s| s.npc).collect();
                if sim.fight_log.is_some() {
                    self.sights.extend(seen.iter().filter(|i| !m.seen.contains(i)).map(|&i| (m.slot, i, true)));
                    self.sights.extend(m.seen.iter().filter(|i| !seen.contains(i)).map(|&i| (m.slot, i, false)));
                }
                m.seen = seen;
                found
            } else {
                m.seen.iter().filter_map(|&i| sighting_to(sim, eye, i, sight_cap(sim))).filter_map(|s| in_reach(sim, m.slot, eye, s)).collect()
            };
            if self.sensing {
                self.sensed.extend(seen.iter().map(|s| (m.slot, s.npc, [s.aim[0], s.floor, s.aim[2]])));
            }
            let held_before = m.target.map(|t| t.npc);
            let seen_before = m.target.map(|t| t.seen_at);
            let pick = if brain {
                // The original keeps the target it has while it sees it; else takes the first it
                // saw that no teammate has, and only when all are taken, the last of them
                m.order.retain(|n| seen.iter().any(|s| s.npc == *n));
                for s in &seen {
                    if !m.order.contains(&s.npc) {
                        m.order.push(s.npc);
                    }
                }
                let sight = |n: &usize| seen.iter().find(|s| s.npc == *n);
                m.target.and_then(|t| seen.iter().find(|s| s.npc == t.npc))
                    .or_else(|| m.order.iter().filter(|n| !theirs.contains(n)).find_map(sight))
                    .or_else(|| m.order.iter().rev().find_map(sight))
            } else {
                let keep = m.target.and_then(|t| seen.iter().find(|s| s.npc == t.npc && !taken.contains(&s.npc)));
                keep
                    .or_else(|| seen.iter().filter(|s| !taken.contains(&s.npc)).min_by(|a, b| a.dist.total_cmp(&b.dist)))
                    .or_else(|| m.target.and_then(|t| seen.iter().find(|s| s.npc == t.npc)))
                    .or_else(|| seen.iter().min_by(|a, b| a.dist.total_cmp(&b.dist)))
            };
            match pick {
                Some(s) => {
                    taken.push(s.npc);
                    m.target = Some(Held { npc: s.npc, aim: s.aim, seen_at: now });
                    m.part = part_at(sim, s.npc, s.aim);
                    m.lost_at = None;
                }
                // Under `Sim::fight_on_the_move` he goes on with a man who has become a glimpse, while his gun is on him
                None if brain && sim.fight_on_the_move && m.target.and_then(|t| still_glimpsed(sim, m, eye, t.npc, self.watch.alert)).is_some() => {
                    if let Some(t) = m.target.and_then(|t| still_glimpsed(sim, m, eye, t.npc, self.watch.alert)) {
                        m.target = Some(Held { npc: t.npc, aim: t.aim, seen_at: now });
                        m.part = part_at(sim, t.npc, t.aim);
                    }
                }
                // Under the rule a man out of sight is held for the one tick the line broke in, aimed at where he is
                // now; in the next he is let go. A man who fell or gave up is let go at once
                None if rule => {
                    if let Some(t) = m.target {
                        match sighting_to(sim, eye, t.npc, sight_cap(sim)).filter(|_| now - t.seen_at < 1.5 * TICK) {
                            Some(s) => {
                                m.lost_at = Some((t.aim, t.seen_at));
                                m.target = Some(Held { aim: s.aim, ..t });
                                m.part = part_at(sim, s.npc, s.aim);
                            }
                            None => {
                                m.target = None;
                                m.gunner.stand_down();
                                m.blank = true;
                            }
                        }
                    }
                }
                None if m.target.is_some_and(|t| now - t.seen_at > LOSE_AFTER) => {
                    m.target = None;
                    m.gunner.stand_down();
                }
                None => {}
            }
            // Found again after a tick without him, he is a new man to the gun: the reaction wait and the pull start anew
            let again = rule && seen_before.is_some_and(|at| now - at > 1.5 * TICK) && m.target.is_some_and(|t| t.seen_at == now);
            if again {
                m.pulled_on = usize::MAX;
            }
            if brain && (again || m.target.map(|t| t.npc) != held_before) {
                m.on_target_since = now;
            }
        }

        // A man who has an enemy this tick is off his work this tick: the use key comes up before it is pressed
        if sim.fight_on_the_move && brain {
            self.scripts.retain(|s| !(s.as_he_is && members.iter().any(|m| m.slot == s.slot && m.target.is_some())));
        }

        // By the original's rules the team shares one alertness: a member that sees a terrorist in
        // full puts every member on Alert, a glimpse or a sound makes it Ready, and Ready for long
        // with nothing new it is Bored again. Its memory is the terrorists' own table of five.
        // Whether a terrorist it has seen has one of the team as its aim target opens the
        // weapons-free window.
        if brain {
            let saw_full = up.iter().any(|&k| !members[k].seen.is_empty());
            let heard = std::mem::take(&mut self.watch.heard);
            let was = self.watch.alert;
            self.watch.alert = crate::sim::original_ai::team_alert(was, saw_full, glimpsed, heard, self.watch.ready_since, now);
            if self.watch.alert == crate::mission::Alertness::Ready && was != crate::mission::Alertness::Ready {
                self.watch.ready_since = now;
            }
            for &k in &up {
                for &n in &members[k].seen {
                    if let Some(npc) = sim.npcs.get(n) {
                        // One entry for a terrorist, wherever it has gone
                        self.watch.known.retain(|e| !(e.sign == crate::sim::terrorist::Sign::Seen && e.who == Some(n)));
                        crate::sim::terrorist::remember_as(&mut self.watch.known, crate::sim::terrorist::Sign::Seen, Some(n), npc.pos, now, sim.original_hearing);
                    }
                }
            }
            // By the original's hearing rules the team's slots are an operative's: kept 15 seconds
            crate::sim::terrorist::forget_old(&mut self.watch.known, now, sim.original_hearing, |n| sim.npcs.get(n).is_none_or(|n| n.health.is_dead()));
            let friends: Vec<usize> = up.iter().map(|&k| members[k].slot).chain([human]).collect();
            let aimed_at = self.watch.known.iter().any(|e| {
                e.sign == crate::sim::terrorist::Sign::Seen
                    && e.who.and_then(|n| sim.npcs.get(n)).and_then(|n| n.mind.as_ref()).is_some_and(|m| m.target.is_some_and(|t| friends.contains(&t)))
            });
            if aimed_at {
                self.watch.free_until = now + crate::sim::original_ai::WEAPONS_FREE;
            }
        }
        let weapons_free = now < self.watch.free_until;
        let alert = self.watch.alert;
        // A team on recon fires only when fired upon: when one of it was hit just now
        let fired_upon = self.fired_upon(now);
        let recon = self.team.mode == crate::plan::RoeMode::Recon;
        let gait = self.forced_gait();
        // While the team clears a room a man with a target stays on his place in the clear: he walks to it and fires as he
        // goes. On a post's step or a room order's work he does the same, unless he had already stopped to fight
        let (clearing, walks_on) = (self.clearing_a_room(sim), self.walks_on(sim));
        let mut reached = false;
        for (rank, &k) in up.iter().enumerate() {
            let slot = members[k].slot;
            let feet = sim.players[slot].player.pos;
            let eye = sim.eye(slot);
            // With the team rules a man takes on a terrorist only when his team's mode lets him shoot; else he goes on with his plan
            let quiet = sim.players[slot].arms.weapon().is_some_and(|w| w.suppressed);
            let may_fire = !brain || match self.team.snipe().and_then(|s| s.entries.iter().find(|e| e.slot == slot)) {
                // At a Snipe step the team's mode is not asked: a shooter goes by sniper control, and he and the guards
                // beside him may all fire while the window is open
                Some(e) => weapons_free || (e.shooter && !self.snipers_hold()),
                None => crate::sim::original_ai::may_fire_roe(self.team.mode, quiet, weapons_free),
            };
            // A man on a ladder skips the look and runs once he is off it
            if let Some(mut s) = members[k].shun {
                let on_ladder = sim.players[slot].ladder.is_some();
                if on_ladder {
                    (s.look_until, members[k].grenade_look) = (now, None);
                }
                members[k].shun = (now < s.give_up).then_some(s);
                if now >= s.look_until && !on_ladder && now < s.give_up {
                    let mates: Vec<_> = members.iter().enumerate().filter(|&(j, _)| j != k).filter_map(|(_, m)| m.refuge?.point).collect();
                    let m = &mut members[k];
                    (m.shun, m.refuge, m.fighting) = (None, None, false);
                    m.run_to_cover(sim, s.at, s.at, None, &mates, now);
                    if let Some(r) = m.refuge.as_mut() {
                        r.grenade = true;
                    }
                }
            }
            if members[k].refuge.is_some_and(|r| r.grenade) {
                // (no new run out of a fight while he is at it)
                members[k].step_refuge(sim, false, false, &[], now);
            } else if brain && !clearing && !self.snipe_shooter(slot) && !self.scripts.iter().any(|s| s.slot == slot) {
                let silent = matches!(self.team.mode, crate::plan::RoeMode::SilentEngage | crate::plan::RoeMode::Recon);
                let mates: Vec<_> = members.iter().enumerate().filter(|&(j, _)| j != k).filter_map(|(_, m)| m.refuge?.point).collect();
                // (walking on, he starts no run to cover out of a fight he is not in)
                let fights = may_fire && !(walks_on && !members[k].fighting);
                members[k].step_refuge(sim, fights, silent, &mates, now);
            } else {
                members[k].refuge = None;
            }
            let refuge = members[k].refuge;
            members[k].may_fight = may_fire;
            // A member a step puts at a spot of its own goes there, and faces what the step says
            let spot = refuge.map(|r| team::Spot { slot, at: r.at, face: r.face, pitch: false }).or_else(|| self.spots.iter().find(|s| s.slot == slot).copied());
            let pace = if let Some(s) = spot {
                Some(Pace::at_point(s.at, yaw_of(sub(s.face, s.at))))
            } else if rank == 0 {
                match self.order {
                    Order::Go { point, .. } | Order::Stack { point, .. } => Some(Pace::at_point(point, self.front)),
                    _ => leader.map(|p| Pace::of(sim, p)),
                }
            } else {
                Some(Pace::of(sim, &sim.players[members[up[rank - 1]].slot]))
            };
            // Sent to a point, the first holds there once it is there; one that is knocked off it,
            // or comes to take its place, goes back
            let hold = spot.is_none() && (pace.is_none() || match self.order {
                // By the original's rules a hold stops at once only the man who follows the player;
                // behind a man the AI plays they close up to their places and stand there
                Order::Hold => !brain || (rank == 0 && human_leads),
                Order::Go { reached: true, .. } | Order::Stack { reached: true, .. } => rank == 0 && pace.is_some_and(|p| flat(feet, p.at) <= 3.0 * POINT_ARRIVE),
                _ => false,
            });
            let follower = up.get(rank + 1).map(|&f| (sim.players[members[f].slot].player.pos, members[f].stuck));
            // By the original's team rules a member that follows a man (not one sent to a point or a spot, not one
            // holding, not in a room search, and not up a ladder or behind a man on one) goes by the follow step:
            // it stands near the man, walks to the spot beside him, or walks his trail
            let front = if rank > 0 { members[up[rank - 1]].slot } else { human };
            let follows = brain && !hold && spot.is_none() && self.team.search.is_none() && pace.is_some_and(|p| !p.point)
                && sim.players[slot].ladder.is_none() && sim.players.get(front).is_some_and(|p| p.ladder.is_none());
            if brain && sim.players.get(front).is_some_and(|p| p.ladder.is_some()) {
                members[k].fol.trail.break_walk();
            }
            members[k].on_follow = !hold && spot.is_none() && self.team.search.is_none() && pace.is_some_and(|p| !p.point);
            let fstep = if follows {
                let front_side = if rank == 0 || (rank == 1 && !human_leads) { 0 } else { members[up[rank - 1]].fol.side };
                let front_way = if rank > 0 { members[up[rank - 1]].fol.way } else { None };
                let place = rank + usize::from(human_leads);
                // A man of the team has his keys for this tick already; the player's are read from the last
                let front_held = (rank > 0).then(|| { let i = &thought.inputs[front]; i.forward || i.back || i.left || i.right });
                let ctx = follow::Ctx {
                    sim, feet, front, man: follow::Man::player(sim, front, front_held), front_side, front_way,
                    level: follow::team_level(self.team.mode, self.team.speed),
                    speed: self.team.speed,
                    place,
                    count: up.len() + usize::from(human_leads),
                    // (not while the route has just found no way: then the straight one is all there is)
                    no_straight: now < members[k].no_direct_until && now >= members[k].path_wait,
                    followed_hostage: false,
                    followers_run: sim.followers_run, me_hostage: false, hold: false,
                };
                thought.follows.push(slot);
                Some(follow::step(&mut members[k].fol, &ctx))
            } else {
                None
            };
            let m = &mut members[k];
            m.gunner.advance();

            let (d, dy) = pace.map_or((0.0, 0.0), |p| (flat(feet, p.at), (feet[1] - p.at[1]).abs()));
            // A step's leg that needs him nearer than the order's own reach is walked to the end
            let leg_reach = self.go_within.filter(|&(at, _)| pace.is_some_and(|p| p.at == at)).map_or(f32::INFINITY, |(_, within)| within);
            let arrive = if spot.is_some() { team::SPOT_ARRIVE } else if pace.is_some_and(|p| p.point) { if rank == 0 { self.go_reach.unwrap_or(POINT_ARRIVE).min(leg_reach) } else { POINT_ARRIVE } } else { WAIT_WITHIN };
            m.sent = pace.map(|p| (p.at, arrive));
            let near = match fstep {
                Some(f) => f == follow::Step::Stand,
                None => near_follow(sim, m, pace, spot.is_some(), d, dy, arrive),
            };
            // Left far behind the one it follows, which is told of once for each time
            let following = !hold && pace.is_some_and(|p| !p.point);
            if following && d > GAP_AT && !m.gap {
                m.gap = true;
                self.events.push(AiEvent::MemberGap { t: now, slot, distance: d });
            } else if m.gap && (!following || d < GAP_AT * 0.75) {
                m.gap = false;
            }
            if rank == 0 && near && spot.is_none() && matches!(self.order, Order::Go { reached: false, .. } | Order::Stack { reached: false, .. }) {
                reached = true;
            }
            // It waits for one far behind it only once it has caught up with the one it follows, and
            // not for one that is stuck, which is put right by its own means
            // (a plan's leader on his way waits for nobody: a regroup, a door or a post gathers his men)
            let straggled = fstep.is_none() && !(rank == 0 && self.go_reach.is_some()) && !hold && spot.is_none() && d <= RUN_BEYOND && follower.is_some_and(|(at, stuck)| flat(feet, at) > STRAGGLER && stuck < 2);
            // Under the rule he looks to where he lost his man, when that is outside his view
            if let Some((at, seen_at)) = m.lost_at.filter(|_| brain && sim.fight_on_the_move && m.target.is_none() && !m.blank) {
                let half = if sim.operative_sight {
                    crate::sim::terrorist::view_through(alert, sim.sight, if sim.weapon_zooms { sim.magnification(slot) } else { 1.0 }).0.to_degrees()
                } else {
                    FIELD
                };
                let facing = m.gunner.facing().0;
                if now - seen_at >= LOOK_FRESH || start_look(sim, m, self.seed, facing, half, false, at, now - seen_at, true) {
                    m.lost_at = None;
                }
            }
            let stands_to_look = m.look.is_some_and(|l| l.stands && now <= l.until);
            let held = m.target.filter(|_| may_fire && !m.takes_refuge());
            let engaged = held.is_some();
            // By the original's rules a member with a target stands and fights wherever it is
            let walking_on = clearing || (walks_on && !m.fighting);
            let fight_here = engaged && !walking_on && (brain || pace.is_none_or(|p| p.point || d <= LEASH));
            m.fighting = fight_here || (m.fighting && m.takes_refuge());
            // Told to look at a grenade, it crouches and faces it where it stands
            let looking = m.grenade_look.filter(|&(_, until)| brain && now < until).map(|(at, _)| at);
            let stay = hold || near || straggled || fight_here || looking.is_some() || stands_to_look || m.blank;
            if rank == 0 {
                self.team.leader_waits = straggled && !near && !fight_here && looking.is_none();
            }
            // Where the follow step walks it by its own keys, and where by the route
            let walk = match fstep {
                Some(follow::Step::Walk { target, keys, run, press }) if !stay => Some((target, keys, run, press)),
                _ => None,
            };
            let goal = match fstep {
                Some(follow::Step::Path { goal }) => Some(goal),
                _ => None,
            };
            if pace.is_some_and(|p| p.moving) {
                m.still_since = now;
            }
            let pace_still = pace.is_some_and(|p| !p.moving) && now - m.still_since >= CROUCH_AFTER;

            let mut input = Input { run: true, ..Input::default() };
            let mut dodging = false;
            // At a spot of a step's it stands, as the original's stack does
            // With the original's team rules he takes the posture of the man in front and no other
            input.crouch = !hold && spot.is_none() && (pace.is_some_and(|p| p.crouched) || (!brain && near && pace_still && !engaged));
            // A hold ends here and nowhere else (`Member::end_hold`)
            let stunned = sim.held_auto && (now < sim.players[slot].stunned_until || sim.held_by_stun(crate::sim::Actor::Player(slot)));
            if brain {
                m.end_hold(sim, stunned);
            }
            // (the stock team's man shoots an enemy he has while he looks)
            if let Some(h) = held.filter(|_| looking.is_none() || self.ai != RainbowAi::Elite) {
                // By the original's rules he fires only once his gun has come round right onto the target
                let on_it = brain && m.gunner.aim_straight(eye, h.aim, crate::sim::original_ai::TURN_CAP, sim.look_limit(slot));
                let mut shot = if brain { Input::default() } else { m.gunner.shoot_at(sim, slot, h.npc, h.aim) };
                // With a friend in the line it holds its fire, and steps aside for a clear shot
                let blocked = friend_blocking(sim, slot, eye, h.aim);
                if let Some(side) = keep_aside(&mut m.aside, blocked, feet, now) {
                    shot.fire = false;
                    (input.right, input.left) = (side > 0.0, side <= 0.0);
                    dodging = true;
                }
                let dist = dist3(h.aim, eye);
                // The gun's real mode, the implicit gun's as well: under the rule he may be on Safety, which is no auto
                let mode = sim.players[slot].arms.mode().or_else(|| sim.fire_select.then_some(sim.players[slot].arms.bare));
                if brain {
                    // The original's fire gate: it fires once its aim is on, it has kept the target
                    // for its reaction time, and the spread is within what its Self-control puts up
                    // with; a gun that is not automatic fires only after the trigger was let go.
                    // No bursts and rests of its own: the gate is the only limit.
                    let (assault, sniper, control) = m.stats.unwrap_or((50.0, 50.0, 50.0));
                    let p = &sim.players[slot];
                    let across = p.aim.angle * dist;
                    let closing = (p.aim.since / (p.arms.gun().close * 0.5).max(1e-3)).min(1.0);
                    // Held in full auto, the share left stays as it was at the pull
                    let left2 = m.pulled.filter(|p| p.mode == crate::weapon::Mode::Auto).map_or((1.0 - closing) * (1.0 - closing), |p| p.term);
                    let zoom = if sim.weapon_zooms { sim.magnification(slot) } else { 1.0 };
                    let delay = crate::sim::original_ai::reaction_delay(crate::sim::original_ai::aim_skill(assault, sniper, zoom), alert);
                    let auto = mode.is_none_or(|g| g == crate::weapon::Mode::Auto);
                    // A full auto stops the moment he loses sight of his man, and a stunned body fires nothing
                    // (under the rule the gun fires on in the tick the line breaks, and the man is let go in the next)
                    let stops = sim.held_auto && (stunned || (auto && h.seen_at < now && !sim.fight_on_the_move));
                    let gate = p.aim.started && crate::sim::original_ai::may_fire_now(across, left2, control, now - m.on_target_since, delay, auto, m.pressed);
                    let gate = if !sim.held_auto {
                        gate
                    } else {
                        use crate::weapon::Mode;
                        match m.pulled {
                            // Full auto stays down until the spread across at him is too wide
                            Some(t) if t.mode == Mode::Auto => across <= crate::sim::original_ai::FIRE_DISTANCE_ERROR && p.ammo > 0 && p.reload_until.is_none(),
                            // A burst stays down until its rounds are gone, a single shot for its one tick
                            Some(t) => t.mode == Mode::Burst && p.arms.burst > 0,
                            // (under the trigger's rules the wait is the sim's own, by his skill)
                            None => gate && if sim.ruled_trigger(slot) { sim.pull_ready(slot) } else { now >= m.next_pull } && now >= p.next_shot,
                        }
                    };
                    // Under the rule the gate does not ask whether the shot's line is clear
                    shot.fire = blocked.is_none() && !stops && gate && on_it && (sim.fight_on_the_move || can_hit(sim, slot, eye, h.aim, Some(crate::sim::Actor::Npc(h.npc))));
                    if sim.held_auto && shot.fire && m.pulled.is_none() && p.ammo > 0 && p.reload_until.is_none() {
                        let mode = mode.unwrap_or(crate::weapon::Mode::Auto);
                        // (down till now: the end of this tick says whether it is down in it)
                        m.pulled = Some(crate::sim::terrorist::Pull { term: left2, mode, rounds: 0, last: now - TICK, restarted: false });
                        m.pulled_on = h.npc;
                    }
                } else {
                    // It fires only at what its bullet reaches, and only with the spread at the target
                    // tight, checked for every shot
                    shot.fire = shot.fire && can_hit(sim, slot, eye, h.aim, Some(crate::sim::Actor::Npc(h.npc))) && sim.players[slot].aim.angle * dist <= FIRE_SPREAD;
                    // A gun set to single shots or bursts fires with each pull: the trigger is let go
                    // every other tick, as a hand does
                    let pulls = mode.is_some_and(|m| m != crate::weapon::Mode::Auto);
                    shot.fire = shot.fire && (!pulls || (now / super::TICK).round() as u64 % 2 == 0);
                    // Bursts of two or three rounds, with a rest between, not a spray
                    let ammo = sim.players[slot].ammo;
                    if ammo < m.rounds {
                        m.burst += m.rounds - ammo;
                        m.fired_at = now;
                    } else if now - m.fired_at > 0.4 {
                        m.burst = 0;
                    }
                    m.rounds = ammo;
                    if m.burst >= BURST_ROUNDS && mode != Some(crate::weapon::Mode::Single) {
                        m.burst = 0;
                        m.rest_until = now + BURST_REST;
                    }
                    if now < m.rest_until && mode != Some(crate::weapon::Mode::Single) {
                        shot.fire = false;
                    }
                }
                input.fire = if brain {
                    // The team's rules of engagement gate the fight itself (`may_fire`), not the old "recon
                    // fires when fired upon"
                    shot.fire
                } else {
                    shot.fire && (!recon || fired_upon)
                };
            }
            if brain {
                m.pressed = input.fire;
            }

            // On a ladder it climbs the way it came on (nothing else is done there: the route
            // waits, as the member's gun would, until it is off)
            let on_ladder = sim.players[slot].ladder;
            let mut route = Route::none();
            if !stay && on_ladder.is_none() && walk.is_none() {
                if let Some(p) = pace {
                    let goal = goal.unwrap_or(p.at);
                    let my_turn = (self.ticks + k as u64) % up.len() as u64 == 0;
                    route = match self.go_straight.filter(|_| rank == 0 && p.point && now >= m.no_direct_until) {
                        Some(up) => m.straight_at(sim, goal, up),
                        None => m.route(sim, self.nav.as_deref(), goal, my_turn, now),
                    };
                }
            } else if let Some(n) = m.nav.as_mut() {
                m.blocked_since = None;
                if m.pursuit.is_some() {
                    n.interrupt();
                    m.pursuit = None;
                }
            }
            if sim.smooth_turns {
                // It walks by a heading eased toward its route's, so that a jump between the direct
                // way and the planned one is a gentle turn; standing, it starts again from its facing
                match route.heading {
                    Some(h) => {
                        if now >= m.path_wait {
                            m.last_way = Some((now, h));
                        }
                        let cur = m.smooth.unwrap_or_else(|| m.gunner.facing().0);
                        let eased = (cur + angle_between(cur, h) * (super::TICK / (SMOOTH_TAU + super::TICK))).rem_euclid(360.0);
                        m.smooth = Some(eased);
                        m.raw_way = Some(h);
                        route.heading = Some(eased);
                    }
                    None => (m.smooth, m.raw_way) = (None, None),
                }
            }
            let hurry = now < self.hurry_until;
            let walking = pace.is_some_and(|p| p.walking) && d <= RUN_BEYOND && !hurry;
            let by_step = fstep.is_some();
            // The rear guard backs up toward the one ahead while close, facing the way it came
            m.backing = !by_step && !sim.smooth_turns && rank == 2 && route.direct && route.heading.is_some() && !engaged && if m.backing { d < BACK_EXIT } else { d < BACK_ENTER };
            input.run = (!walking || m.backing) && !dodging;
            if let Some(f) = fstep {
                match f {
                    follow::Step::Walk { run, .. } => input.run = run && !dodging,
                    follow::Step::Path { .. } => input.run = !dodging,
                    follow::Step::Stand => {}
                }
            }
            // A leader on its plan keeps the gait its team's mode and speed give
            if let (0, Some((run, crouch)), Some(_), false) = (rank, gait.filter(|_| refuge.is_none()), route.heading, by_step) {
                input.run = run && !dodging;
                input.crouch = crouch;
            }

            // At the end of a ladder its way climbs: it faces the ladder and presses use
            let mounting = m.nav.as_ref().and_then(|n| n.ladder).filter(|_| on_ladder.is_none());
            // Where it looks
            if engaged && looking.is_none() {
                if let (Some(heading), false) = (route.heading, dodging) {
                    walk_keys(&mut input, m.gunner.facing().0, heading);
                } else if let (Some((target, ..)), true, false) = (walk, walking_on, dodging) {
                    // Walking on by the follow step: along its way, whichever way he faces to fire
                    walk_keys(&mut input, m.gunner.facing().0, yaw_of(sub(target, feet)));
                }
            } else {
                let facing = m.gunner.facing().0;
                let heard_look = if sim.heard_look || sim.fight_on_the_move { m.look_turn(now, eye) } else { None };
                // The way the follow step faces; with `smooth_turns` eased toward as a route's heading is
                let walk_want = walk.map(|(_, keys, _, _)| yaw_of([keys.face[0], 0.0, keys.face[1]]));
                let walk_yaw = walk_want.map(|want| {
                    if !sim.smooth_turns {
                        return want;
                    }
                    let cur = m.smooth.unwrap_or(facing);
                    let eased = (cur + angle_between(cur, want) * (super::TICK / (SMOOTH_TAU + super::TICK))).rem_euclid(360.0);
                    m.smooth = Some(eased);
                    eased
                });
                let (yaw, pitch) = match (route.heading, route.look) {
                    _ if looking.is_some() => {
                        let d = sub(looking.unwrap_or(eye), eye);
                        (yaw_of(d), crate::net::bot::pitch_of(d))
                    }
                    _ if m.blank => (facing, 0.0),
                    _ if walk_yaw.is_some() => (walk_yaw.unwrap_or(facing), 0.0),
                    (Some(heading), _) if m.backing => (heading + 180.0, 0.0),
                    (Some(heading), _) => (heading, 0.0),
                    (None, Some(look)) if mounting.is_some() => (yaw_of(sub(look, eye)), 0.0),
                    (None, Some(look)) if route.door.is_some() => {
                        let d = sub(look, eye);
                        (yaw_of(d), crate::net::bot::pitch_of(d))
                    }
                    // A look at a shot it heard comes before what its plan faces
                    _ if heard_look.is_some() => (heard_look.flatten().unwrap_or(facing), 0.0),
                    _ if spot.is_some() => {
                        let s = spot.unwrap();
                        let d = sub(s.face, eye);
                        (yaw_of(d), if s.pitch { crate::net::bot::pitch_of(d) } else { 0.0 })
                    }
                    _ => match m.listen.filter(|&(_, until)| until > now && now >= m.listen_from) {
                        Some((yaw, _)) => (yaw, 0.0),
                        None => (wait_yaw(sim, self.wait_arcs, feet, rank, self.front, facing), 0.0),
                    },
                };
                // The follow step's keys are held once he has turned to face as it says
                let faces = match walk_want.filter(|_| sim.smooth_turns) {
                    Some(want) => angle_between(facing, want).abs() < WALK_TURN,
                    None => angle_between(facing, yaw).abs() <= crate::sim::original_ai::TURN_CAP * TICK,
                };
                m.gunner.turn(yaw, pitch, if brain { crate::sim::original_ai::TURN_CAP } else { TURN });
                if let (Some((target, keys, _, _)), true, true) = (walk, faces, looking.is_none()) {
                    // Still turning (`smooth_turns`), the step's keys would take him off his way: he holds those that walk along it
                    if walk_want.is_some_and(|want| angle_between(facing, want).abs() > crate::sim::original_ai::TURN_CAP * TICK) {
                        walk_keys(&mut input, facing, yaw_of(sub(target, feet)));
                    } else {
                        (input.forward, input.back, input.right, input.left) = (keys.forward, keys.back, keys.right, keys.left);
                    }
                }
                if let Some(heading) = route.heading {
                    let want = if m.backing { heading + 180.0 } else { heading };
                    // (its route's own heading when it walks by the route: the eased one lags it, and a member
                    // that walks by that circles a point it turns to too slowly to reach)
                    if walks_toward(facing, want, m.raw_way.filter(|_| sim.walk_by_route && !m.backing), sim.smooth_turns) {
                        input.forward = !m.backing;
                        input.back = m.backing;
                    }
                }
            }
            // A team that is searching does not open the doors that stand shut or locked: its door entry does
            let barred_door = |k: usize| self.team.search.as_ref().is_some_and(|r| sim.doors[k].portal.is_some_and(|p| r.shut.get(p).copied().unwrap_or(false)));
            if route.heading.is_some() || route.direct {
                m.blocked_since = None;
            } else if route.door.is_some_and(barred_door) {
                m.blocked_since.get_or_insert(now);
            }
            let picking = sim.locked_doors && sim.is_picking(slot) && !engaged;
            if picking {
                if let Some(n) = m.nav.as_mut() {
                    n.keep_door_wait(now);
                }
                input.use_key = true;
                (input.forward, input.back, input.left, input.right) = (false, false, false, false);
                m.blocked_since = None;
            } else if let Some(k) = route.door.filter(|&k| !barred_door(k)) {
                let is_locked = sim.locked_doors && sim.gadgets.locked.contains(&k) && !sim.gadgets.blown.contains(&k);
                let is_leader = self.members.iter().find(|x| sim.players[x.slot].active && sim.players[x.slot].respawn_at.is_none()).is_some_and(|first| first.slot == slot);
                let blitz_shotgun = is_locked
                    && is_leader
                    && self.team.mode == crate::plan::RoeMode::Engage
                    && self.team.speed == crate::plan::RoeSpeed::Blitz
                    && m.shotgun_breached != Some(k)
                    && team::lock_shooter(sim, &[slot]) == Some(slot);
                if blitz_shotgun {
                    let c = sim.doors[k].center(0.0);
                    let latch = sim.knobs.get(k).copied().flatten().map_or(c, |(lo, hi)| sim.doors[k].place(std::array::from_fn(|j| (lo[j] + hi[j]) * 0.5), 0.0));
                    let to = sub(latch, eye);
                    let (want_yaw, want_pitch) = (yaw_of(to), crate::net::bot::pitch_of(to));
                    m.gunner.face_now(want_yaw, want_pitch);
                    if sim.players[slot].arms.current != 0 && sim.players[slot].arms.held.len() > 1 {
                        input.gun = true;
                    } else if now >= sim.players[slot].next_shot {
                        input.fire = true;
                        m.shotgun_breached = Some(k);
                    }
                    (input.forward, input.back, input.left, input.right) = (false, false, false, false);
                } else {
                    let (yaw, pitch) = m.gunner.facing();
                    let f = movement::forward(yaw, pitch);
                    if sim.usable_door(eye, [f[0], f[1], -f[2]]) == Some(k) {
                        if if is_locked { !engaged } else { m.nav.as_mut().is_some_and(|n| n.press_door(k, now)) } {
                            input.use_key = true;
                        }
                    }
                }
            } else {
                m.shotgun_breached = None;
            }
            // A climbable ledge in the way of the member's route is worked with the same use press
            // as a player's, where the level's file has its strip (`Sim::ai_presses_climb`)
            if route.up && route.heading.is_some_and(|heading| angle_between(m.gunner.facing().0, heading).abs() < LADDER_FACE) && sim.ai_presses_climb(slot) {
                input.use_key = true;
            }
            // On the level's own way he takes the ladder that stands across it
            if brain && route.climb && mounting.is_none() && sim.ladder_target(slot).is_some() {
                input.use_key = true;
            }
            if let Some(LadderMove::Mount { index, busy, .. }) = mounting {
                let to = sim.ladders.get(index).map(|l| yaw_of(sub(l.mid, feet)));
                let facing = to.is_some_and(|yaw| angle_between(m.gunner.facing().0, yaw).abs() < LADDER_FACE);
                // A wall strip is taken whichever way he looks, as soon as it is in reach; the rest once he faces it
                let strip = sim.ladders.get(index).is_some_and(|l| l.strip.is_some());
                let ready = strip && !sim.players[slot].was_use || facing && (now - m.ladder_press >= LADDER_PRESS || sim.ladder_motions && !sim.players[slot].was_use);
                if !busy && ready && sim.ladder_target(slot).is_some_and(|t| t.0 == index) {
                    input.use_key = true;
                    m.ladder_press = now;
                }
            }
            if let Some(LadderMove::Mount { index, up, .. }) = mounting {
                press_on_to_the_ladder(sim, slot, index, up, m.gunner.facing().0, &mut input);
            }
            if let Some(on) = on_ladder {
                // Up or down, facing the ladder from the moment he gets on, at the top as at the foot, as in the original; no gun, no sideways, no crouching
                if let Some(l) = sim.ladders.get(on.index) {
                    m.gunner.face_now(crate::ladder::face_yaw(l.out), 0.0);
                }
                // Under `ladder_motions` a team on hold leaves its man where he is on it
                let goes = !(sim.ladder_motions && self.order == Order::Hold);
                input = Input { run: true, forward: on.going_up && goes, back: !on.going_up && goes, ..Input::default() };
                if gives_the_ladder_up(sim, slot, &mut m.no_room_since, now, &mut input)
                    && let Some(nav) = m.nav.as_mut()
                {
                    nav.abandon(sim, now);
                }
            } else {
                m.no_room_since = None;
            }
            // Under `Sim::fight_on_the_move` he walks at the man he fights, but from a step's spot or a sniper's post
            // (not once he has waited out a look at where he lost one: from inside it he turns and fires)
            let at_him = held.filter(|_| sim.fight_on_the_move && brain && !walking_on && !m.look.is_some_and(|l| l.stands && now <= l.until) && spot.is_none() && refuge.is_none() && looking.is_none() && on_ladder.is_none()
                && !self.snipe_shooter(slot) && !self.scripts.iter().any(|s| s.slot == slot));
            m.ran |= refuge.is_some();
            let go = at_him.and_then(|h| sim.npcs.get(h.npc)).is_some_and(|n| {
                let at = [n.pos[0], n.floor, n.pos[2]];
                // The step goes the way he faces, which is not yet the line to his man while he turns: both need floor
                let (sin, cos) = m.gunner.facing().0.to_radians().sin_cos();
                let ahead = [feet[0] - sin * dist3(feet, at), at[1], feet[2] + cos * dist3(feet, at)];
                crate::sim::fight::walks_at(dist3(feet, at), m.fol.forward) && sim.way_to_enemy(feet, at) && sim.way_to_enemy(feet, ahead)
            });
            if go && !dodging {
                (input.forward, input.back, input.left, input.right) = (true, false, false, false);
                // The team's first runs at Blitz or in recon; the others once a step has had them run
                let first = rank == 0 && !human_leads;
                input.run = if first { self.team.speed == crate::plan::RoeSpeed::Blitz || self.team.mode == crate::plan::RoeMode::Recon } else { m.ran };
            }
            let climbs = walk.is_some_and(|(_, _, _, press)| press) && sim.ai_presses_climb(slot);
            input.use_key |= climbs && !engaged;
            let moving_by_step = walk.is_some() && !engaged;
            m.doing = if engaged { Doing::Fighting } else if route.heading.is_some() || moving_by_step { Doing::Following } else { Doing::Waiting };
            if engaged || route.heading.is_some() || moving_by_step {
                m.glance = None;
            }
            let (look_yaw, look_pitch) = m.gunner.facing();
            input.set_look(look_yaw, look_pitch);
            let sensor = brain && sim.gadgets.loadout_of(slot).and_then(|l| l.kind()) == Some(crate::equipment::ItemKind::HeartbeatSensor);
            // The gun his team's rules of engagement call for
            if brain && !sensor && sim.players[slot].throw.is_none() {
                let silent = matches!(self.team.mode, crate::plan::RoeMode::SilentEngage | crate::plan::RoeMode::Recon);
                input.gun |= match refuge.and_then(|r| r.gun) {
                    Some(_) => true,
                    None => other_gun_wanted(&sim.players[slot], silent, self.snipe_shooter(slot)),
                };
            }
            if sensor {
                // The gun is looked after once it is back in hand
            } else if brain {
                reload_original(sim, slot, m.target.is_some() && refuge.is_none(), self.snipe_shooter(slot), &mut input);
            } else {
                m.gunner.top_up(sim, slot, &mut input);
            }
            if looking.is_some() {
                input.crouch = true;
            }
            if let Some(r) = refuge.filter(|r| (r.point.is_none() || r.there.is_some()) && !(engaged && sim.players[slot].ammo > 0)) {
                input.crouch = r.crouch;
            }

            // A whole pane of glass met on his way: with a loaded gun in hand he fires the way he faces instead of walking on, and
            // again each time his next step meets it
            if brain && !engaged && on_ladder.is_none() && (route.heading.is_some() || moving_by_step) && pane_in_the_way(sim, slot) {
                input.fire = true;
                input.use_key = false;
                (input.forward, input.back, input.left, input.right) = (false, false, false, false);
            }

            // Stuck: it means to move, and has not
            if m.check.0 == f32::NEG_INFINITY {
                m.check = (now, feet);
            }
            if now - m.check.0 >= 1.0 {
                let wants = !stay && pace.is_some() && on_ladder.is_none() && mounting.is_none() && !((sim.locked_doors || sim.mission_objects) && sim.is_working(slot));
                if wants && flat(feet, m.check.1) < STUCK_MOVED {
                    m.stuck += 1;
                } else {
                    m.stuck = 0;
                    m.retries = 0;
                }
                m.check = (now, feet);
                if m.stuck == STUCK_AFTER && d > STUCK_FAR {
                    self.events.push(AiEvent::MemberStuck { t: now, slot, at: feet, secs: m.stuck as f32, put_back: false });
                }
                if m.stuck >= STUCK_AFTER {
                    m.walled = Some(feet);
                }
                if m.stuck >= 3 {
                    m.no_direct_until = now + 3.0;
                }
                if let (true, Some(p)) = (m.stuck >= STUCK_AFTER && d > STUCK_FAR, pace) {
                    m.retries += 1;
                    if let Some(n) = m.nav.as_mut() {
                        n.interrupt();
                    }
                    m.pursuit = None;
                    m.path_wait = 0.0;
                    if m.retries > RETRIES {
                        let spot = if sim.safe_put_back {
                            put_back(sim, self.nav.as_deref(), self.viewer, &p, slot)
                        } else {
                            relocation(sim, self.nav.as_deref(), human, &p, slot)
                        };
                        if let Some(spot) = spot {
                            self.events.push(AiEvent::MemberStuck { t: now, slot, at: feet, secs: m.stuck as f32, put_back: true });
                            thought.moves.push((slot, spot));
                            m.check = (now, spot);
                            m.stuck = 0;
                            m.retries = 0;
                        }
                    }
                }
            }
            if self.runs_to_clear(sim, slot) {
                input.run = true;
            }
            // Throwing a grenade, it does nothing else
            if let Some(sc) = self.scripts.iter().find(|sc| sc.slot == slot) {
                m.gunner.face_now(sc.yaw, sc.pitch);
                if input.reload && !sc.reload {
                    m.gunner.reload_dropped();
                }
                input = script_input(sc, &input, gait.filter(|_| rank == 0 && refuge.is_none()), sim.players[slot].player.crouched);
            }
            // Under `fire_select` his brain presses the fire mode key until the gun is in the mode it wants
            if sim.fire_select && slot != human {
                // A key the body can take comes on a tick with the trigger up: it ignores the key while the trigger is down
                if sim.fire_key_for(slot, None, self.snipe_shooter(slot)) {
                    (input.firemode, input.fire) = (true, false);
                }
            }
            if brain {
                // What the next tick's follow step reads of this one: the keys held, a run, a use press, and the way walked
                let f = &mut m.fol;
                // (the run byte is set by the walk's key helpers, which run once he has turned to his way, and by the route
                // fallback, which sets it at once)
                let held = input.forward || input.back || input.left || input.right;
                let ran = match walk { Some((_, _, run, _)) => run && held, None => goal.is_some() && !stay };
                (f.forward, f.back, f.ran, f.pressed) = (input.forward, input.back, ran, input.use_key);
                f.way = match walk {
                    Some((target, _, _, _)) => Some(yaw_of(sub(target, feet))),
                    _ => route.heading,
                };
            }
            // The trigger of a hold stayed down only if nothing after its gate took it up (a ladder, a throw, the fire
            // mode key)
            if let Some(t) = m.pulled.as_mut().filter(|_| input.fire) {
                t.last = now;
            }
            thought.inputs[slot] = input;
        }
        if reached {
            match self.order {
                Order::Go { point, .. } => {
                    self.order = Order::Go { point, reached: true };
                    self.say_done(now, "go", point);
                }
                Order::Stack { door, point, .. } => {
                    self.order = Order::Stack { door, point, reached: true };
                    self.say_done(now, "stack", point);
                }
                _ => {}
            }
        }
        self.members = members;
        thought
    }

    /// One tick of the game with the squad in it: what the player did, and what each member does
    /// Tells the sim how every team stands now, for the hostages: each team's men in file (the man played leads his own team,
    /// unless he is watching) and whether it is on the Escort rule. Done just before the sim's tick, after the orders, the
    /// takeovers and the plan's steps of this tick have had their say.
    fn publish_escort(&self, sim: &mut Sim, human: usize) {
        sim.escort_known = true;
        let own = (!self.observing).then_some(human);
        sim.pace_played = own.into_iter().chain(self.others.iter().filter_map(|t| t.led)).collect();
        sim.escort_marks = self.teams().flat_map(|t| t.members.iter().map(|m| (m.slot, m.fol.side))).collect();
        sim.escort_teams = self.teams().enumerate().map(|(n, t)| {
            let lead = if n == 0 { own } else { t.led };
            crate::sim::rules::EscortTeam { number: t.team.number, escort: t.team.mode == crate::plan::RoeMode::Escort, members: lead.into_iter().chain(t.members.iter().map(|m| m.slot)).collect() }
        }).collect();
    }

    /// The squad of a game several play: no team is its own, and each of the others may have a player who leads it
    /// par+: splitscreen
    pub fn for_players(nav: Option<Navigation>) -> Squad {
        let mut squad = Squad::new(nav);
        squad.observing = true;
        squad.team.number = u32::MAX;
        squad
    }

    /// Whether the teams nobody leads wait where their plans end until a player has his own men search, and then search too
    /// par+: splitscreen
    pub fn set_search_on_order(&mut self, on: bool) {
        self.search_on_order = on;
    }

    /// The player in `slot` leads team `number`, which follows him. False without such a team
    pub fn lead(&mut self, sim: &mut Sim, number: u32, slot: usize) -> bool {
        let Some(t) = self.others.iter_mut().find(|t| t.team.number == number && t.led.is_none()) else { return false };
        t.set_follow(true);
        t.order = Order::Follow;
        t.selected.clear();
        t.be_led(sim, slot);
        true
    }

    /// The player in `slot` is this team's leader from now on, whatever it does
    fn be_led(&mut self, sim: &mut Sim, slot: usize) {
        self.members.retain(|m| m.slot != slot);
        self.selected.retain(|&s| s != slot);
        self.led = Some(slot);
        if self.order == Order::Follow {
            self.front = dequantize(sim.players[slot].look.0);
        }
        sim.make_own(usize::MAX, slot);
        sim.players[slot].cover_held = None;
    }

    /// The man its player leads this team with is the AI's again, last in the file
    fn be_left(&mut self, sim: &mut Sim) {
        let Some(slot) = self.led.take() else { return };
        let man = Member::new(slot, self.nav.as_deref(), sim.time, dequantize(sim.players[slot].look.0));
        self.members.push(man);
        sim.make_own(slot, usize::MAX);
    }

    /// The team the player in `slot` leads
    pub fn led_by(&self, slot: usize) -> Option<u32> {
        self.others.iter().find(|t| t.led == Some(slot)).map(|t| t.team.number)
    }

    /// An order from the player in `slot`, to the team he leads (a go code and a search by scope reach every team they name)
    pub fn command_by(&mut self, sim: &mut Sim, slot: usize, command: Command, aim: Option<(f32, f32)>, tap: Option<TapKind>) -> &'static str {
        let Some(own) = self.led_by(slot) else { return "none" };
        let of = |scope| if scope == SearchScope::Own { SearchScope::Team(own) } else { scope };
        let command = match command {
            Command::TeamsSearch(scope, careful) => Command::TeamsSearch(of(scope), careful),
            Command::TeamsSearchStop(scope) => Command::TeamsSearchStop(of(scope)),
            // His word sends the teams nobody leads too, who wait for it
            Command::TeamSearch if self.search_on_order => Command::TeamsSearch(SearchScope::All, false),
            Command::TeamSearchCareful if self.search_on_order => Command::TeamsSearch(SearchScope::All, true),
            other => other,
        };
        self.search_ordered |= matches!(command, Command::TeamsSearch(..));
        self.asking = Some(slot);
        let text = self.command_aimed(sim, slot, command, aim, tap);
        self.asking = None;
        // Its word is his team's alone, and what is said to it is for him
        if let Some(t) = self.others.iter_mut().find(|t| t.led == Some(slot)) {
            t.caption = self.caption.take().or(t.caption.take());
            t.order_message = self.order_message.take().or(t.order_message.take());
        }
        self.told.extend(std::mem::take(&mut self.said).into_iter().map(|s| (slot, s)));
        text
    }

    /// What the players who lead a team hear on the radio by `now`, and who does: the answers to his own orders, and the calls of
    /// his own team's men. `first`, the first player's man, also hears the teams nobody leads, so that they are heard once in a room
    pub fn take_told(&mut self, now: f32, first: Option<usize>) -> Vec<(usize, Said)> {
        for s in std::mem::take(&mut self.said) {
            if let Some(slot) = self.others.iter().find(|t| t.has(s.speaker)).and_then(|t| t.led.or(first)) {
                self.told.push((slot, s));
            }
        }
        for t in &mut self.others {
            // The room calls wait for a quiet radio, which is the player's own
            let calls = std::mem::take(&mut t.team.room_calls);
            if let Some(slot) = t.led {
                self.told.extend(calls.into_iter().map(|s| (slot, Said { idle: true, ..s })));
            }
        }
        let (due, later) = std::mem::take(&mut self.told).into_iter().partition(|(_, s)| s.due <= now);
        self.told = later;
        due
    }

    /// Whether the player in `slot` is down with no man left to go on as
    pub fn left_out(&self, sim: &Sim, slot: usize) -> bool {
        self.led_by(slot).is_some() && !alive(sim, slot) && sim.may_leave(slot) && self.next_man(sim, slot).is_none()
    }

    /// The player in `slot` has fallen and goes on as another man: who, if there is one
    ///
    /// The next living man of his team's file; with none left, the first man up of the first team, by number, that no player leads.
    pub fn go_on(&mut self, sim: &mut Sim, slot: usize) -> Option<usize> {
        let (from, at, to) = self.next_man(sim, slot)?;
        // As on any takeover, nothing of the team's search goes with the player: his men begin another
        // (whether a player ordered it, or it is a plan's own)
        let searched = self.others[at].team.search.as_ref().map(|run| (run.careful, run.until.is_none()));
        self.others[at].end_search(sim, "takeover");
        let number = self.others[at].team.number;
        if from == at {
            // His own team carries on with what he had it do
            self.others[at].be_left(sim);
            self.others[at].be_led(sim, to);
            if let Some((careful, _)) = searched {
                self.search_teams(sim, SearchScope::Team(number), careful);
            }
        } else {
            self.hand_back(sim, from);
            self.lead(sim, number, to);
            // A team nobody led, searching by a player's order, searches on too
            if let Some((careful, true)) = searched {
                self.search_teams(sim, SearchScope::Team(number), careful);
            }
        }
        self.events.push(AiEvent::Takeover { t: sim.time, from: slot, to, why: "death", team: number });
        sim.players[to].message = (self.caption(sim, to), sim.time + CAPTION);
        Some(to)
    }

    /// The team of the player in `slot`, who is down, and whom he would go on as: his team and him
    fn next_man(&self, sim: &Sim, slot: usize) -> Option<(usize, usize, usize)> {
        if ended(sim) || alive(sim, slot) || !sim.may_leave(slot) {
            return None;
        }
        let from = self.others.iter().position(|t| t.led == Some(slot))?;
        let up = |t: &Squad| t.members.iter().map(|m| m.slot).find(|&s| alive(sim, s));
        if let Some(to) = up(&self.others[from]) {
            return Some((from, from, to));
        }
        let (at, to) = self.others.iter().enumerate().filter(|(_, t)| t.led.is_none()).filter_map(|(k, t)| Some((k, up(t)?))).min_by_key(|&(k, _)| self.others[k].team.number)?;
        Some((from, at, to))
    }

    /// The name of the man the player in `slot`, who is down, would go on as
    pub fn goes_on_as(&self, sim: &Sim, slot: usize) -> Option<String> {
        self.next_man(sim, slot).map(|(_, _, to)| self.name_of(to))
    }

    /// The man in `slot`, whose player never came, goes at the head of team `number`
    pub fn join_ahead(&mut self, sim: &Sim, number: u32, slot: usize) {
        if let Some(t) = self.others.iter_mut().find(|t| t.team.number == number) {
            t.take_in(sim, slot);
            t.members.rotate_right(1);
        }
    }

    /// The man of the player who leads team `k` is the AI's, last in the team's file, and the team runs its plan
    fn hand_back(&mut self, sim: &mut Sim, k: usize) {
        let t = &mut self.others[k];
        t.be_left(sim);
        t.set_follow(false);
        t.selected.clear();
        // What he had it wait for or hold ends with him; a search goes on to its end
        if t.team.search.is_none() {
            t.cancel_orders();
            t.order = Order::Follow;
        }
    }

    /// The player in `slot` has left the game: his team goes on under the AI, the man he played with it
    pub fn leave(&mut self, sim: &mut Sim, slot: usize) {
        if let Some(k) = self.others.iter().position(|t| t.led == Some(slot)) {
            self.hand_back(sim, k);
        }
    }

    /// Par+: the rainbow_ai setting. The men of the teams no player drives (a watched man is one) keep off the drops
    fn keep_men_off_edges(&self, sim: &Sim, human: usize, inputs: &mut [Input]) {
        let elite = std::iter::once(self).chain(self.others.iter()).filter(|t| t.ai == RainbowAi::Elite);
        for m in elite.flat_map(|t| t.members.iter()) {
            if (self.observing || m.slot != human) && self.led_by(m.slot).is_none() && let Some(input) = inputs.get_mut(m.slot) {
                keep_off_the_edge(sim, m.slot, input);
            }
        }
    }

    fn put_led_inputs(&self, inputs: &mut [Input]) {
        for (slot, i) in &self.led_inputs {
            if let Some(input) = inputs.get_mut(*slot).filter(|_| self.led_by(*slot).is_some()) {
                *input = *i;
            }
        }
    }

    /// par+: rainbow_ai
    /// A mission or hunt begins: the Elite teams (`holdstart`) hold their fire until a player has
    /// moved or fired. A game no one plays does not wait
    pub fn hold_for_players(&mut self) {
        (self.awaits_players, self.players_seen) = (true, false);
    }

    /// par+: rainbow_ai
    /// A new round of the same game
    pub fn new_round(&mut self) {
        self.hold_for_players();
        self.forget_last_round();
        for t in &mut self.others {
            t.forget_last_round();
        }
    }

    /// par+: rainbow_ai
    /// What one team kept of the round before: that a man of it was hit, the step under way, and the way its men came
    fn forget_last_round(&mut self) {
        self.team.hurt_at = f32::NEG_INFINITY;
        // The step under way, with its men and places, belongs to the round that is over
        self.team.drop_step();
        if let Some(st) = self.elite.as_mut() {
            st.forget_ways();
        }
    }

    /// par+: rainbow_ai
    /// Whether the game still waits for a player to move or fire (`hold_for_players`)
    pub fn waits_for_players(&self) -> bool {
        self.awaits_players
    }

    /// par+: rainbow_ai
    /// Whether this tick's fire is held for the players, told to every team: ended by what any
    /// player does with his legs or his gun, and when none of them has a living man
    fn judge_start(&mut self, sim: &Sim, human: usize, human_input: &Input) {
        let acts = |i: &Input| i.forward || i.back || i.left || i.right || i.fire || i.grenade;
        let mut played = false;
        if self.awaits_players {
            let own = (!self.observing && human != usize::MAX).then_some(human);
            let acted = own.is_some() && acts(human_input) || self.led_inputs.iter().any(|(s, i)| self.led_by(*s).is_some() && acts(i));
            let mut living = false;
            for s in own.into_iter().chain(self.others.iter().filter_map(|t| t.led)) {
                played = true;
                living |= alive(sim, s);
            }
            self.players_seen |= played;
            if acted || self.players_seen && !living {
                self.awaits_players = false;
            }
        }
        let hold = self.awaits_players && played;
        self.holds_fire = hold;
        for t in &mut self.others {
            t.holds_fire = hold;
        }
    }

    /// par+: rainbow_ai
    /// The wait for the players is over at once when a terrorist's round passes a man of ours, a
    /// player's or the AI's, or one is hit, or a man of ours sees a terrorist who is after one
    fn start_under_fire(&mut self, sim: &Sim, human: usize, events: &[Event]) {
        if !self.awaits_players {
            return;
        }
        let own = (!self.observing && human != usize::MAX).then_some(human);
        // Judged along the whole of the round's line, as the teams' answer to one judges it
        let at_us = |start: V3, end: V3| {
            self.teams().flat_map(|t| t.members.iter().map(|m| m.slot).chain(t.led)).chain(own).any(|s| {
                alive(sim, s) && {
                    let p = &sim.players[s].player;
                    crate::sim::brain::perceive::pass_distance(start, end, p.pos, sim.world.params().body_height(p.crouched)) <= SHOT_AT_WITHIN
                }
            })
        };
        // par+: rainbow_ai
        // One of ours sees a terrorist who is after one of ours
        let ours = |s: usize| self.teams().flat_map(|t| t.members.iter().map(|m| m.slot).chain(t.led)).chain(own).any(|o| o == s);
        let hunted = sim.npcs.iter().enumerate().any(|(i, n)| {
            n.in_play() && !n.health.is_dead() && !n.surrendered()
                && n.mind.as_ref().and_then(|m| m.target).is_some_and(|s| alive(sim, s) && ours(s))
                && self.teams().flat_map(|t| t.members.iter()).any(|m| alive(sim, m.slot) && m.seen.contains(&i))
        });
        let under_fire = hunted
            || self.teams().any(|t| t.team.hurt_at > f32::NEG_INFINITY)
            || events.iter().any(|e| match e {
                Event::OperativeHit { .. } => true,
                Event::CharacterShot { npc, start, end } => sim.npcs.get(*npc).is_some_and(|n| n.mind.is_some()) && at_us(*start, *end),
                _ => false,
            });
        if under_fire {
            self.awaits_players = false;
        }
    }

    /// A tick of a game several play, each with what he does. One who leads no team stands still
    pub fn tick_led(&mut self, sim: &mut Sim, inputs: &[(usize, Input)]) -> Vec<Event> {
        self.led_inputs = inputs.to_vec();
        let viewer = self.others.iter().find_map(|t| t.led).unwrap_or(self.viewer);
        self.tick(sim, viewer, Input::default())
    }

    pub fn tick(&mut self, sim: &mut Sim, human: usize, human_input: Input) -> Vec<Event> {
        sim.meant.clear();
        // How every team stands as the game's first tick begins, before anyone moves
        let files = std::iter::once(&mut self.start_file).chain(self.others.iter_mut().map(|t| &mut t.start_file));
        for file in files.flatten().filter(|f| f.seen.is_empty()) {
            file.seen = file.places.iter().filter_map(|&(slot, _)| sim.players.get(slot).map(|p| (slot, p.player.pos, dequantize(p.look.0)))).collect();
        }
        // The mission is over: no one thinks, follows or is put back. Only the game's clock runs.
        if ended(sim) {
            if let Some(t) = &mut self.thinking {
                *t = std::time::Duration::ZERO;
            }
            return sim.tick_seats(&[], TICK);
        }
        // The cheat word that turns the brains off: the teammates do nothing, and the man played
        // plays on
        if sim.cheats.is(crate::cheats::Code::NoBrainer) {
            let mut inputs: Vec<Input> = sim.players.iter().map(|p| Input { yaw: p.look.0, pitch: p.look.1, ..Input::default() }).collect();
            if let Some(input) = inputs.get_mut(human).filter(|_| !self.observing) {
                *input = human_input;
            }
            self.put_led_inputs(&mut inputs);
            self.publish_escort(sim, human);
            return sim.tick_seats(&inputs, TICK);
        }
        self.note_known(sim, human);
        self.judge_start(sim, human, &human_input);
        // The decisions are timed in two spans, either side of the game's tick and the sightings' logging
        let clock = self.thinking.is_some().then(std::time::Instant::now);
        let told = self.events.len();
        let codes = self.go_codes;
        // The tactical maps: built the first tick they are asked for, then a slice of the cover
        // scan each tick. Nothing here changes what anyone does.
        let keep = (self.tactical_on || self.ai == RainbowAi::Elite) && self.nav.is_some();
        let mut upkeep = std::time::Duration::ZERO;
        if keep {
            self.build_tactical(sim, human);
            let t = self.thinking.is_some().then(std::time::Instant::now);
            if let Some(st) = self.tactical.as_mut() {
                st.cover.scan(&sim.world, &st.nav.grid, COVER_RAYS_PER_TICK);
            }
            upkeep += t.map_or(std::time::Duration::ZERO, |t| t.elapsed());
        }
        // Under elite every team plans over the same maps (the planner and the lines are each team's own)
        if keep && self.ai == RainbowAi::Elite {
            self.share_tactical();
        }
        self.sensing = keep;
        for t in &mut self.others {
            t.sensing = keep;
            if keep {
                t.sightings.get_or_insert_with(SightingStore::new);
            }
        }
        self.finish_late(sim);
        // The teams' searches, before the plans run: what each has seen or walked, and its next
        // order. The mission's memory is only there once a search was ordered.
        // A search a plan started needs the memory too
        if self.teams().any(|t| t.team.search.as_ref().is_some_and(|s| s.from_plan())) {
            self.keep_sweep(sim);
        }
        if let Some(mut sweep) = self.sweep.take() {
            sweep.begin_tick();
            // A team whose search has ended holds no sector and no doorway
            let searching: Vec<u32> = self.teams().filter(|t| t.team.search.is_some()).map(|t| t.team.number).collect();
            sweep.keep_only(&searching);
            self.mark_walked(sim, (!self.observing).then_some(human), &mut sweep);
            self.run_search(sim, (!self.observing).then_some(human), &mut sweep);
            for t in &mut self.others {
                t.run_search(sim, t.led, &mut sweep);
            }
            self.sweep = Some(sweep);
            // What the searches have for the player: every team's message of this tick, every team's
            // word on the HUD of this tick (an older word of the player's team gives way), and the
            // other teams' leaders' calls (only a search gives another team any of these)
            let told: Vec<String> = std::iter::once(self.notice.take()).chain(self.others.iter_mut().map(|t| t.notice.take())).flatten().collect();
            if let (false, Some(p)) = (told.is_empty(), sim.players.get_mut(human)) {
                p.message = (told.join(" / "), sim.time + CAPTION);
            }
            let now = sim.time;
            for t in self.others.iter_mut().filter(|t| t.led.is_none()) {
                if let Some((word, until)) = t.caption.take() {
                    self.caption = Some(match self.caption.take().filter(|(_, u)| *u >= now + ORDER_SHOWN - 1e-3) {
                        Some((mine, _)) => (format!("{mine} / {word}"), until),
                        None => (word, until),
                    });
                }
                if let Some((text, until)) = t.order_message.take() {
                    self.order_message = Some(match self.order_message.take().filter(|(_, u)| *u >= now + CAPTION - 1e-3) {
                        Some((mine, _)) => (format!("{mine} / {text}"), until),
                        None => (text, until),
                    });
                }
                self.said.append(&mut t.said);
            }
        }
        // Watching, no team is the player's: the stand-in thinks as the other teams do
        let player = (!self.observing).then_some(human);
        if sim.original_brain {
            self.hold_sensors(sim, player);
        }
        self.judge_waits(sim, player);
        self.run_team(sim, player, codes);
        self.viewer = human;
        let radio_team = self.heard_room_team();
        let mut thought = self.think(sim, player.unwrap_or(usize::MAX));
        self.tell_sent(sim);
        for m in &self.members {
            sim.players[m.slot].cover_held = m.refuge.and_then(|r| r.point);
        }
        self.room_clear_calls(sim, player.is_none());
        // The other teams run their plans, and each gives its members' inputs
        for t in &mut self.others {
            t.viewer = t.led.unwrap_or(human);
            t.go_codes = codes;
            t.snipers_hold = self.snipers_hold;
            if sim.original_brain {
                t.hold_sensors(sim, t.led);
            }
            t.run_team(sim, t.led, codes);
            let called_off = t.called_off.take();
            if let (Some(why), Some(p)) = (&called_off, t.led.and_then(|s| sim.players.get_mut(s))) {
                p.message = (why.clone(), sim.time + CAPTION);
            } else if let Some(why) = called_off {
                // Another team's is told by its name
                let who = search_run::scope_name(SearchScope::Team(t.team.number)).unwrap_or_default();
                team::also_tell(&mut self.called_off, format!("{who}: {why}"));
            }
            let mine = t.think(sim, t.led.unwrap_or(usize::MAX));
            t.room_clear_calls(sim, t.led.is_none());
            t.tell_sent(sim);
            for m in &t.members {
                thought.inputs[m.slot] = mine.inputs[m.slot];
                sim.players[m.slot].cover_held = m.refuge.and_then(|r| r.point);
            }
            thought.moves.extend(mine.moves);
            thought.free.extend(mine.free);
            thought.follows.extend(mine.follows);
            thought.door_aims.extend(mine.door_aims);
            self.events.append(&mut t.events);
            // "Make way" and "can't do that" are for the speaker's own team
            if t.led.is_none() && t.team.number != radio_team {
                t.said.retain(|s| s.line != Line::Cant && voice::kind_of("mkwy").map(Line::Kind) != Some(s.line));
            }
            self.said.append(&mut t.said);
        }
        // par+: rainbow_ai. Why an order came to nothing, on the message line; watching shows it too
        if let (Some(why), Some(p)) = (self.called_off.take(), sim.players.get_mut(human)) {
            p.message = (why, sim.time + CAPTION);
        }
        if self.ai != RainbowAi::Elite {
            self.first_contact(sim, player);
        }
        for (slot, p) in sim.players.iter_mut().enumerate() {
            p.pace.free = thought.free.contains(&slot);
            p.pace.follows = thought.follows.contains(&slot);
        }
        for (slot, spot) in std::mem::take(&mut thought.moves) {
            self.relocated += 1;
            sim.players[slot].player = Player::new(spot);
            sim.players[slot].drop_peek();
        }
        for (slot, door, amount) in std::mem::take(&mut thought.door_aims) {
            elite::aim_door(sim, slot, door, amount);
        }
        if let Some(input) = thought.inputs.get_mut(human).filter(|_| !self.observing) {
            *input = human_input;
        }
        self.put_led_inputs(&mut thought.inputs);
        // After every AI has chosen its keys
        self.keep_men_off_edges(sim, human, &mut thought.inputs);
        #[cfg(test)]
        {
            self.inputs = thought.inputs.clone();
        }
        let mut events = std::mem::take(&mut self.pending);
        for t in &mut self.others {
            events.append(&mut t.pending);
        }
        // AI men step their scope zoom toward their Snipe scope-up flag (Z5)
        if sim.weapon_zooms {
            let mut ai_zooms: Vec<(usize, bool)> = Vec::new();
            for sq in std::iter::once(&*self).chain(self.others.iter()) {
                for m in &sq.members {
                    if self.observing || m.slot != human {
                        ai_zooms.push((m.slot, sq.snipe_raised(m.slot) || sq.held_under_fire(m.slot)));
                    }
                }
            }
            for (slot, raised) in ai_zooms {
                sim.step_ai_zoom(slot, raised);
            }
        }
        // By the original's rules a member's spread comes from its stats (Assault, or Sniper when
        // zoomed), not the one skill every player is given. From recording version 95 (`Sim::closed_head_aim`) only a man
        // the original AI plays has it: the man the player plays and an elite team's men spread by the one skill. Before,
        // it stayed on whoever got it, by the old part. When the part changes the spread is rebased on it (`Sim::set_spread_base`).
        if sim.closed_head_aim {
            for sq in std::iter::once(&*self).chain(self.others.iter()) {
                for m in &sq.members {
                    let zoom = if sim.weapon_zooms { sim.magnification(m.slot) } else { 1.0 };
                    let base = m.stats.filter(|_| sim.original_brain && sq.ai != RainbowAi::Elite)
                        .map(|(assault, sniper, _)| crate::sim::original_ai::spread_scale(crate::sim::original_ai::aim_skill(assault, sniper, zoom)));
                    // His own file first: the man watched is among men who were not dealt his numbers
                    let base = base.map(|b| sim.own_spread_base(m.slot).unwrap_or(b));
                    sim.set_spread_base(m.slot, base);
                }
            }
            // The man the player plays goes by his own file, where he has one (`Sim::own_stats`)
            for slot in (!self.observing).then_some(human).into_iter().chain(self.others.iter().filter_map(|t| t.led)) {
                sim.set_spread_base(slot, sim.own_spread_base(slot));
            }
        } else if sim.original_brain {
            for sq in std::iter::once(&*self).chain(self.others.iter()) {
                for m in &sq.members {
                    let zoom = if sim.weapon_zooms { sim.magnification(m.slot) } else { 1.0 };
                    if let (Some((assault, sniper, _)), Some(p)) = (m.stats, sim.players.get_mut(m.slot)) {
                        p.spread_base = Some(crate::sim::original_ai::old_spread_scale(crate::sim::original_ai::aim_skill(assault, sniper, zoom)));
                    }
                }
            }
        }
        // Which men an elite team plays, whose guns are handled their own way (set with the marks below)
        for p in &mut sim.players {
            p.elite_played = false;
        }
        // The man the player plays has none of the marks of an AI's: they would stay on one taken over.
        // While the player watches, he is among the members below and gets them back.
        for slot in std::iter::once(human).chain(self.others.iter().filter_map(|t| t.led)) {
            let Some(p) = sim.players.get_mut(slot) else { continue };
            (p.flash_proof, p.passes_friends, p.spares_friends, p.ai_played, p.elite_played, p.aim_target) = (false, false, false, false, false, false);
            // The most senior man for passing people (`Sim::human_collision`); while watching, a member below
            p.people.rank = crate::sim::people::PLAYER_RANK;
        }
        sim.mates_walk_through = self.walk_through;
        // An elite team keeps its operatives unstunned by a flash, unless its `stun` part is left out
        for (t, sq) in std::iter::once(&*self).chain(self.others.iter()).enumerate() {
            let proof = sq.ai == RainbowAi::Elite && sq.switches.stun;
            let passes = sq.ai == RainbowAi::Elite && sq.switches.friends;
            // With the gun handling rule his bullets and blasts obey the friendly fire setting as every other man's do: with it on he spares
            // no friend (and his muzzle gate counts the teammates in his line); with it off none is hurt anyway. How he steps aside and
            // fires on the move is the part's still (`passes_friends`).
            let spares = passes && !(sim.gun_handling && sim.friendly_fire);
            // Each man's seniority in his team (`Sim::human_collision`): the man the player plays goes first,
            // then the members by their place in the file
            let ahead = u32::from(if t == 0 { !self.observing } else { sq.led.is_some() });
            for (k, m) in sq.members.iter().enumerate() {
                if let Some(p) = sim.players.get_mut(m.slot) {
                    p.flash_proof = proof;
                    p.passes_friends = passes;
                    p.spares_friends = spares;
                    p.ai_played = true;
                    p.elite_played = sq.ai == RainbowAi::Elite;
                    p.aim_target = m.target.is_some();
                    p.people.rank = crate::sim::people::RAINBOW_RANK_BASE + ahead + k as u32;
                }
            }
        }
        // With the original's fear and Stealth roll, each operative's Stealth and Self-control,
        // its team, and the team's alertness when the team keeps one (by the original's rules).
        // The player is of the first team.
        if sim.fear_and_stealth {
            self.tell_operatives(sim, human);
        }
        let before = clock.map(|c| c.elapsed());
        self.publish_escort(sim, human);
        // Whom each member means to hit, for the record of the tick's rounds
        if sim.keeping() {
            sim.meant = self.teams().flat_map(|s| s.members.iter()).filter_map(|m| m.target.map(|t| (m.slot, t.npc, m.part))).collect();
        }
        events.extend(sim.tick_seats(&thought.inputs, TICK));
        self.start_under_fire(sim, human, &events);
        // par+: rainbow_ai. A man who fell this tick says nothing
        self.said.retain(|s| s.line != Line::Cant || alive(sim, s.speaker));
        // The men's yields and collision-offs of the tick go to the event log with the teams' own events
        self.events.append(&mut sim.people_events);
        // Stamped with the tick the game has just played, as the terrorists' own are
        self.log_sights(sim);
        let after = clock.map(|_| std::time::Instant::now());
        self.call_out(sim, human);
        // Terrorists' gunfire heard, into the search's memory, once a search has been ordered
        if self.sweep.is_some() {
            self.note_gunfire(sim, &events);
        }
        // What each team's members saw this tick, into its record, as of the tick just played
        if keep {
            let t = self.thinking.is_some().then(std::time::Instant::now);
            self.sense_seen(sim.time);
            for team in &mut self.others {
                team.sense_seen(sim.time);
            }
            upkeep += t.map_or(std::time::Duration::ZERO, |t| t.elapsed());
        }
        let shots = std::cell::OnceCell::new();
        if self.ai == RainbowAi::Elite {
            self.elite_after_tick(sim, human, &events, &shots);
        } else {
            self.hear(sim, human, &events);
        }
        for t in &mut self.others {
            if t.ai == RainbowAi::Elite {
                t.elite_after_tick(sim, t.led.unwrap_or(usize::MAX), &events, &shots);
            } else {
                t.hear(sim, t.led.unwrap_or(usize::MAX), &events);
            }
        }
        self.waits_hear(sim, (!self.observing).then_some(human), &events);
        // Who was shot at or fell, the records aged, the teams' radio, and what changed told
        if keep {
            let t = self.thinking.is_some().then(std::time::Instant::now);
            self.sense_hits(sim, human, &events);
            for team in &mut self.others {
                team.sense_hits(sim, team.led.unwrap_or(usize::MAX), &events);
            }
            self.keep_records(sim);
            upkeep += t.map_or(std::time::Duration::ZERO, |t| t.elapsed());
        }
        self.upkeep = (keep && self.thinking.is_some()).then_some(upkeep);
        // A slice of the paths and lines asked; with the maps off, nothing asked is kept
        if keep {
            let timed = self.thinking.is_some();
            let (paths, lines) = self.step_planning(sim, timed);
            for t in &mut self.others {
                t.step_planning(sim, false);
            }
            self.planning = timed.then_some((paths, lines));
        } else {
            self.planner.clear();
            self.lines.clear();
            self.planning = None;
            for t in &mut self.others {
                t.planner.clear();
                t.lines.clear();
            }
        }
        if let (Some(before), Some(after)) = (before, after) {
            self.thinking = Some(before + after.elapsed());
        }
        self.log_orders(sim, told);
        events
    }

    /// What the members' scans found this tick (`sensed`), into the team's record as sightings
    fn sense_seen(&mut self, now: f32) {
        let Some(store) = self.sightings.as_mut() else {
            self.sensed.clear();
            return;
        };
        for (by, npc, at) in self.sensed.drain(..) {
            store.sense(Sensed { by, how: Sense::Seen, npc: Some(npc), at, now, room: None });
        }
    }

    /// The members' new sightings and losses, every team's, into the fight log
    fn log_sights(&mut self, sim: &mut Sim) {
        let tick = sim.tick_number();
        let Some(log) = sim.fight_log.as_mut() else { return };
        let others = self.others.iter_mut().flat_map(|t| t.sights.drain(..));
        for (slot, npc, seen) in self.sights.drain(..).chain(others) {
            log.sight(tick, Actor::Player(slot), Actor::Npc(npc), if seen { "seen" } else { "lost" });
        }
    }

    /// The orders given and the plan steps taken since `told` (in `events`), into the fight log
    fn log_orders(&self, sim: &mut Sim, told: usize) {
        let tick = sim.tick_number();
        let Some(log) = sim.fight_log.as_mut() else { return };
        for e in self.events.iter().skip(told) {
            match e {
                AiEvent::Order { order, done, refused, .. } => log.events.push(FightEvent::Order {
                    tick, team: Some(self.team.number), order: order.to_string(), what: (if *refused { "refused" } else if *done { "done" } else { "given" }).to_string(),
                }),
                AiEvent::Team { team, step, what, .. } => log.events.push(FightEvent::Order { tick, team: Some(*team), order: step.clone(), what: what.to_string() }),
                _ => {}
            }
        }
    }

    /// The player at `human` takes over the leader of the next team (`dir` 1) or the previous
    /// (`dir` -1), by the teams' numbers, skipping any that has no one on his feet; the one they
    /// leave joins the file of the team they were in, which then runs its plan. Who they are now
    /// comes back.
    pub fn switch_team(&mut self, sim: &mut Sim, human: usize, dir: i32) -> Option<usize> {
        self.switch_team_because(sim, human, dir, "team")
    }

    fn switch_team_because(&mut self, sim: &mut Sim, human: usize, dir: i32, why: &'static str) -> Option<usize> {
        if ended(sim) || (sim.rainbow_deaths && !alive(sim, human) && !sim.may_leave(human)) {
            return None;
        }
        let mut numbers: Vec<u32> = self.teams().map(|t| t.team.number).collect();
        numbers.sort_unstable();
        numbers.dedup();
        let here = numbers.iter().position(|&n| n == self.team.number)?;
        let n = numbers.len();
        let target = (1..n).map(|k| numbers[(here as i32 + dir.signum() * k as i32).rem_euclid(n as i32) as usize])
            .find(|&num| self.team_numbered(num).is_some_and(|t| t.members.iter().any(|m| alive(sim, m.slot))))?;
        let at = self.others.iter().position(|t| t.team.number == target)?;
        let to = self.others[at].members.iter().map(|m| m.slot).find(|&s| alive(sim, s))?;
        // The search of the team the player takes over ends before the teams trade places, so that
        // nothing of it goes with the player. The team the player leaves goes on with its own search,
        // as one of the other teams: it moves with that team's own state.
        let before = self.others[at].events.len();
        self.others[at].end_search(sim, "takeover");
        let mut ended = self.others[at].events.split_off(before);
        self.events.append(&mut ended);
        let from_yaw = dequantize(sim.players[human].look.0);
        // The team's leader steps out of it, and the teams trade places
        self.others[at].members.retain(|m| m.slot != to);
        let stand_in = self.sibling();
        let mut left = std::mem::replace(&mut self.others[at], stand_in);
        self.swap_team(&mut left);
        // `left` is now the player's old team, without the player: they join its file
        left.members.push(Member::new(human, self.nav.as_deref(), sim.time, from_yaw));
        left.set_follow(false);
        left.selected.clear();
        self.others[at] = left;
        self.set_follow(true);
        self.order = if self.order == Order::Hold { Order::Hold } else { Order::Follow };
        self.front = dequantize(sim.players[to].look.0);
        self.selected.clear();
        self.events.push(AiEvent::Takeover { t: sim.time, from: human, to, why, team: self.team.number });
        sim.make_own(human, to);
        sim.players[to].message = (self.caption(sim, to), sim.time + CAPTION);
        Some(to)
    }

    /// Whether the member in `slot` is a Snipe shooter of the Snipe step under way: his brain wants his gun in single
    pub(super) fn snipe_shooter(&self, slot: usize) -> bool {
        self.team.snipe().is_some_and(|s| s.entries.iter().any(|e| e.slot == slot && e.shooter))
    }

    /// Whether the player watches (the original's observer mode) and controls no one
    pub fn observing(&self) -> bool {
        self.observing
    }

    /// The original's observer key. Watching begins: the player's team goes on with its plan under
    /// the AI, the operative he had at its head, and no team is his; who is watched comes back (that
    /// same operative). Watching ends: the player takes the leader of the team watched (`human` is
    /// the operative watched), else of the first team, by number, with someone up; that team keeps
    /// to him again, and who he is now comes back. Works after the mission's end too. Nothing with no
    /// one up to watch or take.
    pub fn observe(&mut self, sim: &mut Sim, human: usize) -> Option<usize> {
        if !self.observing {
            if !alive(sim, human) {
                return None;
            }
            // par+: rainbow_ai. Watched, the game waits for no one, now or when he takes a man again
            self.awaits_players = false;
            let yaw = dequantize(sim.players[human].look.0);
            let mut mine = self.sibling();
            mine.ai = self.ai;
            mine.switches = self.switches;
            mine.seed = self.seed;
            self.swap_team(&mut mine);
            // The stand-in has no number of a real team, so no team is taken for it
            self.team.number = u32::MAX;
            mine.members.insert(0, Member::new(human, self.nav.as_deref(), sim.time, yaw));
            mine.set_follow(false);
            mine.selected.clear();
            let number = mine.team.number;
            self.others.push(mine);
            self.observing = true;
            self.viewer = human;
            self.selected.clear();
            self.note_team_number(sim, number, "Observe", "on", String::new());
            sim.make_own(human, usize::MAX);
            return Some(human);
        }
        let up = |t: &Squad| t.members.iter().any(|m| alive(sim, m.slot));
        let watched = self.others.iter().position(|t| t.members.iter().any(|m| m.slot == human) && up(t));
        let first = || self.others.iter().enumerate().filter(|(_, t)| up(t)).min_by_key(|(_, t)| t.team.number).map(|(k, _)| k);
        let at = watched.or_else(first)?;
        let to = self.others[at].members.iter().map(|m| m.slot).find(|&s| alive(sim, s))?;
        // The team's search ends before the player takes it, as on any takeover
        let before = self.others[at].events.len();
        self.others[at].end_search(sim, "takeover");
        let mut ended = self.others[at].events.split_off(before);
        self.events.append(&mut ended);
        self.others[at].members.retain(|m| m.slot != to);
        let mut team = self.others.remove(at);
        self.swap_team(&mut team);
        self.observing = false;
        self.set_follow(true);
        self.order = if self.order == Order::Hold { Order::Hold } else { Order::Follow };
        self.front = dequantize(sim.players[to].look.0);
        self.selected.clear();
        self.events.push(AiEvent::Takeover { t: sim.time, from: human, to, why: "observer", team: self.team.number });
        sim.make_own(to, to);
        sim.players[to].message = (self.caption(sim, to), sim.time + CAPTION);
        Some(to)
    }

    /// The observer key's watching as a mission's start (WATCH MODE): the man viewed is the leader of the
    /// first team, by number, with someone up, whoever's team the plan made the player's.
    pub fn watch_from_start(&mut self, sim: &mut Sim, human: usize) -> Option<usize> {
        self.observe(sim, human)?;
        let first = self.others.iter().filter(|t| t.members.iter().any(|m| alive(sim, m.slot))).min_by_key(|t| t.team.number)?;
        let to = first.members.iter().map(|m| m.slot).find(|&s| alive(sim, s))?;
        self.viewer = to;
        Some(to)
    }

    /// While watching, the leader of the next team (`dir` 1) or the previous (`dir` -1) after the
    /// team of `watched`, by the teams' numbers, skipping any with no one up: who is watched now.
    /// No one's control changes.
    pub fn watch_team(&self, sim: &Sim, watched: usize, dir: i32) -> Option<usize> {
        if !self.observing {
            return None;
        }
        let mut teams: Vec<&Squad> = self.others.iter().filter(|t| t.members.iter().any(|m| alive(sim, m.slot))).collect();
        teams.sort_by_key(|t| t.team.number);
        let n = teams.len() as i32;
        let next = match teams.iter().position(|t| t.members.iter().any(|m| m.slot == watched)) {
            Some(here) => (here as i32 + dir.signum()).rem_euclid(n.max(1)) as usize,
            None => 0,
        };
        teams.get(next)?.members.iter().map(|m| m.slot).find(|&s| alive(sim, s))
    }

    /// Who the view goes to from the man `watched`, who is down, while watching: `death_view::WATCH_ON_SECONDS` after he went
    /// down the next of his team who is up, round its end, else the leader of the next team with someone up. None before
    /// that, while he stands, with no one up, or by an older scene's rules. No one's control changes.
    pub fn watch_on(&self, sim: &Sim, watched: usize) -> Option<usize> {
        if !self.observing || !sim.rainbow_deaths || sim.down_for(watched)? <= crate::death_view::WATCH_ON_SECONDS {
            return None;
        }
        let his = self.others.iter().find(|t| t.members.iter().any(|m| m.slot == watched))?;
        // From his own place in the file on, and round its end
        let team: Vec<usize> = his.members.iter().map(|m| m.slot).collect();
        let place = team.iter().position(|&s| s == watched)?;
        team[place + 1..].iter().chain(&team[..place]).copied().find(|&s| alive(sim, s)).or_else(|| {
            let mut teams: Vec<&Squad> = self.others.iter().filter(|t| t.members.iter().any(|m| alive(sim, m.slot))).collect();
            teams.sort_by_key(|t| t.team.number);
            let next = teams.iter().find(|t| t.team.number > his.team.number).or(teams.first())?;
            next.members.iter().map(|m| m.slot).find(|&s| alive(sim, s))
        })
    }

    /// Trade what makes a team one, its operatives, order and plan, with another squad's
    fn swap_team(&mut self, other: &mut Squad) {
        self.drop_asks();
        other.drop_asks();
        std::mem::swap(&mut self.members, &mut other.members);
        std::mem::swap(&mut self.order, &mut other.order);
        std::mem::swap(&mut self.done_said, &mut other.done_said);
        std::mem::swap(&mut self.front, &mut other.front);
        std::mem::swap(&mut self.hurry_until, &mut other.hurry_until);
        std::mem::swap(&mut self.team, &mut other.team);
        std::mem::swap(&mut self.selected, &mut other.selected);
        std::mem::swap(&mut self.scripts, &mut other.scripts);
        std::mem::swap(&mut self.spots, &mut other.spots);
        std::mem::swap(&mut self.sightings, &mut other.sightings);
        std::mem::swap(&mut self.last_places, &mut other.last_places);
        std::mem::swap(&mut self.elite, &mut other.elite);
        std::mem::swap(&mut self.start_file, &mut other.start_file);
    }

    /// This team's operatives shot at or down in `events`, into its record: a terrorist's shot
    /// that ends within `SHOT_AT_WITHIN` of an operative's body (the nearest, its members and the
    /// player at `human`) is a contact on the line from its eye back toward where the shot came
    /// from, as far as a shot from the eye would go (at most `SHOT_FROM_REACH`), on the floor
    /// under that point; never the shooter. One of them killed is a man down.
    fn sense_hits(&mut self, sim: &Sim, human: usize, events: &[Event]) {
        let Some(store) = self.sightings.as_mut() else { return };
        let now = sim.time;
        let ours: Vec<usize> = self.members.iter().map(|m| m.slot).chain((human < sim.players.len()).then_some(human)).collect();
        // Under elite hearing the shots at the operatives are taken by its own rule (`elite_after_tick`)
        let own_shots = self.ai == RainbowAi::Elite && self.switches.hearing;
        for e in events {
            match e {
                Event::CharacterShot { .. } if own_shots => {}
                Event::CharacterShot { start, end, .. } => {
                    let near = ours.iter().copied().filter(|&s| alive(sim, s)).filter_map(|s| {
                        let p = &sim.players[s].player;
                        let d = to_body_line(*end, p.pos, sim.world.params().body_height(p.crouched));
                        (d <= SHOT_AT_WITHIN).then_some((d, s))
                    }).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    let Some((_, by)) = near else { continue };
                    let eye = sim.eye(by);
                    let back = sub(*start, eye);
                    let l = length(back);
                    let reach = sim.shot_reach(eye, *start).min(SHOT_FROM_REACH);
                    let on_line = if l < 1e-3 { eye } else { [0, 1, 2].map(|k| eye[k] + back[k] / l * reach) };
                    // Kept at the floor under that point, as every contact is kept at its feet
                    let floor = sim.world.ground_at(on_line[0], on_line[2], on_line[1]).unwrap_or(on_line[1] - sim.world.params().eye(false));
                    let at = [on_line[0], floor, on_line[2]];
                    store.sense(Sensed { by, how: Sense::ShotFrom, npc: None, at, now, room: None });
                }
                Event::Kill { victim, .. } if ours.contains(victim) => {
                    store.man_down(*victim, sim.players[*victim].player.pos, now);
                }
                _ => {}
            }
        }
    }

    /// Every team's record aged, then each hears the others' over the radio, then what changed
    /// in each becomes a `Contact` event
    fn keep_records(&mut self, sim: &Sim) {
        let now = sim.time;
        // Each team's record, by its owner: 0 this team, k + 1 the kth other
        let mut stores: Vec<(usize, SightingStore)> = Vec::new();
        if let Some(s) = self.sightings.take() {
            stores.push((0, s));
        }
        for (k, t) in self.others.iter_mut().enumerate() {
            if let Some(s) = t.sightings.take() {
                stores.push((k + 1, s));
            }
        }
        for (_, s) in &mut stores {
            s.tick(now);
        }
        for i in 0..stores.len() {
            for j in 0..stores.len() {
                if i == j {
                    continue;
                }
                let (a, b) = if i < j {
                    let (x, y) = stores.split_at_mut(j);
                    (&mut x[i], &y[0])
                } else {
                    let (x, y) = stores.split_at_mut(i);
                    (&mut y[0], &x[j])
                };
                a.1.hear_radio(&b.1, now);
            }
        }
        let mut told = Vec::new();
        for (owner, mut store) in stores {
            let t = if owner == 0 { &mut *self } else { &mut self.others[owner - 1] };
            let team = t.team.number;
            for e in store.take_events() {
                told.extend(contact_event(team, e, &store, &t.last_places));
            }
            t.last_places.clear();
            t.last_places.extend(store.contacts().iter().filter_map(|c| c.samples.last().map(|s| (c.id, s.1))));
            t.sightings = Some(store);
        }
        self.events.extend(told);
    }

    /// Tells the sim what the original's rules know of each operative of the teams (see
    /// `original_ai::Operative`): its stats (50 each where the plan gives none), its team, and the
    /// team's alertness, which a team keeps only by the original's rules (`Sim::original_brain`),
    /// and the Leadership of the team's leader: the player for his own team, the first member up
    /// for another
    fn tell_operatives(&self, sim: &mut Sim, human: usize) {
        let stats_of = |slot: usize| self.stats.iter().find(|(s, _)| *s == slot).map_or_else(crate::sim::brain::skill::Stats::default, |(_, s)| *s);
        for (k, sq) in std::iter::once(self).chain(self.others.iter()).enumerate() {
            let alert = sim.original_brain.then_some(sq.watch.alert);
            let leader = if k == 0 { Some(human) } else { sq.led.or_else(|| sq.up(sim).first().copied()) };
            let leadership = leader.map_or_else(crate::sim::brain::skill::Stats::default, stats_of).leadership;
            let slots = sq.members.iter().map(|m| m.slot).chain(if k == 0 { Some(human) } else { sq.led });
            for slot in slots {
                let st = stats_of(slot);
                if let Some(p) = sim.players.get_mut(slot) {
                    p.female = self.sex_of(slot) == Sex::Female;
                    p.operative = Some(crate::sim::original_ai::Operative { stealth: st.stealth, self_control: st.self_control, team: sq.team.number, alert, leadership });
                }
            }
        }
    }
}

/// Where the teammates hear a sound event, and who made it: a sound's point, and a blast's where
/// the sim has it (not the point its sound is played from)
fn heard_at(event: &Event) -> Option<(V3, Option<crate::sim::SoundBy>)> {
    event.sound_point().map(|(_, at, by)| (at, by))
}

impl Squad {
    /// The member nearest a shot or a sound turns toward it, unless it is busy fighting
    fn hear(&mut self, sim: &Sim, human: usize, events: &[Event]) {
        end_looks(sim, &mut self.members, self.seed);
        let friends: Vec<usize> = self.members.iter().map(|m| m.slot).chain([human]).collect();
        let mut heard = Vec::new();
        for event in events {
            let at = match event {
                Event::CharacterShot { start, .. } => *start,
                Event::Shot { player, start, .. } if !friends.contains(player) => *start,
                _ => match heard_at(event) {
                    Some((at, _)) if friends.iter().all(|&f| sim.players.get(f).is_none_or(|p| flat(p.player.pos, at) > 200.0)) => at,
                    _ => continue,
                },
            };
            let friendly = matches!(event, Event::Shot { .. }) || matches!(heard_at(event), Some((_, Some(crate::sim::SoundBy::Player(_)))));
            if sim.original_brain && !friendly && self.members.iter().any(|m| alive(sim, m.slot) && flat(sim.players[m.slot].player.pos, at) < HEARING) {
                // The team is Ready, and keeps the sound as a weak entry of its table
                self.watch.heard = true;
                crate::sim::terrorist::remember_as(&mut self.watch.known, crate::sim::terrorist::Sign::Quiet, None, at, sim.time, sim.original_hearing);
            }
            if sim.heard_look {
                // Every member that hears it looks, not only the nearest
                let team = &self.team;
                for m in self.members.iter_mut().filter(|m| alive(sim, m.slot) && flat(sim.players[m.slot].player.pos, at) < HEARING) {
                    let (clearing, facing) = (Squad::clearing_off_slot(team, sim, m.slot), m.gunner.facing().0);
                    start_look(sim, m, self.seed, facing, FIELD, clearing, at, 0.0, false);
                    if self.sensing && !friendly {
                        heard.push((m.slot, at));
                    }
                }
                continue;
            }
            let nearest = self.members.iter_mut()
                .filter(|m| alive(sim, m.slot) && m.target.is_none())
                .map(|m| (flat(sim.players[m.slot].player.pos, at), m))
                .filter(|(d, _)| *d < HEARING)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, m)) = nearest {
                let yaw = yaw_of(sub(at, sim.players[m.slot].player.pos));
                if sim.original_brain {
                    // It turns after a pause from its lack of Assault, and gives up after four seconds
                    let assault = m.stats.map_or(50.0, |s| s.0);
                    let wait = crate::sim::original_ai::look_delay(assault, draw(self.seed, sim.tick_number(), m.slot));
                    m.listen_from = sim.time + wait;
                    m.listen = Some((yaw, sim.time + crate::sim::original_ai::LOOK_TIMEOUT));
                } else {
                    m.listen = Some((yaw, sim.time + LISTEN_FOR));
                }
                // A sound an operative made (any team's: a shot, a door, a grenade, a pane or a cry
                // its bullet set off) is a friend's doing, which the team knows of, and no contact
                if self.sensing && !friendly {
                    heard.push((m.slot, at));
                }
            }
        }
        // What the member heard, into the team's record: roughly where, and the room, never who
        if let (true, Some(store)) = (self.sensing, self.sightings.as_mut()) {
            for (by, at) in heard {
                let (at, room) = heard_place(sim, at);
                store.sense(Sensed { by, how: Sense::Heard, npc: None, at, now: sim.time, room });
            }
        }
    }
}

impl Member {
    /// It walks straight at `goal`, over the ledge that crosses the way (`up`), whatever route it was on
    fn straight_at(&mut self, sim: &Sim, goal: V3, up: bool) -> Route {
        if let (Some(n), Some(_)) = (self.nav.as_mut(), self.pursuit) {
            n.interrupt();
        }
        self.pursuit = None;
        self.blocked_since = None;
        let route = Route { heading: Some(yaw_of(sub(goal, sim.players[self.slot].player.pos))), look: None, door: None, direct: true, up, climb: false };
        self.round_vehicle(sim, goal, route)
    }

    /// Asks the level's file for a way to `goal`
    fn find_level_way(&mut self, sim: &Sim, goal: V3, now: f32) {
        let feet = sim.players[self.slot].player.pos;
        self.way = sim.sht.as_ref().and_then(|sht| area_path::find(sht, feet, goal))
            .map(|points| LevelWay { points: points.into(), goal, until: now + LEVEL_WAY_LASTS });
        self.lost = sim.sht.is_some() && self.way.is_none();
    }

    /// The heading back to the walk grid for a man it cannot take on where he stands (nearer a wall than its places keep),
    /// with no way by the level's file either: the nearest place of it he can walk straight to. Only his own case looks
    fn back_onto_grid(&mut self, sim: &Sim, nav: &Navigation, now: f32) -> Option<f32> {
        if !self.lost {
            return None;
        }
        let feet = sim.players[self.slot].player.pos;
        if self.onto.is_none_or(|(at, until)| now >= until || at.is_some_and(|at| flat(at, feet) < BACK_THERE)) {
            self.onto = None;
            let rooms = sim.standing_rooms(feet, None).0;
            if nav.grid.attached(&sim.world, feet, &rooms) {
                return None;
            }
            let up = sim.world.params().step_up;
            let mut near: Vec<(f32, V3)> = nav.grid.points().map(|(_, at, _)| (flat(at, feet), at)).filter(|&(d, at)| (BACK_THERE..=BACK_REACH).contains(&d) && (at[1] - feet[1]).abs() <= up).collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            let walks = |at: V3| direct_clear(sim, feet, at) && sim.sht.as_ref().is_none_or(|sht| crate::sim::sweep::push(sht, feet, at, crate::sim::sweep::RADIUS, sim.world.params().height).is_none());
            self.onto = Some((near.into_iter().map(|n| n.1).find(|&at| walks(at)), now + BACK_LASTS));
        }
        self.onto.and_then(|(at, _)| at).map(|at| yaw_of(sub(at, feet)))
    }

    /// The next step of its way by the level's file, while it has one that still goes to `goal`. The pause in going straight
    /// there after it got stuck (`no_direct_until`) is no reason to drop it: it is then the way round
    fn by_level_way(&mut self, sim: &Sim, goal: V3, now: f32) -> Option<Route> {
        let p = &sim.players[self.slot];
        let feet = p.player.pos;
        let way = self.way.as_mut()?;
        if now >= way.until || flat(way.goal, goal) >= PURSUIT_MOVED || (way.goal[1] - goal[1]).abs() >= 100.0 {
            self.way = None;
            return None;
        }
        while way.points.front().is_some_and(|&at| flat(at, feet) <= team::LEG_NEAR && (at[1] - feet[1]).abs() < 100.0) {
            way.points.pop_front();
        }
        let Some(&at) = way.points.front() else {
            self.way = None;
            return None;
        };
        self.blocked_since = None;
        let door = p.door_met.filter(|&k| team::door_is_shut(sim, k));
        let straight = team::leg_way(sim, feet, at);
        Some(Route { heading: Some(yaw_of(sub(at, feet))), look: None, door, direct: true, up: straight == Some(true), climb: straight.is_none() })
    }

    /// Where it walks this tick to get to `goal`: straight there when that is clear, else by
    /// the route the navigator finds (it asks for one when it is this member's turn, so that
    /// the searches of the squad do not all come in one tick)
    fn route(&mut self, sim: &Sim, nav: Option<&Navigation>, goal: V3, my_turn: bool, now: f32) -> Route {
        let route = self.route_clear(sim, nav, goal, my_turn, now);
        self.round_vehicle(sim, goal, route)
    }

    /// Round a vehicle it ran into, by its corners
    fn round_vehicle(&mut self, sim: &Sim, goal: V3, mut route: Route) -> Route {
        let p = &sim.players[self.slot];
        let feet = p.player.pos;
        // The way round was for another goal: he goes straight for this one until he meets it again
        if flat(goal, self.round_for) > NEW_GOAL {
            self.round.clear();
        }
        if let Some(car) = p.vehicle_met.filter(|_| self.round.is_empty() && p.door_met.is_none()) {
            self.round_for = goal;
            self.round = super::vehicle::corners_round(&sim.world.blockers, sim.sht.as_ref(), car, feet, goal);
        }
        while self.round.first().is_some_and(|&c| flat(c, feet) <= team::LEG_NEAR) {
            self.round.remove(0);
        }
        if let Some(&corner) = self.round.first().filter(|_| route.heading.is_some()) {
            route.heading = Some(yaw_of(sub(corner, feet)));
        }
        route
    }

    fn route_clear(&mut self, sim: &Sim, nav: Option<&Navigation>, goal: V3, my_turn: bool, now: f32) -> Route {
        let feet = sim.players[self.slot].player.pos;
        let straight = Route { heading: Some(yaw_of(sub(goal, feet))), look: None, door: None, direct: true, up: false, climb: false };
        // (so near the goal the route finder calls it reached and gives no way: nothing but the straight one takes him there)
        let last_steps = flat(feet, goal) < crate::net::tactics::ARRIVE;
        // par+: rainbow_ai
        // A straight way, or the level file's, never takes him through a doorway he keeps off
        let shut = self.keep_off.iter().any(|d| crosses(d, feet, goal));
        if !shut && (now >= self.no_direct_until || last_steps) && direct_clear(sim, feet, goal) {
            if let (Some(n), Some(_)) = (self.nav.as_mut(), self.pursuit) {
                n.interrupt();
            }
            self.pursuit = None;
            self.way = None;
            return straight;
        }
        if !shut && let Some(route) = self.by_level_way(sim, goal, now) {
            return route;
        }
        // A follower with no way to the point steps on as he faces and leaves that point for the next one, looking for a way
        // each tick
        if self.lost && self.on_follow && now < self.path_wait {
            self.find_level_way(sim, goal, now);
            if let Some(route) = self.by_level_way(sim, goal, now) {
                return route;
            }
            self.fol.trail.points.pop_front();
            self.fol.routed = None;
            return Route { heading: Some(self.gunner.facing().0), look: None, door: None, direct: true, up: false, climb: false };
        }
        let (Some(map), Some(n)) = (nav, self.nav.as_mut()) else { return if shut { Route::none() } else { Route { direct: false, up: goal[1] - feet[1] > sim.world.params().step_up, ..straight } } };
        if now < self.path_wait {
            // Waiting for a new way, it goes on along the last one for a moment rather than stand
            if let (true, Some((at, heading))) = (sim.smooth_turns, self.last_way) {
                if now - at < WAY_KEPT {
                    return Route { heading: Some(heading), ..Route::none() };
                }
            }
            return Route::none();
        }
        let want = match self.pursuit {
            Some(p) if flat(p, goal) < PURSUIT_MOVED && (p[1] - goal[1]).abs() < 100.0 => Some(p),
            _ if my_turn => Some(goal),
            other => other,
        };
        let Some(want) = want else { return Route::none() };
        self.pursuit = Some(want);
        n.sight = SIGHT;
        n.field = FIELD;
        match n.steer(map, sim, self.slot, &Frame::default(), now, self.slot, Some(want)) {
            // Up a ledge only where the grid has a way up one at the feet: on stairs every way up
            // is a walk, however far up the next point is
            Some(s) => Route { heading: s.toward.map(|t| yaw_of(sub(t, feet))), look: Some(s.look), door: s.use_door, direct: false, up: s.toward.is_some_and(|t| t[1] - feet[1] > sim.world.params().step_up) && map.grid.ledge_way_near(feet), climb: false },
            None => {
                // Where it was going, or no way found: either way a new route comes next
                if n.reason != Reason::DestinationReached {
                    self.path_wait = now + 1.0;
                }
                let no_route = n.reason == Reason::NoRoute;
                let mut look = false;
                // The grid has no way, or no place at his feet or at the goal: the level's own file may have one
                if matches!(n.reason, Reason::NoRoute | Reason::StartDetached | Reason::GoalDetached | Reason::Unreachable) {
                    look = true;
                }
                n.interrupt();
                self.pursuit = None;
                if look && !shut {
                    self.find_level_way(sim, goal, now);
                }
                // With no way but a doorway kept off he waits, and does not give the point up. From beside such a
                // doorway the straight line misses it, so any doorway kept off counts
                if no_route && self.keep_off.is_empty() && self.way.is_none() {
                    self.blocked_since.get_or_insert(now);
                }
                Route::none()
            }
        }
    }
}

/// Whether the straight line from `a` to `b` goes through the doorway, between its jambs
fn crosses(d: &crate::sim::tactical::doorway::Doorway, a: V3, b: V3) -> bool {
    let (x, y) = (d.depth(a), d.depth(b));
    if (x <= 0.0) == (y <= 0.0) {
        return false;
    }
    let at: V3 = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * x / (x - y));
    d.across(at).abs() <= d.width * 0.5
}

/// Whether the man `slot` has run into a whole pane of glass, and no door, with a loaded gun in hand to shoot it out
fn pane_in_the_way(sim: &Sim, slot: usize) -> bool {
    let p = &sim.players[slot];
    p.pane_met.is_some() && p.door_met.is_none() && p.ammo > 0 && !p.equipped_grenade && p.throw.is_none() && p.reload_until.is_none()
}

/// The next of `team` (slots in order) after `from` that is up, wrapping round, if it is not `from`
fn next_living(team: &[usize], from: usize, up: impl Fn(usize) -> bool) -> Option<usize> {
    let after = team.iter().filter(|&&s| s > from);
    let before = team.iter().filter(|&&s| s <= from);
    after.chain(before).copied().find(|&s| s != from && up(s))
}

/// Alone, names the operatives in the game as the team's tags do: every operative of every team
/// by the plan's name for him, or "Member n" when it has none; with no squad, the player by the
/// plan's name for him (`plan_me`), if it has one
pub fn name_operatives(sim: &mut Sim, squad: Option<&Squad>, me: usize, plan_me: &str) {
    let named: Vec<(usize, String)> = match squad {
        Some(q) => std::iter::once(me).chain(q.teams().flat_map(|t| t.members().iter().map(|m| m.slot))).map(|slot| (slot, q.name_of(slot))).collect(),
        None => vec![(me, caption_name(plan_me))],
    };
    for (slot, name) in named.into_iter().filter(|(_, n)| !n.is_empty()) {
        sim.give_name(slot, &name);
    }
}

/// Whether two names are the same man's, whichever way each is written: the plan's or the roster's
/// ("Chavez, Domingo") or the caption's and the results' ("Domingo Chavez")
pub fn same_man(a: &str, b: &str) -> bool {
    caption_name(a).eq_ignore_ascii_case(&caption_name(b))
}

/// A plan's name ("Chavez, Domingo") as the caption shows it ("Domingo Chavez"), in the letters
/// the caption's font has
pub fn caption_name(plan_name: &str) -> String {
    let plain = |c: char| match c {
        'à'..='å' => 'a', 'À'..='Å' => 'A', 'ç' => 'c', 'Ç' => 'C', 'è'..='ë' => 'e', 'È'..='Ë' => 'E',
        'ì'..='ï' => 'i', 'Ì'..='Ï' => 'I', 'ñ' => 'n', 'Ñ' => 'N', 'ò'..='ö' | 'ø' => 'o', 'Ò'..='Ö' | 'Ø' => 'O',
        'ù'..='ü' => 'u', 'Ù'..='Ü' => 'U', 'ý' | 'ÿ' => 'y', c => c,
    };
    let (last, first) = plan_name.split_once(',').map_or((plan_name, ""), |(l, f)| (l, f));
    [first, last].iter().map(|part| part.trim()).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
        .chars().map(plain).filter(|c| c.is_ascii_alphanumeric() || " .'-".contains(*c)).collect()
}

/// ours: hearing tells roughly where a sound was, not the spot, so a heard contact is kept at
/// the middle of the cell of a grid this wide (across the floor) that the sound came from, with
/// its room: 400 units, about a room's width, so a sound is placed to the room or the stretch of
/// a hall, and never pins whoever made it
const HEARD_GRID: f32 = 400.0;

/// Where a sound heard at `at` is kept: the middle of its `HEARD_GRID` cell across the floor, on
/// the floor under the sound, and the room the floor there is in
fn heard_place(sim: &Sim, at: V3) -> (V3, Option<u32>) {
    let floor = sim.world.ground_at(at[0], at[2], at[1] + 1.0).unwrap_or(at[1]);
    let room = sim.standing_rooms([at[0], floor, at[2]], None).0.first().copied();
    let cell = |v: f32| ((v / HEARD_GRID).floor() + 0.5) * HEARD_GRID;
    ([cell(at[0]), floor, cell(at[2])], room)
}
/// ours: a terrorist's shot that ends this near an operative's body was fired at them, twice
/// the reach of a hit, so a near miss counts
const SHOT_AT_WITHIN: f32 = 2.0 * HIT_RADIUS;
/// ours: how far back along a shot an operative puts where it came from, at most: about the
/// longest a terrorist is seen
const SHOT_FROM_REACH: f32 = 3000.0;

/// How far `p` is from the upright line of a body standing at `feet`, `height` tall
fn to_body_line(p: V3, feet: V3, height: f32) -> f32 {
    let y = p[1].clamp(feet[1], feet[1] + height);
    dist3(p, [feet[0], y, feet[2]])
}

/// A change in team `team`'s record as a telemetry event; a contact lost or forgotten is put
/// where it was last (`last`: as of the tick before, for one already gone), none when that is
/// not known
fn contact_event(team: u32, e: StoreEvent, store: &SightingStore, last: &[(u32, V3)]) -> Option<AiEvent> {
    let how = |h: Sense| match h {
        Sense::Seen => "seen",
        Sense::Heard => "heard",
        Sense::ShotFrom => "shot_from",
    };
    let place = |id: u32| store.contacts().iter().find(|c| c.id == id).and_then(|c| c.samples.last().map(|s| s.1))
        .or_else(|| last.iter().find(|l| l.0 == id).map(|l| l.1));
    Some(match e {
        StoreEvent::NewContact { contact, npc, by, how: h, at, t } => AiEvent::Contact { t, team, what: "new", contact: Some(contact), npc, by: Some(by), how: Some(how(h)), at },
        StoreEvent::LostContact { contact, npc, t } => AiEvent::Contact { t, team, what: "lost", contact: Some(contact), npc, by: None, how: None, at: place(contact)? },
        StoreEvent::ShotAt { member, toward, t } => AiEvent::Contact { t, team, what: "shot_at", contact: None, npc: None, by: Some(member), how: None, at: toward },
        StoreEvent::ManDown { slot, at, t } => AiEvent::Contact { t, team, what: "man_down", contact: None, npc: None, by: Some(slot), how: None, at },
        // (one made and pushed out in the same tick has no place known: no line)
        StoreEvent::Forgot { contact, t } => AiEvent::Contact { t, team, what: "forgot", contact: Some(contact), npc: None, by: None, how: None, at: place(contact)? },
    })
}

/// Whether a member is in the game and on its feet
/// Whether the mission has been won or lost, and play is over
fn ended(sim: &Sim) -> bool {
    sim.play_over()
}

/// Whether a member is near enough to the one it follows to stand: within `arrive` of it, and
/// with `steady_follow` a follower that stood last tick goes on standing until that one is
/// `FOLLOW_RESUME` further off (a point it was sent to keeps `arrive` as it is)
pub(in crate::sim::squad) fn near_follow(sim: &Sim, m: &mut Member, pace: Option<Pace>, spot: bool, d: f32, dy: f32, arrive: f32) -> bool {
    let reach = if sim.steady_follow && m.close && !spot && pace.is_some_and(|p| !p.point) { arrive + FOLLOW_RESUME } else { arrive };
    let near = pace.is_some() && d <= reach && dy < 150.0;
    m.close = near;
    near
}

fn alive(sim: &Sim, slot: usize) -> bool {
    sim.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0)
}

fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn dist3(a: V3, b: V3) -> f32 {
    length(sub(a, b))
}

/// The keys that walk along `heading` while looking along `look`, as the player's would: ahead
/// and back, and to either side, for the diagonals
fn walk_keys(input: &mut Input, look: f32, heading: f32) {
    let off = angle_between(look, heading).to_radians();
    let (ahead, left) = (off.cos(), off.sin());
    input.forward = ahead > 0.38;
    input.back = ahead < -0.38;
    input.left = left > 0.38;
    input.right = left < -0.38;
}

/// A man of a team does not walk off a drop that would wound him: with no floor near under the way his keys take him, he
/// stands. At the head of a ladder there he takes it instead
fn keep_off_the_edge(sim: &Sim, slot: usize, input: &mut Input) {
    let p = &sim.players[slot];
    let ahead = i8::from(input.forward) - i8::from(input.back);
    let left = i8::from(input.left) - i8::from(input.right);
    if (ahead, left) == (0, 0) || !p.active || !p.player.on_ground || p.ladder.is_some() || p.climbing.is_some() {
        return;
    }
    let way = horizontal(input.look().0 + f32::from(left).atan2(f32::from(ahead)).to_degrees());
    let (feet, params) = (p.player.pos, sim.world.params());
    let drops = |reach: f32| {
        let floor = sim.world.ground_at(feet[0] + way[0] * reach, feet[2] + way[2] * reach, feet[1] + params.step_up);
        floor.is_none_or(|floor| feet[1] - floor > crate::sim::airfall::WOUNDING_DROP)
    };
    // Both, so that a crack in the floor does not hold him
    if !(drops(params.radius) && drops(params.radius + params.radius)) {
        return;
    }
    (input.forward, input.back, input.left, input.right) = (false, false, false, false);
    if !p.was_use && sim.ladder_target(slot).is_some_and(|t| t.1 == crate::ladder::End::Top) {
        input.use_key = true;
    }
}

/// A member whose landing the level has blocked for as long as a navigator's stuck man is given does not press on
/// there: whether he gives that way up now, his `input` turned to climb back
pub(crate) fn gives_the_ladder_up(sim: &Sim, slot: usize, since: &mut Option<f32>, now: f32, input: &mut Input) -> bool {
    if !(input.forward || input.back) || sim.ladder_no_room(Actor::Player(slot)).is_none() {
        *since = None;
        return false;
    }
    if now - *since.get_or_insert(now) < 3.0 * crate::net::tactics::STALLED {
        return false;
    }
    *since = None;
    std::mem::swap(&mut input.forward, &mut input.back);
    true
}

/// A man refused his ladder because another touches his way to the point of getting on (`Sim::ladder_refused`) goes
/// on walking at it: he walks into the other man, and they are got apart as any two men who meet are
pub(super) fn press_on_to_the_ladder(sim: &Sim, slot: usize, index: usize, up: bool, facing: f32, input: &mut Input) {
    let feet = sim.players[slot].player.pos;
    let end = if up { End::Bottom } else { End::Top };
    if let Some(to) = sim.ladder_refused(crate::eventlog::Actor::Player(slot), index, end, feet) {
        input.run = false;
        walk_keys(input, facing, yaw_of(sub(to, feet)));
    }
}

/// Where a member waiting faces: the squad's front, the side with more room, the rear, and
/// then round again turned a little
fn arc_yaw(sim: &Sim, feet: V3, rank: usize, front: f32) -> f32 {
    let waist = [feet[0], feet[1] + 90.0, feet[2]];
    let room = |yaw: f32| sim.world.body_raycast(waist, horizontal(yaw), 1500.0).unwrap_or(1500.0);
    let side = if room(front + 90.0) >= room(front - 90.0) { 90.0 } else { -90.0 };
    let turned = 45.0 * (rank / 3) as f32 * if rank % 2 == 0 { 1.0 } else { -1.0 };
    front + turned + [0.0, side, 180.0][rank % 3]
}

/// How long a look at a heard shot lasts from the shot, before its pause, and the oldest a heard
/// point may be for a member to look at it, in seconds
const LOOK_LIFE: f32 = crate::sim::original_ai::LOOK_OPERATIVE;
const LOOK_FRESH: f32 = 2.5;
/// Between what and what a member rests after a look before it may look again, in seconds
const LOOK_REST: (f32, f32) = crate::sim::original_ai::LOOK_PAUSE;

/// A member's look at a shot it heard, by the original's rules: it keeps its yaw until `turn_from`
/// (a pause from its lack of Assault), then turns to `at`, and the look ends at `until`
#[derive(Clone, Copy, Debug, PartialEq)]
struct HeardLook {
    at: V3,
    turn_from: f32,
    until: f32,
    /// A look to where his man was lost (`Sim::fight_on_the_move`): he stands for it, and an enemy who shows once
    /// he has turned is fought from inside it
    stands: bool,
}

impl Member {
    /// What its look at a heard shot makes it face at `now`: `None` with no look, `Some(None)` in
    /// the pause (it keeps its yaw), `Some(Some(yaw))` once it turns
    fn look_turn(&self, now: f32, eye: V3) -> Option<Option<f32>> {
        let l = self.look.filter(|l| now <= l.until)?;
        Some((now >= l.turn_from).then(|| yaw_of(sub(l.at, eye))))
    }
}

/// A draw between 0 and 1 for a member's look, from the run's seed, the sim's own draws and the
/// tick; `salt` keeps the pause's draw apart from the rest's
fn look_draw(seed: u64, sim: &Sim, slot: usize, salt: u64) -> f32 {
    draw(seed ^ sim.rng ^ salt, sim.tick_number(), slot)
}

/// Starts `m`'s look at a shot heard at `at`, `age` seconds ago, when the original's would: it has
/// no target and no look, its rest is over, it is not on a ladder or off its sector in a room
/// clear (`clearing`), the point is fresh, and it is not already inside the view's `half_angle`
/// (degrees) as `facing` has it. Whether it did start one.
fn start_look(sim: &Sim, m: &mut Member, seed: u64, facing: f32, half_angle: f32, clearing: bool, at: V3, age: f32, stands: bool) -> bool {
    let now = sim.time;
    if !(sim.heard_look || stands) || m.target.is_some() || m.look.is_some() || now < m.look_rest || clearing || age >= LOOK_FRESH || sim.players[m.slot].ladder.is_some() {
        return false;
    }
    if angle_between(facing, yaw_of(sub(at, sim.eye(m.slot)))).abs() <= half_angle {
        return false;
    }
    let assault = m.stats.map_or(50.0, |s| s.0);
    let delay = crate::sim::original_ai::look_delay(assault, look_draw(seed, sim, m.slot, 0));
    m.look = Some(HeardLook { at, turn_from: now + delay, until: now - age + LOOK_LIFE + delay, stands });
    true
}

/// A test's look to a noise at `at`, begun at `now`
#[cfg(test)]
fn heard_look_for_test(at: V3, now: f32) -> HeardLook {
    HeardLook { at, turn_from: now, until: now + 100.0, stands: false }
}

/// Ends the looks that are over (or whose member has a target, or fell), each resting a draw
/// between `LOOK_REST` before its next
fn end_looks(sim: &Sim, members: &mut [Member], seed: u64) {
    if !sim.heard_look && !sim.fight_on_the_move {
        return;
    }
    let now = sim.time;
    for m in members {
        if m.look.is_some_and(|l| now > l.until || (m.target.is_some() && !(l.stands && now >= l.turn_from)) || !alive(sim, m.slot)) {
            m.look = None;
            m.look_rest = now + LOOK_REST.0 + (LOOK_REST.1 - LOOK_REST.0) * look_draw(seed, sim, m.slot, 0x5eed_100c);
        }
    }
}

/// Where a member with nothing to look at faces: by the original's rules the way it faces; the
/// arcs of its rank when the game is before `heard_look` or the setting asks for them
fn wait_yaw(sim: &Sim, wait_arcs: bool, feet: V3, rank: usize, front: f32, facing: f32) -> f32 {
    if sim.heard_look && !wait_arcs { facing } else { arc_yaw(sim, feet, rank, front) }
}

/// The original's look at a grenade: when a grenade a terrorist threw has landed in sight of any
/// member of the team, the whole team crouches and faces it for a moment, once for each grenade
fn look_at_grenades(sim: &Sim, watch: &mut Watch, members: &mut [Member], up: &[usize], now: f32) {
    let landed: Vec<V3> = sim.thrown.iter().filter(|t| t.by.slot == usize::MAX && t.grenade.at_rest).map(|t| t.grenade.pos).collect();
    watch.grenades.retain(|g| landed.contains(g));
    for g in landed {
        if watch.grenades.contains(&g) {
            continue;
        }
        // The point looked for is a little over the grenade
        let over = [g[0], g[1] + 10.0, g[2]];
        let seen = up.iter().any(|&k| sees_grenade(sim, &members[k], over, FIELD, SIGHT));
        if seen {
            watch.grenades.push(g);
            for &k in up {
                members[k].grenade_look = Some((g, now + crate::sim::original_ai::LOOK_AT_GRENADE));
            }
        }
    }
}

/// Whether `m` sees the point `at` of a grenade: within `half` degrees of where he faces and `range` of his eye,
/// nothing between
fn sees_grenade(sim: &Sim, m: &Member, at: V3, half: f32, range: f32) -> bool {
    let eye = sim.eye(m.slot);
    let d = sub(at, eye);
    length(d) <= range && angle_between(m.gunner.facing().0, yaw_of(d)).abs() <= half && sim.man_in_sight(m.slot, eye, at, None, 30.0)
}

/// The stock team and a terrorist's grenade, as the original has it: a frag or a flashbang, in flight or lying, that
/// a man of the team sees turns every man of the team to it for a moment, and then each runs to cover from it. A man
/// notices a given grenade once
fn see_grenades(sim: &Sim, members: &mut [Member], up: &[usize], alert: crate::mission::Alertness, now: f32) {
    let live: Vec<(u32, V3)> = sim.thrown.iter()
        .filter(|t| t.by.slot == usize::MAX && t.flying.id != 0 && !t.def.as_ref().is_some_and(|d| d.is_smoke()))
        .map(|t| (t.flying.id, t.grenade.pos))
        .collect();
    for &(id, g) in &live {
        for &k in up {
            let m = &members[k];
            let (half, range) = if sim.operative_sight {
                let zoom = if sim.weapon_zooms { sim.magnification(m.slot) } else { 1.0 };
                let (half, range) = crate::sim::terrorist::view_through(alert, sim.sight, zoom);
                (half.to_degrees(), range)
            } else {
                (FIELD, SIGHT)
            };
            if m.noticed_grenade == id || !sees_grenade(sim, m, g, half, range.min(crate::sim::original_ai::GRENADE_NOTICE_REACH)) {
                continue;
            }
            let looking = m.grenade_look.is_some_and(|(_, until)| now < until);
            members[k].noticed_grenade = id;
            if looking {
                continue;
            }
            let until = now + crate::sim::original_ai::LOOK_AT_GRENADE;
            for &j in up {
                members[j].grenade_look = Some((g, until));
                members[j].shun = Some(Shun { grenade: id, at: g, look_until: until, give_up: now + crate::sim::original_ai::COVER_LIFE });
            }
        }
    }
    // While the look lasts the place follows the grenade
    for &k in up {
        let m = &mut members[k];
        if let Some(s) = m.shun.as_mut().filter(|s| now < s.look_until)
            && let Some(&(_, at)) = live.iter().find(|l| l.0 == s.grenade)
        {
            s.at = at;
            m.grenade_look = Some((at, s.look_until));
        }
    }
}

/// The original's reload for a member: not engaging, it reloads when the magazine is nearly empty
/// and it has a spare; engaging, with an empty gun it takes out the other one if that is loaded and
/// has spare rounds, else it reloads, crouched where it stands. At a sniper's post (`sniping`) it
/// reloads, and elsewhere the rifle stays away
fn reload_original(sim: &Sim, slot: usize, engaged: bool, sniping: bool, input: &mut Input) {
    let p = &sim.players[slot];
    if p.reload_until.is_some() {
        input.crouch |= engaged && p.ammo == 0;
        return;
    }
    if p.equipped_grenade || p.throw.is_some() {
        return;
    }
    let spare = p.reserve > 0;
    if !engaged {
        let shotgun = p.arms.weapon().is_some_and(|w| w.reload_class == "shotgun");
        if spare && crate::sim::original_ai::wants_reload(p.ammo, p.arms.magazine(sim.magazine), shotgun) {
            input.reload = true;
        }
    } else if p.ammo == 0 {
        let other = p.arms.held.get(1 - p.arms.current.min(1)).filter(|h| h.ammo > 0);
        let put_away = p.arms.current != 0 && other.is_some_and(|h| h.weapon.hold == "sniper");
        if spare && (sniping || put_away || other.is_none_or(|h| h.reserve == 0)) {
            input.crouch = true;
            input.reload = true;
        } else if other.is_some() {
            input.gun = true;
        }
    }
}

/// The terrorists a member at `eye`, facing `facing`, sees: alive, within its sight and field
/// of view (or all round), and with nothing in between
fn scan(sim: &Sim, slot: usize, eye: V3, facing: f32, all_round: bool) -> Vec<Sighting> {
    (0..sim.npcs.len()).filter_map(|i| sighting(sim, eye, i)).filter_map(|s| {
        let d = sub(s.aim, eye);
        if !(all_round || angle_between(facing, yaw_of(d)).abs() <= FIELD) {
            return None;
        }
        aim_at_clear_part(sim, s, |part| {
            let of = Some(crate::sim::Actor::Npc(s.npc));
            sim.man_in_sight(slot, eye, part, of, 30.0) && can_hit(sim, slot, eye, part, of)
        })
    }).collect()
}

/// How far a member's look may find anyone: `SIGHT`, or with `Sim::operative_sight` as far as the
/// reach the mission and the team's alertness give, which has no fixed ceiling
pub(crate) fn sight_cap(sim: &Sim) -> f32 {
    if sim.operative_sight { f32::INFINITY } else { SIGHT }
}

/// How far, and where, a look sees one terrorist
#[derive(Clone, Copy, PartialEq)]
enum Zone {
    Out,
    Glimpse,
    Full,
}

/// `scan` by the original's rules: a member sees in full out to its reach at the team's
/// alertness (`reach_share` of `SIGHT`), and glimpses beyond it, out to `GLIMPSE_SHARE` times that.
/// With `Sim::operative_sight` it sees as the original's operatives do instead: out to the
/// mission's sight at the team's alertness, scaled by how the member stands and moves and by how
/// visible each terrorist is, in the alertness's cone. A scope he looks through carries that further, in a
/// narrower cone (`terrorist::view_through`); one just hit, who looks all round, does so with the bare eye.
/// Returns the sighted terrorists, and whether any was only glimpsed.
fn scan_by_alert(sim: &Sim, slot: usize, eye: V3, (facing, pitch): (f32, f32), all_round: bool, alert: crate::mission::Alertness) -> (Vec<Sighting>, bool) {
    if !sim.operative_sight {
        return scan_with_reach(sim, slot, eye, facing, all_round, SIGHT * crate::sim::original_ai::reach_share(alert));
    }
    // The cone tilts with his gun: who aims up a wall at a window sees into it
    let (level, tilt) = (horizontal(facing), pitch.to_radians());
    let look = [level[0] * tilt.cos(), tilt.sin(), level[2] * tilt.cos()];
    scan_zoned(sim, slot, eye, f32::INFINITY, zone_by_alert(sim, slot, eye, look, all_round, alert))
}

/// How the man in `slot`, eyes at `eye`, looking along `look` or `all_round`, sees whoever stands somewhere, by the
/// original's rules at his team's alertness: `scan_by_alert`
fn zone_by_alert(sim: &Sim, slot: usize, eye: V3, look: V3, all_round: bool, alert: crate::mission::Alertness) -> impl Fn(&Sighting) -> Zone {
    use crate::sim::original_ai::GLIMPSE_SHARE;
    let p = &sim.players[slot];
    let pace = Pace::of(sim, p);
    let factor = crate::sim::brain::perceive::viewer_factor(p.player.crouched, pace.moving && !pace.walking, sim.operative_stunned(slot));
    let bare = crate::sim::terrorist::view_of(alert, sim.sight).1 * factor;
    let (half, range) = crate::sim::terrorist::view_through(alert, sim.sight, if sim.weapon_zooms { sim.magnification(slot) } else { 1.0 });
    let range = range * factor;
    move |s| {
        let n = &sim.npcs[s.npc];
        let visible = crate::sim::terrorist::visibility(kneels(n.stance), n.walking);
        let (full, glimpse) = if all_round {
            (s.dist <= bare * visible, s.dist <= bare * visible * GLIMPSE_SHARE)
        } else {
            (crate::sim::terrorist::sees_along(half, range, eye, look, s.aim, visible), crate::sim::terrorist::sees_along(half, range, eye, look, s.aim, visible * GLIMPSE_SHARE))
        };
        if full { Zone::Full } else if glimpse { Zone::Glimpse } else { Zone::Out }
    }
}

/// The characters the man in `slot` has in sight now, terrorists and hostages, each with whether he sees it in full or only
/// glimpses it, by the original's rules at his team's alertness
fn knows(sim: &Sim, slot: usize, alert: crate::mission::Alertness) -> Vec<(usize, bool)> {
    if sim.players.get(slot).is_none_or(|p| !p.active || p.hp <= 0.0 || p.respawn_at.is_some()) {
        return Vec::new();
    }
    let eye = sim.eye(slot);
    let zone = zone_by_alert(sim, slot, eye, sim.gaze(slot), false, alert);
    let in_line = |part: V3, i: usize| sim.man_in_sight(slot, eye, part, Some(crate::sim::Actor::Npc(i)), 30.0);
    (0..sim.npcs.len()).filter(|&i| sim.npcs[i].in_play() && !sim.npcs[i].health.is_dead()).filter_map(|i| {
        let s = person_at(sim, eye, i, f32::INFINITY)?;
        let place = zone(&s);
        (place != Zone::Out && (in_line(s.aim, i) || in_line(head_of(sim, i), i))).then_some((i, place == Zone::Full))
    }).collect()
}

/// The terrorist `npc` as the man `m`, eyes at `eye`, only glimpses him now: in his aim cone, in the line of sight, and
/// within a glimpse of his team's alertness
fn still_glimpsed(sim: &Sim, m: &Member, eye: V3, npc: usize, alert: crate::mission::Alertness) -> Option<Sighting> {
    let s = sighting_to(sim, eye, npc, sight_cap(sim))?;
    if !eyes_on(sim, m.slot, eye, npc) {
        return None;
    }
    let on = crate::sim::terrorist::facing(m.gunner.facing().0, yaw_of(sub(s.aim, eye)));
    let seen = !sim.operative_sight || zone_by_alert(sim, m.slot, eye, sim.gaze(m.slot), false, alert)(&s) != Zone::Out;
    (on && seen).then_some(s)
}

/// `scan_by_alert` for a reach given
fn scan_with_reach(sim: &Sim, slot: usize, eye: V3, facing: f32, all_round: bool, reach: f32) -> (Vec<Sighting>, bool) {
    use crate::sim::original_ai::GLIMPSE_SHARE;
    scan_zoned(sim, slot, eye, SIGHT, |s| {
        let d = sub(s.aim, eye);
        if !(all_round || angle_between(facing, yaw_of(d)).abs() <= FIELD) || s.dist > reach * GLIMPSE_SHARE {
            Zone::Out
        } else if s.dist > reach {
            Zone::Glimpse
        } else {
            Zone::Full
        }
    })
}

/// The terrorists within `cap` that `zone` puts in full sight or a glimpse and that are in the
/// line of sight: those in full are sighted, and whether any was only glimpsed is returned too
fn scan_zoned(sim: &Sim, watcher: usize, eye: V3, cap: f32, zone: impl Fn(&Sighting) -> Zone) -> (Vec<Sighting>, bool) {
    let mut glimpsed = false;
    let found = (0..sim.npcs.len()).filter_map(|i| sighting_to(sim, eye, i, cap)).filter_map(|s| {
        let place = zone(&s);
        if place == Zone::Out {
            return None;
        }
        // Under `Sim::fight_on_the_move` sight is one ray, eye to eye, and the aim stays on the chest
        if sim.fight_on_the_move && sim.original_brain {
            if !eyes_on(sim, watcher, eye, s.npc) {
                return None;
            }
            glimpsed |= place == Zone::Glimpse;
            return (place == Zone::Full).then_some(s);
        }
        // Seen when the chest is in sight, or with `aim_at_seen_part` the head
        let in_sight = |part: V3| sim.man_in_sight(watcher, eye, part, Some(crate::sim::Actor::Npc(s.npc)), 30.0);
        let (chest_at, chest) = (s.aim, in_sight(s.aim));
        if !chest && !(sim.aim_at_seen_part && in_sight(head_of(sim, s.npc))) {
            return None;
        }
        if place == Zone::Glimpse {
            glimpsed = true;
            return None;
        }
        aim_at_clear_part(sim, s, |part| (if part == chest_at { chest } else { in_sight(part) }) && can_hit(sim, watcher, eye, part, Some(crate::sim::Actor::Npc(s.npc))))
    }).collect();
    (found, glimpsed)
}

/// A draw between 0 and 1 from the run's seed, the tick and the member, for the squad's choices
/// that the original makes by chance
fn draw(seed: u64, tick: u32, slot: usize) -> f32 {
    let mut x = seed ^ (tick as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (slot as u64 + 1).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// Whether the man in `slot`, eyes at `eye`, sees terrorist `i` by the one ray to that man's eyes
fn eyes_on(sim: &Sim, slot: usize, eye: V3, i: usize) -> bool {
    let to = sim.npc_eye(&sim.npcs[i]);
    sim.man_in_sight(slot, eye, to, Some(crate::sim::Actor::Npc(i)), 1.0) && !sim.third_man(eye, to, crate::sim::Actor::Player(slot), crate::sim::Actor::Npc(i))
}

/// Whether a shot fired from `eye` reaches `aim`, `dist` away, as a player's bullet is stopped:
/// by every closed door and wall of the level, not just those of the rooms about. Glass does
/// not stop it: the bullet breaks it and goes on, so a target seen through a pane is one to fire at.
/// Leaves do not stop it either (`leaves`), but they hide: none fires at one he cannot see.
/// By `viewer_ray` the shot is the man's own too: from his start room, to the man `of` (none: a place).
fn can_hit(sim: &Sim, slot: usize, eye: V3, aim: V3, of: Option<crate::sim::Actor>) -> bool {
    // Under `Sim::round_rooms` the man's own round is the whole test, and leaves hide the man from it as before
    if sim.round_rooms_on() {
        return sim.round_reaches_man(crate::sim::Shooter::Player(slot), eye, aim, of) && (!sim.world.leaves || sim.own_look_at(crate::sim::Shooter::Player(slot), eye, aim, of) == Some(true));
    }
    line_open(sim, eye, aim) && sim.round_reaches_man(crate::sim::Shooter::Player(slot), eye, aim, of)
}

/// `can_hit` but for the start room of the man's own shot
fn line_open(sim: &Sim, eye: V3, aim: V3) -> bool {
    let near = dist3(aim, eye) - 30.0;
    sim.shot_reach(eye, aim) >= near && (!sim.world.leaves || sim.bot_sight_reach(eye, aim) >= near)
}

/// The height of a head above a man's feet, as a share of his height: where a terrorist takes a
/// player's head to be, so that both sides aim at the same place
const HEAD_AT: f32 = 0.94;

/// Where terrorist `i`'s head and chest are as his body is posed (`Characters::aim_points`), with `aim_at_seen_part`; by
/// the rule before it a man is aimed at by his height alone
fn posed_points(sim: &Sim, i: usize) -> Option<(V3, V3)> {
    if !sim.aim_at_seen_part {
        return None;
    }
    sim.characters.as_ref()?.aim_points(sim.npcs.get(i)?, sim.time, sim.fall_clock())
}

/// Where terrorist `i`'s head is, as he is posed; with no body to pose, by the height he stands or kneels at
fn head_of(sim: &Sim, i: usize) -> V3 {
    if let Some((head, _)) = posed_points(sim, i) {
        return head;
    }
    let n = &sim.npcs[i];
    // A terrorist is drawn, and hit, at his own height: his actor's height scale
    let height = sim.world.params().body_height(kneels(n.stance)) * n.scale[1];
    [n.pos[0], n.floor + HEAD_AT * height, n.pos[2]]
}

/// The sighting `s` (aimed at the chest) aimed at the part of the terrorist `clear` finds a line
/// to: the chest if its line is clear; else, with `aim_at_seen_part`, the head if its line is; else
/// none. `dist` stays the chest's, so that which terrorist is nearest is as before whichever part
/// is aimed at. Without the rule only the chest counts, as before it.
fn aim_at_clear_part(sim: &Sim, s: Sighting, clear: impl Fn(V3) -> bool) -> Option<Sighting> {
    if clear(s.aim) {
        return Some(s);
    }
    if !sim.aim_at_seen_part {
        return None;
    }
    let head = head_of(sim, s.npc);
    clear(head).then_some(Sighting { aim: head, ..s })
}

/// Which part of terrorist `i` a look's `aim` is: his head, where the look went on to it, else his chest
fn part_at(sim: &Sim, i: usize, aim: V3) -> &'static str {
    if sim.aim_at_seen_part && aim == head_of(sim, i) { "head" } else { "chest" }
}

/// A sighting `s` kept between looks from `eye` while a shot reaches it (`can_hit`): at the chest,
/// else (with `aim_at_seen_part`) at the head
fn in_reach(sim: &Sim, slot: usize, eye: V3, s: Sighting) -> Option<Sighting> {
    aim_at_clear_part(sim, s, |part| can_hit(sim, slot, eye, part, Some(crate::sim::Actor::Npc(s.npc))))
}

/// Terrorist `i` as a target from `eye`, if it is alive, has not given up, and is in range
pub(super) fn sighting(sim: &Sim, eye: V3, i: usize) -> Option<Sighting> {
    sighting_to(sim, eye, i, SIGHT)
}

/// `sighting` for a farthest distance given
fn sighting_to(sim: &Sim, eye: V3, i: usize, cap: f32) -> Option<Sighting> {
    let n = sim.npcs.get(i)?;
    if n.mind.is_none() || !n.in_play() || n.health.is_dead() || n.surrendered() {
        return None;
    }
    person_at(sim, eye, i, cap)
}

/// Where a look from `eye` finds character `i`, within `cap`, whoever and however he is
fn person_at(sim: &Sim, eye: V3, i: usize, cap: f32) -> Option<Sighting> {
    let n = sim.npcs.get(i)?;
    let height = sim.world.params().body_height(kneels(n.stance));
    let by_height = [n.pos[0], n.floor + 0.65 * height, n.pos[2]];
    if dist3(by_height, eye) > cap + height {
        return None;
    }
    let aim = posed_points(sim, i).map_or(by_height, |(_, chest)| chest);
    let dist = dist3(aim, eye);
    (dist <= cap && dist > 1.0).then_some(Sighting { npc: i, aim, dist, floor: n.floor })
}

/// Whether a team's man takes out his other gun, at a sniper's post (`sniping`) or not. Told to be `silent`, and not at a post, he
/// changes a loud gun for a suppressed one that has rounds. A sniper's rifle in the first place is put away anywhere but at his post.
/// And he goes back to his first gun, while it is loaded and both have spare rounds, when he need not be silent or it is suppressed;
/// to a sniper's rifle at his post only
fn other_gun_wanted(p: &crate::sim::PlayerState, silent: bool, sniping: bool) -> bool {
    let arms = &p.arms;
    let (Some(first), Some(second), Some(now)) = (arms.held.first(), arms.held.get(1), arms.held.get(arms.current)) else { return false };
    let rifle = first.weapon.hold == "sniper";
    let first_fits = first.reserve > 0 && (sniping || !rifle);
    if silent && !sniping && !now.weapon.suppressed {
        let (other, fits) = if arms.current == 0 { (second, second.reserve > 0) } else { (first, first_fits) };
        if other.weapon.suppressed && fits && (other.ammo > 0 || p.reserve > 0) {
            return true;
        }
    }
    if arms.current == 0 {
        return rifle && !sniping && second.reserve > 0;
    }
    first_fits && first.ammo > 0 && p.reserve > 0 && (rifle || !silent || first.weapon.suppressed)
}

/// Whether another player stands in the line of fire from `eye` to `aim`, and if so on which
/// side of it, which is positive to the left of the shooter
fn friend_blocking(sim: &Sim, me: usize, eye: V3, aim: V3) -> Option<f32> {
    let d = sub(aim, eye);
    let dist = length(d);
    if dist < 1.0 {
        return None;
    }
    let dir = d.map(|v| v / dist);
    sim.players.iter().enumerate().filter(|(i, p)| *i != me && p.active && p.respawn_at.is_none()).find_map(|(_, p)| {
        let feet = p.player.pos;
        [20.0, 90.0, 150.0].into_iter().find_map(|up| {
            let q = sub([feet[0], feet[1] + up, feet[2]], eye);
            let along = (q[0] * dir[0] + q[1] * dir[1] + q[2] * dir[2]).clamp(0.0, dist);
            (along < dist - 30.0 && length(sub(q, dir.map(|v| v * along))) < FRIEND_RADIUS).then(|| dir[0] * q[2] - dir[2] * q[0])
        })
    })
}

/// A way aside being taken from friends in the line of fire
#[derive(Clone, Copy, Debug)]
struct Aside {
    /// The side the friend stood on that he steps away from, as `friend_blocking` has it
    side: f32,
    /// Where he last got on, and when
    at: V3,
    since: f32,
}

/// The side to step away from with friends in the line of fire (`blocked`, of `friend_blocking`): that of the first of them, kept
/// until the line is clear. Between two friends he goes on past the second and not back to the first, for ever between them. Only
/// where he gets no further does he try the other way
fn keep_aside(aside: &mut Option<Aside>, blocked: Option<f32>, feet: V3, now: f32) -> Option<f32> {
    let Some(side) = blocked else {
        *aside = None;
        return None;
    };
    let a = aside.get_or_insert(Aside { side, at: feet, since: now });
    if flat(feet, a.at) > ASIDE_ON {
        (a.at, a.since) = (feet, now);
    } else if now - a.since > ASIDE_STOPPED {
        *a = Aside { side: -a.side, at: feet, since: now };
    }
    Some(a.side)
}

/// Whether a member at `feet` can walk straight to `goal`: nothing solid in the way at the knee
/// or the waist, and floor all along it at about the height of the two ends
pub(super) fn direct_clear(sim: &Sim, feet: V3, goal: V3) -> bool {
    direct_clear_within(sim, feet, goal, 1200.0)
}

/// `direct_clear` for a way no longer than `reach`
pub(super) fn direct_clear_within(sim: &Sim, feet: V3, goal: V3, reach: f32) -> bool {
    let d = flat(feet, goal);
    if d < 1.0 {
        return true;
    }
    if d > reach || (goal[1] - feet[1]).abs() > 60.0 {
        return false;
    }
    let dir = [(goal[0] - feet[0]) / d, 0.0, (goal[2] - feet[2]) / d];
    if [30.0, 90.0].into_iter().any(|up| sim.world.body_raycast([feet[0], feet[1] + up, feet[2]], dir, d).is_some()) {
        return false;
    }
    let step_up = sim.world.params().step_up;
    let mut t = 60.0;
    while t < d {
        let y = feet[1] + (goal[1] - feet[1]) * t / d;
        let floor = sim.world.ground_at(feet[0] + dir[0] * t, feet[2] + dir[2] * t, y + step_up);
        if !floor.is_some_and(|g| (g - y).abs() <= 50.0) {
            return false;
        }
        t += 60.0;
    }
    true
}

/// Whether the player at `human` could see `spot`, standing there: in front of them, and clear
fn seen_by(sim: &Sim, human: usize, spot: V3) -> bool {
    let Some(p) = sim.players.get(human).filter(|p| p.active && p.respawn_at.is_none()) else { return false };
    let eye = sim.eye(human);
    let chest = [spot[0], spot[1] + CHEST, spot[2]];
    let d = sub(chest, eye);
    let dist = length(d);
    dist < 5000.0 && angle_between(dequantize(p.look.0), yaw_of(d)).abs() < 75.0 && sim.man_in_sight(human, eye, chest, None, 30.0)
}

/// A checked place behind or beside `pace` to put a stuck member: on floor, with a clear line to
/// the one it follows, room for a body, no one standing there, on the grid, and out of the
/// player's sight
fn relocation(sim: &Sim, nav: Option<&Navigation>, human: usize, pace: &Pace, me: usize) -> Option<V3> {
    let from = [pace.at[0], pace.at[1] + 90.0, pace.at[2]];
    let ways = [(180.0, 150.0), (180.0, 250.0), (180.0, 350.0), (90.0, 150.0), (-90.0, 150.0), (90.0, 250.0), (-90.0, 250.0)];
    ways.into_iter().find_map(|(turn, reach)| {
        let way = horizontal(pace.yaw + turn);
        let (x, z) = (pace.at[0] + way[0] * reach, pace.at[2] + way[2] * reach);
        let y = sim.world.ground_at(x, z, pace.at[1] + 60.0).filter(|y| *y >= pace.at[1] - 60.0)?;
        let spot = [x, y, z];
        let clear = sim.world.body_raycast(from, way, reach).is_none();
        let roomy = sim.world.wall_clearance(&Player::new(spot)) >= 0.0;
        let free = sim.players.iter().enumerate().all(|(i, p)| i == me || !p.active || flat(p.player.pos, spot) > 60.0);
        let on_grid = nav.is_none_or(|n| n.grid.attached(&sim.world, spot, &sim.standing_rooms(spot, None).0));
        (clear && roomy && free && on_grid && !seen_by(sim, human, spot) && reached_unlocked(sim, nav, me, human, spot)).then_some(spot)
    })
}

/// Whether member `me` may be put at `spot`: not where the grid joins it to where it stands only by
/// ways through a locked door (a member stranded on a part of the grid of its own may be brought
/// back), and not where no way leads from `spot` to the player `team` (when active)
fn reached_unlocked(sim: &Sim, nav: Option<&Navigation>, me: usize, team: usize, spot: V3) -> bool {
    let Some(n) = nav else { return true };
    let feet = sim.players[me].player.pos;
    let rooms = |p: V3| sim.standing_rooms(p, None).0;
    let locked: Vec<u32> = sim.gadgets.locked.iter().filter_map(|&d| sim.doors.get(d)?.portal.map(|p| p as u32)).collect();
    if n.grid.only_past(&sim.world, feet, &rooms(feet), spot, &rooms(spot), &locked) {
        return false;
    }
    match sim.players.get(team).filter(|p| p.active && p.respawn_at.is_none()) {
        Some(p) => n.grid.path_past_doors(&sim.world, spot, &rooms(spot), p.player.pos, &rooms(p.player.pos), &[], &[]).is_ok(),
        None => true,
    }
}

/// How far a stuck member may be put back from where it stands, at most (ours): a short hop, not a
/// move somewhere else
const PUT_BACK_HOP: f32 = 200.0;

/// With `Sim::safe_put_back`: a checked place a short hop (`PUT_BACK_HOP`) from where stuck member `me`
/// stands, turned toward where it goes (`pace`) first: on floor within a step of its own, with a clear
/// line from it, room for a body, no one standing there, and on the part of the grid from which a way
/// leads to where it goes (never an island of the grid it could not leave). None while the player
/// (`viewer`) sees the member, and no place the player would see it come to: it is not seen to vanish.
fn put_back(sim: &Sim, nav: Option<&Navigation>, viewer: usize, pace: &Pace, me: usize) -> Option<V3> {
    let feet = sim.players[me].player.pos;
    if seen_by(sim, viewer, feet) {
        return None;
    }
    let step = sim.world.params().step_up;
    let from = [feet[0], feet[1] + 90.0, feet[2]];
    let toward = yaw_of(sub(pace.at, feet));
    let rooms_to = sim.standing_rooms(pace.at, None).0;
    let turns = [0.0, 45.0, -45.0, 90.0, -90.0, 135.0, -135.0, 180.0];
    [PUT_BACK_HOP * 0.6, PUT_BACK_HOP].into_iter().flat_map(|reach| turns.map(|t| (t, reach))).find_map(|(turn, reach)| {
        let way = horizontal(toward + turn);
        let (x, z) = (feet[0] + way[0] * reach, feet[2] + way[2] * reach);
        let y = sim.world.ground_at(x, z, feet[1] + step).filter(|y| (*y - feet[1]).abs() < step)?;
        let spot = [x, y, z];
        let clear = sim.world.body_raycast(from, way, reach).is_none();
        let roomy = sim.world.wall_clearance(&Player::new(spot)) >= 0.0;
        let free = sim.players.iter().enumerate().all(|(i, p)| i == me || !p.active || flat(p.player.pos, spot) > 60.0);
        if !(clear && roomy && free) || seen_by(sim, viewer, spot) {
            return None;
        }
        let leads = nav.is_none_or(|n| n.grid.path_past_doors(&sim.world, spot, &sim.standing_rooms(spot, None).0, pace.at, &rooms_to, &[], &[]).is_ok());
        (leads && reached_unlocked(sim, nav, me, viewer, spot)).then_some(spot)
    })
}

/// The grid point nearest `near` that has floor, within `within`
fn nearest_grid_floor(nav: &Navigation, near: V3, within: f32) -> Option<V3> {
    nav.grid.points().map(|(_, at, _)| (dist3(at, near), at)).filter(|(d, _)| *d <= within).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, at)| at)
}

/// Floor straight below `from`, within `GO_DROP`
fn floor_below(sim: &Sim, from: V3) -> Option<V3> {
    let hit = sim.world.raycast_hit(from, [0.0, -1.0, 0.0], GO_DROP)?;
    (hit.normal[1] >= FLOOR_NORMAL).then(|| [from[0], from[1] - hit.dist, from[2]])
}

/// One candidate off a wall: a little off the surface, `step` along `way`, and down to the floor
fn step_off(sim: &Sim, hit: V3, normal: V3, way: V3, step: f32) -> Option<V3> {
    let start = [0, 1, 2].map(|k| hit[k] + normal[k] * 4.0);
    let candidate = [0, 1, 2].map(|k| start[k] + way[k] * step);
    if sim.world.raycast(start, way, step).is_some() {
        return None;
    }
    floor_below(sim, candidate)
}

/// The floor point a look from `eye` along the unit vector `dir` means, for a player standing at
/// `feet` and facing `yaw`: where it meets floor, else off the wall or ceiling it meets, else the floor below where it
/// ends; kept if it is not far above or below the player and, if the level has a grid, moved to it when
/// it is far from it. None when there is no such place.
pub fn resolve_go_point(sim: &Sim, nav: Option<&Navigation>, eye: V3, dir: V3, feet: V3, yaw: f32) -> Option<V3> {
    let above = if nav.is_some() { GO_ABOVE_ROUTED } else { GO_ABOVE };
    let level = |p: V3| (p[1] <= feet[1] + above && p[1] >= feet[1] - GO_BELOW).then_some(p);
    let found = match sim.world.raycast_hit(eye, dir, GO_REACH) {
        None => {
            let end = [0, 1, 2].map(|k| eye[k] + dir[k] * GO_REACH);
            floor_below(sim, end).or_else(|| nearest_grid_floor(nav?, end, GO_ON_GRID))?
        }
        Some(h) => {
            let at = [0, 1, 2].map(|k| eye[k] + dir[k] * h.dist);
            if h.normal[1] >= FLOOR_NORMAL {
                at
            } else {
                // A wall, a ceiling or a steep slope: off it along its level normal, and back
                // toward the player along the look
                let unit = |v: V3| { let l = length(v); (l > 0.01).then(|| v.map(|c| c / l)) };
                let back = unit([-dir[0], 0.0, -dir[2]]).unwrap_or_else(|| horizontal(yaw + 180.0));
                let level_normal = [h.normal[0], 0.0, h.normal[2]];
                let away = if length(level_normal) < 0.3 { back } else { level_normal.map(|c| c / length(level_normal)) };
                step_off(sim, at, h.normal, away, GO_STEPS[0])
                    .or_else(|| step_off(sim, at, h.normal, away, GO_STEPS[1]))
                    .or_else(|| step_off(sim, at, h.normal, back, GO_STEPS[0] * 1.5))
                    .or_else(|| step_off(sim, at, h.normal, back, GO_STEPS[2]))
                    .or_else(|| nearest_grid_floor(nav?, at, GO_ON_GRID))?
            }
        }
    };
    let found = level(found)?;
    // A point far from the grid has no route: move it to the grid's nearest floor
    let Some(map) = nav else { return Some(found) };
    match nearest_grid_floor(map, found, GO_SNAP) {
        Some(at) if dist3(at, found) > GO_ON_GRID => level(at),
        _ => Some(found),
    }
}

/// Where the player looks from and along, for an order
struct Look {
    eye: V3,
    /// A unit vector in map space
    dir: V3,
    yaw: f32,
}

impl Look {
    /// The player's own view, or `aim` (yaw and pitch in degrees, as the camera has them) in its
    /// place
    fn new(sim: &Sim, human: usize, aim: Option<(f32, f32)>) -> Look {
        let (yaw, pitch) = match aim {
            Some((yaw, pitch)) => {
                let mut input = Input::default();
                input.set_look(yaw, pitch);
                input.look()
            }
            None => {
                let (yaw, pitch) = sim.players[human].look;
                (dequantize(yaw), Input { pitch, ..Input::default() }.look().1)
            }
        };
        let f = movement::forward(yaw, pitch);
        Look { eye: sim.eye(human), dir: [f[0], f[1], -f[2]], yaw }
    }
}

/// What the smart command found to do
#[derive(Clone, Copy, Debug, PartialEq)]
enum Smart {
    /// No teammate on his feet
    Refused,
    Teammate(usize),
    /// Stack up at the door, the first member to the point
    Door(usize, V3),
    Floor(V3),
    /// A floor point or a door was looked at (which, as the telemetry names it), and the first
    /// member has no way to it
    Unreachable(&'static str),
    Nothing,
}

/// Why no floor point was found to go to
#[derive(Clone, Copy, Debug, PartialEq)]
enum GoFail {
    NoPoint,
    NoRoute,
}

/// A floor point this close to the player's feet is not a place to send the team to: it is where
/// they are
const NEAR_FEET: f32 = 150.0;
/// How far off the crosshair may be for a door to be under it, as the most the line of sight may
/// pass from the door's middle
const DOOR_ON_CROSSHAIR: f32 = 75.0;
/// How far a door under the crosshair may be
const DOOR_LOOK_REACH: f32 = 2500.0;
/// How far from a door's middle the team stands, on the player's side, and how far to the side
const STACK_BACK: f32 = 130.0;
const STACK_SIDE: f32 = 60.0;
/// How far off a door's middle a line along the floor to the stack point starts, to be clear of the leaf
const DOOR_CLEARANCE: f32 = 40.0;

/// How far open a door may be and still count as shut, as a share of its travel
const DOOR_SHUT: f32 = 0.02;

/// Whether the door's leaf is in its doorway
fn door_shut(sim: &Sim, door: usize) -> bool {
    sim.door_states[door].open < DOOR_SHUT
}

/// The door the crosshair is on: the nearest of the shut doors whose middle the line of sight
/// passes within `DOOR_ON_CROSSHAIR` of, with nothing but the door itself between, and of the open
/// doors whose leaf the line of sight strikes. A line through an open doorway is not on the door:
/// it looks past it, at what is beyond.
fn door_under_crosshair(sim: &Sim, eye: V3, dir: V3) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    let struck = sim.world.raycast_hit(eye, dir, DOOR_LOOK_REACH);
    for (i, d) in sim.doors.iter().enumerate() {
        if sim.smart_aim && !door_shut(sim, i) {
            if let Some(hit) = struck.as_ref().filter(|h| h.door == Some(i) && h.dist >= 30.0) {
                if best.is_none_or(|(_, b)| hit.dist < b) {
                    best = Some((i, hit.dist));
                }
            }
            continue;
        }
        for c in [d.center(0.0), d.center(sim.door_states[i].open)] {
            let to = sub(c, eye);
            let along = to[0] * dir[0] + to[1] * dir[1] + to[2] * dir[2];
            if !(30.0..=DOOR_LOOK_REACH).contains(&along) {
                continue;
            }
            if length(sub(to, dir.map(|v| v * along))) > DOOR_ON_CROSSHAIR {
                continue;
            }
            let dist = length(to);
            let seen = sim.world.raycast(eye, to.map(|v| v / dist), dist).is_none_or(|hit| hit >= dist - 70.0);
            if seen && best.is_none_or(|(_, b)| along < b) {
                best = Some((i, along));
            }
        }
    }
    best.map(|(i, _)| i)
}

/// The teammate, of those on their feet in `up`, whose body the line from `eye` along `dir` passes
/// through (the upright body, as wide as a body is, and as tall as he stands or crouches), nearest
/// first, if no wall is between
fn teammate_at(sim: &Sim, up: &[usize], eye: V3, dir: V3) -> Option<usize> {
    let params = sim.world.params();
    let mut best: Option<(usize, f32)> = None;
    for &slot in up {
        let p = &sim.players[slot].player;
        // Recordings from before `Rules::smart_aim`: three points on the body, each within the
        // friendly-fire clearance of the line
        if !sim.smart_aim {
            let feet = p.pos;
            for height in [20.0, 90.0, 150.0] {
                let q = sub([feet[0], feet[1] + height, feet[2]], eye);
                let along = q[0] * dir[0] + q[1] * dir[1] + q[2] * dir[2];
                if along < 20.0 || along > SIGHT || length(sub(q, dir.map(|v| v * along))) > FRIEND_RADIUS {
                    continue;
                }
                if sim.world.raycast(eye, dir, along).is_some() {
                    continue;
                }
                if best.is_none_or(|(_, b)| along < b) {
                    best = Some((slot, along));
                }
            }
            continue;
        }
        let Some(along) = along_through_body(eye, dir, p.pos, params.body_height(p.crouched), params.radius) else { continue };
        if along < 20.0 || along > SIGHT || sim.world.raycast(eye, dir, along).is_some() {
            continue;
        }
        if best.is_none_or(|(_, b)| along < b) {
            best = Some((slot, along));
        }
    }
    best.map(|(slot, _)| slot)
}

/// How far along the line from `eye` along the unit vector `dir` it passes nearest the upright
/// body standing at `feet`, `height` tall and `radius` wide: None when it never comes within
/// `radius` of the body's axis
fn along_through_body(eye: V3, dir: V3, feet: V3, height: f32, radius: f32) -> Option<f32> {
    let q0 = sub(feet, eye);
    let along_at = |s: f32| (q0[0] * dir[0] + (q0[1] + s) * dir[1] + q0[2] * dir[2]);
    let off = |s: f32| {
        let q = [q0[0], q0[1] + s, q0[2]];
        let a = along_at(s);
        length(sub(q, dir.map(|v| v * a)))
    };
    // The distance from the line to a point of the axis, squared, is a quadratic in the height s:
    // its lowest is where its slope is nothing, held to the body's own extent
    let flat_dir = 1.0 - dir[1] * dir[1];
    let slope = q0[1] - (q0[0] * dir[0] + q0[1] * dir[1] + q0[2] * dir[2]) * dir[1];
    let s = if flat_dir > 1e-6 { (-slope / flat_dir).clamp(0.0, height) } else { 0.0 };
    // Looking straight up or down: the body's two ends are all that is left to try
    let near = [s, 0.0, height].into_iter().map(|s| (off(s), s)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    (near.0 <= radius).then(|| along_at(near.1))
}

/// Where to stack at `door` for a player at `feet`: on the player's side of it, a little off the
/// line the player comes along so that the doorway stays clear, on floor with room for a body.
/// The player's side is the side the player stands on, so no wall's direction is needed.
fn door_stack_point(sim: &Sim, nav: Option<&Navigation>, door: usize, feet: V3) -> Option<V3> {
    let centre = sim.doors[door].center(0.0);
    let to_player = [feet[0] - centre[0], 0.0, feet[2] - centre[2]];
    let l = length(to_player);
    let back = if l > 1.0 { to_player.map(|v| v / l) } else { return None };
    let side = [back[2], 0.0, -back[0]];
    let ground = |p: V3| sim.world.ground_at(p[0], p[2], feet[1] + 60.0).filter(|y| (*y - feet[1]).abs() <= 120.0).map(|y| [p[0], y, p[2]]);
    [(STACK_BACK, STACK_SIDE), (STACK_BACK, -STACK_SIDE), (STACK_BACK, 0.0), (2.0 * STACK_BACK, 0.0), (0.6 * STACK_BACK, 0.0)].into_iter().find_map(|(away, across)| {
        let p = [0, 1, 2].map(|k| centre[k] + back[k] * away + side[k] * across);
        let spot = ground(p)?;
        // From just off the leaf, which a shut door's own body would stop at once
        let from = [centre[0] + back[0] * DOOR_CLEARANCE, spot[1] + 60.0, centre[2] + back[2] * DOOR_CLEARANCE];
        let to = [spot[0] - from[0], 0.0, spot[2] - from[2]];
        let reach = length(to);
        let clear = reach < 1.0 || sim.world.body_raycast(from, to.map(|v| v / reach), reach).is_none();
        let roomy = sim.world.wall_clearance(&Player::new(spot)) >= 0.0;
        let on_grid = nav.is_none_or(|n| n.grid.attached(&sim.world, spot, &sim.standing_rooms(spot, None).0));
        (clear && roomy && on_grid).then_some(spot)
    })
}

/// What a single-player game shows of its players, as a server's frame would: so the teammates
/// are drawn as other players are
pub fn frame_of(sim: &Sim) -> Frame {
    let players = sim.players.iter().enumerate().filter(|(_, p)| p.active).map(|(slot, p)| Seen {
        slot,
        feet: p.player.pos,
        look: p.look,
        dead: p.respawn_at,
        crouched: p.player.crouched,
        peek: p.peek, peek_state: p.peek_state,
        joined: p.joined,
    }).collect();
    let grenades = crate::net::proto::thrown_of(sim).into_iter().map(|t| (t.owner, t.pos, t.spin, t.kind, t.round, t.id)).collect();
    Frame { time: sim.time, players, grenades, ..Frame::default() }
}

/// The most teammates there is room for beside the player
pub const MAX_TEAM: usize = MAX_PLAYERS - 1;

#[cfg(test)]
mod diag;

#[cfg(test)]
#[path = "squad/shotlog/tests.rs"]
mod shotlog_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn no_man_fires_at_one_behind_leaves_though_his_bullet_would_reach_him() {
        let level = std::rc::Rc::new(crate::demo::map());
        let world = crate::collision::tests::leaf_world(0);
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.bullet_sight = true;
        sim.world.leaves = true;
        for (z, fires) in [(15.0, true), (35.0, false)] {
            let (eye, aim) = ([200.0, 15.0, z], [400.0, 15.0, z]);
            assert_eq!(can_hit(&sim, 0, eye, aim, None), fires, "z {z}");
        }
    }

    #[test]
    fn an_order_with_a_word_knows_the_message_it_set_while_the_word_shows() {
        let (mut sim, mut squad) = room(3);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        assert_eq!(squad.order_message(sim.time), None);
        squad.command(&mut sim, HUMAN, Command::Hold);
        assert!(squad.order_caption(sim.time).is_some(), "hold has its word");
        let said = sim.players[HUMAN].message.clone();
        assert!((said.1 - (sim.time + CAPTION)).abs() < 1e-4);
        assert_eq!(squad.order_message(sim.time), Some((said.0.as_str(), said.1)));
        assert_eq!(squad.order_message(sim.time + ORDER_SHOWN - 0.01), Some((said.0.as_str(), said.1)));
        assert_eq!(squad.order_message(sim.time + ORDER_SHOWN + 0.01), None, "gone with the word");
    }
    use crate::mission::{Alertness, Stance};
    use crate::sim::aim::MP5K;
    use crate::plan::RoeSpeed;
    use crate::sim::characters::{Gait, Npc};
    use crate::sim::terrorist::Mind;
    use std::path::Path;

    pub(super) const HUMAN: usize = 0;

    /// The box room with the player, and a squad of `count` beside them
    pub(super) fn room(count: usize) -> (Sim, Squad) {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        sim.smart_aim = true;
        sim.respawn = false;
        sim.god = true;
        // The squads' tests go by the rules they were made with; those of the gun handling rule turn it on themselves
        sim.gun_handling = false;
        sim.held_auto = false;
        // and put their terrorists in one team, each to stand where he is put
        sim.team_follow = false;
        // Nor is a team held to its slowest man's pace; those of that rule turn it on themselves
        sim.team_pace = false;
        assert_eq!(sim.add_player(crate::demo::player_spawns(1)[0]), Some(HUMAN));
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, "demo", None)));
        let spawns = crate::demo::player_spawns(MAX_PLAYERS);
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, count).len(), count);
        (sim, squad)
    }

    // An Elite team and no terrorist who fights: what each man does is the same with the rules of the lost enemy and the
    // zones on and off
    #[test]
    fn an_elite_teams_men_move_the_same_under_the_lost_enemy_and_the_zones() {
        let trace = |on: bool, terrorists: bool| {
            let (mut sim, mut squad) = room(2);
            squad.set_ai(RainbowAi::Elite, 11);
            sim.original_brain = true;
            sim.lost_enemy_zones = on;
            let mut npc = terrorist_at([4000.0, 0.0, 4000.0]);
            npc.mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
            npc.mind.as_mut().unwrap().sight = 1.0;
            sim.npcs = if terrorists { vec![npc] } else { Vec::new() };
            let mut out = Vec::new();
            run(&mut sim, &mut squad, 20.0, stand, |sim, _| {
                out.extend(sim.players.iter().flat_map(|p| [p.player.pos[0].to_bits(), p.player.pos[1].to_bits(), p.player.pos[2].to_bits(), u32::from(p.look.0), u32::from(p.look.1 as u16), u32::from(p.player.crouched)]));
            });
            out
        };
        for terrorists in [true, false] {
            assert_eq!(trace(true, terrorists), trace(false, terrorists), "terrorists {terrorists}");
        }
    }

    // Two terrorist teams and one man of one of them knowing of a threat in the zone: the same team's plan goes off, in the
    // same tick, with a stock team and with an Elite one out of sight and hearing
    #[test]
    fn a_zone_trigger_is_the_same_with_an_elite_team_as_with_a_stock_one() {
        use crate::mission::{Condition, Plan, Reaction};
        use crate::sim::terrorist::{Known, Orders, Sign};
        let turned = |ai: RainbowAi| {
            let (mut sim, mut squad) = room(2);
            squad.set_ai(ai, 11);
            (sim.original_brain, sim.original_hearing, sim.original_terrorists, sim.lost_enemy_zones) = (true, true, true, true);
            let at = [0.0, 0.0, -350.0];
            let zone = sim.visibility.player_rooms(&sim.level, at, None);
            let reaction = Reaction { name: "turn".into(), priority: 0, only: false, when: vec![Condition::ThreatInZone(9)], plan: Plan::default() };
            let orders = std::rc::Rc::new(Orders { reactions: vec![reaction], zones: [(9, zone)].into_iter().collect(), ..Orders::default() });
            sim.npcs = (0..2).map(|team| {
                let mut npc = terrorist_at([4000.0 + 500.0 * team as f32, 0.0, 4000.0]);
                let mut mind = npc.mind.take().unwrap().with_orders(team, orders.clone());
                (mind.fire, mind.sight) = (Some(crate::weapon::Mode::Safety), 1.0);
                npc.mind = Some(mind);
                npc
            }).collect();
            let now = sim.time;
            sim.npcs[0].mind.as_mut().unwrap().known.push(Known::of(Sign::Heard, None, at, now));
            let (mut tick, mut first) = (0, [None; 2]);
            run(&mut sim, &mut squad, 2.0, stand, |sim, _| {
                tick += 1;
                for (k, n) in sim.npcs.iter().enumerate() {
                    if n.mind.as_ref().unwrap().active.is_some() {
                        first[k] = first[k].or(Some(tick));
                    }
                }
            });
            first
        };
        let stock = turned(RainbowAi::Original);
        assert!(stock[0].is_some() && stock[1].is_none(), "{stock:?}");
        assert_eq!(turned(RainbowAi::Elite), stock);
    }

    #[test]
    fn the_sim_is_told_the_man_played_for_the_teams_pace_and_none_while_watching() {
        let (mut sim, mut squad) = room(2);
        for watching in [false, true] {
            squad.observing = watching;
            squad.tick(&mut sim, HUMAN, Input::default());
            assert_eq!(sim.pace_played, if watching { vec![] } else { vec![HUMAN] });
        }
    }

    #[test]
    fn a_runner_held_to_a_walk_by_his_teams_pace_is_still_followed_and_seen_as_a_runner() {
        let (mut sim, _) = room(1);
        let p = &sim.players[HUMAN];
        let speed = |m| movement::loaded_pace(m, false, None, p.wounds, p.leg_wounds, false);
        let (walk, run) = (speed(movement::Movement::Walk), speed(movement::Movement::Run));
        sim.load_pace = false;
        let p = &mut sim.players[HUMAN];
        p.pace.cap = Some(walk);
        p.moved_speed = p.pace.walk(run, true);
        assert!(!Pace::of(&sim, &sim.players[HUMAN]).walking);
        sim.players[HUMAN].pace = Default::default();
        assert!(Pace::of(&sim, &sim.players[HUMAN]).walking, "one who goes that fast by himself walks");
    }

    #[test]
    fn a_runner_slowed_by_a_stair_is_still_followed_as_a_runner() {
        let (mut sim, _) = room(1);
        let p = &sim.players[HUMAN];
        let speed = |m| movement::loaded_pace(m, false, None, p.wounds, p.leg_wounds, false);
        let (walk, run) = (speed(movement::Movement::Walk), speed(movement::Movement::Run));
        (sim.load_pace, sim.pace_rules) = (false, true);
        let p = &mut sim.players[HUMAN];
        (p.climb.went, p.moved_speed) = (1.4, run / 1.4);
        assert!(!Pace::of(&sim, &sim.players[HUMAN]).walking, "a runner");
        sim.players[HUMAN].moved_speed = walk / 1.4;
        assert!(Pace::of(&sim, &sim.players[HUMAN]).walking, "a walker on the same stair");
    }

    #[test]
    fn the_sim_is_told_who_goes_by_the_follow_step_this_tick() {
        let (mut sim, mut squad) = room(2);
        // The follow step is the original brain's
        sim.original_brain = true;
        // In a hold the man behind the player stops; the one behind him still closes up
        for (order, follows) in [(Order::Follow, [true, true]), (Order::Hold, [false, true])] {
            squad.order = order;
            squad.tick(&mut sim, HUMAN, Input::default());
            assert_eq!([1, 2].map(|s| sim.players[s].pace.follows), follows);
            assert!(!sim.players[HUMAN].pace.follows);
        }
    }

    // A report: "grenades don't show when thrown": with a team the game draws what moves from
    // this frame, and it left the grenades in the air out
    #[test]
    fn the_single_player_frame_shows_the_grenades_in_the_air() {
        let (mut sim, _squad) = room(2);
        let by = sim.occupant(HUMAN);
        let g = crate::grenade::Grenade { pos: [10.0, 120.0, -30.0], vel: [0.0; 3], fuse: 2.0, spin: 33.0, at_rest: false };
        sim.thrown.push(crate::sim::Thrown { grenade: g, owner: HUMAN, by, side: None, def: None, room: None, flying: Default::default() });
        let frame = frame_of(&sim);
        assert_eq!(frame.grenades, vec![(HUMAN as u8, [10.0, 120.0, -30.0], 33.0, 0, None, 0)]);
    }

    /// What the player does to run toward `to`
    pub(super) fn walk_to(sim: &Sim, to: V3) -> Input {
        let feet = sim.players[HUMAN].player.pos;
        let mut input = Input { forward: true, run: true, ..Input::default() };
        input.set_look(yaw_of(sub(to, feet)), 0.0);
        input
    }

    /// What the player does standing still, looking where they were
    pub(super) fn stand(sim: &Sim) -> Input {
        let (yaw, pitch) = sim.players[HUMAN].look;
        Input { yaw, pitch, run: true, ..Input::default() }
    }

    pub(super) fn run(sim: &mut Sim, squad: &mut Squad, seconds: f32, mut who: impl FnMut(&Sim) -> Input, mut each: impl FnMut(&Sim, &Squad)) {
        for _ in 0..(seconds / TICK).round() as usize {
            let input = who(sim);
            squad.tick(sim, HUMAN, input);
            each(sim, squad);
        }
    }

    /// A man of the team 800 from a terrorist whose gun is on safe, under `original_brain` and `rule`
    /// (`Sim::fight_on_the_move`), seeing as the mission's sight of `sight` has it
    fn facing_one(rule: bool, sight: f32) -> (Sim, Squad) {
        let (mut sim, squad) = room(1);
        (sim.original_brain, sim.operative_sight, sim.fight_on_the_move, sim.sight) = (true, true, rule, sight);
        let mut npc = terrorist_at([0.0, 0.0, 450.0]);
        npc.mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
        npc.mind.as_mut().unwrap().sight = 1.0;
        sim.npcs = vec![npc];
        (sim, squad)
    }

    fn from_him(sim: &Sim, squad: &Squad) -> f32 {
        let at = sim.players[squad.members()[0].slot].player.pos;
        flat(at, sim.npcs[0].pos)
    }

    #[test]
    fn a_man_of_the_team_walks_at_the_enemy_he_fights() {
        for rule in [true, false] {
            let (mut sim, mut squad) = facing_one(rule, 3000.0);
            run(&mut sim, &mut squad, 10.0, stand, |_, _| {});
            assert_eq!(from_him(&sim, &squad) < 220.0, rule, "{}", from_him(&sim, &squad));
        }
    }

    // The floor a step ahead is that of the area his enemy stands in, past the first link on the line to him
    #[test]
    fn the_way_to_an_enemy_needs_floor_ahead_in_the_enemys_area() {
        let (mut sim, _) = facing_one(true, 3000.0);
        sim.sht = Some(crate::sim::sweep::tests::level(100.0, vec![]));
        let way = |sim: &Sim, from: f32, to: f32| sim.way_to_enemy([from, 0.0, 500.0], [to, 0.0, 500.0]);
        assert!(way(&sim, 100.0, 800.0), "both in one area");
        assert!(!way(&sim, 100.0, 1800.0), "the point ahead is not in the area past the link");
        assert!(!way(&sim, 990.0, 1800.0), "that area's floor there is more than a step up");
        sim.sht = Some(crate::sim::sweep::tests::level(0.0, vec![]));
        assert!(way(&sim, 990.0, 1800.0), "a step short of the link, the point ahead is past it");
    }

    // The forward key of any think counts, a plan leg's too: who walks goes on, at him, from 500 down
    #[test]
    fn a_man_of_the_team_on_his_way_walks_at_an_enemy_nearer_than_500() {
        let (mut sim, mut squad) = facing_one(true, 3000.0);
        let seen_at = sim.npcs[0].pos;
        sim.npcs[0].pos = [1.0e6, seen_at[1], 1.0e6];
        let slot = squad.members()[0].slot;
        let from = sim.players[slot].player.pos;
        squad.order = Order::Go { point: [from[0], from[1], from[2] + 600.0], reached: false };
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        let at = sim.players[slot].player.pos;
        assert!(at[2] - from[2] > 50.0, "on his way {from:?} {at:?} {:?}", squad.order);
        sim.npcs[0].pos = [at[0] + 350.0, seen_at[1], at[2] + 200.0];
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        assert!(from_him(&sim, &squad) < 220.0, "{}", from_him(&sim, &squad));
    }

    // The walk ends once the man is lost: he has him for the one tick the line broke in
    #[test]
    fn a_man_of_the_team_does_not_walk_at_an_enemy_he_has_lost() {
        let (mut sim, mut squad) = facing_one(true, 3000.0);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        let d = from_him(&sim, &squad);
        sim.sight = d / 10.0;
        run(&mut sim, &mut squad, LOSE_AFTER * 0.8, stand, |_, _| {});
        assert!(squad.members()[0].target().is_none(), "let go");
        assert!(d - from_him(&sim, &squad) < 30.0, "walked {}", d - from_him(&sim, &squad));
    }

    // He goes on with a man who has become a glimpse, and never starts on one he only glimpses
    #[test]
    fn a_man_of_the_team_keeps_a_glimpsed_enemy_and_does_not_start_on_one() {
        for rule in [true, false] {
            let (mut sim, mut squad) = facing_one(rule, 3000.0);
            run(&mut sim, &mut squad, 0.3, stand, |_, _| {});
            assert_eq!(squad.members()[0].target(), Some(0));
            let d = from_him(&sim, &squad);
            sim.sight = d / 1.5;
            run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
            assert_eq!(squad.members()[0].target().is_some(), rule, "{rule}");
        }
        let (mut sim, mut squad) = facing_one(true, 500.0);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        assert_eq!(squad.members()[0].target(), None);
    }

    // The tick the line to his man breaks he keeps him; in the next he has let him go, and that think does nothing
    #[test]
    fn a_man_of_the_team_holds_a_lost_man_for_one_tick() {
        let (mut sim, mut squad) = facing_one(true, 3000.0);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        assert_eq!(squad.members()[0].target(), Some(0));
        sim.sight = 1.0;
        run(&mut sim, &mut squad, TICK, stand, |_, _| {});
        assert_eq!(squad.members()[0].target(), Some(0), "the tick the line breaks");
        run(&mut sim, &mut squad, TICK, stand, |_, _| {});
        assert_eq!(squad.members()[0].target(), None, "the next");
        assert!(squad.members[0].blank);
        let (mut sim, mut squad) = facing_one(false, 3000.0);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        sim.sight = 1.0;
        run(&mut sim, &mut squad, LOSE_AFTER * 0.8, stand, |_, _| {});
        assert_eq!(squad.members()[0].target(), Some(0), "without the rule he is remembered a while");
    }

    #[test]
    fn a_man_of_the_team_looks_to_where_he_lost_a_man_outside_his_view() {
        for turned in [true, false] {
            let (mut sim, mut squad) = facing_one(true, 3000.0);
            sim.heard_look = true;
            run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
            sim.sight = 1.0;
            if turned {
                let yaw = squad.members[0].gunner.facing().0;
                squad.members[0].gunner.face_now(yaw + 180.0, 0.0);
            }
            run(&mut sim, &mut squad, 3.0 * TICK, stand, |_, _| {});
            assert_eq!(squad.members[0].look.is_some_and(|l| l.stands), turned, "turned {turned}");
            run(&mut sim, &mut squad, 1.5, stand, |_, _| {});
            if turned {
                let slot = squad.members()[0].slot;
                let to = sub(sim.npcs[0].pos, sim.players[slot].player.pos);
                let off = angle_between(squad.members[0].gunner.facing().0, yaw_of(to)).abs();
                assert!(off < 5.0, "{off}");
            }
        }
    }

    // The look at where he lost his man is this rule's own: it does not hang on the look at a shot heard
    #[test]
    fn a_man_of_the_team_looks_to_where_he_lost_a_man_with_the_heard_look_off() {
        let (mut sim, mut squad) = facing_one(true, 3000.0);
        sim.heard_look = false;
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        sim.sight = 1.0;
        let yaw = squad.members[0].gunner.facing().0;
        squad.members[0].gunner.face_now(yaw + 180.0, 0.0);
        run(&mut sim, &mut squad, 1.5, stand, |_, _| {});
        let slot = squad.members()[0].slot;
        let to = sub(sim.npcs[0].pos, sim.players[slot].player.pos);
        let off = angle_between(squad.members[0].gunner.facing().0, yaw_of(to)).abs();
        assert!(off < 5.0, "{off}");
    }

    // A man who goes down leaves nothing of his fight behind
    #[test]
    fn a_man_who_goes_down_forgets_the_man_he_lost_and_his_run() {
        let (mut sim, mut squad) = facing_one(true, 3000.0);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        let slot = squad.members()[0].slot;
        (squad.members[0].lost_at, squad.members[0].ran) = (Some(([0.0, 0.0, 0.0], sim.time)), true);
        sim.players[slot].respawn_at = Some(sim.time + 100.0);
        run(&mut sim, &mut squad, TICK, stand, |_, _| {});
        let m = &squad.members[0];
        assert!(m.lost_at.is_none() && !m.ran && m.look.is_none(), "{:?} {}", m.lost_at, m.ran);
    }

    // He does not step while he still faces off his man where that way leads off the floor
    #[test]
    fn a_man_of_the_team_looks_at_the_floor_along_the_way_he_faces() {
        let (mut sim, mut squad) = facing_one(true, 3000.0);
        sim.sht = Some(crate::sim::sweep::tests::level(0.0, vec![]));
        let slot = squad.members()[0].slot;
        sim.players[slot].player.pos = [20.0, 0.0, 5.0];
        sim.npcs[0].pos = [420.0, 0.0, 5.0];
        sim.npcs[0].floor = 0.0;
        let to = sub(sim.npcs[0].pos, sim.players[slot].player.pos);
        assert!(sim.way_to_enemy(sim.players[slot].player.pos, sim.npcs[0].pos), "the straight line is good");
        squad.members[0].gunner.face_now(yaw_of(to) + 25.0, 0.0);
        let mut off = squad.members[0].gunner.facing().0;
        if sim.way_to_enemy(sim.players[slot].player.pos, [20.0 - off.to_radians().sin() * 400.0, 0.0, 5.0 + off.to_radians().cos() * 400.0]) {
            off = yaw_of(to) - 25.0;
            squad.members[0].gunner.face_now(off, 0.0);
        }
        squad.members[0].fol.forward = true;
        run(&mut sim, &mut squad, TICK, stand, |_, _| {});
        assert_eq!(squad.members()[0].target(), Some(0), "at {:?} facing {} to {}", sim.players[slot].player.pos, off, yaw_of(to));
        assert!(!squad.members[0].fol.forward, "stepped while facing {}", squad.members[0].gunner.facing().0);
    }

    // Sight is one ray from eye to eye: a third man on it breaks it
    #[test]
    fn a_man_of_the_team_does_not_see_through_another_man() {
        for rule in [true, false] {
            let (mut sim, mut squad) = facing_one(rule, 3000.0);
            let mut between = terrorist_at([0.0, 0.0, 250.0]);
            between.mind = None;
            sim.npcs.push(between);
            run(&mut sim, &mut squad, 2.0 * TICK * SCAN_EVERY as f32, stand, |_, _| {});
            assert_eq!(squad.members()[0].target().is_none(), rule, "{rule}");
        }
    }

    /// How far each living member is from the one it follows, the player first in the file
    fn gaps(sim: &Sim, squad: &Squad) -> Vec<f32> {
        let mut ahead = sim.players[HUMAN].player.pos;
        let mut out = Vec::new();
        for m in squad.members().iter().filter(|m| alive(sim, m.slot)) {
            let at = sim.players[m.slot].player.pos;
            out.push(flat(at, ahead));
            ahead = at;
        }
        out
    }

    pub(crate) fn terrorist_at(at: V3) -> Npc {
        Npc { pos: at, floor: at[1], yaw: 0.0, stance: Some(Stance::Stand), mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)), ..Npc::default() }
    }

    const LAP: [V3; 5] = [[-300.0, 0.0, -300.0], [300.0, 0.0, -300.0], [300.0, 0.0, 300.0], [-300.0, 0.0, 300.0], [-300.0, 0.0, -300.0]];

    /// A script for the player that runs the waypoints in turn, then stands
    fn lap(route: &[V3]) -> impl FnMut(&Sim) -> Input + '_ {
        let mut leg = 0;
        move |sim| {
            while leg < route.len() && flat(sim.players[HUMAN].player.pos, route[leg]) < 60.0 {
                leg += 1;
            }
            if leg < route.len() { walk_to(sim, route[leg]) } else { stand(sim) }
        }
    }

    #[test]
    fn a_team_enlisted_at_spots_stands_on_them_in_order_and_skips_the_players() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let spawns = crate::demo::player_spawns(3);
        let [a, b, c] = [spawns[0], spawns[1], spawns[2]];
        assert_eq!(sim.add_player(b), Some(HUMAN));
        let mut squad = Squad::new(None);
        // Spots a little above the floor, as a plan's are, and one on the player
        let slots = squad.enlist_at(&mut sim, HUMAN, &[[c[0], 5.0, c[2]], b, [a[0], 5.0, a[2]]], 2);
        assert_eq!(slots.len(), 2);
        for (slot, spot) in slots.iter().zip([c, a]) {
            let at = sim.players[*slot].player.pos;
            assert!(flat(at, spot) < 1.0 && (at[1] - spot[1]).abs() < 1.0, "{at:?} is not on {spot:?}");
        }
    }

    // On rm08 a team stood for good at a spot the walking grid has no place at: its followers walk by the level file's way there
    #[test]
    fn a_member_where_the_grid_has_no_place_walks_by_the_level_files_way() {
        let Some((mut sim, _)) = level("rm08") else { return };
        let map = map_file("rm08");
        let read = crate::map::read(Path::new(&map)).unwrap();
        sim.sht = Some(crate::sht::read_with_planes(Path::new(&map), &read).unwrap());
        sim.npcs.clear();
        sim.players[HUMAN].player.pos = [34595.637, 31982.0, 32996.918];
        let mut nav = Navigation::for_map(&sim, &map, None);
        nav.grid = crate::sim::nav::Grid::new(&sim.world, &sim.level, &sim.visibility, &[]);
        let mut squad = Squad::new(Some(nav));
        let slot = squad.enlist_at(&mut sim, HUMAN, &[[34448.0, 31992.0, 32364.0]], 1)[0];
        sim.players[slot].player.pos = [34448.0, 31982.0, 32364.0];
        let from = flat(sim.players[slot].player.pos, sim.players[HUMAN].player.pos);
        run(&mut sim, &mut squad, 8.0, stand, |_, _| {});
        let off = flat(sim.players[slot].player.pos, sim.players[HUMAN].player.pos);
        assert!(off < 250.0, "he is {off} off, from {from}: {:?}", sim.players[slot].player.pos);
    }

    // Beside a wall's end no way starts, straight or by the nodes: he steps on as he faces, and takes the next point, until one does
    #[test]
    fn a_follower_beside_a_walls_end_steps_out_and_follows_on() {
        let Some((mut sim, _)) = level("rm08") else { return };
        let map = map_file("rm08");
        let read = crate::map::read(Path::new(&map)).unwrap();
        sim.sht = Some(crate::sht::read_with_planes(Path::new(&map), &read).unwrap());
        sim.npcs.clear();
        sim.original_brain = true;
        sim.players[HUMAN].player.pos = [35302.938, 32142.0, 34996.785];
        let mut nav = Navigation::for_map(&sim, &map, None);
        nav.grid = crate::sim::nav::Grid::new(&sim.world, &sim.level, &sim.visibility, &[]);
        let mut squad = Squad::new(Some(nav));
        let slot = squad.enlist_at(&mut sim, HUMAN, &[[34978.0, 31992.0, 35044.0]], 1)[0];
        sim.players[slot].player.pos = [34978.0, 31982.0, 35044.0];
        run(&mut sim, &mut squad, 12.0, stand, |_, _| {});
        let off = flat(sim.players[slot].player.pos, sim.players[HUMAN].player.pos);
        assert!(off < 250.0, "he is {off} off: {:?}", sim.players[slot].player.pos);
    }

    // A leader sent to the point where his own man stands, on a door's sill: the man steps aside and the leader gets there
    #[test]
    fn on_bt08_a_man_on_his_leaders_point_in_a_doorway_steps_aside() {
        let Some((mut sim, _)) = level("bt08") else { return };
        let map = map_file("bt08");
        let read = crate::map::read(Path::new(&map)).unwrap();
        sim.sht = Some(crate::sht::read_with_planes(Path::new(&map), &read).unwrap());
        sim.npcs.clear();
        sim.original_brain = true;
        sim.human_collision = true;
        sim.player_bodies = true;
        sim.wall_strips = true;
        sim.area_floors = true;
        sim.plan_execution = true;
        let nav = Navigation::for_map(&sim, &map, None);
        let mut squad = Squad::new(Some(nav));
        squad.set_plan(0, &[], true);
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &[[37842.89, 33287.0, 30755.57], [37890.0, 33287.0, 30699.81]], 0.0).len(), 2);
        t.set_plan(1, &[crate::plan::Step::MoveTo { at: [37892.0, 33357.0, 30707.0], flag: 0 }], false);
        squad.add_team(t);
        let (l, f) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
        run(&mut sim, &mut squad, 0.1, stand, |_, _| {});
        sim.players[l].player.pos = [37842.89, 33277.0, 30755.57];
        sim.players[f].player.pos = [37890.0, 33277.0, 30699.81];
        let mut aside = 0.0f32;
        run(&mut sim, &mut squad, 3.0, stand, |sim, _| aside = aside.max(flat(sim.players[f].player.pos, [37890.0, 0.0, 30699.81])));
        assert!(aside > crate::sim::sweep::RADIUS, "he moved {aside} out of the way");
        let off = flat(sim.players[l].player.pos, [37892.0, 0.0, 30707.0]);
        assert!(off <= 42.0, "he is {off} off");
    }

    // A leg over a window's sill with the glass whole: the leader's body meets the pane, he shoots it out and goes on
    #[test]
    fn on_m02_a_leader_shoots_out_the_window_in_his_way() {
        shoots_out_the_window(RainbowAi::Original);
    }

    #[test]
    fn on_m02_an_elite_leader_shoots_out_the_window_in_his_way() {
        shoots_out_the_window(RainbowAi::Elite);
    }

    /// With a friend behind the glass he holds his fire, and goes on with his way
    #[test]
    fn on_m02_an_elite_leader_walks_on_at_a_window_he_may_not_shoot_out() {
        let Some((mut sim, mut squad, l, pane)) = at_the_window(RainbowAi::Elite) else { return };
        let mut met = 0;
        for _ in 0..(2.0 / TICK) as usize {
            sim.players[HUMAN].player.pos = [34880.0, 32287.0, 35540.0];
            run(&mut sim, &mut squad, TICK, stand, |_, _| {});
            if sim.players[l].pane_met.is_some() {
                met += 1;
                let input = squad.others[0].think_elite(&sim, usize::MAX).inputs[l];
                assert!(!input.fire && input.forward, "{input:?}");
            }
        }
        assert!(met > 0 && sim.broken_at[pane].is_none(), "met {met} times");
    }

    fn shoots_out_the_window(ai: RainbowAi) {
        let Some((mut sim, mut squad, l, pane)) = at_the_window(ai) else { return };
        run(&mut sim, &mut squad, 12.0, stand, |_, _| {});
        assert!(sim.broken_at[pane].is_some(), "the glass is whole, and he stands at {:?}", sim.players[l].player.pos);
        assert!(sim.players[l].player.pos[2] > 35530.0, "he is through: {:?}", sim.players[l].player.pos);
    }

    /// A lone leader on the sill of a window of m02 whose way leads through it: his slot, and the window's pane
    fn at_the_window(ai: RainbowAi) -> Option<(Sim, Squad, usize, usize)> {
        let Some(mut sim) = bare_level("m02", [34900.0, 32167.0, 35380.0]) else { return None };
        let map = map_file("m02");
        sim.original_brain = true;
        sim.wall_strips = true;
        sim.area_floors = true;
        sim.plan_execution = true;
        let nav = Navigation::for_map(&sim, &map, None);
        let mut squad = Squad::new(Some(nav));
        squad.set_plan(0, &[], true);
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &[[34885.477, 32287.0, 35467.0]], 0.0).len(), 1);
        t.set_plan(1, &[crate::plan::Step::MoveTo { at: [34867.0, 32227.6, 35608.6], flag: 0 }], false);
        squad.add_team(t);
        let l = squad.others[0].members[0].slot;
        squad.set_ai(ai, 3);
        squad.others[0].set_ai(ai, 3);
        run(&mut sim, &mut squad, 0.1, stand, |_, _| {});
        sim.players[l].player.pos = [34885.477, 32277.0, 35467.0];
        let pane = sim.panes.iter().position(|p| p.name == "104_glassa06").expect("the window's pane");
        assert!(sim.broken_at[pane].is_none());
        Some((sim, squad, l, pane))
    }

    /// Where a lone leader who starts at `from` on the level `name` with the plan points `to` stands after `seconds`
    fn walks_the_plan(name: &str, from: V3, to: &[V3], seconds: f32) -> Option<V3> {
        crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
        let mut sim = bare_level(name, from)?;
        (sim.original_brain, sim.wall_strips, sim.area_floors, sim.plan_execution) = (true, true, true, true);
        (sim.ledge_climb, sim.ledge_measure, sim.climb_first) = (true, true, true);
        let nav = Navigation::for_map(&sim, &map_file(name), None);
        let mut squad = Squad::new(Some(nav));
        squad.set_plan(0, &[], true);
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &[from], 0.0).len(), 1);
        t.set_plan(1, &to.iter().map(|&at| crate::plan::Step::MoveTo { at, flag: 0 }).collect::<Vec<_>>(), false);
        squad.add_team(t);
        let l = squad.others[0].members[0].slot;
        // (the player stands out of the way)
        sim.players[HUMAN].player.pos[1] += 3000.0;
        run(&mut sim, &mut squad, seconds, stand, |_, _| {});
        crate::ledge::TEST_TRAVEL.with(|t| t.set(None));
        Some(sim.players[l].player.pos)
    }

    // The open side of the castle tower's stair: two hidden walls stand on one line there, the stair's outer face and
    // above it a guard that keeps men on the stair from falling off. The plan's leg goes over the side. The man climbs it
    // once and stands on the stair
    const CASTLE: &str = "mods/Ghost Recon Demo Map/map/gr_castle/gr_castle_dawn.map";
    const STAIR_FOOT: V3 = [28511.9, 32592.9, 29023.9];
    const STAIR_SIDE: V3 = [28471.2, 32747.5, 28600.5];
    const STAIR_ON: V3 = [28600.9, 32816.2, 28673.2];

    /// The castle with the player at `at`, the original's walls and climb, if the level is here. The climb's travel is
    /// the real motion's
    fn castle(at: V3) -> Option<Sim> {
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if !Path::new(CASTLE).exists() || !Path::new(model).exists() {
            return None;
        }
        let setup = crate::net::proto::Setup { map: CASTLE.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).expect("the level loads");
        sim.god = true;
        let read = crate::map::read(Path::new(CASTLE)).unwrap();
        sim.sht = Some(crate::sht::read_with_planes(Path::new(CASTLE), &read).unwrap());
        assert_eq!(sim.add_player(at), Some(HUMAN));
        (sim.original_brain, sim.wall_strips, sim.area_floors, sim.plan_execution) = (true, true, true, true);
        (sim.ledge_climb, sim.ledge_measure, sim.climb_first, sim.climb_front) = (true, true, true, true);
        Some(sim)
    }

    /// Counts the climbs of `slot` and notes the lowest its feet come once the first is over
    #[derive(Default)]
    struct Climbs {
        count: usize,
        climbing: bool,
        lowest_after: Option<f32>,
    }

    impl Climbs {
        fn see(&mut self, sim: &Sim, slot: usize) {
            let p = &sim.players[slot];
            let climbing = p.climbing.is_some();
            if climbing && !self.climbing {
                self.count += 1;
            }
            self.climbing = climbing;
            if !climbing && self.count > 0 {
                let y = p.player.pos[1];
                self.lowest_after = Some(self.lowest_after.map_or(y, |l| l.min(y)));
            }
        }
    }

    #[test]
    fn on_the_castle_a_leader_climbs_the_side_of_the_tower_stair_once() {
        let Some(mut sim) = castle(STAIR_FOOT) else { return };
        let nav = Navigation::for_map(&sim, CASTLE, None);
        let mut squad = Squad::new(Some(nav));
        squad.set_plan(0, &[], true);
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &[STAIR_FOOT], 0.0).len(), 1);
        t.set_plan(1, &[STAIR_SIDE, STAIR_ON].map(|at| crate::plan::Step::MoveTo { at, flag: 0 }), false);
        squad.add_team(t);
        let l = squad.others[0].members[0].slot;
        sim.players[HUMAN].player.pos[1] += 3000.0;
        let mut climbs = Climbs::default();
        let mut gave_up = false;
        run(&mut sim, &mut squad, 12.0, stand, |sim, squad| {
            climbs.see(sim, l);
            gave_up |= squad.others[0].members[0].no_direct_until > 0.0;
        });
        let at = sim.players[l].player.pos;
        assert_eq!(climbs.count, 1, "climbs; he ends at {at:?}");
        assert!(climbs.lowest_after.is_some_and(|y| y > 32650.0), "he fell back to {:?}", climbs.lowest_after);
        assert!(!gave_up, "the straight walk was turned off");
        assert!(squad.others[0].team.current().is_none(), "the leg is not done: {at:?}");
    }

    // The player's man climbs the same side by the same move
    #[test]
    fn on_the_castle_the_players_man_climbs_the_side_of_the_tower_stair_onto_it() {
        let from = [28485.0, 32591.5, 28731.0];
        let Some(mut sim) = castle(from) else { return };
        let yaw = (-(STAIR_SIDE[0] - STAIR_FOOT[0])).atan2(STAIR_SIDE[2] - STAIR_FOOT[2]).to_degrees();
        sim.players[HUMAN].look.0 = crate::sim::quantize(yaw);
        let look = sim.players[HUMAN].look;
        let idle = Input { yaw: look.0, pitch: look.1, ..Input::default() };
        sim.tick(&[idle], TICK);
        sim.tick(&[Input { use_key: true, ..idle }], TICK);
        assert!(sim.players[HUMAN].climbing.is_some(), "no climb from {:?}", sim.players[HUMAN].player.pos);
        for _ in 0..(5.0 / TICK) as usize {
            sim.tick(&[idle], TICK);
        }
        let at = sim.players[HUMAN].player.pos;
        assert!(sim.players[HUMAN].climbing.is_none() && at[1] > 32700.0, "he is at {at:?}");
    }

    // The next point of the plan is up over the ship's side, a wall a man climbs: the corner point he steers at lies up there too, and he
    // climbs the wall to it. With the point's floor looked for near its own height alone he stopped at the wall for good
    #[test]
    fn on_rm02_a_leader_climbs_the_side_his_corner_goes_over() {
        let Some(at) = walks_the_plan("rm02", [33033.0, 32834.0, 32911.0], &[[32927.0, 32841.0, 32997.0], [35477.0, 33027.0, 30927.0]], 14.0) else { return };
        assert!(at[2] < 32700.0, "he stands at {at:?}");
    }

    // The dock's edge is in reach before him and a door stands 185 off at his side, farther than the original's use key
    // reaches: he climbs. His press worked the door, was held after that, and he stood at the edge for good
    #[test]
    fn on_cl14_a_leader_climbs_onto_the_dock_and_leaves_the_door_beside_it() {
        let to = [[30617.0, 32857.0, 29287.0], [30737.0, 32857.0, 29287.0], [31087.0, 32857.0, 29337.0]];
        let Some(at) = walks_the_plan("cl14", [30598.0, 32737.0, 29000.0], &to, 3.0) else { return };
        assert!(at[1] > 32780.0, "he stands at {at:?}");
    }

    /// As `walks_the_plan`, the team's man played by `ai`: where he stands after `seconds`, and how often he climbed
    fn walks_the_plan_as(ai: RainbowAi, name: &str, from: V3, to: &[V3], seconds: f32) -> Option<(V3, usize)> {
        crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
        let mut sim = bare_level(name, from)?;
        (sim.original_brain, sim.wall_strips, sim.area_floors, sim.plan_execution) = (true, true, true, true);
        (sim.ledge_climb, sim.ledge_measure, sim.climb_first) = (true, true, true);
        sim.use_live_ladders(&[]);
        sim.set_original_slopes(crate::recording::live_original_slopes());
        sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
        let nav = Navigation::for_map(&sim, &map_file(name), None);
        let mut squad = Squad::new(Some(nav));
        squad.set_plan(0, &[], true);
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &[from], 0.0).len(), 1);
        t.set_plan(1, &to.iter().map(|&at| crate::plan::Step::MoveTo { at, flag: 0 }).collect::<Vec<_>>(), false);
        squad.add_team(t);
        let l = squad.others[0].members[0].slot;
        squad.set_ai(ai, 3);
        squad.others[0].set_ai(ai, 3);
        sim.players[HUMAN].player.pos[1] += 3000.0;
        let mut climbs = Climbs::default();
        run(&mut sim, &mut squad, seconds, stand, |sim, _| climbs.see(sim, l));
        crate::ledge::TEST_TRAVEL.with(|t| t.set(None));
        Some((sim.players[l].player.pos, climbs.count))
    }

    // Off to the side of a way up, by the strip's end, his look for the strip along the way's own line meets the end and
    // is blocked: walking at the top from there he turns in and gets up, by either AI
    #[test]
    fn a_man_beside_a_way_up_by_the_strips_end_gets_up_all_the_same() {
        for (name, from, to, way) in [
            ("rm01", [33558.785, 32727.0, 30918.787], [33540.0, 32837.0, 30980.0], [-1.0f32, 1.0]),
            ("td03", [32728.285, 32847.0, 31231.715], [32740.0, 32987.0, 31300.0], [1.0, 1.0]),
            ("rm15", [26038.787, 28447.0, 33678.785], [26100.0, 28567.0, 33660.0], [1.0, -1.0]),
        ] {
            let Some(mut sim) = bare_level(name, from) else {
                eprintln!("SKIPPED: no {name}");
                continue;
            };
            (sim.ledge_climb, sim.ledge_measure) = (true, true);
            let facing = way.map(|a| a * std::f32::consts::FRAC_1_SQRT_2);
            assert!(!sim.ledge_strip_ahead(None, from, facing, from[1], 0.9 * crate::sim::sweep::RADIUS), "{name}: his look is not blocked");
            for ai in [RainbowAi::Original, RainbowAi::Elite] {
                let (at, climbs) = walks_the_plan_as(ai, name, from, &[to], 15.0).unwrap();
                assert!(at[1] > to[1] - 20.0 && climbs > 0, "{name} {ai:?}: he stands at {at:?} after {climbs} climbs");
            }
        }
    }

    // The snow bank by the chalet of M31 has no strip across it: a man the game plays walks up it
    #[test]
    fn on_rm10_a_teammate_walks_up_the_snow_bank_and_never_climbs() {
        for ai in [RainbowAi::Original, RainbowAi::Elite] {
            let Some((at, climbs)) = walks_the_plan_as(ai, "rm10", [34860.0, 31871.0, 27570.0], &[[34860.0, 32181.0, 28000.0]], 12.0) else { return };
            assert!(at[2] > 27920.0 && at[1] > 32140.0, "{ai:?}: he stands at {at:?}");
            assert_eq!(climbs, 0, "{ai:?}: climbs");
        }
        // Going up it, the player's own press finds a ledge ahead and climbs; a man the game plays does not press
        let Some(mut sim) = bare_level("rm10", [34860.0, 31871.0, 27570.0]) else { return };
        (sim.ledge_climb, sim.ledge_measure) = (true, true);
        sim.use_live_ladders(&[]);
        sim.set_original_slopes(crate::recording::live_original_slopes());
        sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
        sim.players[HUMAN].look.0 = crate::sim::quantize(0.0);
        let mut ahead = 0;
        for z in (27600..27880).step_by(10).map(|z| z as f32) {
            let Some(y) = sim.world.ground_at(34860.0, z, 32400.0) else { continue };
            (sim.players[HUMAN].player.pos, sim.players[HUMAN].player.on_ground) = ([34860.0, y, z], true);
            ahead += usize::from(sim.ledge_in_front(HUMAN));
            assert!(!sim.ai_presses_climb(HUMAN), "a press at {z}");
        }
        assert!(ahead > 0, "the player's press finds nothing on the bank");
    }

    // The dock of CL14 is a ledge with its strip: climbed, by either AI
    #[test]
    fn on_cl14_a_teammate_of_either_ai_still_climbs_the_dock() {
        let to = [[30617.0, 32857.0, 29287.0], [30737.0, 32857.0, 29287.0], [31087.0, 32857.0, 29337.0]];
        for ai in [RainbowAi::Original, RainbowAi::Elite] {
            let Some((at, climbs)) = walks_the_plan_as(ai, "cl14", [30598.0, 32737.0, 29000.0], &to, 6.0) else { return };
            assert!(at[1] > 32780.0 && climbs > 0, "{ai:?}: he stands at {at:?}, {climbs} climbs");
        }
    }

    // Jumps of more than a step with no strip, on four levels: a man sent from the foot to the top gets there by some
    // way, or stands; he never walks on against the jump
    #[test]
    fn a_man_sent_up_a_jump_nobody_presses_at_arrives_or_stands() {
        const JUMPS: [(&str, V3, f32); 4] = [("sp02", [29500.0, 35022.0, 28900.0], 86.0), ("td07", [28660.0, 32049.0, 33260.0], 143.0),
            ("mint", [30820.0, 32787.0, 31540.0], 70.0), ("cl13", [42140.0, 33487.0, 37980.0], 150.0)];
        for (name, foot, rise) in JUMPS {
            let Some(sim) = bare_level(name, foot) else { continue };
            let rooms: Vec<u32> = sim.level.portals().iter().flat_map(|p| [p.room, p.opposite_room]).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
            let top = [-1.0f32, 0.0, 1.0].into_iter().flat_map(|dx| [-1.0f32, 0.0, 1.0].into_iter().map(move |dz| [foot[0] + 40.0 * dx, foot[2] + 40.0 * dz]))
                .flat_map(|[x, z]| rooms.iter().flat_map(|&r| sim.world.floors_in(r, x, z)).map(move |y| [x, y, z]).collect::<Vec<_>>())
                .filter(|at| (at[1] - foot[1] - rise).abs() < 8.0).min_by(|a, b| flat(*a, foot).total_cmp(&flat(*b, foot)))
                .unwrap_or_else(|| panic!("{name}: no floor {rise} over the foot"));
            for ai in [RainbowAi::Original, RainbowAi::Elite] {
                let Some((late, _)) = walks_the_plan_as(ai, name, foot, &[top], 25.0) else { continue };
                let Some((later, _)) = walks_the_plan_as(ai, name, foot, &[top], 28.0) else { continue };
                let there = flat(late, top) < 100.0 && (late[1] - top[1]).abs() < 40.0;
                println!("JUMP {name} {ai:?}: top {top:?}, at {late:?} then {later:?}, arrived {there}");
                assert!(there || flat(late, later) < 40.0 && (late[1] - later[1]).abs() < 10.0, "{name} {ai:?}: neither at {top:?} nor standing: {late:?} then {later:?}");
            }
        }
    }

    #[test]
    fn enlisting_at_spots_says_which_spot_each_took_and_none_for_one_put_beside_the_player() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let spawns = crate::demo::player_spawns(3);
        let [a, b, c] = [spawns[0], spawns[1], spawns[2]];
        assert_eq!(sim.add_player(b), Some(HUMAN));
        let mut squad = Squad::new(None);
        // The second spot is off the level (no floor), the fourth on the player: both are left
        // out, and the third member stands beside the player
        let off = [90000.0, 5.0, 90000.0];
        let took = squad.enlist_at_spots(&mut sim, HUMAN, &[[c[0], 5.0, c[2]], off, [a[0], 5.0, a[2]], b], 3);
        assert_eq!(took.len(), 3);
        assert_eq!(took.iter().map(|t| t.1).collect::<Vec<_>>(), [Some(0), Some(2), None]);
        for (slot, spot) in took.iter().take(2).map(|t| t.0).zip([c, a]) {
            let at = sim.players[slot].player.pos;
            assert!(flat(at, spot) < 1.0, "{at:?} is not on {spot:?}");
        }
        assert_eq!(squad.members().iter().map(|m| m.slot).collect::<Vec<_>>(), took.iter().map(|t| t.0).collect::<Vec<_>>());
    }

    // With the original's team rules a follower takes the posture of the man in front and no other: one who stands
    // still upright long keeps his follower standing
    #[test]
    fn with_the_original_ai_a_follower_stands_while_the_man_in_front_stands() {
        let (mut sim, mut squad) = room(1);
        sim.original_brain = true;
        let one = squad.members()[0].slot;
        run(&mut sim, &mut squad, 10.0, stand, |_, _| {});
        assert!(!sim.players[HUMAN].player.crouched);
        assert!(!sim.players[one].player.crouched, "he crouched though the player stands");
    }

    /// The room with the player standing at (0, 0) looking +z and `count` members, the first `behind` units behind him, by the
    /// original's team rules
    fn follow_room(count: usize, behind: f32) -> (Sim, Squad, usize) {
        let (mut sim, squad) = room(count);
        sim.original_brain = true;
        let y = sim.players[HUMAN].player.pos[1];
        sim.players[HUMAN].player.pos = [0.0, y, 0.0];
        sim.players[HUMAN].look.0 = crate::sim::quantize(0.0);
        let one = squad.members()[0].slot;
        sim.players[one].player.pos = [0.0, y, -behind];
        (sim, squad, one)
    }

    // A hostage behind a man of a team on Escort whose walk is scripted goes the same places, tick for tick, with that team
    // stock and Elite
    #[test]
    fn a_hostage_behind_a_scripted_man_walks_the_same_with_an_elite_team_as_with_a_stock_one() {
        use crate::sim::rules::{MissionRules, Role};
        let walked = |ai: RainbowAi| {
            let (mut sim, mut squad) = room(2);
            squad.set_ai(ai, 11);
            (sim.original_brain, sim.escort_sight, sim.escort_follow, sim.hostages_hold_back) = (true, true, true, true);
            let y = sim.players[HUMAN].player.pos[1];
            sim.world = crate::collision::CollisionWorld::flat_floor(y, 20000.0);
            sim.players[HUMAN].player.pos = [0.0, y, 0.0];
            squad.team.mode = crate::plan::RoeMode::Escort;
            // The men behind are far off, out of the hostage's way
            for m in 0..squad.members().len() {
                let slot = squad.members()[m].slot;
                sim.players[slot].player.pos = [3000.0 + 200.0 * m as f32, y, -3000.0];
            }
            sim.npcs = vec![Npc { pos: [300.0, y, 0.0], floor: y, yaw: 270.0, stance: Some(Stance::Stand), name: "Hostage".into(), ..Npc::default() }];
            sim.start_rules(MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::default(), vec![Role::Hostage], None));
            let from = sim.players[HUMAN].player.pos;
            let mut out = Vec::new();
            let who = |sim: &Sim| Input { forward: flat(sim.players[HUMAN].player.pos, from) < 1500.0, ..stand(sim) };
            run(&mut sim, &mut squad, 10.0, who, |sim, _| {
                out.extend([sim.npcs[0].pos[0].to_bits(), sim.npcs[0].pos[2].to_bits(), sim.npcs[0].walking as u32, sim.npcs[0].gait as u32]);
            });
            assert!(flat(sim.npcs[0].pos, from) > 1000.0, "the hostage did not follow: {:?}", sim.npcs[0].pos);
            out
        };
        assert_eq!(walked(RainbowAi::Original), walked(RainbowAi::Elite));
    }

    // With no hostage and no terrorist on the map an Elite team's men do the same, input for input, with the rule on and off
    #[test]
    fn an_elite_teams_men_move_the_same_with_the_hostages_follow_rule_on_and_off() {
        let trace = |rule: bool| {
            let (mut sim, mut squad) = room(2);
            squad.set_ai(RainbowAi::Elite, 11);
            sim.original_brain = true;
            (sim.escort_follow, sim.hostages_hold_back) = (rule, rule);
            sim.npcs.clear();
            let y = sim.players[HUMAN].player.pos[1];
            sim.world = crate::collision::CollisionWorld::flat_floor(y, 20000.0);
            let from = sim.players[HUMAN].player.pos;
            let mut out = Vec::new();
            let who = |sim: &Sim| Input { forward: flat(sim.players[HUMAN].player.pos, from) < 3000.0, ..stand(sim) };
            run(&mut sim, &mut squad, 20.0, who, |sim, _| {
                out.extend(sim.players.iter().flat_map(|p| [p.player.pos[0].to_bits(), p.player.pos[1].to_bits(), p.player.pos[2].to_bits(), u32::from(p.look.0), u32::from(p.look.1 as u16), u32::from(p.player.crouched)]));
            });
            out
        };
        assert_eq!(trace(true), trace(false));
    }

    // The original's follower walks to the spot beside the man in front (his view side, 120 for the first behind the
    // leader), not up the line behind him
    #[test]
    fn with_the_original_ai_member_1_walks_toward_a_spot_120_aside_of_the_player() {
        let (mut sim, mut squad, one) = follow_room(1, 280.0);
        run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
        let at = sim.players[one].player.pos;
        assert!(at[0] < -40.0, "he walked up the line behind the player: {at:?}");
    }

    // With smooth turns he walks while he still turns: along his way all the time, not the way his step's keys take him once he
    // has turned
    #[test]
    fn a_follower_still_turning_walks_along_his_way() {
        for (off, mode) in [(80.0f32, 0u8), (-80.0, 0), (80.0, 3), (-80.0, 5)] {
            let (mut sim, mut squad, one) = follow_room(1, 380.0);
            sim.smooth_turns = true;
            let feet = sim.players[one].player.pos;
            let m = &mut squad.members[0];
            (m.fol.following, m.fol.mode) = (Some(HUMAN), mode);
            let follow::Step::Walk { target, keys, .. } = follow::step(&mut m.fol.clone(), &fctx(&sim, feet)) else { panic!("he does not walk") };
            m.gunner.face_now(yaw_of([keys.face[0], 0.0, keys.face[1]]) + off, 0.0);
            run(&mut sim, &mut squad, 0.25, stand, |_, _| {});
            let gone = sub(sim.players[one].player.pos, feet);
            let wide = angle_between(yaw_of([gone[0], 0.0, gone[2]]), yaw_of(sub(target, feet))).abs();
            assert!(length(gone) > 5.0 && wide < 30.0, "{off} mode {mode}: he went {gone:?}, {wide} degrees off his way");
        }
    }

    // He stops where he first comes within 120 across of the man in front, not on his spot
    #[test]
    fn a_follower_stops_where_he_first_comes_within_120_of_the_man_in_front() {
        // He comes from the far side of the man, where the circle round the man is reached before the one round his spot
        let (mut sim, mut squad, one) = follow_room(1, 0.0);
        let y = sim.players[HUMAN].player.pos[1];
        sim.players[one].player.pos = [300.0, y, 0.0];
        run(&mut sim, &mut squad, 8.0, stand, |_, _| {});
        let at = sim.players[one].player.pos;
        let d = flat(at, sim.players[HUMAN].player.pos);
        assert!(d < 120.0 && d > 100.0, "he stands {d} from the player at {at:?}");
        assert!(at[0] > -110.0, "he went on to the spot: {at:?}");
    }

    // A follower beyond 400 from the man in front runs, nearer he walks
    #[test]
    fn a_follower_far_behind_runs_and_near_walks() {
        let fastest = |behind: f32| {
            let (mut sim, mut squad, one) = follow_room(1, behind);
            let y = sim.players[HUMAN].player.pos[1];
            sim.players[HUMAN].player.pos = [0.0, y, 300.0];
            sim.players[one].player.pos = [0.0, y, 300.0 - behind];
            let mut best = 0.0f32;
            run(&mut sim, &mut squad, 0.6, stand, |sim, _| if sim.time > 0.05 { best = best.max(sim.players[one].moved_speed) });
            best
        };
        let (far, near) = (fastest(490.0), fastest(300.0));
        assert!(far > near * 1.2, "far {far}, near {near}");
        assert!(near > 20.0, "near {near}");
    }

    fn fctx(sim: &Sim, feet: V3) -> follow::Ctx<'_> {
        follow::Ctx { sim, feet, front: HUMAN, man: follow::Man::player(sim, HUMAN, None), front_side: 0, front_way: None, level: 2, speed: crate::plan::RoeSpeed::Normal, place: 1, count: 2, no_straight: false, followed_hostage: false, followers_run: sim.followers_run, me_hostage: false, hold: false }
    }

    // Stuck on the straight way a while ago, he keeps to the route there: with the straight way asked again each tick he turned
    // back and forth between the two, and got nowhere
    #[test]
    fn a_follower_stuck_on_the_straight_way_keeps_to_the_route() {
        let (sim, _squad, one) = follow_room(1, 300.0);
        let feet = sim.players[one].player.pos;
        let step = |no_straight: bool| {
            let mut st = follow::State { following: Some(HUMAN), ..Default::default() };
            follow::step(&mut st, &follow::Ctx { no_straight, ..fctx(&sim, feet) })
        };
        assert!(matches!(step(false), follow::Step::Walk { .. }));
        assert_eq!(step(true), follow::Step::Path { goal: sim.players[HUMAN].player.pos });
    }

    // A follower whose man in front is not the one he followed follows him from now on, and does no more that tick
    #[test]
    fn a_follower_given_a_new_man_in_front_stands_that_tick() {
        let (sim, _squad, one) = follow_room(1, 300.0);
        let feet = sim.players[one].player.pos;
        let mut st = follow::State::default();
        st.following = Some(one);
        assert_eq!(follow::step(&mut st, &fctx(&sim, feet)), follow::Step::Stand);
        assert_eq!(st.following, Some(HUMAN));
        assert!(matches!(follow::step(&mut st, &fctx(&sim, feet)), follow::Step::Walk { .. }));
    }

    // With the way open the list holds the man's own position, so that when he turns a corner next tick the follower goes to
    // where he was
    #[test]
    fn an_open_tick_leaves_the_list_holding_the_mans_position() {
        let (sim, _squad, one) = follow_room(1, 300.0);
        let feet = sim.players[one].player.pos;
        let mut st = follow::State::default();
        follow::step(&mut st, &fctx(&sim, feet));
        follow::step(&mut st, &fctx(&sim, feet));
        assert_eq!(st.trail.points.iter().copied().collect::<Vec<_>>(), vec![sim.players[HUMAN].player.pos]);
    }

    // Which way he goes is decided by the traced tests alone: with the man far off and the way clear and level he walks to the
    // spot beside him, running
    #[test]
    fn a_follower_far_off_in_the_open_still_walks_to_the_spot_beside_the_man() {
        for behind in [450.0f32, 490.0] {
            let (sim, _squad, one) = follow_room(1, behind);
            let feet = sim.players[one].player.pos;
            let mut st = follow::State::default();
            st.following = Some(HUMAN);
            let step = follow::step(&mut st, &fctx(&sim, feet));
            let follow::Step::Walk { target, run, .. } = step else { panic!("{behind}: {step:?}") };
            assert!(target[0].abs() > 100.0 && target[2].abs() < 1.0, "{behind}: {target:?}");
            assert!(run, "{behind}");
        }
    }

    // The formation mode is picked again every 2 s of the follower's own clock, not every second or every 3
    #[test]
    fn the_formation_mode_is_picked_every_2_s_by_the_follow_step() {
        let (sim, _squad, one) = follow_room(1, 300.0);
        let feet = sim.players[one].player.pos;
        let mut st = follow::State::default();
        st.following = Some(HUMAN);
        let mut picks = Vec::new();
        let mut mode = st.mode;
        for _ in 0..(5.0 / TICK) as usize {
            follow::step(&mut st, &fctx(&sim, feet));
            if st.mode != mode {
                picks.push(st.clock);
                mode = st.mode;
            }
        }
        assert!(picks.len() >= 2, "{picks:?}");
        assert!(picks[0] >= 2.0 - 1e-3 && picks[0] <= 2.0 + 1.5 * TICK, "{picks:?}");
        assert!((picks[1] - picks[0] - 2.0).abs() <= 1.5 * TICK, "{picks:?}");
    }

    // Through the step itself: with a height between them the follower goes to the first point the man left, not to the man
    #[test]
    fn through_the_follow_step_a_follower_goes_for_the_breadcrumb_not_the_man() {
        let (mut sim, _squad, one) = follow_room(1, 100.0);
        let feet = sim.players[one].player.pos;
        let mut st = follow::State::default();
        st.following = Some(HUMAN);
        let y = feet[1] + 200.0;
        let mut last = follow::Step::Stand;
        sim.players[HUMAN].player.on_ground = true;
        for k in 0..100 {
            sim.players[HUMAN].player.pos = [0.0, y, 5.0 * k as f32];
            last = follow::step(&mut st, &fctx(&sim, feet));
        }
        // (the way is summed before each tick's walk is added: the point is a tick's walk past the spacing)
        assert_eq!(last, follow::Step::Path { goal: [0.0, y, 65.0] });
    }

    // A follower whose straight way to the man's trail is blocked takes the route, and keeps to it until he is at the point: a
    // few steps along it the straight way may look open again, over a stair's rail that no body gets over, and he went back for it
    #[test]
    fn a_follower_on_the_route_to_a_point_keeps_to_it_when_the_straight_way_opens() {
        let Some(mut sim) = bare_level("m03", [33680.297, 32867.0, 33477.0]) else { return };
        let point = [32063.17, 32815.723, 32620.486];
        let (blocked, open) = ([32344.246, 32943.965, 35558.92], [32382.088, 32949.01, 35553.75]);
        assert!(team::leg_way(&sim, blocked, point).is_none() && team::leg_way(&sim, open, point).is_some(), "the place this was seen at");
        sim.players[HUMAN].player.pos = [33680.297, 32867.0, 33477.0];
        sim.players[HUMAN].player.on_ground = true;
        let mut st = follow::State::default();
        st.following = Some(HUMAN);
        st.trail.points.push_back(point);
        assert_eq!(follow::step(&mut st, &fctx(&sim, blocked)), follow::Step::Path { goal: point });
        assert_eq!(follow::step(&mut st, &fctx(&sim, open)), follow::Step::Path { goal: point }, "still by the route");
        // For the next point of the trail he looks afresh
        let next = [point[0] + 100.0, point[1], point[2]];
        st.trail.points = [next].into();
        assert!(team::leg_way(&sim, open, next).is_some());
        assert!(matches!(follow::step(&mut st, &fctx(&sim, open)), follow::Step::Walk { .. }));
    }

    // The man's keys of this tick, when the team has them already, decide the close test: he lets go of his keys this tick and
    // the follower, 200 off, no longer holds at 225
    #[test]
    fn a_follower_reads_the_keys_the_man_in_front_holds_this_tick() {
        let (mut sim, _squad, one) = follow_room(1, 200.0);
        let feet = sim.players[one].player.pos;
        sim.players[HUMAN].move_held = true;
        let mut st = follow::State::default();
        st.following = Some(HUMAN);
        st.close = true;
        let mut c = fctx(&sim, feet);
        c.man = follow::Man::player(&sim, HUMAN, Some(false));
        assert_ne!(follow::step(&mut st, &c), follow::Step::Stand);
        st.close = true;
        c.man = follow::Man::player(&sim, HUMAN, None);
        assert_eq!(follow::step(&mut st, &c), follow::Step::Stand);
    }

    // A follower sent by the route (no clear line to the man, a height between them) has set the run byte when he starts, with
    // no key held yet, and the man behind him takes his spot by the way he walks
    #[test]
    fn a_follower_sent_by_the_route_keeps_the_run_he_set() {
        let (mut sim, mut squad, one) = follow_room(1, 300.0);
        sim.players[HUMAN].player.pos[1] += 200.0;
        squad.members[0].fol.following = Some(HUMAN);
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let f = &squad.members[0].fol;
        assert!(f.ran, "the route's run was not kept ({one})");
    }

    // Walking to his spot, he has turned to his way before he holds a key, and the way is the one the man behind him reads
    #[test]
    fn a_follower_turning_to_his_way_gives_it_to_the_man_behind_him() {
        let (mut sim, mut squad, one) = follow_room(1, 300.0);
        sim.players[HUMAN].move_held = false;
        let feet = sim.players[one].player.pos;
        squad.members[0].fol.following = Some(HUMAN);
        squad.members[0].gunner.turn(yaw_of(sub(sim.players[HUMAN].player.pos, feet)) + 180.0, 0.0, 1.0e6);
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let f = &squad.members[0].fol;
        assert!(!f.forward && !f.back, "he already walks");
        assert!(f.way.is_some(), "the man behind him has no way to take his spot by");
    }

    /// The demo room's team behind the player, on a floor with no walls, under the rule of running followers
    fn open_floor(behind: f32) -> (Sim, Squad, usize) {
        let (mut sim, squad, one) = follow_room(1, behind);
        // As games play: a man turning walks on the while
        (sim.followers_run, sim.smooth_turns) = (true, true);
        sim.world = crate::collision::CollisionWorld::flat_floor(sim.players[HUMAN].player.pos[1], 20000.0);
        (sim, squad, one)
    }

    // A leader who runs 3000 in the open: the man behind runs without a break and is no further behind at the end than after
    // the first second; the leader stops and the man behind stops within 120
    #[test]
    fn a_man_behind_a_leader_who_runs_runs_without_a_break_and_stops_when_he_stops() {
        let (mut sim, mut squad, one) = open_floor(280.0);
        let from = sim.players[HUMAN].player.pos;
        let go = |sim: &Sim| Input { forward: true, ..stand(sim) };
        let (mut ticks, mut early, mut breaks) = (0, None, 0);
        while flat(sim.players[HUMAN].player.pos, from) < 3000.0 {
            let input = go(&sim);
            squad.tick(&mut sim, HUMAN, input);
            ticks += 1;
            assert!(ticks < 3600, "the leader does not get on");
            if ticks >= (1.0 / TICK) as usize {
                let gap = flat(sim.players[one].player.pos, sim.players[HUMAN].player.pos);
                early.get_or_insert(gap);
                breaks += usize::from(sim.players[one].spread_way != 0);
            }
        }
        let gap = flat(sim.players[one].player.pos, sim.players[HUMAN].player.pos);
        assert_eq!(breaks, 0, "ticks he did not run");
        assert!(gap <= early.unwrap() + 30.0, "{gap} against {early:?}");
        run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
        let gap = flat(sim.players[one].player.pos, sim.players[HUMAN].player.pos);
        assert!(gap <= 125.0 && sim.players[one].moved_speed == 0.0, "{gap} {}", sim.players[one].moved_speed);
    }

    // Behind a man who runs he runs however near; behind one who walks only beyond 400, or 600 when he ran the think before;
    // near, his formation walk keeps its step to a side while he runs
    #[test]
    fn a_follower_runs_with_the_man_in_front_and_else_by_400_and_600() {
        for (speed, rule) in [RoeSpeed::Normal, RoeSpeed::Cautious].into_iter().flat_map(|s| [(s, true), (s, false)]) {
            let (sim, _squad, one) = open_floor(300.0);
            let feet = sim.players[one].player.pos;
            let at = sim.players[HUMAN].player.pos;
            let step = |behind: f32, runs: bool, ran: bool| {
                let mut st = follow::State { following: Some(HUMAN), ran, mode: 1, ..Default::default() };
                let mut c = fctx(&sim, [at[0], at[1], at[2] - behind]);
                (c.followers_run, c.speed, c.man.runs, c.count) = (rule, speed, runs, 4);
                match follow::step(&mut st, &c) {
                    follow::Step::Walk { keys, run, .. } => (run, keys),
                    other => panic!("{other:?} from {feet:?}"),
                }
            };
            let (run, keys) = step(300.0, true, false);
            assert_eq!(run, rule, "{speed:?}");
            assert!(keys.left || keys.right, "the step to a side is gone at {speed:?}: {keys:?}");
            assert!(!step(390.0, false, false).0);
            assert!(step(410.0, false, false).0);
            assert!(!step(590.0, false, true).0 && step(610.0, false, true).0);
        }
    }

    // An Elite team behind a leader who runs 3000 and stops, with no terrorists: what each man does is the same with the rule
    // on and off
    #[test]
    fn an_elite_teams_men_move_the_same_with_the_running_followers_rule_on_and_off() {
        let trace = |rule: bool| {
            let (mut sim, mut squad) = room(2);
            squad.set_ai(RainbowAi::Elite, 11);
            sim.original_brain = true;
            sim.followers_run = rule;
            sim.npcs.clear();
            let y = sim.players[HUMAN].player.pos[1];
            sim.world = crate::collision::CollisionWorld::flat_floor(y, 20000.0);
            let from = sim.players[HUMAN].player.pos;
            let mut out = Vec::new();
            let who = |sim: &Sim| Input { forward: flat(sim.players[HUMAN].player.pos, from) < 3000.0, ..stand(sim) };
            run(&mut sim, &mut squad, 12.0, who, |sim, _| {
                out.extend(sim.players.iter().flat_map(|p| [p.player.pos[0].to_bits(), p.player.pos[1].to_bits(), p.player.pos[2].to_bits(), u32::from(p.look.0), u32::from(p.look.1 as u16), u32::from(p.player.crouched)]));
            });
            assert!(flat(sim.players[HUMAN].player.pos, from) >= 3000.0);
            out
        };
        assert_eq!(trace(true), trace(false));
    }

    // A terrorist team behind a running leader does the same, tick for tick, with a stock team and with an Elite one far out
    // of sight
    #[test]
    fn a_terrorist_file_behind_a_runner_walks_the_same_with_an_elite_team_as_with_a_stock_one() {
        let walked = |ai: RainbowAi| {
            let (mut sim, mut squad) = room(2);
            squad.set_ai(ai, 11);
            (sim.original_brain, sim.original_hearing, sim.original_terrorists, sim.team_follow, sim.followers_run) = (true, true, true, true, true);
            let y = sim.players[HUMAN].player.pos[1];
            sim.world = crate::collision::CollisionWorld::flat_floor(y, 20000.0);
            // The leader runs a way of his own, the man behind him by the follow step alone
            sim.npcs = (0..2).map(|member| {
                let mut npc = terrorist_at([6000.0, y, 5000.0 - 200.0 * member as f32]);
                let mind = npc.mind.as_mut().unwrap();
                (mind.member, mind.fire, mind.sight) = (member, Some(crate::weapon::Mode::Safety), 1.0);
                if member == 0 {
                    (mind.gait, mind.path) = (Gait::Run, vec![([6000.0, y, 8000.0], None)]);
                }
                npc
            }).collect();
            let (mut out, mut ran) = (Vec::new(), 0);
            run(&mut sim, &mut squad, 4.0, stand, |sim, _| {
                out.extend(sim.npcs.iter().flat_map(|n| [n.pos[0].to_bits(), n.pos[2].to_bits(), n.walking as u32, n.gait as u32]));
                ran += usize::from(sim.npcs[1].walking && sim.npcs[1].gait == Gait::Run);
            });
            assert!(ran > (2.0 / TICK) as usize, "the man behind ran {ran} ticks");
            out
        };
        assert_eq!(walked(RainbowAi::Original), walked(RainbowAi::Elite));
    }

    // The leader of a plan, near its point, waits for a man far behind him (until that man is told stuck), with the brain on too
    #[test]
    fn with_the_original_ai_a_leader_near_his_point_waits_for_a_man_far_behind() {
        let went = |brain: bool| {
            let (mut sim, mut squad) = room(2);
            sim.original_brain = brain;
            let y = sim.players[HUMAN].player.pos[1];
            let (first, second) = (squad.members()[0].slot, squad.members()[1].slot);
            sim.players[first].player.pos = [100.0, y, 0.0];
            squad.order = Order::Go { point: [250.0, y, 0.0], reached: false };
            for _ in 0..(0.5 / TICK) as usize {
                sim.players[second].player.pos = [-300.0, y, 0.0];
                let input = stand(&sim);
                squad.tick(&mut sim, HUMAN, input);
            }
            flat(sim.players[first].player.pos, [100.0, y, 0.0])
        };
        assert!(went(false) < 10.0, "he went on without the brain: {}", went(false));
        assert!(went(true) < 10.0, "he went on to his point: {}", went(true));
    }

    // Each formation mode, held as the follow step holds it, carries the follower toward the target: facing 27 degrees off
    // and stepping to the other side, or backward
    #[test]
    fn each_formation_mode_travels_toward_its_target() {
        for mode in 1..=5u8 {
            let (mut sim, _squad, one) = follow_room(1, 300.0);
            let start = sim.players[one].player.pos;
            let keys = follow::formation_walk(mode, [0.0, 1.0]);
            for _ in 0..40 {
                let mut inputs = vec![Input::default(); sim.players.len()];
                let mut input = Input { forward: keys.forward, back: keys.back, right: keys.right, left: keys.left, run: keys.run, ..Input::default() };
                input.set_look(yaw_of([keys.face[0], 0.0, keys.face[1]]), 0.0);
                inputs[one] = input;
                sim.tick(&inputs, TICK);
            }
            let at = sim.players[one].player.pos;
            let (dx, dz) = (at[0] - start[0], at[2] - start[2]);
            let along = dz / dx.hypot(dz);
            assert!(dz > 20.0 && along > 0.99, "mode {mode} went {dx:.1} {dz:.1}");
        }
    }

    #[test]
    fn members_keep_in_file_behind_a_player_who_runs_laps_of_the_room() {
        let (mut sim, mut squad) = room(3);
        let mut worst = 0.0f32;
        run(&mut sim, &mut squad, 12.0, lap(&LAP), |sim, squad| {
            if sim.time > 4.0 {
                worst = worst.max(gaps(sim, squad).into_iter().fold(0.0, f32::max));
            }
        });
        assert!(worst < 600.0, "a member fell {worst} behind the one it follows");
        run(&mut sim, &mut squad, 6.0, stand, |_, _| {});
        let gaps = gaps(&sim, &squad);
        assert_eq!(gaps.len(), 3);
        assert!(gaps.iter().all(|&g| g <= WAIT_WITHIN + 30.0), "at rest {gaps:?}");
    }

    // By the original's team rules a member keeps near the man in front: it halts within 120 of him or of its spot beside
    // him (120 aside of the man in front for the first, 240 for the second, 360 for the third), and runs the laps no
    // further than the staggered file the original keeps (the first 387 to 742 behind)
    #[test]
    fn with_the_original_ai_members_keep_in_file_behind_a_player_who_runs_laps_of_the_room() {
        let (mut sim, mut squad) = room(3);
        sim.original_brain = true;
        let mut worst = 0.0f32;
        run(&mut sim, &mut squad, 12.0, lap(&LAP), |sim, squad| {
            if sim.time > 4.0 {
                worst = worst.max(gaps(sim, squad).into_iter().fold(0.0, f32::max));
            }
        });
        assert!(worst < 900.0, "a member fell {worst} behind the one it follows");
        run(&mut sim, &mut squad, 8.0, stand, |_, _| {});
        let gaps = gaps(&sim, &squad);
        assert_eq!(gaps.len(), 3);
        assert!(gaps.iter().enumerate().all(|(k, &g)| g <= 120.0 * (k as f32 + 2.0) + 1.0), "at rest {gaps:?}");
    }

    #[test]
    fn with_the_original_ai_a_member_who_falls_closes_the_file_up() {
        let (mut sim, mut squad) = room(3);
        sim.original_brain = true;
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        let down = squad.members()[1].slot;
        sim.players[down].hp = 0.0;
        sim.players[down].respawn_at = Some(f32::MAX);
        run(&mut sim, &mut squad, 10.0, lap(&LAP), |_, _| {});
        run(&mut sim, &mut squad, 8.0, stand, |_, _| {});
        let gaps = gaps(&sim, &squad);
        assert_eq!(gaps.len(), 2, "{gaps:?}");
        assert!(gaps.iter().enumerate().all(|(k, &g)| g <= 120.0 * (k as f32 + 2.0) + 1.0), "{gaps:?}");
    }

    #[test]
    fn a_member_who_falls_closes_the_file_up() {
        let (mut sim, mut squad) = room(3);
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        let down = squad.members()[1].slot;
        sim.players[down].hp = 0.0;
        sim.players[down].respawn_at = Some(f32::MAX);
        run(&mut sim, &mut squad, 10.0, lap(&LAP), |_, _| {});
        run(&mut sim, &mut squad, 6.0, stand, |_, _| {});
        let gaps = gaps(&sim, &squad);
        assert_eq!(gaps.len(), 2, "{gaps:?}");
        assert!(gaps.iter().all(|&g| g <= WAIT_WITHIN + 30.0), "{gaps:?}");
    }

    #[test]
    fn hold_stops_the_team_while_the_player_walks_off_and_regroup_brings_it_back() {
        let (mut sim, mut squad) = room(3);
        run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
        assert_eq!(sim.players[HUMAN].message.0, "Team holds");
        assert!(sim.players[HUMAN].message.1 > sim.time + 1.0);
        let at: Vec<V3> = squad.members().iter().map(|m| sim.players[m.slot].player.pos).collect();
        run(&mut sim, &mut squad, 5.0, lap(&[[0.0, 0.0, 300.0]]), |_, _| {});
        for (m, before) in squad.members().iter().zip(&at) {
            assert!(flat(sim.players[m.slot].player.pos, *before) < 60.0, "member {} left its place", m.slot);
        }
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Regroup), "Fall in");
        assert_eq!(squad.order(), Order::Follow);
        run(&mut sim, &mut squad, 8.0, stand, |_, _| {});
        let gaps = gaps(&sim, &squad);
        assert!(gaps.iter().all(|&g| g <= WAIT_WITHIN + 30.0), "{gaps:?}");
    }

    #[test]
    fn with_the_original_ai_regroup_brings_the_team_in_to_halts_within_120_of_the_man_in_front_or_his_spot() {
        let (mut sim, mut squad) = room(3);
        sim.original_brain = true;
        run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
        let at: Vec<V3> = squad.members().iter().map(|m| sim.players[m.slot].player.pos).collect();
        run(&mut sim, &mut squad, 5.0, lap(&[[0.0, 0.0, 300.0]]), |_, _| {});
        for (m, before) in squad.members().iter().zip(&at) {
            assert!(flat(sim.players[m.slot].player.pos, *before) < 60.0, "member {} left its place", m.slot);
        }
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Regroup), "Fall in");
        run(&mut sim, &mut squad, 8.0, stand, |_, _| {});
        let gaps = gaps(&sim, &squad);
        assert!(gaps.iter().enumerate().all(|(k, &g)| g <= 120.0 * (k as f32 + 2.0) + 1.0), "{gaps:?}");
    }

    #[test]
    fn hold_again_sends_the_team_on() {
        let (mut sim, mut squad) = room(2);
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
        assert_eq!(squad.order(), Order::Hold);
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Moving out");
        assert_eq!(squad.order(), Order::Follow);
    }

    #[test]
    fn go_sends_the_first_member_to_the_point_looked_at_and_the_rest_follow_it() {
        let (mut sim, mut squad) = room(3);
        // Looking along +x, at the east wall
        let mut east = Input { run: true, ..Input::default() };
        east.set_look(270.0, 0.0);
        squad.tick(&mut sim, HUMAN, east);
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Go), "Moving out");
        let Order::Go { point, reached: false } = squad.order() else { panic!("{:?}", squad.order()) };
        // Off the wall, on the floor
        assert!((point[0] - 380.0).abs() < 40.0 && point[1].abs() < 1.0 && (point[2] + 350.0).abs() < 40.0, "{point:?}");
        run(&mut sim, &mut squad, 15.0, |_| east, |_, _| {});
        let first = squad.members()[0].slot;
        assert!(flat(sim.players[first].player.pos, point) <= POINT_ARRIVE + 30.0, "{:?}", sim.players[first].player.pos);
        assert_eq!(squad.order(), Order::Go { point, reached: true });
        let held = sim.players[first].player.pos;
        run(&mut sim, &mut squad, 4.0, |_| east, |_, _| {});
        assert!(flat(sim.players[first].player.pos, held) < 30.0, "it did not hold");
        // A plan's leg gives the same point again: still the one go
        for _ in 0..30 {
            squad.order = Order::Go { point, reached: false };
            run(&mut sim, &mut squad, TICK, |_| east, |_, _| {});
        }
        // Come to the point, it is said once, however long he stands there
        let done = squad.events.iter().filter(|e| matches!(e, AiEvent::Order { order: "go", done: true, .. })).count();
        assert_eq!(done, 1, "the finished go was logged {done} times");
        let behind: Vec<f32> = squad.members()[1..].iter().zip(squad.members()).map(|(m, ahead)| flat(sim.players[m.slot].player.pos, sim.players[ahead.slot].player.pos)).collect();
        assert!(behind.iter().all(|&g| g <= WAIT_WITHIN + 30.0), "{behind:?}");
    }

    #[test]
    fn with_the_original_ai_go_sends_the_first_member_to_the_point_and_the_rest_halt_near_the_man_in_front() {
        let (mut sim, mut squad) = room(3);
        sim.original_brain = true;
        let mut east = Input { run: true, ..Input::default() };
        east.set_look(270.0, 0.0);
        squad.tick(&mut sim, HUMAN, east);
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Go), "Moving out");
        let Order::Go { point, reached: false } = squad.order() else { panic!("{:?}", squad.order()) };
        run(&mut sim, &mut squad, 15.0, |_| east, |_, _| {});
        let first = squad.members()[0].slot;
        assert!(flat(sim.players[first].player.pos, point) <= POINT_ARRIVE + 30.0, "{:?}", sim.players[first].player.pos);
        // The second halts within 120 of the first or of his spot 120 aside, the third of the second's 240 aside
        let behind: Vec<f32> = squad.members()[1..].iter().zip(squad.members()).map(|(m, ahead)| flat(sim.players[m.slot].player.pos, sim.players[ahead.slot].player.pos)).collect();
        assert!(behind.iter().enumerate().all(|(k, &g)| g <= 120.0 * (k as f32 + 2.0) + 1.0), "{behind:?}");
    }

    #[test]
    fn the_point_looked_at_is_found_on_the_floor_off_walls() {
        let (sim, squad) = room(1);
        let nav = squad.nav.as_deref();
        let feet = sim.players[HUMAN].player.pos;
        let eye = sim.eye(HUMAN);
        // At the floor ahead and below: the place itself
        let down = [0.0, -0.6, 0.8];
        let len = length(down);
        let floor = resolve_go_point(&sim, nav, eye, down.map(|v| v / len), feet, 0.0).unwrap();
        assert!(floor[1].abs() < 1.0 && floor[2] > feet[2] && floor[2] < feet[2] + 400.0, "{floor:?}");
        // At the north wall: off it, back toward the player
        let wall = resolve_go_point(&sim, nav, eye, [0.0, 0.0, 1.0], feet, 0.0).unwrap();
        assert!(wall[1].abs() < 1.0 && (wall[2] - (crate::demo::DEPTH / 2.0 - 120.0)).abs() < 40.0, "{wall:?}");
        // Straight up at the ceiling: down on the floor off it
        let up = resolve_go_point(&sim, nav, eye, [0.0, 1.0, 0.0], feet, 0.0).unwrap();
        assert!(up[1].abs() < 1.0, "{up:?}");
    }

    #[test]
    fn two_members_who_see_two_terrorists_fight_one_each_turning_to_them_and_firing() {
        let (mut sim, mut squad) = room(2);
        sim.npcs.push(terrorist_at([-200.0, 0.0, 300.0]));
        sim.npcs.push(terrorist_at([200.0, 0.0, 300.0]));
        let mut fired = [false; 2];
        let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
        let mut events = Vec::new();
        run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
        for _ in 0..(3.0 / TICK) as usize {
            let input = stand(&sim);
            events.extend(squad.tick(&mut sim, HUMAN, input));
        }
        for e in &events {
            if let Event::Shot { player, .. } = e {
                for (k, s) in slots.iter().enumerate() {
                    fired[k] |= player == s;
                }
            }
        }
        let targets: Vec<Option<usize>> = squad.members().iter().map(Member::target).collect();
        assert!(targets[0].is_some() && targets[1].is_some() && targets[0] != targets[1], "{targets:?}");
        assert_eq!(fired, [true, true], "both fire at what they see");
        for m in squad.members() {
            let at = sim.players[m.slot].player.pos;
            let t = &sim.npcs[m.target().unwrap()];
            let want = yaw_of(sub([t.pos[0], at[1], t.pos[2]], at));
            assert!(angle_between(m.gunner.facing().0, want).abs() < 12.0, "member {} faces {} not {want}", m.slot, m.gunner.facing().0);
        }
    }

    #[test]
    fn a_member_fires_in_bursts_of_three_with_a_tight_spread() {
        let (mut sim, mut squad) = room(1);
        sim.god = true;
        let slot = squad.members()[0].slot;
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let mut times: Vec<f32> = Vec::new();
        let mut widest = 0.0f32;
        for _ in 0..(8.0 / TICK) as usize {
            let before = sim.players[slot].aim.angle * dist3(sim.eye(slot), [0.0, 120.0, 500.0]);
            let input = stand(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            if events.iter().any(|e| matches!(e, Event::Shot { player, .. } if *player == slot)) {
                times.push(sim.time);
                widest = widest.max(before);
            }
        }
        assert!(times.len() >= 6, "it fires: {times:?}");
        // Rounds within a gun's cycle of one another are one burst
        let mut bursts: Vec<u32> = vec![1];
        for w in times.windows(2) {
            if w[1] - w[0] > 0.2 {
                bursts.push(1);
            } else {
                *bursts.last_mut().unwrap() += 1;
            }
        }
        assert!(bursts.len() >= 2, "more than one burst: {bursts:?}");
        assert!(bursts.iter().all(|&b| b <= BURST_ROUNDS + 1), "no longer than a short burst: {bursts:?}");
        assert!(widest <= FIRE_SPREAD * 1.6, "the spread at the target when it fired was {widest}");
    }

    // The members that fire by the original's rules (`Sim::original_brain`)

    fn brain_room(count: usize, assault: f32, self_control: f32) -> (Sim, Squad) {
        let (mut sim, mut squad) = room(count);
        sim.original_brain = true;
        let stats = crate::sim::brain::skill::Stats { assault, sniper: assault, self_control, ..Default::default() };
        for slot in squad.members().iter().map(|m| m.slot).collect::<Vec<_>>() {
            squad.set_stats(slot, stats);
        }
        (sim, squad)
    }

    #[test]
    fn the_team_tells_the_sim_each_operatives_stealth_self_control_team_and_alert() {
        let (mut sim, mut squad) = brain_room(2, 60.0, 70.0);
        sim.fear_and_stealth = true;
        let first = squad.members()[0].slot;
        squad.set_stats(first, crate::sim::brain::skill::Stats { stealth: 85.0, self_control: 40.0, ..Default::default() });
        squad.tick(&mut sim, HUMAN, Input::default());
        let o = sim.players[first].operative.expect("told");
        assert_eq!((o.stealth, o.self_control, o.alert.is_some()), (85.0, 40.0, true));
        // The other member has the stats the plan gave it, and the player is of the same team
        let other = sim.players[squad.members()[1].slot].operative.expect("told");
        let human = sim.players[HUMAN].operative.expect("the player too");
        assert_eq!((other.stealth, other.self_control), (50.0, 70.0));
        assert_eq!((human.team, other.team), (o.team, o.team));
        // Without the rule the team tells it nothing
        let (mut sim, mut squad) = brain_room(2, 60.0, 70.0);
        squad.tick(&mut sim, HUMAN, Input::default());
        assert!(sim.players.iter().all(|p| p.operative.is_none()));
    }

    // A stunned operative sees 0.8 times as far (the original's viewer factor), and an elite team
    // keeps its operatives unstunned by a flash unless its `stun` part is left out
    #[test]
    fn a_stunned_operative_sees_four_fifths_as_far() {
        let (mut sim, squad) = room(1);
        let slot = squad.members()[0].slot;
        let whole = elite_sight_factor(&sim, slot);
        sim.players[slot].stunned_until = sim.time + 1.0;
        let stunned = elite_sight_factor(&sim, slot);
        assert!((stunned - whole * 0.8).abs() < 1e-6, "{whole} -> {stunned}");
        sim.players[slot].stunned_until = 0.0;
        assert_eq!(elite_sight_factor(&sim, slot), whole);
    }

    #[test]
    fn an_elite_team_is_flash_proof_unless_its_stun_part_is_left_out() {
        let proof = |ai: RainbowAi, switches: Switches| {
            let (mut sim, mut squad) = room(2);
            squad.set_ai(ai, 7);
            squad.set_switches(switches);
            squad.tick(&mut sim, HUMAN, Input::default());
            let slot = squad.members()[0].slot;
            (sim.players[slot].ai_played, sim.players[slot].flash_proof)
        };
        assert_eq!(proof(RainbowAi::Elite, Switches::default()), (true, true));
        assert_eq!(proof(RainbowAi::Elite, Switches::parse("stun").unwrap()), (true, false));
        assert_eq!(proof(RainbowAi::Original, Switches::default()), (true, false));
    }

    // Who puts night vision on by himself: only the elite AI's men, never the man the player plays,
    // and the man watched when the player only watches
    #[test]
    fn only_elite_ai_men_are_given_night_vision_and_never_the_man_played() {
        let (sim, mut squad) = room(2);
        let mates: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
        assert!(squad.elite_men(&sim, HUMAN).is_empty(), "the original's bot has none");
        squad.set_ai(RainbowAi::Elite, 7);
        assert_eq!(squad.elite_men(&sim, HUMAN), mates);
        assert!(!squad.elite_men(&sim, HUMAN).contains(&HUMAN), "the man played is his own");
        let (mut sim, mut squad) = two_teams_with_plans();
        squad.set_ai(RainbowAi::Elite, 7);
        assert!(!squad.elite_men(&sim, HUMAN).contains(&HUMAN));
        squad.observe(&mut sim, HUMAN);
        assert!(squad.elite_men(&sim, HUMAN).contains(&HUMAN), "watched, he is the AI's");
    }

    fn shot_by(events: &[Event], slot: usize) -> bool {
        events.iter().any(|e| matches!(e, Event::Shot { player, .. } if *player == slot))
    }

    /// When a lone member of the original AI fires at a man 500 units ahead, in `seconds`
    fn members_rounds(ai: RainbowAi, rule: bool, seconds: f32) -> Vec<f32> {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        sim.held_auto = rule;
        squad.set_ai(ai, 7);
        let slot = squad.members()[0].slot;
        // A gun that spreads widely: with the rule off he lets the trigger go after every round of it
        let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n5.70\n7.23\n18.12\n25.86\n44.49\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
        sim.arm(slot, &[(std::rc::Rc::new(crate::weapon::parse(text).unwrap()), 4)]);
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let mut times = Vec::new();
        for _ in 0..(seconds / TICK) as usize {
            if shot_by(&squad.tick(&mut sim, HUMAN, Input::default()), slot) {
                times.push(sim.time);
            }
        }
        times
    }

    // An operative of the original AI holds his full auto down as a terrorist does; an elite one fires as before
    #[test]
    fn an_original_ai_operative_holds_his_full_auto_down() {
        let held = members_rounds(RainbowAi::Original, true, 6.0);
        let before = members_rounds(RainbowAi::Original, false, 6.0);
        assert!(held.len() >= 10 && held.windows(2).take(4).all(|w| w[1] - w[0] <= 0.1), "{held:?}");
        assert!(before.windows(2).take(4).all(|w| w[1] - w[0] > 0.2), "the rule off {before:?}");
        assert_eq!(members_rounds(RainbowAi::Elite, true, 6.0), members_rounds(RainbowAi::Elite, false, 6.0));
    }

    /// A lone member of the original AI, his Assault 0, just after he starts holding his trigger on a man 500 units ahead
    fn holding_member() -> (Sim, Squad, usize) {
        let (mut sim, mut squad) = brain_room(1, 0.0, 50.0);
        sim.held_auto = true;
        let slot = squad.members()[0].slot;
        let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n5.70\n7.23\n18.12\n25.86\n44.49\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
        sim.arm(slot, &[(std::rc::Rc::new(crate::weapon::parse(text).unwrap()), 4)]);
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let mut first = None;
        for _ in 0..(5.0 / TICK) as usize {
            if shot_by(&squad.tick(&mut sim, HUMAN, Input::default()), slot) {
                first.get_or_insert(sim.time);
            }
            // (soon after: the man's flinch under the hits takes the gun off him a moment later)
            if first.is_some_and(|t| sim.time >= t + 0.1) {
                assert!(squad.members[0].pulled.is_some(), "he holds it down");
                return (sim, squad, slot);
            }
        }
        panic!("he never fired");
    }

    /// When he fires in the next `seconds`, from now
    fn member_shots(sim: &mut Sim, squad: &mut Squad, slot: usize, seconds: f32) -> Vec<f32> {
        let from = sim.time;
        let mut times = Vec::new();
        for _ in 0..(seconds / TICK).round() as usize {
            if shot_by(&squad.tick(sim, HUMAN, Input::default()), slot) {
                times.push(sim.time - from);
            }
        }
        times
    }

    #[test]
    fn a_member_lets_go_when_he_loses_his_target() {
        let (mut sim, mut squad, slot) = holding_member();
        sim.npcs[0].pos = [0.0, 0.0, 1.0e6];
        sim.npcs[0].floor = 0.0;
        // (the tick he is gone in still has the sighting of the one before)
        squad.tick(&mut sim, HUMAN, Input::default());
        assert!(member_shots(&mut sim, &mut squad, slot, 0.5).is_empty());
    }

    #[test]
    fn a_member_takes_a_new_target_with_a_new_pull() {
        let (mut sim, mut squad, slot) = holding_member();
        sim.npcs.push(terrorist_at([0.0, 0.0, 480.0]));
        sim.npcs[1].health.hp = 1.0e6;
        sim.npcs[0].pos = [0.0, 0.0, 1.0e6];
        let times = member_shots(&mut sim, &mut squad, slot, 4.0);
        assert!(times.first().is_some_and(|&t| t >= 1.0), "his reaction comes first: {times:?}");
    }

    #[test]
    fn a_member_down_and_up_again_takes_aim_afresh() {
        let (mut sim, mut squad, slot) = holding_member();
        sim.players[slot].respawn_at = Some(sim.time + 100.0);
        member_shots(&mut sim, &mut squad, slot, 0.2);
        sim.players[slot].respawn_at = None;
        let times = member_shots(&mut sim, &mut squad, slot, 4.0);
        assert!(times.first().is_some_and(|&t| t >= 1.0), "his reaction comes first: {times:?}");
    }

    // The one place a hold ends: a gun set another way, a stunned body, a tick the trigger was not down in
    #[test]
    fn a_members_hold_ends_with_whatever_ends_it() {
        let held = |spoil: fn(&mut Sim, &mut Squad), stunned: bool| {
            let (mut sim, mut squad, _) = holding_member();
            spoil(&mut sim, &mut squad);
            squad.members[0].end_hold(&sim, stunned);
            squad.members[0].pulled.is_some()
        };
        assert!(held(|_, _| {}, false), "it stands while nothing ends it");
        assert!(!held(|_, _| {}, true));
        assert!(!held(|_, squad| squad.members[0].pulled_on += 1, false), "another man is another pull");
        assert!(!held(|_, squad| squad.members[0].pulled.as_mut().unwrap().mode = crate::weapon::Mode::Single, false));
        assert!(!held(|sim, _| sim.time += 2.0 * TICK, false));
        assert!(!held(|sim, squad| sim.players[squad.members[0].slot].reload_until = Some(sim.time + 1.0), false));
    }

    /// Seconds from a lone member's taking a target 500 units ahead to its first shot
    fn first_shot_after_target(assault: f32) -> f32 {
        let (mut sim, mut squad) = brain_room(1, assault, 50.0);
        let slot = squad.members()[0].slot;
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let mut acquired = None;
        for _ in 0..(4.0 / TICK) as usize {
            let input = stand(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            if acquired.is_none() && squad.members()[0].target().is_some() {
                acquired = Some(sim.time);
            }
            if shot_by(&events, slot) {
                return sim.time - acquired.expect("a shot with no target");
            }
        }
        panic!("no shot in 4 s");
    }

    #[test]
    fn a_member_waits_its_reaction_from_its_assault() {
        let quick = first_shot_after_target(100.0);
        assert!(quick <= 0.3, "Assault 100 fired after {quick}");
        let slow = first_shot_after_target(0.0);
        assert!(slow >= 1.1, "Assault 0 fired after {slow}");
    }

    #[test]
    fn a_member_turns_at_the_original_cap() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let eye = sim.eye(squad.members()[0].slot);
        let to = yaw_of(sub([0.0, 120.0, 500.0], eye));
        squad.members[0].gunner.face_now(to + 180.0, 0.0);
        squad.members[0].hit_at = sim.time;
        let mut widest = 0.0f32;
        let mut turned = 0.0f32;
        for _ in 0..(1.0 / TICK) as usize {
            let before = squad.members()[0].gunner.facing().0;
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            let step = angle_between(before, squad.members()[0].gunner.facing().0).abs();
            widest = widest.max(step);
            turned += step;
        }
        let cap = crate::sim::original_ai::TURN_CAP * TICK;
        assert!(turned > 150.0, "it turned round: {turned}");
        assert!(widest <= cap + 0.01 && widest >= cap - 0.5, "the widest turn in a tick was {widest}, the cap {cap}");
    }

    #[test]
    fn with_the_original_ai_a_member_pulls_the_trigger_only_with_his_gun_right_on_the_target() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        let slot = squad.members()[0].slot;
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let (mut pulls, mut widest) = (0, 0.0f32);
        for _ in 0..(3.0 / TICK) as usize {
            let eye = sim.eye(slot);
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            if !squad.inputs[slot].fire {
                continue;
            }
            let d = sub(squad.members[0].target.expect("a pull with no target").aim, eye);
            let (yaw, pitch) = squad.members()[0].gunner.facing();
            let off = angle_between(yaw, yaw_of(d)).abs().max((pitch - crate::net::bot::pitch_of(d)).abs());
            (pulls, widest) = (pulls + 1, widest.max(off));
        }
        assert!(pulls > 5, "he fires: {pulls}");
        assert!(widest < 0.05, "he fired {widest} degrees off his target");
    }

    #[test]
    fn a_calm_member_holds_fire_while_its_aim_is_off() {
        let fired = |self_control: f32| {
            let (mut sim, mut squad) = brain_room(1, 100.0, self_control);
            let slot = squad.members()[0].slot;
            sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
            sim.npcs[0].health.hp = 1.0e6;
            let mut shots = 0;
            for _ in 0..(3.0 / TICK) as usize {
                // The spread across at the target is 12 units, held there each tick
                let dist = sighting(&sim, sim.eye(slot), 0).map_or(500.0, |s| s.dist);
                sim.players[slot].aim.angle = 12.0 / dist;
                sim.players[slot].aim.since = 0.0;
                let input = stand(&sim);
                shots += squad.tick(&mut sim, HUMAN, input).iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).count();
            }
            shots
        };
        // 12 is within 15 - 7 x 0, and over 15 - 7 x 1
        assert!(fired(0.0) > 0, "a rash member fires");
        assert_eq!(fired(100.0), 0, "a calm one waits for its aim");
    }

    #[test]
    fn an_automatic_gun_fires_without_bursts() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        let slot = squad.members()[0].slot;
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let mut times: Vec<f32> = Vec::new();
        for _ in 0..(6.0 / TICK) as usize {
            let input = stand(&sim);
            if shot_by(&squad.tick(&mut sim, HUMAN, input), slot) {
                times.push(sim.time);
            }
        }
        assert!(times.len() >= 20, "it fires: {}", times.len());
        let longest = times[..20].windows(2).map(|w| w[1] - w[0]).fold(0.0f32, f32::max);
        assert!(longest < 0.3, "a pause of {longest} s in the first 20 rounds");
    }

    #[test]
    fn a_single_shot_gun_fires_every_other_tick_at_most() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        let slot = squad.members()[0].slot;
        let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
        sim.arm(slot, &[(std::rc::Rc::new(crate::weapon::parse(text).unwrap()), 4)]);
        sim.players[slot].arms.held[0].mode = crate::weapon::Mode::Single;
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let mut pulls: Vec<bool> = Vec::new();
        for _ in 0..(4.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            pulls.push(squad.inputs[slot].fire);
        }
        assert!(pulls.iter().filter(|&&p| p).count() >= 5, "it pulls the trigger");
        assert!(!pulls.windows(2).any(|w| w[0] && w[1]), "the trigger is let go between pulls");
    }

    /// A gun with the flags line `flags` (safety, single, burst, auto)
    fn flagged_gun(flags: &str) -> std::rc::Rc<crate::weapon::Weapon> {
        let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n{flags}\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
        std::rc::Rc::new(crate::weapon::parse(&text).unwrap())
    }

    #[test]
    fn an_operative_the_ai_plays_presses_the_fire_mode_key_every_second_tick_until_his_gun_is_in_auto() {
        use crate::weapon::Mode;
        let (mut sim, mut squad) = room(1);
        assert!(sim.fire_select);
        let slot = squad.members()[0].slot;
        sim.arm(slot, &[(flagged_gun("1\t1\t1\t1"), 3)]);
        sim.players[slot].arms.held[0].mode = Mode::Safety;
        // The bodies land on the floor first: the key is not read in the air
        for p in &mut sim.players {
            p.player.on_ground = true;
        }
        let mut presses = Vec::new();
        for _ in 0..8 {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            presses.push(squad.inputs[slot].firemode);
        }
        assert_eq!(presses[..6], [true, false, true, false, true, false]);
        assert_eq!(sim.players[slot].arms.mode(), Some(Mode::Auto));
        assert!(presses[6..].iter().all(|p| !p), "no press once it is there");
    }

    #[test]
    fn an_ai_man_aimed_and_firing_with_his_bare_gun_put_on_safety_leaves_it_and_fires_again() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        let slot = squad.members()[0].slot;
        assert!(sim.fire_select && sim.players[slot].arms.held.is_empty());
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let mut before = 0;
        for _ in 0..(2.0 / TICK) as usize {
            let input = stand(&sim);
            before += shot_by(&squad.tick(&mut sim, HUMAN, input), slot) as u32;
        }
        assert!(before > 0, "he was not firing");
        sim.players[slot].arms.bare = crate::weapon::Mode::Safety;
        let mut shots = 0;
        for _ in 0..(3.0 / TICK) as usize {
            let input = stand(&sim);
            shots += shot_by(&squad.tick(&mut sim, HUMAN, input), slot) as u32;
        }
        assert!(shots > 0, "he stayed on {:?} after {before} shots", sim.players[slot].arms.bare);
        assert_eq!(sim.players[slot].arms.bare, crate::weapon::Mode::Auto);
    }

    #[test]
    fn a_man_handed_to_the_ai_by_observing_with_his_bare_gun_on_safety_leaves_it_and_fires() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        sim.players[HUMAN].arms.bare = crate::weapon::Mode::Safety;
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        let mut shots = 0;
        for _ in 0..(4.0 / TICK) as usize {
            let input = stand(&sim);
            shots += shot_by(&squad.tick(&mut sim, HUMAN, input), HUMAN) as u32;
        }
        assert!(shots > 0, "he stayed on {:?}", sim.players[HUMAN].arms.bare);
        assert_eq!(sim.players[HUMAN].arms.bare, crate::weapon::Mode::Auto);
    }

    #[test]
    fn the_man_the_player_plays_is_never_pressed_but_the_man_he_leaves_is_from_his_next_tick() {
        use crate::weapon::Mode;
        let (mut sim, mut squad) = room(1);
        let mate = squad.members()[0].slot;
        sim.arm(HUMAN, &[(flagged_gun("1\t1\t1\t1"), 3)]);
        sim.players[HUMAN].arms.held[0].mode = Mode::Safety;
        sim.arm(mate, &[(flagged_gun("1\t1\t1\t1"), 3)]);
        sim.players[mate].arms.held[0].mode = Mode::Burst;
        for _ in 0..(1.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
        }
        assert_eq!((sim.players[HUMAN].arms.mode(), sim.players[mate].arms.mode()), (Some(Mode::Safety), Some(Mode::Auto)), "the player's own gun waits for his key");
        // Takes over his teammate: the mode his gun has stays, and the man he leaves is pressed to his wanted mode from his next tick
        sim.players[mate].arms.held[0].mode = Mode::Single;
        let to = squad.switch(&mut sim, HUMAN).expect("a man to take over");
        assert_eq!(to, mate);
        assert_eq!(sim.players[to].arms.mode(), Some(Mode::Single), "the taken man's gun keeps its mode");
        for _ in 0..(1.0 / TICK) as usize {
            let (yaw, pitch) = sim.players[to].look;
            squad.tick(&mut sim, to, Input { yaw, pitch, run: true, ..Input::default() });
        }
        assert_eq!(sim.players[to].arms.mode(), Some(Mode::Single), "the player's man is not pressed");
        assert_eq!(sim.players[HUMAN].arms.mode(), Some(Mode::Auto), "the man left behind is pressed from Safety to auto");
    }

    #[test]
    fn two_members_take_different_terrorists() {
        let (mut sim, mut squad) = brain_room(2, 100.0, 50.0);
        // The first seen is the farther one: the original's pick is by the order seen, not by distance
        sim.npcs.push(terrorist_at([100.0, 0.0, 500.0]));
        // (to the other side: the file stands aslant, and a man of it on the line to a man breaks it)
        sim.npcs.push(terrorist_at([300.0, 0.0, 300.0]));
        for n in &mut sim.npcs {
            n.health.hp = 1.0e6;
        }
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        let targets: Vec<Option<usize>> = squad.members().iter().map(Member::target).collect();
        // Every man looks every tick, the first in file first: it takes the first it saw, though the other is nearer,
        // and the second takes the one that is left
        assert_eq!(targets, [Some(0), Some(1)], "{targets:?}");
    }

    #[test]
    fn a_members_spread_follows_its_assault() {
        let settled = |assault: f32, closed: bool| {
            let (mut sim, mut squad) = brain_room(1, assault, 50.0);
            sim.closed_head_aim = closed;
            let slot = squad.members()[0].slot;
            run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
            sim.players[slot].aim.angle
        };
        let (best, mid, worst) = (settled(100.0, true), settled(50.0, true), settled(0.0, true));
        // The skill's part is 1 at 100, 3.5 at 50 and 6 at none
        assert!((mid / best - 3.5).abs() < 0.01 && (worst / best - 6.0).abs() < 0.01, "{best} {mid} {worst}");
        // A game under the rules of before version 95 (a scene made then) keeps the old part: none at 100, 3 at 50
        let (best, mid, worst) = (settled(100.0, false), settled(50.0, false), settled(0.0, false));
        assert!(best < 1e-6 && (worst / mid - 2.0).abs() < 0.01, "{best} {mid} {worst}");
    }

    /// The man the player now plays (`to`) holds the trigger until he fires: the spread his first shot left with
    /// (the angle after it, less the opening that shot gave)
    fn first_shot_spread(sim: &mut Sim, squad: &mut Squad, to: usize) -> f32 {
        for _ in 0..(2.0 / TICK) as usize {
            let (yaw, pitch) = sim.players[to].look;
            let events = squad.tick(sim, to, Input { yaw, pitch, run: true, fire: true, ..Input::default() });
            if shots_between(&events, to) > 0 {
                let a = sim.players[to].aim;
                // A shot opens it by its growth g, and leaves the growth (g - 1) x 0.7 + 1
                return a.angle / ((a.growth - 1.0) / 0.7 + 1.0);
            }
        }
        panic!("no shot");
    }

    /// The spread a man the player plays settles at, standing, by the one skill every player is given
    fn players_settled(sim: &Sim, slot: usize) -> f32 {
        let p = &sim.players[slot];
        crate::sim::aim::settled(&p.arms.gun(), sim.handling(), crate::sim::aim::PLAYER_SKILL, crate::sim::aim::Pace::Stopped, p.player.crouched, false)
    }

    /// Taking over a member whose spread has settled by his stats (Assault 100, 1 to the player's 1.5): the first shot
    /// leaves with the player's settled spread, not the one his stats gave
    #[test]
    fn the_first_shot_after_taking_over_a_settled_member_has_the_players_spread() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        assert!(sim.closed_head_aim);
        run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
        let mate = squad.members()[0].slot;
        assert_eq!(sim.players[mate].spread_base, Some(1.0));
        let to = squad.switch(&mut sim, HUMAN).expect("the member");
        assert_eq!(to, mate);
        let (got, want) = (first_shot_spread(&mut sim, &mut squad, to), players_settled(&sim, to));
        assert!((got / want - 1.0).abs() < 0.02, "first shot {got}, settled {want}");
    }

    /// A member whose spread is still opening when his team turns elite: it goes on by the one skill as though it had
    /// opened by it, so the first shot fired from him (the player taking him over the tick after) has that spread
    #[test]
    fn the_first_shot_after_a_team_turns_elite_has_the_one_skills_spread() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
        let mate = squad.members()[0].slot;
        // Just opened, twenty times its settled spread
        let a = &mut sim.players[mate].aim;
        (a.from, a.since) = (a.angle * 20.0, 0.0);
        squad.set_ai(RainbowAi::Elite, 5);
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let to = squad.switch(&mut sim, HUMAN).expect("the member");
        assert_eq!(to, mate);
        let settled = players_settled(&sim, to);
        // Opened by the one skill: twenty times its settled spread, one tick of closing on
        let close = sim.players[to].arms.gun().close * 0.5;
        let left = 1.0 - TICK / close;
        let want = (20.0 * settled - settled) * left * left + settled;
        let got = first_shot_spread(&mut sim, &mut squad, to);
        assert!((got / want - 1.0).abs() < 0.02, "first shot {got}, want {want}");
    }

    /// The spread from a member's stats is the original AI's: the man the player plays, and every man of an
    /// elite team, spread by the one skill every player is given; the man watched keeps his stats'
    #[test]
    fn a_members_spread_from_his_stats_follows_who_plays_him() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        assert!(sim.closed_head_aim);
        squad.set_stats(HUMAN, crate::sim::brain::skill::Stats { assault: 100.0, sniper: 100.0, self_control: 50.0, ..Default::default() });
        run(&mut sim, &mut squad, 0.2, stand, |_, _| {});
        let mate = squad.members()[0].slot;
        assert_eq!(sim.players[mate].spread_base, Some(1.0));
        assert_eq!(sim.players[HUMAN].spread_base, None, "the man the player plays");
        // Watching, the man he had is the original AI's
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        squad.tick(&mut sim, HUMAN, Input::default());
        // (by the stats his team has of him: 50 where it has none)
        assert!(sim.players[HUMAN].spread_base.is_some(), "the man watched");
        // Taken back, he is the player's
        let to = squad.observe(&mut sim, HUMAN).expect("taken back");
        squad.tick(&mut sim, to, Input::default());
        assert_eq!(sim.players[to].spread_base, None, "taken over");
        // Taken over from the AI: the man the player plays now
        let next = squad.switch(&mut sim, to).expect("the next member");
        squad.tick(&mut sim, next, Input::default());
        assert_eq!(sim.players[next].spread_base, None, "switched to");
        // An elite team's men
        squad.set_ai(RainbowAi::Elite, 5);
        squad.tick(&mut sim, next, Input::default());
        assert!(squad.members().iter().all(|m| sim.players[m.slot].spread_base.is_none()), "elite");
    }

    /// The man the player plays spreads by his own file's Assault as a teammate of that man does, and taking over keeps it
    #[test]
    fn the_man_played_spreads_by_his_own_skill_as_that_man_does_in_the_team() {
        for skill in [100.0, 60.0] {
            let (mut sim, mut squad) = brain_room(1, skill, 50.0);
            sim.own_stats = true;
            sim.players[HUMAN].own_skill = Some([skill; 2]);
            squad.set_stats(HUMAN, crate::sim::brain::skill::Stats { assault: skill, sniper: skill, ..Default::default() });
            run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
            let mate = squad.members()[0].slot;
            sim.players[mate].own_skill = Some([skill; 2]);
            let base = 6.0 - 5.0 * skill / 100.0;
            assert_eq!((sim.players[HUMAN].spread_base, sim.players[mate].spread_base), (Some(base), Some(base)));
            // Watched, he is the AI's, with the same
            assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
            squad.tick(&mut sim, HUMAN, Input::default());
            assert_eq!(sim.players[HUMAN].spread_base, Some(base), "watched");
            let to = squad.observe(&mut sim, HUMAN).expect("taken back");
            squad.tick(&mut sim, to, Input::default());
            let to = squad.switch(&mut sim, to).expect("the member");
            assert_eq!(to, mate);
            // (where his spread closes to: what is over it from the AI's last turn goes by itself)
            let closes = sim.players[mate].aim.to;
            let input = stand(&sim);
            squad.tick(&mut sim, to, input);
            assert_eq!(sim.players[mate].spread_base, Some(base), "taken over");
            assert!((sim.players[mate].aim.to / closes - 1.0).abs() < 0.02, "no jump: {closes} {}", sim.players[mate].aim.to);
        }
    }

    /// Elite teammates keep the one skill, bit for bit, and with modern handling every man's spread is as before
    #[test]
    fn a_mans_own_skill_changes_nothing_for_elite_teammates_or_with_modern_handling() {
        let spreads = |own: bool, modern: bool| {
            let (mut sim, mut squad) = brain_room(2, 60.0, 50.0);
            (sim.own_stats, sim.modern_handling) = (own, modern);
            squad.set_ai(RainbowAi::Elite, 5);
            sim.players[HUMAN].own_skill = Some([60.0; 2]);
            for m in squad.members() {
                sim.players[m.slot].own_skill = Some([60.0; 2]);
            }
            run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
            let mates: Vec<(Option<f32>, u32)> = squad.members().iter().map(|m| (sim.players[m.slot].spread_base, sim.players[m.slot].aim.angle.to_bits())).collect();
            (mates, sim.players[HUMAN].spread_base, sim.players[HUMAN].aim.angle.to_bits())
        };
        assert_eq!(spreads(true, false).0, spreads(false, false).0, "elite teammates");
        assert_eq!(spreads(true, false).1, Some(3.0), "the man played, with an elite team");
        assert_eq!(spreads(true, true), spreads(false, true), "modern handling");
    }

    /// An Elite teammate is put down at the wound his own Stamina gives
    #[test]
    fn an_elite_teammate_of_stamina_96_is_down_at_the_sixth_wound() {
        let (mut sim, mut squad) = room(1);
        (sim.own_stats, sim.god) = (true, false);
        squad.set_ai(RainbowAi::Elite, 5);
        squad.tick(&mut sim, HUMAN, Input::default());
        let mate = squad.members()[0].slot;
        sim.players[mate].stamina = 96;
        for n in 1..=6 {
            sim.hurt_wounded(mate);
            assert_eq!(sim.players[mate].hp <= 0.0, n == 6, "wound {n}: hp {}", sim.players[mate].hp);
        }
    }

    /// The ticks on which a lone member fires at a terrorist in view over five seconds, his gun set only as `modes`
    fn member_fires(modes: &str, rule: bool, watched: bool) -> Vec<usize> {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        (sim.trigger_rules, sim.held_auto) = (rule, true);
        let slot = if watched { HUMAN } else { squad.members()[0].slot };
        squad.set_stats(HUMAN, crate::sim::brain::skill::Stats { assault: 100.0, sniper: 100.0, ..Default::default() });
        let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n600\n{modes}\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
        let gun = std::rc::Rc::new(crate::weapon::parse(&text).unwrap());
        sim.arm(slot, &[(gun, 4)]);
        if watched {
            sim.players[slot].own_skill = Some([100.0; 2]);
            sim.own_stats = true;
            assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        }
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        let mut ticks = Vec::new();
        for tick in 0..(5.0 / TICK) as usize {
            let input = stand(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            ticks.extend((0..shots_between(&events, slot)).map(|_| tick));
        }
        ticks
    }

    // A member, watched or not: a burst's three rounds in one tick, the next no sooner than 0.3 s and the wait of 0.1 s;
    // single shots no closer than the wait
    #[test]
    fn a_members_pulls_go_by_the_originals_trigger_rules() {
        for watched in [false, true] {
            let burst = member_fires("1\t0\t1\t0", true, watched);
            assert!(burst.len() >= 6, "watched {watched}: {burst:?}");
            assert!(burst.chunks(3).all(|c| c.iter().all(|&t| t == c[0])), "watched {watched}: {burst:?}");
            let single = member_fires("1\t1\t0\t0", true, watched);
            assert!(single.len() >= 3, "watched {watched}: {single:?}");
            assert!(single.windows(2).all(|w| w[1] - w[0] >= 6), "watched {watched}: {single:?}");
        }
    }

    /// A lone member with an empty gun and a terrorist in view reloads, with either AI
    #[test]
    fn a_member_with_an_empty_gun_reloads_by_himself_under_the_trigger_rules() {
        for ai in [RainbowAi::Original, RainbowAi::Elite] {
            let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
            (sim.trigger_rules, sim.held_auto) = (true, true);
            squad.set_ai(ai, 5);
            let slot = squad.members()[0].slot;
            sim.players[slot].ammo = 0;
            sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
            run(&mut sim, &mut squad, 8.0, stand, |_, _| {});
            assert!(sim.players[slot].ammo > 0 || sim.players[slot].reload_until.is_some(), "{ai:?}");
        }
    }

    /// An Elite team's shots, in the same ticks with the rule on and off
    #[test]
    fn an_elite_team_shoots_in_the_same_ticks_with_the_trigger_rules_on_and_off() {
        let fired = |rule: bool| {
            let (mut sim, mut squad) = brain_room(2, 60.0, 50.0);
            (sim.trigger_rules, sim.held_auto) = (rule, true);
            squad.set_ai(RainbowAi::Elite, 5);
            sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
            let mut shots = Vec::new();
            for tick in 0..(20.0 / TICK) as usize {
                let input = stand(&sim);
                let events = squad.tick(&mut sim, HUMAN, input);
                for m in squad.members() {
                    shots.extend((0..shots_between(&events, m.slot)).map(|_| (tick, m.slot)));
                }
            }
            shots
        };
        let ruled = fired(true);
        assert!(!ruled.is_empty(), "the team fired");
        assert_eq!(ruled, fired(false));
    }

    /// An Elite team's shots, rounds and reloads, tick for tick the same with the rule on and off; a stock member's
    /// reload lasts as its motion
    #[test]
    fn an_elite_team_reloads_and_shoots_as_before_with_the_reload_rules_on_and_off() {
        if crate::test_data_missing() {
            return;
        }
        let fired = |rule: bool, ai: RainbowAi| {
            let (mut sim, mut squad) = brain_room(2, 60.0, 50.0);
            (sim.reload_rules, sim.trigger_rules, sim.held_auto) = (rule, true, true);
            squad.set_ai(ai, 5);
            for m in squad.members() {
                sim.players[m.slot].ammo = 2;
            }
            sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
            let (mut seen, mut lengths) = (Vec::new(), Vec::new());
            for tick in 0..(20.0 / TICK) as usize {
                let input = stand(&sim);
                let events = squad.tick(&mut sim, HUMAN, input);
                for m in squad.members() {
                    let p = &sim.players[m.slot];
                    seen.push((tick, m.slot, shots_between(&events, m.slot), p.ammo, p.reserve, p.reload_until.map(f32::to_bits)));
                    if p.reload_until.is_some() {
                        lengths.push(p.reload_for);
                    }
                }
            }
            (seen, lengths)
        };
        let (ruled, lengths) = fired(true, RainbowAi::Elite);
        assert!(!lengths.is_empty(), "the team reloaded");
        assert_eq!(ruled, fired(false, RainbowAi::Elite).0);
        let (_, stock) = fired(true, RainbowAi::Original);
        assert!(!stock.is_empty() && stock.iter().all(|&l| l != crate::sim::RELOAD_SECONDS), "{:?}", stock.first());
    }

    /// A member with a terrorist some 75 degrees over him, 30 across: the room, and the member's slot
    fn under_a_steep_target(rule: bool, ai: RainbowAi, make: fn(V3) -> Npc) -> (Sim, Squad, usize) {
        let (mut sim, mut squad) = brain_room(1, 100.0, 100.0);
        sim.reload_rules = rule;
        squad.set_ai(ai, 5);
        let slot = squad.members()[0].slot;
        let eye = sim.eye(slot);
        let mut high = make([eye[0], eye[1], eye[2] + 30.0]);
        high.yaw = 180.0;
        high.health.hp = 1.0e6;
        sim.npcs.push(high);
        sim.god = true;
        (sim, squad, slot)
    }

    // Past what a stock teammate and a terrorist can look, neither fires
    #[test]
    fn a_stock_teammate_and_a_terrorist_do_not_shoot_past_the_look_limit() {
        let fired = |rule: bool| {
            let (mut sim, mut squad, slot) = under_a_steep_target(rule, RainbowAi::Original, terrorist_at);
            let (mut his, mut theirs) = (0, 0);
            for _ in 0..(6.0 / TICK) as usize {
                let input = stand(&sim);
                let events = squad.tick(&mut sim, HUMAN, input);
                his += shots_between(&events, slot);
                theirs += events.iter().filter(|e| matches!(e, Event::CharacterShot { .. })).count();
            }
            (his, theirs)
        };
        let free = fired(false);
        assert!(free.0 > 0 && free.1 > 0, "both fire from there without the rule: {free:?}");
        assert_eq!(fired(true), (0, 0));
    }

    // An Elite man is not held: twenty seconds of the same fight, tick for tick
    #[test]
    fn an_elite_man_aims_past_the_look_limit_as_before() {
        let fight = |rule: bool| {
            let (mut sim, mut squad, slot) = under_a_steep_target(rule, RainbowAi::Elite, blind_terrorist_at);
            let mut seen = Vec::new();
            for _ in 0..(20.0 / TICK) as usize {
                let input = stand(&sim);
                let events = squad.tick(&mut sim, HUMAN, input);
                let p = &sim.players[slot];
                seen.push((p.look, shots_between(&events, slot), p.ammo, p.player.pos.map(f32::to_bits)));
            }
            seen
        };
        let ruled = fight(true);
        let pitch = |look: (u16, u16)| Input { yaw: look.0, pitch: look.1, ..Input::default() }.look().1;
        assert!(ruled.iter().any(|t| t.1 > 0 && pitch(t.0) > crate::sim::LOOK_LIMIT), "he shot from past the limit");
        assert_eq!(ruled, fight(false));
    }

    // The team's alert, its hearing and its rules of engagement, by the original's rules

    /// A terrorist that cannot see anyone, so it never aims on its own
    pub(super) fn blind_terrorist_at(at: V3) -> crate::sim::characters::Npc {
        let mut n = terrorist_at(at);
        n.mind = Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 1.0, crate::sim::aim::MP5K, 30, 3));
        n.health.hp = 1.0e6;
        n
    }

    fn shots_between(events: &[Event], slot: usize) -> usize {
        events.iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).count()
    }

    #[test]
    fn one_member_seeing_a_terrorist_alerts_the_team() {
        let (mut sim, mut squad) = brain_room(2, 100.0, 50.0);
        assert_eq!(squad.watch.alert, crate::mission::Alertness::Bored);
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        // The scan of one member finds it first; both are on Alert, and the team remembers it
        assert!(squad.members().iter().any(|m| !m.seen().is_empty()));
        assert_eq!(squad.watch.alert, crate::mission::Alertness::Alert);
        assert!(squad.watch.known.iter().any(|k| k.sign == crate::sim::terrorist::Sign::Seen && k.who == Some(0)), "{:?}", squad.watch.known);
    }

    #[test]
    fn a_terrorist_past_the_reach_is_only_glimpsed() {
        let (mut sim, squad) = brain_room(1, 100.0, 50.0);
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        let eye = sim.eye(squad.members()[0].slot);
        let seen = sighting(&sim, eye, 0).unwrap();
        let facing = yaw_of(sub(seen.aim, eye));
        // Full sight to the reach, a glimpse from there to 1.75 times it, nothing past that
        let d = seen.dist;
        let (full, glimpse) = scan_with_reach(&sim, HUMAN, eye, facing, false, d * 1.1);
        assert!(full.len() == 1 && !glimpse);
        let (full, glimpse) = scan_with_reach(&sim, HUMAN, eye, facing, false, d * 0.8);
        assert!(full.is_empty() && glimpse);
        let (full, glimpse) = scan_with_reach(&sim, HUMAN, eye, facing, false, d * 0.5);
        assert!(full.is_empty() && !glimpse);
    }

    /// The first member turned to look straight at character 0, and how far off its chest is
    fn turned_to_the_first(sim: &mut Sim, slot: usize) -> f32 {
        let eye = sim.eye(slot);
        let d = sub(person_at(sim, eye, 0, f32::INFINITY).unwrap().aim, eye);
        sim.players[slot].look = (crate::sim::quantize(yaw_of(d)), 0);
        d.iter().map(|x| x * x).sum::<f32>().sqrt()
    }

    #[test]
    fn a_man_knows_whom_he_sees_in_full_and_whom_he_only_glimpses() {
        use crate::mission::Alertness::Alert;
        let (mut sim, squad) = brain_room(1, 100.0, 50.0);
        let slot = squad.members()[0].slot;
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs.push(Npc { pos: [40.0, 0.0, 500.0], floor: 0.0, terrorist: false, ..Default::default() });
        let far = turned_to_the_first(&mut sim, slot);
        sim.sight = far * 1.2;
        assert_eq!(knows(&sim, slot, Alert), [(0, true), (1, true)], "a hostage as well as a terrorist");
        sim.sight = far * 0.8;
        assert_eq!(knows(&sim, slot, Alert), [(0, false), (1, false)]);
        sim.sight = far * 0.4;
        assert!(knows(&sim, slot, Alert).is_empty());
        // One who has given up is still known; one behind his back is not, nor is anyone to a man who is down
        sim.sight = far * 1.2;
        sim.npcs[0].mind.as_mut().unwrap().spent = Some(crate::sim::terrorist::Spent::Surrendered);
        assert_eq!(knows(&sim, slot, Alert).len(), 2);
        let ahead = sim.players[slot].look.0;
        sim.players[slot].look.0 = ahead.wrapping_add(1 << 15);
        assert!(knows(&sim, slot, Alert).is_empty());
        sim.players[slot].look.0 = ahead;
        sim.players[slot].hp = 0.0;
        assert!(knows(&sim, slot, Alert).is_empty());
    }

    #[test]
    fn the_side_knows_whom_any_man_sees_now_and_keeps_those_who_went_down() {
        let (mut sim, mut squad) = brain_room(2, 100.0, 50.0);
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs.push(blind_terrorist_at([60.0, 0.0, 500.0]));
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 90_000.0]));
        assert!(squad.known().is_empty());
        let slot = squad.members()[1].slot;
        turned_to_the_first(&mut sim, slot);
        for _ in 0..SCAN_EVERY {
            squad.note_known(&sim, HUMAN);
            squad.ticks += 1;
        }
        assert_eq!(squad.known(), [(0, true), (1, true)]);
        // The first goes down, and both are out of everyone's sight
        sim.npcs[0].health.state = crate::combat::NpcState::Dead { motion: "x", start: sim.time };
        sim.npcs[1].pos[2] = 90_000.0;
        for _ in 0..2 * SCAN_EVERY {
            squad.note_known(&sim, HUMAN);
            squad.ticks += 1;
        }
        assert_eq!(squad.known(), [(0, true)]);
    }

    /// A one-member team's look at a terrorist 500 units on, as the rule `operative_sight` sees it:
    /// (the terrorist's distance, the full sightings, whether one was glimpsed)
    fn operative_look(on: bool, sight: f32, stance: crate::mission::Stance, turned: f32) -> (f32, usize, bool) {
        let (mut sim, squad) = brain_room(1, 100.0, 50.0);
        sim.operative_sight = on;
        sim.sight = sight;
        let mut n = blind_terrorist_at([0.0, 0.0, 500.0]);
        n.stance = Some(stance);
        sim.npcs.push(n);
        let slot = squad.members()[0].slot;
        let eye = sim.eye(slot);
        let seen = sighting(&sim, eye, 0).unwrap();
        let facing = yaw_of(sub(seen.aim, eye)) + turned;
        let (full, glimpse) = scan_by_alert(&sim, slot, eye, (facing, 0.0), false, crate::mission::Alertness::Alert);
        (seen.dist, full.len(), glimpse)
    }

    #[test]
    fn a_man_who_aims_up_sees_whom_he_aims_at_and_no_longer_what_is_level() {
        let (mut sim, squad) = brain_room(1, 100.0, 50.0);
        sim.operative_sight = true;
        let slot = squad.members()[0].slot;
        let eye = sim.eye(slot);
        // One some 25 degrees up, under the ceiling; a bored man sees 31 degrees round his gun
        sim.npcs.push(terrorist_at([eye[0], eye[1] - 120.0 + 110.0, eye[2] + 250.0]));
        let aim = sighting_to(&sim, eye, 0, f32::INFINITY).expect("his chest").aim;
        let d = sub(aim, eye);
        let seen = |pitch: f32| scan_by_alert(&sim, slot, eye, (yaw_of(d), pitch), false, crate::mission::Alertness::Bored).0.len();
        let up = crate::net::bot::pitch_of(d);
        assert!(up > 20.0 && length(d) > crate::sim::terrorist::CLOSE, "{up} degrees up, {} away", length(d));
        assert_eq!(seen(up + 20.0), 1, "he aims a little over him");
        assert_eq!(seen(up - 35.0), 0, "with his gun 35 degrees lower he does not see him");
    }

    /// Looking through a scope carries a man's sight as many times further as it magnifies, in a cone as much
    /// narrower. Needs the game's data.
    #[test]
    fn a_man_looking_through_his_scope_sees_as_much_further_in_a_narrower_cone() {
        let path = std::path::Path::new("data/kit/pw_psg1.wpn");
        if !path.exists() {
            eprintln!("SKIPPED: no game data in data/kit");
            return;
        }
        let (mut sim, squad) = brain_room(1, 100.0, 50.0);
        sim.operative_sight = true;
        sim.weapon_zooms = true;
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        let slot = squad.members()[0].slot;
        sim.arm(slot, &[(std::rc::Rc::new(crate::weapon::read(path).unwrap()), 2)]);
        let look = |sim: &Sim, turned: f32| {
            let eye = sim.eye(slot);
            let facing = yaw_of(sub(sighting(sim, eye, 0).unwrap().aim, eye)) + turned;
            scan_by_alert(sim, slot, eye, (facing, 0.0), false, crate::mission::Alertness::Alert).0.len()
        };
        // The mission's sight ends well short of him
        sim.sight = sighting(&sim, sim.eye(slot), 0).unwrap().dist / 4.0;
        assert_eq!(look(&sim, 0.0), 0, "out of his bare sight");
        for _ in 0..(5.0 / TICK) as usize {
            sim.step_ai_zoom(slot, true);
            sim.tick(&[], TICK);
        }
        let zoom = sim.magnification(slot);
        assert!(zoom > 5.0, "the scope is up: {zoom}");
        assert_eq!(look(&sim, 0.0), 1, "seen through the scope");
        assert_eq!(look(&sim, 30.0), 0, "but only where it points");
        sim.sight *= 8.0;
        assert_eq!(look(&sim, 30.0), 0, "however near he is");
        for _ in 0..(5.0 / TICK) as usize {
            sim.step_ai_zoom(slot, false);
            sim.tick(&[], TICK);
        }
        assert_eq!(look(&sim, 30.0), 1, "the bare eye takes him in there");
    }

    /// The spread of a man standing still, tick by tick over two seconds from when `begin` is done to him
    fn spread_after(reopens: bool, begin: impl Fn(&mut Sim, usize)) -> Vec<f32> {
        let (mut sim, squad) = brain_room(1, 100.0, 50.0);
        // (by `spread_by_gait` a reload and a zoom start it afresh anyway)
        (sim.aim_reopens, sim.weapon_zooms, sim.spread_by_gait) = (reopens, true, false);
        let slot = squad.members()[0].slot;
        let psg1 = std::path::Path::new("data/kit/pw_psg1.wpn");
        if psg1.exists() {
            sim.arm(slot, &[(std::rc::Rc::new(crate::weapon::read(psg1).unwrap()), 2)]);
        }
        let still = vec![Input::default(); slot + 1];
        for _ in 0..(4.0 / TICK) as usize {
            sim.tick(&still, TICK);
        }
        begin(&mut sim, slot);
        (0..(2.0 / TICK) as usize).map(|_| { sim.tick(&still, TICK); sim.players[slot].aim.angle }).collect()
    }

    #[test]
    fn a_man_who_reloads_has_his_spread_wide_open_until_he_is_done() {
        let begin = |sim: &mut Sim, slot: usize| sim.players[slot].reload_until = Some(sim.time + 1.0);
        let during = |reopens: bool| spread_after(reopens, begin)[(0.9 / TICK) as usize];
        assert!(during(true) > during(false) * 5.0, "{} against {}", during(true), during(false));
        let after = spread_after(true, begin);
        assert!(after[(1.2 / TICK) as usize] < after[(0.9 / TICK) as usize], "and it closes from then on");
    }

    // Needs the game's data
    #[test]
    fn a_man_whose_scope_moves_has_his_spread_wide_open_until_it_is_still() {
        if !std::path::Path::new("data/kit/pw_psg1.wpn").exists() {
            eprintln!("SKIPPED: no game data in data/kit");
            return;
        }
        let begin = |sim: &mut Sim, slot: usize| sim.step_ai_zoom(slot, true);
        let (on, off) = (spread_after(true, begin), spread_after(false, begin));
        let soon = (0.2 / TICK) as usize;
        assert!(on[soon] > off[soon] * 5.0, "{} against {}", on[soon], off[soon]);
        assert!(on.last().unwrap() < &(on[soon] / 5.0), "and it closes once the scope is still: {:?}", on.last());
    }

    #[test]
    fn with_operative_sight_a_crouched_terrorist_is_seen_to_0_7_of_max_los() {
        use crate::mission::Stance::{Kneel, Stand};
        let (d, ..) = operative_look(true, 1000.0, Stand, 0.0);
        // Standing, he is seen to the mission's sight; crouched, to 0.7 of it
        assert_eq!(operative_look(true, d * 1.2, Stand, 0.0).1, 1);
        let (_, full, glimpse) = operative_look(true, d * 1.2, Kneel, 0.0);
        assert!(full == 0 && glimpse, "0.84 of the distance is short of him, but a glimpse");
        assert_eq!(operative_look(true, d * 1.6, Kneel, 0.0).1, 1);
        // The mission's sight is the reach: a standing one past it is only glimpsed, far past it not at all
        let (_, full, glimpse) = operative_look(true, d * 0.8, Stand, 0.0);
        assert!(full == 0 && glimpse);
        assert_eq!(operative_look(true, d * 0.5, Stand, 0.0), (d, 0, false));
        // Without the rule the old reach is 3500 whatever the mission says
        assert_eq!(operative_look(false, d * 0.5, Kneel, 0.0).1, 1);
    }

    #[test]
    fn with_operative_sight_the_team_sees_in_the_alert_cone_not_140_degrees() {
        use crate::mission::Stance::Stand;
        for turned in [100.0, -100.0] {
            // 100 degrees off where he looks: inside the old 140 a side, outside an alert cone
            assert_eq!(operative_look(false, 4000.0, Stand, turned).1, 1, "turned {turned}");
            assert_eq!(operative_look(true, 4000.0, Stand, turned).1, 0, "turned {turned}");
        }
        // Looking straight at him, or 40 degrees off either way, he is seen
        for turned in [0.0, 40.0, -40.0] {
            assert_eq!(operative_look(true, 4000.0, Stand, turned).1, 1, "turned {turned}");
        }
    }

    #[test]
    fn a_member_running_or_crouched_sees_less_or_more_far_with_operative_sight() {
        let (mut sim, squad) = brain_room(1, 100.0, 50.0);
        sim.operative_sight = true;
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        let slot = squad.members()[0].slot;
        let eye = sim.eye(slot);
        let d = sighting(&sim, eye, 0).unwrap().dist;
        sim.sight = d * 1.1;
        let facing = yaw_of(sub(sighting(&sim, eye, 0).unwrap().aim, eye));
        let look = |sim: &Sim| scan_by_alert(sim, slot, eye, (facing, 0.0), false, crate::mission::Alertness::Alert).0.len();
        assert_eq!(look(&sim), 1);
        // Running, 0.7 of the reach is short of him
        sim.players[slot].moved_speed = 1000.0;
        assert_eq!(look(&sim), 0);
        sim.players[slot].moved_speed = 0.0;
        // Crouched, he sees 1.2 times as far
        sim.sight = d * 0.9;
        assert_eq!(look(&sim), 0);
        sim.players[slot].player.crouched = true;
        assert_eq!(look(&sim), 1);
    }

    #[test]
    fn no_terrorist_or_teammate_aims_at_a_surrendered_terrorist() {
        let (mut sim, squad) = brain_room(1, 100.0, 50.0);
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 300.0]));
        let eye = sim.eye(squad.members()[0].slot);
        assert!(sighting(&sim, eye, 0).is_some());
        assert_eq!(scan(&sim, 0, eye, 0.0, true).len(), 1);
        // Given up, it is no one's target
        sim.npcs[0].mind.as_mut().unwrap().spent = Some(crate::sim::terrorist::Spent::Surrendered);
        assert!(sighting(&sim, eye, 0).is_none());
        assert!(scan(&sim, 0, eye, 0.0, true).is_empty());
        assert!(scan_with_reach(&sim, HUMAN, eye, 0.0, true, SIGHT).0.is_empty());
    }

    #[test]
    fn a_heard_shot_turns_a_member_but_does_not_make_it_fire() {
        let (mut sim, mut squad) = brain_room(1, 50.0, 50.0);
        let slot = squad.members()[0].slot;
        let feet = sim.players[slot].player.pos;
        let at = [feet[0] + 600.0, feet[1], feet[2]];
        let to = yaw_of(sub(at, feet));
        squad.members[0].gunner.face_now(to + 180.0, 0.0);
        squad.pending.push(Event::CharacterShot { npc: 0, start: at, end: feet });
        let mut shots = 0;
        let mut turned_at = None;
        for i in 0..(5.0 / TICK) as usize {
            let input = stand(&sim);
            shots += shots_between(&squad.tick(&mut sim, HUMAN, input), slot);
            if turned_at.is_none() && angle_between(squad.members()[0].gunner.facing().0, to).abs() < 20.0 {
                turned_at = Some(i as f32 * TICK);
            }
        }
        assert_eq!(shots, 0, "a sound makes no one fire");
        assert!(squad.watch.known.iter().any(|k| k.sign == crate::sim::terrorist::Sign::Quiet), "{:?}", squad.watch.known);
        assert_eq!(squad.watch.alert, crate::mission::Alertness::Ready);
        // Assault 50: the pause is 0.4 to 0.6 s
        let t = turned_at.expect("it turned to the sound");
        assert!((0.3..1.2).contains(&t), "turned after {t}");
    }

    #[test]
    fn with_original_hearing_the_team_forgets_after_15_seconds_and_looks_2_seconds() {
        use crate::sim::terrorist::{Known, Sign};
        // The look at a heard shot is the original's 2 seconds, then a 1 to 5 second pause (the
        // heard-look rule keeps them)
        assert_eq!((LOOK_LIFE, LOOK_REST), (2.0, (1.0, 5.0)));
        for rule in [false, true] {
            let (mut sim, mut squad) = brain_room(1, 50.0, 50.0);
            sim.original_hearing = rule;
            // A terrorist the team saw, far off and out of sight now
            squad.watch.known.push(Known::of(Sign::Seen, None, [0.0, 0.0, 9000.0], sim.time));
            let seen = |squad: &Squad| squad.watch.known.iter().any(|k| k.sign == Sign::Seen);
            run(&mut sim, &mut squad, 14.8, stand, |_, _| {});
            assert!(seen(&squad), "rule {rule}: forgotten before 15 s");
            run(&mut sim, &mut squad, 0.4, stand, |_, _| {});
            assert_eq!(seen(&squad), !rule, "rule {rule}: after 15 s");
            run(&mut sim, &mut squad, 25.0, stand, |_, _| {});
            assert!(!seen(&squad), "rule {rule}: after 40 s");
            // A heard sound is a faint slot either way: gone after 5 seconds
            let feet = sim.players[squad.members()[0].slot].player.pos;
            squad.hear(&sim, HUMAN, &[Event::CharacterShot { npc: 0, start: [feet[0] + 600.0, feet[1], feet[2]], end: feet }]);
            let quiet = |squad: &Squad| squad.watch.known.iter().any(|k| k.sign == Sign::Quiet);
            assert!(quiet(&squad), "rule {rule}: the sound is kept");
            run(&mut sim, &mut squad, 4.8, stand, |_, _| {});
            assert!(quiet(&squad), "rule {rule}: forgotten before 5 s");
            run(&mut sim, &mut squad, 0.4, stand, |_, _| {});
            assert!(!quiet(&squad), "rule {rule}: kept past 5 s");
        }
    }

    // On recon a man who carries a heartbeat sensor has it in hand, until his team may fire; a charge he was given to set stays out
    #[test]
    fn a_recon_teams_man_holds_his_heartbeat_sensor_until_weapons_are_free() {
        use crate::equipment::{ChargeKind, ItemKind, parse_item};
        use crate::plan::RoeMode;
        const SENSOR: &str = "ST_EQP_HBSENSOR\n\"HeartbeatSensor\"\nSpecial\n20\n\"a.rsb\"\n\"b.rsb\"\n\"original cross\"\n";
        const CHARGE: &str = "ST_EQP_BREACHING_CHARGE\n\"BreachingCharge\"\n\"Remote Charge\"\n30\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"breach_charge.qob\"\n\"Breaching Charge\"";
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        let slot = squad.members()[0].slot;
        sim.give_items(slot, &[SENSOR, CHARGE].map(|text| (std::rc::Rc::new(parse_item(text).unwrap()), 1)));
        let held = |sim: &Sim| sim.gadgets.loadout_of(slot).unwrap().kind();
        let run = |sim: &mut Sim, squad: &mut Squad| {
            for _ in 0..10 {
                let input = stand(sim);
                squad.tick(sim, HUMAN, input);
            }
        };
        run(&mut sim, &mut squad);
        assert_eq!(held(&sim), None, "a team that may fire has its guns out");
        squad.team.mode = RoeMode::Recon;
        // Falling or landing he takes nothing out
        sim.players[slot].plunge.landed = Some((sim.time, sim.time + 100.0));
        run(&mut sim, &mut squad);
        assert_eq!(held(&sim), None);
        sim.players[slot].plunge.landed = None;
        run(&mut sim, &mut squad);
        assert_eq!(held(&sim), Some(ItemKind::HeartbeatSensor));
        // Aimed at: the gun, and he shoots
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        let mut shots = 0;
        for _ in 0..(1.5 / TICK) as usize {
            sim.npcs[0].mind.as_mut().unwrap().target = Some(slot);
            let input = stand(&sim);
            shots += shots_between(&squad.tick(&mut sim, HUMAN, input), slot);
        }
        assert_eq!(held(&sim), None);
        assert!(shots > 0, "the gun is out and fires");
        // The window over, the sensor comes out again; in another mode it goes away
        sim.npcs.clear();
        for _ in 0..(11.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
        }
        assert_eq!(held(&sim), Some(ItemKind::HeartbeatSensor));
        squad.team.mode = RoeMode::SilentEngage;
        run(&mut sim, &mut squad);
        assert_eq!(held(&sim), None);
        // Another item in his hand is left there
        squad.team.mode = RoeMode::Recon;
        sim.gadgets.loadout(slot).select_kind(ItemKind::Charge(ChargeKind::Breaching));
        run(&mut sim, &mut squad);
        assert_eq!(held(&sim), Some(ItemKind::Charge(ChargeKind::Breaching)));
    }

    #[test]
    fn a_recon_team_holds_fire_until_a_terrorist_aims_at_it() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        squad.team.mode = crate::plan::RoeMode::Recon;
        let slot = squad.members()[0].slot;
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        // It sees the terrorist and holds fire
        let mut early = 0;
        for _ in 0..(3.0 / TICK) as usize {
            let input = stand(&sim);
            early += shots_between(&squad.tick(&mut sim, HUMAN, input), slot);
        }
        assert!(squad.members()[0].target().is_some(), "it holds the terrorist as its target");
        assert_eq!(early, 0, "recon holds fire");
        // The terrorist aims at it: weapons free, so it fires
        let mut aimed = 0;
        for _ in 0..(1.5 / TICK) as usize {
            sim.npcs[0].mind.as_mut().unwrap().target = Some(slot);
            let input = stand(&sim);
            aimed += shots_between(&squad.tick(&mut sim, HUMAN, input), slot);
        }
        assert!(aimed > 0, "it fires once aimed at");
        let freed = sim.time;
        // The window stays open ten seconds from the last time it was aimed at, then it holds again
        let (mut inside, mut after) = (0, 0);
        for _ in 0..(14.0 / TICK) as usize {
            let input = stand(&sim);
            let n = shots_between(&squad.tick(&mut sim, HUMAN, input), slot);
            if sim.time < freed + 9.5 {
                inside += n;
            } else if sim.time > freed + 10.5 {
                after += n;
            }
        }
        assert!(inside > 0, "it goes on firing in the window");
        assert_eq!(after, 0, "it holds fire again");
    }

    fn silent_guns(suppressed: &[bool]) -> Vec<(std::rc::Rc<crate::weapon::Weapon>, u32)> {
        let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
        suppressed.iter().map(|&quiet| {
            let mut w = crate::weapon::parse(text).unwrap();
            w.suppressed = quiet;
            (std::rc::Rc::new(w), 4)
        }).collect()
    }

    #[test]
    fn an_infiltrating_member_fires_only_with_a_suppressed_gun() {
        let shots = |guns: &[bool], mode: crate::plan::RoeMode| {
            let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
            squad.team.mode = mode;
            let slot = squad.members()[0].slot;
            sim.arm(slot, &silent_guns(guns));
            sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
            let mut shots = 0;
            for _ in 0..(5.0 / TICK) as usize {
                let input = stand(&sim);
                shots += shots_between(&squad.tick(&mut sim, HUMAN, input), slot);
            }
            (shots, sim.players[slot].arms.current)
        };
        use crate::plan::RoeMode;
        // Only a loud gun: it holds
        assert_eq!(shots(&[false], RoeMode::SilentEngage).0, 0);
        // A loud gun in hand and a suppressed one: it takes out the suppressed one and fires
        let (n, held) = shots(&[false, true], RoeMode::SilentEngage);
        assert!(n > 0 && held == 1, "{n} shots, gun {held}");
        // Assault fires with anything and does not change guns
        let (n, held) = shots(&[false, true], RoeMode::Engage);
        assert!(n > 0 && held == 0, "{n} shots, gun {held}");
    }

    // Back from a silent leg he takes his own gun again, if it has rounds in it and spare ones
    #[test]
    fn a_member_takes_his_first_gun_back_once_he_need_not_be_silent() {
        use crate::plan::RoeMode;
        let held = |mags: u32, sniper: bool| {
            let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
            squad.team.mode = RoeMode::SilentEngage;
            let slot = squad.members()[0].slot;
            let mut guns = silent_guns(&[false, true]);
            guns[0].1 = mags;
            if sniper {
                std::rc::Rc::get_mut(&mut guns[0].0).unwrap().hold = "sniper".into();
            }
            sim.arm(slot, &guns);
            let mut seen = Vec::new();
            for mode in [RoeMode::SilentEngage, RoeMode::Engage] {
                squad.team.mode = mode;
                for _ in 0..(3.0 / TICK) as usize {
                    let input = stand(&sim);
                    squad.tick(&mut sim, HUMAN, input);
                }
                seen.push(sim.players[slot].arms.current);
            }
            seen
        };
        assert_eq!(held(4, false), [1, 0]);
        assert_eq!(held(0, false), [1, 1], "no spare magazine for it");
        assert_eq!(held(4, true), [1, 1], "a sniper's rifle is for his post");
    }

    // With a sniper's rifle in the first place he carries the other gun but at his post, as long as it has spare rounds
    #[test]
    fn a_snipers_rifle_is_in_hand_at_his_post_only() {
        let (mut sim, squad) = brain_room(1, 100.0, 50.0);
        let slot = squad.members()[0].slot;
        let mut guns = silent_guns(&[false, true]);
        std::rc::Rc::get_mut(&mut guns[0].0).unwrap().hold = "sniper".into();
        sim.arm(slot, &guns);
        let p = &mut sim.players[slot];
        for silent in [false, true] {
            p.arms.current = 0;
            assert!(!other_gun_wanted(p, silent, true), "at his post it stays out, silent {silent}");
            assert!(other_gun_wanted(p, silent, false), "elsewhere it is put away, silent {silent}");
            p.arms.current = 1;
            assert!(other_gun_wanted(p, silent, true), "at his post it comes out, silent {silent}");
            assert!(!other_gun_wanted(p, silent, false), "elsewhere it stays away, silent {silent}");
        }
        p.arms.current = 0;
        p.arms.held[1].reserve = 0;
        assert!(!other_gun_wanted(p, false, false), "the other gun has no spare rounds: he keeps the rifle");
        (p.arms.current, p.reserve) = (1, 0);
        assert!(!other_gun_wanted(p, false, true), "nor does he change from a gun without spare rounds");
    }

    // In a fight with an empty gun: the other one if it is loaded, else he reloads. A sniper at his post reloads
    #[test]
    fn a_member_with_an_empty_gun_in_a_fight_takes_the_other_or_reloads() {
        let does = |current: usize, other_loaded: bool, sniper: bool, sniping: bool| {
            let (mut sim, squad) = brain_room(1, 100.0, 50.0);
            let slot = squad.members()[0].slot;
            let mut guns = silent_guns(&[false, false]);
            if sniper {
                std::rc::Rc::get_mut(&mut guns[0].0).unwrap().hold = "sniper".into();
            }
            sim.arm(slot, &guns);
            let arms = &mut sim.players[slot].arms;
            arms.current = current;
            arms.held[1 - current].ammo = if other_loaded { 5 } else { 0 };
            sim.players[slot].ammo = 0;
            assert!(sim.players[slot].reserve > 0);
            let mut input = Input::default();
            reload_original(&sim, slot, true, sniping, &mut input);
            (input.gun, input.reload)
        };
        assert_eq!(does(0, true, false, false), (true, false));
        assert_eq!(does(0, false, false, false), (false, true));
        assert_eq!(does(0, true, true, true), (false, true), "a sniper at his post");
        assert_eq!(does(1, true, false, false), (true, false));
        assert_eq!(does(1, true, true, false), (false, true), "the rifle is for his post");
    }

    // Halfway up a stair with the man in front in plain view at its top he walks to him: the stair is no wall. The route's own map
    // sent him over the stair's open side, to the ground below, and there he stayed
    #[test]
    fn a_follower_on_a_stair_walks_straight_to_the_man_he_sees_at_its_top() {
        let at = [34780.008, 32767.0, 43616.668];
        let Some(mut sim) = bare_level("bt07", at) else { return };
        sim.players[HUMAN].player.pos = at;
        sim.players[HUMAN].player.on_ground = true;
        let feet = [34798.89, 32703.156, 43842.734];
        assert_eq!(team::leg_way(&sim, feet, at), Some(false), "the place this was seen at");
        assert!(!direct_clear_within(&sim, feet, at, f32::INFINITY));
        let mut st = follow::State::default();
        st.following = Some(HUMAN);
        let step = follow::step(&mut st, &fctx(&sim, feet));
        assert!(matches!(step, follow::Step::Walk { .. }), "{step:?}");
    }

    /// A lone member of the original's rules with two guns, the second in hand and empty, before a terrorist who never falls:
    /// which gun he has out 16 s later, what is in it, and how often he fired in the last half of it
    fn after_running_empty(mode: crate::plan::RoeMode, quiet: &[bool], first_ammo: u32, spares: [u32; 2]) -> (usize, u32, usize) {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        squad.team.mode = mode;
        let slot = squad.members()[0].slot;
        sim.arm(slot, &silent_guns(quiet));
        let p = &mut sim.players[slot];
        p.switch_gun(0.0, false);
        assert_eq!(p.arms.current, 1);
        (p.arms.held[0].ammo, p.arms.held[0].reserve) = (first_ammo, spares[0]);
        (p.ammo, p.reserve) = (0, spares[1]);
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        let mut shots = 0;
        for k in 0..(16.0 / TICK) as usize {
            let input = stand(&sim);
            let fired = shots_between(&squad.tick(&mut sim, HUMAN, input), slot);
            shots += if k as f32 * TICK > 8.0 { fired } else { 0 };
        }
        (sim.players[slot].arms.current, sim.players[slot].ammo, shots)
    }

    // With his silenced pistol empty, his loud rifle loaded and silence ordered, he took out the rifle and put it away again
    // for good, and neither fired nor reloaded
    #[test]
    fn a_man_ordered_to_be_silent_reloads_his_empty_silenced_gun_though_the_loud_one_is_loaded() {
        let (current, _, shots) = after_running_empty(crate::plan::RoeMode::SilentEngage, &[false, true], 27, [90, 90]);
        assert!(shots > 0, "he never fires again, gun {current} in hand");
        assert_eq!(current, 1, "with the silenced gun");
    }

    // With no round and no spare left for the gun in hand he takes the other one, empty too but with spares, and reloads it
    #[test]
    fn a_man_whose_gun_is_spent_takes_the_empty_one_that_has_spares_and_reloads_it() {
        let (current, _, shots) = after_running_empty(crate::plan::RoeMode::Engage, &[false, false], 0, [90, 0]);
        assert_eq!(current, 0);
        assert!(shots > 0, "he never fires again");
    }

    #[test]
    fn with_the_brain_off_members_fire_in_bursts_as_before() {
        let (mut sim, mut squad) = room(1);
        assert!(!sim.original_brain);
        let slot = squad.members()[0].slot;
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        sim.npcs[0].health.hp = 1.0e6;
        let mut times: Vec<f32> = Vec::new();
        for _ in 0..(8.0 / TICK) as usize {
            let input = stand(&sim);
            if shot_by(&squad.tick(&mut sim, HUMAN, input), slot) {
                times.push(sim.time);
            }
        }
        let rests = times.windows(2).filter(|w| w[1] - w[0] >= BURST_REST - 0.05).count();
        assert!(rests >= 2, "it rests between bursts: {times:?}");
    }

    #[test]
    fn a_member_does_not_target_or_fire_at_a_terrorist_behind_a_wall() {
        let (mut sim, mut squad) = room(1);
        let slot = squad.members()[0].slot;
        // Just beyond the room's far wall
        let far = -crate::demo::player_spawns(1)[0][2] + 150.0;
        sim.npcs.push(terrorist_at([0.0, 0.0, far + 300.0]));
        let spot = sim.players[slot].player.pos;
        sim.players[slot].player = Player::new([0.0, 0.0, spot[2]]);
        let mut shots = 0;
        for _ in 0..(4.0 / TICK) as usize {
            let input = stand(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            shots += events.iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).count();
        }
        assert_eq!(squad.members()[0].target(), None);
        assert_eq!(shots, 0, "no rounds into the wall");
    }

    /// For each door of rm05, a spot a step to either side of it
    fn door_sides(sim: &Sim) -> Vec<(V3, V3)> {
        sim.doors.iter().filter_map(|d| {
            let c = d.place(d.center_local, 0.0);
            let side = d.axes.iter().find(|a| a[1].abs() < 0.3 && a[0].hypot(a[2]) > 0.9)?;
            Some(([c[0] + side[0] * 150.0, c[1], c[2] + side[2] * 150.0], [c[0] - side[0] * 150.0, c[1], c[2] - side[2] * 150.0]))
        }).collect()
    }

    #[test]
    fn on_rm05_a_member_does_not_see_a_terrorist_through_a_closed_door() {
        let Some((mut sim, _)) = rm05() else { return };
        let mut closed = 0;
        for (a, b) in door_sides(&sim) {
            // A door a shot cannot go through
            if sim.shot_reach(a, b) >= dist3(a, b) - 30.0 {
                continue;
            }
            closed += 1;
            sim.npcs.clear();
            let mut npc = terrorist_at([b[0], b[1] - 120.0, b[2]]);
            npc.floor = b[1] - 120.0;
            sim.npcs.push(npc);
            assert!(scan(&sim, 0, a, 0.0, true).is_empty(), "a member at {a:?} sees a terrorist at {b:?} through a closed door");
        }
        assert!(closed > 0, "some door is shut to bullets");
    }

    /// A case on cl01: the player outside, one terrorist left, 2200 units off inside the
    /// building with no clear line, and the team firing through its walls
    #[test]
    fn on_cl01_the_team_neither_targets_nor_fires_at_a_terrorist_inside_the_building() {
        let Some((mut sim, _)) = level("cl01") else { return };
        let feet = [23960.7, 32667.7, 34245.4];
        sim.players[HUMAN].player = Player::new(feet);
        let mut squad = Squad::new(None);
        sim.npcs.retain(|n| n.mind.is_none());
        let mut npc = terrorist_at([25646.0, 33677.0, 33314.0]);
        npc.floor = 33677.0;
        sim.npcs.push(npc);
        let near: Vec<V3> = (1..=6).map(|k| [feet[0] - 40.0 * k as f32, feet[1], feet[2] - 20.0 * k as f32]).collect();
        assert!(!squad.enlist_at(&mut sim, HUMAN, &near, 3).is_empty());
        let aim = [25646.0, 33677.0 + 65.0, 33314.0];
        for m in squad.members() {
            let eye = sim.eye(m.slot);
            assert!(sim.shot_reach(eye, aim) < dist3(eye, aim) - 30.0, "a bullet would reach him");
        }
        let mut shots = 0;
        let mut targeted = false;
        for _ in 0..(20.0 / TICK) as usize {
            let input = stand(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            shots += events.iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player != HUMAN)).count();
            targeted |= squad.members().iter().any(|m| m.target().is_some());
        }
        assert!(!targeted, "a member took him for a target");
        assert_eq!(shots, 0, "rounds fired through the building");
    }

    /// A terrorist's bullet stops at the walls a player's does: on rm05 one fired from here at a
    /// player 430 units away through a wall of room 100, which it used to miss
    #[test]
    fn on_rm05_a_terrorists_bullet_does_not_hit_a_player_through_a_wall() {
        let Some((mut sim, _)) = level("rm05") else { return };
        sim.god = false;
        sim.npcs.retain(|n| n.mind.is_none());
        let eye = [37717.0, 33272.0, 35995.0];
        let mut npc = terrorist_at([eye[0], eye[1] - sim.world.params().eye_height, eye[2]]);
        npc.floor = eye[1] - sim.world.params().eye_height;
        sim.npcs.push(npc);
        let feet = [37417.0, 33109.0, 35695.0];
        sim.players[HUMAN].player = Player::new(feet);
        sim.players[HUMAN].current_room = sim.level.rooms().locate([feet[0], feet[1] + 50.0, feet[2]], None);
        let mut walled = 0;
        for up in [0.3, 0.65] {
            let aim = [feet[0], feet[1] + up * sim.world.params().body_height(false), feet[2]];
            let d = dist3(eye, aim);
            if sim.shot_reach(eye, aim) >= d - 60.0 {
                continue;
            }
            walled += 1;
            let dir = sub(aim, eye).map(|c| c / d);
            sim.players[HUMAN].hp = 100.0;
            sim.bullet(eye, dir, crate::sim::Shooter::Character(sim.npcs.len() - 1), &mut Vec::new());
            assert_eq!(sim.players[HUMAN].hp, 100.0, "hit through the wall at {up} of the height");
        }
        assert!(walled > 0, "a wall between them");
    }

    #[test]
    fn a_member_holds_its_fire_with_a_friend_in_the_line() {
        let (mut sim, _) = room(1);
        let me = 1;
        let eye = sim.eye(me);
        let aim = [eye[0], 120.0, eye[2] + 600.0];
        sim.players[HUMAN].player = Player::new([eye[0], 0.0, eye[2] + 300.0]);
        assert!(friend_blocking(&sim, me, eye, aim).is_some());
        sim.players[HUMAN].player = Player::new([eye[0] + 200.0, 0.0, eye[2] + 300.0]);
        assert!(!friend_blocking(&sim, me, eye, aim).is_some());
        // Which side the friend is on, for the shooter to step the other way
        sim.players[HUMAN].player = Player::new([eye[0] - 20.0, 0.0, eye[2] + 300.0]);
        assert!(friend_blocking(&sim, me, eye, aim).is_some_and(|side| side > 0.0), "on the left");
        sim.players[HUMAN].player = Player::new([eye[0] + 20.0, 0.0, eye[2] + 300.0]);
        assert!(friend_blocking(&sim, me, eye, aim).is_some_and(|side| side < 0.0), "on the right");
        // Past the target is no friend in the way
        sim.players[HUMAN].player = Player::new([eye[0], 0.0, eye[2] + 700.0]);
        assert!(!friend_blocking(&sim, me, eye, aim).is_some());
    }

    // Between two friends near his line he stepped from the one to the other and back for good, and never fired (Razor Ice)
    #[test]
    fn a_member_between_two_friends_steps_past_one_of_them() {
        let friends = [-44.0f32, 35.0];
        let blocked = |x: f32| friends.iter().map(|f| x - f).find(|d| d.abs() < FRIEND_RADIUS);
        let step = |wall: f32| {
            let (mut x, mut aside, mut now) = (0.0f32, None, 0.0f32);
            while let Some(side) = keep_aside(&mut aside, blocked(x), [x, 0.0, 0.0], now) {
                x = (x + side.signum() * 2.0).min(wall);
                now += TICK;
                assert!(now < 10.0, "still between them, at {x}");
            }
            x
        };
        assert!(step(1000.0) >= 80.0, "past the second");
        // With a wall beyond the second he turns, and goes by the first
        assert!(step(60.0) <= -89.0, "the other way");
    }

    #[test]
    fn a_member_with_the_player_in_its_line_steps_aside_and_then_fires() {
        let (mut sim, mut squad) = room(1);
        let member = squad.members()[0].slot;
        sim.players[member].player = Player::new([0.0, 0.0, -200.0]);
        sim.players[HUMAN].player = Player::new([0.0, 0.0, -100.0]);
        squad.members[0].gunner.face_now(0.0, 0.0);
        sim.npcs.push(terrorist_at([0.0, 0.0, 400.0]));
        let (mut first_shot, mut sidestep) = (None, 0.0f32);
        for _ in 0..(5.0 / TICK) as usize {
            let input = stand(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            sidestep = sidestep.max(sim.players[member].player.pos[0].abs());
            if first_shot.is_none() && events.iter().any(|e| matches!(e, Event::Shot { player, .. } if *player == member)) {
                first_shot = Some(sim.time);
            }
        }
        assert!(sidestep > 40.0, "it moved only {sidestep} to the side");
        assert!(first_shot.is_some(), "it never fired");
        // And it did not fire through the player
        assert!(first_shot.unwrap() > 0.3);
    }

    #[test]
    fn members_crouch_when_the_one_they_follow_has_stood_still_and_stand_when_it_moves() {
        let (mut sim, mut squad) = room(2);
        run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
        assert!(squad.members().iter().all(|m| !sim.players[m.slot].player.crouched));
        run(&mut sim, &mut squad, 6.0, stand, |_, _| {});
        assert!(squad.members().iter().all(|m| sim.players[m.slot].player.crouched), "after 9 s still");
        run(&mut sim, &mut squad, 2.0, lap(&[[300.0, 0.0, 300.0]]), |_, _| {});
        assert!(squad.members().iter().all(|m| !sim.players[m.slot].player.crouched), "on the move");
    }

    #[test]
    fn the_member_nearest_a_shot_it_hears_turns_toward_it() {
        let (mut sim, mut squad) = room(2);
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        let at = [450.0, 0.0, 100.0];
        let shot = Event::CharacterShot { npc: 0, start: at, end: at };
        squad.hear(&sim, HUMAN, &[shot]);
        let near = squad.members().iter().min_by(|a, b| flat(sim.players[a.slot].player.pos, at).total_cmp(&flat(sim.players[b.slot].player.pos, at))).unwrap().slot;
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        let m = squad.members().iter().find(|m| m.slot == near).unwrap();
        let want = yaw_of(sub(at, sim.players[near].player.pos));
        assert!(angle_between(m.gunner.facing().0, want).abs() < 10.0, "faces {} not {want}", m.gunner.facing().0);
    }

    /// A point `d` from `from`, `off` degrees to the side of the way `yaw` faces
    fn point_at(from: V3, yaw: f32, off: f32, d: f32) -> V3 {
        let w = horizontal(yaw + off);
        [from[0] + w[0] * d, from[1], from[2] + w[2] * d]
    }

    fn gunfire(at: V3) -> Event {
        Event::CharacterShot { npc: 0, start: at, end: at }
    }

    #[test]
    fn every_member_that_hears_a_shot_behind_it_looks_after_its_pause_not_only_the_nearest() {
        let (mut sim, mut squad) = room(3);
        sim.heard_look = true;
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        let at = point_at(sim.players[HUMAN].player.pos, squad.members()[0].gunner.facing().0, 180.0, 500.0);
        let behind: Vec<usize> = (0..3).filter(|&k| {
            let m = &squad.members()[k];
            angle_between(m.gunner.facing().0, yaw_of(sub(at, sim.eye(m.slot)))).abs() > FIELD
        }).collect();
        assert!(behind.len() >= 2, "the shot is behind {behind:?}");
        squad.hear(&sim, HUMAN, &[gunfire(at)]);
        for &k in &behind {
            let m = &squad.members()[k];
            let l = m.look.expect("a look");
            // A pause from its lack of Assault (50 here): 0.4 to 0.6 s
            assert!((0.39..=0.61).contains(&(l.turn_from - sim.time)), "pause {}", l.turn_from - sim.time);
            assert!((l.until - sim.time - 2.0 - (l.turn_from - sim.time)).abs() < 0.01, "it lasts 2 s from the shot, plus the pause");
        }
        // In the pause it keeps its yaw; after it, it faces the shot
        let before: Vec<f32> = behind.iter().map(|&k| squad.members()[k].gunner.facing().0).collect();
        run(&mut sim, &mut squad, 0.2, stand, |_, _| {});
        for (i, &k) in behind.iter().enumerate() {
            assert!(angle_between(squad.members()[k].gunner.facing().0, before[i]).abs() < 5.0, "it turned in the pause");
        }
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        for &k in &behind {
            let m = &squad.members()[k];
            let want = yaw_of(sub(at, sim.players[m.slot].player.pos));
            assert!(angle_between(m.gunner.facing().0, want).abs() < 15.0, "faces {} not {want}", m.gunner.facing().0);
        }
    }

    #[test]
    fn no_member_looks_at_a_shot_already_inside_its_view() {
        let (mut sim, mut squad) = room(2);
        sim.heard_look = true;
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        for k in 0..2 {
            let m = &squad.members()[k];
            let ahead = point_at(sim.eye(m.slot), m.gunner.facing().0, 0.0, 400.0);
            squad.hear(&sim, HUMAN, &[gunfire(ahead)]);
        }
        assert!(squad.members().iter().all(|m| m.look.is_none()));
    }

    #[test]
    fn a_member_looks_at_most_once_in_a_second_whatever_it_hears() {
        let (mut sim, mut squad) = room(1);
        sim.heard_look = true;
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        let mut starts: Vec<f32> = Vec::new();
        let mut last = None;
        for _ in 0..(14.0 / TICK) as usize {
            // A shot behind it, whichever way it faces now, every tick
            let m = &squad.members()[0];
            let at = point_at(sim.eye(m.slot), m.gunner.facing().0, 180.0, 500.0);
            squad.hear(&sim, HUMAN, &[gunfire(at)]);
            let look = squad.members()[0].look;
            if look.is_some() && look != last {
                starts.push(sim.time);
            }
            last = look;
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
        }
        assert!(starts.len() >= 2, "it looked {} times", starts.len());
        for w in starts.windows(2) {
            assert!(w[1] - w[0] >= 1.0 + LOOK_LIFE, "looks {:.2} s apart", w[1] - w[0]);
        }
    }

    #[test]
    fn before_the_heard_look_rule_only_the_nearest_member_turns_and_at_once() {
        let (mut sim, mut squad) = room(2);
        assert!(!sim.heard_look);
        run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
        let at = [450.0, 0.0, 100.0];
        squad.hear(&sim, HUMAN, &[gunfire(at)]);
        assert!(squad.members().iter().all(|m| m.look.is_none()));
        assert_eq!(squad.members().iter().filter(|m| m.listen.is_some()).count(), 1);
    }

    #[test]
    fn a_waiting_member_keeps_its_yaw_unless_the_arcs_setting_is_on() {
        let waiting = |arcs: bool| {
            let (mut sim, mut squad) = room(3);
            sim.heard_look = true;
            squad.wait_arcs = arcs;
            run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
            let at: Vec<f32> = squad.members().iter().map(|m| m.gunner.facing().0).collect();
            run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
            squad.members().iter().zip(at).map(|(m, y)| angle_between(m.gunner.facing().0, y).abs()).fold(0.0, f32::max)
        };
        assert!(!Squad::new(None).wait_arcs, "the default is the original's");
        assert!(waiting(false) < 5.0, "it turned {}", waiting(false));
        // Before the rule the arcs were always there
        let (mut sim, squad) = room(3);
        let feet = sim.players[squad.members()[1].slot].player.pos;
        assert_eq!(wait_yaw(&sim, false, feet, 1, 30.0, 77.0), arc_yaw(&sim, feet, 1, 30.0));
        sim.heard_look = true;
        assert_eq!(wait_yaw(&sim, false, feet, 1, 30.0, 77.0), 77.0);
        assert_eq!(wait_yaw(&sim, true, feet, 1, 30.0, 77.0), arc_yaw(&sim, feet, 1, 30.0));
    }

    #[test]
    fn a_squad_asks_the_console_for_no_more_than_its_commands() {
        for c in [Command::Hold, Command::Regroup, Command::Go] {
            assert_eq!(Command::from_name(c.line().strip_prefix("squad ").unwrap()), Some(c));
        }
        assert_eq!(Command::from_name("GO"), Some(Command::Go));
        assert_eq!(Command::from_name("dance"), None);
    }

    /// rm05 with its terrorists cleared and the player at its first spawn, if the data is here
    fn rm05() -> Option<(Sim, Vec<V3>)> {
        level("rm05")
    }

    // BT03 (owner's run 2026-12-14): standing at the end of the dining room, by its rail, a
    // terrorist 1478 units ahead in the window bay was shot at again and again and never hit
    #[test]
    fn a_shot_down_bt03s_dining_room_reaches_the_terrorist_in_the_window_bay() {
        let Some((mut sim, _)) = level("BT03") else { return };
        sim.portal_lines = true;
        sim.eye_rooms = true;
        sim.load_ladder_walls();
        // The hit is told by the flinch, which a bullet that neither stuns nor wounds does not give under this rule
        sim.bullet_stun = false;
        let feet = [30513.0, 32787.0, 30046.0];
        sim.players[HUMAN].player = Player::new(feet);
        let Some(i) = sim.npcs.iter().position(|n| !n.health.is_dead()) else { return };
        let at = [30553.0, 32787.0, 28568.0];
        sim.npcs[i].pos = at;
        sim.npcs[i].floor = at[1];
        let eye = [30569.0, 32925.0, 30046.0];
        let dir = { let d: [f32; 3] = [-0.012, -0.014, -1.0]; let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt(); d.map(|v| v / l) };
        let start = sim.portal_start(crate::sim::Shooter::Player(HUMAN), eye);
        let crossed = start.map(|r| sim.flight(eye, dir, &sim.shot_start_rooms(crate::sim::Shooter::Player(HUMAN), r, eye))).unwrap_or_default();
        let his = sim.line_rooms([at[0], at[1], at[2]], None);
        eprintln!("start {start:?} crossed {crossed:?} his rooms {his:?}");
        let mut ev = Vec::new();
        let before = sim.npcs[i].health.clone();
        sim.bullet(eye, dir, crate::sim::Shooter::Player(HUMAN), &mut ev);
        assert_ne!(format!("{:?}", sim.npcs[i].health), format!("{before:?}"), "the bullet reaches him");
    }

    /// A level's map file: named as the level, or (bt02) in lower case
    pub(super) fn map_file(name: &str) -> String {
        let same = format!("data/map/{name}/{name}.map");
        if Path::new(&same).exists() { same } else { format!("data/map/{name}/{}.map", name.to_lowercase()) }
    }

    /// A level with its mission's terrorists and the player at its first spawn, if the data is here
    pub(super) fn level(name: &str) -> Option<(Sim, Vec<V3>)> {
        let map = &map_file(name);
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if !Path::new(map).exists() || !Path::new(model).exists() {
            return None;
        }
        let mission = crate::mission::find(Path::new(map), crate::mission::Difficulty::Medium)?;
        let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: Some(mission.display().to_string()), respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).ok()?;
        sim.god = true;
        // As `room`: not held to the pace of the team's slowest man
        sim.team_pace = false;
        let spawns = crate::levels::find_mission_spawns(Path::new(map));
        let p = *spawns.first()?;
        let floor = sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
        assert_eq!(sim.add_player([p[0], floor, p[2]]), Some(HUMAN));
        Some((sim, spawns))
    }

    /// A level with its walking map and no mission, the player at `at`, if the data is here
    fn bare_level(name: &str, at: V3) -> Option<Sim> {
        let map = &map_file(name);
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if !Path::new(map).exists() || !Path::new(model).exists() {
            return None;
        }
        let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).expect("the level loads");
        sim.god = true;
        let read = crate::map::read(Path::new(map)).unwrap();
        sim.sht = Some(crate::sht::read_with_planes(Path::new(map), &read).unwrap());
        assert_eq!(sim.add_player(at), Some(HUMAN));
        Some(sim)
    }

    /// What keeps `eye` from seeing the point `to`, or "clear": the first faces a shot would meet on the way (their
    /// picture, how far along, and what kind of face), whether the sight walk stops it too, smoke and vehicles
    fn what_stops(sim: &Sim, eye: V3, to: V3) -> String {
        if sim.sees_clear(eye, to) {
            return "clear".to_string();
        }
        let length = dist3(eye, to);
        let dir = [0, 1, 2].map(|k| (to[k] - eye[k]) / length);
        let picture = |m: Option<usize>| m.and_then(|m| sim.level.picture(m)).unwrap_or("-").to_string();
        let mut out = Vec::new();
        let mut gone = 0.0;
        for _ in 0..3 {
            let from = [0, 1, 2].map(|k| eye[k] + dir[k] * gone);
            let Some(hit) = sim.world.shot_hit(from, dir, length - gone - 1.0) else { break };
            out.push(format!("shot: {} at {:.0} (room {:?} door {:?} pane {:?} object {})", picture(hit.material), gone + hit.dist, hit.room, hit.door, hit.pane, hit.object));
            gone += hit.dist + 1.0;
            if gone >= length - 1.0 {
                break;
            }
        }
        let params = sim.world.params();
        let mine = sim.line_rooms([eye[0], eye[1] - params.eye_height, eye[2]], None);
        let theirs = sim.line_rooms([to[0], to[1] - 0.65 * params.body_height(false), to[2]], None);
        if !sim.sight_clear(eye, &mine, to, &theirs) {
            let mut rooms = [mine, theirs].concat();
            rooms.extend(sim.rooms_crossing(eye, to));
            match sim.world.sight_hit_in(eye, dir, length, &rooms) {
                Some(hit) => out.push(format!("sight: {} at {:.0}", picture(hit.material), hit.dist)),
                None => out.push("sight: the walk from room to room".to_string()),
            }
        }
        if let Some(d) = sim.smoke_between(eye, to) {
            out.push(format!("smoke at {d:.0}"));
        }
        if let Some(d) = sim.vehicle_hides(eye, to) {
            out.push(format!("vehicle at {d:.0}"));
        }
        out.join(", ")
    }

    /// Proof by hand (--ignored, game data): what of a man each of a set of places sees, on the level's own geometry,
    /// and what stops each line that is not clear. `RR_RAY_MAP` is the level's file, `RR_RAY_MAN` the man's feet as
    /// `x,y,z`, `RR_RAY_FROM` the viewers' feet split by `;`, each its name, an at sign, the seconds, a colon and `x,y,z`, `RR_RAY_EYE` more eyes as
    /// `name:x,y,z`, `RR_RAY_CAM` the over-the-shoulder camera's `back,up,side`. Every man stands.
    #[test]
    #[ignore]
    fn which_parts_of_a_man_each_place_sees() {
        let env = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("set {name}"));
        let point = |text: &str| -> V3 {
            let v: Vec<f32> = text.split(',').map(|n| n.trim().parse().expect("a number")).collect();
            [v[0], v[1], v[2]]
        };
        let named = |text: String| -> Vec<(String, V3)> {
            let each = text.split(';').filter(|f| !f.trim().is_empty());
            each.map(|f| f.split_once(':').map(|(name, at)| (name.to_string(), point(at))).expect("name:x,y,z")).collect()
        };
        let map = env("RR_RAY_MAP");
        let setup = crate::net::proto::Setup { map: map.clone(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).expect("the level loads");
        let read = crate::map::read(Path::new(&map)).unwrap();
        sim.sht = Some(crate::sht::read_with_planes(Path::new(&map), &read).unwrap());
        let man = point(&env("RR_RAY_MAN"));
        let params = sim.world.params();
        let height = params.body_height(false);
        let part = |share: f32| [man[0], man[1] + share * height, man[2]];
        let parts = [("chest", 0.65), ("head", HEAD_AT), ("low", 0.3), ("top", 1.0)];
        // Every part, and the head's height a little to each side of the line: a head shows at an edge before its middle does
        let report = |name: &str, eye: V3| {
            println!("{name} eye {:.0},{:.0},{:.0}, {:.0} away", eye[0], eye[1], eye[2], dist3(eye, man));
            for (label, share) in parts {
                println!("    {label}: {}", what_stops(&sim, eye, part(share)));
            }
            let (dx, dz) = (man[0] - eye[0], man[2] - eye[2]);
            let flat = (dx * dx + dz * dz).sqrt().max(1.0);
            for (label, off) in [("head, one side", 20.0), ("head, other side", -20.0)] {
                let to = part(HEAD_AT);
                println!("    {label}: {}", what_stops(&sim, eye, [to[0] - dz / flat * off, to[1], to[2] + dx / flat * off]));
            }
        };
        let eye_of = |feet: V3| [feet[0], feet[1] + params.eye(false), feet[2]];
        let from = named(env("RR_RAY_FROM"));
        let cam = point(&env("RR_RAY_CAM"));
        let tuning = crate::cam3p::Params { back: cam[0], up: cam[1], side: cam[2] };
        let who = |name: &str| name.split('@').next().unwrap_or(name).to_string();
        let time = |name: &str| name.split('@').nth(1).and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
        for (i, (name, feet)) in from.iter().enumerate() {
            let eye = eye_of(*feet);
            report(name, eye);
            // What a watcher of this man saw from behind him: looking the way he walks, and turned to the man
            let next = from[i + 1..].iter().find(|(n, p)| who(n) == who(name) && dist3(*p, *feet) > 1.0);
            let last = from[..i].iter().rev().find(|(n, p)| who(n) == who(name) && dist3(*p, *feet) > 1.0);
            let walk = next.map(|(_, p)| [p[0] - feet[0], p[2] - feet[2]]).or(last.map(|(_, p)| [feet[0] - p[0], feet[2] - p[2]]));
            let looks = [("walking", walk), ("turned to him", Some([man[0] - feet[0], man[2] - feet[2]]))];
            for (label, way) in looks {
                let Some([dx, dz]) = way else { continue };
                for (side, shoulder) in [("right", 1.0), ("left", -1.0)] {
                    let state = crate::cam3p::State { shoulder, ..crate::cam3p::State::new() };
                    let pose = crate::cam3p::place(&sim, eye, (-dx).atan2(dz).to_degrees(), 0.0, (0.0, 0.0), &tuning, &state, 0.0).0;
                    report(&format!("{name} camera over the {side} shoulder, {label}"), pose.eye);
                }
            }
        }
        for (name, eye) in named(env("RR_RAY_EYE")) {
            report(&name, eye);
        }
        // Between the logged places, a tenth of a second at a time: when each height of him first showed to each man
        for (i, (name, feet)) in from.iter().enumerate() {
            if from[..i].iter().any(|(n, _)| who(n) == who(name)) {
                continue;
            }
            let way: Vec<(f32, V3)> = from.iter().filter(|(n, _)| who(n) == who(name)).map(|(n, p)| (time(n), *p)).collect();
            for share in [0.65, 0.86, 0.87, 0.88, 0.89, 0.9, HEAD_AT, 1.0] {
                let first = way.windows(2).find_map(|w| {
                    (0..10).map(|k| k as f32 / 10.0).find_map(|f| {
                        let at = [0, 1, 2].map(|k| w[0].1[k] + (w[1].1[k] - w[0].1[k]) * f);
                        sim.sees_clear(eye_of(at), part(share)).then(|| (w[0].0 + (w[1].0 - w[0].0) * f, dist3(eye_of(at), man)))
                    })
                });
                println!("{} first sees {share} of his height: {first:?} (seconds, units)", who(name));
            }
        }
    }

    /// Audit (by hand, --ignored, game data): from each level's mission spawns, how much of the
    /// path grid a route reaches; a spawn whose reach is a small island is printed
    #[test]
    #[ignore]
    fn audit_spawn_islands_on_every_level() {
        let mut islands = 0;
        let mut seen = 0;
        for (_, _, map) in crate::levels::list_levels() {
            let name = map.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let Some((sim, spawns)) = level(&name) else { continue };
            seen += 1;
            let nav = Navigation::for_squad_from(&sim, &map.display().to_string(), &spawns);
            let total = nav.grid.len().max(1);
            for (k, &s) in spawns.iter().enumerate() {
                let feet = [s[0], sim.world.ground_at(s[0], s[2], s[1] + 100.0).unwrap_or(s[1]), s[2]];
                let rooms = sim.standing_rooms(feet, None).0;
                let reach = nav.grid.distances(&sim.world, feet, &rooms, &[]).iter().filter(|d| d.is_finite()).count();
                if reach * 10 < total {
                    islands += 1;
                    eprintln!("AUDIT island {name} spawn {k} at {:?} rooms {rooms:?} reaches {reach} of {total} places", feet.map(|v| v.round()));
                }
            }
        }
        eprintln!("AUDIT islands: {islands} spawns on {seen} levels");
    }

    #[test]
    fn on_rm05_three_members_follow_a_player_through_the_level_and_none_stays_stuck() {
        rm05_follow(false);
    }

    #[test]
    fn with_the_original_ai_on_rm05_three_members_follow_a_player_through_the_level_and_none_stays_stuck() {
        // Over eight ways through the level, since one way alone says little: the share of the time a member is far
        // behind goes from a tenth to over a quarter from way to way. With the rules a game has now: his arm works a
        // door before it opens, and a follower of a running man runs
        let far: Vec<f32> = std::thread::scope(|s| {
            let ways: Vec<_> = (3..11).map(|way| s.spawn(move || rm05_way(true, way, true))).collect();
            ways.into_iter().filter_map(|w| w.join().unwrap()).collect()
        });
        if far.is_empty() { return }
        let mean = far.iter().sum::<f32>() / far.len() as f32;
        assert!(mean < 0.25, "{:.1}% of the time with a member over 800 behind: {far:?}", mean * 100.0);
    }

    // Each of Castle's doors, both ways: a man of the team goes through it after his player, and is left on neither side
    // of its leaf
    #[test]
    fn a_man_of_the_team_follows_his_player_through_castles_doors() {
        let Some(install) = std::env::var_os("RR_LATER_GAME").map(std::path::PathBuf::from) else {
            eprintln!("SKIPPED: no RR_LATER_GAME install");
            return;
        };
        let map = std::path::Path::new("Mods/Origmiss/Map/MP06_Castle/mp_castle.map");
        if !install.join(map).is_file() {
            eprintln!("SKIPPED: no {}", map.display());
            return;
        }
        let level: std::rc::Rc<dyn crate::level::Level> = std::rc::Rc::new(crate::rse::level::LaterLevel::open(&install, map).unwrap());
        let mut failed = Vec::new();
        for i in 0..level.doors().len() {
            for side in [1.0f32, -1.0] {
                let world = crate::collision::CollisionWorld::from_level(level.as_ref(), crate::collision::Params::default());
                let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
                let mut sim = Sim::new(level.clone(), world, config, None, Vec::new());
                (sim.double_doors, sim.door_sounds, sim.animated_doors) = (true, true, true);
                sim.god = true;
                let (middle, normal) = (sim.doors[i].center(0.0), sim.doors[i].normal());
                let at = |sim: &Sim, d: f32| {
                    let p = [middle[0] + normal[0] * d, middle[1], middle[2] + normal[2] * d];
                    [p[0], sim.world.ground_at(p[0], p[2], p[1]).expect("a floor by the door"), p[2]]
                };
                let (from, beyond) = (at(&sim, 120.0 * side), at(&sim, -300.0 * side));
                sim.add_player(from);
                let mut squad = Squad::new(Some(Navigation::for_map(&sim, "mp_castle.map", Some(from))));
                let spot = at(&sim, 220.0 * side);
                let slot = squad.enlist(&mut sim, HUMAN, &[spot], 1)[0];
                sim.players[HUMAN].player = Player::new(beyond);
                let past = |sim: &Sim| {
                    let p = sim.players[slot].player.pos;
                    -((p[0] - middle[0]) * normal[0] + (p[2] - middle[2]) * normal[2]) * side
                };
                for _ in 0..(15.0 / TICK) as usize {
                    squad.tick(&mut sim, HUMAN, Input::default());
                }
                let (went, open) = (past(&sim), sim.door_states[i].open);
                eprintln!("DOORS teammate {} side {side}: open {open} past {went:.0} at {:?}", sim.doors[i].name, sim.players[slot].player.pos);
                if !(open > 0.0 && went > 0.0) {
                    failed.push((i, side, open, went));
                }
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }

    #[test]
    fn a_man_of_the_team_gets_past_an_open_leaf_that_narrows_his_doorway() {
        let (_, _, narrowed) = crate::sim::later_doors_tests::narrowed_doorways();
        let mut stranded = Vec::new();
        for d in &narrowed {
            for side in [1.0f32, -1.0] {
                let mut sim = crate::sim::later_doors_tests::sim_of(&d.level);
                let tangent = [d.normal[2], 0.0, -d.normal[0]];
                // As far out on a side as there is floor, `out` at most
                let at = |sim: &Sim, out: f32| {
                    (0..10).find_map(|short| {
                        let out = out * (1.0 - short as f32 / 10.0);
                        let p = [0, 1, 2].map(|k| d.middle[k] + tangent[k] * d.across + d.normal[k] * out);
                        Some([p[0], sim.world.ground_at(p[0], p[2], p[1])?, p[2]])
                    }).expect("a floor by the door")
                };
                let from = at(&sim, 100.0 * side);
                let map = d.name.split(' ').next().unwrap();
                // (The way grid is made with the doors as a level starts them: shut)
                let nav = Navigation::for_map(&sim, &format!("{map}.map"), Some(from));
                // The one he follows waits beyond the leaf, far enough that he has to go there: the nearest such
                // place of the grid on the same floor
                let beyond = nav.patches.iter().map(|p| p.at)
                    .filter(|p| (p[1] - from[1]).abs() < 50.0 && (0..3).map(|k| (p[k] - d.middle[k]) * d.normal[k]).sum::<f32>() * side < -100.0 && flat(*p, from) > 600.0)
                    .min_by(|a, b| flat(*a, from).total_cmp(&flat(*b, from)))
                    .expect("a floor beyond the door");
                sim.add_player(beyond);
                let mut squad = Squad::new(Some(nav));
                for k in 0..sim.doors.len() {
                    sim.door_states[k] = crate::door::DoorState { open: 1.0, opening: true, ..sim.door_states[k] };
                    sim.world.set_door_open(k, 1.0);
                }
                let spot = at(&sim, 130.0 * side);
                let slot = squad.enlist(&mut sim, HUMAN, &[spot], 1)[0];
                let (mut p, mut jumps) = (sim.players[slot].player.pos, 0);
                for _ in 0..(20.0 / TICK) as usize {
                    squad.tick(&mut sim, HUMAN, Input::default());
                    let at = sim.players[slot].player.pos;
                    // (A man stranded is set down elsewhere: every step of the way is to be walked)
                    jumps += usize::from(flat(at, p) >= 30.0);
                    p = at;
                }
                let past = (0..3).map(|k| (p[k] - d.middle[k]) * d.normal[k]).sum::<f32>() * side;
                eprintln!("DOORS teammate {} side {side}: past {:.0} at {p:.0?} jumps {jumps}", d.name, -past);
                if past > -50.0 || jumps > 0 {
                    stranded.push((d.name.clone(), side));
                }
            }
        }
        assert!(stranded.is_empty(), "{stranded:?}");
    }

    fn rm05_follow(brain: bool) {
        let Some(far) = rm05_way(brain, 5, false) else { return };
        assert!(far < 0.15, "{:.1}% of the time with a member over 800 behind", far * 100.0);
    }

    /// Three members follow a player who goes through the level by the way `way`. The share of the time one of them is
    /// over 800 behind; none may be stuck. `rules`: with the arm at the doors and the followers' run.
    fn rm05_way(brain: bool, way: u32, rules: bool) -> Option<f32> {
        let (mut sim, spawns) = rm05()?;
        sim.original_brain = brain;
        (sim.operating_door, sim.followers_run) = (rules, rules);
        sim.npcs.retain(|n| n.mind.is_none());
        let map = "data/map/rm05/rm05.map";
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, map, None)));
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
        // The player explores as a bot does
        let nav = Navigation::for_map(&sim, map, None);
        let mut driver = crate::net::bot::Bot::new(crate::net::bot::Skill::normal(), way as _);
        let (mut worst, mut far, mut frames) = (0.0f32, 0usize, 0usize);
        let mut quiet = vec![(0.0f32, 0.0f32); 3];
        let mut windows = vec![(f32::NEG_INFINITY, [0.0f32; 3]); 3];
        for _ in 0..(120.0 / TICK) as usize {
            let input = driver.think(&sim, Some(&nav), HUMAN, &Frame::default(), crate::net::round::RoundState::default());
            squad.tick(&mut sim, HUMAN, input);
            if sim.time < 6.0 {
                continue;
            }
            let g = gaps(&sim, &squad);
            worst = worst.max(g.iter().copied().fold(0.0, f32::max));
            far += usize::from(g.iter().any(|&d| d > 800.0));
            frames += 1;
            // Stuck: a second with no progress, far from the one it follows
            let mut ahead = sim.players[HUMAN].player.pos;
            for (k, m) in squad.members().iter().enumerate() {
                let at = sim.players[m.slot].player.pos;
                if sim.time - windows[k].0 >= 1.0 {
                    let stuck = flat(at, windows[k].1) < STUCK_MOVED && flat(at, ahead) > STUCK_FAR;
                    quiet[k].0 = if stuck { quiet[k].0 + 1.0 } else { 0.0 };
                    quiet[k].1 = quiet[k].1.max(quiet[k].0);
                    windows[k] = (sim.time, at);
                }
                ahead = at;
            }
        }
        let longest = quiet.iter().map(|q| q.1).fold(0.0, f32::max);
        println!("rm05 follow, way {way}: worst gap {worst:.0}, {far}/{frames} frames with a member over 800 behind, longest stuck {longest} s, {} members put back", squad.relocated);
        assert!(longest <= 5.0, "a member was stuck {longest} s");
        Some(far as f32 / frames as f32)
    }

    /// How many times each member of a file following a walking leader goes from walking to
    /// standing or back, over some seconds of the walk
    fn stops_and_starts(steady: bool, count: usize) -> Vec<usize> {
        let (mut sim, mut squad) = room(count);
        sim.heard_look = true;
        sim.steady_follow = steady;
        let route = [[-300.0, 0.0, -300.0], [300.0, 0.0, -300.0], [300.0, 0.0, 300.0], [-300.0, 0.0, 300.0], [-300.0, 0.0, -300.0]];
        let mut leg = 0;
        let mut last = vec![V3::default(); count];
        let mut moving = vec![false; count];
        let mut changes = vec![0usize; count];
        for _ in 0..(30.0 / TICK) as usize {
            while sim.players[HUMAN].player.pos != [0.0; 3] && flat(sim.players[HUMAN].player.pos, route[leg]) < 60.0 {
                leg = (leg + 1) % route.len();
            }
            let mut input = walk_to(&sim, route[leg]);
            input.run = false;
            squad.tick(&mut sim, HUMAN, input);
            for (k, m) in squad.members().iter().enumerate() {
                let at = sim.players[m.slot].player.pos;
                let now = flat(at, last[k]) > 0.5;
                if sim.time > 6.0 && now != moving[k] {
                    changes[k] += 1;
                }
                (moving[k], last[k]) = (now, at);
            }
        }
        changes
    }

    /// How a squad's members turn over a run, one entry for each member: the turns that reverse
    /// within three ticks of the last one (a flip from left to right), and the ticks it turns
    /// more than a degree while it stands
    #[derive(Default)]
    pub(super) struct Turns {
        last: Vec<(f32, V3)>,
        pub flips: Vec<usize>,
        pub spins: Vec<usize>,
        /// The flips within three ticks of the member's formation mode changing or of the man in front turning more than a
        /// degree (the spot beside him turns with his view): these are counted in `flips` too
        pub explained: Vec<usize>,
        since: Vec<(u32, f32)>,
        mode: Vec<u8>,
        front: Vec<f32>,
        cause_age: Vec<u32>,
    }

    impl Turns {
        pub(super) fn watch(&mut self, sim: &Sim, squad: &Squad) {
            let up: Vec<_> = squad.members().iter().filter(|m| alive(sim, m.slot)).collect();
            if self.last.len() != up.len() {
                self.last = up.iter().map(|m| (m.gunner.facing().0, sim.players[m.slot].player.pos)).collect();
                self.flips = vec![0; up.len()];
                self.spins = vec![0; up.len()];
                self.since = vec![(99, 0.0); up.len()];
                self.explained = vec![0; up.len()];
                self.mode = up.iter().map(|m| m.fol.mode).collect();
                self.front = (0..up.len()).map(|k| if k == 0 { dequantize(sim.players[HUMAN].look.0) } else { up[k - 1].gunner.facing().0 }).collect();
                self.cause_age = vec![99; up.len()];
            }
            for (k, m) in up.iter().enumerate() {
                let (yaw, at) = (m.gunner.facing().0, sim.players[m.slot].player.pos);
                let turn = angle_between(self.last[k].0, yaw);
                let front = if k == 0 { dequantize(sim.players[HUMAN].look.0) } else { up[k - 1].gunner.facing().0 };
                if m.fol.mode != self.mode[k] || angle_between(self.front[k], front).abs() > 1.0 {
                    self.cause_age[k] = 0;
                } else {
                    self.cause_age[k] += 1;
                }
                (self.mode[k], self.front[k]) = (m.fol.mode, front);
                if turn.abs() > 0.5 {
                    let (age, before) = self.since[k];
                    if age <= 3 && before * turn < 0.0 {
                        self.flips[k] += 1;
                        if self.cause_age[k] <= 3 {
                            self.explained[k] += 1;
                        }
                    }
                    self.since[k] = (0, turn);
                } else {
                    self.since[k].0 += 1;
                }
                if turn.abs() > 1.0 && flat(at, self.last[k].1) < 0.3 {
                    self.spins[k] += 1;
                }
                self.last[k] = (yaw, at);
            }
        }
    }

    /// A file of `count` follows a leader walking the lap, with the rule on or off; its turns, after 6 s
    fn lap_turns(smooth: bool, count: usize) -> Turns {
        let (mut sim, mut squad) = room(count);
        sim.heard_look = true;
        sim.steady_follow = true;
        sim.smooth_turns = smooth;
        let route = [[-300.0, 0.0, -300.0], [300.0, 0.0, -300.0], [300.0, 0.0, 300.0], [-300.0, 0.0, 300.0], [-300.0, 0.0, -300.0]];
        let mut leg = 0;
        let mut turns = Turns::default();
        for _ in 0..(40.0 / TICK) as usize {
            while flat(sim.players[HUMAN].player.pos, route[leg]) < 60.0 {
                leg = (leg + 1) % route.len();
            }
            let mut input = walk_to(&sim, route[leg]);
            input.run = false;
            squad.tick(&mut sim, HUMAN, input);
            if sim.time > 6.0 {
                turns.watch(&sim, &squad);
            }
        }
        turns
    }

    #[test]
    fn a_member_walks_by_its_routes_own_heading_not_the_eased_one_that_lags_it() {
        // The card's leader circling a waypoint: facing 263, its route 355 (92 off), the eased heading 263
        // (the facing follows it). By the eased heading it walks, circling; by the route's it turns first.
        assert!(walks_toward(263.0, 263.0, None, true));
        assert!(!walks_toward(263.0, 263.0, Some(355.0), true));
        // Within 60 of its route it walks, and across the 0/360 line
        assert!(walks_toward(340.0, 340.0, Some(10.0), true));
        assert!(!walks_toward(340.0, 340.0, Some(60.0), true));
        // Without smooth turns (or walking by the eased heading) it is as before: 50 degrees
        assert!(walks_toward(10.0, 55.0, None, false) && !walks_toward(10.0, 61.0, None, false));
    }

    #[test]
    fn smooth_turns_do_not_make_a_followed_lap_in_the_open_room_any_worse() {
        for count in [2, 3] {
            let (old, new) = (lap_turns(false, count), lap_turns(true, count));
            println!("lap of {count}: spins {:?} -> {:?}, flips {:?} -> {:?}", old.spins, new.spins, old.flips, new.flips);
            assert!(new.spins.iter().sum::<usize>() <= old.spins.iter().sum::<usize>(), "{:?} {:?}", old.spins, new.spins);
            assert!(new.flips.iter().sum::<usize>() <= old.flips.iter().sum::<usize>(), "{:?} {:?}", old.flips, new.flips);
        }
    }

    #[test]
    fn on_cl04_a_file_following_a_walking_leader_does_not_flip_left_and_right() {
        cl04_flips(false);
    }

    #[test]
    fn with_the_original_ai_on_cl04_a_file_following_a_walking_leader_does_not_flip_left_and_right() {
        cl04_flips(true);
    }

    fn cl04_flips(brain: bool) {
        let run_it = |smooth: bool| {
            let (mut sim, spawns) = level("cl04")?;
            sim.original_brain = brain;
            sim.npcs.retain(|n| n.mind.is_none());
            sim.heard_look = true;
            sim.steady_follow = true;
            sim.smooth_turns = smooth;
            // The case as it was set up: at the pace ours moved at before `Sim::motion_clock`
            sim.motion_clock = false;
            // and with no slowing on the way up, which has the file on other ground at other moments
            sim.pace_rules = false;
            let map = "data/map/cl04/cl04.map";
            let mut squad = Squad::new(Some(Navigation::for_map(&sim, map, None)));
            assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
            let nav = Navigation::for_map(&sim, map, None);
            let mut driver = crate::net::bot::Bot::new(crate::net::bot::Skill::normal(), 5);
            let mut turns = Turns::default();
            for _ in 0..(40.0 / TICK) as usize {
                let input = driver.think(&sim, Some(&nav), HUMAN, &Frame::default(), crate::net::round::RoundState::default());
                squad.tick(&mut sim, HUMAN, input);
                if sim.time > 6.0 {
                    turns.watch(&sim, &squad);
                }
            }
            Some(turns)
        };
        let (Some(old), Some(new)) = (run_it(false), run_it(true)) else { return };
        println!("cl04: spins {:?} -> {:?}, flips {:?} -> {:?}", old.spins, new.spins, old.flips, new.flips);
        // By the original's team rules the spot beside the man in front turns with his view and the formation mode changes every
        // 2 s: the flips that follow either are the rule's own; the others must halve as they did
        let unexplained: usize = new.flips.iter().sum::<usize>() - if brain { new.explained.iter().sum::<usize>() } else { 0 };
        println!("cl04: flips explained by a mode or front change {:?}, unexplained {unexplained}", new.explained);
        assert!(unexplained * 2 <= old.flips.iter().sum::<usize>(), "{:?} {:?} (explained {:?})", old.flips, new.flips, new.explained);
        assert!(new.spins.iter().sum::<usize>() * 2 <= old.spins.iter().sum::<usize>(), "{:?} {:?}", old.spins, new.spins);
    }

    #[test]
    fn a_file_following_a_walking_leader_walks_on_without_stopping_and_starting_every_tick_or_two() {
        let before = stops_and_starts(false, 2);
        let after = stops_and_starts(true, 2);
        println!("stops and starts: before {before:?}, after {after:?}");
        assert!(before.iter().sum::<usize>() >= 5 * after.iter().sum::<usize>().max(1), "{before:?} {after:?}");
    }

    #[test]
    fn on_rm05_a_member_who_sees_a_terrorist_turns_fires_and_kills_it() {
        let Some((mut sim, _)) = rm05() else { return };
        let t = sim.npcs.iter().position(|n| n.mind.is_some()).expect("rm05 has terrorists");
        let (floor, at) = (sim.npcs[t].floor, sim.npcs[t].pos);
        sim.npcs = vec![sim.npcs[t].clone()];
        // A place with a clear view of it, some way off
        let aim = [at[0], floor + 0.65 * sim.world.params().body_height(false), at[2]];
        let spot = (0..24).flat_map(|a| [250.0, 400.0, 600.0].map(|r| (a as f32 * 15.0, r))).find_map(|(deg, reach)| {
            let way = horizontal(deg);
            let (x, z) = (at[0] + way[0] * reach, at[2] + way[2] * reach);
            let y = sim.world.ground_at(x, z, floor + 45.0).filter(|y| (y - floor).abs() < 45.0)?;
            let spot = [x, y, z];
            let eye = [x, y + 165.0, z];
            (sim.world.wall_clearance(&Player::new(spot)) >= 0.0 && sim.bot_sight_reach(eye, aim) >= dist3(eye, aim) - 30.0).then_some(spot)
        });
        let Some(spot) = spot else { panic!("no clear view of the terrorist at {at:?}") };
        sim.players[HUMAN].player = Player::new(spot);
        let mut toward = Input { run: true, ..Input::default() };
        toward.set_look(yaw_of(sub(aim, sim.eye(HUMAN))), 0.0);
        sim.players[HUMAN].look = (toward.yaw, toward.pitch);
        let mut squad = Squad::new(None);
        assert_eq!(squad.enlist(&mut sim, HUMAN, &[], 1).len(), 1);
        let member = squad.members()[0].slot;
        let mut fired_at = None;
        for _ in 0..(12.0 / TICK) as usize {
            let events = squad.tick(&mut sim, HUMAN, toward);
            if fired_at.is_none() && events.iter().any(|e| matches!(e, Event::Shot { player, .. } if *player == member)) {
                fired_at = Some(sim.time);
            }
            if sim.npcs[0].health.is_dead() {
                break;
            }
        }
        println!("rm05 kill: first shot at {fired_at:?}, the terrorist down by t={:.1} s, from {:.0} away", sim.time, dist3(sim.eye(member), aim));
        assert!(sim.time <= 8.0, "it took {:.1} s", sim.time);
        assert!(sim.npcs[0].health.is_dead(), "it fired first at {fired_at:?}, and the terrorist stands, hp {}", sim.npcs[0].health.hp);
        assert!(sim.players[member].kills >= 1);
    }

    #[test]
    fn on_rm05_the_first_member_goes_to_a_far_point_and_holds_there_with_the_rest_behind_it() {
        let Some((mut sim, spawns)) = rm05() else { return };
        sim.npcs.clear();
        let map = "data/map/rm05/rm05.map";
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, map, None)));
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
        // A point 2 000 to 3 500 off that has a route
        let feet = sim.players[HUMAN].player.pos;
        let first = squad.members()[0].slot;
        let from = sim.players[first].player.pos;
        let map_nav = squad.nav.as_deref().unwrap();
        let mut walker = Navigator::new(map_nav);
        let point = map_nav.patches.iter().map(|p| p.at).filter(|p| (2000.0..3500.0).contains(&flat(*p, feet))).find(|p| walker.route(map_nav, &sim, from, *p, 0.0));
        let Some(point) = point else { return };
        squad.order = Order::Go { point, reached: false };
        let mut still = Input { run: true, ..Input::default() };
        still.set_look(0.0, 0.0);
        for _ in 0..(90.0 / TICK) as usize {
            squad.tick(&mut sim, HUMAN, still);
            if matches!(squad.order(), Order::Go { reached: true, .. }) {
                break;
            }
        }
        println!("rm05 go: {:.0} to the point, there at t={:.1} s", flat(from, point), sim.time);
        assert_eq!(squad.order(), Order::Go { point, reached: true }, "member {first} is {:.0} from the point", flat(sim.players[first].player.pos, point));
        let held = sim.players[first].player.pos;
        for _ in 0..(4.0 / TICK) as usize {
            squad.tick(&mut sim, HUMAN, still);
        }
        assert!(flat(sim.players[first].player.pos, held) < 30.0);
    }

    #[test]
    #[ignore = "manual: the team fights through rm05 behind a bot, and says how it went"]
    fn profile_rm05_fight() {
        let Some((mut sim, spawns)) = rm05() else { return };
        let map = "data/map/rm05/rm05.map";
        // Where the player starts: SPAWN in the environment, a spawn point's number from 1
        let start = std::env::var("SPAWN").ok().and_then(|n| n.parse::<usize>().ok()).and_then(|n| spawns.get(n.wrapping_sub(1))).copied().unwrap_or(spawns[0]);
        let floor = sim.world.ground_at(start[0], start[2], start[1] + 100.0).unwrap_or(start[1]);
        sim.players[HUMAN].player = Player::new([start[0], floor, start[2]]);
        // MORTAL in the environment lets the terrorists hurt the team
        sim.god = std::env::var_os("MORTAL").is_none();
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, map, None)));
        squad.enlist(&mut sim, HUMAN, &spawns, 3);
        let nav = Navigation::for_map(&sim, map, None);
        let mut driver = crate::net::bot::Bot::new(crate::net::bot::Skill::normal(), 5);
        let (mut quiet, mut windows) = (vec![(0.0f32, 0.0f32); 3], vec![(f32::NEG_INFINITY, [0.0f32; 3]); 3]);
        let mut shots = [0u32; 4];
        for _ in 0..(180.0 / TICK) as usize {
            let input = driver.think(&sim, Some(&nav), HUMAN, &Frame::default(), crate::net::round::RoundState::default());
            for e in squad.tick(&mut sim, HUMAN, input) {
                if let Event::Shot { player, .. } = e {
                    shots[player.min(3)] += 1;
                }
            }
            let mut ahead = sim.players[HUMAN].player.pos;
            for (k, m) in squad.members().iter().enumerate() {
                let at = sim.players[m.slot].player.pos;
                if sim.time - windows[k].0 >= 1.0 {
                    let stuck = alive(&sim, m.slot) && m.doing != Doing::Fighting && flat(at, windows[k].1) < STUCK_MOVED && flat(at, ahead) > STUCK_FAR;
                    quiet[k].0 = if stuck { quiet[k].0 + 1.0 } else { 0.0 };
                    quiet[k].1 = quiet[k].1.max(quiet[k].0);
                    windows[k] = (sim.time, at);
                }
                if alive(&sim, m.slot) { ahead = at; }
            }
        }
        let down = sim.npcs.iter().filter(|n| n.mind.is_some() && n.health.is_dead()).count();
        let kills: Vec<u32> = sim.players.iter().map(|p| p.kills).collect();
        let alive_now: Vec<bool> = squad.members().iter().map(|m| alive(&sim, m.slot)).collect();
        println!("rm05 fight: {down} terrorists down, kills {kills:?}, shots {shots:?}, members up {alive_now:?}, longest stuck {:?}, put back {}", quiet.iter().map(|q| q.1).collect::<Vec<_>>(), squad.relocated);
    }

    #[test]
    fn the_team_is_put_beside_the_player_again_and_one_member_can_be_moved() {
        let (mut sim, mut squad) = room(3);
        // The player somewhere else, the team where it was
        let to = [200.0, 0.0, 200.0];
        let floor = sim.world.ground_at(to[0], to[2], 100.0).unwrap_or(0.0);
        sim.players[HUMAN].player = Player::new([to[0], floor, to[2]]);
        run(&mut sim, &mut squad, 0.1, stand, |_, _| {});
        squad.place_team(&mut sim, HUMAN);
        let feet = sim.players[HUMAN].player.pos;
        let spots: Vec<V3> = squad.members().iter().map(|m| sim.players[m.slot].player.pos).collect();
        for (k, at) in spots.iter().enumerate() {
            assert!(flat(*at, feet) >= 100.0 && flat(*at, feet) <= 600.0, "member {k} at {at:?} is {} from the player", flat(*at, feet));
            for other in &spots[..k] {
                assert!(flat(*at, *other) > 60.0, "members stand on one another: {at:?} {other:?}");
            }
        }
        assert!(squad.members().iter().all(|m| m.doing == Doing::Waiting || m.doing == Doing::Following));
        // One member to a spot of its own, with its trouble forgotten
        squad.put_member(&mut sim, 1, [-250.0, 0.0, -250.0], 90.0);
        assert_eq!(flat(sim.players[squad.members()[1].slot].player.pos, [-250.0, 0.0, -250.0]), 0.0);
        assert_eq!(squad.members()[1].stuck, 0);
    }

    #[test]
    fn orders_are_told_to_the_telemetry_and_a_refused_one_says_why() {
        let (mut sim, mut squad) = room(3);
        squad.command(&mut sim, HUMAN, Command::Hold);
        squad.command(&mut sim, HUMAN, Command::Regroup);
        // With no one left alive to send, there is no going anywhere
        sim.god = false;
        for slot in squad.members().iter().map(|m| m.slot).collect::<Vec<_>>() {
            sim.strike_dead(slot);
        }
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Go), "Can't go there");
        let told: Vec<(&str, bool, bool)> = squad.events.iter().filter_map(|e| match e {
            AiEvent::Order { order, done, refused, .. } => Some((*order, *done, *refused)),
            _ => None,
        }).collect();
        assert_eq!(told, [("hold", false, false), ("regroup", false, false), ("go", false, true)]);
        assert!(matches!(squad.events.last(), Some(AiEvent::Order { why, .. }) if !why.is_empty()));
    }

    #[test]
    fn a_member_struck_dead_is_reported_once_and_a_terrorist_met_is_told_of() {
        let (mut sim, mut squad) = room(3);
        sim.god = true;
        sim.npcs.push(terrorist_at([0.0, 0.0, 400.0]));
        let mut watch = crate::telemetry::AiWatch::default();
        let mut told = Vec::new();
        for _ in 0..(2.0 / TICK) as usize {
            let input = stand(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            told.extend(watch.observe(&sim, &squad, HUMAN, &events));
        }
        let contacts: Vec<&AiEvent> = told.iter().filter(|e| matches!(e, AiEvent::FirstContact { .. })).collect();
        assert_eq!(contacts.len(), 1, "{told:?}");
        sim.god = false;
        let slot = squad.members()[1].slot;
        let events = sim.strike_dead(slot);
        assert!(events.iter().any(|e| matches!(e, Event::Kill { victim, .. } if *victim == slot)));
        let deaths = watch.observe(&sim, &squad, HUMAN, &events);
        assert_eq!(deaths.iter().filter(|e| matches!(e, AiEvent::MemberDeath { slot: s, .. } if *s == slot)).count(), 1, "{deaths:?}");
        assert!(watch.observe(&sim, &squad, HUMAN, &events).is_empty(), "the same death is not told twice");
        assert!(!alive(&sim, slot));
    }

    /// Puts a player down for good, as a terrorist's shot would, in a room where the player is a god
    fn fell(sim: &mut Sim, slot: usize) {
        sim.players[slot].hp = 0.0;
        sim.players[slot].respawn_at = Some(sim.time);
    }

    #[test]
    fn the_next_to_take_over_is_the_next_living_in_slot_order_wrapping_round() {
        let up = |dead: &'static [usize]| move |s: usize| !dead.contains(&s);
        assert_eq!(next_living(&[0, 1, 2, 3], 0, up(&[])), Some(1));
        assert_eq!(next_living(&[0, 1, 2, 3], 3, up(&[])), Some(0));
        assert_eq!(next_living(&[0, 1, 2, 3], 1, up(&[2])), Some(3));
        assert_eq!(next_living(&[0, 1, 2, 3], 2, up(&[3, 0])), Some(1));
        // From a slot that is not in the list, the next one up
        assert_eq!(next_living(&[1, 4, 6], 5, up(&[])), Some(6));
        assert_eq!(next_living(&[1, 4, 6], 6, up(&[])), Some(1));
        // No one else to take over: the player alone, or the rest down
        assert_eq!(next_living(&[2], 2, up(&[])), None);
        assert_eq!(next_living(&[0, 1, 2], 0, up(&[1, 2])), None);
    }

    #[test]
    fn when_the_player_falls_the_next_living_member_takes_over_and_the_rest_follow_them() {
        let (mut sim, mut squad) = room(3);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        // Nothing happens while the player stands
        assert_eq!(squad.hand_over(&mut sim, HUMAN), None);
        fell(&mut sim, HUMAN);
        let next = squad.hand_over(&mut sim, HUMAN).expect("someone takes over");
        assert_eq!(next, 1);
        // The team is the same, the fallen one now a member who is down, behind the others
        assert_eq!(squad.team_slots(next), [0, 1, 2, 3]);
        assert_eq!(squad.members().last().map(|m| m.slot), Some(HUMAN));
        assert!(!squad.all_down(&sim, next));
        assert_eq!(sim.players[next].message.0, "You are Member 2");
        assert!(sim.players[next].message.1 > sim.time + 1.0);
        assert!(matches!(squad.events.last(), Some(AiEvent::Takeover { from: 0, to: 1, why: "death", .. })));
        // The new leader runs a lap, the two living members follow it in file
        let mut worst = 0.0f32;
        for _ in 0..(12.0 / TICK) as usize {
            let feet = sim.players[next].player.pos;
            let want = LAP.iter().find(|p| flat(feet, **p) >= 60.0).copied().unwrap_or(LAP[0]);
            let mut input = Input { forward: true, run: true, ..Input::default() };
            input.set_look(yaw_of(sub(want, feet)), 0.0);
            squad.tick(&mut sim, next, input);
            let mut ahead = sim.players[next].player.pos;
            for m in squad.members().iter().filter(|m| alive(&sim, m.slot)) {
                let at = sim.players[m.slot].player.pos;
                if sim.time > 4.0 {
                    worst = worst.max(flat(at, ahead));
                }
                ahead = at;
            }
        }
        assert!(worst < 600.0, "a member fell {worst} behind");
        assert_eq!(squad.members().iter().filter(|m| alive(&sim, m.slot)).count(), 2);
    }

    fn end_the_mission(sim: &mut Sim) {
        let mut rules = crate::sim::rules::MissionRules::new(crate::mission::Kind::Classic, crate::objectives::VicCond::parse(crate::objectives::KILL_ALL), Vec::new(), None);
        rules.ended = Some(sim.time);
        sim.start_rules(rules);
    }

    #[test]
    fn after_the_end_the_squad_does_not_think_and_nobody_is_put_back() {
        let (mut sim, mut squad) = room(3);
        let base = sim.players[HUMAN].player.pos;
        let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
        end_the_mission(&mut sim);
        let before = sim.time;
        for (k, s) in slots.iter().enumerate() {
            sim.players[*s].player = Player::new([base[0] + 800.0 + 200.0 * k as f32, base[1], base[2]]);
        }
        let stood: Vec<V3> = slots.iter().map(|s| sim.players[*s].player.pos).collect();
        run(&mut sim, &mut squad, 15.0, stand, |_, _| {});
        let now: Vec<V3> = slots.iter().map(|s| sim.players[*s].player.pos).collect();
        assert_eq!(now, stood, "no one moved or was put back");
        assert_eq!(squad.relocated, 0);
        assert!(sim.time > before, "the clock runs");
        // And the team keys do nothing
        assert_eq!(squad.switch(&mut sim, HUMAN), None);
        assert_eq!(squad.switch_team(&mut sim, HUMAN, 1), None);
    }

    #[test]
    fn a_manual_switch_goes_round_the_team_and_the_one_left_joins_the_file_behind() {
        let (mut sim, mut squad) = room(3);
        let mut human = HUMAN;
        let mut seen = vec![human];
        for _ in 0..4 {
            let left = human;
            human = squad.switch(&mut sim, human).expect("a living member to switch to");
            seen.push(human);
            // The one left is the last of the file, and is not down
            assert!(squad.members().iter().all(|m| m.slot != human));
            assert_eq!(squad.members().last().map(|m| m.slot), Some(left));
            assert!(alive(&sim, left));
            assert_eq!(squad.team_slots(human), [0, 1, 2, 3]);
        }
        assert_eq!(seen, [0, 1, 2, 3, 0]);
        assert!(matches!(squad.events.last(), Some(AiEvent::Takeover { why: "switch", .. })));
        // The dead are passed over
        fell(&mut sim, 1);
        assert_eq!(squad.switch(&mut sim, human), Some(2));
        // Alone, there is no one to switch to
        let (mut sim, mut squad) = room(0);
        assert_eq!(squad.switch(&mut sim, HUMAN), None);
    }

    #[test]
    fn the_team_is_down_only_when_every_operative_is() {
        let (mut sim, mut squad) = room(3);
        assert!(!squad.all_down(&sim, HUMAN));
        fell(&mut sim, HUMAN);
        assert!(!squad.all_down(&sim, HUMAN));
        let next = squad.hand_over(&mut sim, HUMAN).unwrap();
        fell(&mut sim, 2);
        assert!(!squad.all_down(&sim, next));
        fell(&mut sim, 3);
        assert!(!squad.all_down(&sim, next));
        fell(&mut sim, next);
        assert!(squad.all_down(&sim, next));
        // With no one up, no one takes over
        assert_eq!(squad.hand_over(&mut sim, next), None);
    }

    #[test]
    fn the_modern_hud_shows_a_takeover_caption_with_the_name_as_the_plan_spells_it() {
        let (sim, mut squad) = room(2);
        squad.name(1, "Hanley, Timothy");
        let caption = squad.caption(&sim, 1);
        assert_eq!(caption, "You are Timothy Hanley");
        assert_eq!(crate::hud_modern::sentence_case(&caption), "You are Timothy Hanley");
        assert_eq!(crate::hud_modern::sentence_case("KILLED BY Timothy Hanley"), "Killed by Timothy Hanley");
        // The status line for a fall carries the same name
        assert_eq!(crate::hud_modern::sentence_case("Friendly fire: Timothy Hanley down"), "Friendly fire: Timothy Hanley down");
    }

    #[test]
    fn a_member_is_named_by_the_plan_when_it_has_a_name_and_by_its_number_when_not() {
        let (sim, mut squad) = room(2);
        squad.name(1, "Chavez, Domingo");
        squad.name(2, "Haider, K\u{e4}rl");
        assert_eq!(squad.caption(&sim, 1), "You are Domingo Chavez");
        // The caption's font has no accents
        assert_eq!(squad.caption(&sim, 2), "You are Karl Haider");
        assert_eq!(squad.caption(&sim, 0), "You are Member 1");
    }

    #[test]
    fn alone_what_the_game_says_of_a_fallen_member_names_him_as_the_plan_does() {
        let (mut sim, mut squad) = room(2);
        sim.god = false;
        squad.name(HUMAN, "Chavez, Domingo");
        squad.name(1, "Arnavisca, Santiago");
        name_operatives(&mut sim, Some(&squad), HUMAN, "");
        // The kill as the game tells it: the feed, the results
        let named: Vec<(usize, String)> = sim.strike_dead(1).into_iter().filter_map(|e| match e {
            Event::Kill { victim, victim_name, .. } => Some((victim, victim_name)),
            _ => None,
        }).collect();
        assert_eq!(named, [(1, "Santiago Arnavisca".to_string())]);
        assert_eq!(sim.name_of(sim.occupant(HUMAN)), "Domingo Chavez");
        // A member the plan does not name is called as his tag calls him
        assert_eq!(sim.given_name(2), Some(squad.name_of(2).as_str()));
        assert_eq!(sim.name_of(sim.occupant(2)), "Member 2");
        // With no plan at all, the same: the tags' names
        let (mut sim, squad) = room(2);
        name_operatives(&mut sim, Some(&squad), HUMAN, "");
        assert_eq!([0, 1, 2].map(|s| sim.name_of(sim.occupant(s))), [squad.name_of(0), squad.name_of(1), squad.name_of(2)]);
    }

    #[test]
    fn a_fall_is_said_in_a_status_line_only_with_fall_lines_on() {
        // The original says nothing when an operative falls; the line is ours, behind a setting
        for on in [false, true] {
            let (mut sim, _) = room(1);
            sim.god = false;
            sim.fall_lines = on;
            let events = sim.strike_dead(HUMAN);
            let said = &sim.players[HUMAN].message.0;
            assert_eq!(said.as_str(), if on { "KILLED BY A TERRORIST" } else { "" }, "fall_lines {on}");
            // The fall itself is the same either way
            assert!(events.iter().any(|e| matches!(e, Event::Kill { victim, .. } if *victim == HUMAN)));
            assert!(sim.players[HUMAN].respawn_at.is_some());
        }
    }

    #[test]
    fn alone_with_no_team_the_player_is_named_by_the_plan() {
        // Lone Wolf: no squad, the plan's avatar is the player
        let (mut sim, _) = room(0);
        name_operatives(&mut sim, None, HUMAN, "Filatov, Genedy");
        assert_eq!(sim.given_name(HUMAN), Some("Genedy Filatov"));
        // No name in the plan: none given
        let (mut sim, _) = room(0);
        name_operatives(&mut sim, None, HUMAN, "");
        assert_eq!(sim.given_name(HUMAN), None);
    }

    #[test]
    fn the_next_command_is_a_squad_command_the_console_knows() {
        assert_eq!(Command::from_name("next"), Some(Command::Next));
        assert_eq!(Command::Next.line(), "squad next");
    }

    /// A door in the box room's middle, 600 ahead of the first spawn along +z, shut
    pub(super) fn add_door(sim: &mut Sim, at: V3) {
        sim.doors.push(crate::door::Door {
            name: "door".to_string(),
            model: "door".to_string(),
            model_index: 0,
            origin: at,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: crate::door::Motion::Swing { angle: 1.5 },
            seconds: 1.0,
            open_sound: String::new(),
            close_sound: String::new(),
            portal: None,
            rooms: Vec::new(),
            center_local: [0.0, 160.0, 0.0],
            thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        });
        sim.door_states.push(crate::door::DoorState::default());
    }

    fn told(squad: &Squad) -> Vec<(&'static str, &'static str)> {
        squad.events.iter().filter_map(|e| match e {
            AiEvent::LbTap { tap_kind, picked, .. } => Some((*tap_kind, *picked)),
            _ => None,
        }).collect()
    }

    #[test]
    fn a_smart_tap_on_the_floor_sends_the_team_there() {
        let (mut sim, mut squad) = room(3);
        let feet = sim.players[HUMAN].player.pos;
        // The team out of the line of sight
        for (k, x) in [-400.0, -300.0, 300.0].into_iter().enumerate() {
            squad.put_member(&mut sim, k, [feet[0] + x, 0.0, feet[2]], 0.0);
        }
        // Down and ahead, as the point-looked-at test looks
        let pitch = -(0.6f32).asin().to_degrees();
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some((0.0, pitch)), Some(TapKind::Single)), "Team: Move");
        let Order::Go { point, reached: false } = squad.order() else { panic!("{:?}", squad.order()) };
        assert!(point[2] > feet[2] + 150.0 && point[1].abs() < 1.0, "{point:?}");
        assert_eq!(sim.players[HUMAN].message.0, "Team: Move");
        assert_eq!(told(&squad), [("single", "floor")]);
    }

    /// Turns the door `i` so that it has no doorway to enter by: the way across its leaf runs straight up
    pub(super) fn make_doorless(sim: &mut Sim, i: usize) {
        sim.doors[i].axes[2] = [0.0, 1.0, 0.0];
        sim.doors[i].center_local = [0.0, 0.0, 0.0];
        assert!(crate::sim::tactical::doorway::leaf_doorway(sim, i).is_none(), "the door still has a doorway");
    }

    // (A tap on a door that has a doorway orders open and clear: see the team tests. This is the fallback.)
    #[test]
    fn a_smart_tap_on_a_door_with_no_doorway_stacks_the_team_up_on_the_players_side_and_it_holds_there() {
        let (mut sim, mut squad) = room(3);
        let feet = sim.players[HUMAN].player.pos;
        let door = [feet[0], 0.0, 250.0];
        add_door(&mut sim, door);
        make_doorless(&mut sim, 0);
        let centre = sim.doors[0].center(0.0);
        let aim = aim_at(&sim, centre);
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some(aim), Some(TapKind::Single)), "Team: Stack Up");
        assert_eq!(squad.order_caption(sim.time), Some("STACK UP"));
        let Order::Stack { door: 0, point, reached: false } = squad.order() else { panic!("{:?}", squad.order()) };
        assert!(flat(point, centre) <= 150.0 && flat(point, centre) >= 60.0, "{point:?} is {} from the door", flat(point, centre));
        assert!(point[2] < centre[2], "{point:?} is not on the player's side of the door");
        assert_eq!(told(&squad), [("single", "door")]);
        // They line up there, the first at the point, facing the door
        run(&mut sim, &mut squad, 15.0, stand, |_, _| {});
        assert!(matches!(squad.order(), Order::Stack { reached: true, .. }), "{:?}", squad.order());
        let first = squad.members()[0].slot;
        assert!(flat(sim.players[first].player.pos, point) <= POINT_ARRIVE + 30.0, "{:?}", sim.players[first].player.pos);
        let want = yaw_of(sub(centre, point));
        assert!(angle_between(squad.members()[0].gunner.facing().0, want).abs() < 40.0, "faces {} not {want}", squad.members()[0].gunner.facing().0);
        let held = sim.players[first].player.pos;
        run(&mut sim, &mut squad, 4.0, stand, |_, _| {});
        assert!(flat(sim.players[first].player.pos, held) < 30.0, "it did not hold");
    }

    /// A sliding door 250 ahead of the first spawn along +z and 200 wide, in the world as well
    /// (its leaf is a box, the first of the world's doors), open as `open` says. Shut, its leaf fills
    /// the doorway straight ahead; open, it has slid 250 along +x, out of the way.
    fn add_sliding_door(sim: &mut Sim, squad: &mut Squad, open: f32) {
        let feet = sim.players[HUMAN].player.pos;
        let leaf = ([feet[0] - 100.0, 0.0, 248.0], [feet[0] + 100.0, 200.0, 252.0]);
        sim.world = crate::collision::CollisionWorld::floor_with_moving_door(0.0, 3000.0, &[], leaf, crate::door::Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 250.0 });
        sim.doors = sim.world.doors().cloned().collect();
        sim.door_states = vec![crate::door::DoorState { open, opening: open > 0.0, ..Default::default() }];
        sim.world.set_door_open(0, open);
        // The team's grid is the demo room's, not this world's: they go by sight
        squad.nav = None;
    }

    /// The team out of the line of sight, to the player's sides
    fn team_aside(sim: &mut Sim, squad: &mut Squad) {
        let feet = sim.players[HUMAN].player.pos;
        for (k, x) in [-400.0, -300.0, 300.0].into_iter().enumerate() {
            squad.put_member(sim, k, [feet[0] + x, 0.0, feet[2]], 0.0);
        }
    }

    /// The yaw and pitch, in the smart command's degrees, that put the crosshair on `at`
    fn aim_at(sim: &Sim, at: V3) -> (f32, f32) {
        let eye = sim.eye(HUMAN);
        let to = sub(at, eye);
        (yaw_of(to), (to[1] / flat(at, eye)).atan().to_degrees())
    }

    #[test]
    fn a_smart_tap_through_an_open_door_goes_to_the_floor_beyond_and_does_not_stack() {
        let (mut sim, mut squad) = room(3);
        team_aside(&mut sim, &mut squad);
        add_sliding_door(&mut sim, &mut squad, 1.0);
        let doorway = sim.doors[0].center(0.0);
        let leaf = sim.doors[0].center(1.0);
        assert!(flat(leaf, doorway) > 90.0, "the leaf did not swing away: {leaf:?}");
        // Through the doorway, along the line of sight at the doorway's middle
        let aim = aim_at(&sim, doorway);
        assert_ne!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some(aim), Some(TapKind::Single)), "Team: Stack Up");
        assert!(!matches!(squad.order(), Order::Stack { .. }), "{:?}", squad.order());
        assert_eq!(told(&squad), [("single", "floor")]);
        // The same look with the door shut is the door
        let (mut sim, mut squad) = room(3);
        team_aside(&mut sim, &mut squad);
        add_sliding_door(&mut sim, &mut squad, 0.0);
        let aim = aim_at(&sim, sim.doors[0].center(0.0));
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some(aim), Some(TapKind::Single)), "Team: Open and Clear");
    }

    #[test]
    fn a_smart_tap_on_the_leaf_of_an_open_door_orders_open_and_clear_there() {
        let (mut sim, mut squad) = room(3);
        team_aside(&mut sim, &mut squad);
        add_sliding_door(&mut sim, &mut squad, 1.0);
        let aim = aim_at(&sim, sim.doors[0].center(1.0));
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some(aim), Some(TapKind::Single)), "Team: Open and Clear");
        assert!(!matches!(squad.order(), Order::Stack { .. }), "{:?}", squad.order());
    }

    #[test]
    fn a_smart_tap_selects_a_teammate_only_with_the_crosshair_on_his_body() {
        let (mut sim, mut squad) = room(3);
        let feet = sim.players[HUMAN].player.pos;
        squad.put_member(&mut sim, 0, [feet[0] - 400.0, 0.0, feet[2]], 0.0);
        squad.put_member(&mut sim, 2, [feet[0] + 400.0, 0.0, feet[2]], 0.0);
        // Standing 40 to the side of the line, 250 ahead: beside him, not on him
        squad.put_member(&mut sim, 1, [feet[0] + 40.0, 0.0, feet[2] + 250.0], 0.0);
        assert_ne!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some((0.0, 0.0)), Some(TapKind::Single)), "Selected");
        assert!(squad.selected(&sim).is_empty());
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Select, Some((0.0, 0.0)), None), "No one there");
        // Within a body's width of it: on him
        squad.put_member(&mut sim, 1, [feet[0] + 25.0, 0.0, feet[2] + 250.0], 0.0);
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some((0.0, 0.0)), Some(TapKind::Single)), "Selected");
        assert_eq!(squad.selected(&sim), [squad.members()[1].slot]);
    }

    // Stuck a while he no longer tries the straight way for a few seconds: the way by the level's file is the one he then needs
    #[test]
    fn a_way_by_the_levels_file_is_kept_while_the_straight_way_is_not_tried() {
        let (sim, mut squad) = room(1);
        let feet = sim.players[squad.members()[0].slot].player.pos;
        let (corner, goal) = ([feet[0] + 200.0, feet[1], feet[2]], [feet[0] + 200.0, feet[1], feet[2] + 300.0]);
        let m = &mut squad.members[0];
        m.way = Some(LevelWay { points: vec![corner, goal].into(), goal, until: 10.0 });
        m.no_direct_until = 4.0;
        let route = m.by_level_way(&sim, goal, 1.0).expect("he keeps the way");
        assert_eq!(route.heading, Some(yaw_of(sub(corner, feet))));
        assert!(m.by_level_way(&sim, goal, 10.0).is_none(), "its time is up");
    }

    #[test]
    fn the_crosshair_over_a_crouching_teammates_head_is_not_on_him() {
        let (mut sim, mut squad) = room(3);
        let feet = sim.players[HUMAN].player.pos;
        squad.put_member(&mut sim, 0, [feet[0] - 400.0, 0.0, feet[2]], 0.0);
        squad.put_member(&mut sim, 2, [feet[0] + 400.0, 0.0, feet[2]], 0.0);
        squad.put_member(&mut sim, 1, [feet[0], 0.0, feet[2] + 250.0], 0.0);
        let slot = squad.members()[1].slot;
        // A little up from the player's eye: past him it is above a crouching body's 125 by more than a body's width
        let up = 5.0;
        sim.players[slot].player.crouched = true;
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Select, Some((0.0, up)), None), "No one there");
        // Standing, the same look is on him
        sim.players[slot].player.crouched = false;
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Select, Some((0.0, up)), None), "Selected");
    }

    // A recording from before `Rules::smart_aim` (version 21 and older) replays its taps as then
    #[test]
    fn a_v21_session_orders_open_and_clear_at_an_open_door_seen_through_and_picks_the_teammate_beside_the_line() {
        let (mut sim, mut squad) = room(3);
        sim.smart_aim = false;
        team_aside(&mut sim, &mut squad);
        add_sliding_door(&mut sim, &mut squad, 1.0);
        let aim = aim_at(&sim, sim.doors[0].center(0.0));
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some(aim), Some(TapKind::Single)), "Team: Open and Clear");
        let (mut sim, mut squad) = room(3);
        sim.smart_aim = false;
        let feet = sim.players[HUMAN].player.pos;
        squad.put_member(&mut sim, 0, [feet[0] - 400.0, 0.0, feet[2]], 0.0);
        squad.put_member(&mut sim, 2, [feet[0] + 400.0, 0.0, feet[2]], 0.0);
        squad.put_member(&mut sim, 1, [feet[0] + 40.0, 0.0, feet[2] + 250.0], 0.0);
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some((0.0, 0.0)), Some(TapKind::Single)), "Selected");
        assert_eq!(squad.selected(&sim), [squad.members()[1].slot]);
    }

    #[test]
    fn a_smart_tap_on_nothing_or_a_double_tap_falls_the_team_in() {
        let (mut sim, mut squad) = room(3);
        squad.command(&mut sim, HUMAN, Command::Hold);
        // Straight down is the player's own feet: no place to send anyone
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some((0.0, -89.0)), Some(TapKind::Single)), "Fall In");
        assert_eq!(squad.order(), Order::Follow);
        squad.command(&mut sim, HUMAN, Command::Hold);
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::FallIn, None, Some(TapKind::Double)), "Fall In");
        assert_eq!(squad.order(), Order::Follow);
        assert_eq!(told(&squad), [("single", "nothing"), ("double", "nothing")]);
    }

    #[test]
    fn a_smart_tap_on_a_teammate_selects_him_and_the_next_lets_him_go() {
        let (mut sim, mut squad) = room(3);
        let feet = sim.players[HUMAN].player.pos;
        // Member 2 right in front of the player, the others out of the way
        squad.put_member(&mut sim, 1, [feet[0], 0.0, feet[2] + 250.0], 0.0);
        squad.put_member(&mut sim, 0, [feet[0] - 300.0, 0.0, feet[2]], 0.0);
        squad.put_member(&mut sim, 2, [feet[0] + 300.0, 0.0, feet[2]], 0.0);
        let slot = squad.members()[1].slot;
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some((0.0, 0.0)), Some(TapKind::Single)), "Selected");
        assert_eq!(squad.selected(&sim), [slot]);
        // The order stays as it was: the tap was not a move
        assert_eq!(squad.order(), Order::Follow);
        // Another member too, then the first one goes
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Select, Some((0.0, 0.0)), None), "Deselected");
        assert!(squad.selected(&sim).is_empty());
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Select, Some((90.0, 0.0)), None), "Selected");
        assert_eq!(squad.selected(&sim), [squad.members()[0].slot]);
        // Where no one is, select says so
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Select, Some((180.0, 0.0)), None), "No one there");
        // One who falls is no longer selected
        sim.god = false;
        sim.strike_dead(squad.members()[0].slot);
        assert!(squad.selected(&sim).is_empty());
        assert_eq!(told(&squad), [("single", "teammate")]);
    }

    #[test]
    fn a_smart_tap_with_no_one_on_the_team_is_refused() {
        let (mut sim, mut squad) = room(2);
        sim.god = false;
        for slot in squad.members().iter().map(|m| m.slot).collect::<Vec<_>>() {
            sim.strike_dead(slot);
        }
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some((0.0, -30.0)), Some(TapKind::Single)), "No team");
        assert_eq!(squad.order(), Order::Follow);
        assert_eq!(told(&squad), [("single", "refused")]);
        assert!(matches!(squad.events.last(), Some(AiEvent::Order { refused: true, .. })));
    }

    #[test]
    fn a_tag_numbers_members_in_the_order_they_were_selected_and_names_them() {
        let (sim, mut squad) = room(3);
        let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
        squad.name(slots[2], "Haider, K\u{e4}rl");
        // The third member first, then the first
        squad.toggle_selected(slots[2]);
        squad.toggle_selected(slots[0]);
        assert_eq!(squad.tags(&sim), [(slots[2], "<1> Karl Haider".to_string()), (slots[0], "<2> Member 1".to_string())]);
    }

    #[test]
    fn the_members_are_numbered_from_1_whatever_their_slots() {
        let (_sim, squad) = room(3);
        let numbers: Vec<_> = squad.members().iter().map(|m| squad.number_of(m.slot)).collect();
        assert_eq!(numbers, [Some(1), Some(2), Some(3)]);
        assert_eq!(squad.number_of(HUMAN), None, "the player has no tag");
    }

    #[test]
    fn the_smart_commands_are_squad_commands_the_console_knows() {
        for c in [Command::Smart, Command::FallIn, Command::Select] {
            assert_eq!(Command::from_name(c.line().strip_prefix("squad ").unwrap()), Some(c));
        }
    }

    /// cl01 with no terrorists, and the player at the foot of its ground ladder facing it, and
    /// that ladder's index; or none without the game data
    fn cl01_ladder() -> Option<(Sim, usize, &'static str)> {
        let map = "data/map/cl01/cl01.map";
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if !Path::new(map).exists() || !Path::new(model).exists() {
            return None;
        }
        let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).ok()?;
        sim.god = true;
        sim.npcs.clear();
        let index = sim.ladders.iter().position(|l| l.name.ends_with("_2.5ladder"))?;
        let foot = sim.ladders[index].exit(End::Bottom, 0.0);
        let floor = sim.world.ground_at(foot[0], foot[2], foot[1] + 61.0)?;
        assert_eq!(sim.add_player([foot[0], floor, foot[2]]), Some(HUMAN));
        Some((sim, index, map))
    }

    // The roof by the ladder of BT05 ends beside it, seven metres over the floor the man followed stands on. A man of the
    // team whose way goes straight at him stops at the edge, and gets down by the ladder or stays
    #[test]
    fn an_elite_man_never_walks_off_a_drop_that_would_wound_him() {
        let map = "data/map/BT05/bt05.map";
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if !Path::new(map).exists() || !Path::new(model).exists() {
            return;
        }
        let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: Some("hunt:100:BT05_THT".to_string()), respawn: false, ..crate::net::lab::demo_setup() };
        let low = [33188.0, 33122.18, 38500.0];
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        crate::net::setup::load_floors(&mut sim, &setup);
        sim.npcs.clear();
        assert_eq!(sim.add_player(low), Some(HUMAN));
        let mut fallen = Vec::new();
        let mut down = 0;
        let mut slot: Option<usize> = None;
        {
            // Places of the roof from which a man went over the edge beside the ladder
            for (x, z) in [(33110.0, 38300.0), (33150.0, 38300.0), (33188.0, 38300.0), (33225.0, 38356.0), (33241.0, 38300.0), (33260.0, 38300.0), (33300.0, 38250.0)] {
                if let Some(m) = slot {
                    sim.players[m].active = false;
                }
                let mut squad = Squad::new(Some(Navigation::for_squad(&sim, map, Some(low))));
                let m = squad.enlist_at(&mut sim, HUMAN, &[], 1)[0];
                slot = Some(m);
                squad.set_ai(RainbowAi::Elite, 1);
                let y = sim.world.ground_at(x, z, 33930.0).expect("the roof");
                sim.players[m].ladder = None;
                sim.players[m].climbing = None;
                sim.players[m].player = Player::new([x, y, z]);
                // Standing there, not dropping in
                sim.players[m].player.on_ground = true;
                sim.players[m].plunge = Default::default();
                let mut last = y;
                for _ in 0..(12.0 / TICK) as usize {
                    squad.tick(&mut sim, HUMAN, Input::default());
                    let p = &sim.players[m];
                    if p.player.on_ground || p.ladder.is_some() {
                        last = p.player.pos[1];
                    }
                    if p.ladder.is_none() && !p.player.on_ground && last - p.player.pos[1] > 300.0 {
                        fallen.push((x, z));
                        break;
                    }
                    if p.ladder.is_none() && p.player.pos[1] < 33300.0 {
                        down += 1;
                        break;
                    }
                }
            }
        }
        assert!(fallen.is_empty(), "walked off the roof: {fallen:?}");
        // The same keys at the edge: a watched man is held as any man of an elite team is, the player's own is not, nor is
        // a man of a team without the Elite AI
        let m = slot.expect("a man");
        sim.players[m].active = false;
        let mut squad = Squad::new(None);
        squad.members.push(Member::new(HUMAN, None, 0.0, 0.0));
        let y = sim.world.ground_at(33241.0, 38300.0, 33930.0).expect("the roof");
        assert!(y > 33800.0, "{y}");
        sim.players[HUMAN].player = Player::new([33241.0, y, 38300.0]);
        sim.players[HUMAN].player.on_ground = true;
        let mut walk = Input { forward: true, ..Input::default() };
        walk.set_look(0.0, 0.0);
        for (ai, watched, held) in [(RainbowAi::Elite, false, false), (RainbowAi::Elite, true, true), (RainbowAi::Original, true, false)] {
            squad.set_ai(ai, 1);
            squad.observing = watched;
            let mut inputs = vec![walk; sim.players.len()];
            squad.keep_men_off_edges(&sim, HUMAN, &mut inputs);
            assert_eq!(!inputs[HUMAN].forward, held, "watched {watched}");
        }
        // The ladder is still his way down, from the three places beside its head. A man with no way at all stays
        assert!(down >= 3, "got down: {down}");
    }

    #[test]
    fn a_way_across_a_ladder_is_found_when_the_grid_has_ladders_and_not_when_it_has_none() {
        let Some((sim, index, map)) = cl01_ladder() else { return };
        let l = &sim.ladders[index];
        let foot = sim.players[HUMAN].player.pos;
        let roof = l.exit(End::Top, 0.0);
        let rooms = |p: V3| sim.standing_rooms(p, None).0;
        let climbing = Navigation::for_squad(&sim, map, Some(foot));
        let way = climbing.grid.path(&sim.world, foot, &rooms(foot), roof, &rooms(roof), &[]).expect("a way over the ladder");
        let tagged: Vec<_> = way.iter().filter_map(|(_, t)| t.and_then(crate::sim::nav::ladder_of)).collect();
        assert_eq!(tagged, [(index, true)], "{way:?}");
        // And back down it
        let back = climbing.grid.path(&sim.world, roof, &rooms(roof), foot, &rooms(foot), &[]).expect("a way down");
        assert!(back.iter().any(|(_, t)| t.and_then(crate::sim::nav::ladder_of) == Some((index, false))), "{back:?}");
        // The bots' grid has no ladders: any way it finds goes round by the stairs
        let walking = Navigation::for_map(&sim, map, Some(foot));
        let round = walking.grid.path(&sim.world, foot, &rooms(foot), roof, &rooms(roof), &[]);
        assert!(round.is_none_or(|w| w.iter().all(|(_, t)| t.is_none_or(|t| crate::sim::nav::ladder_of(t).is_none()))));
    }

    #[test]
    fn on_cl01_the_team_climbs_the_ladder_after_the_player_one_at_a_time_before_the_ladder_motions_and_together_under_them() {
        for rule in [false, true] {
        let Some((mut sim, index, map)) = cl01_ladder() else { return };
        sim.ladder_motions &= rule;
        let (top, yaw) = (sim.ladders[index].top, { let l = &sim.ladders[index]; l.out[0].atan2(-l.out[1]).to_degrees() });
        let mut squad = Squad::new(Some(Navigation::for_squad(&sim, map, Some(sim.players[HUMAN].player.pos))));
        let human_at = sim.players[HUMAN].player.pos;
        let members = squad.enlist_at(&mut sim, HUMAN, &[], 3);
        assert_eq!(members.len(), 3);
        let mut face = Input { run: true, ..Input::default() };
        face.set_look(yaw, 0.0);
        for _ in 0..30 {
            squad.tick(&mut sim, HUMAN, face);
        }
        assert!(sim.players[HUMAN].player.pos[1] < top - 300.0 && flat(sim.players[HUMAN].player.pos, human_at) < 20.0);
        // The player mounts and climbs; the others queue at the foot and follow, one at a time
        let mut press = face;
        press.use_key = true;
        squad.tick(&mut sim, HUMAN, press);
        assert!(sim.players[HUMAN].ladder.is_some());
        let up = Input { forward: true, ..face };
        let (mut most_on, mut on_roof_at) = (0, vec![f32::NAN; 4]);
        for _ in 0..(120.0 / TICK) as usize {
            squad.tick(&mut sim, HUMAN, up);
            // A ladder has one on it at a time
            most_on = most_on.max((0..4).filter(|&s| sim.players[s].ladder.is_some()).count());
            for s in 0..4 {
                if on_roof_at[s].is_nan() && sim.players[s].ladder.is_none() && sim.players[s].player.pos[1] > top - 10.0 {
                    on_roof_at[s] = sim.time;
                }
            }
            if on_roof_at.iter().all(|t| !t.is_nan()) {
                break;
            }
        }
        // Under `ladder_motions` nothing reserves a ladder: only a man in the way holds another
        assert!(if rule { most_on > 1 } else { most_on == 1 }, "rule {rule}: {most_on} on it at once");
        assert!(on_roof_at.iter().all(|t| !t.is_nan()), "everyone got up: {on_roof_at:?} {:?}", (0..4).map(|s| sim.players[s].player.pos).collect::<Vec<_>>());
        // The player first
        assert!(on_roof_at[1..].iter().all(|&t| t > on_roof_at[0]), "{on_roof_at:?}");
        if !rule {
            // Each member in file, each after the one before
            assert!(on_roof_at.windows(2).all(|w| w[0] < w[1]), "{on_roof_at:?}");
            let climb = (top - sim.ladders[index].bottom) / ladder_speed();
            assert!(on_roof_at[1] - on_roof_at[0] > climb * 0.8, "the second waited for the first: {on_roof_at:?}");
        }
        }
    }

    // Two men by the foot, clear of each other, each in the other's way to the point of getting on. Nothing reserves the ladder
    // and nothing queues them: a man refused goes on walking at it, so they meet, one gives way and both get up
    #[test]
    fn two_men_in_each_others_way_at_the_foot_of_a_ladder_both_get_up() {
        // With teammates walking through each other (the setting) they hold each other no more than they block each other
        for (ai, through) in [(RainbowAi::Original, false), (RainbowAi::Original, true), (RainbowAi::Elite, false), (RainbowAi::Elite, true)] {
            let Some((mut sim, index, map)) = cl01_ladder() else { return };
            if !sim.ladder_motions {
                return;
            }
            // Men meet as they do in a live game
            (sim.human_collision, sim.player_bodies) = (true, true);
            let l = sim.ladders[index].clone();
            let spot = l.mount_spot(End::Bottom);
            let beside = |d: f32| {
                let (x, z) = (spot[0] - l.out[1] * d, spot[2] + l.out[0] * d);
                [x, sim.world.ground_at(x, z, spot[1] + 61.0).expect("floor beside the foot"), z]
            };
            let (near, far) = (beside(30.0), beside(-44.0));
            let at = l.exit(End::Top, 0.0);
            let roof = sim.world.ground_at(at[0], at[2], at[1] + 61.0).expect("floor on the roof");
            let mut squad = Squad::new(Some(Navigation::for_squad(&sim, map, Some(sim.players[HUMAN].player.pos))));
            squad.set_ai(ai, 1);
            squad.walk_through = through;
            let members = squad.enlist_at(&mut sim, HUMAN, &[], 2);
            assert_eq!(members.len(), 2);
            sim.players[HUMAN].player = Player::new([at[0], roof, at[2]]);
            sim.players[members[0]].player = Player::new(near);
            sim.players[members[1]].player = Player::new(far);
            for _ in 0..(60.0 / TICK) as usize {
                squad.tick(&mut sim, HUMAN, Input::default());
                if members.iter().all(|&s| sim.players[s].ladder.is_none() && sim.players[s].player.pos[1] > l.top - 10.0) {
                    break;
                }
            }
            let ends: Vec<_> = members.iter().map(|&s| (sim.players[s].player.pos, sim.players[s].ladder)).collect();
            assert!(ends.iter().all(|(p, on)| on.is_none() && p[1] > l.top - 10.0), "{ai:?}, walking through {through}: {ends:?}, from {near:?} and {far:?}");
        }
    }

    #[test]
    fn a_man_of_the_team_looks_at_the_ladder_he_is_on_up_and_down_under_either_ai() {
        for ai in [RainbowAi::Original, RainbowAi::Elite] {
            for (end, going_up) in [(End::Bottom, true), (End::Top, false)] {
                let Some((mut sim, index, map)) = cl01_ladder() else { return };
                let mut squad = Squad::new(Some(Navigation::for_squad(&sim, map, Some(sim.players[HUMAN].player.pos))));
                squad.set_ai(ai, 1);
                let slot = squad.enlist_at(&mut sim, HUMAN, &[], 1)[0];
                let wall = crate::ladder::face_yaw(sim.ladders[index].out);
                let l = &sim.ladders[index];
                let y = (l.top + l.bottom) * 0.5;
                let at = l.stand(y, 0.0);
                // He came to it looking away from it, as from the roof
                let man = squad.members.iter_mut().find(|m| m.slot == slot).unwrap();
                man.gunner.face_now(wall + 180.0, 30.0);
                sim.players[slot].player.pos = at;
                sim.players[slot].ladder = Some(crate::ladder::OnLadder { index, phase: crate::ladder::Phase::On { y }, lateral: 0.0, going_up });
                for _ in 0..3 {
                    squad.tick(&mut sim, HUMAN, Input::default());
                    assert!(sim.players[slot].ladder.is_some());
                    let (yaw, pitch) = sim.players[slot].look;
                    let (yaw, pitch) = Input { yaw, pitch, ..Input::default() }.look();
                    assert!(angle_between(yaw, wall).abs() < 1.0 && pitch.abs() < 1.0, "{ai:?} from the {end:?}: looks {yaw} {pitch}, the ladder is at {wall}");
                }
            }
        }
    }

    /// cl01 as `cl01_ladder` has it, with the ladders the level's flagged wall strips (the vine
    /// trellis at the back door among them), and the player at the foot of the trellis; its index
    fn cl01_trellis() -> Option<(Sim, usize, &'static str)> {
        let map = "data/map/cl01/cl01.map";
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if !Path::new(map).exists() || !Path::new(model).exists() {
            return None;
        }
        let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).ok()?;
        sim.god = true;
        sim.npcs.clear();
        sim.load_ladder_walls();
        sim.set_ladder_walls(true);
        let index = sim.ladders.iter().position(|l| l.width > 500.0)?;
        let foot = sim.ladders[index].exit(End::Bottom, 0.0);
        let floor = sim.world.ground_at(foot[0], foot[2], foot[1] + 61.0)?;
        assert_eq!(sim.add_player([foot[0], floor, foot[2]]), Some(HUMAN));
        Some((sim, index, map))
    }

    #[test]
    fn a_way_over_cl01s_trellis_is_found_for_a_team_and_not_by_the_older_rule() {
        let Some((mut sim, index, map)) = cl01_trellis() else { return };
        let l = &sim.ladders[index];
        let foot = sim.players[HUMAN].player.pos;
        // The plan's own point over the lip: 71 behind the strip, over its middle
        let roof = [l.mid[0], l.top_floor, l.mid[2] - 71.5 * l.out[1]];
        let rooms = |p: V3| sim.standing_rooms(p, None).0;
        let climbing = Navigation::for_squad(&sim, map, Some(foot));
        let way = climbing.grid.path(&sim.world, foot, &rooms(foot), roof, &rooms(roof), &[]).expect("a way over the trellis");
        let new_way = way.clone();
        let tagged: Vec<_> = way.iter().filter_map(|(_, t)| t.and_then(crate::sim::nav::ladder_of)).collect();
        assert_eq!(tagged, [(index, true)], "{way:?}");
        let back = climbing.grid.path(&sim.world, roof, &rooms(roof), foot, &rooms(foot), &[]).expect("a way down");
        assert!(back.iter().any(|(_, t)| t.and_then(crate::sim::nav::ladder_of) == Some((index, false))), "{back:?}");
        // With the older rule's ladders (the two rung sets) the trellis is no way: the grid built on
        // them finds none from its foot to the roof behind it
        sim.set_ladder_walls(false);
        assert!(sim.ladders.len() == 2 && sim.ladders.iter().all(|l| l.width < 150.0));
        let old = Navigation::for_squad(&sim, map, Some(foot));
        let rooms = |p: V3| sim.standing_rooms(p, None).0;
        let way = old.grid.path(&sim.world, foot, &rooms(foot), roof, &rooms(roof), &[]);
        // Any way there is goes round, by no ladder, and a long way: the trellis way is a few legs
        let length = |w: &[(V3, Option<u32>)]| w.windows(2).map(|p| flat(p[0].0, p[1].0)).sum::<f32>();
        let old_way = way.expect("a way round by the stairs");
        assert!(old_way.iter().all(|(_, t)| t.and_then(crate::sim::nav::ladder_of).is_none()), "{old_way:?}");
        assert!(length(&old_way) > 3.0 * length(&new_way), "the way round {} against over the trellis {}", length(&old_way), length(&new_way));
    }

    #[test]
    fn a_member_stuck_behind_a_locked_door_is_never_put_past_it() {
        // cl01's pocket: a member stuck in room 106, going to a point of room 105 past the door
        // between them
        let Some((mut sim, _)) = level("cl01") else { return };
        sim.npcs.retain(|n| n.mind.is_none());
        sim.players[HUMAN].active = false;
        let feet = [24842.0, 32767.0, 32933.0];
        let goal = [25485.0, 32767.0, 33352.0];
        let nav = Navigation::for_squad_from(&sim, "data/map/cl01/cl01.map", &[feet, goal]);
        let me = sim.add_player(feet).unwrap();
        let pace = Pace { at: goal, yaw: 0.0, crouched: false, moving: true, walking: false, point: false };
        let rooms = |sim: &Sim, p: V3| sim.standing_rooms(p, None).0;
        assert!(rooms(&sim, goal).contains(&105) && rooms(&sim, feet).contains(&106), "{:?} {:?}", rooms(&sim, goal), rooms(&sim, feet));
        // With the doors open to it, it is put beside the point
        let open = relocation(&sim, Some(&nav), HUMAN, &pace, me).expect("a spot beside the point");
        assert!(rooms(&sim, open).contains(&105), "{open:?}");
        // With every door locked, never anywhere it could not walk to: not past a locked door
        for d in 0..sim.doors.len() {
            sim.gadgets.locked.push(d);
        }
        let locked: Vec<u32> = sim.doors.iter().filter_map(|d| d.portal.map(|p| p as u32)).collect();
        for spot in [relocation(&sim, Some(&nav), HUMAN, &pace, me), put_back(&sim, Some(&nav), HUMAN, &pace, me)].into_iter().flatten() {
            assert!(!rooms(&sim, spot).contains(&105), "put past the locked door at {spot:?}");
            assert!(nav.grid.reaches_past(&sim.world, feet, &rooms(&sim, feet), spot, &rooms(&sim, spot), &locked), "{spot:?}");
        }
    }

    #[test]
    fn the_bakes_grid_is_the_one_a_live_game_builds_and_not_the_one_without_the_strips() {
        let Some((first, _, map)) = cl01_trellis() else { return };
        let feet = first.players[HUMAN].player.pos;
        let build = || {
            let setup = crate::net::proto::Setup { map: map.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
            crate::net::setup::build_sim(&setup).unwrap()
        };
        let grid = |sim: &Sim| {
            Navigation::for_squad_alone(sim, map, feet, None).grid.fingerprint()
        };
        // The bake: the level built, then the live ladders
        let mut baked = build();
        baked.use_live_ladders(&[]);
        // A live game: the strips loaded when the level starts, the rule set when the team is raised
        let mut live = build();
        live.load_ladder_walls();
        live.set_ladder_walls(crate::recording::live_ladder_walls(&[]));
        assert_eq!(grid(&baked), grid(&live));
        // The level as the net's setup leaves it has the lines' ladders, and another grid
        assert_ne!(grid(&build()), grid(&live));
        // A card that turns the rule off gets the lines' grid in both (with the level's `.sht`
        // loaded in both, which the grid's ledge ways are swept on)
        let mut off = build();
        off.use_live_ladders(&["ladder_walls".to_string()]);
        let mut live_off = build();
        live_off.load_ladder_walls();
        live_off.set_ladder_walls(crate::recording::live_ladder_walls(&["ladder_walls".to_string()]));
        assert_eq!(grid(&off), grid(&live_off));
        let mut lines = build();
        lines.sht = crate::sht::read_with_planes(Path::new(map), &lines.level).ok();
        assert_eq!(grid(&off), grid(&lines));
    }

    /// A man walking along a wall strip's top to the place where he would get on it gets on as soon as the strip is in
    /// reach, whichever way he faces, and does not walk on along its edge
    #[test]
    fn a_man_on_his_way_to_a_strip_presses_use_as_soon_as_it_is_in_reach() {
        let Some((mut sim, index, map)) = cl01_trellis() else { return };
        let l = sim.ladders[index].clone();
        let foot = sim.players[HUMAN].player.pos;
        // 200 to the side of the strip's middle, and a step out of its reach
        let roof = [l.mid[0] + 200.0, l.top_floor, l.mid[2] - 70.0 * l.out[1]];
        let lead = Squad::new(Some(Navigation::for_squad(&sim, map, Some(foot))));
        let mut team = lead.sibling();
        let slots = team.raise_team(&mut sim, &[roof], 0.0);
        team.set_plan(2, &[crate::plan::steps::parse_step(&format!("MoveTo {} {} {} 0", foot[0], foot[1], foot[2]))], false);
        let mut squad = lead;
        squad.add_team(team);
        let mut on_at = None;
        run(&mut sim, &mut squad, 20.0, stand, |sim, _| {
            let p = &sim.players[slots[0]];
            if p.ladder.is_some() && on_at.is_none() {
                on_at = Some((p.player.pos[0] - l.mid[0]).abs());
            }
        });
        // (he comes into reach near the middle; 13 to the side when he walked on to the place first)
        assert!(on_at.is_some_and(|at| at > 20.0), "{on_at:?} to the side of the middle");
    }

    #[test]
    fn a_plan_leg_takes_a_team_down_cl01s_trellis() {
        let Some((mut sim, index, map)) = cl01_trellis() else { return };
        let l = &sim.ladders[index];
        let foot = sim.players[HUMAN].player.pos;
        let top = l.top_floor;
        // On the roof just behind the lip, sent to the foot of the trellis
        let roof = [l.mid[0], top, l.mid[2] - 71.5 * l.out[1]];
        let lead = Squad::new(Some(Navigation::for_squad(&sim, map, Some(foot))));
        let mut team = lead.sibling();
        let slots = team.raise_team(&mut sim, &[roof], 0.0);
        let step = crate::plan::steps::parse_step(&format!("MoveTo {} {} {} 0", foot[0], foot[1], foot[2]));
        team.set_plan(2, &[step], false);
        let mut squad = lead;
        squad.add_team(team);
        // The player stands clear of the trellis's foot: a man there holds a climber above him
        let out = sim.ladders[index].out;
        sim.players[HUMAN].player.pos = [foot[0] + 150.0 * out[0], foot[1], foot[2] + 150.0 * out[1]];
        let man = slots[0];
        assert!(sim.players[man].player.pos[1] > foot[1] + 300.0, "he starts up on the roof");
        let mut climbed = false;
        run(&mut sim, &mut squad, 60.0, stand, |sim, _| climbed |= sim.players[man].ladder.is_some());
        let at = sim.players[man].player.pos;
        assert!(climbed, "he took the ladder");
        assert!((at[1] - foot[1]).abs() < 60.0 && flat(at, foot) < 150.0, "he ends at its foot: {at:?} against {foot:?}");
    }

    #[test]
    fn a_ladder_the_grid_is_told_not_to_link_is_not_crossed_by_it() {
        let Some((mut sim, index, map)) = cl01_trellis() else { return };
        let (foot, roof) = (sim.ladders[index].exit(End::Bottom, 0.0), [sim.ladders[index].mid[0], sim.ladders[index].top_floor, sim.ladders[index].mid[2] - 71.5 * sim.ladders[index].out[1]]);
        let crosses = |sim: &Sim| {
            let nav = Navigation::for_squad(sim, map, Some(foot));
            let rooms = |p: V3| sim.standing_rooms(p, None).0;
            let way = nav.grid.path(&sim.world, foot, &rooms(foot), roof, &rooms(roof), &[]);
            way.iter().flatten().any(|(_, t)| t.and_then(crate::sim::nav::ladder_of).is_some_and(|(i, _)| i == index))
        };
        assert!(crosses(&sim), "linked: the way is over the trellis");
        sim.ladders[index].linked = false;
        assert!(!crosses(&sim), "not linked: the grid does not cross it");
    }

    #[test]
    fn the_walk_grid_crosses_only_the_strips_a_ladder_line_meets_not_cl01s_scenery_rungs() {
        let Some((sim, trellis, map)) = cl01_trellis() else { return };
        let names: Vec<_> = sim.ladders.iter().map(|l| (l.mid[0].round(), l.width.round(), l.linked)).collect();
        // The trellis and the two ladders up the west side have lines named for them; the rung sets at
        // x 23741 have none
        assert!(sim.ladders[trellis].linked, "{names:?}");
        let scenery: Vec<usize> = (0..sim.ladders.len()).filter(|&k| (sim.ladders[k].mid[0] - 23741.0).abs() < 5.0).collect();
        assert_eq!(scenery.len(), 2, "{names:?}");
        assert!(scenery.iter().all(|&k| !sim.ladders[k].linked), "{names:?}");
        assert_eq!(sim.ladders.iter().filter(|l| l.linked).count(), 3, "{names:?}");
        // And so the grid has a way over each linked one and none over the scenery
        let nav = Navigation::for_squad(&sim, map, Some(sim.players[HUMAN].player.pos));
        let rooms = |p: V3| sim.standing_rooms(p, None).0;
        for &k in &scenery {
            let l = &sim.ladders[k];
            let (foot, roof) = (l.mount_spot(End::Bottom), l.mount_spot(End::Top));
            let way = nav.grid.path(&sim.world, foot, &rooms(foot), roof, &rooms(roof), &[]);
            let crosses = way.iter().flatten().any(|(_, t)| t.and_then(crate::sim::nav::ladder_of).is_some_and(|(i, _)| i == k));
            assert!(!crosses, "the grid crosses scenery rungs {k}: {way:?}");
        }
    }

    #[test]
    fn on_cl01_the_team_climbs_the_trellis_after_the_player_one_at_a_time_before_the_ladder_motions_and_together_under_them() {
        for rule in [false, true] {
        let Some((mut sim, index, map)) = cl01_trellis() else { return };
        sim.ladder_motions &= rule;
        let (top, yaw) = (sim.ladders[index].top_floor, { let l = &sim.ladders[index]; l.out[0].atan2(-l.out[1]).to_degrees() });
        let mut squad = Squad::new(Some(Navigation::for_squad(&sim, map, Some(sim.players[HUMAN].player.pos))));
        let members = squad.enlist_at(&mut sim, HUMAN, &[], 3);
        assert_eq!(members.len(), 3);
        let mut face = Input { run: true, ..Input::default() };
        face.set_look(yaw, 0.0);
        for _ in 0..30 {
            squad.tick(&mut sim, HUMAN, face);
        }
        let mut press = face;
        press.use_key = true;
        squad.tick(&mut sim, HUMAN, press);
        assert!(sim.players[HUMAN].ladder.is_some());
        let up = Input { forward: true, ..face };
        let (mut most_on, mut on_roof_at) = (0, vec![f32::NAN; 4]);
        for _ in 0..(120.0 / TICK) as usize {
            squad.tick(&mut sim, HUMAN, up);
            most_on = most_on.max((0..4).filter(|&s| sim.players[s].ladder.is_some()).count());
            for s in 0..4 {
                if on_roof_at[s].is_nan() && sim.players[s].ladder.is_none() && sim.players[s].player.pos[1] > top - 10.0 {
                    on_roof_at[s] = sim.time;
                }
            }
            if on_roof_at.iter().all(|t| !t.is_nan()) {
                break;
            }
        }
        assert!(on_roof_at.iter().all(|t| !t.is_nan()), "everyone got up: {on_roof_at:?} {:?}", (0..4).map(|s| sim.players[s].player.pos).collect::<Vec<_>>());
        eprintln!("trellis: most on it at once {most_on}, on the roof at {on_roof_at:?}");
        if !rule {
            // One at a time: a follower waits behind the one ahead until he is off, so each is on the roof after the one
            // before and never two are on the wall at once
            assert_eq!(most_on, 1, "one at a time");
            assert!(on_roof_at.windows(2).all(|w| w[0] < w[1]), "{on_roof_at:?}");
        }
        }
    }

    #[test]
    fn on_rm05_a_tap_on_the_airliners_door_up_the_stairs_is_a_place_to_go_not_nothing() {
        // A test-run mark: the player at the foot of the boarding stairs, the crosshair on the door
        // at their top, some 800 units up
        let map = "data/map/rm05/rm05.map";
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if !Path::new(map).exists() || !Path::new(model).exists() {
            eprintln!("SKIPPED: no rm05 data");
            return;
        }
        let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).expect("rm05");
        let feet = [35693.293, 32067.0, 36704.895];
        let eye = [feet[0], feet[1] + 165.0, feet[2]];
        let dir = [0.9265839, 0.36275575, -0.099250495];
        let nav = Navigation::for_squad(&sim, map, Some(feet));
        let point = resolve_go_point(&sim, Some(&nav), eye, dir, feet, 263.5).expect("a point by the door");
        assert!(point[1] > feet[1] + GO_ABOVE && point[1] <= feet[1] + GO_ABOVE_ROUTED, "{point:?}");
        // With no grid to route by, as high as that is still too high
        assert_eq!(resolve_go_point(&sim, None, eye, dir, feet, 263.5), None);
    }

    #[test]
    fn on_cl01_the_team_follows_the_player_down_the_ladder_from_the_top() {
        for rule in [false, true] {
        let Some((mut sim, index, map)) = cl01_ladder() else { return };
        sim.ladder_motions &= rule;
        let l = sim.ladders[index].clone();
        // The player on the roof, back from the lip, facing the drop
        let at = l.exit(End::Top, 0.0);
        let roof = sim.world.ground_at(at[0], at[2], at[1] + 61.0).expect("floor on the roof");
        sim.players[HUMAN].player = Player::new([at[0], roof, at[2]]);
        let yaw = (-l.out[0]).atan2(l.out[1]).to_degrees();
        let mut squad = Squad::new(Some(Navigation::for_squad(&sim, map, Some([at[0], roof, at[2]]))));
        assert_eq!(squad.enlist_at(&mut sim, HUMAN, &[], 3).len(), 3);
        let mut face = Input { run: true, ..Input::default() };
        face.set_look(yaw, 0.0);
        for _ in 0..30 {
            squad.tick(&mut sim, HUMAN, face);
        }
        assert_eq!(sim.ladder_target(HUMAN).map(|t| (t.0, t.1)), Some((index, End::Top)), "{:?}", sim.players[HUMAN].player);
        let mut press = face;
        press.use_key = true;
        squad.tick(&mut sim, HUMAN, press);
        assert!(sim.players[HUMAN].ladder.is_some());
        // His view is left square to the wall as he gets off, so back still held walks him clear of the ladder's foot
        let mut down = Input { back: true, ..face };
        down.set_look(sim.held_yaw(HUMAN).unwrap_or(yaw), 0.0);
        let (mut most_on, mut down_at) = (0, vec![f32::NAN; 4]);
        for _ in 0..(150.0 / TICK) as usize {
            squad.tick(&mut sim, HUMAN, down);
            most_on = most_on.max((0..4).filter(|&s| sim.players[s].ladder.is_some()).count());
            for s in 0..4 {
                if down_at[s].is_nan() && sim.players[s].ladder.is_none() && sim.players[s].player.pos[1] < l.bottom + 10.0 {
                    down_at[s] = sim.time;
                }
            }
            if down_at.iter().all(|t| !t.is_nan()) {
                break;
            }
        }
        assert!(rule || most_on == 1, "one at a time before the rule: {most_on}");
        assert!(down_at.iter().all(|t| !t.is_nan()), "everyone got down: {down_at:?} {:?}", (0..4).map(|s| sim.players[s].player.pos).collect::<Vec<_>>());
        assert!(rule || down_at.windows(2).all(|w| w[0] < w[1]), "{down_at:?}");
        }
    }

    #[test]
    fn a_member_waits_for_a_ladder_someone_is_on_but_gives_up_waiting_after_a_while_and_is_not_called_stuck() {
        let Some((mut sim, index, map)) = cl01_ladder() else { return };
        // Before `ladder_motions`; under it nothing is waited for
        sim.ladder_motions = false;
        let mut squad = Squad::new(Some(Navigation::for_squad(&sim, map, Some(sim.players[HUMAN].player.pos))));
        assert_eq!(squad.enlist_at(&mut sim, HUMAN, &[], 1).len(), 1);
        let yaw = { let l = &sim.ladders[index]; l.out[0].atan2(-l.out[1]).to_degrees() };
        let mut face = Input { run: true, ..Input::default() };
        face.set_look(yaw, 0.0);
        let mut press = face;
        press.use_key = true;
        for _ in 0..30 {
            squad.tick(&mut sim, HUMAN, face);
        }
        // The player gets on and hangs there, not climbing
        squad.tick(&mut sim, HUMAN, press);
        let mut stuck_told = false;
        let mut tried_at = None;
        for _ in 0..(40.0 / TICK) as usize {
            squad.tick(&mut sim, HUMAN, face);
            stuck_told |= squad.events.iter().any(|e| matches!(e, AiEvent::MemberStuck { .. }));
            squad.events.clear();
            if tried_at.is_none() && sim.players[1].message.0 == "LADDER IN USE" {
                tried_at = Some(sim.time);
            }
        }
        // It waited out the watchdog at the foot, then tried and was refused: never on the ladder
        let tried = tried_at.expect("it tried the ladder after the wait");
        assert!(tried > crate::net::tactics::LADDER_WAIT && tried < crate::net::tactics::LADDER_WAIT + 8.0, "tried at {tried}");
        assert!(sim.players[1].ladder.is_none() && sim.ladder_busy(index, 1));
        assert!(!stuck_told, "waiting for a ladder is not being stuck");
    }


    fn ladder_speed() -> f32 {
        crate::ladder::speed(true)
    }

    // The tactical maps and the team's record (`tactical_on`)

    #[test]
    fn with_tactical_maps_off_nothing_is_built() {
        let (mut sim, mut squad) = room(3);
        assert!(!squad.tactical_on, "off by default");
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        assert!(squad.tactical().is_none() && squad.sightings().is_none());
        assert_eq!(squad.team_sightings().count(), 0);
        assert_eq!(squad.builds, 0);
        assert!(squad.sensed.is_empty());
    }

    /// The maps made while the game loads are the ones the first tick takes
    #[test]
    fn tactical_maps_made_ready_are_not_made_in_the_first_tick() {
        let (mut sim, mut squad) = room(3);
        squad.tactical_on = true;
        let made = || crate::sim::tactical::MAPS_MADE.with(|n| n.get());
        let before = made();
        squad.ready_tactical(&sim);
        assert_eq!(made() - before, 1);
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        assert_eq!((made() - before, squad.builds), (1, 1));
        assert!(squad.tactical().is_some());
    }

    #[test]
    fn with_tactical_maps_on_the_demo_maps_build_once() {
        let (mut sim, mut squad) = room(3);
        squad.tactical_on = true;
        run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
        assert_eq!(squad.builds, 1);
        let t = squad.tactical().expect("built");
        assert!(!t.maps.mesh.polys.is_empty());
        assert!(t.cover.points.iter().any(|c| c.probes.is_some()), "the cover scan ran");
        assert!(squad.sightings().is_some());
        assert_eq!(squad.team_sightings().count(), 1);
        // Two builds of the demo's maps are the same
        let again = Tactical::build(&sim, &squad.nav.as_ref().unwrap().grid);
        assert_eq!(again.fingerprint(), t.maps.fingerprint());
    }

    #[test]
    fn turning_tactical_maps_off_drops_all_requests() {
        use crate::sim::tactical::planner::{LineQuery, PathRequest, PathState};
        let (mut sim, mut squad) = room(3);
        assert!(squad.planner_mut().is_none(), "nothing is asked before the maps are on");
        squad.tactical_on = true;
        run(&mut sim, &mut squad, 0.2, stand, |_, _| {});
        let feet = sim.players[squad.members()[0].slot].player.pos;
        let human = sim.players[HUMAN].player.pos;
        let by = squad.members()[0].slot;
        let path = squad.planner_mut().expect("asked while on").ask(PathRequest { id: 0, from: feet, to: human, by });
        let eyes = [sim.world.params().eye(true), sim.world.params().eye(false)];
        let line = squad.lines_mut().unwrap().ask(LineQuery::Exposure { feet, eyes, threats: Vec::new() });
        // Asked and answered while on
        run(&mut sim, &mut squad, 0.5, stand, |_, _| {});
        assert!(matches!(squad.planner().unwrap().state(path), PathState::Done(_)), "{:?}", squad.planner().unwrap().state(path));
        assert!(squad.lines().unwrap().answer(line).is_some());
        // Asked, then the maps turned off before an answer: all dropped
        let path = squad.planner_mut().unwrap().ask(PathRequest { id: 0, from: human, to: feet, by: HUMAN });
        let line = squad.lines_mut().unwrap().ask(LineQuery::Exposure { feet: human, eyes, threats: Vec::new() });
        squad.tactical_on = false;
        run(&mut sim, &mut squad, 0.1, stand, |_, _| {});
        assert!(squad.planner().is_none() && squad.lines().is_none(), "nothing is asked while off");
        assert_eq!(squad.planner.waiting(), 0);
        assert_eq!(squad.planner.state(path), &PathState::Failed);
        assert_eq!(squad.lines.waiting(), 0);
        assert!(squad.lines.answer(line).is_none());
        assert_eq!(squad.planner.searches(), 0);
        assert!(squad.tactical_planning().is_none());
        // On again: the queue starts empty
        squad.tactical_on = true;
        run(&mut sim, &mut squad, 0.1, stand, |_, _| {});
        assert_eq!(squad.planner().unwrap().waiting(), 0);
        assert_eq!(squad.planner().unwrap().state(path), &PathState::Failed);
    }

    // Each member's seniority for passing people (`Sim::human_collision`): the man the player plays is
    // first (0), the members after him by their place in the file; while the player watches, his man is
    // one of the members and the first of them is 1
    #[test]
    fn each_member_is_ranked_by_his_place_in_the_file_behind_the_man_the_player_plays() {
        let (mut sim, mut squad) = room(3);
        sim.human_collision = true;
        squad.tick(&mut sim, HUMAN, Input::default());
        let ranks: Vec<u32> = squad.members().iter().map(|m| sim.players[m.slot].people.rank).collect();
        assert_eq!(ranks, vec![2, 3, 4]);
        assert_eq!(sim.players[HUMAN].people.rank, 0);
        assert!(squad.observe(&mut sim, HUMAN).is_some());
        squad.tick(&mut sim, HUMAN, Input::default());
        let mut ranks: Vec<u32> = sim.players.iter().filter(|p| p.active && p.ai_played).map(|p| p.people.rank).collect();
        ranks.sort();
        assert_eq!(ranks, vec![1, 2, 3, 4]);
    }

    #[test]
    fn a_teammate_down_is_told_to_the_record_and_the_telemetry() {
        let (mut sim, mut squad) = room(3);
        squad.tactical_on = true;
        run(&mut sim, &mut squad, 0.5, stand, |_, _| {});
        let slot = squad.members()[1].slot;
        let at = sim.players[slot].player.pos;
        let kill = Event::Kill { killer: None, victim: slot, cause: crate::sim::Cause::Terrorist, killer_joined: 0, victim_joined: 0, killer_name: String::new(), victim_name: String::new() };
        squad.events.clear();
        squad.sense_hits(&sim, HUMAN, &[kill]);
        squad.keep_records(&sim);
        let told: Vec<&AiEvent> = squad.events.iter().filter(|e| matches!(e, AiEvent::Contact { .. })).collect();
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(matches!(told[0], AiEvent::Contact { what: "man_down", by: Some(s), at: p, contact: None, .. } if *s == slot && *p == at), "{told:?}");
        assert!(squad.sightings().unwrap().contacts().is_empty(), "a man down is no contact");
    }

    /// rm05 with one of its mission's terrorists in sight of the player and three members beside
    /// them, and a second terrorist near but behind a wall; the player at `HUMAN`. None without
    /// the data. (The sim, the squad, the terrorist in sight, the one behind the wall.)
    fn rm05_contact() -> Option<(Sim, Squad, usize, usize)> {
        let (mut sim, _) = rm05()?;
        let map = "data/map/rm05/rm05.map";
        let t = sim.npcs.iter().position(|n| n.mind.is_some()).expect("rm05 has terrorists");
        let (floor, at) = (sim.npcs[t].floor, sim.npcs[t].pos);
        sim.npcs = vec![sim.npcs[t].clone()];
        let params = *sim.world.params();
        let aim = [at[0], floor + 0.65 * params.body_height(false), at[2]];
        let clear = |sim: &Sim, from: V3, to: V3| sim.bot_sight_reach(from, to) >= dist3(from, to) - 30.0 && sim.shot_reach(from, to) >= dist3(from, to) - 30.0;
        let spot = (0..24).flat_map(|a| [400.0, 600.0, 250.0].map(|r| (a as f32 * 15.0, r))).find_map(|(deg, reach)| {
            let way = horizontal(deg);
            let (x, z) = (at[0] + way[0] * reach, at[2] + way[2] * reach);
            let y = sim.world.ground_at(x, z, floor + 45.0).filter(|y| (y - floor).abs() < 45.0)?;
            let spot = [x, y, z];
            (sim.world.wall_clearance(&Player::new(spot)) >= 0.0 && clear(&sim, [x, y + params.eye(false), z], aim)).then_some(spot)
        }).expect("a clear view of the terrorist");
        // Behind a wall: blocked from the spot and from all round it where the members stand
        let around: Vec<V3> = std::iter::once(spot).chain((0..8).map(|k| {
            let w = horizontal(45.0 * k as f32);
            [spot[0] + w[0] * 200.0, spot[1], spot[2] + w[2] * 200.0]
        })).map(|p| [p[0], p[1] + params.eye(false), p[2]]).collect();
        let hidden = (0..24).flat_map(|a| [300.0, 450.0, 600.0, 800.0].map(|r| (a as f32 * 15.0, r))).find_map(|(deg, reach)| {
            let way = horizontal(deg);
            let (x, z) = (spot[0] + way[0] * reach, spot[2] + way[2] * reach);
            let y = sim.world.ground_at(x, z, spot[1] + 45.0).filter(|y| (y - spot[1]).abs() < 45.0)?;
            let feet = [x, y, z];
            let chest = [x, y + 0.65 * params.body_height(false), z];
            let head = [x, y + params.eye(false), z];
            let walled = around.iter().all(|&e| sim.bot_sight_reach(e, chest) < dist3(e, chest) - 100.0 && sim.bot_sight_reach(e, head) < dist3(e, head) - 100.0
                && sim.shot_reach(e, chest) < dist3(e, chest) - 100.0);
            (sim.world.wall_clearance(&Player::new(feet)) >= 0.0 && walled).then_some(feet)
        }).expect("a place behind a wall near the spot");
        let mut npc = terrorist_at(hidden);
        npc.floor = hidden[1];
        sim.npcs.push(npc);
        sim.players[HUMAN].player = Player::new(spot);
        let mut toward = Input::default();
        toward.set_look(yaw_of(sub(aim, sim.eye(HUMAN))), 0.0);
        sim.players[HUMAN].look = (toward.yaw, toward.pitch);
        let mut squad = Squad::new(Some(Navigation::for_squad(&sim, map, Some(spot))));
        assert_eq!(squad.enlist(&mut sim, HUMAN, &[], 3).len(), 3);
        Some((sim, squad, 0, 1))
    }

    /// The player holds still, looking where they look
    fn hold(sim: &Sim) -> Input {
        stand(sim)
    }

    /// Every terrorist each member has in sight now
    fn in_sight(sim: &Sim, squad: &Squad) -> Vec<(usize, usize)> {
        squad.members().iter().filter(|m| alive(sim, m.slot)).flat_map(|m| m.seen().iter().map(move |&n| (m.slot, n))).collect()
    }

    #[test]
    fn tactical_maps_on_plays_exactly_as_off() {
        let Some((mut off_sim, mut off)) = rm05_contact().map(|(s, q, _, _)| (s, q)) else { return };
        let (mut on_sim, mut on, _, hidden) = rm05_contact().unwrap();
        on.tactical_on = true;
        assert_eq!(off_sim.checksum(), on_sim.checksum());
        let mut told: Vec<&'static str> = Vec::new();
        // The paths and lines asked of the maps while on, three a second each: answered, and read
        // by nothing
        let (mut paths, mut lines) = (Vec::new(), Vec::new());
        let mut rng = 0x1234_5678u64;
        for tick in 0..1800 {
            if tick % 20 == 0 {
                use crate::sim::tactical::planner::{LineQuery, PathRequest};
                use crate::sim::tactical::exposure::Threat;
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let to = {
                    let grid = &on.nav.as_ref().unwrap().grid;
                    grid.at((rng >> 33) as u32 % grid.len() as u32)
                };
                let m = on.members()[(rng >> 20) as usize % on.members().len()].slot;
                let feet = on_sim.players[m].player.pos;
                if let Some(p) = on.planner_mut() {
                    paths.push(p.ask(PathRequest { id: 0, from: feet, to, by: m }));
                }
                let params = *on_sim.world.params();
                let threat = Threat { eye: [to[0], to[1] + params.eye(false), to[2]], firsthand: true };
                if let Some(l) = on.lines_mut() {
                    lines.push(l.ask(LineQuery::Exposure { feet, eyes: [params.eye(true), params.eye(false)], threats: vec![threat] }));
                    lines.push(l.ask(LineQuery::Cover { near: feet, within: 600.0, threats: vec![threat.eye], k: 4 }));
                }
            }
            // Halfway, the same shot from behind the wall and a member down, told to both squads,
            // so every path of the record runs (the game itself is not told: it plays on as it was)
            if tick == 900 {
                let made = synthetic_shot_and_loss(&off_sim, &off, hidden);
                assert_eq!(made, synthetic_shot_and_loss(&on_sim, &on, hidden));
                off.pending.extend(made.clone());
                on.pending.extend(made);
            }
            { let input = hold(&off_sim); off.tick(&mut off_sim, HUMAN, input); }
            { let input = hold(&on_sim); on.tick(&mut on_sim, HUMAN, input); }
            assert_eq!(off_sim.checksum(), on_sim.checksum(), "tick {tick}");
            assert_eq!(off.inputs, on.inputs, "tick {tick}");
            told.extend(on.events.drain(..).filter_map(|e| match e {
                AiEvent::Contact { what, how, .. } => Some(if what == "new" { how.unwrap_or("new") } else { what }),
                _ => None,
            }));
            off.events.clear();
        }
        assert_eq!(on.builds, 1);
        let planner = on.planner().unwrap();
        let ways = paths.iter().filter(|&&id| matches!(planner.state(id), crate::sim::tactical::planner::PathState::Done(_) | crate::sim::tactical::planner::PathState::Closest(..))).count();
        let answers = lines.iter().filter(|&&id| on.lines().unwrap().answer(id).is_some()).count();
        println!("rm05 on==off: {} paths asked, {ways} still held answered; {} line questions, {answers} answered", paths.len(), lines.len());
        assert!(ways > 0 && answers > 0, "the planner and the lines ran");
        let count = |k: &str| told.iter().filter(|&&t| t == k).count();
        println!("rm05 on==off: contact events seen={} heard={} shot_from={} shot_at={} man_down={} lost={} forgot={}",
            count("seen"), count("heard"), count("shot_from"), count("shot_at"), count("man_down"), count("lost"), count("forgot"));
        for k in ["seen", "heard", "shot_at", "man_down"] {
            assert!(count(k) > 0, "the {k} path never ran: {told:?}");
        }
        assert!(off.tactical().is_none() && off.sightings().is_none());
    }

    /// The events of a terrorist behind the wall firing at the first member standing (its gun's
    /// sound and the shot) and of the last member going down, made up for the squad to hear
    fn synthetic_shot_and_loss(sim: &Sim, squad: &Squad, hidden: usize) -> Vec<Event> {
        let n = &sim.npcs[hidden];
        let muzzle = [n.pos[0], n.floor + sim.world.params().eye(false), n.pos[2]];
        let m = squad.members().iter().find(|m| alive(sim, m.slot)).unwrap().slot;
        let body = sim.players[m].player.pos;
        let down = squad.members().last().unwrap().slot;
        vec![
            Event::Sound { name: "gun.wav".to_string(), at: Some(n.pos), gain: 1.0, by: Some(crate::sim::SoundBy::Npc(hidden)) },
            Event::CharacterShot { npc: hidden, start: muzzle, end: [body[0], body[1] + 100.0, body[2]] },
            Event::Kill { killer: None, victim: down, cause: crate::sim::Cause::Terrorist, killer_joined: 0, victim_joined: 0, killer_name: String::new(), victim_name: String::new() },
        ]
    }

    #[test]
    fn the_team_store_holds_only_what_members_sensed() {
        let Some((mut sim, mut squad, seen, hidden)) = rm05_contact() else { return };
        squad.tactical_on = true;
        let mut found = false;
        for tick in 0..300 {
            { let input = hold(&sim); squad.tick(&mut sim, HUMAN, input); }
            let sight = in_sight(&sim, &squad);
            assert!(sight.iter().all(|&(_, n)| n != hidden), "tick {tick}: a member sees the terrorist behind the wall: {sight:?}");
            let store = squad.sightings().unwrap();
            for c in store.contacts() {
                assert_ne!(c.npc, Some(hidden), "tick {tick}: {c:?}");
                // A named contact was named by a member's sight
                if c.npc.is_some() {
                    assert_eq!(c.how, Sense::Seen, "{c:?}");
                    assert!(c.samples.iter().all(|s| squad.members().iter().any(|m| m.slot == s.2)), "{c:?}");
                }
            }
            if let Some(c) = store.contacts().iter().find(|c| c.npc == Some(seen)) {
                assert!(squad.members().iter().any(|m| m.slot == c.samples[0].2), "{c:?}");
                found = true;
            }
        }
        assert!(found, "the terrorist in sight was never recorded");
    }

    #[test]
    fn a_shot_from_an_unseen_terrorist_is_stored_as_a_line_not_the_shooter() {
        let Some((mut sim, mut squad, _, hidden)) = rm05_contact() else { return };
        squad.tactical_on = true;
        run(&mut sim, &mut squad, 0.5, hold, |_, _| {});
        let m = squad.members().iter().find(|m| alive(&sim, m.slot)).unwrap().slot;
        let n = &sim.npcs[hidden];
        let start = [n.pos[0], n.floor + sim.world.params().eye(false), n.pos[2]];
        let feet = sim.players[m].player.pos;
        let end = [feet[0] + 10.0, feet[1] + 100.0, feet[2]];
        let eye = sim.eye(m);
        // A fresh record, so the shot is not dropped into the contact in sight
        squad.sightings = Some(SightingStore::new());
        squad.sense_hits(&sim, HUMAN, &[Event::CharacterShot { npc: hidden, start, end }]);
        let store = squad.sightings().unwrap();
        assert_eq!(store.contacts().len(), 1, "{:?}", store.contacts());
        let shot_from = &store.contacts()[0];
        assert_eq!((shot_from.npc, shot_from.how), (None, Sense::ShotFrom), "the shooter is named: {shot_from:?}");
        assert_eq!(shot_from.samples[0].2, m);
        let at = shot_from.samples.last().unwrap().1;
        // On the line from the member's eye toward the shot's start (across the floor: it is kept
        // at the floor under that point), short of the wall between
        let d = [start[0] - eye[0], 0.0, start[2] - eye[2]];
        let l = length(d);
        let u = d.map(|v| v / l);
        let q = [at[0] - eye[0], 0.0, at[2] - eye[2]];
        let along = q[0] * u[0] + q[2] * u[2];
        let off_line = length(sub(q, u.map(|v| v * along)));
        assert!(sim.world.ground_at(at[0], at[2], at[1] + 1.0).is_some_and(|y| (y - at[1]).abs() < 1.0), "not on a floor: {at:?}");
        assert!(off_line <= 1.0, "{off_line} off the line: {shot_from:?}");
        assert!(along >= -1.0 && along <= l + 1.0, "{along} of {l}");
        assert!(along < l - 50.0, "the shooter's own place: {along} of {l}");
        let shot_at: Vec<StoreEvent> = squad.sightings.as_mut().unwrap().take_events().into_iter().filter(|e| matches!(e, StoreEvent::ShotAt { .. })).collect();
        assert!(matches!(shot_at.as_slice(), [StoreEvent::ShotAt { member, .. }] if *member == m), "{shot_at:?}");
    }

    #[test]
    fn contact_events_reach_the_telemetry() {
        let Some((mut sim, mut squad, seen, _)) = rm05_contact() else { return };
        squad.tactical_on = true;
        let mut told = Vec::new();
        for _ in 0..600 {
            { let input = hold(&sim); squad.tick(&mut sim, HUMAN, input); }
            told.extend(squad.events.drain(..).filter(|e| matches!(e, AiEvent::Contact { .. })));
        }
        let new = told.iter().find(|e| matches!(e, AiEvent::Contact { what: "new", npc: Some(n), how: Some("seen"), .. } if *n == seen)).expect("a new contact");
        let AiEvent::Contact { by: Some(by), team, .. } = new else { unreachable!() };
        assert!(squad.members().iter().any(|m| m.slot == *by), "{new:?}");
        assert_eq!(*team, squad.team.number);
        assert!(new.to_json().contains("\"event\":\"contact\""), "{}", new.to_json());
    }

    #[test]
    fn turning_tactical_maps_on_mid_game_builds_once_and_changes_nothing() {
        let Some((mut off_sim, mut off)) = rm05_contact().map(|(s, q, _, _)| (s, q)) else { return };
        let (mut sim, mut squad, ..) = rm05_contact().unwrap();
        let mut frozen = None;
        for tick in 0..1800 {
            if tick == 600 {
                squad.tactical_on = true;
            }
            if tick == 1200 {
                squad.tactical_on = false;
                frozen = Some(squad.team_sightings().map(|(n, s)| (n, s.fingerprint())).collect::<Vec<_>>());
            }
            { let input = hold(&off_sim); off.tick(&mut off_sim, HUMAN, input); }
            { let input = hold(&sim); squad.tick(&mut sim, HUMAN, input); }
            assert_eq!(off_sim.checksum(), sim.checksum(), "tick {tick}");
            assert_eq!(off.inputs, squad.inputs, "tick {tick}");
            if tick < 600 {
                assert!(squad.tactical().is_none(), "tick {tick}");
            } else {
                assert!(squad.tactical().is_some(), "tick {tick}: built the first tick it is on");
            }
        }
        assert_eq!(squad.builds, 1);
        let after: Vec<_> = squad.team_sightings().map(|(n, s)| (n, s.fingerprint())).collect();
        assert_eq!(Some(after), frozen, "the record changed with the setting off");
        // Nothing is scanned with it off
        let scanned = |s: &Squad| s.tactical().unwrap().cover.points.iter().filter(|c| c.probes.is_some()).count();
        let n = scanned(&squad);
        { let input = hold(&sim); squad.tick(&mut sim, HUMAN, input); }
        assert_eq!(scanned(&squad), n);
    }

    #[test]
    fn a_takeover_keeps_the_teams_contacts() {
        let Some((mut sim, mut squad, _, hidden)) = rm05_contact() else { return };
        squad.tactical_on = true;
        let mut ticks = 0;
        while squad.sightings().is_none_or(|s| s.contacts().is_empty()) {
            { let input = hold(&sim); squad.tick(&mut sim, HUMAN, input); }
            ticks += 1;
            assert!(ticks < 600, "no contact");
        }
        let before = squad.sightings().unwrap().fingerprint();
        let ids: Vec<u32> = squad.sightings().unwrap().contacts().iter().map(|c| c.id).collect();
        sim.players[HUMAN].hp = 0.0;
        let to = squad.hand_over(&mut sim, HUMAN).expect("a member takes over");
        assert_eq!(squad.sightings().unwrap().fingerprint(), before, "the takeover changed the record");
        // The new player's senses feed the same record: shot at from behind the wall
        let n = &sim.npcs[hidden];
        let start = [n.pos[0], n.floor + sim.world.params().eye(false), n.pos[2]];
        let feet = sim.players[to].player.pos;
        let taken = sim.time;
        squad.sense_hits(&sim, to, &[Event::CharacterShot { npc: hidden, start, end: [feet[0], feet[1] + 90.0, feet[2]] }]);
        let store = squad.sightings.as_mut().unwrap();
        assert!(ids.iter().all(|id| store.contacts().iter().any(|c| c.id == *id)), "a contact was lost");
        let shot_at: Vec<StoreEvent> = store.take_events().into_iter().filter(|e| matches!(e, StoreEvent::ShotAt { .. })).collect();
        assert!(matches!(shot_at.as_slice(), [StoreEvent::ShotAt { member, .. }] if *member == to), "the new player's shot-at: {shot_at:?}");
        // And the members still sense into it, the new player leading
        for _ in 0..30 {
            let (yaw, pitch) = sim.players[to].look;
            squad.tick(&mut sim, to, Input { yaw, pitch, run: true, ..Input::default() });
        }
        let store = squad.sightings().unwrap();
        assert!(store.contacts().iter().any(|c| c.samples.iter().any(|s| s.0 > taken && s.2 != to && squad.members().iter().any(|m| m.slot == s.2))),
            "no member sensed into the record after the takeover: {:?}", store.contacts());
    }

    #[test]
    fn the_cover_scan_runs_a_slice_a_tick() {
        use crate::sim::tactical::cover::RAYS_PER_POINT;
        let Some((mut sim, mut squad, ..)) = rm05_contact() else { return };
        squad.tactical_on = true;
        let scanned = |s: &Squad| s.tactical().map_or(0, |t| t.cover.points.iter().filter(|c| c.probes.is_some()).count());
        let mut last = 0;
        for tick in 0..240 {
            let done = squad.tactical().is_some_and(|t| t.cover.complete());
            { let input = hold(&sim); squad.tick(&mut sim, HUMAN, input); }
            let now = scanned(&squad);
            assert!((now - last) * RAYS_PER_POINT <= COVER_RAYS_PER_TICK, "tick {tick}: {} points", now - last);
            assert!(done || now > last, "tick {tick}: the scan stalled at {now}");
            last = now;
        }
    }

    // Fix round 1: whose sounds, where a sound is kept, and the paths the on==off tests cross

    /// A point of the demo room more than 200 across the floor from the player and every member
    fn away_from_the_team(sim: &Sim, squad: &Squad) -> V3 {
        let (hx, hz) = (crate::demo::WIDTH / 2.0 - 60.0, crate::demo::DEPTH / 2.0 - 60.0);
        let ours: Vec<V3> = squad.members().iter().map(|m| sim.players[m.slot].player.pos).chain([sim.players[HUMAN].player.pos]).collect();
        [[-hx, 0.0, -hz], [hx, 0.0, -hz], [-hx, 0.0, hz], [hx, 0.0, hz]].into_iter()
            .find(|p| ours.iter().all(|o| flat(*o, *p) > 200.0)).expect("a corner away from the team")
    }

    #[test]
    fn sounds_an_operative_made_are_no_contacts() {
        use crate::sim::SoundBy;
        let (mut sim, mut squad) = room(3);
        squad.tactical_on = true;
        run(&mut sim, &mut squad, 0.5, stand, |_, _| {});
        let at = away_from_the_team(&sim, &squad);
        let member = squad.members()[0].slot;
        // A member's grenade, another team's door, the player's own shot's impact: none is a contact
        for by in [SoundBy::Player(member), SoundBy::Player(7), SoundBy::Player(HUMAN)] {
            squad.pending.push(Event::Sound { name: "C_GRFLSH.WAV".to_string(), at: Some(at), gain: 1.0, by: Some(by) });
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            assert!(squad.sightings().unwrap().contacts().is_empty(), "{by:?}: {:?}", squad.sightings().unwrap().contacts());
        }
        // A terrorist's is
        squad.pending.push(Event::Sound { name: "C_GRFLSH.WAV".to_string(), at: Some(at), gain: 1.0, by: Some(SoundBy::Npc(0)) });
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let c = squad.sightings().unwrap().contacts();
        assert!(c.len() == 1 && c[0].how == Sense::Heard && c[0].npc.is_none(), "{c:?}");
        assert!(c[0].room.is_some(), "a heard contact has its room: {c:?}");
    }

    /// Whether `x` is the middle of a cell of the heard grid
    fn on_the_heard_grid(x: f32) -> bool {
        ((x - HEARD_GRID / 2.0) / HEARD_GRID).fract().abs() < 1e-3
    }

    #[test]
    fn a_heard_shot_is_kept_on_a_coarse_grid_not_at_the_muzzle() {
        use crate::sim::SoundBy;
        let Some((mut sim, mut squad, seen, hidden)) = rm05_contact() else { return };
        // No one in sight, so every member is free to listen
        sim.npcs[seen].mind = None;
        squad.tactical_on = true;
        run(&mut sim, &mut squad, 0.5, hold, |_, _| {});
        squad.sightings = Some(SightingStore::new());
        let m = squad.members().iter().find(|m| alive(&sim, m.slot)).unwrap().slot;
        let n = &sim.npcs[hidden];
        let (feet, muzzle) = (n.pos, [n.pos[0], n.floor + sim.world.params().eye(false), n.pos[2]]);
        let body = sim.players[m].player.pos;
        // The shot, as the game gives it: the gun's sound at the shooter and the shot to the member
        squad.pending.push(Event::Sound { name: "gun.wav".to_string(), at: Some(feet), gain: 1.0, by: Some(SoundBy::Npc(hidden)) });
        squad.pending.push(Event::CharacterShot { npc: hidden, start: muzzle, end: [body[0], body[1] + 100.0, body[2]] });
        let input = hold(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let store = squad.sightings().unwrap();
        assert!(!store.contacts().is_empty(), "the shot was not heard: {:?}", store.contacts());
        // Every place kept is either a heard one, on the coarse grid near the shooter, or the
        // shot-from one, on the line from the member's eye back toward the shot (across the floor)
        let eye = sim.eye(m);
        let d = [muzzle[0] - eye[0], muzzle[2] - eye[2]];
        let off_line = |at: V3| {
            let q = [at[0] - eye[0], at[2] - eye[2]];
            (d[0] * q[1] - d[1] * q[0]).abs() / (d[0] * d[0] + d[1] * d[1]).sqrt()
        };
        let (mut gridded, mut lined) = (0, 0);
        for c in store.contacts() {
            assert_eq!(c.npc, None, "{c:?}");
            for s in &c.samples {
                assert!(dist3(s.1, muzzle) > 1.0 && dist3(s.1, feet) > 1.0, "the shooter's own place: {c:?}");
                if on_the_heard_grid(s.1[0]) && on_the_heard_grid(s.1[2]) {
                    assert!(flat(s.1, feet) <= HEARD_GRID * std::f32::consts::FRAC_1_SQRT_2 + 1.0, "{c:?}");
                    gridded += 1;
                } else {
                    assert!(off_line(s.1) <= 1.0, "{} off the line: {c:?}", off_line(s.1));
                    lined += 1;
                }
            }
        }
        // The shot-from sample is kept, the stronger sense, even where it falls into the heard
        // contact near it (taking the place of the same member's heard sample of that tick)
        assert!(lined > 0, "heard {gridded}, on the line {lined}: {:?}", store.contacts());
        assert!(store.contacts().iter().any(|c| c.how == Sense::ShotFrom), "{:?}", store.contacts());
        assert!(squad.events.iter().any(|e| matches!(e, AiEvent::Contact { what: "shot_at", by: Some(b), .. } if *b == m)), "{:?}", squad.events);
    }

    #[test]
    fn the_team_hears_a_blast_where_the_sim_has_it_not_where_its_sound_is_played() {
        let by = Some(crate::sim::SoundBy::Player(0));
        let blast = Event::BlastSound { name: "C_GRFRAG.WAV".to_string(), at: [1.0, 2.0, 3.0], heard_at: [1.0, 7.0, 3.0], room: Some(4), gain: 1.0, by };
        assert_eq!(heard_at(&blast), Some(([1.0, 2.0, 3.0], by)));
        let sound = Event::Sound { name: "x.wav".to_string(), at: Some([4.0; 3]), gain: 1.0, by: None };
        assert_eq!(heard_at(&sound), Some(([4.0; 3], None)));
        assert_eq!(heard_at(&Event::Sound { name: "x.wav".to_string(), at: None, gain: 1.0, by: None }), None);
    }

    #[test]
    fn every_heard_contact_in_play_is_on_the_coarse_grid() {
        let Some((mut sim, mut squad, ..)) = rm05_contact() else { return };
        squad.tactical_on = true;
        let mut sounds = 0;
        for tick in 0..600 {
            let input = hold(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            for e in &events {
                if let Event::Sound { at: Some(_), by, name, .. } = e {
                    sounds += 1;
                    assert!(by.is_some(), "tick {tick}: whose is {name}?");
                }
            }
            for c in squad.sightings().unwrap().contacts().iter().filter(|c| c.how == Sense::Heard) {
                let at = c.samples.last().unwrap().1;
                assert!(on_the_heard_grid(at[0]) && on_the_heard_grid(at[2]), "tick {tick}: {c:?}");
            }
        }
        assert!(sounds > 0, "no sound in 10 s");
    }

    #[test]
    fn a_team_switch_keeps_each_teams_record() {
        let (mut sim, mut squad) = room(2);
        squad.set_plan(1, &[], true);
        let spots: Vec<V3> = crate::demo::player_spawns(MAX_PLAYERS).into_iter().skip(4).take(2).collect();
        let mut other = squad.sibling();
        assert_eq!(other.raise_team(&mut sim, &spots, 0.0).len(), 2);
        other.set_plan(2, &[], false);
        squad.add_team(other);
        squad.tactical_on = true;
        run(&mut sim, &mut squad, 0.2, stand, |_, _| {});
        let a = squad.members()[0].slot;
        let b = squad.others[0].members()[0].slot;
        let now = sim.time;
        squad.sightings.as_mut().unwrap().sense(Sensed { by: a, how: Sense::Heard, npc: None, at: [100.0, 0.0, 100.0], now, room: None });
        squad.others[0].sightings.as_mut().unwrap().sense(Sensed { by: b, how: Sense::Heard, npc: None, at: [-100.0, 0.0, -100.0], now, room: None });
        let mut before: Vec<(u32, u64)> = squad.team_sightings().map(|(n, s)| (n, s.fingerprint())).collect();
        assert_eq!(before.len(), 2);
        assert_ne!(before[0].1, before[1].1);
        assert!(squad.switch_team(&mut sim, HUMAN, 1).is_some());
        assert_eq!(squad.team.number, 2);
        let mut after: Vec<(u32, u64)> = squad.team_sightings().map(|(n, s)| (n, s.fingerprint())).collect();
        before.sort_unstable();
        after.sort_unstable();
        assert_eq!(after, before, "a team's record went with another team");
        // The player's team now is team 2, with team 2's record
        assert!(squad.sightings().unwrap().contacts().iter().all(|c| c.samples.iter().all(|s| s.2 == b)));
    }

    /// The player's team (1, two members) and team 2 (two), each with a plan
    #[test]
    fn a_team_set_to_escort_takes_the_hostage_it_sees_in_the_tick_it_is_set_in() {
        use crate::sim::rules::{Care, MissionRules, Role};
        let (mut sim, mut squad) = room(1);
        sim.escort_sight = true;
        let me = sim.players[HUMAN].player.pos;
        // Beyond the old radius, turned to the man
        let at = [me[0] + 300.0, me[1], me[2]];
        let yaw = (me[0] - at[0]).atan2(me[2] - at[2]).to_degrees();
        let first = sim.npcs.len();
        sim.npcs.push(crate::sim::Npc { pos: at, floor: at[1], yaw, name: "Hostage1".into(), ..crate::sim::Npc::default() });
        let mut roles = vec![Role::Corpse; first];
        roles.push(Role::Hostage);
        sim.start_rules(MissionRules::new(crate::mission::Kind::Classic, crate::objectives::VicCond::parse(crate::objectives::KILL_ALL), roles, None));
        let care = |sim: &Sim| sim.rules.as_ref().unwrap().hostages[0].care;
        squad.team.mode = crate::plan::RoeMode::Engage;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert_eq!(care(&sim), Care::Waiting);
        // The rule is set between two ticks: the next tick's hostages see it
        squad.team.mode = crate::plan::RoeMode::Escort;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert_eq!(care(&sim), Care::Following(HUMAN));
    }

    fn two_teams_with_plans() -> (Sim, Squad) {
        let (mut sim, mut squad) = room(2);
        squad.set_plan(1, &[], true);
        let spots: Vec<V3> = crate::demo::player_spawns(MAX_PLAYERS).into_iter().skip(4).take(2).collect();
        let mut other = squad.sibling();
        assert_eq!(other.raise_team(&mut sim, &spots, 0.0).len(), 2);
        other.set_plan(2, &[], false);
        squad.add_team(other);
        run(&mut sim, &mut squad, 0.2, stand, |_, _| {});
        (sim, squad)
    }

    /// Two players, in slots 0 and 1, each at the head of a team of two; a third team of two that no one leads
    fn two_players_teams() -> (Sim, Squad) {
        let (mut sim, mut squad) = room(0);
        (sim.respawn, sim.god) = (false, false);
        let spots = crate::demo::player_spawns(MAX_PLAYERS);
        assert_eq!(sim.add_player(spots[7]), Some(1));
        let nav = squad.nav.take();
        let mut squad = Squad::for_players(None);
        squad.nav = nav;
        for (number, at) in [(1, [8, 9]), (2, [14, 15]), (3, [11, 12])] {
            let mut t = squad.sibling();
            assert_eq!(t.raise_team(&mut sim, &at.map(|k: usize| spots[k]), 0.0).len(), 2);
            t.set_plan(number, &[], false);
            squad.add_team(t);
        }
        assert!(squad.lead(&mut sim, 1, 0) && squad.lead(&mut sim, 2, 1));
        (sim, squad)
    }

    /// Runs them, each player walking the way he faces: the first to yaw 90, the second to yaw 270, side by side and apart
    fn walk_apart(sim: &mut Sim, squad: &mut Squad, seconds: f32) {
        for _ in 0..(seconds / TICK) as usize {
            let inputs = [(0, 90.0), (1, 270.0)].map(|(slot, yaw)| {
                let mut i = Input { forward: true, ..Input::default() };
                i.set_look(yaw, 0.0);
                (slot, i)
            });
            squad.tick_led(sim, &inputs);
        }
    }

    #[test]
    fn each_team_follows_the_player_who_leads_it() {
        let (mut sim, mut squad) = two_players_teams();
        let from: Vec<V3> = sim.players.iter().map(|p| p.player.pos).collect();
        walk_apart(&mut sim, &mut squad, 5.0);
        let at = |s: usize| sim.players[s].player.pos;
        assert!((0..2).all(|s| flat(at(s), from[s]) > 100.0), "both players walk, the second as far as the wall");
        assert!(flat(at(0), at(1)) > flat(from[0], from[1]) + 300.0, "and apart: {:?} {:?}", at(0), at(1));
        for (number, leader, other) in [(1, 0, 1), (2, 1, 0)] {
            for m in squad.team_numbered(number).unwrap().members() {
                assert!(flat(at(m.slot), at(leader)) < flat(at(m.slot), at(other)), "{number}: man {} is with the other player", m.slot);
            }
        }
        for m in squad.team_numbered(3).unwrap().members() {
            assert!(flat(at(m.slot), from[m.slot]) < 100.0, "no one leads the third team: man {} goes nowhere", m.slot);
        }
    }

    #[test]
    fn a_man_a_player_leads_with_has_none_of_the_ais_marks() {
        let (mut sim, mut squad) = two_players_teams();
        squad.set_ai(RainbowAi::Elite, 1);
        walk_apart(&mut sim, &mut squad, 0.1);
        for slot in 0..2 {
            let p = &sim.players[slot];
            assert!(p.own && !p.ai_played && !p.elite_played && !p.flash_proof, "player {slot}");
            assert_eq!(p.people.rank, crate::sim::people::PLAYER_RANK);
        }
        let men: Vec<usize> = squad.others.iter().flat_map(|t| t.members.iter().map(|m| m.slot)).collect();
        assert!(men.iter().all(|&m| sim.players[m].ai_played), "his men are the AI's");
        assert_eq!((squad.led_by(0), squad.led_by(1), squad.led_by(men[0])), (Some(1), Some(2), None));
        assert!(!squad.lead(&mut sim, 1, 1), "one player to a team");
    }

    #[test]
    fn an_order_goes_to_the_team_of_the_one_who_gives_it() {
        let (mut sim, mut squad) = two_players_teams();
        walk_apart(&mut sim, &mut squad, 0.1);
        let order = |s: &Squad, n| s.team_numbered(n).unwrap().order;
        assert_eq!(squad.command_by(&mut sim, 1, Command::Hold, None, None), "Team holds");
        assert_eq!((order(&squad, 1), order(&squad, 2)), (Order::Follow, Order::Hold));
        assert!(sim.players[1].message.0.contains("Team holds") && sim.players[0].message.0.is_empty(), "told to him alone");
        // Both in one tick
        squad.command_by(&mut sim, 0, Command::Hold, None, None);
        squad.command_by(&mut sim, 1, Command::Hold, None, None);
        assert_eq!((order(&squad, 1), order(&squad, 2)), (Order::Hold, Order::Follow));
    }

    #[test]
    fn a_go_code_reaches_every_team() {
        let (mut sim, mut squad) = two_players_teams();
        walk_apart(&mut sim, &mut squad, 0.1);
        squad.command_by(&mut sim, 1, Command::GoCode(1), None, None);
        assert_eq!(squad.go_codes()[1], sim.time);
        let given = sim.time;
        walk_apart(&mut sim, &mut squad, 0.1);
        assert!(squad.others.iter().all(|t| t.go_codes[1] == given), "a hold at a door hears it too");
    }

    #[test]
    fn a_leading_player_has_every_order_a_man_alone_has() {
        let (mut sim, mut squad) = two_players_teams();
        walk_apart(&mut sim, &mut squad, 0.1);
        for command in [Command::Go, Command::Smart, Command::Select] {
            assert_ne!(squad.command_by(&mut sim, 1, command, None, None), "none", "{command:?}");
        }
        assert_eq!(squad.command_by(&mut sim, 1, Command::TeamFollow, None, None), "Team: Run plan");
        assert_eq!([1, 2].map(|n| squad.team_numbered(n).unwrap().team.follow), [true, false]);
        // On the floor before him: they go there
        assert_eq!(squad.command_by(&mut sim, 1, Command::Go, Some((270.0, -35.0)), None), "Moving out");
        assert!(matches!(squad.team_numbered(2).unwrap().order, Order::Go { .. }));
        assert_eq!(squad.team_numbered(1).unwrap().order, Order::Follow);
    }

    #[test]
    fn a_search_for_all_leaves_the_teams_other_players_lead() {
        let (mut sim, mut squad) = two_players_teams();
        sim.team_search = true;
        walk_apart(&mut sim, &mut squad, 0.1);
        let searching = |s: &Squad| [1, 2, 3].map(|n| s.team_numbered(n).unwrap().team.search.is_some());
        squad.command_by(&mut sim, 1, Command::TeamsSearch(SearchScope::All, false), None, None);
        assert_eq!(searching(&squad), [false, true, true]);
        squad.command_by(&mut sim, 0, Command::TeamsSearch(SearchScope::Own, false), None, None);
        squad.command_by(&mut sim, 1, Command::TeamsSearchStop(SearchScope::AllAi), None, None);
        assert_eq!(searching(&squad), [true, true, false], "his own is not one of the others");
    }

    /// As `two_players_teams`, in a hunt whose teams search when a player says so
    fn two_hunting_teams() -> (Sim, Squad) {
        let (mut sim, mut squad) = two_players_teams();
        sim.team_search = true;
        // One is left, or there is nothing to search for; he sees nobody and outlasts the test
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        squad.set_search_on_order(true);
        squad.set_late_finish(true);
        (sim, squad)
    }

    fn searching(s: &Squad) -> [bool; 3] {
        [1, 2, 3].map(|n| s.team_numbered(n).unwrap().team.search.is_some())
    }

    #[test]
    fn the_first_player_hears_the_teams_nobody_leads_and_no_other_does() {
        let (sim, mut squad) = two_players_teams();
        let man = |s: &Squad, n: u32| s.team_numbered(n).unwrap().members[0].slot;
        let speakers = [man(&squad, 2), man(&squad, 3)];
        let say = |s: &mut Squad| s.said.extend(speakers.map(|speaker| Said { line: Line::Hold, speaker, roll: 0, then: None, due: 0.0, idle: false }));
        let heard = |s: &mut Squad, first| s.take_told(sim.time, first).into_iter().map(|(to, said)| (to, said.speaker)).collect::<Vec<_>>();
        say(&mut squad);
        assert_eq!(heard(&mut squad, Some(0)), [(1, speakers[0]), (0, speakers[1])], "the other player's men are his own to hear");
        say(&mut squad);
        assert_eq!(heard(&mut squad, None), [(1, speakers[0])], "with no first player there, nobody hears them");
    }

    #[test]
    fn no_team_searches_until_a_player_orders_it() {
        let (mut sim, mut squad) = two_hunting_teams();
        for _ in 0..(20.0 / TICK) as usize {
            squad.tick_led(&mut sim, &[]);
            assert_eq!(searching(&squad), [false; 3], "sent off at {:.1} s", sim.time);
        }
        assert_eq!(squad.team_numbered(1).unwrap().order, Order::Follow);
    }

    #[test]
    fn a_players_search_order_sends_his_men_and_the_teams_nobody_leads() {
        let (mut sim, mut squad) = two_hunting_teams();
        walk_apart(&mut sim, &mut squad, 0.1);
        squad.command_by(&mut sim, 0, Command::TeamSearch, None, None);
        assert_eq!(searching(&squad), [true, false, true], "the other player's men are his own to send");
        let said = |sim: &Sim, s: &Squad| crate::team_view::TeamView { caption: None, ..crate::team_view::TeamView::of(sim, s, 0) }.order;
        // Once the order's own words have gone from it
        for _ in 0..(5.0 / TICK) as usize {
            squad.tick_led(&mut sim, &[]);
        }
        assert_eq!(said(&sim, &squad), "SEARCHING", "his own box says so too");
        squad.command_by(&mut sim, 0, Command::FallIn, None, None);
        assert_eq!(searching(&squad), [false, false, true], "he calls his own back alone");
        for _ in 0..(20.0 / TICK) as usize {
            squad.tick_led(&mut sim, &[]);
            assert!(!searching(&squad)[0] && !searching(&squad)[1], "sent off at {:.1} s", sim.time);
        }
    }

    // The team nobody leads, whose man he goes on as, was searching by a player's order: it searches on
    #[test]
    fn who_goes_on_in_a_team_nobody_leads_has_it_searching_still() {
        let (mut sim, mut squad) = two_hunting_teams();
        sim.rainbow_deaths = true;
        walk_apart(&mut sim, &mut squad, 0.1);
        squad.command_by(&mut sim, 0, Command::TeamSearch, None, None);
        assert_eq!(searching(&squad), [true, false, true]);
        let mine: Vec<usize> = std::iter::once(0).chain(men_of(&squad, 1)).collect();
        fall(&mut sim, &mut squad, &mine);
        assert_eq!(searching(&squad)[2], true);
        let to = squad.go_on(&mut sim, 0).unwrap();
        assert_eq!(squad.led_by(to), Some(3));
        assert!(searching(&squad)[2]);
    }

    #[test]
    fn who_goes_on_as_the_next_man_has_the_others_searching_still_or_behind_him_still() {
        for called_back in [false, true] {
            let (mut sim, mut squad) = two_hunting_teams();
            sim.rainbow_deaths = true;
            walk_apart(&mut sim, &mut squad, 0.1);
            squad.command_by(&mut sim, 0, Command::TeamSearch, None, None);
            if called_back {
                squad.command_by(&mut sim, 0, Command::FallIn, None, None);
            }
            fall(&mut sim, &mut squad, &[0]);
            assert!(squad.go_on(&mut sim, 0).is_some());
            let t = squad.team_numbered(1).unwrap();
            assert_eq!(t.team.search.is_some(), !called_back, "called back: {called_back}");
        }
    }

    #[test]
    fn his_teams_order_stands_when_he_goes_on_as_its_next_man() {
        let (mut sim, mut squad) = two_players_teams();
        sim.rainbow_deaths = true;
        walk_apart(&mut sim, &mut squad, 0.1);
        let men = men_of(&squad, 1);
        squad.command_by(&mut sim, 0, Command::TeamFollow, None, None);
        squad.command_by(&mut sim, 0, Command::Hold, None, None);
        fall(&mut sim, &mut squad, &[0]);
        assert_eq!(squad.go_on(&mut sim, 0), Some(men[0]));
        let t = squad.team_numbered(1).unwrap();
        assert_eq!((t.order, t.team.follow), (Order::Hold, false));
    }

    #[test]
    fn a_team_told_to_hold_goes_on_with_its_plan_once_its_player_has_left() {
        let (mut sim, mut squad) = two_players_teams();
        walk_apart(&mut sim, &mut squad, 0.1);
        squad.command_by(&mut sim, 1, Command::Hold, None, None);
        squad.leave(&mut sim, 1);
        assert_eq!(squad.team_numbered(2).unwrap().order, Order::Follow);
    }

    #[test]
    fn a_grenade_the_ai_had_drawn_back_is_put_away_as_he_takes_the_man_over() {
        let (mut sim, mut squad) = two_players_teams();
        (sim.rainbow_deaths, sim.men_go_on) = (true, true);
        let man = men_of(&squad, 1)[0];
        fall(&mut sim, &mut squad, &[0]);
        (sim.players[man].equipped_grenade, sim.players[man].grenades_left) = (true, 2);
        sim.players[man].charge_from = Some(sim.time);
        sim.players[man].cover_held = Some(Default::default());
        assert_eq!(squad.go_on(&mut sim, 0), Some(man));
        assert_eq!((sim.players[man].charge_from, sim.players[man].cover_held.is_some()), (None, false));
        for _ in 0..(3.0 / TICK) as usize {
            squad.tick_led(&mut sim, &[]);
        }
        assert_eq!(sim.players[man].grenades_left, 2);
    }

    #[test]
    fn a_player_counts_among_the_men_of_his_team_and_answers_for_it_when_alone() {
        let (mut sim, mut squad) = two_players_teams();
        walk_apart(&mut sim, &mut squad, 0.1);
        let up = |s: &Squad, sim: &Sim| s.team_lines(sim, 0).iter().map(|l| (l.number, l.player, l.up, l.total)).collect::<Vec<_>>();
        assert_eq!(up(&squad, &sim), [(1, true, 3, 3), (2, false, 3, 3), (3, false, 2, 2)]);
        let two = men_of(&squad, 2);
        fall(&mut sim, &mut squad, &two);
        assert_eq!(up(&squad, &sim)[1], (2, false, 1, 3));
        squad.command_by(&mut sim, 0, Command::TeamStatus, None, None);
        assert!(squad.told.iter().any(|(to, s)| *to == 0 && s.speaker == 1), "the player who is his team's last man answers");
    }

    #[test]
    fn one_who_leads_no_team_orders_nobody() {
        let (mut sim, mut squad) = two_players_teams();
        walk_apart(&mut sim, &mut squad, 0.1);
        let man = squad.team_numbered(1).unwrap().members[0].slot;
        for command in [Command::Hold, Command::GoCode(0)] {
            assert_eq!(squad.command_by(&mut sim, man, command, None, None), "none");
        }
        assert!(squad.others.iter().all(|t| t.order == Order::Follow));
    }

    /// Puts `men` down and lets their falls end
    fn fall(sim: &mut Sim, squad: &mut Squad, men: &[usize]) {
        men.iter().for_each(|&m| sim.put_down(m));
        for _ in 0..(6.0 / TICK) as usize {
            squad.tick_led(sim, &[]);
        }
    }

    fn men_of(squad: &Squad, number: u32) -> Vec<usize> {
        squad.team_numbered(number).unwrap().members.iter().map(|m| m.slot).collect()
    }

    #[test]
    fn he_goes_on_as_the_next_man_of_his_team() {
        let (mut sim, mut squad) = two_players_teams();
        sim.rainbow_deaths = true;
        let men = men_of(&squad, 1);
        assert_eq!(squad.go_on(&mut sim, 0), None, "he stands");
        sim.put_down(0);
        squad.tick_led(&mut sim, &[]);
        assert_eq!(squad.go_on(&mut sim, 0), None, "his fall is not over");
        fall(&mut sim, &mut squad, &[]);
        assert_eq!(squad.go_on(&mut sim, 0), Some(men[0]));
        assert_eq!((squad.led_by(men[0]), squad.led_by(0)), (Some(1), None));
        assert_eq!(men_of(&squad, 1), [men[1], 0], "the fallen man is last in the file");
        assert!(sim.players[men[0]].own && !sim.players[0].own);
        // And he moves as the player has him move
        let from = sim.players[men[0]].player.pos;
        for _ in 0..(1.0 / TICK) as usize {
            let i = Input { forward: true, yaw: sim.players[men[0]].look.0, ..Input::default() };
            squad.tick_led(&mut sim, &[(men[0], i)]);
        }
        assert!(flat(sim.players[men[0]].player.pos, from) > 50.0);
    }

    #[test]
    fn a_team_whose_player_left_goes_on_under_the_ai_with_his_man() {
        let (mut sim, mut squad) = two_players_teams();
        walk_apart(&mut sim, &mut squad, 0.1);
        let men = men_of(&squad, 2);
        squad.leave(&mut sim, 1);
        assert_eq!((squad.led_by(1), men_of(&squad, 2)), (None, [men, vec![1]].concat()));
        walk_apart(&mut sim, &mut squad, 0.1);
        assert!(sim.players[1].ai_played && !sim.players[1].own);
        assert!(!squad.team_numbered(2).unwrap().team.follow, "it runs its plan");
    }

    #[test]
    fn with_his_team_gone_he_leads_one_nobody_picked_and_two_never_share_it() {
        let (mut sim, mut squad) = two_players_teams();
        sim.rainbow_deaths = true;
        let (one, two, three) = (men_of(&squad, 1), men_of(&squad, 2), men_of(&squad, 3));
        fall(&mut sim, &mut squad, &[vec![0, 1], one, two].concat());
        assert_eq!(squad.go_on(&mut sim, 1), Some(three[0]));
        assert_eq!(squad.led_by(three[0]), Some(3));
        assert!(squad.team_numbered(3).unwrap().team.follow, "it follows him now");
        assert_eq!(squad.go_on(&mut sim, 0), None, "a team another player leads is not his: he watches");
        assert_eq!(men_of(&squad, 3), [three[1]]);
    }

    #[test]
    fn each_leading_player_sets_his_own_pace() {
        let (mut sim, mut squad) = two_players_teams();
        walk_apart(&mut sim, &mut squad, 0.1);
        let teams: Vec<Vec<usize>> = sim.escort_teams.iter().map(|t| t.members.clone()).collect();
        for slot in 0..2 {
            assert!(teams.iter().any(|t| t.first() == Some(&slot) && t.len() == 3), "{slot} heads his file: {teams:?}");
        }
    }

    // Watching, the player's own body runs on under the AI in his slot: its foley is not his own
    // (no unplaced sound, the reload of anyone else, no night-vision click)
    #[test]
    fn while_watching_the_players_own_body_makes_the_foley_of_an_ai_man() {
        use crate::foley::{self, Cue, Foley};
        let (mut sim, mut squad) = two_teams_with_plans();
        assert!(foley::is_own(&sim, HUMAN, HUMAN), "before: his own");
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert!(sim.players[HUMAN].ai_played);
        assert!(!foley::is_own(&sim, HUMAN, HUMAN), "watching: not his own");
        let mut f = Foley::default();
        f.frame(&sim, HUMAN, sim.time, false, true);
        sim.players[HUMAN].reload_until = Some(sim.time + 3.0);
        sim.gadgets.loadout(HUMAN).toggle_night();
        let cues = f.frame(&sim, HUMAN, sim.time, false, true);
        assert!(matches!(&cues[..], [Cue::Play { slot: HUMAN, priority: foley::RELOAD_PRIORITY, .. }]), "{cues:?}");
    }

    #[test]
    fn the_observer_key_hands_the_team_to_the_ai_and_takes_the_watched_teams_leader_back() {
        let (mut sim, mut squad) = two_teams_with_plans();
        let mates: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
        // Watching: the player's operative heads his team, which runs on under the AI among the others
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        assert!(squad.observing());
        assert!(squad.members().is_empty());
        assert!(!sim.players[HUMAN].own);
        let mine = squad.others.iter().find(|t| t.team.number == 1).expect("team 1 runs on");
        assert_eq!(mine.members().iter().map(|m| m.slot).collect::<Vec<_>>(), [vec![HUMAN], mates.clone()].concat());
        assert!(!mine.team.follow);
        // What the player presses moves no one, and no team takes his orders
        for _ in 0..(0.5 / TICK) as usize {
            let input = Input { fire: true, forward: true, ..stand(&sim) };
            squad.tick(&mut sim, HUMAN, input);
            assert!(!squad.inputs[HUMAN].fire, "the watched operative fired at the player's key");
        }
        assert_eq!(squad.hand_over(&mut sim, HUMAN), None);
        // The team keys change the team watched, not whom the player has
        let b = squad.others.iter().find(|t| t.team.number == 2).unwrap().members()[0].slot;
        assert_eq!(squad.watch_team(&sim, HUMAN, 1), Some(b));
        assert_eq!(squad.watch_team(&sim, b, 1), Some(HUMAN));
        assert!(squad.observing());
        // The key again takes the leader of the team watched, which keeps to him; his old team
        // goes on under the AI with his old operative at its head
        assert_eq!(squad.observe(&mut sim, b), Some(b));
        assert!(!squad.observing());
        assert_eq!(squad.team.number, 2);
        assert!(squad.team.follow);
        assert!(sim.players[b].own);
        assert!(squad.members().iter().all(|m| m.slot != b));
        assert_eq!(squad.others.len(), 1);
        assert_eq!(squad.others[0].team.number, 1);
        assert_eq!(squad.others[0].members()[0].slot, HUMAN);
        assert!(matches!(squad.events.last(), Some(AiEvent::Takeover { from, to, why: "observer", .. }) if *from == b && *to == b));
    }

    #[test]
    fn the_observer_key_works_after_the_mission_has_ended() {
        let (mut sim, mut squad) = two_teams_with_plans();
        end_the_mission(&mut sim);
        assert!(sim.play_over());
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        assert!(!squad.observing());
    }

    #[test]
    fn the_team_only_lines_heard_are_those_of_the_team_of_the_man_viewed() {
        let (mut sim, mut squad) = two_teams_with_plans();
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        let b = squad.watch_team(&sim, HUMAN, 1).expect("the other team");
        let input = stand(&sim);
        squad.tick(&mut sim, b, input);
        let call = |speaker| Said { line: Line::Kind(voice::K_CLEAR), speaker, roll: 0, then: None, due: 0.0, idle: false };
        for t in &mut squad.others {
            let speaker = t.members[0].slot;
            t.team.room_calls.push_back(call(speaker));
        }
        // Calls wait while the radio is busy, whoever is viewed
        let input = stand(&sim);
        squad.tick(&mut sim, b, input);
        assert!(squad.take_clear_when_idle(false).is_none());
        let said = squad.take_clear_when_idle(true).expect("the viewed team's call");
        assert_eq!(said.speaker, b);
        // The other team's was tested against the man viewed when the radio was quiet, and dropped
        assert!(squad.others.iter().all(|t| t.team.room_calls.is_empty()));
    }

    #[test]
    fn watching_from_the_start_views_the_first_team_with_a_leader_not_the_players() {
        let (mut sim, mut squad) = room(2);
        squad.set_plan(2, &[], true);
        let spots: Vec<V3> = crate::demo::player_spawns(MAX_PLAYERS).into_iter().skip(4).take(2).collect();
        let mut other = squad.sibling();
        let others = other.raise_team(&mut sim, &spots, 0.0);
        other.set_plan(0, &[], false);
        squad.add_team(other);
        run(&mut sim, &mut squad, 0.2, stand, |_, _| {});
        assert_eq!(squad.watch_from_start(&mut sim, HUMAN), Some(others[0]));
        assert!(squad.observing());
        // The team viewed has its plan and the stand-in none: the HUD's plan marker reads the viewed team's
        assert_eq!(squad.viewed(others[0]).team.number, 0);
        assert_ne!(squad.team.number, 0);
    }

    /// The team the squad's own orders reach while watching: the one of the operative watched
    fn watched_team_of(squad: &Squad, slot: usize) -> &Squad {
        squad.others.iter().find(|t| t.members().iter().any(|m| m.slot == slot)).expect("a team of the man watched")
    }

    #[test]
    fn every_order_while_watching_acts_on_the_team_watched_as_it_does_for_the_player_in_play() {
        // In play (parity): the order acts on the player's own team
        let (mut sim, mut play) = two_teams_with_plans();
        assert_eq!(play.command(&mut sim, HUMAN, Command::Hold), "Team holds");
        assert_eq!(play.order(), Order::Hold);
        assert_eq!(play.command(&mut sim, HUMAN, Command::Hold), "Moving out");
        assert_eq!(play.command(&mut sim, HUMAN, Command::TeamRoe), "ROE mode");
        assert_eq!(play.command(&mut sim, HUMAN, Command::GoCode(1)), "Go code: BRAVO");
        // Watching: the same keys, on the team of the man watched, each of the two teams in turn
        let (mut sim, mut squad) = two_teams_with_plans();
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        let b = squad.others.iter().find(|t| t.team.number == 2).unwrap().members()[0].slot;
        for watched in [HUMAN, b] {
            let other = if watched == HUMAN { b } else { HUMAN };
            assert_eq!(squad.command(&mut sim, watched, Command::Hold), "Team holds", "hold, watching {watched}");
            assert_eq!(watched_team_of(&squad, watched).order(), Order::Hold);
            assert_ne!(watched_team_of(&squad, other).order(), Order::Hold, "the team not watched is not held");
            assert_eq!(squad.command(&mut sim, watched, Command::Hold), "Moving out");
            assert_ne!(watched_team_of(&squad, watched).order(), Order::Hold);
            let before = (watched_team_of(&squad, watched).mode(), watched_team_of(&squad, other).mode());
            assert_eq!(squad.command(&mut sim, watched, Command::TeamRoe), "ROE mode");
            assert_ne!(watched_team_of(&squad, watched).mode(), before.0, "the watched team's mode changed");
            assert_eq!(watched_team_of(&squad, other).mode(), before.1, "the other team's did not");
            sim.time += 2.0;
            let speed = watched_team_of(&squad, watched).speed();
            assert_eq!(squad.command(&mut sim, watched, Command::TeamSpeed), "ROE speed");
            assert_ne!(watched_team_of(&squad, watched).speed(), speed);
            assert_eq!(squad.command(&mut sim, watched, Command::FallIn), "Fall In");
            assert_eq!(squad.command(&mut sim, watched, Command::Regroup), "Fall in");
        }
        // The go code is the mission's, as in play; the status report names every team
        let before = squad.go_codes[1];
        assert_eq!(squad.command(&mut sim, HUMAN, Command::GoCode(1)), "Go code: BRAVO");
        assert!(squad.go_codes[1] >= before && squad.go_codes[1] == sim.time);
        assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamStatus), "Status");
        assert_eq!(squad.team_lines(&sim, HUMAN).len(), 2);
        assert!(squad.team_lines(&sim, HUMAN)[0].player);
        // The waypoint skip reaches the watched team
        let _ = squad.command(&mut sim, HUMAN, Command::TeamSkip);
        // The man's own orders (a move, a select) are none
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Go), "none");
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Select), "none");
    }

    #[test]
    fn a_set_order_sets_that_mode_and_speed_whatever_they_were_with_no_hold_off() {
        let (mut sim, mut squad) = two_teams_with_plans();
        for _ in 0..2 {
            for mode in [RoeMode::Recon, RoeMode::Recon, RoeMode::Engage, RoeMode::Escort, RoeMode::SilentEngage] {
                assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSetMode(mode)), "ROE mode");
                assert_eq!(squad.viewed(HUMAN).mode(), mode);
            }
            for speed in [RoeSpeed::Blitz, RoeSpeed::Cautious, RoeSpeed::Cautious, RoeSpeed::Normal] {
                assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSetSpeed(speed)), "ROE speed");
                assert_eq!(squad.viewed(HUMAN).speed(), speed);
            }
        }
        assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSetMode(RoeMode::Recon)), "ROE mode");
        assert!(sim.players[HUMAN].message.0.starts_with("Mode: "), "{}", sim.players[HUMAN].message.0);
        // A key after it is not held off either
        assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamRoe), "ROE mode");
        assert_eq!(squad.viewed(HUMAN).mode(), RoeMode::Escort);
    }

    #[test]
    fn a_set_order_while_watching_acts_on_the_team_watched() {
        let (mut sim, mut squad) = two_teams_with_plans();
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        let b = squad.others.iter().find(|t| t.team.number == 2).unwrap().members()[0].slot;
        let other = watched_team_of(&squad, HUMAN).mode();
        assert_eq!(squad.command(&mut sim, b, Command::TeamSetMode(RoeMode::Escort)), "ROE mode");
        assert_eq!(squad.command(&mut sim, b, Command::TeamSetSpeed(RoeSpeed::Blitz)), "ROE speed");
        assert_eq!((watched_team_of(&squad, b).mode(), watched_team_of(&squad, b).speed()), (RoeMode::Escort, RoeSpeed::Blitz));
        assert_eq!(watched_team_of(&squad, HUMAN).mode(), other);
    }

    #[test]
    fn the_set_orders_have_names_and_console_lines_of_their_own() {
        let modes = [RoeMode::Engage, RoeMode::SilentEngage, RoeMode::Recon, RoeMode::Escort].map(Command::TeamSetMode);
        let speeds = [RoeSpeed::Blitz, RoeSpeed::Normal, RoeSpeed::Cautious].map(Command::TeamSetSpeed);
        for order in modes.into_iter().chain(speeds) {
            assert_eq!(Command::from_name(order.name()), Some(order));
            assert_eq!(Command::of_team(order.line().strip_prefix("team ").unwrap()), Some(order));
        }
    }

    #[test]
    fn an_order_that_cannot_be_done_can_be_said_in_other_words() {
        let (mut sim, mut squad) = two_teams_with_plans();
        squad.unable(&mut sim, HUMAN, "Unable to perform action".to_string());
        assert_eq!(sim.players[HUMAN].message.0, "Unable to perform action");
        assert_eq!(squad.order_caption(sim.time), Some("Unable to perform action"));
        assert_eq!(squad.order_message(sim.time).map(|m| m.0), Some("Unable to perform action"));
    }

    #[test]
    fn a_room_order_while_watching_is_queued_on_the_watched_leader_aimed_at_the_watched_look() {
        let (mut sim, mut squad) = two_teams_with_plans();
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        let b = squad.others.iter().find(|t| t.team.number == 2).unwrap().members()[0].slot;
        let queued = |s: &Squad, slot| watched_team_of(s, slot).team.queue.len();
        let (qa, qb) = (queued(&squad, HUMAN), queued(&squad, b));
        let text = squad.command(&mut sim, b, Command::TeamFlash);
        assert!(matches!(text, "Team: Flashbang Room" | "Can't go there"), "{text}");
        if text == "Team: Flashbang Room" {
            assert_eq!(queued(&squad, b), qb + 1, "the order is queued on the watched team");
        }
        assert_eq!(queued(&squad, HUMAN), qa, "the other team is not given it");
    }

    #[test]
    fn the_hud_follows_the_team_watched_as_it_does_when_the_player_changes_team_in_play() {
        use crate::hud_modern::Facts;
        let (mut sim, mut squad) = two_teams_with_plans();
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        let b = squad.others.iter().find(|t| t.team.number == 2).unwrap().members()[0].slot;
        // One team gets a rule the other has not, to tell them by
        squad.command(&mut sim, HUMAN, Command::TeamRoe);
        let gather = |sim: &Sim, squad: &Squad, me: usize| Facts::gather(sim, me, &squad.team_slots(me), Some(squad), None);
        let first = gather(&sim, &squad, HUMAN);
        assert_eq!(first.own_team, watched_team_of(&squad, HUMAN).team.number);
        assert_eq!(first.roe, crate::hud_modern::roe_text(Some(watched_team_of(&squad, HUMAN).mode())));
        // The team key moves the view to the next team's leader: the boxes are that team's
        let to = squad.watch_team(&sim, HUMAN, 1).expect("a next team");
        assert_eq!(to, b);
        let second = gather(&sim, &squad, b);
        assert_eq!(second.own_team, watched_team_of(&squad, b).team.number);
        assert_ne!(second.own_team, first.own_team);
        assert_eq!(second.roe, crate::hud_modern::roe_text(Some(watched_team_of(&squad, b).mode())));
        assert_ne!(second.roe, first.roe);
        assert_eq!(second.team.len(), squad.team_slots(b).len() - 1, "the team panel lists the watched team's mates");
        assert_eq!(second.others.len(), 1, "the other team is the one block");
        // The same facts come of the same state in play: the team watched taken by the observer key
        assert_eq!(squad.observe(&mut sim, b), Some(b));
        let played = gather(&sim, &squad, b);
        assert_eq!(played.own_team, second.own_team);
        assert_eq!(played.roe, second.roe);
        assert_eq!(played.team.len(), second.team.len());
        assert_eq!(played.order, second.order);
    }

    #[test]
    fn the_observer_key_does_nothing_for_a_fallen_player() {
        let (mut sim, mut squad) = two_teams_with_plans();
        sim.players[HUMAN].hp = 0.0;
        assert_eq!(squad.observe(&mut sim, HUMAN), None);
        assert!(!squad.observing());
    }

    #[test]
    fn a_climber_up_the_outside_of_a_tower_is_drawn_from_the_ladders_room_at_every_height() {
        // rm13's tower ladder is a wall strip of room 93; the ground under the climber is outdoors
        let Some((mut sim, _)) = level("rm13") else { return };
        sim.load_ladder_walls();
        let strips = sim.strip_ladders.clone().unwrap_or_default();
        let l = strips.iter().find(|l| l.name.starts_with("wall93_")).expect("the tower's ladder");
        let mut y = l.bottom;
        while y < l.top {
            let feet = l.stand(y, 0.0);
            assert!(l.climber_rooms(&sim.visibility, &sim.level, feet).contains(&93), "at {y:.0} the climber's rooms leave out the ladder's");
            y += 5.0;
        }
    }

    /// A man kneeling on a stair and glancing round is shot at on a joined player's machine in the pose the host has
    /// him in: what strikes him there strikes him here, for a glance, a flinch, none and after the glance has ended
    #[test]
    fn a_client_poses_a_gesturing_man_as_the_server_does() {
        use crate::net::proto::{Snapshot, ToClient};
        use crate::sim::combat::NpcState;
        let (Some((mut server, _)), Some((mut client, _))) = (level("bt03"), level("bt03")) else { return };
        let feet = [30604.0, 32828.0, 33994.0];
        let middle = [31019.4, 32937.0, 33691.9];
        let dir = [-0.852, -0.063, 0.520];
        // A shot beside the one from `eye`, steps of 5 across and 10 up
        let beside = |eye: V3, across: i32, up: i32| [eye[0] + across as f32 * 5.0 * dir[2], eye[1] + up as f32 * 10.0, eye[2] - across as f32 * 5.0 * dir[0]];
        let men: Vec<usize> = (0..server.npcs.len()).filter(|&i| server.npcs[i].mind.is_some()).collect();
        let place = |sim: &mut Sim, i: usize, gesture: Option<&'static str>| {
            let n = &mut sim.npcs[i];
            let above = n.pos[1] - n.floor;
            (n.pos, n.floor, n.yaw, n.stance) = ([feet[0], feet[1] + above, feet[2]], feet[1], 185.0, Some(Stance::Kneel));
            (n.walking, n.aiming, n.aim_since) = (false, true, 0.0);
            n.gesture = gesture.map(|m| (m, sim.time - 1.0));
        };
        let strikes = |sim: &Sim, i: usize, from: V3| sim.characters.as_ref().unwrap().raycast(&sim.npcs[i], sim.time, sim.fall_clock(), from, dir).is_some();
        // The man and the shot that strikes him aiming and passes him by glancing (his arms stay up through a glance)
        server.time = 20.0;
        let shots: Vec<V3> = (-10..=10).flat_map(|up| (-10..=10).map(move |across| (across, up))).map(|(across, up)| beside(middle, across, up)).collect();
        let (i, eye) = men.iter().copied().find_map(|i| {
            place(&mut server, i, None);
            let aiming: Vec<bool> = shots.iter().map(|&from| strikes(&server, i, from)).collect();
            place(&mut server, i, Some("tic_3"));
            let eye = shots.iter().zip(aiming).find(|(from, aiming)| *aiming && !strikes(&server, i, **from)).map(|(from, _)| *from)?;
            Some((i, eye))
        }).expect("the glance takes a man out of the shot's way");
        let told = |server: &Sim, client: &mut Sim| {
            let sent = ToClient::Snapshot(Snapshot::capture(server, 1, HUMAN, 0)).encode().0;
            let ToClient::Snapshot(s) = ToClient::decode(&sent).unwrap() else { panic!("a snapshot") };
            s.apply(client, HUMAN);
        };
        // He has been aiming for a while, as the client saw it
        server.time = 10.0;
        place(&mut server, i, None);
        told(&server, &mut client);
        let flinch = NpcState::Reacting { motion: "thwu_bf", start: 19.9 };
        for (case, gesture, state, later) in [("a glance", Some("tic_3"), NpcState::Idle, 0.0), ("a flinch", None, flinch, 0.0), ("none", None, NpcState::Idle, 0.0), ("a glance that has ended", Some("tic_3"), NpcState::Idle, 60.0)] {
            server.time = 20.0;
            place(&mut server, i, gesture);
            server.time += later;
            server.npcs[i].health.state = state;
            told(&server, &mut client);
            assert_eq!(client.npcs[i].gesture.is_some(), gesture.is_some() && later == 0.0, "{case}");
            let mut struck = 0;
            for up in -6..=6 {
                for across in -6..=6 {
                    let from = beside(eye, across, up);
                    let (there, here) = (strikes(&server, i, from), strikes(&client, i, from));
                    assert_eq!(there, here, "{case}: {across} across, {up} up");
                    struck += usize::from(there);
                }
            }
            assert!(struck > 0, "{case}: the grid missed him altogether");
        }
        // Reloading, and feeding a shotgun its shells
        for shell in [false, true] {
            server.time = 20.0;
            place(&mut server, i, None);
            server.npcs[i].health.state = NpcState::Idle;
            (server.npcs[i].reload, server.npcs[i].reload_shell) = (Some(0.4), shell);
            told(&server, &mut client);
            let n = &client.npcs[i];
            assert!(n.reload.is_some_and(|t| (t - 0.4).abs() < 0.003) && n.reload_shell == shell, "{:?} {}", n.reload, n.reload_shell);
        }
    }

    #[test]
    fn a_short_terrorist_is_aimed_at_his_own_head_not_over_it() {
        let (mut sim, _) = room(1);
        sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
        let full = head_of(&sim, 0)[1];
        sim.npcs[0].scale = [1.0, 0.92, 1.0];
        let short = head_of(&sim, 0)[1];
        assert!((short - full * 0.92).abs() < 0.01, "the head is where his drawn body has it: {short} of {full}");
    }

    /// A man who sinks forward in a gesture as he kneels is aimed at where his body is: a round at the chest or at the
    /// head strikes him, in every frame of it, standing or kneeling. By his height alone the rounds went over him
    #[test]
    fn a_terrorist_is_aimed_at_where_his_body_is_posed() {
        let Some((mut sim, _)) = level("rm10") else { return };
        let Some(i) = sim.npcs.iter().position(|n| n.mind.is_some()) else { panic!("rm10 has terrorists") };
        sim.aim_at_seen_part = true;
        (sim.npcs[i].walking, sim.npcs[i].aiming) = (false, false);
        for (stance, gesture) in [(Stance::Kneel, Some("tic_3")), (Stance::Kneel, None), (Stance::Stand, None)] {
            sim.npcs[i].stance = Some(stance);
            for k in 0..60 {
                sim.time = 10.0 + k as f32 / 15.0;
                sim.npcs[i].gesture = gesture.map(|m| (m, 10.0));
                let head = head_of(&sim, i);
                let n = &sim.npcs[i];
                let feet = [n.pos[0], n.floor, n.pos[2]];
                for turn in 0..8 {
                    let (z, x) = (turn as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                    let eye = [feet[0] + 400.0 * x, feet[1] + 150.0, feet[2] + 400.0 * z];
                    let chest = sighting(&sim, eye, i).unwrap().aim;
                    for (name, at) in [("chest", chest), ("head", head)] {
                        let d = dist3(at, eye);
                        let dir = sub(at, eye).map(|v| v / d);
                        let hit = sim.characters.as_ref().unwrap().raycast(&sim.npcs[i], sim.time, sim.fall_clock(), eye, dir);
                        assert!(hit.is_some(), "{stance:?} {gesture:?} at {:.2} s from {turn}: the {name} at {at:?} over {feet:?}", sim.time);
                    }
                }
            }
        }
    }

    // Standing to fight, reloading and the look at a grenade, by the original's rules

    /// A member far from the one it follows, facing a terrorist that cannot be killed or see it
    fn far_fighter(brain: bool) -> (Sim, Squad, usize) {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        sim.original_brain = brain;
        // He is far enough to walk at the terrorist (`Sim::fight_on_the_move`); this is about leaving the leader
        sim.fight_on_the_move = false;
        let slot = squad.members()[0].slot;
        sim.players[HUMAN].player = Player::new([-450.0, 0.0, -450.0]);
        sim.players[slot].player = Player::new([450.0, 0.0, -450.0]);
        sim.npcs.push(blind_terrorist_at([450.0, 0.0, 300.0]));
        let eye = sim.eye(slot);
        squad.members[0].gunner.face_now(yaw_of(sub([450.0, 120.0, 300.0], eye)), 0.0);
        (sim, squad, slot)
    }

    #[test]
    fn a_member_with_a_target_stops_following_and_fights() {
        let moved = |brain: bool| {
            let (mut sim, mut squad, slot) = far_fighter(brain);
            let start = sim.players[slot].player.pos;
            let mut had_target = false;
            for _ in 0..(2.0 / TICK) as usize {
                let input = stand(&sim);
                squad.tick(&mut sim, HUMAN, input);
                had_target |= squad.members()[0].target().is_some();
            }
            assert!(had_target, "it saw the terrorist");
            flat(sim.players[slot].player.pos, start)
        };
        let stayed = moved(true);
        assert!(stayed < 40.0, "with a target it stood where it was: moved {stayed}");
        let followed = moved(false);
        assert!(followed > 100.0, "the old rule follows past the leash: moved {followed}");
    }

    /// Plain guns of the given reload classes ("subgun", "shotgun", ...), four spare magazines each
    fn guns_of(classes: &[&str]) -> Vec<(std::rc::Rc<crate::weapon::Weapon>, u32)> {
        let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
        classes.iter().map(|c| {
            let mut w = crate::weapon::parse(text).unwrap();
            w.reload_class = c.to_string();
            (std::rc::Rc::new(w), 4)
        }).collect()
    }

    /// Whether a lone member with `ammo` rounds in a gun of `class` starts a reload within a second,
    /// with a target in view held at bay (a recon team does not fire) or with none
    fn reloads_at(ammo: u32, class: &str, engaged: bool) -> bool {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        squad.team.mode = crate::plan::RoeMode::Recon;
        let slot = squad.members()[0].slot;
        sim.arm(slot, &guns_of(&[class]));
        sim.players[slot].ammo = ammo;
        if engaged {
            sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
            // Already on it, so that no tick passes without a target
            let aim = [0.0, 120.0, 500.0];
            squad.members[0].target = Some(Held { npc: 0, aim, seen_at: sim.time });
            squad.members[0].gunner.face_now(yaw_of(sub(aim, sim.eye(slot))), 0.0);
        }
        let mut reloaded = false;
        let mut targeted = false;
        for _ in 0..(1.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            reloaded |= sim.players[slot].reload_until.is_some();
            targeted |= squad.members()[0].target().is_some();
        }
        assert_eq!(targeted, engaged);
        reloaded
    }

    #[test]
    fn a_member_reloads_below_15_percent_only_when_not_engaging() {
        // 30 rounds: below 4.5, so 4 reloads and 6 does not
        assert!(reloads_at(4, "subgun", false), "4 of 30 with no one to fight");
        assert!(!reloads_at(6, "subgun", false), "6 of 30 is above 15%");
        assert!(!reloads_at(3, "subgun", true), "in a fight only an empty gun reloads");
    }

    #[test]
    fn a_shotgun_tops_up_when_not_engaging() {
        assert!(reloads_at(28, "shotgun", false), "a shotgun below full reloads");
        assert!(!reloads_at(28, "subgun", false));
        assert!(!reloads_at(28, "shotgun", true));
    }

    #[test]
    fn a_stock_member_with_a_shotgun_asks_for_shell_after_shell_until_it_is_full() {
        if crate::test_data_missing() {
            return;
        }
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        sim.reload_rules = true;
        squad.team.mode = crate::plan::RoeMode::Recon;
        let slot = squad.members()[0].slot;
        sim.arm(slot, &guns_of(&["shotgun"]));
        sim.players[slot].ammo = 27;
        let mut seen = vec![27];
        for _ in 0..(6.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            if seen.last() != Some(&sim.players[slot].ammo) {
                seen.push(sim.players[slot].ammo);
            }
        }
        assert_eq!(seen, [27, 28, 29, 30]);
    }

    #[test]
    fn an_empty_member_with_a_spare_crouches_and_reloads() {
        let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
        let slot = squad.members()[0].slot;
        sim.arm(slot, &guns_of(&["subgun"]));
        sim.players[slot].ammo = 0;
        sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
        let start = sim.players[slot].player.pos;
        let mut crouched_reloading = false;
        for _ in 0..(1.5 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            crouched_reloading |= sim.players[slot].reload_until.is_some() && sim.players[slot].player.crouched && squad.members()[0].target().is_some();
        }
        assert!(crouched_reloading, "it crouched to reload with a target in view");
        assert!(flat(sim.players[slot].player.pos, start) < 30.0, "where it stood");
        for _ in 0..(3.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
        }
        assert!(sim.players[slot].ammo > 0, "the reload finished");
    }

    #[test]
    fn an_empty_member_without_a_spare_switches_or_holds() {
        let run = |guns: &[&str], second_empty: bool| {
            let (mut sim, mut squad) = brain_room(1, 100.0, 50.0);
            let slot = squad.members()[0].slot;
            sim.arm(slot, &guns_of(guns));
            sim.players[slot].ammo = 0;
            sim.players[slot].reserve = 0;
            if second_empty {
                sim.players[slot].arms.held[1].ammo = 0;
            }
            sim.npcs.push(blind_terrorist_at([0.0, 0.0, 500.0]));
            let mut reloads = 0;
            for _ in 0..(2.0 / TICK) as usize {
                let input = stand(&sim);
                squad.tick(&mut sim, HUMAN, input);
                reloads += sim.players[slot].reload_until.is_some() as usize;
            }
            (sim.players[slot].arms.current, reloads)
        };
        // A secondary with rounds: it takes it out, and stays with it
        assert_eq!(run(&["subgun", "subgun"], false), (1, 0));
        // Nothing else with rounds, or no secondary: it holds, and never reloads
        assert_eq!(run(&["subgun", "subgun"], true), (0, 0));
        assert_eq!(run(&["subgun"], false), (0, 0));
    }

    #[test]
    fn a_grenade_in_sight_makes_the_whole_team_look_at_it_first() {
        let look = |brain: bool| {
            let (mut sim, mut squad) = brain_room(2, 100.0, 50.0);
            sim.original_brain = brain;
            let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
            let at = [0.0, 0.0, 100.0];
            let by = crate::sim::Occupant { slot: usize::MAX, joined: 0 };
            sim.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade { pos: at, vel: [0.0; 3], fuse: 5.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
            let to = |sim: &Sim, slot: usize| yaw_of(sub(at, sim.eye(slot)));
            let (a, b) = (to(&sim, slots[0]), to(&sim, slots[1]));
            squad.members[0].gunner.face_now(a, 0.0);
            squad.members[1].gunner.face_now(b + 90.0, 0.0);
            let mut crouched = [false; 2];
            for _ in 0..(0.25 / TICK) as usize {
                let input = stand(&sim);
                squad.tick(&mut sim, HUMAN, input);
                for k in 0..2 {
                    crouched[k] |= sim.players[slots[k]].player.crouched;
                }
            }
            let turned = angle_between(squad.members()[1].gunner.facing().0, to(&sim, slots[1])).abs();
            // (no cover here: after the look they crouch where they stand and wait)
            for _ in 0..(3.5 / TICK) as usize {
                let input = stand(&sim);
                squad.tick(&mut sim, HUMAN, input);
            }
            let up = slots.iter().all(|&s| !sim.players[s].player.crouched);
            (crouched, turned, up)
        };
        let (crouched, turned, up) = look(true);
        assert_eq!(crouched, [true, true], "the whole team crouched");
        assert!(turned < 20.0, "the one facing away turned to it: {turned}");
        assert!(up, "and stood again after the wait");
        assert_eq!(look(false).0, [false, false], "the old rule does not");
    }

    /// rm10's dining room: two members at one end of the table and a terrorist standing at the
    /// other. The chairs at the table have see-through metal backs whose panels stop bullets, as
    /// the level's files have them: from the members' side the panels hide his chest, though not
    /// his head. The team's AI `ai`, the original's brain or not, `aim_at_seen_part` as `rule`;
    /// ticked for `seconds`. Gives the members' rounds, their hits on him, and whom each member
    /// first took as a target. None without the level's files.
    fn rm10_chairs(ai: RainbowAi, brain: bool, rule: bool, on_the_move: bool, seconds: f32) -> Option<(usize, usize, Vec<Option<usize>>, usize)> {
        let (mut sim, _) = level("rm10")?;
        sim.npcs.retain(|n| n.mind.is_none());
        sim.original_brain = brain;
        sim.aim_at_seen_part = rule;
        sim.fight_on_the_move = on_the_move;
        sim.players[HUMAN].player = Player::new([33037.0, 32767.0, 29804.0]);
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, "data/map/rm10/rm10.map", None)));
        let spots = [[33214.0, 32767.0, 29603.0], [33261.0, 32767.0, 29726.0]];
        assert_eq!(squad.enlist_at(&mut sim, HUMAN, &spots, 2).len(), 2);
        squad.set_ai(ai, 3);
        // The scene is the aim from where they stand: the elite members fight him from there, not
        // from a place of cover (at this range, seen, they would go to one, and see him whole)
        // (`push` off: a member who walks as he fires comes to see him whole)
        squad.switches = Switches { cover: false, push: false, ..Switches::default() };
        let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
        let gun = std::rc::Rc::new(crate::weapon::parse(text).unwrap());
        let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
        for &slot in &slots {
            sim.arm(slot, &[(gun.clone(), 3)]);
        }
        let at = [32447.0, 32767.0, 30007.0];
        let mut npc = terrorist_at(at);
        npc.yaw = (spots[0][0] - at[0]).atan2(spots[0][2] - at[2]).to_degrees();
        sim.npcs.push(npc);
        let him = sim.npcs.len() - 1;
        // The scene: from each member's eye a chair's panel stops a bullet at the chest, the head is clear
        let height = sim.world.params().body_height(false);
        let (chest, head) = ([at[0], at[1] + 0.65 * height, at[2]], [at[0], at[1] + 0.94 * height, at[2]]);
        for &slot in &slots {
            let eye = sim.eye(slot);
            let d = dist3(eye, chest);
            let dir = sub(chest, eye).map(|v| v / d);
            let stop = sim.world.shot_hit(eye, dir, d).and_then(|h| h.material).map(|m| sim.level.drawn().materials.materials[m].filename.clone());
            assert_eq!(stop.as_deref(), Some("chair_metal_simp_1.tga"), "member {slot}'s line to the chest");
            assert!(can_hit(&sim, slot, eye, head, None), "member {slot}'s line to the head");
        }
        let (mut shots, mut hits) = (0, 0);
        let mut first: Vec<Option<usize>> = vec![None; slots.len()];
        for _ in 0..(seconds / TICK) as usize {
            let input = Input { yaw: sim.players[HUMAN].look.0, pitch: sim.players[HUMAN].look.1, ..Input::default() };
            for e in squad.tick(&mut sim, HUMAN, input) {
                if let Event::Shot { player, hit_character, .. } = e {
                    if slots.contains(&player) {
                        shots += 1;
                        hits += usize::from(hit_character);
                    }
                }
            }
            for (k, m) in squad.members().iter().enumerate() {
                if first[k].is_none() {
                    first[k] = m.target();
                }
            }
        }
        Some((shots, hits, first, him))
    }

    /// A report on rm10: a terrorist at the end of the dining room's table shot two teammates in
    /// turn while both held him as their target and never fired. From the teammates' side the
    /// chair backs hide his chest, though not his head, so they saw him and held fire. A member
    /// who sees him fires at what his bullets reach.
    #[test]
    fn on_rm10_a_member_fires_at_a_terrorist_whose_chest_is_behind_the_chair_backs() {
        // With the original's brain, as a live game has it, and without
        for brain in [false, true] {
            let Some((shots, hits, first, him)) = rm10_chairs(RainbowAi::Elite, brain, true, false, 10.0) else { return };
            assert!(first.iter().any(|t| *t == Some(him)), "no member took him for a target (brain {brain})");
            assert!(shots > 0, "the members held their fire (brain {brain})");
            assert!(hits > 0, "{shots} rounds and none reached him (brain {brain})");
        }
    }

    /// The same scene without `aim_at_seen_part`, as every recording before it was made: the elite
    /// members see him by his head, take him for their target as they do with the rule, and hold
    /// their fire. The head's aim changes whom they fight not at all.
    #[test]
    fn on_rm10_without_aim_at_seen_part_the_elite_members_take_him_and_hold_their_fire() {
        let Some((shots, _, first, him)) = rm10_chairs(RainbowAi::Elite, false, false, false, 4.0) else { return };
        assert!(first.iter().any(|t| *t == Some(him)), "no member took him for a target");
        assert_eq!(shots, 0, "the members fired");
        // With the rule the first member's rounds may drop him before the second takes anyone; the
        // ones who take a target take him, as without it
        let Some((_, _, with_rule, _)) = rm10_chairs(RainbowAi::Elite, false, true, false, 4.0) else { return };
        assert_eq!(with_rule[0], first[0], "the rule changed whom the first member took");
        assert!(with_rule.iter().chain(&first).flatten().all(|&t| t == him), "{with_rule:?} {first:?}");
    }

    /// The original's team AI, with the original's brain and without it: it saw a terrorist only
    /// by his chest, so it never saw the one behind the chair backs. With `aim_at_seen_part` it
    /// sees him by his head too, aims there and fires; without it, it does as before.
    #[test]
    fn on_rm10_the_original_team_ai_fires_at_the_head_it_sees_over_the_chair_backs() {
        for brain in [false, true] {
            let Some((shots, hits, first, him)) = rm10_chairs(RainbowAi::Original, brain, true, false, 6.0) else { return };
            assert!(first.iter().any(|t| *t == Some(him)), "no member took him for a target (brain {brain})");
            assert!(shots > 0, "the members held their fire (brain {brain})");
            assert!(hits > 0, "{shots} rounds and none reached him (brain {brain})");
            let Some((shots, _, first, _)) = rm10_chairs(RainbowAi::Original, brain, false, false, 6.0) else { return };
            assert_eq!((shots, first.iter().flatten().count()), (0, 0), "without the rule he was not seen (brain {brain})");
        }
    }

    // The original's fire gate does not ask whether the shot's line is clear, and its aim stays on the chest
    #[test]
    fn on_rm10_the_original_ai_fires_at_the_chest_though_its_bullets_stop_in_the_chair() {
        let Some((shots, _, first, him)) = rm10_chairs(RainbowAi::Original, true, true, true, 6.0) else { return };
        assert!(first.iter().any(|t| *t == Some(him)), "no member took him for a target");
        assert!(shots > 0, "the members held their fire");
    }

    /// A terrorist whose chest a member's shot reaches is seen and aimed at as before: the rule
    /// changes nothing of the game, tick by tick
    #[test]
    fn a_terrorist_whose_chest_is_clear_is_fought_the_same_with_aim_at_seen_part_or_without() {
        for brain in [false, true] {
            let fight = |rule: bool| {
                let (mut sim, mut squad) = room(1);
                sim.original_brain = brain;
                sim.aim_at_seen_part = rule;
                sim.npcs.push(terrorist_at([0.0, 0.0, 500.0]));
                let mut sums = Vec::new();
                let mut targets = Vec::new();
                for _ in 0..(4.0 / TICK) as usize {
                    let input = stand(&sim);
                    squad.tick(&mut sim, HUMAN, input);
                    sums.push(sim.checksum());
                    targets.push(squad.members()[0].target());
                }
                (sums, targets)
            };
            let (off, on) = (fight(false), fight(true));
            assert!(off.1.iter().any(Option::is_some), "the member never took him (brain {brain})");
            assert_eq!(off.1, on.1, "whom the member fights (brain {brain})");
            assert_eq!(off.0, on.0, "the game (brain {brain})");
        }
    }

    #[test]
    fn nobrainer_preserves_teammate_facing_and_ignores_observer_input() {
        let (mut sim, mut squad) = room(1);
        let mate = squad.members[0].slot;
        let mate_look = (crate::sim::quantize(135.0), crate::sim::quantize(-15.0));
        sim.players[mate].look = mate_look;
        sim.apply_cheats(crate::cheats::Line::of_words(["nobrainer"]), HUMAN);
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert_eq!(sim.players[mate].look, mate_look, "NoBrainer must not snap teammate facing to north/level");

        // In observer mode, NoBrainer must not pass observer input to the watched operative
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        let obs_input = Input { observer: Some([400.0, 200.0, 400.0]), ..Input::default() };
        squad.tick(&mut sim, HUMAN, obs_input);
        assert!(sim.players[HUMAN].controlled, "watched operative must stay controlled under NoBrainer");
        assert!(sim.players[HUMAN].last_observer.is_none(), "observer camera must not overwrite watched operative's last_observer");
    }
}
