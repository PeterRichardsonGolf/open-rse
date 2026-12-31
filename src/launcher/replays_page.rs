//! The launcher's REPLAYS page, the game's REPLAYS window in the launcher's take: rr's recordings (the recordings
//! folder of rr's data folder, and the `--record` files kept in that folder itself), newest first, each with its
//! mission, date and comment, and the picked one's details on the right. VIEW plays it in rr (its RESULTS come back
//! here through REPLAYS MENU), EDIT COMMENT writes its comment, DELETE asks first, EXIT (B) goes back. The game's own
//! replay files are listed too, greyed: rr cannot play them yet, and does not delete them. Up and down pick, A is
//! VIEW, X EDIT COMMENT, Y DELETE, Right goes to the button row; a click picks a row or uses a button, a right-click is
//! a Back.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use eframe::egui::{self, Align, CursorIcon, Pos2, Rect, Sense, Vec2};

use super::super::bitmap_text::Typeface;
use super::super::draw::{Cx, Ink};
use super::super::flow::Ask;
use super::super::focus::{Action, Dir};
use super::super::input;
use super::super::ops_gear;
use super::super::ops_layout as lay;
use super::super::prompts::{self, Glyphs};
use super::super::tokens::{ACCENT, BG, BODY, DIM, HOVER, PANEL, RADIUS, SELECTED, TEXT};
use super::super::widgets;

/// A replay listed
#[derive(Clone, Debug, PartialEq)]
pub struct Replay {
    pub path: PathBuf,
    /// One of rr's recordings (false: the game's own replay file, which rr cannot play yet)
    pub ours: bool,
    /// The mission (else the level) the recording was made on; empty when the file could not be read
    pub mission: String,
    pub modified: Option<SystemTime>,
    pub comment: String,
}

/// The most characters of a comment
pub const COMMENT_MOST: usize = 255;
/// What a greyed row says
pub const CANNOT_PLAY: &str = "rr cannot play these yet";

/// The extension of rr's recordings and of the game's own replay files
const RR_EXT: &str = "rrd";
const GAME_EXT: &str = "rpl";
/// The extension of the file a recording's comment is kept in, beside it (par+: launcher_replays; rr's recordings
/// have no comment of their own, and are not changed)
const COMMENT_EXT: &str = "comment";
/// The most bytes of a recording's start read for its mission (par+: launcher_replays; a header is a few hundred)
const PEEK_BYTES: u64 = 64 << 10;
/// What a row with no date says
pub const NO_DATE: &str = "no date";

/// The folders the page lists and changes: rr's data folder (its recordings folder in it) and the game's replay folder
#[derive(Clone, Debug, Default)]
pub struct Roots {
    pub data: Option<PathBuf>,
    pub game: Option<PathBuf>,
}

/// Where a file the page may change is: in one of rr's folders (true), or in the game's replay folder (false)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Rr,
    Game,
}

impl Roots {
    /// The folders a replay may be in, as named (never followed through a link), each with its place: rr's recordings
    /// folder and data folder, the game's replay folder. A folder that is not a real one (a link, a junction, missing)
    /// is none of them
    fn folders(&self) -> Vec<(PathBuf, Place)> {
        let mut out = Vec::new();
        if let Some(d) = self.data.as_deref().filter(|d| real_dir(d)) {
            let r = d.join("recordings");
            if real_dir(&r) {
                out.push((r, Place::Rr));
            }
            out.push((d.to_path_buf(), Place::Rr));
        }
        if let Some(g) = self.game.as_deref().filter(|g| real_dir(g)) {
            out.push((g.to_path_buf(), Place::Game));
        }
        out
    }
}

/// A real folder: checked without following it, so a link or a junction is not one
fn real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_dir())
}

/// Whether EDIT COMMENT and DELETE may change `path`, checked now: one of rr's own recordings (its extension), a real
/// file right in rr's data folder or its recordings folder as the roots name them, every folder from the data folder
/// down to it a real one (no link, no junction), and no `..` in the way. A .rpl replay file never
pub fn can_change(path: &Path, roots: &Roots) -> bool {
    let Some(data) = roots.data.as_deref() else { return false };
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::CurDir)) {
        return false;
    }
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(RR_EXT)) {
        return false;
    }
    let Some(parent) = path.parent() else { return false };
    let recordings = data.join("recordings");
    let chain: &[&Path] = if parent == data {
        &[data]
    } else if parent == recordings {
        &[data, &recordings]
    } else {
        return false;
    };
    chain.iter().all(|d| real_dir(d)) && std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

/// The temporary file `tmp` made new and written by `write`; on any failure it is removed again
pub fn write_temp(tmp: &Path, write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(tmp)?;
    let done = write(&mut f).and_then(|_| f.sync_all());
    if done.is_err() {
        drop(f);
        let _ = std::fs::remove_file(tmp);
    }
    done
}

