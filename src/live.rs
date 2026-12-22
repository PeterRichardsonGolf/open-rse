//! The game's state for whoever is watching from outside, and a way for them to ask it to do
//! something.
//!
//! While any game runs, `live.json` in `rogue-reborn/current/` of the data folder says what is
//! going on, about once a second: the level, the mission, the player, the squad's members and
//! orders, the terrorists, the frame rate and the last AI events, and when a test run is under
//! way, the test and where its expect lines stand. A reader never finds half a file: it is
//! written aside and renamed over. The file is removed when the game ends, so a `live.json` that
//! is there with a `pid` that is not running is a game that stopped badly.
//!
//! Beside it a `control` file takes commands, one a line: `mark`, `dump`, `quit`, and in a test
//! run `skip` and `redo`. The game reads it about once a second, takes the commands, and removes
//! it, so a command is written with `echo mark >> control`.

use std::path::{Path, PathBuf};

use crate::sim::squad::{Doing, Order, Squad, team as squad_team};
use crate::sim::{Input, Sim};
use crate::testrun::Phase;
use crate::testrun_expect::{Check, Facts, MemberFacts, TeamFacts, TeamFile};

/// Seconds between one write of `live.json` and the next, and between looks at `control`
pub const EVERY: f32 = 1.0;
/// The most AI events `live.json` carries
pub const EVENTS: usize = 12;
pub const STATE_FILE: &str = "live.json";
pub const CONTROL_FILE: &str = "control";

/// What a line of the control file asks for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// Take a mark: in a test run the same as the tester's note, otherwise a dump in a folder of its own
    Mark,
    /// The F2 dump
    Dump,
    /// End the game
    Quit,
    /// In a test run, skip the card as the tester's skip key does (during setup too)
    Skip,
    /// In a test run, stage the scene again as the tester's redo key does (during setup too)
    Redo,
}

impl Control {
    pub fn parse(line: &str) -> Option<Control> {
        match line.trim().to_ascii_lowercase().as_str() {
            "mark" => Some(Control::Mark),
            "dump" => Some(Control::Dump),
            "skip" => Some(Control::Skip),
            "redo" => Some(Control::Redo),
            "quit" => Some(Control::Quit),
            _ => None,
        }
    }
}

/// The commands in the text of a control file, and the lines that were not commands
pub fn parse_control(text: &str) -> (Vec<Control>, Vec<String>) {
    let (mut ok, mut bad) = (Vec::new(), Vec::new());
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match Control::parse(line) {
            Some(c) => ok.push(c),
            None => bad.push(line.to_string()),
        }
    }
    (ok, bad)
}

/// Where `live.json` and `control` are kept
pub fn dir_for(data: &Path) -> PathBuf {
    data.join("current")
}

/// Writes `live.json` and reads `control`, each once in `EVERY` seconds
#[derive(Debug)]
pub struct Live {
    dir: PathBuf,
    next: f32,
}

impl Live {
    pub fn new(dir: PathBuf) -> Live {
        Live { dir, next: 0.0 }
    }

    /// Whether it is time for the next write and look at `control`, at `now` seconds
    pub fn due(&mut self, now: f32) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + EVERY;
        true
    }

    /// Replaces `live.json`
    pub fn write(&self, json: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let aside = self.dir.join(format!("{STATE_FILE}.tmp"));
        std::fs::write(&aside, json)?;
        std::fs::rename(&aside, self.dir.join(STATE_FILE))
    }

    /// The commands waiting in `control`, which is removed; lines that are not commands are said
    /// on stderr
    pub fn take_control(&self) -> Vec<Control> {
        let path = self.dir.join(CONTROL_FILE);
        let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
        let _ = std::fs::remove_file(&path);
        let (ok, bad) = parse_control(&text);
        for line in bad {
            eprintln!("control: {line:?} is not a command (mark, dump, quit, skip, redo)");
        }
        ok
    }

    /// Removes `live.json`: the game is over
    pub fn end(&self) {
        let _ = std::fs::remove_file(self.dir.join(STATE_FILE));
    }
}

