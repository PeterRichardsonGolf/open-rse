//! Leaves as concealment (the setting `leaf_concealment`): a bush or a tree's leaves hide a man but stop no bullet,
//! and both sides see through the gaps in them. A plant's picture may hold the leaves and the trunk's bark side by
//! side, so it is told face by face, from the texture coordinates: a face over any clear texel is a leaf card, and one
//! lying wholly on solid texels stays as it was.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::level::Level;

type V3 = [f32; 3];

/// Which texels of a picture are solid, as the level's faces are drawn with it
pub struct Mask {
    width: usize,
    height: usize,
    solid: Vec<bool>,
}

impl Mask {
    /// From the texels a face is drawn with (`texpath::level_texels`), rows in file order. A texel is solid where the
    /// renderer's alpha test keeps it on a face it cuts out: above half.
    pub fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Mask {
        Mask { width, height, solid: rgba.chunks_exact(4).map(|t| t[3] > u8::MAX / 2).collect() }
    }

    fn at(&self, x: i64, y: i64) -> bool {
        // The picture repeats
        let (x, y) = (x.rem_euclid(self.width as i64) as usize, y.rem_euclid(self.height as i64) as usize);
        self.solid.get(y * self.width + x).copied().unwrap_or(true)
    }

    /// Whether the texel at texture coordinates `(u, v)` is solid
    pub fn solid_at(&self, u: f32, v: f32) -> bool {
        self.at((u * self.width as f32).floor() as i64, (v * self.height as f32).floor() as i64)
    }

    /// Whether any texel under the triangle `uv` is clear
    pub fn clear_in(&self, uv: [[f32; 2]; 3]) -> bool {
        if self.solid.iter().all(|&s| s) {
            return false;
        }
        // The triangle in texels
        let p = uv.map(|[u, v]| [u * self.width as f32, v * self.height as f32]);
        let side = |a: [f32; 2], b: [f32; 2], x: f32, y: f32| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let inside = |x: f32, y: f32| {
            let s = [side(p[0], p[1], x, y), side(p[1], p[2], x, y), side(p[2], p[0], x, y)];
            s.iter().all(|&s| s >= 0.0) || s.iter().all(|&s| s <= 0.0)
        };
        let least = |k: usize| p[0][k].min(p[1][k]).min(p[2][k]).floor() as i64;
        let most = |k: usize| p[0][k].max(p[1][k]).max(p[2][k]).ceil() as i64;
        let mut middles = 0;
        for y in least(1)..most(1) {
            for x in least(0)..most(0) {
                if inside(x as f32 + 0.5, y as f32 + 0.5) {
                    middles += 1;
                    if !self.at(x, y) {
                        return true;
                    }
                }
            }
        }
        // A sliver with no texel's middle in it
        middles == 0 && {
            let c = [0, 1].map(|k| (uv[0][k] + uv[1][k] + uv[2][k]) / 3.0);
            !self.solid_at(c[0], c[1])
        }
    }
}

/// A face of the level that is a leaf card
#[derive(Clone)]
pub struct LeafCard {
    pub mask: Arc<Mask>,
    pub uv: [[f32; 2]; 3],
}

impl LeafCard {
    /// Whether the card is solid at `p`, a point on the face whose corners are `tri`
    pub fn solid_at(&self, tri: [V3; 3], p: V3) -> bool {
        let sub = |a: V3, b: V3| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let dot = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        // Where the point lies between the corners, as shares of the second and third
        let (e, f, q) = (sub(tri[1], tri[0]), sub(tri[2], tri[0]), sub(p, tri[0]));
        let (ee, ef, ff, qe, qf) = (dot(e, e), dot(e, f), dot(f, f), dot(q, e), dot(q, f));
        let d = ee * ff - ef * ef;
        if d <= 0.0 {
            return true;
        }
        let (s, t) = ((ff * qe - ef * qf) / d, (ee * qf - ef * qe) / d);
        let at = |k: usize| self.uv[0][k] + s * (self.uv[1][k] - self.uv[0][k]) + t * (self.uv[2][k] - self.uv[0][k]);
        self.mask.solid_at(at(0), at(1))
    }
}

