//! The PLAN page's boxes from the window's size: header, map, teams' board, side column, foot, and
//! the parts of the board's rows. No drawing here; the page reads these and draws.

use super::ops_layout::{unit, MARGIN, R};

/// The page's boxes
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub u: f32,
    pub header: R,
    pub map: R,
    pub board: R,
    pub side: R,
    pub foot: R,
    /// The board's header line
    pub line: R,
    /// The five buttons on it: first, back, play, next, last
    pub keys: [R; 5],
    /// One row a team, in the teams' order
    pub rows: Vec<Row>,
}

/// One team's row of the board
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub rect: R,
    /// The team's name, its count and its eye
    pub name: R,
    /// A place for each man up to the team size
    pub places: Vec<R>,
    /// Under each place for a surname: no height in a low row or a small window
    pub surnames: Vec<R>,
    /// Flashbangs, frags, charges, sniper rifles
    pub carried: [R; 4],
    /// Where the team's points are lined up
    pub route: R,
}

/// The page in a `width` by `height` window with `teams` rows on the board, `chosen` the tall one,
/// each with `team_size` places
pub fn layout(width: f32, height: f32, teams: usize, chosen: usize, team_size: usize) -> Layout {

    let u = unit([width, height]);
    // Each box from its edges rounded one by one would let neighbours part or meet by a pixel: x, y, w, h are rounded
    let px = |x: f32, y: f32, w: f32, h: f32| R::new(x.round(), y.round(), w.round(), h.round());
    let (m, gap_under_map, top, foot_y) = (MARGIN * u, 16.0 * u, 88.0 * u, height - 60.0 * u);
    let side_w = (344.0 * u).max(252.0);
    let body_w = width - 2.0 * m - side_w - 24.0 * u;
    let head = (32.0 * u).max(24.0).round();
    let tall = (76.0 * u).max(60.0).round();
    let low = (40.0 * u).max(30.0).round();
    let gap = (4.0 * u).max(3.0).round();
    let board_h = head + tall + teams.saturating_sub(1) as f32 * low + teams as f32 * gap;
    let bottom = foot_y - 12.0 * u;
    let header = px(0.0, 0.0, width, 72.0 * u);
    let map = px(m, top, body_w, bottom - board_h - gap_under_map - top);
    let board = px(m, bottom - board_h, body_w, board_h);
    let side = px(width - m - side_w, top, side_w, bottom - top);
    let foot = px(m, foot_y, width - 2.0 * m, 48.0 * u);

    // The board's columns: name and count, the places, what is carried, the line
    let big = u >= 0.9;
    let pick = |at_size: f32, small: f32| if big { at_size * u } else { small };
    let name_w = pick(130.0, 94.0).round();
    let face_tall = tall - pick(24.0, 20.0);
    let face_low = low - 6.0;
    let slot = face_tall.max(52.0 * u).round();
    let places_w = team_size as f32 * (slot + 4.0) + 8.0;
    let sign_w = pick(44.0, 32.0).round();
    let places_x = board.x + name_w;
    let carried_x = places_x + places_w;
    let route_x = (carried_x + 4.0 * sign_w + pick(40.0, 26.0)).round();
    let route_end = (board.right() - pick(28.0, 16.0)).round();
    let line = R::new(board.x, board.y, board.w, head);
    let keys = std::array::from_fn(|i| {
        let w = (4.0 * sign_w / 5.0).floor();
        R::new(carried_x + i as f32 * w, board.y, w, head)
    });

    let mut y = board.y + head + gap;
    let rows = (0..teams).map(|t| {
        let on = t == chosen;
        let h = if on { tall } else { low };
        let rect = R::new(board.x, y, board.w, h);
        y += h + gap;
        let face = if on { face_tall } else { face_low }.round();
        let face_y = rect.y + if on { 4.0 } else { 3.0 };
        let slot_x = |i: usize| places_x + i as f32 * (slot + 4.0);
        let places = (0..team_size).map(|i| R::new(slot_x(i) + ((slot - face) / 2.0).floor(), face_y, face, face)).collect();
        let under = face_y + face + 3.0;
        let surnames = (0..team_size).map(|i| {
            if on && big { R::new(slot_x(i), under, slot, rect.bottom() - under) } else { R::new(slot_x(i), face_y + face, slot, 0.0) }
        }).collect();
        Row {
            rect,
            name: R::new(rect.x + 4.0, rect.y, name_w - 4.0, h),
            places,
            surnames,
            carried: std::array::from_fn(|i| R::new(carried_x + i as f32 * sign_w, rect.y, sign_w, h)),
            route: R::new(route_x, rect.y, route_end - route_x, h),
        }
    }).collect();
    Layout { u, header, map, board, side, foot, line, keys, rows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::MOST_TEAM_SIZE;

    const SIZES: [[f32; 2]; 5] = [[1280.0, 720.0], [1280.0, 800.0], [1920.0, 1080.0], [2560.0, 1440.0], [3840.0, 2160.0]];

    fn whole(r: R) -> [f32; 4] {
        [r.x, r.y, r.w, r.h]
    }

    #[test]
    fn the_boxes_are_those_of_the_design_at_its_three_sizes() {
        let l = layout(1920.0, 1080.0, 4, 0, 4);
        assert_eq!(whole(l.header), [0.0, 0.0, 1920.0, 72.0]);
        assert_eq!(whole(l.map), [32.0, 88.0, 1488.0, 660.0]);
        assert_eq!(whole(l.board), [32.0, 764.0, 1488.0, 244.0]);
        assert_eq!(whole(l.side), [1544.0, 88.0, 344.0, 920.0]);
        assert_eq!(whole(l.foot), [32.0, 1020.0, 1856.0, 48.0]);
        let l = layout(1280.0, 720.0, 4, 0, 4);
        assert_eq!(whole(l.header), [0.0, 0.0, 1280.0, 48.0]);
        assert_eq!(whole(l.map), [21.0, 59.0, 969.0, 417.0]);
        assert_eq!(whole(l.board), [21.0, 486.0, 969.0, 186.0]);
        assert_eq!(whole(l.side), [1007.0, 59.0, 252.0, 613.0]);
        assert_eq!(whole(l.foot), [21.0, 680.0, 1237.0, 32.0]);
        let l = layout(1280.0, 800.0, 4, 0, 4);
        assert_eq!(whole(l.map), [24.0, 65.0, 960.0, 484.0]);
        assert_eq!(whole(l.side), [1001.0, 65.0, 255.0, 681.0]);
    }

    fn apart(boxes: &[(String, R)], what: &str) {
        for (i, (a, r)) in boxes.iter().enumerate() {
            for (b, q) in &boxes[i + 1..] {
                assert!(!r.overlaps(q), "{what}: {a} {r:?} covers {b} {q:?}");
            }
        }
    }

    #[test]
    fn nothing_overlaps_and_nothing_is_off_the_page_at_any_size_with_any_teams() {
        for [w, h] in SIZES {
            for teams in 2..=4 {
                for chosen in 0..teams {
                    for size in 4..=MOST_TEAM_SIZE {
                        let l = layout(w, h, teams, chosen, size);
                        let what = format!("{w}x{h}, {teams} teams, {chosen} chosen, size {size}");
                        let page = R::new(0.0, 0.0, w, h);
                        let top = [("header", l.header), ("map", l.map), ("board", l.board), ("side", l.side), ("foot", l.foot)];
                        apart(&top.map(|(n, r)| (n.to_string(), r)), &what);
                        for (n, r) in top {
                            assert!(page.contains(&r) && r.w > 0.0 && r.h > 0.0, "{what}: {n} {r:?}");
                        }
                        assert_eq!(l.rows.len(), teams, "{what}");
                        let mut rows = vec![("line".to_string(), l.line)];
                        rows.extend(l.rows.iter().enumerate().map(|(t, r)| (format!("row {t}"), r.rect)));
                        apart(&rows, &what);
                        for (n, r) in &rows {
                            assert!(l.board.contains(r), "{what}: {n} {r:?} off the board {:?}", l.board);
                        }
                        for k in &l.keys {
                            assert!(l.line.contains(k), "{what}: key {k:?} off {:?}", l.line);
                        }
                        apart(&l.keys.iter().map(|k| ("key".to_string(), *k)).collect::<Vec<_>>(), &what);
                        for (t, row) in l.rows.iter().enumerate() {
                            assert_eq!((row.places.len(), row.surnames.len()), (size, size), "{what}");
                            let mut parts = vec![("name".to_string(), row.name), ("route".to_string(), row.route)];
                            parts.extend(row.places.iter().map(|r| ("place".to_string(), *r)));
                            parts.extend(row.surnames.iter().filter(|r| r.h > 0.0).map(|r| ("surname".to_string(), *r)));
                            parts.extend(row.carried.iter().map(|r| ("carried".to_string(), *r)));
                            apart(&parts, &format!("{what}, row {t}"));
                            for (n, r) in &parts {
                                assert!(row.rect.contains(r), "{what}, row {t}: {n} {r:?} outside {:?}", row.rect);
                            }
                            assert!(row.route.w > 100.0, "{what}: route {:?}", row.route);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_chosen_row_is_tall_the_faces_keep_the_designs_sizes_and_fewer_teams_give_the_map_room() {
        let l = layout(1920.0, 1080.0, 4, 1, 4);
        assert_eq!((l.rows[1].rect.h, l.rows[0].rect.h), (76.0, 40.0));
        assert_eq!((l.rows[1].places[0].w, l.rows[0].places[0].w), (52.0, 34.0));
        assert!(l.rows[1].surnames[0].h > 0.0 && l.rows[0].surnames[0].h == 0.0);
        let l = layout(1280.0, 720.0, 4, 0, 4);
        assert_eq!((l.rows[0].rect.h, l.rows[1].rect.h, l.rows[0].places[0].w), (60.0, 30.0, 40.0));
        assert_eq!(l.rows[0].surnames[0].h, 0.0);
        assert!(layout(1920.0, 1080.0, 2, 0, 4).map.h > layout(1920.0, 1080.0, 4, 0, 4).map.h);
    }
}