/// Where the test under way stands
#[derive(Clone, Debug, Default)]
pub struct TestInfo {
    pub list: String,
    pub test: String,
    pub rev: u32,
    pub seed: u64,
    pub phase: &'static str,
    /// Seconds into the scene, if its steps have begun
    pub t: Option<f32>,
    pub checks: Vec<(String, Check)>,
    pub perf: String,
}

/// What the state is made from
pub struct Snapshot<'a> {
    pub level: &'a str,
    pub mission: Option<&'a str>,
    pub difficulty: &'a str,
    pub sim: &'a Sim,
    pub squad: Option<&'a Squad>,
    pub me: usize,
    pub fps: f32,
    /// The last AI events, each a line of JSON as the events file has them
    pub events: Vec<String>,
    pub test: Option<TestInfo>,
    /// The roster as JSON, when the caller has made it already this tick (else it is made here)
    pub roster: Option<String>,
}

fn text(s: &str) -> String {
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

fn opt_text(s: Option<&str>) -> String {
    s.map_or_else(|| "null".to_string(), text)
}

fn v3(p: [f32; 3]) -> String {
    format!("[{:.1},{:.1},{:.1}]", p[0], p[1], p[2])
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The squad's order by the name an expect line and the state use
pub fn order_name(order: Order) -> &'static str {
    match order {
        Order::Follow => "follow",
        Order::Hold => "hold",
        Order::Go { .. } => "go",
        Order::Stack { .. } => "stack",
    }
}

/// How the team's living members stand to the player, for the expect lines
pub fn member_facts(sim: &Sim, squad: &Squad, me: usize) -> Vec<MemberFacts> {
    let feet = sim.players[me].player.pos;
    squad.members().iter().filter(|m| m.doing != Doing::Down && sim.players[m.slot].respawn_at.is_none()).map(|m| {
        let p = &sim.players[m.slot];
        MemberFacts { dist: dist(p.player.pos, feet), speed: p.moved_speed, crouched: p.player.crouched, pos: p.player.pos }
    }).collect()
}

/// How many of the level's armed terrorists are down, those that have given up among them
pub fn terrorists_down(sim: &Sim) -> usize {
    sim.npcs.iter().filter(|n| n.mind.is_some() && (n.health.is_dead() || n.surrendered())).count()
}

/// How far the nearest armed terrorist still up stands from `feet`, in metres (a straight line
/// between their feet); one that has given up counts as down
pub fn nearest_terrorist(sim: &Sim, feet: [f32; 3]) -> Option<f32> {
    sim.npcs.iter().filter(|n| n.mind.is_some() && !n.health.is_dead() && !n.surrendered()).map(|n| {
        let d = [n.pos[0] - feet[0], n.pos[1] - feet[1], n.pos[2] - feet[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() / 100.0
    }).reduce(f32::min)
}

/// How the mission's plan started each team (`Squad::start_file`), with where each operative
/// stood and looked as the game's first tick began (none before it): a team moves off at once
pub fn start_files(squad: &Squad) -> Vec<TeamFile> {
    squad.teams().filter_map(|t| {
        let file = t.start_file.as_ref()?;
        let members = file.places.iter().filter_map(|&(slot, place)| {
            let &(_, feet, yaw) = file.seen.iter().find(|s| s.0 == slot)?;
            Some((place, feet, yaw))
        }).collect();
        Some(TeamFile { number: t.team.number, at: file.at, heading: file.heading, members })
    }).collect()
}

/// The facts of the scene at this moment, but for the AI events' counts and the time, which the
/// caller has
pub fn facts_of(sim: &Sim, squad: Option<&Squad>, me: usize) -> Facts {
    let p = &sim.players[me];
    Facts {
        t: 0.0,
        members: squad.map(|s| member_facts(sim, s, me)).unwrap_or_default(),
        order: squad.map_or("follow", |s| order_name(s.order())).to_string(),
        terrorists_down: terrorists_down(sim),
        mission: sim.mission_status().map_or("", |m| match m.outcome {
            crate::objectives::Outcome::Going => "going",
            crate::objectives::Outcome::Complete => "complete",
            crate::objectives::Outcome::Failed(_) => "failed",
        }).to_string(),
        hostages_out: sim.mission_status().map_or(0, |m| m.hostages_out as usize),
        grenades_thrown: sim.tally.grenades as usize,
        panes_broken: sim.broken_at.iter().filter(|b| b.is_some()).count(),
        terrorists_aware: sim.npcs.iter().filter(|n| !n.health.is_dead() && n.mind.as_ref().is_some_and(|m| m.awareness >= 1)).count(),
        smoke_clouds: sim.smoke.len(),
        action_bar: sim.action_bar(me).map(|b| (b.id.number(), b.fill)),
        terrorists_left: sim.mission_status().map_or(0, |m| m.terrorists_left as usize),
        nearest_terrorist: nearest_terrorist(sim, p.player.pos),
        hostages_total: sim.mission_status().map_or(0, |m| m.hostages_total as usize),
        caption: if sim.time < p.message.1 { p.message.0.clone() } else { String::new() },
        hand: if sim.gadgets.in_hand(me) { "gadget".to_string() } else if p.equipped_grenade { "grenade".to_string() } else { format!("gun{}", p.arms.current + 1) },
        search: squad.map(|s| s.teams().map(|t| (t.team.number, t.search_state())).collect()).unwrap_or_default(),
        sectors_swept: squad.and_then(|s| s.sectors_swept()).unwrap_or(0),
        search_shared: squad.map_or(0, |s| s.search_shared()),
        doors: sim.doors.iter().zip(&sim.door_states).enumerate().map(|(i, (d, s))| (d.name.to_ascii_lowercase(), s.open, sim.gadgets.locked.contains(&i))).collect(),
        teams: squad.map(|s| s.team_lines(sim, me).into_iter().map(|l| TeamFacts { number: l.number, action: l.action.to_ascii_lowercase(), step: l.step }).collect()).unwrap_or_default(),
        files: squad.map(start_files).unwrap_or_default(),
        ..Facts::default()
    }
}

impl Snapshot<'_> {
    /// `live.json`: one JSON object. `updated` is the time it is written, as `yyyymmdd-hhmmss`.
    pub fn to_json(&self, updated: &str, pid: u32, running: bool) -> String {
        let sim = self.sim;
        let p = &sim.players[self.me];
        let feet = p.player.pos;
        let caption = (sim.time < p.message.1).then_some(p.message.0.as_str());
        let mut out = format!("{{\"schema\":1,\"build\":{},\"pid\":{pid},\"updated\":{},\"running\":{running},\"level\":{},\"mission\":{},\"difficulty\":{},\"time\":{:.2},\"fps\":{:.1}",
            text(option_env!("GIT_HASH").unwrap_or("unknown")), text(updated), text(self.level), opt_text(self.mission), text(self.difficulty), sim.time, self.fps);
        let (yaw, pitch) = Input { yaw: p.look.0, pitch: p.look.1, ..Input::default() }.look();
        out.push_str(&format!(",\"player\":{{\"slot\":{},\"pos\":{},\"yaw\":{:.1},\"pitch\":{:.1},\"hp\":{:.0},\"crouched\":{},\"alive\":{},\"caption\":{}}}",
            self.me, v3(feet), yaw, pitch, p.hp, p.player.crouched, p.respawn_at.is_none(), opt_text(caption)));
        match self.squad {
            Some(squad) => {
                let members: Vec<String> = squad.members().iter().map(|m| {
                    let q = &sim.players[m.slot];
                    format!("{{\"slot\":{},\"pos\":{},\"dist\":{:.0},\"doing\":{},\"hp\":{:.0},\"crouched\":{},\"speed\":{:.0}}}",
                        m.slot, v3(q.player.pos), dist(q.player.pos, feet), text(&format!("{:?}", m.doing)), q.hp, q.player.crouched, q.moved_speed)
                }).collect();
                out.push_str(&format!(",\"squad\":{{\"order\":{},\"members\":[{}]}}", text(order_name(squad.order())), members.join(",")));
            }
            None => out.push_str(",\"squad\":null"),
        }
        // Each team of the mission: what it is doing now (the step under way), its rules, who is up, and where
        let teams: Vec<String> = self.squad.map(|s| s.team_lines(sim, self.me)).unwrap_or_default().iter().map(|t| {
            format!("{{\"team\":{},\"colour\":{},\"player\":{},\"step\":{},\"action\":{},\"mode\":{},\"speed\":{},\"up\":{},\"total\":{},\"left\":{},\"at\":{}}}",
                t.number, text(squad_team::colour(t.number)), t.player, text(&t.step), text(&t.action), text(squad_team::mode_name(t.mode)), text(squad_team::speed_name(t.speed)),
                t.up, t.total, t.left, t.at.map_or("null".to_string(), v3))
        }).collect();
        out.push_str(&format!(",\"teams\":[{}]", teams.join(",")));
        let terrorists: Vec<String> = sim.npcs.iter().enumerate().filter_map(|(i, n)| {
            let mind = n.mind.as_ref()?;
            let at = [n.pos[0], n.floor, n.pos[2]];
            Some(format!("{{\"id\":{i},\"pos\":{},\"dist\":{:.0},\"alertness\":{},\"dead\":{}}}", v3(at), dist(at, feet), text(&format!("{:?}", mind.alertness)), n.health.is_dead()))
        }).collect();
        out.push_str(&format!(",\"terrorists\":[{}],\"hostages\":{}", terrorists.join(","), sim.npcs.iter().filter(|n| n.mind.is_none()).count()));
        let roster = self.roster.clone().unwrap_or_else(|| crate::roster::array_json(&crate::roster::rows(sim, self.squad, self.me)));
        out.push_str(&format!(",\"roster\":{roster}"));
        out.push_str(&format!(",\"events\":[{}]", self.events.join(",")));
        match &self.test {
            Some(t) => {
                let checks: Vec<String> = t.checks.iter().map(|(l, c)| format!("{{\"line\":{},\"state\":{}}}", text(l), text(c.name()))).collect();
                out.push_str(&format!(",\"test\":{{\"list\":{},\"test\":{},\"rev\":{},\"seed\":{},\"phase\":{},\"t\":{},\"checks\":[{}],\"perf\":{}}}",
                    text(&t.list), text(&t.test), t.rev, t.seed, text(t.phase), t.t.map_or("null".to_string(), |t| format!("{t:.2}")), checks.join(","), text(&t.perf)));
            }
            None => out.push_str(",\"test\":null"),
        }
        out.push('}');
        out
    }
}

/// What the run's phase is called in the state
pub fn phase_name(phase: &Phase) -> &'static str {
    match phase {
        Phase::SettingUp => "setting_up",
        Phase::Showing => "showing",
        Phase::Note(_) => "note",
        Phase::Picker(_) => "picker",
        Phase::Error { .. } => "error",
        Phase::Summary => "summary",
        Phase::Over => "over",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::characters::Npc;
    use crate::sim::terrorist::Mind;

    #[test]
    fn the_control_file_gives_commands_and_names_what_it_does_not_know() {
        let (ok, bad) = parse_control("mark\n  DUMP \n\nquit\nfly\n");
        assert_eq!(ok, [Control::Mark, Control::Dump, Control::Quit]);
        assert_eq!(Control::parse("skip"), Some(Control::Skip));
        assert_eq!(Control::parse("redo"), Some(Control::Redo));
        assert_eq!(bad, ["fly"]);
    }

    #[test]
    fn it_writes_whole_and_reads_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut live = Live::new(dir.path().join("current"));
        assert!(live.due(0.0) && !live.due(0.5) && live.due(1.0) && !live.due(1.5));
        assert!(live.take_control().is_empty());
        live.write("{\"a\":1}").unwrap();
        live.write("{\"a\":2}").unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("current").join(STATE_FILE)).unwrap(), "{\"a\":2}");
        assert!(!dir.path().join("current").join("live.json.tmp").exists());
        std::fs::write(dir.path().join("current").join(CONTROL_FILE), "mark\nquit\n").unwrap();
        assert_eq!(live.take_control(), [Control::Mark, Control::Quit]);
        assert!(live.take_control().is_empty(), "the file is taken");
        live.end();
        assert!(!dir.path().join("current").join(STATE_FILE).exists());
    }

    /// A check that a string is a JSON object with balanced strings, braces and brackets
    fn balanced(json: &str) -> bool {
        let (mut depth, mut quoted, mut escaped) = (0i32, false, false);
        for c in json.chars() {
            match c {
                _ if escaped => escaped = false,
                '\\' if quoted => escaped = true,
                '"' => quoted = !quoted,
                '{' | '[' if !quoted => depth += 1,
                '}' | ']' if !quoted => depth -= 1,
                _ => {}
            }
            if depth < 0 {
                return false;
            }
        }
        depth == 0 && !quoted && json.starts_with('{') && json.ends_with('}')
    }

    #[test]
    fn the_state_names_the_level_the_player_the_terrorists_and_the_test() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let me = sim.add_player([100.0, 0.0, 200.0]).unwrap();
        sim.npcs.push(Npc { mind: Some(Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3)), pos: [10.0, 5.0, 20.0], floor: 5.0, ..Npc::default() });
        sim.npcs.push(Npc::default());
        sim.players[me].message = ("Team \"holds\"".to_string(), 99.0);
        let snap = Snapshot {
            level: "rm05", mission: Some("RM05Med.mdf"), difficulty: "medium", sim: &sim, squad: None, me, fps: 61.234,
            events: vec!["{\"t\":1.00,\"event\":\"order\"}".to_string()],
            roster: None, test: Some(TestInfo { list: "ai-teammates".into(), test: "hold".into(), rev: 2, seed: 77, phase: "showing", t: Some(3.5), checks: vec![("no_stuck".into(), Check::Pass), ("order hold".into(), Check::Pending)], perf: "median 8.0ms".into() }),
        };
        let json = snap.to_json("20261206-010203", 4242, true);
        assert!(balanced(&json), "{json}");
        for want in ["\"schema\":1", "\"build\":\"", "\"pid\":4242", "\"level\":\"rm05\"", "\"mission\":\"RM05Med.mdf\"", "\"fps\":61.2", "\"squad\":null", "\"hostages\":1",
            "\"caption\":\"Team \\\"holds\\\"\"", "\"alertness\":\"Alert\"", "\"dead\":false", "\"events\":[{\"t\":1.00,\"event\":\"order\"}]", "\"seed\":77",
            "{\"line\":\"no_stuck\",\"state\":\"pass\"}", "{\"line\":\"order hold\",\"state\":\"pending\"}", "\"t\":3.50"] {
            assert!(json.contains(want), "{want} is not in {json}");
        }
        let none = Snapshot { test: None, mission: None, events: vec![], ..snap };
        let json = none.to_json("x", 1, false);
        assert!(balanced(&json) && json.contains("\"test\":null") && json.contains("\"mission\":null") && json.contains("\"running\":false") && json.contains("\"events\":[]"), "{json}");
    }

    #[test]
    fn the_facts_are_read_from_the_sim() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let me = sim.add_player([0.0, 0.0, 0.0]).unwrap();
        sim.npcs.push(Npc { mind: Some(Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3)), ..Npc::default() });
        let f = facts_of(&sim, None, me);
        assert_eq!((f.order.as_str(), f.terrorists_down, f.members.len(), f.caption.as_str()), ("follow", 0, 0, ""));
        sim.players[me].message = ("Moving out".to_string(), sim.time + 2.0);
        assert_eq!(facts_of(&sim, None, me).caption, "Moving out");
        sim.time += 3.0;
        assert_eq!(facts_of(&sim, None, me).caption, "");
        assert_eq!(phase_name(&Phase::Showing), "showing");
    }
}
