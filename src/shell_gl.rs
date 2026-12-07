//! Drawing the shell (`rogue_reborn::shell`) with GL: the 640x480 grid scaled by a whole multiple
//! where it fits, centred, with bars round it, as the retail game pillarboxes its shell; the
//! game's bitmaps as textures (the colour key clear) and its fonts tinted.

use std::collections::HashMap;
use std::rc::Rc;

use rogue_reborn::rsb;
use rogue_reborn::shell::{Draw, GRID, Shell};
use rogue_reborn::ui::font::Font;

use crate::opengl::*;

/// Where the grid goes in a framebuffer: its scale and its top left
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub scale: f32,
    pub offset: [f32; 2],
}

impl Fit {
    /// The largest whole multiple of the grid that fits, or the largest fraction under 1
    pub fn of(framebuffer: [i32; 2]) -> Fit {
        let (w, h) = (framebuffer[0] as f32, framebuffer[1] as f32);
        let fit = (w / GRID[0]).min(h / GRID[1]);
        let scale = if fit >= 1.0 { fit.floor() } else { fit.max(1e-3) };
        Fit { scale, offset: [((w - GRID[0] * scale) / 2.0).floor(), ((h - GRID[1] * scale) / 2.0).floor()] }
    }

    /// The grid at one pixel a unit where it fits, as the original draws its windows over a game
    /// at the display's own resolution; smaller than the grid, as large as fits
    pub fn one_to_one(framebuffer: [i32; 2]) -> Fit {
        let (w, h) = (framebuffer[0] as f32, framebuffer[1] as f32);
        let scale = (w / GRID[0]).min(h / GRID[1]).clamp(1e-3, 1.0);
        Fit { scale, offset: [((w - GRID[0] * scale) / 2.0).floor(), ((h - GRID[1] * scale) / 2.0).floor()] }
    }

    /// The grid point under a window point (the window's units may differ from its pixels)
    pub fn grid_point(&self, cursor: [f64; 2], window: [i32; 2], framebuffer: [i32; 2]) -> [f32; 2] {
        let px = |i: usize| cursor[i] as f32 * framebuffer[i] as f32 / window[i].max(1) as f32;
        [(px(0) - self.offset[0]) / self.scale, (px(1) - self.offset[1]) / self.scale]
    }
}

struct Texture {
    id: u32,
    size: [u32; 2],
}

pub struct ShellGl {
    bitmaps: HashMap<String, Option<Texture>>,
    fonts: HashMap<String, Option<(u32, Rc<Font>)>>,
    key: [u8; 3],
}

fn upload(w: u32, h: u32, rgba: &[u8]) -> Option<u32> {
    let id = upload_rgba_to_gl(w, h, rgba)?;
    unsafe {
        // The grid is drawn at a whole multiple: each pixel a square, as the original's
        glBindTexture(GL_TEXTURE_2D, id);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as i32);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as i32);
    }
    Some(id)
}

impl ShellGl {
    pub fn new(shell: &Shell) -> ShellGl {
        ShellGl { bitmaps: HashMap::new(), fonts: HashMap::new(), key: shell.tables.transparent() }
    }

    fn bitmap(&mut self, shell: &Shell, name: &str) -> Option<&Texture> {
        if !self.bitmaps.contains_key(name) {
            let tex = shell.assets.bitmap_path(name).and_then(|p| match rsb::read(&p) {
                Ok(r) => upload(r.width, r.height, &r.to_rgba8_keyed(self.key)).map(|id| Texture { id, size: [r.width, r.height] }),
                Err(e) => {
                    eprintln!("shell: {}: {e:#}", p.display());
                    None
                }
            });
            if tex.is_none() {
                eprintln!("shell: no bitmap {name}");
            }
            self.bitmaps.insert(name.to_string(), tex);
        }
        self.bitmaps.get(name).and_then(Option::as_ref)
    }

    fn font(&mut self, shell: &Shell, name: &str) -> Option<(u32, Rc<Font>)> {
        if !self.fonts.contains_key(name) {
            let f = shell.assets.font(name).filter(|f| !f.is_dots()).and_then(|f| {
                let rgba: Vec<u8> = f.coverage.iter().flat_map(|&c| [255, 255, 255, c]).collect();
                let rows = f.coverage.len() / f.cell[0];
                upload(f.cell[0] as u32, rows as u32, &rgba).map(|id| (id, f))
            });
            self.fonts.insert(name.to_string(), f);
        }
        self.fonts.get(name).cloned().flatten()
    }

    /// The frame: bars, then the grid's draws
    pub fn draw(&mut self, shell: &Shell, draws: &[Draw], framebuffer: [i32; 2]) {
        self.draw_in(shell, draws, framebuffer, Fit::of(framebuffer), true);
    }

    /// Over the game's frame (the quick menu) with the grid placed by `fit`: nothing cleared, and
    /// the draws may reach past the grid to the whole display (its backdrop)
    pub fn draw_over(&mut self, shell: &Shell, draws: &[Draw], framebuffer: [i32; 2], fit: Fit) {
        self.draw_in(shell, draws, framebuffer, fit, false);
    }

