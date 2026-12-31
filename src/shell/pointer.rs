//! What the menus give the right stick's pointer (`crate::pad::pointer`) and take from it: where the ring is, the
//! lists and texts that have more, and their scrolling. Its moves and buttons are the mouse's own.

use std::collections::HashMap;

use super::brief_pages::STICK_ROW;
use super::kit_page::{row_rect_of, Target};
use super::roster_page::{self, member_rect_of, quadrant, team_members, tile_rect_of, TEAMS};
use super::plan_pages::Part;
use super::{rect_of, Cvar, Shell, IN_GAME};
use crate::pad::pointer::Area;
use crate::pad::MapperCfg;

/// The setting: the right stick moves a pointer in menus
pub const CVAR: &str = "pad_pointer";

/// The menu as the pointer sees it this frame, on the grid
#[derive(Clone, Debug, PartialEq)]
pub struct PointerMenu {
    pub screen: [f32; 4],
    pub origin: Option<[f32; 2]>,
    pub areas: Vec<Area>,
}

/// Whether the setting is on: unless the settings say not
pub fn on(cvars: &HashMap<String, Cvar>) -> bool {
    !matches!(cvars.get(CVAR), Some(Cvar::Bool(false)))
}

impl Shell {
    /// None where there is no pointer: the setting off, or the game with no menu over it
    pub fn pointer_menu(&self) -> Option<PointerMenu> {
        if !on(&self.cvars) || (self.screen == IN_GAME && !self.quick_menu_open()) {
            return None;
        }
        let origin = self.ring_rect().map(|[x, y, w, h]| [x + w / 2.0, y + h / 2.0]);
        let areas = self.bar_specs().into_iter().map(|s| Area { rect: s.area, up: s.top > 0, down: s.top < s.max }).collect();
        Some(PointerMenu { screen: self.view, origin, areas })
    }

    /// The pointer is held against the edge of the list at `k` of the menu's areas: it scrolls as the right stick
    /// scrolls a text, `seconds` of full push (down above 0)
    pub fn pointer_scroll(&mut self, k: usize, seconds: f32) {
        let per_row = STICK_ROW / MapperCfg::default().look_per_sec;
        if seconds * self.pointer_rest < 0.0 {
            self.pointer_rest = 0.0;
        }
        self.pointer_rest += seconds / per_row;
        while self.pointer_rest.abs() >= 1.0 {
            let by = self.pointer_rest.signum();
            self.pointer_rest -= by;
            let Some(s) = self.bar_specs().into_iter().nth(k) else { return };
            self.bar_step(&s, by as i32);
        }
    }

    /// The pad's pointer went (a button, or the mouse): no arrow, and the ring is back where it left the focus
    pub fn pointer_hidden(&mut self) {
        self.pointer_seen = false;
        self.steered = true;
        self.pointer_rest = 0.0;
    }

    /// The rectangle of what has the focus
    fn ring_rect(&self) -> Option<[f32; 4]> {
        if self.plan_map_focus && self.plan_map_screen_open() {
            return Some(self.plan_map_frame());
        }
        if let Some(r) = self.page_ring() {
            return Some(r);
        }
        if let Some(k) = self.plan_roster_focus {
            if let Some((_, r)) = self.plan_roster_rows().into_iter().find(|(n, _)| *n == k) {
                return Some(r);
            }
        }
        let w = self.widgets().get(self.focus?)?;
        Some(rect_of(w, &self.assets, &self.tables))
    }

    /// The ring on what the planning pages paint themselves: a slot, a tile, a row, a team
    fn page_ring(&self) -> Option<[f32; 4]> {
        if self.kit_active() {
            return match self.kit_focus? {
                Target::Row(n) => Some(row_rect_of(n, self.kit_room())),
                Target::Slot(slot) => Some(slot.spot()),
                Target::Assign(part) => self.kit_assign_rect(part),
            };
        }
        if self.plan_page_active() {
            return Some(match self.plan_focus? {
                roster_page::Target::Tile(k) => tile_rect_of(k, self.plan_room()),
                roster_page::Target::Row(k) => roster_page::row_rect_of(k, self.plan_room()),
                roster_page::Target::Member(i) => {
                    let plan = &self.planner.as_ref()?.plan;
                    let (team, k) = (0..TEAMS).find_map(|t| Some((t, team_members(plan, t).iter().position(|m| *m == i)?)))?;
                    member_rect_of(team, k, self.plan_size())
                }
            });
        }
        match self.exec_focus.filter(|_| self.execute_active())? {
            Part::Team(t) => Some(quadrant(t)),
            _ => None,
        }
    }
}
