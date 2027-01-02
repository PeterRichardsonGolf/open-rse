//! The team member page: a column of up to four member rows (the leader first), each with its
//! name, its kit and its heart trace, the leader's portrait and the others' small faces, and
//! under them the team's rules of engagement, speed and hold. Drawn in the page's own 196 x 114
//! units; `page_draws` puts it in the panel. In the strip's maps mode the page is not shown (the
//! maps take its place).

use crate::plan::steps::{RoeMode, RoeSpeed};
use crate::shell::tables::Tables;
use crate::shell::Draw;

use super::trace::{self, HeartTrace};
use super::tgw::COLOURS;
use super::{frame_at, part_rect, shifted, Measure, Part, WORD_FONT};

/// What the strip's left and middle show
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PageMode {
    /// The small map, the inventory window and the member page
    #[default]
    Member = 0,
    /// The maps of the teams, side by side, in place of those three
    Maps = 1,
    /// The orders page's buttons, in place of those three
    Orders = 2,
}

/// The names of the pages, as the `action_page` setting takes them
pub const PAGE_NAMES: [&str; 3] = ["member", "maps", "orders"];

impl PageMode {
    pub fn from_setting(value: usize) -> PageMode {
        match value {
            1 => PageMode::Maps,
            2 => PageMode::Orders,
            _ => PageMode::Member,
        }
    }
}

/// The strip's page keys: the maps page (G) and the orders page (U)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarPage {
    Maps,
    Orders,
}

impl BarPage {
    pub fn from_name(name: &str) -> Option<BarPage> {
        match name.to_ascii_lowercase().as_str() {
            "maps" => Some(BarPage::Maps),
            "orders" => Some(BarPage::Orders),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            BarPage::Maps => "maps",
            BarPage::Orders => "orders",
        }
    }

    /// Whether this key does anything: the orders page is the original strip's and takes orders,
    /// so there is none under the modern HUD or in a replay
    pub fn allowed(self, original_hud: bool, replay: bool) -> bool {
        self == BarPage::Maps || original_hud && !replay
    }

    /// The page the strip is on (the `action_page` setting: 0 the member page, 1 the maps, 2 the
    /// orders) after this key is pressed on `shown`. The maps key turns the member page or the
    /// orders to the maps, and the maps back to the member page; the orders key turns the member
    /// page or the maps to the orders, and the orders back to the member page.
    pub fn press(self, shown: usize) -> Option<usize> {
        let page = match self {
            BarPage::Maps => PageMode::Maps,
            BarPage::Orders => PageMode::Orders,
        };
        Some(if shown == page as usize { PageMode::Member as usize } else { page as usize })
    }
}

/// One member's row: who it is, the name and kit lines, the faces, and how the member is (the
/// light's frame: healthy 0 to dead 3), which picks the heart trace
#[derive(Clone, Debug, PartialEq, Default)]
pub struct MemberRow {
    /// The player's slot: a new member in a row starts its trace over
    pub slot: usize,
    /// The name as the row shows it (see `shown_name`)
    pub name: String,
    /// The kit's name, as the plan gives it
    pub kit: String,
    pub state: u8,
    /// The member's small face (a strip of three faces) and the portrait the leader's row shows
    pub small_face: Option<String>,
    pub leader_face: Option<String>,
    /// The heart trace as it stands; a row without one shows the empty box
    pub trace: Option<HeartTrace>,
}

/// What the member page shows
#[derive(Clone, Debug, PartialEq)]
pub struct PageFacts {
    pub mode: PageMode,
    /// The team whose page it is (blue 0, red 1, green 2, gold 3)
    pub team: usize,
    /// The members in order, the leader first
    pub rows: Vec<MemberRow>,
    pub roe: RoeMode,
    pub speed: RoeSpeed,
    pub holding: bool,
    /// How many rows the page has: the original's four, or the team size of the `team_size`
    /// setting when it is larger (an addition: those rows share the four's height)
    pub size: usize,
}

impl Default for PageFacts {
    fn default() -> Self {
        PageFacts { mode: PageMode::Member, team: 0, rows: Vec::new(), roe: RoeMode::Engage, speed: RoeSpeed::Normal, holding: false, size: ROWS }
    }
}

