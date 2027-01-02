//! A client: it sends the server what its player does, and keeps its own copy of the game up
//! to date from the server's snapshots.
//!
//! The copy is a `Sim` built from the same setup. Everything in it but the client's own player
//! is overwritten by what the server says. The player is moved at once by their own input, as
//! the server will move them, so that the game feels immediate: when a snapshot says where the
//! server had them, the inputs it has not yet used are played again from there.

use std::collections::VecDeque;

use crate::collision::Player;
use crate::net::animation::TELEPORT;
use crate::net::link::{Addr, Link};
use crate::net::meter::Meter;
use crate::net::proto::{INPUTS_PER_PACKET, LobbyCommand, PartyPlace, Parts, RoundResults, Session, Setup, Snapshot, ToClient, ToServer};
use crate::net::round::{Phase, RoundState};
use crate::sim::characters::{Gait, Npc};
use crate::sim::peek::Peek;
use crate::sim::{Event, Input, Side, Sim, TICK};
use crate::team_view::TeamView;

type V3 = [f32; 3];

/// A player as shown in one snapshot or interpolated between two snapshots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub slot: usize,
    pub feet: V3,
    pub look: (u16, u16),
    /// If they are dead, when (server time) they come back
    pub dead: Option<f32>,
    pub crouched: bool,
    pub peek: Option<Peek>,
    pub peek_state: crate::sim::peek::State,
    /// Occupant's join number, copied from `PlayerState::joined`.
    pub joined: u32,
}

/// A grenade in the air: who threw it, where it is, how far it has turned and its kind
/// (`GrenadeDef::wire_kind`), how a launcher's round looks, and which one it is (`ThrownSnap::id`)
pub type Flying = (u8, V3, f32, u8, Option<super::proto::RoundSnap>, u32);

/// A character's gesture and when it began, and how far its reload has got with whether it feeds a shell
pub type Act = (Option<(&'static str, f32)>, Option<(f32, bool)>);

/// What moves in the game, as it was in a snapshot or as it is shown: the other players, the
/// characters (position and facing in degrees) and the grenades
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// The server's clock at that moment
    pub time: f32,
    pub players: Vec<Seen>,
    pub npcs: Vec<(V3, f32)>,
    /// The leg clip each character plays (`Npc::legs`), as the snapshot had it
    pub legs: Vec<Option<&'static str>>,
    /// Whether each character walks, at what gait, and whether it takes aim, as the snapshot had it
    pub moves: Vec<(bool, Gait, bool)>,
    /// The gesture each character plays and how far its reload has got, with whether that is a shell
    pub acts: Vec<Act>,
    pub grenades: Vec<Flying>,
}

impl Frame {
    /// Character `i`, `now` being it as the newest snapshot has it, as it is to be drawn at this frame's moment;
    /// none when the frame has no place for it
    pub fn character(&self, i: usize, now: &Npc, clock: f32) -> Option<Npc> {
        let &(pos, yaw) = self.npcs.get(i)?;
        let mut moved = now.clone();
        (moved.pos[0], moved.pos[2], moved.yaw) = (pos[0], pos[2], yaw);
        // The clip of the same displayed moment as the place (the hit test stays at the server's newest time)
        moved.legs = self.legs.get(i).copied().flatten();
        if let Some(&(walking, gait, aiming)) = self.moves.get(i) {
            (moved.walking, moved.gait, moved.aiming) = (walking, gait, aiming);
        }
        // Nor do its gesture and reload run ahead. The gesture's start moves on by what the frame is behind `clock`, by which
        // it is drawn
        if let Some(&(gesture, reload)) = self.acts.get(i) {
            moved.gesture = gesture.map(|(motion, start)| (motion, start + (clock - self.time)));
            (moved.reload, moved.reload_shell) = (reload.map(|r| r.0), reload.is_some_and(|r| r.1));
        }
        Some(moved)
    }
}

/// How many snapshot intervals behind the newest snapshot other players are shown, so that
/// there is nearly always a later snapshot to be moving toward. At 60 snapshots a second they
/// stand still for want of one in 1% of frames at 100 ms, and never on the LAN.
pub const VIEW_DELAY: f64 = 1.5;

/// Number of snapshots retained as possible delta bases. Retains more than the server does so a
/// base chosen by the server is still available here.
const REMEMBERED: usize = 192;

/// The most snapshots kept to look back through
const HISTORY: usize = 48;

/// The furthest past the last event seen that a new one may be numbered: far more than a server makes before a client is lost
const MOST_EVENT_LEAP: u32 = 1 << 20;

/// How often (seconds) a client that is not in yet asks again
const RETRY: f64 = 0.25;

/// A server that has said nothing for this long (seconds) is lost
const TIMEOUT: f64 = 5.0;

/// How often (seconds) a lobby command is sent again until the server has it
const LOBBY_RESEND: f64 = 0.1;

/// The most lobby commands waiting to be sent. A click beyond them is dropped.
const LOBBY_QUEUE: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Waiting for the server to let us in
    Connecting,
    Connected,
    /// The server said no, and why
    Refused(String),
    /// The server went quiet
    Lost,
    /// The server sent us away, and why
    SentAway(String),
}

