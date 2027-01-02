//! The server: it owns the game. Clients send what their players do; the server runs the sim
//! with those inputs, a tick at a time, and sends back snapshots of the result.
//!
//! It is driven by the time it is given and the link it is given, never a clock or a socket of
//! its own, so a test can run it against a pretend network.

use std::collections::{BTreeMap, VecDeque};

use crate::net::roundlog::RoundLog;
use crate::sim::squad::{Command, Squad};
use crate::net::lan;
use crate::net::link::{Addr, Link};
use crate::net::proto::{LobbyCommand, PartyPlace, RoundResults, Session, Setup, Snapshot, ToClient, ToServer, chat_text, player_name, round_results, split};
use crate::net::record::{Change, ServerRecorder, ServerRecording};
use crate::net::round::{Outcome, Pause, Phase, RoundState, judge, teams};
use crate::results_file::{AiEnd, Extra, Health, Man, Outcome as Ended, Results, Terrorists};
use crate::sim::{Event, Input, Side, Sim, TICK};
use crate::team_view::TeamView;

type V3 = [f32; 3];

/// How long one with no man left is told so, in seconds
const LAST_WORD: f32 = 5.0;
/// Snapshots are sent every this many ticks unless the server is told otherwise: 60 a second.
/// With `client::VIEW_DELAY` this shows others 25 ms in the past, about as Quake Live does,
/// and halves the peeker's advantage on the LAN against 30 a second (see `rrlab --tune`).
pub const SNAPSHOT_EVERY: u32 = 1;

/// How many snapshots sent to each client are kept to be the difference from (about two
/// seconds). A client whose latest news is older than this is sent a snapshot in full.
const REMEMBERED: usize = 128;

/// A client that has said nothing for this long (seconds) is gone
const TIMEOUT: f64 = 5.0;

/// The same in a split screen, whose windows are all on this PC: one that is slow is not gone
pub const COUCH_TIMEOUT: f64 = 30.0;

/// How long (in ticks) events are kept for clients that have not confirmed them yet
const EVENT_MEMORY: u32 = 180;

/// A client's inputs arrive in a bumpy stream: they are held in a queue, which gives the server
/// a few to spend when one is late. Beyond this many, the oldest are dropped to catch up.
const MAX_QUEUE: usize = 6;

/// If an input is missing but this many later ones are waiting, the missing one is given up on
const GIVE_UP_AFTER: usize = 3;

/// A client's clock is never quite the server's. One that runs fast sends inputs a little faster
/// than they are used, and they would wait longer and longer in the queue. Every `SETTLE`
/// ticks, a client that had `SPARE` inputs waiting even at the emptiest moment is steadily
/// ahead, and one of its inputs is skipped.
const SETTLE: u32 = 60;
const SPARE: usize = 2;

/// With no input coming, the last one is held this many ticks, to bridge a short loss, and then
/// let go: a client that has stopped, stuck or put aside, does not run on and fire by itself
const HOLD: u32 = 15;

/// The furthest back (seconds) that a shot is judged against where the others were, unless
/// told otherwise. Less than half a second fails players far away; three quarters carries a
/// shooter on Wi-Fi through most stalls, at no cost the lab can see to players on the LAN.
pub const MAX_REWIND: f32 = 0.75;

/// The most ticks run in one update, if the server has fallen behind
const MAX_CATCH_UP: u32 = 10;

/// How long (seconds) the countdown to a round runs, as in the original
pub const COUNTDOWN: f32 = 5.0;

/// How long (seconds) a player has to load the round before they are dropped
pub const LOAD_TIMEOUT: f32 = 30.0;

/// How long (seconds) everyone waits, loaded, before they are let go
pub const RELEASE_AFTER: f32 = 2.0;

/// How long (seconds) the round's end is seen in the level, before the results screen
pub const RESULTS: f32 = 3.0;

/// How long (seconds) the results screen waits for everyone to continue
pub const DEBRIEF_WAIT: f32 = 30.0;

/// A round's time limit (seconds) unless told otherwise: the original's 3:00
pub const ROUND_TIME: f32 = 180.0;

/// How long (seconds) a hosted game waits for its host to join before it ends
pub const HOST_WAIT: f64 = 30.0;

/// What a message in parts is numbered when it is an `Accept`, so that its parts are not
/// taken for a snapshot's
const ACCEPT_PARTS: u32 = u32::MAX;

/// A player in a round, as the server keeps it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub slot: usize,
    pub side: Option<Side>,
    /// Whether they were still there when the round was decided
    pub present: bool,
}

/// How a round went: its result, why, and who played it. A round called off keeps who was
/// there and who was dropped, so a win by abandonment can be judged later.
#[derive(Clone, Debug, PartialEq)]
pub struct RoundRecord {
    pub number: u16,
    pub outcome: Outcome,
    pub why: String,
    pub seats: Vec<Seat>,
}

struct Remote {
    addr: Addr,
    token: u32,
    /// Who they came with
    with: PartyPlace,
    slot: usize,
    /// Inputs that have arrived and are not used yet, by number
    queue: BTreeMap<u32, (Input, u32)>,
    /// The number of the next input to use, once the first has arrived
    next_seq: Option<u32>,
    /// What the player did last, which goes on for a while if their inputs stop coming
    last_input: Input,
    /// Ticks since an input came to use
    starved: u32,
    /// The moment the client showed as it sent the last input used (`ToServer::Input::view`)
    last_view: u32,
    /// The fewest inputs waiting beyond the one used, and ticks, since the queue was last looked at
    low: usize,
    looked: u32,
    /// The number of the latest input used
    applied_seq: u32,
    /// The number of an input skipped ahead of its turn, to be passed over when it comes
    skip: Option<u32>,
    /// Events up to this number are known to have arrived
    event_ack: u32,
    /// Snapshots sent and not confirmed yet: the tick, and the last event in each
    in_flight: VecDeque<(u32, u32)>,
    heard: f64,
    accepted: f64,
    /// The tick of the latest snapshot the client says it has
    acked: u32,
    /// The latest snapshots sent, without their events: what a later one can be the difference from
    sent: VecDeque<Snapshot>,
    /// The round the client's game is in (`ToServer::Input::round`)
    round: u16,
    /// Joined with the host key
    host: bool,
    /// Said ready in the lobby
    ready: bool,
    /// The number of the latest lobby command taken, refused or not
    lobby_seq: u32,
    /// The occupant's join number (`PlayerState::joined`), and their name (`player_name`)
    joined: u32,
    name: String,
    /// Done with the round's results
    continued: bool,
    /// Told that no man is left for him
    watches: bool,
}

impl Remote {
    /// The player plays the man in `slot` from now. What he did as the last one moves nobody: the man looks where he looked
    fn go_on(&mut self, slot: usize, sim: &Sim) {
        let p = &sim.players[slot];
        let still = Input { yaw: p.look.0, pitch: p.look.1, ..Input::default() };
        (self.slot, self.joined, self.last_input) = (slot, p.joined, still);
        self.queue.values_mut().for_each(|q| *q = (still, 0));
    }

    /// An input that has come, to wait for its tick
    fn receive(&mut self, seq: u32, input: Input, view: u32) {
        let next = *self.next_seq.get_or_insert(seq);
        // Old news, or nonsense from far in the future
        if seq.wrapping_sub(next) < 1 << 16 {
            // One that is sent again leaves the one waiting as it is: it may carry the presses of one that was skipped
            self.queue.entry(seq).or_insert((input, view));
        }
    }

