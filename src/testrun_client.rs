//! The test run in the client: it chooses what to play (see testrun.rs), sets each scene up with
//! its steps once the level is in play, takes the verdict keys, writes the results and the marks,
//! and carries on to the next test, in this process when the next scene is on the same level
//! and by starting the game again when it is not.

use std::path::PathBuf;
use rogue_reborn::binds::{Action, Input};
use rogue_reborn::collision::Player;
use rogue_reborn::mission::{self, Alertness};
use rogue_reborn::sim::characters::place_scene_character;
use rogue_reborn::sim::squad::Squad;
use rogue_reborn::sim::{Event, Sim};
use rogue_reborn::live::{self, Snapshot, TestInfo};
use rogue_reborn::eventlog::Trace;
use rogue_reborn::roster;
use rogue_reborn::telemetry::{AiEvent, AiWatch, Sink};
use rogue_reborn::testrun::{self, Card, Cmd, Control, Effect, Entry, Handled, List, Phase, Record, Run, SceneInfo, Step, Test};
use rogue_reborn::drawn::{self, Drawn, Tally};
use rogue_reborn::testrun_expect::{Check, Tracker};
use rogue_reborn::testrun_perf::Frames;
use rogue_reborn::testrun_replay::{self, SceneLog, SceneReplay};
use crate::args::Args;
use crate::input::Controls;

/// Frames after a scene is staged before a hidden run takes its picture
const SETTLE_FRAMES: u32 = 6;
/// The frame a scene's steps begin on, once the level's first frames have drawn
const BEGIN_FRAME: u32 = 3;
/// Seconds after a position or a look before the steps that read where the player faces go on
const SETTLE_SECONDS: f32 = 0.2;
/// Seconds a scene played without a tester runs past the time its steps and expect lines need
const CHECK_GRACE: f32 = 2.0;
/// The note a mark asked for by the control file carries
const CONTROL_NOTE: &str = "marked by the control file";

/// What the game is, for the state a reader outside is given
#[derive(Clone, Debug, Default)]
pub struct LiveInfo {
    pub level: String,
    pub mission: Option<String>,
    pub difficulty: String,
}

/// How the scene being played stands against its expect lines and its frame budget
#[derive(Default)]
struct SceneState {
    tracker: Tracker,
    stuck: u32,
    deaths: u32,
    gaps: u32,
    /// The game time the scene's steps began to run the game
    t0: Option<f32>,
    frames: Frames,
    budget: f32,
    seed: u64,
    /// The scene's time at which a scene played without a tester is over
    end_at: f32,
    /// The scene's time at the last frame
    last_t: f32,
    /// The player's health when the scene began and its lowest since, and the frag blasts that shook them
    hp: Option<(f32, f32)>,
    blasts: u32,
    /// What the renderer drew, frame by frame (`drawn.rs`)
    tally: Tally,
    /// The voice files the team's radio has started in the scene, in order
    voices: Vec<String>,
    /// The music files started in the scene (`track31.wav`), in order
    music: Vec<String>,
    /// The player's room order and what it did to its room
    room: rogue_reborn::testrun_expect::RoomTrack,
}

#[derive(Default)]
pub struct TestRunClient {
    pub run: Option<Run>,
    control: Control,
    root: Option<PathBuf>,
    /// The key that hides the card is held
    pub hide: bool,
    /// The records and effects the keys asked for, which the frame carries out
    pending: Vec<Effect>,
    steps: Option<Steps>,
    /// The test whose scene this process has set up, to know when the next can follow it
    loaded: Option<Test>,
    /// Where a restart should go on, which the main loop acts on
    pub restart: Option<String>,
    /// A hidden run that only sets a scene up
    setup_only: bool,
    /// Frames since the steps were done
    settled: Option<u32>,
    sink: Option<Sink>,
    watch: AiWatch,
    /// The game time the next roster line is due, and whether the mission's start and end are written
    roster_at: f32,
    /// The roster of the last snapshot, as JSON array, and the game time it was made at
    roster_cache: Option<(f32, String)>,
    mission_began: bool,
    mission_ended: bool,
    summary: Option<Vec<Record>>,
    /// What a step made happen, which the telemetry reads with the next tick's events
    carry: Vec<Event>,
    /// The scene is set up and under way, so what the AI does is the test's to record
    recording: bool,
    /// The scene is played through without anyone looking, and ends the program with its result
    check: bool,
    /// Whether the game was started with --god: the only god mode a scene begins with
    god_arg: bool,
    /// A recording has begun to be played (its god mode is reset once)
    replay_began: bool,
    /// What a hidden run prints is a line of JSON
    json: bool,
    scene: SceneState,
    /// A recording to play back, until the main loop takes it
    replay_log: Option<SceneLog>,
    replaying: bool,
    replay_done: bool,
    /// The control file asked for a mark, which is taken as soon as the card asks its question
    want_mark: bool,
    /// What the program ends with
    pub exit_code: i32,
    /// A check with --clip has ended its scene: the game draws once more, finishes the clip and stops
    pub clip_over: bool,
    clip: bool,
    /// How many ticks a frame the game runs while a long wait of the scene's steps goes by (0 or 1: as usual)
    pub fast: u32,
    /// The wall time setup began, for the watchdog
    setup_began: Option<f32>,
    /// The control file asked for a skip, which is taken at the next frame
    want_skip: bool,
    /// The settings as the player had them when the test run began: what a card changes is put back
    /// when the next one is staged in the same game, and the config file is not written during a run
    pub settings: Vec<(rogue_reborn::cvar::CvarId, rogue_reborn::cvar::Value)>,
    pub info: LiveInfo,
    /// The quick menu as the main loop last saw it, for the scene's lines
    pub menu: rogue_reborn::testrun_expect::MenuFacts,
    /// Seconds the game has stood still under the quick menu: the scene's clock (its steps' waits,
    /// its lines' `after` and its end) is the game's time and these, so a scene goes on through it
    pub held: f32,
}

/// Writes a scene as a regression test into the `regress` folder of the lists, and ends the program
fn regress(lists: &[List], list: &str, test: &str) -> ! {
    let Some((l, t)) = lists.iter().find(|l| l.id == list).and_then(|l| l.test(test).map(|t| (l, t))) else {
        eprintln!("no test {test} in a list {list}");
        std::process::exit(2);
    };
    let (name, text) = testrun::regress_text(l, t).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let dir = std::env::var_os("RR_TEST_RUNS").map(PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(|| PathBuf::from("test-runs")).join("regress");
    let path = dir.join(&name);
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, text)) {
        eprintln!("could not write {}: {e}", path.display());
        std::process::exit(1);
    }
    println!("wrote {}", path.display());
    std::process::exit(0)
}

fn level_known(name: &str) -> bool {
    // Without the game's data there is nothing to check a level against
    !std::path::Path::new("data/map").is_dir() || rogue_reborn::levels::find_level(name).is_ok()
}

/// What the lists say is wrong, printed; whether anything is
fn lint_lists(lists: &[List]) -> bool {
    let mut bad = false;
    for list in lists {
        let found = testrun::lint(list, &level_known);
        for line in &found {
            println!("{line}");
        }
        bad |= !found.is_empty();
        println!("{}: {} tests{}", list.id, list.tests.len(), if found.is_empty() { ", no problems" } else { "" });
    }
    bad
}

impl TestRunClient {
    pub fn off() -> TestRunClient {
        TestRunClient::default()
    }

