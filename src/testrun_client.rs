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
use rogue_reborn::testrun_order::{self, Follow};
use rogue_reborn::testrun_perf::Frames;
use rogue_reborn::testrun_staged::{faults, warnings, Sight, Staged};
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
    /// The bullet-hit sound files asked for in the scene (`C_BLMUD.WAV`), in order
    hit_sounds: Vec<String>,
    /// The player's room order and what it did to its room
    room: rogue_reborn::testrun_expect::RoomTrack,
}

#[derive(Default)]
pub struct TestRunClient {
    pub run: Option<Run>,
    /// This run's session folder (`sessions/<time>-<pid>` in rr's data folder), where its events file and
    /// its results go; made when something is written there
    pub session_dir: Option<std::path::PathBuf>,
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
    /// The session log's roster, and the real time its sounds are folded by
    roster_log: roster::RosterLog,
    began: Option<std::time::Instant>,
    /// The game time the next roster line is due, and whether the mission's start and end are written
    roster_at: f32,
    /// The roster of the last snapshot, as JSON array, and the game time it was made at
    roster_cache: Option<(f32, String)>,
    /// The game time of the last frame, for the lines written as the game ends
    last_t: f32,
    mission_began: bool,
    /// The settings and rules the mission begins with (JSON objects), for its start line
    effective: Option<(String, String)>,
    mission_ended: bool,
    /// The records the card reads (see `Run::card_with`), for the place in the queue and whether
    /// it is the summary they were read for; read again after a record is written
    card_records: Option<((usize, bool), Vec<Record>)>,
    /// The picker's cards are as the results are now: a new record makes them stale, and they
    /// are made again when the picker is asked for
    picks_fresh: bool,
    /// The next scene starts over on the level that is loaded, from this seed (its card's): the
    /// main loop does it once this frame's steps are done (`Session::restage`)
    pub restage: Option<u64>,
    /// What a step made happen, which the telemetry reads with the next tick's events
    carry: Vec<Event>,
    /// The same, for the game to show and say as it does what its ticks make happen (a member
    /// shot dead is in the kill feed)
    told: Vec<Event>,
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
    /// What the card says of the mark just made, for a few seconds
    mark_say: Option<testrun::MarkSay>,
    /// What the program ends with
    pub exit_code: i32,
    /// A check with --clip has ended its scene: the game draws once more, finishes the clip and stops
    pub clip_over: bool,
    clip: bool,
    /// A check writes the picture of its scene's end (--ref-frame): the game draws once more for it
    ref_frame: bool,
    /// Why the check's scene is held (a setup fault, a scene that could not be staged, a skip): it
    /// is the card's problem, not a fail of what it checks
    held_why: Option<String>,
    /// How many ticks a frame the game runs while a long wait of the scene's steps goes by (0 or 1: as usual)
    pub fast: u32,
    /// The wall time setup began, for the watchdog
    setup_began: Option<f32>,
    /// The control file asked for a skip, which is taken at the next frame
    want_skip: bool,
    /// The control file asked for the scene again, as the tester's redo key does, at the next frame
    want_redo: bool,
    /// The settings as the player had them when the test run began: what a card changes is put back
    /// when the next one is staged in the same game, and the config file is not written during a run
    pub settings: Vec<(rogue_reborn::cvar::CvarId, rogue_reborn::cvar::Value)>,
    /// The bindings as the player had them when the test run began: what a card binds is put back
    /// as the settings are
    pub bindings: Option<rogue_reborn::console::Bindings>,
    pub info: LiveInfo,
    /// The last key opened or closed the box, so the game's keys are about to be handed off: the
    /// run's own keys (Right Ctrl held, the digit a verdict key types) stay as they are
    box_turned: bool,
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

/// What the lists say is wrong of the cards a check plays (`list`, `test`): their own lines, and
/// their lists' lines about the whole list
fn check_lint(lists: &[List], cards: &[(String, String)], level_known: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    for list in lists.iter().filter(|l| cards.iter().any(|(id, _)| *id == l.id)) {
        let own: Vec<String> = cards.iter().filter(|(id, _)| *id == list.id).map(|(_, t)| format!("{}.{t}: ", list.id)).collect();
        let whole = format!("{}.: ", list.id);
        out.extend(testrun::lint(list, level_known).into_iter().filter(|line| line.starts_with(&whole) || own.iter().any(|p| line.starts_with(p.as_str()))));
    }
    out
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
        me.session_dir = root.as_deref().map(session_folder);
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
            // The hunt's terrorists are made as the scene had them, before the game starts
            args.scene_hunt_roe = Some(log.header.hunt_rule());
            args.scene_hunt_teams = Some(log.header.rule_flags.has(rogue_reborn::recording::RuleFlags::HUNT_TEAMS));
            args.scene_no_pouches = log.header.rules < rogue_reborn::recording::CHARGE_RULES_FROM;
            args.scene_side_by_side = log.header.rules < rogue_reborn::recording::FILE_STARTS_FROM;
            args.scene_hunt_in_sight = !log.header.rule_flags.has(rogue_reborn::recording::RuleFlags::HUNT_HIDDEN);
            me.replay_log = Some(log);
        }
        me.check = args.testrun_check;
        me.clip = args.clip_dir.is_some();
        me.ref_frame = args.ref_frame.is_some();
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
            me.sink = Some(if writes { session_sink(root.as_deref(), me.session_dir.as_deref()).unwrap_or_default() } else { Sink::default() });
            return me;
        }
        let source = args.testrun.as_deref().filter(|s| !s.is_empty() && !["lint", "regress", "order"].contains(s));
        // A tester's session plays the lists that are fine and says which are not; anything else
        // (a check, a hidden scene, the tools) holds on any problem
        let tester = !args.testrun_check && args.testrun_setup.is_none() && args.testrun_regress.is_none() && !["lint", "regress", "order"].contains(&args.testrun.as_deref().unwrap_or(""));
        let mut broken: Vec<testrun::Broken> = Vec::new();
        let lists = if tester {
            let (lists, mut parse) = testrun::load_lists_split(source).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2);
            });
            let (lists, linted) = testrun::lint_split(lists, &level_known);
            parse.extend(linted);
            for b in &parse {
                println!("{}: {}", b.list, b.error);
            }
            // A restart for the next level does not say it again
            // Lines of the results that do not read whole, and built-in lists the folder lacks
            if let Some(root) = root.as_deref() {
                for l in &lists {
                    if let Ok(text) = std::fs::read_to_string(testrun::results_file(root, &l.id)) {
                        for line in testrun::damage_report(&l.id, &text) {
                            println!("{line}");
                        }
                    }
                }
            }
            if source.is_none() {
                for name in testrun::missing_builtin(None) {
                    println!("the lists folder has no {name}: its cards are not played");
                }
            }
            broken = if args.testrun_at.is_some() { Vec::new() } else { parse };
            lists
        } else {
            testrun::load_lists(source).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2);
            })
        };
        if args.testrun.as_deref() == Some("lint") {
            std::process::exit(i32::from(lint_lists(&lists)));
        }
        // The cards a precheck plays, in a session's order, and the card each is played after
        if args.testrun.as_deref() == Some("order") {
            for line in order_lines(&lists) {
                println!("{line}");
            }
            std::process::exit(0);
        }
        // A picture of a scene's end is a check's: alone, it is a mistake
        if args.ref_frame.is_some() && !args.testrun_check {
            eprintln!("--ref-frame goes with --testrun-check");
            std::process::exit(2);
        }
        if let Some((list, test)) = &args.testrun_regress {
            regress(&lists, list, test);
        }
        // A check plays only its card (and the one `--after` names): their problems hold it, and
        // another list's do not stop it
        if let (true, Some(card)) = (args.testrun_check, args.testrun_setup.clone()) {
            let played: Vec<(String, String)> = args.testrun_after.iter().cloned().chain([card.clone()]).collect();
            let found = check_lint(&lists, &played, &level_known);
            if !found.is_empty() {
                for line in &found {
                    println!("{line}");
                }
                println!("check {}/{}: HELD lint: {}", card.0, card.1, found[0]);
                std::process::exit(check_exit(false, Some(&found[0])));
            }
        }
        // A list that is wrong is not played
        else if !tester && lists.iter().any(|l| !testrun::lint(l, &level_known).is_empty()) {
            lint_lists(&lists);
            eprintln!("the lists above have problems: nothing is played");
            std::process::exit(1);
        }
        let build = option_env!("GIT_HASH").unwrap_or("unknown");
        // A tester's session (no hidden scene asked for): the pack, or every list's pending cards,
        // and how many cards are held back. A restart for the next level reads it again, so the
        // pack's words and counts last the whole session.
        let plan = match (&args.testrun_setup, root.as_deref()) {
            (None, Some(root)) => Some(testrun::plan_session(&lists, root, source.is_some(), build)),
            _ => None,
        };
        // `--after` names the card a check plays first: alone, or with anything but a check, it is a mistake
        if args.testrun_after.is_some() && !args.testrun_check {
            eprintln!("--after goes with --testrun-check");
            std::process::exit(2);
        }
        let (queue, at) = match (&args.testrun_at, &args.testrun_setup) {
            (Some(word), _) => {
                let (queue, at) = testrun::parse_queue_word(word).unwrap_or_else(|| {
                    eprintln!("--testrun-at expects what a restart gives it");
                    std::process::exit(2);
                });
                // The word is a snapshot: what was answered since, and what the lists lost, is left out
                let records = |id: &str| root.as_deref().map(|r| testrun::read_records(&testrun::results_file(r, id))).unwrap_or_default();
                (testrun::refresh_queue(&lists, queue, at, &testrun::parse_queue_setup(word), &records), at)
            }
            (None, Some((list, test))) => {
                if args.screenshot.is_none() && !args.dump {
                    eprintln!("--testrun-setup runs hidden: give it --screenshot FILE or --dump");
                    std::process::exit(2);
                }
                let card = (list.clone(), test.clone());
                for (l, t) in args.testrun_after.iter().chain([&card]) {
                    if lists.iter().find(|x| x.id == *l).and_then(|x| x.test(t)).is_none() {
                        eprintln!("no test {t} in a list {l}");
                        std::process::exit(2);
                    }
                }
                match &args.testrun_after {
                    Some(after) => (after_queue(&lists, after, &card), 0),
                    None => (vec![Entry { list: list.clone(), test: test.clone() }], 0),
                }
            }
            (None, None) => {
                let Some(plan) = plan.as_ref() else {
                    eprintln!("no folder for the results: set HOME or XDG_DATA_HOME");
                    std::process::exit(2);
                };
                // With no list named, the coordinator's pack for this build, when there is one
                if let Some(why) = &plan.said {
                    println!("{why}");
                }
                if plan.pack.is_some() {
                    println!("playing the pack of build {build}: {} cards", plan.queue.len());
                }
                (plan.queue.clone(), 0)
            }
        };
        // A hidden run plays its scene, and the one `--after` names, and a restart of it does too
        me.setup_only = args.testrun_setup.is_some();
        // Every list broken: the card that says so is the session, not a silent exit
        if queue.is_empty() && !broken.is_empty() {
            let mut run = Run::new(lists, queue, at, build, 0);
            run.broken = broken;
            run.files = testrun::list_paths(source);
            me.run = Some(run);
            me.root = root.clone();
            me.sink = Some(Sink::default());
            return me;
        }
        if queue.is_empty() {
            println!("{}", if plan.as_ref().is_some_and(|p| p.pack.is_some()) { "nothing to play: every card of the pack is answered" } else { "nothing to play: every test of every list is done" });
            std::process::exit(0);
        }
        let marks = root.as_deref().and_then(|r| std::fs::read_dir(testrun::marks_dir(r)).ok()).map_or(0, |d| d.count() as u32);
        let mut run = Run::new(lists, queue, at, build, marks);
        run.broken = broken;
        run.files = testrun::list_paths(source);
        // After a restart too: the pack's words and the counts the summary gives
        if let Some(plan) = &plan {
            run.take_session(plan);
        }
        // After a restart the staging cards are the ones its word marks
        if let Some(word) = &args.testrun_at {
            run.setup = testrun::parse_queue_setup(word);
        }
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
        me.refresh_picks();
        // A hidden run (a check, a setup) writes no file unless --telemetry asks
        me.sink = if !writes || (me.setup_only && !args.telemetry) { Some(Sink::default()) } else { session_sink(root.as_deref(), me.session_dir.as_deref()).or_else(|| Some(Sink::default())) };
        me
    }

    pub fn on(&self) -> bool {
        self.run.as_ref().is_some_and(Run::on)
    }

    /// The scene's steps have begun to run the game (its first wait, walk, order or fall): in a
    /// test run, where its mission starts
    pub fn under_way(&self) -> bool {
        self.run.is_some() && self.recording
    }

    /// The tag panel, the note box or the picker is open: it takes every key, and the game's are let go
    pub fn note_open(&self) -> bool {
        self.run.as_ref().is_some_and(Run::boxed)
    }

    /// The mouse wheel moves the picker's choice: whether it was the picker's
    pub fn wheel(&mut self, y: f32) -> bool {
        self.run.as_mut().is_some_and(|r| r.wheel(y))
    }

    /// The picker's cards made again from the results, so what failed a moment ago shows
    fn refresh_picks(&mut self) {
        let root = self.root.clone();
        let Some(run) = self.run.as_mut() else { return };
        let records = |id: &str| root.as_deref().map(|r| testrun::read_records(&testrun::results_file(r, id))).unwrap_or_default();
        run.picks = testrun::pick_items(&run.lists, &records, &run.fresh, &run.auto);
        self.picks_fresh = true;
    }

    /// The window lost focus: no modifier or hide key stays held. When the box has just opened or
    /// closed, only the game's keys are let go: Right Ctrl is still held for the next verdict key.
    pub fn let_go(&mut self) {
        if std::mem::take(&mut self.box_turned) {
            return;
        }
        self.control.let_go();
        self.hide = false;
    }

    /// A key or a pad button: whether the run takes it, and what comes of it
    pub fn key(&mut self, input: Input, down: bool, repeat: bool) -> Handled {
        if !self.picks_fresh && down && matches!(input, Input::Kp0 | Input::PadLb) && self.run.as_ref().is_some_and(|r| r.on()) {
            self.refresh_picks();
        }
        let Some(run) = self.run.as_mut().filter(|r| r.on()) else { return Handled::Pass };
        // Only the card's own phases take keys; any key goes on from a list error or a summary
        let noted = run.boxed();
        let (handled, effects) = run.key(&mut self.control, input, down, repeat);
        self.pending.extend(effects);
        self.box_turned = noted != run.boxed();
        match handled {
            Handled::Pass if down && !repeat && summary_goes_on(input, &run.phase) => {
                self.pending.extend(run.any_key());
                Handled::Swallow
            }
            Handled::Hide(held) => {
                self.hide = held;
                handled
            }
            other => other,
        }
    }

    /// A typed character: into the box when it is open; the digit a verdict key types is not typed,
    /// even after the box has closed
    pub fn typed(&mut self, ch: char) -> bool {
        match self.run.as_mut() {
            Some(run) => run.typed_with(&mut self.control, ch),
            None => self.control.eats(ch),
        }
    }

    /// What the card says now, if one shows
    pub fn card(&mut self, key: &dyn Fn(&str) -> String) -> Option<Card> {
        // The pad's card mode shows on the card's border and in its controls
        if let Some(run) = self.run.as_mut() {
            run.armed = self.control.card_mode;
        }
        let run = self.run.as_ref().filter(|r| r.on())?;
        if self.hide {
            return None;
        }
        // The shown card's list's records, for its freshness; the summary's are every queued list's
        let want = (run.at, run.phase == Phase::Summary);
        if self.card_records.as_ref().map(|(k, _)| *k) != Some(want) {
            let mut ids: Vec<&str> = Vec::new();
            if want.1 {
                for e in &run.queue {
                    if !ids.contains(&e.list.as_str()) {
                        ids.push(&e.list);
                    }
                }
            } else if let Some((list, _)) = run.shown() {
                ids.push(&list.id);
            }
            let records = self.root.as_deref().map(|root| ids.iter().flat_map(|id| testrun::read_records(&testrun::results_file(root, id))).collect()).unwrap_or_default();
            self.card_records = Some((want, records));
        }
        let mut card = run.card_with(self.card_records.as_ref().map_or(&[][..], |(_, r)| r.as_slice()), key)?;
        // A mark just made, or one that failed, is said on the card for a few seconds
        let now = std::time::Instant::now();
        if self.mark_say.as_ref().is_some_and(|m| m.expired(now)) {
            self.mark_say = None;
        }
        if let Some(m) = &self.mark_say {
            card.lines.push(m.line());
        }
        Some(card)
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
        Some(SceneLog::new(testrun_replay::Header { list: list.id.clone(), test: test.id.clone(), rev: test.rev, seed: test.seed_value(), build: build.to_string(), exact: true, rules: rogue_reborn::recording::VERSION, rule_flags: rogue_reborn::recording::RuleFlags::live(&test.rules_off), ..Default::default() }))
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

    pub fn request_redo(&mut self) {
        self.want_redo = true;
    }

    /// The settings the scene's `setting` lines ask about
    pub fn asked_settings(&self) -> Vec<String> {
        let Some((_, test)) = self.run.as_ref().and_then(|r| r.current()) else { return Vec::new() };
        test.expect.iter().filter_map(|e| match &e.kind {
            rogue_reborn::testrun_expect::Kind::Setting(name, _) => Some(name.clone()),
            _ => None,
        }).collect()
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

    /// What the steps made happen since the last call, for the game to show and say
    pub fn take_told(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.told)
    }

    /// The round's kills so far, a line each, for the F2 dump
    pub fn kill_feed(&self) -> &[String] {
        self.sink.as_ref().map_or(&[], |s| s.kill_feed())
    }

    /// Puts what is on its way to the events file on disk (a second at most): before the program ends
    pub fn flush_log(&mut self) {
        if let Some(s) = self.sink.as_mut() {
            s.finish_tallies(self.last_t);
            s.flush();
        }
    }

    /// What sounded this frame, at game time `now`
    pub fn heard(&mut self, now: f32, notes: Vec<rogue_reborn::sound::SoundNote>) {
        self.last_t = now;
        // While a scene is being put in place, what happens is no one's to read
        if self.run.is_some() && !self.recording {
            return;
        }
        let clock = self.began.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f64();
        if let Some(s) = self.sink.as_mut() {
            s.heard(clock, now, &notes);
        }
    }

    /// Lines of the session log written as they are, after what is still held: a mark's
    pub fn session_lines(&mut self, now: f32, lines: Vec<String>) {
        if let Some(s) = self.sink.as_mut().filter(|_| !lines.is_empty()) {
            s.finish_tallies(now);
            for line in lines {
                s.line(now, line, true);
            }
        }
    }

    /// The session's folder as a dump names it (`sessions/<time>-<pid>`), when the game keeps one
    pub fn session_name(&self) -> Option<String> {
        self.sink.as_ref().filter(|s| s.writes())?;
        Some(format!("sessions/{}", self.session_dir.as_ref()?.file_name()?.to_string_lossy()))
    }

    /// What the sim noted this frame (shots, hits, kills, rounds) goes to the file and the round's
    /// kill feed; once a second of game time, the roster; and the mission's start and end.
    /// Whether the mission's start line, which holds the settings, is still to be written
    pub fn needs_settings(&self) -> bool {
        // Not while a scene is put in place: `record` leaves that for later
        !self.mission_began && self.sink.is_some() && !(self.run.is_some() && !self.recording)
    }

    /// Whether the settings are kept in the events file: only when the sim traces and a file (or
    /// the in-memory log) is there. Without it the settings are not looked at at all.
    pub fn logs_settings(&self, trace_on: bool) -> bool {
        trace_on && self.sink.is_some()
    }

    /// The settings and rules the mission plays with (JSON objects), for its start line
    pub fn set_effective(&mut self, settings: String, rules: String) {
        self.effective = Some((settings, rules));
    }

    /// A frame's timing lines (`hitch`): a hitch is kept for a mark's recent events, a second's summary only in the file
    pub fn log_timing(&mut self, now: f32, lines: rogue_reborn::hitch::Lines) {
        let Some(sink) = self.sink.as_mut() else { return };
        if let Some(line) = lines.hitch {
            sink.line(now, line, true);
        }
        if let Some(line) = lines.frames {
            sink.line(now, line, false);
        }
    }

    /// A line of the view of a man who is down (`death_view::view_json`)
    pub fn log_death_view(&mut self, now: f32, line: String) {
        if let Some(sink) = self.sink.as_mut() {
            sink.line(now, line, true);
        }
    }

    /// A saved setting changed while the game ran, and who changed it (`console`, `menu`, `preset`, `bind`)
    pub fn setting_changed(&mut self, now: f32, change: &crate::settinglog::Change) {
        if let Some(sink) = self.sink.as_mut() {
            sink.line(now, crate::settinglog::setting_json(now, change.name, &change.old.to_string(), &change.new.to_string(), change.source), true);
        }
    }

    pub fn record(&mut self, sim: &mut Sim, squad: Option<&Squad>, me: usize) {
        if !sim.trace_on {
            return;
        }
        let traces = std::mem::take(&mut sim.trace);
        let doors = std::mem::take(&mut sim.door_notes.list);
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
            // What the mission is played with, read as the game reads it (see `settinglog`)
            let (settings, rules) = self.effective.take().unwrap_or_else(|| ("{}".to_string(), "{}".to_string()));
            sink.line(now, format!("{{\"t\":{now:.2},\"event\":\"mission_start\",\"level\":{},\"mission\":{},\"difficulty\":{},\"terrorists\":{terrorists},\"hostages\":{hostages},\"team\":{team},\"settings\":{settings},\"rules\":{rules}}}",
                json_text(&info.level), info.mission.as_deref().map_or("null".to_string(), json_text), json_text(&info.difficulty)), true);
            if let Some(line) = rogue_reborn::telemetry::hunt_start_line(now, &sim.npcs) {
                sink.line(now, line, false);
            }
            for line in rogue_reborn::telemetry::fire_team_lines(now, &sim.npcs) {
                sink.line(now, line, false);
            }
        }
        for n in &doors {
            sink.door(n.t, rogue_reborn::sim::doornote::tally_note(sim, me, n));
        }
        sink.tick_tallies(self.began.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f64(), now);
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
            sink.line(now, self.roster_log.snapshot(now, me, &rows), false);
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

    /// A bullet hit asked for the sound file `file` (as `C_BLMUD.WAV`); kept only while a test run
    /// plays, as a game outside one shoots on for hours
    pub fn note_hit_sound(&mut self, file: String) {
        if self.run.is_some() {
            self.scene.hit_sounds.push(file);
        }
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
    /// `drawn` is what the frame before drew, and `feed` the kill feed's lines on screen.
    pub fn observe(&mut self, sim: &Sim, squad: Option<&mut Squad>, me: usize, events: &[Event], raw_dt: f32, drawn: &Drawn, waypoint: Option<usize>, feed: &[String]) {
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
        facts.player_pos = sim.players[me].player.pos;
        facts.feed = feed.to_vec();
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
        facts.hit_sounds = self.scene.hit_sounds.clone();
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
            // A card played only to stage the one after it (`--after`) ends with no report
            if self.run.as_ref().is_some_and(check_goes_on) {
                let next = self.run.as_mut().map(Run::go_on).unwrap_or_default();
                self.pending.extend(next);
            } else {
                self.finish_check(sim, squad.as_deref(), me, None);
            }
        }
    }

    /// The state of the scene as a line of JSON, with `mode` `setup` or `check`
    fn json_line(&self, mode: &str, sim: &Sim, squad: Option<&Squad>, me: usize) -> String {
        let Some(run) = self.run.as_ref() else { return "{}".to_string() };
        let (list, test) = run.current().map(|(l, t)| (l.id.as_str(), t.id.as_str())).unwrap_or_default();
        // A follower's check is its head's: no pass of its own, and the head it is carried by
        let carried = self.carried_by();
        let pass = (mode == "check" && carried.is_none()).then(|| self.scene.tracker.lines().all(|(_, c)| c == Check::Pass));
        let carried = carried.map_or(String::new(), |h| format!(",\"carried_by\":{}", json_text(&h)));
        let checks: Vec<String> = run.scene.checks.iter().map(|(l, c)| format!("{{\"line\":\"{l}\",\"state\":\"{}\"}}", c.name())).collect();
        // Why the check is held, if it is
        let held = self.held_why.as_deref().map_or("null".to_string(), json_text);
        // The checks once more as one string (`line=pass;line=pending`), for a reader that cannot take an array apart
        let checks_text = json_text(&run.scene.checks_text());
        let state = Snapshot { level: &self.info.level, mission: self.info.mission.as_deref(), difficulty: &self.info.difficulty, sim, squad, me, fps: 0.0, events: self.recent_events(live::EVENTS), test: self.test_info(), roster: None };
        format!("{{\"testrun\":{{\"list\":\"{list}\",\"test\":\"{test}\",\"mode\":\"{mode}\",\"pass\":{}{carried},\"held\":{held},\"seed\":{},\"t\":{:.2},\"checks\":[{}],\"checks_text\":{checks_text},\"perf\":\"{}\",\"drawn\":{}}},\"state\":{}}}",
            pass.map_or("null".to_string(), |p| p.to_string()), self.scene.seed, self.scene.last_t, checks.join(","), run.scene.perf, self.drawn_json(), state.to_json(&testrun::now_stamp(), std::process::id(), true))
    }

    /// The head of the card being checked, when it is a follower: its head's card carries the
    /// scene's auto-checks, so the follower's check has none of its own
    fn carried_by(&self) -> Option<String> {
        let (list, test) = self.run.as_ref()?.current()?;
        test.same_scene.as_ref().filter(|_| test.expect.is_empty()).map(|h| format!("{}/{h}", list.id))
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

    /// The scene is over, or could not be had (`held`: why): say how it stood, and end with 0 if
    /// every expect line is met, 1 if not, 3 if it is held (see `check_exit`)
    fn finish_check(&mut self, sim: &Sim, squad: Option<&Squad>, me: usize, held: Option<&str>) {
        let ok = self.scene.tracker.lines().all(|(_, c)| c == Check::Pass);
        self.held_why = held.map(str::to_string);
        if let Some(run) = self.run.as_ref() {
            // The checked card: a held scene may be the one `--after` plays before it
            let id = run.queue.last().map(|e| format!("{}/{}", e.list, e.test)).unwrap_or_default();
            // A follower has no expect lines of its own: its head's card checks the scene
            let verdict = match (held, self.carried_by()) {
                (Some(why), _) => format!("HELD {why}"),
                (None, Some(head)) => format!("CARRIED BY ITS HEAD {head} (a follower has no expect lines)"),
                (None, None) => (if ok { "PASS" } else { "FAIL" }).to_string(),
            };
            println!("check {id}: {verdict} after {:.1} s, seed {}", self.scene.last_t, self.scene.seed);
            for (line, state) in &run.scene.checks {
                println!("  {:7} {line}", state.name());
            }
            if !run.scene.perf.is_empty() {
                println!("  perf: {}", run.scene.perf);
            }
            // What the scene came to, for whoever looks into why it is held
            if held.is_some() {
                for line in scene_report(sim, squad, me) {
                    println!("  {line}");
                }
            }
        } else if let Some(why) = held {
            println!("check ?: HELD {why}");
        }
        if self.json {
            println!("{}", self.json_line("check", sim, squad, me));
        }
        self.flush_log();
        // The game ends here, so its state file goes with it
        if let Some(dir) = testrun::data_dir() {
            let _ = std::fs::remove_file(live::dir_for(&dir).join(live::STATE_FILE));
        }
        // With a clip or a picture of the end, the game draws once more and the main loop finishes
        // the clip, writes the picture and stops
        let code = check_exit(ok, held);
        if self.clip || self.ref_frame {
            self.exit_code = code;
            self.clip_over = true;
            return;
        }
        std::process::exit(code)
    }
}

/// What a check ends with: 0 when every expect line is met, 1 when one is not, and 3 when its scene
/// is held (a setup fault, a scene that could not be staged, a skip), whatever its lines say: the
/// card is wrong, not what it checks
fn check_exit(all_met: bool, held: Option<&str>) -> i32 {
    match held {
        Some(_) => 3,
        None => i32::from(!all_met),
    }
}

/// Why a check is held, naming the card `--after` played first when it was that card's scene
fn held_reason(run: &Run, why: &str) -> String {
    match (run.current(), run.queue.last()) {
        (Some((l, t)), Some(last)) if (l.id.as_str(), t.id.as_str()) != (last.list.as_str(), last.test.as_str()) => format!("the card played before it, {}/{}: {why}", l.id, t.id),
        _ => why.to_string(),
    }
}

/// The lines of `rr --testrun order`: every card a session could play (not a shell card, not held,
/// not carried on a held card), in the session's order, as `list/test<TAB>after<TAB>how`. `after` is
/// the card before it (`-` when the level is loaded again), which a precheck plays first so the
/// scene is the one a tester gets; `how` is `reload`, `reset`, `carry` or `same`. Then each shell
/// card that is not held, as `list/test<TAB>-<TAB>shell`.
fn order_lines(lists: &[List]) -> Vec<String> {
    let all: Vec<Entry> = lists.iter().flat_map(|l| l.tests.iter().filter(|t| t.shell.is_none()).map(|t| Entry { list: l.id.clone(), test: t.id.clone() })).collect();
    let (queue, _) = testrun::session(lists, &all, &|_| false);
    let test = |e: &Entry| lists.iter().find(|l| l.id == e.list).and_then(|l| l.test(&e.test));
    let mut out = Vec::new();
    for (i, e) in queue.iter().enumerate() {
        let before = i.checked_sub(1).map(|j| &queue[j]);
        let how = match (before.and_then(test), test(e)) {
            (Some(b), Some(t)) => testrun_order::follow(b, t),
            _ => Follow::Reload,
        };
        let word = match how {
            Follow::Reload => "reload",
            Follow::Reset => "reset",
            Follow::Carry => "carry",
            Follow::SameScene => "same",
        };
        let after = match before {
            Some(b) if how != Follow::Reload => format!("{}/{}", b.list, b.test),
            _ => "-".to_string(),
        };
        out.push(format!("{}/{}\t{after}\t{word}", e.list, e.test));
    }
    for l in lists {
        for t in l.tests.iter().filter(|t| t.shell.is_some() && t.hold.is_none()) {
            out.push(format!("{}/{}\t-\tshell", l.id, t.id));
        }
    }
    out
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

/// This run's session folder under rr's data folder `root`: `sessions/<time>-<pid>`
fn session_folder(root: &std::path::Path) -> std::path::PathBuf {
    root.join("sessions").join(format!("{}-{}", testrun::now_stamp(), std::process::id()))
}

/// The events file of this session, when the folder for it can be made: `sessions/<time>-<pid>/events.jsonl`,
/// the oldest sessions beyond the last `KEEP_SESSIONS` removed
fn session_sink(root: Option<&std::path::Path>, dir: Option<&std::path::Path>) -> Option<Sink> {
    let sessions = root?.join("sessions");
    let dir = dir?.to_path_buf();
    let started = dir.file_name()?.to_string_lossy().rsplit_once('-')?.0.to_string();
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
    args.rules_off = test.rules_off.clone();
    args.mission = test.mission.clone();
    args.terrorists = test.terrorists;
    // Our hunt settings as the card has them (off unless it says), not the player's
    args.hunt_safe_distance = Some(test.hunt_safe_distance);
    args.hunt_uncapped = Some(test.hunt_uncapped);
    args.hunt_teams = Some(false);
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
    /// `terrorist` and `hostage` steps that were carried out (the scene's setup check counts them)
    terrorists_placed: usize,
    hostages_placed: usize,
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
        Steps { list: list.to_vec(), at: 0, since: None, settle_until: 0.0, under_way: false, floor_waits: 0, terrorists_placed: 0, hostages_placed: 0 }
    }

    /// Carries out the steps up to one that takes time
    fn run(&mut self, c: &mut Controls, sim: &mut Sim, me: usize, squad: &mut Option<Squad>, npc_actor: &mut Vec<Option<usize>>, test: &Test) -> Outcome {
        loop {
            let Some(step) = self.list.get(self.at).cloned() else { return Outcome::Done };
            // The game's time, and the time it has stood still under the quick menu
            let now = sim.time + c.testrun.held;
            self.under_way |= matches!(step, Step::Wait(_) | Step::Walk { .. } | Step::Order(_) | Step::Down(_) | Step::DownMe | Step::DownOther { .. });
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
                    c.testrun.told.extend(carried.iter().cloned());
                    c.testrun.carry.extend(carried);
                    // What a step puts in the game is in the scene's recording; an order and a key
                    // reach the game as an order and as the player's input, which it holds already
                    if done.is_ok() {
                        match other {
                            Step::Terrorist { .. } => self.terrorists_placed += 1,
                            Step::Hostage(_) => self.hostages_placed += 1,
                            _ => {}
                        }
                    }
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
            // The dead stay down for the scene; the fall is said as the settings are now (a step
            // before may have changed them this frame)
            sim.respawn = false;
            sim.fall_lines = c.toggles.says_falls(c.session.net.is_some());
            sim.fire_mode_announce = c.toggles.fire_mode_announce;
            carry.extend(sim.strike_dead(slot));
        }
        Step::DownOther { team, n } => {
            let slot = squad.as_ref().and_then(|s| s.other_team_slots(usize::MAX).into_iter().find(|(t, _)| t == team)).and_then(|(_, slots)| slots.get(n - 1).copied());
            let Some(slot) = slot else { return Err(format!("member {n} of team {team} is not in the plan")) };
            sim.respawn = false;
            sim.fall_lines = c.toggles.says_falls(c.session.net.is_some());
            sim.fire_mode_announce = c.toggles.fire_mode_announce;
            carry.extend(sim.strike_dead(slot));
        }
        Step::DownMe => {
            if squad.is_none() {
                return Err("a step needs the team, and there is none".to_string());
            }
            // The player's operative falls, and the next living member takes over within a tick
            sim.respawn = false;
            sim.fall_lines = c.toggles.says_falls(c.session.net.is_some());
            sim.fire_mode_announce = c.toggles.fire_mode_announce;
            carry.extend(sim.strike_dead(me));
        }
        // A fresh start has none (the game starts without them); a scene carried over from the card
        // before has the terrorists that card placed, and `none` takes them away too
        Step::Terrorists { keep: false } => drop_terrorists(&mut sim.npcs, npc_actor),
        Step::Terrorists { .. } => {}
        Step::Terrorist { at, yaw, aware, investigate } => {
            let alertness = if *aware { Alertness::Alert } else { Alertness::Bored };
            // Facing as the player's yaw would, which is the other way round for a character
            add_character(sim, npc_actor, &c.session.map_path, test, true, *at, -*yaw, alertness, (*investigate).then_some(mission::Roe::Investigate))?;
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
        Step::OnlyGrenadier => {
            let now = sim.time;
            let Some(keep) = sim.npcs.iter().position(|n| n.health.hp > 0.0 && !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| m.frags > 0)) else { return Err("the mission has no terrorist with a frag grenade".to_string()) };
            for (_, n) in sim.npcs.iter_mut().enumerate().filter(|(i, n)| *i != keep && n.mind.is_some() && !n.health.is_dead()) {
                n.health.hp = 0.0;
                n.health.state = rogue_reborn::combat::NpcState::Dead { motion: "thdu_e2", start: now };
            }
        }
        Step::Hostage(at) => add_character(sim, npc_actor, &c.session.map_path, test, false, *at, 0.0, Alertness::Bored, None)?,
        Step::Order(command) => c.pressed.squad = Some(*command),
        // The console's key opens and closes it, as it does from the keyboard
        Step::Key { input: Input::Grave, down } => {
            if *down {
                c.prompt.toggle();
            }
        }
        Step::Key { input, down } => c.key(*input, *down),
        Step::Console(line) => c.run(line),
        Step::God(on) => sim.god = *on,
        Step::Wait(_) | Step::Walk { .. } => {}
        Step::Pad(_) | Step::Click(_) | Step::Point(_) => return Err("pad, click and point steps are a shell card's".to_string()),
    }
    Ok(())
}

/// How far short of a point a ray may stop and the point still be seen: a switch is on a wall
const LOOK_MARGIN: f32 = 150.0;

/// A scene begins with the god mode the game was started with: a `god on` an earlier scene left on
/// does not carry into one that expects to be hurt (as `frag-hurts-you` does)
fn reset_god(god: &mut bool, god_arg: bool, hurt: bool) {
    *god = god_arg || !hurt;
}

/// Takes every terrorist out of the scene, living or dead, with the actor slot kept in step
fn drop_terrorists(npcs: &mut Vec<rogue_reborn::sim::characters::Npc>, npc_actor: &mut Vec<Option<usize>>) {
    let mut at = 0;
    npcs.retain(|n| {
        let keep = n.mind.is_none();
        if !keep && at < npc_actor.len() {
            npc_actor.remove(at);
        } else {
            at += 1;
        }
        keep
    });
}

/// Sets down a terrorist or a hostage from the level's own mission
fn add_character(sim: &mut Sim, npc_actor: &mut Vec<Option<usize>>, map_path: &std::path::Path, test: &Test, armed: bool, at: [f32; 3], yaw: f32, alertness: Alertness, roe: Option<rogue_reborn::mission::Roe>) -> Result<(), String> {
    // A level whose missions are named for another map (a hunt's file) takes the card's own
    let file = mission::find(map_path, test.difficulty)
        .or_else(|| test.mission.as_deref().and_then(|m| mission::named(m, test.difficulty)))
        .ok_or("the level has no mission to take a character from")?;
    let teams = mission::read(&file).map_err(|e| format!("{e:#}"))?;
    let setting = mission::Setting { difficulty: test.difficulty, scaled_skills: rogue_reborn::recording::live_difficulty_skills(&test.rules_off), ..mission::setting(&file) };
    let Some(characters) = sim.characters.as_mut() else { return Err("no character models are loaded".to_string()) };
    let seed = testrun::fnv(&test.id);
    let Some(npc) = place_scene_character(&teams, armed, seed, &setting, &sim.world, characters, at, yaw, alertness, roe) else {
        return Err(format!("the mission has no {} to set down", if armed { "armed terrorist" } else { "hostage" }));
    };
    sim.add_npc(npc);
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
    // A skip and a redo asked for at once: the skip wins, and the redo is not kept for the next card
    let skip = std::mem::take(&mut c.testrun.want_skip);
    let redo = std::mem::take(&mut c.testrun.want_redo);
    if skip {
        let skipped = c.testrun.run.as_mut().map(Run::control_skip).unwrap_or_default();
        c.testrun.steps = None;
        c.testrun.setup_began = None;
        carry_out(c, sim, skipped);
        end_check_if_skipped(c);
    }
    // A redo by the control file is taken when the card asks its question or the scene is being set
    // up, and dropped at any other time (a note box, a summary)
    if c.testrun.run.as_ref().is_some_and(|r| control_redo(skip, redo, &r.phase)) {
        let again = c.testrun.run.as_mut().map(|r| r.command(Cmd::Redo, false)).unwrap_or_default();
        carry_out(c, sim, again);
    }
    if c.testrun.want_mark && c.testrun.run.as_ref().is_some_and(|r| r.phase == Phase::Showing) {
        c.testrun.want_mark = false;
        let marked = c.testrun.run.as_mut().map(|run| run.mark_note(CONTROL_NOTE)).unwrap_or_default();
        carry_out(c, sim, marked);
    }
    let Some(run) = c.testrun.run.as_mut() else { return };
    // The next scene needs a new game, or the level started over, which comes once this frame is
    // over: its steps must not run here, on what the scene before left (its dead team, its dead
    // terrorists)
    if run.phase != Phase::SettingUp || steps_wait_for_restart(c.testrun.restart.as_deref()) || c.testrun.restage.is_some() {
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
            reset_god(&mut sim.god, c.testrun.god_arg, test.hurt);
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
            // The scene must be the card's: no teammate where none was asked, every terrorist placed
            let staged = Staged {
                level: c.testrun.info.level.clone(),
                members: squad.as_ref().map_or(0, |s| s.members().len()),
                player_alive: sim.players[me].hp > 0.0,
                terrorists_placed: steps.terrorists_placed,
                hostages_placed: steps.hostages_placed,
                list: c.testrun.run.as_ref().and_then(|r| r.current()).map(|(l, _)| l.id.clone()).unwrap_or_default(),
                god: sim.god,
                terrorists_alive: sim.npcs.iter().filter(|n| n.mind.is_some() && !n.health.is_dead()).count(),
                objective: {
                    let feet = sim.players[me].player.pos;
                    let mut spots: Vec<[f32; 3]> = sim.gadgets.objects.iter().filter(|o| !o.done).map(|o| o.pos).collect();
                    if let Some(rules) = sim.rules.as_ref() {
                        spots.extend(rules.hostages.iter().filter_map(|h| sim.npcs.get(h.npc)).filter(|n| !n.health.is_dead()).map(|n| [n.pos[0], n.floor, n.pos[2]]));
                        spots.extend(rules.extraction.map(|z| z.center()));
                    }
                    let flat = |p: &[f32; 3]| ((p[0] - feet[0]).powi(2) + (p[2] - feet[2]).powi(2)).sqrt();
                    spots.iter().map(|p| (*p, flat(p))).min_by(|a, b| a.1.total_cmp(&b.1))
                },
                sight: test.steps.iter().rev().find_map(|s| match s {
                    Step::Look(p) => Some(*p),
                    _ => None,
                }).map(|p| {
                    let eye = sim.eye(me);
                    let d = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    let clear = len < 1.0 || sim.world.raycast(eye, [d[0] / len, d[1] / len, d[2] / len], len).is_none_or(|hit| hit >= len - LOOK_MARGIN);
                    Sight::of(eye, c.pview.camera.yaw, c.pview.camera.pitch, p, clear)
                }),
            };
            for w in warnings(&test, &staged) {
                println!("setup warning: {w}");
            }
            let faults = faults(&test, &staged, c.testrun.check);
            if !faults.is_empty() {
                let why = format!("card setup: {}", faults.join("; "));
                steps.release(c);
                eprintln!("the scene of {} is not the card's: {why}", test.id);
                c.testrun.settled = Some(0);
                let effects = c.testrun.run.as_mut().map(|r| r.failed(&why, wall)).unwrap_or_default();
                carry_out(c, sim, effects);
                hold_check(c, sim, squad.as_ref(), me, &why);
                if c.testrun.setup_only && !c.testrun.check {
                    std::process::exit(1);
                }
                return;
            }
            if let Some(run) = c.testrun.run.as_mut() {
                (run.scene.setup_left, run.scene.fast, run.scene.stuck) = (None, false, false);
            }
            steps.release(c);
            c.testrun.recording = true;
            c.testrun.settled = Some(0);
            let next = c.testrun.run.as_mut().map(Run::ready).unwrap_or_default();
            c.testrun.pending.extend(next);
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
            // A check whose scene cannot be staged is held
            hold_check(c, sim, squad.as_ref(), me, &why);
            if c.testrun.setup_only && !c.testrun.check {
                // A hidden run that cannot stage its scene is a failure
                std::process::exit(1);
            }
        }
    }
}

