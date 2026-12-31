//! The board's rows, one a team: each team's points along one line, lined up where teams wait at
//! the same go code or for each other. The line is an order, not a time.

/// Under this many units a step the lines scroll together
pub const STEP_MIN: f32 = 10.0;
/// Points at least this far apart have their numbers, else dots
pub const NUMBER_GAP: f32 = 15.0;

/// A placed point of a team's route, as the board needs it
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    pub id: u64,
    /// The go code waited for here, 0..3, or after those a meeting point's column
    pub code: Option<u8>,
    /// The team (row) and point waited for here
    pub waits: Option<(usize, u64)>,
}

/// A place along the lines that teams share
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub x: f32,
    /// The go code it is, none for a link between teams
    pub code: Option<u8>,
    pub teams: Vec<usize>,
}

/// One team's wait for another's point: (row, point's place in the row)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub from: (usize, usize),
    pub to: (usize, usize),
    /// Both stand in one column
    pub aligned: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lanes {
    /// Each team's points along the line, from 0
    pub x: Vec<Vec<f32>>,
    pub columns: Vec<Column>,
    pub links: Vec<Link>,
    /// How long the lines are: more than asked for when they scroll
    pub width: f32,
}

/// What makes points stand in one column
#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    Code(u8),
    /// Points joined by waits for each other, by one of their number
    Link(usize),
}

/// Each point's column key: its go code, else the one of the points it is joined to by a wait
fn keys(teams: &[Vec<Mark>], waits: &[((usize, usize), (usize, usize))]) -> Vec<Vec<Option<Key>>> {
    let start: Vec<usize> = teams.iter().scan(0, |n, q| { let at = *n; *n += q.len(); Some(at) }).collect();
    let mut joined: Vec<usize> = (0..teams.iter().map(Vec::len).sum()).collect();
    fn root(joined: &mut [usize], mut i: usize) -> usize {
        while joined[i] != i {
            joined[i] = joined[joined[i]];
            i = joined[i];
        }
        i
    }
    for &(from, to) in waits {
        let (a, b) = (root(&mut joined, start[from.0] + from.1), root(&mut joined, start[to.0] + to.1));
        joined[a.max(b)] = a.min(b);
    }
    let mut size = vec![0; joined.len()];
    let mut code = vec![None; joined.len()];
    for (i, m) in teams.iter().flatten().enumerate() {
        let r = root(&mut joined, i);
        size[r] += 1;
        code[r] = code[r].or(m.code);
    }
    teams.iter().enumerate().map(|(t, q)| q.iter().enumerate().map(|(i, m)| {
        let r = root(&mut joined, start[t] + i);
        m.code.map(Key::Code).or_else(|| (size[r] > 1).then(|| code[r].map_or(Key::Link(r), Key::Code)))
    }).collect()).collect()
}

/// The rows of `teams` over a line `width` long
pub fn lanes(teams: &[Vec<Mark>], width: f32) -> Lanes {

    let place = |team: usize, id: u64| teams.get(team)?.iter().position(|m| m.id == id);
    let waits: Vec<((usize, usize), (usize, usize))> = teams.iter().enumerate()
        .flat_map(|(t, q)| q.iter().enumerate().filter_map(move |(i, m)| m.waits.map(|w| (t, i, w))))
        .filter_map(|(t, i, (other, id))| Some(((t, i), (other, place(other, id)?))))
        .collect();
    let keys = keys(teams, &waits);

    // The columns in their order along the line, each with the points that stand in it
    let mut columns: Vec<(Key, Vec<(usize, usize)>)> = Vec::new();
    for (t, row) in keys.iter().enumerate() {
        let mut after = 0;
        let mine: Vec<(usize, Key)> = row.iter().enumerate().filter_map(|(i, k)| k.map(|k| (i, k))).collect();
        for (n, &(i, key)) in mine.iter().enumerate() {
            let at = match columns[after..].iter().position(|c| c.0 == key) {
                Some(c) => after + c,
                None => {
                    // Before the first column this team comes to later, else at the end
                    let at = columns[after..].iter().position(|c| mine[n + 1..].iter().any(|m| m.1 == c.0)).map_or(columns.len(), |c| after + c);
                    columns.insert(at, (key, Vec::new()));
                    at
                }
            };
            columns[at].1.push((t, i));
            after = at + 1;
        }
    }

    // Each column's place in steps: far enough for every team's points before it, and past the column before
    let mut anchors: Vec<Vec<(usize, f32)>> = vec![Vec::new(); teams.len()];
    let mut steps = Vec::with_capacity(columns.len());
    for (_, members) in &columns {
        let at = members.iter()
            .map(|&(t, i)| anchors[t].last().map_or(i as f32, |&(j, x)| x + (i - j) as f32))
            .fold(steps.last().map_or(0.0, |&x| x + 1.0), f32::max);
        for &(t, i) in members {
            anchors[t].push((i, at));
        }
        steps.push(at);
    }
    let total = teams.iter().zip(&anchors)
        .map(|(q, a)| {
            let last = q.len().saturating_sub(1);
            a.last().map_or(last as f32, |&(i, x)| x + (last - i) as f32)
        })
        .fold(0.0, f32::max);
    let step = if total > 0.0 { (width / total).max(STEP_MIN) } else { 0.0 };
    let x: Vec<Vec<f32>> = teams.iter().zip(&anchors).map(|(q, a)| {
        (0..q.len()).map(|i| {
            let next = a.iter().position(|&(j, _)| j >= i);
            let at = match next {
                // Up to the first column, spread from the start
                Some(0) => if a[0].0 == 0 { a[0].1 } else { a[0].1 * i as f32 / a[0].0 as f32 },
                Some(n) => {
                    let ((i0, x0), (i1, x1)) = (a[n - 1], a[n]);
                    x0 + (x1 - x0) * (i - i0) as f32 / (i1 - i0) as f32
                }
                None => a.last().map_or(i as f32, |&(j, x)| x + (i - j) as f32),
            };
            at * step
        }).collect()
    }).collect();
    let columns = columns.iter().zip(&steps).map(|((key, members), &at)| Column {
        x: at * step,
        code: match key { Key::Code(c) => Some(*c), Key::Link(_) => None },
        teams: members.iter().map(|m| m.0).collect(),
    }).collect();
    let links = waits.iter().map(|&(from, to)| Link { from, to, aligned: x[from.0][from.1] == x[to.0][to.1] }).collect();
    Lanes { x, columns, links, width: if total > 0.0 { step * total } else { width } }
}

