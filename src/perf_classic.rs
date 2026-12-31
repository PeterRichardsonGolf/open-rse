//! The classic HUD's frame rate readout: a small box in the weapon window's dress at the window's top
//! right corner, in whole-pixel units of its own. A draw list, with no window; display only.

use crate::perf_panel::{lines, pieces, slots, Cue, Facts, Mode};
use crate::shell::tables::Tables;
use crate::shell::Draw;
use crate::strip::{clock_draws, Measure, WORD_FONT};

/// The box's place in from the window's top and right, the text's in from the box's edges, the rows' step, and how
/// far under a row's top its text's cell starts (par+: hud_dev)
const EDGE: f32 = 5.0;
const IN: f32 = 4.0;
const ROW: f32 = 13.0;
const CELL_DOWN: f32 = 2.0;
/// Between a label and what follows it, and between a mark and the place of the widest time (par+: hud_dev)
const LABEL_GAP: f32 = 6.0;
const MARK_GAP: f32 = 4.0;

/// Pixels to one of the readout's units: a whole number, so letters and lines stay sharp, from the window's height
/// and HUD SIZE
pub fn unit(window_h: f32, hud_scale: f32) -> f32 {
    (window_h / 540.0 * hud_scale).round().max(1.0)
}

/// How far down the box's top is, in its own units; `clock_unit`: the replay clock's pixels to a unit, in a replay,
/// whose clock keeps the corner: the box then stands under it, from time 0 on
pub fn top(clock_unit: Option<f32>, t: &Tables, m: &dyn Measure, unit: f32) -> f32 {
    let Some(clock_unit) = clock_unit else { return EDGE };
    // The clock's own draws say where it stands and in which font (any time but 0 shows it)
    let bottom = match clock_draws(1.0, t, m, 0.0).first() {
        Some(Draw::Text { font, y, .. }) => (y + m.height(font)) * clock_unit,
        _ => 0.0,
    };
    bottom / unit + EDGE
}

