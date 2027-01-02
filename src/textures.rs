//! Finding texture files in the game data and loading them.

use std::path::{Path, PathBuf};
use std::collections::HashMap;
use rogue_reborn::{cxp, map, rsb, texture_options, tga};
pub use rogue_reborn::texpath::{is_tga, resolve_texture_in, resolve_texture_over, resolve_texture_path, level_texels, frame_name, properties};
use crate::opengl::*;

// Load the texture for a material name such as "art_h_torso.bmp" from a
// character directory (`characters::texture_file` says which file that is)
pub fn load_character_texture(dir: &Path, material: &str) -> Option<u32> {
    let began = std::time::Instant::now();
    let loaded = read_character_texture(dir, material);
    rogue_reborn::hitch::note(rogue_reborn::hitch::Phase::Loads, began.elapsed());
    loaded
}

fn read_character_texture(dir: &Path, material: &str) -> Option<u32> {
    let path = rogue_reborn::sim::characters::texture_file(dir, material)?;
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tga")) {
        let t = tga::read(&path).ok()?;
        upload_textured(material, t.width, t.height, &t.rgba, |_| None)
    } else {
        let t = rsb::read(&path).ok()?;
        upload_textured(material, t.width, t.height, &t.to_rgba8(), |_| None)
    }
}

// The texture of a material, with the smaller levels its properties ask for and halved under MIP SKIP
fn upload_textured(material: &str, width: u32, height: u32, rgba: &[u8], named: impl Fn(&str) -> Option<(u32, u32, Vec<u8>)>) -> Option<u32> {
    let props = properties();
    let p = props.of_material(material);
    let levels = texture_options::levels_of((width, height), rgba, p, texture_options::mip_skip(), named);
    upload_world_levels_to_gl(&levels, p.is_some_and(|p| p.mipmap.is_some()))
}

pub fn ensure_texture(
    materials: &map::Materials,
    mat_index: usize,
    map_num: &str,
    cache: &mut HashMap<String, Option<u32>>,
) -> Option<u32> {
    if mat_index >= materials.materials.len() {
        return None;
    }
    let material = &materials.materials[mat_index].filename;
    let props = properties();
    let filename = animation_frame(&props, material);
    if let Some(id) = cache.get(filename) {
        return *id;
    }

    // A texture that is missing or unreadable is remembered too: looking for it lists two
    // directories, and doing that for every face group every frame took 30 ms on rm12
    let began = std::time::Instant::now();
    let key = rogue_reborn::texpath::color_key_of(filename);
    let texels = |name: &str| {
        let t = rsb::read(&rogue_reborn::texpath::drawn_texture_path(map_num, name)?).ok()?;
        Some((t.width, t.height, level_texels(&t, key)))
    };
    let tex_id = texels(filename).and_then(|(w, h, px)| upload_textured(filename, w, h, &px, texels));
    rogue_reborn::hitch::note(rogue_reborn::hitch::Phase::Loads, began.elapsed());
    cache.insert(filename.to_string(), tex_id);
    tex_id
}

