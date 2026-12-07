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
use crate::sim::terrorist::kneels;
use crate::gesture::TapKind;
use crate::telemetry::{AiEvent, GAP_AT};
use crate::sim::{Event, Input, MAX_PLAYERS, PlayerState, Sim, TICK, dequantize, door_target, movement};

pub mod team;

type V3 = [f32; 3];

/// Single file: how far behind the one ahead of it a member keeps, how far it may be before it
/// moves up, and how far before it runs (a walk or a run to match the one ahead until then)
const GAP: f32 = 100.0;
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
const SIGHT: f32 = 3500.0;
const FIELD: f32 = 140.0;
const RETURN_FIRE: f32 = 8.0;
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
    TeamCover,
    TeamDefend,
    /// Whether the team keeps to the player or runs its plan
    TeamFollow,
    /// Cycle the team's mode (assault, infiltrate, recon, escort) and its speed (blitz, normal, cautious)
    TeamRoe,
    TeamSpeed,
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
    /// steps and goes to the next; for one that follows the player, the HUD's cursor goes on
    TeamSkip,
}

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
            "cover" | "teamcover" => Some(Command::TeamCover),
            "defend" | "teamdefend" => Some(Command::TeamDefend),
            "follow" | "teamfollow" => Some(Command::TeamFollow),
            "roe" | "teamroe" => Some(Command::TeamRoe),
            "speed" | "teamspeed" => Some(Command::TeamSpeed),
            "prev" | "teamprev" => Some(Command::TeamPrev),
            "next" | "teamnext" => Some(Command::TeamNext),
            "status" | "teamstatus" => Some(Command::TeamStatus),
            "holdcontrol" | "teamholdcontrol" => Some(Command::TeamHoldControl),
            "snipercontrol" | "teamsnipercontrol" => Some(Command::TeamSniperControl),
            "skip" | "teamskip" => Some(Command::TeamSkip),
            other => Command::of_go_code(other.strip_prefix("gocode").unwrap_or(other)),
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
            Command::TeamCover => "teamcover",
            Command::TeamDefend => "teamdefend",
            Command::TeamFollow => "teamfollow",
            Command::TeamRoe => "teamroe",
            Command::TeamSpeed => "teamspeed",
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
            Command::TeamCover => "team cover",
            Command::TeamDefend => "team defend",
            Command::TeamFollow => "team follow",
            Command::TeamRoe => "team roe",
            Command::TeamSpeed => "team speed",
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

struct Sighting {
    npc: usize,
    aim: V3,
    dist: f32,
}

/// One of the player's teammates
pub struct Member {
    pub slot: usize,
    pub doing: Doing,
    gunner: Bot,
    nav: Option<Navigator>,
    hp: f32,
    hit_at: f32,
    /// When it last lost health after it had a first reading of it: a team on recon fires only then
    hurt_at: f32,
    target: Option<Held>,
    /// The terrorists seen at the last scan, which is not made every tick
    seen: Vec<usize>,
    pursuit: Option<V3>,
    /// No route is asked for before this time, after one was not found
    path_wait: f32,
    no_direct_until: f32,
    backing: bool,
    still_since: f32,
    listen: Option<(f32, f32)>,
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
}

impl Member {
    fn new(slot: usize, nav: Option<&Navigation>, now: f32, yaw: f32) -> Member {
        let skill = Skill {
            reaction: 0.1 + 0.2 * ((slot * 37) % 10) as f32 / 10.0,
            aim_error: 1.5,
            turn_rate: 540.0,
            sight: SIGHT,
            field: FIELD,
            grenade_every: 1e9,
            recoil_climb: 2.0,
            recoil_recover: 10.0,
        };
        let mut gunner = Bot::gunner(skill, 0x5ca1_ab1e ^ (slot as u64 + 1) * 0x9e37);
        gunner.face_now(yaw, 0.0);
        Member {
            slot,
            doing: Doing::Waiting,
            gunner,
            nav: nav.map(Navigator::new),
            hp: f32::INFINITY,
            hit_at: f32::NEG_INFINITY,
            hurt_at: f32::NEG_INFINITY,
            target: None,
            seen: Vec::new(),
            pursuit: None,
            path_wait: 0.0,
            no_direct_until: 0.0,
            backing: false,
            still_since: now,
            listen: None,
            check: (f32::NEG_INFINITY, [0.0; 3]),
            stuck: 0,
            retries: 0,
            gap: false,
            rounds: 0,
            burst: 0,
            rest_until: 0.0,
            fired_at: f32::NEG_INFINITY,
            ladder_press: f32::NEG_INFINITY,
        }
    }

