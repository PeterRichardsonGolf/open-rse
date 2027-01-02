//! The launcher's OPERATORS and GEAR screens, laid out: every rectangle of each screen from the
//! window's size, with no drawing types in it (the pages read these and draw).
//!
//! The design is in units: `u` is the window height over 1080 (or the width over 1728 when the
//! window is wider-set than 16:10, so the columns always fit). All values below are at u = 1.
//! Nothing overlaps: the tests check every pair of top-level rectangles at four window sizes.

/// A rectangle: left, top, width, height, in points
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl R {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> R {
        R { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Whether the two share any area (touching edges do not)
    pub fn overlaps(&self, o: &R) -> bool {
        const EPS: f32 = 0.01;
        self.x < o.right() - EPS && o.x < self.right() - EPS && self.y < o.bottom() - EPS && o.y < self.bottom() - EPS
    }

    /// Whether `o` lies inside this one (a rounding's slack)
    pub fn contains(&self, o: &R) -> bool {
        const EPS: f32 = 0.01;
        o.x >= self.x - EPS && o.y >= self.y - EPS && o.right() <= self.right() + EPS && o.bottom() <= self.bottom() + EPS
    }

    /// This rectangle moved by (dx, dy)
    pub fn moved(&self, dx: f32, dy: f32) -> R {
        R::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    /// This rectangle grown by `m` on every side
    pub fn grown(&self, m: f32) -> R {
        R::new(self.x - m, self.y - m, self.w + 2.0 * m, self.h + 2.0 * m)
    }

    pub fn contains_point(&self, p: [f32; 2]) -> bool {
        p[0] >= self.x && p[0] < self.right() && p[1] >= self.y && p[1] < self.bottom()
    }
}

/// The window the design is at its size in: 1080 high, 1728 wide at the least (16:10)
pub const DESIGN_H: f32 = 1080.0;
pub const DESIGN_MIN_W: f32 = 1728.0;

/// The unit: the window height over 1080, less where the width would not hold the columns
pub fn unit(size: [f32; 2]) -> f32 {
    (size[1] / DESIGN_H).min(size[0] / DESIGN_MIN_W).max(0.1)
}

/// The pixels to a point of a window `pixels` big: its unit, and never under one (small windows keep their letters whole)
pub fn screen_scale(pixels: [f32; 2]) -> f32 {
    unit(pixels).max(1.0)
}

pub const MARGIN: f32 = 32.0;
pub const TEAMS: usize = 4;
/// The game's men a team: the roster strip's places a team until the team size is a setting
pub const PLACES: usize = 4;

/// The page grid every launcher page shares: the header, three body columns (left list, middle
/// media, right words) inside the content band, the action row under it, and the roster strip
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub u: f32,
    pub header: R,
    pub left: R,
    pub middle: R,
    pub right: R,
    /// The band the three columns sit in
    pub content: R,
    pub action: R,
    pub strip: R,
}

/// The widest box the body uses: the window up to 16:9, wider windows a 16:9 box in the middle
pub fn wide_box(size: [f32; 2]) -> R {
    let (w, h) = (size[0], size[1]);
    let widest = h * 16.0 / 9.0;
    if w <= widest {
        R::new(0.0, 0.0, w, h)
    } else {
        R::new((w - widest) / 2.0, 0.0, widest, h)
    }
}

/// The page grid at a window size. The columns keep their widths on wide windows (inside
/// `wide_box`); the right column ends at the margin, no wider than its design width. The header
/// and the roster strip span the window.
pub fn page_grid(size: [f32; 2]) -> Grid {
    let u = unit(size);
    let b = wide_box(size);
    let m = MARGIN * u;
    let (top, high) = (96.0 * u, 648.0 * u);
    let left = R::new(b.x + m, top, 336.0 * u, high);
    let middle = R::new(b.x + 392.0 * u, top, 720.0 * u, high);
    let right_x = b.x + 1136.0 * u;
    let right = R::new(right_x, top, (b.right() - m - right_x).min(752.0 * u), high);
    let content = R::new(left.x, top, right.right() - left.x, high);
    Grid {
        u,
        header: R::new(0.0, 0.0, size[0], 72.0 * u),
        left,
        middle,
        right,
        content,
        action: R::new(content.x, 768.0 * u, content.w, 48.0 * u),
        // The strip's foot stays a side margin above the window's bottom, whatever the window's height
        strip: R::new(0.0, size[1] - m - 200.0 * u, size[0], 200.0 * u),
    }
}

/// What both screens share: header, body, and the roster strip's band
#[derive(Clone, Debug)]
pub struct Shared {
    pub u: f32,
    pub size: [f32; 2],
    pub header: R,
    pub play: R,
    pub body: R,
    /// The roster strip's band, 840u to 1040u across the window (its parts are `strip`'s)
    pub strip: R,
}

pub fn shared(size: [f32; 2]) -> Shared {
    let u = unit(size);
    let w = size[0];
    let m = MARGIN * u;
    let strip = page_grid(size).strip;
    // The body's working columns sit in the centred 16:9 box (`wide_box`); the header and the strip span the window
    let b = wide_box(size);
    let body = R::new(b.x + m, 96.0 * u, b.w - 2.0 * m, strip.y - BODY_TO_STRIP * u - 96.0 * u);
    Shared { u, size, header: R::new(0.0, 0.0, w, 72.0 * u), play: play(size), body, strip }
}

/// The room between the OPERATORS and GEAR bodies and the strip's rule, in units
const BODY_TO_STRIP: f32 = 16.0;

/// The roster strip (spec 4.7): one 1u rule at 840u on the page's own ground; the title, the count and the note on one
/// line with the AUTO button at its right end; then four team columns across the window. A team with men has a 3u rule
/// in its colour, its name and "n / size" over one slot a place (`team_size` of them, faces scaled to the slot, 8u
/// apart) with the surname under each face; an empty team collapses to its name and one outlined slot 120u wide, the
/// width it frees going to the others. Each column's header has its own AUTO button at its right end
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub u: f32,
    pub rule_y: f32,
    /// MISSION ROSTER and the count
    pub title: R,
    /// The AUTO button, at the title line's right end
    pub auto: R,
    /// After the title: the roster's prompts, then the line of news
    pub note: R,
    pub cols: [R; TEAMS],
    /// The rule over each team: 3u in a team's colour (a 1u line for an empty one)
    pub colour_rules: [R; TEAMS],
    /// Each team's name, its count "n / size" and its AUTO button
    pub names: [R; TEAMS],
    pub counts: [R; TEAMS],
    pub team_autos: [R; TEAMS],
    /// One square a place: the face, or the outlined empty place
    pub slots: [Vec<R>; TEAMS],
    /// The surname under each slot
    pub surnames: [Vec<R>; TEAMS],
}

/// The strip's parts at u = 1: its rule's height (840u to 1040u), the title line 16u under the rule and its height,
/// the AUTO button's width and height, the gap after the title, the columns' top (56u under the rule) and gutter, a
/// header line's height, a team's AUTO button's width, a count's width, a face's largest side and the gap between faces,
/// the faces' top under the column's top, the surname's gap and height, an empty team's one slot
const STRIP_H: f32 = 200.0;
const TITLE_Y: f32 = 16.0;
const TITLE_H: f32 = 24.0;
const TITLE_W: f32 = 400.0;
const AUTO_W: f32 = 96.0;
const AUTO_H: f32 = 28.0;
const AUTO_Y: f32 = 12.0;
const AFTER_TITLE: f32 = 16.0;
const COLS_Y: f32 = 56.0;
const COL_GAP: f32 = 24.0;
const COL_RULE: f32 = 3.0;
const HEAD_Y: f32 = 12.0;
const HEAD_H: f32 = 16.0;
const TEAM_AUTO_W: f32 = 48.0;
const TEAM_AUTO_H: f32 = 20.0;
const TEAM_AUTO_Y: f32 = 10.0;
const COUNT_W: f32 = 72.0;
const HEAD_GAP: f32 = 8.0;
const FACE_MOST: f32 = 80.0;
const FACE_GAP: f32 = 8.0;
const FACES_Y: f32 = 32.0;
const SURNAME_GAP: f32 = 4.0;
const SURNAME_H: f32 = 16.0;
const EMPTY_SLOT: f32 = 120.0;

/// The roster strip at a window size: `team_size` places a team, `men` the men each team has
pub fn strip(size: [f32; 2], team_size: usize, men: [usize; TEAMS]) -> Strip {
    let g = page_grid(size);
    let u = g.u;
    let w = size[0];
    let m = MARGIN * u;
    let rule_y = g.strip.y;
    let size_n = team_size.max(1);
    let line_y = rule_y + TITLE_Y * u;
    let auto = R::new(w - m - AUTO_W * u, rule_y + AUTO_Y * u, AUTO_W * u, AUTO_H * u);
    let title = R::new(m, line_y, TITLE_W * u, TITLE_H * u);
    let note_x = title.right() + AFTER_TITLE * u;
    let note = R::new(note_x, line_y, (auto.x - COL_GAP * u - note_x).max(0.0), TITLE_H * u);
    // An empty team takes one slot's width while another team has men; with none, the columns share the width alike
    let empty = men.iter().filter(|n| **n == 0).count();
    let collapse = empty > 0 && empty < TEAMS;
    let room = w - 2.0 * m - (TEAMS - 1) as f32 * COL_GAP * u;
    let full_w = if collapse { (room - empty as f32 * EMPTY_SLOT * u) / (TEAMS - empty) as f32 } else { room / TEAMS as f32 };
    let face = (FACE_MOST * u).min((full_w - (size_n - 1) as f32 * FACE_GAP * u) / size_n as f32);
    let top = rule_y + COLS_Y * u;
    let faces_y = top + FACES_Y * u;
    let mut x = m;
    let mut cols = [R::default(); TEAMS];
    let mut colour_rules = [R::default(); TEAMS];
    let mut names = [R::default(); TEAMS];
    let mut counts = [R::default(); TEAMS];
    let mut team_autos = [R::default(); TEAMS];
    let mut slots: [Vec<R>; TEAMS] = Default::default();
    let mut surnames: [Vec<R>; TEAMS] = Default::default();
    for t in 0..TEAMS {
        let none = men[t] == 0;
        let cw = if none && collapse { EMPTY_SLOT * u } else { full_w };
        cols[t] = R::new(x, top, cw, rule_y + STRIP_H * u - top);
        colour_rules[t] = R::new(x, top, cw, COL_RULE * u);
        team_autos[t] = R::new(x + cw - TEAM_AUTO_W * u, top + TEAM_AUTO_Y * u, TEAM_AUTO_W * u, TEAM_AUTO_H * u);
        // An empty team shows no count: its name runs to its AUTO button
        let count_w = if none { 0.0 } else { COUNT_W * u };
        counts[t] = R::new(team_autos[t].x - HEAD_GAP * u - count_w, top + HEAD_Y * u, count_w, HEAD_H * u);
        let name_right = if none { team_autos[t].x } else { counts[t].x } - HEAD_GAP * u;
        names[t] = R::new(x, top + HEAD_Y * u, (name_right - x).max(0.0), HEAD_H * u);
        let places = if none { 1 } else { size_n };
        for p in 0..places {
            // An empty team's slot runs down to the strip's foot, so the page's last box sits on the bottom margin
            let r = if none { R::new(x, faces_y, cw, (cols[t].bottom() - faces_y).max(face)) } else { R::new(x + p as f32 * (face + FACE_GAP * u), faces_y, face, face) };
            // An empty slot has no surname under it
            surnames[t].push(if none { R::new(r.x, r.bottom(), r.w, 0.0) } else { R::new(r.x, r.bottom() + SURNAME_GAP * u, r.w, SURNAME_H * u) });
            slots[t].push(r);
        }
        x += cw + COL_GAP * u;
    }
    Strip { u, rule_y, title, auto, note, cols, colour_rules, names, counts, team_autos, slots, surnames }
}

/// The flow header: the HOME crumb, a 1u rule, the LB prompt, the tabs (40u apart, widths the caller's measure of
/// the labels), the RB prompt, and PLAY (200u, its key inside) at the right margin
#[derive(Clone, Debug)]
pub struct HeaderLayout {
    pub crumb: R,
    pub divider: R,
    pub lb: R,
    pub tabs: Vec<R>,
    pub rb: R,
    pub play: R,
}

/// The header's rectangles: `tab_widths` and `crumb_w` are the labels' measured widths, `keys` the LB and RB prompts'
pub fn header(size: [f32; 2], tab_widths: &[f32], crumb_w: f32, keys: [f32; 2]) -> HeaderLayout {
    let u = unit(size);
    let band = |x: f32, w: f32| R::new(x, 16.0 * u, w, 48.0 * u);
    let key = |x: f32, w: f32| R::new(x, 22.0 * u, w, 28.0 * u);
    let crumb = band(MARGIN * u, crumb_w);
    let divider = R::new(crumb.right() + 20.0 * u, 22.0 * u, u, 28.0 * u);
    let lb = key(divider.right() + 20.0 * u, keys[0]);
    let mut x = lb.right() + 18.0 * u;
    let mut tabs = Vec::new();
    for w in tab_widths {
        tabs.push(band(x, *w));
        x += w + 40.0 * u;
    }
    let rb = key(x - 40.0 * u + 22.0 * u, keys[1]);
    HeaderLayout { crumb, divider, lb, tabs, rb, play: play(size) }
}

/// PLAY: 200u wide, PLAY's 40u at 16u down, at the right margin
pub fn play(size: [f32; 2]) -> R {
    let u = unit(size);
    R::new(size[0] - MARGIN * u - 200.0 * u, 16.0 * u, 200.0 * u, 40.0 * u)
}

/// The measured widths a mission block holds: the mission's name and its game type (at the sizes `block_one_line`
/// says), the difficulty's word, and its medal's size
#[derive(Clone, Copy, Debug)]
pub struct BlockWidths {
    pub name: f32,
    pub kind: f32,
    pub word: f32,
    pub medal: [f32; 2],
}

/// The header's mission block: one well PLAY's height, the name over the game type (or on one line), a rule, the
/// difficulty's medal and its word
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub well: R,
    pub name: R,
    pub kind: R,
    pub rule: R,
    pub medal: R,
    pub word: R,
    pub one_line: bool,
}

