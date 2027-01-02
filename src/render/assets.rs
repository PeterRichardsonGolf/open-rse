//! The pictures and models the game draws with, loaded once at startup.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use rogue_reborn::{equipment, map, rsb, crp, actor, weapon, skeleton, casings, impact, blastlight, reticle};
use rogue_reborn::body::PlayerMotions;
use rogue_reborn::impact::Surface;
use rogue_reborn::net::proto::Setup;
use rogue_reborn::sim::characters::{Characters, load_motion};
use rogue_reborn::util::{find_file, find_named};
use crate::args::Args;
use crate::opengl::*;
use crate::render::draw::{CharacterArrays, FlashDraw, FlashPart, WeaponDraw};
use crate::textures::load_character_texture;

/// Soot marks a blast can leave
pub const SCORCH_VARIANTS: usize = 4;
/// Bullet hole pictures per surface with --realistic-decals
pub const HOLE_VARIANTS: usize = 6;

/// How an operative of the plan looks besides their uniform: their face on its face patch, open
/// and blinking, and their build
pub struct PlayerLook {
    pub face: (Option<u32>, Option<u32>),
    pub scale: [f32; 3],
}

/// A side's uniform: its own mesh, skinned to the players' skeleton
pub struct Uniform {
    pub model: crp::Crp,
    pub arrays: CharacterArrays,
    pub textures: Vec<Option<u32>>,
    pub skin: crp::Skin,
}

pub struct Assets {
    pub player_motions: PlayerMotions,
    pub weapon_def: Option<weapon::Weapon>,
    pub weapon_draw: Option<WeaponDraw>,
    /// The frag grenade, which is drawn when a kit names no other
    pub grenade_draw: Option<WeaponDraw>,
    /// The other grenade models kits carry, by file name
    pub grenade_models: HashMap<String, Option<WeaponDraw>>,
    pub flash_draw: Option<FlashDraw>,
    /// The game's shell model (data/model/shell.qob) and how big it is, for the `casings` setting
    pub casing_draw: Option<(FlashDraw, casings::ShellShape)>,
    /// The breaching charge's blast: the original's breachBlast2 model
    pub breach_draw: Option<FlashDraw>,
    /// The terrorists' cigarette and flask (`idle_habits`)
    pub cigarette_draw: Option<FlashDraw>,
    pub flask_draw: Option<FlashDraw>,
    pub hole_tex: HashMap<(Surface, usize), u32>,
    /// blood_pool_1, under a corpse
    pub pool_tex: Option<u32>,
    /// blood_droplet_1, a drop of blood thrown from a hit
    pub droplet_tex: Option<u32>,
    /// wound, the gunshot wound laid on a body where it was hit; it does not repeat past its square
    pub wound_tex: Option<u32>,
    /// The pictures of the effects' sprites, the game's own (see `PuffKind::texture`)
    pub puff_tex: HashMap<impact::PuffKind, u32>,
    /// The pictures of an object's sparks and of its smoke, each with whether the game's texture properties blend it
    pub spray_tex: [Option<(u32, bool)>; 2],
    pub light_tex: Option<u32>,
    // The flare picture of the glows at the lamps
    pub halo_tex: Option<u32>,
    /// The afterimage of a flashbang: blind_spot_03
    pub blind_spot_tex: Option<u32>,
    pub weapon_attach: Option<(usize, skeleton::Transform)>,
    pub part_textures: Vec<Option<u32>>,
    pub character_arrays: CharacterArrays,
    pub side_dress: Vec<Option<Uniform>>,
    pub actors: Vec<actor::Actor>,
    pub face_textures: Vec<(Option<u32>, Option<u32>)>,
    /// The face and build of each player the plan dresses, by slot (see `Characters::worn`)
    pub player_looks: HashMap<usize, PlayerLook>,
    // Loaded after the characters are placed, which fills in their bodies and weapons
    pub body_draws: Vec<(CharacterArrays, Vec<Option<u32>>)>,
    pub held_draws: Vec<Option<WeaponDraw>>,
    pub held_ejectors: Vec<Option<casings::Ejector>>,
    /// The guns the players carry besides the default MP5K, by their model's file name
    pub carried: HashMap<String, Carried>,
    /// The reticles of `data/kit/reticules.txt` with their pictures
    pub reticles: Vec<ReticleArt>,
    // The gamedata::changes count the reticles were read at
    reticles_read: u64,
}

/// A reticle with the pictures of its arms and centre
pub struct ReticleArt {
    pub def: reticle::Reticle,
    pub marker: Option<u32>,
    pub center: Option<u32>,
    /// What a set the launcher made adds to it, and its pieces' pictures in their order
    pub extras: Option<reticle::Extras>,
    pub pieces: Vec<u32>,
}