    /// Reads the options for a test run: checks the lists (and ends the program) for `lint`, or
    /// chooses the tests to play, and sets the first test's level, mission and team into `args`.
    /// Without a test run, a game opens the events file (a hidden run only if `--telemetry` asks
    /// for it, and `--no-telemetry` stops it).
    pub fn start(args: &mut Args) -> TestRunClient {
        let mut me = TestRunClient::off();
        let root = testrun::data_dir();
        // A recording of a scene names the scene it is of
        if let Some(path) = args.testrun_replay.clone() {
            let file = if path.is_dir() { path.join(testrun_replay::FILE) } else { path };
            let log = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display())).and_then(|t| SceneLog::from_text(&t)).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2);
            });
            if !log.header.exact {
                eprintln!("warning: this scene carried on the level the test before it left, so it is not played again from its own beginning and may not match");
            }
            args.testrun_setup = Some((log.header.list.clone(), log.header.test.clone()));
            args.seed = Some(log.header.seed);
            me.replay_log = Some(log);
        }
        me.check = args.testrun_check;
        me.clip = args.clip_dir.is_some();
        me.god_arg = args.god;
        me.json = args.json;
        // A scene played through without anyone looking has no window on screen
        if me.check && args.screenshot.is_none() && !args.dump {
            args.screenshot = Some(std::env::temp_dir().join(format!("rr-testrun-check-{}.png", std::process::id())));
        }
        let hidden = args.screenshot.is_some() || args.dump;
        let writes = !args.no_telemetry && (args.telemetry || !hidden);
        if args.testrun.is_none() && args.testrun_setup.is_none() {
            // A game keeps its record, and a hidden run its kill feed and roster, in memory
            me.sink = Some(if writes { session_sink(root.as_deref()).unwrap_or_default() } else { Sink::default() });
            return me;
        }
        let source = args.testrun.as_deref().filter(|s| !s.is_empty() && *s != "lint" && *s != "regress");
        let lists = testrun::load_lists(source).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2);
        });
        if args.testrun.as_deref() == Some("lint") {
            std::process::exit(i32::from(lint_lists(&lists)));
        }
        if let Some((list, test)) = &args.testrun_regress {
            regress(&lists, list, test);
        }
        // A list that is wrong is not played
        if lists.iter().any(|l| !testrun::lint(l, &level_known).is_empty()) {
            lint_lists(&lists);
            eprintln!("the lists above have problems: nothing is played");
            std::process::exit(1);
        }
        let build = option_env!("GIT_HASH").unwrap_or("unknown");
        let (queue, at) = match (&args.testrun_at, &args.testrun_setup) {
            (Some(word), _) => testrun::parse_queue_word(word).unwrap_or_else(|| {
                eprintln!("--testrun-at expects what a restart gives it");
                std::process::exit(2);
            }),
            (None, Some((list, test))) => {
                if args.screenshot.is_none() && !args.dump {
                    eprintln!("--testrun-setup runs hidden: give it --screenshot FILE or --dump");
                    std::process::exit(2);
                }
                if lists.iter().find(|l| l.id == *list).and_then(|l| l.test(test)).is_none() {
                    eprintln!("no test {test} in a list {list}");
                    std::process::exit(2);
                }
                me.setup_only = true;
                (vec![Entry { list: list.clone(), test: test.clone() }], 0)
            }
            (None, None) => {
                let Some(root) = root.as_deref() else {
                    eprintln!("no folder for the results: set HOME or XDG_DATA_HOME");
                    std::process::exit(2);
                };
                (testrun::queue(&lists, &|id| testrun::read_records(&testrun::results_file(root, id))), 0)
            }
        };
        if queue.is_empty() {
            println!("nothing to play: every test of every list is done");
            std::process::exit(0);
        }
        let marks = root.as_deref().and_then(|r| std::fs::read_dir(testrun::marks_dir(r)).ok()).map_or(0, |d| d.count() as u32);
        let run = Run::new(lists, queue, at, build, marks);
        let Some((_, test)) = run.current() else {
            eprintln!("--testrun-at names a test that is not in the lists");
            std::process::exit(2);
        };
        apply(args, test);
        let loaded = test.clone();
        me.loaded = Some(loaded.clone());
        me.run = Some(run);
        me.reset_scene(&loaded);
        me.root = root.clone();
        // A hidden run (a check, a setup) writes no file unless --telemetry asks
        me.sink = if !writes || (me.setup_only && !args.telemetry) { Some(Sink::default()) } else { session_sink(root.as_deref()).or_else(|| Some(Sink::default())) };
        me
    }

    pub fn on(&self) -> bool {
        self.run.as_ref().is_some_and(Run::on)
    }

    pub fn note_open(&self) -> bool {
        self.run.as_ref().is_some_and(Run::note_open)
    }

    /// The window lost focus: no modifier or hide key stays held
    pub fn let_go(&mut self) {
        self.control.let_go();
        self.hide = false;
    }

    /// A key or a pad button: whether the run takes it, and what comes of it
    pub fn key(&mut self, input: Input, down: bool, repeat: bool) -> Handled {
        let Some(run) = self.run.as_mut().filter(|r| r.on()) else { return Handled::Pass };
        // Only the card's own phases take keys; any key goes on from a list error or a summary
        let note = run.note_open();
        let handled = self.control.key(input, down, repeat, note);
        match handled {
            Handled::Pass if down && !repeat && !matches!(input, Input::Escape | Input::Grave | Input::RightCtrl) && matches!(run.phase, Phase::Summary | Phase::Error { .. }) => {
                self.pending.extend(run.any_key());
                Handled::Swallow
            }
            Handled::Cmd(cmd, pad) => {
                self.pending.extend(run.command(cmd, pad));
                handled
            }
            Handled::Hide(held) => {
                self.hide = held;
                handled
            }
            other => other,
        }
    }

    pub fn typed(&mut self, ch: char) -> bool {
        match self.run.as_mut() {
            Some(run) if run.note_open() => {
                if !self.control.eats(ch) {
                    run.typed(ch);
                }
                true
            }
            // The redo key's 6 comes after the note box has closed
            _ if self.control.eats(ch) => true,
            _ => false,
        }
    }

    /// What the card says now, if one shows
    pub fn card(&mut self, key: &dyn Fn(&str) -> String) -> Option<Card> {
        let run = self.run.as_ref().filter(|r| r.on())?;
        if self.hide {
            return None;
        }
        if run.phase == Phase::Summary {
            if self.summary.is_none() {
                self.summary = self.root.as_deref().zip(run.shown()).map(|(root, (list, _))| testrun::read_records(&testrun::results_file(root, &list.id)));
            }
            return run.card_with(self.summary.as_deref().unwrap_or_default(), key);
        }
        self.summary = None;
        run.card_with(&[], key)
    }

    /// Whether a hidden run is to wait before it takes its picture: for the scene to be staged, for
    /// a check to be over, for a recording to be played
    pub fn staging(&self) -> bool {
        if self.run.is_none() || !self.setup_only {
            return false;
        }
        if self.check {
            return true;
        }
        if self.replaying {
            return !self.replay_done;
        }
        self.settled.is_none_or(|n| n < SETTLE_FRAMES)
    }

    /// The scene begins again: its checks, its frame times and its count of what happened
    fn reset_scene(&mut self, test: &Test) {
        let tracker = Tracker::new(&test.expect);
        let steps: f32 = test.steps.iter().map(Step::seconds).sum();
        self.scene = SceneState { end_at: steps.max(tracker.horizon()) + CHECK_GRACE, budget: test.fps, seed: test.seed_value(), tracker, ..SceneState::default() };
        if let Some(run) = self.run.as_mut() {
            run.scene = SceneInfo { seed: Some(self.scene.seed), checks: self.scene.tracker.lines().map(|(e, c)| (e.text.clone(), c)).collect(), ..SceneInfo::default() };
        }
    }

    /// The log a scene being played is kept in, for the recording a mark writes
    pub fn new_log(&self, build: &str) -> Option<SceneLog> {
        if self.replay_log.is_some() {
            return None;
        }
        let (list, test) = self.run.as_ref()?.current()?;
        Some(SceneLog::new(testrun_replay::Header { list: list.id.clone(), test: test.id.clone(), rev: test.rev, seed: test.seed_value(), build: build.to_string(), exact: true, ..Default::default() }))
    }

    /// The recording to play back, if one was asked for
    pub fn take_replay(&mut self) -> Option<SceneReplay> {
        let log = self.replay_log.take()?;
        self.replaying = true;
        Some(SceneReplay::new(log))
    }

    /// The control file asked for a mark
    pub fn request_skip(&mut self) {
        self.want_skip = true;
    }

    pub fn request_mark(&mut self) {
        self.want_mark = true;
    }

    /// Where the test under way stands, for the state a reader outside is given
    pub fn test_info(&self) -> Option<TestInfo> {
        let run = self.run.as_ref().filter(|r| r.on())?;
        let (list, test) = run.current()?;
        Some(TestInfo {
            list: list.id.clone(), test: test.id.clone(), rev: test.rev, seed: self.scene.seed, phase: live::phase_name(&run.phase),
            t: self.scene.t0.map(|_| self.scene.last_t), checks: run.scene.checks.clone(), perf: run.scene.perf.clone(),
        })
    }

    /// The roster made this tick for the file, if there is one, for `live.json` to use too
    pub fn roster_json(&self, now: f32) -> Option<String> {
        self.roster_cache.as_ref().filter(|(t, _)| *t == now).map(|(_, j)| j.clone())
    }

    /// The round's kills so far, a line each, for the F2 dump
    pub fn kill_feed(&self) -> &[String] {
        self.sink.as_ref().map_or(&[], |s| s.kill_feed())
    }

    /// Puts what is on its way to the events file on disk (a second at most): before the program ends
    pub fn flush_log(&self) {
        if let Some(s) = self.sink.as_ref() {
            s.flush();
        }
    }

    /// What the sim noted this frame (shots, hits, kills, rounds) goes to the file and the round's
    /// kill feed; once a second of game time, the roster; and the mission's start and end.
    pub fn record(&mut self, sim: &mut Sim, squad: Option<&Squad>, me: usize) {
        if !sim.trace_on {
            return;
        }
        let traces = std::mem::take(&mut sim.trace);
        // While a scene is being put in place, what happens is no one's to read
        if self.run.is_some() && !self.recording {
            return;
        }
        let Some(sink) = self.sink.as_mut() else { return };
        let now = sim.time;
        if !self.mission_began {
            self.mission_began = true;
            let info = &self.info;
            let status = sim.mission_status();
            let (terrorists, hostages) = status.as_ref().map_or((sim.npcs.iter().filter(|n| n.mind.is_some()).count(), 0), |m| (m.terrorists_total, m.hostages_total as usize));
            let team = squad.map_or(0, |s| s.team_slots(me).len());
            sink.line(now, format!("{{\"t\":{now:.2},\"event\":\"mission_start\",\"level\":{},\"mission\":{},\"difficulty\":{},\"terrorists\":{terrorists},\"hostages\":{hostages},\"team\":{team}}}",
                json_text(&info.level), info.mission.as_deref().map_or("null".to_string(), json_text), json_text(&info.difficulty)), true);
        }
        for t in &traces {
            let long = matches!(t, Trace::Kill { .. } | Trace::Round { .. });
            sink.line(t.time(), t.to_json(), long);
            if let Some(feed) = t.feed_line(&|a| roster::name_of(sim, squad, a)) {
                sink.feed(feed);
            }
            if matches!(t, Trace::Round { what: "new", .. }) {
                sink.clear_feed();
            }
        }
        if now >= self.roster_at {
            self.roster_at = now + 1.0;
            let rows = roster::rows(sim, squad, me);
            self.roster_cache = Some((now, roster::array_json(&rows)));
            sink.line(now, roster::snapshot_json(now, me, &rows), false);
        }
        if !self.mission_ended {
            let over = sim.rules.as_ref().is_some_and(|r| r.tracker.outcome != rogue_reborn::objectives::Outcome::Going);
            if let Some(m) = sim.mission_status().filter(|_| over) {
                self.mission_ended = true;
                let outcome = if m.outcome == rogue_reborn::objectives::Outcome::Complete { "complete" } else { "failed" };
                sink.line(now, format!("{{\"t\":{now:.2},\"event\":\"mission_end\",\"outcome\":{},\"seconds\":{},\"terrorists_left\":{},\"hostages_out\":{},\"hostages_dead\":{},\"failure\":{}}}",
                    json_text(outcome), m.secs, m.terrorists_left, m.hostages_out, m.hostages_dead, m.failure.as_deref().map_or("null".to_string(), json_text)), true);
            }
        }
    }

    pub fn recent_events(&self, n: usize) -> Vec<String> {
        self.sink.as_ref().map(|s| s.recent(n)).unwrap_or_default()
    }

    /// The team's radio started the voice file `file` (as `tm_stat.wav`)
    pub fn note_voice(&mut self, file: String) {
        self.scene.voices.push(file);
    }

    /// The music started the file `file` (as `track31.wav`)
    pub fn note_music(&mut self, file: String) {
        self.scene.music.push(file);
    }

    /// The frame just drawn took `ms`: the scene's frame times
    pub fn frame(&mut self, ms: f32) {
        if self.run.is_some() && self.recording {
            self.scene.frames.push(ms);
        }
    }

    /// The AI's events of this tick: the squad's own, and what is read from the game. In a test run
    /// it also reads the scene against its expect lines, and a check ends the program when its
    /// scene is over. `raw_dt` is the frame's time in seconds.
    /// `drawn` is what the frame before drew.
    pub fn observe(&mut self, sim: &Sim, squad: Option<&mut Squad>, me: usize, events: &[Event], raw_dt: f32, drawn: &Drawn, waypoint: Option<usize>) {
        let mut squad = squad;
        // While a scene is being put in place the team is not where it will be, and what it does
        // about that is no one's to read
        if (self.run.is_some() && !self.recording) || self.sink.is_none() {
            if let Some(s) = squad.as_deref_mut() {
                s.events.clear();
            }
            self.carry.clear();
            return;
        }
        let mut fresh: Vec<AiEvent> = Vec::new();
        if let Some(s) = squad.as_deref_mut() {
            fresh.extend(s.events.drain(..));
            let carried = std::mem::take(&mut self.carry);
            fresh.extend(self.watch.observe(sim, s, me, &carried));
            fresh.extend(self.watch.observe(sim, s, me, events));
        }
        for e in &fresh {
            match e {
                AiEvent::MemberStuck { .. } => self.scene.stuck += 1,
                AiEvent::MemberDeath { .. } => self.scene.deaths += 1,
                AiEvent::MemberGap { .. } => self.scene.gaps += 1,
                _ => {}
            }
            if let Some(sink) = self.sink.as_mut() {
                sink.push(e);
            }
        }
        if self.run.is_none() {
            return;
        }
        // The scene against its expect lines, and its frame times against its budget
        let clock = sim.time + self.held;
        let t0 = *self.scene.t0.get_or_insert(clock);
        let mut facts = live::facts_of(sim, squad.as_deref(), me);
        facts.t = clock - t0;
        facts.waypoint = waypoint;
        let hp = sim.players[me].hp;
        let (hp_before, hp_low) = self.scene.hp.get_or_insert((hp, hp));
        *hp_low = hp_low.min(hp);
        (facts.hp_before, facts.hp_after) = (*hp_before, *hp_low);
        self.scene.blasts += events.iter().filter(|e| matches!(e, Event::PlayerBlast { player, .. } if *player == me)).count() as u32;
        facts.blasts_on_player = self.scene.blasts;
        self.scene.tally.frame(drawn, |slot| drawn::toward_ladder(sim, slot));
        let tally = &self.scene.tally;
        (facts.grenade_run, facts.in_view_frames, facts.missed_draws, facts.ladder_frames, facts.ladder_worst) = (tally.grenade_best, tally.in_view_frames, tally.missed, tally.ladder_frames, tally.ladder_worst);
        (facts.stuck, facts.deaths, facts.gaps) = (self.scene.stuck, self.scene.deaths, self.scene.gaps);
        facts.voices = self.scene.voices.clone();
        facts.music = self.scene.music.clone();
        if let Some(s) = squad.as_deref() {
            let view = s.room_order().map(|(d, doors)| rogue_reborn::testrun_expect::RoomView {
                centre: d.centre,
                along: d.along,
                normal: d.normal,
                width: d.width,
                opening: doors.iter().any(|&i| sim.door_states.get(i).is_some_and(|st| st.opening)),
                open: !doors.is_empty() && doors.iter().all(|&i| sim.door_states.get(i).is_some_and(|st| st.open >= 0.9)),
            });
            let members: Vec<(usize, [f32; 3], f32)> = s.members().iter().map(|m| &sim.players[m.slot]).zip(s.members()).filter(|(p, _)| p.active && p.respawn_at.is_none()).map(|(p, m)| (m.slot, p.player.pos, p.hp)).collect();
            let bangs: Vec<[f32; 3]> = events.iter().filter_map(|e| match e { Event::Flash { point, .. } | Event::Blast { point, .. } => Some(*point), _ => None }).collect();
            self.scene.room.update(view, &members, &bangs);
        }
        facts.room = self.scene.room.facts();
        facts.menu = self.menu.clone();
        self.scene.last_t = facts.t;
        self.scene.tracker.update(&facts);
        let budget = self.scene.budget;
        let perf = self.scene.frames.perf().filter(|p| p.frames >= 30);
        let _ = raw_dt;
        if let Some(run) = self.run.as_mut() {
            run.scene.checks = self.scene.tracker.lines().map(|(e, c)| (e.text.clone(), c)).collect();
            if let Some(p) = perf {
                run.scene.perf = p.summary(budget);
                run.scene.slow = p.under(budget).then(|| p.card_line(budget));
            }
        }
        if self.check && !self.clip_over && self.run.as_ref().is_some_and(|r| r.phase == Phase::Showing) && facts.t >= self.scene.end_at {
            self.finish_check(sim, squad.as_deref(), me);
        }
    }

    /// The state of the scene as a line of JSON, with `mode` `setup` or `check`
    fn json_line(&self, mode: &str, sim: &Sim, squad: Option<&Squad>, me: usize) -> String {
        let Some(run) = self.run.as_ref() else { return "{}".to_string() };
        let (list, test) = run.current().map(|(l, t)| (l.id.as_str(), t.id.as_str())).unwrap_or_default();
        let pass = (mode == "check").then(|| self.scene.tracker.lines().all(|(_, c)| c == Check::Pass));
        let checks: Vec<String> = run.scene.checks.iter().map(|(l, c)| format!("{{\"line\":\"{l}\",\"state\":\"{}\"}}", c.name())).collect();
        let state = Snapshot { level: &self.info.level, mission: self.info.mission.as_deref(), difficulty: &self.info.difficulty, sim, squad, me, fps: 0.0, events: self.recent_events(live::EVENTS), test: self.test_info(), roster: None };
        format!("{{\"testrun\":{{\"list\":\"{list}\",\"test\":\"{test}\",\"mode\":\"{mode}\",\"pass\":{},\"seed\":{},\"t\":{:.2},\"checks\":[{}],\"perf\":\"{}\",\"drawn\":{}}},\"state\":{}}}",
            pass.map_or("null".to_string(), |p| p.to_string()), self.scene.seed, self.scene.last_t, checks.join(","), run.scene.perf, self.drawn_json(), state.to_json(&testrun::now_stamp(), std::process::id(), true))
    }

    /// What the renderer's frames added up to, as a JSON object: the ladder's measured facing and the slot of the
    /// body that measured worst, the best run of frames with a grenade drawn in view, and the draws of characters in view
    fn drawn_json(&self) -> String {
        let t = &self.scene.tally;
        format!("{{\"ladder_frames\":{},\"ladder_worst\":{:.1},\"ladder_slot\":{},\"grenade_run\":{},\"in_view_frames\":{},\"missed_draws\":{}}}",
            t.ladder_frames, t.ladder_worst, t.ladder_slot.map_or("null".to_string(), |s| s.to_string()), t.grenade_best, t.in_view_frames, t.missed)
    }

    /// The scene is staged and being played, so a check's clip records (and not while fast-forwarding)
    pub fn clip_live(&self) -> bool {
        self.scene.t0.is_some() && self.fast <= 1
    }

    /// The scene is over: say how it stood, and end with 0 if every expect line is met
    fn finish_check(&mut self, sim: &Sim, squad: Option<&Squad>, me: usize) {
        let ok = self.scene.tracker.lines().all(|(_, c)| c == Check::Pass);
        if let Some(run) = self.run.as_ref() {
            let id = run.current().map(|(l, t)| format!("{}/{}", l.id, t.id)).unwrap_or_default();
            println!("check {id}: {} after {:.1} s, seed {}", if ok { "PASS" } else { "FAIL" }, self.scene.last_t, self.scene.seed);
            for (line, state) in &run.scene.checks {
                println!("  {:7} {line}", state.name());
            }
            if !run.scene.perf.is_empty() {
                println!("  perf: {}", run.scene.perf);
            }
        }
        if self.json {
            println!("{}", self.json_line("check", sim, squad, me));
        }
        self.flush_log();
        // The game ends here, so its state file goes with it
        if let Some(dir) = testrun::data_dir() {
            let _ = std::fs::remove_file(live::dir_for(&dir).join(live::STATE_FILE));
        }
        // With a clip, the game draws once more and the main loop finishes the clip and stops
        if self.clip {
            self.exit_code = i32::from(!ok);
            self.clip_over = true;
            return;
        }
        std::process::exit(i32::from(!ok))
    }
}