fn is_link(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// The replays to list: rr's recordings in the recordings folder and in rr's data folder itself, newest first, then
/// the game's own replay files in its replay folder, newest first; a link is not listed
pub fn list(roots: &Roots) -> Vec<Replay> {
    let mut ours = Vec::new();
    let mut theirs = Vec::new();
    for (folder, place) in roots.folders() {
        let ext = if place == Place::Rr { RR_EXT } else { GAME_EXT };
        for path in std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path()) {
            let file = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file());
            if !file || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
                continue;
            }
            match place {
                Place::Rr => ours.push(Replay { mission: mission_of(&path), modified: modified(&path), comment: comment_of(&path), path, ours: true }),
                Place::Game => theirs.push(Replay { mission: String::new(), modified: modified(&path), comment: String::new(), path, ours: false }),
            }
        }
    }
    let newest_first = |v: &mut Vec<Replay>| v.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.path.cmp(&b.path)));
    newest_first(&mut ours);
    newest_first(&mut theirs);
    ours.extend(theirs);
    ours
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().ok().and_then(|m| m.modified().ok())
}

/// At most `most` bytes of the file's start
fn read_start(path: &Path, most: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    std::fs::File::open(path).ok()?.take(most).read_to_end(&mut out).ok()?;
    Some(out)
}

/// The listed name of a recording's mission `named`: its file's name without folder and extension ("CL02_HRCMED"),
/// a hunt or lone wolf beside a campaign mission with its type, as the results list has it
fn listed_mission(dirs: &[PathBuf], named: &str) -> String {
    crate::mission::name_in(dirs, named)
}

/// The mission a recording was made on (else its level), from the file's start alone; empty when it cannot be read
fn mission_of(path: &Path) -> String {
    let Some(named) = read_start(path, PEEK_BYTES).and_then(|b| crate::recording::peek_mission(&b)) else { return String::new() };
    listed_mission(&crate::mission::mission_dirs(&crate::gamedata::search_path()), &named)
}

/// A recording's comment: no more than a comment holds is read (a link where the comment goes is not read)
fn comment_of(rec: &Path) -> String {
    let file = comment_path(rec);
    if is_link(&file) {
        return String::new();
    }
    // Four bytes a character at the most
    let bytes = read_start(&file, 4 * COMMENT_MOST as u64).unwrap_or_default();
    String::from_utf8_lossy(&bytes).chars().take(COMMENT_MOST).collect()
}

/// The file a recording's comment is kept in: beside it, its name with `.comment` added
pub fn comment_path(rec: &Path) -> PathBuf {
    let mut name = rec.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(COMMENT_EXT);
    rec.with_file_name(name)
}

/// EDIT COMMENT: `text` kept as the recording's comment, cut at the most a comment takes; an empty one removes it. Only
/// for one of rr's recordings, checked now; the comment is written beside it and moved into place, so a link where it
/// goes is replaced, never written through
pub fn write_comment(rec: &Path, text: &str, roots: &Roots) -> Result<(), String> {
    if !can_change(rec, roots) {
        return Err(format!("{} is not one of rr's recordings", rec.display()));
    }
    let text: String = text.chars().take(COMMENT_MOST).collect();
    let file = comment_path(rec);
    if text.is_empty() {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let tmp = crate::results_file::temp_beside(&file);
    write_temp(&tmp, |f| std::io::Write::write_all(f, text.as_bytes())).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &file).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// DELETE answered yes: one of rr's own recordings goes, checked now as `can_change` checks it, and its comment with
/// it. No .rpl replay file is ever deleted from here
pub fn remove(rec: &Path, roots: &Roots) -> Result<(), String> {
    if !can_change(rec, roots) {
        return Err(format!("{} is not one of rr's recordings", rec.display()));
    }
    std::fs::remove_file(rec).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(comment_path(rec));
    Ok(())
}

/// A file's date and time as the game's REPLAYS window writes them: month/day/year, then the 12-hour clock with its AM
/// or PM word (hour 0 is 12 AM, hour 12 is 12 PM). In UTC: the launcher does not read the time zone
pub fn date_line(t: SystemTime, am: &str, pm: &str) -> String {
    if t < SystemTime::UNIX_EPOCH {
        return NO_DATE.to_string();
    }
    // The calendar date and clock of the launcher's own file dates ("2025-12-18 14:05 UTC"), set out as the game's
    let text = super::super::plan_pick::date_text(t);
    let mut words = text.split(' ');
    let (date, clock) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let mut ymd = date.split('-');
    let (year, month, day) = (ymd.next().unwrap_or(""), ymd.next().unwrap_or(""), ymd.next().unwrap_or(""));
    let (hour, minute) = clock.split_once(':').unwrap_or(("", ""));
    let hour: u32 = hour.parse().unwrap_or(0);
    let half = if hour < HALF_DAY { am } else { pm };
    let hour12 = match hour % HALF_DAY {
        0 => HALF_DAY,
        h => h,
    };
    format!("{month}/{day}/{} {hour12:02}:{minute} {half} UTC", &year[year.len().saturating_sub(2)..])
}

/// The hours of the game's 12-hour clock
const HALF_DAY: u32 = 12;

/// The page's zones: the list, the button row
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    #[default]
    List,
    Buttons,
}