/// Whether a team's points are far enough apart for numbers
pub fn numbered(x: &[f32]) -> bool {

    x.windows(2).all(|w| w[1] - w[0] >= NUMBER_GAP)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: u64) -> Mark {
        Mark { id, ..Mark::default() }
    }

    fn code(id: u64, c: u8) -> Mark {
        Mark { code: Some(c), ..p(id) }
    }

    fn waits(id: u64, team: usize, at: u64) -> Mark {
        Mark { waits: Some((team, at)), ..p(id) }
    }

    fn close(a: &[f32], b: &[f32]) {
        assert!(a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} not {b:?}");
    }

    #[test]
    fn points_spread_up_to_a_go_code_and_step_alike_after_the_last() {
        // Team 0 waits at its third point, team 1 at its second: 2 steps before, 2 after
        let l = lanes(&[vec![p(1), p(2), code(3, 0), p(4), p(5)], vec![p(1), code(2, 0), p(3)]], 400.0);
        close(&l.x[0], &[0.0, 100.0, 200.0, 300.0, 400.0]);
        close(&l.x[1], &[0.0, 200.0, 300.0]);
        assert_eq!(l.columns, [Column { x: 200.0, code: Some(0), teams: vec![0, 1] }]);
        assert_eq!(l.width, 400.0);
    }

    #[test]
    fn a_team_that_starts_at_a_code_stands_under_it() {
        let l = lanes(&[vec![p(1), p(2), code(3, 1)], vec![code(1, 1), p(2)]], 300.0);
        close(&l.x[1], &[200.0, 300.0]);
    }

    #[test]
    fn codes_used_in_opposite_orders_give_the_later_team_its_own_column() {
        let l = lanes(&[vec![p(1), code(2, 0), code(3, 1)], vec![p(1), code(2, 1), code(3, 0)]], 300.0);
        assert_eq!(l.columns.iter().map(|c| c.code).collect::<Vec<_>>(), [Some(0), Some(1), Some(0)]);
        assert_eq!(l.columns.iter().map(|c| c.teams.clone()).collect::<Vec<_>>(), [vec![0], vec![0, 1], vec![1]]);
        close(&l.x[0], &[0.0, 100.0, 200.0]);
        close(&l.x[1], &[0.0, 200.0, 300.0]);
    }

    #[test]
    fn a_wait_for_another_teams_point_lines_the_two_up() {
        let l = lanes(&[vec![p(1), p(2), p(3), p(4)], vec![p(1), waits(2, 0, 4), p(3)]], 400.0);
        assert_eq!(l.x[0][3], l.x[1][1]);
        assert_eq!(l.links, [Link { from: (1, 1), to: (0, 3), aligned: true }]);
        assert_eq!(l.columns.len(), 1);
        assert_eq!(l.columns[0].code, None);
    }

    #[test]
    fn a_wait_on_a_point_at_a_code_joins_the_code_and_a_circle_is_left_apart() {
        let l = lanes(&[vec![p(1), code(2, 0)], vec![p(1), p(2), waits(3, 0, 2)]], 200.0);
        assert_eq!(l.columns.len(), 1);
        assert_eq!(l.x[0][1], l.x[1][2]);
        // Each waits for a point the other reaches only after its own wait
        let l = lanes(&[vec![waits(1, 1, 12), p(2)], vec![waits(11, 0, 2), p(12)]], 200.0);
        assert_eq!(l.links.len(), 2);
        assert!(l.links.iter().any(|k| !k.aligned), "{l:?}");
        // A wait for a point that is not there is no link
        assert!(lanes(&[vec![waits(1, 3, 9), p(2)]], 200.0).links.is_empty());
    }

    #[test]
    fn long_routes_scroll_at_the_least_step_and_close_points_are_dots() {
        let long: Vec<Mark> = (0..101).map(p).collect();
        let l = lanes(&[long, vec![p(1)], vec![]], 500.0);
        assert_eq!(l.width, 1000.0);
        assert_eq!(l.x[0][100], 1000.0);
        close(&l.x[1], &[0.0]);
        assert!(l.x[2].is_empty());
        assert!(!numbered(&l.x[0]));
        assert!(numbered(&[0.0, 15.0, 40.0]) && !numbered(&[0.0, 14.0, 40.0]));
    }
}
