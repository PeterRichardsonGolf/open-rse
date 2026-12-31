//! The planning pages' KIT page: the mission roster with each operative's primary weapon and
//! uniform, and the selected operative's slots (primary and secondary with ammunition and
//! "magazines x rounds", two items with counts, the uniform), all read from the plan's members
//! and the game's kit files (`kit/primary.itm`, `secondary.itm`, `special.itm`, `uniforms.itm`,
//! each weapon's `.wpn`, each ammunition's `.amo`), names through the string table.
//!
//! The lists are read the way the original reads them: every layer that has the file, the game's
//! `data/` first and the mods after it, an entry named by the same weapon or equipment file
//! replacing the earlier one in its place and a new one added at the end.

use std::cell::RefCell;
use std::collections::HashMap;

use super::tables::Tables;
use crate::datapath::DataPath;
use crate::plan::{Member, Plan};

/// One line of a list file: a weapon, an item, or a uniform
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// The string table key of its name
    pub token: String,
    /// Its picture's name (`pw_m4sd`)
    pub picture: String,
    /// The file its description is in (`pw_m4.txt`, under `text/kit/<language>/`)
    pub desc: String,
    /// The `.wpn` or `.eq` file, as written
    pub file: String,
    /// A weapon's number of magazines, an item's quantity
    pub count: u32,
    /// 0 for all games, 1 single player, 2 multiplayer
    pub game_type: u32,
    /// The ammunition files of a weapon, in the file's order
    pub ammo: Vec<String>,
}

/// The words of a list file: what is in double quotes or between spaces, with each line's `//`
/// comment cut off
pub fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("");
        let mut rest = line.trim();
        while !rest.is_empty() {
            if let Some(quoted) = rest.strip_prefix('"') {
                let end = quoted.find('"').unwrap_or(quoted.len());
                out.push(quoted[..end].to_string());
                rest = quoted[(end + 1).min(quoted.len())..].trim_start();
            } else {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                out.push(rest[..end].to_string());
                rest = rest[end..].trim_start();
            }
        }
    }
    out
}

fn picture(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    lower.strip_suffix(".bmp").or(lower.strip_suffix(".rsb")).map_or(name.to_string(), str::to_string)
}

/// `primary.itm` and `secondary.itm`: a count, then per weapon its name token, description file,
/// picture, frames, weapon file, magazines, game type, the number of ammunition types and their files
pub fn parse_weapons(text: &str) -> Vec<Item> {
    let w = words(text);
    let n: usize = w.first().and_then(|n| n.parse().ok()).unwrap_or(0);
    let mut at = 1;
    let mut out = Vec::new();
    for _ in 0..n {
        let Some(e) = w.get(at..at + 8) else { break };
        let kinds: usize = e[7].parse().unwrap_or(0);
        let Some(ammo) = w.get(at + 8..at + 8 + kinds) else { break };
        let game_type = e[6].parse().unwrap_or(0);
        // A multiplayer-only entry is not added
        if game_type != 2 {
            out.push(Item { token: e[0].clone(), desc: e[1].clone(), picture: picture(&e[2]), file: e[4].clone(), count: e[5].parse().unwrap_or(0), game_type, ammo: ammo.to_vec() });
        }
        at += 8 + kinds;
    }
    out
}

/// `special.itm`: a count, then per item its name token, description file, picture, frames, equipment
/// file, quantity and game type
pub fn parse_specials(text: &str) -> Vec<Item> {
    let w = words(text);
    let n: usize = w.first().and_then(|n| n.parse().ok()).unwrap_or(0);
    (0..n).map_while(|k| w.get(1 + 7 * k..8 + 7 * k)).map(|e| Item {
        token: e[0].clone(), desc: e[1].clone(), picture: picture(&e[2]), file: e[4].clone(), count: e[5].parse().unwrap_or(0), game_type: e[6].parse().unwrap_or(0), ammo: Vec::new(),
    }).filter(|i| i.game_type != 2).collect()
}

/// `uniforms.itm`: a count, then per uniform its name token, description file, picture and the
/// equipment file that is its armour
pub fn parse_uniforms(text: &str) -> Vec<Item> {
    let w = words(text);
    let n: usize = w.first().and_then(|n| n.parse().ok()).unwrap_or(0);
    (0..n).map_while(|k| w.get(1 + 4 * k..5 + 4 * k)).map(|e| Item { token: e[0].clone(), desc: e[1].clone(), picture: picture(&e[2]), file: e[3].clone(), count: 1, game_type: 0, ammo: Vec::new() }).collect()
}

/// `models.itm`: a count, then per model the folder of `data/character` it is in, how many
/// models (levels of detail) it has and their names
pub fn parse_models(text: &str) -> Vec<(String, Vec<String>)> {
    let w = words(text);
    let n: usize = w.first().and_then(|n| n.parse().ok()).unwrap_or(0);
    let mut at = 1;
    let mut out = Vec::new();
    for _ in 0..n {
        let (Some(folder), Some(lods)) = (w.get(at), w.get(at + 1).and_then(|n| n.parse::<usize>().ok())) else { break };
        let Some(names) = w.get(at + 2..at + 2 + lods) else { break };
        out.push((folder.clone(), names.to_vec()));
        at += 2 + lods;
    }
    out
}

/// One layer's entries over what the earlier layers gave: an entry for a file already listed
/// replaces it where it stands, any other is added at the end
pub fn merge(into: &mut Vec<Item>, layer: Vec<Item>) {
    for item in layer {
        match into.iter_mut().find(|i| i.file.eq_ignore_ascii_case(&item.file)) {
            Some(old) => *old = item,
            None => into.push(item),
        }
    }
}

/// An ammunition file (`*.amo`): the picture of its round and its plain name, which the string
/// table turns into the name shown
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ammo {
    pub picture: String,
    pub name: String,
}

pub fn parse_ammo(text: &str) -> Option<Ammo> {
    let w = words(text);
    Some(Ammo { picture: picture(w.get(1)?), name: w.get(2)?.clone() })
}

/// A weapon file's magazine size: the first number after its three names
pub fn parse_rounds(text: &str) -> Option<u32> {
    words(text).get(3)?.parse().ok()
}

/// What the kit files list, with the files it looks up as it is asked
pub struct Catalogue {
    dp: DataPath,
    pub primary: Vec<Item>,
    pub secondary: Vec<Item>,
    pub special: Vec<Item>,
    pub uniforms: Vec<Item>,
    /// The models of each uniform, by the uniform's place in its list: the ones its own layer's models file has at the
    /// uniform's place in that layer (none: the file is short of it)
    pub models: Vec<(String, Vec<String>)>,
    texts: RefCell<HashMap<String, String>>,
    rounds: RefCell<HashMap<String, Option<u32>>>,
    ammo: RefCell<HashMap<String, Option<Ammo>>>,
}

impl Catalogue {
    /// The lists of every layer of the data path, the game's `data/` first (the path lists the
    /// highest layer first)
    pub fn load(dp: &DataPath) -> Catalogue {
        let read = |which: usize, rel: &str, parse: fn(&str) -> Vec<Item>| {
            let mut all = Vec::new();
            for root in dp.kit_roots(which).iter().rev() {
                if let Some(text) = crate::util::find_path(root, rel).filter(|p| p.is_file()).and_then(|p| std::fs::read(p).ok()) {
                    merge(&mut all, parse(&String::from_utf8_lossy(&text)));
                }
            }
            all
        };
        // The original folds a uniform two layers list and not its model, so every uniform after it wore another's
        // model: fixed, the two files of a layer are paired before the layers are put together
        let (mut uniforms, mut models) = (Vec::<Item>::new(), Vec::new());
        for root in dp.kit_roots(3).iter().rev() {
            let file = |rel: &str| crate::util::find_path(root, rel).filter(|p| p.is_file()).and_then(|p| std::fs::read(p).ok());
            let Some(text) = file("kit/uniforms.itm") else { continue };
            let own = file("kit/models.itm").map(|b| parse_models(&String::from_utf8_lossy(&b))).unwrap_or_default();
            for (k, item) in parse_uniforms(&String::from_utf8_lossy(&text)).into_iter().enumerate() {
                let model = own.get(k).cloned();
                match uniforms.iter().position(|u| u.file.eq_ignore_ascii_case(&item.file)) {
                    Some(at) => {
                        uniforms[at] = item;
                        if let Some(model) = model {
                            models[at] = model;
                        }
                    }
                    None => {
                        uniforms.push(item);
                        models.push(model.unwrap_or_default());
                    }
                }
            }
        }
        Catalogue {
            dp: dp.clone(),
            primary: read(0, "kit/primary.itm", parse_weapons),
            secondary: read(1, "kit/secondary.itm", parse_weapons),
            special: read(2, "kit/special.itm", parse_specials),
            uniforms,
            models,
            texts: RefCell::default(),
            rounds: RefCell::default(),
            ammo: RefCell::default(),
        }
    }

    /// A catalogue of lists already read, with no files behind it
    pub fn of(primary: Vec<Item>, secondary: Vec<Item>, special: Vec<Item>, uniforms: Vec<Item>) -> Catalogue {
        Catalogue { dp: DataPath::default(), primary, secondary, special, uniforms, models: Vec::new(), texts: RefCell::default(), rounds: RefCell::default(), ammo: RefCell::default() }
    }

    pub fn find<'a>(list: &'a [Item], file: &str) -> Option<&'a Item> {
        list.iter().find(|i| i.file.eq_ignore_ascii_case(file))
    }

    /// A description file's text (`text/kit/english/pw_m4.txt`); nothing when it is not there
    pub fn description(&self, file: &str) -> String {
        if file.is_empty() {
            return String::new();
        }
        if let Some(t) = self.texts.borrow().get(file) {
            return t.clone();
        }
        let t = crate::langpath::find_with(&format!("text/kit/english/{file}"), |r| self.dp.find(r)).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).trim().to_string()).unwrap_or_default();
        self.texts.borrow_mut().insert(file.to_string(), t.clone());
        t
    }

    /// A weapon file's own text (`kit/pw_m4.wpn`, the highest layer's copy); none when it is not there
    pub fn weapon_text(&self, wpn: &str) -> Option<String> {
        self.dp.find(&format!("kit/{wpn}")).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// The magazine size in a weapon's file; none for the empty weapon and for a file not there
    pub fn rounds(&self, wpn: &str) -> Option<u32> {
        if let Some(r) = self.rounds.borrow().get(wpn) {
            return *r;
        }
        let r = self.dp.find(&format!("kit/{wpn}")).and_then(|p| std::fs::read(p).ok()).and_then(|b| parse_rounds(&String::from_utf8_lossy(&b)));
        self.rounds.borrow_mut().insert(wpn.to_string(), r);
        r
    }

    /// An ammunition file (`556x45(FMJ).amo`)
    pub fn ammo_file(&self, file: &str) -> Option<Ammo> {
        if let Some(a) = self.ammo.borrow().get(file) {
            return a.clone();
        }
        let a = self.dp.find(&format!("kit/{file}")).and_then(|p| std::fs::read(p).ok()).and_then(|b| parse_ammo(&String::from_utf8_lossy(&b)));
        self.ammo.borrow_mut().insert(file.to_string(), a.clone());
        a
    }

    /// The ammunition a plan names (`5.56x45mm(FMJ)`, the plain name in the ammunition's file):
    /// among the files its weapon's list gives, the one whose name it is
    pub fn ammo(&self, weapon: Option<&Item>, name: &str) -> Option<Ammo> {
        weapon.into_iter().flat_map(|w| w.ammo.iter()).filter_map(|f| self.ammo_file(f)).find(|a| a.name.eq_ignore_ascii_case(name))
            .or_else(|| self.ammo_file(&format!("{name}.amo")))
    }
}

fn is_none(file: &str) -> bool {
    file.is_empty() || file.eq_ignore_ascii_case("none.wpn") || file.eq_ignore_ascii_case("none.eq") || file.eq_ignore_ascii_case("none")
}

/// A row of the roster
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RosterRow {
    /// The portrait's bitmap name (`chavezm`)
    pub portrait: Option<String>,
    pub name: String,
    /// The primary weapon's name and the uniform's, as the roster shows them
    pub primary: String,
    pub uniform: String,
}

/// A weapon slot: the weapon, its ammunition, "magazines x rounds", and the pictures
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeaponSlot {
    pub name: String,
    pub picture: Option<String>,
    pub ammo: String,
    pub ammo_picture: Option<String>,
    pub magazines: String,
}