fn json_text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The events file of this session, when the folder for it can be made: `sessions/<time>-<pid>/events.jsonl`,
/// the oldest sessions beyond the last `KEEP_SESSIONS` removed
fn session_sink(root: Option<&std::path::Path>) -> Option<Sink> {
    let sessions = root?.join("sessions");
    let started = testrun::now_stamp();
    let dir = sessions.join(format!("{started}-{}", std::process::id()));
    let header = format!("{{\"build\":{},\"pid\":{},\"started\":{}}}", json_text(option_env!("GIT_HASH").unwrap_or("unknown")), std::process::id(), json_text(&started));
    match Sink::to_file_with(&dir.join("events.jsonl"), rogue_reborn::eventlog::Limits::default(), Some(header.clone())) {
        Ok(mut sink) => {
            sink.line(0.0, format!("{{\"event\":\"session\",\"schema\":1,\"info\":{header}}}"), false);
            rogue_reborn::eventlog::prune_sessions(&sessions, rogue_reborn::eventlog::KEEP_SESSIONS, Some(&dir));
            println!("AI events go to {}", dir.join("events.jsonl").display());
            Some(sink)
        }
        Err(e) => {
            eprintln!("could not open the events file: {e}");
            None
        }
    }
}

/// Sets the level, the mission's difficulty, the team and the terrorists a test asks for
fn apply(args: &mut Args, test: &Test) {
    args.level = Some(test.level.clone());
    args.map = None;
    args.difficulty = test.difficulty;
    // The plan's own teams, or a team of the size the test asks for
    args.team = if test.plan_teams { None } else { Some(test.team) };
    args.no_terrorists = !test.keeps_terrorists();
    args.mission = test.mission.clone();
    args.terrorists = test.terrorists;
    // A scene with the plan's teams starts where the plan inserts the player's team
    if args.pos.is_none() && !test.plan_teams {
        args.spawn.get_or_insert(1);
    }
    // The same scene every time
    args.seed.get_or_insert(test.seed_value());
}

