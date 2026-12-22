//! Reader for actor files: team members' (`data/actor/*.act`), and terrorists' and hostages'
//! (`*.ter`, `*.hst`).
//!
//! These are text files with one value per line and a `//` comment naming
//! the field. Fields are matched by their comment, not by line position, since
//! only some of them are needed here: name, sex, model scale, the team members'
//! per-uniform face textures and the textures the others' models wear.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Default actor skill value when a file omits it
pub const DEFAULT_SKILL: f32 = 50.0;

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
    /// Their Aggression ("Agression" in the files), Leadership, Sniper, Grenades, Stealth,
    /// Demolitions and Electronics, out of 100.
    pub aggression: f32,
    pub leadership: f32,
    pub sniper: f32,
    pub grenades: f32,
    pub stealth: f32,
    pub demolitions: f32,
    pub electronics: f32,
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
    /// A team member's pictures on the member page (bitmaps by name, no extension): the small face
    /// of the second line (a strip of three 19 x 19 faces), and the portrait of the fourth line,
    /// which the leader's row shows
    pub small_face: Option<String>,
    pub leader_face: Option<String>,
    /// A terrorist's file that says `alternatevoice` and then 1 (after its "Is terrorist threat"
    /// line): it shouts in the second terrorist voice (`voice::TerroristVoice::Second`)
    pub alternate_voice: bool,
    /// A hostage's `Is escortable` line (after its `plus` word): 0 for an innocent bystander who
    /// is never taken along, 1 for a normal hostage; 1 without the line
    pub escortable: bool,
    /// A team member's "Radio voice pitch adjustment" line (1000 is normal), which his radio lines
    /// are played at (`voice::radio_rate`); none when the file has no such line
    pub radio_pitch: Option<f32>,
    /// A hostage's `Is terrorist threat` line: whether terrorists may count it an enemy; not set without the line
    pub terrorist_threat: bool,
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
        assault: DEFAULT_SKILL,
        stamina: DEFAULT_SKILL,
        self_control: DEFAULT_SKILL,
        aggression: DEFAULT_SKILL,
        leadership: DEFAULT_SKILL,
        sniper: DEFAULT_SKILL,
        grenades: DEFAULT_SKILL,
        stealth: DEFAULT_SKILL,
        demolitions: DEFAULT_SKILL,
        electronics: DEFAULT_SKILL,
        hrt_face: None,
        camo_face: None,
        desert_face: None,
        winter_face: None,
        eyes: None,
        lips: None,
        chest: None,
        hair: None,
        small_face: None,
        leader_face: None,
        alternate_voice: false,
        escortable: true,
        radio_pitch: None,
        terrorist_threat: false,
    };

    // A bare word line with no comment, its value on the next line
    let mut words = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if words.by_ref().any(|l| l.eq_ignore_ascii_case("alternatevoice")) {
        actor.alternate_voice = words.next().and_then(|v| v.split("//").next()?.trim().parse::<i32>().ok()).is_some_and(|v| v != 0);
    }

    // The member page's pictures are the second and fourth lines, whatever their comments say
    let picture = |n: usize| text.lines().nth(n).and_then(|l| l.split('"').nth(1))
        .filter(|f| f.to_ascii_lowercase().ends_with(".bmp")).map(|f| f[..f.len() - 4].to_string());
    actor.small_face = picture(1);
    actor.leader_face = picture(3);

    let mut faces = 0;
    for line in text.lines() {
        let Some((value, comment)) = line.split_once("//") else { continue };
        let (value, comment) = (value.trim(), comment.trim().to_ascii_lowercase());
        let unquoted = value.trim_matches('"').to_string();

        if comment.starts_with("actor name") {
            actor.name = unquoted;
        // Most files write "Is terrorist threat", a few "Terrorist Threat"
        } else if comment.starts_with("is terrorist threat") || comment.starts_with("terrorist threat") {
            actor.terrorist_threat = value.parse::<i32>().is_ok_and(|v| v != 0);
        } else if comment.starts_with("is escortable") {
            if let Ok(v) = value.parse::<i32>() {
                actor.escortable = v != 0;
            }
        } else if comment.starts_with("radio voice pitch") {
            actor.radio_pitch = value.parse().ok();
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
        } else if let Some(stat) = if comment.starts_with("agression") || comment.starts_with("aggression") {
            Some(&mut actor.aggression)
        } else if comment.starts_with("leadership") {
            Some(&mut actor.leadership)
        } else if comment.starts_with("sniper") {
            Some(&mut actor.sniper)
        } else if comment.starts_with("grenades") {
            Some(&mut actor.grenades)
        } else if comment.starts_with("stealth") {
            Some(&mut actor.stealth)
        } else if comment.starts_with("demolitions") {
            Some(&mut actor.demolitions)
        } else if comment.starts_with("electronics") {
            Some(&mut actor.electronics)
        } else {
            None
        } {
            if let Ok(v) = value.parse() {
                *stat = v;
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
    read_all_in(crate::gamedata::list(dir))
}

// The actors among these files. The folder is listed over every layer, so a mod with an actor
// folder of its own adds to the base actors, a same name in the mod hiding the base's.
fn read_all_in(entries: Vec<PathBuf>) -> Vec<Actor> {
    let mut files: Vec<PathBuf> = entries.into_iter()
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
    for p in crate::gamedata::list(dir) {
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

    // An .act file in a layer's actor folder, holding this name
    fn act(root: &Path, file: &str, name: &str) {
        let path = root.join("actor").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("\"{name}\"\t// Actor Name\n")).unwrap();
    }

    #[test]
    fn a_layer_with_its_own_actor_folder_does_not_hide_the_bases() {
        let (base, top) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        act(base.path(), "Chavez.act", "base Chavez");
        act(base.path(), "Price.act", "base Price");
        act(top.path(), "CHAVEZ.ACT", "mod Chavez");
        act(top.path(), "Extra.act", "mod Extra");
        let layers = [top.path().to_path_buf(), base.path().to_path_buf()];
        let mut names: Vec<String> = read_all_in(crate::gamedata::list_from(&layers, "data/actor")).into_iter().map(|a| a.name).collect();
        names.sort();
        assert_eq!(names, ["base Price", "mod Chavez", "mod Extra"]);
    }

    #[test]
    fn the_member_pages_faces_are_the_second_and_fourth_lines() {
        let text = "\"Santiago Arnavisca\"\t// Actor Name\r\n\"arnavisf.bmp\"\t// Graphic of team member that appears in Team Window\r\n\
                    \"arnavism.bmp\"\t// new Team Window\r\n\"arnavisl.bmp\"\t// graphic of team member if a leader in action widget\r\n100\t// Health\r\n";
        let a = parse("arnavisc", text);
        assert_eq!((a.small_face.as_deref(), a.leader_face.as_deref()), (Some("arnavisf"), Some("arnavisl")));
        // A terrorist's file has no pictures there
        let t = parse("t", "\"Terrorist\"\t// Actor Name\n100\t// Health\n\"MALE\"\t// Sex\n1, 1, 1\t// Scale\n");
        assert_eq!((t.small_face, t.leader_face), (None, None));
    }

    #[test]
    fn a_terrorist_takes_the_second_voice_only_when_its_file_says_so_with_a_1() {
        let file = |tail: &str| format!("\"John Doe\"\t// Actor Name\n\"MALE\"\t\t// Sex, MALE or FEMALE\n0\t// Is terrorist threat\n{tail}");
        assert!(parse("t", &file("alternatevoice\r\n1\r\n1200\r\n")).alternate_voice);
        assert!(!parse("t", &file("alternatevoice\n0\n1200\n")).alternate_voice);
        assert!(!parse("t", &file("")).alternate_voice);
    }

    #[test]
    fn an_operatives_file_gives_his_radio_voice_pitch() {
        let file = |pitch: &str| format!("\"Ding Chavez\"\t// Actor Name\n82\t// Stealth\r\n{pitch}\"chavez.bmp\"\t// Headshot\r\n");
        assert_eq!(parse("a", &file("1060\t\t// Radio voice pitch adjustment (1000 = normal)\r\n")).radio_pitch, Some(1060.0));
        assert_eq!(parse("a", &file("900\t\t// Radio voice pitch adjustment (1000 = normal)\r\n")).radio_pitch, Some(900.0));
        // No such line (a terrorist's or hostage's file): none, which the radio plays as normal
        assert_eq!(parse("a", &file("")).radio_pitch, None);
    }

    #[test]
    fn a_hostages_file_says_whether_it_can_be_escorted() {
        let file = |tail: &str| format!("\"John Doe\"\t// Actor Name\n\"MALE\"\t\t// Sex, MALE or FEMALE\n1\t// Is terrorist threat\n{tail}");
        assert!(!parse("h", &file("plus\r\n0\t// Is escortable (0 for innocent bystanders, 1 for normal hostage)\r\n")).escortable);
        assert!(parse("h", &file("plus\r\n1\t// Is escortable (0 for innocent bystanders, 1 for normal hostage)\r\n")).escortable);
        // No such line: escortable
        assert!(parse("h", &file("")).escortable);
    }

    #[test]
    fn a_hostages_file_says_whether_it_is_a_terrorist_threat() {
        let file = |threat: &str| format!("\"John Doe\"\t// Actor Name\n\"MALE\"\t\t// Sex, MALE or FEMALE\n{threat}plus\r\n1\t// Is escortable (0 for innocent bystanders, 1 for normal hostage)\r\n");
        assert!(parse("h", &file("1\t// Is terrorist threat\r\n")).terrorist_threat);
        assert!(!parse("h", &file("0\t// Is terrorist threat\r\n")).terrorist_threat);
        // No such line: not a threat
        assert!(!parse("h", &file("")).terrorist_threat);
        // Some files write the line's comment without "Is"
        assert!(parse("h", &file("1\t\t// Terrorist Threat\r\n")).terrorist_threat);
        assert!(!parse("h", &file("0\t\t// Terrorist Threat\r\n")).terrorist_threat);
    }

    // Of the 358 hostage files shipped, 292 say the hostage is a terrorist threat and 66 that it is not
    #[test]
    fn the_shipped_hostage_files_hold_292_threats_of_358() {
        let Ok(dir) = std::fs::read_dir("data/actor") else {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and data/actor is missing");
            return;
        };
        let hostages: Vec<Actor> = dir.filter_map(|e| e.ok()).map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("hst"))).filter_map(|p| read(&p).ok()).collect();
        let threats = hostages.iter().filter(|a| a.terrorist_threat).count();
        assert_eq!((threats, hostages.len()), (292, 358));
    }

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
