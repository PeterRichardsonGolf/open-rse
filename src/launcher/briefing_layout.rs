//! The launcher's BRIEFING tab (its BRIEFING and INTEL sub-pages), laid out: every rectangle of the page from the
//! window's size, with no drawing types in it (the page reads these and draws). On the page grid: the sub-page chips
//! and the lists on the left; the photo well with its filmstrip and the globe, weather and forecast wells in the
//! middle; the heading, the brief's or entry's title and text and OBJECTIVES on the right. Only the left list and the
//! words change between the sub-pages: every other part stays where it is.

use super::ops_layout::{page_grid, R};

/// The tab's two sub-pages, in the chips' order
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubPage {
    Briefing,
    Intel,
}

/// The BRIEFING tab
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub u: f32,
    /// BRIEFING and INTEL, with room for the LT / RT prompts at their ends
    pub chips: [R; 2],
    /// BRIEFING: one row a brief, in display order (MISSION ORDERS last); INTEL: one row a category
    pub rows: Vec<R>,
    /// INTEL: the entry rows the column holds (the page shows its entries from its first shown one); BRIEFING: none
    pub entries: Vec<R>,
    /// The photo well: the mission photo (BRIEFING) or the entry's picture (INTEL)
    pub well: R,
    /// "Picture n of m", at the well's foot right
    pub caption: R,
    /// BRIEFING: one frame a mission photo in the well's foot; INTEL: none
    pub filmstrip: Vec<R>,
    /// The globe, weather and forecast wells
    pub strip: [R; 3],
    pub heading: R,
    /// "<location>, <date> <time>"
    pub place_line: R,
    pub rule: R,
    /// BRIEFING: the role title; INTEL: the entry's name
    pub title: R,
    /// The title line's right end: BRIEFING the voice state and X; INTEL the category tag
    pub voice: R,
    pub text: R,
    /// Only when the text is longer than its room
    pub scrollbar: Option<R>,
    /// OBJECTIVES: its rule, its header and its rows, pinned at the right column's foot
    pub objectives: R,
    /// The OBJECTIVES rows it has room for
    pub objective_rows: usize,
    /// The action row under the media and the words: secondaries left, NEXT: OPERATORS right
    pub action: R,
}

// The values below are at u = 1 (`ops_layout::unit`).

/// The chips' height, the room at each end for the LT / RT prompt (the 28u prompt picture and 8u), the gap between
/// the chips, and the room between the chips and the list
const CHIP_H: f32 = 48.0;
const CHIP_KEY: f32 = 36.0;
const CHIP_GAP: f32 = 4.0;
const LIST_GAP: f32 = 24.0;
/// A brief's row, the room between rows, and the gap before MISSION ORDERS
const BRIEF_ROW: f32 = 80.0;
const ROW_GAP: f32 = 8.0;
const ORDERS_GAP: f32 = 16.0;
/// A category's row, the gap between the categories and the entries, an entry's row
const CAT_ROW: f32 = 44.0;
const ENTRIES_GAP: f32 = 16.0;
const ENTRY_ROW: f32 = 48.0;
/// The photo well's height (its width is the middle column's), the gap to the strip under it and between its wells,
/// the globe's and the weather map's wells' widths (the forecast takes the rest of the column)
const WELL_H: f32 = 503.0;
const STRIP_GAP: f32 = 16.0;
const STRIP_SEP: f32 = 8.0;
const GLOBE_W: f32 = 360.0;
const WEATHER_W: f32 = 218.0;
/// The filmstrip's inset in the well, a frame at its largest and the gap between frames; the caption at the well's
/// foot right
const FILM_IN: f32 = 16.0;
const FRAME: [f32; 2] = [96.0, 72.0];
const FRAME_GAP: f32 = 8.0;
const CAPTION: [f32; 2] = [96.0, 30.0];
/// The right column: the heading's line, the place line's top and height, the rule's top, the room over the title
/// line, the title line, the voice state's room at its right end, the room before the text, the text's measure, the
/// scroll bar's gap and width, the room between the text and OBJECTIVES, OBJECTIVES' rule and header, an objective's
/// row
const HEADING_H: f32 = 26.0;
const PLACE_Y: f32 = 34.0;
const PLACE_H: f32 = 24.0;
const RULE_Y: f32 = 80.0;
const TITLE_GAP: f32 = 24.0;
const TITLE_H: f32 = 28.0;
const VOICE_W: f32 = 224.0;
const TEXT_GAP: f32 = 16.0;
const MEASURE: f32 = 680.0;
const BAR_GAP: f32 = 6.0;
const BAR_W: f32 = 6.0;
const OBJ_GAP: f32 = 16.0;
const OBJ_HEAD: f32 = 50.0;
const OBJ_ROW: f32 = 29.0;