    /// The terrorists (indices into `Sim::npcs`) it saw at its last look round
    pub fn seen(&self) -> &[usize] {
        &self.seen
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
        let speed = |m| movement::pace(m, p.player.crouched, p.wounds, p.leg_wounds);
        let walking = moving && p.moved_speed < (speed(movement::Movement::Walk) + speed(movement::Movement::Run)) / 2.0;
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

/// What a member's route says for this tick
struct Route {
    /// The way it walks, if it does
    heading: Option<f32>,
    /// Where it looks, standing, and the door it presses use for
    look: Option<V3>,
    door: Option<usize>,
    direct: bool,
}

impl Route {
    fn none() -> Route {
        Route { heading: None, look: None, door: None, direct: false }
    }
}

/// What the squad decided for a tick
struct Thought {
    /// One input for each player slot; the player's is for the caller to fill
    inputs: Vec<Input>,
    /// Members put somewhere else
    moves: Vec<(usize, V3)>,
}

pub struct Squad {
    nav: Option<Rc<Navigation>>,
    members: Vec<Member>,
    order: Order,
    /// The way the squad faces, from which the arcs are taken: where the player looks, or when
    /// holding or sent, where they looked at the order
    front: f32,
    hurry_until: f32,
    ticks: u64,
    /// How many stuck members have been put somewhere else
    pub relocated: u32,
    /// What it did that the telemetry reports, for the caller to take (see telemetry.rs)
    pub events: Vec<AiEvent>,
    /// The names the plan gives the operatives, by slot, for the caption of a takeover
    names: Vec<(usize, String)>,
    /// The teammates the player has selected (tagged), by slot, in the order they were picked
    selected: Vec<usize>,
    /// This team's plan, orders, rules of engagement and what it is doing (see `team`)
    pub team: team::TeamState,
    /// The other teams of the mission, which no one leads: each runs its own plan. Only the
    /// squad the player is in has them.
    others: Vec<Squad>,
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
    /// Whether the team goes into the room after a room order of the player's (a flashbang, a frag,
    /// a breach): a room clear after the step. Ours, a setting: the original's step ends with the
    /// bang and the team goes back to what it did before.
    pub room_entry: bool,
    /// What the team said to the player's orders, for the caller to play (see `take_said`)
    said: Vec<Said>,
    /// The word of the last order, in the original's capitals, and when it stops being shown
    caption: Option<(String, f32)>,
    /// The order bar's two toggles, hold control and sniper control (snipers told to hold their fire)
    hold_control: bool,
    snipers_hold: bool,
    /// The sex of an operative's voice, by slot; a man's when it is not known
    sexes: Vec<(usize, Sex)>,
    barks: Barks,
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
}

/// What the squad has seen of the world, to know what the team has cause to call out
#[derive(Default)]
struct Barks {
    /// How many terrorists were down, and how many hostages, a tick ago; unknown before the first
    down: Option<(usize, usize)>,
}

/// How long the word of the last order stays in the HUD's order place
pub const ORDER_SHOWN: f32 = 3.0;

/// How long after a change of the team's rules its leader answers: the original stamps the change a
/// second ahead and answers when the stamp comes
const ROE_ANSWER_AFTER: f32 = 1.0;

/// What a team's status call adds to its colour, by what the team is doing:
/// `None` when the team does not report at all. A team on the move says its mode (assaulting,
/// infiltrating, recon, escorting), one waiting for a go code says it is waiting, one that has
/// run its plan is in position.
fn state_kind(line: &team::TeamLine) -> Option<u8> {
    use crate::plan::RoeMode;
    let by_mode = match line.mode {
        RoeMode::Engage => voice::K_ASSAULTING,
        RoeMode::SilentEngage => voice::K_INFILTRATING,
        RoeMode::Recon => voice::K_RECON,
        RoeMode::Escort => voice::K_ESCORTING,
    };
    match line.step.as_str() {
        "out" => None,
        "hold" => Some(voice::K_HOLDING),
        "WaitFor" => Some(voice::K_WAITING),
        "waiting" => Some(voice::K_IN_POSITION),
        "Cover" => Some(voice::K_COVERING),
        "Defend" => Some(voice::K_DEFENDING),
        "Snipe" => Some(voice::K_SNIPING),
        "BreachDoor" => Some(voice::K_BREACHING),
        _ => Some(by_mode),
    }
}

impl Squad {
    pub fn new(nav: Option<Navigation>) -> Squad {
        if let Some(nav) = &nav {
            nav.search_slots(3);
        }
        Squad { nav: nav.map(Rc::new), members: Vec::new(), order: Order::Follow, front: 0.0, hurry_until: 0.0, ticks: 0, relocated: 0, events: Vec::new(), names: Vec::new(), selected: Vec::new(), team: team::TeamState::default(), others: Vec::new(), go_codes: [f32::NEG_INFINITY; 4], roe_ready: 0.0, scripts: Vec::new(), spots: Vec::new(), pending: Vec::new(), room_entry: true, said: Vec::new(), caption: None, hold_control: false, snipers_hold: false, sexes: Vec::new(), barks: Barks::default() }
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

    /// The word of the last order (FLASHBANG ROOM, GO CODE ALPHA...), while it is still shown at `now`
    pub fn order_caption(&self, now: f32) -> Option<&str> {
        self.caption.as_ref().filter(|(_, until)| now < *until).map(|(w, _)| w.as_str())
    }

    /// The doorway of the team's last room order (or plan step) and its doors, once one is found
    pub fn room_order(&self) -> Option<(team::room::Doorway, &[usize])> {
        self.team.room.as_ref().map(|(d, doors)| (*d, doors.as_slice()))
    }

    pub fn hold_control(&self) -> bool {
        self.hold_control
    }

    pub fn snipers_hold(&self) -> bool {
        self.snipers_hold
    }

    /// Say what the plan calls the operative in `slot`
    pub fn name(&mut self, slot: usize, name: &str) {
        self.names.retain(|(s, _)| *s != slot);
        self.names.push((slot, name.to_string()));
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
        let mut slots: Vec<usize> = self.members.iter().map(|m| m.slot).chain([human]).collect();
        slots.sort_unstable();
        slots
    }

    /// Whether every operative of the team, the player's too, is down
    pub fn all_down(&self, sim: &Sim, human: usize) -> bool {
        self.team_slots(human).into_iter().all(|s| !alive(sim, s))
    }

    /// When the player at `human` has fallen, the next living member takes over: who does, if
    /// anyone. When none of their team is up, the leader of the next team with someone up. Nothing
    /// happens while the player stands.
    pub fn hand_over(&mut self, sim: &mut Sim, human: usize) -> Option<usize> {
        if alive(sim, human) {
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
        self.change(sim, human, "switch")
    }

    fn change(&mut self, sim: &mut Sim, human: usize, why: &'static str) -> Option<usize> {
        let to = next_living(&self.team_slots(human), human, |s| alive(sim, s))?;
        let k = self.members.iter().position(|m| m.slot == to)?;
        self.members.remove(k);
        let yaw = dequantize(sim.players[human].look.0);
        self.members.push(Member::new(human, self.nav.as_deref(), sim.time, yaw));
        // The squad faces as its new leader does, unless it holds or is sent somewhere
        if self.order == Order::Follow {
            self.front = dequantize(sim.players[to].look.0);
        }
        self.events.push(AiEvent::Takeover { t: sim.time, from: human, to, why, team: self.team.number });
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
        let feet = sim.players[human].player.pos;
        let mut near: Vec<V3> = Vec::new();
        for p in spots {
            // A spot is a little above its floor
            let Some(floor) = sim.world.ground_at(p[0], p[2], p[1] + 100.0) else { continue };
            let spot = [p[0], floor, p[2]];
            let clear = sim.world.wall_clearance(&Player::new(spot)) >= 0.0;
            if clear && (flat(spot, feet) > 60.0 || (floor - feet[1]).abs() > 100.0) && near.iter().all(|q| flat(*q, spot) > 30.0) {
                near.push(spot);
            }
        }
        self.join(sim, human, near, count)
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
        sim.players[m.slot].peek = None;
        m.gunner.face_now(yaw, 0.0);
        if let Some(n) = m.nav.as_mut() {
            n.interrupt();
        }
        (m.pursuit, m.target, m.listen, m.stuck, m.retries, m.gap, m.backing) = (None, None, None, 0, 0, false, false);
        m.check = (f32::NEG_INFINITY, spot);
        m.path_wait = 0.0;
        m.still_since = sim.time;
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
        let look = Look::new(sim, human, aim);
        let mut picked = "none";
        let mut dynamic: Option<String> = None;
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
            Command::TeamCover => self.order_step(sim, human, &look, team::OrderKind::Cover),
            Command::TeamDefend => self.order_step(sim, human, &look, team::OrderKind::Defend),
            Command::TeamFollow => {
                let follow = !self.team.follow;
                self.set_follow(follow);
                if follow { "Team: Follow" } else { "Team: Run plan" }
            }
            Command::TeamRoe => {
                dynamic = Some(self.cycle_mode(sim.time));
                "ROE mode"
            }
            Command::TeamSpeed => {
                dynamic = Some(self.cycle_speed(sim.time));
                "ROE speed"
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
                self.snipers_hold = !self.snipers_hold;
                if self.snipers_hold { "Snipers hold" } else { "Snipers fire" }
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
                    self.stack_at(sim, door, point)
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
        let refused = matches!(text, "Can't go there" | "No team" | "No one there" | "No door" | "No flashbangs" | "No frags" | "No waypoint");
        let why = match text {
            "No waypoint" => "the plan has no point left to go on to",
            "No team" => "no teammate on his feet to order",
            "No one there" => "no teammate under the crosshair",
            "Can't go there" => "no floor to send them to where the player looks, or no way to it",
            "No door" => "no door where the player looks",
            "No flashbangs" => "no teammate carries a flashbang",
            "No frags" => "no teammate carries a frag grenade",
            other => other,
        };
        self.events.push(AiEvent::Order { t: sim.time, order: command.name(), done: false, refused, why: why.to_string() });
        let shown = dynamic.unwrap_or_else(|| text.to_string());
        self.answer(sim, human, command, text, &shown, refused, picked);
        sim.players[human].message = (shown, sim.time + CAPTION);
        text
    }

    /// What the team says to an order and what the HUD calls it: a refusal is said as `Cant`, an
    /// order in its own voice line, spoken by the leader of the team that obeys it
    fn answer(&mut self, sim: &Sim, human: usize, command: Command, text: &str, shown: &str, refused: bool, picked: &str) {
        let speaker = self.up(sim).first().copied().unwrap_or(human);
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
                Command::TeamSnipe => (Some("SNIPE".into()), Some(Line::Snipe)),
                Command::TeamCover => (Some("COVER".into()), Some(Line::Cover)),
                Command::TeamDefend => (Some("DEFEND".into()), Some(Line::Defend)),
                Command::TeamFollow if self.team.follow => (Some("FOLLOW ME".into()), Some(Line::Follow)),
                Command::TeamFollow => (Some("RUN PLAN".into()), Some(Line::Go)),
                // The one-second hold-off between changes says "Wait": nothing is changed, nothing said
                Command::TeamRoe | Command::TeamSpeed if shown == "Wait" => (None, None),
                Command::TeamRoe | Command::TeamSpeed => (Some(format!("ROE {}", shown.to_ascii_uppercase())), Some(Line::Kind(self.roe_answer(sim)))),
                Command::GoCode(n) => (Some(format!("GO CODE {}", ["ALPHA", "BRAVO", "CHARLIE", "DELTA"][(n as usize).min(3)])), Some(Line::GoCode(n))),
                Command::TeamStatus => (Some("STATUS REPORT".into()), Some(Line::Status)),
                Command::TeamHoldControl => (Some(text.to_ascii_uppercase()), Some(Line::Ack)),
                Command::TeamSkip => (Some("NEXT WAYPOINT".into()), None),
                Command::TeamSniperControl if self.snipers_hold => (Some("SNIPERS HOLD".into()), Some(Line::SnipersHold)),
                Command::TeamSniperControl => (Some("SNIPERS FIRE".into()), Some(Line::SnipersFire)),
                Command::Smart => match picked {
                    "door" => (Some("STACK UP".into()), Some(Line::Roger)),
                    "floor" => (Some("MOVING OUT".into()), Some(Line::Go)),
                    "nothing" => (Some("FALL IN".into()), Some(Line::Regroup)),
                    _ => (None, None),
                },
                Command::Next | Command::TeamNext | Command::TeamPrev | Command::Select => (None, None),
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
                self.said.push(Said { line, speaker: human, roll, then: None, due: 0.0 });
                self.status_answers(sim, roll);
            }
            // "Hold up" or "standing by" is the player's, and the release is the team leader's
            (Command::Hold, Some(line)) if !refused && line == Line::Hold => self.said.push(Said { line, speaker: human, roll, then: None, due: 0.0 }),
            // The answer to a change of rules comes a second after, as the original's one-second hold-off ends
            (Command::TeamRoe | Command::TeamSpeed, Some(line)) => self.said.push(Said { line, speaker, roll, then: None, due: sim.time + ROE_ANSWER_AFTER }),
            (_, Some(line)) => self.said.push(Said { line, speaker, roll, then: None, due: 0.0 }),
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
            let Some(&leader) = t.up(sim).first() else { continue };
            let line = t.line(sim, None);
            if let Some(state) = state_kind(&line) {
                said.push(Said { line: Line::Kind(voice::colour_kind(t.team.number)), speaker: leader, roll, then: Some(Line::Kind(state)), due: 0.0 });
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
                self.said.push(Said { line: Line::Kind(voice::K_WATCH), speaker: hit, roll, then: None, due: 0.0 });
            }
        }
        let down = sim.npcs.iter().enumerate().filter(|(i, n)| n.mind.is_some() && n.health.is_dead() && !sim.is_hostage(*i)).count();
        let hostages = sim.npcs.iter().enumerate().filter(|(i, n)| n.health.is_dead() && sim.is_hostage(*i)).count();
        let seen = self.barks.down.replace((down, hostages));
        let Some((was_down, was_hostages)) = seen else { return };
        let Some(&caller) = self.up(sim).first() else { return };
        if down > was_down {
            // One of three, as the original's roll of 100 splits
            let k = match roll % 100 {
                0..=32 => 0,
                33..=66 => 1,
                _ => 2,
            };
            self.said.push(Said { line: Line::Kind(voice::K_TANGO_DOWN + k), speaker: caller, roll, then: None, due: 0.0 });
        }
        if hostages > was_hostages {
            self.said.push(Said { line: Line::Kind(voice::K_HOSTAGE_DOWN), speaker: caller, roll, then: None, due: 0.0 });
        }
    }

    /// Fall in on the player
    fn fall_in(&mut self, sim: &Sim) {
        self.cancel_orders();
        self.order = Order::Follow;
        self.hurry_until = sim.time + 8.0;
    }

    /// The first member goes to `point` and holds there, and the rest follow it
    fn send_to(&mut self, sim: &Sim, human: usize, point: V3) {
        self.cancel_orders();
        let feet = sim.players[human].player.pos;
        self.front = yaw_of(sub(point, feet));
        self.order = Order::Go { point, reached: false };
    }

    /// Stack the team up at `door`: the first member to `point`, on the player's side of it, and the
    /// rest in file behind, all facing the door
    fn stack_at(&mut self, sim: &Sim, door: usize, point: V3) -> &'static str {
        self.cancel_orders();
        self.front = yaw_of(sub(sim.doors[door].center(0.0), point));
        self.order = Order::Stack { door, point, reached: false };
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
    /// teammate on his feet: nothing to order. A teammate under the crosshair. A door under it. A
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
        match door_target(look.eye, look.dir, &sim.doors, &sim.door_states) {
            Some(door) => self.stack_up(sim, door, feet),
            None => Smart::Nothing,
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

    /// Give each member its input for this tick, and say who is put somewhere else
    fn think(&mut self, sim: &Sim, human: usize) -> Thought {
        let now = sim.time;
        self.ticks += 1;
        let mut thought = Thought { inputs: vec![Input::default(); sim.players.len()], moves: Vec::new() };
        let leader = sim.players.get(human).filter(|p| p.active && p.respawn_at.is_none());
        if let (Some(p), Order::Follow) = (leader, self.order) {
            self.front = dequantize(p.look.0);
        }
        let mut members = std::mem::take(&mut self.members);
        let up: Vec<usize> = (0..members.len()).filter(|&k| alive(sim, members[k].slot)).collect();
        for (k, m) in members.iter_mut().enumerate() {
            if !up.contains(&k) {
                m.doing = Doing::Down;
            }
        }

        // Who each fights: its own target while it sees it and no one before it has it, else
        // the nearest not yet taken, and only when all are taken, one that is
        let mut taken: Vec<usize> = Vec::new();
        for &k in &up {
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
            let turn = (self.ticks + k as u64) % 4 == 0 || (m.target.is_some() && (self.ticks + k as u64) % 2 == 0);
            let seen: Vec<Sighting> = if turn {
                let found = scan(sim, eye, m.gunner.facing().0, all_round);
                m.seen = found.iter().map(|s| s.npc).collect();
                found
            } else {
                m.seen.iter().filter_map(|&i| sighting(sim, eye, i)).filter(|s| can_hit(sim, eye, s.aim, s.dist)).collect()
            };
            let keep = m.target.and_then(|t| seen.iter().find(|s| s.npc == t.npc && !taken.contains(&s.npc)));
            let pick = keep
                .or_else(|| seen.iter().filter(|s| !taken.contains(&s.npc)).min_by(|a, b| a.dist.total_cmp(&b.dist)))
                .or_else(|| m.target.and_then(|t| seen.iter().find(|s| s.npc == t.npc)))
                .or_else(|| seen.iter().min_by(|a, b| a.dist.total_cmp(&b.dist)));
            match pick {
                Some(s) => {
                    taken.push(s.npc);
                    m.target = Some(Held { npc: s.npc, aim: s.aim, seen_at: now });
                }
                None if m.target.is_some_and(|t| now - t.seen_at > LOSE_AFTER) => {
                    m.target = None;
                    m.gunner.stand_down();
                }
                None => {}
            }
        }

        // A team on recon fires only when fired upon: when any of its members was hit just now
        let fired_upon = up.iter().any(|&k| now - members[k].hurt_at < RETURN_FIRE);
        let recon = self.team.mode == crate::plan::RoeMode::Recon;
        let gait = self.forced_gait();
        let mut reached = false;
        for (rank, &k) in up.iter().enumerate() {
            let slot = members[k].slot;
            let feet = sim.players[slot].player.pos;
            let eye = sim.eye(slot);
            // A member a step puts at a spot of its own goes there, and faces what the step says
            let spot = self.spots.iter().find(|s| s.slot == slot).copied();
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
                Order::Hold => true,
                Order::Go { reached: true, .. } | Order::Stack { reached: true, .. } => rank == 0 && pace.is_some_and(|p| flat(feet, p.at) <= 3.0 * POINT_ARRIVE),
                _ => false,
            });
            let follower = up.get(rank + 1).map(|&f| (sim.players[members[f].slot].player.pos, members[f].stuck));
            let m = &mut members[k];
            m.gunner.advance();

            let (d, dy) = pace.map_or((0.0, 0.0), |p| (flat(feet, p.at), (feet[1] - p.at[1]).abs()));
            let arrive = if spot.is_some() { team::SPOT_ARRIVE } else if pace.is_some_and(|p| p.point) { POINT_ARRIVE } else { WAIT_WITHIN };
            let near = pace.is_some_and(|_| d <= arrive && dy < 150.0);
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
            let straggled = !hold && spot.is_none() && d <= RUN_BEYOND && follower.is_some_and(|(at, stuck)| flat(feet, at) > STRAGGLER && stuck < 2);
            let held = m.target;
            let engaged = held.is_some();
            let fight_here = engaged && pace.is_none_or(|p| p.point || d <= LEASH);
            let stay = hold || near || straggled || fight_here;
            if pace.is_some_and(|p| p.moving) {
                m.still_since = now;
            }
            let pace_still = pace.is_some_and(|p| !p.moving) && now - m.still_since >= CROUCH_AFTER;

            let mut input = Input { run: true, ..Input::default() };
            let mut dodging = false;
            // At a spot of a step's it stands, as the original's stack does
            input.crouch = !hold && spot.is_none() && (pace.is_some_and(|p| p.crouched) || (near && pace_still && !engaged));
            if let Some(h) = held {
                let mut shot = m.gunner.shoot_at(sim, slot, h.npc, h.aim);
                // With a friend in the line it holds its fire, and steps aside for a clear shot
                if let Some(side) = friend_blocking(sim, slot, eye, h.aim) {
                    shot.fire = false;
                    (input.right, input.left) = (side > 0.0, side <= 0.0);
                    dodging = true;
                }
                // It fires only at what its bullet reaches, and only with the spread at the target
                // tight, checked for every shot
                let dist = dist3(h.aim, eye);
                shot.fire = shot.fire && can_hit(sim, eye, h.aim, dist) && sim.players[slot].aim.angle * dist <= FIRE_SPREAD;
                // A gun set to single shots or bursts fires with each pull: the trigger is let go
                // every other tick, as a hand does
                let mode = sim.players[slot].arms.mode();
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
                input.fire = shot.fire && (!recon || fired_upon);
            }

            // On a ladder it climbs the way it came on (nothing else is done there: the route
            // waits, as the member's gun would, until it is off)
            let on_ladder = sim.players[slot].ladder;
            let mut route = Route::none();
            if !stay && on_ladder.is_none() {
                if let Some(p) = pace {
                    let goal = p.at;
                    let my_turn = (self.ticks + k as u64) % up.len() as u64 == 0;
                    route = m.route(sim, self.nav.as_deref(), goal, my_turn, now);
                }
            } else if let Some(n) = m.nav.as_mut() {
                if m.pursuit.is_some() {
                    n.interrupt();
                    m.pursuit = None;
                }
            }
            let hurry = now < self.hurry_until;
            let walking = pace.is_some_and(|p| p.walking) && d <= RUN_BEYOND && !hurry;
            // The rear guard backs up toward the one ahead while close, facing the way it came
            m.backing = rank == 2 && route.direct && route.heading.is_some() && !engaged && if m.backing { d < BACK_EXIT } else { d < BACK_ENTER };
            input.run = (!walking || m.backing) && !dodging;
            // A leader on its plan keeps the gait its team's speed gives
            if let (0, Some(gait), Some(_)) = (rank, gait, route.heading) {
                input.run = gait == team::Gait::Run && !dodging;
                input.crouch = gait == team::Gait::Crouch;
            }

            // At the end of a ladder its way climbs: it faces the ladder and presses use
            let mounting = m.nav.as_ref().and_then(|n| n.ladder).filter(|_| on_ladder.is_none());
            // Where it looks
            if engaged {
                if let (Some(heading), false) = (route.heading, dodging) {
                    walk_keys(&mut input, m.gunner.facing().0, heading);
                }
            } else {
                let facing = m.gunner.facing().0;
                let (yaw, pitch) = match (route.heading, route.look) {
                    (Some(heading), _) if m.backing => (heading + 180.0, 0.0),
                    (Some(heading), _) => (heading, 0.0),
                    (None, Some(look)) if mounting.is_some() => (yaw_of(sub(look, eye)), 0.0),
                    (None, Some(look)) if route.door.is_some() => {
                        let d = sub(look, eye);
                        (yaw_of(d), crate::net::bot::pitch_of(d))
                    }
                    _ if spot.is_some() => {
                        let f = spot.map_or(eye, |s| s.face);
                        (yaw_of(sub(f, eye)), 0.0)
                    }
                    _ => match m.listen.filter(|&(_, until)| until > now) {
                        Some((yaw, _)) => (yaw, 0.0),
                        None => (arc_yaw(sim, feet, rank, self.front), 0.0),
                    },
                };
                m.gunner.turn(yaw, pitch, TURN);
                if let Some(heading) = route.heading {
                    let want = if m.backing { heading + 180.0 } else { heading };
                    if angle_between(facing, want).abs() < 50.0 {
                        input.forward = !m.backing;
                        input.back = m.backing;
                    }
                }
            }
            if let Some(k) = route.door {
                let (yaw, pitch) = m.gunner.facing();
                let f = movement::forward(yaw, pitch);
                if door_target(eye, [f[0], f[1], -f[2]], &sim.doors, &sim.door_states) == Some(k) && m.nav.as_mut().is_some_and(|n| n.press_door(k, now)) {
                    input.use_key = true;
                }
            }
            if let Some(LadderMove::Mount { index, busy, .. }) = mounting {
                let to = sim.ladders.get(index).map(|l| yaw_of(sub(l.mid, feet)));
                let facing = to.is_some_and(|yaw| angle_between(m.gunner.facing().0, yaw).abs() < LADDER_FACE);
                if !busy && facing && now - m.ladder_press >= LADDER_PRESS && sim.ladder_target(slot).is_some_and(|t| t.0 == index) {
                    input.use_key = true;
                    m.ladder_press = now;
                }
            }
            if let Some(on) = on_ladder {
                // Up or down, looking where it was; no gun, no sideways, no crouching
                input = Input { run: true, forward: on.going_up, back: !on.going_up, ..Input::default() };
            }
            m.doing = if engaged { Doing::Fighting } else if route.heading.is_some() { Doing::Following } else { Doing::Waiting };
            let (look_yaw, look_pitch) = m.gunner.facing();
            input.set_look(look_yaw, look_pitch);
            m.gunner.top_up(sim, slot, &mut input);

            // Stuck: it means to move, and has not
            if m.check.0 == f32::NEG_INFINITY {
                m.check = (now, feet);
            }
            if now - m.check.0 >= 1.0 {
                let wants = !stay && pace.is_some() && on_ladder.is_none() && mounting.is_none();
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
                        if let Some(spot) = relocation(sim, self.nav.as_deref(), human, &p, slot) {
                            self.events.push(AiEvent::MemberStuck { t: now, slot, at: feet, secs: m.stuck as f32, put_back: true });
                            thought.moves.push((slot, spot));
                            m.check = (now, spot);
                            m.stuck = 0;
                            m.retries = 0;
                        }
                    }
                }
            }
            // Throwing a grenade, it does nothing else
            if let Some(sc) = self.scripts.iter().find(|sc| sc.slot == slot) {
                m.gunner.face_now(sc.yaw, sc.pitch);
                input = Input { run: true, grenade: sc.grenade, fire: sc.fire, gun: sc.gun, use_key: sc.use_key, ..Input::default() };
                input.set_look(sc.yaw, sc.pitch);
            }
            thought.inputs[slot] = input;
        }
        if reached {
            match self.order {
                Order::Go { point, .. } => {
                    self.order = Order::Go { point, reached: true };
                    self.events.push(AiEvent::Order { t: now, order: "go", done: true, refused: false, why: String::new() });
                }
                Order::Stack { door, point, .. } => {
                    self.order = Order::Stack { door, point, reached: true };
                    self.events.push(AiEvent::Order { t: now, order: "stack", done: true, refused: false, why: String::new() });
                }
                _ => {}
            }
        }
        self.members = members;
        thought
    }

