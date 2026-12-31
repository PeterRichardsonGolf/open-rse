//! The performance readout: frame rate, frame time, slowest frame and scene draw time, taken over
//! half-second windows of real frame intervals, the rows each choice of `hud_dev` shows them in and where
//! their characters stand. Pure bookkeeping and text, with no window; display only.

/// A window is complete once its frame intervals add up to this many seconds
pub const WINDOW_SECS: f32 = 0.5;
/// The frame lengths the colours and words are drawn at: 60 fps and 30 fps
pub const GOOD_MS: f32 = 16.7;
pub const SLOW_MS: f32 = 33.3;

/// The two slow frames' colours on the modern HUD
pub const SLOW: [f32; 4] = [0.98, 0.78, 0.27, 1.0];
pub const BAD: [f32; 4] = [1.0, 0.50, 0.47, 1.0];

/// What one completed window says
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub fps: f32,
    pub avg_ms: f32,
    pub slowest_ms: f32,
    /// The slowest frame of the last `HELD_WINDOWS` windows
    pub held_ms: f32,
    pub draw_ms: f32,
}

/// The frame intervals gathered so far, and the last completed window
#[derive(Debug, Default)]
pub struct Window {
    frames: u32,
    span: f32,
    draw_sum: f32,
    slowest: f32,
    shown: bool,
    sample: Option<Sample>,
    /// The last windows' slowest frames, the newest last
    recent: std::collections::VecDeque<f32>,
}

impl Window {
    pub fn new() -> Window {
        Window::default()
    }

    /// A frame took `interval` seconds, with `draw_ms` of it spent drawing the scene
    pub fn push(&mut self, interval: f32, draw_ms: f32) {
        self.frames += 1;
        self.span += interval;
        self.draw_sum += draw_ms;
        self.slowest = self.slowest.max(interval * 1000.0);
        if self.span >= WINDOW_SECS {
            let n = self.frames as f32;
            self.recent.push_back(self.slowest);
            while self.recent.len() > HELD_WINDOWS {
                self.recent.pop_front();
            }
            let held = self.recent.iter().copied().fold(0.0, f32::max);
            self.sample = Some(Sample { fps: n / self.span, avg_ms: self.span / n * 1000.0, slowest_ms: self.slowest, held_ms: held, draw_ms: self.draw_sum / n });
            self.gather_again();
        }
    }

    /// Whether the readout is on screen; a window gathered while it was off is thrown away when it
    /// comes on
    pub fn set_shown(&mut self, shown: bool) {
        if shown && !self.shown {
            self.gather_again();
            self.sample = None;
            self.recent.clear();
        }
        self.shown = shown;
    }

    fn gather_again(&mut self) {
        (self.frames, self.span, self.draw_sum, self.slowest) = (0, 0.0, 0.0, 0.0);
    }

    /// The last completed window
    pub fn sample(&self) -> Option<Sample> {
        self.sample
    }
}

/// The slow frames' windows the slowest frame is held over: three seconds
pub const HELD_WINDOWS: usize = 6;

/// The readout's settings (`hud_dev`), the words its list shows, and what an older config's on and off mean
pub const MODE_NAMES: [&str; 4] = ["off", "fps", "compact", "full"];
pub const MODE_CHOICES: [&str; 4] = ["OFF", "FPS", "COMPACT", "FULL"];
pub const MODE_ALIASES: [(&str, &str); 4] = [("0", "off"), ("false", "off"), ("1", "full"), ("true", "full")];

/// Which readout is shown
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Fps,
    Compact,
    Full,
}

impl Mode {
    /// The mode of one of `MODE_NAMES`
    pub fn from_name(name: &str) -> Mode {
        match name {
            "fps" => Mode::Fps,
            "compact" => Mode::Compact,
            "full" => Mode::Full,
            _ => Mode::Off,
        }
    }
}

/// How a frame length reads
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cue {
    #[default]
    Neutral,
    Good,
    Slow,
    Bad,
}

