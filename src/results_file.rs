//! The results of a mission played alone, kept in a file for the launcher: `results.json` in the
//! run's session folder, and `last-results.json` in rr's data folder naming it. rr writes them when
//! its own results open at the mission's end (won, lost or aborted), from the numbers those results
//! show, so the launcher's page and rr's never disagree. Each file is written whole: a temporary
//! file first, then renamed over the old one, so a reader never meets half a file.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The file's layout version
pub const SCHEMA: u32 = 1;
/// The run's results, in its session folder
pub const FILE: &str = "results.json";
/// In rr's data folder: names the last run's results file
pub const LAST: &str = "last-results.json";

/// How the mission ended
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    Complete,
    #[default]
    Failed,
    Aborted,
}

/// An objective's kind: one of the mission's objectives, or an additional goal
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GoalKind {
    #[default]
    Primary,
    Additional,
}

/// Where an objective stands as the results show it
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GoalState {
    Met,
    Failed,
    #[default]
    Open,
}

/// Who drives a man as the mission ends
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiEnd {
    Player,
    #[default]
    Squad,
}

/// A man's state as the results tell it
pub use crate::shell::debrief::Health;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Goal {
    /// The string table's id of what it says
    pub key: String,
    pub kind: GoalKind,
    pub state: GoalState,
    /// A goal that failed: the string table's id of its failure's words, when it has them
    pub reason: Option<String>,
    /// Failed only because the mission ended with it still open
    pub by_end: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Terrorists {
    pub total: u32,
    /// Dead or given up
    pub down: u32,
    /// Those among the down who gave up and live
    pub surrendered: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hostages {
    pub total: u32,
    pub out: u32,
    pub dead: u32,
}

/// The wins file's count for the mission at the difficulty played, before and after this run
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Medal {
    pub difficulty: String,
    pub wins_before: u32,
    pub wins_after: u32,
}

/// The campaign the mission was played in, and the mission CONTINUE goes on to (none after a loss,
/// a practice or the campaign's last mission)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Campaign {
    pub pack: String,
    pub folder: String,
    pub next_mission: Option<String>,
    /// The mission played is the campaign's last (so a win goes to the credits); false when the list was not read
    pub last: bool,
    /// The campaign mission played (none in a practice)
    pub mission: Option<String>,
    /// rr's own CONTINUE saved the next mission
    pub continued: bool,
}

/// One man of the results, a row for every man whoever drove him
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Man {
    /// His player slot (written `p<slot>`, as the events file names him)
    pub slot: usize,
    /// His actor file, when found
    pub actor: Option<String>,
    pub name: String,
    /// The plan's team number (0 blue, 1 red, 2 green, 3 gold)
    pub team: u32,
    /// His row's place on his team as the results list it, from 1
    pub place: u32,
    pub ai_end: AiEnd,
    /// The player drove him at some time in the mission
    pub was_player: bool,
    pub kills: u32,
    /// Rounds fired, and those that struck someone living
    pub shots: u32,
    pub hits: u32,
    /// Rounds that struck him while he was up (the results' Rounds Taken)
    pub taken: u32,
    pub wounds: u32,
    pub leg_wounds: u32,
    pub health: Health,
    pub hp: f32,
    pub fatigued: bool,
    /// His face's picture (the team window's `_el` picture), when his files were found
    pub face: Option<String>,
}

impl Man {
    /// Hits as a percentage of rounds fired, rounded down; 0 for a man who fired none, as the
    /// results' row shows him
    pub fn hit_percent(&self) -> u32 {
        (self.hits as u64 * 100).checked_div(self.shots as u64).unwrap_or(0).min(100) as u32
    }

    /// His hits over his rounds fired times 100, unrounded, as the record keeps it
    pub fn hit_ratio(&self) -> f32 {
        hit_ratio(self.hits, self.shots)
    }

    /// The man in `slot` as the sim has him now: his slot, kills, rounds fired and hits, wounds and
    /// health points, who drives him (`me`: the slot the player has, `watching`: nobody's is the
    /// player's), and whether the player drove him (`played`: the slots the player has had)
    pub fn of_sim(sim: &crate::sim::Sim, slot: usize, me: usize, watching: bool, played: &[usize]) -> Man {
        let st = sim.stats_of(slot);
        let (wounds, leg_wounds) = sim.wound_tally_of(slot);
        Man {
            slot,
            ai_end: if slot == me && !watching { AiEnd::Player } else { AiEnd::Squad },
            was_player: played.contains(&slot),
            kills: st.kills,
            shots: st.fired,
            hits: st.hits,
            taken: st.taken,
            wounds,
            leg_wounds,
            hp: sim.players.get(slot).map_or(0.0, |p| p.hp),
            ..Man::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    /// The mission file's name
    pub mission: String,
    /// The level's name
    pub level: String,
    /// The custom mission type's string key (`CMW_TERRORIST_HUNT`), when known
    pub kind: Option<String>,
    /// easy, medium or hard
    pub difficulty: String,
    /// The plan file the game started from
    pub plan: Option<String>,
    /// The launcher's plan file, when the launcher gave one
    pub squad_plan: Option<String>,
    pub outcome: Outcome,
    /// The string table's id of what the failure that ended the mission says
    pub failure: Option<String>,
    pub seconds: u32,
    pub terrorists: Terrorists,
    pub hostages: Hostages,
    pub goals: Vec<Goal>,
    pub medal: Option<Medal>,
    pub men: Vec<Man>,
    /// The recording made of the run
    pub recording: Option<String>,
    /// Started in watch mode
    pub watch: bool,
    pub campaign: Option<Campaign>,
    /// The extra stats and the timeline (par+: results_stats); left out of the file without the setting
    pub extra: Option<Extra>,
}

/// One man's extra stats, in the order of `Results::men`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManExtra {
    /// The hits he landed, by the part struck: head, chest, stomach, legs
    pub parts: [u32; 4],
    /// He fired the mission's first operative shot
    pub first_contact: bool,
    /// Seconds from the mission's start to his first shot
    pub contact_s: Option<f32>,
    /// Seconds he was up
    pub alive_s: f32,
    pub flashbangs: u32,
    /// The men his flashbangs stunned
    pub stunned: u32,
    pub charges: u32,
    /// The doors his breaching charges blew open
    pub doors: u32,
}

/// Hits over rounds fired times 100, unrounded (0 for none fired; such a man is left out of the team's mean)
pub fn hit_ratio(hits: u32, fired: u32) -> f32 {
    if fired == 0 { 0.0 } else { hits as f32 * 100.0 / fired as f32 }
}

/// The TOTAL TEAM STATS hit percentage from each man's own (his hit ratio, his rounds fired)
pub fn team_hit_percent(men: impl IntoIterator<Item = (f32, u32)>) -> u32 {
    let fired: Vec<f32> = men.into_iter().filter(|(_, n)| *n > 0).map(|(r, _)| r).collect();
    if fired.is_empty() {
        return 0;
    }
    (fired.iter().sum::<f32>() / fired.len() as f32) as u32
}

/// What a timeline event is
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EventKind {
    #[default]
    Kill,
    Wound,
    Objective,
    Death,
}

/// A moment of the mission: seconds from its start, what, the man's slot, and what it concerns
/// (an events-file id, a body part, or an objective's string id with `met` or `failed`)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub t: f32,
    pub kind: EventKind,
    pub who: Option<usize>,
    pub what: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    pub men: Vec<ManExtra>,
    pub timeline: Vec<Event>,
}

fn kind_word(k: EventKind) -> &'static str {
    match k {
        EventKind::Kill => "kill",
        EventKind::Wound => "wound",
        EventKind::Objective => "objective",
        EventKind::Death => "death",
    }
}

