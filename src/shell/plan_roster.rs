//! The PLAN page's ROSTER tab: the picked team's members one row under the other (portrait, name,
//! primary weapon, uniform), the picked member's kit in four boxes under them (WEAPON #1, WEAPON #2,
//! ITEM #1, ITEM #2), then an empty box for each member the team lacks (eight when it has none).
//! The places and sizes are the original's own (measured on its screens, 2 members a team) and the
//! art's: a row is one frame of the team's row strip, the boxes one frame of their team strips.

use super::roster_page::team_members;
use super::{Draw, Shell};

/// The first row's top left
pub const ROWS: [f32; 2] = [25.0, 100.0];
/// The kit boxes and the empty boxes: each one this far under the one before
pub const BOX_STEP: f32 = 36.0;
/// The four kit boxes take this much height, the empty boxes come after them
pub const KIT_HEIGHT: f32 = 144.0;
/// A box's width, and its title's and its text's heights inside it
const BOX_W: f32 = 154.0;
const TITLE_H: f32 = 13.0;
const VALUE_H: f32 = 21.0;
/// A row: the portrait's place in it, its text's left edge and the height of each of its three lines
const PORTRAIT: [f32; 2] = [7.0, 2.0];
const TEXT_X: f32 = 46.0;
const LINE_H: f32 = 12.0;
const FONT: &str = "OCRB10";
const TEAM_LETTER: [&str; 4] = ["b", "r", "g", "d"];
const TEAM_NAME: [&str; 4] = ["BLUE", "RED", "GREEN", "GOLD"];
/// Row frames of the strip: as it lies, and picked
const ROW_FRAME: u32 = 0;
const ROW_PICKED: u32 = 1;
const ROW_FRAMES: u32 = 4;
const TITLES: [&str; 4] = ["PMPW_ROSTER_4", "PMPW_ROSTER_5", "PMPW_ROSTER_6", "PMPW_ROSTER_7"];

/// An item in the roster's kit column: its name, and how many when it is more than one
fn item_text(s: &super::kit_page::ItemSlot) -> String {
    if s.number > 1 { format!("{} x{}", s.name, s.number) } else { s.name.clone() }
}

impl Shell {
    fn roster_tab_open(&self) -> bool {
        self.screen == "planning_plan" && self.panel == "roster" && self.plan_left && self.options.is_none()
    }

    pub(super) fn plan_roster_active(&self) -> bool {
        self.roster_tab_open() && self.prompt.is_none() && self.choice.is_none() && self.message.is_none() && self.plan_win.is_none()
    }

    fn roster_row_rect(&self, k: usize, row_h: f32) -> [f32; 4] {
        [ROWS[0] + self.plan_left_dx() as f32, ROWS[1] + row_h * k as f32, BOX_W, row_h]
    }

    /// The member rows that take pad/keyboard focus when the tab is active
    pub(super) fn plan_roster_rows(&self) -> Vec<(usize, [f32; 4])> {
        if !self.plan_roster_active() {
            return Vec::new();
        }
        let (members, _) = self.roster_tab_members();
        let row_h = self.roster_row_h();
        (0..members.len()).map(|k| (k, self.roster_row_rect(k, row_h))).collect()
    }

    /// Pick member `k` in the active team's roster list
    pub(super) fn plan_roster_pick_row(&mut self, k: usize) {
        let (members, _) = self.roster_tab_members();
        if k >= members.len() {
            return;
        }
        let team = self.plan_team.min(3);
        if self.plan_roster_pick[team] != k {
            self.plan_roster_pick[team] = k;
            self.effects.push(super::Effect::Sound("I_Action.wav".to_string()));
        }
    }

    /// Confirm while focused on a roster row picks him
    pub(super) fn plan_roster_confirm(&mut self) -> bool {
        if !self.plan_roster_active() {
            return false;
        }
        let Some(k) = self.plan_roster_focus else { return false };
        let (members, _) = self.roster_tab_members();
        if k >= members.len() {
            self.plan_roster_focus = None;
            return false;
        }
        self.plan_roster_pick[self.plan_team.min(3)] = k;
        self.effects.push(super::Effect::Sound("I_Action.wav".to_string()));
        true
    }

    /// The row strip's height of one row
    fn roster_row_h(&self) -> f32 {
        let name = format!("pmw_roster_{}", TEAM_LETTER[self.plan_team.min(3)]);
        self.assets.bitmap_size(&name).map_or(BOX_STEP, |(_, h)| h as f32 / ROW_FRAMES as f32)
    }

    /// The picked team's members (plan indices) and the one picked among them (the first when none)
    fn roster_tab_members(&self) -> (Vec<usize>, usize) {
        let Some(p) = self.planner.as_ref() else { return (Vec::new(), 0) };
        let members = team_members(&p.plan, self.plan_team.min(3));
        let at = self.plan_roster_pick[self.plan_team.min(3)].min(members.len().saturating_sub(1));
        (members, at)
    }