/// The page holds four member rows; each is 21 tall and the next is 2 below it
const ROW_STEP: f32 = 23.0;
const ROW_GAP: f32 = 2.0;
const ROWS: usize = 4;
const ROW_ART_FRAMES: u32 = 2;
/// The name and kit lines' boxes (left, top, right, bottom; the width is right - left) in a row:
/// the leader's, then the others'
const LEADER_LINES: [[i32; 4]; 2] = [[61, 0, 139, 11], [61, 10, 139, 21]];
const MEMBER_LINES: [[i32; 4]; 2] = [[80, 0, 140, 11], [80, 10, 140, 21]];
/// The leader's face cell: the frame (the first of its two) at the page's top left, the
/// portrait one in from it
const LEADER_FRAME_FRAMES: u32 = 2;
const PORTRAIT_AT: [f32; 2] = [1.0, 1.0];
/// The others' small face in their row, the first of its strip of three
const SMALL_FACE_AT: [f32; 2] = [55.0, 1.0];
const SMALL_FACE_FRAMES: u32 = 3;
/// The rules of engagement row's three cells: their place in the page and their spacing. The
/// mode and speed cells show their art's second frame; the hold cell its second when the team
/// holds, else its first.
const RULES_AT: [f32; 2] = [0.0, 93.0];
const RULES_STEP: f32 = 65.0;
const CELL_FRAMES: u32 = 2;
/// The team's name plate on the page, under the leader's face cell
const PLATE_AT: [f32; 2] = [5.0, 47.0];

/// A member's name as the row shows it: the text after a leading `*`, else after the first
/// space ("Santiago Arnavisca" shows "Arnavisca"); a name with neither shows whole
pub fn shown_name(name: &str) -> String {
    if let Some(rest) = name.strip_prefix('*') {
        return rest.to_string();
    }
    name.split_once(' ').map_or(name, |(_, rest)| rest).to_string()
}

/// The key of a team's colour in the colour table (the table spells the last three with the
/// letters swapped)
fn team_colour(t: &Tables, team: usize) -> Option<[u8; 3]> {
    let name = COLOURS[team.min(3)].to_ascii_uppercase();
    [format!("RSC_ASGW_{name}"), format!("RSC_ASWG_{name}")].iter().find_map(|k| t.colours.get(k)).copied()
}

/// The text cut from its end until it fits `width`
fn fitted(m: &dyn Measure, text: &str, width: f32) -> String {
    let mut s = text.to_string();
    while !s.is_empty() && m.width(WORD_FONT, &s) > width {
        s.pop();
    }
    s
}

fn text(words: String, x: f32, y: f32, colour: [u8; 3]) -> Draw {
    Draw::Text { font: WORD_FONT.to_string(), gap: None, text: words, x, y, colour }
}

/// Half of a whole number of units, the fraction cut off
fn half(v: f32) -> f32 {
    (v / 2.0).trunc()
}