fn opt_num(n: Option<f32>) -> String {
    n.map_or_else(|| "null".to_string(), |n| n.to_string())
}

impl Extra {
    /// The extra stats of the men in `slots` (the results' rows) and the timeline, from the sim's tally:
    /// times in seconds from the mission's start
    pub fn of_sim(sim: &crate::sim::Sim, slots: &[usize], goals: &[Goal]) -> Extra {
        use crate::sim::tally::Happening;
        let tally = sim.extra_stats();
        let start = sim.opened.unwrap_or(0.0);
        let men = slots.iter().map(|&slot| {
            let m = tally.of(slot);
            ManExtra {
                parts: m.parts,
                first_contact: m.first_contact,
                contact_s: m.contact_at.map(|t| (t - start).max(0.0)),
                alive_s: sim.alive_seconds(slot),
                flashbangs: m.flashbangs,
                stunned: m.stunned,
                charges: m.charges,
                doors: m.doors,
            }
        }).collect();
        let timeline = tally.in_order().into_iter().map(|m| Event {
            t: (m.t - start).max(0.0),
            kind: match m.kind {
                Happening::Kill => EventKind::Kill,
                Happening::Wound => EventKind::Wound,
                Happening::Objective => EventKind::Objective,
                Happening::Death => EventKind::Death,
            },
            who: m.who,
            what: m.what,
        }).collect::<Vec<_>>();
        // The goals the results show failed are failed on the timeline by the mission's end, as the
        // results have them (an aborted mission's included)
        let end = (sim.time - start).max(0.0);
        let mut timeline = timeline;
        for g in goals.iter().filter(|g| g.state == GoalState::Failed) {
            let what = format!("{} failed", g.key);
            if !timeline.iter().any(|e| e.kind == EventKind::Objective && e.what == what) {
                timeline.push(Event { t: end, kind: EventKind::Objective, who: None, what });
            }
        }
        Extra { men, timeline }
    }

    fn to_json(&self) -> String {
        let men: Vec<String> = self.men.iter().map(|m| format!(
            "{{\"parts\":{{\"head\":{},\"chest\":{},\"stomach\":{},\"legs\":{}}},\"first_contact\":{},\"contact_s\":{},\"alive_s\":{},\"flashbangs\":{},\"stunned\":{},\"charges\":{},\"doors\":{}}}",
            m.parts[0], m.parts[1], m.parts[2], m.parts[3], m.first_contact, opt_num(m.contact_s), m.alive_s, m.flashbangs, m.stunned, m.charges, m.doors)).collect();
        let timeline: Vec<String> = self.timeline.iter().map(|e| format!("{{\"t\":{},\"kind\":\"{}\",\"who\":{},\"what\":{}}}",
            e.t, kind_word(e.kind), e.who.map_or_else(|| "null".to_string(), |w| format!("\"p{w}\"")), text(&e.what))).collect();
        format!("{{\"men\":[{}],\"timeline\":[{}]}}", men.join(","), timeline.join(","))
    }

    fn from_value(v: &json::Value) -> Option<Extra> {
        let n = |o: &json::Value, k: &str| -> Option<u32> { o.get(k)?.num().and_then(count) };
        let men = v.get("men")?.arr()?.iter().map(|m| {
            let p = m.get("parts")?;
            Some(ManExtra {
                parts: [n(p, "head")?, n(p, "chest")?, n(p, "stomach")?, n(p, "legs")?],
                first_contact: m.get("first_contact")?.bool()?,
                contact_s: match m.get("contact_s")? {
                    json::Value::Null => None,
                    c => Some(c.num()? as f32),
                },
                alive_s: m.get("alive_s")?.num()? as f32,
                flashbangs: n(m, "flashbangs")?,
                stunned: n(m, "stunned")?,
                charges: n(m, "charges")?,
                doors: n(m, "doors")?,
            })
        }).collect::<Option<Vec<_>>>()?;
        let timeline = v.get("timeline")?.arr()?.iter().map(|e| Some(Event {
            t: e.get("t")?.num()? as f32,
            kind: word_of(&[EventKind::Kill, EventKind::Wound, EventKind::Objective, EventKind::Death], e.get("kind")?.str()?, kind_word)?,
            who: match e.get("who")? {
                json::Value::Null => None,
                w => Some(w.str()?.strip_prefix('p')?.parse().ok()?),
            },
            what: e.get("what")?.str()?.to_string(),
        })).collect::<Option<Vec<_>>>()?;
        Some(Extra { men, timeline })
    }
}

impl Outcome {
    fn word(self) -> &'static str {
        match self {
            Outcome::Complete => "complete",
            Outcome::Failed => "failed",
            Outcome::Aborted => "aborted",
        }
    }
}

