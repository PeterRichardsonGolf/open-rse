//! Equipment files (`data/kit/*.eq`): what a kit's items are. Only the grenade-type ones are
//! read here (the others are kits, charges and sensors).
//!
//! A file is one value to a line, `//` starting a comment: the name's key in the text file, the
//! simulation name, the type, the encumbrance, three bitmaps (inventory, icon, count), the
//! reticle's name, the model's file and the explosion class. Grenades are the type `Grenade`;
//! `ex_flash.eq` is `"Flashbang"` with the class `"Flashbang"`, `ex_frag.eq` is `"FragGrenade"`
//! with the class `"Grenade"`, and `ex_smoke.eq` is `"SmokeGrenade"` with the class `"Grenade"`
//! too, so by its file a smoke grenade goes off as a frag does.

use std::path::Path;
use std::rc::Rc;

/// What a grenade does when it goes off
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Blast: kills close in, hurts further out (the explosion class "Grenade")
    Frag,
    /// A flash and a bang: blinds and deafens, harms no one (the explosion class "Flashbang")
    Flashbang,
}

impl Class {
    pub fn from_name(name: &str) -> Class {
        if name.eq_ignore_ascii_case("flashbang") { Class::Flashbang } else { Class::Frag }
    }
}

/// A grenade-type item
#[derive(Clone, Debug, PartialEq)]
pub struct GrenadeDef {
    /// The simulation name, as "FragGrenade"
    pub name: String,
    /// The model's file in `data/model`, as the item's file names it: "grenade.sob". (A `.qob` of
    /// the same name is only the flat picture of it.)
    pub model: String,
    pub class: Class,
    /// The item's explosion class, a record of `ecm.txt`: "Grenade" or "Flashbang"
    pub explosion: String,
    pub encumbrance: u32,
}

impl GrenadeDef {
    /// The frag grenade, for a player whose plan gives them none
    pub fn frag() -> GrenadeDef {
        GrenadeDef { name: "FragGrenade".to_string(), model: "grenade.sob".to_string(), class: Class::Frag, explosion: "Grenade".to_string(), encumbrance: 5 }
    }

    /// The smoke grenade, as `ex_smoke.eq` has it: the class "Grenade", the frag's
    pub fn smoke() -> GrenadeDef {
        GrenadeDef { name: "SmokeGrenade".to_string(), model: "rsw_smokegrenade.qob".to_string(), class: Class::Frag, explosion: "Grenade".to_string(), encumbrance: 5 }
    }

    /// The flashbang, as `ex_flash.eq` has it
    pub fn flashbang() -> GrenadeDef {
        GrenadeDef { name: "Flashbang".to_string(), model: "flashbang.sob".to_string(), class: Class::Flashbang, explosion: "Flashbang".to_string(), encumbrance: 5 }
    }

    /// The round a grenade launcher fires, as its file has it, which goes off as a frag does with its own explosion
    pub fn round(launch: &crate::weapon::Launch) -> GrenadeDef {
        GrenadeDef { name: launch.explosion.clone(), model: launch.model.clone(), class: Class::Frag, explosion: launch.explosion.clone(), encumbrance: 0 }
    }

    /// What a snapshot carries of a grenade in the air: 0 frag, 1 flashbang, 2 smoke
    pub fn wire_kind(def: Option<&GrenadeDef>) -> u8 {
        match def {
            Some(d) if d.is_smoke() => 2,
            Some(d) if d.class == Class::Flashbang => 1,
            _ => 0,
        }
    }

    /// The grenade a snapshot's kind byte names (anything unknown is the frag)
    pub fn from_wire_kind(kind: u8) -> GrenadeDef {
        match kind {
            1 => GrenadeDef::flashbang(),
            2 => GrenadeDef::smoke(),
            _ => GrenadeDef::frag(),
        }
    }

    /// The `ecm.txt` record this item goes off as
    pub fn class_name(&self) -> &str {
        &self.explosion
    }

    /// A smoke grenade: by its file it explodes as a frag does (class "Grenade")
    pub fn is_smoke(&self) -> bool {
        self.name.eq_ignore_ascii_case("SmokeGrenade")
    }

    /// The name as the screen shows it: "FRAG GRENADE", "FLASHBANG"
    pub fn label(&self) -> String {
        self.title().to_ascii_uppercase()
    }

