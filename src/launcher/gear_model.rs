//! The launcher's GEAR screen, as data: the weapons of a slot with their class (from the slot
//! icon each `.wpn` names), the sorts and tabs over them, what the compare panel shows for two of
//! them, and giving a part of a kit to a team. The kit lists, the weapon files and the saved kits
//! come from `shell::kit_page`; this adds only what the screen needs beside them.

use crate::plan::Member;
use crate::shell::kit_page::{self, Catalogue, Item, Part};
use crate::shell::tables::Tables;
use crate::weapon::Weapon;

/// One weapon of a slot's list, with what the screen shows of it
#[derive(Clone, Debug)]
pub struct GearEntry {
    pub item: Item,
    /// The slot icon its `.wpn` names, as a file stem in lowercase (`act_inv_rifle`); empty when
    /// the entry has no weapon file (the empty weapon)
    pub class: String,
    /// The name through the string table
    pub name: String,
    pub weapon: Option<Weapon>,
    /// The names of its ammunition, as the string table spells them (`10mm Auto (FMJ)`)
    pub ammo: Vec<String>,
}

/// The slot icon on a weapon file's third line, as a stem: `"act_inv_assault.rsb"` is `act_inv_assault`
pub fn slot_icon(wpn: &str) -> Option<String> {
    let line = wpn.lines().nth(2)?.trim().trim_matches('"').trim();
    let stem = line.rsplit_once('.').map_or(line, |(s, _)| s);
    (!stem.is_empty()).then(|| stem.to_ascii_lowercase())
}

/// The class a gun is listed under: its slot icon's, but a mod gives some machine guns and sniper rifles the rifles'
/// icon. Those go by how the gun is held (`GunClass`); one held as a machine gun with a scope of several powers is a
/// marksman's rifle and stays with the rifles
fn listed_class(icon: String, weapon: Option<&Weapon>) -> String {
    use crate::fov::GunClass;
    match weapon.filter(|_| icon == "act_inv_rifle").map(|w| (w.gun_class(), w.zooms.len())) {
        Some((GunClass::Lmg, 0 | 1)) => "act_inv_mg".to_string(),
        Some((GunClass::Sniper, _)) => "act_inv_sniper".to_string(),
        _ => icon,
    }
}

/// The word of a class: the launcher's own English words for the game's icons, and for any other
/// icon (a mod's) its stem without the `act_inv_` the game's carry
pub fn class_word(icon: &str) -> String {
    match icon {
        "act_inv_assault" => "SMG".to_string(),
        "act_inv_rifle" => "RIFLE".to_string(),
        "act_inv_shotgun" => "SHOTGUN".to_string(),
        "act_inv_sniper" => "SNIPER".to_string(),
        "act_inv_mg" => "MG".to_string(),
        other => other.strip_prefix("act_inv_").unwrap_or(other).replace('_', " ").to_ascii_uppercase(),
    }
}

/// The ammunition's name as the string table spells it (the table keys these in double quotes)
fn ammo_display(tables: &Tables, name: &str) -> String {
    tables.strings.get(&format!("\"{name}\"")).or_else(|| tables.strings.get(name)).cloned().unwrap_or_else(|| name.to_string())
}

/// The entries of a weapon list (primary or secondary), in the list's order
pub fn load_entries(cat: &Catalogue, tables: &Tables, list: &[Item]) -> Vec<GearEntry> {
    list.iter().map(|item| {
        let text = cat.weapon_text(&item.file);
        let weapon = text.as_deref().and_then(|t| crate::weapon::parse(t).ok());
        GearEntry {
            class: listed_class(text.as_deref().and_then(slot_icon).unwrap_or_default(), weapon.as_ref()),
            name: tables.text(&item.token),
            weapon,
            ammo: item.ammo.iter().filter_map(|f| cat.ammo_file(f)).map(|a| ammo_display(tables, &a.name)).collect(),
            item: item.clone(),
        }
    }).collect()
}

/// A class tab: its icon, its word and how many weapons are in it
#[derive(Clone, Debug, PartialEq)]
pub struct ClassTab {
    pub icon: String,
    pub word: String,
    pub count: usize,
}

/// One tab for each class icon present, in the order the list first has them (the entry with no
/// weapon file is in no class)
pub fn class_tabs(entries: &[GearEntry]) -> Vec<ClassTab> {
    let mut tabs: Vec<ClassTab> = Vec::new();
    for e in entries.iter().filter(|e| !e.class.is_empty()) {
        match tabs.iter_mut().find(|t| t.icon == e.class) {
            Some(t) => t.count += 1,
            None => tabs.push(ClassTab { icon: e.class.clone(), word: class_word(&e.class), count: 1 }),
        }
    }
    tabs
}

/// How the picker sorts
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GearSort {
    #[default]
    ListOrder,
    Magazine,
    Rate,
    Name,
}

impl GearSort {
    pub const ALL: [GearSort; 4] = [GearSort::ListOrder, GearSort::Magazine, GearSort::Rate, GearSort::Name];

    pub fn label(self) -> &'static str {
        match self {
            GearSort::ListOrder => "List order",
            GearSort::Magazine => "Magazine",
            GearSort::Rate => "Rate of fire",
            GearSort::Name => "Name",
        }
    }
}

/// The tab rows over a weapon list: ALL with every entry, then each class's word with its count
pub fn tab_rows(entries: &[GearEntry]) -> Vec<(String, usize)> {
    std::iter::once(("ALL".to_string(), entries.len())).chain(class_tabs(entries).into_iter().map(|t| (t.word, t.count))).collect()
}