    /// The input for this tick
    fn take(&mut self) -> (Input, u32) {
        let Some(mut next) = self.next_seq else { return (self.last_input.held(), 0) };
        // The last input again, as at the moment the client would have shown by now, so that a
        // shot from a held trigger is judged as the shooter would have seen it
        let missing = |r: &mut Remote| {
            r.starved += 1;
            let view = if r.last_view == 0 { 0 } else { r.last_view + 16 * r.starved };
            (if r.starved > HOLD { r.last_input.let_go() } else { r.last_input.held() }, view)
        };
        if self.skip.is_some_and(|s| s <= next) {
            if self.skip.take() == Some(next) {
                self.queue.remove(&next);
                next += 1;
            }
        }
        // Too far behind: drop the oldest and catch up
        while self.queue.len() > MAX_QUEUE {
            self.queue.pop_first();
            next = self.queue.keys().next().copied().unwrap_or(next);
        }
        // Steadily ahead: skip one, keeping what it pressed
        self.low = self.low.min(self.queue.len().saturating_sub(1));
        self.looked += 1;
        if self.looked >= SETTLE {
            if self.low >= SPARE {
                // The first that moves no door: a door step belongs to its own look, so it is never skipped or
                // handed to another input
                let spare = self.queue.range(next..).find(|(seq, (i, _))| i.door == 0 && self.queue.range(*seq + 1..).next().is_some()).map(|(&seq, _)| seq);
                if let Some((seq, (skipped, _))) = spare.and_then(|s| self.queue.remove(&s).map(|i| (s, i))) {
                    if seq == next {
                        next = self.queue.keys().next().copied().unwrap_or(next + 1);
                    } else {
                        self.skip = Some(seq);
                    }
                    if let Some((_, (input, _))) = self.queue.range_mut(seq + 1..).next() {
                        input.use_key |= skipped.use_key;
                        input.reload |= skipped.reload;
                        input.gun |= skipped.gun;
                        input.grenade |= skipped.grenade;
                        input.firemode |= skipped.firemode;
                        input.item |= skipped.item;
                        input.detonate |= skipped.detonate;
                        // The last press wins
                        if input.select == 0 {
                            input.select = skipped.select;
                        }
                        input.toggle_culling |= skipped.toggle_culling;
                    }
                }
            }
            (self.low, self.looked) = (usize::MAX, 0);
        }
        let seq = if self.queue.contains_key(&next) {
            Some(next)
        } else if self.queue.len() >= GIVE_UP_AFTER {
            // The one we want is not coming
            self.queue.keys().next().copied()
        } else {
            None
        };
        match seq.and_then(|s| self.queue.remove(&s).map(|i| (s, i))) {
            Some((s, (input, view))) => {
                self.next_seq = Some(s + 1);
                self.applied_seq = s;
                self.last_input = input;
                self.last_view = view;
                self.starved = 0;
                (input, view)
            }
            None => {
                self.next_seq = Some(next);
                missing(self)
            }
        }
    }
}

pub struct Server {
    pub sim: Sim,
    setup: Setup,
    build: String,
    /// Where new players start, in turn
    spawns: Vec<V3>,
    spawned: usize,
    remotes: Vec<Remote>,
    pub tick: u32,
    next_tick_at: Option<f64>,
    /// Events not everyone has confirmed: the tick, the number, what
    events: VecDeque<(u32, u32, Event)>,
    next_event: u32,
    snapshot_every: u32,
    /// The game does not move until this many players have loaded (0: it does not wait)
    waits_for: usize,
    /// Why the game stands still, oldest first: each player's open menu and lost controller (par+: splitscreen)
    pauses: Vec<Pause>,
    /// Whether a shot is judged against where the others were when the shooter saw them, and
    /// how far back at most (ticks)
    lag_compensation: bool,
    /// What the game is said to be to a search of the local network, when it is said at all
    listing: Option<lan::Listing>,
    /// The mods this server's game reads, in order
    mods: Vec<String>,
    max_rewind: f32,
    /// How many snapshots have been sent, and how many bytes they came to
    pub snapshots_sent: u64,
    pub snapshot_bytes: u64,
    /// Snapshots too big for a datagram, sent in parts
    pub snapshots_split: u64,
    recorder: Option<ServerRecorder>,
    /// Where the rounds are, and when (tick) the phase ends by the clock
    round: RoundState,
    until: Option<u32>,
    /// A round's time limit (seconds), or none
    time_limit: Option<f32>,
    /// Whether the countdown began by itself. Players can cancel it by changing ready or side.
    auto_countdown: bool,
    /// Who is playing the round under way
    seats: Vec<Seat>,
    /// Every round played
    pub records: Vec<RoundRecord>,
    /// Lines for the server's log from the rounds
    news: Vec<Event>,
    /// What players have said since the last tick, to go out with the next one's events
    chat: Vec<Event>,
    /// The key that makes whoever joins with it the host, if there is one. A hosted game is
    /// the host's: it ends without them.
    host_key: Option<u64>,
    hosted: bool,
    /// Whether the host has joined yet, and when (seconds) the server began
    host_came: bool,
    began: Option<f64>,
    /// How long (seconds) a hosted game waits for its host (`HOST_WAIT`)
    host_wait: f64,
    /// Why the game is over, once it is
    ended: Option<String>,
    /// Goes up with each new lobby, countdown or results screen. Lobby commands made for an
    /// older one are dropped. An automatic countdown keeps the lobby's (`Session::generation`).
    generation: u32,
    /// Which of the setup's base pairs the sides start from
    base_pair: u8,
    /// The session as last recorded
    recorded: Option<Session>,
    /// The last round's results, from its end until the lobby
    results: Option<RoundResults>,
    /// A split-screen hunt (`set_couch`), and whether its players asked for another like it
    couch: bool,
    again: bool,
    /// Why the game ends at this tick's end
    ending: Option<&'static str>,
    /// The hunt as it stood when it ended (`hunt_record`)
    record: Option<Results>,
    /// The AI's men of a game with seats, each team led by its player, whose places are the first `players`
    /// (par+: splitscreen)
    squad: Option<Squad>,
    players: usize,
    /// The men past those places a player went on as
    went_on: Vec<usize>,
    /// The players' places nobody came for: the AI had their men from the start
    never_came: Vec<usize>,
    /// The record of the game kept on disk, when one is asked for (`log_to`)
    log: Option<Box<RoundLog>>,
}

impl Server {
    pub fn new(sim: Sim, setup: Setup, build: &str, spawns: Vec<V3>) -> Server {
        assert!(!spawns.is_empty(), "players need somewhere to start");
        let mut sim = sim;
        sim.spawns = spawns.clone();
        let base_pair = setup.base_pairs.iter().position(|p| p.bases == setup.bases).unwrap_or(0) as u8;
        Server {
            sim, setup, build: build.to_string(), spawns, spawned: 0, remotes: Vec::new(), tick: 0, next_tick_at: None, events: VecDeque::new(), next_event: 1,
            snapshot_every: SNAPSHOT_EVERY, lag_compensation: true, waits_for: 0, pauses: Vec::new(), listing: None, mods: Vec::new(), max_rewind: MAX_REWIND / TICK, snapshots_sent: 0, snapshot_bytes: 0, snapshots_split: 0, recorder: None,
            round: RoundState::default(), until: None, time_limit: Some(ROUND_TIME), auto_countdown: false, seats: Vec::new(), records: Vec::new(), news: Vec::new(), chat: Vec::new(),
            host_key: None, hosted: false, host_came: false, began: None, host_wait: HOST_WAIT, ended: None, generation: 0, base_pair, recorded: None,
            results: None, couch: false, again: false, ending: None, record: None, squad: None, players: 0, went_on: Vec::new(), never_came: Vec::new(), log: None,
        }
    }

    /// A terrorist hunt for the players of one screen: anyone may pause it, it is over when no terrorist is left, and then
    /// they see how they did until they ask for another or for no more (par+: splitscreen)
    pub fn set_couch(&mut self) {
        self.couch = true;
    }

    /// Does while the game loads what the first tick would otherwise do
    pub fn make_ready(&mut self) {
        // (the terrorists' walk grid goes by where the players stand, which only a game with seats says this early)
        // A match on tape is played back with no such call, by the grid its first tick makes: a recorded one makes it there
        if !self.sim.seats.is_empty() && self.recorder.is_none() {
            self.sim.ready_nav();
            self.sim.walk_the_ready_grid();
        }
        if let Some(squad) = self.squad.as_mut() {
            squad.ready_tactical(&self.sim);
        }
    }

    /// The AI plays the men of the seats past the first `players`, and `squad` has them in it already (`seats::raise`)
    pub fn set_squad(&mut self, squad: Squad, players: usize) {
        (self.squad, self.players) = (Some(squad), players);
    }

