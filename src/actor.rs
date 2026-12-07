//! Reader for actor files: team members' (`data/actor/*.act`), and terrorists' and hostages'
//! (`*.ter`, `*.hst`).
//!
//! These are text files with one value per line and a `//` comment naming
//! the field. Fields are matched by their comment, not by line position, since
//! only some of them are needed here: name, sex, model scale, the team members'
//! per-uniform face textures and the textures the others' models wear.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sex {
    Male,
    Female,
}

#[derive(Clone, Debug)]
pub struct Actor {
    /// File stem, e.g. `Chavez`
    pub id: String,
    /// Display name, e.g. `Ding Chavez`
    pub name: String,
    pub sex: Sex,
    /// Per-axis model scale
    pub scale: [f32; 3],
    /// Their Assault skill, out of 100: how well they shoot
    pub assault: f32,
    /// Their Stamina, out of 100: how many wounds they take before they fall
    pub stamina: f32,
    /// Their Self-control, out of 100: how soon they shoot
    pub self_control: f32,
    /// Face texture file names (`.bmp` in the file; the game data has them as
    /// `.rsb` in `data/texture/faces`)
    pub hrt_face: Option<String>,
    pub camo_face: Option<String>,
    pub desert_face: Option<String>,
    pub winter_face: Option<String>,
    /// The textures a terrorist's or hostage's model wears for its eyes, lips, chest and hair,
    /// in place of the model's own
    pub eyes: Option<String>,
    pub lips: Option<String>,
    pub chest: Option<String>,
    pub hair: Option<String>,
}

/// Which of a team member's faces a uniform's face patch wears
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceSlot {
    Hrt,
    Camo,
    Desert,
    Winter,
}

/// The face a part of a uniform shows, if it is the face patch: the original matches the
/// part's texture name against `hrt_face` (and `hrt_light_face`), `camo_head`, `des_head` and
/// `snow_head`, and puts the actor's face for that uniform there
pub fn face_slot(material: &str) -> Option<FaceSlot> {
    let name = material.to_ascii_lowercase();
    [("hrt_face", FaceSlot::Hrt), ("hrt_light_face", FaceSlot::Hrt), ("camo_head", FaceSlot::Camo), ("des_head", FaceSlot::Desert), ("snow_head", FaceSlot::Winter)]
        .into_iter().find(|(key, _)| name.contains(key)).map(|(_, slot)| slot)
}

impl Actor {
    /// The face this team member shows in a uniform's face patch of this kind
    pub fn face(&self, slot: FaceSlot) -> Option<&str> {
        match slot {
            FaceSlot::Hrt => self.hrt_face.as_deref(),
            FaceSlot::Camo => self.camo_face.as_deref(),
            FaceSlot::Desert => self.desert_face.as_deref(),
            FaceSlot::Winter => self.winter_face.as_deref(),
        }
    }

    /// The texture this actor wears on a part of their model whose own is `material`, if not
    /// the part's own: their face on a uniform's face patch (see `face_slot`), and a
    /// terrorist's or hostage's eyes, lips, chest and hair where the part's name has `_teyes`,
    /// `_heyes` and the like
    pub fn texture_for(&self, material: &str) -> Option<&str> {
        if let Some(face) = face_slot(material).and_then(|s| self.face(s)) {
            return Some(face);
        }
        let name = material.to_ascii_lowercase();
        let slots = [("eyes", &self.eyes), ("lips", &self.lips), ("chest", &self.chest), ("hair", &self.hair)];
        slots.into_iter()
            .find(|(slot, _)| name.contains(&format!("_t{slot}")) || name.contains(&format!("_h{slot}")))
            .and_then(|(_, t)| t.as_deref())
    }
}

pub fn read(path: &Path) -> Result<Actor> {
    let bytes = crate::gamedata::read(path)
        .with_context(|| format!("could not read {}", path.display()))?;
    let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(parse(&id, &String::from_utf8_lossy(&bytes)))
}

