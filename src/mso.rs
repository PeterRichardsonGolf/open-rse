//! The mission objects (`data/actor/*.mso`): what a mission's bombs, phones, panels and switches
//! are. Each is text with `//` comments, its values in a fixed order, one to a line: the kind of
//! objective, the model drawn before the objective is done and the one after, the 2D and 3D
//! collision kinds, the destroy category and what destroying it does, the skill the work wants and
//! its least time in seconds, then four sounds (while worked, when shot, when destroyed, when
//! done) and whether the first one loops (0 or 1).

/// One `.mso` file
#[derive(Clone, Debug, PartialEq)]
pub struct MsoObject {
    /// "Disarm Bomb", "Plant Bug", "Switch", ...
    pub objective: String,
    /// The model files (in `data/model`) drawn before and after the objective is done
    pub model_before: String,
    pub model_after: String,
    pub collision_2d: String,
    pub collision_3d: String,
    /// "medium", "indestructible", "none", ...
    pub destroy_category: String,
    /// "large explosion", ...
    pub destroy_action: String,
    /// "demolitions", "electronics", ...
    pub skill: String,
    /// Seconds the work takes at the least
    pub minimum_time: f32,
    pub sound_operating: String,
    pub sound_shot: String,
    pub sound_destroyed: String,
    pub sound_completed: String,
    /// The operating sound loops
    pub looping: bool,
}

/// The values of `text`, one a line, without their `//` comments or quotes; blank lines skipped
fn values(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines()
        .map(|l| l.split("//").next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .map(|l| l.trim_matches('"').to_string())
}

/// Reads one `.mso` file's bytes
pub fn read(bytes: &[u8]) -> Result<MsoObject, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut v = values(&text);
    let mut next = |what: &str| v.next().ok_or_else(|| format!("the object file ends where {what} should be"));
    let objective = next("the objective's kind")?;
    let model_before = next("the model before")?;
    let model_after = next("the model after")?;
    let collision_2d = next("the 2D collision")?;
    let collision_3d = next("the 3D collision")?;
    let destroy_category = next("the destroy category")?;
    let destroy_action = next("the destroy action")?;
    let skill = next("the skill")?;
    let time = next("the minimum time")?;
    let minimum_time = time.parse().map_err(|_| format!("the minimum time {time:?} is not a number"))?;
    let sound_operating = next("the operating sound")?;
    let sound_shot = next("the sound when shot")?;
    let sound_destroyed = next("the destroy sound")?;
    let sound_completed = next("the completed sound")?;
    let looping = next("whether the sound loops")?;
    let looping = match looping.as_str() {
        "0" => false,
        "1" => true,
        other => return Err(format!("whether the sound loops is {other:?}, not 0 or 1")),
    };
    Ok(MsoObject {
        objective, model_before, model_after, collision_2d, collision_3d, destroy_category, destroy_action, skill,
        minimum_time, sound_operating, sound_shot, sound_destroyed, sound_completed, looping,
    })
}

/// The object file `name` (as a mission's `.mdf` names it) in `data/actor`, in whatever case the
/// file is; none for a name that is not an object file
pub fn find(name: &str) -> Option<std::path::PathBuf> {
    let is_object = std::path::Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("mso"));
    is_object.then(|| crate::util::find_named(std::path::Path::new("data/actor"), name)).flatten()
}

/// The sound the object file `name` plays while its object waits to be done; none when it names none
pub fn operating_sound(name: &str) -> Option<String> {
    let sound = read(&std::fs::read(find(name)?).ok()?).ok()?.sound_operating;
    (!sound.is_empty() && !sound.eq_ignore_ascii_case("none")).then_some(sound)
}

impl MsoObject {
    /// The model drawn now: the one after once the objective is done
    pub fn model(&self, done: bool) -> &str {
        if done { &self.model_after } else { &self.model_before }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rm10c4_mso() {
        // The game's own file, where the data is there
        let Some(path) = crate::util::find_named(std::path::Path::new("data/actor"), "rm10c4.mso") else { return };
        let o = read(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(o.objective, "Disarm Bomb");
        assert_eq!((o.model_before.as_str(), o.model_after.as_str()), ("c4.rob", "c4.rob"));
        assert_eq!((o.collision_2d.as_str(), o.collision_3d.as_str()), ("none", "cylinder"));
        assert_eq!((o.destroy_category.as_str(), o.destroy_action.as_str()), ("medium", "large explosion"));
        assert_eq!((o.skill.as_str(), o.minimum_time), ("demolitions", 8.0));
        assert_eq!(o.sound_shot, "C_BLMTTK.WAV");
        assert_eq!(o.sound_completed, "BOMB.wav");
        assert!(!o.looping);
        // Its model is a model the game reads
        let model = crate::util::find_named(std::path::Path::new("data/model"), &o.model_before).expect("c4.rob in data/model");
        let m = crate::map::read_model(&model).expect("c4.rob reads");
        assert!(m.geometries.objects.iter().any(|ob| !ob.vertices.is_empty()));
    }

    #[test]
    fn every_mso_in_the_data_reads() {
        let Ok(dir) = std::fs::read_dir("data/actor") else { return };
        let mut n = 0;
        for e in dir.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mso")) {
                let bytes = std::fs::read(&p).unwrap();
                read(&bytes).unwrap_or_else(|err| panic!("{}: {err}", p.display()));
                n += 1;
            }
        }
        assert!(n > 0 || !std::path::Path::new("data/actor").exists());
    }

    #[test]
    fn a_short_file_or_a_bad_number_is_an_error() {
        assert!(read(b"\"Disarm Bomb\"\nc4.rob\n").is_err());
        let bad = "\"Switch\"\na.rob\nb.rob\n\"none\"\n\"none\"\n\"none\"\n\"none\"\n\"none\"\nsoon\n\"a\"\n\"b\"\n\"c\"\n\"d\"\n0\n";
        assert!(read(bad.as_bytes()).unwrap_err().contains("minimum time"));
    }

    #[test]
    fn the_model_after_shows_once_done() {
        let text = "\"Switch\" // k\r\n\r\nup.rob\t// before\r\ndown.rob // after\r\n\"none\"\n\"box\"\n\"indestructible\"\n\"none\"\n\"electronics\"\n1.0\n\"a.wav\"\n\"b.wav\"\n\"c.wav\"\n\"d.wav\"\n1\n";
        let o = read(text.as_bytes()).unwrap();
        assert_eq!((o.model(false), o.model(true)), ("up.rob", "down.rob"));
        assert!(o.looping);
        assert_eq!(o.minimum_time, 1.0);
    }
}