    /// Keeps a record of the game in `path`, for reading afterwards (`roundlog`): it changes nothing in the game
    pub fn log_to(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        self.log = Some(Box::new(RoundLog::create(path)?));
        self.sim.trace_on = true;
        Ok(())
    }

    /// Waits until the record is on disk
    pub fn flush_log(&mut self) {
        if let Some(log) = self.log.as_mut() {
            log.flush();
        }
    }

    /// The men the AI plays, and who leads them

    pub fn squad(&self) -> Option<&Squad> {
        self.squad.as_ref()
    }

    /// Whether the game ended because its players want another like it
    pub fn again(&self) -> bool {
        self.again
    }

    /// The split-screen commands. Whether it was done
    fn couch_command(&mut self, i: usize, command: &LobbyCommand) -> bool {
        let place = self.remotes[i].with.place;
        let playing = self.round.phase == Phase::Open;
        match command {
            LobbyCommand::Pause if playing => self.hold(Pause::Menu(place)),
            LobbyCommand::PadLost if playing => self.hold(Pause::PadLost(place)),
            LobbyCommand::Resume => self.let_go(|p| p == Pause::Menu(place)),
            LobbyCommand::PadBack => self.let_go(|p| p == Pause::PadLost(place)),
            // The first answer counts
            LobbyCommand::Again | LobbyCommand::EndHunt if self.ending.is_some() => return false,
            // Another go is asked for while the hunt is played; one that has been decided ends
            LobbyCommand::Again if playing => {
                self.again = true;
                self.ending = Some("another hunt");
            }
            LobbyCommand::EndHunt => self.ending = Some("the hunt was ended"),
            _ => return false,
        }
        true
    }

    /// An order of the player in `slot` to the team he leads. Whether anyone took it
    fn order(&mut self, slot: usize, order: Command, aim: Option<(f32, f32)>, tap: Option<crate::gesture::TapKind>) -> bool {
        // Men change by a fall alone, and nobody watches another's team
        let changes = matches!(order, Command::Next | Command::TeamNext | Command::TeamPrev | Command::Observe);
        let down = self.sim.players[slot].respawn_at.is_some();
        if changes || down || self.round.phase != Phase::Open || self.round.paused.is_some() || self.sim.opened.is_none() {
            return false;
        }
        self.squad.as_mut().is_some_and(|squad| squad.command_by(&mut self.sim, slot, order, aim, tap) != "none")
    }

    /// The window of the player in `place` of a split screen has closed or crashed: he is not waited for
    pub fn gone(&mut self, place: u8) {
        if let Some(i) = self.remotes.iter().position(|r| self.couch && r.with.place == place) {
            let r = self.remotes.remove(i);
            self.drop_player(r.slot, r.with.place);
        }
    }

    /// The game stands still for one more reason
    fn hold(&mut self, why: Pause) {
        if !self.pauses.contains(&why) {
            self.pauses.push(why);
        }
        self.show_pause();
    }

    /// The reasons `ended` names are gone. The game goes on once none is left
    fn let_go(&mut self, ended: impl Fn(Pause) -> bool) {
        self.pauses.retain(|p| !ended(*p));
        self.show_pause();
    }

    /// The reason everyone is told: a lost controller before an open menu, the oldest of each first
    fn show_pause(&mut self) {
        let why = self.pauses.iter().find(|p| matches!(p, Pause::PadLost(_))).or(self.pauses.first()).copied();
        // Kept by the player's place, which stays his, and told by the man he plays now
        let man = |place: u8| self.remotes.iter().find(|r| r.with.place == place).map_or(place, |r| r.slot as u8);
        self.round.paused = why.map(|p| match p {
            Pause::Menu(place) => Pause::Menu(man(place)),
            Pause::PadLost(place) => Pause::PadLost(man(place)),
        });
    }

    /// Whoever joins with `key` is the host, unless it is 0. With `hosted`, the game is theirs:
    /// it ends when they leave, or if they have not come `HOST_WAIT` seconds after it began.
    pub fn set_host_key(&mut self, key: u64, hosted: bool) {
        self.host_key = (key != 0).then_some(key);
        self.hosted = hosted && key != 0;
    }

    /// Wait this long (seconds) for the host of a hosted game, not `HOST_WAIT`
    pub fn set_host_wait(&mut self, seconds: f64) {
        self.host_wait = seconds;
    }

    /// Why the game is over, once it is: the server has sent everyone away
    pub fn ended(&self) -> Option<&str> {
        self.ended.as_deref()
    }

    /// The session's settings, as every snapshot says
    pub fn session(&self) -> Session {
        Session {
            generation: self.generation,
            host: self.remotes.iter().find(|r| r.host).map(|r| r.slot as u8),
            time_limit: self.time_limit.map(|t| t.round().clamp(1.0, u16::MAX as f32) as u16),
            friendly_fire: self.sim.friendly_fire,
            base_pair: self.base_pair,
            auto_countdown: self.auto_countdown,
        }
    }

    /// Play in rounds, each player with one life a round, from the lobby. Before anyone joins,
    /// and before `record`.
    pub fn play_rounds(&mut self) {
        assert!(self.remotes.is_empty() && self.recorder.is_none(), "rounds are set before the game begins");
        self.setup.respawn = false;
        self.sim.respawn = false;
        self.set_phase(Phase::Lobby, None);
    }

    /// Where the rounds are
    pub fn round(&self) -> RoundState {
        self.round
    }

    /// Change the time limit (seconds, or none). Only in the lobby: once the countdown starts,
    /// the session is locked. Says whether it changed.
    pub fn set_time_limit(&mut self, seconds: Option<f32>) -> bool {
        let open = matches!(self.round.phase, Phase::Open | Phase::Lobby);
        if open {
            self.time_limit = seconds;
        }
        open
    }

    /// Turn friendly fire on or off, only in the lobby as `set_time_limit`
    pub fn set_friendly_fire(&mut self, on: bool) -> bool {
        let open = matches!(self.round.phase, Phase::Open | Phase::Lobby);
        if open && self.sim.friendly_fire != on {
            self.setup.friendly_fire = on;
            self.sim.friendly_fire = on;
            if let Some(rec) = self.recorder.as_mut() {
                rec.changed(Change::FriendlyFire(on));
            }
        }
        open
    }

    /// Start the sides from pair `i` of the setup's base pairs, from the next round. Only in the
    /// lobby, as `set_time_limit`.
    pub fn set_base_pair(&mut self, i: u8) -> bool {
        let open = matches!(self.round.phase, Phase::Open | Phase::Lobby);
        let Some(pair) = self.setup.base_pairs.get(i as usize).filter(|_| open) else { return false };
        if i != self.base_pair {
            self.setup.bases = pair.bases.clone();
            self.sim.bases = pair.bases.clone();
            self.base_pair = i;
            if let Some(rec) = self.recorder.as_mut() {
                rec.changed(Change::Bases(i));
            }
        }
        true
    }

    /// Only the host can stop this countdown.
    pub fn start_countdown(&mut self) -> bool {
        self.begin_countdown(false)
    }

    /// Clears everyone's ready so the countdown does not start again at once.
    pub fn stop_countdown(&mut self) -> bool {
        if self.round.phase != Phase::Countdown {
            return false;
        }
        for r in &mut self.remotes {
            r.ready = false;
        }
        self.say("the countdown was stopped".to_string());
        self.set_phase(Phase::Lobby, None);
        true
    }

    fn begin_countdown(&mut self, auto: bool) -> bool {
        if self.round.phase != Phase::Lobby {
            return false;
        }
        let why = if auto { "everyone is ready: " } else { "" };
        self.say(format!("{why}starting round {} in {COUNTDOWN:.0} seconds", self.round.number + 1));
        self.auto_countdown = auto;
        self.set_phase(Phase::Countdown, Some(COUNTDOWN));
        true
    }

    fn all_ready(&self) -> bool {
        self.remotes.iter().all(|r| r.ready) && teams(&self.sim, false).len() >= 2
    }

    /// Send snapshots this many times a second (the nearest the 60 ticks a second allow)
    pub fn set_snapshot_rate(&mut self, hz: f32) {
        self.snapshot_every = ((1.0 / TICK) / hz.max(1.0)).round().max(1.0) as u32;
    }