/// Reads the mask of a picture of the level at `map`, as its faces are drawn with it
pub fn mask_loader(map: &Path) -> impl FnMut(&str) -> Option<Mask> + use<> {
    mask_loader_over(None, map)
}

/// `mask_loader` over these data folders, the first searched first, instead of those in use
fn mask_loader_over(dirs: Option<Vec<PathBuf>>, map: &Path) -> impl FnMut(&str) -> Option<Mask> + use<> {
    let number = crate::levels::extract_map_num(map).unwrap_or_else(|| "m00".to_string());
    let properties = crate::texpath::properties();
    move |name| {
        let texture = crate::rsb::read(&crate::texpath::resolve_texture_over(dirs.as_deref(), Path::new("data"), &number, name)?).ok()?;
        let key = properties.get(name).and_then(|p| p.color_key);
        Some(Mask::from_rgba(texture.width as usize, texture.height as usize, &crate::texpath::level_texels(&texture, key)))
    }
}

// par+: leaf_concealment
// Our own telling of a plant's picture by its name, in the games' English and French; the second list is what holds one
// of those words and is no plant: a fence, a wall painted with trees, a shadow, wooden furniture
const PLANT_WORDS: [&str; 32] = [
    "tree", "bush", "plant", "leaf", "leaves", "grass", "vine", "fern", "palm", "hedge", "ivy", "bamboo", "shrub", "weed", "jungle", "cedar",
    "sycamore", "forest", "roots", "flower", "arbre", "buisson", "herbe", "feuill", "fleur", "sapin", "cedres", "vigne", "liane", "gazon", "bonsai",
    "tournesol",
];
const NOT_PLANT_WORDS: [&str; 7] = ["street", "shadow", "fence", "wall", "wood", "relief", "floral"];

/// Whether a picture, by its name, is of a plant
pub fn is_plant(picture: &str) -> bool {
    let name = picture.rsplit(['/', '\\']).next().unwrap_or(picture).to_ascii_lowercase();
    let holds = |words: &[&str]| words.iter().any(|w| name.contains(w));
    holds(&PLANT_WORDS) && !holds(&NOT_PLANT_WORDS)
}