// ---------------------------------------------------------------------------------------------
// The steps

/// Where the steps stand
struct Steps {
    list: Vec<Step>,
    at: usize,
    /// The game time the step under way began, if it has
    since: Option<f32>,
    /// Steps that read where the player faces wait until this time
    settle_until: f32,
    /// The steps that put the scene in place are done: a wait, a walk, an order or a fall is next
    under_way: bool,
    /// Frames a step has waited for a floor that was not there yet
    floor_waits: u32,
}

/// A wait of at least this many seconds is run through at `FAST_FORWARD` ticks a frame, but for its
/// last `FAST_MARGIN` seconds, so the steps after it begin on the tick they would have. The game ticks
/// the same way (a tick is a fixed step), so a scripted run is the same scene for its seed.
const FAST_WAIT: f32 = 20.0;
const FAST_MARGIN: f32 = 2.0;
const FAST_FORWARD: u32 = 8;
/// Seconds past its script that setup may take before the card asks whether it is stuck
const SETUP_SLACK: f32 = 20.0;

/// Whether a long wait is run through quickly: not in a check or a clip, whose point is to see the motion
/// (and whose expect lines and tally want every tick drawn); only for a tester playing
fn fast_forwards(long_wait: Option<f32>, check: bool, clip: bool) -> bool {
    long_wait.is_some() && !check && !clip
}