/// An item slot: what and how many
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemSlot {
    pub name: String,
    pub picture: Option<String>,
    pub count: String,
    /// How many are carried
    pub number: u32,
}

/// The selected operative's slots
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slots {
    pub primary: WeaponSlot,
    pub secondary: WeaponSlot,
    pub items: [ItemSlot; 2],
    pub uniform: ItemSlot,
}

/// The portrait's bitmap name from the plan's face file (`chavezm.bmp`)
fn portrait(face: &str) -> Option<String> {
    let stem = face.rsplit(['/', '\\']).next().unwrap_or(face);
    let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s);
    (!stem.is_empty()).then(|| stem.to_string())
}

/// The name a weapon file is shown by: its list entry's token through the string table (the empty
/// weapon's is the list's EMPTY entry)
fn weapon_name(cat: &Catalogue, tables: &Tables, file: &str) -> String {
    let entry = Catalogue::find(&cat.primary, file).or_else(|| Catalogue::find(&cat.secondary, file));
    entry.map(|e| tables.text(&e.token)).unwrap_or_default()
}

fn uniform_of<'a>(cat: &'a Catalogue, m: &Member) -> Option<&'a Item> {
    Catalogue::find(&cat.uniforms, &m.equipment.first()?.0)
}

/// One member's roster row: portrait, name, primary weapon and uniform
pub fn roster_row(m: &Member, cat: &Catalogue, tables: &Tables) -> RosterRow {
    RosterRow {
        portrait: portrait(&m.face),
        name: m.name.clone(),
        primary: weapon_name(cat, tables, m.weapons.first().filter(|w| !is_none(w)).map_or("none.wpn", |w| w.as_str())),
        uniform: uniform_of(cat, m).map(|u| tables.text(&u.token)).unwrap_or_default(),
    }
}

/// The roster: a row for each of the plan's members, in the plan's order, to eight
pub fn roster(plan: &Plan, cat: &Catalogue, tables: &Tables) -> Vec<RosterRow> {
    plan.members.iter().take(8).map(|m| roster_row(m, cat, tables)).collect()
}

/// An empty slot as the original shows it: the list's EMPTY entry (`none.wpn` or `none.eq`), its
/// name in the name box and in the ammunition's, its picture, no count
fn empty_slot(list: &[Item], file: &str, tables: &Tables) -> (String, Option<String>) {
    Catalogue::find(list, file).map(|e| (tables.text(&e.token), Some(e.picture.clone()))).unwrap_or_default()
}

fn weapon_slot(cat: &Catalogue, tables: &Tables, m: &Member, n: usize) -> WeaponSlot {
    let Some(file) = m.weapons.get(n).filter(|f| !is_none(f)) else {
        let (name, picture) = empty_slot(if n == 0 { &cat.primary } else { &cat.secondary }, "none.wpn", tables);
        return WeaponSlot { ammo: name.clone(), name, picture, ..WeaponSlot::default() };
    };
    let entry = if n == 0 { Catalogue::find(&cat.primary, file) } else { Catalogue::find(&cat.secondary, file) };
    let ammo = m.ammo.get(n).and_then(|a| cat.ammo(entry, a));
    let rounds = cat.rounds(file);
    let mags = m.magazines.get(n).copied();
    WeaponSlot {
        name: weapon_name(cat, tables, file),
        picture: entry.map(|e| e.picture.clone()),
        // The string table keys these names in double quotes
        ammo: ammo.as_ref().map(|a| tables.strings.get(&format!("\"{}\"", a.name)).or_else(|| tables.strings.get(&a.name)).cloned().unwrap_or_else(|| a.name.clone())).unwrap_or_default(),
        ammo_picture: ammo.map(|a| a.picture),
        magazines: match (mags, rounds) {
            (Some(m), Some(r)) => format!("{m}x{r}"),
            _ => String::new(),
        },
    }
}

fn item_slot(cat: &Catalogue, tables: &Tables, m: &Member, n: usize) -> ItemSlot {
    let empty = || {
        let (name, picture) = empty_slot(&cat.special, "none.eq", tables);
        ItemSlot { name, picture, ..ItemSlot::default() }
    };
    let Some((file, count)) = m.equipment.get(1 + n).filter(|(f, _)| !is_none(f)) else { return empty() };
    let Some(e) = Catalogue::find(&cat.special, file) else { return empty() };
    // A magazine pouch shows its magazines by the rounds of its own gun's, as a gun's slot does
    let gun = ["ex_primmags.eq", "ex_secmags.eq"].iter().position(|p| p.eq_ignore_ascii_case(file)).and_then(|n| m.weapons.get(n)).filter(|w| !is_none(w));
    let label = match gun.and_then(|w| cat.rounds(w)) {
        Some(rounds) => format!("{count}x{rounds}"),
        None => count.to_string(),
    };
    ItemSlot { name: tables.text(&e.token), picture: Some(e.picture.clone()), count: label, number: *count }
}

impl Slots {
    /// A slot's name in capitals and its picture: primary, secondary, the two items, uniform
    pub fn face(&self, slot: usize) -> (String, Option<String>) {
        let (name, picture) = match slot {
            0 | 1 => {
                let w = if slot == 0 { &self.primary } else { &self.secondary };
                (&w.name, &w.picture)
            }
            2 | 3 => (&self.items[slot - 2].name, &self.items[slot - 2].picture),
            _ => (&self.uniform.name, &self.uniform.picture),
        };
        (name.to_ascii_uppercase(), picture.clone())
    }
}

/// The slots of one operative
pub fn slots(m: &Member, cat: &Catalogue, tables: &Tables) -> Slots {
    Slots {
        primary: weapon_slot(cat, tables, m, 0),
        secondary: weapon_slot(cat, tables, m, 1),
        items: [item_slot(cat, tables, m, 0), item_slot(cat, tables, m, 1)],
        uniform: uniform_of(cat, m).map(|u| ItemSlot { name: tables.text(&u.token), picture: Some(u.picture.clone()), ..ItemSlot::default() }).unwrap_or_default(),
    }
}

// ---------------------------------------------------------------------------- choosing

/// A slot of the kit page that opens a list to choose from
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Primary,
    PrimaryAmmo,
    Secondary,
    SecondaryAmmo,
    Item1,
    Item2,
    Uniform,
}

impl Slot {
    pub const ALL: [Slot; 7] = [Slot::Primary, Slot::PrimaryAmmo, Slot::Secondary, Slot::SecondaryAmmo, Slot::Item1, Slot::Item2, Slot::Uniform];

    /// The string table key of the list's title
    pub fn title_key(self) -> &'static str {
        match self {
            Slot::Primary => "PMKW_PRIMARY_WEAPONS_TITLE",
            Slot::PrimaryAmmo => "PMKW_PRIMARY_WEAPONS_AMMO_TITLE",
            Slot::Secondary => "PMKW_SECONDARY_WEAPONS_TITLE",
            Slot::SecondaryAmmo => "PMKW_SECONDARY_WEAPONS_AMMO_TITLE",
            Slot::Item1 => "PMKW_PRIMARY_ITEMS_TITLE",
            Slot::Item2 => "PMKW_SECONDARY_ITEMS_TITLE",
            Slot::Uniform => "PMKW_UNIFORMS_ITEMS_TITLE",
        }
    }

    /// The uniform's list is the right column's, every other list the middle's
    pub fn is_uniform(self) -> bool {
        self == Slot::Uniform
    }

    /// The weapon of a weapon or an ammunition slot: 0 primary, 1 secondary
    fn weapon(self) -> Option<usize> {
        match self {
            Slot::Primary | Slot::PrimaryAmmo => Some(0),
            Slot::Secondary | Slot::SecondaryAmmo => Some(1),
            _ => None,
        }
    }

    /// The rectangles a click opens the slot from (x, y, w, h): its name and its picture
    pub fn hit_rects(self) -> &'static [[f32; 4]] {
        match self {
            Slot::Primary => &[[388.0, 44.0, 170.0, 20.0], [376.0, 85.0, 241.0, 77.0]],
            Slot::PrimaryAmmo => &[[389.0, 66.0, 107.0, 17.0], [561.0, 66.0, 43.0, 17.0]],
            Slot::Secondary => &[[388.0, 173.0, 170.0, 17.0], [376.0, 192.0, 119.0, 73.0]],
            Slot::SecondaryAmmo => &[[498.0, 212.0, 105.0, 16.0], [561.0, 192.0, 43.0, 17.0]],
            Slot::Item1 => &[[389.0, 296.0, 105.0, 15.0], [376.0, 314.0, 119.0, 73.0]],
            Slot::Item2 => &[[498.0, 296.0, 105.0, 15.0], [498.0, 314.0, 119.0, 73.0]],
            Slot::Uniform => &[[196.0, 44.0, 117.0, 20.0], [184.0, 66.0, 187.0, 321.0]],
        }
    }

    /// Where the pad's or the arrow keys' focus sits on the slot
    pub fn spot(self) -> [f32; 4] {
        match self {
            Slot::Primary => [388.0, 44.0, 170.0, 20.0],
            Slot::PrimaryAmmo => [389.0, 66.0, 215.0, 17.0],
            Slot::Secondary => [376.0, 173.0, 185.0, 92.0],
            Slot::SecondaryAmmo => [498.0, 193.0, 105.0, 36.0],
            Slot::Item1 => [376.0, 276.0, 121.0, 112.0],
            Slot::Item2 => [498.0, 276.0, 119.0, 112.0],
            Slot::Uniform => [184.0, 44.0, 187.0, 342.0],
        }
    }

    /// The slot under a point, among the slots `shown`
    pub fn at(p: [f32; 2], shown: impl Fn(Slot) -> bool) -> Option<Slot> {
        Slot::ALL.into_iter().filter(|s| shown(*s)).find(|s| s.hit_rects().iter().any(|r| p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]))
    }
}

/// A line of an open list
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    /// What the list shows
    pub label: String,
    /// What assigning it stores: the weapon or equipment file, the ammunition's plain name
    pub file: String,
    /// The file of the description shown while it is lit
    pub desc: String,
}

/// An open list: what it offers and the line lit
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub slot: Slot,
    pub rows: Vec<Choice>,
    pub pick: usize,
    /// The description's first line shown
    pub desc_top: usize,
}

fn entry_rows(tables: &Tables, list: &[Item]) -> Vec<Choice> {
    list.iter().map(|e| Choice { label: tables.text(&e.token), file: e.file.clone(), desc: e.desc.clone() }).collect()
}

/// The list a slot opens for an operative, with the line of what he has now lit (the first when
/// it is not among them); none when there is nothing to choose from (a slot of ammunition with no
/// weapon in it)
pub fn open(slot: Slot, m: &Member, cat: &Catalogue, tables: &Tables) -> Option<Open> {
    let (rows, current) = match slot {
        Slot::Primary | Slot::Secondary => {
            let list = if slot == Slot::Primary { &cat.primary } else { &cat.secondary };
            (entry_rows(tables, list), m.weapons.get(slot.weapon()?).cloned().unwrap_or_default())
        }
        Slot::PrimaryAmmo | Slot::SecondaryAmmo => {
            let n = slot.weapon()?;
            let file = m.weapons.get(n).filter(|f| !is_none(f))?;
            let entry = if n == 0 { Catalogue::find(&cat.primary, file) } else { Catalogue::find(&cat.secondary, file) }?;
            // The weapon's own description stays under its ammunition
            let rows = entry.ammo.iter().filter_map(|f| cat.ammo_file(f)).map(|a| Choice {
                label: tables.strings.get(&format!("\"{}\"", a.name)).or_else(|| tables.strings.get(&a.name)).cloned().unwrap_or_else(|| a.name.clone()),
                file: a.name,
                desc: entry.desc.clone(),
            }).collect();
            (rows, m.ammo.get(n).cloned().unwrap_or_default())
        }
        Slot::Item1 | Slot::Item2 => (entry_rows(tables, &cat.special), m.equipment.get(1 + usize::from(slot == Slot::Item2)).map(|e| e.0.clone()).unwrap_or_default()),
        Slot::Uniform => (entry_rows(tables, &cat.uniforms), m.equipment.first().map(|e| e.0.clone()).unwrap_or_default()),
    };
    if rows.is_empty() {
        return None;
    }
    let pick = rows.iter().position(|r| r.file.eq_ignore_ascii_case(&current)).unwrap_or(0);
    Some(Open { slot, rows, pick, desc_top: 0 })
}

fn pad<T: Clone>(v: &mut Vec<T>, n: usize, with: T) {
    if v.len() < n {
        v.resize(n, with);
    }
}