/// The most room the mission's name or its type takes in the block before it is cut
pub const BLOCK_TEXT_MOST: f32 = 400.0;

/// Whether the block sets the name and the type on one line: small windows, where the game's font stays at its own size
pub fn block_one_line(u: f32) -> bool {
    u < 0.9
}

/// The mission block ending at `right` (PLAY's left less 12u; the right margin on a page with no PLAY), as wide as
/// what it holds
pub fn mission_block(size: [f32; 2], right: f32, w: BlockWidths) -> Block {
    let u = unit(size);
    let top = play(size).y;
    let h = 40.0 * u;
    let one_line = block_one_line(u);
    let text_w = if one_line { w.name + 12.0 * u + w.kind } else { w.name.max(w.kind) };
    let tail = w.medal[0] + 10.0 * u + w.word;
    let well_w = 16.0 * u + text_w + 18.0 * u + u + 16.0 * u + tail + 16.0 * u;
    let x = right - well_w;
    let (name, kind) = if one_line {
        let name = R::new(x + 16.0 * u, top + 13.0 * u, w.name, 12.0 * u);
        (name, R::new(name.right() + 12.0 * u, name.y, w.kind, 12.0 * u))
    } else {
        (R::new(x + 16.0 * u, top + 5.0 * u, w.name, 16.0 * u), R::new(x + 16.0 * u, top + 25.0 * u, w.kind, 12.0 * u))
    };
    let rule = R::new(x + 16.0 * u + text_w + 18.0 * u, top + 8.0 * u, u, 24.0 * u);
    let medal = R::new(rule.right() + 16.0 * u, top + (h - w.medal[1]) / 2.0, w.medal[0], w.medal[1]);
    let word = R::new(medal.right() + 10.0 * u, top + 12.0 * u, w.word, 16.0 * u);
    Block { well: R::new(x, top, well_w, h), name, kind, rule, medal, word, one_line }
}

/// How wide the mission's name and its type may be when the block's texts have `room` in all (`w` their widths now):
/// set side by side on one line, the shorter keeps its width and the longer takes the rest (each half when both are
/// long); over two lines each has the whole room
pub fn block_text_rooms(u: f32, room: f32, w: [f32; 2]) -> (f32, f32) {
    if !block_one_line(u) || w[0] + w[1] <= room {
        return (room, room);
    }
    let half = room / 2.0;
    if w[1] <= half {
        (room - w[1], w[1])
    } else if w[0] <= half {
        (w[0], room - w[0])
    } else {
        (half, half)
    }
}

/// The watch-mode toggle beside the mission block (or PLAY): PLAY's height and top, ending at `right`, `w` wide
pub fn watch_toggle(size: [f32; 2], right: f32, w: f32) -> R {
    let p = play(size);
    R::new(right - w, p.y, w, p.h)
}

/// A card of the operators grid: where its parts are, from the card's rectangle
#[derive(Clone, Copy, Debug)]
pub struct CardParts {
    pub head: R,
    pub tag: R,
    pub health: R,
    pub band: R,
    pub name: R,
}

pub const CARD: [f32; 2] = [146.0, 252.0];

/// OPERATORS' filter row past the chips: COUNTRY's and FAVORITES' widths, the gap between them and the sort, and the
/// room the chips' LT / RT keys take; the scroll bar's place right of the grid and its width; the dossier's tabs (their
/// size, gap and top), the head's height above them and the stats' top under them
const COUNTRY_W: f32 = 140.0;
const FAVS_W: f32 = 120.0;
const FILTER_GAP: f32 = 12.0;
/// The room kept after the chips for RT (operators-1.png, measured: RT 11 px after the last chip, COUNTRY 10 px after RT;
/// the chips' words are narrower than the 7 px a letter `the_six_chips_fit_whole_at_1080` allows)
const CHIP_KEYS_W: f32 = 28.0;
/// operators-1.png, measured: LT at the margin, the first chip 41 px after it, 11 px from a key to its chip
const CHIP_LT_ROOM: f32 = 41.0;
const CHIP_KEY_GAP: f32 = 11.0;
const SCROLL_BAR_X: f32 = 6.0;
pub(super) const SCROLL_BAR_W: f32 = 10.0;
const DOSSIER_TAB: [f32; 2] = [96.0, 24.0];
const DOSSIER_TAB_GAP: f32 = 6.0;
const DOSSIER_TABS_Y: f32 = 436.0;
const DOSSIER_HEAD_H: f32 = 412.0;
const DOSSIER_STATS_Y: f32 = 470.0;
pub const CARD_GAP: [f32; 2] = [22.0, 16.0];

pub fn card_parts(card: R, u: f32) -> CardParts {
    CardParts {
        head: R::new(card.x, card.y, 146.0 * u, 216.0 * u),
        tag: R::new(card.x, card.y, 90.0 * u, 16.0 * u),
        health: R::new(card.x, card.y + 168.0 * u, 146.0 * u, 24.0 * u),
        band: R::new(card.x, card.y + 192.0 * u, 146.0 * u, 24.0 * u),
        name: R::new(card.x, card.y + 216.0 * u, 146.0 * u, 36.0 * u),
    }
}

/// The dossier's parts
#[derive(Clone, Debug)]
pub struct Dossier {
    pub panel: R,
    pub head: R,
    pub first_name: R,
    pub surname: R,
    pub flag: R,
    /// SPECIALTY, NATIONALITY, ID, STATUS: a label over its value
    pub fields: [R; 4],
    pub bio: R,
    /// Two columns of five stat rows
    pub stats: [[R; 5]; 2],
    /// The tabs over them: STATS, HISTORY, MEDICAL; and the box the HISTORY and MEDICAL tabs fill
    pub tabs: [R; 3],
    pub tab_box: R,
    pub button: R,
}

/// The OPERATORS screen
#[derive(Clone, Debug)]
pub struct Ops {
    pub shared: Shared,
    pub chips_area: R,
    /// COUNTRY's list control and the FAVORITES chip, left of the sort
    pub country: R,
    pub favs: R,
    pub sort: R,
    pub cols: usize,
    /// The unit a card is drawn in: the window's `u` stretched so the columns fill the width left of the dossier
    pub card_u: f32,
    pub grid: R,
    pub dossier: Dossier,
    /// Narrower than four columns of cards allow: the dossier is an overlay on X
    pub overlay: bool,
    /// The page's action row: at the body's foot, right of the dossier's button
    pub action: R,
    /// The scroll bar beside the grid: its track, for the wheel and a drag
    pub scroll_bar: R,
}

impl Ops {
    /// Where card `n` sits with the grid scrolled by `scroll` (points down)
    pub fn card_rect(&self, n: usize, scroll: f32) -> R {
        let u = self.card_u;
        let (col, row) = (n % self.cols, n / self.cols);
        R::new(self.grid.x + col as f32 * (CARD[0] + CARD_GAP[0]) * u, self.grid.y + row as f32 * (CARD[1] + CARD_GAP[1]) * u - scroll, CARD[0] * u, CARD[1] * u)
    }

    /// How tall `count` cards' rows are in all
    pub fn rows_height(&self, count: usize) -> f32 {
        let rows = count.div_ceil(self.cols.max(1));
        (rows as f32 * (CARD[1] + CARD_GAP[1]) - CARD_GAP[1]).max(0.0) * self.card_u
    }
}