/// The page's draws in the page's own units (its top left is 0, 0), at `now_ms` (the blink of a
/// trace)
pub fn page_in_page(f: &PageFacts, t: &Tables, m: &dyn Measure, now_ms: u32) -> Vec<Draw> {
    let mut out = Vec::new();
    // A team with no one in it has no page
    if f.mode != PageMode::Member || f.rows.is_empty() {
        return out;
    }
    let colour = COLOURS[f.team.min(3)];
    let words = team_colour(t, f.team);
    // The page itself: the team's name plate, then the rules row
    let plate = format!("{colour}_name");
    out.push(frame_at(&plate, 1, 0, PLATE_AT[0], PLATE_AT[1]));
    if let (Some(c), Some([w, h]), Some(name)) = (words, m.art_size(&plate), t.strings.get(&format!("ASGW_TEAM_{}", colour.to_ascii_uppercase()))) {
        let x = PLATE_AT[0] + half(w - m.width(WORD_FONT, name));
        out.push(text(name.clone(), x, PLATE_AT[1] + half(h - m.height(WORD_FONT)), c));
    }
    let roe_key = format!("ASGW_TM_ROE_STATE_{}", match f.roe { RoeMode::Engage => 1, RoeMode::SilentEngage => 2, RoeMode::Recon => 3, RoeMode::Escort => 4 });
    let speed_key = format!("ASGW_ROE_SPEED_{}", match f.speed { RoeSpeed::Cautious => 1, RoeSpeed::Normal => 2, RoeSpeed::Blitz => 3 });
    let mode_colour = t.colours.get(&format!("RSC_ASGW_MODE_{}", 5 + f.team.min(3))).copied();
    let cells = [("roebox", 1, roe_key, mode_colour), ("roebox", 1, speed_key, mode_colour), ("hold", u32::from(f.holding), "ASGW_HOLD".to_string(), words)];
    for (n, (art, frame, key, c)) in cells.into_iter().enumerate() {
        let (x, y) = (RULES_AT[0] + RULES_STEP * n as f32, RULES_AT[1]);
        let art = format!("{colour}_{art}");
        out.push(frame_at(&art, CELL_FRAMES, frame, x, y));
        // Centred in the cell: across its art's width, and down one frame (half the art's height)
        if let (Some(c), Some([w, h]), Some(s)) = (c, m.art_size(&art), t.strings.get(&key)) {
            let across = half(w - m.width(WORD_FONT, s)).max(0.0);
            out.push(text(s.clone(), x + across, y + half(half(h) - m.height(WORD_FONT)), c));
        }
    }
    // The rows over the page. More than the original's four (the team_size setting) share the
    // four's height, above the rules row: each row's art and face as much lower, the name alone.
    let shown = f.size.max(ROWS);
    let (step, scale) = if shown > ROWS { (RULES_AT[1] / shown as f32, RULES_AT[1] / shown as f32 / ROW_STEP) } else { (ROW_STEP, 1.0) };
    let scaled = |d: Draw, across: bool| match d {
        Draw::Bitmap { name, frame, frames, x, y, src, alpha, .. } if scale < 1.0 => {
            let size = m.art_size(&name).map(|[w, h]| [if across { w * scale } else { w }, h / frames.max(1) as f32 * scale]);
            Draw::Bitmap { name, frame, frames, x, y, src, size, alpha }
        }
        d => d,
    };
    for (k, row) in f.rows.iter().take(shown).enumerate() {
        let y = k as f32 * step;
        let art = if k == 0 { "leader" } else { "teammem" };
        out.push(scaled(frame_at(&format!("{colour}_{art}"), ROW_ART_FRAMES, 0, 0.0, y), false));
        if k == 0 {
            out.push(frame_at(&format!("{colour}_leaderhead"), LEADER_FRAME_FRAMES, 0, 0.0, y));
            if let Some(face) = &row.leader_face {
                out.push(frame_at(face, 1, 0, PORTRAIT_AT[0], y + PORTRAIT_AT[1]));
            }
        } else if let Some(face) = &row.small_face {
            out.push(scaled(frame_at(face, SMALL_FACE_FRAMES, 0, SMALL_FACE_AT[0], y + SMALL_FACE_AT[1] * scale), true));
        }
        // The name over the kit, each from its box's left and centred down it, cut to its width
        if let Some(c) = words {
            let lines = if k == 0 { LEADER_LINES } else { MEMBER_LINES };
            if scale < 1.0 {
                let [l, top, r, _] = lines[0];
                let s = fitted(m, &row.name, (r - l) as f32);
                let below = (ROW_STEP - ROW_GAP) * scale;
                if !s.is_empty() {
                    out.push(text(s, l as f32, y + top as f32 + half(below) - half(m.height(WORD_FONT)), c));
                }
                let at = [trace::AT[0], y + trace::AT[1]];
                out.extend(match &row.trace {
                    Some(trace) => trace.draws_as_high(now_ms, at, below),
                    None => HeartTrace::bind(row.state, now_ms).draws_as_high(now_ms, at, below),
                });
                continue;
            }
            for (said, [l, top, r, b]) in [(&row.name, lines[0]), (&row.kit, lines[1])] {
                let s = fitted(m, said, (r - l) as f32);
                if !s.is_empty() {
                    out.push(text(s, l as f32, y + top as f32 + half((b - top) as f32) - half(m.height(WORD_FONT)), c));
                }
            }
        }
        let at = [trace::AT[0], y + trace::AT[1]];
        out.extend(match &row.trace {
            Some(trace) => trace.draws(now_ms, at),
            None => HeartTrace::bind(row.state, now_ms).draws(now_ms, at),
        });
    }
    out
}

