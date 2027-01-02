//! The PLAN page's input: one frame of the mouse, the keys and the pad (`Frame`) worked into the
//! page's commands and changes. No drawing and no window, so that each way of doing a thing is
//! tested.

use eframe::egui::{Event, Key, Modifiers};

use super::focus::{Action, Dir};
use super::ops_layout::R;
use super::plan_draw::{ask_boxes, menu_boxes};
use super::plan_layout::Layout;
use super::plan_page::*;
use super::plan_state::{spot_throw_of, Change};
use super::plan_view::{self, Item, What};
use super::plan_worker::{Answer, Request, Why};
use crate::pad::{Btn, PadState};

/// A press that moves less than this is a click
const CLICK: f32 = 4.0;
/// RT held shorter than this changes the team, longer draws
const TAP: f32 = 0.3;
/// One notch of the wheel
const WHEEL_ZOOM: f32 = 1.25;
/// How fast a held stick or key turns LOOK, radians a second, and a drag, radians a pixel
const LOOK_TURN: f32 = 1.6;
const LOOK_DRAG: f32 = 0.004;
/// How fast a held stick or key tilts the 3D view, radians a second, and a drag turns or tilts it,
/// radians a pixel
const TILT_RATE: f32 = 1.0;
const DRAG_TURN: f32 = 0.005;
/// A stroke takes a new spot when the cursor has gone this far on the screen
const STROKE_STEP: f32 = 6.0;
/// The numbers of the ways asked only to be shown while a point is carried, apart from the edits'
const PREVIEW: u64 = 1 << 62;

/// A frame of input
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub dt: f32,
    /// The pad's actions
    pub acts: Vec<Action>,
    pub pad: Option<PadState>,
    pub events: Vec<Event>,
    /// The keys held
    pub down: Vec<Key>,
    pub modifiers: Modifiers,
    pub pointer: Option<P>,
    pub pressed: bool,
    pub released: bool,
    pub right_pressed: bool,
    /// The middle button is down
    pub middle: bool,
    pub wheel: f32,
}

/// What the page asks of the launcher
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Stay,
    /// Back to GEAR
    Back,
    /// GEAR, on the man in this place of the chosen team
    Man(usize),
    GamePlanning,
    /// A row of the PLAN side page that reads or writes plan files
    Do(Cmd),
}

/// What the cursor rests on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Under {
    Aim(usize),
    Point(usize),
    /// The leg that ends at this point
    Leg(usize),
    Sign(usize, usize),
    /// Stairs, up or down
    Stairs(bool),
    /// The 3D view's tag of a leg that goes to another floor
    Floor(usize),
}

#[derive(Clone, Copy, Debug)]
struct Press {
    at: P,
    last: P,
    under: Option<Under>,
    modifiers: Modifiers,
    moved: bool,
    on_map: bool,
}

/// What is held from frame to frame
#[derive(Debug, Default)]
pub struct Held {
    press: Option<Press>,
    rt: Option<f32>,
    dpad: f32,
    turn: f32,
    zoom: f32,
    /// The stroke is Shift+Enter's
    key_stroke: bool,
    /// The second End turns the map back
    centred: bool,
    /// The question's Cancel has the ring
    pub(super) ask_no: bool,
    /// The way shown for the carried point, and the number it was asked under
    preview: Option<(u64, P)>,
    pub(super) way: Vec<V3>,
    previews: u64,
    /// View is down, and whether the stick has moved since it went down
    view: Option<bool>,
    /// Where the middle button's drag was last
    middle: Option<P>,
}

impl PlanPage {
    /// The things on the map the cursor can rest on, in screen places
    fn items(&self) -> Vec<Item> {
        let (Some(v), Some(map)) = (self.view, self.map()) else { return Vec::new() };
        if v.look.is_some() {
            return Vec::new();
        }
        // On the 3D view a point has a disc where the file has it and a foot on the floor, only
        // the shown floor's points are there, and routes and aims lie on the floor
        let tilted = v.pitch > 0.0;
        let shown = |at: V3| !tilted || self.floor_of(at) == Some(self.ed.floor);
        let screen = |at: V3| if tilted { v.screen_of(at) } else { v.to_screen([at[0], at[2]]) };
        let ground = |at: V3| if tilted { v.screen_of(self.foot(at)) } else { v.to_screen([at[0], at[2]]) };
        let item = |what, team: usize, id: usize, at: P, to: Option<P>| Item { what, team, id: id as u64, at, to };
        let team = self.ed.team;
        let mut out = Vec::new();
        if self.shown_team[team] {
            let placed = self.ed.placed(team);
            for (k, q) in placed.iter().enumerate().filter(|(_, q)| shown(q.at)) {
                out.push(item(What::Point, team, k, screen(q.at), None));
                if tilted {
                    out.push(item(What::Point, team, k, ground(q.at), None));
                }
                if Some(k) == self.ed.chosen() && matches!(q.plain().action, crate::plan::write::Action::Snipe | crate::plan::write::Action::Cover) {
                    out.push(item(What::Aim, team, k, ground(q.plain().aim), None));
                }
                if let Some((_, spot)) = spot_throw_of(&q.orders).filter(|_| Some(k) == self.ed.chosen()) {
                    out.push(item(What::Aim, team, k, ground(spot), None));
                }
            }
            // A leg is the one that ends at the next placed point
            let mut to = 0;
            for pair in self.ed.chain(team).windows(2) {
                if !pair[0].route {
                    to += 1;
                }
                if shown(pair[0].at) || shown(pair[1].at) {
                    out.push(item(What::Leg, team, to, ground(pair[0].at), Some(ground(pair[1].at))));
                }
                // The tag at the far end of a leg that leaves the floor shown
                if tilted && shown(pair[0].at) != shown(pair[1].at) {
                    let far = if shown(pair[0].at) { pair[1].at } else { pair[0].at };
                    if let Some(floor) = self.floor_of(far) {
                        out.push(item(What::Tag, team, floor, ground(far), None));
                    }
                }
            }
        }
        for group in 0..4 {
            if !self.shown_group[group] {
                continue;
            }
            for (i, m) in self.signs(group).iter().enumerate() {
                for &at in m.points.iter().filter(|&&p| self.floor_of(p) == Some(self.ed.floor)) {
                    out.push(item(What::Sign, group, i, screen(at), None));
                }
            }
        }
        // The 3D view draws no stair arrows
        if let Some(level) = map.scene.levels.get(self.ed.floor).filter(|_| !tilted) {
            for f in level.rooms.iter().flat_map(|&r| &map.scene.rooms[r].floors).filter(|f| f.level == level.key) {
                for icon in &f.icons {
                    let kind = crate::shell::plan_map::icon_kind(&icon.name);
                    let tris = crate::shell::plan_map::icon_mark(&map.marks.icons[kind], icon);
                    let n = (tris.len() * 3) as f32;
                    if n == 0.0 {
                        continue;
                    }
                    let mid = tris.iter().flat_map(|t| t.0).fold([0.0; 2], |a, p| [a[0] + p[0] / n, a[1] + p[2] / n]);
                    let up = icon.name.to_ascii_lowercase().contains("up");
                    out.push(item(What::Stairs, 0, usize::from(up), v.to_screen(mid), None));
                }
            }
        }
        out
    }

    /// Where the player points: the mouse, else the pad's cursor
    pub fn aimed(&self) -> P {
        self.mouse.unwrap_or(self.cursor)
    }

    fn under_at(&self, at: P) -> Option<Under> {
        let v = self.view?;
        if !inside(v.rect, at) {
            return None;
        }
        plan_view::under(&self.items(), at, v.u).first().map(|i| match i.what {
            What::Aim => Under::Aim(i.id as usize),
            What::Point | What::Order => Under::Point(i.id as usize),
            What::Leg => Under::Leg(i.id as usize),
            What::Sign => Under::Sign(i.team, i.id as usize),
            What::Tag => Under::Floor(i.id as usize),
            What::Stairs => Under::Stairs(i.id == 1),
        })
    }

    pub fn hover(&self) -> Option<Under> {
        self.under_at(self.aimed())
    }

    /// Add a point, or insert one in a leg, at a spot of the screen
    fn place(&mut self, at: P, leg: Option<usize>) {
        match self.spot_under(at) {
            Some(spot) => self.change(match leg {
                Some(k) => Change::Insert { k, at: spot },
                None => Change::Add { at: spot },
            }),
            None => {
                let n = self.ed.chosen().map_or(1, |k| k + 2);
                self.message = Some(Why::NoFloor.words(&format!("{} {n}", TEAM_NAMES[self.ed.team]), ""));
            }
        }
    }

    /// Choose what is under a spot, or add there. `take` picks a point or an aim up (A and Enter)
    fn act_at(&mut self, at: P, under: Option<Under>, take: bool) {
        match under {
            Some(Under::Point(k)) => {
                self.command_stop();
                self.ed.choose(k);
                if take {
                    self.carry = Some(Carry { k, aim: false, kind: None });
                }
            }
            Some(Under::Aim(k)) => {
                if take {
                    self.carry = Some(Carry { k, aim: true, kind: None });
                }
            }
            Some(Under::Leg(k)) => self.place(at, Some(k)),
            Some(Under::Sign(g, i)) => {
                self.side = Side::Recon;
                self.sign = Some((g, i));
                self.legend = None;
            }
            Some(Under::Stairs(up)) => self.floor_step(up),
            Some(Under::Floor(f)) => self.ed.floor = f,
            None => self.place(at, None),
        }
    }

    fn command_stop(&mut self) {
        self.playing = None;
        self.message = None;
    }

    fn floor_step(&mut self, up: bool) {
        if let Some(f) = plan_view::floor_step(&self.heights(), self.ed.floor, up) {
            self.ed.floor = f;
        }
    }

    fn team_step(&mut self, by: i32) {
        let t = (self.ed.team as i32 + by).rem_euclid(TEAM_NAMES.len() as i32);
        self.command(Cmd::Team(t as usize));
    }

    fn open_menu(&mut self, at: P) {
        let under = self.under_at(at);
        if let Some(Under::Point(k)) = under {
            self.ed.choose(k);
        }
        // On the 3D view's empty floor the menu is the view's
        self.view_menu = under.is_none() && self.view.is_some_and(|v| v.pitch > 0.0 && v.look.is_none() && inside(v.rect, at));
        if !self.view_menu && self.ed.chosen().is_none() {
            return;
        }
        self.carry = None;
        self.more = false;
        self.menu = Some((at, 0));
    }

