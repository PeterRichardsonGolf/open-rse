//! Where OPTIONS > CROSSHAIR puts its parts (PLAN-launcher-crosshair 4 and P2.1): the title line, the category tabs and
//! the chosen category's body in the picker column, the stage with its loupe, caption and sight strip in the stage
//! column. Pure rectangles in points from the window's top left, so every rule can be tested at every window size.

pub use super::ops_layout::R;
use super::ops_layout::{unit, wide_box};

/// Every value in units at 1080 (u = the window's unit), x from the 16:9 box's left (4 and P2.1): the title line, the
/// picker column (its tabs, then its content), the gutter, the stage (16:9), the loupe in its top right, the caption's
/// two lines, the strip's title and its seven tiles
const TITLE: [f32; 4] = [376.0, 96.0, 680.0, 32.0];
const KEYS_W: f32 = 160.0;
const COLUMN: [f32; 4] = [376.0, 144.0, 680.0, 708.0];
const TAB_H: f32 = 48.0;
const TAB_GAP: f32 = 8.0;
const CONTENT_TOP: f32 = 208.0;
const STAGE: [f32; 4] = [1080.0, 144.0, 808.0, 454.0];
const LOUPE: f32 = 160.0;
const LOUPE_IN: f32 = 16.0;
const CAPTION_UNDER: f32 = 14.0;
const CAPTION_H: f32 = 22.0;
const CAPTION2_DOWN: f32 = 28.0;
const LINE_H: f32 = 20.0;
const STRIP_DOWN: f32 = 62.0;
const TILES_DOWN: f32 = 32.0;
const TILE: [f32; 2] = [108.0, 146.0];
const TILE_GAP: f32 = 8.0;
pub const SIGHTS: usize = 7;
/// A picker row: its height with one line of chips, the height of each more line, the gap between rows, the
/// thumbnail's place and size, where the name and the chips start, the chips' height and gap, the room kept at the
/// row's right end
const ROW_H: f32 = 76.0;
const CHIP_LINE: f32 = 36.0;
const ROW_GAP: f32 = 8.0;
const THUMB: [f32; 3] = [12.0, 10.0, 56.0];
const TEXT_X: f32 = 84.0;
const NAME_Y: f32 = 12.0;
const CHIPS_Y: f32 = 38.0;
const CHIP_H: f32 = 28.0;
const CHIP_GAP: f32 = 8.0;
const ROW_END: f32 = 16.0;
/// KENNEY: its control rows (36u tall, 44u apart), the gap under its rule to the families' chips and from them to the
/// grid, the shape tiles and their gap
const CONTROL_H: f32 = 36.0;
const CONTROL_PITCH: f32 = 44.0;
pub const CONTROLS: usize = 6;
const GRID_GAP: f32 = 16.0;
const SHAPE: f32 = 76.0;
const SHAPE_GAP: f32 = 8.0;
pub const KENNEY_PER_ROW: usize = 8;
/// STOCK's and CUSTOM's note under their row
const NOTE_GAP: f32 = 16.0;
const NOTE_H: f32 = 96.0;

/// The page's parts at a window size
#[derive(Clone, Debug)]
pub struct Body {
    pub u: f32,
    /// CROSSHAIR, the CHANGED tag and the line; the LT RT "Category" prompt at its right end
    pub title: R,
    pub keys: R,
    /// The picker column (tabs and content), the tabs, the content under them
    pub column: R,
    pub tabs: [R; 4],
    pub content: R,
    pub stage: R,
    pub loupe: R,
    pub caption: R,
    pub caption2: R,
    pub strip_title: R,
    pub tiles: [R; SIGHTS],
}

pub fn body(size: [f32; 2]) -> Body {
    let u = unit(size);
    let bx = wide_box(size).x;
    let r = |v: [f32; 4]| R::new(bx + v[0] * u, v[1] * u, v[2] * u, v[3] * u);
    let title = r(TITLE);
    let keys = R::new(title.right() - KEYS_W * u, title.y, KEYS_W * u, title.h);
    let column = r(COLUMN);
    let tab_w = (column.w - 3.0 * TAB_GAP * u) / 4.0;
    let tabs = std::array::from_fn(|k| R::new(column.x + k as f32 * (tab_w + TAB_GAP * u), column.y, tab_w, TAB_H * u));
    let content = R::new(column.x, CONTENT_TOP * u, column.w, column.bottom() - CONTENT_TOP * u);
    let stage = r(STAGE);
    let loupe = R::new(stage.right() - (LOUPE_IN + LOUPE) * u, stage.y + LOUPE_IN * u, LOUPE * u, LOUPE * u);
    let caption = R::new(stage.x, stage.bottom() + CAPTION_UNDER * u, stage.w, CAPTION_H * u);
    let caption2 = R::new(stage.x, caption.y + CAPTION2_DOWN * u, stage.w, LINE_H * u);
    let strip_title = R::new(stage.x, caption.y + STRIP_DOWN * u, stage.w, LINE_H * u);
    let tiles_y = strip_title.y + TILES_DOWN * u;
    let tiles = std::array::from_fn(|k| R::new(stage.x + k as f32 * (TILE[0] + TILE_GAP) * u, tiles_y, TILE[0] * u, TILE[1] * u));
    Body { u, title, keys, column, tabs, content, stage, loupe, caption, caption2, strip_title, tiles }
}

