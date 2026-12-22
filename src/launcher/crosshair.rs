//! The launcher's crosshair picker: the install's reticle sets (`rets/`), and a set made
//! from one shape of the Kenney Crosshair Pack (CC0, kenney.nl), which every weapon then uses. The
//! shape's set is an ordinary reticle set kept in our user data folder, never in the user's install:
//! `rets/Kenney/data` with the install's reticle list, each
//! sight's centre picture changed to the shape (the binoculars keep theirs). From the pack's vectors each sight gets its
//! own `.tga` picture of the shape in its colours, baked at its pixel size in the game's window (`kenney_set_files`);
//! from a PNG, one grey picture whose brightness the engine reads as the reticle's alpha (see reticle::picture_files).

use std::path::{Path, PathBuf};

#[path = "crosshair_custom.rs"]
pub mod custom;

/// The name of the set the shapes are written to
pub const SET: &str = "Kenney";
/// The centre picture's file name as the list gives it (kept as `kenney_center.rsb`)
pub const CENTER: &str = "kenney_center.bmp";
/// The sizes offered, in the reticle list's units: the launcher's own choices
pub const SIZES: [(&str, f32); 3] = [("Small", 16.0), ("Medium", 24.0), ("Large", 32.0)];


/// The folder the pack's shapes are kept in, beside rr: `addons/crosshairs/kenney`
pub fn shapes_dir(addons: &Path) -> PathBuf {
    addons.join("crosshairs").join("kenney")
}

/// The shapes there, as PNG files in name order
pub fn shapes(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
        .collect();
    out.sort();
    out
}

/// What a picker card shows: chosen, focused (by keys or pad) and hovered are three separate marks
#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub struct TileMarks {
    /// Filled card with the accent outline
    pub selected: bool,
    /// The "Selected" word and tick
    pub selected_label: bool,
    /// The thick ring that follows the focus
    pub focus_ring: bool,
    /// The light fill under the pointer, never for a chosen card
    pub hover: bool,
}

pub fn tile_marks(selected: bool, focused: bool, hovered: bool) -> TileMarks {
    TileMarks { selected, selected_label: selected, focus_ring: focused, hover: hovered && !selected }
}

/// The name a set is shown by: no set (rr's `default`) is shown as Stock
pub fn set_label(set: &str) -> &str {
    if set == STOCK { "Stock" } else { set }
}

/// rr's `reticle_set` value for no set: the reticles of the game's data as installed
pub const STOCK: &str = "default";
/// The name of the set the CUSTOM maker writes
pub const CUSTOM_SET: &str = "Custom";

/// The page's categories (PLAN-launcher-crosshair P2.1): the game's data, the sets Black Ops ships in `rets/`, the
/// launcher's Kenney shapes, and the player's own
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Category {
    #[default]
    Stock,
    BlackOps,
    Kenney,
    Custom,
}

pub const CATEGORIES: [Category; 4] = [Category::Stock, Category::BlackOps, Category::Kenney, Category::Custom];

impl Category {
    /// Its tab's word
    pub fn word(self) -> &'static str {
        match self {
            Category::Stock => "STOCK",
            Category::BlackOps => "BLACK OPS",
            Category::Kenney => "KENNEY",
            Category::Custom => "CUSTOM",
        }
    }
}

/// The category a set of that name is in: every set but Stock and the launcher's two is one Black Ops ships
pub fn category(set: &str) -> Category {
    if set == STOCK {
        Category::Stock
    } else if set == SET {
        Category::Kenney
    } else if set == CUSTOM_SET {
        Category::Custom
    } else {
        Category::BlackOps
    }
}

/// A row of the BLACK OPS category: the sets whose folder names share the part before the first " - ", each with
/// the rest of its name (its chip); a name with no " - " is a row of its own whose variant is ""
#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub name: String,
    pub variants: Vec<(String, String)>,
}

impl Family {
    /// Whether the row shows chips (else the row is the choice)
    pub fn chips(&self) -> bool {
        !(self.variants.len() == 1 && self.variants[0].0.is_empty())
    }
}

/// The sets `names` (in their order) as family rows: consecutive names with the same part before " - " are one row
pub fn families(names: &[String]) -> Vec<Family> {
    let mut out: Vec<Family> = Vec::new();
    for n in names {
        let (family, variant) = n.split_once(" - ").map_or((n.as_str(), ""), |(f, v)| (f, v));
        match out.last_mut() {
            Some(last) if !variant.is_empty() && last.name == family && last.chips() => last.variants.push((variant.to_string(), n.clone())),
            _ => out.push(Family { name: family.to_string(), variants: vec![(variant.to_string(), n.clone())] }),
        }
    }
    out
}

/// The set Black Ops's own reticle tool last copied into the install, as `rets/.active` records it
pub fn active_line(root: &Path) -> Option<String> {
    let t = std::fs::read_to_string(root.join("rets").join(".active")).ok()?;
    t.lines().next().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string)
}

/// The player weapons naming each sight of `list`, in the order `weapons` gives them (each its reticle's name and its
/// shown name)
pub fn sight_weapons(list: &[crate::reticle::Reticle], weapons: &[(String, String)]) -> Vec<Vec<String>> {
    list.iter().map(|r| weapons.iter().filter(|(ret, _)| ret.eq_ignore_ascii_case(&r.name)).map(|(_, n)| n.clone()).collect()).collect()
}

/// What a sight tile says under its name: the first weapon with the sight and how many more, "Grenades" for the
/// grenade marker, "Binoculars" for the range finder
pub fn weapon_line(sight: &crate::reticle::Reticle, weapons: &[String]) -> String {
    if sight.style == crate::reticle::Style::RangeFinder {
        return "Binoculars".to_string();
    }
    if sight.name == "grenade" {
        return "Grenades".to_string();
    }
    match weapons {
        [] => String::new(),
        [one] => one.clone(),
        [first, rest @ ..] => format!("{first} +{}", rest.len()),
    }
}

/// The spread at rest of a gun, in pixels of a window `view_h` high at the field of view `fov`: the engine's own
/// spread of a player standing still (`aim::settled` with `Handling::ORIGINAL`, each gun as its file has it), turned into pixels as the HUD
/// turns it
pub fn rest_spread(gun: &crate::sim::aim::Gun, fov: f32, view_h: f32) -> f32 {
    use crate::sim::aim::{self, Handling, Pace, PLAYER_SKILL};
    let angle = aim::settled(gun, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false);
    angle.tan() / crate::fov::half_view_tan(fov) * view_h / 2.0
}

/// The scale a sight tile draws its sight at: 1 (its real size) when it fits a well `well` pixels across, else 1:k
/// for the smallest whole k that fits. Its reach is the centre's half-size or the arms' end, whichever is more, both
/// ways, with 8 pixels to spare
pub fn tile_scale(sight: &crate::reticle::Reticle, scale: f32, spread: f32, well: f32) -> u32 {
    let reach = (sight.center_width.max(sight.center_length) * scale).max(if sight.marker_length > 0.0 { spread + sight.marker_length * scale } else { 0.0 });
    let extent = 2.0 * reach + TILE_SPARE;
    if well <= 0.0 { 1 } else { (extent / well).ceil().max(1.0) as u32 }
}

/// The pixels a sight tile leaves round its sight
const TILE_SPARE: f32 = 8.0;

/// A sight's parts as the stage paints them, around `centre` in a y-down picture: the centre picture's rectangle and
/// each arm that has a size, each as `[left, top, right, bottom]` (rr's `[left, bottom, right, top]` is y up)
pub fn screen_rects(parts: &crate::reticle::Parts, centre: [f32; 2]) -> ([f32; 4], Vec<[f32; 4]>) {
    let flip = |p: [f32; 4]| [centre[0] + p[0], centre[1] - p[3], centre[0] + p[2], centre[1] - p[1]];
    (flip(parts.center), parts.arms.iter().filter(|a| a[2] > a[0] && a[3] > a[1]).map(|a| flip(*a)).collect())
}

/// The page's heading, with the active set in it
pub fn section_title(active: &str) -> String {
    format!("Crosshair: {}", set_label(active))
}

/// The whole-number scale a picture of `size` pixels is drawn at inside `avail` points, or None
/// when it does not fit even once (it is then fitted down)
pub fn preview_scale(avail: [f32; 2], size: [u32; 2]) -> Option<u32> {
    if size[0] == 0 || size[1] == 0 {
        return None;
    }
    let k = (avail[0] / size[0] as f32).min(avail[1] / size[1] as f32).floor() as u32;
    (k >= 1).then_some(k)
}

/// The shape file name kept with the Kenney set under `root`, when there is one
pub fn chosen_shape(root: &Path) -> Option<String> {
    let t = std::fs::read_to_string(root.join("rets").join(SET).join("shape.txt")).ok()?;
    Some(t.trim().to_string()).filter(|t| !t.is_empty())
}