/// The columns of cards: as many as fit left of the dossier, four at the least
pub fn grid_columns(dossier_x: f32, u: f32) -> usize {
    (((dossier_x - 24.0 * u - MARGIN * u + CARD_GAP[0] * u) / ((CARD[0] + CARD_GAP[0]) * u)).floor() as usize).max(4)
}

pub fn ops(size: [f32; 2]) -> Ops {
    let s = shared(size);
    // The working columns span the window between its margins, as the header and the roster strip do
    let (u, x0, w) = (s.u, 0.0, size[0]);
    let m = MARGIN * u;
    let dossier_w = 678.0 * u;
    let dossier_x = w - m - dossier_w;
    let narrow = ((dossier_x - 24.0 * u - m + CARD_GAP[0] * u) / ((CARD[0] + CARD_GAP[0]) * u)).floor() < 4.0;
    let cols = grid_columns(dossier_x, u);
    // The cards grow a little (all of them alike) so the columns end 24u before the dossier
    let room = dossier_x - 24.0 * u - m;
    let card_u = if narrow { u } else { u * room / (u * (cols as f32 * (CARD[0] + CARD_GAP[0]) - CARD_GAP[0])) };
    let grid_w = cols as f32 * (CARD[0] + CARD_GAP[0]) * card_u - CARD_GAP[0] * card_u;
    let grid = R::new(x0 + m, 152.0 * u, grid_w, s.body.bottom() - 152.0 * u);
    // A dossier that is an overlay takes the grid's place over its right part
    let panel = if narrow { R::new(x0 + w - m - dossier_w, s.body.y, dossier_w, s.body.h) } else { R::new(x0 + dossier_x, s.body.y, dossier_w, s.body.h) };
    let x = panel.x;
    let col_w = 311.0 * u;
    let stats_y = panel.y + DOSSIER_STATS_Y * u;
    let stats = std::array::from_fn(|c| std::array::from_fn(|k| R::new(x + 16.0 * u + c as f32 * (col_w + 24.0 * u), stats_y + k as f32 * 44.0 * u, col_w, 34.0 * u)));
    let tabs = std::array::from_fn(|k| R::new(x + 16.0 * u + k as f32 * (DOSSIER_TAB[0] + DOSSIER_TAB_GAP) * u, panel.y + DOSSIER_TABS_Y * u, DOSSIER_TAB[0] * u, DOSSIER_TAB[1] * u));
    let tab_box = R::new(x + 16.0 * u, stats_y, panel.w - 32.0 * u, 5.0 * 44.0 * u - 10.0 * u);
    let right = x + 332.0 * u;
    let right_w = panel.right() - 16.0 * u - right;
    let fields = std::array::from_fn(|k| R::new(right, panel.y + 213.0 * u + k as f32 * 44.0 * u, right_w, 40.0 * u));
    let dossier = Dossier {
        panel,
        head: R::new(x + 16.0 * u, panel.y + 16.0 * u, 292.0 * u, DOSSIER_HEAD_H * u),
        first_name: R::new(right, panel.y + 16.0 * u, right_w, 20.0 * u),
        surname: R::new(right, panel.y + 40.0 * u, right_w, 44.0 * u),
        flag: R::new(right, panel.y + 100.0 * u, 146.0 * u, 89.0 * u),
        fields,
        bio: R::new(right, panel.y + 385.0 * u, right_w, 78.0 * u),
        stats,
        tabs,
        tab_box,
        button: R::new(x + 16.0 * u, panel.bottom() - 12.0 * u - 36.0 * u, 300.0 * u, 36.0 * u),
    };
    let sort = R::new(grid.right() - 200.0 * u, 96.0 * u, 200.0 * u, 32.0 * u);
    // The page's action row: right of the dossier's button to the panel's inner edge, 48u tall round the button's middle
    let b = dossier.button;
    let action_x = b.right() + 16.0 * u;
    let action = R::new(action_x, b.y + b.h / 2.0 - 24.0 * u, (panel.right() - 16.0 * u - action_x).max(0.0), 48.0 * u);
    // COUNTRY and FAVORITES left of the sort; the chips (and their LT / RT keys) end before them
    let favs = R::new(sort.x - FILTER_GAP * u - FAVS_W * u, sort.y, FAVS_W * u, sort.h);
    let country = R::new(favs.x - FILTER_GAP * u - COUNTRY_W * u, sort.y, COUNTRY_W * u, sort.h);
    let chips_right = country.x - CHIP_KEYS_W * u;
    // The scroll bar in the gap right of the grid
    let scroll_bar = R::new(grid.right() + SCROLL_BAR_X * u, grid.y, SCROLL_BAR_W * u, grid.h);
    let chips_x = x0 + m + CHIP_LT_ROOM * u;
    Ops { chips_area: R::new(chips_x, 96.0 * u, (chips_right - chips_x).max(0.0), 32.0 * u), country, favs, sort, cols, card_u, grid, dossier, overlay: narrow, action, scroll_bar, shared: s }
}

/// The class tabs of the picker: `n` of them across the picker, the strip's width shared when more than six
pub fn tab_rects(g: &Gear, n: usize) -> Vec<R> {
    if n <= g.tabs.len() {
        return g.tabs.iter().take(n).copied().collect();
    }
    let u = g.shared.u;
    let w = (g.picker.w - (n - 1) as f32 * 11.0 * u) / n as f32;
    (0..n).map(|k| R::new(g.picker.x + k as f32 * (w + 11.0 * u), g.picker.y, w, 56.0 * u)).collect()
}

/// A chip's room either side of its words
const CHIP_PAD: f32 = 10.0;

/// What OPERATORS' filter row measures on the page: its chips' words, the two keys' widths and FAVORITES' words
#[derive(Clone, Debug, Default)]
pub struct RowNeeds {
    pub chips: Vec<f32>,
    pub lt_w: f32,
    pub rt_w: f32,
    pub favs_text_w: f32,
}

/// The filter row's parts, left to right: LT, the chips, RT, COUNTRY, FAVORITES (the sort stays where `ops` puts it)
#[derive(Clone, Debug, Default)]
pub struct FilterRow {
    pub lt: R,
    pub chips: Vec<R>,
    pub rt: R,
    pub country: R,
    pub favs: R,
    /// Every chip whole and nothing squeezed past its ladder's last step
    pub fits: bool,
    /// The chips' words with their counts, FAVORITES' words, and the listed size the chips are set in
    pub labels: Vec<String>,
    pub favs_label: String,
    pub text: u32,
}

/// The chips' listed sizes the row tries in turn (the first when there is room), and the gap between a word and its count
const ROW_TEXT: [u32; 3] = [12, 11, 10];
const COUNT_GAPS: [&str; 2] = ["  ", " "];

impl Ops {
    /// The filter row from what the page measured: LT at the grid's left, the chips after it, RT after them, then COUNTRY
    /// and FAVORITES ending before the sort. FAVORITES is as wide as its words and the star need; when the row is too
    /// short, the chips' padding, the gaps and COUNTRY narrow step by step (`ROW_STEPS`) before anything is cut
    pub fn filter_row(&self, n: &RowNeeds) -> FilterRow {
        let u = self.shared.u;
        let (y, h) = (self.sort.y, self.sort.h);
        let favs_w = n.favs_text_w + (FAVS_STAR_ROOM + FAVS_END_ROOM) * u;
        let right = self.sort.x;
        let words: f32 = n.chips.iter().sum();
        let count = n.chips.len() as f32;
        let mut step = ROW_STEPS[0];
        let mut fits = false;
        for s in ROW_STEPS {
            step = s;
            let units = s.chip_gap * (count - 1.0).max(0.0) + 3.0 * s.key + 2.0 * s.filter + 2.0 * s.pad * count + s.country;
            if n.lt_w + n.rt_w + words + favs_w + units * u <= right - self.grid.x {
                fits = true;
                break;
            }
        }
        let lt = R::new(self.grid.x, y, n.lt_w, h);
        let mut x = lt.right() + step.key * u;
        let mut chips = Vec::new();
        for w in &n.chips {
            let r = R::new(x, y, w + 2.0 * step.pad * u, h);
            x = r.right() + step.chip_gap * u;
            chips.push(r);
        }
        let rt = R::new(chips.last().map_or(x, |c| c.right()) + step.key * u, y, n.rt_w, h);
        let favs = R::new(right - step.filter * u - favs_w, y, favs_w, h);
        let country = R::new(favs.x - step.filter * u - step.country * u, y, step.country * u, h);
        FilterRow { lt, chips, rt, country, favs, fits, labels: Vec::new(), favs_label: String::new(), text: 12 }
    }

    /// The filter row for the chips' `words` and their counts (`ALL` first), FAVORITES' count and the two keys' widths,
    /// `measure` giving a word's width at a listed size. The row's own squeeze goes first, then smaller chip type, and
    /// only last the double space between a word and its count
    pub fn fit_filter_row(&self, words: &[(String, String)], favs_n: &str, lt_w: f32, rt_w: f32, measure: &dyn Fn(u32, &str) -> f32) -> FilterRow {
        let attempts = ROW_TEXT.iter().map(|t| (*t, COUNT_GAPS[0])).chain(std::iter::once((ROW_TEXT[ROW_TEXT.len() - 1], COUNT_GAPS[1])));
        let mut last = FilterRow::default();
        for (text, gap) in attempts {
            let labels: Vec<String> = words.iter().map(|(w, n)| format!("{w}{gap}{n}")).collect();
            let favs_label = format!("FAVORITES{gap}{favs_n}");
            let needs = RowNeeds { chips: labels.iter().map(|l| measure(text, l)).collect(), lt_w, rt_w, favs_text_w: measure(FAVS_TEXT, &favs_label) };
            last = FilterRow { labels, favs_label, text, ..self.filter_row(&needs) };
            if last.fits {
                break;
            }
        }
        last
    }
}

/// The listed size FAVORITES' words are set in
pub const FAVS_TEXT: u32 = 12;

/// One step of the filter row's squeeze, in units: a chip's room either side of its words, the gap between chips, a key's
/// gap to what it brackets, COUNTRY's width, and the gap before COUNTRY and the sort
#[derive(Clone, Copy)]
struct RowStep {
    pad: f32,
    chip_gap: f32,
    key: f32,
    country: f32,
    filter: f32,
}

const ROW_STEPS: [RowStep; 5] = [
    RowStep { pad: CHIP_PAD, chip_gap: 8.0, key: CHIP_KEY_GAP, country: COUNTRY_W, filter: FILTER_GAP },
    RowStep { pad: 8.0, chip_gap: 6.0, key: 8.0, country: 124.0, filter: 10.0 },
    RowStep { pad: 6.0, chip_gap: 4.0, key: 6.0, country: 112.0, filter: 8.0 },
    RowStep { pad: 5.0, chip_gap: 4.0, key: 5.0, country: COUNTRY_MIN_W, filter: 6.0 },
    RowStep { pad: 4.0, chip_gap: 3.0, key: 4.0, country: COUNTRY_MIN_W, filter: 4.0 },
];

