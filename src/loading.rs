//! The loading screen a single-player mission shows between the plan and the action: drawn before
//! the level is read, and left up for as long as the read takes (no bar, no timer, no least
//! time); its logo turns meanwhile (`logo_frame`), the screen redrawn between the load's steps. The background is plain black; over it the game's laurel logo, the framed panel, five
//! headers and, from the mission's briefing, its operation, location, date and time, and its
//! objectives. All of it is laid out on the original's 640x480 grid (centred, never stretched).

use crate::mission::Difficulty;
use crate::shell::assets::Assets;
use crate::shell::debrief::{briefing_keys, objective_texts, shown_name};
use crate::shell::tables::Tables;
use crate::shell::Draw;
use crate::strip::Measure;

/// The logo's mask: a soft white disc the original blends in black (RSC_BLACK) at (320, 126), over
/// the background picture, which is black in effect (its file is a one-pixel stub). It darkens a
/// disc of black and shows nothing, so it is not drawn.
pub const LOGO_MASK: &str = "r6_logo_mask";

/// The spinning logo: 12 frames of 100x85 stacked in one strip (the colour key clear), its top
/// left on the grid, a frame every 100 ms, in order and round again for as long as the level loads
pub const LOGO: &str = "mpload_r6silver";
pub const LOGO_FRAMES: u32 = 12;
pub const LOGO_SIZE: [f32; 2] = [100.0, 85.0];
pub const LOGO_AT: [f32; 2] = [270.0, 84.0];
pub const LOGO_FRAME_MS: u128 = 100;

/// The logo's frame after this long on screen: it starts on the strip's first and turns a frame every `LOGO_FRAME_MS`
pub fn logo_frame(elapsed: std::time::Duration) -> u32 {
    ((elapsed.as_millis() / LOGO_FRAME_MS) % LOGO_FRAMES as u128) as u32
}

/// The logo's rectangle in its strip's pixels (x, y, w, h) for a frame: frames are stacked top to bottom
pub fn logo_source(frame: u32) -> [f32; 4] {
    [0.0, (frame % LOGO_FRAMES) as f32 * LOGO_SIZE[1], LOGO_SIZE[0], LOGO_SIZE[1]]
}

/// The framed panel's art, and its top left: where the headers' table starts
pub const PANEL: &str = "sp_load_objectives_bg";
pub const PANEL_AT: [f32; 2] = [157.0, 194.0];

/// The headers' keys in the string table, in order: the tab over the objectives, then the labels
/// of the four rows
pub const HEADERS: [&str; 5] = ["LOAD_SP_OBJECTIVES", "LOAD_SP_OPERATION", "LOAD_SP_LOCATION", "LOAD_SP_DATE", "LOAD_SP_TIME"];
pub const HEADER_COLOUR: &str = "RSC_LOADING_HEADERS";
pub const TEXT_COLOUR: &str = "RSC_LOADING_TEXT";

/// Where each header is centred, in grid units (the objectives tab, then the four labels)
pub const HEADER_CENTRES: [[f32; 2]; 5] = [[320.0, 207.0], [209.0, 316.0], [209.0, 344.0], [209.0, 372.0], [209.0, 400.0]];

/// The headers' font, the four values' font, and the objectives' (the last measured from a
/// picture of the original)
pub const SMALL_FONT: &str = "OCRB10";
pub const VALUE_FONT: &str = "OCRA16_A";
pub const OBJECTIVES_FONT: &str = "OCRB12";

/// The four values' left edge, the width a value is cut to (from its end, no ellipsis), and the
/// heights their lines are centred on
pub const VALUE_X: f32 = 254.0;
pub const VALUE_WIDTH: f32 = 208.0;
pub const VALUE_ROWS: [f32; 4] = [318.0, 346.0, 374.0, 402.0];

/// The objectives' box: its left, the height its first line is centred on, its width and the
/// height of a line
pub const OBJECTIVES_AT: [f32; 2] = [188.0, 234.0];
pub const OBJECTIVES_WIDTH: f32 = 274.0;
pub const LINE_HEIGHT: f32 = 14.0;

/// What the mission's own files say: the four values of its record (none when the mission has
/// none: the rows stay blank) and its objectives
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub record: Option<Record>,
    pub objectives: Vec<String>,
}

/// A mission's operation, location, date and time, as the string table words them
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub operation: String,
    pub location: String,
    pub date: String,
    pub time: String,
}

impl Record {
    pub fn values(&self) -> [&str; 4] {
        [&self.operation, &self.location, &self.date, &self.time]
    }
}

