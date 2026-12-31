//! Weapon definitions (`data/kit/*.wpn`).
//!
//! Text files with one value per line and no field names.
//! Only the fields worked out so far are read.
//! The first two integer-only lines give the magazine size and the rate of fire in rounds a
//! minute (the sniper rifles and pistols, which only fire singly, have 1).
//! The line after them has four numbers, each 1 or 0: the first nothing reads, then single
//! shots, a burst of three and full auto, for which ways it fires (the sounds that follow
//! agree: a gun has no sound for a mode it cannot fire in).
//! The six sounds after it are a single shot, a burst of three, full auto, the end of full auto,
//! a magazine going in, and a spent casing landing on the floor.
//! The first `.wav` names the sound of a shot.
//! The three lines before the model give the kind of weapon, how it reloads and how it is held.
//! The first quoted `.qob` names the model file.
//! The first line of three numbers after it gives the muzzle offset in model space.
//! The eight lines after the ammunition's name give its spread (see `sim::aim`).
//! The line after those gives the size of the muzzle flash. Then come how many zooms the sight
//! has and each one's factor, a flag and a number nothing reads yet, and last the name of the
//! reticle (`data/kit/reticules.txt`).

use std::path::Path;

use anyhow::{Context, Result};

use crate::sim::aim::Gun;

#[derive(Clone, Debug)]
pub struct Weapon {
    /// The first line: the key of its name in the string table
    pub id: String,
    /// The file's name without its extension, when read from a file (the name's fallback)
    pub file: String,
    pub magazine: u32,
    /// Rounds a minute with the trigger held. 1 for a gun that only fires singly.
    pub rate: u32,
    /// Which ways it fires
    pub modes: Modes,
    /// The sounds of a burst of three, of full auto, of its end, and of a magazine going in
    pub burst_sound: Option<String>,
    pub auto_sound: Option<String>,
    pub end_sound: Option<String>,
    pub mag_sound: Option<String>,
    /// The name of its reticle, in lowercase
    pub reticle: String,
    /// Model file name, e.g. `rsw_mp5k.qob`
    pub model: String,
    /// Where bullets leave the weapon, in model space
    pub muzzle: [f32; 3],
    /// The sound of one shot
    pub sound: Option<String>,
    /// The sixth sound, a spent casing on the floor. None for a shotgun.
    pub shell_sound: Option<String>,
    /// "long arm", "compact", "machine pistol", "sniper" or "pistol"
    pub class: String,
    /// How it reloads: "subgun", "shotgun", "pistol" or "bolt action"
    pub reload_class: String,
    /// How it is held: "pistol", "compact", "subgun", "long arm" or "sniper"
    pub hold: String,
    /// The ammunition it fires, as the gunfire combat model names it (see `gfcm`)
    pub ammo: Option<String>,
    /// The round its kit names for it, if it names one (`choose`)
    pub chosen: Option<String>,
    /// A shotgun's list of its ammunitions, each with how many pellets it fires
    pub shells: Option<Vec<(String, u32)>>,
    /// How many pellets a shot fires, and how far apart: each goes off the aim by up to
    /// `pellet_spread` in 100 across and up
    pub pellets: u32,
    pub pellet_spread: f32,
    pub gun: Option<Gun>,
    pub flash_scale: f32,
    /// The sight's zoom factors, in the order of zooming in (1.25 on an assault rifle's sight, 6.0 on a scope)
    pub zooms: Vec<f32>,
    /// Fired through a suppressor, which the gunfire chart has its own ammunition for: the
    /// line after the zoom factors, 1 for a suppressed weapon
    pub suppressed: bool,
    /// What it weighs on the man who carries it: the number after the suppressor's
    pub encumbrance: u32,
    /// What a grenade launcher fires in place of a bullet
    pub launch: Option<Launch>,
}

/// The fire motion of a grenade launcher, whose file has the four values of its round
pub const LAUNCHER: &str = "grenade launcher";

/// The round of a grenade launcher, as its file has it
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    /// How fast it leaves, in units (centimeters) a second
    pub speed: f32,
    /// Seconds until it is armed
    pub arm: f32,
    /// Its model's file in `data/model`
    pub model: String,
    /// The class of its explosion, a record of `ecm.txt`
    pub explosion: String,
}

/// The ways a weapon fires
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// The safety flag of the file's line 6: a gun with none of the four flags has it too, as its only mode
    pub safety: bool,
    pub single: bool,
    pub burst: bool,
    pub auto: bool,
}

/// How the trigger fires a weapon
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Single,
    Burst,
    Auto,
    /// The trigger does nothing (`Sim::fire_select`)
    Safety,
}

impl Modes {
    /// The mode a weapon starts in: the fastest it has
    pub fn first(self) -> Mode {
        if self.auto { Mode::Auto } else if self.burst { Mode::Burst } else { Mode::Single }
    }