// The clock the animated textures run on: the game's own time in seconds, set once a frame
// (so a scene paused, or run to a set time, shows the same picture)
static ANIMATION_CLOCK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Set the time the animated textures (fire, water, a rotor) show their frames at
pub fn set_animation_clock(seconds: f32) {
    ANIMATION_CLOCK.store(seconds.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

// The clock the scrolling textures run on: real seconds the game has run, as f64 bits. As in the
// original it advances by the wall-clock time between frames, not the game's clock, and it
// stands still while the game is paused, as everything does under the pause menu.
static SCROLL_CLOCK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Set the real time (seconds) the scrolling textures (water, clouds) are at
pub fn set_scroll_clock(seconds: f64) {
    SCROLL_CLOCK.store(seconds.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// Advance the scrolling clock by one frame's real time, unless the game is paused
pub fn tick_scroll_clock(frame_seconds: f64, paused: bool) {
    if !paused {
        let now = f64::from_bits(SCROLL_CLOCK.load(std::sync::atomic::Ordering::Relaxed));
        set_scroll_clock(now + frame_seconds.max(0.0));
    }
}

/// How far a texture that moves by `rates` (repeats per second along u and v) has moved after
/// `seconds`, kept in [0, 1): with repeat addressing it draws the same as the whole distance,
/// and a long game does not lose float precision.
pub fn scroll_offset(rates: [f32; 2], seconds: f64) -> [f32; 2] {
    rates.map(|r| (f64::from(r) * seconds).rem_euclid(1.0) as f32)
}

/// How fast a material's texture scrolls, if it does. Asked for everything drawn, so each answer is kept until the game's
/// files change
fn scroll_rates_of(material: &str) -> Option<[f32; 2]> {
    type Kept = (u64, HashMap<String, Option<[f32; 2]>>);
    thread_local!(static KEPT: std::cell::RefCell<Kept> = Default::default());
    KEPT.with_borrow_mut(|(at, kept)| {
        let now = rogue_reborn::gamedata::changes();
        if *at != now {
            (*at, *kept) = (now, HashMap::new());
        }
        if let Some(rates) = kept.get(material) {
            return *rates;
        }
        let rates = properties().of_material(material).and_then(|p| p.scroll_rates());
        kept.insert(material.to_string(), rates);
        rates
    })
}

/// Moves the texture of the material drawn next, if it scrolls. Returns whether it did: when it
/// did, `end_scroll` puts the texture back after the draw.
pub fn begin_scroll(material: &str) -> bool {
    let Some(rates) = scroll_rates_of(material) else { return false };
    let time = f64::from_bits(SCROLL_CLOCK.load(std::sync::atomic::Ordering::Relaxed));
    let [u, v] = scroll_offset(rates, time);
    unsafe {
        glMatrixMode(GL_TEXTURE);
        glLoadIdentity();
        glTranslatef(u, v, 0.0);
        glMatrixMode(GL_MODELVIEW);
    }
    true
}

/// Puts the texture matrix back after a draw `begin_scroll` moved
pub fn end_scroll(moved: bool) {
    if moved {
        unsafe {
            glMatrixMode(GL_TEXTURE);
            glLoadIdentity();
            glMatrixMode(GL_MODELVIEW);
        }
    }
}

// The texture a material shows now: its own name, or the name of the frame its `animated`
// entry has up at the clock's time
fn animation_frame<'a>(props: &'a cxp::TextureProperties, material: &'a str) -> &'a str {
    let time = f32::from_bits(ANIMATION_CLOCK.load(std::sync::atomic::Ordering::Relaxed));
    frame_name(props, material, time)
}

/// Whether a material's texture is blended by its alpha (`alphablend` in the texture properties)
pub fn alpha_blended(material: &str) -> bool {
    properties().of_material(material).is_some_and(|p| p.alpha_blend)
}

// Whether a .tga material's texture has mostly in-between alpha (a shadow, a glow), as
// opposed to pixels that are nearly all solid or clear (a wheel's face). Soft sprites are
// blended; the others are cut out, since a blended sprite does not write depth.
pub fn has_soft_alpha(map_num: &str, material_filename: &str) -> bool {
    let Some(tex) = rogue_reborn::texpath::drawn_texture_path(map_num, material_filename).and_then(|p| rsb::read(&p).ok()) else { return false };
    let seen: Vec<u8> = tex.to_rgba8().into_iter().skip(3).step_by(4).filter(|&a| a > 15).collect();
    seen.iter().filter(|&&a| a < 240).count() * 2 > seen.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_animated_material_shows_the_frame_of_the_time() {
        let props = cxp::TextureProperties::parse("Material fire_1.tga\n\tanimated\n\t0\n\t0.1\n\t2\n\tfire_2.tga\n\tfire_3.tga\nend\nMaterial wall.bmp end\n");
        let at = |m: &'static str, t: f32| frame_name(&props, m, t);
        assert_eq!([at("FIRE_1.tga", 0.0), at("FIRE_1.tga", 0.15), at("FIRE_1.tga", 0.25), at("FIRE_1.tga", 0.35)], ["FIRE_1.tga", "fire_2.tga", "fire_3.tga", "FIRE_1.tga"]);
        assert_eq!(at("wall.bmp", 9.0), "wall.bmp");
        assert_eq!(at("unlisted.bmp", 9.0), "unlisted.bmp");
    }

    #[test]
    fn a_scrolling_texture_has_moved_its_rates_times_the_time_modulo_one() {
        // u first, then v
        let at = |t: f64| scroll_offset([0.2, -0.002], t);
        assert_eq!(at(0.0), [0.0, 0.0]);
        let [u, v] = at(2.0);
        assert!((u - 0.4).abs() < 1e-6 && (v - 0.996).abs() < 1e-6, "{u} {v}");
        // Whole repeats draw the same as none, and a long game stays in range
        let [u, v] = at(5.0 + 3600.0 * 24.0);
        assert!((0.0..1.0).contains(&u) && (0.0..1.0).contains(&v));
        assert!((f64::from(u) - (f64::from(0.2f32) * (5.0 + 86400.0)).rem_euclid(1.0)).abs() < 1e-6);
        assert_eq!(scroll_offset([0.0, 1.0], 7.0), [0.0, 0.0]);
    }

    // CL14's river: water_mud00.bmp moves 0.2 repeats a second along u, and the level has it
    #[test]
    fn cl14s_river_scrolls_along_u() {
        let Ok(props) = cxp::TextureProperties::read(Path::new(cxp::PATH)) else { return };
        assert_eq!(props.get("water_mud00.bmp").and_then(|p| p.scroll_rates()), Some([0.2, 0.0]));
        let Ok(level) = map::read(Path::new("data/map/cl14/cl14.map")) else { return };
        assert!(level.materials.materials.iter().any(|m| m.filename.eq_ignore_ascii_case("water_mud00.bmp")));
    }

    // Animated materials used by installed maps need every frame. The properties file also
    // describes materials that no installed map uses.
    #[test]
    fn every_animation_used_by_a_map_has_its_textures() {
        let Ok(props) = cxp::TextureProperties::read(Path::new(cxp::PATH)) else { return };
        let root = Path::new("data");
        let maps = map_folders(&root.join("map"));
        let (mut entries, mut files, mut missing) = (0, 0, Vec::new());
        for (name, a) in props.animated() {
            entries += 1;
            for frame in std::iter::once(&name.to_string()).chain(a.frames.iter()) {
                files += 1;
                let found = resolve_texture_in(root, "", frame).is_some() || maps.iter().any(|m| resolve_texture_in(root, m, frame).is_some());
                if !found {
                    missing.push((name, frame.to_string()));
                }
            }
        }
        eprintln!("animated entries {entries}, texture names {files}, missing {}: {missing:?}", missing.len());
        assert!(entries > 0);
        if !missing.is_empty() {
            let used: std::collections::HashSet<_> = rogue_reborn::levels::list_levels().into_iter()
                .filter_map(|(_, _, path)| map::read(&path).ok())
                .flat_map(|level| level.materials.materials)
                .map(|material| material.filename.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase())
                .collect();
            missing.retain(|(name, _)| used.contains(*name));
        }
        assert!(missing.is_empty(), "{missing:?}");
    }

    fn map_folders(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir).map(|d| d.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
    }

    // rm12's catwalk railing is a .bmp material whose only texture is "TGArail_metal_opera_01.rsb"
    #[test]
    fn a_bmp_material_falls_back_to_its_tga_texture() {
        if !Path::new("data/map/rm12").exists() {
            return;
        }
        let path = resolve_texture_path("rm12", "rail_metal_opera_01.bmp").expect("the railing's texture");
        assert!(path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("TGArail_metal_opera_01.rsb")), "{path:?}");
    }

    // A level's textures are looked for in its own folder and then texture/, never in another
    // level's: the original adds only the level being loaded to its texture search and takes it
    // out again between missions. CL14 names three textures that only other levels' folders
    // hold (03_metal_grey_01 in cl07, CL15, ...; the red bulbs in cl07, cl04, Cl03, CL15), so
    // they are not found there, in the original as here; a texture both have is CL14's own.
    #[test]
    fn a_level_does_not_take_textures_from_other_levels_folders() {
        // The folders' names, in whatever case the data has them
        let folders = map_folders(Path::new("data/map"));
        let folder = |level: &str| folders.iter().find(|f| f.eq_ignore_ascii_case(level)).cloned();
        let (Some(cl14), Some(cl15)) = (folder("CL14"), folder("CL15")) else {
            eprintln!("skipping: no CL14 or CL15");
            return;
        };
        for name in ["03_metal_grey_01.bmp", "10_bulb_lite_red_01.bmp", "10_bulb_lite_red_02.bmp"] {
            assert_eq!(resolve_texture_path(&cl14, name), None, "{name}");
        }
        assert!(resolve_texture_path(&cl15, "03_metal_grey_01.bmp").is_some_and(|p| p.to_string_lossy().to_lowercase().contains("map/cl15/")));
        let own = resolve_texture_path(&cl14, "black.bmp").expect("CL14's own black.bmp");
        assert!(own.to_string_lossy().to_lowercase().contains("map/cl14/"), "{own:?}");
    }

    // A .tga material is loaded from "TGA<name>.rsb" alone, as the game loads it. cl11 has opaque
    // "<name>.rsb" twins of its trees, plants and balusters too: drawn
    // from those, the cut-out parts were black.
    #[test]
    fn a_tga_material_is_read_from_its_tga_file_only() {
        let root = std::env::temp_dir().join(format!("rr-texture-tga-{}", std::process::id()));
        let map = root.join("map").join("cl11");
        std::fs::create_dir_all(&map).unwrap();
        std::fs::create_dir_all(root.join("texture")).unwrap();
        std::fs::write(map.join("11_tree_small.rsb"), b"").unwrap();
        std::fs::write(map.join("TGA11_tree_small.rsb"), b"").unwrap();
        std::fs::write(root.join("texture").join("poster_01.rsb"), b"").unwrap();
        assert_eq!(resolve_texture_in(&root, "cl11", "11_tree_small.tga"), Some(map.join("TGA11_tree_small.rsb")));
        // A .tga material with only a plain file has no texture
        assert_eq!(resolve_texture_in(&root, "cl11", "poster_01.tga"), None);
        // A .bmp material still reads the plain file
        assert_eq!(resolve_texture_in(&root, "cl11", "11_tree_small.bmp"), Some(map.join("11_tree_small.rsb")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    // A layer over the data with a texture folder of its own (a reticle set, a mod) adds its
    // files: the data's texture folder is still searched under it. Black Ops's own reticle set
    // has one, and with it chosen the charges and the mission objects were drawn untextured.
    #[test]
    fn a_layer_with_its_own_texture_folder_does_not_hide_the_datas() {
        let root = std::env::temp_dir().join(format!("rr-texture-layers-{}", std::process::id()));
        let (set, data) = (root.join("set"), root.join("data"));
        for dir in [set.join("texture"), set.join("kit"), data.join("texture"), data.join("map").join("rm05")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(set.join("texture").join("reticuleCenter.rsb"), b"").unwrap();
        std::fs::write(set.join("kit").join("reticules.txt"), b"").unwrap();
        std::fs::write(data.join("texture").join("ReticuleCenter.rsb"), b"").unwrap();
        std::fs::write(data.join("texture").join("hbjamtop.rsb"), b"").unwrap();
        std::fs::write(data.join("map").join("rm05").join("05_grass_rocks_r1.rsb"), b"").unwrap();
        let layers = [set.clone(), data.clone()];
        let find = |material: &str| resolve_texture_over(Some(&layers), Path::new("data"), "rm05", material);
        assert_eq!(find("hbjamtop.bmp"), Some(data.join("texture").join("hbjamtop.rsb")), "the data's texture under the set");
        assert_eq!(find("reticuleCenter.bmp"), Some(set.join("texture").join("reticuleCenter.rsb")), "the set's own file wins");
        assert_eq!(find("05_grass_rocks_r1.bmp"), Some(data.join("map").join("rm05").join("05_grass_rocks_r1.rsb")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    // cl11's tree, potted plant and balusters: their textures have clear texels to cut out
    #[test]
    fn cl11_cut_out_textures_have_clear_texels() {
        if !Path::new("data/map/cl11").exists() {
            return;
        }
        for material in ["11_tree_small.tga", "11_plant_ficas_1.tga", "11_rail_turned1.tga"] {
            let path = resolve_texture_path("cl11", material).expect(material);
            let tex = rsb::read(&path).expect(material);
            let clear = tex.to_rgba8().into_iter().skip(3).step_by(4).filter(|&a| a < 128).count();
            assert!(clear > 0, "{material}: {path:?} has no clear texels");
        }
    }

    // A palette picture's fourth bytes are flags, not alpha: on a level's face every colour is
    // solid but for the material's key
    #[test]
    fn a_palette_texture_on_a_level_face_is_solid_but_for_its_key() {
        let colour = |r, g, b, a| rsb::PaletteColor { b, g, r, a };
        let tex = rsb::Rsb {
            version: 0, width: 4, height: 1, palette: Some(1),
            palette_colors: Some(vec![colour(160, 144, 112, 0), colour(10, 20, 30, 191), colour(255, 0, 255, 0), colour(1, 2, 3, 255)]),
            pixels: (0u8..4).map(rsb::Pixel::PaletteColorIndex).collect(),
            ..rsb::Rsb::default()
        };
        let alpha = |texels: Vec<u8>| texels.into_iter().skip(3).step_by(4).collect::<Vec<u8>>();
        assert_eq!(alpha(level_texels(&tex, None)), [255, 255, 255, 255]);
        assert_eq!(alpha(level_texels(&tex, Some([255, 0, 255]))), [255, 255, 0, 255]);
        let texels = level_texels(&tex, None);
        assert_eq!(&texels[..3], &[160, 144, 112], "the colours are kept");
    }

    /// The material and object of the nearest face of `level` along `dir` from `eye` (map space)
    fn face_in_view(level: &map::Map, eye: [f32; 3], dir: [f32; 3]) -> Option<(String, String)> {
        let mut best: Option<(f32, String, String)> = None;
        for o in &level.geometries.objects {
            for d in &o.object_datas {
                for &(i0, i1, i2) in &d.faces.face_indices {
                    let v = |i: u16| o.vertices.get(i as usize).map(|p| [p.x, p.y, p.z]);
                    let (Some(a), Some(b), Some(c)) = (v(i0), v(i1), v(i2)) else { continue };
                    let Some(t) = rogue_reborn::combat::ray_triangle(eye, dir, a, b, c) else { continue };
                    if best.as_ref().is_none_or(|(n, _, _)| t < *n) {
                        let material = level.materials.materials.get(d.material as usize).map(|m| m.filename.clone()).unwrap_or_default();
                        best = Some((t, material, o.name.clone()));
                    }
                }
            }
        }
        best.map(|(_, m, o)| (m, o))
    }

    /// The share of a material's texels that are drawn solid on a level's face (none when its
    /// texture is not found)
    fn solid_share(map_num: &str, material: &str) -> Option<f32> {
        let tex = resolve_texture_path(map_num, material).and_then(|p| rsb::read(&p).ok())?;
        let key = rogue_reborn::texpath::color_key_of(material);
        let alpha: Vec<u8> = level_texels(&tex, key).into_iter().skip(3).step_by(4).collect();
        Some(alpha.iter().filter(|&&a| a > 128).count() as f32 / alpha.len().max(1) as f32)
    }

    // Marks on BT09 (2026-12-28), on the stairs' top landing: a strip of sky between the stairs' wall and the hallway's
    // pillar, where a wood panel stands whose picture the map's data lacks
    #[test]
    fn a_picture_a_map_lacks_is_drawn_from_another_map_that_has_it() {
        use rogue_reborn::texpath::drawn_texture_path;
        if resolve_texture_path("rm11", "wallpanel_ornate_2wood.bmp").is_none() || !Path::new("data/map/BT09").exists() {
            eprintln!("skipping: no RM11 or BT09");
            return;
        }
        assert_eq!(resolve_texture_path("BT09", "wallpanel_ornate_2wood.bmp"), None);
        let lent = drawn_texture_path("BT09", "wallpanel_ornate_2wood.bmp").expect("the panel's picture");
        assert!(lent.file_name().is_some_and(|n| n.eq_ignore_ascii_case("wallpanel_ornate_2wood.rsb")), "{lent:?}");
        assert_eq!(drawn_texture_path("BT09", "11_irongate.bmp"), resolve_texture_path("BT09", "11_irongate.bmp"), "its own first");
        assert_eq!(drawn_texture_path("BT09", "NULL"), None);
    }

    // A mark on BT09 (2026-12-28), at the stairs' railing: the map names the picture 11_irongate.bmp and the texture
    // properties list it as 11_irongate.tga, so the black between the bars was drawn solid. Bullets went through already.
    #[test]
    fn bt09s_railing_is_clear_between_its_bars() {
        let Some(share) = solid_share("BT09", "11_irongate.bmp") else { return };
        assert!(share < 0.5, "{share} of it is solid");
    }

    // Marks on CL08 (2026-12-11), outside the terminal and the hangar: the face in the
    // middle of the view is the outside wall of the terminal, the outdoors' own (room 1), and it is
    // drawn solid. Its texture is a palette picture whose fourth bytes are 0, and taken as alpha it
    // was wholly clear: the offices showed through as boxes, the hangar's inside and floor too.
    #[test]
    fn cl08_the_terminals_outside_wall_at_the_owners_marks_is_drawn_solid() {
        let Ok(level) = map::read(Path::new("data/map/CL08/CL08.map")) else { return };
        let marks = [
            ([47274.3, 32932.0, 41048.2], [0.311, 0.033, -0.950]),
            ([45198.0, 32877.0, 43211.4], [0.685, 0.019, -0.728]),
            ([44212.7, 32932.0, 39553.2], [-0.340, -0.036, 0.940]),
        ];
        for (eye, dir) in marks {
            let (material, object) = face_in_view(&level, eye, dir).expect("a face in view");
            assert_eq!((material.as_str(), object.as_str()), ("air_houseoutside.bmp", "1"), "at {eye:?}");
            assert_eq!(solid_share("CL08", &material), Some(1.0), "{material} at {eye:?}");
        }
        // The hangars' walls and the doors are palette pictures too
        for material in ["air_hanger_inside.bmp", "air_white_metal_wall.bmp", "wood_door.bmp", "air_brick_foundation.bmp", "air_wood_fence.bmp"] {
            assert_eq!(solid_share("CL08", material), Some(1.0), "{material}");
        }
    }

    // No level's face with a palette texture is drawn wholly clear: such a face hid while it still
    // stopped the body and shots (CL10, CL13, EW01 and twenty more levels had them). A texture with
    // no palette has an alpha of its own, and glass, beams and shadows can be all but clear.
    #[test]
    fn no_levels_face_with_a_palette_texture_is_drawn_wholly_clear() {
        let root = Path::new("data/map");
        let mut folders = map_folders(root);
        folders.sort();
        let (mut maps, mut checked, mut clear) = (0, 0, Vec::new());
        let mut seen = std::collections::HashSet::new();
        for folder in folders {
            let files: Vec<PathBuf> = std::fs::read_dir(root.join(&folder)).map(|d| d.flatten().map(|e| e.path())
                .filter(|p| !p.is_symlink() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map"))).collect()).unwrap_or_default();
            for file in files {
                let Ok(canonical) = file.canonicalize() else { continue };
                if !seen.insert(canonical) {
                    continue;
                }
                let Ok(level) = map::read(&file) else { continue };
                maps += 1;
                let used: std::collections::BTreeSet<u32> = level.geometries.objects.iter().flat_map(|o| &o.object_datas)
                    .filter(|d| !d.faces.face_indices.is_empty()).map(|d| d.material).collect();
                for m in used {
                    let Some(material) = level.materials.materials.get(m as usize) else { continue };
                    let palette = resolve_texture_path(&folder, &material.filename).and_then(|p| rsb::read(&p).ok()).is_some_and(|t| t.palette_colors.is_some());
                    if !palette {
                        continue;
                    }
                    if let Some(share) = solid_share(&folder, &material.filename) {
                        checked += 1;
                        if share == 0.0 {
                            clear.push(format!("{}: {}", file.display(), material.filename));
                        }
                    }
                }
            }
        }
        eprintln!("maps {maps}, materials checked {checked}, wholly clear {}", clear.len());
        assert!(clear.is_empty(), "{clear:#?}");
    }

    // CL08's ceiling lights are named "3dsmax2.5\maps\08_cielinglight_off.bmp", a folder on the
    // artist's machine; the texture is in the map's own folder
    #[test]
    fn a_material_in_a_folder_that_is_not_there_is_found_by_its_name() {
        let root = std::env::temp_dir().join(format!("rr-texture-path-{}", std::process::id()));
        let map = root.join("map").join("CL08");
        std::fs::create_dir_all(&map).unwrap();
        std::fs::create_dir_all(root.join("texture").join("faces")).unwrap();
        std::fs::write(map.join("08_cielinglight_off.rsb"), b"").unwrap();
        std::fs::write(root.join("texture").join("faces").join("Face_1.RSB"), b"").unwrap();
        let found = resolve_texture_in(&root, "CL08", "3dsmax2.5\\maps\\08_cielinglight_off.bmp");
        assert_eq!(found, Some(map.join("08_cielinglight_off.rsb")));
        // A folder that is there is still used
        let found = resolve_texture_in(&root, "CL08", "faces\\face_1.bmp");
        assert_eq!(found, Some(root.join("texture").join("faces").join("Face_1.RSB")));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