/// The objectives' lines: one objective stands as it is, several are numbered "1. text"
pub fn numbered(objectives: &[String]) -> Vec<String> {
    match objectives {
        [one] => vec![one.clone()],
        many => many.iter().enumerate().map(|(i, o)| format!("{}. {o}", i + 1)).collect(),
    }
}

/// A text cut from its end until it is no wider than `width` (no ellipsis)
pub fn cut_to(m: &dyn Measure, font: &str, text: &str, width: f32) -> String {
    let mut s = text.to_string();
    while !s.is_empty() && m.width(font, &s) > width {
        s.pop();
    }
    s
}

/// A text broken into lines no wider than `width` at word ends (a word wider than that stands alone)
pub fn wrap(m: &dyn Measure, font: &str, text: &str, width: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if m.width(font, &format!("{l} {word}")) <= width => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

/// What the mission's files give the screen. `mission` is the mission file's name as the game is
/// started with it (`cl09_tht`); without one, or one with no briefing, the rows stay blank.
pub fn facts(assets: &Assets, tables: &Tables, mission: Option<&str>, difficulty: Difficulty, course: bool) -> Facts {
    let Some(mission) = mission.filter(|m| !m.is_empty()) else { return Facts::default() };
    let record = briefing_keys(assets, mission).map(|[name, location, date, time]| Record {
        // The operation is the briefing's name without its first word ("Generic Terrorist Hunt"
        // is "TERRORIST HUNT"), a training course's the whole name; every value is in capitals
        operation: shown_name(&tables.text(&name), course).to_uppercase(),
        location: tables.text(&location).to_uppercase(),
        date: tables.text(&date).to_uppercase(),
        time: tables.text(&time).to_uppercase(),
    });
    let objectives = objective_texts(assets, tables, mission, difficulty);
    Facts { record, objectives }
}

/// The screen as a draw list on the 640x480 grid (the background is the frame's own black), the
/// logo showing `frame` of its strip
pub fn draws(f: &Facts, tables: &Tables, assets: &Assets, frame: u32) -> Vec<Draw> {
    let mut out = Vec::new();
    out.push(Draw::Bitmap { name: PANEL.to_string(), frame: 0, frames: 1, x: PANEL_AT[0], y: PANEL_AT[1], src: None, size: None, alpha: 1.0 });
    let headers = tables.colour(Some(HEADER_COLOUR));
    for (key, [cx, cy]) in HEADERS.iter().zip(HEADER_CENTRES) {
        let text = tables.text(key);
        let [x, y] = centred_on(assets, SMALL_FONT, &text, [cx, cy]);
        out.push(Draw::Text { font: SMALL_FONT.to_string(), gap: None, text, x, y, colour: headers });
    }
    let colour = tables.colour(Some(TEXT_COLOUR));
    if let Some(r) = &f.record {
        for (value, top) in r.values().into_iter().zip(VALUE_ROWS) {
            let y = top - (assets.height(VALUE_FONT) / 2.0).floor();
            let text = cut_to(assets, VALUE_FONT, value, VALUE_WIDTH);
            out.push(Draw::Text { font: VALUE_FONT.to_string(), gap: None, text, x: VALUE_X, y, colour });
        }
    }
    let lines = f.objectives.is_empty().then(Vec::new).unwrap_or_else(|| numbered(&f.objectives));
    let mut y = OBJECTIVES_AT[1] - (assets.height(OBJECTIVES_FONT) / 2.0).floor();
    for line in lines.iter().flat_map(|l| wrap(assets, OBJECTIVES_FONT, l, OBJECTIVES_WIDTH)) {
        out.push(Draw::Text { font: OBJECTIVES_FONT.to_string(), gap: None, text: line, x: OBJECTIVES_AT[0], y, colour });
        y += LINE_HEIGHT;
    }
    // The original makes the logo last, so it is drawn over the rest
    out.push(Draw::Bitmap { name: LOGO.to_string(), frame: frame % LOGO_FRAMES, frames: LOGO_FRAMES, x: LOGO_AT[0], y: LOGO_AT[1], src: None, size: None, alpha: 1.0 });
    out
}

/// Where the line that a map is being made is centred, in grid units: under the panel
pub const PREPARING_AT: [f32; 2] = [320.0, 440.0];

/// The line a map's first making adds to the screen, `percent` of it done
pub fn preparing_line(assets: &Assets, tables: &Tables, percent: u8) -> Draw {
    let text = format!("Preparing the map, first time only: {percent}%");
    let [x, y] = centred_on(assets, OBJECTIVES_FONT, &text, PREPARING_AT);
    Draw::Text { font: OBJECTIVES_FONT.to_string(), gap: None, text, x, y, colour: tables.colour(Some(TEXT_COLOUR)) }
}

/// Where a line of text goes to be centred on a point, in whole units
fn centred_on(m: &dyn Measure, font: &str, text: &str, centre: [f32; 2]) -> [f32; 2] {
    [(centre[0] - (m.width(font, text) / 2.0).floor()).round(), (centre[1] - (m.height(font) / 2.0).floor()).round()]
}

/// The mission and difficulty a start line names (`--mission cl09_tht --difficulty hard`)
pub fn mission_in(words: &[String]) -> (Option<String>, Difficulty) {
    let after = |flag: &str| words.iter().position(|w| w == flag).and_then(|i| words.get(i + 1)).cloned();
    (after("--mission"), after("--difficulty").and_then(|d| Difficulty::parse(&d)).unwrap_or_default())
}

/// The file a game just started writes when its loading screen is up in its own window, which
/// the shell's window waits for before it goes: its name is in the environment
pub const HANDOFF_ENV: &str = "RR_LOADING_HANDOFF";

/// How long the shell's window waits for the game's, at the most
pub const HANDOFF_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Where a hand-off's marker file goes: one per shell process
pub fn handoff_file(pid: u32) -> std::path::PathBuf {
    let dir = crate::portable::temp_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("rr-loading-{pid}"))
}

