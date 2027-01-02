//! What the server and clients say to each other.
//!
//! A client sends what its player does (`Input`, a few of the latest every time, so a lost
//! datagram costs nothing) and which snapshot it has seen last. The server sends snapshots: the
//! state of everything a client draws, with the events since the client last confirmed one.
//! Datagrams may be lost, repeated or reordered, and every message is meant to survive that.

use crate::sim::movement::Climb;
use std::collections::VecDeque;

use anyhow::{Result, bail, ensure};

use crate::bytes::{Before, Reader, Writer};
use crate::combat::NpcState;
use crate::grenade::Grenade;
use crate::ladder::{End, OnLadder, Phase as LadderPhase};
use crate::impact::Surface;
use crate::net::link::MAX_PACKET;
use crate::net::hands::{Devices, Hands};
use crate::sim::characters::REACTION_MOTIONS;
use crate::sim::aim::{Aim, Pace};
use crate::sim::squad::Said;
use crate::team_view::TeamView;
use crate::actor::Sex;
use crate::voice::Line;
use crate::sim::peek::{self, Peek};
use crate::mission::Difficulty;
use crate::net::round::{Outcome, Pause, Phase, RoundState};
use crate::sim::door_break::DoorThrow;
use crate::vehicle::CarSnap;
use crate::sim::{BlastKind, Cause, Ending, Event, Held, Input, MAX_PLAYERS, MOST_MEN, RoundStats, Side, Sim, Struck, Throw};

type V3 = [f32; 3];

/// Bumped whenever the messages change, so that a client and server that disagree notice
pub const PROTOCOL: u8 = 58;
/// The protocol before a terrorist who has given up was told apart from one who kneels (`NpcSnap::gave_up`): read in a replay only
const PROTOCOL_BEFORE_GIVING_UP: u8 = 57;
/// The protocol before a snapshot sent a peek whole, its frame in full and what it keeps besides (`PlayerSnap::peek_state`):
/// read in a replay only
const PROTOCOL_BEFORE_PEEK: u8 = 56;
/// The protocol before a character's gesture and reload were sent, and before a bullet's hit on the level, a character's
/// facing and a snapshot's numbers were packed smaller: read in a replay only
const PROTOCOL_BEFORE_GESTURES: u8 = 54;
/// The protocol before a player said how long his reload lasts and how many spare magazines he has
const PROTOCOL_BEFORE_RELOADS: u8 = 53;
/// The protocol before a player said which party he came with and his place in it (par+: splitscreen)
const PROTOCOL_BEFORE_PARTIES: u8 = 48;

/// The last protocol before a player could go on as another man: a snapshot now says whom its receiver plays, an input for whom it
/// is meant. A client tape may hold it, and only a replay reads it
const PROTOCOL_BEFORE_NEXT_MAN: u8 = 49;
/// The protocol before the welcome carried the host's active mods
const PROTOCOL_BEFORE_MODS: u8 = 47;

/// The last protocol before a bullet's hit on a door, an object or a car was told apart from any other sound: what it
/// wrote reads as it did, so only a replay needs it named
const PROTOCOL_BEFORE_HIT_SOUND: u8 = 46;

/// The last protocol before a broken pane said what struck it and with what damage, and a hit whether it was a pane's: a
/// client tape may hold it, and only a replay reads it, a broken pane as a bullet's
const PROTOCOL_BEFORE_GLASS: u8 = 45;
/// The last protocol before an input could carry the hand on a door and the acceptance said whether the host's doors
/// are free: read in a replay only
const PROTOCOL_BEFORE_DOOR_HAND: u8 = 43;

/// The last protocol before the snapshots said what a body on a ladder is doing there (`PlayerSnap::ladder`,
/// `NpcSnap::ladder`): read in a replay only, with a hostage hanging where it is told to be
const PROTOCOL_BEFORE_LADDER_PHASE: u8 = 44;

/// The last protocol before a player's own spread came with what it goes on from (`PlayerSnap::spread`)
const PROTOCOL_BEFORE_SPREAD: u8 = 42;

/// The last protocol before a bullet's stun was sent (`Event::Stunned`): read in a replay only, which has none
const PROTOCOL_BEFORE_STUNS: u8 = 41;

/// The last protocol before the snapshots said how far the level's objects have fallen: read in a replay only, with none fallen
const PROTOCOL_BEFORE_FALLS: u8 = 40;

/// The last protocol before the snapshots said which of the level's objects are broken or gone: read in a replay only, with all of
/// them whole
const PROTOCOL_BEFORE_OBJECTS: u8 = 39;

/// The last protocol before the snapshots said what is broken on a vehicle: read in a replay only, with all of it whole
const PROTOCOL_BEFORE_DAMAGE: u8 = 38;

/// The last protocol before the snapshots said where the mission's vehicles are: read in a replay only, with none
const PROTOCOL_BEFORE_VEHICLES: u8 = 37;

/// The protocol before the fire mode was sent (`PlayerSnap::fire`): the datagrams of a client tape of format 9 or 10 are in it, and
/// only a replay of one reads them
pub const PROTOCOL_BEFORE_FIRE_MODE: u8 = 31;

/// The last protocol before a terrorist's leg motion was sent (`NpcSnap::legs`): the datagrams of a client tape of format 11 are in it
/// (or in 32, which has the same snapshots), and only a replay of one reads them. Like the protocols before the fire mode, they are
/// read only when `old` allows it.
const PROTOCOL_BEFORE_LEGS: u8 = 33;

/// The last protocol before a destroyed door was sent (a door's flags and `Event::DoorDebris`): a client tape may hold it, and
/// only a replay reads it
const PROTOCOL_BEFORE_DOOR_GONE: u8 = 34;

/// The protocol of the snapshots before they said where a smoke cloud's canister is and how a launcher's round looks: read in a
/// replay only, with neither
const PROTOCOL_BEFORE_ROUNDS: u8 = 35;

/// The last protocol before a character on a ladder was sent (`NpcSnap::climb`): a client tape may hold it, and only a replay
/// reads it
const PROTOCOL_BEFORE_CLIMB: u8 = 36;

/// The protocol that first sent the fire mode: the ones before it (31) have players with no mode
const PROTOCOL_FIRE_MODE: u8 = 32;

/// The protocol before an input could carry the aim assist and the scope edges (control bits 5 and 6): the datagrams of a client tape
/// of format 11 are in it, and only a replay of one reads them (its other messages are those of 33)
const PROTOCOL_BEFORE_SCOPE: u8 = 32;

const MAGIC: u16 = 0x5252;

/// The most inputs sent in one datagram: the newest and the ones before it, in case those were lost
pub const INPUTS_PER_PACKET: usize = 8;

/// A character as the game starts: where it stands, and who it is
#[derive(Clone, Debug, PartialEq)]
pub struct NpcSetup {
    pub pos: V3,
    pub floor: f32,
    pub yaw: f32,
    pub scale: V3,
    pub stagger: f32,
    /// Which team member's face it wears
    pub actor: Option<u16>,
}

/// How the game was set up, which a client needs to set up the same level
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    /// The players' places in a game played by a plan (`net::seats`): place k is the player in slot k. Empty in every
    /// other game. `write_setup` leaves them out: a message and a tape each write them where they say
    pub seats: Vec<crate::net::seats::SeatKit>,
    /// The level's MAP file, or "demo" for the built-in box room
    pub map: String,
    pub model: String,
    /// The motion characters idle with
    pub idle: String,
    pub magazine: u32,
    pub ammo: u32,
    pub reserve: u32,
    pub grenades: u32,
    pub speed_scale: f32,
    pub seed: u64,
    pub culling: bool,
    /// Whether players can hurt each other, and their own side
    pub pvp: bool,
    pub friendly_fire: bool,
    /// Whether the dead come back, or wait for the next round
    pub respawn: bool,
    /// The host's additions to the original's rules, each off unless the host turned it on:
    /// climbing onto a ledge with the use key (`Sim::climb`), walking while leaning
    /// (`Sim::lean_move`) and the smoke grenade's cloud (`Sim::smoke_cloud`)
    pub climb: bool,
    pub lean_move: bool,
    pub smoke_cloud: bool,
    /// A shut door that still stands stops blasts and flashes (`Sim::doors_stop_blasts`). It goes with the game's acceptance, and
    /// in a server's recording it is the rule flag.
    pub doors_stop_blasts: bool,
    /// Doors are free to stop part open (`Sim::free_doors`), as the host's `fluid_doors` has them
    /// par+: fluid_doors
    pub fluid_doors: bool,
    /// The terrorists hear footsteps (`Sim::footsteps_heard`): the server's alone to know, as its terrorists alone hear; it
    /// is not sent to a client
    pub footsteps_heard: bool,
    /// The terrorists' numbers for the difficulty (`Sim::elite_balance`), when the host has the setting `elite_balance` on
    /// with the elite team: like `footsteps_heard` the server's alone to know, so it is not sent to a client
    /// par+: elite_balance
    pub elite_balance: Option<crate::sim::brain::balance::Balance>,
    /// Leaves are concealment (`Sim::set_leaf_concealment`): the server's alone to know, as it judges every shot and
    /// every terrorist's sight
    pub leaf_concealment: bool,
    /// Living men clear of walls (`Sim::body_clearance`): the server's alone to know, as it moves and judges every one
    pub body_clearance: bool,
    /// The over-the-shoulder camera is allowed (`cam3p`): a client whose host leaves it off keeps
    /// the older third-person camera. Sent last of the additions; it is the host's side of the
    /// `cam3p_modern` setting
    pub cam3p: bool,
    /// Bodies settle onto the floor under them when their fall ends (`Sim::corpse_settle`), the
    /// host's addition like the ones above
    pub corpse_settle: bool,
    /// How many times as fast as its motion a terrorist's death fall plays
    /// (`Sim::death_fall_speed`): 1 unless the host turned it up, ours like the ones above
    pub death_fall_speed: f32,
    /// The players' and operatives' guns handle as ours (`Sim::modern_handling`), not as their
    /// files have it: off unless the host turned it on, ours like the ones above
    pub modern_handling: bool,
    /// Bodies are laid down clear of the walls when killed (`Sim::corpse_clear`), the host's addition too
    pub corpse_clear: bool,
    /// The difficulty the host plays at, which weakens or hardens the mission's terrorists
    pub difficulty: Difficulty,
    /// In a team game, where each side's players start: Blue's and Gold's (`Sim::bases`), and
    /// the uniform each wears (a model of the players' body)
    pub bases: [Vec<V3>; 2],
    pub uniforms: [String; 2],
    /// Every pair of bases the host can choose from, the one in `bases` among them. Empty if
    /// there is no choice.
    pub base_pairs: Vec<BasePairSetup>,
    pub doors_open: Option<f32>,
    /// The mission whose terrorists stand in the level, placed with `seed` the same way by
    /// everyone, in place of `npcs`
    pub mission: Option<String>,
    pub npcs: Vec<NpcSetup>,
}

/// A pair of bases a team game can start from: its name in the game's text
/// (`ZONE_CSL_GROUP_1_DESC`), and where Blue's and Gold's players start
#[derive(Clone, Debug, PartialEq)]
pub struct BasePairSetup {
    pub name: String,
    pub bases: [Vec<V3>; 2],
}

/// The session's settings, which the host changes in the lobby
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Session {
    /// Goes up with each new lobby, countdown or results screen. Lobby commands made for an
    /// older one are dropped. An automatic countdown keeps the lobby's.
    pub generation: u32,
    pub host: Option<u8>,
    /// A round's time limit (seconds), or none
    pub time_limit: Option<u16>,
    pub friendly_fire: bool,
    /// Which of `Setup::base_pairs` the sides start from
    pub base_pair: u8,
    /// Whether the countdown began by itself. Players can cancel it by changing ready or side.
    pub auto_countdown: bool,
}

/// What a player asks for in the lobby. The last five are the host's alone.
#[derive(Clone, Debug, PartialEq)]
pub enum LobbyCommand {
    Side(Side),
    Ready(bool),
    /// A line for everyone's chat (`chat_text`), in any phase but Live
    Say(String),
    /// Done with the round's results (Debrief), once
    Continue,
    /// The host takes everyone from the results to the lobby, once they have continued
    ToLobby,
    Start,
    Stop,
    TimeLimit(Option<u16>),
    FriendlyFire(bool),
    BasePair(u8),
    /// In a split-screen hunt, from any place (par+: splitscreen): stand still and go on, a controller gone and back,
    /// and once the hunt is over or at any time, another like it or no more
    Pause,
    Resume,
    PadLost,
    PadBack,
    Again,
    EndHunt,
    /// In a hunt with the AI's men: an order to the team he leads, with the way he looks and what the tap was on when it says so
    Order(crate::sim::squad::Command, Option<(f32, f32)>, Option<crate::gesture::TapKind>),
}

/// The most characters a line of chat has
pub const CHAT_LENGTH: usize = 120;

/// A line of chat as it may be said: what the game's fonts can draw (printable Latin-1), with
/// no space at either end and no more than `CHAT_LENGTH` characters. None if nothing is left.
pub fn chat_text(text: &str) -> Option<String> {
    let kept: String = text.chars().filter(|c| matches!(c, ' '..='~' | '\u{a0}'..='\u{ff}')).collect();
    let kept: String = kept.trim().chars().take(CHAT_LENGTH).collect();
    let kept = kept.trim_end().to_string();
    (!kept.is_empty()).then_some(kept)
}

/// The most characters a player's name has
pub const NAME_LENGTH: usize = 24;

/// The name a player gets: what they asked for, as chat would keep it, trimmed and cut to
/// `NAME_LENGTH`, or "PLAYER n" if nothing is left. If a name in `taken` is the same, ignoring
/// case, " 2", " 3" and so on follow, with the name cut to make room.
pub fn player_name(asked: &str, slot: usize, taken: &[&str]) -> String {
    let kept: String = asked.chars().filter(|c| matches!(c, ' '..='~' | '\u{a0}'..='\u{ff}')).collect();
    let cut = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>().trim_end().to_string();
    let base = match cut(&kept, NAME_LENGTH) {
        b if b.is_empty() => format!("PLAYER {}", slot + 1),
        b => b,
    };
    let fold = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<String>();
    let free = |name: &str| !taken.iter().any(|t| fold(t) == fold(name));
    if free(&base) {
        return base;
    }
    (2..).map(|k| {
        let suffix = format!(" {k}");
        format!("{}{suffix}", cut(&base, NAME_LENGTH - suffix.len()))
    }).find(|n| free(n)).unwrap_or(base)
}

/// Who a player came with: the players of one PC are one party, each with his own place in it. One on a PC of his own is
/// the party of his token, at place 0 (par+: splitscreen)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartyPlace {
    pub party: u32,
    pub place: u8,
}

impl PartyPlace {
    pub fn alone(token: u32) -> PartyPlace {
        PartyPlace { party: token, place: 0 }
    }
}

/// What a client sends
#[derive(Clone, Debug, PartialEq)]
pub enum ToServer {
    /// Ask to join. `token` is picked by the client and goes on everything it sends, so that a
    /// stranger cannot speak for it. `build` says which version of the game it is.
    /// `side` is the one the player would like, in a team game. `key` makes them the host if
    /// it is the server's host key, and is 0 for none. `with` is the party they come with.
    Connect { token: u32, build: String, side: Option<Side>, key: u64, name: String, with: PartyPlace },
    /// Player inputs starting at `first_seq`, ordered oldest to newest. `ack_snapshot` acknowledges
    /// the latest received snapshot tick. `view` is the server tick at which other players were
    /// shown when the newest input was sampled, in sixteenths of a tick. Zero means unknown. Lag
    /// compensation judges shots against other players' positions at that time. `round` identifies
    /// the round loaded by the client and acknowledges its setup.
    Input { token: u32, ack_snapshot: u32, first_seq: u32, view: u32, round: u16, slot: u8, inputs: Vec<Input> },
    /// Leave
    Leave { token: u32 },
    /// A lobby command, the `seq`th from this client, made in lobby `generation`. It is sent
    /// until a snapshot's `lobby_ack` reaches it.
    Lobby { token: u32, seq: u32, generation: u32, command: LobbyCommand },
}

/// What the server sends
#[derive(Clone, Debug, PartialEq)]
pub enum ToClient {
    /// You are in: this is your slot and how the game is set up
    /// `mods`: the host's active mods in order, which the player's must match
    Accept { token: u32, slot: u8, tick: u32, setup: Setup, mods: Vec<String> },
    /// You are not: why
    Refuse { token: u32, reason: String },
    Snapshot(Snapshot),
    /// The server is closing the connection, and why
    Goodbye { token: u32, reason: String },
    /// One of the parts of a message too big for a datagram (see `split`)
    Part { tick: u32, index: u8, count: u8, bytes: Vec<u8> },
}

/// The most of a message one part carries: a datagram less the part's own header
const PART: usize = MAX_PACKET - 10;

/// The most parts a message may be split into
pub const MAX_PARTS: usize = 16;

/// The most objects a snapshot says are not whole, three bytes each: a full snapshot keeps room for the rest in its parts
const MAX_OBJECT_STAGES: usize = 4096;

/// The most fallen objects a snapshot says, six bytes each: what stands on one destroyed thing is a handful
const MAX_FALLS: usize = 256;

/// The objects a snapshot says: by their number, those not whole of `stages`, the first `MAX_OBJECT_STAGES` of them
fn snapshot_objects(stages: impl Iterator<Item = u8>) -> Vec<(u16, u8)> {
    (0..=u16::MAX).zip(stages).filter(|o| o.1 != 0).take(MAX_OBJECT_STAGES).collect()
}

/// A message as datagrams: itself if it fits in one, or else in parts. A part lost loses the
/// whole, so only what must is split: a snapshot in full, or with many characters in it.
pub fn split(tick: u32, bytes: Vec<u8>) -> Vec<Vec<u8>> {
    if bytes.len() <= MAX_PACKET {
        return vec![bytes];
    }
    let count = bytes.len().div_ceil(PART);
    // Too big even in parts: it is not sent, and the server goes on
    if count > MAX_PARTS {
        eprintln!("a message of {} bytes is too big even in parts: not sent", bytes.len());
        return Vec::new();
    }
    bytes.chunks(PART).enumerate().map(|(index, chunk)| {
        let mut w = Writer::new();
        header(&mut w, 4);
        w.u32(tick);
        w.u8(index as u8);
        w.u8(count as u8);
        w.0.extend_from_slice(chunk);
        w.0
    }).collect()
}

/// The parts of messages that have come so far, put back together once all have
#[derive(Default)]
pub struct Parts {
    /// For a few ticks, the parts of that tick's message
    pending: VecDeque<(u32, Vec<Option<Vec<u8>>>)>,
}

impl Parts {
    /// Keep a part. Returns the whole message once it is the last to come.
    pub fn add(&mut self, tick: u32, index: u8, count: u8, bytes: Vec<u8>) -> Option<Vec<u8>> {
        let (index, count) = (index as usize, count as usize);
        if index >= count || count > MAX_PARTS {
            return None;
        }
        let at = match self.pending.iter().position(|(t, _)| *t == tick) {
            Some(at) => at,
            None => {
                // Only the newest few are waited for: an older one would be out of date
                if self.pending.len() == 4 {
                    self.pending.pop_front();
                }
                self.pending.push_back((tick, vec![None; count]));
                self.pending.len() - 1
            }
        };
        let parts = &mut self.pending[at].1;
        if parts.len() != count {
            return None;
        }
        parts[index] = Some(bytes);
        if parts.iter().any(Option::is_none) {
            return None;
        }
        let (_, parts) = self.pending.remove(at)?;
        Some(parts.into_iter().flatten().flatten().collect())
    }
}

