//! The launcher's MISSION RATINGS page, which the MISSION page's F11 opens once a key of its first mask was pressed:
//! the rating files of the save folders on the left (each with its mission's title and type), the picked file's
//! records on the right under their header words, and CLEAR and EXIT. Up and down pick a file, Right goes to the
//! buttons, X is CLEAR (it asks first; YES deletes the file and both lists are read again), B is EXIT; a click picks a
//! row or uses a button, a right-click is a Back, the right stick and the wheel scroll the records.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, CursorIcon, Pos2, Rect, Sense, Vec2};

use super::super::bitmap_text::Typeface;
use super::super::draw::{Cx, Ink};
use super::super::flow::Ask;
use super::super::focus::{Action, Dir};
use super::super::input;
use super::super::names;
use super::super::ops_gear;
use super::super::ops_layout as lay;
use super::super::prompts::{self, Glyphs};
use super::super::tokens::{ACCENT, BG, BODY, DIM, HOVER, LINE, PANEL, RADIUS, SELECTED, TEXT};
use super::super::widgets;
use crate::ratings::{self, RatFile};

/// The page's zones: the file list, the button row
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    #[default]
    Files,
    Buttons,
}

/// The page's own state; made again each time the page is entered (its files read again, the first picked)
#[derive(Debug, Default)]
pub struct State {
    /// The rating files listed (None: read on the next draw)
    pub files: Option<Vec<RatFile>>,
    pub pick: usize,
    pub zone: Zone,
    /// The button row's item with the ring (in the Buttons zone)
    pub row: Option<usize>,
    /// How far the records are scrolled, in points
    pub scroll: f32,
    /// What went wrong last (a file that could not be deleted)
    pub note: Option<String>,
}

/// What an action on the file list asks of the page
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Stay,
    Exit,
    Clear,
}

/// The action `a` on the file list (`files` rows): up and down pick, Right goes to the buttons, X asks to clear the
/// pick, B leaves
pub fn act(st: &mut State, a: Action, files: usize) -> Out {
    match a {
        Action::Move(Dir::Up) => st.pick = st.pick.saturating_sub(1),
        Action::Move(Dir::Down) => st.pick = (st.pick + 1).min(files.saturating_sub(1)),
        Action::Move(Dir::Right) => {
            st.zone = Zone::Buttons;
            st.row = Some(0);
        }
        Action::X if files > 0 => return Out::Clear,
        Action::Back => return Out::Exit,
        _ => {}
    }
    Out::Stay
}

/// What the list says with no file
pub const NO_FILES: &str = "No ratings in your save folders.";

/// The page's words sizes (the game's font): the title, a column's heading, a file's row
const TITLE_TEXT: u32 = 22;
const HEAD_TEXT: u32 = 16;
const ROW_TEXT: u32 = 16;
/// The records' text size (a fixed-width font: the header words and the fields line up by their spaces), the note's
const RECORD_TEXT: f32 = 15.0;
const NOTE_TEXT: f32 = 15.0;
/// Where things are, in units: the page's margin, the title's band, a heading's band, a file row, its gap and its
/// words' room, the gap between the columns and the file column's share, the button row's height, the scroll bar's
/// width, the picked row's accent foot
const MARGIN: f32 = 48.0;
const TITLE_H: f32 = 72.0;
const HEAD_H: f32 = 40.0;
const ROW_H: f32 = 40.0;
const ROW_GAP: f32 = 4.0;
const ROW_PAD: f32 = 16.0;
const COLUMN_GAP: f32 = 24.0;
const FILES_SHARE: f32 = 0.4;
const BUTTONS_H: f32 = 48.0;
const BAR_W: f32 = 8.0;
const FOOT: f32 = 4.0;
/// The smallest unit the records' font is drawn at
const LEAST_UNIT: f32 = 0.75;

/// The page's words: the string table's (the launcher's own, else the key, when the table has none)
struct Words {
    title: String,
    files: String,
    records: String,
    clear: String,
    exit: String,
    header: String,
}

impl super::Launcher {
    /// Every rating file of the save folders, each folder once
    fn rating_files(&self) -> Vec<RatFile> {
        let mut seen = HashSet::new();
        self.save_dirs.iter().filter(|d| seen.insert(d.to_path_buf())).flat_map(|d| ratings::list(d, |stem| self.rating_title(stem))).collect()
    }

    /// The title of the mission a rating file is named after: the custom level of that file name (any case), shown as
    /// the level list shows it, else the file's own name
    fn rating_title(&self, stem: &str) -> String {
        self.catalog
            .custom
            .iter()
            .flat_map(|(_, levels)| levels)
            .find(|m| m.id.eq_ignore_ascii_case(stem))
            .map(|m| names::level_name(&m.id, &m.title, &self.strings, None).map)
            .unwrap_or_else(|| stem.to_string())
    }

