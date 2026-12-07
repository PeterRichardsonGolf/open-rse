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
//! the one texture.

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
    /// Where its parts go for a spread that opens the arms `spread` pixels from the middle, at
    /// `scale` pixels to a unit. The arms never start inside the centre picture, and are never
    /// thinner than a pixel.
    pub fn parts(&self, spread: f32, scale: f32) -> Parts {
        let (cw, cl) = (self.center_width * scale / 2.0, self.center_length * scale / 2.0);
        let width = (self.marker_width * scale).max(1.0) / 2.0;
        let length = self.marker_length * scale;
        let arm = |x: f32, y: f32| {
            // The inner end sits as far out as the spread, or as the centre picture reaches that way
            let gap = spread.max(if x != 0.0 { cw } else { cl });
            let (a, b) = (gap, gap + length);
            if x != 0.0 {
                let (near, far) = (a * x, b * x);
                [near.min(far), -width, near.max(far), width]
            } else {
                let (near, far) = (a * y, b * y);
                [-width, near.min(far), width, near.max(far)]
            }
        };
        Parts {
            arms: if self.marker_length > 0.0 && self.style == Style::Cross { [arm(-1.0, 0.0), arm(1.0, 0.0), arm(0.0, -1.0), arm(0.0, 1.0)] } else { [[0.0; 4]; 4] },
            center: [-cw, -cl, cw, cl],
        }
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
    let bytes = std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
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
                // The text's colour and offset, which the picture does not need
                r.color("a colour")?;
                r.float("an offset")?;
                r.float("an offset")?;
                reticle.center_texture = r.word("a texture")?;
            }
            other => bail!("the reticle {name} has a style {other} that is not known"),
        }
        out.push(reticle);
    }
    Ok(out)
}

/// The reticle called `name`, or the first (the original's cross) if none is
pub fn find<'a>(all: &'a [Reticle], name: &str) -> Option<&'a Reticle> {
    all.iter().find(|r| r.name == name.to_ascii_lowercase()).or_else(|| all.first())
}

#[cfg(test)]
mod tests {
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
    fn a_weapons_reticle_is_found_by_name_and_the_first_stands_in() {
        let all = parse(SAMPLE).unwrap();
        assert_eq!(find(&all, "Shotgun Sight").unwrap().name, "shotgun sight");
        assert_eq!(find(&all, "no such").unwrap().name, "original cross");
    }

    #[test]
    fn the_arms_open_with_the_spread_and_start_outside_the_centre() {
        let all = parse(SAMPLE).unwrap();
        let cross = &all[0];
        // At rest the arms start at the edge of the 8-unit centre, 4 units out, and run 10 units
        let rest = cross.parts(0.0, 1.0);
        assert_eq!(rest.center, [-4.0, -4.0, 4.0, 4.0]);
        assert_eq!(rest.arms[1], [4.0, -0.5, 14.0, 0.5], "the right arm");
        assert_eq!(rest.arms[0], [-14.0, -0.5, -4.0, 0.5], "the left");
        assert_eq!(rest.arms[3], [-0.5, 4.0, 0.5, 14.0], "the upper");
        assert_eq!(rest.arms[2], [-0.5, -14.0, 0.5, -4.0], "the lower");
        // A wider spread moves every arm out by as much, and leaves its length
        let wide = cross.parts(30.0, 1.0);
        assert_eq!(wide.arms[1], [30.0, -0.5, 40.0, 0.5]);
        assert_eq!(wide.arms[3], [-0.5, 30.0, 0.5, 40.0]);
        // The sizes follow the layout's scale, and an arm is never under a pixel thick
        let big = cross.parts(0.0, 2.25);
        assert_eq!(big.center, [-9.0, -9.0, 9.0, 9.0]);
        assert!((big.arms[1][2] - big.arms[1][0] - 22.5).abs() < 1e-4);
        assert_eq!((big.arms[1][3] - big.arms[1][1]).round(), 2.0);
        assert_eq!(cross.parts(0.0, 0.3).arms[1][3] - cross.parts(0.0, 0.3).arms[1][1], 1.0);
    }

    #[test]
    fn the_grenades_marker_has_no_arms_and_the_binoculars_none_either() {
        let all = parse(SAMPLE).unwrap();
        assert_eq!(all[5].parts(10.0, 1.0).arms, [[0.0; 4]; 4]);
        assert_eq!(all[6].parts(10.0, 1.0).arms, [[0.0; 4]; 4]);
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
    fn a_short_file_is_an_error() {
        assert!(parse("2\n\"a\" \"b\"\n\"c\" \"d\"\n\"OriginalR6\"\n\"a\"\n1.0\n").is_err());
        assert!(parse("1\n\"a\" \"b\"\n\"Weird\"\n\"a\"\n").is_err());
    }
}
