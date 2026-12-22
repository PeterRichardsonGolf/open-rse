//! Recorded network games.
//!
//! The server's game is deterministic, so a match is fully described by how it was set up, who
//! joined and left between which ticks, and what each player did every tick. Playing that back
//! gives the whole match again, every player's side of it.
//!
//! A client's recording is what one player saw: every datagram the server sent it, with when it
//! came, and what the player did. Playing that back through the client code gives what was on
//! their screen. A tester can send theirs, and marks they made show where to look.
//!
//! Both keep a checksum of the game every second, as single-player recordings do, so playing
//! back can tell the moment it stops matching.

use std::collections::VecDeque;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use crate::bytes::{Before, Reader, Writer};
use crate::net::client::{Client, Frame};
use crate::net::link::{Addr, Link};
use crate::net::proto::{LobbyCommand, RoundResults, Session, Setup, ToServer, read_results, read_session, read_setup, round_results, side_code, side_from, write_results, write_session, write_setup};
use crate::net::setup::build_sim;
use crate::recording::{CHECK_EVERY, Desync};
use crate::sim::{Input, Side, Sim, TICK};

type V3 = [f32; 3];

const SERVER_MAGIC: &[u8; 8] = b"RRSERV\0\x17";
/// The magic of the tapes written before men passed each other as the original's (`Sim::human_collision`): they
/// replay without that rule, as they were played
const SERVER_MAGIC_22: &[u8; 8] = b"RRSERV\0\x16";
/// The magic of the tapes written before a walking terrorist or hostage stood on its `.sht` area's floors
/// (`Sim::area_floors`): they replay with the floors before, as they were played
const SERVER_MAGIC_21: &[u8; 8] = b"RRSERV\0\x15";
/// The magic of the tapes written before the walk sweep read a strip by its floors two units along the walk
/// (`Sim::walk_sweep`): they replay with the sweep before, as they were played
const SERVER_MAGIC_20: &[u8; 8] = b"RRSERV\0\x14";
/// The magic of the tapes written before a terrorist's GrenadeLocation step ran as the original's
/// (`Sim::grenade_location`): they replay without that rule, as they were played
const SERVER_MAGIC_19: &[u8; 8] = b"RRSERV\0\x13";
/// The magic of the tapes written before a RadioCheckIn and its answers said their radio lines (`Sim::radio_lines`): they
/// replay without that rule, as they were played. No server wrote 18 (it was kept for the remembered-threat rule, which
/// left the tape at 17); one is read as 17 is.
const SERVER_MAGIC_18: &[u8; 8] = b"RRSERV\0\x12";
const SERVER_MAGIC_17: &[u8; 8] = b"RRSERV\0\x11";
/// The magic of the tapes written before a terrorist's SearchAndDestroy step held the man it hunts until he was gone, down
/// or dead (`Sim::hunt_holds`): they replay without that rule, as they were played
const SERVER_MAGIC_16: &[u8; 8] = b"RRSERV\0\x10";
/// The magic of the tapes written before a terrorist fired on a hostage only as the is-enemy test allows
/// (`Sim::hostage_enemy`): they replay without that rule, as they were played
const SERVER_MAGIC_15: &[u8; 8] = b"RRSERV\0\x0f";
/// The magic of the tapes written before a terrorist aimed at the head only once its spread had closed
/// (`Sim::closed_head_aim`): they replay without that rule, as they were played
const SERVER_MAGIC_14: &[u8; 8] = b"RRSERV\0\x0e";
/// The magic of the tapes written before a body walked against the walls of its own rooms (`Sim::body_rooms`): they replay without
/// that rule, as they were played
const SERVER_MAGIC_13: &[u8; 8] = b"RRSERV\0\x0d";
const CLIENT_MAGIC: &[u8; 8] = b"RRCLNT\0\x0c";
/// The magic of the client tapes of format 11, before a terrorist's leg motion was in the snapshot: they hold the messages of the protocol
/// before it
const CLIENT_MAGIC_11: &[u8; 8] = b"RRCLNT\0\x0b";
/// The magic of the client tapes of format 10, before they held the rule flags: they replay with none of those rules
const CLIENT_MAGIC_10: &[u8; 8] = b"RRCLNT\0\x0a";
/// The magic of the client tapes written before a body walked against the walls of its own rooms (`Sim::body_rooms`): their
/// checksums were made without it, so they replay with it off
const CLIENT_MAGIC_9: &[u8; 8] = b"RRCLNT\0\x09";

/// A change in who plays, between two ticks
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Joined { slot: u8, spawn: V3, side: Option<Side>, name: String },
    Left { slot: u8 },
    /// A new round began from this seed (`Sim::new_round`)
    Round { seed: u64 },
    /// Players were held, or let go
    Frozen(bool),
    /// A player joined too late for the round (`Sim::sit_out`)
    SatOut { slot: u8 },
    /// A player changed side in the lobby
    Side { slot: u8, side: Option<Side> },
    FriendlyFire(bool),
    /// The sides start from this pair of bases (`Sim::base_pairs`)
    Bases(u8),
    /// The session's settings changed. The sim needs nothing from it: it is kept to show the
    /// lobby.
    Session(Session),
    /// What players do counts from now (`Sim::open_round`), or no longer (`Sim::close_round`)
    Counting(bool),
    /// The round's results as the server sent them, which a replay makes again and compares
    Results(RoundResults),
}

/// One tick of the server's game
#[derive(Clone, Debug, PartialEq)]
pub struct ServerTick {
    /// Who joined and left before it ran
    pub changes: Vec<Change>,
    /// Each slot's input, and how far back its shots were judged (`Sim::rewind`)
    pub inputs: Vec<Input>,
    pub rewind: Vec<f32>,
}

