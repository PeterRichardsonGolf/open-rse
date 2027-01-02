//! The reticles (`data/kit/reticules.txt`): each weapon names one, and the file gives its four
//! marker arms, which open with the weapon's spread, and the centre picture they stand round.
//!
//! The file is text with `//` comments, whose values come in a fixed order. It starts with how
//! many reticles there are and a line of two names for each (the one a weapon's file uses and
//! the one the planning screen shows). Each reticle follows in that order, its style first:
//! `OriginalR6` has a marker's width and length, the centre's width and length (all in units of
//! the 640x480 picture), the marker's colour and the centre's as three numbers each, and the two
//! textures' file names (the pictures are in `data/texture` with the extension `.rsb`);
//! `RangeFinder` (the binoculars) has the centre's size, two colours, the offset of its text and
//! the one texture. The binoculars' picture reaches its width and its length either way from the
//! middle (twice them across), and under it the range to what the view's middle rests on is
//! written in tenths of a metre ("12.3m"), or "----" from a kilometre on.

use anyhow::{Context, Result, bail};

#[derive(Clone, Debug, PartialEq)]
pub struct Reticle {
    /// The name a weapon's file gives it, in lowercase
    pub name: String,
    pub style: Style,
    /// Of each of the four marker arms, in units
    pub marker_width: f32,
    pub marker_length: f32,
    /// Of the picture in the middle, in units
    pub center_width: f32,
    pub center_length: f32,
    pub marker_color: [u8; 3],
    pub center_color: [u8; 3],
    /// The pictures' file names as the list gives them (`reticule.bmp`); the files are `.rsb`
    pub marker_texture: String,
    pub center_texture: String,
    /// A range finder's text: its colour, and where it starts from the middle, in units, right and
    /// down
    pub text_color: [u8; 3],
    pub text_offset: [f32; 2],
}

/// The range from which a range finder shows no figure, in centimetres (a kilometre)
pub const RANGE_FINDER_LIMIT: f32 = 100_000.0;

/// What a range finder writes for a range in centimetres: tenths of a metre, or dashes when
/// nothing is within its limit
pub fn range_text(range: Option<f32>) -> String {
    match range.filter(|r| *r < RANGE_FINDER_LIMIT) {
        Some(r) => format!("{:.1}m", r * 0.01),
        None => "----".to_string(),
    }
}

/// Where a range finder's figure starts in a picture `view` pixels large: its left edge this far
/// right of the middle and its top this far below it, from the file's offset
pub fn text_place(view: [f32; 2], offset: [f32; 2]) -> [f32; 2] {
    [offset[0] * view[0] / 640.0, offset[1] * view[1] / 480.0]
}

/// How a crosshair looks in one picture of its blink
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flicker {
    Plain,
    /// Its colours twice over (`bright`)
    Bright,
    /// No crosshair at all in this picture
    Hidden,
}

/// The length of a step of the blink, in seconds
const BLINK_STEP: f32 = 0.05;
/// The blink ends with the step past this one; of those before it, each odd one hides the crosshair for a picture
const BLINK_LAST: u8 = 10;

/// The blink of a crosshair whose spread has closed, once for each closing
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blink {
    running: bool,
    done: bool,
    time: f32,
    count: u8,
}

impl Blink {
    /// One picture of the view: `left` of the spread's closing (`Sim::spread_left`, 0 closed), and the `dt` seconds the
    /// world moved on by since the last picture
    pub fn step(&mut self, left: f32, dt: f32) -> Flicker {
        if left > 0.0 {
            *self = Blink::default();
            return Flicker::Plain;
        }
        if !self.running {
            // Starts now, with this picture still plain
            self.running = !self.done;
            return Flicker::Plain;
        }
        let mut stepped = false;
        self.time += dt;
        // One step a picture however long the picture was; none in a picture the world stood still in
        if dt > 0.0 && self.time > BLINK_STEP {
            self.time -= BLINK_STEP;
            self.count += 1;
            stepped = true;
            if self.count > BLINK_LAST {
                (self.running, self.done) = (false, true);
            }
        }
        if stepped && self.count % 2 == 1 && self.count < BLINK_LAST { Flicker::Hidden } else { Flicker::Bright }
    }
}

/// What is left of the spread's closing as the eye can tell: `left` of it by the clock, and while the spread (radians,
/// `Sim::spread_closing`) still draws a pixel or more off where it closes to, some, however little. The view is `view_h`
/// pixels high and its half angle's tangent `half_tan`
pub fn left_seen(left: f32, angles: [f32; 2], half_tan: f32, view_h: f32) -> f32 {
    let [now, to] = angles.map(|a| a.tan() / half_tan * view_h / 2.0);
    if left > 0.0 || (now - to).abs() < 1.0 { left } else { f32::MIN_POSITIVE }
}

/// A colour in the bright part of the blink
pub fn bright(colour: [f32; 3]) -> [f32; 3] {
    colour.map(|c| (c * 2.0).min(1.0))
}

