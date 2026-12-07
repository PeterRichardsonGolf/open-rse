//! Surface sounds: what the floor is made of, from the `.stp` file next to the MAP, and the
//! footstep sound each kind of floor gives.
//!
//! ```text
//! 01_planks.bmp           WOD      a texture's file name, then a three-letter code
//! Stainless Steel.bmp     STE      (the name may hold spaces)
//! ```
//!
//! The code is the kind of material the texture is. The original's footstep sounds are named
//! for who steps, how and on what: `F_HWCON1.WAV` is a hero's (`H`) walking (`W`) step on
//! concrete (`CON`); `R` is running. A terrorist's are `F_TWINT1`..`3` (`T`), a hostage's
//! `F_BWINT1`..`3` (`B`), and on open ground everyone's are `F_GWGRS1` and its like (`G`).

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

    /// The three letters the sound files call it, for the floors that have a step of their own
    fn ground(self) -> Option<&'static str> {
        match self {
            Floor::Grass => Some("GRS"),
            Floor::Brush => Some("BRU"),
            Floor::Sand => Some("SND"),
            Floor::Snow => Some("SNW"),
            Floor::Mud => Some("MUD"),
            Floor::Puddle => Some("PUD"),
            Floor::Water => Some("WAT"),
            Floor::Ice => Some("ICE"),
            _ => None,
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

/// The footstep sound file for a step. `variant` picks among the three a terrorist's and a
/// hostage's have.
pub fn footstep(floor: Floor, who: Walker, pace: Pace, variant: u32) -> String {
    let gait = if pace == Pace::Run { 'R' } else { 'W' };
    if let Some(ground) = floor.ground() {
        // There is no running in water of its own: the walk's splash does for both
        let gait = if floor == Floor::Water { 'W' } else { gait };
        return format!("F_G{gait}{ground}1.WAV");
    }
    let n = variant % 3 + 1;
    match who {
        Walker::Operative => {
            let code = match floor {
                Floor::Metal => "MET",
                Floor::Wood => "WOD",
                Floor::Rug => "RUG",
                Floor::Asphalt => "ASP",
                _ => "CON",
            };
            format!("F_H{gait}{code}1.WAV")
        }
        Walker::Terrorist => {
            // Carpet and boards are quiet, concrete and asphalt carry, and metal rings
            let kind = match floor {
                Floor::Rug | Floor::Wood => "INT",
                Floor::Metal => "HEQ",
                _ => "LEQ",
            };
            format!("F_T{gait}{kind}{n}.WAV")
        }
        Walker::Bystander => format!("F_B{gait}INT{n}.WAV"),
    }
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

    pub fn read(path: &std::path::Path) -> Option<Surfaces> {
        let bytes = std::fs::read(path).ok()?;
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
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn an_operatives_footsteps_are_named_for_the_floor_and_the_pace() {
        assert_eq!(footstep(Floor::Wood, Walker::Operative, Pace::Walk, 0), "F_HWWOD1.WAV");
        assert_eq!(footstep(Floor::Wood, Walker::Operative, Pace::Run, 2), "F_HRWOD1.WAV");
        assert_eq!(footstep(Floor::Concrete, Walker::Operative, Pace::Creep, 0), "F_HWCON1.WAV");
        assert_eq!(footstep(Floor::Asphalt, Walker::Operative, Pace::Run, 0), "F_HRASP1.WAV");
        // Ground has the same steps for everyone
        assert_eq!(footstep(Floor::Grass, Walker::Operative, Pace::Run, 0), "F_GRGRS1.WAV");
        assert_eq!(footstep(Floor::Grass, Walker::Terrorist, Pace::Run, 1), "F_GRGRS1.WAV");
        assert_eq!(footstep(Floor::Water, Walker::Bystander, Pace::Run, 0), "F_GWWAT1.WAV");
    }

    #[test]
    fn terrorists_and_hostages_have_three_steps_each() {
        let names: std::collections::HashSet<String> = (0..6).map(|v| footstep(Floor::Rug, Walker::Terrorist, Pace::Walk, v)).collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains("F_TWINT1.WAV") && names.contains("F_TWINT3.WAV"));
        assert_eq!(footstep(Floor::Metal, Walker::Terrorist, Pace::Run, 1), "F_TRHEQ2.WAV");
        assert_eq!(footstep(Floor::Concrete, Walker::Bystander, Pace::Run, 0), "F_BRINT1.WAV");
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
        let floors = [Floor::Concrete, Floor::Metal, Floor::Wood, Floor::Rug, Floor::Asphalt, Floor::Grass, Floor::Brush, Floor::Sand, Floor::Snow, Floor::Mud, Floor::Puddle, Floor::Water, Floor::Ice];
        for floor in floors {
            for who in [Walker::Operative, Walker::Terrorist, Walker::Bystander] {
                for pace in [Pace::Creep, Pace::Walk, Pace::Run] {
                    for v in 0..3 {
                        let name = footstep(floor, who, pace, v);
                        assert!(have.contains(&name.to_ascii_lowercase()), "{name} is not in data/sound");
                    }
                }
            }
        }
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
