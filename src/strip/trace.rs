//! The heart trace beside each member on the member page, a monitor's sweep. The picture for how
//! the member is (`ART`) is read as one stroke a column. A write head crosses the box's 53 columns
//! once every two seconds and writes the picture's next column into each column it passes, so the
//! trace stays where it is and is written over. The head's column is the brightest, the 18 behind
//! it fade towards the background and the older ones are not drawn. When the member's state
//! changes, the trace blinks dark red for a second, the dark beat first.
//!
//! The numbers and colours here are the game's own; none of them is in the game's data files.
//! A member new to a row starts at the picture's first column, columns the head has not yet passed
//! are blank, and a stroke stops at the last lit row of its column's first run.

use std::path::Path;

use crate::shell::Draw;

/// One column of a trace's picture: its first lit row and the last row of the lit run from there,
/// or none when the column has no lit pixel
pub type Span = Option<(i32, i32)>;

/// The box's columns of trace, and how long the head takes to cross them
pub const COLUMNS: usize = 53;
pub const SWEEP_MS: u32 = 2000;
/// The box: its place in a member's row, and its size (a one-pixel border round the columns)
pub const AT: [f32; 2] = [141.0, 0.0];
pub const SIZE: [f32; 2] = [55.0, 21.0];
/// How many columns behind the head still show, fading
pub const TRAIL: usize = 18;
/// The fade's steps, from the background up to the colour of the column just behind the head
const STEPS: i32 = 19;
/// The colour each state's trace fades up to: well, hurt, down, dead
const BASE: [[u8; 3]; 4] = [[0, 200, 0], [200, 200, 0], [232, 128, 32], [200, 0, 0]];
/// The dark red a change of state blinks the trace with, for how long, and how often it turns
/// on or off
const BLINK: [u8; 3] = [97, 0, 0];
pub const BLINK_MS: u32 = 1000;
pub const BLINK_STEP_MS: u32 = 50;
/// The pictures of the traces, by how a member is: well, hurt, down, and the flat line of the dead
pub const ART: [&str; 4] = ["tracenm1_new", "traceex1_new", "tracei1_new", "tracefl_new"];

/// The picture of the trace for how a member is (the light's frame, 0 to 3)
pub fn art(state: u8) -> &'static str {
    ART[slot(state)]
}

fn slot(state: u8) -> usize {
    (state as usize).min(3)
}

/// The column the head is at `now_ms` milliseconds in
pub fn head_at(now_ms: u32) -> usize {
    (now_ms % SWEEP_MS) as usize * COLUMNS / SWEEP_MS as usize
}

/// A picture (`rgba`, `width` x `height`, top row first) as one stroke a column: the first lit
/// row (any colour at all) and the end of the lit run from there
pub fn spans_of(width: usize, height: usize, rgba: &[u8]) -> Vec<Span> {
    let lit = |x: usize, y: usize| rgba.get((y * width + x) * 4..(y * width + x) * 4 + 3).is_some_and(|p| p.iter().any(|&c| c != 0));
    (0..width).map(|x| {
        let top = (0..height).find(|&y| lit(x, y))?;
        let bottom = (top..height).take_while(|&y| lit(x, y)).last().unwrap_or(top);
        Some((top as i32, bottom as i32))
    }).collect()
}

/// The columns of a trace's picture file, if it reads
pub fn read_spans(path: &Path) -> Option<Vec<Span>> {
    let rsb = crate::rsb::read(path).ok()?;
    let rgba = rsb.to_rgba8();
    (!rgba.is_empty()).then(|| spans_of(rsb.width as usize, rsb.height as usize, &rgba))
}

/// The head's colour: the state's colour brightened as the game does it, each channel raised by
/// its share of the largest headroom of the three, kept to a byte by wrapping round
fn brightened(c: [u8; 3]) -> [u8; 3] {
    let room = c.iter().map(|&v| 255 - u32::from(v)).max().unwrap_or(0);
    c.map(|v| ((u32::from(v) + (u32::from(v) * room >> 8)) & 255) as u8)
}