/// Whether a crosshair blinks: not a range finder, and not with a set the launcher made (`own_design`: the one chosen with
/// `reticle_set`)
pub fn blinks(style: Style, own_design: bool) -> bool {
    style == Style::Cross && !own_design
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Arms round a picture
    Cross,
    /// The binoculars' picture, with no arms
    RangeFinder,
}

/// Where a reticle's parts go, in pixels from the middle of the view (right and up positive)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parts {
    /// The four arms as `[left, bottom, right, top]`: left, right, down and up
    pub arms: [[f32; 4]; 4],
    /// The centre picture, as `[left, bottom, right, top]`
    pub center: [f32; 4],
}

impl Reticle {
    /// Where its parts go as the original draws them: the centre picture reaches its whole width
    /// and length out from the middle (twice them across), for the crosses and the range finder
    /// alike, and the arms start at the spread itself. Ours: how thick an arm is drawn (the marker's
    /// width across) and that it is never thinner than a pixel.
    pub fn original_parts(&self, spread: f32, scale: f32) -> Parts {
        let (cw, cl) = (self.center_width * scale, self.center_length * scale);
        let width = (self.marker_width * scale).max(1.0) / 2.0;
        let (a, b) = (spread, spread + self.marker_length * scale);
        let arms = if self.marker_length > 0.0 && self.style == Style::Cross {
            [[-b, -width, -a, width], [a, -width, b, width], [-width, -b, width, -a], [-width, a, width, b]]
        } else {
            [[0.0; 4]; 4]
        };
        Parts { arms, center: [-cw, -cl, cw, cl] }
    }
}

/// What the launcher's own sets say of a sight beside the list (`kit/reticules-rr.txt`), which has no place for it:
/// how its moving lines stand off the spread and their outline, and the pieces its centre picture comes apart in
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Extras {
    /// The sight's name as in the list, in lowercase
    pub name: String,
    /// Units the arms start past the spread
    pub gap: f32,
    /// Units of black round each arm; 0: none
    pub outline: f32,
    pub pieces: Vec<Piece>,
}

/// A part of a sight's centre picture with a picture of its own
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub picture: String,
    /// Where it is at rest, in units from the middle, as `[left, bottom, right, top]`
    pub rest: [f32; 4],
    /// Which way it goes as the spread opens (right and up positive), a unit long; `[0, 0]` for a part that stays
    pub out: [f32; 2],
}

/// The file of `Extras` in a reticle set, beside its list
pub const EXTRAS_FILE: &str = "kit/reticules-rr.txt";

/// The values of the `crosshair_bloom` setting: a fixed centre and moving markers, or the crosshair's own
/// pieces moving out
pub const BLOOMS: [&str; 2] = ["markers", "split"];
/// `BLOOMS`' split
pub const BLOOM_SPLIT: usize = 1;

/// The sights of an extras file: `sight "name"`, then its lines `arms <gap> <outline>` and `piece "picture" <left>
/// <bottom> <right> <top> <out x> <out y>`. A sight with a line of these that cannot be read has none of it; lines of
/// other words are left out
pub fn parse_extras(text: &str) -> Vec<Extras> {
    let mut out: Vec<Option<Extras>> = Vec::new();
    for line in text.lines() {
        let w = words(line);
        let Some((what, rest)) = w.split_first() else { continue };
        if what == "sight" {
            out.push(rest.first().map(|name| Extras { name: name.to_ascii_lowercase(), ..Extras::default() }));
            continue;
        }
        let Some(open) = out.last_mut() else { continue };
        let read = open.take().and_then(|mut e| {
            let numbers = |w: &[String]| w.iter().map(|v| v.parse::<f32>().ok().filter(|v| v.is_finite())).collect::<Option<Vec<f32>>>();
            match what.as_str() {
                "arms" => {
                    let n = numbers(rest)?;
                    let [gap, outline] = n[..] else { return None };
                    (e.gap, e.outline) = (gap, outline);
                    (gap >= 0.0 && outline >= 0.0).then_some(e)
                }
                "piece" => {
                    let (picture, n) = rest.split_first()?;
                    let [l, b, r, t, x, y] = numbers(n)?[..] else { return None };
                    e.pieces.push(Piece { picture: picture.clone(), rest: [l, b, r, t], out: [x, y] });
                    (l < r && b < t).then_some(e)
                }
                _ => Some(e),
            }
        });
        *open = read;
    }
    out.into_iter().flatten().collect()
}

/// The text `parse_extras` reads
pub fn extras_text(all: &[Extras]) -> String {
    let mut out = String::from("// What the launcher's crosshair adds to the list beside this file\n");
    for e in all {
        out.push_str(&format!("sight \"{}\"\narms {} {}\n", e.name, e.gap, e.outline));
        for p in &e.pieces {
            let ([l, b, r, t], [x, y]) = (p.rest, p.out);
            out.push_str(&format!("piece \"{}\" {l} {b} {r} {t} {x} {y}\n", p.picture));
        }
    }
    out
}