    /// The tab over the page, when it is open
    pub(super) fn draw_plan_roster(&self, out: &mut Vec<Draw>) {
        if !self.roster_tab_open() {
            return;
        }
        let team = self.plan_team.min(3);
        let t = &self.tables;
        let (members, picked) = self.roster_tab_members();
        let Some(planner) = self.planner.as_ref() else { return };
        let row_h = self.roster_row_h();
        let left_x = ROWS[0] + self.plan_left_dx() as f32;
        for (k, &i) in members.iter().enumerate() {
            let Some(m) = planner.plan.members.get(i) else { continue };
            let [x, y] = [left_x, ROWS[1] + row_h * k as f32];
            let on = k == picked;
            self.draw_member_row(out, m, team, [x, y], on, row_h, 0);
            if self.plan_roster_active() && self.steered && self.plan_roster_focus == Some(k) {
                out.push(Draw::Outline { rect: self.roster_row_rect(k, row_h), colour: t.colour(Some("RCS_PMK_LIST_TITLE_TEXT")) });
            }
        }
        // The kit column starts a unit under the list
        let top = ROWS[1] + row_h * members.len() as f32 + 1.0;
        let mut spaces = 8;
        let mut space_top = top;
        if let Some(m) = members.get(picked).and_then(|&i| planner.plan.members.get(i)) {
            let slots = super::kit_page::slots(m, self.kit_catalogue(), t);
            let values = [slots.primary.name.clone(), slots.secondary.name.clone(), item_text(&slots.items[0]), item_text(&slots.items[1])];
            let colour = t.colour(Some(&format!("RSC_PMAP_{}_TEXT", TEAM_NAME[team])));
            for (k, value) in values.iter().enumerate() {
                let y = top + BOX_STEP * k as f32;
                self.bitmap(out, "pmw_roster_kit", team as u32, 4, left_x, y);
                self.centred(out, &t.text(TITLES[k]), [left_x, y, BOX_W, TITLE_H], colour);
                self.centred(out, value, [left_x, y + TITLE_H, BOX_W, VALUE_H], colour);
            }
            spaces = 4usize.saturating_sub(members.len());
            space_top = top + KIT_HEIGHT;
        }
        for k in 0..spaces {
            self.bitmap(out, "pmw_roster_kitspace", team as u32, 4, left_x, space_top + BOX_STEP * k as f32);
        }
    }

    /// A member's row in a team's box, `h` high: the team's row art, lit for the player's man, his
    /// portrait and three lines. Teams of more than four (the team_size setting) have
    /// shorter rows: the art and portrait as much smaller, the lines that fit
    pub(super) fn draw_member_row(&self, out: &mut Vec<Draw>, m: &crate::plan::Member, team: usize, [x, y]: [f32; 2], on: bool, h: f32, face: u32) {
        let strip = format!("pmw_roster_{}", TEAM_LETTER[team]);
        let frame = if on { ROW_PICKED } else { ROW_FRAME };
        let row = super::kit_page::roster_row(m, self.kit_catalogue(), &self.tables);
        let s = h / super::roster_page::BOX_ROW;
        let s = s.min(1.0);
        self.bitmap_scaled(out, &strip, frame, ROW_FRAMES, x, y, s);
        if let Some(p) = &row.portrait {
            self.bitmap_scaled(out, p, face, 3, x + PORTRAIT[0], y + PORTRAIT[1] * s, s);
        }
        let th = self.assets.text_height(FONT);
        let lit = if on { "_HIGHLIGHTED" } else { "" };
        for (n, text) in [&row.name, &row.primary, &row.uniform].into_iter().enumerate() {
            if n > 0 && LINE_H * (n + 1) as f32 > h {
                break;
            }
            let key = format!("RSC_ACTORSW_TEXT_{}{lit}_{}", n + 1, TEAM_NAME[team]);
            let top = y + LINE_H * n as f32 + ((LINE_H - th) / 2.0).round();
            self.text(out, FONT, None, text, x + TEXT_X, top, self.tables.colour(Some(&key)));
        }
    }

    fn centred(&self, out: &mut Vec<Draw>, text: &str, [x, y, w, h]: [f32; 4], colour: super::Rgb) {
        let tw = self.assets.text_width(FONT, Some(1), text);
        let th = self.assets.text_height(FONT);
        self.text(out, FONT, Some(1), text, x + ((w - tw) / 2.0).round(), y + ((h - th) / 2.0).round(), colour);
    }

    /// A press on a member's row picks him; false when the pointer is on none
    pub(super) fn plan_roster_press(&mut self) -> bool {
        if !self.plan_roster_active() {
            return false;
        }
        let (members, _) = self.roster_tab_members();
        let row_h = self.roster_row_h();
        let [px, py] = self.pointer;
        if px < ROWS[0] || px >= ROWS[0] + BOX_W || py < ROWS[1] {
            return false;
        }
        let k = ((py - ROWS[1]) / row_h).floor() as usize;
        if k >= members.len() {
            return false;
        }
        self.plan_roster_focus = None;
        self.plan_roster_pick[self.plan_team.min(3)] = k;
        self.effects.push(super::Effect::Sound("I_Action.wav".to_string()));
        true
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_items_number_shows_only_when_there_is_more_than_one() {
        let text = |count: &str, number| super::item_text(&super::super::kit_page::ItemSlot { name: "Mags".into(), count: count.into(), number, ..Default::default() });
        assert_eq!([text("1", 1), text("3x30", 3), text("", 0)], ["Mags", "Mags x3", "Mags"]);
    }
}
