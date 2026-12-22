//! The performance readout: frame rate, frame time, slowest frame and scene draw time, taken over
//! half-second windows of real frame intervals, and the rows the HUD shows them in. Pure
//! bookkeeping and text, with no window; display only.

/// A window is complete once its frame intervals add up to this many seconds
pub const WINDOW_SECS: f32 = 0.5;
/// The frame lengths the colours and words are drawn at: 60 fps and 30 fps
pub const GOOD_MS: f32 = 16.7;
pub const SLOW_MS: f32 = 33.3;

/// The panel's colours: the dark backing, the labels and notes, the plain values and the three cues
pub const BACK: [f32; 4] = [0.07, 0.08, 0.09, 0.92];
pub const LABEL: [f32; 3] = [0.85, 0.87, 0.89];
pub const INK: [f32; 3] = [0.96, 0.96, 0.96];
pub const GOOD: [f32; 3] = [0.40, 0.88, 0.50];
pub const SLOW: [f32; 3] = [0.98, 0.78, 0.27];
pub const BAD: [f32; 3] = [1.0, 0.50, 0.47];

/// What one completed window says
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub fps: f32,
    pub avg_ms: f32,
    pub slowest_ms: f32,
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
            self.sample = Some(Sample { fps: n / self.span, avg_ms: self.span / n * 1000.0, slowest_ms: self.slowest, draw_ms: self.draw_sum / n });
            self.gather_again();
        }
    }

    /// Whether the readout is on screen; a window gathered while it was off is thrown away when it
    /// comes on
    pub fn set_shown(&mut self, shown: bool) {
        if shown && !self.shown {
            self.gather_again();
            self.sample = None;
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

/// How a frame length reads: the colour and the words carry the same cue
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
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

/// The words for a cue
pub fn cue_words(c: Cue) -> &'static str {
    match c {
        Cue::Neutral => "",
        Cue::Good => "60 fps or better",
        Cue::Slow => "Below 60 fps",
        Cue::Bad => "Below 30 fps",
    }
}

/// The note on the frame rate row when a cap is set
pub fn cap_note(cap: Option<f32>) -> String {
    cap.map_or(String::new(), |c| format!("(cap {})", number(c)))
}

/// The rows that are always there: the rate, the frame time, the slowest frame, the scene draw and the floor
pub const BASE_ROWS: usize = 5;

/// One line of the panel
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub value: String,
    pub note: String,
    pub cue: Cue,
    /// A number in fixed-width digits, right-aligned; else words, set from the left
    pub numeric: bool,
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
    pub online: Option<String>,
    pub rooms: Option<String>,
    /// The recording's or replay's row: its label and its clock
    pub clock: Option<(&'static str, String)>,
}

/// A rate without a needless decimal: 144, 59.9
fn number(v: f32) -> String {
    if (v - v.round()).abs() < 0.05 { format!("{:.0}", v) } else { format!("{v:.1}") }
}

pub fn rows(f: &Facts) -> Vec<Row> {
    let row = |label: &'static str, value: String, note: String, cue: Cue, numeric: bool| Row { label, value, note, cue, numeric };
    let mut out = Vec::new();
    let cap_note = cap_note(f.cap);
    let timing = |label: &'static str, shown: Option<(String, String, Cue)>, numeric_dash: &str| match shown {
        Some((v, n, c)) => row(label, v, n, c, true),
        None => row(label, numeric_dash.to_string(), String::new(), Cue::Neutral, true),
    };
    let live = if f.steady { None } else { f.sample };
    let waiting = |unit: &str| if f.steady { format!("-- {unit}") } else { "Measuring...".to_string() };
    out.push(timing("Frame rate", live.map(|s| (format!("{:.0} fps", s.fps), cap_note.clone(), Cue::Neutral)), &waiting("fps")));
    // A rate the player capped below 60 reads amber for its frame time; the note says why
    let capped_low = f.cap.is_some_and(|c| c < 60.0);
    let timed = |ms: f32| {
        let c = cue(ms);
        let mut note = cue_words(c).to_string();
        if c != Cue::Good && capped_low {
            note = format!("{note} (your cap is {})", number(f.cap.unwrap_or(0.0)));
        }
        (format!("{ms:.1} ms"), note, c)
    };
    out.push(timing("Frame time", live.map(|s| timed(s.avg_ms)), &waiting("ms")));
    out.push(timing("Slowest frame", live.map(|s| timed(s.slowest_ms)), &waiting("ms")));
    out.push(timing("Scene draw", live.map(|s| (format!("{:.1} ms", s.draw_ms), String::new(), Cue::Neutral)), &waiting("ms")));
    out.push(row("Planning floor", f.floor.map_or("Unavailable".to_string(), |i| i.to_string()), String::new(), Cue::Neutral, f.floor.is_some()));
    if let Some(o) = &f.online {
        out.push(row("Online", o.clone(), String::new(), Cue::Neutral, false));
    }
    if let Some(r) = &f.rooms {
        out.push(row("Rooms", r.clone(), String::new(), Cue::Neutral, false));
    }
    if let Some((label, c)) = &f.clock {
        out.push(row(label, c.clone(), String::new(), Cue::Neutral, false));
    }
    out
}