pub struct Client {
    server: Addr,
    token: u32,
    build: String,
    /// Reads the messages of the protocol before the fire mode was sent too (`accept_old_protocol`)
    old_protocol: bool,
    pub status: Status,
    setup: Option<Setup>,
    /// The host's active mods, as its welcome named them
    pub mods: Vec<String>,
    /// What the server says of the teams, when its men of the AI are with the players
    pub team: Option<TeamView>,
    slot: usize,
    /// The number of the next input
    seq: u32,
    /// The latest few inputs, sent again every time
    recent: VecDeque<(u32, Input)>,
    /// Inputs the server has not confirmed using
    pending: VecDeque<(u32, Input)>,
    /// The smoothed turning rate of the player's own spread after each input not yet acknowledged, and after the last
    /// that was: the inputs played again start from that one, as they did when first played
    turns: VecDeque<(u32, f32)>,
    acked_turn: f32,
    /// Whether the use key was held in the last input the server has used
    used: bool,
    /// The tick of the latest snapshot seen
    last_snapshot: u32,
    /// Events up to this number have been handled
    event_seen: u32,
    heard: f64,
    asked: f64,
    /// How far the last snapshot moved the player from where they were predicted to be
    pub correction: f32,
    /// Snapshots received
    pub snapshots: u32,
    /// The other players in the latest snapshots, by server tick
    history: VecDeque<(u32, Frame)>,
    /// Recent snapshots retained for decoding deltas. Events are excluded.
    received: VecDeque<Snapshot>,
    /// Messages that could not be read
    unread: Unread,
    /// Parts of snapshots too big for a datagram
    parts: Parts,
    /// The side the player would like, in a team game
    wish: Option<Side>,
    /// How many snapshot intervals behind the newest others are shown (`VIEW_DELAY`)
    view_delay: f64,
    /// Number of `view` calls.
    pub frames: u32,
    /// Number of `view` calls past the newest snapshot. Moving objects hold their state from that
    /// snapshot.
    pub starved: u32,
    /// What the server has sent, kept for a recording
    tape: Option<Vec<Vec<u8>>>,
    /// When (client time) the newest snapshot arrived
    arrived: f64,
    /// The server tick that other players are shown at, which runs at the pace of the clock
    view_tick: Option<f64>,
    view_at: f64,
    /// How the connection is doing, for the lag meter
    pub meter: Meter,
    /// Where the rounds are, as of the newest snapshot
    pub round: RoundState,
    /// While the round's game is still being built, the server is told of the round before,
    /// so that it waits
    pub loading: bool,
    /// The round the server is told the client has
    have: u16,
    /// The session's settings, and the players who have said ready, as of the newest snapshot
    pub session: Session,
    pub ready: Vec<usize>,
    /// Each slot's player's name and join number, as of the newest snapshot
    pub names: Vec<(usize, u32, String)>,
    /// The players who are done with the round's results, by slot and join number
    pub continued: Vec<(usize, u32)>,
    /// The last round's results, from its end until the lobby
    pub results: Option<RoundResults>,
    /// The name asked for (`player_name`); empty for one the server makes up
    name: String,
    /// The results screen (by its generation) this client has sent Continue for
    continued_in: Option<u32>,
    /// The party the player comes with, and his place in it
    with: PartyPlace,
    /// Makes us the host, if it is the server's key
    key: u64,
    /// Lobby commands not yet taken by the server, oldest first, with their numbers and the
    /// generation each was made in. Only the oldest is sent.
    lobby: VecDeque<(u32, u32, LobbyCommand)>,
    lobby_seq: u32,
    lobby_sent: f64,
    /// One of a split screen's windows, whose server is on this PC (`set_couch`)
    couch: bool,
    /// The last input sent while the game went on, whose look a pause keeps
    looked: Input,
    /// The use key has been held since the game stood still
    stale_use: bool,
}

impl Client {
    pub fn new(server: Addr, token: u32, build: &str) -> Client {
        Client {
            server, token, build: build.to_string(), old_protocol: false, status: Status::Connecting, setup: None, mods: Vec::new(), team: None, slot: 0, seq: 1,
            recent: VecDeque::new(), pending: VecDeque::new(), turns: VecDeque::new(), acked_turn: 0.0, used: false, last_snapshot: 0, event_seen: 0, heard: 0.0,
            asked: f64::NEG_INFINITY, correction: 0.0, snapshots: 0,
            history: VecDeque::new(), received: VecDeque::new(), parts: Parts::default(), unread: Unread::default(), wish: None, view_delay: VIEW_DELAY, frames: 0, starved: 0, tape: None, arrived: 0.0, view_tick: None, view_at: 0.0,
            meter: Meter::default(),
            round: RoundState::default(),
            loading: false,
            have: 0,
            session: Session::default(),
            ready: Vec::new(),
            with: PartyPlace::alone(token),
            key: 0,
            names: Vec::new(),
            continued: Vec::new(),
            results: None,
            name: String::new(),
            continued_in: None,
            lobby: VecDeque::new(),
            lobby_seq: 0,
            lobby_sent: f64::NEG_INFINITY,
            couch: false,
            looked: Input::default(),
            stale_use: false,
        }
    }

    /// One of a split screen's windows: its server, on this PC, is only gone after a long silence
    pub fn set_couch(&mut self) {
        self.couch = true;
    }

    /// What the server is asked, unless it was asked already and has not answered
    pub fn ask_once(&mut self, command: LobbyCommand) {
        if !self.lobby_waiting().any(|c| *c == command) {
            self.lobby(command);
        }
    }

    /// Reads the messages of the protocol before the fire mode was sent, as a replay of a client tape of format 9 or 10 must
    pub fn accept_old_protocol(&mut self) {
        self.old_protocol = true;
    }

    /// Join as one of the players of one PC
    pub fn come_with(&mut self, with: PartyPlace) {
        self.with = with;
    }

    /// Ask for this name on joining
    pub fn set_name(&mut self, name: &str) {
        self.name = name.to_string();
    }

