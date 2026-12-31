//! Surface sounds: what the floor is made of, from the `.stp` file next to the MAP, and the
//! footstep sound each kind of floor gives.
//!
//! ```text
//! 01_planks.bmp           WOD      a texture's file name, then a three-letter code
//! Stainless Steel.bmp     STE      (the name may hold spaces)
//! ```
//!
//! The code is the kind of material the texture is. The original's footstep sounds are named
//! for how one steps and on what: `F_HWCON1.WAV` is a walking (`W`) step on concrete (`CON`),
//! `R` is running, and on open ground the names are `F_GWGRS1` and its like (`G`). `footstep`
//! says who is heard on which code.
//!
//! The code also says what a bullet striking the texture sounds like (`bullet_hit_sound`).

use std::collections::HashMap;

/// What a step lands on, as far as the sound goes
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Floor {
    Concrete,
    Metal,
    Wood,
    /// Carpet, fabric and the like
    Rug,
    Asphalt,
    Grass,
    Brush,
    Sand,
    Snow,
    Mud,
    Puddle,
    Water,
    Ice,
}

impl Floor {
    /// The floor a material code stands for. Codes the data has that no sound is named for are
    /// taken for what they are most like (`THN` thin sheeting, `ELE` equipment: metal; `DRY`
    /// drywall, `PLS` plaster, `POR` porcelain, `GLA` glass, `THK` thick, `STP`: hard like
    /// concrete); one nobody knows is concrete.
    pub fn from_code(code: &str) -> Floor {
        match code.to_ascii_uppercase().as_str() {
            "WOD" => Floor::Wood,
            "MET" | "THN" | "STE" | "ELE" | "BRG" => Floor::Metal,
            "RUG" | "FAB" | "TIR" => Floor::Rug,
            "ASP" => Floor::Asphalt,
            "GRS" => Floor::Grass,
            "BRU" => Floor::Brush,
            "SND" => Floor::Sand,
            "SNW" => Floor::Snow,
            "MUD" => Floor::Mud,
            "PUD" => Floor::Puddle,
            "WAT" | "MWT" | "MST" => Floor::Water,
            "ICE" => Floor::Ice,
            _ => Floor::Concrete,
        }
    }
}

/// Who steps: the sounds differ by what they wear and carry
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Walker {
    /// A player or a teammate
    Operative,
    Terrorist,
    /// A hostage or any other bystander
    Bystander,
}

/// How fast: crouching and creeping are a walk's steps, quieter
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pace {
    Creep,
    Walk,
    Run,
}

impl Pace {
    /// The pace for a speed in units a second: a walk is about 240, a run 470
    pub fn of_speed(speed: f32, crouched: bool) -> Pace {
        if crouched || speed < 150.0 {
            Pace::Creep
        } else if speed < 350.0 {
            Pace::Walk
        } else {
            Pace::Run
        }
    }

    /// How far apart the steps are, in units
    pub fn stride(self) -> f32 {
        match self {
            Pace::Creep => 80.0,
            Pace::Walk => 125.0,
            Pace::Run => 190.0,
        }
    }

    /// How loud a step is next to the one `soundvol.txt` gives its file: creeping is half as
    /// loud as walking, which is what makes a slow approach quiet
    pub fn loudness(self) -> f32 {
        match self {
            Pace::Creep => 0.5,
            Pace::Walk | Pace::Run => 1.0,
        }
    }
}

/// The footstep sound file for a step on a floor with this `.stp` code (none: a texture the file does not list);
/// None where the step makes no sound. Creeping takes a walk's steps.
///
/// Terrorists and hostages are heard on every floor that has a step. In a game played alone an operative is heard on
/// sand, brush, puddles, water (walking only), snow, ice and mud alone, and brush gives him the grass step, as in
/// the original. In a networked game he is heard as the others are, but that water gives him the walk's splash
/// running too.
pub fn footstep(code: Option<&str>, who: Walker, alone: bool, pace: Pace) -> Option<String> {
    let code = code?.to_ascii_lowercase();
    let run = pace == Pace::Run;
    let mut floor = match code.as_str() {
        "rug" => "RUG",
        "con" | "stp" | "por" => "CON",
        "wod" => "WOD",
        "met" | "mst" => "MET",
        "asp" => "ASP",
        "snd" => "SND",
        "grs" => "GRS",
        "bru" => "BRU",
        "pud" => "PUD",
        "wat" => "WAT",
        "snw" => "SNW",
        "ice" => "ICE",
        "mud" => "MUD",
        _ => return None,
    };
    if who == Walker::Operative && alone {
        match floor {
            "RUG" | "CON" | "WOD" | "MET" | "ASP" | "GRS" => return None,
            "WAT" if run => return None,
            "BRU" => floor = "GRS",
            _ => {}
        }
    }
    let set = if matches!(floor, "RUG" | "CON" | "WOD" | "MET" | "ASP") { 'H' } else { 'G' };
    let mut gait = if run { 'R' } else { 'W' };
    if run && floor == "WAT" {
        // Running in water plays a puddle's running step
        match who {
            Walker::Operative => gait = 'W',
            _ => floor = "PUD",
        }
    }
    Some(format!("F_{set}{gait}{floor}1.WAV"))
}