/// A whole match, as the server ran it
#[derive(Clone, Debug, PartialEq)]
pub struct ServerRecording {
    /// The format it was written in: 13 (before `Sim::body_rooms`), 14 (before `Sim::closed_head_aim`), 15 (before
    /// `Sim::hostage_enemy`), 16 (before `Sim::hunt_holds`), 17 or 18 (before `Sim::radio_lines`), 19 (before
    /// `Sim::grenade_location`), 20 (before `Sim::walk_sweep`), 21 (before `Sim::area_floors`), 22 (before `Sim::human_collision`) or 23. A tape made now
    /// is 23; one read keeps its own.
    pub version: u8,
    pub build: String,
    /// The rules it was played by, one bit each (`recording::RuleFlags`). Kept from format 23; an older tape reads as none.
    pub flags: crate::recording::RuleFlags,
    pub setup: Setup,
    /// Where players start, in turn
    pub spawns: Vec<V3>,
    pub ticks: Vec<ServerTick>,
    /// (ticks run, checksum of the game after them)
    pub checks: Vec<(u32, u64)>,
    /// With the radio's lines on, the hash of the radio lines' lengths the server played with
    /// (`terrorist::more::RadioFiles::hash`): it plays back only with the same. Kept from format 19.
    pub radio: Option<u64>,
}

impl ServerRecording {
    /// The server's game as the match began
    pub fn start(&self) -> Result<Sim> {
        let mut sim = build_sim(&self.setup)?;
        // A tape of the older format was played without the rule of walking against a body's own rooms
        sim.body_rooms &= self.version >= 14;
        // And one before format 15 without a terrorist's head aim waiting for its spread to close
        sim.closed_head_aim &= self.version >= 15;
        // And one before format 16 with a terrorist firing on a hostage as it did before the is-enemy test
        sim.hostage_enemy &= self.version >= 16;
        // And one before format 17 with a SearchAndDestroy step run as before `Sim::hunt_holds`
        sim.hunt_holds &= self.version >= 17;
        // And one before format 19 with a RadioCheckIn that said nothing
        sim.radio_lines &= self.version >= 19;
        if let Some(kept) = self.radio {
            ensure!(kept == sim.radio_files.hash(), "this tape was made with radio line files of other lengths than this game's \
                (data/sound differs, or another language is in use): it would not play back as it was played");
        }
        // And one before format 20 with a GrenadeLocation step run as before `Sim::grenade_location`
        sim.grenade_location &= self.version >= 20;
        // And one before format 21 with the walk sweep before `Sim::walk_sweep`
        sim.walk_sweep &= self.version >= 21;
        // And one before format 22 with the floors before `Sim::area_floors`
        sim.area_floors &= self.version >= 22;
        // And one without its rule flag (before format 23, or made without it) without `Sim::human_collision`
        sim.human_collision &= self.flags.has(crate::recording::RuleFlags::HUMAN_COLLISION);
        // Likewise the fire mode (`Sim::fire_select`), bit 1
        sim.fire_select &= self.flags.has(crate::recording::RuleFlags::FIRE_SELECTION);
        sim.gun_handling &= self.flags.has(crate::recording::RuleFlags::GUN_HANDLING);
        // And one without its pace bit without `Sim::terrorist_pace`
        sim.terrorist_pace &= self.flags.has(crate::recording::RuleFlags::TERRORIST_PACE);
        sim.tap_growth &= self.flags.has(crate::recording::RuleFlags::TAP_GROWTH);
        sim.bullet_sight &= self.flags.has(crate::recording::RuleFlags::BULLET_SIGHT);
        sim.set_sound_layers(sim.sound_layers() && self.flags.has(crate::recording::RuleFlags::SOUND_LAYERS));
        sim.spawns = self.spawns.clone();
        Ok(sim)
    }

    /// Run tick `n` of the match
    pub fn step(&self, sim: &mut Sim, n: usize) -> Result<()> {
        let t = &self.ticks[n];
        for change in &t.changes {
            match change {
                Change::Joined { slot, spawn, side, name } => {
                    let got = sim.add_player(*spawn);
                    ensure!(got == Some(*slot as usize), "player {slot} joined at tick {n}, but the game put them in {got:?}");
                    sim.players[*slot as usize].side = *side;
                    let who = sim.occupant(*slot as usize);
                    sim.names.push((who, name.clone()));
                }
                Change::Left { slot } => sim.remove_player(*slot as usize),
                Change::Round { seed } => sim.new_round(*seed),
                Change::Frozen(on) => sim.frozen = *on,
                Change::SatOut { slot } => sim.sit_out(*slot as usize),
                Change::Side { slot, side } => sim.players[*slot as usize].side = *side,
                Change::FriendlyFire(on) => sim.friendly_fire = *on,
                Change::Bases(i) => {
                    let Some(pair) = sim.base_pairs.get(*i as usize) else { bail!("tick {n} starts from bases {i}, which the level lacks") };
                    sim.bases = pair.clone();
                }
                Change::Session(_) => {}
                Change::Counting(true) => sim.open_round(),
                Change::Counting(false) => sim.close_round(),
                Change::Results(sent) => {
                    let made = round_results(sim, sent.number, sent.outcome);
                    ensure!(made == *sent, "the results of round {} differ at tick {n}: the server sent {sent:?}, and the replay made {made:?}", sent.number);
                }
            }
        }
        sim.rewind = t.rewind.clone();
        sim.tick(&t.inputs, TICK);
        Ok(())
    }

    /// Play the whole match. Fails with a `Desync` where it first stops matching.
    pub fn replay(&self) -> Result<Sim> {
        let mut sim = self.start()?;
        let mut checks = self.checks.iter().peekable();
        for n in 0..self.ticks.len() {
            self.step(&mut sim, n)?;
            check(&mut checks, n as u32 + 1, &sim)?;
        }
        Ok(sim)
    }

