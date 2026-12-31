//! Where the focus is on the OPERATORS and GEAR screens, and how a direction moves it: zones and
//! edges as plain data (no window types), so every edge can be tested. One focus exists at a time;
//! the pages draw its ring.
//!
//! Operators: the sort control, the card grid, then the mission roster bar below it. Gear: the
//! loadout's slots, the picker's class tabs and its sort control, its tiles, the compare's two
//! buttons, then the bar. Order (5.4): slots, tabs, tiles, compare, bar.

use super::ops_layout::{PLACES, TEAMS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// What a button, a key or a stick does on these screens, whichever device it came from
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Move(Dir),
    /// A (Enter)
    Confirm,
    /// B (Esc)
    Back,
    /// X (R)
    X,
    /// Y (T)
    Y,
    /// LT / RT (Z / C): the previous and next filter, game type or operator
    LT,
    RT,
    /// LB / RB (Q / E): the previous and next tab
    LB,
    RB,
    /// R3 / L3 (F5 / F9): save a kit, load a kit
    R3,
    L3,
    /// Start (F)
    Start,
    /// Delete / Backspace: take the focused man off the roster
    Remove,
    /// The right stick (Page Up / Page Down): scroll, in stick units
    Scroll(f32),
    /// Back/View (G): build the squad automatically
    Auto,
    /// V: watch mode on or off
    Watch,
    /// "/": the Find box
    Find,
    /// F1: help
    Help,
    /// X held (Shift+R): give to all teams
    GiveAll,
    /// A held (M): the focused item's right-click menu
    Menu,
    /// O: the launcher's OPTIONS, back to the same page after
    Options,
    /// The right stick across (A / D): turn the shown uniform one step, -1 left, 1 right
    Turn(i32),
}

/// The cells of the roster strip at a team size: a team's places after the one before
pub fn cells(team_size: usize) -> usize {
    TEAMS * team_size.max(1)
}

/// The strip cell as (team, place)
pub fn cell_of(n: usize, team_size: usize) -> (usize, usize) {
    let size = team_size.max(1);
    (n / size, n % size)
}

/// The strip cell of a team and place
pub fn cell_at(team: usize, place: usize, team_size: usize) -> usize {
    team * team_size.max(1) + place
}

/// A step along the strip's cells: left or right, never past the ends
fn bar_step(cell: usize, d: Dir, team_size: usize) -> usize {
    match d {
        Dir::Left => cell.saturating_sub(1),
        Dir::Right => (cell + 1).min(cells(team_size) - 1),
        _ => cell,
    }
}

// ---------------------------------------------------------------------------- operators

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpsZone {
    Grid,
    Bar,
    /// The sort control above the cards
    Sort,
    /// COUNTRY's list and the FAVORITES chip, left of the sort
    Country,
    Favs,
}

/// The operators screen's focus
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpsFocus {
    pub zone: OpsZone,
    /// The card, as a place among the cards shown
    pub card: usize,
    /// The bar's cell
    pub cell: usize,
    /// The places a team has on the strip
    pub team_size: usize,
    /// The man the pad picked up in the bar (A), as a place in the plan's members: left / right move him in his team,
    /// up / down to the next team, A puts him down, B cancels
    pub carry: Option<usize>,
}

impl Default for OpsFocus {
    fn default() -> Self {
        OpsFocus { zone: OpsZone::Grid, card: 0, cell: 0, team_size: PLACES, carry: None }
    }
}