    /// The mode after `now` among those it has, in the order single, burst, auto
    pub fn next(self, now: Mode) -> Mode {
        let has = |m: Mode| match m { Mode::Single => self.single, Mode::Burst => self.burst, Mode::Auto => self.auto, Mode::Safety => false };
        let order = [Mode::Single, Mode::Burst, Mode::Auto];
        let at = order.iter().position(|&m| m == now).unwrap_or(0);
        (1..=3).map(|k| order[(at + k) % 3]).find(|&m| has(m)).unwrap_or(now)
    }

    /// Whether it has `mode`
    pub fn has(self, mode: Mode) -> bool {
        match mode { Mode::Safety => self.safety, Mode::Single => self.single, Mode::Burst => self.burst, Mode::Auto => self.auto }
    }

    /// The fastest mode it has: auto, else burst, else single, else safety (`Sim::fire_select`)
    pub fn fastest(self) -> Mode {
        if self.auto { Mode::Auto } else if self.burst { Mode::Burst } else if self.single { Mode::Single } else { Mode::Safety }
    }

    /// The mode after `now` with the fire mode key (`Sim::fire_select`): safety, single, burst, auto, safety, skipping
    /// those it lacks. A gun that stands on a mode it lacks (every gun can be set to safety) leaves it for the next it has.
    pub fn cycle(self, now: Mode) -> Mode {
        let order = [Mode::Safety, Mode::Single, Mode::Burst, Mode::Auto];
        let at = order.iter().position(|&m| m == now).unwrap_or(0);
        (1..=4).map(|k| order[(at + k) % 4]).find(|&m| self.has(m)).unwrap_or(now)
    }

    /// The mode the men's brains press the key to (`Sim::fire_select`): auto, else burst, else single, never safety; a
    /// Snipe shooter wants single where the gun has it
    pub fn brain_wants(self, snipe_shooter: bool) -> Mode {
        if snipe_shooter && self.single {
            Mode::Single
        } else if self.auto {
            Mode::Auto
        } else if self.burst {
            Mode::Burst
        } else {
            Mode::Single
        }
    }
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self { Mode::Single => "SINGLE", Mode::Burst => "BURST", Mode::Auto => "AUTO", Mode::Safety => "SAFETY" }
    }

    /// The same in small letters, for the logs
    pub fn word(self) -> &'static str {
        match self { Mode::Single => "single", Mode::Burst => "burst", Mode::Auto => "auto", Mode::Safety => "safety" }
    }
}

impl Weapon {
    /// Loads the round a kit names for the gun. "default", "[N/A]" and nothing leave its own. Whether the gunfire chart
    /// has the round is asked when it is fired (`Sim::fires`).
    pub fn choose(&mut self, round: &str) {
        let own = round.is_empty() || ["default", "[N/A]"].iter().any(|w| round.eq_ignore_ascii_case(w));
        self.chosen = (!own).then(|| round.to_string());
    }

    /// The zoom steps a weapon's file lists, in order (empty when it has none). Every factor is
    /// a real zoom step, including an assault rifle's 1.25.
    pub fn scope_zooms(&self) -> Vec<f32> {
        self.zooms.clone()
    }

    /// The name the screen shows: the string table's text for its key ("MP5K-PDW"), else its
    /// file's name ("PW_MP5K"), else the key
    pub fn display_name(&self) -> String {
        let named = texts().get(&self.id).filter(|t| !t.is_empty()).cloned();
        named.unwrap_or_else(|| if self.file.is_empty() { self.id.clone() } else { self.file.to_ascii_uppercase() })
    }

    /// Which pose the gun is held in when seen from behind
    pub fn gun_class(&self) -> crate::fov::GunClass {
        crate::fov::GunClass::of(&self.class, &self.reload_class, &self.hold)
    }

    /// Seconds between rounds as the file's rate of fire has it. A gun that only fires singly
    /// has no rate in its file: the guess of `interval` stands for it.
    pub fn cycle(&self) -> f32 {
        if self.rate > 1 { 60.0 / self.rate as f32 } else { self.interval() }
    }

    /// Seconds between shots with the trigger held. The file does not say it plainly, so these
    /// are guesses by the kind of weapon: the automatics at 600 rounds a minute.
    pub fn interval(&self) -> f32 {
        match (self.class.as_str(), self.reload_class.as_str()) {
            (_, "shotgun") => 0.8,
            (_, "bolt action") => 1.5,
            ("sniper", _) => 0.6,
            ("pistol", _) => 0.3,
            _ => 0.1,
        }
    }
}

/// The guns of a kit from `dir`: each file with its spare magazines. A file that cannot be read
/// is left out, as are guns past a primary and a secondary.
pub fn read_kit(dir: &Path, kit: &[(String, u32)]) -> Vec<(std::rc::Rc<Weapon>, u32)> {
    read_kit_loaded(dir, kit, &[])
}

/// `read_kit`, each gun loaded with the round the kit names for it, in the same order
pub fn read_kit_loaded(dir: &Path, kit: &[(String, u32)], rounds: &[String]) -> Vec<(std::rc::Rc<Weapon>, u32)> {
    kit.iter().take(2).enumerate().filter_map(|(k, (file, spare))| {
        let path = crate::gamedata::resolve(&dir.join(file))?;
        match read(&path) {
            Ok(mut w) => {
                w.choose(rounds.get(k).map_or("", String::as_str));
                Some((std::rc::Rc::new(w), *spare))
            }
            Err(e) => {
                eprintln!("{e:#}");
                None
            }
        }
    }).collect()
}

