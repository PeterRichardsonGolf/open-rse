//! The launcher's RESULTS page, laid out: every rectangle of the page from the window's size, with no drawing types in
//! it (the page reads these and draws). The game's RESULTS window in the launcher's take: on the left the team table
//! (the game's column pictures over a row a man, TOTAL TEAM STATS under them), the objectives, the timeline (with the
//! extra stats) and the mission box; on the right the outcome banner, the medal line, the picked man's flag with his
//! banner under it, the extra stats' blocks and his big line; the action row at the foot under a rule. Both columns
//! end on the same two rules.

use super::ops_layout::{unit, wide_box, R, MARGIN};

/// The page at a window size
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub u: f32,
    /// The header band, the HOME crumb, the divider after it, RESULTS and its accent foot
    pub header: R,
    pub crumb: R,
    pub divider: R,
    pub title: R,
    pub title_foot: R,
    /// Where the mission block ends on the right (the right margin)
    pub block_right: f32,
    pub left: R,
    pub right: R,
    /// The table's heading: the team, health and name pictures and the number columns (the
    /// game's four, then the extra stats' columns chosen); a column's picture is its heading's top, its word under it
    pub head: R,
    pub ping: R,
    pub health: R,
    pub name: R,
    /// The Columns button, under TOTAL TEAM STATS at the table's right edge
    pub columns: R,
    pub numbers: Vec<R>,
    /// The table's window, the rows shown in it (`first` the first one's index) and the scroll bar when they do not
    /// all fit
    pub rows_area: R,
    pub rows: Vec<R>,
    pub first: usize,
    pub scrollbar: Option<R>,
    /// TOTAL TEAM STATS: the rule over it and its row
    pub total_rule: R,
    pub total: R,
    /// One line an objective shown (as many as there is room for)
    pub objectives: Vec<R>,
    /// The timeline, with the extra stats only
    pub timeline: Option<Timeline>,
    /// The mission box: MISSION, LOCATION, DATE, ELAPSED TIME, a label and a value a row, the rules between them
    pub mission: [(R, R); 4],
    pub mission_rules: [R; 5],
    /// The outcome banner, the medal line, the flag, his banner (face, three lines, the RAINBOW logo)
    pub banner: R,
    pub medal: R,
    pub flag: R,
    pub card: R,
    pub face: R,
    pub lines: [R; 3],
    pub logo: R,
    /// HITS LANDED, CONTACT, GADGETS, with the extra stats only
    pub blocks: Option<[R; 3]>,
    /// His big line: kills, hit percentage, rounds fired, rounds taken, each a picture with its word and the number
    pub big: [R; 4],
    /// The right column's rules: over the big line and under it (the left column's are the mission box's)
    pub right_rules: [R; 2],
    /// The rule over the action row, and the row
    pub foot_rule: R,
    pub action: R,
}

/// The timeline's parts: the heading, the legend, the LB / RB and A prompts, the track and the clock's two ends
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timeline {
    pub head: R,
    pub legend: R,
    pub prompts: R,
    pub track: R,
    pub start: R,
    pub end: R,
}

// The values below are at u = 1 (`ops_layout::unit`).