/// A picker row: its whole rectangle, the thumbnail's well, the name's line and each chip's place
#[derive(Clone, Debug)]
pub struct PickRow {
    pub row: R,
    pub thumb: R,
    pub name: R,
    pub chips: Vec<R>,
}

/// The picker's rows, one a family with its chips' widths (none: the row is the choice), scrolled up by `scroll`
/// points: chips wrap at the row's right end less 16u, a chip wider than a line is cut to it
pub fn picker_rows(b: &Body, rows: &[Vec<f32>], scroll: f32) -> Vec<PickRow> {
    let u = b.u;
    let mut y = b.content.y - scroll;
    let mut out = Vec::new();
    for widths in rows {
        let left = b.content.x + TEXT_X * u;
        let end = b.content.right() - ROW_END * u;
        let (mut x, mut line) = (left, 0usize);
        let mut chips = Vec::new();
        for w in widths {
            let w = w.min(end - left);
            if x + w > end + 0.01 && x > left {
                line += 1;
                x = left;
            }
            chips.push(R::new(x, y + (CHIPS_Y + line as f32 * CHIP_LINE) * u, w, CHIP_H * u));
            x += w + CHIP_GAP * u;
        }
        let row = R::new(b.content.x, y, b.content.w, (ROW_H + line as f32 * CHIP_LINE) * u);
        let thumb = R::new(row.x + THUMB[0] * u, row.y + THUMB[1] * u, THUMB[2] * u, THUMB[2] * u);
        let name = R::new(left, row.y + NAME_Y * u, end - left, LINE_H * u);
        out.push(PickRow { row, thumb, name, chips });
        y = row.bottom() + ROW_GAP * u;
    }
    out
}

/// KENNEY's body: its control rows (SIZE, COLOUR, OUTLINE, EACH SIGHT'S OWN SIZE, SPREAD MARKERS, AS YOU MOVE), the rule's height
/// under them, the families' chips, the grid and the shapes shown in it from the line `scroll_row` on (each with its
/// place in the list)
#[derive(Clone, Debug)]
pub struct Kenney {
    pub controls: [R; CONTROLS],
    pub rule_y: f32,
    pub families: R,
    pub grid: R,
    pub tiles: Vec<(usize, R)>,
    /// How many lines of shapes the grid shows
    pub lines: usize,
}

pub fn kenney(b: &Body, shapes: usize, scroll_row: usize) -> Kenney {
    let u = b.u;
    let c = &b.content;
    let controls = std::array::from_fn(|k| R::new(c.x, c.y + k as f32 * CONTROL_PITCH * u, c.w, CONTROL_H * u));
    let rule_y = c.y + CONTROLS as f32 * CONTROL_PITCH * u;
    let grid_w = KENNEY_PER_ROW as f32 * SHAPE * u + (KENNEY_PER_ROW - 1) as f32 * SHAPE_GAP * u;
    let families = R::new(c.x, rule_y + GRID_GAP * u, c.w, CHIP_H * u);
    let grid = R::new(c.x, families.bottom() + GRID_GAP * u, grid_w, c.bottom() - families.bottom() - GRID_GAP * u);
    let pitch = (SHAPE + SHAPE_GAP) * u;
    let lines = (((grid.h + SHAPE_GAP * u) / pitch).floor() as usize).max(1);
    let first = scroll_row * KENNEY_PER_ROW;
    let tiles = (first..shapes.min(first + lines * KENNEY_PER_ROW))
        .map(|i| {
            let (row, col) = ((i - first) / KENNEY_PER_ROW, i % KENNEY_PER_ROW);
            (i, R::new(grid.x + col as f32 * pitch, grid.y + row as f32 * pitch, SHAPE * u, SHAPE * u))
        })
        .collect();
    Kenney { controls, rule_y, families, grid, tiles, lines }
}