/// A check's scene is not the card's, or could not be staged: the check ends held, with `why`
fn hold_check(c: &mut Controls, sim: &Sim, squad: Option<&Squad>, me: usize, why: &str) {
    let t = &mut *c.testrun;
    if !t.check || t.clip_over {
        return;
    }
    // Without a card in play (none should be) the check still ends held, with the reason as it is
    let why = t.run.as_ref().map_or_else(|| why.to_string(), |r| held_reason(r, why));
    t.finish_check(sim, squad, me, Some(&why));
}

/// Whether a scene's steps wait: the game is about to start again for it, and the steps belong to
/// the new game, not to the one that is ending
fn steps_wait_for_restart(restart: Option<&str>) -> bool {
    restart.is_some()
}

/// Whether the control file's redo is taken this frame: a skip asked at the same time wins, and a
/// redo is taken only while the card asks its question or the scene is being set up
fn control_redo(skip: bool, redo: bool, phase: &Phase) -> bool {
    redo && !skip && matches!(phase, Phase::Showing | Phase::SettingUp)
}

/// A recording being played: its steps are put into the game before the tick that follows them,
/// and when it has all been played, how it ended is said
fn play_back(c: &mut Controls, sim: &mut Sim, me: usize, squad: &mut Option<Squad>, npc_actor: &mut Vec<Option<usize>>, test: &Test) {
    if !std::mem::replace(&mut c.testrun.replay_began, true) {
        reset_god(&mut sim.god, c.testrun.god_arg, test.hurt);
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
        c.testrun.told.extend(carried.iter().cloned());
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
        let next = c.testrun.run.as_mut().map(Run::ready).unwrap_or_default();
        c.testrun.pending.extend(next);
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
                c.testrun.card_records = None;
                c.testrun.picks_fresh = false;
                if let Err(e) = testrun::append_record(&path, &record) {
                    eprintln!("could not write the result to {}: {e}", path.display());
                } else {
                    println!("{}: {} {}{}", record.test, record.verdict.name(), record.note, if record.mark.is_empty() { String::new() } else { format!(" (mark {})", record.mark) });
                }
            }
            Effect::Mark(name) => {
                let Some(root) = c.testrun.root.as_deref() else {
                    c.testrun.mark_say = Some(testrun::MarkSay::failed("no folder for the results", std::time::Instant::now()));
                    continue;
                };
                let mut failed: Option<String> = None;
                let stem = testrun::marks_dir(root).join(&name).join("mark");
                let events = c.testrun.sink.as_mut().map(|s| s.tail(sim.time)).unwrap_or_default();
                println!("mark {name}");
                // The scene's recording and its last seconds as pictures go in the mark's folder
                let dir = testrun::marks_dir(root).join(&name);
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    eprintln!("could not make the mark's folder {}: {e}", dir.display());
                    failed = Some(e.to_string());
                }
                if let Some(log) = c.session.scene_log.as_mut() {
                    log.header.checksum = sim.checksum();
                    match std::fs::write(dir.join(testrun_replay::FILE), log.to_text()) {
                        Ok(()) => println!("recording: {} ticks in {}", log.header.ticks, dir.join(testrun_replay::FILE).display()),
                        Err(e) => {
                            eprintln!("could not write the recording: {e}");
                            failed.get_or_insert(format!("the recording: {e}"));
                            c.toggles.mark_failed.push(format!("recording: {}", e.kind()));
                        }
                    }
                }
                if let Some(ring) = c.toggles.ring.as_ref().filter(|r| r.len() > 0) {
                    match ring.write(&dir.join("clip")) {
                        Ok(n) => println!("clip: {n} frames in {}", dir.join("clip").display()),
                        Err(e) => {
                            eprintln!("could not write the clip: {e}");
                            c.toggles.mark_failed.push("clip".to_string());
                        }
                    }
                }
                let now = std::time::Instant::now();
                c.testrun.mark_say = Some(match &failed {
                    Some(why) => testrun::MarkSay::failed(why, now),
                    None => testrun::MarkSay::made(&name, now),
                });
                c.toggles.mark = Some((stem.display().to_string(), events));
            }
            Effect::Stage(i) => stage(c, i),
            Effect::Share(i) => share(c, i),
        }
    }
}