/// A map's `.stp` file: the code for each texture, by its lowercase file name
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Surfaces {
    codes: HashMap<String, String>,
}

impl Surfaces {
    pub fn parse(text: &str) -> Surfaces {
        let mut codes = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            // A line `End` closes the table: the original reads nothing after it
            if line.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("end")) {
                break;
            }
            // The code is the last word; the texture is all that comes before it
            let Some((name, code)) = line.rsplit_once(|c: char| c.is_whitespace()) else { continue };
            let (name, code) = (name.trim(), code.trim());
            if code.len() < 3 || code.len() > 4 || !code.chars().all(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            // Names with spaces are in quotes
            let name = name.trim_matches('"').trim().to_ascii_lowercase();
            if !(name.ends_with(".bmp") || name.ends_with(".tga")) {
                continue;
            }
            codes.insert(name, code.to_ascii_uppercase());
        }
        Surfaces { codes }
    }

    /// The table of a `data/...` path, read as every data file is: the active mods' copy over
    /// data/'s, whatever the case of the names. None when no layer has the file.
    pub fn read(path: &std::path::Path) -> Option<Surfaces> {
        Surfaces::read_found(crate::gamedata::resolve(path))
    }

    /// The same, looking in these folders laid out like data/ (the first searched first)
    pub fn read_from(dirs: &[std::path::PathBuf], path: &std::path::Path) -> Option<Surfaces> {
        Surfaces::read_found(crate::gamedata::resolve_from(dirs, path))
    }

    fn read_found(found: Option<std::path::PathBuf>) -> Option<Surfaces> {
        let bytes = std::fs::read(found?).ok()?;
        Some(Surfaces::parse(&String::from_utf8_lossy(&bytes)))
    }

    pub fn len(&self) -> usize {
        self.codes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    /// The code of a material (a texture's file name, any case); a `.bmp` the file lists as a
    /// `.tga` or the other way round counts as the one it lists
    pub fn code_of(&self, material: &str) -> Option<&str> {
        let name = material.to_ascii_lowercase();
        if let Some(c) = self.codes.get(&name) {
            return Some(c);
        }
        let stem = name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s);
        self.codes.get(&format!("{stem}.bmp")).or_else(|| self.codes.get(&format!("{stem}.tga"))).map(String::as_str)
    }

    /// The floor a material makes; concrete where the file does not say
    pub fn floor_of(&self, material: &str) -> Floor {
        self.code_of(material).map_or(Floor::Concrete, Floor::from_code)
    }

    /// The original's material number for a texture (see `material`); None where the file does
    /// not list the texture or gives it a code the original does not know
    pub fn material_of(&self, texture: &str) -> Option<u32> {
        self.code_of(texture).and_then(material)
    }
}

// ---- What a bullet striking each material sounds like -------------------------------------
//
// The original game keeps a table of 22 materials, numbered 0 to 21, each with its footsteps, the
// sound of a bullet hitting it and a few more. A `.stp` code names one of them; several codes share
// one (`STP` and `POR` are concrete's, `MST` metal's, `DRY`, `PLS`, `FAB` and `TIR` share a soft
// one). The same numbers pick the bullet hole (`impact::hole_for_code`). A texture the file does
// not list, or one whose code is none of these, has no material: a bullet hitting it leaves the
// plain hole and makes no sound.

