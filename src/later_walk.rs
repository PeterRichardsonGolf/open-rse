//! Walking a later game's level as a game (`--later-walk`): the level and where its mission starts people, read from the
//! later game's install, and what is drawn of it that the game played has no file for: its pictures, sky and fog. The
//! rules for people, their kits and the HUD stay those of the game being played.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use anyhow::{Context, Result, bail, ensure};
use rogue_reborn::level::{Level, LevelSource};
use rogue_reborn::mission::{Renderer, Zone};
use rogue_reborn::rse::env::{self, Env};
use rogue_reborn::rse::level::{LaterLevel, mission_file_of, mission_start};
use rogue_reborn::rse::map4;
use rogue_reborn::rsb;

use crate::args::Args;
use crate::opengl::*;
use crate::render::sky::SkyDraw;
use crate::later_view as view;

pub struct Walk {
    pub level: Rc<LaterLevel>,
    /// The mission's insertion zone; none when a recording is played, which says where it began
    pub start: Option<Zone>,
    pub install: PathBuf,
    pub map_path: PathBuf,
    /// The mission file the zone was read from, under the install where it lies there; empty when none was read
    pub mission: PathBuf,
    env: Option<Env>,
}

/// Sets the coordinates of the second texture unit for the next corner
pub type SecondUv = unsafe extern "system" fn(u32, f32, f32);

/// The second texture unit set up to multiply, and the call that gives it its coordinates; none where the driver has
/// no second unit
pub fn second_layer(window: &mut glfw::Window) -> Option<SecondUv> {
    if let Err(e) = view::darkmap_unit(window) {
        eprintln!("{e:#}");
        return None;
    }
    let address = window.get_proc_address("glMultiTexCoord2f");
    // GLFW returns the compatibility entry point with its OpenGL calling convention
    (!address.is_null()).then(|| unsafe { std::mem::transmute::<_, SecondUv>(address) })
}

pub fn set_second_uv(set: SecondUv, u: f32, v: f32) {
    unsafe { set(gl::TEXTURE1, u, v) }
}

/// Puts `texture` on the second unit, or takes the unit out of use
pub fn bind_second(texture: Option<u32>) {
    unsafe {
        gl::ActiveTexture(gl::TEXTURE1);
        match texture {
            Some(id) => {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, id);
            }
            None => glDisable(GL_TEXTURE_2D),
        }
        gl::ActiveTexture(gl::TEXTURE0);
    }
}

fn upload(dirs: &[PathBuf], name: &str) -> Option<u32> {
    let t = rsb::read(&view::find_texture(dirs, name)?).ok()?;
    upload_world_rgba_to_gl(t.width, t.height, &t.to_rgba8())
}

impl Walk {
    /// The level `--later-map` names in the install `--later-game` names, refused where it cannot be walked yet. A
    /// recording (`recorded`) names its game and its map under the install; else `--later-mission` gives the start.
    pub fn load(args: &Args, recorded: Option<&LevelSource>) -> Result<Walk> {
        let install = args.later_game.clone().context("this needs the later game's folder: --later-game <folder>")?;
        let install = std::path::absolute(&install).unwrap_or(install);
        ensure!(install.is_dir(), "no folder {}", install.display());
        let map = args.later_map.clone().context("--later-walk needs --later-map <file>")?;
        // A recording names a file under the install, and it must lie there with its links and `..` followed
        let map_path = if recorded.is_some() || install.join(&map).is_file() { install.join(&map) } else { std::path::absolute(&map).unwrap_or(map) };
        if recorded.is_some() {
            let real = |p: &std::path::Path| p.canonicalize().with_context(|| format!("no file {}", p.display()));
            ensure!(real(&map_path)?.starts_with(real(&install)?), "{} is not in {}", map_path.display(), install.display());
        }
        let relative = map_path.strip_prefix(&install).with_context(|| format!("{} is not in {}", map_path.display(), install.display()))?;
        let level = LaterLevel::open(&install, relative)?;
        if let Some(source) = recorded {
            let game = &level.source().game;
            ensure!(*game == source.game, "the recording was made on a level of {}, and {} is {game}", source.game, install.display());
        }
        // A recording of a hunt names its mission too, which must lie in the install as its map does
        let (start, mission) = match (recorded, &args.later_mission) {
            (_, Some(file)) => {
                let file = if file.is_file() && recorded.is_none() { std::path::absolute(file).unwrap_or_else(|_| file.clone()) } else { install.join(file) };
                // A hunt's recording must play back, so its mission lies in the install as a replay asks
                let (open, name) = mission_file_of(&install, &file, recorded.is_some() || args.later_hunt)?;
                let text = std::fs::read(&open).with_context(|| format!("reading {}", file.display()))?;
                let zone = mission_start(&String::from_utf8_lossy(&text)).context("this mission has no insertion zone")?.zone;
                (Some(zone), name)
            }
            (Some(_), None) => (None, PathBuf::new()),
            (None, None) => bail!("--later-walk needs --later-mission <file>"),
        };
        let env = env::find(&map_path).and_then(|p| std::fs::read(p).ok()).map(|b| env::parse(&String::from_utf8_lossy(&b)));
        println!("walking {} of {}", relative.display(), level.source().game);
        Ok(Walk { level: Rc::new(level), start, install, map_path, mission, env })
    }

