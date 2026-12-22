//! Frame timing for the run log: where each frame's time went, a `hitch` line for a frame over the
//! budget (the setting `hitch_ms`), and a `frames` line for each second. Pure bookkeeping, with no
//! window: the game loop feeds it durations, and it hands back lines of JSON.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The parts of a frame that are timed. `Ticks` holds the ones from `Squad` to `SimRules`, and
/// `World` holds `Loads`; the report names each part without the parts inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Input,
    Ticks,
    Squad,
    Net,
    SimPlayers,
    SimTerrorists,
    SimRules,
    Events,
    Audio,
    World,
    Loads,
    Hud,
    Capture,
    Log,
    Swap,
    Pace,
}

pub const PHASES: usize = 16;

/// The names the report gives, in this order; the last, `other`, is what no part claims
pub const LEAVES: [&str; 17] = ["input", "ticks", "squad", "net", "sim_players", "sim_terrorists", "sim_rules", "events", "audio", "world", "loads", "hud", "capture", "log", "swap", "pace", "other"];

/// A frame over this many milliseconds is a hitch, with the setting at its start value
pub const DEFAULT_BUDGET_MS: f32 = 50.0;
/// The frame lengths the summary counts the frames over
pub const SIXTY_FPS_MS: f32 = 16.7;
pub const THIRTY_FPS_MS: f32 = 33.3;
/// The hitches the dump keeps
pub const KEPT_HITCHES: usize = 10;

/// The durations of one frame, a slot to each phase
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameTimes {
    raw: [Duration; PHASES],
}

impl FrameTimes {
    pub fn add(&mut self, phase: Phase, d: Duration) {
        self.raw[phase as usize] += d;
    }

    pub fn reset(&mut self) {
        self.raw = [Duration::ZERO; PHASES];
    }

    pub fn get(&self, phase: Phase) -> Duration {
        self.raw[phase as usize]
    }

    /// Each part in milliseconds, as `LEAVES` names them: a part without the parts inside it, and
    /// `other` as what is left of `wall`
    pub fn leaf_ms(&self, wall: Duration) -> [f32; 17] {
        let ms = |p: Phase| self.get(p).as_secs_f32() * 1000.0;
        let mut out = [0.0f32; 17];
        for (i, slot) in out.iter_mut().take(PHASES).enumerate() {
            *slot = self.raw[i].as_secs_f32() * 1000.0;
        }
        let inside_ticks = ms(Phase::Squad) + ms(Phase::Net) + ms(Phase::SimPlayers) + ms(Phase::SimTerrorists) + ms(Phase::SimRules);
        out[Phase::Ticks as usize] = (ms(Phase::Ticks) - inside_ticks).max(0.0);
        out[Phase::World as usize] = (ms(Phase::World) - ms(Phase::Loads)).max(0.0);
        let named: f32 = out[..PHASES].iter().sum();
        out[PHASES] = (wall.as_secs_f32() * 1000.0 - named).max(0.0);
        out
    }
}

/// What the dump calls each part, in `LEAVES` order
pub const LABELS: [&str; 17] = ["Input and frame updates", "Other simulation tick work", "Squad updates", "Network updates", "Player movement and combat", "Terrorist simulation", "Game rules and world updates", "Gameplay events", "Audio", "World drawing", "Texture loading", "HUD and menus", "Capture", "Logging and reporting", "Buffer swap", "Frame-rate limit wait", "Unmeasured time"];

/// A second's frames, as the `frames` line has them
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FramesSummary {
    pub t: f32,
    pub n: usize,
    pub mean: f32,
    pub max: f32,
    pub p99: f32,
    pub over_16: usize,
    pub over_33: usize,
}

/// A hitch, as the `hitch` line has it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitchRecord {
    pub t: f32,
    pub wall_ms: f32,
    pub leaf: [f32; 17],
    pub ticks: u32,
    pub counts: Counts,
}

/// What the frame drew and held, for the line
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub rooms: usize,
    pub npcs: usize,
    pub players: usize,
}

/// What a frame's end gives the log
#[derive(Debug, Default, PartialEq)]
pub struct Lines {
    pub hitch: Option<String>,
    pub frames: Option<String>,
}