fn goal_kind_word(k: GoalKind) -> &'static str {
    match k {
        GoalKind::Primary => "primary",
        GoalKind::Additional => "additional",
    }
}

fn goal_state_word(s: GoalState) -> &'static str {
    match s {
        GoalState::Met => "met",
        GoalState::Failed => "failed",
        GoalState::Open => "open",
    }
}

fn ai_end_word(a: AiEnd) -> &'static str {
    match a {
        AiEnd::Player => "player",
        AiEnd::Squad => "squad",
    }
}

fn health_word(h: Health) -> &'static str {
    match h {
        Health::Whole => "whole",
        Health::Wounded => "wounded",
        Health::Incapacitated => "incapacitated",
        Health::Dead => "dead",
    }
}

/// A word read back as the value it was written for
fn word_of<T: Copy>(all: &[T], word: &str, name: fn(T) -> &'static str) -> Option<T> {
    all.iter().copied().find(|v| name(*v) == word)
}

fn text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn opt_text(s: &Option<String>) -> String {
    s.as_deref().map_or_else(|| "null".to_string(), text)
}

impl Results {
    /// The file's text: one JSON object
    pub fn to_json(&self) -> String {
        let goals: Vec<String> = self.goals.iter().map(|g| format!("{{\"key\":{},\"kind\":\"{}\",\"state\":\"{}\",\"reason\":{},\"by_end\":{}}}", text(&g.key), goal_kind_word(g.kind), goal_state_word(g.state), opt_text(&g.reason), g.by_end)).collect();
        let men: Vec<String> = self.men.iter().map(|m| format!(
            "{{\"id\":\"p{}\",\"actor\":{},\"name\":{},\"team\":{},\"place\":{},\"ai_end\":\"{}\",\"was_player\":{},\"kills\":{},\"shots\":{},\"hits\":{},\"taken\":{},\"wounds\":{},\"leg_wounds\":{},\"health\":\"{}\",\"hp\":{},\"fatigued\":{},\"face\":{}}}",
            m.slot, opt_text(&m.actor), text(&m.name), m.team, m.place, ai_end_word(m.ai_end), m.was_player, m.kills, m.shots, m.hits, m.taken, m.wounds, m.leg_wounds, health_word(m.health), m.hp, m.fatigued, opt_text(&m.face))).collect();
        let medal = self.medal.as_ref().map_or_else(|| "null".to_string(), |m| format!("{{\"difficulty\":{},\"wins_before\":{},\"wins_after\":{}}}", text(&m.difficulty), m.wins_before, m.wins_after));
        let campaign = self.campaign.as_ref().map_or_else(|| "null".to_string(), |c| format!("{{\"pack\":{},\"folder\":{},\"mission\":{},\"next_mission\":{},\"last_mission\":{},\"continued\":{}}}", text(&c.pack), text(&c.folder), opt_text(&c.mission), opt_text(&c.next_mission), c.last, c.continued));
        format!(
            "{{\"schema\":{SCHEMA},\"mission\":{},\"level\":{},\"type\":{},\"difficulty\":{},\"plan\":{},\"squad_plan\":{},\"outcome\":\"{}\",\"failure\":{},\"seconds\":{},\"terrorists\":{{\"total\":{},\"down\":{},\"surrendered\":{}}},\"hostages\":{{\"total\":{},\"out\":{},\"dead\":{}}},\"goals\":[{}],\"medal\":{},\"men\":[{}],\"recording\":{},\"watch\":{},\"campaign\":{}{}}}\n",
            text(&self.mission), text(&self.level), opt_text(&self.kind), text(&self.difficulty), opt_text(&self.plan), opt_text(&self.squad_plan), self.outcome.word(), opt_text(&self.failure),
            self.seconds, self.terrorists.total, self.terrorists.down, self.terrorists.surrendered, self.hostages.total, self.hostages.out, self.hostages.dead, goals.join(","), medal, men.join(","),
            opt_text(&self.recording), self.watch, campaign, self.extra.as_ref().map_or_else(String::new, |e| format!(",\"extra\":{}", e.to_json())))
    }

    /// The results a file's text holds; none when it is not whole or not this layout
    pub fn from_json(input: &str) -> Option<Results> {
        let v = json::parse(input)?;
        if v.get("schema")?.num()? != SCHEMA as f64 {
            return None;
        }
        let s = |o: &json::Value, k: &str| o.get(k).and_then(json::Value::str).map(str::to_string);
        let need = |o: &json::Value, k: &str| -> Option<String> { o.get(k)?.str().map(str::to_string) };
        let n = |o: &json::Value, k: &str| -> Option<u32> { o.get(k)?.num().and_then(count) };
        let goals = v.get("goals")?.arr()?.iter().map(|g| Some(Goal {
            key: need(g, "key")?,
            kind: word_of(&[GoalKind::Primary, GoalKind::Additional], g.get("kind")?.str()?, goal_kind_word)?,
            state: word_of(&[GoalState::Met, GoalState::Failed, GoalState::Open], g.get("state")?.str()?, goal_state_word)?,
            reason: s(g, "reason"),
            by_end: g.get("by_end").and_then(json::Value::bool).unwrap_or(false),
        })).collect::<Option<Vec<_>>>()?;
        let men = v.get("men")?.arr()?.iter().map(|m| Some(Man {
            slot: m.get("id")?.str()?.strip_prefix('p')?.parse().ok()?,
            actor: s(m, "actor"),
            name: need(m, "name")?,
            team: n(m, "team")?,
            place: n(m, "place")?,
            ai_end: word_of(&[AiEnd::Player, AiEnd::Squad], m.get("ai_end")?.str()?, ai_end_word)?,
            was_player: m.get("was_player")?.bool()?,
            kills: n(m, "kills")?,
            shots: n(m, "shots")?,
            hits: n(m, "hits")?,
            taken: n(m, "taken").unwrap_or(0),
            wounds: n(m, "wounds")?,
            leg_wounds: n(m, "leg_wounds")?,
            health: word_of(&[Health::Whole, Health::Wounded, Health::Incapacitated, Health::Dead], m.get("health")?.str()?, health_word)?,
            hp: m.get("hp")?.num()? as f32,
            fatigued: m.get("fatigued")?.bool()?,
            face: s(m, "face"),
        })).collect::<Option<Vec<_>>>()?;
        let medal = match v.get("medal")? {
            json::Value::Null => None,
            m => Some(Medal { difficulty: need(m, "difficulty")?, wins_before: n(m, "wins_before")?, wins_after: n(m, "wins_after")? }),
        };
        let campaign = match v.get("campaign")? {
            json::Value::Null => None,
            c => Some(Campaign { pack: need(c, "pack")?, folder: need(c, "folder")?, next_mission: s(c, "next_mission"), last: c.get("last_mission").and_then(json::Value::bool).unwrap_or(false), mission: s(c, "mission"), continued: c.get("continued").and_then(json::Value::bool).unwrap_or(false) }),
        };
        let t = v.get("terrorists")?;
        let h = v.get("hostages")?;
        Some(Results {
            mission: need(&v, "mission")?,
            level: need(&v, "level")?,
            kind: s(&v, "type"),
            difficulty: need(&v, "difficulty")?,
            plan: s(&v, "plan"),
            squad_plan: s(&v, "squad_plan"),
            outcome: word_of(&[Outcome::Complete, Outcome::Failed, Outcome::Aborted], v.get("outcome")?.str()?, Outcome::word)?,
            failure: s(&v, "failure"),
            seconds: n(&v, "seconds")?,
            terrorists: Terrorists { total: n(t, "total")?, down: n(t, "down")?, surrendered: n(t, "surrendered").unwrap_or(0) },
            hostages: Hostages { total: n(h, "total")?, out: n(h, "out")?, dead: n(h, "dead")? },
            goals,
            medal,
            men,
            recording: s(&v, "recording"),
            watch: v.get("watch")?.bool()?,
            campaign,
            extra: match v.get("extra") {
                None => None,
                Some(e) => Some(Extra::from_value(e)?),
            },
        })
    }
}