/// Where a sight's parts go, in pixels from the middle of the view (right and up positive): what the game's HUD draws
/// and the launcher shows
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The whole centre picture; none while its pieces are drawn in its place
    pub center: Option<[f32; 4]>,
    /// The pieces' places, in `Extras::pieces`' order
    pub pieces: Vec<[f32; 4]>,
    /// As `Parts::arms`
    pub arms: [[f32; 4]; 4],
    /// The black round the arms: four strips for each
    pub rims: Option<[[f32; 4]; 16]>,
}

/// A gun's spread `now` and `rest` (radians, `Sim::spread_and_rest`) in a view `view_h` pixels high whose half angle's
/// tangent is `half_tan`: the pixels the arms start at, and how many of them are more than at rest, never under 0
pub fn spread_and_opening([now, rest]: [f32; 2], half_tan: f32, view_h: f32) -> [f32; 2] {
    let [spread, still] = [now, rest].map(|a| a.tan() / half_tan * view_h / 2.0);
    [spread, (spread - still).max(0.0)]
}

impl Reticle {
    /// Where the sight's parts go at a spread of `spread` pixels, `opening` of them more than the gun has at rest. With no
    /// extras: `original_parts`. With `split` and pieces, each piece goes out by the opening; at rest the whole
    /// picture is drawn
    pub fn layout(&self, extras: Option<&Extras>, split: bool, spread: f32, opening: f32, scale: f32) -> Layout {
        let gap = extras.map_or(0.0, |e| e.gap * scale);
        let parts = self.original_parts(spread + gap, scale);
        let pieces = match extras {
            Some(e) if split && opening > 0.0 => e.pieces.iter().map(|p| {
                let ([l, b, r, t], x, y) = (p.rest.map(|v| v * scale), p.out[0] * opening, p.out[1] * opening);
                [l + x, b + y, r + x, t + y]
            }).collect(),
            _ => Vec::new(),
        };
        let outline = extras.map_or(0.0, |e| e.outline * scale);
        let armed = parts.arms.iter().any(|a| a[2] > a[0] && a[3] > a[1]);
        let rims = (outline > 0.0 && armed).then(|| {
            let mut rims = [[0.0; 4]; 16];
            for (four, [l, b, r, t]) in rims.chunks_exact_mut(4).zip(parts.arms) {
                let o = outline;
                four.copy_from_slice(&[[l - o, t, r + o, t + o], [l - o, b - o, r + o, b], [l - o, b, l, t], [r, b, r + o, t]]);
            }
            rims
        });
        Layout { center: pieces.is_empty().then_some(parts.center), pieces, arms: parts.arms, rims }
    }
}

/// The text without its `//` comments, in words, a quoted one being a single word without its
/// quotes
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim();
        while !rest.is_empty() {
            if rest.starts_with("//") {
                break;
            }
            if let Some(quoted) = rest.strip_prefix('"') {
                let end = quoted.find('"').unwrap_or(quoted.len());
                out.push(quoted[..end].to_string());
                rest = quoted.get(end + 1..).unwrap_or("").trim_start();
            } else {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                out.push(rest[..end].to_string());
                rest = rest[end..].trim_start();
            }
        }
    }
    out
}

pub fn read(path: &std::path::Path) -> Result<Vec<Reticle>> {
    let bytes = crate::gamedata::read(path).with_context(|| format!("could not read {}", path.display()))?;
    parse(&String::from_utf8_lossy(&bytes))
}

struct Reader(std::vec::IntoIter<String>);

impl Reader {
    fn word(&mut self, what: &str) -> Result<String> {
        self.0.next().with_context(|| format!("the reticles end where {what} should be"))
    }

    fn float(&mut self, what: &str) -> Result<f32> {
        let w = self.word(what)?;
        w.parse().with_context(|| format!("{what}: {w:?} is not a number"))
    }

    fn color(&mut self, what: &str) -> Result<[u8; 3]> {
        Ok([self.float(what)?, self.float(what)?, self.float(what)?].map(|v| v.clamp(0.0, 255.0) as u8))
    }
}