    /// One tick of the game with the squad in it: what the player did, and what each member does
    pub fn tick(&mut self, sim: &mut Sim, human: usize, human_input: Input) -> Vec<Event> {
        // The mission is over: no one thinks, follows or is put back. Only the game's clock runs.
        if ended(sim) {
            return sim.tick(&[], TICK);
        }
        let codes = self.go_codes;
        self.run_team(sim, Some(human), codes);
        let mut thought = self.think(sim, human);
        // The other teams run their plans, and each gives its members' inputs
        for t in &mut self.others {
            t.run_team(sim, None, codes);
            let mine = t.think(sim, usize::MAX);
            for m in &t.members {
                thought.inputs[m.slot] = mine.inputs[m.slot];
            }
            thought.moves.extend(mine.moves);
            self.events.append(&mut t.events);
        }
        for (slot, spot) in std::mem::take(&mut thought.moves) {
            self.relocated += 1;
            sim.players[slot].player = Player::new(spot);
            sim.players[slot].peek = None;
        }
        if let Some(input) = thought.inputs.get_mut(human) {
            *input = human_input;
        }
        let mut events = std::mem::take(&mut self.pending);
        for t in &mut self.others {
            events.append(&mut t.pending);
        }
        events.extend(sim.tick(&thought.inputs, TICK));
        self.call_out(sim, human);
        self.hear(sim, human, &events);
        for t in &mut self.others {
            t.hear(sim, usize::MAX, &events);
        }
        events
    }