/// The material number a `.stp` code stands for, any case; None for a code the original does not
/// know (`END` closes the file)
pub fn material(code: &str) -> Option<u32> {
    let n = match code.to_ascii_lowercase().as_str() {
        "rug" => 0,
        "con" | "stp" | "por" => 1,
        "wod" => 2,
        "met" | "mst" => 3,
        "asp" => 4,
        "snd" => 5,
        "grs" => 6,
        "bru" => 7,
        "pud" => 8,
        "wat" => 9,
        "dry" | "pls" | "fab" | "tir" => 10,
        "thn" => 11,
        "thk" => 12,
        "mwt" => 13,
        "ste" => 14,
        "ele" => 15,
        "snw" => 16,
        "sgl" => 17,
        "brg" => 18,
        "ice" => 19,
        "mud" => 20,
        "gla" => 21,
        _ => return None,
    };
    Some(n)
}

/// The sound a bullet makes hitting a material. Snow (16) has none. Puddles and water splash with
/// a step's sound, and the three glasses share C_BLSG; soft and earthy things thud alike.
pub fn hit_sound(material: u32) -> Option<&'static str> {
    Some(match material {
        0 | 5 | 6 | 7 | 10 | 19 => "C_BLEAR.WAV",
        1 | 4 => "C_BLCON.WAV",
        2 => "C_BLWOD.WAV",
        3 | 12 | 13 | 14 | 15 => "C_BLMTTK.WAV",
        8 | 9 => "F_GRPUD1.WAV",
        11 => "C_BLMTTN.WAV",
        17 | 18 | 21 => "C_BLSG.WAV",
        20 => "C_BLMUD.WAV",
        _ => return None,
    })
}

/// The sound a grenade makes bouncing off a material
pub fn bounce_sound(material: u32) -> Option<&'static str> {
    Some(match material {
        0 | 5 | 6 | 7 | 10 | 19 => "C_GREAR.WAV",
        1 | 4 => "C_GRCON.WAV",
        2 => "C_GRWOD.WAV",
        3 | 11..=15 => "C_GRMET.WAV",
        8 | 9 => "F_GRPUD1.WAV",
        16 => "C_BHSNW.WAV",
        17 | 18 | 21 => "C_BLSG.WAV",
        20 => "C_GRPUD.WAV",
        _ => return None,
    })
}

/// The sound of a body that falls on a material. None for glass, equipment and the metals but the plain one.
pub fn body_fall_sound(material: u32) -> Option<&'static str> {
    Some(match material {
        0 | 1 | 4 | 5 | 6 | 7 => "C_BHTHRD.WAV",
        2 => "C_BHTWOD.WAV",
        3 => "C_BHTMET.WAV",
        8 => "C_BHWAT1.WAV",
        9 => "C_BHWAT2.WAV",
        16 => "C_BHSNW.WAV",
        19 => "C_BHICE.WAV",
        20 => "C_BHMUD.WAV",
        _ => return None,
    })
}

/// Whether a bullet may ricochet off a material: the hard ones (concrete, metal, asphalt, thick,
/// wet metal, steel, bulletproof glass and ice). Thin metal and equipment do not.
pub fn ricochets(material: u32) -> bool {
    matches!(material, 1 | 3 | 4 | 12 | 13 | 14 | 18 | 19)
}

/// How often a hit on a surface that may ricochet does: a tenth of the time
pub const RICOCHET_CHANCE: f32 = 0.1;

/// The two ricochet sounds, picked evenly
pub const RICOCHETS: [&str; 2] = ["C_BLRIC1.WAV", "C_BLRIC2.WAV"];