/// Whether the shell's window is done: the game's is up (its marker file is there), the game has
/// ended, or the wait has run out
pub fn handoff_over(marker_exists: bool, game_ended: bool, waited: std::time::Duration) -> bool {
    marker_exists || game_ended || waited >= HANDOFF_WAIT
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datapath::DataPath;

    fn empty() -> (Assets, Tables, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let dp = DataPath::plain(dir.path());
        let tables = Tables::load(&dp);
        (Assets::new(dp), tables, dir)
    }

    fn texts(d: &[Draw]) -> Vec<(&str, f32, f32)> {
        d.iter().filter_map(|d| match d {
            Draw::Text { text, x, y, .. } => Some((text.as_str(), *x, *y)),
            _ => None,
        }).collect()
    }

    #[test]
    fn several_objectives_are_numbered_and_one_stands_alone() {
        let one = vec!["Neutralize all terrorists".to_string()];
        assert_eq!(numbered(&one), ["Neutralize all terrorists"]);
        let two = vec!["Rescue the hostages".to_string(), "Disarm the bomb".to_string()];
        assert_eq!(numbered(&two), ["1. Rescue the hostages", "2. Disarm the bomb"]);
        assert!(numbered(&[]).is_empty());
    }

    #[test]
    fn the_first_making_of_a_map_is_told_in_one_line_centred_under_the_panel() {
        let (assets, tables, _dir) = empty();
        let Draw::Text { font, text, x, y, .. } = preparing_line(&assets, &tables, 40) else { panic!("a line of text") };
        assert_eq!((font.as_str(), text.as_str()), (OBJECTIVES_FONT, "Preparing the map, first time only: 40%"));
        assert!((x + assets.width(OBJECTIVES_FONT, &text) / 2.0 - PREPARING_AT[0]).abs() <= 1.0);
        assert!((y + assets.height(OBJECTIVES_FONT) / 2.0 - PREPARING_AT[1]).abs() <= 1.0);
    }

    #[test]
    fn long_objectives_wrap_inside_the_box() {
        struct Eight;
        impl Measure for Eight {
            fn width(&self, _: &str, text: &str) -> f32 {
                text.chars().count() as f32 * 8.0
            }
            fn height(&self, _: &str) -> f32 {
                11.0
            }
        }
        // 274 units hold 34 characters of 8
        let lines = wrap(&Eight, OBJECTIVES_FONT, "Rescue all of the hostages and bring them to the extraction zone", OBJECTIVES_WIDTH);
        assert_eq!(lines, ["Rescue all of the hostages and", "bring them to the extraction zone"]);
        assert!(lines.iter().all(|l| Eight.width("", l) <= OBJECTIVES_WIDTH));
    }

    #[test]
    fn the_layout_is_the_grids_and_the_logo_is_centred_on_its_point() {
        let (assets, tables, _dir) = empty();
        let facts = Facts { record: Some(Record { operation: "A".into(), location: "B".into(), date: "C".into(), time: "D".into() }), objectives: vec!["One".into(), "Two".into()] };
        let d = draws(&facts, &tables, &assets, 0);
        // The panel, then the five headers, the four values and the objectives
        assert!(matches!(&d[0], Draw::Bitmap { name, x, y, .. } if name == PANEL && [*x, *y] == PANEL_AT));
        let t = texts(&d);
        assert_eq!(t.len(), 5 + 4 + 2);
        // The values start at the box's left and are centred on their rows' heights
        for (i, v) in ["A", "B", "C", "D"].iter().enumerate() {
            let (_, x, y) = t[5 + i];
            assert_eq!(t[5 + i].0, *v);
            assert_eq!(x, VALUE_X);
            assert!((y + assets.height(VALUE_FONT) / 2.0 - VALUE_ROWS[i]).abs() <= 1.0, "row {i} at {y}");
        }
        // The objectives go down the box 14 units a line, the first centred on its height
        let first = OBJECTIVES_AT[1] - (assets.height(OBJECTIVES_FONT) / 2.0).floor();
        assert_eq!((t[9].0, t[9].1, t[9].2), ("1. One", OBJECTIVES_AT[0], first));
        assert_eq!((t[10].0, t[10].2), ("2. Two", first + LINE_HEIGHT));
    }

    #[test]
    fn the_logo_turns_a_frame_every_100_ms_and_wraps_after_the_twelfth() {
        use std::time::Duration;
        let at = |ms| logo_frame(Duration::from_millis(ms));
        assert_eq!([at(0), at(99), at(100), at(199), at(200), at(1100), at(1199)], [0, 0, 1, 1, 2, 11, 11]);
        assert_eq!([at(1200), at(1300), at(2400)], [0, 1, 0]);
    }

    #[test]
    fn the_logos_frames_are_85_high_and_stacked_in_the_strip() {
        assert_eq!(logo_source(0), [0.0, 0.0, 100.0, 85.0]);
        assert_eq!(logo_source(11), [0.0, 935.0, 100.0, 85.0]);
        // 12 frames fill the 100x1020 strip exactly
        assert_eq!(LOGO_SIZE[1] * LOGO_FRAMES as f32, 1020.0);
    }

    #[test]
    fn the_logo_is_the_last_draw_centred_on_its_point_and_shows_the_frame_asked_for() {
        let (assets, tables, _dir) = empty();
        for frame in [0, 5, 11] {
            let d = draws(&Facts::default(), &tables, &assets, frame);
            let Some(Draw::Bitmap { name, frame: f, frames, x, y, src, size, .. }) = d.last() else { panic!("no logo last") };
            assert_eq!((name.as_str(), *f, *frames, *src, *size), (LOGO, frame, LOGO_FRAMES, None, None));
            assert_eq!([x + LOGO_SIZE[0] / 2.0, y + LOGO_SIZE[1] / 2.0], [320.0, 126.5]);
        }
    }

    #[test]
    fn a_mission_without_a_record_has_blank_rows() {
        let (assets, tables, _dir) = empty();
        let d = draws(&Facts::default(), &tables, &assets, 0);
        // Only the panel, the five headers and the logo are drawn
        assert_eq!(d.len(), 1 + 5 + 1);
        assert_eq!(texts(&d).len(), 5);
        // And a mission named but with no briefing file has none either
        assert_eq!(facts(&assets, &tables, Some("nothing_here"), Difficulty::Medium, false), Facts::default());
        assert_eq!(facts(&assets, &tables, None, Difficulty::Medium, false), Facts::default());
    }

    #[test]
    fn a_missions_record_is_its_briefings_four_lines_as_the_string_table_words_them() {
        let dir = tempfile::tempdir().unwrap();
        let write = |rel: &str, text: &str| {
            let p = dir.path().join("data").join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write("text/interface/english/r6_string_table.txt", "MSN_TERRORIST_HUNT\t\"Generic Terrorist Hunt\"\nCMW_TERRORIST_HUNT\t\"TERRORIST HUNT\"\nMSN_NAME_X\t\"M01 Steel Wind\"\nL\t\"Brussels, Belgium\"\nD\t\"09.13.00\"\nT\t\"1500\"\n");
        write("text/briefing/x_tht.brf", "// head\nMSN_TERRORIST_HUNT\nL\nD // date\nT\n3\n");
        write("text/briefing/x.brf", "MSN_NAME_X\nL\nD\nT\n");
        let dp = DataPath::plain(dir.path());
        let tables = Tables::load(&dp);
        let assets = Assets::new(dp);
        let hunt = facts(&assets, &tables, Some("x_tht"), Difficulty::Medium, false).record.unwrap();
        // A hunt's operation is its briefing name without the first word, and every value is in capitals
        assert_eq!(hunt.values(), ["TERRORIST HUNT", "BRUSSELS, BELGIUM", "09.13.00", "1500"]);
        let campaign = facts(&assets, &tables, Some("x"), Difficulty::Medium, false).record.unwrap();
        assert_eq!(campaign.operation, "STEEL WIND");
        // A training course's name is shown whole
        let course = facts(&assets, &tables, Some("x"), Difficulty::Medium, true).record.unwrap();
        assert_eq!(course.operation, "M01 STEEL WIND");
    }

    #[test]
    fn the_headers_are_centred_on_their_points() {
        let (assets, tables, _dir) = empty();
        let d = draws(&Facts::default(), &tables, &assets, 0);
        for (i, (text, x, y)) in texts(&d).into_iter().enumerate() {
            let w = assets.width(SMALL_FONT, text);
            assert!((x + w / 2.0 - HEADER_CENTRES[i][0]).abs() <= 1.0, "{text}: {x}");
            assert!((y + assets.height(SMALL_FONT) / 2.0 - HEADER_CENTRES[i][1]).abs() <= 1.0, "{text}: {y}");
        }
    }

    #[test]
    fn a_value_is_cut_from_its_end_to_the_boxs_width_with_no_ellipsis() {
        struct Eight;
        impl Measure for Eight {
            fn width(&self, _: &str, text: &str) -> f32 {
                text.chars().count() as f32 * 8.0
            }
            fn height(&self, _: &str) -> f32 {
                11.0
            }
        }
        // 208 units hold 26 characters of 8
        let long = "A".repeat(40);
        assert_eq!(cut_to(&Eight, VALUE_FONT, &long, VALUE_WIDTH), "A".repeat(26));
        assert_eq!(cut_to(&Eight, VALUE_FONT, "SHORT", VALUE_WIDTH), "SHORT");
        assert_eq!(cut_to(&Eight, VALUE_FONT, "", VALUE_WIDTH), "");
    }

    #[test]
    fn the_values_and_headers_are_where_the_trace_puts_them() {
        assert_eq!((VALUE_FONT, VALUE_X, VALUE_WIDTH), ("OCRA16_A", 254.0, 208.0));
        assert_eq!(VALUE_ROWS, [318.0, 346.0, 374.0, 402.0]);
        assert_eq!(HEADER_CENTRES, [[320.0, 207.0], [209.0, 316.0], [209.0, 344.0], [209.0, 372.0], [209.0, 400.0]]);
        assert_eq!((OBJECTIVES_AT, OBJECTIVES_WIDTH, LINE_HEIGHT), ([188.0, 234.0], 274.0, 14.0));
    }

    #[test]
    fn a_long_objective_list_runs_on_with_no_limit_and_no_clip() {
        let (assets, tables, _dir) = empty();
        let facts = Facts { record: None, objectives: (0..40).map(|i| format!("Objective number {i}")).collect() };
        let d = draws(&facts, &tables, &assets, 0);
        let t = texts(&d);
        assert!(t.len() >= 5 + 40);
        let last = t.last().unwrap();
        assert!(last.2 > 400.0, "the list runs on down the panel: {last:?}");
    }

    #[test]
    fn a_briefing_names_the_file_its_objectives_come_from() {
        use crate::shell::debrief::{after_first_word, objective_file};
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("data/text/briefing/x.brf");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "// h\nA\nB\nC\nD\n\n2 // pictures\n\"p1.bmp\"\n\"p2.bmp\"\n\n\"X.mis\" // objective text\n4\n").unwrap();
        let assets = Assets::new(DataPath::plain(dir.path()));
        assert_eq!(objective_file(&assets, "x").as_deref(), Some("X.mis"));
        assert_eq!(objective_file(&assets, "none"), None);
        assert_eq!(after_first_word("M01 Steel Wind"), "Steel Wind");
        assert_eq!(after_first_word("Generic Terrorist Hunt"), "Terrorist Hunt");
        assert_eq!(after_first_word("Single"), "Single");
    }

    #[test]
    fn the_start_line_names_the_mission() {
        let words: Vec<String> = ["--mission", "cl09_tht", "--difficulty", "hard", "--fullscreen"].map(String::from).to_vec();
        assert_eq!(mission_in(&words), (Some("cl09_tht".to_string()), Difficulty::Hard));
        assert_eq!(mission_in(&[]), (None, Difficulty::Medium));
    }

    #[test]
    fn the_shell_window_goes_when_the_games_is_up_or_the_wait_is_out() {
        let none = std::time::Duration::ZERO;
        assert!(!handoff_over(false, false, none));
        assert!(handoff_over(true, false, none));
        assert!(handoff_over(false, true, none));
        assert!(handoff_over(false, false, HANDOFF_WAIT));
    }
}
