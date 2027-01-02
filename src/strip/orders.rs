//! The orders page of the strip: the go codes, the team's mode and speed and the actions, as
//! buttons in place of the maps, the inventory window and the members. Places are the panel's own
//! units.

use crate::binds::Input;
use crate::console::{ClientCommand, Target};
use crate::plan::steps::{RoeMode, RoeSpeed};
use crate::shell::tables::Tables;
use crate::shell::Draw;
use crate::sim::squad::Command;

use super::layout::Piece;
use super::{frame_at, Measure, WORD_FONT};

/// How many buttons the page has: HOLD, SNIPER, the four go codes, four modes, three speeds and
/// twelve actions, in that order
pub const COUNT: usize = 25;

/// What the page shows
#[derive(Clone, Debug, PartialEq)]
pub struct OrdersFacts {
    /// The view's team (blue 0, red 1, green 2, gold 3)
    pub team: usize,
    pub mode: RoeMode,
    pub speed: RoeSpeed,
    /// Whether the mission has an object of each type, 1 to 7
    pub objects: [bool; 7],
    /// The button under the pointer, or under the pad's focus
    pub hover: Option<usize>,
    /// The button held down
    pub down: Option<usize>,
}

/// The buttons by column, the columns' left edges and widths, and the rows
const COLUMNS: [(usize, usize); 5] = [(0, 6), (6, 10), (10, 13), (13, 19), (19, 25)];
const COLUMN_X: [f32; 5] = [5.0, 83.0, 160.0, 238.0, 376.0];
const COLUMN_W: [f32; 5] = [76.0, 76.0, 76.0, 137.0, 137.0];
const ROW_Y: f32 = 17.0;
const ROW_STEP: f32 = 16.0;
const BUTTON_H: f32 = 15.0;

/// The first of the four modes, three speeds, six actions and six object buttons
const MODES: usize = 6;
const SPEEDS: usize = 10;
const ACTIONS: usize = 13;
const OBJECTS: usize = 19;

/// The modes and speeds in their buttons' order
const MODE_OF: [RoeMode; 4] = [RoeMode::Engage, RoeMode::SilentEngage, RoeMode::Recon, RoeMode::Escort];
const SPEED_OF: [RoeSpeed; 3] = [RoeSpeed::Blitz, RoeSpeed::Normal, RoeSpeed::Cautious];

/// A button's column and row
fn place(button: usize) -> (usize, usize) {
    let column = COLUMNS.iter().position(|&(from, to)| (from..to).contains(&button)).unwrap_or(0);
    (column, button - COLUMNS[column].0)
}

/// A button's place and size
pub fn rect(button: usize) -> [f32; 4] {
    let (column, row) = place(button);
    [COLUMN_X[column], ROW_Y + row as f32 * ROW_STEP, COLUMN_W[column], BUTTON_H]
}

/// Whether the button is there: an object's only when the mission has an object of its type (the
/// sixth also for the seventh type)
pub fn shown(button: usize, objects: &[bool; 7]) -> bool {
    match button.checked_sub(OBJECTS) {
        None => true,
        Some(5) => objects[5] || objects[6],
        Some(k) => k < 5 && objects[k],
    }
}

/// The shown button at this point
pub fn hit(point: [f32; 2], objects: &[bool; 7]) -> Option<usize> {
    (0..COUNT).find(|&b| {
        let [x, y, w, h] = rect(b);
        shown(b, objects) && point[0] >= x && point[0] < x + w && point[1] >= y && point[1] < y + h
    })
}

/// The order a button gives
pub fn command(button: usize, objects: &[bool; 7]) -> Command {
    match button {
        0 => Command::TeamHoldControl,
        1 => Command::TeamSniperControl,
        2..MODES => Command::GoCode((button - 2) as u8),
        MODES..SPEEDS => Command::TeamSetMode(MODE_OF[button - MODES]),
        SPEEDS..ACTIONS => Command::TeamSetSpeed(SPEED_OF[button - SPEEDS]),
        13 => Command::TeamFlash,
        14 => Command::TeamFrag,
        15 => Command::TeamBreach,
        16 => Command::TeamSnipe,
        17 => Command::TeamCover,
        18 => Command::TeamDefend,
        24 if !objects[5] => Command::TeamObject(7),
        _ => Command::TeamObject((button + 1 - OBJECTS) as u8),
    }
}

