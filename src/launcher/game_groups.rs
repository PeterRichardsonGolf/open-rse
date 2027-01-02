//! OPTIONS' groups after the launcher's own: the game's options window pages (GAME, SOUND, GRAPHICS, ADVANCED,
//! MP GAME, MP SERVER, JOYSTICK), their rows built by `settings::game_rows`; then the added settings' groups
//! (`settings::extra_rows`).
//!
//! The rows come from the install's menus (data/menus.toml's options window) and rr's settings, which rr prints
//! (`rr --cvar-table`). rr is asked on its own thread the first time a game group shows (the other groups never wait),
//! and stopped when it has not answered in `cvar_timeout` (an engine older than the launcher opens its menus instead).
//! Until it answers, or when it cannot, every row is greyed and the foot says why; OPTIONS opened again asks again.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::super::settings::{self, Row};

/// The foot's words when the install has no menus file to read the game's pages from
pub const NO_MENUS: &str = "The game's options pages are read from data/menus.toml, which this install does not have yet.";
/// And when it has one that cannot be read
const UNREAD_MENUS: &str = "The game's options pages are read from data/menus.toml, which could not be read.";
/// The group that stands for the pages then
const NO_MENUS_GROUP: &str = "GAME";
/// The foot's words while rr is asked
pub const READING: &str = "Reading the engine's settings...";
/// How often the page looks for rr's answer while it waits
const POLL: Duration = Duration::from_millis(100);
/// How often the thread looks whether rr has ended
const WAIT_STEP: Duration = Duration::from_millis(20);

/// What rr answered: its settings, or why there are none
pub type Answer = Result<crate::cvar::Table, String>;

/// Asks `rr` for its settings on a thread of its own: the answer comes on the channel
pub fn probe(rr: PathBuf, game_dir: Option<PathBuf>, timeout: Duration) -> mpsc::Receiver<Answer> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(run_probe(&rr, game_dir.as_deref(), timeout));
    });
    rx
}

/// Runs `rr --cvar-table` and reads what it prints: refused when it does not end in `timeout` (it is stopped), ends
/// with a failure, or prints no settings
fn run_probe(rr: &Path, game_dir: Option<&Path>, timeout: Duration) -> Answer {
    let mut c = std::process::Command::new(rr);
    c.arg("--cvar-table").env("RR_SOUND_NULL", "1").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    if let Some(dir) = game_dir {
        c.arg("--game-dir").arg(dir);
    }
    let mut child = crate::own_console::quiet(&mut c).spawn().map_err(|e| format!("it could not be started ({e})"))?;
    let mut out = child.stdout.take().ok_or("it gave no output")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.read_to_end(&mut bytes);
        bytes
    });
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if began.elapsed() < timeout => std::thread::sleep(WAIT_STEP),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("it did not answer in {:.0} s and was stopped (an engine older than the launcher?)", timeout.as_secs_f32().ceil()));
            }
            Err(e) => return Err(format!("it could not be watched ({e})")),
        }
    };
    let bytes = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("it ended with {status}"));
    }
    let table = crate::cvar::Table::parse(&String::from_utf8_lossy(&bytes));
    if table.entries.is_empty() {
        return Err("it printed no settings (an engine older than the launcher?)".to_string());
    }
    Ok(table)
}

impl super::Launcher {
    /// The install's menus, read the first time OPTIONS shows
    pub(super) fn game_menus_load(&mut self) {
        if self.game_menus.is_none() && !self.game_menus_tried {
            self.game_menus_tried = true;
            let file = crate::shell::layout::Menus::file_for(&self.root);
            self.game_menus = crate::shell::layout::Menus::read(&file).ok();
            self.game_menus_unread = self.game_menus.is_none() && file.exists();
        }
    }

