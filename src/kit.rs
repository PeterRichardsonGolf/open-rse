//! What a character carries and wears, from its kit file (`data/kit/*.kit`): the weapon in their
//! hands and the model. After the kit's kind and name come its weapons, a line each (`"Primary"
//! "tw_ak47.wpn" 5`, with how many magazines), then the directory of `data/character` the model
//! is in, how many models it has (the same body in less and less detail) and their names.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kit {
    /// The most detailed model the kit dresses its character in, if it is in the game
    pub model: Option<PathBuf>,
    /// The same body in less and less detail, those of the kit's other models that are in the game
    pub coarser: Vec<PathBuf>,
    /// The weapon in their hands: the primary, or else the secondary (`tw_ak47.wpn`), and how
    /// many magazines they carry for it
    pub weapon: Option<(String, u32)>,
    /// The secondary, when the primary is in their hands, and its magazines
    pub sidearm: Option<(String, u32)>,
    /// The rounds its lines name for `weapon` and `sidearm`
    pub rounds: [Option<String>; 2],
    /// The frag grenades (`"ex_frag.eq" 3`) and flashbangs (`"ex_flash.eq"`) they carry
    pub frags: u32,
    pub flashbangs: u32,
    /// Whether it carries a demolitions kit, and an electronics kit
    pub demolitions_kit: bool,
    pub electronics_kit: bool,
    /// The body armor its armor file (`"tr_arm1.eq" 1`) puts on them: light all over without one
    pub armor: crate::gfcm::BodyArmor,
    /// What the armor, the items and the grenades it never throws weigh, and what one frag grenade and one
    /// flashbang do, by their files
    pub weight: u32,
    pub frag_weight: u32,
    pub flash_weight: u32,
    /// The motions its uniform (an equipment file's `MotionType`) has it play: a team's without one
    pub motion: crate::equipment::MotionClass,
}

