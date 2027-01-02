//! The OPERATORS screen: filter chips and sort, the grid of cards, the dossier of the one picked,
//! and the mission roster bar below (drawn by `ops_gear`). Layout is `ops_layout::ops`.

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense};

use super::focus::{self, Action, OpsZone};
use super::ops_gear::{Cx, Out, OpsGear, Page, StripOut, ACCENT, BG, BODY, DIM, FOCUS, LINE, PANEL, RAISED, SELECTED, TEXT};
use super::ops_layout::{self as lay, R};
use super::roster_model::{self, OpsSort, Primary};
use super::draw::Ink;
use super::widgets;
use crate::shell::roster_page::{self as rp, TEAMS};

/// The note beside the dossier's button when the roster is full
const FULL_NOTE: &str = "roster is full";

/// How far a notch of scroll moves the grid, in points
const SCROLL_STEP: f32 = 30.0;
/// The height in units of the soft fade where the grid cuts a row
const GRID_FADE: f32 = 40.0;

/// The game's status prompts: the roster page's (no operative) and the team page's (one on no team)
const ROSTER_PROMPT: &str = "PMRW_STATUS_PROMPT";
const TEAM_PROMPT: &str = "PMTW_STATUS_PROMPT";
/// The roster page's help file
const HELP_FILE: &str = "PMRosterHelp1.txt";
/// The dossier's tabs, by the game's strings
const TAB_KEYS: [&str; 3] = ["PMRW_STATS", "PMRW_HISTORY", "PMRW_MEDICAL"];
/// The words under a card the pointer is on
const DRAG_HINT: &str = "Double-click adds. Drag to a team.";
/// A chosen chip's ACCENT foot
const CHIP_FOOT: f32 = 4.0;
/// A favourite card's star (units)
const STAR_R: f32 = 7.0;
/// The MEDICAL tab's row height and its values' column
const MEDICAL_ROW: f32 = 20.0;
const MEDICAL_VALUE_X: f32 = 160.0;

impl OpsGear {
    /// The surname of a plan name (`Chavez, Domingo`), in capitals
    pub(super) fn surname(name: &str) -> String {
        roster_model::surname(name)
    }

    fn first_name(name: &str) -> String {
        name.split_once(',').map_or(String::new(), |(_, f)| f.trim().to_ascii_uppercase())
    }

    /// Why PLAY does nothing now, in the words the bar shows
    /// With a mission picked, the game's own status prompts where its string table has them: the roster's when it is
    /// empty, the team page's when a man is on no team
    pub(super) fn why_not_play(&self) -> String {
        let game = |key: &str, ours: &str| self.tables.strings.get(key).cloned().unwrap_or_else(|| ours.to_string());
        if self.header.mission.is_empty() {
            "Pick a mission on the MISSION screen first".to_string()
        } else if !rp::roster_next(&self.plan) {
            game(ROSTER_PROMPT, "Add operators to the roster first")
        } else if !rp::team_next(&self.plan) {
            game(TEAM_PROMPT, "Put every operator on a team first")
        } else {
            game(ROSTER_PROMPT, "Add operators to the roster first")
        }
    }

    fn cycle_specialty(&mut self, d: i32) {
        let now = self.specialty.map_or(0, |s| s as i32 + 1);
        let next = (now + d).rem_euclid(rp::SPECIALTIES.len() as i32 + 1);
        self.specialty = (next as usize).checked_sub(1);
        self.scroll = 0.0;
        let shown = self.shown_cards();
        self.refocus(&shown);
    }

    /// Puts the ring on the picked man wherever the list now has him
    pub(super) fn refocus(&mut self, shown: &[usize]) {
        match self.sel.and_then(|k| shown.iter().position(|s| *s == k)) {
            Some(at) => self.of.card = at,
            None => {
                self.of.card = self.of.card.min(shown.len().saturating_sub(1));
                self.sel = shown.get(self.of.card).copied();
            }
        }
        self.follow = true;
    }

    pub(super) fn ops_primary_proof(&mut self, k: usize) {
        self.ops_primary(k);
    }

    /// The button's action on operative `k`
    pub(super) fn ops_primary(&mut self, k: usize) {
        let Some(op) = self.ops.get(k).cloned() else { return };
        match roster_model::primary(&self.plan, &op, &self.ops, k, self.target, self.roster_total()) {
            Primary::Add(team) => {
                let kit = self.kit_text(k);
                let cap = self.roster_total();
                match roster_model::add_to_target(&mut self.plan, &self.ops, k, team, self.team_size, cap, kit.as_deref(), &self.cat, &self.tables) {
                    Some(next) => {
                        self.target = next;
                        self.note = Some(format!("{} added to {}", Self::surname(&op.name), self.team_word(team)));
                    }
                    None => self.note = Some("That team is full".to_string()),
                }
            }
            Primary::Remove(member, _) => {
                if self.remove_member(member) {
                    self.note = Some(format!("{} left the roster", Self::surname(&op.name)));
                }
            }
            Primary::SwapIn => {
                self.swap = Some(k);
                self.of.zone = OpsZone::Bar;
                self.of.cell = roster_model::bar(&self.plan).iter().enumerate().find(|(_, m)| !m.is_empty()).map_or(0, |(t, _)| focus::cell_at(t, 0, self.team_size));
                self.note = Some("Pick the man who leaves".to_string());
            }
            Primary::Unfit => self.note = Some("Not fit for this mission".to_string()),
            Primary::None => {}
        }
    }

    /// A on a bar cell: swap in the man waiting, else show the man in the dossier
    fn bar_confirm(&mut self, team: usize, place: usize) {
        let Some(member) = roster_model::bar(&self.plan)[team].get(place).copied() else {
            // An empty place takes the man selected
            if self.swap.is_none() {
                self.team_click(team);
            }
            return;
        };
        match self.swap {
            Some(k) => {
                let kit = self.kit_text(k);
                if roster_model::swap_in(&mut self.plan, member, &self.ops, k, kit.as_deref(), &self.cat, &self.tables) {
                    self.note = Some(format!("{} swapped in", Self::surname(&self.ops[k].name)));
                }
                self.swap = None;
                self.of.zone = OpsZone::Grid;
            }
            None => self.sel = rp::operative_of(&self.ops, &self.plan.members[member]),
        }
    }

    /// The pad's or the keys' action while a man of the bar is picked up: he moves as a dragged face would
    fn carry_action(&mut self, a: Action, m: usize) -> Out {
        let Some(team) = usize::try_from(self.plan.members[m].team).ok().filter(|t| *t < TEAMS) else {
            self.cancel_carry();
            return Out::Stay;
        };
        let men = rp::team_members(&self.plan, team);
        let place = men.iter().position(|k| *k == m).unwrap_or(0);
        let target = match a {
            Action::Move(focus::Dir::Left) => (place > 0).then(|| super::dnd::Target::Cell { team, place: place - 1 }),
            Action::Move(focus::Dir::Right) => (place + 1 < men.len()).then(|| super::dnd::Target::Cell { team, place: place + 1 }),
            Action::Move(d @ (focus::Dir::Up | focus::Dir::Down)) => {
                let next = if d == focus::Dir::Down { (team + 1) % TEAMS } else { (team + TEAMS - 1) % TEAMS };
                Some(super::dnd::Target::Team(next))
            }
            Action::Confirm => {
                self.carry_from = None;
                self.of.carry = None;
                self.note = Some(format!("{} put down", Self::surname(&self.plan.members[m].name)));
                return Out::Stay;
            }
            Action::Back => {
                self.cancel_carry();
                self.note = Some("Move cancelled".to_string());
                return Out::Stay;
            }
            // A tab change, PLAY or HOME lets him go where he was
            Action::LB | Action::RB => {
                self.cancel_carry();
                return Out::Tab(Page::Operators.step_live(if a == Action::LB { -1 } else { 1 }));
            }
            _ => None,
        };
        let Some(target) = target else { return Out::Stay };
        let names: [String; TEAMS] = std::array::from_fn(|t| self.team_word(t));
        match super::dnd::rule(&super::dnd::Payload::Face { member: m }, &target, &self.plan, &self.ops, self.team_size, self.roster_total(), &names) {
            super::dnd::Drop::Does(e, _) => {
                super::dnd::apply(&e, &mut self.plan, self.team_size);
            }
            super::dnd::Drop::No(why) if !why.is_empty() => self.note = Some(why),
            super::dnd::Drop::No(_) => {}
        }
        // The ring stays on him
        if let Some(t) = usize::try_from(self.plan.members[m].team).ok() {
            let p = rp::team_members(&self.plan, t).iter().position(|k| *k == m).unwrap_or(0);
            self.of.cell = focus::cell_at(t, p, self.team_size);
        }
        Out::Stay
    }