/// The environment variable the launcher gives rr its start's attempt in
pub const ATTEMPT_VAR: &str = "RR_RESULTS_ATTEMPT";
/// The most bytes of a results file or pointer read
pub const MOST_BYTES: u64 = 4 << 20;

/// The most characters of an attempt's word
const MOST_ATTEMPT: usize = 64;

/// An attempt's word as given, when it is one: letters, digits, '-' and '_', at most 64 of them
pub fn attempt_word(w: &str) -> Option<String> {
    (!w.is_empty() && w.len() <= MOST_ATTEMPT && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| w.to_string())
}

/// The attempt the launcher gave this rr, if any
pub fn attempt_from_env() -> Option<String> {
    std::env::var(ATTEMPT_VAR).ok().and_then(|w| attempt_word(&w))
}

/// The pointer file of `attempt` in `data_dir` (none: the one any run without an attempt writes)
pub fn pointer_file(data_dir: &Path, attempt: Option<&str>) -> PathBuf {
    match attempt.and_then(attempt_word) {
        Some(w) => data_dir.join(format!("last-results-{w}.json")),
        None => data_dir.join(LAST),
    }
}

/// A temporary file beside `path` that no other write uses: the process's id and a count of this process's writes
pub fn temp_beside(path: &Path) -> PathBuf {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let k = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{k}.tmp", std::process::id()));
    path.with_file_name(name)
}

/// Writes the results into `dir` and points `data_dir`'s pointer of `attempt` at them
pub fn write_for(dir: &Path, data_dir: &Path, r: &Results, attempt: Option<&str>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let file = std::path::absolute(dir.join(FILE))?;
    write_whole(&file, &r.to_json())?;
    std::fs::create_dir_all(data_dir)?;
    write_whole(&pointer_file(data_dir, attempt), &format!("{{\"schema\":{SCHEMA},\"results\":{}}}\n", text(&file.to_string_lossy())))
}

/// The results the pointer of `attempt` names, read whole. A start's own attempt is its own (its pointer is removed
/// when it starts), so its results are taken whatever the clocks say; the pointer any run writes (no attempt) counts
/// only when it and its results were written at `not_before` or later
pub fn read_last_for(data_dir: &Path, not_before: SystemTime, attempt: Option<&str>) -> Option<Results> {
    let own = attempt.and_then(attempt_word).is_some();
    let fresh = |p: &Path| own || std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t >= not_before);
    let pointer = pointer_file(data_dir, attempt);
    if !fresh(&pointer) {
        return None;
    }
    let file = pointer_target(&pointer)?;
    if !fresh(&file) {
        return None;
    }
    Results::from_json(&read_bounded(&file)?)
}

/// rr's own CONTINUE saved the next mission: the campaign results written in `dir` say so, and the pointer of
/// `attempt` names them again. Nothing to mark (no results, no campaign mission) is no error
pub fn mark_continued(dir: &Path, data_dir: &Path, attempt: Option<&str>) -> std::io::Result<()> {
    let file = dir.join(FILE);
    let Some(mut r) = read_bounded(&file).and_then(|t| Results::from_json(&t)) else { return Ok(()) };
    let Some(c) = r.campaign.as_mut().filter(|c| c.mission.is_some()) else { return Ok(()) };
    c.continued = true;
    write_for(dir, data_dir, &r, attempt)
}

/// A game of `attempt` starts, or its results were read: the pointer goes, so no results are read twice
pub fn forget(data_dir: &Path, attempt: Option<&str>) {
    if attempt.and_then(attempt_word).is_some() {
        let _ = std::fs::remove_file(pointer_file(data_dir, attempt));
    }
}

/// A file's text, when it is no longer than the most the reader takes
fn read_bounded(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(MOST_BYTES + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MOST_BYTES).then_some(text)
}

/// A count read back: a whole number of the counter's range, else nothing
fn count(x: f64) -> Option<u32> {
    (x.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&x)).then_some(x as u32)
}