/// Step `i` of the fade from `from` to the state's colour, in whole steps (the fraction cut off)
fn faded(from: [u8; 3], to: [u8; 3], i: i32) -> [u8; 3] {
    [0, 1, 2].map(|k| (i32::from(from[k]) + (i32::from(to[k]) - i32::from(from[k])) * i / STEPS) as u8)
}

/// The colour of the column `i` steps up the trail (0 the oldest shown, `TRAIL` the head), plain
/// or blinking
pub fn trail_colour(state: u8, blinking: bool, i: usize) -> [u8; 3] {
    let base = BASE[slot(state)];
    if i >= TRAIL {
        return brightened(base);
    }
    faded(if blinking { BLINK } else { [0; 3] }, base, i as i32)
}

/// The box's border: the blinking fade's step under the head
pub fn border_colour(state: u8) -> [u8; 3] {
    faded(BLINK, BASE[slot(state)], TRAIL as i32)
}

/// The background inside the box, plain or blinking
pub fn background(blinking: bool) -> [u8; 3] {
    if blinking { BLINK } else { [0; 3] }
}

/// One member's trace as it stands
#[derive(Clone, Debug, PartialEq)]
pub struct HeartTrace {
    /// How the member is (the light's frame, 0 to 3)
    pub state: u8,
    /// The column the head is at
    head: usize,
    /// The column of the picture last written
    source: usize,
    /// What each column of the box holds; none until the head first passes it
    columns: Vec<Option<Span>>,
    /// When the state last changed
    changed: Option<u32>,
}

impl HeartTrace {
    /// The trace of a member new to a row, at `now_ms`. Its picture starts at its first column:
    /// the game starts it at a random one, and how it scales the random number is not known.
    pub fn bind(state: u8, now_ms: u32) -> HeartTrace {
        HeartTrace { state, head: head_at(now_ms), source: 0, columns: vec![None; COLUMNS], changed: None }
    }

    /// The column the head is at
    pub fn head(&self) -> usize {
        self.head
    }

    /// When the member's state last changed, if it has since the row took him
    pub fn changed_at(&self) -> Option<u32> {
        self.changed
    }

    /// Moves the head on to where it is at `now_ms`, writing into each column it passes the
    /// picture's next column (`art`: the pictures' columns by state). The member being now in
    /// `state` picks the picture; a change of state does nothing else to the column the picture
    /// is at, which wraps to the first when it reaches the picture's width.
    pub fn update(&mut self, now_ms: u32, state: u8, art: &[Vec<Span>; 4]) {
        if state != self.state {
            self.state = state;
            self.changed = Some(now_ms);
        }
        let picture = &art[slot(self.state)];
        let steps = (head_at(now_ms) + COLUMNS - self.head) % COLUMNS;
        for _ in 0..steps {
            self.head = (self.head + 1) % COLUMNS;
            self.source += 1;
            if self.source >= picture.len() {
                self.source = 0;
            }
            self.columns[self.head] = picture.get(self.source).copied();
        }
    }

    /// Whether the trace is in a dark red beat of its blink at `now_ms`. As in the original, it is
    /// dark at once on a change of state, then changes over every `BLINK_STEP_MS` until `BLINK_MS`.
    pub fn blinking(&self, now_ms: u32) -> bool {
        self.changed.map(|at| now_ms.saturating_sub(at))
            .is_some_and(|since| since < BLINK_MS && (since / BLINK_STEP_MS) % 2 == 0)
    }

    /// The box with its trace, its top left at `at`: the border, the background, then each column
    /// from the oldest to the head, in the colour of its place on the trail, one pixel down and
    /// right of its own place in the picture
    pub fn draws(&self, now_ms: u32, at: [f32; 2]) -> Vec<Draw> {
        self.draws_as_high(now_ms, at, SIZE[1])
    }