/// The original's tidy-up after a choice: with no primary weapon the spare magazines for it
/// become no item and the magazines none, likewise for the secondary
pub fn tidy(m: &mut Member) {
    for (n, mags) in [(0, "ex_primmags.eq"), (1, "ex_secmags.eq")] {
        if m.weapons.get(n).is_some_and(|w| is_none(w)) {
            for e in m.equipment.iter_mut().skip(1).filter(|e| e.0.eq_ignore_ascii_case(mags)) {
                *e = ("none.eq".to_string(), 1);
            }
            if let Some(k) = m.magazines.get_mut(n) {
                *k = 0;
            }
        }
    }
}

/// Assign the line `row` of the list a slot opened to the operative: a weapon takes its number of
/// magazines and its first ammunition, an item its quantity, a uniform its armour file and the
/// models that go with it
pub fn assign(m: &mut Member, cat: &Catalogue, slot: Slot, row: usize, rows: &[Choice]) {
    let Some(choice) = rows.get(row) else { return };
    match slot {
        Slot::Primary | Slot::Secondary => {
            let n = slot.weapon().unwrap_or(0);
            let list = if n == 0 { &cat.primary } else { &cat.secondary };
            let Some(entry) = Catalogue::find(list, &choice.file) else { return };
            pad(&mut m.weapons, n + 1, "none.wpn".to_string());
            pad(&mut m.magazines, n + 1, 0);
            pad(&mut m.ammo, n + 1, String::new());
            m.weapons[n] = entry.file.clone();
            m.magazines[n] = entry.count;
            m.ammo[n] = entry.ammo.iter().find_map(|f| cat.ammo_file(f)).map(|a| a.name).unwrap_or_default();
        }
        Slot::PrimaryAmmo | Slot::SecondaryAmmo => {
            let n = slot.weapon().unwrap_or(0);
            pad(&mut m.ammo, n + 1, String::new());
            m.ammo[n] = choice.file.clone();
        }
        Slot::Item1 | Slot::Item2 => {
            let k = 1 + usize::from(slot == Slot::Item2);
            let Some(entry) = Catalogue::find(&cat.special, &choice.file) else { return };
            pad(&mut m.equipment, k + 1, ("none.eq".to_string(), 1));
            m.equipment[k] = (entry.file.clone(), entry.count);
        }
        Slot::Uniform => {
            let Some(at) = cat.uniforms.iter().position(|u| u.file.eq_ignore_ascii_case(&choice.file)) else { return };
            pad(&mut m.equipment, 1, ("none.eq".to_string(), 1));
            m.equipment[0] = (cat.uniforms[at].file.clone(), 1);
            // The models list is read in step with the uniforms: the same place
            if let Some((folder, lods)) = cat.models.get(at).filter(|(_, lods)| !lods.is_empty()) {
                m.uniform = folder.clone();
                m.models = lods.clone();
            }
        }
    }
    tidy(m);
}

// ---------------------------------------------------------------------------- assign to all

/// A part of a kit the page's buttons give to every operative: one for each slot's own button, all
/// of them for the whole-kit button at the foot of the page
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Primary,
    Secondary,
    Item1,
    Item2,
    Uniform,
    All,
}

impl Part {
    /// The five slot parts, in the order of their buttons (ids 0x1e to 0x22)
    pub const SLOTS: [Part; 5] = [Part::Primary, Part::Secondary, Part::Item1, Part::Item2, Part::Uniform];

    /// The slot whose button gives this part; none for the whole kit
    pub fn slot(self) -> Option<Slot> {
        match self {
            Part::Primary => Some(Slot::Primary),
            Part::Secondary => Some(Slot::Secondary),
            Part::Item1 => Some(Slot::Item1),
            Part::Item2 => Some(Slot::Item2),
            Part::Uniform => Some(Slot::Uniform),
            Part::All => None,
        }
    }

    /// Where the slot's button sits (its top left)
    pub fn button_at(self) -> Option<[f32; 2]> {
        Some(match self {
            Part::Primary => [561.0, 42.0],
            Part::Secondary => [561.0, 173.0],
            Part::Item1 => [389.0, 276.0],
            Part::Item2 => [561.0, 276.0],
            Part::Uniform => [315.0, 42.0],
            Part::All => return None,
        })
    }

    /// The string table key of the line the status bar shows over the button
    pub fn help_key(self) -> &'static str {
        match self {
            Part::Primary => "SGW_WEAPON_1_SELECT",
            Part::Secondary => "SGW_WEAPON_2_SELECT",
            Part::Item1 => "SGW_ITEM_1_SELECT",
            Part::Item2 => "SGW_ITEM_2_SELECT",
            Part::Uniform => "SGW_UNIFORM_SELECT",
            Part::All => "PMKW_PDA_1",
        }
    }
}

/// Give one part of `from`'s kit to `to`: weapons their magazines and ammunition, an item its
/// quantity, the uniform its armour file and the models that go with it
pub fn copy_part(to: &mut Member, from: &Member, part: Part) {
    fn copy<T: Clone>(to: &mut Vec<T>, from: &[T], at: usize, fill: T) {
        pad(to, at + 1, fill);
        if let Some(v) = from.get(at) {
            to[at] = v.clone();
        }
    }
    match part {
        Part::Primary | Part::Secondary => {
            let n = usize::from(part == Part::Secondary);
            copy(&mut to.weapons, &from.weapons, n, "none.wpn".to_string());
            copy(&mut to.magazines, &from.magazines, n, 0);
            copy(&mut to.ammo, &from.ammo, n, String::new());
        }
        Part::Item1 | Part::Item2 => {
            let k = 1 + usize::from(part == Part::Item2);
            copy(&mut to.equipment, &from.equipment, k, ("none.eq".to_string(), 1));
        }
        Part::Uniform => {
            copy(&mut to.equipment, &from.equipment, 0, ("none.eq".to_string(), 1));
            to.uniform = from.uniform.clone();
            to.models = from.models.clone();
        }
        Part::All => Part::SLOTS.into_iter().for_each(|p| copy_part(to, from, p)),
    }
}

/// How many operatives the mission roster holds
pub const ROSTER_MOST: usize = 8;

/// Give one part of the kit of operative `from` to every operative of the mission roster (the
/// whole roster, not one team)
pub fn assign_to_all(members: &mut [Member], from: usize, part: Part) {
    let Some(src) = members.get(from).cloned() else { return };
    for m in members.iter_mut().take(ROSTER_MOST) {
        copy_part(m, &src, part);
        tidy(m);
    }
}

// ---------------------------------------------------------------------------- user kits

/// The user kits: ten slots, each a file `userkit<n>.txt`
pub const USER_KITS: usize = 10;

pub fn user_kit_file(n: usize) -> String {
    format!("userkit{n}.txt")
}

/// The words the original says when a user kit's file cannot be opened, for saving or loading
pub const USER_KIT_ERROR: &str = "PMKITWIDGET: Could not open file";

/// The seven lines of a user kit: the uniform's armour file, the primary weapon, its ammunition,
/// the secondary weapon, its ammunition, the two items, each in double quotes. Magazines,
/// quantities and models are not kept: loading works them out again from the lists.
pub fn user_kit_text(m: &Member) -> String {
    let weapon = |n: usize| m.weapons.get(n).cloned().unwrap_or_else(|| "none.wpn".to_string());
    let ammo = |n: usize| m.ammo.get(n).cloned().unwrap_or_default();
    let eq = |k: usize| m.equipment.get(k).map_or_else(|| "none.eq".to_string(), |e| e.0.clone());
    [eq(0), weapon(0), ammo(0), weapon(1), ammo(1), eq(1), eq(2)].iter().map(|v| format!("\"{v}\"\n")).collect()
}

/// Put a user kit's seven values into an operative's kit; false when the file has fewer
pub fn apply_user_kit(m: &mut Member, text: &str, cat: &Catalogue) -> bool {
    let w = words(text);
    let [uniform, primary, primary_ammo, secondary, secondary_ammo, item1, item2] = match w.get(..7) {
        Some([a, b, c, d, e, f, g]) => [a, b, c, d, e, f, g].map(String::as_str),
        _ => return false,
    };
    let one = |file: &str| [Choice { file: file.to_string(), ..Choice::default() }];
    // A weapon first (it brings its magazines and a first ammunition), then the ammunition the file names
    for (slot, file) in [(Slot::Primary, primary), (Slot::Secondary, secondary), (Slot::Item1, item1), (Slot::Item2, item2), (Slot::Uniform, uniform)] {
        // No weapon or item is the empty one, whether or not the lists name it
        match slot {
            Slot::Primary | Slot::Secondary if is_none(file) => {
                let n = usize::from(slot == Slot::Secondary);
                pad(&mut m.weapons, n + 1, "none.wpn".to_string());
                pad(&mut m.magazines, n + 1, 0);
                pad(&mut m.ammo, n + 1, String::new());
                (m.weapons[n], m.magazines[n], m.ammo[n]) = ("none.wpn".to_string(), 0, String::new());
            }
            Slot::Item1 | Slot::Item2 if is_none(file) => {
                let k = 1 + usize::from(slot == Slot::Item2);
                pad(&mut m.equipment, k + 1, ("none.eq".to_string(), 1));
                m.equipment[k] = ("none.eq".to_string(), 1);
            }
            _ => assign(m, cat, slot, 0, &one(file)),
        }
    }
    tidy(m);
    for (slot, ammo) in [(Slot::PrimaryAmmo, primary_ammo), (Slot::SecondaryAmmo, secondary_ammo)] {
        if !ammo.is_empty() {
            assign(m, cat, slot, 0, &one(ammo));
        }
    }
    true
}

/// Read a kit file over a new member (the plan's member block: the type, the kit's name, two
/// lines, the weapons with their magazines, the uniform's folder with its models, the items with
/// their quantities). A weapon's label with a plus brings an ammunition name; a plain label keeps
/// the weapon's default one. Items are padded to three with none. False when the file has no
/// weapon lines.
pub fn apply_kit_file(m: &mut Member, text: &str, cat: &Catalogue) -> bool {
    let w = words(text);
    let Some(first) = w.iter().position(|t| t.starts_with("Primary")) else { return false };
    if first < 4 {
        return false;
    }
    m.kind = w[0].clone();
    m.kit = w[1].clone();
    m.head_lines = w[2..first].to_vec();
    let mut at = first;
    let (mut weapons, mut magazines, mut ammo) = (Vec::new(), Vec::new(), Vec::new());
    for n in 0..2 {
        let Some(label) = w.get(at).filter(|l| l.starts_with(["Primary", "Secondary"][n])) else { break };
        let plus = label.ends_with('+');
        let file = w.get(at + 1).cloned().unwrap_or_else(|| "none.wpn".to_string());
        let count = w.get(at + 2).and_then(|c| c.parse().ok()).unwrap_or(0);
        at += 3;
        let list = if n == 0 { &cat.primary } else { &cat.secondary };
        let default = Catalogue::find(list, &file).and_then(|e| e.ammo.iter().find_map(|f| cat.ammo_file(f))).map(|a| a.name).unwrap_or_default();
        ammo.push(if plus { w.get(at).cloned().unwrap_or(default) } else { default });
        at += usize::from(plus);
        weapons.push(file);
        magazines.push(count);
    }
    pad(&mut weapons, 2, "none.wpn".to_string());
    pad(&mut magazines, 2, 0);
    pad(&mut ammo, 2, String::new());
    (m.weapons, m.magazines, m.ammo) = (weapons, magazines, ammo);
    m.uniform = w.get(at).cloned().unwrap_or_default();
    let models: usize = w.get(at + 1).and_then(|n| n.parse().ok()).unwrap_or(0);
    m.models = w.iter().skip(at + 2).take(models).cloned().collect();
    let gear = at + 2 + models;
    let items: usize = w.get(gear).and_then(|n| n.parse().ok()).unwrap_or(0);
    m.equipment = (0..items).filter_map(|k| Some((w.get(gear + 1 + 2 * k)?.clone(), w.get(gear + 2 + 2 * k)?.parse().ok()?))).collect();
    pad(&mut m.equipment, 3, ("none.eq".to_string(), 1));
    true
}

pub fn save_user_kit(root: &std::path::Path, n: usize, m: &Member) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    std::fs::write(root.join(user_kit_file(n)), user_kit_text(m))
}

/// Load slot `n` into an operative: the original's error words when the file is not there or short
pub fn load_user_kit(root: &std::path::Path, n: usize, m: &mut Member, cat: &Catalogue) -> Result<(), &'static str> {
    let text = std::fs::read(root.join(user_kit_file(n))).map_err(|_| USER_KIT_ERROR)?;
    if apply_user_kit(m, &String::from_utf8_lossy(&text), cat) { Ok(()) } else { Err(USER_KIT_ERROR) }
}