/// How a scene is staged after the one loaded (none: nothing is loaded yet): a scene staged again
/// on its own head's (a follower's redo or back) starts over, as any card of the same setup does
fn staging_for(loaded: Option<&Test>, next: &Test) -> Follow {
    match loaded.map(|before| testrun_order::follow(before, next)) {
        None => Follow::Reload,
        Some(Follow::SameScene) => Follow::Reset,
        Some(how) => how,
    }
}

/// The queue of a check that `--after` names a card for: that card first, played to its end with
/// no report, then the checked card, which follows it as a session would have it follow
///
/// The card `--after` names may itself carry on or follow another: the whole chain before it is
/// played too, head first, so the checked card comes up on the scene a session would give it
fn after_queue(lists: &[List], after: &(String, String), card: &(String, String)) -> Vec<Entry> {
    let entry = |(list, test): &(String, String)| Entry { list: list.clone(), test: test.clone() };
    let mut chain = vec![entry(after)];
    while let Some(before) = testrun_order::predecessor(lists, &chain[0]) {
        chain.insert(0, before);
    }
    chain.push(entry(card));
    chain
}

/// Whether a key goes on from a list error (any key but Escape, the console's and Ctrl) or from a
/// summary (only Enter, Space or the pad's A: leaving the last one closes the game, so a key meant
/// for moving must not)
fn summary_goes_on(input: Input, phase: &Phase) -> bool {
    match phase {
        Phase::Error { .. } => !matches!(input, Input::Escape | Input::Grave | Input::LeftCtrl | Input::RightCtrl),
        Phase::Summary => matches!(input, Input::Enter | Input::KpEnter | Input::Space | Input::PadA),
        _ => false,
    }
}