    /// rr's settings for a game group: asked once, off the page; its answer taken in when it comes
    pub(super) fn game_probe(&mut self, ctx: &eframe::egui::Context) {
        if let Some(rx) = &self.cvar_job {
            match rx.try_recv() {
                Ok(Ok(t)) => {
                    self.cvar_table = Some(t);
                    self.cvar_error = None;
                    self.cvar_job = None;
                }
                Ok(Err(e)) => {
                    self.cvar_error = Some(e);
                    self.cvar_job = None;
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(POLL),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.cvar_error = Some("it stopped without an answer".to_string());
                    self.cvar_job = None;
                }
            }
            return;
        }
        if self.cvar_table.is_some() || self.cvar_tried {
            return;
        }
        self.cvar_tried = true;
        if !self.rr.exists() {
            self.cvar_error = Some(format!("{} was not found beside the launcher", self.rr.display()));
            return;
        }
        self.cvar_job = Some(probe(self.rr.clone(), self.game_dir.clone(), self.cvar_timeout));
        ctx.request_repaint_after(POLL);
    }

    /// OPTIONS opened again: what could not be read is asked again (a new engine or menus file may be there now)
    pub(super) fn game_retry(&mut self) {
        if self.cvar_table.is_none() && self.cvar_job.is_none() {
            self.cvar_tried = false;
            self.cvar_error = None;
        }
        if self.game_menus.is_none() {
            self.game_menus_tried = false;
        }
    }

    /// The game's groups with their rows, at the values rr's config holds now (read once for all of them). Without
    /// the menus file, one group stands for the pages (the foot says why)
    pub(super) fn game_groups(&self) -> Vec<(String, Vec<Row>)> {
        if self.game_menus.is_none() && !self.game_menus_tried {
            return Vec::new();
        }
        let empty = crate::cvar::Table::default();
        let table = self.cvar_table.as_ref().unwrap_or(&empty);
        let text = self.config.as_ref().ok().and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let strings = &self.strings;
        let saved = |name: &str| crate::config::value_in(&text, name);
        match self.game_menus.as_ref() {
            Some(menus) => settings::game_rows(menus, table, &|k| super::table_word(strings, k), &saved),
            None => vec![(NO_MENUS_GROUP.to_string(), Vec::new())],
        }
    }

    /// The rows of the added settings' page `group`, at the values rr's config holds now
    pub(super) fn page_rows(&self, group: usize) -> Vec<Row> {
        let empty = crate::cvar::Table::default();
        let table = self.cvar_table.as_ref().unwrap_or(&empty);
        let text = self.config.as_ref().ok().and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let saved = |name: &str| crate::config::value_in(&text, name);
        settings::extra_rows(table, &saved).into_iter().nth(group).map(|(_, rows)| rows).unwrap_or_default()
    }

    /// Every group's word: the launcher's own, then the game's pages
    pub(super) fn group_names(&self) -> Vec<String> {
        settings::GROUPS.iter().map(|g| g.to_string()).chain(self.game_groups().into_iter().map(|(g, _)| g)).collect()
    }

    /// What the foot says on a game group: the menus file missing, rr being asked, or why rr's settings could not be
    /// read
    pub(super) fn game_note(&self) -> Option<String> {
        // The added settings' groups need no menus file
        let extras = matches!(self.screen, super::super::flow::Screen::Options(g) if g < settings::PAGE_GROUPS);
        if self.game_menus.is_none() && self.game_menus_tried && !extras {
            return Some(if self.game_menus_unread { UNREAD_MENUS } else { NO_MENUS }.to_string());
        }
        if self.cvar_job.is_some() {
            return Some(READING.to_string());
        }
        self.cvar_error.as_ref().map(|e| format!("The engine's settings could not be read: {e}."))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Launcher;
    use super::super::options_page::Zone;
    use crate::launcher::flow::Screen;
    use crate::launcher::focus::{Action, Dir};
    use crate::launcher::settings::{self, Value};
    use eframe::egui;
    use std::path::Path;

    #[test]
    fn a_pages_row_writes_rr_config_and_y_sets_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.open_options(settings::VIEW);
        step(&mut l, &ctx, vec![]);
        let fov = |l: &Launcher| l.setting_rows(settings::VIEW).into_iter().find(|r| r.key == "fov").expect("a fov row");
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        l.opage.row = l.setting_rows(settings::VIEW).iter().position(|r| r.key == "fov").unwrap();
        for a in [Action::Confirm, Action::Move(Dir::Right), Action::Back] {
            pad(&mut l, &ctx, a);
        }
        assert_eq!(cfg(dir.path(), "fov").as_deref(), Some("91"), "the field of view steps by a degree");
        assert!(fov(&l).changed());
        pad(&mut l, &ctx, Action::Y);
        assert_eq!(cfg(dir.path(), "fov").as_deref(), Some("90"));
        assert!(!fov(&l).changed());
    }