    fn draw_in(&mut self, shell: &Shell, draws: &[Draw], framebuffer: [i32; 2], fit: Fit, shell_frame: bool) {
        unsafe {
            glViewport(0, 0, framebuffer[0], framebuffer[1]);
            if shell_frame {
                glClearColor(0.0, 0.0, 0.0, 1.0);
                glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
            } else {
                // What the world's drawing may have left on
                glDisable(GL_FOG);
                glDisable(GL_ALPHA_TEST);
            }
            glMatrixMode(GL_PROJECTION);
            glLoadIdentity();
            ortho_2d(0.0, framebuffer[0].max(1) as f32, framebuffer[1].max(1) as f32, 0.0);
            glMatrixMode(GL_MODELVIEW);
            glLoadIdentity();
            glTranslatef(fit.offset[0], fit.offset[1], 0.0);
            glScalef(fit.scale, fit.scale, 1.0);
            glDisable(GL_DEPTH_TEST);
            glDisable(GL_CULL_FACE);
            glPolygonMode(GL_FRONT_AND_BACK, GL_FILL);
            glEnable(GL_BLEND);
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            // Nothing of the shell is drawn outside the grid
            if shell_frame {
                glEnable(GL_SCISSOR_TEST);
                glScissor(fit.offset[0] as i32, (framebuffer[1] as f32 - fit.offset[1] - GRID[1] * fit.scale) as i32, (GRID[0] * fit.scale) as i32, (GRID[1] * fit.scale) as i32);
            }
        }
        for d in draws {
            match d {
                Draw::Bitmap { name, frame, frames, x, y, src, size, alpha } => {
                    let Some(t) = self.bitmap(shell, name) else { continue };
                    let (tw, th) = (t.size[0] as f32, t.size[1] as f32);
                    let fh = th / (*frames).max(1) as f32;
                    let [sx, sy, sw, sh] = src.unwrap_or([0.0, 0.0, tw, fh]);
                    let top = *frame as f32 * fh + sy;
                    let [dw, dh] = size.unwrap_or([sw, sh]);
                    quad(Some(t.id), [*x, *y, dw, dh], [sx / tw, top / th, (sx + sw) / tw, (top + sh) / th], [1.0, 1.0, 1.0, *alpha]);
                }
                Draw::Text { font, gap, text, x, y, colour } => {
                    let Some((id, f)) = self.font(shell, font) else { continue };
                    let c = [colour[0] as f32 / 255.0, colour[1] as f32 / 255.0, colour[2] as f32 / 255.0, 1.0];
                    let [cw, ch] = [f.cell[0] as f32, f.cell[1] as f32];
                    let total = (f.coverage.len() / f.cell[0]) as f32;
                    let mut pen = *x;
                    for (cell, left, width, _) in f.layout(text) {
                        if width > 0 && cell > 0 {
                            quad(Some(id), [pen, *y, width as f32, ch], [left as f32 / cw, cell as f32 * ch / total, (left + width) as f32 / cw, (cell as f32 + 1.0) * ch / total], c);
                        }
                        // Each glyph is as wide as its ink (a space as its cell's line), then the gap
                        pen += width as f32 + gap.unwrap_or(f.kerning) as f32;
                    }
                }
                Draw::Fill { rect, colour } => quad(None, *rect, [0.0; 4], rgb(*colour)),
                Draw::Shade { rect, alpha } => quad(None, *rect, [0.0; 4], [0.0, 0.0, 0.0, *alpha]),
                Draw::Outline { rect, colour } => {
                    let [x, y, w, h] = *rect;
                    for r in [[x, y, w, 1.0], [x, y + h - 1.0, w, 1.0], [x, y, 1.0, h], [x + w - 1.0, y, 1.0, h]] {
                        quad(None, r, [0.0; 4], rgb(*colour));
                    }
                }
            }
        }
        unsafe {
            glDisable(GL_SCISSOR_TEST);
            glDisable(GL_BLEND);
            glDisable(GL_TEXTURE_2D);
            glColor4f(1.0, 1.0, 1.0, 1.0);
        }
    }
}

fn rgb(c: [u8; 3]) -> [f32; 4] {
    [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0]
}

/// A rectangle of the grid, with a part of a texture (left, top, right, bottom) or a colour
fn quad(tex: Option<u32>, r: [f32; 4], uv: [f32; 4], colour: [f32; 4]) {
    let [x, y, w, h] = r;
    let [u0, v0, u1, v1] = uv;
    unsafe {
        match tex {
            Some(id) => {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, id);
            }
            None => glDisable(GL_TEXTURE_2D),
        }
        glColor4f(colour[0], colour[1], colour[2], colour[3]);
        glBegin(GL_QUADS);
        glTexCoord2f(u0, v0);
        glVertex3f(x, y, 0.0);
        glTexCoord2f(u1, v0);
        glVertex3f(x + w, y, 0.0);
        glTexCoord2f(u1, v1);
        glVertex3f(x + w, y + h, 0.0);
        glTexCoord2f(u0, v1);
        glVertex3f(x, y + h, 0.0);
        glEnd();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_takes_a_whole_multiple_where_it_fits() {
        // 1920x1080: twice, 1280x960, in the middle
        assert_eq!(Fit::of([1920, 1080]), Fit { scale: 2.0, offset: [320.0, 60.0] });
        assert_eq!(Fit::of([2560, 1440]).scale, 3.0);
        assert_eq!(Fit::of([640, 480]), Fit { scale: 1.0, offset: [0.0, 0.0] });
        // Smaller than the grid: as large as fits
        assert_eq!(Fit::of([320, 240]).scale, 0.5);
        // Over a game the original's windows are one pixel a unit, centred
        assert_eq!(Fit::one_to_one([1920, 1080]), Fit { scale: 1.0, offset: [640.0, 300.0] });
        assert_eq!(Fit::one_to_one([320, 240]).scale, 0.5);
        let f = Fit::of([1920, 1080]);
        assert_eq!(f.grid_point([320.0, 60.0], [1920, 1080], [1920, 1080]), [0.0, 0.0]);
        assert_eq!(f.grid_point([1280.0, 540.0], [1920, 1080], [1920, 1080]), [480.0, 240.0]);
    }
}