/// The readout in a window `width` units wide, its top `top` units down, in the weapon window's colours and font
pub fn readout_draws(f: &Facts, mode: Mode, t: &Tables, m: &dyn Measure, width: f32, top: f32) -> Vec<Draw> {
    let rows = lines(mode, f);
    if rows.is_empty() {
        return Vec::new();
    }
    let font = |s: &str| m.width(WORD_FONT, s);
    let fixed = |s: &str| slots(s, &font).1;
    // The width is of what could be there, never of the live values, so that nothing moves
    let compact = fixed("FPS 0000") + LABEL_GAP + font("!!") + MARK_GAP + fixed("00.0 MS");
    let w = IN + IN + match mode {
        Mode::Off | Mode::Fps => fixed(&"0".repeat(rows[0].value.len().max(3))),
        Mode::Compact => compact,
        Mode::Full => [("PLANNING FLOOR", "00"), ("REPLAY", "00:00/00:00"), ("ONLINE", "CONNECTING")].iter()
            .map(|(label, value)| font(label) + LABEL_GAP + fixed(value))
            .fold(compact, f32::max),
    };
    let x = width - EDGE - w;
    let rect = [x, top, w, ROW * rows.len() as f32 + 1.0];
    let colour = |key: &str| t.colour(Some(key));
    let mut out = vec![Draw::Fill { rect, colour: colour("RSC_IW_FILL") }, Draw::Outline { rect, colour: colour("RSC_IW_LINE") }];
    if mode == Mode::Compact {
        out.push(Draw::Fill { rect: [x, top + ROW, w, 1.0], colour: colour("RSC_IW_LINE") });
    }
    out.extend(pieces(&rows, x + IN, x + w - IN, LABEL_GAP, MARK_GAP, &font).into_iter().map(|p| {
        let key = match p.cue {
            Cue::Neutral | Cue::Good => "RSC_IW_ROUNDS",
            Cue::Slow => "RSC_ACT_GOLD",
            Cue::Bad => "RSC_CW_LOWAMMO",
        };
        Draw::Text { font: WORD_FONT.to_string(), gap: None, text: p.text, x: p.x, y: top + ROW * p.row as f32 + CELL_DOWN, colour: colour(key) }
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perf_panel::{Rooms, Sample};
    use crate::strip::WORD_FONT;

    /// A font as the game's are: six wide a glyph, one pixel between two, 13 high
    struct Font;

    impl Measure for Font {
        fn width(&self, font: &str, text: &str) -> f32 {
            assert!(font == WORD_FONT || font == "OCRB12", "{font}");
            (7.0 * text.chars().count() as f32 - 1.0).max(0.0)
        }

        fn height(&self, _: &str) -> f32 {
            13.0
        }
    }

    const FILL: [u8; 3] = [1, 0, 0];
    const LINE: [u8; 3] = [2, 0, 0];
    const INK: [u8; 3] = [3, 0, 0];
    const GOLD: [u8; 3] = [4, 0, 0];
    const RED: [u8; 3] = [5, 0, 0];

    fn tables() -> Tables {
        let mut t = Tables::default();
        for (key, c) in [("RSC_IW_FILL", FILL), ("RSC_IW_LINE", LINE), ("RSC_IW_ROUNDS", INK), ("RSC_ACT_GOLD", GOLD), ("RSC_CW_LOWAMMO", RED), ("RSC_ACT_REPLAYTIME", [6, 0, 0])] {
            t.colours.insert(key.into(), c);
        }
        t
    }

    fn facts(fps: f32, avg: f32, slow: f32) -> Facts {
        Facts { sample: Some(Sample { fps, avg_ms: avg, slowest_ms: 1.0, held_ms: slow, draw_ms: 8.1 }), floor: Some(0), ..Facts::default() }
    }

    /// Each text with its place and colour, the fixed digits' characters of one row joined up
    fn texts(d: &[Draw]) -> Vec<(String, f32, f32, [u8; 3])> {
        d.iter().filter_map(|d| match d {
            Draw::Text { font, gap, text, x, y, colour } => {
                assert_eq!((font.as_str(), *gap), (WORD_FONT, None));
                Some((text.clone(), *x, *y, *colour))
            }
            _ => None,
        }).collect()
    }

    fn said(d: &[Draw], y: f32) -> String {
        let mut row: Vec<_> = texts(d).into_iter().filter(|t| t.2 == y).collect();
        row.sort_by(|a, b| a.1.total_cmp(&b.1));
        row.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().concat()
    }

    fn boxes(d: &[Draw]) -> Vec<Draw> {
        d.iter().filter(|d| !matches!(d, Draw::Text { .. })).cloned().collect()
    }

    fn outline(d: &[Draw]) -> [f32; 4] {
        match boxes(d).get(1) {
            Some(Draw::Outline { rect, .. }) => *rect,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn off_draws_nothing_and_full_has_its_rows() {
        let t = tables();
        assert!(readout_draws(&facts(120.0, 8.3, 8.6), Mode::Off, &t, &Font, 640.0, 5.0).is_empty());
        let d = readout_draws(&facts(120.0, 8.3, 8.6), Mode::Full, &t, &Font, 640.0, 5.0);
        let rows: Vec<String> = (0..5).map(|i| said(&d, 7.0 + 13.0 * i as f32)).collect();
        assert_eq!(rows, ["FPS120", "AVERAGE8.3MS", "SLOWEST8.6MS", "SCENEDRAW8.1MS", "PLANNINGFLOOR0"].map(|s| s.replace("SCENEDRAW", "SCENE DRAW").replace("PLANNINGFLOOR", "PLANNING FLOOR")));
    }

    #[test]
    fn a_unit_is_whole_pixels_from_the_windows_height_and_the_hud_size() {
        assert_eq!([unit(720.0, 1.0), unit(1080.0, 1.0), unit(2160.0, 1.0), unit(2160.0, 0.8)], [1.0, 2.0, 4.0, 3.0]);
        for h in [200.0, 480.0, 720.0, 2160.0] {
            for n in 0..=20 {
                let u = unit(h, 0.75 + 0.05 * n as f32);
                assert!(u >= 1.0 && u == u.round(), "{h}: {u}");
            }
        }
    }

    #[test]
    fn fps_is_a_box_14_high_with_the_number_right_aligned_in_three_digits() {
        let d = readout_draws(&facts(99.0, 8.3, 8.6), Mode::Fps, &tables(), &Font, 640.0, 5.0);
        // 4 in, three digits (6 each, 1 between), 4 in
        let w = 4.0 + 20.0 + 4.0;
        let rect = [640.0 - 5.0 - w, 5.0, w, 14.0];
        assert_eq!(boxes(&d), [Draw::Fill { rect, colour: FILL }, Draw::Outline { rect, colour: LINE }]);
        let right = rect[0] + w - 4.0;
        assert_eq!(texts(&d), [("9".into(), right - 13.0, 7.0, INK), ("9".into(), right - 6.0, 7.0, INK)]);
        let wide = readout_draws(&facts(1000.0, 8.3, 8.6), Mode::Fps, &tables(), &Font, 640.0, 5.0);
        assert_eq!(outline(&wide)[2], w + 7.0, "four digits widen it");
    }

    #[test]
    fn compact_is_two_rows_with_a_line_between_and_marks_in_the_tables_colours() {
        let d = readout_draws(&facts(48.0, 20.8, 41.0), Mode::Compact, &tables(), &Font, 640.0, 5.0);
        let font = |s: &str| Font.width(WORD_FONT, s);
        let w = 4.0 + font("FPS 0000") + 6.0 + font("!!") + 4.0 + font("00.0 MS") + 4.0;
        let (x, right) = (640.0 - 5.0 - w, 640.0 - 5.0 - 4.0);
        let rect = [x, 5.0, w, 27.0];
        assert_eq!(boxes(&d), [Draw::Fill { rect, colour: FILL }, Draw::Outline { rect, colour: LINE }, Draw::Fill { rect: [x, 18.0, w, 1.0], colour: LINE }]);
        assert_eq!((said(&d, 7.0), said(&d, 20.0)), ("FPS48!20.8MS".to_string(), "SLOWEST!!41.0MS".to_string()));
        let t = texts(&d);
        let has = |text: &str, x: f32, y: f32, c| assert!(t.contains(&(text.to_string(), x, y, c)), "{text} at {x},{y}: {t:?}");
        has("FPS", x + 4.0, 7.0, INK);
        has("4", x + 4.0 + font("FPS") + 6.0, 7.0, INK);
        has("SLOWEST", x + 4.0, 20.0, INK);
        let mark = right - font("00.0 MS") - 4.0;
        has("!", mark - font("!"), 7.0, GOLD);
        has("!!", mark - font("!!"), 20.0, RED);
        has("S", right - font("S"), 7.0, GOLD);
        has("S", right - font("S"), 20.0, RED);
        // Other colours in the table: it follows them
        let mut other = tables();
        other.colours.insert("RSC_IW_ROUNDS".into(), [7, 7, 7]);
        assert!(texts(&readout_draws(&facts(120.0, 8.0, 8.0), Mode::Compact, &other, &Font, 640.0, 5.0)).iter().all(|t| t.3 == [7, 7, 7]));
    }

    #[test]
    fn full_is_as_wide_as_its_widest_possible_row_with_no_lines_between() {
        let d = readout_draws(&facts(120.0, 8.3, 8.6), Mode::Full, &tables(), &Font, 640.0, 5.0);
        let font = |s: &str| Font.width(WORD_FONT, s);
        let rows = [
            font("FPS 0000") + 6.0 + font("!!") + 4.0 + font("00.0 MS"),
            font("PLANNING FLOOR") + 6.0 + font("00"),
            font("REPLAY") + 6.0 + font("00:00/00:00"),
            font("ONLINE") + 6.0 + font("CONNECTING"),
        ];
        let w = 8.0 + rows.into_iter().fold(0.0, f32::max);
        assert_eq!(outline(&d), [640.0 - 5.0 - w, 5.0, w, 66.0]);
        assert_eq!(boxes(&d).len(), 2);
    }

    #[test]
    fn the_box_and_the_marks_do_not_move_with_the_values() {
        for mode in [Mode::Fps, Mode::Compact, Mode::Full] {
            let a = readout_draws(&facts(9.0, 1.1, 1.1), mode, &tables(), &Font, 640.0, 5.0);
            let b = readout_draws(&facts(999.0, 120.0, 120.0), mode, &tables(), &Font, 640.0, 5.0);
            assert_eq!(boxes(&a), boxes(&b), "{mode:?}");
        }
        let marks = |ms: f32| texts(&readout_draws(&facts(9.0, ms, ms), Mode::Compact, &tables(), &Font, 640.0, 5.0)).into_iter().filter(|t| t.0.starts_with('!')).map(|t| t.1 + Font.width(WORD_FONT, &t.0)).collect::<Vec<_>>();
        assert_eq!(marks(41.0), marks(120.0));
        assert_eq!(marks(20.0), marks(41.0));
    }

    #[test]
    fn in_a_replay_the_box_stands_under_the_clock_at_time_zero_as_later() {
        let t = tables();
        assert_eq!(top(None, &t, &Font, 3.0), 5.0);
        // The clock is 5 down and 13 high in its own units
        for clock in [1.0, 2.25, 4.5] {
            let got = top(Some(clock), &t, &Font, 3.0);
            assert!((got - (18.0 * clock / 3.0 + 5.0)).abs() < 1e-4, "{clock}: {got}");
        }
    }

    #[test]
    fn the_box_stays_inside_the_window_at_every_hud_size_with_every_row() {
        let all = Facts { cap: Some(144.0), online: Some(("CONNECTING", 8)), rooms: Some(Rooms { current: vec!["12".into()], drawn: Some(7) }), clock: Some(("REPLAY", "62:05/62:05".into())), ..facts(120.0, 8.0, 8.0) };
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (2560.0, 1080.0), (3840.0, 2160.0), (1280.0, 1024.0)] {
            for n in 0..=20 {
                let u = unit(h, 0.75 + 0.05 * n as f32);
                let at = top(Some(u), &tables(), &Font, u);
                let d = readout_draws(&all, Mode::Full, &tables(), &Font, w / u, at);
                let r = outline(&d);
                assert_eq!(r[3], 144.0, "eleven rows");
                assert!(r[0] >= 0.0 && (r[0] + r[2]) * u <= w + 0.01 && (r[1] + r[3]) * u <= h, "{w}x{h} size step {n}: {r:?} at {u}");
            }
        }
    }

    /// The sizes the design states, with the OCR-B font of the install (skipped without the data)
    #[test]
    fn with_the_games_font_compact_is_98_units_wide_and_full_104() {
        if !std::path::Path::new("data/font").is_dir() {
            return;
        }
        let assets = crate::shell::assets::Assets::new(crate::datapath::DataPath::current());
        let width = |mode| outline(&readout_draws(&facts(120.0, 8.3, 8.6), mode, &tables(), &assets, 640.0, 5.0))[2];
        assert_eq!((width(Mode::Compact), width(Mode::Full)), (98.0, 104.0));
    }
}