/// Whether the tester has left the run from its last summary, so the game closes (a check never)
impl TestRunClient {
    pub fn left_run(&self) -> bool {
        !self.check && self.run.as_ref().is_some_and(|r| r.left)
    }
}

/// Whether a check's card is only played to stage the one after it: it is not the last
fn check_goes_on(run: &Run) -> bool {
    run.at + 1 < run.queue.len()
}

/// The scene of the queue's entry `i` comes next: in this game when its setup is the loaded
/// level's (carried on as it is with `keep_level`, else started over on it), or in a new one
fn stage(c: &mut Controls, i: usize) {
    // What the card before changed in the settings does not stay for this one
    let saved = c.testrun.settings.clone();
    let changed = c.console.restore(c.toggles, &saved, &mut Vec::new());
    if !changed.is_empty() {
        println!("settings put back after the card: {}", changed.join(", "));
    }
    // And its bindings
    if let Some(saved) = c.testrun.bindings.clone() {
        if c.console.restore_bindings(&saved) {
            println!("bindings put back after the card");
        }
    }
    c.testrun.fast = 1;
    c.testrun.setup_began = None;
    let t = &mut *c.testrun;
    let Some(run) = t.run.as_ref() else { return };
    let Some((list, test)) = run.queue.get(i).and_then(|e| run.lists.iter().find(|l| l.id == e.list).and_then(|l| l.test(&e.test).map(|t| (l, t)))) else {
        // A card no list has cannot be staged: say so and go on, never wait on it
        eprintln!("the card at place {i} of the queue is not in the lists: skipped");
        let next = t.run.as_mut().map(|r| r.failed("the card is not in the lists", 0.0)).unwrap_or_default();
        t.pending.extend(next);
        return;
    };
    let how = staging_for(t.loaded.as_ref(), test);
    if how == Follow::Reload {
        t.restart = Some(testrun::queue_word_with(&run.queue, i, &run.setup));
        return;
    }
    let (list, next) = (list.id.clone(), test.clone());
    // Started over from the card's own seed, as a new game of it would be (the main loop does it)
    if how == Follow::Reset {
        t.restage = Some(next.seed_value());
    }
    t.loaded = Some(next.clone());
    t.steps = None;
    t.settled = None;
    t.recording = false;
    t.reset_scene(&next);
    // The scene carries on from what the one before left, or starts over while the game's time goes
    // on, so its recording starts again but cannot be played from the level's beginning
    if let Some(log) = c.session.scene_log.as_mut() {
        *log = SceneLog::new(testrun_replay::Header { list, test: next.id.clone(), rev: next.rev, seed: next.seed_value(), build: log.header.build.clone(), exact: false, rules: rogue_reborn::recording::VERSION, rule_flags: rogue_reborn::recording::RuleFlags::live(&next.rules_off), ..Default::default() });
    }
    if let Some(ring) = c.toggles.ring.as_mut() {
        ring.clear();
    }
}