/// Frames a spot with no floor is waited for before the scene is abandoned: some runs
/// skipped a scene at a spot that has a floor when staged again, so the level may not be ready
const FLOOR_WAIT_FRAMES: u32 = 90;

enum Outcome {
    Running,
    Done,
    Failed(String),
}

fn yaw_to(d: [f32; 3]) -> f32 {
    (-d[0]).atan2(d[2]).to_degrees().rem_euclid(360.0)
}

fn pitch_to(d: [f32; 3]) -> f32 {
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
    (d[1] / len).clamp(-1.0, 1.0).asin().to_degrees()
}

/// The keys of a `walk` step and the actions they hold. The step runs (holds +speed) unless it
/// has `N` (a slow walk) or `R` (aiming).
fn walk_actions(keys: &str) -> Vec<Action> {
    let run = (!keys.contains('N') && !keys.contains('R')).then_some(Action::Speed);
    run.into_iter().chain(keys.chars().filter_map(|c| match c {
        'W' => Some(Action::Forward),
        'A' => Some(Action::MoveLeft),
        'S' => Some(Action::Back),
        'D' => Some(Action::MoveRight),
        'R' => Some(Action::Walk),
        _ => None,
    })).collect()
}

impl Steps {
    fn new(list: &[Step]) -> Steps {
        Steps { list: list.to_vec(), at: 0, since: None, settle_until: 0.0, under_way: false, floor_waits: 0 }
    }

    /// Carries out the steps up to one that takes time
    fn run(&mut self, c: &mut Controls, sim: &mut Sim, me: usize, squad: &mut Option<Squad>, npc_actor: &mut Vec<Option<usize>>, test: &Test) -> Outcome {
        loop {
            let Some(step) = self.list.get(self.at).cloned() else { return Outcome::Done };
            // The game's time, and the time it has stood still under the quick menu
            let now = sim.time + c.testrun.held;
            self.under_way |= matches!(step, Step::Wait(_) | Step::Walk { .. } | Step::Order(_) | Step::Down(_) | Step::DownMe);
            let begun = *self.since.get_or_insert(now);
            let elapsed = now - begun;
            match &step {
                Step::Wait(secs) if elapsed < *secs => return Outcome::Running,
                Step::Walk { secs, keys } => {
                    let held = walk_actions(keys);
                    if elapsed < *secs {
                        for a in &held {
                            c.console.script(*a, true);
                        }
                        c.pview.crouch_wanted = keys.contains('C');
                        return Outcome::Running;
                    }
                    for a in held {
                        c.console.script(a, false);
                    }
                    if keys.contains('C') {
                        c.pview.crouch_wanted = false;
                    }
                }
                s if s.reads_the_view() && now < self.settle_until => return Outcome::Running,
                other => {
                    let mut carried = Vec::new();
                    let done = do_step(other, c, sim, me, squad, npc_actor, test, &mut self.settle_until, &mut carried);
                    c.testrun.carry.extend(carried);
                    // What a step puts in the game is in the scene's recording; an order and a key
                    // reach the game as an order and as the player's input, which it holds already
                    if done.is_ok() && !matches!(other, Step::Order(_) | Step::Key { .. }) {
                        if let Some(log) = c.session.scene_log.as_mut() {
                            log.step(other.to_line());
                        }
                    }
                    if let Err(why) = done {
                        if why.starts_with("no floor at") && self.floor_waits < FLOOR_WAIT_FRAMES {
                            self.floor_waits += 1;
                            if self.floor_waits == 1 || self.floor_waits == FLOOR_WAIT_FRAMES {
                                eprintln!("waiting for a floor ({why}): try {} of {}, game time {:.2}", self.floor_waits, FLOOR_WAIT_FRAMES, sim.time);
                            }
                            return Outcome::Running;
                        }
                        return Outcome::Failed(why);
                    }
                }
            }
            self.at += 1;
            self.since = None;
            self.floor_waits = 0;
        }
    }

    /// The scripted seconds still to run: what is left of the wait or walk under way, and every step after it
    fn script_left(&self, now: f32) -> f32 {
        let here = self.list.get(self.at).map_or(0.0, |s| (s.seconds() - (now - self.since.unwrap_or(now))).max(0.0));
        here + self.list.iter().skip(self.at + 1).map(Step::seconds).sum::<f32>()
    }

    /// The seconds left of the wait the steps are in, when it is long enough to run through quickly
    fn fast_left(&self, now: f32) -> Option<f32> {
        let Some(Step::Wait(secs)) = self.list.get(self.at) else { return None };
        let left = secs - (now - self.since.unwrap_or(now));
        (*secs >= FAST_WAIT && left > FAST_MARGIN).then_some(left)
    }