    pub fn seconds(&self) -> f32 {
        self.ticks.len() as f32 * TICK
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.0.extend_from_slice(match self.version { 23.. => SERVER_MAGIC, 22 => SERVER_MAGIC_22, 21 => SERVER_MAGIC_21, 20 => SERVER_MAGIC_20, 19 => SERVER_MAGIC_19, 18 => SERVER_MAGIC_18, 17 => SERVER_MAGIC_17, 16 => SERVER_MAGIC_16, 15 => SERVER_MAGIC_15, 14 => SERVER_MAGIC_14, _ => SERVER_MAGIC_13 });
        w.string(&self.build);
        if self.version >= 23 {
            w.u32(self.flags.bits());
        }
        write_setup(&mut w, &self.setup);
        w.u32(self.spawns.len() as u32);
        for &s in &self.spawns {
            w.v3(s);
        }
        w.u32(self.ticks.len() as u32);
        let mut befores: Vec<Before> = Vec::new();
        let mut rewound: Vec<f32> = Vec::new();
        for t in &self.ticks {
            w.varint(t.changes.len() as u32);
            for change in &t.changes {
                match change {
                    Change::Joined { slot, spawn, side, name } => {
                        w.u8(0);
                        w.u8(*slot);
                        w.v3(*spawn);
                        w.u8(side_code(*side));
                        w.string(name);
                    }
                    Change::Left { slot } => {
                        w.u8(1);
                        w.u8(*slot);
                    }
                    Change::Round { seed } => {
                        w.u8(2);
                        w.u64(*seed);
                    }
                    Change::Frozen(on) => {
                        w.u8(3);
                        w.bool(*on);
                    }
                    Change::SatOut { slot } => {
                        w.u8(4);
                        w.u8(*slot);
                    }
                    Change::Side { slot, side } => {
                        w.u8(5);
                        w.u8(*slot);
                        w.u8(side_code(*side));
                    }
                    Change::FriendlyFire(on) => {
                        w.u8(6);
                        w.bool(*on);
                    }
                    Change::Bases(i) => {
                        w.u8(7);
                        w.u8(*i);
                    }
                    Change::Session(s) => {
                        w.u8(8);
                        write_session(&mut w, s);
                    }
                    Change::Counting(on) => {
                        w.u8(9);
                        w.bool(*on);
                    }
                    Change::Results(results) => {
                        w.u8(10);
                        write_results(&mut w, results);
                    }
                }
            }
            let n = t.inputs.len();
            w.u8(n as u8);
            befores.resize_with(n.max(befores.len()), Before::default);
            for (input, before) in t.inputs.iter().zip(befores.iter_mut()) {
                w.input(input, before);
            }
            // A rewind stays the same while the client's connection does, so only changes are kept
            rewound.resize(n.max(rewound.len()), 0.0);
            let changed: Vec<bool> = t.rewind.iter().zip(&rewound).map(|(a, b)| a.to_bits() != b.to_bits()).collect();
            for chunk in changed.chunks(8) {
                w.u8(chunk.iter().enumerate().fold(0, |acc, (i, &c)| acc | (c as u8) << i));
            }
            for (i, &r) in t.rewind.iter().enumerate().filter(|&(i, _)| changed[i]) {
                w.f32(r);
                rewound[i] = r;
            }
        }
        write_checks(&mut w, &self.checks);
        // From format 19, the hash of the radio lines' lengths the game was played with, when it ran them: the tape's last
        // 8 bytes
        if let Some(hash) = self.radio.filter(|_| self.version >= 19) {
            w.u64(hash);
        }
        w.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<ServerRecording> {
        let mut r = Reader::new(bytes);
        let magic = r.take(SERVER_MAGIC.len())?;
        ensure!(magic == SERVER_MAGIC || magic == SERVER_MAGIC_22 || magic == SERVER_MAGIC_21 || magic == SERVER_MAGIC_20 || magic == SERVER_MAGIC_19 || magic == SERVER_MAGIC_18 || magic == SERVER_MAGIC_17 || magic == SERVER_MAGIC_16 || magic == SERVER_MAGIC_15 || magic == SERVER_MAGIC_14 || magic == SERVER_MAGIC_13, "not a server recording (or one from another version)");
        let version = magic[SERVER_MAGIC.len() - 1];
        let build = r.string()?;
        let flags = if version >= 23 { crate::recording::RuleFlags::from_bits(r.u32()?)? } else { crate::recording::RuleFlags::default() };
        let setup = read_setup(&mut r)?;
        let spawns = (0..r.u32()?).map(|_| r.v3()).collect::<Result<Vec<_>>>()?;
        let n = r.u32()? as usize;
        let mut ticks = Vec::with_capacity(n.min(1 << 20));
        let mut befores: Vec<Before> = Vec::new();
        let mut rewound: Vec<f32> = Vec::new();
        for _ in 0..n {
            let mut changes = Vec::new();
            for _ in 0..r.varint()? {
                changes.push(match r.u8()? {
                    0 => Change::Joined { slot: r.u8()?, spawn: r.v3()?, side: side_from(r.u8()?)?, name: r.string()? },
                    1 => Change::Left { slot: r.u8()? },
                    2 => Change::Round { seed: r.u64()? },
                    3 => Change::Frozen(r.bool()?),
                    4 => Change::SatOut { slot: r.u8()? },
                    5 => Change::Side { slot: r.u8()?, side: side_from(r.u8()?)? },
                    6 => Change::FriendlyFire(r.bool()?),
                    7 => Change::Bases(r.u8()?),
                    8 => Change::Session(read_session(&mut r)?),
                    9 => Change::Counting(r.bool()?),
                    10 => Change::Results(read_results(&mut r)?),
                    k => bail!("no such change as {k}"),
                });
            }
            let slots = r.u8()? as usize;
            befores.resize_with(slots.max(befores.len()), Before::default);
            let inputs = befores[..slots].iter_mut().map(|b| r.input(b)).collect::<Result<Vec<_>>>()?;
            rewound.resize(slots.max(rewound.len()), 0.0);
            let mut changed = Vec::with_capacity(slots);
            for _ in 0..slots.div_ceil(8) {
                let byte = r.u8()?;
                changed.extend((0..8).map(|i| byte >> i & 1 != 0));
            }
            for i in 0..slots {
                if changed[i] {
                    rewound[i] = r.f32()?;
                }
            }
            ticks.push(ServerTick { changes, inputs, rewind: rewound[..slots].to_vec() });
        }
        let checks = read_checks(&mut r)?;
        let radio = if version >= 19 && r.left() == 8 { Some(r.u64()?) } else { None };
        ensure!(r.left() == 0, "{} bytes left over after the recording", r.left());
        Ok(ServerRecording { version, build, flags, setup, spawns, ticks, checks, radio })
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        std::fs::write(path, self.to_bytes()).with_context(|| format!("could not write {}", path.display()))
    }

    pub fn read(path: &Path) -> Result<ServerRecording> {
        let bytes = std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
        ServerRecording::from_bytes(&bytes).with_context(|| format!("{}", path.display()))
    }
}

/// Makes a server's recording as the match is played
pub struct ServerRecorder {
    rec: ServerRecording,
    changes: Vec<Change>,
}

impl ServerRecorder {
    pub fn new(build: &str, setup: Setup, spawns: Vec<V3>, flags: crate::recording::RuleFlags) -> ServerRecorder {
        ServerRecorder { rec: ServerRecording { version: 23, build: build.to_string(), flags, setup, spawns, ticks: Vec::new(), checks: Vec::new(), radio: None }, changes: Vec::new() }
    }