/// The frame clock: the laps of the current frame, the second being counted, and what the dump shows
pub struct Monitor {
    /// A frame longer than this many milliseconds is a hitch; 0 logs none
    pub budget_ms: f32,
    times: FrameTimes,
    began: Instant,
    mark: Instant,
    recent: VecDeque<HitchRecord>,
    last_second: Option<FramesSummary>,
    lengths: Vec<f32>,
    span: Duration,
}

impl Monitor {
    pub fn new(budget_ms: f32) -> Monitor {
        let now = Instant::now();
        // What was noted before the first frame (the level's load) is no frame's
        let _ = take_notes();
        Monitor { budget_ms, times: FrameTimes::default(), began: now, mark: now, recent: VecDeque::with_capacity(KEPT_HITCHES + 1), last_second: None, lengths: Vec::with_capacity(1024), span: Duration::ZERO }
    }

    /// The frame begins: the clocks start
    pub fn begin(&mut self) {
        let now = Instant::now();
        (self.began, self.mark) = (now, now);
    }

    /// The time since the last lap (or the frame's beginning) goes to `phase`
    pub fn lap(&mut self, phase: Phase) {
        let now = Instant::now();
        self.times.add(phase, now.duration_since(self.mark));
        self.mark = now;
    }

    /// The time since the last lap goes to no phase: it stays in `other`
    pub fn skip(&mut self) {
        self.mark = Instant::now();
    }

    /// The time the parts inside others noted (see `note`) joins the frame's
    pub fn collect_notes(&mut self) {
        for (i, d) in take_notes().into_iter().enumerate() {
            self.times.raw[i] += d;
        }
    }

    /// The wall time since `begin`
    pub fn wall(&self) -> Duration {
        self.began.elapsed()
    }

    /// The frame's end from the clock: `end_frame` with the time since `begin`
    pub fn finish(&mut self, t: f32, ticks: u32, counts: Counts) -> Lines {
        self.collect_notes();
        let wall = self.wall();
        self.end_frame(wall, t, ticks, counts)
    }

    /// The frame ended after `wall`, at game time `t`, with `ticks` of the sim run. The frame's
    /// times start again.
    pub fn end_frame(&mut self, wall: Duration, t: f32, ticks: u32, counts: Counts) -> Lines {
        let wall_ms = wall.as_secs_f32() * 1000.0;
        let mut lines = Lines::default();
        if self.budget_ms > 0.0 && wall_ms > self.budget_ms {
            let leaf = self.times.leaf_ms(wall);
            if self.recent.len() >= KEPT_HITCHES {
                self.recent.pop_front();
            }
            self.recent.push_back(HitchRecord { t, wall_ms, leaf, ticks, counts });
            lines.hitch = Some(hitch_line(&leaf, wall_ms, t, ticks, counts));
        }
        self.times.reset();
        self.lengths.push(wall_ms);
        self.span += wall;
        if self.span >= Duration::from_secs(1) {
            let summary = summarize(&mut self.lengths, t);
            self.last_second = Some(summary);
            lines.frames = Some(frames_line(&summary));
            self.lengths.clear();
            self.span = Duration::ZERO;
        }
        lines
    }