    #[test]
    fn the_group_list_keeps_every_group_in_reach_on_small_screens() {
        for size in [egui::vec2(1280.0, 720.0), egui::vec2(1280.0, 800.0)] {
            let dir = tempfile::tempdir().unwrap();
            let ctx = egui::Context::default();
            let mut l = launcher(dir.path());
            // The game's seven pages
            let pages: Vec<String> = ["game", "sound", "graphics", "advanced", "mp_game", "mp_server", "joystick"].iter().enumerate().map(|(k, n)| format!("{{ number = {k}, name = \"{n}\", title_key = \"{n}\", tab = {} }}", 83 + k)).collect();
            l.game_menus = Some(crate::shell::layout::Menus::parse(&format!("[screens.options]\npages = [{}]\nwidgets = []\n", pages.join(", "))).unwrap());
            let frame = |l: &mut Launcher, pad: Vec<Action>| {
                let input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
                let _ = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
            };
            l.open_options(0);
            frame(&mut l, vec![]);
            let groups = l.group_names().len();
            assert_eq!(groups, settings::GROUPS.len() + 7);
            let foot = size.y * (1.0 - 56.0 / 1080.0);
            for (g, to) in (1..groups).map(|g| (g, Action::RB)).chain((0..groups - 1).rev().map(|g| (g, Action::LB))) {
                frame(&mut l, vec![to]);
                frame(&mut l, vec![]);
                assert_eq!(l.screen, Screen::Options(g));
                let r = l.opage.group_rects[g];
                assert!(r.is_positive() && r.bottom() <= foot, "{size:?} group {g} at {r:?}");
            }
        }
    }

    fn launcher(dir: &Path) -> Launcher {
        let mut l = Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")));
        l.game_menus = Some(crate::shell::layout::Menus::parse(settings::tests::OPTIONS_TOML).unwrap());
        l.cvar_table = Some(settings::tests::table());
        l
    }

    fn step(l: &mut Launcher, ctx: &egui::Context, pad: Vec<Action>) {
        let input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
    }

    fn pad(l: &mut Launcher, ctx: &egui::Context, a: Action) {
        step(l, ctx, vec![a]);
    }

    fn cfg(dir: &Path, name: &str) -> Option<String> {
        crate::config::saved_value(&Ok(dir.join("scratch/rr.cfg")), name)
    }