    /// Judge shots against where the others were when the shooter saw them (the default), or
    /// where they are now
    pub fn set_lag_compensation(&mut self, on: bool) {
        self.lag_compensation = on;
    }

    /// Record the match from here, which must be before it has begun
    pub fn record(&mut self) {
        assert!(self.tick == 0 && self.remotes.is_empty(), "a match is recorded from its start");
        let mut rec = ServerRecorder::new(&self.build, self.setup.clone(), self.spawns.clone(), crate::recording::RuleFlags::of_sim(&self.sim));
        // Waiting in the lobby already
        if self.sim.frozen {
            rec.changed(Change::Frozen(true));
        }
        self.recorder = Some(rec);
    }

    /// The match so far, if it is being recorded
    pub fn recording(&self) -> Option<ServerRecording> {
        self.recorder.as_ref().map(|r| r.recording(&self.sim))
    }

    /// Judge shots against where the others were at most this many seconds back
    pub fn set_max_rewind(&mut self, seconds: f32) {
        self.max_rewind = seconds / TICK;
    }

    /// The mods the game reads, which a player's must match
    pub fn set_mods(&mut self, mods: Vec<String>) {
        self.mods = mods;
    }

    /// Say what the game is to whoever on the local network asks (`net::lan`): a hosted game's server does
    pub fn set_listing(&mut self, kind: lan::Kind, level: &str, places: usize) {
        let id = crate::net::host::new_key();
        self.listing = Some(lan::Listing { id, kind, level: level.to_string(), players: 0, places: places.min(u8::MAX as usize) as u8, build: self.build.clone(), ..Default::default() });
    }

    /// The answer to a search's question, for one on the local network
    fn answer_search(&self, from: Addr, bytes: &[u8], link: &mut impl Link) {
        let (Some(listing), Some(nonce)) = (&self.listing, lan::asked(bytes)) else { return };
        if link.is_local(from) {
            let players = self.players().min(u8::MAX as usize) as u8;
            let host = self.remotes.iter().find(|r| r.host).map_or_else(String::new, |r| r.name.clone());
            let now = lan::Listing { players, host, mods: self.mods.clone(), mod_count: self.mods.len().min(u8::MAX as usize) as u8, ..listing.clone() };
            link.send(from, &lan::answer(nonce, &now));
        }
    }

    pub fn players(&self) -> usize {
        self.remotes.len()
    }

    /// Who the player of `slot` came with
    pub fn place_of(&self, slot: usize) -> Option<PartyPlace> {
        self.remotes.iter().find(|r| r.slot == slot).map(|r| r.with)
    }

    /// Hold the game still until this many players have loaded it and sent an input, or for as long as one may take to
    /// load: the first ones in are not shot while the others still load (par+: splitscreen)
    pub fn wait_for(&mut self, players: usize) {
        self.waits_for = players;
    }

    /// Everything that has arrived is dealt with, and the game runs for as many ticks as `now`
    /// has brought. Returns what happened in them, for the server's own log.
    pub fn update(&mut self, now: f64, link: &mut impl Link) -> Vec<Event> {
        if self.ended.is_some() {
            return std::mem::take(&mut self.news);
        }
        self.began.get_or_insert(now);
        while let Some((from, bytes)) = link.recv() {
            match ToServer::decode(&bytes) {
                Ok(msg) => self.receive(now, from, msg, link),
                Err(_) => self.answer_search(from, &bytes, link),
            }
        }

        let mut log = std::mem::take(&mut self.news);
        let next = self.next_tick_at.get_or_insert(now);
        // A long stall is not made up for
        if now - *next > TICK as f64 * MAX_CATCH_UP as f64 {
            *next = now;
        }
        let mut ran = 0;
        while now >= self.next_tick_at.unwrap() && ran < MAX_CATCH_UP && self.ended.is_none() {
            self.next_tick_at = Some(self.next_tick_at.unwrap() + TICK as f64);
            log.extend(self.step(now, link));
            ran += 1;
        }
        log
    }

    fn receive(&mut self, now: f64, from: Addr, msg: ToServer, link: &mut impl Link) {
        match msg {
            ToServer::Connect { token, build, side: wish, key, name, with } => {
                if let Some(r) = self.remotes.iter().find(|r| r.addr == from) {
                    // It did not hear us the first time
                    if r.token == token {
                        self.accept(link, from, token, r.slot);
                    }
                    return;
                }
                if build != self.build {
                    let reason = format!("{} {}, and you have {build}", lan::OTHER_BUILD, self.build);
                    link.send(from, &ToClient::Refuse { token, reason }.encode().0);
                    return;
                }
                // Two alone on their PCs may have picked the same number: the later gets one nobody has
                let party_free = |party: u32| !self.remotes.iter().any(|r| r.with.party == party);
                let with = if with == PartyPlace::alone(token) && !party_free(token) {
                    PartyPlace::alone((0..).find(|&p| party_free(p)).unwrap_or(token))
                } else {
                    with
                };
                if self.remotes.iter().any(|r| r.with == with) {
                    link.send(from, &ToClient::Refuse { token, reason: "that place is taken".to_string() }.encode().0);
                    return;
                }
                if self.couch && self.sim.opened.is_some() {
                    link.send(from, &ToClient::Refuse { token, reason: "the hunt has begun".to_string() }.encode().0);
                    return;
                }
                // In a team game, their side and its base
                let side = self.side_for(wish, with);
                let spawn = side.and_then(|s| self.sim.start_for(s)).unwrap_or(self.spawns[self.spawned % self.spawns.len()]);
                // In a game with seats a player's place is his slot, so that every machine knows whose kit is whose
                let seat = with.place as usize;
                let given = if self.sim.seats.is_empty() { self.sim.add_player(spawn) } else { self.sim.seat_player(seat).then_some(seat) };
                let spawn = self.sim.seats.get(seat).map_or(spawn, |s| s.at);
                let Some(slot) = given else {
                    link.send(from, &ToClient::Refuse { token, reason: "the game is full".to_string() }.encode().0);
                    return;
                };
                self.sim.players[slot].side = side;
                self.spawned += 1;
                // Their name, unlike any other here
                let taken: Vec<&str> = self.remotes.iter().map(|r| r.name.as_str()).collect();
                let name = player_name(&name, slot, &taken);
                let who = self.sim.occupant(slot);
                self.sim.names.push((who, name.clone()));
                if let Some(rec) = self.recorder.as_mut() {
                    rec.joined(slot, spawn, side, &name);
                }
                self.say(format!("player {slot} is {name}"));
                // Too late for the round under way: they wait for the next
                if matches!(self.round.phase, Phase::Loading | Phase::Hold | Phase::Live | Phase::Results | Phase::Debrief) {
                    self.sim.sit_out(slot);
                    if let Some(rec) = self.recorder.as_mut() {
                        rec.changed(Change::SatOut { slot: slot as u8 });
                    }
                }
                // One host at a time, and never without a key
                let host = self.host_key.is_some_and(|k| k == key) && !self.remotes.iter().any(|r| r.host);
                if host {
                    self.host_came = true;
                    self.say(format!("player {slot} is the host"));
                }
                self.remotes.push(Remote {
                    addr: from, token, with, slot, queue: BTreeMap::new(), next_seq: None, last_input: Input { run: true, ..Input::default() }, starved: 0, last_view: 0, low: usize::MAX, looked: 0,
                    applied_seq: 0, skip: None, event_ack: self.next_event - 1, in_flight: VecDeque::new(), heard: now, accepted: now, acked: 0, sent: VecDeque::new(), round: 0,
                    host, ready: false, lobby_seq: 0, joined: who.joined, name, continued: false, watches: false,
                });
                self.accept(link, from, token, slot);
            }
            ToServer::Lobby { token, seq, generation, command } => {
                let Some(i) = self.remotes.iter().position(|r| r.addr == from && r.token == token) else { return };
                self.remotes[i].heard = now;
                // Each is taken once, in order: the next after the last, and no other
                if self.remotes[i].lobby_seq.checked_add(1) != Some(seq) {
                    return;
                }
                self.remotes[i].lobby_seq = seq;
                let slot = self.remotes[i].slot;
                let took = self.lobby(i, generation, command.clone());
                let refused = if took { "" } else { ", refused" };
                self.say(format!("player {slot} asked for {command:?}{refused}"));
            }
            ToServer::Input { token, ack_snapshot, first_seq, view, round, slot, inputs } => {
                let Some(r) = self.remotes.iter_mut().find(|r| r.addr == from && r.token == token) else { return };
                r.heard = now;
                r.round = round;
                r.acked = r.acked.max(ack_snapshot);
                let count = inputs.len() as u32;
                for (i, input) in inputs.into_iter().enumerate() {
                    let seq = first_seq.wrapping_add(i as u32);
                    // The view moved on a tick for each input
                    let view = if view == 0 { 0 } else { view.saturating_sub((count - 1 - i as u32) * 16) };
                    // What he did before he knew that he plays another man moves nobody
                    let theirs = slot as usize == r.slot;
                    let (input, view) = if theirs { (input.from_client(self.sim.pvp), view) } else { (r.last_input.let_go(), 0) };
                    r.receive(seq, input, view);
                }
                while r.in_flight.front().is_some_and(|&(tick, _)| tick <= ack_snapshot) {
                    let (_, last) = r.in_flight.pop_front().unwrap();
                    r.event_ack = r.event_ack.max(last);
                }
            }
            ToServer::Leave { token } => {
                if let Some(i) = self.remotes.iter().position(|r| r.addr == from && r.token == token) {
                    let r = self.remotes.remove(i);
                    self.drop_player(r.slot, r.with.place);
                }
            }
        }
    }

