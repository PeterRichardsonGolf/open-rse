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

/// The reticle called `name`, or the first (the original's cross) if none is
/// Whether a gun's sight is a scope: its reticle is the game's sniper one (`reticules.txt`), not
/// an assault, shotgun or pistol sight, which zoom a little and keep their own reticle
pub fn is_scope(reticle: &str) -> bool {
    reticle.eq_ignore_ascii_case("sniper sight")
}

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
}