/// Whether the button is one of the first six actions, which say when they cannot be done
pub fn says_unable(button: usize) -> bool {
    (ACTIONS..OBJECTS).contains(&button)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Left,
    Right,
}

/// The button the pad goes to: up and down along its column, left and right to the next column
/// with a button shown, on the same row or the nearest. From none, the first.
pub fn step(from: Option<usize>, way: Way, objects: &[bool; 7]) -> usize {
    let Some(from) = from else { return 0 };
    let (column, row) = place(from);
    let rows = |c: usize| (COLUMNS[c].0..COLUMNS[c].1).filter(|&b| shown(b, objects)).map(|b| (place(b).1, b)).collect::<Vec<_>>();
    match way {
        Way::Up => rows(column).iter().rev().find(|r| r.0 < row).map_or(from, |r| r.1),
        Way::Down => rows(column).iter().find(|r| r.0 > row).map_or(from, |r| r.1),
        Way::Left | Way::Right => {
            let next: Vec<usize> = if way == Way::Left { (0..column).rev().collect() } else { (column + 1..COLUMNS.len()).collect() };
            next.into_iter().find_map(|c| rows(c).into_iter().min_by_key(|r| r.0.abs_diff(row))).map_or(from, |r| r.1)
        }
    }
}

/// What the pointer or the pad did
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Press,
    Release,
    Nav(Way),
    /// The pad's confirm went down on the button the pad is on
    Confirm,
    Leave,
}

/// The page's own input, between the keys that bring it and the frame that works it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OrdersInput {
    /// The page is up and takes the pointer and the pad
    pub active: bool,
    pub events: Vec<Event>,
}

impl OrdersInput {
    /// Whether the page takes this input, which then goes no further
    pub fn take(&mut self, input: Input, down: bool, bound: Option<Target>) -> bool {
        if !self.active {
            return false;
        }
        let way = match input {
            Input::PadDUp | Input::PadLUp => Some(Way::Up),
            Input::PadDDown | Input::PadLDown => Some(Way::Down),
            Input::PadDLeft | Input::PadLLeft => Some(Way::Left),
            Input::PadDRight | Input::PadLRight => Some(Way::Right),
            _ => None,
        };
        let event = match input {
            Input::Mouse1 => Some(if down { Event::Press } else { Event::Release }),
            Input::PadA => Some(if down { Event::Confirm } else { Event::Release }),
            Input::PadB => down.then_some(Event::Leave),
            _ => way.filter(|_| down).map(Event::Nav),
        };
        if let Some(event) = event {
            self.events.push(event);
            return true;
        }
        // The pad's own of the page go no further either way; any other key's release passes
        way.is_some() || input == Input::PadB || (down && mans_own(bound))
    }
}

/// Whether a key bound to this moves or works the man himself, rather than the HUD
fn mans_own(bound: Option<Target>) -> bool {
    use ClientCommand as C;
    match bound {
        Some(Target::Hold(_)) => true,
        Some(Target::Client(c)) => matches!(c, C::ToggleCrouch | C::Use | C::Reload | C::Gun | C::Grenade | C::FireMode | C::Item | C::Night | C::Zoom | C::ZoomIn | C::ZoomOut | C::Detonate | C::LockDoor | C::Puck),
        _ => false,
    }
}

/// The page as it stands in a game: its input, the pointer and the buttons, where the system's
/// pointer was last seen, and the order a button last gave that says when it cannot be done
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OrdersPage {
    pub input: OrdersInput,
    pub pointing: Pointing,
    pub pointer: Option<(f64, f64)>,
    /// Where the pointer's arrow is drawn, in framebuffer pixels
    pub arrow: Option<[f32; 2]>,
    pub given: Option<Command>,
}

/// The pointer and the buttons
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointing {
    pub hover: Option<usize>,
    pub down: Option<usize>,
}

impl Pointing {
    /// The pointer moved to this point of the panel
    pub fn move_to(&mut self, point: [f32; 2], objects: &[bool; 7]) {
        self.hover = hit(point, objects);
    }

    /// The pad moved
    pub fn nav(&mut self, way: Way, objects: &[bool; 7]) {
        self.hover = Some(step(self.hover, way, objects));
    }

    /// A press on what is under the pointer; true when a button went down
    pub fn press(&mut self) -> bool {
        self.down = self.hover;
        self.down.is_some()
    }

    /// The page is left: a press still held is for nothing
    pub fn leave(&mut self) {
        self.down = None;
    }