    /// Do what a player asks for in the lobby, if they may. Says whether it was done.
    fn lobby(&mut self, i: usize, generation: u32, command: LobbyCommand) -> bool {
        let (slot, host) = (self.remotes[i].slot, self.remotes[i].host);
        let lobby = self.round.phase == Phase::Lobby;
        // Players can cancel an automatic countdown by changing ready or side.
        let open = lobby || (self.round.phase == Phase::Countdown && self.auto_countdown);
        // Made for another lobby, countdown or results than these. What is said is said whenever.
        if generation != self.generation && !matches!(command, LobbyCommand::Say(_)) {
            return false;
        }
        let debrief = self.round.phase == Phase::Debrief;
        match command {
            LobbyCommand::Pause | LobbyCommand::Resume | LobbyCommand::PadLost | LobbyCommand::PadBack | LobbyCommand::Again | LobbyCommand::EndHunt => self.couch && self.couch_command(i, &command),
            LobbyCommand::Order(order, aim, tap) => self.order(slot, order, aim, tap),
            // Not while a round is played: players use their voices then
            LobbyCommand::Say(_) if self.round.phase == Phase::Live => false,
            LobbyCommand::Say(text) => match chat_text(&text) {
                Some(text) => {
                    let dead = self.in_round() && self.sim.players[slot].respawn_at.is_some();
                    let name = self.sim.name_of(self.sim.occupant(slot));
                    self.chat.push(Event::Chat { player: slot, name, text, dead });
                    true
                }
                None => false,
            },
            LobbyCommand::Continue => {
                let first = debrief && !self.remotes[i].continued;
                self.remotes[i].continued |= first;
                first
            }
            LobbyCommand::ToLobby if host => {
                let ready = debrief && self.remotes[i].continued;
                if ready {
                    self.say("the host took everyone to the lobby".to_string());
                    self.set_phase(Phase::Lobby, None);
                }
                ready
            }
            LobbyCommand::Side(side) => {
                if !open || self.sim.bases.iter().any(Vec::is_empty) {
                    return false;
                }
                if self.sim.players[slot].side != Some(side) {
                    self.sim.players[slot].side = Some(side);
                    self.remotes[i].ready = false;
                    if let Some(rec) = self.recorder.as_mut() {
                        rec.changed(Change::Side { slot: slot as u8, side: Some(side) });
                    }
                }
                true
            }
            LobbyCommand::Ready(on) => {
                if open {
                    self.remotes[i].ready = on;
                }
                open
            }
            LobbyCommand::Start if host => lobby && teams(&self.sim, false).len() >= 2 && self.start_countdown(),
            LobbyCommand::Stop if host => self.stop_countdown(),
            LobbyCommand::TimeLimit(t) if host => lobby && self.set_time_limit(t.map(f32::from)),
            LobbyCommand::FriendlyFire(on) if host => lobby && self.set_friendly_fire(on),
            LobbyCommand::BasePair(n) if host => lobby && self.set_base_pair(n),
            _ => false,
        }
    }

    /// Whether a round is being played, from its loading to its end
    fn in_round(&self) -> bool {
        matches!(self.round.phase, Phase::Loading | Phase::Hold | Phase::Live)
    }

    /// The game is over: everyone is sent away, with why (`ended`)
    fn end(&mut self, why: &str, link: &mut impl Link) {
        // While its players are still in it
        self.record = self.record_hunt();
        for r in std::mem::take(&mut self.remotes) {
            link.send(r.addr, &ToClient::Goodbye { token: r.token, reason: why.to_string() }.encode().0);
            self.drop_player(r.slot, r.with.place);
        }
        self.ended = Some(why.to_string());
    }

    /// The side a player joining a team game goes on: the one they asked for, unless it has
    /// more players than the other, and else the smaller, Blue if they are even. With others in the game, one whose party
    /// is in already goes on its side; a party alone splits as its players ask (par+: splitscreen)
    fn side_for(&self, wish: Option<Side>, with: PartyPlace) -> Option<Side> {
        if self.sim.bases.iter().any(Vec::is_empty) {
            return None;
        }
        if let Some(mate) = self.remotes.iter().find(|r| r.with.party == with.party) {
            let alone = self.remotes.iter().all(|r| r.with.party == with.party);
            let side = if alone { wish } else { self.sim.players[mate.slot].side };
            if side.is_some() {
                return side;
            }
        }
        let on = |s: Side| self.sim.players.iter().filter(|p| p.active && p.side == Some(s)).count();
        match wish {
            Some(w) if on(w) <= on(w.other()) => Some(w),
            _ if on(Side::Gold) < on(Side::Blue) => Some(Side::Gold),
            _ => Some(Side::Blue),
        }
    }

    /// A player leaves. In a round they count as dead from now.
    fn drop_player(&mut self, slot: usize, place: u8) {
        // Whoever leaves takes his pause with him
        self.let_go(|p| p.place() == place);
        // The man he played stays, with his team
        if let Some(squad) = self.squad.as_mut().filter(|s| s.led_by(slot).is_some()) {
            squad.leave(&mut self.sim, slot);
            return;
        }
        self.sim.remove_player(slot);
        if let Some(rec) = self.recorder.as_mut() {
            rec.left(slot);
        }
        for seat in self.seats.iter_mut().filter(|s| s.slot == slot) {
            seat.present = false;
        }
    }

    fn say(&mut self, line: String) {
        self.news.push(Event::Log(format!("t={:.2} {line}", self.sim.time)));
    }

    /// Move to `phase`, for `seconds` if the clock ends it. Players are held unless the round
    /// is being played.
    fn set_phase(&mut self, phase: Phase, seconds: Option<f32>) {
        // Keep the generation between the lobby and an automatic countdown. Ready and side
        // commands stay valid.
        let same_screen = self.auto_countdown && matches!((self.round.phase, phase), (Phase::Lobby, Phase::Countdown) | (Phase::Countdown, Phase::Lobby));
        self.round.phase = phase;
        if phase != Phase::Countdown {
            self.auto_countdown = false;
        }
        // A new lobby, countdown or results screen: commands made for the last are stale
        if matches!(phase, Phase::Lobby | Phase::Countdown | Phase::Debrief) && !same_screen {
            match self.generation.checked_add(1) {
                Some(g) => self.generation = g,
                None => self.ended = Some("the session ran out of numbers".to_string()),
            }
        }
        // The lobby has no results, and asks everyone to continue again next time
        if phase == Phase::Lobby {
            self.results = None;
            for r in &mut self.remotes {
                r.continued = false;
            }
        }
        self.until = seconds.map(|s| self.tick + (s / TICK).round() as u32);
        self.round.ends = seconds.map(|s| self.sim.time + s);
        if self.sim.frozen != phase.frozen() {
            self.sim.frozen = phase.frozen();
            if let Some(rec) = self.recorder.as_mut() {
                rec.changed(Change::Frozen(phase.frozen()));
            }
        }
    }

