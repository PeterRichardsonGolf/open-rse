//! The seven added pages in the options window (`pages`): the three buttons that hold them, one stop of the
//! focus a row, the HUD page's looks, its preview of the game and its notes.

use super::pages::{self, HudLook, LOOKS, PAGES};
use super::*;
use crate::binds::Input;

/// How many added page buttons the tab column holds
pub(super) const SLOTS: usize = 3;
/// The HUD page's lower frame, its preview's frame and the picture in it
const LOWER_FRAME: [f32; 4] = [174.0, 304.0, 436.0, 160.0];
const PREVIEW_FRAME: [f32; 4] = [324.0, 304.0, 286.0, 160.0];
pub(super) const PREVIEW: [f32; 4] = [325.0, 305.0, 284.0, 158.0];
/// The notes beside it: their left, first line, width, line step and most lines
const NOTES_X: f32 = 180.0;
const NOTES_Y: f32 = 309.0;
const NOTES_W: f32 = 138.0;
const NOTES_STEP: f32 = 12.0;
const NOTES_LINES: usize = 7;
const CHANGED_Y: f32 = 394.0;
const HOLD_Y: [f32; 2] = [409.0, 421.0];
const RESET_Y: [f32; 2] = [437.0, 449.0];
/// The notes' colours: a tip's, a button's first line and its second
const NOTE: Rgb = [248, 192, 0];
const NOTE_KEY: Rgb = [248, 248, 0];
const NOTE_WHAT: Rgb = [197, 151, 0];
/// The words on SET THIS PAGE BACK's button
const BACK_TEXT: [u8; 3] = [230, 230, 230];
/// A slider's number: where it ends, and how far under its row's top
const NUMBER_RIGHT: f32 = 453.0;
const NUMBER_Y: f32 = 5.0;
/// The tab column's slots for the wheel
const SLOT_COLUMN: [f32; 4] = [24.0, 347.0, 151.0, 78.0];
const MENU_SIZE: &str = "menu_scale";
const NO_MISSION: &str = "Start a mission to see the HUD here.";
const HUD_SIZE_ORIGINAL_TIP: &str = "How large the lines of text are. The strip has its own size.";

