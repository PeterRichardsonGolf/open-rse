//! Draws the classic HUD's frame rate readout (perf_classic.rs) with the font and colour table of the install, in
//! whole-pixel units of its own.

use rogue_reborn::datapath::DataPath;
use rogue_reborn::perf_classic;
use rogue_reborn::perf_panel::{Facts, Mode};
use rogue_reborn::shell::assets::Assets;
use rogue_reborn::shell::tables::Tables;

use crate::shell_gl::{ArtSource, Fit, ShellGl};

struct Loaded {
    assets: Assets,
    tables: Tables,
    gl: ShellGl,
    read_at: u64,
}

#[derive(Default)]
pub struct PerfGl {
    loaded: Option<Loaded>,
}

impl PerfGl {
    /// Draws the readout at the framebuffer's top right; `clock_unit`: the replay clock's pixels to a unit, in a replay
    pub fn draw(&mut self, facts: &Facts, mode: Mode, clock_unit: Option<f32>, hud_scale: f32, framebuffer: [i32; 2]) {
        if mode == Mode::Off {
            return;
        }
        // The game's files chosen again since they were read (a language): they are read afresh
        if self.loaded.as_ref().is_some_and(|l| l.read_at != rogue_reborn::gamedata::changes()) {
            if let Some(mut old) = self.loaded.take() {
                old.gl.release();
            }
        }
        let l = self.loaded.get_or_insert_with(|| {
            let dp = DataPath::current();
            let tables = Tables::load(&dp);
            Loaded { gl: ShellGl::for_art(&tables), assets: Assets::new(dp), tables, read_at: rogue_reborn::gamedata::changes() }
        });
        let unit = perf_classic::unit(framebuffer[1] as f32, hud_scale);
        let top = perf_classic::top(clock_unit, &l.tables, &l.assets, unit);
        let draws = perf_classic::readout_draws(facts, mode, &l.tables, &l.assets, framebuffer[0] as f32 / unit, top);
        l.gl.draw_art(ArtSource { assets: &l.assets, tables: &l.tables }, &draws, framebuffer, Fit::at(unit, [0.0, 0.0], [0.0, 0.0]));
    }
}