    /// Whether a dialog of the tab is open: it has every key, button and click
    pub fn modal(&self) -> bool {
        self.dialog.is_some() || self.asking || self.menu.is_some() || self.help
    }

    /// Whether the pad's directions move over rows, not the map: the side column, a menu, a dialog
    pub fn on_list(&self) -> bool {
        self.focus.is_some() || self.modal()
    }

    /// Whether the pad's cursor is off the map: on a control, or outside the map's box
    pub(super) fn off_map(&self, l: &Layout) -> bool {
        self.view.is_some() && (!inside(l.map, self.cursor) || self.controls(l).iter().any(|c| inside(c.r, self.cursor)))
    }

    /// Whether the pad is at the side column: the ring is in it, or the cursor over it
    fn at_side(&self, l: &Layout) -> bool {
        self.focus.is_some() || (self.view.is_some() && self.mouse.is_none() && inside(l.side, self.cursor))
    }

    /// The side column's page `by` on from the shown one; the ring stays in the column
    fn side_step(&mut self, l: &Layout, by: usize) {
        let n = Side::ALL.len();
        let at = Side::ALL.iter().position(|s| *s == self.side).unwrap_or(0);
        self.command(Cmd::Side(Side::ALL[(at + by) % n]));
        if self.focus.is_some() {
            self.focus = Some(n);
            self.clamp_focus(l);
        }
    }

    /// A trigger: the side column's page while the pad is there, else the team
    fn trigger(&mut self, l: &Layout, back: bool) {
        if self.at_side(l) {
            self.side_step(l, if back { Side::ALL.len() - 1 } else { 1 });
        } else {
            self.team_step(if back { -1 } else { 1 });
        }
    }

    /// B and Esc: one level back
    fn back(&mut self) -> Out {
        if self.help {
            self.help = false;
        } else if self.asking {
            self.command(Cmd::Cancel);
        } else if self.menu.is_some() {
            self.menu = None;
        } else if self.dialog.is_some() {
            self.dialog = None;
        } else if self.solid.look.is_some() && self.dialog.is_none() && self.focus.is_none() {
            self.carry = None;
            self.set_solid(true);
        } else if self.carry.is_some() || self.stroke.is_some() {
            (self.carry, self.stroke) = (None, None);
            self.held.way.clear();
        } else if self.focus.is_some() {
            self.focus = None;
        } else {
            return Out::Back;
        }
        Out::Stay
    }

    /// The row of the saved plans' list that Delete is for: the ring's, else the one under the pointer
    fn saved_row(&self, l: &Layout, at: Option<P>) -> Option<usize> {
        if !matches!(self.dialog, Some(Dialog::Open { .. })) {
            return None;
        }
        let under = || at.and_then(|at| self.controls(l).into_iter().find(|c| inside(c.r, at)));
        match self.focused(l).or_else(under)?.cmd {
            Cmd::OpenRow(i) => Some(i),
            _ => None,
        }
    }

    /// X and Delete. The pad's takes the point under its cursor, else the chosen one
    fn delete(&mut self, l: &Layout, pad: bool) -> Out {
        // Nothing is added, moved or taken away while looking
        if self.solid.look.is_some() && self.dialog.is_none() {
            return Out::Stay;
        }
        if matches!(self.dialog, Some(Dialog::Open { .. })) {
            return self.saved_row(l, self.mouse).map_or(Out::Stay, |i| Out::Do(Cmd::DeleteSaved(i)));
        }
        match self.focused(l).map(|c| c.cmd) {
            Some(cmd @ Cmd::Group(_)) => self.command(cmd),
            None if pad && self.off_map(l) => {
                let under = self.controls(l).into_iter().find(|c| inside(c.r, self.cursor)).map(|c| c.cmd);
                if let Some(cmd @ Cmd::Group(_)) = under {
                    self.command(cmd);
                }
            }
            None if pad => {
                if let Some(Under::Point(k)) = self.hover() {
                    self.ed.choose(k);
                }
                self.command(Cmd::Delete);
            }
            _ => self.command(Cmd::Delete),
        }
        Out::Stay
    }

    fn focused(&self, l: &Layout) -> Option<Control> {
        let side = self.controls(l).into_iter().filter(|c| l.side.contains(&c.r)).collect::<Vec<_>>();
        self.focus.and_then(|i| side.get(i).cloned())
    }

    /// The d-pad in the side column: the nearest control that way
    /// Whether something is being moved or drawn
    pub(super) fn busy(&self) -> bool {
        self.carry.is_some() || self.stroke.is_some() || self.held.press.is_some()
    }