/// Which slots have a kit saved
pub fn saved_user_kits(root: &std::path::Path) -> [bool; USER_KITS] {
    std::array::from_fn(|n| root.join(user_kit_file(n)).is_file())
}

/// The window of the user kits' ten slots, for saving or loading, with the slot the focus is on
/// (the ten, then CANCEL as 10)
#[derive(Clone, Debug, PartialEq)]
pub struct UserKitWindow {
    pub places: KitPlaces,
    pub save: bool,
    pub at: usize,
    /// The slots that can be picked: all to save, the ones with a kit to load
    pub avail: [bool; USER_KITS],
}

/// Where the window's parts go and how its words look, on the screen: from the menus' `kit_window`,
/// whose places are from the window's corner; `UserKitWindow`'s numbers where the menus list none
#[derive(Clone, Debug, PartialEq)]
pub struct KitPlaces {
    title: [f32; 4],
    title_look: (String, String),
    /// The ten slots, then CANCEL
    buttons: [[f32; 4]; USER_KITS + 1],
    font: String,
    /// The buttons' words: at rest, pointed at, held
    colours: [String; 3],
}

impl KitPlaces {
    fn of(menus: &super::layout::Menus, assets: &super::assets::Assets) -> KitPlaces {
        let mut buttons = [[0.0; 4]; USER_KITS + 1];
        for (n, r) in buttons.iter_mut().enumerate() {
            *r = match n {
                USER_KITS => [UserKitWindow::CANCEL_AT[0], UserKitWindow::CANCEL_AT[1], UserKitWindow::CANCEL_SIZE[0], UserKitWindow::CANCEL_SIZE[1]],
                _ => [UserKitWindow::SLOT_X[n % 5], UserKitWindow::SLOT_Y[n / 5], UserKitWindow::SLOT_SIZE, UserKitWindow::SLOT_SIZE],
            };
        }
        let [ox, oy] = UserKitWindow::origin();
        let mut p = KitPlaces {
            title: [ox, UserKitWindow::TITLE_Y, UserKitWindow::SIZE[0], assets.text_height("IMPACT14_A")],
            title_look: ("IMPACT14_A".into(), "RSC_PMC_TEXT_ROSTER_TITLE".into()),
            buttons,
            font: "IMPACT14_A".into(),
            colours: ["RSC_UKD_AVAILABLE"; 3].map(String::from),
        };
        let Some(screen) = menus.screen("kit_window") else { return p };
        for w in &screen.widgets {
            let (x, y) = (ox + w.x as f32, oy + w.y as f32);
            match w.kind {
                super::layout::Kind::Label => {
                    p.title = [x, y, w.w as f32, w.h as f32];
                    p.title_look = (w.font.clone().unwrap_or_default(), w.colour.clone().unwrap_or_default());
                }
                super::layout::Kind::TextButton if (0..=USER_KITS as i64).contains(&w.id) => {
                    let n = w.id as usize;
                    let size = w.bitmap.as_deref().and_then(|b| assets.bitmap_size(b)).map_or([p.buttons[n][2], p.buttons[n][3]], |(bw, bh)| [bw as f32, bh as f32 / w.frames.max(1) as f32]);
                    p.buttons[n] = [x, y, size[0], size[1]];
                    p.font = w.font.clone().unwrap_or_default();
                    p.colours = [&w.colour_normal, &w.colour_highlighted, &w.colour_pressed].map(|c| c.clone().unwrap_or_default());
                }
                _ => {}
            }
        }
        p
    }
}

impl UserKitWindow {
    pub const CANCEL: usize = USER_KITS;
    /// The art's size (the grid is 640 by 480): the window is centred
    pub const SIZE: [f32; 2] = [241.0, 164.0];
    pub const TITLE_Y: f32 = 163.0;
    /// The slot buttons' left edges and top edges, five by two
    pub const SLOT_X: [f32; 5] = [217.0, 260.0, 303.0, 346.0, 389.0];
    pub const SLOT_Y: [f32; 2] = [195.0, 231.0];
    pub const SLOT_SIZE: f32 = 34.0;
    /// The cancel button
    pub const CANCEL_AT: [f32; 2] = [288.0, 297.0];
    pub const CANCEL_SIZE: [f32; 2] = [63.0, 17.0];
    /// The box round the ten slots
    pub const BOX: [f32; 4] = [200.0, 192.0, 239.0, 76.0];

    pub fn origin() -> [f32; 2] {
        [((640.0 - Self::SIZE[0]) / 2.0).floor(), ((480.0 - Self::SIZE[1]) / 2.0).floor()]
    }

    /// The rectangle of slot or cancel `n`
    pub fn rect(&self, n: usize) -> [f32; 4] {
        self.places.buttons[n]
    }

    /// What can be picked: the slots available, and CANCEL
    pub fn pickable(&self, n: usize) -> bool {
        n == Self::CANCEL || self.avail.get(n).copied().unwrap_or(false)
    }

    /// The pickable slot or CANCEL under a point
    pub fn at_point(&self, p: [f32; 2]) -> Option<usize> {
        (0..=Self::CANCEL).filter(|n| self.pickable(*n)).find(|n| {
            let r = self.rect(*n);
            p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]
        })
    }
}

// ---------------------------------------------------------------------------- layout

/// A roster row is this far from the one above it, the first at this top
pub const ROW_PITCH: f32 = 40.0;
pub const ROW_TOP: f32 = 67.0;
pub const ROW_LEFT: f32 = 25.0;
/// The row's art is this wide and high
pub const ROW_SIZE: [f32; 2] = [154.0, 35.0];

/// The colour of line `line` (from 1) of a roster row, the picked row's lit
fn roster_text(line: usize, picked: bool) -> String {
    format!("RSC_ACTORSW_TEXT_{line}{}", if picked { "_HIGHLIGHTED" } else { "" })
}

/// The roster row's rectangle (x, y, w, h)
pub fn row_rect(n: usize) -> [f32; 4] {
    [ROW_LEFT, ROW_TOP + ROW_PITCH * n as f32, ROW_SIZE[0], ROW_SIZE[1]]
}

/// The roster row of a roster that holds `cap`: `row_rect` up to the eight, else every row shrunk
/// alike into the eight's height (an addition, with the `team_size` setting)
pub fn row_rect_of(n: usize, cap: usize) -> [f32; 4] {
    let s = super::roster_page::fit_scale(super::roster_page::MOST_ON_ROSTER, cap, ROW_PITCH, ROW_SIZE[1]);
    [ROW_LEFT, ROW_TOP + ROW_PITCH * s * n as f32, ROW_SIZE[0], ROW_SIZE[1] * s]
}

/// The row of the roster under a point
pub fn row_at(p: [f32; 2], rows: usize) -> Option<usize> {
    row_at_of(p, rows, super::roster_page::MOST_ON_ROSTER)
}

/// `row_at` for a roster that holds `cap`
pub fn row_at_of(p: [f32; 2], rows: usize, cap: usize) -> Option<usize> {
    (0..rows.min(cap)).find(|n| {
        let r = row_rect_of(*n, cap);
        p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]
    })
}

/// The colour keys the page's text and outlines take
const NAME: &str = "RSC_PMK_WEAPON_NAME_TEXT";
const AMMO: &str = "RSC_PMK_AMMO_NAME_TEXT";
const ROUNDS: &str = "RSC_PMK_ROUNDS_TEXT";
const OUTLINE: &str = "RSC_PMK_RECT_BUTTON";
const OUTLINE_LIT: &str = "RSC_PMK_RECT_BUTTON_HIGHLIGHTED";
const OUTLINE_HELD: &str = "RSC_PMK_RECT_BUTTON_PRESSED";

/// The lists a choice is made from, their accept and cancel buttons and their panes are not
/// drawn until a slot is opened to choose from: their widgets are held back until then. The
/// middle column's (ids 11 to 14, `weapons_select_bg`) open for every slot but the uniform, the
/// right column's (15 to 18, `uniform_select_bg`) for the uniform.
pub fn held_back(w: &super::Widget, open: Option<Slot>) -> bool {
    use super::Kind;
    // Which column the widget belongs to: false the middle, true the right
    let right = match w.kind {
        Kind::List if matches!(w.id, 11 | 12 | 15 | 16) => Some(w.id >= 15),
        Kind::Button if matches!(w.id, 13 | 14 | 17 | 18) => Some(w.id >= 15),
        Kind::Bitmap => match w.bitmap.as_deref() {
            Some("weapons_select_bg") => Some(false),
            Some("uniform_select_bg") => Some(true),
            _ => None,
        },
        _ => None,
    };
    right.is_some_and(|r| open.is_none_or(|s| s.is_uniform() != r))
}

/// What the pad's or the keys' focus is on, besides the widgets
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Row(usize),
    Slot(Slot),
    /// A slot's button that gives it to everyone
    Assign(Part),
}

impl super::Shell {
    /// The kit files' lists, read when first wanted
    pub(super) fn kit_catalogue(&self) -> &Catalogue {
        self.kit_cat.get_or_init(|| Catalogue::load(&self.assets.dp))
    }

    /// The operative selected, kept within the roster
    pub fn kit_pick(&self) -> usize {
        self.kit_selected.min(self.planner.as_ref().map_or(0, |p| p.plan.members.len().min(8)).saturating_sub(1))
    }

    /// The kit page is the one in front, with nothing over it
    pub(super) fn kit_active(&self) -> bool {
        self.screen == "planning_kit" && self.options.is_none() && self.prompt.is_none() && self.choice.is_none() && self.message.is_none() && self.kit_window.is_none()
    }

    /// The slot button under a point, among those on show
    pub(super) fn kit_assign_hit(&self, at: [f32; 2]) -> Option<Part> {
        self.kit_assign_shown().find(|p| self.kit_assign_rect(*p).is_some_and(|r| super::contains(r, at)))
    }

    /// Whether a slot is on show: with a list open in the middle the uniform is not, with the
    /// uniforms' list open in the right column the other slots are not
    pub fn kit_slot_shown(&self, s: Slot) -> bool {
        match &self.kit_open {
            None => true,
            Some(o) => o.slot.is_uniform() == s.is_uniform(),
        }
    }

    /// The place in the page's widgets of the middle's list (or the uniforms', right)
    fn kit_list_widget(&self, right: bool) -> Option<usize> {
        let id = if right { 15 } else { 11 };
        self.widgets().iter().position(|w| w.kind == super::Kind::List && w.id == id)
    }

    /// The description pane of the open list
    fn kit_desc_widget(&self) -> Option<&super::Widget> {
        let id = if self.kit_open.as_ref()?.slot.is_uniform() { 16 } else { 12 };
        self.widgets().iter().find(|w| w.kind == super::Kind::List && w.id == id)
    }

    /// Open the list of a slot for the selected operative: false when there is nothing to choose
    pub(super) fn kit_open_slot(&mut self, slot: Slot) -> bool {
        let pick = self.kit_pick();
        let cat = self.kit_cat.get_or_init(|| Catalogue::load(&self.assets.dp));
        let Some(open) = self.planner.as_ref().and_then(|p| p.plan.members.get(pick)).and_then(|m| open(slot, m, cat, &self.tables)) else { return false };
        self.kit_open = Some(open);
        // Shown from its first line, the lit one scrolled into view
        for right in [false, true] {
            if let Some(i) = self.kit_list_widget(right) {
                self.scroll.insert((self.screen.clone(), i), 0);
            }
        }
        self.keep_selection_visible();
        self.kit_focus = None;
        self.focus = self.kit_list_widget(slot.is_uniform());
        true
    }

    /// Close the open list, the choice not taken; the focus goes back to its slot
    pub(super) fn kit_close(&mut self) {
        if let Some(o) = self.kit_open.take() {
            self.kit_focus = Some(Target::Slot(o.slot));
            self.focus = None;
        }
    }

    /// The lit line goes to the selected operative in the plan at once, as the original does when
    /// a line is picked: no check or X needed
    pub(super) fn kit_take_pick(&mut self) {
        let pick = self.kit_pick();
        let Some(o) = self.kit_open.clone() else { return };
        let cat = self.kit_cat.get_or_init(|| Catalogue::load(&self.assets.dp));
        if let Some(m) = self.planner.as_mut().and_then(|p| p.plan.members.get_mut(pick)) {
            assign(m, cat, o.slot, o.pick, &o.rows);
        }
    }