/// The cue for a frame length, judged on the one-decimal value the screen shows
pub fn cue(ms: f32) -> Cue {
    let shown = (ms * 10.0).round() / 10.0;
    if shown <= GOOD_MS {
        Cue::Good
    } else if shown <= SLOW_MS {
        Cue::Slow
    } else {
        Cue::Bad
    }
}

/// The mark that says a slow frame beside its value, for a reader the colour does not reach
pub fn mark(c: Cue) -> &'static str {
    match c {
        Cue::Slow => "!",
        Cue::Bad => "!!",
        Cue::Neutral | Cue::Good => "",
    }
}

/// One row: its label, the rate that follows the label (Compact's first row), the value at the right and its cue
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub label: &'static str,
    pub rate: Option<String>,
    pub value: String,
    pub cue: Cue,
}

/// The room view's two facts: the rooms the man is in, and how many are drawn (None: filtering is off)
#[derive(Clone, Debug, PartialEq)]
pub struct Rooms {
    pub current: Vec<String>,
    pub drawn: Option<usize>,
}

/// What the rows are made from
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub sample: Option<Sample>,
    /// A fixed-step screenshot: dashes, so the picture repeats
    pub steady: bool,
    pub cap: Option<f32>,
    /// The planning floor's index; None when the level has no floors
    pub floor: Option<usize>,
    /// The connection's word and how many players there are
    pub online: Option<(&'static str, usize)>,
    pub rooms: Option<Rooms>,
    /// The recording's or replay's row: its label and its clock
    pub clock: Option<(&'static str, String)>,
}

/// A rate without a needless decimal: 144, 59.9
fn number(v: f32) -> String {
    if (v - v.round()).abs() < 0.05 { format!("{:.0}", v) } else { format!("{v:.1}") }
}

/// A frame time: one decimal under 100 ms, whole from where it would read 100.0
pub fn ms_text(ms: f32) -> String {
    if ms >= 99.95 { format!("{ms:.0} MS") } else { format!("{ms:.1} MS") }
}

/// The rows a mode shows
pub fn lines(mode: Mode, f: &Facts) -> Vec<Line> {
    let row = |label: &'static str, value: String| Line { label, rate: None, value, cue: Cue::Neutral };
    let live = if f.steady { None } else { f.sample };
    let fps = live.map_or("--".to_string(), |s| format!("{:.0}", s.fps));
    // A frame time that is judged: its value and, when it is slow, its colour and mark
    let judged = |label: &'static str, ms: Option<f32>| Line { label, rate: None, value: ms.map_or("-- MS".to_string(), ms_text), cue: ms.map_or(Cue::Neutral, cue) };
    let average = judged("AVERAGE", live.map(|s| s.avg_ms));
    let slowest = judged("SLOWEST", live.map(|s| s.held_ms));
    match mode {
        Mode::Off => Vec::new(),
        Mode::Fps => vec![row("", fps)],
        Mode::Compact => vec![Line { label: "FPS", rate: Some(fps), ..average }, slowest],
        Mode::Full => {
            let mut out = vec![row("FPS", fps)];
            out.extend(f.cap.map(|c| row("FPS LIMIT", number(c))));
            out.extend([average, slowest, row("SCENE DRAW", live.map_or("-- MS".to_string(), |s| ms_text(s.draw_ms)))]);
            out.push(row("PLANNING FLOOR", f.floor.map_or("NONE".to_string(), |i| i.to_string())));
            if let Some((state, players)) = f.online {
                out.extend([row("ONLINE", state.to_string()), row("PLAYERS", players.to_string())]);
            }
            if let Some(r) = &f.rooms {
                let here = if r.current.is_empty() { "NONE".to_string() } else { r.current.join(" ").to_uppercase() };
                out.extend([row("ROOM", here), row("ROOMS DRAWN", r.drawn.map_or("ALL".to_string(), |n| n.to_string()))]);
            }
            out.extend(f.clock.as_ref().map(|(label, clock)| row(label, clock.clone())));
            out
        }
    }
}

/// `m:ss` for a whole number of seconds
pub fn clock_text(secs: f32) -> String {
    let whole = secs.max(0.0) as u32;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// The clock's text: the seconds done, and of how many in a replay
pub fn replay_text(done: f32, all: Option<f32>) -> String {
    all.map_or_else(|| clock_text(done), |all| format!("{}/{}", clock_text(done), clock_text(all)))
}

/// The text cut to `room` units with `..` at its end
pub fn cut_to(text: &str, room: f32, width: &dyn Fn(&str) -> f32) -> String {
    if width(text) <= room {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    for keep in (0..chars.len()).rev() {
        let cut = format!("{}..", chars[..keep].iter().collect::<String>());
        if width(&cut) <= room {
            return cut;
        }
    }
    String::new()
}

/// Each character's offset from the left in a value set in fixed-width digits, and the whole width
/// Every digit takes the width of the widest one (in some of the fonts a 9 is a pixel wider than a zero), and the
/// font's own gap stands between two characters, so that fixed digits are spaced as text drawn whole
pub fn slots(text: &str, width: &dyn Fn(&str) -> f32) -> (Vec<(char, f32)>, f32) {
    let gap = (width("00") - 2.0 * width("0")).max(0.0);
    let digit = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"].iter().map(|d| width(d)).fold(0.0, f32::max);
    let (mut at, mut x) = (Vec::new(), 0.0);
    for c in text.chars() {
        at.push((c, x));
        x += if c.is_ascii_digit() { digit } else { width(&c.to_string()) };
        x += gap;
    }
    let total = if at.is_empty() { 0.0 } else { x - gap };
    (at, total)
}

/// A text to draw: its left edge, its row and its cue's colour
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub text: String,
    pub x: f32,
    pub row: usize,
    pub cue: Cue,
}

/// The texts of `lines` between the edges `left` and `right`
/// Labels stand at `left`, a rate `rate_gap` after its label, values in fixed digits against `right`, and a slow
/// frame's mark ends `mark_gap` left of the widest time's place, whatever the value is
pub fn pieces(lines: &[Line], left: f32, right: f32, rate_gap: f32, mark_gap: f32, width: &dyn Fn(&str) -> f32) -> Vec<Piece> {
    let mut out = Vec::new();
    let fixed = |t: &str| slots(t, width).1;
    let mark_end = right - fixed("00.0 MS") - mark_gap;
    for (row, line) in lines.iter().enumerate() {
        let mut put = |text: String, x: f32, cue: Cue| {
            if !text.is_empty() && text != " " {
                out.push(Piece { text, x, row, cue });
            }
        };
        let after_label = if line.label.is_empty() { left } else { left + width(line.label) + rate_gap };
        put(line.label.to_string(), left, Cue::Neutral);
        if let Some(rate) = &line.rate {
            for (c, dx) in slots(rate, width).0 {
                put(c.to_string(), after_label + dx, Cue::Neutral);
            }
        }
        let value = cut_to(&line.value, right - after_label, &fixed);
        let (at, total) = slots(&value, width);
        for (c, dx) in at {
            put(c.to_string(), right - total + dx, line.cue);
        }
        let mark = mark(line.cue);
        if !mark.is_empty() {
            put(mark.to_string(), mark_end - width(mark), line.cue);
        }
    }
    out
}

/// The F2 dump's first two lines
pub fn dump_head(fps: f32, render_ms: f32) -> Vec<String> {
    let draw = if render_ms > 0.0 { format!("{render_ms:.1} ms") } else { "Unavailable".to_string() };
    vec![format!("Frame rate from last interval   {fps:.0} fps"), format!("Scene draw for this frame       {draw}")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_completes_at_half_a_second_and_gives_the_rate_the_mean_and_the_slowest() {
        let mut w = Window::new();
        w.set_shown(true);
        // 28 frames of 16 ms (0.448 s) is not a window yet
        for _ in 0..28 {
            w.push(0.016, 8.0);
        }
        assert_eq!(w.sample(), None, "no window before half a second");
        // a 100 ms frame takes it past 0.5 s
        w.push(0.100, 12.0);
        let s = w.sample().expect("a completed window");
        let secs = 28.0 * 0.016 + 0.100;
        assert!((s.fps - 29.0 / secs).abs() < 0.01, "{}", s.fps);
        assert!((s.avg_ms - secs / 29.0 * 1000.0).abs() < 0.01, "{}", s.avg_ms);
        assert!((s.slowest_ms - 100.0).abs() < 0.01, "{}", s.slowest_ms);
        assert!((s.draw_ms - (28.0 * 8.0 + 12.0) / 29.0).abs() < 0.01, "{}", s.draw_ms);
    }

    #[test]
    fn a_fast_average_still_shows_the_one_slow_frame_as_the_slowest() {
        let mut w = Window::new();
        w.set_shown(true);
        // 240 fps, with one 120 ms spike
        for _ in 0..100 {
            w.push(1.0 / 240.0, 2.0);
        }
        w.push(0.120, 2.0);
        for _ in 0..30 {
            w.push(1.0 / 240.0, 2.0);
        }
        let s = w.sample().expect("sample");
        assert!(s.slowest_ms >= 119.0, "{}", s.slowest_ms);
        assert_eq!(cue(s.slowest_ms), Cue::Bad);
        assert_eq!(cue(s.avg_ms.min(16.0)), Cue::Good);
    }

    #[test]
    fn the_next_window_starts_from_nothing_and_the_last_sample_stays_until_it_completes() {
        let mut w = Window::new();
        w.set_shown(true);
        for _ in 0..40 {
            w.push(0.0126, 1.0);
        }
        let first = w.sample().expect("sample");
        w.push(0.5, 1.0);
        let second = w.sample().expect("sample");
        assert!((second.slowest_ms - 500.0).abs() < 0.01 && (first.slowest_ms - 12.6).abs() < 0.01);
        w.push(0.010, 1.0);
        assert_eq!(w.sample(), Some(second), "a partial window leaves the shown numbers");
    }

    #[test]
    fn a_readout_switched_off_and_on_again_throws_away_the_partial_window_and_the_sample() {
        let mut w = Window::new();
        w.set_shown(true);
        for _ in 0..40 {
            w.push(0.0126, 1.0);
        }
        assert!(w.sample().is_some());
        w.push(0.2, 1.0);
        w.set_shown(false);
        w.set_shown(true);
        assert_eq!(w.sample(), None);
        // the 0.2 s of before is gone: 0.4 s more is still no window
        for _ in 0..32 {
            w.push(0.0126, 1.0);
        }
        assert_eq!(w.sample(), None);
    }

    #[test]
    fn the_slowest_frame_is_held_for_six_windows_and_the_windows_own_stays_as_it_was() {
        let mut w = Window::new();
        w.set_shown(true);
        let quiet = |w: &mut Window| w.push(0.5, 1.0);
        for _ in 0..40 {
            w.push(0.0126, 1.0);
        }
        // one window with a 120 ms frame in it
        w.push(0.120, 1.0);
        for _ in 0..40 {
            w.push(0.0126, 1.0);
        }
        // that window and five more hold it
        for k in 0..5 {
            for _ in 0..40 {
                w.push(0.0126, 1.0);
            }
            let s = w.sample().expect("sample");
            assert!((s.held_ms - 120.0).abs() < 0.01, "window {k}: {}", s.held_ms);
            assert!((s.slowest_ms - 12.6).abs() < 0.01, "the window's own: {}", s.slowest_ms);
        }
        for _ in 0..40 {
            w.push(0.0126, 1.0);
        }
        assert!((w.sample().expect("sample").held_ms - 12.6).abs() < 0.01, "let go after six");
        // Switched off and on: the held frame is gone
        quiet(&mut w);
        w.set_shown(false);
        w.set_shown(true);
        for _ in 0..40 {
            w.push(0.0126, 1.0);
        }
        assert!((w.sample().expect("sample").held_ms - 12.6).abs() < 0.01);
    }

    fn sample(fps: f32, avg: f32, held: f32, draw: f32) -> Option<Sample> {
        Some(Sample { fps, avg_ms: avg, slowest_ms: 1.0, held_ms: held, draw_ms: draw })
    }

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| format!("{}|{}|{}", l.label, l.rate.as_deref().unwrap_or(""), l.value)).collect()
    }

    #[test]
    fn a_mode_is_read_from_its_name_and_off_shows_nothing() {
        let f = Facts { sample: sample(120.0, 8.3, 8.6, 8.1), ..Facts::default() };
        assert_eq!(MODE_NAMES.map(Mode::from_name), [Mode::Off, Mode::Fps, Mode::Compact, Mode::Full]);
        assert!(lines(Mode::Off, &f).is_empty());
    }

    #[test]
    fn fps_is_the_number_alone_and_compact_is_two_rows() {
        let f = Facts { sample: sample(119.6, 8.3, 8.6, 8.1), cap: Some(144.0), floor: Some(0), ..Facts::default() };
        assert_eq!(text(&lines(Mode::Fps, &f)), ["||120"]);
        assert_eq!(text(&lines(Mode::Compact, &f)), ["FPS|120|8.3 MS", "SLOWEST||8.6 MS"]);
    }

    #[test]
    fn full_is_every_row_label_and_value_with_the_optional_ones_after_the_floor() {
        let plain = Facts { sample: sample(120.0, 8.3, 8.6, 8.1), floor: Some(0), ..Facts::default() };
        let base = ["FPS||120", "AVERAGE||8.3 MS", "SLOWEST||8.6 MS", "SCENE DRAW||8.1 MS", "PLANNING FLOOR||0"];
        assert_eq!(text(&lines(Mode::Full, &plain)), base);
        let limit = Facts { cap: Some(59.9), ..plain.clone() };
        assert_eq!(text(&lines(Mode::Full, &limit))[..3], ["FPS||120", "FPS LIMIT||59.9", "AVERAGE||8.3 MS"]);
        assert_eq!(text(&lines(Mode::Full, &Facts { cap: Some(144.0), ..plain.clone() }))[1], "FPS LIMIT||144");
        let online = Facts { online: Some(("CONNECTED", 8)), ..plain.clone() };
        assert_eq!(text(&lines(Mode::Full, &online))[5..], ["ONLINE||CONNECTED", "PLAYERS||8"]);
        let room = |current: &[&str], drawn| Facts { rooms: Some(Rooms { current: current.iter().map(|s| s.to_string()).collect(), drawn }), ..plain.clone() };
        assert_eq!(text(&lines(Mode::Full, &room(&["12"], Some(7))))[5..], ["ROOM||12", "ROOMS DRAWN||7"]);
        assert_eq!(text(&lines(Mode::Full, &room(&["12", "14"], None)))[5..], ["ROOM||12 14", "ROOMS DRAWN||ALL"]);
        assert_eq!(text(&lines(Mode::Full, &room(&[], Some(3))))[5..], ["ROOM||NONE", "ROOMS DRAWN||3"]);
        let replay = Facts { clock: Some(("REPLAY", replay_text(18.4, Some(65.0)))), ..plain.clone() };
        assert_eq!(text(&lines(Mode::Full, &replay))[5..], ["REPLAY||0:18/1:05"]);
        assert_eq!(replay_text(18.4, None), "0:18");
        let all = Facts { cap: Some(144.0), floor: None, online: Some(("LOST", 2)), rooms: room(&["3"], Some(2)).rooms, clock: Some(("RECORDING", "0:18".into())), ..plain.clone() };
        let labels: Vec<&str> = lines(Mode::Full, &all).iter().map(|l| l.label).collect();
        assert_eq!(labels, ["FPS", "FPS LIMIT", "AVERAGE", "SLOWEST", "SCENE DRAW", "PLANNING FLOOR", "ONLINE", "PLAYERS", "ROOM", "ROOMS DRAWN", "RECORDING"]);
        assert_eq!(lines(Mode::Full, &all)[5].value, "NONE");
    }

    #[test]
    fn before_a_window_and_in_a_steady_picture_the_numbers_are_dashes_with_no_mark() {
        for f in [Facts::default(), Facts { sample: sample(10.0, 100.0, 100.0, 9.0), steady: true, ..Facts::default() }] {
            assert_eq!(text(&lines(Mode::Compact, &f)), ["FPS|--|-- MS", "SLOWEST||-- MS"]);
            assert_eq!(text(&lines(Mode::Full, &f))[..4], ["FPS||--", "AVERAGE||-- MS", "SLOWEST||-- MS", "SCENE DRAW||-- MS"]);
            assert!(lines(Mode::Full, &f).iter().all(|l| l.cue == Cue::Neutral));
        }
    }

    #[test]
    fn times_have_one_decimal_under_100_ms_and_none_from_there() {
        assert_eq!(ms_text(8.3), "8.3 MS");
        assert_eq!(ms_text(99.94), "99.9 MS");
        assert_eq!(ms_text(99.96), "100 MS");
        assert_eq!(ms_text(120.2), "120 MS");
    }

    #[test]
    fn slow_frames_are_marked_at_16_8_and_33_4_ms_and_only_average_and_slowest_are() {
        for (ms, cue_is, mark_is) in [(16.7, Cue::Good, ""), (16.8, Cue::Slow, "!"), (33.3, Cue::Slow, "!"), (33.4, Cue::Bad, "!!")] {
            assert_eq!((cue(ms), mark(cue(ms))), (cue_is, mark_is), "{ms}");
            let f = Facts { sample: sample(30.0, ms, ms, ms), cap: Some(30.0), floor: Some(0), ..Facts::default() };
            let marked: Vec<(&str, Cue)> = lines(Mode::Full, &f).iter().filter(|l| l.cue != Cue::Neutral).map(|l| (l.label, l.cue)).collect();
            assert_eq!(marked, [("AVERAGE", cue_is), ("SLOWEST", cue_is)]);
            let compact: Vec<Cue> = lines(Mode::Compact, &f).iter().map(|l| l.cue).collect();
            assert_eq!(compact, [cue_is, cue_is]);
            assert!(lines(Mode::Fps, &f).iter().all(|l| l.cue == Cue::Neutral), "none in FPS mode");
        }
        assert_eq!(mark(Cue::Neutral), "");
    }

    /// A font as the game's are: each glyph its own width, one pixel between two
    fn font(t: &str) -> f32 {
        let n = t.chars().count() as f32;
        t.chars().map(|c| match c { '1' => 3.0, '.' | '!' => 2.0, _ => 6.0 }).sum::<f32>() + (n - 1.0).max(0.0)
    }

    #[test]
    fn a_value_in_fixed_digits_is_as_wide_as_the_same_text_drawn_whole() {
        assert_eq!(slots("00.0 MS", &font).1, font("00.0 MS"));
        assert_eq!(slots("11.1 MS", &font).1, font("00.0 MS"), "every digit the widest one's width");
        let wide_nine = |t: &str| font(t) + t.matches('9').count() as f32;
        assert_eq!(slots("00", &wide_nine).1, slots("99", &wide_nine).1);
        assert_eq!(slots("00", &wide_nine).1, wide_nine("99"), "room for the widest");
        assert_eq!(slots("8.3", &font).0[1], ('.', font("0") + 1.0), "the font's gap is between them");
        assert_eq!(slots("", &font).1, 0.0);
    }

    #[test]
    fn the_right_edge_and_the_marks_place_do_not_move_with_the_value() {
        let (left, right) = (10.0, 200.0);
        let mut marks = Vec::new();
        for ms in [1.1, 8.3, 41.0, 120.0] {
            let f = Facts { sample: sample(9.0, ms, ms, ms), ..Facts::default() };
            let p = pieces(&lines(Mode::Compact, &f), left, right, 6.0, 4.0, &font);
            let row: Vec<&Piece> = p.iter().filter(|p| p.row == 1).collect();
            assert_eq!(row[0], &Piece { text: "SLOWEST".into(), x: left, row: 1, cue: Cue::Neutral });
            let last = row.iter().max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
            assert_eq!((last.text.as_str(), last.x + font("S")), ("S", right), "{ms}");
            marks.extend(row.iter().filter(|p| p.text.starts_with('!')).map(|p| p.x + font(&p.text)));
        }
        let edge = right - font("00.0 MS") - 4.0;
        assert_eq!(marks, [edge, edge], "41.0 and 120");
    }

    #[test]
    fn the_rate_follows_its_label_so_nothing_moves_from_99_to_100() {
        let at = |fps: f32| {
            let f = Facts { sample: sample(fps, 8.0, 8.0, 8.0), ..Facts::default() };
            pieces(&lines(Mode::Compact, &f), 10.0, 200.0, 6.0, 4.0, &font).into_iter().filter(|p| p.row == 0 && p.x < 100.0).map(|p| (p.text, p.x)).collect::<Vec<_>>()
        };
        assert_eq!(at(99.0)[0], at(100.0)[0]);
        assert_eq!(at(99.0)[1].1, at(100.0)[1].1, "the first digit starts where it did");
        assert_eq!(at(100.0)[0], ("FPS".to_string(), 10.0));
        assert_eq!(at(100.0)[1], ("1".to_string(), 10.0 + font("FPS") + 6.0));
        assert_eq!(at(100.0)[2].1, 10.0 + font("FPS") + 6.0 + font("0") + 1.0);
    }

    #[test]
    fn a_word_value_too_wide_is_cut() {
        let f = Facts { clock: Some(("REPLAY", "12:34/56:78".into())), ..Facts::default() };
        let p = pieces(&lines(Mode::Full, &f), 0.0, 90.0, 6.0, 4.0, &font);
        let value: String = p.iter().filter(|p| p.row == 5 && p.x > 0.0).map(|p| p.text.as_str()).collect();
        assert!(value.ends_with("..") && value.len() < 11, "{value}");
        assert!(p.iter().filter(|p| p.row == 5 && p.text != "REPLAY").all(|p| p.x >= font("REPLAY") + 6.0));
    }

    #[test]
    fn digits_take_one_width_and_the_rest_their_own() {
        let w = |t: &str| t.chars().map(|c| match c { '1' => 3.0, '0' => 6.0, '.' => 2.0, _ => 5.0 }).sum::<f32>();
        let (at, total) = slots("1.0", &w);
        assert_eq!(at, vec![('1', 0.0), ('.', 6.0), ('0', 8.0)]);
        assert_eq!(total, 14.0);
        let (_, a) = slots("111", &w);
        let (_, b) = slots("000", &w);
        assert_eq!(a, b, "same digits count, same width");
    }

    #[test]
    fn a_long_row_is_cut_with_two_dots_to_fit() {
        let w = |t: &str| t.chars().count() as f32;
        assert_eq!(cut_to("short", 10.0, &w), "short");
        assert_eq!(cut_to("a very long row", 8.0, &w), "a very..");
    }

    #[test]
    fn the_dump_head_gives_the_rate_and_the_scene_draw_and_unavailable_without_a_hud() {
        assert_eq!(dump_head(58.1, 9.43), vec!["Frame rate from last interval   58 fps".to_string(), "Scene draw for this frame       9.4 ms".to_string()]);
        assert_eq!(dump_head(58.1, 0.0)[1], "Scene draw for this frame       Unavailable");
    }
}