/// The page's draws in the panel's units
pub fn page_draws(f: &PageFacts, t: &Tables, m: &dyn Measure, now_ms: u32) -> Vec<Draw> {
    let [x, y, ..] = part_rect(Part::Page);
    shifted(page_in_page(f, t, m, now_ms), [x, y])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn tables() -> Tables {
        let mut t = Tables::default();
        t.colours.insert("RSC_ASGW_BLUE".into(), [230, 230, 230]);
        t.colours.insert("RSC_ASWG_RED".into(), [231, 231, 231]);
        t.colours.insert("RSC_ASGW_MODE_5".into(), [37, 102, 199]);
        t.colours.insert("RSC_ASGW_MODE_6".into(), [236, 3, 3]);
        for (k, v) in [("ASGW_TM_ROE_STATE_1", "ASSAULT"), ("ASGW_TM_ROE_STATE_3", "RECON"), ("ASGW_ROE_SPEED_2", "NORMAL"), ("ASGW_ROE_SPEED_3", "BLITZ"), ("ASGW_HOLD", "HOLD"), ("ASGW_TEAM_BLUE", "BLUE"), ("ASGW_TEAM_RED", "RED")] {
            t.strings.insert(k.into(), v.into());
        }
        t
    }

    /// Text 6 units a character and 10 tall; the art at its sizes
    struct Sizes(HashMap<String, [f32; 2]>);

    impl Measure for Sizes {
        fn width(&self, _: &str, text: &str) -> f32 {
            6.0 * text.chars().count() as f32
        }
        fn height(&self, _: &str) -> f32 {
            10.0
        }
        fn art_size(&self, name: &str) -> Option<[f32; 2]> {
            self.0.get(name).copied()
        }
    }

    fn sizes() -> Sizes {
        let mut s = HashMap::new();
        for c in ["blue", "red"] {
            s.insert(format!("{c}_roebox"), [63.0, 42.0]);
            s.insert(format!("{c}_hold"), [63.0, 42.0]);
            s.insert(format!("{c}_name"), [47.0, 11.0]);
        }
        Sizes(s)
    }

    fn row(name: &str, kit: &str, state: u8) -> MemberRow {
        MemberRow { name: name.into(), kit: kit.into(), state, ..MemberRow::default() }
    }

    fn facts(rows: Vec<MemberRow>) -> PageFacts {
        PageFacts { rows, ..PageFacts::default() }
    }

    fn bitmaps(d: &[Draw], name: &str) -> Vec<(u32, u32, f32, f32)> {
        d.iter().filter_map(|d| match d { Draw::Bitmap { name: n, frame, frames, x, y, .. } if n == name => Some((*frame, *frames, *x, *y)), _ => None }).collect()
    }

    fn texts(d: &[Draw]) -> Vec<(String, f32, f32, [u8; 3])> {
        d.iter().filter_map(|d| match d { Draw::Text { text, x, y, colour, .. } => Some((text.clone(), *x, *y, *colour)), _ => None }).collect()
    }

    fn index(d: &[Draw], name: &str) -> usize {
        d.iter().position(|d| matches!(d, Draw::Bitmap { name: n, .. } if n == name)).unwrap_or_else(|| panic!("no {name}"))
    }

    #[test]
    fn a_name_shows_from_after_its_first_space_or_its_star() {
        assert_eq!(shown_name("Santiago Arnavisca"), "Arnavisca");
        assert_eq!(shown_name("Jean Paul Bogart"), "Paul Bogart");
        assert_eq!(shown_name("*Ding Chavez"), "Ding Chavez");
        assert_eq!(shown_name("Chavez"), "Chavez");
    }

    #[test]
    fn the_leader_has_the_framed_portrait_and_the_others_their_small_faces() {
        let mut leader = row("Arnavisca", "", 0);
        leader.leader_face = Some("arnavisl".into());
        leader.small_face = Some("arnavisf".into());
        let mut second = row("Bogart", "", 0);
        second.small_face = Some("bogartf".into());
        second.leader_face = Some("bogartl".into());
        let third = row("Price", "", 0);
        let d = page_in_page(&facts(vec![leader, second, third]), &tables(), &sizes(), 0);
        assert_eq!(bitmaps(&d, "blue_leaderhead"), vec![(0, 2, 0.0, 0.0)]);
        assert_eq!(bitmaps(&d, "arnavisl"), vec![(0, 1, 1.0, 1.0)]);
        assert_eq!(bitmaps(&d, "bogartf"), vec![(0, 3, 55.0, 24.0)]);
        // The leader's small face and the others' portraits are not shown; nothing for no face
        assert!(bitmaps(&d, "arnavisf").is_empty() && bitmaps(&d, "bogartl").is_empty());
        assert!(!d.iter().any(|x| matches!(x, Draw::Bitmap { name, .. } if name.eq_ignore_ascii_case("noface"))));
        // The face cell over the leader's row art; the plate under both
        assert!(index(&d, "blue_leader") < index(&d, "blue_leaderhead") && index(&d, "blue_leaderhead") < index(&d, "arnavisl"));
        assert!(index(&d, "blue_name") < index(&d, "blue_leader"));
    }

    #[test]
    fn names_and_kits_start_at_their_boxes_and_lose_letters_from_the_end_to_fit() {
        let f = facts(vec![row("Arnavisca", "Grey Medium-UMP 45SD", 0), row("Bogart", "Grey Medium-UMP 45SD", 0), row("Loiselle", "", 0)]);
        let d = page_in_page(&f, &tables(), &sizes(), 0);
        let t: Vec<_> = texts(&d).into_iter().filter(|(w, _, y, _)| *y < 90.0 && w != "BLUE").collect();
        let white = [230, 230, 230];
        // The leader's lines from 61, 78 wide: 13 letters of 6; the others' from 80, 60 wide: 10
        assert_eq!(t[0], ("Arnavisca".into(), 61.0, 0.0, white));
        assert_eq!(t[1], ("Grey Medium-U".into(), 61.0, 10.0, white));
        assert_eq!((t[2].0.as_str(), t[2].1, t[2].2), ("Bogart", 80.0, 23.0));
        assert_eq!((t[3].0.as_str(), t[3].1, t[3].2), ("Grey Mediu", 80.0, 33.0));
        // No kit: no second line
        assert_eq!((t[4].0.as_str(), t[4].1, t[4].2), ("Loiselle", 80.0, 46.0));
        assert_eq!(t.len(), 5);
        // The red team's colour is spelled the table's way
        let red = PageFacts { team: 1, ..facts(vec![row("A", "", 0)]) };
        assert_eq!(texts(&page_in_page(&red, &tables(), &sizes(), 0))[0].3, [231, 231, 231]);
    }

    #[test]
    fn the_rules_cells_show_their_lit_frames_and_centred_words_in_the_mode_colour() {
        let mut f = facts(vec![row("A", "", 0)]);
        f.roe = RoeMode::Recon;
        f.speed = RoeSpeed::Blitz;
        let d = page_in_page(&f, &tables(), &sizes(), 0);
        assert_eq!(bitmaps(&d, "blue_roebox"), vec![(1, 2, 0.0, 93.0), (1, 2, 65.0, 93.0)]);
        assert_eq!(bitmaps(&d, "blue_hold"), vec![(0, 2, 130.0, 93.0)]);
        let words: Vec<_> = texts(&d).into_iter().filter(|(_, _, y, _)| *y >= 93.0).collect();
        // Across: (63 - width) / 2; down: (42 / 2 - 10) / 2 = 5
        let mode = [37, 102, 199];
        assert_eq!(words, vec![("RECON".into(), 16.0, 98.0, mode), ("BLITZ".into(), 65.0 + 16.0, 98.0, mode), ("HOLD".into(), 130.0 + 19.0, 98.0, [230, 230, 230])]);
        // Holding lights the hold cell
        f.holding = true;
        assert_eq!(bitmaps(&page_in_page(&f, &tables(), &sizes(), 0), "blue_hold"), vec![(1, 2, 130.0, 93.0)]);
        // The red team's mode colour is the next key
        let red = PageFacts { team: 1, ..f };
        assert!(texts(&page_in_page(&red, &tables(), &sizes(), 0)).iter().any(|(w, _, _, c)| w == "RECON" && *c == [236, 3, 3]));
        // In the panel the page is at its place
        assert_eq!(bitmaps(&page_draws(&red, &tables(), &sizes(), 0), "red_hold"), vec![(1, 2, 450.0, 97.0)]);
    }

    #[test]
    fn the_team_name_is_centred_on_its_plate() {
        let d = page_in_page(&facts(vec![row("A", "", 0)]), &tables(), &sizes(), 0);
        assert_eq!(bitmaps(&d, "blue_name"), vec![(0, 1, 5.0, 47.0)]);
        // (47 - 24) / 2 = 11 across, (11 - 10) / 2 = 0 down
        assert!(texts(&d).contains(&("BLUE".into(), 16.0, 47.0, [230, 230, 230])), "{:?}", texts(&d));
    }

    #[test]
    fn each_row_has_its_heart_trace_box_and_no_heartbeat_art() {
        let mut second = row("B", "", 1);
        let art = [vec![Some((0, 0)); 30], vec![Some((3, 3)); 19], vec![], vec![]];
        let mut tr = HeartTrace::bind(1, 0);
        tr.update(1000, 1, &art);
        second.trace = Some(tr.clone());
        let d = page_in_page(&facts(vec![row("A", "", 0), second]), &tables(), &sizes(), 1000);
        let fills: Vec<_> = d.iter().filter_map(|x| match x { Draw::Fill { rect, colour } => Some((*rect, *colour)), _ => None }).collect();
        // The first row's empty box, then the second's with its trace, 23 lower
        assert_eq!(fills[0], ([141.0, 0.0, 55.0, 21.0], trace::border_colour(0)));
        assert_eq!(fills[2], ([141.0, 23.0, 55.0, 21.0], trace::border_colour(1)));
        assert_eq!(&fills[2..], &trace::HeartTrace::draws(&tr, 1000, [141.0, 23.0]).iter().filter_map(|x| match x { Draw::Fill { rect, colour } => Some((*rect, *colour)), _ => None }).collect::<Vec<_>>()[..]);
        assert!(!d.iter().any(|x| matches!(x, Draw::Bitmap { name, .. } if name == "heartbeat" || name.starts_with("trace"))));
    }

    #[test]
    fn an_untraced_element_draws_nothing() {
        // No colour keys and no strings: no words; the art stays
        let bare = Tables::default();
        let mut f = facts(vec![row("Chavez", "Kit", 0)]);
        let d = page_in_page(&f, &bare, &sizes(), 0);
        assert!(texts(&d).is_empty(), "{d:?}");
        assert_eq!(bitmaps(&d, "blue_leader").len(), 1);
        // Without the art's size the cells' words are left out, not guessed
        let d = page_in_page(&f, &tables(), &Sizes(HashMap::new()), 0);
        assert!(texts(&d).iter().all(|(_, _, y, _)| *y < 47.0), "{:?}", texts(&d));
        // A page for no one is not drawn
        assert!(page_in_page(&PageFacts::default(), &tables(), &sizes(), 0).is_empty());
        // The maps mode shows no page
        f.mode = PageMode::Maps;
        assert!(page_in_page(&f, &tables(), &sizes(), 0).is_empty());
    }
    #[test]
    fn the_hud_member_page_lists_six() {
        let names = ["Arnavisca", "Bogart", "Price", "Loiselle", "Chavez", "Walther"];
        let rows: Vec<MemberRow> = names.iter().map(|n| row(n, "Kit", 0)).collect();
        let shown = |size: usize| -> Vec<(String, f32)> {
            let f = PageFacts { size, ..facts(rows.clone()) };
            texts(&page_in_page(&f, &tables(), &sizes(), 0)).into_iter().filter(|(w, ..)| names.contains(&w.as_str())).map(|(w, _, y, _)| (w, y)).collect()
        };
        // At six: every name, top to bottom, above the rules row
        let six = shown(6);
        assert_eq!(six.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>(), names);
        assert!(six.windows(2).all(|p| p[1].1 > p[0].1) && six.iter().all(|(_, y)| *y + 10.0 <= RULES_AT[1]), "{six:?}");
        // At the game's four: the four rows it has, as today
        let four = shown(ROWS);
        assert_eq!(four.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>(), names[..4]);
        assert_eq!(PageFacts::default().size, ROWS);
        let d = page_in_page(&PageFacts { size: 6, ..facts(rows.clone()) }, &tables(), &sizes(), 0);
        // The heart traces' boxes: one under the other, the last above the rules row
        let boxes: Vec<[f32; 4]> = d.iter().filter_map(|x| match x { Draw::Fill { rect, .. } if rect[0] == trace::AT[0] && rect[2] == trace::SIZE[0] => Some(*rect), _ => None }).collect();
        assert_eq!(boxes.len(), 6);
        assert!(boxes.windows(2).all(|b| b[0][1] + b[0][3] <= b[1][1]) && boxes[5][1] + boxes[5][3] <= RULES_AT[1], "{boxes:?}");
        assert_eq!(d.iter().filter(|x| matches!(x, Draw::Bitmap { name, .. } if name == "blue_teammem")).count(), 5);
    }

}

#[cfg(test)]
mod key_tests {
    use super::*;

    #[test]
    fn the_orders_key_opens_nothing_in_a_replay_or_under_the_modern_hud() {
        assert!(BarPage::Orders.allowed(true, false));
        assert!(!BarPage::Orders.allowed(true, true), "a replay");
        assert!(!BarPage::Orders.allowed(false, false), "the modern HUD");
        assert!(BarPage::Maps.allowed(false, true));
    }
}