impl ReticleArt {
    // What draws it, at a spread of `spread` pixels, `opening` of them more than at rest, at `scale` pixels to a unit;
    // `split`: the pieces go out by the opening
    fn draw(&self, [spread, opening]: [f32; 2], split: bool, scale: f32, range: Option<f32>) -> crate::hud::ReticleDraw {
        let rgb = |c: [u8; 3]| c.map(|v| v as f32 / 255.0);
        let text = (self.def.style == reticle::Style::RangeFinder).then(|| {
            (reticle::range_text(range), self.def.text_offset, rgb(self.def.text_color))
        });
        crate::hud::ReticleDraw {
            layout: self.def.layout(self.extras.as_ref(), split, spread, opening, scale),
            marker_tex: self.marker,
            center_tex: self.center,
            piece_tex: self.pieces.clone(),
            marker_color: rgb(self.def.marker_color),
            center_color: rgb(self.def.center_color),
            text,
            blinks: reticle::blinks(self.def.style, rogue_reborn::gamedata::reticle_set_is_ours()),
        }
    }
}

// A sight's extras with their pieces' pictures: when one of them did not load, no pieces, so that the whole centre
// picture is drawn as ever
fn with_pictures(mut extras: reticle::Extras, pictures: &[Option<u32>]) -> (reticle::Extras, Vec<u32>) {
    let ids: Option<Vec<u32>> = pictures.iter().copied().collect();
    if ids.is_none() {
        extras.pieces.clear();
    }
    (extras, ids.unwrap_or_default())
}

// The textures the reticles hold, each once: reticles share pictures
fn reticle_textures(reticles: &[ReticleArt]) -> Vec<u32> {
    let mut ids: Vec<u32> = reticles.iter().flat_map(|r| r.marker.into_iter().chain(r.center).chain(r.pieces.iter().copied())).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// A gun a player carries, as drawn
pub struct Carried {
    pub draw: Option<WeaponDraw>,
    pub ejector: Option<casings::Ejector>,
}

// The player carries the MP5K, so uses the SMG-holding movement set
fn slot_motion(args: &Args, slot: &str, default: &str) -> Option<rogue_reborn::motion::Motion> {
    let name = args.player_anims.iter().rev().find(|(k, _)| k == slot).map_or(default, |(_, m)| m.as_str());
    load_motion(name)
}

// A reticle's picture, from `data/texture` (its list names the .bmp, and the file is the .rsb). Black
// is clear, so the picture goes up white with its brightness as its alpha, to take the reticle's
// colour; a .tga keeps its own alpha (see reticle::picture_pixels).
fn load_reticle_picture(name: &str) -> Option<u32> {
    let dir = Path::new("data/texture");
    let path = reticle::picture_files(name).iter().find_map(|file| rogue_reborn::util::find_named(dir, file))?;
    let tex = rsb::read(&path).inspect_err(|e| eprintln!("{e:#}")).ok()?;
    let rgba = reticle::picture_pixels(name, &tex.to_rgba8());
    upload_rgba_to_gl(tex.width, tex.height, &rgba)
}

fn load_reticles() -> Vec<ReticleArt> {
    let list = reticle::read(Path::new("data/kit/reticules.txt")).inspect_err(|e| eprintln!("{e:#}")).unwrap_or_default();
    let extras = rogue_reborn::gamedata::reticle_extras_file().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| reticle::parse_extras(&t)).unwrap_or_default();
    let mut cache: HashMap<String, Option<u32>> = HashMap::new();
    let mut picture = |name: &str| if name.is_empty() { None } else { *cache.entry(name.to_ascii_lowercase()).or_insert_with(|| load_reticle_picture(name)) };
    list.into_iter().map(|def| {
        let own = extras.iter().find(|e| e.name == def.name).cloned().map(|e| {
            let pictures: Vec<Option<u32>> = e.pieces.iter().map(|p| picture(&p.picture)).collect();
            with_pictures(e, &pictures)
        });
        let (extras, pieces) = own.map_or((None, Vec::new()), |(e, p)| (Some(e), p));
        ReticleArt { marker: picture(&def.marker_texture), center: picture(&def.center_texture), def, extras, pieces }
    }).collect()
}

use rogue_reborn::texpath::model_texture;

/// The model a kit or a weapon names in data/model, whatever case its file is in (sw_40.wpn
/// names "rsw_Usp.qob", which is rsw_usp.qob)
fn read_named_model(file: &str) -> Option<map::Model> {
    let dir = Path::new("data/model");
    map::read_model(&find_named(dir, file).unwrap_or_else(|| dir.join(file))).ok()
}

fn load_model_draw(file: &str, muzzle: [f32; 3], flash_scale: f32) -> Option<WeaponDraw> {
    let model = read_named_model(file)?;
    let mut verts = Vec::new();
    let mut uvs = Vec::new();
    for object in &model.geometries.objects {
        for od in &object.object_datas {
            let n = od.faces.face_indices.len().min(od.faces.texture_indices.len());
            for k in 0..n {
                let (i0, i1, i2) = od.faces.face_indices[k];
                let (t0, t1, t2) = od.faces.texture_indices[k];
                for (i, t) in [(i0, t0), (i1, t1), (i2, t2)] {
                    let v = &object.vertices[i as usize];
                    verts.push([v.x, v.y, v.z]);
                    let uv = &od.texture_vertices.uv_coords[t as usize];
                    uvs.push([uv.u, uv.v]);
                }
            }
        }
    }
    model.materials.materials.first()?;
    let texture = model_texture(&model)
        .and_then(|p| rsb::read(&p).ok())
        .and_then(|t| upload_world_rsb_to_gl(&t));
    println!("loaded {} ({} triangles, texture {})", file, verts.len() / 3, if texture.is_some() { "ok" } else { "missing" });
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in &verts {
        for a in 0..3 {
            lo[a] = lo[a].min(v[a]);
            hi[a] = hi[a].max(v[a]);
        }
    }
    let center = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let length = (0..3).map(|a| hi[a] - lo[a]).fold(0.0, f32::max).max(1.0);
    Some(WeaponDraw { verts, uvs, texture, muzzle, center, length, flash_scale, others: Vec::new(), colors: Vec::new() })
}