/// STOCK's and CUSTOM's body: one row, and the note under it
#[derive(Clone, Debug)]
pub struct OneRow {
    pub row: R,
    pub note: R,
}

fn one_row(b: &Body) -> OneRow {
    let u = b.u;
    let row = R::new(b.content.x, b.content.y, b.content.w, ROW_H * u);
    OneRow { row, note: R::new(row.x, row.bottom() + NOTE_GAP * u, row.w, NOTE_H * u) }
}

pub fn stock(b: &Body) -> OneRow {
    one_row(b)
}

pub fn custom(b: &Body) -> OneRow {
    one_row(b)
}

/// The CUSTOM maker's area (the picker column's content): empty until the maker is built
pub fn maker(b: &Body) -> R {
    b.content
}

/// CUSTOM's list: a row per kept crosshair (as a picker row), the NEW CROSSHAIR row, the AS YOU MOVE control, and the
/// note under them
#[derive(Clone, Debug)]
pub struct CustomList {
    pub rows: Vec<R>,
    pub new: R,
    pub bloom: R,
    pub note: R,
}

pub fn custom_list(b: &Body, kept: usize) -> CustomList {
    let u = b.u;
    let c = &b.content;
    let row = |k: usize| R::new(c.x, c.y + k as f32 * (ROW_H + ROW_GAP) * u, c.w, ROW_H * u);
    let rows = (0..kept).map(row).collect();
    let new = row(kept);
    let bloom = R::new(c.x, new.bottom() + ROW_GAP * u, c.w, CONTROL_H * u);
    CustomList { rows, new, bloom, note: R::new(c.x, bloom.bottom(), c.w, LINE_H * u) }
}

/// The maker, in units at 1080 from the picker column's top (P2.4): its title line, the kept crosshairs' strip (six
/// places 103u x 64u, 8u apart), the line of their keys, the five tabs, the rows (52u apart, 36u tall; the control at
/// 160u in, a slider 300u wide) and the share code's line
const M_HEAD: [f32; 2] = [0.0, 32.0];
const M_SLOTS_Y: f32 = 56.0;
const M_SLOT: [f32; 2] = [103.0, 64.0];
const M_KEYS: [f32; 2] = [126.0, 30.0];
const M_TABS: [f32; 2] = [186.0, 40.0];
const M_ROWS_Y: f32 = 242.0;
const M_ROW: [f32; 2] = [52.0, 36.0];
const M_CONTROL_X: f32 = 160.0;
const M_SLIDER_W: f32 = 300.0;
const M_CODE: [f32; 2] = [8.0, 24.0];
/// The most rows a tab has (COLOUR's six and EACH SIGHT'S OWN SIZE)
pub const MAKER_ROWS: usize = 7;
pub const MAKER_TABS: usize = 5;

#[derive(Clone, Debug)]
pub struct MakerRects {
    pub head: R,
    pub rule1_y: f32,
    pub slots: [R; super::crosshair::custom::SLOTS],
    pub keys_line: R,
    pub rule2_y: f32,
    pub tabs: [R; MAKER_TABS],
    pub rows: Vec<R>,
    pub control_x: f32,
    pub slider_w: f32,
    pub code: R,
}

pub fn maker_rects(b: &Body, rows: usize) -> MakerRects {
    let u = b.u;
    let c = &b.column;
    let y = |v: f32| c.y + v * u;
    let head = R::new(c.x, y(M_HEAD[0]), c.w, M_HEAD[1] * u);
    let slots = std::array::from_fn(|k| R::new(c.x + k as f32 * (M_SLOT[0] + TAB_GAP) * u, y(M_SLOTS_Y), M_SLOT[0] * u, M_SLOT[1] * u));
    let keys_line = R::new(c.x, y(M_KEYS[0]), c.w, M_KEYS[1] * u);
    let tab_w = (c.w - (MAKER_TABS - 1) as f32 * TAB_GAP * u) / MAKER_TABS as f32;
    let tabs = std::array::from_fn(|k| R::new(c.x + k as f32 * (tab_w + TAB_GAP * u), y(M_TABS[0]), tab_w, M_TABS[1] * u));
    let rows: Vec<R> = (0..rows).map(|k| R::new(c.x, y(M_ROWS_Y) + k as f32 * M_ROW[0] * u, c.w, M_ROW[1] * u)).collect();
    let last = rows.last().map_or(y(M_ROWS_Y), |r| r.bottom());
    let code = R::new(c.x, last + M_CODE[0] * u, c.w, M_CODE[1] * u);
    let rule1_y = (head.bottom() + slots[0].y) / 2.0;
    let rule2_y = (keys_line.bottom() + tabs[0].y) / 2.0;
    MakerRects { head, rule1_y, slots, keys_line, rule2_y, tabs, rows, control_x: c.x + M_CONTROL_X * u, slider_w: M_SLIDER_W * u, code }
}