/// The calibres of a weapon list's ammunition (`split_ammo`), in the order the list first has them (the Calibre list)
pub fn calibres(entries: &[GearEntry]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in entries.iter().flat_map(|e| e.ammo.iter()).map(|a| split_ammo(a).0) {
        if !c.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The entries to show, as places in `entries`: those of the class `icon` (all when None), of the calibre `calibre`
/// (one of their ammunitions), the suppressed alone with `suppressed`, the starred alone with `favourites_only` (a
/// test of the entry's file); sorted (the numbers biggest first, names A to Z; ties keep the list's order)
pub fn visible(entries: &[GearEntry], icon: Option<&str>, sort: GearSort, calibre: Option<&str>, suppressed: bool, favourites_only: Option<&dyn Fn(&str) -> bool>) -> Vec<usize> {
    let mut at: Vec<usize> = (0..entries.len())
        .filter(|k| icon.is_none_or(|i| entries[*k].class == i))
        .filter(|k| calibre.is_none_or(|c| entries[*k].ammo.iter().any(|a| split_ammo(a).0 == c)))
        .filter(|k| !suppressed || entries[*k].weapon.as_ref().is_some_and(|w| w.suppressed))
        .filter(|k| favourites_only.is_none_or(|f| f(&entries[*k].item.file)))
        .collect();
    let number = |k: &usize| match sort {
        GearSort::Magazine => entries[*k].weapon.as_ref().map_or(0, |w| w.magazine),
        GearSort::Rate => entries[*k].weapon.as_ref().map_or(0, |w| w.rate),
        _ => 0,
    };
    match sort {
        GearSort::ListOrder => {}
        GearSort::Magazine | GearSort::Rate => at.sort_by_key(|k| std::cmp::Reverse(number(k))),
        GearSort::Name => at.sort_by_cached_key(|k| entries[*k].name.to_ascii_lowercase()),
    }
    at
}

/// The uniforms to show, as places in the uniforms' list (`names` their names as shown, in step with it): those of the
/// weight tab `tab` (all when None; `uniform::weight_word` of the armour file), of the pattern `pattern`
/// (`uniform::pattern` of the name) and, with `favourite`, the starred ones alone; in the list's order, or by name
/// (the weapons' sorts by number do not apply to a uniform)
pub fn uniform_visible(uniforms: &[Item], names: &[String], tab: Option<&str>, pattern: Option<&str>, favourite: Option<&dyn Fn(&str) -> bool>, sort: GearSort) -> Vec<usize> {
    use super::uniform;
    let name = |k: usize| names.get(k).map_or("", String::as_str);
    let mut at: Vec<usize> = (0..uniforms.len())
        .filter(|k| tab.is_none_or(|t| uniform::weight_word(&uniforms[*k].file).is_some_and(|w| w.eq_ignore_ascii_case(t))))
        .filter(|k| pattern.is_none_or(|p| uniform::pattern(name(*k)).is_some_and(|q| q.eq_ignore_ascii_case(p))))
        .filter(|k| favourite.is_none_or(|f| f(name(*k))))
        .collect();
    if sort == GearSort::Name {
        at.sort_by_cached_key(|k| name(*k).to_lowercase());
    }
    at
}

/// "n rpm", or single for a gun that fires singly (the file's rate of 1): a weapon tile's words (gear-weapons-hover.png)
pub fn rate_text(w: &Weapon) -> String {
    if w.rate <= 1 { "single".to_string() } else { format!("{} rpm", w.rate) }
}

/// "n rds": a weapon tile's magazine (gear-weapons-hover.png)
pub fn rounds_text(w: &Weapon) -> String {
    format!("{} rds", w.magazine)
}

/// A calibre and the kind of round, from an ammunition name like `10mm Auto (FMJ)`
pub fn split_ammo(display: &str) -> (String, String) {
    match display.rfind('(') {
        Some(at) if display.trim_end().ends_with(')') => (display[..at].trim().to_string(), display[at + 1..].trim_end().trim_end_matches(')').trim().to_string()),
        _ => (display.trim().to_string(), String::new()),
    }
}

/// The calibre and the kind of each of a weapon's ammunitions, from their names together: `9x19mm (FMJ)` says both;
/// names without parentheses have for calibre the leading words they all share. With nothing shared, or a kind left
/// empty, the whole names are the kinds
pub fn ammo_words(names: &[String]) -> Vec<(String, String)> {
    let split: Vec<(String, String)> = names.iter().map(|n| split_ammo(n)).collect();
    if split.iter().all(|(c, k)| !c.is_empty() && !k.is_empty()) {
        return split;
    }
    let words: Vec<Vec<&str>> = names.iter().map(|n| n.split_whitespace().collect()).collect();
    let first = words.first().map(Vec::as_slice).unwrap_or_default();
    let shared = (0..first.len()).take_while(|&k| words.iter().all(|w| w.get(k) == first.get(k))).count();
    let whole = shared == 0 || words.iter().any(|w| w.len() <= shared);
    words.iter().zip(names).map(|(w, n)| if whole { (String::new(), n.trim().to_string()) } else { (w[..shared].join(" "), w[shared..].join(" ")) }).collect()
}

/// One kind of ammunition the weapon in a slot takes
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kind {
    /// As a kit holds it: the name in the ammunition's file
    pub name: String,
    /// The name as the game shows it
    pub display: String,
    pub calibre: String,
    /// The kind alone
    pub word: String,
}

fn ammo_slot(slot: usize) -> Option<kit_page::Slot> {
    [kit_page::Slot::PrimaryAmmo, kit_page::Slot::SecondaryAmmo].get(slot).copied()
}

/// The kinds the weapon man `m` has in `slot` (0, 1) takes, in its list's order; none with no weapon
pub fn kinds(m: &Member, slot: usize, cat: &Catalogue, tables: &Tables) -> Vec<Kind> {
    let Some(open) = ammo_slot(slot).and_then(|s| kit_page::open(s, m, cat, tables)) else { return Vec::new() };
    let words = ammo_words(&open.rows.iter().map(|r| r.label.clone()).collect::<Vec<_>>());
    open.rows.into_iter().zip(words).map(|(r, (calibre, word))| Kind { name: r.file, display: r.label, calibre, word }).collect()
}

/// Which of `kinds` he carries in `slot`; none for a plan's kind the weapon does not take
pub fn kind_of(m: &Member, slot: usize, kinds: &[Kind]) -> Option<usize> {
    let have = m.ammo.get(slot)?;
    kinds.iter().position(|k| k.name.eq_ignore_ascii_case(have))
}

/// Chooses kind `k` for the weapon in `slot`, as the game's ammunition list does; false when there is none such
pub fn set_kind(m: &mut Member, slot: usize, k: usize, cat: &Catalogue, tables: &Tables) -> bool {
    let Some((s, open)) = ammo_slot(slot).and_then(|s| Some((s, kit_page::open(s, m, cat, tables)?))) else { return false };
    if k >= open.rows.len() {
        return false;
    }
    kit_page::assign(m, cat, s, k, &open.rows);
    true
}

/// Chooses the kind called `word`, in any case, for the weapon in `slot`; false when it takes none
pub fn set_kind_word(m: &mut Member, slot: usize, word: &str, cat: &Catalogue, tables: &Tables) -> bool {
    let at = kinds(m, slot, cat, tables).iter().position(|k| k.word.eq_ignore_ascii_case(word));
    at.is_some_and(|k| set_kind(m, slot, k, cat, tables))
}

/// The word of the kind he carries in `slot`
pub fn word_of(m: &Member, slot: usize, cat: &Catalogue, tables: &Tables) -> Option<String> {
    let kinds = kinds(m, slot, cat, tables);
    kind_of(m, slot, &kinds).map(|k| kinds[k].word.clone())
}

/// Gives the kind `word` in `slot` to the men `to` names whose weapon there takes it; those who got it
pub fn give_kind(members: &mut [Member], to: &[usize], slot: usize, word: &str, cat: &Catalogue, tables: &Tables) -> Vec<usize> {
    to.iter().copied().filter(|&k| members.get_mut(k).is_some_and(|m| set_kind_word(m, slot, word, cat, tables))).collect()
}

/// The damage chart as a mission reads it: every layer of the data folders `roots`
pub fn read_chart(roots: &[std::path::PathBuf]) -> Option<crate::gfcm::Gunfire> {
    crate::gfcm::layered(&crate::gamedata::read_every_from(roots, "data/kit/gfcm.txt"))
}

/// The compare of a weapon's kinds: a row's label and a cell for each of `names`, from the kind's record in the chart
/// (by name and the weapon's suppressor) and the weapon's shell list
pub fn kind_table(names: &[String], suppressed: bool, modern: bool, shells: Option<&[(String, u32)]>, chart: Option<&crate::gfcm::Gunfire>) -> Vec<(&'static str, Vec<String>)> {
    type Cell = fn(&crate::gfcm::Ammo) -> String;
    fn taken(a: &crate::gfcm::Ammo, armor: crate::gfcm::Armor) -> String {
        // The chest is the second of the body's parts
        format!("{}%", (a.armor[armor as usize][1].0 * 100.0).round())
    }
    let rows: [(&str, Cell); 6] = [
        ("KILL ENERGY", |a| format!("{}", a.kill_energy)),
        ("STUN ENERGY", |a| format!("{}", a.stun_energy)),
        ("KILL RANGE", |a| format!("{} m", a.max_kill_range)),
        ("STANDARD ARMOR TAKES", |a| taken(a, crate::gfcm::Armor::Standard)),
        ("HEAVY ARMOR TAKES", |a| taken(a, crate::gfcm::Armor::Heavy)),
        ("DOORS TAKE", |a| format!("x {}", a.penetration)),
    ];
    let pellets: Vec<u32> = names.iter().map(|n| shells.and_then(|l| l.iter().find(|s| s.0.eq_ignore_ascii_case(n))).map_or(1, |s| s.1)).collect();
    let mut out = Vec::new();
    if pellets.iter().any(|&n| n > 1) {
        out.push(("PELLETS", pellets.iter().map(u32::to_string).collect()));
    }
    // Under modern handling a quiet rifle kind does what the loud one of its name does
    let records: Vec<_> = names.iter().map(|n| chart.and_then(|c| match c.loud_of(n).filter(|_| modern && suppressed) {
        Some(loud) => c.ammo(loud, false),
        None => c.ammo(n, suppressed),
    })).collect();
    out.extend(rows.map(|(label, cell)| (label, records.iter().map(|r| r.map_or_else(|| "-".to_string(), cell)).collect())));
    out
}

/// Whether the kinds' table lays each row's label over its values: `row` is the table's width, `labels` the label
/// column's and `cell` the widest value's, for `columns` kinds side by side
pub fn kinds_stacked(row: f32, labels: f32, cell: f32, columns: usize) -> bool {
    labels + cell * columns as f32 > row
}

/// Which of `n` kinds have a column in the compare, three at most, in the list's order: his, the ringed one and the next
/// after them
pub fn kind_columns(n: usize, his: Option<usize>, ringed: Option<usize>) -> Vec<usize> {
    let mut shown: Vec<usize> = [his, ringed].into_iter().flatten().filter(|&k| k < n).collect();
    shown.dedup();
    let from = shown.last().copied().unwrap_or(0);
    let mut k = from;
    for _ in 0..n {
        if shown.len() >= n.min(3) {
            break;
        }
        if !shown.contains(&k) {
            shown.push(k);
        }
        k = (k + 1) % n;
    }
    shown.sort_unstable();
    shown
}

/// What one side of the compare shows
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Side {
    pub name: String,
    pub magazine: Option<u32>,
    pub rate: Option<u32>,
    /// Spare magazines: the entry's own count, or the kit member's for what he carries
    pub spare: u32,
    /// Single, burst, auto
    pub modes: Option<[bool; 3]>,
    pub kinds: Vec<String>,
    pub calibre: String,
    pub suppressed: Option<bool>,
}

impl Side {
    /// The side for `entry`; `spare` the magazines he carries of it (None: the entry's own count)
    pub fn of(entry: &GearEntry, spare: Option<u32>) -> Side {
        let w = entry.weapon.as_ref();
        let split = ammo_words(&entry.ammo);
        let mut kinds: Vec<String> = Vec::new();
        for (_, k) in &split {
            if !k.is_empty() && !kinds.contains(k) {
                kinds.push(k.clone());
            }
        }
        Side {
            name: entry.name.clone(),
            magazine: w.map(|w| w.magazine),
            rate: w.map(|w| w.rate),
            spare: spare.unwrap_or(entry.item.count),
            modes: w.map(|w| [w.modes.single, w.modes.burst, w.modes.auto]),
            kinds,
            calibre: split.first().map(|(c, _)| c.clone()).unwrap_or_default(),
            suppressed: w.map(|w| w.suppressed),
        }
    }
}

/// One line of the compare: the two values and, for a number, the signed difference
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub a: String,
    pub b: String,
    pub diff: Option<i64>,
    /// The fire modes row draws keys: each side's flags
    pub modes: Option<([bool; 3], [bool; 3])>,
}

/// The seven rows (no accuracy, damage or recoil: those weapon fields are not read)
pub fn compare_rows(a: &Side, b: &Side) -> Vec<Row> {
    let num = |label: &'static str, x: Option<u32>, y: Option<u32>| Row {
        label,
        a: x.map_or("-".to_string(), |v| v.to_string()),
        b: y.map_or("-".to_string(), |v| v.to_string()),
        diff: x.zip(y).map(|(x, y)| y as i64 - x as i64),
        modes: None,
    };
    let rate = |s: &Side| s.rate.map_or("-".to_string(), |r| if r <= 1 { "SINGLE".to_string() } else { r.to_string() });
    let yes = |s: &Side| s.suppressed.map_or("-", |v| if v { "YES" } else { "NO" }).to_string();
    let kinds = |s: &Side| if s.kinds.is_empty() { "-".to_string() } else { s.kinds.join(" / ") };
    let calibre = |s: &Side| if s.calibre.is_empty() { "-".to_string() } else { s.calibre.clone() };
    let mut rate_row = num("RATE OF FIRE", a.rate.filter(|r| *r > 1), b.rate.filter(|r| *r > 1));
    (rate_row.a, rate_row.b) = (rate(a), rate(b));
    vec![
        num("MAGAZINE", a.magazine, b.magazine),
        rate_row,
        num("SPARE MAGAZINES", Some(a.spare), Some(b.spare)),
        Row { label: "FIRE MODES", a: String::new(), b: String::new(), diff: None, modes: Some((a.modes.unwrap_or_default(), b.modes.unwrap_or_default())) },
        Row { label: "AMMUNITION", a: kinds(a), b: kinds(b), diff: None, modes: None },
        Row { label: "CALIBRE", a: calibre(a), b: calibre(b), diff: None, modes: None },
        Row { label: "SUPPRESSED", a: yes(a), b: yes(b), diff: None, modes: None },
    ]
}