    /// CLEAR answered YES: the file is deleted and both lists read again, the first file picked
    pub(super) fn clear_ratings(&mut self, path: &Path) {
        self.ratings.note = ratings::clear(path).err().map(|e| format!("Could not delete {}: {e}", path.display()));
        self.ratings.files = None;
        self.ratings.pick = 0;
        self.ratings.scroll = 0.0;
    }

    /// The MISSION RATINGS page: its keys, pad and mouse, then its draw
    pub(super) fn ratings_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: Vec<Action>) {
        let mut acts = pad;
        if !ops_gear::typing(ctx) && !self.typed_before {
            acts.extend(ctx.input(|i| input::key_actions(&i.events)));
        }
        if self.ratings.files.is_none() {
            self.ratings.files = Some(self.rating_files());
        }
        let n = self.ratings.files.as_ref().map_or(0, Vec::len);
        self.ratings.pick = self.ratings.pick.min(n.saturating_sub(1));
        // The button row's ring takes the moves inside the row, A and B; the scrolls go to the records; the file list
        // takes the rest
        let mut row_acts = Vec::new();
        let mut out = Out::Stay;
        for a in acts {
            if let Action::Scroll(_) = a {
                row_acts.push(a);
                continue;
            }
            if self.ratings.zone == Zone::Buttons {
                if a == Action::Move(Dir::Left) && self.ratings.row == Some(0) {
                    self.ratings.zone = Zone::Files;
                    self.ratings.row = None;
                } else {
                    row_acts.push(a);
                }
                continue;
            }
            let o = act(&mut self.ratings, a, n);
            if o != Out::Stay {
                out = o;
            }
        }
        let addons = self.rr.parent().unwrap_or(Path::new(".")).join("addons");
        let set = self.prompt_set();
        let face = self.face.take().unwrap_or_else(|| Typeface::new(self.dp.clone()));
        let mut glyphs = self.glyphs.take().unwrap_or_else(|| Glyphs::new(&addons));
        let size = ctx.content_rect().size();
        let words = Words {
            title: self.word("MRW_TITLE"),
            files: self.word("MRW_LIST_1"),
            records: self.word("MRW_LIST_2"),
            clear: self.word("MRW_CLEAR"),
            exit: self.word("MRW_EXIT"),
            header: ratings::header_row(|k| self.word(k)),
        };
        let rows: Vec<String> = self.ratings.files.iter().flatten().map(|f| f.row(|k| self.word(k))).collect();
        let used = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show_inside(root, |ui| {
                let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit([size.x, size.y]), origin: ui.max_rect().min.to_vec2() };
                let ink = Ink { cx: &cx, face: &face };
                self.ratings_draw(ui, &ink, &mut glyphs, set, &words, &rows, &row_acts)
            })
            .inner;
        self.face = Some(face);
        self.glyphs = Some(glyphs);
        match used {
            Some(Action::X) if n > 0 => out = Out::Clear,
            Some(Action::Back) => out = Out::Exit,
            _ => {}
        }
        // B or Up in the button row let it go: the ring is back on the files
        if self.ratings.zone == Zone::Buttons && self.ratings.row.is_none() {
            self.ratings.zone = Zone::Files;
        }
        match out {
            Out::Stay => {}
            Out::Exit => self.go_back(),
            Out::Clear => {
                if let Some(path) = self.picked_rating() {
                    self.prompt = Some(Ask::ClearRatings(path));
                    self.prompt_at = self.frames;
                }
            }
        }
    }

    /// The picked rating file's path
    fn picked_rating(&self) -> Option<PathBuf> {
        self.ratings.files.as_ref().and_then(|f| f.get(self.ratings.pick)).map(|f| f.path.clone())
    }

    /// Draws the page; the button row's action used (a click, or A on its ring)
    #[allow(clippy::too_many_arguments)]
    fn ratings_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, words: &Words, rows: &[String], row_acts: &[Action]) -> Option<Action> {
        let cx = ink.cx;
        let u = cx.u;
        let inner = ui.max_rect().shrink(MARGIN * u);
        ink.say_in(TITLE_TEXT, Rect::from_min_size(inner.min, Vec2::new(inner.width(), TITLE_H * u)), Align::Min, 0.0, &words.title, TEXT);
        let body_top = inner.top() + TITLE_H * u;
        let body_bottom = inner.bottom() - (BUTTONS_H + COLUMN_GAP) * u;
        let files_w = (inner.width() - COLUMN_GAP * u) * FILES_SHARE;
        let files_col = Rect::from_min_max(Pos2::new(inner.left(), body_top), Pos2::new(inner.left() + files_w, body_bottom));
        let records_col = Rect::from_min_max(Pos2::new(files_col.right() + COLUMN_GAP * u, body_top), Pos2::new(inner.right(), body_bottom));
        for (col, head) in [(files_col, &words.files), (records_col, &words.records)] {
            ink.round(col, RADIUS, PANEL);
            ink.say_in(HEAD_TEXT, Rect::from_min_size(col.min, Vec2::new(col.width(), HEAD_H * u)), Align::Min, ROW_PAD * u, head, DIM);
        }
        // The files, a row each, the pick kept in view; a click picks
        let list_top = files_col.top() + HEAD_H * u;
        if rows.is_empty() {
            ink.body(Rect::from_min_max(Pos2::new(files_col.left() + ROW_PAD * u, list_top), files_col.max), NOTE_TEXT, 2, NO_FILES, DIM);
        }
        let pitch = (ROW_H + ROW_GAP) * u;
        let fit_rows = ((files_col.bottom() - list_top) / pitch).floor().max(1.0) as usize;
        let first = (self.ratings.pick + 1).saturating_sub(fit_rows);
        for (k, text) in rows.iter().enumerate().skip(first).take(fit_rows) {
            let r = Rect::from_min_size(Pos2::new(files_col.left(), list_top + (k - first) as f32 * pitch), Vec2::new(files_col.width(), ROW_H * u));
            let resp = ui.interact(r, egui::Id::new(("ratings-file", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                self.ratings.pick = k;
                self.ratings.zone = Zone::Files;
                self.ratings.row = None;
                self.ratings.scroll = 0.0;
            }
            let on = k == self.ratings.pick;
            if on {
                ink.fill(r, SELECTED);
                ink.fill(Rect::from_min_size(r.min, Vec2::new(FOOT * u, r.height())), ACCENT);
            }
            let (fit, _) = widgets::name_fit(ink, text, r.width() - 2.0 * ROW_PAD * u);
            ink.say_in(ROW_TEXT, r, Align::Min, ROW_PAD * u, &fit, if on || resp.hovered() { TEXT } else { BODY });
            if on && self.ratings.zone == Zone::Files {
                ink.ring(r);
            }
        }
        // The picked file's records under the header words
        let font = egui::FontId::monospace(RECORD_TEXT * u.max(LEAST_UNIT));
        let lines: Vec<String> = std::iter::once(words.header.clone())
            .chain(self.ratings.files.iter().flatten().nth(self.ratings.pick).into_iter().flat_map(|f| f.records.iter().map(ratings::record_row)))
            .collect();
        let list = Rect::from_min_max(
            Pos2::new(records_col.left() + ROW_PAD * u, records_col.top() + HEAD_H * u),
            Pos2::new(records_col.right() - (2.0 * ROW_PAD + BAR_W) * u, records_col.bottom() - ROW_PAD * u),
        );
        let track = Rect::from_min_size(Pos2::new(list.right() + ROW_PAD * u, list.top()), Vec2::new(BAR_W * u, list.height()));
        let line_h = ui.fonts_mut(|f| f.row_height(&font));
        let mut top = self.ratings.scroll;
        widgets::scrollbar(ink, ui, egui::Id::new("ratings-records"), list, track, list.height(), line_h * lines.len() as f32, &mut top, row_acts);
        self.ratings.scroll = top;
        let clip = cx.p.with_clip_rect(list);
        for (k, line) in lines.iter().enumerate() {
            let y = list.top() + k as f32 * line_h - top;
            if y + line_h >= list.top() && y <= list.bottom() {
                clip.text(Pos2::new(list.left(), y), egui::Align2::LEFT_TOP, line, font.clone(), if k == 0 { DIM } else { BODY });
            }
        }
        clip.hline(list.left()..=list.right(), list.top() + line_h - top, egui::Stroke::new(1.0, LINE));
        // The note, then the button row: CLEAR (X) and EXIT (B)
        let row = Rect::from_min_max(Pos2::new(inner.left(), inner.bottom() - BUTTONS_H * u), inner.max);
        if let Some(note) = &self.ratings.note {
            ink.body(Rect::from_min_max(row.min, Pos2::new(row.center().x, row.bottom())), NOTE_TEXT, 1, note, HOVER);
        }
        let mut focus = self.ratings.row;
        let used = widgets::action_row(ink, g, set, ui, egui::Id::new("ratings-actions"), row, None, &[(Action::X, words.clear.as_str()), (Action::Back, words.exit.as_str())], None, row_acts, &mut focus);
        self.ratings.row = focus;
        used
    }
}