    /// The check: the lit line goes to the selected operative in the plan, and the list closes
    pub(super) fn kit_accept(&mut self) {
        self.kit_take_pick();
        self.kit_close();
    }

    /// The accept and cancel buttons (13 and 14 in the middle column, 17 and 18 in the right)
    pub(super) fn kit_action(&mut self, id: i64) {
        match id {
            // The foot of the page: the whole kit to everyone, and the user kits' load and save
            2 => self.kit_assign_all(Part::All),
            3 => self.kit_open_window(false),
            4 => self.kit_open_window(true),
            13 | 17 => self.kit_accept(),
            14 | 18 => self.kit_close(),
            _ => {}
        }
    }

    /// A slot's button, or the page's first button: the selected operative's part of the kit goes
    /// to every operative of the roster, in the plan
    pub(super) fn kit_assign_all(&mut self, part: Part) {
        let pick = self.kit_pick();
        if let Some(p) = self.planner.as_mut() {
            assign_to_all(&mut p.plan.members, pick, part);
        }
        // An open list is made again from what the operative has now
        if let Some(slot) = self.kit_open.as_ref().map(|o| o.slot) {
            if !self.kit_open_slot(slot) {
                self.kit_close();
            }
        }
    }

    /// The rectangle of a slot's assign button (x, y, w, h), its frame a quarter of the strip
    pub(super) fn kit_assign_rect(&self, part: Part) -> Option<[f32; 4]> {
        let [x, y] = part.button_at()?;
        let (w, h) = self.assets.bitmap_size("pmw_kit_assign_btn").map_or((43, 17), |(w, h)| (w, h / 4));
        Some([x, y, w as f32, h as f32])
    }

