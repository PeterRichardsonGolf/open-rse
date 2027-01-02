//! OPTIONS' HUD page in the launcher: three looks as pictures over the rows, each a press away, and the rows that
//! fine-tune the one picked (par+: hud_style)

use super::super::hud_frames;
use super::super::settings::{self, Kind, Origin, Row, Store, Value};
use super::Launcher;
use eframe::egui;
use crate::shell::pages::{self, HudLook, LOOKS, LOOK_BACK, LOOK_NAMES};
use crate::strip::layout::{self, StripLayout, PANEL_UNITS};
use crate::strip::PageMode;

/// The line under each look's name
pub(super) const LOOK_LINES: [&str; 3] = ["Panels in the corners", "The classic strip, small and see-through", "The classic strip at its full size"];
/// The row after the HUD's rows that puts the look back, and its words once pressed
pub(super) const PAGE_BACK: &str = "page_back";
const BACK_TITLE: &str = "Set this page back";
const BACK_HELP: &str = "Puts every setting of this look back to the look's own value. Press it twice.";
const PRESS_AGAIN: &str = "PRESS AGAIN";
/// The size of the menus in the game: a classic look sets it, so it is kept with the look that is left
const MENU_SIZE: &str = "menu_scale";

/// What the launcher keeps of the HUD page while it runs
#[derive(Default)]
pub(super) struct Hud {
    /// The values the player had set in each look, as it was left
    tuned: [Option<Vec<(&'static str, String)>>; 3],
    /// SET THIS PAGE BACK pressed once
    pub armed: bool,
    /// The looks' pictures being taken
    pub frames: Option<super::super::crosshair_frames::Maker>,
}

/// Two words for one value (a number by its size, a name by its letters)
fn same(a: &str, b: &str) -> bool {
    match (a.parse::<f32>(), b.parse::<f32>()) {
        (Ok(a), Ok(b)) => (a - b).abs() < 0.005,
        _ => a.eq_ignore_ascii_case(b),
    }
}

/// A part of the strip over a picture: where it comes from in the strip's frame and where it goes, each as parts of
/// the screen (left, top, width, height)
pub(super) fn strip_parts(fb: [i32; 2], mode: [u32; 2], layout_name: &str, scale: f32) -> Vec<([f32; 4], [f32; 4])> {
    // The frame holds the strip in one piece at its full size
    let whole = layout::pieces(PANEL_UNITS, StripLayout::Overlay, fb, mode, 1.0, PageMode::Member);
    let Some(full) = whole.first().map(|p| p.to) else { return Vec::new() };
    let of = |r: [f32; 4]| [r[0] / fb[0] as f32, r[1] / fb[1] as f32, r[2] / fb[0] as f32, r[3] / fb[1] as f32];
    layout::pieces(PANEL_UNITS, StripLayout::from_name(layout_name), fb, mode, scale, PageMode::Member)
        .iter()
        .map(|p| {
            let column = full[2] as f32 / PANEL_UNITS[0];
            let from = [full[0] as f32 + p.from as f32 * column, full[1] as f32, p.width as f32 * column, full[3] as f32];
            (of(from), of(p.to.map(|v| v as f32)))
        })
        .collect()
}

impl Launcher {
    /// A setting's value as rr's config takes it: the saved one, else its default
    pub(super) fn hud_word(&self, name: &str) -> Option<String> {
        use crate::cvar::TableKind;
        if let Some(w) = crate::config::saved_value(&self.config, name) {
            // A layout saved as older versions did reads as rr reads it
            return Some(if name == "hud_strip" { layout::current_name(&w).to_string() } else { w });
        }
        Some(match &self.cvar_table.as_ref()?.get(name)?.kind {
            TableKind::Bool { default } => (*default as u8).to_string(),
            TableKind::Float { default, .. } => default.to_string(),
            TableKind::Int { default, choices, .. } => choices.get(*default).cloned().unwrap_or_else(|| default.to_string()),
            TableKind::Name { default, .. } | TableKind::Text { default } => default.clone(),
        })
    }

    /// Whether the classic HUD is the one in use (unsaved: rr starts on the modern one)
    fn hud_original(&self) -> bool {
        self.hud_word("hud_style").is_some_and(|w| w == "1" || w.eq_ignore_ascii_case("original"))
    }

    /// The look in use
    pub(super) fn hud_look(&self) -> HudLook {
        let scale = self.hud_word("hud_strip_scale").and_then(|w| w.parse().ok()).unwrap_or(1.0);
        pages::look_in_use(!self.hud_original(), scale, &self.hud_word("hud_look").unwrap_or_default())
    }

    /// The video mode the game draws its strip in: the RESOLUTION saved, else the one it starts in
    pub(super) fn hud_mode(&self) -> [u32; 2] {
        self.rr_resolution().map_or(crate::strip::layout::FIRST_MODE, |(w, h)| [w as u32, h as u32])
    }

    /// The game's window in pixels
    pub(super) fn hud_screen(&self) -> [i32; 2] {
        let (w, h) = self.xwindow;
        [w.max(1.0) as i32, h.max(1.0) as i32]
    }

    /// What a look writes on this screen
    pub(super) fn hud_values(&self, look: HudLook) -> Vec<(&'static str, String)> {
        pages::look_table(look)
            .iter()
            .map(|&(n, w)| match (look, n) {
                (HudLook::Original, "hud_strip_scale") => (n, pages::original_strip_scale(self.hud_screen(), Some(self.hud_mode())).to_string()),
                _ => (n, w.to_string()),
            })
            .collect()
    }

    /// Whether any setting differs from the look in use
    pub(super) fn hud_changed(&self) -> bool {
        self.hud_values(self.hud_look()).iter().any(|(n, w)| self.hud_word(n).is_some_and(|now| !same(&now, w)))
    }

    /// Picks the look `k`: the one left keeps the player's values, the one taken gives them back
    pub(super) fn take_look(&mut self, k: usize) {
        let Some(&next) = LOOKS.get(k) else { return };
        let now = self.hud_look();
        let place = |l| LOOKS.iter().position(|x| *x == l).unwrap_or(0);
        if next == now {
            self.write_look(next, Vec::new());
            return;
        }
        let keys: Vec<&'static str> = pages::look_table(now).iter().map(|(n, _)| *n).collect();
        let more = (!keys.contains(&MENU_SIZE)).then_some(MENU_SIZE);
        let kept: Vec<(&'static str, String)> = keys.into_iter().chain(more).filter_map(|n| Some((n, self.hud_word(n)?))).collect();
        self.hudg.tuned[place(now)] = Some(kept);
        // The look's values, with what the player had set in it over them (a value that could not be read was not kept)
        let mut values = self.hud_values(next);
        for (name, word) in self.hudg.tuned[place(next)].clone().unwrap_or_default() {
            values.retain(|(n, _)| *n != name);
            values.push((name, word));
        }
        self.write_look(next, values);
    }

    /// Puts the look in use back to its own values
    pub(super) fn restore_look(&mut self) {
        let look = self.hud_look();
        let values = self.hud_values(look);
        self.write_look(look, values);
    }

    fn write_look(&mut self, look: HudLook, values: Vec<(&'static str, String)>) {
        let pairs: Vec<(&str, &str)> = values.iter().map(|(n, w)| (*n, w.as_str())).chain([("hud_look", pages::look_word(look))]).collect();
        match self.config.clone().and_then(|p| crate::config::set_values(&p, &pairs)) {
            Ok(()) => self.opage.note = None,
            Err(e) => self.opage.note = Some(e),
        }
    }

    /// The HUD page's rows: those of the HUD in use (its look is picked on the pictures), then SET THIS PAGE BACK
    pub(super) fn hud_rows(&self) -> Vec<Row> {
        let original = self.hud_original();
        let mut rows = self.page_rows(settings::HUD);
        rows.retain(|r| r.key != "hud_style" && pages::row_shown(r.key, original));
        let mut back = Row::new(PAGE_BACK, BACK_TITLE, BACK_HELP, Kind::Action, Origin::Original(Value::Word(String::new())), Store::Launcher);
        let k = LOOKS.iter().position(|l| *l == self.hud_look()).unwrap_or(0);
        back.labels = vec![if self.hudg.armed { PRESS_AGAIN } else { LOOK_BACK[k] }.to_string()];
        rows.push(back);
        rows
    }

    /// SET THIS PAGE BACK: the first press asks, the second does it
    pub(super) fn press_page_back(&mut self) {
        if std::mem::replace(&mut self.hudg.armed, true) {
            self.hudg.armed = false;
            self.restore_look();
        }
    }

    /// The looks' pictures for this install and screen: taken by rr the first time the page opens
    pub(super) fn hud_frames(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.hud_frames_dir() else { return };
        if self.hudg.frames.as_ref().is_some_and(|f| f.dir != dir) {
            self.hudg.frames = None;
        }
        if let Some(f) = self.hudg.frames.as_mut() {
            if f.poll() {
                self.textures.retain(|k, _| !k.starts_with("hud:"));
            }
            return;
        }
        let (w, h) = self.xwindow;
        if hud_frames::all_made(&dir) || !self.rr.exists() || w < 1.0 || h < 1.0 {
            return;
        }
        let wake = ctx.clone();
        self.hudg.frames = Some(hud_frames::take(self.rr.clone(), self.game_dir.clone(), dir, [w as u32, h as u32], self.hud_mode(), move || wake.request_repaint()));
    }

    fn hud_frames_dir(&self) -> Option<std::path::PathBuf> {
        let [w, h] = self.hud_screen().map(|v| v as u32);
        Some(hud_frames::dir(self.user.as_deref()?, &self.root, [w, h], self.hud_mode()))
    }

    /// The picture `k` of `hud_frames::NAMES` as a texture, when it is made
    pub(super) fn hud_texture(&mut self, ctx: &egui::Context, k: usize) -> Option<egui::TextureHandle> {
        let dir = self.hud_frames_dir()?;
        let key = format!("hud:{}:{k}", dir.display());
        if !self.textures.contains_key(&key) {
            let path = hud_frames::path(&dir, k);
            let t = std::fs::read(path).ok().and_then(|b| super::super::thumbs::decode(&b)).map(|(w, h, px)| {
                ctx.load_texture(&key, egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px), egui::TextureOptions::LINEAR)
            });
            self.textures.insert(key.clone(), t);
        }
        self.textures.get(&key).cloned().flatten()
    }

    /// The strip's chosen size, opacity and layout in the look `k`'s picture: the settings' for the look in use,
    /// else what picking it would write
    pub(super) fn strip_of(&self, k: usize) -> (String, f32, f32) {
        let look = LOOKS[k];
        let values = if look == self.hud_look() { Vec::new() } else { self.hudg.tuned[k].clone().unwrap_or_else(|| self.hud_values(look)) };
        let word = |name: &str| values.iter().find(|(n, _)| *n == name).map(|(_, w)| w.clone()).or_else(|| self.hud_word(name));
        let number = |name: &str| word(name).and_then(|w| w.parse::<f32>().ok()).unwrap_or(1.0);
        (word("hud_strip").unwrap_or_default(), number("hud_strip_scale"), number("hud_strip_opacity"))
    }

    pub(super) fn look_name(k: usize) -> &'static str {
        LOOK_NAMES[k]
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::focus::{Action, Dir};
    use super::super::options_page::Zone;
    use super::*;
    use eframe::egui;
    use std::path::Path;

    fn open(dir: &Path, ctx: &egui::Context) -> Launcher {
        let mut l = Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")));
        l.open_options(settings::HUD);
        step(&mut l, ctx, vec![]);
        l
    }

    fn step(l: &mut Launcher, ctx: &egui::Context, pad: Vec<Action>) {
        let input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
    }

    fn pads(l: &mut Launcher, ctx: &egui::Context, a: &[Action]) {
        for a in a {
            step(l, ctx, vec![*a]);
        }
    }

    fn saved(dir: &Path, name: &str) -> Option<String> {
        crate::config::saved_value(&Ok(dir.join("scratch/rr.cfg")), name)
    }

    const RIGHT: Action = Action::Move(Dir::Right);
    const LEFT: Action = Action::Move(Dir::Left);
    const DOWN: Action = Action::Move(Dir::Down);
    const UP: Action = Action::Move(Dir::Up);

    #[test]
    fn two_presses_from_options_give_the_original_look_and_each_writes_its_column() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        pads(&mut l, &ctx, &[RIGHT]);
        assert_eq!((l.opage.zone, l.hud_look()), (Zone::Looks, HudLook::Modern));
        assert_eq!(saved(dir.path(), "hud_style"), None, "coming to the looks writes nothing");
        pads(&mut l, &ctx, &[RIGHT]);
        for (name, word) in l.hud_values(HudLook::Original) {
            assert_eq!(saved(dir.path(), name).as_deref(), Some(word.as_str()), "{name}");
        }
        assert!(!l.hud_changed());
        pads(&mut l, &ctx, &[RIGHT]);
        assert_eq!(saved(dir.path(), "hud_strip_scale").as_deref(), Some("1"));
        pads(&mut l, &ctx, &[Action::Confirm]);
        assert_eq!(saved(dir.path(), "hud_style").as_deref(), Some("modern"), "A goes to the next look, round to the first");
        pads(&mut l, &ctx, &[LEFT]);
        assert_eq!(l.opage.zone, Zone::Groups, "Left from the first look is the groups");
    }

    #[test]
    fn the_rows_are_those_of_the_hud_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        let keys = |l: &Launcher| l.setting_rows(settings::HUD).iter().map(|r| r.key).collect::<Vec<_>>();
        let modern = keys(&l);
        assert!(modern.contains(&"hud_max_aspect") && !modern.contains(&"hud_strip") && !modern.contains(&"hud_style"), "{modern:?}");
        assert_eq!(modern.last(), Some(&PAGE_BACK));
        pads(&mut l, &ctx, &[RIGHT, RIGHT]);
        let original = keys(&l);
        assert!(original.contains(&"hud_strip") && !original.contains(&"hud_max_aspect"), "{original:?}");
        pads(&mut l, &ctx, &[DOWN]);
        assert_eq!((l.opage.zone, l.opage.row), (Zone::Rows, 0));
        pads(&mut l, &ctx, &[UP]);
        assert_eq!(l.opage.zone, Zone::Looks);
    }

    #[test]
    fn a_looks_own_changes_come_back_and_y_and_the_last_row_set_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        crate::config::set_values(&dir.path().join("scratch/rr.cfg"), &[("hud_scale", "1.5")]).unwrap();
        assert!(l.hud_changed());
        pads(&mut l, &ctx, &[RIGHT, RIGHT]);
        assert_eq!(saved(dir.path(), "hud_scale").as_deref(), Some("0.9"));
        pads(&mut l, &ctx, &[LEFT]);
        assert_eq!(saved(dir.path(), "hud_scale").as_deref(), Some("1.5"), "MODERN's own size comes back");
        pads(&mut l, &ctx, &[Action::Y]);
        assert_eq!(saved(dir.path(), "hud_scale").as_deref(), Some("1"), "Y on the looks sets the look back");
        // The last row asks once
        crate::config::set_values(&dir.path().join("scratch/rr.cfg"), &[("hud_scale", "1.5")]).unwrap();
        let last = l.setting_rows(settings::HUD).len() - 1;
        pads(&mut l, &ctx, &[DOWN]);
        l.opage.row = last;
        pads(&mut l, &ctx, &[Action::Confirm]);
        assert_eq!(saved(dir.path(), "hud_scale").as_deref(), Some("1.5"));
        assert_eq!(l.setting_rows(settings::HUD)[last].labels, [PRESS_AGAIN]);
        pads(&mut l, &ctx, &[Action::Confirm]);
        assert_eq!(saved(dir.path(), "hud_scale").as_deref(), Some("1"));
        assert_eq!(l.setting_rows(settings::HUD)[last].labels, ["TO MODERN"]);
    }