pub fn parse(id: &str, text: &str) -> Actor {
    let mut actor = Actor {
        id: id.to_string(),
        name: id.to_string(),
        sex: Sex::Male,
        scale: [1.0; 3],
        assault: 50.0,
        stamina: 50.0,
        self_control: 50.0,
        hrt_face: None,
        camo_face: None,
        desert_face: None,
        winter_face: None,
        eyes: None,
        lips: None,
        chest: None,
        hair: None,
    };

    let mut faces = 0;
    for line in text.lines() {
        let Some((value, comment)) = line.split_once("//") else { continue };
        let (value, comment) = (value.trim(), comment.trim().to_ascii_lowercase());
        let unquoted = value.trim_matches('"').to_string();

        if comment.starts_with("actor name") {
            actor.name = unquoted;
        } else if comment.starts_with("sex") {
            actor.sex = if unquoted.eq_ignore_ascii_case("female") { Sex::Female } else { Sex::Male };
        } else if comment.starts_with("assault") {
            if let Ok(v) = value.parse() {
                actor.assault = v;
            }
        } else if comment.starts_with("self-control") {
            if let Ok(v) = value.parse() {
                actor.self_control = v;
            }
        } else if comment.starts_with("stamina") {
            if let Ok(v) = value.parse() {
                actor.stamina = v;
            }
        } else if comment.starts_with("scale") {
            // Team members' are written 1, .97, 1 and the others' 1.00 1.00 1.0
            let v: Vec<f32> = value.split([',', ' ', '\t']).filter_map(|n| n.trim().parse().ok()).collect();
            if v.len() == 3 {
                actor.scale = [v[0], v[1], v[2]];
            }
        } else if comment.contains("face texture") {
            // The four faces are read in turn, whatever their comments say: the reserves'
            // third is "Camo heavy", and it is their desert face (the original keeps them side by
            // side in the actor)
            faces += 1;
            let face = (!unquoted.is_empty()).then_some(unquoted);
            match faces {
                1 => actor.hrt_face = face,
                2 => actor.camo_face = face,
                3 => actor.desert_face = face,
                4 => actor.winter_face = face,
                _ => {}
            }
        } else if let Some(slot) = ["eye", "lip", "chest", "hair"].iter().position(|s| comment.starts_with(&format!("{s} texture"))) {
            // none.bmp leaves the model's own
            let texture = (!unquoted.eq_ignore_ascii_case("none.bmp") && !unquoted.is_empty()).then_some(unquoted);
            *[&mut actor.eyes, &mut actor.lips, &mut actor.chest, &mut actor.hair][slot] = texture;
        }
    }
    actor
}

/// All actors in a directory, sorted by file name
pub fn read_all(dir: &Path) -> Vec<Actor> {
    let Ok(entries) = crate::gamedata::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("act")))
        .collect();
    files.sort();
    files.iter().filter_map(|f| read(f).ok()).collect()
}