/// A grenade's model drawn with each of its materials' own textures, as the original draws a model:
/// the body, and the top and the lever, which are lighter metal (`load_model_draw` gives a model one
/// texture, the one most of its faces use)
fn load_grenade_draw(file: &str) -> Option<WeaponDraw> {
    let mut draw = load_model_draw(file, [0.0; 3], 0.0)?;
    let model = map::read_model(&Path::new("data/model").join(file)).ok()?;
    let mut by_material: std::collections::BTreeMap<u32, (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<[f32; 3]>)> = std::collections::BTreeMap::new();
    for object in &model.geometries.objects {
        for od in &object.object_datas {
            let (verts, uvs, colors) = by_material.entry(od.material).or_default();
            push_corners(&object.vertices, od, verts, uvs, colors);
        }
    }
    let main = by_material.iter().max_by_key(|(m, (v, ..))| (v.len(), std::cmp::Reverse(**m))).map(|(m, _)| *m)?;
    for (m, (verts, uvs, colors)) in by_material {
        let texture = model.materials.materials.get(m as usize).and_then(|mat| {
            let stem = Path::new(&mat.filename).file_stem()?.to_string_lossy().to_string();
            find_file(Path::new("data/texture"), &stem, "rsb").and_then(|p| rsb::read(&p).ok()).and_then(|t| upload_world_rsb_to_gl(&t))
        });
        if m == main {
            draw.verts = verts;
            draw.uvs = uvs;
            draw.texture = texture;
            draw.colors.insert(0, colors);
        } else {
            draw.others.push((texture, verts, uvs));
            draw.colors.push(colors);
        }
    }
    Some(draw)
}

fn load_flash_draw() -> Option<FlashDraw> {
    load_effect_model("muzzle_flash.qob")
}

/// One of the game's effect models (data/model/`name`), every part with its own texture
fn load_effect_model(name: &str) -> Option<FlashDraw> {
    let model = map::read_model(&Path::new("data/model").join(name)).ok()?;
    effect_from_model(name, &model)
}

/// Appends the triangle corners of one material's faces: each corner's place, its texture place and
/// the colour the model's file gives it
pub fn push_corners(vertices: &[map::Vertex], od: &map::ObjectData, verts: &mut Vec<[f32; 3]>, uvs: &mut Vec<[f32; 2]>, colors: &mut Vec<[f32; 3]>) {
    let n = od.faces.face_indices.len().min(od.faces.texture_indices.len());
    for k in 0..n {
        let (i0, i1, i2) = od.faces.face_indices[k];
        let (t0, t1, t2) = od.faces.texture_indices[k];
        for (i, t) in [(i0, t0), (i1, t1), (i2, t2)] {
            let v = &vertices[i as usize];
            verts.push([v.x, v.y, v.z]);
            let uv = &od.texture_vertices.uv_coords[t as usize];
            uvs.push([uv.u, uv.v]);
            colors.push(od.texture_vertices.face_colors.get(t as usize).map_or([1.0; 3], |c| [c.r, c.g, c.b]));
        }
    }
}

/// The parts of an effect model already read, every one with its own texture
pub fn effect_from_model(name: &str, model: &map::Model) -> Option<FlashDraw> {
    let mut parts = Vec::new();
    for object in &model.geometries.objects {
        for od in &object.object_datas {
            let material = model.materials.materials.get(od.material as usize)?;
            let stem = Path::new(&material.filename).file_stem()?.to_string_lossy().to_string();
            // Some textures are named with a TGA prefix that the material's file name lacks
            let texture = find_file(Path::new("data/texture"), &stem, "rsb")
                .or_else(|| find_file(Path::new("data/texture"), &format!("TGA{stem}"), "rsb"))
                .and_then(|p| rsb::read(&p).ok())
                .and_then(|t| upload_world_rsb_to_gl(&t))?;
            let (mut verts, mut uvs, mut colors) = (Vec::new(), Vec::new(), Vec::new());
            push_corners(&object.vertices, od, &mut verts, &mut uvs, &mut colors);
            parts.push(FlashPart { verts, uvs, colors, texture });
        }
    }
    println!("loaded {name} ({} triangles)", parts.iter().map(|p| p.verts.len() / 3).sum::<usize>());
    Some(FlashDraw { parts })
}

pub fn sprite(stem: &str) -> Option<u32> {
    find_file(Path::new("data/texture"), stem, "rsb").and_then(|p| rsb::read(&p).ok()).and_then(|t| upload_world_rsb_to_gl(&t))
}