/// The leaf cards of a level, by where it lists each face (`SolidFace::place`), with each plant picture's mask as
/// `load` reads it
pub fn cards_with(level: &dyn Level, mut load: impl FnMut(&str) -> Option<Mask>) -> HashMap<(u32, u16, u32), LeafCard> {
    let drawn = level.drawn();
    let mut masks: HashMap<&str, Option<Arc<Mask>>> = HashMap::new();
    let mut cards = HashMap::new();
    for (o, object) in drawn.objects.iter().enumerate() {
        for (g, od) in object.object_datas.iter().enumerate() {
            let Some(material) = drawn.materials.materials.get(od.material as usize) else { continue };
            let name = material.filename.as_str();
            if !is_plant(name) {
                continue;
            }
            let Some(mask) = masks.entry(name).or_insert_with(|| load(name).map(Arc::new)) else { continue };
            for (i, &(a, b, c)) in od.faces.texture_indices.iter().enumerate() {
                let at = |k: u16| od.texture_vertices.uv_coords.get(usize::from(k)).map(|t| [t.u, t.v]);
                let (Some(a), Some(b), Some(c)) = (at(a), at(b), at(c)) else { continue };
                if mask.clear_in([a, b, c]) {
                    cards.insert((o as u32, g as u16, i as u32), LeafCard { mask: mask.clone(), uv: [a, b, c] });
                }
            }
        }
    }
    cards
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A picture 8 by 4: leaves with a gap in the left three quarters (the texel at 1, 1 is clear), bark in the right
    pub(crate) fn bush() -> Mask {
        let mut rgba = vec![255; 8 * 4 * 4];
        rgba[(8 + 1) * 4 + 3] = 0;
        Mask::from_rgba(8, 4, &rgba)
    }

    /// Every picture with clear texels on a face of the shipped and mod maps: `LEAF_ROOTS` is a data folder and the
    /// mods' folders, split by ':'. A tool, not a check: run by name.
    #[test]
    #[ignore]
    fn census_of_pictures_with_clear_texels() {
        use std::collections::BTreeMap;
        let Ok(roots) = std::env::var("LEAF_ROOTS") else { return };
        let roots: Vec<PathBuf> = roots.split(':').map(PathBuf::from).collect();
        let base = roots[0].clone();
        // picture -> (faces over clear texels, faces wholly solid, maps, how the game takes it)
        let mut out: BTreeMap<String, (usize, usize, std::collections::BTreeSet<String>, String)> = BTreeMap::new();
        let mut masks: std::collections::HashMap<PathBuf, Option<Arc<Mask>>> = Default::default();
        let mut maps = 0;
        for root in &roots {
            let props_of = |root: &Path| crate::cxp::TextureProperties::read(&root.join("texture/Rommel.CXP")).ok();
            let (mine, shared) = (props_of(root), props_of(&base));
            let Ok(dirs) = std::fs::read_dir(root.join("map")) else { continue };
            for dir in dirs.flatten() {
                let number = dir.file_name().to_string_lossy().into_owned();
                for file in std::fs::read_dir(dir.path()).into_iter().flatten().flatten() {
                    let path = file.path();
                    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")) {
                        continue;
                    }
                    let Ok(level) = crate::map::read(&path) else {
                        println!("UNREAD {}", path.display());
                        continue;
                    };
                    maps += 1;
                    let materials = &level.materials.materials;
                    for object in &level.geometries.objects {
                        for od in &object.object_datas {
                            let Some(material) = materials.get(od.material as usize) else { continue };
                            let name = &material.filename;
                            let p = mine.as_ref().and_then(|p| p.of_material(name)).or_else(|| shared.as_ref().and_then(|p| p.of_material(name)));
                            let key = p.and_then(|p| p.color_key);
                            let Some(texture) = [root, &base].iter().find_map(|r| crate::texpath::resolve_texture_in(r, &number, name)) else { continue };
                            let mask = masks.entry(texture.clone()).or_insert_with(|| {
                                let t = crate::rsb::read(&texture).ok()?;
                                Some(Arc::new(Mask::from_rgba(t.width as usize, t.height as usize, &crate::texpath::level_texels(&t, key))))
                            });
                            let Some(mask) = mask.as_ref().filter(|m| m.solid.iter().any(|&s| !s)) else { continue };
                            let e = out.entry(name.to_ascii_lowercase()).or_default();
                            e.2.insert(format!("{}{number}", if root == &base { "" } else { "mod:" }));
                            e.3 = p.map_or(String::new(), |p| [(p.gun_pass, "gunpass "), (p.grenade_pass, "grenadepass "), (p.alpha_blend, "alphablend "), (key.is_some(), "colorkey")].iter().filter(|w| w.0).map(|w| w.1).collect());
                            for &(a, b, c) in &od.faces.texture_indices {
                                let uv = [a, b, c].map(|i| od.texture_vertices.uv_coords.get(i as usize).map(|t| [t.u, t.v]));
                                let [Some(a), Some(b), Some(c)] = uv else { continue };
                                if mask.clear_in([a, b, c]) { e.0 += 1 } else { e.1 += 1 }
                            }
                        }
                    }
                }
            }
        }
        println!("MAPS {maps}");
        for (name, (clear, solid, maps, how)) in out {
            let shown: Vec<&str> = maps.iter().take(6).map(String::as_str).collect();
            println!("PIC\t{name}\t{clear}\t{solid}\t{how}\t{}\t{}", maps.len(), shown.join(","));
        }
    }

    #[test]
    fn pictures_of_plants_are_told_by_their_names_and_nothing_else_is() {
        for name in ["mp06_bigtree01.tga", "MP06_Dectree01.tga", "mp06_ivy.tga", "bt02_buisson1.tga", "sp07_herbes1.tga", "bt09_feuille01.tga", "05_grass_clump_16010480.tga",
            "x\\doe_tree.bmp", "lb_palmleafs02.tga", "01_vines_gazeebo_1.bmp", "shrub_01.bmp", "hedgelimbs.tga"] {
            assert!(is_plant(name), "{name}");
        }
        // Fences, chains, hangings, furniture, shadows, wood and what only holds a plant's word
        for name in ["01_chain.tga", "05_cargonetting_48_24_24.bmp", "cl01_fan_blade_01.tga", "bhd_streetend.tga", "tree_shadow.tga", "tree_oldmarket_fence_01.tga",
            "wood_oldmarket_treesheaf.tga", "floral646464.bmp", "ceiling_rosette2_white.tga", "leaf_wall_tuft2.tga", "wall_wildfield_tree06.tga", "tomb_relief_flowers.bmp"] {
            assert!(!is_plant(name), "{name}");
        }
    }

    #[test]
    fn a_levels_leaf_cards_are_its_plant_faces_over_a_gap() {
        let mut level = crate::demo::map();
        let bark = || Mask::from_rgba(1, 1, &[255; 4]);
        let cards = |level: &crate::map::Map, mask: fn() -> Mask| cards_with(level, |_| Some(mask())).len();
        assert_eq!(cards(&level, bush), 0, "no plant");
        for m in &mut level.materials.materials {
            m.filename = "mp06_bigtree01.tga".to_string();
        }
        // every face of the demo room, whose pictures repeat over it
        assert_eq!(cards(&level, bush), 12);
        assert_eq!(cards_with(&level, |_| Some(bark())).len(), 0, "a picture with no gap");
    }

    /// The castle of the mission pack: its trees' leaf faces are cards and their bark faces are not (game data)
    #[test]
    fn the_castles_trees_have_leaf_cards_and_their_bark_stays_solid() {
        let Some(path) = castle() else { return };
        let level = crate::map::read(&path).unwrap();
        let cards = cards_with(&level, castle_loader(&path));
        let mut of = std::collections::BTreeMap::<String, (usize, usize)>::new();
        for (o, object) in level.geometries.objects.iter().enumerate() {
            for (g, od) in object.object_datas.iter().enumerate() {
                let Some(material) = level.materials.materials.get(od.material as usize) else { continue };
                let name = material.filename.to_ascii_lowercase();
                for i in 0..od.faces.face_indices.len() {
                    let e = of.entry(name.clone()).or_default();
                    if cards.contains_key(&(o as u32, g as u16, i as u32)) { e.0 += 1 } else { e.1 += 1 }
                }
            }
        }
        for tree in ["mp06_bigtree01.tga", "mp06_dectree01.tga"] {
            let (card, solid) = of[tree];
            assert!(card > 0 && solid > 0, "{tree}: {card} cards, {solid} solid");
        }
    }

    /// The castle's pictures, from its mod's folder, then the data's
    fn castle_loader(map: &Path) -> impl FnMut(&str) -> Option<Mask> + use<> {
        let root = map.ancestors().nth(3).unwrap().to_path_buf();
        mask_loader_over(Some(vec![root, PathBuf::from("data")]), map)
    }

    pub(crate) fn castle() -> Option<std::path::PathBuf> {
        ["mods/Ghost Recon Demo Map/map/gr_castle/gr_castle_day.map", "data/map/gr_castle/gr_castle_day.map"].iter().map(std::path::PathBuf::from).find(|p| p.exists())
    }

    /// What the sight test costs on the castle with 50 men looking, leaves off and on. A measurement, run by name.
    #[test]
    #[ignore]
    fn cost_of_the_sight_test_on_the_castle() {
        let path = castle().expect("the castle (the mission pack's mod folder)");
        // as a run loads them: the install here with its mods (run by name: the choice is the process's)
        crate::gamedata::set_root(std::env::current_dir().unwrap(), crate::gamedata::Play::Menus);
        let level = std::rc::Rc::new(crate::map::read(&path).unwrap());
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level.clone(), world, config, None, Vec::new());
        // Eyes over the level's flat ground, evenly through its faces
        let floors: Vec<V3> = crate::level::Level::faces(level.as_ref())
            .iter()
            .filter(|f| f.rays && f.normal[1] > 0.9)
            .map(|f| [0, 1, 2].map(|k| (f.corners[0][k] + f.corners[1][k] + f.corners[2][k]) / 3.0))
            .collect();
        let eye = sim.world.params().eye_height;
        let men: Vec<V3> = floors.iter().step_by((floors.len() / 50).max(1)).take(50).map(|p| [p[0], p[1] + eye, p[2]]).collect();
        let rooms: Vec<Vec<u32>> = men.iter().map(|m| sim.line_rooms([m[0], m[1] - eye, m[2]], None)).collect();
        for on in [false, true, false, true] {
            sim.set_leaf_concealment(on);
            let (began, mut seen, mut lines) = (std::time::Instant::now(), 0, 0);
            for _ in 0..5 {
                for (i, a) in men.iter().enumerate() {
                    for (j, b) in men.iter().enumerate().filter(|&(j, _)| j != i) {
                        lines += 1;
                        seen += usize::from(sim.sees_clear_in(*a, &rooms[i], *b, &rooms[j]));
                    }
                }
            }
            let each = began.elapsed().as_secs_f64() * 1e6 / lines as f64;
            println!("COST leaves {on}: {} men, {} cards, {lines} lines, {seen} clear, {each:.2} us a line", men.len(), sim.world.leaf_card_count());
        }
    }

    #[test]
    fn a_texel_is_solid_or_clear_where_the_picture_says_and_the_picture_repeats() {
        let m = bush();
        assert!(!m.solid_at(1.5 / 8.0, 1.5 / 4.0));
        assert!(!m.solid_at(1.5 / 8.0 + 3.0, 1.5 / 4.0 - 2.0));
        assert!(m.solid_at(2.5 / 8.0, 1.5 / 4.0));
        assert!(m.solid_at(1.5 / 8.0, 2.5 / 4.0));
    }

    #[test]
    fn a_face_over_a_gap_is_a_leaf_card_and_one_wholly_on_bark_is_not() {
        let m = bush();
        assert!(m.clear_in([[0.0, 0.0], [0.75, 0.0], [0.0, 1.0]]));
        assert!(!m.clear_in([[0.75, 0.0], [1.0, 0.0], [0.75, 1.0]]));
        // the bark strip up a tall trunk, the picture repeated, either way round
        assert!(!m.clear_in([[1.0, -3.0], [0.75, 2.0], [0.75, -3.0]]));
        // a sliver with no texel's middle in it is judged by its own middle
        assert!(m.clear_in([[0.19, 0.37], [0.2, 0.37], [0.19, 0.38]]));
    }

    #[test]
    fn a_point_on_a_card_takes_the_texel_drawn_there() {
        let card = LeafCard { mask: Arc::new(bush()), uv: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]] };
        let tri = [[0.0, 0.0, 0.0], [80.0, 0.0, 0.0], [0.0, 40.0, 0.0]];
        assert!(!card.solid_at(tri, [15.0, 15.0, 0.0]));
        assert!(card.solid_at(tri, [35.0, 15.0, 0.0]));
    }
}