/// COUNTRY's narrowest: its chevron, and its value alone when the word "Country:" has no room (`COUNTRY_WORD_W`)
const COUNTRY_MIN_W: f32 = 100.0;
/// Below this width the control keeps its value only
pub const COUNTRY_WORD_W: f32 = 118.0;

/// FAVORITES' star and label start, and the room kept after its words
const FAVS_STAR_ROOM: f32 = 32.0;
const FAVS_END_ROOM: f32 = 16.0;

/// The gear screen's weapon slots, top to bottom, with their heights
pub const SLOT_H: [f32; 5] = [152.0, 104.0, 84.0, 84.0, 84.0];

/// The GEAR screen
#[derive(Clone, Debug)]
pub struct Gear {
    pub shared: Shared,
    pub column: R,
    pub face: R,
    pub who: R,
    pub slots: [R; 5],
    pub kits_label: R,
    pub kit_keys: [R; 10],
    pub kit_hints: [R; 2],
    pub picker: R,
    /// Up to six tabs, 136u x 56u, 11u apart
    pub tabs: [R; 6],
    pub count: R,
    pub sort: R,
    pub tiles_area: R,
    pub compare: R,
    pub cmp: Compare,
    /// The give menu, anchored above the compare buttons (a popup: it may cover other parts)
    pub give_menu: R,
}

/// The compare panel's parts
#[derive(Clone, Debug)]
pub struct Compare {
    pub wells: [R; 2],
    pub labels: [R; 2],
    pub names: [R; 2],
    /// Seven rows, 40u apart
    pub rows: [R; 7],
    pub desc: R,
    pub equip: R,
    pub give: R,
    /// The action row at the panel's foot
    pub row: R,
    /// Where the two values and the difference start, from the row's left
    pub value_x: [f32; 2],
}

/// The UNIFORM slot's showcase in the compare panel: EQUIPPED and SELECTED side by side, their names, the armour rows,
/// the description and the action row (the compare panel's: Options, Help, Give to team, All teams, EQUIP)
#[derive(Clone, Debug)]
pub struct Showcase {
    pub labels: [R; 2],
    pub wells: [R; 2],
    pub names: [R; 2],
    pub rows: [R; 5],
    pub desc: R,
    pub row: R,
    /// Where the two sides' values start, from a row's left
    pub value_x: [f32; 2],
}

/// A weapon or item tile's height (its width is a third of the picker less the gaps: three across, 12u apart; the
/// approved round-2 mock)
pub const TILE_H: f32 = 136.0;
/// The UNIFORM slot's grid (par+: launcher_uniform, PLAN-launcher-flow.md 14 and the approved mock): tall tiles four
/// across, 12u apart, the figure's well at the top of each
pub const UNI_COLS: usize = 4;
pub const UNI_TILE: [f32; 2] = [209.0, 300.0];
pub const UNI_GAP: f32 = 12.0;
pub const UNI_WELL: f32 = 260.0;
/// PATTERN and FAVORITES before the sort control, and the scroll bar right of the tiles
const UNI_CHIP_W: f32 = 150.0;
/// The weapons' filter row: Calibre, Suppressed, FAVORITES and Sort (the approved round-2 mock's widths)
const WEAPON_CHIP_W: [f32; 4] = [150.0, 170.0, 132.0, 180.0];
const UNI_CHIP_GAP: f32 = 8.0;
const UNI_TRACK_X: f32 = 6.0;
const UNI_TRACK_W: f32 = 6.0;
/// The showcase: its inner margin (and the gap between the sides), the labels, the 380u wells, the names, five 34u
/// rows and two lines of description; the action row is the compare panel's
const SHOW_PAD: f32 = 16.0;
const SHOW_LABEL_Y: f32 = 14.0;
const SHOW_LABEL_H: f32 = 16.0;
const SHOW_WELL_Y: f32 = 34.0;
const SHOW_WELL_H: f32 = 380.0;
const SHOW_NAME_GAP: f32 = 10.0;
const SHOW_NAME_H: f32 = 22.0;
const SHOW_ROWS_Y: f32 = 458.0;
const SHOW_ROW_H: f32 = 34.0;
const SHOW_DESC_GAP: f32 = 6.0;
const SHOW_DESC_H: f32 = 44.0;
const SHOW_VALUE_X: f32 = 170.0;
const SHOW_VALUE_BACK: f32 = 60.0;
pub const TILE_GAP: [f32; 2] = [12.0, 12.0];

impl Gear {
    /// Tile `n` of the grid scrolled by `scroll` (points down)
    pub fn tile_rect(&self, n: usize, scroll: f32) -> R {
        let u = self.shared.u;
        let (col, row) = (n % 3, n / 3);
        let w = (self.tiles_area.w - 2.0 * TILE_GAP[0] * u) / 3.0;
        R::new(self.tiles_area.x + col as f32 * (w + TILE_GAP[0] * u), self.tiles_area.y + row as f32 * (TILE_H + TILE_GAP[1]) * u - scroll, w, TILE_H * u)
    }

    /// Uniform tile `n` of the grid scrolled by `scroll`: `UNI_COLS` across
    pub fn uniform_tile_rect(&self, n: usize, scroll: f32) -> R {
        let u = self.shared.u;
        let (col, row) = (n % UNI_COLS, n / UNI_COLS);
        R::new(self.tiles_area.x + col as f32 * (UNI_TILE[0] + UNI_GAP) * u, self.tiles_area.y + row as f32 * (UNI_TILE[1] + UNI_GAP) * u - scroll, UNI_TILE[0] * u, UNI_TILE[1] * u)
    }

    pub fn uniform_tiles_height(&self, count: usize) -> f32 {
        let rows = count.div_ceil(UNI_COLS);
        (rows as f32 * (UNI_TILE[1] + UNI_GAP) - UNI_GAP).max(0.0) * self.shared.u
    }

    /// The uniform's well in tile `t`: the figure stands in it, the name under it
    pub fn uniform_well(&self, t: R) -> R {
        R::new(t.x, t.y, t.w, UNI_WELL * self.shared.u)
    }

    /// The UNIFORM slot's filter row: PATTERN, FAVORITES, then the sort control, `UNI_CHIP_GAP` apart
    pub fn uniform_chips(&self) -> [R; 3] {
        let u = self.shared.u;
        let favs = R::new(self.sort.x - (UNI_CHIP_GAP + UNI_CHIP_W) * u, self.sort.y, UNI_CHIP_W * u, self.sort.h);
        let pattern = R::new(favs.x - (UNI_CHIP_GAP + UNI_CHIP_W) * u, self.sort.y, UNI_CHIP_W * u, self.sort.h);
        [pattern, favs, self.sort]
    }

    /// The weapon slots' filter row: Calibre, Suppressed, FAVORITES, then the sort control, right-aligned on the picker
    pub fn weapon_chips(&self) -> [R; 4] {
        let u = self.shared.u;
        let mut right = self.picker.right();
        let mut out = [self.sort; 4];
        for k in (0..4).rev() {
            let w = WEAPON_CHIP_W[k] * u;
            out[k] = R::new(right - w, self.sort.y, w, self.sort.h);
            right -= w + UNI_CHIP_GAP * u;
        }
        out
    }

    /// The item slots' filter row: FAVORITES at the picker's right
    pub fn item_chips(&self) -> [R; 1] {
        [self.weapon_chips()[2]].map(|r| R::new(self.picker.right() - r.w, r.y, r.w, r.h))
    }

    /// The uniform grid's scroll bar, right of the tiles
    pub fn uniform_track(&self) -> R {
        let u = self.shared.u;
        R::new(self.picker.right() + UNI_TRACK_X * u, self.tiles_area.y, UNI_TRACK_W * u, self.tiles_area.h)
    }

    /// The showcase in the compare panel (the approved mock's measures)
    pub fn showcase(&self) -> Showcase {
        let u = self.shared.u;
        let (top, pad) = (self.compare.y, SHOW_PAD * u);
        let cx = self.compare.x + pad;
        let half = (self.compare.w - 3.0 * pad) / 2.0;
        let xs = [cx, cx + half + pad];
        let wells = xs.map(|x| R::new(x, top + SHOW_WELL_Y * u, half, SHOW_WELL_H * u));
        let labels = xs.map(|x| R::new(x, top + SHOW_LABEL_Y * u, half, SHOW_LABEL_H * u));
        let names = wells.map(|w| R::new(w.x, w.bottom() + SHOW_NAME_GAP * u, half, SHOW_NAME_H * u));
        let rows_y = top + SHOW_ROWS_Y * u;
        let rw = self.compare.w - 2.0 * pad;
        let rows = std::array::from_fn(|k| R::new(cx, rows_y + k as f32 * SHOW_ROW_H * u, rw, SHOW_ROW_H * u));
        let desc = R::new(cx, rows_y + 5.0 * SHOW_ROW_H * u + SHOW_DESC_GAP * u, rw, SHOW_DESC_H * u);
        let row = self.cmp.row;
        Showcase { labels, wells, names, rows, desc, row, value_x: [SHOW_VALUE_X * u, SHOW_VALUE_X * u + half - SHOW_VALUE_BACK * u] }
    }

    pub fn tiles_height(&self, count: usize) -> f32 {
        let rows = count.div_ceil(3);
        (rows as f32 * (TILE_H + TILE_GAP[1]) - TILE_GAP[1]).max(0.0) * self.shared.u
    }
}

