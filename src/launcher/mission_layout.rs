//! The launcher's MISSION page (custom mission), laid out: every rectangle of the page from the window's size, with
//! no drawing types in it (the page reads these and draws). Three body columns on the page grid: the mission type,
//! difficulty, terrorists and operatives on the left; the level list in the middle; the chosen level's pictures,
//! facts, plan and action row on the right. Every block has its own room: the tests check that no two overlap at
//! 720, 1080 and ultrawide sizes.

use super::ops_layout::{page_grid, shared, R};

/// NUMBER OF TERRORISTS for a level that takes it: the four stepper bitmaps (`wpc_begin/back/forward/end_btn`) round a typed field, a slider under
/// it and the range line ("1 to n for this level")
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trio {
    pub begin: R,
    pub back: R,
    pub field: R,
    pub forward: R,
    pub end: R,
    /// The slider's track with room for its thumb
    pub slider: R,
    pub range_text: R,
}

/// The MEN PER TEAM control in the operatives row: "-", the size, "+", then the range and the total
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Men {
    pub minus: R,
    pub value: R,
    pub plus: R,
    pub note: R,
}

/// The MISSION page
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub u: f32,
    /// The left column's section words, from the string table (CMW_LIST_1 with LT / RT round it, CMW_LIST_3,
    /// CMW_TERRORISTS_LABEL), then the operatives control's
    pub labels: [R; 4],
    /// One row a mission type
    pub types: Vec<R>,
    /// RECRUIT, VETERAN, ELITE, each with its medal
    pub difficulties: [R; 3],
    /// The room under the terrorists' label: the trio, or the CMW_TERRORISTS_HELP note for a type without terrorists
    pub terrorists_room: R,
    pub terrorists: Option<Trio>,
    /// The operatives control's row, and the MEN PER TEAM control in it
    pub operatives: R,
    pub men: Men,
    /// MISSION LEVEL and the count
    pub list_head: R,
    /// The Find box's key ("/"), left of the box
    pub find_key: R,
    pub find: R,
    /// FAVORITES, Sort
    pub filters: [R; 2],
    /// The rows' window: rows outside it are not drawn, a row across its foot is clipped
    pub list: R,
    /// One row a level, scrolled
    pub rows: Vec<R>,
    pub scrollbar: R,
    pub picture: R,
    /// The next three pictures stacked right of the picture (none when the column has no room for them)
    pub filmstrip: Vec<R>,
    pub title: R,
    pub facts: R,
    /// The "Wins" lead-in and the medal line
    pub wins: R,
    pub plan_row: R,
    pub action: R,
    /// The locked level's note, over the action row
    pub note: R,
}

/// The parts of one level row: the picture's black well, the map name over the game and operation line, the medal
/// and the LOCKED tag at the row's right end
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RowParts {
    pub well: R,
    pub name: R,
    pub sub: R,
    pub medal: R,
    pub locked: R,
}

// The values below are at u = 1 (`ops_layout::unit`).