    /// Lets go of what a step in the middle of its time holds
    fn release(&self, c: &mut Controls) {
        for a in [Action::Forward, Action::Back, Action::MoveLeft, Action::MoveRight, Action::Walk] {
            c.console.script(a, false);
        }
    }
}

/// One step that takes no time
fn do_step(step: &Step, c: &mut Controls, sim: &mut Sim, me: usize, squad: &mut Option<Squad>, npc_actor: &mut Vec<Option<usize>>, test: &Test, settle_until: &mut f32, carry: &mut Vec<Event>) -> Result<(), String> {
    match step {
        Step::Pos { at, yaw } => {
            let floor = sim.world.ground_at(at[0], at[2], at[1] + 45.0).filter(|y| (y - at[1]).abs() <= 60.0);
            let Some(floor) = floor else { return Err(format!("no floor at {:.0},{:.0},{:.0}", at[0], at[1], at[2])) };
            let feet = [at[0], floor, at[2]];
            if sim.world.wall_clearance(&Player::new(feet)) < 0.0 {
                return Err(format!("the spot {:.0},{:.0},{:.0} is inside a wall", at[0], at[1], at[2]));
            }
            sim.players[me].player = Player::new(feet);
            sim.players[me].peek = None;
            c.pview.prev_feet = feet;
            c.pview.camera.yaw = *yaw;
            c.pview.camera.pitch = 0.0;
            c.pview.crouch_wanted = false;
            *settle_until = sim.time + SETTLE_SECONDS;
        }
        Step::Look(point) => {
            let d = [point[0] - sim.eye(me)[0], point[1] - sim.eye(me)[1], point[2] - sim.eye(me)[2]];
            c.pview.camera.yaw = yaw_to(d);
            c.pview.camera.pitch = pitch_to(d).clamp(-89.0, 89.0);
            *settle_until = sim.time + SETTLE_SECONDS;
        }
        Step::Team(_) => match squad.as_mut() {
            Some(squad) => squad.place_team(sim, me),
            None => return Err("a step needs the team, and there is none".to_string()),
        },
        Step::Member { n, at } => {
            let Some(squad) = squad.as_mut().filter(|s| *n <= s.members().len()) else { return Err(format!("member {n} is not on the team")) };
            let floor = sim.world.ground_at(at[0], at[2], at[1] + 45.0).filter(|y| (y - at[1]).abs() <= 60.0);
            let Some(floor) = floor else { return Err(format!("no floor at {:.0},{:.0},{:.0}", at[0], at[1], at[2])) };
            let spot = [at[0], floor, at[2]];
            if sim.world.wall_clearance(&Player::new(spot)) < 0.0 {
                return Err(format!("the spot {:.0},{:.0},{:.0} is inside a wall", at[0], at[1], at[2]));
            }
            squad.put_member(sim, n - 1, spot, rogue_reborn::sim::dequantize(sim.players[me].look.0));
        }
        Step::Down(n) => {
            let Some(slot) = squad.as_ref().and_then(|s| s.members().get(n - 1)).map(|m| m.slot) else { return Err(format!("member {n} is not on the team")) };
            // The dead stay down for the scene
            sim.respawn = false;
            carry.extend(sim.strike_dead(slot));
        }
        Step::DownMe => {
            if squad.is_none() {
                return Err("a step needs the team, and there is none".to_string());
            }
            // The player's operative falls, and the next living member takes over within a tick
            sim.respawn = false;
            carry.extend(sim.strike_dead(me));
        }
        Step::Terrorists { .. } => {}
        Step::Terrorist { at, yaw, aware } => {
            let alertness = if *aware { Alertness::Alert } else { Alertness::Bored };
            // Facing as the player's yaw would, which is the other way round for a character
            add_character(sim, npc_actor, &c.session.map_path, test, true, *at, -*yaw, alertness)?;
        }
        Step::LastTerrorist { at, yaw } => {
            let floor = sim.world.ground_at(at[0], at[2], at[1] + 45.0).filter(|y| (y - at[1]).abs() <= 60.0);
            let Some(floor) = floor else { return Err(format!("no floor at {:.0},{:.0},{:.0}", at[0], at[1], at[2])) };
            let now = sim.time;
            let Some(keep) = sim.npcs.iter().position(|n| n.mind.is_some() && !n.health.is_dead()) else { return Err("the mission has no terrorist to leave".to_string()) };
            for (_, n) in sim.npcs.iter_mut().enumerate().filter(|(i, n)| *i != keep && n.mind.is_some() && !n.health.is_dead()) {
                n.health.hp = 0.0;
                n.health.state = rogue_reborn::combat::NpcState::Dead { motion: "thdu_e2", start: now };
            }
            let n = &mut sim.npcs[keep];
            (n.pos[0], n.pos[2], n.floor) = (at[0], at[2], floor);
            n.pos[1] = floor;
            n.yaw = (-*yaw).rem_euclid(360.0);
        }
        Step::Hostage(at) => add_character(sim, npc_actor, &c.session.map_path, test, false, *at, 0.0, Alertness::Bored)?,
        Step::Order(command) => c.pressed.squad = Some(*command),
        Step::Key { input, down } => c.key(*input, *down),
        Step::Console(line) => c.run(line),
        Step::God(on) => sim.god = *on,
        Step::Wait(_) | Step::Walk { .. } => {}
        Step::Pad(_) | Step::Click(_) => return Err("pad and click steps are a shell card's".to_string()),
    }
    Ok(())
}

/// A scene begins with the god mode the game was started with: a `god on` an earlier scene left on
/// does not carry into one that expects to be hurt (as `frag-hurts-you` does)
fn reset_god(god: &mut bool, god_arg: bool) {
    *god = god_arg;
}