/// A player as the others need to see them, and as they themselves need to know
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSnap {
    pub slot: u8,
    /// Occupant's join number, copied from `PlayerState::joined`.
    pub joined: u32,
    pub side: Option<Side>,
    pub pos: V3,
    pub vel_y: f32,
    pub on_ground: bool,
    pub crouched: bool,
    pub look: (u16, u16),
    pub controlled: bool,
    pub ammo: u32,
    pub reserve: u32,
    pub reload_until: Option<f32>,
    /// How long that reload lasts, and the count of spare magazines where the list of them says it
    pub reload_for: f32,
    pub spare_mags: Option<u32>,
    pub flash_until: f32,
    pub gun_trigger: bool,
    pub kills: u32,
    pub deaths: u32,
    pub hp: f32,
    pub wounds: u8,
    pub leg_wounds: u8,
    pub respawn_at: Option<f32>,
    /// What the latest hit set the body playing (see `PlayerState::hit`), and when it began.
    /// A fall lasts until the next round, so the whole time is sent; it changes only with a hit.
    pub hit: Option<(&'static str, f32)>,
    pub equipped_grenade: bool,
    pub grenades_left: u32,
    pub charge_from: Option<f32>,
    pub throw: Option<Throw>,
    /// What the receiver sees on screen, only for their own player
    pub message: Option<(String, f32)>,
    pub target_hp: Option<f32>,
    pub peek: Option<Peek>,
    /// What his peek keeps besides its motion, on which the next tick of it goes
    pub peek_state: peek::State,
    /// The spread of the receiver's gun, only for their own player
    pub aim: Option<Aim>,
    /// What that spread goes on from between ticks (`PlayerState::spread_marks`), only for their own player
    pub spread: u8,
    /// Said ready in the lobby
    pub ready: bool,
    /// Their name (`player_name`), which the server fills in
    pub name: String,
    /// Done with the round's results (Debrief)
    pub continued: bool,
    /// The mode of the gun in hand under the fire mode's rule, as `Sim::fire_code` has it (0 with no rule): the server's word,
    /// for the client to show and to predict from
    pub fire: u8,
    /// Where the hit that put him down landed (`combat::zone_of`), and what he had in his hand then
    pub zone: u8,
    pub held: Held,
    /// The ladder he is on and what he is doing there, for the man's own computer to go on from and the others to draw
    pub ladder: Option<OnLadder>,
    /// Let go of a ladder and not yet landed (`PlayerState::ladder_let_go`), and since when what he holds has been
    /// coming out again (`PlayerState::ladder_draw`)
    pub ladder_let_go: bool,
    pub ladder_draw: Option<f32>,
    /// What he has in his hands, in a game with seats
    pub hands: Option<Hands>,
    /// What is kept of the way up (`movement::Climb`): all of it for their own player, else how long the last move took
    pub climb: Climb,
}

/// A player's line in a round's results
#[derive(Clone, Debug, PartialEq)]
pub struct ResultRow {
    pub slot: u8,
    pub joined: u32,
    pub name: String,
    pub side: Option<Side>,
    /// They left before the round was decided
    pub left: bool,
    pub end: Ending,
    pub stats: RoundStats,
    /// The row of the participant who killed them
    pub killed_by: Option<u8>,
}

/// How a round went, made once when it is decided, from who played it (`Sim::round`)
#[derive(Clone, Debug, PartialEq)]
pub struct RoundResults {
    pub number: u16,
    pub outcome: Outcome,
    /// The row of the last one standing, in Survival
    pub winner: Option<u8>,
    /// Whole seconds from being let go to the decision, 0 if they never were
    pub played: u16,
    pub rows: Vec<ResultRow>,
}

/// Round `number`'s results, from who played it, as the sim has them now that it is decided
pub fn round_results(sim: &Sim, number: u16, outcome: Outcome) -> RoundResults {
    let row_of = |who: crate::sim::Occupant| sim.round.iter().position(|p| p.who == who).map(|i| i as u8);
    let rows = sim.round.iter().map(|p| ResultRow {
        slot: p.who.slot as u8,
        joined: p.who.joined,
        name: sim.name_of(p.who),
        side: p.side,
        left: p.left,
        end: p.end,
        stats: p.stats,
        killed_by: p.killed_by.and_then(row_of),
    }).collect();
    // The last one standing, as they were then, before anyone else can take their slot
    let winner = match outcome {
        Outcome::Survived(slot) => sim.round.iter().position(|p| p.who.slot == slot as usize && !p.left).map(|i| i as u8),
        _ => None,
    };
    let played = sim.opened.map_or(0, |t| (sim.time - t).max(0.0).round().min(u16::MAX as f32) as u16);
    RoundResults { number, outcome, winner, played, rows }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NpcSnap {
    pub pos: V3,
    pub yaw: f32,
    pub hp: f32,
    pub state: NpcState,
    /// Aiming at a player
    pub aiming: bool,
    /// Whether it is walking and how, and its stance
    pub walking: bool,
    pub gait: crate::sim::characters::Gait,
    /// The motion its legs play walking, when the pace rule has it (`Npc::legs`), so that a client poses it as the server does
    pub legs: Option<&'static str>,
    pub stance: Option<crate::mission::Stance>,
    /// The ladder it climbs and whether up, while it has the climbing pose (a following hostage: `Npc::ladder`)
    pub climb: Option<(u8, bool)>,
    /// What it is doing on its ladder, while it is on one
    pub ladder: Option<OnLadder>,
    /// Its team is not yet woken (`Npc::inactive`): not drawn, not solid
    pub inactive: bool,
    /// It has given up (`Npc::surrendered`), and kneels
    pub gave_up: bool,
    /// Where the hit that killed it landed (see `combat::zone_of`); sent only for the dead
    pub zone: u8,
    /// The gesture it plays and when it began, while it plays (`Npc::gesture`)
    pub gesture: Option<(&'static str, f32)>,
    /// How far its reload has got, in 255ths, and whether it is feeding shells, while that poses it (`Npc::reload`)
    pub reload: Option<(u8, bool)>,
}

/// The furthest one number sent as a step may be past the one before it: anything more is a broken message
const MOST_STEP: u32 = 1 << 16;

/// `from` and the `step` read after it
fn stepped(from: u32, step: u32) -> Result<u32> {
    from.checked_add(step).filter(|_| step <= MOST_STEP).ok_or_else(|| anyhow::anyhow!("a step of {step} from {from}"))
}

/// A facing as it is sent, in 65536ths of a turn
fn facing_code(yaw: f32) -> u16 {
    (yaw.rem_euclid(360.0) / 360.0 * 65536.0).round() as u32 as u16
}

/// A facing as the other side has it
fn sent_yaw(yaw: f32) -> f32 {
    facing_code(yaw) as f32 * (360.0 / 65536.0)
}

/// A character as a snapshot has it
fn npc_snap(sim: &Sim, n: &crate::sim::characters::Npc) -> NpcSnap {
    let dead = n.health.is_dead();
    // A gesture is sent only while it shows: once through, over a man standing still (`Characters::posed_over`)
    let gesture = n.gesture.filter(|&(motion, start)| {
        let frames = sim.characters.as_ref().and_then(|c| c.frames_of(motion)).unwrap_or(0.0);
        let frame = (sim.time - start) * 30.0;
        matches!(n.health.state, NpcState::Idle) && !n.walking && frame >= 0.0 && frame < frames
    });
    // A shell goes in whatever the man does; a magazine poses him only as he aims standing still
    let reload = n.reload.filter(|_| !dead && (n.reload_shell || (n.aiming && !n.walking))).map(|t| ((t.clamp(0.0, 1.0) * 255.0).round() as u8, n.reload_shell));
    NpcSnap {
        pos: n.pos, yaw: sent_yaw(n.yaw), hp: n.health.hp, state: n.health.state, aiming: n.aiming, walking: n.walking, gait: n.gait, legs: n.legs, stance: n.stance.filter(|_| n.in_play()), inactive: n.inactive, gave_up: n.surrendered() && !dead,
        climb: n.ladder.filter(|on| !dead && crate::ladder::climbing_pose(on.phase, sim.time)).map(|on| (on.index.min(u8::MAX as usize) as u8, on.going_up)),
        zone: n.health.zone, ladder: n.ladder.filter(|_| !dead), gesture, reload,
    }
}

/// A grenade, as clients draw it. Only the server moves grenades and sets them off.
#[derive(Clone, Debug, PartialEq)]
pub struct ThrownSnap {
    pub owner: u8,
    pub pos: V3,
    pub spin: f32,
    /// 0 frag, 1 flashbang, 2 smoke (`GrenadeDef::wire_kind`), 3 a launcher's round
    pub kind: u8,
    /// How a launcher's round is drawn
    pub round: Option<RoundSnap>,
    /// Which one it is (`Flying::id`), the same from snapshot to snapshot; 0 from a protocol that did not say
    pub id: u32,
}

/// What a launcher's round is drawn as
#[derive(Clone, Debug, PartialEq)]
pub struct RoundSnap {
    /// Its model's file in `data/model`
    pub model: String,
    /// The way it was fired, in degrees
    pub yaw: f32,
}

/// The kind of a launcher's round in a snapshot
const ROUND: u8 = 3;

/// The canister under a smoke cloud (`Sim::canisters`), which the cloud goes with
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanisterSnap {
    /// Its cloud's (`Event::Smoke`)
    pub seed: u64,
    pub pos: V3,
    /// When its cloud began
    pub born: f32,
}

/// The grenades and rounds of `sim` in the air, as clients draw them
pub fn thrown_of(sim: &Sim) -> Vec<ThrownSnap> {
    sim.thrown.iter().map(|t| {
        let round = t.flying.round.zip(t.def.as_ref()).map(|(r, d)| RoundSnap { model: d.model.clone(), yaw: r.yaw });
        let kind = if round.is_some() { ROUND } else { crate::equipment::GrenadeDef::wire_kind(t.def.as_deref()) };
        ThrownSnap { owner: t.owner as u8, pos: t.grenade.pos, spin: t.grenade.spin, kind, round, id: t.flying.id }
    }).collect()
}

/// The state of the game at one tick
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub tick: u32,
    pub time: f32,
    /// The latest input of the receiver that the game has used
    pub ack_seq: u32,
    /// The latest of the receiver's lobby commands that the server has taken
    pub lobby_ack: u32,
    /// The slot of the man the receiver plays. None from a tape of the protocols before it was sent
    pub me: Option<u8>,
    pub culling: bool,
    pub players: Vec<PlayerSnap>,
    pub npcs: Vec<NpcSnap>,
    pub thrown: Vec<ThrownSnap>,
    pub canisters: Vec<CanisterSnap>,
    /// How open each door is, which way it is going, and where it is aimed to stop, if anywhere
    /// short of all the way (`DoorState::aim`), and whether its leaf is destroyed
    pub doors: Vec<(f32, bool, Option<f32>, bool)>,
    /// The doors destroyed since the round began, and how each threw its pieces
    pub debris: Vec<DoorThrow>,
    /// The panes that have broken, and when
    pub broken: Vec<(u16, f32)>,
    /// The level's objects that are not whole: which, and its `Sim::object_stage`
    pub objects: Vec<(u16, u8)>,
    /// The level's objects that have fallen: which, and how far down (less than nothing)
    pub falls: Vec<(u16, f32)>,
    /// The mission's vehicles, as they are
    pub cars: Vec<CarSnap>,
    /// What the players have put down, in a game with seats
    pub devices: Option<Devices>,
    /// What the receiver's screen says of the teams, in a game with men of the AI
    pub team: Option<TeamView>,
    /// Where the rounds are, and the session's settings
    pub round: RoundState,
    pub session: Session,
    /// The last round's results, from its end until the lobby
    pub results: Option<RoundResults>,
    /// Events, numbered in the order they happened
    pub events: Vec<(u32, Event)>,
}

impl Snapshot {
    /// The game as it stands, for the player in `receiver`. The events are the caller's to add.
    pub fn capture(sim: &Sim, tick: u32, receiver: usize, ack_seq: u32) -> Snapshot {
        // Another player is sent without what only their own screen shows, and their trigger
        // only while it fires
        let players = sim.players.iter().enumerate().filter(|(_, p)| p.active).map(|(i, p)| (i, p, i == receiver)).map(|(i, p, mine)| PlayerSnap {
            slot: i as u8,
            joined: p.joined,
            pos: p.player.pos,
            vel_y: if mine { p.player.vel_y } else { 0.0 },
            on_ground: p.player.on_ground,
            crouched: p.player.crouched,
            look: p.look,
            controlled: p.controlled,
            side: p.side,
            ammo: if mine { p.ammo } else { 0 },
            reserve: if mine { p.reserve } else { 0 },
            reload_until: p.reload_until,
            reload_for: p.reload_for,
            spare_mags: if mine { p.spare_mags } else { None },
            flash_until: p.flash_until,
            gun_trigger: p.gun_trigger && (mine || p.ammo > 0),
            kills: p.kills,
            deaths: p.deaths,
            hp: p.hp,
            wounds: p.wounds,
            leg_wounds: p.leg_wounds,
            respawn_at: p.respawn_at,
            hit: p.hit.map(|h| (h.motion, h.start)),
            equipped_grenade: p.equipped_grenade,
            grenades_left: if mine { p.grenades_left } else { 0 },
            // (others' wind-up is seen on their bodies, by the motions)
            charge_from: if mine || (sim.throw_motion && p.equipped_grenade) { p.charge_from } else { None },
            throw: p.throw,
            message: (mine && p.message.1 > sim.time).then(|| p.message.clone()),
            target_hp: if mine { p.target_hp } else { None },
            peek: p.peek,
            peek_state: p.peek_state,
            aim: mine.then_some(p.aim),
            spread: if mine { p.spread_marks() } else { 0 },
            ready: false,
            name: String::new(),
            continued: false,
            fire: sim.fire_code(i),
            zone: p.hit.map_or(0, |h| h.zone),
            held: p.died_holding,
            ladder: p.ladder,
            ladder_let_go: p.ladder_let_go,
            ladder_draw: sim.ladder_drawing(i),
            hands: Hands::of(sim, i, mine),
            climb: if mine { p.climb } else { Climb { went: p.climb.went, ..Climb::default() } },
        }).collect();
        Snapshot {
            tick,
            time: sim.time,
            ack_seq,
            lobby_ack: 0,
            me: Some(receiver as u8),
            culling: sim.culling,
            players,
            npcs: sim.npcs.iter().map(|n| npc_snap(sim, n)).collect(),
            thrown: thrown_of(sim),
            canisters: sim.canisters.iter().map(|c| CanisterSnap { seed: c.seed, pos: c.grenade.pos, born: c.born }).collect(),
            doors: sim.door_states.iter().map(|s| (s.open, s.opening, s.aim, s.gone)).collect(),
            debris: sim.door_throws.clone(),
            broken: sim.broken_at.iter().enumerate().filter_map(|(i, t)| t.map(|t| (i as u16, t))).collect(),
            // After the map's objects, the objectives' objects that are destroyed, each as one more that is gone
            objects: snapshot_objects((0..sim.objects.len()).map(|k| sim.object_stage(k) as u8).chain(sim.gadgets.objects.iter().map(|o| if o.wear.gone { crate::collision::GONE as u8 } else { 0 }))),
            falls: (0..=u16::MAX).zip((0..sim.objects.len()).map(|k| sim.object_fallen(k))).filter(|f| f.1 != 0.0).take(MAX_FALLS).collect(),
            cars: sim.vehicle_snaps(),
            devices: Devices::of(sim),
            team: None,
            round: RoundState::default(),
            session: Session::default(),
            results: None,
            events: Vec::new(),
        }
    }

    /// Make a copy of the game (a `Sim` built from the same setup) match this snapshot. The
    /// player in `me` is not moved: the client predicts where they are.
    pub fn apply(&self, sim: &mut Sim, me: usize) {
        sim.time = self.time;
        sim.culling = self.culling;
        sim.frozen = self.round.phase.frozen();
        // The host's settings, for the next round
        sim.friendly_fire = self.session.friendly_fire;
        if let Some(pair) = sim.base_pairs.get(self.session.base_pair as usize) {
            if sim.bases != *pair {
                sim.bases = pair.clone();
            }
        }

        // (a man who is still there keeps how far his eyes have sunk: no snapshot says it)
        let eyes: Vec<Option<(u32, f32)>> = sim.players.iter().map(|p| (p.active && p.respawn_at.is_none()).then_some((p.joined, p.eye_drop))).collect();
        for p in sim.players.iter_mut() {
            p.active = false;
        }
        for s in &self.players {
            let slot = s.slot as usize;
            sim.activate_slot(slot, s.pos);
            let p = &mut sim.players[slot];
            if let Some((_, drop)) = eyes.get(slot).copied().flatten().filter(|&(joined, _)| joined == s.joined) {
                p.eye_drop = drop;
            }
            // The player's own look too: their inputs not yet used turn them on from it, and
            // held, it is where they stay
            p.look = s.look;
            if slot != me {
                p.player.pos = s.pos;
                p.player.on_ground = s.on_ground;
                p.player.crouched = s.crouched;
            } else {
                p.ammo = s.ammo;
                p.reserve = s.reserve;
                p.grenades_left = s.grenades_left;
            }
            if let Some(h) = &s.hands {
                h.put(sim, slot);
            }
            let p = &mut sim.players[slot];
            p.controlled = s.controlled;
            p.joined = s.joined;
            p.side = s.side;
            p.reload_until = s.reload_until;
            (p.reload_for, p.spare_mags) = (s.reload_for, s.spare_mags);
            p.flash_until = s.flash_until;
            p.gun_trigger = s.gun_trigger;
            p.kills = s.kills;
            p.deaths = s.deaths;
            p.hp = s.hp;
            (p.wounds, p.leg_wounds) = (s.wounds, s.leg_wounds);
            p.respawn_at = s.respawn_at;
            p.hit = s.hit.map(|(motion, start)| Struck { motion, start, zone: s.zone });
            p.died_holding = s.held;
            // (a number the level's list has not is no ladder here)
            (p.ladder, p.ladder_let_go, p.ladder_draw) = (s.ladder.filter(|on| on.index < sim.ladders.len()), s.ladder_let_go, s.ladder_draw);
            p.equipped_grenade = s.equipped_grenade;
            (p.throw, p.charge_from) = (s.throw, s.charge_from);
            p.climb = s.climb;
            sim.set_fire_code(slot, s.fire);
            let p = &mut sim.players[slot];
            if slot != me {
                (p.peek, p.peek_state) = (s.peek, s.peek_state);
            }
            if slot == me {
                if let Some(m) = &s.message {
                    p.message = m.clone();
                }
                p.target_hp = s.target_hp;
            }
        }

        for (npc, s) in sim.npcs.iter_mut().zip(&self.npcs) {
            // Its feet stay as far below its middle as they were placed, up and down stairs
            let above = npc.pos[1] - npc.floor;
            npc.pos = s.pos;
            npc.floor = s.pos[1] - above;
            npc.walking = s.walking;
            npc.gait = s.gait;
            npc.legs = s.legs;
            npc.stance = s.stance;
            // (a hostage made here waits as the rules have it)
            npc.stock_pose = sim.stock_ai_rest;
            // Woken on the server: slimmer here too, so that what a client predicts is what the server does
            npc.woken |= npc.inactive && !s.inactive;
            npc.inactive = s.inactive;
            npc.gave_up = s.gave_up;
            // (a snapshot of before the phases were sent says the ladder and the way alone)
            npc.ladder = s.ladder.or_else(|| s.climb.map(|(index, up)| OnLadder { index: index as usize, phase: LadderPhase::On { y: npc.floor }, lateral: 0.0, going_up: up })).filter(|on| on.index < sim.ladders.len());
            npc.yaw = s.yaw;
            npc.health.hp = s.hp;
            npc.health.state = s.state;
            npc.health.zone = s.zone;
            // Taking aim, it raises its weapon from here
            if s.aiming && !npc.aiming {
                npc.aim_since = sim.time;
            }
            npc.aiming = s.aiming;
            npc.gesture = s.gesture;
            npc.reload = s.reload.map(|(t, _)| t as f32 / 255.0);
            npc.reload_shell = s.reload.is_some_and(|(_, shell)| shell);
        }

        // Only the server sets grenades off, so who threw them is only drawn here
        sim.thrown = self.thrown.iter().map(|t| crate::sim::Thrown {
            grenade: Grenade { pos: t.pos, vel: [0.0; 3], fuse: crate::grenade::FUSE, spin: t.spin, at_rest: false },
            owner: t.owner as usize,
            by: sim.occupant(t.owner as usize),
            side: sim.players.get(t.owner as usize).and_then(|p| p.side),
            def: match &t.round {
                Some(r) => {
                    let launch = crate::weapon::Launch { speed: 0.0, arm: 0.0, model: r.model.clone(), explosion: String::new() };
                    Some(std::rc::Rc::new(crate::equipment::GrenadeDef::round(&launch)))
                }
                None => (t.kind != 0).then(|| std::rc::Rc::new(crate::equipment::GrenadeDef::from_wire_kind(t.kind))),
            },
            room: None,
            flying: crate::sim::Flying { round: t.round.as_ref().map(|r| crate::sim::Round { yaw: r.yaw, arm: 0.0, dud: None, fate: Default::default() }), id: t.id, ..Default::default() },
        }).collect();
        // And the canisters, which their clouds are drawn over
        sim.canisters = self.canisters.iter().map(|c| crate::sim::Canister {
            grenade: Grenade { pos: c.pos, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true },
            born: c.born,
            seed: c.seed,
            by: Default::default(),
            room: None,
            flying: Default::default(),
        }).collect();

        for (i, &(open, opening, aim, gone)) in self.doors.iter().enumerate().take(sim.door_states.len()) {
            if sim.door_states[i].gone != gone {
                sim.set_door_gone(i, gone);
                // A door put back is a new round's: the old pieces go with it
                if !gone {
                    sim.debris.clear();
                }
            }
            // Only a thing that turns without end goes past a door's ends
            let turns = sim.doors.get(i).is_some_and(|d| matches!(d.motion, crate::door::Motion::Loop { .. }));
            let open = if turns { open } else { open.clamp(0.0, 1.0) };
            let state = &mut sim.door_states[i];
            if state.open != open {
                sim.world.set_door_open(i, open);
            }
            *state = crate::door::DoorState { open, opening, aim, ..*state };
        }
        for i in 0..sim.doors.len().min(sim.door_states.len()) {
            if let Some(portal) = sim.doors[i].portal {
                sim.blocked_portals[portal] = crate::door::portal_shut(&sim.doors, &sim.door_states, portal);
            }
        }

        // A new round puts the panes back
        for i in 0..sim.broken_at.len() {
            if sim.broken_at[i].is_some() && !self.broken.iter().any(|b| b.0 as usize == i) {
                sim.broken_at[i] = None;
                let name = sim.panes[i].name.clone();
                sim.world.switch_on(&name);
            }
        }
        for &(i, at) in &self.broken {
            let i = i as usize;
            if i < sim.broken_at.len() && sim.broken_at[i].is_none() {
                sim.broken_at[i] = Some(at);
                let name = sim.panes[i].name.clone();
                sim.world.switch_off(&name);
            }
        }
        sim.apply_object_stages(&self.objects);
        sim.apply_objectives_gone(&self.objects);
        sim.apply_object_falls(&self.falls);
        sim.apply_vehicle_snaps(&self.cars);
        if let Some(d) = &self.devices {
            d.put(sim);
        }
        // Last, for the pieces of a door that went before this client came fly on past the doors and the glass as they are
        sim.told_of_debris(&self.debris);
    }
}

// ------------------------------------------------------------------ writing

fn surface_byte(s: Surface) -> u8 {
    match s {
        Surface::Concrete => 0,
        Surface::Wood => 1,
        Surface::Metal => 2,
        Surface::Earth => 3,
        Surface::Glass => 4,
        Surface::Soft => 5,
        Surface::Scorch => 6,
        Surface::Wound => 7,
    }
}

fn surface_from(b: u8) -> Result<Surface> {
    Ok(match b {
        0 => Surface::Concrete,
        1 => Surface::Wood,
        2 => Surface::Metal,
        3 => Surface::Earth,
        4 => Surface::Glass,
        5 => Surface::Soft,
        6 => Surface::Scorch,
        7 => Surface::Wound,
        _ => bail!("no such surface as {b}"),
    })
}

fn motion_byte(name: &str) -> u8 {
    REACTION_MOTIONS.iter().position(|m| *m == name).unwrap_or(0) as u8
}

fn motion_from(b: u8) -> Result<&'static str> {
    REACTION_MOTIONS.get(b as usize).copied().ok_or_else(|| anyhow::anyhow!("no such motion as {b}"))
}

/// Every motion a character's gesture may name, sent as its place in this order: the startles and glances, the ledge
/// climbs, a hostage's motions and those a plan's animation step plays
fn gesture_motions() -> impl Iterator<Item = &'static str> {
    use crate::sim::{characters, hostage, original_ai};
    original_ai::GESTURE_MOTIONS.into_iter().chain(characters::LEDGE_MOTIONS).chain(hostage::MOTIONS).chain(original_ai::animation_motion_names())
}

fn gesture_byte(name: &str) -> Option<u8> {
    gesture_motions().position(|m| m == name).and_then(|at| u8::try_from(at).ok())
}

fn gesture_from(b: u8) -> Result<&'static str> {
    gesture_motions().nth(b as usize).ok_or_else(|| anyhow::anyhow!("no such gesture as {b}"))
}

/// A unit vector in four bytes: folded onto an octahedron about the upright axis, so that floors, ceilings and walls
/// square to the level come out exact
fn write_unit(w: &mut Writer, v: V3) {
    let length = (v[0].abs() + v[1].abs() + v[2].abs()).max(f32::MIN_POSITIVE);
    let (mut x, mut z) = (v[0] / length, v[2] / length);
    if v[1] < 0.0 {
        (x, z) = ((1.0 - z.abs()) * x.signum(), (1.0 - x.abs()) * z.signum());
    }
    for c in [x, z] {
        w.u16((c * 32767.0).round() as i16 as u16);
    }
}

fn read_unit(r: &mut Reader) -> Result<V3> {
    let mut read = || Ok::<_, anyhow::Error>((r.u16()? as i16 as f32 / 32767.0).clamp(-1.0, 1.0));
    let (mut x, mut z) = (read()?, read()?);
    let y = 1.0 - x.abs() - z.abs();
    if y < 0.0 {
        (x, z) = ((1.0 - z.abs()) * x.signum(), (1.0 - x.abs()) * z.signum());
    }
    let length = (x * x + y * y + z * z).sqrt().max(f32::MIN_POSITIVE);
    Ok([x / length, y / length, z / length])
}

fn write_event(w: &mut Writer, e: &Event) -> bool {
    write_event_of(w, e, PROTOCOL)
}

/// An event as `protocol` writes it; false for one it does not send
fn write_event_of(w: &mut Writer, e: &Event, protocol: u8) -> bool {
    let glass = protocol > PROTOCOL_BEFORE_GLASS;
    if !glass && matches!(e, Event::Crack { .. } | Event::ManHit { .. }) {
        return false;
    }
    if protocol <= PROTOCOL_BEFORE_NEXT_MAN && matches!(e, Event::Radio { .. }) {
        return false;
    }
    match e {
        Event::Radio { to, said, sex, pitch } => {
            w.u8(20);
            w.u8(*to as u8);
            w.u8(said.speaker as u8);
            w.0.extend(said.line.code());
            w.bool(said.then.is_some());
            w.0.extend(said.then.map_or([0; 2], |l| l.code()));
            w.u32(said.roll);
            w.u8(said.idle as u8 | ((*sex == Sex::Female) as u8) << 1);
            w.opt_f32(*pitch);
        }
        // The server's own log is not for the players, and a plate's text is not sent
        Event::Log(_) | Event::PlateText(_) | Event::PlacedSound { .. } | Event::Gear(_) => return false,
        Event::Bounce { flight, name, at, gain, .. } => {
            w.u8(15);
            w.varint(*flight);
            w.string(name);
            w.v3(*at);
            w.f32(*gain);
        }
        Event::HitSound { name, at, time, .. } => {
            if protocol > PROTOCOL_BEFORE_HIT_SOUND {
                w.u8(19);
                w.string(name);
                w.v3(*at);
                w.f32(*time);
            } else {
                w.u8(0);
                w.string(name);
                w.opt_v3(Some(*at));
                w.f32(1.0);
            }
        }
        // A client plays a character's landing as any sound, and nothing it runs hears it
        Event::CharacterLanding { name, at, .. } => {
            w.u8(0);
            w.string(name);
            w.opt_v3(Some(*at));
            w.f32(1.0);
        }
        Event::Sound { name, at, gain, .. } => {
            w.u8(0);
            w.string(name);
            w.opt_v3(*at);
            w.f32(*gain);
        }
        // A blast's sound goes out as a sound where it is played: a client plays it, and nothing
        // a client runs hears it. Its own room is not sent, so a client spreads it from the room
        // its point is in, and the messages (and the tapes recorded of them) keep their format
        Event::BlastSound { name, heard_at, gain, .. } => {
            w.u8(0);
            w.string(name);
            w.opt_v3(Some(*heard_at));
            w.f32(*gain);
        }
        Event::Shot { player, start, end, hit_character, burst } => {
            w.u8(1);
            w.u8(*player as u8);
            w.v3(*start);
            w.v3(*end);
            // The lowest bit whether it struck a character, above it the burst's mark: an older tape's byte has none
            w.u8(u8::from(*hit_character) | burst << 1);
        }
        Event::BodyHit { npc, zone, from } => {
            w.u8(12);
            w.u16(*npc as u16);
            w.u8(*zone);
            w.v3(*from);
        }
        Event::OperativeHit { player, zone, from } => {
            w.u8(13);
            w.u8(*player as u8);
            w.u8(*zone);
            w.v3(*from);
        }
        Event::CharacterShot { npc, start, end } => {
            w.u8(7);
            w.u16(*npc as u16);
            w.v3(*start);
            w.v3(*end);
        }
        Event::Chat { player, name, text, dead } => {
            w.u8(8);
            w.u8(*player as u8);
            w.string(name);
            w.string(text);
            w.bool(*dead);
        }
        Event::ManHit { player, from } => {
            w.u8(18);
            w.u8(*player as u8);
            w.v3(*from);
        }
        Event::BulletHit { point, normal, dir, surface, material, dist, seed, pane } => {
            w.u8(2);
            w.v3(*point);
            let packed = protocol > PROTOCOL_BEFORE_GESTURES;
            if packed {
                write_unit(w, *normal);
                write_unit(w, *dir);
            } else {
                w.v3(*normal);
                w.v3(*dir);
            }
            w.u8(surface_byte(*surface));
            w.string(material);
            // A client only prints the distance, in whole units
            if packed {
                w.u16(dist.round().clamp(0.0, u16::MAX as f32) as u16);
            } else {
                w.f32(*dist);
            }
            w.u64(*seed);
            if glass {
                w.bool(*pane);
            }
        }
        Event::DoorDebris { door, open, from, damage, seed, count } => {
            w.u8(14);
            write_door_throw(w, &DoorThrow { door: *door, open: *open, from: *from, damage: *damage, seed: *seed, count: *count, at: 0.0 });
        }
        Event::Glass { pane, at, dir, seed, by, damage } => {
            w.u8(3);
            w.u16(*pane as u16);
            w.v3(*at);
            w.v3(*dir);
            w.u64(*seed);
            if glass {
                w.u8(strike_byte(*by));
                w.u16((*damage).min(u16::MAX as u32) as u16);
            }
        }
        Event::Crack { pane, at, dir, by } => {
            w.u8(17);
            w.u16(*pane as u16);
            w.v3(*at);
            w.v3(*dir);
            w.u8(strike_byte(*by));
        }
        Event::Blast { point, normal, surface, on_surface, seed, kind, scale } => {
            w.u8(4);
            w.v3(*point);
            w.v3(*normal);
            w.u8(surface_byte(*surface));
            w.bool(*on_surface);
            w.u64(*seed);
            w.u8(blast_kind_byte(*kind));
            w.f32(*scale);
        }
        Event::PlayerBlast { player, shake, veil } => {
            w.u8(5);
            w.u8(*player as u8);
            w.f32(*shake);
            w.f32(*veil);
        }
        Event::Flash { point, normal, seed } => {
            w.u8(9);
            w.v3(*point);
            w.v3(*normal);
            w.u64(*seed);
        }
        Event::Smoke { point, seed } => {
            w.u8(11);
            w.v3(*point);
            w.u64(*seed);
        }
        Event::PlayerFlash { player, seconds, whiteout, point } => {
            w.u8(10);
            w.u8(*player as u8);
            w.f32(*seconds);
            w.f32(*whiteout);
            w.v3(*point);
        }
        Event::Stunned { player, level, kick } => {
            w.u8(16);
            w.u8(*player as u8);
            w.u8(*level);
            w.f32(kick[0]);
            w.f32(kick[1]);
        }
        Event::Kill { killer, victim, cause, killer_joined, victim_joined, killer_name, victim_name } => {
            w.u8(6);
            w.u8(killer.map_or(255, |k| k as u8));
            w.u8(*victim as u8);
            w.u8(match cause { Cause::Shot => 0, Cause::HeadShot => 1, Cause::Grenade => 2, Cause::Terrorist => 3, Cause::Vehicle => 4 });
            w.varint(*killer_joined);
            w.varint(*victim_joined);
            w.string(killer_name);
            w.string(victim_name);
        }
    }
    true
}

fn blast_kind_byte(k: BlastKind) -> u8 {
    match k {
        BlastKind::Frag => 0,
        BlastKind::Flash => 1,
        BlastKind::Breach => 2,
        BlastKind::Fuel => 3,
    }
}

fn strike_byte(by: crate::glass::Strike) -> u8 {
    match by {
        crate::glass::Strike::Bullet => 0,
        crate::glass::Strike::Blast => 1,
        crate::glass::Strike::Thrown => 2,
    }
}

fn strike_from(b: u8) -> Result<crate::glass::Strike> {
    Ok(match b {
        0 => crate::glass::Strike::Bullet,
        1 => crate::glass::Strike::Blast,
        2 => crate::glass::Strike::Thrown,
        _ => bail!("no such strike as {b}"),
    })
}

fn blast_kind_from(b: u8) -> Result<BlastKind> {
    Ok(match b {
        0 => BlastKind::Frag,
        1 => BlastKind::Flash,
        2 => BlastKind::Breach,
        3 => BlastKind::Fuel,
        _ => bail!("no such blast as {b}"),
    })
}

/// A blast's size as sent, brought into the range the game makes blasts in (`BlastKind::of_visual`:
/// 1 to 2), and 1 when it is no number: it sizes the blast's light and smoke, and how much of the
/// level they gather, so a bad datagram must not make it huge
fn blast_scale(sent: f32) -> f32 {
    if sent.is_finite() { sent.clamp(1.0, 2.0) } else { 1.0 }
}

fn read_event(r: &mut Reader) -> Result<Event> {
    read_event_of(r, PROTOCOL)
}

/// The name of a sound file: in the sound folder or a folder of it, and nothing that leads out
fn read_sound_name(r: &mut Reader) -> Result<String> {
    let name = r.string()?;
    ensure!(!name.starts_with(['/', '\\']) && !name.contains([':', '\0']) && !name.split(['/', '\\']).any(|part| part == ".."), "no such sound as {name:?}");
    Ok(name)
}