impl OpsFocus {
    /// Moves the focus: `cols` cards a row, `count` cards shown
    pub fn step(&mut self, d: Dir, cols: usize, count: usize) {
        let cols = cols.max(1);
        match self.zone {
            OpsZone::Grid => match d {
                Dir::Left => {
                    if self.card % cols > 0 {
                        self.card -= 1;
                    }
                }
                Dir::Right => {
                    if self.card % cols + 1 < cols && self.card + 1 < count {
                        self.card += 1;
                    }
                }
                Dir::Up => {
                    if self.card >= cols {
                        self.card -= cols;
                    } else {
                        // From the first row up to the sort control above the cards
                        self.zone = OpsZone::Sort;
                    }
                }
                Dir::Down => {
                    if self.card + cols < count {
                        self.card += cols;
                    } else {
                        // From the last row, or past it, into the bar under the column
                        self.zone = OpsZone::Bar;
                        self.cell = cell_at((self.card % cols) * TEAMS / cols, 0, self.team_size);
                    }
                }
            },
            OpsZone::Bar => match d {
                Dir::Up => {
                    self.zone = OpsZone::Grid;
                    self.card = self.card.min(count.saturating_sub(1));
                }
                Dir::Down => {}
                _ => self.cell = bar_step(self.cell, d, self.team_size),
            },
            // The filter row: COUNTRY, FAVORITES, Sort, left to right; down to the cards
            OpsZone::Sort | OpsZone::Country | OpsZone::Favs => match d {
                Dir::Down => {
                    self.zone = OpsZone::Grid;
                    self.card = self.card.min(count.saturating_sub(1));
                }
                Dir::Left => {
                    self.zone = match self.zone {
                        OpsZone::Sort => OpsZone::Favs,
                        _ => OpsZone::Country,
                    }
                }
                Dir::Right => {
                    self.zone = match self.zone {
                        OpsZone::Country => OpsZone::Favs,
                        _ => OpsZone::Sort,
                    }
                }
                Dir::Up => {}
            },
        }
    }

    /// Keeps the card inside the list after the list changed
    pub fn clamp(&mut self, count: usize) {
        self.card = self.card.min(count.saturating_sub(1));
    }
}

// ---------------------------------------------------------------------------- gear

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GearZone {
    Slots,
    Tabs,
    Tiles,
    Compare,
    Bar,
    /// The picker's sort control (the weapon slots only)
    Sort,
    /// AUTO KIT, over the loadout's first slot
    AutoKit,
    /// The ammunition segments of the weapon slot `slot`
    Ammo,
}

/// What the gear screen has now, which decides where the focus can go
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GearShape {
    /// The class tabs are shown (the weapon slots; not the items or the uniform)
    pub tabs: bool,
    pub tab_count: usize,
    pub tile_count: usize,
    /// The tiles across a row (`TILE_COLS` for the weapons and items, four for the uniforms)
    pub cols: usize,
    /// The controls of the filter row right of the tabs, the sort control last (the weapons have the sort alone)
    pub chips: usize,
    /// The compare's buttons: EQUIP and GIVE TO TEAM, and ALL TEAMS on the uniform's showcase
    pub buttons: usize,
    /// AUTO KIT is shown over the loadout (par+: auto_kit)
    pub auto_kit: bool,
    /// The kinds of ammunition the primary and the secondary he has take
    pub kinds: [usize; 2],
    /// Which of them he carries (the first for a kind the weapon does not take)
    pub kind_now: [usize; 2],
}

pub const SLOTS: usize = 5;
pub const TILE_COLS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GearFocus {
    pub zone: GearZone,
    pub slot: usize,
    pub tab: usize,
    pub tile: usize,
    /// 0 EQUIP, 1 GIVE TO TEAM, 2 ALL TEAMS (the uniform's showcase)
    pub button: usize,
    /// The control of the filter row lit while the zone is `Sort` (the last is the sort control)
    pub chip: usize,
    pub cell: usize,
    /// The ammunition segment lit while the zone is `Ammo`
    pub ammo: usize,
    /// The places a team has on the strip
    pub team_size: usize,
    /// Where UP from the bar goes back to
    back: GearZone,
}

impl Default for GearFocus {
    fn default() -> Self {
        GearFocus { zone: GearZone::Slots, slot: 0, tab: 0, tile: 0, button: 0, chip: 0, cell: 0, ammo: 0, team_size: PLACES, back: GearZone::Slots }
    }
}