    pub fn joined(&mut self, slot: usize, spawn: V3, side: Option<Side>, name: &str) {
        self.changes.push(Change::Joined { slot: slot as u8, spawn, side, name: name.to_string() });
    }

    pub fn left(&mut self, slot: usize) {
        self.changes.push(Change::Left { slot: slot as u8 });
    }

    pub fn changed(&mut self, change: Change) {
        self.changes.push(change);
    }

    /// Note a tick that has just run
    pub fn ticked(&mut self, inputs: &[Input], rewind: &[f32], sim: &Sim) {
        self.rec.ticks.push(ServerTick { changes: std::mem::take(&mut self.changes), inputs: inputs.to_vec(), rewind: rewind.to_vec() });
        let ticks = self.rec.ticks.len() as u32;
        if ticks % CHECK_EVERY == 0 {
            self.rec.checks.push((ticks, sim.checksum()));
        }
    }

    /// The recording so far, with a last checksum where it ends. The match can go on.
    pub fn recording(&self, sim: &Sim) -> ServerRecording {
        let mut rec = self.rec.clone();
        let ticks = rec.ticks.len() as u32;
        // Changes made since the last tick (players held for the lobby, say) are in the game
        // but not yet in the recording, so the game is no longer as of that tick
        if ticks % CHECK_EVERY != 0 && self.changes.is_empty() {
            rec.checks.push((ticks, sim.checksum()));
        }
        rec.radio = sim.radio_lines.then(|| sim.radio_files.hash());
        rec
    }
}

/// What a client was doing when datagrams came
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// Asking to join (`Client::connect`)
    Connect,
    /// A tick, with what the player did (`Client::tick`)
    Tick(Input),
    /// Drawing a frame (`Client::view`)
    View,
    /// A click in the lobby (`Client::lobby`)
    Lobby(LobbyCommand),
}

/// One call into the client, at a time, with the datagrams it read
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub now: f64,
    pub call: Call,
    pub received: Vec<Vec<u8>>,
}

/// What one player saw of a match
#[derive(Clone, Debug, PartialEq)]
pub struct ClientRecording {
    pub build: String,
    pub token: u32,
    /// Where the player stood before the server said, and whether they took no harm (--god)
    pub start: V3,
    pub god: bool,
    pub steps: Vec<Step>,
    /// (ticks run, checksum of the client's game after them), from 0, as it was set up
    pub checks: Vec<(u32, u64)>,
    /// Moments the player marked: the tick, and the time
    pub marks: Vec<(u32, f64)>,
    /// The format it was written in: 9 (before `Sim::body_rooms`), 10, 11 (with the rule flags) or 12 (with the legs in the snapshot). A tape made now is 12; one read
    /// keeps its own.
    pub version: u8,
    /// The rules the client's game was played by, one bit each (`recording::RuleFlags`), from its sim. Kept from format 11; an older
    /// tape reads as none, so its game is built without them.
    pub flags: crate::recording::RuleFlags,
}

/// The address a replayed client takes its server to have
const SERVER: Addr = 1;

/// A link that hands over the datagrams it is given, as from the server, and sends nothing
#[derive(Default)]
struct Tape {
    incoming: VecDeque<Vec<u8>>,
}

impl Link for Tape {
    fn send(&mut self, _to: Addr, _bytes: &[u8]) {}

    fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
        self.incoming.pop_front().map(|b| (SERVER, b))
    }
}

impl ClientRecording {
    /// Play it back through the client code. `viewed` is given each frame as it was shown: the
    /// time, what moved, the client's game and the player's slot. Fails with a `Desync` where
    /// the client's game first stops matching.
    pub fn replay(&self, mut viewed: impl FnMut(f64, &Frame, &Sim, usize)) -> Result<Sim> {
        let mut client = Client::new(SERVER, self.token, &self.build);
        // A tape holds the messages of the protocol it was made in: before the fire mode was sent (formats 9 and 10) or before an input
        // carried the scope (format 11, made before protocol 33). A replay reads them all; a live client reads its own.
        client.accept_old_protocol();
        let mut link = Tape::default();
        let mut sim: Option<Sim> = None;
        let mut ticks = 0u32;
        let mut checks = self.checks.iter().peekable();
        for step in &self.steps {
            link.incoming = step.received.iter().cloned().collect();
            match &step.call {
                Call::Connect => {
                    if let Some(setup) = client.connect(step.now, &mut link).cloned() {
                        if sim.is_none() {
                            let mut s = build_sim(&setup)?;
                            s.body_rooms &= self.version >= 10;
                            // The rules with a bit of their own are as the tape's flags say; an older tape has none
                            s.human_collision &= self.flags.has(crate::recording::RuleFlags::HUMAN_COLLISION);
                            s.fire_select &= self.flags.has(crate::recording::RuleFlags::FIRE_SELECTION);
                            s.gun_handling &= self.flags.has(crate::recording::RuleFlags::GUN_HANDLING);
                            s.terrorist_pace &= self.flags.has(crate::recording::RuleFlags::TERRORIST_PACE);
                            s.tap_growth &= self.flags.has(crate::recording::RuleFlags::TAP_GROWTH);
                            s.bullet_sight &= self.flags.has(crate::recording::RuleFlags::BULLET_SIGHT);
                            s.set_sound_layers(s.sound_layers() && self.flags.has(crate::recording::RuleFlags::SOUND_LAYERS));
                            s.activate_slot(client.slot(), self.start);
                            s.god = self.god;
                            check(&mut checks, 0, &s)?;
                            sim = Some(s);
                        }
                    }
                }
                Call::Tick(input) => {
                    let Some(sim) = sim.as_mut() else { bail!("a tick before the server let the player in") };
                    client.tick(step.now, &mut link, sim, *input);
                    ticks += 1;
                    check(&mut checks, ticks, sim)?;
                }
                Call::View => {
                    let frame = client.view(step.now);
                    if let Some(sim) = &sim {
                        viewed(step.now, &frame, sim, client.slot());
                    }
                }
                Call::Lobby(command) => client.lobby(command.clone()),
            }
        }
        sim.context("the server never let the player in")
    }