// One GL texture per part, from the character's own directory
fn textures_of(c: &crp::Crp, dir: &Path) -> Vec<Option<u32>> {
    let mut cache: HashMap<String, Option<u32>> = HashMap::new();
    c.parts.iter().map(|part| {
        *cache.entry(part.material.clone()).or_insert_with(|| {
            let id = load_character_texture(dir, &part.material);
            if id.is_none() {
                println!("no texture for {}", part.material);
            }
            id
        })
    }).collect()
}

/// The guns, grenades and uniforms a game's start deals, loaded to be drawn
impl rogue_reborn::deal::Loads for Assets {
    fn load_carried(&mut self, guns: &[(std::rc::Rc<weapon::Weapon>, u32)]) {
        Assets::load_carried(self, guns.iter().map(|(w, _)| &**w));
    }

    fn load_gear(&mut self, grenades: &[(std::rc::Rc<equipment::GrenadeDef>, u32)]) {
        Assets::load_gear(self, grenades.iter().map(|(d, _)| &**d));
    }

    fn dressed(&mut self, characters: &Option<Characters>, faces: &[(usize, actor::Actor)]) {
        self.load_held(characters);
        self.dress_players(characters, faces);
    }
}

impl Assets {
    pub fn load(args: &Args, characters: &Option<Characters>, model_path: &Path, joined: &Option<Setup>) -> Assets {
        let player_motions = PlayerMotions::load(characters.as_ref().and_then(|c| c.rig.as_ref()).map(|r| &r.skeleton), |slot, default| slot_motion(args, slot, default));

        // The MP5K: definition, model and texture
        let weapon_def = weapon::read(Path::new("data/kit/pw_mp5k.wpn")).ok();
        let weapon_draw = weapon_def.as_ref().and_then(|w| load_model_draw(&w.model, w.muzzle, w.flash_scale));
        // The frag grenade, in the hand and in the air. A kit's other grenades load with `load_gear`.
        let grenade_draw = load_grenade_draw(&equipment::GrenadeDef::frag().model);
        // The original's flash model has crossed planes along the barrel and a four-point star
        let flash_draw = load_flash_draw();
        // One read of the game's shell model (mods over data/) gives both what is drawn and its size
        let casing_draw = map::read_model(&Path::new("data/model").join(casings::SHELL_MODEL)).ok()
            .and_then(|m| effect_from_model(casings::SHELL_MODEL, &m).zip(casings::ShellShape::of(&m)));
        if casing_draw.is_none() {
            println!("no model {} (or it could not be read): no casings show", casings::SHELL_MODEL);
        }

        // Bullet holes: the game own sprites, or with --realistic-decals pictures drawn for each surface
        let mut hole_tex: HashMap<(Surface, usize), u32> = HashMap::new();
        if args.realistic_decals {
            for surface in [Surface::Concrete, Surface::Wood, Surface::Metal, Surface::Earth, Surface::Soft] {
                for v in 0..HOLE_VARIANTS {
                    let seed = 0x1000 + (v as u64) * 7919 + surface as u64 * 104729;
                    let px = impact::hole_texture(surface, seed);
                    if let Some(id) = upload_world_rgba_to_gl(impact::TEXTURE_SIZE as u32, impact::TEXTURE_SIZE as u32, &px) {
                        hole_tex.insert((surface, v), id);
                    }
                }
            }
        } else {
            // The original's five pictures: plain, wood, metal and glass
            for art in [impact::HoleArt::Simple, impact::HoleArt::Wood, impact::HoleArt::Metal] {
                let sprite = find_file(Path::new("data/texture"), art.stem(), "rsb").and_then(|p| rsb::read(&p).ok());
                if let Some(t) = sprite {
                    let mut px = t.to_rgba8();
                    impact::key_alpha(&mut px, t.width as usize, t.height as usize);
                    if let Some(id) = upload_world_rgba_to_gl(t.width as u32, t.height as u32, &px) {
                        hole_tex.insert((art.surface(), 0), id);
                    }
                }
            }
            // The glass hit is a TGA sprite with its own alpha
            if let Some(id) = sprite(impact::HoleArt::Glass.stem()) {
                hole_tex.insert((Surface::Glass, 0), id);
            }
        }
        // The effects' sprites, each the game's own picture (dust's is the data's dirt cloud, ours).
        // partcle_black000 is a BMP in the original, with no alpha of its own: it is keyed as the
        // BMP holes are.
        let mut puff_tex = HashMap::new();
        for kind in impact::PuffKind::PICTURED {
            let id = if kind == impact::PuffKind::Black {
                find_file(Path::new("data/texture"), kind.texture(), "rsb").and_then(|p| rsb::read(&p).ok()).and_then(|t| {
                    let mut px = t.to_rgba8();
                    impact::key_alpha(&mut px, t.width as usize, t.height as usize);
                    upload_world_rgba_to_gl(t.width as u32, t.height as u32, &px)
                })
            } else {
                sprite(kind.texture())
            };
            match id {
                Some(id) => {
                    puff_tex.insert(kind, id);
                }
                None => println!("no picture {} for {kind:?}: it is not drawn", kind.texture()),
            }
        }
        let properties = rogue_reborn::cxp::TextureProperties::load_or_warn();
        let spray_tex = ["flare_center_01", "grenade_smoke_1"].map(|stem| {
            let blended = properties.of_material(&format!("{stem}.tga")).is_some_and(|p| p.alpha_blend);
            // The game keeps a TGA picture as an RSB of the name with TGA before it
            let id = sprite(&format!("TGA{stem}"));
            if id.is_none() {
                println!("no picture {stem}: it is not drawn");
            }
            id.map(|id| (id, blended))
        });
        let breach_draw = load_effect_model(impact::BREACH_MODEL);
        let (cigarette_draw, flask_draw) = (load_effect_model("cigarette.rob"), load_effect_model("flask.sob"));
        if breach_draw.is_none() {
            println!("no model {} (or a texture of it): a breaching charge's blast shows no model", impact::BREACH_MODEL);
        }
        // The pool of blood under a corpse
        let halo_tex = sprite("TGA01_light_flare_streetlight_1");
        if halo_tex.is_none() {
            println!("no picture 01_light_flare_streetlight_1: the lamps have no glows");
        }
        let pool_tex = sprite("TGAblood_pool_1");
        // Its pieces reach past the picture while it grows: nothing shows there
        if let Some(id) = pool_tex {
            unsafe {
                glBindTexture(GL_TEXTURE_2D, id);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_BORDER as i32);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_BORDER as i32);
            }
        }
        let droplet_tex = sprite("TGAblood_droplet_1");
        if droplet_tex.is_none() {
            println!("no picture TGAblood_droplet_1: a hit on a body sheds no drops of blood");
        }
        // The gunshot wound laid on a body (and, ours with `fx_extras`, the stain on the level behind
        // it). Clamped: the wound lies on whole triangles of the body, and its picture is clear at
        // the edges, so past its square nothing shows.
        let wound_tex = sprite("TGAwound");
        if wound_tex.is_none() {
            println!("no picture TGAwound: a hit on a body leaves no wound on it");
        }
        if let Some(id) = wound_tex {
            unsafe {
                glBindTexture(GL_TEXTURE_2D, id);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as i32);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as i32);
            }
            hole_tex.insert((Surface::Wound, 0), id);
        }
        let blind_spot_tex = sprite("TGAblind_spot_03");
        // The scorch mark a blast leaves is the original's grenade_Scorch_mark645640 picture, the
        // one the original's grenades and flashbangs leave. Ours, drawn in code, stands in only if
        // the file is missing.
        let original_scorch = sprite("TGAgrenade_Scorch_mark645640");
        if original_scorch.is_none() {
            println!("no picture TGAgrenade_Scorch_mark645640: scorch marks are drawn in code instead");
        }
        for v in 0..SCORCH_VARIANTS {
            if let Some(id) = original_scorch {
                hole_tex.insert((Surface::Scorch, v), id);
                continue;
            }
            let px = impact::hole_texture(Surface::Scorch, 0x5C0 + v as u64 * 3571);
            if let Some(id) = upload_world_rgba_to_gl(impact::TEXTURE_SIZE as u32, impact::TEXTURE_SIZE as u32, &px) {
                hole_tex.insert((Surface::Scorch, v), id);
            }
        }
        // The light of a blast: a round patch of light, laid over each surface it reaches. The
        // original's own patch is its FX_spotlight picture, a glow in the alpha channel; ours
        // (drawn in code) stands in only if that file is missing.
        let spotlight = find_file(Path::new("data/texture"), "TGAFX_spotlight", "rsb").and_then(|p| rsb::read(&p).ok());
        if spotlight.is_none() {
            println!("no picture TGAFX_spotlight: the light patch of a blast is drawn in code instead");
        }
        let light_tex = spotlight.and_then(|t| {
            let mut px = t.to_rgba8();
            // The glow is added to what is there, so its strength becomes the color. How the
            // original blends it is not settled: adding is our choice.
            for p in px.chunks_exact_mut(4) {
                p[0] = p[3];
                p[1] = p[3];
                p[2] = p[3];
                p[3] = 255;
            }
            upload_rgba_to_gl(t.width as u32, t.height as u32, &px)
        }).or_else(|| upload_rgba_to_gl(blastlight::TEXTURE_SIZE as u32, blastlight::TEXTURE_SIZE as u32, &blastlight::texture()));
        if let Some(id) = light_tex {
            unsafe {
                glBindTexture(GL_TEXTURE_2D, id);
                // The patch must not repeat where a surface runs on past it
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as i32);
                glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as i32);
            }
        }

        // Where the weapon sits relative to the right hand. The weapon models are made in the
        // hand bone's own space: the origin is the wrist, forward (-Y) runs along the hand as
        // it hangs in the bind pose, and up (+Z) is the way the body faces. So the gun goes on
        // the hand as it is, and the motions aim it: low and ahead at the ready, level when
        // firing. `--weapon-offset` shifts the gun, in the model's own axes.
        let weapon_attach: Option<(usize, skeleton::Transform)> = (|| {
            let skel = &characters.as_ref()?.rig.as_ref()?.skeleton;
            let hand = skel.bones.iter().position(|b| b.name == "RightHand")?;
            Some((hand, skeleton::Transform {
                rot: [0.0, 0.0, 0.0, 1.0],
                pos: args.weapon_offset.unwrap_or([0.0, 0.0, 0.0]),
            }))
        })();

        let part_textures: Vec<Option<u32>> = characters.as_ref().map_or_else(Vec::new, |c| textures_of(&c.model, model_path.parent().unwrap_or(Path::new("."))));
        // The model's triangle corners, laid out for glDrawArrays
        let character_arrays = characters.as_ref().map_or_else(CharacterArrays::default, |c| CharacterArrays::new(&c.model));
        // What each side wears in a team game, as the server says. Each uniform is its own mesh on
        // the players' skeleton, so one posing dresses them all.
        let side_dress: Vec<Option<Uniform>> = joined.iter()
            .filter(|s| s.bases.iter().all(|b| !b.is_empty()))
            .flat_map(|s| s.uniforms.clone())
            .map(|path| {
                let path = PathBuf::from(path);
                let model = crp::read(&path).map_err(|e| eprintln!("could not load the uniform {}: {e:#}", path.display())).ok()?;
                let skin = characters.as_ref().and_then(|c| c.rig.as_ref()).and_then(|r| model.skin(&r.skeleton));
                let Some(skin) = skin else {
                    eprintln!("the uniform {} does not fit the players' skeleton", path.display());
                    return None;
                };
                let textures = textures_of(&model, path.parent().unwrap_or(Path::new(".")));
                Some(Uniform { arrays: CharacterArrays::new(&model), textures, skin, model })
            })
            .collect();
        // Team members whose faces the models wear: --actor picks one, otherwise
        // they are dealt out in turn
        let mut actors = actor::read_all(Path::new("data/actor"));
        if let Some(name) = &args.actor {
            actors.retain(|a| a.id.eq_ignore_ascii_case(name));
            if actors.is_empty() {
                eprintln!("no actor named {name}");
            }
        }
        // GL textures for each actor's HRT face: (main, blink)
        let faces_dir = Path::new("data/texture/faces");
        let face_textures: Vec<(Option<u32>, Option<u32>)> = actors.iter().map(|a| {
            let load = |p: &Path| rsb::read(p).ok().and_then(|t| upload_world_rsb_to_gl(&t));
            let found = a.hrt_face.as_deref().and_then(|f| actor::find_face_textures(faces_dir, f));
            match found {
                Some((main, blink)) => (load(&main), blink.and_then(|b| load(&b))),
                None => (None, None),
            }
        }).collect();

        Assets {
            player_motions, weapon_def, weapon_draw, grenade_draw, grenade_models: HashMap::new(), flash_draw, casing_draw, breach_draw, cigarette_draw, flask_draw, hole_tex, pool_tex, droplet_tex, wound_tex,
            puff_tex, spray_tex, light_tex, halo_tex, blind_spot_tex, weapon_attach, part_textures, character_arrays,
            side_dress, actors, face_textures, player_looks: HashMap::new(),
            body_draws: Vec::new(), held_draws: Vec::new(), held_ejectors: Vec::new(), carried: HashMap::new(), reticles: load_reticles(), reticles_read: rogue_reborn::gamedata::changes(),
        }
    }

    /// The face each dressed player shows, open and blinking, on their uniform's face patch,
    /// and their build: from their actor
    pub fn dress_players(&mut self, characters: &Option<Characters>, actors: &[(usize, actor::Actor)]) {
        let Some(chars) = characters else { return };
        let faces = Path::new(rogue_reborn::sim::characters::FACES);
        let load = |p: &Path| rsb::read(p).ok().and_then(|t| upload_world_rsb_to_gl(&t));
        for (slot, a) in actors {
            let Some(body) = chars.worn_by(*slot) else { continue };
            let face = body.model.parts.iter().find_map(|p| actor::face_slot(&p.material))
                .and_then(|s| a.face(s))
                .and_then(|f| actor::find_face_textures(faces, f))
                .map_or((None, None), |(main, blink)| (load(&main), blink.and_then(|b| load(&b))));
            self.player_looks.insert(*slot, PlayerLook { face, scale: a.scale });
        }
    }

    /// Loads the models of the guns `kit` hands out
    pub fn load_carried<'a>(&mut self, guns: impl Iterator<Item = &'a weapon::Weapon>) {
        for w in guns {
            self.carried.entry(w.model.clone()).or_insert_with(|| Carried {
                draw: load_model_draw(&w.model, w.muzzle, w.flash_scale),
                ejector: casings::Ejector::of(w),
            });
            self.load_round(w);
        }
    }

    /// Loads the model of the round a grenade launcher fires
    fn load_round(&mut self, gun: &weapon::Weapon) {
        if let Some(l) = &gun.launch {
            self.grenade_models.entry(l.model.clone()).or_insert_with(|| load_grenade_draw(&l.model));
        }
    }

    /// Loads the models of the grenades a kit carries
    pub fn load_gear<'a>(&mut self, grenades: impl Iterator<Item = &'a equipment::GrenadeDef>) {
        for g in grenades {
            if g.model != equipment::GrenadeDef::frag().model {
                self.grenade_models.entry(g.model.clone()).or_insert_with(|| load_grenade_draw(&g.model));
            }
        }
    }

    /// What draws the grenade `model` names: its own, else the frag grenade
    pub fn grenade_model(&self, model: &str) -> &Option<WeaponDraw> {
        self.grenade_models.get(model).filter(|d| d.is_some()).unwrap_or(&self.grenade_draw)
    }

    /// The grenade a player has out, as drawn
    pub fn grenade_in_hand(&self, p: &rogue_reborn::sim::PlayerState) -> &Option<WeaponDraw> {
        self.grenade_model(&p.gear.def().model)
    }

    /// Reads the reticles again when the reticle set was changed since they were read
    pub fn refresh_reticles(&mut self) {
        let now = rogue_reborn::gamedata::changes();
        if now != self.reticles_read {
            self.reticles_read = now;
            let old = reticle_textures(&self.reticles);
            self.reticles = load_reticles();
            crate::opengl::delete_textures(&old);
        }
    }

    /// What draws the reticle called `name` at a spread of `spread` pixels (and the part of it past the spread at rest),
    /// at `scale` pixels to a unit: none for a weapon with no reticle. A range
    /// finder writes `range` (centimetres to what the view's middle rests on, none when nothing is in reach) under its
    /// picture, whichever HUD is drawn. `split`: a crosshair the launcher made comes apart into its pieces.
    pub fn reticle_draw(&self, name: &str, spread: [f32; 2], split: bool, scale: f32, range: Option<f32>) -> Option<crate::hud::ReticleDraw> {
        let found = self.reticles.iter().find(|r| r.def.name == name).or_else(|| self.reticles.first().filter(|_| name != "none"))?;
        Some(found.draw(spread, split, scale, range))
    }

    /// The gun in a player's hand as drawn: what they carry, or else the default MP5K
    pub fn draw_in_hand(&self, p: &rogue_reborn::sim::PlayerState) -> &Option<WeaponDraw> {
        p.arms.weapon().and_then(|w| self.carried.get(&w.model)).map_or(&self.weapon_draw, |c| &c.draw)
    }

    // Each body a kit dresses its character in, as drawn: its corners laid out, and the texture
    // each part wears. Then the weapons in the characters' hands.
    pub fn load_held(&mut self, characters: &Option<Characters>) {
        self.body_draws = characters.as_ref().map_or_else(Vec::new, |c| {
            c.bodies.iter().map(|b| {
                let mut cache: HashMap<String, Option<u32>> = HashMap::new();
                let textures = b.textures.iter().map(|(dir, t)| {
                    *cache.entry(t.clone()).or_insert_with(|| {
                        let id = load_character_texture(dir, t);
                        if id.is_none() {
                            println!("no texture for {t}");
                        }
                        id
                    })
                }).collect();
                (CharacterArrays::new(&b.model), textures)
            }).collect()
        });
        self.held_draws = characters.as_ref().map_or_else(Vec::new, |c| {
            c.weapons.iter().map(|(_, w)| load_model_draw(&w.model, w.muzzle, w.flash_scale)).collect()
        });
        self.held_ejectors = characters.as_ref().map_or_else(Vec::new, |c| c.weapons.iter().map(|(_, w)| casings::Ejector::of(w)).collect());
        for (_, w) in characters.iter().flat_map(|c| &c.weapons) {
            self.load_round(w);
        }
    }
}