    /// The same in a box `high` tall, for a page with more rows than four: the border keeps its
    /// line and the trace is pressed together inside it
    pub fn draws_as_high(&self, now_ms: u32, at: [f32; 2], high: f32) -> Vec<Draw> {
        let down = |y: f32| if y < 1.0 { y } else { 1.0 + (y - 1.0) * (high - 2.0) / (SIZE[1] - 2.0) };
        let blinking = self.blinking(now_ms);
        let bg = background(blinking);
        let mut out = vec![
            Draw::Fill { rect: [at[0], at[1], SIZE[0], high], colour: border_colour(self.state) },
            Draw::Fill { rect: [at[0] + 1.0, at[1] + 1.0, SIZE[0] - 2.0, high - 2.0], colour: bg },
        ];
        let behind = COLUMNS - 1 - TRAIL;
        for k in 0..COLUMNS {
            let col = (self.head + 1 + k) % COLUMNS;
            let Some(span) = self.columns[col] else { continue };
            // A column with nothing lit draws one pixel on the top row
            let (top, bottom) = span.unwrap_or((-1, -1));
            let (y0, y1) = (top + 1, (bottom + 1).min(SIZE[1] as i32 - 1));
            if y1 < y0.max(0) {
                continue;
            }
            let colour = if k >= behind { trail_colour(self.state, blinking, k - behind) } else { bg };
            // Older columns are painted the background, which inside the box changes nothing
            if k < behind && y0 > 0 {
                continue;
            }
            out.push(Draw::Fill { rect: [at[0] + col as f32 + 1.0, at[1] + down(y0.max(0) as f32), 1.0, down((y1 + 1) as f32) - down(y0.max(0) as f32)], colour });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_head_crosses_53_columns_in_two_seconds() {
        assert_eq!(head_at(0), 0);
        assert_eq!(head_at(1000), 26);
        assert_eq!(head_at(1999), 52);
        assert_eq!(head_at(2000), 0, "and round again");
        assert_eq!(head_at(4500), head_at(500));
    }

    #[test]
    fn a_picture_is_read_as_the_first_lit_run_of_each_column() {
        // 3 x 5: column 0 lit at rows 1-2 and 4, column 1 dark, column 2 lit at row 0
        let mut rgba = vec![0u8; 3 * 5 * 4];
        for (x, y) in [(0, 1), (0, 2), (0, 4), (2, 0)] {
            rgba[(y * 3 + x) * 4 + 1] = 8;
        }
        assert_eq!(spans_of(3, 5, &rgba), vec![Some((1, 2)), None, Some((0, 0))]);
    }

    #[test]
    fn the_colours_are_the_games_fades_and_brightened_heads() {
        // The head of each state, the column just behind it, the oldest shown (black)
        assert_eq!([0, 1, 2, 3].map(|s| trail_colour(s, false, TRAIL)), [[0, 143, 0], [143, 143, 0], [178, 239, 59], [143, 0, 0]]);
        assert_eq!(trail_colour(0, false, TRAIL - 1), [0, 178, 0]);
        assert_eq!(trail_colour(2, false, 9), [109, 60, 15]);
        assert_eq!(trail_colour(1, false, 0), [0, 0, 0]);
        // Blinking, the fade starts from the dark red
        assert_eq!(trail_colour(0, true, 0), [97, 0, 0]);
        assert_eq!(trail_colour(0, true, 9), [52, 94, 0]);
        assert_eq!(trail_colour(3, true, TRAIL), [143, 0, 0]);
        // The borders
        assert_eq!([0, 1, 2, 3].map(border_colour), [[6, 189, 0], [194, 189, 0], [224, 121, 30], [194, 0, 0]]);
        assert_eq!((background(false), background(true)), ([0, 0, 0], [97, 0, 0]));
    }

    /// A picture whose column n is lit at row n % 5
    fn art() -> [Vec<Span>; 4] {
        let a: Vec<Span> = (0..30).map(|n| Some((n % 5, n % 5))).collect();
        [a.clone(), a.clone(), a.clone(), vec![Some((9, 9)); 118]]
    }

    fn fills(d: &[Draw]) -> Vec<([f32; 4], [u8; 3])> {
        d.iter().filter_map(|d| match d { Draw::Fill { rect, colour } => Some((*rect, *colour)), _ => None }).collect()
    }

    #[test]
    fn the_head_writes_the_pictures_next_column_as_it_sweeps() {
        let art = art();
        let mut t = HeartTrace::bind(0, 0);
        // Nothing written yet: the border and the background only
        let d = fills(&t.draws(0, [141.0, 0.0]));
        assert_eq!(d, vec![([141.0, 0.0, 55.0, 21.0], [6, 189, 0]), ([142.0, 1.0, 53.0, 19.0], [0, 0, 0])]);
        // 10 columns on: columns 1..10 hold the picture's columns 1..10, the head at 10
        t.update(10 * SWEEP_MS / COLUMNS as u32 + 1, 0, &art);
        assert_eq!(t.head(), 10);
        let d = fills(&t.draws(400, [141.0, 0.0]));
        let columns: Vec<_> = d[2..].iter().map(|(r, c)| (r[0] - 142.0, r[1], *c)).collect();
        assert_eq!(columns.len(), 10);
        // Column c of the box at x c + 1, the picture's row + 1; the head brightest, the trail fading
        assert_eq!(columns.last(), Some(&(10.0, 1.0, [0, 143, 0])), "the head: picture column 10, row 0");
        assert_eq!(columns[columns.len() - 2], (9.0, 5.0, [0, 178, 0]));
        assert_eq!(columns[0], (1.0, 2.0, trail_colour(0, false, TRAIL - 9)));
    }

    #[test]
    fn older_columns_than_the_trail_are_not_shown() {
        let art = art();
        let mut t = HeartTrace::bind(0, 0);
        t.update(1999, 0, &art);
        let d = fills(&t.draws(1999, [0.0, 0.0]));
        // The head and the 18 behind it
        assert_eq!(d.len() - 2, TRAIL + 1);
        assert!(d[2..].iter().all(|(r, _)| r[0] >= (52 - TRAIL + 1) as f32));
        // Round the wrap: the head at 3, the trail through 52, 51 ...
        t.update(2000 + 4 * SWEEP_MS / COLUMNS as u32 + 1, 0, &art);
        assert_eq!(t.head(), 4);
        let d = fills(&t.draws(2200, [0.0, 0.0]));
        assert_eq!(d.len() - 2, TRAIL + 1);
        assert_eq!(d.last().unwrap().0[0], 5.0, "the head, drawn last");
    }

    #[test]
    fn a_change_of_state_takes_its_picture_and_blinks_dark_red_for_a_second() {
        let art = art();
        let mut t = HeartTrace::bind(0, 0);
        t.update(500, 0, &art);
        assert_eq!(t.changed_at(), None, "a member new to the row has not changed");
        assert!((0..2000).all(|now| !t.blinking(now)), "a first binding does not blink");
        t.update(600, 3, &art);
        assert_eq!(t.changed_at(), Some(600));
        // Dark red at once, then over every 50 ms, ended after a second
        let beats = [(0, true), (49, true), (50, false), (99, false), (100, true), (950, false), (999, false), (1000, false), (1100, false)];
        for (after, dark) in beats {
            assert_eq!(t.blinking(600 + after), dark, "{after} ms");
        }
        let dark = fills(&t.draws(600, [0.0, 0.0]));
        assert_eq!((dark[0].1, dark[1].1), (border_colour(3), background(true)));
        assert_eq!(fills(&t.draws(650, [0.0, 0.0]))[1].1, [0, 0, 0]);
        // The dead's flat line at row 9
        assert_eq!(dark.last().unwrap().0[1], 10.0);
        // The picture's column carries on: picture 0's column 15 was last, the dead's 16 is next
        t.update(600 + SWEEP_MS / COLUMNS as u32 + 1, 3, &art);
        assert_eq!(t.source, 16);
    }

    #[test]
    fn a_column_with_nothing_lit_draws_on_the_top_row() {
        let empty = [vec![None; 10], vec![None; 10], vec![None; 10], vec![None; 10]];
        let mut t = HeartTrace::bind(0, 0);
        t.update(2 * SWEEP_MS / COLUMNS as u32 + 1, 0, &empty);
        let d = fills(&t.draws(100, [0.0, 0.0]));
        assert_eq!(d[2..].iter().map(|(r, _)| (r[0], r[1], r[3])).collect::<Vec<_>>(), vec![(2.0, 0.0, 1.0), (3.0, 0.0, 1.0)]);
    }
}