/// An event as `protocol` wrote it
fn read_event_of(r: &mut Reader, protocol: u8) -> Result<Event> {
    let glass = protocol > PROTOCOL_BEFORE_GLASS;
    Ok(match r.u8()? {
        // Who made it is not sent: only the squad, which plays alone, reads it
        0 => Event::Sound { name: read_sound_name(r)?, at: r.opt_v3()?, gain: r.f32()?, by: None },
        19 if protocol > PROTOCOL_BEFORE_HIT_SOUND => Event::HitSound { name: read_sound_name(r)?, at: read_place(r)?, by: None, time: r.f32()? },
        1 => {
            let (player, start, end, marks) = (r.u8()? as usize, r.v3()?, r.v3()?, r.u8()?);
            if marks > 5 {
                bail!("no such marks of a shot as {marks}");
            }
            Event::Shot { player, start, end, hit_character: marks & 1 != 0, burst: marks >> 1 }
        }
        2 => {
            let packed = protocol > PROTOCOL_BEFORE_GESTURES;
            let point = r.v3()?;
            let (normal, dir) = if packed { (read_unit(r)?, read_unit(r)?) } else { (r.v3()?, r.v3()?) };
            let (surface, material) = (surface_from(r.u8()?)?, r.string()?);
            let dist = if packed { r.u16()? as f32 } else { r.f32()? };
            Event::BulletHit { point, normal, dir, surface, material, dist, seed: r.u64()?, pane: glass && r.bool()? }
        }
        18 => Event::ManHit { player: r.u8()? as usize, from: r.v3()? },
        14 => {
            let DoorThrow { door, open, from, damage, seed, count, .. } = read_door_throw(r)?;
            Event::DoorDebris { door, open, from, damage, seed, count }
        }
        15 => {
            let (flight, name, at, gain) = (r.varint()?, read_sound_name(r)?, read_place(r)?, r.f32()?);
            Event::Bounce { flight, name, at, gain, by: None }
        }
        3 => {
            let (pane, at, dir, seed) = (r.u16()? as usize, read_place(r)?, read_place(r)?, r.u64()?);
            let (by, damage) = if glass { (strike_from(r.u8()?)?, r.u16()? as u32) } else { (crate::glass::Strike::Bullet, crate::glass::LEAST_BREAKING) };
            Event::Glass { pane, at, dir, seed, by, damage }
        }
        17 => Event::Crack { pane: r.u16()? as usize, at: read_place(r)?, dir: read_place(r)?, by: strike_from(r.u8()?)? },
        4 => Event::Blast {
            point: r.v3()?, normal: r.v3()?, surface: surface_from(r.u8()?)?, on_surface: r.bool()?, seed: r.u64()?,
            kind: blast_kind_from(r.u8()?)?, scale: blast_scale(r.f32()?),
        },
        5 => Event::PlayerBlast { player: r.u8()? as usize, shake: r.f32()?, veil: r.f32()? },
        6 => Event::Kill {
            killer: Some(r.u8()?).filter(|&k| k != 255).map(|k| k as usize),
            victim: r.u8()? as usize,
            cause: match r.u8()? { 0 => Cause::Shot, 1 => Cause::HeadShot, 2 => Cause::Grenade, 3 => Cause::Terrorist, 4 => Cause::Vehicle, c => bail!("no such cause of death as {c}") },
            killer_joined: r.varint()?,
            victim_joined: r.varint()?,
            killer_name: r.string()?,
            victim_name: r.string()?,
        },
        7 => Event::CharacterShot { npc: r.u16()? as usize, start: r.v3()?, end: r.v3()? },
        8 => Event::Chat { player: r.u8()? as usize, name: r.string()?, text: r.string()?, dead: r.bool()? },
        9 => Event::Flash { point: r.v3()?, normal: r.v3()?, seed: r.u64()? },
        10 => Event::PlayerFlash { player: r.u8()? as usize, seconds: r.f32()?, whiteout: r.f32()?, point: r.v3()? },
        11 => Event::Smoke { point: r.v3()?, seed: r.u64()? },
        13 => Event::OperativeHit { player: r.u8()? as usize, zone: r.u8()?, from: r.v3()? },
        12 => Event::BodyHit { npc: r.u16()? as usize, zone: r.u8()?, from: r.v3()? },
        16 => Event::Stunned { player: r.u8()? as usize, level: r.u8()?, kick: [r.f32()?, r.f32()?] },
        20 => {
            let (to, speaker) = (r.u8()? as usize, r.u8()? as usize);
            let first = Line::from_code([r.u8()?, r.u8()?]).ok_or_else(|| anyhow::anyhow!("no such radio line"))?;
            let more = r.bool()?;
            let then = [r.u8()?, r.u8()?];
            let then = if more { Some(Line::from_code(then).ok_or_else(|| anyhow::anyhow!("no such radio line"))?) } else { None };
            let (roll, bits) = (r.u32()?, r.u8()?);
            ensure!(to < MOST_MEN && speaker < MOST_MEN && bits < 4, "no such radio call");
            let said = Said { line: first, speaker, roll, then, due: 0.0, idle: bits & 1 != 0 };
            Event::Radio { to, said, sex: if bits & 2 != 0 { Sex::Female } else { Sex::Male }, pitch: r.opt_f32()? }
        }
        t => bail!("no such event as {t}"),
    })
}

/// A place that is one: three numbers
fn read_place(r: &mut Reader) -> Result<V3> {
    let at = r.v3()?;
    ensure!(at.iter().all(|x| x.is_finite()), "no such place as {at:?}");
    Ok(at)
}

/// How a door threw its pieces, without when
fn write_door_throw(w: &mut Writer, t: &DoorThrow) {
    w.u16(t.door as u16);
    w.f32(t.open);
    w.v3(t.from);
    w.u32(t.damage);
    w.u64(t.seed);
    w.u8(t.count);
}

fn read_door_throw(r: &mut Reader) -> Result<DoorThrow> {
    let (door, open, from, damage, seed, count) = (r.u16()? as usize, r.f32()?, read_place(r)?, r.u32()?, r.u64()?, r.u8()?);
    ensure!((0.0..=1.0).contains(&open), "a door open {open} of the way");
    ensure!(crate::debris::COUNTS.contains(&count), "a door in {count} pieces");
    Ok(DoorThrow { door, open, from, damage, seed, count, at: 0.0 })
}

/// What a dead man had in hand, in a byte
const HELD: [Held; 11] = {
    use crate::equipment::{ChargeKind::*, ItemKind::*};
    [
        Held::Gun, Held::Grenade, Held::Nothing, Held::Gadget(HeartbeatSensor), Held::Gadget(SensorJammer), Held::Gadget(DemolitionsKit), Held::Gadget(ElectronicsKit),
        Held::Gadget(LockpickKit), Held::Gadget(Binoculars), Held::Gadget(Drop), Held::Gadget(Charge(Breaching)),
    ]
};
/// The other charges, after those
const HELD_CHARGES: [crate::equipment::ChargeKind; 3] = [crate::equipment::ChargeKind::C4, crate::equipment::ChargeKind::Claymore, crate::equipment::ChargeKind::Proximity];

fn write_held(w: &mut Writer, h: Held) {
    w.u8(held_kinds().position(|k| k == h).unwrap_or(0) as u8);
}

fn held_kinds() -> impl Iterator<Item = Held> {
    HELD.into_iter().chain(HELD_CHARGES.map(|c| Held::Gadget(crate::equipment::ItemKind::Charge(c))))
}

fn read_held(r: &mut Reader) -> Result<Held> {
    held_from(r.u8()?)
}

/// In a player's full record, set on the byte of what is in hand when the ladder part follows
const HELD_WITH_LADDER: u8 = 0x80;
/// In the byte of a player's way of firing: what he has in his hands follows
const FIRE_WITH_HANDS: u8 = 0x80;
/// The bit of the fire mode's byte that says the player's reload and spare magazines follow
const FIRE_WITH_RELOAD: u8 = 0x40;
/// The bit of the fire mode's byte that says what is kept of the player's way up follows
const FIRE_WITH_CLIMB: u8 = 0x20;

fn held_from(b: u8) -> Result<Held> {
    held_kinds().nth(b as usize).ok_or_else(|| anyhow::anyhow!("nothing in hand is {b}"))
}

fn write_opt_f32(w: &mut Writer, v: Option<f32>) {
    w.opt_f32(v);
}

/// The byte before a throw: none, a throw, a throw by its motion, or no throw yet but a wind-up under way
const NO_THROW: u8 = 0;
const THROW: u8 = 1;
const THROW_BY_MOTION: u8 = 2;
const WINDING: u8 = 3;

fn write_throw(w: &mut Writer, t: Option<Throw>, winding: Option<f32>, protocol: u8) {
    let parts = protocol > PROTOCOL_BEFORE_RELOADS;
    match (t, winding) {
        (None, Some(from)) if parts => {
            w.u8(WINDING);
            w.f32(from);
        }
        (None, _) => w.u8(NO_THROW),
        (Some(t), _) => {
            let motion = parts && t.motion != 0;
            w.u8(if motion { THROW_BY_MOTION } else { THROW });
            w.f32(t.start);
            w.f32(t.charge);
            w.bool(t.thrown);
            if motion {
                w.u8(t.motion);
                w.f32(t.length);
            }
        }
    }
}

/// The throw, and when the wind-up began of a man who is winding up
fn read_throw(r: &mut Reader, protocol: u8) -> Result<(Option<Throw>, Option<f32>)> {
    let kind = r.u8()?;
    if kind == NO_THROW {
        return Ok((None, None));
    }
    if kind == WINDING && protocol > PROTOCOL_BEFORE_RELOADS {
        return Ok((None, Some(r.f32()?)));
    }
    let (start, charge, thrown) = (r.f32()?, r.f32()?, r.bool()?);
    let mut throw = Throw { thrown, ..Throw::new(start, charge) };
    if kind == THROW_BY_MOTION && protocol > PROTOCOL_BEFORE_RELOADS {
        (throw.motion, throw.length) = (r.u8()?, r.f32()?);
        ensure!(throw.length.is_finite() && throw.length > 0.0, "a throw that lasts {}", throw.length);
    }
    Ok((Some(throw), None))
}

/// The widest a spread is sent as, in radians: 15 degrees, as wide as one can be
const AIM_WIDEST: f32 = 0.2617994;

/// The receiver's spread, as their screen shows it, in 7 bytes: the angles as fractions of
/// `AIM_WIDEST`, how long it has closed in hundredths of a second, and the growth above 1 in
/// hundredths. Their shots are the server's, so it need not be exact; what it closes to is
/// worked out again each tick, and which way they face is the player's look, so neither is sent.
fn write_aim(w: &mut Writer, a: &Aim) {
    w.u8((a.pace as u8) | (a.crouched as u8) << 3 | (a.started as u8) << 4);
    for v in [a.angle, a.from] {
        w.u16((v / AIM_WIDEST * 65535.0).round().clamp(0.0, 65535.0) as u16);
    }
    w.u8((a.since * 100.0).round().clamp(0.0, 255.0) as u8);
    w.u8(((a.growth - 1.0) * 100.0).round().clamp(0.0, 255.0) as u8);
}

fn read_aim(r: &mut Reader) -> Result<Aim> {
    let b = r.u8()?;
    ensure!(b < 32, "no such aim as {b:#x}");
    let pace = match b & 7 {
        0 => Pace::Stopped,
        1 => Pace::Shuffle,
        2 => Pace::Walk,
        3 => Pace::WalkFast,
        4 => Pace::Run,
        p => bail!("no such pace as {p}"),
    };
    let mut angle = || -> Result<f32> { Ok(r.u16()? as f32 / 65535.0 * AIM_WIDEST) };
    let (angle, from) = (angle()?, angle()?);
    let (since, growth) = (r.u8()? as f32 / 100.0, r.u8()? as f32 / 100.0 + 1.0);
    Ok(Aim { angle, from, to: 0.0, since, growth, pace, crouched: b & 8 != 0, started: b & 16 != 0, look: 0, pitch: 0, turn: 0.0, hand: false, moved: 0.0 })
}

fn write_opt_aim(w: &mut Writer, a: Option<Aim>) {
    w.bool(a.is_some());
    if let Some(a) = a {
        write_aim(w, &a);
    }
}

fn read_opt_aim(r: &mut Reader) -> Result<Option<Aim>> {
    Ok(if r.bool()? { Some(read_aim(r)?) } else { None })
}

/// In a peek's first byte: what the peek keeps follows
const PEEK_KEEPS: u8 = 16;
/// In `peek::State::words`: the sidestep keys of the tick before, which a man with nothing else kept sends in the
/// first byte itself
const PEEK_SIDE_KEYS: u8 = 0x60;

fn write_peek(w: &mut Writer, peek: Option<Peek>, state: &peek::State, protocol: u8) {
    let whole = protocol > PROTOCOL_BEFORE_PEEK;
    let (which, words) = state.words();
    // Most men keep nothing: no blend, no stop, no sidestep counted, and no share of a head that is anywhere
    let keeps = whole && (which & !(PEEK_SIDE_KEYS | 1) != 0 || words[0] != 0 || peek.is_some() && which & 1 != 0);
    let first = if keeps { PEEK_KEEPS } else if whole { which & PEEK_SIDE_KEYS } else { 0 };
    match peek {
        None => w.u8(first),
        Some(p) => {
            w.u8(first | 1 | (p.right as u8) << 1 | (p.crouched as u8) << 2 | (p.returning as u8) << 3);
            if whole {
                w.f32(p.frame);
            } else {
                // A peek moved on by half frames (30 a second, ticks of 1/60), so this was exact
                w.u8((p.frame * 2.0).round() as u8);
            }
        }
    }
    if keeps {
        // The share and the blend follow only where there are any
        let [share, right, up, run] = words;
        w.u8(which);
        if which & 1 != 0 { w.u32(share); }
        if which & 2 != 0 { [right, up, run].into_iter().for_each(|v| w.u32(v)); }
    }
}

fn read_peek(r: &mut Reader, protocol: u8) -> Result<(Option<Peek>, peek::State)> {
    let whole = protocol > PROTOCOL_BEFORE_PEEK;
    let b = r.u8()?;
    let allowed = if !whole { 15 } else if b & PEEK_KEEPS != 0 { PEEK_KEEPS | 15 } else { PEEK_SIDE_KEYS | 15 };
    ensure!(b & !allowed == 0, "no such peek as {b:#x}");
    let peek = if b & 1 == 0 {
        None
    } else {
        let frame = if whole { r.f32()? } else { r.u8()? as f32 / 2.0 };
        Some(Peek { right: b & 2 != 0, crouched: b & 4 != 0, returning: b & 8 != 0, frame })
    };
    if b & PEEK_KEEPS == 0 {
        return Ok((peek, peek::State::from_words(b & PEEK_SIDE_KEYS, [0; 4])));
    }
    let which = r.u8()?;
    ensure!(which < 128, "no such state of a peek as {which:#x}");
    let share = if which & 1 != 0 { r.u32()? } else { 0 };
    let [right, up, run] = if which & 2 != 0 { [r.u32()?, r.u32()?, r.u32()?] } else { [0; 3] };
    Ok((peek, peek::State::from_words(which, [share, right, up, run])))
}

/// The yes-or-no parts of a player, and their side in the top two bits
fn flag_byte(p: &PlayerSnap) -> u8 {
    [p.on_ground, p.controlled, p.gun_trigger, p.equipped_grenade, p.crouched, p.aim.is_some()].iter().enumerate().fold(0, |acc, (n, &b)| acc | (b as u8) << n)
        | side_code(p.side) << 6
}

fn write_message(w: &mut Writer, m: &Option<(String, f32)>) {
    w.bool(m.is_some());
    if let Some((text, until)) = m {
        w.string(text);
        w.f32(*until);
    }
}

fn read_message(r: &mut Reader) -> Result<Option<(String, f32)>> {
    Ok(if r.bool()? { Some((r.string()?, r.f32()?)) } else { None })
}

fn write_hit(w: &mut Writer, hit: Option<(&'static str, f32)>) {
    match hit {
        None => w.u8(u8::MAX),
        Some((motion, start)) => { w.u8(motion_byte(motion)); w.f32(start); }
    }
}

fn read_hit(r: &mut Reader) -> Result<Option<(&'static str, f32)>> {
    Ok(match r.u8()? {
        u8::MAX => None,
        b => Some((motion_from(b)?, r.f32()?)),
    })
}

/// A player in full, after their slot
/// A player in full. Only a player with an aim, the receiver's own, carries what is on their
/// screen: their fall speed, ammo, grenades, throw charge and messages.
fn write_player(w: &mut Writer, p: &PlayerSnap, protocol: u8) {
    w.u8(flag_byte(p));
    let detailed = p.aim.is_some();
    w.v3(p.pos);
    w.u16(p.look.0);
    w.u16(p.look.1);
    write_hit(w, p.hit);
    write_opt_f32(w, p.reload_until);
    w.f32(p.flash_until);
    w.u16(p.kills as u16);
    write_throw(w, p.throw, p.charge_from, protocol);
    w.u16(p.deaths as u16);
    w.f32(p.hp);
    w.u8(p.wounds);
    w.u8(p.leg_wounds);
    write_opt_f32(w, p.respawn_at);
    write_peek(w, p.peek, &p.peek_state, protocol);
    w.varint(p.joined);
    w.bool(p.ready);
    w.string(&p.name);
    w.bool(p.continued);
    let hands = p.hands.as_ref().filter(|_| protocol > PROTOCOL_BEFORE_PARTIES);
    // Most players have the reload of the file's default and no list of magazines: a bit says whether they follow
    let reload = protocol > PROTOCOL_BEFORE_RELOADS && (p.reload_for != crate::sim::RELOAD_SECONDS || p.spare_mags.is_some());
    // Most players have nothing noted of a way up
    let climb = protocol > PROTOCOL_BEFORE_RELOADS && p.climb != Climb::default();
    w.u8(p.fire | if hands.is_some() { FIRE_WITH_HANDS } else { 0 } | if reload { FIRE_WITH_RELOAD } else { 0 } | if climb { FIRE_WITH_CLIMB } else { 0 });
    // Most players have nothing to say of a ladder: the high bit of the byte of what is in hand says whether that part follows
    let ladder = protocol > PROTOCOL_BEFORE_LADDER_PHASE && (p.ladder.is_some() || p.ladder_let_go || p.ladder_draw.is_some());
    if protocol > PROTOCOL_BEFORE_ROUNDS {
        w.u8(p.zone);
        let mut held = Writer(Vec::new());
        write_held(&mut held, p.held);
        w.u8(held.0[0] | if ladder { HELD_WITH_LADDER } else { 0 });
    }
    if detailed {
        w.f32(p.vel_y);
        w.u16(p.ammo as u16);
        w.u16(p.reserve as u16);
        w.u8(p.grenades_left as u8);
        write_opt_f32(w, p.charge_from);
        write_message(w, &p.message);
        write_opt_f32(w, p.target_hp);
    }
    if let Some(a) = &p.aim {
        write_aim(w, a);
        if protocol > PROTOCOL_BEFORE_SPREAD {
            w.u8(p.spread);
        }
    }
    if ladder {
        write_player_ladder(w, p);
    }
    if let Some(h) = hands {
        h.write(w);
    }
    if reload {
        write_reload(w, p);
    }
    if climb {
        write_climb(w, p.climb, None);
    }
}

/// A player's reload as its pictures need it, and his spare magazines (255: the sum of his spare rounds says it)
fn write_reload(w: &mut Writer, p: &PlayerSnap) {
    w.f32(p.reload_for);
    w.u8(p.spare_mags.map_or(u8::MAX, |n| n.min(u32::from(u8::MAX - 1)) as u8));
}

fn read_reload(r: &mut Reader, p: &mut PlayerSnap) -> Result<()> {
    p.reload_for = r.f32()?;
    p.spare_mags = Some(r.u8()?).filter(|&n| n != u8::MAX).map(u32::from);
    Ok(())
}

/// `base`: what the receiver has of it already, whose noted place is not sent again
fn write_climb(w: &mut Writer, c: Climb, base: Option<Climb>) {
    let (steep, slowed) = (c.slope > 1.0, c.went > 1.0);
    let kept = c.noted.is_some() && base.is_some_and(|b| b.noted == c.noted);
    w.u8(u8::from(c.noted.is_some()) | u8::from(steep) << 1 | u8::from(slowed) << 2 | u8::from(kept) << 3);
    if let Some(at) = c.noted {
        if !kept {
            w.v3(at);
        }
        w.u8(c.due);
    }
    if steep {
        w.f32(c.slope);
    }
    if slowed {
        w.f32(c.went);
    }
}

fn read_climb(r: &mut Reader, base: Option<Climb>) -> Result<Climb> {
    let flags = r.u8()?;
    let mut c = Climb::default();
    if flags & 1 != 0 {
        let at = match flags & 8 {
            0 => r.v3()?,
            _ => base.and_then(|b| b.noted).ok_or_else(|| anyhow::anyhow!("no place noted to keep"))?,
        };
        (c.noted, c.due) = (Some(at), r.u8()?);
    }
    if flags & 2 != 0 {
        c.slope = r.f32()?;
    }
    if flags & 4 != 0 {
        c.went = r.f32()?;
    }
    Ok(c)
}

fn read_player(r: &mut Reader, slot: u8, protocol: u8) -> Result<PlayerSnap> {
    let flags = r.u8()?;
    let on = |n: u8| flags >> n & 1 != 0;
    let pos = r.v3()?;
    let look = (r.u16()?, r.u16()?);
    let hit = read_hit(r)?;
    let reload_until = r.opt_f32()?;
    let flash_until = r.f32()?;
    let kills = r.u16()? as u32;
    let (throw, winding) = read_throw(r, protocol)?;
    let (deaths, hp, wounds, leg_wounds, respawn_at) = (r.u16()? as u32, r.f32()?, r.u8()?, r.u8()?, r.opt_f32()?);
    let (peek, peek_state) = read_peek(r, protocol)?;
    let joined = r.varint()?;
    let ready = r.bool()?;
    let (name, continued) = (r.string()?, r.bool()?);
    // (a message of the protocol before has no mode to give)
    let fire = if protocol < PROTOCOL_FIRE_MODE { 0 } else { r.u8()? };
    let hands = protocol > PROTOCOL_BEFORE_PARTIES && fire & FIRE_WITH_HANDS != 0;
    let fire = if hands { fire & !FIRE_WITH_HANDS } else { fire };
    let reload = protocol > PROTOCOL_BEFORE_RELOADS && fire & FIRE_WITH_RELOAD != 0;
    let fire = if reload { fire & !FIRE_WITH_RELOAD } else { fire };
    let climb = protocol > PROTOCOL_BEFORE_RELOADS && fire & FIRE_WITH_CLIMB != 0;
    let fire = if climb { fire & !FIRE_WITH_CLIMB } else { fire };
    let mut ladder = false;
    let (zone, held) = if protocol > PROTOCOL_BEFORE_ROUNDS {
        let (zone, byte) = (r.u8()?, r.u8()?);
        ladder = protocol > PROTOCOL_BEFORE_LADDER_PHASE && byte & HELD_WITH_LADDER != 0;
        (zone, held_from(byte & !if ladder { HELD_WITH_LADDER } else { 0 })?)
    } else {
        (0, Held::Gun)
    };
    let (mut vel_y, mut ammo, mut reserve, mut grenades_left, mut charge_from, mut message, mut target_hp) = (0.0, 0, 0, 0, winding, None, None);
    if on(5) {
        (vel_y, ammo, reserve, grenades_left) = (r.f32()?, r.u16()? as u32, r.u16()? as u32, r.u8()? as u32);
        (charge_from, message, target_hp) = (r.opt_f32()?, read_message(r)?, r.opt_f32()?);
    }
    let aim = if on(5) { Some(read_aim(r)?) } else { None };
    let spread = if aim.is_some() && protocol > PROTOCOL_BEFORE_SPREAD { r.u8()? } else { 0 };
    let mut p = PlayerSnap {
        slot, joined, side: side_from(flags >> 6)?, pos, vel_y, on_ground: on(0), crouched: on(4), look, controlled: on(1), ammo, reserve, reload_until, reload_for: crate::sim::RELOAD_SECONDS, spare_mags: None,
        flash_until, gun_trigger: on(2), kills, deaths, hp, wounds, leg_wounds, respawn_at, hit, equipped_grenade: on(3), grenades_left, charge_from,
        throw, message, target_hp, peek, peek_state, aim, spread, ready, name, continued, fire, zone, held, ladder: None, ladder_let_go: false, ladder_draw: None, hands: None, climb: Climb::default(),
    };
    if ladder {
        read_player_ladder(r, &mut p)?;
    }
    if hands {
        p.hands = Some(Hands::read(r)?);
    }
    if reload {
        read_reload(r, &mut p)?;
    }
    if climb {
        p.climb = read_climb(r, None)?;
    }
    Ok(p)
}

/// Returns the float's bit representation for exact comparisons.
fn bits(v: f32) -> u32 {
    v.to_bits()
}

fn opt_bits(v: Option<f32>) -> Option<u32> {
    v.map(f32::to_bits)
}

/// Mask value indicating a full player record instead of a delta.
const FULL: u32 = 1 << 31;

/// A player as it differs from `base`: a mask of the parts that changed, then those parts
fn write_player_delta(w: &mut Writer, p: &PlayerSnap, base: &PlayerSnap, protocol: u8) {
    let changed = [
        p.pos.map(bits) != base.pos.map(bits),
        bits(p.vel_y) != bits(base.vel_y),
        p.look != base.look,
        p.hit != base.hit,
        p.ammo as u16 != base.ammo as u16,
        p.reserve as u16 != base.reserve as u16,
        opt_bits(p.reload_until) != opt_bits(base.reload_until),
        bits(p.flash_until) != bits(base.flash_until),
        p.kills as u16 != base.kills as u16,
        p.grenades_left as u8 != base.grenades_left as u8,
        opt_bits(p.charge_from) != opt_bits(base.charge_from),
        p.throw != base.throw,
        flag_byte(p) != flag_byte(base),
        p.message != base.message,
        opt_bits(p.target_hp) != opt_bits(base.target_hp),
        p.deaths as u16 != base.deaths as u16,
        bits(p.hp) != bits(base.hp),
        opt_bits(p.respawn_at) != opt_bits(base.respawn_at),
        p.peek.map(|k| (k.right, k.crouched, k.returning, bits(k.frame))) != base.peek.map(|k| (k.right, k.crouched, k.returning, bits(k.frame))) || protocol > PROTOCOL_BEFORE_PEEK && p.peek_state.words() != base.peek_state.words(),
        p.aim.map(|a| (a.pace, a.crouched, a.started, [a.angle, a.from, a.to, a.since, a.growth].map(bits))) != base.aim.map(|a| (a.pace, a.crouched, a.started, [a.angle, a.from, a.to, a.since, a.growth].map(bits))) || p.spread != base.spread,
        p.joined != base.joined,
        p.ready != base.ready,
        p.name != base.name,
        p.continued != base.continued,
        (p.wounds, p.leg_wounds) != (base.wounds, base.leg_wounds),
        p.fire != base.fire,
        protocol > PROTOCOL_BEFORE_ROUNDS && (p.zone, p.held) != (base.zone, base.held),
        protocol > PROTOCOL_BEFORE_LADDER_PHASE && (p.ladder, p.ladder_let_go, opt_bits(p.ladder_draw)) != (base.ladder, base.ladder_let_go, opt_bits(base.ladder_draw)),
        protocol > PROTOCOL_BEFORE_PARTIES && p.hands != base.hands,
        protocol > PROTOCOL_BEFORE_RELOADS && (bits(p.reload_for), p.spare_mags) != (bits(base.reload_for), base.spare_mags),
        protocol > PROTOCOL_BEFORE_RELOADS && p.climb != base.climb,
    ];
    w.varint(changed.iter().enumerate().fold(0, |acc, (n, &c)| acc | (c as u32) << n));
    if changed[0] { w.v3(p.pos); }
    if changed[1] { w.f32(p.vel_y); }
    if changed[2] { w.u16(p.look.0); w.u16(p.look.1); }
    if changed[3] { write_hit(w, p.hit); }
    if changed[4] { w.u16(p.ammo as u16); }
    if changed[5] { w.u16(p.reserve as u16); }
    if changed[6] { write_opt_f32(w, p.reload_until); }
    if changed[7] { w.f32(p.flash_until); }
    if changed[8] { w.u16(p.kills as u16); }
    if changed[9] { w.u8(p.grenades_left as u8); }
    if changed[10] { write_opt_f32(w, p.charge_from); }
    if changed[11] { write_throw(w, p.throw, None, protocol); }
    if changed[12] { w.u8(flag_byte(p)); }
    if changed[13] { write_message(w, &p.message); }
    if changed[14] { write_opt_f32(w, p.target_hp); }
    if changed[15] { w.u16(p.deaths as u16); }
    if changed[16] { w.f32(p.hp); }
    if changed[17] { write_opt_f32(w, p.respawn_at); }
    if changed[18] { write_peek(w, p.peek, &p.peek_state, protocol); }
    if changed[19] {
        write_opt_aim(w, p.aim);
        if p.aim.is_some() && protocol > PROTOCOL_BEFORE_SPREAD {
            w.u8(p.spread);
        }
    }
    if changed[20] { w.varint(p.joined); }
    if changed[21] { w.bool(p.ready); }
    if changed[22] { w.string(&p.name); }
    if changed[23] { w.bool(p.continued); }
    if changed[24] { w.u8(p.wounds); w.u8(p.leg_wounds); }
    if changed[25] { w.u8(p.fire); }
    if changed[26] { w.u8(p.zone); write_held(w, p.held); }
    if changed[27] { write_player_ladder(w, p); }
    if changed[28] {
        w.bool(p.hands.is_some());
        if let Some(h) = &p.hands {
            h.write(w);
        }
    }
    if changed[29] { write_reload(w, p); }
    if changed[30] { write_climb(w, p.climb, Some(base.climb)); }
}

/// The player `base` was, changed as the mask in the message says
fn read_player_delta(r: &mut Reader, mask: u32, base: &PlayerSnap, protocol: u8) -> Result<PlayerSnap> {
    let parts = if protocol < PROTOCOL_FIRE_MODE { 25 } else if protocol > PROTOCOL_BEFORE_RELOADS { 31 } else if protocol > PROTOCOL_BEFORE_PARTIES { 29 } else if protocol > PROTOCOL_BEFORE_LADDER_PHASE { 28 } else if protocol > PROTOCOL_BEFORE_ROUNDS { 27 } else { 26 };
    ensure!(mask < 1 << parts, "no such parts of a player as {mask:#x}");
    let on = |n: u32| mask >> n & 1 != 0;
    let mut p = base.clone();
    if on(0) { p.pos = r.v3()?; }
    if on(1) { p.vel_y = r.f32()?; }
    if on(2) { p.look = (r.u16()?, r.u16()?); }
    if on(3) { p.hit = read_hit(r)?; }
    if on(4) { p.ammo = r.u16()? as u32; }
    if on(5) { p.reserve = r.u16()? as u32; }
    if on(6) { p.reload_until = r.opt_f32()?; }
    if on(7) { p.flash_until = r.f32()?; }
    if on(8) { p.kills = r.u16()? as u32; }
    if on(9) { p.grenades_left = r.u8()? as u32; }
    if on(10) { p.charge_from = r.opt_f32()?; }
    if on(11) { p.throw = read_throw(r, protocol)?.0; }
    if on(12) {
        let flags = r.u8()?;
        let f = |n: u8| flags >> n & 1 != 0;
        (p.on_ground, p.controlled, p.gun_trigger, p.equipped_grenade, p.crouched) = (f(0), f(1), f(2), f(3), f(4));
        p.side = side_from(flags >> 6)?;
    }
    if on(13) { p.message = read_message(r)?; }
    if on(14) { p.target_hp = r.opt_f32()?; }
    if on(15) { p.deaths = r.u16()? as u32; }
    if on(16) { p.hp = r.f32()?; }
    if on(17) { p.respawn_at = r.opt_f32()?; }
    if on(18) { (p.peek, p.peek_state) = read_peek(r, protocol)?; }
    if on(19) {
        p.aim = read_opt_aim(r)?;
        p.spread = if p.aim.is_some() && protocol > PROTOCOL_BEFORE_SPREAD { r.u8()? } else { 0 };
    }
    if on(20) { p.joined = r.varint()?; }
    if on(21) { p.ready = r.bool()?; }
    if on(22) { p.name = r.string()?; }
    if on(23) { p.continued = r.bool()?; }
    if on(24) { (p.wounds, p.leg_wounds) = (r.u8()?, r.u8()?); }
    if on(25) { p.fire = r.u8()?; }
    if on(26) { (p.zone, p.held) = (r.u8()?, read_held(r)?); }
    if on(27) { read_player_ladder(r, &mut p)?; }
    if on(28) { p.hands = if r.bool()? { Some(Hands::read(r)?) } else { None }; }
    if on(29) { read_reload(r, &mut p)?; }
    if on(30) { p.climb = read_climb(r, Some(base.climb))?; }
    Ok(p)
}

/// One bit for each of `flags`, eight to a byte
fn write_bits(w: &mut Writer, flags: &[bool]) {
    for chunk in flags.chunks(8) {
        w.u8(chunk.iter().enumerate().fold(0, |acc, (n, &b)| acc | (b as u8) << n));
    }
}

fn read_bits(r: &mut Reader, n: usize) -> Result<Vec<bool>> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n.div_ceil(8) {
        let byte = r.u8()?;
        out.extend((0..8).map(|i| byte >> i & 1 != 0));
    }
    out.truncate(n);
    Ok(out)
}