    /// A player's name, now
    pub fn name_of(&self, slot: usize) -> String {
        self.names.iter().find(|n| n.0 == slot).map_or_else(|| format!("PLAYER {}", slot + 1), |n| n.2.clone())
    }

    /// Join with this host key (see `ToServer::Connect`)
    pub fn set_key(&mut self, key: u64) {
        self.key = key;
    }

    /// Ask the server for this in the lobby. It goes after any still waiting, made for the
    /// lobby the client is in now.
    /// False if too many wait to be sent already: it is not said then
    pub fn lobby(&mut self, command: LobbyCommand) -> bool {
        if self.lobby.len() >= LOBBY_QUEUE {
            return false;
        }
        // Four billion clicks: there is no number left to give it
        let Some(seq) = self.lobby_seq.checked_add(1) else {
            self.status = Status::SentAway("too many lobby commands".to_string());
            return false;
        };
        self.lobby_seq = seq;
        if command == LobbyCommand::Continue {
            self.continued_in = Some(self.session.generation);
        }
        self.lobby.push_back((seq, self.session.generation, command));
        self.lobby_sent = f64::NEG_INFINITY;
        true
    }

    /// Whether the results screen is up and this client has not continued from it yet
    pub fn may_continue(&self) -> bool {
        self.round.phase == Phase::Debrief && self.continued_in != Some(self.session.generation)
    }

    /// Lobby commands the server has not taken yet, oldest first
    pub fn lobby_waiting(&self) -> impl Iterator<Item = &LobbyCommand> {
        self.lobby.iter().map(|(_, _, c)| c)
    }

    /// How the game was set up, once the server has said
    pub fn setup(&self) -> Option<&Setup> {
        self.setup.as_ref()
    }

    /// Which player in the game this client is
    pub fn slot(&self) -> usize {
        self.slot
    }

    pub fn leave(&mut self, link: &mut impl Link) {
        link.send(self.server, &ToServer::Leave { token: self.token }.encode());
        self.status = Status::Lost;
    }

    /// Ask for this side on joining a team game
    pub fn ask_side(&mut self, side: Option<Side>) {
        self.wish = side;
    }

    /// Show others this many snapshot intervals behind the newest (`VIEW_DELAY` unless told)
    pub fn set_view_delay(&mut self, intervals: f64) {
        self.view_delay = intervals;
    }

    /// The number of the latest input sent
    pub fn last_seq(&self) -> u32 {
        self.seq.wrapping_sub(1)
    }

    /// Keep a copy of every datagram the server sends from now on, for a recording
    pub fn start_tape(&mut self) {
        self.tape.get_or_insert_with(Vec::new);
    }