/// The page's own state; made again each time the page is entered (its files read again, the first picked)
#[derive(Debug, Default)]
pub struct State {
    /// The replays listed (None: read on the next draw)
    pub replays: Option<Vec<Replay>>,
    pub pick: usize,
    pub zone: Zone,
    /// The button row's item with the ring (in the Buttons zone)
    pub row: Option<usize>,
    /// The comment being typed (EDIT COMMENT open)
    pub editing: Option<(PathBuf, String)>,
    /// What went wrong last
    pub note: Option<String>,
    /// The list being read off the window's thread
    loading: Option<std::sync::mpsc::Receiver<Vec<Replay>>>,
}

/// What an action asks of the page
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Stay,
    View,
    Edit,
    Delete,
    Exit,
}

impl State {
    /// Whether the list is being read
    pub fn reading(&self) -> bool {
        self.loading.is_some()
    }

    /// EDIT COMMENT opened on the replay picked: its path kept with the comment written, so rows read again
    /// meanwhile do not move it
    pub fn open_edit(&mut self) {
        self.editing = self.picked().map(|r| (r.path.clone(), r.comment.clone()));
    }

    /// The recording the comment being written goes to
    pub fn edit_target(&self) -> Option<PathBuf> {
        self.editing.as_ref().map(|(p, _)| p.clone())
    }

    /// The replay picked
    pub fn picked(&self) -> Option<&Replay> {
        self.replays.as_ref().and_then(|r| r.get(self.pick))
    }
}

/// The action `a` on the list: up and down pick, Right goes to the buttons, A is VIEW and X EDIT COMMENT (rr's
/// recordings only), Y DELETE (rr's recordings only), B leaves
pub fn act(st: &mut State, a: Action) -> Out {
    let n = st.replays.as_ref().map_or(0, Vec::len);
    let ours = st.picked().is_some_and(|r| r.ours);
    match a {
        Action::Move(Dir::Up) => st.pick = st.pick.saturating_sub(1),
        Action::Move(Dir::Down) => st.pick = (st.pick + 1).min(n.saturating_sub(1)),
        // The wheel and the pad's right stick: a row a step
        Action::Scroll(v) if v >= SCROLL_STEP => st.pick = (st.pick + 1).min(n.saturating_sub(1)),
        Action::Scroll(v) if v <= -SCROLL_STEP => st.pick = st.pick.saturating_sub(1),
        Action::Move(Dir::Right) => {
            st.zone = Zone::Buttons;
            st.row = Some(0);
        }
        Action::Confirm if ours => return Out::View,
        Action::X if ours => return Out::Edit,
        Action::Y if ours => return Out::Delete,
        Action::Back => return Out::Exit,
        _ => {}
    }
    Out::Stay
}

/// How far the stick or the wheel goes for a row (par+: launcher_replays)
const SCROLL_STEP: f32 = 0.5;

/// What the list says while it is read
pub const READING: &str = "Reading the replays…";

/// What the list says with no replay
pub const NO_REPLAYS: &str = "No replays yet. rr keeps a recording when a game is started with --record.";

/// The page's words sizes (the game's font): the title, a column's heading, a row; the details' and the note's text
/// size (the launcher's own layout)
const TITLE_TEXT: u32 = 22;
const HEAD_TEXT: u32 = 16;
const ROW_TEXT: u32 = 16;
const DETAIL_TEXT: f32 = 16.0;
/// Where things are, in units (the launcher's own layout): the page's margin, the title's band, a heading's band, a row,
/// its gap and its words' room, the gap between the columns and the list's share, the button row's height, a detail
/// line's pitch, the comment box's height, the picked row's accent foot
const MARGIN: f32 = 48.0;
const TITLE_H: f32 = 72.0;
const HEAD_H: f32 = 40.0;
const ROW_H: f32 = 40.0;
const ROW_GAP: f32 = 4.0;
const ROW_PAD: f32 = 16.0;
const COLUMN_GAP: f32 = 24.0;
const LIST_SHARE: f32 = 0.5;
const BUTTONS_H: f32 = 48.0;
const LINE_H: f32 = 32.0;
const BOX_H: f32 = 40.0;
const FOOT: f32 = 4.0;
/// The comment box's id
const BOX_ID: &str = "replays-comment";