impl Assets {
    /// The model of what a man holds besides his gun
    pub fn prop_draw(&self, prop: rogue_reborn::sim::idle_habits::Prop) -> Option<&FlashDraw> {
        match prop {
            rogue_reborn::sim::idle_habits::Prop::Cigarette => self.cigarette_draw.as_ref(),
            rogue_reborn::sim::idle_habits::Prop::Flask => self.flask_draw.as_ref(),
        }
    }
}

#[cfg(test)]
mod tests {
    /// Every corner's colour of the model `name`, none where the game's data is not there
    fn corner_colors(name: &str) -> Option<Vec<[f32; 3]>> {
        let path = rogue_reborn::util::find_named(std::path::Path::new("data/model"), name)?;
        let model = rogue_reborn::map::read_model(&path).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        let mut colors = Vec::new();
        for object in &model.geometries.objects {
            for od in &object.object_datas {
                super::push_corners(&object.vertices, od, &mut Vec::new(), &mut Vec::new(), &mut colors);
            }
        }
        assert!(!colors.is_empty(), "{name} has corners");
        Some(colors)
    }

    #[test]
    fn a_small_models_corners_have_its_files_colour() {
        let near = |a: [f32; 3], b: [f32; 3], by: f32| (0..3).all(|k| (a[k] - b[k]).abs() <= by);
        for name in ["shell.qob", "claymore.qob", "proximity_mine.qob", "landmine.rob", "c4.rob", "breach_charge.qob", "breachBlast2.qob", "rainsplash.qob", "footp_snoL.qob", "footp_snoR.qob"] {
            let Some(colors) = corner_colors(name) else { continue };
            assert!(colors.iter().all(|&c| near(c, [0.5; 3], 0.01)), "{name} is half grey: {:?}", colors[0]);
        }
        if let Some(colors) = corner_colors("grenade.qob") {
            // The frag's file has two: a yellow and a red
            let (yellow, red) = ([1.0, 0.88, 0.2], [0.78, 0.13, 0.0]);
            assert!(colors.iter().any(|&c| near(c, yellow, 0.01)) && colors.iter().any(|&c| near(c, red, 0.01)), "{colors:?}");
        }
        if let Some(colors) = corner_colors("flashbang.qob") {
            assert!(colors.iter().any(|&c| near(c, [1.0, 0.99, 0.99], 0.01)), "the flashbang has its nearly white: {:?}", colors[0]);
        }
    }