    /// For the dump: the last second's frames and the last hitches in plain words
    pub fn dump_text(&self) -> Vec<String> {
        let kept: Vec<HitchRecord> = self.recent.iter().copied().collect();
        dump_text(self.last_second.as_ref(), &kept, self.budget_ms)
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The dump's words for the last second and the hitches (`hitches` oldest first; shown newest first)
pub fn dump_text(summary: Option<&FramesSummary>, hitches: &[HitchRecord], budget_ms: f32) -> Vec<String> {
    let mut out = Vec::new();
    match summary {
        None => out.push("Frame timing · Waiting for the first full sample".to_string()),
        Some(s) => {
            out.push(format!("Frame timing · last completed sample at {:.2} s game time", s.t));
            out.push(format!("{} · average {:.1} ms · slowest {:.1} ms · 99th percentile {:.1} ms", plural(s.n, "frame", "frames"), s.mean, s.max, s.p99));
            out.push(format!("Slow frames · {} of {} above {SIXTY_FPS_MS:.1} ms · {} of {} above {THIRTY_FPS_MS:.1} ms", s.over_16, s.n, s.over_33, s.n));
        }
    }
    out.push(String::new());
    let off = budget_ms <= 0.0;
    if hitches.is_empty() {
        out.push(format!("Recent hitches · {}", if off { "Logging is off" } else { "None recorded" }));
        return out;
    }
    out.push(format!("Recent hitches · {} recorded · newest first{}", hitches.len(), if off { " · logging is currently off" } else { "" }));
    for h in hitches.iter().rev() {
        let mut worst = 0;
        for (i, v) in h.leaf.iter().enumerate() {
            if *v > h.leaf[worst] {
                worst = i;
            }
        }
        let share = if h.wall_ms > 0.0 { (h.leaf[worst] / h.wall_ms * 100.0).round() } else { 0.0 };
        out.push(format!("{:.2} s game time · {:.1} ms frame · {} {:.2} ms ({share:.0}%)", h.t, h.wall_ms, LABELS[worst], h.leaf[worst]));
        out.push(format!("  {} · {} drawn · {} · {}", plural(h.ticks as usize, "simulation tick", "simulation ticks"), plural(h.counts.rooms, "room", "rooms"), plural(h.counts.npcs, "NPC", "NPCs"), plural(h.counts.players, "active player", "active players")));
        let mut rest: Vec<usize> = (0..17).filter(|&i| i != worst).collect();
        rest.sort_by(|&a, &b| h.leaf[b].total_cmp(&h.leaf[a]));
        let parts: Vec<String> = rest.iter().map(|&i| format!("{} {:.2}", LABELS[i], h.leaf[i])).collect();
        for (i, row) in parts.chunks(4).enumerate() {
            out.push(format!("  {}{}", if i == 0 { "Other phases (ms) · " } else { "" }, row.join(" · ")));
        }
    }
    out
}

/// `{"t":..,"event":"hitch","ms":..,"worst":"..","phases":{..},"sim_ticks":..,"rooms":..,"npcs":..,"players":..}`
fn hitch_line(leaf: &[f32; 17], wall_ms: f32, t: f32, ticks: u32, c: Counts) -> String {
    use std::fmt::Write;
    let mut worst = 0;
    for (i, v) in leaf.iter().enumerate() {
        if *v > leaf[worst] {
            worst = i;
        }
    }
    let mut phases = String::new();
    for (i, v) in leaf.iter().enumerate() {
        let _ = write!(phases, "{}\"{}\":{v:.2}", if i == 0 { "" } else { "," }, LEAVES[i]);
    }
    format!("{{\"t\":{t:.2},\"event\":\"hitch\",\"ms\":{wall_ms:.1},\"worst\":\"{}\",\"phases\":{{{phases}}},\"sim_ticks\":{ticks},\"rooms\":{},\"npcs\":{},\"players\":{}}}", LEAVES[worst], c.rooms, c.npcs, c.players)
}

/// The second's summary of `lengths`, which it sorts
fn summarize(lengths: &mut [f32], t: f32) -> FramesSummary {
    let n = lengths.len();
    let mean = lengths.iter().sum::<f32>() / n.max(1) as f32;
    lengths.sort_by(|a, b| a.total_cmp(b));
    let max = lengths.last().copied().unwrap_or(0.0);
    let p99 = lengths.get(((n as f32 * 0.99).ceil() as usize).saturating_sub(1)).copied().unwrap_or(0.0);
    let over = |limit: f32| lengths.iter().filter(|&&l| l > limit).count();
    FramesSummary { t, n, mean, max, p99, over_16: over(SIXTY_FPS_MS), over_33: over(THIRTY_FPS_MS) }
}

/// `{"t":..,"event":"frames","n":..,"mean":..,"max":..,"p99":..,"over_16":..,"over_33":..}`
fn frames_line(s: &FramesSummary) -> String {
    format!("{{\"t\":{:.2},\"event\":\"frames\",\"n\":{},\"mean\":{:.1},\"max\":{:.1},\"p99\":{:.1},\"over_16\":{},\"over_33\":{}}}", s.t, s.n, s.mean, s.max, s.p99, s.over_16, s.over_33)
}

static NOTED: [AtomicU64; PHASES] = [const { AtomicU64::new(0) }; PHASES];

/// Time spent in a part inside another (the sim's, the squad's, a texture's load), from wherever it
/// is: no allocation, one atomic add
pub fn note(phase: Phase, d: Duration) {
    NOTED[phase as usize].fetch_add(d.as_nanos() as u64, Ordering::Relaxed);
}

/// What `note` has gathered since the last call, a slot to each phase
pub fn take_notes() -> [Duration; PHASES] {
    std::array::from_fn(|i| Duration::from_nanos(NOTED[i].swap(0, Ordering::Relaxed)))
}

/// The time the sim's own parts have noted so far (so a caller can take it from its own span)
pub fn sim_noted() -> Duration {
    let ns: u64 = [Phase::SimPlayers, Phase::SimTerrorists, Phase::SimRules].iter().map(|&p| NOTED[p as usize].load(Ordering::Relaxed)).sum();
    Duration::from_nanos(ns)
}

/// Runs `f`, and notes its time as `phase`, less what the sim's parts noted inside it
pub fn exclusive<R>(phase: Phase, f: impl FnOnce() -> R) -> R {
    let (before, began) = (sim_noted(), Instant::now());
    let out = f();
    note(phase, began.elapsed().saturating_sub(sim_noted().saturating_sub(before)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: f32) -> Duration {
        Duration::from_secs_f32(n / 1000.0)
    }

    #[test]
    fn a_phase_adds_up_over_a_frame_and_starts_again_after_a_reset() {
        let mut t = FrameTimes::default();
        t.add(Phase::Input, ms(2.0));
        t.add(Phase::Input, ms(3.0));
        t.add(Phase::Swap, ms(1.0));
        assert_eq!(t.get(Phase::Input), ms(5.0));
        assert_eq!(t.get(Phase::Swap), ms(1.0));
        assert_eq!(t.get(Phase::Audio), Duration::ZERO);
        t.reset();
        assert_eq!(t.get(Phase::Input), Duration::ZERO);
        assert_eq!(t.get(Phase::Swap), Duration::ZERO);
    }

    #[test]
    fn the_report_names_each_part_without_the_parts_inside_it() {
        let mut t = FrameTimes::default();
        t.add(Phase::Ticks, ms(10.0));
        t.add(Phase::Squad, ms(3.0));
        t.add(Phase::SimTerrorists, ms(2.0));
        t.add(Phase::World, ms(8.0));
        t.add(Phase::Loads, ms(5.0));
        let leaf = t.leaf_ms(ms(30.0));
        let at = |name: &str| leaf[LEAVES.iter().position(|n| *n == name).unwrap()];
        assert!((at("ticks") - 5.0).abs() < 0.01, "ticks without squad and terrorists: {}", at("ticks"));
        assert!((at("world") - 3.0).abs() < 0.01, "world without loads: {}", at("world"));
        assert!((at("loads") - 5.0).abs() < 0.01);
        // 30 ms of wall, 5 + 3 + 2 + 3 + 5 named
        assert!((at("other") - 12.0).abs() < 0.01, "other: {}", at("other"));
        assert!((leaf.iter().sum::<f32>() - 30.0).abs() < 0.05);
    }

    #[test]
    fn parts_longer_than_the_frame_leave_no_negative_other() {
        let mut t = FrameTimes::default();
        t.add(Phase::Swap, ms(40.0));
        let leaf = t.leaf_ms(ms(30.0));
        assert_eq!(leaf[LEAVES.len() - 1], 0.0);
    }

    /// The raw text of a field's value in a line of this module's JSON
    fn field<'a>(line: &'a str, key: &str) -> &'a str {
        let at = line.find(&format!("\"{key}\":")).unwrap_or_else(|| panic!("{key} in {line}")) + key.len() + 3;
        let rest = &line[at..];
        let end = if rest.starts_with('{') { rest.find('}').unwrap() + 1 } else { rest.find([',', '}']).unwrap() };
        &rest[..end]
    }

    fn fed(budget: f32, frames: &[(f32, &[(Phase, f32)])]) -> (Monitor, Vec<Lines>) {
        let mut m = Monitor::new(budget);
        let mut out = Vec::new();
        for (wall, parts) in frames {
            for (p, d) in *parts {
                m.times.add(*p, ms(*d));
            }
            out.push(m.end_frame(ms(*wall), 12.5, 2, Counts { rooms: 7, npcs: 30, players: 4 }));
        }
        (m, out)
    }

    #[test]
    fn a_frame_over_the_budget_gives_one_hitch_line_naming_its_phases() {
        let (_, out) = fed(50.0, &[(16.0, &[(Phase::Swap, 10.0)]), (80.0, &[(Phase::SimTerrorists, 60.0), (Phase::Audio, 5.0)])]);
        assert!(out[0].hitch.is_none(), "16 ms is within 50");
        let line = out[1].hitch.as_deref().expect("80 ms is over 50");
        assert_eq!(field(line, "event"), "\"hitch\"");
        assert_eq!(field(line, "t"), "12.50");
        assert_eq!(field(line, "ms"), "80.0");
        assert_eq!(field(line, "worst"), "\"sim_terrorists\"");
        let phases = field(line, "phases");
        assert!(phases.contains("\"sim_terrorists\":60.00") && phases.contains("\"audio\":5.00") && phases.contains("\"other\":15.00"), "{phases}");
        assert_eq!((field(line, "sim_ticks"), field(line, "rooms"), field(line, "npcs"), field(line, "players")), ("2", "7", "30", "4"));
        assert!(line.starts_with('{') && line.ends_with('}') && !line.contains('\n'));
    }

    #[test]
    fn a_frame_exactly_on_the_budget_is_no_hitch_and_a_budget_of_nothing_logs_none() {
        let (_, out) = fed(50.0, &[(50.0, &[])]);
        assert!(out[0].hitch.is_none());
        let (_, out) = fed(0.0, &[(500.0, &[])]);
        assert!(out[0].hitch.is_none());
    }

    #[test]
    fn a_second_of_frames_gives_one_summary_with_mean_max_p99_and_the_slow_counts() {
        // 195 frames of 5 ms, one of 20 and one of 40: the second is up at the last one
        let mut frames: Vec<(f32, &[(Phase, f32)])> = vec![(5.0, &[]); 195];
        frames.push((20.0, &[]));
        frames.push((40.0, &[]));
        let (m, out) = fed(1000.0, &frames);
        assert!(out[..196].iter().all(|l| l.frames.is_none()), "no summary before a second is up");
        let line = out[196].frames.as_deref().expect("a summary at the second");
        assert_eq!(field(line, "event"), "\"frames\"");
        assert_eq!(field(line, "n"), "197");
        assert_eq!(field(line, "max"), "40.0");
        assert_eq!(field(line, "mean"), "5.3");
        assert_eq!(field(line, "p99"), "20.0");
        assert_eq!(field(line, "over_16"), "2");
        assert_eq!(field(line, "over_33"), "1");
        assert_eq!(m.dump_text()[0], "Frame timing · last completed sample at 12.50 s game time");
        assert_eq!(m.dump_text()[1], "197 frames · average 5.3 ms · slowest 40.0 ms · 99th percentile 20.0 ms");
        assert_eq!(m.dump_text()[2], "Slow frames · 2 of 197 above 16.7 ms · 1 of 197 above 33.3 ms");
        // and the next second starts from nothing
        let mut m = m;
        let again = m.end_frame(ms(10.0), 13.0, 1, Counts::default());
        assert!(again.frames.is_none());
    }

    #[test]
    fn the_dump_keeps_the_last_ten_hitches_newest_first() {
        let frames: Vec<(f32, &[(Phase, f32)])> = (0..13).map(|i| (100.0 + i as f32, &[][..])).collect();
        let (m, out) = fed(50.0, &frames);
        assert!(out.iter().all(|l| l.hitch.is_some()));
        let lines = m.dump_text();
        let hitches: Vec<&String> = lines.iter().filter(|l| l.contains(" ms frame · ")).collect();
        assert_eq!(hitches.len(), KEPT_HITCHES);
        assert!(hitches[0].contains("112.0 ms frame"), "{}", hitches[0]);
        assert!(hitches[9].contains("103.0 ms frame"), "{}", hitches[9]);
        assert!(lines.contains(&"Recent hitches · 10 recorded · newest first".to_string()));
    }

    fn sample_hitch() -> HitchRecord {
        let mut leaf = [0.0f32; 17];
        for (name, v) in [("sim_terrorists", 377.05), ("world", 13.16), ("other", 9.62), ("loads", 6.26), ("hud", 5.42), ("audio", 0.76), ("sim_rules", 0.70), ("swap", 0.68), ("log", 0.34), ("sim_players", 0.11), ("squad", 0.04), ("capture", 0.03), ("ticks", 0.01)] {
            leaf[LEAVES.iter().position(|n| *n == name).unwrap()] = v;
        }
        HitchRecord { t: 0.02, wall_ms: 414.2, leaf, ticks: 1, counts: Counts { rooms: 7, npcs: 20, players: 8 } }
    }

    #[test]
    fn the_dump_text_reads_as_the_sample_in_plain_english_with_the_slowest_phase_first() {
        let summary = FramesSummary { t: 0.62, n: 37, mean: 27.4, max: 414.2, p99: 414.2, over_16: 29, over_33: 1 };
        let text = dump_text(Some(&summary), &[sample_hitch()], 50.0).join("\n");
        let expected = "Frame timing · last completed sample at 0.62 s game time
37 frames · average 27.4 ms · slowest 414.2 ms · 99th percentile 414.2 ms
Slow frames · 29 of 37 above 16.7 ms · 1 of 37 above 33.3 ms

Recent hitches · 1 recorded · newest first
0.02 s game time · 414.2 ms frame · Terrorist simulation 377.05 ms (91%)
  1 simulation tick · 7 rooms drawn · 20 NPCs · 8 active players
  Other phases (ms) · World drawing 13.16 · Unmeasured time 9.62 · Texture loading 6.26 · HUD and menus 5.42
  Audio 0.76 · Game rules and world updates 0.70 · Buffer swap 0.68 · Logging and reporting 0.34
  Player movement and combat 0.11 · Squad updates 0.04 · Capture 0.03 · Other simulation tick work 0.01
  Input and frame updates 0.00 · Network updates 0.00 · Gameplay events 0.00 · Frame-rate limit wait 0.00";
        assert_eq!(text, expected);
    }

    #[test]
    fn the_dump_says_so_before_a_sample_with_no_hitches_and_with_logging_off() {
        assert_eq!(dump_text(None, &[], 50.0), vec!["Frame timing · Waiting for the first full sample", "", "Recent hitches · None recorded"]);
        assert_eq!(dump_text(None, &[], 0.0)[2], "Recent hitches · Logging is off");
        let kept = dump_text(None, &[sample_hitch()], 0.0);
        assert_eq!(kept[2], "Recent hitches · 1 recorded · newest first · logging is currently off");
    }

    #[test]
    fn the_dump_text_comes_from_the_same_numbers_as_the_json_lines() {
        let (m, out) = fed(50.0, &[(80.0, &[(Phase::SimTerrorists, 60.0)])]);
        let json = out[0].hitch.as_deref().unwrap();
        assert_eq!(field(json, "ms"), "80.0");
        let text = m.dump_text().join("\n");
        assert!(text.contains("12.50 s game time · 80.0 ms frame · Terrorist simulation 60.00 ms (75%)"), "{text}");
    }

    #[test]
    fn a_part_noted_from_inside_joins_the_frame_and_is_taken_once() {
        note(Phase::Loads, ms(4.0));
        note(Phase::Loads, ms(1.0));
        let got = take_notes();
        assert!(got[Phase::Loads as usize] >= ms(5.0));
        assert_eq!(take_notes()[Phase::Loads as usize], Duration::ZERO);
    }

    #[test]
    fn the_laps_of_a_frame_go_to_their_phases_in_turn() {
        let mut m = Monitor::new(50.0);
        m.begin();
        std::thread::sleep(Duration::from_millis(3));
        m.lap(Phase::Input);
        std::thread::sleep(Duration::from_millis(3));
        m.lap(Phase::Swap);
        assert!(m.times.get(Phase::Input) >= ms(3.0));
        assert!(m.times.get(Phase::Swap) >= ms(3.0));
        assert!(m.wall() >= ms(6.0));
        let _ = m.finish(1.0, 0, Counts::default());
        assert_eq!(m.times.get(Phase::Input), Duration::ZERO, "the frame's times start again");
    }
}