    fn ops_action(&mut self, a: Action, shown: &[usize], cols: usize) -> Out {
        // The biography and a pending swap hold the keys: only what leaves them is taken
        if self.bio_open {
            if matches!(a, Action::Back | Action::X) {
                self.bio_open = false;
            }
            return Out::Stay;
        }
        if let Some(m) = self.of.carry {
            return self.carry_action(a, m);
        }
        if self.swap.is_some() {
            match a {
                Action::Move(d @ (focus::Dir::Left | focus::Dir::Right)) => self.of.cell = self.strip_step(self.of.cell, d),
                Action::Confirm => {
                    let (t, p) = focus::cell_of(self.of.cell, self.team_size);
                    self.bar_confirm(t, p);
                }
                Action::Back => {
                    self.swap = None;
                    self.of.zone = OpsZone::Grid;
                }
                _ => {}
            }
            return Out::Stay;
        }
        match a {
            Action::Move(d @ (focus::Dir::Left | focus::Dir::Right)) if self.of.zone == OpsZone::Bar => self.of.cell = self.strip_step(self.of.cell, d),
            Action::Move(d) => {
                self.of.step(d, cols, shown.len());
                if self.of.zone == OpsZone::Grid {
                    self.sel = shown.get(self.of.card).copied().or(self.sel);
                    self.follow = true;
                }
            }
            Action::Confirm => match self.of.zone {
                OpsZone::Grid => {
                    if let Some(k) = shown.get(self.of.card).copied() {
                        self.sel = Some(k);
                        self.ops_primary(k);
                    }
                }
                // A on a man of the bar picks him up (left / right, up / down move him; A puts him down; B cancels)
                OpsZone::Bar => match self.bar_member(self.of.cell) {
                    Some(m) => {
                        self.carry_from = Some(self.plan.members.clone());
                        self.of.carry = Some(m);
                        self.note = Some(format!("{} picked up: move him, A puts him down, B cancels", Self::surname(&self.plan.members[m].name)));
                    }
                    None => {
                        let (t, p) = focus::cell_of(self.of.cell, self.team_size);
                        self.bar_confirm(t, p);
                    }
                },
                OpsZone::Sort => self.open_sort(),
                OpsZone::Country => self.country_open = true,
                OpsZone::Favs => self.set_favs_only(!self.favs_only),
            },
            Action::Back => {
                if self.bio_open {
                    self.bio_open = false;
                } else if self.swap.is_some() {
                    self.swap = None;
                    self.of.zone = OpsZone::Grid;
                } else if self.of.zone == OpsZone::Bar {
                    self.of.zone = OpsZone::Grid;
                } else {
                    return Out::Back;
                }
            }
            Action::X => match self.of.zone {
                OpsZone::Grid => self.bio_open = !self.bio_open,
                OpsZone::Bar => {
                    let (t, p) = focus::cell_of(self.of.cell, self.team_size);
                    if let Some(m) = roster_model::bar(&self.plan)[t].get(p).copied() {
                        if roster_model::make_leader(&mut self.plan, m) {
                            self.note = Some(format!("{} leads {}", Self::surname(&self.plan.members[m].name), self.team_word(t)));
                        }
                    }
                }
                OpsZone::Sort | OpsZone::Country | OpsZone::Favs => {}
            },
            Action::Y => match self.of.zone {
                OpsZone::Grid => self.target = roster_model::cycle_target(&self.plan, self.target, self.team_size),
                OpsZone::Bar => {
                    if let Some(cell) = self.to_next_team(self.of.cell) {
                        self.of.cell = cell;
                    }
                }
                OpsZone::Sort | OpsZone::Country | OpsZone::Favs => {}
            },
            Action::LT => self.cycle_specialty(-1),
            Action::RT => self.cycle_specialty(1),
            Action::LB => return Out::Tab(Page::Operators.step_live(-1)),
            Action::RB => return Out::Tab(Page::Operators.step_live(1)),
            Action::Watch => return Out::Watch,
            Action::Start if self.can_play() => return Out::Play,
            Action::Start => self.note = Some(self.why_not_play()),
            // While a longer HISTORY is up the stick and the page keys scroll it; the d-pad still reaches every card
            Action::Scroll(v) if self.dossier_tab == 1 && self.history_more => self.history_at.1 += v * SCROLL_STEP,
            Action::Scroll(v) => self.scroll += v * SCROLL_STEP,
            // The new map's actions are taken up by the pages that use them
            Action::Menu if self.of.zone == OpsZone::Bar => self.open_item_menu(self.of.cell),
            // Held A or M on a card: its menu, over the card
            Action::Menu if self.of.zone == OpsZone::Grid => {
                if let Some(k) = shown.get(self.of.card).copied() {
                    self.sel = Some(k);
                    let size = self.page_size;
                    let c = lay::ops(size).card_rect(self.of.card, self.scroll);
                    self.open_card_menu(k, Pos2::new(c.x + c.w / 2.0, c.y + c.h / 2.0), size);
                }
            }
            Action::Options => return Out::Options,
            // F1 or L3: the roster page's help
            Action::Help | Action::L3 => self.help = Some(widgets::HelpOverlay::open(&self.dp, HELP_FILE)),
            // R3: the dossier's next tab
            Action::R3 => self.dossier_tab = (self.dossier_tab + 1) % TAB_KEYS.len(),
            Action::Auto | Action::Find | Action::GiveAll | Action::Menu | Action::Turn(_) => {}
            Action::Remove => {
                if let Some(m) = self.focused_member(Page::Operators) {
                    self.leave(m);
                }
            }
        }
        Out::Stay
    }