/// Whether the Kenney set under `root` was made with moving spread markers, when it says
pub fn chosen_markers(root: &Path) -> Option<bool> {
    let t = std::fs::read_to_string(root.join("rets").join(SET).join("markers.txt")).ok()?;
    match t.trim() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// Whether the Kenney set's own reticle list under `root` has moving spread markers (some sight has marker arms); None
/// when the set has no list
pub fn held_markers(root: &Path) -> Option<bool> {
    let all = crate::reticle::read(&root.join("rets").join(SET).join("data").join("kit").join("reticules.txt")).ok()?;
    Some(all.iter().any(|r| r.style == crate::reticle::Style::Cross && (r.marker_width > 0.0 || r.marker_length > 0.0)))
}

/// Whether the Kenney set has its markers on: what it says, and when it says nothing (the file is missing) what its
/// reticle list holds
pub fn markers_now(root: &Path) -> Option<bool> {
    chosen_markers(root).or_else(|| held_markers(root))
}

/// A grey picture (one byte a pixel) as an RSB the game reads: version 1, 16-bit 5-6-5
pub fn rsb_565(width: u32, height: u32, grey: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(28 + grey.len() * 2);
    for v in [1u32, width, height, 5, 6, 5, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for &g in grey.iter().take((width * height) as usize) {
        let (r, g6, b) = (g as u16 >> 3, g as u16 >> 2, g as u16 >> 3);
        out.extend_from_slice(&((r << 11) | (g6 << 5) | b).to_le_bytes());
    }
    out
}

/// An RGBA picture (top row first) as an RSB the game reads with its own colours and alpha, for a `.tga` name: version 1,
/// 8-8-8-8, each pixel's bytes alpha, red, green, blue
pub fn rsb_8888(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(28 + rgba.len());
    for v in [1u32, width, height, 8, 8, 8, 8] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for p in rgba.chunks_exact(4).take((width * height) as usize) {
        out.extend_from_slice(&[p[3], p[0], p[1], p[2]]);
    }
    out
}

/// A Kenney set's choices: the size (a `SIZES` value), the colour, the black outline, each sight its own size (the size
/// then a factor of each sight's own centre box, Medium keeping it), the moving spread markers
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub size: f32,
    pub colour: [u8; 3],
    pub outline: bool,
    pub own_size: bool,
    pub markers: bool,
}

/// What a set's pictures are baked for: pixels a list unit in the game's window (`HudLayout::scale`), and the outline's
/// pixels there
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bake {
    pub scale: f32,
    pub outline: f32,
}

/// A baked centre picture: its name as the list gives it, its size and its RGBA pixels
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub file: String,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// The size every sight takes with each sight's own size off, and the size whose factor is 1
const MEDIUM: f32 = SIZES[1].1;

/// A Kenney set made from the vectors of `shape`: the install's list `list` with each sight's centre its own picture of
/// the shape (white centre colour, so the picture keeps its colours; the binoculars keep theirs), and those pictures,
/// each filling its sight's centre box at the game's pixel size
pub fn kenney_set_files(list: &str, shape: &super::kenney::Shape, look: &Look, bake: Bake) -> (String, Vec<Picture>) {
    let size = |own: f32| if look.own_size { own * look.size / MEDIUM } else { look.size };
    let text = restyle_with(list, look.colour, look.markers, &size, [255, 255, 255], &|k| format!("kenney_{k}.tga"));
    let outline = if look.outline { bake.outline } else { 0.0 };
    let mut pics: Vec<Picture> = Vec::new();
    for r in crate::reticle::parse(&text).unwrap_or_default() {
        if !r.center_texture.starts_with("kenney_") || pics.iter().any(|p| p.file == r.center_texture) {
            continue;
        }
        let (w, h) = (super::kenney::picture_px(r.center_width, bake.scale), super::kenney::picture_px(r.center_length, bake.scale));
        pics.push(Picture { file: r.center_texture.clone(), w, h, rgba: super::kenney::raster(shape, w, h, look.colour, outline) });
    }
    (text, pics)
}

/// The text `look.txt` keeps beside a set made from vectors
fn look_text(look: &Look, bake: Bake) -> String {
    let on = |b: bool| if b { "on" } else { "off" };
    let [r, g, b] = look.colour;
    format!("size {}\ncolour {r} {g} {b}\noutline {}\nown {}\nmarkers {}\nscale {}\noutline_px {}\n", look.size, on(look.outline), on(look.own_size), on(look.markers), bake.scale, bake.outline)
}

fn read_look(root: &Path) -> Option<(Look, Bake)> {
    let t = std::fs::read_to_string(root.join("rets").join(SET).join("look.txt")).ok()?;
    let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix(' '))).map(str::trim);
    let num = |k: &str| get(k).and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite());
    let on = |k: &str| match get(k) {
        Some("on") => Some(true),
        Some("off") => Some(false),
        _ => None,
    };
    let c: Vec<u8> = get("colour")?.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    let look = Look { size: num("size")?, colour: [*c.first()?, *c.get(1)?, *c.get(2)?], outline: on("outline")?, own_size: on("own")?, markers: on("markers")? };
    Some((look, Bake { scale: num("scale")?, outline: num("outline_px")? }))
}

/// The choices the Kenney set under `root` was made with, when it was made from vectors
pub fn kept_look(root: &Path) -> Option<Look> {
    read_look(root).map(|(l, _)| l)
}

/// Whether the Kenney set under `root`, made from vectors, was baked for another window or HUD size than `bake`
pub fn needs_bake(root: &Path, bake: Bake) -> bool {
    read_look(root).is_some_and(|(_, was)| (was.scale - bake.scale).abs() > 1e-3 || (was.outline - bake.outline).abs() > 1e-3)
}

/// Writes the Kenney set under `root` from the vectors of `shape` (`kenney_set_files`), as `write_set` does
pub fn write_vector_set(root: &Path, list: &str, shape: &super::kenney::Shape, look: &Look, bake: Bake) -> anyhow::Result<()> {
    let (text, pics) = kenney_set_files(list, shape, look, bake);
    let mut files: Vec<(PathBuf, Vec<u8>)> = vec![(PathBuf::from("data/kit/reticules.txt"), text.into_bytes())];
    for p in &pics {
        let rsb = crate::reticle::picture_files(&p.file).into_iter().next().unwrap_or_default();
        files.push((Path::new("data/texture").join(rsb), rsb_8888(p.w, p.h, &p.rgba)));
    }
    if let Some(p) = pics.first() {
        files.push((PathBuf::from("preview.png"), png_bytes(p.w, p.h, &p.rgba)?));
    }
    files.push((PathBuf::from("shape.txt"), format!("{}\n", shape.name).into_bytes()));
    files.push((PathBuf::from("markers.txt"), if look.markers { b"on\n".to_vec() } else { b"off\n".to_vec() }));
    files.push((PathBuf::from("look.txt"), look_text(look, bake).into_bytes()));
    put_set(root, SET, &files, &|from, to| std::fs::rename(from, to))
}

/// The orange a palette gets when no Black Ops set gives one: the Cross Markers - Orange sets' own
const ORANGE: [u8; 3] = [255, 128, 0];

/// The colours offered for Kenney and Custom crosshairs: STOCK, the colour the install's own list (`stock`) gives its
/// sights most; then, in the order of `sets` (name, list), the one colour of each set whose sights have a single colour,
/// named by the last word of its name; then ORANGE when none of them is. A colour or a name comes once
pub fn palette(stock: &str, sets: &[(String, String)]) -> Vec<(String, [u8; 3])> {
    let colours = |text: &str| -> Vec<[u8; 3]> {
        crate::reticle::parse(text).unwrap_or_default().into_iter().filter(|r| r.style == crate::reticle::Style::Cross).flat_map(|r| [r.marker_color, r.center_color]).collect()
    };
    let mut out: Vec<(String, [u8; 3])> = Vec::new();
    let all = colours(stock);
    let mut most: Option<([u8; 3], usize)> = None;
    for c in &all {
        let n = all.iter().filter(|o| *o == c).count();
        if most.is_none_or(|(_, m)| n > m) {
            most = Some((*c, n));
        }
    }
    if let Some((c, _)) = most {
        out.push(("STOCK".to_string(), c));
    }
    for (name, text) in sets {
        let cs = colours(text);
        let Some(first) = cs.first().copied() else { continue };
        if cs.iter().any(|c| *c != first) {
            continue;
        }
        let word = name.split_once(" - ").map_or(name.as_str(), |(_, v)| v).split_whitespace().last().unwrap_or("").to_uppercase();
        if word.is_empty() || out.iter().any(|(w, c)| *w == word || *c == first) {
            continue;
        }
        out.push((word, first));
    }
    if !out.iter().any(|(w, c)| w == "ORANGE" || *c == ORANGE) {
        out.push(("ORANGE".to_string(), ORANGE));
    }
    out
}

/// The moving lines' picture in a Custom set: solid white, its alpha their opacity (the list's arms take the colour)
pub const ARM: &str = "custom_arm.tga";

/// The side of the moving lines' picture
const ARM_PX: u32 = 2;