    use super::*;

    fn sight(name: &str) -> ReticleArt {
        let text = format!("1\n\"{name}\" \"S\"\n\"OriginalR6\"\n\"{name}\"\n1.0\n10.0\n8.0\n8.0\n153 0 0\n73 0 0\n\"reticule.bmp\"\n\"center.bmp\"\n");
        ReticleArt { def: reticle::parse(&text).unwrap().remove(0), marker: Some(7), center: Some(8), extras: None, pieces: Vec::new() }
    }

    fn piece(out: [f32; 2]) -> reticle::Piece {
        reticle::Piece { picture: "p.tga".into(), rest: [1.0, -1.0, 3.0, 1.0], out }
    }

    #[test]
    fn a_reticle_with_no_pieces_is_drawn_as_the_original_with_either_bloom() {
        let art = sight("original cross");
        let was = art.def.original_parts(50.0, 2.0);
        for split in [false, true] {
            let d = art.draw([50.0, 30.0], split, 2.0, None);
            assert_eq!((d.layout.center, d.layout.arms), (Some(was.center), was.arms));
            assert_eq!((d.marker_tex, d.center_tex, d.piece_tex.len(), d.layout.rims), (Some(7), Some(8), 0, None));
        }
    }

    #[test]
    fn a_launcher_crosshairs_pieces_are_drawn_out_by_the_opening() {
        let extras = reticle::Extras { name: "original cross".into(), pieces: vec![piece([1.0, 0.0]), piece([0.0, 0.0])], ..Default::default() };
        let art = ReticleArt { extras: Some(extras), pieces: vec![20, 21], ..sight("original cross") };
        let d = art.draw([50.0, 30.0], true, 2.0, None);
        assert_eq!((d.layout.center, d.piece_tex.as_slice()), (None, &[20, 21][..]));
        assert_eq!(d.layout.pieces, [[32.0, -2.0, 36.0, 2.0], [2.0, -2.0, 6.0, 2.0]]);
        assert!(art.draw([50.0, 30.0], false, 2.0, None).layout.pieces.is_empty(), "the markers setting");
    }