/// A user kit's text applied to a copy of `member`: the new member when every record is good and
/// took, else why not (the member is not touched)
pub fn load_kit_checked(member: &Member, text: &str, cat: &Catalogue) -> Result<Member, String> {
    let w = kit_page::words(text);
    // The seven values of the user kit's file, no more
    let [uniform, primary, primary_ammo, secondary, secondary_ammo, item1, item2] = match w.as_slice() {
        [a, b, c, d, e, f, g] => [a, b, c, d, e, f, g].map(String::as_str),
        _ => return Err("the kit is not whole".to_string()),
    };
    let mut m = member.clone();
    if !kit_page::apply_user_kit(&mut m, text, cat) {
        return Err("the kit is not whole".to_string());
    }
    let none = |f: &str| f.is_empty() || f.eq_ignore_ascii_case("none.wpn") || f.eq_ignore_ascii_case("none.eq") || f.eq_ignore_ascii_case("none");
    let took = |wanted: &str, got: Option<&str>| none(wanted) || got.is_some_and(|g| g.eq_ignore_ascii_case(wanted));
    let eq = |k: usize| m.equipment.get(k).map(|e| e.0.as_str());
    let checks = [
        (primary, m.weapons.first().map(String::as_str), "primary weapon"),
        (secondary, m.weapons.get(1).map(String::as_str), "secondary weapon"),
        (item1, eq(1), "first item"),
        (item2, eq(2), "second item"),
        (uniform, eq(0), "uniform"),
    ];
    for (wanted, got, what) in checks {
        if !took(wanted, got) {
            return Err(format!("this game has no {what} \"{wanted}\""));
        }
    }
    // An ammunition must be one its weapon's list entry offers
    for (list, weapon, wanted, what) in [(&cat.primary, primary, primary_ammo, "primary weapon"), (&cat.secondary, secondary, secondary_ammo, "secondary weapon")] {
        // The kit holds the name in the ammunition's file, where the list gives the files
        let offered = Catalogue::find(list, weapon).is_some_and(|i| i.ammo.iter().any(|f| f.eq_ignore_ascii_case(wanted) || cat.ammo_file(f).is_some_and(|a| a.name.eq_ignore_ascii_case(wanted))));
        if !none(wanted) && !offered {
            return Err(format!("this game has no ammunition \"{wanted}\" for the {what}"));
        }
    }
    Ok(m)
}

/// How many other men of `team` there are than member `from`
pub fn others_on_team(members: &[Member], from: usize, team: i32) -> usize {
    members.iter().enumerate().filter(|(k, m)| *k != from && m.team == team).count()
}

/// How many other men the roster has than member `from` (to eight)
pub fn others_on_roster(members: &[Member], from: usize) -> usize {
    members.iter().take(kit_page::ROSTER_MOST).enumerate().filter(|(k, _)| *k != from).count()
}

/// Give one part of member `from`'s kit to every other man of `team`; how many got it
pub fn give_to_team(members: &mut [Member], from: usize, team: i32, part: Part) -> usize {
    let Some(src) = members.get(from).cloned() else { return 0 };
    let mut n = 0;
    for (k, m) in members.iter_mut().enumerate() {
        if k != from && m.team == team {
            kit_page::copy_part(m, &src, part);
            n += 1;
        }
    }
    n
}

/// Give one part of member `from`'s kit to the whole roster (the game's assign-to-all); how many others got it
pub fn give_to_roster(members: &mut [Member], from: usize, part: Part) -> usize {
    kit_page::assign_to_all(members, from, part);
    others_on_roster(members, from)
}

/// Who a give reached: the men whose slot took it, and the men it was meant for whose slot could not
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub to: Vec<usize>,
    pub skipped: Vec<usize>,
}

/// Whether a slot (0 primary .. 4 uniform) can take `file`: the game's list for that slot has it (the empty weapon
/// and the empty item always)
pub fn slot_takes(cat: &Catalogue, slot: usize, file: &str) -> bool {
    let (list, empty) = match slot {
        0 => (&cat.primary, "none.wpn"),
        1 => (&cat.secondary, "none.wpn"),
        2 | 3 => (&cat.special, "none.eq"),
        4 => (&cat.uniforms, ""),
        _ => return false,
    };
    (!empty.is_empty() && file.eq_ignore_ascii_case(empty)) || Catalogue::find(list, file).is_some()
}

/// Takes off man `m` each weapon and item the lists had (`old`) and now lack (`new`). A uniform stays on him, as a man
/// cannot go without one: the player chooses another. The name tokens of all that the lists now lack
pub fn drop_lost(m: &mut Member, old: &Catalogue, new: &Catalogue) -> Vec<String> {
    let mut gone = Vec::new();
    for slot in 0..Part::SLOTS.len() {
        let file = file_of(m, slot);
        if is_empty_file(&file) || !slot_takes(old, slot, &file) || slot_takes(new, slot, &file) {
            continue;
        }
        let list = [&old.primary, &old.secondary, &old.special, &old.special, &old.uniforms][slot];
        gone.push(Catalogue::find(list, &file).map_or(file, |i| i.token.clone()));
        match slot {
            0 | 1 => drop(give_file(std::slice::from_mut(m), &[0], slot, "none.wpn", new)),
            2 | 3 => drop(give_file(std::slice::from_mut(m), &[0], slot, "none.eq", new)),
            _ => {}
        }
    }
    gone
}

/// What a man has in a slot (0 primary .. 4 uniform), as its file
pub fn file_of(m: &Member, slot: usize) -> String {
    match slot {
        0 | 1 => m.weapons.get(slot).cloned().unwrap_or_else(|| "none.wpn".to_string()),
        2 | 3 => m.equipment.get(slot - 1).map_or_else(|| "none.eq".to_string(), |e| e.0.clone()),
        _ => m.equipment.first().map(|e| e.0.clone()).unwrap_or_default(),
    }
}

/// Gives one part of member `from`'s kit to the others of `team` (None: every team), checked: a man whose slot
/// cannot take what `from` has there is skipped and named
pub fn give_checked(members: &mut [Member], from: usize, team: Option<i32>, part: Part, cat: &Catalogue) -> Given {
    let to: Vec<usize> = (0..members.len()).filter(|&k| k != from && team.is_none_or(|t| members[k].team == t)).collect();
    give_part(members, from, &to, part, cat)
}

/// Gives one part of member `from`'s kit to the men `to` names, checked as `give_checked`; `from` among them has it
pub fn give_part(members: &mut [Member], from: usize, to: &[usize], part: Part, cat: &Catalogue) -> Given {
    let Some(src) = members.get(from).map(whole_kit) else { return Given::default() };
    let slots: Vec<usize> = match part {
        Part::All => (0..5).collect(),
        p => Part::SLOTS.iter().position(|q| *q == p).into_iter().collect(),
    };
    let fits = slots.iter().all(|&s| {
        let f = file_of(&src, s);
        slot_takes(cat, s, &f) || (s == 4 && is_empty_file(&f))
    });
    let mut g = Given::default();
    for &k in to {
        if k == from {
            g.to.push(k);
            continue;
        }
        let Some(m) = members.get_mut(k) else { continue };
        // Given to a copy of him and tidied as a choice is: he takes it only when he keeps all of it
        let mut after = m.clone();
        kit_page::copy_part(&mut after, &src, part);
        kit_page::tidy(&mut after);
        if fits && slots.iter().all(|&s| holds(&after, s, &file_of(&src, s))) {
            *m = after;
            g.to.push(k);
        } else {
            g.skipped.push(k);
        }
    }
    g
}

/// Gives `file` in `slot` to the men `to` names, checked as `give_checked`
pub fn give_file(members: &mut [Member], to: &[usize], slot: usize, file: &str, cat: &Catalogue) -> Given {
    let men: Vec<usize> = to.iter().copied().filter(|k| *k < members.len()).collect();
    let (Some(s), true) = (Part::SLOTS.get(slot).and_then(|p| p.slot()), slot_takes(cat, slot, file)) else {
        return Given { to: Vec::new(), skipped: men };
    };
    let rows = [kit_page::Choice { file: file.to_string(), ..kit_page::Choice::default() }];
    let mut g = Given::default();
    for &k in &men {
        // Given to a copy of him: the empty weapon or item empties the slot whether or not the list names it; he takes
        // it only when the choice and its tidy-up leave it on him
        let mut after = members[k].clone();
        match slot {
            0 | 1 if is_empty_file(file) => {
                after = whole_kit(&after);
                (after.weapons[slot], after.magazines[slot], after.ammo[slot]) = ("none.wpn".to_string(), 0, String::new());
                kit_page::tidy(&mut after);
            }
            2 | 3 if is_empty_file(file) => {
                after = whole_kit(&after);
                after.equipment[slot - 1] = ("none.eq".to_string(), 1);
            }
            _ => kit_page::assign(&mut after, cat, s, 0, &rows),
        }
        if holds(&after, slot, file) {
            members[k] = after;
            g.to.push(k);
        } else {
            g.skipped.push(k);
        }
    }
    g
}

/// What AUTO KIT did: how many men's kits changed, the default kit files it could not use (missing or not whole), and
/// the men whose slots could not take what they were given (named in the note)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoKitDone {
    pub changed: usize,
    pub missing: Vec<String>,
    pub refused: Vec<usize>,
}