/// The header's height, the crumb's band, the divider's room, RESULTS' room and its foot
const HEADER_H: f32 = 72.0;
const BAND_Y: f32 = 16.0;
const BAND_H: f32 = 48.0;
const CRUMB_W: f32 = 56.0;
const DIVIDER_GAP: f32 = 20.0;
const TITLE_W: f32 = 64.0;
const TITLE_FOOT: f32 = 3.0;
/// The columns: the left one's x and width, the right one's x and its widest
const LEFT_X: f32 = 32.0;
const LEFT_W: f32 = 1072.0;
const RIGHT_X: f32 = 1136.0;
const RIGHT_MOST: f32 = 752.0;
/// The table: its heading's top and height (the pictures 32u, the words under them), the game's pictures at 2x (team
/// 34u, health 32u, name 272u, a number column's 50u), the room between them, the Columns button's size, where the
/// number columns start
const HEAD_Y: f32 = 100.0;
const HEAD_H: f32 = 52.0;
const PIC_H: f32 = 32.0;
const PING_W: f32 = 34.0;
const HEALTH_X: f32 = 52.0;
const HEALTH_W: f32 = 32.0;
const NAME_X: f32 = 96.0;
const NAME_W: f32 = 272.0;
const COLUMNS_W: f32 = 112.0;
const COLUMNS_H: f32 = 32.0;
const NUMBERS_X: f32 = 528.0;
/// A row (40u) a pitch of 48u from 160u, the rows the window shows, the scroll bar's width and its gap
const ROWS_Y: f32 = 160.0;
pub const ROW_H: f32 = 40.0;
pub const ROW_PITCH: f32 = 48.0;
pub const ROWS_SHOWN: usize = 8;
const BAR_W: f32 = 6.0;
const BAR_GAP: f32 = 10.0;
/// TOTAL TEAM STATS' row under its rule
const TOTAL_H: f32 = 40.0;
const TOTAL_GAP: f32 = 4.0;
/// The objectives' first line and pitch
const OBJ_Y: f32 = 620.0;
const OBJ_H: f32 = 28.0;
const OBJ_PITCH: f32 = 32.0;
/// The timeline: its heading line, the track and the clock's labels under it
const TIME_Y: f32 = 692.0;
const TIME_HEAD_H: f32 = 24.0;
const LEGEND_X: f32 = 128.0;
const LEGEND_W: f32 = 520.0;
const PROMPTS_W: f32 = 400.0;
const TRACK_Y: f32 = 720.0;
const TRACK_H: f32 = 24.0;
const CLOCK_H: f32 = 20.0;
const CLOCK_W: f32 = 80.0;
/// The mission box's first rule and the pitch of its rules; a label's width
const BOX_Y: f32 = 791.0;
const BOX_PITCH: f32 = 40.0;
const LABEL_W: f32 = 200.0;
/// The rule over the action row, and the row (48u at 1000u)
const FOOT_RULE_Y: f32 = 975.0;
const ACTION_Y: f32 = 1000.0;
const ACTION_H: f32 = 48.0;
/// The right column: the banner (64u at 96u), the medal line, the flag's band, his banner, the face (64 x 64 at 2x)
/// and its inset, the lines' room and the logo's (100 x 85 at its own size)
const BANNER_Y: f32 = 96.0;
const BANNER_H: f32 = 64.0;
const MEDAL_Y: f32 = 172.0;
const MEDAL_H: f32 = 30.0;
const FLAG_Y: f32 = 214.0;
const FLAG_H: f32 = 316.0;
const CARD_Y: f32 = 542.0;
const CARD_H: f32 = 152.0;
const FACE: f32 = 128.0;
const INSET: f32 = 12.0;
const LINE_GAP: f32 = 24.0;
const LINE_H: f32 = 40.0;
const LOGO_W: f32 = 100.0;
const LOGO_H: f32 = 85.0;
/// The extra stats' three blocks under his banner, 24u apart, down to the right column's first rule
const BLOCKS_Y: f32 = 718.0;
const BLOCK_GUTTER: f32 = 24.0;
/// The right column's rules: they stand on the mission box's third and last rules
const RULE_TOP: f32 = 871.0;
const RULE_FOOT: f32 = 951.0;