/// The queue's entry `i` is shown on the scene that is up (a follower after its head): nothing is
/// staged. It has no expect lines, so the scene's checks end with the card before; the recording
/// goes on, from the scene's beginning, now as this card's.
fn share(c: &mut Controls, i: usize) {
    let t = &mut *c.testrun;
    let Some(run) = t.run.as_ref() else { return };
    let Some((list, test)) = run.queue.get(i).and_then(|e| run.lists.iter().find(|l| l.id == e.list).and_then(|l| l.test(&e.test).map(|x| (l.id.clone(), x.clone())))) else { return };
    t.scene.tracker = Tracker::new(&test.expect);
    let checks: Vec<(String, Check)> = t.scene.tracker.lines().map(|(e, c)| (e.text.clone(), c)).collect();
    if let Some(run) = t.run.as_mut() {
        run.scene.checks = checks;
    }
    if let Some(log) = c.session.scene_log.as_mut() {
        (log.header.list, log.header.test, log.header.rev) = (list, test.id.clone(), test.rev);
    }
    t.loaded = Some(test);
}

/// The reason a check skipped by the control file is held with
const SKIPPED_REASON: &str = "skipped by the control file";

/// A check whose card was skipped (by the control file) has nothing more to wait for: it says so and
/// ends held, as a check whose scene could not be had does
fn end_check_if_skipped(c: &mut Controls) {
    let t = &mut *c.testrun;
    let Some(run) = t.run.as_ref().filter(|_| t.check && !t.clip_over) else { return };
    if !matches!(run.phase, Phase::Summary) {
        return;
    }
    // The skip moved the run past the card, so it is the entry before
    let id = run.queue.get(run.at.saturating_sub(1)).map(|e| format!("{}/{}", e.list, e.test)).unwrap_or_else(|| "?".to_string());
    println!("check {id}: HELD {SKIPPED_REASON}");
    t.held_why = Some(SKIPPED_REASON.to_string());
    // The game ends here, so its state file goes with it
    if let Some(dir) = testrun::data_dir() {
        let _ = std::fs::remove_file(live::dir_for(&dir).join(live::STATE_FILE));
    }
    let code = check_exit(false, Some(SKIPPED_REASON));
    if t.clip || t.ref_frame {
        (t.exit_code, t.clip_over) = (code, true);
    } else {
        std::process::exit(code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_enter_space_or_pad_a_leave_the_summary_and_any_key_leaves_an_error() {
        for k in [Input::Enter, Input::KpEnter, Input::Space, Input::PadA] {
            assert!(summary_goes_on(k, &Phase::Summary), "{k:?}");
        }
        for k in [Input::W, Input::Escape, Input::LeftCtrl, Input::Num7] {
            assert!(!summary_goes_on(k, &Phase::Summary), "{k:?}");
        }
        let err = Phase::Error { reason: String::new(), since: 0.0 };
        assert!(summary_goes_on(Input::W, &err) && !summary_goes_on(Input::Escape, &err));
        assert!(!summary_goes_on(Input::Enter, &Phase::Showing));
    }

    #[test]
    fn a_scene_that_waits_for_a_new_game_runs_no_steps_in_the_old_one() {
        assert!(steps_wait_for_restart(Some("a/b,a/c@1")));
        assert!(!steps_wait_for_restart(None));
    }

    #[test]
    fn the_control_files_redo_loses_to_a_skip_and_is_dropped_out_of_its_phases() {
        assert!(control_redo(false, true, &Phase::Showing) && control_redo(false, true, &Phase::SettingUp));
        assert!(!control_redo(true, true, &Phase::Showing), "a skip at the same time wins");
        assert!(!control_redo(false, true, &Phase::Summary) && !control_redo(false, true, &Phase::Over));
        assert!(!control_redo(false, false, &Phase::Showing));
    }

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

    /// A client on one card that asks its question, as a tester's run has it
    fn showing_client() -> TestRunClient {
        let list = List::parse("id = \"l\"\nfeature = \"L\"\n[[test]]\nid = \"t\"\nrev = 1\ntitle = \"T\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nsteps = [\"wait 1\"]").unwrap();
        let mut run = Run::new(vec![list], vec![Entry { list: "l".to_string(), test: "t".to_string() }], 0, "b", 0);
        run.ready();
        TestRunClient { run: Some(run), ..TestRunClient::off() }
    }

    /// A key down and up, with the game's keys handed off whenever the box opens or closes, as
    /// input.rs does
    fn route(c: &mut TestRunClient, input: Input, down: bool) {
        let noted = c.note_open();
        if c.key(input, down, false) != Handled::Pass && noted != c.note_open() {
            c.let_go();
        }
    }

    #[test]
    fn right_ctrl_held_stays_held_when_the_box_opens() {
        let mut c = showing_client();
        route(&mut c, Input::RightCtrl, true);
        route(&mut c, Input::Kp8, true);
        assert!(c.note_open(), "NumPad 8 opens the tag panel");
        // The 8 the key types comes after the box opened: it is not a tag
        assert!(c.typed('8'));
        assert!(matches!(&c.run.as_ref().unwrap().phase, Phase::Note(n) if n.tags == 0));
        route(&mut c, Input::Kp8, false);
        // Right Ctrl is still held: NumPad 8 again records the fail
        route(&mut c, Input::Kp8, true);
        let fails: Vec<&Record> = c.pending.iter().filter_map(|e| match e { Effect::Record(r) => Some(r), _ => None }).collect();
        assert_eq!(fails.iter().map(|r| r.verdict).collect::<Vec<_>>(), [testrun::Verdict::Fail]);
        assert!(!c.note_open());
        // Losing focus still lets Right Ctrl go
        let mut c = showing_client();
        route(&mut c, Input::RightCtrl, true);
        c.let_go();
        assert_eq!(c.key(Input::Kp8, true, false), Handled::Pass);
    }

    const SAME_LEVEL: &str = "id = \"l\"\nfeature = \"L\"\n\
        [[test]]\nid = \"one\"\nrev = 1\ntitle = \"One\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nsteps = [\"terrorists none\", \"pos 1,2,3 0\"]\n\
        [[test]]\nid = \"two\"\nrev = 1\ntitle = \"Two\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nsteps = [\"terrorists none\", \"pos 4,5,6 90\"]\n\
        [[test]]\nid = \"kept\"\nrev = 1\ntitle = \"Kept\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nkeep_level = true\nsteps = [\"terrorists none\", \"wait 1\"]\n\
        [[test]]\nid = \"tail\"\nrev = 1\ntitle = \"Tail\"\ncheck = [\"c\"]\nsame_scene = \"one\"\n\
        [[test]]\nid = \"far\"\nrev = 1\ntitle = \"Far\"\ncheck = [\"c\"]\nlevel = \"cl01\"\nsteps = [\"wait 1\"]\n";

    #[test]
    fn a_same_setup_card_restages_in_this_game() {
        let l = List::parse(SAME_LEVEL).unwrap();
        let t = |i: &str| l.test(i).unwrap();
        assert_eq!(staging_for(Some(t("one")), t("two")), Follow::Reset);
        assert_eq!(staging_for(Some(t("two")), t("kept")), Follow::Carry);
        assert_eq!(staging_for(Some(t("one")), t("far")), Follow::Reload);
        assert_eq!(staging_for(None, t("two")), Follow::Reload, "nothing is loaded yet");
        // Staged again (a redo, or back), a follower starts its head's scene over
        assert_eq!(staging_for(Some(t("one")), t("tail")), Follow::Reset);
    }

    #[test]
    fn after_plays_the_first_card_then_the_second() {
        let l = List::parse(SAME_LEVEL).unwrap();
        let q = after_queue(std::slice::from_ref(&l), &("l".to_string(), "one".to_string()), &("l".to_string(), "two".to_string()));
        assert_eq!(q, [Entry { list: "l".to_string(), test: "one".to_string() }, Entry { list: "l".to_string(), test: "two".to_string() }]);
        let mut run = Run::new(vec![l], q, 0, "b", 0);
        run.ready();
        assert!(check_goes_on(&run), "the first card is played to its end without a report");
        // No record, and the second card is staged on the loaded level
        assert_eq!(run.go_on(), [Effect::Stage(1)]);
        assert_eq!((run.at, &run.phase), (1, &Phase::SettingUp));
        run.ready();
        assert!(!check_goes_on(&run), "the second card ends the check");
    }

    const ORDERED: &str = "id = \"l\"\nfeature = \"L\"\n\
        [[test]]\nid = \"one\"\nrev = 1\ntitle = \"One\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nsteps = [\"terrorists none\", \"pos 1,2,3 0\"]\n\
        [[test]]\nid = \"kept\"\nrev = 1\ntitle = \"Kept\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nkeep_level = true\nsteps = [\"terrorists none\", \"wait 1\"]\n\
        [[test]]\nid = \"far\"\nrev = 1\ntitle = \"Far\"\ncheck = [\"c\"]\nlevel = \"cl01\"\nsteps = [\"wait 1\"]\n\
        [[test]]\nid = \"menu\"\nrev = 1\ntitle = \"Menu\"\ncheck = [\"c\"]\nshell = \"main_menu\"\nsteps = [\"wait 1\"]\n\
        [[test]]\nid = \"two\"\nrev = 1\ntitle = \"Two\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nsteps = [\"terrorists none\", \"pos 4,5,6 90\"]\n\
        [[test]]\nid = \"tail\"\nrev = 1\ntitle = \"Tail\"\ncheck = [\"c\"]\nsame_scene = \"two\"\n\
        [[test]]\nid = \"later\"\nrev = 1\ntitle = \"Later\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nhold = \"waiting on art\"\nsteps = [\"terrorists none\", \"wait 1\"]\n\
        [[test]]\nid = \"after-later\"\nrev = 1\ntitle = \"After later\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nkeep_level = true\nsteps = [\"terrorists none\", \"wait 1\"]\n\
        [[test]]\nid = \"held-menu\"\nrev = 1\ntitle = \"Held menu\"\ncheck = [\"c\"]\nshell = \"main_menu\"\nhold = \"broken\"\nsteps = [\"wait 1\"]\n";

    #[test]
    fn after_brings_the_whole_chain_before_the_card_it_names() {
        let lists = vec![List::parse(ORDERED).unwrap()];
        let id = |t: &str| ("l".to_string(), t.to_string());
        let names: Vec<String> = after_queue(&lists, &id("kept"), &id("two")).into_iter().map(|e| e.test).collect();
        assert_eq!(names, ["one", "kept", "two"], "a carried card brings the card it carries on");
        let names: Vec<String> = after_queue(&lists, &id("one"), &id("kept")).into_iter().map(|e| e.test).collect();
        assert_eq!(names, ["one", "kept"]);
    }

    #[test]
    fn order_lines_name_the_card_before_a_carried_one() {
        let lists = vec![List::parse(ORDERED).unwrap()];
        let lines = order_lines(&lists);
        let queue: Vec<&str> = lines.iter().filter(|l| !l.ends_with("\tshell")).map(String::as_str).collect();
        // rm05's cards come together, in their list's order; a carried card and a follower name the
        // card before them, and a held card is not played, nor the card that carries on it
        assert_eq!(queue, ["l/one\t-\treload", "l/kept\tl/one\tcarry", "l/two\tl/kept\treset", "l/tail\tl/two\tsame", "l/far\t-\treload"]);
    }

    #[test]
    fn order_prints_shell_cards_last_as_shell() {
        let lists = vec![List::parse(ORDERED).unwrap()];
        let lines = order_lines(&lists);
        assert_eq!(lines.last().map(String::as_str), Some("l/menu\t-\tshell"), "{lines:?}");
        assert_eq!(lines.iter().filter(|l| l.ends_with("\tshell")).count(), 1, "a held shell card is not checked: {lines:?}");
        assert!(!lines[..lines.len() - 1].iter().any(|l| l.ends_with("\tshell")), "shell cards come after the queue: {lines:?}");
    }

    #[test]
    fn a_check_is_held_only_by_the_lint_of_the_cards_it_plays() {
        let other = "id = \"other\"\nfeature = \"O\"\n[[test]]\nid = \"far\"\nrev = 1\ntitle = \"Far\"\ncheck = [\"c\"]\nlevel = \"nowhere\"\nsteps = [\"wait 1\"]\n";
        let lists = vec![List::parse(ORDERED).unwrap(), List::parse(other).unwrap()];
        let known = |level: &str| level != "nowhere";
        let card = |l: &str, t: &str| (l.to_string(), t.to_string());
        // Another list's bad card does not stop a check of this one
        assert!(check_lint(&lists, &[card("l", "one")], &known).is_empty());
        let lines = check_lint(&lists, &[card("l", "one"), card("other", "far")], &known);
        assert!(!lines.is_empty() && lines.iter().all(|l| l.starts_with("other.far: ")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("the level nowhere is not in the data")), "{lines:?}");
        // A problem of the whole list is the card's too
        let bare = "id = \"Bad List\"\nfeature = \"B\"\n[[test]]\nid = \"t\"\nrev = 1\ntitle = \"A bare card\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nfree_play = true\n";
        let lists = vec![List::parse(bare).unwrap()];
        let lines = check_lint(&lists, &[card("Bad List", "t")], &known);
        assert!(!lines.is_empty() && lines.iter().all(|l| l.starts_with("Bad List.: ")), "{lines:?}");
    }

    #[test]
    fn a_setup_fault_is_held_not_failed() {
        assert_eq!(check_exit(true, None), 0);
        assert_eq!(check_exit(false, None), 1);
        assert_eq!(check_exit(true, Some("card setup: member 5 is not on the team")), 3);
        assert_eq!(check_exit(false, Some("skipped by the control file")), 3);
    }
}

#[cfg(test)]
mod drop_tests {
    use super::drop_terrorists;
    use rogue_reborn::mission::Alertness;
    use rogue_reborn::sim::characters::Npc;
    use rogue_reborn::sim::terrorist::Mind;

    #[test]
    fn terrorists_none_takes_the_terrorists_a_carried_scene_has_and_keeps_the_rest() {
        let guard = || Npc { mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, rogue_reborn::sim::aim::MP5K, 30, 3)), ..Npc::default() };
        let hostage = |x: f32| Npc { pos: [x, 0.0, 0.0], ..Npc::default() };
        let mut npcs = vec![guard(), hostage(1.0), guard(), hostage(2.0)];
        let mut actors = vec![Some(10), Some(11), Some(12), None];
        drop_terrorists(&mut npcs, &mut actors);
        assert_eq!(npcs.iter().map(|n| n.pos[0]).collect::<Vec<_>>(), [1.0, 2.0]);
        assert_eq!(actors, [Some(11), None]);
    }
}

#[cfg(test)]
mod god_tests {
    use super::reset_god;

    #[test]
    fn a_scene_begins_with_the_games_own_god_mode_not_the_one_before_left() {
        let mut god = true;
        reset_god(&mut god, false, true);
        assert!(!god);
        reset_god(&mut god, true, true);
        assert!(god);
        // A card that does not test damage begins in god mode, whatever the game was started with
        reset_god(&mut god, false, false);
        assert!(god);
    }
}