/// A list where the things that are the same as in `base` are only marked as such. The reader
/// has to know how many there are, and has to have the same `base`.
fn write_changed<T: PartialEq>(w: &mut Writer, now: &[T], base: Option<&[T]>, mut one: impl FnMut(&mut Writer, &T)) {
    let base = base.filter(|b| b.len() == now.len());
    let changed: Vec<bool> = now.iter().enumerate().map(|(i, t)| base.is_none_or(|b| b[i] != *t)).collect();
    if base.is_some() {
        write_bits(w, &changed);
    }
    for (t, _) in now.iter().zip(&changed).filter(|(_, c)| **c) {
        one(w, t);
    }
}

fn read_changed<T: Clone>(r: &mut Reader, n: usize, base: Option<&[T]>, mut one: impl FnMut(&mut Reader) -> Result<T>) -> Result<Vec<T>> {
    let base = base.filter(|b| b.len() == n);
    let changed = if base.is_some() { read_bits(r, n)? } else { vec![true; n] };
    (0..n).map(|i| match base {
        Some(b) if !changed[i] => Ok(b[i].clone()),
        _ => one(r),
    }).collect()
}

/// The stance number of a man whose team is not yet woken
const INACTIVE_STANCE: u8 = 0xf;

/// The stance number of one who kneels having given up
const GAVE_UP_STANCE: u8 = 0xe;

/// A body's ladder: none, or which phase it is in (1 to 8), the ladder, its place along it, the way and the phase's own
fn write_ladder(w: &mut Writer, on: Option<OnLadder>) {
    let Some(on) = on else { return w.u8(0) };
    let kind = match on.phase {
        LadderPhase::Mount { .. } => 1,
        LadderPhase::On { .. } => 2,
        LadderPhase::Off { .. } => 3,
        LadderPhase::Stow { .. } => 4,
        LadderPhase::Begin { .. } => 5,
        LadderPhase::Moving { .. } => 6,
        LadderPhase::End { .. } => 7,
        LadderPhase::StepOff { .. } => 8,
    };
    w.u8(kind);
    w.u16(on.index.min(u16::MAX as usize) as u16);
    w.f32(on.lateral);
    w.bool(on.going_up);
    let top = |end| end == End::Top;
    match on.phase {
        LadderPhase::Mount { from, to, start } => { w.v3(from); w.v3(to); w.f32(start); }
        LadderPhase::On { y } => w.f32(y),
        LadderPhase::Off { from, to, start, end } => { w.v3(from); w.v3(to); w.f32(start); w.bool(top(end)); }
        LadderPhase::Stow { end, at, until } => { w.bool(top(end)); w.v3(at); w.f32(until); }
        LadderPhase::Begin { end, base, start } | LadderPhase::End { end, base, start } => { w.bool(top(end)); w.v3(base); w.f32(start); }
        LadderPhase::Moving { y, period } => { w.f32(y); w.f32(period); }
        LadderPhase::StepOff { base, start } => { w.v3(base); w.f32(start); }
    }
}

fn read_ladder(r: &mut Reader) -> Result<Option<OnLadder>> {
    let kind = r.u8()?;
    if kind == 0 {
        return Ok(None);
    }
    let (index, lateral, going_up) = (r.u16()? as usize, r.f32()?, r.bool()?);
    let end = |top| if top { End::Top } else { End::Bottom };
    let phase = match kind {
        1 => LadderPhase::Mount { from: r.v3()?, to: r.v3()?, start: r.f32()? },
        2 => LadderPhase::On { y: r.f32()? },
        3 => LadderPhase::Off { from: r.v3()?, to: r.v3()?, start: r.f32()?, end: end(r.bool()?) },
        4 => LadderPhase::Stow { end: end(r.bool()?), at: r.v3()?, until: r.f32()? },
        5 => LadderPhase::Begin { end: end(r.bool()?), base: r.v3()?, start: r.f32()? },
        6 => LadderPhase::Moving { y: r.f32()?, period: r.f32()? },
        7 => LadderPhase::End { end: end(r.bool()?), base: r.v3()?, start: r.f32()? },
        8 => LadderPhase::StepOff { base: r.v3()?, start: r.f32()? },
        _ => anyhow::bail!("no such ladder phase as {kind}"),
    };
    Ok(Some(OnLadder { index, phase, lateral, going_up }))
}

/// A player's ladder and what goes on after it
fn write_player_ladder(w: &mut Writer, p: &PlayerSnap) {
    write_ladder(w, p.ladder);
    w.bool(p.ladder_let_go);
    write_opt_f32(w, p.ladder_draw);
}

fn read_player_ladder(r: &mut Reader, p: &mut PlayerSnap) -> Result<()> {
    p.ladder = read_ladder(r)?;
    p.ladder_let_go = r.bool()?;
    p.ladder_draw = r.opt_f32()?;
    Ok(())
}

/// In a character's ladder state, for one who is on a ladder in no climbing pose (his phase follows)
const NOT_CLIMBING: u8 = u8::MAX;

fn write_npc(w: &mut Writer, n: &NpcSnap, protocol: u8) {
    w.v3(n.pos);
    let packed = protocol > PROTOCOL_BEFORE_GESTURES;
    if packed {
        w.u16(facing_code(n.yaw));
    } else {
        w.f32(n.yaw);
    }
    // Health is shown in whole points, rounded up so the living are never shown as dead. It never passes 100: its top
    // bit says that a gesture or a reload follows the rest
    let gesture = n.gesture.and_then(|(m, start)| Some((gesture_byte(m)?, start)));
    let more = packed && (gesture.is_some() || n.reload.is_some());
    let most = if packed { 127.0 } else { 255.0 };
    w.u8(n.hp.ceil().clamp(0.0, most) as u8 | (more as u8) << 7);
    // The state's top bit is aiming, the next walking, and the four below them the stance
    // The last stance number, which no stance has, says the man is not yet in play
    let stance = if n.inactive { INACTIVE_STANCE } else if n.gave_up && protocol > PROTOCOL_BEFORE_GIVING_UP { GAVE_UP_STANCE } else { n.stance.map_or(0, |s| 1 + crate::mission::Stance::ALL.iter().position(|&t| t == s).unwrap_or(0) as u8) };
    let aiming = if n.aiming { 0x80 } else { 0 } | if n.walking { 0x40 } else { 0 } | stance << 2;
    match n.state {
        // State 3: on a ladder, whatever else it is doing (the ladder's pose is all that is drawn of a living one)
        _ if n.climb.is_some() || (protocol > PROTOCOL_BEFORE_LADDER_PHASE && n.ladder.is_some()) => {
            let (ladder, up) = n.climb.unwrap_or((NOT_CLIMBING, false));
            w.u8(3 | aiming);
            w.u8(ladder);
            w.bool(up);
            if protocol > PROTOCOL_BEFORE_LADDER_PHASE {
                write_ladder(w, n.ladder);
            }
        }
        NpcState::Idle => w.u8(aiming),
        NpcState::Reacting { motion, start } => { w.u8(1 | aiming); w.u8(motion_byte(motion)); w.f32(start); }
        NpcState::Dead { motion, start } => { w.u8(2 | aiming); w.u8(motion_byte(motion)); w.f32(start); w.u8(n.zone); }
    }
    // How it walks, while it does
    if n.walking {
        w.u8(n.gait as u8);
        w.u8(n.legs.map_or(0, |m| 1 + crate::sim::terrorist::LEG_MOTIONS.iter().position(|&l| l == m).unwrap_or(0) as u8));
    }
    if more {
        w.u8(gesture.is_some() as u8 | (n.reload.is_some() as u8) << 1 | (n.reload.is_some_and(|r| r.1) as u8) << 2);
        if let Some((motion, start)) = gesture {
            w.u8(motion);
            w.f32(start);
        }
        if let Some((t, _)) = n.reload {
            w.u8(t);
        }
    }
}

fn read_npc(r: &mut Reader, legs_sent: bool, climb_sent: bool, ladder_sent: bool, packed: bool) -> Result<NpcSnap> {
    let pos = r.v3()?;
    let yaw = if packed { r.u16()? as f32 * (360.0 / 65536.0) } else { r.f32()? };
    let health = r.u8()?;
    let more = packed && health & 0x80 != 0;
    let hp = if packed { health & 0x7f } else { health } as f32;
    let byte = r.u8()?;
    let (aiming, walking) = (byte & 0x80 != 0, byte & 0x40 != 0);
    let inactive = (byte >> 2) & 0xf == INACTIVE_STANCE;
    let gave_up = (byte >> 2) & 0xf == GAVE_UP_STANCE;
    let stance = match (byte >> 2) & 0xf {
        0 => None,
        GAVE_UP_STANCE => Some(crate::mission::Stance::Kneel),
        s => crate::mission::Stance::ALL.get(s as usize - 1).copied(),
    };
    let mut zone = 0;
    let mut climb = None;
    let mut ladder = None;
    let state = match byte & 0x3 {
        0 => NpcState::Idle,
        3 if climb_sent => {
            let (index, up) = (r.u8()?, r.bool()?);
            climb = (!ladder_sent || index != NOT_CLIMBING).then_some((index, up));
            if ladder_sent {
                ladder = read_ladder(r)?;
            }
            NpcState::Idle
        }
        1 => NpcState::Reacting { motion: motion_from(r.u8()?)?, start: r.f32()? },
        2 => {
            let state = NpcState::Dead { motion: motion_from(r.u8()?)?, start: r.f32()? };
            zone = r.u8()?;
            state
        }
        s => bail!("no such state as {s}"),
    };
    use crate::sim::characters::Gait;
    let gait = match (walking, if walking { r.u8()? } else { 1 }) {
        (_, 0) => Gait::Creep,
        (_, 1) => Gait::Walk,
        (_, 2) => Gait::Run,
        (_, g) => bail!("no such gait as {g}"),
    };
    let legs = match (walking && legs_sent, if walking && legs_sent { r.u8()? } else { 0 }) {
        (_, 0) => None,
        (_, l) => Some(*crate::sim::terrorist::LEG_MOTIONS.get(l as usize - 1).ok_or_else(|| anyhow::anyhow!("no such leg motion as {l}"))?),
    };
    let (mut gesture, mut reload) = (None, None);
    if more {
        let has = r.u8()?;
        ensure!(has < 8, "no such additions to a character as {has}");
        if has & 1 != 0 {
            gesture = Some((gesture_from(r.u8()?)?, r.f32()?));
        }
        if has & 2 != 0 {
            reload = Some((r.u8()?, has & 4 != 0));
        }
    }
    Ok(NpcSnap { pos, yaw, hp, state, aiming, walking, gait, legs, stance, climb, ladder, inactive, gave_up, zone, gesture, reload })
}

fn write_thrown(w: &mut Writer, t: &ThrownSnap, protocol: u8) {
    w.u8(t.owner);
    w.v3(t.pos);
    w.f32(t.spin);
    w.u8(t.kind);
    if let Some(r) = t.round.as_ref().filter(|_| t.kind == ROUND) {
        w.string(&r.model);
        w.f32(r.yaw);
    }
    if protocol > PROTOCOL_BEFORE_ROUNDS {
        w.varint(t.id);
    }
}

fn read_thrown(r: &mut Reader, protocol: u8) -> Result<ThrownSnap> {
    let (owner, pos, spin, kind) = (r.u8()?, read_place(r)?, r.f32()?, r.u8()?);
    ensure!(spin.is_finite(), "a grenade turned {spin}");
    ensure!(kind <= ROUND || protocol <= PROTOCOL_BEFORE_ROUNDS, "no such grenade as {kind}");
    let round = if kind == ROUND {
        let (model, yaw) = (r.string()?, r.f32()?);
        // The name of a file in the folder of models, and nothing that leads out of it
        ensure!(!model.contains(['/', '\\', ':', '\0']) && !model.contains(".."), "no such model as {model:?}");
        ensure!(yaw.is_finite(), "a round fired toward {yaw}");
        Some(RoundSnap { model, yaw })
    } else {
        None
    };
    let id = if protocol > PROTOCOL_BEFORE_ROUNDS { r.varint()? } else { 0 };
    Ok(ThrownSnap { owner, pos, spin, kind, round, id })
}

fn write_canister(w: &mut Writer, c: &CanisterSnap) {
    w.u64(c.seed);
    w.v3(c.pos);
    w.f32(c.born);
}

fn read_canister(r: &mut Reader) -> Result<CanisterSnap> {
    let c = CanisterSnap { seed: r.u64()?, pos: read_place(r)?, born: r.f32()? };
    ensure!(c.born.is_finite(), "a cloud begun at {}", c.born);
    Ok(c)
}

/// Everything in a snapshot but its events, as it differs from `base` if there is one, in `protocol` (the one now or the last before
/// it, for a tape)
fn write_state(w: &mut Writer, s: &Snapshot, base: Option<&Snapshot>, protocol: u8) {
    // Against a baseline, the tick and the input's number are the steps from its own
    let since = base.filter(|_| protocol > PROTOCOL_BEFORE_GESTURES);
    match since {
        Some(b) => w.varint(s.tick.wrapping_sub(b.tick)),
        None => w.u32(s.tick),
    }
    w.f32(s.time);
    match since {
        Some(b) => w.varint(s.ack_seq.wrapping_sub(b.ack_seq)),
        None => w.u32(s.ack_seq),
    }
    w.varint(s.lobby_ack);
    if protocol > PROTOCOL_BEFORE_NEXT_MAN {
        w.u8(s.me.unwrap_or(u8::MAX));
    }
    // Its second bit says that the objects that are not whole follow at the end, when they are not as the baseline has them:
    // a level with all of them whole, or unchanged, costs nothing
    let objects = protocol > PROTOCOL_BEFORE_OBJECTS && s.objects.as_slice() != base.map_or(&[][..], |b| b.objects.as_slice());
    let falls = protocol > PROTOCOL_BEFORE_FALLS && s.falls.as_slice() != base.map_or(&[][..], |b| b.falls.as_slice());
    let devices = protocol > PROTOCOL_BEFORE_PARTIES && s.devices.as_ref() != base.and_then(|b| b.devices.as_ref()) && s.devices.is_some();
    let team = protocol > PROTOCOL_BEFORE_NEXT_MAN && s.team.as_ref() != base.and_then(|b| b.team.as_ref());
    w.u8(s.culling as u8 | (objects as u8) << 1 | (falls as u8) << 2 | (devices as u8) << 3 | (team as u8) << 4);
    w.u8(s.players.len() as u8);
    for p in &s.players {
        w.u8(p.slot);
        match base.and_then(|b| b.players.iter().find(|q| q.slot == p.slot)) {
            Some(q) => write_player_delta(w, p, q, protocol),
            None => {
                w.varint(FULL);
                write_player(w, p, protocol);
            }
        }
    }
    w.u16(s.npcs.len() as u16);
    write_changed(w, &s.npcs, base.map(|b| &b.npcs[..]), |w, n| write_npc(w, n, protocol));
    w.u8(s.thrown.len() as u8);
    write_changed(w, &s.thrown, base.map(|b| &b.thrown[..]), |w, t| write_thrown(w, t, protocol));
    if protocol > PROTOCOL_BEFORE_ROUNDS {
        w.u8(s.canisters.len() as u8);
        write_changed(w, &s.canisters, base.map(|b| &b.canisters[..]), write_canister);
    }
    w.u16(s.doors.len() as u16);
    // Which way it is going and whether it is aimed share a byte; the aim follows only if it is
    write_changed(w, &s.doors, base.map(|b| &b.doors[..]), |w, &(open, opening, aim, gone)| {
        w.f32(open);
        w.u8(opening as u8 | (aim.is_some() as u8) << 1 | (gone as u8) << 2);
        if let Some(a) = aim {
            w.f32(a);
        }
    });
    if protocol > PROTOCOL_BEFORE_ROUNDS {
        w.u16(s.debris.len() as u16);
        write_changed(w, &s.debris, base.map(|b| &b.debris[..]), |w, t| {
            write_door_throw(w, t);
            w.f32(t.at);
        });
    }
    // Panes only ever break within a round, and a base is always of the same round, so only
    // the ones the base does not know of are sent
    let new: Vec<&(u16, f32)> = s.broken.iter().filter(|b| base.is_none_or(|base| !base.broken.contains(b))).collect();
    w.u16(new.len() as u16);
    for &&(i, at) in &new {
        w.u16(i);
        w.f32(at);
    }
    write_round(w, &s.round, protocol);
    // The session only when it has changed
    match base.filter(|b| b.session == s.session) {
        Some(_) => w.bool(false),
        None => {
            w.bool(true);
            write_session(w, &s.session);
        }
    }
    // The results: 0 as before (none, with no snapshot before), 1 new ones, 2 none now
    match (base.map(|b| &b.results), &s.results) {
        (Some(b), now) if b == now => w.u8(0),
        (None, None) => w.u8(0),
        (_, Some(results)) => {
            w.u8(1);
            write_results(w, results);
        }
        (_, None) => w.u8(2),
    }
    if protocol > PROTOCOL_BEFORE_VEHICLES {
        write_cars(w, &s.cars, protocol > PROTOCOL_BEFORE_DAMAGE);
    }
    if objects {
        w.u16(s.objects.len() as u16);
        for &(k, stage) in &s.objects {
            w.u16(k);
            w.u8(stage);
        }
    }
    if falls {
        w.u16(s.falls.len() as u16);
        for &(k, fallen) in &s.falls {
            w.u16(k);
            w.f32(fallen);
        }
    }
    if let Some(d) = s.devices.as_ref().filter(|_| devices) {
        d.write(w);
    }
    if team {
        w.bool(s.team.is_some());
        if let Some(t) = &s.team {
            t.write(w);
        }
    }
}

fn write_cars(w: &mut Writer, cars: &[CarSnap], damage: bool) {
    w.u8(cars.len() as u8);
    for c in cars {
        w.v3(c.at);
        w.f32(c.yaw);
        w.v3(c.up);
        w.f32(c.speed);
        w.f32(c.wheel);
        w.u8(c.state);
        w.bool(c.waiting);
        w.u8(c.seats.len() as u8);
        for seat in &c.seats {
            w.u16(seat.unwrap_or(u16::MAX));
        }
        w.u8(c.broken.len() as u8);
        for &b in &c.broken {
            w.bool(b);
        }
        if damage {
            w.bool(c.engine_dead);
            w.bool(c.destroyed);
            w.bool(c.horn);
            w.u8(c.burst.len() as u8);
            for &b in &c.burst {
                w.bool(b);
            }
        }
    }
}

fn read_cars(r: &mut Reader, damage: bool) -> Result<Vec<CarSnap>> {
    (0..r.u8()?).map(|_| {
        let (at, yaw, up, speed, wheel, state, waiting) = (r.v3()?, r.f32()?, r.v3()?, r.f32()?, r.f32()?, r.u8()?, r.bool()?);
        ensure!(at.iter().chain(&up).chain([&yaw, &speed, &wheel]).all(|v| v.is_finite()), "a vehicle at {at:?}");
        ensure!(crate::vehicle::State::of_code(state).is_some(), "no such state of a vehicle as {state}");
        let seats = (0..r.u8()?).map(|_| Ok(Some(r.u16()?).filter(|&s| s != u16::MAX))).collect::<Result<_>>()?;
        let broken = (0..r.u8()?).map(|_| r.bool()).collect::<Result<_>>()?;
        let (engine_dead, destroyed, horn) = if damage { (r.bool()?, r.bool()?, r.bool()?) } else { (false, false, false) };
        let burst = if damage { (0..r.u8()?).map(|_| r.bool()).collect::<Result<_>>()? } else { Vec::new() };
        Ok(CarSnap { at, yaw, up, speed, wheel, state, waiting, seats, broken, engine_dead, destroyed, horn, burst })
    }).collect()
}

pub fn write_results(w: &mut Writer, r: &RoundResults) {
    w.u16(r.number);
    w.u8(outcome_code(Some(r.outcome)).0);
    w.u8(r.winner.unwrap_or(u8::MAX));
    w.u16(r.played);
    w.u8(r.rows.len() as u8);
    for row in &r.rows {
        w.u8(row.slot);
        w.varint(row.joined);
        w.string(&row.name);
        w.u8(side_code(row.side) | (row.left as u8) << 2 | ((row.end == Ending::Killed) as u8) << 3);
        for v in [row.stats.kills, row.stats.fired, row.stats.hits, row.stats.taken] {
            w.varint(v);
        }
        w.u8(row.killed_by.unwrap_or(u8::MAX));
    }
}

pub fn read_results(r: &mut Reader) -> Result<RoundResults> {
    let (number, code, winner, played, n) = (r.u16()?, r.u8()?, r.u8()?, r.u16()?, r.u8()? as usize);
    ensure!(n <= MOST_MEN, "too many players in the results");
    let mut rows = Vec::with_capacity(n);
    for _ in 0..n {
        let (slot, joined, name, flags) = (r.u8()?, r.varint()?, r.string()?, r.u8()?);
        ensure!(flags < 1 << 4, "no such result flags as {flags:#x}");
        let stats = RoundStats { kills: r.varint()?, fired: r.varint()?, hits: r.varint()?, taken: r.varint()? };
        let killed_by = Some(r.u8()?).filter(|&k| k != u8::MAX);
        let end = if flags >> 3 & 1 != 0 { Ending::Killed } else { Ending::Alive };
        rows.push(ResultRow { slot, joined, name, side: side_from(flags & 3)?, left: flags >> 2 & 1 != 0, end, stats, killed_by });
    }
    // Every row named must be one of them
    ensure!(rows.iter().all(|row| row.killed_by.is_none_or(|k| (k as usize) < n)), "a killer who is not in the results");
    let winner = Some(winner).filter(|&w| w != u8::MAX);
    ensure!(winner.is_none_or(|w| (w as usize) < n), "a winner who is not in the results");
    let Some(outcome) = outcome_from(code, winner.map_or(0, |w| rows[w as usize].slot))? else { bail!("results with no outcome") };
    Ok(RoundResults { number, outcome, winner, played, rows })
}

pub fn write_session(w: &mut Writer, s: &Session) {
    w.varint(s.generation);
    w.u8(s.host.unwrap_or(u8::MAX));
    // No round is 0 seconds long, so 0 is no limit
    w.u16(s.time_limit.unwrap_or(0));
    w.bool(s.friendly_fire);
    w.u8(s.base_pair);
    w.bool(s.auto_countdown);
}

pub fn read_session(r: &mut Reader) -> Result<Session> {
    let (generation, host, time_limit) = (r.varint()?, r.u8()?, r.u16()?);
    Ok(Session { generation, host: (host != u8::MAX).then_some(host), time_limit: (time_limit != 0).then_some(time_limit), friendly_fire: r.bool()?, base_pair: r.u8()?, auto_countdown: r.bool()? })
}

fn outcome_code(o: Option<Outcome>) -> (u8, u8) {
    match o {
        None => (0, 0),
        Some(Outcome::Won(s)) => (1 + s.index() as u8, 0),
        Some(Outcome::Draw) => (3, 0),
        Some(Outcome::CalledOff) => (4, 0),
        Some(Outcome::Survived(p)) => (5, p),
        Some(Outcome::HuntWon) => (6, 0),
        Some(Outcome::HuntLost) => (7, 0),
    }
}

fn outcome_from(code: u8, slot: u8) -> Result<Option<Outcome>> {
    Ok(match code {
        0 => None,
        1 => Some(Outcome::Won(Side::Blue)),
        2 => Some(Outcome::Won(Side::Gold)),
        3 => Some(Outcome::Draw),
        4 => Some(Outcome::CalledOff),
        5 => Some(Outcome::Survived(slot)),
        6 => Some(Outcome::HuntWon),
        7 => Some(Outcome::HuntLost),
        c => bail!("no such outcome as {c}"),
    })
}

fn write_round(w: &mut Writer, r: &RoundState, protocol: u8) {
    w.u8(r.phase.code());
    if protocol > PROTOCOL_BEFORE_PARTIES {
        w.u8(match r.paused {
            None => 0,
            Some(Pause::Menu(p)) => 1 + 2 * p,
            Some(Pause::PadLost(p)) => 2 + 2 * p,
        });
    }
    if r.phase == Phase::Open {
        return;
    }
    w.u16(r.number);
    w.opt_f32(r.ends);
    w.u16(r.wins[0]);
    w.u16(r.wins[1]);
    let (code, slot) = outcome_code(r.last);
    w.u8(code);
    w.u8(slot);
}

fn read_round(r: &mut Reader, protocol: u8) -> Result<RoundState> {
    let Some(phase) = Phase::from_code(r.u8()?) else { bail!("no such phase") };
    let paused = match if protocol > PROTOCOL_BEFORE_PARTIES { r.u8()? } else { 0 } {
        0 => None,
        c if (c as usize) <= 2 * MOST_MEN => Some(if c % 2 == 1 { Pause::Menu((c - 1) / 2) } else { Pause::PadLost((c - 2) / 2) }),
        c => bail!("no such pause as {c}"),
    };
    if phase == Phase::Open {
        return Ok(RoundState { paused, ..RoundState::default() });
    }
    let (number, ends, wins) = (r.u16()?, r.opt_f32()?, [r.u16()?, r.u16()?]);
    let last = outcome_from(r.u8()?, r.u8()?)?;
    Ok(RoundState { phase, number, ends, wins, last, paused })
}