/// The page's words: the string table's (the launcher's own, else the key, when the table has none)
struct Words {
    title: String,
    list: String,
    view: String,
    edit: String,
    delete: String,
    exit: String,
    am: String,
    pm: String,
}

impl super::Launcher {
    /// The game's replay folder of the install (data/replay, any case)
    fn game_replay_dir(&self) -> Option<PathBuf> {
        super::super::library::child(&self.root, "data").and_then(|d| super::super::library::child(&d, "replay"))
    }

    fn replay_roots(&self) -> Roots {
        Roots { data: self.data_dir(), game: self.game_replay_dir() }
    }

    /// The replays read again, the pick kept in the list
    fn replays_read(&mut self) {
        let roots = self.replay_roots();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(list(&roots));
        });
        self.replays.loading = Some(rx);
    }

    /// The list read off the window's thread, once it has come: the pick kept in it
    fn replays_take_read(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.replays.loading.as_ref() else { return };
        match rx.try_recv() {
            Ok(list) => {
                self.replays.pick = self.replays.pick.min(list.len().saturating_sub(1));
                self.replays.replays = Some(list);
                self.replays.loading = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.replays.loading = None;
                self.replays.replays.get_or_insert_with(Vec::new);
            }
        }
    }

    /// DELETE answered YES: the file and its comment go, the list is read again
    pub(super) fn delete_replay(&mut self, path: &Path) {
        self.replays.note = remove(path, &self.replay_roots()).err().map(|e| format!("Could not delete {}: {e}", path.display()));
        self.replays_read();
    }

    /// The REPLAYS page: its keys, pad and mouse, then its draw
    pub(super) fn replays_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: Vec<Action>) {
        if self.replays.replays.is_none() && !self.replays.reading() {
            self.replays_read();
        }
        self.replays_take_read(ctx);
        let editing = self.replays.editing.is_some();
        let mut acts = pad;
        if !ops_gear::typing(ctx) && !self.typed_before {
            acts.extend(ctx.input(|i| input::key_actions(&i.events)));
        }
        // The comment box open has the keys: Enter keeps the comment, Esc drops it; the pad's A and B the same
        let mut keep = false;
        let mut drop = false;
        if editing {
            keep = ctx.input(|i| i.key_pressed(egui::Key::Enter)) || acts.contains(&Action::Confirm);
            drop = ctx.input(|i| i.key_pressed(egui::Key::Escape)) || acts.contains(&Action::Back);
            acts.clear();
        }
        let mut row_acts = Vec::new();
        let mut out = Out::Stay;
        for a in acts {
            if self.replays.zone == Zone::Buttons {
                if a == Action::Move(Dir::Left) && self.replays.row == Some(0) {
                    self.replays.zone = Zone::List;
                    self.replays.row = None;
                } else {
                    row_acts.push(a);
                }
                continue;
            }
            let o = act(&mut self.replays, a);
            if o != Out::Stay {
                out = o;
            }
        }
        let addons = crate::portable::addons_of(&self.rr);
        let set = self.prompt_set();
        let face = self.face.take().unwrap_or_else(|| Typeface::new(self.dp.clone()));
        let mut glyphs = self.glyphs.take().unwrap_or_else(|| Glyphs::new(&addons));
        let size = ctx.content_rect().size();
        let words = Words {
            title: self.word("REP_TITLE"),
            list: self.word("REP_LIST_TITLE"),
            view: self.word("REP_VIEW"),
            edit: self.word("REP_EDIT_COMMENT"),
            delete: self.word("REP_DELETE"),
            exit: self.word("REP_EXIT"),
            am: self.word("REP_AM"),
            pm: self.word("REP_PM"),
        };
        let used = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show_inside(root, |ui| {
                let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit([size.x, size.y]), origin: ui.max_rect().min.to_vec2() };
                let ink = Ink { cx: &cx, face: &face };
                self.replays_draw(ui, &ink, &mut glyphs, set, &words, &row_acts)
            })
            .inner;
        self.face = Some(face);
        self.glyphs = Some(glyphs);
        let ours = self.replays.picked().is_some_and(|r| r.ours);
        match used {
            Some(Action::Confirm) if ours => out = Out::View,
            Some(Action::X) if ours => out = Out::Edit,
            Some(Action::Y) if ours => out = Out::Delete,
            Some(Action::Back) => out = Out::Exit,
            _ => {}
        }
        // B or Up in the button row let it go: the ring is back on the list
        if self.replays.zone == Zone::Buttons && self.replays.row.is_none() {
            self.replays.zone = Zone::List;
        }
        if keep {
            if let Some((path, text)) = self.replays.editing.take() {
                self.replays.note = write_comment(&path, &text, &self.replay_roots()).err().map(|e| format!("Could not keep the comment: {e}"));
                self.replays_read();
            }
            ops_gear::release_focus(ctx);
        } else if drop {
            self.replays.editing = None;
            ops_gear::release_focus(ctx);
        }
        let picked = self.replays.picked().cloned();
        match out {
            Out::Stay => {}
            Out::Exit => self.go_back(),
            Out::View => {
                if let Some(r) = picked {
                    self.watch_replay(ctx, &r.path);
                }
            }
            Out::Edit => self.replays.open_edit(),
            Out::Delete => {
                if let Some(r) = picked {
                    self.prompt = Some(Ask::DeleteReplay(r.path));
                    self.prompt_at = self.frames;
                }
            }
        }
    }

    /// Draws the page; the button row's action used (a click, or A on its ring)
    #[allow(clippy::too_many_arguments)]
    fn replays_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, words: &Words, row_acts: &[Action]) -> Option<Action> {
        let cx = ink.cx;
        let u = cx.u;
        let inner = ui.max_rect().shrink(MARGIN * u);
        ink.say_in(TITLE_TEXT, Rect::from_min_size(inner.min, Vec2::new(inner.width(), TITLE_H * u)), Align::Min, 0.0, &words.title, TEXT);
        let body_top = inner.top() + TITLE_H * u;
        let body_bottom = inner.bottom() - (BUTTONS_H + COLUMN_GAP) * u;
        let list_w = (inner.width() - COLUMN_GAP * u) * LIST_SHARE;
        let list_col = Rect::from_min_max(Pos2::new(inner.left(), body_top), Pos2::new(inner.left() + list_w, body_bottom));
        let detail_col = Rect::from_min_max(Pos2::new(list_col.right() + COLUMN_GAP * u, body_top), Pos2::new(inner.right(), body_bottom));
        ink.round(list_col, RADIUS, PANEL);
        ink.round(detail_col, RADIUS, PANEL);
        ink.say_in(HEAD_TEXT, Rect::from_min_size(list_col.min, Vec2::new(list_col.width(), HEAD_H * u)), Align::Min, ROW_PAD * u, &words.list, DIM);
        // The list is lent to the draw, not copied; it goes back at the end
        let taken = self.replays.replays.take();
        let replays: &[Replay] = taken.as_deref().unwrap_or(&[]);
        // The replays, a row each, the pick kept in view; a click picks, the wheel moves the pick
        let list_top = list_col.top() + HEAD_H * u;
        if replays.is_empty() {
            let says = if taken.is_none() { READING } else { NO_REPLAYS };
            ink.body(Rect::from_min_max(Pos2::new(list_col.left() + ROW_PAD * u, list_top), list_col.max - Vec2::new(ROW_PAD * u, 0.0)), DETAIL_TEXT, 3, says, DIM);
        }
        let wheel = if ui.rect_contains_pointer(list_col) { ui.input(|i| i.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum::<f32>()) } else { 0.0 };
        if wheel != 0.0 && self.replays.editing.is_none() {
            // Up the wheel: up the list
            self.replays.pick = if wheel > 0.0 { self.replays.pick.saturating_sub(1) } else { (self.replays.pick + 1).min(replays.len().saturating_sub(1)) };
        }
        let pitch = (ROW_H + ROW_GAP) * u;
        let fit_rows = ((list_col.bottom() - list_top) / pitch).floor().max(1.0) as usize;
        let first = (self.replays.pick + 1).saturating_sub(fit_rows);
        let editing = self.replays.editing.is_some();
        // The wheel moves the pick: it has more while the pick has
        crate::launcher::mouse::scrolls(ui.ctx(), list_col, self.replays.pick > 0, self.replays.pick + 1 < replays.len());
        for (k, r) in replays.iter().enumerate().skip(first).take(fit_rows) {
            let row = Rect::from_min_size(Pos2::new(list_col.left(), list_top + (k - first) as f32 * pitch), Vec2::new(list_col.width(), ROW_H * u));
            let resp = ui.interact(row, egui::Id::new(("replays-row", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() && !editing {
                self.replays.pick = k;
                self.replays.zone = Zone::List;
                self.replays.row = None;
            }
            let on = k == self.replays.pick;
            if on {
                ink.fill(row, SELECTED);
                ink.fill(Rect::from_min_size(row.min, Vec2::new(FOOT * u, row.height())), ACCENT);
            }
            let colour = if !r.ours { DIM } else if on || resp.hovered() { TEXT } else { BODY };
            let date = r.modified.map(|t| date_line(t, &words.am, &words.pm)).unwrap_or_default();
            let date_w = ink.text_w(ROW_TEXT, &date);
            ink.say_in(ROW_TEXT, row, Align::Max, ROW_PAD * u, &date, if r.ours { DIM } else { DIM.gamma_multiply(0.7) });
            let (fit, _) = widgets::name_fit(ink, &row_name(r), row.width() - 3.0 * ROW_PAD * u - date_w);
            ink.say_in(ROW_TEXT, row, Align::Min, ROW_PAD * u, &fit, colour);
            if on && self.replays.zone == Zone::List {
                ink.ring(row);
            }
        }
        // The picked replay's details: its file, mission, date and comment (the comment box when EDIT COMMENT is open)
        let mut y = detail_col.top() + ROW_PAD * u;
        let x = detail_col.left() + ROW_PAD * u;
        let w = detail_col.width() - 2.0 * ROW_PAD * u;
        if let Some(r) = replays.get(self.replays.pick) {
            let mut line = |text: &str, colour| {
                let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, LINE_H * u));
                ink.body(rect, DETAIL_TEXT, 1, &widgets::body_fit(ink, DETAIL_TEXT, text, w), colour);
                y += LINE_H * u;
            };
            line(&r.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), TEXT);
            if !r.mission.is_empty() {
                line(&r.mission, BODY);
            }
            if let Some(t) = r.modified {
                line(&date_line(t, &words.am, &words.pm), BODY);
            }
            if !r.ours {
                line(CANNOT_PLAY, HOVER);
            }
            y += ROW_GAP * u;
            if let Some((_, text)) = self.replays.editing.as_mut() {
                let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, BOX_H * u));
                let edit = egui::TextEdit::singleline(text).id(egui::Id::new(BOX_ID)).char_limit(COMMENT_MOST).font(ink.body_font(DETAIL_TEXT)).desired_width(w);
                let resp = ui.put(rect, edit);
                if !resp.has_focus() {
                    resp.request_focus();
                }
            } else if !r.comment.is_empty() {
                ink.body(Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, detail_col.bottom() - y - ROW_PAD * u)), DETAIL_TEXT, 6, &r.comment, BODY);
            }
        }
        // The note, then the button row: EXIT (B), EDIT COMMENT (X), DELETE (Y), VIEW (A)
        let row = Rect::from_min_max(Pos2::new(inner.left(), inner.bottom() - BUTTONS_H * u), inner.max);
        if let Some(note) = &self.replays.note {
            ink.body(Rect::from_min_max(row.min, Pos2::new(row.center().x, row.bottom())), DETAIL_TEXT, 1, note, HOVER);
        }
        let ours = replays.get(self.replays.pick).is_some_and(|r| r.ours);
        let secondaries: Vec<(Action, &str)> = if ours { vec![(Action::X, words.edit.as_str()), (Action::Y, words.delete.as_str())] } else { Vec::new() };
        let mut focus = self.replays.row;
        let used = widgets::action_row(ink, g, set, ui, egui::Id::new("replays-actions"), row, Some((Action::Back, words.exit.as_str())), &secondaries, Some((Action::Confirm, words.view.as_str(), ours)), if editing { &[] } else { row_acts }, &mut focus);
        self.replays.row = focus;
        self.replays.replays = taken;
        if editing { None } else { used }
    }
}