    #[test]
    fn the_games_pages_follow_the_launchers_groups_and_a_row_writes_rr_config() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.open_options(settings::LIBRARY);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.group_names().len(), settings::GROUPS.len() + 5, "LIBRARY, then GAME, SOUND, GRAPHICS, ADVANCED and MP SERVER");
        // RB from LIBRARY goes on to GAME
        pad(&mut l, &ctx, Action::RB);
        assert_eq!(l.screen, Screen::Options(settings::GROUPS.len()));
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!((l.opage.zone, l.opage.row), (Zone::Rows, 0));
        // BLOOD: A turns it off in rr's config
        pad(&mut l, &ctx, Action::Confirm);
        assert_eq!(cfg(dir.path(), "blood").as_deref(), Some("0"));
        assert_eq!(l.setting_rows(settings::GROUPS.len())[0].value(), Value::Bool(false));
        // MOUSE SENSITIVITY: A takes the level, Right steps it, rr gets the scaled value
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Confirm);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        let v: f32 = cfg(dir.path(), "sensitivity").and_then(|w| w.parse().ok()).expect("a number");
        assert!((v - crate::shell::slider_value("sensitivity", 11, 0.0, 10.0, 0.1)).abs() < 1e-6, "{v}");
    }

    #[test]
    fn a_greyed_row_changes_nothing_and_the_foot_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        // MP SERVER, the last of the game's pages: SERVER NAME
        l.open_options(settings::GROUPS.len() + 4);
        step(&mut l, &ctx, vec![]);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        assert_eq!((l.opage.zone, l.opage.row), (Zone::Rows, 0));
        pad(&mut l, &ctx, Action::Confirm);
        assert!(!dir.path().join("scratch/rr.cfg").exists());
        assert_eq!(l.opage.note.as_deref(), Some(settings::NOT_USED));
    }

    #[test]
    fn a_choice_of_many_words_is_one_box_with_arrows_inside_its_row() {
        use crate::cvar::{TableEntry, TableKind, TableOrigin};
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        let sizes: Vec<String> = (0..24).map(|k| format!("{}x{}", 640 + 160 * k, 480 + 90 * k)).collect();
        let kind = TableKind::Int { count: 24, default: 0, choices: sizes.clone() };
        let t = l.cvar_table.as_mut().unwrap();
        *t.entries.iter_mut().find(|e| e.name == "detail_level").unwrap() = TableEntry { name: "detail_level".into(), description: String::new(), archived: true, origin: TableOrigin::Original, kind };
        let group = settings::GROUPS.len() + 2;
        l.open_options(group);
        step(&mut l, &ctx, vec![]);
        let k = l.setting_rows(group).iter().position(|r| r.key == "detail_level").unwrap();
        let (row, parts) = (l.opage.row_rects[k], l.opage.controls[k].clone());
        assert_eq!(parts.len(), 2, "an arrow at each side of the word");
        assert!(parts.iter().all(|(r, _)| row.contains_rect(*r)), "{parts:?} in {row:?}");
        assert_eq!(parts[1].1, Value::Word(sizes[1].clone()));
        // A takes it, Right and Left step it, B lets go
        l.opage.zone = Zone::Rows;
        l.opage.row = k;
        for a in [Action::Confirm, Action::Move(Dir::Right), Action::Move(Dir::Right), Action::Move(Dir::Left)] {
            pad(&mut l, &ctx, a);
        }
        assert_eq!((cfg(dir.path(), "detail_level").as_deref(), l.opage.zone, l.opage.adjusting), (Some(sizes[1].as_str()), Zone::Rows, true));
        pad(&mut l, &ctx, Action::Back);
        assert_eq!((l.screen, l.opage.adjusting), (Screen::Options(group), false));
    }

    #[test]
    fn without_rr_the_games_groups_say_what_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.cvar_table = None;
        l.open_options(settings::GROUPS.len());
        step(&mut l, &ctx, vec![]);
        assert!(l.setting_rows(settings::GROUPS.len()).iter().all(|r| r.inert));
        assert!(l.game_note().is_some_and(|n| n.contains("could not be read")), "{:?}", l.game_note());
    }

    #[test]
    fn rows_past_the_foot_scroll_into_view() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        // A page of twenty toggles
        let mut toml = String::from("[screens.options]\npages = [{ number = 0, name = \"game\", title_key = \"OMW_GAME\", tab = 83 }]\n");
        for k in 0..20 {
            toml += &format!("[[screens.options.widgets]]\nkind = \"button\"\nid = 1\nx = 181\ny = {}\ntype = 1\nbitmap = \"opt_radio_btn\"\ntext_key = \"T{k}\"\npage = \"game\"\n\n", 66 + 20 * k);
        }
        l.game_menus = Some(crate::shell::layout::Menus::parse(&toml).unwrap());
        l.open_options(settings::GROUPS.len());
        step(&mut l, &ctx, vec![]);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        for _ in 0..19 {
            pad(&mut l, &ctx, Action::Move(Dir::Down));
        }
        assert_eq!(l.opage.row, 19);
        let foot = 1080.0 - 56.0;
        let r = l.opage.row_rects[19];
        assert!(r.is_positive() && r.bottom() <= foot, "{r:?} under the foot");
        assert!(l.opage.first > 0, "the first rows went up");
    }

    /// An rr that is a shell script: `body` runs with the words it was given (its pid written to `pid` first)
    fn script(dir: &Path, body: &str) -> std::path::PathBuf {
        let rr = dir.join("rr");
        std::fs::write(&rr, format!("#!/bin/sh\necho $$ > {}/pid\n{body}\n", dir.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&rr, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        rr
    }

    fn alive(dir: &Path) -> bool {
        std::fs::read_to_string(dir.join("pid")).ok().and_then(|p| p.trim().parse::<u32>().ok()).is_some_and(|p| Path::new(&format!("/proc/{p}")).exists())
    }

    /// Frames until `done` holds, at most `secs` seconds
    fn until(l: &mut Launcher, ctx: &egui::Context, secs: f32, done: impl Fn(&Launcher) -> bool) {
        let t = std::time::Instant::now();
        while !done(l) && t.elapsed().as_secs_f32() < secs {
            step(l, ctx, vec![]);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn options_open_at_once_and_a_hung_rr_is_stopped_at_the_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.cvar_table = None;
        // An older rr that ignores the flag and opens its menus: it never ends by itself
        l.rr = script(dir.path(), "sleep 20");
        l.cvar_timeout = std::time::Duration::from_millis(400);
        let t = std::time::Instant::now();
        l.open_options(settings::START);
        step(&mut l, &ctx, vec![]);
        assert!(t.elapsed().as_secs_f32() < 1.0, "START waited {:?}", t.elapsed());
        assert!(!dir.path().join("pid").exists(), "START asks rr nothing");
        // A game group asks, off the page: the page draws at once and says it is reading
        let t = std::time::Instant::now();
        l.open_options(settings::GROUPS.len());
        step(&mut l, &ctx, vec![]);
        assert!(t.elapsed().as_secs_f32() < 1.0, "GAME waited {:?}", t.elapsed());
        until(&mut l, &ctx, 5.0, |l| l.game_note().is_some_and(|n| n.contains("did not answer")));
        assert!(l.game_note().is_some_and(|n| n.contains("did not answer")), "{:?}", l.game_note());
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!alive(dir.path()), "the hung rr was stopped");
    }

    #[test]
    fn an_rr_that_fails_is_not_read_as_a_table() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.cvar_table = None;
        l.rr = script(dir.path(), "printf 'blood\\tline\\t1\\toriginal\\tbool\\t1\\n'; exit 3");
        l.open_options(settings::GROUPS.len());
        until(&mut l, &ctx, 5.0, |l| l.game_note().is_some_and(|n| !n.contains("Reading")));
        assert!(l.cvar_table.is_none(), "a part of a table from a failed rr is not taken");
        assert!(l.game_note().is_some_and(|n| n.contains('3')), "{:?}", l.game_note());
    }

    #[test]
    fn without_menus_the_games_group_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.game_menus = None;
        l.open_options(settings::GROUPS.len());
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.group_names().len(), settings::GROUPS.len() + 1, "one game group stands for the missing pages");
        assert_eq!(l.game_note().as_deref(), Some(super::NO_MENUS));
    }

    #[test]
    fn a_grey_row_without_rr_keeps_the_engines_reason() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.cvar_table = None;
        l.open_options(settings::GROUPS.len());
        until(&mut l, &ctx, 3.0, |l| l.game_note().is_some_and(|n| !n.contains("Reading")));
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        pad(&mut l, &ctx, Action::Move(Dir::Down));
        pad(&mut l, &ctx, Action::Confirm);
        assert_ne!(l.opage.note.as_deref(), Some(settings::NOT_USED), "BLOOD is greyed because rr was not read, not because rr has no such setting");
        assert!(l.setting_rows(settings::GROUPS.len())[1].help.contains("engine"));
    }

    #[test]
    fn picking_the_same_detail_level_again_reapplies_its_preset() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        std::fs::create_dir_all(dir.path().join("scratch")).unwrap();
        // DETAIL LEVEL is Medium, fog turned off by hand since
        std::fs::write(dir.path().join("scratch/rr.cfg"), "detail_level medium\nr_fog 0\n").unwrap();
        let graphics = settings::GROUPS.len() + 2;
        l.open_options(graphics);
        step(&mut l, &ctx, vec![]);
        let medium = l.opage.controls[0].iter().find(|(_, v)| *v == Value::Word("medium".into())).map(|(r, _)| r.center()).expect("MEDIUM");
        let b = |pressed| egui::Event::PointerButton { pos: medium, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let input = |events| egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0))), ..Default::default() };
        for events in [vec![egui::Event::PointerMoved(medium)], vec![b(true)], vec![b(false)]] {
            let _ = ctx.run_ui(input(events), |ui| l.frame(ui, Some(vec![])));
        }
        assert_eq!(cfg(dir.path(), "r_fog").as_deref(), Some("1"), "Medium picked again puts its fog back, as the game's list does");
    }

    #[test]
    fn a_typed_level_is_clamped_when_the_field_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.open_options(settings::GROUPS.len());
        step(&mut l, &ctx, vec![]);
        // MOUSE SENSITIVITY's number: 99 typed, held at the top level when the field is left
        let key = l.setting_rows(settings::GROUPS.len())[1].key;
        l.opage.typing = Some((key, "99".to_string()));
        l.options_take_typed();
        assert!(l.opage.typing.is_none());
        let v: f32 = cfg(dir.path(), "sensitivity").and_then(|w| w.parse().ok()).expect("a number");
        assert_eq!(v, crate::shell::slider_value("sensitivity", 20, 0.0, 10.0, 0.1));
    }

    #[test]
    fn the_right_stick_scrolls_the_rows_and_the_ring_follows() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        let mut toml = String::from("[screens.options]\npages = [{ number = 0, name = \"game\", title_key = \"OMW_GAME\", tab = 83 }]\n");
        for k in 0..20 {
            toml += &format!("[[screens.options.widgets]]\nkind = \"button\"\nid = 1\nx = 181\ny = {}\ntype = 1\nbitmap = \"opt_radio_btn\"\ntext_key = \"T{k}\"\npage = \"game\"\n\n", 66 + 20 * k);
        }
        l.game_menus = Some(crate::shell::layout::Menus::parse(&toml).unwrap());
        l.open_options(settings::GROUPS.len());
        step(&mut l, &ctx, vec![]);
        pad(&mut l, &ctx, Action::Move(Dir::Right));
        for _ in 0..12 {
            pad(&mut l, &ctx, Action::Scroll(1.0));
        }
        assert!(l.opage.first > 0, "the stick scrolled the rows");
        assert!(l.opage.row >= l.opage.first && l.opage.row_rects[l.opage.row].is_positive(), "the ring's row is in view");
        // Page Up goes back up
        for _ in 0..20 {
            pad(&mut l, &ctx, Action::Scroll(-1.0));
        }
        assert_eq!(l.opage.first, 0);
    }

    #[test]
    fn a_menus_file_that_cannot_be_read_is_said_as_that() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("data/menus.toml"), "[screens.a\n").unwrap();
        let mut l = Launcher::new_in(dir.path().join("no-such-rr"), None, dir.path(), Some(dir.path().join("scratch")));
        l.game_menus_load();
        assert!(l.game_note().is_some_and(|n| n.contains("could not be read")), "{:?}", l.game_note());
    }
}