pub fn parse(text: &str) -> Result<Vec<Reticle>> {
    let mut r = Reader(words(text).into_iter());
    let count: usize = r.word("the count")?.parse().context("the number of reticles")?;
    for _ in 0..2 * count {
        r.word("a name")?;
    }
    let mut out = Vec::new();
    for _ in 0..count {
        let style = r.word("a style")?;
        let name = r.word("a name")?.to_ascii_lowercase();
        let mut reticle = Reticle {
            name: name.clone(), style: Style::Cross, marker_width: 0.0, marker_length: 0.0, center_width: 0.0, center_length: 0.0,
            marker_color: [0; 3], center_color: [0; 3], marker_texture: String::new(), center_texture: String::new(),
            text_color: [0; 3], text_offset: [0.0; 2],
        };
        match style.as_str() {
            "OriginalR6" => {
                reticle.marker_width = r.float("a marker's width")?;
                reticle.marker_length = r.float("a marker's length")?;
                reticle.center_width = r.float("the centre's width")?;
                reticle.center_length = r.float("the centre's length")?;
                reticle.marker_color = r.color("a colour")?;
                reticle.center_color = r.color("a colour")?;
                reticle.marker_texture = r.word("a texture")?;
                reticle.center_texture = r.word("a texture")?;
            }
            "RangeFinder" => {
                reticle.style = Style::RangeFinder;
                reticle.center_width = r.float("the centre's width")?;
                reticle.center_length = r.float("the centre's length")?;
                reticle.center_color = r.color("a colour")?;
                reticle.text_color = r.color("a colour")?;
                reticle.text_offset = [r.float("an offset")?, r.float("an offset")?];
                reticle.center_texture = r.word("a texture")?;
            }
            other => bail!("the reticle {name} has a style {other} that is not known"),
        }
        out.push(reticle);
    }
    Ok(out)
}

/// Each reticle's two names from the list's head, in its order: the one a weapon's file uses (lowercase) and the one the
/// game shows ("R6 Reticule"). Empty when the head cannot be read
pub fn shown_names(text: &str) -> Vec<(String, String)> {
    let w = words(text);
    let Some(count) = w.first().and_then(|c| c.parse::<usize>().ok()) else { return Vec::new() };
    w.get(1..1 + 2 * count).map(|pairs| pairs.chunks_exact(2).map(|p| (p[0].to_ascii_lowercase(), p[1].clone())).collect()).unwrap_or_default()
}

/// The texture files (without a folder) that may hold the picture a list names, best first. A
/// `.bmp` is kept as `<stem>.rsb`; a `.tga` is kept as `TGA<stem>.rsb`, as the game keeps every
/// .tga (a reticle set's `binoc_reticle.tga` is `TGAbinoc_reticle.rsb`), with `<stem>.rsb` behind it.
pub fn picture_files(name: &str) -> Vec<String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    if ext.eq_ignore_ascii_case("tga") {
        vec![format!("TGA{stem}.rsb"), format!("{stem}.rsb")]
    } else {
        vec![format!("{stem}.rsb")]
    }
}

/// Whether a list's picture carries its own alpha: a `.tga` is drawn alpha-blended, its shape in its
/// alpha channel (the binoculars' frame, a scope's ring), where a `.bmp` has none and its black is
/// clear.
pub fn picture_has_alpha(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("tga"))
}

/// The pixels a picture is drawn from, as RGBA bytes from its decoded file: a `.bmp` goes up white
/// with its brightness as its alpha (black is clear), to take the reticle's colour; a `.tga` keeps its
/// own colours and alpha.
pub fn picture_pixels(name: &str, rgba: &[u8]) -> Vec<u8> {
    if picture_has_alpha(name) {
        rgba.to_vec()
    } else {
        rgba.chunks_exact(4).flat_map(|p| [255, 255, 255, p[0].max(p[1]).max(p[2])]).collect()
    }
}

/// Whether a gun's sight is a scope: its reticle is the game's sniper one (`reticules.txt`), not
/// an assault, shotgun or pistol sight, which zoom a little and keep their own reticle
pub fn is_scope(reticle: &str) -> bool {
    reticle.eq_ignore_ascii_case("sniper sight")
}

/// The reticle called `name`, or the first if none is
pub fn find<'a>(all: &'a [Reticle], name: &str) -> Option<&'a Reticle> {
    all.iter().find(|r| r.name == name.to_ascii_lowercase()).or_else(|| all.first())
}

#[cfg(test)]
mod tests {
    // An MP5/10 SD's 1.25 sight and a pistol drew the round sniper scope under the modern HUD
    #[test]
    fn only_the_sniper_reticle_is_a_scope() {
        assert!(super::is_scope("sniper sight") && super::is_scope("Sniper Sight"));
        for other in ["original cross", "assault sight", "shotgun sight", "pistol sight", "binocular"] {
            assert!(!super::is_scope(other), "{other}");
        }
    }

    use super::*;
    use std::path::Path;