    /// The player at `human` takes over the leader of the next team (`dir` 1) or the previous
    /// (`dir` -1), by the teams' numbers, skipping any that has no one on his feet; the one they
    /// leave joins the file of the team they were in, which then runs its plan. Who they are now
    /// comes back.
    pub fn switch_team(&mut self, sim: &mut Sim, human: usize, dir: i32) -> Option<usize> {
        self.switch_team_because(sim, human, dir, "team")
    }

    fn switch_team_because(&mut self, sim: &mut Sim, human: usize, dir: i32, why: &'static str) -> Option<usize> {
        if ended(sim) {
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
        sim.players[to].message = (self.caption(sim, to), sim.time + CAPTION);
        Some(to)
    }

    /// Trade what makes a team one, its operatives, order and plan, with another squad's
    fn swap_team(&mut self, other: &mut Squad) {
        std::mem::swap(&mut self.members, &mut other.members);
        std::mem::swap(&mut self.order, &mut other.order);
        std::mem::swap(&mut self.front, &mut other.front);
        std::mem::swap(&mut self.hurry_until, &mut other.hurry_until);
        std::mem::swap(&mut self.team, &mut other.team);
        std::mem::swap(&mut self.selected, &mut other.selected);
        std::mem::swap(&mut self.scripts, &mut other.scripts);
        std::mem::swap(&mut self.spots, &mut other.spots);
    }

    /// The member nearest a shot or a sound turns toward it, unless it is busy fighting
    fn hear(&mut self, sim: &Sim, human: usize, events: &[Event]) {
        let friends: Vec<usize> = self.members.iter().map(|m| m.slot).chain([human]).collect();
        for event in events {
            let at = match event {
                Event::CharacterShot { start, .. } => *start,
                Event::Shot { player, start, .. } if !friends.contains(player) => *start,
                Event::Sound { at: Some(at), .. } if friends.iter().all(|&f| sim.players.get(f).is_none_or(|p| flat(p.player.pos, *at) > 200.0)) => *at,
                _ => continue,
            };
            let nearest = self.members.iter_mut()
                .filter(|m| alive(sim, m.slot) && m.target.is_none())
                .map(|m| (flat(sim.players[m.slot].player.pos, at), m))
                .filter(|(d, _)| *d < HEARING)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, m)) = nearest {
                m.listen = Some((yaw_of(sub(at, sim.players[m.slot].player.pos)), sim.time + LISTEN_FOR));
            }
        }
    }
}