/// A section word's line (room for the LT / RT prompts round MISSION TYPE), the room between it and its block, and
/// between one block and the next section
const LABEL_H: f32 = 24.0;
const LABEL_GAP: f32 = 8.0;
const SECTION_GAP: f32 = 16.0;
/// A mission type's and a difficulty's row, and the room between rows
const PICK_ROW: f32 = 42.0;
const ROW_GAP: f32 = 4.0;
/// The terrorists' room: the stepper's band, the slider and the range line
const TRIO_H: f32 = 104.0;
/// A stepper bitmap (frame 0, 20x21) at 2x, its top in the band, its room from the column's edge and from the next one
const STEP: [f32; 2] = [40.0, 42.0];
const STEP_Y: f32 = 7.0;
const STEP_IN: f32 = 12.0;
const STEP_GAP: f32 = 6.0;
/// The typed field in the middle of the band and its top
const FIELD: [f32; 2] = [84.0, 40.0];
const FIELD_Y: f32 = 8.0;
/// The slider (its 4u track and the 16u thumb round it) and the range line under it
const SLIDER_Y: f32 = 64.0;
const SLIDER_H: f32 = 16.0;
const RANGE_Y: f32 = 84.0;
const RANGE_H: f32 = 18.0;
/// The operatives control's row
const OPERATIVES_H: f32 = 36.0;
/// The MEN PER TEAM control: the size's box between its "-" and "+" (each as wide as the row is tall)
const MEN_VALUE_W: f32 = 48.0;
/// The level list's head and filter lines, the Find box, its key's room, FAVORITES and Sort
const HEAD_H: f32 = 32.0;
const LINE_GAP: f32 = 8.0;
const FIND_W: f32 = 300.0;
const KEY_W: f32 = 32.0;
const KEY_H: f32 = 28.0;
const FAVORITES_W: f32 = 132.0;
const SORT_W: f32 = 160.0;
/// A level row and the room between rows; the scroll bar's width and its room right of the rows
const LEVEL_ROW: f32 = 64.0;
const BAR_W: f32 = 6.0;
const BAR_GAP: f32 = 6.0;
/// Inside a level row: the picture's well and its inset, the words' room from the well, the two lines' tops and
/// heights, the medal at 2x (the strip's 30x16 rows), the LOCKED tag's room and its line, the row's right inset and
/// the medal's right edge from it
const WELL: [f32; 2] = [69.0, 52.0];
const WELL_IN: f32 = 6.0;
const WORDS_GAP: f32 = 16.0;
const NAME_Y: f32 = 12.0;
const NAME_H: f32 = 20.0;
const SUB_Y: f32 = 34.0;
const SUB_H: f32 = 18.0;
const MEDAL: [f32; 2] = [60.0, 32.0];
const LOCKED_W: f32 = 62.0;
const LOCKED_H: f32 = 24.0;
const ROW_IN: f32 = 16.0;
const MEDAL_TO_END: f32 = 70.0;
/// The right column: the picture (4:3), the room between it and the stacked next pictures, the right column's
/// design width (the filmstrip shows only at its full width), the title, facts and wins lines and the PLAN row, and the
/// room between them
const PICTURE: [f32; 2] = [560.0, 420.0];
const PICTURE_GAP: f32 = 16.0;
const RIGHT_W: f32 = 752.0;
const FILM_GAP: f32 = 8.0;
const TITLE_H: f32 = 26.0;
const FACTS_H: f32 = 24.0;
const WINS_H: f32 = 32.0;
const PLAN_GAP: f32 = 24.0;
const PLAN_H: f32 = 40.0;
/// The next pictures shown beside the picture
const FILM: usize = 3;

/// The parts of a level row `row` at unit `u`
pub fn row_parts(row: R, u: f32) -> RowParts {
    let end = row.right() - ROW_IN * u;
    let well = R::new(row.x + WELL_IN * u, row.y + WELL_IN * u, WELL[0] * u, WELL[1] * u);
    let locked = R::new(end - LOCKED_W * u, row.y + (row.h - LOCKED_H * u) / 2.0, LOCKED_W * u, LOCKED_H * u);
    let medal = R::new(end - MEDAL_TO_END * u - MEDAL[0] * u, row.y + (row.h - MEDAL[1] * u) / 2.0, MEDAL[0] * u, MEDAL[1] * u);
    let words_x = well.right() + WORDS_GAP * u;
    let words_w = (medal.x - WORDS_GAP * u - words_x).max(0.0);
    RowParts {
        well,
        name: R::new(words_x, row.y + NAME_Y * u, words_w, NAME_H * u),
        sub: R::new(words_x, row.y + SUB_Y * u, words_w, SUB_H * u),
        medal,
        locked,
    }
}