impl GearFocus {
    pub fn step(&mut self, d: Dir, shape: GearShape) {
        match self.zone {
            GearZone::Slots => match d {
                Dir::Up if self.slot == 0 && shape.auto_kit => self.zone = GearZone::AutoKit,
                Dir::Up if self.slot > 0 => {
                    self.slot -= 1;
                    self.enter_ammo(shape);
                }
                Dir::Up => {}
                Dir::Down if self.enter_ammo(shape) => {}
                Dir::Down => {
                    if self.slot + 1 < SLOTS {
                        self.slot += 1;
                    } else {
                        self.enter_bar(GearZone::Slots);
                    }
                }
                Dir::Right => {
                    if shape.tabs && shape.tab_count > 0 {
                        self.zone = GearZone::Tabs;
                        self.tab = self.tab.min(shape.tab_count - 1);
                    } else if shape.tile_count > 0 {
                        self.zone = GearZone::Tiles;
                        self.tile = self.tile.min(shape.tile_count - 1);
                    }
                }
                Dir::Left => {}
            },
            GearZone::Tabs => match d {
                Dir::Left => {
                    if self.tab == 0 {
                        self.zone = GearZone::Slots;
                    } else {
                        self.tab -= 1;
                    }
                }
                Dir::Right => {
                    if self.tab + 1 < shape.tab_count {
                        self.tab += 1;
                    } else {
                        // Right of the last tab: the filter row's first control at the picker's right
                        self.zone = GearZone::Sort;
                        self.chip = 0;
                    }
                }
                Dir::Down => {
                    if shape.tile_count > 0 {
                        self.zone = GearZone::Tiles;
                        self.tile = self.tile.min(shape.tile_count - 1);
                    }
                }
                Dir::Up => {}
            },
            GearZone::Tiles => {
                let cols = shape.cols.max(1);
                let (col, count) = (self.tile % cols, shape.tile_count);
                match d {
                    Dir::Left => {
                        if col > 0 {
                            self.tile -= 1;
                        } else {
                            self.zone = GearZone::Slots;
                        }
                    }
                    Dir::Right => {
                        if col + 1 < cols && self.tile + 1 < count {
                            self.tile += 1;
                        } else {
                            self.zone = GearZone::Compare;
                        }
                    }
                    Dir::Up => {
                        if self.tile >= cols {
                            self.tile -= cols;
                        } else if shape.tabs && shape.tab_count > 0 {
                            self.zone = GearZone::Tabs;
                            self.tab = self.tab.min(shape.tab_count - 1);
                        } else if shape.chips > 0 {
                            // No tabs (an item slot): the filter row above the tiles
                            self.zone = GearZone::Sort;
                            self.chip = shape.chips - 1;
                        }
                    }
                    Dir::Down => {
                        if self.tile + cols < count {
                            self.tile += cols;
                        } else {
                            self.enter_bar(GearZone::Tiles);
                        }
                    }
                }
            }
            GearZone::Compare => match d {
                Dir::Left => {
                    if self.button == 0 {
                        self.zone = GearZone::Tiles;
                        self.tile = self.tile.min(shape.tile_count.saturating_sub(1));
                    } else {
                        self.button -= 1;
                    }
                }
                Dir::Right => self.button = (self.button + 1).min(shape.buttons.max(1) - 1),
                Dir::Down => self.enter_bar(GearZone::Compare),
                // Up from the compare: the filter row above the tiles, at its last control (the sort, or an item slot's
                // FAVORITES)
                Dir::Up if shape.chips > 0 => {
                    self.zone = GearZone::Sort;
                    self.chip = shape.chips - 1;
                }
                Dir::Up => {}
            },
            GearZone::Ammo => match d {
                Dir::Up => self.zone = GearZone::Slots,
                Dir::Down => {
                    self.zone = GearZone::Slots;
                    self.slot += 1;
                }
                Dir::Left => self.ammo = self.ammo.saturating_sub(1),
                Dir::Right if self.ammo + 1 < shape.kinds.get(self.slot).copied().unwrap_or(0) => self.ammo += 1,
                // Past the last: where right from the slot goes
                Dir::Right => {
                    self.zone = GearZone::Slots;
                    self.step(Dir::Right, shape);
                    if self.zone == GearZone::Slots {
                        self.zone = GearZone::Ammo;
                    }
                }
            },
            // AUTO KIT: down to the first slot, right to the picker as a slot goes
            GearZone::AutoKit => match d {
                Dir::Down => {
                    self.zone = GearZone::Slots;
                    self.slot = 0;
                }
                Dir::Right => {
                    self.zone = GearZone::Slots;
                    self.slot = 0;
                    self.step(Dir::Right, shape);
                    if self.zone == GearZone::Slots {
                        self.zone = GearZone::AutoKit;
                    }
                }
                _ => {}
            },
            GearZone::Bar => match d {
                Dir::Up => self.zone = self.back,
                Dir::Down => {}
                _ => self.cell = bar_step(self.cell, d, self.team_size),
            },
            // The filter row sits right of the tabs, above the tiles, the sort control last
            GearZone::Sort => match d {
                Dir::Left if self.chip > 0 => self.chip -= 1,
                Dir::Right if self.chip + 1 < shape.chips => self.chip += 1,
                Dir::Left | Dir::Up if shape.tab_count > 0 => {
                    self.zone = GearZone::Tabs;
                    self.tab = shape.tab_count - 1;
                }
                Dir::Down if shape.tile_count > 0 => {
                    self.zone = GearZone::Tiles;
                    self.tile = self.tile.min(shape.tile_count - 1);
                }
                _ => {}
            },
        }
    }