impl Member {
    /// Where it walks this tick to get to `goal`: straight there when that is clear, else by
    /// the route the navigator finds (it asks for one when it is this member's turn, so that
    /// the searches of the squad do not all come in one tick)
    fn route(&mut self, sim: &Sim, nav: Option<&Navigation>, goal: V3, my_turn: bool, now: f32) -> Route {
        let feet = sim.players[self.slot].player.pos;
        let straight = Route { heading: Some(yaw_of(sub(goal, feet))), look: None, door: None, direct: true };
        if now >= self.no_direct_until && direct_clear(sim, feet, goal) {
            if let (Some(n), Some(_)) = (self.nav.as_mut(), self.pursuit) {
                n.interrupt();
            }
            self.pursuit = None;
            return straight;
        }
        let (Some(map), Some(n)) = (nav, self.nav.as_mut()) else { return Route { direct: false, ..straight } };
        if now < self.path_wait {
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
            Some(s) => Route { heading: s.toward.map(|t| yaw_of(sub(t, feet))), look: Some(s.look), door: s.use_door, direct: false },
            None => {
                // Where it was going, or no way found: either way a new route comes next
                if n.reason != Reason::DestinationReached {
                    self.path_wait = now + 1.0;
                }
                n.interrupt();
                self.pursuit = None;
                Route::none()
            }
        }
    }
}