    const SAMPLE: &str = "7 // Number\n\"original cross\" \"R6 Reticule\"\n\"assault sight\" \"Rifle\"\n\"sniper sight\" \"S\"\n\"shotgun sight\" \"S\"\n\"pistol sight\" \"P\"\n\"grenade\" \"G\"\n\"binocular\" \"B\"\n\
        \"OriginalR6\"\n\"original cross\"\n1.0 // w\n10.0\n8.0\n8.0\n153 0 0 // c\n73 0 0\n\"reticule.bmp\"\n\"reticuleCenter.bmp\"\n\
        \"OriginalR6\"\n\"assault sight\"\n1.0\n10.0\n10.0\n10.0\n153 0 0\n73 0 0\n\"reticule.bmp\"\n\"reticuleCenter_11.bmp\"\n\
        \"OriginalR6\"\n\"sniper sight\"\n1.0\n16.0\n48.0\n48.0\n153 0 0\n73 0 0\n\"reticule.bmp\"\n\"reticuleCenter_scope02.bmp\"\n\
        \"OriginalR6\"\n\"shotgun sight\"\n1.0\n16.0\n24.0\n24.0\n153 0 0\n73 0 0\n\"reticule.bmp\"\n\"reticuleCenter_shot01.bmp\"\n\
        \"OriginalR6\"\n\"pistol sight\"\n1.0\n10.0\n8.0\n8.0\n153 0 0\n73 0 0\n\"reticule.bmp\"\n\"reticuleCenter_03.bmp\"\n\
        \"OriginalR6\"\n\"grenade\"\n0.0\n0.0\n10.0\n10.0\n153 0 0\n153 0 0\n\"reticule.bmp\"\n\"reticuleCenter_07.bmp\"\n\
        \"RangeFinder\"\n\"binocular\"\n200.0\n100.0\n153 0 0\n255 0 0\n-7.0 80.0\n\"reticuleCenter_binoc.bmp\"\n";