    /// The name in its file's own case, a space before each inner capital: "Frag Grenade"
    pub fn title(&self) -> String {
        let mut out = String::new();
        for (i, c) in self.name.chars().enumerate() {
            if i > 0 && c.is_uppercase() {
                out.push(' ');
            }
            out.push(c);
        }
        out
    }
}

/// The values of a file's lines: quoted or bare, comments gone, blank lines skipped
pub(crate) fn values(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        let l = l.split("//").next().unwrap_or("").trim();
        if l.is_empty() {
            return None;
        }
        Some(match l.strip_prefix('"') {
            Some(rest) => rest.split('"').next().unwrap_or("").to_string(),
            None => l.split_whitespace().next().unwrap_or("").to_string(),
        })
    }).collect()
}

/// The body armor a file describes (the type `BodyArmor`: after the encumbrance, the armor on the
/// chest, the stomach, the legs and the head, each a kind the gunfire chart names), or none for
/// any other type, or a kind the chart does not know
pub fn parse_armor(text: &str) -> Option<crate::gfcm::BodyArmor> {
    use crate::gfcm::Armor;
    let v = values(text);
    if !v.get(2)?.eq_ignore_ascii_case("BodyArmor") {
        return None;
    }
    let kind = |i: usize| Armor::from_name(v.get(i)?);
    Some(crate::gfcm::BodyArmor { chest: kind(4)?, abdomen: kind(5)?, legs: kind(6)?, head: kind(7)? })
}

/// Which set of motions a body plays, by the uniform it wears (the `MotionType` line of its armor
/// file). Their numbers are 0 to 4 in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MotionClass {
    /// `TeamMotionType`, and a body with no uniform
    #[default]
    Team,
    /// `HeavyTeamMotionType`
    HeavyTeam,
    /// `TerroristMotionType`
    Terrorist,
    /// `Terrorist2MotionType`
    Terrorist2,
    /// `HostageMotionType`
    Hostage,
}

impl MotionClass {
    /// The class a `MotionType` word names; any word it does not know is a team's
    pub fn from_name(name: &str) -> MotionClass {
        match name.to_ascii_lowercase().as_str() {
            "heavyteammotiontype" => MotionClass::HeavyTeam,
            "terroristmotiontype" => MotionClass::Terrorist,
            "terrorist2motiontype" => MotionClass::Terrorist2,
            "hostagemotiontype" => MotionClass::Hostage,
            _ => MotionClass::Team,
        }
    }

    /// Whether the class plays the terrorists' motions (legs and rests): terrorists and hostages
    pub fn terrorist_column(self) -> bool {
        matches!(self, MotionClass::Terrorist | MotionClass::Terrorist2 | MotionClass::Hostage)
    }
}

/// The class an armor file's `MotionType` line names, or none for a file with no such line
pub fn parse_motion_class(text: &str) -> Option<MotionClass> {
    values(text).iter().find(|v| v.to_ascii_lowercase().ends_with("motiontype")).map(|v| MotionClass::from_name(v))
}

/// The class of the first of a kit's equipment files that has a `MotionType` line: its uniform's
pub fn read_motion_class(dir: &Path, equipment: &[(String, u32)]) -> Option<MotionClass> {
    equipment.iter().find_map(|(file, _)| {
        let path = crate::gamedata::resolve(&dir.join(file))?;
        parse_motion_class(&String::from_utf8_lossy(&crate::gamedata::read(path).ok()?))
    })
}

/// The body armor among a kit's equipment (file names with counts, as a plan or a kit lists them):
/// the first armor file there that can be read; none without one
pub fn read_armor(dir: &Path, equipment: &[(String, u32)]) -> Option<crate::gfcm::BodyArmor> {
    equipment.iter().find_map(|(file, _)| {
        let path = crate::gamedata::resolve(&dir.join(file))?;
        parse_armor(&String::from_utf8_lossy(&crate::gamedata::read(path).ok()?))
    })
}

/// What the body armor among a kit's equipment weighs: 0 without one
pub fn armor_weight(dir: &Path, equipment: &[(String, u32)]) -> u32 {
    equipment.iter().find_map(|(file, _)| {
        let path = crate::gamedata::resolve(&dir.join(file))?;
        let text = String::from_utf8_lossy(&crate::gamedata::read(path).ok()?).into_owned();
        parse_armor(&text)?;
        values(&text).get(3)?.parse().ok()
    }).unwrap_or(0)
}