/// Sets down a terrorist or a hostage from the level's own mission
fn add_character(sim: &mut Sim, npc_actor: &mut Vec<Option<usize>>, map_path: &std::path::Path, test: &Test, armed: bool, at: [f32; 3], yaw: f32, alertness: Alertness) -> Result<(), String> {
    let file = mission::find(map_path, test.difficulty).ok_or("the level has no mission to take a character from")?;
    let teams = mission::read(&file).map_err(|e| format!("{e:#}"))?;
    let setting = mission::setting(&file);
    let Some(characters) = sim.characters.as_mut() else { return Err("no character models are loaded".to_string()) };
    let seed = testrun::fnv(&test.id);
    let Some(npc) = place_scene_character(&teams, armed, seed, &setting, &sim.world, characters, at, yaw, alertness) else {
        return Err(format!("the mission has no {} to set down", if armed { "armed terrorist" } else { "hostage" }));
    };
    sim.npcs.push(npc);
    npc_actor.push(None);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Each frame

/// Starts a scene's steps once the level is in play, runs them, and carries out what the keys
/// and the steps ask: records, marks, and the next scene
pub fn drive(c: &mut Controls, sim: &mut Sim, me: usize, squad: &mut Option<Squad>, npc_actor: &mut Vec<Option<usize>>, frames: u32, wall: f32) {
    if c.testrun.run.is_none() {
        return;
    }
    if let Some(n) = c.testrun.settled.as_mut() {
        *n += 1;
    }
    let effects = std::mem::take(&mut c.testrun.pending);
    carry_out(c, sim, effects);
    let Some(run) = c.testrun.run.as_mut() else { return };
    let timed = run.tick(wall);
    carry_out(c, sim, timed);
    if std::mem::take(&mut c.testrun.want_skip) {
        let skipped = c.testrun.run.as_mut().map(|r| r.command(Cmd::Skip, false)).unwrap_or_default();
        c.testrun.steps = None;
        c.testrun.setup_began = None;
        carry_out(c, sim, skipped);
        end_check_if_skipped(c);
    }
    if c.testrun.want_mark && c.testrun.run.as_ref().is_some_and(|r| r.phase == Phase::Showing) {
        c.testrun.want_mark = false;
        let mut marked = Vec::new();
        if let Some(run) = c.testrun.run.as_mut() {
            marked.extend(run.command(Cmd::Note, false));
            CONTROL_NOTE.chars().for_each(|ch| run.typed(ch));
            marked.extend(run.command(Cmd::NoteSave { pad: false }, false));
        }
        carry_out(c, sim, marked);
    }
    let Some(run) = c.testrun.run.as_mut() else { return };
    if run.phase != Phase::SettingUp {
        c.testrun.fast = 1;
        return;
    }
    let Some((_, test)) = run.current() else { return };
    let test = test.clone();
    if c.session.scene_replay.is_some() {
        play_back(c, sim, me, squad, npc_actor, &test);
        return;
    }
    let mut steps = match c.testrun.steps.take() {
        Some(steps) => steps,
        None if frames >= BEGIN_FRAME => {
            reset_god(&mut sim.god, c.testrun.god_arg);
            Steps::new(&test.steps)
        }
        None => return,
    };
    let outcome = steps.run(c, sim, me, squad, npc_actor, &test);
    c.testrun.recording |= steps.under_way;
    match outcome {
        Outcome::Running => {
            // A long wait with nothing to do is run through quickly
            let fast = fast_forwards(steps.fast_left(sim.time + c.testrun.held), c.testrun.check, c.testrun.clip);
            c.testrun.fast = if fast { FAST_FORWARD } else { 1 };
            let began = *c.testrun.setup_began.get_or_insert(wall);
            let total: f32 = test.steps.iter().map(Step::seconds).sum();
            let left = steps.script_left(sim.time + c.testrun.held);
            if let Some(run) = c.testrun.run.as_mut() {
                run.scene.setup_left = Some(left);
                run.scene.fast = fast;
                run.scene.step = steps.list.get(steps.at).map(Step::to_line).unwrap_or_default();
                // Setup far longer than the script says: something is stuck
                run.scene.stuck = wall - began > total + SETUP_SLACK;
            }
            c.testrun.steps = Some(steps);
        }
        Outcome::Done => {
            c.testrun.fast = 1;
            c.testrun.setup_began = None;
            if let Some(run) = c.testrun.run.as_mut() {
                (run.scene.setup_left, run.scene.fast, run.scene.stuck) = (None, false, false);
            }
            steps.release(c);
            c.testrun.recording = true;
            c.testrun.settled = Some(0);
            if let Some(run) = c.testrun.run.as_mut() {
                run.ready();
            }
            if c.testrun.setup_only && !c.testrun.check {
                if c.testrun.json {
                    println!("{}", c.testrun.json_line("setup", sim, squad.as_ref(), me));
                } else {
                    for line in scene_report(sim, squad.as_ref(), me) {
                        println!("{line}");
                    }
                }
            }
        }
        Outcome::Failed(why) => {
            c.testrun.fast = 1;
            c.testrun.setup_began = None;
            steps.release(c);
            eprintln!("the scene of {} could not be set up: {why}", test.id);
            c.testrun.settled = Some(0);
            let effects = c.testrun.run.as_mut().map(|r| r.failed(&why, wall)).unwrap_or_default();
            carry_out(c, sim, effects);
            if c.testrun.setup_only {
                // A hidden run that cannot stage its scene is a failure
                std::process::exit(1);
            }
        }
    }
}

/// A recording being played: its steps are put into the game before the tick that follows them,
/// and when it has all been played, how it ended is said
fn play_back(c: &mut Controls, sim: &mut Sim, me: usize, squad: &mut Option<Squad>, npc_actor: &mut Vec<Option<usize>>, test: &Test) {
    if !std::mem::replace(&mut c.testrun.replay_began, true) {
        reset_god(&mut sim.god, c.testrun.god_arg);
    }
    let due = c.session.scene_replay.as_mut().map(SceneReplay::steps_due).unwrap_or_default();
    for line in due {
        let step = match Step::parse(&line) {
            Ok(step) => step,
            Err(e) => {
                eprintln!("the recording has a step that is not understood: {line}: {e}");
                std::process::exit(2);
            }
        };
        let mut settle = 0.0;
        let mut carried = Vec::new();
        if let Err(why) = do_step(&step, c, sim, me, squad, npc_actor, test, &mut settle, &mut carried) {
            eprintln!("the recorded step {line} failed: {why}");
            std::process::exit(1);
        }
        c.testrun.carry.extend(carried);
    }
    let Some(replay) = c.session.scene_replay.as_ref() else { return };
    if replay.finished() && !c.testrun.replay_done {
        let (played, want, sum) = (replay.played(), replay.header.checksum, sim.checksum());
        let matched = sum == want;
        println!("replayed {played} of {} ticks of {}/{}: {}", replay.header.ticks, replay.header.list, replay.header.test,
            if matched { "the game matched the recording".to_string() } else { format!("the game DIFFERS from the recording (checksum {sum:016x}, recorded {want:016x})") });
        if !matched {
            c.testrun.exit_code = 1;
        }
        c.testrun.replay_done = true;
        c.testrun.recording = true;
        c.testrun.settled = Some(0);
        if let Some(run) = c.testrun.run.as_mut() {
            run.ready();
        }
    }
}

/// What the player sees of the scene, as text, for a hidden run
fn scene_report(sim: &Sim, squad: Option<&Squad>, me: usize) -> Vec<String> {
    let p = &sim.players[me];
    let mut lines = vec![format!("scene at t={:.1}: player (slot {me}) feet ({:.0}, {:.0}, {:.0}), looking yaw {:.0}{}", sim.time, p.player.pos[0], p.player.pos[1], p.player.pos[2], rogue_reborn::sim::dequantize(p.look.0), if p.player.crouched { ", crouched" } else { "" })];
    if sim.time < p.message.1 {
        lines.push(format!("caption: {}", p.message.0));
    }
    // What each holds, by the name the HUD shows
    let gun = |q: &rogue_reborn::sim::PlayerState| q.arms.weapon().map_or("no gun".to_string(), |w| w.display_name());
    lines.push(format!("player's gun: {}", gun(p)));
    let dist = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    match squad {
        Some(squad) => {
            lines.push(format!("team: {} members, order {:?}", squad.members().len(), squad.order()));
            for l in squad.team_lines(sim, me) {
                lines.push(format!("  team {} ({}): {}, step {}, {} up of {}, {} to go{}", l.number, if l.player { "yours" } else { "ai" }, l.action, l.step, l.up, l.total, l.left,
                    l.at.map_or(String::new(), |a| format!(", leader at ({:.0}, {:.0}, {:.0})", a[0], a[1], a[2]))));
            }
            for m in squad.members() {
                let q = &sim.players[m.slot];
                lines.push(format!("  member {} at ({:.0}, {:.0}, {:.0}), {:.0} from the player, {:?}{}, hp {:.0}", m.slot, q.player.pos[0], q.player.pos[1], q.player.pos[2], dist(q.player.pos, p.player.pos), m.doing, if q.player.crouched { ", crouched" } else { "" }, q.hp));
                lines.push(format!("    gun: {}", gun(q)));
            }
        }
        None => lines.push("team: none".to_string()),
    }
    let terrorists: Vec<String> = sim.npcs.iter().enumerate().filter_map(|(i, n)| {
        let mind = n.mind.as_ref()?;
        let feet = [n.pos[0], n.floor, n.pos[2]];
        Some(format!("  #{i} at ({:.0}, {:.0}, {:.0}), {:.0} from the player, {:?}, {}", feet[0], feet[1], feet[2], dist(feet, p.player.pos), mind.alertness, if n.health.is_dead() { "dead" } else { "up" }))
    }).collect();
    lines.push(format!("terrorists: {}", terrorists.len()));
    lines.extend(terrorists);
    lines.push(format!("hostages and others without arms: {}", sim.npcs.iter().filter(|n| n.mind.is_none()).count()));
    if sim.time < p.message.1 {
        lines.push(format!("caption: {}", p.message.0));
    }
    lines
}

/// Writes the records, takes the marks, and stages the next scene
fn carry_out(c: &mut Controls, sim: &Sim, effects: Vec<Effect>) {
    for effect in effects {
        match effect {
            Effect::Record(record) => {
                let Some(root) = c.testrun.root.as_deref() else { continue };
                let path = testrun::results_file(root, &record.list);
                if let Err(e) = testrun::append_record(&path, &record) {
                    eprintln!("could not write the result to {}: {e}", path.display());
                } else {
                    println!("{}: {} {}{}", record.test, record.verdict.name(), record.note, if record.mark.is_empty() { String::new() } else { format!(" (mark {})", record.mark) });
                }
            }
            Effect::Mark(name) => {
                let Some(root) = c.testrun.root.as_deref() else { continue };
                let stem = testrun::marks_dir(root).join(&name).join("mark");
                let events = c.testrun.sink.as_mut().map(|s| s.tail(sim.time)).unwrap_or_default();
                println!("mark {name}");
                // The scene's recording and its last seconds as pictures go in the mark's folder
                let dir = testrun::marks_dir(root).join(&name);
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    eprintln!("could not make the mark's folder {}: {e}", dir.display());
                }
                if let Some(log) = c.session.scene_log.as_mut() {
                    log.header.checksum = sim.checksum();
                    match std::fs::write(dir.join(testrun_replay::FILE), log.to_text()) {
                        Ok(()) => println!("recording: {} ticks in {}", log.header.ticks, dir.join(testrun_replay::FILE).display()),
                        Err(e) => eprintln!("could not write the recording: {e}"),
                    }
                }
                if let Some(ring) = c.toggles.ring.as_ref().filter(|r| r.len() > 0) {
                    match ring.write(&dir.join("clip")) {
                        Ok(n) => println!("clip: {n} frames in {}", dir.join("clip").display()),
                        Err(e) => eprintln!("could not write the clip: {e}"),
                    }
                }
                c.toggles.mark = Some((stem.display().to_string(), events));
            }
            Effect::Stage(i) => stage(c, i),
        }
    }
}