pub fn gear(size: [f32; 2]) -> Gear {
    let s = shared(size);
    // The working columns in the centred 16:9 box: `x0` its left, `w` its width
    let b = wide_box(size);
    let (u, x0, w) = (s.u, b.x, b.w);
    let m = MARGIN * u;
    let top = s.body.y;
    let column = R::new(x0 + m, top, 368.0 * u, s.body.h);
    let mut y = top + 88.0 * u;
    let slots: [R; 5] = std::array::from_fn(|k| {
        let r = R::new(column.x, y, column.w, SLOT_H[k] * u);
        y += SLOT_H[k] * u + 8.0 * u;
        r
    });
    let kits_label = R::new(column.x, slots[4].bottom() + 12.0 * u, column.w, 18.0 * u);
    let key_gap = (column.w - 330.0 * u) / 9.0;
    let kit_keys = std::array::from_fn(|k| R::new(column.x + k as f32 * (33.0 * u + key_gap), kits_label.bottom() + 8.0 * u, 33.0 * u, 33.0 * u));
    let hints_y = kit_keys[0].bottom() + 10.0 * u;
    let kit_hints = [R::new(column.x, hints_y, 120.0 * u, 20.0 * u), R::new(column.x + 130.0 * u, hints_y, 120.0 * u, 20.0 * u)];
    let picker = R::new(x0 + 424.0 * u, top, 872.0 * u, s.body.h);
    let tabs = std::array::from_fn(|k| R::new(picker.x + k as f32 * 147.0 * u, top, 136.0 * u, 56.0 * u));
    // The sort control is never shorter than a widget needs, so the tiles start below it
    let bar_h = (28.0 * u).max(32.0);
    let count = R::new(picker.x, top + 68.0 * u, 300.0 * u, bar_h);
    let sort = R::new(picker.right() - 220.0 * u, top + 68.0 * u, 220.0 * u, bar_h);
    let tiles_y = (112.0 * u).max(68.0 * u + bar_h + 8.0 * u);
    let tiles_area = R::new(picker.x, top + tiles_y, picker.w, s.body.bottom() - top - tiles_y);
    // The compare keeps its designed width, at the right edge of a wide window and beside the picker in a narrow one
    let cmp_w = (w - m - 1320.0 * u).clamp(100.0, 568.0 * u);
    let compare = R::new(x0 + (w - m - cmp_w).max(1320.0 * u), top, cmp_w, s.body.h);
    let cx = compare.x + 16.0 * u;
    let cw = compare.w - 32.0 * u;
    let well_w = (cw - 16.0 * u) / 2.0;
    let wells = [R::new(cx, top + 32.0 * u, well_w, 92.0 * u), R::new(cx + well_w + 16.0 * u, top + 32.0 * u, well_w, 92.0 * u)];
    let labels = [R::new(cx, top + 12.0 * u, well_w, 16.0 * u), R::new(wells[1].x, top + 12.0 * u, well_w, 16.0 * u)];
    let names = [R::new(cx, top + 130.0 * u, well_w, 22.0 * u), R::new(wells[1].x, top + 130.0 * u, well_w, 22.0 * u)];
    let rows = std::array::from_fn(|k| R::new(cx, top + 172.0 * u + k as f32 * 40.0 * u, cw, 40.0 * u));
    let desc = R::new(cx, rows[6].bottom() + 16.0 * u, cw, 5.0 * 21.0 * u + 4.0 * u);
    let equip_w = (200.0 * u).min((cw - 16.0 * u) * 0.52);
    let equip = R::new(cx, compare.bottom() - 12.0 * u - 36.0 * u, equip_w, 36.0 * u);
    let give = R::new(equip.right() + 16.0 * u, equip.y, (180.0 * u).min(cw - 16.0 * u - equip_w), 36.0 * u);
    let menu_h = 296.0 * u;
    let give_menu = R::new(compare.x - 40.0 * u, equip.y - 8.0 * u - menu_h, (compare.w + 40.0 * u).min(420.0 * u), menu_h);
    Gear {
        face: R::new(column.x, top, 64.0 * u, 64.0 * u),
        who: R::new(column.x + 80.0 * u, top + 4.0 * u, column.w - 80.0 * u, 56.0 * u),
        column,
        slots,
        kits_label,
        kit_keys,
        kit_hints,
        picker,
        tabs,
        count,
        sort,
        tiles_area,
        compare,
        cmp: Compare { wells, labels, names, rows, desc, equip, give, row: R::new(cx, equip.y, cw, equip.h), value_x: [cw * 0.30, cw * 0.58] },
        give_menu,
        shared: s,
    }
}

/// `text` cut from the end until it is no wider than `max_w` (the caller's measure of a line)
pub fn fit(text: &str, max_w: f32, measure: impl Fn(&str) -> f32) -> String {
    let mut t: String = text.to_string();
    while !t.is_empty() && measure(&t) > max_w {
        t.pop();
    }
    t
}

/// `text`, or its start and two dots when it is wider than `max_w`
pub fn shorten(text: &str, max_w: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(text) <= max_w {
        return text.to_string();
    }
    let start = fit(text, max_w - measure(CARD_NAME_ELLIPSIS), measure);
    format!("{}{CARD_NAME_ELLIPSIS}", start.trim_end())
}

/// The listed sizes tried for an operator card's surname: the card's normal size down to the smallest readable OCRB size
pub const CARD_NAME_SIZE: u32 = 16;
pub const CARD_NAME_FLOOR: u32 = 10;
const CARD_NAME_SIZES: [u32; 3] = [CARD_NAME_SIZE, 12, CARD_NAME_FLOOR];
const CARD_NAME_ELLIPSIS: &str = "..";