    fn timed_out(&self) -> bool {
        self.until.is_some_and(|t| self.tick >= t)
    }

    /// The rounds move on, once a tick
    fn run_rounds(&mut self, link: &mut impl Link) {
        match self.round.phase {
            Phase::Open => {
                let up = self.sim.npcs.iter().filter(|n| n.still_up()).count();
                if self.couch && self.waits_for == 0 && up == 0 {
                    self.end_round(Outcome::HuntWon, "no terrorist is left".to_string());
                } else if self.squad.is_some() && self.sim.opened.is_some() && self.sim.players.iter().all(|p| !p.active || p.respawn_at.is_some()) {
                    self.end_round(Outcome::HuntLost, "every man is down".to_string());
                }
            }
            Phase::Lobby => {
                if self.all_ready() {
                    self.begin_countdown(true);
                }
            }
            Phase::Countdown if self.auto_countdown && !self.all_ready() => {
                let why = match self.remotes.iter().find(|r| !r.ready) {
                    Some(r) => format!("player {} is not ready", r.slot),
                    None => "a side has no one".to_string(),
                };
                self.say(format!("{why}: the countdown was stopped"));
                self.set_phase(Phase::Lobby, None);
            }
            Phase::Countdown => {
                if self.timed_out() {
                    self.begin_round();
                }
            }
            Phase::Loading => {
                let number = self.round.number;
                let seated = |r: &Remote, seats: &[Seat]| seats.iter().any(|s| s.slot == r.slot && s.present);
                if self.timed_out() {
                    // Those still loading are dropped, and the round goes on without them
                    let slow: Vec<usize> = (0..self.remotes.len()).rev().filter(|&i| seated(&self.remotes[i], &self.seats) && self.remotes[i].round != number).collect();
                    for i in slow {
                        let r = self.remotes.remove(i);
                        link.send(r.addr, &ToClient::Goodbye { token: r.token, reason: "you took too long to load the round".to_string() }.encode().0);
                        self.say(format!("player {} took too long to load and was dropped", r.slot));
                        self.drop_player(r.slot, r.with.place);
                    }
                }
                if self.remotes.iter().all(|r| !seated(r, &self.seats) || r.round == number) {
                    self.set_phase(Phase::Hold, Some(RELEASE_AFTER));
                }
            }
            Phase::Hold => {
                if self.timed_out() {
                    self.release();
                }
            }
            Phase::Live => {
                if self.timed_out() {
                    self.end_round(Outcome::Draw, "the time ran out".to_string());
                } else if let Some(outcome) = judge(&self.sim) {
                    let why = match outcome {
                        Outcome::Won(s) => format!("{s:?} is the last side standing"),
                        Outcome::Survived(p) => format!("player {p} is the last one standing"),
                        _ => "no one is left".to_string(),
                    };
                    self.end_round(outcome, why);
                }
            }
            Phase::Results => {
                if self.timed_out() {
                    // A split screen's hunt is over: its results are the launcher's to show
                    if self.couch {
                        self.ending = Some("the hunt is over");
                    } else {
                        self.set_phase(Phase::Debrief, Some(DEBRIEF_WAIT));
                    }
                }
            }
            Phase::Debrief => {
                // Waiting for those who played the round and are still here
                let waited = |r: &Remote| self.sim.round.iter().any(|p| !p.left && p.who.slot == r.slot && p.who.joined == r.joined);
                let done = self.remotes.iter().filter(|r| waited(r)).all(|r| r.continued);
                if done || self.timed_out() {
                    self.say(if done { "everyone has continued" } else { "not everyone continued in time" }.to_string());
                    self.set_phase(Phase::Lobby, None);
                }
            }
        }
    }

    /// A new round: everyone back at the start, held until they have it
    pub(super) fn begin_round(&mut self) {
        self.round.number += 1;
        let seed = self.setup.seed ^ (self.round.number as u64).wrapping_mul(0x9e3779b97f4a7c15);
        self.sim.new_round(seed);
        if let Some(squad) = self.squad.as_mut() {
            squad.new_round();
        }
        // A client not yet told of the last round's cracks and broken panes must not lay them on this one's
        self.events.retain(|(.., e)| !matches!(e, Event::Glass { .. } | Event::Crack { .. }));
        if let Some(rec) = self.recorder.as_mut() {
            rec.changed(Change::Round { seed });
        }
        self.seats = self.sim.players.iter().enumerate().filter(|(_, p)| p.active).map(|(slot, p)| Seat { slot, side: p.side, present: true }).collect();
        // Each round asks again
        for r in &mut self.remotes {
            r.ready = false;
        }
        self.say(format!("round {} is loading", self.round.number));
        self.set_phase(Phase::Loading, Some(LOAD_TIMEOUT));
    }

    /// Everyone has the round: let them go, unless a side has no one left to play it
    fn release(&mut self) {
        if teams(&self.sim, false).len() < 2 {
            let why = match self.sim.bases.iter().all(|b| !b.is_empty()) {
                true => Side::BOTH.iter().filter(|&&s| !self.seats.iter().any(|seat| seat.present && seat.side == Some(s))).map(|s| format!("{s:?}")).collect::<Vec<_>>().join(" and ") + " had no one",
                false => "there was no one to play against".to_string(),
            };
            self.end_round(Outcome::CalledOff, why);
            return;
        }
        self.say(format!("round {} is under way", self.round.number));
        self.set_phase(Phase::Live, self.time_limit);
        // What players do counts from now
        self.sim.open_round();
        if let Some(rec) = self.recorder.as_mut() {
            rec.changed(Change::Counting(true));
        }
    }

    fn end_round(&mut self, outcome: Outcome, why: String) {
        if let Outcome::Won(s) = outcome {
            self.round.wins[s.index()] += 1;
        }
        self.round.last = Some(outcome);
        let verdict = match outcome {
            Outcome::Won(s) => format!("{s:?} wins"),
            Outcome::Survived(p) => format!("player {p} wins"),
            Outcome::Draw => "everybody lost".to_string(),
            Outcome::CalledOff => "it is called off".to_string(),
            Outcome::HuntWon => "the hunt is won".to_string(),
            Outcome::HuntLost => "the hunt is lost".to_string(),
        };
        self.say(format!("round {}: {verdict}, since {why}", self.round.number));
        self.records.push(RoundRecord { number: self.round.number, outcome, why, seats: self.seats.clone() });
        // Nothing counts from now, and the results are made once
        self.sim.close_round();
        let results = round_results(&self.sim, self.round.number, outcome);
        if let Some(rec) = self.recorder.as_mut() {
            rec.changed(Change::Counting(false));
            rec.changed(Change::Results(results.clone()));
        }
        self.results = Some(results);
        self.set_phase(Phase::Results, Some(RESULTS));
    }

    /// A split screen's hunt as the launcher shows it: how it ended and every man of it, the players' and the AI's, in the
    /// places' order. None before it is over, or when it never began. Which mission it was, its starter adds.
    /// par+: splitscreen
    pub fn hunt_record(&self) -> Option<&Results> {
        self.record.as_ref()
    }