fn read_state(r: &mut Reader, base: Option<&Snapshot>, protocol: u8) -> Result<Snapshot> {
    let legs_sent = protocol > PROTOCOL_BEFORE_LEGS;
    let since = base.filter(|_| protocol > PROTOCOL_BEFORE_GESTURES);
    let tick = match since {
        Some(b) => stepped(b.tick, r.varint()?)?,
        None => r.u32()?,
    };
    let time = r.f32()?;
    let ack_seq = match since {
        Some(b) => stepped(b.ack_seq, r.varint()?)?,
        None => r.u32()?,
    };
    let lobby_ack = r.varint()?;
    let me = if protocol > PROTOCOL_BEFORE_NEXT_MAN { Some(r.u8()?).filter(|&m| (m as usize) < MOST_MEN) } else { None };
    let bits = r.u8()?;
    let known = if protocol > PROTOCOL_BEFORE_NEXT_MAN { 31 } else if protocol > PROTOCOL_BEFORE_PARTIES { 15 } else if protocol > PROTOCOL_BEFORE_FALLS { 7 } else if protocol > PROTOCOL_BEFORE_OBJECTS { 3 } else { 1 };
    ensure!(bits <= known, "no such culling byte as {bits}");
    let (culling, broken_objects, fallen_objects) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
    let n = r.u8()? as usize;
    ensure!(n <= MOST_MEN, "too many players");
    let mut players = Vec::with_capacity(n);
    for _ in 0..n {
        let slot = r.u8()?;
        ensure!((slot as usize) < MOST_MEN && players.iter().all(|p: &PlayerSnap| p.slot != slot), "no free slot {slot}");
        let mask = r.varint()?;
        players.push(if mask == FULL {
            read_player(r, slot, protocol)?
        } else {
            let Some(q) = base.and_then(|b| b.players.iter().find(|q| q.slot == slot)) else { bail!("a change to player {slot}, who was not there") };
            read_player_delta(r, mask, q, protocol)?
        });
    }
    let n = r.u16()? as usize;
    let npcs = read_changed(r, n, base.map(|b| &b.npcs[..]), |r| read_npc(r, legs_sent, protocol > PROTOCOL_BEFORE_CLIMB, protocol > PROTOCOL_BEFORE_LADDER_PHASE, protocol > PROTOCOL_BEFORE_GESTURES))?;
    let n = r.u8()? as usize;
    let thrown = read_changed(r, n, base.map(|b| &b.thrown[..]), |r| read_thrown(r, protocol))?;
    let canisters = if protocol > PROTOCOL_BEFORE_ROUNDS {
        let n = r.u8()? as usize;
        read_changed(r, n, base.map(|b| &b.canisters[..]), read_canister)?
    } else {
        Vec::new()
    };
    let n = r.u16()? as usize;
    let doors = read_changed(r, n, base.map(|b| &b.doors[..]), |r| {
        let open = r.f32()?;
        // How far a door is open, or the angle of a thing that turns without end, which is any (`Snapshot::apply` tells them apart)
        ensure!(open.is_finite(), "a door {open} open");
        let flags = r.u8()?;
        ensure!(flags < if protocol > PROTOCOL_BEFORE_DOOR_GONE { 8 } else { 4 }, "no such door state as {flags}");
        let aim = if flags & 2 != 0 { Some(r.f32()?) } else { None };
        ensure!(aim.is_none_or(|a| (0.0..=1.0).contains(&a)), "a door aimed at {aim:?}");
        Ok((open, flags & 1 != 0, aim, flags & 4 != 0))
    })?;
    let debris = if protocol > PROTOCOL_BEFORE_ROUNDS {
        let n = r.u16()? as usize;
        read_changed(r, n, base.map(|b| &b.debris[..]), |r| {
            let t = read_door_throw(r)?;
            let at = r.f32()?;
            ensure!(at.is_finite(), "a door destroyed at {at}");
            Ok(DoorThrow { at, ..t })
        })?
    } else {
        Vec::new()
    };
    let mut broken = base.map_or(Vec::new(), |b| b.broken.clone());
    for _ in 0..r.u16()? {
        let (i, at) = (r.u16()?, r.f32()?);
        match broken.iter_mut().find(|b| b.0 == i) {
            Some(b) => b.1 = at,
            None => broken.push((i, at)),
        }
    }
    broken.sort_by_key(|b| b.0);
    let round = read_round(r, protocol)?;
    let session = match (r.bool()?, base) {
        (true, _) => read_session(r)?,
        (false, Some(b)) => b.session,
        (false, None) => bail!("a session unchanged from no snapshot"),
    };
    let results = match r.u8()? {
        0 => base.and_then(|b| b.results.clone()),
        1 => Some(read_results(r)?),
        2 => None,
        t => bail!("no such results tag as {t}"),
    };
    let cars = if protocol > PROTOCOL_BEFORE_VEHICLES { read_cars(r, protocol > PROTOCOL_BEFORE_DAMAGE)? } else { Vec::new() };
    let mut objects = base.map_or(Vec::new(), |b| b.objects.clone());
    if broken_objects {
        objects.clear();
        for _ in 0..r.u16()? {
            let (k, stage) = (r.u16()?, r.u8()?);
            // Broken and gone are the stages said, each object once, by rising number
            ensure!(objects.last().is_none_or(|&(before, _)| before < k), "object {k} out of order");
            ensure!(matches!(stage, 1 | 2), "no such object stage as {stage}");
            objects.push((k, stage));
        }
    }
    let mut falls = base.map_or(Vec::new(), |b| b.falls.clone());
    if fallen_objects {
        falls.clear();
        for _ in 0..r.u16()? {
            let (k, fallen) = (r.u16()?, r.f32()?);
            ensure!(falls.last().is_none_or(|&(before, _)| before < k), "fallen object {k} out of order");
            ensure!(fallen.is_finite(), "object {k} has fallen by no number");
            falls.push((k, fallen));
        }
    }
    let devices = if bits & 8 != 0 { Some(Devices::read(r)?) } else { base.and_then(|b| b.devices.clone()) };
    let team = if bits & 16 == 0 { base.and_then(|b| b.team.clone()) } else if r.bool()? { Some(TeamView::read(r)?) } else { None };
    Ok(Snapshot { tick, time, ack_seq, lobby_ack, me, culling, players, npcs, thrown, canisters, doors, debris, broken, objects, falls, cars, devices, team, round, session, results, events: Vec::new() })
}

pub fn write_setup(w: &mut Writer, s: &Setup) {
    w.string(&s.map);
    w.string(&s.model);
    w.string(&s.idle);
    w.u32(s.magazine);
    w.u32(s.ammo);
    w.u32(s.reserve);
    w.u32(s.grenades);
    w.f32(s.speed_scale);
    w.u64(s.seed);
    w.bool(s.culling);
    w.bool(s.pvp);
    w.bool(s.friendly_fire);
    w.bool(s.respawn);
    w.bool(s.climb);
    w.bool(s.lean_move);
    w.bool(s.smoke_cloud);
    w.bool(s.corpse_settle);
    w.f32(s.death_fall_speed);
    w.bool(s.modern_handling);
    w.bool(s.corpse_clear);
    w.bool(s.cam3p);
    w.u8(match s.difficulty {
        Difficulty::Easy => 0,
        Difficulty::Medium => 1,
        Difficulty::Hard => 2,
    });
    for base in &s.bases {
        w.u8(base.len() as u8);
        for &p in base {
            w.v3(p);
        }
    }
    for u in &s.uniforms {
        w.string(u);
    }
    w.u8(s.base_pairs.len() as u8);
    for pair in &s.base_pairs {
        w.string(&pair.name);
        for base in &pair.bases {
            w.u8(base.len() as u8);
            for &p in base {
                w.v3(p);
            }
        }
    }
    w.opt_f32(s.doors_open);
    w.string(s.mission.as_deref().unwrap_or(""));
    w.u16(s.npcs.len() as u16);
    for n in &s.npcs {
        w.v3(n.pos);
        w.f32(n.floor);
        w.f32(n.yaw);
        w.v3(n.scale);
        w.f32(n.stagger);
        w.u16(n.actor.map_or(u16::MAX, |a| a));
    }
}

pub fn read_setup(r: &mut Reader) -> Result<Setup> {
    let (map, model, idle) = (r.string()?, r.string()?, r.string()?);
    let (magazine, ammo, reserve, grenades) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
    let speed_scale = r.f32()?;
    let seed = r.u64()?;
    let culling = r.bool()?;
    let (pvp, friendly_fire, respawn) = (r.bool()?, r.bool()?, r.bool()?);
    let (climb, lean_move, smoke_cloud) = (r.bool()?, r.bool()?, r.bool()?);
    let corpse_settle = r.bool()?;
    let death_fall_speed = r.f32()?;
    ensure!(death_fall_speed.is_finite() && death_fall_speed > 0.0, "a death fall speed of {death_fall_speed}");
    let modern_handling = r.bool()?;
    let corpse_clear = r.bool()?;
    let cam3p = r.bool()?;
    let difficulty = match r.u8()? {
        0 => Difficulty::Easy,
        1 => Difficulty::Medium,
        2 => Difficulty::Hard,
        d => bail!("no such difficulty as {d}"),
    };
    let base = |r: &mut Reader| (0..r.u8()?).map(|_| r.v3()).collect::<Result<Vec<_>>>();
    let bases = [base(r)?, base(r)?];
    let uniforms = [r.string()?, r.string()?];
    let base_pairs = (0..r.u8()?).map(|_| Ok(BasePairSetup { name: r.string()?, bases: [base(r)?, base(r)?] })).collect::<Result<Vec<_>>>()?;
    let doors_open = r.opt_f32()?;
    let mission = Some(r.string()?).filter(|m| !m.is_empty());
    let n = r.u16()? as usize;
    let mut npcs = Vec::with_capacity(n.min(1024));
    for _ in 0..n {
        let (pos, floor, yaw, scale, stagger) = (r.v3()?, r.f32()?, r.f32()?, r.v3()?, r.f32()?);
        let actor = r.u16()?;
        npcs.push(NpcSetup { pos, floor, yaw, scale, stagger, actor: (actor != u16::MAX).then_some(actor) });
    }
    Ok(Setup { seats: Vec::new(), map, model, idle, magazine, ammo, reserve, grenades, speed_scale, seed, culling, pvp, friendly_fire, respawn, climb, lean_move, smoke_cloud, doors_stop_blasts: false, footsteps_heard: true, elite_balance: None, leaf_concealment: false, body_clearance: false, fluid_doors: false, cam3p, corpse_settle, death_fall_speed, modern_handling, corpse_clear, difficulty, bases, uniforms, base_pairs, doors_open, mission, npcs })
}

/// What each side wears unless the server says otherwise: "Blue Medium" and "Desert 1 Medium",
/// as ladder play had it
pub const UNIFORMS: [&str; 2] = ["data/character/team_hrt/blue_M_a.CRP", "data/character/team_camo/desert1_M_a.CRP"];

/// A side as a number: 0 for none, then Blue and Gold
pub fn side_code(side: Option<Side>) -> u8 {
    side.map_or(0, |s| 1 + s.index() as u8)
}

pub fn side_from(code: u8) -> Result<Option<Side>> {
    match code {
        0 => Ok(None),
        1 => Ok(Some(Side::Blue)),
        2 => Ok(Some(Side::Gold)),
        c => bail!("no such side as {c}"),
    }
}

fn header(w: &mut Writer, kind: u8) {
    w.u16(MAGIC);
    w.u8(PROTOCOL);
    w.u8(kind);
}

/// The kind of the message, and its protocol: the current one, or (read only when `old` allows it) any earlier one from the one
/// before the fire mode was sent on
fn check_header(r: &mut Reader, old: bool) -> Result<(u8, u8)> {
    ensure!(r.u16()? == MAGIC, "not one of ours");
    let protocol = r.u8()?;
    let earlier = old && (PROTOCOL_BEFORE_FIRE_MODE..PROTOCOL).contains(&protocol);
    ensure!(protocol == PROTOCOL || earlier, "protocol {protocol}, not {PROTOCOL}");
    Ok((r.u8()?, protocol))
}

impl ToServer {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        match self {
            ToServer::Connect { token, build, side, key, name, with } => {
                header(&mut w, 0);
                w.u32(*token);
                w.string(build);
                w.u8(side_code(*side));
                w.u64(*key);
                w.string(name);
                w.u32(with.party);
                w.u8(with.place);
            }
            ToServer::Input { token, ack_snapshot, first_seq, view, round, slot, inputs } => {
                header(&mut w, 1);
                w.u32(*token);
                w.u32(*ack_snapshot);
                w.u32(*first_seq);
                w.u32(*view);
                w.u16(*round);
                w.u8(*slot);
                w.u8(inputs.len() as u8);
                let mut before = Before::default();
                for i in inputs {
                    w.input(i, &mut before);
                }
            }
            ToServer::Leave { token } => {
                header(&mut w, 2);
                w.u32(*token);
            }
            ToServer::Lobby { token, seq, generation, command } => {
                header(&mut w, 3);
                w.u32(*token);
                w.u32(*seq);
                w.u32(*generation);
                match command {
                    LobbyCommand::Side(s) => { w.u8(0); w.u8(side_code(Some(*s))); }
                    LobbyCommand::Ready(on) => { w.u8(1); w.bool(*on); }
                    LobbyCommand::Start => w.u8(2),
                    LobbyCommand::Stop => w.u8(3),
                    LobbyCommand::TimeLimit(t) => { w.u8(4); w.u16(t.unwrap_or(0)); }
                    LobbyCommand::FriendlyFire(on) => { w.u8(5); w.bool(*on); }
                    LobbyCommand::BasePair(i) => { w.u8(6); w.u8(*i); }
                    LobbyCommand::Say(text) => { w.u8(7); w.string(text); }
                    LobbyCommand::Continue => w.u8(8),
                    LobbyCommand::ToLobby => w.u8(9),
                    LobbyCommand::Pause => w.u8(10),
                    LobbyCommand::Resume => w.u8(11),
                    LobbyCommand::PadLost => w.u8(12),
                    LobbyCommand::PadBack => w.u8(13),
                    LobbyCommand::Again => w.u8(14),
                    LobbyCommand::EndHunt => w.u8(15),
                    LobbyCommand::Order(order, aim, tap) => {
                        w.u8(16);
                        w.string(order.name());
                        w.opt_f32(aim.map(|a| a.0));
                        w.opt_f32(aim.map(|a| a.1));
                        w.u8(match tap {
                            None => 0,
                            Some(crate::gesture::TapKind::Single) => 1,
                            Some(crate::gesture::TapKind::Double) => 2,
                        });
                    }
                }
            }
        }
        w.0
    }

    pub fn decode(bytes: &[u8]) -> Result<ToServer> {
        Self::decode_old(bytes, false)
    }

    /// `decode`, which with `old` also reads a packet of the protocol before the fire mode was sent, as a client tape of format 9
    /// or 10 holds in its saved lobby calls. A live server reads only its own protocol.
    pub fn decode_old(bytes: &[u8], old: bool) -> Result<ToServer> {
        let mut r = Reader::new(bytes);
        let (kind, protocol) = check_header(&mut r, old)?;
        let msg = match kind {
            0 => {
                let (token, build, side, key, name) = (r.u32()?, r.string()?, side_from(r.u8()?)?, r.u64()?, r.string()?);
                let with = if protocol > PROTOCOL_BEFORE_PARTIES { PartyPlace { party: r.u32()?, place: r.u8()? } } else { PartyPlace::alone(token) };
                ToServer::Connect { token, build, side, key, name, with }
            }
            1 => {
                let (token, ack_snapshot, first_seq, view, round) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u16()?);
                let slot = if protocol > PROTOCOL_BEFORE_NEXT_MAN { r.u8()? } else { 0 };
                let n = r.u8()? as usize;
                ensure!(n <= 32, "too many inputs");
                let mut before = Before::default();
                let mut inputs = Vec::with_capacity(n);
                for _ in 0..n {
                    inputs.push(r.input(&mut before)?);
                }
                ToServer::Input { token, ack_snapshot, first_seq, view, round, slot, inputs }
            }
            2 => ToServer::Leave { token: r.u32()? },
            3 => {
                let (token, seq, generation) = (r.u32()?, r.u32()?, r.u32()?);
                let command = match r.u8()? {
                    0 => LobbyCommand::Side(side_from(r.u8()?)?.ok_or_else(|| anyhow::anyhow!("no side to change to"))?),
                    1 => LobbyCommand::Ready(r.bool()?),
                    2 => LobbyCommand::Start,
                    3 => LobbyCommand::Stop,
                    4 => LobbyCommand::TimeLimit(Some(r.u16()?).filter(|&t| t != 0)),
                    5 => LobbyCommand::FriendlyFire(r.bool()?),
                    6 => LobbyCommand::BasePair(r.u8()?),
                    7 => LobbyCommand::Say(r.string()?),
                    8 => LobbyCommand::Continue,
                    9 => LobbyCommand::ToLobby,
                    10 => LobbyCommand::Pause,
                    11 => LobbyCommand::Resume,
                    12 => LobbyCommand::PadLost,
                    13 => LobbyCommand::PadBack,
                    14 => LobbyCommand::Again,
                    15 => LobbyCommand::EndHunt,
                    16 => {
                        let name = r.string()?;
                        let order = crate::sim::squad::Command::from_name(&name).ok_or_else(|| anyhow::anyhow!("no such order as {name:?}"))?;
                        let aim = r.opt_f32()?.zip(r.opt_f32()?);
                        ensure!(aim.is_none_or(|a| a.0.is_finite() && a.1.is_finite()), "an order that looks nowhere");
                        let tap = match r.u8()? {
                            0 => None,
                            1 => Some(crate::gesture::TapKind::Single),
                            2 => Some(crate::gesture::TapKind::Double),
                            t => bail!("no such tap as {t}"),
                        };
                        LobbyCommand::Order(order, aim, tap)
                    }
                    c => bail!("no such lobby command as {c}"),
                };
                ToServer::Lobby { token, seq, generation, command }
            }
            k => bail!("no such message as {k}"),
        };
        ensure!(r.left() == 0, "{} bytes left over", r.left());
        Ok(msg)
    }
}

impl ToClient {
    /// The message as bytes. A snapshot leaves out the events that do not fit in a datagram, or
    /// for one too big for a datagram, in the last of its parts; `sent_events` says how many
    /// were put in.
    pub fn encode(&self) -> (Vec<u8>, usize) {
        self.encode_against(None)
    }

    /// The same, but a snapshot is sent as what has changed since `base`, a snapshot that the
    /// receiver is known to have. Only a receiver that has `base` can make sense of it.
    pub fn encode_against(&self, base: Option<&Snapshot>) -> (Vec<u8>, usize) {
        self.encode_in(base, PROTOCOL)
    }

    /// A message of a tape made now as it was sent in the last protocol before this one, with the snapshots before it (`known`)
    #[cfg(test)]
    pub fn as_before_rounds(packet: &[u8], known: &mut std::collections::HashMap<u32, Snapshot>) -> Vec<u8> {
        let message = Self::decode_with(packet, &|t| known.get(&t)).unwrap();
        let base = match message {
            ToClient::Snapshot(_) => u32::from_le_bytes(packet[4..8].try_into().unwrap()).checked_sub(1),
            _ => None,
        };
        let mut old = message.encode_in(base.map(|t| &known[&t]), PROTOCOL_BEFORE_ROUNDS).0;
        old[2] = PROTOCOL_BEFORE_ROUNDS;
        if let ToClient::Snapshot(s) = message {
            known.insert(s.tick, s);
        }
        old
    }

    fn encode_in(&self, base: Option<&Snapshot>, protocol: u8) -> (Vec<u8>, usize) {
        let mut w = Writer::new();
        let mut sent = 0;
        match self {
            ToClient::Accept { token, slot, tick, setup, mods } => {
                header(&mut w, 0);
                w.u32(*token);
                w.u8(*slot);
                w.u32(*tick);
                write_setup(&mut w, setup);
                if protocol > PROTOCOL_BEFORE_ROUNDS {
                    w.bool(setup.doors_stop_blasts);
                }
                if protocol > PROTOCOL_BEFORE_DOOR_HAND {
                    w.bool(setup.fluid_doors);
                }
                if protocol > PROTOCOL_BEFORE_MODS {
                    w.u8(mods.len().min(u8::MAX as usize) as u8);
                    for m in mods.iter().take(u8::MAX as usize) {
                        w.string(m);
                    }
                }
                if protocol > PROTOCOL_BEFORE_PARTIES {
                    crate::net::seats::write_seats(&mut w, &setup.seats);
                }
            }
            ToClient::Refuse { token, reason } => {
                header(&mut w, 1);
                w.u32(*token);
                w.string(reason);
            }
            ToClient::Snapshot(s) => {
                header(&mut w, 2);
                // Which snapshot the rest is the difference from: one more than its tick, or 0 for none
                w.u32(base.map_or(0, |b| b.tick + 1));
                write_state(&mut w, s, base, protocol);
                // Events go in as long as they fit
                let room = if w.0.len() < MAX_PACKET { MAX_PACKET } else { (w.0.len() + 1).div_ceil(PART) * PART };
                let mut body = Writer::new();
                // How many are written: one not sent is not among them
                let mut kept = 0usize;
                // Each event's number is sent as the step from the one before it
                let mut last = 0u32;
                let steps = protocol > PROTOCOL_BEFORE_GESTURES;
                for (id, e) in &s.events {
                    let mut one = Writer::new();
                    if !write_event_of(&mut one, e, protocol) {
                        // Not sent, but counted as handled so that it is not tried again
                        sent += 1;
                        continue;
                    }
                    let mut number = Writer::new();
                    if steps {
                        number.varint(id.wrapping_sub(last));
                    } else {
                        number.u32(*id);
                    }
                    if w.0.len() + 1 + body.0.len() + number.0.len() + one.0.len() > room {
                        break;
                    }
                    last = *id;
                    body.0.extend_from_slice(&number.0);
                    body.0.extend_from_slice(&one.0);
                    sent += 1;
                    kept += 1;
                }
                w.u8(kept as u8);
                w.0.extend_from_slice(&body.0);
            }
            ToClient::Goodbye { token, reason } => {
                header(&mut w, 3);
                w.u32(*token);
                w.string(reason);
            }
            ToClient::Part { tick, index, count, bytes } => {
                header(&mut w, 4);
                w.u32(*tick);
                w.u8(*index);
                w.u8(*count);
                w.0.extend_from_slice(bytes);
            }
        }
        (w.0, sent)
    }

    pub fn decode(bytes: &[u8]) -> Result<ToClient> {
        Self::decode_with(bytes, &|_| None)
    }