    pub fn seconds(&self) -> f64 {
        match (self.steps.first(), self.steps.last()) {
            (Some(a), Some(b)) => b.now - a.now,
            _ => 0.0,
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::new();
        // Format 11 is written as the current format (its rules and its messages read the same); the older ones keep theirs, for their
        // rules differ, and hold their lobby calls in the protocol they were made in
        let written = if self.version == 11 { 12 } else { self.version };
        w.0.extend_from_slice(match written { 12.. => CLIENT_MAGIC, 11 => CLIENT_MAGIC_11, 10 => CLIENT_MAGIC_10, _ => CLIENT_MAGIC_9 });
        w.string(&self.build);
        if written >= 11 {
            w.u32(self.flags.bits());
        }
        w.u32(self.token);
        w.v3(self.start);
        w.bool(self.god);
        w.u32(self.steps.len() as u32);
        let mut before = Before::default();
        for step in &self.steps {
            match &step.call {
                Call::Connect => w.u8(0),
                Call::Tick(input) => {
                    w.u8(1);
                    w.input(input, &mut before);
                }
                Call::View => w.u8(2),
                Call::Lobby(command) => {
                    w.u8(3);
                    let mut msg = ToServer::Lobby { token: 0, seq: 0, generation: 0, command: command.clone() }.encode();
                    if written <= 10 {
                        msg[2] = crate::net::proto::PROTOCOL_BEFORE_FIRE_MODE;
                    }
                    w.varint(msg.len() as u32);
                    w.0.extend_from_slice(&msg);
                }
            }
            w.u64(step.now.to_bits());
            w.varint(step.received.len() as u32);
            for d in &step.received {
                w.varint(d.len() as u32);
                w.0.extend_from_slice(d);
            }
        }
        write_checks(&mut w, &self.checks);
        w.u32(self.marks.len() as u32);
        for &(tick, now) in &self.marks {
            w.u32(tick);
            w.u64(now.to_bits());
        }
        w.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<ClientRecording> {
        let mut r = Reader::new(bytes);
        let magic = r.take(CLIENT_MAGIC.len())?;
        ensure!(magic == CLIENT_MAGIC || magic == CLIENT_MAGIC_11 || magic == CLIENT_MAGIC_10 || magic == CLIENT_MAGIC_9, "not a client recording (or one from another version)");
        let version = magic[CLIENT_MAGIC.len() - 1];
        let build = r.string()?;
        let flags = if version >= 11 { crate::recording::RuleFlags::from_bits(r.u32()?)? } else { crate::recording::RuleFlags::default() };
        let (token, start, god) = (r.u32()?, r.v3()?, r.bool()?);
        let n = r.u32()? as usize;
        let mut steps = Vec::with_capacity(n.min(1 << 20));
        let mut before = Before::default();
        for _ in 0..n {
            let call = match r.u8()? {
                0 => Call::Connect,
                1 => Call::Tick(r.input(&mut before)?),
                2 => Call::View,
                3 => {
                    let len = r.varint()? as usize;
                    let ToServer::Lobby { command, .. } = ToServer::decode_old(r.take(len)?, true)? else { bail!("a lobby call that is not one") };
                    Call::Lobby(command)
                }
                k => bail!("no such call as {k}"),
            };
            let now = f64::from_bits(r.u64()?);
            let received = (0..r.varint()?).map(|_| {
                let len = r.varint()? as usize;
                Ok(r.take(len)?.to_vec())
            }).collect::<Result<Vec<_>>>()?;
            steps.push(Step { now, call, received });
        }
        let checks = read_checks(&mut r)?;
        let marks = (0..r.u32()?).map(|_| Ok((r.u32()?, f64::from_bits(r.u64()?)))).collect::<Result<Vec<_>>>()?;
        ensure!(r.left() == 0, "{} bytes left over after the recording", r.left());
        Ok(ClientRecording { build, token, start, god, steps, checks, marks, version, flags })
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        std::fs::write(path, self.to_bytes()).with_context(|| format!("could not write {}", path.display()))
    }

    pub fn read(path: &Path) -> Result<ClientRecording> {
        let bytes = std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
        ClientRecording::from_bytes(&bytes).with_context(|| format!("{}", path.display()))
    }
}

/// Makes a client's recording as the player plays. The client must keep what it receives
/// (`Client::start_tape`) from before it asks to join.
pub struct ClientRecorder {
    rec: ClientRecording,
    ticks: u32,
}

impl ClientRecorder {
    pub fn new(build: &str, token: u32) -> ClientRecorder {
        ClientRecorder { rec: ClientRecording { build: build.to_string(), token, start: [0.0; 3], god: false, steps: Vec::new(), checks: Vec::new(), marks: Vec::new(), version: 12, flags: Default::default() }, ticks: 0 }
    }

    /// After `Client::connect` at `now`
    pub fn connected(&mut self, now: f64, client: &mut Client) {
        self.rec.steps.push(Step { now, call: Call::Connect, received: client.take_tape() });
    }

    /// The game is set up from what the server said: the player stands at `start` until the
    /// server says where they are
    pub fn began(&mut self, start: V3, god: bool, sim: &Sim) {
        (self.rec.start, self.rec.god) = (start, god);
        // The rules the client's game has, which an older tape leaves to the build
        self.rec.flags = crate::recording::RuleFlags::of_sim(sim);
        self.rec.checks.push((0, sim.checksum()));
    }

    /// After `Client::tick` at `now` with `input`
    pub fn ticked(&mut self, now: f64, input: Input, client: &mut Client, sim: &Sim) {
        self.rec.steps.push(Step { now, call: Call::Tick(input), received: client.take_tape() });
        self.ticks += 1;
        if self.ticks % CHECK_EVERY == 0 {
            self.rec.checks.push((self.ticks, sim.checksum()));
        }
    }

    /// After `Client::view` at `now`
    pub fn viewed(&mut self, now: f64) {
        self.rec.steps.push(Step { now, call: Call::View, received: Vec::new() });
    }

    /// After `Client::lobby` at `now`
    pub fn lobby(&mut self, now: f64, command: LobbyCommand) {
        self.rec.steps.push(Step { now, call: Call::Lobby(command), received: Vec::new() });
    }

    /// The player marks this moment, to find it later
    pub fn mark(&mut self, now: f64) {
        self.rec.marks.push((self.ticks, now));
    }

    /// The recording so far, with a last checksum where it ends
    pub fn recording(&self, sim: &Sim) -> ClientRecording {
        let mut rec = self.rec.clone();
        if self.ticks % CHECK_EVERY != 0 {
            rec.checks.push((self.ticks, sim.checksum()));
        }
        rec
    }
}

fn write_checks(w: &mut Writer, checks: &[(u32, u64)]) {
    w.u32(checks.len() as u32);
    for &(tick, sum) in checks {
        w.u32(tick);
        w.u64(sum);
    }
}

fn read_checks(r: &mut Reader) -> Result<Vec<(u32, u64)>> {
    (0..r.u32()?).map(|_| Ok((r.u32()?, r.u64()?))).collect()
}

/// Compare the game after `ticks` with the recorded checksum for then, if there is one
fn check<'a>(checks: &mut std::iter::Peekable<impl Iterator<Item = &'a (u32, u64)>>, ticks: u32, sim: &Sim) -> Result<(), Desync> {
    while let Some(&&(tick, sum)) = checks.peek() {
        if tick > ticks {
            break;
        }
        checks.next();
        if tick == ticks && sum != sim.checksum() {
            return Err(Desync { tick, recorded: sum, found: sim.checksum() });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tape() -> ServerRecording {
        let setup = crate::net::lab::demo_setup();
        let sim = build_sim(&setup).unwrap();
        ServerRecorder::new("test", setup, Vec::new(), crate::recording::RuleFlags::of_sim(&sim)).recording(&sim)
    }

    /// A tape made now as the writer of format `magic` made it: the same bytes under that magic, without the radio lines'
    /// hash before format 19
    fn as_format(magic: u8) -> Vec<u8> {
        let tape = tape();
        let at = SERVER_MAGIC.len() + 2 + tape.build.len();
        let mut bytes = if magic < 19 { ServerRecording { radio: None, ..tape }.to_bytes() } else { tape.to_bytes() };
        // The rule flags (format 23) follow the build
        if magic < 23 {
            bytes.drain(at..at + 4);
        }
        bytes[7] = magic;
        bytes
    }

    /// A tape as the writer before the rule of walking against a body's own rooms made it: the same bytes under the older magic
    fn old_tape_bytes() -> Vec<u8> {
        let bytes = as_format(0x0d);
        bytes
    }

    #[test]
    fn a_server_tape_of_the_old_format_replays_without_the_body_rooms_rule() {
        let old = ServerRecording::from_bytes(&old_tape_bytes()).unwrap();
        assert!(!old.start().unwrap().body_rooms);
        assert_eq!(old.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
    }

    #[test]
    fn a_server_tape_made_now_has_the_body_rooms_rule_and_keeps_its_version_when_written_again() {
        let new = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert!(new.start().unwrap().body_rooms);
        assert_ne!(tape().to_bytes()[7], 0x0d, "a new tape has a magic of its own");
        // An old tape written again is still an old tape
        let old = ServerRecording::from_bytes(&old_tape_bytes()).unwrap();
        assert_eq!(old.to_bytes()[7], 0x0d);
        assert_eq!(old.to_bytes(), old_tape_bytes());
    }

    /// A tape as the writer before the closed head aim made it: format 14
    fn tape_14_bytes() -> Vec<u8> {
        let bytes = as_format(0x0e);
        bytes
    }

    #[test]
    fn a_server_tape_of_format_14_replays_without_the_closed_head_aim_and_stays_format_14() {
        let old = ServerRecording::from_bytes(&tape_14_bytes()).unwrap();
        let sim = old.start().unwrap();
        assert!(!sim.closed_head_aim && sim.body_rooms);
        assert_eq!(old.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
        assert_eq!(old.to_bytes(), tape_14_bytes());
        // And one of format 13 has neither rule
        let older = ServerRecording::from_bytes(&old_tape_bytes()).unwrap().start().unwrap();
        assert!(!older.closed_head_aim && !older.body_rooms);
        // A tape made now has the rule, under a magic of its own
        let new = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert!(new.start().unwrap().closed_head_aim);
        assert_eq!(tape().to_bytes()[7], 0x17);
    }

    #[test]
    fn a_server_tape_of_format_15_replays_without_the_hostage_rule_and_stays_format_15() {
        let bytes = as_format(0x0f);
        let old = ServerRecording::from_bytes(&bytes).unwrap();
        let sim = old.start().unwrap();
        assert!(!sim.hostage_enemy && sim.closed_head_aim && sim.body_rooms);
        assert_eq!(old.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
        assert_eq!(old.to_bytes(), bytes);
        // Nor does one of format 14
        let older = ServerRecording::from_bytes(&tape_14_bytes()).unwrap().start().unwrap();
        assert!(!older.hostage_enemy);
        // A tape made now has the rule, under a magic of its own
        let new = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert!(new.start().unwrap().hostage_enemy);
        assert_eq!(tape().to_bytes()[7], 0x17);
    }

    #[test]
    fn a_server_tape_of_format_16_replays_with_the_older_hunt_and_stays_format_16() {
        let bytes = as_format(0x10);
        let old = ServerRecording::from_bytes(&bytes).unwrap();
        let sim = old.start().unwrap();
        assert!(!sim.hunt_holds && sim.hostage_enemy && sim.closed_head_aim && sim.body_rooms);
        assert_eq!(old.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
        assert_eq!(old.to_bytes(), bytes);
        // Nor does one of format 15 or 14
        let bytes_15 = as_format(0x0f);
        assert!(!ServerRecording::from_bytes(&bytes_15).unwrap().start().unwrap().hunt_holds);
        assert!(!ServerRecording::from_bytes(&tape_14_bytes()).unwrap().start().unwrap().hunt_holds);
        // A tape made now has the rule, under a magic of its own
        let new = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert!(new.start().unwrap().hunt_holds);
        assert_eq!((new.version, tape().to_bytes()[7]), (23, 0x17));
    }

    #[test]
    fn a_server_tape_of_format_17_or_18_replays_without_the_radio_lines_and_keeps_its_format() {
        for (format, magic) in [(17u8, 0x11u8), (18, 0x12)] {
            let bytes = as_format(magic);
            let old = ServerRecording::from_bytes(&bytes).unwrap();
            let sim = old.start().unwrap();
            assert!(!sim.radio_lines && sim.hunt_holds && sim.hostage_enemy, "format {format}");
            assert_eq!(old.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
            assert_eq!((old.version, old.to_bytes()), (format, bytes));
        }
        // Nor does one of format 16
        let bytes_16 = as_format(0x10);
        assert!(!ServerRecording::from_bytes(&bytes_16).unwrap().start().unwrap().radio_lines);
        // A tape made now has the rule, under a magic of its own
        let new = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert!(new.start().unwrap().radio_lines);
        assert_eq!((new.version, tape().to_bytes()[7]), (23, 0x17));
        // and the radio lines' lengths it was played with: a game with others refuses it
        let here = build_sim(&crate::net::lab::demo_setup()).unwrap().radio_files.hash();
        assert_eq!(new.radio, Some(here));
        let other = ServerRecording { radio: Some(here ^ 1), ..new.clone() };
        let refused = ServerRecording::from_bytes(&other.to_bytes()).unwrap().start().err().map(|e| e.to_string()).unwrap_or_default();
        assert!(refused.contains("radio line files of other lengths"), "{refused}");
    }

    #[test]
    fn a_server_tape_of_format_17_to_21_replays_with_the_floors_before_and_keeps_its_format() {
        for format in [0x11u8, 0x14, 0x15] {
            let bytes = as_format(format);
            let old = ServerRecording::from_bytes(&bytes).unwrap();
            assert_eq!(old.version, format);
            let sim = old.start().unwrap();
            assert!(!sim.area_floors && sim.hunt_holds, "format {format}");
            assert_eq!(sim.walk_sweep, format >= 0x15, "format {format}");
            assert_eq!(old.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
            assert_eq!(old.to_bytes(), bytes);
        }
        // A tape made now has the rule, under a magic of its own
        let new = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert!(new.start().unwrap().area_floors);
        assert_eq!((new.version, tape().to_bytes()[7]), (23, 0x17));
    }

    #[test]
    fn a_server_tape_of_format_17_to_20_replays_with_the_sweep_before_and_keeps_its_format() {
        for format in [0x11u8, 0x12, 0x13, 0x14] {
            let bytes = as_format(format);
            let old = ServerRecording::from_bytes(&bytes).unwrap();
            assert_eq!(old.version, format);
            let sim = old.start().unwrap();
            assert!(!sim.walk_sweep && sim.hunt_holds, "format {format}");
            assert_eq!(sim.grenade_location, format >= 0x14, "format {format}");
            assert_eq!(old.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
            assert_eq!(old.to_bytes(), bytes);
        }
        // A tape made now has the rule, under a magic of its own
        let new = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert!(new.start().unwrap().walk_sweep);
        assert_eq!((new.version, tape().to_bytes()[7]), (23, 0x17));
    }

    #[test]
    fn a_server_tape_of_format_17_to_19_replays_with_the_older_grenade_location_and_keeps_its_format() {
        for format in [0x11u8, 0x12, 0x13] {
            let bytes = as_format(format);
            let old = ServerRecording::from_bytes(&bytes).unwrap();
            assert_eq!(old.version, format);
            let sim = old.start().unwrap();
            assert!(!sim.grenade_location && sim.hunt_holds && sim.hostage_enemy && sim.closed_head_aim && sim.body_rooms, "format {format}");
            assert_eq!(sim.radio_lines, format >= 0x13, "format {format}");
            assert_eq!(old.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
            assert_eq!(old.to_bytes(), bytes);
        }
        // Nor does one of format 16
        assert!(!ServerRecording::from_bytes(&as_format(0x10)).unwrap().start().unwrap().grenade_location);
        // A tape made now has the rule, under a magic of its own, and keeps the radio lines' hash
        let new = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert!(new.start().unwrap().grenade_location && new.radio.is_some());
        assert_eq!((new.version, tape().to_bytes()[7]), (23, 0x17));
    }

    #[test]
    fn a_server_tape_of_format_22_replays_without_men_passing_as_the_original_and_one_made_now_has_it() {
        let bytes = as_format(0x16);
        let old = ServerRecording::from_bytes(&bytes).unwrap();
        assert_eq!(old.version, 0x16);
        let sim = old.start().unwrap();
        assert!(!sim.human_collision && sim.area_floors);
        assert_eq!(old.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
        assert_eq!(old.to_bytes(), bytes);
        // Nor does one of format 21
        assert!(!ServerRecording::from_bytes(&as_format(0x15)).unwrap().start().unwrap().human_collision);
        let new = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert!(new.start().unwrap().human_collision);
        assert_eq!((new.version, tape().to_bytes()[7]), (23, 0x17));
    }

    // From format 23 the tape holds the rule flags after its build: bit 0 is men passing each other (`Sim::human_collision`); a tape with
    // it clear replays without, and a bit this build does not know is refused
    #[test]
    fn a_server_tape_of_format_23_keeps_men_passing_as_the_original_as_bit_0_of_its_rule_flags() {
        let at = SERVER_MAGIC.len() + 2 + tape().build.len();
        let bytes = tape().to_bytes();
        assert_eq!(bytes[at..at + 4], 16447u32.to_le_bytes(), "bit 0 men passing, bit 1 fire selection, bit 2 terrorist pace, bit 3 gun handling, bit 4 kept growth, bit 5 sight, bit 14 the mods' lists");
        let clear = ServerRecording { flags: crate::recording::RuleFlags::default(), ..tape() };
        let clear_bytes = clear.to_bytes();
        assert_eq!((clear_bytes[7], clear_bytes[at..at + 4].to_vec()), (0x17, 0u32.to_le_bytes().to_vec()));
        let back = ServerRecording::from_bytes(&clear_bytes).unwrap();
        assert_eq!(back.version, 23);
        assert!(!back.start().unwrap().human_collision && !back.start().unwrap().gun_handling);
        assert_eq!(back.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
        let mut unknown = bytes;
        unknown[at..at + 4].copy_from_slice(&(1u32 | 1 << 20).to_le_bytes());
        let err = ServerRecording::from_bytes(&unknown).unwrap_err().to_string();
        assert!(err.contains("rule flag"), "{err}");
    }

    // Bit 1 of the flags is the fire mode (`Sim::fire_select`): a tape with it clear (and a tape of format 22, which has no flags)
    // replays with the selector off, one with it set on, and both bits set round-trip
    #[test]
    fn a_server_tape_has_the_fire_mode_as_bit_1_of_its_rule_flags_and_a_format_22_tape_plays_without() {
        use crate::recording::RuleFlags;
        let at = SERVER_MAGIC.len() + 2 + tape().build.len();
        let both = ServerRecording::from_bytes(&tape().to_bytes()).unwrap();
        assert_eq!(both.flags.bits(), RuleFlags::HUMAN_COLLISION | RuleFlags::FIRE_SELECTION | RuleFlags::GUN_HANDLING | RuleFlags::TERRORIST_PACE | RuleFlags::TAP_GROWTH | RuleFlags::BULLET_SIGHT | RuleFlags::SOUND_LAYERS);
        assert!(both.start().unwrap().fire_select && both.start().unwrap().human_collision);
        let fire_clear = ServerRecording { flags: RuleFlags::from_bits(RuleFlags::HUMAN_COLLISION).unwrap(), ..tape() };
        let bytes = fire_clear.to_bytes();
        assert_eq!(bytes[at..at + 4], 1u32.to_le_bytes());
        let back = ServerRecording::from_bytes(&bytes).unwrap();
        let sim = back.start().unwrap();
        assert!(!sim.fire_select && sim.human_collision);
        assert_eq!(back.replay().map(|_| ()).map_err(|e| e.to_string()), Ok(()));
        let only = ServerRecording { flags: RuleFlags::from_bits(RuleFlags::FIRE_SELECTION).unwrap(), ..tape() };
        let sim = ServerRecording::from_bytes(&only.to_bytes()).unwrap().start().unwrap();
        assert!(sim.fire_select && !sim.human_collision);
        // A tape of format 22 has no flags: its game is built without either rule
        let old = ServerRecording::from_bytes(&as_format(0x16)).unwrap();
        let sim = old.start().unwrap();
        assert!(!sim.fire_select && !sim.human_collision);
    }

    /// A hosted CR02 game of 12 s with one operative far from the shed, as a server of version `version` ran it (the rule of
    /// walking against a body's own rooms is on from 14, the closed head aim from 15): the tape, which crosses checksum boundaries, and where the game ended
    fn cr02_tape(version: u8) -> Option<(ServerRecording, Vec<V3>)> {
        let (map, mission) = ("data/map/CR02/cr02.map", "data/mission/CR02_ASLMed.mdf");
        if !std::path::Path::new(map).exists() || !std::path::Path::new(mission).exists() {
            return None;
        }
        let setup = Setup { map: map.to_string(), mission: Some(mission.to_string()), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = build_sim(&setup).ok()?;
        sim.body_rooms &= version >= 14;
        sim.closed_head_aim &= version >= 15;
        sim.hostage_enemy &= version >= 16;
        sim.hunt_holds &= version >= 17;
        sim.radio_lines &= version >= 19;
        sim.grenade_location &= version >= 20;
        sim.walk_sweep &= version >= 21;
        sim.area_floors &= version >= 22;
        sim.human_collision &= version >= 23;
        sim.fire_select &= version >= 23;
        sim.terrorist_pace &= version >= 23;
        let spawn = [30310.0, 32803.0, 35990.0];
        sim.spawns = vec![spawn];
        let mut recorder = ServerRecorder::new("test", setup, vec![spawn], crate::recording::RuleFlags::of_sim(&sim));
        let slot = sim.add_player(spawn)?;
        let who = sim.occupant(slot);
        sim.names.push((who, "a".to_string()));
        recorder.joined(slot, spawn, None, "a");
        for _ in 0..720 {
            let inputs = [Input::default()];
            sim.tick(&inputs, TICK);
            recorder.ticked(&inputs, &[0.0], &sim);
        }
        let mut tape = recorder.recording(&sim);
        tape.version = version;
        Some((tape, sim.npcs.iter().map(|n| n.pos).collect()))
    }

    #[test]
    fn a_hosted_tape_replays_with_the_rule_of_its_version_after_it_is_written_and_read_again() {
        let (Some((old, old_ended)), Some((new, new_ended))) = (cr02_tape(13), cr02_tape(14)) else { return };
        for (tape, ended) in [(old, old_ended.clone()), (new, new_ended.clone())] {
            let version = tape.version;
            let back = ServerRecording::from_bytes(&tape.to_bytes()).unwrap();
            assert_eq!(back.version, version);
            let sim = back.replay().unwrap_or_else(|d| panic!("version {version}: {d}"));
            assert_eq!(sim.npcs.iter().map(|n| n.pos).collect::<Vec<_>>(), ended, "version {version}");
        }
        assert_ne!(old_ended, new_ended, "no body walked differently with the rule: the tapes cannot tell the rules apart");
    }
}