pub fn read(kit: &Path) -> Result<Kit> {
    let bytes = crate::gamedata::read(kit).with_context(|| format!("could not read {}", kit.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let (_, weapon) = parse(&text);
    let named = models(&text);
    let find = |k: usize| named.as_ref().and_then(|(dir, names)| crate::util::find_model(Path::new("data/character"), dir, names.get(k)?));
    let model = find(0);
    let coarser = (1..named.as_ref().map_or(0, |n| n.1.len())).filter_map(find).collect();
    let dir = kit.parent().unwrap_or(Path::new("."));
    let armor = crate::equipment::read_armor(dir, &equipment(&text)).unwrap_or_default();
    let motion = crate::equipment::read_motion_class(dir, &equipment(&text)).unwrap_or_default();
    let [weight, frag_weight, flash_weight] = crate::equipment::kit_weights(dir, &equipment(&text));
    let items = crate::equipment::read_items(dir, &equipment(&text));
    let has = |kind| items.iter().any(|(def, _)| def.kind == kind);
    let [demolitions_kit, electronics_kit] = [has(crate::equipment::ItemKind::DemolitionsKit), has(crate::equipment::ItemKind::ElectronicsKit)];
    Ok(Kit { demolitions_kit, electronics_kit, model, coarser, weapon, sidearm: sidearm(&text), rounds: rounds(&text), frags: gadget(&text, "ex_frag.eq"), flashbangs: gadget(&text, "ex_flash.eq"), armor, weight, frag_weight, flash_weight, motion })
}

/// The kit's equipment files (`"tr_arm1.eq" 1`), each with its count, in the kit's order
pub fn equipment(text: &str) -> Vec<(String, u32)> {
    words(text).iter().filter(|l| l.len() >= 2 && l[0].to_ascii_lowercase().ends_with(".eq"))
        .map(|l| (l[0].to_string(), l[1].chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(1)))
        .collect()
}

/// How many of a gadget the kit carries (`"ex_frag.eq" 3`), none when it does not list it
pub fn gadget(text: &str, file: &str) -> u32 {
    // Some kits run the next kit's header on the count's line (`"ex_frag.eq" 3"TERRORIST"`)
    words(text).iter().filter(|l| l.len() >= 2 && l[0].eq_ignore_ascii_case(file))
        .filter_map(|l| l[1].chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().ok()).sum()
}

/// The models' directory and their names, the most detailed first
pub fn models(text: &str) -> Option<(String, Vec<String>)> {
    let lines = words(text);
    // The directory is a word alone on its line, then a count, then that many names
    (0..lines.len()).find_map(|i| {
        let [dir] = lines[i][..] else { return None };
        let n: usize = lines.get(i + 1).filter(|l| l.len() == 1)?[0].parse().ok()?;
        let names = lines.get(i + 2..i + 2 + n)?;
        (n > 0 && names.iter().all(|l| l.len() == 1)).then(|| (dir.to_string(), names.iter().map(|l| l[0].to_string()).collect()))
    })
}

pub fn rounds(text: &str) -> [Option<String>; 2] {
    let lines = words(text);
    let named = |slot: &str| {
        let line = text.lines().find(|l| {
            let label = l.split_whitespace().next().unwrap_or("").trim_matches('"');
            is_slot(label, slot) && l.split_whitespace().count() > 1
        })?;
        // Only the label with a plus has a round, the fourth value: `"Primary+" "x.wpn" 5 "12ga. Slug"`
        line.split_whitespace().next()?.trim_matches('"').ends_with('+').then(|| line.split('"').nth(5).map(str::to_string)).flatten()
    };
    let has = |slot| carried(&lines, slot).is_some();
    match (has("Primary"), has("Secondary")) {
        (true, second) => [named("Primary"), second.then(|| named("Secondary")).flatten()],
        (false, _) => [named("Secondary"), None],
    }
}

/// Whether a line's label is `slot`'s, with or without the plus of a line that names its round
fn is_slot(label: &str, slot: &str) -> bool {
    label.strip_suffix('+').unwrap_or(label).eq_ignore_ascii_case(slot)
}

/// The model's directory and the name of its first model, and the weapon in hand
pub fn parse(text: &str) -> (Option<(String, String)>, Option<(String, u32)>) {
    let lines = words(text);
    let model = models(text).map(|(dir, mut names)| (dir, names.swap_remove(0)));
    (model, carried(&lines, "Primary").or_else(|| carried(&lines, "Secondary")))
}

/// The secondary weapon and its magazines, if the kit has a primary too
pub fn sidearm(text: &str) -> Option<(String, u32)> {
    let lines = words(text);
    carried(&lines, "Primary").and(carried(&lines, "Secondary"))
}

fn words(text: &str) -> Vec<Vec<&str>> {
    text.lines()
        .map(|l| l.split("//").next().unwrap_or("").split_whitespace().map(|w| w.trim_matches('"')).collect::<Vec<_>>())
        .filter(|l| !l.is_empty())
        .collect()
}

/// The weapon in a slot (`Primary` or `Secondary`) and its magazines
fn carried(lines: &[Vec<&str>], slot: &str) -> Option<(String, u32)> {
    lines.iter().find(|l| l.len() >= 2 && is_slot(l[0], slot))
        .map(|l| (l[1].to_string(), l.get(2).and_then(|n| n.parse().ok()).unwrap_or(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The label with a plus carries the round after the magazines; the plain label none
    #[test]
    fn a_kit_line_with_a_plus_names_its_guns_round() {
        let kit = "\"TERRORIST\"\n\"Primary+\" \"tw_ak47.wpn\" 5 \"12ga. 00 Buckshot\"\n\"Secondary+\"\t\"sw_45.wpn\"\t2\t\"default\"\n";
        assert_eq!(parse(kit).1, Some(("tw_ak47.wpn".to_string(), 5)));
        assert_eq!(sidearm(kit), Some(("sw_45.wpn".to_string(), 2)));
        assert_eq!(rounds(kit), [Some("12ga. 00 Buckshot".to_string()), Some("default".to_string())]);
        let plain = "\"TERRORIST\"\n\"Primary\" \"tw_ak47.wpn\" 5 \"9mmP(JHP)\"\n";
        assert_eq!(rounds(plain), [None, None]);
        // With no primary the sidearm is the weapon in hand, and its round with it
        assert_eq!(rounds("\"Secondary+\" \"sw_45.wpn\" 2 \"0.45(JHP)\"\n"), [Some("0.45(JHP)".to_string()), None]);
    }

    #[test]
    fn a_kit_counts_its_grenades() {
        let kit = "\"TERRORIST\"\n\"Primary\" \"tw_ak47.wpn\" 5\n1\n\"TR_ARM1.eq\" 1\n\"ex_frag.eq\" 3\n\"ex_flash.eq\" 2\n";
        assert_eq!((gadget(kit, "ex_frag.eq"), gadget(kit, "ex_flash.eq"), gadget(kit, "ex_smoke.eq")), (3, 2, 0));
        // Some kits run the next kit's header on to the line
        assert_eq!(gadget("\"ex_frag.eq\" 3\"TERRORIST\"\n\"TER_x\"\n", "ex_frag.eq"), 3);
    }

    #[test]
    fn a_kit_lists_its_equipment_and_wears_its_armor_file() {
        let kit = "\"TERRORIST\"\n\"Primary\" \"tw_ak47.wpn\" 5\n1\n\"TR_ARM2.eq\" 1\n\"ex_frag.eq\" 3\"TERRORIST\"\n";
        assert_eq!(equipment(kit), [("TR_ARM2.eq".to_string(), 1), ("ex_frag.eq".to_string(), 3)]);
        let Some(path) = crate::util::find_file(Path::new("data/kit"), "TER_BT_Grunt_02_ak47", "kit") else { return };
        use crate::gfcm::{Armor, BodyArmor};
        assert_eq!(read(&path).unwrap().armor, BodyArmor { chest: Armor::Standard, abdomen: Armor::Standard, legs: Armor::Light, head: Armor::Light });
        let light = crate::util::find_file(Path::new("data/kit"), "TER_CL_euro_1_uzi", "kit").unwrap();
        assert_eq!(read(&light).unwrap().armor, BodyArmor::LIGHT);
        let heavy = crate::util::find_file(Path::new("data/kit"), "TER_bt01_heavy_01_mp5", "kit").unwrap();
        assert_eq!(read(&heavy).unwrap().armor.head, Armor::Standard);
    }

    // The coarser models have no skeleton file: they are posed on the finest one's
    #[test]
    fn a_uniforms_coarser_models_have_fewer_faces_and_fit_the_finest_ones_skeleton() {
        let root = Path::new("data/character");
        if !root.is_dir() {
            return;
        }
        let [fine, middle, coarse] = ["hos_scientist_a", "hos_scientist_b", "hos_scientist_c"].map(|n| crate::util::find_model(root, "HOS_EW", n).unwrap());
        let skl = crate::util::find_file(fine.parent().unwrap(), "hos_scientist_a", "skl").unwrap();
        let skeleton = crate::skeleton::read(&skl).unwrap();
        let faces = |p: &Path| crate::crp::read(p).unwrap().parts.iter().map(|p| p.triangles.len()).sum::<usize>();
        let counts = [&fine, &middle, &coarse].map(|p| faces(p));
        assert!(counts.windows(2).all(|w| w[0] > w[1]), "{counts:?}");
        assert!([&middle, &coarse].iter().all(|p| crate::crp::read(p).unwrap().skin(&skeleton).is_some()));
    }

    #[test]
    fn a_kit_gives_its_coarser_models_in_their_order() {
        if !Path::new("data/kit").is_dir() {
            return;
        }
        let kit = crate::util::find_file(Path::new("data/kit"), "TER_bt01_heavy_01_mp5", "kit").unwrap();
        let k = read(&kit).unwrap();
        let ends: Vec<String> = k.model.iter().chain(&k.coarser).map(|p| p.file_stem().unwrap().to_string_lossy().to_lowercase()).collect();
        assert!(ends.len() == 3 && ["_a", "_b", "_c"].iter().zip(&ends).all(|(e, n)| n.ends_with(e)), "{ends:?}");
    }

    #[test]
    fn reads_the_model_after_the_weapons() {
        let kit = "\"TERRORIST\"\n\"TER_arab_cat1\"\n\"NONE\"\n\"NONE\"\n\"Primary\" \"tw_ak47.wpn\" 5\n\
            \"Secondary\" \"sw_de357.wpn\" 5\n\"TER_arabturk\"\n3\n\"arab_cat1_a\"\n\"arab_cat1_b\"\n\"arab_cat1_c\"\n1\n\"TR_ARM1.eq\" 1\n";
        assert_eq!(parse(kit), (Some(("TER_arabturk".to_string(), "arab_cat1_a".to_string())), Some(("tw_ak47.wpn".to_string(), 5))));
        assert_eq!(sidearm(kit), Some(("sw_de357.wpn".to_string(), 5)));
        assert_eq!(models(kit), Some(("TER_arabturk".to_string(), ["arab_cat1_a", "arab_cat1_b", "arab_cat1_c"].map(str::to_string).to_vec())));
        // A hostage's kit has no weapons
        let kit = "\"OTHER\"\n\"hsm_waiter\"\n\"NONE\"\n\"NONE\"\n\"HOS_male\"\n3\n\"hsm_waiter_a\"\n\"hsm_waiter_b\"\n\"hsm_waiter_c\"\n1\n\"H_ARM1.eq\" 1\n";
        assert_eq!(parse(kit), (Some(("HOS_male".to_string(), "hsm_waiter_a".to_string())), None));
        // Some carry only a sidearm
        let kit = "\"TERRORIST\"\n\"TER_rus_gen_de\"\n\"NONE\"\n\"NONE\"\n\"Secondary\" \"sw_de357.wpn\" 6\n\"TER_Russian\"\n3\n\"Rus_gen_a\"\n\"Rus_gen_b\"\n\"Rus_gen_c\"\n";
        assert_eq!(parse(kit).1, Some(("sw_de357.wpn".to_string(), 6)));
        assert_eq!(sidearm(kit), None);
    }

    #[test]
    fn every_kit_a_mission_names_has_a_model_with_a_skeleton_and_a_weapon_that_is_there() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        let mut kits = std::collections::BTreeSet::new();
        for path in dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mdf"))) {
            for team in crate::mission::read(&path).unwrap() {
                kits.extend(team.members.into_iter().map(|m| m.kit));
            }
        }
        assert!(kits.len() > 20, "{} kits", kits.len());
        for kit in &kits {
            let path = crate::util::find_file(Path::new("data/kit"), Path::new(kit).file_stem().unwrap().to_str().unwrap(), "kit")
                .unwrap_or_else(|| panic!("no kit {kit}"));
            let k = read(&path).unwrap();
            let model = k.model.unwrap_or_else(|| panic!("{kit} names no model that is there"));
            let stem = model.file_stem().unwrap().to_string_lossy().to_string();
            assert!(crate::util::find_file(model.parent().unwrap(), &stem, "skl").is_some(), "{} has no skeleton", model.display());
            if let Some((w, _)) = k.weapon {
                let w = crate::weapon::read(&Path::new("data/kit").join(&w)).unwrap_or_else(|e| panic!("{kit}: {e:#}"));
                assert!(crate::util::find_path(Path::new("data/model"), &w.model).is_some(), "{kit}: no {}", w.model);
            }
        }
    }
}