/// A Custom set from the install's list `list`: each OriginalR6 sight's centre its own picture of the crosshair's
/// solid parts and inner lines at the game's pixel size (white centre colour: the picture keeps its colours), its arms
/// the moving lines (their thickness, length and colour, the picture `ARM`); the binoculars keep theirs. With each
/// sight's own size, lengths, gaps and the frame follow the sight's centre box against the R6 Reticule's
pub fn custom_set_files(list: &str, m: &custom::Model, bake: Bake) -> (String, Vec<Picture>) {
    let sights: Vec<crate::reticle::Reticle> = crate::reticle::parse(list).unwrap_or_default().into_iter().filter(|r| r.style == crate::reticle::Style::Cross).collect();
    let base = sights.iter().find(|r| r.name == "original cross").or(sights.first()).map_or(1.0, |r| r.center_width).max(0.5);
    let k_of = |b: usize| if m.own_size { sights.get(b).map_or(1.0, |r| r.center_width / base) } else { 1.0 };
    let outline_units = if m.outline { m.outline_px as f32 * bake.outline / bake.scale.max(0.01) } else { 0.0 };
    let reach = |b: usize| (custom::parts(m, k_of(b)).reach + outline_units).max(0.5);
    let alpha = |o: u8| (o as f32 + 1.0) / 16.0;
    let mv = m.moving;
    let text = restyle_fields(list, &|b, k, _| match k {
        2 => Some(format!("{:.2}", if mv.on { mv.thickness as f32 * 0.5 } else { 0.0 })),
        3 => Some(format!("{:.2}", if mv.on { mv.length as f32 * 0.5 * k_of(b) } else { 0.0 })),
        4 | 5 => Some(format!("{:.2}", reach(b))),
        6 => Some(format!("{} {} {}", m.colour[0], m.colour[1], m.colour[2])),
        7 => Some("255 255 255".to_string()),
        8 => Some(format!("\"{ARM}\"")),
        9 => Some(format!("\"custom_{b}.tga\"")),
        _ => None,
    });
    let mut pics = Vec::new();
    for (b, r) in crate::reticle::parse(&text).unwrap_or_default().into_iter().filter(|r| r.style == crate::reticle::Style::Cross).enumerate() {
        let px = super::kenney::picture_px(r.center_width, bake.scale);
        let p = custom::parts(m, k_of(b));
        // Units to the picture's pixels, its middle the crosshair's
        let half = px as f32 / 2.0;
        let k = px as f32 / (2.0 * r.center_width);
        let to_px = |gs: &[custom::Group]| -> Vec<Vec<Vec<[f32; 2]>>> {
            gs.iter().map(|g| g.iter().map(|poly| poly.iter().map(|[x, y]| [half + x * k, half + y * k]).collect()).collect()).collect()
        };
        let (solid, inner) = (to_px(&p.solid), to_px(&p.inner));
        let both: Vec<Vec<Vec<[f32; 2]>>> = solid.iter().chain(inner.iter()).cloned().collect();
        let all = super::kenney::samples(&both, px, px);
        let c_solid = super::kenney::cover(&super::kenney::samples(&solid, px, px), px, px);
        let c_inner = super::kenney::cover(&super::kenney::samples(&inner, px, px), px, px);
        let c_line = if m.outline { super::kenney::cover(&super::kenney::grow_px(&all, px, px, m.outline_px as f32 * bake.outline), px, px) } else { vec![0; (px * px) as usize] };
        let area = super::kenney::AREA as f32;
        let mut rgba = vec![0u8; (px * px * 4) as usize];
        for i in 0..(px * px) as usize {
            // Black outline, then the solid parts, then the inner lines, each over the last
            let mut col = [0.0f32; 3];
            let mut a = 0.0f32;
            let mut over = |c: [f32; 3], al: f32| {
                let na = al + a * (1.0 - al);
                if na > 0.0 {
                    for j in 0..3 {
                        col[j] = (c[j] * al + col[j] * a * (1.0 - al)) / na;
                    }
                }
                a = na;
            };
            let rgb = m.colour.map(|v| v as f32);
            over([0.0; 3], c_line[i] as f32 / area);
            over(rgb, c_solid[i] as f32 / area);
            over(rgb, c_inner[i] as f32 / area * alpha(m.inner.opacity));
            let a = a * alpha(m.opacity);
            for j in 0..3 {
                rgba[i * 4 + j] = col[j].round() as u8;
            }
            rgba[i * 4 + 3] = (a * 255.0).round() as u8;
        }
        pics.push(Picture { file: r.center_texture.clone(), w: px, h: px, rgba });
    }
    let a = (alpha(mv.opacity) * alpha(m.opacity) * 255.0).round() as u8;
    pics.push(Picture { file: ARM.to_string(), w: ARM_PX, h: ARM_PX, rgba: [255, 255, 255, a].repeat((ARM_PX * ARM_PX) as usize) });
    (text, pics)
}

/// Writes the Custom set under `root` (`custom_set_files`), as `write_set` does; its share code and bake kept beside it
pub fn write_custom_set(root: &Path, list: &str, m: &custom::Model, bake: Bake) -> anyhow::Result<()> {
    let (text, pics) = custom_set_files(list, m, bake);
    let mut files: Vec<(PathBuf, Vec<u8>)> = vec![(PathBuf::from("data/kit/reticules.txt"), text.into_bytes())];
    for p in &pics {
        let rsb = crate::reticle::picture_files(&p.file).into_iter().next().unwrap_or_default();
        files.push((Path::new("data/texture").join(rsb), rsb_8888(p.w, p.h, &p.rgba)));
    }
    if let Some(p) = pics.first() {
        files.push((PathBuf::from("preview.png"), png_bytes(p.w, p.h, &p.rgba)?));
    }
    files.push((PathBuf::from("code.txt"), format!("{}\nscale {}\noutline_px {}\n", custom::encode(m), bake.scale, bake.outline).into_bytes()));
    put_set(root, CUSTOM_SET, &files, &|from, to| std::fs::rename(from, to))
}

fn read_custom(root: &Path) -> Option<(custom::Model, Bake)> {
    let t = std::fs::read_to_string(root.join("rets").join(CUSTOM_SET).join("code.txt")).ok()?;
    let model = custom::decode(t.lines().next()?).ok()?;
    let num = |k: &str| t.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix(' '))).and_then(|v| v.trim().parse::<f32>().ok());
    Some((model, Bake { scale: num("scale")?, outline: num("outline_px")? }))
}

/// The crosshair the Custom set under `root` was made from
pub fn kept_custom(root: &Path) -> Option<custom::Model> {
    read_custom(root).map(|(m, _)| m)
}

/// Whether the Custom set under `root` was baked for another window or HUD size than `bake`
pub fn needs_custom_bake(root: &Path, bake: Bake) -> bool {
    read_custom(root).is_some_and(|(_, was)| (was.scale - bake.scale).abs() > 1e-3 || (was.outline - bake.outline).abs() > 1e-3)
}

/// An RGBA picture as PNG bytes
fn png_bytes(w: u32, h: u32, rgba: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut enc = png_reader::Encoder::new(&mut bytes, w, h);
    enc.set_color(png_reader::ColorType::Rgba);
    enc.set_depth(png_reader::BitDepth::Eight);
    enc.write_header()?.write_image_data(rgba)?;
    Ok(bytes)
}

/// The grey of an RGBA picture: each pixel's brightness times its alpha, so that what is clear
/// is black (clear in a centre picture) and the shape is as bright as it is drawn
pub fn grey(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4).map(|p| {
        let lum = (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000;
        (lum * p[3] as u32 / 255) as u8
    }).collect()
}

/// The values of a list line, its comment left out
fn value(line: &str) -> &str {
    line.split("//").next().unwrap_or("").trim()
}

/// The reticle list `text` with every sight's centre made `center`, `size` across and `colour`.
/// With `markers` the four arms stay as the install has them (their width and length) in the same
/// colour, so they move out with the spread; without, they are off. The binoculars and the
/// comments are left as they are
pub fn restyle(text: &str, center: &str, size: f32, colour: [u8; 3], markers: bool) -> String {
    restyle_with(text, colour, markers, &|_| size, colour, &|_| center.to_string())
}

/// `restyle`, each sight's centre width and length made `size` of its own, its centre colour `centre_colour` and its
/// centre picture `centre(k)` for the list's k-th sight block
fn restyle_with(text: &str, colour: [u8; 3], markers: bool, size: &dyn Fn(f32) -> f32, centre_colour: [u8; 3], centre: &dyn Fn(usize) -> String) -> String {
    restyle_fields(text, &|block, k, v| match k {
        2 | 3 if !markers => Some("0.0".to_string()),
        4 | 5 => Some(format!("{:.2}", size(v.parse().unwrap_or(0.0)))),
        6 if markers => Some(format!("{} {} {}", colour[0], colour[1], colour[2])),
        7 => Some(format!("{} {} {}", centre_colour[0], centre_colour[1], centre_colour[2])),
        9 => Some(format!("\"{}\"", centre(block))),
        _ => None,
    })
}

/// The reticle list `text` with each OriginalR6 sight's values as `field(block, k, value)` gives them (k from 0, the
/// style, to 9, the centre picture; None keeps the value); the binoculars and the comments are left as they are
fn restyle_fields(text: &str, field: &dyn Fn(usize, usize, &str) -> Option<String>) -> String {
    let mut block = 0usize;
    // A sight's block is ten values from its style: style, name, marker width and length, centre
    // width and length, the two colours, the two pictures
    let mut out = String::new();
    let mut at: Option<usize> = None;
    for line in text.split_inclusive('\n') {
        let v = value(line);
        if v.eq_ignore_ascii_case("\"OriginalR6\"") {
            at = Some(0);
        } else if v.eq_ignore_ascii_case("\"RangeFinder\"") {
            at = None;
        }
        let Some(k) = at else {
            out.push_str(line);
            continue;
        };
        let replace = |new: &str| {
            let comment = line.find("//").map(|i| &line[i..]).unwrap_or("").trim_end_matches(['\r', '\n']);
            let end = if line.ends_with("\r\n") { "\r\n" } else if line.ends_with('\n') { "\n" } else { "" };
            if comment.is_empty() { format!("{new}{end}") } else { format!("{new}\t\t\t{comment}{end}") }
        };
        if v.is_empty() {
            out.push_str(line);
            continue;
        }
        let new = field(block, k, v);
        out.push_str(&new.map(|n| replace(&n)).unwrap_or_else(|| line.to_string()));
        if k >= 9 {
            block += 1;
        }
        at = if k >= 9 { None } else { Some(k + 1) };
    }
    out
}

/// The config file's text with `name` set to `value` (the line replaced, or added), as the console writes it
pub fn set_value(text: &str, name: &str, value: &str) -> String {
    crate::config::set_line(text, name, value)
}

/// Writes the set: `rets/Kenney` under `root` (our user data folder, laid out as an install), from
/// the install's reticle list `list` and the
/// shape's PNG; its preview is the shape. The whole set is written in the launcher's work folder inside `rets` first
/// (`gamedata::SET_WORK`, never listed as a set, on the disk the set is on) and put in place of the old one only when every
/// file of it was written: a write that fails leaves the set as it was
pub fn write_set(root: &Path, list: &str, shape_png: &Path, size: f32, colour: [u8; 3], markers: bool) -> anyhow::Result<()> {
    write_set_with(root, list, shape_png, size, colour, markers, &|from, to| std::fs::rename(from, to))
}

/// The name a set being written has beside the set, and the name the old set has while the new one takes its place
fn staged_name(set: &str, tag: &str) -> String {
    crate::gamedata::set_work_name(set, crate::gamedata::SET_STAGED, tag)
}

fn old_name(set: &str, tag: &str) -> String {
    crate::gamedata::set_work_name(set, crate::gamedata::SET_OLD, tag)
}

