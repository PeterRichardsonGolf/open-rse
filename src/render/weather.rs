//! Drawing rain and snow (see weather.rs for what falls where). Looks only: nothing here reads or
//! writes the sim.

use std::path::Path;
use rogue_reborn::util::find_file;
use rogue_reborn::{casings, map, mission, sim, weather};
use crate::args::Args;
use crate::camera::{Camera, listener_of};
use crate::opengl::*;
use crate::render::assets::{effect_from_model, sprite};
use crate::render::draw::{FlashDraw, FlashSpot, draw_model_here, file_shade};
use crate::render::world::{WorldDrawn, fog_state};
use crate::scene::Scene;
use crate::session::Session;
use crate::state::Toggles;

/// The pictures weather is drawn with, loaded once the level has weather
pub struct WeatherArt {
    rain: Option<u32>,
    snow: Option<u32>,
    splash: Option<FlashDraw>,
}

impl WeatherArt {
    fn load() -> WeatherArt {
        let splash = map::read_model(&find_file(Path::new("data/model"), "rainsplash", "qob").unwrap_or_else(|| Path::new("data/model/rainsplash.qob").to_path_buf()))
            .ok()
            .and_then(|m| effect_from_model("rainsplash.qob", &m));
        let (rain, snow) = (sprite("TGAraindrop"), sprite("TGAsnowflake"));
        // Both are drawn clamped
        for id in [rain, snow].into_iter().flatten() {
            unsafe {
                glBindTexture(GL_TEXTURE_2D, id);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as i32);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as i32);
            }
        }
        WeatherArt { rain, snow, splash }
    }
}

// What drawing the weather reads
pub struct WeatherPass<'a> {
    pub args: &'a Args,
    pub sim: &'a sim::Sim,
    pub level: &'a dyn rogue_reborn::level::Level,
    pub session: &'a Session,
    pub toggles: &'a Toggles,
    pub drawn: &'a WorldDrawn,
    pub camera: &'a Camera,
    pub view_to_map: Option<casings::Mat4>,
    pub step_dt: f32,
}

/// The weather of the level being played: each weather room of the mission's `RoomFlags`, with the
/// box it falls in (the map's own weather bounds where the room has them, else `weather::Area::of_room`'s
/// box round its floors), landing on what a ray down the mission's direction meets
fn build(pass: &WeatherPass) -> weather::Weather {
    let text = mission::text_of(&pass.session.map_path, pass.args.mission.as_deref(), pass.args.difficulty);
    let wanted = weather::weather_rooms(&mission::room_flags_in(&text));
    let mut rooms: Vec<(usize, u32, u8, weather::Area)> = Vec::new();
    for (number, kind) in wanted {
        let Some(index) = pass.sim.visibility.index_of(number) else { continue };
        let floors = pass.sim.sht.as_ref().and_then(|s| s.rooms.iter().find(|r| r.number() == Some(number)));
        let Some(area) = weather::Area::of_room(&pass.level.rooms().rooms[index], floors) else { continue };
        rooms.push((index, number, kind, area));
    }
    if rooms.is_empty() {
        return weather::Weather::none();
    }
    // The room list's order decides which kind of weather the level has
    rooms.sort_by_key(|r| r.0);
    let started = std::time::Instant::now();
    // The rays meet every room's faces, whichever rooms the player's collision has switched out
    let world = rogue_reborn::collision::CollisionWorld::from_level(pass.level, *pass.sim.world.params());
    let dir = weather::direction_in(&text);
    let list: Vec<(u32, u8, weather::Area)> = rooms.into_iter().map(|(_, n, k, a)| (n, k, a)).collect();
    let w = weather::Weather::new(&list, dir, &|room, o, d, max| weather::landing(&pass.sim.visibility, &world, room, o, d, max));
    println!("weather: {} rooms, {} columns, {} in {:.0} ms", list.len(), w.columns().len(), if w.rain { "rain" } else { "snow" }, started.elapsed().as_secs_f32() * 1000.0);
    w
}