    pub(super) fn show_operators(&mut self, ui: &mut egui::Ui, cx: &Cx, size: [f32; 2]) -> Out {
        // GEAR's tile menu does not outlive its page
        self.tile_menu = None;
        self.hover_proof = None;
        let l = lay::ops(size);
        self.page_size = size;
        let mut out = Out::Stay;
        self.of.team_size = self.team_size;
        let mut shown = self.shown_cards();
        self.of.clamp(shown.len());
        // A man taken off since the last frame leaves the ring on a man still there
        self.fix_bar_cell(Page::Operators);
        // A right-click that opens the item menu is resolved first: the menu owns the frame, and the frame's keys and
        // buttons are spent (they reach neither the page nor the menu)
        let opened = self.right_click_menu(cx, size, Page::Operators);
        // A click that opens the sort list owns its frame the same way
        let sort_opened = !self.overlay_open() && self.clicked_in(cx, cx.rect(&l.sort));
        if sort_opened {
            self.of.zone = OpsZone::Sort;
            self.open_sort();
        }
        // A click on an item of the action row: its action as it was when the press went down, done once (the same
        // action by key or button in this frame is the same activation)
        let row_click = if opened || sort_opened { None } else { self.row_gesture(cx, &l) };
        // The mouse on the page takes the ring off the action row (a click on the row's item acts on its release)
        if row_click.is_none() && cx.ctx.input(|i| i.pointer.primary_pressed()) {
            self.row_focus = None;
        }
        let mut acts = self.actions(&cx.ctx);
        // A drag has the keys while it lasts: Esc ends it (`drag_frame`), nothing else acts
        if opened || sort_opened || self.drag.is_some() {
            acts.clear();
        }
        let (rest, o) = self.watch_acts(&cx.ctx, acts);
        acts = rest;
        if o != Out::Stay {
            out = o;
        }
        // AUTO and its proposal's answers (A, X, B) come first while no menu or swap holds the keys
        if !self.overlay_open() && self.swap.is_none() {
            let (rest, o) = self.auto_actions(std::mem::take(&mut acts));
            acts = rest;
            if let Some(o) = o {
                out = o;
            }
        }
        if let Some(a) = row_click {
            acts.retain(|x| *x != a);
            let o = self.ops_action(a, &shown, l.cols);
            if o != Out::Stay {
                out = o;
            }
            shown = self.shown_cards();
            self.of.clamp(shown.len());
            self.fix_bar_cell(Page::Operators);
        }
        // While the item menu or the sort list is open the frame's actions are its own
        let mut menu_acts = Vec::new();
        let mut row_acts = Vec::new();
        for a in acts {
            if self.item_menu.is_some() || self.sort_open || self.card_menu.is_some() || self.country_open || self.help.is_some() {
                menu_acts.push(a);
                continue;
            }
            // The action row holds the ring: the moves, A and B are its own; its items have no menu (a held A or M opens
            // none for the bar man the ring left)
            if self.row_focus.is_some() && matches!(a, Action::Move(_) | Action::Confirm | Action::Back) {
                row_acts.push(a);
                continue;
            }
            if self.row_focus.is_some() && a == Action::Menu {
                continue;
            }
            // Down from the bar, the page's last zone, puts the ring on the action row (where the row is drawn)
            if a == Action::Move(focus::Dir::Down) && self.of.zone == OpsZone::Bar && self.swap.is_none() && self.of.carry.is_none() && !l.overlay {
                self.row_focus = Some(0);
                continue;
            }
            // Up with nothing above it on the page goes to the header's Watch toggle
            let top = (a == Action::Move(focus::Dir::Up) && self.swap.is_none() && self.of.carry.is_none() && !self.overlay_open()).then_some(self.of);
            let o = self.ops_action(a, &shown, l.cols);
            self.watch_ring |= top == Some(self.of);
            if o != Out::Stay {
                out = o;
            }
            shown = self.shown_cards();
            self.of.clamp(shown.len());
            self.fix_bar_cell(Page::Operators);
        }
        if self.sel.is_none_or(|k| !shown.contains(&k)) && self.of.zone == OpsZone::Grid {
            self.sel = shown.get(self.of.card).copied();
        }
        let header = self.draw_header(ui, &self.ink(cx), &mut self.glyphs.borrow_mut(), self.prompt_set, Page::Operators);
        if header != Out::Stay {
            out = header;
        }
        // The page under an open item menu or sort list takes no clicks, from the frame it opens in
        let menu_open = self.item_menu.is_some() || self.sort_open || self.card_menu.is_some() || self.country_open || self.help.is_some();
        let clicked = ui
            .add_enabled_ui(!menu_open, |ui| {
                self.draw_chips(ui, cx, &l);
                self.draw_filters(ui, cx, &l);
                self.draw_sort(ui, cx, &l);
                // A click on a chip or the sort changed the list: this frame draws the new one
                let shown = self.shown_cards();
                self.draw_grid(ui, cx, &l, &shown);
                self.draw_dossier(ui, cx, &l);
                self.draw_strip(ui, cx, size, Page::Operators)
            })
            .inner;
        // The release that ends a cancelled drag clicks nothing
        let spent = self.drag_spent;
        let clicked = clicked.filter(|_| !spent);
        self.strip_auto(clicked);
        self.drag_frame(cx, size, Page::Operators);
        if let Some(StripOut::Cell(t, p)) = clicked {
            self.of.zone = OpsZone::Bar;
            self.of.cell = focus::cell_at(t, p, self.team_size);
            self.bar_confirm(t, p);
        }
        // The page's prompts in an action row at the body's foot (its clicks are taken before the page's actions)
        let used = ui.add_enabled_ui(!self.overlay_open(), |ui| self.draw_ops_row(ui, cx, &l, &row_acts)).inner;
        // A on the row's item with the ring does what the item's own button does (a click was taken above)
        if let Some(a) = used.filter(|_| row_acts.contains(&Action::Confirm)) {
            let shown = self.shown_cards();
            let o = self.ops_action(a, &shown, l.cols);
            if o != Out::Stay {
                out = o;
            }
        }
        // AUTO and a team's AUTO are the squad builder's (spec 8): drawn off until it is wired
        if self.bio_open {
            self.draw_bio(ui, cx, &l);
        }
        self.draw_item_menu(ui, cx, size, &menu_acts);
        self.draw_sort_menu(ui, cx, size, Page::Operators, &menu_acts);
        if let Some(o) = self.draw_card_menu(ui, cx, &menu_acts) {
            out = o;
        }
        self.draw_country_menu(ui, cx, &l, &menu_acts);
        if let Some(mut help) = self.help.take() {
            let open = {
                let ink = self.ink(cx);
                let mut g = self.glyphs.borrow_mut();
                help.show(&ink, &mut g, self.prompt_set, ui, &menu_acts)
            };
            if open {
                self.help = Some(help);
            }
        }
        out
    }

    /// The filter row laid out from the measured words and the keys' pictures
    pub(super) fn filter_row(&self, cx: &Cx, l: &lay::Ops) -> lay::FilterRow {
        let counts = roster_model::specialty_counts(&self.ops, &self.headings);
        let total: usize = counts.iter().sum();
        let favs = self.ops.iter().filter(|o| !o.hidden && self.favs.has_operator(&o.actor)).count();
        let mut words = vec![("ALL".to_string(), total.to_string())];
        words.extend(self.headings.iter().zip(&counts).map(|(h, n)| (h.clone(), n.to_string())));
        l.fit_filter_row(&words, &favs.to_string(), self.keycap_w(cx, "LT"), self.keycap_w(cx, "RT"), &|size, t| self.text_w(cx, size, t))
    }

