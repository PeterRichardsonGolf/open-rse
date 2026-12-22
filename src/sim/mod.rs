//! The game itself, apart from how it looks and sounds: the players, their weapons and
//! grenades, the characters, doors and glass, and what a tick of time does to them.
//!
//! The viewer (or a server) feeds the sim an `Input` for every player on every `TICK` and
//! gets back `Event`s: things that happened, which it draws, plays sounds for and prints. The
//! sim never reads a clock, a window or a sound device, and takes all its randomness from its
//! own generator, so the same inputs always give the same game. That is what lets a recorded
//! run be played again, and lets a server and its clients agree.

pub mod aim;
pub mod arms;
pub mod assist;
pub mod brain;
pub mod cheat;
pub mod gadgets;
pub mod characters;
pub mod fightlog;
pub mod hearing;
pub mod hostage;
pub mod idle;
pub mod lob;
pub mod nav;
pub mod movement;
pub mod original_ai;
pub mod peek;
pub mod people;
mod passing;
pub mod rules;
pub mod squad;
pub mod stuck;
pub mod sweep;
pub mod tactical;
pub mod tally;
pub mod terrorist;
#[cfg(test)]
#[path = "tests/fire_select.rs"]
mod fire_select_tests;
#[cfg(test)]
#[path = "tests/tap_growth.rs"]
mod tap_growth_tests;
#[cfg(test)]
#[path = "tests/bullet_sight.rs"]
mod bullet_sight_tests;

#[cfg(test)]
thread_local! {
    /// For measuring (`line_rooms_cost`): the line test without the walls of the walled rooms
    /// crossed and of the rooms next door, and how many line tests have run
    static PLAIN_LINES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LINE_TESTS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many shots' lines were worked out for the record
    static LINES_RECORDED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How the rooms a person stands in are found (see `Sim::rooms_by`): by the room volumes round
/// the waist, by the floor under the feet, or both
#[derive(Clone, Copy, Debug, PartialEq)]
enum RoomRule {
    Waist,
    #[cfg_attr(not(test), allow(dead_code))]
    Floor,
    Both,
}

use std::collections::VecDeque;
use std::rc::Rc;

use crate::collision::{CollisionWorld, Player, SolidRoom};
use crate::combat::{self, HitResult};
use crate::door::{Door, DoorState};
use crate::glass::{self, Pane};
use crate::grenade::{self, Grenade};
use crate::weapon::Mode;
use crate::impact::Surface;
use crate::ladder::{self, End, Ladder, OnLadder, Phase};
use crate::map::Map;
use crate::util::{dist3, mul3, next_rng, unit3};
use crate::visibility::Visibility;
use crate::eventlog::{Actor, Line, Passed, Target, Trace};

use characters::{Characters, Npc};
use movement::{Reloading, forward, right};

type V3 = [f32; 3];

/// The length of a tick, in seconds. The sim is stepped at this rate, whatever the frame rate.
pub const TICK: f32 = 1.0 / 60.0;
/// How far a bullet is followed for the record when it meets nothing (the flight's own reach)
const BULLET_RANGE: f32 = 20000.0;

/// How long a reload takes
pub const RELOAD_SECONDS: f32 = 2.2;

/// A player's health at the start
pub const PLAYER_HP: f32 = 100.0;

/// A player's Stamina, out of 100, which says how many wounds put them down (as an operative,
/// see `gfcm::wound_limit`). Ours, kept from before: the original takes the operative's own
/// from their actor file, mostly 75 to 95, which is not read for players yet.
pub const PLAYER_STAMINA: i32 = 85;

/// The share of a player's health a wound takes: all of it in as many wounds as put an
/// operative of `PLAYER_STAMINA` down
fn player_wound() -> f32 {
    PLAYER_HP / crate::gfcm::wound_limit(PLAYER_STAMINA, true) as f32
}

/// The rounds a player starts with in reserve when no kit says otherwise
pub const PLAYER_RESERVE: u32 = 900;

/// The ammunition the players' MP5K fires (pw_mp5k.wpn)
pub const PLAYER_AMMO: &str = "9mmP(FMJ)";

/// The sound of one shot of the players' MP5K, whose reach is how far it is heard
const PLAYER_SHOT: &str = "C_SB5KS.WAV";

/// How far from the feet, across the floor, a posed body can reach (a peek, an arm out)
const POSED_REACH: f32 = 120.0;

/// The radius of each part of a player's body that bullets hit (see `Sim::hit_parts`)
pub const HIT_RADIUS: f32 = 25.0;

/// How far along a shot from `eye` along `dir` enters a body part, an upright cylinder
fn through_part(eye: V3, dir: V3, part: &HitPart) -> Option<f32> {
    let a = dir[0] * dir[0] + dir[2] * dir[2];
    if a < 1e-9 {
        return None;
    }
    let at = part.bottom;
    let (ox, oz) = (eye[0] - at[0], eye[2] - at[2]);
    let b = 2.0 * (ox * dir[0] + oz * dir[2]);
    let c = ox * ox + oz * oz - HIT_RADIUS * HIT_RADIUS;
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / (2.0 * a);
    let y = eye[1] + dir[1] * t;
    (t > 0.0 && (at[1]..=part.top).contains(&y)).then_some(t)
}

/// How far a peek moves the eye of a player facing `yaw` (an `Input`'s), in map space
fn lean(peek: Option<peek::Peek>, yaw: u16) -> V3 {
    let Some([side, up]) = peek.map(|k| k.eye()) else { return [0.0; 3] };
    let r = right(Input { yaw, ..Input::default() }.look().0);
    [r[0] * side, up, -r[2] * side]
}

/// A unit direction turned `off` radians away from `dir`, toward the side `round` radians round it
fn deflect(dir: V3, off: f32, round: f32) -> V3 {
    let up = if dir[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let side = unit3([up[1] * dir[2] - up[2] * dir[1], up[2] * dir[0] - up[0] * dir[2], up[0] * dir[1] - up[1] * dir[0]]);
    let other = [dir[1] * side[2] - dir[2] * side[1], dir[2] * side[0] - dir[0] * side[2], dir[0] * side[1] - dir[1] * side[0]];
    let (c, s) = (off.cos(), off.sin());
    let (rc, rs) = (round.cos(), round.sin());
    unit3([0, 1, 2].map(|k| dir[k] * c + (side[k] * rc + other[k] * rs) * s))
}

/// How players' bodies are animated as others see them: as fast against their feet as the
/// viewer's default (its --anim-scale)
const ANIM_PACE: f32 = 1.0;

/// What a living player's body was doing at the end of a tick, to shoot at it as the shooter
/// saw it then
#[derive(Clone, Copy, Debug)]
struct Seen {
    feet: V3,
    crouched: bool,
    limp: bool,
    /// How far a peek leaned them (see `Sim::peek_offset`)
    lean: V3,
    /// Which way they faced, as a camera's yaw in degrees
    yaw: f32,
    /// What their body played, as others are shown it (see `net::animation`)
    movement: movement::Movement,
    frame: f32,
    hip_turn: f32,
    reloading: Option<Reloading>,
    firing: bool,
    /// A wound's flinch, and how far through it
    flinch: Option<(&'static str, f32)>,
    peek: Option<peek::Peek>,
    time: f32,
}

/// A player's shot as the server judged it, for the network lab to compare with what the
/// shooter saw
#[derive(Clone, Debug)]
pub struct Fired {
    pub shooter: usize,
    pub eye: V3,
    pub dir: V3,
    /// Where the others were judged to be: their slot, feet, and whether crouched
    pub bodies: Vec<(usize, V3, bool)>,
    /// The number of the shooter's input that fired it, which the server fills in
    pub seq: u32,
    /// How many ticks back the others were judged (`Sim::rewind`)
    pub back: f32,
}

/// One of the parts of a player's body that bullets hit: an upright cylinder of `HIT_RADIUS`
/// from the middle of its bottom up to the height `top`. The legs are no part (`None`): which
/// one a bullet hits is the side it goes in.
#[derive(Clone, Copy, Debug)]
pub struct HitPart {
    pub bottom: V3,
    pub top: f32,
    pub part: Option<combat::BodyPart>,
}

/// How long a dead player waits to come back. The body they fell with stays where it fell.
pub const RESPAWN_SECONDS: f32 = 3.7;

/// How long a wounded player's flinch is kept: longer than any flinch plays (the longest, 51
/// frames, is 1.7 s), and short enough to send as a tick count in a byte (see net::proto)
pub const FLINCH_SECONDS: f32 = 2.0;

/// How many ticks of where players have been are kept, to aim at where they were
const PAST_TICKS: usize = 64;

/// Where a thrown grenade leaves the hand, from the eye: forward, right and up, in units
const RELEASE_FORWARD: f32 = 40.0;
const RELEASE_RIGHT: f32 = 22.0;
const RELEASE_UP: f32 = 2.0;
/// A grenade throw: from the start of the swing to the end, and how far into it the grenade
/// leaves the hand (0..1)
pub const THROW_SECONDS: f32 = 0.85;
pub const THROW_RELEASE: f32 = 0.35;

/// How far away the door being opened or closed can be
const DOOR_REACH: f32 = 220.0;
/// How far a door the player's team would be ordered to act on can be
pub const ORDER_REACH: f32 = 800.0;

/// The door a use press selects, with eye and look direction in map space.
pub fn door_target(eye: V3, look: V3, doors: &[Door], states: &[DoorState]) -> Option<usize> {
    door_target_within(eye, look, doors, states, DOOR_REACH)
}

/// The door a look selects, within `reach` of the eye
pub fn door_target_within(eye: V3, look: V3, doors: &[Door], states: &[DoorState], reach: f32) -> Option<usize> {
    door_target_within_ex(eye, look, doors, states, reach, false)
}

/// The door a look selects, within `reach` of the eye; skips automatic doors when `skip_auto`
pub fn door_target_within_ex(eye: V3, look: V3, doors: &[Door], states: &[DoorState], reach: f32, skip_auto: bool) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, d) in doors.iter().enumerate() {
        if skip_auto && d.auto { continue; }
        // An animated object is no one's to use: only a plate or its own flag moves it
        if d.anim.is_some_and(|a| a.object) { continue; }
        // A press can aim at the doorway or the leaf wherever it has moved.
        for c in [d.center(0.0), d.center(states[i].open)] {
            let to = [c[0] - eye[0], c[1] - eye[1], c[2] - eye[2]];
            let dist = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
            if dist > reach || dist < 1.0 { continue; }
            let facing = (to[0] * look[0] + to[1] * look[1] + to[2] * look[2]) / dist;
            if facing < 0.5 { continue; }
            let score = dist * (2.0 - facing);
            if best.is_none_or(|(_, s)| score < s) { best = Some((i, score)); }
        }
    }
    best.map(|(i, _)| i)
}

/// The most players in a game
pub const MAX_PLAYERS: usize = 16;

/// How long our old climb takes, from the press to standing on the ledge (`Sim::climb`, which
/// only recordings before version 52 play)
pub const CLIMB_SECONDS: f32 = 0.6;

/// A climb up onto a ledge. The original's (`ledge`, with `Sim::ledge_climb`) plays a motion on
/// the body and carries it by the motion's travel. Our old one (before version 52, `Sim::climb`)
/// takes the feet from `from` to `to`, up first and then forward, from time `start`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Climb {
    pub from: V3,
    pub to: V3,
    pub start: f32,
    pub ledge: Option<crate::ledge::Ledge>,
}

impl Climb {
    /// Where the feet are `elapsed` seconds in: up the face over the first part and over the
    /// edge in the last, easing at each end
    pub fn feet(&self, elapsed: f32) -> V3 {
        let ease = |t: f32| { let t = t.clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
        let t = elapsed / CLIMB_SECONDS;
        let (up, over) = (ease(t / 0.7), ease((t - 0.3) / 0.7));
        [self.from[0] + (self.to[0] - self.from[0]) * over, self.from[1] + (self.to[1] - self.from[1]) * up, self.from[2] + (self.to[2] - self.from[2]) * over]
    }
}

/// A grenade throw under way
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Throw {
    pub start: f32,
    /// How long the throw was held for before letting go (0..1)
    pub charge: f32,
    /// Whether the grenade has left the hand
    pub thrown: bool,
}

/// What a player is doing during one tick
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    /// Where the player looks, in 65536ths of a turn (see `set_look`)
    pub yaw: u16,
    pub pitch: u16,
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    /// Moving at a run (the default) rather than a walk
    pub run: bool,
    /// How far a pad's left stick is pushed, in whole steps from 1 to `movement::STICK_STEPS`;
    /// 0 for keys, which is a full walk. It scales a walk only where `Sim::analog_walk` is on.
    pub stick: u8,
    /// Wanting to be crouched. The player stands up again only where there is room.
    pub crouch: bool,
    /// Peeking round a corner to the left or right (see `peek`)
    pub peek_left: bool,
    pub peek_right: bool,
    /// The trigger is held
    pub fire: bool,
    /// Pressed since the last tick: use (open or close a door), reload, take out the gun (or,
    /// with it out, the other gun), take out a grenade, set the gun to its next way of firing
    pub use_key: bool,
    pub reload: bool,
    pub gun: bool,
    pub grenade: bool,
    pub firemode: bool,
    /// The aim assist's capture the shot has this tick, in `assist::STEP`s of a radian (0 for none; see `assist::quantize`).
    /// Only a game with `Sim::gun_handling` reads it; there it is the man's whole assist, so that a recording keeps what a
    /// pad's player had. A frame sets it only for the man the player plays.
    pub assist: u8,
    /// The scope presses since the last tick, as `ZOOM_*` bits (only where `Sim::gun_handling` is on): the zoom button's
    /// step, a step in or out, the first step of a held aim, and the button let go
    pub zoom: u8,
    /// Pressed since the last tick: switch between only the player's room and its neighbors
    /// being solid, and all of the level (the viewer's V key)
    pub toggle_culling: bool,
    /// Set when the player is not in control, because the view is flying free: the point in
    /// map space it is at. When control returns, the player drops in there.
    pub observer: Option<V3>,
}

/// What a Rainbow operative, player or character, cries out when hurt or killed, picked by
/// `roll`. Dying is what the original calls being incapacitated, so there is no death cry of
/// its own; the re_/rr_ wounds and deaths are the terrorists'.
fn voice(killed: bool, roll: u32) -> String {
    let (name, n) = if killed { ("tm_inc", 3) } else { ("tm_wnd", 5) };
    format!("English/{name}{}.wav", 1 + roll % n)
}

/// Whether `name` is an operative's cry when hurt (`voice`): it stays in the tick's sounds as the
/// noise the hit makes, but a game played alone does not play it (the man a player controls has
/// his `HIT_GRUNT`, an operative the AI plays his radio line)
pub fn is_operative_cry(name: &str) -> bool {
    name.starts_with("English/tm_wnd") || name.starts_with("English/tm_inc")
}

/// The sound of the man a player controls when he is hit, and a woman's
pub const HIT_GRUNT: &str = "C_WMP_FL.WAV";
pub const HIT_GRUNT_FEMALE: &str = "C_WFP_FL.WAV";

impl Sim {
    /// The grunts of the last tick's hits on men a player controls (not the AI's: theirs is the
    /// radio's line), each where the man stands. Sounds only: they are not in the tick's noises.
    pub fn hit_grunts(&self) -> Vec<Event> {
        self.hits_taken.iter().filter_map(|&(slot, _)| {
            let p = self.players.get(slot).filter(|p| !p.ai_played)?;
            Some(Event::Sound { name: HIT_GRUNT.to_string(), at: Some(p.player.pos), gain: 1.0, by: Some(SoundBy::Player(slot)) })
        }).collect()
    }

    /// Whether character `i` is one of the mission's hostages
    fn is_hostage(&self, i: usize) -> bool {
        self.rules.as_ref().is_some_and(|r| r.roles.get(i) == Some(&rules::Role::Hostage))
    }
}

/// What a character cries out when hurt or killed: a terrorist's cries in its own voice (`voice`),
/// a hostage's hm_ (data/sound/english has hm_inc1-2, hm_wnd1-2)
fn npc_voice(hostage: bool, voice: crate::voice::TerroristVoice, killed: bool, roll: u32) -> String {
    if hostage {
        return format!("English/hm_{}{}.wav", if killed { "inc" } else { "wnd" }, 1 + roll % 2);
    }
    let bark = if killed { crate::voice::Bark::Incapacitated } else { crate::voice::Bark::Wounded };
    crate::voice::bark(voice, bark, roll as usize)
}

/// The sound a shot makes where it left, for the player in slot `me` to hear. Their own shots
/// have none: the firing loop plays those. As the terrorists' shots do, each shot plays once,
/// so full auto is the shot overlapping itself.
pub fn shot_sound(event: &Event, me: usize) -> Option<(&'static str, V3)> {
    match *event {
        Event::Shot { player, start, .. } if player != me => Some((PLAYER_SHOT, start)),
        _ => None,
    }
}

impl Sim {
    /// The sound a shot makes where it left, from the gun its shooter fires. Played alone, the
    /// same for every shooter: a single shot plays the gun's own, a burst of three its burst sound
    /// with its first, and full auto none, for the firing loop plays those (`foley::Foley`), as it
    /// does for a gun with no file. Online only the player in slot `me` goes by that: this game
    /// does not know the others' guns, so each of their shots plays its gun's own sound (`shot_sound`
    /// with no gun).
    pub fn heard_shot(&self, event: &Event, me: usize, alone: bool) -> Option<(String, V3)> {
        let Event::Shot { player, start, .. } = *event else { return None };
        let p = self.players.get(player)?;
        if !alone && player != me {
            let name = p.arms.weapon().map_or_else(|| Some(PLAYER_SHOT.to_string()), |w| w.sound.clone());
            return name.map(|n| (n, start));
        }
        let w = p.arms.weapon()?;
        let name = match p.arms.mode() {
            Some(Mode::Auto) => None,
            Some(Mode::Burst) => (p.arms.burst + 1 == arms::BURST).then(|| w.burst_sound.clone()).flatten(),
            _ => w.sound.clone(),
        };
        name.map(|n| (n, start))
    }
}

/// An angle in degrees, in 65536ths of a turn (about 0.0055 degrees), wrapping around a full turn
pub fn quantize(degrees: f32) -> u16 {
    ((degrees / 360.0).rem_euclid(1.0) * 65536.0).round() as u32 as u16
}

/// The angle in degrees, from 0 up to a full turn. Exact, since 360/65536 is a short binary fraction.
pub fn dequantize(angle: u16) -> f32 {
    angle as f32 * (360.0 / 65536.0)
}

/// `Input::zoom`: the zoom button's step along the scope's list (up and back down, `Sim::cycle_zoom`)
pub const ZOOM_STEP: u8 = 1;
/// `Input::zoom`: one step in (`Sim::zoom_in`)
pub const ZOOM_IN: u8 = 2;
/// `Input::zoom`: one step out (`Sim::zoom_out`)
pub const ZOOM_OUT: u8 = 4;
/// `Input::zoom`: the aim button held down with hold to zoom: the scope's first step, whichever step it was at
pub const ZOOM_FIRST: u8 = 16;
/// `Input::zoom`: the hold to zoom let go: the scope drops (`Sim::release_zoom`)
pub const ZOOM_RELEASE: u8 = 8;
/// Every bit of `Input::zoom` a build knows
pub const ZOOM_ALL: u8 = ZOOM_STEP | ZOOM_IN | ZOOM_OUT | ZOOM_FIRST | ZOOM_RELEASE;

impl Input {
    /// Look this way (degrees). The sim only ever sees the angles to the nearest 65536th of a
    /// turn, so a recorded or sent input is exactly the one the sim used.
    pub fn set_look(&mut self, yaw: f32, pitch: f32) {
        self.yaw = quantize(yaw);
        self.pitch = quantize(pitch);
    }

    /// Where the player looks, in degrees: yaw from 0 to 360, and pitch from -180 to 180
    pub fn look(&self) -> (f32, f32) {
        (dequantize(self.yaw), dequantize(self.pitch) - if self.pitch >= 0x8000 { 360.0 } else { 0.0 })
    }

    /// What a client's input is to a host: the host grants the aim assist itself and works no scope for a client, so what a client
    /// sends of either is dropped, before the input is applied or kept
    pub fn from_client(self) -> Input {
        Input { assist: 0, zoom: 0, ..self }
    }

    /// The same input a tick later: what is held stays held, and the presses are over
    pub fn held(&self) -> Input {
        Input { use_key: false, reload: false, gun: false, grenade: false, firemode: false, toggle_culling: false, zoom: 0, ..*self }
    }

    /// Hands off: nothing pressed or held, looking the same way, crouched or not as before
    pub fn let_go(&self) -> Input {
        Input { yaw: self.yaw, pitch: self.pitch, crouch: self.crouch, ..Input::default() }
    }
}

/// A motion a hit set playing on a player's body from `start`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Struck {
    pub motion: &'static str,
    pub start: f32,
    /// The hit zone of the wound (see `combat::zone_of`), 0 when the part struck has no zone of its
    /// own here (not settled for a player's limbs, see `combat::zone_of_part`). Where a fallen body's
    /// pool of blood lies follows it. Not sent over the network: a client sees zone 0 for another
    /// player's body, so it lays no pool under it (a known gap).
    pub zone: u8,
}

/// How a player was hurt: shot in a part of the body, or caught in a blast, from a side of them
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wound {
    Shot(combat::BodyPart, combat::Facing),
    Blast(combat::Facing),
}

/// A side in a team game
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Blue,
    Gold,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Blue, Side::Gold];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn other(self) -> Side {
        match self { Side::Blue => Side::Gold, Side::Gold => Side::Blue }
    }

    /// "blue" or "gold", as a player names it
    pub fn named(name: &str) -> Option<Side> {
        match name.to_ascii_lowercase().as_str() {
            "blue" => Some(Side::Blue),
            "gold" => Some(Side::Gold),
            _ => None,
        }
    }
}

/// What killed a player
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cause {
    Shot,
    HeadShot,
    Grenade,
    /// A terrorist shot them
    Terrorist,
}

impl Cause {
    /// The cause's name in the event log (docs/telemetry.md)
    pub fn name(self) -> &'static str {
        match self {
            Cause::Shot => "Shot",
            Cause::HeadShot => "HeadShot",
            Cause::Grenade => "Grenade",
            Cause::Terrorist => "Terrorist",
        }
    }
}

/// Who fired a bullet: a player, or one of the characters
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shooter {
    Player(usize),
    Character(usize),
}

/// What a bullet met, `t`, with its distance from the gun: `gone` more than from where it went on
/// from the last door it went through
fn from_muzzle(t: Target, gone: f32) -> Target {
    match t {
        Target::Wall { at, material, surface, dist } => Target::Wall { at, material, surface, dist: dist + gone },
        Target::Actor { who, part, dist } => Target::Actor { who, part, dist: dist + gone },
        Target::Door { name, at, material, left, dist } => Target::Door { name, at, material, left, dist: dist + gone },
        other => other,
    }
}

/// What a bullet met where it struck door `door`'s leaf, `t`, as the leaf it went through, keeping
/// `left` of its energy
fn gone_through(t: Target, door: &Door, left: f32) -> Target {
    match t {
        Target::Wall { at, material, dist, .. } => Target::Door { name: door.name.clone(), at, material, left, dist },
        other => other,
    }
}

/// What a bullet that went through a door brings to where it flies on from
struct Pierced {
    /// Where it was fired from
    muzzle: V3,
    /// Where its tracer starts, at the gun
    start: V3,
    /// How far it had flown when it went on
    flown: f32,
    /// The energy the last door left it (`door::pierces`)
    energy: f32,
    /// The rooms it goes on from: the doorway's two, and those it flew through
    rooms: Vec<u32>,
    /// What it met, for the event log
    seen: Vec<Target>,
    /// The doors it went through, as `Sim::doors` counts them, for the fight log (kept only with
    /// one attached)
    doors: Vec<usize>,
}

/// Where a flashbang went off and whom it reaches, for `Sim::flash_level`: the room it went off in,
/// the rooms its walk reached, the room of the person tried, and its flash radius in meters
struct FlashRooms {
    blast: Option<u32>,
    reaches: Vec<u32>,
    person: Option<u32>,
    radius: f32,
}

/// Which of the original's effects a blast is drawn with. The explosion class in `ecm.txt` names a
/// visual type, and the original picks its effect object by it: "grenade" (and the classes that
/// borrow it: C4, the proximity mine) the frag's, "flashbang" the flash's, "breaching" (and the
/// claymore) the breaching charge's, and the three "fueled" sizes the frag's object made 1, 1.5 or
/// 2 times as big.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlastKind {
    Frag,
    Flash,
    Breach,
    Fuel,
}

impl BlastKind {
    /// The effect and its size for a visual type named in `ecm.txt`; anything else is a frag's
    pub fn of_visual(visual: &str) -> (BlastKind, f32) {
        match visual.trim().to_ascii_lowercase().as_str() {
            "flashbang" => (BlastKind::Flash, 1.0),
            "breaching" => (BlastKind::Breach, 1.0),
            "small fueled" => (BlastKind::Fuel, 1.0),
            "medium fueled" => (BlastKind::Fuel, 1.5),
            "large fueled" => (BlastKind::Fuel, 2.0),
            _ => (BlastKind::Frag, 1.0),
        }
    }
}

/// The sound door `i` of `doors` makes as it starts to open (`opening`) or to close: its record's
/// name, with "NONE" the wooden door's when `rule` (`Sim::door_sounds`) and not an automatic door
/// under `auto_doors`; none for a silent door
pub(crate) fn door_sound_name(doors: &[Door], rule: bool, auto_doors: bool, i: usize, opening: bool) -> Option<String> {
    let d = doors.get(i)?;
    let raw = if opening { &d.open_sound } else { &d.close_sound };
    let name = if rule { crate::door::sound_named_for(raw, opening, auto_doors && d.auto)? } else { raw.clone() };
    (!name.eq_ignore_ascii_case("none")).then_some(name)
}

impl Sim {
    /// The priority a sound of this name is played at when it is a door's opening or closing
    /// sound (`sound::DOOR_PRIORITY`), as the original's door asks for it; None for any other sound
    pub fn door_sound_priority(&self, name: &str) -> Option<u8> {
        let is_door = (0..self.doors.len()).any(|i| {
            [true, false].into_iter().any(|opening| door_sound_name(&self.doors, self.door_sounds, self.auto_doors, i, opening).is_some_and(|n| n.eq_ignore_ascii_case(name)))
        });
        is_door.then_some(crate::sound::DOOR_PRIORITY)
    }
}

/// A fall under way, for its landing sound: how high the feet left the floor, whether the drop has
/// gone over `FALL_AIRBORNE` (the body then lands once within `FALL_LAND` of the floor), and whether
/// the sound has played
#[derive(Clone, Copy, Debug)]
pub struct Fall {
    top: f32,
    airborne: bool,
    sounded: bool,
}

/// The drop over which a falling body is airborne, as the original's mover has it (movement.md, STEP DOWN / FALL)
const FALL_AIRBORNE: f32 = 175.0;
/// How near the floor an airborne body lands, and sounds (movement.md, STEP DOWN / FALL)
const FALL_LAND: f32 = 85.0;
/// The least fall that sounds a landing (operative-ai.md, noise table: a fall of >= 20 units plays the landing sound)
const FALL_SOUND_MIN: f32 = 20.0;
/// The landing sound of an operative (actor kind 3): the male one, which the player's own client swaps for the
/// woman's (`F_FL_FT.WAV`) when the body is a woman's (movement.md, Falling)
pub const LANDING_SOUND: &str = "F_FL_MT.WAV";
pub const LANDING_SOUND_FEMALE: &str = "F_FL_FT.WAV";

impl Event {
    /// A sound's file, where the sim (the terrorists' hearing, the teammates') has it, and who
    /// made it: a blast's at its point, not where its sound is played from
    pub fn sound_point(&self) -> Option<(&str, V3, Option<SoundBy>)> {
        match self {
            Event::Sound { name, at: Some(at), by, .. } => Some((name, *at, *by)),
            Event::BlastSound { name, at, by, .. } => Some((name, *at, *by)),
            _ => None,
        }
    }
}

/// Who made a sound (`Event::Sound`): a player (an operative, or a bot), or a character (a
/// terrorist or a hostage)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundBy {
    Player(usize),
    Npc(usize),
}

impl From<Shooter> for SoundBy {
    fn from(s: Shooter) -> SoundBy {
        match s {
            Shooter::Player(p) => SoundBy::Player(p),
            Shooter::Character(c) => SoundBy::Npc(c),
        }
    }
}

/// Something that happened in a tick
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A sound: at a point in the level, or with no place (the player's own). `by` is who made
    /// it, or whose doing it was (a bullet's impact, a pane it broke and the cry of the one it
    /// hit are the shooter's; a grenade's are its thrower's); none for no one in particular. It
    /// is for the teammates' hearing, alone; a server does not send it.
    Sound { name: String, at: Option<V3>, gain: f32, by: Option<SoundBy> },
    /// A blast's sound that is played away from where the sim (and the teammates' hearing) takes
    /// it to be: heard at `at`, played at `heard_at` and spread from room `room` (a room number,
    /// the thrown grenade's own) when it has one, else from the room it is in
    BlastSound { name: String, at: V3, heard_at: V3, room: Option<u32>, gain: f32, by: Option<SoundBy> },
    /// A line for the log
    Log(String),
    /// A player fired: where the shot left and where it ended, and whether it struck a character
    Shot { player: usize, start: V3, end: V3, hit_character: bool },
    /// A character fired: where the shot left and where it ended
    CharacterShot { npc: usize, start: V3, end: V3 },
    /// A bullet struck character `npc` in hit zone `zone` (`combat::zone_of`), fired from `from`:
    /// what the blood of the hit (its drops and its wound on the body) starts from. It comes just
    /// before the shot's own `Shot` or `CharacterShot`.
    BodyHit { npc: usize, zone: u8, from: V3 },
    /// The same for an operative (a player's man, a teammate, a watched man): a bullet struck player
    /// `player` in hit zone `zone`, fired from `from`. The blood of it is laid as for a character's.
    OperativeHit { player: usize, zone: u8, from: V3 },
    /// A bullet struck the level. `seed` is for the effects it makes, `dist` how far it flew.
    BulletHit { point: V3, normal: V3, dir: V3, surface: Surface, material: String, dist: f32, seed: u64 },
    /// A pane broke where `at` is, struck along `dir`
    Glass { pane: usize, at: V3, dir: V3, seed: u64 },
    /// A grenade or charge went off. `on_surface` is false in mid-air, where there is nothing to
    /// scorch. `kind` is the effect its explosion class asks for, `scale` that effect's size (1
    /// but for the fueled classes).
    Blast { point: V3, normal: V3, surface: Surface, on_surface: bool, seed: u64, kind: BlastKind, scale: f32 },
    /// A smoke grenade went off and left a cloud (`Sim::smoke_cloud`)
    Smoke { point: V3, seed: u64 },
    /// A flashbang went off: a flash and a bang, with no fragments, scorch or debris
    Flash { point: V3, normal: V3, seed: u64 },
    /// A flashbang blinded and deafened a player for `seconds`
    /// `seconds` of ringing ears and a daze; `whiteout` seconds of a white view, only when the
    /// flash was in sight (looked at, nothing in the way): one behind a wall or behind the player
    /// only rings (the original lights the flash at its place on the screen)
    PlayerFlash { player: usize, seconds: f32, whiteout: f32, point: V3 },
    /// What a blast did to a player: how hard it shook them, and how white it made their view
    PlayerBlast { player: usize, shake: f32, veil: f32 },
    /// A player died: who killed them (none if they did it to themselves) and how. Each is named
    /// as they were then, by join number and name, since the event may arrive after they have
    /// left and someone else has the slot.
    Kill { killer: Option<usize>, victim: usize, cause: Cause, killer_joined: u32, victim_joined: u32, killer_name: String, victim_name: String },
    /// A player said something. The server makes these, never the game itself. `dead` if they
    /// were dead in a round, when only the dead hear them, so that they cannot call out to the
    /// living.
    Chat { player: usize, name: String, text: String, dead: bool },
}

/// FNV-1a, a simple hash that gives the same answer on every machine
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf29ce484222325)
    }
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ x as u64).wrapping_mul(0x100000001b3);
        }
    }
    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }
    fn opt_f32(&mut self, v: Option<f32>) {
        match v {
            None => self.u32(0),
            Some(v) => { self.u32(1); self.f32(v); }
        }
    }
    fn v3(&mut self, v: V3) {
        for c in v {
            self.f32(c);
        }
    }
}

/// Settings a sim starts with
pub struct Config {
    pub magazine: u32,
    /// Rounds in each player's magazine at the start
    pub ammo: u32,
    pub reserve: u32,
    pub grenades: u32,
    /// Scales the players' speed
    pub speed_scale: f32,
    pub seed: u64,
    /// Only a player's room and its neighbors are solid to them (the viewer's V key)
    pub culling: bool,
}

/// A grenade in flight, and who threw it: the slot, and the thrower as they were when they threw
/// it, since they may leave and someone else take the slot before it goes off
#[derive(Clone, Debug)]
pub struct Thrown {
    pub grenade: Grenade,
    pub owner: usize,
    pub by: Occupant,
    pub side: Option<Side>,
    /// What was thrown, when it is not the plain frag grenade (a server's clients draw it so)
    pub def: Option<Rc<crate::equipment::GrenadeDef>>,
    /// With `Sim::thrown_one_room`, the one room it is in: what it strikes is what that room and
    /// those its portals lead to hold, and it goes into another room only through a portal. None
    /// until its first tick.
    pub room: Option<u32>,
}

impl Thrown {
    /// Whether it goes off now: its fuse has run out, except that with the smoke cloud on a smoke
    /// grenade waits to land and smokes where it lies (for a few seconds at most), not up in the air
    fn bursts(&self, smoke_cloud: bool) -> bool {
        let waits = smoke_cloud && self.def.as_ref().is_some_and(|d| d.is_smoke()) && !self.grenade.at_rest && self.grenade.fuse > -grenade::SMOKE_LAND_WAIT;
        self.grenade.goes_off() && !waits
    }
}

/// Whoever has a slot: the slot and their join number, which no one else in it has
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Occupant {
    pub slot: usize,
    pub joined: u32,
}

/// What a player did in a round, while counting is open (`Sim::open_round`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoundStats {
    pub kills: u32,
    /// Bullets fired
    pub fired: u32,
    /// Their bullets that struck someone living
    pub hits: u32,
    /// Bullets that struck them while alive
    pub taken: u32,
}

impl RoundStats {
    /// Hits as a percentage of rounds fired, rounded down
    pub fn hit_percent(&self) -> u32 {
        (self.hits as u64 * 100).checked_div(self.fired as u64).unwrap_or(0).min(100) as u32
    }
}

/// How a player ended a round. Wounded and incapacitated wait for the original's hurt rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ending {
    #[default]
    Alive,
    Killed,
}

/// Someone who played a round: everyone in the game when it began, whether they stay or not
#[derive(Clone, Debug, PartialEq)]
pub struct Participant {
    pub who: Occupant,
    pub side: Option<Side>,
    /// They left before the round was decided
    pub left: bool,
    pub end: Ending,
    pub stats: RoundStats,
    /// Who killed them, if a participant did
    pub killed_by: Option<Occupant>,
}

/// The room a point is in as a team's start finds it, by the room's number as the level's collision
/// has it: the room of the highest floor under the point (at its height or below), as the original
/// takes the room with a floor under the point whose floor is highest. Ours, as the level's room
/// volumes do not hold most start points: the floors stand for the rooms' bounds (ours); where the
/// floors of several rooms meet at that height, the room the point is located in (`Rooms::locate`)
/// when it is one of them, else the first (ours). None where no floor is under the point.
///
/// Changing it later changes where a replayed hunt's terrorists start (its safe distance keeps them
/// from the teams' spots, which version 27 recordings lay out again): it needs a new recording
/// version or bit.
pub fn room_with_floor(level: &crate::map::Map, world: &CollisionWorld, p: V3) -> Option<u32> {
    let ground = world.ground_at(p[0], p[2], p[1])?;
    // The rooms whose floor is at that height: looked for from just over it, so that no floor
    // above the point is met
    let rooms = world.floor_rooms([p[0], ground - 59.0, p[2]]);
    let located = level.rooms.locate(p, None).and_then(|i| level.rooms.rooms[i].section_name.parse::<u32>().ok());
    located.filter(|n| rooms.contains(n)).or(rooms.first().copied())
}

/// The names of the floor sections a body fallen with its feet at `feet` reads its floor from at
/// `p` (the point under its hips), as the original does: only the sections of its own room, the
/// room that owns the floor under its feet (where rooms share that floor, each of them), that hold
/// `p`; when none holds it, those that hold its feet (the original falls back to the section the
/// body stands on). Over every room's sections, a room's volume that spans the whole building
/// (cl08's room 1 round its stairs) made a stair read as no stair.
pub fn fall_floor_names(level: &crate::map::Map, world: &CollisionWorld, feet: V3, p: V3) -> Vec<String> {
    let rooms = world.floor_rooms(feet);
    let mut names = level.rooms.section_names_in(&rooms, p);
    if names.is_empty() {
        names = level.rooms.section_names_in(&rooms, [feet[0], feet[1] + 10.0, feet[2]]);
    }
    names.into_iter().map(str::to_string).collect()
}

/// The room (its index in the level's `.sht`) a point is in, as the original finds the room of a
/// point (`Sht::area_of`): of the rooms whose own box holds it, the one whose floor under it, at
/// or no more than 5 below it, reaches highest. None where no floor is under it.
pub fn sht_room_at(sht: &crate::sht::Sht, p: V3) -> Option<u32> {
    sht.area_of(p).map(|(room, _)| room as u32)
}

/// The height of the highest floor triangle of `.sht` room `room` over `p`'s x and z that lies
/// strictly below `p`, as the original's floor probe in a room finds it: no lower limit
pub fn sht_floor_in(sht: &crate::sht::Sht, room: u32, p: V3) -> Option<f32> {
    let room = sht.rooms.get(room as usize)?;
    room.floor_tris.iter().filter(|t| t.holds(p[0], p[2])).filter_map(|t| t.height_at(p[0], p[2])).filter(|&y| y < p[1]).reduce(f32::max)
}

impl Sim {
    /// The walk sweep from `from` to `to` on the level's `.sht`, by the rule this game runs (`walk_sweep`): from area
    /// `area` (the walker's own; else the one under `from`) at `radius`; by the rule before, from the area under
    /// `from` at a character's radius whatever `radius` says. None on a level without its `.sht`
    pub fn walk_sweep(&self, area: Option<(usize, usize)>, from: V3, to: V3, radius: f32) -> Option<sweep::Sweep> {
        let sht = self.sht.as_ref()?;
        Some(if self.walk_sweep {
            sweep::sweep_from(sht, area.or_else(|| sht.area_of(from)), from, to, radius)
        } else {
            sweep::sweep_by(sht, from, to, sweep::RADIUS, false)
        })
    }
}

/// The walls' push on a falling body's move from `from` to `to` (feet), for its radius and height
/// (`characters::WallPush`): with `strips`, as the original's walking test makes it, on the wall
/// strips of the level's `.sht` (`sweep::push`), so that a stair's steps are no walls to it; else
/// (older recordings, or a level without its `.sht`) on the level's faces
/// (`CollisionWorld::mover_push`).
pub fn fall_push(world: &CollisionWorld, sht: Option<&crate::sht::Sht>, strips: bool, from: V3, to: V3, radius: f32, height: f32) -> Option<V3> {
    match sht.filter(|_| strips) {
        Some(sht) => sweep::push(sht, from, to, radius, height),
        None => world.mover_push(from, to, radius, height),
    }
}

/// The room a terrorist or a hostage walks in, kept from one move to the next (`Sim::rooms_of_body`)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WalkRooms {
    /// With the level's `.sht`: the area it is followed in and where its feet were (`Sht::follow_area`)
    followed: Option<((usize, usize), V3)>,
    /// The room it is in: set where it is first placed, then changed only by crossing a link (a `.sht` link, or a
    /// portal without the file), not from the floors under it
    room: Option<u32>,
}

impl WalkRooms {
    /// The `.sht` area it is followed in, if any
    pub fn area(&self) -> Option<(usize, usize)> {
        self.followed.map(|(at, _)| at)
    }

    /// What `Sim::checksum` takes of it: the room, and the area it is followed in
    pub fn digest(&self) -> u64 {
        let area = self.followed.map_or(0, |((r, a), _)| 1 + ((r as u64) << 20) + a as u64);
        (self.room.map_or(0, |r| 1 + r as u64) << 40) ^ area
    }
}

/// How far above a plan's start point (or a spot of its file) the floor its body is put on may be
/// (ours): a plan's point may lie a little under its floor. It places bodies only, not the room
/// test (`room_with_floor`). Changing it later moves the spots version 27 recordings lay out again
/// for a hunt's safe distance: it needs a new recording version or bit.
pub const START_REACH: f32 = 100.0;

/// Where the draws of `Sim::fear_and_stealth`'s rules start from a game's seed: the seed mixed
/// with a fixed odd number, so that this stream is not the game's own
fn fear_seed(seed: u64) -> u64 {
    (seed ^ 0x9e37_79b9_7f4a_7c15) | 1
}

/// One player: their body, weapon, grenades and where they are in the level
pub struct PlayerState {
    /// The aim assist's capture, a half-angle in radians around the crosshair (see assist.rs);
    /// 0 for none. Only a pad player gets it, set by the client.
    pub assist: f32,
    /// Whether anyone is playing this slot
    pub active: bool,
    /// Join number identifying this occupant. Changes when someone new takes the slot.
    pub joined: u32,
    /// Their side in a team game
    pub side: Option<Side>,
    pub player: Player,
    /// Where the player looked in the last tick, as an `Input` says
    pub look: (u16, u16),
    /// Where the view was last tick if the player was not in control
    pub last_observer: Option<V3>,
    /// Whether the player is in control, as of the last tick
    pub controlled: bool,
    /// A player who sets their own guns' start modes (`Sim::start_modes`): the human, not an
    /// operative the AI plays. Not part of the checksum: the modes it sets are.
    pub own: bool,
    /// How fast the player moved in the last tick, in units per second
    pub moved_speed: f32,
    /// The share of a full walk the player's stick push asked for in the last tick (1 for
    /// everything else), which the footsteps divide out, so that a creep sounds as a walk
    pub walk_share: f32,
    /// The last point the feet stood on a floor, where a body found with no floor under it is put back
    /// (`Sim::floor_bound`). Not part of the checksum.
    pub last_stand: Option<V3>,
    /// A fall under way: see `Fall`. Not part of the checksum (it only makes a sound).
    pub drop_fall: Option<Fall>,
    pub peek: Option<peek::Peek>,
    /// A climb up onto a ledge under way (see `Sim::ledge_climb`)
    pub climbing: Option<Climb>,
    /// The ladder the player is on, if any (see `ladder.rs`)
    pub ladder: Option<OnLadder>,
    /// The spread the gun's shots leave in
    pub aim: aim::Aim,
    /// The skill's part of this shooter's spread, when the original's rules set it from the
    /// shooter's stats (a teammate under `Sim::original_brain`); otherwise the players' own
    pub spread_base: Option<f32>,
    /// What the original's rules know of this operative from its team (`Sim::fear_and_stealth`):
    /// its Stealth, Self-control, team and the team's alertness, set by the squad each tick;
    /// none for a player no team tells of (50 each, as an actor file without them)
    pub operative: Option<original_ai::Operative>,
    /// Its fear, and the footsteps it has left before it rolls for noise again (both only with
    /// `Sim::fear_and_stealth`)
    pub fear: original_ai::Fear,
    pub steps: original_ai::FootCounter,
    /// An operative the AI plays, flashed: stunned until this time (`Sim::original_flash`). It
    /// shortens how far it sees; a player's own screen effects are the client's.
    pub stunned_until: f32,
    /// Set by the squad each tick for the operatives it plays (not for the human, nor an online player)
    pub ai_played: bool,
    /// How this man passes other men (`Sim::human_collision`)
    pub people: people::Man,
    /// Set by an elite squad that keeps its operatives unstunned (the `stun` elite part): no flash
    /// stuns this one
    pub flash_proof: bool,
    /// Set by an elite squad for the operatives it plays (the `friends` elite part): their bullets
    /// and blasts never hurt a friend, the player included
    pub passes_friends: bool,
    /// Whether this man's bullets and blasts spare a friend: an elite man's `friends` part, but not with the gun handling rule and
    /// friendly fire on (`passes_friends` is his stepping aside and firing on the move)
    pub spares_friends: bool,
    /// Their Electronics and Demolitions skills, out of 100 (from their actor file, default 50)
    pub electronics: f32,
    pub demolitions: f32,
    /// Whether `use_key` was held on the previous tick (for rising-edge vs held use)
    pub was_use: bool,
    /// Whether this tick's `use_key` drove a hold (locked door or mission object), so `gadget_tick` does not cancel it
    pub use_holding: bool,

    // Weapon
    /// The guns they carry (see `arms`). `ammo` and `reserve` count the one in the hand.
    pub arms: arms::Arms,
    pub ammo: u32,
    pub reserve: u32,
    pub reload_until: Option<f32>,
    /// Whether the fire mode key was down on the last tick (`Sim::fire_select`): a press steps the mode once, then the key
    /// is let go before it steps again. Not part of the checksum.
    pub fire_key: bool,
    /// Whether the fire mode key was asked for on the last tick, by a brain or a player, accepted or not: a brain does not
    /// press it on two ticks in a row (`Sim::fire_select`). Not part of the checksum while nothing is pending.
    pub brain_pressed: bool,
    pub next_shot: f32,
    /// The muzzle flashes until this time
    pub flash_until: f32,
    /// Whether the trigger is held with the gun out, as of the last tick
    pub gun_trigger: bool,
    pub kills: u32,

    // Health, when players can hurt each other (see `Sim::pvp`)
    pub hp: f32,
    /// Counts surviving bullet wounds and the subset that hit a leg.
    /// Respawning or starting a new round clears both counts.
    pub wounds: u8,
    pub leg_wounds: u8,
    /// The body armor their kit puts on them (light all over without one); it counts only under
    /// `Sim::armour_damage`
    pub armor: crate::gfcm::BodyArmor,
    /// When a dead player comes back, or none if they are alive
    pub respawn_at: Option<f32>,
    pub deaths: u32,
    /// What the latest hit set the body playing: the flinch from a wound, for `FLINCH_SECONDS`,
    /// or the fall a dead player died with, until they come back
    pub hit: Option<Struck>,
    /// The room-clear look-around motion and the time it began.
    pub room_look: Option<(&'static str, f32)>,
    /// How their body's fall is kept off the walls, while they are down (`characters::choose_fall`)
    pub fall: characters::FallHold,

    // Grenades
    pub equipped_grenade: bool,
    pub grenades_left: u32,
    /// The kinds of grenade carried, when the kit gives any (see `arms::Gear`)
    pub gear: arms::Gear,
    pub charge_from: Option<f32>,
    /// The grenade leaves from the eye rather than the hand: a teammate throwing for a room step,
    /// as the original's AI throws from its eye
    pub throw_from_eye: bool,
    pub throw: Option<Throw>,

    /// A line for the screen and when it goes away
    pub message: (String, f32),
    /// The health of the character last hit
    pub target_hp: Option<f32>,

    // Where the player is in the level
    pub current_room: Option<usize>,
    /// The rooms that count around the player, and the room drawing starts from
    pub player_rooms: Vec<u32>,
    pub render_rooms: Vec<u32>,
    /// The player's feet and eyes (or the free view's point twice), for portals they are standing in
    pub body: [V3; 2],
    /// What is solid to this player (see `Sim::culling`)
    pub collision_rooms: Option<Vec<SolidRoom>>,
    last_render_rooms: Vec<u32>,
}

impl PlayerState {
    /// The reload under way at `now`, if any. The magazine keeps its rounds until the reload
    /// is done, so it says throughout whether it was empty.
    pub fn reloading(&self, now: f32) -> Option<Reloading> {
        self.reload_until.map(|t| Reloading { progress: 1.0 - (t - now) / RELOAD_SECONDS, empty: self.ammo == 0 })
    }
}

/// Who is down, as one who keeps it saw last: a character dead (not one the mission lays out as a
/// body), an operative out. The original's fear counts each one going down once, in the update
/// after it happens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Downs {
    down: Vec<Actor>,
}

impl Downs {
    /// Who of `now` (everyone down now) was not down at the last look, and `now` kept for the next
    pub fn fresh(&mut self, now: Vec<Actor>) -> Vec<Actor> {
        let fresh = now.iter().filter(|a| !self.down.contains(a)).copied().collect();
        self.down = now;
        fresh
    }
}

/// The whole game
pub struct Sim {
    pub level: Rc<Map>,
    pub world: CollisionWorld,
    pub visibility: Visibility,
    /// Seconds since the start
    pub time: f32,
    pub rng: u64,
    pub culling: bool,
    /// Whether a player leaning (peeking) can walk, as newer tactical shooters play (our own
    /// addition: the original stands a peeking player still, so off plays as it did)
    pub lean_move: bool,
    /// Whether the player's walking keeps out of the bodies of teammates and hostages: a game
    /// played alone sets it (a recording from before it plays without; a server's game and its
    /// clients never have it, so what a client predicts is what the server does)
    pub player_bodies: bool,
    /// Whether holding run makes a ladder climb faster, as the original has it. Every live game
    /// sets it, a server's and each client's copy too (the same build, so what a client predicts
    /// is what the server does); a recording from before it plays without
    pub ladder_run: bool,
    /// Whether how far a pad's stick is pushed sets how fast the player walks (`Input::stick`).
    /// A game played alone sets it from its setting, with the recording keeping it; a server's
    /// game and its clients never have it.
    pub analog_walk: bool,
    /// Whether a smart tap picks the door and the teammate the crosshair is on (see
    /// `recording::Rules::smart_aim`). A game played alone sets it, with the recording keeping it.
    pub smart_aim: bool,
    /// Whether a terrorist whose way crosses a shut door the level's grid did not mark opens it
    /// (see `recording::Rules::terrorist_doors`). A game played alone sets it, with the recording
    /// keeping it.
    pub terrorist_doors: bool,
    /// Whether characters feel fear as the original's do, and a moving operative is heard only
    /// when its Stealth roll every few footsteps says so (see `recording::Rules::fear_and_stealth`).
    /// A game played alone sets it, with the recording keeping it; a server's game never has it.
    pub fear_and_stealth: bool,
    /// Whether the player's teammates may be ordered to search: the rooms joined by open doorways
    /// are swept, the first living member leading (see `recording::Rules::team_search`). A game
    /// played alone sets it, with the recording keeping it; a server's game never has it.
    pub team_search: bool,
    /// The draws of `fear_and_stealth`'s rules, from the game's seed, kept apart so that the rule
    /// moves none of the game's other draws
    pub fear_rng: u64,
    /// Who was down at the terrorists' and at the operatives' last fear update, so that each update
    /// counts everyone who went down since, once (`original_terrorists`)
    pub terrorist_downs: Downs,
    pub operative_downs: Downs,
    /// Whether the level's ladders are the wall strips its `.sht` flags as ladders, climbed as the
    /// original has it (see `recording::Rules::ladder_walls`); else they are the transition lines
    /// named for a ladder. Choose with `set_ladder_walls`.
    pub ladder_walls: bool,
    /// Whether the plan's teams run as the original runs them (see `recording::Rules::plan_execution`):
    /// they start in file at their start place, as `plan::StartRule::Original` lays them out. A game
    /// played alone sets it, with the recording keeping it; a server's game never has it.
    pub plan_execution: bool,
    /// Whether a terrorist or a teammate who sees only part of someone aims at the part it sees
    /// (see `recording::Rules::aim_at_seen_part`): a terrorist at the part its skill prefers when
    /// that part's line is clear, else at the other; a teammate at the chest when its line is
    /// clear, else at the head. Without it a terrorist aims at the part it prefers and a teammate
    /// at the chest, whichever part was seen. A game played alone sets it, with the recording
    /// keeping it; a server's game never has it.
    pub aim_at_seen_part: bool,
    /// Whether body armor takes its share of a bullet's or a blast's kill energy (see
    /// `recording::Rules::armour_damage` and `gfcm::BodyArmor`): what each person wears is kept
    /// (`PlayerState::armor`, `Npc::armor`) whatever this says, and without it everyone is hit as
    /// one in light armor. A game played alone sets it, with the recording keeping it; a server's
    /// game never has it.
    pub armour_damage: bool,
    /// An operative that hears a terrorist's gunfire looks at it as the original's does: after a
    /// pause from its lack of Assault, ahead of what its plan faces, every one that hears it and
    /// not only the nearest, with a rest between looks; a waiting one keeps its yaw
    /// (`recording::Rules::heard_look`). A game played alone sets it, with the recording keeping
    /// it; a server's game never has it (it has no operatives).
    pub heard_look: bool,
    /// A follower that has stopped near the one it follows starts again only once that one is
    /// `FOLLOW_RESUME` further off (`recording::Rules::steady_follow`). A game played alone sets it,
    /// with the recording keeping it.
    pub steady_follow: bool,
    /// Teammates turn smoothly while they walk (`recording::Rules::smooth_turns`). A game played
    /// alone sets it, with the recording keeping it.
    pub smooth_turns: bool,
    /// A search sweeps rooms, each only when all of it has been seen, and prices the four nearest
    /// (`recording::Rules::rooms_fully_seen`). A game played alone sets it, with the recording keeping
    /// it; off, a search sweeps the grid's patches, one each, as before recording version 38.
    pub rooms_fully_seen: bool,
    /// With `smooth_turns`, a member walks only while its facing is within 60 degrees of its route's own
    /// heading, not of the eased one. Not in a recording's header: a file of version 40 or later has it
    /// with `smooth_turns`, an earlier one never (`recording::Rules::walk_by_route`).
    pub walk_by_route: bool,
    /// With `rooms_fully_seen`, a search's revisit stands in every point of each room again, seen or
    /// not, and its pick is the sector cheapest to walk to (`recording::Rules::search_mend`). Not in a
    /// recording's header: a file of version 44 or later has it with `rooms_fully_seen`.
    pub search_mend: bool,
    /// With `search_mend`, a search sweeps the rooms of its team's floor in a fixed order before it
    /// goes up or down (`recording::Rules::ordered_search`). Not in a recording's header: a file of
    /// version 49 or later has it with `search_mend`.
    pub ordered_search: bool,
    /// A stuck teammate is put back only a short hop away, with a clear line to the place, on the part
    /// of the grid that leads where it goes, and only where the player sees neither place
    /// (`recording::Rules::safe_put_back`). A file of version 44 or later has it with `steady_follow`.
    pub safe_put_back: bool,
    /// A terrorist drops a target it no longer sights at once, with no hold, and reacts to where it
    /// last saw it as its team's mode says (`recording::Rules::lost_target`). A file of version 51
    /// or later has it.
    pub lost_target: bool,
    /// A stunned terrorist keeps its plan and fires with a wider spread, and a grenade in the air
    /// makes its team look and take cover (`recording::Rules::stun_reaction`). A file of version 53
    /// or later has it.
    pub stun_reaction: bool,
    /// A team whose leader fell goes on with its step under the next leader, the headway clock
    /// starting again (`recording::Rules::leader_carries`). A file of version 54 or later has it.
    pub leader_carries: bool,
    /// A flashbang reaches people as the original's does (`recording::Rules::original_flash`). A file of
    /// version 56 or later has it.
    pub original_flash: bool,
    /// A flashbang also stuns a conscious hostage as it does a terrorist (`recording::Rules::hostage_flash`),
    /// with `original_flash`. An addition: the original's flash leaves a conscious hostage alone.
    pub hostage_flash: bool,
    /// A terrorist a flashbang reached neither sees, hears nor fires while its stun lasts
    /// (`recording::Rules::effective_flashes`), with `stun_reaction`. An addition: in the original it
    /// acts on, its spread wider and its sight shorter.
    pub effective_flashes: bool,
    /// A body just killed reads the floor it fell on (stair or not) among the floor sections of
    /// its own room, the one whose floor is under its feet (`fall_floor_names`), as the original
    /// does, not among every room's; and its fall is kept off the walls by the level's wall strips,
    /// as the original's walk test keeps it (`fall_push`), the head's sweep ending where the hips'
    /// shortfall leaves it, not by the level's faces (`recording::Rules::fall_floor_room`).
    /// A file of version 59 or later has it.
    pub fall_floor_room: bool,
    /// A motion plays at the original's rate, one frame to each 0.03 s of game time, a fall's too
    /// (`recording::Rules::fall_pace`); before, at 30 frames a second. See `Sim::fall_clock`.
    pub fall_pace: bool,
    /// A shot goes through the rooms reached through portals from the shooter's floor room only
    /// (`recording::Rules::portal_lines`). A file of version 61 or later has it.
    pub portal_lines: bool,
    /// A door makes the sounds of its record and the game's: "NONE" is the wooden door's, a locked
    /// door rattles, a picked lock clicks, a blown door's opening is heard, and every one is a door's
    /// noise to the hearing (`recording::Rules::door_sounds`). A file of version 62 or later has it.
    pub door_sounds: bool,
    /// An automatic door opens when used as any door does (`recording::Rules::adoors_open`);
    /// a file of version 61 or 62 kept it shut. Version 63 or later has it.
    pub adoors_open: bool,
    /// A thrown grenade bounces off an intact pane, whatever its kind, and leaves it whole
    /// (`recording::Rules::glass_bounce`); before version 64 it broke the pane and flew on.
    pub glass_bounce: bool,
    /// A thrown grenade keeps one room, the room of the floor where it leaves the hand, and goes
    /// into another only through a portal of that room; what it strikes is that room and what its
    /// portals lead to (`recording::Rules::thrown_one_room`). Before version 65 it struck every room
    /// round where it was, as someone standing there would.
    pub thrown_one_room: bool,
    /// A bullet does to a pane what its kind of glass and the bullet's damage to things say
    /// (`glass::Kind::bullet_breaks`): it may crack it and fly on, break it, or be stopped by
    /// bullet-resistant glass (`recording::Rules::pane_bullets`). Before version 66 it broke any
    /// pane and flew on.
    pub pane_bullets: bool,
    /// A blast does to a pane in its reach what its kind of glass and the blast's damage to
    /// things say (`glass::Kind::blast_breaks`), the pane's centre within the blast's own radius
    /// and in the open from it (`recording::Rules::pane_blasts`). Before version 67 a blast broke
    /// every pane in the open within 800 units.
    pub pane_blasts: bool,
    /// A glass door's panes (the attachments its record names) go where its leaf goes: shots,
    /// blasts and sight meet them there, and while the door is not shut they stop no one, the
    /// leaf doing that (`recording::Rules::door_glass`). Before version 68 they stayed where the
    /// map put them, shut, whatever the door did.
    pub door_glass: bool,
    /// A shot walks from the rooms that hold the shooter's eyes too, not only from the room of his
    /// floor (`recording::Rules::eye_rooms`): one who stands past a doorway, his floor still the
    /// room before it, hits who stands beyond it. Before version 69 the floor's room alone.
    pub eye_rooms: bool,
    /// Map flag 0x8 and mission `DoorStates` lock/jam/open doors at the start, and any actor may
    /// pick a locked door by holding use or fire with a lockpick kit in hand (`recording::Rules::locked_doors`).
    /// Before version 70 map/mission locks are off and only the old kit-only rule runs.
    pub locked_doors: bool,
    /// Any actor works active mission objects by holding use or fire with the matching kit in hand,
    /// within 125 units / 0.78707 rad flat, and AI `ManipulateObject` works them (`recording::Rules::mission_objects`).
    /// Before version 72 the old kit-only rule, reach and time run.
    pub mission_objects: bool,
    /// Full weapon zoom factors (including 1.25), ping-pong cycling with mid-close reversal,
    /// straight-line view angle move (`|d_angle| * 0.25 s`), shouldered gun while zoomed, and AI
    /// Snipe scope use (`recording::Rules::weapon_zooms`). Off before version 73.
    pub weapon_zooms: bool,
    /// Shots start in a single room: the shooter's own floor room, or the room across the first
    /// doorway crossed from `feet + body_height` to `eye` (`recording::Rules::shot_one_room`).
    /// Off before version 74.
    pub shot_one_room: bool,
    /// The one-step zoom in and out (`recording::Rules::zoom_steps`). Off before version 75.
    pub zoom_steps: bool,
    /// A body stops at the edge of its floor, and one with no floor anywhere under it is put back on
    /// the last it stood on (`recording::Rules::floor_bound`). Off before version 77.
    pub floor_bound: bool,
    /// A walking hostage waits for an automatic door's leaf that is still opening and in the way
    /// of its next step (`recording::Rules::hostage_leaf_wait`). Off before version 78.
    pub hostage_leaf_wait: bool,
    /// `keep_on_floor` never records a void `last_stand` and observer return clears `last_stand`
    /// (`recording::Rules::floor_stand_safe`). Off before version 84.
    pub floor_stand_safe: bool,
    /// Doors and objects of the repeating animation types (swinging or sliding back and forth, or
    /// turning round and round) move, and a use or a plate starts, reverses or stops them
    /// (`recording::Rules::animated_doors`). Off before version 87: they stay where they stand.
    pub animated_doors: bool,
    /// A hostage keeps the followers' spacing, gets up with its posture's motion, is taken along
    /// only if escortable, and a cowering start squats (`recording::Rules::hostage_follow`). Off
    /// before version 85.
    pub hostage_follow: bool,
    /// A terrorist's `PlanTrack` runs as a loop of the way there and the way back
    /// (`recording::Rules::track_loops`). Off before version 86.
    pub track_loops: bool,
    /// A terrorist's plan runs its `PlaySound`, `TargetActor`, `KillSelf` and `PlayAnimation` steps
    /// (`recording::Rules::plan_steps`). Off before version 88.
    pub plan_steps: bool,
    /// A terrorist's plan runs its `RadioCheckIn`, `EscortHostage`, `SetBreachingCharge` and `Surrender` steps
    /// (`recording::Rules::plan_steps_more`). Off before version 89.
    pub plan_steps_more: bool,
    /// A hostage joins any operative of a team on the Escort rule that it sees, at any distance,
    /// whichever team it is (`recording::Rules::escort_sight`). Off before version 91: only a
    /// radius round the operatives, widened for the player's team alone.
    pub escort_sight: bool,
    /// A terrorist team with no zones counts every room with a threat in it as its zone, and in
    /// Investigate only its first man reacts (`recording::Rules::team_zones`). Off before version 92.
    pub team_zones: bool,
    /// No terrorist gives up of its own accord (from fear or with nothing left to fire); a plan's
    /// Surrender step still does (`recording::Rules::no_surrender`). Off before version 93.
    pub no_surrender: bool,
    /// Every terrorist and hostage walks against the walls of the rooms it stands in, whatever rooms the
    /// operatives are in (`recording::Rules::body_rooms`). Off before version 94.
    pub body_rooms: bool,
    /// A terrorist aims at a player's head only with skill 75 or more and its spread closed, else at the middle of
    /// the body (`recording::Rules::closed_head_aim`). Off before version 95.
    pub closed_head_aim: bool,
    /// A terrorist fires on a hostage only when the hostage's file says it is a terrorist threat and its team's
    /// EngageHostages flag is on or its own SearchAndDestroy on a named hostage licensed it; a `TargetActor` step only
    /// turns it to its target (`recording::Rules::hostage_enemy`). Off before version 97: a man's own EngageHostages
    /// step, or a `TargetActor` step on a hostage, had it fire on the one it hunted, whatever the file said.
    pub hostage_enemy: bool,
    /// A terrorist's SearchAndDestroy step runs as the original's (`recording::Rules::hunt_holds`): the hunted man is looked
    /// up each tick and the step ends only when he is gone, down or dead; in sight he is held, turned to and aimed at, and
    /// fired on only if an enemy; out of sight the way to him is followed for `terrorist::HUNT_LOST_SECONDS`, then made
    /// again if he moved, at once if it ran out. Off before version 98: his surrender ended the step, it went where he
    /// was and looked again a second after getting there, and saw him only to fire on him.
    pub hunt_holds: bool,
    /// A terrorist reacts to what it remembers as the original's (`recording::Rules::advance_retarget`): an Advance team at
    /// Normal or Blitz pace lets its plan go first, reacting only once its plan has no step left; an Investigate step
    /// turns each tick to a better remembered threat in its team's zones (`original_ai::retargets`). Off before version
    /// 99: an Advance team at Normal or Blitz reacted only while its plan had a step left, and an Investigate step kept
    /// the threat it set out for.
    pub advance_retarget: bool,
    /// A terrorist's RadioCheckIn and the answers to its calls say their radio lines and wait for them
    /// (`recording::Rules::radio_lines`): the caller's line of each try, of a round's end, and each answer's line by the
    /// answerer's threat, the speaker hearing his own copy and every other body the far one; an answer copies the
    /// answerer's threats to every other man with a radio; a call waits at the head of a plan while its man is sure of
    /// a deadly threat. Off before version 100: nothing was said, the calls and answers came as the radio reached the ear,
    /// and a call to a man sure of a deadly threat was dropped.
    pub radio_lines: bool,
    /// The game's radio line files and their lengths, read when the game is made (`terrorist::more::RadioFiles`): a
    /// recording keeps their hash, so that it is played back only with the same
    pub radio_files: terrorist::more::RadioFiles,
    /// A terrorist's GrenadeLocation step runs as the original's (`recording::Rules::grenade_location`): it walks to the
    /// place it throws from, takes the grenade, aims at the target raised by its distance, holds fire until the power is
    /// up and the aim is on, and the step ends once the throw is over. Off before version 101: it waited at its post
    /// for an enemy near the target, an alert or 4 s, then lobbed the grenade onto the target after a 1 s wind-up.
    pub grenade_location: bool,
    /// The walk sweep reads a wall strip by its floors two units along the walk either side, and passes floors a step to
    /// 175 apart whatever the strip (`recording::Rules::walk_sweep`, `sweep::sweep_by`). Off before version 102: the
    /// floors were looked for twice a radius out along the strip, and one area was taken for one floor.
    pub walk_sweep: bool,
    /// A terrorist or hostage walking on a level with its `.sht` stands on the floors of the `.sht` area it is followed in,
    /// moved on by the links it crosses, else of any area of that area's room, and a step to no such floor is refused, as
    /// the original's mover finds a floor; and a following hostage that is stuck asks for a new way at once, never waiting
    /// for the man it follows to move on (`recording::Rules::area_floors`). Off before version 103: it stood only on the
    /// faces of its own rooms' floors that those rooms keep, and stopped, its way blocked, until the man moved on.
    pub area_floors: bool,
    /// The fire mode as the original has it (`recording::Rules::fire_select`): the safety is a mode of every gun, in the
    /// key's cycle, and the trigger does nothing on it; the key is ignored while the man is busy (a held trigger, a draw,
    /// a reload, a charged throw, a use, a jump or fall, a ladder or a climb) and steps once per press; the start mode
    /// of the option reaches every gun, the operatives' and the terrorists' too; the men the AI plays press the key until
    /// their gun is in its wanted mode; a man the player takes over keeps his gun's mode. Off without its rule flag.
    pub fire_select: bool,
    /// Whether the fire mode key says "FIRE MODE: X" (par+: `fire_mode_announce`); the original says nothing. Only what is
    /// on screen, so not in the checksum.
    pub fire_mode_announce: bool,
    /// Men pass each other as the original's do (`people`, `recording::Rules::human_collision`): every man's body blocks
    /// another's, pair by pair, while both have their collision on; a man walking into another slides round him; a man
    /// who stands stuck against someone walks through people for a while; and a junior man walked into by a senior
    /// one steps aside. Off before version 104: the player kept out of teammates' and hostages' bodies
    /// (`keep_out_of_bodies`), and the terrorists were pushed apart (`keep_apart`).
    pub human_collision: bool,
    /// Gun handling for every man alike (`recording::Rules::gun_handling`): an input's assist is the man's aim assist, an Elite
    /// man's bullets obey the friendly fire setting, a gun swap starts the incoming gun's spread afresh and a scope step is an input
    pub gun_handling: bool,
    /// Terrorists walk at the pace of the motion they play (`terrorist::WalkPace`): Bored rmu_wk0, alerted rmu_wk2 or
    /// rmu_wk1 (`recording::Rules::terrorist_pace`, bit 2 of the rule flags). Off: every walk at `terrorist::WALK_SPEED`.
    pub terrorist_pace: bool,
    /// Under modern handling the growth a round opens the spread by comes back to the gun's full value only once the spread has
    /// closed, so that taps on Single bloom no more than a burst (`aim::Handling::keep_growth`, `recording::Rules::tap_growth`,
    /// bit 4 of the rule flags). Off: it comes back at once, as with the original handling.
    pub tap_growth: bool,
    /// A bot's sight stops at every face a bullet stops at, not only those of the rooms about it (`bot_sight_reach`,
    /// `recording::Rules::bullet_sight`, bit 5 of the rule flags). Off: it stops only at the faces of those rooms.
    pub bullet_sight: bool,
    /// The speeds of those motions, read from the game's files; none without them
    pub pace: Option<terrorist::WalkPace>,
    /// The yields and collision-offs of `human_collision` in the last tick, for the event log
    pub people_events: Vec<crate::telemetry::AiEvent>,
    /// Each man's rooms as the tick began (the players' slots, then the characters), for `human_collision`
    people_rooms: Vec<Vec<u32>>,
    /// The pairs of rooms a portal joins, both ways round, sorted
    people_links: Vec<(u32, u32)>,
    /// The operative teams as the hostages see them, in file and whether on the Escort rule, set by the caller that holds the
    /// teams before each tick (`Squad::tick`). Not recorded: a recording has no teammates.
    pub escort_teams: Vec<rules::EscortTeam>,
    /// Whether `escorting` is kept at all (a caller holds the teams): then, under `escort_sight`, a
    /// hostage is taken only by a team on the Escort rule and let go when its team leaves it. Without
    /// the teams (a server) the operatives' radius takes hostages as before.
    pub escort_known: bool,
    /// What a rescuer says to a hostage that joined or was left, for the caller's radio: the speaker's slot and the
    /// message (`voice::K_COME` to +2 or `voice::K_STAY` to +1). Taken by `take_rescue_lines`.
    pub rescue_lines: Vec<(usize, u8)>,
    /// Automatic doors (`flag & 0x4`) driven by MAP touchplates (`recording::Rules::auto_doors`).
    /// Off before version 76.
    pub auto_doors: bool,
    /// MAP touchplates that toggle attached automatic doors on press and release
    pub touchplates: Vec<crate::door::Touchplate>,
    /// Whether each entry of `touchplates` is currently occupied
    pub touchplate_pressed: Vec<bool>,
    /// Bombs triggered by a linked Switch waiting for their random 0..5 s fuse: `(name, pos, due_time)`
    pub pending_bombs: Vec<(String, V3, f32)>,
    /// Each door-held pane's door and its faces as the map puts them, door shut (made on first use)
    pub door_panes: Vec<Option<(usize, Vec<crate::glass::PaneTri>)>>,
    /// Each pane's count of bullet strikes (`glass::strike_count`)
    pub pane_hits: Vec<u32>,
    /// The terrorists' barks as the original gives them (`recording::Rules::terrorist_barks`): the
    /// killer's taunt over an operative he shot down, the shout at a grenade he sees, "what was
    /// that" when he becomes suspicious and the mission's one call to arms. Not in a recording's
    /// header: a file of version 45 or later has it.
    pub terrorist_barks: bool,
    /// Whether a terrorist has already called the mission's one alarm (`terrorist_barks`)
    pub alert_called: bool,
    /// An elite team that its own search has on the way somewhere still answers fire from a shooter
    /// it does not see, and the search waits for it (`recording::Rules::contact_return_fire`). A file
    /// of version 47 or later has it with `team_search`.
    pub contact_return_fire: bool,
    /// Whether the terrorists hear and remember as the original's do (see
    /// `recording::Rules::original_hearing`): their threats in five slots by type and level, the
    /// lowest level overwritten when all are full, forgotten by level and by who keeps them (the
    /// team's after 15 seconds), how sure they are of a threat read from the slots, and a Ready one
    /// calm again only with nothing remembered. Only a recording or a test sets it for now; a
    /// server's game never has it.
    pub original_hearing: bool,
    /// Whether the terrorists react to what they hear as the original's do (see
    /// `recording::Rules::heard_reaction`), with `original_hearing` on: a startle, a look, cover and
    /// a hold, a walk to see, by the team's mode, and the near miss (see `Sim::react_to_threats`);
    /// and patrol as the original's do (see `Sim::patrols_as_original`). A live game played alone
    /// sets it, with the recording keeping it; a server's game never has it.
    pub heard_reaction: bool,
    /// Whether the terrorists keep the original's other rules (see
    /// `recording::Rules::original_terrorists`): their trigger plans, looks for bodies, fear's
    /// inputs, and giving up with nothing left to fire. A live game played alone sets it, with the
    /// recording keeping it; a server's game never has it.
    pub original_terrorists: bool,
    /// Whether the terrorists act on their fear as the original's do (see
    /// `recording::Rules::fear_reactions`): their fear check, panic, giving up from fear, and the
    /// near misses that end a panic. A live game played alone sets it, with the recording keeping
    /// it; a server's game never has it.
    pub fear_reactions: bool,
    /// Our own ways the original's rules replace, each an enhanced setting acting only with its
    /// parent rule on (see `recording::Rules::hear_through_walls` and the five after it): hearing
    /// through walls, the walk to see any sound, the room-centre patrol, a bored terrorist's body
    /// notice, the panic run to cover, and cover points made for a level without its own. A live
    /// game played alone sets those with a setting, with the recording keeping them.
    pub hear_through_walls: bool,
    pub walk_to_any_sound: bool,
    pub room_centre_patrol: bool,
    pub bored_body_notice: bool,
    pub panic_to_cover: bool,
    pub generated_cover: bool,
    /// The player's team sees as the original's operatives do (see `recording::Rules::operative_sight`)
    pub operative_sight: bool,
    /// The rooms a player's view and collision start from, and a team's search stands in, are the
    /// floor's and the rooms around the feet together (`recording::Rules::room_starts`)
    pub room_starts: bool,
    /// The ladders of the level's transition lines, and of its wall strips (none when the level has
    /// no `.sht`, which keeps the lines'); `ladders` holds the ones `ladder_walls` picks
    line_ladders: Vec<Ladder>,
    strip_ladders: Option<Vec<Ladder>>,
    /// The level's `.sht`, read with its wall strips (`load_ladder_walls`), its floor triangles
    /// given their planes: the terrorists' cover points and the floor areas a point is in. None
    /// for a level with no file, or before it is read.
    pub sht: Option<crate::sht::Sht>,
    cleared_rooms: std::collections::HashSet<u32>,
    /// The surface of each of the level's MAP materials, as the level's surface file (`.stp`)
    /// gives its texture: the original's material number, none where the file does not list it.
    /// Empty when the level has no file (see `load_surfaces`).
    pub surfaces: Vec<Option<u32>>,
    /// Whether a thrown grenade meets the level as it really stands: the faces of the rooms around
    /// it are solid to it, whoever stands where and whether culling is on; it breaks the pane it
    /// strikes, there and then, and flies on through; and a door's leaf moving into it pushes it.
    /// The original's grenades bounce off the real walls. Every live game sets it, a server's and
    /// each client's copy too; a recording from before version 18 plays without.
    pub thrown_collision: bool,
    /// Whether a use press with no door or ladder in reach pulls the player up onto a ledge
    /// ahead of them as the old climb did (kept for the recordings before version 52 that were
    /// made with its setting on; later games have `ledge_climb` and never this)
    pub climb: bool,
    /// Whether a use press with no object or ladder wall in reach climbs onto a ledge as the
    /// original's does (`recording::Rules::ledge_climb`). Before it, the old `climb` rules.
    pub ledge_climb: bool,
    /// A ledge's height is measured from 10 below the feet, with the bands' low ends inclusive
    /// (`recording::Rules::ledge_measure`). Before, from the feet, with the ends open.
    pub ledge_measure: bool,
    speed_scale: f32,
    /// Whether players can hurt each other (a server's game: it is off when playing alone)
    pub pvp: bool,
    /// Whether players can hurt their own side (the original's FF, on in competitive play)
    pub friendly_fire: bool,
    /// Whether the players include the player's own AI teammates, in a game played alone: they
    /// can be hit by the player's and each other's fire when `friendly_fire` is on, without `pvp`
    pub coop: bool,
    /// How many players the game has room for: a game's players (`MAX_PLAYERS`), or more for a game
    /// played alone whose teams the `team_size` setting makes larger (`make_room_for`)
    room: usize,
    /// Whether a fall is said in a status line ("KILLED BY ...", "Friendly fire: ... down"): always
    /// in a server's game; alone only with the `sp_feed` setting, since the original says nothing.
    /// Only what is on screen, so not in the checksum.
    pub fall_lines: bool,
    /// Where each side's players start in a team game, Blue's and Gold's (`levels::Base::starts`)
    pub bases: [Vec<V3>; 2],
    /// The pairs of bases the host can choose `bases` from (`Setup::base_pairs`)
    pub base_pairs: Vec<[Vec<V3>; 2]>,
    /// Whether the dead come back after `RESPAWN_SECONDS`. In rounds they wait for the next.
    pub respawn: bool,
    /// No one moves, looks around, fires or changes weapons: before a round, and after it
    pub frozen: bool,
    /// How the doors and characters were at the start, for a new round to put back
    start: Option<(Vec<DoorState>, Vec<Npc>)>,
    /// Where each player stood and which way they looked when the start was marked, by slot, for
    /// a scene started over (`restart_scene`)
    start_players: Vec<Option<(V3, (u16, u16))>>,
    /// The gadgets' state at that moment: the mission's objects not yet worked, nothing placed
    start_gadgets: crate::gadget::Gadgets,
    /// Players who have joined so far
    joins: u32,
    /// Players take no harm, but flinch as they would (--god)
    pub god: bool,
    /// What the cheat words typed at the console have switched (`cheats`)
    pub cheats: crate::cheats::State,
    /// Where players come back after they die
    pub spawns: Vec<V3>,
    /// For each player, how many ticks back in time the others were when they took their shot,
    /// as that player saw them (a server sets it before each tick; none means no looking back)
    pub rewind: Vec<f32>,
    /// What each living player's body was doing at the end of each of the latest ticks, oldest first
    past: VecDeque<Vec<Option<Seen>>>,
    /// Players' shots as they were judged, kept only when this is on (the network lab)
    pub fired: Option<Vec<Fired>>,
    /// How each player's body is animated as the others see it, kept when players can be hit
    animators: crate::net::animation::Animators,
    eye_height: f32,
    /// What a player starts with
    pub magazine: u32,
    loadout: (u32, u32, u32),

    pub players: Vec<PlayerState>,
    pub thrown: Vec<Thrown>,
    /// Who played the round under way, whether what they do counts yet, and when (sim time)
    /// counting opened, which is when the round's players were let go
    pub round: Vec<Participant>,
    pub counting: bool,
    /// The wounds and leg wounds each man (by slot) took while counting was open, as the results
    /// give them to the campaign; apart from the movement's counters, which a respawn clears
    wound_tally: Vec<(u32, u32)>,
    /// The extra counts and the timeline for the results file (`tally`): never read by the game,
    /// so not in the checksum, a recording or a snapshot
    pub stats_tally: tally::Tally,
    /// Whether the extra counts are kept (`tally`): a game played alone with the extra stats on (par+: results_stats)
    pub tally_on: bool,
    pub opened: Option<f32>,
    /// Players' names, the ones who left this round too, as the server gives them. Only for
    /// what the game says on screen and in its events, so not in the checksum.
    pub names: Vec<(Occupant, String)>,
    /// What is solid in the world right now (see `PlayerState::collision_rooms`)
    applied_rooms: Option<Vec<SolidRoom>>,

    pub characters: Option<Characters>,
    pub npcs: Vec<Npc>,
    /// What bullets do (data/kit/gfcm.txt), or without it each part of the body takes so much
    pub gunfire: Option<crate::gfcm::Gunfire>,
    /// What explosions do (data/kit/ecm.txt), or a model of ours without it
    pub ecm: crate::ecm::Ecm,
    /// Whether a smoke grenade leaves a cloud that stops sight (the original has none: off plays as it did)
    pub smoke_cloud: bool,
    /// Whether a body whose fall is over settles onto the floor under it (an addition: how the
    /// original lays a body on uneven ground is not known; off, a body keeps the height of the
    /// floor it stood on). No longer a setting: only a recording (or a setup) that has it on keeps
    /// the rule, so that its game replays as it was played.
    pub corpse_settle: bool,
    /// How many times as fast as its motion a terrorist's death fall plays (ours: 1, the
    /// original's pace, unless the host sets 1.5, 2 or 3; hostages and operatives always fall
    /// at 1). The host's setting: it moves when a body lies still, its pool spreads and it settles.
    /// See `characters::fall_rate`.
    pub death_fall_speed: f32,
    /// Whether the players' and operatives' guns handle as ours (`aim::Handling::MODERN`: less
    /// spread walking and running, less per shot, closing sooner) rather than as the gun's file
    /// has it; terrorists always aim as the original. The host's setting: it moves where shots go.
    pub modern_handling: bool,
    /// What the players it is made for (`PlayerState::own`) start their guns in; the original's
    /// first mode for everyone else
    pub start_modes: arms::StartModes,
    /// The PREFERRED RATE OF FIRE itself, which the guns of a class with no row of its own start in (`Sim::fire_select`)
    pub start_global: arms::StartPref,
    /// Whether a body just killed is laid down clear of the walls after the original chooses how
    /// it falls: another fall of its stance, or turned, that lies clear (`characters::lay_down`; an
    /// addition). No longer a setting: only a recording (or a setup) that has it on keeps the rule.
    pub corpse_clear: bool,
    /// How far the mission lets anyone see (its maximum line of sight), or the reader's default
    /// for a game with no mission. Elite operatives see by it; nothing else reads it here.
    pub sight: f32,
    /// Whether a door may be aimed to stop anywhere between shut and open (`set_door_aim`), as
    /// well as all the way. Ours, off by default: with it off, doors move as the original's do,
    /// and any aims left are dropped on the next tick.
    pub free_doors: bool,
    /// Whether characters fight by the original's own rules for reaction, aim and the trigger
    /// (`original_ai`), set from the recording's rules. Off, they fight as they did before the
    /// rule existed, so older recordings replay exactly.
    pub original_brain: bool,
    /// The smoke clouds now in the air
    pub smoke: Vec<grenade::SmokeCloud>,
    /// The kit's gadgets: what each player carries, the mission's objects, charges put down (see `gadgets.rs`)
    pub gadgets: crate::gadget::Gadgets,

    pub doors: Vec<Door>,
    pub door_states: Vec<DoorState>,
    /// Each door's latch, the box a shotgun blast breaches it at (see `door::knob`)
    pub knobs: Vec<Option<(V3, V3)>>,
    /// The level's ladders, from its transition lines or its wall strips (see `ladder_walls`)
    pub ladders: Vec<Ladder>,
    /// Whether each portal is shut by a closed door, and when one last opened or shut
    pub blocked_portals: Vec<bool>,
    pub doors_moved: f32,
    /// The doors whose leaves moved this tick: (door, open before, open after), for what they push
    leaves_moved: Vec<(usize, f32, f32)>,
    pub panes: Vec<Pane>,
    /// When each pane broke
    pub broken_at: Vec<Option<f32>>,
    /// How far each sound carries (data/sound/soundvol.txt), by its lowercase name
    reaches: std::collections::HashMap<String, f32>,
    /// Where characters can walk, made the first time one has somewhere to go
    nav: Option<nav::Grid>,
    /// What was made to be heard this tick besides the sounds it sends: where, and how far it
    /// carries
    noises: Vec<(V3, f32, terrorist::Noise)>,
    /// The range each sound is heard over (data/sound/soundvol.txt: its near and far), by its
    /// lowercase name
    ranges: std::collections::HashMap<String, (f32, f32)>,
    /// Whether `reaches`, `ranges`, `gunfire` and `ecm` hold every list of the search path (see `set_sound_layers`)
    sound_layers: bool,
    /// By the original's hearing (`original_hearing`): the sounds made since the terrorists last
    /// listened, by their kinds (see `emit`), in place of `noises`
    heard: Vec<hearing::Heard>,
    /// The level's portals as sound goes through them, made the first time it is needed
    sound_graph: Option<crate::propagation::Graph>,
    /// Events made between ticks (by `set_door_aim`), which the next tick sends first
    queued: Vec<Event>,
    /// The mission's victory conditions and hostages, when a mission is played alone (see `rules`)
    pub rules: Option<Box<rules::MissionRules>>,
    /// The rules as they were when installed (`start_rules`), for a scene started over
    rules_start: Option<Box<rules::MissionRules>>,
    /// What the terrorists have done: grenades thrown, objects worked, the alarm
    pub tally: terrorist::Tally,
    /// Whether shots, hits and kills are noted in `trace` for the event log (the game sets it;
    /// a server or a test leaves it off, so nothing piles up that no one takes)
    pub trace_on: bool,
    /// The last player shot's aim, spread and how far off it went (degrees), for its record (`trace_on`)
    pub shot_aim: Option<(V3, f32, f32)>,
    /// The player shots and blasts that hurt another player in the last tick, as (who hurt, who was
    /// hurt): what the team calls out (not part of the game's state, never sent)
    pub player_hits: Vec<(usize, usize)>,
    /// Each player hurt in the last tick, as (who, how he stands after the hit): the team radio's
    /// hit lines and the hit grunt read it (not part of the game's state, never sent)
    pub hits_taken: Vec<(usize, crate::voice::HitState)>,
    /// The characters a player's bullet put down in the last tick, as (whose bullet, which
    /// character): the radio's "tango down" is said by the one who shot (not part of the game's
    /// state, never sent)
    pub bullet_kills: Vec<(usize, usize)>,
    /// What happened since the client last took it (see `eventlog`)
    pub trace: Vec<Trace>,
    /// The fight log the scorer reads (see `fightlog`): kept only when one is attached, so a game
    /// without one works out nothing for it. Not part of the game's state, never sent.
    pub fight_log: Option<fightlog::FightLog>,
    /// What the bullet that is hurting a player is, for the kill it may make: weapon, distance, part, effect
    shot_ctx: Option<(Actor, String, f32, String, Option<String>, Option<Box<Line>>)>,
    /// The line the bullet in flight was fired along, for its shot, hit and kill lines (only with
    /// `trace_on`)
    shot_line: Option<Line>,
    /// For the fight log: the doors (as `doors` counts them) the round now striking a player went
    /// through on its way; set only with a fight log attached
    shot_pierced: Vec<usize>,
    /// For the record: whom the terrorist firing now fired on, and what its own sight test of them
    /// said this tick (`seen`, `glimpsed`, `blocked`, `out of view`); set by `terrorists` around
    /// its shot, only with `trace_on`
    ai_sight: Option<(Option<Actor>, Option<&'static str>)>,
}

impl Sim {
    /// What turns a fall's time into its motion's frames: the host's fall speed at the rate the
    /// rules give a motion (`fall_pace`)
    pub fn fall_clock(&self) -> characters::FallClock {
        characters::FallClock { speed: self.death_fall_speed, fps: if self.fall_pace { characters::FALL_FPS } else { characters::OLD_FALL_FPS } }
    }

    /// A game with nobody in it yet: see `add_player`
    pub fn new(level: Rc<Map>, world: CollisionWorld, config: Config, characters: Option<Characters>, npcs: Vec<Npc>) -> Sim {
        let visibility = Visibility::new(&level);
        let doors: Vec<Door> = world.doors().cloned().collect();
        let touchplates = crate::door::touchplates(&level, &doors);
        let panes = glass::panes(&level);
        let eye_height = world.params().eye_height;
        let ladders = ladder::from_map(&level, &world);
        Sim {
            ladders: ladders.clone(),
            visibility,
            door_states: doors.iter().map(DoorState::at_start).collect(),
            knobs: doors.iter().map(|d| crate::door::knob(&level, d)).collect(),
            blocked_portals: vec![false; level.portals.portals.len()],
            doors_moved: 0.0,
            leaves_moved: Vec::new(),
            doors,
            broken_at: vec![None; panes.len()],
            pane_hits: vec![0; panes.len()],
            panes,
            level,
            world,
            time: 0.0,
            rng: config.seed | 1,
            culling: config.culling,
            climb: false,
            ledge_climb: false,
            ledge_measure: false,
            lean_move: false,
            player_bodies: false,
            ladder_run: false,
            analog_walk: false,
            smart_aim: false,
            terrorist_doors: false,
            fear_and_stealth: false,
            team_search: false,
            fear_rng: fear_seed(config.seed),
            terrorist_downs: Downs::default(),
            operative_downs: Downs::default(),
            ladder_walls: false,
            plan_execution: false,
            aim_at_seen_part: false,
            armour_damage: false,
            heard_look: false,
            steady_follow: false,
            smooth_turns: false,
            rooms_fully_seen: false,
            walk_by_route: false,
            search_mend: false,
            ordered_search: false,
            safe_put_back: false,
            terrorist_barks: false,
            lost_target: false,
            stun_reaction: false,
            leader_carries: false,
            original_flash: false,
            hostage_flash: false,
            effective_flashes: false,
            fall_floor_room: false,
            fall_pace: false,
            portal_lines: false,
            door_sounds: false,
            adoors_open: false,
            glass_bounce: false,
            thrown_one_room: false,
            pane_bullets: false,
            pane_blasts: false, door_glass: false, eye_rooms: false, locked_doors: false, mission_objects: false, weapon_zooms: false, shot_one_room: false, zoom_steps: false, auto_doors: false, floor_bound: false, hostage_leaf_wait: false, floor_stand_safe: false, hostage_follow: false, animated_doors: false, track_loops: false, plan_steps: false, plan_steps_more: false, escort_sight: false, team_zones: false, no_surrender: false, body_rooms: false, closed_head_aim: false, hostage_enemy: false, hunt_holds: false, advance_retarget: false, radio_lines: false, grenade_location: false, walk_sweep: false, area_floors: false, human_collision: false, gun_handling: false, terrorist_pace: false, tap_growth: false, bullet_sight: false, pace: terrorist::WalkPace::load(), fire_select: false, fire_mode_announce: false, people_events: Vec::new(), people_rooms: Vec::new(), people_links: Vec::new(), radio_files: terrorist::more::RadioFiles::load(), escort_teams: Vec::new(), escort_known: false, rescue_lines: Vec::new(),
            touchplate_pressed: vec![false; touchplates.len()],
            touchplates,
            pending_bombs: Vec::new(),
            door_panes: Vec::new(),
            alert_called: false,
            contact_return_fire: false,
            original_hearing: false,
            heard_reaction: false,
            original_terrorists: false,
            fear_reactions: false,
            hear_through_walls: false,
            walk_to_any_sound: false,
            room_centre_patrol: false,
            bored_body_notice: false,
            panic_to_cover: false,
            generated_cover: false,
            operative_sight: false,
            room_starts: false,
            line_ladders: ladders.clone(),
            strip_ladders: None,
            sht: None,
            cleared_rooms: Default::default(),
            surfaces: Vec::new(),
            thrown_collision: false,
            speed_scale: config.speed_scale,
            pvp: false,
            friendly_fire: true,
            coop: false,
            room: MAX_PLAYERS,
            fall_lines: true,
            bases: [Vec::new(), Vec::new()],
            base_pairs: Vec::new(),
            respawn: true,
            frozen: false,
            start: None,
            start_players: Vec::new(),
            start_gadgets: Default::default(),
            joins: 0,
            god: false,
            cheats: Default::default(),
            rewind: Vec::new(),
            past: VecDeque::new(),
            fired: None,
            animators: Default::default(),
            spawns: Vec::new(),
            eye_height,
            magazine: config.magazine,
            loadout: (config.ammo, config.reserve, config.grenades),
            players: Vec::new(),
            thrown: Vec::new(),
            round: Vec::new(),
            counting: false,
            wound_tally: Vec::new(),
            stats_tally: tally::Tally::default(),
            tally_on: false,
            opened: None,
            names: Vec::new(),
            applied_rooms: None,
            characters,
            npcs,
            gunfire: crate::gfcm::read(std::path::Path::new("data/kit/gfcm.txt")).ok(),
            ecm: crate::ecm::Ecm::load(),
            smoke_cloud: false,
            corpse_settle: false,
            death_fall_speed: 1.0,
            modern_handling: false,
            start_modes: arms::StartModes::default(),
            start_global: arms::StartPref::Inherit,
            corpse_clear: false,
            sight: crate::mission::Setting::default().sight,
            free_doors: false,
            original_brain: false,
            smoke: Vec::new(),
            gadgets: Default::default(),
            reaches: crate::gamedata::read_to_string("data/sound/soundvol.txt").map(|t| crate::sound::reaches(&t)).unwrap_or_default(),
            ranges: crate::gamedata::read_to_string("data/sound/soundvol.txt").map(|t| crate::sound::ranges(&t)).unwrap_or_default(),
            sound_layers: false,
            heard: Vec::new(),
            sound_graph: None,
            noises: Vec::new(),
            queued: Vec::new(),
            tally: Default::default(),
            nav: None,
            rules: None,
            rules_start: None,
            trace_on: false,
            shot_aim: None,
            player_hits: Vec::new(),
            hits_taken: Vec::new(),
            bullet_kills: Vec::new(),
            trace: Vec::new(),
            fight_log: None,
            shot_ctx: None,
            shot_line: None,
            shot_pierced: Vec::new(),
            ai_sight: None,
        }
    }

    /// A player with the starting loadout, on their feet at `feet`
    fn new_player(&self, feet: V3) -> PlayerState {
        let (ammo, reserve, grenades) = self.loadout;
        PlayerState {
            active: true,
            joined: 0,
            side: None,
            player: Player::new(feet),
            look: (0, 0),
            last_observer: None,
            controlled: true,
            own: false,
            moved_speed: 0.0,
            walk_share: 1.0,
            last_stand: None,
            drop_fall: None,
            peek: None,
            climbing: None,
            ladder: None,
            aim: aim::Aim::default(),
            spread_base: None,
            operative: None,
            fear: original_ai::Fear::default(),
            steps: original_ai::FootCounter::default(),
            stunned_until: 0.0,
            ai_played: false,
            people: people::Man::default(),
            flash_proof: false,
            passes_friends: false,
            spares_friends: false,
            electronics: crate::actor::DEFAULT_SKILL,
            demolitions: crate::actor::DEFAULT_SKILL,
            was_use: false,
            use_holding: false,
            assist: 0.0,
            arms: arms::Arms::default(),
            ammo,
            reserve,
            reload_until: None,
            fire_key: false,
            brain_pressed: false,
            next_shot: 0.0,
            flash_until: 0.0,
            gun_trigger: false,
            kills: 0,
            hp: PLAYER_HP,
            wounds: 0,
            leg_wounds: 0,
            armor: crate::gfcm::BodyArmor::LIGHT,
            respawn_at: None,
            deaths: 0,
            hit: None,
            room_look: None,
            fall: characters::FallHold::Head,
            equipped_grenade: false,
            grenades_left: grenades,
            gear: arms::Gear::default(),
            charge_from: None,
            throw_from_eye: false,
            throw: None,
            message: (String::new(), 0.0),
            target_hp: None,
            current_room: None,
            player_rooms: Vec::new(),
            render_rooms: Vec::new(),
            body: [[0.0; 3]; 2],
            collision_rooms: None,
            last_render_rooms: Vec::new(),
        }
    }

    /// Puts the body armor of a player's kit on them (see `armor_of`)
    pub fn wear(&mut self, slot: usize, armor: crate::gfcm::BodyArmor) {
        if let Some(p) = self.players.get_mut(slot) {
            p.armor = armor;
        }
    }

    /// The body armor a bullet or a blast meets on `who`: what they wear under `armour_damage`,
    /// else light armor all over, as every game was before the rule
    fn armor_of(&self, who: Actor) -> crate::gfcm::BodyArmor {
        if !self.armour_damage {
            return crate::gfcm::BodyArmor::LIGHT;
        }
        match who {
            Actor::Player(s) => self.players.get(s).map(|p| p.armor).unwrap_or_default(),
            Actor::Npc(i) => self.npcs.get(i).map(|n| n.armor).unwrap_or_default(),
        }
    }

    /// Gives a player the grenades of a kit, each type with its count: the first to be taken out
    pub fn equip(&mut self, slot: usize, kit: &[(Rc<crate::equipment::GrenadeDef>, u32)]) {
        if let Some(p) = self.players.get_mut(slot) {
            p.equip(kit);
        }
    }

    /// Gives a player the guns of `kit`, each with its spare magazines: the first in the hand
    pub fn arm(&mut self, slot: usize, kit: &[(std::rc::Rc<crate::weapon::Weapon>, u32)]) {
        if let Some(p) = self.players.get_mut(slot) {
            // Under `fire_select` the option reaches every gun built, an operative's too
            let starts = if p.own || self.fire_select { self.start_modes } else { arms::StartModes::default() };
            p.arm(kit, starts, self.fire_select, self.start_global);
        }
    }

    /// How the guns of the players and operatives handle: the setting's, with its kept growth only under `Sim::tap_growth`
    pub fn handling(&self) -> &'static aim::Handling {
        aim::Handling::of_rule(self.modern_handling, self.tap_growth)
    }

    /// The mode of the gun a player has in hand, the implicit gun's too (`Sim::fire_select`): none under no rule, for the gun a
    /// recording before it never set
    pub fn gun_mode(&self, slot: usize) -> Option<Mode> {
        let p = self.players.get(slot)?;
        p.arms.mode().or_else(|| self.fire_select.then_some(p.arms.bare))
    }

    /// `gun_mode` as the net sends it: 0 for none, else 1 + the mode (single, burst, auto, safety)
    pub fn fire_code(&self, slot: usize) -> u8 {
        self.gun_mode(slot).map_or(0, |m| 1 + m as u8)
    }

    /// Sets the mode of a player's gun in hand from a `fire_code` of the server's; 0 leaves it
    pub fn set_fire_code(&mut self, slot: usize, code: u8) {
        let mode = match code {
            1 => Mode::Single,
            2 => Mode::Burst,
            3 => Mode::Auto,
            4 => Mode::Safety,
            _ => return,
        };
        let Some(p) = self.players.get_mut(slot) else { return };
        match p.arms.held.get_mut(p.arms.current) {
            Some(h) => h.mode = mode,
            None => p.arms.bare = mode,
        }
    }

    /// Whether the brain of the operative in `slot` presses the fire mode key this tick: the key to the mode it wants, which
    /// is `wish` when the caller has one (the elite's pick for a shot), else the gun's fastest as the original's brain wants it
    /// (auto, else burst, else single; a Snipe shooter wants single), and never the safety. Only for a gun in hand with
    /// rounds, and, under `fire_select`, only on a tick after one with the key up: the brain presses every second tick.
    pub fn fire_key_for(&self, slot: usize, wish: Option<Mode>, snipe_shooter: bool) -> bool {
        let Some(p) = self.players.get(slot) else { return false };
        // The gun in his hand, whatever it is: the one his kit gave, or the implicit one when it gave none
        let (modes, now_in) = match p.arms.held.get(p.arms.current) {
            Some(held) => (held.weapon.modes, held.mode),
            None => (arms::BARE_MODES, p.arms.bare),
        };
        if p.equipped_grenade || (p.ammo == 0 && p.reserve == 0) {
            return false;
        }
        // A Snipe shooter wants single, whatever the tactical pick of a shot
        let want = if snipe_shooter && modes.single { Mode::Single } else { wish.unwrap_or_else(|| modes.brain_wants(snipe_shooter)) };
        want != now_in && (!self.fire_select || !p.brain_pressed)
    }

    /// Makes `to` the player the start modes are for (a human, not an operative the AI plays): under `fire_select` each of his
    /// guns goes to the mode the player last left it in, else to the start modes. `from`, the one they take over from, is an
    /// operative again: his brain steps his gun as it wants, and the player's own modes are kept for when he comes back.
    pub fn make_own(&mut self, from: usize, to: usize) {
        let starts = self.start_modes;
        let (select, global) = (self.fire_select, self.start_global);
        if let Some(p) = self.players.get_mut(from) {
            if p.own && select {
                p.keep_modes();
            }
            p.own = false;
            // The man left to the AI presses from his next tick, whatever the player's last key did
            (p.fire_key, p.brain_pressed) = (false, false);
        }
        if let Some(p) = self.players.get_mut(to) {
            p.own = true;
            if select {
                p.take_modes(starts, global);
            } else {
                p.start_in(starts, false, global);
            }
            (p.fire_key, p.brain_pressed) = (false, false);
        }
    }

    /// Sets what the player's guns start in. At the very start of a game, before it has run,
    /// the guns the player has been issued already (a plan's kit comes before the rules are
    /// set) take it; later, it is for the guns drawn from then on.
    /// The radio line files to say the lines from, set in place of those read from data
    pub fn set_radio_files(&mut self, files: terrorist::more::RadioFiles) {
        self.radio_files = files;
    }

    /// Sets the option itself, which the guns of a class with no row of its own start in; the rows' `set_start_modes` reaches
    /// the guns issued before it
    pub fn set_start_global(&mut self, global: arms::StartPref) {
        self.start_global = global;
    }

    pub fn set_start_modes(&mut self, modes: arms::StartModes) {
        let changed = self.start_modes != modes;
        self.start_modes = modes;
        let (select, global) = (self.fire_select, self.start_global);
        // Under the rule the guns issued before it (with the rule before, at the first frame) are set again, changed rows or not
        if (changed || select) && self.time == 0.0 {
            for p in self.players.iter_mut().filter(|p| p.own || select) {
                p.start_in(modes, select, global);
            }
        }
    }

    /// How many players the game has room for (`add_player` refuses one more)
    pub fn room(&self) -> usize {
        self.room
    }

    /// Make room for `men` players, for a game played alone whose teams are larger than the
    /// original's (the `team_size` setting): never less than a game's players. Only a squad's
    /// enlisting asks it, which a recording, its replay and a server never do.
    pub fn make_room_for(&mut self, men: usize) {
        self.room = men.max(MAX_PLAYERS);
    }

    /// Put a new player on their feet at `feet`. Returns their slot, or none when the game is full.
    pub fn add_player(&mut self, feet: V3) -> Option<usize> {
        self.joins += 1;
        let fresh = PlayerState { joined: self.joins, ..self.new_player(feet) };
        if let Some(i) = self.players.iter().position(|p| !p.active) {
            self.players[i] = fresh;
            return Some(i);
        }
        if self.players.len() >= self.room {
            return None;
        }
        self.players.push(fresh);
        Some(self.players.len() - 1)
    }

    /// Make sure `slot` is a player, standing at `feet` if it was not one. For a copy of a
    /// game that someone else runs: the slots are theirs to choose.
    pub fn activate_slot(&mut self, slot: usize, feet: V3) {
        assert!(slot < MAX_PLAYERS, "there is no slot {slot}");
        while self.players.len() <= slot {
            let vacant = PlayerState { active: false, ..self.new_player(feet) };
            self.players.push(vacant);
        }
        if !self.players[slot].active {
            self.players[slot] = self.new_player(feet);
        }
    }

    /// Move a player as a tick would, and nothing else: what a client does with its own player's
    /// input to see the result before the server has answered
    pub fn predict(&mut self, slot: usize, input: &Input, dt: f32) {
        if !self.players.get(slot).is_some_and(|p| p.active) {
            return;
        }
        if self.frozen {
            return;
        }
        let yaw = input.look().0;
        self.players[slot].look = (input.yaw, input.pitch);
        if self.players[slot].respawn_at.is_some() {
            return;
        }
        self.players[slot].controlled = input.observer.is_none();
        // No scope edge here: a joined client's optic is its own timeline (the frame works it once), and a reconcile that replays inputs
        // through here would work an edge twice
        self.use_rooms_of(slot);
        self.move_player(slot, input, dt, right(yaw));
        self.track_rooms(slot, input.observer);
    }

    /// A player leaves. Their slot is free for the next to join, and their grenades stay in the air.
    pub fn remove_player(&mut self, slot: usize) {
        if !self.players.get(slot).is_some_and(|p| p.active) {
            return;
        }
        // They stay in the round's table, as they were when they went
        let who = self.occupant(slot);
        let end = self.ending(slot);
        if let Some(p) = self.round.iter_mut().find(|p| p.who == who && !p.left) {
            (p.left, p.end) = (true, end);
        }
        self.players[slot].active = false;
        self.apply_union_rooms();
    }

    /// Who made a sound that `o` (a grenade's thrower, an attacker) made: a player, or no one in
    /// particular for one who is no player (a terrorist's grenade)
    fn sound_by(&self, o: Occupant) -> Option<SoundBy> {
        (o.slot < self.players.len()).then_some(SoundBy::Player(o.slot))
    }

    pub fn occupant(&self, slot: usize) -> Occupant {
        Occupant { slot, joined: self.players.get(slot).map_or(0, |p| p.joined) }
    }

    /// Whether `who` still has their slot
    fn present(&self, who: Occupant) -> bool {
        self.players.get(who.slot).is_some_and(|p| p.active && p.joined == who.joined)
    }

    fn ending(&self, slot: usize) -> Ending {
        if self.players[slot].respawn_at.is_some() { Ending::Killed } else { Ending::Alive }
    }

    /// A player's name, as the server gave it, or "PLAYER n"
    pub fn name_of(&self, who: Occupant) -> String {
        // A terrorist's throw names no player slot (`usize::MAX`): wrap, as a release build always did
        self.names.iter().find(|(o, _)| *o == who).map_or_else(|| format!("PLAYER {}", who.slot.wrapping_add(1)), |(_, n)| n.clone())
    }

    /// The name the game has for whoever is in `slot` now, if it has one
    pub fn given_name(&self, slot: usize) -> Option<&str> {
        let who = self.occupant(slot);
        self.names.iter().find(|(o, _)| *o == who).map(|(_, n)| n.as_str())
    }

    /// Names whoever is in `slot` now: what the game says of them uses it
    pub fn give_name(&mut self, slot: usize, name: &str) {
        let who = self.occupant(slot);
        self.names.retain(|(o, _)| *o != who);
        self.names.push((who, name.to_string()));
    }

    /// A mission played alone: from now on what the operatives here do counts, for its results
    pub fn count_alone(&mut self) {
        self.round = (0..self.players.len()).filter(|&i| self.players[i].active)
            .map(|i| Participant { who: self.occupant(i), side: self.players[i].side, left: false, end: Ending::Alive, stats: RoundStats::default(), killed_by: None })
            .collect();
        self.tally_clear();
        self.open_round();
    }

    /// What `slot` has done in the round or mission so far
    pub fn stats_of(&self, slot: usize) -> RoundStats {
        let who = self.occupant(slot);
        self.round.iter().find(|p| p.who == who).map(|p| p.stats).unwrap_or_default()
    }

    /// What `slot` has taken in the mission so far, for the results: wounds and leg wounds
    pub fn wound_tally_of(&self, slot: usize) -> (u32, u32) {
        self.wound_tally.get(slot).copied().unwrap_or_default()
    }

    /// The wound rule for the results' counters, for any man however he is driven: a "wounded" hit
    /// adds a wound (and a leg wound in the legs), an incapacitating hit sets the wounds to the
    /// limit, a killing one and one that does nothing change neither. Counts only while counting
    /// is open, on a man who is up, and not in god mode.
    pub fn tally_wound(&mut self, victim: usize, effect: Option<crate::gfcm::Effect>, part: combat::BodyPart) {
        use crate::gfcm::Effect;
        if !self.counting || self.players[victim].respawn_at.is_some() || self.god || self.cheats.is_god(victim) {
            return;
        }
        if self.wound_tally.len() <= victim {
            self.wound_tally.resize(victim + 1, (0, 0));
        }
        if matches!(effect, Some(Effect::Wounded | Effect::Incapacitated)) {
            self.tally_moment(tally::Happening::Wound, Some(victim), format!("{part:?}"));
        }
        let t = &mut self.wound_tally[victim];
        match effect {
            Some(Effect::Wounded) => {
                t.0 += 1;
                if matches!(part, combat::BodyPart::LeftLeg | combat::BodyPart::RightLeg) {
                    t.1 += 1;
                }
            }
            Some(Effect::Incapacitated) => t.0 = crate::gfcm::wound_limit(PLAYER_STAMINA, true),
            _ => {}
        }
    }

    /// From now on, what the round's players do counts
    pub fn open_round(&mut self) {
        self.counting = true;
        self.opened = Some(self.time);
        self.note(Trace::Round { t: self.time, what: "open" });
    }

    /// The round is decided: nothing counts any more, and how each player ended is kept
    pub fn close_round(&mut self) {
        self.note(Trace::Round { t: self.time, what: "close" });
        self.counting = false;
        for i in 0..self.round.len() {
            let who = self.round[i].who;
            if !self.round[i].left && self.present(who) {
                self.round[i].end = self.ending(who.slot);
            }
        }
    }

    /// Change what `who` did in this round, if they played it and counting is open
    fn count(&mut self, who: Occupant, change: impl FnOnce(&mut Participant)) {
        if !self.counting {
            return;
        }
        if let Some(p) = self.round.iter_mut().find(|p| p.who == who) {
            change(p);
        }
    }

    /// Where a player on `side` starts: the next of their base's places, by how many are on
    /// that side already, as the original fills a base
    pub fn start_for(&self, side: Side) -> Option<V3> {
        let places = &self.bases[side.index()];
        let taken = self.players.iter().filter(|p| p.active && p.side == Some(side)).count();
        (!places.is_empty()).then(|| places[taken % places.len()])
    }

    /// Keep how the doors and characters are now, for `new_round` to put back, and where each
    /// player stands, for `restart_scene`
    pub fn mark_start(&mut self) {
        self.start = Some((self.door_states.clone(), self.npcs.clone()));
        self.start_players = self.players.iter().map(|p| p.active.then_some((p.player.pos, p.look))).collect();
        self.start_gadgets = self.gadgets.clone();
    }

    /// The scene over from `seed`, on the level as it is loaded: what `new_round` puts back, the
    /// players fresh where they stood at the start (see `mark_start`), and the mission's rules
    /// started over, as `start_rules` had them, and the gadgets' and terrorists' doings of the
    /// last scene forgotten (objects not worked, no charges, no alarm). The players' scores start
    /// over too, as a fresh load has them. Sim time goes on. Whoever plays the scene is counted
    /// once the team is in it (`count_alone`), as at a game's start.
    pub fn restart_scene(&mut self, seed: u64) {
        self.new_round(seed);
        for p in &mut self.players {
            (p.kills, p.deaths) = (0, 0);
        }
        for slot in 0..self.players.len() {
            let Some(Some((feet, look))) = self.start_players.get(slot).copied() else { continue };
            if self.players[slot].active {
                self.put_fresh(slot, feet);
                self.players[slot].look = look;
            }
        }
        self.rules = self.rules_start.clone();
        self.gadgets = self.start_gadgets.clone();
        self.tally = Default::default();
    }

    /// Make `slot`'s player fresh at `feet`, keeping their side, look, score and when they joined
    fn put_fresh(&mut self, slot: usize, feet: V3) {
        let p = &self.players[slot];
        let (side, look, kills, deaths, joined, electronics, demolitions) = (p.side, p.look, p.kills, p.deaths, p.joined, p.electronics, p.demolitions);
        self.players[slot] = self.new_player(feet);
        let p = &mut self.players[slot];
        (p.side, p.look, p.kills, p.deaths, p.joined, p.electronics, p.demolitions) = (side, look, kills, deaths, joined, electronics, demolitions);
    }

    /// A new round from `seed`: the doors, panes and characters as they were at the start (see
    /// `mark_start`), no grenades, and every player fresh in their base's places in turn, or at
    /// the spawn points without a side. Scores and sides stay.
    pub fn new_round(&mut self, seed: u64) {
        self.note(Trace::Round { t: self.time, what: "new" });
        self.rng = seed | 1;
        self.fear_rng = fear_seed(seed);
        (self.terrorist_downs, self.operative_downs) = (Downs::default(), Downs::default());
        self.alert_called = false;
        self.cleared_rooms.clear();
        if let Some((doors, npcs)) = self.start.clone() {
            for (i, d) in doors.into_iter().enumerate() {
                self.door_states[i] = d;
                self.world.set_door_open(i, d.open);
            }
            for i in 0..self.doors.len() {
                if let Some(portal) = self.doors[i].portal {
                    self.blocked_portals[portal] = crate::door::portal_shut(&self.doors, &self.door_states, portal);
                }
            }
            self.npcs = npcs;
        }
        for i in 0..self.panes.len() {
            if self.broken_at[i].take().is_some() {
                let name = self.panes[i].name.clone();
                self.world.switch_on(&name);
            }
        }
        self.thrown.clear();
        self.pending_bombs.clear();
        self.touchplate_pressed.fill(false);
        self.smoke.clear();
        self.noises.clear();
        self.heard.clear();
        // What an aim made before the round would say on its next tick is of the last round
        self.queued.clear();
        self.past.clear();
        self.animators = Default::default();
        let mut taken = [0usize; 3];
        for i in 0..self.players.len() {
            if !self.players[i].active {
                continue;
            }
            let p = &self.players[i];
            let (k, places) = match p.side {
                Some(s) if !self.bases[s.index()].is_empty() => (s.index(), &self.bases[s.index()]),
                _ => (2, &self.spawns),
            };
            let at = if places.is_empty() { p.player.pos } else { places[taken[k] % places.len()] };
            taken[k] += 1;
            self.put_fresh(i, at);
        }
        // Who plays this round: everyone here now. Counting waits for them to be let go.
        self.round = (0..self.players.len()).filter(|&i| self.players[i].active)
            .map(|i| Participant { who: self.occupant(i), side: self.players[i].side, left: false, end: Ending::Alive, stats: RoundStats::default(), killed_by: None })
            .collect();
        self.counting = false;
        self.opened = None;
        // The names of those who left are needed no more: their grenades went with the last round
        let here: Vec<bool> = self.names.iter().map(|(o, _)| self.present(*o)).collect();
        let mut keep = here.into_iter();
        self.names.retain(|_| keep.next().unwrap_or(false));
        self.apply_union_rooms();
    }

    /// A player out of the round from now, as the dead are: one who joined once it had begun
    pub fn sit_out(&mut self, slot: usize) {
        let now = self.time;
        let p = &mut self.players[slot];
        p.respawn_at = Some(now);
        p.hit = None;
        p.equipped_grenade = false;
        p.gun_trigger = false;
        self.announce(slot, "WAITING FOR THE NEXT ROUND", 5.0);
    }

    /// Whether a blast thrown by `by` from `side` hurts player `i`. A thrower who is not a player
    /// (a terrorist) hurts anyone; a player always hurts themselves; alone with teammates only
    /// friendly fire lets a player's blast hurt them; in a server's game the side rule says.
    fn blast_hurts(&self, i: usize, by: Occupant, side: Option<Side>) -> bool {
        if by.slot >= self.players.len() || self.occupant(i) == by {
            return true;
        }
        // An elite team's blasts spare its friends
        if self.players[by.slot].spares_friends {
            return false;
        }
        if !self.pvp {
            return !self.coop || self.friendly_fire;
        }
        self.friendly_fire || side.is_none() || side != self.players[i].side
    }

    /// Whether `by` can hurt `victim`: themselves always, and their own side only with friendly fire
    fn may_hurt(&self, by: usize, victim: usize) -> bool {
        // Alone with teammates, everyone is Rainbow: only friendly fire lets them hurt each other
        if !self.pvp && self.coop {
            return by == victim || self.friendly_fire;
        }
        let side = |i: usize| self.players.get(i).and_then(|p| p.side);
        by == victim || self.friendly_fire || side(by).is_none() || side(by) != side(victim)
    }

    /// Where a player's eyes are
    /// Strikes a player dead where they stand, as a terrorist's shot from behind would, and says
    /// what happened: for a test scene that needs a team member to fall
    pub fn strike_dead(&mut self, slot: usize) -> Vec<Event> {
        let p = self.players[slot].player.pos;
        let mut events = Vec::new();
        self.hurt_player(slot, None, f32::MAX, [p[0], p[1] + 90.0, p[2]], Wound::Shot(combat::BodyPart::Torso, combat::Facing::Back), Cause::Terrorist, &mut events);
        events
    }

    /// The one room a point is in as a flash goes by it (the original keeps one room for a person, the
    /// room of their eye): the map's own pick of the smallest volume that holds it (`Rooms::locate`).
    /// Ours, for the original's own rule is not known.
    fn flash_room(&self, p: V3, hint: Option<usize>) -> Option<u32> {
        self.level.rooms.locate(p, hint).and_then(|i| self.visibility.number_of(i))
    }

    /// The rooms a flash at `c` reaches from the room `start` it went off in: through each doorway
    /// whose opening is nearer than `radius` units, on into the room beyond, and on again from there
    fn flash_walk(&self, start: u32, c: V3, radius: f32) -> Vec<u32> {
        let portals = &self.level.portals.portals;
        let mut seen = vec![start];
        let mut at = 0;
        while at < seen.len() {
            let room = seen[at];
            at += 1;
            for (i, p) in portals.iter().enumerate() {
                let beyond = if p.room == room { p.opposite_room } else if p.opposite_room == room { p.room } else { continue };
                if !seen.contains(&beyond) && grenade::doorway_distance_sq(self.visibility.polygon(i), c) < radius * radius {
                    seen.push(beyond);
                }
            }
        }
        seen
    }

    /// The level a flash gives a person `meters` from it, who looks `toward` it or not, with nothing
    /// in the way (`clear`) or not, by where they are against its room (`rooms`), and whether its
    /// walk tested them at all (a person in a small or enclosed room it went off in always, any
    /// other within its flash radius). Where the rooms are not known, a person is in the blast's
    /// room, of the open kind.
    fn flash_level(&self, zone: &crate::ecm::Zone, rooms: &FlashRooms, meters: f32, toward: bool, clear: bool) -> (crate::ecm::Flash, bool) {
        use crate::ecm::{flash_in_room, FlashPlace};
        use crate::map::FlashSpace;
        let near = meters < rooms.radius;
        match (rooms.blast, rooms.person) {
            (Some(b), Some(p)) if p != b => {
                let reached = near && rooms.reaches.contains(&p);
                let level = if reached { flash_in_room(zone, meters, toward, FlashPlace::OtherRoom { clear }) } else { crate::ecm::Flash::None };
                (level, reached)
            }
            (_, person) => {
                let space = person
                    .and_then(|n| self.visibility.index_of(n))
                    .map_or(FlashSpace::Open, |i| self.level.rooms.rooms[i].flash_space);
                let reached = near || space != FlashSpace::Open;
                let level = if reached { flash_in_room(zone, meters, toward, FlashPlace::SameRoom(space)) } else { crate::ecm::Flash::None };
                (level, reached)
            }
        }
    }

    /// Whether a flash at `point` went off where player `slot` sees it whole: in a room the player
    /// is in, with nothing solid between it and the eyes. One beyond a doorway, in another room, or
    /// behind a wall is not. For our flash wash (the setting `flash_wash`), not the original's rule.
    pub fn flash_in_sight(&self, slot: usize, point: V3) -> bool {
        let Some(p) = self.players.get(slot) else { return false };
        let mine = self.line_rooms(p.player.pos, p.current_room);
        let shared = self.line_rooms(point, None).iter().any(|r| mine.contains(r));
        shared && grenade::clear_between(&self.world, point, self.eye(slot))
    }

    pub fn eye(&self, slot: usize) -> V3 {
        let p = &self.players[slot];
        self.eye_at(p.player.pos, p.player.crouched, p.peek, p.look.0)
    }

    /// Where the eyes are of a player standing at `feet`, crouched or not, peeking as `peek`
    /// says, facing `yaw` (an `Input`'s): for a player as a client's view shows them
    pub fn eye_at(&self, feet: V3, crouched: bool, peek: Option<peek::Peek>, yaw: u16) -> V3 {
        let lean = lean(peek, yaw);
        [feet[0] + lean[0], feet[1] + self.world.params().eye(crouched) + lean[1], feet[2] + lean[2]]
    }

    /// How far a peek moves the player's eye, in map space
    pub fn peek_offset(&self, slot: usize) -> V3 {
        let p = &self.players[slot];
        lean(p.peek, p.look.0)
    }

    /// How far from `a` toward `b` nothing stops a bullet: the faces of the rooms around `a`
    /// and of those the line passes through, and unbroken glass. For a camera, which must not
    /// end up in or behind a wall, whatever rooms are solid around the players.
    pub fn line_reach(&self, a: V3, b: V3) -> f32 {
        self.sight_reach(a, b, true, &[])
    }

    /// As `line_reach`, with the faces of `rooms` too: for a camera behind a player, the rooms
    /// he stands in. His eyes can be inside the volume of another room (CL02's landing, under
    /// 207's), whose faces alone would let the camera out through his own room's wall.
    pub fn camera_reach(&self, a: V3, b: V3, rooms: &[u32]) -> f32 {
        self.sight_reach(a, b, true, rooms)
    }

    /// How far from `a` toward `b` nothing stops a shot a player fires from `a`: every face of
    /// the level, as `bullet` takes them for a player, but not glass, which the bullet breaks
    /// and goes on through. For a teammate that wants to know whether a target can be hit.
    pub fn shot_reach(&self, a: V3, b: V3) -> f32 {
        let length = dist3(a, b);
        if length < 1e-3 {
            return length;
        }
        let dir = [(b[0] - a[0]) / length, (b[1] - a[1]) / length, (b[2] - a[2]) / length];
        self.world.shot_hit(a, dir, length).map_or(length, |h| h.dist)
    }

    pub fn bot_sight_reach(&self, a: V3, b: V3) -> f32 {
        self.sight_reach(a, b, false, &[])
    }

    fn sight_reach(&self, a: V3, b: V3, glass: bool, also: &[u32]) -> f32 {
        let length = dist3(a, b);
        if length < 1e-3 {
            return length;
        }
        let dir = [(b[0] - a[0]) / length, (b[1] - a[1]) / length, (b[2] - a[2]) / length];
        let (mut rooms, room) = self.view_rooms(a, None);
        rooms.extend(self.visibility.player_rooms(&self.level, a, room));
        rooms.extend(self.rooms_crossing(a, b));
        rooms.extend_from_slice(also);
        if !glass {
            let wall = self.world.sight_hit_in(a, dir, length, &rooms).map_or(length, |h| h.dist);
            // With the rule, every face a bullet stops at stops sight too, whichever room it belongs to; the faces of the
            // rooms about still stop it where a bullet would not be (a hidden face), so it is stopped no later than before
            let wall = if self.bullet_sight { wall.min(self.world.shot_hit(a, dir, length).map_or(length, |h| h.dist)) } else { wall };
            // Smoke stops sight, as a wall does
            return self.smoke_between(a, b).map_or(wall, |s| wall.min(s));
        }
        let wall = self.world.bullet_hit_in(a, dir, length, &rooms).map_or(length, |h| h.dist);
        let glass = self.panes.iter().enumerate()
            .filter(|(i, _)| self.broken_at[*i].is_none())
            .filter_map(|(_, p)| p.raycast(a, dir))
            .fold(length, f32::min);
        wall.min(glass)
    }

    /// The rooms drawing starts from for a view at `at`, as for a view flying free (see
    /// `track_rooms`), and the room it is in, from `hint` (the one it was in last). Nothing
    /// is changed: for a camera that is no player's, such as a dead player watching another.
    pub fn view_rooms(&self, at: V3, hint: Option<usize>) -> (Vec<u32>, Option<usize>) {
        let room = self.level.rooms.locate(at, hint).or(hint);
        let rooms = match room.and_then(|i| self.visibility.number_of(i)) {
            Some(n) => vec![n],
            None => self.visibility.player_rooms(&self.level, at, room),
        };
        (rooms, room)
    }

    /// The room `p` is in as a team's start finds it (`room_with_floor`)
    pub fn room_with_floor(&self, p: V3) -> Option<u32> {
        room_with_floor(&self.level, &self.world, p)
    }

    /// The room (its number) the original's floor lookup finds at `p`: of the rooms of the level's
    /// `.sht` whose box holds it, the one whose floor under `p` reaches highest (`Sht::area_of`).
    /// None without the file, or where no floor is under `p`, or where the room is no room of the
    /// level's portals.
    pub fn sht_floor_room(&self, p: V3) -> Option<u32> {
        let sht = self.sht.as_ref()?;
        let (room, _) = sht.area_of(p)?;
        sht.rooms.get(room)?.number().filter(|&n| self.visibility.is_room(n))
    }

    /// The room a man's view starts in, as the original keeps it: the room of the .sht area he is
    /// followed in (`Sht::follow_area`, moved on only by the links he crosses), then carried
    /// through a portal of it when his eyes are moved off their place over his feet (a lean)
    /// across it. None without the level's .sht or when the area is no room of the portals.
    pub fn followed_view_room(&self, prev: Option<((usize, usize), V3)>, feet: V3, base_eye: V3, eye: V3) -> (Option<((usize, usize), V3)>, Option<u32>) {
        let Some(sht) = self.sht.as_ref() else { return (None, None) };
        let now = sht.follow_area(prev, feet);
        let room = now.and_then(|((r, _), _)| sht.rooms.get(r)?.number()).filter(|&n| self.visibility.is_room(n));
        (now, room.map(|r| self.visibility.room_reached(r, base_eye, eye)))
    }

    /// The one room a view from someone standing at `feet`, with the eyes at `eye`, is drawn from:
    /// the room the original's floor lookup finds under them (`sht_floor_room`), at the feet, and
    /// where that finds none at the eyes; else the room of the floor under them as our own floors
    /// say, or the first of `around` (the rooms found for him by other means). Which of their
    /// points the original looks the floor up at is not known (it keeps the man's room as he walks
    /// from floor to floor): the feet first, the eyes where no floor is under the feet, is ours.
    pub fn view_room(&self, feet: V3, eye: V3, around: &[u32]) -> Option<u32> {
        self.sht_floor_room(feet).or_else(|| self.sht_floor_room(eye))
            .or_else(|| self.room_with_floor(feet).filter(|&n| self.visibility.is_room(n)))
            .or_else(|| around.first().copied())
    }

    /// The rooms a view from someone standing at `feet` is drawn from, as their own is: those
    /// whose floor they stand on, with the rooms around their feet when `room_starts` is on, else
    /// the room around their feet (`hint` the last one)
    pub fn standing_rooms(&self, feet: V3, hint: Option<usize>) -> (Vec<u32>, Option<usize>) {
        let probe = [feet[0], feet[1] + 10.0, feet[2]];
        let room = self.level.rooms.locate(probe, hint).or(hint);
        let floor: Vec<u32> = self.world.floor_rooms(feet).into_iter().filter(|&n| self.visibility.is_room(n)).collect();
        if self.room_starts {
            // The floor's rooms and the rooms around the feet, together: a room beside or over the
            // floor's own can hold the walls and the portals that lead on
            let around = self.visibility.player_rooms(&self.level, probe, room);
            let both = rooms_together(&floor, &around);
            if !both.is_empty() {
                return (both, room);
            }
        } else if !floor.is_empty() {
            return (floor, room);
        }
        let rooms = room.and_then(|i| self.visibility.number_of(i)).map(|n| vec![n]).unwrap_or_else(|| self.visibility.player_rooms(&self.level, probe, room));
        (rooms, room)
    }

    /// Set every door this far open (0 shut, 1 open)
    pub fn set_doors_open(&mut self, open: f32) {
        for (i, s) in self.door_states.iter_mut().enumerate() {
            s.open = open.clamp(0.0, 1.0);
            s.head(open > 0.5);
            self.world.set_door_open(i, s.open);
        }
    }

    /// Whether the full-auto firing sound should be running for a player
    pub fn firing(&self, slot: usize) -> bool {
        let p = &self.players[slot];
        p.controlled && p.gun_trigger && p.reload_until.is_none() && p.ammo > 0
    }

    /// A fingerprint of everything that decides what happens next, to compare two runs of the
    /// game: equal inputs must leave equal fingerprints
    pub fn checksum(&self) -> u64 {
        let mut h = Fnv::new();
        h.f32(self.time);
        h.u64(self.rng);
        // Only a game with a rule that draws from it has its draws (older recordings sum as they did)
        if self.fear_and_stealth || self.heard_reaction || self.original_terrorists || self.fear_reactions {
            h.u64(self.fear_rng);
        }
        h.u32(self.culling as u32 + 2 * self.frozen as u32);
        for p in self.players.iter().filter(|p| p.active) {
            h.v3(p.player.pos);
            h.f32(p.player.vel_y);
            h.u32(p.player.on_ground as u32);
            h.u32(p.player.crouched as u32);
            match p.peek {
                None => h.u32(0),
                Some(k) => {
                    h.u32(1 + k.right as u32 + 2 * k.crouched as u32 + 4 * k.returning as u32);
                    h.f32(k.frame);
                }
            }
            if let Some(c) = p.climbing {
                h.v3(c.from);
                h.v3(c.to);
                h.f32(c.start);
                if let Some(l) = c.ledge {
                    h.f32(l.done);
                    h.f32(l.lift);
                }
            }
            if let Some(l) = p.ladder {
                h.u32(1 + l.index as u32 + 1024 * l.going_up as u32);
                h.f32(l.lateral);
                match l.phase {
                    Phase::Mount { from, to, start } => { h.u32(1); h.v3(from); h.v3(to); h.f32(start); }
                    Phase::On { y } => { h.u32(2); h.f32(y); }
                    Phase::Off { from, to, start, end } => { h.u32(3 + (end == End::Top) as u32); h.v3(from); h.v3(to); h.f32(start); }
                }
            }
            for v in [p.aim.angle, p.aim.from, p.aim.to, p.aim.since, p.aim.growth] {
                h.f32(v);
            }
            h.u32(p.aim.pace as u32 + 8 * p.aim.crouched as u32 + 16 * p.aim.started as u32 + ((p.aim.look as u32) << 16));
            h.u32(p.ammo);
            h.u32(p.reserve);
            h.opt_f32(p.reload_until);
            if !p.arms.held.is_empty() {
                h.u32(p.arms.current as u32 + 4 * p.arms.burst as u32 + 64 * p.arms.down as u32);
                for (h_, (a, r)) in p.arms.held.iter().zip(p.carried()) {
                    h.u32(a + (r << 12) + ((h_.mode as u32) << 28));
                }
            }
            // What decides the next press of the fire mode key, when something does: the latch, the brain's last ask and the
            // draw's lock (a game at rest, and one before the rule, sums as it did)
            if self.fire_select {
                let drawing = p.arms.draw_until > self.time;
                let bits = p.fire_key as u32 | (p.brain_pressed as u32) << 1 | (drawing as u32) << 2;
                // The implicit gun's own mode, its burst and its trigger, when it is not at rest in auto (in auto the
                // trigger's last state decides nothing), in the bits above the key's three, so that no two states share a word
                let bare = if p.arms.held.is_empty() {
                    (if p.arms.bare != Mode::Auto { 1 + p.arms.bare as u32 + 64 * p.arms.down as u32 } else { 0 }) + 8 * p.arms.burst as u32
                } else {
                    0
                };
                let word = bits | bare << 3;
                if word != 0 {
                    h.u32(word);
                    if drawing {
                        h.f32(p.arms.draw_until);
                    }
                }
            }
            h.f32(p.next_shot);
            h.f32(p.flash_until);
            h.u32(p.kills);
            h.u32(p.side.map_or(0, |s| 1 + s.index() as u32));
            h.u32(p.joined);
            h.f32(p.hp);
            h.opt_f32(p.respawn_at);
            h.u32(p.deaths);
            match p.hit {
                None => h.u32(0),
                Some(s) => { h.u32(1); h.bytes(s.motion.as_bytes()); h.f32(s.start); }
            }
            h.u32(p.equipped_grenade as u32);
            h.u32(p.grenades_left);
            h.u32(p.gear.current as u32);
            for n in p.grenade_counts() {
                h.u32(n);
            }
            h.opt_f32(p.charge_from);
            match p.throw {
                None => h.u32(0),
                Some(t) => { h.u32(1); h.f32(t.start); h.f32(t.charge); h.u32(t.thrown as u32); }
            }
            h.u32(p.current_room.map_or(u32::MAX, |r| r as u32));
        }
        h.u32(self.counting as u32);
        h.opt_f32(self.opened);
        for p in &self.round {
            h.u32(p.who.slot as u32);
            h.u32(p.who.joined);
            h.u32(p.side.map_or(0, |s| 1 + s.index() as u32) + 4 * p.left as u32 + 8 * (p.end == Ending::Killed) as u32);
            for v in [p.stats.kills, p.stats.fired, p.stats.hits, p.stats.taken] {
                h.u32(v);
            }
            match p.killed_by {
                None => h.u32(u32::MAX),
                Some(o) => { h.u32(o.slot as u32); h.u32(o.joined); }
            }
        }
        for t in &self.thrown {
            let g = &t.grenade;
            h.u32(t.by.slot as u32);
            h.u32(t.by.joined);
            // The side it was thrown from says whom it may hurt
            h.u32(t.side.map_or(0, |s| 1 + s.index() as u32));
            h.v3(g.pos);
            h.v3(g.vel);
            h.f32(g.fuse);
            h.f32(g.spin);
            h.u32(g.at_rest as u32);
            h.u32(t.def.as_ref().map_or(0, |d| 1 + d.class as u32));
        }
        for n in &self.npcs {
            h.v3(n.pos);
            h.f32(n.floor);
            h.f32(n.yaw);
            h.f32(n.health.hp);
            h.u32(u32::from(n.health.limit) | u32::from(n.health.wounds) << 8 | u32::from(n.health.leg_wounds) << 16);
            h.u32(n.aiming as u32 + 2 * n.walking as u32);
            // Only a character playing a leg clip of the pace rule has it summed (older recordings sum as they did)
            if let Some(legs) = n.legs {
                h.u32(1 + terrorist::LEG_MOTIONS.iter().position(|&l| l == legs).unwrap_or(0) as u32);
            }
            h.f32(n.last_shot);
            // Only a game with the hostage flash has a stunned hostage (older recordings sum as they did)
            if self.hostage_flash {
                h.f32(n.stunned_until);
            }
            // Only a game whose bodies walk against their own rooms has a room kept for each (older recordings sum as they did)
            if self.body_rooms {
                h.u64(n.walk_rooms.digest());
            }
            if let Some(m) = &n.mind {
                // Only a game with effective flashes has a blinded terrorist (as above)
                if self.effective_flashes {
                    h.f32(m.stunned_until);
                }
                h.u32(m.target.map_or(u32::MAX, |t| t as u32));
                h.f32(m.seen_at);
                h.f32(m.aim.angle);
                h.u32(m.ammo + (m.magazines << 16));
                h.opt_f32(m.reload_until);
                h.f32(m.next_shot);
                // Under the rule its gun's mode and the key's latch decide its next shot
                if self.fire_select {
                    // A gun not yet set is set from the option on its next tick: it sums as the mode it will take, apart from
                    // every gun already set, so that the same gun set to another mode on that tick does not sum alike
                    let pending = m.fire.is_none().then(|| n.weapon.and_then(|w| self.characters.as_ref()?.weapons.get(w)).map(|(_, w)| self.start_modes.of(w, true, self.start_global))).flatten();
                    let code = match (m.fire, pending) {
                        (Some(Mode::Auto), _) | (None, None) => 0,
                        (Some(f), _) => 1 + f as u32,
                        (None, Some(f)) => 16 + 1 + f as u32,
                    };
                    let word = code + 8 * m.fire_key as u32;
                    if word != 0 {
                        h.u32(word);
                    }
                }
                h.u32(m.path.len() as u32);
                h.u32(m.threat as u32 + 8 * m.active.map_or(0, |k| k as u32 + 1));
                // Only a game with the fear reactions has a panic (older recordings sum as they did)
                if self.fear_reactions {
                    h.u32(m.fear_checked as u32 + 2 * m.panic.map_or(0, |p| p.level as u32) + 8 * m.running().is_some() as u32);
                }
            }
            match n.health.state {
                combat::NpcState::Idle => h.u32(0),
                combat::NpcState::Reacting { motion, start } => { h.u32(1); h.bytes(motion.as_bytes()); h.f32(start); }
                combat::NpcState::Dead { motion, start } => { h.u32(2); h.bytes(motion.as_bytes()); h.f32(start); }
            }
        }
        // A door with no aim is hashed as before aims were kept, so older recordings match
        for (i, s) in self.door_states.iter().enumerate() {
            // A repeating animation is in the hash only under the rule that moves it
            let repeating = self.doors.get(i).is_some_and(|d| d.anim.is_some());
            if repeating && !self.animated_doors {
                continue;
            }
            h.f32(s.open);
            h.u32(s.opening as u32 + if s.aim.is_some() { 2 } else { 0 });
            if let Some(a) = s.aim {
                h.f32(a);
            }
            if repeating {
                h.u32(s.still as u32 + 2 * s.loop_on as u32);
            }
            // A leaf held by a man in its way, and for how long it still waits
            if s.blocked {
                h.u32(1);
                h.opt_f32(s.wait);
            }
        }
        if self.auto_doors {
            for &p in &self.touchplate_pressed {
                h.u32(p as u32);
            }
        }
        for b in &self.broken_at {
            h.opt_f32(*b);
        }
        h.0
    }

    /// A line of the status message for `slot`: the cheat words' messages
    pub fn announce_to(&mut self, slot: usize, text: &str) {
        if self.players.get(slot).is_some() {
            self.announce(slot, text, 2.0);
        }
    }

    fn announce(&mut self, slot: usize, text: &str, seconds: f32) {
        self.players[slot].message = (text.to_string(), self.time + seconds);
    }

    /// A status line about someone falling: only when `fall_lines` is on
    fn say_fall(&mut self, slot: usize, text: &str, seconds: f32) {
        if self.fall_lines {
            self.announce(slot, text, seconds);
        }
    }

    fn surface_of(&self, material: Option<usize>) -> Surface {
        material.and_then(|m| self.level.materials.materials.get(m)).map_or(Surface::Concrete, |m| Surface::classify(&m.filename))
    }

    /// Make this what is solid in the world, if it is not already
    fn set_applied_rooms(&mut self, wanted: Option<Vec<SolidRoom>>) {
        if wanted != self.applied_rooms {
            self.world.set_solid_rooms(wanted.as_deref());
            self.applied_rooms = wanted;
        }
    }

    /// What is solid to one player is what moves and shoots them
    fn use_rooms_of(&mut self, slot: usize) {
        if self.players[slot].collision_rooms != self.applied_rooms {
            let wanted = self.players[slot].collision_rooms.clone();
            self.set_applied_rooms(wanted);
        }
    }

    /// What everyone's rooms add up to, for what belongs to no one: grenades in the air. When
    /// anyone has the whole level solid, so has it.
    fn apply_union_rooms(&mut self) {
        let mut all: Vec<SolidRoom> = Vec::new();
        let mut any = false;
        let mut whole = false;
        for p in self.players.iter().filter(|p| p.active) {
            any = true;
            match &p.collision_rooms {
                None => whole = true,
                Some(rooms) => all.extend(rooms.iter().cloned()),
            }
        }
        let wanted = if !any || whole { None } else { Some(all) };
        self.set_applied_rooms(wanted);
    }

    /// Where a walking body's room is after it moved from `from` to `to`: with the level's `.sht`, the area it is
    /// followed in, moved on by the links it crosses (`Sht::follow_area`, as a man's view is followed); without it, the
    /// room beyond each portal of its room that the step crosses (`Visibility::room_reached`). Placed where it
    /// stands, by the floor under it or the room that holds it, the first time. Nothing else changes its room.
    pub(crate) fn advance_body(visibility: &Visibility, level: &Map, sht: Option<&crate::sht::Sht>, state: &mut WalkRooms, from: V3, to: V3) {
        match sht {
            Some(sht) => {
                state.followed = sht.follow_area(state.followed.or_else(|| sht.follow_area(None, from)), to);
                state.room = state.followed.and_then(|((r, _), _)| sht.rooms.get(r)?.number()).filter(|&n| visibility.is_room(n)).or(state.room);
            }
            None => {
                let held = |p: V3| level.rooms.locate([p[0], p[1] + 10.0, p[2]], None).and_then(|i| visibility.number_of(i));
                state.room = match state.room {
                    Some(room) => Some(visibility.room_reached(room, from, to)),
                    None => held(to),
                };
            }
        }
    }

    /// What stops a terrorist or a hostage standing at `feet`: its room (`WalkRooms`), the rooms its portals lead to
    /// beyond the portals, and the rooms it is well inside, as `track_rooms` works that out for a player. The whole
    /// level where it is in no room, or with culling off.
    pub(crate) fn rooms_of_body(visibility: &Visibility, level: &Map, world: &CollisionWorld, sht: Option<&crate::sht::Sht>, culling: bool, feet: V3, state: &mut WalkRooms) -> Option<Vec<SolidRoom>> {
        if !culling {
            return None;
        }
        if state.room.is_none() {
            Self::advance_body(visibility, level, sht, state, feet, feet);
        }
        let probe = [feet[0], feet[1] + 10.0, feet[2]];
        let player_rooms = visibility.player_rooms(level, probe, None);
        // Standing on no floor of the level's `.sht` (and held by no portal's room yet) it has no room of its own: the rooms that
        // hold it stand in, as for a player with nothing else to go by
        let starts = state.room.map_or_else(|| player_rooms.clone(), |room| vec![room]);
        if starts.is_empty() {
            return None;
        }
        let eye = [feet[0], feet[1] + world.params().eye_height, feet[2]];
        Some(visibility.solid_rooms(level, &starts, &player_rooms, &[probe, eye]))
    }

    /// Makes `wanted` what is solid in `world` (as `set_applied_rooms`, which `applied` says is now the case), and
    /// gives back what was, to be put back with `leave_rooms`. It does nothing when `wanted` is what `applied` already
    /// says: faces added to the world after that set was made (only tests do) need `CollisionWorld::set_solid_rooms`
    /// called again by whoever adds them. While it is in force the floors of the rooms left out hold no one up
    /// (`CollisionWorld::set_floors_follow_rooms`): a body stands only on the floors of its own rooms.
    pub(crate) fn enter_rooms(world: &mut CollisionWorld, applied: &mut Option<Vec<SolidRoom>>, wanted: Option<Vec<SolidRoom>>) -> Option<Vec<SolidRoom>> {
        world.set_floors_follow_rooms(true);
        Self::swap_rooms(world, applied, wanted)
    }

    /// Walks `npc` by `d` over `dt` against the walls and floors of the rooms it stands in (`rooms_of_body`), then puts
    /// back what was solid: where it comes to, and the floor under that spot in those same rooms
    pub(crate) fn walk_in_own_rooms(world: &mut CollisionWorld, applied: &mut Option<Vec<SolidRoom>>, visibility: &Visibility, level: &Map, sht: Option<&crate::sht::Sht>, culling: bool, area_floors: bool, npc: &mut Npc, d: [f32; 2], dt: f32) -> (V3, Option<f32>) {
        let from = [npc.pos[0], npc.floor, npc.pos[2]];
        let own = Self::rooms_of_body(visibility, level, world, sht, culling, from, &mut npc.walk_rooms);
        // On a level with its `.sht` the body stands on its area's floors, as the original's mover finds them
        // (`Sim::area_floors`): its walls are still those of its own rooms
        let area = sht.filter(|_| area_floors).and_then(|sht| Some((sht, npc.walk_rooms.area().or_else(|| sht.area_of(from))?)));
        if let Some((sht, mut at)) = area {
            let before = Self::enter_rooms(world, applied, own);
            let mut body = crate::collision::Player { on_ground: true, ..crate::collision::Player::new(from) };
            world.step_body_floored(&mut body, d, characters::FALL_RADIUS, &mut at, |at, was, to| sht.mover_floor(at, was, to));
            Self::leave_rooms(world, applied, before);
            // The area it was found in is the one it is followed in from here
            npc.walk_rooms.followed = Some((at, body.pos));
            return (body.pos, Some(body.pos[1]));
        }
        let before = Self::enter_rooms(world, applied, own);
        let to = characters::walk_body(world, npc, d, dt);
        let floor = world.ground_at(to[0], to[2], npc.floor + nav::STEP);
        Self::leave_rooms(world, applied, before);
        (to, floor)
    }

    /// Puts back what `enter_rooms` gave
    pub(crate) fn leave_rooms(world: &mut CollisionWorld, applied: &mut Option<Vec<SolidRoom>>, before: Option<Vec<SolidRoom>>) {
        Self::swap_rooms(world, applied, before);
        world.set_floors_follow_rooms(false);
    }

    fn swap_rooms(world: &mut CollisionWorld, applied: &mut Option<Vec<SolidRoom>>, wanted: Option<Vec<SolidRoom>>) -> Option<Vec<SolidRoom>> {
        if wanted == *applied {
            return wanted;
        }
        world.set_solid_rooms(wanted.as_deref());
        std::mem::replace(applied, wanted)
    }

    /// What is solid to a grenade at `at` (`thrown_collision`), as to someone standing there (see
    /// `track_rooms`): the rooms whose floor is under it, whole (the rooms that hold it where no
    /// floor is near), the rooms their portals lead to beyond the portals, and the rooms it is
    /// well inside; the whole level where no room claims it. Neither where the players are nor
    /// culling changes it.
    fn thrown_rooms(&self, at: V3) -> Option<Vec<SolidRoom>> {
        let around = self.visibility.player_rooms(&self.level, at, None);
        let floors: Vec<u32> = self.world.floor_rooms(at).into_iter().filter(|&n| self.visibility.is_room(n)).collect();
        let starts = if floors.is_empty() { &around } else { &floors };
        (!starts.is_empty()).then(|| self.visibility.solid_rooms(&self.level, starts, &around, &[at]))
    }

    /// Run the game for one tick. `inputs` has what each player slot did; a slot with no input
    /// does nothing.
    pub fn tick(&mut self, inputs: &[Input], dt: f32) -> Vec<Event> {
        // What was made since the last tick goes first
        let mut ev: Vec<Event> = std::mem::take(&mut self.queued);
        self.people_events.clear();
        self.player_hits.clear();
        self.hits_taken.clear();
        self.bullet_kills.clear();
        // The mission is won or lost: play is over. Nothing moves, fires or counts, so nothing
        // after it can change the outcome or the score.
        if self.rules.as_ref().is_some_and(|r| r.ended.is_some()) {
            // Only the clock runs, for the steps and the banner that wait on it
            self.time += dt;
            // No input is read any more, so a trigger held at the end would stay held: the
            // full-auto sound and the firing pose would run on under the banner
            for p in &mut self.players {
                p.gun_trigger = false;
            }
            return ev;
        }
        let timed = std::time::Instant::now();
        let none = Input::default();
        let slots: Vec<usize> = (0..self.players.len()).filter(|&i| self.players[i].active).collect();
        // A dead or frozen player does nothing but look where they were looking
        let mut given: Vec<Input> = (0..self.players.len()).map(|i| inputs.get(i).copied().unwrap_or(none)).collect();
        for &i in &slots {
            let p = &self.players[i];
            if p.respawn_at.is_some() || self.frozen {
                given[i] = Input { yaw: p.look.0, pitch: p.look.1, ..none };
            }
        }
        let input_of = |i: usize| given[i];

        // Keys pressed since the last tick
        for &i in &slots {
            let input = input_of(i);
            let controlled = input.observer.is_none();
            let p = &mut self.players[i];
            p.controlled = controlled;
            p.look = (input.yaw, input.pitch);
            // Where the body faces for men passing it: as it last walked, while the view flies free
            if controlled {
                p.people.facing = Some(dequantize(input.yaw));
            }
            if controlled {
                // Control returns: the player drops in from wherever the view was
                if let Some(o) = p.last_observer.take() {
                    p.player = Player::new([o[0], o[1] - self.eye_height, o[2]]);
                    if self.floor_stand_safe {
                        p.last_stand = None;
                    }
                }
            } else {
                p.last_observer = input.observer;
            }
            if input.toggle_culling {
                self.culling = !self.culling;
            }
            let mut reset_item_zoom = false;
            let p = &mut self.players[i];
            let had_grenade = p.equipped_grenade;
            if input.gun && p.throw.is_none() {
                // Back to the gun, or with it out already, to the other one
                p.equipped_grenade = false;
                p.charge_from = None;
                let switched = !had_grenade && controlled;
                if switched {
                    p.switch_gun(self.time, self.gun_handling);
                }
                reset_item_zoom |= had_grenade || switched;
            }
            let announce = self.fire_mode_announce;
            if self.fire_select {
                // A brain does not ask on two ticks in a row, whether the body took it or not
                p.brain_pressed = input.firemode;
                // A key let go is let go, busy or not; the latch holds a press until then
                if !input.firemode {
                    p.fire_key = false;
                }
                // A brain's key cuts a burst under way short, with the trigger let go, whatever the body does with it
                if p.ai_played && input.firemode && !input.fire {
                    p.arms.burst = 0;
                }
                if controlled && !p.equipped_grenade {
                    // The key is read only while the man is not busy, and steps once for each press
                    let busy = input.fire || p.arms.draw_until > self.time || p.reload_until.is_some() || input.reload || p.throw.is_some()
                        || input.use_key || p.use_holding || !p.player.on_ground || p.ladder.is_some() || p.climbing.is_some()
                        || input.grenade || input.gun;
                    if !busy && input.firemode && !p.fire_key {
                        p.fire_key = true;
                        if let Some(mode) = p.cycle_mode(true).filter(|_| announce) {
                            self.announce(i, &format!("FIRE MODE: {}", mode.name()), 1.0);
                        }
                    }
                }
            } else if input.firemode && controlled && !p.equipped_grenade {
                if let Some(mode) = p.cycle_mode(false).filter(|_| announce) {
                    self.announce(i, &format!("FIRE MODE: {}", mode.name()), 1.0);
                }
            }
            let p = &mut self.players[i];
            if input.grenade && controlled && p.throw.is_none() && p.reload_until.is_none() {
                // With one out, the key takes out the next type; else the first they have
                p.pick_grenade(had_grenade);
                p.charge_from = None;
                p.equipped_grenade = true;
                reset_item_zoom = true;
                if p.grenades_left == 0 {
                    self.announce(i, "NO GRENADES", 1.0);
                } else if let Some(name) = p.grenade_label().filter(|_| p.gear.items.len() > 1) {
                    self.announce(i, &name, 1.0);
                }
            }
            if self.weapon_zooms && reset_item_zoom {
                self.reset_zoom(i);
            }
            let p = &mut self.players[i];
            // Reload: takes time, then fills the magazine from the reserve
            if input.reload && controlled && !p.equipped_grenade && p.reload_until.is_none() && p.ammo < p.arms.magazine(self.magazine) && p.reserve > 0 {
                p.reload_until = Some(self.time + RELOAD_SECONDS);
                // By the original's hearing its magazine sound is weapon handling made by an
                // operative, which every ear leaves out as the world's own noise; only a trigger
                // plan's `Sound` word may notice it
                let (at, mag) = (p.player.pos, p.arms.weapon().and_then(|w| w.mag_sound.clone()).unwrap_or_else(|| "C_SBMAG1.WAV".to_string()));
                let range = self.range_or(&mag, hearing::SOURCE_RANGE);
                use hearing::Kind;
                self.emit(at, Kind::Environment.bit() | Kind::Combat.bit() | Kind::Footstep.bit(), hearing::Side::Operative, range, None);
            }
            let p = &mut self.players[i];
            // The trigger fires the gun, unless a grenade is out
            p.gun_trigger = input.fire && !p.equipped_grenade && p.climbing.is_none() && p.ladder.is_none()
                && !(self.fire_select && p.arms.mode().unwrap_or(p.arms.bare) == Mode::Safety);
            if self.gun_handling {
                // The aim assist is the input's own (a frame gives it to the man the player plays, on a pad, and a recording keeps it)
                p.assist = assist::dequantize(input.assist);
                // And so are the scope presses: a man's input is the only way his scope moves besides his own AI's
                if controlled && input.zoom != 0 {
                    self.apply_zoom_bits(i, input.zoom);
                }
            }
        }
        self.time += dt;

        for &i in &slots {
            if self.respawn && self.players[i].respawn_at.is_some_and(|t| self.time >= t) {
                self.respawn(i);
            }
            let p = &mut self.players[i];
            if p.respawn_at.is_none() && p.hit.is_some_and(|h| self.time - h.start >= FLINCH_SECONDS) {
                p.hit = None;
            }
        }

        for &i in &slots {
            let input = input_of(i);
            let alive = self.players[i].respawn_at.is_none();
            let can_use = alive && input.observer.is_none() && self.players[i].climbing.is_none();
            if self.locked_doors || self.mission_objects {
                let rising = input.use_key && !self.players[i].was_use;
                if rising && can_use {
                    if self.players[i].ladder.is_some() {
                        self.use_on_ladder(i);
                    } else if !self.use_hostage(i, forward(input.look().0, input.look().1)) {
                        self.use_door(i, forward(input.look().0, input.look().1), &mut ev);
                    }
                }
                let moving = input.forward || input.back || input.left || input.right || self.players[i].moved_speed > 0.0;
                let held_use = input.use_key && can_use && self.players[i].ladder.is_none();
                self.players[i].use_holding = self.step_use_hold(i, held_use, moving, dt, &mut ev);
            } else if input.use_key && input.observer.is_none() && self.players[i].climbing.is_none() {
                if self.players[i].ladder.is_some() {
                    self.use_on_ladder(i);
                } else if !self.use_hostage(i, forward(input.look().0, input.look().1)) {
                    self.use_door(i, forward(input.look().0, input.look().1), &mut ev);
                }
            }
            self.players[i].was_use = input.use_key;
        }
        self.tick_pending_bombs(&mut ev);
        self.tick_zooms(dt);
        self.step_touchplates(&mut ev);

        // Doors move, and the collision and the portals follow. Without free doors, a door
        // aimed part of the way goes all the way, as it was heading.
        if !self.free_doors {
            for s in &mut self.door_states {
                s.aim = None;
            }
        }
        self.leaves_moved.clear();
        let sealed = self.portal_lines && !self.adoors_open;
        let mut bodies: Option<Vec<V3>> = None;
        for i in 0..self.doors.len().min(self.door_states.len()) {
            // A sealed leaf stays shut, whoever heads it open
            if sealed && self.doors[i].sealed() {
                self.door_states[i].head(false);
                self.door_states[i].aim = None;
            }
            // A repeating animation stands still without the rule
            if self.doors[i].anim.is_some() && !self.animated_doors {
                continue;
            }
            let now = self.door_states[i];
            let mut next = now;
            let moved = next.advance(&self.doors[i], dt);
            // A sliding door (never an animated object) is held by a man ahead of its leaf
            let mut gate = (false, false, None);
            if self.animated_doors && !self.doors[i].anim.is_some_and(|a| a.object) && (moved || next.opening != now.opening) {
                let bodies = bodies.get_or_insert_with(|| self.solid_bodies());
                gate = self.leaf_gate(i, &now, &next, bodies, dt);
            }
            let (hold, blocked, wait) = gate;
            if hold {
                // Held where it stands; an oscillation that reached an end has turned round all the same
                let s = &mut self.door_states[i];
                s.opening = next.opening;
                s.blocked = blocked;
                s.wait = wait;
            } else {
                self.door_states[i] = DoorState { blocked, wait, ..next };
                if moved {
                    self.world.set_door_open(i, next.open);
                    self.leaves_moved.push((i, now.open, next.open));
                }
            }
        }
        self.move_door_glass();
        for d in &self.doors {
            if let Some(p) = d.portal {
                let shut = crate::door::portal_shut(&self.doors, &self.door_states, p);
                if self.blocked_portals[p] != shut {
                    self.doors_moved = self.time;
                }
                self.blocked_portals[p] = shut;
            }
        }
        // Finish a reload
        for &i in &slots {
            let p = &mut self.players[i];
            if p.reload_until.is_some_and(|t| self.time >= t) {
                let take = (p.arms.magazine(self.magazine) - p.ammo).min(p.reserve);
                p.ammo += take;
                p.reserve -= take;
                p.reload_until = None;
                self.gadgets.bar_done = Some((i, crate::action_bar::ActionId::Reload, self.time));
            }
        }
        // Injury reactions end and the character goes back to idling; a fall ends and, with
        // `corpse_settle`, the body rests on what is under it
        if let Some(chars) = &self.characters {
            let (sht, strips) = (self.sht.as_ref(), self.fall_floor_room);
            let falls = self.fall_clock();
            // Without the level's strips a falling head is held off the walls by the world's own faces, which are
            // the walls of the body's own rooms (`body_rooms`) as it falls
            let own_walls = self.body_rooms && sht.filter(|_| strips).is_none();
            for npc in self.npcs.iter_mut() {
                let falling = match npc.health.state {
                    combat::NpcState::Dead { motion, start } => characters::fall_frame(npc, self.time, start, falls) <= chars.frames(motion),
                    _ => false,
                };
                let own = (own_walls && falling).then(|| Sim::rooms_of_body(&self.visibility, &self.level, &self.world, sht, self.culling, [npc.pos[0], npc.floor, npc.pos[2]], &mut npc.walk_rooms));
                let before = own.map(|rooms| Sim::enter_rooms(&mut self.world, &mut self.applied_rooms, rooms));
                let world = &self.world;
                let push = |a: V3, b: V3, r: f32, h: f32| fall_push(world, sht, strips, a, b, r, h);
                match npc.health.state {
                    combat::NpcState::Reacting { motion, start } if (self.time - start) * 30.0 >= chars.frames(motion) => {
                        npc.health.state = combat::NpcState::Idle;
                    }
                    combat::NpcState::Dead { motion, start } if self.corpse_settle && !npc.rested && characters::fall_frame(npc, self.time, start, falls) >= chars.frames(motion) => {
                        npc.rested = true;
                        characters::rest_on_floor(chars, &self.world, npc);
                    }
                    // Falling, its head is held off the walls
                    combat::NpcState::Dead { .. } => {
                        characters::hold_off_walls(chars, &push, npc, self.time, falls);
                    }
                    _ => {}
                }
                if let Some(before) = before {
                    Sim::leave_rooms(&mut self.world, &mut self.applied_rooms, before);
                }
            }
            let world = &self.world;
            let push = |a: V3, b: V3, r: f32, h: f32| fall_push(world, sht, strips, a, b, r, h);
            // The players who fell the same: their bodies lie where they are
            for slot in 0..self.players.len() {
                let Some(mut body) = self.fallen(slot) else { continue };
                if characters::hold_off_walls(chars, &push, &mut body, self.time, falls) {
                    let p = &mut self.players[slot];
                    p.player.pos = body.pos;
                    p.fall = body.fall;
                }
            }
        }

        // A teammate stepping aside walks back along his way, in place of his own input
        let mut moved_keys: Vec<usize> = Vec::new();
        if self.human_collision {
            self.people_tick_start();
        }
        for &i in &slots {
            let mut input = input_of(i);
            if self.human_collision {
                // His collision as last turned off or on takes effect at his own move
                self.people_apply_pending(people::Who::Player(i));
                // Where a man steps aside goes by what is solid to him
                if input.observer.is_none() {
                    self.use_rooms_of(i);
                }
                input = self.yield_input(i, input);
                if input.forward || input.back || input.left || input.right {
                    moved_keys.push(i);
                }
            }
            if input.observer.is_none() {
                let (yaw, pitch) = input.look();
                let (forward_cam, right_cam) = (forward(yaw, pitch), right(yaw));
                self.use_rooms_of(i);
                self.move_player(i, &input, dt, right_cam);
                self.landing_sound(i, &mut ev);
                if self.players[i].respawn_at.is_none() && self.players[i].climbing.is_none() && self.players[i].ladder.is_none() {
                    self.throw_grenade(i, &input, forward_cam, right_cam, &mut ev);
                    self.shoot(i, forward_cam, &mut ev);
                }
            }
        }
        // The terrorists see the players where they have moved to, and fire
        // What the terrorists hear: the sounds of this tick, the players' shots and footsteps
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if p.active && p.controlled && p.respawn_at.is_none() {
                // Four steps a second, each as loud as the pace makes it
                let reach = terrorist::footstep_reach(p.aim.pace);
                let step = (self.time * 4.0).floor() != ((self.time - dt) * 4.0).floor();
                if self.fear_and_stealth {
                    // As the original's, a moving operative rolls whether it makes a noise, by its
                    // Stealth, only every few footsteps. Its footsteps here are ours: the step
                    // above, four a second, as the sim has no feet (see `original_ai::FootCounter`)
                    if step && p.aim.pace != aim::Pace::Stopped && p.player.on_ground && self.stealth_step(i) && reach > 0.0 {
                        self.noises.push((self.players[i].player.pos, reach, terrorist::Noise::Footstep));
                        self.emit(self.players[i].player.pos, hearing::Kind::Footstep.bit(), hearing::Side::Operative, (hearing::STEP_NEAR.min(reach), reach), None);
                    }
                } else if reach > 0.0 && step {
                    let at = p.player.pos;
                    self.noises.push((at, reach, terrorist::Noise::Footstep));
                    self.emit(at, hearing::Kind::Footstep.bit(), hearing::Side::Operative, (hearing::STEP_NEAR.min(reach), reach), None);
                }
            }
        }
        if self.fear_and_stealth {
            self.operatives_fear(dt);
        }
        let mut noises = std::mem::take(&mut self.noises);
        let door_sounds: Vec<String> = (0..self.doors.len()).flat_map(|i| [self.door_start_sound(i, true), self.door_start_sound(i, false)]).flatten().collect();
        noises.extend(ev.iter().filter_map(|e| {
            let (name, at, _) = e.sound_point()?;
            let noise = hearing::classify(name, &door_sounds);
            Some((at, hearing::reach(noise, self.reach_of(name)), noise))
        }));
        // The frame timing's parts (see `hitch`): the players' moves, bullets and collision up to here
        let mut timed = {
            crate::hitch::note(crate::hitch::Phase::SimPlayers, timed.elapsed());
            std::time::Instant::now()
        };
        let npc_from: Vec<V3> = if self.human_collision { self.npcs.iter().map(|n| [n.pos[0], n.floor, n.pos[2]]).collect() } else { Vec::new() };
        // A character stepping aside takes his step first: one whose step aside is over or refused runs his plan
        // this tick, one who stepped runs none of it
        if self.human_collision {
            self.npc_yields(&npc_from, dt);
        }
        self.terrorists(dt, &noises, &mut ev);
        crate::hitch::note(crate::hitch::Phase::SimTerrorists, timed.elapsed());
        timed = std::time::Instant::now();
        self.report_worked_objects(&mut ev);
        self.rules_tick(dt, &mut ev);
        if self.human_collision {
            self.npc_passes(&npc_from);
            self.people_tick(&moved_keys, dt);
        }

        self.apply_union_rooms();
        self.update_grenades(dt, &mut ev);
        for &i in &slots {
            self.track_rooms(i, input_of(i).observer);
        }
        self.apply_union_rooms();
        if self.pvp {
            let past = (0..self.players.len()).map(|i| self.seen(i, dt)).collect();
            self.past.push_back(past);
            while self.past.len() > PAST_TICKS {
                self.past.pop_front();
            }
        }
        crate::hitch::note(crate::hitch::Phase::SimRules, timed.elapsed());
        ev
    }

    /// What a living player's body is doing now, advancing its animation by `dt`. The
    /// animation is the one the others are shown (`net::animation`), from how the body moves.
    fn seen(&mut self, slot: usize, dt: f32) -> Option<Seen> {
        let now = self.time;
        let p = &self.players[slot];
        if !p.active || p.respawn_at.is_some() {
            self.animators.forget(slot);
            return None;
        }
        let (pos, crouched, yaw) = (p.player.pos, p.player.crouched, dequantize(p.look.0));
        let doing = crate::net::animation::Doing {
            throwing: p.throw.map(|t| (now - t.start) / THROW_SECONDS),
            reloading: p.reloading(now),
            firing: (p.gun_trigger && p.ammo > 0) || self.zoom_shouldered(slot),
            crouched,
            wounds: p.wounds,
            leg_wounds: p.leg_wounds,
        };
        let limp = p.leg_wounds > 0;
        let flinch = p.hit.map(|h| (h.motion, (now - h.start) * 30.0));
        let peek = p.peek;
        let lean = self.peek_offset(slot);
        let player = self.characters.as_ref().map(|c| &c.player);
        let frames = |m: movement::Movement| player.and_then(|pm| pm.get(m, crouched, limp)).map_or(1, |m| m.frames.max(1)) as f32;
        let (movement, frame) = self.animators.update(slot, pos, yaw, dt, doing, frames, self.speed_scale, ANIM_PACE);
        let hip_turn = self.animators.hip_turn(slot, yaw);
        let flinch = flinch.filter(|&(m, f)| f < self.characters.as_ref().map_or(0.0, |c| c.frames(m)));
        Some(Seen { feet: pos, crouched, limp, lean, yaw, movement, frame, hip_turn, reloading: doing.reloading, firing: doing.firing, flinch, peek, time: now })
    }

    /// What a player's body was doing `back` ticks ago (between ticks, if it is not a whole
    /// number: where they were and how far they leaned, between the two, and the rest as at the
    /// nearer tick), or what it does now if `back` is nothing. None if they were not standing then.
    fn seen_then(&self, slot: usize, back: f32) -> Option<Seen> {
        if back <= 0.0 || self.past.is_empty() {
            // Where they are now, animated as at the end of the last tick
            let now = self.seen_now(slot)?;
            let last = self.past.back().and_then(|t| t.get(slot).copied().flatten());
            return Some(last.map_or(now, |a| Seen { movement: a.movement, frame: a.frame, hip_turn: a.hip_turn, flinch: a.flinch, ..now }));
        }
        // The newest tick in `past` is the one just finished, which is as good as now
        let back = back.min((self.past.len() - 1) as f32);
        let newer = self.past.len() - 1 - back.floor() as usize;
        let at = |i: usize| self.past[i].get(slot).copied().flatten();
        let (newer_body, older_body) = (at(newer), newer.checked_sub(1).and_then(at));
        match (newer_body, older_body) {
            (Some(n), Some(o)) => {
                let f = back.fract();
                let mix = |a: V3, b: V3| [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * f);
                Some(Seen { feet: mix(n.feet, o.feet), lean: mix(n.lean, o.lean), ..if f < 0.5 { n } else { o } })
            }
            (Some(n), None) if back.fract() < 0.5 => Some(n),
            (None, Some(o)) if back.fract() >= 0.5 => Some(o),
            _ => None,
        }
    }

    /// Space or Backspace opens or closes the door the player is looking at. With the wall strips
    /// for ladders (`ladder_walls`) a door in reach goes first, and a ladder is looked for only when
    /// there is none, as the original's use key works an object before it looks for a ladder wall.
    /// With a line's ladders, a ladder in reach and faced goes first, unless a door is nearer (a
    /// ladder, like a door, is what use is for). Either goes before the climb onto a ledge.
    /// The door in `reach` that `(eye, look)` selects for manual use, lockpick, breach, or orders,
    /// excluding automatic doors under `auto_doors`
    pub fn usable_door_target(&self, eye: V3, look: V3, reach: f32) -> Option<usize> {
        door_target_within_ex(eye, look, &self.doors, &self.door_states, reach, self.auto_doors)
    }

    /// The door within use reach that `(eye, look)` selects, excluding automatic doors under `auto_doors`
    pub fn usable_door(&self, eye: V3, look: V3) -> Option<usize> {
        self.usable_door_target(eye, look, DOOR_REACH)
    }

    /// Evaluates every MAP touchplate against matching actors (including fallen bodies) and toggles
    /// attached doors on press (`false -> true`) and release (`true -> false`) edges
    fn step_touchplates(&mut self, ev: &mut Vec<Event>) {
        use crate::door::TouchFilter;
        if !self.auto_doors || self.touchplates.is_empty() {
            return;
        }
        if self.touchplate_pressed.len() != self.touchplates.len() {
            self.touchplate_pressed.resize(self.touchplates.len(), false);
        }
        let n_plates = self.touchplates.len();
        for pi in 0..n_plates {
            let filter = self.touchplates[pi].filter;
            let trigger: Option<SoundBy> = if filter == TouchFilter::Vehicle {
                None
            } else {
                let mut found = None;
                for slot in 0..self.players.len() {
                    let p = &self.players[slot];
                    if !p.active {
                        continue;
                    }
                    let feet = p.player.pos;
                    let eye = if p.respawn_at.is_none() && p.hp > 0.0 { self.eye(slot) } else { feet };
                    if self.touchplates[pi].contains_actor(feet, eye) {
                        found = Some(SoundBy::Player(slot));
                        break;
                    }
                }
                if found.is_none() && filter == TouchFilter::All {
                    for ni in 0..self.npcs.len() {
                        let n = &self.npcs[ni];
                        if n.removed {
                            continue;
                        }
                        let feet = [n.pos[0], n.floor, n.pos[2]];
                        let eye = if n.health.is_dead() {
                            feet
                        } else {
                            [n.pos[0], n.floor + self.world.params().eye(terrorist::kneels(n.stance)), n.pos[2]]
                        };
                        if self.touchplates[pi].contains_actor(feet, eye) {
                            found = Some(SoundBy::Npc(ni));
                            break;
                        }
                    }
                }
                found
            };
            let now_pressed = trigger.is_some();
            if now_pressed == self.touchplate_pressed[pi] {
                continue;
            }
            self.touchplate_pressed[pi] = now_pressed;
            let by = if now_pressed { trigger } else { None };
            let plate_name = self.touchplates[pi].name.clone();
            let attached = self.touchplates[pi].doors.clone();
            for di in attached {
                if di >= self.doors.len() || di >= self.door_states.len() {
                    continue;
                }
                if self.gadgets.blown.contains(&di) || (self.locked_doors && self.gadgets.jammed.contains(&di)) {
                    continue;
                }
                self.gadgets.locked.retain(|x| *x != di);
                let opening = self.press_door(di);
                if let Some(name) = self.door_start_sound(di, opening) {
                    self.play_door_sound_opt(di, name, by, ev);
                }
                ev.push(Event::Log(format!("t={:.2} touchplate {} -> door {} {}", self.time, plate_name, self.doors[di].name, if opening { "opening" } else { "closing" })));
            }
        }
    }

    /// Where every live, solid man stands (feet), for a door's leaf to be held by: the players and
    /// the characters who are alive. A body that is down never holds a leaf.
    fn solid_bodies(&self) -> Vec<V3> {
        let mut out: Vec<V3> = self.players.iter().filter(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0).map(|p| p.player.pos).collect();
        out.extend(self.npcs.iter().filter(|n| !n.removed && !n.health.is_dead()).map(|n| [n.pos[0], n.floor, n.pos[2]]));
        out
    }

    /// Where door `i`'s leaf meets live men as it goes from `now` to `next`, as (some man touches
    /// it, some man who touches it lies ahead of its motion). Only a sliding leaf is ever held: a
    /// turning one has no way to move along, so no one is ahead of it. A man touches the leaf when
    /// his cylinder does (`ACTOR_RADIUS`, `ACTOR_HEIGHT`, in map units, as the world's own), is in the
    /// door's room or across its portal, and is ahead when his centre is on the side of the leaf's
    /// centre it slides to, within a quarter turn of its way. The man who used the door counts as any.
    fn leaf_contacts(&self, i: usize, now: &DoorState, next: &DoorState, bodies: &[V3]) -> (bool, bool) {
        use crate::door::Motion;
        let d = &self.doors[i];
        let Motion::Slide { dir, .. } = d.motion else { return (false, false) };
        // The axis as the record has it, the other way going back
        let forward = if d.anim.is_some() { next.opening } else { next.target() >= now.open };
        let way = if forward { dir } else { [-dir[0], -dir[1], -dir[2]] };
        let middle = d.center(now.open);
        let (mut touches, mut ahead) = (false, false);
        for &b in bodies {
            if !self.world.leaf_touches_cylinder(i, now.open, b, crate::door::ACTOR_RADIUS, crate::door::ACTOR_HEIGHT) {
                continue;
            }
            if !d.rooms.is_empty() && !self.rooms_of(b).iter().any(|r| d.rooms.contains(r)) {
                continue;
            }
            touches = true;
            let (dx, dz) = (b[0] - middle[0], b[2] - middle[2]);
            let far = (dx * dx + dz * dz).sqrt();
            if far < 1e-6 {
                continue;
            }
            // The flat unit vector to him against the way as it is (not made a unit)
            let dot = (dx * way[0] + dz * way[2]) / far;
            if dot.clamp(-1.0, 1.0).acos() <= crate::door::BLOCK_ARC {
                ahead = true;
            }
        }
        (touches, ahead)
    }

    /// What holds door `i`'s leaf this tick, as (it holds, a man has held it, the seconds still to
    /// wait): a man ahead of it holds it, leaving the wait as it was. A man touching but not ahead
    /// lets it move, leaving both as they were. With no man touching it, a leaf that was held
    /// starts a wait of `BLOCK_WAIT` on its first such tick, counts this tick off it and holds
    /// while it is above 0; the tick it reaches 0 the leaf moves. A new block does not restart it.
    fn leaf_gate(&self, i: usize, now: &DoorState, next: &DoorState, bodies: &[V3], dt: f32) -> (bool, bool, Option<f32>) {
        let (touches, ahead) = self.leaf_contacts(i, now, next, bodies);
        if ahead {
            return (true, true, now.wait);
        }
        if touches {
            return (false, now.blocked, now.wait);
        }
        if !now.blocked {
            return (false, false, None);
        }
        let left = now.wait.unwrap_or(crate::door::BLOCK_WAIT) - dt;
        if left > 0.0 { (true, true, Some(left)) } else { (false, false, None) }
    }

    /// The loop sounds animated objects play: for each, the door's index, the sound's name, where
    /// it is (the object's place as it stands) and whether it is playing now
    pub fn door_loops(&self) -> Vec<(usize, &str, V3, bool)> {
        self.doors.iter().zip(&self.door_states).enumerate()
            .filter(|(_, (d, _))| !d.loop_sound.is_empty())
            .map(|(i, (d, s))| (i, d.loop_sound.as_str(), d.place([0.0; 3], s.open), s.loop_on && self.animated_doors))
            .collect()
    }

    /// What a use or a plate edge does to door `i`: see `DoorState::press`. Under `animated_doors`
    /// only; before, a repeating animation was no door and a press reversed it as any leaf.
    fn press_door(&mut self, i: usize) -> bool {
        if self.animated_doors {
            self.door_states[i].press(&self.doors[i])
        } else {
            let opening = !self.door_states[i].opening;
            self.door_states[i].head(opening);
            opening
        }
    }

    fn use_door(&mut self, slot: usize, forward_cam: V3, ev: &mut Vec<Event>) {
        let eye = self.eye(slot);
        let look = [forward_cam[0], forward_cam[1], -forward_cam[2]];
        let door = self.usable_door_target(eye, look, DOOR_REACH).filter(|&i| !self.door_sealed(i));
        let obj = if self.mission_objects { self.object_ahead(eye, look) } else { None };
        if let Some((index, end, near)) = self.ladder_target(slot) {
            let feet = self.players[slot].player.pos;
            let door_near = door.map(|i| {
                let c = self.doors[i].center(self.door_states[i].open);
                ((c[0] - feet[0]).powi(2) + (c[2] - feet[2]).powi(2)).sqrt()
            });
            let first = if self.ladders[index].strip.is_some() { door.is_none() && obj.is_none() } else { door_near.is_none_or(|d| near <= d) && obj.is_none_or(|(_, d)| near <= d) };
            if first {
                self.mount(slot, index, end, ev);
                return;
            }
        }
        // Doors and mission objects compete: nearest wins
        if let Some((oi, odist)) = obj {
            let door_dist = door.map(|i| {
                let d0 = dist3(eye, self.doors[i].center(0.0));
                let d1 = dist3(eye, self.doors[i].center(self.door_states[i].open));
                d0.min(d1)
            });
            if door_dist.is_none_or(|dd| odist < dd) {
                self.start_object_work(slot, oi, true, ev);
                return;
            }
        }
        match door {
            // A door that is locked: under `locked_doors`, holding use starts picking it
            Some(i) if self.locked_doors && self.gadgets.locked.contains(&i) && !self.gadgets.blown.contains(&i) => {
                self.start_lockpick(slot, i, ev);
            }
            // A door that is locked (older rule), jammed (once unlocked), or blown off does not work
            Some(i) if self.door_refused(i).is_some() => {
                let why = self.door_refused(i).unwrap_or_default();
                // A locked door rattles; nothing moves
                if self.door_sounds && self.gadgets.locked.contains(&i) && !self.gadgets.blown.contains(&i) {
                    self.play_door_sound(i, crate::door::LOCKED_SOUND.to_string(), SoundBy::Player(slot), ev);
                }
                self.announce(slot, why, 1.2);
            }
            // A door aimed part open counts as opening, so this closes it, all the way
            Some(i) => {
                let opening = self.press_door(i);
                if let Some(name) = self.door_start_sound(i, opening) {
                    self.play_door_sound(i, name, SoundBy::Player(slot), ev);
                }
                self.announce(slot, &format!("DOOR {}", if opening { "OPENING" } else { "CLOSING" }), 1.2);
                ev.push(Event::Log(format!("t={:.2} door {} {}", self.time, self.doors[i].name, if opening { "opening" } else { "closing" })));
            }
            None if self.start_climb(slot) => {}
            None => self.announce(slot, "NO DOOR IN REACH", 1.0),
        }
    }

    /// Aim door `door` at `amount` open (0..1) for the player in `slot`: it moves there and
    /// stops. Only with `free_doors`, for a player alive, and only the door in reach that the
    /// player looks at (`door_ahead`), not locked or blown off. The look is the one the player
    /// last had (`look`, set by the last tick's input), not this tick's as a use press reads, so
    /// a member who aims must have looked at the door on the tick before. Unlike a use press it
    /// does not check for a ladder, a climb or an observer: only the squad aims, for members it
    /// drives, who are none of those when they reach a door. A door started from shut makes its
    /// opening noise, as a use does; the noise and the log go out with the next tick. Whether
    /// it took.
    pub fn set_door_aim(&mut self, slot: usize, door: usize, amount: f32) -> bool {
        if !self.free_doors || !amount.is_finite() || door >= self.doors.len().min(self.door_states.len()) {
            return false;
        }
        if !self.players.get(slot).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0) {
            return false;
        }
        if self.door_ahead(slot) != Some(door) || self.door_refused(door).is_some() {
            return false;
        }
        let from_shut = self.door_states[door].closed();
        self.door_states[door].set_aim(amount);
        let state = self.door_states[door];
        if let Some(name) = Some(from_shut && state.opening).filter(|&b| b).and_then(|_| self.door_start_sound(door, true)) {
            let at = self.doors[door].center(state.open);
            self.queued.push(Event::Sound { name: name.clone(), at: Some(at), gain: 1.0, by: Some(SoundBy::Player(slot)) });
            self.emit_door(&name, at, SoundBy::Player(slot));
        }
        let d = &self.doors[door];
        self.queued.push(Event::Log(format!("t={:.2} door {} aimed {:.2}", self.time, d.name, state.aim.unwrap_or(amount))));
        true
    }

    /// What the use key would do for `slot` now, for the HUD's context icon, and whose action it is:
    /// the use key's own tests in their order (a ladder under them, a hostage in reach, a ladder
    /// nearer than any door, a door), the player's own; else, when `leads_team` (the player has a
    /// team with someone up), the door the crosshair is on within the order range, which the team
    /// would be ordered to act on. `forward_cam` is the look as the use key gets it.
    pub fn use_action(&self, slot: usize, forward_cam: V3, leads_team: bool) -> Option<(crate::hud_modern::UseAction, crate::hud_modern::Reach)> {
        use crate::hud_modern::{Reach, UseAction};
        let p = &self.players[slot];
        if p.respawn_at.is_some() || p.climbing.is_some() {
            return None;
        }
        if let Some(on) = p.ladder {
            let Phase::On { y } = on.phase else { return None };
            let l = &self.ladders[on.index];
            return (y >= l.top - 0.5 || y <= l.bottom + 0.5).then_some((UseAction::GetOffLadder, Reach::Own));
        }
        if let Some((_, care)) = self.hostage_in_reach(slot, forward_cam) {
            let action = if care == rules::Care::Following(slot) { UseAction::Stay } else { UseAction::TakeAlong };
            return Some((action, Reach::Own));
        }
        let eye = self.eye(slot);
        let look = [forward_cam[0], forward_cam[1], -forward_cam[2]];
        let door_action = |i: usize| if self.door_refused(i).is_some() { UseAction::LockedDoor } else if self.door_states[i].opening { UseAction::CloseDoor } else { UseAction::OpenDoor };
        let door = self.usable_door_target(eye, look, DOOR_REACH);
        if let Some((index, _, near)) = self.ladder_target(slot) {
            let feet = p.player.pos;
            let door_near = door.map(|i| {
                let c = self.doors[i].center(self.door_states[i].open);
                ((c[0] - feet[0]).powi(2) + (c[2] - feet[2]).powi(2)).sqrt()
            });
            // A door in reach goes before a wall ladder, as in `use_door`
            let first = if self.ladders[index].strip.is_some() { door.is_none() } else { door_near.is_none_or(|d| near <= d) };
            if first {
                return Some((UseAction::ClimbLadder, Reach::Own));
            }
        }
        if let Some(i) = door {
            return Some((door_action(i), Reach::Own));
        }
        if leads_team {
            return self.usable_door_target(eye, look, ORDER_REACH).map(|i| (door_action(i), Reach::Order));
        }
        None
    }

    /// The ladder a use press from `slot` would mount: the nearest one in reach that the player
    /// faces, from which end, and how far off. Only a player standing, alive and not already on
    /// a ladder or a ledge can.
    pub fn ladder_target(&self, slot: usize) -> Option<(usize, End, f32)> {
        let p = &self.players[slot];
        if p.ladder.is_some() || p.climbing.is_some() || p.respawn_at.is_some() || !p.player.on_ground {
            return None;
        }
        let yaw = dequantize(p.look.0).to_radians();
        let look = [-yaw.sin(), yaw.cos()];
        self.ladders.iter().enumerate().filter_map(|(i, l)| l.reachable(p.player.pos, look).map(|(e, d)| (i, e, d)))
            .min_by(|a, b| a.2.total_cmp(&b.2))
    }

    /// Whether a player other than `me` is on ladder `index` (alive and in the game)
    pub fn ladder_busy(&self, index: usize, me: usize) -> bool {
        self.players.iter().enumerate().any(|(i, p)| i != me && p.active && p.respawn_at.is_none() && p.ladder.is_some_and(|l| l.index == index))
    }

    /// Put a player on ladder `index` from `end`, if no one else is on it
    fn mount(&mut self, slot: usize, index: usize, end: End, ev: &mut Vec<Event>) {
        // A use press on a wall strip is not refused: nothing reserves it. (A team's follower waits
        // for the one ahead by its own rule, through `ladder_busy`, in its navigator.)
        if self.ladders[index].strip.is_none() && self.ladder_busy(index, slot) {
            self.announce(slot, "LADDER IN USE", 1.0);
            return;
        }
        let now = self.time;
        let l = &self.ladders[index];
        let p = &mut self.players[slot];
        let lateral = l.mount_lateral(p.player.pos);
        // The floor under the body where it hangs on a wall strip (the strip's own middle is not it)
        let floor_here = |y: f32| {
            let at = l.stand(y, lateral);
            self.world.ground_at(at[0], at[2], y + ladder::WALL_FLOOR_PROBE).unwrap_or(l.bottom)
        };
        let y = match (end, l.strip) {
            (End::Bottom, None) => p.player.pos[1].clamp(l.bottom, l.top),
            (End::Bottom, Some(_)) => p.player.pos[1].max(floor_here(p.player.pos[1])).min(l.ceiling()),
            (End::Top, None) => l.top - ladder::TOP_ENTRY,
            // From the top the body goes down as far as the mount motion takes it, never up
            (End::Top, Some(strip)) => (p.player.pos[1] - strip.mount_drop).max(floor_here(p.player.pos[1])).min(p.player.pos[1]),
        };
        let to = l.stand(y, lateral);
        // From the top a wall strip's climber is put behind it first, over its top
        let from = if end == End::Top && l.strip.is_some() {
            let behind = ladder::WALL_TOP_BEHIND;
            [l.mid[0] + l.along[0] * lateral - l.out[0] * behind, p.player.pos[1], l.mid[2] + l.along[1] * lateral - l.out[1] * behind]
        } else {
            p.player.pos
        };
        p.ladder = Some(OnLadder { index, phase: Phase::Mount { from, to, start: now }, lateral, going_up: end == End::Bottom });
        p.peek = None;
        p.player.crouched = false;
        p.throw = None;
        p.charge_from = None;
        ev.push(Event::Log(format!("t={:.2} ladder {} mounted from the {}", now, l.name, if end == End::Top { "top" } else { "foot" })));
        self.announce(slot, "LADDER", 1.0);
    }

    /// A use press on a ladder lets go, but only at either end
    fn use_on_ladder(&mut self, slot: usize) {
        let Some(on) = self.players[slot].ladder else { return };
        let Phase::On { y } = on.phase else { return };
        let l = &self.ladders[on.index];
        let end = if y >= l.top - 0.5 { End::Top } else if y <= l.bottom + 0.5 { End::Bottom } else { return };
        self.step_off(slot, end);
    }

    /// Begin stepping a player off a ladder onto the floor at `end`: to the spot beyond the lip or
    /// in front of the foot, nearer the ladder where that spot is not clear
    fn step_off(&mut self, slot: usize, end: End) {
        let Some(on) = self.players[slot].ladder else { return };
        let l = &self.ladders[on.index];
        let from = self.players[slot].player.pos;
        let mut to = None;
        for scale in [1.0, 1.4, 0.7, 0.4] {
            let mut spot = l.exit(end, on.lateral);
            let (cx, cz) = (l.mid[0] + l.along[0] * on.lateral, l.mid[2] + l.along[1] * on.lateral);
            spot[0] = cx + (spot[0] - cx) * scale;
            spot[2] = cz + (spot[2] - cz) * scale;
            let near = match (end, l.strip) {
                (End::Top, _) => l.top_floor,
                (End::Bottom, None) => l.bottom,
                // The floor under the body, where it hangs on a wall strip
                (End::Bottom, Some(_)) => self.world.ground_at(from[0], from[2], from[1] + ladder::WALL_FLOOR_PROBE).unwrap_or(l.bottom),
            };
            let Some(floor) = self.world.ground_at(spot[0], spot[2], near + self.world.params().step_up) else { continue };
            spot[1] = floor;
            if self.world.wall_clearance(&Player::new(spot)) >= -0.5 {
                to = Some(spot);
                break;
            }
        }
        // With nowhere clear, the plain spot (the walls give way as the body moves on)
        let to = to.unwrap_or_else(|| l.exit(end, on.lateral));
        self.players[slot].ladder = Some(OnLadder { phase: Phase::Off { from, to, start: self.time, end }, going_up: end == End::Top, ..on });
    }

    /// Carry a player on a ladder: onto it, up or down by the keys, and off it. Whether the
    /// body is on one (it is then moved by this and by nothing else).
    fn ladder_on(&mut self, slot: usize, input: &Input, dt: f32) -> bool {
        let now = self.time;
        let Some(on) = self.players[slot].ladder else { return false };
        if self.players[slot].respawn_at.is_some() {
            self.players[slot].ladder = None;
            return false;
        }
        let Some(l) = self.ladders.get(on.index) else {
            // The ladder is gone (the list was changed): let go
            self.players[slot].ladder = None;
            return false;
        };
        let (top, bottom, ceiling, is_strip) = (l.top, l.bottom, l.ceiling(), l.strip.is_some());
        let stand = |y: f32, l: &Ladder| l.stand(y, on.lateral);
        let mut speed = 0.0;
        let pos = match on.phase {
            Phase::Mount { from, to, start } => {
                let elapsed = now - start;
                if elapsed >= ladder::MOUNT_SECONDS {
                    self.players[slot].ladder = Some(OnLadder { phase: Phase::On { y: to[1] }, ..on });
                    to
                } else {
                    ladder::glide(from, to, elapsed, ladder::MOUNT_SECONDS)
                }
            }
            Phase::On { y } => {
                let dir = input.forward as i32 - input.back as i32;
                // On a wall strip the floor under the body is probed each tick (the strip's middle may
                // stand over another one), and a climb down ends with the feet under 40 over it
                let floor = if is_strip {
                    let at = self.ladders[on.index].stand(y, on.lateral);
                    self.world.ground_at(at[0], at[2], y + ladder::WALL_FLOOR_PROBE).unwrap_or(bottom)
                } else {
                    bottom
                };
                let foot_end = if is_strip { floor + ladder::WALL_FOOT_END } else { bottom };
                let ny = (y + dir as f32 * ladder::speed(self.ladder_run && input.run) * dt).clamp(floor.min(ceiling), ceiling);
                speed = (ny - y).abs() / dt.max(1e-4);
                let going_up = if dir != 0 { dir > 0 } else { on.going_up };
                self.players[slot].ladder = Some(OnLadder { phase: Phase::On { y: ny }, going_up, ..on });
                if dir > 0 && ny >= top {
                    self.step_off(slot, End::Top);
                } else if dir < 0 && ny <= foot_end {
                    self.step_off(slot, End::Bottom);
                }
                stand(ny, &self.ladders[on.index])
            }
            Phase::Off { from, to, start, .. } => {
                let elapsed = now - start;
                if elapsed >= ladder::DISMOUNT_SECONDS {
                    self.players[slot].ladder = None;
                    to
                } else {
                    ladder::glide(from, to, elapsed, ladder::DISMOUNT_SECONDS)
                }
            }
        };
        let p = &mut self.players[slot];
        p.player.pos = pos;
        p.player.vel_y = 0.0;
        p.player.on_ground = true;
        p.moved_speed = speed;
        true
    }

    /// The original's ledge climb: what a use press does when no object or ladder wall is in
    /// reach. A floor two body radii ahead, higher than a step and lower than 175, with the way to
    /// it clear (`CollisionWorld::ledge_ahead`), is climbed to by the motion of its band
    /// (`ledge::Band`); at a band's end nothing starts. Whether it began.
    /// Whether a use press of `slot` would start a ledge climb now: a ledge in its band ahead of the
    /// body's facing, the body on the ground and not climbing. The same test the press makes, for
    /// those that steer by it (a teammate whose way crosses a ledge).
    pub(crate) fn ledge_in_front(&self, slot: usize) -> bool {
        let p = &self.players[slot];
        if !self.ledge_climb || p.climbing.is_some() || p.respawn_at.is_some() || p.ladder.is_some() || !p.player.on_ground {
            return false;
        }
        let yaw = dequantize(p.look.0).to_radians();
        let facing = [-yaw.sin(), yaw.cos()];
        self.world.ledge_ahead(p.player.pos, facing, ladder::WALL_RADIUS, if self.ledge_measure { crate::ledge::DROP } else { 0.0 })
            .is_some_and(|(_, h)| crate::ledge::Band::of(h, self.ledge_measure).and_then(crate::ledge::travel).is_some())
    }

    fn start_ledge_climb(&mut self, slot: usize) -> bool {
        let p = &self.players[slot];
        // Not on a ladder, not already climbing, and not airborne. A crouched body can climb. (A
        // body stunned or dazed cannot in the original; a player here has no such state to ask.)
        if p.climbing.is_some() || p.respawn_at.is_some() || p.ladder.is_some() || !p.player.on_ground {
            return false;
        }
        let yaw = dequantize(p.look.0).to_radians();
        let facing = [-yaw.sin(), yaw.cos()];
        // The body radius of the original's rules, as the ladder walls' reach has it
        let Some((_, h)) = self.world.ledge_ahead(p.player.pos, facing, ladder::WALL_RADIUS, if self.ledge_measure { crate::ledge::DROP } else { 0.0 }) else { return false };
        let Some(band) = crate::ledge::Band::of(h, self.ledge_measure) else { return false };
        let Some(travel) = crate::ledge::travel(band) else { return false };
        let p = &mut self.players[slot];
        let ledge = crate::ledge::Ledge::new(band, travel, facing, h);
        p.climbing = Some(Climb { from: p.player.pos, to: p.player.pos, start: self.time, ledge: Some(ledge) });
        p.peek = None;
        true
    }

    /// Pull a player up onto the ledge they face. With `ledge_climb` it is the original's climb
    /// (`start_ledge_climb`); before it, our old one, if there is a ledge to climb
    /// (`climb_target`) and the `climb` setting is on. It is what a use press does when no door is
    /// in reach.
    fn start_climb(&mut self, slot: usize) -> bool {
        if self.ledge_climb {
            return self.start_ledge_climb(slot);
        }
        let p = &self.players[slot];
        if !self.climb || p.climbing.is_some() || p.respawn_at.is_some() {
            return false;
        }
        let yaw = dequantize(p.look.0).to_radians();
        let Some(to) = self.world.climb_target(&p.player, [-yaw.sin(), yaw.cos()]) else { return false };
        let p = &mut self.players[slot];
        p.climbing = Some(Climb { from: p.player.pos, to, start: self.time, ledge: None });
        p.peek = None;
        true
    }

    /// Carry a player on up a climb under way. It is over when the feet are on the ledge, and
    /// it ends at once if they die. Whether the body is still in the climb.
    fn climb_on(&mut self, slot: usize, dt: f32) -> bool {
        let now = self.time;
        let p = &mut self.players[slot];
        let Some(c) = p.climbing else { return false };
        if p.respawn_at.is_some() {
            p.climbing = None;
            return false;
        }
        if let Some(mut ledge) = c.ledge {
            // The root's travel and the lift carry the body each tick. The walls are tried at the
            // height the body is still to rise to, so the ledge's own face does not stop the way
            // forward while the feet are below its top; the feet's own height is the unraised one.
            let step = ledge.advance(dt);
            p.player.pos[1] += step.rise;
            let mut raised = p.player;
            raised.pos[1] += step.still_to_rise;
            self.world.move_flat(&mut raised, step.flat);
            p.player.pos[0] = raised.pos[0];
            p.player.pos[2] = raised.pos[2];
            p.player.vel_y = 0.0;
            p.player.on_ground = true;
            p.moved_speed = 0.0;
            if ledge.over() {
                // The normal mover takes the body from here, on the next tick: the floor under it,
                // found from 175 above the feet, is stepped up onto when the feet are under 61 below
                // it, else the body falls onto the floor below
                p.climbing = None;
                self.gadgets.bar_done = Some((slot, crate::action_bar::ActionId::Climb, now));
            } else {
                p.climbing = Some(Climb { ledge: Some(ledge), ..c });
            }
            return true;
        }
        let elapsed = now - c.start;
        let done = elapsed >= CLIMB_SECONDS;
        p.player.pos = if done { c.to } else { c.feet(elapsed) };
        p.player.vel_y = 0.0;
        p.player.on_ground = true;
        p.moved_speed = 0.0;
        if done {
            p.climbing = None;
            self.gadgets.bar_done = Some((slot, crate::action_bar::ActionId::Climb, now));
        }
        true
    }

    /// Walk the player, at speeds that come from the animations so the feet do not slide
    fn move_player(&mut self, slot: usize, input: &Input, dt: f32, right_cam: V3) {
        let at = self.players[slot].player.pos;
        let was_on_ladder = self.players[slot].ladder.is_some();
        if self.climb_on(slot, dt) || self.ladder_on(slot, input, dt) {
            // A man climbing meets people too: the men his climb runs into are listed. One on a ladder at the start
            // of this move counts as on it for them, the move that steps him off included
            if self.human_collision && self.player_bodies {
                self.players[slot].people.on_ladder |= was_on_ladder;
                self.slot_pass(slot, at, false);
            }
            return;
        }
        // Crouching is at once; standing up waits for the room to
        let body = &mut self.players[slot].player;
        if input.crouch {
            body.crouched = true;
        } else if body.crouched && self.world.room_to_stand(body) {
            body.crouched = false;
        }
        let crouched = body.crouched;
        let (wounds, leg_wounds) = (self.players[slot].wounds, self.players[slot].leg_wounds);
        let speed = |m| movement::pace(m, crouched, wounds, leg_wounds);
        let alive = self.players[slot].respawn_at.is_none();
        // The body moved to the side as far as the head goes has to be clear of the walls
        let (body, side) = (self.players[slot].player, right(input.look().0));
        let world = &self.world;
        let clearance = |by: f32| world.wall_clearance(&Player { pos: [body.pos[0] + side[0] * by, body.pos[1], body.pos[2] - side[2] * by], ..body });
        let lean_move = self.lean_move;
        let peek = &mut self.players[slot].peek;
        // Holding a peek key stands the player still (with lean_move, they walk on, leaning). Let go, a direction moves them at once,
        // and the lean plays back the faster.
        let leaning = input.peek_left || input.peek_right;
        let off = !leaning && (input.forward || input.left || input.back || input.right);
        let dt_peek = if off { dt * peek::HURRY } else { dt };
        *peek = peek::Peek::step(*peek, input.peek_left && alive, input.peek_right && alive, crouched, dt_peek, clearance);
        let still = peek.is_some() && !off && !lean_move;
        // Leaning, a player walks: no running
        let run = input.run && !(lean_move && peek.is_some());

        let yaw_rad = input.look().0.to_radians();
        let fwd_flat = [-yaw_rad.sin(), 0.0, -yaw_rad.cos()];
        let (w, a, s_, d) = (input.forward && !still, input.left && !still, input.back && !still, input.right && !still);
        // The spread follows the motion the keys play: running forward, or else at a shuffle
        // (the walk is the original's slow walk), as it does for a diagonal
        let pace = if w && run && !s_ { aim::Pace::Run } else if w || a || s_ || d { aim::Pace::Shuffle } else { aim::Pace::Stopped };
        // Players and operatives (player slots alike) handle their guns by the host's setting
        let handling = self.handling();
        let p = &mut self.players[slot];
        let trigger = input.fire && !p.equipped_grenade;
        let wounded = p.hp < PLAYER_HP;
        match p.spread_base {
            Some(base) => p.aim.step_by(&p.arms.gun(), handling, base, pace, crouched, wounded, trigger, input.yaw, dt),
            None => p.aim.step(&p.arms.gun(), handling, aim::PLAYER_SKILL, pace, crouched, wounded, trigger, input.yaw, dt),
        }
        // A walk (not a run) is as fast as the stick is pushed, where the rule is on
        let share = if self.analog_walk && !run { movement::stick_share(input.stick) } else { 1.0 };
        self.players[slot].walk_share = share;
        let scale = self.speed_scale * share;
        let fwd_speed = scale * if w == s_ { 0.0 }
            else if w { speed(if run { movement::Movement::Run } else { movement::Movement::Walk }) }
            else { -speed(if run { movement::Movement::RunBack } else { movement::Movement::Back }) };
        let side = |right: bool| speed(movement::movement_from_keys(false, false, !right, right, run));
        let side_speed = scale * if a == d { 0.0 } else if d { side(true) } else { -side(false) };
        // Forward or back with a side key, the original keeps the forward or back pace and turns
        // it toward the side by the hips' 27 degrees
        let (ahead, aside) = if fwd_speed != 0.0 && side_speed != 0.0 {
            (fwd_speed * movement::HIP_TURN.cos(), fwd_speed.abs() * side_speed.signum() * movement::HIP_TURN.sin())
        } else {
            (fwd_speed, side_speed)
        };
        let vel = [fwd_flat[0] * ahead + right_cam[0] * aside, fwd_flat[2] * ahead + right_cam[2] * aside];

        let before = self.players[slot].player.pos;
        self.world.step(&mut self.players[slot].player, [vel[0] * dt, -vel[1] * dt], dt);
        if self.floor_bound {
            self.keep_on_floor(slot);
        }
        if self.human_collision {
            // Every man's move among the others, the AI's teammates' too, in a game played alone
            if self.player_bodies {
                self.slot_pass(slot, before, true);
            }
        } else if self.player_bodies && self.players[slot].own {
            self.keep_out_of_bodies(slot, before);
        }
        let after = self.players[slot].player.pos;
        self.players[slot].moved_speed = ((after[0] - before[0]).powi(2) + (after[2] - before[2]).powi(2)).sqrt() / dt.max(1e-4);
    }

    /// A fall makes the landing sound: an airborne body (one that has dropped over 175) as it comes within
    /// 85 of the floor, a shorter fall (20 or more) as it lands. A fall never hurts.
    fn landing_sound(&mut self, slot: usize, ev: &mut Vec<Event>) {
        let p = &mut self.players[slot];
        let (pos, on_ground) = (p.player.pos, p.player.on_ground);
        if on_ground {
            if let Some(f) = p.drop_fall.take() {
                if !f.sounded && f.top - pos[1] >= FALL_SOUND_MIN {
                    ev.push(Event::Sound { name: LANDING_SOUND.to_string(), at: Some(pos), gain: 1.0, by: Some(SoundBy::Player(slot)) });
                }
            }
            return;
        }
        let was = p.drop_fall.unwrap_or(Fall { top: pos[1], airborne: false, sounded: false });
        let floor = self.world.ground_at(pos[0], pos[2], pos[1]).unwrap_or(f32::NEG_INFINITY);
        let mut f = Fall { top: was.top.max(pos[1]), ..was };
        if pos[1] - floor > FALL_AIRBORNE {
            f.airborne = true;
        }
        if f.airborne && !f.sounded && pos[1] - floor < FALL_LAND {
            f.sounded = true;
            ev.push(Event::Sound { name: LANDING_SOUND.to_string(), at: Some(pos), gain: 1.0, by: Some(SoundBy::Player(slot)) });
        }
        self.players[slot].drop_fall = Some(f);
    }

    /// A body that stands remembers where; one found with no floor anywhere under it (a fall that
    /// would never end) is put back there, standing. Players, the squad's men and a watched man alike.
    fn keep_on_floor(&mut self, slot: usize) {
        let p = &mut self.players[slot];
        if p.player.on_ground && (!self.floor_stand_safe || !self.world.no_floor_below(p.player.pos)) {
            p.last_stand = Some(p.player.pos);
        } else if self.world.no_floor_below(p.player.pos) {
            if let Some(at) = p.last_stand {
                p.player.pos = at;
                p.player.vel_y = 0.0;
                p.player.on_ground = true;
            }
        }
    }

    /// Keeps the player out of the bodies of their teammates and the hostages, as wide as the
    /// terrorists are kept apart (`keep_apart`): a body in the way is gone round, along its edge,
    /// as a wall is. A push that would take the player into a wall, or off their floor, does
    /// not happen, and they stay where they were.
    fn keep_out_of_bodies(&mut self, slot: usize, before: V3) {
        let width = 2.0 * self.world.params().radius;
        let mine = self.players[slot].player.pos;
        let mut bodies: Vec<V3> = self.npcs.iter().enumerate().filter(|(i, n)| !n.health.is_dead() && self.is_hostage(*i)).map(|(_, n)| [n.pos[0], n.floor, n.pos[2]]).collect();
        bodies.extend(self.players.iter().enumerate().filter(|(i, p)| *i != slot && p.active && p.respawn_at.is_none()).map(|(_, p)| p.player.pos));
        let mut at = mine;
        // Twice over, for a body that the first push put against another
        for _ in 0..2 {
            for q in &bodies {
                if (q[1] - at[1]).abs() > 100.0 {
                    continue;
                }
                let (dx, dz) = (at[0] - q[0], at[2] - q[2]);
                let d = (dx * dx + dz * dz).sqrt();
                if d >= width {
                    continue;
                }
                // Right on top of it: out the way it came
                let (ux, uz) = if d > 1e-3 { (dx / d, dz / d) } else { let (bx, bz) = (before[0] - q[0], before[2] - q[2]); let l = (bx * bx + bz * bz).sqrt().max(1e-3); (bx / l, bz / l) };
                at[0] = q[0] + ux * width;
                at[2] = q[2] + uz * width;
            }
        }
        if at == mine {
            return;
        }
        let body = self.players[slot].player;
        let clearance = |pos: V3| self.world.wall_clearance(&Player { pos, ..body });
        let ground = self.world.ground_at(at[0], at[2], mine[1] + nav::STEP).is_some_and(|f| (f - mine[1]).abs() <= nav::STEP);
        // The way there is a body's width or less: its end and its middle are clear of walls
        let (worst, mid) = (clearance(mine).min(0.0), [(mine[0] + at[0]) / 2.0, mine[1], (mine[2] + at[2]) / 2.0]);
        if ground && clearance(at) >= worst && clearance(mid) >= worst {
            self.players[slot].player.pos = at;
        } else {
            self.players[slot].player.pos = [before[0], mine[1], before[2]];
        }
    }

    /// A grenade: hold the trigger to wind up, let go to throw. The swing plays for a moment,
    /// and the grenade leaves the hand part of the way in.
    fn throw_grenade(&mut self, slot: usize, input: &Input, forward_cam: V3, right_cam: V3, ev: &mut Vec<Event>) {
        if !self.players[slot].equipped_grenade {
            return;
        }
        let now = self.time;
        let mut finished = false;
        match self.players[slot].throw {
            None => {
                let p = &mut self.players[slot];
                if input.fire && p.grenades_left > 0 {
                    p.charge_from.get_or_insert(now);
                } else if let Some(from) = p.charge_from.take() {
                    let charge = ((now - from) / grenade::CHARGE_SECONDS).clamp(0.0, 1.0);
                    if charge >= 1.0 {
                        self.gadgets.bar_done = Some((slot, crate::action_bar::ActionId::of_grenade(&self.players[slot].gear.def().name), now));
                    }
                    let p = &mut self.players[slot];
                    p.throw = Some(Throw { start: now, charge, thrown: false });
                } else if input.fire && p.grenades_left == 0 && now >= p.message.1 {
                    self.announce(slot, "NO GRENADES", 0.8);
                }
            }
            Some(mut th) => {
                let progress = (now - th.start) / THROW_SECONDS;
                if !th.thrown && progress >= THROW_RELEASE {
                    th.thrown = true;
                    self.players[slot].grenades_left -= 1;
                    let def = self.players[slot].grenade_label().map(|_| self.players[slot].gear.def());
                    let eye = self.eye(slot);
                    let f = forward_cam;
                    // Thrown a little upward, as a lob
                    let aim = unit3([f[0], f[1] + 0.14, -f[2]]);
                    let side = [right_cam[0], right_cam[1], -right_cam[2]];
                    // Where the fist is at the release in the gloved hand's throw: out in front and to the right of the
                    // middle at about eye height
                    let want = [eye[0] + aim[0] * RELEASE_FORWARD + side[0] * RELEASE_RIGHT, eye[1] + aim[1] * RELEASE_FORWARD + RELEASE_UP, eye[2] + aim[2] * RELEASE_FORWARD + side[2] * RELEASE_RIGHT];
                    // Not through a wall that is right in front of the player
                    let to = unit3([want[0] - eye[0], want[1] - eye[1], want[2] - eye[2]]);
                    let reach = dist3(eye, want);
                    let from = match self.world.grenade_hit(eye, to, reach + grenade::RADIUS).map(|h| h.dist) {
                        _ if self.players[slot].throw_from_eye => eye,
                        Some(d) => { let d = (d - grenade::RADIUS - 1.0).max(0.0); [eye[0] + to[0] * d, eye[1] + to[1] * d, eye[2] + to[2] * d] }
                        None => want,
                    };
                    let (by, side) = (self.occupant(slot), self.players[slot].side);
                    let fuse = grenade::fuse_of(def.as_deref());
                    let kind = def.as_ref().map_or("Grenade".to_string(), |d| d.class_name().to_string());
                    if def.as_ref().is_some_and(|d| d.class == crate::equipment::Class::Flashbang) {
                        self.tally_count(slot, |m| &mut m.flashbangs);
                    }
                    self.note(Trace::Grenade { t: now, what: "thrown", by: Some(Actor::Player(slot)), kind, at: from });
                    self.thrown.push(Thrown { grenade: Grenade::thrown(from, aim, th.charge, [0.0; 3]).with_fuse(fuse), owner: slot, by, side, def, room: None });
                    ev.push(Event::Log(format!("t={now:.2} threw a grenade at {:.0}% power, {}", th.charge * 100.0, self.players[slot].gear.def().label().to_lowercase())));
                }
                self.players[slot].throw = Some(th);
                finished = progress >= 1.0;
            }
        }
        if finished {
            self.players[slot].throw = None;
            if self.players[slot].grenades_left == 0 {
                // Another type, if they carry one with any left
                if !self.players[slot].pick_grenade(true) || self.players[slot].grenades_left == 0 {
                    self.players[slot].equipped_grenade = false;
                    self.announce(slot, "OUT OF GRENADES", 1.2);
                } else if let Some(name) = self.players[slot].grenade_label() {
                    self.announce(slot, &name, 1.2);
                }
            }
        }
    }

    /// Shooting: a ray from the eye along the view, stopped by walls
    /// Sets a player's aim assist capture (radians; 0 for none)
    pub fn set_assist(&mut self, slot: usize, capture: f32) {
        if let Some(p) = self.players.get_mut(slot) {
            p.assist = capture;
        }
    }

    fn shoot(&mut self, slot: usize, forward_cam: V3, ev: &mut Vec<Event>) {
        let now = self.time;
        let p = &mut self.players[slot];
        let trigger = p.gun_trigger;
        // On the safety the trigger does nothing at all: no shot, no sound and no reload of an empty magazine
        if self.fire_select && p.arms.mode().unwrap_or(p.arms.bare) == Mode::Safety {
            p.arms.down = false;
            p.arms.burst = 0;
            return;
        }
        // Single shots and bursts want the trigger let go and pulled again
        let fresh = trigger && !p.arms.down;
        p.arms.down = trigger;
        if trigger && p.reload_until.is_none() && p.ammo == 0 && p.reserve > 0 {
            p.reload_until = Some(now + RELOAD_SECONDS);
        }
        let mode = p.arms.mode().unwrap_or(p.arms.bare);
        if mode == Mode::Burst && fresh && p.arms.burst == 0 && now >= p.next_shot {
            p.arms.burst = arms::BURST;
        }
        let wants = match mode {
            Mode::Auto => trigger,
            Mode::Single => fresh,
            Mode::Burst => p.arms.burst > 0,
            Mode::Safety => false,
        };
        if !(wants && p.reload_until.is_none() && p.ammo > 0 && now >= p.next_shot) {
            if p.ammo == 0 || p.reload_until.is_some() {
                p.arms.burst = 0;
            }
            return;
        }
        p.ammo -= 1;
        let cycle = p.arms.cycle();
        p.next_shot = now + cycle; // the MP5K fires about 800 rounds a minute
        if p.arms.burst > 0 {
            p.arms.burst -= 1;
            if p.arms.burst == 0 {
                p.next_shot += arms::BURST_PAUSE;
            }
        }
        p.flash_until = now + 0.05;
        let (pellets, spread) = p.arms.weapon().map_or((1, 0.0), |w| (w.pellets.max(1), w.pellet_spread));
        let heard = p.arms.weapon().and_then(|w| w.sound.clone()).unwrap_or_else(|| PLAYER_SHOT.to_string());
        let noise = (p.player.pos, self.reach_of(&heard), terrorist::Noise::Sound);
        self.noises.push(noise);
        // Gunfire, by the original's hearing: the gun's sound's line, else the gunshot's own range
        let gun = self.range_or(&heard, hearing::GUN_RANGE);
        self.emit(noise.0, hearing::Kind::Gunfire.bit(), hearing::Side::Operative, gun, None);
        let who = self.occupant(slot);
        self.count(who, |p| p.stats.fired += 1);
        self.tally_shot(slot);

        let eye = self.eye(slot);
        let f = forward_cam;
        let mut aimed = [f[0], f[1], -f[2]]; // camera space to MAP space
        // The aim assist: a living terrorist's chest near the crosshair, in clear sight, takes
        // the shot, before the spread
        let capture = self.players[slot].assist;
        if capture > 0.0 {
            let chests: Vec<V3> = self.npcs.iter()
                .filter(|n| n.mind.is_some() && !n.health.is_dead())
                .map(|n| [n.pos[0], n.floor + if terrorist::kneels(n.stance) { assist::CHEST_KNEELING } else { assist::CHEST }, n.pos[2]])
                .collect();
            let clear = |c: V3| self.bot_sight_reach(eye, c) >= dist3(eye, c) - 1.0;
            if let Some(c) = assist::pick(eye, aimed, &chests, capture, clear) {
                aimed = unit3([c[0] - eye[0], c[1] - eye[1], c[2] - eye[2]]);
            }
        }
        // Somewhere within the spread, which the shot then opens
        let mut u = [0.0; 3];
        for v in &mut u {
            *v = (next_rng(&mut self.rng) >> 40) as f32 / (1u64 << 24) as f32;
        }
        let (off, round) = self.players[slot].aim.throw(u);
        // For the record: where he pointed, the spread the round left within and how far off it went
        self.shot_aim = self.keeping().then_some((aimed, self.players[slot].aim.angle.to_degrees(), off.to_degrees()));
        self.players[slot].aim.fired();
        let dir = deflect(aimed, off, round);
        if self.fired.is_some() {
            let back = self.rewind.get(slot).copied().unwrap_or(0.0);
            let bodies = (0..self.players.len()).filter(|&i| i != slot)
                .filter_map(|i| self.seen_then(i, back).map(|s| (i, s.feet, s.crouched))).collect();
            self.fired.as_mut().unwrap().push(Fired { shooter: slot, eye, dir, bodies, seq: 0, back });
        }
        // A shotgun fires its pellets round the shot
        for k in 0..pellets {
            let way = if pellets > 1 {
                let mut u = [0.0; 2];
                for v in &mut u {
                    *v = (next_rng(&mut self.rng) >> 40) as f32 / (1u64 << 24) as f32;
                }
                terrorist::pellet(dir, k, spread, u)
            } else {
                dir
            };
            self.bullet(eye, way, Shooter::Player(slot), ev);
        }
    }

    /// The nearest of `bodies` (slot, feet, crouched) that a shot from `eye` along the unit
    /// vector `dir` passes through before a wall, the bodies taken as upright cylinders
    pub fn body_along(&self, eye: V3, dir: V3, bodies: &[(usize, V3, bool)]) -> Option<usize> {
        let wall = self.world.bullet_hit(eye, dir, 20000.0).map_or(f32::INFINITY, |h| h.dist);
        bodies.iter()
            .filter_map(|&(i, feet, crouched)| {
                self.hit_parts(feet, crouched, [0.0; 3]).into_iter().filter_map(|p| through_part(eye, dir, &p)).reduce(f32::min).map(|t| (i, t))
            })
            .filter(|&(_, t)| t <= wall)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Notes `what` for the event log, when the game keeps one, and for the fight log, when one
    /// is attached
    fn note(&mut self, what: Trace) {
        if let Some(log) = self.fight_log.as_mut() {
            log.trace((self.time / TICK).round() as u32, &what);
        }
        if self.trace_on {
            self.trace.push(what);
        }
    }

    /// Whether what happens is noted at all: for the event log (`trace_on`) or a fight log
    fn keeping(&self) -> bool {
        self.trace_on || self.fight_log.is_some()
    }

    /// The tick under way, counted from the start: the time over `TICK`
    pub fn tick_number(&self) -> u32 {
        (self.time / TICK).round() as u32
    }

    /// Who fired, as the event log names them
    fn actor_of(by: Shooter) -> Actor {
        match by {
            Shooter::Player(s) => Actor::Player(s),
            Shooter::Character(i) => Actor::Npc(i),
        }
    }

    /// What `by` fires, as the event log names it: a player's weapon file, a character's weapon
    fn weapon_name(&self, by: Shooter) -> String {
        match by {
            Shooter::Player(s) => self.players.get(s).and_then(|p| p.arms.weapon()).map_or_else(|| "default".to_string(), |w| if w.file.is_empty() { w.id.clone() } else { w.file.clone() }),
            Shooter::Character(i) => self.npcs.get(i).and_then(|n| n.weapon).and_then(|w| self.characters.as_ref()?.weapons.get(w)).map_or_else(|| "unarmed".to_string(), |w| w.0.trim_end_matches(".wpn").to_string()),
        }
    }

    /// A bullet is fired: what it met, in order
    fn note_shot(&mut self, by: Shooter, eye: V3, dir: V3, hits: Vec<Target>) {
        if self.keeping() {
            let weapon = self.weapon_name(by);
            let hits = if hits.is_empty() { vec![Target::Miss] } else { hits };
            let stop = match hits.last() {
                Some(Target::Wall { dist, .. } | Target::Actor { dist, .. }) => Some(*dist),
                _ => None,
            };
            let line = self.shot_line.take().map(|mut line| {
                line.passed = self.passed_along(eye, dir, stop.unwrap_or(BULLET_RANGE));
                line.end = stop.map(|d| [0, 1, 2].map(|k| eye[k] + dir[k] * d));
                Box::new(line)
            });
            self.note(Trace::Shot { t: self.time, shooter: Sim::actor_of(by), from: eye, dir, weapon, hits, line });
        }
    }

    /// The line a bullet `by` fires from `eye` is fired along, as far as it is known before it
    /// flies: whom the shooter is after and their chest, how alert it is and how it has them, and
    /// its sight test to them. For the record only (`trace_on`).
    fn line_of(&self, by: Shooter, eye: V3) -> Line {
        #[cfg(test)]
        LINES_RECORDED.with(|n| n.set(n.get() + 1));
        let mut line = Line { eye, ..Line::default() };
        if let (Shooter::Player(_), Some((aim, spread, off))) = (by, self.shot_aim) {
            (line.aim, line.spread, line.off) = (Some(aim), Some(spread), Some(off));
        }
        let Shooter::Character(i) = by else { return line };
        let Some(mind) = self.npcs.get(i).and_then(|n| n.mind.as_ref()) else { return line };
        line.alertness = Some(format!("{:?}", mind.alertness));
        line.awareness = Some(mind.awareness);
        // Whom it fired on, and what its own sight test of them said this tick (`terrorists`)
        let (aimed, seen) = self.ai_sight.unwrap_or((None, None));
        line.aimed_at = aimed;
        line.chest = aimed.and_then(|a| self.chest_of(a)).map(|c| c.0);
        line.sight = seen.map(|s| match s {
            "seen" => "clear",
            "blocked" => "blocked",
            _ => "out of view",
        });
        line.sight_test = seen.map(|_| "ai");
        // How it had them: what its test said this tick, else what it knows of them. Mapping what
        // it knows to `remembered` and `heard` is ours, for the record, not the original's.
        line.knows = match (seen, aimed) {
            (Some(s @ ("seen" | "glimpsed")), _) => Some(s),
            (_, Some(Actor::Player(t))) => {
                let latest = mind.known.iter().filter(|k| k.who == Some(t)).max_by(|a, b| a.since.total_cmp(&b.since));
                match latest.map(|k| k.sign) {
                    Some(terrorist::Sign::Seen | terrorist::Sign::Shot) => Some("remembered"),
                    Some(terrorist::Sign::Heard | terrorist::Sign::Quiet) => Some("heard"),
                    None => None,
                }
            }
            _ => None,
        };
        line
    }

    /// The line of the bullet in flight, for a hit on (or the kill of) `victim`, struck `dist`
    /// along `dir`: the chest is theirs. A terrorist's `sight` stays its own test of whom it fired
    /// on; for a player's bullet, which no sight test fires, the record tests the line from the eye
    /// to the victim's chest (`sight_test` says which)
    fn line_to(&self, victim: Actor, dir: V3, dist: f32, by: Shooter) -> Option<Box<Line>> {
        let mut line = self.shot_line.clone()?;
        let eye = line.eye;
        if let Some((chest, feet)) = self.chest_of(victim) {
            line.chest = Some(chest);
            if let Shooter::Player(s) = by {
                let mine = self.line_rooms(self.players[s].player.pos, self.players[s].current_room);
                let theirs = match victim {
                    Actor::Player(v) => self.line_rooms(feet, self.players[v].current_room),
                    Actor::Npc(_) => self.line_rooms(feet, None),
                };
                line.sight = Some(self.sight_verdict(eye, &mine, chest, &theirs));
                line.sight_test = Some("chest");
            }
        }
        line.passed = self.passed_along(eye, dir, dist);
        line.end = Some([0, 1, 2].map(|k| eye[k] + dir[k] * dist));
        Some(Box::new(line))
    }

    /// A person's chest and feet
    pub fn chest_of(&self, who: Actor) -> Option<(V3, V3)> {
        match who {
            Actor::Player(s) => {
                let p = self.players.get(s)?;
                let feet = p.player.pos;
                Some(([feet[0], feet[1] + 0.65 * self.world.params().body_height(p.player.crouched), feet[2]], feet))
            }
            Actor::Npc(i) => {
                let n = self.npcs.get(i)?;
                let feet = [n.pos[0], n.floor, n.pos[2]];
                Some(([feet[0], feet[1] + 0.65 * self.world.params().body_height(terrorist::kneels(n.stance)), feet[2]], feet))
            }
        }
    }

    /// The terrorists' sight line test from `eye` (in the rooms `mine`) to `to` (in the rooms
    /// `theirs`), without their view cone and range: `clear`, `blocked` (a face of the level), or `smoke`
    fn sight_verdict(&self, eye: V3, mine: &[u32], to: V3, theirs: &[u32]) -> &'static str {
        if !self.sight_clear(eye, mine, to, theirs) || self.shot_reach(eye, to) < dist3(eye, to) - 1.0 {
            "blocked"
        } else if self.smoke_between(eye, to).is_some() {
            "smoke"
        } else {
            "clear"
        }
    }

    /// What a bullet from `eye` along `dir` goes through within `dist`, nearest first: the faces
    /// bullets pass, and the doorways of doors, with how far open each door is
    fn passed_along(&self, eye: V3, dir: V3, dist: f32) -> Vec<Passed> {
        let mut out: Vec<(f32, Passed)> = self.world.passes_along(eye, dir, dist).into_iter()
            .map(|(d, m)| (d, Passed::Face { material: self.level.materials.materials.get(m).map_or("-".to_string(), |m| m.filename.clone()), dist: d }))
            .collect();
        let end = [0, 1, 2].map(|k| eye[k] + dir[k] * dist);
        for (door, state) in self.doors.iter().zip(&self.door_states) {
            let Some(t) = door.portal.and_then(|p| self.visibility.portal_crossing(p, eye, end)) else { continue };
            out.push((t * dist, Passed::Door { name: door.model.clone(), open: state.open, dist: t * dist }));
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into_iter().map(|(_, p)| p).collect()
    }

    /// A bullet struck character `i`: what a player's or a character's shot did
    fn note_bullet_on_npc(&mut self, by: Shooter, i: usize, hit: &combat::Hit, dir: V3, effect: Option<String>, result: HitResult) {
        if !self.keeping() {
            return;
        }
        let weapon = self.weapon_name(by);
        let cause = match by {
            Shooter::Character(_) => "Terrorist",
            Shooter::Player(_) if hit.part == combat::BodyPart::Head => "HeadShot",
            Shooter::Player(_) => "Shot",
        };
        let line = self.line_to(Actor::Npc(i), dir, hit.distance, by);
        self.note_npc_hit(Some(Sim::actor_of(by)), cause, weapon, i, hit.distance, format!("{:?}", hit.part), effect, result, line);
    }

    /// Character `i` was struck: a hit, and a kill if it killed
    fn note_npc_hit(&mut self, shooter: Option<Actor>, cause: &str, weapon: String, i: usize, dist: f32, part: String, effect: Option<String>, result: HitResult, line: Option<Box<Line>>) {
        if !self.keeping() {
            return;
        }
        let t = self.time;
        let hp = self.npcs[i].health.hp;
        let victim = Actor::Npc(i);
        if let Some(shooter) = shooter {
            self.note(Trace::Hit { t, shooter, victim, weapon: weapon.clone(), dist, part: part.clone(), effect: effect.clone(), result: format!("{result:?}"), hp, line: line.clone() });
        }
        if matches!(result, HitResult::Killed) {
            self.note(Trace::Kill { t, killer: shooter, victim, weapon, dist, part, effect, cause: cause.to_string(), line });
        }
    }

    /// A bullet from `eye` along the unit vector `dir`, and what it strikes: a player, a
    /// character (a player's bullet), glass, which it breaks and goes on through, a door, which it
    /// goes through if it has the energy (`door::pierces`), or the level
    fn bullet(&mut self, eye: V3, dir: V3, by: Shooter, ev: &mut Vec<Event>) {
        self.bullet_on(eye, dir, by, ev, None);
    }

    /// As `bullet`, for a bullet that may have gone through doors on its way to `eye`: `carry`
    /// says what it brings from them
    fn bullet_on(&mut self, eye: V3, dir: V3, by: Shooter, ev: &mut Vec<Event>, mut carry: Option<Pierced>) {
        let now = self.time;
        // The shot's line is the one it was fired along, kept from the gun through every door
        if carry.is_none() {
            self.shot_line = self.keeping().then(|| self.line_of(by, eye));
        }
        // Where it was fired from, how far it has flown to `eye`, and the energy it set out with
        // from the last door it went through
        let (muzzle, gone, energy) = carry.as_ref().map_or((eye, 0.0, None), |c| (c.muzzle, c.flown, Some(c.energy)));
        // Where it flies, room to room, and what of those rooms' it strikes. Only the rooms
        // around the players are solid, so this alone says what stops a character's bullet,
        // and whether a player's reaches someone far off.
        let portal = self.portal_shots();
        let start_rooms = if let Some(c) = &carry { c.rooms.clone() } else if let Some(room) = self.portal_start(by, eye) { self.shot_start_rooms(by, room, eye) } else { match by {
            // And the rooms around them and that they see from: standing where rooms overlap,
            // past the plane of the portal between them, a bullet crosses no portal into the
            // room they see into (citystreet_large's killhouse)
            Shooter::Player(s) => {
                let p = &self.players[s];
                let mut rooms = self.line_rooms(p.player.pos, p.current_room);
                for &r in p.player_rooms.iter().chain(&p.render_rooms) {
                    if !rooms.contains(&r) {
                        rooms.push(r);
                    }
                }
                rooms
            }
            Shooter::Character(i) => self.line_rooms([self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]], None),
        }};
        let crossed = self.flight(eye, dir, &start_rooms);
        let far_wall = |sim: &Sim| sim.world.bullet_hit_in(eye, dir, 20000.0, &crossed).map(|h| h.dist);
        // Through the faces bullets pass, such as a chain fence
        let near_wall = |sim: &Sim| match by {
            Shooter::Player(_) if !portal => sim.world.bullet_hit(eye, dir, 20000.0).map(|h| h.dist),
            _ => far_wall(sim),
        };
        let mut wall = near_wall(self);
        let flown = far_wall(self);
        // Reaching a body in `rooms`: among the walls of the rooms flown through, and of its own
        let reaches = |rooms: &[u32], d: f32| {
            let mut walls: Vec<u32> = crossed.iter().chain(rooms).copied().collect();
            walls.extend(self.rooms_crossing(eye, [0, 1, 2].map(|k| eye[k] + dir[k] * d)));
            // A character's bullet stops at every face a player's does, not just those of the
            // rooms it flew through
            let walled = matches!(by, Shooter::Character(_)) && self.shot_reach(eye, [0, 1, 2].map(|k| eye[k] + dir[k] * d)) < d - 1.0;
            !walled && rooms.iter().any(|r| crossed.contains(r)) && flown.is_none_or(|w| w >= d - 1.0)
                && self.world.bullet_hit_in(eye, dir, d, &walls).is_none_or(|h| h.dist >= d - 1.0)
        };

        let mut best: Option<(usize, combat::Hit)> = None;
        if let Some(chars) = &self.characters {
            for (i, npc) in self.npcs.iter().enumerate() {
                // A terrorist's bullets hit hostages, not other terrorists
                if npc.health.is_dead() || matches!(by, Shooter::Character(s) if s == i || npc.mind.is_some()) {
                    continue;
                }
                let h = chars.raycast(npc, now, self.fall_clock(), eye, dir).filter(|h| reaches(&self.line_rooms([npc.pos[0], npc.floor, npc.pos[2]], None), h.distance));
                if let Some(h) = h {
                    if best.map_or(true, |(_, b)| h.distance < b.distance) {
                        best = Some((i, h));
                    }
                }
            }
        }

        let hit_player = self.player_hit(by, eye, dir)
            .filter(|&(v, d, _, _)| reaches(&self.line_rooms(self.players[v].player.pos, self.players[v].current_room), d));

        // What the bullet met, for the event log
        let mut seen: Vec<Target> = carry.as_mut().map(|c| std::mem::take(&mut c.seen)).unwrap_or_default();
        // The tracer starts at the gun, wherever the bullet went on from
        let start = carry.as_ref().map_or([eye[0] + dir[0] * 30.0, eye[1] + dir[1] * 30.0 - 8.0, eye[2] + dir[2] * 30.0], |c| c.start);
        // What it does to a person it struck `dist` away, rolled
        // and whether through a suppressor, which has ammunition of its own in the chart
        let ammo: Option<(String, bool)> = match by {
            Shooter::Player(s) => {
                let w = self.players[s].arms.weapon();
                Some((w.and_then(|w| w.ammo.clone()).unwrap_or_else(|| PLAYER_AMMO.to_string()), w.is_some_and(|w| w.suppressed)))
            }
            Shooter::Character(i) => self.npcs[i].weapon.and_then(|w| {
                let (_, wpn) = self.characters.as_ref()?.weapons.get(w)?;
                Some((wpn.ammo.clone()?, wpn.suppressed))
            }),
        };
        // Glass in the way breaks and lets the bullet through; with `pane_bullets`, as its kind
        // and the bullet's damage to things say
        loop {
            let glass_hit = self.panes.iter().enumerate()
                .filter(|(i, _)| self.broken_at[*i].is_none())
                .filter_map(|(i, p)| p.raycast(eye, dir).map(|d| (i, d)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((gi, gd)) = glass_hit else { break };
            // Something solid, or a character, is in front of the glass
            if wall.is_some_and(|w| w < gd - 0.5) || best.as_ref().is_some_and(|(_, h)| h.distance < gd) || hit_player.is_some_and(|h| h.1 < gd) {
                break;
            }
            if let Some((breaks, left)) = self.pane_bullets.then(|| self.bullet_on_pane(gi, ammo.as_ref(), energy, gone + gd)).flatten() {
                if !breaks {
                    let at = [eye[0] + dir[0] * gd, eye[1] + dir[1] * gd, eye[2] + dir[2] * gd];
                    ev.push(Event::Sound { name: "E_GBRKSM.WAV".to_string(), at: Some(at), gain: 1.0, by: Some(by.into()) });
                    if self.keeping() {
                        seen.push(Target::Glass { pane: self.panes[gi].name.clone(), at });
                    }
                    // It flies on through the whole pane with what the glass left it, or the pane
                    // stops it as a wall does
                    let Some(left) = left else { break };
                    ev.push(Event::Log(format!("t={now:.2} shot went through glass {} whole with {left:.0} energy left", self.panes[gi].name)));
                    let on = [at[0] + dir[0] * 0.5, at[1] + dir[1] * 0.5, at[2] + dir[2] * 0.5];
                    let name = self.panes[gi].name.clone();
                    self.world.switch_off(&name);
                    let doors = carry.take().map_or_else(Vec::new, |c| c.doors);
                    self.bullet_on(on, dir, by, ev, Some(Pierced { muzzle, start, flown: gone + gd + 0.5, energy: left, rooms: crossed.clone(), seen, doors }));
                    self.world.switch_on(&name);
                    return;
                }
            }
            self.broken_at[gi] = Some(now);
            self.world.switch_off(&self.panes[gi].name);
            next_rng(&mut self.rng);
            let at = [eye[0] + dir[0] * gd, eye[1] + dir[1] * gd, eye[2] + dir[2] * gd];
            ev.push(Event::Glass { pane: gi, at, dir, seed: self.rng });
            if self.keeping() {
                seen.push(Target::Glass { pane: self.panes[gi].name.clone(), at });
            }
            ev.push(Event::Log(format!("t={now:.2} shot broke glass {}", self.panes[gi].name)));
            ev.push(Event::Sound { name: "C_GBRKMD.WAV".to_string(), at: Some(self.panes[gi].center()), gain: 1.0, by: Some(by.into()) });
            wall = near_wall(self);
        }

        // Another player in the way, nearer than whatever else was hit
        let hit_player = hit_player.filter(|h| wall.is_none_or(|w| h.1 <= w) && best.as_ref().is_none_or(|(_, b)| h.1 < b.distance));
        // A bullet of another side passing close by a terrorist is a near miss to it, which its
        // reaction to what it hears goes by (`terrorist::react_to_threats`)
        if self.reacts_as_original() {
            self.note_near_misses(eye, dir, by, wall, best.as_ref().map(|(k, h)| (*k, h.distance)), hit_player.map(|h| h.1));
        }
        let shot = |end: V3, hit_character: bool| match by {
            Shooter::Player(player) => Event::Shot { player, start, end, hit_character },
            Shooter::Character(npc) => Event::CharacterShot { npc, start, end },
        };
        if let Some((victim, dist, part, zone)) = hit_player {
            let point = [eye[0] + dir[0] * dist, eye[1] + dir[1] * dist, eye[2] + dir[2] * dist];
            let from = self.placement(victim).facing_of_shot(dir);
            let (attacker, cause) = match by {
                Shooter::Player(a) => (Some(self.occupant(a)), if part == combat::BodyPart::Head { Cause::HeadShot } else { Cause::Shot }),
                Shooter::Character(_) => (None, Cause::Terrorist),
            };
            if let Some(a) = attacker {
                self.count(a, |p| p.stats.hits += 1);
                self.tally_part(a.slot, part);
            }
            let struck = self.occupant(victim);
            self.count(struck, |p| p.stats.taken += 1);
            let armor = self.armor_of(Actor::Player(victim));
            let effect = self.bullet_effect(ammo.as_ref(), part, from, dist, energy, gone, armor);
            let effect_name = effect.as_ref().map(|e| format!("{e:?}"));
            let amount = self.player_bullet_damage(victim, effect, part);
            self.tally_wound(victim, effect, part);
            let shooter = Sim::actor_of(by);
            let weapon = if self.keeping() { self.weapon_name(by) } else { String::new() };
            // The record's distances are from the gun, through any doors
            let far = dist + gone;
            if self.keeping() {
                let line = self.line_to(Actor::Player(victim), dir, far, by);
                self.shot_ctx = Some((shooter, weapon.clone(), far, format!("{part:?}"), effect_name.clone(), line));
            }
            if self.fight_log.is_some() {
                // The doors this round went through on its way, for the fight log's death
                self.shot_pierced = carry.as_ref().map_or_else(Vec::new, |c| c.doors.clone());
            }
            let was_up = self.players[victim].respawn_at.is_none();
            self.hurt_player_by(victim, attacker, amount, point, Wound::Shot(part, from), cause, effect, ev);
            // A terrorist whose bullet put an operative down may taunt him
            if let (Shooter::Character(k), true) = (by, was_up && self.players[victim].respawn_at.is_some()) {
                self.kill_taunt(k, ev);
            }
            self.shot_pierced.clear();
            let line = self.shot_ctx.take().and_then(|c| c.5);
            if self.keeping() {
                let result = if self.players[victim].respawn_at.is_some() { "Killed" } else { "Injured" };
                let hp = self.players[victim].hp;
                self.note(Trace::Hit { t: now, shooter, victim: Actor::Player(victim), weapon, dist: far, part: format!("{part:?}"), effect: effect_name, result: result.to_string(), hp, line });
                seen.push(Target::Actor { who: Actor::Player(victim), part: format!("{part:?}"), dist: far });
                self.note_shot(by, muzzle, dir, std::mem::take(&mut seen));
            }
            if let Some(zone) = zone {
                ev.push(Event::OperativeHit { player: victim, zone, from: eye });
            }
            ev.push(shot(point, true));
            return;
        }
        if let (Shooter::Character(shooter), Some((i, hit))) = (by, best.clone()) {
            if wall.is_none_or(|w| hit.distance <= w) {
                let armor = self.armor_of(Actor::Npc(i));
                let effect = self.bullet_effect(ammo.as_ref(), hit.part, hit.facing, hit.distance, energy, gone, armor);
                next_rng(&mut self.rng);
                let how = self.npcs[i].posture();
                let result = self.npcs[i].health.apply_hit(&hit, effect, now, (self.rng >> 33) as u32, how);
                self.npcs[i].felled_by_enemy |= matches!(result, HitResult::Killed);
                if matches!(result, HitResult::Killed) {
                    self.fell(i, hit.facing);
                }
                if self.keeping() {
                    self.note_bullet_on_npc(by, i, &combat::Hit { distance: hit.distance + gone, ..hit }, dir, effect.as_ref().map(|e| format!("{e:?}")), result);
                    seen.push(Target::Actor { who: Actor::Npc(i), part: format!("{:?}", hit.part), dist: hit.distance + gone });
                    self.note_shot(by, muzzle, dir, std::mem::take(&mut seen));
                }
                ev.push(Event::Log(format!("t={now:.2} character {shooter}'s shot hit character {i}: {:?} from the {:?}, {:?}, hp now {}", hit.part, hit.facing, result, self.npcs[i].health.hp)));
                ev.push(Event::Sound { name: "C_BHTHT.WAV".to_string(), at: Some(hit.point), gain: 1.0, by: Some(by.into()) });
                let name = npc_voice(self.is_hostage(i), self.npcs[i].voice, matches!(result, HitResult::Killed), (self.rng >> 40) as u32);
                self.emit_voice(&name, self.npcs[i].pos, self.side_of(SoundBy::Npc(i)), Some(i));
                ev.push(Event::Sound { name, at: Some(self.npcs[i].pos), gain: 1.0, by: Some(by.into()) });
                ev.push(Event::BodyHit { npc: i, zone: hit.zone, from: eye });
                ev.push(shot(hit.point, true));
                return;
            }
        }
        let Shooter::Player(slot) = by else {
            let through = wall.and_then(|_| self.pierce(eye, dir, ammo.as_ref(), energy, gone, Some(&crossed)));
            let struck = self.strike_level(eye, dir, wall, Some(&crossed), by, ev);
            if self.keeping() {
                seen.extend(struck.map(|t| match through { Some((d, _, left)) => gone_through(from_muzzle(t, gone), &self.doors[d], left), None => from_muzzle(t, gone) }));
            }
            if let Some(through) = through {
                self.through_door(by, eye, dir, through, &crossed, Pierced { muzzle, start, flown: gone, energy: 0.0, rooms: Vec::new(), seen, doors: carry.take().map_or_else(Vec::new, |c| c.doors) }, ev);
                return;
            }
            if self.keeping() {
                self.note_shot(by, muzzle, dir, std::mem::take(&mut seen));
            }
            let d = wall.unwrap_or(5000.0);
            ev.push(shot([eye[0] + dir[0] * d, eye[1] + dir[1] * d, eye[2] + dir[2] * d], false));
            return;
        };
        match best {
            Some((i, hit)) if wall.map_or(true, |w| hit.distance <= w) => {
                // Shot, they turn on whoever shot them, and their team is aware
                let from = self.players[slot].player.pos;
                // One that has given up does neither: it is of no team
                if let Some(mind) = self.npcs[i].mind.as_mut().filter(|m| !m.surrendered()) {
                    mind.shot_by(slot, from, now, self.original_hearing);
                    let team = mind.team;
                    self.make_aware(team, 2);
                }
                let armor = self.armor_of(Actor::Npc(i));
                let effect = self.bullet_effect(ammo.as_ref(), hit.part, hit.facing, hit.distance, energy, gone, armor);
                next_rng(&mut self.rng);
                let how = self.npcs[i].posture();
                let result = self.npcs[i].health.apply_hit(&hit, effect, now, (self.rng >> 33) as u32, how);
                if matches!(result, HitResult::Killed) {
                    self.fell(i, hit.facing);
                    self.bullet_kills.push((slot, i));
                }
                if self.keeping() {
                    self.note_bullet_on_npc(by, i, &combat::Hit { distance: hit.distance + gone, ..hit }, dir, effect.as_ref().map(|e| format!("{e:?}")), result);
                    seen.push(Target::Actor { who: Actor::Npc(i), part: format!("{:?}", hit.part), dist: hit.distance + gone });
                    self.note_shot(by, muzzle, dir, std::mem::take(&mut seen));
                }
                self.players[slot].target_hp = Some(self.npcs[i].health.hp);
                ev.push(Event::Log(format!("t={now:.2} shot hit character {i}: {:?} (zone {}) from the {:?}, {:?}, hp now {}", hit.part, hit.zone, hit.facing, result, self.npcs[i].health.hp)));
                let who = self.occupant(slot);
                self.count(who, |p| p.stats.hits += 1);
                self.tally_part(slot, hit.part);
                let text = match result {
                    HitResult::Killed => {
                        self.players[slot].kills += 1;
                        self.count(who, |p| p.stats.kills += 1);
                        self.tally_moment(tally::Happening::Kill, Some(slot), format!("n{i}"));
                        if hit.part == combat::BodyPart::Head { "HEAD SHOT KILL".to_string() } else { "KILLED".to_string() }
                    }
                    _ => format!("HIT {:?}", hit.part).to_uppercase(),
                };
                self.announce(slot, &text, 1.2);
                ev.push(Event::Sound { name: "C_BHTHT.WAV".to_string(), at: Some(hit.point), gain: 1.0, by: Some(by.into()) });
                // Voices: a grunt when hurt, a cry when killed
                let name = npc_voice(self.is_hostage(i), self.npcs[i].voice, matches!(result, HitResult::Killed), (self.rng >> 40) as u32);
                self.emit_voice(&name, self.npcs[i].pos, self.side_of(SoundBy::Npc(i)), Some(i));
                ev.push(Event::Sound { name, at: Some(self.npcs[i].pos), gain: 1.0, by: Some(by.into()) });
                ev.push(Event::BodyHit { npc: i, zone: hit.zone, from: eye });
                ev.push(Event::Shot { player: slot, start, end: hit.point, hit_character: true });
            }
            _ => {
                // A round going on from a door it went through breaches nothing: it left the gun
                // as a bullet through a leaf, not a blast at a latch
                let breached = carry.is_none() && self.breach_door(slot, eye, dir, wall, ev);
                let walls = portal.then_some(&crossed[..]);
                let through = if breached { None } else { wall.and_then(|_| self.pierce(eye, dir, ammo.as_ref(), energy, gone, walls)) };
                let struck = self.strike_level(eye, dir, wall, walls, by, ev);
                if self.keeping() {
                    seen.extend(struck.map(|t| match through { Some((d, _, left)) => gone_through(from_muzzle(t, gone), &self.doors[d], left), None => from_muzzle(t, gone) }));
                }
                if let Some(through) = through {
                    self.through_door(by, eye, dir, through, &crossed, Pierced { muzzle, start, flown: gone, energy: 0.0, rooms: Vec::new(), seen, doors: carry.take().map_or_else(Vec::new, |c| c.doors) }, ev);
                    return;
                }
                if self.keeping() {
                    self.note_shot(by, muzzle, dir, std::mem::take(&mut seen));
                }
                let d = wall.unwrap_or(5000.0);
                ev.push(shot([eye[0] + dir[0] * d, eye[1] + dir[1] * d, eye[2] + dir[2] * d], false));
            }
        }
    }

    /// A shotgun round that strikes a shut door's latch breaches it: the door swings wide open
    /// on the spot, whoever fired and whatever held it shut. A hit anywhere else on the door, or
    /// from another kind of gun, does nothing to it.
    /// Whether it did.
    fn breach_door(&mut self, slot: usize, eye: V3, dir: V3, wall: Option<f32>, ev: &mut Vec<Event>) -> bool {
        const SLACK: f32 = 1.0;
        let Some(wall) = wall else { return false };
        if self.players[slot].arms.weapon().is_none_or(|w| w.reload_class != "shotgun") {
            return false;
        }
        let hit = (0..self.doors.len())
            .filter(|&i| self.door_states[i].closed() && !self.gadgets.blown.contains(&i) && !(self.auto_doors && self.doors[i].auto))
            .filter_map(|i| Some((i, crate::door::through_knob(&self.doors[i], self.knobs.get(i).copied().flatten()?, eye, dir, SLACK)?)))
            .filter(|&(_, t)| t <= wall + SLACK)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, _)) = hit else { return false };
        if self.locked_doors && self.gadgets.jammed.contains(&i) {
            return false;
        }
        self.gadgets.locked.retain(|d| *d != i);
        let s = &mut self.door_states[i];
        s.open = 1.0;
        s.head(true);
        self.world.set_door_open(i, 1.0);
        if let Some(sound) = self.door_start_sound(i, true) {
            let at = self.doors[i].center(1.0);
            self.emit_door(&sound, at, SoundBy::Player(slot));
            ev.push(Event::Sound { name: sound, at: Some(at), gain: 1.0, by: Some(SoundBy::Player(slot)) });
        }
        ev.push(Event::Log(format!("t={:.2} shotgun breached door {}", self.time, self.doors[i].name)));
        true
    }

    /// What a bullet of `ammo` that set out with `energy` (its muzzle energy if none) does to pane
    /// `gi` it strikes `flown` from the gun (`pane_bullets`): whether it breaks the pane, and the
    /// energy it flies on with through a pane it leaves whole, none where that pane stops it. The
    /// strike is counted on the pane. None without the gunfire chart or the ammunition in it.
    fn bullet_on_pane(&mut self, gi: usize, ammo: Option<&(String, bool)>, energy: Option<f32>, flown: f32) -> Option<(bool, Option<f32>)> {
        let gunfire = self.gunfire.as_ref()?;
        let (name, suppressed) = ammo?;
        let ammo = gunfire.ammo(name, *suppressed)?;
        let start = energy.unwrap_or(ammo.kill_energy);
        let meters = flown / 100.0;
        let damage = gunfire.thing_damage(ammo, start, meters);
        let there = gunfire.held_energy(ammo, start, meters);
        let kind = self.panes.get(gi)?.kind;
        if self.pane_hits.len() < self.panes.len() {
            self.pane_hits.resize(self.panes.len(), 0);
        }
        self.pane_hits[gi] += crate::glass::strike_count(damage);
        let breaks = kind.bullet_breaks(damage, self.pane_hits[gi]);
        Some((breaks, crate::door::pierces(there, kind.resistance(), ammo.penetration)))
    }

    /// Whether a bullet from `eye` along `dir` goes through the door leaf it strikes first (among
    /// the faces of `rooms` if given, else what is solid around the players): the door, how far
    /// along, and the energy it keeps. The door takes its resistance times the ammunition's door
    /// number from the energy the bullet has there (`door::pierces`), which is what it set out
    /// with (`energy`, its muzzle energy if none) less what it lost over the distance flown from
    /// the gun (`flown` to `eye`, then on to the door). Level geometry is never gone through, and
    /// without the gunfire chart or the bullet's ammunition in it no door is either.
    fn pierce(&self, eye: V3, dir: V3, ammo: Option<&(String, bool)>, energy: Option<f32>, flown: f32, rooms: Option<&[u32]>) -> Option<(usize, f32, f32)> {
        let hit = match rooms {
            Some(rooms) => self.world.bullet_hit_in(eye, dir, 20000.0, rooms),
            None => self.world.bullet_hit(eye, dir, 20000.0),
        }?;
        let door = hit.door?;
        let gunfire = self.gunfire.as_ref()?;
        let (name, suppressed) = ammo?;
        let ammo = gunfire.ammo(name, *suppressed)?;
        let there = gunfire.held_energy(ammo, energy.unwrap_or(ammo.kill_energy), (flown + hit.dist) / 100.0);
        let left = crate::door::pierces(there, self.doors.get(door)?.resistance, ammo.penetration)?;
        Some((door, hit.dist, left))
    }

    /// A bullet went through the leaf of `door`, `dist` along from `eye`, keeping `left` of its
    /// energy (`pierce`): it flies on from there, as far as the next thing it strikes, through the
    /// shut doorway. The leaf does not stop it a second time, and the doorway is open to it while
    /// it flies. `so_far` is what it brings: where it was fired from, its tracer's start, the
    /// distance flown to `eye` and what it met. It goes on straight: the original turns it a
    /// little, the more the more of its energy the door took, by a rule not known yet.
    fn through_door(&mut self, by: Shooter, eye: V3, dir: V3, (door, dist, left): (usize, f32, f32), crossed: &[u32], so_far: Pierced, ev: &mut Vec<Event>) {
        let at = [eye[0] + dir[0] * dist, eye[1] + dir[1] * dist, eye[2] + dir[2] * dist];
        let mut rooms = self.doors[door].rooms.clone();
        for &r in crossed {
            if !rooms.contains(&r) {
                rooms.push(r);
            }
        }
        ev.push(Event::Log(format!("t={:.2} shot went through door {} with {left:.0} energy left", self.time, self.doors[door].name)));
        let portal = self.doors[door].portal.filter(|&p| p < self.blocked_portals.len());
        let was = portal.map(|p| std::mem::replace(&mut self.blocked_portals[p], false));
        self.world.set_door_ray(door, false);
        let mut doors = so_far.doors;
        if self.fight_log.is_some() {
            doors.push(door);
        }
        self.bullet_on(at, dir, by, ev, Some(Pierced { flown: so_far.flown + dist, energy: left, rooms, doors, ..so_far }));
        self.world.set_door_ray(door, true);
        if let (Some(p), Some(was)) = (portal, was) {
            self.blocked_portals[p] = was;
        }
    }

    /// What a bullet of `ammo` (its name, and whether fired through a suppressor) does to the
    /// part of a person it struck `dist` away, from the side `from`, rolled: none without the
    /// game's chart or the ammunition in it
    /// A bullet that went through a door brings `energy`, what the door left it, and had flown
    /// `flown` to where it went on from (`dist` is from there): it loses energy over the whole
    /// distance from the gun, as the original reckons a bullet going on from a door.
    /// The part struck wears what `armor` has on it (`armor_of`), which takes its share first.
    fn bullet_effect(&mut self, ammo: Option<&(String, bool)>, part: combat::BodyPart, from: combat::Facing, dist: f32, energy: Option<f32>, flown: f32, armor: crate::gfcm::BodyArmor) -> Option<crate::gfcm::Effect> {
        let roll = 1 + (next_rng(&mut self.rng) >> 33) as u32 % 100;
        let gunfire = self.gunfire.as_ref()?;
        let (name, suppressed) = ammo?;
        let ammo = gunfire.ammo(name, *suppressed)?;
        let worn = armor.on(part);
        Some(gunfire.effect_worn(ammo, energy.unwrap_or(ammo.kill_energy), part, (flown + dist) / 100.0, crate::gfcm::roll_for(roll, part, from, worn), worn))
    }

    /// How much health a bullet that does `effect` to the `part` of player `victim` takes: a
    /// wound's share (`player_wound`), but all of it for the wound that is the third to the legs
    /// or the tenth in all, and all of it for incapacitating or killing them
    fn player_bullet_damage(&self, victim: usize, effect: Option<crate::gfcm::Effect>, part: combat::BodyPart) -> f32 {
        use crate::gfcm::{LEG_WOUNDS_TO_FALL, MOST_WOUNDS};
        let p = &self.players[victim];
        let leg = matches!(part, combat::BodyPart::LeftLeg | combat::BodyPart::RightLeg);
        let falls = u32::from(p.wounds) + 1 >= MOST_WOUNDS || (leg && u32::from(p.leg_wounds) + 1 >= LEG_WOUNDS_TO_FALL);
        if effect == Some(crate::gfcm::Effect::Wounded) && falls {
            return p.hp;
        }
        combat::bullet_damage(effect, part, p.hp, player_wound())
    }

    /// What kind of noise the sound `name` is to the terrorists' ears (a door's by the names the
    /// level's doors make, a blast, or any other) and how far it carries, as `tick` hands them
    /// the sounds of a tick
    pub(crate) fn sound_noise(&self, name: &str) -> (terrorist::Noise, f32) {
        let door = (0..self.doors.len()).any(|i| self.door_start_sound(i, true).is_some_and(|n| n.eq_ignore_ascii_case(name)) || self.door_start_sound(i, false).is_some_and(|n| n.eq_ignore_ascii_case(name)));
        let noise = if door { terrorist::Noise::Door } else { hearing::classify(name, &[]) };
        (noise, hearing::reach(noise, self.reach_of(name)))
    }

    /// Takes each of the level's textures' surfaces from its surface file
    pub fn set_surfaces(&mut self, file: &crate::stp::Surfaces) {
        self.surfaces = self.level.materials.materials.iter().map(|m| file.material_of(&m.filename)).collect();
    }

    /// Reads the ladder wall strips of the `.sht` beside the level's MAP, for the rule of
    /// `ladder_walls`, the same for a game played alone and its replay. A level with none (no
    /// file) keeps the ladders of its transition lines whatever the rule says.
    /// The file is kept (`sht`), for the terrorists' cover.
    pub fn load_ladder_walls(&mut self, map_path: &std::path::Path) {
        let sht = crate::sht::read_with_planes(map_path, &self.level).ok();
        let strips = sht.as_ref().map(|sht| {
            let world = &self.world;
            let motions = ladder::StripMotions::from_files();
            ladder::from_walls(sht, world.params().height, motions, &ladder::ladder_lines(&self.level), |x, z, max_y| world.ground_at(x, z, max_y)).ladders
        });
        self.strip_ladders = strips;
        // And which faces of the rooms are their floors, for the rule of `stair_floor_fix`
        if let Some(sht) = &sht {
            self.world.set_listed_floors(&self.level, sht);
        }
        self.sht = sht;
        self.pick_ladders();
    }

    /// The ladders a live game has: the level's wall strips loaded (once) and chosen as the rule
    /// (`recording::live_ladder_walls`, with the card's `rules_off`) says. A game that builds a team's
    /// walking grid before its first frame sets the rules, and `rrlab --tactical-bake`, both call it,
    /// so that the grid they build is the same.
    pub fn use_live_ladders(&mut self, map_path: &std::path::Path, rules_off: &[String]) {
        if self.strip_ladders.is_none() {
            self.load_ladder_walls(map_path);
        }
        self.set_ladder_walls(crate::recording::live_ladder_walls(rules_off));
    }

    /// Holds these wall strips among the ladders (a level's own load, for tests that give one a strip)
    #[cfg(test)]
    pub(crate) fn set_strip_ladders(&mut self, strips: Option<Vec<Ladder>>) {
        self.strip_ladders = strips;
        self.pick_ladders();
    }

    /// Sorts the level's floors and walls by the original's slope rule, or by ours
    /// (`recording::Rules::original_slopes`; see `collision::CollisionWorld::set_original_slopes`).
    /// The walking grids are made from the level as it is sorted then, so a game sets it first.
    pub fn set_original_slopes(&mut self, on: bool) {
        self.world.set_original_slopes(on);
    }

    /// Stands bodies only on the floors the level's `.sht` lists among the faces of each room's own
    /// object (`CollisionWorld::set_listed_floors`, read with the ladders by `load_ladder_walls`), or
    /// on every face that faces up, as recordings before version 50 do
    /// (`recording::Rules::stair_floor_fix`)
    /// Keeps bodies on their floors (`recording::Rules::floor_bound`): the world refuses the step that
    /// would leave the floor under a body, and a body with none under it is put back
    pub fn set_floor_bound(&mut self, on: bool) {
        self.floor_bound = on;
        self.world.set_edge_hold(on);
    }

    pub fn set_stair_floor_fix(&mut self, on: bool) {
        self.world.set_floor_list(on);
    }

    /// Chooses the ladders of the level's wall strips (as the original has them) or of its
    /// transition lines (as recordings before version 26 have them)
    pub fn set_ladder_walls(&mut self, on: bool) {
        if self.ladder_walls != on {
            self.ladder_walls = on;
            self.pick_ladders();
        }
    }

    fn pick_ladders(&mut self) {
        // Climbs in progress are of the list that goes: the bodies let go (and fall, if over nothing)
        for p in &mut self.players {
            p.ladder = None;
        }
        self.ladders = match (&self.strip_ladders, self.ladder_walls) {
            (Some(strips), true) => strips.clone(),
            _ => self.line_ladders.clone(),
        };
    }

    /// Reads the surface file beside the level's MAP (`x.map`'s `x.stp`, as the sound reads it),
    /// the same for a game played alone, its replay, a server and its clients; none when the
    /// level has none
    pub fn load_surfaces(&mut self, map_path: &std::path::Path) {
        match crate::stp::Surfaces::read(&map_path.with_extension("stp")) {
            Some(file) => self.set_surfaces(&file),
            None => self.surfaces.clear(),
        }
    }

    /// The surface of the floor under `feet` (see `surfaces`), none where the level's file gives
    /// its texture none
    fn floor_surface(&self, feet: V3) -> Option<u32> {
        let m = self.world.raycast_hit([feet[0], feet[1] + 25.0, feet[2]], [0.0, -1.0, 0.0], 105.0).and_then(|h| h.material)?;
        self.surfaces.get(m).copied().flatten()
    }

    /// A step of a moving player's (`Sim::fear_and_stealth`): its foot set down on the floor it
    /// stands on, and, when its count of steps is out, its roll for noise. Whether it makes one.
    fn stealth_step(&mut self, slot: usize) -> bool {
        let floor = self.floor_surface(self.players[slot].player.pos);
        let zoomed = self.magnification(slot) > 1.0;
        let op = self.players[slot].operative;
        let mut rng = self.fear_rng;
        let mut whole = |lo: i32, hi: i32| lo + ((next_rng(&mut rng) >> 33) % (hi - lo + 1) as u64) as i32;
        let noisy = self.players[slot].steps.plant(floor, &mut whole)
            && original_ai::makes_noise(whole(1, 100), op.and_then(|o| o.alert), zoomed, op.map_or(50.0, |o| o.stealth));
        self.fear_rng = rng;
        noisy
    }

    /// Everyone down now, in a fixed order: the characters dead (not those the mission lays out as
    /// bodies), then the operatives out
    pub fn down_now(&self) -> Vec<Actor> {
        let npcs = self.npcs.iter().enumerate().filter(|(_, n)| n.health.is_dead() && !n.removed).map(|(i, _)| Actor::Npc(i));
        let players = self.players.iter().enumerate().filter(|(_, p)| p.active && p.respawn_at.is_some()).map(|(slot, _)| Actor::Player(slot));
        npcs.chain(players).collect()
    }

    /// The operatives' fear, `dt` on (`Sim::fear_and_stealth`): a hit frightens them, and their
    /// team still up calms them. With the original's rules (`Sim::original_terrorists`) anyone gone
    /// down anywhere since the last update frightens each, and its team leader's Leadership calms it.
    fn operatives_fear(&mut self, dt: f32) {
        let up = |p: &PlayerState| p.active && p.respawn_at.is_none() && p.hp > 0.0;
        let teams: Vec<Option<u32>> = self.players.iter().map(|p| up(p).then(|| p.operative.map(|o| o.team)).flatten()).collect();
        let original = self.original_terrorists;
        let downed = if original {
            let down = self.down_now();
            self.operative_downs.fresh(down).len() as u32
        } else {
            0
        };
        let mut rng = self.fear_rng;
        let mut unit = || (next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
        for (i, p) in self.players.iter_mut().enumerate() {
            if !up(p) {
                continue;
            }
            // Its team still up, itself among them; alone when no team tells of it
            let team_up = teams[i].map_or(1, |t| teams.iter().filter(|&&o| o == Some(t)).count() as u32);
            let hit = p.fear.hit_since(p.hp);
            let self_control = p.operative.map_or(50.0, |o| o.self_control);
            let leadership = original.then(|| p.operative.map_or(50.0, |o| o.leadership));
            original_ai::operative_fear(&mut p.fear, hit, team_up, downed, leadership, self_control, dt, &mut unit);
        }
        self.fear_rng = rng;
    }

    /// Takes how far each sound carries, what bullets do and what blasts do from every `soundvol.txt`, `gfcm.txt` and
    /// `ecm.txt` of the search path, a mod's adding to the game's, or from the first of each alone
    /// (`recording::Rules::sound_layers`)
    pub fn set_sound_layers(&mut self, on: bool) {
        if self.sound_layers != on {
            self.sound_layers = on;
            let path = "data/sound/soundvol.txt";
            let text = if on { crate::sound::volumes_text(crate::gamedata::read_every(path)) } else { crate::gamedata::read_to_string(path).unwrap_or_default() };
            (self.reaches, self.ranges) = (crate::sound::reaches(&text), crate::sound::ranges(&text));
            let gunfire = "data/kit/gfcm.txt";
            self.gunfire = if on { crate::gfcm::layered(&crate::gamedata::read_every(gunfire)) } else { crate::gfcm::read(std::path::Path::new(gunfire)).ok() };
            self.ecm = if on { crate::ecm::Ecm::load_layers() } else { crate::ecm::Ecm::load() };
        }
    }

    pub fn sound_layers(&self) -> bool {
        self.sound_layers
    }

    /// How far a sound carries, none when soundvol.txt does not have it
    fn reach_of(&self, name: &str) -> f32 {
        self.reaches.get(&name.to_ascii_lowercase()).copied().unwrap_or(0.0)
    }

    /// The range a sound is heard over: its line in soundvol.txt, else `none`
    fn range_or(&self, name: &str, none: (f32, f32)) -> (f32, f32) {
        self.ranges.get(&name.to_ascii_lowercase()).copied().unwrap_or(none)
    }

    /// Whose a sound made by `by` is, as the terrorists' ears tell sides apart
    fn side_of(&self, by: SoundBy) -> hearing::Side {
        match by {
            SoundBy::Player(_) => hearing::Side::Operative,
            SoundBy::Npc(i) if self.is_hostage(i) => hearing::Side::Hostage,
            SoundBy::Npc(_) => hearing::Side::Terrorist,
        }
    }

    /// A sound the terrorists may hear by the original's kinds (`original_hearing`), at `at`, of
    /// `kinds` (`hearing::Kind` bits), whose it is, heard over `range` (near, far), made by
    /// character `by` if one. They hear it the next time they listen. Nothing without the rule.
    pub(crate) fn emit(&mut self, at: V3, kinds: u16, side: hearing::Side, range: (f32, f32), by: Option<usize>) {
        if self.original_hearing {
            self.heard.push(hearing::Heard { at, min: range.0, max: range.1, kinds, side, by });
        }
    }

    /// The sound door `i` makes as it starts to open (`opening`) or to close: its record's name, with
    /// "NONE" the wooden door's (`door_sounds`, except silent on automatic doors under `auto_doors`)
    pub(crate) fn door_start_sound(&self, i: usize, opening: bool) -> Option<String> {
        door_sound_name(&self.doors, self.door_sounds, self.auto_doors, i, opening)
    }

    /// Door `i`'s sound `name`, made at its middle by `by`: heard by the players and, as a door's
    /// noise, by the hearing; pushed onto `out`
    pub(crate) fn play_door_sound(&mut self, i: usize, name: String, by: SoundBy, out: &mut Vec<Event>) {
        self.play_door_sound_opt(i, name, Some(by), out);
    }

    /// Door `i`'s sound `name`, made at its middle by `by` (or neutral world side when `None`)
    pub(crate) fn play_door_sound_opt(&mut self, i: usize, name: String, by: Option<SoundBy>, out: &mut Vec<Event>) {
        let at = self.doors[i].center(self.door_states[i].open);
        self.emit_door_opt(&name, at, by);
        out.push(Event::Sound { name, at: Some(at), gain: 1.0, by });
    }

    /// A door's noise as `emit` takes it: the door sound `name` at `at`, made by `by`, heard over
    /// the original's door range and then the sound's own line
    fn emit_door(&mut self, name: &str, at: V3, by: SoundBy) {
        self.emit_door_opt(name, at, Some(by));
    }

    fn emit_door_opt(&mut self, name: &str, at: V3, by: Option<SoundBy>) {
        if self.original_hearing && !name.eq_ignore_ascii_case("none") {
            let range = self.range_or(name, hearing::DOOR_RANGE);
            let (side, maker) = match by {
                Some(who) => (self.side_of(who), match who { SoundBy::Npc(i) => Some(i), SoundBy::Player(_) => None }),
                None => (hearing::Side::World, None),
            };
            self.emit(at, hearing::Kind::Door.bit(), side, range, maker);
        }
    }

    /// A voice (a cry when hurt or killed) as `emit` takes it: speech, heard by no one, which only
    /// a trigger plan's `Sound Speech` notices
    fn emit_voice(&mut self, name: &str, at: V3, side: hearing::Side, by: Option<usize>) {
        if self.original_hearing {
            let range = self.range_or(name, hearing::SPEECH_RANGE);
            self.emit(at, hearing::Kind::Speech.bit(), side, range, by);
        }
    }

    /// A draw from 0 to 1 for what character `who` shouts, the `salt`th of this tick. It is made
    /// from the tick and who it is, so that it moves none of the game's own draws.
    pub(crate) fn voice_draw(&self, who: usize, salt: u64) -> f32 {
        let mut z = ((self.tick_number() as u64) << 32 ^ (who as u64) << 8 ^ salt).wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Character `k` shouts the `variant`th line of `bark` in its own voice, where it stands, heard
    /// as speech
    pub(crate) fn bark(&mut self, k: usize, bark: crate::voice::Bark, variant: usize, ev: &mut Vec<Event>) {
        let at = self.npcs[k].pos;
        let name = crate::voice::bark(self.npcs[k].voice, bark, variant);
        self.emit_voice(&name, at, self.side_of(SoundBy::Npc(k)), Some(k));
        ev.push(Event::Log(format!("t={:.2} character {k} shouts {name}", self.time)));
        ev.push(Event::Sound { name, at: Some(at), gain: 1.0, by: Some(SoundBy::Npc(k)) });
    }

    /// A terrorist (`k`) who has just shot an operative down taunts him, half the time, with one of
    /// his two lines (`terrorist_barks`)
    fn kill_taunt(&mut self, k: usize, ev: &mut Vec<Event>) {
        if !self.terrorist_barks || self.npcs.get(k).is_none_or(|n| n.mind.is_none() && !n.terrorist) {
            return;
        }
        if let Some(variant) = original_ai::kill_taunt(self.voice_draw(k, 1), self.voice_draw(k, 2)) {
            self.bark(k, crate::voice::Bark::Death, variant, ev);
        }
    }

    /// The room (by its number) a sound at `at`, or an ear standing at `at`, is in as sound goes
    /// through the portals, as the sounds played to the player are placed; none outside the rooms
    pub(crate) fn sound_room(&self, at: V3) -> Option<u32> {
        self.level.rooms.locate([at[0], at[1] + 50.0, at[2]], None).and_then(|i| self.visibility.number_of(i))
    }

    /// The rooms whose volumes hold a person standing at `feet` round the waist (`hint` is the
    /// one they were last in). What walks and paths go by: the terrorists' walking grid is seeded
    /// from these, and hostage paths, a terrorist's step and the roster use them. The line tests
    /// for sight, bullets and what is heard use `line_rooms` instead.
    fn rooms_at(&self, feet: V3, hint: Option<usize>) -> Vec<u32> {
        self.rooms_by(RoomRule::Waist, feet, hint)
    }

    /// The rooms a person standing at `feet` is in for sight, bullets and what is heard (`hint` is
    /// the one they were last in): those whose volumes hold them round the waist, and the room
    /// whose floor they stand on, as the player's own view starts from (`standing_rooms`). The
    /// original's player is in the room their floor belongs to; the waist alone misses it, as many
    /// volumes are thin slabs at floor height (BT02's garden path, room 403, is 16 units high).
    /// Our rule, not the original's (whose rule for a line between two people is not known):
    /// every character gets the floor's room, and the waist's rooms besides, which our room to
    /// room line test needs where rooms overlap without a portal between them. Taking the floor's
    /// room alone blocked about three times as many clear lines (see `line_test_audit`).
    fn line_rooms(&self, feet: V3, hint: Option<usize>) -> Vec<u32> {
        self.rooms_by(RoomRule::Both, feet, hint)
    }

    fn rooms_by(&self, rule: RoomRule, feet: V3, hint: Option<usize>) -> Vec<u32> {
        let waist = || self.visibility.rooms_holding(&self.level, [feet[0], feet[1] + 50.0, feet[2]], hint);
        match rule {
            RoomRule::Waist => waist(),
            RoomRule::Floor => self.standing_rooms(feet, hint).0,
            RoomRule::Both => {
                let mut rooms = waist();
                for room in self.standing_rooms(feet, hint).0 {
                    if !rooms.contains(&room) {
                        rooms.push(room);
                    }
                }
                rooms.sort();
                rooms
            }
        }
    }

    /// The rooms whose volumes hold a person standing at `feet`
    pub fn rooms_of(&self, feet: V3) -> Vec<u32> {
        self.rooms_at(feet, None)
    }

    /// The body of player `slot`, who is down, falling and lying where they fell: the death motion
    /// the hit picked, from when it began, on their uniform's skeleton. None while they stand.
    pub fn fallen(&self, slot: usize) -> Option<characters::Npc> {
        let p = self.players.get(slot).filter(|p| p.active)?;
        p.respawn_at?;
        let hit = p.hit?;
        let mut body = characters::Npc { pos: p.player.pos, floor: p.player.pos[1], yaw: -dequantize(p.look.0), fall: p.fall, ..characters::Npc::default() };
        body.body = self.characters.as_ref().and_then(|c| c.worn.get(&slot).copied());
        body.health.state = combat::NpcState::Dead { motion: hit.motion, start: hit.start };
        body.health.zone = hit.zone;
        Some(body)
    }

    /// Chooses how `body`, just killed by a hit from `from`, falls (`characters::choose_fall`; it was
    /// `airborne` when killed, a player's body only), and with `corpse_clear` lays it down clear of the walls after (`characters::lay_down`)
    fn choose_fall(&self, body: &mut characters::Npc, from: combat::Facing, airborne: bool, roll: &mut dyn FnMut() -> u32) {
        let Some(chars) = &self.characters else { return };
        let (level, world) = (&self.level, &self.world);
        let in_room = |p: V3| !level.rooms.containing(p).is_empty();
        let own_room = self.fall_floor_room;
        let floor_names = |feet: V3, p: V3| if own_room {
            fall_floor_names(level, world, feet, p)
        } else {
            level.rooms.section_names(p).into_iter().map(str::to_string).collect::<Vec<_>>()
        };
        let (sht, strips) = (self.sht.as_ref(), self.fall_floor_room);
        let push = |a: V3, b: V3, r: f32, h: f32| fall_push(world, sht, strips, a, b, r, h);
        // The rooms of the level's `.sht`, where the original probes a fallen body's floors; a level
        // without one keeps the older probe
        let rooms_at = |p: V3| sht.and_then(|s| sht_room_at(s, p)).into_iter().collect::<Vec<u32>>();
        let floor_in = |room: u32, p: V3| sht.and_then(|s| sht_floor_in(s, room, p));
        let rooms = sht.filter(|_| strips).map(|s| characters::FallRooms {
            rooms_at: &rooms_at,
            own: sht_room_at(s, [body.pos[0], body.floor, body.pos[2]]).into_iter().collect(),
            floor_in: &floor_in,
            airborne,
        });
        let ground = characters::FallGround { world, in_room: &in_room, floor_names: &floor_names, push: &push, as_original: strips, rooms };
        characters::choose_fall(chars, &ground, body, from, roll);
        if self.corpse_clear {
            let chosen = (body.health.state, body.pos, body.yaw);
            characters::lay_down(chars, world, body);
            // Laid down another way, what the walls took from the fall chosen is no longer the body's
            if (body.health.state, body.pos, body.yaw) != chosen {
                body.fall = characters::FallHold::Head;
            }
        }
    }

    /// Character `i`, just killed by a hit from `from`, falls as `choose_fall` chooses
    fn fell(&mut self, i: usize, from: combat::Facing) {
        let Some(mut body) = self.npcs.get(i).cloned() else { return };
        // On a stair the game's dice pick among the stair falls; elsewhere nothing is drawn
        let mut dice = self.rng;
        // Its fall and its lying down are checked against the walls of its own rooms (`body_rooms`)
        let own = self.body_rooms.then(|| Sim::rooms_of_body(&self.visibility, &self.level, &self.world, self.sht.as_ref(), self.culling, [body.pos[0], body.floor, body.pos[2]], &mut body.walk_rooms));
        let before = own.map(|rooms| Sim::enter_rooms(&mut self.world, &mut self.applied_rooms, rooms));
        self.choose_fall(&mut body, from, false, &mut || {
            next_rng(&mut dice);
            (dice >> 33) as u32
        });
        if let Some(before) = before {
            Sim::leave_rooms(&mut self.world, &mut self.applied_rooms, before);
        }
        self.rng = dice;
        self.npcs[i] = body;
    }

    /// Player `slot`, just killed by a hit from `from`, falls as `choose_fall` chooses
    fn player_fell(&mut self, slot: usize, from: combat::Facing) {
        let Some(mut body) = self.fallen(slot) else { return };
        // The game's dice as the hit left them, other bits than the fall's: drawing again here would
        // move every later roll of a game between players
        let dice = self.rng;
        let airborne = !self.players[slot].player.on_ground;
        self.choose_fall(&mut body, from, airborne, &mut || (dice >> 1) as u32);
        let combat::NpcState::Dead { motion, .. } = body.health.state else { return };
        let p = &mut self.players[slot];
        if let Some(hit) = p.hit.as_mut() {
            hit.motion = motion;
        }
        p.player.pos[0] = body.pos[0];
        p.player.pos[2] = body.pos[2];
        p.fall = body.fall;
        if body.yaw != -dequantize(p.look.0) {
            p.look.0 = quantize(-body.yaw);
        }
    }

    /// The rooms whose volumes the segment from `a` to `b` passes through
    fn rooms_crossing(&self, a: V3, b: V3) -> Vec<u32> {
        self.level.rooms.crossing(a, b).into_iter().filter_map(|i| self.level.rooms.rooms[i].section_name.parse().ok()).collect()
    }

    /// The rooms with walls round them (not open to the sky: their flash setting is not the
    /// outdoors') whose volumes, stood up to the height of their walls, the segment from `a` to
    /// `b` passes through. A volume is often a slab on the floor, under the walls a line at eye
    /// height meets: a stairwell's box standing in a hall. An open room is left out: its walls
    /// can wrap round the rooms inside it (rm05's plane, whose outside runs through its cabin).
    /// Our rule, not the original's (not known): both the standing up and leaving out the open
    /// rooms were chosen by the audit in `line_test_audit`.
    fn walled_rooms_crossing(&self, a: V3, b: V3) -> Vec<u32> {
        self.level.rooms.rooms.iter().enumerate().filter(|(_, room)| room.flash_space != crate::map::FlashSpace::Open).filter_map(|(i, room)| {
            let n = self.visibility.number_of(i)?;
            let heights = self.visibility.height(n);
            room.sherman_levels.iter().flat_map(|l| &l.tm_with_aabb).any(|v| v.crossed_up_to(a, b, heights)).then_some(n)
        }).collect()
    }

    /// Whether door `i` is a sealed leaf (`Door::sealed`) that nothing opens, under the rule of
    /// `portal_lines` (version 61)
    /// With `door_glass`, each pane a door's record names goes where the leaf is now, and stops no
    /// one while the door is not shut (see `door_glass`)
    fn move_door_glass(&mut self) {
        if !self.door_glass {
            return;
        }
        if self.door_panes.len() != self.panes.len() {
            self.door_panes = self.panes.iter().map(|p| {
                let d = self.doors.iter().position(|d| d.attachments.contains(&p.object))?;
                Some((d, p.tris.clone()))
            }).collect();
        }
        for (i, held) in self.door_panes.iter().enumerate() {
            let Some((d, shut_tris)) = held else { continue };
            let (door, open) = (&self.doors[*d], self.door_states[*d].open);
            for (t, s) in self.panes[i].tris.iter_mut().zip(shut_tris) {
                t.p = s.p.map(|p| door.place(p, open));
            }
            if self.broken_at[i].is_none() {
                if self.door_states[*d].closed() {
                    self.world.switch_on(&self.panes[i].name);
                } else {
                    self.world.switch_off(&self.panes[i].name);
                }
            }
        }
    }

    fn door_sealed(&self, i: usize) -> bool {
        self.portal_lines && !self.adoors_open && self.doors.get(i).is_some_and(|d| d.sealed())
    }

    /// Whether shots go through the rooms reached through portals only: the rule is on and the
    /// level's `.sht`, which finds a man's floor room, is loaded
    fn portal_shots(&self) -> bool {
        self.portal_lines && self.sht.is_some()
    }

    /// The room(s) a shot from `by` at `eye` walks from, `room` being the room of the shooter's
    /// floor. From version 74 (`shot_one_room`), this is always a single room: `room`, or the room
    /// across the first doorway of `room` crossed by the line from `feet + body_height` to `eye`.
    /// Before version 74 (`eye_rooms`), keeps the older `rooms_past` list for replay parity.
    fn shot_start_rooms(&self, by: Shooter, room: u32, eye: V3) -> Vec<u32> {
        if self.shot_one_room {
            let (feet, crouched) = match by {
                Shooter::Player(s) => (self.players[s].player.pos, self.players[s].player.crouched),
                Shooter::Character(i) => ([self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]], terrorist::kneels(self.npcs[i].stance)),
            };
            let body = [feet[0], feet[1] + self.world.params().body_height(crouched), feet[2]];
            return vec![self.visibility.room_at_eye(room, body, eye)];
        }
        let mut rooms = vec![room];
        if self.eye_rooms {
            rooms.extend(self.visibility.rooms_past(&self.level, room, eye, &self.ray_portals()));
        }
        rooms
    }

    /// The one room a shot fired by `by` from `eye` starts its walk in, when shots go through the
    /// rooms reached through portals only (`portal_lines`): the room of the floor the shooter
    /// stands on, as the original's world ray starts in the man's own room (`view_room`). None
    /// when the rule is off, or no floor is found, where the rooms round the shooter are used.
    fn portal_start(&self, by: Shooter, eye: V3) -> Option<u32> {
        if !self.portal_shots() {
            return None;
        }
        let feet = match by {
            Shooter::Player(s) => self.players[s].player.pos,
            Shooter::Character(i) => [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]],
        };
        self.sht_floor_room(feet).or_else(|| self.sht_floor_room(eye))
    }

    /// The rooms a bullet from `eye` along `dir`, starting in the rooms `from`, flies into
    /// through the portals it crosses
    fn flight(&self, eye: V3, dir: V3, from: &[u32]) -> Vec<u32> {
        let far = [eye[0] + dir[0] * 20000.0, eye[1] + dir[1] * 20000.0, eye[2] + dir[2] * 20000.0];
        self.visibility.rooms_along(from, &[], eye, far, &self.ray_portals()).unwrap_or_default()
    }

    /// The doorways shut to rays (bullets, sight): those `blocked_portals` has shut, but for a
    /// doorway with a door whose leaf has no body for rays (its 3D collision type is "none",
    /// BT03's glass doors), which bullets and eyes go through
    fn ray_portals(&self) -> std::borrow::Cow<'_, [bool]> {
        let open = |d: &Door| d.ray_body == crate::door::RayBody::None && d.portal.is_some_and(|p| self.blocked_portals.get(p) == Some(&true));
        if !self.doors.iter().any(open) {
            return std::borrow::Cow::Borrowed(&self.blocked_portals);
        }
        let mut shut = self.blocked_portals.clone();
        for d in self.doors.iter().filter(|d| open(d)) {
            if let Some(p) = d.portal {
                shut[p] = false;
            }
        }
        std::borrow::Cow::Owned(shut)
    }

    /// Whether nothing stops a bullet between `a`, in the rooms `from`, and `b`, in the rooms
    /// `to`: the line goes from room to room through portals to get there, and strikes none of
    /// those rooms' faces on the way. Unbroken glass stops it (for what is heard; see `sight_clear`).
    fn line_clear(&self, a: V3, from: &[u32], b: V3, to: &[u32]) -> bool {
        self.clear_between(a, from, b, to, true)
    }

    /// Whether a terrorist's eyes at `eye`, in the rooms `from`, see the point `to`, in the rooms
    /// `rooms`, with nothing in the way: the line of `sight_clear`, a shot that reaches it, and no
    /// smoke between. The one copy of the terrorists' line test, which the elite operatives use too.
    pub(crate) fn sees_clear_in(&self, eye: V3, from: &[u32], to: V3, rooms: &[u32]) -> bool {
        self.sight_clear(eye, from, to, rooms) && self.shot_reach(eye, to) >= dist3(eye, to) - 1.0 && self.smoke_between(eye, to).is_none()
    }

    /// `sees_clear_in` for eyes at `eye` of someone standing upright (the rooms are those of their
    /// feet, one eye height down) and a point `to` on a body standing at its feet (the rooms are
    /// those of the feet, `to`'s height down)
    pub(crate) fn sees_clear(&self, eye: V3, to: V3) -> bool {
        let params = self.world.params();
        let from = self.line_rooms([eye[0], eye[1] - params.eye_height, eye[2]], None);
        let rooms = self.line_rooms([to[0], to[1] - 0.65 * params.body_height(false), to[2]], None);
        self.sees_clear_in(eye, &from, to, &rooms)
    }

    /// Whether a noise at `at` that carries `reach` units, of the kind `noise`, reaches ears at
    /// `ear` (one eye height up from someone's feet), and how: `carried` with the rooms of both
    /// filled in
    pub(crate) fn hears(&self, noise: terrorist::Noise, at: V3, reach: f32, ear: V3) -> Option<hearing::Carried> {
        if dist3(ear, at) > reach {
            return None;
        }
        let at_rooms = self.line_rooms(at, None);
        let rooms = self.line_rooms([ear[0], ear[1] - self.world.params().eye_height, ear[2]], None);
        self.carried(noise, at, reach, &at_rooms, ear, &rooms)
    }

    /// As `line_clear`, for a terrorist's eyes: unbroken glass does not hide anyone. The
    /// original's rule for glass in its terrorists' sight is not known; ours lets them see
    /// through a pane, as the teammates do, and fire through it, breaking it.
    fn sight_clear(&self, a: V3, from: &[u32], b: V3, to: &[u32]) -> bool {
        self.clear_between(a, from, b, to, false)
    }

    /// The line test under `line_clear` and `sight_clear`, `glass` whether unbroken panes stop it.
    /// Its rules are ours, not the original's (whose test for a line between two people is not
    /// known): the line walks from room to room through the portals it crosses (`rooms_along`);
    /// the faces that can stop it are those of its rooms, of both ends' rooms (`line_rooms`: the
    /// waist's and the floor's), of the rooms whose volumes it crosses, of the walled rooms whose
    /// volumes stood up it crosses (`walled_rooms_crossing`), and of the rooms next door beyond
    /// the portals to them. These were chosen by an audit against a ray at every face of the level
    /// (the ignored test `line_test_audit`): lines let through a face and clear lines stopped.
    fn clear_between(&self, a: V3, from: &[u32], b: V3, to: &[u32], glass: bool) -> bool {
        #[cfg(test)]
        let plain = {
            LINE_TESTS.with(|n| n.set(n.get() + 1));
            PLAIN_LINES.with(|p| p.get())
        };
        #[cfg(not(test))]
        let plain = false;
        let d = dist3(a, b);
        let Some(mut rooms) = self.visibility.rooms_along(from, to, a, b, &self.ray_portals()) else { return false };
        // Both ends' rooms' walls too, and those of every room the line passes through: in a
        // room that holds the whole level (rm16's grounds) the line goes from room to room
        // without leaving it, and would leave out the walls of the rooms inside
        rooms.extend(from.iter().chain(to));
        rooms.extend(self.rooms_crossing(a, b));
        if !plain {
            rooms.extend(self.walled_rooms_crossing(a, b));
        }
        let dir = [(b[0] - a[0]) / d, (b[1] - a[1]) / d, (b[2] - a[2]) / d];
        let hit_in = |from: V3, far: f32, rooms: &[u32]| if glass { self.world.bullet_hit_in(from, dir, far, rooms) } else { self.world.sight_hit_in(from, dir, far, rooms) };
        if hit_in(a, d, &rooms).is_some_and(|h| h.dist < d - 1.0) {
            return false;
        }
        if plain {
            return true;
        }
        // And the walls of the rooms next door, beyond the portals to them, as they stand round a
        // player: a room inside the one the line stays in (a stairwell's box in a hall, the outside
        // of a building in the grounds round it) can stand in its way. Our rule (see above).
        rooms.sort_unstable();
        rooms.dedup();
        let along = |t: f32| [a[0] + dir[0] * t, a[1] + dir[1] * t, a[2] + dir[2] * t];
        for next in self.visibility.solid_rooms(&self.level, &rooms, &[], &[]) {
            if rooms.contains(&next.room) {
                continue;
            }
            let kept = |p: V3| next.keep.is_empty() || next.keep.iter().any(|k| k[0] * p[0] + k[1] * p[1] + k[2] * p[2] + k[3] >= 0.0);
            let mut gone = 0.0;
            while let Some(h) = hit_in(along(gone), d - gone, &[next.room]) {
                gone += h.dist;
                if gone >= d - 1.0 {
                    break;
                }
                if kept(along(gone)) {
                    return false;
                }
                gone += 0.5;
            }
        }
        true
    }

    /// A bullet striking the level, if `wall` says it does: among the faces of `rooms` if
    /// given, else what is solid around the players. By the original's hearing the impact is a
    /// sound of `by`'s only when the struck texture is in the level's surface file and its surface
    /// has a hit sound; it is heard over that sound's line.
    fn strike_level(&mut self, eye: V3, dir: V3, wall: Option<f32>, rooms: Option<&[u32]>, by: Shooter, ev: &mut Vec<Event>) -> Option<Target> {
        let hit = match rooms {
            Some(rooms) => self.world.bullet_hit_in(eye, dir, 20000.0, rooms),
            None => self.world.bullet_hit(eye, dir, 20000.0),
        };
        if let Some(hit) = wall.and(hit) {
            let point = [eye[0] + dir[0] * hit.dist, eye[1] + dir[1] * hit.dist, eye[2] + dir[2] * hit.dist];
            let surface = self.surface_of(hit.material);
            let material = hit.material.and_then(|m| self.level.materials.materials.get(m)).map_or("?", |m| m.filename.as_str()).to_string();
            next_rng(&mut self.rng);
            let code = hit.material.and_then(|m| self.surfaces.get(m).copied().flatten());
            if let Some(sound) = crate::stp::bullet_hit_sound(code, self.rng).filter(|_| self.original_hearing) {
                let (range, side) = (self.range_or(sound, hearing::SOURCE_RANGE), self.side_of(by.into()));
                let maker = match by { Shooter::Character(i) => Some(i), Shooter::Player(_) => None };
                self.emit(point, hearing::Kind::BulletHit.bit(), side, range, maker);
            }
            let struck = self.keeping().then(|| Target::Wall { at: point, material: material.clone(), surface: format!("{surface:?}"), dist: hit.dist });
            ev.push(Event::BulletHit { point, normal: hit.normal, dir, surface, material, dist: hit.dist, seed: self.rng });
            return struck;
        }
        None
    }

    /// Grenades in the air: they bounce off the level and go off when the fuse runs out
    fn update_grenades(&mut self, dt: f32, ev: &mut Vec<Event>) {
        let now = self.time;
        let mut blasts: Vec<(V3, Occupant, Option<Side>, crate::equipment::Class, String, bool, Option<u32>)> = Vec::new();
        self.smoke.retain(|c| now - c.born < grenade::SMOKE_SECONDS);
        let mut thrown = std::mem::take(&mut self.thrown);
        let mut landed: Vec<(Occupant, String, V3)> = Vec::new();
        for t in thrown.iter_mut() {
            let was_at_rest = t.grenade.at_rest;
            let thrower = self.sound_by(t.by);
            // A leaf that moved into it this tick pushes it on, and wakes it if it lay still
            if self.thrown_collision {
                for &(d, from, to) in &self.leaves_moved {
                    if let Some(push) = self.world.leaf_push(d, from, to, t.grenade.pos, grenade::RADIUS) {
                        t.grenade.pushed(push.pos, push.normal, mul3(push.motion, 1.0 / dt));
                    }
                }
            }
            let flew_from = t.grenade.pos;
            if self.thrown_collision && !t.grenade.at_rest {
                if self.thrown_one_room && t.room.is_none() {
                    t.room = self.sht_floor_room(t.grenade.pos);
                }
                let rooms = match t.room {
                    Some(room) if self.thrown_one_room => Some(self.visibility.solid_rooms(&self.level, &[room], &[], &[t.grenade.pos])),
                    _ => self.thrown_rooms(t.grenade.pos),
                };
                self.set_applied_rooms(rooms);
            }
            // With `thrown_collision` the flight breaks the pane it strikes as it goes; before it, a
            // pane near any bounce was looked for afterwards
            let bounces = if self.thrown_collision {
                self.fly_thrown(&mut t.grenade, dt, thrower, ev);
                Vec::new()
            } else {
                t.grenade.update(dt, &self.world)
            };
            let g = &mut t.grenade;
            for b in bounces {
                // Glass: it goes through, shattering the pane, slowed and knocked off line
                let heading = unit3(b.incoming);
                let behind = [b.point[0] - heading[0] * 20.0, b.point[1] - heading[1] * 20.0, b.point[2] - heading[2] * 20.0];
                let pane = self.panes.iter().enumerate()
                    .filter(|(i, _)| !self.glass_bounce && self.broken_at[*i].is_none())
                    .filter_map(|(i, p)| p.raycast(behind, heading).filter(|d| *d < 45.0).map(|d| (i, d)))
                    .min_by(|a, c| a.1.total_cmp(&c.1));
                if let Some((gi, _)) = pane {
                    self.through_pane(g, gi, &b, thrower, ev);
                    g.pos = [b.point[0] + heading[0] * 12.0, b.point[1] + heading[1] * 12.0, b.point[2] + heading[2] * 12.0];
                    continue;
                }
                ev.push(self.bounce_sound(&b, thrower));
            }
            // Its room changes only where its flight this tick went through a portal of that room
            if let Some(room) = t.room.filter(|_| self.thrown_one_room) {
                t.room = Some(self.visibility.through_portal(room, flew_from, t.grenade.pos).unwrap_or(room));
            }
            if t.grenade.at_rest && !was_at_rest {
                landed.push((t.by, t.def.as_ref().map_or("Grenade".to_string(), |d| d.class_name().to_string()), t.grenade.pos));
            }
            if t.bursts(self.smoke_cloud) {
                let record = t.def.as_ref().map_or("Grenade".to_string(), |d| d.class_name().to_string());
                blasts.push((t.grenade.pos, t.by, t.side, t.def.as_ref().map_or(crate::equipment::Class::Frag, |d| d.class), record, t.def.as_ref().is_some_and(|d| d.is_smoke()), t.room.filter(|_| self.thrown_one_room)));
            }
        }
        let cloud = self.smoke_cloud;
        thrown.retain(|t| !t.bursts(cloud));
        self.thrown = thrown;
        // The blasts reach what is solid around the players, as before
        if self.thrown_collision {
            self.apply_union_rooms();
        }
        for (by, kind, at) in landed {
            self.note(Trace::Grenade { t: now, what: "landed", by: (by.slot < self.players.len()).then_some(Actor::Player(by.slot)), kind, at });
        }
        for (c, by, side, class, record, smoke, room) in blasts {
            self.note(Trace::Grenade { t: now, what: "exploded", by: (by.slot < self.players.len()).then_some(Actor::Player(by.slot)), kind: record.clone(), at: c });
            // A smoke grenade's class in its file is the frag's: it goes off as one does, unless
            // the cloud is wanted
            match class {
                _ if smoke && self.smoke_cloud => self.smoke_burst(c, ev),
                // A smoke grenade without its cloud keeps its own point
                crate::equipment::Class::Frag if smoke => self.blast(c, by, side, &record, None, ev),
                // Played from just above the grenade, as the original plays it.
                // Spread from the grenade's own room, as the original's spread starts.
                crate::equipment::Class::Frag => self.blast(c, by, side, &record, Some(([c[0], c[1] + grenade::BLAST_SOUND_ABOVE, c[2]], room)), ev),
                crate::equipment::Class::Flashbang => self.flashbang(c, by, side, &record, ev),
            }
        }
    }

    /// A grenade's flight for `dt` (`thrown_collision`): it bounces off what it meets, and the
    /// pane it strikes breaks where it struck it, the grenade flying on through for the rest of the
    /// tick from there
    fn fly_thrown(&mut self, g: &mut Grenade, dt: f32, thrower: Option<SoundBy>, ev: &mut Vec<Event>) {
        g.fuse -= dt;
        if g.at_rest {
            return;
        }
        g.spin += (g.vel[0].powi(2) + g.vel[1].powi(2) + g.vel[2].powi(2)).sqrt() * dt * 2.0;
        let mut left = dt;
        // A pane breaks once and is gone, so this ends
        loop {
            // With `glass_bounce` an intact pane is struck as any surface is: the grenade bounces
            // off it and it stays whole
            let (bounces, rest) = g.fly(left, &self.world, !self.glass_bounce);
            let mut broke = false;
            for b in &bounces {
                match b.pane {
                    Some(gi) if gi < self.panes.len() && self.broken_at[gi].is_none() => {
                        self.through_pane(g, gi, b, thrower, ev);
                        broke = true;
                    }
                    _ => ev.push(self.bounce_sound(b, thrower)),
                }
            }
            if !broke || rest <= 0.0 {
                break;
            }
            left = rest;
        }
    }

    /// Grenade `g` breaks pane `gi` where `b` struck it, and goes on through it, slowed and
    /// knocked a little off line
    fn through_pane(&mut self, g: &mut Grenade, gi: usize, b: &grenade::Bounce, thrower: Option<SoundBy>, ev: &mut Vec<Event>) {
        let heading = unit3(b.incoming);
        self.broken_at[gi] = Some(self.time);
        self.world.switch_off(&self.panes[gi].name);
        next_rng(&mut self.rng);
        let rng = self.rng;
        ev.push(Event::Glass { pane: gi, at: b.point, dir: heading, seed: rng });
        let wobble = |bits: u64| ((bits & 0xFFFF) as f32 / 32768.0 - 1.0) * 0.18;
        let (sx, sy, sz) = (wobble(rng >> 8), wobble(rng >> 24), wobble(rng >> 40));
        let speed = (b.incoming[0].powi(2) + b.incoming[1].powi(2) + b.incoming[2].powi(2)).sqrt() * 0.6;
        g.vel = mul3(unit3([heading[0] + sx, heading[1] + sy, heading[2] + sz]), speed);
        g.at_rest = false;
        ev.push(Event::Sound { name: "C_GBRKMD.WAV".to_string(), at: Some(b.point), gain: 1.0, by: thrower });
    }

    /// The sound of a grenade striking what `b` says, by the surface. By the original's hearing it
    /// is weapon handling (Combat), the world's, over the sound's line.
    fn bounce_sound(&mut self, b: &grenade::Bounce, thrower: Option<SoundBy>) -> Event {
        let name = match self.surface_of(b.material) {
            Surface::Metal => "C_GRMET.WAV",
            Surface::Wood => "C_GRWOD.WAV",
            Surface::Earth | Surface::Soft => "C_GREAR.WAV",
            _ => "C_GRCON.WAV",
        };
        let range = self.range_or(name, hearing::SOURCE_RANGE);
        self.emit(b.point, hearing::Kind::Combat.bit(), hearing::Side::World, range, None);
        Event::Sound { name: name.to_string(), at: Some(b.point), gain: (b.speed / 500.0).clamp(0.25, 1.0), by: thrower }
    }

    /// A smoke grenade goes off at `c` with the cloud option on: it harms no one, and leaves a
    /// cloud that sight does not go through for some seconds (our addition: the original has none)
    fn smoke_burst(&mut self, c: V3, ev: &mut Vec<Event>) {
        let now = self.time;
        next_rng(&mut self.rng);
        ev.push(Event::Smoke { point: c, seed: self.rng });
        ev.push(Event::Log(format!("t={now:.2} smoke went off at ({:.0}, {:.0}, {:.0}), a cloud for {:.0}s", c[0], c[1], c[2], grenade::SMOKE_SECONDS)));
        // Its middle is lifted a little off the floor it lies on, so that it fills the height of a person
        self.smoke.push(grenade::SmokeCloud { pos: [c[0], c[1] + grenade::SMOKE_LIFT, c[2]], born: now });
    }

    /// How far from `a` toward `b` sight goes before smoke stops it, if it does
    pub fn smoke_between(&self, a: V3, b: V3) -> Option<f32> {
        if self.smoke.is_empty() {
            return None;
        }
        grenade::smoke_reach(&self.smoke, self.time, a, b)
    }

    /// Whether the operative the AI plays in slot `i` is stunned by a flash now
    pub fn operative_stunned(&self, i: usize) -> bool {
        self.players.get(i).is_some_and(|p| self.time < p.stunned_until)
    }

    /// Where character `i` stands, for a blast: by its model if the game has them, else by where
    /// it was put
    fn npc_placement(&self, i: usize) -> combat::Placement {
        let n = &self.npcs[i];
        match &self.characters {
            Some(chars) => chars.placement(n),
            None => combat::Placement { pos: [n.pos[0], n.floor, n.pos[2]], yaw_deg: n.yaw, scale: n.scale },
        }
    }

    /// A roll of a hundred-sided die, 1 to 100
    fn d100(&mut self) -> u32 {
        1 + (next_rng(&mut self.rng) >> 33) as u32 % 100
    }

    /// What an explosion of the class `record` at `c` does to the characters and players it
    /// reaches (see `ecm`): each is tried at three points, at the distance of each in meters,
    /// where nothing solid is between it and the blast, and each point rolls for itself. Nobody
    /// is spared, the one who threw it and their side included. Returns what the players got of
    /// the stun chart, as (player, stun state).
    fn explosion_damage(&mut self, c: V3, by: Occupant, side: Option<Side>, record: &str, ev: &mut Vec<Event>) -> Vec<(usize, crate::ecm::Stun)> {
        use crate::ecm::Stun;
        let Some(zone) = self.ecm.explosion(record).map(|e| e.zone.clone()) else { return Vec::new() };
        let mut reach = zone.kill_range.max(zone.stun_range) * grenade::UNITS_PER_METER;
        // As the original's: the chart is tried only within the blast radius itself (a flashbang's
        // is one meter; its 13 m "stun range" is the flash's, not the chart's)
        if self.original_flash {
            if let Some(e) = self.ecm.explosion(record).filter(|e| e.blast_radius > 0.0) {
                reach = reach.min(e.blast_radius * grenade::UNITS_PER_METER);
            }
        }
        let owner = by.slot;
        let theirs = self.present(by);
        let now = self.time;

        // Characters
        for i in 0..self.npcs.len() {
            if self.npcs[i].health.is_dead() {
                continue;
            }
            let place = self.npc_placement(i);
            let mut stun = Stun::Nothing;
            let mut told = false;
            for up in grenade::SAMPLES {
                let at = [place.pos[0], place.pos[1] + up, place.pos[2]];
                let d = dist3(c, at);
                if d >= reach || !grenade::clear_between(&self.world, c, at) {
                    continue;
                }
                let roll = self.d100();
                let chest = self.armor_of(Actor::Npc(i)).chest;
                let o = self.ecm.evaluate(&zone, d / grenade::UNITS_PER_METER, Some(chest.name()), roll);
                stun = stun.max(o.stun);
                if o.health == crate::gfcm::Effect::Nothing {
                    continue;
                }
                let from = place.facing_of_shot(unit3([at[0] - c[0], at[1] - c[1], at[2] - c[2]]));
                let how = self.npcs[i].posture();
                let result = self.npcs[i].health.apply_explosion(o.health, from, now, how);
                if matches!(result, HitResult::Killed) {
                    // A terrorist's blast (no operative's slot) is the enemy's kill, as its bullet is
                    self.npcs[i].felled_by_enemy |= by.slot == usize::MAX;
                    self.fell(i, from);
                }
                if theirs {
                    self.players[owner].target_hp = Some(self.npcs[i].health.hp);
                }
                if self.keeping() {
                    let who = (by.slot != usize::MAX).then_some(Actor::Player(owner));
                    self.note_npc_hit(who, "Grenade", record.to_string(), i, d, "blast".to_string(), Some(format!("{:?}", o.health)), result, None);
                }
                ev.push(Event::Log(format!("t={now:.2} {record} hit character {i} at {:.0} units, {up:.0} up: {:?} ({result:?}), roll {roll}, hp now {}", d, o.health, self.npcs[i].health.hp)));
                told = true;
                if matches!(result, HitResult::Killed) {
                    self.count(by, |p| p.stats.kills += 1);
                    if self.present(by) {
                        self.tally_moment(tally::Happening::Kill, Some(by.slot), format!("n{i}"));
                    }
                    if theirs {
                        self.players[owner].kills += 1;
                        self.announce(owner, "GRENADE KILL", 1.2);
                    }
                    break;
                }
            }
            if told {
                let name = npc_voice(self.is_hostage(i), self.npcs[i].voice, self.npcs[i].health.is_dead(), (self.rng >> 40) as u32);
                self.emit_voice(&name, self.npcs[i].pos, self.side_of(SoundBy::Npc(i)), Some(i));
                ev.push(Event::Sound { name, at: Some(self.npcs[i].pos), gain: 1.0, by: self.sound_by(by) });
            }
            if stun != Stun::Nothing && !self.npcs[i].health.is_dead() {
                let seconds = grenade::stun_seconds(grenade::flash_of(stun));
                if self.npcs[i].mind.is_some() {
                    ev.push(Event::Log(format!("t={now:.2} {record} left character {i} {stun:?} for {seconds:.1}s")));
                    self.stun_terrorist(i, if stun == Stun::Stunned { 1 } else { 2 }, original_ai::StunSource::Blast, seconds, ev);
                }
            }
        }

        // Players are hurt as characters are. In a server's team game the friendly fire rule
        // says whom: the thrower is always hurt by their own, anyone else, the newcomer in the
        // thrower's slot included, by the rule for the side they threw from.
        let mut stunned = Vec::new();
        for i in 0..self.players.len() {
            let hurts = self.blast_hurts(i, by, side);
            if !self.players[i].active || self.players[i].respawn_at.is_some() || !hurts {
                continue;
            }
            let feet = self.players[i].player.pos;
            let mut stun = Stun::Nothing;
            let mut amount = 0.0f32;
            let mut struck: Option<V3> = None;
            for up in grenade::SAMPLES {
                let at = [feet[0], feet[1] + up, feet[2]];
                let d = dist3(c, at);
                if d >= reach || !grenade::clear_between(&self.world, c, at) {
                    continue;
                }
                let roll = self.d100();
                let chest = self.armor_of(Actor::Player(i)).chest;
                let o = self.ecm.evaluate(&zone, d / grenade::UNITS_PER_METER, Some(chest.name()), roll);
                stun = stun.max(o.stun);
                amount += match o.health {
                    crate::gfcm::Effect::Nothing => 0.0,
                    crate::gfcm::Effect::Wounded => player_wound(),
                    crate::gfcm::Effect::Incapacitated | crate::gfcm::Effect::Dead => PLAYER_HP,
                };
                if o.health != crate::gfcm::Effect::Nothing {
                    struck = struck.or(Some(at));
                }
            }
            if let Some(at) = struck {
                let from = self.placement(i).facing_of_shot(unit3([at[0] - c[0], at[1] - c[1], at[2] - c[2]]));
                self.hurt_player(i, Some(by), amount.min(PLAYER_HP), at, Wound::Blast(from), Cause::Grenade, ev);
            }
            if stun != Stun::Nothing {
                stunned.push((i, stun));
            }
        }
        stunned
    }

    /// A flashbang thrown by `by` goes off at `c`. What its blast does within a metre is the
    /// model's (`record`); its flash takes hold of whoever is within the stunned range: the
    /// strong level of whoever looks at it from within the dazed range with nothing in the way,
    /// the weak level of the rest. Players are blinded and deafened for as long as the level
    /// says; terrorists stunned (see `Mind::stunned_until`).
    fn flashbang(&mut self, c: V3, by: Occupant, side: Option<Side>, record: &str, ev: &mut Vec<Event>) {
        let now = self.time;
        let mut near: Option<(f32, V3)> = None;
        for d in [[0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            if let Some(h) = self.world.raycast_hit(c, d, 80.0) {
                if near.is_none_or(|n| h.dist < n.0) {
                    near = Some((h.dist, h.normal));
                }
            }
        }
        next_rng(&mut self.rng);
        ev.push(Event::Flash { point: c, normal: near.map_or([0.0, 1.0, 0.0], |n| n.1), seed: self.rng });
        ev.push(Event::Sound { name: "C_GRFLSH.WAV".to_string(), at: Some(c), gain: 1.0, by: self.sound_by(by) });
        let range = self.range_or("C_GRFLSH.WAV", hearing::SOURCE_RANGE);
        self.emit(c, hearing::Kind::Explosion.bit(), hearing::Side::World, range, None);
        ev.push(Event::Log(format!("t={now:.2} flashbang went off at ({:.0}, {:.0}, {:.0}), thrown by player {}", c[0], c[1], c[2], by.slot)));
        // Its blast: harm within a metre, and the stun chart's say for terrorists. (The blast's
        // stun on a player is left out: their flash is the level below, which takes the view into account.)
        self.explosion_damage(c, by, side, record, ev);
        let Some(zone) = self.ecm.explosion(record).map(|e| e.zone.clone()) else { return };
        let meters = |a: V3, b: V3| dist3(a, b) / grenade::UNITS_PER_METER;
        // As the original's: the room it went off in and the rooms its flash reaches through the doorways
        let original = self.original_flash;
        let flash_radius = self.ecm.explosion(record).map_or(zone.stunned_range, |e| e.flash_radius);
        let blast_room = if original { self.flash_room(c, None) } else { None };
        let reaches = blast_room.map(|r| self.flash_walk(r, c, flash_radius * grenade::UNITS_PER_METER)).unwrap_or_default();
        let flash_rooms_of = |person: Option<u32>| FlashRooms { blast: blast_room, reaches: reaches.clone(), person, radius: flash_radius };
        for i in 0..self.npcs.len() {
            // An addition (`hostage_flash`): a conscious hostage takes the flash as a terrorist does
            let hostage = original && self.hostage_flash && self.npcs[i].mind.is_none() && self.is_hostage(i);
            if self.npcs[i].health.is_dead() || (self.npcs[i].mind.is_none() && !hostage) {
                continue;
            }
            let feet = self.characters.as_ref().map_or([self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]], |c| c.placement(&self.npcs[i]).pos);
            let head = [feet[0], feet[1] + 160.0, feet[2]];
            let chest = [feet[0], feet[1] + 100.0, feet[2]];
            let clear = grenade::clear_between(&self.world, c, head) || grenade::clear_between(&self.world, c, chest);
            let toward = grenade::looks_toward(self.npcs[i].yaw, grenade::view_angle(), chest, c);
            let level = if original {
                let room = self.flash_room(head, None);
                self.flash_level(&zone, &flash_rooms_of(room), meters(c, head), toward, clear).0
            } else {
                crate::ecm::flash(&zone, meters(c, head), toward, clear)
            };
            let seconds = grenade::stun_seconds(level);
            if seconds <= 0.0 {
                continue;
            }
            self.tally_count(by.slot, |m| &mut m.stunned);
            if hostage {
                self.stun_hostage(i, if level == crate::ecm::Flash::Strong { 2 } else { 1 }, ev);
                continue;
            }
            self.stun_terrorist(i, if level == crate::ecm::Flash::Strong { 2 } else { 1 }, original_ai::StunSource::Flash, seconds, ev);
            ev.push(Event::Log(format!("t={now:.2} flashbang stunned character {i} for {seconds:.1}s at {:.0} units ({level:?})", dist3(c, head))));
        }
        for i in 0..self.players.len() {
            // An operative the AI plays takes the same level as a player, one less: a strong flash
            // stuns it for a second, a weak one not at all. Only its sight is shortened by it.
            if original && self.players[i].active && self.players[i].ai_played && !self.players[i].own && self.players[i].respawn_at.is_none() {
                if !self.players[i].flash_proof {
                    let eye = self.eye(i);
                    let clear = grenade::clear_between(&self.world, c, eye);
                    let toward = grenade::looks_toward(-dequantize(self.players[i].look.0), grenade::view_angle(), eye, c);
                    let room = self.flash_room(eye, self.players[i].current_room);
                    let (given, _) = self.flash_level(&zone, &flash_rooms_of(room), meters(c, eye), toward, clear);
                    if crate::ecm::operative_level(given) == crate::ecm::Flash::Weak {
                        let until = now + original_ai::OPERATIVE_STUN_SECONDS;
                        self.players[i].stunned_until = self.players[i].stunned_until.max(until);
                        self.tally_count(by.slot, |m| &mut m.stunned);
                        ev.push(Event::Log(format!("t={now:.2} flashbang stunned operative {i} for {:.1}s at {:.0} units ({given:?})", original_ai::OPERATIVE_STUN_SECONDS, dist3(c, eye))));
                    }
                }
                continue;
            }
            if !self.players[i].active || !self.players[i].controlled || self.players[i].respawn_at.is_some() {
                continue;
            }
            let eye = self.eye(i);
            let clear = grenade::clear_between(&self.world, c, eye);
            // A player's yaw turns the other way about from a character's: at 90 a player faces -x
            let toward = grenade::looks_toward(-dequantize(self.players[i].look.0), grenade::view_angle(), eye, c);
            if original {
                // An operative takes one level less than the flash gave: a strong flash rings and
                // stuns as a weak one does, a weak one not at all. The afterimage goes by what
                // the flash gave, and only for one who looks at it with nothing in the way.
                let room = self.flash_room(eye, self.players[i].current_room);
                let (given, reached) = self.flash_level(&zone, &flash_rooms_of(room), meters(c, eye), toward, clear);
                let level = crate::ecm::operative_level(given);
                let seen = reached && toward && clear;
                if level == crate::ecm::Flash::None && !seen {
                    continue;
                }
                ev.push(Event::Log(format!("t={now:.2} flashbang flashed player {i} at {:.0} units ({given:?}, felt as {level:?})", dist3(c, eye))));
                let seconds = grenade::blind_seconds(level);
                let whiteout = if seen { grenade::blind_seconds(given) } else { 0.0 };
                if seconds > 0.0 {
                    self.tally_count(by.slot, |m| &mut m.stunned);
                }
                ev.push(Event::PlayerFlash { player: i, seconds, whiteout, point: c });
                continue;
            }
            let level = crate::ecm::flash(&zone, meters(c, eye), toward, clear);
            if level == crate::ecm::Flash::None {
                continue;
            }
            ev.push(Event::Log(format!("t={now:.2} flashbang flashed player {i} at {:.0} units ({level:?})", dist3(c, eye))));
            let seconds = grenade::blind_seconds(level);
            if seconds > 0.0 {
                self.tally_count(by.slot, |m| &mut m.stunned);
            }
            ev.push(Event::PlayerFlash { player: i, seconds, whiteout: if toward && clear { seconds } else { 0.0 }, point: c });
        }
    }

    /// A grenade thrown by `by` goes off at `c`: its blast is the model's (`record`). Its sound is
    /// at `c`, or with `played` played at its point and from its room (`Event::BlastSound`)
    fn blast(&mut self, c: V3, by: Occupant, side: Option<Side>, record: &str, played: Option<(V3, Option<u32>)>, ev: &mut Vec<Event>) {
        let now = self.time;
        // The surface it went off against, the nearest of the six directions
        let mut near: Option<(f32, V3, V3, Option<usize>)> = None;
        for d in [[0.0, -1.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            if let Some(h) = self.world.raycast_hit(c, d, 80.0) {
                if near.is_none_or(|n| h.dist < n.0) {
                    near = Some((h.dist, [c[0] + d[0] * h.dist, c[1] + d[1] * h.dist, c[2] + d[2] * h.dist], h.normal, h.material));
                }
            }
        }
        let (point, normal, material) = near.map_or((c, [0.0, 1.0, 0.0], None), |n| (n.1, n.2, n.3));
        let surface = self.surface_of(material);
        next_rng(&mut self.rng);
        // In mid-air (nothing within a meter) there is no ground to scorch or throw dust along
        let on_surface = near.is_some_and(|n| n.0 < 100.0);
        let (kind, scale) = self.ecm.explosion(record).map_or((BlastKind::Frag, 1.0), |e| BlastKind::of_visual(&e.visual));
        ev.push(Event::Blast { point, normal, surface, on_surface, seed: self.rng, kind, scale });
        ev.push(Event::Log(format!("t={now:.2} grenade went off at ({:.0}, {:.0}, {:.0}) on {surface:?}", c[0], c[1], c[2])));
        let name = "C_GRFRAG.WAV".to_string();
        let sound_by = self.sound_by(by);
        ev.push(match played {
            Some((heard_at, room)) => Event::BlastSound { name, at: c, heard_at, room, gain: 1.0, by: sound_by },
            None => Event::Sound { name, at: Some(c), gain: 1.0, by: sound_by },
        });
        let range = self.range_or("C_GRFRAG.WAV", hearing::SOURCE_RANGE);
        self.emit(c, hearing::Kind::Explosion.bit(), hearing::Side::World, range, None);

        // Characters and players: killed close in, hurt further out, shielded by walls
        let stunned = self.explosion_damage(c, by, side, record, ev);

        // Glass in reach breaks, the nearest panes first
        // With `pane_blasts`, the blast's own radius and its damage to things decide
        let by_kind = self.pane_blasts.then(|| self.ecm.explosion(record).filter(|e| e.blast_radius > 0.0).map(|e| (e.blast_radius * grenade::UNITS_PER_METER, e.zone.clone()))).flatten();
        let mut panes_near: Vec<(usize, f32)> = self.panes.iter().enumerate()
            .filter(|(i, _)| self.broken_at[*i].is_none())
            .map(|(i, p)| (i, p.distance_to(c)))
            .filter(|(_, d)| by_kind.is_some() || *d <= grenade::GLASS_REACH)
            .collect();
        panes_near.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut heard = 0;
        for (gi, _) in panes_near {
            let at = self.panes[gi].center();
            if let Some((reach, zone)) = &by_kind {
                let d = {
                    let v = [at[0] - c[0], at[1] - c[1], at[2] - c[2]];
                    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
                };
                if d >= *reach || !grenade::clear_between(&self.world, c, at) {
                    continue;
                }
                let damage = self.ecm.non_human_damage(zone, d / grenade::UNITS_PER_METER);
                if self.pane_hits.len() < self.panes.len() {
                    self.pane_hits.resize(self.panes.len(), 0);
                }
                self.pane_hits[gi] += crate::glass::strike_count(damage);
                if !self.panes[gi].kind.blast_breaks(damage, self.pane_hits[gi]) {
                    ev.push(Event::Sound { name: "E_GBRKSM.WAV".to_string(), at: Some(at), gain: 1.0, by: self.sound_by(by) });
                    continue;
                }
            } else if !grenade::clear_between(&self.world, c, at) {
                continue;
            }
            self.broken_at[gi] = Some(now);
            self.world.switch_off(&self.panes[gi].name);
            next_rng(&mut self.rng);
            ev.push(Event::Glass { pane: gi, at, dir: unit3([at[0] - c[0], at[1] - c[1], at[2] - c[2]]), seed: self.rng });
            if heard < 3 {
                heard += 1;
                ev.push(Event::Sound { name: "C_GBRKMD.WAV".to_string(), at: Some(at), gain: 1.0, by: self.sound_by(by) });
            }
        }

        // The players: shaken and dazzled more the nearer, and less behind a wall, and more
        // still where the blast's stun chart left them stunned or dazed
        for i in 0..self.players.len() {
            if !self.players[i].active || !self.players[i].controlled {
                continue;
            }
            let eye = self.eye(i);
            let d = dist3(c, eye);
            let open = grenade::clear_between(&self.world, c, eye);
            let mut shake = grenade::shake(d, open);
            let mut veil = if open { ((900.0 - d) / 900.0).clamp(0.0, 1.0) } else { 0.0 };
            match stunned.iter().find(|(p, _)| *p == i).map(|(_, s)| *s) {
                Some(crate::ecm::Stun::Stunned) => (shake, veil) = (shake.max(0.4), veil.max(0.3)),
                Some(crate::ecm::Stun::Dazed | crate::ecm::Stun::Wounded) => (shake, veil) = (shake.max(0.8), veil.max(0.6)),
                _ => {}
            }
            ev.push(Event::PlayerBlast { player: i, shake, veil });
        }
    }

    /// The nearest other player that a bullet from `eye` along `dir` hits, if players can be
    /// hit: who, how far along, and where on the body
    fn player_hit(&self, by: Shooter, eye: V3, dir: V3) -> Option<(usize, f32, combat::BodyPart, Option<u8>)> {
        // Players hurt each other only when the game says they can; characters always can, and
        // see players where they are, with no looking back
        let (shooter, back) = match by {
            Shooter::Player(_) if !self.pvp && !self.coop => return None,
            Shooter::Player(s) => (Some(s), self.rewind.get(s).copied().unwrap_or(0.0)),
            Shooter::Character(_) => (None, 0.0),
        };
        let a = dir[0] * dir[0] + dir[2] * dir[2];
        if a < 1e-9 {
            return None;
        }
        (0..self.players.len())
            .filter(|&i| Some(i) != shooter && self.players[i].active && self.players[i].respawn_at.is_none())
            .filter(|&i| shooter.is_none_or(|s| self.may_hurt(s, i) && !self.players[s].spares_friends))
            .filter_map(|i| self.body_hit(i, back, eye, dir).map(|(t, part, zone)| (i, t, part, zone)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Where a bullet from `eye` along the unit vector `dir` strikes player `i`'s body, as the
    /// shooter sees it `back` ticks ago (see `seen_then`): how far along, and the part. Posed, with
    /// the model to pose; else the upright cylinders of `hit_parts`. Walls are not looked at.
    pub(crate) fn body_hit(&self, i: usize, back: f32, eye: V3, dir: V3) -> Option<(f32, combat::BodyPart, Option<u8>)> {
        if dir[0] * dir[0] + dir[2] * dir[2] < 1e-9 {
            return None;
        }
        // Where the shooter saw the body
        let seen = self.seen_then(i, back)?;
        let place = combat::Placement { pos: seen.feet, yaw_deg: -seen.yaw, scale: [1.0; 3] };
        if let Some(posed) = self.posed_hit(&seen, &place, eye, dir) {
            return posed.map(|h| (h.distance, h.part, Some(h.zone)));
        }
        let right = place.to_world([1.0, 0.0, 0.0]);
        self.hit_parts(seen.feet, seen.crouched, seen.lean).into_iter().filter_map(|hit_part| {
            let t = through_part(eye, dir, &hit_part)?;
            let HitPart { bottom: at, part, .. } = hit_part;
            let (ox, oz) = (eye[0] - at[0], eye[2] - at[2]);
            // Below the belly, the leg on the side of the body the bullet goes in
            let across = (ox + dir[0] * t) * (right[0] - place.pos[0]) + (oz + dir[2] * t) * (right[2] - place.pos[2]);
            let part = part.unwrap_or(if across > 0.0 { combat::BodyPart::RightLeg } else { combat::BodyPart::LeftLeg });
            Some((t, part, None))
        }).min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Player `slot`'s body as the game poses it for a hit, standing as they stand now (the pose
    /// `posed_hit` casts bullets against), and where it stands: the bones in the players' skeleton
    /// and the placement. Also for a player just put down. None without the model to pose.
    pub fn hit_pose(&self, slot: usize) -> Option<(Vec<crate::skeleton::Transform>, combat::Placement)> {
        let p = self.players.get(slot)?;
        let chars = self.characters.as_ref()?;
        let rig = chars.rig.as_ref()?;
        let doing = crate::body::Doing {
            movement: movement::Movement::Idle, frame: 0.0, crouched: p.player.crouched, limp: p.leg_wounds > 0, reloading: None, firing: false,
            flinch: None, peek: None, hip_turn: 0.0, changing: None, shuffle: None, clock: self.time,
        };
        let pose = crate::body::pose(&chars.player, &rig.skeleton, &doing)?;
        let bones = rig.skeleton.pose([0.0, pose.root[1], 0.0], &pose.rotations);
        Some((bones, self.placement(slot)))
    }

    /// A living player's body as it is now, without moving its animation on
    fn seen_now(&self, slot: usize) -> Option<Seen> {
        let p = &self.players[slot];
        (p.active && p.respawn_at.is_none()).then(|| Seen {
            feet: p.player.pos, crouched: p.player.crouched, limp: p.leg_wounds > 0, lean: self.peek_offset(slot), yaw: dequantize(p.look.0),
            movement: movement::Movement::Idle, frame: 0.0, hip_turn: 0.0, reloading: p.reloading(self.time),
            firing: (p.gun_trigger && p.ammo > 0) || self.zoom_shouldered(slot), flinch: None, peek: p.peek, time: self.time,
        })
    }

    /// The body posed as it was `seen`, and where on it a bullet from `eye` along the unit vector
    /// `dir` strikes it: Some(None) where it goes past, None without the model to pose
    fn posed_hit(&self, seen: &Seen, place: &combat::Placement, eye: V3, dir: V3) -> Option<Option<combat::Hit>> {
        let chars = self.characters.as_ref()?;
        let rig = chars.rig.as_ref()?;
        // Nowhere near the body is a miss, without posing it
        let reach = POSED_REACH;
        let (ox, oz) = (seen.feet[0] - eye[0], seen.feet[2] - eye[2]);
        let along = (ox * dir[0] + oz * dir[2]) / (dir[0] * dir[0] + dir[2] * dir[2]).max(1e-9);
        let (cx, cz) = (eye[0] + dir[0] * along - seen.feet[0], eye[2] + dir[2] * along - seen.feet[2]);
        if along < -reach || cx * cx + cz * cz > reach * reach {
            return Some(None);
        }
        let flinch = seen.flinch.and_then(|(m, f)| chars.motions.get(m).map(|m| (m, f)));
        let doing = crate::body::Doing {
            movement: seen.movement, frame: seen.frame, crouched: seen.crouched, limp: seen.limp, reloading: seen.reloading, firing: seen.firing,
            flinch, peek: seen.peek, hip_turn: seen.hip_turn, changing: None, shuffle: None, clock: seen.time,
        };
        let pose = crate::body::pose(&chars.player, &rig.skeleton, &doing)?;
        let verts = rig.skin.apply(&rig.skeleton.pose([0.0, pose.root[1], 0.0], &pose.rotations));
        Some(combat::raycast_character(&chars.model, &rig.skeleton, &rig.skin, &verts, place, eye, dir))
    }

    /// What bullets hit of a player standing at `feet`: an upright cylinder of `HIT_RADIUS`, cut
    /// by height into the legs, belly, chest and head. A peek's `lean` (see `peek_offset`) moves
    /// them toward where the head has gone: the legs stay, and each part above goes so much of
    /// the way.
    pub fn hit_parts(&self, feet: V3, crouched: bool, lean: V3) -> [HitPart; 4] {
        let height = self.world.params().body_height(crouched);
        [(0.0, 0.40, 0.0, None), (0.40, 0.55, 0.25, Some(combat::BodyPart::Abdomen)),
            (0.55, 0.88, 0.6, Some(combat::BodyPart::Torso)), (0.88, 1.0, 1.0, Some(combat::BodyPart::Head))]
            .map(|(lo, hi, follows, part)| {
                let at = [0, 1, 2].map(|k| feet[k] + lean[k] * follows);
                HitPart { bottom: [at[0], at[1] + lo * height, at[2]], top: at[1] + hi * height, part }
            })
    }

    /// Where a player stands and the way they face, as their body is drawn
    fn placement(&self, slot: usize) -> combat::Placement {
        let p = &self.players[slot];
        combat::Placement { pos: p.player.pos, yaw_deg: -dequantize(p.look.0), scale: [1.0; 3] }
    }

    /// Take health from a player, who flinches with the `wound`. If it is all of it they die and
    /// fall for it instead, and `attacker` (who is not the victim) is credited, with the kill on
    /// their screen.
    fn hurt_player(&mut self, victim: usize, attacker: Option<Occupant>, amount: f32, at: V3, wound: Wound, cause: Cause, ev: &mut Vec<Event>) {
        self.hurt_player_by(victim, attacker, amount, at, wound, cause, None, ev);
    }

    /// `hurt_player` by a bullet whose chart said `effect` (none where no chart was read, and for a
    /// blast): a killing hit the chart calls dead is heard in the dead state's line, one it calls
    /// incapacitated in the incapacitated's
    #[allow(clippy::too_many_arguments)]
    fn hurt_player_by(&mut self, victim: usize, attacker: Option<Occupant>, amount: f32, at: V3, wound: Wound, cause: Cause, effect: Option<crate::gfcm::Effect>, ev: &mut Vec<Event>) {
        let now = self.time;
        let struck = self.occupant(victim);
        // Who is credited: someone else, and they may have left since they threw
        let attacker = attacker.filter(|&a| a != struck);
        let theirs = attacker.filter(|&a| self.present(a)).map(|a| a.slot);
        let p = &mut self.players[victim];
        if p.respawn_at.is_some() {
            return;
        }
        let was_whole = p.hp >= PLAYER_HP;
        let god = self.god || self.cheats.is_god(victim);
        if !god {
            p.hp = (p.hp - amount).max(0.0);
        }
        if let (Some(a), true) = (theirs, amount > 0.0) {
            self.player_hits.push((a, victim));
        }
        let p = &mut self.players[victim];
        let killed = p.hp <= 0.0;
        if amount > 0.0 {
            // How he stands after the hit, for his hit line: a hit he lives through when he was
            // whole before it is a close call, as rr has always had it; a later one a wound; one
            // that puts him down is dead or incapacitated as the chart said (incapacitated with no
            // chart). One per man per tick, as he stands after the last.
            use crate::voice::HitState;
            let state = match (killed, was_whole) {
                (true, _) if effect == Some(crate::gfcm::Effect::Dead) => HitState::Dead,
                (true, _) => HitState::Incapacitated,
                (false, true) => HitState::Whole,
                (false, false) => HitState::Wounded,
            };
            self.hits_taken.retain(|&(slot, _)| slot != victim);
            self.hits_taken.push((victim, state));
        }
        let p = &mut self.players[victim];
        let hp = p.hp;
        let pos = p.player.pos;
        if let Some(a) = theirs {
            self.players[a].target_hp = Some(hp);
        }
        next_rng(&mut self.rng);
        let roll = (self.rng >> 40) as u32;
        ev.push(Event::Log(format!("t={now:.2} player {victim} hurt by {amount:.0}{}, hp now {hp:.0}", attacker.map_or(String::new(), |a| format!(" from player {}", a.slot)))));
        // The hit and the cry are the attacker's doing, or else the operative's own
        let hurt_by = Some(attacker.and_then(|a| self.sound_by(a)).unwrap_or(SoundBy::Player(victim)));
        ev.push(Event::Sound { name: "C_BHTHT.WAV".to_string(), at: Some(at), gain: 1.0, by: hurt_by });
        let cry = voice(killed, roll);
        self.emit_voice(&cry, pos, hearing::Side::Operative, None);
        ev.push(Event::Sound { name: cry, at: Some(pos), gain: 1.0, by: hurt_by });
        let p = &mut self.players[victim];
        // Players flinch and fall as those on their feet do
        let up = combat::Posture::default();
        let motion = match (wound, killed) {
            (Wound::Shot(part, from), false) => combat::hit_reaction(part, from, up).unwrap_or("thwu_bf"),
            (Wound::Blast(from), false) => combat::hit_reaction(combat::BodyPart::Torso, from, up).unwrap_or("thwu_bf"),
            (Wound::Shot(part, from), true) => combat::death_motion(part, from, roll >> 8, up),
            (Wound::Blast(from), true) => combat::blast_death_motion(from, up),
        };
        if let (Wound::Shot(part, _), false, true) = (wound, killed, amount > 0.0 && !god) {
            p.wounds = p.wounds.saturating_add(1);
            if matches!(part, combat::BodyPart::LeftLeg | combat::BodyPart::RightLeg) {
                p.leg_wounds = p.leg_wounds.saturating_add(1);
            }
        }
        if god {
            return;
        }
        let zone = match wound {
            Wound::Shot(part, _) => combat::zone_of_part(part),
            Wound::Blast(_) => combat::BLAST_ZONE,
        };
        p.hit = Some(Struck { motion, start: now, zone });
        ev.push(Event::Log(format!("t={now:.2} player {victim} {} with {motion}", if killed { "falls" } else { "flinches" })));
        if !killed {
            return;
        }
        // For the fight log: whether they fell with their reload under way
        let reloading = p.reload_until.is_some();
        let crouched = p.player.crouched;
        p.respawn_at = Some(now + RESPAWN_SECONDS);
        p.deaths += 1;
        p.equipped_grenade = false;
        p.charge_from = None;
        p.throw = None;
        p.reload_until = None;
        p.gun_trigger = false;
        let (Wound::Shot(_, from) | Wound::Blast(from)) = wound;
        self.player_fell(victim, from);
        match attacker {
            // Alone with teammates a team kill is no kill: no credit, no kill banner, a status line
            Some(_) if self.coop && !self.pvp && theirs.is_some() => {
                let name = self.name_of(struck);
                if let Some(slot) = theirs {
                    self.say_fall(slot, &format!("Friendly fire: {name} down"), 2.5);
                }
                self.say_fall(victim, "Friendly fire", RESPAWN_SECONDS);
            }
            Some(a) => {
                self.count(a, |p| p.stats.kills += 1);
                self.tally_moment(tally::Happening::Kill, Some(a.slot), format!("p{victim}"));
                self.count(struck, |p| p.killed_by = Some(a));
                if let Some(slot) = theirs {
                    self.players[slot].kills += 1;
                    let text = match cause {
                        Cause::HeadShot => "HEAD SHOT KILL",
                        Cause::Shot | Cause::Terrorist => "KILLED",
                        Cause::Grenade => "GRENADE KILL",
                    };
                    self.say_fall(slot, text, 1.2);
                }
                let by = self.name_of(a);
                self.say_fall(victim, &format!("KILLED BY {by}"), RESPAWN_SECONDS);
            }
            None if cause == Cause::Terrorist => self.say_fall(victim, "KILLED BY A TERRORIST", RESPAWN_SECONDS),
            None => self.say_fall(victim, "YOU KILLED YOURSELF", RESPAWN_SECONDS),
        }
        ev.push(Event::Log(format!("t={now:.2} player {victim} died")));
        self.tally_death(victim, attacker.map(|a| a.slot));
        if self.keeping() {
            let ctx = self.shot_ctx.clone();
            let killer = attacker.map(|a| Actor::Player(a.slot)).or_else(|| ctx.as_ref().map(|c| c.0).filter(|c| matches!(c, Actor::Npc(_))));
            let (weapon, dist, part, effect, line) = match ctx {
                Some((_, w, d, p, e, l)) => (w, d, p, e, l),
                None => {
                    let d = theirs.map_or(0.0, |a| dist3(self.players[a].player.pos, pos));
                    ("grenade".to_string(), d, "blast".to_string(), None, None)
                }
            };
            if self.fight_log.is_some() {
                let (killer, cause) = match (killer, cause) {
                    (Some(Actor::Npc(i)), _) => (Some(i), fightlog::DeathCause::Terrorist),
                    (Some(Actor::Player(a)), _) if a != victim => (Some(a), fightlog::DeathCause::FriendlyFire),
                    (None, Cause::Grenade) => (None, fightlog::DeathCause::Grenade),
                    _ => (None, fightlog::DeathCause::Own),
                };
                let killer_feet = match cause {
                    fightlog::DeathCause::Terrorist => killer.and_then(|i| self.npcs.get(i)).map(|n| [n.pos[0], n.floor, n.pos[2]]),
                    fightlog::DeathCause::FriendlyFire => killer.and_then(|a| self.players.get(a)).map(|p| p.player.pos),
                    _ => None,
                };
                let killer_room = killer_feet.and_then(|f| self.world.floor_room(f));
                let death = fightlog::FightEvent::Death {
                    tick: self.tick_number(), victim, killer, cause, feet: pos, eye: self.eye(victim), crouched, reloading, killer_feet, killer_room,
                    pierced: self.shot_pierced.clone(), line: line.clone(),
                };
                if let Some(log) = self.fight_log.as_mut() {
                    log.events.push(death);
                }
            }
            self.note(Trace::Kill { t: now, killer, victim: Actor::Player(victim), weapon, dist, part, effect, cause: cause.name().to_string(), line });
        }
        ev.push(Event::Kill {
            killer: attacker.map(|a| a.slot),
            victim,
            cause,
            killer_joined: attacker.map_or(0, |a| a.joined),
            victim_joined: struck.joined,
            killer_name: attacker.map_or(String::new(), |a| self.name_of(a)),
            victim_name: self.name_of(struck),
        });
    }

    /// A dead player comes back at the spawn point farthest from the players still standing, with
    /// the starting loadout and their score
    fn respawn(&mut self, slot: usize) {
        let others: Vec<V3> = (0..self.players.len())
            .filter(|&i| i != slot && self.players[i].active && self.players[i].respawn_at.is_none())
            .map(|i| self.players[i].player.pos)
            .collect();
        let nearest = |s: &V3| others.iter().map(|o| dist3(*s, *o)).fold(f32::INFINITY, f32::min);
        let here = self.players[slot].player.pos;
        // Their own base, in a team game
        let spawns = match self.players[slot].side {
            Some(side) if !self.bases[side.index()].is_empty() => &self.bases[side.index()],
            _ => &self.spawns,
        };
        let spawn = spawns.iter().copied().fold(None, |best: Option<(V3, f32)>, s| {
            let d = nearest(&s);
            if best.is_none_or(|b| d > b.1) { Some((s, d)) } else { best }
        }).map_or(here, |b| b.0);
        let (kills, deaths) = (self.players[slot].kills, self.players[slot].deaths);
        let (look, side, joined) = (self.players[slot].look, self.players[slot].side, self.players[slot].joined);
        let kit = self.players[slot].kit();
        let own = self.players[slot].own;
        let starts = self.start_modes;
        let gear = self.players[slot].grenade_kit();
        self.players[slot] = self.new_player(spawn);
        let p = &mut self.players[slot];
        (p.kills, p.deaths, p.look, p.side, p.joined) = (kills, deaths, look, side, joined);
        p.own = own;
        if !kit.is_empty() {
            p.arm(&kit, if own || self.fire_select { starts } else { arms::StartModes::default() }, self.fire_select, self.start_global);
        } else if self.fire_select {
            // The implicit gun comes back set as the option says too
            p.arms.bare = arms::StartModes::of_bare(self.start_global);
        }
        if !gear.is_empty() {
            p.equip(&gear);
        }
    }

    /// Work out which rooms a player is in and which are solid to them. The view is the
    /// player's, or `observer` when it is flying free.
    fn track_rooms(&mut self, slot: usize, observer: Option<V3>) {
        // The room the player is in: the point just above the feet (the view when flying),
        // low enough to land inside the thin slabs that stairs and ramps use. Where no room
        // claims it, the last room stays.
        let pos = self.players[slot].player.pos;
        let (probe, eye) = match observer {
            Some(o) => (o, o),
            None => ([pos[0], pos[1] + 10.0, pos[2]], self.eye(slot)),
        };
        if let Some(i) = self.level.rooms.locate(probe, self.players[slot].current_room) {
            self.players[slot].current_room = Some(i);
        }
        // Where the player's feet and eyes are, for portals they are standing in
        self.players[slot].body = [probe, eye];
        // Only the player's room and the rooms its portals lead to can stop movement or
        // bullets: the level overlaps itself, and the exterior of a plane must not block
        // anyone inside it
        let player_rooms = self.visibility.player_rooms(&self.level, probe, self.players[slot].current_room);
        // The rooms drawing starts from: those whose floor the player stands on, as
        // overlapping rooms (a stairwell beside a hall, an upstairs over a downstairs)
        // all claim the same spot. Usually one; two where rooms share the floor (rm02's
        // deck). Airborne, the last ones stay; flying, the smallest room around the view.
        let controlled = observer.is_none();
        let floor_rooms: Vec<u32> = if controlled {
            self.world.floor_rooms([probe[0], probe[1] - 10.0, probe[2]]).into_iter().filter(|&n| self.visibility.is_room(n)).collect()
        } else {
            Vec::new()
        };
        let p = &self.players[slot];
        // With `room_starts`, someone in control starts from the floor's rooms and the rooms around
        // them together, the last ones only when neither says anything
        let floor_rooms = if self.room_starts && controlled { rooms_together(&floor_rooms, &player_rooms) } else { floor_rooms };
        let render_rooms: Vec<u32> = match floor_rooms {
            rooms if !rooms.is_empty() => rooms,
            _ if controlled && !p.last_render_rooms.is_empty() => p.last_render_rooms.clone(),
            _ => p.current_room.and_then(|i| self.visibility.number_of(i)).map(|n| vec![n]).unwrap_or_else(|| player_rooms.clone()),
        };
        // What stops the player: their room, the rooms through its portals but only
        // beyond them, and the other rooms they are well inside (they can hold the floor)
        let wanted: Option<Vec<SolidRoom>> = if self.culling && !render_rooms.is_empty() {
            Some(self.visibility.solid_rooms(&self.level, &render_rooms, &player_rooms, &self.players[slot].body))
        } else {
            None
        };
        let p = &mut self.players[slot];
        p.last_render_rooms = render_rooms.clone();
        p.player_rooms = player_rooms;
        p.render_rooms = render_rooms;
        p.collision_rooms = wanted;
    }
}

/// `first` and then the rooms of `second` it lacks
fn rooms_together(first: &[u32], second: &[u32]) -> Vec<u32> {
    let mut rooms = first.to_vec();
    for &n in second {
        if !rooms.contains(&n) {
            rooms.push(n);
        }
    }
    rooms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spot_is_in_the_room_of_the_floor_under_it_and_a_floor_over_it_does_not_count() {
        let map = std::path::Path::new("data/map/cl01/cl01.map");
        if !map.exists() {
            eprintln!("skipping: no game data");
            return;
        }
        let level = crate::map::read(map).unwrap();
        let world = CollisionWorld::from_map(&level, crate::collision::Params::default());
        // The blue team's start on the embassy: its floor is 30 under the point
        let at = [24185.8, 32700.6, 30185.4];
        let floor = world.ground_at(at[0], at[2], at[1]).unwrap();
        assert!((at[1] - floor - 30.0).abs() < 1.0, "{floor}");
        let room = room_with_floor(&level, &world, at);
        assert!(room.is_some());
        assert_eq!(room_with_floor(&level, &world, [at[0], floor + 0.5, at[2]]), room, "a point just over its floor");
        // 20 under that floor: the floor is over it and does not count
        let under = room_with_floor(&level, &world, [at[0], floor - 20.0, at[2]]);
        assert_ne!(under, room, "a floor over the point is not under it");
    }
    use movement::{crouched_speed, ground_speed, limp_speed};

    /// Whether `killer` killed `victim` this way, whatever they were called
    fn killed(events: &[Event], killer: Option<usize>, victim: usize, cause: Cause) -> bool {
        events.iter().any(|e| matches!(e, Event::Kill { killer: k, victim: v, cause: c, .. } if (*k, *v, *c) == (killer, victim, cause)))
    }
    use crate::collision::Params;

    /// A sim of the demo room with nobody in it but the player
    fn demo() -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim
    }

    fn holding() -> Input {
        Input { run: true, ..Input::default() }
    }

    /// A body that falls from over 20 units up makes its landing sound once, as it lands: the
    /// player's and an operative the AI plays alike (both are player slots)
    #[test]
    fn a_fall_makes_a_landing_sound_when_the_body_lands() {
        let landings = |events: &[Event]| events.iter().filter(|e| matches!(e, Event::Sound { name, by: Some(SoundBy::Player(_)), .. } if name.eq_ignore_ascii_case("F_FL_MT.WAV"))).count();
        for height in [100.0_f32, 400.0] {
            let mut sim = demo();
            let man = sim.add_player([200.0, 0.0, -350.0]).unwrap();
            for slot in [0, man] {
                let at = sim.players[slot].player.pos;
                sim.players[slot].player.pos = [at[0], height, at[2]];
                sim.players[slot].player.on_ground = false;
            }
            let mut events = Vec::new();
            for _ in 0..(2.0 / TICK) as usize {
                events.extend(sim.tick(&[holding(), holding()], TICK));
            }
            assert!(sim.players[0].player.on_ground && sim.players[man].player.on_ground);
            assert_eq!(landings(&events), 2, "one landing sound each from {height}");
        }
        // A step down that is snapped, or a stand, is no fall
        let mut sim = demo();
        let events: Vec<Event> = (0..60).flat_map(|_| sim.tick(&[holding()], TICK)).collect();
        assert_eq!(landings(&events), 0);
    }

    /// The demo room with two characters and the player, its start marked as a game's is
    fn demo_with_npcs() -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let npc = |name: &str, at: V3| Npc { pos: at, floor: at[1], name: name.into(), ..Npc::default() };
        let npcs = vec![npc("Tango", [300.0, 0.0, 300.0]), npc("Hostage1", [0.0, 0.0, -250.0])];
        let mut sim = Sim::new(level, world, config, None, npcs);
        sim.add_player([0.0, 0.0, -350.0]);
        sim.mark_start();
        sim
    }

    #[test]
    fn the_player_stops_at_a_hostages_body_and_walks_round_it() {
        let rescue = |sim: &mut Sim| {
            const FILE: &str = "HUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION VC_GEN_KILL_ALL_TERRORISTS\nHAS_BEEN_KILLED 1\nNUMBER ALL\nRESULT NO_RESULT\nCOMPLETES 1 0\n";
            let roles = vec![rules::Role::Terrorist, rules::Role::Hostage];
            sim.start_rules(rules::MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::parse(FILE), roles, None));
            sim.players[0].own = true;
            sim.player_bodies = true;
        };
        // The closest the player comes to the hostage in 3 seconds of walking at it, from x
        let closest = |sim: &mut Sim, x: f32| {
            sim.players[0].player.pos[0] = x;
            let mut least = f32::MAX;
            for _ in 0..(3.0 / TICK) as usize {
                sim.tick(&[holding_forward()], TICK);
                let (p, h) = (sim.players[0].player.pos, sim.npcs[1].pos);
                least = least.min(((p[0] - h[0]).powi(2) + (p[2] - h[2]).powi(2)).sqrt());
            }
            least
        };
        let mut sim = demo_with_npcs();
        rescue(&mut sim);
        let width = 2.0 * sim.world.params().radius;
        // Straight at it: held at the edge of its body
        let least = closest(&mut sim, 0.0);
        assert!(least >= width - 0.5, "{least} apart, bodies {width}");
        // Off a little to one side it slides along the body, and gets by
        let mut sim = demo_with_npcs();
        rescue(&mut sim);
        let least = closest(&mut sim, 20.0);
        assert!(least >= width - 0.5, "{least} apart");
        assert!(sim.players[0].player.pos[2] > sim.npcs[1].pos[2], "got by");
        // With the rule off (a recording from before it) the player walks through it
        let mut sim = demo_with_npcs();
        rescue(&mut sim);
        sim.player_bodies = false;
        assert!(closest(&mut sim, 0.0) < width - 0.5);
    }

    fn holding_forward() -> Input {
        Input { forward: true, ..holding() }
    }

    /// The demo room with the player at the south end and AI-played teammates at `at`, every man passing
    /// the others as the original's (`Sim::human_collision`) when `rule`
    fn men_in_the_demo(at: &[V3], rule: bool) -> Sim {
        let mut sim = demo();
        sim.players[0].own = true;
        sim.player_bodies = true;
        sim.human_collision = rule;
        for &spot in at {
            let s = sim.add_player(spot).unwrap();
            sim.players[s].ai_played = true;
        }
        sim
    }

    fn walking(yaw: f32) -> Input {
        Input { forward: true, yaw: quantize(yaw), ..Input::default() }
    }

    #[test]
    fn the_checksum_holds_the_leg_clip_a_character_plays_only_when_it_has_one() {
        let map = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&map, crate::collision::Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(map, world, config, None, vec![characters::Npc { walking: true, ..characters::Npc::default() }]);
        let none = sim.checksum();
        sim.npcs[0].legs = Some("rmu_wk0");
        let slow = sim.checksum();
        sim.npcs[0].legs = Some("rmu_wk2");
        let walk = sim.checksum();
        assert!(none != slow && slow != walk && none != walk);
        sim.npcs[0].legs = None;
        assert_eq!(sim.checksum(), none, "a state with no clip sums as it did");
    }

    #[test]
    fn the_player_walking_into_a_teammate_makes_him_step_aside_and_gets_by() {
        // The player at (0, -350) walks north (+z) straight at a teammate standing at (0, -200)
        let gets_by = |rule: bool| {
            let mut sim = men_in_the_demo(&[[0.0, 0.0, -200.0]], rule);
            sim.players[1].people.rank = people::RAINBOW_RANK_BASE + 1;
            let mut stepped = false;
            for _ in 0..(4.0 / TICK) as usize {
                sim.tick(&[holding_forward(), Input::default()], TICK);
                stepped |= sim.players[1].people.yielding.is_some();
            }
            (sim.players[0].player.pos[2] > sim.players[1].player.pos[2] + 50.0, stepped)
        };
        // Our older rule: held at his body, head on
        assert_eq!(gets_by(false), (false, false));
        assert_eq!(gets_by(true), (true, true));
    }

    #[test]
    fn two_teammates_of_equal_rank_head_on_neither_steps_aside_but_get_by_once_stuck() {
        let mut sim = men_in_the_demo(&[[0.0, 0.0, -100.0], [0.0, 0.0, 100.0]], true);
        sim.players[0].player.pos = [300.0, 0.0, -350.0];
        for s in [1, 2] {
            sim.players[s].people.rank = people::RAINBOW_RANK_BASE;
        }
        let (mut off, mut stepped, mut passed) = (false, false, false);
        let mut lines = Vec::new();
        for _ in 0..(8.0 / TICK) as usize {
            sim.tick(&[Input::default(), walking(0.0), walking(180.0)], TICK);
            lines.extend(sim.people_events.iter().map(|e| e.to_json()));
            off |= !sim.players[1].people.collides || !sim.players[2].people.collides;
            stepped |= sim.players[1].people.yielding.is_some() || sim.players[2].people.yielding.is_some();
            passed |= sim.players[1].player.pos[2] > sim.players[2].player.pos[2] + 80.0;
        }
        assert!(!stepped, "equals never step aside");
        assert!(off && passed, "stuck, one walks through: off {off} passed {passed}");
        // Each collision-off is logged, who and when; no yield is
        assert!(lines.iter().any(|l| l.contains("\"what\":\"collision_off\"")), "{lines:?}");
        assert!(!lines.iter().any(|l| l.contains("\"what\":\"yield\"")), "{lines:?}");
    }

    #[test]
    fn a_teammate_the_player_leaves_while_observing_steps_aside_as_any_ai_man() {
        // The man the player plays turns AI (watching): the same rule, he steps aside for a senior man
        let mut sim = men_in_the_demo(&[[0.0, 0.0, -200.0]], true);
        sim.players[0].ai_played = true;
        sim.players[0].people.rank = people::RAINBOW_RANK_BASE;
        sim.players[1].people.rank = people::RAINBOW_RANK_BASE + 1;
        let mut stepped = false;
        for _ in 0..(3.0 / TICK) as usize {
            sim.tick(&[walking(0.0), Input::default()], TICK);
            stepped |= sim.players[1].people.yielding.is_some();
        }
        assert!(stepped);
        // And the senior one, walked into by the junior, does not
        let mut sim = men_in_the_demo(&[[0.0, 0.0, -200.0]], true);
        sim.players[0].ai_played = true;
        sim.players[0].people.rank = people::RAINBOW_RANK_BASE + 1;
        sim.players[1].people.rank = people::RAINBOW_RANK_BASE;
        let mut stepped = false;
        for _ in 0..(1.0 / TICK) as usize {
            sim.tick(&[walking(0.0), Input::default()], TICK);
            stepped |= sim.players[1].people.yielding.is_some();
        }
        assert!(!stepped);
    }

    #[test]
    fn a_terrorist_walked_into_by_the_player_is_held_out_of_his_body_and_steps_aside() {
        let mut sim = demo_with_npcs();
        sim.players[0].own = true;
        sim.player_bodies = true;
        sim.human_collision = true;
        // The terrorist stands in the player's way
        sim.npcs[0].pos = [0.0, 0.0, -200.0];
        sim.npcs[0].floor = 0.0;
        let mut least = f32::MAX;
        let mut stepped = false;
        let mut lines = Vec::new();
        for _ in 0..(2.0 / TICK) as usize {
            sim.tick(&[holding_forward()], TICK);
            lines.extend(sim.people_events.iter().map(|e| e.to_json()));
            let (p, n) = (sim.players[0].player.pos, sim.npcs[0].pos);
            least = least.min((p[0] - n[0]).hypot(p[2] - n[2]));
            stepped |= sim.npcs[0].people.yielding.is_some();
        }
        assert!(least >= 2.0 * sweep::RADIUS - 1.0, "{least}");
        assert!(stepped, "a terrorist is junior to every operative");
        // The yield is logged: the terrorist steps aside for the player's man
        assert!(lines.iter().any(|l| l.contains("\"what\":\"yield\",\"who\":\"n0\",\"whom\":\"p0\"")), "{lines:?}");
    }

    // A bump is the last move's alone: a man who does not walk this tick (watching, on a ladder) makes no one
    // step aside from an old one
    #[test]
    fn a_man_who_does_not_walk_this_tick_makes_no_one_step_aside_from_an_old_bump() {
        let mut sim = men_in_the_demo(&[[0.0, 0.0, -100.0], [0.0, 0.0, 100.0]], true);
        sim.players[1].people.rank = people::RAINBOW_RANK_BASE;
        sim.players[2].people.rank = people::RAINBOW_RANK_BASE + 1;
        sim.players[1].people.bumped = vec![people::Who::Player(2)];
        let watch = Input { observer: Some([0.0, 300.0, 0.0]), ..Input::default() };
        sim.tick(&[Input::default(), watch, Input::default()], TICK);
        assert!(sim.players[2].people.yielding.is_none());
        assert!(sim.players[1].people.bumped.is_empty());
    }

    #[test]
    fn a_man_on_a_ladder_makes_no_one_step_aside_from_the_bump_before_he_got_on() {
        let mut sim = at_a_ladder();
        sim.human_collision = true;
        sim.player_bodies = true;
        sim.players[0].own = true;
        press_use(&mut sim, 0);
        assert!(sim.players[0].ladder.is_some());
        let s = sim.add_player([200.0, 0.0, -400.0]).unwrap();
        sim.players[s].ai_played = true;
        sim.players[0].people.bumped = vec![people::Who::Player(s)];
        for _ in 0..10 {
            sim.tick(&[holding(), Input::default()], TICK);
            assert!(sim.players[s].people.yielding.is_none());
        }
        assert!(sim.people_events.is_empty());
    }

    #[test]
    fn every_mans_body_is_158_high_standing_or_crouched() {
        let mut sim = demo_with_npcs();
        sim.players[0].player.crouched = true;
        sim.npcs[0].stance = Some(crate::mission::Stance::Kneel);
        for who in [people::Who::Player(0), people::Who::Npc(0), people::Who::Npc(1)] {
            assert_eq!(sim.people_body(who).unwrap().0.height, 158.0, "{who:?}");
        }
    }

    // A terrorist's or a hostage's seniority is his place in his team as he was added: it stays when
    // a man before him dies
    #[test]
    fn a_characters_seniority_stays_when_a_man_before_him_dies() {
        let mut sim = demo_with_npcs();
        sim.human_collision = true;
        // Both in the one group of men with no team
        sim.npcs[0].mind = None;
        sim.npcs[1].mind = None;
        sim.tick(&[Input::default()], TICK);
        let before = sim.npcs[1].people.rank;
        sim.npcs[0].health.state = crate::combat::NpcState::Dead { motion: "x", start: 0.0 };
        sim.tick(&[Input::default()], TICK);
        assert_eq!(sim.npcs[1].people.rank, before);
        assert_eq!(before, 296);
    }

    /// The demo with a teammate on its ladder, part way up, and the man he steps aside for `below` or
    /// above him
    fn stepping_aside_on_a_ladder(below: bool) -> Sim {
        let mut sim = at_a_ladder();
        sim.human_collision = true;
        press_use(&mut sim, 0);
        run(&mut sim, &holding(), 0.6);
        run(&mut sim, &Input { forward: true, ..holding() }, 0.5);
        assert!(sim.players[0].ladder.is_some());
        sim.players[0].ai_played = true;
        let him = if below { [0.0, 0.0, -400.0] } else { [0.0, 300.0, -100.0] };
        let s = sim.add_player(him).unwrap();
        sim.players[0].people.yielding = Some(people::Yield { for_whom: people::Who::Player(s), since: sim.time });
        sim
    }

    #[test]
    fn a_teammate_on_a_ladder_stepping_aside_climbs_away_from_the_man_he_steps_aside_for() {
        for below in [true, false] {
            let mut sim = stepping_aside_on_a_ladder(below);
            let y0 = sim.players[0].player.pos[1];
            for _ in 0..(0.5 / TICK) as usize {
                sim.tick(&[holding(), Input::default()], TICK);
            }
            let (y1, p) = (sim.players[0].player.pos[1], &sim.players[0]);
            assert!(p.ladder.is_some() && p.people.yielding.is_some(), "below {below}: {:?}", p.ladder);
            if below {
                assert!(y1 > y0 + 10.0, "the man below: he climbs up, {y0} to {y1}");
            } else {
                assert!(y1 < y0 - 10.0, "the man above: he climbs down, {y0} to {y1}");
            }
        }
    }

    #[test]
    fn a_character_whose_step_aside_is_blocked_stops_stepping_aside() {
        let mut sim = demo_with_npcs();
        sim.human_collision = true;
        sim.players[0].own = true;
        // The player's man just behind him, facing him; the way aside (+x, +z) runs into a wall
        sim.npcs[0].pos = [0.0, 0.0, 0.0];
        sim.npcs[0].floor = 0.0;
        sim.players[0].player.pos = [0.0, 0.0, -73.0];
        sim.world = CollisionWorld::floor_with_boxes(0.0, 2000.0, &[([-500.0, 0.0, 37.0], [500.0, 250.0, 80.0])]);
        sim.npcs[0].people.yielding = Some(people::Yield { for_whom: people::Who::Player(0), since: sim.time });
        sim.tick(&[Input::default()], TICK);
        assert!(sim.npcs[0].people.yielding.is_none());
    }

    /// The demo with its second character a hostage (rules of a hostage rescue)
    fn demo_with_a_hostage() -> Sim {
        let mut sim = demo_with_npcs();
        sim.start_rules(rules::MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::default(), vec![rules::Role::Terrorist, rules::Role::Hostage], None));
        sim.players[0].own = true;
        sim.player_bodies = true;
        sim.human_collision = true;
        sim
    }

    #[test]
    fn a_kneeling_hostage_told_to_step_aside_does_not_slide() {
        let mut sim = demo_with_a_hostage();
        sim.npcs[1].stance = Some(crate::mission::Stance::Kneel);
        let at = sim.npcs[1].pos;
        sim.npcs[1].people.yielding = Some(people::Yield { for_whom: people::Who::Player(0), since: sim.time });
        sim.tick(&[Input::default()], TICK);
        let now = sim.npcs[1].pos;
        assert!((now[0] - at[0]).abs() < 1e-3 && (now[2] - at[2]).abs() < 1e-3, "{at:?} to {now:?}");
        assert!(sim.npcs[1].people.yielding.is_none());
    }

    // A hostage is junior to every operative: the player walking into one makes him step aside, along
    // the way the rule gives (out of the player's line, half away along his facing)
    #[test]
    fn a_hostage_walked_into_by_the_player_steps_aside_along_the_rules_way() {
        let mut sim = demo_with_a_hostage();
        sim.npcs[0].pos = [300.0, 0.0, 300.0];
        sim.npcs[1].pos = [20.0, 0.0, -250.0];
        sim.npcs[1].floor = 0.0;
        let mut lines = Vec::new();
        let mut checked = false;
        for _ in 0..(2.0 / TICK) as usize {
            let was = sim.npcs[1].people.yielding.is_some();
            let (h0, p0) = (sim.npcs[1].pos, sim.players[0].player.pos);
            sim.tick(&[holding_forward()], TICK);
            lines.extend(sim.people_events.iter().map(|e| e.to_json()));
            if was && !checked && sim.npcs[1].people.yielding.is_some() {
                // The step this tick against the way from where the tick began
                let (dx, dz) = (p0[0] - h0[0], p0[2] - h0[2]);
                let l = dx.hypot(dz);
                let e = people::yield_way([dx / l, dz / l], sim.people_facing(people::Who::Player(0))).unwrap();
                let h1 = sim.npcs[1].pos;
                let (mx, mz) = (h1[0] - h0[0], h1[2] - h0[2]);
                let m = mx.hypot(mz);
                assert!(m > 0.1 && (mx * e[0] + mz * e[1]) / m > 0.95, "moved ({mx}, {mz}), way {e:?}");
                checked = true;
            }
        }
        assert!(lines.iter().any(|l| l.contains("\"what\":\"yield\",\"who\":\"n1\",\"whom\":\"p0\"")), "{lines:?}");
        assert!(checked, "the hostage stepped aside");
    }

    /// The demo with a straight stair of eight 20-high steps, 40 deep and 120 wide, climbing from z 0
    /// toward -z to a landing 160 up
    fn on_a_stair(at: &[V3], rule: bool) -> Sim {
        let mut sim = men_in_the_demo(at, rule);
        for k in 0..8 {
            sim.world.add_ledge(-40.0 * (k + 1) as f32, 20.0 * (k + 1) as f32, 60.0, 40.0);
        }
        sim.world.add_ledge(-600.0, 160.0, 60.0, 280.0);
        sim
    }

    // The owner's case: the player walking up a stair into a teammate coming down gets by, the teammate
    // stepping aside
    #[test]
    fn the_player_walking_up_a_stair_into_a_teammate_coming_down_gets_by() {
        let mut sim = on_a_stair(&[[0.0, 140.0, -270.0]], true);
        sim.players[0].player.pos = [0.0, 0.0, 60.0];
        sim.players[1].people.rank = people::RAINBOW_RANK_BASE + 1;
        let (mut passed, mut stepped) = (false, false);
        for _ in 0..(8.0 / TICK) as usize {
            sim.tick(&[walking(180.0), walking(0.0)], TICK);
            stepped |= sim.players[1].people.yielding.is_some();
            passed |= sim.players[0].player.pos[2] < sim.players[1].player.pos[2] - 80.0;
        }
        assert!(stepped && passed, "stepped {stepped} passed {passed}: {:?} {:?}", sim.players[0].player.pos, sim.players[1].player.pos);
    }

    #[test]
    fn two_teammates_of_equal_rank_meeting_on_a_stair_get_by_once_stuck() {
        let mut sim = on_a_stair(&[[0.0, 0.0, 60.0], [0.0, 140.0, -270.0]], true);
        sim.players[0].player.pos = [600.0, 0.0, 300.0];
        for s in [1, 2] {
            sim.players[s].people.rank = people::RAINBOW_RANK_BASE;
        }
        let mut passed = false;
        let mut least = f32::MAX;
        for k in 0..(8.0 / TICK) as usize {
            sim.tick(&[Input::default(), walking(180.0), walking(0.0)], TICK);
            let (a, b) = (sim.players[1].player.pos, sim.players[2].player.pos);
            if (k as f32) * TICK < 1.0 {
                least = least.min((a[0] - b[0]).hypot(a[2] - b[2]));
            }
            passed |= a[2] < b[2] - 80.0;
        }
        assert!(passed, "{:?} {:?}", sim.players[1].player.pos, sim.players[2].player.pos);
        assert!(least > 2.0 * sweep::RADIUS - 1.0, "they block each other before one is stuck: {least}");
    }

    /// A floor with a wall across z 0, its doorway 100 wide round x 0
    fn at_a_doorway(at: &[V3], rule: bool) -> Sim {
        let mut sim = men_in_the_demo(at, rule);
        sim.world = CollisionWorld::floor_with_boxes(0.0, 2000.0, &[([-1000.0, 0.0, -10.0], [-50.0, 250.0, 10.0]), ([50.0, 0.0, -10.0], [1000.0, 250.0, 10.0])]);
        sim
    }

    #[test]
    fn two_teammates_of_equal_rank_meeting_in_a_doorway_get_by_once_stuck() {
        let mut sim = at_a_doorway(&[[0.0, 0.0, -150.0], [0.0, 0.0, 150.0]], true);
        sim.players[0].player.pos = [600.0, 0.0, -600.0];
        for s in [1, 2] {
            sim.players[s].people.rank = people::RAINBOW_RANK_BASE;
        }
        let (mut passed, mut off) = (false, false);
        for _ in 0..(8.0 / TICK) as usize {
            sim.tick(&[Input::default(), walking(0.0), walking(180.0)], TICK);
            off |= !sim.players[1].people.collides || !sim.players[2].people.collides;
            passed |= sim.players[1].player.pos[2] > 60.0 && sim.players[2].player.pos[2] < -60.0;
        }
        assert!(off && passed, "off {off} passed {passed}: {:?} {:?}", sim.players[1].player.pos, sim.players[2].player.pos);
    }

    // The senior thinks first and has the junior step aside; the junior's own stuck check, with his plan under the
    // step aside, then turns his collision off (from his next move) and drops the step aside
    #[test]
    fn a_junior_reaching_his_stuck_time_after_a_senior_walked_into_him_turns_off_and_drops_the_step_aside() {
        let mut sim = men_in_the_demo(&[[0.0, 0.0, 0.0], [0.0, 0.0, 72.6]], true);
        sim.players[0].player.pos = [600.0, 0.0, -600.0];
        sim.players[1].people.rank = people::RAINBOW_RANK_BASE;
        sim.players[2].people.rank = people::RAINBOW_RANK_BASE + 1;
        // The junior has walked, held where he is, nearly long enough to be stuck
        let at = sim.players[2].player.pos;
        sim.players[2].people.anchors[1] = people::Anchor { at, for_secs: people::STUCK_WIDE.1 - TICK / 2.0 };
        sim.players[2].people.meant_last = true;
        let run_on = Input { forward: true, run: true, yaw: quantize(0.0), ..Input::default() };
        sim.tick(&[Input::default(), run_on, walking(0.0)], TICK);
        let lines: Vec<String> = sim.people_events.iter().map(|e| e.to_json()).collect();
        assert!(lines.iter().any(|l| l.contains("\"what\":\"yield\",\"who\":\"p2\"")), "{lines:?}");
        let j = &sim.players[2].people;
        assert!(j.yielding.is_none() && j.collides && j.off.is_some(), "{j:?}");
        sim.tick(&[Input::default(), Input::default(), Input::default()], TICK);
        assert!(!sim.players[2].people.collides);
    }

    // A man stepping aside steps before the distance ends it: one whose senior stands 120 above, beyond the
    // 108.75 the step aside lasts within, still takes one step
    #[test]
    fn a_man_stepping_aside_takes_his_step_before_the_distance_ends_it() {
        let mut sim = men_in_the_demo(&[[0.0, 120.0, 30.0], [0.0, 0.0, -20.0]], true);
        sim.players[0].player.pos = [600.0, 0.0, -600.0];
        sim.world.add_ledge(20.0, 120.0, 200.0, 200.0);
        let at = sim.players[2].player.pos;
        sim.players[2].people.yielding = Some(people::Yield { for_whom: people::Who::Player(1), since: sim.time });
        sim.tick(&[Input::default(), Input::default(), Input::default()], TICK);
        let now = sim.players[2].player.pos;
        assert!((now[0] - at[0]).hypot(now[2] - at[2]) > 0.5, "{at:?} to {now:?}");
        assert!(sim.players[2].people.yielding.is_none(), "the distance ends it after the step");
    }

    // A hostage in any posture but standing is not made to step aside
    #[test]
    fn a_kneeling_hostage_walked_into_is_not_made_to_step_aside() {
        let mut sim = demo_with_a_hostage();
        sim.npcs[0].pos = [300.0, 0.0, 300.0];
        sim.npcs[1].stance = Some(crate::mission::Stance::Kneel);
        let mut lines = Vec::new();
        for _ in 0..(2.0 / TICK) as usize {
            sim.tick(&[holding_forward()], TICK);
            lines.extend(sim.people_events.iter().map(|e| e.to_json()));
        }
        assert!(!lines.iter().any(|l| l.contains("\"who\":\"n1\"")), "{lines:?}");
    }

    // A frozen body (the view flying free) faces as it last walked: a man stepping aside for it goes by that
    #[test]
    fn a_body_left_while_the_view_flies_free_keeps_its_facing() {
        let mut sim = demo();
        sim.human_collision = true;
        sim.tick(&[Input { yaw: quantize(0.0), ..Input::default() }], TICK);
        let fly = Input { yaw: quantize(90.0), observer: Some([0.0, 300.0, 0.0]), ..Input::default() };
        sim.tick(&[fly], TICK);
        let f = sim.people_facing(people::Who::Player(0));
        assert!(f[0].abs() < 1e-3 && (f[1] - 1.0).abs() < 1e-3, "{f:?}");
    }

    // A character's step aside meets the walls of its own rooms, whatever is solid to the players: with
    // culling off the whole level stands
    #[test]
    fn a_characters_step_aside_meets_the_walls_of_its_own_rooms() {
        let mut sim = demo_with_npcs();
        sim.human_collision = true;
        sim.culling = false;
        sim.players[0].own = true;
        sim.npcs[0].pos = [0.0, 0.0, 0.0];
        sim.npcs[0].floor = 0.0;
        sim.players[0].player.pos = [0.0, 0.0, -73.0];
        sim.world = CollisionWorld::floor_with_room_boxes(0.0, 2000.0, &[([-500.0, 0.0, 37.0], [500.0, 250.0, 80.0], Some(7))]);
        // Nothing of room 7 is solid to the player
        sim.players[0].collision_rooms = Some(Vec::new());
        sim.npcs[0].people.yielding = Some(people::Yield { for_whom: people::Who::Player(0), since: sim.time });
        sim.tick(&[Input::default()], TICK);
        let n = sim.npcs[0].pos;
        assert!(n[2] < 1.0 && sim.npcs[0].people.yielding.is_none(), "{n:?}");
    }

    // A man climbing a ladder meets people too: climbing up past a teammate at its foot, he makes him step
    // aside (a man on a ladder makes one off it step aside, whatever their ranks)
    #[test]
    fn a_man_climbing_a_ladder_past_a_teammate_makes_him_step_aside() {
        let mut sim = at_a_ladder();
        sim.human_collision = true;
        sim.player_bodies = true;
        press_use(&mut sim, 0);
        run(&mut sim, &holding(), 0.6);
        assert!(sim.players[0].ladder.is_some());
        sim.players[0].ai_played = true;
        sim.players[0].people.rank = people::RAINBOW_RANK_BASE + 4;
        let feet = sim.players[0].player.pos;
        let s = sim.add_player([feet[0], 0.0, feet[2] - 60.0]).unwrap();
        sim.players[s].ai_played = true;
        sim.players[s].people.rank = people::RAINBOW_RANK_BASE;
        let mut lines = Vec::new();
        for _ in 0..5 {
            sim.tick(&[Input { forward: true, ..holding() }, Input::default()], TICK);
            lines.extend(sim.people_events.iter().map(|e| e.to_json()));
        }
        assert!(lines.iter().any(|l| l.contains(&format!("\"what\":\"yield\",\"who\":\"p{s}\",\"whom\":\"p0\""))), "{lines:?}");
    }

    // Each brain thinks in turn, its stuck check before its own bumps, and a collision turned off takes
    // effect at the man's next move: a junior whose stuck check turns him off is still solid to a senior
    // whose bump comes after in the same tick, and steps aside for him
    #[test]
    fn a_junior_turned_off_by_his_stuck_check_is_still_made_to_step_aside_by_a_later_bump_that_tick() {
        let mut sim = men_in_the_demo(&[[0.0, 0.0, 72.6], [0.0, 0.0, 0.0]], true);
        sim.players[0].player.pos = [600.0, 0.0, -600.0];
        // p1 the junior (thinks first), p2 the senior
        sim.players[1].people.rank = people::RAINBOW_RANK_BASE + 1;
        sim.players[2].people.rank = people::RAINBOW_RANK_BASE;
        let at = sim.players[1].player.pos;
        sim.players[1].people.anchors[1] = people::Anchor { at, for_secs: people::STUCK_WIDE.1 - TICK / 2.0 };
        sim.players[1].people.meant_last = true;
        sim.players[1].people.yielding = Some(people::Yield { for_whom: people::Who::Player(2), since: sim.time });
        let run_on = Input { forward: true, run: true, yaw: quantize(0.0), ..Input::default() };
        sim.tick(&[Input::default(), Input::default(), run_on], TICK);
        let j = sim.players[1].people.clone();
        assert!(j.off.is_some() && j.collides && j.yielding.is_some(), "{j:?}");
        // Its collision goes off at its next move
        sim.tick(&[Input::default(), Input::default(), Input::default()], TICK);
        assert!(!sim.players[1].people.collides);
    }

    // A step aside that has run out is popped at its own man's turn, after the bumps of the men who think before
    // him: a senior thinking before him who walks into him that tick finds the step aside still his and gives no
    // new one; one thinking after him gives one
    #[test]
    fn a_step_aside_that_runs_out_is_still_there_for_a_senior_who_thinks_before_the_junior() {
        let new_yield_given = |senior_first: bool| {
            let (s, j) = if senior_first { (1, 2) } else { (2, 1) };
            let mut at = [[0.0, 0.0, 0.0]; 2];
            at[s - 1] = [0.0, 0.0, 0.0];
            at[j - 1] = [0.0, 0.0, 72.6];
            let mut sim = men_in_the_demo(&at, true);
            sim.players[0].player.pos = [600.0, 0.0, -600.0];
            sim.players[s].people.rank = people::RAINBOW_RANK_BASE;
            sim.players[j].people.rank = people::RAINBOW_RANK_BASE + 1;
            sim.players[j].people.yielding = Some(people::Yield { for_whom: people::Who::Player(s), since: sim.time - 3.5 });
            let mut inputs = vec![Input::default(); 3];
            inputs[s] = Input { forward: true, run: true, yaw: quantize(0.0), ..Input::default() };
            sim.tick(&inputs, TICK);
            sim.people_events.iter().any(|e| e.to_json().contains(&format!("\"what\":\"yield\",\"who\":\"p{j}\"")))
        };
        assert!(!new_yield_given(true), "the senior thinks first: the step aside is still his");
        assert!(new_yield_given(false), "the senior thinks after: he is made to step aside again");
    }

    // A man's collision, turned off or on, takes effect at his own move: one moving before him in the tick still
    // meets him as he was
    #[test]
    fn a_man_walking_into_one_whose_collision_goes_off_this_tick_is_still_held_by_him() {
        let mut sim = men_in_the_demo(&[[0.0, 0.0, 0.0], [0.0, 0.0, 72.6]], true);
        sim.players[0].player.pos = [600.0, 0.0, -600.0];
        sim.players[2].people.pending = Some(false);
        sim.tick(&[Input::default(), Input { forward: true, run: true, yaw: quantize(0.0), ..Input::default() }, Input::default()], TICK);
        let (a, b) = (sim.players[1].player.pos, sim.players[2].player.pos);
        assert!((a[0] - b[0]).hypot(a[2] - b[2]) >= 2.0 * sweep::RADIUS - 0.01, "{a:?} {b:?}");
        assert!(!sim.players[2].people.collides, "off at his own move");
        // A character's is the same: the player moves before it
        let mut sim = demo_with_npcs();
        sim.players[0].own = true;
        sim.player_bodies = true;
        sim.human_collision = true;
        sim.npcs[0].pos = [0.0, 0.0, -200.0];
        sim.npcs[0].floor = 0.0;
        sim.players[0].player.pos = [0.0, 0.0, -272.6];
        sim.npcs[0].people.pending = Some(false);
        sim.tick(&[holding_forward()], TICK);
        let (a, b) = (sim.players[0].player.pos, sim.npcs[0].pos);
        assert!((a[0] - b[0]).hypot(a[2] - b[2]) >= 2.0 * sweep::RADIUS - 0.01, "{a:?} {b:?}");
        assert!(!sim.npcs[0].people.collides);
    }

    // On the last moment of a step off a ladder the man is still a climber for the men he meets: a teammate of
    // his own rank standing where he steps off is made to step aside
    #[test]
    fn a_man_stepping_off_a_ladder_makes_one_standing_where_he_lands_step_aside() {
        let mut sim = at_a_ladder();
        sim.human_collision = true;
        sim.player_bodies = true;
        press_use(&mut sim, 0);
        run(&mut sim, &holding(), 0.6);
        sim.players[0].ai_played = true;
        sim.players[0].people.rank = people::RAINBOW_RANK_BASE;
        let up = Input { forward: true, ..holding() };
        let mut ticks = 0;
        let (from, to) = loop {
            sim.tick(&[up], TICK);
            ticks += 1;
            assert!(ticks < 900, "never stepped off");
            if let Some(crate::ladder::OnLadder { phase: crate::ladder::Phase::Off { from, to, .. }, .. }) = sim.players[0].ladder {
                break (from, to);
            }
        };
        // Just out of reach of every place of the step off but its last
        let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
        let l = dx.hypot(dz).max(1e-3);
        let s = sim.add_player([to[0] + dx / l * 72.4, to[1], to[2] + dz / l * 72.4]).unwrap();
        sim.players[s].ai_played = true;
        sim.players[s].people.rank = people::RAINBOW_RANK_BASE;
        let mut lines = Vec::new();
        while sim.players[0].ladder.is_some() {
            sim.tick(&[up, Input::default()], TICK);
            lines.extend(sim.people_events.iter().map(|e| e.to_json()));
        }
        assert!(lines.iter().any(|l| l.contains(&format!("\"what\":\"yield\",\"who\":\"p{s}\",\"whom\":\"p0\""))), "{lines:?}");
    }

    #[test]
    fn a_restarted_scene_has_the_doors_panes_and_characters_of_the_start() {
        let mut sim = demo_with_npcs();
        let (npc, feet) = (sim.npcs[0].pos, sim.players[0].player.pos);
        run(&mut sim, &holding(), 0.2);
        sim.npcs[0].pos[0] += 400.0;
        sim.npcs[0].health.hp = 0.0;
        sim.players[0].player.pos = [900.0, 0.0, 900.0];
        sim.players[0].hp = 1.0;
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade::thrown([0.0; 3], [0.0, 1.0, 0.0], 0.5, [0.0; 3]), owner: 0, by, side: None, def: None, room: None });
        sim.smoke.push(grenade::SmokeCloud { pos: [0.0; 3], born: 0.0 });
        let time = sim.time;
        sim.restart_scene(3);
        assert_eq!(sim.npcs[0].pos, npc);
        assert!(sim.npcs[0].health.hp > 0.0);
        assert_eq!((sim.players[0].player.pos, sim.players[0].hp), (feet, PLAYER_HP));
        assert!(sim.thrown.is_empty() && sim.smoke.is_empty());
        assert_eq!(sim.time, time, "time goes on");
    }

    #[test]
    fn a_restarted_scene_forgets_the_last_scenes_alarm_and_gadget_work() {
        let mut sim = demo_with_npcs();
        let object = |done| crate::gadget::MissionObject { action: "Disarm Bomb".into(), name: "bomb".into(), model: String::new(), pos: [0.0; 3], turn: [0.0, 0.0, 0.0, 1.0], linked: Vec::new(), done, minimum: None, skill: Some(crate::mission::MsoSkill::Demolitions), active: true, done_sound: None };
        sim.gadgets.objects = vec![object(false)];
        sim.mark_start();
        // The last scene: the bomb disarmed, the alarm raised, a door locked and blown, a charge down
        sim.gadgets.objects[0].done = true;
        sim.gadgets.locked.push(0);
        sim.gadgets.blown.push(0);
        sim.gadgets.pucks.push(crate::gadget::Puck { pos: [0.0; 3], by: 0 });
        sim.gadgets.set_hold(0, Some(crate::gadget::Hold { target: crate::gadget::Target::Object(0), elapsed: 1.0, duration: 5.0 }));
        sim.tally.alarm = true;
        sim.tally.objects.push(("bomb".into(), 0, 1.0));
        sim.tally.reported = 1;
        sim.restart_scene(2);
        assert!(!sim.gadgets.objects[0].done, "the objective can be done again");
        assert!(sim.gadgets.locked.is_empty() && sim.gadgets.blown.is_empty() && sim.gadgets.placed.is_empty() && sim.gadgets.pucks.is_empty());
        assert!(sim.gadgets.holds.iter().all(Option::is_none) && sim.gadgets.events.is_empty());
        assert_eq!(sim.tally, terrorist::Tally::default(), "no one starts alerted");
    }

    #[test]
    fn a_solo_game_keeps_its_start() {
        // Playing alone has no round to begin; its start is marked once the level is loaded
        let path = std::path::Path::new("data/map/rm05/rm05.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let level = Rc::new(crate::map::read(path).expect("the level loads"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([42060.0, 31967.0, 37460.0]);
        sim.mark_start();
        assert!(!sim.doors.is_empty() && !sim.panes.is_empty(), "rm05 has doors and glass");
        let (doors, feet) = (sim.door_states.iter().map(|d| d.open).collect::<Vec<_>>(), sim.players[0].player.pos);
        sim.set_doors_open(1.0);
        sim.broken_at[0] = Some(1.0);
        let name = sim.panes[0].name.clone();
        sim.world.switch_off(&name);
        sim.players[0].player.pos = [0.0; 3];
        sim.restart_scene(9);
        assert_eq!(sim.door_states.iter().map(|d| d.open).collect::<Vec<_>>(), doors);
        assert!(sim.broken_at.iter().all(Option::is_none));
        assert_eq!(sim.players[0].player.pos, feet);
    }

    #[test]
    fn a_restarted_scene_draws_the_same_numbers_for_its_seed() {
        let mut sim = demo_with_npcs();
        sim.restart_scene(5);
        let first = sim.rng;
        run(&mut sim, &holding(), 0.2);
        sim.restart_scene(5);
        assert_eq!(sim.rng, first);
        assert_eq!(sim.rng, 5 | 1);
        sim.restart_scene(6);
        assert_ne!(sim.rng, first);
    }

    #[test]
    fn the_missions_rules_start_over() {
        let mut sim = demo_with_npcs();
        // Installed after the start was marked, as a game's are
        const KILL_ALL: &str = "HUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION VC_GEN_RESCUE_ALL_HOSTAGES\nGOAL_TYPE PRIMARY_GOAL\nHAS_REACHED_EXTRACTION_ZONE 1\nNUMBER ALL\nRESULT PARTIAL_SUCCESS\n\
            HUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION VC_GEN_KILL_ALL_TERRORISTS\nHAS_BEEN_KILLED 1\nNUMBER ALL\nRESULT NO_RESULT\nCOMPLETES 1 0\n";
        let roles = vec![rules::Role::Terrorist, rules::Role::Hostage];
        sim.start_rules(rules::MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::parse(KILL_ALL), roles, None));
        sim.respawn = false;
        sim.npcs[0].health.hp = 0.0;
        sim.npcs[0].health.state = combat::NpcState::Dead { motion: "thdu_1", start: sim.time };
        run(&mut sim, &holding(), 0.2);
        assert_ne!(sim.rules.as_ref().unwrap().tracker.outcome, crate::objectives::Outcome::Going, "the mission ended");
        sim.restart_scene(1);
        let r = sim.rules.as_ref().unwrap();
        assert_eq!((r.ended, &r.tracker.outcome), (None, &crate::objectives::Outcome::Going));
        assert!(sim.npcs[0].health.hp > 0.0);
    }

    #[test]
    fn our_additions_start_off_in_every_game() {
        // The owner's decision (2026-12-07): what the original does not have starts off, in a
        // game played alone, a hosted one and a dedicated server's alike; each is a setting
        let sim = demo();
        assert!(!sim.climb && !sim.lean_move && !sim.smoke_cloud && !sim.corpse_settle && !sim.modern_handling && !sim.corpse_clear);
        assert_eq!(sim.death_fall_speed, 1.0);
        assert!(!sim.player_bodies, "only a game played alone turns it on");
        assert!(!sim.ladder_run, "a bare sim has it off; a game turns it on");
        assert!(!crate::sim::squad::Squad::new(None).room_entry);
        // A server's game, and each player's copy of it, from the rules it was set up with
        let built = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        assert!(!built.climb && !built.lean_move && !built.smoke_cloud && !built.corpse_settle && !built.modern_handling && !built.corpse_clear);
        // A server's game and each player's copy of it: the client predicts what the server does
        assert!(!built.player_bodies);
        assert!(built.ladder_run, "the original's rule: on for a server's game and each client's copy");
        assert!(!sim.thrown_collision && built.thrown_collision, "grenades meet the level round them in every game; a bare sim plays as old recordings");
        assert_eq!(built.death_fall_speed, 1.0);
        let on = crate::net::proto::Setup { climb: true, lean_move: true, smoke_cloud: true, corpse_settle: true, modern_handling: true, corpse_clear: true, death_fall_speed: 2.0, ..crate::net::lab::demo_setup() };
        let built = crate::net::setup::build_sim(&on).unwrap();
        assert!(built.climb && built.lean_move && built.smoke_cloud && built.corpse_settle && built.modern_handling && built.corpse_clear);
        assert_eq!(built.death_fall_speed, 2.0);
    }

    #[test]
    fn a_blasts_kind_is_its_explosion_classs_visual_type() {
        assert_eq!(BlastKind::of_visual("grenade"), (BlastKind::Frag, 1.0));
        assert_eq!(BlastKind::of_visual("flashbang"), (BlastKind::Flash, 1.0));
        assert_eq!(BlastKind::of_visual("breaching"), (BlastKind::Breach, 1.0));
        assert_eq!(BlastKind::of_visual("Small Fueled"), (BlastKind::Fuel, 1.0));
        assert_eq!(BlastKind::of_visual("medium fueled"), (BlastKind::Fuel, 1.5));
        assert_eq!(BlastKind::of_visual("large fueled"), (BlastKind::Fuel, 2.0));
        assert_eq!(BlastKind::of_visual("proximity mine"), (BlastKind::Frag, 1.0));
    }

    #[test]
    fn a_god_takes_no_harm_and_does_not_flinch() {
        let mut sim = demo();
        sim.god = true;
        let mut ev = Vec::new();
        let wound = Wound::Shot(combat::BodyPart::Torso, combat::Facing::Front);
        sim.hurt_player(0, None, PLAYER_HP * 2.0, [0.0, 100.0, -350.0], wound, Cause::Terrorist, &mut ev);
        let p = &sim.players[0];
        assert_eq!(p.hp, PLAYER_HP);
        assert!(p.respawn_at.is_none() && p.hit.is_none());
    }

    fn cheat(sim: &mut Sim, words: &str, me: usize) -> Vec<String> {
        sim.apply_cheats(crate::cheats::Line::of_words(words.split_whitespace()), me)
    }

    fn shot_down(sim: &mut Sim, slot: usize) {
        let wound = Wound::Shot(combat::BodyPart::Torso, combat::Facing::Front);
        sim.hurt_player(slot, None, PLAYER_HP * 2.0, [0.0, 100.0, -350.0], wound, Cause::Terrorist, &mut Vec::new());
    }

    #[test]
    fn cheat_avatargod_spares_the_man_played_and_teamgod_every_operative() {
        let mut sim = demo();
        sim.add_player([100.0, 0.0, -350.0]);
        assert_eq!(cheat(&mut sim, "avatargod", 0), vec!["Avatar God Mode On"]);
        shot_down(&mut sim, 1);
        shot_down(&mut sim, 0);
        assert!(sim.players[1].respawn_at.is_some(), "the other man is hurt");
        assert!(sim.players[0].respawn_at.is_none() && sim.players[0].hp == PLAYER_HP);
        let mut sim = demo();
        sim.add_player([100.0, 0.0, -350.0]);
        assert_eq!(cheat(&mut sim, "TEAMGOD", 1), vec!["Team God Mode On"]);
        shot_down(&mut sim, 0);
        shot_down(&mut sim, 1);
        assert!(sim.players.iter().all(|p| p.respawn_at.is_none() && p.hp == PLAYER_HP));
        assert_eq!(cheat(&mut sim, "teamgod", 1), vec!["Team God Mode Off"]);
    }

    #[test]
    fn cheat_several_words_in_a_line_all_apply_and_a_line_of_none_changes_nothing() {
        let mut sim = demo();
        let said = cheat(&mut sim, "teamgod explore nobrainer", 0);
        assert_eq!(said, vec!["Team God Mode On", "Turning Brains Off", "Victory Conditions Off"]);
        assert!(sim.cheats.cheated);
        let mut sim = demo();
        assert!(cheat(&mut sim, "hello", 0).is_empty());
        assert!(!sim.cheats.cheated);
    }

    #[test]
    fn cheat_death_kills_the_man_played_even_with_god_mode_on() {
        let mut sim = demo();
        sim.add_player([100.0, 0.0, -350.0]);
        cheat(&mut sim, "teamgod", 1);
        assert!(cheat(&mut sim, "death", 1).is_empty(), "it prints nothing");
        assert!(sim.players[1].respawn_at.is_some() && sim.players[0].respawn_at.is_none());
        assert!(sim.cheats.is_god(1), "god mode is still on");
    }

    #[test]
    fn cheat_inventory_refill_fills_the_guns_and_the_grenades_of_the_man_played() {
        let mut sim = demo();
        let (ammo, reserve, grenades) = (sim.players[0].ammo, sim.players[0].reserve, sim.players[0].grenades_left);
        sim.players[0].ammo = 1;
        sim.players[0].reserve = 0;
        sim.players[0].grenades_left = 0;
        assert_eq!(cheat(&mut sim, "5fingerdiscount", 0), vec!["Inventory Refilled"]);
        let p = &sim.players[0];
        assert_eq!((p.ammo, p.reserve, p.grenades_left), (ammo, reserve, grenades));
    }

    fn shot_at(sim: &mut Sim, part: combat::BodyPart) {
        let wound = Wound::Shot(part, combat::Facing::Front);
        sim.hurt_player(0, None, 30.0, [0.0, 50.0, -350.0], wound, Cause::Terrorist, &mut Vec::new());
    }

    #[test]
    fn a_players_third_wound_to_the_legs_puts_them_down() {
        use crate::gfcm::Effect;
        let mut sim = demo();
        let (leg, arm) = (combat::BodyPart::LeftLeg, combat::BodyPart::RightArm);
        assert_eq!(sim.player_bullet_damage(0, Some(Effect::Wounded), leg), player_wound());
        (sim.players[0].wounds, sim.players[0].leg_wounds) = (2, 2);
        sim.players[0].hp = PLAYER_HP - 2.0 * player_wound();
        assert_eq!(sim.player_bullet_damage(0, Some(Effect::Wounded), arm), player_wound());
        assert_eq!(sim.player_bullet_damage(0, Some(Effect::Wounded), leg), sim.players[0].hp);
        assert_eq!(sim.player_bullet_damage(0, Some(Effect::Nothing), leg), 0.0);
        assert_eq!(sim.player_bullet_damage(0, Some(Effect::Incapacitated), arm), sim.players[0].hp);
    }

    #[test]
    fn a_bullet_that_wounds_counts_and_one_in_a_leg_counts_as_a_leg_wound() {
        let mut sim = demo();
        shot_at(&mut sim, combat::BodyPart::Torso);
        assert_eq!((sim.players[0].wounds, sim.players[0].leg_wounds), (1, 0));
        shot_at(&mut sim, combat::BodyPart::RightLeg);
        assert_eq!((sim.players[0].wounds, sim.players[0].leg_wounds), (2, 1));
        let wound = Wound::Shot(combat::BodyPart::LeftLeg, combat::Facing::Front);
        sim.hurt_player(0, None, PLAYER_HP, [0.0, 50.0, -350.0], wound, Cause::Terrorist, &mut Vec::new());
        assert_eq!((sim.players[0].wounds, sim.players[0].leg_wounds), (2, 1));
        let mut sim = demo();
        let wound = Wound::Shot(combat::BodyPart::LeftLeg, combat::Facing::Front);
        sim.hurt_player(0, None, 0.0, [0.0, 50.0, -350.0], wound, Cause::Terrorist, &mut Vec::new());
        assert_eq!((sim.players[0].wounds, sim.players[0].leg_wounds), (0, 0));
    }

    #[test]
    fn body_armor_counts_only_under_its_rule() {
        use crate::gfcm::{Armor, BodyArmor, Effect};
        let mut sim = demo();
        let standard = BodyArmor { chest: Armor::Standard, abdomen: Armor::Standard, legs: Armor::Light, head: Armor::Standard };
        sim.wear(0, standard);
        assert_eq!(sim.players[0].armor, standard);
        assert_eq!(sim.armor_of(Actor::Player(0)), BodyArmor::LIGHT, "without the rule nobody wears any");
        sim.armour_damage = true;
        assert_eq!(sim.armor_of(Actor::Player(0)), standard);
        sim.npcs.push(characters::Npc { armor: standard, ..characters::Npc::default() });
        assert_eq!(sim.armor_of(Actor::Npc(sim.npcs.len() - 1)), standard);
        if sim.gunfire.is_none() {
            return;
        }
        // A 9mm round at 15 m to the chest: in standard armor a wound at worst, bare it puts
        // someone down more often than not (gfcm's tests have the odds)
        let ammo = Some(("9mmP(FMJ)".to_string(), false));
        let mut downs = |armor: BodyArmor| (0..400)
            .filter_map(|_| sim.bullet_effect(ammo.as_ref(), combat::BodyPart::Torso, combat::Facing::Front, 1500.0, None, 0.0, armor))
            .filter(|e| *e >= Effect::Incapacitated).count();
        assert_eq!(downs(standard), 0);
        assert!(downs(BodyArmor::LIGHT) > 150);
    }

    #[test]
    fn a_blast_does_not_make_a_player_limp() {
        let mut sim = demo();
        sim.hurt_player(0, None, 30.0, [0.0, 50.0, -350.0], Wound::Blast(combat::Facing::Front), Cause::Grenade, &mut Vec::new());
        assert!(sim.players[0].hp < PLAYER_HP);
        assert_eq!((sim.players[0].wounds, sim.players[0].leg_wounds), (0, 0));
    }

    #[test]
    fn wounds_last_until_the_player_is_back() {
        let mut sim = demo();
        shot_at(&mut sim, combat::BodyPart::LeftLeg);
        sim.respawn(0);
        assert_eq!((sim.players[0].wounds, sim.players[0].leg_wounds), (0, 0));
        shot_at(&mut sim, combat::BodyPart::LeftLeg);
        sim.new_round(1);
        assert_eq!((sim.players[0].wounds, sim.players[0].leg_wounds), (0, 0));
    }

    #[test]
    fn a_leg_wound_slows_a_walk_to_the_wounded_motions_speed_and_never_speeds_a_strafe_up() {
        use movement::Movement::*;
        assert_eq!(movement::pace(Walk, false, 0, 1), limp_speed(Walk, false));
        assert!((movement::pace(Walk, false, 1, 1) - limp_speed(Walk, false) / 1.05).abs() < 1e-3);
        assert_eq!(movement::pace(Run, false, 0, 1), limp_speed(Run, false));
        for m in [WalkLeft, WalkRight, StrafeLeft, StrafeRight, Back, RunBack] {
            assert!(movement::pace(m, false, 0, 1) <= ground_speed(m), "{m:?}");
        }
        assert_eq!(movement::pace(WalkLeft, false, 0, 1), ground_speed(WalkLeft));
        assert_eq!(movement::pace(Run, true, 0, 1), limp_speed(Run, true));
        assert_eq!(movement::pace(Walk, true, 0, 1), crouched_speed(Walk));
        assert!((movement::pace(Run, false, 2, 0) - ground_speed(Run) / 1.1).abs() < 1e-3);
        assert!((movement::pace(Run, false, 20, 0) - ground_speed(Run) / 1.4).abs() < 1e-3);

        let mut sim = demo();
        sim.players[0].leg_wounds = 1;
        sim.players[0].wounds = 1;
        let z = sim.players[0].player.pos[2];
        run(&mut sim, &Input { forward: true, run: false, ..holding() }, 0.5);
        let gone = (sim.players[0].player.pos[2] - z).abs();
        let expected = limp_speed(movement::Movement::Walk, false) / 1.05 * 0.5;
        assert!((gone - expected).abs() < 5.0, "{gone} against {expected}");
    }

    /// Run `seconds` of ticks with the same input, keeping every event
    fn run(sim: &mut Sim, input: &Input, seconds: f32) -> Vec<Event> {
        (0..(seconds / TICK).round() as usize).flat_map(|_| sim.tick(&[*input], TICK)).collect()
    }

    #[test]
    fn the_trigger_fires_at_the_guns_rate_until_the_magazine_is_empty() {
        let mut sim = demo();
        let fire = Input { fire: true, ..holding() };
        run(&mut sim, &fire, 1.0);
        // About 800 rounds a minute
        let ammo = sim.players[0].ammo;
        assert!((12..=15).contains(&(30 - ammo)), "{ammo} rounds left");
        run(&mut sim, &fire, 2.0);
        // Dry after 2.25 s, so the reload has begun and no round is fired during it
        assert!(sim.players[0].reload_until.is_some());
        assert_eq!(sim.players[0].ammo, 0);
    }

    #[test]
    fn a_reload_takes_its_time_then_fills_the_magazine_from_the_reserve() {
        let mut sim = demo();
        sim.players[0].ammo = 10;
        sim.tick(&[Input { reload: true, ..holding() }], TICK);
        assert!(sim.players[0].reload_until.is_some());
        run(&mut sim, &holding(), RELOAD_SECONDS - 0.2);
        assert_eq!(sim.players[0].ammo, 10);
        run(&mut sim, &holding(), 0.4);
        let p = &sim.players[0];
        assert_eq!((p.ammo, p.reserve, p.reload_until), (30, 70, None));
    }

    /// A weapon's file as the MP5's is, with the magazine, the rate of fire, the ways it fires, the
    /// class it is read with and its recoil (the seventh of the spread's numbers)
    fn wpn(magazine: u32, rate: u32, modes: &str, class: &str, recoil: f32) -> Rc<crate::weapon::Weapon> {
        let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n{magazine}\n{rate}\n{modes}\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"{class}\"\n\"subgun\"\n\"{class}\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n{recoil}\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
        Rc::new(crate::weapon::parse(&text).unwrap())
    }

    /// A sim of the demo room whose player carries `kit`, each gun with its spare magazines
    fn armed(kit: &[(Rc<crate::weapon::Weapon>, u32)]) -> Sim {
        let mut sim = demo();
        sim.arm(0, kit);
        sim
    }

    fn shots(events: &[Event]) -> usize {
        events.iter().filter(|e| matches!(e, Event::Shot { .. })).count()
    }

    #[test]
    fn a_gun_fires_at_the_rate_its_file_gives() {
        let fired = |rate| {
            let mut sim = armed(&[(wpn(100, rate, "1\t1\t1\t1", "subgun", 2.5), 2)]);
            shots(&run(&mut sim, &Input { fire: true, ..holding() }, 1.0))
        };
        // About 600 and 300 rounds a minute
        let (fast, slow) = (fired(600), fired(300));
        assert!((8..=10).contains(&fast) && (4..=5).contains(&slow), "{fast} {slow}");
    }

    #[test]
    fn a_magazine_is_the_guns_and_the_reload_fills_it_from_the_spare_magazines() {
        let mut sim = armed(&[(wpn(12, 600, "1\t1\t0\t0", "pistol", 2.5), 3)]);
        let p = &sim.players[0];
        assert_eq!((p.ammo, p.reserve), (12, 36));
        sim.players[0].ammo = 5;
        sim.tick(&[Input { reload: true, ..holding() }], TICK);
        run(&mut sim, &holding(), RELOAD_SECONDS + 0.2);
        let p = &sim.players[0];
        assert_eq!((p.ammo, p.reserve), (12, 29));
    }

    #[test]
    fn single_shots_need_the_trigger_let_go_between() {
        let mut sim = armed(&[(wpn(30, 600, "1\t1\t0\t0", "pistol", 2.5), 2)]);
        // Held down for a second: the one round
        assert_eq!(shots(&run(&mut sim, &Input { fire: true, ..holding() }, 1.0)), 1);
        // Let go and pulled again, as many times as the gun's pace allows
        let mut fired = 0;
        for _ in 0..3 {
            run(&mut sim, &holding(), 0.3);
            fired += shots(&run(&mut sim, &Input { fire: true, ..holding() }, 0.1));
        }
        assert_eq!(fired, 3);
    }

    #[test]
    fn a_burst_is_three_rounds_a_pull_however_long_the_trigger_is_held() {
        let mut sim = armed(&[(wpn(30, 600, "1\t0\t1\t0", "subgun", 2.5), 2)]);
        assert_eq!(sim.players[0].arms.mode(), Some(crate::weapon::Mode::Burst));
        assert_eq!(shots(&run(&mut sim, &Input { fire: true, ..holding() }, 2.0)), 3);
        // A short pull still gives the whole burst
        run(&mut sim, &holding(), 0.5);
        let mut fired = shots(&sim.tick(&[Input { fire: true, ..holding() }], TICK));
        fired += shots(&run(&mut sim, &holding(), 1.0));
        assert_eq!(fired, 3);
        assert_eq!(sim.players[0].ammo, 24);
    }

    /// A gun of the class the file says: its `class` and `hold` lines, and the `reload` class
    fn classed(class: &str, reload: &str, modes: &str) -> Rc<crate::weapon::Weapon> {
        let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n{modes}\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"{class}\"\n\"{reload}\"\n\"{class}\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
        Rc::new(crate::weapon::parse(&text).unwrap())
    }

    fn starts(prefs: [arms::StartPref; 4]) -> arms::StartModes {
        arms::StartModes(prefs)
    }

    /// The mode a gun starts in for a player (`own`) or an operative, with the player's `starts`
    fn start_of(gun: &Rc<crate::weapon::Weapon>, starts: arms::StartModes, own: bool) -> crate::weapon::Mode {
        let mut sim = demo();
        sim.start_modes = starts;
        sim.players[0].own = own;
        sim.arm(0, &[(gun.clone(), 2)]);
        sim.players[0].arms.mode().unwrap()
    }

    #[test]
    fn each_class_of_gun_starts_in_the_mode_the_player_chose_for_it() {
        use crate::weapon::Mode;
        use arms::StartPref::{Auto, Burst, Inherit, Single};
        let all = "1\t1\t1\t1";
        let rifle = classed("long arm", "subgun", all);
        let smg = classed("subgun", "subgun", all);
        let shotgun = classed("long arm", "shotgun", "1\t1\t0\t0");
        let pistol = classed("pistol", "pistol", "1\t1\t0\t1");
        let none = starts([Inherit; 4]);
        for g in [&rifle, &smg, &pistol] {
            assert_eq!(start_of(g, none, true), Mode::Auto);
        }
        // Each class takes its own setting and no other's
        let rifles = starts([Single, Inherit, Inherit, Inherit]);
        assert_eq!((start_of(&rifle, rifles, true), start_of(&smg, rifles, true)), (Mode::Single, Mode::Auto));
        let smgs = starts([Inherit, Burst, Inherit, Inherit]);
        assert_eq!((start_of(&smg, smgs, true), start_of(&rifle, smgs, true)), (Mode::Burst, Mode::Auto));
        let pistols = starts([Inherit, Inherit, Inherit, Single]);
        assert_eq!((start_of(&pistol, pistols, true), start_of(&smg, pistols, true)), (Mode::Single, Mode::Auto));
        let shotguns = starts([Inherit, Inherit, Auto, Inherit]);
        // A shotgun has no auto: it falls back to its own first mode
        assert_eq!(start_of(&shotgun, shotguns, true), Mode::Single);
        // The Enhanced preset: rifles and subguns on single, the others as they were
        let enhanced = arms::StartModes::ENHANCED;
        assert_eq!((start_of(&rifle, enhanced, true), start_of(&smg, enhanced, true), start_of(&pistol, enhanced, true)), (Mode::Single, Mode::Single, Mode::Auto));
        // Auto is chosen where the gun has it and a burst where it has none
        let auto = starts([Auto; 4]);
        assert_eq!(start_of(&rifle, auto, true), Mode::Auto);
        let no_burst = classed("long arm", "subgun", "1\t1\t0\t1");
        assert_eq!(start_of(&no_burst, starts([Burst; 4]), true), Mode::Auto);
    }

    #[test]
    fn the_start_modes_set_at_the_start_reach_the_guns_already_issued_and_only_then() {
        use crate::weapon::Mode;
        use arms::StartPref::{Auto, Inherit, Single};
        let rifle = classed("long arm", "subgun", "1\t1\t1\t1");
        // The plan's kit is issued before the first frame sets the rules
        let mut sim = demo();
        sim.players[0].own = true;
        sim.arm(0, &[(rifle.clone(), 2)]);
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Auto));
        sim.set_start_modes(arms::StartModes([Single, Inherit, Inherit, Inherit]));
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Single));
        // Once the game has run, a change of the setting is for the guns drawn from then on
        run(&mut sim, &holding(), 0.1);
        sim.set_start_modes(arms::StartModes([Auto, Inherit, Inherit, Inherit]));
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Single));
        assert_eq!(sim.start_modes.0[0], Auto);
        // An operative's gun is never touched
        let mut sim = demo();
        sim.arm(0, &[(rifle, 2)]);
        sim.set_start_modes(arms::StartModes([Single; 4]));
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Auto));
    }

    #[test]
    fn an_operative_and_the_terrorists_start_as_the_original_has_it() {
        use crate::weapon::Mode;
        let rifle = classed("long arm", "subgun", "1\t1\t1\t1");
        let on = arms::StartModes::ENHANCED;
        assert_eq!(start_of(&rifle, on, false), Mode::Auto);
        // Taking over an operative sets their guns to the player's choice; the other one is let be
        let mut sim = demo();
        sim.start_modes = on;
        let second = sim.add_player([50.0, 0.0, -350.0]).unwrap();
        sim.arm(0, &[(rifle.clone(), 2)]);
        sim.arm(second, &[(rifle.clone(), 2)]);
        assert_eq!((sim.players[0].arms.mode(), sim.players[second].arms.mode()), (Some(Mode::Auto), Some(Mode::Auto)));
        sim.make_own(0, second);
        assert_eq!((sim.players[0].arms.mode(), sim.players[second].arms.mode()), (Some(Mode::Auto), Some(Mode::Single)));
        // The one they left is no longer theirs: it comes back from a fall as the original has it
        sim.players[0].own = true;
        sim.make_own(0, second);
        assert!(!sim.players[0].own && sim.players[second].own);
        // They come back from a fall in it too, and the key still steps through them all
        sim.spawns = vec![[0.0, 0.0, -300.0]];
        sim.tick(&[Input { firemode: true, ..holding() }, Input { firemode: true, ..holding() }], TICK);
        assert_eq!(sim.players[second].arms.mode(), Some(Mode::Burst));
        sim.respawn(second);
        assert_eq!(sim.players[second].arms.mode(), Some(Mode::Single));
        sim.respawn(0);
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Auto));
    }

    #[test]
    fn the_fire_mode_steps_through_the_modes_the_gun_has() {
        use crate::weapon::Mode;
        let mut sim = armed(&[(wpn(30, 800, "1\t1\t1\t1", "subgun", 2.5), 2)]);
        sim.fire_mode_announce = true;
        let mut seen = vec![sim.players[0].arms.mode().unwrap()];
        for _ in 0..3 {
            sim.tick(&[Input { firemode: true, ..holding() }], TICK);
            seen.push(sim.players[0].arms.mode().unwrap());
        }
        assert_eq!(seen, [Mode::Auto, Mode::Single, Mode::Burst, Mode::Auto]);
        assert_eq!(sim.players[0].message.0, "FIRE MODE: AUTO");
        // One without a burst skips it, and one with a single way stays
        let mut sim = armed(&[(wpn(30, 800, "1\t1\t0\t1", "subgun", 2.5), 2)]);
        sim.tick(&[Input { firemode: true, ..holding() }], TICK);
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Single));
        sim.tick(&[Input { firemode: true, ..holding() }], TICK);
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Auto));
        let mut sim = armed(&[(wpn(5, 1, "1\t1\t0\t0", "sniper", 3.0), 2)]);
        sim.tick(&[Input { firemode: true, ..holding() }], TICK);
        assert_eq!(sim.players[0].arms.mode(), Some(Mode::Single));
    }

    #[test]
    fn the_gun_key_takes_out_the_other_gun_with_each_ones_rounds_kept() {
        let rifle = wpn(30, 800, "1\t1\t1\t1", "subgun", 2.5);
        let pistol = wpn(12, 1, "1\t1\t0\t0", "pistol", 2.7);
        let mut sim = armed(&[(rifle, 6), (pistol, 3)]);
        run(&mut sim, &Input { fire: true, ..holding() }, 0.2);
        let left = sim.players[0].ammo;
        assert!(left < 30);
        sim.tick(&[Input { gun: true, ..holding() }], TICK);
        let p = &sim.players[0];
        assert_eq!((p.arms.current, p.ammo, p.reserve), (1, 12, 36));
        // It cannot fire before it is drawn
        assert_eq!(shots(&run(&mut sim, &Input { fire: true, ..holding() }, 0.3)), 0);
        run(&mut sim, &holding(), 0.5);
        sim.tick(&[Input { gun: true, ..holding() }], TICK);
        let p = &sim.players[0];
        assert_eq!((p.arms.current, p.ammo, p.reserve), (0, left, 180));
        // With a grenade out, the key goes back to the gun in the hand, not to the other
        sim.tick(&[Input { grenade: true, ..holding() }], TICK);
        sim.tick(&[Input { gun: true, ..holding() }], TICK);
        assert_eq!((sim.players[0].equipped_grenade, sim.players[0].arms.current), (false, 0));
        // With one gun, nothing changes
        let mut sim = armed(&[(wpn(30, 800, "1\t1\t1\t1", "subgun", 2.5), 6)]);
        sim.tick(&[Input { gun: true, ..holding() }], TICK);
        assert_eq!(sim.players[0].arms.current, 0);
    }

    #[test]
    fn the_recoil_bloom_is_the_guns_own() {
        let bloom = |recoil: f32| {
            let mut sim = armed(&[(wpn(30, 600, "1\t1\t1\t1", "subgun", recoil), 2)]);
            run(&mut sim, &holding(), 1.0);
            let before = sim.players[0].aim.angle;
            sim.tick(&[Input { fire: true, ..holding() }], TICK);
            sim.players[0].aim.angle / before
        };
        let (small, large) = (bloom(1.5), bloom(3.0));
        assert!((small - 1.5).abs() < 0.2 && (large - 3.0).abs() < 0.2, "{small} {large}");
    }

    #[test]
    fn a_shotgun_fires_its_pellets_with_each_shot() {
        let text = "ST_EQP_SHOT\n\"i.rsb\"\n\"a.rsb\"\n7\n1\n1\t1\t0\t0\n\"s.wav\"\n\"NONE\"\n\"NONE\"\n\"r.wav\"\n\"m.wav\"\n\"NONE\"\n\"long arm\"\n\"shotgun\"\n\"long arm\"\n\"rsw_shotgun.qob\"\n0.00\t-76.00\t11.00\n1.00\n1\n\"12ga. 00 Buckshot\" 4\n\"12ga. 00 Buckshot\"\n2.33\n2.96\n7.38\n10.53\n18.09\n0.80\n2.89\n1.57\n0.33\n1\n1.25\n0\n31\n\"shotgun sight\"\n";
        let gun = Rc::new(crate::weapon::parse(text).unwrap());
        assert_eq!((gun.rate, gun.reticle.as_str(), gun.pellets), (1, "shotgun sight", 4));
        let mut sim = armed(&[(gun, 3)]);
        let events = sim.tick(&[Input { fire: true, ..holding() }], TICK);
        assert_eq!((shots(&events), sim.players[0].ammo), (4, 6));
        // And it does not fire again for the pump
        assert_eq!(shots(&run(&mut sim, &Input { fire: true, ..holding() }, 0.5)), 0);
    }

    #[test]
    fn a_player_who_comes_back_carries_the_kit_again() {
        let mut sim = armed(&[(wpn(30, 800, "1\t1\t1\t1", "subgun", 2.5), 6), (wpn(12, 1, "1\t1\t0\t0", "pistol", 2.7), 3)]);
        sim.spawns = vec![[0.0, 0.0, -300.0]];
        sim.players[0].ammo = 3;
        sim.respawn(0);
        let p = &sim.players[0];
        assert_eq!((p.arms.held.len(), p.arms.current, p.ammo, p.reserve), (2, 0, 30, 180));
    }

    #[test]
    fn what_a_kit_changes_is_in_the_checksum() {
        let a = armed(&[(wpn(30, 800, "1\t1\t1\t1", "subgun", 2.5), 6)]);
        let mut b = armed(&[(wpn(30, 800, "1\t1\t1\t1", "subgun", 2.5), 6)]);
        assert_eq!(a.checksum(), b.checksum());
        b.tick(&[Input { firemode: true, ..holding() }], TICK);
        let mut c = armed(&[(wpn(30, 800, "1\t1\t1\t1", "subgun", 2.5), 6)]);
        c.tick(&[holding()], TICK);
        assert_ne!(b.checksum(), c.checksum());
    }

    #[test]
    fn a_fire_mode_press_goes_through_the_wire_format_and_is_one_press() {
        let input = Input { firemode: true, fire: true, ..holding() };
        let mut w = crate::bytes::Writer::new();
        w.input(&input, &mut crate::bytes::Before::default());
        let mut r = crate::bytes::Reader::new(&w.0);
        assert_eq!(r.input(&mut crate::bytes::Before::default()).unwrap(), input);
        assert!(!input.held().firemode);
    }

    #[test]
    fn a_thrown_grenade_goes_off_once_when_its_fuse_runs_out() {
        let mut sim = demo();
        let mut events = sim.tick(&[Input { grenade: true, fire: true, ..holding() }], TICK);
        assert!(sim.players[0].equipped_grenade);
        // Wind up for half a second, let go, and wait out the throw and the fuse
        events.extend(run(&mut sim, &Input { fire: true, ..holding() }, 0.5));
        events.extend(run(&mut sim, &holding(), 5.0));
        let blasts = events.iter().filter(|e| matches!(e, Event::Blast { .. })).count();
        assert_eq!(blasts, 1);
        assert_eq!(sim.players[0].grenades_left, 2);
        assert!(sim.thrown.is_empty());
    }

    #[test]
    fn every_wound_and_death_cry_is_a_sound_in_the_game() {
        let dir = std::path::Path::new("data/sound");
        if !dir.exists() {
            eprintln!("skipping: {} not found", dir.display());
            return;
        }
        for killed in [false, true] {
            for roll in 0..60 {
                use crate::voice::TerroristVoice::{Russian, Second, Usual};
                let terrorists = [Usual, Russian, Second].map(|v| npc_voice(false, v, killed, roll));
                for name in [voice(killed, roll), npc_voice(true, Usual, killed, roll)].into_iter().chain(terrorists) {
                    assert!(crate::util::find_path(dir, &name).is_some(), "no such sound as {name}");
                }
            }
        }
    }

    /// A sim of rm11 with the player at `feet`, or None without the game data
    fn rm11(feet: V3) -> Option<Sim> {
        let path = std::path::Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let level = Rc::new(crate::map::read(path).expect("rm11 loads"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player(feet);
        Some(sim)
    }

    // On rm11 the stairs of room 121 climb from its landing (y 32987, z past 40167) toward -z,
    // through the back wall (z 40117) and the ceiling (y 33127) of room 119, to the floor
    // above. 119's wall and ceiling used to stop the player on the way down, and its ceiling
    // to be taken for the floor on the way up, so the stairs were not drawn.
    #[test]
    fn the_player_climbs_the_stairs_through_another_room_and_comes_back_down() {
        let Some(mut sim) = rm11([29863.0, 32990.0, 40320.0]) else { return };
        let on_stairs = |p: V3| p[0] > 29757.0 && p[0] < 30027.0 && p[2] > 39907.0 && p[2] < 40167.0 && p[1] > 32990.0 && p[1] < 33150.0;
        let walk = |sim: &mut Sim, yaw: f32, seconds: f32| {
            let mut input = Input { forward: true, ..Input::default() };
            input.set_look(yaw, 0.0);
            for _ in 0..(seconds / TICK).round() as usize {
                sim.tick(&[input], TICK);
                let p = &sim.players[0];
                if on_stairs(p.player.pos) {
                    assert_eq!(p.render_rooms, vec![121], "on the stairs at {:?}, drawing starts from 121", p.player.pos);
                }
            }
            sim.players[0].player.pos
        };
        // Up, toward -z, and on across the floor above
        let top = walk(&mut sim, 180.0, 3.0);
        assert!(top[1] > 33140.0 && top[2] < 39950.0, "reached the top: {top:?}");
        // And back down to the landing
        let bottom = walk(&mut sim, 0.0, 3.0);
        assert!(bottom[1] < 33000.0 && bottom[2] > 40200.0, "back on the landing: {bottom:?}");
    }

    /// A sim of cl04 with its `.sht` read, the rooms started as a live game starts them, the floor
    /// rule as given, and the player on the landing at the top of the cellar stairs, or None
    /// without the game data
    fn cl04_cellar_landing(listed_floors: bool) -> Option<Sim> {
        let path = std::path::Path::new("data/map/cl04/cl04.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let level = Rc::new(crate::map::read(path).expect("cl04 loads"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.load_ladder_walls(path);
        sim.room_starts = true;
        sim.set_stair_floor_fix(listed_floors);
        sim.add_player([31944.7, 32607.0, 34339.1]);
        Some(sim)
    }

    // On cl04 the cellar stairs of room 26 go down toward -x from a landing at y 32607 to the
    // cellar's floor at 32187. The exterior (room 25) has one huge face that looks up at y 32582,
    // just under the grass, spanning the whole house and the stairs with it; the level does not
    // list it among the exterior's floors, so the original stands no one on it. Taken for a floor,
    // it held the player 25 under the landing, over the stairs, for good.
    #[test]
    fn on_cl04_the_player_walks_down_the_cellar_stairs_and_back_up() {
        let walk = |sim: &mut Sim, yaw: f32, seconds: f32| {
            let mut input = Input { forward: true, ..holding() };
            input.set_look(yaw, 0.0);
            let mut low = f32::INFINITY;
            for _ in 0..(seconds / TICK).round() as usize {
                sim.tick(&[input], TICK);
                low = low.min(sim.players[0].player.pos[1]);
            }
            (sim.players[0].player.pos, low)
        };
        // Every face that looks up a floor, as before: the sheet holds the player over the stairs
        let Some(mut sim) = cl04_cellar_landing(false) else { return };
        let (_, low) = walk(&mut sim, 90.0, 4.0);
        assert!(low > 32580.0, "went down to {low} with every face a floor");
        // Only the listed floors: down to the cellar, drawn from the stairs' room on the way
        let mut sim = cl04_cellar_landing(true).expect("cl04 loads");
        assert!(sim.world.floor_list());
        let mut input = Input { forward: true, ..holding() };
        input.set_look(90.0, 0.0);
        let mut on_stairs = 0;
        for _ in 0..(4.0 / TICK) as usize {
            sim.tick(&[input], TICK);
            let p = &sim.players[0];
            if p.player.pos[1] < 32570.0 && p.player.pos[1] > 32200.0 {
                on_stairs += 1;
                assert!(p.render_rooms.first() == Some(&26), "on the stairs at {:?}, drawing starts from {:?}", p.player.pos, p.render_rooms);
            }
        }
        let bottom = sim.players[0].player.pos;
        assert!(bottom[1] < 32200.0 && on_stairs > 0, "reached the cellar: {bottom:?}");
        // And back up to the landing
        let (top, _) = walk(&mut sim, 270.0, 4.0);
        assert!(top[1] > 32600.0, "back on the landing: {top:?}");
    }

    #[test]
    fn the_player_walks_and_stops_at_a_wall() {
        let mut sim = demo();
        // Facing +Z (yaw 0), the far wall is 850 units off
        run(&mut sim, &Input { forward: true, ..holding() }, 4.0);
        let p = &sim.players[0];
        assert!(p.player.pos[2] > 300.0 && p.player.pos[2] < 500.0, "{:?}", p.player.pos);
        assert!(p.moved_speed < 1.0, "still moving at {}", p.moved_speed);
    }

    /// How far a player walks (or runs) forward in half a second with the stick pushed `stick`
    /// steps, the rule as given
    fn walked_with(stick: u8, rule: bool, run_key: bool) -> f32 {
        let mut sim = demo();
        sim.analog_walk = rule;
        let z0 = sim.players[0].player.pos[2];
        run(&mut sim, &Input { forward: true, run: run_key, stick, ..Input::default() }, 0.5);
        sim.players[0].player.pos[2] - z0
    }

    #[test]
    fn a_light_push_creeps_a_half_push_walks_slower_and_a_full_push_walks() {
        let full = walked_with(0, true, false);
        assert!((full - 150.0).abs() < 8.0, "a walk of {full}");
        let (creep, half, max) = (walked_with(3, true, false), walked_with(8, true, false), walked_with(movement::STICK_STEPS, true, false));
        assert!((max - full).abs() < 0.01, "a full push is the walk: {max} against {full}");
        assert!(creep < half && half < max, "{creep} {half} {max}");
        assert!((creep / full - 3.0 / 15.0).abs() < 0.02 && (half / full - 8.0 / 15.0).abs() < 0.02, "{creep} {half} of {full}");
    }

    #[test]
    fn without_the_rule_any_push_walks_at_full_speed() {
        let full = walked_with(0, false, false);
        for stick in [1, 3, 8, 15] {
            assert_eq!(walked_with(stick, false, false), full, "push {stick}");
        }
    }

    #[test]
    fn a_run_is_not_slowed_by_the_push() {
        let ran = walked_with(0, true, true);
        assert!(ran > 200.0, "{ran}");
        assert_eq!(walked_with(2, true, true), ran);
        assert_eq!(walked_with(2, false, true), ran);
    }

    #[test]
    fn a_creep_keeps_the_footsteps_of_a_walk() {
        let mut sim = demo();
        sim.analog_walk = true;
        run(&mut sim, &Input { forward: true, stick: 3, ..Input::default() }, 0.3);
        let p = &sim.players[0];
        assert!(p.moved_speed < 150.0, "slow: {}", p.moved_speed);
        assert_eq!(crate::stp::Pace::of_speed(p.moved_speed / p.walk_share, false), crate::stp::Pace::Walk);
    }

    /// A demo sim with a 90-high ledge across the player's way, who has walked up to it
    fn at_a_ledge() -> Sim {
        let mut sim = demo();
        // The climb is an addition, off unless turned on
        sim.climb = true;
        sim.world.add_ledge(-250.0, 90.0, 200.0, 200.0);
        run(&mut sim, &Input { forward: true, ..holding() }, 1.0);
        let p = &sim.players[0];
        assert!(p.player.pos[2] > -290.0 && p.player.pos[2] < -250.0 && p.player.pos[1] == 0.0, "{:?}", p.player.pos);
        sim
    }

    #[test]
    fn the_use_key_with_no_door_in_reach_climbs_onto_a_ledge_ahead() {
        let mut sim = at_a_ledge();
        let feet = sim.players[0].player.pos;
        // Walking on gets nowhere
        run(&mut sim, &Input { forward: true, ..holding() }, 1.0);
        assert!(sim.players[0].player.pos[1] == 0.0);
        // Pressing use pulls the player up over about 0.6 s, and they cannot shoot meanwhile
        sim.tick(&[Input { use_key: true, ..holding() }], TICK);
        assert!(sim.players[0].climbing.is_some());
        let ammo = sim.players[0].ammo;
        run(&mut sim, &Input { fire: true, ..holding() }, 0.3);
        assert!(sim.players[0].player.pos[1] > 10.0 && sim.players[0].player.pos[1] < 90.0, "{:?}", sim.players[0].player.pos);
        assert_eq!(sim.players[0].ammo, ammo);
        run(&mut sim, &holding(), 0.5);
        let p = &sim.players[0];
        assert!(p.climbing.is_none() && p.player.on_ground, "{:?}", p.player);
        assert!((p.player.pos[1] - 90.0).abs() < 0.01 && p.player.pos[2] > -250.0 && p.player.pos[2] - feet[2] < 120.0, "{:?}", p.player.pos);
    }

    #[test]
    fn the_climb_can_be_switched_off() {
        let mut sim = at_a_ledge();
        sim.climb = false;
        run(&mut sim, &Input { use_key: true, ..holding() }, 1.0);
        assert!(sim.players[0].climbing.is_none() && sim.players[0].player.pos[1] == 0.0);
    }

    /// A demo sim with a ledge `height` high across the player's way at z -250, who has walked up
    /// to it, with the original's ledge climb (`ledge_climb`) on and every motion a fixed travel
    /// (76 frames, 1.07 forward and 1.157 up a frame, as tmcl_9's) so that no game data is needed
    fn at_an_original_ledge(height: f32) -> Sim {
        crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
        let mut sim = demo();
        sim.ledge_climb = true;
        sim.ledge_measure = true;
        sim.world.add_ledge(-250.0, height, 200.0, 200.0);
        if height < crate::ledge::LEAST {
            // Under a step the body would walk over it: stand at its foot instead
            sim.players[0].player.pos = [0.0, 0.0, -300.0];
            sim.tick(&[holding()], TICK);
            assert!(sim.players[0].player.on_ground && sim.players[0].player.pos[2] < -250.0, "{:?}", sim.players[0].player.pos);
            return sim;
        }
        run(&mut sim, &Input { forward: true, ..holding() }, 1.0);
        assert!(sim.players[0].player.pos[1] == 0.0 && sim.players[0].player.pos[2] < -250.0, "a ledge {height} high: {:?}", sim.players[0].player.pos);
        sim
    }

    #[test]
    fn the_use_key_with_nothing_to_work_climbs_the_originals_way_and_locks_the_input_till_the_motion_ends() {
        let mut sim = at_an_original_ledge(90.0);
        let feet = sim.players[0].player.pos;
        // Walking on gets nowhere
        run(&mut sim, &Input { forward: true, ..holding() }, 0.5);
        assert!(sim.players[0].player.pos[1] == 0.0);
        sim.tick(&[Input { use_key: true, ..holding() }], TICK);
        let c = sim.players[0].climbing.expect("a climb");
        let ledge = c.ledge.expect("the original's climb");
        assert_eq!(ledge.band, crate::ledge::Band::Tmcl9);
        // Crouching, firing and pressing use again do nothing till it ends (71 frames at 33.3 a
        // second: 2.13 s)
        let ammo = sim.players[0].ammo;
        let held = Input { fire: true, crouch: true, use_key: true, ..holding() };
        run(&mut sim, &held, 1.0);
        let p = &sim.players[0];
        assert!(p.climbing.is_some() && !p.player.crouched && p.ammo == ammo, "{:?}", p.player);
        assert!(p.player.pos[1] > 20.0 && p.player.pos[1] < 90.0, "{:?}", p.player.pos);
        // The climb falls short of the ledge's top (tmcl_9 ends 25 to 38 under it), and the normal
        // mover steps the body up onto the floor
        run(&mut sim, &holding(), 1.3);
        let p = &sim.players[0];
        assert!(p.climbing.is_none() && p.player.on_ground, "{:?}", p.player);
        assert!((p.player.pos[1] - 90.0).abs() < 0.01 && p.player.pos[2] > -250.0 && p.player.pos[2] - feet[2] < 120.0, "{:?}", p.player.pos);
    }

    #[test]
    fn a_ledge_at_the_end_of_a_band_starts_nothing_and_inside_one_starts_its_motion() {
        // The heights are of the floor over the feet; the ledge is measured from 10 below them
        use crate::ledge::Band;
        for (height, band) in [(50.0, None), (51.0, Some(Band::SuKnee)), (64.0, Some(Band::SuKnee)), (65.0, Some(Band::Tmcl9)), (109.0, Some(Band::Tmcl9)), (110.0, Some(Band::ClamLow)), (144.0, Some(Band::ClamLow)), (145.0, Some(Band::Tmcl15)), (159.0, Some(Band::Tmcl15)), (160.0, Some(Band::ClamHi)), (164.0, Some(Band::ClamHi)), (165.0, None)] {
            let mut sim = at_an_original_ledge(height);
            sim.tick(&[Input { use_key: true, ..holding() }], TICK);
            assert_eq!(sim.players[0].climbing.and_then(|c| c.ledge).map(|l| l.band), band, "a ledge {height} high");
        }
    }

    #[test]
    fn a_ledge_is_measured_from_the_feet_before_version_58() {
        // 50 over the feet: 60 from the point 10 below (nothing), 50 from the feet (nothing)
        // 70 over the feet: 80 from the point (tmcl_9), 70 from the feet (su_knee)
        let mut old = at_an_original_ledge(70.0);
        old.ledge_measure = false;
        old.tick(&[Input { use_key: true, ..holding() }], TICK);
        assert_eq!(old.players[0].climbing.and_then(|c| c.ledge).map(|l| l.band), Some(crate::ledge::Band::SuKnee));
        let mut new = at_an_original_ledge(70.0);
        new.tick(&[Input { use_key: true, ..holding() }], TICK);
        assert_eq!(new.players[0].climbing.and_then(|c| c.ledge).map(|l| l.band), Some(crate::ledge::Band::Tmcl9));
        // The lift goes by the same h: 80 over the point
        let ledge = new.players[0].climbing.and_then(|c| c.ledge).unwrap();
        assert!((ledge.lift + crate::ledge::LIFT_PER_N * ledge.band.n() - 80.0).abs() < 0.01, "{ledge:?}");
    }

    #[test]
    fn a_crouched_body_can_climb_and_one_in_the_air_cannot() {
        let mut sim = at_an_original_ledge(90.0);
        sim.players[0].player.crouched = true;
        sim.tick(&[Input { use_key: true, crouch: true, ..holding() }], TICK);
        assert!(sim.players[0].climbing.is_some(), "a crouched body climbs");
        let mut air = at_an_original_ledge(90.0);
        air.players[0].player.on_ground = false;
        air.tick(&[Input { use_key: true, ..holding() }], TICK);
        assert!(air.players[0].climbing.is_none(), "a body in the air does not");
    }

    #[test]
    fn a_door_in_reach_takes_the_press_before_the_ledge_and_without_the_rule_nothing_climbs() {
        let mut sim = at_an_original_ledge(90.0);
        sim.doors.push(demo_door([0.0, 0.0, -200.0]));
        sim.door_states.push(DoorState::default());
        let shut = sim.door_states[0].opening;
        sim.tick(&[Input { use_key: true, ..holding() }], TICK);
        assert!(sim.players[0].climbing.is_none(), "climbed with a door in reach");
        assert_ne!(sim.door_states[0].opening, shut, "the door did not move");
        // With no door: the same press climbs; with the rule off (before version 52) it does not
        let mut alone = at_an_original_ledge(90.0);
        alone.ledge_climb = false;
        alone.tick(&[Input { use_key: true, ..holding() }], TICK);
        assert!(alone.players[0].climbing.is_none());
    }

    #[test]
    fn a_wall_across_the_way_to_the_ledge_stops_the_original_climb_from_starting() {
        let mut sim = at_an_original_ledge(90.0);
        // A wall as high as the head between the feet and the spot ahead
        let z = sim.players[0].player.pos[2];
        sim.world.add_wall(z + 40.0, 400.0, 200.0);
        sim.tick(&[Input { use_key: true, ..holding() }], TICK);
        assert!(sim.players[0].climbing.is_none());
    }

    /// Looking along the owner's mark at the lip (yaw -90.7, which is along +x)
    fn facing_the_lip() -> Input {
        let mut input = holding();
        input.set_look(-90.7, 0.0);
        input
    }

    /// The training level's obstacle course, with a player at the foot of its 157.5-high concrete
    /// lip, facing it; None without the game's data
    fn at_the_obstacle_lip() -> Option<Sim> {
        if !std::path::Path::new("data/mission").is_dir() || !std::path::Path::new("data/motion").is_dir() {
            eprintln!("skipping: no game data");
            return None;
        }
        let file = crate::mission::named("m00_fm_obstacle_course", crate::mission::Difficulty::Medium)?;
        let level = Rc::new(crate::map::read(&crate::mission::map_of(&file)?).ok()?);
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.ledge_climb = true;
        sim.ledge_measure = true;
        sim.add_player([32987.0, 32769.0, 32706.9]);
        sim.tick(&[facing_the_lip()], TICK);
        Some(sim)
    }

    #[test]
    fn on_the_obstacle_course_the_use_key_climbs_the_lip_the_owner_marked() {
        let Some(mut sim) = at_the_obstacle_lip() else { return };
        let feet = sim.players[0].player.pos;
        assert!((feet[1] - 32769.0).abs() < 1.0, "the feet stand at {feet:?}");
        let press = Input { use_key: true, ..facing_the_lip() };
        sim.tick(&[press], TICK);
        let c = sim.players[0].climbing.expect("the lip is climbed");
        let ledge = c.ledge.expect("the original's climb");
        // The lip's top is 157.5 over the feet, 167.5 over the point 10 below them: the 155 to 170 band
        assert_eq!(ledge.band, crate::ledge::Band::Tmcl15);
        // (the floor 72.5 ahead is a little over the lip's mark of 32926.5: its top is not quite level)
        let h = ledge.lift + crate::ledge::LIFT_PER_N * ledge.band.n();
        assert!((h - 167.5).abs() < 1.0, "{ledge:?}");
        run(&mut sim, &facing_the_lip(), 5.0);
        let p = &sim.players[0];
        assert!(p.climbing.is_none() && p.player.on_ground, "{:?}", p.player);
        assert!((p.player.pos[1] - 32926.5).abs() < 1.0 && p.player.pos[0] > 33017.0, "{:?}", p.player.pos);
    }

    /// A demo sim with a 300-high roof 200 deep behind a wall across the way at z -250, and a
    /// ladder up the wall (its line along the top at z -250, the roof on the +z side), the
    /// player in front of its foot facing it
    fn at_a_ladder() -> Sim {
        let mut sim = demo();
        sim.world.add_ledge(-250.0, 300.0, 200.0, 200.0);
        let l = Ladder::resolve("shermantransition01_2.5ladder", [31.0, 300.0, -250.0], [-31.0, 300.0, -250.0], |x, z, y| sim.world.ground_at(x, z, y)).expect("the ladder is found");
        sim.ladders.push(l);
        sim.players[0].player.pos = [0.0, 0.0, -340.0];
        sim.tick(&[holding()], TICK);
        sim
    }

    fn press_use(sim: &mut Sim, slot: usize) {
        let mut inputs = vec![holding(); sim.players.len()];
        inputs[slot].use_key = true;
        sim.tick(&inputs, TICK);
    }

    #[test]
    fn use_at_the_foot_of_a_ladder_climbs_it_at_the_originals_pace_and_steps_off_onto_the_roof() {
        let mut sim = at_a_ladder();
        press_use(&mut sim, 0);
        assert!(sim.players[0].ladder.is_some());
        // Onto it takes half a second, then forward climbs at the pace of the climb motion
        run(&mut sim, &holding(), 0.6);
        let y0 = sim.players[0].player.pos[1];
        run(&mut sim, &Input { forward: true, ..holding() }, 2.0);
        let (p, y1) = (&sim.players[0], sim.players[0].player.pos[1]);
        assert!(p.ladder.is_some() && (y1 - y0 - 2.0 * ladder::SPEED).abs() < 2.0, "went {} in 2 s, on {:?}", y1 - y0, p.ladder);
        // It hangs on the ladder's face, 24 off the line, and cannot be moved off it sideways
        assert!((p.player.pos[2] - (-250.0 - ladder::STAND)).abs() < 0.01 && p.player.pos[0].abs() < 12.0, "{:?}", p.player.pos);
        run(&mut sim, &Input { forward: true, left: true, ..holding() }, 1.0);
        assert!(sim.players[0].player.pos[0].abs() < 12.0);
        // On to the top: it steps off onto the roof
        let up = Input { forward: true, ..holding() };
        let mut ticks = 0;
        while sim.players[0].ladder.is_some() && ticks < 600 {
            sim.tick(&[up], TICK);
            ticks += 1;
        }
        // 300 up at the climb pace, less the three seconds gone, and the step off
        let left = ticks as f32 * TICK;
        assert!((left - (300.0 / ladder::SPEED - 3.0 + ladder::DISMOUNT_SECONDS)).abs() < 0.3, "{left} s left");
        let p = &sim.players[0];
        assert!(p.ladder.is_none() && p.player.on_ground, "{:?}", p.ladder);
        assert!((p.player.pos[1] - 300.0).abs() < 0.5 && p.player.pos[2] > -250.0, "{:?}", p.player.pos);
        // Walking on goes along the roof
        run(&mut sim, &Input { forward: true, ..holding() }, 0.2);
        assert!(sim.players[0].player.pos[2] > -200.0 && sim.players[0].player.pos[1] == 300.0, "{:?}", sim.players[0].player.pos);
    }

    /// How far a player on a ladder climbs in `secs` holding up, with the rule and the run key
    /// as given
    fn climbed_in(secs: f32, rule: bool, run_key: bool) -> f32 {
        let mut sim = at_a_ladder();
        sim.ladder_run = rule;
        press_use(&mut sim, 0);
        run(&mut sim, &Input { run: run_key, ..holding() }, 0.6);
        let y0 = sim.players[0].player.pos[1];
        run(&mut sim, &Input { forward: true, run: run_key, ..holding() }, secs);
        assert!(sim.players[0].ladder.is_some(), "still on it");
        sim.players[0].player.pos[1] - y0
    }

    #[test]
    fn holding_run_climbs_a_ladder_in_six_tenths_of_the_time() {
        let walk = climbed_in(2.0, true, false);
        let ran = climbed_in(2.0, true, true);
        assert!((walk - 2.0 * ladder::SPEED).abs() < 2.0, "walked {walk}");
        assert!((ran - 2.0 * ladder::SPEED / 0.6).abs() < 2.0, "ran {ran}");
        // The same height takes 0.6 of the time
        assert!((climbed_in(1.2, true, true) - walk).abs() < 2.0, "{}", climbed_in(1.2, true, true));
        // Under a recording from before the rule, run changes nothing
        assert!((climbed_in(2.0, false, true) - walk).abs() < 0.5);
    }

    #[test]
    fn a_client_predicts_the_servers_run_climb() {
        let setup = crate::net::lab::demo_setup();
        let climb = |mut sim: Sim| {
            sim.world.add_ledge(-250.0, 300.0, 200.0, 200.0);
            let l = Ladder::resolve("shermantransition01_2.5ladder", [31.0, 300.0, -250.0], [-31.0, 300.0, -250.0], |x, z, y| sim.world.ground_at(x, z, y)).expect("the ladder is found");
            sim.ladders.push(l);
            sim.add_player([0.0, 0.0, -340.0]);
            sim.tick(&[holding()], TICK);
            press_use(&mut sim, 0);
            run(&mut sim, &holding(), 0.6);
            let y0 = sim.players[0].player.pos[1];
            run(&mut sim, &Input { forward: true, ..holding() }, 2.0);
            sim.players[0].player.pos[1] - y0
        };
        let (server, client) = (climb(crate::net::setup::build_sim(&setup).unwrap()), climb(crate::net::setup::build_sim(&setup).unwrap()));
        assert_eq!(server, client);
        assert!((server - 2.0 * ladder::SPEED / 0.6).abs() < 2.0, "went {server}");
    }

    #[test]
    fn the_climbing_animation_runs_as_fast_as_the_climb() {
        let frame = |run_key: bool| ladder::climb_frame(climbed_in(1.0, true, run_key), true, 10_000.0);
        assert!((frame(true) / frame(false) - 1.0 / 0.6).abs() < 0.02, "{} against {}", frame(true), frame(false));
    }

    #[test]
    fn use_at_the_top_mounts_facing_down_and_back_climbs_down_to_the_ground() {
        let mut sim = at_a_ladder();
        sim.players[0].player.pos = [0.0, 300.0, -150.0];
        let mut face = holding();
        face.set_look(180.0, 0.0);
        run(&mut sim, &face, 0.1);
        let mut press = face;
        press.use_key = true;
        sim.tick(&[press], TICK);
        assert!(sim.players[0].ladder.is_some());
        run(&mut sim, &face, 0.6);
        // Below the lip, on the ladder
        assert!((sim.players[0].player.pos[1] - (300.0 - ladder::TOP_ENTRY)).abs() < 0.5, "{:?}", sim.players[0].player.pos);
        let mut ticks = 0;
        while sim.players[0].ladder.is_some() && ticks < 900 {
            sim.tick(&[Input { back: true, ..face }], TICK);
            ticks += 1;
        }
        let p = &sim.players[0];
        assert!(p.ladder.is_none() && (p.player.pos[1]).abs() < 0.5 && p.player.pos[2] < -280.0, "{:?} {:?}", p.player.pos, p.ladder);
    }

    #[test]
    fn on_a_ladder_the_player_can_look_round_but_not_fire_throw_crouch_or_peek() {
        let mut sim = at_a_ladder();
        press_use(&mut sim, 0);
        run(&mut sim, &holding(), 0.6);
        let ammo = sim.players[0].ammo;
        let mut busy = Input { forward: true, fire: true, crouch: true, peek_left: true, ..holding() };
        busy.set_look(90.0, 10.0);
        run(&mut sim, &busy, 1.0);
        let p = &sim.players[0];
        assert_eq!(p.ammo, ammo, "no rounds fired");
        assert!(!p.player.crouched && p.peek.is_none());
        assert_eq!(p.look.0, quantize(90.0), "looking round");
        // Pressing a grenade and then the trigger throws nothing
        sim.tick(&[Input { grenade: true, ..busy }], TICK);
        let grenades = sim.players[0].grenades_left;
        run(&mut sim, &busy, 1.0);
        assert!(sim.players[0].throw.is_none() && sim.players[0].grenades_left == grenades);
    }

    /// The yaw (degrees) that faces a ladder from its foot, and the standing place there
    fn facing_the_foot(l: &Ladder) -> (f32, V3) {
        ((l.out[0].atan2(-l.out[1])).to_degrees(), l.exit(End::Bottom, 0.0))
    }

    /// cl01 with a player at the foot of its ground ladder, facing it, and the ladder's index; or
    /// None without the game data
    fn cl01_at_the_foot() -> Option<(Sim, usize)> {
        let path = std::path::Path::new("data/map/cl01/cl01.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let level = Rc::new(crate::map::read(path).expect("cl01 loads"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        let index = sim.ladders.iter().position(|l| l.name.ends_with("_2.5ladder")).expect("cl01's ground ladder");
        let (yaw, foot) = facing_the_foot(&sim.ladders[index]);
        let floor = sim.world.ground_at(foot[0], foot[2], foot[1] + 61.0).expect("floor at the foot");
        sim.add_player([foot[0], floor, foot[2]]);
        let mut face = holding();
        face.set_look(yaw, 0.0);
        for _ in 0..30 {
            sim.tick(&[face], TICK);
        }
        Some((sim, index))
    }

    #[test]
    fn on_cl01_the_player_climbs_the_ladder_up_the_main_building_and_back_down() {
        let Some((mut sim, index)) = cl01_at_the_foot() else { return };
        let (yaw, _) = facing_the_foot(&sim.ladders[index]);
        let (top, bottom) = (sim.ladders[index].top, sim.ladders[index].bottom);
        assert_eq!(sim.ladder_target(0).map(|t| (t.0, t.1)), Some((index, End::Bottom)), "{:?}", sim.players[0].player);
        let mut face = holding();
        face.set_look(yaw, 0.0);
        let mut press = face;
        press.use_key = true;
        sim.tick(&[press], TICK);
        assert!(sim.players[0].ladder.is_some());
        // Up to the roof of the second floor, a little under 14 seconds at the climb pace
        let up = Input { forward: true, ..face };
        let mut seconds = 0.0;
        while sim.players[0].ladder.is_some() && seconds < 25.0 {
            sim.tick(&[up], TICK);
            seconds += TICK;
        }
        let expect = (top - bottom) / ladder::SPEED;
        assert!((seconds - expect).abs() < 2.0, "{seconds} s up, expected {expect}");
        let on_roof = sim.players[0].player.pos;
        assert!((on_roof[1] - top).abs() < 5.0 && sim.players[0].player.on_ground, "{on_roof:?}");
        // Stand and press use facing the drop: back down
        let mut turned = holding();
        turned.set_look(yaw + 180.0, 0.0);
        run(&mut sim, &turned, 0.3);
        let mut press = turned;
        press.use_key = true;
        sim.tick(&[press], TICK);
        assert!(sim.players[0].ladder.is_some(), "mounting from the top at {:?}", sim.players[0].player);
        let down = Input { back: true, ..turned };
        let mut seconds = 0.0;
        while sim.players[0].ladder.is_some() && seconds < 25.0 {
            sim.tick(&[down], TICK);
            seconds += TICK;
        }
        let p = &sim.players[0];
        assert!(p.ladder.is_none() && (p.player.pos[1] - bottom).abs() < 5.0, "{:?}", p.player);
    }

    #[test]
    fn use_lets_go_only_at_the_ends_and_a_second_player_cannot_share_the_ladder() {
        let mut sim = at_a_ladder();
        press_use(&mut sim, 0);
        run(&mut sim, &holding(), 0.6);
        run(&mut sim, &Input { forward: true, ..holding() }, 1.0);
        // Half way up, use does nothing
        press_use(&mut sim, 0);
        assert!(sim.players[0].ladder.is_some());
        // Another player at the foot cannot get on while the first is on
        let other = sim.add_player([0.0, 0.0, -340.0]).unwrap();
        sim.tick(&vec![holding(); 2], TICK);
        press_use(&mut sim, other);
        assert!(sim.players[other].ladder.is_none(), "shared a ladder");
        assert_eq!(sim.players[other].message.0, "LADDER IN USE");
        let mut sim = at_a_ladder();
        press_use(&mut sim, 0);
        run(&mut sim, &holding(), 0.6);
        assert!(matches!(sim.players[0].ladder.map(|l| l.phase), Some(Phase::On { y }) if y == 0.0));
        press_use(&mut sim, 0);
        assert!(matches!(sim.players[0].ladder.map(|l| l.phase), Some(Phase::Off { end: End::Bottom, .. })));
        run(&mut sim, &holding(), 0.7);
        assert!(sim.players[0].ladder.is_none() && sim.players[0].player.pos[2] < -280.0, "{:?}", sim.players[0].player.pos);
    }

    /// As `at_a_ladder`, with the ladder a wall strip (the file's flag) 600 long along the wall,
    /// from the floor to 420, its foot side -z; the rule of `Sim::ladder_walls` on. The player
    /// stands 40 from it, at x
    fn at_a_wall_ladder(x: f32) -> Sim {
        let mut sim = demo();
        sim.world.add_ledge(-250.0, 300.0, 200.0, 200.0);
        let wall = crate::sht::Wall { flags: 0x5001, bottom: 0.0, top: 420.0, from: [-300.0, -250.0], to: [300.0, -250.0], normal: [0.0, -1.0] };
        let l = Ladder::from_wall("wall", &wall, sim.world.params().height, ladder::StripMotions::fallback(), true, |x, z, y| sim.world.ground_at(x, z, y)).expect("the ladder");
        sim.ladders = vec![l.clone()];
        sim.line_ladders = Vec::new();
        sim.strip_ladders = Some(vec![l]);
        sim.set_ladder_walls(true);
        sim.players[0].player.pos = [x, 0.0, -290.0];
        sim.tick(&[holding()], TICK);
        sim
    }

    #[test]
    fn a_wall_ladder_is_climbed_to_127_under_its_top_and_stepped_off_onto_the_roof_behind_it() {
        let mut sim = at_a_wall_ladder(0.0);
        // Facing away, 40 from the strip: use mounts it
        press_use(&mut sim, 0);
        assert!(sim.players[0].ladder.is_some());
        run(&mut sim, &holding(), 0.6);
        // It hangs 22.5 off the strip's face
        assert!((sim.players[0].player.pos[2] - (-250.0 - ladder::WALL_STAND)).abs() < 0.01, "{:?}", sim.players[0].player.pos);
        let up = Input { forward: true, ..holding() };
        let mut off_at = None;
        for _ in 0..1200 {
            sim.tick(&[up], TICK);
            if off_at.is_none() && matches!(sim.players[0].ladder.map(|l| l.phase), Some(Phase::Off { .. })) {
                off_at = Some(sim.players[0].player.pos[1]);
            }
            if sim.players[0].ladder.is_none() {
                break;
            }
        }
        // The feet were 127 under the strip's top (420) when it stepped off, give or take a tick's climb
        let off_at = off_at.expect("it stepped off");
        assert!((off_at - (420.0 - ladder::WALL_CLIMB_END)).abs() < 2.0, "{off_at}");
        let p = &sim.players[0];
        assert!(p.ladder.is_none() && p.player.on_ground, "{:?}", p.ladder);
        // On the roof, 38 behind the strip
        assert!((p.player.pos[1] - 300.0).abs() < 0.5 && (p.player.pos[2] - (-250.0 + sim.ladders[0].strip.unwrap().landing)).abs() < 1.0, "{:?}", p.player.pos);
    }

    #[test]
    fn a_wide_wall_ladder_is_mounted_where_the_body_is_and_several_climb_it_at_once() {
        let mut sim = at_a_wall_ladder(180.0);
        press_use(&mut sim, 0);
        run(&mut sim, &holding(), 0.6);
        assert!((sim.players[0].player.pos[0] - 180.0).abs() < 0.01, "{:?}", sim.players[0].player.pos);
        // Another body at the foot beside it gets on at once, at its own place (kept a radius from the end)
        let other = sim.add_player([299.0, 0.0, -290.0]).unwrap();
        sim.tick(&vec![holding(); 2], TICK);
        assert!(sim.ladder_busy(0, other), "a team's follower would wait; a use press does not");
        press_use(&mut sim, other);
        assert!(sim.players[other].ladder.is_some(), "no room on a strip");
        run(&mut sim, &holding(), 0.6);
        assert!(sim.players[0].ladder.is_some() && sim.players[other].ladder.is_some());
        assert!((sim.players[other].player.pos[0] - (300.0 - ladder::WALL_RADIUS)).abs() < 0.01, "{:?}", sim.players[other].player.pos);
        // Each is on the strip's own face, side by side
        assert!((sim.players[other].player.pos[2] - (-250.0 - ladder::WALL_STAND)).abs() < 0.01);
    }

    #[test]
    fn from_the_top_of_a_wall_ladder_it_is_climbed_down_until_the_feet_are_under_40_over_the_floor() {
        let mut sim = at_a_wall_ladder(0.0);
        // On the roof, 200 in from the strip's face, which tops out under the head
        sim.players[0].player.pos = [0.0, 300.0, -230.0];
        sim.tick(&[holding()], TICK);
        assert_eq!(sim.ladder_target(0).map(|t| t.1), Some(End::Top), "{:?}", sim.players[0].player);
        press_use(&mut sim, 0);
        assert!(sim.players[0].ladder.is_some());
        run(&mut sim, &holding(), 0.6);
        // It was put over the strip's top and hangs on the face
        assert!((sim.players[0].player.pos[2] - (-250.0 - ladder::WALL_STAND)).abs() < 0.01, "{:?}", sim.players[0].player.pos);
        // And it is no higher than the roof it stood on: from the top the body goes down, never up
        assert!(sim.players[0].player.pos[1] <= 300.0 + 0.01, "the body rose to {}", sim.players[0].player.pos[1]);
        let down = Input { back: true, ..holding() };
        let mut off_at = None;
        for _ in 0..1200 {
            sim.tick(&[down], TICK);
            if off_at.is_none() && matches!(sim.players[0].ladder.map(|l| l.phase), Some(Phase::Off { end: End::Bottom, .. })) {
                off_at = Some(sim.players[0].player.pos[1]);
            }
            if sim.players[0].ladder.is_none() {
                break;
            }
        }
        let off_at = off_at.expect("it stepped off at the foot");
        assert!((off_at - ladder::WALL_FOOT_END).abs() < 2.0, "{off_at}");
        assert!(sim.players[0].ladder.is_none() && sim.players[0].player.pos[1].abs() < 0.5, "{:?}", sim.players[0].player);
    }

    #[test]
    fn with_the_rule_off_every_ladder_is_the_transition_lines_one_at_a_time() {
        let mut sim = demo();
        sim.world.add_ledge(-250.0, 300.0, 200.0, 200.0);
        let line = Ladder::resolve("shermantransition01_2.5ladder", [31.0, 300.0, -250.0], [-31.0, 300.0, -250.0], |x, z, y| sim.world.ground_at(x, z, y)).unwrap();
        let wall = crate::sht::Wall { flags: 1, bottom: 0.0, top: 420.0, from: [-300.0, -250.0], to: [300.0, -250.0], normal: [0.0, -1.0] };
        let strip = Ladder::from_wall("wall", &wall, 180.0, ladder::StripMotions::fallback(), true, |x, z, y| sim.world.ground_at(x, z, y)).unwrap();
        sim.ladders = vec![line.clone()];
        sim.line_ladders = vec![line.clone()];
        sim.strip_ladders = Some(vec![strip]);
        // Off (as every game was), the strips are ignored; on, they replace the lines; off again, back
        sim.set_ladder_walls(false);
        assert!(sim.ladders.len() == 1 && sim.ladders[0].strip.is_none());
        sim.set_ladder_walls(true);
        assert!(sim.ladders.len() == 1 && sim.ladders[0].strip.is_some());
        sim.set_ladder_walls(false);
        assert!(sim.ladders[0].strip.is_none() && sim.ladders[0].name == line.name);
        // A level with no strip file keeps its lines under the rule
        sim.strip_ladders = None;
        sim.set_ladder_walls(true);
        assert!(sim.ladders[0].strip.is_none());
    }

    /// cl01 with the rule on and its `.sht` read, or None without the game data
    fn cl01_walled() -> Option<Sim> {
        let path = std::path::Path::new("data/map/cl01/cl01.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let level = Rc::new(crate::map::read(path).expect("cl01 loads"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        assert_eq!(sim.ladders.len(), 2, "the older rule finds two");
        sim.load_ladder_walls(path);
        sim.set_ladder_walls(true);
        Some(sim)
    }

    // The level's file is kept with its wall strips read: its 303 cover points, and its floor
    // triangles with their planes, so a point's area is found
    #[test]
    fn the_sim_keeps_the_levels_cover_points_and_floor_planes() {
        let Some(sim) = cl01_walled() else { return };
        let sht = sim.sht.as_ref().expect("cl01's .sht");
        assert_eq!(sht.rooms.iter().flat_map(|r| &r.areas).map(|a| a.cover.len()).sum::<usize>(), 303);
        assert!(sht.rooms.iter().flat_map(|r| &r.floor_tris).all(|t| t.plane.is_some()));
        let point = sht.rooms[2].areas[0].cover[0].at;
        assert_eq!(sht.area_of(point), Some((2, 0)));
    }

    #[test]
    fn on_cl01_the_trellis_at_the_back_door_is_a_ladder_the_player_climbs_up_to_the_roof_and_down() {
        let Some(mut sim) = cl01_walled() else { return };
        // Five strips: the trellis and the two sets of rungs, which the older rule found two of
        assert_eq!(sim.ladders.len(), 5, "{:?}", sim.ladders.iter().map(|l| (&l.name, l.width)).collect::<Vec<_>>());
        let index = sim.ladders.iter().position(|l| l.width > 500.0).expect("the trellis");
        let l = sim.ladders[index].clone();
        assert!((l.width - 526.3).abs() < 0.5 && (l.mid[0] - 25911.5).abs() < 1.0, "{l:?}");
        // At its foot, 40 out, a little along: the floor the plan's Blue team starts up from
        let foot = [25780.0, l.bottom, 34598.6 + 40.0];
        let floor = sim.world.ground_at(foot[0], foot[2], foot[1] + 61.0).expect("floor at the foot");
        sim.add_player([foot[0], floor, foot[2]]);
        sim.tick(&[holding()], TICK);
        assert_eq!(sim.ladder_target(0).map(|t| (t.0, t.1)), Some((index, End::Bottom)), "{:?}", sim.players[0].player);
        press_use(&mut sim, 0);
        assert!(sim.players[0].ladder.is_some());
        let up = Input { forward: true, ..holding() };
        let mut seconds = 0.0;
        while sim.players[0].ladder.is_some() && seconds < 30.0 {
            sim.tick(&[up], TICK);
            seconds += TICK;
        }
        let p = &sim.players[0];
        assert!(p.ladder.is_none() && p.player.on_ground, "{seconds} s: {:?}", p.player);
        // The climb is where it mounted along the wall, to the floor over the lip
        assert!((p.player.pos[0] - 25780.0).abs() < 1.0 && (p.player.pos[1] - l.top_floor).abs() < 1.0, "{:?} against {l:?}", p.player.pos);
        assert!(p.player.pos[2] < 34598.6, "behind the wall: {:?}", p.player.pos);
        // And back down from the top
        sim.tick(&[holding()], TICK);
        assert_eq!(sim.ladder_target(0).map(|t| (t.0, t.1)), Some((index, End::Top)), "{:?}", sim.players[0].player);
        press_use(&mut sim, 0);
        assert!(sim.players[0].ladder.is_some());
        let down = Input { back: true, ..holding() };
        let mut seconds = 0.0;
        while sim.players[0].ladder.is_some() && seconds < 30.0 {
            sim.tick(&[down], TICK);
            seconds += TICK;
        }
        let p = &sim.players[0];
        assert!(p.ladder.is_none() && (p.player.pos[1] - floor).abs() < 3.0, "{seconds} s: {:?}", p.player);
    }

    /// Where a press of use from `feet`, looking at `at` (a point), would find a door and a ladder
    fn what_a_press_finds(sim: &mut Sim, feet: V3, at: V3) -> (Option<usize>, Option<(usize, End, f32)>) {
        sim.players[0].player.pos = feet;
        let eye = sim.eye(0);
        let (dx, dz) = (at[0] - feet[0], at[2] - feet[2]);
        let yaw = (-dx).atan2(dz).to_degrees();
        let pitch = (-(at[1] - eye[1])).atan2((dx * dx + dz * dz).sqrt()).to_degrees();
        let mut input = holding();
        input.set_look(yaw, pitch);
        sim.tick(&[input], TICK);
        let (y, p) = sim.players[0].look;
        let f = forward(dequantize(y), dequantize(p));
        (door_target(sim.eye(0), [f[0], f[1], -f[2]], &sim.doors, &sim.door_states), sim.ladder_target(0))
    }

    #[test]
    fn at_cl01s_back_door_beside_the_trellis_a_use_press_opens_the_door_and_nobody_mounts() {
        let Some(mut sim) = cl01_walled() else { return };
        let index = sim.ladders.iter().position(|l| l.width > 500.0).expect("the trellis");
        let l = sim.ladders[index].clone();
        let near: Vec<(usize, V3, String)> = sim.doors.iter().enumerate().map(|(i, d)| (i, d.center(0.0), d.name.clone()))
            .filter(|(_, c, _)| ((c[0] - l.mid[0]).powi(2) + (c[2] - l.mid[2]).powi(2)).sqrt() < 700.0).collect();
        eprintln!("doors near the trellis ({:.0}, {:.0}): {near:?}", l.mid[0], l.mid[2]);
        assert!(!near.is_empty(), "no door near the trellis");
        sim.add_player([l.mid[0], l.bottom, l.mid[2] + 80.0]);
        // Every place along the trellis within a press's reach of it, looking at each door: where the
        // press finds both a door and the trellis
        let mut both = Vec::new();
        for dx in (-250..=250).step_by(25) {
            for off in [15.0f32, 30.0, 45.0] {
                let x = l.mid[0] + dx as f32;
                let z = l.mid[2] + off * l.out[1];
                let Some(floor) = sim.world.ground_at(x, z, l.bottom + 61.0) else { continue };
                for (i, c, _) in &near {
                    let (door, ladder) = what_a_press_finds(&mut sim, [x, floor, z], *c);
                    if door == Some(*i) && ladder.is_some_and(|t| t.0 == index) {
                        both.push(([x, floor, z], *i, *c));
                    }
                }
            }
        }
        eprintln!("places where a press finds both the door and the trellis: {}", both.len());
        // The doors of cl01 nearest the trellis (the two 110 doors and two 301 doors at z 34013, 585 from
        // it) are out of a press's reach from anywhere on it: the two never compete there
        let nearest = near.iter().map(|(_, c, _)| ((c[0] - l.mid[0]).powi(2) + (c[2] - l.mid[2]).powi(2)).sqrt()).fold(f32::MAX, f32::min);
        assert!(nearest > 500.0, "a door at {nearest} from the trellis");
        if both.is_empty() {
            return;
        }
        let (feet, i, c) = both[0];
        what_a_press_finds(&mut sim, feet, c);
        assert!(sim.players[0].ladder.is_none());
        let shut = sim.door_states[i].opening;
        let mut press = holding();
        let (y, p) = sim.players[0].look;
        press.set_look(dequantize(y), dequantize(p));
        press.use_key = true;
        sim.tick(&[press], TICK);
        assert!(sim.players[0].ladder.is_none(), "mounted the trellis at {feet:?} instead of the door");
        assert_ne!(sim.door_states[i].opening, shut, "the door did not move");
    }

    #[test]
    fn a_door_in_reach_goes_before_a_wall_ladder_and_a_ladder_alone_is_mounted() {
        // The demo room's wall strip 40 behind the player, who looks the other way at a door 100 ahead
        let mut sim = at_a_wall_ladder(0.0);
        sim.doors.push(demo_door([0.0, 0.0, -440.0]));
        sim.door_states.push(DoorState::default());
        let mut press = holding();
        press.set_look(180.0, 0.0);
        sim.tick(&[press], TICK);
        assert!(sim.ladder_target(0).is_some(), "the strip is in reach");
        assert!(door_target(sim.eye(0), [0.0, 0.0, -1.0], &sim.doors, &sim.door_states) == Some(0), "the door is looked at");
        let shut = sim.door_states[0].opening;
        press.use_key = true;
        sim.tick(&[press], TICK);
        assert!(sim.players[0].ladder.is_none(), "mounted the ladder with a door in reach");
        assert_ne!(sim.door_states[0].opening, shut, "the door did not move");
        // The HUD says the same
        let (action, _) = sim.use_action(0, [0.0, 0.0, 1.0], false).expect("an action");
        assert!(!matches!(action, crate::hud_modern::UseAction::ClimbLadder));
        // With no door the same press mounts
        let mut alone = at_a_wall_ladder(0.0);
        press_use(&mut alone, 0);
        assert!(alone.players[0].ladder.is_some());
    }

    #[test]
    fn mounting_from_the_top_never_raises_the_body_and_takes_it_down_as_far_as_its_motion_does() {
        let mut sim = at_a_wall_ladder(0.0);
        sim.players[0].player.pos = [0.0, 300.0, -230.0];
        sim.tick(&[holding()], TICK);
        let before = sim.players[0].player.pos[1];
        press_use(&mut sim, 0);
        run(&mut sim, &holding(), 0.7);
        let on = sim.players[0].ladder.expect("on the ladder");
        assert!(matches!(on.phase, Phase::On { .. }));
        let y = sim.players[0].player.pos[1];
        assert!(y <= before + 0.01, "the body rose from {before} to {y}");
        // With no motion files the fallback takes it down no lower
        assert!((before - y).abs() < 0.5, "{before} {y}");
    }

    #[test]
    fn a_climber_down_a_wall_over_two_floors_steps_off_over_the_floor_under_its_own_feet() {
        // A strip 600 long from x 0; its middle (x 300) has the floor at 0, but a platform 80 high lies
        // at its foot for x under 100, where the climber is
        let mut sim = demo();
        sim.world.add_ledge(-250.0, 300.0, 200.0, 200.0);
        sim.world.add_ledge(-420.0, 80.0, 100.0, 170.0);
        let wall = crate::sht::Wall { flags: 0x5001, bottom: 0.0, top: 420.0, from: [0.0, -250.0], to: [600.0, -250.0], normal: [0.0, -1.0] };
        let l = Ladder::from_wall("wall", &wall, sim.world.params().height, ladder::StripMotions::fallback(), true, |x, z, y| sim.world.ground_at(x, z, y)).unwrap();
        assert_eq!(l.bottom, 0.0, "the middle's floor");
        sim.ladders = vec![l.clone()];
        sim.line_ladders = Vec::new();
        sim.strip_ladders = Some(vec![l]);
        sim.set_ladder_walls(true);
        let platform = sim.world.ground_at(60.0, -250.0 - ladder::WALL_STAND, 200.0).expect("the platform");
        assert_eq!(platform, 80.0);
        // From the roof above the platform, down: it steps off 40 over that floor, never lower
        sim.players[0].player.pos = [60.0, 300.0, -230.0];
        sim.tick(&[holding()], TICK);
        press_use(&mut sim, 0);
        run(&mut sim, &holding(), 0.7);
        assert!(sim.players[0].ladder.is_some());
        let down = Input { back: true, ..holding() };
        let mut off = None;
        for _ in 0..1500 {
            sim.tick(&[down], TICK);
            if let Some(Phase::Off { end: End::Bottom, .. }) = sim.players[0].ladder.map(|l| l.phase) {
                off = Some(sim.players[0].player.pos[1]);
                break;
            }
            let y = sim.players[0].player.pos[1];
            assert!(y >= platform - 0.01, "sank through the floor under it: {y}");
        }
        let off = off.expect("stepped off");
        assert!((off - (platform + ladder::WALL_FOOT_END)).abs() < 2.0, "stepped off at {off}, the floor under it at {platform}");
        run(&mut sim, &holding(), 0.8);
        assert!((sim.players[0].player.pos[1] - platform).abs() < 1.0, "{:?}", sim.players[0].player.pos);
    }

    #[test]
    fn changing_the_ladders_under_a_climber_lets_it_go_and_nothing_panics() {
        let mut sim = at_a_wall_ladder(0.0);
        press_use(&mut sim, 0);
        assert!(sim.players[0].ladder.is_some());
        run(&mut sim, &holding(), 0.6);
        // A list with one ladder fewer than the one the body is on (no line ladders here)
        sim.set_ladder_walls(false);
        assert!(sim.ladders.is_empty());
        assert!(sim.players[0].ladder.is_none(), "still on a ladder that is gone");
        run(&mut sim, &holding(), 0.5);
        // And back on, with nobody on it
        sim.set_ladder_walls(true);
        assert_eq!(sim.ladders.len(), 1);
    }

    #[test]
    fn a_player_who_dies_on_a_ladder_leaves_it_free() {
        let mut sim = at_a_ladder();
        press_use(&mut sim, 0);
        run(&mut sim, &Input { forward: true, ..holding() }, 1.5);
        sim.players[0].respawn_at = Some(sim.time + 1.0);
        sim.tick(&[holding()], TICK);
        assert!(sim.players[0].ladder.is_none());
        let other = sim.add_player([0.0, 0.0, -340.0]).unwrap();
        sim.tick(&vec![holding(); 2], TICK);
        press_use(&mut sim, other);
        assert!(sim.players[other].ladder.is_some());
    }

    #[test]
    fn a_ladder_in_reach_wins_over_a_ledge_climb_and_the_ledge_still_climbs_without_one() {
        let mut sim = at_a_ledge();
        press_use(&mut sim, 0);
        assert!(sim.players[0].climbing.is_some() && sim.players[0].ladder.is_none());
        let mut sim = at_a_ladder();
        sim.world.add_ledge(-100.0, 90.0, 200.0, 40.0);
        press_use(&mut sim, 0);
        assert!(sim.players[0].ladder.is_some() && sim.players[0].climbing.is_none());
    }

    #[test]
    fn the_ladder_is_part_of_the_checksum() {
        let mut a = at_a_ladder();
        let mut b = at_a_ladder();
        assert_eq!(a.checksum(), b.checksum());
        press_use(&mut a, 0);
        press_use(&mut b, 0);
        assert_eq!(a.checksum(), b.checksum());
        run(&mut a, &Input { forward: true, ..holding() }, 1.0);
        run(&mut b, &Input { forward: true, ..holding() }, 1.1);
        assert_ne!(a.checksum(), b.checksum());
    }

    /// Everything a replay would have to reproduce, to the bit
    fn fingerprint(sim: &Sim) -> Vec<u32> {
        let p = &sim.players[0];
        let mut v: Vec<u32> = p.player.pos.iter().map(|f| f.to_bits()).collect();
        v.push(sim.time.to_bits());
        v.push(p.ammo);
        v.push(p.reserve);
        v.push(p.grenades_left);
        v.push(sim.rng as u32);
        v.push((sim.rng >> 32) as u32);
        for t in &sim.thrown {
            v.extend(t.grenade.pos.iter().chain(t.grenade.vel.iter()).map(|f| f.to_bits()));
        }
        v
    }

    #[test]
    fn the_same_inputs_give_the_same_game() {
        let script = |sim: &mut Sim| -> Vec<String> {
            let mut log = Vec::new();
            for tick in 0..900 {
                let mut input = Input {
                    forward: tick % 200 < 120,
                    left: tick % 90 < 20,
                    run: tick % 300 < 200,
                    fire: tick % 150 < 60,
                    grenade: tick == 300,
                    reload: tick % 400 == 399,
                    ..Input::default()
                };
                input.set_look((tick as f32 * 0.7).sin() * 90.0, (tick as f32 * 0.3).sin() * 20.0);
                log.extend(sim.tick(&[input], TICK).iter().map(|e| format!("{e:?}")));
            }
            log
        };
        let (mut a, mut b) = (demo(), demo());
        let (log_a, log_b) = (script(&mut a), script(&mut b));
        assert!(!log_a.is_empty());
        assert_eq!(log_a, log_b);
        assert_eq!(fingerprint(&a), fingerprint(&b));
    }

    #[test]
    fn two_players_move_and_fire_on_their_own() {
        let mut sim = demo();
        let second = sim.add_player([200.0, 0.0, -350.0]).unwrap();
        assert_eq!(second, 1);
        let walker = Input { forward: true, ..holding() };
        let shooter = Input { fire: true, ..holding() };
        for _ in 0..60 {
            sim.tick(&[walker, shooter], TICK);
        }
        let (a, b) = (&sim.players[0], &sim.players[1]);
        assert!(a.player.pos[2] > -350.0 + 300.0 && a.ammo == 30, "{:?} {}", a.player.pos, a.ammo);
        assert!(b.player.pos[2] == -350.0 && b.ammo < 30);
    }

    #[test]
    fn another_players_shots_are_heard_where_they_left_and_ones_own_are_not() {
        let mut sim = demo();
        sim.add_player([200.0, 0.0, -350.0]).unwrap();
        let events: Vec<Event> = (0..30).flat_map(|_| sim.tick(&[holding(), Input { fire: true, ..holding() }], TICK)).collect();
        let shots: Vec<V3> = events.iter().filter_map(|e| match e { Event::Shot { start, .. } => Some(*start), _ => None }).collect();
        assert!(shots.len() >= 5, "{} shots", shots.len());
        // Each shot is heard once by the other player, from where it left
        let heard: Vec<(&str, V3)> = events.iter().filter_map(|e| shot_sound(e, 0)).collect();
        assert_eq!(heard, shots.iter().map(|&s| (PLAYER_SHOT, s)).collect::<Vec<_>>());
        // The shooter hears their own through the firing loop instead
        assert!(events.iter().all(|e| shot_sound(e, 1).is_none()));
    }

    #[test]
    fn a_player_who_leaves_frees_their_slot() {
        let mut sim = demo();
        sim.add_player([100.0, 0.0, -350.0]);
        sim.remove_player(0);
        sim.tick(&[holding(), holding()], TICK);
        // The slot is empty, so what it was fed does nothing, and the next to join takes it
        assert_eq!(sim.add_player([0.0, 0.0, 0.0]), Some(0));
        let full = (0..MAX_PLAYERS).filter_map(|_| sim.add_player([0.0; 3])).count();
        assert_eq!(full, MAX_PLAYERS - 2);
        assert_eq!(sim.add_player([0.0; 3]), None);
    }

    // The room for more than a game's players (teams of five or six, the team_size setting) is
    // made only by a game played alone that enlists a squad (`make_room_for`), never by a recording's
    // replay, a server or a copy of one: a sim made as a replay makes it holds the game's players, as
    // every recording was made with
    #[test]
    fn only_a_game_played_alone_makes_room_past_the_games_players() {
        let mut sim = demo();
        assert_eq!(sim.room(), MAX_PLAYERS);
        for _ in 0..MAX_PLAYERS + 8 {
            sim.add_player([0.0; 3]);
        }
        assert_eq!(sim.players.len(), MAX_PLAYERS);
        let mut alone = demo();
        alone.make_room_for(24);
        assert_eq!(alone.room(), 24);
        for _ in 0..30 {
            alone.add_player([0.0; 3]);
        }
        assert_eq!(alone.players.len(), 24);
        // Never less room than a game's players
        let mut small = demo();
        small.make_room_for(8);
        assert_eq!(small.room(), MAX_PLAYERS);
    }

    #[test]
    fn a_blast_shakes_every_player_whoever_threw_the_grenade() {
        let mut sim = demo();
        sim.add_player([300.0, 0.0, -350.0]);
        run(&mut sim, &holding(), 0.1);
        let mut events = sim.tick(&[holding(), Input { grenade: true, fire: true, ..holding() }], TICK);
        events.extend((0..30).flat_map(|_| sim.tick(&[holding(), Input { fire: true, ..holding() }], TICK)));
        events.extend((0..400).flat_map(|_| sim.tick(&[holding(), holding()], TICK)));
        assert_eq!(sim.players[0].grenades_left, 3);
        assert_eq!(sim.players[1].grenades_left, 2);
        // And the blast shook both, whoever threw it
        let shaken: Vec<usize> = events.iter().filter_map(|e| match e { Event::PlayerBlast { player, .. } => Some(*player), _ => None }).collect();
        assert_eq!(shaken, vec![0, 1]);
    }

    /// Two players facing each other across the box room, 250 units apart, with players able to hurt each other
    fn duel() -> Sim {
        let mut sim = demo();
        sim.pvp = true;
        // Each part of the body takes so much, so where a bullet lands says what it does
        sim.gunfire = None;
        sim.spawns = vec![[0.0, 0.0, -350.0], [0.0, 0.0, 350.0]];
        sim.add_player([0.0, 0.0, -100.0]);
        // Standing still a moment closes the spread their shots leave in
        for _ in 0..30 {
            sim.tick(&[holding(), holding()], TICK);
        }
        sim
    }

    fn aim(pitch: f32) -> Input {
        let mut i = Input { fire: true, ..holding() };
        i.set_look(0.0, pitch);
        i
    }

    #[test]
    fn standing_a_walk_steps_to_the_side_more_slowly_than_a_run() {
        let mut sim = demo();
        for (run_key, pace) in [(true, ground_speed(movement::Movement::StrafeRight)), (false, ground_speed(movement::Movement::WalkRight))] {
            let x = sim.players[0].player.pos[0];
            run(&mut sim, &Input { right: true, run: run_key, ..holding() }, 0.5);
            let side = sim.players[0].player.pos[0] - x;
            assert!((side.abs() - pace * 0.5).abs() < 10.0, "{side} against {pace}");
        }
    }

    #[test]
    fn a_diagonal_goes_27_degrees_off_at_the_forward_or_back_pace() {
        for (input, pace) in [
            (Input { forward: true, right: true, ..holding() }, ground_speed(movement::Movement::Run)),
            (Input { forward: true, left: true, run: false, ..holding() }, ground_speed(movement::Movement::Walk)),
            (Input { back: true, right: true, run: false, ..holding() }, ground_speed(movement::Movement::Back)),
            (Input { back: true, right: true, ..holding() }, ground_speed(movement::Movement::RunBack)),
        ] {
            let mut sim = demo();
            let start = sim.players[0].player.pos;
            run(&mut sim, &input, 0.25);
            let end = sim.players[0].player.pos;
            let (dx, dz) = (end[0] - start[0], end[2] - start[2]);
            let gone = dx.hypot(dz);
            assert!((gone - pace * 0.25).abs() < 5.0, "{gone} against {pace}");
            let off = dx.abs().atan2(dz.abs()).to_degrees();
            assert!((off - 27.0).abs() < 0.5, "{off} degrees off");
            // To the side the key says, ahead or behind as the other one does
            assert_eq!(dx > 0.0, input.right, "{dx}");
        }
    }

    #[test]
    fn a_peek_moves_the_eye_to_the_side_and_moving_off_ends_it_at_once() {
        let mut sim = demo();
        let (feet, eye) = (sim.players[0].player.pos, sim.eye(0));
        run(&mut sim, &Input { peek_left: true, ..holding() }, 1.0);
        let peeked = sim.eye(0);
        // Facing along -z, the left is -x
        assert!(peeked[0] - eye[0] < -50.0 && peeked[1] < eye[1], "{peeked:?} from {eye:?}");
        run(&mut sim, &holding(), 1.0);
        assert_eq!(sim.eye(0), eye);
        // Holding the key, the player stays where they are
        run(&mut sim, &Input { peek_left: true, forward: true, ..holding() }, 1.0);
        assert_eq!(sim.players[0].player.pos, feet, "moved while peeking");
        // Let go, they walk off straight away, and the lean is soon gone
        let walk = Input { forward: true, ..holding() };
        sim.tick(&[walk], TICK);
        assert_ne!(sim.players[0].player.pos, feet, "held by the lean");
        run(&mut sim, &walk, 0.3);
        assert!(sim.players[0].peek.is_none());
    }

    // With lean_move on (our addition, as newer tactical shooters play), a player leaning can
    // walk: the lean stays, and running is held back to a walk
    #[test]
    fn with_lean_move_a_player_walks_while_leaning() {
        let mut sim = demo();
        sim.lean_move = true;
        let feet = sim.players[0].player.pos;
        run(&mut sim, &Input { peek_left: true, ..holding() }, 1.0);
        let leaned = sim.eye(0)[0] - sim.eye_at(sim.players[0].player.pos, false, None, sim.players[0].look.0)[0];
        assert!(leaned < -50.0, "leaned {leaned}");
        run(&mut sim, &Input { peek_left: true, forward: true, run: true, ..holding() }, 0.5);
        let now = sim.players[0].player.pos;
        let gone = (now[0] - feet[0]).hypot(now[2] - feet[2]);
        assert!(gone > 20.0, "walked {gone} while leaning");
        assert!(sim.players[0].peek.is_some(), "the lean stays while walking");
        let walk = movement::pace(movement::Movement::Walk, false, 0, 0) * 0.5;
        assert!(gone <= walk + 1.0, "{gone} is more than a walk ({walk}) in half a second");
    }

    #[test]
    fn a_peek_stops_short_at_a_wall() {
        let mut sim = demo();
        // 40 from the west wall, which leaves 10 past the body's 30
        let x = -crate::demo::WIDTH / 2.0 + 40.0;
        sim.players[0].player.pos[0] = x;
        run(&mut sim, &holding(), 0.1);
        let eye = sim.eye(0);
        run(&mut sim, &Input { peek_left: true, ..holding() }, 1.0);
        let moved = sim.eye(0)[0] - eye[0];
        assert!((-11.0..-8.0).contains(&moved), "leaned {moved} into the wall");
        run(&mut sim, &holding(), 1.0);
        run(&mut sim, &Input { peek_right: true, ..holding() }, 1.0);
        assert!(sim.eye(0)[0] - eye[0] > 45.0, "{:?}", sim.eye(0));
    }

    #[test]
    fn backing_up_with_run_goes_at_the_running_backpedal_unless_crouched_or_leg_wounded() {
        let backing = |crouch: bool, leg_wounds: u8| {
            let mut sim = demo();
            sim.players[0].leg_wounds = leg_wounds;
            let input = Input { back: true, crouch, ..holding() };
            sim.tick(&[input], TICK);
            let z = sim.players[0].player.pos[2];
            run(&mut sim, &input, 0.25);
            (sim.players[0].player.pos[2] - z).abs() / 0.25
        };
        for (crouch, leg_wounds, want) in [(false, 0, 296.0), (true, 0, 45.0), (false, 1, 189.0)] {
            let got = backing(crouch, leg_wounds);
            assert!((got - want).abs() < 10.0, "{got} for {want}");
        }
    }

    #[test]
    fn crouching_lowers_the_eyes_and_slows_the_player_until_they_stand() {
        let mut sim = demo();
        let params = *sim.world.params();
        let crouch = Input { crouch: true, ..holding() };
        sim.tick(&[crouch], TICK);
        assert!(sim.players[0].player.crouched);
        assert_eq!(sim.eye(0)[1] - sim.players[0].player.pos[1], params.crouch_eye_height);
        // A second's crouched run covers its own pace, well short of a standing run
        let z = sim.players[0].player.pos[2];
        run(&mut sim, &Input { forward: true, ..crouch }, 1.0);
        let crouched = sim.players[0].player.pos[2] - z;
        assert!((crouched.abs() - crouched_speed(movement::Movement::Run)).abs() < 10.0, "{crouched}");
        // Crouched, stepping to the side goes at the one pace, walking or not
        for run_key in [true, false] {
            let x = sim.players[0].player.pos[0];
            run(&mut sim, &Input { right: true, run: run_key, ..crouch }, 1.0);
            let side = sim.players[0].player.pos[0] - x;
            assert!((side.abs() - crouched_speed(movement::Movement::StrafeRight)).abs() < 10.0, "{side}");
        }
        // Let go of crouching in the open, and they are standing again
        sim.tick(&[holding()], TICK);
        assert!(!sim.players[0].player.crouched);
        assert_eq!(sim.eye(0)[1] - sim.players[0].player.pos[1], params.eye_height);
    }

    #[test]
    fn a_level_shot_passes_over_a_crouched_player() {
        let mut sim = duel();
        sim.tick(&[Input::default(), Input { crouch: true, ..holding() }], TICK);
        sim.tick(&[aim(0.0), Input { crouch: true, ..holding() }], TICK);
        assert_eq!(sim.players[1].hp, 100.0);
    }

    // The man a player controls grunts when hit; an operative the AI plays has none (his line
    // is the radio's). The 3-D cry stays in the tick's sounds, as the noise it makes.
    #[test]
    fn a_hit_on_the_man_a_player_controls_gives_the_hit_grunt_and_on_an_ai_man_none() {
        let mut sim = duel();
        let shot = || Wound::Shot(combat::BodyPart::Torso, combat::Facing::Front);
        let at = sim.players[1].player.pos;
        sim.hurt_player(1, None, 5.0, at, shot(), Cause::Terrorist, &mut Vec::new());
        let grunts = sim.hit_grunts();
        assert_eq!(grunts.len(), 1);
        assert!(matches!(&grunts[0], Event::Sound { name, at: Some(p), by: Some(SoundBy::Player(1)), .. } if name == HIT_GRUNT && p[..] == at[..]), "{grunts:?}");
        sim.hits_taken.clear();
        sim.players[1].ai_played = true;
        sim.hurt_player(1, None, 5.0, at, shot(), Cause::Terrorist, &mut Vec::new());
        assert!(sim.hit_grunts().is_empty());
        assert!(is_operative_cry(&voice(false, 3)) && is_operative_cry(&voice(true, 1)));
        assert!(!is_operative_cry("English/re_wnd1.wav") && !is_operative_cry("C_BHTHT.WAV") && !is_operative_cry(HIT_GRUNT));
    }

    // How a man stands after a hit, for his hit line: a first hit he lives through is a close
    // call (rr's first-hit roll, god mode or not), a later one a wound, a killing hit whose chart
    // says dead is the dead state and one that says incapacitated is incapacitated
    #[test]
    fn a_hit_is_a_close_call_when_whole_before_then_a_wound_and_dead_or_incapacitated_by_the_chart() {
        use crate::voice::HitState;
        let mut sim = duel();
        let shot = || Wound::Shot(combat::BodyPart::Head, combat::Facing::Front);
        let at = sim.players[1].player.pos;
        assert!(!sim.god && !sim.cheats.is_god(1));
        sim.hurt_player(1, None, 5.0, at, shot(), Cause::Terrorist, &mut Vec::new());
        assert_eq!(sim.hits_taken, vec![(1, HitState::Whole)], "whole before and alive after: a close call");
        sim.hits_taken.clear();
        sim.hurt_player(1, None, 5.0, at, shot(), Cause::Terrorist, &mut Vec::new());
        assert_eq!(sim.hits_taken, vec![(1, HitState::Wounded)]);
        sim.hits_taken.clear();
        sim.hurt_player_by(1, None, PLAYER_HP, at, shot(), Cause::Terrorist, Some(crate::gfcm::Effect::Dead), &mut Vec::new());
        assert_eq!(sim.hits_taken, vec![(1, HitState::Dead)], "a killing head shot");
        let mut sim = duel();
        let at = sim.players[1].player.pos;
        sim.hurt_player_by(1, None, PLAYER_HP, at, shot(), Cause::Terrorist, Some(crate::gfcm::Effect::Incapacitated), &mut Vec::new());
        assert_eq!(sim.hits_taken, vec![(1, HitState::Incapacitated)]);
    }

    // Several hits on one man in one tick (a shotgun's pellets) leave one entry, as he stands after the last
    #[test]
    fn several_hits_on_one_man_in_a_tick_leave_one_hit_as_he_stands_after_the_last() {
        use crate::voice::HitState;
        let mut sim = duel();
        let shot = || Wound::Shot(combat::BodyPart::Torso, combat::Facing::Front);
        let at = sim.players[1].player.pos;
        for _ in 0..3 {
            sim.hurt_player(1, None, 5.0, at, shot(), Cause::Terrorist, &mut Vec::new());
        }
        sim.hurt_player(0, None, 5.0, sim.players[0].player.pos, shot(), Cause::Terrorist, &mut Vec::new());
        assert_eq!(sim.hits_taken, vec![(1, HitState::Wounded), (0, HitState::Whole)]);
    }

    #[test]
    fn a_bullet_hurts_the_player_it_hits_by_where_it_hits() {
        // Level with the eyes is the head, and a head shot kills
        let mut sim = duel();
        let events = sim.tick(&[aim(0.0), holding()], TICK);
        assert!(killed(&events, Some(0), 1, Cause::HeadShot));
        // With a Rainbow operative's cry, not a terrorist's
        assert!(events.iter().any(|e| matches!(e, Event::Sound { name, .. } if name.starts_with("English/tm_inc"))));
        assert!(!events.iter().any(|e| matches!(e, Event::Sound { name, .. } if name.starts_with("English/re_"))));
        assert_eq!(sim.players[1].hp, 0.0);
        assert!(sim.players[1].respawn_at.is_some());
        assert_eq!((sim.players[0].kills, sim.players[1].deaths), (1, 1));
        assert!(sim.players[1].message.0.contains("KILLED BY PLAYER 1"));

        // Aimed at the chest, it takes a third
        let mut sim = duel();
        sim.tick(&[aim(-14.6), holding()], TICK);
        assert_eq!(sim.players[1].hp, 100.0 - combat::damage(combat::BodyPart::Torso));
        assert!(sim.players[1].respawn_at.is_none());
        assert_eq!(sim.players[0].target_hp, Some(sim.players[1].hp));

        // Over their head and into the wall, it hurts nobody
        let mut sim = duel();
        sim.tick(&[aim(8.0), holding()], TICK);
        assert_eq!(sim.players[1].hp, 100.0);
    }

    #[test]
    fn a_peeking_player_is_hit_where_their_head_has_gone() {
        let peeking = Input { peek_right: true, ..holding() };
        let leaned = || {
            let mut sim = duel();
            run_both(&mut sim, &holding(), &peeking, 1.0);
            sim
        };
        // Where the head was, the bullet goes past
        let mut sim = leaned();
        sim.tick(&[aim(0.0), peeking], TICK);
        assert_eq!(sim.players[1].hp, 100.0);
        // Where it has gone, it is a head shot
        let mut sim = leaned();
        let target = sim.eye(1);
        sim.players[0].player.pos[0] = target[0];
        let from = sim.eye(0);
        let pitch = (target[1] - from[1]).atan2((target[2] - from[2]).abs()).to_degrees();
        let events = sim.tick(&[aim(pitch), peeking], TICK);
        assert!(killed(&events, Some(0), 1, Cause::HeadShot), "{events:?}");
    }

    /// A duel between two players with the game's model, to be hit where the posed body is.
    /// None without the game's data.
    fn posed_duel() -> Option<Sim> {
        let mut sim = duel();
        sim.characters = Some(Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?);
        sim.characters.as_ref()?.rig.as_ref()?;
        Some(sim)
    }

    /// What a level shot from player 0 at `height` above player 1's feet, `aside` to the
    /// shooter's right of their middle, hits of them
    fn level_shot(sim: &Sim, height: f32, aside: f32) -> Option<combat::BodyPart> {
        let target = sim.players[1].player.pos;
        let from = [target[0] + aside, target[1] + height, sim.players[0].player.pos[2]];
        let dir = unit3([0.0, 0.0, target[2] - from[2]]);
        sim.player_hit(Shooter::Player(0), from, dir).map(|h| h.2)
    }

    #[test]
    fn a_player_with_a_model_is_hit_where_their_posed_body_is() {
        let Some(mut sim) = posed_duel() else { return };
        run_both(&mut sim, &holding(), &holding(), 0.5);
        let standing = *sim.world.params();
        assert_eq!(level_shot(&sim, standing.eye_height, 0.0), Some(combat::BodyPart::Head));
        assert_eq!(level_shot(&sim, 130.0, 0.0), Some(combat::BodyPart::Torso));
        // Facing away from the shooter, their right leg is on the shooter's right, and a shot
        // between the legs goes through
        assert_eq!(level_shot(&sim, 40.0, 20.0), Some(combat::BodyPart::RightLeg));
        assert_eq!(level_shot(&sim, 40.0, -20.0), Some(combat::BodyPart::LeftLeg));
        assert_eq!(level_shot(&sim, 40.0, 0.0), None);
        // Between the body and the shooter's side, somewhere an arm holds the gun
        let arms = (-60..=60).step_by(4).flat_map(|x| (80..=160).step_by(8).map(move |y| (x, y)))
            .filter_map(|(x, y)| level_shot(&sim, y as f32, x as f32))
            .filter(|p| matches!(p, combat::BodyPart::LeftArm | combat::BodyPart::RightArm)).count();
        assert!(arms > 0, "no arm anywhere");
        // Past the body's side, nothing
        assert_eq!(level_shot(&sim, 130.0, 70.0), None);
    }

    /// A bullet from `from` toward player `victim`'s `height`, fired as `by`: the events it makes
    fn bullet_at(sim: &mut Sim, by: Shooter, from: V3, victim: usize, height: f32) -> Vec<Event> {
        let at = sim.players[victim].player.pos;
        let dir = unit3([at[0] - from[0], at[1] + height - from[1], at[2] - from[2]]);
        let mut ev = Vec::new();
        sim.bullet(from, dir, by, &mut ev);
        ev
    }

    #[test]
    fn a_hit_on_either_operative_names_the_zone_of_the_body_it_struck() {
        let Some(mut sim) = posed_duel() else { return };
        run_both(&mut sim, &holding(), &holding(), 0.5);
        // Player 0 shoots player 1's chest and head; player 1 shoots player 0's: the same event
        for (victim, shooter) in [(1usize, 0usize), (0, 1)] {
            let from = sim.players[shooter].player.pos;
            let from = [from[0], from[1] + sim.world.params().eye_height, from[2]];
            for height in [130.0, sim.world.params().eye_height - 6.0, 105.0] {
                let ev = bullet_at(&mut sim, Shooter::Player(shooter), from, victim, height);
                let k = ev.iter().position(|e| matches!(e, Event::OperativeHit { .. })).unwrap_or_else(|| panic!("no hit event at {height}: {ev:?}"));
                let Event::OperativeHit { player, zone, from: at } = ev[k] else { unreachable!() };
                assert_eq!(player, victim);
                assert!((1..=18).contains(&zone), "zone {zone}");
                assert_eq!(at, from);
                // Just before the shot's own event
                assert!(matches!(ev.get(k + 1), Some(Event::Shot { hit_character: true, .. })), "{:?}", ev.get(k + 1));
                if height > 125.0 {
                    // Chest or head
                    assert!(matches!(zone, 2 | 3 | 4), "zone {zone} at {height}");
                }
                sim.players[victim].hp = PLAYER_HP;
                sim.players[victim].respawn_at = None;
            }
        }
    }

    #[test]
    fn a_hit_on_an_operative_is_posed_for_its_blood() {
        let Some(mut sim) = posed_duel() else { return };
        run_both(&mut sim, &holding(), &holding(), 0.5);
        let (bones, place) = sim.hit_pose(1).expect("the hit pose");
        let chars = sim.characters.as_ref().unwrap();
        let rig = chars.rig.as_ref().unwrap();
        assert_eq!(bones.len(), rig.skeleton.bones.len());
        // The chest bone stands over the feet, at the player's place
        let chest = rig.skeleton.bones.iter().position(|b| b.name == "Chest").expect("a Chest bone");
        let at = place.to_world(bones[chest].pos);
        let feet = sim.players[1].player.pos;
        assert!(at[1] > feet[1] + 60.0 && at[1] < feet[1] + 180.0, "{at:?} over {feet:?}");
        assert!((at[0] - feet[0]).hypot(at[2] - feet[2]) < 40.0);
    }

    #[test]
    fn a_peeking_player_with_a_model_is_hit_where_the_lean_has_put_their_head() {
        let Some(mut sim) = posed_duel() else { return };
        let peeking = Input { peek_right: true, ..holding() };
        run_both(&mut sim, &holding(), &peeking, 1.0);
        let lean = sim.peek_offset(1);
        // The eye is at the top of the head, which has gone right and down with it. Player 1
        // faces the same way as player 0, so their right is the shooter's right.
        let head = sim.world.params().eye_height + lean[1] - 12.0;
        assert_eq!(level_shot(&sim, head, lean[0] + 8.0), Some(combat::BodyPart::Head));
        assert_ne!(level_shot(&sim, sim.world.params().eye_height, 0.0), Some(combat::BodyPart::Head));
    }

    fn run_both(sim: &mut Sim, first: &Input, second: &Input, seconds: f32) {
        for _ in 0..(seconds / TICK).round() as usize {
            sim.tick(&[*first, *second], TICK);
        }
    }

    #[test]
    fn a_bullet_does_what_the_gunfire_chart_rolls_for_it() {
        let Ok(gunfire) = crate::gfcm::read(std::path::Path::new("data/kit/gfcm.txt")) else { return };
        // A chest shot close up: mostly wounds, or puts them down outright, now and then nothing
        let (mut wounded, mut killed) = (0, 0);
        for seed in 0..40 {
            let mut sim = duel();
            sim.gunfire = Some(gunfire.clone());
            sim.rng = seed * 7919 + 1;
            sim.tick(&[aim(-14.6), holding()], TICK);
            match sim.players[1].hp {
                hp if hp == 0.0 => killed += 1,
                hp if hp == PLAYER_HP => {}
                hp => {
                    // A wound is a fifth, as an operative of the players' Stamina takes five
                    assert!((hp - (PLAYER_HP - player_wound())).abs() < 1e-3, "{hp}");
                    assert_eq!(player_wound(), PLAYER_HP / 5.0);
                    wounded += 1;
                }
            }
        }
        assert!(wounded > 5 && killed > 5, "{wounded} wounded, {killed} killed");
    }

    #[test]
    fn a_player_killed_falls_with_the_zone_of_the_wound_and_lays_a_pool() {
        let mut sim = duel();
        sim.respawn = false;
        sim.strike_dead(1);
        assert_eq!(sim.players[1].hit.map(|h| h.zone), Some(2));
        let body = sim.fallen(1).expect("down");
        assert_eq!(body.health.zone, 2);
        // The pool of the body under the player: one for the chest, at the floor where they fell
        let mut pools = crate::blood::Pools::default();
        pools.update(&[body], sim.time + 10.0, true, 1.0, &|_| Some(60.0), &|_, _, _| None);
        assert_eq!(pools.pools.len(), 2);
        assert_eq!(pools.pools[0].pos[1], sim.players[1].player.pos[1]);
    }

    #[test]
    fn nothing_hurts_a_player_when_players_cannot_be_hurt() {
        let mut sim = duel();
        sim.pvp = false;
        sim.tick(&[aim(0.0), holding()], TICK);
        assert_eq!(sim.players[1].hp, 100.0);
    }

    #[test]
    fn a_wounded_player_flinches_for_the_side_the_shot_came_from() {
        // Player 1 faces away from the shooter, who hits them in the chest from behind
        let mut sim = duel();
        sim.tick(&[aim(-14.6), holding()], TICK);
        assert_eq!(sim.players[1].hit, Some(Struck { motion: "thwu_bb", start: sim.time, zone: 2 }));
        run(&mut sim, &holding(), FLINCH_SECONDS + TICK);
        assert!(sim.players[1].hit.is_none());
    }

    #[test]
    fn a_shot_low_on_the_body_hits_the_leg_on_its_side() {
        // Aimed at the knees a little to either side of the middle; player 1's right is +X
        for (yaw, motion) in [(2.3, "thwu_ll"), (-2.3, "thwu_rl")] {
            let mut sim = duel();
            let mut shot = aim(-26.6);
            shot.set_look(yaw, -26.6);
            sim.tick(&[shot, holding()], TICK);
            assert_eq!(sim.players[1].hp, 100.0 - combat::damage(combat::BodyPart::LeftLeg), "yaw {yaw}");
            assert_eq!(sim.players[1].hit.map(|f| f.motion), Some(motion), "yaw {yaw}");
        }
    }

    #[test]
    fn a_dead_player_falls_for_where_and_from_where_the_shot_came_until_they_come_back() {
        let mut sim = duel();
        sim.tick(&[aim(-14.6), holding()], TICK);
        while sim.players[1].respawn_at.is_none() {
            sim.tick(&[aim(0.0), holding()], TICK);
        }
        let fall = sim.players[1].hit.expect("a fall");
        assert_eq!(fall.start, sim.time);
        // A head shot from behind
        assert!(["thiu_hb", "hw_bk_up2", "hw_bk_up2_g", "thdu_3"].contains(&fall.motion), "{}", fall.motion);
        // Kept past a flinch's time, for as long as they are dead
        run(&mut sim, &holding(), FLINCH_SECONDS + 0.1);
        assert_eq!(sim.players[1].hit, Some(fall));
        run(&mut sim, &holding(), RESPAWN_SECONDS - FLINCH_SECONDS);
        assert!(sim.players[1].respawn_at.is_none());
        assert!(sim.players[1].hit.is_none());
    }

    #[test]
    fn a_dead_player_is_still_until_they_come_back_at_a_spawn_with_everything_restored() {
        let mut sim = duel();
        sim.tick(&[aim(0.0), holding()], TICK);
        let walk = Input { forward: true, fire: true, grenade: true, ..holding() };
        for _ in 0..60 {
            sim.tick(&[holding(), walk], TICK);
        }
        let dead = &sim.players[1];
        assert_eq!((dead.player.pos[0], dead.player.pos[2]), (0.0, -100.0));
        assert_eq!(dead.ammo, 30);
        assert!(!dead.equipped_grenade);
        run(&mut sim, &holding(), RESPAWN_SECONDS);
        let back = &sim.players[1];
        assert!(back.respawn_at.is_none());
        assert_eq!(back.hp, PLAYER_HP);
        // The spawn point farthest from the player still standing at (0, -350)
        assert_eq!((back.player.pos[0], back.player.pos[2]), (0.0, 350.0));
        assert_eq!((back.kills, back.deaths), (0, 1));
    }

    #[test]
    fn a_shot_is_judged_against_where_the_target_was_when_the_shooter_saw_them() {
        // The target strafes out of the line of fire; the shooter fires at where they were
        let strafe = |rewind: f32| {
            let mut sim = duel();
            let step = Input { right: true, ..holding() };
            for _ in 0..16 {
                sim.tick(&[holding(), step], TICK);
            }
            assert!(sim.players[1].player.pos[0].abs() > 60.0, "the target has moved clear: {:?}", sim.players[1].player.pos);
            sim.rewind = vec![rewind, 0.0];
            sim.tick(&[aim(0.0), holding()], TICK);
            sim.players[1].hp
        };
        assert_eq!(strafe(0.0), PLAYER_HP, "now, they are out of the way");
        assert_eq!(strafe(12.0), 0.0, "twelve ticks ago, they were in the way");
        // Asking for more than is remembered gets the oldest, when they were still in the way
        assert_eq!(strafe(500.0), 0.0);
    }

    #[test]
    fn a_grenade_hurts_the_players_it_reaches_and_credits_the_thrower() {
        let mut sim = duel();
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 100.0, -90.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
        let events = sim.tick(&[holding(), holding()], TICK);
        assert!(events.iter().any(|e| matches!(e, Event::Blast { .. })));
        assert_eq!(sim.players[1].hp, 0.0);
        assert_eq!(sim.players[0].kills, 1);
        assert!(killed(&events, Some(0), 1, Cause::Grenade));
        assert!(killed(&events, None, 0, Cause::Grenade));
        // So close that the thrower is caught too: that is a death, but not a kill
        assert_eq!((sim.players[0].kills, sim.players[0].deaths), (1, 1));
    }

    #[test]
    fn a_blast_sound_is_a_sound_to_the_sims_hearing_at_its_centre() {
        let by = Some(SoundBy::Npc(2));
        let blast = Event::BlastSound { name: "C_GRFRAG.WAV".to_string(), at: [1.0, 2.0, 3.0], heard_at: [1.0, 7.0, 3.0], room: Some(4), gain: 1.0, by };
        assert_eq!(blast.sound_point(), Some(("C_GRFRAG.WAV", [1.0, 2.0, 3.0], by)));
        let sound = Event::Sound { name: "x.wav".to_string(), at: Some([4.0; 3]), gain: 1.0, by: None };
        assert_eq!(sound.sound_point(), Some(("x.wav", [4.0; 3], None)));
        assert_eq!(Event::Sound { name: "x.wav".to_string(), at: None, gain: 1.0, by: None }.sound_point(), None);
    }

    #[test]
    fn a_frag_grenades_blast_is_played_just_above_its_centre_from_its_own_room_and_heard_at_its_centre() {
        let mut sim = duel();
        let by = sim.occupant(0);
        let c = [0.0, 100.0, -90.0];
        let up = [c[0], c[1] + crate::grenade::BLAST_SOUND_ABOVE, c[2]];
        sim.thrown.push(Thrown { grenade: Grenade { pos: c, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
        let events = sim.tick(&[holding(), holding()], TICK);
        let blasts: Vec<(V3, V3, Option<u32>)> = events.iter().filter_map(|e| match e { Event::BlastSound { name, at, heard_at, room, .. } if name == "C_GRFRAG.WAV" => Some((*at, *heard_at, *room)), _ => None }).collect();
        // The sim (and the squad's hearing) keep the centre; the sound is played 5 above it
        assert_eq!(blasts, vec![(c, up, None)]);
        assert!(!events.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "C_GRFRAG.WAV")), "one sound, not two");
        // The grenade's own room goes with it
        let mut sim = duel();
        let mut ev = Vec::new();
        sim.blast(c, by, None, "Grenade", Some((up, Some(7))), &mut ev);
        assert!(ev.iter().any(|e| matches!(e, Event::BlastSound { room: Some(7), heard_at, .. } if *heard_at == up)), "{ev:?}");
        // A charge set off where it lies is heard and played from there
        let mut sim = duel();
        let mut ev = Vec::new();
        sim.blast(c, by, None, "C4", None, &mut ev);
        let heard: Vec<V3> = ev.iter().filter_map(|e| match e { Event::Sound { name, at: Some(at), .. } if name == "C_GRFRAG.WAV" => Some(*at), _ => None }).collect();
        assert_eq!(heard, vec![c]);
        // A smoke grenade going off as a frag (no cloud) keeps its own point
        let mut sim = duel();
        sim.smoke_cloud = false;
        let smoke = Rc::new(crate::equipment::GrenadeDef::smoke());
        sim.thrown.push(Thrown { grenade: Grenade { pos: c, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: Some(smoke), room: None });
        let events = sim.tick(&[holding(), holding()], TICK);
        let heard: Vec<V3> = events.iter().filter_map(|e| match e { Event::Sound { name, at: Some(at), .. } if name == "C_GRFRAG.WAV" => Some(*at), _ => None }).collect();
        assert_eq!(heard, vec![c]);
        assert!(!events.iter().any(|e| matches!(e, Event::BlastSound { .. })));
    }

    /// Everyone here plays a round, and what they do counts from now
    fn counting(sim: &mut Sim) {
        sim.round = (0..sim.players.len()).filter(|&i| sim.players[i].active)
            .map(|i| Participant { who: sim.occupant(i), side: sim.players[i].side, left: false, end: Ending::Alive, stats: RoundStats::default(), killed_by: None })
            .collect();
        sim.open_round();
    }

    fn stats(sim: &Sim, i: usize) -> RoundStats {
        sim.round[i].stats
    }

    /// One shot at `pitch` from player 0, then long enough for the gun to fire again
    fn shoot_once(sim: &mut Sim, pitch: f32) {
        sim.tick(&[aim(pitch), holding()], TICK);
        for _ in 0..10 {
            sim.tick(&[holding(), holding()], TICK);
        }
    }

    // The results' extra stats (`results_stats`): where each man's hits landed, by the part of the body
    #[test]
    fn a_head_hit_counts_in_head() {
        let mut sim = duel();
        // The extra counts are kept with the extra stats on
        sim.tally_on = true;
        // Before counting opens, nothing counts
        shoot_once(&mut sim, -14.6);
        assert_eq!(sim.extra_stats().of(0).parts, [0; 4]);
        counting(&mut sim);
        // In the chest, then in the head
        shoot_once(&mut sim, -14.6);
        assert_eq!(sim.extra_stats().of(0).parts, [0, 1, 0, 0]);
        shoot_once(&mut sim, 0.0);
        assert_eq!(sim.extra_stats().of(0).parts, [1, 1, 0, 0]);
        assert_eq!(sim.extra_stats().of(1).parts, [0; 4], "the man hit lands nothing");
        // The kill and the death are on the mission's clock, the killer and the man killed named
        let line: Vec<(tally::Happening, Option<usize>, String)> = sim.extra_stats().timeline.iter().map(|m| (m.kind, m.who, m.what.clone())).collect();
        assert!(line.contains(&(tally::Happening::Kill, Some(0), "p1".to_string())), "{line:?}");
        assert!(line.contains(&(tally::Happening::Death, Some(1), "p0".to_string())), "{line:?}");
        assert!(sim.extra_stats().of(1).died_at.is_some() && sim.extra_stats().of(0).died_at.is_none());
        assert!(sim.alive_seconds(1) < sim.alive_seconds(0));
    }

    #[test]
    fn the_first_man_to_fire_has_first_contact() {
        let mut sim = duel();
        // The extra counts are kept with the extra stats on
        sim.tally_on = true;
        counting(&mut sim);
        let opened = sim.opened.unwrap();
        // Slot 1 fires first, over the other's head; slot 0 a moment later
        let mut up = holding();
        up.set_look(0.0, 30.0);
        up.fire = true;
        sim.tick(&[holding(), up], TICK);
        for _ in 0..10 {
            sim.tick(&[holding(), holding()], TICK);
        }
        shoot_once(&mut sim, 8.0);
        let (first, second) = (sim.extra_stats().of(1), sim.extra_stats().of(0));
        assert!(first.first_contact && !second.first_contact);
        let (a, b) = (first.contact_at.unwrap(), second.contact_at.unwrap());
        assert!(a >= opened && a < b, "{a} then {b}");
    }

    #[test]
    fn a_flashbang_counts_the_men_it_stunned() {
        use crate::equipment::GrenadeDef;
        // Thrown by the player: one flashbang
        let mut sim = mixed();
        // The extra counts are kept with the extra stats on
        sim.tally_on = true;
        sim.count_alone();
        sim.players[0].look = (0, 0);
        sim.tick(&[Input { grenade: true, fire: true, ..holding() }], TICK);
        run(&mut sim, &Input { fire: true, ..holding() }, 0.5);
        run(&mut sim, &holding(), 5.0);
        assert_eq!(sim.extra_stats().of(0).flashbangs, 1);
        // One going off in a small room stuns everyone there, the teammate and the player who threw it
        // alike: two men stunned, for the thrower
        let mut sim = flash_room_sim(crate::map::FlashSpace::Small, true, [0.0, 0.0, -350.0]);
        // The extra counts are kept with the extra stats on
        sim.tally_on = true;
        sim.add_player([-450.0, 0.0, -400.0]);
        sim.players[1].ai_played = true;
        sim.count_alone();
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: [450.0, 100.0, -400.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: Some(Rc::new(GrenadeDef::flashbang())), room: None });
        for _ in 0..10 {
            sim.tick(&[holding(), holding()], TICK);
        }
        assert!(sim.operative_stunned(1));
        assert_eq!(sim.extra_stats().of(0).stunned, 2);
        assert_eq!(sim.extra_stats().of(1).stunned, 0);
    }

    // Player = AI: a flash that stuns the man the player plays counts for its thrower as one that
    // stuns a teammate the AI plays
    #[test]
    fn a_flashbang_counts_the_player_it_stunned_as_it_does_a_teammate() {
        use crate::equipment::GrenadeDef;
        let mut sim = flash_room_sim(crate::map::FlashSpace::Small, true, [0.0, 0.0, -350.0]);
        // The extra counts are kept with the extra stats on
        sim.tally_on = true;
        sim.add_player([-450.0, 0.0, -400.0]);
        sim.players[1].ai_played = true;
        // The thrower is not stunned by his own flash here: only the player is
        sim.players[1].flash_proof = true;
        sim.count_alone();
        // Thrown by the teammate, in a small room: strong for everyone, so the player is stunned
        let by = sim.occupant(1);
        sim.thrown.push(Thrown { grenade: Grenade { pos: [450.0, 100.0, -400.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 1, by, side: None, def: Some(Rc::new(GrenadeDef::flashbang())), room: None });
        let mut flashed = false;
        for _ in 0..10 {
            let ev = sim.tick(&[holding(), holding()], TICK);
            flashed |= ev.iter().any(|e| matches!(e, Event::PlayerFlash { player: 0, seconds, .. } if *seconds > 0.0));
        }
        assert!(flashed, "the player is stunned");
        assert_eq!(sim.extra_stats().of(1).stunned, 1);
    }

    #[test]
    fn the_timeline_orders_events_by_time() {
        let mut sim = duel();
        // The extra counts are kept with the extra stats on
        sim.tally_on = true;
        counting(&mut sim);
        shoot_once(&mut sim, -14.6);
        shoot_once(&mut sim, 0.0);
        let t: Vec<f32> = sim.extra_stats().in_order().iter().map(|m| m.t).collect();
        assert!(t.len() >= 2 && t.windows(2).all(|w| w[0] <= w[1]), "{t:?}");
        // Moments told out of order come out in order, those at one time as they were told
        let mut tally = tally::Tally::default();
        for (t, what) in [(5.0, "b"), (1.0, "a"), (5.0, "c")] {
            tally.timeline.push(tally::Moment { t, kind: tally::Happening::Objective, who: None, what: what.to_string() });
        }
        assert_eq!(tally.in_order().iter().map(|m| m.what.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
    }

    // The tally only watches: a game whose tally is wiped every tick plays exactly as one that keeps
    // it, so a recording replays the same with it, and it is in no checksum
    #[test]
    fn a_recording_replays_identically_with_the_tally() {
        let (mut kept, mut wiped) = (duel(), duel());
        // The extra counts are kept with the extra stats on
        (kept.tally_on, wiped.tally_on) = (true, true);
        counting(&mut kept);
        counting(&mut wiped);
        for k in 0..120 {
            let input = if k % 20 == 0 { aim(if k < 60 { -14.6 } else { 0.0 }) } else { holding() };
            kept.tick(&[input, holding()], TICK);
            wiped.tick(&[input, holding()], TICK);
            wiped.stats_tally = tally::Tally::default();
            assert_eq!(kept.checksum(), wiped.checksum(), "tick {k}");
        }
        assert!(kept.extra_stats().of(0).parts.iter().sum::<u32>() > 0 && !kept.extra_stats().timeline.is_empty());
    }

    #[test]
    fn a_round_counts_rounds_fired_hits_taken_and_kills_only_while_counting_is_open() {
        let mut sim = duel();
        // Before counting opens, nothing counts
        shoot_once(&mut sim, 8.0);
        assert!(sim.round.is_empty());
        counting(&mut sim);
        // Over their head: fired, not a hit
        shoot_once(&mut sim, 8.0);
        assert_eq!(stats(&sim, 0), RoundStats { fired: 1, ..RoundStats::default() });
        // In the chest: a hit for one, a bullet taken for the other
        shoot_once(&mut sim, -14.6);
        assert_eq!(stats(&sim, 0), RoundStats { fired: 2, hits: 1, ..RoundStats::default() });
        assert_eq!(stats(&sim, 1), RoundStats { taken: 1, ..RoundStats::default() });
        // In the head: a kill, and who did it
        shoot_once(&mut sim, 0.0);
        assert_eq!(stats(&sim, 0), RoundStats { kills: 1, fired: 3, hits: 2, taken: 0 });
        assert_eq!(sim.round[1].killed_by, Some(sim.occupant(0)));
        assert_eq!(stats(&sim, 0).hit_percent(), 66);
        // The body takes no more: the bullet goes past it
        shoot_once(&mut sim, 0.0);
        assert_eq!((stats(&sim, 0).hits, stats(&sim, 1).taken), (2, 2));
        // Decided: how they ended is kept, and nothing counts after
        sim.close_round();
        assert_eq!((sim.round[0].end, sim.round[1].end), (Ending::Alive, Ending::Killed));
        shoot_once(&mut sim, 8.0);
        assert_eq!(stats(&sim, 0).fired, 4);
    }

    #[test]
    fn the_results_tally_each_mans_wounds_whoever_drives_him() {
        use crate::gfcm::Effect;
        let mut sim = duel();
        let (leg, arm) = (combat::BodyPart::LeftLeg, combat::BodyPart::RightArm);
        // Before counting opens, nothing counts
        sim.tally_wound(1, Some(Effect::Wounded), arm);
        assert_eq!(sim.wound_tally_of(1), (0, 0));
        counting(&mut sim);
        // A wounded hit is one wound, in a leg one leg wound too; a hit that does nothing or kills counts none
        sim.tally_wound(1, Some(Effect::Wounded), arm);
        sim.tally_wound(1, Some(Effect::Wounded), leg);
        sim.tally_wound(1, Some(Effect::Nothing), leg);
        sim.tally_wound(1, None, leg);
        sim.tally_wound(1, Some(Effect::Dead), leg);
        assert_eq!(sim.wound_tally_of(1), (2, 1));
        assert_eq!(sim.wound_tally_of(0), (0, 0));
        // An incapacitating hit sets the wounds to the limit, the leg wounds as they were
        sim.tally_wound(0, Some(Effect::Incapacitated), leg);
        assert_eq!(sim.wound_tally_of(0), (crate::gfcm::wound_limit(PLAYER_STAMINA, true), 0));
        // The man's movement counter is not the results' (a respawn clears it, the tally stays)
        assert_eq!((sim.players[1].wounds, sim.players[1].leg_wounds), (0, 0));
    }

    #[test]
    fn a_hit_on_a_teammate_counts_only_if_it_could_hurt_them_and_god_mode_still_counts() {
        // Friendly fire off: the bullet passes through a teammate, a miss
        let mut sim = duel();
        sim.players[0].side = Some(Side::Blue);
        sim.players[1].side = Some(Side::Blue);
        sim.friendly_fire = false;
        counting(&mut sim);
        shoot_once(&mut sim, -14.6);
        assert_eq!((stats(&sim, 0).fired, stats(&sim, 0).hits, stats(&sim, 1).taken), (1, 0, 0));
        // On, it is a hit, and a teammate killed counts as a kill
        sim.friendly_fire = true;
        shoot_once(&mut sim, 0.0);
        assert_eq!((stats(&sim, 0).hits, stats(&sim, 0).kills, stats(&sim, 1).taken), (1, 1, 1));
        // In god mode no one is hurt, but the bullet struck
        let mut sim = duel();
        sim.god = true;
        counting(&mut sim);
        shoot_once(&mut sim, 0.0);
        assert_eq!(sim.players[1].hp, PLAYER_HP);
        assert_eq!((stats(&sim, 0).hits, stats(&sim, 1).taken), (1, 1));
    }

    /// A duel played alone with a teammate: no pvp, the second player is the first's teammate
    fn teammates() -> Sim {
        let mut sim = duel();
        sim.pvp = false;
        sim.coop = true;
        sim
    }

    #[test]
    fn the_players_bullet_kills_a_teammate_with_friendly_fire_and_passes_through_without() {
        let mut sim = teammates();
        sim.friendly_fire = false;
        shoot_once(&mut sim, 0.0);
        assert_eq!(sim.players[1].hp, PLAYER_HP, "friendly fire off: the bullet passes");
        sim.friendly_fire = true;
        shoot_once(&mut sim, 0.0);
        assert!(sim.players[1].hp <= 0.0 && sim.players[1].respawn_at.is_some(), "a head shot kills the teammate");
        assert_eq!(sim.players[1].deaths, 1, "and it is a death for the team");
        // Alone, with no teammates, a bullet still harms no one
        let mut sim = duel();
        sim.pvp = false;
        shoot_once(&mut sim, 0.0);
        assert_eq!(sim.players[1].hp, PLAYER_HP);
    }

    #[test]
    fn a_teammates_bullet_hits_another_teammate_in_its_line_of_fire() {
        let mut sim = teammates();
        let mut ev = Vec::new();
        let eye = sim.eye(1);
        sim.bullet(eye, [0.0, 0.0, -1.0], Shooter::Player(1), &mut ev);
        assert!(sim.players[0].hp < PLAYER_HP, "hp {}", sim.players[0].hp);
    }

    #[test]
    fn an_elite_teams_bullets_and_blasts_never_hurt_a_friend_whatever_friendly_fire_says() {
        let mut sim = teammates();
        sim.friendly_fire = true;
        sim.players[1].spares_friends = true;
        let mut ev = Vec::new();
        let eye = sim.eye(1);
        sim.bullet(eye, [0.0, 0.0, -1.0], Shooter::Player(1), &mut ev);
        assert_eq!(sim.players[0].hp, PLAYER_HP, "the bullet went through a friend");
        let by = sim.occupant(1);
        sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 100.0, -90.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 1, by, side: None, def: None, room: None });
        sim.tick(&[holding(), holding()], TICK);
        assert_eq!(sim.players[0].hp, PLAYER_HP, "the blast hurt a friend");
        // Without the flag the same bullet hurts
        sim.players[1].spares_friends = false;
        let eye = sim.eye(1);
        sim.bullet(eye, [0.0, 0.0, -1.0], Shooter::Player(1), &mut ev);
        assert!(sim.players[0].hp < PLAYER_HP);
    }

    #[test]
    fn a_frag_hurts_teammates_with_friendly_fire_and_spares_them_without() {
        for friendly_fire in [true, false] {
            let mut sim = teammates();
            sim.friendly_fire = friendly_fire;
            let by = sim.occupant(0);
            sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 100.0, -90.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
            sim.tick(&[holding(), holding()], TICK);
            assert_eq!(sim.players[1].hp < PLAYER_HP, friendly_fire, "friendly fire {friendly_fire}: hp {}", sim.players[1].hp);
            assert!(sim.players[0].hp < PLAYER_HP, "the thrower is hurt by their own either way");
        }
    }

    #[test]
    fn a_terrorists_grenade_hurts_teammates_whatever_friendly_fire_says() {
        for friendly_fire in [true, false] {
            let mut sim = teammates();
            sim.friendly_fire = friendly_fire;
            let by = Occupant { slot: usize::MAX, joined: 0 };
            sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 100.0, -90.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
            sim.tick(&[holding(), holding()], TICK);
            assert!(sim.players[1].hp < PLAYER_HP, "friendly fire {friendly_fire}: a terrorist's frag, hp {}", sim.players[1].hp);
        }
    }

    #[test]
    fn a_grenade_that_lands_and_goes_off_is_logged_landing_then_going_off() {
        let mut sim = teammates();
        sim.trace_on = true;
        let at = sim.players[1].player.pos;
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: [at[0] + 300.0, at[1] + 60.0, at[2]], vel: [0.0; 3], fuse: 1.0, spin: 0.0, at_rest: false }, owner: 0, by, side: None, def: None, room: None });
        for _ in 0..(2.0 / TICK) as usize {
            sim.tick(&[holding(), holding()], TICK);
        }
        let said: Vec<&str> = sim.trace.iter().filter_map(|t| match t { Trace::Grenade { what, by, .. } => Some((*what, *by)), _ => None })
            .map(|(what, by)| { assert_eq!(by, Some(Actor::Player(0))); what }).collect();
        assert_eq!(said, ["landed", "exploded"]);
    }

    #[test]
    fn a_terrorists_flashbang_blast_hurts_teammates_whatever_friendly_fire_says() {
        if !std::path::Path::new("data/kit/gfcm.txt").exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let mut sim = teammates();
        sim.friendly_fire = false;
        let by = Occupant { slot: usize::MAX, joined: 0 };
        let at = sim.players[1].player.pos;
        let def = Some(Rc::new(crate::equipment::GrenadeDef::flashbang()));
        sim.thrown.push(Thrown { grenade: Grenade { pos: [at[0], at[1] + 40.0, at[2]], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: def.clone(), room: None });
        let mut sim_ff = teammates();
        let owner = sim_ff.occupant(0);
        sim_ff.thrown.push(Thrown { grenade: Grenade { pos: [at[0], at[1] + 40.0, at[2]], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by: owner, side: None, def, room: None });
        sim.tick(&[holding(), holding()], TICK);
        sim_ff.tick(&[holding(), holding()], TICK);
        assert!(sim.players[1].hp < PLAYER_HP, "the blast hurts: {}", sim.players[1].hp);
        // As it would with friendly fire on, a terrorist's blast is not spared them
        assert_eq!(sim.players[1].hp, sim_ff.players[1].hp, "{} against {}", sim.players[1].hp, sim_ff.players[1].hp);
    }

    #[test]
    fn a_teamkill_gives_no_kill_credit_and_says_who_went_down() {
        let mut sim = teammates();
        counting(&mut sim);
        shoot_once(&mut sim, 0.0);
        assert!(sim.players[1].respawn_at.is_some());
        assert_eq!(sim.players[0].kills, 0, "no kill on the shooter's count");
        assert_eq!(stats(&sim, 0).kills, 0, "none in the debrief");
        assert!(sim.round[1].killed_by.is_none());
        let (text, _) = &sim.players[0].message;
        assert!(text.starts_with("Friendly fire: ") && text.ends_with(" down"), "{text}");
    }

    #[test]
    fn the_friendly_fire_line_shows_the_name_as_the_plan_spells_it() {
        let mut sim = teammates();
        counting(&mut sim);
        sim.give_name(1, "Karl Haider");
        shoot_once(&mut sim, 0.0);
        let (text, _) = &sim.players[0].message;
        assert_eq!(text, "Friendly fire: Karl Haider down");
        assert_eq!(crate::hud_modern::sentence_case(text), "Friendly fire: Karl Haider down");
    }

    #[test]
    fn a_frag_teamkill_is_no_grenade_kill() {
        let mut sim = teammates();
        counting(&mut sim);
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 100.0, -90.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
        sim.tick(&[holding(), holding()], TICK);
        assert!(sim.players[1].respawn_at.is_some());
        assert_eq!((sim.players[0].kills, stats(&sim, 0).kills), (0, 0));
        assert!(!sim.players[0].message.0.contains("GRENADE KILL"), "{}", sim.players[0].message.0);
    }

    #[test]
    fn a_grenade_counts_its_kills_but_no_rounds_and_not_the_thrower_killing_themselves() {
        let mut sim = duel();
        counting(&mut sim);
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 100.0, -90.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
        sim.tick(&[holding(), holding()], TICK);
        assert_eq!(stats(&sim, 0), RoundStats { kills: 1, ..RoundStats::default() });
        assert_eq!(stats(&sim, 1), RoundStats::default());
        assert_eq!((sim.round[0].killed_by, sim.round[1].killed_by), (None, Some(by)));
    }

    /// The thrower in slot 0 of a duel throws, leaves, and a newcomer on `side` takes the slot
    /// where the grenade will go off. Player 1 is on Gold.
    #[test]
    fn noting_shots_changes_nothing_in_the_game() {
        let run = |trace: bool| -> Vec<u64> {
            let mut sim = duel();
            sim.trace_on = trace;
            counting(&mut sim);
            let mut sums = Vec::new();
            for pitch in [8.0, -14.6, 0.0, 8.0] {
                sim.tick(&[aim(pitch), holding()], TICK);
                sums.push(sim.checksum());
                for _ in 0..10 {
                    sim.tick(&[holding(), holding()], TICK);
                    sums.push(sim.checksum());
                }
            }
            sim.new_round(7);
            assert_eq!(sim.trace_on, trace, "a new round keeps the setting");
            sums.push(sim.checksum());
            sums
        };
        assert_eq!(run(false), run(true));
    }

    #[test]
    fn the_cause_names_are_the_documented_ones() {
        let names: Vec<&str> = [Cause::Shot, Cause::HeadShot, Cause::Grenade, Cause::Terrorist].into_iter().map(Cause::name).collect();
        assert_eq!(names, ["Shot", "HeadShot", "Grenade", "Terrorist"]);
    }

    #[test]
    fn the_trace_notes_every_shot_hit_and_kill_only_when_the_game_keeps_one() {
        let mut sim = duel();
        shoot_once(&mut sim, 8.0);
        assert!(sim.trace.is_empty(), "nothing piles up when no one takes it");
        sim.trace_on = true;
        counting(&mut sim);
        shoot_once(&mut sim, 8.0);
        shoot_once(&mut sim, -14.6);
        shoot_once(&mut sim, 0.0);
        let shots: Vec<&Trace> = sim.trace.iter().filter(|t| matches!(t, Trace::Shot { .. })).collect();
        assert_eq!(shots.len(), 3, "{:?}", sim.trace);
        // Over their head: it met the level or nothing, not a person
        let Trace::Shot { shooter, hits, .. } = shots[0] else { unreachable!() };
        assert_eq!(*shooter, Actor::Player(0));
        assert!(matches!(hits.last(), Some(Target::Wall { .. } | Target::Miss)), "{hits:?}");
        // In the chest: a hit that hurt, a shot that says who it struck
        let Trace::Shot { hits, from, dir, .. } = shots[1] else { unreachable!() };
        assert!(matches!(hits.last(), Some(Target::Actor { who: Actor::Player(1), .. })), "{hits:?}");
        assert!(from.iter().all(|c| c.is_finite()) && (dir.iter().map(|c| c * c).sum::<f32>() - 1.0).abs() < 1e-3);
        let hit = sim.trace.iter().find_map(|t| match t { Trace::Hit { victim: Actor::Player(1), result, .. } if result == "Injured" => Some(t), _ => None });
        assert!(hit.is_some(), "{:?}", sim.trace);
        // In the head: the kill says who, with what, and where
        let kill = sim.trace.iter().find_map(|t| match t { Trace::Kill { killer, victim, part, cause, .. } => Some((*killer, *victim, part.clone(), cause.clone())), _ => None });
        assert_eq!(kill, Some((Some(Actor::Player(0)), Actor::Player(1), "Head".to_string(), "HeadShot".to_string())), "{:?}", sim.trace);
        sim.close_round();
        assert!(matches!(sim.trace.last(), Some(Trace::Round { what: "close", .. })));
    }

    fn thrower_gone(friendly_fire: bool, side: Side) -> (Sim, Occupant) {
        let mut sim = duel();
        sim.friendly_fire = friendly_fire;
        (sim.players[0].side, sim.players[1].side) = (Some(Side::Blue), Some(Side::Gold));
        counting(&mut sim);
        let by = sim.occupant(0);
        sim.names = vec![(by, "Thrower".to_string()), (sim.occupant(1), "Target".to_string())];
        sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 100.0, -90.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: Some(Side::Blue), def: None, room: None });
        sim.remove_player(0);
        assert_eq!(sim.add_player([0.0, 0.0, -100.0]), Some(0));
        sim.players[0].side = Some(side);
        (sim, by)
    }

    #[test]
    fn the_side_a_grenade_was_thrown_from_is_part_of_the_game_state() {
        // Alike but for that side, and with friendly fire off it decides who is hurt
        let checksums: Vec<u64> = [None, Some(Side::Blue), Some(Side::Gold)].into_iter().map(|side| {
            let mut sim = duel();
            let by = sim.occupant(0);
            sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 100.0, -90.0], vel: [0.0; 3], fuse: 1.0, spin: 0.0, at_rest: true }, owner: 0, by, side, def: None, room: None });
            sim.checksum()
        }).collect();
        assert_ne!(checksums[0], checksums[1]);
        assert_ne!(checksums[1], checksums[2]);
        assert_ne!(checksums[0], checksums[2]);
    }

    #[test]
    fn a_grenade_thrown_before_its_owner_left_credits_them_and_not_whoever_has_the_slot() {
        let (mut sim, by) = thrower_gone(true, Side::Gold);
        let events = sim.tick(&[holding(), holding()], TICK);
        // Their kills are theirs, though they have gone
        assert!(sim.round[0].left);
        assert_eq!(sim.round[0].stats.kills, 2, "the target and the newcomer");
        assert_eq!(sim.round[1].killed_by, Some(by));
        assert_eq!(sim.players[0].kills, 0, "the newcomer is credited");
        let named: Vec<(&str, &str)> = events.iter().filter_map(|e| match e {
            Event::Kill { killer_name, victim_name, .. } => Some((killer_name.as_str(), victim_name.as_str())),
            _ => None,
        }).collect();
        assert!(named.contains(&("Thrower", "Target")), "{named:?}");
        // The newcomer is not the thrower: friendly fire off, one on the thrower's side is spared,
        // as the thrower would not have been
        let (mut sim, _) = thrower_gone(false, Side::Blue);
        sim.tick(&[holding(), holding()], TICK);
        assert_eq!(sim.players[0].hp, PLAYER_HP);
        assert_eq!(sim.players[1].hp, 0.0);
        // and one on the other side is not
        let (mut sim, _) = thrower_gone(false, Side::Gold);
        sim.tick(&[holding(), holding()], TICK);
        assert_eq!(sim.players[0].hp, 0.0);
    }

    #[test]
    fn a_bullet_reaches_a_player_in_the_open_from_where_rooms_overlap() {
        // Standing in citystreet_large's killhouse where rooms 1 and 3 overlap, past the plane of
        // the portal between them, firing into room 3 where the other player stands
        let setup = crate::net::proto::Setup {
            map: "data/map/m00/citystreet_large.map".to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: true, climb: false, lean_move: false, smoke_cloud: false, cam3p: false, corpse_settle: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, difficulty: crate::mission::Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: None, npcs: Vec::new(),
        };
        let Ok(base) = crate::net::setup::build_sim(&setup) else { return };
        drop(base);
        let from = [33533.0, 32887.0, 34907.4];
        for yaw in [313.3f32, 330.0, 341.0, 355.0, 10.6, 19.6] {
            for d in [300.0f32, 450.0] {
                let mut sim = crate::net::setup::build_sim(&setup).unwrap();
                sim.gunfire = None;
                let (dx, dz) = (-yaw.to_radians().sin(), yaw.to_radians().cos());
                let to = [from[0] + dx * d, from[1], from[2] + dz * d];
                let (a, b) = (sim.add_player(from).unwrap(), sim.add_player(to).unwrap());
                // Standing still a moment closes the spread
                run(&mut sim, &Input::default(), 0.5);
                let eye = sim.eye(a);
                let chest = [to[0], to[1] + 0.7 * sim.world.params().body_height(false), to[2]];
                let v = [chest[0] - eye[0], chest[1] - eye[1], chest[2] - eye[2]];
                let flat = v[0].hypot(v[2]);
                let wall = sim.world.bullet_hit(eye, unit3(v), 20000.0).map_or(f32::INFINITY, |h| h.dist);
                assert!(wall > d + 50.0, "a wall in the way at {yaw} degrees, {d} units");
                let mut aim = Input { fire: true, ..Input::default() };
                aim.set_look((-v[0]).atan2(v[2]).to_degrees(), v[1].atan2(flat).to_degrees());
                let events = sim.tick(&[aim, Input::default()], TICK);
                assert!(events.iter().any(|e| matches!(e, Event::Shot { hit_character: true, .. })), "missed at {yaw} degrees, {d} units");
                assert!(sim.players[b].hp < PLAYER_HP);
            }
        }
    }

    /// A game on `map` with one player standing at `feet`, the rooms tracked once, and the
    /// starts rule on or off; none when there is no game data
    fn standing_at(map: &str, feet: V3, room_starts: bool) -> Option<(Sim, usize)> {
        let setup = crate::net::proto::Setup { map: map.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).ok()?;
        sim.gunfire = None;
        sim.room_starts = room_starts;
        let slot = sim.add_player(feet)?;
        sim.predict(slot, &Input::default(), TICK);
        Some((sim, slot))
    }

    /// The rooms a portal walk reaches from `starts`, through every portal of the level
    fn portal_component(sim: &Sim, starts: &[u32]) -> Vec<u32> {
        let mut rooms = starts.to_vec();
        let mut k = 0;
        while k < rooms.len() {
            for p in &sim.level.portals.portals {
                for (here, there) in [(p.room, p.opposite_room), (p.opposite_room, p.room)] {
                    if here == rooms[k] && !rooms.contains(&there) {
                        rooms.push(there);
                    }
                }
            }
            k += 1;
        }
        rooms
    }

    // The owner's watched man (2026-12-14, cl16): off the walkway with no floor anywhere under him he
    // fell for ever. With the rule he is put back on the floor he last stood on, and a man the squad
    // drives (`Input` with nobody's keys) is held the same, as a played one is.
    #[test]
    fn on_cl16_a_body_found_over_nothing_is_put_back_on_the_floor_it_left() {
        let stand = [21310.0, 32266.412, 32500.0];
        for bound in [false, true] {
            let Some((mut sim, slot)) = standing_at("data/map/cl16/cl16.map", stand, false) else { return };
            sim.set_original_slopes(true);
            sim.load_ladder_walls(std::path::Path::new("data/map/cl16/cl16.map"));
            sim.set_stair_floor_fix(true);
            sim.set_floor_bound(bound);
            for _ in 0..30 {
                sim.tick(&[Input::default()], TICK);
            }
            let rested = sim.players[slot].player.pos;
            assert!((rested[1] - 32266.412).abs() < 1.0, "rested at {rested:?}");
            // Pushed over the dome's void: a point with no floor anywhere below it, 40 from the walls
            let void = (0..40).flat_map(|i| (0..40).map(move |j| [21290.0 - i as f32 * 40.0, rested[1], 32000.0 + j as f32 * 40.0]))
                .find(|&p| sim.world.no_floor_below(p) && sim.world.no_floor_below([p[0] - 40.0, p[1], p[2]]) && sim.world.wall_clearance(&Player { pos: p, ..sim.players[slot].player }) > 40.0)
                .expect("a void beside the walkway");
            sim.players[slot].player.pos = void;
            sim.players[slot].player.on_ground = false;
            for _ in 0..180 {
                sim.tick(&[Input::default()], TICK);
            }
            let at = sim.players[slot].player.pos;
            if bound {
                assert!((at[0] - rested[0]).abs() < 1.0 && (at[1] - rested[1]).abs() < 1.0, "at {at:?}, left {rested:?}");
            } else {
                assert!(at[1] < rested[1] - 1000.0, "at {at:?}");
            }
        }
    }

    #[test]
    fn on_cl04_drawing_starts_from_the_floors_room_and_the_room_around_the_feet_and_reaches_26() {
        // The owner's mark: the floor is room 25's, the player is in 30, and 25's doorways do not lead
        // to 30 or to 26 beyond it
        let feet = [31567.1, 32582.0, 33675.1];
        let Some((old, slot)) = standing_at("data/map/cl04/cl04.map", feet, false) else { return };
        assert_eq!(old.players[slot].render_rooms, vec![25], "the floor's alone");
        let (new, slot) = standing_at("data/map/cl04/cl04.map", feet, true).unwrap();
        let starts = &new.players[slot].render_rooms;
        assert!(starts.contains(&25) && starts.contains(&30), "{starts:?}");
        assert_eq!(starts.iter().collect::<std::collections::HashSet<_>>().len(), starts.len(), "each once");
        assert!(portal_component(&new, starts).contains(&26), "26 is reached from {starts:?}");
        // The rooms that stop the player, from the same starts
        let solid: Vec<u32> = new.players[slot].collision_rooms.as_ref().unwrap().iter().map(|r| r.room).collect();
        assert!(solid.contains(&25) && solid.contains(&30), "{solid:?}");
        // A team's search stands in the same rooms
        assert_eq!(new.standing_rooms(feet, None).0, *starts);
        assert_eq!(old.standing_rooms(feet, None).0, vec![25]);
    }

    #[test]
    fn on_cl08_drawing_starts_from_the_hangars_floor_and_the_room_around_the_feet() {
        // The owner's mark: in the hangar, room 1's volume holds the player and room 8's floor is under them
        let feet = [45184.4, 32767.0, 43017.0];
        let Some((old, slot)) = standing_at("data/map/CL08/CL08.map", feet, false) else { return };
        assert_eq!(old.players[slot].render_rooms, vec![8], "the floor's alone");
        let (new, slot) = standing_at("data/map/CL08/CL08.map", feet, true).unwrap();
        let starts = &new.players[slot].render_rooms;
        assert!(starts.contains(&8) && starts.contains(&1), "{starts:?}");
        let solid: Vec<u32> = new.players[slot].collision_rooms.as_ref().unwrap().iter().map(|r| r.room).collect();
        assert!(solid.contains(&8) && solid.contains(&1), "{solid:?}");
    }

    #[test]
    fn walking_across_floor_triangles_never_drops_the_room_around_the_feet_from_the_starts() {
        let from = [31567.1, 32582.0, 33675.1];
        let Some((mut sim, slot)) = standing_at("data/map/cl04/cl04.map", from, true) else { return };
        let mut seen = 0;
        for k in 0..60 {
            let at = [from[0] + k as f32 * 20.0 - 600.0, from[1], from[2] + k as f32 * 15.0 - 450.0];
            sim.players[slot].player.pos = at;
            sim.predict(slot, &Input::default(), TICK);
            let p = &sim.players[slot];
            for n in &p.player_rooms {
                assert!(p.render_rooms.contains(n), "room {n} around {at:?} is not a start: {:?}", p.render_rooms);
            }
            seen += p.player_rooms.len();
        }
        assert!(seen > 0);
    }

    #[test]
    fn a_camera_is_drawn_from_the_rooms_a_view_flying_there_would_be() {
        let setup = crate::net::proto::Setup { map: "data/map/m00/citystreet_large.map".to_string(), ..crate::net::lab::demo_setup() };
        let Ok(mut sim) = crate::net::setup::build_sim(&setup) else { return };
        let slot = sim.add_player([33533.0, 32887.0, 34907.4]).unwrap();
        // Flying from the killhouse out over the level, room to room
        for k in 0..40 {
            let at = [33533.0 - k as f32 * 60.0, 33052.0 - k as f32 * 10.0, 34907.4 - k as f32 * 120.0];
            let hint = sim.players[slot].current_room;
            sim.predict(slot, &Input { observer: Some(at), ..Input::default() }, TICK);
            let (rooms, room) = sim.view_rooms(at, hint);
            assert_eq!((rooms, room), (sim.players[slot].render_rooms.clone(), sim.players[slot].current_room), "at {at:?}");
        }
    }

    #[test]
    fn a_player_watched_upstairs_is_drawn_from_their_floor_wherever_the_camera_was() {
        // citystreet_large's upper floor is a thin room: the eye is in no room, and the
        // camera's last room (the basement, say) must not be drawn in its place
        let path = std::path::Path::new("data/map/m00/citystreet_large.map");
        let setup = crate::net::proto::Setup { map: path.display().to_string(), ..crate::net::lab::demo_setup() };
        let Ok(mut sim) = crate::net::setup::build_sim(&setup) else { return };
        let bases = crate::levels::find_bases(path);
        for q in bases[0].blue.starts() {
            let feet = [q[0], sim.world.ground_at(q[0], q[2], q[1] + 100.0).unwrap(), q[2]];
            let slot = sim.add_player(feet).unwrap();
            run(&mut sim, &Input::default(), 0.5);
            let (feet, standing) = (sim.players[slot].player.pos, sim.players[slot].render_rooms.clone());
            assert_eq!(sim.view_rooms(sim.eye(slot), None).0, Vec::<u32>::new());
            for hint in std::iter::once(None).chain((0..sim.level.rooms.rooms.len()).map(Some)) {
                assert_eq!(sim.standing_rooms(feet, hint).0, standing, "at {feet:?} after room {hint:?}");
            }
            sim.remove_player(slot);
        }
    }

    fn kit_of(items: &[(crate::equipment::GrenadeDef, u32)]) -> Vec<(Rc<crate::equipment::GrenadeDef>, u32)> {
        items.iter().map(|(d, n)| (Rc::new(d.clone()), *n)).collect()
    }

    fn mixed() -> Sim {
        use crate::equipment::GrenadeDef;
        let mut sim = demo();
        sim.equip(0, &kit_of(&[(GrenadeDef::flashbang(), 2), (GrenadeDef::frag(), 1)]));
        sim
    }

    fn the_one_out(sim: &Sim) -> (String, u32) {
        (sim.players[0].gear.def().name.clone(), sim.players[0].grenades_left)
    }

    #[test]
    fn the_grenade_key_takes_out_the_kits_first_grenade_and_again_steps_to_the_next_type() {
        let mut sim = mixed();
        assert!(!sim.players[0].equipped_grenade);
        sim.tick(&[Input { grenade: true, ..holding() }], TICK);
        assert!(sim.players[0].equipped_grenade);
        assert_eq!(the_one_out(&sim), ("Flashbang".to_string(), 2));
        sim.tick(&[holding()], TICK);
        sim.tick(&[Input { grenade: true, ..holding() }], TICK);
        assert_eq!(the_one_out(&sim), ("FragGrenade".to_string(), 1));
        // Round again, and each type keeps its own count
        sim.tick(&[holding()], TICK);
        sim.tick(&[Input { grenade: true, ..holding() }], TICK);
        assert_eq!(the_one_out(&sim), ("Flashbang".to_string(), 2));
        assert_eq!(sim.players[0].grenade_counts(), [2, 1]);
        // Putting it away and taking one out again starts from the first
        sim.tick(&[holding()], TICK);
        sim.tick(&[Input { grenade: true, ..holding() }], TICK);
        sim.tick(&[holding()], TICK);
        sim.tick(&[Input { gun: true, ..holding() }], TICK);
        assert!(!sim.players[0].equipped_grenade);
        sim.tick(&[Input { grenade: true, ..holding() }], TICK);
        assert_eq!(the_one_out(&sim).0, "Flashbang");
    }

    // A report: "smoke grenades are popping in the air and not smoking when dropped": with the cloud
    // on, a smoke grenade whose fuse has run out waits to land, and smokes where it lies
    #[test]
    fn a_smoke_grenade_with_the_cloud_on_lands_before_it_smokes() {
        let mut sim = demo();
        sim.smoke_cloud = true;
        let by = sim.occupant(0);
        let smoke = Rc::new(crate::equipment::GrenadeDef::smoke());
        sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 300.0, 0.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: false }, owner: 0, by, side: None, def: Some(smoke), room: None });
        // Falling: nothing yet, no blast either
        let events = sim.tick(&[holding()], TICK);
        assert!(sim.smoke.is_empty() && !events.iter().any(|e| matches!(e, Event::Smoke { .. } | Event::Blast { .. })));
        assert_eq!(sim.thrown.len(), 1);
        let events = run(&mut sim, &holding(), 3.0);
        assert!(events.iter().any(|e| matches!(e, Event::Smoke { .. })));
        assert!(!events.iter().any(|e| matches!(e, Event::Blast { .. })));
        assert!(sim.thrown.is_empty());
        // Where it lay: the cloud's middle is its lift above the floor, not up in the air
        assert_eq!(sim.smoke.len(), 1);
        assert!(sim.smoke[0].pos[1] < grenade::SMOKE_LIFT + 20.0, "{:?}", sim.smoke[0].pos);
    }

    // A report: "frag grenades are acting like stuns" (the grenade-and-back card): cycling from the
    // flashbang to the frag must throw a frag, which blasts and does not flash
    #[test]
    fn the_frag_the_key_cycles_to_goes_off_as_a_frag_and_not_as_a_flash() {
        let mut sim = mixed();
        sim.players[0].look = (0, 0);
        sim.tick(&[Input { grenade: true, ..holding() }], TICK);
        sim.tick(&[holding()], TICK);
        sim.tick(&[Input { grenade: true, ..holding() }], TICK);
        assert_eq!(the_one_out(&sim).0, "FragGrenade");
        let mut events = sim.tick(&[Input { fire: true, ..holding() }], TICK);
        events.extend(run(&mut sim, &Input { fire: true, ..holding() }, 0.5));
        events.extend(run(&mut sim, &holding(), 5.0));
        let count = |f: fn(&Event) -> bool| events.iter().filter(|e| f(e)).count();
        assert_eq!((count(|e| matches!(e, Event::Blast { .. })), count(|e| matches!(e, Event::Flash { .. }))), (1, 0));
    }

    // A frag that kills a man leaves him incapacitated for his hit line, whatever its samples'
    // chart effects said, as rr has had every blast kill
    #[test]
    fn a_frag_kill_is_heard_as_incapacitated() {
        let Ok(ecm) = crate::ecm::read(std::path::Path::new("data/kit/ecm.txt")) else {
            eprintln!("SKIPPED: no data/kit/ecm.txt, so a frag kill's hit state is not checked");
            return;
        };
        let mut kills = 0;
        for seed in 0..60u64 {
            let mut sim = demo();
            sim.ecm = ecm.clone();
            sim.respawn = false;
            sim.rng = seed * 7919 + 1;
            let feet = sim.players[0].player.pos;
            let by = sim.occupant(0);
            sim.thrown.push(Thrown { grenade: Grenade { pos: [feet[0], feet[1] + 100.0, feet[2]], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: Some(Rc::new(crate::equipment::GrenadeDef::frag())), room: None });
            sim.tick(&[holding()], TICK);
            if sim.players[0].respawn_at.is_some() {
                kills += 1;
                assert_eq!(sim.hits_taken, vec![(0, crate::voice::HitState::Incapacitated)], "seed {seed}");
            }
        }
        assert!(kills > 0, "a frag at the feet kills");
    }

    /// How many of 60 games, each with a seed of its own, a frag `meters` from player 0 kills them,
    /// and the most health it left a survivor short of (the game's explosion chart, or none)
    fn frag_on_player(meters: f32, god: bool) -> Option<(usize, f32)> {
        let ecm = crate::ecm::read(std::path::Path::new("data/kit/ecm.txt")).ok()?;
        let (mut dead, mut worst) = (0, 0.0f32);
        for seed in 0..60u64 {
            let mut sim = demo();
            sim.ecm = ecm.clone();
            sim.god = god;
            sim.respawn = false;
            sim.rng = seed * 7919 + 1;
            let feet = sim.players[0].player.pos;
            let by = sim.occupant(0);
            sim.thrown.push(Thrown { grenade: Grenade { pos: [feet[0], feet[1] + 100.0, feet[2] + meters * 100.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: Some(Rc::new(crate::equipment::GrenadeDef::frag())), room: None });
            sim.tick(&[holding()], TICK);
            if sim.players[0].respawn_at.is_some() {
                dead += 1;
            } else {
                worst = worst.max(PLAYER_HP - sim.players[0].hp);
            }
        }
        Some((dead, worst))
    }

    // The original's chart (kit/ecm.txt, Grenade record, no armour): each of a person's three sample
    // points rolls for itself, and an incapacitated or dead result ends a player. Per sample at 0.5 m
    // 93% are one or the other, at 2 m 85%, at 4 m 50%, at 8 m none (only a 5% wound, 20 health).
    #[test]
    fn a_frag_hurts_the_player_by_the_charts_odds_at_half_two_four_and_eight_meters() {
        let Some(half) = frag_on_player(0.5, false) else { eprintln!("SKIPPED: no game data"); return };
        let (two, four, eight) = (frag_on_player(2.0, false).unwrap(), frag_on_player(4.0, false).unwrap(), frag_on_player(8.0, false).unwrap());
        assert!(half.0 >= 58 && two.0 >= 56, "{half:?} {two:?}");
        assert!((40..=58).contains(&four.0), "{four:?}");
        // Eight meters: wounds at most (three samples of 20), never a death
        assert!(eight.0 == 0 && eight.1 <= 60.0, "{eight:?}");
    }

    #[test]
    fn a_god_is_not_hurt_by_a_frag_at_any_range() {
        let Some((dead, worst)) = frag_on_player(0.5, true) else { return };
        assert_eq!((dead, worst), (0, 0.0));
    }

    #[test]
    fn a_player_with_one_kind_stays_with_it_when_the_key_is_pressed_again() {
        use crate::equipment::GrenadeDef;
        let mut sim = demo();
        sim.equip(0, &kit_of(&[(GrenadeDef::flashbang(), 3)]));
        for _ in 0..2 {
            sim.tick(&[Input { grenade: true, ..holding() }], TICK);
            sim.tick(&[holding()], TICK);
        }
        assert_eq!((the_one_out(&sim), sim.players[0].equipped_grenade), (("Flashbang".to_string(), 3), true));
    }

    #[test]
    fn a_player_with_no_kit_has_the_frag_grenades_the_loadout_counts() {
        let mut sim = demo();
        sim.tick(&[Input { grenade: true, ..holding() }], TICK);
        assert_eq!((the_one_out(&sim), sim.players[0].grenade_label()), (("FragGrenade".to_string(), 3), None));
        assert_eq!(sim.players[0].gear.class(), crate::equipment::Class::Frag);
    }

    #[test]
    fn a_thrown_flashbang_flashes_and_harms_no_one_and_the_count_is_its_own() {
        let mut sim = mixed();
        sim.players[0].look = (0, 0);
        let mut events = sim.tick(&[Input { grenade: true, fire: true, ..holding() }], TICK);
        events.extend(run(&mut sim, &Input { fire: true, ..holding() }, 0.5));
        events.extend(run(&mut sim, &holding(), 5.0));
        let count = |f: fn(&Event) -> bool| events.iter().filter(|e| f(e)).count();
        assert_eq!(count(|e| matches!(e, Event::Flash { .. })), 1);
        assert_eq!(count(|e| matches!(e, Event::Blast { .. })), 0);
        assert_eq!(count(|e| matches!(e, Event::PlayerBlast { .. })), 0);
        assert_eq!(sim.players[0].grenade_counts(), [1, 1]);
        assert_eq!(sim.players[0].hp, PLAYER_HP);
        assert!(sim.thrown.is_empty());
    }

    #[test]
    fn a_flashbang_blinds_a_player_who_looks_at_it_twice_as_long_as_one_who_does_not_and_far_off_not_at_all() {
        use crate::equipment::GrenadeDef;
        let secs = |at: V3| -> Option<(f32, f32)> {
            let mut sim = demo();
            sim.players[0].look = (0, 0);
            let by = sim.occupant(0);
            let def = Some(Rc::new(GrenadeDef::flashbang()));
            sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None });
            let events = sim.tick(&[holding()], TICK);
            assert!(events.iter().any(|e| matches!(e, Event::Flash { .. })));
            events.iter().find_map(|e| match e { Event::PlayerFlash { seconds, whiteout, .. } => Some((*seconds, *whiteout)), _ => None })
        };
        // The player, at z -350, faces +z: one went off 4.5 m ahead, one 2.5 m behind, one 8 m ahead
        // (past the dazed range) and one 15.5 m ahead (past the stunned range)
        let (ahead, behind, middle, past) = (secs([0.0, 100.0, 100.0]), secs([0.0, 100.0, -600.0]), secs([0.0, 100.0, 450.0]), secs([0.0, 100.0, 1200.0]));
        let weak = grenade::BLIND_SECONDS * grenade::WEAK_SHARE;
        assert_eq!(ahead, Some((grenade::BLIND_SECONDS, grenade::BLIND_SECONDS)));
        // Behind the player it only rings: no white view
        assert_eq!(behind, Some((weak, 0.0)));
        assert_eq!(middle, Some((weak, weak)));
        assert_eq!(past, None);
    }

    // A player's look turns the other way about from a character's (a player at yaw 90 faces -x,
    // as the ladders and the sensor have it): a flashbang off to the player's left or right is
    // looked at only on the side the player faces, not its mirror
    #[test]
    fn a_flashbang_to_the_side_a_player_faces_is_looked_at_and_its_mirror_is_not() {
        use crate::equipment::GrenadeDef;
        let whiteout = |yaw: f32, at: V3| -> Option<f32> {
            let mut sim = demo();
            let mut face = holding();
            face.set_look(yaw, 0.0);
            sim.tick(&[face], TICK);
            let by = sim.occupant(0);
            let def = Some(Rc::new(GrenadeDef::flashbang()));
            let feet = sim.players[0].player.pos;
            let at = [feet[0] + at[0], 100.0, feet[2] + at[2]];
            sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None });
            let events = sim.tick(&[face], TICK);
            events.iter().find_map(|e| match e { Event::PlayerFlash { whiteout, .. } => Some(*whiteout), _ => None })
        };
        // Facing -x (yaw 90): one 3 m off along -x is looked at, one along +x is behind
        assert!(whiteout(90.0, [-300.0, 0.0, 0.0]).is_some_and(|w| w > 0.0));
        assert_eq!(whiteout(90.0, [300.0, 0.0, 0.0]), Some(0.0));
        // ...and facing +x (yaw 270) the other way about
        assert!(whiteout(270.0, [300.0, 0.0, 0.0]).is_some_and(|w| w > 0.0));
        assert_eq!(whiteout(270.0, [-300.0, 0.0, 0.0]), Some(0.0));
    }

    // "Looked at" is within half the viewer's own field of view: the normal view of 1.8 radians
    // (103 degrees), so half is about 51.6 degrees either side of where the player faces
    #[test]
    fn a_flashbang_is_looked_at_within_half_the_normal_view_and_not_beyond() {
        use crate::equipment::GrenadeDef;
        let whiteout = |off: f32| -> Option<f32> {
            let mut sim = demo();
            let mut face = holding();
            face.set_look(0.0, 0.0);
            sim.tick(&[face], TICK);
            let by = sim.occupant(0);
            let def = Some(Rc::new(GrenadeDef::flashbang()));
            let feet = sim.players[0].player.pos;
            // Facing +z at yaw 0; `off` degrees round toward -x (a player's left at yaw 0)
            let (s, c) = off.to_radians().sin_cos();
            let at = [feet[0] - s * 300.0, 100.0, feet[2] + c * 300.0];
            sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None });
            let events = sim.tick(&[face], TICK);
            events.iter().find_map(|e| match e { Event::PlayerFlash { whiteout, .. } => Some(*whiteout), _ => None })
        };
        assert!(whiteout(48.0).is_some_and(|w| w > 0.0), "48 degrees off is within the view");
        assert!(whiteout(-48.0).is_some_and(|w| w > 0.0));
        assert_eq!(whiteout(56.0), Some(0.0), "56 degrees off is past it");
        assert_eq!(whiteout(-56.0), Some(0.0));
    }

    // ---- A flashbang reaches people as the original's does (`Sim::original_flash`, version 56) ----

    /// The demo room made a flash space of `space`, a player standing in it at `feet` facing +z
    fn flash_room_sim(space: crate::map::FlashSpace, original: bool, feet: V3) -> Sim {
        let mut map = crate::demo::map();
        map.rooms.rooms[0].flash_space = space;
        let level = Rc::new(map);
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player(feet);
        sim.players[0].look = (0, 0);
        sim.original_flash = original;
        sim
    }

    /// What the player gets of a flashbang that goes off at `at`: (ringing seconds, white-out and
    /// afterimage seconds), or none when no flash reaches them at all
    fn flash_felt(sim: &mut Sim, at: V3, yaw: f32) -> Option<(f32, f32)> {
        use crate::equipment::GrenadeDef;
        let by = sim.occupant(0);
        let def = Some(Rc::new(GrenadeDef::flashbang()));
        sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None });
        let mut face = holding();
        face.set_look(yaw, 0.0);
        let events = sim.tick(&[face], TICK);
        assert!(events.iter().any(|e| matches!(e, Event::Flash { .. })));
        events.iter().find_map(|e| match e { Event::PlayerFlash { seconds, whiteout, .. } => Some((*seconds, *whiteout)), _ => None })
    }

    // An operative takes one level less: a strong flash feels as the weak one did, a weak one is not
    // felt at all (no ringing, no daze). In an open room the player's facing sets strong or weak.
    #[test]
    fn an_operative_feels_a_flash_one_level_less_and_the_weak_one_not_at_all() {
        use crate::map::FlashSpace::Open;
        let weak = grenade::BLIND_SECONDS * grenade::WEAK_SHARE;
        let ahead = |meters: f32| [0.0, 100.0, -350.0 + meters * 100.0];
        // 3 m ahead, looked at: strong, felt as weak, with the afterimage and the dark of the strong
        assert_eq!(flash_felt(&mut flash_room_sim(Open, true, [0.0, 0.0, -350.0]), ahead(3.0), 0.0), Some((weak, grenade::BLIND_SECONDS)));
        // 1 m behind: weak (within the dazed range but not looked at), felt not at all, and no afterimage
        assert_eq!(flash_felt(&mut flash_room_sim(Open, true, [0.0, 0.0, -350.0]), [0.0, 100.0, -450.0], 0.0), None);
        // 8 m ahead, looked at: weak, not felt, but looked at with nothing in the way: the afterimage alone
        assert_eq!(flash_felt(&mut flash_room_sim(Open, true, [0.0, 0.0, -350.0]), ahead(8.0), 0.0), Some((0.0, weak)));
        // The old rule, before version 56: the same three
        assert_eq!(flash_felt(&mut flash_room_sim(Open, false, [0.0, 0.0, -350.0]), ahead(3.0), 0.0), Some((grenade::BLIND_SECONDS, grenade::BLIND_SECONDS)));
        assert_eq!(flash_felt(&mut flash_room_sim(Open, false, [0.0, 0.0, -350.0]), [0.0, 100.0, -450.0], 0.0), Some((weak, 0.0)));
        assert_eq!(flash_felt(&mut flash_room_sim(Open, false, [0.0, 0.0, -350.0]), ahead(8.0), 0.0), Some((weak, weak)));
    }

    // 9 m off to the side of a player who does not look at it, in each kind of room
    #[test]
    fn a_flash_in_a_small_room_reaches_everyone_and_in_an_enclosed_one_whoever_is_in_range() {
        use crate::map::FlashSpace::{Enclosed, Open, Small};
        let weak = grenade::BLIND_SECONDS * grenade::WEAK_SHARE;
        let side = |space, original| flash_felt(&mut flash_room_sim(space, original, [-450.0, 0.0, -400.0]), [450.0, 100.0, -400.0], 0.0);
        // Small: strong whoever they face, felt as weak; not looked at, so no afterimage
        assert_eq!(side(Small, true), Some((weak, 0.0)));
        // Enclosed: 9 m is past the dazed range and within the stunned: weak, not felt
        assert_eq!(side(Enclosed, true), None);
        // Open: not looked at, so nothing past the dazed range
        assert_eq!(side(Open, true), None);
        // Before version 56 the stunned range alone gave the weak level, whatever the room
        for space in [Small, Enclosed, Open] {
            assert_eq!(side(space, false), Some((weak, 0.0)), "{space:?}");
        }
        // 3 m off to the side, not looked at: within the dazed range, strong in a small or enclosed room
        let near = |space| flash_felt(&mut flash_room_sim(space, true, [-450.0, 0.0, -400.0]), [-150.0, 100.0, -400.0], 0.0);
        assert_eq!((near(Small), near(Enclosed), near(Open)), (Some((weak, 0.0)), Some((weak, 0.0)), None));
    }

    // Ours (`Sim::hostage_flash`): a conscious hostage takes the flash as a terrorist does, at the same
    // level; a downed one nothing; and without the setting (the original's) none at all
    const HOSTAGES_ONLY: &str = "HUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION VC_GEN_HOSTAGE_KILLED\nHAS_BEEN_KILLED 1\nNUMBER 1\nRESULT FAILURE\n";

    /// The open demo room with a hostage standing at its middle facing +z, and how long the flash
    /// that goes off at `at` leaves it stunned (seconds from now)
    fn hostage_stunned(setting: bool, original: bool, down: bool, at: V3) -> f32 {
        use crate::equipment::GrenadeDef;
        let mut sim = flash_room_sim(crate::map::FlashSpace::Open, original, [0.0, 0.0, -350.0]);
        sim.npcs.push(crate::sim::characters::Npc { pos: [0.0; 3], stance: Some(crate::mission::Stance::Stand), name: "Hostage1".into(), ..Default::default() });
        sim.start_rules(rules::MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::parse(HOSTAGES_ONLY), vec![rules::Role::Hostage], None));
        sim.hostage_flash = setting;
        if down {
            sim.npcs[0].health.state = crate::combat::NpcState::Dead { motion: "x", start: 0.0 };
        }
        let by = sim.occupant(0);
        let def = Some(Rc::new(GrenadeDef::flashbang()));
        sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None });
        let events = sim.tick(&[holding()], TICK);
        assert!(events.iter().any(|e| matches!(e, Event::Flash { .. })));
        (sim.npcs[0].stunned_until - sim.time).max(0.0)
    }

    #[test]
    fn a_flash_stuns_a_conscious_hostage_only_with_the_hostage_flash_setting() {
        use crate::sim::original_ai::{stun_length, StunSource};
        let strong = stun_length(StunSource::Flash, 2) + stun_length(StunSource::Flash, 1);
        let weak = stun_length(StunSource::Flash, 1);
        // 3 m ahead of it, looked at: the strong level (dazed, then stunned); 1 m behind it: the weak one
        let (ahead, behind) = ([0.0, 100.0, 300.0], [0.0, 100.0, -100.0]);
        assert!((hostage_stunned(true, true, false, ahead) - strong).abs() < 0.1);
        assert!((hostage_stunned(true, true, false, behind) - weak).abs() < 0.1);
        // The original's: the setting off leaves it alone, and the setting needs the original's flash
        assert_eq!(hostage_stunned(false, true, false, ahead), 0.0);
        assert_eq!(hostage_stunned(true, false, false, ahead), 0.0);
        // A hostage who is down is stunned by nothing, either way
        assert_eq!(hostage_stunned(true, true, true, ahead), 0.0);
        assert_eq!(hostage_stunned(false, true, true, ahead), 0.0);
    }

    // Another room, reached through a doorway within 13 m: the portal's nearest point to the blast
    // decides which rooms the flash walks into
    fn two_rooms() -> Sim {
        use crate::map::{Portal, Room, Vertex};
        let mut map = crate::demo::map();
        // A room standing inside the first, the half of it from x = 200 on, with its doorway there
        let mut second: Room = map.rooms.rooms[0].clone();
        second.section_id = 2;
        second.section_name = "2".to_string();
        for b in second.sherman_levels.iter_mut().flat_map(|l| &mut l.tm_with_aabb) {
            b.aabb = [200.0, 0.0, -500.0, 500.0, 300.0, 500.0];
        }
        map.rooms.rooms.push(second);
        let at = |y: f32, z: f32| Vertex { x: 200.0, y, z };
        map.portals.portals.push(Portal { id: 1, name: "1".to_string(), coordinates: vec![at(0.0, -500.0), at(0.0, 500.0), at(300.0, 500.0), at(300.0, -500.0)], room: 1, opposite_room: 2 });
        let level = Rc::new(map);
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([300.0, 0.0, -400.0]);
        sim.players[0].look = (0, 0);
        sim.original_flash = true;
        sim
    }

    // An operative the AI plays (a teammate) takes the player's level, one less: strong -> stunned
    // for a second, weak -> nothing. Slot 1 stands 9 m from the flash
    fn teammate_flash(space: crate::map::FlashSpace, original: bool, proof: bool) -> (Sim, Vec<f32>) {
        use crate::equipment::GrenadeDef;
        let mut sim = flash_room_sim(space, original, [0.0, 0.0, -350.0]);
        sim.add_player([-450.0, 0.0, -400.0]);
        sim.players[1].ai_played = true;
        sim.players[1].flash_proof = proof;
        let by = sim.occupant(0);
        let def = Some(Rc::new(GrenadeDef::flashbang()));
        sim.thrown.push(Thrown { grenade: Grenade { pos: [450.0, 100.0, -400.0], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None });
        let mut seen = Vec::new();
        for _ in 0..80 {
            sim.tick(&[holding(), holding()], TICK);
            seen.push(if sim.operative_stunned(1) { 1.0 } else { 0.0 });
        }
        (sim, seen)
    }

    #[test]
    fn a_teammate_a_strong_flash_reaches_is_stunned_for_one_second_then_clear() {
        let (_, seen) = teammate_flash(crate::map::FlashSpace::Small, true, false);
        // A small room: strong for everyone, so stunned (one level less) at once
        assert_eq!(seen[1], 1.0);
        let ticks = seen.iter().filter(|&&s| s > 0.0).count() as f32;
        assert!((ticks * TICK - original_ai::OPERATIVE_STUN_SECONDS).abs() < 0.1, "stunned {} s", ticks * TICK);
        assert_eq!(*seen.last().unwrap(), 0.0);
    }

    #[test]
    fn a_teammate_a_weak_flash_reaches_is_not_stunned() {
        // An enclosed room, 9 m off: the weak level, which an operative takes as nothing
        let (_, seen) = teammate_flash(crate::map::FlashSpace::Enclosed, true, false);
        assert!(seen.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn a_flash_proof_teammate_or_the_old_rule_stuns_no_one() {
        let (_, seen) = teammate_flash(crate::map::FlashSpace::Small, true, true);
        assert!(seen.iter().all(|&s| s == 0.0));
        let (_, seen) = teammate_flash(crate::map::FlashSpace::Small, false, false);
        assert!(seen.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn a_flash_walks_through_the_doorways_within_its_range_into_other_rooms() {
        let sim = two_rooms();
        let (inside, beside) = ([-100.0, 100.0, 0.0], [190.0, 100.0, 0.0]);
        assert_eq!(sim.flash_room(inside, None), Some(1));
        assert_eq!(sim.flash_room([300.0, 100.0, 0.0], None), Some(2));
        // The doorway is 300 from one and 10 from the other: a flash with a range of 200 units reaches
        // the second room from the nearer only
        assert_eq!(sim.flash_walk(1, inside, 1300.0), vec![1, 2]);
        assert_eq!(sim.flash_walk(1, inside, 200.0), vec![1]);
        assert_eq!(sim.flash_walk(1, beside, 200.0), vec![1, 2]);
    }

    #[test]
    fn a_flash_in_another_room_gives_the_strong_level_within_the_dazed_range_whichever_way_they_face() {
        let weak = grenade::BLIND_SECONDS * grenade::WEAK_SHARE;
        // The flash goes off at x = -100 in the first room; the player stands at x = 300 in the second,
        // 4 m off, with their back to it: strong, felt as weak, and not looked at
        assert_eq!(flash_felt(&mut two_rooms(), [-100.0, 100.0, -400.0], 0.0), Some((weak, 0.0)));
        // Facing it (toward -x): looked at, with nothing in the way, so the afterimage too
        let mut sim = two_rooms();
        assert_eq!(flash_felt(&mut sim, [-100.0, 100.0, -400.0], 90.0), Some((weak, grenade::BLIND_SECONDS)));
        // The room the flash went off in is the one that counts: one in the second room reaches the
        // first room's player the same way (they stand 4 m from it)
        let mut sim = two_rooms();
        sim.players[0].player.pos = [-100.0, 0.0, -400.0];
        assert_eq!(flash_felt(&mut sim, [300.0, 100.0, -400.0], 0.0), Some((weak, 0.0)));
    }

    #[test]
    fn a_dead_players_grenades_come_back_with_them_each_kind_full() {
        let mut sim = mixed();
        sim.players[0].grenades_left = 0;
        sim.players[0].gear.items[0].left = 0;
        let gear = sim.players[0].grenade_kit();
        assert_eq!(gear.iter().map(|g| g.1).collect::<Vec<_>>(), [2, 1]);
        sim.respawn(0);
        assert_eq!(sim.players[0].grenade_counts(), [2, 1]);
    }

    /// The training level's door-breaching room, with a player in it carrying `gun`; None
    /// without the game's data
    fn breaching_room(gun: Rc<crate::weapon::Weapon>) -> Option<Sim> {
        if !std::path::Path::new("data/mission").is_dir() {
            return None;
        }
        let file = crate::mission::named("m00_fm_door_breaching", crate::mission::Difficulty::Medium).expect("the training mission");
        let level = Rc::new(crate::map::read(&crate::mission::map_of(&file).expect("its level")).expect("it reads"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.god = true;
        sim.add_player([33000.0, 32777.0, 31800.0]);
        sim.arm(0, &[(gun, 3)]);
        Some(sim)
    }

    fn pump_shotgun() -> Rc<crate::weapon::Weapon> {
        let text = "ST_EQP_SHOT\n\"i.rsb\"\n\"a.rsb\"\n7\n1\n1\t1\t0\t0\n\"s.wav\"\n\"NONE\"\n\"NONE\"\n\"r.wav\"\n\"m.wav\"\n\"NONE\"\n\"long arm\"\n\"shotgun\"\n\"long arm\"\n\"rsw_shotgun.qob\"\n0.00\t-76.00\t11.00\n1.00\n1\n\"12ga. 00 Buckshot\" 4\n\"12ga. 00 Buckshot\"\n2.33\n2.96\n7.38\n10.53\n18.09\n0.80\n2.89\n1.57\n0.33\n1\n1.25\n0\n31\n\"shotgun sight\"\n";
        Rc::new(crate::weapon::parse(text).unwrap())
    }

    const BREACH_DOOR: &str = "03_doorknobwooden02";

    fn knob_middle(sim: &Sim) -> V3 {
        let i = sim.doors.iter().position(|d| d.name == BREACH_DOOR).expect("the door");
        let (lo, hi) = sim.knobs[i].expect("it has a knob");
        [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0]
    }

    /// Fire one round from 150 units off the face of the door, at the point `at` of the leaf's
    /// own space; the door's number and the sim after
    fn fire_at_door(gun: Rc<crate::weapon::Weapon>, at: V3) -> Option<(usize, Sim)> {
        let mut sim = breaching_room(gun)?;
        let i = sim.doors.iter().position(|d| d.name == BREACH_DOOR)?;
        let target = sim.doors[i].place(at, 0.0);
        // The leaf is thin along its own x
        let normal = sim.doors[i].axes[0];
        let eye = [target[0] - normal[0] * 150.0, target[1], target[2] - normal[2] * 150.0];
        let dir = unit3([target[0] - eye[0], 0.0, target[2] - eye[2]]);
        let mut ev = Vec::new();
        sim.bullet(eye, dir, Shooter::Player(0), &mut ev);
        Some((i, sim))
    }

    #[test]
    fn a_shotgun_round_at_the_latch_of_a_training_door_swings_it_open() {
        let Some(sim) = breaching_room(pump_shotgun()) else { return };
        let (i, sim) = fire_at_door(pump_shotgun(), knob_middle(&sim)).unwrap();
        assert_eq!((sim.door_states[i].open, sim.door_states[i].opening), (1.0, true));
    }

    #[test]
    fn a_shot_anywhere_else_on_the_door_or_by_another_gun_leaves_it_shut() {
        let Some(sim) = breaching_room(pump_shotgun()) else { return };
        let knob = knob_middle(&sim);
        // High on the leaf, low, and by the hinge
        for at in [[0.0, 200.0, knob[2]], [0.0, 30.0, knob[2]], [0.0, knob[1], 20.0]] {
            let (i, sim) = fire_at_door(pump_shotgun(), at).unwrap();
            assert_eq!(sim.door_states[i].open, 0.0, "shot at {at:?}");
        }
        // A subgun at the latch does nothing
        let (i, sim) = fire_at_door(wpn(30, 600, "1\t1\t1\t1", "subgun", 2.5), knob).unwrap();
        assert_eq!(sim.door_states[i].open, 0.0);
    }

    #[test]
    fn a_breached_door_is_in_the_checksum() {
        let Some(shut) = breaching_room(pump_shotgun()) else { return };
        let (_, open) = fire_at_door(pump_shotgun(), knob_middle(&shut)).unwrap();
        assert_ne!(shut.checksum(), open.checksum());
    }

    /// A sim of the level at `map` with the player standing at `feet` facing `yaw`, settled in
    /// its rooms; None without the game data
    fn standing_in(map: &str, feet: V3, yaw: f32) -> Option<Sim> {
        let path = std::path::Path::new(map);
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let level = Rc::new(crate::map::read(path).expect("the level loads"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player(feet);
        let mut face = holding();
        face.set_look(yaw, 0.0);
        run(&mut sim, &face, 0.5);
        Some(sim)
    }

    /// Whether the player and someone standing at `feet` see each other, chest to chest, and
    /// whether a bullet the player fires at their chest flies into a room they are in
    fn in_sight_and_reach(sim: &Sim, feet: V3) -> (bool, bool, bool) {
        let p = &sim.players[0];
        let (eye, theirs) = (sim.eye(0), sim.line_rooms(p.player.pos, p.current_room));
        let body = [p.player.pos[0], p.player.pos[1] + 0.65 * sim.world.params().body_height(false), p.player.pos[2]];
        let (their_eye, chest) = ([feet[0], feet[1] + sim.world.params().eye_height, feet[2]], [feet[0], feet[1] + 90.0, feet[2]]);
        let rooms = sim.line_rooms(feet, None);
        let mut start = theirs.clone();
        start.extend(p.player_rooms.iter().chain(&p.render_rooms));
        let crossed = sim.flight(eye, unit3([chest[0] - eye[0], chest[1] - eye[1], chest[2] - eye[2]]), &start);
        (sim.line_clear(their_eye, &rooms, body, &theirs), sim.line_clear(eye, &theirs, chest, &rooms), rooms.iter().any(|r| crossed.contains(r)))
    }

    /// RM15 with its `.sht` loaded, the player at `feet`
    /// Audit (run by hand with --ignored, game data needed): on every level, every door heads open
    /// and reaches fully open, then heads shut and closes fully. Prints each one that does not.
    #[test]
    #[ignore]
    fn audit_every_door_opens_and_shuts_on_every_level() {
        let mut bad = Vec::new();
        let (mut levels, mut doors) = (0, 0);
        for (_, _, map) in crate::levels::list_levels() {
            let Some(&p) = crate::levels::find_mission_spawns(&map).first() else { continue };
            let Some(mut sim) = standing_in(&map.display().to_string(), p, 0.0) else { continue };
            levels += 1;
            doors += sim.doors.len();
            let face = holding();
            for i in 0..sim.doors.len() {
                sim.door_states[i].head(true);
            }
            // (each door takes the time its record gives; the slowest sets the wait)
            let wait = sim.doors.iter().map(|d| d.seconds).fold(0.0f32, f32::max) + 1.0;
            run(&mut sim, &face, wait);
            let open: Vec<f32> = sim.door_states.iter().map(|s| s.open).collect();
            for i in 0..sim.doors.len() {
                sim.door_states[i].head(false);
            }
            run(&mut sim, &face, wait);
            for (i, d) in sim.doors.iter().enumerate() {
                let shut = sim.door_states[i].open;
                if open[i] < 1.0 || shut > 0.0 {
                    bad.push(format!("{} {} open={:.2} shut={:.2}", map.display(), d.name, open[i], shut));
                }
            }
        }
        for b in &bad {
            eprintln!("AUDIT door {b}");
        }
        eprintln!("AUDIT doors: {levels} levels, {doors} doors, {} not opening or shutting fully", bad.len());
        assert!(bad.is_empty());
    }

    /// Audit (run by hand with --ignored, game data needed): on every level, every door used by a
    /// player standing 100 units out from its leaf on each side, looking at it, reaches fully open
    /// in its record's time. Lists the ones that do not, the ones the use was refused (locked by
    /// the mission) and the sides where no floor was found to stand on.
    #[test]
    #[ignore]
    fn audit_every_door_opens_when_used_from_each_side() {
        let (mut bad, mut refused, mut nowhere) = (Vec::new(), 0, 0);
        let (mut levels, mut uses) = (0, 0);
        for (_, _, map) in crate::levels::list_levels() {
            let Some(&p) = crate::levels::find_mission_spawns(&map).first() else { continue };
            let Some(mut sim) = standing_in(&map.display().to_string(), p, 0.0) else { continue };
            levels += 1;
            let face = holding();
            for i in 0..sim.doors.len() {
                let c = sim.doors[i].center(0.0);
                let n = sim.doors[i].normal();
                let flat = unit3([n[0], 0.0, n[2]]);
                for side in [1.0f32, -1.0] {
                    let (x, z) = (c[0] + flat[0] * 100.0 * side, c[2] + flat[2] * 100.0 * side);
                    let Some(y) = sim.world.ground_at(x, z, c[1] + 20.0).filter(|y| c[1] - y < 200.0) else { nowhere += 1; continue };
                    // Every door shut, the player put there
                    for k in 0..sim.door_states.len() {
                        sim.door_states[k] = crate::door::DoorState::default();
                    }
                    sim.players[0].player.pos = [x, y, z];
                    let eye = sim.eye(0);
                    let d = unit3([c[0] - eye[0], c[1] - eye[1], c[2] - eye[2]]);
                    if sim.door_refused(i).is_some() {
                        refused += 1;
                        continue;
                    }
                    uses += 1;
                    let mut ev = Vec::new();
                    sim.use_door(0, [d[0], d[1], -d[2]], &mut ev);
                    let heading = sim.door_states[i].opening;
                    let wait = sim.doors[i].seconds + 0.5;
                    run(&mut sim, &face, wait);
                    let open = sim.door_states[i].open;
                    if !heading || open < 0.999 {
                        let other = sim.door_states.iter().position(|s| s.opening).filter(|&k| k != i).map(|k| sim.doors[k].name.clone());
                        bad.push(format!("{} {} side {side}: {} open={open:.2}{}", map.display(), sim.doors[i].name, if heading { "heads open" } else { "use did not take it" }, other.map_or(String::new(), |o| format!(" (the use took {o})"))));
                    }
                }
            }
        }
        for b in &bad {
            eprintln!("AUDIT use {b}");
        }
        eprintln!("AUDIT door use: {levels} levels, {uses} uses, {} not fully open, {refused} refused, {nowhere} sides with no floor", bad.len());
    }

    fn rm15_at(feet: V3) -> Option<Sim> {
        let mut sim = standing_in("data/map/rm15/rm15.map", feet, 0.0)?;
        sim.load_ladder_walls(std::path::Path::new("data/map/rm15/rm15.map"));
        Some(sim)
    }

    /// The middle of RM15's portal `name`, and its unit normal turned toward `toward`
    fn rm15_portal(sim: &Sim, name: &str, toward: V3) -> (V3, V3) {
        let p = sim.level.portals.portals.iter().find(|p| p.name == name).expect(name);
        let c: Vec<V3> = p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect();
        let n = c.len() as f32;
        let mid = [0, 1, 2].map(|k| c.iter().map(|v| v[k]).sum::<f32>() / n);
        let (u, w) = ([0, 1, 2].map(|k| c[1][k] - c[0][k]), [0, 1, 2].map(|k| c[2][k] - c[0][k]));
        let mut normal = unit3([u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]]);
        if (0..3).map(|k| normal[k] * (toward[k] - mid[k])).sum::<f32>() < 0.0 {
            normal = normal.map(|v| -v);
        }
        (mid, normal)
    }

    /// How far past the plane of a window (through `mid`, its normal `n` pointing to the side the
    /// grenade came from) a grenade lobbed at it from 120 units before it, along the normal, ends
    /// half a second on; negative where it never crossed
    fn lobbed_through(sim: &mut Sim, mid: V3, n: V3) -> f32 {
        let from = [0, 1, 2].map(|k| mid[k] + n[k] * 120.0);
        let speed = 500.0;
        let t = 120.0 / speed;
        let vel = [-n[0] * speed, -n[1] * speed + grenade::GRAVITY * t / 2.0, -n[2] * speed];
        sim.thrown.clear();
        let by = Occupant { slot: usize::MAX, joined: 0 };
        sim.thrown.push(Thrown { grenade: Grenade { pos: from, vel, fuse: 9.0, spin: 0.0, at_rest: false }, owner: 0, by, side: None, def: None, room: None });
        sim.god = true;
        let mut deepest = f32::MIN;
        for _ in 0..(0.5 / TICK) as usize {
            sim.tick(&[Input::default()], TICK);
            if let Some(g) = sim.thrown.first().map(|t| t.grenade.pos) {
                deepest = deepest.max(-(0..3).map(|k| (g[k] - mid[k]) * n[k]).sum::<f32>());
            }
        }
        deepest
    }

    // A grenade keeps one room and goes into another only through a portal (`thrown_one_room`), so
    // the faces of a room no portal leads to do not stop it: RM15's window of room 104 onto the
    // yard holds a wall face of room 507 that stopped every grenade lobbed through it
    #[test]
    fn rm15s_windows_let_a_grenade_through_both_ways() {
        for (name, a, b) in [("ptw500_104", 500, 104), ("pw504_51", 504, 51), ("pw504_50", 504, 50)] {
            let Some(mut sim) = rm15_at([21047.0, 28527.0, 34220.1]) else { return };
            sim.portal_lines = true;
            sim.thrown_collision = true;
            sim.thrown_one_room = true;
            let p = sim.level.portals.portals.iter().find(|p| p.name == name).expect(name);
            let c: Vec<V3> = p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect();
            let mid = [0, 1, 2].map(|k| c.iter().map(|v| v[k]).sum::<f32>() / c.len() as f32);
            let (_, n) = rm15_portal(&sim, name, [mid[0] + 1.0, mid[1], mid[2] + 1.0]);
            for (side, flip) in [(a, 1.0), (b, -1.0)] {
                let n = n.map(|v| v * flip);
                let through = lobbed_through(&mut sim, mid, n);
                assert!(through > 20.0, "{name}: from room {side}, {through}");
            }
        }
    }

    /// Every window portal (a name starting "pw" or "ptw") of every level under data/map, its panes
    /// broken: a grenade lobbed at its middle from either side goes 20 units past it. Lists the ones
    /// it does not go through, with what it struck there, to be looked at one by one. Run by hand
    /// (`--ignored --nocapture`); with RR_AUDIT_OLD_ROOMS set, under the rule before version 65.
    #[test]
    #[ignore]
    fn audit_window_portals_pass_grenades_both_ways() {
        let Ok(dirs) = std::fs::read_dir("data/map") else { return };
        let mut maps: Vec<std::path::PathBuf> = dirs.flatten().map(|d| d.path())
            .filter(|d| d.file_name().and_then(|n| n.to_str()).is_some_and(|n| n == n.to_lowercase()))
            .filter_map(|d| { let n = d.file_name()?.to_str()?.to_string(); let f = d.join(format!("{n}.map")); f.exists().then_some(f) })
            .collect();
        maps.sort();
        let (mut tried, mut stuck) = (0, Vec::new());
        for map in maps {
            let Ok(level) = crate::map::read(&map) else { continue };
            let windows: Vec<String> = level.portals.portals.iter().map(|p| p.name.clone())
                .filter(|n| { let l = n.to_lowercase(); l.starts_with("pw") || l.starts_with("ptw") }).collect();
            if windows.is_empty() {
                continue;
            }
            let start = level.portals.portals.iter().find(|p| p.name == windows[0]).map(|p| [p.coordinates[0].x, p.coordinates[0].y, p.coordinates[0].z]).unwrap();
            let Some(mut sim) = standing_in(map.to_str().unwrap(), start, 0.0) else { continue };
            sim.load_ladder_walls(&map);
            sim.portal_lines = true;
            sim.thrown_collision = true;
            sim.thrown_one_room = std::env::var_os("RR_AUDIT_OLD_ROOMS").is_none();
            sim.glass_bounce = true;
            for i in 0..sim.panes.len() {
                sim.broken_at[i] = Some(0.0);
                let name = sim.panes[i].name.clone();
                sim.world.switch_off(&name);
            }
            for name in windows {
                let p = sim.level.portals.portals.iter().find(|p| p.name == name).unwrap();
                let c: Vec<V3> = p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect();
                let (pr, po) = (p.room, p.opposite_room);
                let mid = [0, 1, 2].map(|k| c.iter().map(|v| v[k]).sum::<f32>() / c.len() as f32);
                let (_, n) = rm15_portal(&sim, &name, [mid[0] + 1.0, mid[1], mid[2] + 1.0]);
                if n[1].abs() > 0.5 {
                    continue;
                }
                for flip in [1.0, -1.0] {
                    tried += 1;
                    let through = lobbed_through(&mut sim, mid, n.map(|v| v * flip));
                    if through <= 20.0 {
                        // What stops it on the line through the middle, and whether a bullet passes there
                        let nn = n.map(|v| v * flip);
                        let from = [0, 1, 2].map(|k| mid[k] + nn[k] * 120.0);
                        let dir = nn.map(|v| -v);
                        let g = sim.world.grenade_hit(from, dir, 240.0);
                        let what = g.as_ref().map_or("-".to_string(), |h| {
                            let m = h.material.and_then(|m| sim.level.materials.materials.get(m)).map_or("?", |m| m.filename.as_str());
                            format!("{m} room {:?} at {:.0}", h.room, h.dist - 120.0)
                        });
                        let bullet = sim.world.bullet_hit(from, dir, 240.0).map_or(f32::MAX, |h| h.dist);
                        // What it strikes near the window with the rooms it had there: its start room
                        // and what that room's portals lead to
                        let near = [0, 1, 2].map(|k| mid[k] + nn[k] * 20.0);
                        let own = sim.sht_floor_room(from).map_or("no start room".to_string(), |r| {
                            let solid = sim.visibility.solid_rooms(&sim.level, &[r], &[], &[near]);
                            sim.world.set_solid_rooms(Some(&solid));
                            let h = sim.world.grenade_hit(near, dir, 60.0);
                            sim.world.set_solid_rooms(None);
                            sim.applied_rooms = None;
                            h.map_or("clear".to_string(), |h| format!("{} room {:?} at {:.0} normal {:.1?}", h.material.and_then(|m| sim.level.materials.materials.get(m)).map_or("?", |m| m.filename.as_str()), h.room, h.dist - 20.0, h.normal))
                        });
                        let gunpass = g.as_ref().is_some_and(|h| bullet > h.dist + 1.0);
                        let span = |k: usize| c.iter().map(|v| v[k]).fold(f32::MIN, f32::max) - c.iter().map(|v| v[k]).fold(f32::MAX, f32::min);
                        let (wide, high) = (span(0).hypot(span(2)), span(1));
                        stuck.push(format!("{} {name} side {flip}: {through:.0} | {what} | bullets pass: {gunpass} | {wide:.0} x {high:.0}, {} named so | start room {:?}, portal rooms {} {} | near: {own}", map.display(), sim.level.portals.portals.iter().filter(|q| q.name == name).count(), sim.sht_floor_room(from), pr, po));
                    }
                }
            }
        }
        eprintln!("window audit: {tried} lobs, {} stopped", stuck.len());
        for s in &stuck {
            eprintln!("  {s}");
        }
    }

    #[test]
    fn a_view_starts_in_the_room_the_originals_floor_lookup_finds() {
        // The corridor mark: the feet are under the floor the lookup reads (27 below it), the eyes
        // over it, in room 202; the view started in 200 or 701 and half of it was black
        let Some(sim) = rm15_at([21507.6, 28500.4, 34882.4]) else { return };
        let (feet, eye) = ([21507.6, 28500.4, 34882.4], [21507.6, 28665.4, 34882.4]);
        assert_eq!(sim.sht_floor_room(feet), None);
        assert_eq!(sim.view_room(feet, eye, &[200]), Some(202));
        // The window's two marks, 160 under the eyes: the yard side is 500, the hut 104
        for (feet, room) in [([21047.0, 28532.0, 34220.0], 500), ([20957.0, 28532.0, 34251.0], 104)] {
            assert_eq!(sim.sht_floor_room(feet), Some(room), "{feet:?}");
            assert_eq!(sim.view_room(feet, [feet[0], feet[1] + 160.0, feet[2]], &[507]), Some(room), "{feet:?}");
        }
    }

    /// How far from `eye` a bullet fired by player 0 along `dir` strikes the level, and the room it
    /// started its walk in
    fn shot_end(sim: &mut Sim, eye: V3, dir: V3) -> Option<f32> {
        let mut ev = Vec::new();
        sim.bullet(eye, dir, Shooter::Player(0), &mut ev);
        ev.iter().find_map(|e| match e {
            Event::BulletHit { point, .. } => Some(dist3(eye, *point)),
            _ => None,
        })
    }

    #[test]
    fn a_shot_through_rm15s_window_goes_through_as_the_originals_ray_does() {
        // From the yard (room 500) in through the window of room 104: the original's ray ends on
        // 104's back wall, 529.0 out; room 507's outer wall, which stands in the opening, stopped
        // it 32 out before version 61
        let (feet, dir) = ([21047.0, 28527.0, 34220.1], unit3([-0.945, -0.209, 0.251]));
        let Some(mut sim) = rm15_at(feet) else { return };
        let eye = [feet[0], feet[1] + 165.0, feet[2]];
        sim.portal_lines = false;
        let old = shot_end(&mut sim, eye, dir).expect("a hit");
        assert!((old - 32.0).abs() < 3.0, "{old}");
        sim.portal_lines = true;
        assert_eq!(sim.portal_start(Shooter::Player(0), eye), Some(500));
        let new = shot_end(&mut sim, eye, dir).expect("a hit");
        assert!((new - 529.0).abs() < 8.0, "{new}");
        // The same from inside, out over the yard: the floor 1269.2 out
        let (feet, dir) = ([20957.0, 28527.0, 34251.0], unit3([0.979, -0.130, 0.157]));
        let Some(mut sim) = rm15_at(feet) else { return };
        let eye = [feet[0], feet[1] + 165.0, feet[2]];
        sim.portal_lines = true;
        assert_eq!(sim.portal_start(Shooter::Player(0), eye), Some(104));
        let out = shot_end(&mut sim, eye, dir).expect("a hit");
        assert!((out - 1269.2).abs() < 8.0, "{out}");
    }

    #[test]
    fn shot_one_room_starts_shots_in_a_single_room_for_players_and_ai() {
        let (feet, _) = ([21047.0, 28527.0, 34220.1], unit3([-0.945, -0.209, 0.251]));
        let Some(mut sim) = rm15_at(feet) else { return };
        sim.portal_lines = true;
        sim.eye_rooms = true;
        sim.shot_one_room = true;
        let eye = [feet[0], feet[1] + 165.0, feet[2]];
        let player_rooms = sim.shot_start_rooms(Shooter::Player(0), 500, eye);
        assert_eq!(player_rooms, vec![500]);
        // AI character at the same spot gets the exact same single start room
        sim.npcs.push(Npc { pos: [feet[0], feet[1] + 90.0, feet[2]], floor: feet[1], ..Npc::default() });
        let npc_idx = sim.npcs.len() - 1;
        let ai_rooms = sim.shot_start_rooms(Shooter::Character(npc_idx), 500, eye);
        assert_eq!(ai_rooms, player_rooms);
    }

    #[test]
    fn rm15s_automatic_door_stayed_shut_in_versions_61_and_62_and_opens_from_63() {
        let Some(mut sim) = rm15_at([23918.5, 28447.0, 33814.0]) else { return };
        let i = sim.doors.iter().position(|d| d.name == "420_adoorsealed03").expect("the sealed door");
        let mut face = holding();
        face.set_look(0.0, 0.0);
        sim.portal_lines = true;
        sim.adoors_open = false;
        sim.door_states[i].head(true);
        run(&mut sim, &face, 2.0);
        assert_eq!(sim.door_states[i].open, 0.0);
        assert!(sim.door_sealed(i));
        // Before version 61 it opens as any door does
        sim.portal_lines = false;
        sim.door_states[i].head(true);
        run(&mut sim, &face, 2.0);
        assert_eq!(sim.door_states[i].open, 1.0);
        // From version 63 it opens again
        sim.portal_lines = true;
        sim.adoors_open = true;
        assert!(!sim.door_sealed(i));
        sim.door_states[i].head(false);
        run(&mut sim, &face, 2.0);
        assert_eq!(sim.door_states[i].open, 0.0);
        sim.door_states[i].head(true);
        run(&mut sim, &face, 2.0);
        assert_eq!(sim.door_states[i].open, 1.0);
    }

    #[test]
    fn a_person_is_in_the_room_whose_floor_they_stand_on() {
        // BT02's garden path (room 403) is a thin slab at floor height, and the bigger garden
        // (404) overlaps its far end round a terrorist's waist
        if let Some(sim) = standing_in("data/map/BT02/bt02.map", [33182.0, 32767.0, 34924.0], 275.0) {
            assert!(sim.line_rooms([34387.0, 32765.0, 35029.0], None).contains(&403));
        }
        // citystreet_large's shed (room 7) inside the street's volume (room 1)
        if let Some(sim) = standing_in("data/map/m00/citystreet_large.map", [31577.5, 33187.0, 31682.1], -41.8) {
            assert!(sim.line_rooms([31850.0, 33187.0, 31982.0], None).contains(&7));
        }
    }

    #[test]
    fn through_bt02s_arch_a_terrorist_sees_the_player_and_a_bullet_reaches_him() {
        let Some(sim) = standing_in("data/map/BT02/bt02.map", [33182.0, 32767.0, 34924.0], 275.0) else { return };
        assert_eq!(in_sight_and_reach(&sim, [34387.0, 32765.0, 35029.0]), (true, true, true));
        // Inside the house beside the path, behind its wall, he is out of sight
        let (sees, seen, _) = in_sight_and_reach(&sim, [34128.0, 32764.0, 34467.0]);
        assert!(!sees && !seen);
    }

    // ZM01: a terrorist at (32663, 32670, 31294) killed a squad 4100-4600 units off, through the
    // gateway of 11_doorGate02, which was open. A terrorist there, after a player past the gate
    // where the last of them fell:
    // open, its own sight test sees them, it fires, and its shot's record says so and names the
    // gate; shut, the gate's leaf hides them and it does not fire. (Its sight is raised to 5000 so
    // it sees past the gate standing still; the mission's 4000 reaches there only a moving target.)
    #[test]
    fn on_zm01_a_terrorist_sees_and_fires_through_the_open_gate_and_not_the_shut_one() {
        let path = std::path::Path::new("data/map/ZM01/ZM01.MAP");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let shots = |open: bool| {
            let level = Rc::new(crate::map::read(path).unwrap());
            let world = CollisionWorld::from_map(&level, Params::default());
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let npc = characters::Npc {
                pos: [32663.0, 32670.0, 31294.0], floor: 32670.0, yaw: 82.0, stance: Some(crate::mission::Stance::Stand),
                mind: Some(terrorist::Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 5000.0, aim::MP5K, 30, 3)),
                ..Default::default()
            };
            let mut sim = Sim::new(level, world, config, None, vec![npc]);
            sim.add_player([37227.0, 32667.0, 31847.0]);
            sim.god = true;
            sim.trace_on = true;
            let gate = sim.doors.iter().position(|d| d.model.eq_ignore_ascii_case("11_doorgate02")).expect("the gate");
            if open {
                (sim.door_states[gate].open, sim.door_states[gate].opening) = (1.0, true);
                sim.world.set_door_open(gate, 1.0);
            }
            run(&mut sim, &holding(), 8.0);
            sim.trace.iter().filter_map(|t| match t {
                Trace::Shot { shooter: Actor::Npc(0), line, .. } => line.as_deref().cloned(),
                _ => None,
            }).collect::<Vec<Line>>()
        };
        let open = shots(true);
        assert!(!open.is_empty(), "through the open gate it fires");
        for line in &open {
            assert_eq!((line.aimed_at, line.knows, line.sight, line.sight_test), (Some(Actor::Player(0)), Some("seen"), Some("clear"), Some("ai")));
            assert!(line.passed.iter().any(|p| matches!(p, Passed::Door { name, open, .. } if name.eq_ignore_ascii_case("11_doorgate02") && *open == 1.0)), "{:?}", line.passed);
        }
        assert!(shots(false).is_empty(), "the shut gate hides them");
    }

    // mp07: from the upper floor (room 4), through its window, a terrorist on the stairs outside
    // (room 5) is in sight and reach, and he sees the player
    #[test]
    fn from_mp07s_upper_floor_a_terrorist_on_the_stairs_outside_is_in_sight_and_reach() {
        let Some(sim) = standing_in("data/map/mp07/mp07.map", [31800.0, 33005.0, 33396.0], 180.0) else { return };
        assert_eq!(in_sight_and_reach(&sim, [32167.0, 32985.0, 32213.0]), (true, true, true));
    }

    #[test]
    fn in_citystreets_shed_a_terrorist_across_the_room_is_in_sight_and_reach() {
        let Some(sim) = standing_in("data/map/m00/citystreet_large.map", [31577.5, 33187.0, 31682.1], -41.8) else { return };
        assert_eq!(in_sight_and_reach(&sim, [31850.0, 33187.0, 31982.0]), (true, true, true));
    }

    // The grenades cards' flashbang down rm05's ditch, where it lay when it went off: looked at
    // from where the card stands the player, with nothing in the way, so it leaves the afterimage
    #[test]
    fn a_flashbang_down_rm05s_ditch_is_looked_at_in_the_clear() {
        use crate::equipment::GrenadeDef;
        let Some(mut sim) = standing_in("data/map/rm05/rm05.map", [42060.0, 31967.0, 37460.0], 180.0) else { return };
        let at = [42038.0, 31972.0, 36502.0];
        let eye = sim.eye(0);
        let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
        let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let from_blast = sim.world.blast_hit(at, unit3([-d[0], -d[1], -d[2]]), dist);
        let from_eye = sim.world.blast_hit(eye, unit3(d), dist);
        let by = sim.occupant(0);
        let def = Some(Rc::new(GrenadeDef::flashbang()));
        sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None });
        let mut face = holding();
        face.set_look(180.0, 0.0);
        let events = sim.tick(&[face], TICK);
        let flash = events.iter().find_map(|e| match e { Event::PlayerFlash { seconds, whiteout, .. } => Some((*seconds, *whiteout)), _ => None });
        assert!(flash.is_some_and(|(_, whiteout)| whiteout > 0.0), "{flash:?}: from the blast {from_blast:?}, from the eye {from_eye:?}, {dist:.0} apart, eye {eye:?}, yaw {}", dequantize(sim.players[0].look.0));
    }

    /// rm05's trailer (room 20): its east wall is two faces 10 units apart, the inside's at x 22247
    /// and the outside's (room 104's) at x 22257, from z 27667 to 28777, from the ground outside
    /// (32067) to the roof (32482)
    const TRAILER_INSIDE: f32 = 22247.0;
    const TRAILER_OUTSIDE: f32 = 22257.0;

    /// Whether a grenade moving from `a` to `b` went through the trailer's east wall
    fn through_the_trailer_wall(a: V3, b: V3) -> bool {
        let mid = (TRAILER_INSIDE + TRAILER_OUTSIDE) / 2.0;
        if (a[0] < mid) == (b[0] < mid) {
            return false;
        }
        let t = (mid - a[0]) / (b[0] - a[0]);
        let (y, z) = (a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t);
        (27667.0..28777.0).contains(&z) && (32067.0..32482.0).contains(&y)
    }

    /// A frag grenade thrown from `from` along `dir` at `charge` (0..1) of the throw, the players
    /// standing where `sim` has them: where it was after each tick, and where it went off
    fn throw_and_watch(sim: &mut Sim, from: V3, dir: V3, charge: f32) -> (Vec<V3>, Option<V3>) {
        let by = sim.occupant(0);
        throw_by_and_watch(sim, by, from, dir, charge)
    }

    /// As `throw_and_watch`, thrown by `by` (a terrorist's is no player's slot)
    fn throw_by_and_watch(sim: &mut Sim, by: Occupant, from: V3, dir: V3, charge: f32) -> (Vec<V3>, Option<V3>) {
        sim.god = true;
        sim.thrown.push(Thrown { grenade: Grenade::thrown(from, unit3(dir), charge, [0.0; 3]).with_fuse(grenade::FRAG_FUSE), owner: 0, by, side: None, def: None, room: None });
        let mut path = vec![from];
        for _ in 0..((grenade::FRAG_FUSE + 0.5) / TICK) as usize {
            let events = sim.tick(&[Input::default()], TICK);
            let went_off = events.iter().find_map(|e| match e {
                Event::Log(l) => l.split("grenade went off at (").nth(1).map(|s| s.split(')').next().unwrap().split(',').map(|n| n.trim().parse::<f32>().unwrap()).collect::<Vec<f32>>()),
                _ => None,
            });
            if let Some(v) = went_off {
                return (path, Some([v[0], v[1], v[2]]));
            }
            path.extend(sim.thrown.first().map(|t| t.grenade.pos));
        }
        (path, None)
    }

    // The owner's report (rm05, a frag by the trailer's east wall, its scorch on both faces): the
    // grenade was a teammate's, thrown in at the trailer's west door. It crossed the trailer and
    // came to rest against the inside of the east wall, on the thrower's side. Thrown so here, it
    // strikes the inside of that wall and comes back off it, whoever stands where: the thrower in
    // the doorway, or only the player, outside to the west (room 7), as the round's record has them.
    #[test]
    fn a_frag_thrown_across_rm05s_trailer_comes_back_off_the_inside_of_its_east_wall() {
        for feet in [[21560.0, 32147.0, 28656.0], [21182.0, 32067.0, 28594.0]] {
            let Some(mut sim) = standing_in("data/map/rm05/rm05.map", feet, 90.0) else { return };
            for charge in [0.94, 1.0] {
                for lift in [0.0, 0.14, 0.3] {
                    let from = [21600.0, 32297.0, 28650.0];
                    let dir = [22246.0 - from[0], lift * 700.0, 27982.0 - from[2]];
                    let (path, blast) = throw_and_watch(&mut sim, from, dir, charge);
                    let near: Vec<String> = path.iter().filter(|p| p[0] > 22150.0).map(|p| format!("({:.1}, {:.1}, {:.1})", p[0], p[1], p[2])).collect();
                    println!("standing at {feet:?}, charge {charge} lift {lift}: went off at {blast:?}; by the wall: {}", near.join(" "));
                    let nearest = path.iter().map(|p| p[0]).fold(f32::MIN, f32::max);
                    assert!(nearest > TRAILER_INSIDE - 10.0 && nearest <= TRAILER_INSIDE, "nearest the wall at x {nearest}: {path:?}");
                    let blast = blast.expect("it went off");
                    assert!(blast[0] <= TRAILER_INSIDE && !through_the_trailer_wall(*path.last().unwrap(), blast), "went off past the wall's inside: {blast:?}");
                }
            }
        }
    }

    // Where the owner's grenade went off, against the inside of the trailer's east wall: its scorch
    // lies inside the trailer, and none of it on or past the wall's outside (the mark he saw there)
    #[test]
    fn the_scorch_of_the_frag_by_rm05s_trailer_wall_stays_inside_the_trailer() {
        let Some(mut sim) = standing_in("data/map/rm05/rm05.map", [21560.0, 32147.0, 28656.0], 90.0) else { return };
        sim.god = true;
        let by = sim.occupant(0);
        let c = [22246.0, 32148.0, 27982.0];
        sim.thrown.push(Thrown { grenade: Grenade { pos: c, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
        let events = sim.tick(&[Input::default()], TICK);
        let (point, normal) = events.iter().find_map(|e| match e { Event::Blast { point, normal, on_surface: true, .. } => Some((*point, *normal)), _ => None }).expect("a blast on a surface");
        let reach = sim.world.local_raycaster(point, crate::impact::SCORCH_SIZE);
        let mark = crate::impact::Decal::scorch(point, normal, crate::impact::SCORCH_SIZE, 0, 0.3).laid_on(&*reach);
        let cell = crate::impact::SCORCH_SIZE / crate::impact::COVER_CELLS as f32;
        let mut farthest = f32::MIN;
        mark.each_piece(|c, _| farthest = c.iter().map(|p| p[0]).fold(farthest, f32::max));
        println!("went off at {c:?}: the scorch on {point:?}, facing {normal:?}, drawn to x {farthest}");
        assert!(farthest > TRAILER_INSIDE - 2.0 * cell && farthest <= TRAILER_INSIDE + 0.01, "drawn to x {farthest}");
    }

    // However hard and whichever way it is thrown at the trailer's east wall, from either side, a
    // grenade never passes through it
    #[test]
    fn no_frag_goes_through_rm05s_trailer_wall_from_either_side() {
        // Outside, where the owner stood to look at the scorch (room 104), and inside the trailer
        for (feet, from, toward) in [([22298.0, 32067.0, 27960.7], [22285.0, 32177.0, 27960.0], -1.0f32), ([22100.0, 32147.0, 28200.0], [22110.0, 32297.0, 28200.0], 1.0)] {
            let Some(mut sim) = standing_in("data/map/rm05/rm05.map", feet, 90.0) else { return };
            let mut thrown = 0;
            for charge in [0.0, 0.5, 0.94, 1.0] {
                for yaw in (-6..=6).map(|k| (k as f32 * 10.0).to_radians()) {
                    for up in [-0.6, -0.3, 0.0, 0.14, 0.3, 0.6] {
                        let dir = [toward * yaw.cos(), up, yaw.sin()];
                        let (path, blast) = throw_and_watch(&mut sim, from, dir, charge);
                        let crossing = path.windows(2).position(|w| through_the_trailer_wall(w[0], w[1]));
                        assert!(crossing.is_none(), "charge {charge}, along {dir:?}: through the wall at tick {crossing:?}: {path:?}");
                        let blast = blast.expect("it went off");
                        assert!(!through_the_trailer_wall(*path.last().unwrap(), blast), "went off past the wall: {blast:?}");
                        thrown += 1;
                    }
                }
            }
            assert_eq!(thrown, 4 * 13 * 6);
        }
    }

    /// The demo's sim in a world of a floor at 0, `boxes`, and the panes `panes` (named "pane0" on,
    /// in turn), its grenades meeting the level as every live game has them
    fn glass_sim(boxes: &[(V3, V3)], panes: &[[V3; 4]]) -> Sim {
        let mut sim = demo();
        let named: Vec<(String, [V3; 4])> = panes.iter().enumerate().map(|(i, q)| (format!("pane{i}"), *q)).collect();
        let listed: Vec<(&str, [V3; 4])> = named.iter().map(|(n, q)| (n.as_str(), *q)).collect();
        sim.world = CollisionWorld::floor_with_panes(0.0, 2000.0, boxes, &listed);
        let tri = |p: [V3; 3]| crate::glass::PaneTri { p, uv: [[0.0; 2]; 3] };
        sim.panes = named.iter().map(|(name, q)| crate::glass::Pane { name: name.clone(), kind: crate::glass::Kind::Standard, object: 0, material: 0, opacity: 0.5, tris: vec![tri([q[0], q[1], q[2]]), tri([q[0], q[2], q[3]])] }).collect();
        sim.broken_at = vec![None; panes.len()];
        sim.pane_hits = vec![0; panes.len()];
        sim.thrown_collision = true;
        sim
    }

    /// A glass door's pane (an attachment of its record) goes where the leaf goes: swung open, its
    /// glass is no longer in the doorway, so a shot or a look down the doorway meets nothing, and
    /// a body walks through. Without the rule (older recordings) it stays where the map put it.
    #[test]
    fn a_glass_doors_pane_swings_with_its_leaf() {
        for rule in [true, false] {
            let mut sim = glass_sim(&[], &[pane_at(200.0, 10.0, 90.0)]);
            let mut door = demo_door([0.0, 0.0, 200.0]);
            door.attachments = vec![0];
            sim.doors = vec![door];
            sim.door_states = vec![crate::door::DoorState { open: 1.0, opening: true, ..Default::default() }];
            sim.door_glass = rule;
            sim.tick(&[Input::default()], TICK);
            let down_the_doorway = sim.panes[0].raycast([50.0, 100.0, 0.0], [0.0, 0.0, 1.0]);
            let clear = sim.world.pane_path_clear([50.0, 0.0, 100.0], [50.0, 0.0, 300.0]);
            if rule {
                assert!(down_the_doorway.is_none() && clear, "the open door's glass is out of the doorway");
                let shut = pane_at(200.0, 10.0, 90.0);
                let moved = sim.doors[0].place(shut[0], 1.0);
                assert!(sim.panes[0].tris.iter().flat_map(|t| t.p).any(|p| (0..3).all(|k| (p[k] - moved[k]).abs() < 0.01)), "it stands where the leaf moves its corner: {:?}", sim.panes[0].tris);
            } else {
                assert!(down_the_doorway.is_some() && !clear, "without the rule the glass stays in the doorway");
            }
        }
    }

    /// A pane across z at `z`, `x0` to `x1` wide and 50 to 150 high
    fn pane_at(z: f32, x0: f32, x1: f32) -> [V3; 4] {
        [[x0, 50.0, z], [x1, 50.0, z], [x1, 150.0, z], [x0, 150.0, z]]
    }

    /// A grenade thrown from `from` with velocity `vel`, its fuse long: where it is after each of
    /// `ticks` ticks, and each tick's events
    fn glass_throw(sim: &mut Sim, from: V3, vel: V3, ticks: usize) -> (Vec<V3>, Vec<Vec<Event>>) {
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: from, vel, fuse: 60.0, spin: 0.0, at_rest: false }, owner: 0, by, side: None, def: None, room: None });
        let mut path = Vec::new();
        let mut events = Vec::new();
        for _ in 0..ticks {
            events.push(sim.tick(&[Input::default()], TICK));
            path.push(sim.thrown[0].grenade.pos);
        }
        (path, events)
    }

    fn panes_broken(events: &[Vec<Event>]) -> Vec<usize> {
        events.iter().flatten().filter_map(|e| match e { Event::Glass { pane, .. } => Some(*pane), _ => None }).collect()
    }

    /// `glass_sim` with one pane of `kind` across z 100, a wall behind it at z 300, the game's gunfire
    /// chart and the bullets-by-kind rule on; None without the chart
    fn kinded_pane(kind: crate::glass::Kind) -> Option<Sim> {
        let gunfire = crate::gfcm::read(std::path::Path::new("data/kit/gfcm.txt")).ok()?;
        let mut sim = glass_sim(&[([-200.0, 0.0, 300.0], [200.0, 300.0, 310.0])], &[pane_at(100.0, -50.0, 50.0)]);
        sim.panes[0].kind = kind;
        sim.gunfire = Some(gunfire);
        sim.pane_bullets = true;
        Some(sim)
    }

    /// A player's shot from z 0 along +z at the middle of `kinded_pane`'s pane: the events, and how
    /// far along it ended
    fn shot_at_pane(sim: &mut Sim) -> (Vec<Event>, f32) {
        let mut ev = Vec::new();
        sim.bullet([0.0, 100.0, 0.0], [0.0, 0.0, 1.0], Shooter::Player(0), &mut ev);
        let end = ev.iter().find_map(|e| match e { Event::Shot { end, .. } => Some(end[2]), _ => None }).unwrap_or(f32::NAN);
        (ev, end)
    }

    // Bullet-resistant glass stops a pistol round and stays whole, however often it is shot
    #[test]
    fn heavy_bullet_resistant_glass_stops_a_pistol_round_and_stays_whole() {
        let Some(mut sim) = kinded_pane(crate::glass::Kind::HeavyBulletResistant) else { return };
        for _ in 0..40 {
            let (ev, end) = shot_at_pane(&mut sim);
            assert!(panes_broken(&[ev]).is_empty() && sim.broken_at[0].is_none(), "it broke");
            assert!((end - 100.0).abs() < 1.0, "the shot ended at {end}");
        }
    }

    // A round goes through safety glass and leaves it whole, until the count of its strikes
    // passes 30
    #[test]
    fn safety_glass_lets_a_round_through_whole_until_its_count_passes_30() {
        let Some(mut sim) = kinded_pane(crate::glass::Kind::Safety) else { return };
        let (ev, end) = shot_at_pane(&mut sim);
        assert!(panes_broken(&[ev]).is_empty() && sim.broken_at[0].is_none(), "it broke");
        assert!((end - 300.0).abs() < 1.0, "the shot ended at {end}, not the wall behind");
        let mut shots = 1;
        while sim.broken_at[0].is_none() && shots < 40 {
            shot_at_pane(&mut sim);
            shots += 1;
        }
        assert!(sim.broken_at[0].is_some() && shots > 10, "broke after {shots}");
    }

    // A terrorist's rifle round does to glass what a player's does: it goes through safety glass
    // and leaves it whole, and never breaks bullet-resistant glass
    #[test]
    fn a_characters_round_meets_glass_by_its_kind_as_a_players_does() {
        for kind in [crate::glass::Kind::Safety, crate::glass::Kind::HeavyBulletResistant] {
            let Some(mut sim) = kinded_pane(kind) else { return };
            let Some(mut characters) = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
            let gun = characters.add_weapon("pw_m4.wpn").expect("the M4");
            sim.characters = Some(characters);
            sim.npcs.push(Npc { pos: [0.0, 0.0, 0.0], floor: 0.0, yaw: 0.0, weapon: Some(gun), ..Default::default() });
            let i = sim.npcs.len() - 1;
            let mut ev = Vec::new();
            sim.bullet([0.0, 100.0, 0.0], [0.0, 0.0, 1.0], Shooter::Character(i), &mut ev);
            assert!(panes_broken(&[ev.clone()]).is_empty() && sim.broken_at[0].is_none(), "{kind:?}: it broke");
            assert!(sim.pane_hits[0] >= 1, "{kind:?}: the strike was not counted");
            if kind == crate::glass::Kind::Safety {
                let end = ev.iter().find_map(|e| match e { Event::CharacterShot { end, .. } => Some(end[2]), _ => None }).unwrap_or(f32::NAN);
                assert!((end - 300.0).abs() < 1.0, "safety glass: the shot ended at {end}");
            }
        }
    }

    /// A frag grenade going off `meters` in front of `kinded_pane`'s pane, the blasts-by-kind rule
    /// on: whether the pane broke. None without the game's explosion chart.
    fn frag_by_pane(kind: crate::glass::Kind, meters: f32) -> Option<bool> {
        let mut sim = kinded_pane(kind)?;
        sim.ecm = crate::ecm::read(std::path::Path::new("data/kit/ecm.txt")).ok()?;
        sim.pane_blasts = true;
        let at = [0.0, 100.0, 100.0 - meters * grenade::UNITS_PER_METER];
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
        sim.god = true;
        sim.tick(&[Input::default()], TICK);
        Some(sim.broken_at[0].is_some())
    }

    // A frag's blast breaks glass by its damage to things and the kind: close by it breaks even
    // heavy bullet-resistant glass (damage 25 and more), farther off, within its reach, it leaves
    // that whole while plain glass still breaks
    #[test]
    fn a_frags_blast_breaks_glass_by_its_damage_and_the_kind() {
        let Ok(ecm) = crate::ecm::read(std::path::Path::new("data/kit/ecm.txt")) else { return };
        let Some(e) = ecm.explosion("Grenade") else { return };
        let Some(close) = frag_by_pane(crate::glass::Kind::HeavyBulletResistant, 0.5) else { return };
        assert!(close, "heavy glass half a metre from a frag stayed whole");
        // The farthest point within the blast's reach where its damage is under 25 but over 3
        let far = (1..200).map(|k| k as f32 * 0.05)
            .filter(|&m| m * grenade::UNITS_PER_METER < e.blast_radius * grenade::UNITS_PER_METER - 30.0)
            .find(|&m| (4..25).contains(&ecm.non_human_damage(&e.zone, m + 0.01)));
        let Some(far) = far else { panic!("no point in reach with damage 4 to 24") };
        assert_eq!(frag_by_pane(crate::glass::Kind::HeavyBulletResistant, far), Some(false), "heavy glass {far} m off broke");
        assert_eq!(frag_by_pane(crate::glass::Kind::Standard, far), Some(true), "plain glass {far} m off stayed whole");
    }

    // A pistol round close up (the chart's damage 2) breaks plain glass at its first strike: the
    // strike counts 2 % 3 + 1 = 3, past 1
    #[test]
    fn plain_glass_breaks_at_a_pistol_rounds_first_strike() {
        let Some(mut sim) = kinded_pane(crate::glass::Kind::Standard) else { return };
        let (ev, end) = shot_at_pane(&mut sim);
        assert_eq!(panes_broken(&[ev]), vec![0]);
        assert!((end - 300.0).abs() < 1.0, "the shot ended at {end}");
    }

    // A grenade bounces off an intact pane of any kind and leaves it whole (`glass_bounce`): it does
    // not fly through glass, bullet-resistant or not; before version 64 it broke the pane and flew on
    #[test]
    fn a_grenade_bounces_off_an_intact_pane_and_leaves_it_whole() {
        let mut sim = glass_sim(&[], &[pane_at(100.0, -50.0, 50.0)]);
        sim.glass_bounce = true;
        let (path, events) = glass_throw(&mut sim, [0.0, 100.0, 0.0], [0.0, 0.0, 1500.0], 30);
        assert!(panes_broken(&events).is_empty() && sim.broken_at[0].is_none(), "the pane broke: {path:?}");
        assert!(path.iter().all(|p| p[2] < 100.0), "went through the pane: {path:?}");
        assert!(path.last().unwrap()[2] < 90.0, "did not come back off it: {path:?}");
    }

    // A grenade that strikes a solid wall does not break a pane behind it, nor go through the wall
    // to the pane's far side: the pane broke used to be found by a ray from just before any bounce,
    // which reached a pane up to 25 units behind the wall
    #[test]
    fn a_grenade_striking_a_wall_leaves_the_pane_behind_it_whole() {
        for gap in [1.0, 5.0, 10.0, 20.0, 25.0] {
            let wall = ([-200.0, 0.0, 100.0], [200.0, 300.0, 110.0]);
            let mut sim = glass_sim(&[wall], &[pane_at(110.0 + gap, -50.0, 50.0)]);
            let (path, events) = glass_throw(&mut sim, [0.0, 100.0, 0.0], [0.0, 0.0, 1500.0], 30);
            assert!(panes_broken(&events).is_empty() && sim.broken_at[0].is_none(), "{gap} behind: the pane broke");
            assert!(path.iter().all(|p| p[2] < 100.0), "{gap} behind: went into the wall: {path:?}");
        }
    }

    // Of two panes close one behind the other, the grenade breaks the first it strikes, and then the
    // second, flying on: it used to be put 12 units past the first, beyond the second, which stayed whole
    #[test]
    fn a_grenade_breaks_two_close_panes_in_turn() {
        for gap in [2.0, 4.0, 8.0] {
            let mut sim = glass_sim(&[], &[pane_at(100.0, -50.0, 50.0), pane_at(100.0 + gap, -50.0, 50.0)]);
            let (path, events) = glass_throw(&mut sim, [0.0, 100.0, 0.0], [0.0, 0.0, 1500.0], 30);
            assert_eq!(panes_broken(&events), vec![0, 1], "{gap} apart: {path:?}");
        }
    }

    // Striking the frame beside a pane, close to its edge and slanting toward it, the grenade
    // bounces off the frame and the pane stays whole
    #[test]
    fn a_grenade_striking_the_frame_beside_a_pane_leaves_it_whole() {
        let frame = ([50.0, 0.0, 100.0], [150.0, 300.0, 110.0]);
        let mut sim = glass_sim(&[frame], &[pane_at(105.0, -50.0, 50.0)]);
        // Along it, x falls 0.5 for each unit of z: it meets the frame's face at x 52
        let dir = unit3([-0.5, 0.0, 1.0]);
        let (path, events) = glass_throw(&mut sim, [102.0, 100.0, 0.0], mul3(dir, 1500.0), 30);
        assert!(panes_broken(&events).is_empty(), "the pane broke: {path:?}");
        assert!(path.iter().all(|p| p[2] < 100.0), "went into the frame: {path:?}");
    }

    // A pane struck early in a tick breaks there and then, and the grenade flies on through it for
    // the rest of the tick, to a wall just behind it, off which it bounces in the same tick. It used
    // to fly the whole tick as if off the unbroken pane, then be put 12 units past it, in the wall.
    #[test]
    fn a_grenade_through_a_pane_meets_the_wall_behind_it_in_the_same_tick() {
        let wall = ([-200.0, 0.0, 108.0], [200.0, 300.0, 118.0]);
        let mut sim = glass_sim(&[wall], &[pane_at(100.0, -50.0, 50.0)]);
        let (path, events) = glass_throw(&mut sim, [0.0, 100.0, 93.0], [0.0, 0.0, 1500.0], 20);
        assert_eq!(panes_broken(&events[..1]), vec![0], "it broke the pane in the first tick");
        let struck_wall = events[0].iter().any(|e| matches!(e, Event::Sound { name, at: Some(at), .. } if name.starts_with("C_GR") && (at[2] - 108.0).abs() < 1.0));
        assert!(struck_wall, "it struck the wall in the first tick: {:?}", events[0]);
        assert!(path.iter().all(|p| p[2] < 108.0), "went into the wall: {path:?}");
    }

    /// A sim of the demo level's rules in a world of a floor at 0 and one door (door 0) whose leaf
    /// is the box `leaf` moving by `motion` in a second, standing `open` and heading open or shut,
    /// the only player far off; its grenades meet the level as every live game has them
    fn door_sim(leaf: (V3, V3), motion: crate::door::Motion, open: f32, opening: bool) -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::floor_with_moving_door(0.0, 2000.0, &[], leaf, motion);
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -1500.0]);
        sim.thrown_collision = true;
        sim.door_states[0] = crate::door::DoorState { open, opening, ..DoorState::default() };
        sim.world.set_door_open(0, open);
        sim
    }

    /// A grenade lying still at `at` while door 0 moves for `seconds`: where it is after each tick,
    /// and how far into the leaf's box (`leaf`, in the door's own space) it came at worst (above 0
    /// means the leaf went into it)
    fn door_over_grenade(sim: &mut Sim, leaf: (V3, V3), at: V3, seconds: f32) -> (Vec<V3>, f32) {
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 60.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
        let mut path = Vec::new();
        let mut worst = f32::MIN;
        for _ in 0..(seconds / TICK).round() as usize {
            sim.tick(&[Input::default()], TICK);
            let pos = sim.thrown[0].grenade.pos;
            // How far the leaf's box reaches into the grenade: its radius less how far its middle is
            // from the box, or more by how deep in the box it is
            let local = sim.doors[0].unplace(pos, sim.door_states[0].open);
            let out: f32 = (0..3).map(|k| (leaf.0[k] - local[k]).max(local[k] - leaf.1[k]).max(0.0).powi(2)).sum::<f32>().sqrt();
            let deep = (0..3).map(|k| (local[k] - leaf.0[k]).min(leaf.1[k] - local[k])).fold(f32::MAX, f32::min);
            worst = worst.max(if out > 0.0 { grenade::RADIUS - out } else { grenade::RADIUS + deep });
            path.push(pos);
        }
        (path, worst)
    }

    // A swinging leaf opening over a grenade lying on the floor pushes it out of its way, whichever
    // part of a tick the door starts in; it used to pass through it, the grenade lying still
    #[test]
    fn a_swinging_door_pushes_a_grenade_lying_in_its_way() {
        // The leaf spans the hinge (up) and its local z, thin across x; it swings from along +z to along +x
        let leaf = ([-2.0, 0.0, 0.0], [2.0, 200.0, 100.0]);
        for start in [0.0, 0.004, 0.011] {
            for at in [[40.0, grenade::RADIUS, 50.0], [15.0, grenade::RADIUS, 80.0], [60.0, grenade::RADIUS, 20.0]] {
                let mut sim = door_sim(leaf, crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 }, start, true);
                let (path, worst) = door_over_grenade(&mut sim, leaf, at, 1.5);
                assert!(worst < 1.0, "from {start}, lying at {at:?}: the leaf went {worst} into it: {path:?}");
                assert_eq!(sim.door_states[0].open, 1.0, "the door opened all the way");
                assert!(dist3(*path.last().unwrap(), at) > 5.0 && path.iter().all(|p| p[1] > 0.0), "from {start}, lying at {at:?}: {path:?}");
            }
        }
    }

    // A sliding leaf (BT02's paper doors) shutting along its track over a grenade lying in it pushes
    // the grenade ahead of it, and leaves it lying out of its way
    #[test]
    fn a_sliding_door_shutting_pushes_a_grenade_along_its_track() {
        // Shut it spans x -100 to 0; open, 0 to 100
        let leaf = ([-100.0, 0.0, -2.0], [0.0, 200.0, 2.0]);
        for start in [1.0, 0.993] {
            for at in [[-50.0, grenade::RADIUS, 0.0], [-90.0, grenade::RADIUS, 1.0], [-10.0, grenade::RADIUS, -1.0]] {
                let mut sim = door_sim(leaf, crate::door::Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 100.0 }, start, false);
                let (path, worst) = door_over_grenade(&mut sim, leaf, at, 2.0);
                assert!(worst < 1.0, "from {start}, lying at {at:?}: the leaf went {worst} into it: {path:?}");
                assert_eq!(sim.door_states[0].open, 0.0, "the door shut");
                let last = *path.last().unwrap();
                assert!(last[0] < -100.0 && last[1] > 0.0 && sim.thrown[0].grenade.at_rest, "from {start}, lying at {at:?}: {path:?}");
            }
        }
    }

    // CL16's blast door rises to open and comes down to shut. Coming down onto a grenade lying under
    // it, it cannot push the grenade into the floor: the grenade is squeezed out to one side of the
    // leaf, and lies there
    #[test]
    fn a_door_coming_down_squeezes_a_grenade_under_it_out_to_one_side() {
        let leaf = ([-100.0, 0.0, -10.0], [100.0, 200.0, 10.0]);
        for start in [1.0, 0.996] {
            for at in [[0.0, grenade::RADIUS, 0.0], [50.0, grenade::RADIUS, -4.0], [-30.0, grenade::RADIUS, 6.0]] {
                let mut sim = door_sim(leaf, crate::door::Motion::Slide { dir: [0.0, 1.0, 0.0], distance: 200.0 }, start, false);
                let (path, worst) = door_over_grenade(&mut sim, leaf, at, 2.0);
                assert!(worst < 1.0, "from {start}, lying at {at:?}: the leaf went {worst} into it: {path:?}");
                assert_eq!(sim.door_states[0].open, 0.0, "the door shut");
                let last = *path.last().unwrap();
                // Out on the side it lay on (z 0 goes to +z), on the floor
                let side = if at[2] >= 0.0 { 1.0 } else { -1.0 };
                assert!(last[2] * side >= 10.0 + grenade::RADIUS - 1.0 && last[1] > 0.0, "from {start}, lying at {at:?}: {path:?}");
            }
        }
    }

    // On BT02 (its sliding paper doors) and CL16 (its rising doors), no door moving over a grenade
    // lying on the floor in its way goes into it: a swinging one opening over the middle of its
    // sweep, a sliding one opening onto where it ends, a rising one coming down onto its doorway
    #[test]
    fn no_door_of_bt02_or_cl16_goes_into_a_grenade_lying_in_its_way() {
        for (map, feet) in [("data/map/BT02/bt02.map", [33182.0, 32767.0, 34924.0]), ("data/map/cl16/cl16.map", [0.0; 3])] {
            let path = std::path::Path::new(map);
            if !path.exists() {
                eprintln!("skipping: {map} not found");
                continue;
            }
            let level = Rc::new(crate::map::read(path).expect("the level loads"));
            let world = CollisionWorld::from_map(&level, Params::default());
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = Sim::new(level, world, config, None, Vec::new());
            sim.add_player(feet);
            sim.thrown_collision = true;
            let (mut tried, mut slides, mut lifts) = (0, 0, 0);
            for i in 0..sim.doors.len() {
                let door = sim.doors[i].clone();
                sim.set_doors_open(0.0);
                sim.thrown.clear();
                let rising = matches!(door.motion, crate::door::Motion::Slide { dir, .. } if dir[1].abs() > 0.7);
                let (start, end) = match door.motion {
                    crate::door::Motion::Swing { .. } => (0.0, 0.5),
                    _ if rising => (1.0, 0.0),
                    _ => (0.0, 1.0),
                };
                sim.door_states[i] = crate::door::DoorState { open: start, opening: start == 0.0, ..DoorState::default() };
                sim.world.set_door_open(i, start);
                // On the floor under the leaf's middle there
                let mid = door.center(end);
                let Some(ground) = sim.world.ground_at(mid[0], mid[2], mid[1]) else { continue };
                let at = [mid[0], ground + grenade::RADIUS, mid[2]];
                if sim.world.leaf_distance(i, at) < grenade::RADIUS {
                    continue;
                }
                let by = sim.occupant(0);
                sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 60.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def: None, room: None });
                let mut closest = f32::MAX;
                for _ in 0..((door.seconds + 0.5) / TICK) as usize {
                    sim.tick(&[Input::default()], TICK);
                    closest = closest.min(sim.world.leaf_distance(i, sim.thrown[0].grenade.pos));
                }
                assert!(closest > grenade::RADIUS - 1.0, "{map} door {i} ({}): came {closest} from the grenade lying at {at:?}", door.name);
                tried += 1;
                match door.motion {
                    crate::door::Motion::Slide { .. } if rising => lifts += 1,
                    crate::door::Motion::Slide { .. } => slides += 1,
                    _ => {}
                }
            }
            println!("{map}: {tried} doors opened over a grenade, {slides} sliding, {lifts} rising");
            assert!(tried > 0);
        }
    }

    /// Where rm05's player starts: in the plane, far from the trailer
    const RM05_PLANE: V3 = [42060.0, 31967.0, 37460.0];
    /// A terrorist's grenade is no player's
    const TERRORIST: Occupant = Occupant { slot: usize::MAX, joined: 0 };

    // A terrorist throws a frag across rm05's trailer while the only operative is far away, in the
    // plane: the trailer's walls and floor stop it as they do with someone beside it. They used to
    // be solid only round the players, so it flew through the wall or fell out of the level.
    #[test]
    fn a_terrorists_frag_meets_the_trailer_walls_with_the_only_player_far_away() {
        let Some(mut sim) = standing_in("data/map/rm05/rm05.map", RM05_PLANE, 180.0) else { return };
        sim.thrown_collision = true;
        let from = [22110.0, 32297.0, 28200.0];
        for charge in [0.5, 1.0] {
            for yaw in (-4..=4).map(|k| (k as f32 * 15.0).to_radians()) {
                for up in [-0.3, 0.0, 0.3] {
                    let dir = [yaw.cos(), up, yaw.sin()];
                    let (path, blast) = throw_by_and_watch(&mut sim, TERRORIST, from, dir, charge);
                    let crossing = path.windows(2).position(|w| through_the_trailer_wall(w[0], w[1]));
                    assert!(crossing.is_none(), "charge {charge}, along {dir:?}: through the wall at tick {crossing:?}: {path:?}");
                    let blast = blast.expect("it went off");
                    assert!(!through_the_trailer_wall(*path.last().unwrap(), blast), "went off past the wall: {blast:?}");
                    // It lies on the trailer's floor (32147), or out of its door on the ground (32067):
                    // never under the level
                    assert!(blast[1] > 32050.0, "charge {charge}, along {dir:?}: went off at {blast:?}, under the ground: {path:?}");
                }
            }
        }
    }

    // A grenade meets the same walls and floors whether culling is on or off and wherever the
    // players are: thrown from the trailer and from beside it, out through the doorways, with the
    // only player far away in the plane, it flies as it does with the whole level solid (culling
    // off, before the grenade had rooms of its own). Some throws cross two portals or more.
    #[test]
    fn a_grenade_flies_the_same_with_culling_on_and_off_and_the_players_far_away() {
        let Some(mut far) = standing_in("data/map/rm05/rm05.map", RM05_PLANE, 180.0) else { return };
        let Some(mut whole) = standing_in("data/map/rm05/rm05.map", RM05_PLANE, 180.0) else { return };
        let Some(mut off) = standing_in("data/map/rm05/rm05.map", RM05_PLANE, 180.0) else { return };
        far.thrown_collision = true;
        off.thrown_collision = true;
        // The reference: culling off, every face solid, as before grenades had rooms
        whole.culling = false;
        off.culling = false;
        run(&mut whole, &holding(), 0.1);
        run(&mut off, &holding(), 0.1);
        assert!(whole.players[0].collision_rooms.is_none() && far.players[0].collision_rooms.is_some());
        let mut most = 0;
        for from in [[22110.0, 32297.0, 28200.0], [22285.0, 32177.0, 27960.0], [21600.0, 32297.0, 28650.0]] {
            for k in 0..8 {
                let yaw = (k as f32 * 45.0).to_radians();
                for (charge, up) in [(1.0, 0.1), (0.6, 0.4)] {
                    let dir = [yaw.cos(), up, yaw.sin()];
                    let (path, blast) = throw_by_and_watch(&mut far, TERRORIST, from, dir, charge);
                    let (reference, at) = throw_by_and_watch(&mut whole, TERRORIST, from, dir, charge);
                    let (culled_off, at_off) = throw_by_and_watch(&mut off, TERRORIST, from, dir, charge);
                    assert_eq!((&path, blast), (&culled_off, at_off), "from {from:?} along {dir:?}: culling changed it");
                    let parted = path.iter().zip(&reference).position(|(a, b)| a != b);
                    assert!(parted.is_none() && blast == at, "from {from:?} along {dir:?}: parted at tick {parted:?}: {path:?} / {reference:?}");
                    let portals: usize = path.windows(2).map(|w| far.visibility.portals_crossed_at(w[0], w[1], 0.0).len()).sum();
                    most = most.max(portals);
                }
            }
        }
        // Through a room and out of it: from before one of its doorways, at another of its doorways
        // across it, the doors open. Not round the plane, whose outside (room 100) runs through its
        // cabin (401): there the whole level is no reference, as its hull would stop a grenade inside.
        for sim in [&mut far, &mut whole, &mut off] {
            sim.set_doors_open(1.0);
        }
        let level = far.level.clone();
        let portals = &level.portals.portals;
        let middle = |i: usize| {
            let c = &portals[i].coordinates;
            let n = c.len().max(1) as f32;
            [c.iter().map(|v| v.x).sum::<f32>() / n, c.iter().map(|v| v.y).sum::<f32>() / n, c.iter().map(|v| v.z).sum::<f32>() / n]
        };
        let upright = |i: usize| {
            let ys = portals[i].coordinates.iter().map(|v| v.y);
            ys.clone().fold(f32::MIN, f32::max) - ys.fold(f32::MAX, f32::min) > 100.0
        };
        let mut through = 0;
        'pairs: for i in (0..portals.len()).filter(|&i| upright(i)) {
            for j in (0..portals.len()).filter(|&j| j != i && upright(j)) {
                let (a, b) = (&portals[i], &portals[j]);
                let shared = [a.room, a.opposite_room].into_iter().find(|r| *r == b.room || *r == b.opposite_room);
                let others = [a.room, a.opposite_room, b.room, b.opposite_room].into_iter().filter(|r| Some(*r) != shared).collect::<Vec<u32>>();
                let (ci, cj) = (middle(i), middle(j));
                let across = ((cj[0] - ci[0]).powi(2) + (cj[2] - ci[2]).powi(2)).sqrt();
                if shared.is_none() || others.len() != 2 || others[0] == others[1] || !(200.0..1500.0).contains(&across) || dist3(ci, RM05_PLANE) < 8000.0 {
                    continue;
                }
                let back = [(ci[0] - cj[0]) / across, 0.0, (ci[2] - cj[2]) / across];
                let from = [ci[0] + back[0] * 100.0, ci[1], ci[2] + back[2] * 100.0];
                let dir = [cj[0] - from[0], 0.08 * (across + 100.0), cj[2] - from[2]];
                let (path, blast) = throw_by_and_watch(&mut far, TERRORIST, from, dir, 1.0);
                let crossed: usize = path.windows(2).map(|w| far.visibility.portals_crossed_at(w[0], w[1], 0.0).len()).sum();
                if crossed < 2 {
                    continue;
                }
                let (reference, at) = throw_by_and_watch(&mut whole, TERRORIST, from, dir, 1.0);
                let (culled_off, at_off) = throw_by_and_watch(&mut off, TERRORIST, from, dir, 1.0);
                assert_eq!((&path, blast), (&culled_off, at_off), "from {from:?} along {dir:?}: culling changed it");
                let parted = path.iter().zip(&reference).position(|(a, b)| a != b);
                assert!(parted.is_none() && blast == at, "from {from:?} through portals {i} and {j}: parted at tick {parted:?}: {path:?} / {reference:?}");
                most = most.max(crossed);
                through += 1;
                if through == 6 {
                    break 'pairs;
                }
            }
        }
        println!("{through} throws crossed two portals or more; the most a throw crossed: {most}");
        assert!(through > 0 && most >= 2, "no throw crossed two portals: {most}");
    }

    // Our flash wash shows only for a flash in sight in a room the player is in. On cl11, where the
    // grenades card stands the player by an open door: the card's flashbang lands behind the player,
    // in the same room (16), and is in sight; one behind a wall is not
    #[test]
    fn on_cl11_a_flash_in_the_room_is_in_sight_and_one_behind_a_wall_is_not() {
        let Some(sim) = standing_in("data/map/cl11/cl11.map", [31189.0, 32767.0, 30834.0], 196.0) else { return };
        assert!(sim.flash_in_sight(0, [31123.0, 32768.0, 31139.0]));
        let feet = sim.players[0].player.pos;
        assert!(sim.flash_in_sight(0, [feet[0], feet[1] + 30.0, feet[2]]));
        let eye = sim.eye(0);
        // Round the player, along the floor: the first spot each way that a wall hides
        let mut hidden = 0;
        for k in 0..36 {
            let a = (k as f32 * 10.0).to_radians();
            let behind = (1..40).map(|step| [feet[0] + a.sin() * step as f32 * 60.0, feet[1] + 30.0, feet[2] + a.cos() * step as f32 * 60.0])
                .find(|at| !grenade::clear_between(&sim.world, *at, eye));
            if let Some(at) = behind {
                assert!(!sim.flash_in_sight(0, at), "{at:?}");
                hidden += 1;
            }
        }
        assert!(hidden > 0);
    }

    #[test]
    fn inside_rm05s_plane_the_hull_round_the_cabin_hides_nobody() {
        // The plane's outside (room 100) runs through its cabin (401)
        let Some(sim) = standing_in("data/map/rm05/rm05.map", [42060.0, 31967.0, 37460.0], 180.0) else { return };
        let eye = [37792.9, 33272.0, 35970.0];
        let dir = unit3([0.797, -0.007, 0.605]);
        let hull = sim.world.raycast_hit(eye, dir, 20000.0).expect("the hull");
        let mut cabin = sim.world.bullet_hit_in(eye, dir, 20000.0, &[301, 401, 402]).expect("the cabin wall").dist;
        cabin -= 30.0;
        assert!(hull.room == Some(100) && hull.dist < cabin, "{hull:?} {cabin}");
        let there = [eye[0] + dir[0] * cabin, eye[1] + dir[1] * cabin, eye[2] + dir[2] * cabin];
        assert!(sim.sight_clear(eye, &[401], there, &[401]));
    }

    /// Whether a face of the level stands between two people standing at `a` and `b` (eye to
    /// chest), and whether the line tests, for a bullet and for sight, either way, say so
    fn walled_off(sim: &Sim, a: V3, b: V3) -> (bool, [bool; 4]) {
        let (ra, rb) = (sim.line_rooms(a, None), sim.line_rooms(b, None));
        let (eye_a, chest_a, eye_b, chest_b) = ([a[0], a[1] + 160.0, a[2]], [a[0], a[1] + 117.0, a[2]], [b[0], b[1] + 160.0, b[2]], [b[0], b[1] + 117.0, b[2]]);
        let every: Vec<u32> = (0..sim.level.rooms.rooms.len()).filter_map(|i| sim.visibility.number_of(i)).collect();
        let d = dist3(eye_a, chest_b);
        let face = sim.world.sight_hit_in(eye_a, unit3([chest_b[0] - eye_a[0], chest_b[1] - eye_a[1], chest_b[2] - eye_a[2]]), d, &every).is_some_and(|h| h.dist < d - 1.0);
        (face, [!sim.line_clear(eye_a, &ra, chest_b, &rb), !sim.sight_clear(eye_a, &ra, chest_b, &rb), !sim.line_clear(eye_b, &rb, chest_a, &ra), !sim.sight_clear(eye_b, &rb, chest_a, &ra)])
    }

    #[test]
    fn the_walls_of_citystreets_shed_stop_a_line_from_the_street() {
        // Inside the shed (room 7, in the street's volume, room 1), and out on the street below
        let Some(sim) = standing_in("data/map/m00/citystreet_large.map", [31577.5, 33187.0, 31682.1], -41.8) else { return };
        let (inside, street) = ([31667.0, 33187.0, 32083.666], [31960.334, 32766.998, 31677.0]);
        assert!(sim.line_rooms(inside, None).contains(&7) && sim.line_rooms(street, None).contains(&1));
        assert_eq!(walled_off(&sim, inside, street), (true, [true; 4]));
    }

    #[test]
    fn a_floor_between_two_storeys_stops_a_line() {
        // cl11's upstairs room 4, over the ground floor
        let Some(sim) = standing_in("data/map/cl11/cl11.map", [30707.3, 32767.0, 31186.4], 270.0) else { return };
        assert_eq!(walled_off(&sim, [31663.51, 33485.938, 32134.273], [31680.334, 32767.0, 32207.0]), (true, [true; 4]));
    }

    #[test]
    fn on_rm02_the_room_shared_by_the_deck_and_the_ship_lets_no_line_through_a_wall() {
        // Both stand in the ship's outside (605), which shares the deck's floor (100)
        let Some(sim) = standing_in("data/map/rm02/rm02.map", [28907.0, 32857.0, 31983.666], 0.0) else { return };
        let (deck, inside) = ([28907.0, 32857.0, 31983.666], [28733.666, 34207.0, 31923.666]);
        assert!(sim.line_rooms(deck, None).contains(&605) && sim.line_rooms(inside, None).contains(&605));
        assert_eq!(walled_off(&sim, deck, inside), (true, [true; 4]));
    }

    #[test]
    fn through_bt02s_arch_a_terrorist_hears_a_shot_straight_and_in_full() {
        let Some(sim) = standing_in("data/map/BT02/bt02.map", [33182.0, 32767.0, 34924.0], 275.0) else { return };
        let (shot, feet) = (sim.players[0].player.pos, [34387.0, 32765.0, 35029.0]);
        let ear = [feet[0], feet[1] + sim.world.params().eye_height, feet[2]];
        let heard = sim.carried(terrorist::Noise::Sound, shot, 4000.0, &sim.line_rooms(shot, None), ear, &sim.line_rooms(feet, None)).expect("heard");
        assert!(!heard.faint && (heard.far - dist3(ear, shot)).abs() < 1.0, "{:?} {}", heard.far, dist3(ear, shot));
    }

    /// What `line_test_audit` found heard through a face of the level, and not heard with nothing
    /// in the way, when the rules were chosen
    const HEARD_LEAKS: usize = 2;
    const HEARD_FALSE_BLOCKS: usize = 373;

    /// The places people stand on a level: the middle of each room's floor faces where that face
    /// is the floor there
    fn standing_places(sim: &Sim) -> Vec<V3> {
        let mut spots = Vec::new();
        for object in &sim.level.geometries.objects {
            let Some(room) = crate::map::object_room(&object.name).filter(|&r| sim.visibility.is_room(r)) else { continue };
            for od in &object.object_datas {
                for (i, &(i0, i1, i2)) in od.faces.face_indices.iter().enumerate() {
                    let Some(n) = od.faces.normals.get(i) else { continue };
                    let len = (n.x * n.x + n.y * n.y + n.z * n.z).sqrt();
                    if len < 1e-6 || n.y / len < crate::collision::FLOOR_NORMAL_Y {
                        continue;
                    }
                    let v = [i0, i1, i2].map(|k| object.vertices.get(k as usize).map(|p| [p.x, p.y, p.z]));
                    let [Some(a), Some(b), Some(c)] = v else { continue };
                    let middle = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0);
                    if sim.world.floor_rooms(middle).first() == Some(&room) {
                        spots.push(middle);
                    }
                }
            }
        }
        spots
    }

    /// Over every level, random pairs of places people stand, an eye at one and a chest at the
    /// other: the lines a terrorist's sight test passes where a face of the level is in the way
    /// (leaks), and those it stops with nothing in the way (false blocks), for each way of finding
    /// the rooms a person is in; and the same for hearing, an ear at one and a noise at the other's
    /// feet, against the line test as it was. The yardstick, a ray at every face (glass and the
    /// faces bullets pass skipped for sight; glass stopping what is heard), is ours, not the
    /// original's. Over all the levels it holds the numbers to what they were when the rules were
    /// chosen. `RR_AUDIT_MAPS` (words in the path) picks the levels.
    /// `cargo test --release --lib -- --ignored line_test_audit --nocapture`
    #[test]
    #[ignore]
    fn line_test_audit() {
        let mut maps: Vec<std::path::PathBuf> = Vec::new();
        let mut stack = vec![std::path::PathBuf::from("data/map")];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map")) {
                    if let Ok(real) = std::fs::canonicalize(&p) {
                        if !maps.contains(&real) {
                            maps.push(real);
                        }
                    }
                }
            }
        }
        maps.sort();
        if let Ok(only) = std::env::var("RR_AUDIT_MAPS") {
            maps.retain(|m| only.split(',').any(|w| m.to_string_lossy().contains(w)));
        }
        // The base's way (the waist), then the others. For each: leaks, false blocks, and of
        // those the ones the base does not have
        let rules = [RoomRule::Waist, RoomRule::Both, RoomRule::Floor];
        let mut totals = [[0usize; 4]; 3];
        let mut base_totals = [0usize; 2];
        // What is heard: leaks and false blocks before and now
        let mut heard_totals = [[0usize; 2]; 2];
        let (mut pairs_all, mut truth_clear_all) = (0, 0);
        for path in &maps {
            let Ok(level) = crate::map::read(path) else { continue };
            let level = Rc::new(level);
            let world = CollisionWorld::from_map(&level, Params::default());
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let sim = Sim::new(level, world, config, None, Vec::new());
            let every: Vec<u32> = (0..sim.level.rooms.rooms.len()).filter_map(|i| sim.visibility.number_of(i)).collect();
            let spots = standing_places(&sim);
            if spots.len() < 2 {
                continue;
            }
            let mut rng: u64 = 0x9e3779b97f4a7c15 ^ spots.len() as u64;
            let mut next = |n: usize| (next_rng(&mut rng) >> 33) as usize % n;
            let mut counts = [[0usize; 4]; 3];
            let mut base_counts = [0usize; 2];
            let mut heard = [[0usize; 2]; 2];
            let (mut pairs, mut truth_clear) = (0, 0);
            let mut shown = 0;
            for _ in 0..4000 {
                let (a, b) = (spots[next(spots.len())], spots[next(spots.len())]);
                let (eye, chest) = ([a[0], a[1] + 160.0, a[2]], [b[0], b[1] + 117.0, b[2]]);
                let d = dist3(eye, chest);
                if !(100.0..3000.0).contains(&d) {
                    continue;
                }
                pairs += 1;
                let dir = unit3([chest[0] - eye[0], chest[1] - eye[1], chest[2] - eye[2]]);
                let truth = sim.world.sight_hit_in(eye, dir, d, &every).is_none_or(|h| h.dist >= d - 1.0);
                truth_clear += truth as usize;
                // The line test as it was: the waist's rooms, the rooms along and those whose
                // volumes the line crosses, and no others
                let base = {
                    let (from, to) = (sim.rooms_by(RoomRule::Waist, a, None), sim.rooms_by(RoomRule::Waist, b, None));
                    sim.visibility.rooms_along(&from, &to, eye, chest, &sim.blocked_portals).is_some_and(|mut rooms| {
                        rooms.extend(from.iter().chain(&to));
                        rooms.extend(sim.rooms_crossing(eye, chest));
                        sim.world.sight_hit_in(eye, dir, d, &rooms).is_none_or(|h| h.dist >= d - 1.0)
                    })
                };
                if !base && truth {
                    base_counts[1] += 1;
                } else if base && !truth {
                    base_counts[0] += 1;
                }
                for (k, &rule) in rules.iter().enumerate() {
                    let (from, to) = (sim.rooms_by(rule, a, None), sim.rooms_by(rule, b, None));
                    let seen = sim.sight_clear(eye, &from, chest, &to);
                    if seen && !truth {
                        counts[k][0] += 1;
                        counts[k][2] += !base as usize;
                        if rule == RoomRule::Both && shown < 8 {
                            shown += 1;
                            let h = sim.world.sight_hit_in(eye, dir, d, &every).unwrap();
                            let m = h.material.and_then(|m| sim.level.materials.materials.get(m)).map_or("-", |m| m.filename.as_str());
                            eprintln!("  leak {rule:?}{}: {a:?} {from:?} -> {b:?} {to:?}: face of room {:?} ({m}) at {:.0} of {d:.0}", if base { "" } else { " (new)" }, h.room, h.dist);
                        }
                    } else if !seen && truth {
                        counts[k][1] += 1;
                        counts[k][3] += base as usize;
                    }
                }
                // A noise at b's feet, heard by an ear at a's eye: unbroken glass stops it
                let (ear, at) = (eye, b);
                let dh = dist3(ear, at);
                let dir_h = unit3([at[0] - ear[0], at[1] - ear[1], at[2] - ear[2]]);
                let truth_h = sim.world.bullet_hit_in(ear, dir_h, dh, &every).is_none_or(|h| h.dist >= dh - 1.0);
                let before_h = {
                    let (from, to) = (sim.rooms_by(RoomRule::Waist, a, None), sim.visibility.player_rooms(&sim.level, at, None));
                    sim.visibility.rooms_along(&from, &to, ear, at, &sim.blocked_portals).is_some_and(|mut rooms| {
                        rooms.extend(from.iter().chain(&to));
                        rooms.extend(sim.rooms_crossing(ear, at));
                        sim.world.bullet_hit_in(ear, dir_h, dh, &rooms).is_none_or(|h| h.dist >= dh - 1.0)
                    })
                };
                let now_h = sim.line_clear(ear, &sim.line_rooms(a, None), at, &sim.line_rooms(at, None));
                for (k, clear) in [before_h, now_h].into_iter().enumerate() {
                    if clear && !truth_h {
                        heard[k][0] += 1;
                    } else if !clear && truth_h {
                        heard[k][1] += 1;
                    }
                }
            }
            eprintln!("{}: {pairs} pairs, {truth_clear} clear; leaks, false blocks: before {base_counts:?}; and new leaks, new false blocks: waist {:?}, both {:?}, floor {:?}",
                path.display(), counts[0], counts[1], counts[2]);
            eprintln!("    heard: leaks, false blocks: before {:?}, now {:?}", heard[0], heard[1]);
            base_totals[0] += base_counts[0];
            base_totals[1] += base_counts[1];
            for k in 0..2 {
                heard_totals[k][0] += heard[k][0];
                heard_totals[k][1] += heard[k][1];
            }
            for k in 0..3 {
                for c in 0..4 {
                    totals[k][c] += counts[k][c];
                }
            }
            pairs_all += pairs;
            truth_clear_all += truth_clear;
        }
        eprintln!("total over {} levels: {pairs_all} pairs, {truth_clear_all} clear; leaks, false blocks, new leaks, new false blocks: waist {:?}, both {:?}, floor {:?}",
            maps.len(), totals[0], totals[1], totals[2]);
        eprintln!("before: leaks, false blocks {base_totals:?}");
        eprintln!("heard: leaks, false blocks: before {:?}, now {:?}", heard_totals[0], heard_totals[1]);
        // Over every level, nothing gets worse than when the rules were chosen
        if std::env::var("RR_AUDIT_MAPS").is_err() && pairs_all > 0 {
            let both = totals[1];
            assert!(both[0] <= 12 && both[2] == 0 && both[1] <= 699, "sight: leaks, false blocks, new leaks, new false blocks {both:?}");
            assert!(heard_totals[1][0] <= HEARD_LEAKS && heard_totals[1][1] <= HEARD_FALSE_BLOCKS, "heard {:?}", heard_totals[1]);
        }
    }

    /// What finding a person's rooms costs, each way, at BT02's standing places, and a hunt's tick
    /// with 20 terrorists. `cargo test --release --lib -- --ignored line_rooms_cost --nocapture`
    #[test]
    #[ignore]
    fn line_rooms_cost() {
        let Some(mut sim) = standing_in("data/map/BT02/bt02.map", [33182.0, 32767.0, 34924.0], 275.0) else { return };
        let spots = standing_places(&sim);
        for rule in [RoomRule::Waist, RoomRule::Both] {
            let start = std::time::Instant::now();
            let mut n = 0;
            for _ in 0..20 {
                for &s in &spots {
                    n += sim.rooms_by(rule, s, None).len();
                }
            }
            let each = start.elapsed().as_secs_f64() / (20 * spots.len()) as f64;
            eprintln!("{rule:?}: {:.2} us a person ({n} rooms over {} places)", each * 1e6, spots.len());
        }
        drop(sim);
        // One line test, for sight and for what is heard, between random standing places
        for map in ["data/map/BT02/bt02.map", "data/map/BT07/BT07.map", "data/map/cl05/CL05.map"] {
            let Some(sim) = standing_in(map, [0.0, 0.0, 0.0], 0.0) else { continue };
            let spots = standing_places(&sim);
            let mut rng: u64 = 99;
            let pairs: Vec<(V3, V3)> = (0..4000).map(|_| {
                let a = spots[(next_rng(&mut rng) >> 33) as usize % spots.len()];
                let b = spots[(next_rng(&mut rng) >> 33) as usize % spots.len()];
                (a, b)
            }).filter(|(a, b)| (100.0..3000.0).contains(&dist3(*a, *b))).collect();
            let rooms: Vec<(Vec<u32>, Vec<u32>)> = pairs.iter().map(|(a, b)| (sim.line_rooms(*a, None), sim.line_rooms(*b, None))).collect();
            for plain in [true, false] {
                PLAIN_LINES.with(|p| p.set(plain));
                let start = std::time::Instant::now();
                let mut clear = 0;
                for ((a, b), (ra, rb)) in pairs.iter().zip(&rooms) {
                    clear += sim.sight_clear([a[0], a[1] + 160.0, a[2]], ra, [b[0], b[1] + 117.0, b[2]], rb) as usize;
                    clear += sim.line_clear([a[0], a[1] + 160.0, a[2]], ra, *b, rb) as usize;
                }
                let each = start.elapsed().as_secs_f64() / (2 * pairs.len()) as f64;
                eprintln!("{map}: {} line test {:.1} us ({clear} clear of {})", if plain { "without the walls added" } else { "whole" }, each * 1e6, 2 * pairs.len());
            }
            PLAIN_LINES.with(|p| p.set(false));
        }
        // A hunt on BT02 with 20 terrorists all after the player, who fires all the while
        let hunt = |plain: bool| -> Option<(f64, f64)> {
            let mut sim = standing_in("data/map/BT02/bt02.map", [33182.0, 32767.0, 34924.0], 275.0)?;
            let (file, teams) = crate::mission::teams(std::path::Path::new("data/map/BT02/bt02.map"), crate::mission::Difficulty::Medium)?;
            let mut chars = characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?;
            sim.npcs = characters::place_terrorists(&teams, 7, &crate::mission::setting(&file), &sim.world, &mut chars);
            sim.npcs.truncate(20);
            for n in &mut sim.npcs {
                if let Some(m) = n.mind.as_mut() {
                    m.target = Some(0);
                    m.aware(2, 0.0);
                }
            }
            sim.characters = Some(chars);
            sim.god = true;
            let input = Input { fire: true, ..holding() };
            PLAIN_LINES.with(|p| p.set(plain));
            LINE_TESTS.with(|n| n.set(0));
            let ticks = 300;
            let start = std::time::Instant::now();
            for _ in 0..ticks {
                sim.tick(&[input], TICK);
            }
            PLAIN_LINES.with(|p| p.set(false));
            Some((start.elapsed().as_secs_f64() * 1e3 / ticks as f64, LINE_TESTS.with(|n| n.get()) as f64 / ticks as f64))
        };
        if let (Some(plain), Some(whole)) = (hunt(true), hunt(false)) {
            eprintln!("BT02, 20 terrorists after the player: {:.3} ms a tick with the whole line test, {:.3} without the walls added; {:.1} line tests a tick", whole.0, plain.0, whole.1);
        }
    }

    /// A gun that fires `ammo` (as weapon files name it)
    fn gun_of(ammo: &str) -> Rc<crate::weapon::Weapon> {
        let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n600\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"{ammo}\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
        Rc::new(crate::weapon::parse(&text).unwrap())
    }

    /// BT02's paper door 415_door04 runs along z in the plane x = 35632, from z = 32829 to 32949,
    /// between the garden (room 404, lower x) and room 415
    const SHOJI_X: f32 = 35632.0;
    const BT02_UPSTAIRS: f32 = 32764.5;

    /// The corner of BT02's upper corridor where it bends, in room 314: two walls of
    /// sp10f_murcorridorhaut meet there, one along z = 31417 from x = 32167 east (facing south),
    /// the other from the corner to the north-west (facing south-west)
    const BT02_CORRIDOR_CORNER: V3 = [32167.0, 33280.0, 31417.0];

    /// Whether a bullet from `a` toward `b` meets the level before it, and from `b` toward `a`;
    /// and the same for a shot's reach, as the game takes the faces around the player now
    fn stopped_both_ways(sim: &Sim, a: V3, b: V3) -> [bool; 4] {
        let d = dist3(a, b);
        let way = |from: V3, to: V3| [0, 1, 2].map(|k| (to[k] - from[k]) / d);
        let hit = |from: V3, to: V3| sim.world.bullet_hit(from, way(from, to), d).is_some_and(|h| h.dist < d - 1.0);
        [hit(a, b), hit(b, a), sim.shot_reach(a, b) < d - 1.0, sim.shot_reach(b, a) < d - 1.0]
    }

    // The owner's BT02 game: a terrorist down one leg of the upper corridor shot two teammates down
    // the other while every round of theirs struck the corridor's corner. It is no wall that stops
    // shots one way (every face stops a ray from either side): the line between them grazes the
    // corner, the terrorist's eye and the second teammate's about a centimetre clear of it, and the
    // teammates' rounds, off their line by their aim's error, met the wall beside it. Every line
    // near the corner is stopped both ways or neither.
    #[test]
    fn a_line_past_bt02s_corridor_corner_is_stopped_both_ways_or_neither() {
        let Some(sim) = standing_in("data/map/BT02/bt02.map", [31834.0, 33114.0, 31582.0], 90.0) else { return };
        // The terrorist's eye, and the second teammate's he shot
        let (his, mate) = ([32857.0, 33280.0, 31071.0], [31834.0, 33280.0, 31582.0]);
        let d = dist3(his, mate);
        let along = [(mate[0] - his[0]) / d, 0.0, (mate[2] - his[2]) / d];
        // Across the line, toward the open side of the corner
        let across = [-along[2], 0.0, along[0]];
        let past = |p: V3| (p[0] - his[0]) * across[0] + (p[2] - his[2]) * across[2];
        println!("the corner is {:.1} units from the line, on the walls' side", -past(BT02_CORRIDOR_CORNER));
        assert!(past(BT02_CORRIDOR_CORNER) < 0.0 && past(BT02_CORRIDOR_CORNER) > -3.0);
        let moved = |p: V3, s: f32| [p[0] + across[0] * s, p[1], p[2] + across[2] * s];
        for k in -16..=16 {
            let s = k as f32 * 0.5;
            let r = stopped_both_ways(&sim, moved(his, s), moved(mate, s));
            println!("{s:+.1}: bullet {}/{}, reach {}/{}", r[0], r[1], r[2], r[3]);
            assert_eq!(r[0], r[1], "a bullet stopped one way only, {s} across");
            assert_eq!(r[2], r[3], "a shot's reach stopped one way only, {s} across");
        }
        // Clear as it was, and a few units over onto the walls' side stopped, both ways
        assert_eq!(stopped_both_ways(&sim, his, mate), [false; 4]);
        assert_eq!(stopped_both_ways(&sim, moved(his, -3.0), moved(mate, -3.0)), [true; 4]);
    }

    /// On BT02, player 0 in the garden carrying a gun of `ammo` fires level along +x at player 1,
    /// who stands 60 units into room 415, at `z`: through the shut paper door at z = 32889, beside
    /// it into the wall. The sim after, and what happened.
    fn shot_across_bt02s_paper_wall(ammo: &str, z: f32, seed: u64) -> Option<(Sim, Vec<Event>)> {
        let mut sim = standing_in("data/map/BT02/bt02.map", [SHOJI_X - 150.0, BT02_UPSTAIRS, z], 90.0)?;
        sim.add_player([SHOJI_X + 60.0, BT02_UPSTAIRS, z])?;
        sim.arm(0, &[(gun_of(ammo), 3)]);
        // Player 1 stands in for whoever is behind the door
        sim.pvp = true;
        sim.rng = seed;
        let mut ev = Vec::new();
        sim.bullet([SHOJI_X - 150.0, BT02_UPSTAIRS + 120.0, z], [1.0, 0.0, 0.0], Shooter::Player(0), &mut ev);
        Some((sim, ev))
    }

    fn went_through(ev: &[Event]) -> bool {
        ev.iter().any(|e| matches!(e, Event::Log(l) if l.contains("went through door 415_door04")))
    }

    // A rifle's full metal jacket round goes through BT02's shut paper door (5.56 FMJ has 936 at
    // 1.5 m, the door takes 300 x 2.0) and strikes whoever is behind it with what it has left; a
    // pistol's hollow point stops in the paper (9mm JHP: 541 - 300 x 3.0 is below 0)
    #[test]
    fn an_fmj_rifle_round_goes_through_bt02s_paper_door_and_a_jhp_pistol_round_stops_in_it() {
        const DOOR_Z: f32 = 32888.8;
        let Some((_, ev)) = shot_across_bt02s_paper_wall("5.56x45mm(FMJ)", DOOR_Z, 1) else { return };
        assert!(went_through(&ev), "{ev:?}");
        let hurt = (1..=10).filter(|&seed| shot_across_bt02s_paper_wall("5.56x45mm(FMJ)", DOOR_Z, seed).unwrap().0.players[1].hp < PLAYER_HP).count();
        let (sim, ev) = shot_across_bt02s_paper_wall("5.56x45mm(FMJ)", DOOR_Z, 1).unwrap();
        assert!(hurt > 0, "never hurt through the paper: {ev:?} players {:?}", sim.players.iter().map(|p| (p.player.pos, p.hp, p.current_room)).collect::<Vec<_>>());
        for seed in 1..=10 {
            let (sim, ev) = shot_across_bt02s_paper_wall("9mmP(JHP)", DOOR_Z, seed).unwrap();
            assert!(!went_through(&ev), "{ev:?}");
            assert_eq!(sim.players[1].hp, PLAYER_HP);
        }
        // A 9mm full metal jacket goes through too (203 - 300 x 0.26 = 125 left)
        assert!(went_through(&shot_across_bt02s_paper_wall("9mmP(FMJ)", DOOR_Z, 1).unwrap().1));
        // The suppressed M4's subsonic round stops in it (93 - 300 x 0.9 is below 0)
        let m4sd = Rc::new(crate::weapon::read(std::path::Path::new("data/kit/pw_m4sd.wpn")).expect("the suppressed M4"));
        assert!(m4sd.suppressed);
        let mut sim = standing_in("data/map/BT02/bt02.map", [SHOJI_X - 150.0, BT02_UPSTAIRS, DOOR_Z], 90.0).unwrap();
        sim.add_player([SHOJI_X + 60.0, BT02_UPSTAIRS, DOOR_Z]).unwrap();
        sim.arm(0, &[(m4sd, 3)]);
        sim.pvp = true;
        let mut ev = Vec::new();
        sim.bullet([SHOJI_X - 150.0, BT02_UPSTAIRS + 120.0, DOOR_Z], [1.0, 0.0, 0.0], Shooter::Player(0), &mut ev);
        assert!(!went_through(&ev), "{ev:?}");
        assert_eq!(sim.players[1].hp, PLAYER_HP);
    }

    // The wall beside the paper doors stops the same rifle round: level geometry is never gone
    // through
    #[test]
    fn the_wall_beside_bt02s_paper_door_stops_a_rifle_round() {
        const WALL_Z: f32 = 33100.0;
        let Some((sim, ev)) = shot_across_bt02s_paper_wall("5.56x45mm(FMJ)", WALL_Z, 1) else { return };
        let wall = sim.world.bullet_hit([SHOJI_X - 150.0, BT02_UPSTAIRS + 120.0, WALL_Z], [1.0, 0.0, 0.0], 400.0).expect("the wall");
        assert!(wall.door.is_none() && wall.dist < 200.0, "{wall:?}");
        assert!(!ev.iter().any(|e| matches!(e, Event::Log(l) if l.contains("went through door"))), "{ev:?}");
        for seed in 1..=10 {
            assert_eq!(shot_across_bt02s_paper_wall("5.56x45mm(FMJ)", WALL_Z, seed).unwrap().0.players[1].hp, PLAYER_HP);
        }
    }

    // A terrorist does not see through the shut paper door: the leaf is a box to the eye line
    #[test]
    fn a_terrorist_does_not_see_through_bt02s_shut_paper_door() {
        let Some(sim) = standing_in("data/map/BT02/bt02.map", [SHOJI_X - 150.0, BT02_UPSTAIRS, 32888.8], 90.0) else { return };
        let (behind, front) = ([SHOJI_X + 60.0, BT02_UPSTAIRS, 32888.8], [SHOJI_X - 150.0, BT02_UPSTAIRS, 32888.8]);
        let (rb, rf) = (sim.line_rooms(behind, None), sim.line_rooms(front, None));
        assert!(!sim.sight_clear([behind[0], behind[1] + 160.0, behind[2]], &rb, [front[0], front[1] + 117.0, front[2]], &rf));
    }

    // The shot's record of a round through the paper: the door it went through, with the energy it
    // kept, then what stopped it, all from the gun; its line ends beyond the door, and lists the
    // shut doorway it crossed
    #[test]
    fn the_record_of_a_round_through_a_paper_door_names_the_door_and_what_it_kept() {
        const DOOR_Z: f32 = 32888.8;
        let Some((_, _)) = shot_across_bt02s_paper_wall("5.56x45mm(FMJ)", DOOR_Z, 1) else { return };
        let mut sim = standing_in("data/map/BT02/bt02.map", [SHOJI_X - 150.0, BT02_UPSTAIRS, DOOR_Z], 90.0).unwrap();
        sim.add_player([SHOJI_X + 60.0, BT02_UPSTAIRS, DOOR_Z]).unwrap();
        sim.arm(0, &[(gun_of("5.56x45mm(FMJ)"), 3)]);
        sim.pvp = true;
        sim.trace_on = true;
        let from = [SHOJI_X - 150.0, BT02_UPSTAIRS + 120.0, DOOR_Z];
        let mut ev = Vec::new();
        sim.bullet(from, [1.0, 0.0, 0.0], Shooter::Player(0), &mut ev);
        let shots: Vec<&Trace> = sim.trace.iter().filter(|t| matches!(t, Trace::Shot { .. })).collect();
        assert_eq!(shots.len(), 1, "one round, one record: {:?}", sim.trace);
        let Trace::Shot { from: at, hits, line, .. } = shots[0] else { unreachable!() };
        assert_eq!(*at, from, "from the gun");
        let Some(Target::Door { name, left, dist, .. }) = hits.first() else { panic!("{hits:?}") };
        assert_eq!(name, "415_door04");
        assert!((left - 340.0).abs() < 2.0 && (dist - 144.0).abs() < 3.0, "{left} {dist}");
        assert!(hits.len() >= 2 && !matches!(hits.last(), Some(Target::Door { .. })), "it ends past the door: {hits:?}");
        let end_dist = match hits.last() { Some(Target::Actor { dist, .. } | Target::Wall { dist, .. }) => *dist, other => panic!("{other:?}") };
        assert!(end_dist > *dist, "{hits:?}");
        let line = line.as_ref().expect("a line");
        assert!(line.end.is_some_and(|e| e[0] > SHOJI_X), "{:?}", line.end);
        assert!(line.passed.iter().any(|p| matches!(p, Passed::Door { open, .. } if *open == 0.0)), "{:?}", line.passed);
        // And as a line of the event log
        let json = shots[0].to_json();
        assert!(json.contains("{\"kind\":\"door\",\"name\":\"415_door04\""), "{json}");
    }

    // A character's round goes through the paper too: someone behind 415_door04 with an M4 fires
    // out at the player in the garden
    #[test]
    fn a_characters_rifle_round_goes_through_bt02s_paper_door() {
        const DOOR_Z: f32 = 32888.8;
        let path = std::path::Path::new("data/map/BT02/bt02.map");
        if !path.exists() {
            return;
        }
        let at = [SHOJI_X + 60.0, BT02_UPSTAIRS, DOOR_Z];
        let level = Rc::new(crate::map::read(path).expect("the level loads"));
        let mut hurt = 0;
        for seed in 1..=10 {
            let mut characters = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc").expect("a model");
            let gun = characters.add_weapon("pw_m4.wpn").expect("the M4");
            let npc = Npc { pos: at, floor: at[1], yaw: 90.0, weapon: Some(gun), ..Default::default() };
            let mut sim = Sim::new(level.clone(), CollisionWorld::from_map(&level, Params::default()), Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }, Some(characters), vec![npc]);
            sim.add_player([SHOJI_X - 150.0, BT02_UPSTAIRS, DOOR_Z]);
            sim.rng = seed;
            let mut ev = Vec::new();
            sim.bullet([at[0], at[1] + 120.0, at[2]], [-1.0, 0.0, 0.0], Shooter::Character(0), &mut ev);
            assert!(went_through(&ev), "{ev:?}");
            hurt += usize::from(sim.players[0].hp < PLAYER_HP);
        }
        assert!(hurt > 0, "never hurt through the paper");
    }

    // Two paper doors in a row (415_door03 and 415_door011, across room 415): a 9mm full metal
    // jacket goes through both (125 left after the first, then about 45), a 5.56 one goes through
    // the first (336 left) and stops in the second (336 less a little, - 300 x 2.0)
    #[test]
    fn a_round_through_two_paper_doors_carries_what_the_first_left_it_into_the_second() {
        let (x, z) = (35930.0, 32300.0);
        let through = |ammo: &str| -> Option<Vec<String>> {
            let mut sim = standing_in("data/map/BT02/bt02.map", [x, BT02_UPSTAIRS, z], 0.0)?;
            sim.arm(0, &[(gun_of(ammo), 3)]);
            let mut ev = Vec::new();
            sim.bullet([x, BT02_UPSTAIRS + 120.0, z], [0.0, 0.0, 1.0], Shooter::Player(0), &mut ev);
            Some(ev.into_iter().filter_map(|e| match e { Event::Log(l) if l.contains("went through door") => Some(l), _ => None }).collect())
        };
        let Some(nine) = through("9mmP(FMJ)") else { return };
        assert_eq!(nine.len(), 2, "{nine:?}");
        assert!(nine[0].contains("415_door03 with 126") || nine[0].contains("415_door03 with 125"), "{nine:?}");
        assert!(nine[1].contains("415_door011 with 44 ") || nine[1].contains("415_door011 with 45 ") || nine[1].contains("415_door011 with 46 "), "{nine:?}");
        let rifle = through("5.56x45mm(FMJ)").unwrap();
        assert_eq!(rifle.len(), 1, "{rifle:?}");
        assert!(rifle[0].contains("415_door03"), "{rifle:?}");
    }

    // BT03's glass doors have no body for rays: a round and an eye go straight through one shut,
    // as through an open doorway, and nothing is "gone through"
    #[test]
    fn a_door_with_no_ray_body_lets_a_round_and_an_eye_through_shut() {
        let Some(probe) = standing_in("data/map/BT03/BT03.map", [0.0; 3], 0.0) else { return };
        let i = probe.doors.iter().position(|d| d.name == "408_doorglass1").expect("the glass door");
        let (c, n) = (probe.doors[i].center(0.0), probe.doors[i].normal());
        let feet = |side: f32, back: f32| {
            let (x, z) = (c[0] + n[0] * back * side, c[2] + n[2] * back * side);
            [x, probe.world.ground_at(x, z, c[1]).expect("a floor"), z]
        };
        let (shooter, target) = (feet(-1.0, 150.0), feet(1.0, 60.0));
        let mut hurt = 0;
        for seed in 1..=10 {
            let mut sim = standing_in("data/map/BT03/BT03.map", shooter, 0.0).unwrap();
            assert!(sim.door_states[i].closed());
            sim.add_player(target).unwrap();
            sim.arm(0, &[(gun_of("5.56x45mm(FMJ)"), 3)]);
            sim.pvp = true;
            sim.rng = seed;
            let eye = [shooter[0], shooter[1] + 120.0, shooter[2]];
            let dir = unit3([target[0] - shooter[0], 0.0, target[2] - shooter[2]]);
            let mut ev = Vec::new();
            sim.bullet(eye, dir, Shooter::Player(0), &mut ev);
            assert!(!ev.iter().any(|e| matches!(e, Event::Log(l) if l.contains("went through door"))), "{ev:?}");
            hurt += usize::from(sim.players[1].hp < PLAYER_HP);
            if seed == 1 {
                let (ra, rb) = (sim.line_rooms(shooter, None), sim.line_rooms(target, None));
                assert!(sim.sight_clear([target[0], target[1] + 160.0, target[2]], &rb, [shooter[0], shooter[1] + 117.0, shooter[2]], &ra), "an eye sees through it");
            }
        }
        assert!(hurt > 0, "never hurt through the glass door");
    }

    /// Every sound a tick makes, with whose it is
    fn sounds(events: &[Event]) -> Vec<(String, Option<SoundBy>)> {
        events.iter().filter_map(|e| match e {
            Event::Sound { name, by, .. } => Some((name.clone(), *by)),
            _ => None,
        }).collect()
    }

    #[test]
    fn a_sound_says_whose_doing_it_was() {
        if !std::path::Path::new("data/kit/gfcm.txt").exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        // A player's flashbang is theirs; a terrorist's, no player's
        for (by, want) in [(0, Some(SoundBy::Player(0))), (usize::MAX, None)] {
            let mut sim = teammates();
            let at = sim.players[1].player.pos;
            let by = if by == usize::MAX { Occupant { slot: usize::MAX, joined: 0 } } else { sim.occupant(by) };
            let def = Some(Rc::new(crate::equipment::GrenadeDef::flashbang()));
            sim.thrown.push(Thrown { grenade: Grenade { pos: [at[0], at[1] + 40.0, at[2]], vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None });
            let heard = sounds(&sim.tick(&[holding(), holding()], TICK));
            let bang = heard.iter().find(|(n, _)| n == "C_GRFLSH.WAV").unwrap_or_else(|| panic!("no bang: {heard:?}"));
            assert_eq!(bang.1, want, "{heard:?}");
        }
        // A shot that hurts a teammate: the hit and the cry are the shooter's
        let mut sim = teammates();
        let mut heard = sounds(&sim.tick(&[aim(0.0), holding()], TICK));
        for _ in 0..10 {
            heard.extend(sounds(&sim.tick(&[holding(), holding()], TICK)));
        }
        assert!(sim.players[1].hp < PLAYER_HP, "the shot missed");
        let hit: Vec<_> = heard.iter().filter(|(n, _)| n == "C_BHTHT.WAV").collect();
        assert!(!hit.is_empty() && hit.iter().all(|(_, by)| *by == Some(SoundBy::Player(0))), "{heard:?}");
    }

    /// A swinging door of the demo room, a quarter turn about its hinge, in no doorway
    fn demo_door(origin: V3) -> Door {
        Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
            seconds: 0.5, open_sound: "C_DROPEN.WAV".into(), close_sound: "C_DRSHUT.WAV".into(), portal: None, rooms: vec![], center_local: [0.0, 100.0, 50.0], thin_axis: 0,
            ray_body: crate::door::RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
        }
    }

    /// The demo room's doors at mixed states and none aimed, some on the move: the checksum
    /// before and after six ticks is the one the build before aims gave, so recordings made then
    /// keep matching
    #[test]
    fn the_checksum_without_aims_is_as_before() {
        let mut sim = demo();
        for (k, (open, opening)) in [(0.0, false), (0.25, true), (0.5, false), (1.0, true), (0.75, true)].into_iter().enumerate() {
            sim.doors.push(demo_door([400.0, 0.0, -300.0 + 150.0 * k as f32]));
            let mut s = DoorState::default();
            (s.open, s.opening) = (open, opening);
            sim.door_states.push(s);
        }
        let before = sim.checksum();
        for _ in 0..6 {
            sim.tick(&[holding()], TICK);
        }
        assert_eq!((before, sim.checksum()), (2043540165254212399, 13114917137950673647));
    }

    /// The look (quantized yaw and pitch) from `eye` straight at `at`, in the map's space
    fn look_toward(eye: V3, at: V3) -> (u16, u16) {
        let d = unit3([at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]]);
        (quantize((-d[0]).atan2(d[2]).to_degrees()), quantize(d[1].clamp(-1.0, 1.0).asin().to_degrees()))
    }

    /// Ticks for `seconds` with the player still, looking as they do; every event
    fn idle(sim: &mut Sim, seconds: f32) -> Vec<Event> {
        let look = sim.players[0].look;
        let input = Input { yaw: look.0, pitch: look.1, ..Input::default() };
        (0..(seconds / TICK).round() as usize).flat_map(|_| sim.tick(&[input], TICK)).collect()
    }

    /// The demo room with doors free to stop anywhere, and one door in reach straight ahead of
    /// the player, who looks at it
    fn aim_room() -> Sim {
        let mut sim = demo();
        sim.free_doors = true;
        sim.doors.push(demo_door([0.0, 0.0, -200.0]));
        sim.door_states.push(DoorState::default());
        let (eye, at) = (sim.eye(0), sim.doors[0].center(0.0));
        sim.players[0].look = look_toward(eye, at);
        sim
    }

    #[test]
    fn a_player_aims_the_door_they_face_and_it_stops_part_open() {
        let mut sim = aim_room();
        assert!(sim.set_door_aim(0, 0, 0.25));
        let events = idle(&mut sim, 1.0);
        assert_eq!(sim.door_states[0].open, 0.25);
        // From shut it makes the door's opening noise, and says so in the log
        assert!(events.iter().any(|e| matches!(e, Event::Sound { name, by: Some(SoundBy::Player(0)), .. } if name == "C_DROPEN.WAV")), "{events:?}");
        assert!(events.iter().any(|e| matches!(e, Event::Log(l) if l.ends_with("door d aimed 0.25"))), "{events:?}");
        // Aimed again from part open: no noise, as it did not start from shut
        assert!(sim.set_door_aim(0, 0, 0.5));
        let events = idle(&mut sim, 1.0);
        assert_eq!(sim.door_states[0].open, 0.5);
        assert!(!events.iter().any(|e| matches!(e, Event::Sound { name, .. } if name.starts_with("C_DR"))), "{events:?}");
    }

    #[test]
    fn use_on_a_door_aimed_0_25_with_opening_true_closes_it() {
        let mut sim = aim_room();
        assert!(sim.set_door_aim(0, 0, 0.25));
        idle(&mut sim, 1.0);
        assert!(sim.door_states[0].opening);
        let look = sim.players[0].look;
        sim.tick(&[Input { yaw: look.0, pitch: look.1, use_key: true, ..Input::default() }], TICK);
        assert_eq!((sim.door_states[0].aim, sim.door_states[0].opening), (None, false));
        idle(&mut sim, 1.0);
        assert!(sim.door_states[0].closed());
    }

    #[test]
    fn without_free_doors_an_aim_is_refused_and_doors_behave_as_before() {
        let (mut aimed, mut plain) = (aim_room(), aim_room());
        aimed.free_doors = false;
        plain.free_doors = false;
        assert!(!aimed.set_door_aim(0, 0, 0.25));
        let look = plain.players[0].look;
        for t in 0..90 {
            let input = Input { yaw: look.0, pitch: look.1, use_key: t == 5, ..Input::default() };
            let (a, b) = (aimed.tick(&[input], TICK), plain.tick(&[input], TICK));
            assert_eq!(format!("{a:?}"), format!("{b:?}"));
        }
        assert_eq!(aimed.door_states, plain.door_states);
        assert_eq!(aimed.door_states[0], DoorState { open: 1.0, opening: true, ..Default::default() });
        assert_eq!(aimed.checksum(), plain.checksum());
    }

    fn use_press(sim: &mut Sim) -> Vec<Event> {
        let look = sim.players[0].look;
        let input = Input { yaw: look.0, pitch: look.1, use_key: true, ..Input::default() };
        sim.tick(&[input], TICK)
    }

    fn door_sounds_in(events: &[Event]) -> Vec<String> {
        events.iter().filter_map(|e| match e { Event::Sound { name, .. } => Some(name.clone()), _ => None }).collect()
    }

    #[test]
    fn a_door_plays_its_records_open_sound_as_it_starts_to_open_and_its_close_sound_as_it_starts_to_close() {
        let mut sim = aim_room();
        sim.door_sounds = true;
        sim.free_doors = false;
        assert_eq!(door_sounds_in(&use_press(&mut sim)), ["C_DROPEN.WAV"]);
        // Nothing while the leaf runs and stops
        assert!(door_sounds_in(&idle(&mut sim, 1.0)).is_empty());
        assert_eq!(door_sounds_in(&use_press(&mut sim)), ["C_DRSHUT.WAV"]);
        assert!(door_sounds_in(&idle(&mut sim, 1.0)).is_empty());
    }

    #[test]
    fn a_use_press_runs_the_door_all_the_way_open_and_all_the_way_shut() {
        let mut sim = aim_room();
        sim.free_doors = false;
        use_press(&mut sim);
        idle(&mut sim, 1.0);
        assert_eq!(sim.door_states[0].open, 1.0);
        use_press(&mut sim);
        idle(&mut sim, 1.0);
        assert_eq!(sim.door_states[0].open, 0.0);
        assert!(sim.door_states[0].closed());
    }

    #[test]
    fn a_none_sound_is_the_wooden_doors_and_a_locked_door_rattles_and_a_picked_lock_clicks() {
        let mut sim = aim_room();
        sim.door_sounds = true;
        sim.free_doors = false;
        sim.doors[0].open_sound = "NONE".into();
        sim.doors[0].close_sound = "NONE".into();
        assert_eq!(door_sounds_in(&use_press(&mut sim)), ["E_DWODOP.wav"]);
        idle(&mut sim, 1.0);
        assert_eq!(door_sounds_in(&use_press(&mut sim)), ["E_DWODCL.wav"]);
        idle(&mut sim, 1.0);
        // Locked: the rattle, and nothing moves
        sim.gadgets.locked.push(0);
        assert_eq!(door_sounds_in(&use_press(&mut sim)), ["E_DLCKW.wav"]);
        idle(&mut sim, 1.0);
        assert_eq!(sim.door_states[0].open, 0.0);
        // Before the rule, a NONE door is silent and a locked one makes no sound
        let mut old = aim_room();
        old.free_doors = false;
        old.doors[0].open_sound = "NONE".into();
        assert!(door_sounds_in(&use_press(&mut old)).is_empty());
        old.gadgets.locked.push(0);
        idle(&mut old, 1.0);
    }

    #[test]
    fn a_door_a_hostage_opens_plays_the_same_sound_as_one_a_player_opens() {
        let mut sim = aim_room();
        sim.door_sounds = true;
        sim.doors[0].open_sound = "NONE".into();
        let player = door_sounds_in(&{ sim.free_doors = false; use_press(&mut sim) });
        let by_man = sim.door_start_sound(0, true);
        assert_eq!(player, [by_man.unwrap()]);
    }

    #[test]
    fn turning_free_doors_off_clears_the_aims() {
        let mut sim = aim_room();
        assert!(sim.set_door_aim(0, 0, 0.25));
        idle(&mut sim, 1.0);
        assert_eq!(sim.door_states[0].aim, Some(0.25));
        sim.free_doors = false;
        idle(&mut sim, TICK);
        assert_eq!(sim.door_states[0].aim, None);
        // Without its aim it goes the way it was going, all the way
        idle(&mut sim, 1.0);
        assert_eq!(sim.door_states[0].open, 1.0);
    }

    #[test]
    fn an_aim_out_of_reach_or_on_a_locked_door_is_refused() {
        // Across the room, out of a use's reach
        let mut far = demo();
        far.free_doors = true;
        far.doors.push(demo_door([0.0, 0.0, 300.0]));
        far.door_states.push(DoorState::default());
        let (eye, at) = (far.eye(0), far.doors[0].center(0.0));
        far.players[0].look = look_toward(eye, at);
        assert!(!far.set_door_aim(0, 0, 0.25));
        // In reach but behind the player: not the door a use would work
        let mut sim = aim_room();
        sim.doors.push(demo_door([0.0, 0.0, -520.0]));
        sim.door_states.push(DoorState::default());
        assert!(!sim.set_door_aim(0, 1, 0.25));
        // Locked, or blown off
        let mut locked = aim_room();
        locked.gadgets.locked.push(0);
        assert!(!locked.set_door_aim(0, 0, 0.25));
        let mut blown = aim_room();
        blown.gadgets.blown.push(0);
        assert!(!blown.set_door_aim(0, 0, 0.25));
        // A dead player, or no such player or door, or no amount at all
        let mut dead = aim_room();
        dead.players[0].respawn_at = Some(99.0);
        assert!(!dead.set_door_aim(0, 0, 0.25));
        let mut down = aim_room();
        down.players[0].hp = 0.0;
        assert!(!down.set_door_aim(0, 0, 0.25));
        assert!(!sim.set_door_aim(5, 0, 0.25));
        assert!(!sim.set_door_aim(0, 9, 0.25));
        assert!(!sim.set_door_aim(0, 0, f32::NAN));
        for s in [&far, &sim, &locked, &blown, &dead, &down] {
            assert!(s.door_states.iter().all(|d| d.aim.is_none() && d.open == 0.0));
        }
        // The door ahead, alive and free: it takes
        assert!(sim.set_door_aim(0, 0, 0.25));
    }

    #[test]
    fn a_restart_or_a_new_round_drops_the_noise_of_an_aim_made_before_it() {
        for restart in [true, false] {
            let mut sim = aim_room();
            sim.mark_start();
            assert!(sim.set_door_aim(0, 0, 0.25));
            if restart { sim.restart_scene(5) } else { sim.new_round(5) }
            let events = idle(&mut sim, TICK);
            assert!(!events.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "C_DROPEN.WAV")), "{events:?}");
            assert!(!events.iter().any(|e| matches!(e, Event::Log(l) if l.contains("aimed"))), "{events:?}");
            assert_eq!(sim.door_states[0], DoorState::default());
        }
    }

    #[test]
    fn a_blast_or_a_reset_drops_the_aim_and_moves_the_door_all_the_way() {
        let mut sim = aim_room();
        assert!(sim.set_door_aim(0, 0, 0.25));
        idle(&mut sim, 1.0);
        sim.blow_door(0);
        idle(&mut sim, 1.0);
        assert_eq!((sim.door_states[0].open, sim.door_states[0].aim), (1.0, None));
        let mut sim = aim_room();
        assert!(sim.set_door_aim(0, 0, 0.25));
        idle(&mut sim, 1.0);
        sim.set_doors_open(0.0);
        idle(&mut sim, 1.0);
        assert!(sim.door_states[0].closed());
    }

    /// rm05 with no terrorists, doors free to stop anywhere and the player at the spot of the
    /// stack card (smart-commands, tap-door-stacks); and the door that card taps, the one in its
    /// look. None without the game's data.
    fn rm05_stack_door() -> Option<(Sim, usize)> {
        let map = "data/map/rm05/rm05.map";
        if !std::path::Path::new(map).exists() {
            eprintln!("skipping: {map} not found");
            return None;
        }
        let setup = crate::net::proto::Setup { map: map.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).expect("rm05 builds");
        sim.god = true;
        sim.free_doors = true;
        let floor = sim.world.ground_at(32307.0, 27322.0, 32067.0 + 45.0).expect("the card's spot has a floor");
        assert_eq!(sim.add_player([32307.0, floor, 27322.0]), Some(0));
        let eye = sim.eye(0);
        let look = unit3([32307.0 - eye[0], 32180.0 - eye[1], 28200.0 - eye[2]]);
        let door = door_target_within(eye, look, &sim.doors, &sim.door_states, ORDER_REACH).expect("the card's door");
        assert!(matches!(sim.doors[door].motion, crate::door::Motion::Swing { .. }), "{} swings", sim.doors[door].name);
        assert!(sim.doors[door].portal.is_some(), "{} is in a doorway", sim.doors[door].name);
        Some((sim, door))
    }

    /// Aims `door` `amount` open from a step in front of it, as a player there would, then puts
    /// the player back where they were and lets the door get there
    fn aim_from_beside(sim: &mut Sim, door: usize, amount: f32) {
        let back = sim.players[0].player.pos;
        let (c, n) = (sim.doors[door].center(0.0), sim.doors[door].normal());
        let aimed = [1.0f32, -1.0].into_iter().any(|side| {
            let (x, z) = (c[0] + n[0] * side * 120.0, c[2] + n[2] * side * 120.0);
            let Some(floor) = sim.world.ground_at(x, z, c[1]) else { return false };
            sim.players[0].player = Player::new([x, floor, z]);
            let eye = sim.eye(0);
            sim.players[0].look = look_toward(eye, c);
            sim.set_door_aim(0, door, amount)
        });
        assert!(aimed, "{} aimed from in front of it", sim.doors[door].name);
        sim.players[0].player = Player::new(back);
        let seconds = sim.doors[door].seconds + 0.5;
        idle(sim, seconds);
        assert_eq!(sim.door_states[door].open, amount);
    }

    /// Across the doorway of a door aimed part open, along its shut face: a line through the
    /// middle of the gap between the leaf's free edge and where that edge stands shut, and one
    /// through the middle of the leaf. Each 300 long.
    fn gap_and_leaf_lines(sim: &Sim, door: usize) -> ((V3, V3), (V3, V3)) {
        let d = &sim.doors[door];
        let open = sim.door_states[door].open;
        let n = d.normal();
        // A swinging leaf runs out from its hinge: its free edge is twice as far out as its middle
        let mut edge = d.center_local;
        edge[d.run_axis()] *= 2.0;
        let (shut, now) = (d.place(edge, 0.0), d.place(edge, open));
        let gap: V3 = std::array::from_fn(|k| (shut[k] + now[k]) / 2.0);
        let across = |p: V3| -> (V3, V3) { (std::array::from_fn(|k| p[k] - n[k] * 150.0), std::array::from_fn(|k| p[k] + n[k] * 150.0)) };
        (across(gap), across(d.center(open)))
    }

    #[test]
    fn a_part_open_door_lets_sight_through_the_gap_and_the_leaf_still_stops_it() {
        let Some((mut sim, door)) = rm05_stack_door() else { return };
        // Shut, nothing is seen across it
        let (_, (a, b)) = gap_and_leaf_lines(&sim, door);
        assert!(sim.bot_sight_reach(a, b) < dist3(a, b) - 30.0, "seen through the shut door");
        aim_from_beside(&mut sim, door, 0.25);
        let ((ga, gb), (la, lb)) = gap_and_leaf_lines(&sim, door);
        let name = &sim.doors[door].name;
        assert!(sim.bot_sight_reach(ga, gb) >= dist3(ga, gb) - 1.0, "the gap of {name} is blocked at {:.0} of {:.0}", sim.bot_sight_reach(ga, gb), dist3(ga, gb));
        assert!(sim.bot_sight_reach(gb, ga) >= dist3(ga, gb) - 1.0, "the gap of {name} is blocked from the other side");
        assert!(sim.bot_sight_reach(la, lb) < dist3(la, lb) - 30.0, "seen through the leaf");
    }

    #[test]
    fn a_bullet_through_the_gap_passes_and_one_at_the_leaf_hits_it() {
        let Some((mut sim, door)) = rm05_stack_door() else { return };
        aim_from_beside(&mut sim, door, 0.25);
        let ((ga, gb), (la, lb)) = gap_and_leaf_lines(&sim, door);
        assert!(sim.shot_reach(ga, gb) >= dist3(ga, gb) - 1.0, "a round through the gap stopped at {:.0}", sim.shot_reach(ga, gb));
        assert!(sim.shot_reach(la, lb) < dist3(la, lb) - 30.0, "a round went through the leaf");
        // And the other way
        assert!(sim.shot_reach(gb, ga) >= dist3(ga, gb) - 1.0);
        assert!(sim.shot_reach(lb, la) < dist3(la, lb) - 30.0);
    }

    #[test]
    fn a_sound_carries_through_a_part_open_door() {
        let Some((mut sim, door)) = rm05_stack_door() else { return };
        let (_, (ear, at)) = gap_and_leaf_lines(&sim, door);
        let (ears, ats) = (sim.view_rooms(ear, None).0, sim.view_rooms(at, None).0);
        let reach = 1.5 * dist3(ear, at);
        // Shut, the door is a wall: heard faintly if at all
        idle(&mut sim, TICK);
        let shut = sim.carried(terrorist::Noise::Sound, at, reach, &ats, ear, &ears);
        assert!(shut.is_none_or(|c| c.faint), "heard plainly through the shut door: {shut:?}");
        aim_from_beside(&mut sim, door, 0.25);
        let open = sim.carried(terrorist::Noise::Sound, at, reach, &ats, ear, &ears);
        assert!(open.is_some_and(|c| !c.faint), "not heard plainly through the part open door: {open:?}");
    }

    #[test]
    fn a_grenade_bounces_off_a_part_open_leaf() {
        let Some((mut sim, door)) = rm05_stack_door() else { return };
        aim_from_beside(&mut sim, door, 0.25);
        let d = &sim.doors[door];
        let open = sim.door_states[door].open;
        // Which way the leaf faces as it stands now
        let mut face = d.center_local;
        face[1 - d.hinge()] += 1.0;
        let (c, f) = (d.center(open), d.place(face, open));
        let n = unit3([f[0] - c[0], f[1] - c[1], f[2] - c[2]]);
        for side in [1.0f32, -1.0] {
            let from: V3 = std::array::from_fn(|k| c[k] + n[k] * side * 100.0);
            let mut g = Grenade { pos: from, vel: mul3(n, -side * 600.0), fuse: 3.0, spin: 0.0, at_rest: false };
            let bounces: usize = (0..30).map(|_| g.update(TICK, &sim.world).len()).sum();
            let past = (g.pos[0] - c[0]) * n[0] + (g.pos[1] - c[1]) * n[1] + (g.pos[2] - c[2]) * n[2];
            assert!(bounces > 0 && past * side > 0.0, "a grenade from side {side} went through the leaf to {past:.0}");
        }
    }

    // Fear and the Stealth roll, as the original's (`Sim::fear_and_stealth`)

    /// Walks the player to and fro for `seconds`, or stands it still
    fn pace_about(sim: &mut Sim, seconds: f32, walk: bool) {
        for tick in 0..(seconds / TICK) as u32 {
            let mut i = Input { forward: walk, ..Input::default() };
            i.set_look(if tick / 60 % 2 == 0 { 0.0 } else { 180.0 }, 0.0);
            sim.tick(&[i], TICK);
        }
    }

    #[test]
    fn a_walking_player_rolls_for_noise_every_5_to_15_steps_and_a_still_one_never() {
        let mut sim = demo();
        sim.fear_and_stealth = true;
        pace_about(&mut sim, 10.0, true);
        // Four steps a second: the first sets the count, then a roll every 5 to 15 (a step or
        // two may be lost where it turns round)
        let rolls = sim.players[0].steps.rolls;
        assert!((2..=7).contains(&rolls), "{rolls} rolls in 40 steps");
        assert!(sim.players[0].steps.counting);
        pace_about(&mut sim, 0.5, false);
        let (steps, draws) = (sim.players[0].steps, sim.fear_rng);
        // Standing: no step, no roll, the count where it was (only fear's draws go on)
        pace_about(&mut sim, 5.0, false);
        assert_eq!(sim.players[0].steps, steps);
        assert_ne!(sim.fear_rng, draws);
        // Without the rule, no count at all
        let mut old = demo();
        pace_about(&mut old, 8.0, true);
        assert_eq!(old.players[0].steps, original_ai::FootCounter::default());
    }

    #[test]
    fn a_new_round_from_the_same_seed_rolls_and_fears_alike() {
        let mut sim = demo();
        sim.fear_and_stealth = true;
        sim.mark_start();
        // A round played, then the same round twice from one seed (`restart_scene` is
        // `new_round` with the players put back where they started, so that both walk alike)
        pace_about(&mut sim, 3.0, true);
        sim.new_round(9);
        let fresh = sim.fear_rng;
        pace_about(&mut sim, 2.0, true);
        sim.new_round(9);
        assert_eq!(sim.fear_rng, fresh, "a new round draws from its seed again");
        let round = |sim: &mut Sim| {
            sim.restart_scene(9);
            pace_about(sim, 4.0, true);
            sim.players[0].hp -= 5.0;
            pace_about(sim, 1.0, false);
            // The steps fall on the game's clock, which a new round does not set back, so the
            // count left may differ by a step or two; the draws and the rolls do not
            (sim.fear_rng, sim.players[0].steps.rolls, sim.players[0].fear.amount)
        };
        let first = round(&mut sim);
        let again = round(&mut sim);
        assert!(first.1 > 0);
        assert_eq!(first, again);
    }

    #[test]
    fn the_surface_under_a_walker_is_the_levels_surface_file_not_the_texture() {
        let mut sim = demo();
        // No surface file: no surface anywhere
        assert!(sim.surfaces.is_empty());
        assert_eq!(sim.floor_surface([0.0, 0.0, -350.0]), None);
        // The demo room's one texture, as the level's file gives it: the original's material
        sim.set_surfaces(&crate::stp::Surfaces::parse("bunker_slab_01.bmp\tWOD\r\nEnd\r\n"));
        assert_eq!(sim.surfaces, vec![crate::stp::material("WOD")]);
        assert_eq!(sim.floor_surface([0.0, 0.0, -350.0]), crate::stp::material("WOD"));
        // A file that does not list it: none
        sim.set_surfaces(&crate::stp::Surfaces::parse("other.bmp\tMET\r\n"));
        assert_eq!(sim.floor_surface([0.0, 0.0, -350.0]), None);
        // A level with no file beside it reads none
        sim.load_surfaces(std::path::Path::new("data/map/no-such-level/no-such-level.map"));
        assert!(sim.surfaces.is_empty());
    }

    #[test]
    fn a_hit_frightens_an_operative_and_it_calms_by_itself() {
        let mut sim = demo();
        sim.fear_and_stealth = true;
        pace_about(&mut sim, 0.5, false);
        assert_eq!(sim.players[0].fear.amount, 0.0);
        // Self-control 50 by default
        assert_eq!(sim.players[0].fear.level, -50);
        sim.players[0].hp -= 10.0;
        pace_about(&mut sim, TICK, false);
        let after = sim.players[0].fear.amount;
        assert!((4.8..=50.0).contains(&after), "{after}");
        // Alone, it calms 1 to 3 and 1 to 5 a second
        pace_about(&mut sim, 1.0, false);
        let calmed = after - sim.players[0].fear.amount;
        assert!(calmed >= (2.0f32).min(after) - 0.1 && calmed <= 8.1, "{calmed}");
        // Without the rule, none
        let mut old = demo();
        pace_about(&mut old, 0.5, false);
        old.players[0].hp -= 10.0;
        pace_about(&mut old, 0.5, false);
        assert_eq!(old.players[0].fear, original_ai::Fear::default());
    }

    #[test]
    fn door_sounds_play_at_priority_7() {
        let mut sim = demo();
        sim.door_sounds = true;
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        sim.doors.push(Door {
            name: "01_door01".into(), model: "01_door01".into(), model_index: 0, origin: [0.0; 3], axes: id,
            motion: crate::door::Motion::Slide { dir: [0.0, 1.0, 0.0], distance: 125.0 }, seconds: 2.5,
            open_sound: "E_dgarop.wav".into(), close_sound: "E_dgarcl.wav".into(), portal: None, rooms: vec![],
            center_local: [0.0, 100.0, 0.0], thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: 0.0,
            attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
        });
        sim.door_states.push(crate::door::DoorState::default());
        assert_eq!(sim.door_sound_priority("E_dgarop.wav"), Some(7));
        assert_eq!(sim.door_sound_priority("e_dgarcl.wav"), Some(7));
        assert_eq!(sim.door_sound_priority("gun.wav"), None);
        assert_eq!(sim.door_sound_priority("none"), None);
    }

    #[test]
    fn automatic_door_touchplates_open_all_leaves_reverse_immediately_and_block_manual_use() {
        let make = |auto_doors: bool| {
            let mut sim = demo();
            sim.auto_doors = auto_doors;
            sim.door_sounds = true;
            sim.locked_doors = true;
            sim.free_doors = true;
            sim.blocked_portals = vec![true];
            let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            for (k, sound) in ["E_dgarop.wav", "NONE", "E_dgarop.wav"].into_iter().enumerate() {
                sim.doors.push(Door {
                    name: format!("01_adoor0{}", k + 1),
                    model: format!("01_adoor0{}", k + 1),
                    model_index: 0,
                    origin: [0.0, 0.0, 0.0],
                    axes: id,
                    motion: crate::door::Motion::Slide { dir: [0.0, 1.0, 0.0], distance: 125.0 },
                    seconds: 2.5,
                    open_sound: sound.into(),
                    close_sound: if sound == "NONE" { "NONE".into() } else { "E_dgarcl.wav".into() },
                    portal: Some(0),
                    rooms: vec![1, 2],
                    center_local: [0.0, 100.0, 0.0],
                    thin_axis: 2,
                    ray_body: crate::door::RayBody::Box,
                    resistance: 0.0,
                    attachments: Vec::new(),
                    start_locked: false,
                    auto: true,
                    anim: None, loop_sound: String::new(),
                });
                sim.door_states.push(DoorState::default());
                sim.knobs.push(Some(([-20.0, 80.0, -20.0], [20.0, 120.0, 20.0])));
            }
            // Paired non-overlapping plates across z = 0 (4 cm gap: [-122, -2] and [2, 122])
            sim.touchplates = vec![
                crate::door::Touchplate {
                    name: "01_adtplate01".into(), origin: [0.0, 0.0, -62.0], axes: id,
                    min: [-80.0, 0.0, -60.0], max: [80.0, 25.0, 60.0],
                    filter: crate::door::TouchFilter::All, doors: vec![0, 1, 2],
                },
                crate::door::Touchplate {
                    name: "01_adtplate02".into(), origin: [0.0, 0.0, 62.0], axes: id,
                    min: [-80.0, 0.0, -60.0], max: [80.0, 25.0, 60.0],
                    filter: crate::door::TouchFilter::All, doors: vec![0, 1, 2],
                },
            ];
            sim.touchplate_pressed = vec![false; sim.touchplates.len()];
            sim.players[0].player.pos = [0.0, 0.0, -200.0];
            sim.players[0].look = look_toward(sim.eye(0), [0.0, 100.0, 0.0]);
            sim
        };

        // v76: USE, HUD use_action, door_ahead, set_door_aim, and shotgun latch blast are all blocked on auto doors
        let mut sim = make(true);
        sim.players[0].player.pos = [0.0, 0.0, -150.0];
        let look = look_toward(sim.eye(0), [0.0, 100.0, 0.0]);
        sim.players[0].look = look;
        let (yaw, pitch) = Input { yaw: look.0, pitch: look.1, ..Input::default() }.look();
        let fwd = forward(yaw, pitch);
        assert_eq!(sim.door_ahead(0), None);
        assert_eq!(sim.use_action(0, fwd, true), None);
        assert!(!sim.set_door_aim(0, 0, 0.5));
        sim.tick(&[Input { yaw: look.0, pitch: look.1, use_key: true, ..Input::default() }], TICK);
        assert!(sim.door_states.iter().all(|s| !s.opening && s.open == 0.0));
        assert!(sim.blocked_portals[0]);

        // Shotgun latch blast cannot breach an automatic door under v76
        sim.arm(0, &[(pump_shotgun(), 3)]);
        let mut ev = Vec::new();
        assert!(!sim.breach_door(0, sim.eye(0), [0.0, 0.0, 1.0], Some(200.0), &mut ev));
        assert!(sim.door_states.iter().all(|s| s.closed()));

        // Observer camera over plate A must NOT trigger it while operative body stays off plate
        let obs = Input { yaw: look.0, pitch: look.1, observer: Some([0.0, sim.eye_height, -60.0]), ..Input::default() };
        sim.tick(&[obs], TICK);
        assert!(sim.door_states.iter().all(|s| s.closed()));

        // Step operative onto plate A (even while watched in observer mode): all 3 leaves open,
        // portal opens on first moving tick, leaf 1 ("NONE") stays silent while leaves 0 & 2 play E_dgarop.wav
        sim.players[0].player.pos = [0.0, 0.0, -60.0];
        let ev = sim.tick(&[obs], TICK);
        assert!(sim.touchplate_pressed[0]);
        assert!(sim.door_states.iter().all(|s| s.opening && s.open > 0.0));
        assert!(!sim.blocked_portals[0], "portal opens as soon as leaves start moving");
        let open_sounds: Vec<_> = ev.iter().filter_map(|e| match e {
            Event::Sound { name, by, .. } => Some((name.as_str(), *by)),
            _ => None,
        }).collect();
        assert_eq!(open_sounds, vec![("E_dgarop.wav", Some(SoundBy::Player(0))), ("E_dgarop.wav", Some(SoundBy::Player(0)))]);

        // Advance partway open, then step off plate A: immediately reverses closed with NO timer, neutral sound (by: None)
        for _ in 0..30 {
            sim.tick(&[holding()], TICK);
        }
        let mid_open = sim.door_states[0].open;
        assert!(mid_open > 0.1 && mid_open < 0.9, "mid_open={mid_open}");
        sim.players[0].player.pos = [0.0, 0.0, -200.0];
        let ev = sim.tick(&[holding()], TICK);
        assert!(!sim.touchplate_pressed[0]);
        assert!(sim.door_states.iter().all(|s| !s.opening && s.open < mid_open), "reversed immediately");
        let close_sounds: Vec<_> = ev.iter().filter_map(|e| match e {
            Event::Sound { name, by, .. } => Some((name.as_str(), *by)),
            _ => None,
        }).collect();
        assert_eq!(close_sounds, vec![("E_dgarcl.wav", None), ("E_dgarcl.wav", None)]);

        // Step onto plate B while still closing: immediately reverses open again (no busy cooldown)
        sim.players[0].player.pos = [0.0, 0.0, 60.0];
        sim.tick(&[holding()], TICK);
        assert!(sim.touchplate_pressed[1]);
        assert!(sim.door_states.iter().all(|s| s.opening));

        // Dead body resting on plate B holds it depressed
        sim.players[0].hp = 0.0;
        sim.players[0].respawn_at = Some(sim.time + 10.0);
        sim.tick(&[holding()], TICK);
        assert!(sim.touchplate_pressed[1], "dead operative body keeps plate depressed");
        assert!(sim.door_states.iter().all(|s| s.opening));

        // Legacy (< 76): auto_doors == false -> plate does nothing and USE still toggles the door
        let mut old = make(false);
        old.players[0].player.pos = [0.0, 0.0, -60.0];
        let look = look_toward(old.eye(0), [0.0, 100.0, 0.0]);
        old.tick(&[Input { yaw: look.0, pitch: look.1, ..Input::default() }], TICK);
        assert!(old.door_states.iter().all(|s| s.closed()), "plates inactive before v76");
        old.tick(&[Input { yaw: look.0, pitch: look.1, use_key: true, ..Input::default() }], TICK);
        assert!(old.door_states[0].opening, "manual USE still works before v76");
    }

    #[test]
    fn touchplate_name_filters_respect_team_and_vehicle() {
        let mut sim = demo();
        sim.auto_doors = true;
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        for k in 0..2 {
            let mut d = demo_door([0.0, 0.0, 0.0]);
            d.name = format!("auto_{k}");
            d.auto = true;
            sim.doors.push(d);
            sim.door_states.push(DoorState::default());
        }
        sim.touchplates = vec![
            crate::door::Touchplate {
                name: "01_adtplateteam01".into(), origin: [0.0, 0.0, 0.0], axes: id,
                min: [-60.0, 0.0, -60.0], max: [60.0, 25.0, 60.0],
                filter: crate::door::TouchFilter::Team, doors: vec![0],
            },
            crate::door::Touchplate {
                name: "101_adtplatevehicle01".into(), origin: [0.0, 0.0, 0.0], axes: id,
                min: [-60.0, 0.0, -60.0], max: [60.0, 25.0, 60.0],
                filter: crate::door::TouchFilter::Vehicle, doors: vec![1],
            },
        ];
        sim.touchplate_pressed = vec![false, false];

        // Put operative off plates, put terrorist NPC on plates: neither Team nor Vehicle triggers
        sim.players[0].player.pos = [300.0, 0.0, 300.0];
        sim.npcs.push(Npc { pos: [0.0, 90.0, 0.0], floor: 0.0, terrorist: true, ..Npc::default() });
        sim.tick(&[holding()], TICK);
        assert!(!sim.touchplate_pressed[0], "terrorist does not trigger team-only plate");
        assert!(!sim.touchplate_pressed[1], "terrorist does not trigger vehicle-only plate");

        // Move operative onto plates: Team triggers door 0, Vehicle still does not trigger door 1
        sim.players[0].player.pos = [0.0, 0.0, 0.0];
        sim.tick(&[holding()], TICK);
        assert!(sim.touchplate_pressed[0] && sim.door_states[0].opening);
        assert!(!sim.touchplate_pressed[1] && !sim.door_states[1].opening);
    }

    /// The demo room with one repeating animation in reach straight ahead of the player, who looks
    /// at it: an object or a door, sliding up and down (an oscillation) or turning about up (a loop)
    fn animated_room(repeat: crate::door::Repeat, object: bool, at_start: bool) -> Sim {
        use crate::door::{Anim, Motion, Repeat};
        let mut sim = demo();
        sim.animated_doors = true;
        let mut d = demo_door([0.0, 0.0, -200.0]);
        d.center_local = [0.0, 100.0, 0.0];
        d.motion = match repeat {
            Repeat::Oscillate | Repeat::Once => Motion::Slide { dir: [0.0, 1.0, 0.0], distance: 100.0 },
            Repeat::Loop => Motion::Loop { axis: [0.0, 1.0, 0.0] },
        };
        d.anim = Some(Anim { repeat, speed: if repeat == Repeat::Loop { 2.0 } else { 100.0 }, amount: 100.0, object, at_start });
        sim.door_states.push(DoorState::at_start(&d));
        sim.doors.push(d);
        let (eye, at) = (sim.eye(0), sim.doors[0].center(0.0));
        sim.players[0].look = look_toward(eye, at);
        sim
    }

    fn use_input(sim: &Sim, slot: usize, use_key: bool) -> Input {
        let look = sim.players[slot].look;
        Input { yaw: look.0, pitch: look.1, use_key, ..Input::default() }
    }

    #[test]
    fn a_used_door_of_the_oscillating_type_goes_on_turning_round_and_a_use_reverses_it() {
        let mut sim = animated_room(crate::door::Repeat::Oscillate, false, false);
        assert!(sim.door_states[0].still);
        sim.tick(&[use_input(&sim, 0, true)], TICK);
        assert!(sim.door_states[0].opening && !sim.door_states[0].still);
        // A second a way: 100 a second over 100. Watch two whole swings: it goes to both ends, twice
        let (mut tops, mut bottoms, mut was) = (0, 0, sim.door_states[0].open);
        for _ in 0..450 {
            sim.tick(&[use_input(&sim, 0, false)], TICK);
            let o = sim.door_states[0].open;
            tops += (o >= 1.0 && was < 1.0) as u32;
            bottoms += (o <= 0.0 && was > 0.0) as u32;
            was = o;
        }
        assert!(tops >= 2 && bottoms >= 2, "tops {tops}, bottoms {bottoms}");
        assert!(!sim.door_states[0].still);
        // A use mid-swing reverses it and it goes on
        while sim.door_states[0].open < 0.3 || !sim.door_states[0].opening {
            sim.tick(&[use_input(&sim, 0, false)], TICK);
        }
        let at = sim.door_states[0].open;
        sim.tick(&[use_input(&sim, 0, true)], TICK);
        sim.tick(&[use_input(&sim, 0, false)], TICK);
        assert!(!sim.door_states[0].opening && sim.door_states[0].open < at, "reversed");
        sim.tick(&[use_input(&sim, 0, false)], TICK);
        assert!(sim.door_states[0].open < at - 0.01 && !sim.door_states[0].still);
    }

    /// The demo room with a plate under (`spot`) driving door 0 of `animated_room`
    fn plated(sim: &mut Sim, spot: V3) {
        sim.auto_doors = true;
        sim.touchplates = vec![crate::door::Touchplate {
            name: "plate".into(), origin: spot, axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            min: [-60.0, 0.0, -60.0], max: [60.0, 25.0, 60.0], filter: crate::door::TouchFilter::All, doors: vec![0],
        }];
        sim.touchplate_pressed = vec![false];
    }

    #[test]
    fn an_animated_object_is_not_used_by_the_use_key_and_takes_no_use_from_a_door() {
        let mut object = animated_room(crate::door::Repeat::Loop, true, false);
        let (yaw, pitch) = use_input(&object, 0, false).look();
        let (eye, look) = (object.eye(0), forward(yaw, pitch));
        let look = [look[0], look[1], -look[2]];
        assert_eq!(object.usable_door(eye, look), None, "an object is nobody's to use");
        for t in 0..10 {
            object.tick(&[use_input(&object, 0, t == 2)], TICK);
        }
        assert!(object.door_states[0].still && object.door_states[0].open == 0.0, "the use key did nothing");
        // The same record as a door is used
        let door = animated_room(crate::door::Repeat::Loop, false, false);
        assert_eq!(door.usable_door(door.eye(0), look), Some(door.doors.len() - 1));
    }

    #[test]
    fn a_plate_starts_and_stops_an_animated_object_the_same_for_the_player_an_ai_man_and_an_observed_run() {
        // The plate is driven by whoever stands on it at tick 5 and steps off at tick 60: the player,
        // or an operative the AI plays (a player slot) while the first slot only watches
        let run = |by_ai: bool| {
            let mut sim = animated_room(crate::door::Repeat::Loop, true, false);
            plated(&mut sim, [300.0, 0.0, 300.0]);
            let man = sim.add_player([-300.0, 0.0, -300.0]).unwrap();
            let user = if by_ai { man } else { 0 };
            let other = if by_ai { 0 } else { man };
            let off = [-300.0, 0.0, -300.0];
            sim.players[0].player.pos = off;
            sim.players[man].player.pos = [-300.0, 0.0, -200.0];
            let watch = Input { observer: Some([0.0, sim.eye_height, -300.0]), ..Input::default() };
            let mut trace = Vec::new();
            for t in 0..120 {
                sim.players[user].player.pos = if (5..60).contains(&t) { [300.0, 0.0, 300.0] } else { off };
                let mut inputs = vec![Input::default(); 2];
                inputs[other] = if by_ai { watch } else { Input::default() };
                sim.tick(&inputs, TICK);
                trace.push(sim.door_states[0]);
            }
            trace
        };
        let (player, ai) = (run(false), run(true));
        assert_eq!(player, ai, "who steps on the plate changes nothing");
        // Still, then turning forward (an object starts going forward), then stopped where it was,
        // its direction kept
        assert!(player[3].still && player[3].open == 0.0 && player[3].opening);
        assert!(!player[10].still && player[10].open > 0.0 && player[40].open > player[10].open);
        assert!(player[70].still && player[70].open == player[119].open && player[70].open > player[40].open);
        assert!(player[70].opening, "direction kept");
    }

    /// `door_sim`'s sliding leaf (shut it spans x -100 to 0; open, 0 to 100), the rule on, with the
    /// player standing at `man` and the leaf heading open from `open`
    fn leaf_with_a_man(man: V3, open: f32) -> Sim {
        let leaf = ([-100.0, 0.0, -2.0], [0.0, 200.0, 2.0]);
        let mut sim = door_sim(leaf, crate::door::Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 100.0 }, open, true);
        sim.animated_doors = true;
        sim.players[0].player.pos = man;
        sim
    }

    /// Ticks `n` times with the player held at `at`
    fn hold_at(sim: &mut Sim, at: V3, n: usize) {
        for _ in 0..n {
            sim.players[0].player.pos = at;
            sim.tick(&[Input::default()], TICK);
        }
    }

    #[test]
    fn a_man_in_the_way_holds_a_leaf_and_it_waits_after_he_is_gone_before_it_moves_on() {
        let ahead = [20.0, 0.0, 0.0];
        let mut sim = leaf_with_a_man(ahead, 0.0);
        hold_at(&mut sim, ahead, 60);
        assert_eq!(sim.door_states[0].open, 0.0, "held where it stands");
        assert!(sim.door_states[0].blocked && sim.door_states[0].opening, "no reverse");
        // Gone: it waits (a little under 0.4 s of ticks) and then goes on
        let gone = [900.0, 0.0, 900.0];
        hold_at(&mut sim, gone, 20);
        assert_eq!(sim.door_states[0].open, 0.0, "still waiting after a third of a second");
        hold_at(&mut sim, gone, 10);
        assert!(sim.door_states[0].open > 0.0 && !sim.door_states[0].blocked, "moved on: {:?}", sim.door_states[0]);
        // He comes back in its way later: held again
        let at = sim.door_states[0].open;
        let near = [at * 100.0 + 20.0, 0.0, 0.0];
        hold_at(&mut sim, near, 10);
        assert!(sim.door_states[0].blocked, "{:?}", sim.door_states[0]);
    }

    #[test]
    fn a_man_behind_the_moving_leaf_or_a_dead_one_or_one_far_off_does_not_hold_it() {
        // The leaf slides to +x: a man by its trailing edge (x -100) is behind it
        let mut sim = leaf_with_a_man([-130.0, 0.0, 0.0], 0.0);
        hold_at(&mut sim, [-130.0, 0.0, 0.0], 10);
        assert!(sim.door_states[0].open > 0.0 && !sim.door_states[0].blocked, "behind: {:?}", sim.door_states[0]);
        // Ahead but down
        let mut sim = leaf_with_a_man([20.0, 0.0, 0.0], 0.0);
        sim.players[0].hp = 0.0;
        hold_at(&mut sim, [20.0, 0.0, 0.0], 10);
        assert!(sim.door_states[0].open > 0.0, "a dead body: {:?}", sim.door_states[0]);
        // Ahead, beyond his own width from the leaf
        let mut sim = leaf_with_a_man([60.0, 0.0, 0.0], 0.0);
        hold_at(&mut sim, [60.0, 0.0, 0.0], 5);
        assert!(sim.door_states[0].open > 0.0 && !sim.door_states[0].blocked, "far: {:?}", sim.door_states[0]);
    }

    #[test]
    fn an_oscillating_door_held_on_the_tick_it_reaches_an_end_still_turns_round() {
        // At the far end it turns to go back, so the man who holds it is behind the leaf's trailing edge
        let behind = [-31.0, 0.0, 0.0];
        let mut sim = leaf_with_a_man(behind, 0.99);
        sim.doors[0].anim = Some(crate::door::Anim { repeat: crate::door::Repeat::Oscillate, speed: 100.0, amount: 100.0, object: false, at_start: false });
        sim.door_states[0] = DoorState { open: 0.99, opening: true, ..DoorState::default() };
        hold_at(&mut sim, behind, 3);
        let s = sim.door_states[0];
        assert!(s.open == 0.99 && !s.opening && s.blocked, "held at the old place, turned round: {s:?}");
        // He goes, it waits, then it goes back from the end
        hold_at(&mut sim, [900.0, 0.0, 900.0], 40);
        assert!(sim.door_states[0].open < 0.99 && !sim.door_states[0].opening, "{:?}", sim.door_states[0]);
    }

    #[test]
    fn an_animated_object_is_held_by_no_one_though_the_same_leaf_as_a_door_is() {
        for (object, moves) in [(true, true), (false, false)] {
            let mut sim = leaf_with_a_man([20.0, 0.0, 0.0], 0.0);
            sim.doors[0].anim = Some(crate::door::Anim { repeat: crate::door::Repeat::Oscillate, speed: 100.0, amount: 100.0, object, at_start: true });
            sim.door_states[0] = DoorState { opening: true, ..DoorState::default() };
            hold_at(&mut sim, [20.0, 0.0, 0.0], 10);
            assert_eq!(sim.door_states[0].open > 0.0, moves, "object {object}: {:?}", sim.door_states[0]);
        }
    }

    #[test]
    fn a_turning_leaf_is_never_held_by_anyone_wherever_he_stands() {
        let swing = |open: f32| {
            let leaf = ([-2.0, 0.0, 0.0], [2.0, 200.0, 100.0]);
            let mut sim = door_sim(leaf, crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 }, open, true);
            sim.animated_doors = true;
            // A man 20 off the leaf's face, at its middle, on the side it turns to
            let a = open * std::f32::consts::FRAC_PI_2;
            let mid = [50.0 * a.sin(), 0.0, 50.0 * a.cos()];
            let man = [mid[0] + 20.0 * a.cos(), 0.0, mid[2] - 20.0 * a.sin()];
            hold_at(&mut sim, man, 3);
            sim.door_states[0]
        };
        for open in [0.0, 0.2, 0.4] {
            let s = swing(open);
            assert!(!s.blocked && s.open > open, "from {open}: {s:?}");
        }
    }

    #[test]
    fn a_man_above_the_leaf_does_not_hold_it_and_a_held_leaf_starts_its_wait_when_he_goes() {
        // Over its top (200): his cylinder starts higher
        let mut sim = leaf_with_a_man([20.0, 250.0, 0.0], 0.0);
        hold_at(&mut sim, [20.0, 250.0, 0.0], 3);
        assert!(sim.door_states[0].open > 0.0, "above: {:?}", sim.door_states[0]);
        // Held, then he goes, the wait starts; a man touching it from behind does not stop it going on
        let mut sim = leaf_with_a_man([20.0, 0.0, 0.0], 0.0);
        hold_at(&mut sim, [20.0, 0.0, 0.0], 5);
        assert!(sim.door_states[0].blocked);
        hold_at(&mut sim, [900.0, 0.0, 900.0], 5);
        let waiting = sim.door_states[0].wait;
        assert!(waiting.is_some_and(|w| w < crate::door::BLOCK_WAIT), "{waiting:?}");
    }

    /// The demo room with an animated object (the record's fourth sound `loop.wav`) of `repeat`
    fn sounding_object(repeat: crate::door::Repeat, at_start: bool) -> Sim {
        let mut sim = animated_room(repeat, true, at_start);
        let last = sim.doors.len() - 1;
        sim.doors[last].loop_sound = "loop.wav".into();
        sim.door_states[last] = DoorState::at_start(&sim.doors[last]);
        sim
    }

    #[test]
    fn an_objects_loop_sound_plays_from_the_start_goes_on_when_it_stops_by_itself_and_only_a_toggle_stops_it() {
        let mut sim = sounding_object(crate::door::Repeat::Once, false);
        let i = sim.doors.len() - 1;
        let on = |sim: &Sim| sim.door_loops().into_iter().find(|l| l.0 == i).map(|l| l.3);
        assert_eq!(on(&sim), Some(true), "still, and sounding from the start");
        assert_eq!(sim.door_loops()[0].1, "loop.wav");
        // A toggle starts it moving and the sound goes on; it runs its amount and stops, the sound on
        assert!(sim.press_door(i));
        for _ in 0..200 {
            sim.tick(&[holding()], TICK);
        }
        assert!(sim.door_states[i].still && sim.door_states[i].open == 1.0 && on(&sim) == Some(true), "{:?}", sim.door_states[i]);
        // The next toggle starts it (at its end: no motion) and the one after stops both
        assert!(sim.press_door(i));
        assert_eq!(on(&sim), Some(true));
        assert!(!sim.press_door(i));
        assert_eq!(on(&sim), Some(false));
        assert!(sim.press_door(i));
        assert_eq!(on(&sim), Some(true));
        // It follows the object
        let moving = sounding_object(crate::door::Repeat::Oscillate, true);
        let at = moving.door_loops()[0].2;
        let mut moving = moving;
        for _ in 0..30 {
            moving.tick(&[holding()], TICK);
        }
        assert_ne!(moving.door_loops()[0].2, at, "the sound is where the object is");
        // Without the rule nothing sounds
        moving.animated_doors = false;
        assert_eq!(moving.door_loops()[0].3, false);
    }

    #[test]
    fn a_looping_object_with_the_moving_flag_turns_from_the_start_and_wraps() {
        let mut sim = animated_room(crate::door::Repeat::Loop, true, true);
        assert!(!sim.door_states[0].still);
        let mut wrapped = false;
        let mut was = 0.0;
        for _ in 0..400 {
            sim.tick(&[holding()], TICK);
            let o = sim.door_states[0].open;
            wrapped |= o < was;
            assert!((0.0..crate::door::TURN).contains(&o), "{o}");
            was = o;
        }
        assert!(wrapped, "a whole turn is 3 seconds at 2 a second");
    }

    #[test]
    fn before_the_rule_a_repeating_animation_stands_where_it_is_and_leaves_the_checksum_alone() {
        let mut with = animated_room(crate::door::Repeat::Loop, true, true);
        with.animated_doors = false;
        let mut without = demo();
        without.players[0].look = with.players[0].look;
        let before = (with.checksum(), without.checksum());
        assert_eq!(before.0, before.1);
        for t in 0..60 {
            let press = t == 5;
            with.tick(&[use_input(&with, 0, press)], TICK);
            without.tick(&[Input { yaw: with.players[0].look.0, pitch: with.players[0].look.1, use_key: press, ..Input::default() }], TICK);
        }
        assert_eq!(with.door_states[0].open, 0.0);
        assert_eq!(with.checksum(), without.checksum());
    }

    #[test]
    fn a_plate_starts_and_reverses_a_repeating_door_and_never_stops_it_even_for_an_observed_body() {
        use crate::door::{Anim, Motion, Repeat};
        let mut sim = demo();
        sim.auto_doors = true;
        sim.animated_doors = true;
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut d = demo_door([0.0, 0.0, 0.0]);
        d.auto = true;
        d.motion = Motion::Slide { dir: [0.0, 1.0, 0.0], distance: 100.0 };
        d.anim = Some(Anim { repeat: Repeat::Oscillate, speed: 100.0, amount: 100.0, object: false, at_start: false });
        sim.door_states.push(DoorState::at_start(&d));
        sim.doors.push(d);
        sim.touchplates = vec![crate::door::Touchplate {
            name: "plate".into(), origin: [0.0, 0.0, 0.0], axes: id, min: [-60.0, 0.0, -60.0], max: [60.0, 25.0, 60.0],
            filter: crate::door::TouchFilter::All, doors: vec![0],
        }];
        sim.touchplate_pressed = vec![false];
        // The body off the plate, watched from an observer camera: nothing moves
        sim.players[0].player.pos = [300.0, 0.0, 300.0];
        let obs = Input { observer: Some([300.0, sim.eye_height, 300.0]), ..Input::default() };
        sim.tick(&[obs], TICK);
        assert!(sim.door_states[0].still && sim.door_states[0].open == 0.0);
        // Onto the plate: it starts, and goes on past the far end
        sim.players[0].player.pos = [0.0, 0.0, 0.0];
        sim.tick(&[obs], TICK);
        assert!(sim.touchplate_pressed[0] && !sim.door_states[0].still && sim.door_states[0].opening);
        for _ in 0..90 {
            sim.tick(&[obs], TICK);
        }
        assert!(!sim.door_states[0].still);
        // Off the plate mid-swing: it reverses, and still does not stop
        while sim.door_states[0].open < 0.3 || !sim.door_states[0].opening {
            sim.tick(&[obs], TICK);
        }
        sim.players[0].player.pos = [300.0, 0.0, 300.0];
        sim.tick(&[obs], TICK);
        assert!(!sim.touchplate_pressed[0] && !sim.door_states[0].opening && !sim.door_states[0].still);
        for _ in 0..240 {
            sim.tick(&[obs], TICK);
            assert!(!sim.door_states[0].still);
        }
    }

    #[test]
    fn keep_on_floor_ignores_void_while_on_ground_and_observer_return_clears_last_stand() {
        let mut sim = demo();
        sim.set_floor_bound(true);
        sim.floor_stand_safe = true;
        // Stand on the floor first so last_stand records a valid floor spot
        sim.players[0].player.pos = [0.0, 0.0, 0.0];
        sim.players[0].player.on_ground = true;
        sim.keep_on_floor(0);
        let safe = sim.players[0].last_stand.expect("safe floor recorded");
        assert_eq!(safe, [0.0, 0.0, 0.0]);
        // Simulate push_out_of_walls pushing a standing body over a bottomless void while on_ground is still true
        let void = [50000.0, 0.0, 50000.0];
        assert!(sim.world.no_floor_below(void));
        sim.players[0].player.pos = void;
        sim.players[0].player.on_ground = true;
        sim.keep_on_floor(0);
        assert_eq!(sim.players[0].last_stand, Some(safe), "must not overwrite last_stand with void");
        assert_eq!(sim.players[0].player.pos, safe, "must restore body to safe floor");

        // Observer drop-in over a void must not warp back to pre-observer last_stand
        sim.players[0].player.pos = safe;
        sim.players[0].last_stand = Some(safe);
        sim.tick(&[Input { observer: Some([void[0], void[1] + sim.eye_height, void[2]]), ..Input::default() }], TICK);
        sim.tick(&[Input::default()], TICK);
        assert!(sim.players[0].player.pos[0] > 10000.0, "observer drop-in should not warp back to pre-observer last_stand: {:?}", sim.players[0].player.pos);

        // Pre-v84 recordings (`floor_stand_safe = false`) keep v77 behavior unchanged
        sim.floor_stand_safe = false;
        sim.players[0].player.pos = safe;
        sim.players[0].last_stand = Some(safe);
        sim.players[0].player.pos = void;
        sim.players[0].player.on_ground = true;
        sim.keep_on_floor(0);
        assert_eq!(sim.players[0].last_stand, Some(void), "v77 replay keeps old last_stand behavior");
    }

    #[test]
    fn new_round_and_restart_scene_clear_cleared_rooms() {
        let mut sim = demo();
        sim.mark_start();
        sim.cleared_rooms.insert(42);
        sim.new_round(7);
        assert!(sim.cleared_rooms.is_empty(), "new_round must clear cleared_rooms");
        sim.cleared_rooms.insert(99);
        sim.restart_scene(8);
        assert!(sim.cleared_rooms.is_empty(), "restart_scene must clear cleared_rooms");
    }
}

/// A level of two rooms to try the walls of a body's own rooms on (tests): the demo room (room 1), and room 2, which stands in
/// it over the floor from z = -100 to 150 with a floor and a wall of its own at z = 100. The operative stands in room 1 only.
#[cfg(test)]
pub(crate) mod two_rooms_fixture {
    use super::*;

    /// Room 2 is `volume` (x, y, z low, then high), its floor is at `floor_y` over z from -100 to 150; with `portal`, a
    /// doorway across the whole level at z = -100 joins it to room 1
    pub fn sim_with(volume: [f32; 6], floor_y: f32, portal: bool) -> Sim {
        use crate::map::{Portal, Room, Vertex};
        let mut map = crate::demo::map();
        let mut second: Room = map.rooms.rooms[0].clone();
        second.section_id = 2;
        second.section_name = "2".to_string();
        for b in second.sherman_levels.iter_mut().flat_map(|l| &mut l.tm_with_aabb) {
            b.aabb = volume;
        }
        map.rooms.rooms.push(second);
        if portal {
            let at = |x: f32, y: f32| Vertex { x, y, z: -100.0 };
            map.portals.portals.push(Portal { id: 1, name: "1".to_string(), coordinates: vec![at(-500.0, 0.0), at(500.0, 0.0), at(500.0, 300.0), at(-500.0, 300.0)], room: 1, opposite_room: 2 });
        }
        let level = Rc::new(map);
        let mut world = CollisionWorld::from_map(&level, crate::collision::Params::default());
        world.add_room_floor(2, floor_y, -100.0, 150.0);
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([-400.0, 0.0, -300.0]);
        sim.body_rooms = crate::recording::live_body_rooms();
        sim
    }

    pub fn sim(volume: [f32; 6], floor_y: f32) -> Sim {
        sim_with(volume, floor_y, false)
    }

    /// Room 2 stands over the floor from z = -100 to 150, as its own room, with no way between it and room 1
    pub fn wall_of_a_room_nobody_is_in() -> Sim {
        sim([-500.0, 0.0, -100.0, 500.0, 300.0, 150.0], 0.0)
    }

    /// As that, with the doorway across it at z = -100
    pub fn linked() -> Sim {
        sim_with([-500.0, 0.0, -100.0, 500.0, 300.0, 150.0], 0.0, true)
    }

    /// The wall of room 2 across it, put up after the walking graph is made (the graph does not know every prop)
    pub fn put_up_the_wall(sim: &mut Sim) {
        sim.world.add_room_wall(2, 100.0, 300.0, 500.0);
        // What is solid now, the new wall included
        sim.world.set_solid_rooms(sim.applied_rooms.as_deref());
    }
}