    /// The slot parts whose buttons are on show now
    fn kit_assign_shown(&self) -> impl Iterator<Item = Part> + '_ {
        Part::SLOTS.into_iter().filter(|p| p.slot().is_some_and(|s| self.kit_slot_shown(s)))
    }

    /// Where the user kits are kept: our user data folder
    fn kit_user_root(&self) -> Option<std::path::PathBuf> {
        self.plan_root.clone().or_else(crate::testrun::data_dir)
    }

    /// Open the window of the user kits' slots, to save (every slot) or load (the saved ones)
    pub(super) fn kit_open_window(&mut self, save: bool) {
        let avail = if save { [true; USER_KITS] } else { self.kit_user_root().map_or([false; USER_KITS], |r| saved_user_kits(&r)) };
        let at = avail.iter().position(|a| *a).unwrap_or(UserKitWindow::CANCEL);
        self.kit_window = Some(UserKitWindow { places: KitPlaces::of(&self.menus, &self.assets), save, at, avail });
        self.kit_focus = None;
        self.focus = None;
    }

    /// The window's slot or CANCEL picked: save the selected operative's kit there, load it into
    /// him, or close with nothing done
    fn kit_window_pick(&mut self, n: usize) {
        let Some(w) = self.kit_window.clone() else { return };
        if !w.pickable(n) {
            return;
        }
        self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
        self.kit_window = None;
        if n == UserKitWindow::CANCEL {
            return;
        }
        let pick = self.kit_pick();
        let Some(root) = self.kit_user_root() else { return self.message = Some(USER_KIT_ERROR.to_string()) };
        let cat = self.kit_cat.get_or_init(|| Catalogue::load(&self.assets.dp));
        let Some(m) = self.planner.as_mut().and_then(|p| p.plan.members.get_mut(pick)) else { return };
        let done = if w.save { save_user_kit(&root, n, m).map_err(|_| USER_KIT_ERROR) } else { load_user_kit(&root, n, m, cat) };
        match done {
            // The lists, and an open one, show what he has now
            Ok(()) => self.kit_select(pick),
            Err(e) => self.message = Some(e.to_string()),
        }
    }

    /// The arrows and the stick in the window: to the nearest slot that can be picked, or CANCEL
    pub(super) fn kit_window_nav(&mut self, dir: super::Dir) {
        let Some(w) = self.kit_window.as_mut() else { return };
        let spots: Vec<usize> = (0..=UserKitWindow::CANCEL).filter(|n| w.pickable(*n)).collect();
        let list: Vec<super::Spot> = spots.iter().map(|n| w.rect(*n)).map(|r| super::Spot { x: r[0], y: r[1], w: r[2], h: r[3] }).collect();
        let Some(here) = spots.iter().position(|n| *n == w.at) else {
            w.at = UserKitWindow::CANCEL;
            return;
        };
        if let Some(to) = super::nav::step(&list, here, dir) {
            w.at = spots[to];
        }
    }

    /// Confirm in the window: the slot the focus is on
    pub(super) fn kit_window_confirm(&mut self) {
        if let Some(at) = self.kit_window.as_ref().map(|w| w.at) {
            self.kit_window_pick(at);
        }
    }

    /// Back in the window closes it, nothing done
    pub(super) fn kit_window_back(&mut self) {
        self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
        self.kit_window = None;
    }

    /// The pointer over the window lights the slot under it; true when the window has the pointer
    pub(super) fn kit_window_hover(&mut self) -> bool {
        let p = self.pointer;
        if let Some(w) = self.kit_window.as_mut() {
            if let Some(n) = w.at_point(p) {
                w.at = n;
            }
            return true;
        }
        false
    }

    /// A click in the window (its release) picks the slot under it; a click elsewhere does nothing
    pub(super) fn kit_window_press(&mut self) {
        let p = self.pointer;
        if let Some(n) = self.kit_window.as_ref().and_then(|w| w.at_point(p)) {
            self.kit_window_pick(n);
        }
    }

    /// Select the operative in a row; an open list is made again for him
    pub(super) fn kit_select(&mut self, n: usize) {
        self.kit_selected = n;
        if let Some(slot) = self.kit_open.as_ref().map(|o| o.slot) {
            if !self.kit_open_slot(slot) {
                self.kit_close();
            }
        }
    }

    /// A click on the page: on a slot opens its list, on a roster row selects the operative.
    /// True when it was on one of them
    pub(super) fn kit_click(&mut self) -> bool {
        let rows = self.planner.as_ref().map_or(0, |p| p.plan.members.len());
        if rows == 0 {
            return false;
        }
        if let Some(part) = self.kit_assign_hit(self.pointer) {
            self.kit_focus = Some(Target::Assign(part));
            self.focus = None;
            self.effects.push(super::Effect::Sound("I_Action.wav".to_string()));
            self.kit_assign_all(part);
            return true;
        }
        if let Some(slot) = Slot::at(self.pointer, |s| self.kit_slot_shown(s)) {
            // The outline button under the pointer shows held down till the release
            self.kit_held = slot.hit_rects().iter().copied().find(|r| super::contains(*r, self.pointer));
            if self.kit_open.as_ref().is_none_or(|o| o.slot != slot) && self.kit_open_slot(slot) {
                self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
            }
            return true;
        }
        let Some(n) = row_at_of(self.pointer, rows, self.kit_room()) else { return false };
        self.kit_focus = None;
        self.kit_select(n);
        self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
        true
    }

    /// The arrows and the stick: a lit list moves its line up and down; otherwise the focus
    /// goes to the nearest of the roster's rows, the slots and the page's buttons that way
    pub(super) fn kit_nav(&mut self, dir: super::Dir) {
        use super::{Dir, Spot};
        if let Some(f) = self.focus {
            if matches!(dir, Dir::Up | Dir::Down) && self.widgets().get(f).is_some_and(|w| w.kind == super::Kind::List) && self.move_in_list(f, if dir == Dir::Up { -1 } else { 1 }) {
                return;
            }
        }
        let cap = self.kit_room();
        let rows = self.planner.as_ref().map_or(0, |p| p.plan.members.len().min(cap));
        let mut spots: Vec<(Option<usize>, Option<Target>, [f32; 4])> = self.focusable().into_iter().map(|(i, r)| (Some(i), None, r)).collect();
        spots.extend((0..rows).map(|n| (None, Some(Target::Row(n)), row_rect_of(n, cap))));
        spots.extend(Slot::ALL.into_iter().filter(|s| self.kit_slot_shown(*s)).map(|s| (None, Some(Target::Slot(s)), s.spot())));
        spots.extend(self.kit_assign_shown().filter_map(|p| Some((None, Some(Target::Assign(p)), self.kit_assign_rect(p)?))));
        let here = spots.iter().position(|(w, t, _)| (w.is_some() && *w == self.focus) || (t.is_some() && *t == self.kit_focus));
        let list: Vec<Spot> = spots.iter().map(|(_, _, r)| Spot { x: r[0], y: r[1], w: r[2], h: r[3] }).collect();
        let to = match here {
            Some(k) => super::nav::step(&list, k, dir),
            None => spots.iter().position(|(_, t, _)| *t == Some(Target::Row(self.kit_pick()))),
        };
        let Some((w, t, _)) = to.map(|k| spots[k].clone()) else { return };
        self.focus = w;
        self.kit_focus = t;
        if let Some(Target::Row(n)) = t {
            if n != self.kit_pick() {
                self.kit_select(n);
                // The list made again for him must not take the focus off the row
                self.focus = w;
                self.kit_focus = t;
            }
        }
    }

    /// Confirm on the page: a roster row goes on to the slots (or the open list), a slot opens
    /// its list, a lit list assigns its line. False for any other widget, which the shell's own
    /// confirm takes
    pub(super) fn kit_confirm(&mut self) -> bool {
        if let Some(f) = self.focus {
            if self.widgets().get(f).is_some_and(|w| w.kind == super::Kind::List) {
                self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
                self.kit_accept();
                return true;
            }
            return false;
        }
        match self.kit_focus {
            Some(Target::Row(_)) => {
                match self.kit_open.as_ref().map(|o| o.slot.is_uniform()) {
                    Some(right) => {
                        self.focus = self.kit_list_widget(right);
                        self.kit_focus = None;
                    }
                    None => self.kit_focus = Some(Target::Slot(Slot::Primary)),
                }
                true
            }
            Some(Target::Slot(s)) => {
                if self.kit_open_slot(s) {
                    self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
                }
                true
            }
            Some(Target::Assign(part)) => {
                self.effects.push(super::Effect::Sound("I_Action.wav".to_string()));
                self.kit_assign_all(part);
                true
            }
            None => false,
        }
    }

    /// Back on the page closes an open list with no change; false with none open
    pub(super) fn kit_back(&mut self) -> bool {
        if self.kit_open.is_none() {
            return false;
        }
        self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
        self.kit_close();
        true
    }

    /// The wheel over the description scrolls it: true when it did
    pub(super) fn kit_wheel(&mut self, by: f32) -> bool {
        let Some(r) = self.kit_desc_widget().map(|w| [w.x as f32, w.y as f32, w.w as f32, w.h as f32]) else { return false };
        if !super::contains(r, self.pointer) {
            return false;
        }
        self.kit_scroll_description(by)
    }

    /// The bumpers and Page Up and Down scroll the open list's description: true when a list is open
    pub(super) fn kit_scroll_description(&mut self, by: f32) -> bool {
        if self.kit_open.is_none() {
            return false;
        }
        let most = self.kit_description_lines().0.len().saturating_sub(self.kit_description_rows());
        if let Some(o) = self.kit_open.as_mut() {
            o.desc_top = if by > 0.0 { o.desc_top.saturating_sub(1) } else { (o.desc_top + 1).min(most) };
        }
        true
    }

    const DESC_FONT: &'static str = "OCRB10";

    /// The description's wrapped lines and the lines its pane shows
    pub(super) fn kit_description_rows_total(&self) -> (usize, usize) {
        (self.kit_description_lines().0.len(), self.kit_description_rows())
    }

    /// How many lines of description the pane shows
    fn kit_description_rows(&self) -> usize {
        let h = self.kit_desc_widget().and_then(|w| w.list_area.get(1).copied()).unwrap_or(109) as f32;
        ((h / self.assets.text_height(Self::DESC_FONT).max(1.0)).floor() as usize).max(1)
    }

    /// The description of the lit line, wrapped to the pane, and the colour it is in
    fn kit_description_lines(&self) -> (Vec<String>, String) {
        let (Some(o), Some(w)) = (self.kit_open.as_ref(), self.kit_desc_widget()) else { return (Vec::new(), String::new()) };
        let text = o.rows.get(o.pick).map(|r| self.kit_catalogue().description(&r.desc)).unwrap_or_default();
        let width = w.list_area.first().copied().unwrap_or(w.w as i64) as f32;
        (self.wrap(Self::DESC_FONT, &text, width), w.list_colours.first().cloned().unwrap_or_default())
    }

    /// A list's description pane: the text of the lit line, scrolled, with its scroll arrows
    pub(super) fn draw_kit_description(&self, out: &mut Vec<super::Draw>, i: usize, w: &super::Widget) {
        let (x, y) = (w.x as f32, w.y as f32);
        if let Some(bg) = &w.list_background {
            if self.assets.bitmap_size(bg).is_some_and(|(bw, bh)| bw > 1 || bh > 1) {
                self.bitmap(out, bg, 0, 1, x, y);
            }
        }
        let (lines, colour) = self.kit_description_lines();
        let (shown, h) = (self.kit_description_rows(), self.assets.text_height(Self::DESC_FONT));
        let top = self.kit_open.as_ref().map_or(0, |o| o.desc_top).min(lines.len().saturating_sub(shown));
        for (n, line) in lines.iter().skip(top).take(shown).enumerate() {
            self.text(out, Self::DESC_FONT, None, line, x, y + h * n as f32, self.tables.colour(Some(&colour)));
        }
        if let Some(bar) = self.list_bar(i, w) {
            self.draw_scrollbar(out, &bar);
        }
    }

    /// The text of a label the extractor kept no key for: the open list's title over its column
    pub(super) fn kit_title(&self, x: i32) -> String {
        match &self.kit_open {
            Some(o) if (x == 198 && !o.slot.is_uniform()) || (x == 399 && o.slot.is_uniform()) => self.tables.text(o.slot.title_key()),
            _ => String::new(),
        }
    }

    fn centred_in(&self, out: &mut Vec<super::Draw>, font: &str, text: &str, [x, y, w, h]: [f32; 4], colour: &str) {
        if text.is_empty() {
            return;
        }
        let tx = x + ((w - self.assets.text_width(font, None, text)) / 2.0).round();
        let ty = y + ((h - self.assets.text_height(font)) / 2.0).round();
        self.text(out, font, None, text, tx, ty, self.tables.colour(Some(colour)));
    }

    /// How many rows the page's roster is laid out for: the eight, at their full size, until more
    /// than that are on the mission
    pub(super) fn kit_room(&self) -> usize {
        let eight = super::roster_page::MOST_ON_ROSTER;
        if self.plan_members().len() <= eight { eight } else { self.plan_room() }
    }

    /// A picture in the middle of a box
    fn picture_in(&self, out: &mut Vec<super::Draw>, name: &Option<String>, [x, y, w, h]: [f32; 4]) {
        let Some(name) = name else { return };
        let (pw, ph) = self.assets.bitmap_size(name).unwrap_or((0, 0));
        if pw == 0 {
            return;
        }
        self.bitmap(out, name, 0, 1, x + ((w - pw as f32) / 2.0).floor(), y + ((h - ph as f32) / 2.0).floor());
    }

    fn outline(&self, out: &mut Vec<super::Draw>, rect: [f32; 4]) {
        out.push(super::Draw::Outline { rect, colour: self.tables.colour(Some(OUTLINE)) });
    }

    /// A picture's or an ammunition's outline button: the game's highlighted colour under the mouse's pointer, its
    /// pressed colour while held down there
    fn slot_box(&self, out: &mut Vec<super::Draw>, rect: [f32; 4]) {
        // (the pad and the keys leave the pointer where it was: it lights nothing then)
        let over = self.kit_window.is_none() && !self.steered && super::contains(rect, self.pointer);
        let key = match self.kit_held {
            Some(held) if held == rect => if over { OUTLINE_HELD } else { OUTLINE },
            _ if over => OUTLINE_LIT,
            _ => OUTLINE,
        };
        out.push(super::Draw::Outline { rect, colour: self.tables.colour(Some(key)) });
    }

    /// The roster and the selected operative's slots
    pub(super) fn draw_kit_page(&self, out: &mut Vec<super::Draw>) {
        let Some(planner) = self.planner.as_ref().filter(|p| !p.plan.members.is_empty()) else { return };
        let cat = self.kit_catalogue();
        let rows = roster(&planner.plan, cat, &self.tables);
        let pick = self.kit_pick();
        // A roster larger than the eight (the team_size setting) shares their height: each row's
        // art as much smaller, its name alone
        let cap = self.kit_room();
        let full = cap <= super::roster_page::MOST_ON_ROSTER;
        for (n, row) in rows.iter().enumerate().take(cap) {
            let [x, y, _, rh] = row_rect_of(n, cap);
            let lit = n == pick;
            let font = "OCRB10";
            let h = self.assets.text_height(font);
            let t = &self.tables;
            if !full {
                self.bitmap_scaled(out, "kit_roster_select2", u32::from(lit), 4, x, y, rh / ROW_SIZE[1]);
                self.text(out, font, None, &row.name, x + 46.0, (y + rh / 2.0 - h / 2.0).round(), t.colour(Some(&roster_text(1, lit))));
                continue;
            }
            self.bitmap(out, "kit_roster_select2", u32::from(lit), 4, x, y);
            if let Some(p) = &row.portrait {
                self.bitmap(out, p, if lit { 2 } else { 0 }, 3, x + 7.0, y + 2.0);
            }
            // Three lines, each in the middle of its own band
            for (n, (text, (top, bottom))) in [(&row.name, (0.0, 10.0)), (&row.primary, (12.0, 22.0)), (&row.uniform, (24.0, 34.0))].into_iter().enumerate() {
                self.text(out, font, None, text, x + 46.0, (y + (top + bottom) / 2.0 - h / 2.0).round(), t.colour(Some(&roster_text(n + 1, lit))));
            }
        }
        let Some(member) = planner.plan.members.get(pick) else { return };
        let s = slots(member, cat, &self.tables);
        let (font, small) = ("OCRB12", "OCRB10");
        // A slot's art is gold while one of its lists is open
        let gold = |of: &[Slot]| u32::from(self.kit_open.as_ref().is_some_and(|o| of.contains(&o.slot)));
        // The uniform in the middle: its name over its picture. While the uniforms' list is open
        // it is the lit uniform's; a list open in the middle covers it
        if self.kit_slot_shown(Slot::Uniform) {
            let lit = self.kit_open.as_ref().and_then(|o| o.rows.get(o.pick)).and_then(|r| Catalogue::find(&cat.uniforms, &r.file));
            let (name, picture) = match lit {
                Some(u) => (self.tables.text(&u.token), Some(u.picture.clone())),
                None => (s.uniform.name.clone(), s.uniform.picture.clone()),
            };
            self.bitmap(out, "pmw_kit_uniformtop", gold(&[Slot::Uniform]), 2, 184.0, 42.0);
            self.assign_button(out, Part::Uniform);
            self.centred_in(out, font, &name, [196.0, 44.0, 117.0, 20.0], NAME);
            self.picture_in(out, &picture, [185.0, 66.0, 185.0, 319.0]);
            self.slot_box(out, [184.0, 66.0, 187.0, 321.0]);
        }
        // The right column is the uniforms' list while that is open
        if !self.kit_slot_shown(Slot::Primary) {
            self.draw_kit_focus(out);
            return;
        }
        // The primary weapon. Each frame lies over its picture, which can be as large as the frame
        self.bitmap(out, "pmw_kit_primarytop", gold(&[Slot::Primary, Slot::PrimaryAmmo]), 2, 376.0, 42.0);
        self.assign_button(out, Part::Primary);
        self.centred_in(out, font, &s.primary.name, [388.0, 44.0, 170.0, 20.0], NAME);
        self.centred_in(out, small, &s.primary.ammo, [389.0, 66.0, 107.0, 17.0], AMMO);
        self.centred_in(out, small, &s.primary.magazines, [508.0, 66.0, 39.0, 17.0], ROUNDS);
        self.picture_in(out, &s.primary.ammo_picture, [561.0, 66.0, 43.0, 17.0]);
        self.slot_box(out, [561.0, 66.0, 43.0, 17.0]);
        self.picture_in(out, &s.primary.picture, [377.0, 86.0, 239.0, 76.0]);
        self.slot_box(out, [376.0, 85.0, 241.0, 77.0]);
        // The secondary
        self.bitmap(out, "pmw_kit_secondarybg", gold(&[Slot::Secondary, Slot::SecondaryAmmo]), 2, 376.0, 173.0);
        self.assign_button(out, Part::Secondary);
        self.centred_in(out, font, &s.secondary.name, [388.0, 173.0, 170.0, 17.0], NAME);
        self.centred_in(out, small, &s.secondary.magazines, [509.0, 193.0, 39.0, 16.0], ROUNDS);
        self.picture_in(out, &s.secondary.ammo_picture, [561.0, 192.0, 43.0, 17.0]);
        self.slot_box(out, [561.0, 192.0, 43.0, 17.0]);
        self.centred_in(out, small, &s.secondary.ammo, [498.0, 212.0, 105.0, 16.0], AMMO);
        self.picture_in(out, &s.secondary.picture, [376.0, 192.0, 119.0, 73.0]);
        self.slot_box(out, [376.0, 192.0, 119.0, 73.0]);
        // The two items
        for (k, (art, left)) in [("pmw_kit_item1top", 376.0), ("pmw_kit_item2top", 498.0)].into_iter().enumerate() {
            self.bitmap(out, art, gold(&[if k == 0 { Slot::Item1 } else { Slot::Item2 }]), 2, left, 276.0);
            self.assign_button(out, if k == 0 { Part::Item1 } else { Part::Item2 });
            let (count, label) = if k == 0 { ([445.0, 277.0, 39.0, 16.0], [389.0, 296.0, 105.0, 15.0]) } else { ([509.0, 277.0, 39.0, 16.0], [498.0, 296.0, 105.0, 15.0]) };
            self.centred_in(out, small, &s.items[k].count, count, ROUNDS);
            self.centred_in(out, font, &s.items[k].name, label, NAME);
            self.picture_in(out, &s.items[k].picture, [left + 1.0, 315.0, 118.0, 72.0]);
            self.slot_box(out, [left, 314.0, 119.0, 73.0]);
        }
        self.draw_kit_focus(out);
    }

    /// The row or slot the pad's or the keys' focus is on, outlined in the title's gold, once the pad or the keys have
    /// moved or used the focus
    fn draw_kit_focus(&self, out: &mut Vec<super::Draw>) {
        if self.kit_window.is_some() || !self.steered {
            return;
        }
        let colour = self.tables.colour(Some("RCS_PMK_LIST_TITLE_TEXT"));
        // A slot: its own boxes (its name and its picture) are outlined, so that the outline
        // does not run over the boxes of the slot beside it
        if let Some(Target::Slot(s)) = self.kit_focus.filter(|t| matches!(t, Target::Slot(s) if self.kit_slot_shown(*s))) {
            out.extend(s.hit_rects().iter().map(|&rect| super::Draw::Outline { rect, colour }));
            return;
        }
        let rect = match self.kit_focus {
            Some(Target::Row(n)) => row_rect_of(n, self.kit_room()),
            Some(Target::Assign(p)) if p.slot().is_some_and(|s| self.kit_slot_shown(s)) => match self.kit_assign_rect(p) {
                Some(r) => r,
                None => return,
            },
            _ => return,
        };
        out.push(super::Draw::Outline { rect, colour });
    }

    /// A slot's button that gives it to everyone: lit while the focus or the pointer is on it
    fn assign_button(&self, out: &mut Vec<super::Draw>, part: Part) {
        let (Some([x, y]), Some(rect)) = (part.button_at(), self.kit_assign_rect(part)) else { return };
        let frame = match self.kit_window {
            Some(_) => 0,
            None => super::button_frame(self.own_look(rect, true, self.kit_focus == Some(Target::Assign(part))), false, false),
        };
        self.bitmap(out, "pmw_kit_assign_btn", frame, 4, x, y);
    }

    /// The line over the foot of the page that says what the control under the pointer or the
    /// focus does
    pub(super) fn draw_kit_help(&self, out: &mut Vec<super::Draw>) {
        let key: String = match (&self.kit_window, self.kit_focus) {
            (Some(w), _) => if w.save { "PMKW_PDA_3" } else { "PMKW_PDA_2" }.to_string(),
            (None, Some(Target::Assign(p))) => p.help_key().to_string(),
            (None, _) => {
                // The button under the pointer, else the focused one: the line the game gives it
                let ws = self.widgets();
                let under = ws.iter().find(|w| w.kind.is_button() && w.help_key.is_some() && self.visible(w) && super::contains(super::rect_of(w, &self.assets, &self.tables), self.pointer));
                let focused = self.focus.and_then(|f| ws.get(f)).filter(|w| w.kind.is_button());
                match under.or(focused).and_then(|w| w.help_key.clone().or_else(|| match w.id {
                    2 => Some("PMKW_PDA_1".to_string()),
                    3 => Some("PMKW_PDA_2".to_string()),
                    4 => Some("PMKW_PDA_3".to_string()),
                    _ => None,
                })) {
                    Some(k) => k,
                    None => return,
                }
            }
        };
        self.draw_help_strip(out, &self.tables.text(&key));
    }

    /// The user kits' window over the page: its frame and title, the ten slots (the ones that
    /// cannot be picked dimmed) and CANCEL
    pub(super) fn draw_kit_window(&self, out: &mut Vec<super::Draw>) {
        let Some(w) = &self.kit_window else { return };
        let [ox, oy] = UserKitWindow::origin();
        self.bitmap(out, "dial1_bg", 0, 1, ox, oy);
        let p = &w.places;
        let title = self.tables.text("UKW_TITLE");
        let (font, colour) = (p.title_look.0.as_str(), self.tables.colour(Some(&p.title_look.1)));
        let tw = self.assets.text_width(font, None, &title);
        let [x, y, bw, bh] = p.title;
        let top = (y + (bh - self.assets.text_height(font)) / 2.0).round();
        self.text(out, font, Some(1), &title, (x + (bw - tw) / 2.0).round(), top, colour);
        self.outline(out, UserKitWindow::BOX);
        let [normal, pointed, held] = &p.colours;
        let words = |look| match look {
            super::Look::Pressed => held.as_str(),
            super::Look::Highlighted => pointed.as_str(),
            super::Look::Disabled => "RSC_UKD_UNAVAILABLE",
            super::Look::Normal => normal.as_str(),
        };
        for n in 0..=UserKitWindow::CANCEL {
            let r = w.rect(n);
            let cancel = n == UserKitWindow::CANCEL;
            let look = self.own_look(r, cancel || w.avail[n], w.at == n);
            let (art, key) = if cancel { ("dial1_btn", "UKW_CANCEL".to_string()) } else { ("pmw_userkit_btn", format!("UKW_BUTTON_{n}")) };
            self.bitmap(out, art, super::button_frame(look, false, false), 4, r[0], r[1]);
            self.centred_in(out, &p.font, &self.tables.text(&key), r, words(look));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMARY: &str = "// head\n\n2\t\t// Number of Weapons\n\n\"ST_EQP_EMPTY\"\n\"pw_empty.txt\"\t// Description\n\"pw_none.bmp\"\n1\n\"none.wpn\"\n0\n0\n0\n\n\
        \"ST_EQP_MP510SD\"\n\"pw_mp10sd.txt\"\n\"pw_mp10sd.bmp\"\n1\n\"pw_mp10sd.wpn\"\n5\n0\n2\n\"10mm(FMJ).amo\"\n\"10mm(JHP).amo\"\n";
    const SECONDARY: &str = "1\n\"ST_EQP_MARK23SD\"\n\"sw_mark23sd.txt\"\n\"sw_mark23sd.bmp\"\n1\n\"sw_mark23sd.wpn\"\n3\n0\n1\n\"045(FMJ).amo\"\n";
    const SPECIAL: &str = "2\n\"ST_EQP_FLASHBANG\"\n\"ex_flash.txt\"\n\"ex_flash.bmp\"\n1\n\"ex_flash.eq\"\n3\n0\n\"ST_EQP_HBSENSOR\"\n\"ex_hbsensor.txt\"\n\"ex_hbsensor.bmp\"\n1\n\"ex_hbsensor.eq\"\n1\n0\n";
    const UNIFORMS: &str = "// Header\n2\n\"UNIFORM_31\"\t\"un_greylite.txt\"\t\"grey_light.bmp\"\t\"light_grey.eq\"\n\"UNIFORM_32\"\t\"un_greymed.txt\"\t\"grey_med.bmp\"\t\"medium_grey.eq\"\n";

    fn catalogue() -> Catalogue {
        Catalogue::of(parse_weapons(PRIMARY), parse_weapons(SECONDARY), parse_specials(SPECIAL), parse_uniforms(UNIFORMS))
    }

    fn tables() -> Tables {
        let mut t = Tables::default();
        for (k, v) in [("ST_EQP_EMPTY", "Empty"), ("ST_EQP_MP510SD", "MP5/10 SD"), ("ST_EQP_MARK23SD", "MARK 23 SD"), ("ST_EQP_FLASHBANG", "Stun Grenades"), ("ST_EQP_HBSENSOR", "Heartbeat Sensor"), ("UNIFORM_31", "Grey Light"), ("UNIFORM_32", "Grey Medium")] {
            t.strings.insert(k.to_string(), v.to_string());
        }
        t
    }

    fn member(name: &str, uniform: &str, primary: &str) -> Member {
        Member {
            name: name.to_string(),
            face: "chavezm.bmp".to_string(),
            weapons: vec![primary.to_string(), "sw_mark23sd.wpn".to_string()],
            magazines: vec![5, 3],
            ammo: vec!["10mm(FMJ)".to_string(), "0.45(FMJ)".to_string()],
            equipment: vec![(uniform.to_string(), 1), ("ex_flash.eq".to_string(), 3), ("ex_hbsensor.eq".to_string(), 1)],
            ..Member::default()
        }
    }

    #[test]
    fn a_mods_uniform_has_its_own_model_when_another_layer_repeats_uniforms() {
        let dir = tempfile::tempdir().unwrap();
        let layer = |name: &str, uniforms: &[&str], models: &[&str]| {
            let kit = dir.path().join(name).join("kit");
            std::fs::create_dir_all(&kit).unwrap();
            let rows: String = uniforms.iter().map(|u| format!("\"T\" \"t.txt\" \"p.bmp\" \"{u}\"\n")).collect();
            std::fs::write(kit.join("uniforms.itm"), format!("{}\n{rows}", uniforms.len())).unwrap();
            let rows: String = models.iter().map(|m| format!("\"team\" 1 \"{m}\"\n")).collect();
            std::fs::write(kit.join("models.itm"), format!("{}\n{rows}", models.len())).unwrap();
            dir.path().join(name)
        };
        let base = layer("data", &["a.eq", "b.eq"], &["a_0", "b_0"]);
        let pack = layer("pack", &["a.eq", "b.eq"], &["a_1", "b_1"]);
        let camo = layer("camo", &["c.eq", "d.eq"], &["c_2", "d_2"]);
        // A layer whose models file is short: its last uniform has none, never the next layer's
        let short = layer("short", &["e.eq", "f.eq"], &["e_3"]);
        let last = layer("last", &["g.eq"], &["g_4"]);
        let dp = DataPath::from_parts(vec![last, short, camo, pack, base.clone()], Vec::new(), base);
        let cat = Catalogue::load(&dp);
        let of = |file: &str| {
            let at = cat.uniforms.iter().position(|u| u.file == file).unwrap();
            cat.models[at].1.first().cloned()
        };
        assert_eq!(["a.eq", "b.eq", "c.eq", "d.eq", "e.eq", "g.eq"].map(of), ["a_1", "b_1", "c_2", "d_2", "e_3", "g_4"].map(|m| Some(m.to_string())));
        assert_eq!(of("f.eq"), None);
        assert_eq!(cat.models.len(), cat.uniforms.len());
    }

    #[test]
    fn the_list_files_are_read_with_their_comments_and_ammunition() {
        let p = parse_weapons(PRIMARY);
        assert_eq!(p.len(), 2);
        assert_eq!((p[1].token.as_str(), p[1].picture.as_str(), p[1].file.as_str(), p[1].count), ("ST_EQP_MP510SD", "pw_mp10sd", "pw_mp10sd.wpn", 5));
        assert_eq!(p[1].ammo, ["10mm(FMJ).amo", "10mm(JHP).amo"]);
        assert_eq!((p[0].file.as_str(), p[0].count, p[0].ammo.len()), ("none.wpn", 0, 0));
        let s = parse_specials(SPECIAL);
        assert_eq!((s[0].file.as_str(), s[0].count, s[1].count), ("ex_flash.eq", 3, 1));
        let u = parse_uniforms(UNIFORMS);
        assert_eq!((u[1].token.as_str(), u[1].picture.as_str(), u[1].file.as_str()), ("UNIFORM_32", "grey_med", "medium_grey.eq"));
        assert_eq!(parse_ammo("2\n\"pmw_kit_ammo_p_fmj.bmp\"\t// bitmap\n\"10mm(FMJ)\"\n"), Some(Ammo { picture: "pmw_kit_ammo_p_fmj".into(), name: "10mm(FMJ)".into() }));
        assert_eq!(parse_rounds("ST_EQP_M4SD\n\"pw_m4sd_inv.rsb\"\n\"act_inv_rifle.rsb\"\n30\n835\n"), Some(30));
    }

    #[test]
    fn a_later_layer_replaces_an_entry_in_place_and_adds_the_rest() {
        let mut all = parse_weapons(PRIMARY);
        let mut layer = parse_weapons(PRIMARY);
        layer[1].token = "ST_NEW".into();
        layer.push(Item { token: "ST_MORE".into(), file: "pw_more.wpn".into(), ..Item::default() });
        merge(&mut all, layer);
        assert_eq!(all.iter().map(|i| i.token.as_str()).collect::<Vec<_>>(), ["ST_EQP_EMPTY", "ST_NEW", "ST_MORE"]);
    }

    // A plan with two members shows both rows with their primary and uniform; the selected one's
    // slots show the weapons with "magazines x rounds", the items with counts, the uniform
    #[test]
    fn two_members_show_their_rows_and_the_selected_ones_slots() {
        let cat = catalogue();
        let t = tables();
        let plan = Plan { members: vec![member("Chavez, Domingo", "light_grey.eq", "pw_mp10sd.wpn"), member("Burke, Andrew", "medium_grey.eq", "none.wpn")], ..Plan::default() };
        let rows = roster(&plan, &cat, &t);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].name.as_str(), rows[0].primary.as_str(), rows[0].uniform.as_str(), rows[0].portrait.as_deref()), ("Chavez, Domingo", "MP5/10 SD", "Grey Light", Some("chavezm")));
        assert_eq!((rows[1].name.as_str(), rows[1].uniform.as_str()), ("Burke, Andrew", "Grey Medium"));
        let s = slots(&plan.members[0], &cat, &t);
        assert_eq!((s.primary.name.as_str(), s.primary.picture.as_deref()), ("MP5/10 SD", Some("pw_mp10sd")));
        assert_eq!((s.secondary.name.as_str(), s.secondary.picture.as_deref()), ("MARK 23 SD", Some("sw_mark23sd")));
        assert_eq!((s.items[0].name.as_str(), s.items[0].count.as_str(), s.items[1].name.as_str(), s.items[1].count.as_str()), ("Stun Grenades", "3", "Heartbeat Sensor", "1"));
        assert_eq!((s.uniform.name.as_str(), s.uniform.picture.as_deref()), ("Grey Light", Some("grey_light")));
        // The second operative has no primary weapon: its slot shows the list's EMPTY entry, as
        // the original does, in the name and ammunition boxes, with no magazines; so does his row
        let s = slots(&plan.members[1], &cat, &t);
        assert_eq!((s.primary.name.as_str(), s.primary.ammo.as_str(), s.primary.magazines.as_str(), s.primary.picture.as_deref()), ("Empty", "Empty", "", Some("pw_none")));
        assert_eq!(rows[1].primary, "Empty");
        assert_eq!(s.uniform.name, "Grey Medium");
        // An item slot with nothing, or with a file the lists do not hold, shows EMPTY too, when the
        // lists have it
        let mut bare = plan.members[1].clone();
        bare.equipment.truncate(1);
        let s = slots(&bare, &cat, &t);
        assert_eq!((s.items[0].name.as_str(), s.items[0].count.as_str()), ("", ""));
    }

    #[test]
    fn magazines_by_rounds_come_from_the_files() {
        // The magazines are the member's, the rounds the weapon file's, the ammunition's name
        // the string table's for the .amo's plain name
        let dir = std::env::temp_dir().join(format!("rr-kit-page-{}", std::process::id()));
        let kit = dir.join("data/kit");
        std::fs::create_dir_all(&kit).unwrap();
        std::fs::write(kit.join("pw_mp10sd.wpn"), "ST_EQP_MP510SD\r\n\"a_inv.rsb\"\r\n\"b.rsb\"\r\n30\r\n835\r\n").unwrap();
        std::fs::write(kit.join("sw_mark23sd.wpn"), "ST_EQP_MARK23SD\r\n\"a_inv.rsb\"\r\n\"b.rsb\"\r\n12\r\n835\r\n").unwrap();
        std::fs::write(kit.join("10mm(FMJ).amo"), "29\t// pos\r\n\"pmw_kit_ammo_p_fmj.bmp\"\r\n\"10mm(FMJ)\"\r\n").unwrap();
        // The plan names the ammunition by the plain name in the file, which the file's own name
        // need not repeat
        std::fs::write(kit.join("045(FMJ).amo"), "30\r\n\"pmw_kit_ammo_p_fmj.bmp\"\r\n\"0.45(FMJ)\"\r\n").unwrap();
        let mut cat = catalogue();
        cat.dp = DataPath::plain(&dir);
        let mut t = tables();
        // The string table's keys are in double quotes
        t.strings.insert("\"10mm(FMJ)\"".into(), "10mm Auto (FMJ)".into());
        let s = slots(&member("A", "light_grey.eq", "pw_mp10sd.wpn"), &cat, &t);
        assert_eq!((s.primary.magazines.as_str(), s.secondary.magazines.as_str()), ("5x30", "3x12"));
        // A pouch counts its magazines the same way, by its own gun; without the gun it has the number alone
        cat.special.extend(["ex_primmags.eq", "ex_secmags.eq"].map(|f| Item { file: f.into(), count: 3, ..Item::default() }));
        let mut pouched = member("A", "light_grey.eq", "pw_mp10sd.wpn");
        pouched.equipment = vec![("light_grey.eq".into(), 1), ("ex_primmags.eq".into(), 3), ("ex_secmags.eq".into(), 2)];
        let counts = |m: &Member| slots(m, &cat, &t).items.map(|i| (i.count, i.number));
        assert_eq!(counts(&pouched), [("3x30".to_string(), 3), ("2x12".to_string(), 2)]);
        pouched.weapons[0] = "none.wpn".into();
        assert_eq!(counts(&pouched)[0], ("3".to_string(), 3));
        assert_eq!((s.primary.ammo.as_str(), s.primary.ammo_picture.as_deref()), ("10mm Auto (FMJ)", Some("pmw_kit_ammo_p_fmj")));
        // Without a string the file's plain name shows
        assert_eq!((s.secondary.ammo.as_str(), s.secondary.ammo_picture.as_deref()), ("0.45(FMJ)", Some("pmw_kit_ammo_p_fmj")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_click_picks_the_row_under_it() {
        assert_eq!(row_at([30.0, 70.0], 2), Some(0));
        assert_eq!(row_at([100.0, ROW_TOP + 40.0 + 10.0], 2), Some(1));
        // Between two rows, past the last, or left of the list
        assert_eq!(row_at([100.0, ROW_TOP + 37.0], 2), None);
        assert_eq!(row_at([100.0, ROW_TOP + 80.0], 2), None);
        assert_eq!(row_at([10.0, 70.0], 2), None);
    }

    /// A catalogue on a folder holding the ammunition and description files the lists name
    fn catalogue_with_files(tag: &str) -> (Catalogue, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("rr-kit-choose-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("data/kit")).unwrap();
        std::fs::create_dir_all(dir.join("data/text/kit/english")).unwrap();
        std::fs::write(dir.join("data/kit/10mm(FMJ).amo"), "29\r\n\"pmw_kit_ammo_p_fmj.bmp\"\r\n\"10mm(FMJ)\"\r\n").unwrap();
        std::fs::write(dir.join("data/kit/10mm(JHP).amo"), "30\r\n\"pmw_kit_ammo_p_jhp.bmp\"\r\n\"10mm(JHP)\"\r\n").unwrap();
        std::fs::write(dir.join("data/text/kit/english/pw_mp10sd.txt"), "The MP5/10 is a 10mm submachine gun.\r\n").unwrap();
        let mut cat = catalogue();
        cat.dp = DataPath::plain(&dir);
        cat.models = parse_models("2\n\"team_hrt\" 3 \"grey_L_a\" \"grey_L_b\" \"grey_L_c\"\n\"team_hrt\" 3 \"grey_M_a\" \"grey_M_b\" \"grey_M_c\"\n");
        (cat, dir)
    }

    #[test]
    fn the_models_list_and_the_game_type_filter() {
        let m = parse_models("// h\n2\n\"team_hrt\"\t2\t\"a\"\t\"b\"\t// grey\n\"team_x\"\t1\t\"c\"\n");
        assert_eq!(m, [("team_hrt".to_string(), vec!["a".to_string(), "b".to_string()]), ("team_x".to_string(), vec!["c".to_string()])]);
        // A multiplayer-only entry is not added
        let w = parse_weapons("2\n\"ST_A\"\n\"a.txt\"\n\"a.bmp\"\n1\n\"a.wpn\"\n5\n2\n0\n\"ST_B\"\n\"b.txt\"\n\"b.bmp\"\n1\n\"b.wpn\"\n5\n1\n0\n");
        assert_eq!(w.iter().map(|i| i.file.as_str()).collect::<Vec<_>>(), ["b.wpn"]);
        assert_eq!(w[0].desc, "b.txt");
        // A list may name its picture by the file it is made into
        let w = parse_weapons("1\n\"ST_G\"\n\"g.txt\"\n\"sw_g.RSB\"\n1\n\"g.wpn\"\n3\n1\n0\n");
        assert_eq!(w[0].picture, "sw_g");
        let s = parse_specials("2\n\"ST_A\"\n\"a.txt\"\n\"a.bmp\"\n1\n\"a.eq\"\n1\n2\n\"ST_B\"\n\"b.txt\"\n\"b.bmp\"\n1\n\"b.eq\"\n1\n0\n");
        assert_eq!(s.len(), 1);
    }

    // A list opens with what the operative has lit; its lines are the layers' list
    #[test]
    fn a_slots_list_has_the_lit_choice_and_the_weapons_ammunition_and_description() {
        let (cat, dir) = catalogue_with_files("open");
        let t = tables();
        let m = member("A", "medium_grey.eq", "pw_mp10sd.wpn");
        let o = open(Slot::Primary, &m, &cat, &t).unwrap();
        assert_eq!((o.rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), o.pick), (vec!["Empty", "MP5/10 SD"], 1));
        assert_eq!(cat.description(&o.rows[1].desc), "The MP5/10 is a 10mm submachine gun.");
        let a = open(Slot::PrimaryAmmo, &m, &cat, &t).unwrap();
        assert_eq!((a.rows.iter().map(|r| r.file.as_str()).collect::<Vec<_>>(), a.pick), (vec!["10mm(FMJ)", "10mm(JHP)"], 0));
        // The weapon's description stays under the ammunition
        assert_eq!(cat.description(&a.rows[0].desc), "The MP5/10 is a 10mm submachine gun.");
        // The items are the special list, the lit one the item slot's; the uniform's the uniforms'
        assert_eq!(open(Slot::Item2, &m, &cat, &t).unwrap().pick, 1);
        assert_eq!(open(Slot::Uniform, &m, &cat, &t).unwrap().pick, 1);
        // Nothing to choose from for the ammunition of an empty weapon
        let none = member("B", "medium_grey.eq", "none.wpn");
        assert!(open(Slot::PrimaryAmmo, &none, &cat, &t).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    // Choosing a primary changes the operative's weapon, its magazines and ammunition, and only his
    #[test]
    fn choosing_a_weapon_an_ammunition_an_item_and_a_uniform_changes_the_member() {
        let (cat, dir) = catalogue_with_files("assign");
        let t = tables();
        let mut a = member("A", "light_grey.eq", "none.wpn");
        let b = member("B", "light_grey.eq", "none.wpn");
        let was = b.clone();
        let o = open(Slot::Primary, &a, &cat, &t).unwrap();
        assign(&mut a, &cat, Slot::Primary, 1, &o.rows);
        assert_eq!((a.weapons[0].as_str(), a.magazines[0], a.ammo[0].as_str()), ("pw_mp10sd.wpn", 5, "10mm(FMJ)"));
        // The secondary is as it was
        assert_eq!((a.weapons[1].as_str(), a.magazines[1], a.ammo[1].as_str()), ("sw_mark23sd.wpn", 3, "0.45(FMJ)"));
        assert_eq!(b, was);
        let o = open(Slot::PrimaryAmmo, &a, &cat, &t).unwrap();
        assign(&mut a, &cat, Slot::PrimaryAmmo, 1, &o.rows);
        assert_eq!(a.ammo[0], "10mm(JHP)");
        // Item 2 takes the special list's quantity; item 1 stays
        let o = open(Slot::Item2, &a, &cat, &t).unwrap();
        assign(&mut a, &cat, Slot::Item2, 0, &o.rows);
        assert_eq!(a.equipment[2], ("ex_flash.eq".to_string(), 3));
        assert_eq!(a.equipment[1], ("ex_flash.eq".to_string(), 3));
        // A uniform: its armour file, and the models at the same place in the models list
        let o = open(Slot::Uniform, &a, &cat, &t).unwrap();
        assign(&mut a, &cat, Slot::Uniform, 1, &o.rows);
        assert_eq!(a.equipment[0], ("medium_grey.eq".to_string(), 1));
        assert_eq!((a.uniform.as_str(), a.models.as_slice()), ("team_hrt", &["grey_M_a".to_string(), "grey_M_b".to_string(), "grey_M_c".to_string()][..]));
        let _ = std::fs::remove_dir_all(dir);
    }

    // With no primary the spare magazines for it are no item and the magazines none
    #[test]
    fn no_primary_takes_the_spare_magazines_back() {
        let (cat, dir) = catalogue_with_files("tidy");
        let mut m = member("A", "light_grey.eq", "pw_mp10sd.wpn");
        m.equipment[1] = ("ex_primmags.eq".to_string(), 3);
        let rows = open(Slot::Primary, &m, &cat, &tables()).unwrap().rows;
        assign(&mut m, &cat, Slot::Primary, 0, &rows);
        assert_eq!((m.weapons[0].as_str(), m.magazines[0]), ("none.wpn", 0));
        assert_eq!(m.equipment[1], ("none.eq".to_string(), 1));
        let _ = std::fs::remove_dir_all(dir);
    }

    // The spare magazines another man's item slot brings to a man with no such gun are no item
    #[test]
    fn assign_to_all_leaves_no_spare_magazines_for_a_missing_gun() {
        let mut from = member("A", "light_grey.eq", "pw_mp10sd.wpn");
        from.equipment[1] = ("ex_primmags.eq".to_string(), 3);
        let mut bare = member("B", "light_grey.eq", "none.wpn");
        bare.magazines[0] = 0;
        let mut all = [from, bare];
        assign_to_all(&mut all, 0, Part::Item1);
        assert_eq!(all[0].equipment[1].0, "ex_primmags.eq");
        assert_eq!((all[1].equipment[1].clone(), all[1].magazines[0]), (("none.eq".to_string(), 1), 0));
    }

    #[test]
    fn the_lists_are_held_back_by_column() {
        let menus = crate::shell::layout::Menus::parse("[screens.k]\n[[screens.k.widgets]]\nkind = \"list\"\nid = 11\n[[screens.k.widgets]]\nkind = \"button\"\nid = 17\n[[screens.k.widgets]]\nkind = \"bitmap\"\nid = -1\nbitmap = \"uniform_select_bg\"\n[[screens.k.widgets]]\nkind = \"button\"\nid = 3\n").unwrap();
        let ws = &menus.screen("k").unwrap().widgets;
        let (list, accept, bg, other) = (&ws[0], &ws[1], &ws[2], &ws[3]);
        assert!(held_back(list, None) && held_back(accept, None) && held_back(bg, None));
        assert!(!held_back(list, Some(Slot::Primary)) && held_back(accept, Some(Slot::Primary)) && held_back(bg, Some(Slot::Primary)));
        assert!(held_back(list, Some(Slot::Uniform)) && !held_back(accept, Some(Slot::Uniform)) && !held_back(bg, Some(Slot::Uniform)));
        assert!(!held_back(other, None));
    }

    #[test]
    fn a_point_finds_its_slot() {
        assert_eq!(Slot::at([400.0, 50.0], |_| true), Some(Slot::Primary));
        assert_eq!(Slot::at([600.0, 70.0], |_| true), Some(Slot::PrimaryAmmo));
        assert_eq!(Slot::at([250.0, 200.0], |_| true), Some(Slot::Uniform));
        // The uniform is not on show while a list is open in the middle
        assert_eq!(Slot::at([250.0, 200.0], |s| !s.is_uniform()), None);
    }
}