/// Lets the weather fall and draws it: the drops or flakes and splashes of the rooms drawn this
/// frame. It is the original's SHOW WEATHER FX; off, nothing is drawn or kept.
pub fn draw_weather(pass: WeatherPass, scene: &mut Scene) {
    if !pass.toggles.show_weatherfx {
        return;
    }
    if !scene.weather.built {
        scene.weather = build(&pass);
    }
    if scene.weather.is_empty() {
        return;
    }
    // The view that is drawn (a watched man's, a third person's, a fixed one), else the player's
    let eye = pass.view_to_map.as_ref().map_or_else(|| listener_of(pass.camera).pos, |m| casings::apply(m, [0.0; 3]));
    let forward = pass.view_to_map.as_ref().map_or_else(|| listener_of(pass.camera).forward, |m| casings::apply_dir(m, [0.0, 0.0, -1.0]));
    scene.weather.update(pass.step_dt, eye, forward, pass.toggles.detail_level);
    if !pass.toggles.textured {
        return;
    }
    let art = scene.weather_art.get_or_insert_with(WeatherArt::load);
    let w = &scene.weather;
    let shows = |room: u32| pass.drawn.visible_rooms.is_empty() || pass.drawn.visible_rooms.contains(&room);
    unsafe {
        set_clip_planes(&[]);
        glEnable(GL_TEXTURE_2D);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glDisable(GL_CULL_FACE);
        // Tested against the level (less or equal), never written; no fog
        glEnable(GL_DEPTH_TEST);
        glDepthFunc(GL_LEQUAL);
        glDepthMask(0);
        glDisable(GL_FOG);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
    crate::render::dark::pass(if w.rain { "rain_drops" } else { "snow_flakes" });
    if w.rain {
        if let Some(tex) = art.rain {
            let dir = w.dir;
            unsafe {
                glBindTexture(GL_TEXTURE_2D, tex);
                glBegin(GL_TRIANGLES);
                for p in w.pieces().filter(|p| shows(p.room)) {
                    let at = p.at;
                    // A triangle: two corners across the base, the tip up the way it fell from
                    glTexCoord2f(0.0, 0.95);
                    glVertex3f(at[0], at[1], at[2] - weather::RAIN_HALF_BASE);
                    glTexCoord2f(1.0, 0.95);
                    glVertex3f(at[0], at[1], at[2] + weather::RAIN_HALF_BASE);
                    glTexCoord2f(0.5, 0.0);
                    glVertex3f(at[0] - dir[0] * weather::RAIN_STREAK, at[1] - dir[1] * weather::RAIN_STREAK, at[2] - dir[2] * weather::RAIN_STREAK);
                }
                glEnd();
            }
        }
        // A splash is its model in the model's own colours, with no light on it
        if let Some(model) = art.splash.as_ref() {
            crate::render::dark::pass("rain_splashes");
            let shade = file_shade(pass.session.lighting.as_ref(), pass.toggles.night);
            // Fogged with the room it lands in, unlike the drops
            for s in w.splashes().filter(|s| shows(s.room)) {
                let drawn = pass.drawn;
                fog_state(drawn.fog.filter(|_| drawn.eye_fogged || drawn.fog_rooms.contains(&s.room)));
                let spot = FlashSpot { matrix: [0.0; 16], muzzle: s.at, scale: s.scale };
                draw_model_here(model, &spot, &shade);
            }
            fog_state(None);
        }
    } else if let (Some(tex), Some(to_map)) = (art.snow, pass.view_to_map.as_ref()) {
        // Flakes face the view
        let right = casings::apply_dir(to_map, [1.0, 0.0, 0.0]);
        let up = casings::apply_dir(to_map, [0.0, 1.0, 0.0]);
        let h = weather::SNOW_HALF_SIZE;
        unsafe {
            glBindTexture(GL_TEXTURE_2D, tex);
            glBegin(GL_QUADS);
            for p in w.pieces().filter(|p| shows(p.room)) {
                let corner = |sx: f32, sy: f32| [0, 1, 2].map(|k| p.at[k] + (right[k] * sx + up[k] * sy) * h);
                for (sx, sy, u, v) in [(-1.0, -1.0, 0.0, 1.0), (1.0, -1.0, 1.0, 1.0), (1.0, 1.0, 1.0, 0.0), (-1.0, 1.0, 0.0, 0.0)] {
                    let c = corner(sx, sy);
                    glTexCoord2f(u, v);
                    glVertex3f(c[0], c[1], c[2]);
                }
            }
            glEnd();
        }
    }
    unsafe {
        glDepthMask(1);
        glDisable(GL_BLEND);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
}

/// The loops the rain rooms play, one for each of the three rain sounds that a room of that type has,
/// by room name, at the original's volume. Snow has none.
pub fn rain_loops(args: &Args, session: &Session, sim: &sim::Sim, level: &dyn rogue_reborn::level::Level) -> Vec<rogue_reborn::ambience::Loop> {
    let text = mission::text_of(&session.map_path, args.mission.as_deref(), args.difficulty);
    let mut loops: Vec<rogue_reborn::ambience::Loop> = Vec::new();
    for (number, kind) in weather::weather_rooms(&mission::room_flags_in(&text)) {
        let (Some(file), Some(index)) = (weather::rain_loop(kind), sim.visibility.index_of(number)) else { continue };
        let name = level.rooms().rooms[index].section_name.clone();
        match loops.iter_mut().find(|l| l.file == file) {
            Some(l) => l.rooms.push((name, weather::RAIN_LOOP_VOLUME)),
            None => loops.push(rogue_reborn::ambience::Loop { file: file.to_string(), rooms: vec![(name, weather::RAIN_LOOP_VOLUME)] }),
        }
    }
    loops
}