    /// The press let go: the button that fires, if the pointer is still inside it
    pub fn release(&mut self) -> Option<usize> {
        self.down.take().filter(|&b| self.hover == Some(b))
    }
}

/// The point of the panel under a point of the framebuffer: by the pieces of a strip drawn over
/// the view, else by the panel's scale and top left. None outside every piece.
pub fn panel_point(at: [f32; 2], pieces: &[Piece], scale: f32, offset: [f32; 2], panel_height: f32) -> Option<[f32; 2]> {
    if pieces.is_empty() {
        return Some([(at[0] - offset[0]) / scale, (at[1] - offset[1]) / scale]);
    }
    pieces.iter().find_map(|p| {
        let [x, y, w, h] = p.to.map(|v| v as f32);
        let unit = h / panel_height;
        (at[0] >= x && at[0] < x + w && at[1] >= y && at[1] < y + h).then(|| [p.from as f32 + (at[0] - x) / unit, (at[1] - y) / unit])
    })
}

/// The team's colour key and its button art's letter, by team number
const TEAM_COLOUR: [&str; 4] = ["RSC_ACT_BLUE", "RSC_ACT_RED", "RSC_ACT_GREEN", "RSC_ACT_GOLD"];
const TEAM_LETTER: [char; 4] = ['b', 'r', 'g', 'd'];
/// Every button's picture and the team's title and foot pictures have four frames
const FRAMES: u32 = 4;
/// The titles' pictures, one over each column but the last, which the fourth spans; the feet
const TITLE_Y: f32 = 4.0;
const TITLE_BOXES: [[f32; 2]; 4] = [[76.0, 13.0], [76.0, 13.0], [76.0, 13.0], [275.0, 13.0]];
const TITLE_KEYS: [&str; 4] = ["AW_ORDERS_2", "AW_ORDERS_3", "AW_ORDERS_4", "AW_ORDERS_5"];
const FOOT_Y: [f32; 4] = [114.0, 81.0, 81.0, 114.0];
/// TEAM ORDERS: centred about this x, its middle at this y; a text as wide as the box or wider
/// starts at the second column
const TEAM_ORDERS_FONT: &str = "IMPACT14_A";
const TEAM_ORDERS_AT: [f32; 2] = [159.0, 104.0];
const TEAM_ORDERS_WIDE: f32 = 153.0;

fn key_of(button: usize) -> String {
    match place(button) {
        (0, row @ 0..2) => format!("AW_GLOBAL_{}", row + 1),
        (0, row) => format!("AW_GOCODES_{}", row - 1),
        (1, row) => format!("AW_MODE_{}", row + 1),
        (2, row) => format!("AW_SPEED_{}", row + 1),
        (column, row) => format!("AW_ACTION_{}", row + 1 + 6 * (column - 3)),
    }
}

fn art_of(button: usize, team: usize) -> String {
    match place(button).0 {
        0 => "act_gocode_btn".to_string(),
        1 | 2 => format!("act_orders_{}", TEAM_LETTER[team]),
        _ => format!("act_actions_{}", TEAM_LETTER[team]),
    }
}

/// Words with their top left so that they stand in the middle of a box
fn words(font: &str, text: String, x: f32, y: f32, colour: [u8; 3]) -> Draw {
    Draw::Text { font: font.to_string(), gap: None, text, x, y, colour }
}

/// Half of what is left, in whole units
fn half(left: f32) -> f32 {
    (left / 2.0).trunc()
}