pub fn read(path: &Path) -> Result<Weapon> {
    let bytes = crate::gamedata::read(path).with_context(|| format!("could not read {}", path.display()))?;
    let mut weapon = parse(&String::from_utf8_lossy(&bytes)).with_context(|| format!("{}", path.display()))?;
    weapon.file = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    Ok(weapon)
}

/// The selected language's strings for weapon and equipment names.
pub fn texts() -> std::sync::Arc<std::collections::HashMap<String, String>> {
    crate::shell::tables::game_strings()
}

pub fn parse(text: &str) -> Result<Weapon> {
    // A comment may follow any value, and lines may be left empty
    let lines: Vec<&str> = text.lines().map(|l| uncommented(l).trim()).filter(|l| !l.is_empty()).collect();
    let id = lines.first().copied().unwrap_or_default().to_string();

    let ints: Vec<u32> = lines.iter().filter_map(|l| l.parse::<u32>().ok()).take(2).collect();
    let [magazine, rate] = ints[..] else { anyhow::bail!("magazine and rate of fire not found") };
    let rate_at = lines.iter().enumerate().filter(|(_, l)| l.parse::<u32>().is_ok()).nth(1).map(|(i, _)| i);
    let flags: Vec<u32> = rate_at.and_then(|i| lines.get(i + 1)).map_or_else(Vec::new, |l| l.split_whitespace().filter_map(|n| n.parse().ok()).collect());
    let modes = match flags[..] {
        // With none of the four flags the gun has its safety only
        [safety, single, burst, auto] => Modes { safety: safety != 0 || single + burst + auto == 0, single: single != 0, burst: burst != 0, auto: auto != 0 },
        _ => Modes { single: true, ..Modes::default() },
    };

    let model_at = lines.iter().position(|l| {
        l.trim_matches('"').to_ascii_lowercase().ends_with(".qob") && l.starts_with('"')
    }).context("model not found")?;
    let model = lines[model_at].trim_matches('"').to_string();
    let word = |i: Option<usize>| i.and_then(|i| lines.get(i)).map_or_else(String::new, |l| l.trim_matches('"').to_ascii_lowercase());
    let (class, reload_class, hold) = (word(model_at.checked_sub(3)), word(model_at.checked_sub(2)), word(model_at.checked_sub(1)));
    let is_wav = |l: &str| l.to_ascii_lowercase().ends_with(".wav\"");
    let sound_at = lines.iter().position(|l| is_wav(l));
    let sound = sound_at.map(|i| lines[i].trim_matches('"').to_string());
    let shell_sound = rate_at.and_then(|i| lines.get(i + 7)).filter(|l| is_wav(l)).map(|l| l.trim_matches('"').to_string());
    // A sound a gun has not reads "NONE"
    let nth_sound = |k: usize| rate_at.and_then(|i| lines.get(i + 2 + k)).filter(|l| is_wav(l)).map(|l| l.trim_matches('"').to_string());
    let (burst_sound, auto_sound, end_sound, mag_sound) = (nth_sound(1), nth_sound(2), nth_sound(3), nth_sound(4));
    let reticle = lines.iter().rev().find(|l| !l.is_empty()).map_or_else(String::new, |l| l.trim_matches('"').to_ascii_lowercase());

    let (muzzle_at, muzzle) = lines.iter().enumerate().skip(model_at + 1).find_map(|(i, l)| {
        let v: Vec<f32> = l.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        (v.len() == 3 && l.split_whitespace().count() == 3).then(|| (i, [v[0], v[1], v[2]]))
    }).context("muzzle not found")?;

    let launch = (class == LAUNCHER).then(|| {
        let values = lines.get(muzzle_at + 1..muzzle_at + 5)?;
        let text = |l: &str| l.trim_matches('"').to_string();
        Some(Launch { speed: values[0].parse().ok()?, arm: values[1].parse().ok()?, model: text(values[2]), explosion: text(values[3]) })
    });
    let launch = match launch {
        Some(None) => anyhow::bail!("the launcher's speed, arming time, round and explosion not found"),
        Some(Some(l)) => {
            anyhow::ensure!(l.speed.is_finite() && l.speed > 0.0, "a round that leaves at {}", l.speed);
            anyhow::ensure!(l.arm.is_finite() && l.arm >= 0.0, "a round armed after {} s", l.arm);
            Some(l)
        }
        None => None,
    };

    // After the muzzle, the ammunition's name, then the spread's numbers. A shotgun first has
    // its pellets' spread and a list of its ammunitions, each with how many pellets it fires,
    // then the name again.
    let ammo_at = (model_at + 1..lines.len().saturating_sub(1))
        .find(|&i| lines[i].starts_with('"') && lines[i + 1].parse::<f32>().is_ok());
    let ammo = ammo_at.and_then(|a| lines[a].split('"').nth(1)).map(str::to_string);
    let numbers: Vec<f32> = ammo_at.map_or_else(Vec::new, |a| lines[a + 1..].iter().map_while(|l| l.parse().ok()).take(8).collect());
    let gun = (numbers.len() == 8).then(|| Gun {
        moving: [numbers[0], numbers[1], numbers[2], numbers[3], numbers[4]],
        crouched: numbers[5],
        recoil: numbers[6],
        close: numbers[7],
    });

    let flash_scale = ammo_at.and_then(|a| lines.get(a + 9)).and_then(|l| l.parse().ok()).unwrap_or(0.0);
    let zooms: Vec<f32> = ammo_at.and_then(|a| {
        let n: usize = lines.get(a + 10)?.parse().ok().filter(|n| *n <= 3)?;
        (0..n).map(|k| lines.get(a + 11 + k)?.parse().ok()).collect()
    }).unwrap_or_default();
    let suppressed = ammo_at.and_then(|a| {
        let n: usize = lines.get(a + 10)?.parse().ok().filter(|n| *n <= 3)?;
        lines.get(a + 11 + n)?.parse::<i32>().ok()
    }).is_some_and(|v| v != 0);
    let encumbrance = ammo_at.and_then(|a| {
        let n: usize = lines.get(a + 10)?.parse().ok().filter(|n| *n <= 3)?;
        lines.get(a + 12 + n)?.parse().ok()
    }).unwrap_or(0);

    let shot = (reload_class == "shotgun").then(|| {
        let spread: f32 = lines.get(muzzle_at + 1)?.parse().ok()?;
        let n: usize = lines.get(muzzle_at + 2)?.parse().ok()?;
        let list: Vec<(String, u32)> = lines.get(muzzle_at + 3..muzzle_at + 3 + n)?.iter().filter_map(|l| {
            let mut parts = l.split('"');
            Some((parts.nth(1)?.to_string(), parts.next()?.trim().parse().ok()?))
        }).collect();
        Some((list, spread))
    }).flatten();
    let (shells, pellet_spread) = shot.map_or((None, 0.0), |(list, spread)| (Some(list), spread));
    // As many as the ammunition it is loaded with fires, else one
    let pellets = shells.as_ref().and_then(|list| list.iter().find(|(n, _)| Some(n) == ammo.as_ref())).map_or(1, |s| s.1);

    Ok(Weapon { id, file: String::new(), magazine, rate, modes, burst_sound, auto_sound, end_sound, mag_sound, reticle, model, muzzle, sound, shell_sound, class, reload_class, hold, ammo, chosen: None, shells, gun, pellets, pellet_spread, flash_scale, zooms, suppressed, encumbrance, launch })
}