/// What a character's kit weighs on it besides its guns: the armor, the items (a charge or a dropped device by
/// its count) and the grenades it never throws, then what one frag grenade and one flashbang weigh
pub fn kit_weights(dir: &Path, equipment: &[(String, u32)]) -> [u32; 3] {
    let weight = |d: &[(Rc<ItemDef>, u32)]| d.iter().map(|(def, n)| match def.kind {
        ItemKind::Charge(_) | ItemKind::Drop => def.encumbrance * n,
        _ => def.encumbrance,
    }).sum::<u32>();
    let mut out = [armor_weight(dir, equipment) + weight(&read_items(dir, equipment)), 0, 0];
    for line in equipment {
        for (def, n) in read_grenades(dir, std::slice::from_ref(line)) {
            if line.0.eq_ignore_ascii_case("ex_frag.eq") {
                out[1] = def.encumbrance;
            } else if line.0.eq_ignore_ascii_case("ex_flash.eq") {
                out[2] = def.encumbrance;
            } else {
                out[0] += def.encumbrance * n;
            }
        }
    }
    out
}

/// The grenade a file describes, or none if its type is not `Grenade`
pub fn parse(text: &str) -> Option<GrenadeDef> {
    let v = values(text);
    if !v.get(2)?.eq_ignore_ascii_case("grenade") {
        return None;
    }
    let model = v.get(8)?;
    Some(GrenadeDef {
        name: v.get(1)?.clone(),
        model: model.clone(),
        class: Class::from_name(v.get(9)?),
        explosion: v.get(9)?.clone(),
        encumbrance: v.get(3)?.parse().ok()?,
    })
}

/// What a "DropItem" is, by its simulation name: a device put down on the floor for good
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropKind {
    /// "RemoteHeartbeatSensor": senses on its own for the side of the man who put it down
    Sensor,
    /// "RemoteHeartbeatSensorJammer": hides that side's own men from the other side's sensors
    Jammer,
    /// "RemoteFakeHeartbeatPuck": a heartbeat with nobody there
    Decoy,
}

impl ItemDef {
    /// Which device a "DropItem" puts down; none for any other item and for a name the game does not know
    pub fn drop_kind(&self) -> Option<DropKind> {
        if self.kind != ItemKind::Drop {
            return None;
        }
        match self.name.to_ascii_lowercase().as_str() {
            "remoteheartbeatsensor" => Some(DropKind::Sensor),
            "remoteheartbeatsensorjammer" => Some(DropKind::Jammer),
            "remotefakeheartbeatpuck" => Some(DropKind::Decoy),
            _ => None,
        }
    }
}

/// What a non-grenade item is, by the file's type and its simulation name
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// "HeartbeatSensor": shows the heartbeats of those in range
    HeartbeatSensor,
    /// "HeartbeatSensorJammer": hides the carrier's own heartbeat from the enemy's
    SensorJammer,
    /// "Demolitions Kit": disarms and plants explosives
    DemolitionsKit,
    /// "Electronics Kit": bugs, cameras, security panels and files
    ElectronicsKit,
    /// "LockPick Kit": opens a locked door
    LockpickKit,
    /// The type `Binocular`: a zoom view
    Binoculars,
    /// The type "Remote Charge"
    Charge(ChargeKind),
    /// The type `DropItem`: a decoy or a remote sensor put down on the floor
    Drop,
}

/// The remote charges, by simulation name
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeKind {
    /// "BreachingCharge": on a door
    Breaching,
    /// "C4": on any surface
    C4,
    /// "Claymore Mine": on any surface, goes off at those who pass in front of it
    Claymore,
    /// "Proximity Mine": on the floor, goes off at those who come near
    Proximity,
}

/// An item that is not a grenade, a gun or armor: one of the kit's gadgets (`ex_*.eq`)
#[derive(Clone, Debug, PartialEq)]
pub struct ItemDef {
    /// The text file's key for the name: "ST_EQP_HBSENSOR"
    pub key: String,
    /// The simulation name: "HeartbeatSensor"
    pub name: String,
    /// The file's type: "Special", "Remote Charge", "DropItem" or "Binocular"
    pub type_name: String,
    pub kind: ItemKind,
    pub encumbrance: u32,
    /// The inventory bitmap, `ex_hbsensor_inv.rsb`, then the icon bitmap, `act_inv_hb.rsb`
    pub inventory: String,
    pub icon: String,
    pub reticle: String,
    /// The model of a charge or a dropped item: "breach_charge.qob"
    pub model: Option<String>,
    /// The record of `ecm.txt` a charge goes off as: "Breaching Charge"
    pub explosion: Option<String>,
    /// The binoculars' zoom multipliers, in the order of zooming in
    pub zooms: Vec<f32>,
}