    /// COUNTRY's control and the FAVORITES chip
    fn draw_filters(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Ops) {
        let u = l.shared.u;
        let row = self.filter_row(cx, l);
        let favs_label = row.favs_label.clone();
        self.row_favs = Some(row.favs);
        let country = cx.rect(&row.country);
        let value = self.country.clone().unwrap_or_else(|| "All".to_string());
        // The word "Country:" goes when the control has no room for it
        let label = if row.country.w < lay::COUNTRY_WORD_W * u { value } else { format!("Country: {value}") };
        if widgets::filter_btn(&self.ink(cx), ui, egui::Id::new("ops-country"), country, &label, self.country.is_some(), true).clicked() && !self.overlay_open() {
            self.of.zone = OpsZone::Country;
            self.country_open = true;
        }
        let favs = cx.rect(&row.favs);
        let on = self.favs_only;
        let clicked = widgets::filter_btn(&self.ink(cx), ui, egui::Id::new("ops-favs"), favs, &favs_label, true, false).clicked();
        // On: the chip's ACCENT foot, as a chosen specialty's
        if on {
            cx.p.rect_filled(Rect::from_min_max(Pos2::new(favs.left(), favs.bottom() - CHIP_FOOT * u), favs.max), 0.0, ACCENT);
        }
        if clicked && !self.overlay_open() {
            self.of.zone = OpsZone::Favs;
            self.set_favs_only(!on);
        }
        for (zone, r) in [(OpsZone::Country, country), (OpsZone::Favs, favs)] {
            if self.of.zone == zone && !self.overlay_open() {
                self.ring(cx, r);
            }
        }
    }

    /// The open COUNTRY list: All, then each nationality the operators have; a pick or a cancel puts the focus back on it
    fn draw_country_menu(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Ops, acts: &[Action]) {
        if !self.country_open {
            return;
        }
        let lands = roster_model::countries(&self.ops);
        let mut items = vec![widgets::MenuItem { label: "All".to_string(), act: None, enabled: true }];
        items.extend(lands.iter().map(|c| widgets::MenuItem { label: c.clone(), act: None, enabled: true }));
        let r = cx.rect(&l.country);
        let mut open = true;
        let picked = {
            let ink = self.ink(cx);
            let mut g = self.glyphs.borrow_mut();
            widgets::menu(&ink, &mut g, self.prompt_set, ui, egui::Id::new("ops-country-menu"), Pos2::new(r.left(), r.bottom() + 4.0 * l.shared.u), r.width(), &items, acts, &mut open)
        };
        if open {
            return;
        }
        self.country_open = false;
        self.of.zone = OpsZone::Country;
        match picked {
            Some(0) => self.set_country(None),
            Some(n) => self.set_country(lands.get(n - 1).cloned()),
            None => {}
        }
    }

    fn draw_chips(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Ops) {
        let row = self.filter_row(cx, l);
        for (i, (label, r)) in row.labels.iter().zip(&row.chips).enumerate() {
            let rect = cx.rect(r);
            let on = self.specialty.map_or(0, |s| s + 1) == i;
            self.fill(cx, rect, if on { SELECTED } else { PANEL });
            let shown = lay::fit(label, rect.width(), |t| self.text_w(cx, row.text, t));
            self.say_in(cx, row.text, rect, Align::Center, 0.0, &shown, if on { TEXT } else { DIM });
            if on {
                cx.p.rect_filled(Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 4.0 * l.shared.u), rect.max), 0.0, ACCENT);
            }
            if ui.interact(rect, egui::Id::new(("chip", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.specialty = i.checked_sub(1);
                self.scroll = 0.0;
                let shown = self.shown_cards();
                self.refocus(&shown);
            }
        }
        // LT and RT bracket the chips they step through (operators-1.png)
        if !row.chips.is_empty() {
            let key_y = |r: &lay::R| cx.origin.y + r.y + r.h / 2.0 - super::prompts::KEYCAP_H * l.shared.u / 2.0;
            self.keycap(cx, Pos2::new(cx.origin.x + row.lt.x, key_y(&row.lt)), "LT");
            self.keycap(cx, Pos2::new(cx.origin.x + row.rt.x, key_y(&row.rt)), "RT");
        }
    }

    /// The sort's word for each order
    pub(super) fn ops_sort_word(&self, s: OpsSort) -> String {
        match s {
            OpsSort::Order => "Roster order".to_string(),
            OpsSort::Rating => "Rating".to_string(),
            OpsSort::Stat(k) => title(&self.tables.text(rp::STATS[k].0)),
        }
    }

    /// The sort control: a click (or A on it) opens its list
    fn draw_sort(&mut self, ui: &mut egui::Ui, cx: &Cx, l: &lay::Ops) {
        let rect = cx.rect(&l.sort);
        let label = format!("Sort: {}", self.ops_sort_word(self.sort));
        let clicked = widgets::filter_btn(&self.ink(cx), ui, egui::Id::new("ops-sort"), rect, &label, false, true).clicked();
        if self.of.zone == OpsZone::Sort && !self.overlay_open() {
            self.ring(cx, rect);
        }
        if clicked && !self.overlay_open() {
            self.of.zone = OpsZone::Sort;
            self.open_sort();
        }
    }

    /// Picks the cards' order from the sort list
    pub(super) fn set_ops_sort(&mut self, s: OpsSort) {
        if s != self.sort {
            self.sort = s;
            self.scroll = 0.0;
            let shown = self.shown_cards();
            self.refocus(&shown);
        }
        self.of.zone = OpsZone::Sort;
    }

    /// The page's prompts in its action row, laid out right to left from the row's right end; the ones that do not fit
    /// are left out. The action of the one clicked
    fn draw_ops_row(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Ops, acts: &[Action]) -> Option<Action> {
        // A narrow window shows the dossier only as an overlay: the row sits in the dossier's foot, so it goes with it
        if l.overlay && !self.bio_open {
            self.row_focus = None;
            return None;
        }
        let mut row = cx.rect(&l.action);
        // A full roster's note sits right of the dossier's button: the row starts after it
        let full = self.sel.and_then(|k| self.ops.get(k).map(|op| (k, op))).is_some_and(|(k, op)| roster_model::primary(&self.plan, op, &self.ops, k, self.target, self.roster_total()) == Primary::SwapIn);
        if full {
            row.min.x = (row.min.x + self.body_width(cx, FULL_NOTE) + 16.0 * l.shared.u).min(row.max.x);
        }
        let mut focus = self.row_focus;
        let used = {
            let ink = self.ink(cx);
            let mut g = self.glyphs.borrow_mut();
            let items = self.ops_row_shown(&ink, &mut g, row);
            widgets::action_row(&ink, &mut g, self.prompt_set, ui, egui::Id::new("ops-row"), row, None, &items, None, acts, &mut focus)
        };
        self.row_focus = focus;
        used
    }