/// The next of `team` (slots in order) after `from` that is up, wrapping round, if it is not `from`
fn next_living(team: &[usize], from: usize, up: impl Fn(usize) -> bool) -> Option<usize> {
    let after = team.iter().filter(|&&s| s > from);
    let before = team.iter().filter(|&&s| s <= from);
    after.chain(before).copied().find(|&s| s != from && up(s))
}

/// A plan's name ("Chavez, Domingo") as the caption shows it ("Domingo Chavez"), in the letters
/// the caption's font has
fn caption_name(plan_name: &str) -> String {
    let plain = |c: char| match c {
        'à'..='å' => 'a', 'À'..='Å' => 'A', 'ç' => 'c', 'Ç' => 'C', 'è'..='ë' => 'e', 'È'..='Ë' => 'E',
        'ì'..='ï' => 'i', 'Ì'..='Ï' => 'I', 'ñ' => 'n', 'Ñ' => 'N', 'ò'..='ö' | 'ø' => 'o', 'Ò'..='Ö' | 'Ø' => 'O',
        'ù'..='ü' => 'u', 'Ù'..='Ü' => 'U', 'ý' | 'ÿ' => 'y', c => c,
    };
    let (last, first) = plan_name.split_once(',').map_or((plan_name, ""), |(l, f)| (l, f));
    [first, last].iter().map(|part| part.trim()).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
        .chars().map(plain).filter(|c| c.is_ascii_alphanumeric() || " .'-".contains(*c)).collect()
}