/// The page's draws in the panel's units
pub fn orders_draws(f: &OrdersFacts, t: &Tables, m: &dyn Measure) -> Vec<Draw> {
    let team = f.team.min(3);
    let team_colour = t.colour(Some(TEAM_COLOUR[team]));
    let text_colour = |key: &str| t.colour(Some(key));
    let mut out = Vec::new();
    // Titles and feet: the go codes' have one picture, the others one for each team
    for (k, name) in ["gocode", "orders", "orders", "actions"].into_iter().enumerate() {
        let (frames, frame) = if k == 0 { (1, 0) } else { (FRAMES, team as u32) };
        out.push(frame_at(&format!("act_{name}_title"), frames, frame, COLUMN_X[k], TITLE_Y));
        out.push(frame_at(&format!("act_{name}_base"), frames, frame, COLUMN_X[k], FOOT_Y[k]));
    }
    for (k, key) in TITLE_KEYS.into_iter().enumerate() {
        let text = t.text(key);
        let [w, h] = TITLE_BOXES[k];
        let (x, y) = (COLUMN_X[k] + half(w - m.width(WORD_FONT, &text)), TITLE_Y + half(h - m.height(WORD_FONT)));
        out.push(words(WORD_FONT, text, x, y, if k == 0 { text_colour("RSC_ACT_ORDERS_TEXT") } else { team_colour }));
    }
    let text = t.text("AW_TEAM_ORDERS");
    let width = m.width(TEAM_ORDERS_FONT, &text);
    let x = if width < TEAM_ORDERS_WIDE { TEAM_ORDERS_AT[0] - half(width) } else { COLUMN_X[1] };
    out.push(words(TEAM_ORDERS_FONT, text, x, TEAM_ORDERS_AT[1] - half(m.height(TEAM_ORDERS_FONT)), team_colour));
    for button in (0..COUNT).filter(|&b| shown(b, &f.objects)) {
        // The go codes are push buttons, the rest toggles; the team's mode and speed stand latched
        let toggle = button >= MODES;
        let latched = (MODES..SPEEDS).contains(&button) && MODE_OF[button - MODES] == f.mode || (SPEEDS..ACTIONS).contains(&button) && SPEED_OF[button - SPEEDS] == f.speed;
        let hover = f.hover == Some(button);
        let held = hover && f.down == Some(button);
        let frame = match (held, hover && !toggle) {
            (true, _) => 1,
            (false, true) => 2,
            _ => latched as u32,
        };
        let colour = match (held || latched && !hover, hover) {
            (true, _) => "RSC_ACT_ORDERS_TEXT_PRESSED",
            (false, true) => "RSC_ACT_ORDERS_TEXT_HIGHLIGHTED",
            _ => "RSC_ACT_ORDERS_TEXT",
        };
        let [x, y, w, h] = rect(button);
        out.push(frame_at(&art_of(button, team), FRAMES, frame, x, y));
        let text = t.text(&key_of(button));
        let inset = half(w - 2.0 - m.width(WORD_FONT, &text)).max(0.0) + 1.0;
        out.push(words(WORD_FONT, text, x + inset, y + half(h - m.height(WORD_FONT)), text_colour(colour)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binds::Action;
    use crate::strip::fakes::Fixed;

    const NONE: [bool; 7] = [false; 7];
    const ALL: [bool; 7] = [true; 7];

    #[test]
    fn a_press_still_held_when_the_page_is_left_gives_no_order() {
        let mut on = Pointing { hover: Some(3), down: None };
        assert!(on.press());
        on.leave();
        assert_eq!(on.release(), None);
    }

    fn tables() -> Tables {
        let mut t = Tables::default();
        for (key, rgb) in [("RSC_ACT_ORDERS_TEXT", [1, 1, 1]), ("RSC_ACT_ORDERS_TEXT_PRESSED", [2, 2, 2]), ("RSC_ACT_ORDERS_TEXT_HIGHLIGHTED", [3, 3, 3]), ("RSC_ACT_BLUE", [0, 0, 9]), ("RSC_ACT_RED", [9, 0, 0])] {
            t.colours.insert(key.into(), rgb);
        }
        for (key, text) in [("AW_ORDERS_2", "GO-CODES"), ("AW_ORDERS_3", "MODE"), ("AW_ORDERS_4", "SPEED"), ("AW_ORDERS_5", "ACTIONS"), ("AW_TEAM_ORDERS", "TEAM ORDERS"), ("AW_GLOBAL_1", "HOLD"), ("AW_GLOBAL_2", "SNIPER"), ("AW_MODE_1", "ASSAULT"), ("AW_MODE_2", "INFILTRATE"), ("AW_SPEED_1", "BLITZ"), ("AW_SPEED_3", "CAUTIOUS"), ("AW_ACTION_1", "FLASHBANG ROOM"), ("AW_ACTION_12", "DISARM BOMB")] {
            t.strings.insert(key.into(), text.into());
        }
        t
    }

    fn facts() -> OrdersFacts {
        OrdersFacts { team: 1, mode: RoeMode::Engage, speed: RoeSpeed::Cautious, objects: ALL, hover: None, down: None }
    }

    fn frame_of(draws: &[Draw], at: [f32; 2]) -> (String, u32, u32) {
        draws.iter().find_map(|d| match d {
            Draw::Bitmap { name, frame, frames, x, y, .. } if [*x, *y] == at => Some((name.clone(), *frame, *frames)),
            _ => None,
        }).unwrap_or_else(|| panic!("no art at {at:?}"))
    }

    fn word(draws: &[Draw], what: &str) -> (String, f32, f32, [u8; 3]) {
        draws.iter().find_map(|d| match d {
            Draw::Text { font, text, x, y, colour, .. } if text == what => Some((font.clone(), *x, *y, *colour)),
            _ => None,
        }).unwrap_or_else(|| panic!("no words {what:?}"))
    }

    #[test]
    fn the_buttons_stand_in_five_columns_sixteen_apart() {
        assert_eq!(rect(0), [5.0, 17.0, 76.0, 15.0]);
        assert_eq!(rect(5), [5.0, 97.0, 76.0, 15.0], "DELTA");
        assert_eq!(rect(6), [83.0, 17.0, 76.0, 15.0], "ASSAULT");
        assert_eq!(rect(10), [160.0, 17.0, 76.0, 15.0], "BLITZ");
        assert_eq!(rect(13), [238.0, 17.0, 137.0, 15.0], "action 1");
        assert_eq!(rect(19), [376.0, 17.0, 137.0, 15.0], "action 7");
        assert_eq!(rect(24), [376.0, 97.0, 137.0, 15.0]);
    }

    #[test]
    fn each_button_gives_the_order_its_key_gives() {
        let want = [
            Command::TeamHoldControl, Command::TeamSniperControl, Command::GoCode(0), Command::GoCode(1), Command::GoCode(2), Command::GoCode(3),
            Command::TeamSetMode(RoeMode::Engage), Command::TeamSetMode(RoeMode::SilentEngage), Command::TeamSetMode(RoeMode::Recon), Command::TeamSetMode(RoeMode::Escort),
            Command::TeamSetSpeed(RoeSpeed::Blitz), Command::TeamSetSpeed(RoeSpeed::Normal), Command::TeamSetSpeed(RoeSpeed::Cautious),
            Command::TeamFlash, Command::TeamFrag, Command::TeamBreach, Command::TeamSnipe, Command::TeamCover, Command::TeamDefend,
            Command::TeamObject(1), Command::TeamObject(2), Command::TeamObject(3), Command::TeamObject(4), Command::TeamObject(5), Command::TeamObject(6),
        ];
        assert_eq!((0..COUNT).map(|b| command(b, &ALL)).collect::<Vec<_>>(), want);
        assert_eq!((0..COUNT).filter(|&b| says_unable(b)).collect::<Vec<_>>(), (13..19).collect::<Vec<_>>());
    }

    #[test]
    fn the_object_buttons_show_by_the_missions_objects_and_the_twelfth_is_bomb_else_gun() {
        let visible = |objects: [bool; 7]| (19..COUNT).filter(|&b| shown(b, &objects)).collect::<Vec<_>>();
        assert_eq!(visible(NONE), Vec::<usize>::new());
        assert_eq!(visible([false, true, false, false, false, false, false]), vec![20]);
        assert_eq!(visible([false, false, false, false, false, true, false]), vec![24]);
        assert_eq!(visible([false, false, false, false, false, false, true]), vec![24]);
        assert_eq!(command(24, &[false, false, false, false, false, false, true]), Command::TeamObject(7));
        assert_eq!(command(24, &[false, false, false, false, false, true, true]), Command::TeamObject(6));
        assert!((0..19).all(|b| shown(b, &NONE)));
    }

    #[test]
    fn the_pointer_hits_shown_buttons_only() {
        assert_eq!(hit([6.0, 18.0], &NONE), Some(0));
        assert_eq!(hit([158.9, 31.9], &NONE), Some(6));
        assert_eq!(hit([159.5, 18.0], &NONE), None, "between the columns");
        assert_eq!(hit([400.0, 18.0], &NONE), None, "a hidden button");
        assert_eq!(hit([400.0, 18.0], &ALL), Some(19));
    }

    #[test]
    fn the_pad_reaches_every_button_shown_and_no_other() {
        for objects in [ALL, NONE, [false, true, false, false, true, false, false]] {
            let mut seen = vec![step(None, Way::Down, &objects)];
            let mut at = 0;
            while at < seen.len() {
                for way in [Way::Up, Way::Down, Way::Left, Way::Right] {
                    let next = step(Some(seen[at]), way, &objects);
                    if !seen.contains(&next) {
                        seen.push(next);
                    }
                }
                at += 1;
            }
            seen.sort_unstable();
            assert_eq!(seen, (0..COUNT).filter(|&b| shown(b, &objects)).collect::<Vec<_>>());
        }
        assert_eq!(step(None, Way::Right, &ALL), 0, "the first press lands on the first button");
        assert_eq!(step(Some(5), Way::Right, &ALL), 9, "the same row");
        assert_eq!(step(Some(9), Way::Right, &ALL), 12, "a shorter column: its last row");
        assert_eq!(step(Some(0), Way::Up, &ALL), 0, "no wrap");
    }

    #[test]
    fn a_button_fires_on_release_inside_after_a_press_inside() {
        let mut p = Pointing::default();
        p.move_to([6.0, 18.0], &NONE);
        assert!(p.press());
        assert_eq!(p.release(), Some(0));
        assert!(p.press());
        p.move_to([6.0, 40.0], &NONE);
        assert_eq!(p.release(), None, "let go on another button");
        p.move_to([500.0, 3.0], &NONE);
        assert!(!p.press(), "nothing there");
        p.nav(Way::Down, &NONE);
        assert_eq!(p.hover, Some(0), "the pad takes over from a pointer on nothing");
    }

    #[test]
    fn the_point_of_the_panel_under_the_pointer() {
        assert_eq!(panel_point([100.0, 900.0], &[], 2.0, [20.0, 836.0], 122.0), Some([40.0, 32.0]));
        let pieces = [Piece { from: 0, width: 160, to: [0, 836, 320, 244] }, Piece { from: 160, width: 358, to: [500, 836, 716, 244] }];
        assert_eq!(panel_point([510.0, 856.0], &pieces, 1.0, [0.0, 0.0], 122.0), Some([165.0, 10.0]));
        assert_eq!(panel_point([400.0, 856.0], &pieces, 1.0, [0.0, 0.0], 122.0), None, "between the pieces");
    }

    #[test]
    fn the_page_takes_the_pointer_the_pad_and_the_mans_own_keys() {
        let attack = Some(Target::Hold(Action::Attack));
        let forward = Some(Target::Hold(Action::Forward));
        let reload = Some(Target::Client(ClientCommand::Reload));
        let order = Some(Target::Client(ClientCommand::Squad(Command::TeamRoe)));
        let mut off = OrdersInput::default();
        assert!(!off.take(Input::Mouse1, true, attack.clone()), "no page, nothing taken");
        let mut on = OrdersInput { active: true, events: Vec::new() };
        assert!(on.take(Input::Mouse1, true, attack.clone()));
        assert!(on.take(Input::Mouse1, false, attack.clone()));
        assert!(on.take(Input::W, true, forward.clone()), "no walking reaches the man");
        assert!(!on.take(Input::W, false, forward), "a release always passes");
        assert!(on.take(Input::R, true, reload));
        assert!(!on.take(Input::Z, true, order.clone()), "the HUD's own keys go on");
        assert!(!on.take(Input::U, true, Some(Target::ActionBar(crate::strip::page::BarPage::Orders))));
        assert!(on.take(Input::PadDUp, true, order), "the pad's d-pad is the page's");
        assert!(on.take(Input::PadLRight, true, Some(Target::Hold(Action::MoveRight))));
        assert!(on.take(Input::PadA, true, Some(Target::Client(ClientCommand::Use))));
        assert!(on.take(Input::PadA, false, Some(Target::Client(ClientCommand::Use))));
        assert!(on.take(Input::PadB, true, Some(Target::Client(ClientCommand::ToggleCrouch))));
        assert_eq!(on.events, vec![Event::Press, Event::Release, Event::Nav(Way::Up), Event::Nav(Way::Right), Event::Confirm, Event::Release, Event::Leave]);
    }

    #[test]
    fn the_page_is_drawn_from_the_teams_art_and_words() {
        let t = tables();
        let d = orders_draws(&facts(), &t, &Fixed(4.0, 9.0));
        assert_eq!(frame_of(&d, [5.0, 4.0]), ("act_gocode_title".to_string(), 0, 1));
        assert_eq!(frame_of(&d, [83.0, 4.0]), ("act_orders_title".to_string(), 1, 4), "the red team's");
        assert_eq!(frame_of(&d, [160.0, 4.0]), ("act_orders_title".to_string(), 1, 4));
        assert_eq!(frame_of(&d, [238.0, 4.0]), ("act_actions_title".to_string(), 1, 4));
        assert_eq!(frame_of(&d, [5.0, 114.0]), ("act_gocode_base".to_string(), 0, 1));
        assert_eq!(frame_of(&d, [83.0, 81.0]), ("act_orders_base".to_string(), 1, 4));
        assert_eq!(frame_of(&d, [160.0, 81.0]), ("act_orders_base".to_string(), 1, 4));
        assert_eq!(frame_of(&d, [238.0, 114.0]), ("act_actions_base".to_string(), 1, 4));
        assert_eq!(frame_of(&d, [5.0, 17.0]), ("act_gocode_btn".to_string(), 0, 4));
        assert_eq!(frame_of(&d, [83.0, 17.0]), ("act_orders_r".to_string(), 1, 4), "the team's mode stands pressed");
        assert_eq!(frame_of(&d, [83.0, 33.0]).1, 0);
        assert_eq!(frame_of(&d, [160.0, 49.0]), ("act_orders_r".to_string(), 1, 4), "CAUTIOUS");
        assert_eq!(frame_of(&d, [376.0, 97.0]), ("act_actions_r".to_string(), 0, 4));
        // "GO-CODES": 8 characters of 4 in a box 76 x 13 at (5, 4)
        assert_eq!(word(&d, "GO-CODES"), (WORD_FONT.to_string(), 27.0, 6.0, [1, 1, 1]));
        assert_eq!(word(&d, "ACTIONS"), (WORD_FONT.to_string(), 361.0, 6.0, [9, 0, 0]));
        // 11 characters: narrower than 153, about x 159
        assert_eq!(word(&d, "TEAM ORDERS"), ("IMPACT14_A".to_string(), 137.0, 100.0, [9, 0, 0]));
        // In a button 76 x 15: (74 - 16) / 2 + 1 = 30 along, (15 - 9) / 2 down
        assert_eq!(word(&d, "HOLD"), (WORD_FONT.to_string(), 5.0 + 30.0, 17.0 + 3.0, [1, 1, 1]));
        assert_eq!(word(&d, "ASSAULT").3, [2, 2, 2], "latched");
    }

    #[test]
    fn a_wide_team_orders_stands_from_the_mode_column() {
        let mut t = tables();
        t.strings.insert("AW_TEAM_ORDERS".into(), "A".repeat(40));
        let d = orders_draws(&facts(), &t, &Fixed(4.0, 9.0));
        assert_eq!(word(&d, &"A".repeat(40)).1, 83.0);
    }

    #[test]
    fn hover_and_a_held_button_show_by_the_buttons_kind() {
        let t = tables();
        let draws = |hover: Option<usize>, down: Option<usize>| orders_draws(&OrdersFacts { hover, down, ..facts() }, &t, &Fixed(4.0, 9.0));
        assert_eq!(frame_of(&draws(Some(0), None), [5.0, 17.0]).1, 2, "a push button under the pointer");
        assert_eq!(word(&draws(Some(0), None), "HOLD").3, [3, 3, 3]);
        assert_eq!(frame_of(&draws(Some(0), Some(0)), [5.0, 17.0]).1, 1, "held down");
        assert_eq!(word(&draws(Some(0), Some(0)), "HOLD").3, [2, 2, 2]);
        assert_eq!(frame_of(&draws(None, Some(0)), [5.0, 17.0]).1, 0, "the pointer gone off it");
        assert_eq!(frame_of(&draws(Some(13), None), [238.0, 17.0]).1, 0, "a toggle button has no picture of its own under the pointer");
        assert_eq!(word(&draws(Some(13), None), "FLASHBANG ROOM").3, [3, 3, 3]);
        assert_eq!(frame_of(&draws(Some(13), Some(13)), [238.0, 17.0]).1, 1);
        assert_eq!(frame_of(&draws(Some(6), None), [83.0, 17.0]).1, 1, "the latched mode stays lit under the pointer");
    }

    #[test]
    fn a_hidden_button_is_not_drawn() {
        let d = orders_draws(&OrdersFacts { objects: NONE, ..facts() }, &tables(), &Fixed(4.0, 9.0));
        assert!(!d.iter().any(|d| matches!(d, Draw::Bitmap { x, .. } if *x == 376.0)));
    }
}