/// The scene of the queue's entry `i` comes next: in this game when the test says it can, or in
/// a new one
fn stage(c: &mut Controls, i: usize) {
    // What the card before changed in the settings does not stay for this one
    let saved = c.testrun.settings.clone();
    let changed = c.console.restore(c.toggles, &saved, &mut Vec::new());
    if !changed.is_empty() {
        println!("settings put back after the card: {}", changed.join(", "));
    }
    c.testrun.fast = 1;
    c.testrun.setup_began = None;
    let t = &mut *c.testrun;
    let Some(run) = t.run.as_ref() else { return };
    let Some((_, test)) = run.queue.get(i).and_then(|e| run.lists.iter().find(|l| l.id == e.list).and_then(|l| l.test(&e.test).map(|t| (l, t)))) else { return };
    if t.loaded.as_ref().is_some_and(|before| test.continues(before)) {
        let next = test.clone();
        t.loaded = Some(next.clone());
        t.steps = None;
        t.settled = None;
        t.recording = false;
        t.reset_scene(&next);
        // The scene carries on from what the one before left, so its recording starts again but
        // cannot be played from the level's beginning
        if let (Some(log), Some(run)) = (c.session.scene_log.as_mut(), c.testrun.run.as_ref()) {
            if let Some((list, _)) = run.queue.get(i).and_then(|e| run.lists.iter().find(|l| l.id == e.list).map(|l| (l, ()))) {
                *log = SceneLog::new(testrun_replay::Header { list: list.id.clone(), test: next.id.clone(), rev: next.rev, seed: next.seed_value(), build: log.header.build.clone(), exact: false, ..Default::default() });
            }
        }
        if let Some(ring) = c.toggles.ring.as_mut() {
            ring.clear();
        }
    } else {
        t.restart = Some(testrun::queue_word(&run.queue, i));
    }
}

/// A check whose card was skipped (by the control file) has nothing more to wait for: it says so and ends,
/// failing, as a check that did not meet its lines does
fn end_check_if_skipped(c: &mut Controls) {
    let t = &mut *c.testrun;
    let Some(run) = t.run.as_ref().filter(|_| t.check && !t.clip_over) else { return };
    if !matches!(run.phase, Phase::Summary) {
        return;
    }
    // The skip moved the run past the card, so it is the entry before
    let id = run.queue.get(run.at.saturating_sub(1)).map(|e| format!("{}/{}", e.list, e.test)).unwrap_or_else(|| "?".to_string());
    println!("check {id}: SKIPPED");
    // The game ends here, so its state file goes with it
    if let Some(dir) = testrun::data_dir() {
        let _ = std::fs::remove_file(live::dir_for(&dir).join(live::STATE_FILE));
    }
    if t.clip {
        (t.exit_code, t.clip_over) = (1, true);
    } else {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_are_fast_forwarded_for_a_tester_but_not_in_a_check_or_a_clip() {
        assert!(fast_forwards(Some(30.0), false, false));
        assert!(!fast_forwards(Some(30.0), true, false), "a check sees every tick");
        assert!(!fast_forwards(Some(30.0), false, true), "a clip sees every tick");
        assert!(!fast_forwards(None, false, false));
    }

    #[test]
    fn only_a_long_wait_is_fast_forwarded_and_not_its_last_seconds() {
        let mut steps = Steps::new(&[Step::Wait(1.0), Step::Wait(50.0), Step::Wait(25.0), Step::Wait(12.0)]);
        assert_eq!(steps.fast_left(0.0), None, "a short wait is played as it is");
        steps.at = 1;
        steps.since = Some(10.0);
        assert_eq!(steps.fast_left(10.0), Some(50.0));
        assert_eq!(steps.fast_left(40.0), Some(20.0));
        assert_eq!(steps.fast_left(58.5), None, "the last seconds run at the usual pace");
        steps.at = 2;
        steps.since = Some(0.0);
        assert_eq!(steps.fast_left(0.0), Some(25.0));
        steps.at = 3;
        assert_eq!(steps.fast_left(0.0), None, "under the long-wait length");
        steps.at = 9;
        assert_eq!(steps.fast_left(0.0), None);
    }
}

#[cfg(test)]
mod god_tests {
    use super::reset_god;

    #[test]
    fn a_scene_begins_with_the_games_own_god_mode_not_the_one_before_left() {
        let mut god = true;
        reset_god(&mut god, false);
        assert!(!god);
        reset_god(&mut god, true);
        assert!(god);
    }
}
