//! The original's strip in the game: the game's art, fonts and tables read once through the
//! mod-aware data path (and again when the game's files change, as a language does), and the
//! strip's draws (`rogue_reborn::strip`) drawn along the bottom of the display through the shell's
//! renderer.

use std::collections::HashMap;
use std::path::Path;

use rogue_reborn::datapath::DataPath;
use rogue_reborn::hud_modern::IconKey;
use rogue_reborn::shell::assets::Assets;
use rogue_reborn::shell::Draw;
use rogue_reborn::shell::tables::Tables;
use rogue_reborn::strip::trace::{self, HeartTrace, Span};
use rogue_reborn::strip::{self, Flashes, StripFacts};

use crate::shell_gl::{ArtSource, Fit, ShellGl};

/// What is read: the game's art and tables, the renderer for them, and the picture files each
/// item names (read from its file once)
struct Loaded {
    dp: DataPath,
    assets: Assets,
    tables: Tables,
    gl: ShellGl,
    read_at: u64,
    pictures: HashMap<IconKey, (Option<String>, Option<String>)>,
    /// The heart traces' pictures as columns, by how a member is
    traces: [Vec<Span>; 4],
}

#[derive(Default)]
pub struct StripGl {
    loaded: Option<Loaded>,
    flashes: Flashes,
    /// Each row's heart trace on the member page, with whose it is
    traces: Vec<(usize, HeartTrace)>,
}

impl Loaded {
    fn open() -> Loaded {
        let dp = DataPath::current();
        let tables = Tables::load(&dp);
        let assets = Assets::new(dp.clone());
        let traces = trace::ART.map(|name| assets.bitmap_path(name).and_then(|p| trace::read_spans(&p)).unwrap_or_default());
        Loaded { gl: ShellGl::for_art(&tables), assets, dp, tables, read_at: rogue_reborn::gamedata::changes(), pictures: HashMap::new(), traces }
    }

    /// The picture's file and the slot icon's file the item's own file names
    fn pictures(&mut self, key: &IconKey) -> (Option<String>, Option<String>) {
        if let Some(p) = self.pictures.get(key) {
            return p.clone();
        }
        let text = match key {
            IconKey::Gun(file) => self.dp.find_in(&["kit"], file, "wpn").and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()),
            IconKey::Grenade(name) | IconKey::Item(name) => self.dp.roots.iter().filter_map(|r| rogue_reborn::util::find_path(r, "kit")).find_map(|kit| strip::item_file(&kit, name)),
        };
        let names = text.map(|t| strip::pictures_in(&t)).unwrap_or_default();
        self.pictures.insert(key.clone(), names.clone());
        names
    }
}

impl StripGl {
    /// The game's files chosen again since they were read (a language): they are read afresh
    fn refresh(&mut self) {
        if self.loaded.as_ref().is_some_and(|l| l.read_at != rogue_reborn::gamedata::changes()) {
            if let Some(mut old) = self.loaded.take() {
                old.gl.release();
            }
        }
    }

    /// Draws the strip over the frame: the panel at the unit of the original's video mode `mode`,
    /// centred on the bottom of the framebuffer
    pub fn draw(&mut self, mut facts: StripFacts, now: f32, framebuffer: [i32; 2], mode: [u32; 2]) {
        self.refresh();
        self.flashes.update(now, &mut facts.teams);
        let l = self.loaded.get_or_insert_with(Loaded::open);
        facts.name_art(|key| l.pictures(key));
        let now_ms = (now * 1000.0) as u32;
        // A row's trace sweeps on while its member stays in it; a new member starts a new one
        self.traces.truncate(facts.page.rows.len());
        for (k, row) in facts.page.rows.iter_mut().enumerate() {
            match self.traces.get_mut(k) {
                Some((slot, t)) if *slot == row.slot => t.update(now_ms, row.state, &l.traces),
                Some(entry) => *entry = (row.slot, HeartTrace::bind(row.state, now_ms)),
                None => self.traces.push((row.slot, HeartTrace::bind(row.state, now_ms))),
            }
            row.trace = Some(self.traces[k].1.clone());
        }
        let draws = strip::panel_draws(&facts, &l.tables, &l.assets, now_ms);
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &draws, framebuffer, Fit::panel(framebuffer, mode));
    }

    /// Draws a list made with the game's tables (`draws`), in the framebuffer's own pixels: the
    /// map windows, whose sizes are the screen's
    pub fn draw_screen(&mut self, draws: impl FnOnce(&Tables) -> Vec<Draw>, framebuffer: [i32; 2]) {
        self.refresh();
        let l = self.loaded.get_or_insert_with(Loaded::open);
        let list = draws(&l.tables);
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &list, framebuffer, Fit::at(1.0, [0.0, 0.0], [0.0, 0.0]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The panel is centred across the display and rests on its bottom edge, at the unit of the
    // original's mode, whatever shape the display is
    #[test]
    fn the_strip_is_centred_and_rests_on_the_bottom_at_any_width() {
        for size in [[2560, 1080], [1280, 1024], [3840, 2160], [1920, 1080]] {
            let fit = Fit::panel(size, size.map(|v| v as u32));
            let [x, y] = fit.pixel([0.0, 0.0]);
            assert_eq!(fit.scale, 1.0, "{size:?}: one pixel a unit in the mode's own size");
            assert_eq!(x, ((size[0] - 640) / 2) as f32, "{size:?}");
            assert_eq!(y, (size[1] - 122) as f32, "{size:?}");
            let [_, bottom] = fit.pixel([0.0, 122.0]);
            assert_eq!(bottom, size[1] as f32);
        }
        // On a bigger display than the mode the units grow whole with it
        let fit = Fit::panel([3840, 2160], [1920, 1080u32]);
        assert_eq!(fit.scale, 2.0);
        assert_eq!(fit.pixel([0.0, 122.0])[1], 2160.0);
    }
}