/// `m:ss` for a whole number of seconds
pub fn clock_text(secs: f32) -> String {
    let whole = secs.max(0.0) as u32;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// The online row's words
pub fn online_text(state: &str, active: usize) -> String {
    format!("{state} / {active} active player{}", if active == 1 { "" } else { "s" })
}

/// The rooms row's words: the room the man is in, and how many are drawn (None: filtering is off)
pub fn rooms_text(current: &[&str], drawn: Option<usize>) -> String {
    let here = if current.is_empty() { "no room".to_string() } else { format!("room {}", current.join(" ")) };
    match drawn {
        Some(n) => format!("In {here} / {n} drawn"),
        None => format!("Room filtering off / in {here}"),
    }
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

/// Each character's offset from the left in a value set in fixed-width digits, and the whole
/// width: every digit takes the width of the widest, a zero
pub fn slots(text: &str, width: &dyn Fn(&str) -> f32) -> (Vec<(char, f32)>, f32) {
    let digit = width("0");
    let (mut at, mut x) = (Vec::new(), 0.0);
    for c in text.chars() {
        at.push((c, x));
        x += if c.is_ascii_digit() { digit } else { width(&c.to_string()) };
    }
    (at, x)
}

/// Where the panel's columns stand, in units from its left edge
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// Where the values start (the words rows are set from here)
    pub value_x: f32,
    /// The right edge of the numeric values
    pub num_edge: f32,
    /// Where the notes start; None when they do not fit the room and are left off
    pub note_x: Option<f32>,
    pub width: f32,
}

/// The panel's columns: the labels' column, the values (numbers in fixed-width digits, `num` their
/// width, words in `text`), then the notes when the whole fits in `room`
pub fn geometry(rows: &[Row], label: &dyn Fn(&str) -> f32, num: &dyn Fn(&str) -> f32, text: &dyn Fn(&str) -> f32, gap: f32, room: f32) -> Geometry {
    let widest = |f: &dyn Fn(&Row) -> f32| rows.iter().map(f).fold(0.0, f32::max);
    let value_x = widest(&|r| label(r.label)) + gap;
    let numbers = widest(&|r| if r.numeric { slots(&r.value, num).1 } else { 0.0 });
    let num_edge = value_x + numbers;
    let words = widest(&|r| if r.numeric { 0.0 } else { value_x + text(&r.value) });
    let notes = widest(&|r| text(&r.note));
    let with_notes = num_edge + gap + notes;
    if notes > 0.0 && with_notes.max(words) <= room {
        Geometry { value_x, num_edge, note_x: Some(num_edge + gap), width: with_notes.max(words) }
    } else {
        Geometry { value_x, num_edge, note_x: None, width: num_edge.max(words).min(room.max(num_edge)) }
    }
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
    fn the_colour_classes_change_at_16_7_and_33_3_ms_on_the_displayed_value() {
        assert_eq!(cue(16.0), Cue::Good);
        assert_eq!(cue(16.7), Cue::Good);
        assert_eq!(cue(16.74), Cue::Good, "shows as 16.7");
        assert_eq!(cue(16.76), Cue::Slow, "shows as 16.8");
        assert_eq!(cue(33.3), Cue::Slow);
        assert_eq!(cue(33.34), Cue::Slow);
        assert_eq!(cue(33.36), Cue::Bad);
        assert_eq!(cue(120.0), Cue::Bad);
        assert_eq!(cue_words(Cue::Good), "60 fps or better");
        assert_eq!(cue_words(Cue::Slow), "Below 60 fps");
        assert_eq!(cue_words(Cue::Bad), "Below 30 fps");
    }

    #[test]
    fn the_cap_note_names_the_cap_and_is_empty_without_one() {
        assert_eq!(cap_note(None), "");
        assert_eq!(cap_note(Some(144.0)), "(cap 144)");
        assert_eq!(cap_note(Some(30.0)), "(cap 30)");
        assert_eq!(cap_note(Some(59.9)), "(cap 59.9)");
    }

    fn sample(fps: f32, avg: f32, slow: f32, draw: f32) -> Option<Sample> {
        Some(Sample { fps, avg_ms: avg, slowest_ms: slow, draw_ms: draw })
    }

    fn text(r: &[Row]) -> Vec<String> {
        r.iter().map(|r| format!("{}|{}|{}|{:?}", r.label, r.value, r.note, r.cue)).collect()
    }

    #[test]
    fn the_timing_rows_read_in_plain_words_with_whole_rates_and_one_decimal_times() {
        let f = Facts { sample: sample(58.1, 17.2, 41.04, 9.43), floor: Some(2), ..Facts::default() };
        assert_eq!(text(&rows(&f)), vec![
            "Frame rate|58 fps||Neutral",
            "Frame time|17.2 ms|Below 60 fps|Slow",
            "Slowest frame|41.0 ms|Below 30 fps|Bad",
            "Scene draw|9.4 ms||Neutral",
            "Planning floor|2||Neutral",
        ]);
    }

    #[test]
    fn a_rate_held_at_a_cap_shows_the_cap_and_a_30_fps_cap_explains_its_amber() {
        let f = Facts { sample: sample(143.6, 6.9, 7.4, 2.0), cap: Some(144.0), floor: Some(0), ..Facts::default() };
        let r = rows(&f);
        assert_eq!(r[0].value, "144 fps");
        assert_eq!(r[0].note, "(cap 144)");
        assert_eq!(r[0].cue, Cue::Neutral, "a rate at its cap is never a problem");
        assert_eq!(r[1].cue, Cue::Good);
        let f = Facts { sample: sample(30.0, 33.3, 34.0, 2.0), cap: Some(30.0), floor: Some(0), ..Facts::default() };
        let r = rows(&f);
        assert_eq!(r[0].note, "(cap 30)");
        assert_eq!(r[1].cue, Cue::Slow);
        assert_eq!(r[1].note, "Below 60 fps (your cap is 30)");
    }

    #[test]
    fn before_a_window_the_timing_rows_say_measuring_and_a_steady_picture_shows_dashes() {
        let f = Facts { floor: None, ..Facts::default() };
        assert_eq!(text(&rows(&f)), vec![
            "Frame rate|Measuring...||Neutral",
            "Frame time|Measuring...||Neutral",
            "Slowest frame|Measuring...||Neutral",
            "Scene draw|Measuring...||Neutral",
            "Planning floor|Unavailable||Neutral",
        ]);
        let f = Facts { sample: sample(58.0, 99.0, 99.0, 9.0), steady: true, floor: Some(1), ..Facts::default() };
        assert_eq!(text(&rows(&f)), vec![
            "Frame rate|-- fps||Neutral",
            "Frame time|-- ms||Neutral",
            "Slowest frame|-- ms||Neutral",
            "Scene draw|-- ms||Neutral",
            "Planning floor|1||Neutral",
        ]);
    }

    #[test]
    fn the_optional_rows_come_after_the_floor_in_the_order_online_rooms_clock() {
        let f = Facts { floor: Some(0), online: Some(online_text("Connected", 8)), rooms: Some(rooms_text(&["12"], Some(7))), clock: Some(("Replay", format!("{} / {}", clock_text(18.4), clock_text(65.0)))), ..Facts::default() };
        let r = rows(&f);
        let labels: Vec<&str> = r.iter().map(|r| r.label).collect();
        assert_eq!(labels, ["Frame rate", "Frame time", "Slowest frame", "Scene draw", "Planning floor", "Online", "Rooms", "Replay"]);
        assert_eq!(r[5].value, "Connected / 8 active players");
        assert_eq!(r[6].value, "In room 12 / 7 drawn");
        assert_eq!(r[7].value, "0:18 / 1:05");
        assert!(!r[5].numeric && !r[6].numeric && !r[7].numeric && r[0].numeric);
        assert_eq!(online_text("Connecting", 1), "Connecting / 1 active player");
        assert_eq!(rooms_text(&["12"], None), "Room filtering off / in room 12");
        assert_eq!(rooms_text(&[], Some(3)), "In no room / 3 drawn");
        assert_eq!(clock_text(0.0), "0:00");
        assert_eq!(clock_text(3725.0), "62:05");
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
    fn the_columns_line_up_and_the_notes_are_left_off_when_they_do_not_fit() {
        let w = |t: &str| t.chars().count() as f32;
        let f = Facts { sample: sample(58.0, 17.2, 41.0, 9.4), floor: Some(2), online: Some(online_text("Connected", 8)), ..Facts::default() };
        let r = rows(&f);
        let g = geometry(&r, &w, &w, &w, 2.0, 100.0);
        // "Planning floor" is the longest label (14), "Scene draw" etc. shorter
        assert_eq!(g.value_x, 16.0);
        assert_eq!(g.num_edge, 16.0 + 7.0, "\"41.0 ms\" and \"17.2 ms\" are the widest numbers: 7");
        assert_eq!(g.note_x, Some(g.num_edge + 2.0));
        assert!(g.width >= 16.0 + w("Connected / 8 active players"), "the words row fits: {}", g.width);
        let tight = geometry(&r, &w, &w, &w, 2.0, 30.0);
        assert_eq!(tight.note_x, None);
        assert!(tight.width <= 30.0 || tight.width <= tight.num_edge);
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