/// A row's words: the comment when there is one, else the file's name; the mission after it
fn row_name(r: &Replay) -> String {
    let name = if r.comment.is_empty() { r.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() } else { r.comment.clone() };
    if r.mission.is_empty() { name } else { format!("{name}  ·  {}", r.mission) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn file(path: &Path, when: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"not a recording").unwrap();
        std::fs::File::options().write(true).open(path).unwrap().set_modified(at(when)).unwrap();
    }

    // rr's recordings, from its recordings folder and from its data folder itself, newest first, each with the comment
    // kept for it; files of other kinds are not listed
    #[test]
    fn recordings_are_listed_newest_first_with_their_comment() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let (old, new, top) = (data.join("recordings/old.rrd"), data.join("recordings/new.rrd"), data.join("mine.rrd"));
        file(&old, 1_000);
        file(&new, 3_000);
        file(&top, 2_000);
        std::fs::write(data.join("recordings/notes.txt"), b"x").unwrap();
        let roots = Roots { data: Some(data.clone()), game: None };
        write_comment(&new, "the clean run", &roots).unwrap();
        let l = list(&roots);
        assert_eq!(l.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), [new.clone(), top, old], "newest first");
        assert!(l.iter().all(|r| r.ours));
        assert_eq!((l[0].comment.as_str(), l[1].comment.as_str()), ("the clean run", ""));
        assert_eq!(l[0].modified, Some(at(3_000)));
        // The game's date and time: month/day/year and the 12-hour clock with its AM / PM words
        assert_eq!(date_line(at(1_766_016_000 + 14 * 3_600 + 5 * 60), "AM", "PM"), "12/18/25 02:05 PM UTC");
        assert_eq!(date_line(at(1_766_016_000), "AM", "PM"), "12/18/25 12:00 AM UTC", "hour 0 is 12 AM");
        assert_eq!(date_line(at(1_766_016_000 + 12 * 3_600), "AM", "PM"), "12/18/25 12:00 PM UTC", "hour 12 is 12 PM");
    }

    // EDIT COMMENT keeps the typed comment for the recording, at most 255 characters, and leaves the recording itself
    // as it was (rr's recordings are not changed: what they replay stays the same)
    #[test]
    fn edit_comment_writes_the_header() {
        let dir = tempfile::tempdir().unwrap();
        let rec = dir.path().join("recordings/a.rrd");
        file(&rec, 1_000);
        let roots = Roots { data: Some(dir.path().to_path_buf()), game: None };
        write_comment(&rec, "first", &roots).unwrap();
        write_comment(&rec, &"x".repeat(300), &roots).unwrap();
        let l = list(&roots);
        assert_eq!(l[0].comment, "x".repeat(COMMENT_MOST), "cut at the most");
        assert_eq!(std::fs::read(&rec).unwrap(), b"not a recording", "the recording untouched");
        assert_ne!(comment_path(&rec), rec);
        // On the page: X opens the comment's box with the comment in it
        let mut st = State { replays: Some(l), ..State::default() };
        assert_eq!(act(&mut st, Action::X), Out::Edit);
    }

    // Replay files of the installed game are listed after rr's, greyed: no VIEW and no EDIT COMMENT for them (par+: launcher_replays)
    #[test]
    fn the_games_own_replays_are_greyed() {
        let dir = tempfile::tempdir().unwrap();
        let ours = dir.path().join("data/recordings/a.rrd");
        let theirs = dir.path().join("game/replay/autosave.rpl");
        file(&ours, 1_000);
        file(&theirs, 5_000);
        let l = list(&Roots { data: Some(dir.path().join("data")), game: Some(dir.path().join("game/replay")) });
        assert_eq!(l.iter().map(|r| (r.path.clone(), r.ours)).collect::<Vec<_>>(), [(ours, true), (theirs, false)], "rr's first");
        let mut st = State { replays: Some(l), pick: 1, ..State::default() };
        assert_eq!(act(&mut st, Action::Confirm), Out::Stay, "not VIEW");
        assert_eq!(act(&mut st, Action::X), Out::Stay, "not EDIT COMMENT");
        assert_eq!(act(&mut st, Action::Y), Out::Stay, "not DELETE");
        act(&mut st, Action::Move(Dir::Up));
        assert_eq!((st.pick, act(&mut st, Action::Confirm)), (0, Out::View));
        assert_eq!(act(&mut st, Action::Back), Out::Exit);
    }

    // Every change is checked at the moment it is made: only one of rr's recordings in its recordings folder or data
    // folder, none reached through a link, and a link put where a comment goes is replaced, never written through. The
    // .rpl replay files are never deleted
    #[cfg(unix)]
    #[test]
    fn changes_stay_inside_the_replay_folders() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let secret = outside.join("secret.rrd");
        std::fs::write(&secret, b"keep").unwrap();
        file(&data.join("recordings/own.rrd"), 1_000);
        let roots = Roots { data: Some(data.clone()), game: Some(dir.path().join("game/replay")) };
        // A link to a file outside: not listed, and not deleted even when asked by name
        let link = data.join("recordings/link.rrd");
        symlink(&secret, &link).unwrap();
        assert!(list(&roots).iter().all(|r| r.path != link), "a link is not listed");
        assert!(remove(&link, &roots).is_err());
        assert!(secret.exists() && link.exists());
        // A file outside the folders, named directly
        assert!(remove(&secret, &roots).is_err() && secret.exists());
        // The recordings folder itself turned into a link to outside after the listing
        let listed = list(&roots);
        std::fs::remove_dir_all(data.join("recordings")).unwrap();
        symlink(&outside, data.join("recordings")).unwrap();
        let moved = data.join("recordings/secret.rrd");
        assert!(remove(&moved, &roots).is_err(), "checked when deleting, not when listed");
        assert!(secret.exists());
        assert!(!listed.is_empty());
        std::fs::remove_file(data.join("recordings")).unwrap();
        // A comment's file that is a link: the link is replaced, its target untouched
        let rec = data.join("recordings/own.rrd");
        file(&rec, 1_000);
        let target = outside.join("target.txt");
        std::fs::write(&target, b"untouched").unwrap();
        symlink(&target, comment_path(&rec)).unwrap();
        write_comment(&rec, "mine", &roots).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"untouched");
        assert_eq!(std::fs::read_to_string(comment_path(&rec)).unwrap(), "mine");
        // No .rpl replay file is ever deleted from here
        let rpl = dir.path().join("game/replay/autosave.rpl");
        file(&rpl, 1_000);
        assert!(remove(&rpl, &roots).is_err());
        assert!(rpl.exists());
    }

    // The listing reads no recording whole (the mission comes from the file's start) and no comment past what a
    // comment holds; the wheel and the pad's stick move the pick through any number of rows
    #[test]
    fn the_listing_reads_only_the_start_of_each_file_and_scrolls() {
        let dir = tempfile::tempdir().unwrap();
        let rec = dir.path().join("recordings/a.rrd");
        std::fs::create_dir_all(rec.parent().unwrap()).unwrap();
        let bytes = crate::recording::tests_bytes_with_mission("data/mission/CL02_HRCMED.mdf");
        // Only its start: the whole file would not read
        std::fs::write(&rec, &bytes[..bytes.len() - 4]).unwrap();
        std::fs::write(comment_path(&rec), "c".repeat(10 * COMMENT_MOST)).unwrap();
        let l = list(&Roots { data: Some(dir.path().to_path_buf()), game: None });
        assert_eq!(l[0].mission, "CL02_HRCMED");
        assert_eq!(l[0].comment.chars().count(), COMMENT_MOST);
        let many = (0..40).map(|k| Replay { path: PathBuf::from(format!("{k}.rrd")), ours: true, mission: String::new(), modified: None, comment: String::new() }).collect();
        let mut st = State { replays: Some(many), ..State::default() };
        for _ in 0..30 {
            act(&mut st, Action::Scroll(1.0));
        }
        assert_eq!(st.pick, 30);
        act(&mut st, Action::Scroll(-1.0));
        assert_eq!(st.pick, 29);
    }

    // A file dated before 1970 has no date to show
    #[test]
    fn a_date_before_1970_reads_as_none() {
        assert_eq!(date_line(SystemTime::UNIX_EPOCH - Duration::from_secs(60), "AM", "PM"), NO_DATE);
    }

    // A data folder reached through a link (or one of its folders a link) is no place to change anything: every folder
    // from the data folder down is checked to be a real one when DELETE or EDIT COMMENT acts
    #[cfg(unix)]
    #[test]
    fn a_linked_data_folder_is_never_changed() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        let rec = real.join("recordings/a.rrd");
        file(&rec, 1_000);
        let linked = dir.path().join("data");
        symlink(&real, &linked).unwrap();
        let roots = Roots { data: Some(linked.clone()), game: None };
        let through = linked.join("recordings/a.rrd");
        assert!(remove(&through, &roots).is_err());
        assert!(write_comment(&through, "x", &roots).is_err());
        assert!(rec.exists() && !comment_path(&rec).exists());
        assert!(!can_change(&through, &roots));
        // The real folder named directly is fine
        let ok = Roots { data: Some(real.clone()), game: None };
        assert!(can_change(&rec, &ok));
    }

    // A comment whose temporary file cannot be written whole leaves no temporary file behind
    #[test]
    fn a_failed_comment_write_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("x.tmp");
        let failed = write_temp(&tmp, |_| Err(std::io::Error::other("disk full")));
        assert!(failed.is_err());
        assert!(!tmp.exists());
    }

    // EDIT COMMENT keeps the recording it was opened on by its path: rows read again meanwhile (a new recording put
    // first) do not move the comment onto another recording
    #[test]
    fn the_comment_goes_to_the_recording_it_was_opened_on() {
        let row = |name: &str| Replay { path: PathBuf::from(name), ours: true, mission: String::new(), modified: None, comment: String::new() };
        let mut st = State { replays: Some(vec![row("a.rrd"), row("b.rrd")]), ..State::default() };
        st.open_edit();
        st.replays = Some(vec![row("new.rrd"), row("a.rrd"), row("b.rrd")]);
        assert_eq!(st.edit_target(), Some(PathBuf::from("a.rrd")));
    }
}

#[cfg(test)]
mod one_shot_names {
    use super::*;

    #[test]
    fn a_one_shots_recording_is_listed_with_its_type() {
        let d = tempfile::tempdir().unwrap();
        for f in ["rm01.mis", "rm01.tht"] {
            std::fs::write(d.path().join(f), "x").unwrap();
        }
        let dirs = [d.path().to_path_buf()];
        assert_eq!(["mission\\rm01.tht", "data/mission/CL02_HRCMED.MDF", "rm01.mis"].map(|n| listed_mission(&dirs, n)), ["rm01.tht", "CL02_HRCMED", "rm01"]);
    }
}