/// How old the set's lock may be before it counts as left by a launcher that stopped without letting it go (a change of
/// the set takes well under a second)
const LOCK_STALE: std::time::Duration = std::time::Duration::from_secs(120);

/// The set's lock, held while a launcher writes the set or puts it right; let go when dropped
struct SetLock(PathBuf);

impl Drop for SetLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The launcher's work folder in `rets`
fn work_dir(rets: &Path) -> PathBuf {
    rets.join(crate::gamedata::SET_WORK)
}

/// Takes the set's lock in the work folder `work` (a file made only when there is none): None while another launcher holds
/// it. A lock older than `LOCK_STALE` is taken over; something else than a file in the lock's place is an error that says so
fn lock_set(work: &Path, set: &str) -> std::io::Result<Option<SetLock>> {
    let path = work.join(crate::gamedata::set_work_name(set, crate::gamedata::SET_LOCK, ""));
    for _ in 0..3 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                use std::io::Write;
                let _ = writeln!(f, "{}", std::process::id());
                return Ok(Some(SetLock(path)));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
                    return Err(std::io::Error::other(format!("{}: in the place of the crosshair set's lock, and not a file", path.display())));
                }
                let age = std::fs::metadata(&path).and_then(|m| m.modified()).map(|t| t.elapsed().unwrap_or_default());
                match age {
                    // Gone since: try again
                    Err(_) => continue,
                    Ok(age) if age > LOCK_STALE => {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    Ok(_) => return Ok(None),
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// `write_set`, its folders moved by `rename` (a test makes one move fail)
fn write_set_with(root: &Path, list: &str, shape_png: &Path, size: f32, colour: [u8; 3], markers: bool, rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> anyhow::Result<()> {
    use anyhow::Context;
    let bytes = std::fs::read(shape_png).with_context(|| format!("{}", shape_png.display()))?;
    let (w, h, rgba) = super::thumbs::decode(&bytes).context("the shape is not a PNG it can read")?;
    let rsb = crate::reticle::picture_files(CENTER).into_iter().next().context("no picture name")?;
    let mut files: Vec<(PathBuf, Vec<u8>)> = vec![
        (PathBuf::from("data/kit/reticules.txt"), restyle(list, CENTER, size, colour, markers).into_bytes()),
        (Path::new("data/texture").join(rsb), rsb_565(w, h, &grey(&rgba))),
        (PathBuf::from("preview.png"), bytes.clone()),
    ];
    if let Some(name) = shape_png.file_name() {
        files.push((PathBuf::from("shape.txt"), format!("{}\n", name.to_string_lossy()).into_bytes()));
    }
    files.push((PathBuf::from("markers.txt"), if markers { b"on\n".to_vec() } else { b"off\n".to_vec() }));
    put_set(root, SET, &files, rename)
}

/// Puts the set `files` (paths inside the set's folder) in place of the Kenney set under `root`: written whole in the
/// work folder first, then moved in, the old set moved out by `rename`
fn put_set(root: &Path, set_name: &str, files: &[(PathBuf, Vec<u8>)], rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tag = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
    let rets = root.join("rets");
    let work = work_dir(&rets);
    std::fs::create_dir_all(&work).with_context(|| format!("{}", work.display()))?;
    // One change of the set at a time, and the start of another launcher leaves this one's work alone (`recover_set`)
    let Some(_lock) = lock_set(&work, set_name)? else {
        anyhow::bail!("another launcher is changing the crosshair set; try again in a moment");
    };
    let staged = work.join(staged_name(set_name, &tag));
    let write = || -> anyhow::Result<()> {
        for (rel, bytes) in files {
            let path = staged.join(rel);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, bytes)?;
        }
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_dir_all(&staged);
        return Err(e);
    }
    // The old set steps aside, the new one takes its place, then the old one goes; a move that fails puts the old one back,
    // and when even that fails the next start does (`recover_set`)
    let set = rets.join(set_name);
    let old = work.join(old_name(set_name, &tag));
    let had = set.exists();
    if had {
        if let Err(e) = rename(&set, &old) {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(e).with_context(|| format!("{}", set.display()));
        }
    }
    if let Err(e) = rename(&staged, &set) {
        let _ = std::fs::remove_dir_all(&staged);
        if had {
            if let Err(back) = rename(&old, &set) {
                return Err(e).with_context(|| format!("{}: the old set could not be put back ({back}); the next start puts it back", set.display()));
            }
        }
        return Err(e).with_context(|| format!("{}", set.display()));
    }
    if had {
        let _ = std::fs::remove_dir_all(&old);
    }
    Ok(())
}

/// Puts the set right after a write that stopped half way (the program ended, or a move failed, between the moves of
/// `write_set`): an old set left aside with no set in its place goes back, and what is left of the write goes. What it
/// did, or why it could not (None: there was nothing to put right)
pub fn recover_set(root: &Path) -> Option<String> {
    let said: Vec<String> = [SET, CUSTOM_SET].into_iter().filter_map(|s| recover_one(root, s)).collect();
    (!said.is_empty()).then(|| said.join(" "))
}

fn recover_one(root: &Path, set_name: &str) -> Option<String> {
    let rets = root.join("rets");
    let set = rets.join(set_name);
    let work = work_dir(&rets);
    let (staged, old) = (staged_name(set_name, ""), old_name(set_name, ""));
    let leftovers = || -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(&work).into_iter().flatten().flatten()
            .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(&staged) || n.starts_with(&old)))
            .map(|e| e.path()).collect();
        v.sort();
        v
    };
    if leftovers().is_empty() {
        return None;
    }
    // A launcher still at work holds the lock: what it has beside the set is its own, left alone
    let _lock = match lock_set(&work, set_name) {
        Ok(Some(lock)) => lock,
        Ok(None) => return None,
        Err(e) => return Some(format!("A crosshair change that stopped half way could not be put right: {e}")),
    };
    let mut left = leftovers();
    if left.is_empty() {
        return None;
    }
    let mut said = "A crosshair change that stopped half way was cleared.".to_string();
    if !set.exists() {
        let back = left.iter().rev().find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&old))).cloned();
        if let Some(back) = back {
            if let Err(e) = std::fs::rename(&back, &set) {
                return Some(format!("The crosshair set could not be put back from {}: {e}", back.display()));
            }
            left.retain(|p| *p != back);
            said = "A crosshair change that stopped half way was undone: the set before it is back.".to_string();
        }
    }
    for p in left {
        let _ = std::fs::remove_dir_all(p);
    }
    Some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "2\t\t// Number of reticules\n\"original cross\"\t\"R6 Reticule\"\n\"binocular\"\t\"Binocular\"\n\n// Original R6 style( red )\n\"OriginalR6\"\t\t// Style\n\"original cross\"\t// Name\n0.0\t\t\t// Marker Width\n0.0\t\t\t// Marker Length\n12.00\t\t\t// Center Width\n12.00\t\t\t// Center Length\n0 255 0\t\t\t// Marker Color( red, green, blue )\n0 255 0\t\t\t// Center Color( red, green, blue )\n\"reticule.bmp\"\t\t// Marker Texture\n\"reticuleCenter.bmp\"\t// Center Texture\n\n// Binocular Reticule\n\"RangeFinder\"\t\t// Style\n\"binocular\"\t\t// Name\n200.0\t\t\t// Center Width\n100.0\t\t\t// Center Length\n153 0 0\t\t\t// Center Color( red, green, blue )\n255 0 0\t\t\t// Text Color( red, green, blue )\n-7.0\t80.0\t\t// Text Offset\n\"reticuleCenter_binoc.bmp\"\t// Center Texture\n";

    #[test]
    fn every_sight_takes_the_shape_and_the_binoculars_keep_theirs() {
        let out = restyle(LIST, CENTER, 24.0, [255, 255, 255], false);
        let r = crate::reticle::parse(&out).unwrap();
        let cross = crate::reticle::find(&r, "original cross").unwrap();
        assert_eq!((cross.center_width, cross.center_length, cross.center_color), (24.0, 24.0, [255, 255, 255]));
        assert_eq!(cross.center_texture, CENTER);
        assert_eq!((cross.marker_width, cross.marker_length), (0.0, 0.0));
        let binoc = crate::reticle::find(&r, "binocular").unwrap();
        assert_eq!(binoc, crate::reticle::find(&crate::reticle::parse(LIST).unwrap(), "binocular").unwrap());
        assert!(out.contains("// Center Texture"), "the comments stay");
    }

    const MARKED: &str = "1\t\t// Number of reticules\n\"original cross\"\t\"R6 Reticule\"\n\n\"OriginalR6\"\t\t// Style\n\"original cross\"\t// Name\n3.0\t\t\t// Marker Width\n11.0\t\t\t// Marker Length\n12.00\t\t\t// Center Width\n12.00\t\t\t// Center Length\n0 255 0\t\t\t// Marker Color( red, green, blue )\n0 255 0\t\t\t// Center Color( red, green, blue )\n\"reticule.bmp\"\t\t// Marker Texture\n\"reticuleCenter.bmp\"\t// Center Texture\n";

    #[test]
    fn markers_on_keep_the_installs_marker_size_and_take_the_colour() {
        let out = restyle(MARKED, CENTER, 24.0, [255, 0, 255], true);
        let r = crate::reticle::parse(&out).unwrap();
        let cross = crate::reticle::find(&r, "original cross").unwrap();
        assert_eq!((cross.marker_width, cross.marker_length), (3.0, 11.0));
        assert_eq!((cross.marker_color, cross.center_color), ([255, 0, 255], [255, 0, 255]));
        assert_eq!(cross.marker_texture, "reticule.bmp");
        let off = crate::reticle::parse(&restyle(MARKED, CENTER, 24.0, [255, 0, 255], false)).unwrap();
        let cross = crate::reticle::find(&off, "original cross").unwrap();
        assert_eq!((cross.marker_width, cross.marker_length), (0.0, 0.0));
    }

    #[test]
    fn the_marker_arms_move_out_as_the_spread_grows() {
        let r = crate::reticle::parse(&restyle(MARKED, CENTER, 24.0, [255, 255, 255], true)).unwrap();
        let cross = crate::reticle::find(&r, "original cross").unwrap();
        let (still, wide) = (cross.original_parts(0.0, 1.0), cross.original_parts(20.0, 1.0));
        assert_ne!(still.arms[1], [0.0; 4]);
        assert!(wide.arms[1][0] > still.arms[1][0] && wide.arms[1][2] > still.arms[1][2]);
        let r = crate::reticle::parse(&restyle(MARKED, CENTER, 24.0, [255, 255, 255], false)).unwrap();
        let cross = crate::reticle::find(&r, "original cross").unwrap();
        assert_eq!(cross.original_parts(20.0, 1.0).arms, [[0.0; 4]; 4]);
    }

    #[test]
    fn the_markers_choice_is_kept_beside_the_set() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(chosen_markers(tmp.path()), None);
        let list = MARKED;
        let png = tmp.path().join("shape.png");
        let mut bytes = Vec::new();
        let mut enc = png_reader::Encoder::new(&mut bytes, 2, 2);
        enc.set_color(png_reader::ColorType::Rgba);
        enc.set_depth(png_reader::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&[255; 16]).unwrap();
        std::fs::write(&png, bytes).unwrap();
        write_set(tmp.path(), list, &png, 24.0, [255, 255, 255], false).unwrap();
        assert_eq!(chosen_markers(tmp.path()), Some(false));
        write_set(tmp.path(), list, &png, 24.0, [255, 255, 255], true).unwrap();
        assert_eq!(chosen_markers(tmp.path()), Some(true));
        let written = std::fs::read_to_string(tmp.path().join("rets").join(SET).join("data/kit/reticules.txt")).unwrap();
        assert!(written.contains("11.0"), "marker length kept");
    }

    fn tiny_png(dir: &Path) -> PathBuf {
        let png = dir.join("shape.png");
        let mut bytes = Vec::new();
        let mut enc = png_reader::Encoder::new(&mut bytes, 2, 2);
        enc.set_color(png_reader::ColorType::Rgba);
        enc.set_depth(png_reader::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&[255; 16]).unwrap();
        std::fs::write(&png, bytes).unwrap();
        png
    }

    #[test]
    fn a_set_with_no_markers_word_says_what_its_list_holds() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(markers_now(tmp.path()), None, "no set, no answer");
        let png = tiny_png(tmp.path());
        for markers in [true, false] {
            write_set(tmp.path(), MARKED, &png, 24.0, [255, 255, 255], markers).unwrap();
            std::fs::remove_file(tmp.path().join("rets").join(SET).join("markers.txt")).unwrap();
            assert_eq!(chosen_markers(tmp.path()), None);
            assert_eq!(markers_now(tmp.path()), Some(markers), "the list decides when the word is gone");
        }
    }

    #[test]
    fn a_write_that_fails_half_way_leaves_the_word_and_the_list_in_step() {
        let tmp = tempfile::tempdir().unwrap();
        let png = tiny_png(tmp.path());
        write_set(tmp.path(), MARKED, &png, 24.0, [255, 255, 255], true).unwrap();
        assert_eq!(markers_now(tmp.path()), Some(true));
        // Something in the way of the picture's file in the old set: the new set is written whole beside it and takes its place
        let rsb = tmp.path().join("rets").join(SET).join("data").join("texture").join(crate::reticle::picture_files(CENTER).into_iter().next().unwrap());
        std::fs::remove_file(&rsb).unwrap();
        std::fs::create_dir(&rsb).unwrap();
        let wrote = write_set(tmp.path(), MARKED, &png, 24.0, [255, 255, 255], false);
        assert_eq!(markers_now(tmp.path()), held_markers(tmp.path()), "the word does not claim markers the list no longer has");
        assert_eq!(markers_now(tmp.path()), Some(wrote.is_err()), "the new set whole, or the old one whole");
    }

    #[test]
    fn the_grey_picture_reads_back_as_the_game_reads_it() {
        let grey_px = grey(&[255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0, 255, 255, 255, 255, 128]);
        assert_eq!(grey_px, [255, 0, 0, 128]);
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("x.rsb");
        std::fs::write(&p, rsb_565(2, 2, &grey_px)).unwrap();
        let rsb = crate::rsb::read(&p).unwrap();
        assert_eq!((rsb.width, rsb.height), (2, 2));
        let rgba = rsb.to_rgba8_palette_solid();
        assert_eq!(&rgba[0..3], [255, 255, 255]);
        assert_eq!(&rgba[4..7], [0, 0, 0]);
        assert!((rgba[12] as i32 - 128).abs() <= 8, "{:?}", &rgba[12..16]);
    }

    #[test]
    fn the_setting_line_is_replaced_or_added() {
        assert_eq!(set_value("fov 90\nreticle_set default\n", "reticle_set", "Kenney"), "fov 90\nreticle_set Kenney\n");
        assert_eq!(set_value("fov 90\n", "reticle_set", "Kenney"), "fov 90\nreticle_set Kenney\n");
        assert_eq!(set_value("", "reticle_set", "Kenney"), "reticle_set Kenney\n");
        assert_eq!(set_value("reticle_sets x\n", "reticle_set", "K"), "reticle_sets x\nreticle_set K\n");
    }

    #[test]
    fn the_set_is_one_the_game_lists_and_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let png = tmp.path().join("crosshair-001.png");
        let mut bytes = Vec::new();
        {
            let mut enc = png_reader::Encoder::new(&mut bytes, 2, 1);
            enc.set_color(png_reader::ColorType::Rgba);
            enc.set_depth(png_reader::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[255, 255, 255, 255, 0, 0, 0, 0]).unwrap();
        }
        std::fs::write(&png, &bytes).unwrap();
        let install = tmp.path().join("game");
        write_set(&install, LIST, &png, 24.0, [0, 255, 0], false).unwrap();
        assert_eq!(crate::gamedata::reticle_sets(&install), [SET]);
        let data = install.join("rets").join(SET).join("data");
        assert!(data.join("texture").join("kenney_center.rsb").exists());
        assert!(install.join("rets").join(SET).join("preview.png").exists());
        assert_eq!(chosen_shape(&install).as_deref(), Some("crosshair-001.png"));
        let r = crate::reticle::read(&data.join("kit").join("reticules.txt")).unwrap();
        assert_eq!(crate::reticle::find(&r, "original cross").unwrap().center_color, [0, 255, 0]);
    }

    #[test]
    fn the_shapes_are_the_packs_pngs_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = shapes_dir(tmp.path());
        assert_eq!(dir, tmp.path().join("crosshairs").join("kenney"));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["crosshair-002.png", "crosshair-000.png", "License.txt"] {
            std::fs::write(dir.join(f), b"").unwrap();
        }
        let names: Vec<String> = shapes(&dir).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["crosshair-000.png", "crosshair-002.png"]);
        assert!(SIZES.iter().all(|(_, s)| *s > 0.0));
    }

    #[test]
    fn selected_and_focused_are_marked_apart_and_hover_marks_neither() {
        let m = tile_marks(true, false, false);
        assert!(m.selected && m.selected_label && !m.focus_ring);
        let m = tile_marks(false, true, false);
        assert!(!m.selected && !m.selected_label && m.focus_ring);
        let m = tile_marks(false, false, true);
        assert!(!m.selected && !m.focus_ring && m.hover);
        let m = tile_marks(true, true, true);
        assert!(m.selected_label && m.focus_ring, "a chosen set under the focus shows both");
        assert_eq!(tile_marks(false, false, false), TileMarks::default());
    }

    #[test]
    fn the_title_names_the_active_set() {
        assert_eq!(set_label("default"), "Stock");
        assert_eq!(set_label("Kenney"), "Kenney");
        assert_eq!(section_title("default"), "Crosshair: Stock");
        assert_eq!(section_title("Tactical"), "Crosshair: Tactical");
    }

    #[test]
    fn previews_grow_by_whole_steps_only() {
        assert_eq!(preview_scale([64.0, 64.0], [32, 32]), Some(2));
        assert_eq!(preview_scale([100.0, 70.0], [32, 32]), Some(2));
        assert_eq!(preview_scale([20.0, 20.0], [32, 32]), None);
        assert_eq!(preview_scale([64.0, 64.0], [0, 0]), None);
    }

    #[test]
    fn the_choice_is_kept_in_the_settings_file_and_the_shape_with_its_set() {
        let text = set_value("fov 90\n", "reticle_set", "Kenney");
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("rr.cfg");
        std::fs::write(&cfg, &text).unwrap();
        assert_eq!(crate::config::saved_value(&Ok(cfg.clone()), "reticle_set").as_deref(), Some("Kenney"));
        // choosing another set later replaces it
        std::fs::write(&cfg, set_value(&text, "reticle_set", "default")).unwrap();
        assert_eq!(crate::config::saved_value(&Ok(cfg.clone()), "reticle_set").as_deref(), Some("default"));
        // a name with spaces is quoted, as the game's console reads it, and read back whole
        std::fs::write(&cfg, set_value(&text, "reticle_set", "Black Ops - Large")).unwrap();
        assert!(std::fs::read_to_string(&cfg).unwrap().contains("reticle_set \"Black Ops - Large\"\n"));
        assert_eq!(crate::config::saved_value(&Ok(cfg.clone()), "reticle_set").as_deref(), Some("Black Ops - Large"));
        // the shape picked is kept beside its set
        assert_eq!(chosen_shape(tmp.path()), None);
        let set = tmp.path().join("rets").join(SET);
        std::fs::create_dir_all(&set).unwrap();
        std::fs::write(set.join("shape.txt"), "crosshair-003.png\n").unwrap();
        assert_eq!(chosen_shape(tmp.path()).as_deref(), Some("crosshair-003.png"));
    }

    #[test]
    fn a_set_is_written_whole_or_the_one_before_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let png = tiny_png(tmp.path());
        write_set(tmp.path(), MARKED, &png, 24.0, [255, 255, 255], false).unwrap();
        let set = tmp.path().join("rets").join(SET);
        let list = set.join("data/kit/reticules.txt");
        let before = std::fs::read(&list).unwrap();
        // Something in the way of one of the set's files (here its preview) makes that write fail
        std::fs::remove_file(set.join("preview.png")).unwrap();
        std::fs::create_dir_all(set.join("preview.png").join("in-the-way")).unwrap();
        match write_set(tmp.path(), MARKED, &png, 40.0, [255, 0, 0], true) {
            Err(_) => {
                assert_eq!(std::fs::read(&list).unwrap(), before, "the list of the failed write was put in");
                assert_eq!(chosen_markers(tmp.path()), Some(false));
            }
            Ok(()) => {
                assert!(set.join("preview.png").is_file(), "a set written whole has its preview");
                assert_ne!(std::fs::read(&list).unwrap(), before);
                assert_eq!(chosen_markers(tmp.path()), Some(true));
            }
        }
        let names: Vec<String> = std::fs::read_dir(tmp.path().join("rets")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        tidy(&tmp.path().join("rets"));
    }

    /// The set's folder and its list, written once with markers off
    fn a_set(root: &Path) -> (PathBuf, PathBuf, Vec<u8>) {
        let png = tiny_png(root);
        write_set(root, MARKED, &png, 24.0, [255, 255, 255], false).unwrap();
        let set = root.join("rets").join(SET);
        let list = set.join("data/kit/reticules.txt");
        let before = std::fs::read(&list).unwrap();
        (png, list, before)
    }

    /// Only the set and the launcher's work folder in `rets`, and nothing left in the work folder
    fn tidy(rets: &Path) {
        assert_eq!(entries(rets), [crate::gamedata::SET_WORK, SET], "something beside the set");
        assert_eq!(entries(&work_dir(rets)), Vec::<String>::new(), "work left in the work folder");
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        v.sort();
        v
    }

    #[cfg(unix)]
    #[test]
    fn the_new_set_is_written_in_the_folder_the_sets_are_in() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let (png, list, before) = a_set(&root);
        // The folder above `rets` cannot be written (as when `rets` is a folder of its own on another disk)
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
        let wrote = write_set(&root, MARKED, &png, 40.0, [255, 0, 0], true);
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        wrote.unwrap();
        assert_ne!(std::fs::read(&list).unwrap(), before);
        tidy(&root.join("rets"));
    }

    #[test]
    fn a_set_that_cannot_be_put_in_place_leaves_the_old_one() {
        let tmp = tempfile::tempdir().unwrap();
        let (png, list, before) = a_set(tmp.path());
        let fails = |from: &Path, to: &Path| if from.file_name().is_some_and(|n| n.to_string_lossy().contains(".part")) { Err(std::io::Error::other("no")) } else { std::fs::rename(from, to) };
        assert!(write_set_with(tmp.path(), MARKED, &png, 40.0, [255, 0, 0], true, &fails).is_err());
        assert_eq!(std::fs::read(&list).unwrap(), before);
        tidy(&tmp.path().join("rets"));
    }

    #[test]
    fn an_old_set_that_cannot_be_put_back_is_said_and_put_back_at_the_next_start() {
        let tmp = tempfile::tempdir().unwrap();
        let (png, list, before) = a_set(tmp.path());
        // The new set cannot take its place, and the old one cannot go back either
        let fails = |from: &Path, to: &Path| if to.ends_with(SET) { Err(std::io::Error::other("no")) } else { std::fs::rename(from, to) };
        let err = write_set_with(tmp.path(), MARKED, &png, 40.0, [255, 0, 0], true, &fails).unwrap_err();
        assert!(format!("{err:#}").contains("could not be put back"), "{err:#}");
        assert!(!list.exists());
        let said = recover_set(tmp.path());
        assert!(said.is_some());
        assert_eq!(std::fs::read(&list).unwrap(), before, "the old set is back");
        tidy(&tmp.path().join("rets"));
    }

    #[test]
    fn what_a_stopped_write_left_beside_a_whole_set_is_cleared_at_the_start() {
        let tmp = tempfile::tempdir().unwrap();
        let (_png, list, before) = a_set(tmp.path());
        let rets = tmp.path().join("rets");
        std::fs::create_dir_all(work_dir(&rets).join(format!("{SET}.part-1-0")).join("data")).unwrap();
        std::fs::create_dir_all(work_dir(&rets).join(format!("{SET}.old-1-0")).join("data")).unwrap();
        recover_set(tmp.path());
        tidy(&rets);
        assert_eq!(std::fs::read(&list).unwrap(), before);
    }

    /// The lock another launcher holds on the set while it changes it
    fn lock_of(root: &Path) -> PathBuf {
        work_dir(&root.join("rets")).join(format!("{SET}.lock"))
    }

    #[test]
    fn a_set_another_launcher_is_changing_is_not_written_over() {
        let tmp = tempfile::tempdir().unwrap();
        let (png, list, before) = a_set(tmp.path());
        std::fs::write(lock_of(tmp.path()), b"").unwrap();
        assert!(write_set(tmp.path(), MARKED, &png, 40.0, [255, 0, 0], true).is_err(), "the set was written while another launcher held it");
        assert_eq!(std::fs::read(&list).unwrap(), before);
        assert!(lock_of(tmp.path()).exists(), "the other launcher's lock was taken away");
    }

    #[test]
    fn the_start_leaves_alone_what_a_launcher_still_at_work_has_beside_the_set() {
        let tmp = tempfile::tempdir().unwrap();
        let (_png, list, before) = a_set(tmp.path());
        let rets = tmp.path().join("rets");
        // Another launcher has moved the old set aside and is about to put its new one in
        let old = work_dir(&rets).join(format!("{SET}.old-9-0"));
        std::fs::rename(rets.join(SET), &old).unwrap();
        let staged = work_dir(&rets).join(format!("{SET}.part-9-0"));
        std::fs::create_dir_all(staged.join("data")).unwrap();
        std::fs::write(lock_of(tmp.path()), b"").unwrap();
        recover_set(tmp.path());
        assert!(old.exists() && staged.exists(), "the start took what the other launcher is working with");
        assert!(!rets.join(SET).exists(), "the start put an old set in the other launcher's way");
        // Its lock gone (it ended), the next start puts the set right
        std::fs::remove_file(lock_of(tmp.path())).unwrap();
        recover_set(tmp.path());
        assert_eq!(std::fs::read(&list).unwrap(), before);
        tidy(&rets);
    }

    #[test]
    fn a_lock_left_by_a_launcher_that_stopped_long_ago_does_not_hold_the_set() {
        let tmp = tempfile::tempdir().unwrap();
        let (png, list, before) = a_set(tmp.path());
        let rets = tmp.path().join("rets");
        let old = work_dir(&rets).join(format!("{SET}.old-9-0"));
        std::fs::rename(rets.join(SET), &old).unwrap();
        let lock = std::fs::File::create(lock_of(tmp.path())).unwrap();
        lock.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 3600)).unwrap();
        drop(lock);
        assert!(recover_set(tmp.path()).is_some());
        assert_eq!(std::fs::read(&list).unwrap(), before, "the set was not put back");
        tidy(&rets);
        // And a write is not held up by one either
        let lock = std::fs::File::create(lock_of(tmp.path())).unwrap();
        lock.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(24 * 3600)).unwrap();
        drop(lock);
        write_set(tmp.path(), MARKED, &png, 40.0, [255, 0, 0], true).unwrap();
        tidy(&rets);
    }

    #[test]
    fn a_user_set_named_like_the_old_lock_does_not_hold_up_a_change_of_the_set() {
        let tmp = tempfile::tempdir().unwrap();
        let (png, list, before) = a_set(tmp.path());
        let rets = tmp.path().join("rets");
        std::fs::create_dir_all(rets.join(format!(".{SET}.lock")).join("data")).unwrap();
        write_set(tmp.path(), MARKED, &png, 40.0, [255, 0, 0], true).unwrap();
        assert_ne!(std::fs::read(&list).unwrap(), before);
        assert!(rets.join(format!(".{SET}.lock")).join("data").is_dir(), "the user's set was touched");
    }

    #[test]
    fn a_lock_path_that_is_not_a_file_is_said_as_such_not_as_another_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        let (png, list, before) = a_set(tmp.path());
        let lock = tmp.path().join("rets/.launcher-work").join(format!("{SET}.lock"));
        std::fs::create_dir_all(&lock).unwrap();
        let err = format!("{:#}", write_set(tmp.path(), MARKED, &png, 40.0, [255, 0, 0], true).expect_err("a folder in the lock's place was taken for a lock"));
        assert!(!err.contains("another launcher"), "{err}");
        assert!(err.contains("not a file"), "{err}");
        assert_eq!(std::fs::read(&list).unwrap(), before);
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn families_group_by_the_folder_names_left_part() {
        let sets = names(&["Black Ops - Large", "Black Ops - Original", "Dot - Cyan", "Lonely", "Rogue Spear - Original", "Rogue Spear - Small", "Rogue Spear - Small Black-White", "Rogue Spear - Small Blue-Green", "Rogue Spear - Small Green-Orange", "Rogue Spear - Small Yellow-Red"]);
        let f = families(&sets);
        let rows: Vec<(&str, usize)> = f.iter().map(|f| (f.name.as_str(), f.variants.len())).collect();
        assert_eq!(rows, [("Black Ops", 2), ("Dot", 1), ("Lonely", 1), ("Rogue Spear", 6)]);
        assert_eq!(f[0].variants[1], ("Original".to_string(), "Black Ops - Original".to_string()));
        // A name with no dash is its own row: the row is the choice, it has no chip
        assert_eq!(f[2].variants, [(String::new(), "Lonely".to_string())]);
        assert!(!f[2].chips() && f[0].chips());
        // Only consecutive folders join: a family split by another is two rows
        let f = families(&names(&["A - 1", "B - 1", "A - 2"]));
        assert_eq!(f.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["A", "B", "A"]);
    }

    #[test]
    fn a_sets_category_follows_its_name() {
        assert_eq!(category("default"), Category::Stock);
        assert_eq!(category(SET), Category::Kenney);
        assert_eq!(category(CUSTOM_SET), Category::Custom);
        assert_eq!(category("Dot - Red"), Category::BlackOps);
        assert_eq!(CATEGORIES.map(Category::word), ["STOCK", "BLACK OPS", "KENNEY", "CUSTOM"]);
    }

    #[test]
    fn the_active_line_names_the_set_the_reticle_tool_copied_last() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(active_line(dir.path()), None);
        std::fs::create_dir_all(dir.path().join("rets")).unwrap();
        std::fs::write(dir.path().join("rets").join(".active"), "Black Ops - Original\r\n").unwrap();
        assert_eq!(active_line(dir.path()).as_deref(), Some("Black Ops - Original"));
        std::fs::write(dir.path().join("rets").join(".active"), "\n").unwrap();
        assert_eq!(active_line(dir.path()), None);
    }

    fn sight(name: &str, style: crate::reticle::Style, cw: f32, ml: f32) -> crate::reticle::Reticle {
        crate::reticle::Reticle {
            name: name.into(), style, marker_width: 1.0, marker_length: ml, center_width: cw, center_length: cw,
            marker_color: [153, 0, 0], center_color: [73, 0, 0], marker_texture: "reticule.bmp".into(), center_texture: "c.bmp".into(),
            text_color: [0; 3], text_offset: [0.0; 2],
        }
    }

    #[test]
    fn every_sight_has_its_weapons() {
        use crate::reticle::Style;
        let list = [sight("original cross", Style::Cross, 8.0, 10.0), sight("sniper sight", Style::Cross, 48.0, 16.0), sight("grenade", Style::Cross, 10.0, 0.0), sight("binocular", Style::RangeFinder, 200.0, 0.0)];
        let weapons = [("original cross", "MP5/10"), ("sniper sight", "PSG1"), ("original cross", "MP5K"), ("original cross", "UMP45")];
        let each = sight_weapons(&list, &weapons.map(|(r, n)| (r.to_string(), n.to_string())));
        assert_eq!(each[0], ["MP5/10", "MP5K", "UMP45"]);
        assert_eq!(each[1], ["PSG1"]);
        assert_eq!(weapon_line(&list[0], &each[0]), "MP5/10 +2");
        assert_eq!(weapon_line(&list[1], &each[1]), "PSG1");
        assert_eq!(weapon_line(&list[2], &each[2]), "Grenades");
        assert_eq!(weapon_line(&list[3], &each[3]), "Binoculars");
    }

    #[test]
    fn tile_scale_is_one_or_the_smallest_whole_step_that_fits() {
        use crate::reticle::Style;
        // An 8-unit centre at 2.25 reaches 18 px each way: 36 + 8 fits a 100 px well
        assert_eq!(tile_scale(&sight("a", Style::Cross, 8.0, 10.0), 2.25, 1.0, 100.0), 1);
        // A 48-unit scope reaches 108 px each way: 224 needs 1:3
        assert_eq!(tile_scale(&sight("s", Style::Cross, 48.0, 16.0), 2.25, 1.0, 100.0), 3);
        // The arms past the centre count: spread 40 + 10 x 2.25 = 62.5 each way, 133 needs 1:2
        assert_eq!(tile_scale(&sight("m", Style::Cross, 4.0, 10.0), 2.25, 40.0, 100.0), 2);
    }

    #[test]
    fn the_spread_at_rest_is_the_engines_own() {
        use crate::sim::aim::{self, Handling, Pace, MP5K, PLAYER_SKILL};
        let angle = aim::settled(&MP5K, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Stopped, false, false);
        let want = angle.tan() / crate::fov::half_view_tan(90.0) * 1080.0 / 2.0;
        assert!((rest_spread(&MP5K, 90.0, 1080.0) - want).abs() < 1e-4);
        assert!(rest_spread(&MP5K, 90.0, 2160.0) > rest_spread(&MP5K, 90.0, 1080.0), "a taller window opens it more pixels");
    }

    #[test]
    fn the_stage_draws_what_rr_draws() {
        use crate::reticle::Style;
        // rr draws each part at the middle plus its corners, y up; the stage paints y down from its centre
        let r = sight("original cross", Style::Cross, 8.0, 10.0);
        let parts = r.original_parts(3.0, 2.25);
        let (centre, arms) = screen_rects(&parts, [500.0, 300.0]);
        let c = parts.center;
        assert_eq!(centre, [500.0 + c[0], 300.0 - c[3], 500.0 + c[2], 300.0 - c[1]]);
        assert_eq!(arms.len(), 4);
        for (a, p) in arms.iter().zip(parts.arms) {
            assert_eq!(*a, [500.0 + p[0], 300.0 - p[3], 500.0 + p[2], 300.0 - p[1]]);
        }
        // A sight with no arms (the grenade marker) has none to paint
        assert!(screen_rects(&sight("g", Style::Cross, 10.0, 0.0).original_parts(3.0, 2.25), [0.0, 0.0]).1.is_empty());
    }

    /// Two sights of different own sizes (the R6 reticle's 8, the sniper's 48) and the binoculars
    const OWN: &str = "3\t\t// Number of reticules\n\"original cross\"\t\"R6 Reticule\"\n\"sniper sight\"\t\"Sniper Reticule\"\n\"binocular\"\t\"Binocular\"\n\n\"OriginalR6\"\t\t// Style\n\"original cross\"\t// Name\n1.0\t\t\t// Marker Width\n10.0\t\t\t// Marker Length\n8.0\t\t\t// Center Width\n8.0\t\t\t// Center Length\n153 0 0\t\t\t// Marker Color( red, green, blue )\n73 0 0\t\t\t// Center Color( red, green, blue )\n\"reticule.bmp\"\t\t// Marker Texture\n\"reticuleCenter.bmp\"\t// Center Texture\n\n\"OriginalR6\"\t\t// Style\n\"sniper sight\"\t// Name\n1.0\t\t\t// Marker Width\n16.0\t\t\t// Marker Length\n48.0\t\t\t// Center Width\n48.0\t\t\t// Center Length\n153 0 0\t\t\t// Marker Color( red, green, blue )\n73 0 0\t\t\t// Center Color( red, green, blue )\n\"reticule.bmp\"\t\t// Marker Texture\n\"reticuleCenter_scope02.bmp\"\t// Center Texture\n\n\"RangeFinder\"\t\t// Style\n\"binocular\"\t\t// Name\n200.0\t\t\t// Center Width\n100.0\t\t\t// Center Length\n153 0 0\t\t\t// Center Color( red, green, blue )\n255 0 0\t\t\t// Text Color( red, green, blue )\n-7.0\t80.0\t\t// Text Offset\n\"reticuleCenter_binoc.bmp\"\t// Center Texture\n";

    fn full_square() -> super::super::kenney::Shape {
        super::super::kenney::Shape { name: "crosshair-999".into(), family: super::super::kenney::Fam::Lines, polys: vec![vec![[0.0, 0.0], [64.0, 0.0], [64.0, 64.0], [0.0, 64.0]]] }
    }

    fn look(own_size: bool, outline: bool) -> Look {
        Look { size: 24.0, colour: [0, 255, 255], outline, own_size, markers: true }
    }

    #[test]
    fn rr_reads_back_what_we_wrote() {
        let (w, h) = (3u32, 2u32);
        let rgba: Vec<u8> = vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 1, 10, 20, 30, 0, 0, 0, 0, 255, 200, 100, 50, 77];
        let tmp = tempfile::tempdir().unwrap();
        let name = "kenney_0.tga";
        let file = tmp.path().join(&crate::reticle::picture_files(name)[0]);
        std::fs::write(&file, rsb_8888(w, h, &rgba)).unwrap();
        let tex = crate::rsb::read(&file).unwrap();
        assert_eq!((tex.width, tex.height), (w, h));
        assert_eq!(crate::reticle::picture_pixels(name, &tex.to_rgba8()), rgba);
    }

    #[test]
    fn a_shape_fills_each_sights_own_box() {
        let bake = Bake { scale: 2.25, outline: 1.0 };
        let (text, pics) = kenney_set_files(OWN, &full_square(), &look(true, false), bake);
        let list = crate::reticle::parse(&text).unwrap();
        let (cross, sniper) = (crate::reticle::find(&list, "original cross").unwrap(), crate::reticle::find(&list, "sniper sight").unwrap());
        // Medium keeps each sight's own box; the picture keeps its own colours (white centre colour)
        assert_eq!((cross.center_width, sniper.center_width), (8.0, 48.0));
        assert_eq!(cross.center_color, [255, 255, 255]);
        assert_eq!(cross.marker_color, [0, 255, 255]);
        assert_ne!(cross.center_texture, sniper.center_texture);
        let pic = |name: &str| pics.iter().find(|p| p.file == name).unwrap();
        let (a, b) = (pic(&cross.center_texture), pic(&sniper.center_texture));
        assert_eq!((a.w, a.h, b.w, b.h), (36, 36, 216, 216));
        // The shape reaches every edge of its picture
        for p in [a, b] {
            let alpha = |x: u32, y: u32| p.rgba[((y * p.w + x) * 4 + 3) as usize];
            assert_eq!([alpha(0, 0), alpha(p.w - 1, 0), alpha(0, p.h - 1), alpha(p.w - 1, p.h - 1)], [255; 4]);
            assert_eq!(&p.rgba[0..3], [0, 255, 255]);
        }
        // The binoculars keep their own picture
        assert_eq!(crate::reticle::find(&list, "binocular").unwrap().center_texture, "reticuleCenter_binoc.bmp");
        assert_eq!(pics.len(), 2);
        // Large is 4/3 of each own size; with each sight's own size off, every sight is the one size
        let (text, _) = kenney_set_files(OWN, &full_square(), &Look { size: 32.0, ..look(true, false) }, bake);
        let list = crate::reticle::parse(&text).unwrap();
        assert!((crate::reticle::find(&list, "sniper sight").unwrap().center_width - 64.0).abs() < 1e-3);
        let (text, pics) = kenney_set_files(OWN, &full_square(), &look(false, false), bake);
        let list = crate::reticle::parse(&text).unwrap();
        assert_eq!((crate::reticle::find(&list, "original cross").unwrap().center_width, crate::reticle::find(&list, "sniper sight").unwrap().center_width), (24.0, 24.0));
        assert!(pics.iter().all(|p| (p.w, p.h) == (108, 108)));
        // With the outline, the edge is the outline's black (the middle of the left edge; the corners are rounded)
        let (_, pics) = kenney_set_files(OWN, &full_square(), &look(true, true), bake);
        let mid = (pics[0].h / 2 * pics[0].w * 4) as usize;
        assert_eq!(&pics[0].rgba[mid..mid + 4], [0, 0, 0, 255]);
    }

    #[test]
    fn the_vector_set_is_written_and_baked_again_when_the_window_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let bake = Bake { scale: 2.25, outline: 1.0 };
        assert!(!needs_bake(tmp.path(), bake), "no Kenney set: nothing to bake");
        write_vector_set(tmp.path(), OWN, &full_square(), &look(true, true), bake).unwrap();
        let data = tmp.path().join("rets").join(SET).join("data");
        let list = crate::reticle::read(&data.join("kit").join("reticules.txt")).unwrap();
        let name = &crate::reticle::find(&list, "original cross").unwrap().center_texture;
        let file = data.join("texture").join(&crate::reticle::picture_files(name)[0]);
        let tex = crate::rsb::read(&file).unwrap();
        assert_eq!((tex.width, tex.height), (36, 36));
        assert_eq!(chosen_shape(tmp.path()).as_deref(), Some("crosshair-999"));
        assert_eq!(chosen_markers(tmp.path()), Some(true));
        assert_eq!(kept_look(tmp.path()), Some(look(true, true)));
        assert!(!needs_bake(tmp.path(), bake));
        assert!(needs_bake(tmp.path(), Bake { scale: 3.0, outline: 1.0 }), "a taller window or a larger HUD");
        assert!(needs_bake(tmp.path(), Bake { scale: 2.25, outline: 2.0 }));
        // A set made from a PNG has no look to bake again
        let png = tmp.path().join("shape.png");
        let mut bytes = Vec::new();
        let mut enc = png_reader::Encoder::new(&mut bytes, 2, 2);
        enc.set_color(png_reader::ColorType::Rgba);
        enc.set_depth(png_reader::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&[255; 16]).unwrap();
        std::fs::write(&png, bytes).unwrap();
        write_set(tmp.path(), OWN, &png, 24.0, [255, 255, 255], true).unwrap();
        assert_eq!(kept_look(tmp.path()), None);
        assert!(!needs_bake(tmp.path(), Bake { scale: 3.0, outline: 1.0 }));
    }

    /// A list of one OriginalR6 sight with these marker and centre colours
    fn coloured(marker: [u8; 3], centre: [u8; 3]) -> String {
        format!("1\n\"original cross\"\t\"R6 Reticule\"\n\n\"OriginalR6\"\n\"original cross\"\n1.0\n10.0\n8.0\n8.0\n{} {} {}\n{} {} {}\n\"reticule.bmp\"\n\"reticuleCenter.bmp\"\n", marker[0], marker[1], marker[2], centre[0], centre[1], centre[2])
    }

    #[test]
    fn the_palette_is_stock_then_the_black_ops_sets_single_colours_then_orange() {
        // Stock: the colour its sights use most (the install's list gives 153 0 0 to six of its colours, 73 0 0 to five)
        let stock = OWN.replace("73 0 0", "73 0 0").to_string();
        let sets = vec![
            ("Dot - Cyan".to_string(), coloured([0, 255, 255], [0, 255, 255])),
            ("Rogue Spear - Small Blue-Green".to_string(), coloured([0, 0, 255], [0, 255, 0])),
            ("Dot - Red".to_string(), coloured([255, 0, 0], [255, 0, 0])),
            ("Diamond - Red".to_string(), coloured([255, 0, 0], [255, 0, 0])),
            ("Cross Markers - Large Green".to_string(), coloured([0, 238, 34], [0, 238, 34])),
            ("Dot - Green".to_string(), coloured([0, 255, 0], [0, 255, 0])),
        ];
        let p = palette(&stock, &sets);
        let words: Vec<&str> = p.iter().map(|(w, _)| w.as_str()).collect();
        // Two-colour sets are left out; a colour or a word once only; orange at the end when no set gave one
        assert_eq!(words, ["STOCK", "CYAN", "RED", "GREEN", "ORANGE"]);
        assert_eq!(p[0].1, [153, 0, 0]);
        assert_eq!(p[3].1, [0, 238, 34]);
        // A set's orange is the orange
        let with = vec![("Cross Markers - Small Orange".to_string(), coloured([255, 128, 0], [255, 128, 0]))];
        let p = palette(&stock, &with);
        assert_eq!(p.iter().map(|(w, c)| (w.as_str(), *c)).collect::<Vec<_>>(), [("STOCK", [153, 0, 0]), ("ORANGE", [255, 128, 0])]);
        // No list at all: orange alone
        assert_eq!(palette("", &[]).len(), 1);
    }

    fn lime() -> custom::Model {
        custom::Model { colour: [160, 255, 0], ..custom::Model::default() }
    }

    #[test]
    fn the_custom_set_bakes_each_sight_and_its_moving_lines() {
        let bake = Bake { scale: 2.25, outline: 1.0 };
        let (text, pics) = custom_set_files(OWN, &lime(), bake);
        let list = crate::reticle::parse(&text).unwrap();
        let (cross, sniper) = (crate::reticle::find(&list, "original cross").unwrap(), crate::reticle::find(&list, "sniper sight").unwrap());
        assert_eq!(cross.center_color, [255, 255, 255], "the pictures keep their colours");
        // The moving lines are the list's arms: their thickness, their length (each sight its own: the sniper's is 6 x)
        assert_eq!((cross.marker_width, cross.marker_length, cross.marker_color), (1.0, 4.0, [160, 255, 0]));
        assert_eq!(sniper.marker_length, 24.0);
        assert_eq!(cross.marker_texture, ARM);
        let pic = |n: &str| pics.iter().find(|p| p.file == n).unwrap();
        let arm = pic(ARM);
        assert!(arm.rgba.chunks_exact(4).all(|p| p == [255, 255, 255, 255]), "solid, its alpha the opacity");
        let (a, b) = (pic(&cross.center_texture), pic(&sniper.center_texture));
        assert!(b.w > 4 * a.w, "the sniper's own box is six times the R6 reticle's");
        // The middle is the dot in the colour; the end of an inner line is outlined in black
        let at = |p: &Picture, x: u32, y: u32| p.rgba[((y * p.w + x) * 4) as usize..((y * p.w + x) * 4 + 4) as usize].to_vec();
        assert_eq!(at(a, a.w / 2, a.h / 2), [160, 255, 0, 255]);
        assert_eq!(at(a, 0, 0)[3], 0, "the corner is clear");
        let mid = a.h / 2;
        let lit: Vec<u32> = (0..a.w).filter(|&x| at(a, x, mid)[3] > 0).collect();
        assert_eq!(at(a, *lit.last().unwrap(), mid), [0, 0, 0, 255], "the outline's black at the line's end");
        // The binoculars keep theirs; with the moving lines off there are no arms
        assert_eq!(crate::reticle::find(&list, "binocular").unwrap().center_texture, "reticuleCenter_binoc.bmp");
        let off = custom::Model { moving: custom::Lines { on: false, ..lime().moving }, ..lime() };
        let (text, _) = custom_set_files(OWN, &off, bake);
        let cross = crate::reticle::parse(&text).unwrap().into_iter().next().unwrap();
        assert_eq!((cross.marker_width, cross.marker_length), (0.0, 0.0));
        // Each sight its own size off: every sight as the R6 reticle
        let same = custom::Model { own_size: false, ..lime() };
        let (text, _) = custom_set_files(OWN, &same, bake);
        let l = crate::reticle::parse(&text).unwrap();
        assert_eq!(l[0].center_width, l[1].center_width);
    }

    #[test]
    fn the_custom_set_is_written_beside_the_kenney_set_and_baked_again() {
        let tmp = tempfile::tempdir().unwrap();
        let bake = Bake { scale: 2.25, outline: 1.0 };
        write_custom_set(tmp.path(), OWN, &lime(), bake).unwrap();
        let data = tmp.path().join("rets").join(CUSTOM_SET).join("data");
        let list = crate::reticle::read(&data.join("kit").join("reticules.txt")).unwrap();
        let file = data.join("texture").join(&crate::reticle::picture_files(&list[0].center_texture)[0]);
        assert!(crate::rsb::read(&file).is_ok());
        assert!(data.join("texture").join(&crate::reticle::picture_files(ARM)[0]).exists());
        assert_eq!(kept_custom(tmp.path()), Some(lime()));
        assert!(!needs_custom_bake(tmp.path(), bake));
        assert!(needs_custom_bake(tmp.path(), Bake { scale: 3.0, outline: 1.0 }));
        // The Kenney set is a set of its own
        assert!(!tmp.path().join("rets").join(SET).exists());
        write_vector_set(tmp.path(), OWN, &full_square(), &look(true, true), bake).unwrap();
        assert_eq!(kept_custom(tmp.path()), Some(lime()));
    }
}