    fn move_focus(&mut self, l: &Layout, d: Dir) {
        let mut side: Vec<Control> = self.controls(l).into_iter().filter(|c| l.side.contains(&c.r)).collect();
        // A dialog keeps the ring: the tabs are behind it
        for c in &mut side {
            c.enabled &= self.dialog.is_none() || c.look != Look::Tab;
        }
        // At the end of a long list the rows move and the ring stays
        let span = self.span.get();
        if let Some(at) = self.focus.filter(|at| (span.first..span.first + span.room).contains(at)) {
            let from = self.scroll.min(span.total.saturating_sub(span.room));
            if matches!(d, Dir::Down) && at + 1 == span.first + span.room && from + span.room < span.total {
                self.scroll = from + 1;
                return;
            }
            if matches!(d, Dir::Up) && at == span.first && from > 0 {
                self.scroll = from - 1;
                return;
            }
        }
        let Some(from) = self.focus.and_then(|i| side.get(i)) else { return };
        let mid = |r: R| [r.x + r.w / 2.0, r.y + r.h / 2.0];
        let [x, y] = mid(from.r);
        let to = side.iter().enumerate().filter(|(_, c)| c.enabled).filter_map(|(i, c)| {
            let [cx, cy] = mid(c.r);
            let (ahead, aside) = match d {
                Dir::Up => (y - cy, (x - cx).abs()),
                Dir::Down => (cy - y, (x - cx).abs()),
                Dir::Left => (x - cx, (y - cy).abs()),
                Dir::Right => (cx - x, (y - cy).abs()),
            };
            // Left and right stay in their row
            let level = matches!(d, Dir::Up | Dir::Down) || aside < from.r.h;
            (ahead > 1.0 && level).then_some((ahead + aside * 0.5, i))
        }).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, i)) = to {
            self.focus = Some(i);
        }
    }

    /// Y and T: into the side column's orders, again the next page; on a point's aim row, the aim
    fn orders(&mut self, l: &Layout) {
        if self.focus.is_none() {
            self.focus = Some(Side::ALL.len());
            self.clamp_focus(l);
            return;
        }
        let cmd = self.focused(l).map(|c| c.cmd);
        if matches!(cmd, Some(Cmd::Act(4 | 5))) || matches!(cmd, Some(Cmd::Act(a)) if self.grenade_of_chosen() == Some(a)) {
            self.aim();
            return;
        }
        self.side_step(l, 1);
    }

    fn clamp_focus(&mut self, l: &Layout) {
        let n = self.controls(l).iter().filter(|c| l.side.contains(&c.r)).count();
        self.focus = self.focus.map(|f| f.min(n.saturating_sub(1)));
    }

    /// A control chosen
    fn activate(&mut self, c: &Control) -> Out {
        if !c.enabled {
            return Out::Stay;
        }
        // The name field is only written in: its rows save
        if c.look == Look::Field {
            return Out::Stay;
        }
        match c.cmd {
            Cmd::Man(i) => return Out::Man(i),
            Cmd::OpenGamePlanning => return Out::GamePlanning,
            cmd @ (Cmd::SaveAs | Cmd::Update | Cmd::Save | Cmd::ReplaceSaved | Cmd::OpenList | Cmd::OpenRow(_) | Cmd::UseHere(_)) => return Out::Do(cmd),
            cmd => self.command(cmd),
        }
        Out::Stay
    }

    fn menu_pick(&mut self, row: usize) {
        let Some((at, _)) = self.menu.take() else { return };
        match self.menu_rows().get(row).map(|r| r.0) {
            Some(Cmd::Aim) => {
                self.aim();
                self.put_down(at);
            }
            Some(cmd) => self.command(cmd),
            None => {}
        }
    }

    fn confirm(&mut self, l: &Layout) -> Out {
        if self.help {
            self.help = false;
        } else if self.asking {
            self.command(if self.held.ask_no { Cmd::Cancel } else { Cmd::Agree });
        } else if let Some((_, row)) = self.menu {
            self.menu_pick(row);
        } else if self.carry.is_some() {
            let at = self.aimed();
            self.drop_carried(at);
        } else if let Some(c) = self.focused(l) {
            return self.activate(&c);
        } else if self.mouse.is_none() && self.off_map(l) {
            // The cursor is over a control, or over nothing
            let at = self.cursor;
            return self.click(l, at, Press { at, last: at, under: None, modifiers: Modifiers::NONE, moved: false, on_map: false });
        } else if self.dialog.is_some() || self.solid.look.is_some() {
        } else if self.view.is_some_and(|v| inside(v.rect, self.aimed())) {
            let at = self.aimed();
            let under = self.under_at(at);
            self.act_at(at, under, true);
        }
        Out::Stay
    }

    fn drop_carried(&mut self, at: P) {
        self.held.way.clear();
        self.held.preview = None;
        self.put_down(at);
    }

    fn direction(&mut self, l: &Layout, d: Dir, shift: bool) {
        if self.help {
        } else if self.asking {
            self.held.ask_no = matches!(d, Dir::Right);
        } else if let Some((at, row)) = self.menu {
            let n = self.menu_rows().len();
            let row = match d {
                Dir::Up => (row + n - 1) % n,
                Dir::Down => (row + 1) % n,
                _ => row,
            };
            self.menu = Some((at, row));
        } else if self.focus.is_some() {
            self.move_focus(l, d);
        } else {
            match d {
                Dir::Left if self.solid.look.is_some() => self.look_step(false),
                Dir::Right if self.solid.look.is_some() => self.look_step(true),
                Dir::Up | Dir::Down if self.solid.look.is_some() => {}
                Dir::Up => self.floor_step(true),
                Dir::Down => self.floor_step(false),
                Dir::Left => self.command(if shift { Cmd::First } else { Cmd::Back }),
                Dir::Right => self.command(if shift { Cmd::Last } else { Cmd::Next }),
            }
        }
    }

    fn pad_act(&mut self, l: &Layout, a: Action) -> Out {
        self.mouse = None;
        let deletes = matches!(self.dialog, Some(Dialog::Open { .. })) && matches!(a, Action::X | Action::GiveAll);
        if self.modal() && !(deletes || matches!(a, Action::Confirm | Action::Back | Action::Move(_)) || (a == Action::Help && self.help)) {
            return Out::Stay;
        }
        // A dialog the cursor or the mouse opened: the first press only brings the ring to it
        if self.dialog.is_some() && !self.asking && self.focus.is_none() && matches!(a, Action::Confirm | Action::Move(_)) {
            self.focus = Some(Side::ALL.len());
            self.clamp_focus(l);
            return Out::Stay;
        }
        match a {
            Action::Confirm => return self.confirm(l),
            Action::Back => return self.back(),
            Action::Menu if self.focus.is_none() && !self.off_map(l) => {
                let at = self.cursor;
                self.open_menu(at);
            }
            Action::X | Action::GiveAll => return self.delete(l, true),
            Action::Y => self.orders(l),
            Action::LT => self.trigger(l, true),
            Action::R3 => self.undo(),
            Action::L3 => self.redo(),
            Action::Help => self.help = !self.help,
            Action::Move(d) => self.direction(l, d, false),
            _ => {}
        }
        Out::Stay
    }

    fn undo(&mut self) {
        self.command_stop();
        self.carry = None;
        self.ed.undo();
    }

    fn redo(&mut self) {
        self.command_stop();
        self.carry = None;
        self.ed.redo();
    }

    fn key(&mut self, l: &Layout, key: Key, repeat: bool, m: Modifiers) -> Out {
        let answers = matches!(key, Key::Enter | Key::Escape | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight);
        let deletes = matches!(self.dialog, Some(Dialog::Open { .. })) && matches!(key, Key::R | Key::Delete | Key::Backspace);
        if self.modal() && !(deletes || (answers && !m.ctrl && !m.command) || (key == Key::F1 && self.help)) {
            return Out::Stay;
        }
        if m.ctrl || m.command {
            match key {
                Key::Z => self.undo(),
                Key::Y => self.redo(),
                _ => {}
            }
            return Out::Stay;
        }
        // Moving keys repeat; the rest act once
        let arrow = |k| match k {
            Key::ArrowUp => Some(Dir::Up),
            Key::ArrowDown => Some(Dir::Down),
            Key::ArrowLeft => Some(Dir::Left),
            Key::ArrowRight => Some(Dir::Right),
            _ => None,
        };
        if let Some(d) = arrow(key) {
            self.direction(l, d, m.shift);
            return Out::Stay;
        }
        if repeat {
            return Out::Stay;
        }
        match key {
            Key::Enter if m.shift && self.focus.is_none() && !self.modal() => {
                self.stroke = Some(Vec::new());
                self.held.key_stroke = true;
            }
            Key::Enter => return self.confirm(l),
            Key::Escape => return self.back(),
            Key::R | Key::Delete | Key::Backspace => return self.delete(l, false),
            Key::T => self.orders(l),
            Key::M if self.focus.is_none() => {
                let at = self.aimed();
                self.open_menu(at);
            }
            Key::Z => self.team_step(-1),
            Key::C => self.team_step(1),
            Key::Num1 => self.command(Cmd::Team(0)),
            Key::Num2 => self.command(Cmd::Team(1)),
            Key::Num3 => self.command(Cmd::Team(2)),
            Key::Num4 => self.command(Cmd::Team(3)),
            Key::Space => self.command(Cmd::Play),
            Key::Home => self.fit(),
            Key::L if self.solid.look.is_some() => {
                self.carry = None;
                self.set_solid(true);
            }
            Key::L if self.focus.is_none() => self.look_from(),
            Key::V => self.set_solid(!self.solid.want),
            Key::End => self.centre(),
            Key::F1 => self.help = !self.help,
            _ => {}
        }
        Out::Stay
    }

    /// Centre on the chosen point; a second press turns the map back to the mission's first turn
    fn centre(&mut self) {
        let first = self.map().map(|m| m.camera.yaw);
        if self.held.centred {
            if let (Some(v), Some(yaw)) = (&mut self.view, first) {
                v.yaw = yaw;
            }
        }
        self.command(Cmd::Centre);
        self.held.centred = true;
    }

    /// The sticks, the triggers and the keys held
    fn holds(&mut self, l: &Layout, f: &Frame) {
        let pad = f.pad.clone().unwrap_or_default();
        let key = |k| f.down.contains(&k) && !f.modifiers.ctrl && !f.modifiers.command;
        let axis = |less, more| f32::from(u8::from(key(more))) - f32::from(u8::from(key(less)));
        let cfg = crate::pad::MapperCfg::default();
        let dead = cfg.move_dead_zone;
        // The left stick, or W A S D, moves the cursor
        let mut stick = [axis(Key::A, Key::D), axis(Key::W, Key::S)];
        if pad.lx.hypot(pad.ly) > dead {
            stick = [pad.lx, pad.ly];
            self.mouse = None;
        } else if stick != [0.0; 2] {
            self.mouse = None;
        }
        // View switches flat and 3D when it is let go, unless the stick moved while it was down
        let view = pad.buttons & Btn::Back.bit() != 0;
        let moved = pad.rx.abs().max(pad.ry.abs()) > dead;
        match (self.held.view, view) {
            (None, true) if !self.modal() => self.held.view = Some(moved),
            (Some(was), true) => self.held.view = Some(was || moved),
            (Some(false), false) => {
                self.held.view = None;
                self.set_solid(!self.solid.want);
            }
            (_, false) => self.held.view = None,
            (None, true) => {}
        }
        if self.solid.look.is_none() {
            self.tilt_by(axis(Key::OpenBracket, Key::CloseBracket) * TILT_RATE * f.dt);
        }
        // The right stick's stronger way: zoom or turn, never both
        let (mut zoom, mut turn) = (axis(Key::PageUp, Key::PageDown), axis(Key::Comma, Key::Period));
        if view && pad.ry.abs() > dead {
            // Up tilts further from straight down
            if self.solid.look.is_some() {
                self.look_zoom((pad.ry * f.dt).exp());
            } else {
                self.tilt_by(-pad.ry.signum() * TILT_RATE * f.dt);
            }
        } else if !view && pad.rx.abs().max(pad.ry.abs()) > dead {
            if pad.rx.abs() > pad.ry.abs() {
                turn = pad.rx.signum();
            } else {
                zoom = pad.ry.signum();
            }
            self.mouse = None;
        }
        self.held.turn = if turn == 0.0 { 0.0 } else { self.held.turn + f.dt };
        self.held.zoom = if zoom == 0.0 { 0.0 } else { self.held.zoom + f.dt };
        let (at, turn_held, zoom_held) = (self.aimed(), self.held.turn, self.held.zoom);
        let free = self.focus.is_none() && self.menu.is_none() && !self.asking;
        let in_hand = self.carry.is_some() || self.stroke.is_some();
        let off = self.mouse.is_none() && self.off_map(l);
        if self.solid.look.is_some() {
            // Sticks and keys look about; the triggers and the d-pad hold nothing here but the points
            let both = [if !view && pad.rx.abs() > dead { pad.rx } else { axis(Key::A, Key::D) }, if !view && pad.ry.abs() > dead { pad.ry } else { axis(Key::S, Key::W) }];
            if free {
                self.look_about(both[0] * LOOK_TURN * f.dt, both[1] * LOOK_TURN * f.dt);
            }
            let zoom = axis(Key::PageUp, Key::PageDown);
            if zoom != 0.0 {
                self.look_zoom((zoom * f.dt).exp());
            }
            return;
        }
        if let Some(v) = &mut self.view {
            if free && stick != [0.0; 2] {
                let [x, y] = v.cursor_step(self.cursor, stick, f.dt);
                // With something in hand it stays on the map, else it goes over the whole page
                let (right, bottom) = if in_hand { (l.map.right(), l.map.bottom()) } else { (l.side.right(), l.board.bottom()) };
                self.cursor = [x.clamp(l.map.x, right), y.clamp(l.map.y, bottom)];
            }
            if turn != 0.0 {
                v.turn_step(turn_held, turn > 0.0, f.dt);
            }
            if zoom != 0.0 {
                v.zoom_step(at, zoom_held, zoom < 0.0, f.dt);
            }
        }
        if zoom != 0.0 {
            self.zoom_is_his();
        }
        // RT: a press with nothing drawn is the next team, or the side column's next page; held, it draws while the
        // cursor moves
        let rt = pad.rt >= 0.5 || pad.buttons & Btn::RTrigger.bit() != 0;
        match (self.held.rt, rt) {
            (None, true) => self.held.rt = Some(0.0),
            (Some(t), true) => {
                self.held.rt = Some(t + f.dt);
                if t + f.dt >= TAP && self.stroke.is_none() && free && !off {
                    self.carry = None;
                    self.stroke = Some(Vec::new());
                }
            }
            (Some(t), false) => {
                self.held.rt = None;
                let drew = self.stroke.as_ref().is_some_and(|s| s.len() > 1);
                if t < TAP || !drew {
                    self.stroke = None;
                    self.trigger(l, false);
                } else if !self.held.key_stroke {
                    self.end_stroke();
                }
            }
            (None, false) => {}
        }
        if self.held.key_stroke && !f.down.contains(&Key::Enter) {
            self.held.key_stroke = false;
            self.end_stroke();
        }
        // The d-pad held left or right plays the route, a point at a time
        let way = if pad.buttons & Btn::DRight.bit() != 0 { 1 } else if pad.buttons & Btn::DLeft.bit() != 0 { -1 } else { 0 };
        if way == 0 || !free {
            self.held.dpad = 0.0;
        } else {
            self.held.dpad += f.dt;
            if self.held.dpad >= PLAY_STEP {
                self.held.dpad -= PLAY_STEP;
                self.command(if way > 0 { Cmd::Next } else { Cmd::Back });
            }
        }
    }

    /// The stroke takes the floor under the cursor
    fn draw_stroke(&mut self) {
        let Some(v) = self.view else { return };
        let at = self.aimed();
        let Some(spot) = self.spot_under(at) else { return };
        let Some(stroke) = &mut self.stroke else { return };
        let far = stroke.last().is_none_or(|last: &V3| {
            let s = v.screen_of(*last);
            (s[0] - at[0]).hypot(s[1] - at[1]) >= STROKE_STEP * v.u
        });
        if far {
            stroke.push(spot);
        }
    }

    fn end_stroke(&mut self) {
        if let Some(stroke) = self.stroke.take() {
            if stroke.len() > 1 {
                self.change(Change::Draw { stroke });
            }
        }
    }

    fn mouse(&mut self, l: &Layout, f: &Frame) -> Out {
        let Some(at) = f.pointer else { return Out::Stay };
        if f.pressed || f.right_pressed || f.wheel != 0.0 || self.held.press.is_some() {
            self.mouse = Some(at);
        }
        if self.mouse.is_some() || f.events.iter().any(|e| matches!(e, Event::PointerMoved(_))) {
            self.mouse = Some(at);
        }
        let on_map = inside(l.map, at) && !self.floor_boxes(l).iter().any(|b| inside(b.0, at)) && !self.view_boxes(l).iter().any(|b| inside(b.0, at)) && self.dialog.is_none() && !self.asking && !self.help;
        if f.right_pressed && matches!(self.dialog, Some(Dialog::Open { .. })) {
            let row = self.controls(l).into_iter().find(|c| inside(c.r, at)).map(|c| c.cmd);
            if let Some(Cmd::OpenRow(i)) = row {
                return Out::Do(Cmd::DeleteSaved(i));
            }
        }
        if f.right_pressed && on_map {
            self.focus = None;
            self.open_menu(at);
        }
        if f.wheel != 0.0 && inside(l.side, at) {
            self.controls(l);
            let span = self.span.get();
            let last = span.total.saturating_sub(span.room);
            let from = self.scroll.min(last);
            self.scroll = if f.wheel > 0.0 { from.saturating_sub(1) } else { (from + 1).min(last) };
        }
        if self.solid.look.is_some() && on_map && self.menu.is_none() {
            if f.right_pressed {
                self.back();
                return Out::Stay;
            }
            if f.wheel != 0.0 {
                self.look_zoom(if f.wheel > 0.0 { 1.0 / WHEEL_ZOOM } else { WHEEL_ZOOM });
                return Out::Stay;
            }
        }
        if f.wheel != 0.0 && on_map {
            if f.modifiers.ctrl || f.modifiers.command {
                self.floor_step(f.wheel > 0.0);
            } else if let Some(v) = &mut self.view {
                let by = if f.wheel > 0.0 { WHEEL_ZOOM } else { 1.0 / WHEEL_ZOOM };
                v.zoom_about(at, v.ppu * by);
                self.zoom_is_his();
            }
        }
        // The middle button drags the 3D view's turn and tilt
        if f.middle && on_map && self.view.is_some_and(|v| v.pitch > 0.0) {
            if let Some(was) = self.held.middle.replace(at) {
                self.turn_and_tilt([at[0] - was[0], at[1] - was[1]]);
            }
        } else {
            self.held.middle = None;
        }
        if f.pressed {
            let under = if on_map { self.under_at(at) } else { None };
            self.held.press = Some(Press { at, last: at, under, modifiers: f.modifiers, moved: false, on_map: on_map && self.menu.is_none() });
        }
        let Some(mut press) = self.held.press else { return Out::Stay };
        let was = press.last;
        press.last = at;
        let first = !press.moved && (at[0] - press.at[0]).hypot(at[1] - press.at[1]) >= CLICK * l.u.max(1.0);
        press.moved |= first;
        if self.solid.look.is_some() && press.moved && press.on_map {
            self.look_about((at[0] - was[0]) * LOOK_DRAG, (was[1] - at[1]) * LOOK_DRAG);
        }
        if press.moved && press.on_map && self.solid.look.is_none() {
            if press.modifiers.ctrl || press.modifiers.command {
                if first {
                    self.stroke = Some(Vec::new());
                    let start = press.at;
                    let now = self.mouse.replace(start);
                    self.draw_stroke();
                    self.mouse = now;
                }
            } else if press.modifiers.shift && self.view.is_some_and(|v| v.pitch > 0.0) {
                let by = [at[0] - was[0], at[1] - was[1]];
                self.turn_and_tilt(by);
            } else if press.modifiers.shift {
                if let Some(v) = &mut self.view {
                    let mid = [v.rect.x + v.rect.w / 2.0, v.rect.y + v.rect.h / 2.0];
                    let angle = |p: P| (p[1] - mid[1]).atan2(p[0] - mid[0]);
                    v.turn_about(mid, angle(at) - angle(was));
                }
            } else {
                match press.under {
                    Some(Under::Point(k)) if first => {
                        self.ed.choose(k);
                        self.carry = Some(Carry { k, aim: false, kind: None });
                    }
                    Some(Under::Aim(k)) if first => self.carry = Some(Carry { k, aim: true, kind: None }),
                    Some(Under::Point(_) | Under::Aim(_) | Under::Leg(_)) => {}
                    _ => {
                        if let Some(v) = &mut self.view {
                            let from = if first { press.at } else { was };
                            v.drag([at[0] - from[0], at[1] - from[1]]);
                        }
                    }
                }
            }
        }
        self.held.press = Some(press);
        if !f.released {
            return Out::Stay;
        }
        self.held.press = None;
        if press.moved {
            if self.stroke.is_some() {
                self.end_stroke();
            } else if self.carry.is_some() {
                self.drop_carried(at);
            } else if let (Some(Under::Leg(k)), true) = (press.under, press.on_map) {
                self.place(at, Some(k));
            }
            return Out::Stay;
        }
        self.click(l, at, press)
    }

    /// A drag's sideways turns the 3D view, its up and down tilts it
    fn turn_and_tilt(&mut self, by: P) {
        if let Some(v) = &mut self.view {
            let mid = [v.rect.x + v.rect.w / 2.0, v.rect.y + v.rect.h / 2.0];
            v.turn_about(mid, by[0] * DRAG_TURN);
        }
        self.tilt_by(-by[1] * DRAG_TURN);
    }

    fn click(&mut self, l: &Layout, at: P, press: Press) -> Out {
        if self.help {
            self.help = false;
            return Out::Stay;
        }
        if self.asking {
            let [yes, no] = ask_boxes(l);
            if inside(yes, at) {
                self.command(Cmd::Agree);
            } else if inside(no, at) {
                self.command(Cmd::Cancel);
            }
            return Out::Stay;
        }
        if self.menu.is_some() {
            match menu_boxes(self, l).iter().position(|r| inside(*r, at)) {
                Some(row) => self.menu_pick(row),
                None => self.menu = None,
            }
            return Out::Stay;
        }
        // The later of two controls lies over the earlier; with a dialog open only its own rows are there
        let dialog = self.dialog.is_some();
        if let Some(c) = self.controls(l).into_iter().find(|c| inside(c.r, at) && (!dialog || (l.side.contains(&c.r) && c.look != Look::Tab))) {
            self.focus = None;
            if c.look == Look::Field {
                self.caret_to(at[0]);
            }
            return self.activate(&c);
        }
        if press.on_map && inside(l.map, at) {
            self.focus = None;
            if self.carry.is_some() {
                self.drop_carried(at);
            } else if self.solid.look.is_none() {
                self.act_at(at, press.under, false);
            }
        }
        Out::Stay
    }

    /// Ask the way to the carried point's new spot, to show it while it moves
    fn preview(&mut self) {
        let carried = self.carry.filter(|c| !c.aim && c.k > 0 && self.ed.waiting().is_none());
        let (Some(c), Some(v)) = (carried, self.view) else { return };
        let at = self.aimed();
        if self.held.preview.is_some_and(|p| (p.1[0] - at[0]).hypot(p.1[1] - at[1]) < STROKE_STEP * v.u) {
            return;
        }
        let Some(to) = self.spot_under(at) else { return };
        let Some(from) = self.ed.placed(self.ed.team).get(c.k - 1).map(|p| p.at) else { return };
        self.held.previews += 1;
        let id = PREVIEW + self.held.previews;
        self.held.preview = Some((id, at));
        self.ask(Request::Leg { id, from, to });
    }

    /// An answer that is only for showing; true when it was one
    pub(super) fn previewed(&mut self, a: &Answer) -> bool {
        let Answer::Leg { id, result } = a else { return false };
        if *id < PREVIEW {
            return false;
        }
        let from = self.carry.filter(|c| c.k > 0).and_then(|c| self.ed.placed(self.ed.team).get(c.k - 1).map(|p| p.at));
        if let (Some(from), Ok(leg), true) = (from, result, self.held.preview.is_some_and(|p| p.0 == *id)) {
            self.held.way = [vec![from], leg.way.clone(), vec![leg.to]].concat();
        }
        true
    }

    /// Work a frame's input
    /// The keys while a plan's name is typed: they write it, and do nothing else
    fn type_name(&mut self, l: &Layout, e: &Event) -> Out {
        let Some(Dialog::SaveAs { name, caret, all }) = &mut self.dialog else { return Out::Stay };
        match e {
            Event::Key { key: Key::Enter, pressed: true, repeat: false, .. } => {
                // On another row it presses that row; in the field, or nowhere, it saves
                let other = self.focused(l).is_some_and(|c| c.look != Look::Field);
                return if other || self.help || self.asking || self.menu.is_some() { self.confirm(l) } else { Out::Do(Cmd::Save) };
            }
            Event::Key { key: Key::Escape, pressed: true, .. } => return self.back(),
            Event::Key { key: Key::ArrowUp, pressed: true, .. } => self.direction(l, Dir::Up, false),
            Event::Key { key: Key::ArrowDown, pressed: true, .. } => self.direction(l, Dir::Down, false),
            _ => edit_name(name, caret, all, e),
        }
        Out::Stay
    }

    /// Puts the name field's caret at the letter edge nearest `x`
    fn caret_to(&mut self, x: f32) {
        let near = self.name_edges.borrow().iter().enumerate().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|e| e.0);
        if let (Some(Dialog::SaveAs { name, caret, all }), Some(k)) = (&mut self.dialog, near) {
            (*caret, *all) = (k.min(name.chars().count()), false);
        }
    }

    /// Whether the keyboard is writing a plan's name
    pub fn typing_name(&self) -> bool {
        matches!(self.dialog, Some(Dialog::SaveAs { .. }))
    }

    pub fn input(&mut self, l: &Layout, f: &Frame) -> Out {
        let mut out = Out::Stay;
        let mut keep = |o: Out| {
            if o != Out::Stay {
                out = o;
            }
        };
        for &a in &f.acts {
            keep(self.pad_act(l, a));
        }
        if self.typing_name() {
            for e in &f.events {
                keep(self.type_name(l, e));
            }
            keep(self.mouse(l, f));
            return out;
        }
        for e in &f.events {
            if let Event::Key { key, pressed: true, repeat, modifiers, .. } = e {
                if *key != Key::End {
                    self.held.centred = false;
                }
                keep(self.key(l, *key, *repeat, *modifiers));
            }
        }
        keep(self.mouse(l, f));
        if self.modal() {
            // Nothing held moves what is behind
            (self.held.rt, self.held.dpad, self.playing, self.stroke) = (None, 0.0, None, None);
            return out;
        }
        self.holds(l, f);
        if self.stroke.is_some() && self.held.press.is_none_or(|p| p.moved) {
            self.draw_stroke();
        }
        self.preview();
        self.play_step(f.dt);
        out
    }
}