    #[test]
    fn a_piece_whose_picture_is_missing_leaves_the_centre_whole() {
        let extras = || reticle::Extras { name: "a".into(), gap: 2.0, pieces: vec![piece([1.0, 0.0]), piece([0.0, 1.0])], ..Default::default() };
        let (e, ids) = with_pictures(extras(), &[Some(3), None]);
        assert_eq!((e.pieces.len(), ids.len(), e.gap), (0, 0, 2.0));
        let (e, ids) = with_pictures(extras(), &[Some(3), Some(4)]);
        assert_eq!((e.pieces.len(), ids), (2, vec![3, 4]));
    }

    // Each change of the set left the old set's textures on the card
    #[test]
    fn the_textures_a_change_of_set_deletes_are_each_of_the_old_reticles_once() {
        let all = [ReticleArt { pieces: vec![20, 21], ..sight("a") }, ReticleArt { center: Some(9), ..sight("b") }, ReticleArt { marker: None, center: None, ..sight("c") }];
        let mut ids = reticle_textures(&all);
        ids.sort();
        assert_eq!(ids, [7, 8, 9, 20, 21]);
    }

    /// Every gun a kit names is drawn with its own texture. A .tga material is kept as
    /// "TGA<name>.rsb" (the shotgun's spas12_000.tga is TGAspas12_000.rsb), and without it a
    /// terrorist's shotgun on bt08 was drawn white; and a model named in another case than
    /// its file's ("rsw_Usp.qob") was not drawn at all.
    #[test]
    fn every_kit_weapons_model_finds_its_texture() {
        let Ok(entries) = std::fs::read_dir("data/kit") else { return };
        let (mut checked, mut missing) = (0, Vec::new());
        for path in entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wpn"))) {
            let Ok(w) = weapon::read(&path) else { continue };
            if w.model.is_empty() {
                continue;
            }
            checked += 1;
            let found = read_named_model(&w.model)
                .and_then(|m| model_texture(&m))
                .and_then(|p| rsb::read(&p).ok());
            if found.is_none() {
                missing.push(format!("{} ({})", w.model, path.display()));
            }
        }
        assert!(checked > 50, "only {checked} weapons read from data/kit");
        assert!(missing.is_empty(), "{} of {checked} kit weapons have no texture: {missing:?}", missing.len());
    }
}