/// The values the player had set in each look, as it was left
pub(super) type KeptLooks = [Option<Vec<(&'static str, String)>>; 3];

/// Those of the running game: the menus and the menu over a mission are each their own shell, and share these
pub(super) fn kept_in_this_run() -> std::sync::Arc<std::sync::Mutex<KeptLooks>> {
    static KEPT: std::sync::OnceLock<std::sync::Arc<std::sync::Mutex<KeptLooks>>> = std::sync::OnceLock::new();
    KEPT.get_or_init(Default::default).clone()
}

/// What the options window keeps of our pages while it is open
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct OurState {
    /// The first page the three buttons show
    pub first: usize,
    /// SET THIS PAGE BACK pressed once: its widget
    armed: Option<usize>,
    /// The button held that shows the HUD full size
    peek: bool,
}

fn our_page(key: &str) -> Option<usize> {
    PAGES.iter().position(|p| p.0 == key)
}

/// Two of the console's words for one value (a number by its size, a name by its letters)
fn same(a: &str, b: &str) -> bool {
    match (a.parse::<f32>(), b.parse::<f32>()) {
        (Ok(a), Ok(b)) => (a - b).abs() < 0.005,
        _ => a.eq_ignore_ascii_case(b),
    }
}

impl Shell {
    /// The added page the options window shows
    pub(super) fn open_our_page(&self) -> Option<&'static str> {
        let o = self.options.as_ref()?;
        our_page(&o.page).map(|k| PAGES[k].0)
    }

    /// A setting's value as the console takes it
    pub fn word_of(&self, name: &str) -> Option<String> {
        Some(match self.cvars.get(name)? {
            Cvar::Bool(b) => (*b as u8).to_string(),
            Cvar::Float { value, .. } => value.to_string(),
            Cvar::Int { value, choices } => choices.get(*value).cloned().unwrap_or_else(|| value.to_string()),
            Cvar::Name { value, names, .. } => names.get(*value)?.clone(),
        })
    }

    /// Sets a setting to a console word: the window's copy of it and the game's
    fn write_word(&mut self, name: &str, word: &str) {
        let Some(cvar) = self.cvars.get_mut(name) else { return };
        let mut line = word.to_string();
        match cvar {
            Cvar::Bool(b) => {
                *b = !matches!(word, "0" | "off" | "false");
                line = (*b as u8).to_string();
            }
            Cvar::Float { value, .. } => {
                let Ok(v) = word.parse() else { return };
                *value = v;
            }
            Cvar::Int { value, choices } => {
                let Some(k) = word.parse().ok().or_else(|| choices.iter().position(|c| c.eq_ignore_ascii_case(word))) else { return };
                *value = k;
            }
            Cvar::Name { value, names, .. } => {
                let Some(k) = names.iter().position(|n| n.eq_ignore_ascii_case(word)) else { return };
                *value = k;
                line = crate::command::quote(&names[k]);
            }
        }
        self.effects.push(Effect::Cvar(format!("{name} {line}")));
    }

    fn original_hud(&self) -> bool {
        self.word_of("hud_style").is_some_and(|w| w.eq_ignore_ascii_case("original") || w == "1")
    }

    /// The HUD LOOK shown
    pub(super) fn look_now(&self) -> HudLook {
        let scale = self.word_of("hud_strip_scale").and_then(|w| w.parse().ok()).unwrap_or(1.0);
        pages::look_in_use(!self.original_hud(), scale, &self.word_of("hud_look").unwrap_or_default())
    }

    /// What a look writes on this display: ORIGINAL's strip keeps its share of the screen in any video mode
    fn look_values(&self, look: HudLook) -> Vec<(&'static str, String)> {
        pages::look_table(look)
            .iter()
            .map(|&(n, w)| match (look, n) {
                (HudLook::Original, "hud_strip_scale") => (n, pages::original_strip_scale(self.framebuffer, Some(self.strip_mode)).to_string()),
                _ => (n, w.to_string()),
            })
            .collect()
    }

    /// Whether any setting differs from the look shown
    pub fn look_changed(&self) -> bool {
        self.look_values(self.look_now()).iter().any(|(n, w)| self.word_of(n).is_some_and(|now| !same(&now, w)))
    }

    /// Picks a look: the one left keeps the player's values, the one taken gives them back
    pub(super) fn apply_look(&mut self, k: usize) {
        let Some(&next) = LOOKS.get(k) else { return };
        let now = self.look_now();
        let place = |l| LOOKS.iter().position(|x| *x == l).unwrap_or(0);
        if next == now {
            // Nothing changes, but these are the values the player wants kept
            self.choose(next, self.look_values(next).into_iter().map(|(n, _)| n).collect());
            return;
        }
        // The classic looks set the menus' size and MODERN does not: it is kept with the look that is left, to come back with it
        let keys: Vec<&'static str> = self.look_values(now).into_iter().map(|(n, _)| n).collect();
        let more = (!keys.contains(&MENU_SIZE)).then_some(MENU_SIZE);
        let kept: Vec<(&'static str, String)> = keys.into_iter().chain(more).filter_map(|n| Some((n, self.word_of(n)?))).collect();
        self.kept_looks()[place(now)] = Some(kept);
        let tuned = self.kept_looks()[place(next)].clone();
        self.write_look(next, tuned.unwrap_or_else(|| self.look_values(next)));
    }

    fn kept_looks(&self) -> std::sync::MutexGuard<'_, KeptLooks> {
        self.looks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Records the look picked and marks it, with its values `names`, to be saved as they stand
    fn choose(&mut self, look: HudLook, mut names: Vec<&'static str>) {
        self.write_word("hud_look", pages::look_word(look));
        names.push("hud_look");
        self.effects.push(Effect::Chosen(names));
    }

    /// Writes a look's values, and builds the rows again for the HUD in use
    fn write_look(&mut self, look: HudLook, values: Vec<(&'static str, String)>) {
        let row = self.focus_row();
        let names = values.iter().map(|(n, _)| *n).collect();
        for (n, w) in values {
            self.write_word(n, &w);
        }
        self.choose(look, names);
        self.options_widgets = self.build_options_widgets();
        if let Some(row) = row {
            self.focus = self.row_stops().into_iter().find(|&i| self.row_name(i).as_deref() == Some(row.as_str()));
        }
    }

    /// The look in use again, the values changed in it forgotten
    fn restore_look(&mut self) {
        let now = self.look_now();
        let place = LOOKS.iter().position(|x| *x == now).unwrap_or(0);
        self.kept_looks()[place] = None;
        self.write_look(now, self.look_values(now));
    }

    // ------------------------------------------------------------------ rows

    /// The rows' stops on the added page shown, top to bottom: each row's one control (a slider's left arrow)
    fn row_stops(&self) -> Vec<usize> {
        let Some(page) = self.open_our_page() else { return Vec::new() };
        let mut stops: Vec<usize> = (0..self.options_widgets.len())
            .filter(|&i| {
                let w = &self.options_widgets[i];
                w.id >= EXTRA_ID && w.page.as_deref() == Some(page) && matches!(w.kind, Kind::Button | Kind::TextButton | Kind::Dropdown) && self.row_name(i).is_some() && w.bitmap.as_deref() != Some("opt_rarrow")
            })
            .collect();
        stops.sort_by_key(|&i| self.options_widgets[i].y);
        stops
    }

    /// What a control sets: its setting, `look` for HUD LOOK, `back` for SET THIS PAGE BACK
    fn row_name(&self, i: usize) -> Option<String> {
        let w = self.options_widgets.get(i)?;
        match w.rule.as_deref() {
            Some(rule @ ("look" | "back")) => Some(rule.to_string()),
            _ => w.cvar.clone(),
        }
    }

    /// The stop of the row the focus is on, on an added page
    fn focused_stop(&self) -> Option<usize> {
        let f = self.focus?;
        let w = self.options_widgets.get(f)?;
        let page = self.open_our_page()?;
        if w.page.as_deref() != Some(page) || w.id < EXTRA_ID {
            return None;
        }
        self.row_stops().into_iter().find(|&i| self.options_widgets[i].y.abs_diff(w.y) <= 2)
    }

    /// The row the focus is on, by what it sets
    pub fn focus_row(&self) -> Option<String> {
        self.row_name(self.focused_stop()?)
    }

    pub(super) fn first_row(&self) -> Option<usize> {
        self.row_stops().first().copied()
    }

    /// Up and down go from row to row without wrapping, left and right change the row's value; false when
    /// the focus is on no added row
    pub(super) fn our_nav(&mut self, dir: Dir) -> bool {
        let Some(at) = self.focused_stop() else { return false };
        let stops = self.row_stops();
        let k = stops.iter().position(|&i| i == at).unwrap_or(0);
        match dir {
            Dir::Up => self.focus = Some(stops[k.saturating_sub(1)]),
            Dir::Down => self.focus = Some(stops[(k + 1).min(stops.len() - 1)]),
            Dir::Left => self.change_row(at, false),
            Dir::Right => self.change_row(at, true),
        }
        self.disarm();
        true
    }

    fn change_row(&mut self, i: usize, up: bool) {
        let w = self.options_widgets[i].clone();
        if w.rule.as_deref() == Some("back") {
            return;
        }
        if w.kind == Kind::Dropdown {
            let at = self.pick_of(&w);
            let to = if up { (at + 1).min(w.item_keys.len().saturating_sub(1)) } else { at.saturating_sub(1) };
            if to != at {
                self.pick_dropdown(i, to);
            }
        } else if w.button_type == 1 {
            if self.toggled(&w) != up {
                self.activate(i);
            }
        } else if let Some(s) = self.sliders().into_iter().find(|s| s.left == i) {
            let level = self.level(&s);
            let to = if up { (level + 1).min(20) } else { (level - 1).max(0) };
            if to != level {
                self.effects.push(Effect::Sound("I_Select.wav".to_string()));
                self.set_level(&s, to);
            }
        }
    }

    /// Whether the focus is on an added slider's row, where a confirm does nothing
    pub(super) fn on_our_slider(&self) -> bool {
        self.focused_stop().is_some_and(|i| self.options_widgets[i].bitmap.as_deref() == Some("opt_larrow"))
    }

    /// Y (the keyboard's Delete): the row back to Stock, HUD LOOK back to the look's own values
    fn reset_row(&mut self) {
        match self.focus_row().as_deref() {
            Some("look") => self.restore_look(),
            Some("back") | None => {}
            Some(name) => {
                let name = name.to_string();
                if let Some(word) = self.stock.get(&name).cloned() {
                    self.write_word(&name, &word);
                }
            }
        }
    }

    /// SET THIS PAGE BACK: the first press asks, the second does it
    pub(super) fn press_back(&mut self, i: usize) {
        let Some(o) = self.options.as_mut() else { return };
        if o.ours.armed != Some(i) {
            o.ours.armed = Some(i);
            return;
        }
        o.ours.armed = None;
        let Some(page) = self.open_our_page() else { return };
        if page == "hud" {
            return self.restore_look();
        }
        let names: Vec<&str> = PAGES[our_page(page).unwrap_or(0)].2.iter().map(|r| r.0).collect();
        for name in names {
            if let Some(word) = self.stock.get(name).cloned() {
                self.write_word(name, &word);
            }
        }
    }

    /// Leaving SET THIS PAGE BACK takes its question away
    pub(super) fn disarm(&mut self) {
        let focus = self.focus;
        if let Some(o) = self.options.as_mut() {
            if o.ours.armed != focus {
                o.ours.armed = None;
            }
        }
    }

    /// The words on SET THIS PAGE BACK's button
    pub fn back_words(&self) -> String {
        let armed = self.options.as_ref().is_some_and(|o| o.ours.armed.is_some() && o.ours.armed == self.focus);
        if armed {
            "PRESS AGAIN".to_string()
        } else if self.open_our_page() == Some("hud") {
            let now = self.look_now();
            pages::LOOK_BACK[LOOKS.iter().position(|x| *x == now).unwrap_or(0)].to_string()
        } else {
            "TO STOCK".to_string()
        }
    }

    // ------------------------------------------------------------------ the three buttons

    fn first_slot(&self) -> usize {
        self.options.as_ref().map_or(0, |o| o.ours.first)
    }

    /// The pages the three buttons show
    pub fn slot_names(&self) -> [&'static str; SLOTS] {
        std::array::from_fn(|k| PAGES[self.first_slot() + k].1)
    }

    /// Whether there are pages above and below the three
    pub fn arrows(&self) -> (bool, bool) {
        (self.first_slot() > 0, self.first_slot() + SLOTS < PAGES.len())
    }

    pub(super) fn scroll_slots(&mut self, by: i32) {
        if let Some(o) = self.options.as_mut() {
            o.ours.first = (o.ours.first as i32 + by).clamp(0, (PAGES.len() - SLOTS) as i32) as usize;
        }
    }

    /// Keeps the page `key` among the three
    pub(super) fn show_slot(&mut self, key: &str) {
        if let (Some(k), Some(o)) = (our_page(key), self.options.as_mut()) {
            o.ours.first = o.ours.first.clamp((k + 1).saturating_sub(SLOTS), k).min(PAGES.len() - SLOTS);
        }
    }

    /// The widget of the button that shows page `key` now
    pub(super) fn slot_of(&self, key: &str) -> Option<usize> {
        let k = our_page(key)?.checked_sub(self.first_slot()).filter(|k| *k < SLOTS)?;
        let rule = format!("slot{k}");
        self.options_widgets.iter().position(|w| w.rule.as_deref() == Some(rule.as_str()))
    }

    /// The page a slot's button stands for now
    pub(super) fn slot_page(&self, w: &Widget) -> Option<usize> {
        let k: usize = w.rule.as_deref()?.strip_prefix("slot")?.parse().ok()?;
        Some(self.first_slot() + k)
    }

    /// Whether the pointer is over the column of the three buttons
    pub(super) fn over_slots(&self) -> bool {
        self.options.is_some() && self.pointer_seen && contains(SLOT_COLUMN, self.pointer)
    }

    // ------------------------------------------------------------------ buttons held, the preview

    /// The buttons our pages take before the menus do: Y and Delete set a row back, X, V and the mouse on the
    /// preview hold the HUD full size
    pub fn options_key(&mut self, input: Input, down: bool) -> bool {
        let holding = self.options.as_ref().is_some_and(|o| o.ours.peek);
        if holding && !down && matches!(input, Input::PadX | Input::V | Input::Mouse1) {
            self.set_peek(false);
            return true;
        }
        if self.remap.is_some() || self.options.as_ref().is_none_or(|o| o.open.is_some()) {
            return false;
        }
        let Some(page) = self.open_our_page() else { return false };
        let shows = page == "hud" && self.in_mission;
        match input {
            Input::PadY | Input::Delete => {
                if down {
                    self.steered = true;
                    self.reset_row();
                }
                true
            }
            Input::PadX | Input::V if shows => {
                self.set_peek(down);
                true
            }
            Input::Mouse1 if shows && down && contains(PREVIEW, self.pointer) => {
                self.set_peek(true);
                true
            }
            _ => false,
        }
    }

    fn set_peek(&mut self, on: bool) {
        if let Some(o) = self.options.as_mut() {
            o.ours.peek = on;
        }
    }

    /// Whether the HUD is held full size: the window is not drawn
    pub fn peeking(&self) -> bool {
        self.options.as_ref().is_some_and(|o| o.ours.peek)
    }

    /// Whether the window shows the game's frame in its box, which the game copies before it draws the menus
    pub fn preview_wanted(&self) -> bool {
        self.open_our_page() == Some("hud") && self.in_mission && !self.peeking()
    }

    // ------------------------------------------------------------------ drawing

    /// The row's colour when the focus is on it
    fn lit_colour(&self) -> Option<Rgb> {
        let toggle = self.options_widgets.iter().find(|w| w.id >= EXTRA_ID && w.button_type == 1)?;
        Some(self.tables.colour(toggle.colour_highlighted.as_deref()))
    }

    /// The colour of an added label whose row has the focus
    pub(super) fn row_colour(&self, w: &Widget) -> Option<Rgb> {
        let at = &self.options_widgets[self.focused_stop()?];
        (w.id >= EXTRA_ID && w.page == at.page && w.y.abs_diff(at.y) <= 2).then(|| self.lit_colour()).flatten()
    }

    /// A slider's number, in its row's colour
    pub(super) fn draw_number(&self, out: &mut Vec<Draw>, left: &Widget) {
        let page = self.open_our_page();
        if page.is_none() || left.page.as_deref() != page {
            return;
        }
        let Some(name) = left.cvar.as_deref() else { return };
        let Some(Cvar::Float { value, min, max, default }) = self.cvars.get(name) else { return };
        let text = pages::shown_value(name, *value, slider_level(name, *value, *min, *max, *default), *default);
        let label = self.options_widgets.iter().find(|w| w.kind == Kind::Label && w.page == left.page && w.y.abs_diff(left.y) <= 2);
        let colour = label.and_then(|l| self.row_colour(l)).unwrap_or_else(|| self.tables.colour(label.and_then(|w| w.colour.as_deref())));
        let x = (NUMBER_RIGHT - self.assets.text_width("DEFAULT", None, &text)).round();
        self.text(out, "DEFAULT", None, &text, x, (left.y - 2) as f32 + NUMBER_Y, colour);
    }

    /// SET THIS PAGE BACK's button: the dropdown's box, no arrow, its words in the middle
    pub(super) fn draw_back(&self, out: &mut Vec<Draw>, w: &Widget) {
        let r = rect_of(w, &self.assets, &self.tables);
        let cs: Vec<Rgb> = w.dropdown_colours.iter().map(|c| self.tables.colour(Some(c))).collect();
        out.push(Draw::Fill { rect: r, colour: cs.get(1).copied().unwrap_or([8, 8, 8]) });
        out.push(Draw::Outline { rect: r, colour: cs.first().copied().unwrap_or(NOTE) });
        let text = self.back_words();
        let font = "OCRB10";
        let x = (r[0] + (r[2] - self.assets.text_width(font, None, &text)) / 2.0).round();
        let y = (r[1] + (r[3] - self.assets.text_height(font)) / 2.0).round();
        self.text(out, font, None, &text, x, y, BACK_TEXT);
    }

    /// The HUD page's lower half: the game's frame, and the notes beside it
    pub(super) fn draw_hud_page(&self, out: &mut Vec<Draw>) {
        if self.open_our_page() != Some("hud") {
            return;
        }
        let border = self.tables.colour(Some("RSC_OW_RECT_BORDER"));
        out.push(Draw::Outline { rect: LOWER_FRAME, colour: border });
        out.push(Draw::Outline { rect: PREVIEW_FRAME, colour: border });
        out.push(Draw::Fill { rect: PREVIEW, colour: [0, 0, 0] });
        if self.in_mission {
            out.push(Draw::Game { rect: PREVIEW });
        } else {
            let lines = self.wrap("DEFAULT", NO_MISSION, PREVIEW[2] - 8.0);
            let top = PREVIEW[1] + (PREVIEW[3] - NOTES_STEP * lines.len() as f32) / 2.0;
            for (k, line) in lines.iter().enumerate() {
                let x = (PREVIEW[0] + (PREVIEW[2] - self.assets.text_width("DEFAULT", None, line)) / 2.0).round();
                self.text(out, "DEFAULT", None, line, x, (top + NOTES_STEP * k as f32).round(), NOTE);
            }
        }
        let row = self.focus_row();
        let tip = match row.as_deref() {
            Some("look") => tooltip::ours("hud_style"),
            Some("hud_scale") if self.original_hud() => Some(HUD_SIZE_ORIGINAL_TIP),
            Some(name) => tooltip::ours(name),
            None => None,
        };
        for (k, line) in self.wrap("DEFAULT", tip.unwrap_or_default(), NOTES_W).iter().take(NOTES_LINES).enumerate() {
            self.text(out, "DEFAULT", None, line, NOTES_X, NOTES_Y + NOTES_STEP * k as f32, NOTE);
        }
        if row.as_deref() == Some("look") && self.look_changed() {
            self.text(out, "DEFAULT", None, "CHANGED BY YOU", NOTES_X, CHANGED_Y, NOTE_KEY);
        }
        let button = |input, key: &str| self.pad_labels.map_or_else(|| key.to_string(), |l| crate::testrun_keys::pad_name(input, l));
        if self.in_mission {
            self.text(out, "DEFAULT", None, &format!("HOLD {}", button(Input::PadX, "V")), NOTES_X, HOLD_Y[0], NOTE_KEY);
            self.text(out, "DEFAULT", None, "See it full size", NOTES_X, HOLD_Y[1], NOTE_WHAT);
        }
        if let Some(row) = row.filter(|r| r != "back") {
            self.text(out, "DEFAULT", None, &format!("PRESS {}", button(Input::PadY, "DELETE")), NOTES_X, RESET_Y[0], NOTE_KEY);
            let what = if row == "look" { "Back to this look" } else { "Back to Stock" };
            self.text(out, "DEFAULT", None, what, NOTES_X, RESET_Y[1], NOTE_WHAT);
        }
    }
}