/// The sound one bullet hit asks for: `material` the hit texture's (see `Surfaces::material_of`),
/// `seed` the hit's own number. On a surface that may ricochet, one hit in ten plays one of the
/// ricochets instead of the material's sound. The original draws both chances from its shared
/// random numbers; here they come from the hit's seed, so a hit sounds the same on every machine.
pub fn bullet_hit_sound(material: Option<u32>, seed: u64) -> Option<&'static str> {
    let material = material?;
    if ricochets(material) {
        // Two draws of 0..=32767, as the original's random numbers are
        let mut h = seed ^ 0x6a09e667f3bcc909;
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d049bb133111eb);
        h ^= h >> 31;
        let (chance, pick) = ((h & 0x7fff) as u32, ((h >> 16) & 0x7fff) as u32);
        // Scaled to 0..=1 as the original scales its random numbers: by 1/32767 as a float
        if (chance as f32 * f32::from_bits(0x3800_0100)) < RICOCHET_CHANCE {
            return Some(if pick % 2 == 1 { RICOCHETS[0] } else { RICOCHETS[1] });
        }
    }
    hit_sound(material)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sound a hit on a texture with this code gives when it does not ricochet
    fn plain(code: &str) -> Option<&'static str> {
        material(code).and_then(hit_sound)
    }

    // The .stp is read as every data file is: a mod's copy over data/'s, whatever the case
    #[test]
    fn a_mods_stp_wins_over_datas() {
        let dir = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("data/map/x1/x1.stp", "wall.bmp\tWOD\r\nfloor.bmp\tCON\r\nEnd\r\n");
        write("data/map/x2/x2.stp", "wall.bmp\tWOD\r\nEnd\r\n");
        write("mods/Muddy/MAP/X1/X1.STP", "wall.bmp\tMUD\r\nEnd\r\n");
        let dirs = [dir.path().join("mods/Muddy"), dir.path().join("data")];
        let x1 = Surfaces::read_from(&dirs, std::path::Path::new("data/map/x1/x1.stp")).expect("x1's table");
        assert_eq!(x1.code_of("wall.bmp"), Some("MUD"), "the mod's file");
        assert_eq!(x1.code_of("floor.bmp"), None, "the whole file is the mod's, not a merge");
        let x2 = Surfaces::read_from(&dirs, std::path::Path::new("data/map/x2/x2.stp")).expect("x2's table");
        assert_eq!(x2.code_of("wall.bmp"), Some("WOD"), "what the mod lacks comes from data/");
        assert_eq!(Surfaces::read_from(&dirs, std::path::Path::new("data/map/x3/x3.stp")), None, "no file, no table");
    }

    // The original stops reading at End: anything after it is not the map's
    #[test]
    fn reading_stops_at_end() {
        let s = Surfaces::parse("a.bmp\tWOD\r\nEND\r\nb.bmp\tMET\r\n");
        assert_eq!(s.code_of("a.bmp"), Some("WOD"));
        assert_eq!(s.code_of("b.bmp"), None);
    }

    #[test]
    fn mud_plays_c_blmud() {
        assert_eq!(plain("MUD"), Some("C_BLMUD.WAV"));
        assert_eq!(plain("mud"), Some("C_BLMUD.WAV"), "the code's case does not matter");
    }

    // C_BLSG is the glass's sound (safety glass), not sand's: sand gives the earth's thud
    #[test]
    fn sand_plays_c_blear_and_glass_plays_c_blsg() {
        assert_eq!(plain("SND"), Some("C_BLEAR.WAV"));
        for glass in ["GLA", "SGL", "BRG"] {
            assert_eq!(plain(glass), Some("C_BLSG.WAV"), "{glass}");
        }
    }

    // The original's default: a texture the .stp does not list, or one with a code it does not
    // know, has no material, and a bullet hitting it makes no sound at all
    #[test]
    fn unknown_code_falls_back() {
        for code in ["END", "XYZ", "", "WO"] {
            assert_eq!(material(code), None, "{code:?}");
        }
        for seed in 0..200 {
            assert_eq!(bullet_hit_sound(None, seed), None);
        }
        let s = Surfaces::parse("a.bmp\tWOD\r\nb.bmp\tQQQ\r\n");
        assert_eq!(s.material_of("a.BMP"), material("WOD"));
        assert_eq!(s.material_of("b.bmp"), None, "a code the original does not know");
        assert_eq!(s.material_of("c.bmp"), None, "a texture the file does not list");
    }

    #[test]
    fn every_code_has_the_originals_sound() {
        let table = [
            ("RUG", Some("C_BLEAR.WAV")), ("CON", Some("C_BLCON.WAV")), ("STP", Some("C_BLCON.WAV")), ("POR", Some("C_BLCON.WAV")),
            ("WOD", Some("C_BLWOD.WAV")), ("MET", Some("C_BLMTTK.WAV")), ("MST", Some("C_BLMTTK.WAV")), ("ASP", Some("C_BLCON.WAV")),
            ("SND", Some("C_BLEAR.WAV")), ("GRS", Some("C_BLEAR.WAV")), ("BRU", Some("C_BLEAR.WAV")), ("PUD", Some("F_GRPUD1.WAV")),
            ("WAT", Some("F_GRPUD1.WAV")), ("DRY", Some("C_BLEAR.WAV")), ("PLS", Some("C_BLEAR.WAV")), ("FAB", Some("C_BLEAR.WAV")),
            ("TIR", Some("C_BLEAR.WAV")), ("THN", Some("C_BLMTTN.WAV")), ("THK", Some("C_BLMTTK.WAV")), ("MWT", Some("C_BLMTTK.WAV")),
            ("STE", Some("C_BLMTTK.WAV")), ("ELE", Some("C_BLMTTK.WAV")), ("SNW", None), ("SGL", Some("C_BLSG.WAV")),
            ("BRG", Some("C_BLSG.WAV")), ("ICE", Some("C_BLEAR.WAV")), ("MUD", Some("C_BLMUD.WAV")), ("GLA", Some("C_BLSG.WAV")),
        ];
        for (code, sound) in table {
            assert!(material(code).is_some(), "{code} is one of the original's codes");
            assert_eq!(plain(code), sound, "{code}");
        }
        // The codes that share a material share its number
        assert_eq!(material("STP"), material("CON"));
        assert_eq!(material("POR"), material("CON"));
        assert_eq!(material("MST"), material("MET"));
        assert_eq!(material("PLS"), material("DRY"));
    }

    #[test]
    fn hard_surfaces_sometimes_ricochet_and_the_rest_never() {
        let hard = ["CON", "STP", "POR", "MET", "MST", "ASP", "THK", "MWT", "STE", "BRG", "ICE"];
        let never = ["RUG", "WOD", "SND", "GRS", "BRU", "PUD", "WAT", "DRY", "THN", "ELE", "SNW", "SGL", "MUD", "GLA"];
        for code in hard {
            assert!(ricochets(material(code).unwrap()), "{code}");
        }
        for code in never {
            assert!(!ricochets(material(code).unwrap()), "{code}");
            for seed in 0..500 {
                assert_eq!(bullet_hit_sound(material(code), seed), plain(code), "{code} never ricochets");
            }
        }
        // One hit in ten on a hard surface rings off, half of those with each of the two sounds
        let con = material("CON");
        let n = 20000u64;
        let mut ric = [0u32; 2];
        for seed in 0..n {
            match bullet_hit_sound(con, seed.wrapping_mul(0x9e3779b97f4a7c15)) {
                Some("C_BLRIC1.WAV") => ric[0] += 1,
                Some("C_BLRIC2.WAV") => ric[1] += 1,
                Some("C_BLCON.WAV") => {}
                other => panic!("concrete gave {other:?}"),
            }
        }
        let share = (ric[0] + ric[1]) as f32 / n as f32;
        assert!((share - 0.1).abs() < 0.01, "{share} of the hits ricocheted");
        assert!(ric[0] > ric[1] / 2 && ric[1] > ric[0] / 2, "both ricochets are heard: {ric:?}");
        // The same hit always sounds the same
        assert_eq!(bullet_hit_sound(con, 1234), bullet_hit_sound(con, 1234));
    }

    // Every sound a hit can ask for is a file in the data
    #[test]
    fn every_hit_sound_is_a_sound_file() {
        let dir = std::path::Path::new("data/sound");
        if !dir.exists() {
            eprintln!("SKIPPED: no data/sound, so the bullet-hit files are not checked");
            return;
        }
        let have: std::collections::HashSet<String> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_ascii_lowercase()).collect();
        let mut names: Vec<&str> = (0..=21).filter_map(hit_sound).collect();
        names.extend(RICOCHETS);
        assert!(names.len() > 10);
        for name in names {
            assert!(have.contains(&name.to_ascii_lowercase()), "{name} is not in data/sound");
        }
    }

    const TEXT: &str = "_44crown.bmp\t\t\tWOD\r\n01_water_pool_1.bmp\t\tWAT\r\nStainless Steel.bmp\tSTE\r\ngrasscl01.bmp GRS\r\nroof.tga\tTHN\r\n\"quoted name.bmp\"\t\tDRY\r\nbad line\r\nend\r\n\r\n";

    #[test]
    fn parses_names_with_spaces_and_skips_what_is_not_a_line() {
        let s = Surfaces::parse(TEXT);
        assert_eq!(s.len(), 6);
        assert_eq!(s.code_of("Quoted Name.bmp"), Some("DRY"), "the quotes are not the name's");
        assert_eq!(s.code_of("Stainless Steel.BMP"), Some("STE"));
        assert_eq!(s.code_of("_44CROWN.bmp"), Some("WOD"));
        assert_eq!(s.code_of("end"), None);
    }

    #[test]
    fn a_texture_the_file_lists_with_the_other_extension_still_counts() {
        let s = Surfaces::parse(TEXT);
        assert_eq!(s.code_of("roof.bmp"), Some("THN"));
        assert_eq!(s.code_of("grasscl01.tga"), Some("GRS"));
        assert_eq!(s.code_of("unknown.bmp"), None);
    }

    #[test]
    fn the_floor_under_a_texture() {
        let s = Surfaces::parse(TEXT);
        assert_eq!(s.floor_of("_44crown.bmp"), Floor::Wood);
        assert_eq!(s.floor_of("Stainless Steel.bmp"), Floor::Metal);
        assert_eq!(s.floor_of("grasscl01.bmp"), Floor::Grass);
        assert_eq!(s.floor_of("nothing.bmp"), Floor::Concrete, "a texture the file lacks is concrete");
        for (code, floor) in [("WAT", Floor::Water), ("PUD", Floor::Puddle), ("SNW", Floor::Snow), ("TIR", Floor::Rug), ("ASP", Floor::Asphalt), ("xyz", Floor::Concrete)] {
            assert_eq!(Floor::from_code(code), floor, "{code}");
        }
    }

    /// The step on a floor with this code, walking and running
    fn steps(code: Option<&str>, who: Walker, alone: bool) -> [Option<String>; 2] {
        [Pace::Walk, Pace::Run].map(|pace| footstep(code, who, alone, pace))
    }

    fn pair(walk: &str, run: &str) -> [Option<String>; 2] {
        [walk, run].map(|n| (!n.is_empty()).then(|| format!("{n}.WAV")))
    }

    #[test]
    fn an_operative_alone_is_heard_on_seven_surfaces_only() {
        let table = [
            ("SND", "F_GWSND1", "F_GRSND1"), ("BRU", "F_GWGRS1", "F_GRGRS1"), ("PUD", "F_GWPUD1", "F_GRPUD1"), ("WAT", "F_GWWAT1", ""),
            ("SNW", "F_GWSNW1", "F_GRSNW1"), ("ICE", "F_GWICE1", "F_GRICE1"), ("MUD", "F_GWMUD1", "F_GRMUD1"),
        ];
        for (code, walk, run) in table {
            assert_eq!(steps(Some(code), Walker::Operative, true), pair(walk, run), "{code}");
        }
        for code in ["RUG", "CON", "STP", "POR", "WOD", "MET", "MST", "ASP", "GRS", "DRY", "THN", "MWT", "GLA"] {
            assert_eq!(steps(Some(code), Walker::Operative, true), [None, None], "{code}");
        }
        assert_eq!(steps(None, Walker::Operative, true), [None, None], "a texture the .stp does not list");
        assert_eq!(footstep(Some("snw"), Walker::Operative, true, Pace::Creep), Some("F_GWSNW1.WAV".into()), "a creep takes a walk's steps");
    }

    #[test]
    fn terrorists_and_hostages_step_on_every_surface_with_a_name() {
        let table = [
            ("RUG", "F_HWRUG1", "F_HRRUG1"), ("CON", "F_HWCON1", "F_HRCON1"), ("STP", "F_HWCON1", "F_HRCON1"), ("POR", "F_HWCON1", "F_HRCON1"),
            ("WOD", "F_HWWOD1", "F_HRWOD1"), ("MET", "F_HWMET1", "F_HRMET1"), ("MST", "F_HWMET1", "F_HRMET1"), ("ASP", "F_HWASP1", "F_HRASP1"),
            ("SND", "F_GWSND1", "F_GRSND1"), ("GRS", "F_GWGRS1", "F_GRGRS1"), ("BRU", "F_GWBRU1", "F_GRBRU1"), ("PUD", "F_GWPUD1", "F_GRPUD1"),
            ("WAT", "F_GWWAT1", "F_GRPUD1"), ("SNW", "F_GWSNW1", "F_GRSNW1"), ("ICE", "F_GWICE1", "F_GRICE1"), ("MUD", "F_GWMUD1", "F_GRMUD1"),
        ];
        for who in [Walker::Terrorist, Walker::Bystander] {
            for alone in [true, false] {
                for (code, walk, run) in table {
                    assert_eq!(steps(Some(code), who, alone), pair(walk, run), "{who:?} {code}");
                }
                for code in ["DRY", "PLS", "FAB", "TIR", "THN", "THK", "MWT", "STE", "ELE", "SGL", "BRG", "GLA", "XYZ"] {
                    assert_eq!(steps(Some(code), who, alone), [None, None], "{who:?} {code}");
                }
                assert_eq!(steps(None, who, alone), [None, None]);
            }
        }
    }

    // Online an operative keeps the sounds he had, under the floor codes of the others
    #[test]
    fn online_an_operative_is_heard_on_hard_floors_too() {
        assert_eq!(steps(Some("CON"), Walker::Operative, false), pair("F_HWCON1", "F_HRCON1"));
        assert_eq!(steps(Some("MST"), Walker::Operative, false), pair("F_HWMET1", "F_HRMET1"));
        assert_eq!(steps(Some("GRS"), Walker::Operative, false), pair("F_GWGRS1", "F_GRGRS1"));
        assert_eq!(steps(Some("BRU"), Walker::Operative, false), pair("F_GWBRU1", "F_GRBRU1"));
        assert_eq!(steps(Some("WAT"), Walker::Operative, false), pair("F_GWWAT1", "F_GWWAT1"), "the walk's splash");
        assert_eq!(steps(Some("STE"), Walker::Operative, false), [None, None]);
        assert_eq!(steps(None, Walker::Operative, false), [None, None]);
    }

    #[test]
    fn pace_follows_speed_and_a_crouch_is_a_creep() {
        assert_eq!(Pace::of_speed(240.0, false), Pace::Walk);
        assert_eq!(Pace::of_speed(470.0, false), Pace::Run);
        assert_eq!(Pace::of_speed(100.0, false), Pace::Creep);
        assert_eq!(Pace::of_speed(470.0, true), Pace::Creep);
        assert!(Pace::Creep.loudness() < Pace::Walk.loudness());
        assert!(Pace::Creep.stride() < Pace::Walk.stride() && Pace::Walk.stride() < Pace::Run.stride());
    }

    // Every footstep the code can name is a file in the data
    #[test]
    fn every_step_the_code_can_name_is_a_sound_file() {
        let dir = std::path::Path::new("data/sound");
        if !dir.exists() {
            eprintln!("SKIPPED: no data/sound, so the footstep files are not checked");
            return;
        }
        let have: std::collections::HashSet<String> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_ascii_lowercase()).collect();
        let codes = ["rug", "con", "stp", "por", "wod", "met", "mst", "asp", "snd", "grs", "bru", "pud", "wat", "dry", "pls", "fab", "tir", "thn", "thk", "mwt", "ste", "ele", "snw", "sgl", "brg", "ice", "mud", "gla"];
        let mut checked = 0;
        for code in codes {
            for who in [Walker::Operative, Walker::Terrorist, Walker::Bystander] {
                for alone in [true, false] {
                    for name in steps(Some(code), who, alone).into_iter().flatten() {
                        assert!(have.contains(&name.to_ascii_lowercase()), "{name} is not in data/sound");
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 100);
    }

    #[test]
    fn real_stp_files_parse() {
        let dir = std::path::Path::new("data/map");
        if !dir.exists() {
            eprintln!("SKIPPED: no data/map, so no real .stp file is read");
            return;
        }
        let mut files = 0;
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let Ok(sub) = std::fs::read_dir(entry.path()) else { continue };
            for f in sub.flatten() {
                if f.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("stp")) {
                    let bytes = std::fs::read(f.path()).unwrap();
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let lines = text.lines().filter(|l| l.to_ascii_lowercase().contains(".bmp") || l.to_ascii_lowercase().contains(".tga")).count();
                    let s = Surfaces::parse(&text);
                    assert!(s.len() * 100 >= lines * 97, "{}: {} of {lines} lines read", f.path().display(), s.len());
                    files += 1;
                }
            }
        }
        assert!(files > 0, "no .stp files found");
    }
}