    #[test]
    fn the_strip_is_cut_from_its_full_size_frame_and_put_where_the_game_puts_it() {
        let fb = [1920, 1080];
        let full = strip_parts(fb, [640, 480], "overlay", 1.0);
        assert_eq!(full.len(), 1);
        assert_eq!(full[0].0, full[0].1, "at full size it goes back where it came from");
        let small = strip_parts(fb, [640, 480], "overlay", 0.6);
        assert_eq!(small[0].0, full[0].0, "cut from the same place");
        assert!((small[0].1[2] - 0.6 * full[0].1[2]).abs() < 0.002, "{small:?} {full:?}");
        assert!((small[0].1[1] + small[0].1[3] - 1.0).abs() < 0.002, "at the foot of the screen");
        assert_eq!(strip_parts(fb, [640, 480], "split", 0.6).len(), 3);
    }

    #[test]
    fn the_look_picked_is_saved_and_an_old_config_has_it_worked_out() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        let cfg = dir.path().join("scratch/rr.cfg");
        crate::config::set_values(&cfg, &[("hud_style", "original"), ("hud_strip_scale", "1")]).unwrap();
        assert_eq!(l.hud_look(), HudLook::Large, "no saved choice: by the strip's size");
        crate::config::set_values(&cfg, &[("hud_look", "original")]).unwrap();
        assert_eq!(l.hud_look(), HudLook::Original);
        crate::config::set_values(&cfg, &[("hud_style", "modern")]).unwrap();
        assert_eq!(l.hud_look(), HudLook::Modern, "a choice the HUD no longer is does not count");
        l.take_look(2);
        assert_eq!(saved(dir.path(), "hud_look").as_deref(), Some("large"));
    }

    #[test]
    fn a_strip_layout_saved_as_a_number_reads_as_the_game_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        // rr's table as far as the row reads it: without one it is greyed
        let words = || crate::strip::layout::LAYOUT_NAMES.map(str::to_string).to_vec();
        l.cvar_table = Some(crate::cvar::Table { entries: vec![crate::cvar::TableEntry {
            name: "hud_strip".into(), description: String::new(), archived: true, origin: crate::cvar::TableOrigin::Original,
            kind: crate::cvar::TableKind::Name { default: "overlay".into(), names: words(), choices: words() },
        }] });
        let cfg = dir.path().join("scratch/rr.cfg");
        for (old, now) in [("2", StripLayout::Split), ("3", StripLayout::Compact), ("original", StripLayout::Overlay)] {
            crate::config::set_values(&cfg, &[("hud_style", "original"), ("hud_strip", old)]).unwrap();
            let row = l.setting_rows(settings::HUD).into_iter().find(|r| r.key == "hud_strip").unwrap();
            let word = crate::strip::layout::LAYOUT_NAMES[now as usize];
            assert_eq!(row.value(), settings::Value::Word(word.into()), "{old}");
            let k = LOOKS.iter().position(|x| *x == l.hud_look()).unwrap();
            assert_eq!(StripLayout::from_name(&l.strip_of(k).0), now, "{old}");
        }
    }
}