    /// The ring goes to the slot's ammunition, on his kind, when there is a choice
    fn enter_ammo(&mut self, shape: GearShape) -> bool {
        let there = shape.kinds.get(self.slot).is_some_and(|&n| n > 1);
        if there {
            self.zone = GearZone::Ammo;
            self.ammo = shape.kind_now[self.slot];
        }
        there
    }

    fn enter_bar(&mut self, from: GearZone) {
        self.back = from;
        self.zone = GearZone::Bar;
    }

    /// B on the tiles or the tabs: back to the slot (and out of the bar to where it came from)
    pub fn back(&mut self) {
        self.zone = match self.zone {
            GearZone::Bar => self.back,
            _ => GearZone::Slots,
        };
    }
}

/// The operative after (`delta` 1) or before (-1) `current` in the order the bar lists them,
/// wrapping round; `current` when there is no one else
pub fn step_member(order: &[usize], current: usize, delta: i32) -> usize {
    let Some(at) = order.iter().position(|m| *m == current) else { return order.first().copied().unwrap_or(current) };
    order[(at as i32 + delta).rem_euclid(order.len() as i32) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dir::*;

    fn ops(zone: OpsZone, card: usize, cell: usize) -> OpsFocus {
        OpsFocus { zone, card, cell, team_size: PLACES, carry: None }
    }

    #[test]
    fn the_card_grid_moves_by_one_and_by_a_row() {
        let mut f = ops(OpsZone::Grid, 8, 0);
        f.step(Right, 7, 30);
        assert_eq!(f.card, 9);
        f.step(Left, 7, 30);
        f.step(Left, 7, 30);
        assert_eq!(f.card, 7, "a row's first card holds, not wrapping to the row above");
        f.step(Left, 7, 30);
        assert_eq!(f.card, 7);
        f.step(Up, 7, 30);
        assert_eq!(f.card, 0);
        // Up from the first row is the sort control; down comes back to the card
        f.step(Up, 7, 30);
        assert_eq!((f.zone, f.card), (OpsZone::Sort, 0));
        f.step(Down, 7, 30);
        assert_eq!((f.zone, f.card), (OpsZone::Grid, 0));
        f.step(Down, 7, 30);
        assert_eq!(f.card, 7);
    }

    #[test]
    fn a_row_ends_at_its_last_card() {
        let mut f = ops(OpsZone::Grid, 6, 0);
        f.step(Right, 7, 30);
        assert_eq!(f.card, 6, "the row's end");
        let mut g = ops(OpsZone::Grid, 29, 0);
        g.step(Right, 7, 30);
        assert_eq!(g.card, 29, "the list's end");
    }

    #[test]
    fn down_from_the_last_row_or_past_it_goes_to_the_bar_under_the_column() {
        // 30 cards, 7 columns: rows start at 0, 7, 14, 21, 28; the last row has two cards
        let mut f = ops(OpsZone::Grid, 22, 0);
        f.step(Down, 7, 30);
        assert_eq!(f.card, 29);
        f.step(Down, 7, 30);
        assert_eq!(f.zone, OpsZone::Bar);
        // 29 is column 1 of 7: the first team
        assert_eq!(cell_of(f.cell, PLACES), (1 * TEAMS / 7, 0));
        let mut g = ops(OpsZone::Grid, 6, 0);
        // Column 6 of 7, with nothing below it in a short list
        g.step(Down, 7, 5);
        assert_eq!(g.zone, OpsZone::Bar);
        assert_eq!(cell_of(g.cell, PLACES).0, 3);
    }

    #[test]
    fn an_empty_list_still_reaches_the_bar() {
        let mut f = OpsFocus::default();
        f.step(Down, 7, 0);
        assert_eq!(f.zone, OpsZone::Bar);
        f.step(Up, 7, 0);
        assert_eq!((f.zone, f.card), (OpsZone::Grid, 0));
    }

    #[test]
    fn the_bar_moves_across_its_cells_and_up_returns_to_the_grid() {
        let mut f = ops(OpsZone::Bar, 12, 3);
        f.step(Right, 7, 30);
        assert_eq!(cell_of(f.cell, PLACES), (1, 0), "the fourth place of BLUE is followed by RED's first");
        f.step(Left, 7, 30);
        f.step(Left, 7, 30);
        assert_eq!(f.cell, 2);
        f.step(Down, 7, 30);
        assert_eq!(f.zone, OpsZone::Bar);
        f.step(Up, 7, 30);
        assert_eq!((f.zone, f.card), (OpsZone::Grid, 12));
        let mut e = ops(OpsZone::Bar, 0, 15);
        e.step(Right, 7, 30);
        assert_eq!(e.cell, 15);
        let mut s = ops(OpsZone::Bar, 0, 0);
        s.step(Left, 7, 30);
        assert_eq!(s.cell, 0);
    }

    #[test]
    fn the_card_returns_inside_a_shorter_list() {
        let mut f = ops(OpsZone::Bar, 20, 0);
        f.step(Up, 7, 10);
        assert_eq!(f.card, 9);
        f.clamp(4);
        assert_eq!(f.card, 3);
        f.clamp(0);
        assert_eq!(f.card, 0);
    }

    const SHAPE: GearShape = GearShape { tabs: true, tab_count: 6, tile_count: 14, cols: TILE_COLS, chips: 1, buttons: 2, auto_kit: false, kinds: [0; 2], kind_now: [0; 2] };

    fn gear(zone: GearZone) -> GearFocus {
        GearFocus { zone, ..GearFocus::default() }
    }

    #[test]
    fn the_ammunition_row_lies_between_a_weapon_slot_and_the_next() {
        let s = GearShape { kinds: [2, 3], kind_now: [1, 2], ..SHAPE };
        let mut f = gear(GearZone::Slots);
        f.step(Down, s);
        assert_eq!((f.zone, f.slot, f.ammo), (GearZone::Ammo, 0, 1), "entered on his kind");
        f.step(Up, s);
        assert_eq!((f.zone, f.slot), (GearZone::Slots, 0));
        f.step(Down, s);
        f.step(Down, s);
        assert_eq!((f.zone, f.slot), (GearZone::Slots, 1), "down goes to the next slot");
        f.step(Up, s);
        assert_eq!((f.zone, f.slot, f.ammo), (GearZone::Ammo, 0, 1), "up from the slot below");
        f.step(Down, s);
        f.step(Down, s);
        assert_eq!((f.zone, f.slot, f.ammo), (GearZone::Ammo, 1, 2));
        f.step(Down, s);
        assert_eq!((f.zone, f.slot), (GearZone::Slots, 2));
        f.step(Up, s);
        assert_eq!((f.zone, f.slot), (GearZone::Ammo, 1));
        f.step(Left, s);
        f.step(Left, s);
        f.step(Left, s);
        assert_eq!((f.zone, f.ammo), (GearZone::Ammo, 0), "left stops at the first");
        f.step(Right, s);
        f.step(Right, s);
        assert_eq!(f.ammo, 2);
        f.step(Right, s);
        assert_eq!(f.zone, GearZone::Tabs, "past the last: where right from the slot goes");
        f.zone = GearZone::Ammo;
        f.back();
        assert_eq!((f.zone, f.slot), (GearZone::Slots, 1));
    }

    #[test]
    fn a_weapon_with_one_kind_or_none_has_no_ammunition_row_to_enter() {
        let s = GearShape { kinds: [1, 0], ..SHAPE };
        let mut f = gear(GearZone::Slots);
        for slot in [1, 2] {
            f.step(Down, s);
            assert_eq!((f.zone, f.slot), (GearZone::Slots, slot));
        }
        for slot in [1, 0] {
            f.step(Up, s);
            assert_eq!((f.zone, f.slot), (GearZone::Slots, slot));
        }
    }

    #[test]
    fn up_from_the_first_slot_reaches_auto_kit_only_when_it_is_shown() {
        let on = GearShape { auto_kit: true, ..SHAPE };
        let mut f = gear(GearZone::Slots);
        f.step(Up, SHAPE);
        assert_eq!((f.zone, f.slot), (GearZone::Slots, 0), "off: nothing above the first slot");
        f.step(Up, on);
        assert_eq!(f.zone, GearZone::AutoKit);
        f.step(Up, on);
        assert_eq!(f.zone, GearZone::AutoKit);
        f.step(Down, on);
        assert_eq!((f.zone, f.slot), (GearZone::Slots, 0));
        f.step(Up, on);
        f.step(Right, on);
        assert_eq!(f.zone, GearZone::Tabs, "right: the picker, as from a slot");
    }

    #[test]
    fn the_slots_move_up_and_down_and_right_into_the_tabs() {
        let mut f = gear(GearZone::Slots);
        f.step(Up, SHAPE);
        assert_eq!(f.slot, 0);
        f.step(Down, SHAPE);
        assert_eq!(f.slot, 1);
        f.step(Left, SHAPE);
        assert_eq!((f.zone, f.slot), (GearZone::Slots, 1));
        f.step(Right, SHAPE);
        assert_eq!(f.zone, GearZone::Tabs);
    }

    #[test]
    fn an_item_slot_goes_right_to_the_tiles_as_it_has_no_tabs() {
        let mut f = GearFocus { slot: 2, ..gear(GearZone::Slots) };
        f.step(Right, GearShape { tabs: false, ..SHAPE });
        assert_eq!(f.zone, GearZone::Tiles);
        let mut none = GearFocus { slot: 2, ..gear(GearZone::Slots) };
        none.step(Right, GearShape { tabs: false, tile_count: 0, ..SHAPE });
        assert_eq!(none.zone, GearZone::Slots, "no tiles to go to");
    }

    #[test]
    fn the_last_slot_goes_down_into_the_bar_and_up_comes_back() {
        let mut f = GearFocus { slot: 4, ..gear(GearZone::Slots) };
        f.step(Down, SHAPE);
        assert_eq!(f.zone, GearZone::Bar);
        f.step(Up, SHAPE);
        assert_eq!(f.zone, GearZone::Slots);
    }

    #[test]
    fn the_tabs_move_across_and_left_of_the_first_is_the_slots() {
        let mut f = gear(GearZone::Tabs);
        f.step(Right, SHAPE);
        f.step(Right, SHAPE);
        assert_eq!(f.tab, 2);
        f.step(Left, SHAPE);
        f.step(Left, SHAPE);
        assert_eq!(f.tab, 0);
        f.step(Left, SHAPE);
        assert_eq!(f.zone, GearZone::Slots);
        let mut last = GearFocus { tab: 5, ..gear(GearZone::Tabs) };
        last.step(Right, SHAPE);
        assert_eq!(last.tab, 5);
        last.step(Up, SHAPE);
        assert_eq!(last.zone, GearZone::Tabs);
        last.step(Down, SHAPE);
        assert_eq!(last.zone, GearZone::Tiles);
    }

    #[test]
    fn the_tiles_move_by_one_and_by_a_row_across_to_the_slots_and_the_compare() {
        let mut f = gear(GearZone::Tiles);
        f.step(Right, SHAPE);
        f.step(Down, SHAPE);
        assert_eq!(f.tile, 4);
        f.step(Up, SHAPE);
        f.step(Left, SHAPE);
        assert_eq!(f.tile, 0);
        f.step(Left, SHAPE);
        assert_eq!(f.zone, GearZone::Slots, "left of the first column");
        let mut g = GearFocus { tile: 2, ..gear(GearZone::Tiles) };
        g.step(Right, SHAPE);
        assert_eq!(g.zone, GearZone::Compare, "right of the last column");
        let mut h = GearFocus { tile: 13, ..gear(GearZone::Tiles) };
        h.step(Right, SHAPE);
        assert_eq!(h.zone, GearZone::Compare, "right of the last tile");
        let mut t = gear(GearZone::Tiles);
        t.step(Up, SHAPE);
        assert_eq!(t.zone, GearZone::Tabs);
        let mut no_tabs = gear(GearZone::Tiles);
        no_tabs.step(Up, GearShape { tabs: false, chips: 0, ..SHAPE });
        assert_eq!(no_tabs.zone, GearZone::Tiles);
    }

    #[test]
    fn down_from_the_last_row_of_tiles_goes_to_the_bar() {
        let mut f = GearFocus { tile: 12, ..gear(GearZone::Tiles) };
        f.step(Down, SHAPE);
        assert_eq!(f.zone, GearZone::Bar);
        f.step(Up, SHAPE);
        assert_eq!((f.zone, f.tile), (GearZone::Tiles, 12));
    }

    #[test]
    fn the_compare_has_two_buttons_and_left_of_the_first_is_the_tiles() {
        let mut f = gear(GearZone::Compare);
        f.step(Right, SHAPE);
        assert_eq!(f.button, 1);
        f.step(Right, SHAPE);
        assert_eq!(f.button, 1);
        f.step(Left, SHAPE);
        assert_eq!((f.zone, f.button), (GearZone::Compare, 0));
        f.step(Left, SHAPE);
        assert_eq!(f.zone, GearZone::Tiles);
        let mut g = gear(GearZone::Compare);
        g.step(Down, SHAPE);
        assert_eq!(g.zone, GearZone::Bar);
        g.step(Up, SHAPE);
        assert_eq!(g.zone, GearZone::Compare);
        let mut u = gear(GearZone::Compare);
        u.step(Up, SHAPE);
        assert_eq!(u.zone, GearZone::Sort, "up from the compare is the sort control");
        let mut none = gear(GearZone::Compare);
        none.step(Up, GearShape { tabs: false, chips: 0, ..SHAPE });
        assert_eq!(none.zone, GearZone::Compare, "no filter row");
    }

    #[test]
    fn the_uniform_grid_is_four_across_with_three_chips_and_three_buttons() {
        let s = GearShape { tabs: true, tab_count: 4, tile_count: 23, cols: 4, chips: 3, buttons: 3, auto_kit: false, kinds: [0; 2], kind_now: [0; 2] };
        let mut f = gear(GearZone::Tiles);
        for _ in 0..3 {
            f.step(Right, s);
        }
        assert_eq!((f.zone, f.tile), (GearZone::Tiles, 3), "four across");
        f.step(Down, s);
        assert_eq!(f.tile, 7);
        f.step(Right, s);
        assert_eq!(f.zone, GearZone::Compare, "right of the fourth column");
        for _ in 0..3 {
            f.step(Right, s);
        }
        assert_eq!(f.button, 2, "EQUIP, GIVE TO TEAM, ALL TEAMS");
        f.step(Left, s);
        assert_eq!((f.zone, f.button), (GearZone::Compare, 1));
        f.step(Up, s);
        assert_eq!((f.zone, f.chip), (GearZone::Sort, 2), "up from the showcase: the sort control, the row's last");
        f.step(Left, s);
        f.step(Left, s);
        assert_eq!((f.zone, f.chip), (GearZone::Sort, 0), "PATTERN, FAVORITES, Sort");
        f.step(Left, s);
        assert_eq!((f.zone, f.tab), (GearZone::Tabs, 3));
        f.step(Right, s);
        assert_eq!((f.zone, f.chip), (GearZone::Sort, 0), "right of the last tab: the row's first control");
        for _ in 0..4 {
            f.step(Right, s);
        }
        assert_eq!(f.chip, 2);
        f.step(Down, s);
        assert_eq!(f.zone, GearZone::Tiles);
        let mut g = GearFocus { tile: 20, ..gear(GearZone::Tiles) };
        g.step(Down, s);
        assert_eq!(g.zone, GearZone::Bar, "the last row");
        // The weapons' one control: up from the compare lands on it
        let mut w = gear(GearZone::Compare);
        w.step(Up, SHAPE);
        assert_eq!((w.zone, w.chip), (GearZone::Sort, 0));
    }

    #[test]
    fn an_item_slot_reaches_its_favorites_chip_from_the_tiles_and_the_compare() {
        let s = GearShape { tabs: false, tab_count: 0, tile_count: 5, cols: TILE_COLS, chips: 1, buttons: 5, auto_kit: false, kinds: [0; 2], kind_now: [0; 2] };
        let mut f = GearFocus { tile: 1, ..gear(GearZone::Tiles) };
        f.step(Up, s);
        assert_eq!((f.zone, f.chip), (GearZone::Sort, 0), "the first row goes up to the filter row");
        f.step(Left, s);
        f.step(Up, s);
        assert_eq!(f.zone, GearZone::Sort, "no tabs to go to");
        f.step(Down, s);
        assert_eq!(f.zone, GearZone::Tiles);
        let mut c = gear(GearZone::Compare);
        c.step(Up, s);
        assert_eq!(c.zone, GearZone::Sort);
        let mut none = GearFocus { tile: 1, ..gear(GearZone::Tiles) };
        none.step(Up, GearShape { chips: 0, ..s });
        assert_eq!(none.zone, GearZone::Tiles, "no filter row");
    }

    #[test]
    fn the_gear_bar_moves_across_cells_and_never_down() {
        let mut f = gear(GearZone::Bar);
        f.step(Right, SHAPE);
        f.step(Right, SHAPE);
        assert_eq!(f.cell, 2);
        f.step(Down, SHAPE);
        assert_eq!(f.zone, GearZone::Bar);
        f.step(Left, SHAPE);
        assert_eq!(f.cell, 1);
    }

    #[test]
    fn b_leaves_the_bar_for_where_it_came_from_and_a_zone_for_the_slots() {
        let mut f = gear(GearZone::Compare);
        f.step(Down, SHAPE);
        f.back();
        assert_eq!(f.zone, GearZone::Compare);
        f.back();
        assert_eq!(f.zone, GearZone::Slots);
        let mut t = gear(GearZone::Tiles);
        t.back();
        assert_eq!(t.zone, GearZone::Slots);
    }

    #[test]
    fn the_operator_switch_wraps_round_the_bars_order() {
        let order = [3, 5, 1, 7];
        assert_eq!(step_member(&order, 5, 1), 1);
        assert_eq!(step_member(&order, 5, -1), 3);
        assert_eq!(step_member(&order, 7, 1), 3);
        assert_eq!(step_member(&order, 3, -1), 7);
        assert_eq!(step_member(&order, 9, 1), 3, "a man not on the bar: the first");
        assert_eq!(step_member(&[], 4, 1), 4);
    }

    #[test]
    fn the_bar_cells_number_team_then_place() {
        assert_eq!(cell_of(0, 4), (0, 0));
        assert_eq!(cell_of(5, 4), (1, 1));
        assert_eq!(cell_of(15, 4), (3, 3));
        assert_eq!(cell_at(2, 3, 4), 11);
        assert_eq!(cells(4), 16);
    }

    #[test]
    fn bar_cells_follow_the_team_size() {
        assert_eq!(cells(6), 24);
        assert_eq!(cell_of(7, 6), (1, 1));
        assert_eq!(cell_at(3, 5, 6), 23);
        assert_eq!(cells(5), 20);
        // The strip's steps reach its last place at six a team, and the grid drops into the team under its column
        let mut f = OpsFocus { team_size: 6, ..ops(OpsZone::Bar, 0, 22) };
        f.step(Right, 7, 30);
        f.step(Right, 7, 30);
        assert_eq!(f.cell, 23);
        let mut g = OpsFocus { team_size: 6, ..ops(OpsZone::Grid, 6, 0) };
        g.step(Down, 7, 5);
        assert_eq!(cell_of(g.cell, 6), (3, 0));
        let mut h = GearFocus { team_size: 6, cell: 23, ..gear(GearZone::Bar) };
        h.step(Right, SHAPE);
        assert_eq!(h.cell, 23);
    }
}