/// The start of the word before letter `i`
fn word_left(c: &[char], mut i: usize) -> usize {
    while i > 0 && c[i - 1].is_whitespace() {
        i -= 1;
    }
    while i > 0 && !c[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

/// The end of the word after letter `i`
fn word_right(c: &[char], mut i: usize) -> usize {
    while i < c.len() && c[i].is_whitespace() {
        i += 1;
    }
    while i < c.len() && !c[i].is_whitespace() {
        i += 1;
    }
    i
}

/// One event of a one-line text field: typing, pasting and the editing keys. Places are letters, not bytes
fn edit_name(name: &mut String, caret: &mut usize, all: &mut bool, e: &Event) {
    let mut c: Vec<char> = name.chars().collect();
    *caret = (*caret).min(c.len());
    match e {
        Event::Text(text) | Event::Paste(text) => {
            let new: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
            if new.is_empty() {
                return;
            }
            if std::mem::take(all) {
                c.clear();
                *caret = 0;
            }
            for ch in new.into_iter().take(super::launch_plan::MOST_NAME.saturating_sub(c.len())) {
                c.insert(*caret, ch);
                *caret += 1;
            }
        }
        Event::Key { key, pressed: true, modifiers, .. } => {
            let word = modifiers.ctrl || modifiers.command;
            match key {
                Key::A if word => *all = true,
                Key::Backspace | Key::Delete if *all => {
                    c.clear();
                    (*caret, *all) = (0, false);
                }
                Key::Backspace => {
                    let from = if word { word_left(&c, *caret) } else { caret.saturating_sub(1) };
                    c.drain(from..*caret);
                    *caret = from;
                }
                Key::Delete if *caret < c.len() => {
                    c.remove(*caret);
                }
                // A move lets a selection go, to the end it moves towards
                Key::ArrowLeft => {
                    *caret = if std::mem::take(all) { 0 } else if word { word_left(&c, *caret) } else { caret.saturating_sub(1) };
                }
                Key::ArrowRight => {
                    *caret = if std::mem::take(all) { c.len() } else if word { word_right(&c, *caret) } else { (*caret + 1).min(c.len()) };
                }
                Key::Home => (*caret, *all) = (0, false),
                Key::End => (*caret, *all) = (c.len(), false),
                _ => {}
            }
        }
        _ => {}
    }
    *name = c.into_iter().collect();
}

pub(super) fn inside(r: R, p: P) -> bool {
    p[0] >= r.x && p[0] < r.right() && p[1] >= r.y && p[1] < r.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::plan_layout::layout;
    use crate::launcher::plan_page::tests::page;

    fn l() -> Layout {
        layout(1920.0, 1080.0, 4, 0, 4)
    }

    fn key(k: Key, m: Modifiers) -> Frame {
        Frame { events: vec![Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m }], down: vec![k], modifiers: m, dt: 0.016, ..Frame::default() }
    }

    fn pad(a: Action) -> Frame {
        Frame { acts: vec![a], dt: 0.016, ..Frame::default() }
    }

    fn state(buttons: &[Btn], dt: f32) -> Frame {
        Frame { pad: Some(PadState { buttons: buttons.iter().fold(0, |a, b| a | b.bit()), ..PadState::default() }), dt, ..Frame::default() }
    }

    /// A click on the middle of the control that does `cmd`
    fn click(p: &mut PlanPage, cmd: Cmd) -> Out {
        let c = p.controls(&l()).into_iter().find(|c| c.cmd == cmd).unwrap_or_else(|| panic!("no control for {cmd:?}"));
        let at = [c.r.x + c.r.w / 2.0, c.r.y + c.r.h / 2.0];
        p.input(&l(), &Frame { pointer: Some(at), pressed: true, ..Frame::default() });
        p.input(&l(), &Frame { pointer: Some(at), released: true, ..Frame::default() })
    }

    #[test]
    fn keys_step_points_and_teams_and_undo() {
        let mut p = page();
        p.input(&l(), &key(Key::ArrowRight, Modifiers::NONE));
        assert_eq!(p.ed.chosen(), Some(1));
        p.input(&l(), &key(Key::ArrowRight, Modifiers::SHIFT));
        assert_eq!(p.ed.chosen(), Some(2));
        p.input(&l(), &key(Key::ArrowLeft, Modifiers::SHIFT));
        assert_eq!(p.ed.chosen(), Some(0));
        p.input(&l(), &key(Key::C, Modifiers::NONE));
        assert_eq!(p.ed.team, 1);
        p.input(&l(), &key(Key::Z, Modifiers::NONE));
        p.input(&l(), &key(Key::Num4, Modifiers::NONE));
        assert_eq!(p.ed.team, 3);
        p.input(&l(), &key(Key::Num1, Modifiers::NONE));
        p.command(Cmd::Mode(2));
        let before = p.ed.doc.clone();
        p.input(&l(), &key(Key::Z, Modifiers::CTRL));
        assert_ne!(p.ed.doc, before);
        p.input(&l(), &key(Key::Y, Modifiers::CTRL));
        assert_eq!(p.ed.doc, before);
    }

    #[test]
    fn the_pad_changes_team_with_the_triggers_and_undoes_with_the_stick_clicks() {
        let mut p = page();
        p.input(&l(), &pad(Action::LT));
        assert_eq!(p.ed.team, 3);
        p.input(&l(), &state(&[Btn::RTrigger], 0.1));
        assert_eq!(p.ed.team, 3, "RT waits: a tap or a drawing");
        p.input(&l(), &state(&[], 0.1));
        assert_eq!(p.ed.team, 0, "a short press is the next team");
        p.input(&l(), &state(&[Btn::RTrigger], 0.0));
        p.input(&l(), &state(&[Btn::RTrigger], 0.5));
        p.input(&l(), &state(&[], 0.1));
        assert_eq!(p.ed.team, 1, "a slow press with nothing drawn is the next team too");
        p.command(Cmd::Mode(2));
        let before = p.ed.doc.clone();
        p.input(&l(), &pad(Action::R3));
        assert_ne!(p.ed.doc, before);
        p.input(&l(), &pad(Action::L3));
        assert_eq!(p.ed.doc, before);
    }

    #[test]
    fn x_deletes_the_point_under_the_pads_cursor() {
        let mut p = tiered();
        p.ed.choose(0);
        let keep: Vec<_> = p.ed.placed(0).iter().map(|q| q.at).collect();
        p.cursor = screen(&p, [keep[1][0], keep[1][2]]);
        assert_eq!(p.hover(), Some(Under::Point(1)));
        p.input(&l(), &pad(Action::X));
        work(&mut p, |p| p.ed.waiting().is_none());
        let left: Vec<_> = p.ed.placed(0).iter().map(|q| q.at).collect();
        assert_eq!(left, [keep[0], keep[2]]);
    }

    fn stick(x: f32, y: f32, dt: f32) -> Frame {
        Frame { pad: Some(PadState { lx: x, ly: y, ..PadState::default() }), dt, ..Frame::default() }
    }

    fn middle_of(p: &PlanPage, cmd: Cmd) -> P {
        let r = p.controls(&l()).into_iter().find(|c| c.cmd == cmd).unwrap().r;
        [r.x + r.w / 2.0, r.y + r.h / 2.0]
    }

    #[test]
    fn the_pads_cursor_leaves_the_map_at_the_levels_edge_and_stays_on_the_page() {
        let mut p = tiered();
        p.view = None;
        p.view_over(&l());
        assert_eq!(p.view.unwrap().level, Some(([-500.0, -500.0], [2500.0, 500.0])));
        for _ in 0..600 {
            p.input(&l(), &stick(1.0, 0.0, 0.05));
        }
        assert_eq!(p.cursor[0], l().side.right());
        for _ in 0..600 {
            p.input(&l(), &stick(0.0, 1.0, 0.05));
        }
        assert_eq!(p.cursor[1], l().board.bottom());
        // With a point in hand it stays on the map
        p.cursor = [l().map.x + 10.0, l().map.y + 10.0];
        p.carry = Some(Carry { k: 1, aim: false, kind: None });
        for _ in 0..600 {
            p.input(&l(), &stick(1.0, 0.0, 0.05));
        }
        assert!(p.cursor[0] <= l().map.right(), "{:?}", p.cursor);
    }

    #[test]
    fn a_works_the_control_under_the_pads_cursor() {
        let mut p = tiered();
        let before = p.ed.doc.clone();
        p.cursor = middle_of(&p, Cmd::Side(Side::Recon));
        p.input(&l(), &pad(Action::Confirm));
        assert_eq!((p.side, p.focus), (Side::Recon, None));
        p.cursor = middle_of(&p, Cmd::Team(2));
        p.input(&l(), &pad(Action::Confirm));
        assert_eq!(p.ed.team, 2);
        let (r, floor) = p.floor_boxes(&l()).into_iter().find(|b| b.1 != p.ed.floor).unwrap();
        p.cursor = [r.x + r.w / 2.0, r.y + r.h / 2.0];
        p.input(&l(), &pad(Action::Confirm));
        assert_eq!(p.ed.floor, floor);
        // Between the boxes neither A, X nor a held A does anything
        p.ed.choose_team(0);
        p.ed.choose(1);
        p.cursor = [(l().map.right() + l().side.x) / 2.0, l().side.y + 10.0];
        for a in [Action::Confirm, Action::X, Action::Menu] {
            p.input(&l(), &pad(a));
        }
        assert!(p.menu.is_none() && p.ed.waiting().is_none());
        assert_eq!(p.ed.doc, before);
    }

    #[test]
    fn a_dialog_opened_from_the_cursor_takes_the_ring_at_the_first_press() {
        let mut p = tiered();
        p.dialog = Some(Dialog::Open { rows: Vec::new() });
        p.focus = None;
        let floor = p.ed.floor;
        p.input(&l(), &pad(Action::Move(Dir::Up)));
        assert!(p.focus.is_some());
        assert_eq!(p.ed.floor, floor);
    }

    #[test]
    fn the_triggers_turn_the_side_columns_pages_while_the_ring_or_the_cursor_is_there() {
        let mut p = tiered();
        p.input(&l(), &pad(Action::Y));
        p.input(&l(), &pad(Action::LT));
        assert_eq!((p.side, p.ed.team), (Side::Plan, 0));
        p.input(&l(), &state(&[Btn::RTrigger], 0.1));
        p.input(&l(), &state(&[], 0.1));
        assert_eq!((p.side, p.ed.team), (Side::Point, 0));
        assert!(p.focus.is_some());
        p.focus = None;
        p.cursor = middle_of(&p, Cmd::Side(Side::Recon));
        p.input(&l(), &pad(Action::LT));
        assert_eq!((p.side, p.ed.team), (Side::Plan, 0));
        // A menu or a question open: nothing behind it turns
        p.asking = true;
        p.input(&l(), &pad(Action::LT));
        assert_eq!((p.side, p.ed.team), (Side::Plan, 0));
    }

    #[test]
    fn the_page_is_on_a_list_in_its_side_column_menus_and_questions() {
        let mut p = page();
        assert!(!p.on_list());
        p.input(&l(), &pad(Action::Y));
        assert!(p.on_list(), "the side column");
        p.input(&l(), &pad(Action::Back));
        assert!(!p.on_list());
        p.menu = Some(([100.0, 200.0], 0));
        assert!(p.on_list(), "a menu");
    }

    #[test]
    fn the_dpad_held_plays_the_route_a_point_a_second() {
        let mut p = page();
        p.input(&l(), &state(&[Btn::DRight], 0.5));
        assert_eq!(p.ed.chosen(), Some(0));
        p.input(&l(), &state(&[Btn::DRight], 0.6));
        assert_eq!(p.ed.chosen(), Some(1));
        p.input(&l(), &state(&[Btn::DRight], 1.0));
        assert_eq!(p.ed.chosen(), Some(2));
    }

    #[test]
    fn the_pad_goes_into_the_side_column_chooses_there_and_comes_back() {
        let mut p = page();
        p.input(&l(), &pad(Action::Y));
        assert_eq!(p.focused(&l()).unwrap().cmd, Cmd::Mode(0));
        p.input(&l(), &pad(Action::Move(Dir::Right)));
        p.input(&l(), &pad(Action::Confirm));
        assert_eq!(p.ed.plain().unwrap().mode, crate::plan::steps::RoeMode::SilentEngage);
        p.input(&l(), &pad(Action::Y));
        assert_eq!(p.side, Side::Team);
        assert_eq!(p.input(&l(), &pad(Action::Confirm)), Out::Man(0));
        assert_eq!(p.input(&l(), &pad(Action::Back)), Out::Stay, "out of the side column");
        assert_eq!(p.focus, None);
        assert_eq!(p.input(&l(), &pad(Action::Back)), Out::Back, "then to GEAR");
    }

    #[test]
    fn esc_leaves_one_level_at_a_time() {
        let mut p = page();
        p.input(&l(), &key(Key::F1, Modifiers::NONE));
        assert!(p.help);
        assert_eq!(p.input(&l(), &key(Key::Escape, Modifiers::NONE)), Out::Stay);
        p.input(&l(), &key(Key::T, Modifiers::NONE));
        assert!(p.focus.is_some());
        assert_eq!(p.input(&l(), &key(Key::Escape, Modifiers::NONE)), Out::Stay);
        assert_eq!(p.input(&l(), &key(Key::Escape, Modifiers::NONE)), Out::Back);
    }

    #[test]
    fn the_mouse_works_the_tabs_the_board_and_the_question() {
        let mut p = page();
        click(&mut p, Cmd::Side(Side::Recon));
        assert_eq!(p.side, Side::Recon);
        click(&mut p, Cmd::Side(Side::Point));
        click(&mut p, Cmd::Last);
        assert_eq!(p.ed.chosen(), Some(2));
        click(&mut p, Cmd::Team(1));
        assert_eq!(p.ed.team, 1);
        click(&mut p, Cmd::Eye(1));
        assert!(!p.shown_team[1]);
        click(&mut p, Cmd::Team(0));
        p.ed.doc.odd = 1;
        click(&mut p, Cmd::Mode(2));
        assert!(p.asking);
        let [yes, _] = ask_boxes(&l());
        let at = [yes.x + 2.0, yes.y + 2.0];
        p.input(&l(), &Frame { pointer: Some(at), pressed: true, ..Frame::default() });
        p.input(&l(), &Frame { pointer: Some(at), released: true, ..Frame::default() });
        assert!(!p.asking);
        assert_eq!(p.ed.plain().unwrap().mode, crate::plan::steps::RoeMode::Recon);
    }

    #[test]
    fn the_menu_is_worked_by_the_dpad_and_its_rows_act() {
        let mut p = page();
        p.menu = Some(([100.0, 200.0], 0));
        let last = p.menu_rows().iter().position(|r| r.0 == Cmd::Last).unwrap();
        for _ in 0..last {
            p.input(&l(), &pad(Action::Move(Dir::Down)));
        }
        p.input(&l(), &pad(Action::Confirm));
        assert_eq!((p.menu, p.ed.chosen()), (None, Some(2)));
    }

    #[test]
    fn keys_play_the_route_and_open_no_menu_from_the_side_column() {
        let mut p = page();
        p.input(&l(), &key(Key::Space, Modifiers::NONE));
        assert!(p.playing.is_some());
        assert_eq!(p.ed.chosen(), Some(1), "at once");
        p.input(&l(), &Frame { dt: PLAY_STEP + 0.01, ..Frame::default() });
        assert_eq!(p.ed.chosen(), Some(2));
        p.input(&l(), &key(Key::T, Modifiers::NONE));
        p.input(&l(), &key(Key::M, Modifiers::NONE));
        assert_eq!(p.menu, None);
    }

    /// The dialogs of the tab, each open on a page with an edit to undo
    fn dialogs() -> Vec<PlanPage> {
        let rows = vec![Saved { name: "a".into(), when: String::new(), path: "a.pln".into() }];
        [Some(Dialog::save_as("a".into())), Some(Dialog::Replace { name: "a".into() }), Some(Dialog::Open { rows }), None].into_iter().map(|d| {
            let mut p = page();
            p.command(Cmd::Mode(2));
            p.command(Cmd::Next);
            match d {
                Some(d) => p.ask_on_side(d, 0),
                // The question before a first edit
                None => p.asking = true,
            }
            p
        }).collect()
    }

    #[test]
    fn a_dialog_owns_every_key_button_and_click() {
        let keys = [Key::Delete, Key::R, Key::Space, Key::C, Key::Z, Key::Num2, Key::T, Key::M, Key::Home, Key::End, Key::F1];
        let pads = [Action::X, Action::Y, Action::Start, Action::LT, Action::R3, Action::L3, Action::Help, Action::Menu, Action::GiveAll];
        for (n, mut p) in dialogs().into_iter().enumerate() {
            let was = (p.ed.doc.clone(), p.ed.team, p.ed.point, p.ed.floor, p.side, p.dialog.clone(), p.asking);
            let mut frames: Vec<(String, Frame)> = keys.iter().map(|&k| (format!("{k:?}"), key(k, Modifiers::NONE))).collect();
            frames.push(("undo".into(), key(Key::Z, Modifiers::CTRL)));
            frames.extend(pads.iter().map(|&a| (format!("{a:?}"), pad(a))));
            frames.push(("RT down".into(), state(&[Btn::RTrigger], 0.1)));
            frames.push(("RT up".into(), state(&[], 0.1)));
            // A click on the board, on the map and on another tab of the side column
            let outside: Vec<[f32; 2]> = [Cmd::Team(1), Cmd::Side(Side::Point), Cmd::Next].iter().map(|&c| {
                let c = p.controls(&l()).into_iter().find(|x| x.cmd == c).unwrap();
                [c.r.x + c.r.w / 2.0, c.r.y + c.r.h / 2.0]
            }).chain([[l().map.x + l().map.w / 2.0, l().map.y + l().map.h / 2.0]]).collect();
            for at in outside {
                frames.push((format!("press {at:?}"), Frame { pointer: Some(at), pressed: true, ..Frame::default() }));
                frames.push((format!("release {at:?}"), Frame { pointer: Some(at), released: true, ..Frame::default() }));
                frames.push((format!("right {at:?}"), Frame { pointer: Some(at), right_pressed: true, ..Frame::default() }));
            }
            for (what, f) in frames {
                // The name field's editing keys work on the name
                if p.typing_name() && matches!(what.as_str(), "Delete" | "Home" | "End") {
                    continue;
                }
                // Delete on a row of the saved plans' list asks for that plan's deletion, and changes nothing by itself
                let out = p.input(&l(), &f);
                if !matches!((&p.dialog, &out), (Some(Dialog::Open { .. }), Out::Do(Cmd::DeleteSaved(_)))) {
                    assert_eq!(out, Out::Stay, "dialog {n}: {what}");
                }
                let now = (p.ed.doc.clone(), p.ed.team, p.ed.point, p.ed.floor, p.side, p.dialog.clone(), p.asking);
                assert!(now == was, "dialog {n}: {what}: team {} {:?} {:?}", now.1, now.4, now.5);
                assert!(p.menu.is_none() && !p.help && p.playing.is_none() && p.carry.is_none() && p.stroke.is_none(), "dialog {n}: {what}");
            }
            // The ring stays on the dialog's own rows
            for d in [Dir::Up, Dir::Up, Dir::Up, Dir::Up, Dir::Left, Dir::Right] {
                p.input(&l(), &pad(Action::Move(d)));
                assert_eq!((p.side, p.ed.team), (was.4, was.1));
                if p.dialog.is_some() {
                    let side: Vec<Control> = p.controls(&l()).into_iter().filter(|c| l().side.contains(&c.r)).collect();
                    assert_ne!(side[p.focus.unwrap()].look, Look::Tab, "dialog {n}");
                }
            }
            p.input(&l(), &pad(Action::Back));
            assert!(p.dialog.is_none() && !p.asking, "dialog {n}: B closes it");
        }
    }

    fn name_of(p: &PlanPage) -> String {
        let Some(Dialog::SaveAs { name, .. }) = &p.dialog else { panic!("no name field: {:?}", p.dialog) };
        name.clone()
    }

    fn naming(name: &str) -> PlanPage {
        let mut p = page();
        p.ask_on_side(Dialog::save_as(name.to_string()), 1);
        p
    }

    fn send(p: &mut PlanPage, events: Vec<Event>) -> Out {
        p.input(&l(), &Frame { events, dt: 0.016, ..Frame::default() })
    }

    fn typed(p: &mut PlanPage, text: &str) {
        send(p, vec![Event::Text(text.into())]);
    }

    fn press(p: &mut PlanPage, k: Key, ctrl: bool) -> Out {
        let m = Modifiers { ctrl, command: ctrl, ..Modifiers::NONE };
        send(p, vec![Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m }])
    }

    #[test]
    fn typing_goes_in_at_the_caret_and_never_clears_the_name() {
        let mut p = naming("Night 2");
        typed(&mut p, "b");
        assert_eq!(name_of(&p), "Night 2b");
        press(&mut p, Key::Backspace, false);
        for _ in 0..3 {
            press(&mut p, Key::ArrowLeft, false);
        }
        typed(&mut p, "X");
        assert_eq!(name_of(&p), "NighXt 2");
        press(&mut p, Key::Delete, false);
        assert_eq!(name_of(&p), "NighX 2");
        press(&mut p, Key::Home, false);
        press(&mut p, Key::Backspace, false);
        typed(&mut p, "a");
        press(&mut p, Key::ArrowRight, false);
        typed(&mut p, "b");
        assert_eq!(name_of(&p), "aNbighX 2");
        press(&mut p, Key::End, false);
        typed(&mut p, "!");
        assert_eq!(name_of(&p), "aNbighX 2!");
    }

    #[test]
    fn control_moves_and_deletes_by_words_and_selects_all() {
        let mut p = naming("one two three");
        press(&mut p, Key::ArrowLeft, true);
        typed(&mut p, "_");
        assert_eq!(name_of(&p), "one two _three");
        press(&mut p, Key::Backspace, false);
        press(&mut p, Key::Backspace, true);
        assert_eq!(name_of(&p), "one three");
        press(&mut p, Key::Home, false);
        press(&mut p, Key::ArrowRight, true);
        typed(&mut p, ",");
        assert_eq!(name_of(&p), "one, three");
        press(&mut p, Key::A, true);
        typed(&mut p, "new");
        assert_eq!(name_of(&p), "new");
        for key in [Key::Backspace, Key::Delete] {
            press(&mut p, Key::A, true);
            press(&mut p, key, false);
            assert_eq!(name_of(&p), "", "{key:?}");
            typed(&mut p, "new");
        }
        // Moving lets the selection go
        press(&mut p, Key::A, true);
        press(&mut p, Key::ArrowLeft, false);
        typed(&mut p, "a ");
        assert_eq!(name_of(&p), "a new");
    }

    #[test]
    fn a_paste_is_cut_to_the_room_left_and_accents_are_characters() {
        let most = crate::launcher::launch_plan::MOST_NAME;
        let mut p = naming("\u{e9}t\u{e9}");
        press(&mut p, Key::ArrowLeft, false);
        send(&mut p, vec![Event::Paste("\u{e0}\n\t".into())]);
        assert_eq!(name_of(&p), "\u{e9}t\u{e0}\u{e9}");
        press(&mut p, Key::Backspace, false);
        press(&mut p, Key::Home, false);
        press(&mut p, Key::Delete, false);
        assert_eq!(name_of(&p), "t\u{e9}");
        send(&mut p, vec![Event::Paste("x".repeat(most + 20))]);
        assert_eq!(name_of(&p), format!("{}t\u{e9}", "x".repeat(most - 2)));
    }

    #[test]
    fn a_click_puts_the_caret_at_the_nearest_letter_edge() {
        let mut p = naming("Night 2");
        let c = p.controls(&l()).into_iter().find(|c| c.look == Look::Field).unwrap();
        // As the drawing lays them: ten pixels a letter
        p.name_edges.replace((0..8).map(|i| c.r.x + 10.0 * i as f32).collect());
        let at = [c.r.x + 52.0, c.r.y + c.r.h / 2.0];
        p.input(&l(), &Frame { pointer: Some(at), pressed: true, ..Frame::default() });
        p.input(&l(), &Frame { pointer: Some(at), released: true, ..Frame::default() });
        typed(&mut p, "_");
        assert_eq!(name_of(&p), "Night_ 2");
    }

    #[test]
    fn a_click_in_the_name_field_neither_saves_nor_makes_the_name_again_and_enter_saves() {
        let mut p = naming("Night 2");
        press(&mut p, Key::ArrowLeft, false);
        let c = p.controls(&l()).into_iter().find(|c| c.look == Look::Field).unwrap();
        let at = [c.r.x + 2.0, c.r.y + c.r.h / 2.0];
        assert_eq!(p.input(&l(), &Frame { pointer: Some(at), pressed: true, ..Frame::default() }), Out::Stay);
        assert_eq!(p.input(&l(), &Frame { pointer: Some(at), released: true, ..Frame::default() }), Out::Stay);
        assert_eq!(name_of(&p), "Night 2");
        assert_eq!(press(&mut p, Key::Enter, false), Out::Do(Cmd::Save));
    }

    use crate::map_view::wire::{FloorPlan, RoomPlan};
    use crate::shell::plan_map::{MapInfo, PlanMap, Scene};

    /// Ways that stand every point where it is and walk straight there
    struct Flat;

    impl crate::launcher::plan_worker::Ways for Flat {
        fn leg(&mut self, _: V3, to: V3) -> Result<crate::launcher::plan_worker::Leg, Why> {
            Ok(crate::launcher::plan_worker::Leg { to, way: vec![to] })
        }
        fn doors(&mut self, _: V3) -> Vec<crate::launcher::plan_worker::DoorAt> {
            Vec::new()
        }
        fn throw(&mut self, _: V3, _: V3, _: crate::plan::steps::Grenade) -> Result<crate::launcher::plan_worker::Throw, Why> {
            Err(Why::Wall)
        }
    }

    /// Floor 1 at 0 with ground under x -500..500, floor 2 at 300 over x 400..1500, floor 3 at 900 over x 400..2500
    fn tiered() -> PlanPage {
        let square = |level: f32, height: f32, x: [f32; 2]| {
            let c = |x, z| [x, height, z];
            FloorPlan { level, height, tris: vec![[c(x[0], -500.0), c(x[1], -500.0), c(x[1], 500.0)], [c(x[0], -500.0), c(x[1], 500.0), c(x[0], 500.0)]], ..FloorPlan::default() }
        };
        let rooms = vec![RoomPlan { name: "a".into(), floors: vec![square(1.0, 0.0, [-500.0, 500.0]), square(2.0, 300.0, [400.0, 1500.0]), square(3.0, 900.0, [400.0, 2500.0])] }];
        let names = vec!["a".to_string()];
        let scene = Scene::new(rooms, &[(1.0, 0.0, names.clone()), (2.0, 300.0, names.clone()), (3.0, 900.0, names)]);
        let mut p = page();
        p.level = Level::Ready(Box::new(PlanMap::new(&MapInfo::default(), scene)));
        p.worker = Some(crate::launcher::plan_worker::PlanWorker::with(|| Some(Flat)));
        p.view = Some(crate::launcher::plan_view::View::new(l().map, l().u, [0.0; 2], 0.0));
        p.ed.floor = 0;
        p.ed.choose(2);
        p
    }

    /// The screen place of a spot of the level's plane
    fn screen(p: &PlanPage, at: P) -> P {
        p.view.unwrap().to_screen(at)
    }

    /// Take the worker's answers until `done`
    fn work(p: &mut PlanPage, done: impl Fn(&PlanPage) -> bool) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !done(p) {
            assert!(std::time::Instant::now() < until, "{:?} floor {}", p.message, p.ed.floor);
            p.poll();
            std::thread::yield_now();
        }
    }

    /// `plan_3d`'s walled level with ways, flat or on the 3D view
    fn walled_at_work(three: bool) -> PlanPage {
        let mut p = if three { crate::launcher::plan_3d::tests::tilted(36.0) } else { crate::launcher::plan_3d::tests::walled() };
        p.worker = Some(crate::launcher::plan_worker::PlanWorker::with(|| Some(Flat)));
        work(&mut p, |p| p.worker.as_ref().is_some_and(|w| w.state() != crate::launcher::plan_worker::State::Loading));
        p
    }

    fn click_floor(p: &mut PlanPage, at: P) {
        let s = p.view.unwrap().screen_of([at[0], 0.0, at[1]]);
        p.input(&l(), &Frame { pointer: Some(s), pressed: true, ..Frame::default() });
        p.input(&l(), &Frame { pointer: Some(s), released: true, ..Frame::default() });
        work(p, |p| p.ed.waiting().is_none());
    }

    #[test]
    fn a_plan_edited_on_the_3d_view_is_byte_for_byte_the_plan_the_flat_map_makes() {
        let edit = |three: bool| {
            let mut p = walled_at_work(three);
            let before = p.ed.doc.clone();
            p.ed.choose(2);
            // Add, add, move, and a post's aim
            click_floor(&mut p, [300.0, 100.0]);
            click_floor(&mut p, [-200.0, -300.0]);
            p.ed.choose(3);
            p.carry = Some(Carry { k: 3, aim: false, kind: None });
            click_floor(&mut p, [350.0, -250.0]);
            p.command(Cmd::Act(5));
            work(&mut p, |p| p.ed.waiting().is_none());
            p.aim();
            click_floor(&mut p, [-400.0, 200.0]);
            assert_eq!(p.ed.placed(0).len(), 5, "{:?}", p.message);
            assert_ne!(p.ed.doc, before);
            format!("{:?}", p.ed.doc)
        };
        assert_eq!(edit(false), edit(true));
    }

    #[test]
    fn on_the_3d_view_a_points_disc_and_foot_are_both_it_and_another_floors_cannot_be_picked() {
        let mut p = walled_at_work(true);
        let v = p.view.unwrap();
        let at = p.ed.placed(0)[2].at;
        assert_eq!(p.under_at(v.screen_of(at)), Some(Under::Point(2)));
        assert_eq!(p.under_at(v.screen_of(p.foot(at))), Some(Under::Point(2)));
        p.ed.floor = 1;
        p.solid_step(1.0, false);
        assert!(p.items().iter().all(|i| i.what != What::Point), "their floor is not shown");
    }

    #[test]
    fn on_the_3d_view_a_click_on_the_to_floor_tag_goes_to_that_floor() {
        let mut p = walled_at_work(true);
        p.ed.choose(2);
        p.ed.floor = 1;
        p.solid_step(1.0, false);
        let up = p.view.unwrap().screen_of([1200.0, 400.0, 100.0]);
        p.input(&l(), &Frame { pointer: Some(up), pressed: true, ..Frame::default() });
        p.input(&l(), &Frame { pointer: Some(up), released: true, ..Frame::default() });
        work(&mut p, |p| p.ed.waiting().is_none());
        assert_eq!(p.ed.placed(0).len(), 4, "{:?}", p.message);
        p.ed.floor = 0;
        p.solid_step(1.0, false);
        let tag = p.view.unwrap().screen_of(p.foot(p.ed.placed(0)[3].at));
        assert_eq!(p.under_at(tag), Some(Under::Floor(1)), "{tag:?} {:?} {:?}", p.view.map(|v| v.rect), p.ed.placed(0)[3].at);
        p.input(&l(), &Frame { pointer: Some(tag), pressed: true, ..Frame::default() });
        p.input(&l(), &Frame { pointer: Some(tag), released: true, ..Frame::default() });
        assert_eq!((p.ed.floor, p.ed.placed(0).len()), (1, 4));
    }

    #[test]
    fn in_look_nothing_is_added_the_arrows_walk_the_route_and_esc_goes_back_to_the_3d_view() {
        let mut p = walled_at_work(true);
        p.ed.choose(1);
        p.input(&l(), &key(Key::L, Modifiers::NONE));
        p.solid_step(0.016, false);
        assert!(p.view.unwrap().look.is_some());
        let count = p.ed.placed(0).len();
        click_floor(&mut p, [300.0, 100.0]);
        p.input(&l(), &key(Key::R, Modifiers::NONE));
        assert_eq!(p.ed.placed(0).len(), count);
        p.input(&l(), &key(Key::ArrowRight, Modifiers::NONE));
        assert_eq!((p.ed.chosen(), p.solid.look.map(|s| s.k)), (Some(2), Some(2)));
        assert_eq!(p.input(&l(), &key(Key::Escape, Modifiers::NONE)), Out::Stay);
        p.solid_step(0.016, false);
        assert!(p.solid.look.is_none() && p.view.unwrap().pitch > 0.0);
    }

    #[test]
    fn a_cover_aimed_in_look_is_the_first_face_the_middle_of_the_view_meets() {
        let mut p = walled_at_work(true);
        p.ed.choose(2);
        p.look_from();
        p.solid_step(0.016, false);
        p.command(Cmd::Act(5));
        assert!(p.carry.is_some_and(|c| c.aim), "choosing the order starts the aim");
        work(&mut p, |p| p.ed.waiting().is_none());
        // West, at the wall
        if let Some(look) = &mut p.solid.look {
            look.yaw = std::f32::consts::FRAC_PI_2;
        }
        p.solid_step(0.016, false);
        assert_eq!(p.look_words(), Some(("Cover from Blue 3, 2 m".to_string(), true)));
        p.input(&l(), &key(Key::Enter, Modifiers::NONE));
        work(&mut p, |p| p.ed.waiting().is_none());
        let aim = p.ed.plain().expect("a point").aim;
        assert!(aim[0].abs() < 1.0, "on the wall: {aim:?}");
    }

    /// The pad with the View button held or not, and the right stick up or down
    fn view_pad(held: bool, ry: f32, dt: f32) -> Frame {
        Frame { pad: Some(PadState { buttons: if held { Btn::Back.bit() } else { 0 }, ry, ..PadState::default() }), dt, ..Frame::default() }
    }

    #[test]
    fn a_tap_of_view_switches_flat_and_3d_and_a_hold_with_the_stick_tilts_and_does_not() {
        let mut p = walled_at_work(true);
        p.input(&l(), &view_pad(true, 0.0, 0.1));
        assert!(p.solid.want, "nothing until it is let go");
        p.input(&l(), &view_pad(false, 0.0, 0.1));
        assert!(!p.solid.want);
        p.input(&l(), &view_pad(true, 0.0, 0.1));
        p.input(&l(), &view_pad(false, 0.0, 0.1));
        assert!(p.solid.want);
        p.solid_step(1.0, false);
        let (tilt, ppu) = (p.solid.tilt, p.view.unwrap().ppu);
        p.input(&l(), &view_pad(true, -1.0, 0.2));
        p.input(&l(), &view_pad(false, 0.0, 0.1));
        assert!(p.solid.want, "a hold with the stick does not switch");
        assert!(p.solid.tilt > tilt, "it tilts");
        assert_eq!(p.view.unwrap().ppu, ppu, "and does not zoom");
    }

    #[test]
    fn v_switches_flat_and_3d_and_the_brackets_tilt() {
        let mut p = walled_at_work(false);
        p.input(&l(), &key(Key::V, Modifiers::NONE));
        assert!(p.solid.want);
        p.solid_step(1.0, false);
        let tilt = p.solid.tilt;
        p.input(&l(), &Frame { down: vec![Key::CloseBracket], dt: 0.1, ..Frame::default() });
        assert!(p.solid.tilt > tilt);
        p.input(&l(), &Frame { down: vec![Key::OpenBracket], dt: 0.2, ..Frame::default() });
        assert!(p.solid.tilt < tilt);
        p.input(&l(), &key(Key::V, Modifiers::NONE));
        assert!(!p.solid.want);
    }

    #[test]
    fn on_the_3d_views_empty_floor_the_menu_is_the_views() {
        let mut p = walled_at_work(true);
        p.ed.choose(2);
        let empty = p.view.unwrap().screen_of([300.0, 0.0, 400.0]);
        p.input(&l(), &Frame { pointer: Some(empty), right_pressed: true, ..Frame::default() });
        let words: Vec<&str> = p.menu_rows().iter().map(|r| r.1).collect();
        assert_eq!(words, ["All teams' routes", "Fit the route", "Straighten the view"]);
        p.input(&l(), &pad(Action::Back));
        let on = p.view.unwrap().screen_of(p.ed.placed(0)[2].at);
        p.input(&l(), &Frame { pointer: Some(on), right_pressed: true, ..Frame::default() });
        assert_eq!(p.menu_rows()[0].1, "Orders");
    }

    #[test]
    fn the_view_buttons_stand_on_the_map_clear_of_the_floors_list_on_small_windows() {
        for [w, h] in [[1280.0, 720.0], [1280.0, 800.0], [1920.0, 1080.0]] {
            let p = walled_at_work(false);
            let l = layout(w, h, 4, 0, 4);
            let views: Vec<_> = p.controls(&l).into_iter().filter(|c| matches!(c.words.as_str(), "FLAT" | "3D" | "LOOK")).collect();
            assert_eq!(views.len(), 3);
            for (i, a) in views.iter().enumerate() {
                assert!(l.map.contains(&a.r), "{w}x{h} {:?}", a.r);
                assert!(p.floor_boxes(&l).iter().all(|f| !f.0.overlaps(&a.r)));
                assert!(views[i + 1..].iter().all(|b| !a.r.overlaps(&b.r)));
            }
        }
    }

    #[test]
    fn the_ground_is_the_shown_floors_else_that_of_the_floor_nearest_in_height() {
        let mut p = tiered();
        assert_eq!(p.floor_at([450.0, 0.0]).map(|s| s[1]), Some(0.0), "the shown floor wins under the others");
        assert_eq!(p.floor_at([1000.0, 0.0]).map(|s| s[1]), Some(300.0), "nearest in height");
        assert_eq!(p.floor_at([2000.0, 0.0]).map(|s| s[1]), Some(900.0), "the only one");
        assert_eq!(p.floor_at([3000.0, 0.0]), None);
        p.ed.floor = 2;
        assert_eq!(p.floor_at([450.0, 0.0]).map(|s| s[1]), Some(900.0));
        assert_eq!(p.floor_at([0.0, 0.0]).map(|s| s[1]), Some(0.0));
    }

    #[test]
    fn a_point_added_inserted_or_moved_on_another_floors_ground_shows_that_floor() {
        let count = |p: &PlanPage| p.ed.placed(0).len();
        let height = |p: &PlanPage| p.ed.chosen_point().map(|q| q.at[1]);
        // Added
        let mut p = tiered();
        let at = screen(&p, [1000.0, 0.0]);
        p.act_at(at, None, false);
        work(&mut p, |p| count(p) == 4);
        assert_eq!((height(&p), p.ed.floor), (Some(300.0), 1));
        // Inserted in a leg
        let mut p = tiered();
        let at = screen(&p, [2000.0, 0.0]);
        p.act_at(at, Some(Under::Leg(1)), false);
        work(&mut p, |p| count(p) == 4);
        assert_eq!((height(&p), p.ed.floor), (Some(900.0), 2));
        // Moved
        let mut p = tiered();
        let at = screen(&p, [1000.0, 0.0]);
        p.carry = Some(Carry { k: 2, aim: false, kind: None });
        p.put_down(at);
        work(&mut p, |p| height(p) == Some(300.0));
        assert_eq!(p.ed.floor, 1);
    }

    #[test]
    fn a_point_on_the_shown_floors_ground_or_an_aim_leaves_the_floor_shown() {
        let mut p = tiered();
        let at = screen(&p, [450.0, 0.0]);
        p.act_at(at, None, false);
        work(&mut p, |p| p.ed.placed(0).len() == 4);
        assert_eq!(p.ed.floor, 0);
        p.command(Cmd::Act(2));
        let at = screen(&p, [1000.0, 0.0]);
        p.put_down(at);
        assert_eq!((p.ed.spot_throw().map(|t| t.1[1]), p.ed.floor), (Some(300.0), 0));
    }

    #[test]
    fn ground_on_no_floor_is_said_and_a_stroke_takes_the_other_floors_ground() {
        let mut p = tiered();
        let at = screen(&p, [3000.0, 0.0]);
        p.act_at(at, None, false);
        assert_eq!(p.message.as_deref(), Some("There is no floor here. Blue 4 cannot stand on this spot."));
        p.mouse = Some(screen(&p, [1000.0, 0.0]));
        p.stroke = Some(Vec::new());
        p.draw_stroke();
        let spot = p.stroke.as_ref().and_then(|s| s.first().copied()).expect("a spot taken");
        assert!((spot[0] - 1000.0).abs() < 0.01 && spot[1] == 300.0, "{spot:?}");
    }
}