/// Writes `body` to `path` whole: into a temporary file beside it, then renamed over it
fn write_whole(path: &Path, body: &str) -> std::io::Result<()> {
    let tmp = temp_beside(path);
    std::fs::write(&tmp, body).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Writes the results into `dir` (the run's session folder) and then points `data_dir`'s
/// `last-results.json` at them. The pointer changes only once the results file is whole.
pub fn write(dir: &Path, data_dir: &Path, r: &Results) -> std::io::Result<()> {
    write_for(dir, data_dir, r, None)
}

/// The results `last-results.json` in `data_dir` names, when it and they were written at
/// `not_before` or later and read whole
pub fn read_last(data_dir: &Path, not_before: SystemTime) -> Option<Results> {
    read_last_for(data_dir, not_before, None)
}

/// The file a pointer names
fn pointer_target(pointer: &Path) -> Option<PathBuf> {
    let v = json::parse(&read_bounded(pointer)?)?;
    if v.get("schema")?.num()? != SCHEMA as f64 {
        return None;
    }
    v.get("results")?.str().map(PathBuf::from)
}

/// Just enough JSON to read the files above back: objects, arrays, strings, numbers, true, false
/// and null. Anything else, or anything after the value, reads as nothing.
pub(crate) mod json {
    #[derive(Clone, Debug, PartialEq)]
    pub enum Value {
        Null,
        Bool(bool),
        Num(f64),
        Str(String),
        Arr(Vec<Value>),
        Obj(Vec<(String, Value)>),
    }

    impl Value {
        pub fn get(&self, key: &str) -> Option<&Value> {
            match self {
                Value::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }

        pub fn str(&self) -> Option<&str> {
            if let Value::Str(s) = self { Some(s) } else { None }
        }

        pub fn num(&self) -> Option<f64> {
            if let Value::Num(n) = self { Some(*n) } else { None }
        }

        pub fn bool(&self) -> Option<bool> {
            if let Value::Bool(b) = self { Some(*b) } else { None }
        }

        pub fn arr(&self) -> Option<&[Value]> {
            if let Value::Arr(a) = self { Some(a) } else { None }
        }
    }

    /// The deepest nesting of arrays and objects read (par+: launcher_results; the files rr writes go 4 deep)
    const MOST_DEPTH: usize = 32;

    pub fn parse(text: &str) -> Option<Value> {
        let mut p = Parser { s: text.as_bytes(), at: 0, depth: 0 };
        let v = p.value()?;
        p.space();
        (p.at == p.s.len()).then_some(v)
    }

    /// The raw text of each value of an array, as written; none when the text is no array
    pub fn items(text: &str) -> Option<Vec<&str>> {
        let mut p = Parser { s: text.as_bytes(), at: 0, depth: 0 };
        p.eat(b'[')?;
        let mut out = Vec::new();
        if p.eat(b']').is_some() {
            return Some(out);
        }
        loop {
            p.space();
            let from = p.at;
            p.value()?;
            out.push(&text[from..p.at]);
            if p.eat(b',').is_none() {
                p.eat(b']')?;
                return Some(out);
            }
        }
    }

    /// The raw text of each field of an object, as written; none when the text is no object
    pub fn fields(text: &str) -> Option<Vec<(String, &str)>> {
        let mut p = Parser { s: text.as_bytes(), at: 0, depth: 0 };
        p.eat(b'{')?;
        let mut out = Vec::new();
        if p.eat(b'}').is_some() {
            return Some(out);
        }
        loop {
            p.space();
            let key = p.string()?;
            p.eat(b':')?;
            p.space();
            let from = p.at;
            p.value()?;
            out.push((key, &text[from..p.at]));
            if p.eat(b',').is_none() {
                p.eat(b'}')?;
                return Some(out);
            }
        }
    }

    struct Parser<'a> {
        s: &'a [u8],
        at: usize,
        depth: usize,
    }

    impl Parser<'_> {
        fn space(&mut self) {
            while self.s.get(self.at).is_some_and(u8::is_ascii_whitespace) {
                self.at += 1;
            }
        }

        fn eat(&mut self, b: u8) -> Option<()> {
            self.space();
            (self.s.get(self.at) == Some(&b)).then(|| self.at += 1)
        }

        fn word(&mut self, w: &str, v: Value) -> Option<Value> {
            self.s[self.at..].starts_with(w.as_bytes()).then(|| {
                self.at += w.len();
                v
            })
        }

        fn value(&mut self) -> Option<Value> {
            self.space();
            let open = matches!(self.s.get(self.at), Some(b'{' | b'['));
            if open {
                if self.depth >= MOST_DEPTH {
                    return None;
                }
                self.depth += 1;
            }
            let v = self.value_here();
            if open {
                self.depth -= 1;
            }
            v
        }

        fn value_here(&mut self) -> Option<Value> {
            match *self.s.get(self.at)? {
                b'{' => {
                    self.at += 1;
                    let mut kv = Vec::new();
                    if self.eat(b'}').is_some() {
                        return Some(Value::Obj(kv));
                    }
                    loop {
                        self.space();
                        let k = self.string()?;
                        self.eat(b':')?;
                        kv.push((k, self.value()?));
                        if self.eat(b',').is_none() {
                            self.eat(b'}')?;
                            return Some(Value::Obj(kv));
                        }
                    }
                }
                b'[' => {
                    self.at += 1;
                    let mut items = Vec::new();
                    if self.eat(b']').is_some() {
                        return Some(Value::Arr(items));
                    }
                    loop {
                        items.push(self.value()?);
                        if self.eat(b',').is_none() {
                            self.eat(b']')?;
                            return Some(Value::Arr(items));
                        }
                    }
                }
                b'"' => self.string().map(Value::Str),
                b't' => self.word("true", Value::Bool(true)),
                b'f' => self.word("false", Value::Bool(false)),
                b'n' => self.word("null", Value::Null),
                _ => {
                    let start = self.at;
                    while self.s.get(self.at).is_some_and(|c| c.is_ascii_digit() || b"+-.eE".contains(c)) {
                        self.at += 1;
                    }
                    std::str::from_utf8(&self.s[start..self.at]).ok()?.parse().ok().map(Value::Num)
                }
            }
        }

        /// Four hex digits
        fn hex4(&mut self) -> Option<u32> {
            let hex = std::str::from_utf8(self.s.get(self.at..self.at + 4)?).ok()?;
            let v = u32::from_str_radix(hex, 16).ok()?;
            self.at += 4;
            Some(v)
        }

        fn string(&mut self) -> Option<String> {
            if self.s.get(self.at) != Some(&b'"') {
                return None;
            }
            self.at += 1;
            let mut out: Vec<u8> = Vec::new();
            loop {
                match *self.s.get(self.at)? {
                    b'"' => {
                        self.at += 1;
                        return String::from_utf8(out).ok();
                    }
                    b'\\' => {
                        let c = *self.s.get(self.at + 1)?;
                        self.at += 2;
                        match c {
                            b'n' => out.push(b'\n'),
                            b't' => out.push(b'\t'),
                            b'r' => out.push(b'\r'),
                            b'u' => {
                                let first = self.hex4()?;
                                // A surrogate pair: a high half then `\u` and a low half make one character
                                let code = if (0xd800..0xdc00).contains(&first) {
                                    (self.s.get(self.at..self.at + 2)? == b"\\u").then_some(())?;
                                    self.at += 2;
                                    let low = self.hex4()?;
                                    (0xdc00..0xe000).contains(&low).then_some(())?;
                                    0x10000 + ((first - 0xd800) << 10) + (low - 0xdc00)
                                } else {
                                    first
                                };
                                let ch = char::from_u32(code)?;
                                out.extend_from_slice(ch.to_string().as_bytes());
                            }
                            c => out.push(c),
                        }
                    }
                    c => {
                        out.push(c);
                        self.at += 1;
                    }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sample() -> Results {
        Results {
            mission: "CL02_ASL.asl".into(),
            level: "cl02".into(),
            kind: Some("CMW_ASSAULT".into()),
            difficulty: "hard".into(),
            plan: Some("/d/plans/mileston.pln".into()),
            squad_plan: Some("/d/squad-cl02.1-0.pln".into()),
            outcome: Outcome::Aborted,
            failure: Some("VC_GEN_HOSTAGE_KILLED".into()),
            seconds: 139,
            terrorists: Terrorists { total: 12, down: 7, surrendered: 2 },
            hostages: Hostages { total: 3, out: 1, dead: 1 },
            goals: vec![
                Goal { key: "VC_GEN_RESCUE_ALL_HOSTAGES".into(), kind: GoalKind::Primary, state: GoalState::Failed, reason: None, by_end: false },
                Goal { key: "VC_GEN_KILL_ALL_TERRORISTS".into(), kind: GoalKind::Additional, state: GoalState::Met, reason: None, by_end: false },
                Goal { key: "VC_X".into(), kind: GoalKind::Primary, state: GoalState::Open, reason: None, by_end: false },
            ],
            medal: Some(Medal { difficulty: "hard".into(), wins_before: 2, wins_after: 3 }),
            men: vec![
                Man { slot: 0, actor: Some("Chavez.act".into()), name: "Chavez, \"Ding\"\\".into(), team: 0, place: 1, ai_end: AiEnd::Squad, was_player: true, kills: 3, shots: 31, hits: 9, taken: 4, wounds: 1, leg_wounds: 1, health: Health::Wounded, hp: 62.5, fatigued: false, face: None },
                Man { slot: 5, actor: None, name: "Member 2".into(), team: 3, place: 2, ai_end: AiEnd::Player, was_player: false, kills: 0, shots: 0, hits: 0, taken: 0, wounds: 0, leg_wounds: 0, health: Health::Dead, hp: 0.0, fatigued: true, face: None },
                Man { slot: 7, health: Health::Incapacitated, ..Man::default() },
            ],
            recording: None,
            watch: true,
            campaign: Some(Campaign { pack: "Alpha".into(), folder: "camp0000".into(), next_mission: Some("CL03.mis".into()), last: false, mission: None, continued: false }),
            extra: None,
        }
    }

    #[test]
    fn the_extra_stats_round_trip_and_are_left_out_without_them() {
        let extra = Extra {
            men: vec![
                ManExtra { parts: [2, 3, 0, 1], first_contact: true, contact_s: Some(12.5), alive_s: 139.25, flashbangs: 1, stunned: 3, charges: 2, doors: 1 },
                ManExtra::default(),
            ],
            timeline: vec![
                Event { t: 12.5, kind: EventKind::Kill, who: Some(0), what: "n4".into() },
                Event { t: 30.0, kind: EventKind::Wound, who: Some(5), what: "LeftLeg".into() },
                Event { t: 31.0, kind: EventKind::Objective, who: None, what: "VC_GEN_KILL_ALL_TERRORISTS met".into() },
                Event { t: 40.0, kind: EventKind::Death, who: Some(5), what: String::new() },
            ],
        };
        let r = Results { extra: Some(extra), ..sample() };
        let text = r.to_json();
        assert!(text.contains("\"extra\":{") && text.contains("\"kind\":\"objective\"") && text.contains("\"contact_s\":null"), "{text}");
        assert_eq!(Results::from_json(&text), Some(r));
        // Without the setting there is no extra at all
        assert!(!sample().to_json().contains("\"extra\""));
        assert_eq!(Results::from_json(&sample().to_json()).unwrap().extra, None);
    }

    // An aborted (or lost) mission's goals the results show failed are failed on the timeline too, at
    // the mission's end, once each
    #[test]
    fn the_goals_the_results_show_failed_end_the_timeline_failed() {
        use crate::collision::{CollisionWorld, Params};
        use crate::sim::{Config, Sim};
        use crate::sim::tally::{Happening, Moment};
        use std::rc::Rc;
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim.count_alone();
        let start = sim.opened.unwrap();
        sim.time = start + 20.0;
        // One goal already failed on the clock, one met, one failed only by the mission's end
        sim.stats_tally.timeline = vec![Moment { t: start + 5.0, kind: Happening::Objective, who: None, what: "VC_A failed".into() }];
        let goals = [
            Goal { key: "VC_A".into(), kind: GoalKind::Primary, state: GoalState::Failed, reason: None, by_end: false },
            Goal { key: "VC_B".into(), kind: GoalKind::Primary, state: GoalState::Met, reason: None, by_end: false },
            Goal { key: "VC_C".into(), kind: GoalKind::Additional, state: GoalState::Failed, reason: None, by_end: false },
        ];
        let e = Extra::of_sim(&sim, &[0], &goals);
        let line: Vec<(f32, &str)> = e.timeline.iter().filter(|t| t.kind == EventKind::Objective).map(|t| (t.t, t.what.as_str())).collect();
        assert_eq!(line, [(5.0, "VC_A failed"), (20.0, "VC_C failed")]);
    }

    #[test]
    fn the_extra_stats_are_the_sims_tally_by_the_results_rows() {
        use crate::collision::{CollisionWorld, Params};
        use crate::sim::{Config, Sim};
        use crate::sim::tally::{Happening, ManTally, Moment};
        use std::rc::Rc;
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim.add_player([50.0, 0.0, -350.0]);
        sim.count_alone();
        sim.stats_tally.men = vec![ManTally { parts: [1, 0, 0, 0], ..ManTally::default() }, ManTally { flashbangs: 2, contact_at: Some(sim.opened.unwrap() + 4.0), ..ManTally::default() }];
        sim.stats_tally.timeline = vec![
            Moment { t: 9.0, kind: Happening::Death, who: Some(1), what: "p0".into() },
            Moment { t: 3.0, kind: Happening::Kill, who: Some(0), what: "n2".into() },
        ];
        // The rows' order, slot 1 first
        let e = Extra::of_sim(&sim, &[1, 0], &[]);
        assert_eq!(e.men.iter().map(|m| (m.parts, m.flashbangs)).collect::<Vec<_>>(), [([0; 4], 2), ([1, 0, 0, 0], 0)]);
        assert_eq!(e.men[0].contact_s, Some(4.0));
        assert_eq!(e.timeline.iter().map(|t| (t.kind, t.who)).collect::<Vec<_>>(), [(EventKind::Kill, Some(0)), (EventKind::Death, Some(1))]);
    }

    #[test]
    fn results_round_trip_every_field() {
        let r = sample();
        let text = r.to_json();
        assert!(text.contains("\"schema\":1") && text.contains("\"type\":\"CMW_ASSAULT\"") && text.contains("\"id\":\"p5\""), "{text}");
        assert!(text.contains("\"outcome\":\"aborted\"") && text.contains("\"ai_end\":\"player\"") && text.contains("\"health\":\"incapacitated\"") && text.contains("\"taken\":4"), "{text}");
        // A file from before rounds taken were written reads them as none
        assert_eq!(Results::from_json(&text.replace("\"taken\":4,", "")).map(|r| r.men[0].taken), Some(0));
        assert_eq!(Results::from_json(&text), Some(r));
        // Nothing optional given: each reads back as none
        let bare = Results { men: vec![Man::default()], ..Results::default() };
        let text = bare.to_json();
        assert!(text.contains("\"medal\":null") && text.contains("\"campaign\":null") && text.contains("\"recording\":null"), "{text}");
        assert_eq!(Results::from_json(&text), Some(bare));
        // Not the file's layout: nothing
        assert_eq!(Results::from_json("{\"schema\":2}"), None);
        assert_eq!(Results::from_json("not json"), None);
    }

    // The TOTAL TEAM STATS hit percentage: the mean of each man's own (hits over rounds fired), over the men who fired,
    // truncated; nobody fired, 0
    #[test]
    fn the_team_hit_percent_is_the_truncated_mean_over_men_who_fired() {
        let ratio = |hits: u32, shots: u32| Man { hits, shots, ..Man::default() }.hit_ratio();
        assert_eq!(team_hit_percent([(ratio(1, 1), 1), (ratio(1, 10), 10)]), 55);
        assert_eq!(team_hit_percent([(ratio(23, 61), 61), (ratio(15, 48), 48), (ratio(0, 0), 0)]), 34);
        assert_eq!(team_hit_percent([(ratio(0, 0), 0)]), 0);
        assert_eq!(team_hit_percent(std::iter::empty()), 0);
    }

    #[test]
    fn a_man_who_never_fired_has_zero_hit_percent() {
        assert_eq!(Man::default().hit_percent(), 0);
        assert_eq!(Man { hits: 3, shots: 4, ..Man::default() }.hit_percent(), 75);
        assert_eq!(Man { hits: 1, shots: 3, ..Man::default() }.hit_percent(), 33);
    }

    #[test]
    fn ai_led_men_have_shots_and_hits() {
        use crate::collision::{CollisionWorld, Params};
        use crate::sim::{Config, Input, Sim};
        use std::rc::Rc;
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim.pvp = true;
        sim.gunfire = None;
        sim.spawns = vec![[0.0, 0.0, -350.0], [0.0, 0.0, 350.0]];
        sim.add_player([0.0, 0.0, -100.0]);
        let still = Input { run: true, ..Input::default() };
        for _ in 0..30 {
            sim.tick(&[still, still], 1.0 / 60.0);
        }
        // What each man does counts from the mission's start, the player's man (slot 1) and the
        // man the AI drives (slot 0) alike
        sim.count_alone();
        let mut fire = Input { fire: true, ..still };
        fire.set_look(0.0, -14.6);
        sim.tick(&[fire, still], 1.0 / 60.0);
        for _ in 0..10 {
            sim.tick(&[still, still], 1.0 / 60.0);
        }
        let ai = Man::of_sim(&sim, 0, 1, false, &[1]);
        assert_eq!((ai.slot, ai.shots, ai.hits, ai.ai_end, ai.was_player), (0, 1, 1, AiEnd::Squad, false));
        let player = Man::of_sim(&sim, 1, 1, false, &[1]);
        assert_eq!((player.shots, player.ai_end, player.was_player), (0, AiEnd::Player, true));
        assert!(player.hp < 100.0 && player.hp > 0.0, "the hit took some of his health: {}", player.hp);
        // Watching, the man watched is the AI's too
        assert_eq!(Man::of_sim(&sim, 1, 1, true, &[]).ai_end, AiEnd::Squad);
    }

    fn mtime(path: &Path) -> SystemTime {
        std::fs::metadata(path).and_then(|m| m.modified()).unwrap()
    }

    #[test]
    fn a_results_file_older_than_the_launch_is_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let (session, data) = (tmp.path().join("sessions").join("20261220-010203-42"), tmp.path().join("data"));
        write(&session, &data, &sample()).unwrap();
        assert!(session.join(FILE).is_file());
        assert_eq!(pointer_target(&data.join(LAST)), Some(session.join(FILE)));
        let written = mtime(&data.join(LAST));
        assert_eq!(read_last(&data, written - Duration::from_secs(5)), Some(sample()));
        // Launched after it was written: it is an earlier run's
        assert_eq!(read_last(&data, written + Duration::from_secs(5)), None);
        // No pointer at all: nothing
        assert_eq!(read_last(&tmp.path().join("none"), SystemTime::UNIX_EPOCH), None);
    }

    #[test]
    fn a_half_written_file_is_never_read() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let first = tmp.path().join("s1");
        write(&first, &data, &sample()).unwrap();
        let pointer = std::fs::read(data.join(LAST)).unwrap();
        // The second run's results cannot be written (its folder is a file): the pointer stays on
        // the first run's
        let blocked = tmp.path().join("blocked");
        std::fs::write(&blocked, b"x").unwrap();
        let second = Results { seconds: 5, ..sample() };
        assert!(write(&blocked.join("s2"), &data, &second).is_err());
        assert_eq!(std::fs::read(data.join(LAST)).unwrap(), pointer);
        assert_eq!(read_last(&data, SystemTime::UNIX_EPOCH), Some(sample()));
        // A temporary file left over by a write cut short is not read
        std::fs::write(data.join(format!("{LAST}.tmp")), b"{\"schema\":1,\"results\":").unwrap();
        assert_eq!(read_last(&data, SystemTime::UNIX_EPOCH), Some(sample()));
        // A results file cut short is read as nothing, never as part of a run
        let text = std::fs::read_to_string(first.join(FILE)).unwrap();
        std::fs::write(first.join(FILE), &text[..text.len() / 2]).unwrap();
        assert_eq!(read_last(&data, SystemTime::UNIX_EPOCH), None);
    }

    // Each launch reads only its own attempt's results: another rr's results (another attempt) and an earlier
    // game of the same attempt that a restart forgot are not this launch's. The temporary files are each write's own
    #[test]
    fn a_launch_reads_only_its_own_attempts_results() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        write_for(&tmp.path().join("s1"), &data, &sample(), Some("a1")).unwrap();
        let other = Results { seconds: 7, ..sample() };
        write_for(&tmp.path().join("s2"), &data, &other, Some("a2")).unwrap();
        assert_eq!(read_last_for(&data, SystemTime::UNIX_EPOCH, Some("a1")), Some(sample()));
        assert_eq!(read_last_for(&data, SystemTime::UNIX_EPOCH, Some("a2")), Some(other));
        assert_eq!(read_last_for(&data, SystemTime::UNIX_EPOCH, Some("a3")), None, "no results of that attempt");
        // A game of the attempt started again (rr's RETRY ACTION): the earlier game's results are forgotten
        forget(&data, Some("a1"));
        assert_eq!(read_last_for(&data, SystemTime::UNIX_EPOCH, Some("a1")), None);
        assert!(read_last_for(&data, SystemTime::UNIX_EPOCH, Some("a2")).is_some(), "another attempt's stay");
        // An attempt's word is letters, digits, - and _ only
        assert_eq!(attempt_word("rr-12_ab").as_deref(), Some("rr-12_ab"));
        assert_eq!(attempt_word("../x"), None);
        assert_eq!(attempt_word(""), None);
        // Two writes of the same file never share a temporary file
        let f = data.join(LAST);
        assert_ne!(temp_beside(&f), temp_beside(&f));
    }

    // The reader bounds the file and its nesting, reads a surrogate pair as its one character, and refuses a count
    // that is no whole number of the counter's range
    #[test]
    fn the_reader_bounds_nesting_and_size_and_checks_numbers_and_escapes() {
        let deep = format!("{{\"x\":{}1{}}}", "[".repeat(100_000), "]".repeat(100_000));
        assert_eq!(json::parse(&deep), None, "too deep: nothing, and no crash");
        assert!(json::parse(&format!("{{\"x\":{}1{}}}", "[".repeat(20), "]".repeat(20))).is_some());
        let r = Results { men: vec![Man { name: "Ding \u{1F600}".into(), ..Man::default() }], ..sample() };
        let text = r.to_json().replace("\u{1F600}", "\\ud83d\\ude00");
        assert!(text.contains("\\ud83d"), "{text}");
        assert_eq!(Results::from_json(&text).map(|r| r.men[0].name.clone()).as_deref(), Some("Ding \u{1F600}"));
        assert_eq!(json::parse("\"\\ud83d\""), None, "a lone surrogate");
        let base = sample().to_json();
        for bad in ["\"kills\":-1", "\"kills\":1.5", "\"kills\":1e20"] {
            assert_eq!(Results::from_json(&base.replacen("\"kills\":3", bad, 1)), None, "{bad}");
        }
        // A file over the most the reader takes is not read
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        write(&tmp.path().join("s"), &data, &sample()).unwrap();
        let big = format!("{}{}", base.trim_end(), " ".repeat(MOST_BYTES as usize));
        std::fs::write(tmp.path().join("s").join(FILE), big).unwrap();
        assert_eq!(read_last(&data, SystemTime::UNIX_EPOCH), None);
    }

    // What a campaign mission's results add: the man's face, the campaign's last mission, a failed goal's reason
    #[test]
    fn faces_the_last_mission_and_reasons_round_trip() {
        let mut r = sample();
        r.men[0].face = Some("chavezf_el".into());
        r.campaign.as_mut().unwrap().last = true;
        r.goals[0].reason = Some("VC_GEN_HOSTAGE_KILLED".into());
        assert_eq!(Results::from_json(&r.to_json()), Some(r));
    }

    // A campaign mission's results name their own campaign mission, and say when rr's own CONTINUE saved the next one
    #[test]
    fn a_campaign_results_names_its_mission_and_rrs_continue() {
        let mut r = sample();
        let c = r.campaign.as_mut().unwrap();
        c.mission = Some("CL02.mis".into());
        c.continued = true;
        assert_eq!(Results::from_json(&r.to_json()), Some(r.clone()));
        // rr's CONTINUE marks the results it wrote
        let tmp = tempfile::tempdir().unwrap();
        let (dir, data) = (tmp.path().join("s"), tmp.path().join("d"));
        r.campaign.as_mut().unwrap().continued = false;
        write_for(&dir, &data, &r, Some("m1")).unwrap();
        mark_continued(&dir, &data, Some("m1")).unwrap();
        assert!(read_last_for(&data, SystemTime::UNIX_EPOCH, Some("m1")).unwrap().campaign.unwrap().continued);
    }
}