/// The page at a window size: `rows` men, `pick` the picked one (kept in the table's window), `objectives` lines,
/// `extra` whether the results have the extra stats (the timeline and the blocks), `extra_cols` the extra columns
/// chosen in the Columns menu
pub fn layout(size: [f32; 2], rows: usize, pick: usize, objectives: usize, extra: bool, extra_cols: usize) -> Layout {
    let u = unit(size);
    let b = wide_box(size);
    let x0 = b.x;
    let at = |x: f32, y: f32, w: f32, h: f32| R::new(x0 + x * u, y * u, w * u, h * u);
    let header = R::new(0.0, 0.0, size[0], HEADER_H * u);
    let crumb = R::new(MARGIN * u, BAND_Y * u, CRUMB_W * u, BAND_H * u);
    let divider = R::new(crumb.right() + DIVIDER_GAP * u, (BAND_Y + 6.0) * u, u, (BAND_H - 12.0) * u);
    let title = R::new(divider.right() + DIVIDER_GAP * u, BAND_Y * u, TITLE_W * u, BAND_H * u);
    let title_foot = R::new(title.x, title.bottom() - TITLE_FOOT * u, title.w, TITLE_FOOT * u);
    let left = at(LEFT_X, HEAD_Y, LEFT_W, RULE_FOOT - HEAD_Y);
    let right_w = ((b.right() - MARGIN * u) - (x0 + RIGHT_X * u)).min(RIGHT_MOST * u);
    let right = R::new(x0 + RIGHT_X * u, BANNER_Y * u, right_w, (RULE_FOOT - BANNER_Y) * u);
    // The table: a scroll bar when the rows do not all fit, the number columns then leave it room
    let scrolls = rows > ROWS_SHOWN;
    let bar_room = if scrolls { BAR_W + BAR_GAP } else { 0.0 };
    let head = at(LEFT_X, HEAD_Y, LEFT_W, HEAD_H);
    let ping = at(LEFT_X, HEAD_Y, PING_W, PIC_H);
    let health = at(LEFT_X + HEALTH_X, HEAD_Y, HEALTH_W, PIC_H);
    let name = at(LEFT_X + NAME_X, HEAD_Y, NAME_W, PIC_H);
    // Columns under TOTAL TEAM STATS at the table's right edge: off the heading's pictures (owner 2026-12-20)
    let columns = at(LEFT_X + LEFT_W - COLUMNS_W, ROWS_Y + ROWS_SHOWN as f32 * ROW_PITCH + TOTAL_GAP + TOTAL_H, COLUMNS_W, COLUMNS_H);
    let n = 4 + extra_cols;
    let zone = LEFT_W - NUMBERS_X - bar_room;
    let col_w = zone / n as f32;
    let numbers = (0..n).map(|k| at(LEFT_X + NUMBERS_X + k as f32 * col_w, HEAD_Y, col_w, HEAD_H)).collect();
    let rows_area = at(LEFT_X, ROWS_Y, LEFT_W, ROWS_SHOWN as f32 * ROW_PITCH);
    let first = if scrolls { (pick + 1).saturating_sub(ROWS_SHOWN).min(rows - ROWS_SHOWN) } else { 0 };
    let shown = rows.min(ROWS_SHOWN);
    let row_rects = (0..shown).map(|k| at(LEFT_X, ROWS_Y + k as f32 * ROW_PITCH, LEFT_W - bar_room, ROW_H)).collect();
    let scrollbar = scrolls.then(|| at(LEFT_X + LEFT_W - BAR_W, ROWS_Y, BAR_W, ROWS_SHOWN as f32 * ROW_PITCH - (ROW_PITCH - ROW_H)));
    let total_rule = at(LEFT_X, ROWS_Y + ROWS_SHOWN as f32 * ROW_PITCH, LEFT_W, 1.0);
    let total = at(LEFT_X, ROWS_Y + ROWS_SHOWN as f32 * ROW_PITCH + TOTAL_GAP, LEFT_W, TOTAL_H);
    // The objectives above the timeline (or the mission box without one), as many as fit
    let objectives_end = if extra { TIME_Y - 4.0 } else { BOX_Y - 8.0 };
    let fit = ((objectives_end - OBJ_Y - OBJ_H) / OBJ_PITCH).floor() as usize + 1;
    let objectives = (0..objectives.min(fit)).map(|k| at(LEFT_X, OBJ_Y + k as f32 * OBJ_PITCH, LEFT_W, OBJ_H)).collect();
    let timeline = extra.then(|| Timeline {
        head: at(LEFT_X, TIME_Y, LEGEND_X - 8.0, TIME_HEAD_H),
        legend: at(LEFT_X + LEGEND_X, TIME_Y, LEGEND_W, TIME_HEAD_H),
        prompts: at(LEFT_X + LEFT_W - PROMPTS_W, TIME_Y, PROMPTS_W, TIME_HEAD_H),
        track: at(LEFT_X, TRACK_Y, LEFT_W, TRACK_H),
        start: at(LEFT_X, TRACK_Y + TRACK_H, CLOCK_W, CLOCK_H),
        end: at(LEFT_X + LEFT_W - CLOCK_W, TRACK_Y + TRACK_H, CLOCK_W, CLOCK_H),
    });
    let mission_rules = std::array::from_fn(|k| at(LEFT_X, BOX_Y + k as f32 * BOX_PITCH, LEFT_W, 1.0));
    let mission = std::array::from_fn(|k| {
        let y = BOX_Y + k as f32 * BOX_PITCH + 1.0;
        (at(LEFT_X, y, LABEL_W, BOX_PITCH - 1.0), at(LEFT_X + LABEL_W, y, LEFT_W - LABEL_W, BOX_PITCH - 1.0))
    });
    // The right column, top down
    let rx = right.x;
    let rw = right.w;
    let banner = R::new(rx, BANNER_Y * u, rw, BANNER_H * u);
    let medal = R::new(rx, MEDAL_Y * u, rw, MEDAL_H * u);
    let flag = R::new(rx, FLAG_Y * u, rw, FLAG_H * u);
    let card = R::new(rx, CARD_Y * u, rw, CARD_H * u);
    let face = R::new(rx + INSET * u, card.y + INSET * u, FACE * u, FACE * u);
    let logo = R::new(card.right() - (INSET + LOGO_W) * u, card.y + (CARD_H - LOGO_H) / 2.0 * u, LOGO_W * u, LOGO_H * u);
    let lines_x = face.right() + LINE_GAP * u;
    let lines_w = (logo.x - LINE_GAP * u - lines_x).max(u);
    let lines = std::array::from_fn(|k| R::new(lines_x, card.y + (INSET + 4.0 + k as f32 * LINE_H) * u, lines_w, LINE_H * u));
    let blocks = extra.then(|| {
        let w = (rw - 2.0 * BLOCK_GUTTER * u) / 3.0;
        std::array::from_fn(|k| R::new(rx + k as f32 * (w + BLOCK_GUTTER * u), BLOCKS_Y * u, w, (RULE_TOP - 8.0 - BLOCKS_Y) * u))
    });
    let right_rules = [R::new(rx, RULE_TOP * u, rw, u), R::new(rx, RULE_FOOT * u, rw, u)];
    let big_w = rw / 4.0;
    let big = std::array::from_fn(|k| R::new(rx + k as f32 * big_w, (RULE_TOP + 1.0) * u, big_w, (RULE_FOOT - RULE_TOP - 1.0) * u));
    let foot_rule = R::new(x0 + LEFT_X * u, FOOT_RULE_Y * u, right.right() - (x0 + LEFT_X * u), u);
    let action = R::new(foot_rule.x, ACTION_Y * u, foot_rule.w, ACTION_H * u);
    Layout {
        u,
        header,
        crumb,
        divider,
        title,
        title_foot,
        block_right: size[0] - MARGIN * u,
        left,
        right,
        head,
        ping,
        health,
        name,
        columns,
        numbers,
        rows_area,
        rows: row_rects,
        first,
        scrollbar,
        total_rule,
        total,
        objectives,
        timeline,
        mission,
        mission_rules,
        banner,
        medal,
        flag,
        card,
        face,
        lines,
        logo,
        blocks,
        big,
        right_rules,
        foot_rule,
        action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [[f32; 2]; 6] = [[1280.0, 720.0], [1920.0, 1080.0], [1920.0, 1200.0], [2560.0, 1080.0], [3440.0, 1440.0], [1024.0, 640.0]];

    /// The page's parts that must not overlap: the rows stand in the table's window (`rows_area`), the heading's
    /// pictures in the heading, the card's parts in the card
    fn blocks(l: &Layout) -> Vec<(String, R)> {
        let mut out: Vec<(String, R)> = vec![
            ("header".into(), l.header),
            ("head".into(), l.head),
            ("rows".into(), l.rows_area),
            ("total".into(), l.total),
            ("banner".into(), l.banner),
            ("medal".into(), l.medal),
            ("flag".into(), l.flag),
            ("card".into(), l.card),
            ("foot rule".into(), l.foot_rule),
            ("action".into(), l.action),
        ];
        out.extend(l.objectives.iter().enumerate().map(|(k, r)| (format!("objective {k}"), *r)));
        out.extend(l.mission.iter().enumerate().flat_map(|(k, (a, b))| [(format!("label {k}"), *a), (format!("value {k}"), *b)]));
        out.extend(l.big.iter().enumerate().map(|(k, r)| (format!("big {k}"), *r)));
        if let Some(t) = &l.timeline {
            out.extend([("time head".into(), t.head), ("legend".into(), t.legend), ("prompts".into(), t.prompts), ("track".into(), t.track), ("clock start".into(), t.start), ("clock end".into(), t.end)]);
        }
        if let Some(b) = &l.blocks {
            out.extend(b.iter().enumerate().map(|(k, r)| (format!("block {k}"), *r)));
        }
        out
    }

    #[test]
    fn results_layout_has_no_overlaps_at_720_1080_and_ultrawide() {
        for size in SIZES {
            for (rows, pick, objectives, extra, cols) in [(1, 0, 1, false, 0), (8, 3, 2, true, 0), (24, 23, 6, true, 4), (24, 0, 6, false, 0), (4, 1, 3, true, 6)] {
                let l = layout(size, rows, pick, objectives, extra, cols);
                let v = blocks(&l);
                for (k, (a, ra)) in v.iter().enumerate() {
                    assert!(ra.w > 0.0 && ra.h > 0.0, "{a} has room at {size:?}");
                    assert!(ra.x >= -0.01 && ra.right() <= size[0] + 0.01 && ra.bottom() <= size[1] + 0.01, "{a} {ra:?} is in the window at {size:?}");
                    for (b, rb) in &v[k + 1..] {
                        assert!(!ra.overlaps(rb), "{a} {ra:?} overlaps {b} {rb:?} at {size:?} ({rows} rows, extra {extra})");
                    }
                }
                // The left column's parts stay left of the right column
                for r in [l.head, l.rows_area, l.total] {
                    assert!(r.right() <= l.right.x + 0.01, "{r:?} runs into the right column at {size:?}");
                }
                // Columns stands off the heading (owner 2026-12-20: never over a heading picture), under TOTAL TEAM
                // STATS at the table's right edge, clear of every other part
                assert!(!l.columns.overlaps(&l.head) && l.columns.y >= l.total.bottom() - 0.01, "Columns {:?} at {size:?}", l.columns);
                assert!((l.columns.right() - l.head.right()).abs() < 0.01, "Columns ends on the table's right edge at {size:?}");
                for (b, rb) in &v {
                    assert!(!l.columns.overlaps(rb), "Columns {:?} overlaps {b} {rb:?} at {size:?}", l.columns);
                }
                // The heading's pictures are inside the heading, one after the other
                let mut heads = vec![l.ping, l.health, l.name];
                heads.extend(l.numbers.iter().copied());
                for w in heads.windows(2) {
                    assert!(w[0].right() <= w[1].x + 0.01, "{:?} then {:?} at {size:?}", w[0], w[1]);
                }
                for r in &heads {
                    assert!(l.head.contains(r), "{r:?} is in the heading at {size:?}");
                }
                for r in &l.rows {
                    assert!(l.rows_area.contains(r), "a row is in the table's window at {size:?}");
                }
                for r in [l.face, l.logo].iter().chain(&l.lines) {
                    assert!(l.card.contains(r), "{r:?} is in his banner at {size:?}");
                }
                assert!(!l.face.overlaps(&l.logo) && l.lines.iter().all(|r| !r.overlaps(&l.face) && !r.overlaps(&l.logo)));
                assert_eq!(l.objectives.len(), objectives.min(l.objectives.len()));
            }
        }
    }

    #[test]
    fn both_columns_end_on_the_shared_rules() {
        for size in SIZES {
            for extra in [false, true] {
                let l = layout(size, 8, 0, 2, extra, 0);
                let u = l.u;
                // The right column's two rules stand on the mission box's third and last ones
                assert!((l.right_rules[0].y - l.mission_rules[2].y).abs() < 0.01, "the upper shared rule at {size:?}");
                assert!((l.right_rules[1].y - l.mission_rules[4].y).abs() < 0.01, "the lower shared rule at {size:?}");
                assert!((l.mission_rules[4].y - 951.0 * u).abs() < 0.01 && (l.mission_rules[2].y - 871.0 * u).abs() < 0.01, "871u and 951u at {size:?}");
                // His big line sits between them; the mission box ends on the lower one; the foot rule is under both
                for r in &l.big {
                    assert!(r.y >= l.right_rules[0].bottom() - 0.01 && r.bottom() <= l.right_rules[1].y + 0.01, "{r:?} at {size:?}");
                }
                assert!(l.mission[3].1.bottom() <= l.mission_rules[4].y + 0.01);
                assert!(l.foot_rule.y > l.right_rules[1].bottom() && l.action.y > l.foot_rule.bottom());
                // The extra blocks end above the upper rule
                if let Some(b) = l.blocks {
                    assert!(b.iter().all(|r| r.bottom() <= l.right_rules[0].y && r.y >= l.card.bottom()), "at {size:?}");
                }
            }
        }
    }

    #[test]
    fn twenty_four_rows_scroll_and_keep_the_focus_in_view() {
        for size in SIZES {
            let fits = layout(size, 8, 7, 1, false, 0);
            assert_eq!((fits.scrollbar, fits.first, fits.rows.len()), (None, 0, 8), "eight rows fit with no scroll bar at {size:?}");
            for pick in 0..24 {
                let l = layout(size, 24, pick, 1, false, 0);
                assert!(l.scrollbar.is_some(), "a scroll bar for 24 rows at {size:?}");
                assert_eq!(l.rows.len(), ROWS_SHOWN);
                assert!(pick >= l.first && pick < l.first + ROWS_SHOWN, "row {pick} is in view from {} at {size:?}", l.first);
                let bar = l.scrollbar.unwrap();
                assert!(l.rows.iter().all(|r| !r.overlaps(&bar)), "the rows leave the bar room at {size:?}");
            }
            assert_eq!(layout(size, 24, 23, 1, false, 0).first, 16, "the last row shown last");
        }
    }

    #[test]
    fn the_layout_follows_the_mock_at_1080() {
        let l = layout([1920.0, 1080.0], 8, 0, 2, true, 0);
        assert_eq!(l.left.x, 32.0);
        assert_eq!(l.right, R::new(1136.0, 96.0, 752.0, 855.0));
        assert_eq!(l.rows[0], R::new(32.0, 160.0, 1072.0, 40.0));
        assert_eq!(l.action, R::new(32.0, 1000.0, 1856.0, 48.0));
        assert_eq!(l.face.w, 128.0, "the face at 2x");
    }
}