    /// The datagrams kept since this was last asked
    pub fn take_tape(&mut self) -> Vec<Vec<u8>> {
        self.tape.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Listen, until the server lets us in. Returns the setup once it has.
    pub fn connect(&mut self, now: f64, link: &mut impl Link) -> Option<&Setup> {
        if self.status == Status::Connecting && now - self.asked >= RETRY {
            self.asked = now;
            link.send(self.server, &ToServer::Connect { token: self.token, build: self.build.clone(), side: self.wish, key: self.key, name: self.name.clone(), with: self.with }.encode());
        }
        self.listen(now, link);
        if self.status == Status::Connected { self.setup.as_ref() } else { None }
    }

    /// Everything that has arrived. Returns the newest snapshot, with the events of all of them
    /// that have not been seen.
    fn listen(&mut self, now: f64, link: &mut impl Link) -> Option<Snapshot> {
        let mut newest: Option<Snapshot> = None;
        let mut events: Vec<(u32, Event)> = Vec::new();
        while let Some((from, bytes)) = link.recv() {
            if from != self.server {
                continue;
            }
            self.meter.received(now, bytes.len());
            if let Some(tape) = self.tape.as_mut() {
                tape.push(bytes.clone());
            }
            let received = &self.received;
            let msg = match ToClient::decode_old_with(&bytes, &|tick| received.iter().find(|s| s.tick == tick), self.old_protocol) {
                Ok(msg) => msg,
                Err(e) => {
                    self.unread.tell(&e);
                    continue;
                }
            };
            // A message in parts is read once the last of them comes
            let msg = match msg {
                ToClient::Part { tick, index, count, bytes } => {
                    let Some(whole) = self.parts.add(tick, index, count, bytes) else { continue };
                    let received = &self.received;
                    match ToClient::decode_old_with(&whole, &|tick| received.iter().find(|s| s.tick == tick), self.old_protocol) {
                        Ok(msg) => msg,
                        Err(e) => {
                            self.unread.tell(&e);
                            continue;
                        }
                    }
                }
                msg => msg,
            };
            match msg {
                ToClient::Accept { token, slot, setup, mods, .. } if token == self.token => {
                    self.heard = now;
                    if self.status == Status::Connecting {
                        self.slot = slot as usize;
                        self.setup = Some(setup);
                        self.mods = mods;
                        self.status = Status::Connected;
                    }
                }
                ToClient::Refuse { token, reason } if token == self.token => {
                    self.status = Status::Refused(reason);
                }
                ToClient::Goodbye { token, reason } if token == self.token => {
                    self.status = Status::SentAway(reason);
                }
                ToClient::Snapshot(mut s) if self.status == Status::Connected => {
                    // One that would hide every event to come is not taken, nor anything sent with it
                    let limit = self.event_seen.saturating_add(MOST_EVENT_LEAP);
                    if let Some(&(id, _)) = s.events.iter().find(|&&(id, _)| self.event_seen > 0 && id > limit) {
                        self.unread.tell(&anyhow::anyhow!("an event numbered {id}, far past the last seen"));
                        continue;
                    }
                    self.heard = now;
                    self.meter.snapshot(now, s.tick, s.ack_seq);
                    let announced = std::mem::take(&mut s.events);
                    self.received.push_back(s.clone());
                    while self.received.len() > REMEMBERED {
                        self.received.pop_front();
                    }
                    s.events = announced;
                    events.extend(s.events.iter().cloned());
                    if s.tick > newest.as_ref().map_or(self.last_snapshot, |n| n.tick) {
                        newest = Some(s);
                    }
                }
                _ => {}
            }
        }
        events.sort_by_key(|(id, _)| *id);
        events.dedup_by_key(|(id, _)| *id);
        let fresh: Vec<(u32, Event)> = events.into_iter().filter(|(id, _)| *id > self.event_seen).collect();
        if let Some(&(last, _)) = fresh.last() {
            self.event_seen = last;
        }
        let mut snap = newest?;
        snap.events = fresh;
        Some(snap)
    }

    /// Processes server updates, predicts one tick of local input and sends input to the server.
    /// Returns newly received events. While disconnected, only attempts to connect and returns no
    /// events.
    pub fn tick(&mut self, now: f64, link: &mut impl Link, sim: &mut Sim, input: Input) -> Vec<Event> {
        if self.status != Status::Connected {
            self.connect(now, link);
            return Vec::new();
        }

        let (mut events, mut goes_on) = (Vec::new(), false);
        if let Some(snap) = self.listen(now, link) {
            self.last_snapshot = snap.tick;
            self.snapshots += 1;
            self.round = snap.round;
            self.session = snap.session;
            self.ready = snap.players.iter().filter(|p| p.ready).map(|p| p.slot as usize).collect();
            self.names = snap.players.iter().map(|p| (p.slot as usize, p.joined, p.name.clone())).collect();
            self.continued = snap.players.iter().filter(|p| p.continued).map(|p| (p.slot as usize, p.joined)).collect();
            self.results = snap.results.clone();
            if !self.loading {
                self.have = snap.round.number;
            }
            while self.lobby.front().is_some_and(|&(seq, _, _)| seq <= snap.lobby_ack) {
                self.lobby.pop_front();
                self.lobby_sent = f64::NEG_INFINITY;
            }
            if let Some(to) = snap.me.map(usize::from).filter(|&to| to != self.slot) {
                self.go_on(to, &snap);
                goes_on = true;
            }
            self.remember(now, &snap);
            self.reconcile(sim, &snap);
            self.meter.fixed(self.correction);
            events = snap.events.into_iter().map(|(_, e)| e).collect();
            // The host says a door went; its pieces are thrown here to be seen
            for e in &events {
                if let Event::DoorDebris { door, open, from, damage, seed, count } = *e {
                    sim.throw_debris(crate::sim::door_break::DoorThrow { door, open, from, damage, seed, count, at: sim.time });
                }
            }
        }
        if self.status != Status::Connected {
            return events;
        }
        if now - self.heard > if self.couch { crate::net::server::COUCH_TIMEOUT } else { TIMEOUT } {
            self.status = Status::Lost;
            return events;
        }

        // In a paused game nothing is done, and he looks where he looked
        let paused = self.round.paused.is_some();
        // A use key held since before the game went on is no press: it counts once it was let go
        self.stale_use = input.use_key && (paused || self.stale_use);
        // (nor as he goes on as another man: this input was made through the eyes of the one who fell)
        let input = if paused || goes_on { self.looked.let_go() } else { Input { use_key: input.use_key && !self.stale_use, ..input } };
        self.looked = input;
        // The player's own input: move them now, and tell the server
        let seq = self.seq;
        self.seq += 1;
        self.recent.push_back((seq, input));
        while self.recent.len() > INPUTS_PER_PACKET {
            self.recent.pop_front();
        }
        self.pending.push_back((seq, input));
        if !paused {
            sim.predict(self.slot, &input, TICK);
        }
        if let Some(p) = sim.players.get(self.slot) {
            self.turns.push_back((seq, p.aim.turn));
        }
        // Here and not where inputs are played again, which would sink his eyes more than once a tick
        if !paused {
            sim.step_eye_of(self.slot, TICK);
            sim.step_debris(TICK, false, &mut Vec::new());
            sim.time += TICK;
        }
        let msg = ToServer::Input {
            token: self.token,
            ack_snapshot: self.last_snapshot,
            first_seq: self.recent.front().map_or(seq, |(s, _)| *s),
            view: (self.view_tick.unwrap_or(self.last_snapshot as f64 - 4.0).max(1.0) * 16.0) as u32,
            round: self.have,
            slot: self.slot as u8,
            inputs: self.recent.iter().map(|(_, i)| *i).collect(),
        };
        let bytes = msg.encode();
        self.meter.sent(now, seq, bytes.len());
        link.send(self.server, &bytes);
        if let Some((seq, generation, command)) = self.lobby.front().filter(|_| now - self.lobby_sent >= LOBBY_RESEND) {
            self.lobby_sent = now;
            link.send(self.server, &ToServer::Lobby { token: self.token, seq: *seq, generation: *generation, command: command.clone() }.encode());
        }
        events
    }

    fn remember(&mut self, now: f64, snap: &Snapshot) {
        self.arrived = now;
        self.history.push_back((snap.tick, Frame {
            time: snap.time,
            players: snap.players.iter().map(|p| Seen {
                slot: p.slot as usize, feet: p.pos, look: p.look, dead: p.respawn_at, crouched: p.crouched, peek: p.peek, peek_state: p.peek_state, joined: p.joined,
            }).collect(),
            npcs: snap.npcs.iter().map(|n| (n.pos, n.yaw)).collect(),
            legs: snap.npcs.iter().map(|n| n.legs).collect(),
            moves: snap.npcs.iter().map(|n| (n.walking, n.gait, n.aiming)).collect(),
            acts: snap.npcs.iter().map(|n| (n.gesture, n.reload.map(|(t, shell)| (t as f32 / 255.0, shell)))).collect(),
            grenades: snap.thrown.iter().map(|t| (t.owner, t.pos, t.spin, t.kind, t.round.clone(), t.id)).collect(),
        }));
        while self.history.len() > HISTORY {
            self.history.pop_front();
        }
    }

    /// Returns a delayed view of players, characters and grenades at client time `now`. The view
    /// lags behind the newest snapshot and interpolates between snapshots to smooth uneven arrival
    /// times. Call once per frame.
    pub fn view(&mut self, now: f64) -> Frame {
        let Some(newest) = self.history.back().map(|h| h.0) else { return Frame::default() };
        let interval = match self.history.len() {
            0 | 1 => 3.0,
            n => (newest - self.history[n - 2].0).max(1) as f64,
        };
        // Where the server is now, as far as can be told, less the delay
        let target = newest as f64 + (now - self.arrived) / TICK as f64 - interval * self.view_delay;
        let t = match self.view_tick {
            Some(t) if (target - t).abs() < 15.0 => {
                // Run with the clock, and drift toward the target so a late packet does not jerk the view
                let dt = now - self.view_at;
                let advanced = t + dt / TICK as f64;
                advanced + (target - advanced) * (1.0 - (-dt * 4.0).exp())
            }
            _ => target,
        };
        self.frames += 1;
        self.starved += (t > newest as f64) as u32;
        let t = t.min(newest as f64);
        self.meter.frame(now, newest as f64 - t, newest as f64 + (now - self.arrived) / TICK as f64 - t);
        self.view_tick = Some(t);
        self.view_at = now;
        blend(&self.history, t)
    }

    /// The server has him play the man in `slot` now: what he did as the last one is done with, and the new one looks as he did
    fn go_on(&mut self, slot: usize, snap: &Snapshot) {
        self.slot = slot;
        self.recent.clear();
        self.pending.clear();
        self.turns.clear();
        (self.acked_turn, self.used, self.stale_use) = (0.0, true, true);
        if let Some(p) = snap.players.iter().find(|p| p.slot as usize == slot) {
            self.looked = Input { yaw: p.look.0, pitch: p.look.1, ..Input::default() };
        }
    }

    /// Put what the server says into the client's copy of the game, and move the player on
    /// from where the server had them by the inputs it has not used yet
    fn reconcile(&mut self, sim: &mut Sim, snap: &Snapshot) {
        let before = sim.players.get(self.slot).map(|p| p.player.pos);
        // Coming back after dying moves the player too, and is no misprediction
        let was_dead = sim.players.get(self.slot).is_some_and(|p| p.respawn_at.is_some());
        self.correction = 0.0;
        self.team.clone_from(&snap.team);
        snap.apply(sim, self.slot);
        let Some(mine) = snap.players.iter().find(|p| p.slot as usize == self.slot) else { return };
        while self.pending.front().is_some_and(|&(s, _)| s <= snap.ack_seq) {
            if let Some((_, input)) = self.pending.pop_front() {
                self.used = input.use_key;
            }
        }
        while self.turns.front().is_some_and(|&(s, _)| s <= snap.ack_seq) {
            if let Some((_, turn)) = self.turns.pop_front() {
                self.acked_turn = turn;
            }
        }
        let p = &mut sim.players[self.slot];
        p.player = Player { pos: mine.pos, vel_y: mine.vel_y, on_ground: mine.on_ground, crouched: mine.crouched };
        // The peek as the server has it, the pending keys are played from there
        (p.peek, p.peek_state) = (mine.peek, mine.peek_state);
        if let Some(aim) = mine.aim {
            p.aim = crate::sim::aim::Aim { look: mine.look.0, pitch: mine.look.1, turn: self.acked_turn, hand: p.aim.hand, ..aim };
            p.set_spread_marks(mine.spread);
        }
        // A paused game uses none of them
        let inputs: Vec<Input> = if snap.round.paused.is_some() { Vec::new() } else { self.pending.iter().map(|(_, i)| *i).collect() };
        replay(sim, self.slot, &inputs, self.used);
        // Nor is falling dead where the server says, though the player's own copy ran on a tick
        let dead = mine.respawn_at.is_some();
        if let (Some(b), false) = (before, was_dead || dead) {
            let a = sim.players[self.slot].player.pos;
            self.correction = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        }
    }
}

/// Play again the `inputs` the server has not used yet on the player in `slot`, put where the server had him
/// by the last one it has. Under `Sim::ladder_motions` `used` is whether the use key was held in that last input: a key
/// still held is no new press.
pub(crate) fn replay(sim: &mut Sim, slot: usize, inputs: &[Input], used: bool) {
    let motions = sim.ladder_motions;
    if motions {
        sim.players[slot].was_use = used;
    }
    let mut timed = false;
    for input in inputs {
        // A ladder's motions are timed, so on one the keys played again take their time too, as they did when first
        // played; the next snapshot sets the clock back. Under the motions so do the tick that takes him off and those
        // after it
        timed |= motions && sim.players[slot].ladder.is_some();
        sim.predict(slot, input, TICK);
        if timed || sim.players[slot].ladder.is_some() {
            sim.time += TICK;
        }
    }
}

/// The messages from the server that could not be read: each reason is said the first time, and how many there were
#[derive(Default)]
struct Unread {
    count: u32,
    said: Vec<String>,
}

impl Unread {
    /// Returns whether it was said
    fn tell(&mut self, why: &anyhow::Error) -> bool {
        self.count += 1;
        let why = format!("{why:#}");
        // Another number in it makes no new reason
        let kind: String = why.chars().filter(|c| !c.is_ascii_digit() && !matches!(c, '.' | '-')).collect();
        if self.said.contains(&kind) {
            return false;
        }
        eprintln!("a message from the server cannot be read (number {}): {why}", self.count);
        self.said.push(kind);
        true
    }
}

/// The moving parts of the game at server tick `t`, between the two snapshots that surround it
fn blend(history: &VecDeque<(u32, Frame)>, t: f64) -> Frame {
    let Some(first) = history.front() else { return Frame::default() };
    let (a, b) = match history.iter().position(|h| h.0 as f64 >= t) {
        Some(0) => (first, first),
        Some(i) => (&history[i - 1], &history[i]),
        None => {
            let last = history.back().unwrap();
            (last, last)
        }
    };
    let span = (b.0 - a.0) as f64;
    let f = if span > 0.0 { ((t - a.0 as f64) / span).clamp(0.0, 1.0) as f32 } else { 1.0 };
    let (a, b) = (&a.1, &b.1);
    let lerp = |from: V3, to: V3| [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * f);

    let players = b.players.iter().map(|&later| match a.players.iter().find(|s| s.slot == later.slot) {
        // Just arrived in the game: there is nothing earlier to move from
        None => later,
        // Came back, put somewhere else, or someone new: as they were until the moment they are not
        Some(&earlier) if earlier.dead.is_some() != later.dead.is_some() || earlier.joined != later.joined || distance(earlier.feet, later.feet) > TELEPORT => {
            if f < 1.0 { earlier } else { later }
        }
        // Moving on. A crouch or a peek is as it was until the later snapshot, but a lean under
        // way in both goes smoothly.
        Some(&earlier) => {
            let stance = if f < 1.0 { earlier } else { later };
            let peek = match (earlier.peek, later.peek) {
                (Some(x), Some(y)) if (x.right, x.crouched, x.returning) == (y.right, y.crouched, y.returning) => Some(Peek { frame: x.frame + (y.frame - x.frame) * f, ..y }),
                _ => stance.peek,
            };
            Seen {
                feet: lerp(earlier.feet, later.feet),
                look: (turn_between(earlier.look.0, later.look.0, f), turn_between(earlier.look.1, later.look.1, f)),
                crouched: stance.crouched,
                peek,
                peek_state: stance.peek_state,
                ..later
            }
        }
    }).collect();

    let npcs = if a.npcs.len() == b.npcs.len() {
        a.npcs.iter().zip(&b.npcs).map(|(&(from, from_yaw), &(to, to_yaw))| (lerp(from, to), degrees_between(from_yaw, to_yaw, f))).collect()
    } else {
        b.npcs.clone()
    };

    // A leg clip is as it was until the later snapshot, as a crouch is
    let legs = if a.npcs.len() == b.npcs.len() && f < 1.0 { a.legs.clone() } else { b.legs.clone() };
    let moves = if a.npcs.len() == b.npcs.len() && f < 1.0 { a.moves.clone() } else { b.moves.clone() };

    // So is a gesture; a reload under way in both goes on smoothly
    let acts = if a.npcs.len() == b.npcs.len() && f < 1.0 {
        a.acts.iter().zip(&b.acts).map(|(&(gesture, reload), &(_, later))| (gesture, match (reload, later) {
            (Some((x, shell)), Some((y, same))) if shell == same && y >= x => Some((x + (y - x) * f, shell)),
            _ => reload,
        })).collect()
    } else {
        b.acts.clone()
    };

    // A grenade is the one with its number, or where none is given the same thrower's first, second, and so on
    let nth = |list: &[Flying], owner: u8, n: usize| list.iter().filter(|g| g.0 == owner).nth(n).cloned();
    let mut counted = [0usize; 256];
    let grenades = b.grenades.iter().map(|(owner, pos, spin, kind, round, id)| {
        let (owner, pos, spin, kind, round, id) = (*owner, *pos, *spin, *kind, round.clone(), *id);
        let n = counted[owner as usize];
        counted[owner as usize] += 1;
        let before = if id != 0 { a.grenades.iter().find(|g| g.5 == id).cloned() } else { nth(&a.grenades, owner, n) };
        match before {
            Some((_, from, from_spin, ..)) => (owner, lerp(from, pos), from_spin + (spin - from_spin) * f, kind, round, id),
            None => (owner, pos, spin, kind, round, id),
        }
    }).collect();
    Frame { time: a.time + (b.time - a.time) * f, players, npcs, legs, moves, acts, grenades }
}

fn distance(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// A quantized angle part of the way from `a` to `b`, by the shorter way round
fn turn_between(a: u16, b: u16, f: f32) -> u16 {
    let delta = b.wrapping_sub(a) as i16;
    (a as i32 + (delta as f32 * f).round() as i32) as u16
}

/// An angle in degrees part of the way from `a` to `b`, by the shorter way round
fn degrees_between(a: f32, b: f32, f: f32) -> f32 {
    a + ((b - a + 540.0).rem_euclid(360.0) - 180.0) * f
}

#[cfg(test)]
mod tests {
    use super::*;

#[test]
    fn why_a_message_cannot_be_read_is_said_once_for_each_reason() {
        let mut unread = Unread::default();
        let said = ["a door 1.01 open", "a door 1.05 open", "no such pace as 9", "a door 2 open"].map(|why| unread.tell(&anyhow::anyhow!(why)));
        assert_eq!(said, [true, false, true, false]);
        assert_eq!(unread.count, 4);
    }

    fn history(points: &[(u32, f32, u16)]) -> VecDeque<(u32, Frame)> {
        points.iter().map(|&(t, x, yaw)| (t, Frame {
            time: t as f32 * TICK,
            players: vec![seen(1, [x, 0.0, 0.0], yaw, None)],
            npcs: vec![([x, 0.0, 0.0], yaw as f32)],
            legs: vec![None],
            moves: vec![(false, Gait::Walk, false)],
            acts: Vec::new(),
            grenades: vec![(2, [x, 1.0, 0.0], x * 10.0, 1, None, 0)],
        })).collect()
    }

    fn seen(slot: usize, feet: V3, yaw: u16, dead: Option<f32>) -> Seen {
        Seen { slot, feet, look: (yaw, 0), dead, crouched: false, peek: None, peek_state: Default::default(), joined: 1 }
    }

    #[test]
    fn blends_between_snapshots_and_holds_at_the_ends() {
        let h = history(&[(10, 0.0, 0), (12, 2.0, 100), (14, 6.0, 200)]);
        assert_eq!(blend(&h, 11.0).players[0].feet[0], 1.0);
        assert_eq!(blend(&h, 13.0).players[0].feet[0], 4.0);
        assert_eq!(blend(&h, 11.0).players[0].look.0, 50);
        assert_eq!(blend(&h, 5.0).players[0].feet[0], 0.0);
        assert_eq!(blend(&h, 99.0).players[0].feet[0], 6.0);
    }

    #[test]
    fn a_player_who_comes_back_is_not_slid_across_the_map() {
        let mut h = history(&[(10, 0.0, 0), (12, 0.0, 0), (14, 2000.0, 0), (16, 2010.0, 0)]);
        h[0].1.players[0].dead = Some(1.0);
        h[1].1.players[0].dead = Some(1.0);
        // Dead and lying still, then still dead right up to the snapshot they are back in
        assert_eq!(blend(&h, 11.0).players[0], seen(1, [0.0; 3], 0, Some(1.0)));
        assert_eq!(blend(&h, 13.9).players[0], seen(1, [0.0; 3], 0, Some(1.0)));
        assert_eq!(blend(&h, 14.0).players[0], seen(1, [2000.0, 0.0, 0.0], 0, None));
        // And alive, they move smoothly again
        assert_eq!(blend(&h, 15.0).players[0].feet[0], 2005.0);
        // Put far away while alive is no slide either, nor someone new joining in the slot
        let h = history(&[(10, 0.0, 0), (12, 1000.0, 0)]);
        assert_eq!(blend(&h, 11.0).players[0].feet[0], 0.0);
        assert_eq!(blend(&h, 11.0).time, 11.0 * TICK);
        let mut h = history(&[(10, 0.0, 0), (12, 2.0, 0)]);
        h[1].1.players[0].joined = 2;
        assert_eq!(blend(&h, 11.0).players[0], seen(1, [0.0; 3], 0, None));
        assert_eq!(blend(&h, 12.0).players[0].joined, 2);
    }

    #[test]
    fn a_crouch_or_a_peek_shows_with_the_snapshot_that_has_it() {
        let lean = |frame| Some(Peek { right: true, crouched: false, frame, returning: false });
        let mut h = history(&[(10, 0.0, 0), (12, 2.0, 0), (14, 4.0, 0)]);
        h[1].1.players[0].crouched = true;
        h[1].1.players[0].peek = lean(4.0);
        h[2].1.players[0].crouched = true;
        h[2].1.players[0].peek = lean(8.0);
        // Standing, unleaned, until the frame reaches the snapshot that crouched and leaned
        let between = blend(&h, 11.5).players[0];
        assert_eq!((between.feet[0], between.crouched, between.peek), (1.5, false, None));
        let at = blend(&h, 12.0).players[0];
        assert_eq!((at.crouched, at.peek), (true, lean(4.0)));
        // A lean under way in both goes smoothly
        assert_eq!(blend(&h, 13.0).players[0].peek, lean(6.0));
        // One leaning back, or the other way, is not blended into
        h[2].1.players[0].peek = Some(Peek { returning: true, ..lean(8.0).unwrap() });
        assert_eq!(blend(&h, 13.0).players[0].peek, lean(4.0));
    }

    struct Feed(Addr, VecDeque<Vec<u8>>);
    impl Link for Feed {
        fn send(&mut self, _: Addr, _: &[u8]) {}
        fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
            self.1.pop_front().map(|b| (self.0, b))
        }
    }

    #[test]
    fn an_event_number_far_past_the_ones_seen_is_refused_with_its_packet() {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let mut client = Client::new(1, 9, crate::net::lab::BUILD);
        client.status = Status::Connected;
        let packet = |tick: u32, id: u32| {
            let mut snap = Snapshot::capture(&sim, tick, 0, 0);
            snap.events = vec![(id, Event::PlayerFlash { player: 0, seconds: 1.0, whiteout: 1.0, point: [0.0; 3] })];
            ToClient::Snapshot(snap).encode().0
        };
        let mut link = Feed(1, [packet(10, 101)].into());
        assert_eq!(client.listen(0.0, &mut link).unwrap().events.len(), 1);
        link.1 = [packet(11, 1 << 30)].into();
        assert!(client.listen(0.0, &mut link).is_none(), "the whole packet");
        link.1 = [packet(12, 102)].into();
        assert_eq!(client.listen(0.0, &mut link).unwrap().events.len(), 1, "the mark is where it was");
    }

    // A gesture and a reload are shown as at the moment the man is shown at
    #[test]
    fn a_character_shown_late_gestures_and_reloads_as_it_did_then() {
        let at = |time: f32, gesture, reload| Frame { time, npcs: vec![([0.0; 3], 0.0)], legs: vec![None], moves: vec![(false, Gait::Walk, true)], acts: vec![(gesture, reload)], ..Frame::default() };
        let wave = Some(("tic_3", 4.0));
        let history: VecDeque<(u32, Frame)> = [(10, at(5.0, wave, Some((0.5, true)))), (12, at(5.1, None, None))].into();
        let frame = blend(&history, 11.0);
        let newest = Npc { gesture: None, reload: None, reload_shell: false, ..Npc::default() };
        let now = 6.0;
        let shown = frame.character(0, &newest, now).unwrap();
        assert_eq!((shown.reload, shown.reload_shell), (Some(0.5), true));
        let (motion, start) = shown.gesture.unwrap();
        // Drawn by the clock of now, it is as far along as it was then
        assert!(motion == "tic_3" && ((now - start) - (frame.time - 4.0)).abs() < 1e-5, "{start}");
        let frame = blend(&history, 12.0);
        let shown = frame.character(0, &Npc { reload: Some(0.9), ..newest }, now).unwrap();
        assert_eq!((shown.gesture, shown.reload), (None, None));
        // Between two of the same reload it goes on smoothly
        let history: VecDeque<(u32, Frame)> = [(10, at(5.0, None, Some((0.2, false)))), (12, at(5.1, None, Some((0.4, false))))].into();
        assert!((blend(&history, 11.0).character(0, &Npc::default(), now).unwrap().reload.unwrap() - 0.3).abs() < 1e-5);
    }

    // A character is drawn walking, running and aiming as it did at the moment it is shown at, with that moment's legs
    #[test]
    fn a_character_shown_late_walks_and_aims_as_it_did_then() {
        let frame = Frame { npcs: vec![([10.0, 0.0, 20.0], 90.0)], legs: vec![Some("rmu_wwk2")], moves: vec![(true, Gait::Walk, true)], ..Frame::default() };
        let newest = Npc { walking: false, gait: Gait::Run, aiming: false, legs: Some("rmu_wrn"), ..Npc::default() };
        let shown = frame.character(0, &newest, 0.0).unwrap();
        assert_eq!((shown.pos[0], shown.pos[2], shown.yaw), (10.0, 20.0, 90.0));
        assert_eq!((shown.walking, shown.gait, shown.aiming, shown.legs), (true, Gait::Walk, true, Some("rmu_wwk2")));
        assert!(frame.character(1, &newest, 0.0).is_none());
    }

    #[test]
    fn a_characters_leg_clip_is_the_one_of_the_displayed_moment() {
        let mut h = history(&[(10, 0.0, 0), (12, 2.0, 100)]);
        h[0].1.legs = vec![Some("rmu_wk0")];
        h[1].1.legs = vec![Some("rmu_wk2")];
        assert_eq!(blend(&h, 10.0).legs, [Some("rmu_wk0")]);
        assert_eq!(blend(&h, 11.0).legs, [Some("rmu_wk0")], "as it was until the later snapshot");
        assert_eq!(blend(&h, 12.0).legs, [Some("rmu_wk2")]);
        assert_eq!(blend(&h, 99.0).legs, [Some("rmu_wk2")]);
    }

    #[test]
    fn characters_and_grenades_blend_too() {
        let h = history(&[(10, 0.0, 0), (12, 2.0, 100)]);
        let f = blend(&h, 11.0);
        assert_eq!(f.npcs[0], ([1.0, 0.0, 0.0], 50.0));
        assert_eq!(f.grenades[0], (2, [1.0, 1.0, 0.0], 10.0, 1, None, 0));
        // A grenade with nothing earlier to match is where it is; one that has gone is not drawn
        let mut h = h;
        h[1].1.grenades.push((2, [9.0; 3], 0.0, 2, None, 0));
        assert_eq!(blend(&h, 11.0).grenades[1], (2, [9.0; 3], 0.0, 2, None, 0));
        h[1].1.grenades.clear();
        assert!(blend(&h, 11.0).grenades.is_empty());
    }

    /// Two of one man in the air: when the first goes off between two snapshots the second goes on along its own way
    #[test]
    fn a_grenade_goes_its_own_way_when_another_of_the_same_man_is_gone() {
        let mut h = history(&[(10, 0.0, 0), (12, 2.0, 100)]);
        let at = |x: f32, id: u32| (2, [x, 0.0, 0.0], 0.0, 3, None, id);
        h[0].1.grenades = vec![at(0.0, 7), at(100.0, 8)];
        h[1].1.grenades = vec![at(110.0, 8), at(50.0, 9)];
        let xs = |h: &VecDeque<(u32, Frame)>| blend(h, 11.0).grenades.iter().map(|g| g.1[0]).collect::<Vec<_>>();
        assert_eq!(xs(&h), [105.0, 50.0], "the second from where it was, the new one where it is");
        // From a protocol that does not say which is which: each man's first, second, and so on
        for g in h.iter_mut().flat_map(|f| f.1.grenades.iter_mut()) {
            g.5 = 0;
        }
        assert_eq!(xs(&h), [55.0, 75.0]);
    }

    #[test]
    fn turns_the_short_way_round() {
        assert_eq!(turn_between(65000, 500, 0.5), 65518);
        assert_eq!(turn_between(500, 65000, 0.5), 65518);
        assert_eq!(degrees_between(350.0, 10.0, 0.5), 360.0);
        assert_eq!(degrees_between(10.0, 350.0, 0.5), 0.0);
    }
}