    fn texture_dirs(&self) -> Vec<PathBuf> {
        view::texture_dirs(&self.install, &self.map_path)
    }

    /// Every picture of the level into the game's texture cache, by material name; a missing one as none
    pub fn load_textures(&self, cache: &mut HashMap<String, Option<u32>>) {
        let dirs = self.texture_dirs();
        for m in &self.level.drawn().materials.materials {
            let id = upload(&dirs, &m.filename);
            if id.is_none() && !m.filename.is_empty() {
                eprintln!("no texture {}", m.filename);
            }
            cache.insert(m.filename.clone(), id);
        }
    }

    /// The files of the sounds the level's doors make, by the names they ask for
    pub fn sound_files(&self) -> Vec<(String, PathBuf)> {
        let dirs = env::sound_dirs(&self.install, &self.map_path);
        let doors = self.level.doors();
        let mut names: Vec<&str> = doors.iter()
            .flat_map(|d| [d.open_sound.as_str(), d.close_sound.as_str(), d.leaf.track.as_ref().map_or("", |t| t.rest_sound.as_str())])
            .filter(|n| !n.is_empty())
            .collect();
        names.sort_unstable();
        names.dedup();
        names.into_iter().filter_map(|n| env::find_file(&dirs, n).map(|p| (n.to_string(), p))).collect()
    }

    /// The environment's far plane, in the engine's units
    pub fn far_plane(&self) -> f32 {
        view::far_plane(self.env.as_ref()) * map4::METRE
    }

    /// The environment's fog, whose colour the frame is also cleared to
    pub fn renderer(&self) -> Renderer {
        let fog = self.env.as_ref().map(Env::fog_or_default);
        let colour = view::fog_colour(fog.as_ref());
        Renderer { fog: fog.map(|f| (colour, f.near * map4::METRE, f.far * map4::METRE)), background: colour }
    }

    /// The level's rooms, all of which its fog is drawn in
    pub fn rooms(&self) -> Vec<u32> {
        self.level.rooms().rooms.iter().filter_map(|r| r.section_name.parse().ok()).collect()
    }

    /// The environment's sky model, if it names one that reads
    pub fn sky(&self) -> Option<SkyDraw> {
        let name = self.env.as_ref()?.skybox.as_deref()?;
        let path = env::find_file(&env::model_dirs(&self.install, &self.map_path), name)?;
        let model = map4::read_pob(&path).map_err(|e| eprintln!("sky {name}: {e:#}")).ok()?;
        let dirs = self.texture_dirs();
        let mut parts = Vec::new();
        for object in &model.objects {
            for part in &object.parts {
                let Some(picture) = part.texture.and_then(|t| model.textures.get(t as usize)) else { continue };
                let Some(texture) = upload(&dirs, &view::sky_picture(picture)) else { continue };
                // Each panel shows one whole picture: a sample at its border must not read the opposite edge
                unsafe {
                    glBindTexture(GL_TEXTURE_2D, texture);
                    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as i32);
                    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as i32);
                }
                let (mut verts, mut uvs) = (Vec::new(), Vec::new());
                for (face, points) in part.faces.iter().zip(&part.texture_faces) {
                    for (&v, &t) in face.iter().zip(points) {
                        let (Some(&v), Some(&uv)) = (object.vertices.get(v as usize), part.uvs.get(t as usize)) else { continue };
                        verts.push(map4::place(v));
                        uvs.push(uv);
                    }
                }
                parts.push((verts, uvs, texture));
            }
        }
        Some(SkyDraw::of(parts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recordings_map_outside_the_install_by_links_or_dots_is_refused() {
        let root = std::env::temp_dir().join(format!("rr-later-walk-{}", std::process::id()));
        let (install, outside) = (root.join("install"), root.join("outside"));
        std::fs::create_dir_all(install.join("Map")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("a.map"), b"x").unwrap();
        std::os::unix::fs::symlink(&outside, install.join("Map/link")).unwrap();
        std::os::unix::fs::symlink(outside.join("a.map"), install.join("Map/b.map")).unwrap();
        for map in ["../outside/a.map", "Map/link/a.map", "Map/b.map"] {
            let args = Args { later_game: Some(install.clone()), later_map: Some(map.into()), ..Args::default() };
            let recorded = LevelSource { game: "Ghost Recon".into(), mods: Vec::new(), map: map.into() };
            let Err(why) = Walk::load(&args, Some(&recorded)) else { panic!("{map} was walked") };
            assert!(why.to_string().contains("is not in"), "{map}: {why:#}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