/// The page at a window size: `types` mission types, `rows` levels with the list scrolled `scroll` points down (held
/// to the list's length), the trio only when the type takes a number of terrorists. The left column holds the six
/// mission types the spec lists inside the body; more types would run past its foot
pub fn layout(size: [f32; 2], types: usize, rows: usize, scroll: f32, takes_terrorists: bool) -> Layout {
    let g = page_grid(size);
    let u = g.u;
    let foot = shared(size).body.bottom();

    // Left: the four sections down the column, each a label over its block
    let (lx, lw) = (g.left.x, g.left.w);
    let picks = |top: f32, n: usize| -> Vec<R> { (0..n).map(|k| R::new(lx, top + k as f32 * (PICK_ROW + ROW_GAP) * u, lw, PICK_ROW * u)).collect() };
    let label = |top: f32| R::new(lx, top, lw, LABEL_H * u);
    let under = |r: &R| r.bottom() + LABEL_GAP * u;
    let after = |bottom: f32| bottom + SECTION_GAP * u;
    let type_label = label(g.left.y);
    let type_rows = picks(under(&type_label), types);
    let types_end = type_rows.last().map_or(type_label.bottom(), |r| r.bottom());
    let diff_label = label(after(types_end));
    let diff_rows = picks(under(&diff_label), 3);
    let difficulties = [diff_rows[0], diff_rows[1], diff_rows[2]];
    let terror_label = label(after(difficulties[2].bottom()));
    let terrorists_room = R::new(lx, under(&terror_label), lw, TRIO_H * u);
    let terrorists = takes_terrorists.then(|| {
        let (x, y) = (terrorists_room.x, terrorists_room.y);
        let step = |at: f32| R::new(at, y + STEP_Y * u, STEP[0] * u, STEP[1] * u);
        let begin = step(x + STEP_IN * u);
        let back = step(begin.right() + STEP_GAP * u);
        let end = step(terrorists_room.right() - STEP_IN * u - STEP[0] * u);
        let forward = step(end.x - STEP_GAP * u - STEP[0] * u);
        Trio {
            begin,
            back,
            field: R::new(x + (lw - FIELD[0] * u) / 2.0, y + FIELD_Y * u, FIELD[0] * u, FIELD[1] * u),
            forward,
            end,
            slider: R::new(x, y + SLIDER_Y * u, lw, SLIDER_H * u),
            range_text: R::new(x, y + RANGE_Y * u, lw, RANGE_H * u),
        }
    });
    let ops_label = label(after(terrorists_room.bottom()));
    let operatives = R::new(lx, under(&ops_label), lw, OPERATIVES_H * u);
    let men = {
        let side = operatives.h;
        let minus = R::new(operatives.x, operatives.y, side, side);
        let value = R::new(minus.right() + LINE_GAP * u, operatives.y, MEN_VALUE_W * u, side);
        let plus = R::new(value.right() + LINE_GAP * u, operatives.y, side, side);
        let note_x = plus.right() + LINE_GAP * u;
        Men { minus, value, plus, note: R::new(note_x, operatives.y, (operatives.right() - note_x).max(0.0), side) }
    };

    // Middle: the head line (MISSION LEVEL and the count, Find at its right), the filter line, then the rows down to
    // the body's foot with the scroll bar right of them
    let (mx, top) = (g.middle.x, g.middle.y);
    let rows_w = g.middle.w - BAR_GAP * u - BAR_W * u;
    let rows_right = mx + rows_w;
    let find = R::new(rows_right - FIND_W * u, top, FIND_W * u, HEAD_H * u);
    let find_key = R::new(find.x - LINE_GAP * u - KEY_W * u, top + (HEAD_H - KEY_H) * u / 2.0, KEY_W * u, KEY_H * u);
    let list_head = R::new(mx, top, (find_key.x - LINE_GAP * u - mx).max(0.0), HEAD_H * u);
    let filter_y = list_head.bottom() + LINE_GAP * u;
    let sort = R::new(rows_right - SORT_W * u, filter_y, SORT_W * u, HEAD_H * u);
    let favorites = R::new(sort.x - LINE_GAP * u - FAVORITES_W * u, filter_y, FAVORITES_W * u, HEAD_H * u);
    let list_y = sort.bottom() + LINE_GAP * u;
    let list = R::new(mx, list_y, rows_w, (foot - list_y).max(0.0));
    let pitch = (LEVEL_ROW + ROW_GAP) * u;
    let total = (rows as f32 * pitch - ROW_GAP * u).max(0.0);
    let scrolled = scroll.clamp(0.0, (total - list.h).max(0.0));
    let level_rows = (0..rows).map(|k| R::new(mx, list.y + k as f32 * pitch - scrolled, rows_w, LEVEL_ROW * u)).collect();
    let scrollbar = R::new(rows_right + BAR_GAP * u, list.y, BAR_W * u, list.h);

    // Right: the picture with the next ones stacked beside it, the title, facts and wins lines, the PLAN row, the
    // locked note and the action row on the page grid's line
    let (rx, rw) = (g.right.x, g.right.w);
    let pw = (PICTURE[0] * u).min(rw);
    let picture = R::new(rx, g.right.y, pw, pw * PICTURE[1] / PICTURE[0]);
    let film_w = rw - pw - PICTURE_GAP * u;
    let film_full = (RIGHT_W - PICTURE[0] - PICTURE_GAP) * u;
    let filmstrip = if film_w + 0.01 >= film_full {
        let fh = film_w * PICTURE[1] / PICTURE[0];
        (0..FILM).map(|k| R::new(picture.right() + PICTURE_GAP * u, picture.y + k as f32 * (fh + FILM_GAP * u), film_w, fh)).collect()
    } else {
        Vec::new()
    };
    let title = R::new(rx, picture.bottom() + PICTURE_GAP * u, rw, TITLE_H * u);
    let facts = R::new(rx, title.bottom() + LINE_GAP * u, rw, FACTS_H * u);
    let wins = R::new(rx, facts.bottom() + SECTION_GAP * u, rw, WINS_H * u);
    let plan_row = R::new(rx, wins.bottom() + PLAN_GAP * u, rw, PLAN_H * u);
    let action = R::new(rx, g.action.y, rw, g.action.h);
    let note_y = plan_row.bottom() + SECTION_GAP * u;
    let note = R::new(rx, note_y, rw, (action.y - SECTION_GAP * u - note_y).max(0.0));

    Layout {
        u,
        labels: [type_label, diff_label, terror_label, ops_label],
        types: type_rows,
        difficulties,
        terrorists_room,
        terrorists,
        operatives,
        men,
        list_head,
        find_key,
        find,
        filters: [favorites, sort],
        list,
        rows: level_rows,
        scrollbar,
        picture,
        filmstrip,
        title,
        facts,
        wins,
        plan_row,
        action,
        note,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [[f32; 2]; 6] = [[1280.0, 720.0], [1920.0, 1080.0], [1920.0, 1200.0], [2560.0, 1080.0], [3440.0, 1440.0], [5120.0, 1440.0]];

    fn no_overlaps(what: &str, size: [f32; 2], parts: &[(String, R)]) {
        for (i, (a, ra)) in parts.iter().enumerate() {
            for (b, rb) in &parts[i + 1..] {
                assert!(!ra.overlaps(rb), "{what} at {size:?}: {a} {ra:?} overlaps {b} {rb:?}");
            }
        }
    }

    fn inside(what: &str, outer: &R, inner: &[(String, R)]) {
        for (n, r) in inner {
            assert!(outer.contains(r), "{what}: {n} {r:?} is outside {outer:?}");
        }
    }

    fn named(parts: &[(&str, R)]) -> Vec<(String, R)> {
        parts.iter().map(|(n, r)| (n.to_string(), *r)).collect()
    }

    /// The page's blocks: everything but the rows (they scroll under the list's window)
    fn blocks(l: &Layout) -> Vec<(String, R)> {
        let mut out = named(&[("type label", l.labels[0]), ("difficulty label", l.labels[1]), ("terrorists label", l.labels[2]), ("operatives label", l.labels[3])]);
        out.extend(l.types.iter().enumerate().map(|(k, r)| (format!("type {k}"), *r)));
        out.extend(l.difficulties.iter().enumerate().map(|(k, r)| (format!("difficulty {k}"), *r)));
        out.extend(named(&[
            ("terrorists room", l.terrorists_room),
            ("operatives", l.operatives),
            ("list head", l.list_head),
            ("find key", l.find_key),
            ("find", l.find),
            ("favorites", l.filters[0]),
            ("sort", l.filters[1]),
            ("list", l.list),
            ("scrollbar", l.scrollbar),
            ("picture", l.picture),
            ("title", l.title),
            ("facts", l.facts),
            ("wins", l.wins),
            ("plan row", l.plan_row),
            ("note", l.note),
            ("action", l.action),
        ]));
        out.extend(l.filmstrip.iter().enumerate().map(|(k, r)| (format!("filmstrip {k}"), *r)));
        out
    }

    #[test]
    fn mission_layout_has_no_overlaps_at_720_1080_and_ultrawide() {
        for size in SIZES {
            for takes in [true, false] {
                let l = layout(size, 6, 124, 0.0, takes);
                let u = l.u;
                assert!(u > 0.0, "the unit at {size:?}");
                assert_eq!(l.types.len(), 6, "one row a type");
                assert_eq!(l.rows.len(), 124, "one row a level");
                let parts = blocks(&l);
                no_overlaps("mission", size, &parts);
                // Every block inside the body: under the header, over the roster strip's rule, inside the margins
                let body = shared(size).body;
                inside(&format!("the body at {size:?}"), &body, &parts);
                let g = page_grid(size);
                assert!(parts.iter().all(|(_, r)| !r.overlaps(&g.header) && !r.overlaps(&g.strip)), "header and strip are free at {size:?}");
                // The rows seen do not overlap one another nor the scroll bar, and each one's parts stay in it
                let seen: Vec<(String, R)> = l.rows.iter().enumerate().filter(|(_, r)| r.overlaps(&l.list)).map(|(k, r)| (format!("row {k}"), *r)).collect();
                assert!(seen.len() >= 5, "rows are seen at {size:?}");
                let mut with_bar = seen.clone();
                with_bar.push(("scrollbar".to_string(), l.scrollbar));
                no_overlaps("rows", size, &with_bar);
                for (_, r) in &seen {
                    let p = row_parts(*r, u);
                    let ps = named(&[("well", p.well), ("name", p.name), ("sub", p.sub), ("medal", p.medal), ("locked", p.locked)]);
                    inside("a row", r, &ps);
                    no_overlaps("a row's parts", size, &ps);
                }
                // The types and difficulties: 42u rows, 4u apart
                for k in 0..5 {
                    assert!((l.types[k + 1].y - l.types[k].bottom() - 4.0 * u).abs() < 0.01 && (l.types[k].h - 42.0 * u).abs() < 0.01);
                }
                for k in 0..2 {
                    assert!((l.difficulties[k + 1].y - l.difficulties[k].bottom() - 4.0 * u).abs() < 0.01 && (l.difficulties[k].h - 42.0 * u).abs() < 0.01);
                }
                if let Some(t) = l.terrorists {
                    let ps = named(&[("begin", t.begin), ("back", t.back), ("field", t.field), ("forward", t.forward), ("end", t.end), ("slider", t.slider), ("range", t.range_text)]);
                    inside("the terrorists' room", &l.terrorists_room, &ps);
                    no_overlaps("the trio", size, &ps);
                    assert!(t.begin.x < t.back.x && t.back.right() <= t.field.x && t.field.right() <= t.forward.x && t.forward.right() <= t.end.x, "begin, back, field, forward, end in order");
                    assert!(t.slider.y >= t.field.bottom() && t.range_text.y >= t.slider.bottom(), "the slider under the field, the range under the slider");
                }
            }
        }
        // At 1080 the values are the design's
        let l = layout([1920.0, 1080.0], 6, 124, 0.0, true);
        assert_eq!((l.picture.x, l.picture.y, l.picture.w, l.picture.h), (1136.0, 96.0, 560.0, 420.0));
        assert_eq!(l.filmstrip.len(), 3, "the next three pictures");
        assert_eq!(l.plan_row.h, 40.0);
        assert_eq!((l.action.y, l.action.h), (768.0, 48.0), "the action row on the page grid's line");
        assert_eq!(l.find.w, 300.0);
        assert!(l.find.x > l.list_head.right() && l.find_key.x >= l.list_head.right() && l.find_key.right() <= l.find.x);
        assert_eq!(l.find.right(), l.filters[1].right(), "Find and Sort end at the rows' right edge");
        let t = l.terrorists.unwrap();
        assert_eq!((t.begin.w, t.begin.h), (40.0, 42.0), "the stepper bitmaps at 2x");
    }

    #[test]
    fn the_list_scrolls_and_clips_at_the_body_foot() {
        let size = [1920.0, 1080.0];
        let l = layout(size, 6, 124, 0.0, true);
        assert_eq!(l.list.bottom(), shared(size).body.bottom(), "the list runs to the body's foot");
        assert_eq!(l.list.bottom(), 832.0);
        assert_eq!(l.rows[0].y, l.list.y, "unscrolled, the first row at the list's top");
        assert!((l.rows[1].y - l.rows[0].y - 68.0).abs() < 0.01 && l.rows[0].h == 64.0, "64u rows, 4u apart");
        assert!(l.rows.iter().any(|r| r.y < l.list.bottom() && r.bottom() > l.list.bottom()), "a row runs across the foot: it is clipped there");
        assert_eq!((l.scrollbar.y, l.scrollbar.h), (l.list.y, l.list.h), "the scroll bar's track is the list's height");
        assert!(l.scrollbar.x >= l.list.right(), "the scroll bar right of the rows");
        // Scrolled 100 points, every row moves up 100
        let s = layout(size, 6, 124, 100.0, true);
        for k in [0, 1, 50, 123] {
            assert!((s.rows[k].y - (l.rows[k].y - 100.0)).abs() < 0.01);
        }
        // Scrolled past the end: the last row ends on the foot
        let e = layout(size, 6, 124, 1.0e6, true);
        assert!((e.rows[123].bottom() - e.list.bottom()).abs() < 0.01, "{:?} {:?}", e.rows[123], e.list);
        // A list that fits does not scroll
        let f = layout(size, 6, 3, 500.0, true);
        assert_eq!(f.rows[0].y, f.list.y);
        // The rows keep their places at 720 in units
        let small = layout([1280.0, 720.0], 6, 124, 0.0, true);
        assert!((small.list.bottom() - 832.0 * small.u).abs() < 0.01);
        assert!((small.rows[0].h - 64.0 * small.u).abs() < 0.01);
    }

    #[test]
    fn a_type_without_terrorists_has_no_trio() {
        for size in SIZES {
            let l = layout(size, 6, 10, 0.0, false);
            assert!(l.terrorists.is_none(), "no trio at {size:?}");
            assert!(l.terrorists_room.h > 0.0, "the room keeps the game's note");
            let t = layout(size, 6, 10, 0.0, true);
            assert!(t.terrorists.is_some());
            assert_eq!(t.terrorists_room, l.terrorists_room, "the column does not move between types");
            assert_eq!(t.operatives, l.operatives);
        }
    }

    #[test]
    fn the_locked_tag_ends_the_row_and_the_medal_sits_left_of_it() {
        for size in SIZES {
            let l = layout(size, 6, 10, 0.0, true);
            let u = l.u;
            let row = l.rows[0];
            let p = row_parts(row, u);
            assert!((p.locked.right() - (row.right() - 16.0 * u)).abs() < 0.01, "LOCKED ends the row, 16u in");
            assert!(p.medal.right() <= p.locked.x, "the medal left of LOCKED");
            assert!((p.medal.w - 60.0 * u).abs() < 0.01 && (p.medal.h - 32.0 * u).abs() < 0.01, "the medal at 2x");
            assert!(p.name.right() <= p.medal.x && p.sub.right() <= p.medal.x, "the words stop before the medal");
            assert!((p.well.w - 69.0 * u).abs() < 0.01 && (p.well.h - 52.0 * u).abs() < 0.01, "the picture 69x52u");
            assert!(p.well.right() < p.name.x, "the words right of the picture");
            assert!(p.name.bottom() <= p.sub.y, "the map name over the game and operation line");
            inside("the row", &row, &named(&[("well", p.well), ("name", p.name), ("sub", p.sub), ("medal", p.medal), ("locked", p.locked)]));
        }
    }
}