/// A line without the comment that ends it: `//` outside a quoted text
fn uncommented(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '/' if !quoted && line[i..].starts_with("//") => return &line[..i],
            _ => {}
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guns_weight_is_the_number_after_the_suppressor_flag() {
        let text = |zooms: &str| format!("ST\n\"i.rsb\"\n\"a.rsb\"\n30\n600\n1 1 0 1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"long arm\"\n\"subgun\"\n\"long arm\"\n\"m.qob\"\n0.00 -69.00 7.00\n\"7.62\"\n1\n2\n6\n9\n16\n0.7\n2.87\n1.53\n0.34\n{zooms}\n1\n54\n\"sniper sight\"\n");
        assert_eq!((parse(&text("2\n3.00\n12.00")).unwrap().encumbrance, parse(&text("0")).unwrap().encumbrance), (54, 54));
        let Some(path) = crate::util::find_file(Path::new("data/kit"), "pw_ak47", "wpn") else { return };
        assert_eq!(read(&path).unwrap().encumbrance, 34);
    }

    #[test]
    fn reads_the_mp5k() {
        let p = Path::new("data/kit/pw_mp5k.wpn");
        if !p.exists() {
            return;
        }
        let w = read(p).unwrap();
        assert_eq!(w.id, "ST_EQP_MP5PDW");
        assert_eq!(w.file, "pw_mp5k");
        // Its name from the string table, when the game's text is there
        if Path::new("data/text/interface/english/r6_string_table.txt").exists() {
            assert_eq!(w.display_name(), "MP5K-PDW");
        }
        assert_eq!((w.magazine, w.rate), (30, 900));
        assert_eq!(w.model, "rsw_mp5k.qob");
        assert_eq!(w.muzzle, [0.0, -43.0, 13.0]);
        assert_eq!(w.sound.as_deref(), Some("C_sb5ks.wav"));
        assert_eq!(w.shell_sound.as_deref(), Some("C_SBMSHL.WAV"));
        assert_eq!((w.class.as_str(), w.reload_class.as_str(), w.hold.as_str(), w.ammo.as_deref()), ("compact", "subgun", "compact", Some("9mmP(FMJ)")));
        assert_eq!((w.pellets, w.pellet_spread), (1, 0.0));
        assert_eq!(w.flash_scale, 0.09);
        // What sim::aim has for it
        let (gun, mp5k) = (w.gun.unwrap(), crate::sim::aim::MP5K);
        assert_eq!((gun.moving, gun.crouched, gun.recoil, gun.close), (mp5k.moving, mp5k.crouched, mp5k.recoil, mp5k.close));
        assert!(!w.suppressed);
    }

    /// A launcher's file, in the way of the one that has comments and a round's four values
    const LAUNCHER_FILE: &str = "ST_EQP_TEST\t\t// its name\n\"inv.rsb\"\n\"act.rsb\"\n2\t\t// rounds\n1\n1\t1\t0\t0\n\"C_one.wav\"\t// one // shot\n\"NONE\"\n\"NONE\"\n\"NONE\"\n\"C_mag.wav\"\n\"NONE\"\n\"grenade launcher\"\t// fire\n\"pistol\"\n\"pistol\"\n\"tube.qob\"\t// model\n0 -64 10.50\t\t// tip\n\n// its round\n5000.0\t\t// speed\n0.5\nround.qob\t// no quotes\n\"Pop\"\n// done\n\n\"40mm\"\t// ammo\n2.0\n2.5\n5.5\n7.5\n12.5\n0.9\n2.25\n1.25\n0.1\n1\n1.25\n0\t// silenced\n20\n\"pistol sight\"";

    #[test]
    fn a_launcher_whose_round_has_no_real_speed_or_arming_time_is_refused() {
        let file = |speed: &str, arm: &str| LAUNCHER_FILE.replace("5000.0\t\t// speed\n0.5\n", &format!("{speed}\n{arm}\n"));
        assert!(parse(&file("5000.0", "0.0")).is_ok(), "armed at once");
        for (speed, arm) in [("inf", "0.5"), ("NaN", "0.5"), ("0.0", "0.5"), ("-5.0", "0.5"), ("5000.0", "NaN"), ("5000.0", "inf"), ("5000.0", "-0.1")] {
            assert!(parse(&file(speed, arm)).is_err(), "{speed} {arm}");
        }
    }

    #[test]
    fn a_launchers_file_with_comments_and_blank_lines_is_read_with_its_round() {
        let w = parse(LAUNCHER_FILE).unwrap();
        assert_eq!((w.id.as_str(), w.magazine, w.rate), ("ST_EQP_TEST", 2, 1));
        assert_eq!(w.modes, Modes { safety: true, single: true, burst: false, auto: false });
        assert_eq!((w.class.as_str(), w.reload_class.as_str(), w.hold.as_str(), w.model.as_str()), ("grenade launcher", "pistol", "pistol", "tube.qob"));
        assert_eq!((w.sound.as_deref(), w.mag_sound.as_deref(), w.shell_sound.as_deref()), (Some("C_one.wav"), Some("C_mag.wav"), None));
        assert_eq!(w.muzzle, [0.0, -64.0, 10.5]);
        assert_eq!(w.launch, Some(Launch { speed: 5000.0, arm: 0.5, model: "round.qob".to_string(), explosion: "Pop".to_string() }));
        assert_eq!(w.ammo.as_deref(), Some("40mm"));
        assert_eq!(w.gun.unwrap().moving, [2.0, 2.5, 5.5, 7.5, 12.5]);
        assert_eq!((w.gun.unwrap().close, w.flash_scale, w.zooms.as_slice(), w.suppressed, w.reticle.as_str()), (1.25, 0.1, &[1.25][..], false, "pistol sight"));
        // One of another class has none of them, and a launcher without them is no gun
        assert_eq!(parse(&LAUNCHER_FILE.replace("grenade launcher", "pistol")).unwrap().launch, None);
        assert!(parse(&LAUNCHER_FILE.replace("5000.0\t\t// speed\n0.5\nround.qob\t// no quotes\n\"Pop\"\n", "")).is_err());
    }

    #[test]
    fn the_shipped_guns_have_no_comment_or_empty_line_among_their_values_and_only_a_launcher_has_a_round() {
        let Ok(dir) = std::fs::read_dir("data/kit") else { return };
        let mut read = 0;
        for path in dir.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wpn"))) {
            let bytes = std::fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            let w = parse(&text).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
            assert_eq!(w.launch.is_some(), w.class == LAUNCHER, "{}", path.display());
            if w.launch.is_none() {
                // Read as it was before comments were taken: line for line
                let values = text.trim_end();
                assert!(!values.contains("//") && values.lines().all(|l| !l.trim().is_empty()), "{}", path.display());
            }
            read += 1;
        }
        println!("{read} gun files");
    }

    #[test]
    fn a_suppressed_weapon_says_so_after_its_zoom_factors() {
        for (file, suppressed) in [("pw_mp5sd", true), ("pw_mp5", false), ("sw_9mmsd", true), ("pw_m4sd", true), ("pw_m16", false)] {
            let p = std::path::PathBuf::from(format!("data/kit/{file}.wpn"));
            if !p.exists() {
                continue;
            }
            assert_eq!(read(&p).unwrap().suppressed, suppressed, "{file}");
        }
    }

    #[test]
    fn mod_loading_weapon_names_keep_keys_from_lower_tables() {
        let temp = tempfile::tempdir().unwrap();
        let layers = ["mod", "pack", "data"].map(|name| temp.path().join(name));
        let path = crate::shell::tables::string_path("english");
        for (folder, table) in layers.iter().zip([
            "ST_OVERRIDE \"first\"\nST_OVERRIDE \"last\"\nSTRING_TABLE_END\n",
            "ST_RIFLE \"Rifle\"\nST_OVERRIDE \"pack\"\nSTRING_TABLE_END\n",
            "ST_BASE \"Base\"\nSTRING_TABLE_END\n",
        ]) {
            let path = folder.join(path.strip_prefix("data/").unwrap());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, table).unwrap();
        }
        let strings = crate::shell::tables::layered_strings(crate::gamedata::read_every_from(&layers, &path));
        assert_eq!(strings.get("ST_RIFLE").map(String::as_str), Some("Rifle"));
        assert_eq!(strings.get("ST_BASE").map(String::as_str), Some("Base"));
        assert_eq!(strings.get("ST_OVERRIDE").map(String::as_str), Some("last"));
    }

    #[test]
    fn a_name_not_in_the_table_falls_back_to_the_file_then_the_key() {
        let Some(mut w) = file("pw_mp5k.wpn") else { return };
        (w.id, w.file) = ("ST_EQP_NOT_THERE".to_string(), "pw_odd".to_string());
        assert_eq!(w.display_name(), "PW_ODD");
        w.file.clear();
        assert_eq!(w.display_name(), "ST_EQP_NOT_THERE");
    }

    fn file(name: &str) -> Option<Weapon> {
        let p = Path::new("data/kit").join(name);
        p.exists().then(|| read(&p).unwrap())
    }

    #[test]
    fn the_second_number_is_the_rate_of_fire_and_the_four_flags_are_the_modes() {
        let (mp5, mp5k, m249) = (file("pw_mp5.wpn"), file("pw_mp5k.wpn"), file("pw_m249.wpn"));
        let (Some(mp5), Some(mp5k), Some(m249)) = (mp5, mp5k, m249) else { return };
        assert_eq!((mp5.magazine, mp5.rate), (30, 800));
        assert_eq!((mp5k.magazine, mp5k.rate), (30, 900));
        assert_eq!((m249.magazine, m249.rate), (200, 850));
        // Single, burst, auto
        let flags = |w: &Weapon| (w.modes.single, w.modes.burst, w.modes.auto);
        assert_eq!(flags(&mp5), (true, true, true));
        assert_eq!(flags(&mp5k), (true, false, true));
        // A gun with only the one sound for full auto has only that mode and no single shots
        assert_eq!(flags(&m249), (false, false, true));
        assert_eq!((m249.sound.as_deref(), m249.auto_sound.as_deref()), (Some("C_mmgn1a.wav"), Some("C_mmgn1a.wav")));
        // The sounds are in order: single, burst, auto, its end, a magazine, a casing
        assert_eq!((mp5.sound.as_deref(), mp5.burst_sound.as_deref(), mp5.auto_sound.as_deref()), (Some("C_sbmp5s.wav"), Some("C_sbmp53.wav"), Some("C_sbmp5b.wav")));
        assert_eq!((mp5.end_sound.as_deref(), mp5.mag_sound.as_deref(), mp5.shell_sound.as_deref()), (Some("C_sbmp5r.wav"), Some("C_SBMAG1.wav"), Some("C_SBMSHL.WAV")));
        assert_eq!(mp5k.burst_sound, None);
        // The seconds between rounds follow the rate
        assert!((mp5.cycle() - 0.075).abs() < 1e-6);
        assert_eq!(mp5.reticle, "original cross");
    }

    #[test]
    fn a_scope_lists_its_zoom_steps_and_an_assault_sight_has_none() {
        let (Some(psg1), Some(aws), Some(mp5), Some(m4)) = (file("pw_psg1.wpn"), file("pw_aws.wpn"), file("pw_mp5.wpn"), file("pw_m4.wpn")) else { return };
        assert_eq!((psg1.zooms.clone(), psg1.scope_zooms()), (vec![6.0], vec![6.0]));
        assert_eq!(aws.scope_zooms(), [3.0, 12.0]);
        assert_eq!(m4.zooms, [1.25]);
        assert_eq!(m4.scope_zooms(), [1.25]);
        assert_eq!(mp5.scope_zooms(), mp5.zooms);
    }

    #[test]
    fn the_kinds_of_weapon_have_their_own_reticles_modes_and_numbers() {
        let (Some(shotgun), Some(sniper), Some(pistol)) = (file("pw_shotgun.wpn"), file("pw_psg1.wpn"), file("sw_45.wpn")) else { return };
        let single = (true, false, false);
        let flags = |w: &Weapon| (w.modes.single, w.modes.burst, w.modes.auto);
        // The M1 Super 90: a pump with seven shells, one shot at a time, and four pellets
        assert_eq!((shotgun.magazine, flags(&shotgun), shotgun.reticle.as_str(), shotgun.pellets), (7, single, "shotgun sight", 4));
        assert_eq!(shotgun.cycle(), 0.8);
        // The PSG1: five rounds, single shots, the sniper's reticle, and the steadiest aim standing
        assert_eq!((sniper.magazine, sniper.rate, flags(&sniper), sniper.reticle.as_str()), (5, 1, single, "sniper sight"));
        assert_eq!(sniper.cycle(), 0.6);
        let (rifle, pistol_gun) = (file("pw_mp5.wpn").unwrap().gun.unwrap(), pistol.gun.unwrap());
        assert!(sniper.gun.unwrap().moving[0] < rifle.moving[0] && pistol_gun.moving[0] > rifle.moving[0]);
        // The .45: twelve rounds, single shots, the pistol's reticle
        assert_eq!((pistol.magazine, flags(&pistol), pistol.reticle.as_str()), (12, single, "pistol sight"));
        // The recoil bloom is each gun's own number
        assert_eq!(pistol_gun.recoil, 2.53);
    }

    #[test]
    fn every_weapons_reticle_is_one_the_list_has() {
        let (Ok(dir), Ok(list)) = (std::fs::read_dir("data/kit"), crate::reticle::read(Path::new("data/kit/reticules.txt"))) else { return };
        for f in dir.flatten().map(|e| e.path()).filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("wpn"))) {
            let w = read(&f).unwrap();
            assert!(w.reticle == "none" || list.iter().any(|r| r.name == w.reticle), "{} has the reticle {:?}", f.display(), w.reticle);
        }
    }

    #[test]
    fn the_modes_step_in_order_among_those_a_gun_has() {
        let all = Modes { safety: true, single: true, burst: true, auto: true };
        assert_eq!((all.first(), all.next(Mode::Auto), all.next(Mode::Single), all.next(Mode::Burst)), (Mode::Auto, Mode::Single, Mode::Burst, Mode::Auto));
        let two = Modes { safety: true, single: true, burst: false, auto: true };
        assert_eq!((two.next(Mode::Auto), two.next(Mode::Single)), (Mode::Single, Mode::Auto));
        let one = Modes { single: true, ..Modes::default() };
        assert_eq!((one.first(), one.next(Mode::Single)), (Mode::Single, Mode::Single));
    }

    /// A weapon file with the flags line `flags`
    fn flagged(flags: &str) -> Weapon {
        parse(&format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n{flags}\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n")).unwrap()
    }

    #[test]
    fn the_first_flag_of_the_line_is_the_safety_and_a_gun_with_no_flag_has_it_only() {
        let all = flagged("1\t1\t1\t1").modes;
        assert_eq!((all.safety, all.single, all.burst, all.auto), (true, true, true, true));
        let none = flagged("0\t1\t0\t1").modes;
        assert_eq!((none.safety, none.single, none.burst, none.auto), (false, true, false, true));
        let only = flagged("0\t0\t0\t0").modes;
        assert_eq!((only.safety, only.single, only.burst, only.auto), (true, false, false, false));
        assert_eq!(only.fastest(), Mode::Safety);
    }

    #[test]
    fn the_key_steps_safety_single_burst_auto_and_skips_what_the_gun_lacks() {
        let all = flagged("1\t1\t1\t1").modes;
        let seen: Vec<Mode> = std::iter::successors(Some(Mode::Safety), |m| Some(all.cycle(*m))).take(6).collect();
        assert_eq!(seen, [Mode::Safety, Mode::Single, Mode::Burst, Mode::Auto, Mode::Safety, Mode::Single]);
        // No burst
        let two = flagged("1\t1\t0\t1").modes;
        assert_eq!((two.cycle(Mode::Safety), two.cycle(Mode::Single), two.cycle(Mode::Auto)), (Mode::Single, Mode::Auto, Mode::Safety));
        // Safety only
        let only = flagged("0\t0\t0\t0").modes;
        assert_eq!(only.cycle(Mode::Safety), Mode::Safety);
        // On a mode it lacks (the option's safety on a gun without the flag), the first press leaves it for good
        let flagless = flagged("0\t1\t0\t1").modes;
        assert_eq!((flagless.cycle(Mode::Safety), flagless.cycle(Mode::Single), flagless.cycle(Mode::Auto)), (Mode::Single, Mode::Auto, Mode::Single));
    }

    #[test]
    fn the_brain_wants_auto_else_burst_else_single_and_a_snipe_shooter_single() {
        let m = |f: &str| flagged(f).modes;
        assert_eq!(m("1\t1\t1\t1").brain_wants(false), Mode::Auto);
        assert_eq!(m("1\t1\t1\t0").brain_wants(false), Mode::Burst);
        assert_eq!(m("1\t1\t0\t0").brain_wants(false), Mode::Single);
        assert_eq!(m("1\t0\t0\t0").brain_wants(false), Mode::Single);
        assert_eq!(m("1\t1\t1\t1").brain_wants(true), Mode::Single);
        assert_eq!(m("1\t0\t1\t1").brain_wants(true), Mode::Auto);
    }

    #[test]
    fn a_plans_kit_becomes_the_loadout() {
        let plan = Path::new("data/plan/BT02_ASL.pln");
        if !plan.exists() || !Path::new("data/kit/pw_mp5sd.wpn").exists() {
            return;
        }
        let start = crate::plan::read(plan).unwrap().start(crate::plan::StartRule::Before).unwrap();
        let guns = read_kit(Path::new("data/kit"), &start.kits[start.place]);
        assert_eq!(guns.len(), 2);
        // The plan's six spare magazines of the primary and the six of the pouch he carries, and three of the secondary
        assert_eq!(guns.iter().map(|(w, spare)| (w.magazine, *spare)).collect::<Vec<_>>(), [(30, 12), (12, 3)]);
        let level = std::rc::Rc::new(crate::demo::map());
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, Vec::new());
        let slot = sim.add_player([0.0, 0.0, -350.0]).unwrap();
        sim.arm(slot, &guns);
        let p = &sim.players[slot];
        assert_eq!((p.ammo, p.reserve, p.arms.held.len()), (30, 360, 2));
        assert_eq!(p.carried(), [(30, 360), (12, 36)]);
    }

    #[test]
    fn muzzle_sits_at_the_end_of_the_model() {
        // The muzzle offset should be at the barrel end of the model's bounds
        let (w, m) = (Path::new("data/kit/pw_mp5k.wpn"), Path::new("data/model/rsw_mp5k.qob"));
        if !w.exists() || !m.exists() {
            return;
        }
        let w = read(w).unwrap();
        let model = crate::map::read_model(m).unwrap();
        let min_y = model.geometries.objects.iter().flat_map(|o| &o.vertices).map(|v| v.y).fold(f32::MAX, f32::min);
        assert!((w.muzzle[1] - min_y).abs() < 1.0, "muzzle {} vs barrel end {min_y}", w.muzzle[1]);
    }

    #[test]
    fn reads_most_weapons() {
        let Ok(dir) = std::fs::read_dir("data/kit") else { return };
        let (mut ok, mut bad) = (0, Vec::new());
        for f in dir.flatten().map(|e| e.path()) {
            if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("wpn")) {
                match read(&f) {
                    Ok(_) => ok += 1,
                    Err(e) => bad.push(format!("{e:#}")),
                }
            }
        }
        eprintln!("{ok} weapons parsed, {} failed: {:?}", bad.len(), &bad[..bad.len().min(3)]);
        assert!(ok > bad.len(), "most weapons should parse");
    }

    #[test]
    fn flash_scales_follow_the_weapon() {
        for (file, scale) in [("pw_car15", 0.4), ("pw_mp5sd", 0.01), ("pw_shotgun", 0.5), ("tw_dragunov", 0.8)] {
            let Ok(w) = read(&Path::new("data/kit").join(format!("{file}.wpn"))) else { return };
            assert_eq!(w.flash_scale, scale, "{file}");
        }
    }

    #[test]
    fn shell_sounds_follow_the_weapon() {
        for (file, shell) in [("pw_car15", Some("C_SBMSHL.WAV")), ("sw_9mm", Some("C_PSSHL.wav")), ("tw_dragunov", Some("C_psshl.wav")), ("pw_shotgun", None)] {
            let Ok(w) = read(&Path::new("data/kit").join(format!("{file}.wpn"))) else { return };
            assert_eq!(w.shell_sound.as_deref(), shell, "{file}");
        }
    }

    // A kit names the round of each of its guns; "default", "[N/A]" and nothing leave the gun's own
    #[test]
    fn a_kits_guns_are_loaded_with_the_kits_rounds() {
        let dir = Path::new("data/kit");
        if !dir.join("pw_mp5.wpn").exists() {
            return;
        }
        let kit = [("no_such.wpn".to_string(), 1), ("pw_mp5.wpn".to_string(), 3)];
        let guns = read_kit_loaded(dir, &kit, &["12ga. Slug".to_string(), "9mmP(JHP)".to_string()]);
        assert_eq!(guns.len(), 1, "a gun that cannot be read is left out");
        assert_eq!(guns[0].0.chosen.as_deref(), Some("9mmP(JHP)"), "and its round goes with it");
        for own in ["default", "[N/A]", "[n/a]", ""] {
            let guns = read_kit_loaded(dir, &kit, &[String::new(), own.to_string()]);
            assert_eq!(guns[0].0.chosen, None, "{own:?}");
        }
        assert_eq!(read_kit(dir, &kit)[0].0.chosen, None);
    }

    #[test]
    fn a_shotgun_fires_its_ammunitions_pellets() {
        let Ok(w) = read(Path::new("data/kit/pw_shotgun.wpn")) else { return };
        assert_eq!((w.ammo.as_deref(), w.pellets, w.pellet_spread), (Some("12ga. 00 Buckshot"), 4, 2.16));
        assert!(w.gun.is_some());
        let spas = read(Path::new("data/kit/pw_spas12.wpn")).unwrap();
        assert_eq!((spas.pellets, spas.pellet_spread), (4, 3.81));
    }
}