impl ItemDef {
    /// The name as the screen shows it, from the text file's key (`texts`) or else the
    /// simulation name, in capitals: "HEARTBEAT SENSOR"
    pub fn label(&self, texts: &std::collections::HashMap<String, String>) -> String {
        self.title(texts).to_ascii_uppercase()
    }

    /// The same name in the text file's own case: "Heartbeat Sensor"
    pub fn title(&self, texts: &std::collections::HashMap<String, String>) -> String {
        texts.get(&self.key).filter(|t| !t.is_empty()).map_or_else(|| self.name.clone(), |t| t.clone())
    }
}

fn kind_of(type_name: &str, name: &str) -> Option<ItemKind> {
    let n = name.to_ascii_lowercase();
    Some(match type_name.to_ascii_lowercase().as_str() {
        "binocular" => ItemKind::Binoculars,
        "dropitem" => ItemKind::Drop,
        "remote charge" => ItemKind::Charge(if n.contains("breach") {
            ChargeKind::Breaching
        } else if n.contains("claymore") {
            ChargeKind::Claymore
        } else if n.contains("prox") {
            ChargeKind::Proximity
        } else {
            ChargeKind::C4
        }),
        "special" => match n.as_str() {
            "heartbeatsensor" => ItemKind::HeartbeatSensor,
            "heartbeatsensorjammer" => ItemKind::SensorJammer,
            "demolitions kit" => ItemKind::DemolitionsKit,
            "electronics kit" => ItemKind::ElectronicsKit,
            "lockpick kit" => ItemKind::LockpickKit,
            _ => return None,
        },
        _ => return None,
    })
}

/// The gadget a file describes, or none if its type is `Grenade`, armor, a weapon or unknown
pub fn parse_item(text: &str) -> Option<ItemDef> {
    let v = values(text);
    let type_name = v.get(2)?.clone();
    let kind = kind_of(&type_name, v.get(1)?)?;
    let get = |i: usize| v.get(i).cloned();
    // Specials have no count bitmap, so their reticle is a line earlier; binoculars have the
    // reticle, then how many zooms and the zooms
    let (reticle, model, explosion, zooms) = match kind {
        ItemKind::Binoculars => {
            let n: usize = get(7).and_then(|n| n.parse().ok()).unwrap_or(0);
            (get(6)?, None, None, (0..n).filter_map(|k| get(8 + k)?.parse().ok()).collect())
        }
        ItemKind::HeartbeatSensor | ItemKind::SensorJammer | ItemKind::DemolitionsKit | ItemKind::ElectronicsKit | ItemKind::LockpickKit => (get(6)?, None, None, Vec::new()),
        ItemKind::Charge(_) | ItemKind::Drop => (get(7)?, get(8), get(9), Vec::new()),
    };
    Some(ItemDef {
        key: v.first()?.clone(),
        name: v.get(1)?.clone(),
        type_name,
        kind,
        encumbrance: v.get(3)?.parse().ok()?,
        inventory: get(4)?,
        icon: get(5)?,
        reticle,
        model,
        explosion,
        zooms,
    })
}

/// A plan's equipment lines with a file listed twice added up, in the plan's order
fn merged(equipment: &[(String, u32)]) -> Vec<(String, u32)> {
    let mut merged: Vec<(String, u32)> = Vec::new();
    for (file, count) in equipment {
        match merged.iter_mut().find(|(f, _)| f.eq_ignore_ascii_case(file)) {
            Some(m) => m.1 += count,
            None => merged.push((file.clone(), *count)),
        }
    }
    merged
}

/// The simulation names (lowercase) of a kit's items, grenades included, in the plan's order
pub fn item_order(dir: &Path, equipment: &[(String, u32)]) -> Vec<String> {
    merged(equipment).iter().filter_map(|(file, _)| {
        let path = crate::gamedata::resolve(&dir.join(file))?;
        let text = String::from_utf8_lossy(&crate::gamedata::read(path).ok()?).into_owned();
        let name = parse(&text).map(|d| d.name).or_else(|| parse_item(&text).map(|d| d.name))?;
        Some(name.to_ascii_lowercase())
    }).collect()
}