/// Fits an operator card's surname into `max_w`: tries the card's normal size down to a readable floor, keeping the
/// whole name at the largest size that fits, and only cutting with an ellipsis at the floor
pub fn fit_card_name(name: &str, max_w: f32, measure: impl Fn(u32, &str) -> f32) -> (u32, String) {
    for size in CARD_NAME_SIZES {
        if measure(size, name) <= max_w {
            return (size, name.to_string());
        }
    }
    let cut = fit(name, max_w, |t| measure(CARD_NAME_FLOOR, &format!("{t}{CARD_NAME_ELLIPSIS}")));
    let text = if cut.is_empty() { fit(name, max_w, |t| measure(CARD_NAME_FLOOR, t)) } else { format!("{cut}{CARD_NAME_ELLIPSIS}") };
    (CARD_NAME_FLOOR, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [[f32; 2]; 4] = [[1280.0, 720.0], [1920.0, 1080.0], [2560.0, 1440.0], [3440.0, 1440.0]];

    /// A stand-in for measuring a label in a bitmap font: every letter this wide at the listed size
    fn measure(text: &str, listed: f32) -> f32 {
        text.chars().count() as f32 * (listed * 0.62 + 1.0)
    }

    fn no_overlaps(what: &str, size: [f32; 2], parts: &[(&str, R)]) {
        for (i, (a, ra)) in parts.iter().enumerate() {
            for (b, rb) in &parts[i + 1..] {
                assert!(!ra.overlaps(rb), "{what} at {size:?}: {a} {ra:?} overlaps {b} {rb:?}");
            }
        }
    }

    fn inside(what: &str, outer: &R, inner: &[(&str, R)]) {
        for (n, r) in inner {
            assert!(outer.contains(r), "{what}: {n} {r:?} is outside {outer:?}");
        }
    }

    #[test]
    fn the_unit_is_the_height_over_1080() {
        assert_eq!(unit([1920.0, 1080.0]), 1.0);
        assert!((unit([1280.0, 720.0]) - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(unit([3440.0, 1440.0]), 1440.0 / 1080.0);
        // A window narrower than 16:10 scales by its width, so the columns always fit
        assert!(unit([1024.0, 768.0]) < 768.0 / 1080.0);
    }

    #[test]
    fn the_shared_parts_do_not_overlap() {
        for size in SIZES {
            let s = shared(size);
            no_overlaps("shared", size, &[("header", s.header), ("body", s.body), ("strip", s.strip)]);
            inside("the window", &R::new(0.0, 0.0, size[0], size[1]), &[("play", s.play), ("strip", s.strip)]);
            assert!(s.header.contains(&s.play));
            assert_eq!(s.strip, page_grid(size).strip, "the strip sits on the page grid");
        }
    }

    #[test]
    fn strip_spans_the_width_with_four_columns() {
        let s = strip([1920.0, 1080.0], 4, [4, 2, 1, 3]);
        assert_eq!(s.rule_y, 848.0);
        assert_eq!(s.cols[0].x, 32.0);
        assert_eq!(s.cols[3].right(), 1888.0, "the last column ends at the right margin");
        assert!(s.cols.iter().all(|c| c.bottom() == 1048.0), "down to 1048u");
        for t in 0..3 {
            assert!((s.cols[t + 1].x - s.cols[t].right() - 24.0).abs() < 0.01, "24u gutters");
            assert_eq!(s.cols[t].w, s.cols[t + 1].w, "teams with men share the width alike");
        }
        assert!(s.slots.iter().all(|t| t.len() == 4), "one slot a place");
        let face = s.slots[0][0];
        assert_eq!((face.w, face.h), (80.0, 80.0), "80u faces at 1080");
        assert!((s.slots[0][1].x - face.right() - 8.0).abs() < 0.01, "8u apart");
        assert_eq!(s.colour_rules[0].h, 3.0);
        assert_eq!(s.title.y, s.note.y, "title, count and note on one line");
        assert_eq!(s.auto.right(), 1888.0, "AUTO at the title line's right end");
        for t in 0..TEAMS {
            assert!(s.team_autos[t].right() <= s.cols[t].right() + 0.01 && s.counts[t].right() <= s.team_autos[t].x);
        }
        // Three places and more lay out too
        for size in [5, 6] {
            let s = strip([1920.0, 1080.0], size, [size; TEAMS]);
            assert!(s.slots.iter().all(|t| t.len() == size));
        }
    }

    #[test]
    fn an_empty_team_collapses_to_one_slot_and_the_others_widen() {
        let s = strip([1920.0, 1080.0], 4, [4, 2, 0, 1]);
        assert_eq!(s.slots[2].len(), 1);
        assert!((s.slots[2][0].w - 120.0).abs() < 0.5);
        assert!(s.cols[0].w > s.cols[2].w);
        let even = strip([1920.0, 1080.0], 4, [4, 2, 1, 1]);
        assert!(s.cols[0].w > even.cols[0].w, "the freed width goes to the others");
        assert_eq!(s.cols[3].right(), 1888.0);
        assert_eq!(s.counts[2].w, 0.0, "an empty team shows its name, no count");
        // With no men at all the columns keep their share alike
        let none = strip([1920.0, 1080.0], 4, [0; TEAMS]);
        assert!(none.cols.iter().all(|c| (c.w - none.cols[0].w).abs() < 0.01));
        assert!(none.slots.iter().all(|t| t.len() == 1));
    }

    #[test]
    fn team_size_six_gives_six_slots_that_fit() {
        let six = strip([1920.0, 1080.0], 6, [6, 6, 6, 6]);
        assert!(six.slots.iter().all(|t| t.len() == 6 && t.iter().all(|r| r.right() <= 1888.0)));
        for t in 0..TEAMS {
            assert!(six.slots[t].last().unwrap().right() <= six.cols[t].right() + 0.01, "a team's faces stay in its column");
        }
        let five = strip([1920.0, 1080.0], 5, [5, 1, 0, 2]);
        assert_eq!(five.slots[0].len(), 5);
        assert!(five.slots[0][0].w <= 80.0);
    }

    #[test]
    fn no_strip_part_overlaps_at_720_1080_and_ultrawide() {
        for size in [[1280.0, 720.0], [1920.0, 1080.0], [3440.0, 1440.0], [5120.0, 1440.0], [1024.0, 768.0]] {
            for (team_size, men) in [(4, [4, 2, 0, 1]), (4, [0; TEAMS]), (6, [6, 6, 6, 6]), (5, [5, 0, 3, 0])] {
                let s = strip(size, team_size, men);
                let band = R::new(0.0, s.rule_y, size[0], STRIP_H * s.u);
                let mut parts = vec![("title", s.title), ("note", s.note), ("auto", s.auto)];
                for t in 0..TEAMS {
                    parts.push(("col", s.cols[t]));
                }
                no_overlaps("strip", size, &parts[..3]);
                inside("strip", &band, &parts);
                no_overlaps("columns", size, &parts[3..]);
                for t in 0..TEAMS {
                    let mut col = vec![("name", s.names[t]), ("count", s.counts[t]), ("auto", s.team_autos[t]), ("rule", s.colour_rules[t])];
                    for (a, b) in s.slots[t].iter().zip(&s.surnames[t]) {
                        col.push(("slot", *a));
                        col.push(("surname", *b));
                    }
                    no_overlaps("column", size, &col);
                    inside("column", &s.cols[t], &col);
                }
                assert!(s.title.bottom() <= s.cols[0].y && s.auto.bottom() <= s.cols[0].y, "{size:?}");
            }
        }
    }

    #[test]
    fn a_large_screen_shows_the_1080_page_larger() {
        assert_eq!(screen_scale([3840.0, 2160.0]), 2.0);
        assert_eq!(screen_scale([1920.0, 1080.0]), 1.0);
        assert_eq!(screen_scale([1280.0, 720.0]), 1.0);
        // The page is then laid out in points as a 1080 screen's is
        for px in [[3840.0, 2160.0], [2560.0, 1440.0], [3840.0, 2074.0]] {
            let k = screen_scale(px);
            assert!((unit([px[0] / k, px[1] / k]) - 1.0).abs() < 0.001, "{px:?}");
        }
    }

    #[test]
    fn the_strips_text_fits_its_boxes_at_every_size() {
        // The title and the count, a team's name; a surname too long for its face is fitted (widgets::name_fit)
        for size in SIZES {
            let s = strip(size, 4, [4, 4, 0, 0]);
            let u = s.u;
            let (ts, tk) = crate::launcher::bitmap_text::scale_for(16, u);
            assert!(measure("MISSION ROSTER", ts as f32) * tk as f32 + 16.0 * u + measure("24 / 24", ts as f32) * tk as f32 <= s.title.w, "{size:?}");
            let (ns, nk) = crate::launcher::bitmap_text::scale_for(12, u);
            assert!(measure("GREEN", ns as f32) * nk as f32 <= s.names[2].w, "an empty team's name fits {size:?}");
            assert!(measure("6 / 6", ns as f32) * nk as f32 <= s.counts[0].w);
        }
    }

    #[test]
    fn the_operators_parts_do_not_overlap() {
        for size in SIZES {
            let o = ops(size);
            let parts = [("header", o.shared.header), ("chips", o.chips_area), ("country", o.country), ("favs", o.favs), ("sort", o.sort), ("grid", o.grid), ("bar", o.scroll_bar), ("dossier", o.dossier.panel), ("strip", o.shared.strip)];
            no_overlaps("operators", size, &parts);
            // The grid is not under the bar, and ends where the body does
            assert!(o.grid.bottom() <= o.shared.strip.y);
            let d = &o.dossier;
            let mut inner = vec![("head", d.head), ("first", d.first_name), ("surname", d.surname), ("flag", d.flag), ("bio", d.bio), ("button", d.button)];
            inner.extend(d.tabs.iter().map(|t| ("tab", *t)));
            inner.extend(d.fields.iter().map(|f| ("field", *f)));
            for c in 0..2 {
                inner.extend(d.stats[c].iter().map(|f| ("stat", *f)));
            }
            no_overlaps("dossier", size, &inner);
            inside("dossier", &d.panel, &inner);
        }
    }


    /// The page's measure of a word at a listed size: a letter 8.5 wide a unit at 12, in proportion for the others
    fn row_row(o: &Ops, counts: &[usize; 6]) -> FilterRow {
        let u = o.shared.u;
        let words: Vec<(String, String)> = ["ALL", "ASSAULT", "SNIPER", "RECON", "DEMOLITIONS", "ELECTRONICS"].iter().zip(counts).map(|(w, n)| (w.to_string(), n.to_string())).collect();
        o.fit_filter_row(&words, "12", 29.0 * u, 29.0 * u, &|size, t| t.chars().count() as f32 * 8.5 * u * size as f32 / 12.0)
    }

    const ROW_SIZES: [[f32; 2]; 8] = [[1280.0, 720.0], [1600.0, 900.0], [1920.0, 1038.0], [1920.0, 1080.0], [2560.0, 1440.0], [2560.0, 1080.0], [3440.0, 1440.0], [5120.0, 1440.0]];

    #[test]
    fn the_filter_row_is_whole_and_clear_of_overlaps_at_every_window_size() {
        for size in ROW_SIZES {
            let o = ops(size);
            let u = o.shared.u;
            let row = row_row(&o, &[52, 24, 8, 9, 10, 11]);
            assert_eq!(row.chips.len(), 6, "{size:?}: every class chip is shown");
            for (r, l) in row.chips.iter().zip(&row.labels) {
                let w = l.chars().count() as f32 * 8.5 * u * row.text as f32 / 12.0;
                assert!(r.w >= w + 2.0 * 3.0 * u - 0.01, "{size:?}: a chip holds its words and count: {r:?} for {w}");
            }
            if size[0] >= 1920.0 {
                assert_eq!((row.text, row.labels[0].as_str()), (12, "ALL  52"), "{size:?}: the full type and the double space while there is room");
            }
            let mut parts = vec![("lt", row.lt), ("rt", row.rt), ("country", row.country), ("favs", row.favs), ("sort", o.sort)];
            parts.extend(row.chips.iter().map(|c| ("chip", *c)));
            no_overlaps("filter row", size, &parts);
            let last = row.chips.last().unwrap();
            assert!(row.rt.x >= last.right() && row.rt.right() <= row.country.x + 0.01, "{size:?}: RT sits between the last chip and COUNTRY: {:?}", row.rt);
            assert!(row.favs.w >= row.favs_label.chars().count() as f32 * 8.5 * u + 44.0 * u - 0.01, "{size:?}: FAVORITES holds its word and count: {:?}", row.favs);
            assert!(row.favs.right() <= o.sort.x && row.lt.x >= o.grid.x - 0.01, "{size:?}");
            assert!(row.fits, "{size:?}");
        }
    }

    #[test]
    fn the_grid_fills_the_width_up_to_the_dossier_and_the_right_margins_match() {
        for size in ROW_SIZES {
            let o = ops(size);
            let u = o.shared.u;
            let gap = o.dossier.panel.x - o.grid.right();
            assert!(gap <= 24.0 * u + 0.5 && gap >= 16.0 * u, "{size:?}: grid to dossier {gap}");
            let right = size[0] - MARGIN * u;
            assert!((o.dossier.panel.right() - right).abs() < 0.5, "{size:?}: dossier ends at the margin {}", o.dossier.panel.right());
            assert!((o.shared.play.right() - right).abs() < 0.5, "{size:?}: the header's PLAY ends there too");
            assert!((o.grid.x - MARGIN * u).abs() < 0.5, "{size:?}: the grid starts at the left margin");
            let last = o.card_rect(o.cols - 1, 0.0);
            assert!((last.right() - o.grid.right()).abs() < 0.5, "{size:?}: the last column ends at the grid's edge");
        }
    }

    #[test]
    fn the_page_reaches_the_windows_bottom_margin_and_the_strip_keeps_its_height() {
        for size in ROW_SIZES {
            let o = ops(size);
            let u = o.shared.u;
            let s = strip(size, PLACES, [0; TEAMS]);
            let gap = size[1] - s.cols[0].bottom();
            assert!(gap >= 0.0 && gap <= MARGIN * u + 0.01, "{size:?}: {gap} under the roster, the side margin is {}", MARGIN * u);
            assert!(size[1] - s.slots[0][0].bottom() <= MARGIN * u + 0.01, "{size:?}: an empty team's box ends on the bottom margin");
            assert!((s.cols[0].bottom() - s.rule_y - 200.0 * u).abs() < 0.01, "{size:?}: the strip is 200u tall");
            assert!((o.grid.bottom() - o.shared.body.bottom()).abs() < 0.01 && (o.dossier.panel.bottom() - o.shared.body.bottom()).abs() < 0.01, "{size:?}: the grid and the dossier run to the body's foot");
            assert!((o.shared.strip.y - o.shared.body.bottom() - 16.0 * u).abs() < 0.01, "{size:?}: 16u of body ground over the strip");
        }
    }

    #[test]
    fn the_grid_has_seven_columns_at_1080() {
        let o = ops([1920.0, 1080.0]);
        assert_eq!(o.cols, 7);
        assert_eq!(o.dossier.panel.x, 1210.0);
        assert_eq!(o.card_rect(0, 0.0), R::new(32.0, 152.0, 146.0, 252.0));
        assert_eq!(o.card_rect(8, 0.0).y, 152.0 + 268.0);
        assert_eq!(ops([1280.0, 720.0]).cols, 7);
    }

    #[test]
    fn an_ultrawide_window_keeps_the_16_9_columns_and_the_dossier() {
        // The dossier keeps its width and the cards take the rest of the width, so an ultrawide window adds columns
        let wide = ops([3440.0, 1440.0]);
        assert!(wide.cols > ops([2560.0, 1440.0]).cols);
        assert!((wide.dossier.panel.w - 678.0 * wide.shared.u).abs() < 0.01);
        assert!(wide.grid.right() <= wide.dossier.panel.x);
    }

    #[test]
    fn narrow_windows_drop_columns_but_never_below_four() {
        // The smallest window (16:10) holds five columns beside the dossier
        let o = ops([1024.0, 640.0]);
        assert_eq!(o.cols, 5);
        assert!(!o.overlay);
        assert!(o.grid.right() <= o.dossier.panel.x);
        // Where less room is left the count stops at four
        assert_eq!(grid_columns(600.0, 1.0), 4);
        assert_eq!(grid_columns(100.0, 1.0), 4);
        assert_eq!(grid_columns(1210.0, 1.0), 7);
    }

    #[test]
    fn the_card_parts_stack_without_overlap() {
        let c = card_parts(R::new(10.0, 20.0, 146.0, 252.0), 1.0);
        assert_eq!(c.band.y, 20.0 + 192.0);
        assert!(!c.band.overlaps(&c.name));
        assert!(c.health.bottom() <= c.band.y);
        assert!(R::new(10.0, 20.0, 146.0, 252.0).contains(&c.name));
    }

    #[test]
    fn the_gear_parts_do_not_overlap() {
        for size in SIZES {
            let g = gear(size);
            let mut tabs: Vec<(&str, R)> = g.tabs.iter().map(|t| ("tab", *t)).collect();
            tabs.push(("count", g.count));
            tabs.push(("sort", g.sort));
            tabs.push(("tiles", g.tiles_area));
            no_overlaps("picker", size, &tabs);
            inside("picker", &g.picker, &tabs);
            let top = [("header", g.shared.header), ("column", g.column), ("picker", g.picker), ("compare", g.compare), ("strip", g.shared.strip)];
            no_overlaps("gear", size, &top);
            let mut col: Vec<(&str, R)> = vec![("face", g.face), ("who", g.who), ("label", g.kits_label), ("hint0", g.kit_hints[0]), ("hint1", g.kit_hints[1])];
            col.extend(g.slots.iter().map(|s| ("slot", *s)));
            col.extend(g.kit_keys.iter().map(|s| ("key", *s)));
            no_overlaps("loadout", size, &col);
            inside("loadout", &g.column, &col);
            let c = &g.cmp;
            let mut cmp: Vec<(&str, R)> = vec![("desc", c.desc), ("equip", c.equip), ("give", c.give), ("well0", c.wells[0]), ("well1", c.wells[1]), ("label0", c.labels[0]), ("label1", c.labels[1]), ("name0", c.names[0]), ("name1", c.names[1])];
            cmp.extend(c.rows.iter().map(|r| ("row", *r)));
            no_overlaps("compare", size, &cmp);
            inside("compare", &g.compare, &cmp);
        }
    }

    #[test]
    fn the_uniform_tiles_are_four_across_and_the_showcase_fits_the_compare() {
        for size in SIZES {
            let g = gear(size);
            let u = g.shared.u;
            let t0 = g.uniform_tile_rect(0, 0.0);
            assert_eq!((t0.x, t0.y), (g.tiles_area.x, g.tiles_area.y));
            assert!((g.uniform_tile_rect(3, 0.0).right() - g.picker.right()).abs() < 0.01, "four across the picker at {size:?}");
            assert!((g.uniform_tile_rect(4, 0.0).y - (t0.y + 312.0 * u)).abs() < 0.01);
            assert_eq!(g.uniform_tile_rect(5, 10.0).y, g.uniform_tile_rect(5, 0.0).y - 10.0);
            assert!((g.uniform_tiles_height(8) - 612.0 * u).abs() < 0.01, "two rows");
            assert_eq!(g.uniform_tiles_height(0), 0.0);
            let w = g.uniform_well(t0);
            assert!((w.h - 260.0 * u).abs() < 0.01 && w.w == t0.w && w.y == t0.y);
            let chips = g.uniform_chips();
            assert_eq!(chips[2], g.sort);
            assert!(chips[0].right() < chips[1].x && chips[1].right() < chips[2].x && chips[0].x >= g.count.right() - 1.0, "one row, apart, past the count: {chips:?}");
            let track = g.uniform_track();
            assert!(track.x >= g.picker.right() && track.right() <= g.compare.x, "the bar between the tiles and the compare");
            let s = g.showcase();
            let half = (g.compare.w - 48.0 * u) / 2.0;
            assert!((s.wells[0].w - half).abs() < 0.01 && (s.wells[0].h - 380.0 * u).abs() < 0.01);
            assert!((s.wells[1].right() - (g.compare.right() - 16.0 * u)).abs() < 0.01);
            assert!(s.wells[1].x > s.wells[0].right());
            assert!(s.rows[0].y >= s.names[0].bottom() && s.desc.y >= s.rows[4].bottom());
            assert!(s.desc.bottom() <= s.row.y, "the description ends above the action row at {size:?}");
            assert!(s.row.x >= g.compare.x && s.row.right() <= g.compare.right() + 0.01 && s.row.bottom() <= g.compare.bottom(), "fitted to the panel: {:?}", s.row);
            assert_eq!(s.row, g.cmp.row, "one action row on every slot");
        }
        let g = gear([1920.0, 1080.0]);
        assert_eq!((g.uniform_tile_rect(0, 0.0).w, g.uniform_tile_rect(0, 0.0).h), (209.0, 300.0));
        assert_eq!(g.uniform_tile_rect(1, 0.0).x, 424.0 + 221.0);
        assert_eq!(g.showcase().wells[0], R::new(1336.0, 130.0, 260.0, 380.0));
    }

    #[test]
    fn the_weapon_filter_row_and_the_action_row_are_the_mocks() {
        for size in SIZES {
            let g = gear(size);
            let u = g.shared.u;
            let c = g.weapon_chips();
            assert!((c[3].right() - g.picker.right()).abs() < 0.01, "Sort at the picker's right");
            for k in 0..3 {
                assert!((c[k + 1].x - c[k].right() - 8.0 * u).abs() < 0.01, "8u apart at {size:?}");
            }
            assert!(c[0].x > g.count.x, "after the count");
            assert_eq!(g.item_chips()[0].right(), c[3].right());
            assert!((g.cmp.row.right() - (g.compare.right() - 16.0 * u)).abs() < 0.01 && g.cmp.row.x >= g.compare.x);
            assert!(g.cmp.row.y >= g.cmp.desc.bottom());
        }
        let g = gear([1920.0, 1080.0]);
        let c = g.weapon_chips();
        assert_eq!([c[0].w, c[1].w, c[2].w, c[3].w], [150.0, 170.0, 132.0, 180.0]);
        assert_eq!(c[0].x, 1296.0 - 180.0 - 132.0 - 170.0 - 150.0 - 24.0);
    }

    #[test]
    fn the_gear_columns_are_the_designs_at_1080() {
        let g = gear([1920.0, 1080.0]);
        assert_eq!(g.column, R::new(32.0, 96.0, 368.0, g.shared.body.h));
        assert_eq!(g.slots[0].y, 184.0);
        assert_eq!(g.slots[1].y, 184.0 + 152.0 + 8.0);
        assert_eq!(g.picker.x, 424.0);
        assert_eq!(g.picker.right(), 1296.0);
        assert_eq!(g.tabs[5].right(), 424.0 + 5.0 * 147.0 + 136.0);
        assert!(g.tabs[5].right() <= g.picker.right());
        assert_eq!(g.compare.x, 1320.0);
        assert_eq!(g.compare.right(), 1888.0);
        assert!((g.tile_rect(0, 0.0).w - 848.0 / 3.0).abs() < 0.01, "three across, 12u apart");
        assert_eq!(g.tile_rect(0, 0.0).h, 136.0);
        assert!((g.tile_rect(1, 0.0).x - (424.0 + 848.0 / 3.0 + 12.0)).abs() < 0.01);
        assert_eq!(g.tile_rect(3, 0.0).y, g.tiles_area.y + 148.0);
        assert!((g.tile_rect(2, 0.0).right() - 1296.0).abs() < 0.01);
    }

    #[test]
    fn the_tabs_follow_the_label_widths() {
        let t = header([1920.0, 1080.0], &[100.0, 120.0, 60.0], 50.0, [40.0, 40.0]);
        assert_eq!(t.tabs.len(), 3);
        assert_eq!(t.tabs[1].x, t.tabs[0].right() + 40.0);
        assert!(t.rb.x > t.tabs[2].right());
        assert!(!t.lb.overlaps(&t.tabs[0]));
        assert!(!t.rb.overlaps(&t.tabs[2]));
    }

    #[test]
    fn lt_and_rt_bracket_the_chips_they_switch() {
        // operators-1.png [M]: LT at the margin, the ALL chip at 73 px, RT after the last chip (SET AUDIT: LT/RT bracket
        // the lists they switch)
        let o = ops([1920.0, 1080.0]);
        let row = o.filter_row(&RowNeeds { chips: vec![60.0, 90.0], lt_w: 29.0, rt_w: 29.0, favs_text_w: 100.0 });
        assert!((row.lt.x - MARGIN).abs() < 0.5 && (row.chips[0].x - (row.lt.right() + 11.0)).abs() < 0.5, "{:?}", row.lt);
        assert!((row.rt.x - (row.chips[1].right() + 11.0)).abs() < 0.5, "{:?}", row.rt);
    }

    #[test]
    fn a_long_text_is_cut_to_its_box() {
        let w = |t: &str| t.chars().count() as f32 * 10.0;
        assert_eq!(fit("CHAVEZ", 100.0, w), "CHAVEZ");
        assert_eq!(fit("BECKENBAUER", 100.0, w), "BECKENBAUE");
        assert_eq!(fit("BECKENBAUER", 5.0, w), "");
    }

    const SHAPES: [[f32; 2]; 7] = [[1024.0, 640.0], [1024.0, 768.0], [1280.0, 720.0], [1920.0, 1080.0], [2560.0, 1440.0], [3440.0, 1440.0], [5120.0, 1440.0]];

    #[test]
    fn the_gear_compare_fits_every_window_shape() {
        for size in SHAPES {
            let g = gear(size);
            let u = g.shared.u;
            let c = &g.cmp;
            let win = R::new(0.0, 0.0, size[0], size[1]);
            assert!(win.contains(&g.compare), "{size:?} compare {:?}", g.compare);
            assert!(!g.compare.overlaps(&g.picker), "{size:?}");
            assert!(g.compare.w <= 568.0 * u + 0.01, "{size:?}: the compare stops at its designed width");
            assert!(g.compare.contains(&c.equip) && g.compare.contains(&c.give), "{size:?}");
            assert!(!c.equip.overlaps(&c.give), "{size:?}");
            // The two value columns sit apart, inside the panel, with room for a value and a difference
            assert!(c.value_x[0] >= 100.0 * u, "{size:?}");
            assert!(c.value_x[1] - c.value_x[0] >= 90.0 * u, "{size:?}");
            assert!(c.value_x[1] + 90.0 * u + 40.0 * u <= g.compare.w - 32.0 * u + 0.01 || size[0] / size[1] < 1.4, "{size:?} {:?}", c.value_x);
            assert!(c.value_x[1] + 80.0 * u <= g.compare.w - 32.0 * u, "{size:?}");
        }
    }

    #[test]
    fn more_class_tabs_than_six_share_the_pickers_width() {
        let g = gear([1920.0, 1080.0]);
        let tabs = tab_rects(&g, 9);
        assert_eq!(tabs.len(), 9);
        for (i, a) in tabs.iter().enumerate() {
            assert!(g.picker.contains(a), "{a:?}");
            assert!(a.w >= 40.0, "{a:?}");
            for b in &tabs[i + 1..] {
                assert!(!a.overlaps(b));
            }
        }
        assert_eq!(tab_rects(&g, 3).len(), 3);
        assert_eq!(tab_rects(&g, 3)[0], g.tabs[0], "a few keep their designed size");
    }

    #[test]
    fn page_grid_matches_the_4_7_grid_at_1080() {
        let g = page_grid([1920.0, 1080.0]);
        assert_eq!((g.left.x, g.left.w, g.middle.x, g.middle.w, g.right.x), (32.0, 336.0, 392.0, 720.0, 1136.0));
        assert_eq!(g.right.right(), 1920.0 - 32.0, "the right column ends at the margin");
        assert_eq!((g.content.y, g.content.bottom(), g.action.y, g.strip.y, g.strip.bottom()), (96.0, 744.0, 768.0, 848.0, 1048.0));
        assert_eq!((g.action.h, g.strip.h), (48.0, 200.0));
        assert_eq!((g.header.x, g.header.w, g.strip.x, g.strip.w), (0.0, 1920.0, 0.0, 1920.0));
    }

    #[test]
    fn page_grid_keeps_column_widths_on_ultrawide() {
        let w = page_grid([3440.0, 1440.0]);
        assert_eq!((w.left.w, w.middle.w), (336.0 * w.u, 720.0 * w.u));
        assert!((w.left.x - (3440.0 - 1440.0 * 16.0 / 9.0) / 2.0 - 32.0 * w.u).abs() < 0.5);
        assert!((w.right.w - 752.0 * w.u).abs() < 0.5, "{:?}", w.right);
        assert_eq!((w.header.w, w.strip.w), (3440.0, 3440.0), "header and strip span the window");
        let b = wide_box([3440.0, 1440.0]);
        assert!((b.w - 1440.0 * 16.0 / 9.0).abs() < 0.5 && (b.x - (3440.0 - b.w) / 2.0).abs() < 0.5);
        assert_eq!(wide_box([1920.0, 1080.0]), R::new(0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(wide_box([1280.0, 1024.0]), R::new(0.0, 0.0, 1280.0, 1024.0));
    }

    #[test]
    fn page_grid_has_no_overlaps_at_every_size() {
        for s in [[1024., 768.], [1280., 720.], [1280., 1024.], [1920., 1080.], [2560., 1080.], [2560., 1440.], [3440., 1440.], [3840., 2160.], [5120., 1440.]] {
            let g = page_grid(s);
            assert!(!g.left.overlaps(&g.middle) && !g.middle.overlaps(&g.right) && g.right.right() <= s[0] - 31.0 * g.u, "{s:?}: {g:?}");
            no_overlaps("page grid", s, &[("header", g.header), ("content", g.content), ("action", g.action), ("strip", g.strip)]);
            inside("page grid", &g.content, &[("left", g.left), ("middle", g.middle), ("right", g.right)]);
            assert!(g.strip.bottom() <= s[1] + 0.01, "{s:?}: the strip fits the window");
        }
    }

    /// The header's widths with the widest real labels, at a window size: OCRB sizes as the font sets them there
    fn header_widths(size: [f32; 2]) -> (Vec<f32>, f32, [f32; 2], BlockWidths) {
        let u = unit(size);
        let ocrb = |listed: u32, t: &str| {
            let (s, k) = crate::launcher::bitmap_text::scale_for(listed, u);
            measure(t, s as f32) * k as f32
        };
        let tabs: Vec<f32> = ["MISSION", "BRIEFING", "OPERATORS", "GEAR"].iter().map(|t| ocrb(18, t)).collect();
        let line = if block_one_line(u) { 12 } else { 16 };
        let w = BlockWidths { name: ocrb(line, "MANSION"), kind: ocrb(12, "TERRORIST HUNT"), word: ocrb(16, "VETERAN"), medal: [12.0 * u, 20.0 * u] };
        (tabs, ocrb(18, "HOME"), [40.0 * u, 40.0 * u], w)
    }

    #[test]
    fn the_block_is_plays_height_and_ends_12u_left_of_play() {
        for size in SIZES {
            let u = unit(size);
            let (tabs, crumb, keys, w) = header_widths(size);
            let h = header(size, &tabs, crumb, keys);
            assert_eq!(h.play.w, 200.0 * u, "PLAY is 200u wide");
            assert!((h.play.right() - (size[0] - MARGIN * u)).abs() < 0.01);
            let b = mission_block(size, h.play.x - 12.0 * u, w);
            assert_eq!((b.well.y, b.well.h), (h.play.y, h.play.h), "{size:?}");
            assert!((b.well.right() - (h.play.x - 12.0 * u)).abs() < 0.01, "{size:?}: {b:?}");
            assert_eq!(b.rule.h, 24.0 * u);
            assert!((b.rule.y + b.rule.h / 2.0 - (b.well.y + b.well.h / 2.0)).abs() < 0.01, "the rule is centred");
            inside("the well", &b.well, &[("name", b.name), ("kind", b.kind), ("rule", b.rule), ("medal", b.medal), ("word", b.word)]);
            no_overlaps("the block", size, &[("name", b.name), ("kind", b.kind), ("rule", b.rule), ("medal", b.medal), ("word", b.word)]);
        }
    }

    #[test]
    fn under_u_0_9_the_block_is_one_line() {
        let w = BlockWidths { name: 60.0, kind: 120.0, word: 70.0, medal: [8.0, 12.0] };
        let small = mission_block([1280.0, 720.0], 1000.0, w);
        assert!(small.one_line);
        assert_eq!(small.name.y, small.kind.y, "name then kind on one line");
        assert!(small.kind.x >= small.name.right());
        let big = mission_block([1920.0, 1080.0], 1500.0, w);
        assert!(!big.one_line);
        assert_eq!(big.name.x, big.kind.x, "name over kind, on one left edge");
        assert!(big.kind.y >= big.name.bottom());
        assert!(block_one_line(0.89) && !block_one_line(0.9));
    }

    fn same_moved(what: &str, a: &R, b: &R, dx: f32) {
        let m = a.moved(dx, 0.0);
        assert!((m.x - b.x).abs() < 0.01 && (m.y - b.y).abs() < 0.01 && (m.w - b.w).abs() < 0.01 && (m.h - b.h).abs() < 0.01, "{what}: {a:?} moved {dx} is not {b:?}");
    }

    #[test]
    fn on_an_ultrawide_window_the_working_columns_keep_their_widths_and_move_together_into_the_centred_body() {
        let (wide, ultra) = ([2560.0, 1440.0], [3440.0, 1440.0]);
        let dx = (ultra[0] - wide[0]) / 2.0;
        let (a, b) = (ops(wide), ops(ultra));
        // OPERATORS spans the window between its margins, as the header and the strip do (its own tests)
        assert!((b.dossier.panel.right() - (ultra[0] - MARGIN * unit(ultra))).abs() < 0.01 && (a.dossier.panel.right() - (wide[0] - MARGIN * unit(wide))).abs() < 0.01);
        let (c, d) = (gear(wide), gear(ultra));
        for (n, ra, rb) in [("column", c.column, d.column), ("picker", c.picker, d.picker), ("sort", c.sort, d.sort), ("tiles", c.tiles_area, d.tiles_area), ("compare", c.compare, d.compare), ("equip", c.cmp.equip, d.cmp.equip), ("give menu", c.give_menu, d.give_menu), ("tab 0", c.tabs[0], d.tabs[0])] {
            same_moved(n, &ra, &rb, dx);
        }
        assert!((d.column.x - (ultra[0] - d.compare.right())).abs() < 0.01, "GEAR centred");
        // The header and the roster strip span the window
        assert_eq!(b.shared.header.w, ultra[0]);
        let s = strip(ultra, PLACES, [4, 4, 4, 4]);
        assert!((s.cols[3].right() - (ultra[0] - MARGIN * unit(ultra))).abs() < 0.01, "the strip's last team ends at the window's margin");
        assert!((s.auto.right() - (ultra[0] - MARGIN * unit(ultra))).abs() < 0.01);
    }

    #[test]
    fn header_parts_never_overlap_at_720_and_1080() {
        for size in [[1280.0, 720.0], [1920.0, 1080.0]] {
            let u = unit(size);
            let (tabs, crumb, keys, w) = header_widths(size);
            let h = header(size, &tabs, crumb, keys);
            let b = mission_block(size, h.play.x - 12.0 * u, w);
            let watch = watch_toggle(size, b.well.x - 12.0 * u, 90.0 * u);
            let mut parts = vec![("crumb", h.crumb), ("divider", h.divider), ("lb", h.lb), ("rb", h.rb), ("block", b.well), ("watch", watch), ("play", h.play)];
            for t in &h.tabs {
                parts.push(("tab", *t));
            }
            no_overlaps("header", size, &parts);
            inside("header", &R::new(0.0, 0.0, size[0], 72.0 * u), &parts);
            assert!(h.crumb.x < h.divider.x && h.divider.x < h.lb.x && h.lb.x < h.tabs[0].x && h.tabs[3].x < h.rb.x, "HOME | LB tabs RB");
            assert!(watch.right() <= b.well.x && b.well.right() <= h.play.x, "the watch toggle and the block sit left of PLAY");
        }
    }

    #[test]
    fn card_name_shrinks_long_surnames_to_fit_and_ellipsises_only_below_the_floor() {
        let size = [1280.0, 720.0];
        let l = ops(size);
        let u = l.shared.u;
        let parts = card_parts(l.card_rect(0, 0.0), l.card_u);
        let room = parts.name.w - 16.0 * u;
        let ocrb = |listed: u32, t: &str| {
            let (s, k) = crate::launcher::bitmap_text::scale_for(listed, u);
            measure(t, s as f32) * k as f32
        };

        let (short_sz, short_text) = fit_card_name("CHAVEZ", room, ocrb);
        assert_eq!(short_sz, CARD_NAME_SIZE, "a short name keeps the card's normal size");
        assert_eq!(short_text, "CHAVEZ");

        let (long_sz, long_text) = fit_card_name("BECKENBAUER", room, ocrb);
        assert!(long_sz < CARD_NAME_SIZE && long_sz >= CARD_NAME_FLOOR, "BECKENBAUER shrinks within readable bounds: {long_sz}");
        assert_eq!(long_text, "BECKENBAUER", "BECKENBAUER fits whole without being cut");
        assert!(ocrb(long_sz, &long_text) <= room);

        let (very_sz, very_text) = fit_card_name("WOLFSCHLEGELSTEINHAUSEN", room, ocrb);
        assert_eq!(very_sz, CARD_NAME_FLOOR, "a very long name stops at the readable floor");
        assert!(very_text.ends_with(".."), "only below the floor does it take an ellipsis: {very_text}");
        assert!(very_text.len() > 2 && ocrb(very_sz, &very_text) <= room);
    }

    #[test]
    fn a_cut_word_ends_in_two_dots() {
        let w = |t: &str| t.chars().count() as f32;
        assert_eq!(shorten("Arnavisca", 9.0, w), "Arnavisca");
        assert_eq!(shorten("Arnavisca", 7.0, w), "Arnav..");
        assert_eq!(shorten("Van Der Berg", 6.0, w), "Van..");
    }
}