    /// The action row's pointer gesture: a left press on an item keeps that item's action and place; its release inside
    /// the same place this frame gives the action. Nothing while a menu or dialog is over the page
    fn row_gesture(&mut self, cx: &Cx, l: &lay::Ops) -> Option<Action> {
        let (pressed, released, at) = cx.ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released(), i.pointer.interact_pos()));
        if self.overlay_open() || (l.overlay && !self.bio_open) {
            self.row_press = None;
            return None;
        }
        if pressed {
            let found = {
                let row = cx.rect(&l.action);
                let ink = self.ink(cx);
                let mut g = self.glyphs.borrow_mut();
                let shown = self.ops_row_shown(&ink, &mut g, row);
                let items = widgets::row_items(&ink, &mut g, self.prompt_set, row, None, &shown, None);
                at.and_then(|p| items.iter().find(|it| it.rect.contains(p)).map(|it| (it.act, it.rect)))
            };
            self.row_press = found;
        }
        if released {
            let press = self.row_press.take();
            return press.filter(|(_, r)| at.is_some_and(|p| r.contains(p))).map(|(a, _)| a);
        }
        None
    }

    /// The row's prompts that fit in `row`: the last ones are left out until the rest fit
    pub(super) fn ops_row_shown(&self, ink: &super::draw::Ink, g: &mut super::prompts::Glyphs, row: Rect) -> Vec<(Action, &'static str)> {
        let mut items = self.ops_row();
        while !items.is_empty() && widgets::row_items(ink, g, self.prompt_set, row, None, &items, None).first().is_some_and(|it| it.rect.left() < row.left()) {
            items.pop();
        }
        items
    }

    /// Fits an operator card's surname into `name_r`: tries the card's normal size down to a readable floor, using an
    /// ellipsis only below that floor
    pub(super) fn card_name(&self, cx: &Cx, name_r: Rect, op_name: &str) -> (u32, String) {
        lay::fit_card_name(&Self::surname(op_name), name_r.width() - 16.0 * cx.u, |s, t| self.text_w(cx, s, t))
    }

    fn draw_grid(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Ops, shown: &[usize]) {
        let u = l.shared.u;
        let area = cx.rect(&l.grid);
        let inner = l.rows_height(shown.len());
        if self.follow && !shown.is_empty() && self.of.zone == OpsZone::Grid {
            let c = l.card_rect(self.of.card, 0.0);
            if c.bottom() - self.scroll > l.grid.bottom() {
                self.scroll = c.bottom() - l.grid.bottom();
            } else if c.y - self.scroll < l.grid.y {
                self.scroll = c.y - l.grid.y;
            }
            self.follow = false;
        }
        // The scroll bar beside the grid: the wheel over the cards, a drag of its thumb (a menu over the page has both)
        if !self.overlay_open() {
            let mut top = self.scroll;
            let ink = Ink { cx, face: &self.face };
            widgets::scrollbar(&ink, ui, egui::Id::new("ops-grid-bar"), area, cx.rect(&l.scroll_bar), area.height(), inner, &mut top, &[]);
            if top != self.scroll {
                self.scroll = top;
                self.follow = false;
            }
        }
        self.scroll = self.scroll.clamp(0.0, (inner - area.height()).max(0.0));
        let gcx = Cx { ctx: cx.ctx.clone(), p: cx.p.with_clip_rect(area), u: cx.u, origin: cx.origin };
        let mut tip = None;
        for (n, &k) in shown.iter().enumerate() {
            let card = l.card_rect(n, self.scroll);
            if card.bottom() < l.grid.y || card.y > l.grid.bottom() {
                continue;
            }
            let parts = lay::card_parts(card, l.card_u);
            let op = self.ops[k].clone();
            let unfit = !roster_model::fit(&op);
            let full = gcx.rect(&card);
            let hit = full.intersect(area);
            let resp = hit.is_positive().then(|| ui.interact(hit, egui::Id::new(("card", k)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand));
            // A card dragged: its man, to a team, a place of one, or the FAVORITES chip
            if resp.as_ref().is_some_and(|r| r.drag_started()) && !self.overlay_open() && self.of.carry.is_none() && !self.drag_spent {
                self.drag = Some(super::dnd::Payload::Operator(k));
            }
            let hovered = resp.as_ref().is_some_and(|r| r.hovered()) && !self.overlay_open();
            let name_r = gcx.rect(&parts.name);
            self.fill(&gcx, name_r, if hovered { RAISED } else { PANEL });
            // The face: every head the same share of the card's width, the picture's own ground past its edge
            let head = gcx.rect(&parts.head);
            let tex = if unfit { self.tex_grey(&cx.ctx, &op.headshot) } else { self.tex(&cx.ctx, &op.headshot, false) };
            let ground = self.grounds.get(&(op.headshot.clone(), u8::from(unfit) << 1)).copied().unwrap_or(Color32::BLACK);
            gcx.p.rect_filled(head, 0.0, ground);
            if let Some(t) = &tex {
                let (dest, uv) = self.card_face(&op.headshot, head).unwrap_or((head, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))));
                gcx.p.image(t.id(), dest, uv, Color32::WHITE);
            }
            if self.specialty.is_none() {
                let word = self.headings.get(roster_model::specialty_of(&op, &self.headings)).cloned().unwrap_or_default();
                let tag = Rect::from_min_size(head.min, egui::vec2(self.text_w(&gcx, 10, &word) + 10.0 * u, 16.0 * u));
                self.fill(&gcx, tag, Color32::from_black_alpha(190));
                self.say_in(&gcx, 10, tag, Align::Center, 0.0, &word, DIM);
            }
            if let Some(m) = rp::on_roster(&self.plan, &op).filter(|_| !op.reserve) {
                let t = self.plan.members[m].team.clamp(0, 3) as usize;
                if (0..4).contains(&self.plan.members[m].team) {
                    let band = gcx.rect(&parts.band);
                    self.fill(&gcx, band, self.team_colour(t));
                    let place = roster_model::bar(&self.plan)[t].iter().position(|x| *x == m).map_or(0, |p| p + 1);
                    self.say_in(&gcx, 12, band, Align::Min, 8.0 * u, &format!("{} {place}", self.team_word(t)), self.on_team(t));
                }
            }
            if op.health > 0 {
                let hs = gcx.rect(&parts.health);
                self.fill(&gcx, hs, Color32::from_black_alpha(190));
                let (word, c) = self.health_word(op.health);
                self.say_in(&gcx, 12, hs, Align::Center, 0.0, &word, c);
            }
            let mut badge_left = head.right();
            if let Some(t) = roster_model::tier(&op) {
                let badge = Rect::from_min_size(Pos2::new(head.right() - 22.0 * u, head.top()), egui::vec2(22.0 * u, 16.0 * u));
                self.fill(&gcx, badge, Color32::from_black_alpha(190));
                self.say_in(&gcx, 12, badge, Align::Center, 0.0, &t.to_string(), if t == 'S' { ACCENT } else { TEXT });
                badge_left = badge.left();
            }
            // A favourite's star, left of the tier
            if self.favs.has_operator(&op.actor) {
                let ink = Ink { cx: &gcx, face: &self.face };
                widgets::star(&ink, Pos2::new(badge_left - STAR_R * u - 4.0 * u, head.top() + 8.0 * u), STAR_R, true);
            }
            let (name_size, surname) = self.card_name(&gcx, name_r, &op.name);
            self.say_in(&gcx, name_size, name_r, Align::Min, 8.0 * u, &surname, if unfit { DIM } else { TEXT });
            if let Some(resp) = &resp {
                if !self.overlay_open() {
                    if crate::launcher::mouse::adopts(ui.ctx(), resp.rect) {
                        self.of.zone = OpsZone::Grid;
                        self.of.card = n;
                    }
                    if resp.double_clicked() {
                        self.card_double_click(k);
                    } else if resp.clicked() {
                        self.of.zone = OpsZone::Grid;
                        self.of.card = n;
                        self.sel = Some(k);
                    }
                    if resp.secondary_clicked() && !self.right_spent {
                        self.of.zone = OpsZone::Grid;
                        self.of.card = n;
                        self.sel = Some(k);
                        let at = resp.interact_pointer_pos().unwrap_or(full.center()) - cx.origin;
                        let size = self.page_size;
                        self.open_card_menu(k, at, size);
                    }
                }
            }
            // The card under the pointer: lit, its own button (the dossier's ADD or SWAP IN), and its tooltip
            if hovered && self.card_menu.is_none() {
                gcx.p.rect_stroke(full, 0.0, egui::Stroke::new(u.max(1.0), super::tokens::HOVER), egui::StrokeKind::Inside);
                let label = match roster_model::primary(&self.plan, &op, &self.ops, k, self.target, self.roster_total()) {
                    Primary::Add(_) => Some("ADD"),
                    Primary::SwapIn => Some("SWAP IN"),
                    _ => None,
                };
                if let Some(label) = label {
                    let ink = Ink { cx: &gcx, face: &self.face };
                    let mut g = self.glyphs.borrow_mut();
                    let pressed = widgets::hover_button(&ink, &mut g, self.prompt_set, ui, egui::Id::new(("card-add", k)), full, label, Action::Confirm).clicked();
                    drop(g);
                    if pressed {
                        self.sel = Some(k);
                        self.ops_primary(k);
                    }
                }
                tip = Some((k, full.right_top() + egui::vec2(4.0 * u, 40.0 * u)));
            }
            if self.of.zone == OpsZone::Grid && self.of.card == n && !self.overlay_open() {
                self.ring(&gcx, full);
            }
        }
        // A row cut by the grid's foot ends on a soft fade into the page's ground
        if inner - self.scroll > area.height() + 0.5 {
            let h = GRID_FADE * u;
            let (top, clear) = (area.bottom() - h, Color32::TRANSPARENT);
            let mut mesh = egui::epaint::Mesh::default();
            for (y, c) in [(top, clear), (area.bottom(), BG)] {
                mesh.colored_vertex(Pos2::new(area.left(), y), c);
                mesh.colored_vertex(Pos2::new(area.right(), y), c);
            }
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            gcx.p.add(egui::Shape::mesh(mesh));
        }
        if let Some((k, at)) = tip {
            let op = &self.ops[k];
            let spec = title(&op.specialty);
            let rating = roster_model::rating(op).map(|r| format!("Rating {r:.0}{}", roster_model::tier(op).map(|t| format!(" ({t})")).unwrap_or_default()));
            let (health, _) = self.health_word(op.health);
            let mut body = vec![format!("{spec} · {}", title(&op.nationality))];
            body.extend(rating);
            body.push(title(&health));
            widgets::tooltip(&self.ink(cx), at, &[], &body, Some(DRAG_HINT));
        }
    }

    fn draw_dossier(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Ops) {
        let d = &l.dossier;
        let u = l.shared.u;
        if l.overlay && !self.bio_open {
            return;
        }
        let panel = cx.rect(&d.panel);
        self.fill(cx, panel, PANEL);
        let Some(k) = self.sel else {
            self.say_in(cx, 16, panel, Align::Center, 0.0, "No operatives", DIM);
            return;
        };
        let op = self.ops[k].clone();
        let unfit = !roster_model::fit(&op);
        let head = cx.rect(&d.head);
        cx.p.rect_filled(head, 0.0, Color32::BLACK);
        let tex = if unfit { self.tex_grey(&cx.ctx, &op.headshot) } else { self.tex(&cx.ctx, &op.headshot, true) };
        if let Some(t) = &tex {
            cx.p.image(t.id(), head, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        let (first, last) = (Self::first_name(&op.name), Self::surname(&op.name));
        self.say(cx, 16, cx.rect(&d.first_name).left_top(), Align::Min, &first, DIM);
        // The surname at twice OCRB18's size would not fit a long one: it is cut to the column
        let sr = cx.rect(&d.surname);
        let (size, scale) = super::bitmap_text::scale_for(18, super::bitmap_text::Typeface::pixels(&cx.ctx, u));
        let surname = lay::fit(&last, sr.width(), |t| self.face.width_at(&cx.ctx, size, scale * 2, t));
        self.say_double(cx, 18, sr.left_top(), &surname, TEXT);
        let flag = cx.rect(&d.flag);
        if let Some(t) = self.tex(&cx.ctx, &op.flag, false) {
            cx.p.image(t.id(), flag, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        let (status, status_c) = self.health_word(op.health);
        let fields = [("SPECIALTY", op.specialty.to_ascii_uppercase(), TEXT), ("NATIONALITY", op.nationality.to_ascii_uppercase(), TEXT), ("ID", op.id.clone(), DIM), ("STATUS", status, status_c)];
        for (f, (label, value, colour)) in d.fields.iter().zip(fields) {
            let r = cx.rect(f);
            self.say(cx, 12, r.left_top(), Align::Min, label, DIM);
            self.say(cx, 16, Pos2::new(r.left(), r.top() + 16.0 * u), Align::Min, &value, colour);
        }
        let bio = rp::bio_text(&op.bio);
        let excerpt: String = bio.lines().skip(1).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
        self.body(cx, cx.rect(&d.bio), 13.0, 3, &excerpt, DIM);
        // The tabs: STATS, HISTORY, MEDICAL (the game's words); a click or R3 changes the tab
        for (n, key) in TAB_KEYS.iter().enumerate() {
            let r = cx.rect(&d.tabs[n]);
            let word = self.tables.text(key).to_ascii_uppercase();
            if widgets::tab(&self.ink(cx), ui, egui::Id::new(("dossier-tab", n)), r, &word, None, self.dossier_tab == n).clicked() && !self.overlay_open() {
                self.dossier_tab = n;
            }
        }
        let tab_box = cx.rect(&d.tab_box);
        match self.dossier_tab {
            // HISTORY: the biography after its first line (the name)
            1 => {
                let text: String = rp::bio_text(&op.bio).lines().skip(1).map(str::trim).collect::<Vec<_>>().join("\n");
                if self.history_at.0 != k {
                    self.history_at = (k, 0.0);
                }
                let mut top = self.history_at.1;
                self.history_more = self.text_scroll(ui, cx, "dossier-history", tab_box, 14.0, &text, BODY, &mut top);
                self.history_at.1 = top;
            }
            // MEDICAL: date of birth, height, weight, hair, eyes, gender, a dashed line and the health word
            2 => {
                let words = ["OPS_DOB", "OPS_HEIGHT", "OPS_WEIGHT", "OPS_HAIR", "OPS_EYES", "OPS_GENDER"].map(|k| self.tables.text(k));
                let (health, health_c) = self.health_word(op.health);
                let rows = rp::medical_rows(&op, [&words[0], &words[1], &words[2], &words[3], &words[4], &words[5]], &"-".repeat(crate::shell::roster_ui::MEDICAL_DASHES), &health);
                for (n, (label, value)) in rows.iter().enumerate() {
                    let y = tab_box.top() + n as f32 * MEDICAL_ROW * u;
                    self.say(cx, 12, Pos2::new(tab_box.left(), y), Align::Min, label, if n + 1 == rows.len() { health_c } else { DIM });
                    self.say(cx, 16, Pos2::new(tab_box.left() + MEDICAL_VALUE_X * u, y - 2.0 * u), Align::Min, value, TEXT);
                }
            }
            _ => {}
        }
        // The ten statistics: label, value, and a bar of the band's colour over its track (a wound's loss in grey)
        let shown = rp::shown_stats(&op);
        for (n, (key, _)) in rp::STATS.iter().enumerate().filter(|_| self.dossier_tab == 0) {
            let r = cx.rect(&d.stats[n / 5][n % 5]);
            let base = op.stats[n].unwrap_or(0);
            let now = shown[n].unwrap_or(0);
            self.say(cx, 12, r.left_top(), Align::Min, &self.tables.text(key).to_ascii_uppercase(), self.colour("RSC_PMR_STAT_LABEL_TEXT"));
            self.say(cx, 16, Pos2::new(r.right(), r.top() - 4.0 * u), Align::Max, &now.to_string(), TEXT);
            let bar = Rect::from_min_size(Pos2::new(r.left(), r.top() + 20.0 * u), egui::vec2(r.width(), 6.0 * u));
            let band = rp::band(now);
            cx.p.rect_filled(bar, 0.0, self.colour(&format!("RSC_PMR_STAT_{band}_LOW")));
            let part = |v: u32| Rect::from_min_size(bar.min, egui::vec2(bar.width() * (v.min(100) as f32 / 100.0), bar.height()));
            if base > now {
                cx.p.rect_filled(part(base), 0.0, Color32::from_gray(90));
            }
            cx.p.rect_filled(part(now), 0.0, self.colour(&format!("RSC_PMR_STAT_{band}")));
        }
        // The one button
        let btn = cx.rect(&d.button);
        let primary = roster_model::primary(&self.plan, &op, &self.ops, k, self.target, self.roster_total());
        let team_of = |m: i32| if (0..4).contains(&m) { format!(" FROM {}", self.team_word(m as usize)) } else { String::new() };
        let (label, fill, ink, live) = match primary {
            Primary::Add(t) => (format!("ADD TO {}", self.team_word(t)), self.team_colour(t), self.on_team(t), true),
            Primary::Remove(_, team) => (format!("REMOVE{}", team_of(team)), RAISED, TEXT, true),
            Primary::SwapIn => ("SWAP IN".to_string(), RAISED, TEXT, true),
            Primary::Unfit => ("Not fit for this mission".to_string(), PANEL, DIM, false),
            Primary::None => (String::new(), PANEL, DIM, false),
        };
        if !label.is_empty() {
            self.round(cx, btn, 4.0, fill);
            if !live {
                self.outline(cx, btn, 1.0, LINE);
            }
            if live && self.dossier_key() {
                // On a light team colour (dark words) the picture is dark too, as on an ACCENT button
                let at = Pos2::new(btn.left() + 8.0 * u, btn.center().y - 12.0 * u);
                if ink == BG { self.keycap_on_accent(cx, at, "A") } else { self.keycap(cx, at, "A") };
                // The words start after the key as drawn (a keycap can be wider than a picture)
                let (inset, label) = self.cmp_label(cx, btn, "A", &label);
                self.say_in(cx, 12, btn, Align::Min, inset, &label, ink);
            } else if live {
                // A on the focus does something else here: the button keeps its click, with no key shown
                let label = lay::fit(&label, btn.width() - 16.0 * u, |t| self.text_w(cx, 12, t));
                self.say_in(cx, 12, btn, Align::Min, 8.0 * u, &label, ink);
            } else {
                self.say_in(cx, 12, btn, Align::Center, 0.0, &label, ink);
            }
            if primary == Primary::SwapIn {
                self.body(cx, Rect::from_min_size(Pos2::new(btn.right() + 16.0 * u, btn.top() + 8.0 * u), egui::vec2(220.0 * u, 20.0 * u)), 14.0, 1, FULL_NOTE, DIM);
            }
            if live && ui.interact(btn, egui::Id::new("primary"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.ops_primary(k);
            }
        }
    }

    /// A line at twice the font's size (a name in the dossier): the listed size drawn on pixels two across
    fn say_double(&self, cx: &Cx, listed: u32, at: Pos2, text: &str, colour: Color32) {
        let (size, scale) = super::bitmap_text::scale_for(listed, super::bitmap_text::Typeface::pixels(&cx.ctx, cx.u));
        self.face.draw_at(&cx.ctx, &cx.p, size, scale * 2, at, Align::Min, text, colour);
    }

    /// The whole biography over the grid (X on a card)
    fn draw_bio(&mut self, ui: &egui::Ui, cx: &Cx, l: &lay::Ops) {
        let Some(op) = self.sel.and_then(|k| self.ops.get(k)).cloned() else { return };
        let r = cx.rect(&R::new(l.grid.x, l.grid.y, l.grid.w, l.grid.h));
        let u = l.shared.u;
        cx.p.rect_filled(r, 4.0 * u, BG);
        cx.p.rect_stroke(r, 4.0 * u, egui::Stroke::new(2.0 * u, FOCUS), egui::StrokeKind::Inside);
        self.say(cx, 18, Pos2::new(r.left() + 20.0 * u, r.top() + 16.0 * u), Align::Min, &Self::surname(&op.name), TEXT);
        self.body(cx, Rect::from_min_max(Pos2::new(r.left() + 20.0 * u, r.top() + 56.0 * u), Pos2::new(r.right() - 20.0 * u, r.bottom() - 16.0 * u)), 15.0, 40, &rp::bio_text(&op.bio), BODY);
        if ui.interact(r, egui::Id::new("bio"), Sense::click()).clicked() {
            self.bio_open = false;
        }
    }
}

/// A word in capitals as a title (`SELF-CONTROL` is `Self-control`)
fn title(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::title;

    #[test]
    fn a_stat_name_is_a_title() {
        assert_eq!(title("SELF-CONTROL"), "Self-control");
        assert_eq!(title("Assault"), "Assault");
        assert_eq!(title(""), "");
    }
}

#[cfg(test)]
mod flow_tests {
    use super::super::ops_gear::tests::bare;
    use super::*;

    fn men(n: usize) -> Vec<String> {
        (0..n).map(|k| format!("M{k}")).collect()
    }

    fn og_with(n: usize) -> (tempfile::TempDir, OpsGear) {
        let names = men(n);
        let pairs: Vec<(&str, &str)> = names.iter().map(|m| (m.as_str(), if m.ends_with('1') { "SNIPER" } else { "ASSAULT" })).collect();
        bare(&pairs)
    }

    fn shown(og: &OpsGear) -> Vec<usize> {
        og.shown_cards()
    }

    fn press(og: &mut OpsGear, a: Action) -> Out {
        let s = shown(og);
        og.ops_action(a, &s, 7)
    }

    #[test]
    fn a_adds_the_card_to_the_target_team_and_y_changes_the_target() {
        let (_d, mut og) = og_with(10);
        press(&mut og, Action::Confirm);
        assert_eq!(roster_model::bar(&og.plan)[0].len(), 1);
        press(&mut og, Action::Y);
        assert_eq!(og.target, 1);
        press(&mut og, Action::Move(focus::Dir::Right));
        press(&mut og, Action::Confirm);
        assert_eq!(roster_model::bar(&og.plan)[1].len(), 1);
        // The same man again removes him
        press(&mut og, Action::Confirm);
        assert_eq!(og.plan.members.len(), 1);
    }

    #[test]
    fn a_on_a_full_roster_asks_who_leaves_and_b_cancels() {
        let (_d, mut og) = og_with(10);
        og.fill_roster(8);
        og.of.card = 8;
        og.sel = Some(8);
        press(&mut og, Action::Confirm);
        assert_eq!(og.swap, Some(8));
        assert_eq!(og.of.zone, OpsZone::Bar);
        assert_eq!(press(&mut og, Action::Back), Out::Stay);
        assert_eq!((og.swap, og.of.zone), (None, OpsZone::Grid));
        assert_eq!(og.plan.members.len(), 8);
    }

    #[test]
    fn a_on_a_bar_cell_swaps_the_waiting_man_in() {
        let (_d, mut og) = og_with(10);
        og.fill_roster(8);
        og.of.card = 8;
        og.sel = Some(8);
        press(&mut og, Action::Confirm);
        // The focus starts on the first man of the first team with one; he leaves
        let (t, p) = focus::cell_of(og.of.cell, og.team_size);
        let leaving = roster_model::bar(&og.plan)[t][p];
        let name = og.plan.members[leaving].name.clone();
        press(&mut og, Action::Confirm);
        assert_eq!(og.swap, None);
        assert!(!og.plan.members.iter().any(|m| m.name == name));
        assert!(og.plan.members.iter().any(|m| m.name == "M8, X"));
        assert_eq!(og.plan.members.len(), 8);
    }

    #[test]
    fn x_opens_the_biography_and_b_closes_it_before_leaving() {
        let (_d, mut og) = og_with(3);
        press(&mut og, Action::X);
        assert!(og.bio_open);
        assert_eq!(press(&mut og, Action::Back), Out::Stay);
        assert!(!og.bio_open);
        assert_eq!(press(&mut og, Action::Back), Out::Back, "the launcher's site map says where");
    }

    #[test]
    fn the_shoulders_move_between_tabs_and_start_plays() {
        let (_d, mut og) = og_with(3);
        assert_eq!(press(&mut og, Action::LB), Out::Tab(Page::Briefing));
        assert_eq!(press(&mut og, Action::RB), Out::Tab(Page::Gear));
        og.fill_roster(1);
        og.header.mission = "M".to_string();
        assert_eq!(press(&mut og, Action::Start), Out::Play);
    }

    #[test]
    fn the_triggers_step_the_specialty_filter_round_all_and_the_five() {
        let (_d, mut og) = og_with(10);
        press(&mut og, Action::RT);
        assert_eq!(og.specialty, Some(0));
        press(&mut og, Action::RT);
        assert_eq!(og.specialty, Some(1));
        assert_eq!(shown(&og), [1]);
        press(&mut og, Action::LT);
        press(&mut og, Action::LT);
        assert_eq!(og.specialty, None);
        press(&mut og, Action::LT);
        assert_eq!(og.specialty, Some(4));
    }

    #[test]
    fn x_on_the_bar_makes_a_leader_and_y_moves_him_to_the_next_team() {
        let (_d, mut og) = og_with(10);
        og.fill_roster(3);
        // M0 and M1 are on BLUE, M2 on RED; the focus on BLUE's second place
        og.of.zone = OpsZone::Bar;
        og.of.cell = focus::cell_at(0, 1, og.team_size);
        press(&mut og, Action::X);
        assert_eq!(og.plan.members[roster_model::bar(&og.plan)[0][0]].name, "M1, X");
        assert!(og.prompts(Page::Operators).contains(&("Y", "Next team")), "the bar's prompt says what Y does there");
        press(&mut og, Action::Y);
        assert_eq!(og.members(), 3, "Y moves, it does not remove");
        assert_eq!(roster_model::bar(&og.plan)[0].len(), 1);
        assert_eq!(roster_model::bar(&og.plan)[1].len(), 2);
    }

    #[test]
    fn a_scroll_moves_a_longer_history_and_otherwise_the_cards() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        og.dossier_tab = 1;
        press(&mut og, Action::Scroll(1.0));
        assert_eq!(og.history_at.1, 0.0, "a history that fits: the cards scroll");
        og.history_more = true;
        let cards = og.scroll;
        press(&mut og, Action::Scroll(1.0));
        assert!(og.history_at.1 > 0.0 && og.scroll == cards);
    }

    #[test]
    fn scrolling_with_the_right_stick_moves_the_grid() {
        let (_d, mut og) = og_with(3);
        press(&mut og, Action::Scroll(1.0));
        assert!(og.scroll > 0.0);
    }

    #[test]
    fn the_biography_blocks_the_page_under_it() {
        let (_d, mut og) = og_with(10);
        press(&mut og, Action::X);
        assert!(og.bio_open);
        press(&mut og, Action::Confirm);
        assert!(og.plan.members.is_empty(), "A does not add a man under the biography");
        press(&mut og, Action::Move(focus::Dir::Right));
        assert_eq!(og.of.card, 0, "nor does the grid move");
    }

    #[test]
    fn a_pending_swap_holds_the_bar_and_ignores_leader_and_team_keys() {
        let (_d, mut og) = og_with(10);
        og.fill_roster(8);
        og.of.card = 8;
        og.sel = Some(8);
        press(&mut og, Action::Confirm);
        let before = roster_model::bar(&og.plan);
        press(&mut og, Action::Move(focus::Dir::Up));
        assert_eq!((og.swap, og.of.zone), (Some(8), OpsZone::Bar), "Up does not leave a pending swap");
        press(&mut og, Action::Move(focus::Dir::Right));
        press(&mut og, Action::X);
        press(&mut og, Action::Y);
        assert_eq!(roster_model::bar(&og.plan), before);
    }

    #[test]
    fn the_ring_stays_on_the_picked_man_when_the_list_is_sorted() {
        let (_d, mut og) = og_with(10);
        og.ops[5].stats[0] = Some(99);
        og.sel = Some(5);
        og.of.card = 5;
        og.sort = OpsSort::Stat(0);
        let s = shown(&og);
        og.refocus(&s);
        assert_eq!(s[0], 5);
        assert_eq!((og.of.card, og.sel), (0, Some(5)));
    }

    #[test]
    fn start_plays_only_with_a_squad_and_a_mission() {
        let (_d, mut og) = og_with(3);
        assert_eq!(press(&mut og, Action::Start), Out::Stay, "no one on the roster");
        og.fill_roster(1);
        assert_eq!(press(&mut og, Action::Start), Out::Stay, "no mission picked");
        og.header.mission = "Cruise Ship".to_string();
        assert_eq!(press(&mut og, Action::Start), Out::Play);
        assert!(og.can_play());
    }

    #[test]
    fn removing_a_man_keeps_the_gear_screen_on_the_same_man() {
        let (_d, mut og) = og_with(3);
        og.fill_roster(3);
        og.member = 1;
        assert!(og.remove_member(0));
        assert_eq!(og.plan.members[og.member].name, "M1, X");
        og.member = 1;
        assert!(og.remove_member(1));
        assert!(og.member < og.plan.members.len());
    }

    #[test]
    fn remove_takes_the_lit_card_or_bar_face_off_the_roster_and_promotes_the_next_leader() {
        let (_d, mut og) = bare(&[("A", "ASSAULT"), ("B", "ASSAULT"), ("C", "SNIPER")]);
        og.fill_roster(3);
        let leader = og.bar_member(focus::cell_at(0, 0, og.team_size)).unwrap();
        let second = og.bar_member(focus::cell_at(0, 1, og.team_size)).unwrap();
        let second_name = og.plan.members[second].name.clone();
        let (shown, cols) = (roster_model::visible(&og.ops, &og.headings, None, og.sort, None, None), 4);
        // On the bar: the leader leaves, the next man leads
        og.of.zone = OpsZone::Bar;
        og.of.cell = focus::cell_at(0, 0, og.team_size);
        og.ops_action(Action::Remove, &shown, cols);
        assert_eq!(og.members(), 2);
        let now_first = og.bar_member(focus::cell_at(0, 0, og.team_size)).unwrap();
        assert_eq!(og.plan.members[now_first].name, second_name);
        assert!(leader < 3);
        // In the gallery: the lit card's man leaves
        og.of.zone = OpsZone::Grid;
        og.sel = shown.iter().copied().find(|k| rp::on_roster(&og.plan, &og.ops[*k]).is_some());
        og.ops_action(Action::Remove, &shown, cols);
        assert_eq!(og.members(), 1);
        // A card of a man who is not on the roster does nothing
        og.sel = shown.iter().copied().find(|k| rp::on_roster(&og.plan, &og.ops[*k]).is_none());
        og.ops_action(Action::Remove, &shown, cols);
        assert_eq!(og.members(), 1);
    }
}