/// The gadgets among a kit's equipment (sensors, kits, charges, binoculars, drop items) with how
/// many of each, in the plan's order. Grenades, armor and files that cannot be read are left out.
pub fn read_items(dir: &Path, equipment: &[(String, u32)]) -> Vec<(Rc<ItemDef>, u32)> {
    merged(equipment).iter().filter_map(|(file, count)| {
        let path = crate::gamedata::resolve(&dir.join(file))?;
        let def = parse_item(&String::from_utf8_lossy(&crate::gamedata::read(path).ok()?))?;
        Some((Rc::new(def), *count))
    }).collect()
}

/// The grenade-type items among a kit's equipment (file names with how many of each, as a plan
/// gives them), in the plan's order. Other items, and files that cannot be read, are left out.
pub fn read_grenades(dir: &Path, equipment: &[(String, u32)]) -> Vec<(Rc<GrenadeDef>, u32)> {
    // A plan may list a file twice (`"ex_flash.eq" 3` on two lines): they add up
    let mut merged: Vec<(String, u32)> = Vec::new();
    for (file, count) in equipment {
        match merged.iter_mut().find(|(f, _)| f.eq_ignore_ascii_case(file)) {
            Some(m) => m.1 += count,
            None => merged.push((file.clone(), *count)),
        }
    }
    merged.iter().filter_map(|(file, count)| {
        let path = crate::gamedata::resolve(&dir.join(file))?;
        let def = parse(&String::from_utf8_lossy(&crate::gamedata::read(path).ok()?))?;
        Some((Rc::new(def), *count))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLASH: &str = "ST_EQP_FLASHBANG\t// Position of name text in localization file\n\"Flashbang\"\t\t// Simulation name\nGrenade\t\t\t// Type\n5\t\t\t// Encumberance\n\"ex_flash_inv.rsb\"\n\"act_inv_flash.rsb\"\n\"longclip.rsb\"\n\"grenade\"\t\t// Reticule Type Name\n\"flashbang.sob\"\t\t// Model filename\n\"Flashbang\"\t\t// Explosion Class\t\n";
    const FRAG: &str = "ST_EQP_FRAG_GRENADE\n\"FragGrenade\"\nGrenade\n5\n\"a\"\n\"b\"\n\"c\"\n\"grenade\"\n\"grenade.sob\"\n\"Grenade\"\n";
    const KIT: &str = "ST_EQP_LOCKPICK_KIT\n\"LockPick Kit\"\nSpecial\n20\n\"a\"\n\"b\"\n\"none\"\n";
    const CHARGE: &str = "ST_EQP_C4\n\"C4\"\n\"Remote Charge\"\n10\n\"a\"\n\"b\"\n\"c\"\n\"grenade\"\n\"c4.rob\"\n\"C4\"\n";

    const HB: &str = "ST_EQP_HBSENSOR\t\t\t// Position of name text in localization file\n\"HeartbeatSensor\"\t\t// Simulation name\nSpecial\t\t\t\t// Type\n20\n\"ex_hbsensor_inv.rsb\"\n\"act_inv_hb.rsb\"\n\"original cross\"\n";
    const BINOC: &str = "ST_EQP_BINOCULARS\n\"Binoculars\"\nBinocular\n20\n\"ex_binoculars_inv.rsb\"\n\"act_inv_binoc.rsb\"\n\"binocular\"\n2\t\t// Number zoom multipliers\n// List of zoom multipliers in order of zooming out.\n4.0\n8.0\n\n";
    const BREACH: &str = "ST_EQP_BREACHING_CHARGE\n\"BreachingCharge\"\n\"Remote Charge\"\n30\n\"ex_breach_inv.rsb\"\n\"act_inv_breach.rsb\"\n\"longclip.rsb\"\n\"grenade\"\n\"breach_charge.qob\"\n\"Breaching Charge\"";
    const PUCK: &str = "ST_EQP_FALSE_HBPUCK\n\"RemoteFakeHeartbeatPuck\"\n\"DropItem\"\n10\n\"ex_falsehbpuck_inv.rsb\"\n\"act_inv_falsehbpuck.rsb\"\n\"longclip.rsb\"\n\"none\"\n\"hbpuck.sob\"\n";

    #[test]
    fn a_special_file_has_no_count_bitmap_so_its_reticle_is_the_seventh_value() {
        let d = parse_item(HB).unwrap();
        assert_eq!((d.kind, d.name.as_str(), d.encumbrance, d.inventory.as_str(), d.icon.as_str(), d.reticle.as_str()), (ItemKind::HeartbeatSensor, "HeartbeatSensor", 20, "ex_hbsensor_inv.rsb", "act_inv_hb.rsb", "original cross"));
        assert!(d.model.is_none() && d.explosion.is_none());
    }

    #[test]
    fn binoculars_list_their_zooms() {
        let d = parse_item(BINOC).unwrap();
        assert_eq!((d.kind, d.reticle.as_str(), d.zooms.clone()), (ItemKind::Binoculars, "binocular", vec![4.0, 8.0]));
    }

    #[test]
    fn a_charge_has_a_model_and_an_explosion_class() {
        let d = parse_item(BREACH).unwrap();
        assert_eq!(d.kind, ItemKind::Charge(ChargeKind::Breaching));
        assert_eq!((d.model.as_deref(), d.explosion.as_deref()), (Some("breach_charge.qob"), Some("Breaching Charge")));
        let p = parse_item(PUCK).unwrap();
        assert_eq!((p.kind, p.model.as_deref(), p.explosion), (ItemKind::Drop, Some("hbpuck.sob"), None));
    }

    const MEDIUM: &str = "RSS_NONE\t\t// Position of name text in localization file\n\"\"\t\t\t// Simulation name\nBodyArmor\t\t// Type\n180\t\t\t// Encumberance\n\"standard armor\"\t// Chest Protection\n\"standard armor\"\t// Stomach Protection\n\"light armor\"\t\t// Legs Protection\n\"heavy armor\"\t// Head Protection\n\"TeamMotionType\" \t// MotionType";

    #[test]
    fn the_motion_class_comes_from_the_uniform() {
        let eq = |word: &str| MEDIUM.replace("\"TeamMotionType\" \t// MotionType", &format!("\"{word}\" \t// MotionType"));
        for (word, class) in [
            ("TeamMotionType", MotionClass::Team), ("HeavyTeamMotionType", MotionClass::HeavyTeam), ("TerroristMotionType", MotionClass::Terrorist),
            ("Terrorist2MotionType", MotionClass::Terrorist2), ("HostageMotionType", MotionClass::Hostage), ("SomethingElseMotionType", MotionClass::Team),
        ] {
            assert_eq!(parse_motion_class(&eq(word)), Some(class), "{word}");
        }
        // A file with no such line says nothing, and a body with no uniform plays a team's
        assert_eq!(parse_motion_class(FLASH), None);
        assert_eq!(MotionClass::default(), MotionClass::Team);
        assert!(MotionClass::Hostage.terrorist_column() && MotionClass::Terrorist.terrorist_column() && !MotionClass::HeavyTeam.terrorist_column());
        // In the data every hostage kit wears H_ARM1 (a hostage), a terrorist's armor says terrorist
        let dir = Path::new("data/kit");
        let Some(kit) = crate::util::find_file(dir, "TER_BT_Grunt_02_ak47", "kit") else { return };
        assert_eq!(crate::kit::read(&kit).unwrap().motion, MotionClass::Terrorist);
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut hostages = 0;
        for path in entries.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_uppercase().starts_with("HOS_"))) {
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kit")) {
                assert_eq!(crate::kit::read(&path).unwrap().motion, MotionClass::Hostage, "{}", path.display());
                hostages += 1;
            }
        }
        assert!(hostages > 100, "{hostages} hostage kits");
    }

    #[test]
    fn an_armor_file_says_what_each_part_of_the_body_wears() {
        use crate::gfcm::{Armor, BodyArmor};
        assert_eq!(parse_armor(MEDIUM), Some(BodyArmor { chest: Armor::Standard, abdomen: Armor::Standard, legs: Armor::Light, head: Armor::Heavy }));
        // Not armor, or armor of a kind the chart does not know
        assert_eq!(parse_armor(FLASH), None);
        assert_eq!(parse_armor(&MEDIUM.replace("heavy armor", "paper armor")), None);
        assert_eq!(parse_armor("RSS_NONE\n\"\"\nBodyArmor\n180\n"), None);
    }

    #[test]
    fn the_games_armor_files_read() {
        use crate::gfcm::{Armor, BodyArmor};
        let dir = Path::new("data/kit");
        if !dir.join("medium_grey.eq").exists() {
            return;
        }
        let read = |file: &str| read_armor(dir, &[("ex_flash.eq".to_string(), 3), (file.to_string(), 1)]);
        assert_eq!(read("light_grey.eq"), Some(BodyArmor::LIGHT));
        assert_eq!(read("medium_grey.eq"), Some(BodyArmor { chest: Armor::Standard, abdomen: Armor::Standard, legs: Armor::Light, head: Armor::Standard }));
        assert_eq!(read("heavy_grey.eq"), Some(BodyArmor { chest: Armor::Heavy, abdomen: Armor::Heavy, legs: Armor::Light, head: Armor::Heavy }));
        // The terrorists' kits' armor, in the case the kits write its name
        assert_eq!(read("TR_ARM2.eq"), Some(BodyArmor { chest: Armor::Standard, abdomen: Armor::Standard, legs: Armor::Light, head: Armor::Light }));
        assert_eq!(read("tr_arm3.eq"), Some(BodyArmor { chest: Armor::Standard, abdomen: Armor::Standard, legs: Armor::Standard, head: Armor::Standard }));
        // A kit with no armor file wears none
        assert_eq!(read_armor(dir, &[("ex_flash.eq".to_string(), 3)]), None);
        // Every armor file of the game reads
        for f in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("eq"))) {
            let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).into_owned();
            if values(&text).get(2).is_some_and(|t| t.eq_ignore_ascii_case("BodyArmor")) {
                assert!(parse_armor(&text).is_some(), "{}", f.display());
            }
        }
    }

    #[test]
    fn grenades_armor_and_unknown_specials_are_not_gadgets() {
        assert!(parse_item(FLASH).is_none() && parse_item(FRAG).is_none());
        assert!(parse_item("RSS_NONE\n\"\"\nBodyArmor\n180\n").is_none());
        assert!(parse_item("").is_none());
    }

    #[test]
    fn the_data_gadgets_all_read_with_their_kinds() {
        let dir = Path::new("data/kit");
        if !dir.join("ex_hbsensor.eq").exists() {
            return;
        }
        let want = [("ex_hbsensor.eq", ItemKind::HeartbeatSensor), ("ex_hbsensorjammer.eq", ItemKind::SensorJammer), ("ex_demokit.eq", ItemKind::DemolitionsKit),
            ("ex_eleckit.eq", ItemKind::ElectronicsKit), ("ex_lockkit.eq", ItemKind::LockpickKit), ("ex_binoculars.eq", ItemKind::Binoculars),
            ("ex_breach.eq", ItemKind::Charge(ChargeKind::Breaching)), ("ex_c4.eq", ItemKind::Charge(ChargeKind::C4)),
            ("ex_claymore.eq", ItemKind::Charge(ChargeKind::Claymore)), ("ex_proximitymine.eq", ItemKind::Charge(ChargeKind::Proximity)),
            ("ex_falsehbpuck.eq", ItemKind::Drop), ("ex_sahbsensor.eq", ItemKind::Drop)];
        for (file, kind) in want {
            let got = read_items(dir, &[(file.to_string(), 1)]);
            assert_eq!(got.first().map(|(d, _)| d.kind), Some(kind), "{file}");
        }
        // Grenades, armor and the dummy magazine file are not gadgets
        let none = read_items(dir, &[("ex_flash.eq", 3), ("medium_grey.eq", 1), ("ex_primmags.eq", 1)].map(|(f, n)| (f.to_string(), n)));
        assert!(none.is_empty());
        let bin = read_items(dir, &[("ex_binoculars.eq".to_string(), 1)]).remove(0).0;
        assert_eq!(bin.zooms, [4.0, 8.0]);
    }

    #[test]
    fn a_kits_gadgets_come_with_their_counts_in_the_plans_order() {
        let dir = Path::new("data/kit");
        if !dir.join("ex_hbsensor.eq").exists() {
            return;
        }
        let equipment = [("medium_grey.eq", 1), ("ex_flash.eq", 3), ("ex_breach.eq", 1), ("ex_hbsensor.eq", 1), ("EX_BREACH.EQ", 1)].map(|(f, n)| (f.to_string(), n));
        let got: Vec<(String, u32)> = read_items(dir, &equipment).into_iter().map(|(d, n)| (d.name.clone(), n)).collect();
        assert_eq!(got, [("BreachingCharge".to_string(), 2), ("HeartbeatSensor".to_string(), 1)]);
    }

    #[test]
    fn a_flashbang_file_reads_as_a_flashbang_with_its_own_model() {
        let d = parse(FLASH).unwrap();
        assert_eq!((d.name.as_str(), d.model.as_str(), d.class, d.encumbrance), ("Flashbang", "flashbang.sob", Class::Flashbang, 5));
        assert_eq!(d.label(), "FLASHBANG");
        assert_eq!(d, GrenadeDef::flashbang());
    }

    #[test]
    fn a_frag_file_reads_as_a_blast_grenade() {
        let d = parse(FRAG).unwrap();
        assert_eq!((d.model.as_str(), d.class), ("grenade.sob", Class::Frag));
        assert_eq!(d.label(), "FRAG GRENADE");
        assert_eq!(d, GrenadeDef::frag());
    }

    #[test]
    fn only_the_grenade_type_is_a_grenade() {
        assert!(parse(KIT).is_none());
        assert!(parse(CHARGE).is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn a_kits_grenades_come_with_their_counts_in_the_plans_order() {
        let dir = Path::new("data/kit");
        if !dir.join("ex_flash.eq").exists() {
            return;
        }
        let equipment = [("medium_grey.eq", 1), ("ex_flash.eq", 3), ("ex_hbsensor.eq", 1), ("ex_frag.eq", 2), ("ex_smoke.eq", 1)].map(|(f, n)| (f.to_string(), n));
        let got: Vec<(String, u32)> = read_grenades(dir, &equipment).into_iter().map(|(d, n)| (d.name.clone(), n)).collect();
        assert_eq!(got, [("Flashbang".to_string(), 3), ("FragGrenade".to_string(), 2), ("SmokeGrenade".to_string(), 1)]);
    }

    #[test]
    fn a_file_listed_twice_counts_both_times() {
        let dir = Path::new("data/kit");
        if !dir.join("ex_flash.eq").exists() {
            return;
        }
        let equipment = [("ex_flash.eq".to_string(), 3), ("EX_FLASH.EQ".to_string(), 3)];
        let got = read_grenades(dir, &equipment);
        assert_eq!(got.iter().map(|(d, n)| (d.name.as_str(), *n)).collect::<Vec<_>>(), [("Flashbang", 6)]);
    }

    #[test]
    fn the_models_of_the_data_grenades_exist() {
        let dir = Path::new("data/kit");
        if !dir.join("ex_flash.eq").exists() {
            return;
        }
        for f in ["ex_flash.eq", "ex_frag.eq", "ex_smoke.eq"] {
            let d = read_grenades(dir, &[(f.to_string(), 1)]).remove(0).0;
            assert!(Path::new("data/model").join(&d.model).exists(), "{}", d.model);
        }
    }

    #[test]
    fn what_flies_is_named_by_one_byte_and_comes_back_the_same() {
        for d in [GrenadeDef::frag(), GrenadeDef::flashbang(), GrenadeDef::smoke()] {
            let back = GrenadeDef::from_wire_kind(GrenadeDef::wire_kind(Some(&d)));
            assert_eq!((back.name, back.model), (d.name, d.model));
        }
        assert_eq!(GrenadeDef::wire_kind(None), 0);
        assert_eq!(GrenadeDef::from_wire_kind(200).name, "FragGrenade");
    }

    #[test]
    fn an_armor_file_and_a_grenade_give_their_weight_to_what_a_character_carries() {
        let dir = std::env::temp_dir().join(format!("rr-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.eq"), "RSS_NONE\n\"\"\nBodyArmor\n180\n\"standard armor\"\n\"standard armor\"\n\"light armor\"\n\"light armor\"\n").unwrap();
        std::fs::write(dir.join("f.eq"), "K\n\"FragGrenade\"\nGrenade\n5\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"g.sob\"\n\"Grenade\"\n").unwrap();
        let worn = [("a.eq".to_string(), 1), ("f.eq".to_string(), 3), ("none.eq".to_string(), 1)];
        assert_eq!(armor_weight(&dir, &worn), 180);
        assert_eq!(kit_weights(&dir, &worn), [180 + 3 * 5, 0, 0]);
        std::fs::rename(dir.join("f.eq"), dir.join("ex_frag.eq")).unwrap();
        assert_eq!(kit_weights(&dir, &[("a.eq".to_string(), 1), ("ex_frag.eq".to_string(), 3)]), [180, 5, 0]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