    fn record_hunt(&self) -> Option<Results> {
        let begun = self.sim.opened.filter(|_| self.couch)?;
        let played: Vec<usize> = (0..self.players).filter(|s| !self.never_came.contains(s)).chain(self.went_on.iter().copied()).chain(self.remotes.iter().map(|r| r.slot)).collect();
        let slots: Vec<usize> = (0..self.setup.seats.len()).filter(|&s| self.sim.players.get(s).is_some_and(|p| p.active)).collect();
        let mut men: Vec<Man> = Vec::new();
        for &slot in &slots {
            let (seat, p) = (&self.setup.seats[slot], &self.sim.players[slot]);
            let man = Man::of_sim(&self.sim, slot, usize::MAX, false, &played);
            men.push(Man {
                actor: Some(seat.man.look.actor.clone()).filter(|a| !a.is_empty()),
                name: seat.man.name.clone(),
                team: seat.team,
                place: men.iter().filter(|m| m.team == seat.team).count() as u32 + 1,
                ai_end: if self.remotes.iter().any(|r| r.slot == slot) { AiEnd::Player } else { AiEnd::Squad },
                health: Health::of(p.respawn_at.is_some(), p.incapacitated, p.hp),
                ..man
            });
        }
        let all = self.sim.npcs.iter().filter(|n| n.terrorist);
        let total = all.clone().count() as u32;
        Some(Results {
            outcome: match self.round.last {
                Some(Outcome::HuntWon) => Ended::Complete,
                Some(_) => Ended::Failed,
                None => Ended::Aborted,
            },
            seconds: (self.sim.time - begun).max(0.0) as u32,
            terrorists: Terrorists { total, down: all.filter(|n| !n.still_up()).count() as u32, surrendered: self.sim.terrorists_surrendered() as u32 },
            extra: Some(Extra::of_sim(&self.sim, &slots, &[])),
            men,
            ..Results::default()
        })
    }

    /// The last round's results, while there are any
    pub fn results(&self) -> Option<&RoundResults> {
        self.results.as_ref()
    }

    fn accept(&self, link: &mut impl Link, to: Addr, token: u32, slot: usize) {
        let msg = ToClient::Accept { token, slot: slot as u8, tick: self.tick, setup: self.setup.clone(), mods: self.mods.clone() };
        // A level with many pairs of bases can make it too big for one datagram
        for d in split(ACCEPT_PARTS, msg.encode().0) {
            link.send(to, &d);
        }
    }

    /// Each player leads his team as the game begins, and the AI plays the man of one who never came
    fn lead_teams(&mut self) {
        let Some(squad) = self.squad.as_mut() else { return };
        for slot in 0..self.players {
            let Some(team) = self.sim.seats.get(slot).map(|s| s.team) else { continue };
            if self.remotes.iter().any(|r| r.slot == slot) {
                squad.lead(&mut self.sim, team, slot);
            } else if self.sim.seat_player(slot) {
                squad.join_ahead(&self.sim, team, slot);
                self.never_came.push(slot);
            }
        }
    }

    /// What a tick does to the men and the world: with men of the AI they think first, and a player who is down may go on as one of them
    fn play(&mut self, inputs: &[Input]) -> Vec<Event> {
        let Some(squad) = self.squad.as_mut() else { return self.sim.tick_seats(inputs, TICK) };
        let theirs: Vec<(usize, Input)> = self.remotes.iter().filter_map(|r| Some((r.slot, *inputs.get(r.slot)?))).collect();
        let mut events = squad.tick_led(&mut self.sim, &theirs);
        for slot in std::mem::take(&mut self.sim.asked_on) {
            let Some(r) = self.remotes.iter_mut().find(|r| r.slot == slot) else { continue };
            if let Some(to) = squad.go_on(&mut self.sim, slot) {
                r.go_on(to, &self.sim);
                self.went_on.push(to);
                self.sim.reset_zoom(to);
            }
        }
        let first = self.remotes.iter().min_by_key(|r| r.with.place).map(|r| r.slot);
        for (to, said) in squad.take_told(self.sim.time, first) {
            events.push(Event::Radio { to, said, sex: squad.sex_of(said.speaker), pitch: squad.pitch_of(said.speaker) });
        }
        for r in &mut self.remotes {
            let p = &self.sim.players[r.slot];
            if p.respawn_at.is_some() && self.sim.may_leave(r.slot) && p.message.1 <= self.sim.time {
                match squad.goes_on_as(&self.sim, r.slot) {
                    Some(name) => self.sim.announce(r.slot, &format!("PRESS USE TO GO ON AS {}", name.to_uppercase()), 1.0),
                    // Said once: from then on he watches the others
                    None if !r.watches => {
                        r.watches = true;
                        self.sim.announce(r.slot, "NO ONE IS LEFT TO GO ON AS", LAST_WORD);
                    }
                    None => {}
                }
            }
        }
        events
    }

    /// One tick of the game
    fn step(&mut self, now: f64, link: &mut impl Link) -> Vec<Event> {
        let mut inputs = vec![Input::default(); self.sim.players.len()];
        let mut rewind = vec![0.0; inputs.len()];
        for r in self.remotes.iter_mut() {
            let (input, view) = r.take();
            inputs[r.slot] = input;
            if self.lag_compensation && view > 0 {
                rewind[r.slot] = (self.tick as f32 - view as f32 / 16.0).clamp(0.0, self.max_rewind);
            }
        }
        let loaded = self.remotes.iter().filter(|r| r.next_seq.is_some()).count();
        // One of a split screen who is here and still loads is waited for: he is let go of after his own time
        let loading = self.couch && loaded < self.remotes.len();
        if self.waits_for > 0 && (loaded >= self.waits_for || !loading && self.began.is_some_and(|t| now - t > LOAD_TIMEOUT as f64)) {
            self.say(format!("the game goes on with {loaded} of the {} players waited for", self.waits_for));
            self.waits_for = 0;
        }
        // What the players do counts from the moment they can do it
        if self.couch && self.waits_for == 0 && self.sim.opened.is_none() {
            self.lead_teams();
            self.sim.count_alone();
            if let Some(rec) = self.recorder.as_mut() {
                rec.changed(Change::CountedAlone);
            }
        }
        let still = self.waits_for > 0 || self.round.paused.is_some();
        self.sim.rewind = rewind.clone();
        let fired_before = self.sim.fired.as_ref().map_or(0, Vec::len);
        let mut events = if still { Vec::new() } else { self.play(&inputs) };
        if let Some(log) = self.log.as_mut().filter(|_| !still) {
            log.tick(&mut self.sim, self.squad.as_mut(), 0);
        }
        events.append(&mut self.chat);
        if let Some(fired) = self.sim.fired.as_mut() {
            for f in &mut fired[fired_before..] {
                // The input the client sent for this tick, though it may never have come
                f.seq = self.remotes.iter().find(|r| r.slot == f.shooter).map_or(0, |r| r.applied_seq + r.starved);
            }
        }
        self.tick += 1;
        // A recording holds what was played, not the wait before it
        if let Some(rec) = self.recorder.as_mut().filter(|_| !still) {
            rec.ticked(&inputs, &rewind, &self.sim);
        }
        for e in &events {
            self.events.push_back((self.tick, self.next_event, e.clone()));
            self.next_event += 1;
        }
        while self.events.front().is_some_and(|(t, _, _)| self.tick - t > EVENT_MEMORY) {
            self.events.pop_front();
        }

        // Anyone who has gone quiet is gone
        let gone: Vec<usize> = self.remotes.iter().enumerate().filter(|(_, r)| {
            if r.next_seq.is_none() { now - r.accepted > LOAD_TIMEOUT as f64 }
            else { now - r.heard > if self.couch { COUCH_TIMEOUT } else { TIMEOUT } }
        }).map(|(i, _)| i).collect();
        for i in gone.into_iter().rev() {
            let r = self.remotes.remove(i);
            self.drop_player(r.slot, r.with.place);
        }
        self.run_rounds(link);
        if let Some(why) = self.ending {
            self.end(why, link);
        }
        // A hosted game is over when its host has gone, or never came
        if self.hosted && self.ended.is_none() {
            if self.host_came && !self.remotes.iter().any(|r| r.host) {
                self.end("the host left", link);
            } else if !self.host_came && self.began.is_some_and(|t| now - t > self.host_wait) {
                self.end("the host never came", link);
            }
        }
        let session = self.session();
        if let Some(rec) = self.recorder.as_mut().filter(|_| self.recorded != Some(session)) {
            rec.changed(Change::Session(session));
            self.recorded = Some(session);
        }

        if self.tick % self.snapshot_every == 0 {
            for i in 0..self.remotes.len() {
                self.send_snapshot(i, link);
            }
        }
        events
    }