/// A popover `w` x `h` under `anchor` at the controls' place, above it when there is no room under it, kept in the column
pub fn popover(b: &Body, anchor: &R, w: f32, h: f32) -> R {
    let c = &b.column;
    let x = (c.x + M_CONTROL_X * b.u).min(c.right() - w).max(c.x);
    let under = anchor.bottom() + 4.0 * b.u;
    let y = if under + h <= c.bottom() { under } else { (anchor.y - 4.0 * b.u - h).max(c.y) };
    R::new(x, y, w.min(c.w), h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [[f32; 2]; 5] = [[1280.0, 720.0], [1920.0, 1080.0], [2560.0, 1440.0], [3840.0, 2160.0], [3440.0, 1440.0]];

    fn inside(outer: &R, r: &R) -> bool {
        outer.contains(r)
    }

    #[test]
    fn rows_wrap_chips_inside_the_column() {
        for size in SIZES {
            let b = body(size);
            let u = b.u;
            // A family with six chips of 150u, one with none, one with two short chips
            let rows = picker_rows(&b, &[vec![150.0 * u; 6], vec![], vec![60.0 * u; 2]], 0.0);
            assert_eq!(rows.len(), 3);
            for r in &rows {
                for c in &r.chips {
                    assert!(c.right() <= r.row.right() - 16.0 * u + 0.01, "{size:?}: a chip passes the row's edge");
                    assert!(inside(&r.row, c));
                }
                assert!(inside(&r.row, &r.thumb) && inside(&r.row, &r.name));
            }
            let lines = |r: &PickRow| r.chips.iter().map(|c| (c.y * 100.0).round() as i64).collect::<std::collections::BTreeSet<_>>().len().max(1);
            assert!(lines(&rows[0]) > 1, "six wide chips wrap");
            for r in &rows {
                assert!((r.row.h - (76.0 + 36.0 * (lines(r) as f32 - 1.0)) * u).abs() < 0.01, "{size:?}: a row is 76u, 36u more a line");
            }
            assert!((rows[1].row.y - rows[0].row.bottom() - 8.0 * u).abs() < 0.01, "rows are 8u apart");
            // A single chip wider than the line is cut to it
            let one = picker_rows(&b, &[vec![2000.0 * u]], 0.0);
            assert!(one[0].chips[0].right() <= one[0].row.right() - 16.0 * u + 0.01);
        }
    }

    #[test]
    fn nothing_overlaps_the_stage_but_the_loupe() {
        for size in SIZES {
            let b = body(size);
            assert!(inside(&b.stage, &b.loupe), "{size:?}: the loupe is on the stage");
            let mut others = vec![b.title, b.keys, b.caption, b.caption2, b.strip_title, b.column];
            others.extend(b.tabs);
            others.extend(b.tiles);
            let k = kenney(&b, 200, 0);
            others.extend(k.controls);
            others.push(k.families);
            others.extend(k.tiles.iter().map(|(_, r)| *r));
            others.push(stock(&b).row);
            others.push(custom(&b).row);
            others.extend(picker_rows(&b, &vec![vec![100.0; 3]; 6], 0.0).iter().map(|r| r.row));
            for o in others {
                assert!(!o.overlaps(&b.stage), "{size:?}: {o:?} overlaps the stage {:?}", b.stage);
            }
        }
    }

    #[test]
    fn picker_and_stage_share_top_and_bottom() {
        for size in SIZES {
            let b = body(size);
            let u = b.u;
            assert!((b.tabs[0].y - b.stage.y).abs() <= 8.0 * u, "{size:?}: the tabs start where the stage does");
            let strip_bottom = b.tiles.iter().map(|t| t.bottom()).fold(0.0, f32::max);
            assert!((b.column.bottom() - strip_bottom).abs() <= 8.0 * u, "{size:?}: the picker ends where the strip does");
            assert!((b.content.bottom() - b.column.bottom()).abs() < 0.01);
        }
    }

    #[test]
    fn every_size_fits_at_720_1080_1440_4k_ultrawide() {
        for size in SIZES {
            let b = body(size);
            let u = b.u;
            let window = R::new(0.0, 0.0, size[0], size[1]);
            let boxed = super::super::ops_layout::wide_box(size);
            let mut all = vec![b.title, b.keys, b.column, b.content, b.stage, b.loupe, b.caption, b.caption2, b.strip_title];
            all.extend(b.tabs);
            all.extend(b.tiles);
            for r in &all {
                assert!(inside(&window, r) && inside(&boxed, r), "{size:?}: {r:?} leaves the 16:9 box");
            }
            // Above the foot strip (56u) with room
            assert!(all.iter().all(|r| r.bottom() <= size[1] - 56.0 * u), "{size:?}: a part runs into the foot");
            // The stage is 16:9, the tiles side by side inside its width, the tabs side by side inside the column
            assert!((b.stage.w / b.stage.h - 16.0 / 9.0).abs() < 0.01);
            assert!(b.tiles.windows(2).all(|w| !w[0].overlaps(&w[1]) && w[0].right() < w[1].x));
            assert!(b.tiles.iter().all(|t| t.x >= b.stage.x - 0.01 && t.right() <= b.stage.right() + 0.01));
            assert!(b.tabs.windows(2).all(|w| !w[0].overlaps(&w[1])) && b.tabs.iter().all(|t| inside(&b.column, t)));
            // Every category's body stays in the content area, and so does the maker's
            let k = kenney(&b, 200, 3);
            for r in k.controls.iter().chain(k.tiles.iter().map(|(_, r)| r)).chain([&k.grid, &k.families]) {
                assert!(inside(&b.content, r), "{size:?}: Kenney's {r:?}");
            }
            // The families' chips sit between the rule and the grid, and the grid shows at least two lines
            assert!(k.families.y > k.rule_y && k.families.bottom() < k.grid.y, "{size:?}");
            assert!(k.lines >= 2, "{size:?}: {} lines", k.lines);
            assert!(k.tiles.windows(2).all(|w| !w[0].1.overlaps(&w[1].1)));
            assert_eq!(k.tiles.first().map(|t| t.0), Some(3 * KENNEY_PER_ROW), "the grid scrolled three lines shows from the 25th");
            for r in [stock(&b).row, stock(&b).note, custom(&b).row, custom(&b).note, maker(&b)] {
                assert!(inside(&b.content, &r) || inside(&b.column, &r), "{size:?}: {r:?}");
            }
            // The stage's column and the picker's are apart by the gutter
            assert!(b.stage.x - b.column.right() >= 24.0 * u - 0.01);
        }
    }

    #[test]
    fn a_scrolled_picker_moves_its_rows_and_keeps_them_in_order() {
        let b = body([1920.0, 1080.0]);
        let rows = picker_rows(&b, &vec![vec![80.0; 2]; 3], 30.0);
        let still = picker_rows(&b, &vec![vec![80.0; 2]; 3], 0.0);
        assert!((still[0].row.y - rows[0].row.y - 30.0).abs() < 0.01);
        assert!((still[0].row.y - b.content.y).abs() < 0.01, "the first row starts at the content's top");
    }

    #[test]
    fn the_custom_list_and_the_maker_fit_at_every_size() {
        for size in SIZES {
            let b = body(size);
            let l = custom_list(&b, 6);
            assert_eq!(l.rows.len(), 6);
            for r in l.rows.iter().chain([&l.new, &l.bloom, &l.note]) {
                assert!(inside(&b.content, r), "{size:?}: {r:?}");
            }
            assert!(l.rows.windows(2).all(|w| !w[0].overlaps(&w[1])) && !l.rows[5].overlaps(&l.new) && !l.new.overlaps(&l.bloom));
            let m = maker_rects(&b, MAKER_ROWS);
            let mut all = vec![m.head, m.keys_line, m.code];
            all.extend(m.slots);
            all.extend(m.tabs);
            all.extend(m.rows.iter().copied());
            for r in &all {
                assert!(inside(&b.column, r), "{size:?}: {r:?} outside the column");
                assert!(!r.overlaps(&b.stage), "{size:?}: {r:?}");
            }
            for (i, a) in all.iter().enumerate() {
                for c in &all[i + 1..] {
                    assert!(!a.overlaps(c), "{size:?}: {a:?} and {c:?}");
                }
            }
            // Every row's control starts at the same place, the slider fits in the row
            assert!(m.rows.iter().all(|r| (r.x - b.column.x).abs() < 0.01));
            assert!(m.control_x + m.slider_w < b.column.right());
            // A popover under a row stays in the column, flipped above when it would leave it
            let p = popover(&b, &m.rows[MAKER_ROWS - 1], 340.0 * b.u, 200.0 * b.u);
            assert!(inside(&b.column, &p), "{size:?}: {p:?}");
        }
    }
}
