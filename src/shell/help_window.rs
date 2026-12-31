//! The help window: the haze over the page, the page's frame and the text's, the text of a help
//! file wrapped with its scroll bar, and EXIT. A planning page opens it on the page's own file, the
//! options' MODS page on the contents of the mod last picked. It asks its question of nothing, so
//! it is held as the yes/no window is: nothing under it takes the keys.

use std::path::PathBuf;

use super::{Draw, Effect, Kind, Prompt, Shell, Widget, GRID};

/// The frame of the page the window is shown over: left, top, right and bottom
const PAGE: [f32; 4] = [20.0, 37.0, 619.0, 397.0];
/// How deep that frame's line is
const PAGE_LINE: u32 = 3;
/// The most lines of a help file the window holds
const MOST_LINES: usize = 1000;
/// The window's own EXIT button
const EXIT: i64 = 0;

impl Shell {
    /// The window on `file`'s text; a file that is not there is said to be so
    pub(super) fn open_help(&mut self, file: Option<PathBuf>) {
        let Some(screen) = self.menus.screen("help_window") else { return };
        // An empty file says no more than a missing one
        let text = file.and_then(|p| std::fs::read(p).ok()).map(|b| help_text(&b)).filter(|t| !t.trim().is_empty());
        let text = text.unwrap_or_else(|| self.tables.text("HELP_NO_HELP_AVAILABLE"));
        // One page: PREV and NEXT are not shown
        let mut widgets: Vec<Widget> = screen.widgets.iter().filter(|w| w.kind == Kind::List || (w.kind == Kind::TextButton && w.id == EXIT)).cloned().collect();
        for w in &mut widgets {
            w.text_key = Some(if w.kind == Kind::List { format!("@{text}") } else { "HELP_EXIT".to_string() });
        }
        let exit = widgets.iter().position(|w| w.kind == Kind::TextButton);
        let keys = [("escape".to_string(), EXIT)].into_iter().collect();
        self.help_from = Some(self.focus);
        self.help_lines = Default::default();
        self.prompt = Some(Prompt { widgets, then: "ok".to_string(), keys, never_show: None, scroll: 0 });
        self.pressed = None;
        self.focus = exit;
    }

    /// The help window is up
    pub(super) fn helping(&self) -> bool {
        self.help_from.is_some() && self.prompt.is_some()
    }

    /// `w` is one of the help window's own widgets (the page under it keeps its own rules)
    pub(super) fn help_widget(&self, w: &Widget) -> bool {
        self.helping() && self.prompt.as_ref().is_some_and(|p| p.widgets.iter().any(|x| std::ptr::eq(x, w)))
    }

    /// EXIT: the focus goes back where it was
    pub(super) fn close_help(&mut self) {
        if let Some(focus) = self.help_from.take() {
            self.prompt = None;
            self.focus = focus;
            self.pressed = None;
        }
    }

    pub(super) fn help_exit(&mut self) {
        self.effects.push(Effect::Sound("I_Select.wav".to_string()));
        self.close_help();
    }

    /// The options' MODS page's help: the contents of the mod last picked in either of its lists
    pub(super) fn open_mod_help(&mut self) {
        let file = self.help_mod.as_ref().and_then(|name| crate::util::find_path(&self.assets.dp.root, &format!("mods/{name}/ModsContents.txt")));
        self.open_help(file.filter(|p| p.is_file()));
    }

    pub(super) fn draw_help(&self, out: &mut Vec<Draw>) {
        let Some(p) = self.prompt.as_ref().filter(|_| self.helping()) else { return };
        self.haze_over(out, [0.0, 0.0, GRID[0], GRID[1]]);
        // Only a line round the page: the page shows through the haze inside it
        let [left, top, right, bottom] = PAGE;
        let line = self.tables.colour(Some("RSC_HELP_RECT_FILL"));
        for k in 0..PAGE_LINE {
            let k = k as f32;
            out.push(Draw::Outline { rect: [left + k, top + k, right - left - 2.0 * k, bottom - top - 2.0 * k], colour: line });
        }
        // The text's own frame is filled: the one the menus file places
        let placed = self.menus.screen("help_window").and_then(|s| s.widgets.iter().rfind(|w| w.kind == Kind::Frame));
        if let Some(w) = placed {
            let rect = [w.x as f32, w.y as f32, w.w as f32, w.h as f32];
            out.push(Draw::Fill { rect, colour: self.tables.colour(Some("RSC_BLACK")) });
            out.push(Draw::Outline { rect, colour: self.tables.colour(Some("RSC_HELP_RECT_BORDER")) });
        }
        self.draw_widgets(out, &p.widgets, false, true);
    }

    /// A text list's lines: a help file keeps its own line breaks
    pub(super) fn list_lines(&self, w: &Widget, font: &str, text: &str, width: f32) -> Vec<String> {
        if !self.help_widget(w) {
            return self.wrap(font, text, width);
        }
        self.help_lines.get_or_init(|| self.wrap_first(font, text, width, MOST_LINES)).clone()
    }
}

/// A help file's text: one byte a letter as the shipped files are, or UTF-8 as a mod's may be
fn help_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.trim_start_matches('\u{feff}').to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}