    fn send_snapshot(&mut self, i: usize, link: &mut impl Link) {
        let r = &self.remotes[i];
        let mut snap = Snapshot::capture(&self.sim, self.tick, r.slot, r.applied_seq);
        snap.round = self.round;
        snap.session = self.session();
        snap.lobby_ack = r.lobby_seq;
        snap.results = self.results.clone();
        snap.team = self.squad.as_ref().filter(|s| s.led_by(r.slot).is_some()).map(|s| TeamView::of(&self.sim, s, r.slot));
        for p in &mut snap.players {
            p.ready = self.remotes.iter().any(|q| q.slot == p.slot as usize && q.ready);
            p.continued = self.remotes.iter().any(|q| q.slot == p.slot as usize && q.continued);
            p.name = self.sim.name_of(crate::sim::Occupant { slot: p.slot as usize, joined: p.joined });
        }
        let stored = snap.clone();
        // The living in a round do not hear the dead
        let deaf = self.in_round() && self.sim.players[r.slot].respawn_at.is_none();
        snap.events = self.events.iter()
            .filter(|(_, id, e)| *id > r.event_ack && !(deaf && matches!(e, Event::Chat { dead: true, .. })) && !matches!(e, Event::Radio { to, .. } if *to != r.slot))
            .map(|(_, id, e)| (*id, e.clone()))
            .collect();
        let ids: Vec<u32> = snap.events.iter().map(|(id, _)| *id).collect();
        // What the client is known to have is what this one is told as the difference from,
        // if it is of the same round: a new round puts back what only ever changes one way
        let base = r.sent.iter().find(|s| r.acked > 0 && s.tick == r.acked && s.round.number == snap.round.number);
        let (bytes, sent) = ToClient::Snapshot(snap).encode_against(base);
        self.snapshots_sent += 1;
        self.snapshot_bytes += bytes.len() as u64;
        let datagrams = split(self.tick, bytes);
        if datagrams.len() > 1 {
            self.snapshots_split += 1;
        }
        for d in &datagrams {
            link.send(r.addr, d);
        }
        let r = &mut self.remotes[i];
        r.sent.push_back(stored);
        while r.sent.len() > REMEMBERED {
            r.sent.pop_front();
        }
        if sent > 0 {
            r.in_flight.push_back((self.tick, ids[sent - 1]));
            while r.in_flight.len() > 64 {
                r.in_flight.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod catch_up_tests {
    use super::*;

    /// A client whose inputs 1 on wait, steadily ahead, so that one is skipped at this tick
    fn ahead(inputs: &[Input]) -> Remote {
        Remote {
            addr: 1, token: 0, with: PartyPlace::alone(0), slot: 0,
            queue: inputs.iter().enumerate().map(|(n, &i)| (n as u32 + 1, (i, 0))).collect(),
            next_seq: Some(1), last_input: Input::default(), starved: 0, last_view: 0, low: SPARE, looked: SETTLE - 1,
            applied_seq: 0, skip: None, event_ack: 0, in_flight: VecDeque::new(), heard: 0.0, accepted: 0.0, acked: 0, sent: VecDeque::new(),
            round: 0, host: false, ready: false, lobby_seq: 0, joined: 0, name: String::new(), continued: false, watches: false,
        }
    }

    /// An input that carries a door step is not the one skipped: it is used with its own look, and a later one goes
    #[test]
    fn an_input_with_a_door_step_is_not_the_one_skipped() {
        let at = |yaw: u16, door: i8, reload: bool| Input { yaw, door, reload, ..Input::default() };
        let mut r = ahead(&[at(10, 10, false), at(20, 0, true), at(30, 0, false), at(40, 0, false)]);
        let used: Vec<(u16, i8, bool)> = (0..3).map(|_| {
            let (i, _) = r.take();
            (i.yaw, i.door, i.reload)
        }).collect();
        assert_eq!(used, [(10, 10, false), (30, 0, true), (40, 0, false)]);
        assert_eq!(r.applied_seq, 4);
    }

    /// A packet sent again brings an input the server already has: what it did to it stands
    #[test]
    fn a_repeated_input_keeps_the_presses_carried_into_it() {
        let quiet = Input::default();
        let pressed = Input { select: crate::sim::SELECT_SECONDARY, reload: true, ..Input::default() };
        // Input 1 moves a door, so 2 is the one skipped and 3 takes its presses
        let mut r = ahead(&[Input { door: 10, ..quiet }, pressed, quiet, quiet]);
        r.take();
        for (seq, input) in [(2, pressed), (3, quiet), (4, quiet)] {
            r.receive(seq, input, 0);
        }
        let (got, _) = r.take();
        assert_eq!((got.select, got.reload), (pressed.select, true));
    }

    /// A server made ready has the terrorists' grid before its first update
    #[test]
    fn a_server_made_ready_makes_no_walk_grid_in_its_first_tick() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let mut server = Server::new(sim, crate::net::lab::demo_setup(), "test", vec![[0.0; 3]]);
        let mind = crate::sim::terrorist::Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 5000.0, crate::sim::aim::MP5K, 30, 3);
        server.sim.npcs.push(crate::sim::characters::Npc { pos: [200.0, 90.0, -100.0], floor: 0.0, stance: Some(crate::mission::Stance::Stand), mind: Some(mind), ..Default::default() });
        server.sim.seats = vec![std::rc::Rc::new(crate::sim::dealt::Seated { at: [0.0; 3], yaw: 0.0, team: 1, load: Default::default(), actor: None })];
        let made = || crate::sim::nav::GRIDS_MADE.with(|n| n.get());
        let before = made();
        server.make_ready();
        assert_eq!(made() - before, 1);
        assert!(server.sim.seat_player(0));
        // (a man's first step moves where the first tick would grow it from)
        server.sim.npcs[0].pos[0] += 300.0;
        server.play(&vec![Input::default(); server.sim.players.len()]);
        assert_eq!(made() - before, 1);
    }

    /// A recorded match is played back by the grid its first tick makes, so the server leaves it to the first tick
    #[test]
    fn a_recorded_match_makes_its_walk_grid_in_its_first_tick() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let mut server = Server::new(sim, crate::net::lab::demo_setup(), "test", vec![[0.0; 3]]);
        server.sim.seats = vec![std::rc::Rc::new(crate::sim::dealt::Seated { at: [0.0; 3], yaw: 0.0, team: 1, load: Default::default(), actor: None })];
        let mind = crate::sim::terrorist::Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 5000.0, crate::sim::aim::MP5K, 30, 3);
        server.sim.npcs.push(crate::sim::characters::Npc { pos: [200.0, 90.0, -100.0], floor: 0.0, stance: Some(crate::mission::Stance::Stand), mind: Some(mind), ..Default::default() });
        server.record();
        let made = || crate::sim::nav::GRIDS_MADE.with(|n| n.get());
        let before = made();
        server.make_ready();
        assert_eq!(made() - before, 0);
    }

    #[test]
    fn a_new_round_holds_the_teams_fire_again() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let mut server = Server::new(sim, crate::net::lab::demo_setup(), "test", vec![[0.0; 3]]);
        server.set_squad(Squad::for_players(None), 0);
        server.begin_round();
        assert!(server.squad().unwrap().waits_for_players());
    }

    #[test]
    fn a_new_round_sends_no_glass_of_the_last() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let mut server = Server::new(sim, crate::net::lab::demo_setup(), "test", vec![[0.0; 3]]);
        let glass = Event::Glass { pane: 0, at: [0.0; 3], dir: [0.0, 0.0, 1.0], seed: 1, by: crate::glass::Strike::Bullet, damage: 4 };
        let crack = Event::Crack { pane: 0, at: [0.0; 3], dir: [0.0, 0.0, 1.0], by: crate::glass::Strike::Bullet };
        for (id, e) in [glass, crack, Event::Log("kept".into())].into_iter().enumerate() {
            server.events.push_back((0, id as u32 + 1, e));
        }
        server.begin_round();
        assert!(!server.events.iter().any(|(.., e)| matches!(e, Event::Glass { .. } | Event::Crack { .. })));
        assert!(server.events.iter().any(|(.., e)| *e == Event::Log("kept".into())));
    }
}