    /// Decode, with `earlier` to find the snapshots that a snapshot may be the difference from
    pub fn decode_with<'a>(bytes: &[u8], earlier: &dyn Fn(u32) -> Option<&'a Snapshot>) -> Result<ToClient> {
        Self::decode_old_with(bytes, earlier, false)
    }

    /// `decode_with`, which with `old` also reads the messages of the protocol before the fire mode was sent (those of a client tape
    /// of format 9 or 10), their players with no mode
    pub fn decode_old_with<'a>(bytes: &[u8], earlier: &dyn Fn(u32) -> Option<&'a Snapshot>, old: bool) -> Result<ToClient> {
        let mut r = Reader::new(bytes);
        let (kind, protocol) = check_header(&mut r, old)?;
        let msg = match kind {
            0 => {
                let (token, slot, tick, setup) = (r.u32()?, r.u8()?, r.u32()?, read_setup(&mut r)?);
                ensure!((slot as usize) < MAX_PLAYERS, "there is no slot {slot}");
                let doors_stop_blasts = protocol > PROTOCOL_BEFORE_ROUNDS && r.bool()?;
                let fluid_doors = protocol > PROTOCOL_BEFORE_DOOR_HAND && r.bool()?;
                let mods = if protocol > PROTOCOL_BEFORE_MODS { (0..r.u8()?).map(|_| r.string()).collect::<Result<Vec<_>>>()? } else { Vec::new() };
                let seats = if protocol > PROTOCOL_BEFORE_PARTIES { crate::net::seats::read_seats(&mut r)? } else { Vec::new() };
                ToClient::Accept { token, slot, tick, setup: Setup { seats, doors_stop_blasts, fluid_doors, ..setup }, mods }
            }
            1 => ToClient::Refuse { token: r.u32()?, reason: r.string()? },
            2 => {
                let base = match r.u32()? {
                    0 => None,
                    t => Some(earlier(t - 1).ok_or_else(|| anyhow::anyhow!("a difference from snapshot {}, which is not here", t - 1))?),
                };
                let mut snap = read_state(&mut r, base, protocol)?;
                let n = r.u8()? as usize;
                let mut last = 0u32;
                let events = (0..n).map(|_| {
                    last = if protocol <= PROTOCOL_BEFORE_GESTURES {
                        r.u32()?
                    } else if last == 0 {
                        // The first is the number itself; none gets near half of them all
                        let first = r.varint()?;
                        ensure!(first <= i32::MAX as u32, "an event numbered {first}");
                        first
                    } else {
                        stepped(last, r.varint()?)?
                    };
                    Ok((last, read_event_of(&mut r, protocol)?))
                }).collect::<Result<Vec<_>>>()?;
                snap.events = events;
                ToClient::Snapshot(snap)
            }
            3 => ToClient::Goodbye { token: r.u32()?, reason: r.string()? },
            4 => {
                let (tick, index, count) = (r.u32()?, r.u8()?, r.u8()?);
                ToClient::Part { tick, index, count, bytes: r.rest().to_vec() }
            }
            k => bail!("no such message as {k}"),
        };
        ensure!(r.left() == 0, "{} bytes left over", r.left());
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Setup {
        Setup {
            seats: Vec::new(),
            map: "data/map/rm11/rm11.map".to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(),
            idle: "up_none_cyc".to_string(), magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0,
            seed: 0x5eed, culling: true, pvp: true, friendly_fire: false, respawn: false, climb: true, lean_move: false, smoke_cloud: true, doors_stop_blasts: true, footsteps_heard: true, elite_balance: None, leaf_concealment: false, body_clearance: false, fluid_doors: false, cam3p: true,
            corpse_settle: true, death_fall_speed: 1.5, modern_handling: true, corpse_clear: true, difficulty: Difficulty::Hard,
            bases: [vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]], vec![[7.0, 8.0, 9.0]]], uniforms: UNIFORMS.map(String::from), base_pairs: vec![
                BasePairSetup { name: "ZONE_CSL_GROUP_1_DESC".to_string(), bases: [vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]], vec![[7.0, 8.0, 9.0]]] },
                BasePairSetup { name: "ZONE_CSL_GROUP_2_DESC".to_string(), bases: [vec![[-1.0, 2.0, 3.0]], vec![[7.0, -8.0, 9.0], [0.5; 3]]] },
            ], doors_open: Some(0.0), mission: Some("data/mission/RM11Med.mdf".to_string()),
            npcs: (0..8).map(|i| NpcSetup {
                pos: [i as f32 * 110.0, 0.0, 12.0], floor: 0.0, yaw: 90.0 + i as f32, scale: [1.0, 1.0, 1.0],
                stagger: i as f32 * 0.73, actor: (i % 3 != 0).then_some(i as u16),
            }).collect(),
        }
    }

    fn player(slot: u8) -> PlayerSnap {
        PlayerSnap {
            hands: None, climb: Climb::default(),
            slot, joined: 300 + slot as u32, side: Some(Side::Gold), pos: [1.0, 2.0, 3.0], vel_y: -4.0, on_ground: true, crouched: true, look: (123, 65000), controlled: true,
            ammo: 12, reserve: 400, reload_until: Some(3.5), reload_for: crate::sim::RELOAD_SECONDS, spare_mags: None, flash_until: 1.25, gun_trigger: true, kills: 3, deaths: 1, hp: 62.5, wounds: 4, leg_wounds: 2,
            respawn_at: Some(20.0),
            hit: Some(("thiu_la", 14.25)),
            equipped_grenade: true, grenades_left: 2, charge_from: None,
            throw: Some(Throw { start: 1.0, charge: 0.5, thrown: false, motion: 0, length: crate::sim::THROW_SECONDS }),
            message: Some(("KILLED".to_string(), 9.0)), target_hp: Some(33.0),
            peek: Some(Peek { right: true, crouched: false, frame: 12.5, returning: true }),
            peek_state: Default::default(),
            spread: 8 | 32, aim: Some(Aim { angle: 0.0, from: AIM_WIDEST, to: 0.0, since: 0.25, growth: 1.25, pace: Pace::Run, crouched: true, started: true, look: 0, pitch: 0, turn: 0.0, hand: false, moved: 0.0 }),
            ready: true,
            name: format!("[RAINBOW] Jöhn {slot}"),
            continued: true,
            fire: 3,
            zone: 5,
            held: Held::Grenade,
            ladder: None,
            ladder_let_go: false,
            ladder_draw: None,
        }
    }

    /// A round's results with a row who left and a killer, up to `rows` long
    fn results(rows: usize) -> RoundResults {
        RoundResults {
            number: 7, outcome: Outcome::Won(Side::Gold), winner: None, played: 116,
            rows: (0..rows).map(|i| ResultRow {
                slot: i as u8, joined: 1000 + i as u32, name: format!("Pie4Foo of Pie's Tác{i:03}"), side: Some(if i % 2 == 0 { Side::Blue } else { Side::Gold }),
                left: i == 2, end: if i % 3 == 0 { Ending::Killed } else { Ending::Alive },
                stats: RoundStats { kills: i as u32, fired: 1000 + i as u32, hits: 300, taken: 7 }, killed_by: (i % 3 == 0).then_some(((i + 1) % rows) as u8),
            }).collect(),
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            devices: None,
            team: None,
            tick: 900, time: 15.0, ack_seq: 777, lobby_ack: 12, me: Some(3), culling: true,
            players: vec![player(0), PlayerSnap { message: None, target_hp: None, ..player(3) }],
            npcs: vec![
                NpcSnap { pos: [1.0, 0.0, 2.0], yaw: 33.75, hp: 100.0, state: NpcState::Idle, aiming: true, walking: true, gait: crate::sim::characters::Gait::Run, legs: None, stance: Some(crate::mission::Stance::Stand), climb: None, ladder: None, inactive: false, gave_up: false, zone: 0, gesture: None, reload: None },
                NpcSnap { pos: [2.0, 0.0, 2.0], yaw: 61.875, hp: 40.0, state: NpcState::Reacting { motion: "thwu_bf", start: 14.5 }, aiming: true, walking: false, gait: crate::sim::characters::Gait::Walk, legs: None, stance: Some(crate::mission::Stance::SitInChair), climb: None, ladder: None, inactive: false, gave_up: false, zone: 0, gesture: None, reload: None },
                NpcSnap { pos: [3.0, 0.0, 2.0], yaw: 90.0, hp: 0.0, state: NpcState::Dead { motion: "hw_bk_up2", start: 12.0 }, aiming: false, walking: false, gait: crate::sim::characters::Gait::Walk, legs: None, stance: None, climb: None, ladder: None, inactive: false, gave_up: false, zone: 5, gesture: None, reload: None },
            ],
            thrown: vec![ThrownSnap { owner: 1, pos: [5.0; 3], spin: 40.0, kind: 2, round: None, id: 11 }, ThrownSnap { owner: 2, pos: [6.0; 3], spin: 4.0, kind: ROUND, round: Some(RoundSnap { model: "round.qob".to_string(), yaw: 90.0 }), id: 12 }],
            canisters: vec![CanisterSnap { seed: 77, pos: [4.0; 3], born: 9.5 }],
            doors: vec![(0.0, false, None, false), (0.5, true, None, false), (1.0, true, Some(1.0), false)],
            debris: vec![DoorThrow { door: 1, open: 0.5, from: [1.0; 3], damage: 90, seed: 4, count: 5, at: 14.0 }],
            broken: vec![(3, 10.5), (200, 11.0)],
            objects: Vec::new(),
            falls: Vec::new(),
            cars: vec![CarSnap { at: [1.0, 2.0, 3.0], yaw: 0.5, up: [0.0, 1.0, 0.0], speed: 40.0, wheel: 2.0, state: 3, waiting: true, seats: vec![Some(4), None], broken: vec![false, true], engine_dead: true, destroyed: false, horn: true, burst: vec![true, false] }],
            round: RoundState { phase: Phase::Results, number: 7, ends: Some(20.0), wins: [3, 2], last: Some(Outcome::Won(Side::Gold)), paused: Some(Pause::PadLost(3)) },
            session: Session { generation: 9, host: Some(3), time_limit: Some(240), friendly_fire: true, base_pair: 2, auto_countdown: true },
            results: Some(results(4)),
            events: vec![
                (10, Event::Sound { name: "C_GRFRAG.WAV".to_string(), at: Some([1.0, 2.0, 3.0]), gain: 1.0, by: None }),
                (11, Event::Shot { player: 2, start: [0.0; 3], end: [9.0, 8.0, 7.0], hit_character: true, burst: 2 }),
                (12, Event::BulletHit { point: [1.0; 3], normal: [0.0, 1.0, 0.0], dir: [0.0, -1.0, 0.0], surface: Surface::Metal, material: "x.bmp".to_string(), dist: 55.0, seed: 99, pane: true }),
                (13, Event::Glass { pane: 4, at: [1.0; 3], dir: [0.0, 0.0, 1.0], seed: 5, by: crate::glass::Strike::Blast, damage: 700 }),
                (14, Event::ManHit { player: 2, from: [1.0, 2.0, 3.0] }),
                (15, Event::Crack { pane: 2, at: [3.0; 3], dir: [1.0, 0.0, 0.0], by: crate::glass::Strike::Thrown }),
                (16, Event::Blast { point: [1.0; 3], normal: [0.0, 1.0, 0.0], surface: Surface::Glass, on_surface: false, seed: 6, kind: BlastKind::Breach, scale: 1.0 }),
                (17, Event::PlayerBlast { player: 1, shake: 0.5, veil: 0.25 }),
                (18, Event::Kill { killer: Some(0), victim: 1, cause: Cause::HeadShot, killer_joined: 5, victim_joined: 9, killer_name: "7ony".to_string(), victim_name: "Raithat".to_string() }),
                (19, Event::Kill { killer: None, victim: 1, cause: Cause::Grenade, killer_joined: 0, victim_joined: 9, killer_name: String::new(), victim_name: "Raithat".to_string() }),
                (20, Event::Kill { killer: None, victim: 0, cause: Cause::Terrorist, killer_joined: 0, victim_joined: 4, killer_name: String::new(), victim_name: "Villico".to_string() }),
                (21, Event::CharacterShot { npc: 300, start: [1.0; 3], end: [2.0; 3] }),
                (22, Event::Chat { player: 5, name: "BobbyBoyGaming".to_string(), text: "on my way".to_string(), dead: true }),
                (23, Event::Radio { to: 3, said: Said { line: Line::GoCode(2), speaker: 5, roll: 77, then: Some(Line::Kind(9)), due: 0.0, idle: true }, sex: Sex::Female, pitch: Some(980.0) }),
            ],
        }
    }

    #[test]
    fn every_message_survives_the_trip() {
        let messages = [
            ToServer::Connect { token: 42, build: "abc1234".to_string(), side: Some(Side::Gold), key: 0x0123_4567_89ab_cdef, name: "[RAINBOW] JOHN DOE".to_string(), with: PartyPlace { party: 7, place: 3 } },
            ToServer::Input { token: 42, ack_snapshot: 897, first_seq: 5000, view: 14400, round: 3, slot: 0, inputs: (0..5).map(|i| {
                let mut x = Input { forward: i % 2 == 0, fire: i > 2, run: true, ..Input::default() };
                x.set_look(i as f32 * 10.0, -5.0);
                x
            }).collect() },
            ToServer::Leave { token: 42 },
        ];
        let commands = [
            LobbyCommand::Side(Side::Blue), LobbyCommand::Side(Side::Gold), LobbyCommand::Ready(true), LobbyCommand::Ready(false), LobbyCommand::Start, LobbyCommand::Stop,
            LobbyCommand::Pause, LobbyCommand::Resume, LobbyCommand::PadLost, LobbyCommand::PadBack, LobbyCommand::Again, LobbyCommand::EndHunt,
            LobbyCommand::Order(crate::sim::squad::Command::GoCode(2), None, None), LobbyCommand::Order(crate::sim::squad::Command::Smart, Some((90.5, -3.0)), Some(crate::gesture::TapKind::Double)),
            LobbyCommand::TimeLimit(Some(300)), LobbyCommand::TimeLimit(None), LobbyCommand::FriendlyFire(false), LobbyCommand::BasePair(4),
            LobbyCommand::Say("gg, één more".to_string()),
        ];
        let lobby = commands.into_iter().enumerate().map(|(i, command)| ToServer::Lobby { token: 42, seq: i as u32 + 1, generation: u32::MAX - i as u32, command });
        for m in messages.into_iter().chain(lobby) {
            assert_eq!(ToServer::decode(&m.encode()).unwrap(), m);
        }
        let mut snap = snapshot();
        let (bytes, sent) = ToClient::Snapshot(snap.clone()).encode();
        assert_eq!(sent, 14);
        assert_eq!(ToClient::decode(&bytes).unwrap(), ToClient::Snapshot(snap.clone()));
        // The server's own log is not sent, and does not count against what was not
        snap.events.insert(1, (99, Event::Log("t=1.00 door opening".to_string())));
        let (bytes, sent) = ToClient::Snapshot(snap.clone()).encode();
        assert_eq!(sent, 15);
        snap.events.remove(1);
        assert_eq!(ToClient::decode(&bytes).unwrap(), ToClient::Snapshot(snap));
        for m in [
            ToClient::Accept { token: 42, slot: 2, tick: 1234, setup: setup(), mods: Vec::new() },
            ToClient::Refuse { token: 42, reason: "the game is full".to_string() },
            ToClient::Goodbye { token: 42, reason: "the host left".to_string() },
        ] {
            let (bytes, _) = m.encode();
            assert_eq!(ToClient::decode(&bytes).unwrap(), m);
        }
    }

    #[test]
    fn a_snapshot_with_too_many_events_sends_what_fits_and_says_how_many() {
        let mut snap = snapshot();
        snap.events = (0..200).map(|i| (i, Event::Sound { name: "English/re_wnd1.wav".to_string(), at: Some([1.0; 3]), gain: 1.0, by: None })).collect();
        let (bytes, sent) = ToClient::Snapshot(snap).encode();
        assert!(bytes.len() <= MAX_PACKET);
        assert!(sent > 10 && sent < 200, "{sent} events sent");
        let ToClient::Snapshot(back) = ToClient::decode(&bytes).unwrap() else { panic!() };
        assert_eq!(back.events.len(), sent);
        assert_eq!(back.events.last().unwrap().0 as usize, sent - 1);
    }

    #[test]
    fn nonsense_is_refused_not_trusted() {
        assert!(ToServer::decode(b"").is_err());
        assert!(ToServer::decode(b"GET / HTTP/1.1\r\n").is_err());
        assert!(ToClient::decode(&[0x52, 0x52, PROTOCOL + 1, 0]).is_err());
        let (good, _) = ToClient::Snapshot(snapshot()).encode();
        for cut in [3, 10, good.len() / 2, good.len() - 1] {
            assert!(ToClient::decode(&good[..cut]).is_err(), "cut at {cut}");
        }
        let mut longer = good.clone();
        longer.push(7);
        assert!(ToClient::decode(&longer).is_err());
        // Whatever the bytes, decoding never panics
        let mut junk = good;
        for i in 0..junk.len() {
            let saved = junk[i];
            junk[i] = junk[i].wrapping_add(0x55);
            let _ = ToClient::decode(&junk);
            junk[i] = saved;
        }
    }

    /// A slot the game has not got, or one given twice, is a bad message: `Snapshot::apply` cannot stand a man in it
    #[test]
    fn a_slot_out_of_range_or_given_twice_is_refused() {
        let base = snapshot();
        for players in [vec![player(MOST_MEN as u8)], vec![player(200)], vec![player(3), player(3)]] {
            let mut next = base.clone();
            next.players = players;
            let what: Vec<u8> = next.players.iter().map(|p| p.slot).collect();
            assert!(ToClient::decode(&ToClient::Snapshot(next.clone()).encode().0).is_err(), "whole: {what:?}");
            let (bytes, _) = ToClient::Snapshot(next).encode_against(Some(&base));
            assert!(ToClient::decode_with(&bytes, &|t| (t == base.tick).then_some(&base)).is_err(), "as a difference: {what:?}");
        }
        for slot in [MAX_PLAYERS as u8, 255] {
            let (bytes, _) = ToClient::Accept { token: 42, slot, tick: 1, setup: setup(), mods: Vec::new() }.encode();
            assert!(ToClient::decode(&bytes).is_err(), "accepted into slot {slot}");
        }
    }

    // A player who went on as another man may pause the game as any man there is room for
    #[test]
    fn a_pause_is_told_by_every_man_a_player_can_be() {
        for man in 0..=MOST_MEN as u8 {
            for paused in [Pause::Menu(man), Pause::PadLost(man)] {
                let mut w = Writer::new();
                write_round(&mut w, &RoundState { paused: Some(paused), ..RoundState::default() }, PROTOCOL);
                let read = read_round(&mut Reader::new(&w.0), PROTOCOL).ok().map(|r| r.paused);
                assert_eq!(read, (man < MOST_MEN as u8).then_some(Some(paused)), "{paused:?}");
            }
        }
    }

    /// A door opened to no number would reach the renderer and the collision world
    #[test]
    fn a_door_open_by_no_number_is_refused() {
        for open in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut snap = snapshot();
            snap.doors[0].0 = open;
            assert!(ToClient::decode(&ToClient::Snapshot(snap).encode().0).is_err(), "a door {open} open");
        }
    }

    /// A fan is among the doors, and how far it is open is its angle: a client that refused it there got no news of the
    /// whole game until it had come round again
    #[test]
    fn a_snapshot_is_read_wherever_a_fan_has_turned_to() {
        for open in [0.5, 1.0122908, 6.28, -9.0] {
            let mut snap = snapshot();
            snap.doors[0].0 = open;
            let ToClient::Snapshot(got) = ToClient::decode(&ToClient::Snapshot(snap).encode().0).unwrap() else { panic!() };
            assert_eq!(got.doors[0].0, open);
        }
    }

    /// The fan goes where the server has it, and a door never past its ends
    #[test]
    fn a_client_turns_a_fan_and_stops_a_door_at_its_ends() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        for motion in [crate::door::Motion::Loop { axis: [0.0, 1.0, 0.0] }, crate::door::Motion::Swing { angle: 1.5 }] {
            sim.doors.push(crate::door::Door {
                name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0, 0.0, -200.0],
                axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], motion,
                seconds: 0.5, open_sound: "none".into(), close_sound: "none".into(), portal: None, rooms: vec![], center_local: [0.0, 100.0, 50.0], thin_axis: 0,
                ray_body: crate::door::RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
                leaf: Default::default(),
            });
            sim.door_states.push(crate::door::DoorState::default());
        }
        sim.add_player([0.0, 0.0, -350.0]);
        for (told, fan, door) in [(4.5, 4.5, 1.0), (-3.0, -3.0, 0.0), (0.25, 0.25, 0.25)] {
            let mut snap = Snapshot::capture(&sim, 1, 0, 0);
            snap.doors.iter_mut().for_each(|d| d.0 = told);
            snap.apply(&mut sim, 0);
            assert_eq!([sim.door_states[0].open, sim.door_states[1].open], [fan, door], "told {told}");
        }
    }

    /// Another player as the receiver is sent them: without what only their own screen shows
    fn other(slot: u8) -> PlayerSnap {
        PlayerSnap { vel_y: 0.0, ammo: 0, reserve: 0, grenades_left: 0, charge_from: None, message: None, target_hp: None, aim: None, spread: 0, ..player(slot) }
    }

    // A joined client's characters wait as its rules have them
    #[test]
    fn an_applied_snapshot_gives_the_characters_the_pose_of_the_rules() {
        for rule in [true, false] {
            let mut sim = crate::sim::tests::demo();
            sim.stock_ai_rest = rule;
            sim.npcs.push(crate::sim::characters::Npc::default());
            snapshot().apply(&mut sim, 0);
            assert_eq!(sim.npcs[0].stock_pose, rule);
        }
    }

    /// A snapshot of a full game: every player, and `npcs` characters
    fn crowded(npcs: usize) -> Snapshot {
        let mut snap = snapshot();
        snap.results = None;
        snap.players = (0..MAX_PLAYERS as u8).map(|i| if i == 0 { player(0) } else { other(i) }).collect();
        snap.npcs = (0..npcs).map(|i| NpcSnap { pos: [i as f32; 3], yaw: 45.0, hp: 1.0, state: NpcState::Reacting { motion: "thwu_bb", start: 1.0 }, aiming: true, walking: true, gait: crate::sim::characters::Gait::Creep, legs: None, stance: Some(crate::mission::Stance::Slouch), climb: None, ladder: None, inactive: false, gave_up: false, zone: 0, gesture: None, reload: None }).collect();
        snap
    }

    #[test]
    fn a_full_game_on_the_move_fits_in_a_datagram() {
        let mut base = crowded(16);
        base.events.clear();
        // Everyone moves, looks round and fires, and every character moves
        let mut next = base.clone();
        next.tick += 2;
        for p in next.players.iter_mut() {
            p.pos[0] += 3.0;
            p.look.0 += 50;
            p.gun_trigger = !p.gun_trigger;
            p.flash_until += 0.1;
        }
        for n in next.npcs.iter_mut() {
            n.pos[2] += 2.0;
            n.yaw += 4.0;
        }
        let (bytes, _) = ToClient::Snapshot(next).encode_against(Some(&base));
        // With room left for a busy tick's events
        assert!(bytes.len() < MAX_PACKET - 300, "{} bytes before any events", bytes.len());
    }

    fn packed_hit(normal: V3, dir: V3) -> Event {
        Event::BulletHit { point: [30604.25, -12.5, 33994.0], normal, dir, surface: Surface::Wood, material: "a_wall.bmp".to_string(), dist: 812.4, seed: u64::MAX - 7, pane: true }
    }

    #[test]
    fn a_bullets_hit_on_the_level_is_sent_smaller_and_a_54_tape_reads_as_before() {
        let (normal, dir) = ([0.0, -1.0, 0.0], [-0.852, -0.063, 0.520]);
        let hit = packed_hit(normal, dir);
        let (mut now, mut before) = (Writer::new(), Writer::new());
        assert!(write_event(&mut now, &hit));
        assert!(write_event_of(&mut before, &hit, PROTOCOL_BEFORE_GESTURES));
        assert_eq!(before.0.len() - now.0.len(), 18);
        assert_eq!(read_event_of(&mut Reader::new(&before.0), PROTOCOL_BEFORE_GESTURES).unwrap(), hit);
        let Event::BulletHit { point, normal: n, dir: d, surface, material, dist, seed, pane } = read_event(&mut Reader::new(&now.0)).unwrap() else { panic!("a hit") };
        assert_eq!((point, surface, material.as_str(), dist, seed, pane), ([30604.25, -12.5, 33994.0], Surface::Wood, "a_wall.bmp", 812.0, u64::MAX - 7, true));
        // A floor's, a ceiling's and a wall's normal come out exact, any other direction within a hundredth of a degree
        assert_eq!(n, normal);
        assert!(d.iter().zip(dir).all(|(a, b)| (a - b).abs() < 2e-4), "{d:?}");
        for axis in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            let mut w = Writer::new();
            write_event(&mut w, &packed_hit(axis, axis));
            let Event::BulletHit { normal, dir, .. } = read_event(&mut Reader::new(&w.0)).unwrap() else { panic!("a hit") };
            assert_eq!((normal, dir), (axis, axis));
        }
    }

    #[test]
    fn a_snapshots_ticks_and_event_numbers_are_sent_as_steps() {
        let mut base = snapshot();
        base.events.clear();
        let mut next = base.clone();
        (next.tick, next.ack_seq) = (base.tick + 2, base.ack_seq + 2);
        next.events = (70_000..70_020).map(|id| (id, Event::PlayerFlash { player: 1, seconds: 1.0, whiteout: 1.0, point: [0.0; 3] })).collect();
        let message = ToClient::Snapshot(next);
        let now = message.encode_in(Some(&base), PROTOCOL).0;
        let before = message.encode_in(Some(&base), PROTOCOL_BEFORE_GESTURES).0;
        // Three bytes for the tick, three for the input's number, three for each event after the first
        assert!(before.len() - now.len() >= 3 + 3 + 19 * 3, "{} then {}", before.len(), now.len());
        assert_eq!(ToClient::decode_with(&now, &|t| (t == base.tick).then_some(&base)).unwrap(), message);
        assert_eq!(ToClient::decode(&message.encode_in(None, PROTOCOL).0).unwrap(), message);
        let mut old = before;
        old[2] = PROTOCOL_BEFORE_GESTURES;
        assert_eq!(ToClient::decode_old_with(&old, &|t| (t == base.tick).then_some(&base), true).unwrap(), message);
    }

    #[test]
    fn a_step_that_leaps_or_wraps_is_refused_with_the_packet() {
        let flash = || Event::PlayerFlash { player: 1, seconds: 1.0, whiteout: 1.0, point: [0.0; 3] };
        let base = snapshot();
        let read = |s: Snapshot| ToClient::decode_with(&ToClient::Snapshot(s).encode_in(Some(&base), PROTOCOL).0, &|t| (t == base.tick).then_some(&base));
        let mut next = base.clone();
        (next.tick, next.ack_seq) = (base.tick + 2, base.ack_seq + 2);
        for ids in [vec![101, u32::MAX], vec![101, 1 << 30], vec![101, 5], vec![u32::MAX]] {
            let mut s = next.clone();
            s.events = ids.iter().map(|&id| (id, flash())).collect();
            assert!(read(s).is_err(), "events {ids:?}");
        }
        for (tick, ack_seq) in [(base.tick - 1, next.ack_seq), (next.tick, base.ack_seq - 1), (base.tick + (1 << 30), next.ack_seq), (next.tick, base.ack_seq + (1 << 30))] {
            let mut s = next.clone();
            (s.tick, s.ack_seq, s.events) = (tick, ack_seq, Vec::new());
            assert!(read(s).is_err(), "tick {tick} input {ack_seq}");
        }
        next.events = vec![(101, flash()), (160, flash())];
        assert!(read(next).is_ok());
    }

    #[test]
    fn a_characters_gesture_and_reload_are_sent_and_a_54_tape_has_neither() {
        let mut s = snapshot();
        (s.npcs[0].gesture, s.npcs[0].reload) = (Some(("tic_3", 13.75)), Some((128, false)));
        s.npcs[1].reload = Some((255, true));
        s.npcs[2].gesture = Some(("tar_u2", 0.5));
        let message = ToClient::Snapshot(s.clone());
        assert_eq!(ToClient::decode(&message.encode().0).unwrap(), message);
        let mut old = message.encode_in(None, PROTOCOL_BEFORE_GESTURES).0;
        old[2] = PROTOCOL_BEFORE_GESTURES;
        let ToClient::Snapshot(read) = ToClient::decode_old_with(&old, &|_| None, true).unwrap() else { panic!() };
        assert!(read.npcs.iter().all(|n| n.gesture.is_none() && n.reload.is_none()));
        assert_eq!(read.npcs.iter().map(|n| (n.yaw, n.hp)).collect::<Vec<_>>(), s.npcs.iter().map(|n| (n.yaw, n.hp)).collect::<Vec<_>>());
    }

    #[test]
    fn a_characters_facing_takes_two_bytes_and_health_stays_below_the_top_bit() {
        let n = NpcSnap { yaw: sent_yaw(-175.3), hp: 300.0, ..snapshot().npcs[0].clone() };
        let (mut now, mut before) = (Writer::new(), Writer::new());
        write_npc(&mut now, &n, PROTOCOL);
        write_npc(&mut before, &n, PROTOCOL_BEFORE_GESTURES);
        assert_eq!(before.0.len() - now.0.len(), 2);
        let read = read_npc(&mut Reader::new(&now.0), true, true, true, true).unwrap();
        assert_eq!((read.yaw, read.hp, read.gesture), (n.yaw, 127.0, None));
        assert!((read.yaw - 184.7).abs() < 0.003, "{}", read.yaw);
    }

    #[test]
    fn an_unknown_gesture_is_refused() {
        let mut n = snapshot().npcs[0].clone();
        n.gesture = Some(("tic_3", 1.0));
        let mut w = Writer::new();
        write_npc(&mut w, &n, PROTOCOL);
        // The motion's number is before its start, at the end
        let at = w.0.len() - 5;
        w.0[at] = u8::MAX;
        assert!(read_npc(&mut Reader::new(&w.0), true, true, true, true).is_err());
    }

    #[test]
    fn every_motion_a_gesture_can_name_can_be_sent() {
        use crate::mission::{Alertness, Stance};
        use crate::sim::{hostage, original_ai};
        let mut named: Vec<&str> = crate::ledge::Band::ALL.iter().map(|b| b.motion()).collect();
        let draws = (0..100).map(|k| k as f32 / 100.0);
        for stance in Stance::ALL.into_iter().map(Some).chain([None]) {
            named.extend(draws.clone().map(|u| hostage::startle_motion(stance, u)));
            named.extend(stance.and_then(hostage::stand_up));
        }
        let weapons = [original_ai::WeaponClass::None, original_ai::WeaponClass::LongArm, original_ai::WeaponClass::Other];
        for weapon in weapons {
            for a in [false, true] {
                for b in [false, true] {
                    for c in [false, true] {
                        named.push(original_ai::startle_motion(a, b, weapon, c));
                    }
                }
            }
            named.extend((0..=u8::MAX).filter_map(|id| original_ai::animation_motion(id, weapon)));
        }
        for crouched in [false, true] {
            named.extend([1, 2].map(|level| original_ai::stun_motion(level, crouched)));
            for alert in [Alertness::Bored, Alertness::Ready, Alertness::Alert] {
                named.extend(draws.clone().map(|u| original_ai::look_around_motion(alert, crouched, u)));
            }
        }
        for m in named {
            let b = gesture_byte(m).unwrap_or_else(|| panic!("{m} cannot be sent"));
            assert_eq!(gesture_from(b).unwrap(), m);
        }
    }

    #[test]
    fn a_flashbangs_events_survive_the_trip() {
        let mut snap = snapshot();
        snap.events = vec![
            (21, Event::Flash { point: [1.0; 3], normal: [0.0, 1.0, 0.0], seed: 8 }),
            (22, Event::PlayerFlash { player: 1, seconds: 3.5, whiteout: 3.5, point: [4.0, 5.0, 6.0] }),
            (23, Event::Smoke { point: [2.0, 3.0, 4.0], seed: 9 }),
            (24, Event::Stunned { player: 2, level: 2, kick: [-17.5, 16.0] }),
        ];
        let (bytes, sent) = ToClient::Snapshot(snap.clone()).encode();
        assert_eq!(sent, 4);
        assert_eq!(ToClient::decode(&bytes).unwrap(), ToClient::Snapshot(snap));
    }

    #[test]
    fn a_hit_on_a_body_survives_the_trip() {
        let mut snap = snapshot();
        snap.events = vec![(24, Event::BodyHit { npc: 3, zone: 16, from: [7.0, 8.0, 9.0] })];
        let (bytes, sent) = ToClient::Snapshot(snap.clone()).encode();
        assert_eq!(sent, 1);
        assert_eq!(ToClient::decode(&bytes).unwrap(), ToClient::Snapshot(snap));
    }

    #[test]
    fn a_hit_on_an_operative_survives_the_trip() {
        let mut snap = snapshot();
        snap.events = vec![(24, Event::OperativeHit { player: 2, zone: 7, from: [7.0, 8.0, 9.0] })];
        let (bytes, sent) = ToClient::Snapshot(snap.clone()).encode();
        assert_eq!(sent, 1);
        assert_eq!(ToClient::decode(&bytes).unwrap(), ToClient::Snapshot(snap));
    }

    #[test]
    fn a_snapshot_too_big_for_a_datagram_comes_through_in_parts() {
        // A full game in full, with a hunt's worth of terrorists and a level of doors
        let mut snap = crowded(40);
        // The events have what is left of the last part: no vehicles, so these all fit it
        snap.cars.clear();
        snap.doors = (0..90).map(|i| (i as f32 / 100.0, i % 2 == 0, None, false)).collect();
        let (bytes, sent) = ToClient::Snapshot(snap.clone()).encode();
        assert_eq!(sent, snap.events.len(), "the events fit in the last part");
        let datagrams = split(snap.tick, bytes.clone());
        assert!(datagrams.len() > 1);
        assert!(datagrams.iter().all(|d| d.len() <= MAX_PACKET));

        let part = |d: &Vec<u8>| match ToClient::decode(d).unwrap() {
            ToClient::Part { tick, index, count, bytes } => (tick, index, count, bytes),
            m => panic!("{m:?}"),
        };
        // Out of order, and one twice
        let mut parts = Parts::default();
        let mut whole = None;
        for d in datagrams.iter().rev().chain(&datagrams[..1]) {
            let (tick, index, count, bytes) = part(d);
            if let Some(w) = parts.add(tick, index, count, bytes) {
                assert!(whole.is_none(), "put together twice");
                whole = Some(w);
            }
        }
        assert_eq!(whole.as_ref(), Some(&bytes));
        assert_eq!(ToClient::decode(&bytes).unwrap(), ToClient::Snapshot(snap.clone()));

        // One lost, and the rest are never a snapshot
        let mut parts = Parts::default();
        for d in &datagrams[1..] {
            let (tick, index, count, bytes) = part(d);
            assert!(parts.add(tick, index, count, bytes).is_none());
        }
    }

    // The most terrorists a hunt takes (ours, `mission::HUNT_MOST`) fit the messages: a full
    // snapshot of a full game with all of them, and the setup that places them, each in parts
    #[test]
    fn a_hunts_most_terrorists_fit_a_snapshot_and_a_setup() {
        use crate::mission::HUNT_MOST;
        let snap = crowded(HUNT_MOST);
        let (bytes, _) = ToClient::Snapshot(snap.clone()).encode();
        assert!(bytes.len() <= PART * MAX_PARTS / 2, "{} bytes for {HUNT_MOST} characters: under half the parts' room", bytes.len());
        let datagrams = split(snap.tick, bytes.clone());
        assert!(datagrams.iter().all(|d| d.len() <= MAX_PACKET));
        let mut parts = Parts::default();
        let whole = datagrams.iter().find_map(|d| match ToClient::decode(d).unwrap() {
            ToClient::Part { tick, index, count, bytes } => parts.add(tick, index, count, bytes),
            m => panic!("{m:?}"),
        });
        let ToClient::Snapshot(got) = ToClient::decode(&whole.unwrap()).unwrap() else { panic!() };
        assert_eq!(got.npcs, snap.npcs);
        let one = setup().npcs[1].clone();
        let big = Setup { npcs: vec![one; HUNT_MOST], ..setup() };
        let accept = ToClient::Accept { token: 42, slot: 2, tick: 1234, setup: big, mods: Vec::new() };
        let (bytes, _) = accept.encode();
        assert!(bytes.len() <= PART * MAX_PARTS / 2, "{} bytes", bytes.len());
        let mut parts = Parts::default();
        let whole = split(7, bytes).iter().find_map(|d| match ToClient::decode(d).unwrap() {
            ToClient::Part { tick, index, count, bytes } => parts.add(tick, index, count, bytes),
            m => panic!("{m:?}"),
        });
        assert_eq!(ToClient::decode(&whole.unwrap()).unwrap(), accept);
    }

    #[test]
    fn a_full_table_of_results_comes_through_with_a_full_game() {
        let mut snap = crowded(40);
        let mut table = results(MAX_PLAYERS);
        // Every name as long as it may be, in letters that take two bytes each
        for row in &mut table.rows {
            row.name = "Ñ".repeat(NAME_LENGTH);
        }
        snap.results = Some(table);
        let (bytes, _) = ToClient::Snapshot(snap.clone()).encode();
        let datagrams = split(snap.tick, bytes.clone());
        assert!(datagrams.iter().all(|d| d.len() <= MAX_PACKET));
        let mut parts = Parts::default();
        let whole = datagrams.iter().find_map(|d| match ToClient::decode(d).unwrap() {
            ToClient::Part { tick, index, count, bytes } => parts.add(tick, index, count, bytes),
            m => panic!("{m:?}"),
        });
        let ToClient::Snapshot(got) = ToClient::decode(&whole.unwrap()).unwrap() else { panic!() };
        assert_eq!(got.results, snap.results);
    }

    #[test]
    fn results_are_sent_once_cleared_when_gone_and_checked_as_read() {
        let mut base = snapshot();
        let mut next = base.clone();
        next.tick += 2;
        // Unchanged: nothing of them is sent, and they are as they were
        let (same, _) = delta_trip(&base, &next);
        assert_eq!(same.results, base.results);
        let size = |s: &Snapshot, b: &Snapshot| ToClient::Snapshot(s.clone()).encode_against(Some(b)).0.len();
        let without = { let mut n = next.clone(); n.results = None; n };
        assert!(size(&next, &base) < size(&next, &without), "a table that has not changed is sent again");
        // Gone: cleared, from a base and from none
        let (cleared, _) = delta_trip(&base, &without);
        assert_eq!(cleared.results, None);
        let (bytes, _) = ToClient::Snapshot(without.clone()).encode();
        let ToClient::Snapshot(full) = ToClient::decode(&bytes).unwrap() else { panic!() };
        assert_eq!(full.results, None);
        // A row that names a killer or winner beyond the table is refused
        base.results = None;
        for bad in [
            RoundResults { rows: vec![ResultRow { killed_by: Some(4), ..results(1).rows[0].clone() }], ..results(1) },
            RoundResults { outcome: Outcome::Survived(0), winner: Some(1), ..results(1) },
        ] {
            let mut w = Writer::new();
            write_results(&mut w, &bad);
            assert!(read_results(&mut Reader::new(&w.0)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_blast_sound_goes_out_as_a_sound_where_it_is_played() {
        let e = Event::BlastSound { name: "C_GRFRAG.WAV".to_string(), at: [1.0, 2.0, 3.0], heard_at: [1.0, 7.0, 3.0], room: Some(500), gain: 1.0, by: None };
        let mut w = Writer::new();
        assert!(write_event(&mut w, &e));
        assert_eq!(read_event(&mut Reader::new(&w.0)).unwrap(), Event::Sound { name: "C_GRFRAG.WAV".to_string(), at: Some([1.0, 7.0, 3.0]), gain: 1.0, by: None });
    }

    // From protocol 54 a player says how long his reload lasts and his spare magazines; the layout before does not
    #[test]
    fn a_throw_by_its_motion_and_anothers_wind_up_are_carried() {
        let throw = Throw { motion: 3, length: 1.47, ..Throw::new(2.0, 0.5) };
        for (throw, winding, before) in [(Some(throw), None, Some(Throw::new(2.0, 0.5))), (None, Some(4.5), None)] {
            for protocol in [PROTOCOL, PROTOCOL_BEFORE_RELOADS] {
                let mut w = Writer(Vec::new());
                write_throw(&mut w, throw, winding, protocol);
                let mut r = Reader::new(&w.0);
                let got = read_throw(&mut r, protocol).unwrap();
                let want = if protocol == PROTOCOL { (throw, winding) } else { (before, None) };
                assert_eq!(got, want, "{protocol}");
            }
        }
    }

    #[test]
    fn a_throw_that_lasts_no_time_is_refused() {
        for length in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let mut w = Writer::new();
            write_throw(&mut w, Some(Throw { motion: 1, length, ..Throw::new(1.0, 0.5) }), None, PROTOCOL);
            assert!(read_throw(&mut Reader::new(&w.0), PROTOCOL).is_err(), "{length}");
        }
        let mut w = Writer::new();
        write_throw(&mut w, Some(Throw { motion: 1, length: 1.1, ..Throw::new(1.0, 0.5) }), None, PROTOCOL);
        assert!(read_throw(&mut Reader::new(&w.0), PROTOCOL).is_ok());
    }

    #[test]
    fn another_players_wind_up_reaches_his_body_and_ends_there() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        for z in [0.0, 200.0] {
            sim.add_player([0.0, 0.0, z]);
        }
        for from in [Some(2.0), None] {
            let mut snap = Snapshot::capture(&sim, 1, 0, 0);
            snap.players[1].charge_from = from;
            snap.apply(&mut sim, 0);
            assert_eq!(sim.players[1].charge_from, from);
        }
    }

    #[test]
    fn what_is_kept_of_a_way_up_is_sent_from_protocol_54() {
        let climb = Climb { noted: Some([1.0, 2.0, 3.0]), due: 6, slope: 1.3, went: 1.2, stood: None };
        let mine = PlayerSnap { climb, ..player(0) };
        for (protocol, want) in [(PROTOCOL, climb), (PROTOCOL_BEFORE_RELOADS, Climb::default())] {
            let mut w = Writer::new();
            write_player(&mut w, &mine, protocol);
            assert_eq!(read_player(&mut Reader::new(&w.0[..]), 0, protocol).unwrap().climb, want, "{protocol}");
        }
        let same_place = Climb { noted: climb.noted, due: 12, ..Climb::default() };
        for base in [player(0), PlayerSnap { climb: Climb { went: 1.4, ..Climb::default() }, ..player(0) }, PlayerSnap { climb: same_place, ..player(0) }] {
            let mut w = Writer::new();
            write_player_delta(&mut w, &mine, &base, PROTOCOL);
            let mut r = Reader::new(&w.0);
            let mask = r.varint().unwrap();
            assert_eq!(read_player_delta(&mut r, mask, &base, PROTOCOL).unwrap().climb, climb);
        }
    }

    #[test]
    fn a_reloads_length_and_the_spare_magazines_are_sent_from_protocol_54() {
        let mine = PlayerSnap { reload_for: 0.84, spare_mags: Some(3), ..player(0) };
        for (protocol, length, mags) in [(PROTOCOL, 0.84, Some(3)), (PROTOCOL_BEFORE_RELOADS, crate::sim::RELOAD_SECONDS, None)] {
            let mut w = Writer::new();
            write_player(&mut w, &mine, protocol);
            let got = read_player(&mut Reader::new(&w.0[..]), 0, protocol).unwrap();
            assert_eq!((got.reload_for, got.spare_mags), (length, mags), "{protocol}");
        }
        let base = PlayerSnap { reload_for: 3.0, spare_mags: None, ..player(0) };
        let mut w = Writer::new();
        write_player_delta(&mut w, &mine, &base, PROTOCOL);
        let mut r = Reader::new(&w.0);
        let mask = r.varint().unwrap();
        let got = read_player_delta(&mut r, mask, &base, PROTOCOL).unwrap();
        assert_eq!((got.reload_for, got.spare_mags), (0.84, Some(3)));
    }

    // A hit sound is told apart from protocol 47; the layout before wrote it as any sound
    #[test]
    fn a_hit_sound_is_its_own_event_from_protocol_47() {
        assert_eq!(PROTOCOL, 58);
        let e = Event::HitSound { name: "C_HIT.WAV".to_string(), at: [1.0, 2.0, 3.0], by: None, time: 4.5 };
        let mut w = Writer::new();
        assert!(write_event(&mut w, &e));
        assert_eq!(read_event(&mut Reader::new(&w.0)).unwrap(), e);
        let mut old = Writer::new();
        assert!(write_event_of(&mut old, &e, 46));
        let sound = Event::Sound { name: "C_HIT.WAV".to_string(), at: Some([1.0, 2.0, 3.0]), gain: 1.0, by: None };
        assert_eq!(read_event_of(&mut Reader::new(&old.0), 46).unwrap(), sound);
        // A message of the protocol before has no such event
        assert!(read_event_of(&mut Reader::new(&w.0), 46).is_err());
    }

    #[test]
    fn a_sound_name_that_leads_out_of_the_sound_folder_is_refused() {
        let at = [1.0, 2.0, 3.0];
        let events = |name: &str| {
            let name = name.to_string();
            [
                Event::Sound { name: name.clone(), at: Some(at), gain: 1.0, by: None },
                Event::HitSound { name: name.clone(), at, by: None, time: 0.0 },
                Event::Bounce { flight: 1, name, at, gain: 1.0, by: None },
            ]
        };
        let read = |e: &Event| {
            let mut w = Writer::new();
            assert!(write_event(&mut w, e));
            read_event(&mut Reader::new(&w.0))
        };
        for name in ["../x.wav", "English/../../x.wav", "English\\..\\x.wav", "/etc/x.wav", "\\\\host\\x.wav", "C:x.wav", "x\0.wav"] {
            for e in events(name) {
                assert!(read(&e).is_err(), "{e:?}");
            }
        }
        // The folder of a voice is part of its name
        for name in ["C_HIT.WAV", "English/re_wnd1.wav"] {
            for e in events(name) {
                assert_eq!(read(&e).unwrap(), e);
            }
        }
    }

    /// A hostage on a ladder is told to a client, which puts it on that ladder to draw it; a body not on one adds nothing
    #[test]
    fn a_climbing_character_goes_in_the_snapshot_from_protocol_37() {
        assert_eq!(PROTOCOL, 58);
        let mut snap = snapshot();
        snap.npcs[0] = NpcSnap { walking: false, aiming: false, gait: crate::sim::characters::Gait::Walk, climb: Some((3, true)), ..snap.npcs[0].clone() };
        let message = ToClient::Snapshot(snap.clone());
        let ToClient::Snapshot(back) = ToClient::decode(&message.encode().0).unwrap() else { panic!("not a snapshot") };
        assert_eq!(back.npcs, snap.npcs);
    }

    // What a body does on its ladder goes in the snapshot from protocol 45, for players and characters alike; every phase is read
    // back as written
    #[test]
    fn every_ladder_phase_goes_in_the_snapshot_and_comes_back() {
        let at = [1.0, 2.0, 3.0];
        let phases = [
            LadderPhase::Mount { from: at, to: at, start: 1.0 }, LadderPhase::On { y: 4.0 }, LadderPhase::Off { from: at, to: at, start: 2.0, end: End::Bottom },
            LadderPhase::Stow { end: End::Top, at, until: 3.0 }, LadderPhase::Begin { end: End::Bottom, base: at, start: 4.0 }, LadderPhase::Moving { y: 5.0, period: 0.5 },
            LadderPhase::End { end: End::Top, base: at, start: 6.0 }, LadderPhase::StepOff { base: at, start: 7.0 },
        ];
        for phase in phases {
            let on = OnLadder { index: 1, phase, lateral: 2.0, going_up: true };
            let mut snap = snapshot();
            snap.npcs[0] = NpcSnap { walking: false, aiming: false, gait: crate::sim::characters::Gait::Walk, ladder: Some(on), ..snap.npcs[0].clone() };
            (snap.players[0].ladder, snap.players[0].ladder_let_go, snap.players[0].ladder_draw) = (Some(on), true, Some(12.5));
            let ToClient::Snapshot(back) = ToClient::decode(&ToClient::Snapshot(snap.clone()).encode().0).unwrap() else { panic!("not a snapshot") };
            assert_eq!((back.players, back.npcs), (snap.players, snap.npcs), "{phase:?}");
        }
    }

    #[test]
    fn a_ladders_whole_number_is_sent_and_one_the_level_has_not_is_dropped() {
        let on = OnLadder { index: 300, phase: LadderPhase::On { y: 4.0 }, lateral: 0.0, going_up: true };
        let mut snap = snapshot();
        snap.players[0].ladder = Some(on);
        snap.npcs[0] = NpcSnap { walking: false, aiming: false, gait: crate::sim::characters::Gait::Walk, ladder: Some(on), ..snap.npcs[0].clone() };
        let ToClient::Snapshot(back) = ToClient::decode(&ToClient::Snapshot(snap).encode().0).unwrap() else { panic!("not a snapshot") };
        assert_eq!((back.players[0].ladder.map(|l| l.index), back.npcs[0].ladder.map(|l| l.index)), (Some(300), Some(300)));
        // A level with no ladder: a climb on one is not taken on, and the use prompt asks for none
        let mut sim = crate::net::setup::build_sim(&Setup { map: "demo".into(), ..crate::net::lab::demo_setup() }).unwrap();
        sim.add_player([0.0, 0.0, 0.0]);
        sim.npcs.push(crate::sim::characters::Npc::default());
        let mut from = Snapshot::capture(&sim, 1, 0, 0);
        from.players[0].ladder = Some(on);
        from.npcs[0].ladder = Some(on);
        from.apply(&mut sim, 0);
        assert!(sim.players[0].ladder.is_none() && sim.npcs[0].ladder.is_none(), "{:?} {:?}", sim.players[0].ladder, sim.npcs[0].ladder);
        sim.players[0].ladder = Some(on);
        let _ = sim.use_action(0, [0.0, 0.0, -1.0], false);
    }

    #[test]
    fn a_ladder_draw_that_is_over_is_not_sent() {
        let mut sim = crate::net::setup::build_sim(&Setup { map: "demo".into(), ..crate::net::lab::demo_setup() }).unwrap();
        sim.add_player([0.0, 0.0, 0.0]);
        sim.time = 100.0;
        sim.players[0].ladder_draw = Some(1.0);
        assert_eq!(Snapshot::capture(&sim, 1, 0, 0).players[0].ladder_draw, None);
    }

    /// An input as the protocols before a player could go on as another man have it: without the slot, after the round
    fn before_next_man(msg: &ToServer) -> Vec<u8> {
        let mut old = msg.encode();
        old.remove(4 + 4 * 4 + 2);
        old
    }

    #[test]
    fn a_snapshot_says_whom_its_receiver_plays_and_a_tape_before_that_says_nobody() {
        let s = snapshot();
        let ToClient::Snapshot(now) = ToClient::decode(&ToClient::Snapshot(s.clone()).encode().0).unwrap() else { panic!() };
        assert_eq!(now.me, s.me);
        let (mut old, _) = ToClient::Snapshot(s).encode_in(None, PROTOCOL_BEFORE_NEXT_MAN);
        old[2] = PROTOCOL_BEFORE_NEXT_MAN;
        let ToClient::Snapshot(old) = ToClient::decode_old_with(&old, &|_| None, true).unwrap() else { panic!() };
        assert_eq!(old.me, None);
    }

    // The input packet grew (the aim assist and the scope edges), so the protocol is 33; a tape of the protocol before reads in a replay only,
    // and a live peer of 32 is refused
    #[test]
    fn protocol_33_carries_the_scope_inputs_and_tapes_of_31_and_32_still_read_review() {
        assert_eq!(PROTOCOL, 58);
        let msg = ToServer::Input { token: 7, ack_snapshot: 1, first_seq: 3, view: 0, round: 0, slot: 0, inputs: vec![Input { zoom: crate::sim::ZOOM_IN, assist: 40, ..Input::default() }] };
        for earlier in [PROTOCOL_BEFORE_FIRE_MODE, PROTOCOL_BEFORE_SCOPE, PROTOCOL_BEFORE_LEGS, PROTOCOL_BEFORE_ROUNDS, PROTOCOL_BEFORE_VEHICLES, PROTOCOL_BEFORE_DAMAGE, PROTOCOL_BEFORE_OBJECTS, PROTOCOL_BEFORE_FALLS, PROTOCOL_BEFORE_STUNS, PROTOCOL_BEFORE_SPREAD, PROTOCOL_BEFORE_LADDER_PHASE, PROTOCOL_BEFORE_GLASS, PROTOCOL_BEFORE_HIT_SOUND] {
            let mut old = before_next_man(&msg);
            old[2] = earlier;
            assert!(ToServer::decode(&old).is_err(), "a live server refuses {earlier}");
            assert_eq!(ToServer::decode_old(&old, true).unwrap(), msg, "a replay reads {earlier}");
        }
        let refuse = ToClient::Refuse { token: 1, reason: "no".to_string() };
        let (mut old, _) = refuse.encode();
        old[2] = PROTOCOL_BEFORE_SCOPE;
        assert!(ToClient::decode(&old).is_err());
        assert_eq!(ToClient::decode_old_with(&old, &|_| None, true).unwrap(), refuse);
    }

    #[test]
    fn protocol_44_carries_the_hand_on_a_door_and_the_hosts_fluid_doors() {
        assert_eq!(PROTOCOL, 58);
        let msg = ToServer::Input { token: 7, ack_snapshot: 1, first_seq: 3, view: 0, round: 0, slot: 0, inputs: vec![Input { door: -10, ..Input::default() }] };
        assert_eq!(ToServer::decode(&msg.encode()).unwrap(), msg);
        let mut old = before_next_man(&msg);
        old[2] = 43;
        assert!(ToServer::decode(&old).is_err(), "a live server refuses 43");
        assert!(ToServer::decode_old(&old, true).is_ok(), "a replay reads 43");
        for fluid_doors in [false, true] {
            let accept = ToClient::Accept { token: 1, slot: 0, tick: 2, setup: Setup { fluid_doors, ..crate::net::lab::demo_setup() }, mods: Vec::new() };
            let ToClient::Accept { setup, .. } = ToClient::decode(&accept.encode().0).unwrap() else { panic!("not an accept") };
            assert_eq!(setup.fluid_doors, fluid_doors);
        }
    }

    // The acceptance and the inputs of protocol 44, laid out here field by field: a replay reads them with the host's doors
    // and the hand on a door as they were written, and a live peer refuses them
    #[test]
    fn a_replay_reads_protocol_44_with_the_hosts_fluid_doors_and_the_hand_on_a_door() {
        let header = |kind: u8| {
            let mut w = Writer::new();
            w.u16(MAGIC);
            w.u8(44);
            w.u8(kind);
            w
        };
        let setup = Setup { fluid_doors: true, doors_stop_blasts: false, ..crate::net::lab::demo_setup() };
        let mut w = header(0);
        w.u32(1);
        w.u8(0);
        w.u32(2);
        write_setup(&mut w, &setup);
        w.bool(false);
        w.bool(true);
        assert!(ToClient::decode(&w.0).is_err(), "a live client refuses 44");
        let ToClient::Accept { token, tick, setup, .. } = ToClient::decode_old_with(&w.0, &|_| None, true).unwrap() else { panic!("not an accept") };
        assert_eq!((token, tick, setup.doors_stop_blasts, setup.fluid_doors), (1, 2, false, true));
        let input = Input { door: -10, forward: true, ..Input::default() };
        let mut w = header(1);
        for field in [7, 1, 3, 0] {
            w.u32(field);
        }
        w.u16(0);
        w.u8(1);
        w.input(&input, &mut Before::default());
        assert!(ToServer::decode(&w.0).is_err(), "a live server refuses 44");
        let ToServer::Input { token, inputs, .. } = ToServer::decode_old(&w.0, true).unwrap() else { panic!("not an input") };
        assert_eq!((token, inputs), (7, vec![input]));
    }

    // Every protocol from the oldest a tape may hold to the last one is still read from a tape, and none from a live peer
    #[test]
    fn a_tape_of_every_earlier_protocol_is_still_opened() {
        for protocol in PROTOCOL_BEFORE_FIRE_MODE..PROTOCOL {
            let mut w = Writer::new();
            header(&mut w, 1);
            w.0[2] = protocol;
            assert_eq!(check_header(&mut Reader::new(&w.0), true).unwrap(), (1, protocol));
            assert!(check_header(&mut Reader::new(&w.0), false).is_err(), "a live peer of {protocol}");
        }
    }

    // A tape of protocol 45 holds a broken pane as the pane, the place, the way and the draw alone: it reads as a bullet's
    // break with the damage that breaks plain glass, and what follows it in the packet reads as it was written
    #[test]
    fn a_replay_reads_a_broken_pane_of_protocol_45() {
        assert_eq!(PROTOCOL, 58);
        let mut s = snapshot();
        s.events = Vec::new();
        let (mut base, _) = ToClient::Snapshot(s.clone()).encode_in(None, 45);
        base[2] = 45;
        assert_eq!(base.pop(), Some(0), "the count of no events comes last");
        let glass = Event::Glass { pane: 4, at: [1.0; 3], dir: [0.0, 0.0, 1.0], seed: 5, by: crate::glass::Strike::Bullet, damage: 4 };
        let next = Event::PlayerBlast { player: 1, shake: 0.5, veil: 0.25 };
        for more in [false, true] {
            let mut w = Writer::new();
            w.0 = base.clone();
            w.u8(1 + u8::from(more));
            w.u32(13);
            w.u8(3);
            w.u16(4);
            w.v3([1.0; 3]);
            w.v3([0.0, 0.0, 1.0]);
            w.u64(5);
            if more {
                w.u32(14);
                assert!(write_event(&mut w, &next));
            }
            assert!(ToClient::decode(&w.0).is_err(), "a live client refuses 45");
            let ToClient::Snapshot(got) = ToClient::decode_old_with(&w.0, &|_| None, true).unwrap() else { panic!("not a snapshot") };
            let mut want = vec![(13, glass.clone())];
            if more {
                want.push((14, next.clone()));
            }
            assert_eq!(got.events, want);
        }
    }

    #[test]
    fn a_panes_strike_with_a_vector_that_is_no_number_is_refused() {
        let by = crate::glass::Strike::Bullet;
        for bad in [f32::NAN, f32::INFINITY] {
            for e in [
                Event::Glass { pane: 0, at: [bad, 0.0, 0.0], dir: [0.0, 0.0, 1.0], seed: 1, by, damage: 4 },
                Event::Glass { pane: 0, at: [0.0; 3], dir: [0.0, bad, 0.0], seed: 1, by, damage: 4 },
                Event::Crack { pane: 0, at: [0.0, 0.0, bad], dir: [0.0, 0.0, 1.0], by },
                Event::Crack { pane: 0, at: [0.0; 3], dir: [bad, 0.0, 0.0], by },
            ] {
                let mut w = Writer::new();
                assert!(write_event(&mut w, &e));
                assert!(read_event(&mut Reader::new(&w.0)).is_err(), "{e:?}");
            }
        }
    }

    #[test]
    fn the_objects_that_are_not_whole_are_in_the_snapshot_and_cost_nothing_unchanged() {
        let mut base = snapshot();
        let whole = ToClient::Snapshot(base.clone()).encode().0.len();
        base.objects = vec![(4, 1), (300, 2)];
        let (bytes, _) = ToClient::Snapshot(base.clone()).encode();
        assert_eq!(bytes.len(), whole + 8);
        assert_eq!(ToClient::decode(&bytes).unwrap(), ToClient::Snapshot(base.clone()));
        let mut next = base.clone();
        next.tick += 1;
        let same = delta_trip(&base, &next);
        assert_eq!(same.0.objects, next.objects);
        next.objects = Vec::new();
        let (back, len) = delta_trip(&base, &next);
        assert_eq!((back.objects, len), (Vec::new(), same.1 + 2));
    }

    #[test]
    fn how_far_objects_have_fallen_is_in_the_snapshot_and_costs_nothing_unchanged() {
        let mut base = snapshot();
        let whole = ToClient::Snapshot(base.clone()).encode().0.len();
        base.falls = vec![(4, -40.0), (300, -12.5)];
        let (bytes, _) = ToClient::Snapshot(base.clone()).encode();
        assert_eq!(bytes.len(), whole + 14);
        assert_eq!(ToClient::decode(&bytes).unwrap(), ToClient::Snapshot(base.clone()));
        let mut next = base.clone();
        next.tick += 1;
        assert_eq!(delta_trip(&base, &next).0.falls, next.falls);
        next.falls = Vec::new();
        assert_eq!(delta_trip(&base, &next).0.falls, Vec::new());
    }

    #[test]
    fn an_object_list_out_of_order_or_with_another_stage_is_refused() {
        for bad in [vec![(4, 1), (4, 2)], vec![(300, 2), (4, 1)], vec![(4, 0)], vec![(4, 3)]] {
            let mut s = snapshot();
            s.objects = bad.clone();
            let (bytes, _) = ToClient::Snapshot(s).encode();
            assert!(ToClient::decode(&bytes).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_full_snapshot_of_every_object_gone_still_goes_out_in_its_parts() {
        let mut s = crowded(40);
        s.objects = snapshot_objects((0..60000).map(|_| 2));
        assert!(s.objects.len() < 60000);
        let (bytes, _) = ToClient::Snapshot(s).encode();
        assert!(!split(1, bytes).is_empty());
        // An ordinary level's list is whole, and only the objects that are not whole are in it
        assert_eq!(snapshot_objects([0, 1, 0, 2].into_iter()), [(1, 1), (3, 2)]);
        // What is too big even in parts is not sent
        assert!(split(1, vec![0; MAX_PACKET * (MAX_PARTS + 1)]).is_empty());
    }

    #[test]
    fn blast_kind_round_trips() {
        use crate::sim::BlastKind;
        for (kind, scale) in [(BlastKind::Frag, 1.0), (BlastKind::Flash, 1.0), (BlastKind::Breach, 1.0), (BlastKind::Fuel, 1.0), (BlastKind::Fuel, 1.5), (BlastKind::Fuel, 2.0)] {
            let e = Event::Blast { point: [1.0, 2.0, 3.0], normal: [0.0, 0.0, 1.0], surface: Surface::Concrete, on_surface: true, seed: 77, kind, scale };
            let mut w = Writer::new();
            assert!(write_event(&mut w, &e));
            assert_eq!(read_event(&mut Reader::new(&w.0)).unwrap(), e);
        }
        // A kind byte past the last is refused
        let mut w = Writer::new();
        write_event(&mut w, &Event::Blast { point: [0.0; 3], normal: [0.0, 1.0, 0.0], surface: Surface::Concrete, on_surface: false, seed: 1, kind: BlastKind::Frag, scale: 1.0 });
        let at = w.0.len() - 5;
        w.0[at] = 9;
        assert!(read_event(&mut Reader::new(&w.0)).is_err());
    }

    #[test]
    fn a_blasts_size_from_the_network_stays_in_the_range_blasts_are_made_in() {
        // A bad datagram's size would size the blast's light and smoke, and how much of the
        // level they gather: it is brought into the range the game makes blasts in
        use crate::sim::BlastKind;
        for (sent, got) in [(f32::NAN, 1.0), (f32::INFINITY, 1.0), (f32::NEG_INFINITY, 1.0), (1.0e30, 2.0), (-3.0, 1.0), (0.0, 1.0), (1.5, 1.5), (2.0, 2.0)] {
            let mut w = Writer::new();
            write_event(&mut w, &Event::Blast { point: [0.0; 3], normal: [0.0, 1.0, 0.0], surface: Surface::Concrete, on_surface: false, seed: 1, kind: BlastKind::Fuel, scale: sent });
            let Ok(Event::Blast { scale, .. }) = read_event(&mut Reader::new(&w.0)) else { panic!("a blast") };
            assert_eq!(scale, got, "{sent}");
        }
    }

    #[test]
    fn a_name_is_cleaned_cut_and_made_unique() {
        assert_eq!(player_name("  [RAINBOW] John Doe\u{7}  ", 0, &[]), "[RAINBOW] John Doe");
        assert_eq!(player_name("", 2, &[]), "PLAYER 3");
        assert_eq!(player_name("\u{1}\u{2603}", 2, &[]), "PLAYER 3");
        assert_eq!(player_name(&"x".repeat(40), 0, &[]).len(), NAME_LENGTH);
        // The same ignoring case, accents included, gets a number
        assert_eq!(player_name("bot", 1, &["BOT"]), "bot 2");
        assert_eq!(player_name("BOT", 1, &["BOT", "Bot 2"]), "BOT 3");
        assert_eq!(player_name("ÉLAN", 1, &["élan"]), "ÉLAN 2");
        // Cut to make room for it, and checked again
        let long = "y".repeat(NAME_LENGTH);
        let second = player_name(&long, 1, &[&long]);
        assert_eq!(second, format!("{} 2", "y".repeat(NAME_LENGTH - 2)));
        assert_eq!(player_name(&long, 1, &[&long, &second]), format!("{} 3", "y".repeat(NAME_LENGTH - 2)));
        // A made-up name is no different
        assert_eq!(player_name("", 2, &["player 3"]), "PLAYER 3 2");
    }

    fn delta_trip(base: &Snapshot, next: &Snapshot) -> (Snapshot, usize) {
        let (bytes, _) = ToClient::Snapshot(next.clone()).encode_against(Some(base));
        let ToClient::Snapshot(back) = ToClient::decode_with(&bytes, &|t| (t == base.tick).then_some(base)).unwrap() else { panic!() };
        (back, bytes.len())
    }

    /// A snapshot as it was sent before it held the canisters: without their count
    fn before_rounds(s: &Snapshot, base: Option<&Snapshot>) -> Vec<u8> {
        ToClient::Snapshot(s.clone()).encode_in(base, PROTOCOL_BEFORE_ROUNDS).0
    }

    /// A smoke cloud's canister and the look of a launcher's round are in the snapshot, whole and as a difference, and what a tape
    /// of the protocol before holds reads with none
    #[test]
    fn canisters_and_rounds_are_in_the_snapshot_and_the_protocol_before_reads_with_none() {
        let base = snapshot();
        let mut next = base.clone();
        next.tick += 1;
        next.canisters = vec![CanisterSnap { seed: 77, pos: [4.0, 5.0, 6.0], born: 9.5 }, CanisterSnap { seed: 78, pos: [1.0; 3], born: 14.5 }];
        next.thrown[1].pos = [7.0; 3];
        let (back, _) = delta_trip(&base, &next);
        assert_eq!((back.canisters, back.thrown), (next.canisters.clone(), next.thrown.clone()));
        let (whole, _) = ToClient::Snapshot(next.clone()).encode();
        assert_eq!(ToClient::decode(&whole).unwrap(), ToClient::Snapshot(next));
        let mut old = before_rounds(&base, None);
        old[2] = PROTOCOL_BEFORE_ROUNDS;
        assert!(ToClient::decode(&old).is_err());
        let ToClient::Snapshot(read) = ToClient::decode_old_with(&old, &|_| None, true).unwrap() else { panic!() };
        assert_eq!(read, as_before_rounds(base));
    }

    /// What a tape of the protocol before says of `s`: nothing of the clouds, the doors' pieces, which grenade is which, and where
    /// a dead man was hit
    fn as_before_rounds(mut s: Snapshot) -> Snapshot {
        (s.me, s.team) = (None, None);
        s.round.paused = None;
        s.objects.clear();
        s.canisters.clear();
        s.debris.clear();
        s.cars.clear();
        s.thrown.iter_mut().for_each(|t| t.id = 0);
        s.players.iter_mut().for_each(|p| (p.zone, p.held, p.spread) = (0, Held::Gun, 0));
        // Nor of the panes' strikes: no crack, a broken pane a bullet's, and no hit a pane's or without a zone. Nor a team's radio
        s.events.retain(|(_, e)| !matches!(e, Event::Crack { .. } | Event::ManHit { .. } | Event::Radio { .. }));
        for (_, e) in &mut s.events {
            match e {
                Event::Glass { by, damage, .. } => (*by, *damage) = (crate::glass::Strike::Bullet, crate::glass::LEAST_BREAKING),
                Event::BulletHit { pane, .. } => *pane = false,
                _ => {}
            }
        }
        s
    }

    /// Where a dead man was hit and what he had in hand, and the doors' pieces, as a difference
    #[test]
    fn what_changed_of_the_dead_and_the_doors_is_in_the_snapshot() {
        let base = snapshot();
        let mut next = base.clone();
        next.tick += 1;
        assert!(delta_trip(&base, &next).0.debris == base.debris && delta_trip(&base, &next).0.players == base.players);
        next.players[1].zone = 2;
        next.debris.push(DoorThrow { door: 2, at: 15.0, ..base.debris[0] });
        assert_eq!(delta_trip(&base, &next).0, next);
        for held in [Held::Gun, Held::Nothing, Held::Gadget(crate::equipment::ItemKind::Binoculars), Held::Gadget(crate::equipment::ItemKind::Charge(crate::equipment::ChargeKind::Claymore))] {
            next.players[0].held = held;
            assert_eq!(delta_trip(&base, &next).0.players[0].held, held);
        }
        next.debris.clear();
        assert!(delta_trip(&base, &next).0.debris.is_empty(), "a new round");
    }

    #[test]
    fn a_bounce_goes_out_with_the_grenade_it_is_of() {
        let e = Event::Bounce { flight: 70_000, name: "C_GRWOD.WAV".to_string(), at: [1.0, 2.0, 3.0], gain: 1.0, by: None };
        let mut w = Writer::new();
        assert!(write_event(&mut w, &e));
        assert_eq!(read_event(&mut Reader::new(&w.0)).unwrap(), e);
    }

    /// A place, a turn or a time that is no number, and what the game never sends, is refused
    #[test]
    fn a_grenade_a_cloud_and_a_doors_pieces_that_make_no_sense_are_refused() {
        let (thrown, canister, piece) = (snapshot().thrown[0].clone(), snapshot().canisters[0].clone(), snapshot().debris[0]);
        let refused = |w: Writer, read: &dyn Fn(&mut Reader) -> bool| !read(&mut Reader::new(&w.0));
        for (t, ok) in [
            (thrown.clone(), true), (ThrownSnap { spin: f32::NAN, ..thrown.clone() }, false), (ThrownSnap { pos: [0.0, f32::INFINITY, 0.0], ..thrown.clone() }, false),
            (ThrownSnap { kind: ROUND + 1, ..thrown.clone() }, false),
        ] {
            let mut w = Writer::new();
            write_thrown(&mut w, &t, PROTOCOL);
            assert_eq!(refused(w, &|r| read_thrown(r, PROTOCOL).is_ok()), !ok, "{t:?}");
        }
        for (c, ok) in [(canister.clone(), true), (CanisterSnap { pos: [f32::NAN; 3], ..canister.clone() }, false), (CanisterSnap { born: f32::NAN, ..canister.clone() }, false)] {
            let mut w = Writer::new();
            write_canister(&mut w, &c);
            assert_eq!(refused(w, &|r| read_canister(r).is_ok()), !ok, "{c:?}");
        }
        for (d, ok) in [
            (piece, true), (DoorThrow { from: [f32::NAN; 3], ..piece }, false), (DoorThrow { open: 1.5, ..piece }, false), (DoorThrow { open: f32::NAN, ..piece }, false),
            (DoorThrow { count: 255, ..piece }, false),
        ] {
            let mut w = Writer::new();
            write_event(&mut w, &Event::DoorDebris { door: d.door, open: d.open, from: d.from, damage: d.damage, seed: d.seed, count: d.count });
            assert_eq!(refused(w, &|r| read_event(r).is_ok()), !ok, "{d:?}");
        }
    }

    /// The model's name comes from another machine and is opened as a file: only a name goes through
    #[test]
    fn a_rounds_model_from_the_network_is_a_name_in_the_folder_of_models() {
        for (model, ok) in [("round.qob", true), ("../../x", false), ("a/b.qob", false), ("a\\b", false), ("c:x", false)] {
            let mut w = Writer::new();
            write_thrown(&mut w, &ThrownSnap { owner: 0, pos: [0.0; 3], spin: 0.0, kind: ROUND, round: Some(RoundSnap { model: model.to_string(), yaw: 0.0 }), id: 1 }, PROTOCOL);
            assert_eq!(read_thrown(&mut Reader::new(&w.0), PROTOCOL).is_ok(), ok, "{model}");
        }
    }

    /// The mode of each gun is in the snapshot, whole and as a difference, and a message of the protocol before has none
    #[test]
    fn the_fire_mode_of_each_gun_is_in_the_snapshot_and_the_protocol_before_reads_only_with_leave() {
        let base = snapshot();
        let mut next = base.clone();
        next.tick += 1;
        next.players[0].fire = 4;
        let (back, _) = delta_trip(&base, &next);
        assert_eq!(back.players[0].fire, 4);
        assert_eq!(back.players[1].fire, base.players[1].fire);
        let (whole, _) = ToClient::Snapshot(next.clone()).encode();
        let ToClient::Snapshot(back) = ToClient::decode(&whole).unwrap() else { panic!() };
        assert_eq!(back.players[0].fire, 4);
        // A message of the protocol before, which a tape of format 9 or 10 holds: refused by a live client, read by a replay
        let empty = as_before_rounds(Snapshot { players: Vec::new(), npcs: Vec::new(), ..base });
        let mut old = before_rounds(&empty, None);
        old[2] = PROTOCOL_BEFORE_FIRE_MODE;
        assert!(ToClient::decode(&old).is_err());
        assert!(ToClient::decode_old_with(&old, &|_| None, false).is_err());
        assert_eq!(ToClient::decode_old_with(&old, &|_| None, true).unwrap(), ToClient::Snapshot(empty));
    }

    /// A terrorist's leg motion (`Npc::legs`) is in the snapshot, whole and as a difference, and the protocols before read with none
    #[test]
    fn the_leg_motion_of_a_walking_terrorist_is_in_the_snapshot_and_the_protocols_before_read_with_none() {
        let mut base = snapshot();
        base.npcs[0].gait = crate::sim::characters::Gait::Walk;
        let mut next = base.clone();
        next.tick += 1;
        next.npcs[0].legs = Some("rmu_wk0");
        // As a difference
        let (back, _) = delta_trip(&base, &next);
        assert_eq!(back.npcs[0].legs, Some("rmu_wk0"));
        for legs in ["rmu_wk1", "rmu_wk2"] {
            let mut more = next.clone();
            more.tick += 1;
            more.npcs[0].legs = Some(legs);
            assert_eq!(delta_trip(&next, &more).0.npcs[0].legs, Some(legs));
        }
        // Whole
        let (whole, _) = ToClient::Snapshot(next.clone()).encode();
        let ToClient::Snapshot(back) = ToClient::decode(&whole).unwrap() else { panic!() };
        assert_eq!(back.npcs, next.npcs);
        // The server's rule reaches the client's character
        let setup = crate::net::lab::demo_setup();
        let mut client = crate::net::setup::build_sim(&setup).unwrap();
        client.npcs.push(crate::sim::characters::Npc::default());
        let mut snap = Snapshot::capture(&client, 1, 0, 0);
        snap.npcs[0].legs = Some("rmu_wk0");
        snap.apply(&mut client, 0);
        assert_eq!(client.npcs[0].legs, Some("rmu_wk0"));
        // A message of the protocol before the legs, which a tape of format 11 holds: its walking characters carry no leg byte
        let none = |s: &Snapshot| { let mut s = s.clone(); s.npcs[0].legs = None; s };
        let legged = |l| { let mut s = base.clone(); s.npcs[0].legs = l; before_rounds(&s, None) };
        let (with_none, with_some) = (legged(None), legged(Some("rmu_wk0")));
        assert_eq!(with_none.len(), with_some.len());
        let mut old: Vec<u8> = with_none.iter().zip(&with_some).filter(|(a, b)| a == b).map(|(a, _)| *a).collect();
        assert_eq!(old.len(), with_none.len() - 1, "one leg byte, for the one walking character");
        // Of 32 and of 33 alike: the messages between the fire mode and the legs have the same snapshots
        for before in [PROTOCOL_FIRE_MODE, PROTOCOL_BEFORE_LEGS] {
            old[2] = before;
            assert!(ToClient::decode(&old).is_err());
            assert!(ToClient::decode_old_with(&old, &|_| None, false).is_err());
            let ToClient::Snapshot(read) = ToClient::decode_old_with(&old, &|_| None, true).unwrap() else { panic!() };
            assert_eq!(read.npcs, none(&base).npcs, "protocol {before}");
        }
        // And a difference of it, where the walking character changed
        let mut moved = base.clone();
        moved.tick += 1;
        moved.npcs[0].pos = [5.0, 0.0, 5.0];
        let diff_with = |l| { let mut s = moved.clone(); s.npcs[0].legs = l; before_rounds(&s, Some(&base)) };
        let (d_none, d_some) = (diff_with(None), diff_with(Some("rmu_wk0")));
        let mut diff: Vec<u8> = d_none.iter().zip(&d_some).filter(|(a, b)| a == b).map(|(a, _)| *a).collect();
        diff[2] = PROTOCOL_FIRE_MODE;
        let ToClient::Snapshot(got) = ToClient::decode_old_with(&diff, &|t| (t == base.tick).then_some(&base), true).unwrap() else { panic!() };
        assert_eq!(got.npcs, none(&moved).npcs);
    }

    /// Online, the server's fire mode reaches the client's game: the safety the server has put on a gun is the safety the client shows
    #[test]
    fn the_servers_fire_mode_reaches_the_clients_game() {
        let setup = crate::net::lab::demo_setup();
        let mut server = crate::net::setup::build_sim(&setup).unwrap();
        let mut client = crate::net::setup::build_sim(&setup).unwrap();
        assert!(server.fire_select && client.fire_select);
        let (a, b) = (server.add_player([0.0, 0.0, -350.0]).unwrap(), server.add_player([100.0, 0.0, -350.0]).unwrap());
        client.add_player([0.0, 0.0, -350.0]).unwrap();
        client.add_player([100.0, 0.0, -350.0]).unwrap();
        server.players[a].arms.bare = crate::weapon::Mode::Safety;
        server.players[b].arms.bare = crate::weapon::Mode::Burst;
        let snap = Snapshot::capture(&server, 5, a, 0);
        let (bytes, _) = ToClient::Snapshot(snap).encode();
        let ToClient::Snapshot(back) = ToClient::decode(&bytes).unwrap() else { panic!() };
        back.apply(&mut client, a);
        assert_eq!((client.gun_mode(a), client.gun_mode(b)), (Some(crate::weapon::Mode::Safety), Some(crate::weapon::Mode::Burst)));
        // And a game without the rule sends none
        server.fire_select = false;
        assert!(Snapshot::capture(&server, 6, a, 0).players.iter().all(|p| p.fire == 0));
    }

    /// What a client tape of format 9 or 10 holds: messages as the protocol before the fire mode was sent wrote them, built by hand
    /// from the wire (the fire byte of each full player taken out, no fire bit in a difference), not by an older build
    #[test]
    fn a_snapshot_with_players_and_a_difference_of_protocol_31_reads_in_a_replay_and_not_live() {
        let mut base = as_before_rounds(snapshot());
        base.npcs.clear();
        for p in &mut base.players {
            p.fire = 0;
        }
        // The whole snapshot: find the fire bytes by changing them
        let with = |f: u8| {
            let mut s = base.clone();
            for p in &mut s.players {
                p.fire = f;
            }
            before_rounds(&s, None)
        };
        let (zero, full) = (with(0), with(0xff));
        assert_eq!(zero.len(), full.len());
        let mut whole: Vec<u8> = zero.iter().zip(&full).filter(|(a, b)| a == b).map(|(a, _)| *a).collect();
        assert_eq!(whole.len(), zero.len() - base.players.len(), "one fire byte for each full player");
        whole[2] = PROTOCOL_BEFORE_FIRE_MODE;
        assert!(ToClient::decode(&whole).is_err(), "a live client refuses it");
        let ToClient::Snapshot(read) = ToClient::decode_old_with(&whole, &|_| None, true).unwrap() else { panic!() };
        let unmarked: Vec<PlayerSnap> = base.players.iter().cloned().map(|p| PlayerSnap { spread: 0, ..p }).collect();
        assert_eq!(read.players, unmarked, "every player, whole, with no mode and no spread marks");
        // A difference from it, whose mask has no fire bit
        let mut next = base.clone();
        next.tick += 1;
        next.players[0].pos = [9.0, 8.0, 7.0];
        next.players[1].hp -= 10.0;
        let mut diff = before_rounds(&next, Some(&base));
        diff[2] = PROTOCOL_BEFORE_FIRE_MODE;
        assert!(ToClient::decode_old_with(&diff, &|t| (t == base.tick).then_some(&base), false).is_err());
        let ToClient::Snapshot(got) = ToClient::decode_old_with(&diff, &|t| (t == base.tick).then_some(&base), true).unwrap() else { panic!() };
        assert_eq!(got.players, next.players);
    }

    /// A tape of format 9 or 10 saves the player's lobby calls as packets of its own protocol: a replay's file reader takes them
    #[test]
    fn a_lobby_packet_of_protocol_31_is_read_for_a_tape_file_and_not_by_a_live_server() {
        let msg = ToServer::Lobby { token: 0, seq: 0, generation: 0, command: LobbyCommand::Ready(true) };
        let mut old = msg.encode();
        old[2] = PROTOCOL_BEFORE_FIRE_MODE;
        assert!(ToServer::decode(&old).is_err());
        assert_eq!(ToServer::decode_old(&old, true).unwrap(), msg);
        assert_eq!(ToServer::decode_old(&msg.encode(), true).unwrap(), msg);
    }

    #[test]
    fn a_snapshot_sent_as_a_difference_comes_out_the_same() {
        let mut base = snapshot();
        base.events.clear();
        // Nothing happened, and it is almost nothing
        let mut next = base.clone();
        next.tick += 2;
        next.time += 0.033;
        let (back, small) = delta_trip(&base, &next);
        assert_eq!(back, next);
        let (full, _) = ToClient::Snapshot(next.clone()).encode();
        assert!(small * 3 < full.len(), "{small} bytes against {} in full", full.len());

        // Every kind of change at once
        next.players[0].pos = [9.0, 8.0, 7.0];
        next.players[0].look.0 = 7;
        next.players[0].ammo = 11;
        next.players[0].reload_until = None;
        next.players[0].throw = None;
        next.players[0].message = None;
        next.players[0].on_ground = false;
        next.players[1].target_hp = Some(5.0);
        next.players[1].message = Some(("HELLO".to_string(), 3.0));
        next.players[1].charge_from = Some(2.0);
        next.players[1].hp = 0.0;
        next.players[1].respawn_at = None;
        next.players[1].wounds = 5;
        next.players[1].leg_wounds = 3;
        next.players[0].deaths = 2;
        next.players[0].hit = None;
        next.players[1].hit = Some(("thwu_ll", 14.9));
        // Someone new in the slot
        next.players[0].joined = 9001;
        next.npcs[1].state = NpcState::Dead { motion: "hw_bk_up2", start: 15.0 };
        next.npcs[1].hp = 0.0;
        next.thrown.push(ThrownSnap { owner: 0, pos: [1.0; 3], spin: 0.0, kind: 0, round: None, id: 13 });
        next.canisters[0].pos = [4.5; 3];
        next.doors[2] = (0.25, false, None, false);
        next.broken.push((50, 16.0));
        next.broken.sort_by_key(|b| b.0);
        let (back, _) = delta_trip(&base, &next);
        assert_eq!(back, next);

        // Players come and go
        next.players.remove(0);
        next.players.push(player(5));
        let (back, _) = delta_trip(&base, &next);
        assert_eq!(back, next);
        let (back, _) = delta_trip(&base, &base);
        assert_eq!(back, base);
    }

    #[test]
    fn a_difference_from_a_snapshot_the_receiver_lacks_is_refused() {
        let base = snapshot();
        let mut next = base.clone();
        next.tick += 2;
        let (bytes, _) = ToClient::Snapshot(next).encode_against(Some(&base));
        assert!(ToClient::decode(&bytes).is_err());
        let mut junk = bytes;
        for i in 0..junk.len() {
            let saved = junk[i];
            junk[i] = junk[i].wrapping_add(0x55);
            let _ = ToClient::decode_with(&junk, &|_| Some(&base));
            junk[i] = saved;
        }
    }

    #[test]
    fn each_uniform_fits_the_skeleton_and_follows_the_body_bullets_hit() {
        let read = |p: &str| crate::crp::read(std::path::Path::new(p)).ok();
        let Some(body) = read("data/character/team_hrt/blue_M_a.CRP") else { return };
        let skeleton = crate::skeleton::read(std::path::Path::new("data/character/team_hrt/blue_M_a.SKL")).unwrap();
        // The body's corners and the middles of its triangles
        let v = &body.vertices;
        let surface: Vec<[f32; 3]> = v.iter().copied().chain(body.parts.iter().flat_map(|p| &p.triangles).map(|t| {
            let [a, b, c] = t.map(|i| v[i as usize]);
            [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0)
        })).collect();
        for path in UNIFORMS {
            let uniform = read(path).unwrap();
            assert!(uniform.skin(&skeleton).is_some(), "{path}");
            let mut off: Vec<f32> = uniform.vertices.iter().map(|p| {
                surface.iter().map(|q| (0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f32>().sqrt()).fold(f32::MAX, f32::min)
            }).collect();
            off.sort_by(f32::total_cmp);
            let (median, p90) = (off[off.len() / 2], off[off.len() * 9 / 10]);
            // About 2 cm and 6 cm for Desert 1 Medium
            assert!(median < 4.0 && p90 < 8.0, "{path}: median {median}, p90 {p90}");
        }
    }

    #[test]
    fn a_destroyed_door_and_its_pieces_go_to_a_client() {
        let e = Event::DoorDebris { door: 7, open: 0.5, from: [1.0, 2.0, 3.0], damage: 100, seed: 9, count: 4 };
        let mut w = Writer::new();
        assert!(write_event(&mut w, &e));
        assert_eq!(read_event(&mut Reader::new(&w.0)).unwrap(), e);
        let mut snap = snapshot();
        snap.doors[0] = (1.0, true, None, true);
        let msg = ToClient::Snapshot(snap.clone());
        let ToClient::Snapshot(back) = ToClient::decode(&msg.encode().0).unwrap() else { panic!("no snapshot") };
        assert_eq!(back.doors, snap.doors);
    }

    #[test]
    fn a_snapshot_carries_a_doors_aim() {
        let mut base = snapshot();
        base.events.clear();
        base.doors[1] = (0.25, true, Some(0.25), false);
        let (bytes, _) = ToClient::Snapshot(base.clone()).encode();
        let ToClient::Snapshot(back) = ToClient::decode(&bytes).unwrap() else { panic!() };
        assert_eq!(back.doors, base.doors);
        // A difference of only the aim is sent, and comes out the same
        let mut next = base.clone();
        next.tick += 2;
        let (_, still) = delta_trip(&base, &next);
        next.doors[1].2 = Some(0.5);
        let (back, aimed) = delta_trip(&base, &next);
        assert_eq!(back, next);
        assert!(aimed > still, "{aimed} bytes with the aim changed, {still} without");
        next.doors[1].2 = None;
        assert_eq!(delta_trip(&base, &next).0, next);
    }

    #[test]
    fn a_client_door_stops_at_the_hosts_aim() {
        let door = crate::door::Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0, 0.0, -200.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
            seconds: 0.5, open_sound: "none".into(), close_sound: "none".into(), portal: None, rooms: vec![], center_local: [0.0, 100.0, 50.0], thin_axis: 0,
            ray_body: crate::door::RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        };
        let game = || {
            let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
            sim.doors.push(door.clone());
            sim.door_states.push(crate::door::DoorState::default());
            sim.add_player([0.0, 0.0, -350.0]);
            sim
        };
        let (mut host, mut client) = (game(), game());
        host.free_doors = true;
        let (eye, at) = (host.eye(0), door.center(0.0));
        let d = crate::util::unit3([at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]]);
        let look = (crate::sim::quantize((-d[0]).atan2(d[2]).to_degrees()), crate::sim::quantize(d[1].asin().to_degrees()));
        host.players[0].look = look;
        assert!(host.set_door_aim(0, 0, 0.25));
        let input = Input { yaw: look.0, pitch: look.1, ..Input::default() };
        let mut base: Option<Snapshot> = None;
        for tick in 1..=60 {
            host.tick(&[input], crate::sim::TICK);
            let snap = Snapshot::capture(&host, tick, 0, 0);
            let (bytes, _) = ToClient::Snapshot(snap.clone()).encode_against(base.as_ref());
            let ToClient::Snapshot(got) = ToClient::decode_with(&bytes, &|t| base.as_ref().filter(|b| b.tick == t)).unwrap() else { panic!() };
            got.apply(&mut client, 1);
            base = Some(snap);
        }
        assert_eq!(host.door_states[0].open, 0.25);
        assert_eq!(client.door_states[0], host.door_states[0]);
        assert_eq!(client.door_states[0].aim, Some(0.25));
    }

    #[test]
    fn the_welcome_carries_the_hosts_mods_in_order() {
        let mods = vec!["Black Thorn".to_string(), "Sniper".to_string()];
        let accept = ToClient::Accept { token: 1, slot: 0, tick: 2, setup: setup(), mods: mods.clone() };
        let ToClient::Accept { mods: got, .. } = ToClient::decode(&accept.encode().0).unwrap() else { panic!("not an accept") };
        assert_eq!(got, mods);
    }

    #[test]
    fn a_peek_goes_whole_with_all_it_keeps() {
        let state = peek::State::from_words(0b111_1011, [0.37f32, -12.5, -0.75, 3.3].map(f32::to_bits));
        assert_ne!(state, peek::State::default());
        let peek = Some(Peek { right: false, crouched: true, frame: 12.3456, returning: true });
        for (state, peek) in [(state, peek), (state, None), (peek::State::default(), peek)] {
            let mut w = Writer::new();
            write_peek(&mut w, peek, &state, PROTOCOL);
            let mut r = Reader::new(&w.0);
            assert_eq!(read_peek(&mut r, PROTOCOL).unwrap(), (peek, state));
        }
        let mut w = Writer::new();
        write_peek(&mut w, peek, &state, PROTOCOL_BEFORE_PEEK);
        assert_eq!(w.0.len(), 2);
        assert_eq!(read_peek(&mut Reader::new(&w.0), PROTOCOL_BEFORE_PEEK).unwrap(), (Some(Peek { frame: 12.5, ..peek.unwrap() }), peek::State::default()));
    }
}