    #[test]
    fn reads_the_seven_reticles_in_order() {
        let all = parse(SAMPLE).unwrap();
        let names: Vec<&str> = all.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["original cross", "assault sight", "sniper sight", "shotgun sight", "pistol sight", "grenade", "binocular"]);
        let sniper = &all[2];
        assert_eq!((sniper.marker_width, sniper.marker_length, sniper.center_width, sniper.center_length), (1.0, 16.0, 48.0, 48.0));
        assert_eq!((sniper.marker_color, sniper.center_color), ([153, 0, 0], [73, 0, 0]));
        assert_eq!((sniper.marker_texture.as_str(), sniper.center_texture.as_str()), ("reticule.bmp", "reticuleCenter_scope02.bmp"));
        assert_eq!(all[6].style, Style::RangeFinder);
        assert_eq!((all[6].center_width, all[6].center_texture.as_str()), (200.0, "reticuleCenter_binoc.bmp"));
    }

    #[test]
    fn the_list_gives_each_reticle_its_shown_name() {
        let names = shown_names(SAMPLE);
        assert_eq!(names.len(), 7);
        assert_eq!(names[0], ("original cross".to_string(), "R6 Reticule".to_string()));
        assert_eq!(names[1], ("assault sight".to_string(), "Rifle".to_string()));
        assert!(shown_names("nonsense").is_empty());
    }

    #[test]
    fn a_weapons_reticle_is_found_by_name_and_the_first_stands_in() {
        let all = parse(SAMPLE).unwrap();
        assert_eq!(find(&all, "Shotgun Sight").unwrap().name, "shotgun sight");
        assert_eq!(find(&all, "no such").unwrap().name, "original cross");
    }

    #[test]
    fn a_range_finders_figure_is_placed_by_the_pictures_own_width_and_height() {
        assert_eq!(text_place([640.0, 480.0], [20.0, 30.0]), [20.0, 30.0]);
        assert_eq!(text_place([1920.0, 1080.0], [20.0, 30.0]), [60.0, 67.5]);
    }

    #[test]
    fn the_binoculars_picture_reaches_its_size_each_way_and_writes_the_range() {
        let all = parse(SAMPLE).unwrap();
        let b = &all[6];
        assert_eq!((b.text_color, b.text_offset), ([255, 0, 0], [-7.0, 80.0]));
        assert_eq!(b.original_parts(0.0, 1.0).center, [-200.0, -100.0, 200.0, 100.0]);
        assert_eq!(b.original_parts(0.0, 1.5).center, [-300.0, -150.0, 300.0, 150.0]);
        assert_eq!(b.original_parts(10.0, 1.0).arms, [[0.0; 4]; 4], "no arms");
        assert_eq!(range_text(Some(1234.0)), "12.3m");
        assert_eq!(range_text(Some(99_999.0)), "1000.0m");
        assert_eq!(range_text(Some(100_000.0)), "----");
        assert_eq!(range_text(None), "----");
    }

    #[test]
    fn the_originals_centre_is_twice_its_width_across_and_the_arms_start_at_the_spread() {
        let all = parse(SAMPLE).unwrap();
        let (cross, sniper) = (&all[0], &all[2]);
        let rest = cross.original_parts(0.0, 1.0);
        assert_eq!(rest.center, [-8.0, -8.0, 8.0, 8.0]);
        assert_eq!(rest.arms[1], [0.0, -0.5, 10.0, 0.5], "the right arm starts at the spread, inside the centre");
        assert_eq!(rest.arms[0], [-10.0, -0.5, 0.0, 0.5]);
        assert_eq!(rest.arms[2], [-0.5, -10.0, 0.5, 0.0]);
        assert_eq!(rest.arms[3], [-0.5, 0.0, 0.5, 10.0]);
        assert_eq!(cross.original_parts(30.0, 2.0).arms[1], [30.0, -1.0, 50.0, 1.0]);
        // The scope's picture, 48 units: 96 across
        assert_eq!(sniper.original_parts(0.0, 1.0).center, [-48.0, -48.0, 48.0, 48.0]);
    }

    #[test]
    fn the_grenades_marker_has_no_arms_and_the_binoculars_none_either() {
        let all = parse(SAMPLE).unwrap();
        assert_eq!(all[5].original_parts(10.0, 1.0).arms, [[0.0; 4]; 4]);
        assert_eq!(all[6].original_parts(10.0, 1.0).arms, [[0.0; 4]; 4]);
    }

    fn ticks() -> Extras {
        let piece = |picture: &str, rest, out| Piece { picture: picture.to_string(), rest, out };
        Extras {
            name: "original cross".into(), gap: 0.0, outline: 0.0,
            pieces: vec![piece("a.tga", [2.0, -1.0, 6.0, 1.0], [1.0, 0.0]), piece("b.tga", [-1.0, 2.0, 1.0, 6.0], [0.0, 1.0]), piece("dot.tga", [-1.0, -1.0, 1.0, 1.0], [0.0, 0.0])],
        }
    }

    #[test]
    fn the_extras_file_gives_each_sight_its_lines_and_pieces() {
        let text = "// ours\nsight \"Original Cross\"\narms 2.5 0.5 // gap, outline\npiece \"a.tga\" 2 -1 6 1 1 0\nlater 1 2\nsight \"grenade\"\npiece \"b.tga\" 0 0 1 1 0 -1\n";
        let all = parse_extras(text);
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].name.as_str(), all[0].gap, all[0].outline), ("original cross", 2.5, 0.5));
        assert_eq!(all[0].pieces, [Piece { picture: "a.tga".into(), rest: [2.0, -1.0, 6.0, 1.0], out: [1.0, 0.0] }]);
        assert_eq!((all[1].name.as_str(), all[1].pieces[0].out), ("grenade", [0.0, -1.0]));
        assert_eq!(parse_extras(&extras_text(&[ticks()])), [ticks()], "written and read back");
    }

    #[test]
    fn a_sight_whose_extras_cannot_be_read_has_none_and_the_next_keeps_its_own() {
        for bad in ["arms 1", "arms x 1", "arms -1 0", "arms nan 0", "piece \"a.tga\" 0 0 1 1 1", "piece \"a.tga\" 0 0 1 1 inf 0", "piece \"a.tga\" 2 0 1 1 1 0"] {
            let all = parse_extras(&format!("sight \"a\"\narms 1 1\n{bad}\npiece \"c.tga\" 0 0 1 1 1 0\nsight \"b\"\narms 3 0\n"));
            assert_eq!(all.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["b"], "{bad}");
        }
        assert!(parse_extras("arms 1 1\n").is_empty(), "a line before any sight is no one's");
    }

    #[test]
    fn a_sight_with_no_extras_is_laid_out_as_the_original_whatever_the_setting() {
        for r in parse(SAMPLE).unwrap() {
            for (spread, scale) in [(0.0, 1.0), (26.0, 2.25), (251.0, 2.25)] {
                for split in [false, true] {
                    let (l, was) = (r.layout(None, split, spread, spread / 2.0, scale), r.original_parts(spread, scale));
                    assert_eq!((l.center, l.arms), (Some(was.center), was.arms));
                    assert!(l.pieces.is_empty() && l.rims.is_none());
                }
            }
        }
    }

    #[test]
    fn split_pieces_go_out_by_the_opening_and_the_arms_stay_at_the_spread() {
        let all = parse(SAMPLE).unwrap();
        let (cross, e) = (&all[0], ticks());
        let l = cross.layout(Some(&e), true, 50.0, 30.0, 2.0);
        assert_eq!(l.center, None, "the pieces are drawn in its place");
        assert_eq!(l.pieces, [[34.0, -2.0, 42.0, 2.0], [-2.0, 34.0, 2.0, 42.0], [-2.0, -2.0, 2.0, 2.0]]);
        assert_eq!(l.arms, cross.original_parts(50.0, 2.0).arms);
        // At rest, and with an opening under it, the whole picture as drawn
        for opening in [0.0, -4.0] {
            let rest = cross.layout(Some(&e), true, 20.0, opening, 2.0);
            assert_eq!((rest.center, rest.pieces.len()), (Some(cross.original_parts(20.0, 2.0).center), 0));
        }
        // The markers setting keeps the centre whole
        let markers = cross.layout(Some(&e), false, 50.0, 30.0, 2.0);
        assert_eq!((markers.center, markers.pieces.len(), markers.arms), (Some(cross.original_parts(50.0, 2.0).center), 0, l.arms));
    }

    #[test]
    fn the_opening_is_the_spread_over_the_one_at_rest_and_never_under_none() {
        let [spread, opening] = spread_and_opening([0.02, 0.005], 0.5, 1000.0);
        assert!((spread - 20.0).abs() < 0.01 && (opening - 15.0).abs() < 0.01, "{spread} {opening}");
        assert_eq!(spread_and_opening([0.02, 0.02], 0.5, 1000.0)[1], 0.0);
        assert_eq!(spread_and_opening([0.01, 0.02], 0.5, 1000.0)[1], 0.0, "crouched, under the standing one");
    }

    #[test]
    fn moving_lines_stand_off_the_spread_by_their_gap_with_black_round_them() {
        let all = parse(SAMPLE).unwrap();
        let e = Extras { name: "original cross".into(), gap: 4.0, outline: 1.0, pieces: Vec::new() };
        for split in [false, true] {
            let l = all[0].layout(Some(&e), split, 30.0, 10.0, 2.0);
            assert_eq!(l.arms, all[0].original_parts(38.0, 2.0).arms);
            let rims = l.rims.expect("an outline");
            // The right arm is [38, -1, 58, 1]: over it, under it, before it, past it
            assert_eq!(rims[4..8], [[36.0, 1.0, 60.0, 3.0], [36.0, -3.0, 60.0, -1.0], [36.0, -1.0, 38.0, 1.0], [58.0, -1.0, 60.0, 1.0]]);
        }
        assert_eq!(all[5].layout(Some(&e), true, 0.0, 0.0, 2.0).rims, None, "no arms, no outline");
    }

    #[test]
    fn reads_the_games_own_list() {
        let p = Path::new("data/kit/reticules.txt");
        if !p.exists() {
            return;
        }
        let all = read(p).unwrap();
        assert_eq!(all.len(), 7);
        assert_eq!(all[3].name, "shotgun sight");
        assert_eq!((all[3].center_width, all[3].marker_length), (24.0, 16.0));
        assert_eq!(all[4].center_texture, "reticuleCenter_03.bmp");
    }

    #[test]
    fn a_tga_picture_is_kept_as_a_tga_file_and_a_bmp_as_plain() {
        assert_eq!(picture_files("reticuleCenter_07.bmp"), ["reticuleCenter_07.rsb"]);
        assert_eq!(picture_files("binoc_reticle.tga"), ["TGAbinoc_reticle.rsb", "binoc_reticle.rsb"]);
        assert_eq!(picture_files("reticuleCenter_scope01.TGA"), ["TGAreticuleCenter_scope01.rsb", "reticuleCenter_scope01.rsb"]);
    }

    #[test]
    fn a_tga_keeps_its_alpha_and_a_bmp_takes_its_brightness_for_alpha() {
        let px = [200, 100, 50, 255, 255, 255, 255, 0];
        assert_eq!(picture_pixels("reticuleCenter.bmp", &px), [255, 255, 255, 200, 255, 255, 255, 255]);
        assert_eq!(picture_pixels("binoc_reticle.tga", &px), px);
        assert!(picture_has_alpha("a.TGA") && !picture_has_alpha("a.bmp") && !picture_has_alpha("a"));
    }

    #[test]
    fn a_set_with_a_tga_binocular_and_a_grenade_with_no_arms_is_read_whole() {
        let one = |n: &str, tex: &str| format!("\"OriginalR6\"\n\"{n}\"\n1.20\n3.00\n12.00\n12.00\n0 255 255\n0 255 0\n\"reticule.bmp\"\n\"{tex}\"\n");
        let text = format!("7\n\"a\" \"A\"\n\"b\" \"B\"\n\"c\" \"C\"\n\"d\" \"D\"\n\"e\" \"E\"\n\"grenade\" \"G\"\n\"binocular\" \"B\"\n{}{}{}{}{}\
            \"OriginalR6\"\n\"grenade\"\n0.0\n0.0\n10.0\n10.0\n1 2 3\n4 5 6\n\"reticule.bmp\"\n\"reticuleCenter_07.bmp\"\n\
            \"RangeFinder\"\n\"binocular\"\n200.0\n100.0\n0 255 255\n10 20 30\n-7.0 70.0\n\"binoc_reticle.tga\"\n",
            one("a", "reticuleCenter.bmp"), one("b", "reticuleCenter.bmp"), one("c", "reticuleCenter_scope01.tga"), one("d", "reticuleCenter.bmp"), one("e", "reticuleCenter.bmp"));
        let all = parse(&text).unwrap();
        assert_eq!((all[0].marker_width, all[0].marker_length, all[0].center_color), (1.2, 3.0, [0, 255, 0]));
        assert_eq!(all[2].center_texture, "reticuleCenter_scope01.tga");
        assert_eq!((all[5].marker_length, all[5].marker_color, all[5].center_color), (0.0, [1, 2, 3], [4, 5, 6]));
        assert_eq!((all[6].text_color, all[6].text_offset, all[6].center_texture.as_str()), ([10, 20, 30], [-7.0, 70.0], "binoc_reticle.tga"));
    }

    #[test]
    fn a_short_file_is_an_error() {
        assert!(parse("2\n\"a\" \"b\"\n\"c\" \"d\"\n\"OriginalR6\"\n\"a\"\n1.0\n").is_err());
        assert!(parse("1\n\"a\" \"b\"\n\"Weird\"\n\"a\"\n").is_err());
    }

    /// The pictures of a blink that starts at the first picture, `dt` apart, with the spread closed all along
    fn pictures(blink: &mut Blink, dt: f32, n: usize) -> Vec<Flicker> {
        (0..n).map(|_| blink.step(0.0, dt)).collect()
    }

    fn hidden(p: &[Flicker]) -> Vec<usize> {
        (0..p.len()).filter(|&i| p[i] == Flicker::Hidden).collect()
    }

    #[test]
    fn a_closed_spread_blinks_once_with_five_single_pictures_missing() {
        let dt = 1.0 / 60.0;
        let mut blink = Blink::default();
        let p = pictures(&mut blink, dt, 640);
        assert_eq!(p[0], Flicker::Plain);
        assert_eq!(p[1], Flicker::Bright);
        let h = hidden(&p);
        assert_eq!(h.len(), 5, "{h:?}");
        assert!(h.windows(2).all(|w| w[1] > w[0] + 1), "{h:?}");
        let end = p.iter().rposition(|&f| f != Flicker::Plain).unwrap();
        assert!((32..=35).contains(&end), "0.55 s: {end}");
        assert!(p[1..=end].iter().all(|&f| f != Flicker::Plain));
    }

    #[test]
    fn at_144_pictures_a_second_still_five_are_missing() {
        let p = pictures(&mut Blink::default(), 1.0 / 144.0, 300);
        assert_eq!(hidden(&p).len(), 5);
        let end = p.iter().rposition(|&f| f != Flicker::Plain).unwrap();
        assert!((78..=82).contains(&end), "{end}");
    }

    #[test]
    fn at_10_pictures_a_second_each_picture_is_a_step() {
        let p = pictures(&mut Blink::default(), 0.1, 40);
        assert_eq!(hidden(&p), [1, 3, 5, 7, 9]);
        assert_eq!(p.iter().filter(|&&f| f != Flicker::Plain).count(), 11, "{p:?}");
        assert_eq!(p[11], Flicker::Bright);
        assert_eq!(p[12], Flicker::Plain);
    }

    #[test]
    fn a_spread_opened_again_stops_the_blink_and_the_next_closing_has_a_whole_one() {
        let mut blink = Blink::default();
        pictures(&mut blink, 0.1, 4);
        assert_eq!(blink.step(0.2, 0.1), Flicker::Plain);
        let p = pictures(&mut blink, 0.1, 20);
        assert_eq!(hidden(&p), [1, 3, 5, 7, 9]);
        assert_eq!(p.iter().filter(|&&f| f != Flicker::Plain).count(), 11);
    }

    #[test]
    fn a_blink_stands_still_while_the_world_does() {
        let mut blink = Blink::default();
        pictures(&mut blink, 0.1, 3);
        assert_eq!(pictures(&mut blink, 0.0, 30), [Flicker::Bright; 30]);
        assert_eq!(blink.step(0.0, 0.1), Flicker::Hidden);
    }

    #[test]
    fn bright_is_twice_the_colour_cut_at_full() {
        let of = |c: [u8; 3]| bright(c.map(|v| v as f32 / 255.0)).map(|v| (v * 255.0).round() as u8);
        assert_eq!(of([153, 0, 0]), [255, 0, 0]);
        assert_eq!(of([73, 0, 0]), [146, 0, 0]);
    }

    #[test]
    fn the_spread_counts_as_closing_while_it_is_a_pixel_or_more_off() {
        // 480 lines with a half tangent of 0.5: a radian is 480 pixels
        let seen = |now: f32, to: f32| left_seen(0.0, [now, to], 0.5, 480.0);
        assert_eq!(seen(0.02, 0.02), 0.0);
        assert_eq!(seen(0.0209, 0.02), 0.0, "under a pixel");
        assert!(seen(0.025, 0.02) > 0.0 && seen(0.015, 0.02) > 0.0, "closing and opening");
        assert_eq!(left_seen(0.25, [0.02, 0.02], 0.5, 480.0), 0.25, "what is left by the clock stays");
    }

    #[test]
    fn only_the_games_own_crosshairs_blink() {
        assert!(blinks(Style::Cross, false));
        assert!(!blinks(Style::RangeFinder, false), "the binoculars");
        assert!(!blinks(Style::Cross, true), "a launcher set under `reticle_set`");
    }
}