/// The `.rsb` for a face texture name such as `chavez_hrt_face.bmp` in `dir`,
/// found without regard to case, and the matching `_blink` texture if one
/// exists.
pub fn find_face_textures(dir: &Path, face: &str) -> Option<(PathBuf, Option<PathBuf>)> {
    let stem = Path::new(face).file_stem()?.to_string_lossy().to_lowercase();
    let blink_stem = format!("{stem}_blink");
    let mut main = None;
    let mut blink = None;
    for p in crate::gamedata::read_dir(dir).ok()?.flatten().map(|e| e.path()) {
        if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("rsb")) {
            continue;
        }
        let s = p.file_stem()?.to_string_lossy().to_lowercase();
        if s == stem {
            main = Some(p);
        } else if s == blink_stem {
            blink = Some(p);
        }
    }
    main.map(|m| (m, blink))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fields_by_comment() {
        let text = "\"Ding Chavez\"\t// Actor Name\n\"MALE\"\t// Sex, MALE or FEMALE\n\
                    1, .97, 1\t// Scale\n\"chavez_hrt_face.bmp\"\t// HRT light face texture\n\
                    \"chavez_camo_head.bmp\"\t// Camo light face texture\n\
                    \"chavez_des_head.bmp\"\t// Desert light face texture\n";
        let a = parse("Chavez", text);
        assert_eq!(a.name, "Ding Chavez");
        assert_eq!(a.sex, Sex::Male);
        assert_eq!(a.scale, [1.0, 0.97, 1.0]);
        assert_eq!(a.hrt_face.as_deref(), Some("chavez_hrt_face.bmp"));
        assert_eq!(a.camo_face.as_deref(), Some("chavez_camo_head.bmp"));
        assert_eq!(a.desert_face.as_deref(), Some("chavez_des_head.bmp"));
        assert_eq!(a.winter_face, None);
    }

    #[test]
    fn a_terrorist_wears_their_own_eyes_and_lips() {
        let text = "1.00 1.00 1.0\t// Scale\n\"arab_cat1_teyes_2.rsb\"\t// Eye texture\n\
                    \"none.bmp\"\t// Lip texture\n\"arab_cat1_tchest.rsb\"\t// Chest texture\n\
                    \"arab_cat1_thair_2.rsb\"\t// Hair texture\n";
        let a = parse("TER_arab_cat1_03", &format!("{text}25\t\t// Assault\n"));
        assert_eq!((a.scale, a.assault), ([1.0; 3], 25.0));
        assert_eq!(a.texture_for("arab_cat1_teyes.bmp"), Some("arab_cat1_teyes_2.rsb"));
        // none.bmp keeps the model's own, and other parts keep theirs
        assert_eq!(a.texture_for("arab_cat1_tlips.bmp"), None);
        assert_eq!(a.texture_for("arab_cat1_head.bmp"), None);
        assert_eq!(a.texture_for("rus_gen_hhair.bmp"), Some("arab_cat1_thair_2.rsb"));
    }

    // Each uniform's face patch wears the face its actor has for that uniform; the
    // balaclava (hrt_light_head) and the arctic hood's face (arctic_medium_face) keep theirs
    #[test]
    fn a_team_member_wears_the_face_for_the_uniform() {
        let text = "\"chavez_hrt_face.bmp\"\t// HRT light face texture\n\
                    \"chavez_camo_head.bmp\"\t// Camo light face texture\n\
                    \"chavez_des_head.bmp\"\t// Desert light face texture\n\
                    \"chavez_snow_head.bmp\"\t// Winter light face texture\n";
        let a = parse("Chavez", text);
        assert_eq!(a.texture_for("hrt_face.BMP"), Some("chavez_hrt_face.bmp"));
        assert_eq!(a.texture_for("camo_head.bmp"), Some("chavez_camo_head.bmp"));
        assert_eq!(a.texture_for("des_head.BMP"), Some("chavez_des_head.bmp"));
        assert_eq!(a.texture_for("snow_heaD.BMP"), Some("chavez_snow_head.bmp"));
        for own in ["hrt_light_head.BMP", "arctic_medium_face.bmp", "grey_armpatch.BMP", "hrt_m_glass.BMP"] {
            assert_eq!(a.texture_for(own), None, "{own}");
        }
        // The reserves' faces go by their place, not their comments
        let reserve = parse("RsrvAslt", "\"Reserve_hrt_face.bmp\"\t// HRT Light and HRT Medium face texture\n\
                                         \"Reserve_camo_head.bmp\"\t// Camo light face texture\n\
                                         \"Reserve_des_head.bmp\"\t// Camo heavy face texture\n\
                                         \"Reserve_snow_head.bmp\"\t// Winter heavy face texture\n");
        assert_eq!([reserve.face(FaceSlot::Hrt), reserve.face(FaceSlot::Camo), reserve.face(FaceSlot::Desert), reserve.face(FaceSlot::Winter)],
                   [Some("Reserve_hrt_face.bmp"), Some("Reserve_camo_head.bmp"), Some("Reserve_des_head.bmp"), Some("Reserve_snow_head.bmp")]);
        assert_eq!(face_slot("HRT_face.bmp"), Some(FaceSlot::Hrt));
        assert_eq!(face_slot("hrt_m_torso.bmp"), None);
    }

    #[test]
    fn every_actor_file_has_an_hrt_face_that_exists() {
        let actors = read_all(Path::new("data/actor"));
        if actors.is_empty() {
            eprintln!("skipping: data/actor not found");
            return;
        }
        assert_eq!(actors.len(), 30);
        for a in &actors {
            let face = a.hrt_face.as_deref().unwrap_or_else(|| panic!("{} has no HRT face", a.id));
            assert!(
                find_face_textures(Path::new("data/texture/faces"), face).is_some(),
                "{}: {face} not found", a.id
            );
        }
    }

    #[test]
    fn chavez_has_a_blink_texture() {
        let Some((main, blink)) = find_face_textures(Path::new("data/texture/faces"), "chavez_hrt_face.bmp")
        else { return };
        assert!(main.exists());
        assert!(blink.is_some_and(|b| b.exists()));
    }
}