/// Whether a member is in the game and on its feet
/// Whether the mission has been won or lost, and play is over
fn ended(sim: &Sim) -> bool {
    sim.rules.as_ref().is_some_and(|r| r.ended.is_some())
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

/// Where a member waiting faces: the squad's front, the side with more room, the rear, and
/// then round again turned a little
fn arc_yaw(sim: &Sim, feet: V3, rank: usize, front: f32) -> f32 {
    let waist = [feet[0], feet[1] + 90.0, feet[2]];
    let room = |yaw: f32| sim.world.body_raycast(waist, horizontal(yaw), 1500.0).unwrap_or(1500.0);
    let side = if room(front + 90.0) >= room(front - 90.0) { 90.0 } else { -90.0 };
    let turned = 45.0 * (rank / 3) as f32 * if rank % 2 == 0 { 1.0 } else { -1.0 };
    front + turned + [0.0, side, 180.0][rank % 3]
}

/// The terrorists a member at `eye`, facing `facing`, sees: alive, within its sight and field
/// of view (or all round), and with nothing in between
fn scan(sim: &Sim, eye: V3, facing: f32, all_round: bool) -> Vec<Sighting> {
    (0..sim.npcs.len()).filter_map(|i| sighting(sim, eye, i)).filter(|s| {
        let d = sub(s.aim, eye);
        (all_round || angle_between(facing, yaw_of(d)).abs() <= FIELD) && sim.bot_sight_reach(eye, s.aim) >= s.dist - 30.0
            && can_hit(sim, eye, s.aim, s.dist)
    }).collect()
}

/// Whether a shot fired from `eye` reaches `aim`, `dist` away, as a player's bullet is stopped:
/// by every closed door and wall of the level, not just those of the rooms about. Glass does
/// not stop it: the bullet breaks it and goes on, so a target seen through a pane is one to fire at.
fn can_hit(sim: &Sim, eye: V3, aim: V3, dist: f32) -> bool {
    sim.shot_reach(eye, aim) >= dist - 30.0
}

/// Terrorist `i` as a target from `eye`, if it is alive and in range
fn sighting(sim: &Sim, eye: V3, i: usize) -> Option<Sighting> {
    let n = sim.npcs.get(i)?;
    if n.mind.is_none() || n.health.is_dead() {
        return None;
    }
    let height = sim.world.params().body_height(kneels(n.stance));
    let aim = [n.pos[0], n.floor + 0.65 * height, n.pos[2]];
    let dist = dist3(aim, eye);
    (dist <= SIGHT && dist > 1.0).then_some(Sighting { npc: i, aim, dist })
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

/// Whether a member at `feet` can walk straight to `goal`: nothing solid in the way at the knee
/// or the waist, and floor all along it at about the height of the two ends
fn direct_clear(sim: &Sim, feet: V3, goal: V3) -> bool {
    let d = flat(feet, goal);
    if d < 1.0 {
        return true;
    }
    if d > 1200.0 || (goal[1] - feet[1]).abs() > 60.0 {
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
    dist < 5000.0 && angle_between(dequantize(p.look.0), yaw_of(d)).abs() < 75.0 && sim.bot_sight_reach(eye, chest) >= dist - 30.0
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
        (clear && roomy && free && on_grid && !seen_by(sim, human, spot)).then_some(spot)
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

/// The door the crosshair is on: the nearest whose middle (shut or where it is now) the line of
/// sight passes within `DOOR_ON_CROSSHAIR` of, with nothing but the door itself between
fn door_under_crosshair(sim: &Sim, eye: V3, dir: V3) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, d) in sim.doors.iter().enumerate() {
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

/// The teammate, of those on their feet in `up`, that the line from `eye` along `dir` passes
/// through, nearest first, if no wall is between
fn teammate_at(sim: &Sim, up: &[usize], eye: V3, dir: V3) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for &slot in up {
        let feet = sim.players[slot].player.pos;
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
    }
    best.map(|(slot, _)| slot)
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
        peek: p.peek,
        joined: p.joined,
    }).collect();
    let grenades = sim.thrown.iter().map(|t| (t.owner as u8, t.grenade.pos, t.grenade.spin, crate::equipment::GrenadeDef::wire_kind(t.def.as_deref()))).collect();
    Frame { time: sim.time, players, grenades, ..Frame::default() }
}

/// The most teammates there is room for beside the player
pub const MAX_TEAM: usize = MAX_PLAYERS - 1;

#[cfg(test)]
mod diag;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::{Alertness, Stance};
    use crate::sim::aim::MP5K;
    use crate::sim::characters::Npc;
    use crate::sim::terrorist::Mind;
    use std::path::Path;

    pub(super) const HUMAN: usize = 0;

    /// The box room with the player, and a squad of `count` beside them
    pub(super) fn room(count: usize) -> (Sim, Squad) {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        sim.respawn = false;
        sim.god = true;
        assert_eq!(sim.add_player(crate::demo::player_spawns(1)[0]), Some(HUMAN));
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, "demo", None)));
        let spawns = crate::demo::player_spawns(MAX_PLAYERS);
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, count).len(), count);
        (sim, squad)
    }

    // A report: "grenades don't show when thrown": with a team the game draws what moves from
    // this frame, and it left the grenades in the air out
    #[test]
    fn the_single_player_frame_shows_the_grenades_in_the_air() {
        let (mut sim, _squad) = room(2);
        let by = sim.occupant(HUMAN);
        let g = crate::grenade::Grenade { pos: [10.0, 120.0, -30.0], vel: [0.0; 3], fuse: 2.0, spin: 33.0, at_rest: false };
        sim.thrown.push(crate::sim::Thrown { grenade: g, owner: HUMAN, by, side: None, def: None });
        let frame = frame_of(&sim);
        assert_eq!(frame.grenades, vec![(HUMAN as u8, [10.0, 120.0, -30.0], 33.0, 0)]);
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

    pub(super) fn terrorist_at(at: V3) -> Npc {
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
        let behind: Vec<f32> = squad.members()[1..].iter().zip(squad.members()).map(|(m, ahead)| flat(sim.players[m.slot].player.pos, sim.players[ahead.slot].player.pos)).collect();
        assert!(behind.iter().all(|&g| g <= WAIT_WITHIN + 30.0), "{behind:?}");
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
            assert!(scan(&sim, a, 0.0, true).is_empty(), "a member at {a:?} sees a terrorist at {b:?} through a closed door");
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
        sim.players[HUMAN].current_room = sim.level.rooms.locate([feet[0], feet[1] + 50.0, feet[2]], None);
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

    /// A level with its mission's terrorists and the player at its first spawn, if the data is here
    pub(super) fn level(name: &str) -> Option<(Sim, Vec<V3>)> {
        let map = &format!("data/map/{name}/{name}.map");
        let model = "data/character/team_hrt/blue_M_a.CRP";
        if !Path::new(map).exists() || !Path::new(model).exists() {
            return None;
        }
        let mission = crate::mission::find(Path::new(map), crate::mission::Difficulty::Medium)?;
        let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: Some(mission.display().to_string()), respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).ok()?;
        sim.god = true;
        let spawns = crate::levels::find_mission_spawns(Path::new(map));
        let p = *spawns.first()?;
        let floor = sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
        assert_eq!(sim.add_player([p[0], floor, p[2]]), Some(HUMAN));
        Some((sim, spawns))
    }

    #[test]
    fn on_rm05_three_members_follow_a_player_through_the_level_and_none_stays_stuck() {
        let Some((mut sim, spawns)) = rm05() else { return };
        sim.npcs.retain(|n| n.mind.is_none());
        let map = "data/map/rm05/rm05.map";
        let mut squad = Squad::new(Some(Navigation::for_map(&sim, map, None)));
        assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
        // The player explores as a bot does
        let nav = Navigation::for_map(&sim, map, None);
        let mut driver = crate::net::bot::Bot::new(crate::net::bot::Skill::normal(), 5);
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
        println!("rm05 follow: worst gap {worst:.0}, {far}/{frames} frames with a member over 800 behind, longest stuck {longest} s, {} members put back", squad.relocated);
        assert!(longest <= 5.0, "a member was stuck {longest} s");
        assert!((far as f32) < frames as f32 * 0.15, "{far} of {frames} frames with a member over 800 behind");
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

    #[test]
    fn a_smart_tap_on_a_door_stacks_the_team_up_on_the_players_side_and_it_holds_there() {
        let (mut sim, mut squad) = room(3);
        let feet = sim.players[HUMAN].player.pos;
        let door = [feet[0], 0.0, 250.0];
        add_door(&mut sim, door);
        let centre = sim.doors[0].center(0.0);
        // Looking along the floor at the door's middle, 600 away
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some((0.0, 0.0)), Some(TapKind::Single)), "Team: Stack Up");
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
    fn on_cl01_the_team_climbs_the_ladder_after_the_player_one_at_a_time() {
        let Some((mut sim, index, map)) = cl01_ladder() else { return };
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
        assert_eq!(most_on, 1, "one at a time");
        assert!(on_roof_at.iter().all(|t| !t.is_nan()), "everyone got up: {on_roof_at:?} {:?}", (0..4).map(|s| sim.players[s].player.pos).collect::<Vec<_>>());
        // The player first, then each member in file, each after the one before
        assert!(on_roof_at.windows(2).all(|w| w[0] < w[1]), "{on_roof_at:?}");
        let climb = (top - sim.ladders[index].bottom) / ladder_speed();
        assert!(on_roof_at[1] - on_roof_at[0] > climb * 0.8, "the second waited for the first: {on_roof_at:?}");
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
    fn on_cl01_the_team_follows_the_player_down_the_ladder_from_the_top_one_at_a_time() {
        let Some((mut sim, index, map)) = cl01_ladder() else { return };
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
        let down = Input { back: true, ..face };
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
        assert_eq!(most_on, 1, "one at a time");
        assert!(down_at.iter().all(|t| !t.is_nan()), "everyone got down: {down_at:?} {:?}", (0..4).map(|s| sim.players[s].player.pos).collect::<Vec<_>>());
        assert!(down_at.windows(2).all(|w| w[0] < w[1]), "{down_at:?}");
    }

    #[test]
    fn a_member_waits_for_a_ladder_someone_is_on_but_gives_up_waiting_after_a_while_and_is_not_called_stuck() {
        let Some((mut sim, index, map)) = cl01_ladder() else { return };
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
        crate::ladder::SPEED
    }
}