/// `n` rows `h` tall down from `top`, `gap` apart, the last one `last_gap` under the one before it
fn stack(x: f32, w: f32, top: f32, n: usize, h: f32, gap: f32, last_gap: f32) -> Vec<R> {
    let mut y = top;
    (0..n)
        .map(|k| {
            if k > 0 {
                y += if k + 1 == n { last_gap } else { gap };
            }
            let r = R::new(x, y, w, h);
            y += h;
            r
        })
        .collect()
}

/// The tab at a window size: `briefs` briefs, `cats` categories, `entries` entries in the chosen category, `photos`
/// mission photos, the text `text_h` points tall when wrapped, `objective_rows` objectives. Briefs that would run past
/// the column's foot share its height; INTEL holds the entry rows the column has room for
#[allow(clippy::too_many_arguments)]
pub fn layout(size: [f32; 2], page: SubPage, briefs: usize, cats: usize, entries: usize, photos: usize, text_h: f32, objective_rows: usize) -> Layout {
    let g = page_grid(size);
    let u = g.u;
    let (lx, lw) = (g.left.x, g.left.w);

    // Left: the chips, then the lists
    let chip_w = (lw - 2.0 * CHIP_KEY * u - CHIP_GAP * u) / 2.0;
    let chip0 = R::new(lx + CHIP_KEY * u, g.left.y, chip_w, CHIP_H * u);
    let chips = [chip0, chip0.moved(chip_w + CHIP_GAP * u, 0.0)];
    let list_top = chip0.bottom() + LIST_GAP * u;
    let room = g.left.bottom() - list_top;
    let (rows, entry_rows) = match page {
        SubPage::Briefing => {
            let orders = if briefs >= 2 { ORDERS_GAP } else { ROW_GAP };
            let gaps = briefs.saturating_sub(2) as f32 * ROW_GAP * u + if briefs >= 2 { orders * u } else { 0.0 };
            let h = (BRIEF_ROW * u).min((room - gaps) / briefs.max(1) as f32);
            (stack(lx, lw, list_top, briefs, h, ROW_GAP * u, orders * u), Vec::new())
        }
        SubPage::Intel => {
            let cat_rows = stack(lx, lw, list_top, cats, CAT_ROW * u, ROW_GAP * u, ROW_GAP * u);
            let top = cat_rows.last().map_or(list_top, |r| r.bottom() + ENTRIES_GAP * u);
            let step = (ENTRY_ROW + ROW_GAP) * u;
            let fit = ((g.left.bottom() - top + ROW_GAP * u) / step + 1e-3).floor().max(0.0) as usize;
            (cat_rows, stack(lx, lw, top, entries.min(fit), ENTRY_ROW * u, ROW_GAP * u, ROW_GAP * u))
        }
    };

    // Middle: the photo well, the filmstrip in its foot, the strip under it
    let well = R::new(g.middle.x, g.middle.y, g.middle.w, WELL_H * u);
    let caption = R::new(well.right() - CAPTION[0] * u, well.bottom() - CAPTION[1] * u, CAPTION[0] * u, CAPTION[1] * u);
    let filmstrip = match page {
        SubPage::Intel => Vec::new(),
        SubPage::Briefing if photos == 0 => Vec::new(),
        SubPage::Briefing => {
            let x0 = well.x + FILM_IN * u;
            let room = caption.x - FILM_IN * u - x0;
            let fw = (FRAME[0] * u).min((room - (photos - 1) as f32 * FRAME_GAP * u) / photos as f32);
            let fh = fw * FRAME[1] / FRAME[0];
            let y = well.bottom() - FILM_IN * u - fh;
            (0..photos).map(|k| R::new(x0 + k as f32 * (fw + FRAME_GAP * u), y, fw, fh)).collect()
        }
    };
    let sy = well.bottom() + STRIP_GAP * u;
    let sh = g.middle.bottom() - sy;
    let globe = R::new(well.x, sy, GLOBE_W * u, sh);
    let weather = R::new(globe.right() + STRIP_SEP * u, sy, WEATHER_W * u, sh);
    let fx = weather.right() + STRIP_SEP * u;
    let forecast = R::new(fx, sy, well.right() - fx, sh);

    // Right: the heading, the place line, the rule, the title line, the text, OBJECTIVES at the foot
    let (rx, rw) = (g.right.x, g.right.w);
    let top = g.right.y;
    let heading = R::new(rx, top, rw, HEADING_H * u);
    let place_line = R::new(rx, top + PLACE_Y * u, rw, PLACE_H * u);
    let rule = R::new(rx, top + RULE_Y * u, rw, u);
    let ty = rule.y + TITLE_GAP * u;
    let voice = R::new(g.right.right() - VOICE_W * u, ty, VOICE_W * u, TITLE_H * u);
    let title = R::new(rx, ty, voice.x - TEXT_GAP * u - rx, TITLE_H * u);
    // OBJECTIVES takes at most half the room under the title line, so the text always keeps as much
    let text_y = title.bottom() + TEXT_GAP * u;
    let half = (g.right.bottom() - text_y - OBJ_GAP * u) * 0.5;
    let objective_rows = objective_rows.min(((half - OBJ_HEAD * u) / (OBJ_ROW * u)).floor().max(0.0) as usize);
    let obj_h = (OBJ_HEAD + OBJ_ROW * objective_rows as f32) * u;
    let objectives = R::new(rx, g.right.bottom() - obj_h, rw, obj_h);
    let text = R::new(rx, text_y, (MEASURE * u).min(rw - (BAR_GAP + BAR_W) * u), (objectives.y - OBJ_GAP * u - text_y).max(0.0));
    let scrollbar = (text_h > text.h + 0.01).then(|| R::new(text.right() + BAR_GAP * u, text.y, BAR_W * u, text.h));

    let action = R::new(g.middle.x, g.action.y, g.right.right() - g.middle.x, g.action.h);
    Layout {
        u,
        chips,
        rows,
        entries: entry_rows,
        well,
        caption,
        filmstrip,
        strip: [globe, weather, forecast],
        heading,
        place_line,
        rule,
        title,
        voice,
        text,
        scrollbar,
        objectives,
        objective_rows,
        action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [[f32; 2]; 6] = [[1280.0, 720.0], [1728.0, 1080.0], [1920.0, 1080.0], [2560.0, 1080.0], [3440.0, 1440.0], [3840.0, 2160.0]];

    fn both(size: [f32; 2], text_h: f32, rows: usize) -> [Layout; 2] {
        [layout(size, SubPage::Briefing, 5, 4, 3, 3, text_h, rows), layout(size, SubPage::Intel, 5, 4, 3, 3, text_h, rows)]
    }

    #[test]
    fn objectives_sit_at_the_same_place_on_both_sub_pages() {
        for size in SIZES {
            for rows in [0, 2, 5] {
                let [b, i] = both(size, 100.0, rows);
                let g = page_grid(size);
                assert!(b.objectives.h > 0.0, "OBJECTIVES has room at {size:?}");
                assert_eq!(b.objectives, i.objectives, "OBJECTIVES stays put at {size:?}");
                assert!(g.right.contains(&b.objectives), "OBJECTIVES is in the right column at {size:?}");
                assert!((b.objectives.bottom() - g.right.bottom()).abs() < 0.01, "OBJECTIVES is pinned at the column's foot at {size:?}");
                assert!(b.objectives.bottom() <= b.action.y, "OBJECTIVES is above NEXT at {size:?}");
                // Nothing else moves on LT / RT either
                assert_eq!((b.chips, b.well, b.caption, b.strip), (i.chips, i.well, i.caption, i.strip));
                assert_eq!((b.heading, b.place_line, b.rule, b.title, b.voice, b.text, b.action), (i.heading, i.place_line, i.rule, i.title, i.voice, i.text, i.action));
            }
        }
    }

    #[test]
    fn the_text_stops_above_objectives_and_scrolls_only_when_longer() {
        for size in SIZES {
            for rows in [0, 3, 6] {
                let short = layout(size, SubPage::Briefing, 5, 4, 3, 3, 10.0, rows);
                let u = short.u;
                assert!(short.text.h > 0.0, "the text has room at {size:?}");
                assert!(short.text.bottom() <= short.objectives.y, "the text stops above OBJECTIVES at {size:?}");
                assert!(short.text.y >= short.title.bottom(), "the text is under the title line at {size:?}");
                assert!(short.text.w <= 680.0 * u + 0.01, "the text's measure is 680u at most at {size:?}");
                assert_eq!(short.scrollbar, None, "a text that fits has no scroll bar at {size:?}");
                let fits = layout(size, SubPage::Intel, 5, 4, 3, 3, short.text.h, rows);
                assert_eq!(fits.scrollbar, None, "a text exactly its room has no scroll bar at {size:?}");
                let long = layout(size, SubPage::Intel, 5, 4, 3, 3, short.text.h * 2.0 + 10.0, rows);
                let bar = long.scrollbar.expect("a longer text has a scroll bar");
                assert_eq!(long.text, short.text, "the text's room does not change with its length at {size:?}");
                assert!(!bar.overlaps(&long.text) && bar.x >= long.text.right(), "the bar is right of the text at {size:?}");
                assert!((bar.y - long.text.y).abs() < 0.01 && (bar.h - long.text.h).abs() < 0.01, "the bar spans the text's room at {size:?}");
                assert!(page_grid(size).right.contains(&bar), "the bar is in the right column at {size:?}");
            }
        }
    }

    fn parts(l: &Layout) -> Vec<(String, R)> {
        let mut v = vec![("chip 0".into(), l.chips[0]), ("chip 1".into(), l.chips[1]), ("well".into(), l.well)];
        v.extend(l.rows.iter().enumerate().map(|(k, r)| (format!("row {k}"), *r)));
        v.extend(l.entries.iter().enumerate().map(|(k, r)| (format!("entry {k}"), *r)));
        v.extend(l.strip.iter().enumerate().map(|(k, r)| (format!("strip {k}"), *r)));
        for (n, r) in [("heading", l.heading), ("place", l.place_line), ("rule", l.rule), ("title", l.title), ("voice", l.voice)] {
            v.push((n.into(), r));
        }
        v.extend([("text".into(), l.text), ("objectives".into(), l.objectives), ("action".into(), l.action)]);
        v.extend(l.scrollbar.map(|r| ("scrollbar".into(), r)));
        v
    }

    #[test]
    fn no_part_overlaps_at_720_1080_and_ultrawide() {
        for size in SIZES {
            let g = page_grid(size);
            for (page, briefs, entries) in [(SubPage::Briefing, 1, 0), (SubPage::Briefing, 5, 0), (SubPage::Briefing, 10, 0), (SubPage::Intel, 5, 0), (SubPage::Intel, 5, 3), (SubPage::Intel, 5, 40)] {
                for text_h in [10.0, 5000.0] {
                    let l = layout(size, page, briefs, 4, entries, 4, text_h, 4);
                    let v = parts(&l);
                    for (k, (a, ra)) in v.iter().enumerate() {
                        assert!(ra.w > 0.0 && ra.h > 0.0, "{a} has room at {size:?} {page:?}");
                        assert!(ra.bottom() <= g.strip.y + 0.01 && ra.x >= -0.01 && ra.right() <= size[0] + 0.01, "{a} is in the body at {size:?}");
                        for (b, rb) in &v[k + 1..] {
                            assert!(!ra.overlaps(rb), "{a} {ra:?} overlaps {b} {rb:?} at {size:?} {page:?} {briefs} {entries}");
                        }
                    }
                    let lists: Vec<&R> = l.rows.iter().chain(&l.entries).chain(&l.chips).collect();
                    assert!(lists.iter().all(|r| g.left.contains(r)), "the lists are in the left column at {size:?} {page:?} {briefs} {entries}");
                    assert!(g.middle.contains(&l.well) && l.strip.iter().all(|r| g.middle.contains(r)), "the media are in the middle at {size:?}");
                    for r in [l.heading, l.place_line, l.rule, l.title, l.voice, l.text] {
                        assert!(g.right.contains(&r), "the words are in the right column at {size:?}");
                    }
                    assert!(l.well.contains(&l.caption), "the caption is in the well at {size:?}");
                    assert!(l.filmstrip.iter().all(|f| !f.overlaps(&l.caption)), "the filmstrip leaves the caption at {size:?}");
                    let want = match page {
                        SubPage::Briefing => briefs,
                        SubPage::Intel => 4,
                    };
                    assert_eq!(l.rows.len(), want, "one row a brief or category at {size:?} {page:?}");
                    if page == SubPage::Briefing {
                        assert!(l.entries.is_empty());
                    } else {
                        assert!(!l.entries.is_empty() || entries == 0);
                        assert!(l.entries.len() <= entries);
                    }
                }
            }
        }
    }

    #[test]
    fn objectives_never_squeeze_the_text_away() {
        for size in SIZES {
            let few = layout(size, SubPage::Briefing, 4, 4, 0, 3, 10.0, 2);
            assert_eq!(few.objective_rows, 2, "a few rows all show at {size:?}");
            let many = layout(size, SubPage::Briefing, 4, 4, 0, 3, 10.0, 40);
            assert!(many.objective_rows < 40 && many.objective_rows > 0, "many rows are cut at {size:?}: {}", many.objective_rows);
            assert!(many.text.h >= many.objectives.h - 0.01, "the text keeps at least OBJECTIVES' height at {size:?}");
            assert!(many.text.bottom() <= many.objectives.y && page_grid(size).right.contains(&many.objectives), "at {size:?}");
        }
    }

    #[test]
    fn the_layout_follows_the_owners_placement_at_1080() {
        let l = layout([1920.0, 1080.0], SubPage::Briefing, 4, 4, 0, 3, 10.0, 2);
        assert_eq!(l.well, R::new(392.0, 96.0, 720.0, 503.0), "the photo well is 720u wide, 503u tall");
        assert!((l.strip[0].y - l.well.bottom() - 16.0).abs() < 0.01, "the strip is 16u under the well");
        assert!((l.strip[1].x - l.strip[0].right() - 8.0).abs() < 0.01 && (l.strip[2].x - l.strip[1].right() - 8.0).abs() < 0.01, "the strip's wells are 8u apart");
        assert!((l.strip[2].right() - l.well.right()).abs() < 0.01 && (l.strip[0].bottom() - 744.0).abs() < 0.01, "the strip fills the column to the content's foot");
        assert_eq!(l.rows.iter().map(|r| r.h).collect::<Vec<_>>(), vec![80.0; 4], "brief rows are 80u");
        assert!((l.rows[3].y - l.rows[2].bottom() - 16.0).abs() < 0.01, "MISSION ORDERS comes after a 16u gap");
        assert_eq!(l.text.w, 680.0, "the text's measure is 680u");
        assert_eq!(l.action.y, 768.0);
        assert_eq!(l.action.x, 392.0, "the action row starts under the media");
        let i = layout([1920.0, 1080.0], SubPage::Intel, 4, 4, 3, 3, 10.0, 2);
        assert_eq!(i.rows.iter().map(|r| r.h).collect::<Vec<_>>(), vec![44.0; 4], "category rows are 44u");
        assert_eq!(i.entries.iter().map(|r| r.h).collect::<Vec<_>>(), vec![48.0; 3], "entry rows are 48u");
        assert!((i.entries[0].y - i.rows[3].bottom() - 16.0).abs() < 0.01, "the entries come 16u under the categories");
    }

    #[test]
    fn the_filmstrip_holds_one_frame_per_photo_inside_the_well() {
        for size in SIZES {
            for photos in [0, 1, 3, 10] {
                let l = layout(size, SubPage::Briefing, 3, 4, 0, photos, 10.0, 2);
                assert_eq!(l.filmstrip.len(), photos, "one frame a photo at {size:?}");
                for (k, f) in l.filmstrip.iter().enumerate() {
                    assert!(l.well.contains(f), "frame {k} is inside the well at {size:?}");
                    assert!(f.w > 0.0 && f.h > 0.0);
                    if k > 0 {
                        assert!(!f.overlaps(&l.filmstrip[k - 1]) && f.x > l.filmstrip[k - 1].x, "frames run left to right at {size:?}");
                    }
                }
                let i = layout(size, SubPage::Intel, 3, 4, 2, photos, 10.0, 2);
                assert!(i.filmstrip.is_empty(), "INTEL shows the entry's picture, no filmstrip");
            }
        }
    }
}