/// Whether a default kit file is whole: the member block's head, both weapon lines (each with its magazines, and its
/// ammunition when the label has a plus), the uniform's folder with as many models as it says, and as many items, each
/// with its quantity, as it says
pub fn kit_file_whole(text: &str) -> bool {
    fn whole(w: &[String]) -> Option<()> {
        let mut at = w.iter().position(|t| t.starts_with("Primary")).filter(|at| *at >= 4)?;
        for label in ["Primary", "Secondary"] {
            let l = w.get(at).filter(|l| l.starts_with(label))?;
            w.get(at + 1)?;
            w.get(at + 2)?.parse::<u32>().ok()?;
            at += 3;
            if l.ends_with('+') {
                w.get(at)?;
                at += 1;
            }
        }
        w.get(at)?;
        let models: usize = w.get(at + 1)?.parse().ok()?;
        let gear = at + 2 + models;
        w.get(gear.checked_sub(1)?)?;
        let items: usize = w.get(gear)?.parse().ok()?;
        for k in 0..items {
            w.get(gear + 1 + 2 * k)?;
            w.get(gear + 2 + 2 * k)?.parse::<u32>().ok()?;
        }
        Some(())
    }
    whole(&kit_page::words(text)).is_some()
}

/// The slots' words in a refusal
const SLOT_NAMES: [&str; 5] = ["primary weapon", "secondary weapon", "first item", "second item", "uniform"];

/// Whether a kit's file is the empty weapon or item (or no file)
fn is_empty_file(f: &str) -> bool {
    f.is_empty() || f.to_ascii_lowercase().starts_with("none.") || f.eq_ignore_ascii_case("none")
}

/// A man's kit with both weapons and all three of uniform and items, a missing one empty: what a whole-kit copy gives
fn whole_kit(m: &Member) -> Member {
    let mut k = m.clone();
    for (n, _) in [(0, ()), (1, ())] {
        if k.weapons.len() <= n {
            k.weapons.push("none.wpn".to_string());
        }
        if k.magazines.len() <= n {
            k.magazines.push(0);
        }
        if k.ammo.len() <= n {
            k.ammo.push(String::new());
        }
    }
    while k.equipment.len() < 3 {
        k.equipment.push(("none.eq".to_string(), 1));
    }
    k
}

/// Whether member `m` holds `file` in `slot`, as a give or a copy left him
fn holds(m: &Member, slot: usize, file: &str) -> bool {
    let has = file_of(m, slot);
    has.eq_ignore_ascii_case(file) || (is_empty_file(&has) && is_empty_file(file))
}

/// Member `from`'s whole kit put on a copy of `to`, checked: every weapon and item of his must be one its slot's list
/// holds; the new member, or why not
pub fn copy_kit_checked(to: &Member, from: &Member, cat: &Catalogue) -> Result<Member, String> {
    let src = whole_kit(from);
    for (s, what) in SLOT_NAMES.iter().enumerate() {
        let f = file_of(&src, s);
        if !(is_empty_file(&f) || slot_takes(cat, s, &f)) {
            return Err(format!("this game's {what} list has no \"{f}\""));
        }
    }
    let mut m = to.clone();
    kit_page::copy_part(&mut m, &src, Part::All);
    kit_page::tidy(&mut m);
    match (0..SLOT_NAMES.len()).find(|&s| !holds(&m, s, &file_of(&src, s))) {
        Some(s) => Err(format!("his {} cannot be kept with the rest", SLOT_NAMES[s])),
        None => Ok(m),
    }
}

/// AUTO KIT's three ways (par+: auto_kit)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoKit {
    /// Every man as the mission's plan file has him; a man the plan does not hold keeps his
    FromPlan,
    /// Every man the game's default kit of his specialty (`roster_page::default_kit_for`)
    BySpecialty,
    /// The man `from`'s whole kit to every other man
    CopyToAll,
}

/// AUTO KIT over the roster: how many men's kits changed, and the default kit files `read_kit` could not give (a man
/// whose file is missing keeps his kit). `plan_men` the mission plan's own men, `source` where the default kits come
/// from, `specialty_of` a member's specialty, `from` the man CopyToAll copies, `read_kit` a kit file's text by its name
#[allow(clippy::too_many_arguments)]
pub fn auto_kit(mode: AutoKit, plan_men: &[Member], roster: &mut crate::plan::Plan, source: &crate::shell::roster_page::KitSource, specialty_of: impl Fn(&Member) -> String, from: Option<usize>, cat: &Catalogue, read_kit: &dyn Fn(&str) -> Option<String>) -> AutoKitDone {
    let before = roster.members.clone();
    let mut missing: Vec<String> = Vec::new();
    let mut refused: Vec<usize> = Vec::new();
    match mode {
        AutoKit::FromPlan => {
            for m in roster.members.iter_mut() {
                // The plan's man whole: a weapon or item his record leaves out is none
                if let Some(p) = plan_men.iter().find(|p| !p.actor.is_empty() && p.actor.eq_ignore_ascii_case(&m.actor)) {
                    kit_page::copy_part(m, &whole_kit(p), Part::All);
                }
            }
        }
        AutoKit::BySpecialty => {
            for m in roster.members.iter_mut() {
                let file = crate::shell::roster_page::default_kit_for(source, &specialty_of(m));
                // The kit read over a copy of him: only its weapons, items and uniform are his
                let mut kit = m.clone();
                match read_kit(&file) {
                    // Only a whole file: one cut short would empty the slots it does not reach
                    Some(text) if kit_file_whole(&text) && kit_page::apply_kit_file(&mut kit, &text, cat) => kit_page::copy_part(m, &kit, Part::All),
                    _ => {
                        if !missing.contains(&file) {
                            missing.push(file);
                        }
                    }
                }
            }
        }
        AutoKit::CopyToAll => {
            if let Some(from) = from {
                refused = give_checked(&mut roster.members, from, None, Part::All, cat).skipped;
            }
        }
    }
    let changed = roster.members.iter().zip(&before).filter(|(a, b)| a != b).count();
    AutoKitDone { changed, missing, refused }
}

/// The weapon slot a part belongs to: 0 primary, 1 secondary
pub fn weapon_of(part: Part) -> Option<usize> {
    match part {
        Part::Primary => Some(0),
        Part::Secondary => Some(1),
        _ => None,
    }
}

#[cfg(test)]
pub(in crate::launcher) mod tests {
    use super::*;
    use crate::datapath::DataPath;

    const WPN: &str = "ST_EQP_X\r\n\"pw_x_inv.rsb\"\r\n\"act_inv_rifle.rsb\"\r\n30\r\n750\r\n1\t1\t0\t1\r\n";

    fn entry(file: &str, class: &str, name: &str, mag: u32, rate: u32, sd: bool, ammo: &[&str], count: u32) -> GearEntry {
        GearEntry {
            item: Item { file: file.to_string(), count, ..Item::default() },
            class: class.to_string(),
            name: name.to_string(),
            weapon: Some(Weapon { magazine: mag, rate, suppressed: sd, modes: crate::weapon::Modes { safety: false, single: true, burst: false, auto: true }, ..test_weapon() }),
            ammo: ammo.iter().map(|a| a.to_string()).collect(),
        }
    }

    fn test_weapon() -> Weapon {
        Weapon {
            id: String::new(), file: String::new(), magazine: 0, rate: 0, modes: Default::default(), burst_sound: None, auto_sound: None, end_sound: None, mag_sound: None,
            reticle: String::new(), model: String::new(), muzzle: [0.0; 3], sound: None, shell_sound: None, class: String::new(), reload_class: String::new(), hold: String::new(),
            ammo: None, chosen: None, shells: None, pellets: 1, pellet_spread: 0.0, gun: None, flash_scale: 0.0, zooms: Vec::new(), suppressed: false, encumbrance: 0, launch: None,
        }
    }

    fn words_of(names: &[&str]) -> Vec<(String, String)> {
        ammo_words(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>())
    }

    fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
        p.iter().map(|(c, k)| (c.to_string(), k.to_string())).collect()
    }

    #[test]
    fn an_ammunitions_words_are_its_calibre_and_kind() {
        assert_eq!(words_of(&["9x19mm (FMJ)", "9x19mm (JHP)"]), pairs(&[("9x19mm", "FMJ"), ("9x19mm", "JHP")]));
        assert_eq!(words_of(&["9x19mm (FMJ)"]), pairs(&[("9x19mm", "FMJ")]));
        // No parentheses: the leading words all share are the calibre
        assert_eq!(words_of(&["12-ga. 00 Buckshot", "12-ga. Rubber Baton", "12-ga. Slug"]), pairs(&[("12-ga.", "00 Buckshot"), ("12-ga.", "Rubber Baton"), ("12-ga.", "Slug")]));
        // Nothing shared, or a kind left empty (one kind, or one name the start of another): whole names
        assert_eq!(words_of(&["Slug", "Buckshot"]), pairs(&[("", "Slug"), ("", "Buckshot")]));
        assert_eq!(words_of(&["12-ga. Slug"]), pairs(&[("", "12-ga. Slug")]));
        assert_eq!(words_of(&["40mm HE", "40mm HE Long"]), pairs(&[("", "40mm HE"), ("", "40mm HE Long")]));
        assert_eq!(words_of(&[]), Vec::<(String, String)>::new());
    }

    #[test]
    fn the_compare_names_a_shotguns_kinds() {
        let e = entry("sg.wpn", "c", "SG", 7, 1, false, &["12-ga. 00 Buckshot", "12-ga. Slug"], 5);
        let side = Side::of(&e, None);
        assert_eq!((side.kinds.clone(), side.calibre.as_str()), (vec!["00 Buckshot".to_string(), "Slug".to_string()], "12-ga."));
    }

    /// An install's kit with ammunition files: an SMG and a second one of 9mm (FMJ, JHP), a shotgun of three shells,
    /// a gun of one kind, a .45 pistol (FMJ, JHP) and a 9mm pistol of one kind
    pub(in crate::launcher) fn ammo_install(root: &std::path::Path) -> (DataPath, Catalogue) {
        let kit = root.join("data/kit");
        std::fs::create_dir_all(&kit).unwrap();
        let ammo = [("9fmj", "9x19mm(FMJ)"), ("9jhp", "9x19mm(JHP)"), ("buck", "12-ga. 00 Buckshot"), ("baton", "12-ga. Rubber Baton"), ("slug", "12-ga. Slug"), ("45fmj", ".45 ACP (FMJ)"), ("45jhp", ".45 ACP (JHP)")];
        for (f, name) in ammo {
            std::fs::write(kit.join(format!("{f}.amo")), format!("RSS_AMMO\r\n\"{f}.bmp\"\r\n\"{name}\"\r\n")).unwrap();
        }
        let list = |file: &str, guns: &[(&str, u32, &[&str])]| {
            let mut itm = format!("{}\n", guns.len());
            for (f, mags, kinds) in guns {
                let amo: Vec<String> = kinds.iter().map(|k| format!("\"{k}.amo\"")).collect();
                itm += &format!("\"{f}\" \"{f}.txt\" \"pic\" 1 \"{f}.wpn\" {mags} 0 {} {}\n", amo.len(), amo.join(" "));
                std::fs::write(kit.join(format!("{f}.wpn")), format!("ST\r\n\"x.rsb\"\r\n\"act_inv_assault.rsb\"\r\n30\r\n600\r\n")).unwrap();
            }
            std::fs::write(kit.join(file), itm).unwrap();
        };
        list("primary.itm", &[("smg", 5, &["9fmj", "9jhp"]), ("smg2", 4, &["9fmj", "9jhp"]), ("sg", 6, &["buck", "baton", "slug"]), ("one", 3, &["9fmj"])]);
        list("secondary.itm", &[("p45", 3, &["45fmj", "45jhp"]), ("p9", 2, &["9fmj"])]);
        let dp = DataPath::plain(root);
        let cat = Catalogue::load(&dp);
        (dp, cat)
    }

    fn armed(primary: &str, kind: &str, secondary: &str, kind2: &str) -> Member {
        Member { weapons: vec![primary.to_string(), secondary.to_string()], magazines: vec![9, 8], ammo: vec![kind.to_string(), kind2.to_string()], ..Member::default() }
    }

    #[test]
    fn a_kind_is_set_by_its_row_and_leaves_the_magazines_and_the_other_gun() {
        let d = tempfile::tempdir().unwrap();
        let (_dp, cat) = ammo_install(d.path());
        let t = Tables::default();
        let mut m = armed("smg.wpn", "9x19mm(FMJ)", "p45.wpn", ".45 ACP (FMJ)");
        let k = kinds(&m, 0, &cat, &t);
        assert_eq!(k.iter().map(|k| (k.calibre.as_str(), k.word.as_str())).collect::<Vec<_>>(), [("9x19mm", "FMJ"), ("9x19mm", "JHP")]);
        assert_eq!(kind_of(&m, 0, &k), Some(0));
        assert!(set_kind(&mut m, 0, 1, &cat, &t));
        assert_eq!((m.ammo[0].as_str(), m.ammo[1].as_str(), m.magazines.clone()), ("9x19mm(JHP)", ".45 ACP (FMJ)", vec![9, 8]));
        assert!(set_kind_word(&mut m, 1, "jhp", &cat, &t), "the word in any case");
        assert_eq!(m.ammo[1], ".45 ACP (JHP)");
        assert!(!set_kind_word(&mut m, 0, "Slug", &cat, &t));
        assert_eq!(m.ammo[0], "9x19mm(JHP)");
        // A plan's kind the weapon does not take, and no weapon
        let odd = armed("sg.wpn", "9x19mm(JHP)", "none.wpn", "");
        assert_eq!(kind_of(&odd, 0, &kinds(&odd, 0, &cat, &t)), None);
        assert!(kinds(&odd, 1, &cat, &t).is_empty());
    }

    #[test]
    fn a_man_takes_a_kinds_word_only_in_the_weapon_he_has() {
        let d = tempfile::tempdir().unwrap();
        let (_dp, cat) = ammo_install(d.path());
        let t = Tables::default();
        let mut men = vec![armed("smg.wpn", "9x19mm(FMJ)", "p45.wpn", ".45 ACP (FMJ)"), armed("sg.wpn", "12-ga. Slug", "p9.wpn", "9x19mm(FMJ)"), armed("none.wpn", "", "none.wpn", "")];
        assert_eq!(give_kind(&mut men, &[0, 1, 2, 9], 1, "JHP", &cat, &t), [0]);
        assert_eq!(men[0].ammo[1], ".45 ACP (JHP)");
        assert_eq!(men[1].ammo[1], "9x19mm(FMJ)", "his gun does not take it");
        assert_eq!((men[2].weapons[1].as_str(), men[2].ammo[1].as_str()), ("none.wpn", ""));
    }

    fn chart(records: &[(&str, u8, f32, f32)]) -> Vec<u8> {
        let mut text = String::from("BeginList\n");
        for (name, quiet, door, kill) in records {
            // door, then kill and stun energy, their ranges, the losses, and the chest under standard and heavy armour
            text += &format!("{name} {quiet} 0\n{door}\n{kill} 476\n250 250\n0.01 1.0 0.4\n0.02 2.0\nBeginList\n\"standard armor\"\nBeginList\nchest 0.76 0\nEndList\n\"heavy armor\"\nBeginList\nchest 1 0\nEndList\nEndList\n");
        }
        // Each chart needs a row
        text += "EndList\nBeginChart\n1 1000\nBeginList\nhead\nBeginList\n\"no effect\" 1 100\nEndList\nEndList\nEndChart\n";
        text += "BeginChart\n10 100\n0\nBeginList\nhead\nBeginList\nwounded 1 50\ndead 51 100\nEndList\nEndList\nEndChart\n";
        text.into_bytes()
    }

    #[test]
    fn the_kinds_table_reads_each_kinds_record_by_name_and_suppressor() {
        let g = crate::gfcm::layered(&[chart(&[("A", 0, 0.26, 204.0), ("B", 0, 3.0, 544.0), ("A", 1, 0.5, 90.0)])]).unwrap();
        let names = vec!["A".to_string(), "B".to_string()];
        let t = kind_table(&names, false, false, None, Some(&g));
        assert_eq!(t.iter().map(|r| r.0).collect::<Vec<_>>(), ["KILL ENERGY", "STUN ENERGY", "KILL RANGE", "STANDARD ARMOR TAKES", "HEAVY ARMOR TAKES", "DOORS TAKE"]);
        let column = |k: usize| t.iter().map(|r| r.1[k].as_str()).collect::<Vec<_>>();
        assert_eq!(column(0), ["204", "476", "250 m", "76%", "100%", "x 0.26"]);
        assert_eq!(column(1), ["544", "476", "250 m", "76%", "100%", "x 3"]);
        let quiet = kind_table(&names, true, false, None, Some(&g));
        assert_eq!((quiet[0].1[0].as_str(), quiet[0].1[1].as_str()), ("90", "-"), "the suppressed record, and none for B");
        assert!(kind_table(&names, false, false, None, None).iter().all(|r| r.1 == ["-", "-"]));
        // PELLETS only where a kind fires more than one
        let shells = [("A".to_string(), 9), ("B".to_string(), 1)];
        let t = kind_table(&names, false, false, Some(&shells), Some(&g));
        assert_eq!((t[0].0, t[0].1.clone()), ("PELLETS", vec!["9".to_string(), "1".to_string()]));
        let single = [("A".to_string(), 1)];
        assert_eq!(kind_table(&names, false, false, Some(&single), Some(&g))[0].0, "KILL ENERGY");
    }

    #[test]
    fn under_modern_handling_a_quiet_rifle_kind_shows_what_the_loud_one_does() {
        let g = crate::gfcm::layered(&[chart(&[("9xSS(A)", 1, 0.5, 90.0), ("9x(A)", 0, 0.26, 900.0)])]).unwrap();
        let names = ["9xSS(A)".to_string()];
        assert_eq!(kind_table(&names, true, false, None, Some(&g))[0].1, ["90"]);
        assert_eq!(kind_table(&names, true, true, None, Some(&g))[0].1, ["900"]);
    }

    #[test]
    fn a_narrow_table_puts_the_labels_over_the_values() {
        assert!(!kinds_stacked(536.0, 148.0, 60.0, 3), "1600x900");
        assert!(kinds_stacked(201.0, 110.0, 50.0, 3), "1024x640");
    }

    #[test]
    fn a_mods_chart_counts_in_the_kinds_table() {
        let (game, over) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (d, kill) in [(&game, 204.0), (&over, 999.0)] {
            std::fs::create_dir_all(d.path().join("data/kit")).unwrap();
            std::fs::write(d.path().join("data/kit/gfcm.txt"), chart(&[("A", 0, 0.26, kill)])).unwrap();
        }
        let g = read_chart(&[over.path().join("data"), game.path().join("data")]).unwrap();
        assert_eq!(kind_table(&["A".to_string()], false, false, None, Some(&g))[0].1, ["999"]);
    }

    #[test]
    fn three_columns_show_his_kind_the_ringed_one_and_the_next() {
        assert_eq!(kind_columns(2, Some(0), None), [0, 1]);
        assert_eq!(kind_columns(5, Some(0), None), [0, 1, 2]);
        assert_eq!(kind_columns(5, Some(4), None), [0, 1, 4], "his and the next two, round the end");
        assert_eq!(kind_columns(5, Some(1), Some(4)), [0, 1, 4]);
        assert_eq!(kind_columns(5, Some(2), Some(2)), [2, 3, 4]);
        assert_eq!(kind_columns(4, None, None), [0, 1, 2]);
        assert_eq!(kind_columns(0, None, None), Vec::<usize>::new());
    }

    #[test]
    fn a_weapon_tiles_line_is_its_rounds_and_rate_in_body_words() {
        // gear-weapons-hover.png [M]: "30 rds  800 rpm" under the name
        let w = Weapon { magazine: 30, rate: 800, ..test_weapon() };
        assert_eq!(rounds_text(&w), "30 rds");
        assert_eq!(rate_text(&w), "800 rpm");
        assert_eq!(rate_text(&Weapon { rate: 1, ..test_weapon() }), "single");
    }

    #[test]
    fn the_slot_icon_is_the_third_line() {
        assert_eq!(slot_icon(WPN).as_deref(), Some("act_inv_rifle"));
        assert_eq!(slot_icon("a\n\"b.rsb\"\n\"ACT_INV_MG.RSB\"\n").as_deref(), Some("act_inv_mg"));
        assert_eq!(slot_icon("a\n"), None);
    }

    #[test]
    fn the_games_icons_have_english_words_and_a_mods_icon_its_stem() {
        assert_eq!(class_word("act_inv_assault"), "SMG");
        assert_eq!(class_word("act_inv_rifle"), "RIFLE");
        assert_eq!(class_word("act_inv_shotgun"), "SHOTGUN");
        assert_eq!(class_word("act_inv_sniper"), "SNIPER");
        assert_eq!(class_word("act_inv_mg"), "MG");
        assert_eq!(class_word("act_inv_secondary"), "SECONDARY");
        assert_eq!(class_word("act_inv_grenade_launcher"), "GRENADE LAUNCHER");
        assert_eq!(class_word("mod_icon"), "MOD ICON");
    }

    /// A data path of two layers: the mod's list adds a weapon and replaces one of the game's
    #[test]
    fn the_classes_are_read_over_a_two_layer_catalogue() {
        let tmp = tempfile::tempdir().unwrap();
        let (base, over) = (tmp.path().join("base"), tmp.path().join("mod"));
        for (dir, list) in [(&base, ["pw_a.wpn", "pw_b.wpn"].as_slice()), (&over, ["pw_b.wpn", "pw_c.wpn"].as_slice())] {
            std::fs::create_dir_all(dir.join("kit")).unwrap();
            let mut itm = format!("{}\n", list.len());
            for f in list {
                itm += &format!("\"TOK_{f}\" \"{f}.txt\" \"pic\" 1 \"{f}\" 4 0 0\n");
            }
            std::fs::write(dir.join("kit/primary.itm"), itm).unwrap();
        }
        // pw_a is an SMG, pw_b a rifle in the game's layer but the mod's copy is a sniper, pw_c a sniper
        let wpn = |icon: &str| format!("ST\r\n\"x.rsb\"\r\n\"{icon}.rsb\"\r\n30\r\n600\r\n");
        std::fs::write(base.join("kit/pw_a.wpn"), wpn("act_inv_assault")).unwrap();
        std::fs::write(base.join("kit/pw_b.wpn"), wpn("act_inv_rifle")).unwrap();
        std::fs::write(over.join("kit/pw_b.wpn"), wpn("act_inv_sniper")).unwrap();
        std::fs::write(over.join("kit/pw_c.wpn"), wpn("act_inv_sniper")).unwrap();
        let dp = DataPath::from_parts(vec![over, base], vec!["mod".to_string()], tmp.path().to_path_buf());
        let cat = Catalogue::load(&dp);
        let tables = Tables::default();
        let entries = load_entries(&cat, &tables, &cat.primary);
        let classes: Vec<(&str, &str)> = entries.iter().map(|e| (e.item.file.as_str(), e.class.as_str())).collect();
        assert_eq!(classes, [("pw_a.wpn", "act_inv_assault"), ("pw_b.wpn", "act_inv_sniper"), ("pw_c.wpn", "act_inv_sniper")]);
        let tabs = class_tabs(&entries);
        assert_eq!(tabs, [
            ClassTab { icon: "act_inv_assault".to_string(), word: "SMG".to_string(), count: 1 },
            ClassTab { icon: "act_inv_sniper".to_string(), word: "SNIPER".to_string(), count: 2 },
        ]);
    }

    /// A mod gives some machine guns and sniper rifles the assault rifles' icon: how the gun is held says what it is
    #[test]
    fn a_machine_gun_with_a_rifles_icon_is_listed_with_the_machine_guns() {
        let gun = |class: &str, hold: &str, zooms: &[f32]| Weapon { class: class.to_string(), reload_class: "subgun".to_string(), hold: hold.to_string(), zooms: zooms.to_vec(), ..test_weapon() };
        let listed = |icon: &str, w: &Weapon| listed_class(icon.to_string(), Some(w));
        let machine_gun = gun("long arm", "sniper", &[1.25]);
        assert_eq!(listed("act_inv_rifle", &machine_gun), "act_inv_mg");
        assert_eq!(listed("act_inv_rifle", &gun("sniper", "sniper", &[10.0])), "act_inv_sniper");
        // A rifle on a bipod with a sniper's scope of two powers is no machine gun
        assert_eq!(listed("act_inv_rifle", &gun("long arm", "sniper", &[1.5, 6.0])), "act_inv_rifle");
        assert_eq!(listed("act_inv_rifle", &gun("long arm", "long arm", &[1.25])), "act_inv_rifle");
        // Every other icon stands
        assert_eq!(listed("act_inv_mg", &gun("sniper", "sniper", &[1.5])), "act_inv_mg");
        assert_eq!(listed("act_inv_sniper", &machine_gun), "act_inv_sniper");
        assert_eq!(listed_class("act_inv_rifle".to_string(), None), "act_inv_rifle");
    }

    #[test]
    fn an_entry_with_no_weapon_file_is_in_no_class_but_is_listed() {
        let mut none = entry("none.wpn", "", "EMPTY", 0, 0, false, &[], 0);
        none.weapon = None;
        let all = [entry("a", "act_inv_mg", "A", 100, 700, false, &[], 2), none];
        assert_eq!(class_tabs(&all).len(), 1);
        assert_eq!(visible(&all, None, GearSort::ListOrder, None, false, None), [0, 1]);
        assert_eq!(visible(&all, Some("act_inv_mg"), GearSort::ListOrder, None, false, None), [0]);
    }

    #[test]
    fn the_picker_sorts_by_list_magazine_rate_and_name() {
        let all = [
            entry("a", "c", "Zeta", 30, 800, false, &[], 0),
            entry("b", "c", "alpha", 50, 600, false, &[], 0),
            entry("c", "c", "Mid", 30, 975, false, &[], 0),
        ];
        assert_eq!(visible(&all, None, GearSort::ListOrder, None, false, None), [0, 1, 2]);
        assert_eq!(visible(&all, None, GearSort::Magazine, None, false, None), [1, 0, 2]);
        assert_eq!(visible(&all, None, GearSort::Rate, None, false, None), [2, 0, 1]);
        assert_eq!(visible(&all, None, GearSort::Name, None, false, None), [1, 2, 0]);
    }

    #[test]
    fn calibre_suppressed_and_favourites_filter_the_tiles() {
        let all = [
            entry("mp5.wpn", "c", "MP5", 30, 800, false, &["10mm Auto (FMJ)", "10mm Auto (JHP)"], 0),
            entry("mp5sd.wpn", "c", "MP5SD", 30, 700, true, &["9x19mm (FMJ)"], 0),
            entry("p90.wpn", "c", "P90", 50, 975, false, &["5.7x28mm (FMJ)", "9x19mm (JHP)"], 0),
            entry("p90sd.wpn", "d", "P90 SD", 50, 975, true, &["5.7x28mm (FMJ)"], 0),
        ];
        assert_eq!(calibres(&all), ["10mm Auto", "9x19mm", "5.7x28mm"], "each once, in the list's order");
        assert_eq!(visible(&all, None, GearSort::ListOrder, Some("9x19mm"), false, None), [1, 2], "any of its rounds");
        assert_eq!(visible(&all, None, GearSort::ListOrder, None, true, None), [1, 3]);
        assert_eq!(visible(&all, Some("c"), GearSort::ListOrder, Some("5.7x28mm"), true, None), Vec::<usize>::new());
        let starred = |f: &str| f == "p90.wpn" || f == "mp5sd.wpn";
        assert_eq!(visible(&all, None, GearSort::ListOrder, None, false, Some(&starred)), [1, 2]);
        assert_eq!(visible(&all, None, GearSort::Rate, Some("5.7x28mm"), false, Some(&starred)), [2]);
    }

    #[test]
    fn class_tabs_carry_counts() {
        let mut none = entry("none.wpn", "", "EMPTY", 0, 0, false, &[], 0);
        none.weapon = None;
        let all = [none, entry("a", "act_inv_assault", "A", 30, 800, false, &[], 0), entry("b", "act_inv_rifle", "B", 30, 700, false, &[], 0), entry("c", "act_inv_assault", "C", 30, 600, false, &[], 0)];
        assert_eq!(tab_rows(&all), [("ALL".to_string(), 4), ("SMG".to_string(), 2), ("RIFLE".to_string(), 1)], "ALL counts every tile, the empty one too");
    }

    #[test]
    fn ammunition_splits_into_calibre_and_kind() {
        assert_eq!(split_ammo("10mm Auto (FMJ)"), ("10mm Auto".to_string(), "FMJ".to_string()));
        assert_eq!(split_ammo(".45 ACP (JHP)"), (".45 ACP".to_string(), "JHP".to_string()));
        assert_eq!(split_ammo("12 Gauge"), ("12 Gauge".to_string(), String::new()));
    }

    #[test]
    fn the_compare_has_the_seven_rows_with_signed_differences() {
        let a = Side::of(&entry("a", "c", "MP5/10", 30, 800, false, &["10mm Auto (FMJ)", "10mm Auto (JHP)"], 5), Some(5));
        let b = Side::of(&entry("b", "c", "P90", 50, 975, true, &["5.7x28mm (FMJ)"], 3), None);
        let rows = compare_rows(&a, &b);
        let labels: Vec<&str> = rows.iter().map(|r| r.label).collect();
        assert_eq!(labels, ["MAGAZINE", "RATE OF FIRE", "SPARE MAGAZINES", "FIRE MODES", "AMMUNITION", "CALIBRE", "SUPPRESSED"]);
        assert_eq!((rows[0].a.as_str(), rows[0].b.as_str(), rows[0].diff), ("30", "50", Some(20)));
        assert_eq!(rows[1].diff, Some(175));
        assert_eq!(rows[2].diff, Some(-2));
        assert_eq!(rows[3].modes, Some(([true, false, true], [true, false, true])));
        assert_eq!(rows[4].a, "FMJ / JHP");
        assert_eq!(rows[5].a, "10mm Auto");
        assert_eq!((rows[6].a.as_str(), rows[6].b.as_str()), ("NO", "YES"));
    }

    #[test]
    fn a_gun_that_fires_singly_says_so_and_has_no_rate_difference() {
        let a = Side::of(&entry("a", "c", "PSG1", 5, 1, false, &[], 4), None);
        let b = Side::of(&entry("b", "c", "MP5", 30, 800, false, &[], 4), None);
        let rows = compare_rows(&a, &b);
        assert_eq!(rows[1].a, "SINGLE");
        assert_eq!(rows[1].diff, None);
        let w = a.rate.map(|r| r <= 1);
        assert_eq!(w, Some(true));
    }

    #[test]
    fn the_uniform_tiles_follow_the_tab_the_pattern_and_the_favourites() {
        let u = |f: &str| Item { file: f.to_string(), ..Item::default() };
        let list = vec![u("light_grey.eq"), u("medium_grey.eq"), u("heavy_grey.eq"), u("light_black.eq"), u("medium_black.eq"), u("biosuit.eq"), u("Medium_tan.eq")];
        let names: Vec<String> = ["Grey Light", "Grey Medium", "Grey Heavy", "Black Light", "Black Medium", "Hazmat", "Tan Medium"].iter().map(|s| s.to_string()).collect();
        assert_eq!(uniform_visible(&list, &names, None, None, None, GearSort::ListOrder), vec![0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(uniform_visible(&list, &names, Some("MEDIUM"), None, None, GearSort::ListOrder), vec![1, 4, 6], "the tab's word in any case");
        assert_eq!(uniform_visible(&list, &names, None, Some("Grey"), None, GearSort::ListOrder), vec![0, 1, 2]);
        assert_eq!(uniform_visible(&list, &names, Some("LIGHT"), Some("Black"), None, GearSort::ListOrder), vec![3]);
        let starred = |n: &str| n == "Black Medium" || n == "Grey Light";
        assert_eq!(uniform_visible(&list, &names, None, None, Some(&starred), GearSort::ListOrder), vec![0, 4]);
        assert_eq!(uniform_visible(&list, &names, Some("medium"), None, None, GearSort::Name), vec![4, 1, 6], "by name, A to Z");
        assert_eq!(uniform_visible(&list, &names, None, None, None, GearSort::Magazine), vec![0, 1, 2, 3, 4, 5, 6], "a weapon's sort keeps the list's order");
    }

    fn men() -> Vec<Member> {
        let m = |team: i32, primary: &str| Member { team, weapons: vec![primary.to_string(), "none.wpn".to_string()], magazines: vec![5, 0], ammo: vec!["x".to_string(), String::new()], ..Member::default() };
        vec![m(0, "pw_a.wpn"), m(0, "pw_b.wpn"), m(1, "pw_c.wpn"), m(0, "pw_d.wpn")]
    }

    #[test]
    fn a_part_goes_to_the_others_of_one_team_only() {
        let mut men = men();
        assert_eq!(others_on_team(&men, 0, 0), 2);
        assert_eq!(give_to_team(&mut men, 0, 0, Part::Primary), 2);
        assert_eq!(men[1].weapons[0], "pw_a.wpn");
        assert_eq!(men[3].weapons[0], "pw_a.wpn");
        assert_eq!(men[2].weapons[0], "pw_c.wpn", "another team keeps its own");
        assert_eq!(give_to_team(&mut men, 9, 0, Part::Primary), 0);
    }

    #[test]
    fn the_whole_roster_is_the_games_assign_to_all() {
        let mut men = men();
        assert_eq!(others_on_roster(&men, 2), 3);
        assert_eq!(give_to_roster(&mut men, 2, Part::Primary), 3);
        assert!(men.iter().all(|m| m.weapons[0] == "pw_c.wpn"));
    }

    fn cat() -> Catalogue {
        let item = |f: &str| Item { token: f.to_string(), file: f.to_string(), count: 1, ..Item::default() };
        Catalogue::of(
            vec![item("none.wpn"), item("pw_a.wpn"), item("pw_b.wpn"), item("pw_c.wpn"), item("pw_d.wpn")],
            vec![item("none.wpn"), item("sw_a.wpn")],
            vec![item("none.eq"), item("ex_frag.eq")],
            vec![item("uni.eq")],
        )
    }

    #[test]
    fn an_item_the_new_lists_lack_leaves_the_man_and_his_uniform_stays_on_him() {
        let item = |f: &str| Item { token: f.to_uppercase(), file: f.to_string(), count: 1, ..Item::default() };
        let old = Catalogue::of(vec![item("pw_a.wpn")], vec![item("sw_a.wpn")], vec![item("ex_frag.eq")], vec![item("uni.eq"), item("mod.eq")]);
        let new = Catalogue::of(vec![item("pw_a.wpn")], vec![], vec![], vec![item("uni.eq")]);
        // An item neither list ever had is the plan's own: it stays
        let mut m = Member { weapons: vec!["pw_a.wpn".into(), "sw_a.wpn".into()], magazines: vec![5, 3], ammo: vec![String::new(); 2], equipment: vec![("mod.eq".into(), 1), ("ex_frag.eq".into(), 3), ("own.eq".into(), 1)], ..Member::default() };
        assert_eq!(drop_lost(&mut m, &old, &new), ["SW_A.WPN", "EX_FRAG.EQ", "MOD.EQ"]);
        assert_eq!((0..5).map(|s| file_of(&m, s)).collect::<Vec<_>>(), ["pw_a.wpn", "none.wpn", "none.eq", "own.eq", "mod.eq"]);
        assert!(drop_lost(&mut m, &new, &new).is_empty());
    }

    /// A default kit file of the game's shape: the member block's head, the two weapons, the uniform's models, the items
    fn kit_file(primary: &str, item: &str) -> String {
        format!("\"TEAM MEMBER\"\n\"Assault\"\n\"NONE\"\n\"NONE\"\n\"Primary\" \"{primary}\" 5\n\"Secondary\" \"sw_a.wpn\" 3\n\"team_hrt\"\n1\n\"m_a\"\n3\n\"uni.eq\" 1\n\"{item}\" 3\n\"none.eq\" 1\n")
    }

    /// The roster: A Assault, B Sniper, C Recon, all with pw_a; the specialty is the member's kind word here
    fn squad() -> crate::plan::Plan {
        let m = |name: &str, spec: &str, team: i32| Member { name: format!("{name}, X"), actor: format!("{name}.act"), kind: spec.to_string(), team, weapons: vec!["pw_a.wpn".to_string(), "none.wpn".to_string()], magazines: vec![5, 0], ammo: vec![String::new(); 2], equipment: vec![("uni.eq".to_string(), 1), ("none.eq".to_string(), 1), ("none.eq".to_string(), 1)], ..Member::default() };
        crate::plan::Plan { members: vec![m("A", "Assault", 0), m("B", "Sniper", 0), m("C", "Recon", 1)], ..crate::plan::Plan::default() }
    }

    fn spec(m: &Member) -> String {
        m.kind.clone()
    }

    #[test]
    fn by_specialty_in_a_campaign_gives_the_records_kits() {
        use crate::shell::roster_page::KitSource;
        let cat = cat();
        let mut roster = squad();
        let kits = ["dk_recon01.kit", "dk_assault01.kit", "dk_demo01.kit", "dk_elec01.kit", "dk_sniper01.kit"].map(str::to_string);
        let read = |f: &str| match f {
            "dk_assault01.kit" => Some(kit_file("pw_b.wpn", "ex_frag.eq")),
            "dk_sniper01.kit" => Some(kit_file("pw_c.wpn", "none.eq")),
            "dk_recon01.kit" => Some(kit_file("pw_d.wpn", "none.eq")),
            _ => None,
        };
        let AutoKitDone { changed: n, missing, .. } = auto_kit(AutoKit::BySpecialty, &[], &mut roster, &KitSource::Campaign(kits), spec, None, &cat, &read);
        assert_eq!((n, missing), (3, Vec::<String>::new()));
        let got: Vec<&str> = roster.members.iter().map(|m| m.weapons[0].as_str()).collect();
        assert_eq!(got, ["pw_b.wpn", "pw_c.wpn", "pw_d.wpn"], "Assault the second kit, Sniper the fifth, Recon the first");
        assert_eq!(roster.members[0].equipment[1], ("ex_frag.eq".to_string(), 3));
        assert_eq!(roster.members[0].name, "A, X", "the man stays himself");
        assert_eq!(roster.members[0].kind, "Assault", "only his kit changes");
    }

    #[test]
    fn by_specialty_in_a_custom_hunt_gives_the_asl_kits() {
        use crate::shell::roster_page::KitSource;
        let cat = cat();
        let mut roster = squad();
        let asked = std::cell::RefCell::new(Vec::new());
        let read = |f: &str| {
            asked.borrow_mut().push(f.to_string());
            Some(kit_file("pw_b.wpn", "none.eq"))
        };
        let AutoKitDone { changed: n, .. } = auto_kit(AutoKit::BySpecialty, &[], &mut roster, &KitSource::Custom("tht".to_string()), spec, None, &cat, &read);
        assert_eq!(n, 3);
        assert_eq!(*asked.borrow(), ["dk_custom_ASL_assault.kit", "dk_custom_ASL_sniper.kit", "dk_custom_ASL_recon.kit"], "Terrorist Hunt reads Assault's set");
    }

    #[test]
    fn a_missing_kit_file_keeps_his_kit_and_is_named() {
        use crate::shell::roster_page::KitSource;
        let cat = cat();
        let mut roster = squad();
        let read = |f: &str| (f == "dk_custom_HRC_assault.kit").then(|| kit_file("pw_b.wpn", "none.eq"));
        let AutoKitDone { changed: n, missing, .. } = auto_kit(AutoKit::BySpecialty, &[], &mut roster, &KitSource::Custom("hrc".to_string()), spec, None, &cat, &read);
        assert_eq!(n, 1);
        assert_eq!(missing, ["dk_custom_HRC_sniper.kit", "dk_custom_HRC_recon.kit"]);
        assert_eq!(roster.members[1].weapons[0], "pw_a.wpn", "B keeps his kit");
        // A file with no weapon lines is no kit either
        let mut roster = squad();
        let read = |_: &str| Some("\"TEAM MEMBER\"\n".to_string());
        let AutoKitDone { changed: n, missing, .. } = auto_kit(AutoKit::BySpecialty, &[], &mut roster, &KitSource::Custom("asl".to_string()), spec, None, &cat, &read);
        assert_eq!((n, missing.len()), (0, 3));
        assert_eq!(roster.members, squad().members);
    }

    #[test]
    fn from_plan_restores_the_plans_kits() {
        use crate::shell::roster_page::KitSource;
        let cat = cat();
        let mut roster = squad();
        let mut plan_a = roster.members[0].clone();
        plan_a.weapons[0] = "pw_d.wpn".to_string();
        plan_a.equipment[2] = ("ex_frag.eq".to_string(), 3);
        plan_a.team = 3;
        let stranger = Member { actor: "Z.act".to_string(), weapons: vec!["pw_c.wpn".to_string()], ..Member::default() };
        let AutoKitDone { changed: n, missing, .. } = auto_kit(AutoKit::FromPlan, &[stranger, plan_a], &mut roster, &KitSource::Custom("asl".to_string()), spec, None, &cat, &|_| None);
        assert_eq!((n, missing), (1, Vec::<String>::new()));
        assert_eq!(roster.members[0].weapons[0], "pw_d.wpn");
        assert_eq!(roster.members[0].equipment[2], ("ex_frag.eq".to_string(), 3));
        assert_eq!(roster.members[0].team, 0, "his kit only, not his team");
        assert_eq!(roster.members[1].weapons[0], "pw_a.wpn", "a man the plan does not hold keeps his");
    }

    #[test]
    fn a_truncated_default_kit_is_missing_and_his_kit_stays() {
        use crate::shell::roster_page::KitSource;
        let cat = cat();
        let mut roster = squad();
        // A mod's kit cut off after its primary line
        let cut = "\"TEAM MEMBER\"\n\"Assault\"\n\"NONE\"\n\"NONE\"\n\"Primary\" \"pw_b.wpn\" 5\n".to_string();
        let read = |_: &str| Some(cut.clone());
        let done = auto_kit(AutoKit::BySpecialty, &[], &mut roster, &KitSource::Custom("asl".to_string()), spec, None, &cat, &read);
        assert_eq!(done.changed, 0);
        assert_eq!(done.missing.len(), 3, "each file named as not whole");
        assert_eq!(roster.members, squad().members, "nobody's secondary, uniform or items emptied");
        assert!(kit_file_whole(&kit_file("pw_b.wpn", "ex_frag.eq")));
        assert!(!kit_file_whole(&cut));
        // Items short of their count
        let short = kit_file("pw_b.wpn", "ex_frag.eq").replace("\"none.eq\" 1\n", "");
        assert!(!kit_file_whole(&short));
    }

    #[test]
    fn a_give_counts_only_men_whose_kit_took_it() {
        let item = |f: &str| Item { token: f.to_string(), file: f.to_string(), count: 2, ..Item::default() };
        // A mod's lists with no "none.wpn" in the primaries
        let cat = Catalogue::of(vec![item("pw_a.wpn")], vec![item("none.wpn"), item("sw_a.wpn")], vec![item("none.eq"), item("ex_primmags.eq")], vec![item("uni.eq")]);
        let mut men = men();
        men[1].weapons[0] = "none.wpn".to_string();
        // Spare primary magazines: the man with no primary cannot keep them (the tidy-up takes them off)
        let g = give_file(&mut men, &[0, 1], 2, "ex_primmags.eq", &cat);
        assert_eq!(g, Given { to: vec![0], skipped: vec![1] });
        assert_eq!(men[1].equipment.get(1).map(|e| e.0.as_str()).unwrap_or("none.eq"), "none.eq", "his kit as it was");
        // The equipped slot's give the same: checked man by man
        men[2].equipment = vec![("uni.eq".to_string(), 1), ("ex_primmags.eq".to_string(), 2), ("none.eq".to_string(), 1)];
        let g = give_checked(&mut men, 2, Some(0), Part::Item1, &cat);
        assert_eq!(g, Given { to: vec![0, 3], skipped: vec![1] });
        // EMPTY dragged from a list with no "none.wpn": the weapon really goes
        let g = give_file(&mut men, &[3], 0, "none.wpn", &cat);
        assert_eq!(g.to, vec![3]);
        assert_eq!(men[3].weapons[0], "none.wpn");
    }

    #[test]
    fn auto_kit_from_plan_empties_what_the_plan_leaves_out_and_copy_names_refusals() {
        use crate::shell::roster_page::KitSource;
        let cat = cat();
        let mut roster = squad();
        roster.members[0].weapons[1] = "sw_a.wpn".to_string();
        roster.members[0].equipment[1] = ("ex_frag.eq".to_string(), 3);
        // The plan's A: a primary only, no secondary, no items
        let plan_a = Member { actor: "A.act".to_string(), weapons: vec!["pw_d.wpn".to_string()], magazines: vec![4], ammo: vec![String::new()], equipment: vec![("uni.eq".to_string(), 1)], ..Member::default() };
        auto_kit(AutoKit::FromPlan, &[plan_a], &mut roster, &KitSource::Custom("asl".to_string()), spec, None, &cat, &|_| None);
        assert_eq!(roster.members[0].weapons, ["pw_d.wpn", "none.wpn"], "the plan has no secondary: none");
        assert_eq!(roster.members[0].equipment[1].0, "none.eq", "nor items");
        // Copy to all with a weapon the lists lack: the refusals come back
        roster.members[1].weapons[0] = "mod_rifle.wpn".to_string();
        let done = auto_kit(AutoKit::CopyToAll, &[], &mut roster, &KitSource::Custom("asl".to_string()), spec, Some(1), &cat, &|_| None);
        assert_eq!((done.changed, done.refused), (0, vec![0, 2]));
    }

    #[test]
    fn whole_kit_copies_keep_quantities_and_refuse_a_wrong_slot() {
        let cat = cat();
        let men = squad().members;
        let mut a = men[0].clone();
        a.equipment[1] = ("ex_frag.eq".to_string(), 2);
        let b = copy_kit_checked(&men[1], &a, &cat).unwrap();
        assert_eq!(b.equipment[1], ("ex_frag.eq".to_string(), 2), "the plan's two grenades, not the list's quantity");
        assert_eq!(b.name, men[1].name);
        // A rifle saved in the pistol slot: refused, as a paste would be
        a.weapons[1] = "pw_b.wpn".to_string();
        assert!(copy_kit_checked(&men[1], &a, &cat).is_err());
        // A saved kit with an ammunition the game lacks, or a word too many
        let good = "\"uni.eq\"\n\"pw_a.wpn\"\n\"\"\n\"sw_a.wpn\"\n\"\"\n\"ex_frag.eq\"\n\"none.eq\"\n";
        assert!(load_kit_checked(&men[1], good, &cat).is_ok());
        assert!(load_kit_checked(&men[1], &good.replacen("\"\"\n", "\"nosuch(ammo)\"\n", 1), &cat).is_err());
        assert!(load_kit_checked(&men[1], &format!("{good}\"extra\"\n"), &cat).is_err());
    }

    #[test]
    fn copy_to_all_copies_the_focused_mans_kit() {
        use crate::shell::roster_page::KitSource;
        let cat = cat();
        let mut roster = squad();
        roster.members[2].weapons[0] = "pw_c.wpn".to_string();
        roster.members[2].equipment[1] = ("ex_frag.eq".to_string(), 3);
        let AutoKitDone { changed: n, .. } = auto_kit(AutoKit::CopyToAll, &[], &mut roster, &KitSource::Custom("asl".to_string()), spec, Some(2), &cat, &|_| None);
        assert_eq!(n, 2);
        assert!(roster.members.iter().all(|m| m.weapons[0] == "pw_c.wpn" && m.equipment[1].0 == "ex_frag.eq"));
        assert_eq!(auto_kit(AutoKit::CopyToAll, &[], &mut roster, &KitSource::Custom("asl".to_string()), spec, None, &cat, &|_| None).changed, 0, "no man focused: nothing");
    }

    #[test]
    fn give_to_all_skips_men_whose_slot_cannot_take_it() {
        let cat = cat();
        let mut men = men();
        let g = give_checked(&mut men, 0, None, Part::Primary, &cat);
        assert_eq!(g, Given { to: vec![1, 2, 3], skipped: vec![] }, "every team");
        assert!(men.iter().all(|m| m.weapons[0] == "pw_a.wpn"));
        let g = give_checked(&mut men, 3, Some(0), Part::Secondary, &cat);
        assert_eq!(g.to, vec![0, 1], "his own team's others");
        // A mod's rifle the lists do not have: no man's slot takes it, nobody's kit changes, each is named
        men[1].weapons[0] = "mod_rifle.wpn".to_string();
        let before = men.clone();
        let g = give_checked(&mut men, 1, None, Part::Primary, &cat);
        assert_eq!(g, Given { to: vec![], skipped: vec![0, 2, 3] });
        assert_eq!(men, before);
        // A file given straight to some men: the slot's list decides
        assert!(slot_takes(&cat, 0, "pw_b.wpn") && !slot_takes(&cat, 1, "pw_b.wpn"), "a rifle is no pistol");
        assert!(slot_takes(&cat, 3, "ex_frag.eq") && slot_takes(&cat, 2, "none.eq") && !slot_takes(&cat, 4, "pw_a.wpn"));
        let g = give_file(&mut men, &[2, 3], 1, "pw_b.wpn", &cat);
        assert_eq!(g, Given { to: vec![], skipped: vec![2, 3] });
        let g = give_file(&mut men, &[2, 3], 0, "pw_b.wpn", &cat);
        assert_eq!(g.to, vec![2, 3]);
        assert_eq!(men[2].weapons[0], "pw_b.wpn");
    }

    #[test]
    fn the_whole_kit_gives_every_slot() {
        let mut men = men();
        men[0].equipment = vec![("uni.eq".to_string(), 1), ("ex_frag.eq".to_string(), 3), ("none.eq".to_string(), 1)];
        give_to_team(&mut men, 0, 0, Part::All);
        assert_eq!(men[1].equipment[1], ("ex_frag.eq".to_string(), 3));
        assert_eq!(men[1].equipment[0].0, "uni.eq");
    }
}
