//! The planning pages' ROSTER and TEAM pages. On the ROSTER page the operatives the game offers
//! (every actor file of the data path, with the profile text each names) are added to the mission
//! roster or taken off it; on the TEAM page the roster's operatives go to the four teams, blue, red,
//! green and gold, and are promoted to lead them. Both change the one shared plan
//! (`planner.plan`): the roster is its members, a member's team and slot are the team and its order.
//!
//! The team's order is the one the game builds when it reads the plan: each member in the file's
//! order is put at his slot when that place is within those taken so far, else after them, so the
//! lowest place leads (`plan::team_order`). The pages write the slots so that order is the one shown.

use std::collections::HashMap;

use super::kit_page::{self, Catalogue};
use super::tables::Tables;
use crate::datapath::DataPath;
use crate::plan::{Member, Plan, Team};

/// The most operatives a mission roster holds (the kit page's assign-to-all goes over the same eight)
pub const MOST_ON_ROSTER: usize = 8;
/// The most a team holds: no shipped plan has more than four in a team
pub const MOST_ON_TEAM: usize = 4;
pub const TEAMS: usize = 4;

/// The most operatives a mission roster holds: at the original's team size (`team_size` 4) the
/// level's cap (eight, its MaxOperatives count, LONE WOLF's one); at a larger one (an addition) four
/// teams of that size. A mission for one man stays one man's
pub fn roster_cap(team_size: usize, level_cap: usize) -> usize {
    if team_size <= MOST_ON_TEAM || level_cap == 1 { level_cap } else { TEAMS * team_size }
}

/// The roster the planning pages take: `roster_cap` of the `team_size` setting and the eight
pub fn roster_room() -> usize {
    roster_cap(crate::plan::team_size(), MOST_ON_ROSTER)
}

/// The roster the planning pages take for `plan` in a mission of limit `limit`: `roster_cap` of its team size, or
/// more when it holds more men
pub fn roster_room_of(plan: &Plan, limit: usize) -> usize {
    roster_cap(crate::plan::size_for(plan), limit).max(plan.members.len())
}

/// The four teams' string keys, colour keys and art names, by team number
pub const TEAM_KEYS: [&str; TEAMS] = ["PMTW_BLUE", "PMTW_RED", "PMTW_GREEN", "PMTW_GOLD"];
pub const TEAM_COLOURS: [&str; TEAMS] = ["RSC_PMC_BLUE", "RSC_PMC_RED", "RSC_PMC_GREEN", "RSC_PMC_GOLD"];
pub const TEAM_ART: [&str; TEAMS] = ["blue", "red", "green", "gold"];

/// The statistics the stats tab lists, top to bottom: the string key of the name and the label the
/// actor file gives the number
pub const STATS: [(&str, &str); 10] = [
    ("OPS_ASSAULT", "assault"),
    ("OPS_DEMOLITIONS", "demolitions"),
    ("OPS_ELECTRONICS", "electronics"),
    ("OPS_GRENADES", "grenades"),
    ("OPS_SNIPER", "sniper"),
    ("OPS_STEALTH", "stealth"),
    ("OPS_AGGRESSION", "agression"),
    ("OPS_LEADERSHIP", "leadership"),
    ("OPS_SELF_CONTROL", "self-control"),
    ("OPS_STAMINA", "stamina"),
];

/// The specialties the roster list groups by, in the string table's order, with the key of their
/// heading
pub const SPECIALTIES: [(&str, &str); 5] = [
    ("PMRW_ASSAULT", "assault"),
    ("PMRW_SNIPER", "sniper"),
    ("PMRW_RECON", "recon"),
    ("PMRW_DEMOLITIONS", "demolitions"),
    ("PMRW_ELECTRONICS", "electronics"),
];

/// One operative the game offers: what his actor file and his profile say
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Operative {
    /// As the plan names him: `Chavez, Domingo`
    pub name: String,
    /// The actor file (`Chavez.act`)
    pub actor: String,
    /// The small portrait the plan's members carry (`chavezm.bmp`)
    pub face: String,
    /// The large portrait, and the flag, as bitmap names
    pub headshot: String,
    pub flag: String,
    pub id: String,
    pub nationality: String,
    pub specialty: String,
    pub dob: String,
    /// The medical tab's lines, from the profile's lines 5 to 9: height, weight, hair, eyes, gender
    pub height: String,
    pub weight: String,
    pub hair: String,
    pub eyes: String,
    pub gender: String,
    /// The text of his biography file (`text/bios/<language>/<Name>.bio`): the name, then the history
    pub bio: String,
    /// The ten numbers of `STATS`, in its order
    pub stats: [Option<u32>; 10],
    /// A reserve (a `.rsv` file): one row for its speciality, added again for each place it takes
    pub reserve: bool,
    /// His state: 0 healthy, 1 wounded, 2 incapacitated, 3 dead; the wound level; fatigued
    pub health: u8,
    pub wound: u32,
    pub fatigued: bool,
    /// Not offered on this mission's list (not available)
    pub hidden: bool,
    /// Offered but not addable: the mission bars him
    pub barred: bool,
    /// He went on the previous mission (the campaign save says so)
    pub went_before: bool,
    /// His place in the roster order `slots` makes, from the folder whose file defines him (a reserve: the place of his first
    /// copy); None for a man no folder defines
    pub slot: Option<usize>,
}

/// The most actor files the game's roster takes, and how many places each reserve file takes in it
pub const MOST_ACTORS: usize = 100;
pub const RESERVE_COPIES: usize = 8;

pub fn stem(file: &str) -> String {
    let f = file.rsplit(['/', '\\']).next().unwrap_or(file);
    f.rsplit_once('.').map_or(f, |(s, _)| s).to_string()
}

/// The file's lines as (value, label): the value with its quotes off, the label the comment gives
fn labelled(text: &str) -> Vec<(String, String)> {
    text.lines().filter_map(|l| {
        let (v, c) = l.split_once("//")?;
        let v = v.trim().trim_matches('"').trim().to_string();
        Some((v, c.trim().to_ascii_lowercase()))
    }).collect()
}

/// The plan's way of writing a name from the actor file's: `Domingo Chavez` is `Chavez, Domingo`,
/// and a name the file marks with a star (the Korean ones, family name first) is written as it is
pub fn plan_name(actor_name: &str) -> String {
    let n = actor_name.trim();
    if let Some(korean) = n.strip_prefix('*') {
        return korean.trim().to_string();
    }
    match n.rsplit_once(' ') {
        Some((first, last)) => format!("{last}, {first}"),
        None => n.to_string(),
    }
}

/// An operative from the text of his actor file and the text of the profile it names
pub fn parse_operative(file: &str, actor: &str, profile: &str) -> Operative {
    let mut o = Operative { actor: file.to_string(), ..Operative::default() };
    // The picture a plan names is the third line, after the name and the small face
    if let Some((v, _)) = labelled(actor).get(2).filter(|(v, _)| v.to_ascii_lowercase().ends_with(".bmp")) {
        o.face = v.clone();
    }
    for (v, label) in labelled(actor) {
        if label.starts_with("actor name") {
            o.name = plan_name(&v);
        } else if label.starts_with("headshot") {
            o.headshot = stem(&v);
        } else if label.starts_with("nationality flag") {
            o.flag = stem(&v);
        } else if let Some(k) = STATS.iter().position(|(_, l)| label.starts_with(l) || (*l == "agression" && label.starts_with("aggression"))) {
            o.stats[k] = v.parse().ok();
        }
    }
    // The profile's lines in order: ID, nationality, specialty, date of birth, height, weight,
    // hair, eyes, gender
    let mut lines = profile_values(profile).into_iter();
    for field in [&mut o.id, &mut o.nationality, &mut o.specialty, &mut o.dob, &mut o.height, &mut o.weight, &mut o.hair, &mut o.eyes, &mut o.gender] {
        *field = lines.next().unwrap_or_default();
    }
    o
}

/// The quoted value of each line of a profile file that has one, in order
fn profile_values(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        let (_, rest) = l.split_once('"')?;
        let (v, _) = rest.split_once('"')?;
        Some(v.trim().to_string())
    }).collect()
}

/// A text file of the game's (profiles, biographies) as text: its bytes are Windows Latin-1
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&c| c as char).collect()
}

/// The lines of a biography as the history box shows them: the lines as written, wrapped by the page
pub fn bio_text(bio: &str) -> String {
    bio.replace('\r', "").trim_end().to_string()
}

/// The medical tab's rows: the profile's date of birth, height, weight, hair, eyes and gender with
/// their words, a blank, the dashed line, a blank, and the health word (`health` empty where the
/// state's word is not known)
pub fn medical_rows(o: &Operative, words: [&str; 6], dashes: &str, health: &str) -> Vec<(String, String)> {
    let values = [&o.dob, &o.height, &o.weight, &o.hair, &o.eyes, &o.gender];
    let mut rows: Vec<(String, String)> = words.iter().zip(values).map(|(w, v)| (w.to_string(), v.to_string())).collect();
    rows.push((String::new(), String::new()));
    rows.push((dashes.to_string(), String::new()));
    rows.push((String::new(), String::new()));
    rows.push((health.to_string(), String::new()));
    rows
}

/// The profile file an actor file names, as written
fn profile_name(actor: &str) -> Option<String> {
    labelled(actor).into_iter().find(|(_, l)| l.starts_with("actor profile")).map(|(v, _)| v).filter(|v| !v.is_empty())
}

/// The roster lists actor files from the base to the highest layer, sorted by name within a layer,
/// then lists the reserves in the same order. An operative's place in the roster is his rating.
pub fn load(dp: &DataPath) -> Vec<Operative> {
    let mut seen = std::collections::HashSet::new();
    let (mut actors, mut reserves) = (Vec::new(), Vec::new());
    let (places, _) = slot_layers(dp);
    // Pick the readable actor for each name before arranging the list from the base up.
    for (layer, root) in dp.roots.iter().enumerate() {
        let Some(dir) = crate::util::find_path(root, "actor").filter(|p| p.is_dir()) else { continue };
        let Ok(read) = std::fs::read_dir(dir) else { continue };
        let mut files: Vec<(String, std::path::PathBuf)> = read.flatten().filter(|e| e.path().is_file()).map(|e| (e.file_name().to_string_lossy().to_string(), e.path())).collect();
        files.sort_by_key(|(f, _)| f.to_ascii_lowercase());
        for (file, path) in files {
            let lower = file.to_ascii_lowercase();
            let reserve = lower.ends_with(".rsv");
            if !(reserve || lower.ends_with(".act")) || seen.contains(&lower) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else { continue };
            // The actor file is Windows Latin-1, as the profile and the biography are
            let text = latin1(&bytes);
            let profile = profile_name(&text).and_then(|p| crate::langpath::find_with(&format!("text/profile/english/{p}"), |r| dp.find(r))).and_then(|p| std::fs::read(p).ok()).map(|b| latin1(&b)).unwrap_or_default();
            let mut o = parse_operative(&file, &text, &profile);
            // His biography: the file of his profile's name, else of his actor file's
            let bio_stems = [profile_name(&text).map(|p| stem(&p)), Some(stem(&file))];
            o.bio = bio_stems.into_iter().flatten().find_map(|s| crate::langpath::find_with(&format!("text/bios/english/{s}.bio"), |r| dp.find(r))).and_then(|p| std::fs::read(p).ok()).map(|b| latin1(&b)).unwrap_or_default();
            if o.name.is_empty() {
                continue;
            }
            seen.insert(lower);
            o.reserve = reserve;
            // His place in the game's roster is that of the folder whose file defines him (a reserve's: where his first copy is)
            o.slot = places.iter().position(|(s, l)| s.reserve == reserve && s.copy == 0 && *l == layer && s.file.eq_ignore_ascii_case(&file));
            if reserve { reserves.push((layer, o)) } else { actors.push((layer, o)) }
        }
    }
    actors.sort_by_key(|(layer, _)| std::cmp::Reverse(*layer));
    reserves.sort_by_key(|(layer, _)| std::cmp::Reverse(*layer));
    actors.into_iter().take(MOST_ACTORS).chain(reserves).map(|(_, op)| op).collect()
}

/// One place of the roster a campaign's save is kept by: the actor file there, and which copy of a reserve
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub file: String,
    pub reserve: bool,
    pub copy: usize,
}

/// The roster the game builds for a campaign save, place by place: every actor file of the search path
/// walked from its base upward (the folders the other way round from how a file is looked up), then
/// every reserve file, each reserve taking eight places. A folder's names go in capitals' order and a
/// file in two folders is two places. Actor files stop at 100 places; a reserve file is taken only while
/// the count is below 100, and may pass it with its eight copies. Also the number of actor files.
pub fn slots(dp: &DataPath) -> (Vec<Slot>, usize) {
    let (places, acts) = slot_layers(dp);
    (places.into_iter().map(|(s, _)| s).collect(), acts)
}

/// `slots`, each place with the folder that holds its file (its place in `dp.roots`)
pub fn slot_layers(dp: &DataPath) -> (Vec<(Slot, usize)>, usize) {
    let mut per_folder: Vec<(usize, Vec<String>, Vec<String>)> = Vec::new();
    for (layer, root) in dp.roots.iter().enumerate().rev() {
        let Some(dir) = crate::util::find_path(root, "actor").filter(|p| p.is_dir()) else { continue };
        let Ok(read) = std::fs::read_dir(dir) else { continue };
        let mut names: Vec<String> = read.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort_by_key(|n| n.to_uppercase());
        // A folder holds a name once, whatever its case (the game's files are on a filesystem that does not tell them apart)
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let ext = |n: &String, e: &str| n.to_ascii_lowercase().ends_with(e);
        per_folder.push((layer, names.iter().filter(|n| ext(n, ".act")).cloned().collect(), names.iter().filter(|n| ext(n, ".rsv")).cloned().collect()));
    }
    let mut out = Vec::new();
    let mut acts = 0;
    for (layer, file) in per_folder.iter().flat_map(|(l, a, _)| a.iter().map(move |f| (*l, f))) {
        if out.len() >= MOST_ACTORS {
            break;
        }
        out.push((Slot { file: file.clone(), reserve: false, copy: 0 }, layer));
        acts += 1;
    }
    for (layer, file) in per_folder.iter().flat_map(|(l, _, r)| r.iter().map(move |f| (*l, f))) {
        if out.len() >= MOST_ACTORS {
            break;
        }
        out.extend((0..RESERVE_COPIES).map(|copy| (Slot { file: file.clone(), reserve: true, copy }, layer)));
    }
    (out, acts)
}

/// A campaign save's entries put on the roster's places: entry k is place k's, whatever file name it
/// was saved under. Entries past the roster keep their names.
pub fn by_position(slots: &[Slot], saved: &[crate::campaign_save::RosterEntry]) -> Vec<crate::campaign_save::RosterEntry> {
    saved.iter().enumerate().map(|(k, e)| crate::campaign_save::RosterEntry { name: slots.get(k).map_or_else(|| e.name.clone(), |s| s.file.clone()), ..e.clone() }).collect()
}

/// A reserve's name in a plan: his speciality and the number of his copy, `ASSAULT1, RESERVE`
pub fn reserve_name(op: &Operative, copy: usize) -> String {
    let spec = if op.specialty.is_empty() { "ASSAULT".to_string() } else { op.specialty.to_ascii_uppercase() };
    format!("{spec}{}, RESERVE", copy + 1)
}

/// The rating of an operative: his place in the game's roster, the place of the folder whose file defines him. A reserve's
/// places are the eight after the actors' (and the earlier reserves'), by his copy: from the place of his first copy.
pub fn rating(ops: &[Operative], k: usize, copy: usize) -> usize {
    let Some(op) = ops.get(k) else { return k };
    if !op.reserve {
        return op.slot.unwrap_or(k);
    }
    if let Some(first) = op.slot {
        return first + copy;
    }
    let first = ops.iter().position(|o| o.reserve).unwrap_or(k);
    first + RESERVE_COPIES * (k - first) + copy
}

/// The lowest copy of a reserve not on the roster: copies are told apart by their ratings
pub fn free_copy(plan: &Plan, ops: &[Operative], k: usize) -> Option<usize> {
    let base = rating(ops, k, 0);
    let used: Vec<usize> = plan.members.iter().filter(|m| ops.get(k).is_some_and(|o| m.actor.eq_ignore_ascii_case(&o.actor))).filter_map(|m| m.rating.parse::<usize>().ok()).filter_map(|r| r.checked_sub(base)).collect();
    (0..RESERVE_COPIES).find(|c| !used.contains(c))
}

// ---------------------------------------------------------------------------- who is offered

/// Everyone available, healthy: what a custom mission offers
pub fn reset_state(ops: &mut [Operative]) {
    for o in ops {
        (o.hidden, o.barred, o.health, o.wound, o.fatigued) = (false, false, 0, 0, false);
    }
}

/// The operatives' state on entering a mission's planning: everyone available and well, then a
/// campaign's saved roster over it, then the mission's own modifiers
pub fn start_state(ops: &mut [Operative], saved: Option<&[crate::campaign_save::RosterEntry]>, mods: Option<&Modifiers>) {
    reset_state(ops);
    if let Some(saved) = saved {
        // The saved roster by position, the weeks since the last mission over it, then the mission's modifiers
        let healed = heal_saved(ops, saved, mods.map_or(0, |m| m.weeks));
        super::campaign_ui::apply_saved(ops, &healed);
    }
    if let Some(m) = mods {
        apply_modifiers(ops, m);
    }
    // A reserve's row is always there: his places' availability and health never limit ADD
    ops.iter_mut().filter(|o| o.reserve).for_each(|o| o.hidden = false);
}

/// The saved roster after the "weeks since last mission" rule: each entry by the operative of its file
/// (his stamina is the rating the rule compares a wound with; a reserve is told by his file)
pub fn heal_saved(ops: &[Operative], saved: &[crate::campaign_save::RosterEntry], weeks: i32) -> Vec<crate::campaign_save::RosterEntry> {
    saved.iter().map(|e| {
        let mut e = e.clone();
        let op = ops.iter().find(|o| o.actor.eq_ignore_ascii_case(&e.name));
        let stamina = op.and_then(|o| o.stats[STAMINA_AT]).map_or(0, |v| v as i32);
        crate::campaign_save::heal(&mut e, weeks, op.is_some_and(|o| o.reserve), stamina);
        e
    }).collect()
}

/// The place of stamina among `STATS`: the last row
pub const STAMINA_AT: usize = STATS.len() - 1;

/// The roster as the action starts, to save: the saved entries healed by the weeks rule, then each entry's
/// availability as the mission's modifiers leave it, by the name of its place (a reserve's copies each have
/// their own, `_ALL_` makes every entry available)
pub fn roster_at_start(ops: &[Operative], slots: &[Slot], saved: &[crate::campaign_save::RosterEntry], mods: &Modifiers) -> Vec<crate::campaign_save::RosterEntry> {
    let mut out = heal_saved(ops, saved, mods.weeks);
    let all = mods.add.len() == 1 && mods.add[0] == "_ALL_";
    for (k, e) in out.iter_mut().enumerate() {
        let name = slots.get(k).and_then(|s| place_name(ops, s));
        if all || name.as_ref().is_some_and(|n| mods.add.contains(n)) {
            e.available = true;
        }
        if name.as_ref().is_some_and(|n| mods.remove.contains(n)) {
            e.available = false;
        }
    }
    out
}

/// The "Number of weeks since last mission" of a mission file: the number on the line with that comment
pub fn parse_weeks(text: &str) -> i32 {
    text.lines().find(|l| l.contains("Number of weeks since last mission")).and_then(|l| l.split("//").next()?.trim().trim_matches('"').parse().ok()).unwrap_or(0)
}

/// The name a place of the roster goes by in the results: an operative's, or a reserve's with the number of
/// his copy (`ASSAULT1, RESERVE`). None for a file the roster does not know.
pub fn place_name(ops: &[Operative], slot: &Slot) -> Option<String> {
    let o = ops.iter().find(|o| o.actor.eq_ignore_ascii_case(&slot.file))?;
    Some(if slot.reserve { reserve_name(o, slot.copy) } else { o.name.clone() })
}

/// What a campaign mission's file says of its roster: two flags, and the names it adds and removes
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Modifiers {
    /// Only those who went on the previous mission can be added
    pub only_went: bool,
    /// Those who went on the previous mission cannot be added
    pub not_went: bool,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    /// The mission's "Number of weeks since last mission"
    pub weeks: i32,
}

/// The "Roster modifiers" of a mission file: the two flags, then a count with that many names to
/// add, and a count with those to remove
pub fn parse_modifiers(text: &str) -> Option<Modifiers> {
    let mut lines = text.lines().skip_while(|l| !l.contains("Roster modifiers")).skip(1)
        .map(|l| l.split("//").next().unwrap_or("").trim().trim_matches('"').trim().to_string()).filter(|l| !l.is_empty());
    let flag = |v: Option<String>| v.map(|v| v.parse::<i64>().unwrap_or(0) != 0);
    let (only_went, not_went) = (flag(lines.next())?, flag(lines.next())?);
    let mut names = |lines: &mut dyn Iterator<Item = String>| -> Option<Vec<String>> {
        let n: usize = lines.next()?.parse().ok()?;
        Some(lines.take(n).collect())
    };
    let add = names(&mut lines)?;
    let remove = names(&mut lines).unwrap_or_default();
    Some(Modifiers { only_went, not_went, add, remove, weeks: parse_weeks(text) })
}

/// Apply a campaign mission's modifiers to the operatives (their availability as saved comes
/// first): each name added becomes available (one name, `_ALL_`, makes everyone), each removed
/// one not; then the flags bar operatives from being added
pub fn apply_modifiers(ops: &mut [Operative], m: &Modifiers) {
    if m.add.len() == 1 && m.add[0] == "_ALL_" {
        ops.iter_mut().for_each(|o| o.hidden = false);
    } else {
        for o in ops.iter_mut().filter(|o| m.add.contains(&o.name)) {
            o.hidden = false;
        }
    }
    for o in ops.iter_mut().filter(|o| m.remove.contains(&o.name)) {
        o.hidden = true;
    }
    for o in ops.iter_mut().filter(|o| !o.hidden) {
        if (m.not_went && !o.reserve && o.went_before) || (m.only_went && !o.went_before) {
            o.barred = true;
        }
    }
}

/// The numbers a wound level takes off a statistic, per wound level, in `STATS` order
const WOUND_TOLL: [u32; 10] = [3, 2, 1, 5, 2, 4, 0, 1, 3, 6];

/// The statistics as the page shows them: lowered by the wound level and by fatigue
pub fn shown_stats(o: &Operative) -> [Option<u32>; 10] {
    std::array::from_fn(|k| o.stats[k].map(|v| v.saturating_sub(o.wound * WOUND_TOLL[k] + if o.fatigued { 10 } else { 0 })))
}

/// The band of a statistic: its colour keys end with it
pub fn band(v: u32) -> &'static str {
    match v {
        0..=24 => "POOR",
        25..=49 => "AVERAGE",
        50..=74 => "GOOD",
        _ => "EXCELLENT",
    }
}

/// Whether the operative's row is shown as added: on the roster already (a reserve can be added
/// again), or barred by the mission
pub fn row_added(plan: &Plan, op: &Operative) -> bool {
    op.barred || (!op.reserve && on_roster(plan, op).is_some())
}

/// Whether ADD can be used on his row: not incapacitated or dead, and not added or barred
pub fn can_add(plan: &Plan, op: &Operative) -> bool {
    op.health <= 1 && !row_added(plan, op)
}

/// A line of the roster list: a specialty's heading, or an operative (by place in the offered list)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListRow {
    Heading(&'static str),
    Operative(usize),
}

/// The list: the five headings always, in the table's order, and under each the available
/// operatives whose speciality (in capitals) is the heading's text, else under the first heading;
/// names in byte order, the reserves last
pub fn list_rows(ops: &[Operative], headings: &[String]) -> Vec<ListRow> {
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); SPECIALTIES.len()];
    for (k, o) in ops.iter().enumerate().filter(|(_, o)| !o.hidden) {
        let spec = o.specialty.to_ascii_uppercase();
        groups[headings.iter().position(|h| *h == spec).filter(|g| *g < SPECIALTIES.len()).unwrap_or(0)].push(k);
    }
    let mut out = Vec::new();
    for (g, (key, _)) in SPECIALTIES.iter().enumerate() {
        out.push(ListRow::Heading(key));
        // Actors by name (byte order), then the reserves in the order they were loaded
        groups[g].sort_by(|a, b| ops[*a].reserve.cmp(&ops[*b].reserve).then_with(|| if ops[*a].reserve { a.cmp(b) } else { ops[*a].name.cmp(&ops[*b].name) }));
        out.extend(groups[g].iter().map(|k| ListRow::Operative(*k)));
    }
    out
}

// ---------------------------------------------------------------------------- editing the plan

/// Where an operative is on the mission roster: his place among the plan's members
pub fn on_roster(plan: &Plan, op: &Operative) -> Option<usize> {
    plan.members.iter().position(|m| (!m.actor.is_empty() && m.actor.eq_ignore_ascii_case(&op.actor)) || m.name.eq_ignore_ascii_case(&op.name))
}

/// The operative a member is, in the offered list
pub fn operative_of(ops: &[Operative], m: &Member) -> Option<usize> {
    ops.iter().position(|o| (!m.actor.is_empty() && m.actor.eq_ignore_ascii_case(&o.actor)) || m.name.eq_ignore_ascii_case(&o.name))
}

/// The members of a team, the leader first: the order the game builds from their slots
pub fn team_members(plan: &Plan, team: usize) -> Vec<usize> {
    let of: Vec<usize> = (0..plan.members.len()).filter(|k| plan.members[*k].team == team as i32).collect();
    let refs: Vec<&Member> = of.iter().map(|k| &plan.members[*k]).collect();
    crate::plan::team_order(&refs).into_iter().map(|k| of[k]).collect()
}

/// Write the slots of a team's members so that the game's order (`team_members`) is `order`: each
/// member's slot is how many of the members before him in the file come before him in `order`
pub fn set_team_order(plan: &mut Plan, team: i32, order: &[usize]) {
    let file: Vec<usize> = (0..plan.members.len()).filter(|k| plan.members[*k].team == team).collect();
    for (n, &i) in file.iter().enumerate() {
        let at = order.iter().position(|k| *k == i).unwrap_or(order.len());
        let rank = file[..n].iter().filter(|j| order.iter().position(|k| k == *j).unwrap_or(order.len()) < at).count();
        plan.members[i].slot = rank as i32;
    }
}

/// Members on no team
pub fn unassigned(plan: &Plan) -> usize {
    plan.members.iter().filter(|m| !(0..TEAMS as i32).contains(&m.team)).count()
}

/// Whether a member can be added to a team: he is not already on it and it has room (the
/// `team_size` setting's size)
pub fn can_add_to_team(plan: &Plan, member: usize, team: usize) -> bool {
    can_add_to_team_of(plan, member, team, crate::plan::team_size())
}

/// `can_add_to_team` for teams of `size`
pub fn can_add_to_team_of(plan: &Plan, member: usize, team: usize, size: usize) -> bool {
    plan.members.get(member).is_some_and(|m| m.team != team as i32) && team < TEAMS && team_members(plan, team).len() < size
}

/// Put a member on a team, last in its order, off the team he was on. False when he cannot go
pub fn add_to_team(plan: &mut Plan, member: usize, team: usize) -> bool {
    add_to_team_of(plan, member, team, crate::plan::team_size())
}

/// `add_to_team` for teams of `size`
pub fn add_to_team_of(plan: &mut Plan, member: usize, team: usize, size: usize) -> bool {
    if !can_add_to_team_of(plan, member, team, size) {
        return false;
    }
    let was = plan.members[member].team;
    let left: Vec<usize> = team_members(plan, was.max(0) as usize).into_iter().filter(|k| *k != member).collect();
    let mut order = team_members(plan, team);
    order.push(member);
    plan.members[member].team = team as i32;
    if (0..TEAMS as i32).contains(&was) {
        set_team_order(plan, was, &left);
    }
    set_team_order(plan, team as i32, &order);
    // A team the plan has no block for gets an empty one, as a team of the plan with no place to start from
    if !plan.teams.iter().any(|t| t.number == team as u32) {
        plan.teams.push(Team { number: team as u32, ..Team::default() });
    }
    true
}

/// Whether a member can be promoted: he is on a team and not its first
pub fn can_promote(plan: &Plan, member: usize) -> bool {
    let Some(m) = plan.members.get(member) else { return false };
    (0..TEAMS as i32).contains(&m.team) && team_members(plan, m.team as usize).first().is_some_and(|l| *l != member)
}

/// Promote a member one place: he and the one above him swap, so the first place leads
pub fn promote(plan: &mut Plan, member: usize) -> bool {
    if !can_promote(plan, member) {
        return false;
    }
    let team = plan.members[member].team;
    let mut order = team_members(plan, team as usize);
    if let Some(at) = order.iter().position(|k| *k == member).filter(|at| *at > 0) {
        order.swap(at, at - 1);
    }
    set_team_order(plan, team, &order);
    // The player is the man at the head of his team
    if plan.avatar().is_some_and(|a| a.team == team) {
        super::plan_pages::lead_team(plan, team as usize);
    }
    true
}

/// The first member on no team: the one the left list picks next
pub fn next_unassigned(plan: &Plan) -> Option<usize> {
    plan.members.iter().position(|m| !(0..TEAMS as i32).contains(&m.team))
}

/// Whether the page's next arrow works: the roster has an operative
pub fn roster_next(plan: &Plan) -> bool {
    !plan.members.is_empty()
}

/// Whether the team page's next arrow works: every roster member is on a team
pub fn team_next(plan: &Plan) -> bool {
    !plan.members.is_empty() && unassigned(plan) == 0
}

/// The id a new member takes: the first `TeamMemberN` the plan has none of
fn free_id(plan: &Plan) -> String {
    (0..).map(|n| format!("TeamMember{n}")).find(|id| !plan.members.iter().any(|m| m.id.eq_ignore_ascii_case(id))).unwrap_or_default()
}

/// Where an added man's kit comes from: a campaign mission's mission.lst record (its five kits, recon, assault,
/// demolitions, electronics, sniper) or a custom mission's type (its file extension)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KitSource {
    Campaign([String; 5]),
    Custom(String),
}

/// The kit file an added man of `specialty` starts from: the campaign record's kit of his specialty, or the custom
/// type's `dk_custom_<set>_<specialty>.kit`; a specialty the game does not know is Assault's
pub fn default_kit_for(source: &KitSource, specialty: &str) -> String {
    match source {
        KitSource::Campaign(kits) => kits[specialty_index(specialty)].clone(),
        KitSource::Custom(ext) => {
            let word = ["recon", "assault", "demo", "electronics", "sniper"];
            format!("dk_custom_{}_{}.kit", custom_kit_type(ext).unwrap_or("ASL"), word[specialty_index(specialty)])
        }
    }
}

/// The custom kit set of a mission type (its file extension): Assault, Lone Wolf and Terrorist Hunt share ASL; Hostage
/// Rescue, Defend and Recon have their own; None for a type with no set
pub fn custom_kit_type(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "asl" | "lwf" | "tht" => Some("ASL"),
        "hrc" => Some("HRC"),
        "def" => Some("DEF"),
        "rcn" => Some("RCN"),
        _ => None,
    }
}

/// The kit file a new member of a custom game type starts from (`default_kit_for`'s custom set)
pub fn kit_file(game_type: &str, specialty: &str) -> String {
    default_kit_for(&KitSource::Custom(game_type.to_string()), specialty)
}

/// A specialty's place in the kit sets: Recon, Assault, Demolitions, Electronics, Sniper; a specialty not among them
/// is Assault's
pub fn specialty_index(specialty: &str) -> usize {
    let full = ["recon", "assault", "demolitions", "electronics", "sniper"];
    full.iter().position(|f| f.eq_ignore_ascii_case(specialty)).unwrap_or(1)
}

/// A member for an operative: his name, face and actor file, the kit file's kit over a new one
/// (type, "Custom Kit", no weapons, no items), the first uniform the lists give when there is no
/// kit file, on no team
pub fn new_member(plan: &Plan, op: &Operative, name: String, rating: usize, kit: Option<&str>, cat: &Catalogue, tables: &Tables) -> Member {
    let mut m = Member {
        id: free_id(plan),
        name,
        actor: op.actor.clone(),
        face: op.face.clone(),
        avatar: false,
        team: -1,
        slot: -1,
        designation: "[ No Designation ]".to_string(),
        rating: rating.to_string(),
        tail: vec!["0".to_string(); 3],
        kind: "TEAM MEMBER".to_string(),
        kit: "Custom Kit".to_string(),
        head_lines: vec!["none.bmp".to_string(), "dummy.txt".to_string()],
        labels: vec!["Primary+".to_string(), "Secondary+".to_string()],
        weapons: vec!["none.wpn".to_string(); 2],
        magazines: vec![0, 0],
        ammo: vec![String::new(); 2],
        equipment: vec![("none.eq".to_string(), 1); 3],
        ..Member::default()
    };
    if kit.is_some_and(|text| kit_page::apply_kit_file(&mut m, text, cat)) {
        return m;
    }
    if let Some(open) = kit_page::open(kit_page::Slot::Uniform, &m, cat, tables) {
        kit_page::assign(&mut m, cat, kit_page::Slot::Uniform, 0, &open.rows);
    }
    m
}

/// Add operative `k` of the offered list to the mission roster, as a member whose rating is his
/// place in the game's roster (a reserve takes his lowest free copy and is named for it). False
/// when the roster is full or ADD cannot be used on him.
pub fn add_to_roster(plan: &mut Plan, ops: &[Operative], k: usize, kit: Option<&str>, cat: &Catalogue, tables: &Tables) -> bool {
    add_to_roster_up_to(plan, ops, k, kit, cat, tables, roster_room())
}

/// `add_to_roster` for a roster that holds at most `cap`
pub fn add_to_roster_up_to(plan: &mut Plan, ops: &[Operative], k: usize, kit: Option<&str>, cat: &Catalogue, tables: &Tables, cap: usize) -> bool {
    let Some(op) = ops.get(k) else { return false };
    if plan.members.len() >= cap || !can_add(plan, op) {
        return false;
    }
    let (name, rating) = if op.reserve {
        let Some(copy) = free_copy(plan, ops, k) else { return false };
        (reserve_name(op, copy), rating(ops, k, copy))
    } else {
        (op.name.clone(), rating(ops, k, 0))
    };
    let m = new_member(plan, op, name, rating, kit, cat, tables);
    plan.members.push(m);
    true
}

/// Take a member off the roster, and off his team, whose order stays as it was
pub fn remove_from_roster(plan: &mut Plan, member: usize) -> bool {
    if member >= plan.members.len() {
        return false;
    }
    let team = plan.members[member].team;
    let rest: Vec<usize> = if (0..TEAMS as i32).contains(&team) { team_members(plan, team as usize).into_iter().filter(|k| *k != member).map(|k| if k > member { k - 1 } else { k }).collect() } else { Vec::new() };
    plan.members.remove(member);
    if (0..TEAMS as i32).contains(&team) {
        set_team_order(plan, team, &rest);
    }
    true
}

// ---------------------------------------------------------------------------- the pages' layout

/// A portrait tile of the roster page (the small portrait with the name's first letters under it)
pub fn tile_rect(n: usize) -> [f32; 4] {
    [25.0 + 40.0 * (n % 4) as f32, 42.0 + 52.0 * (n / 4) as f32, 33.0, 46.0]
}

pub fn tile_at(p: [f32; 2], count: usize) -> Option<usize> {
    tile_at_of(p, count, MOST_ON_ROSTER)
}

/// How much a run of `count` rows (or columns), each `step` from the last and `size` long, is
/// shrunk to take no more room than `most` of them: 1 for `most` or fewer
pub fn fit_scale(most: usize, count: usize, step: f32, size: f32) -> f32 {
    if count <= most || most == 0 {
        return 1.0;
    }
    ((most - 1) as f32 * step + size) / ((count - 1) as f32 * step + size)
}

/// How many tiles across the eight take (`tile_rect`), and how many down
const TILE_ACROSS: usize = 4;
const TILE_DOWN: usize = MOST_ON_ROSTER / TILE_ACROSS;

/// The tiles' step across and down (`tile_rect`)
fn tile_step() -> [f32; 2] {
    [tile_rect(1)[0] - tile_rect(0)[0], tile_rect(TILE_ACROSS)[1] - tile_rect(0)[1]]
}

/// How much smaller the tiles are drawn for a roster of `cap` (an addition, with the `team_size`
/// setting): 1 up to the eight; above, twice the rows the eight take, as many across as that needs,
/// all shrunk alike into the eight's area
pub fn tile_scale(cap: usize) -> f32 {
    if cap <= MOST_ON_ROSTER {
        return 1.0;
    }
    let [_, _, w, h] = tile_rect(0);
    let across = cap.div_ceil(2 * TILE_DOWN);
    fit_scale(TILE_ACROSS, across, tile_step()[0], w).min(fit_scale(TILE_DOWN, 2 * TILE_DOWN, tile_step()[1], h))
}

/// The nth tile of a roster that holds `cap`: `tile_rect` up to the eight, else shrunk by `tile_scale`
pub fn tile_rect_of(n: usize, cap: usize) -> [f32; 4] {
    if cap <= MOST_ON_ROSTER {
        return tile_rect(n);
    }
    let s = tile_scale(cap);
    let across = cap.div_ceil(2 * TILE_DOWN);
    let [x, y, w, h] = tile_rect(0);
    [x + tile_step()[0] * s * (n % across) as f32, y + tile_step()[1] * s * (n / across) as f32, w * s, h * s]
}

pub fn tile_at_of(p: [f32; 2], count: usize, cap: usize) -> Option<usize> {
    (0..count.min(cap)).find(|n| super::contains(tile_rect_of(*n, cap), p))
}

/// The first letters of a name the tile shows: the family name's first three
pub fn short_name(name: &str) -> String {
    name.split([',', ' ']).next().unwrap_or("").chars().take(3).collect()
}

/// A row of the TEAM page's roster, on the left
pub fn row_rect(n: usize) -> [f32; 4] {
    [27.0, 66.0 + 40.0 * n as f32, 152.0, 38.0]
}

pub fn row_at(p: [f32; 2], count: usize) -> Option<usize> {
    row_at_of(p, count, MOST_ON_ROSTER)
}

/// The TEAM page's roster rows' step (`row_rect`)
fn row_step() -> f32 {
    row_rect(1)[1] - row_rect(0)[1]
}

/// How much smaller the rows are for a roster of `cap` (an addition, with the `team_size` setting):
/// 1 up to the eight, else all shrunk alike into the eight's height
pub fn row_scale(cap: usize) -> f32 {
    fit_scale(MOST_ON_ROSTER, cap, row_step(), row_rect(0)[3])
}

/// The nth row of a roster that holds `cap`: `row_rect` up to the eight, else shrunk by `row_scale`
pub fn row_rect_of(n: usize, cap: usize) -> [f32; 4] {
    let s = row_scale(cap);
    let [x, y, w, h] = row_rect(0);
    [x, y + row_step() * s * n as f32, w, h * s]
}

pub fn row_at_of(p: [f32; 2], count: usize, cap: usize) -> Option<usize> {
    (0..count.min(cap)).find(|n| super::contains(row_rect_of(*n, cap), p))
}

/// Where a team's box is (its top left)
pub fn box_origin(team: usize) -> [f32; 2] {
    [if team % 2 == 0 { 216.0 } else { 433.0 }, if team < 2 { 43.0 } else { 222.0 }]
}

/// A team box's header is this tall, a member's row this tall, and its foot
pub const BOX_HEAD: f32 = 25.0;
pub const BOX_ROW: f32 = 36.0;
pub const BOX_WIDTH: f32 = 154.0;
/// The foot strip under a team box's four rows
pub const BOX_FOOT: f32 = 4.0;

/// The row of the nth member of a team
pub fn member_rect(team: usize, n: usize) -> [f32; 4] {
    member_rect_of(team, n, MOST_ON_TEAM)
}

/// A team box's member row height for teams of `size` (an addition, with the `team_size`
/// setting): the original's up to four, else the four rows' height shared out
pub fn box_row(size: usize) -> f32 {
    BOX_ROW * MOST_ON_TEAM as f32 / size.max(MOST_ON_TEAM) as f32
}

/// The row of the nth member of a team of `size`
pub fn member_rect_of(team: usize, n: usize, size: usize) -> [f32; 4] {
    let [x, y] = box_origin(team);
    let row = box_row(size);
    [x, y + BOX_HEAD + row * n as f32, BOX_WIDTH, row]
}

/// The member whose row in a team box of teams of `size` is under `p`
pub fn member_at_of(p: [f32; 2], plan: &Plan, size: usize) -> Option<usize> {
    (0..TEAMS).find_map(|team| team_members(plan, team).into_iter().enumerate().find(|(k, _)| super::contains(member_rect_of(team, *k, size), p)).map(|(_, i)| i))
}

/// The quadrant's outline in the team's colour
pub fn quadrant(team: usize) -> [f32; 4] {
    [if team % 2 == 0 { 186.0 } else { 404.0 }, if team < 2 { 43.0 } else { 221.0 }, if team % 2 == 0 { 212.0 } else { 211.0 }, if team < 2 { 173.0 } else { 174.0 }]
}

/// What the pointer or the focus is on, besides the widgets
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The tile of the roster's nth member (ROSTER page)
    Tile(usize),
    /// A member's row on the left of the TEAM page, by his place in the plan
    Row(usize),
    /// A member in a team's box, by his place in the plan
    Member(usize),
}

#[cfg(test)]
mod tests {
    use super::*;

    // The plan's picture is the third line of the actor file whatever its comment says: Price's and Weber's lack the "New"
    #[test]
    fn a_members_plan_picture_is_his_files_third_line() {
        for new in ["New ", ""] {
            let act = format!("\"Edward Price\"\t// Actor Name\r\n\"pricef.bmp\"\t// Graphic of team member that appears in Team Window\r\n\"pricem.bmp\"\t// Graphic of team member that appears in {new}Team Window\r\n\"pricel.bmp\"\t// graphic of team member if a leader in action widget\r\n100\t// Health\r\n");
            assert_eq!(parse_operative("Price.act", &act, "").face, "pricem.bmp", "{new:?}");
        }
    }

    fn op(name: &str, actor: &str, specialty: &str) -> Operative {
        Operative { name: name.into(), actor: actor.into(), face: format!("{}m.bmp", actor.trim_end_matches(".act").to_ascii_lowercase()), specialty: specialty.into(), ..Operative::default() }
    }

    fn catalogue() -> (Catalogue, Tables) {
        let uniforms = "1\n\"UN_L\"\n\"l.txt\"\n\"light.bmp\"\n\"light_grey.eq\"\n";
        let mut cat = Catalogue::of(Vec::new(), Vec::new(), Vec::new(), kit_page::parse_uniforms(uniforms));
        cat.models = kit_page::parse_models("1\n\"team_hrt\" 1 \"grey_L_a\"\n");
        (cat, Tables::default())
    }

    fn ops_of(n: usize) -> Vec<Operative> {
        (0..n).map(|k| op(&format!("Name{k}, A"), &format!("N{k}.act"), "Assault")).collect()
    }

    fn plan_of(n: usize) -> Plan {
        let (cat, tables) = catalogue();
        let (mut plan, ops) = (Plan::default(), ops_of(n));
        for k in 0..n {
            assert!(add_to_roster(&mut plan, &ops, k, None, &cat, &tables));
        }
        plan
    }

    fn headings() -> Vec<String> {
        ["ASSAULT", "SNIPER", "RECON", "DEMOLITIONS", "ELECTRONICS"].map(String::from).to_vec()
    }

    #[test]
    fn a_name_is_written_as_the_plan_writes_it() {
        assert_eq!(plan_name("Domingo Chavez"), "Chavez, Domingo");
        assert_eq!(plan_name("*Choi Byoung-Ryang"), "Choi Byoung-Ryang");
        assert_eq!(plan_name("Cher"), "Cher");
    }

    #[test]
    fn an_actor_file_and_its_profile_make_an_operative() {
        let act = "\"Domingo Chavez\"\t// Actor Name\n\"chavezf.bmp\"\t// Graphic of team member that appears in Team Window\n\"chavezm.bmp\"\t// Graphic of team member that appears in new Team Window\n\"chavezl.bmp\"\t// leader\n100\t// Health\n100\t// Fatigue\n95\t// Agression\n100\t// Leadership\n92\t// Self-control\n97\t// Stamina\n63\t// Sniper\n71\t// Demolitions\n67\t// Electronics\n100\t// Assault\n74\t// Grenades\n100\t// Stealth\n\"chavez.bmp\"\t// Headshot of team member that appears in Content Window\n\"american.bmp\"\t// Nationality flag bitmap\n\"chavez.prf\"\t// Actor profile\n";
        let prf = "\"RCT0047-X0566\"\t// ID\n\"American\"\t// Nationality\n\"Assault\"\t// Specialty\n\"12 January 62\"\t// DOB\n";
        let o = parse_operative("Chavez.act", act, prf);
        assert_eq!((o.name.as_str(), o.face.as_str(), o.headshot.as_str(), o.flag.as_str()), ("Chavez, Domingo", "chavezm.bmp", "chavez", "american"));
        assert_eq!((o.id.as_str(), o.nationality.as_str(), o.specialty.as_str(), o.dob.as_str()), ("RCT0047-X0566", "American", "Assault", "12 January 62"));
        // Assault, demolitions, electronics, grenades, sniper, stealth, aggression, leadership, self-control, stamina
        assert_eq!(o.stats.map(|s| s.unwrap()), [100, 71, 67, 74, 63, 100, 95, 100, 92, 97]);
    }

    #[test]
    fn a_profile_gives_its_nine_lines_and_the_medical_tab_its_rows() {
        let prf = "\"RCT0031-A1044\"\t// ID\n\"Spanish\"\t// Nationality\n\"Assault\"\t// Specialty\n\"07 April 67\"\t// DOB\n\"186 cm\"\t// Height\n\"81 kg\"\t// Weight\n\"Brown\"\t// Hair\n\"Brown\"\t// Eyes\n\"Male\"\t// Gender";
        let o = parse_operative("Arnavisc.act", "\"Santiago Arnavisca\"\t// Actor Name\n", prf);
        assert_eq!((o.id.as_str(), o.nationality.as_str(), o.specialty.as_str(), o.dob.as_str()), ("RCT0031-A1044", "Spanish", "Assault", "07 April 67"));
        assert_eq!((o.height.as_str(), o.weight.as_str(), o.hair.as_str(), o.eyes.as_str(), o.gender.as_str()), ("186 cm", "81 kg", "Brown", "Brown", "Male"));
        let rows = medical_rows(&o, ["D.O.B.", "HEIGHT", "WEIGHT", "HAIR", "EYES", "GENDER"], "---", "READY");
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[0], ("D.O.B.".to_string(), "07 April 67".to_string()));
        assert_eq!(rows[5], ("GENDER".to_string(), "Male".to_string()));
        assert_eq!((rows[7].0.as_str(), rows[9].0.as_str()), ("---", "READY"));
        assert!(rows[6].0.is_empty() && rows[8].0.is_empty());
        assert_eq!(bio_text("Arnavisca, Santiago\r\n\r\nBorn in M\u{e1}laga.\r\n"), "Arnavisca, Santiago\n\nBorn in M\u{e1}laga.");
    }

    // The game's own files, when they are there: a man's profile and biography are read, in Latin-1
    #[test]
    fn the_games_operatives_carry_their_profile_lines_and_biography() {
        let dp = DataPath::plain(std::path::Path::new("."));
        let ops = load(&dp);
        let Some(o) = ops.iter().find(|o| o.actor.eq_ignore_ascii_case("Arnavisc.act")) else { return };
        assert_eq!((o.id.as_str(), o.dob.as_str(), o.height.as_str(), o.weight.as_str(), o.gender.as_str()), ("RCT0031-A1044", "07 April 67", "186 cm", "81 kg", "Male"));
        assert!(o.bio.starts_with("Arnavisca, Santiago") && o.bio.contains("M\u{e1}laga"), "{:?}", &o.bio[..o.bio.len().min(80)]);
        let with = ops.iter().filter(|o| !o.reserve && !o.bio.is_empty()).count();
        let without = ops.iter().filter(|o| !o.reserve && o.bio.is_empty()).count();
        eprintln!("{with} operatives have a biography, {without} have none");
        assert!(with >= 30);
    }

    #[test]
    fn the_list_has_all_five_headings_each_operative_under_his_speciality() {
        // The speciality is matched in capitals to the heading's words; none, or one the table lacks, is
        // an assault one; names are in byte order (capitals first); the reserve ends its group
        let mut ops = vec![op("b", "b.act", "Demolitions"), op("B", "bb.act", "assault"), op("C", "c.act", "Assault"), op("D", "d.act", ""), op("E", "e.act", "Gunner"), op("Rsv", "r.rsv", "Assault")];
        ops[5].reserve = true;
        ops[0].specialty = "DEMOLITIONS".into();
        let h = |k: &'static str| ListRow::Heading(k);
        assert_eq!(list_rows(&ops, &headings()), [
            h("PMRW_ASSAULT"), ListRow::Operative(1), ListRow::Operative(2), ListRow::Operative(3), ListRow::Operative(4), ListRow::Operative(5),
            h("PMRW_SNIPER"), h("PMRW_RECON"), h("PMRW_DEMOLITIONS"), ListRow::Operative(0), h("PMRW_ELECTRONICS"),
        ]);
        // A language whose heading differs puts everyone under the first heading
        let french: Vec<String> = ["ASSAUT", "TIREUR", "RECO", "DEMOL", "ELEC"].map(String::from).to_vec();
        assert_eq!(list_rows(&ops[..1], &french)[..2], [h("PMRW_ASSAULT"), ListRow::Operative(0)]);
        // Who is not available is not listed
        ops[2].hidden = true;
        assert!(!list_rows(&ops, &headings()).contains(&ListRow::Operative(2)));
    }

    #[test]
    fn the_games_roster_is_the_actors_then_each_reserve_eight_times_and_the_rating_is_its_index() {
        let mut ops = ops_of(3);
        ops.extend((0..2).map(|k| Operative { name: format!("RESERVE {k}"), actor: format!("Rsrv{k}.rsv"), specialty: if k == 0 { "Assault".into() } else { "Demolitions".into() }, reserve: true, ..Operative::default() }));
        // Actors by their place; a reserve after the actors, eight places each
        assert_eq!((rating(&ops, 2, 0), rating(&ops, 3, 0), rating(&ops, 3, 1), rating(&ops, 4, 0), rating(&ops, 4, 7)), (2, 3, 4, 11, 18));
        // The shipped plans: the first reserve of 44 actors is 44 and the next 52
        let mut many = ops_of(44);
        many.extend(ops[3..].iter().cloned());
        assert_eq!((rating(&many, 44, 0), rating(&many, 45, 0), rating(&many, 45, 1)), (44, 52, 53));
        // A reserve can be added again: each time his lowest free copy, named for it, rated by it
        let (cat, tables) = catalogue();
        let mut plan = Plan::default();
        for _ in 0..3 {
            assert!(add_to_roster(&mut plan, &ops, 3, None, &cat, &tables));
        }
        assert_eq!(plan.members.iter().map(|m| (m.name.as_str(), m.rating.as_str())).collect::<Vec<_>>(), [("ASSAULT1, RESERVE", "3"), ("ASSAULT2, RESERVE", "4"), ("ASSAULT3, RESERVE", "5")]);
        // A copy taken off is the next one given
        remove_from_roster(&mut plan, 0);
        assert!(add_to_roster(&mut plan, &ops, 3, None, &cat, &tables));
        assert_eq!(plan.members.last().unwrap().name, "ASSAULT1, RESERVE");
        // An actor's rating is his place, and he cannot be added twice
        assert!(add_to_roster(&mut plan, &ops, 1, None, &cat, &tables));
        assert_eq!(plan.members.last().unwrap().rating, "1");
        assert!(!add_to_roster(&mut plan, &ops, 1, None, &cat, &tables));
    }

    #[test]
    fn adding_is_to_the_limit_of_eight_and_for_those_who_can_be_added() {
        let (cat, tables) = catalogue();
        let mut ops = ops_of(12);
        let mut plan = plan_of(8);
        assert_eq!(plan.members.len(), 8);
        // Full: a ninth is not added
        assert!(!add_to_roster(&mut plan, &ops, 9, None, &cat, &tables));
        assert!(remove_from_roster(&mut plan, 3));
        assert_eq!(plan.members.len(), 7);
        // One already on is not added twice
        assert!(!add_to_roster(&mut plan, &ops, 0, None, &cat, &tables));
        // Dead and incapacitated cannot be added, wounded can; a barred row cannot
        for (health, barred, can) in [(0, false, true), (1, false, true), (2, false, false), (3, false, false), (0, true, false)] {
            ops[9].health = health;
            ops[9].barred = barred;
            assert_eq!(can_add(&plan, &ops[9]), can, "health {health} barred {barred}");
        }
        ops[9].health = 3;
        assert!(!add_to_roster(&mut plan, &ops, 9, None, &cat, &tables));
        ops[9].health = 0;
        ops[9].barred = false;
        assert!(add_to_roster(&mut plan, &ops, 9, None, &cat, &tables));
        let m = plan.members.last().unwrap();
        // No kit file: no weapons, the first uniform, on no team
        assert_eq!((m.weapons.as_slice(), m.team, m.equipment[0].0.as_str(), m.uniform.as_str()), (&["none.wpn".to_string(), "none.wpn".to_string()][..], -1, "light_grey.eq", "team_hrt"));
        let ids: std::collections::HashSet<_> = plan.members.iter().map(|m| m.id.clone()).collect();
        assert_eq!(ids.len(), 8);
    }

    #[test]
    fn a_new_members_kit_is_read_from_the_game_types_custom_kit_file_for_his_speciality() {
        assert_eq!(kit_file("hrc", "Assault"), "dk_custom_HRC_assault.kit");
        assert_eq!(kit_file("ASL", "DEMOLITIONS"), "dk_custom_ASL_demo.kit");
        assert_eq!(kit_file("rcn", "recon"), "dk_custom_RCN_recon.kit");
        assert_eq!(kit_file("def", "Electronics"), "dk_custom_DEF_electronics.kit");
        assert_eq!(kit_file("def", "Sniper"), "dk_custom_DEF_sniper.kit");
        // No or unknown speciality: the assault kit
        assert_eq!(kit_file("hrc", ""), "dk_custom_HRC_assault.kit");
        assert_eq!(kit_file("hrc", "Gunner"), "dk_custom_HRC_assault.kit");
        let text = "\"TEAM MEMBER\"\n\"Assault\"\n\"NONE\"\n\"NONE\"\n\"Primary\" \"pw_mp5.wpn\" 5\n\"Secondary\" \"sw_45.wpn\" 3\n\"team_hrt\"\n3\n\"black_M_a\"\n\"black_M_b\"\n\"black_M_c\"\n3\n\"medium_black.eq\" 1\n\"ex_frag.eq\" 3\n\"ex_hbsensor.eq\" 1";
        let (cat, tables) = catalogue();
        let plan = Plan::default();
        let m = new_member(&plan, &op("A, B", "A.act", "Assault"), "A, B".into(), 0, Some(text), &cat, &tables);
        assert_eq!((m.kind.as_str(), m.kit.as_str(), m.weapons.as_slice(), m.magazines.as_slice()), ("TEAM MEMBER", "Assault", &["pw_mp5.wpn".to_string(), "sw_45.wpn".to_string()][..], &[5, 3][..]));
        assert_eq!((m.uniform.as_str(), m.models.as_slice(), m.equipment.len(), m.equipment[1].clone()), ("team_hrt", &["black_M_a".to_string(), "black_M_b".to_string(), "black_M_c".to_string()][..], 3, ("ex_frag.eq".to_string(), 3)));
        // Without the file: the new member's own defaults
        let m = new_member(&plan, &op("A, B", "A.act", "Assault"), "A, B".into(), 0, None, &cat, &tables);
        assert_eq!((m.kit.as_str(), m.head_lines.as_slice()), ("Custom Kit", &["none.bmp".to_string(), "dummy.txt".to_string()][..]));
    }

    #[test]
    fn the_stats_shown_are_lowered_by_wounds_and_fatigue_and_banded() {
        let mut o = Operative { stats: [Some(100), Some(71), Some(67), Some(74), Some(63), Some(100), Some(95), Some(100), Some(92), Some(97)], ..Operative::default() };
        assert_eq!(shown_stats(&o).map(|v| v.unwrap()), [100, 71, 67, 74, 63, 100, 95, 100, 92, 97]);
        // Wound level 2: assault 3, demolitions 2, electronics 1, grenades 5, sniper 2, stealth 4,
        // aggression 0, leadership 1, self-control 3, stamina 6 each (times the level)
        o.wound = 2;
        assert_eq!(shown_stats(&o).map(|v| v.unwrap()), [94, 67, 65, 64, 59, 92, 95, 98, 86, 85]);
        o.fatigued = true;
        assert_eq!(shown_stats(&o)[0], Some(84));
        o.stats[1] = Some(5);
        assert_eq!(shown_stats(&o)[1], Some(0));
        assert_eq!([band(0), band(24), band(25), band(49), band(50), band(74), band(75), band(100)], ["POOR", "POOR", "AVERAGE", "AVERAGE", "GOOD", "GOOD", "EXCELLENT", "EXCELLENT"]);
    }

    #[test]
    fn a_campaign_missions_modifiers_add_remove_and_bar() {
        let mis = "x\n0\t// Number of filtered kits\n\n\n// Roster modifiers\n1\t// restrict\n0\t// only allow\n2\t// Number operatives to add\n\"B\"\n\"Pak Suo-Won\"\n1\t// Number operatives to remove\n\"A\"\n\n1\t// Difficulty\n";
        let m = parse_modifiers(mis).unwrap();
        assert_eq!(m, Modifiers { only_went: true, not_went: false, add: vec!["B".into(), "Pak Suo-Won".into()], remove: vec!["A".into()], weeks: 0 });
        assert!(parse_modifiers("no such section").is_none());
        let mut ops = vec![op("A", "a.act", ""), op("B", "b.act", ""), op("C", "c.act", ""), op("Pak Suo-Won", "p.act", "")];
        ops.iter_mut().for_each(|o| o.hidden = true);
        ops[2].hidden = false;
        ops[2].went_before = true;
        apply_modifiers(&mut ops, &m);
        // B and Pak added, A (not available anyway) removed, C stays; the first flag bars those who did not go
        assert_eq!(ops.iter().map(|o| (o.hidden, o.barred)).collect::<Vec<_>>(), [(true, false), (false, true), (false, false), (false, true)]);
        // `_ALL_` as the one name makes everyone available; the second flag bars those who went
        let mut ops = vec![op("A", "a.act", ""), op("B", "b.act", "")];
        ops.iter_mut().for_each(|o| o.hidden = true);
        ops[1].went_before = true;
        apply_modifiers(&mut ops, &Modifiers { only_went: false, not_went: true, add: vec!["_ALL_".into()], remove: vec![], weeks: 0 });
        assert_eq!(ops.iter().map(|o| (o.hidden, o.barred)).collect::<Vec<_>>(), [(false, false), (false, true)]);
        // A custom mission offers everyone, healthy
        ops[0].health = 3;
        reset_state(&mut ops);
        assert!(ops.iter().all(|o| !o.hidden && !o.barred && o.health == 0));
    }

    #[test]
    fn the_weeks_since_the_last_mission_are_read_from_the_mission_file() {
        assert_eq!(parse_weeks("x\n9\t// Number of weeks since last mission\n"), 9);
        assert_eq!(parse_weeks("no such line"), 0);
    }

    fn slots_of(ops: &[Operative]) -> Vec<Slot> {
        ops.iter().flat_map(|o| (0..if o.reserve { RESERVE_COPIES } else { 1 }).map(move |copy| Slot { file: o.actor.clone(), reserve: o.reserve, copy })).collect()
    }

    fn saved(name: &str, health: u32, wound: u32, available: bool) -> crate::campaign_save::RosterEntry {
        crate::campaign_save::RosterEntry { name: name.into(), health, wound, carry_a: 4, fatigued: true, carry_b: 1, went_last: false, available }
    }

    #[test]
    fn the_weeks_rule_heals_the_saved_roster_before_the_modifiers_apply() {
        let mut a = op("A", "a.act", "");
        a.stats[STAMINA_AT] = Some(50);
        let mut ops = vec![a, op("B", "b.act", ""), op("Assault", "r.rsv", "")];
        ops[1].stats[STAMINA_AT] = Some(50);
        ops[2].reserve = true;
        let entries = [saved("a.act", 2, 7, true), saved("B.act", 3, 7, true), saved("r.rsv", 1, 3, true)];
        let mods = Modifiers { remove: vec!["B".into()], weeks: 3, ..Modifiers::default() };
        start_state(&mut ops, Some(&entries), Some(&mods));
        // A: wound 7 - 3 = 4, under stamina 50 / 10 = 5: wounded, no longer tired
        assert_eq!((ops[0].health, ops[0].wound, ops[0].fatigued, ops[0].hidden), (1, 4, false, false));
        // B: dead stays dead and wounded as he was, but the modifiers remove him
        assert_eq!((ops[1].health, ops[1].wound, ops[1].hidden), (3, 7, true));
        // A reserve is whole again
        assert_eq!((ops[2].health, ops[2].wound), (0, 0));
        // No weeks: nothing heals
        start_state(&mut ops, Some(&entries), Some(&Modifiers::default()));
        assert_eq!((ops[0].health, ops[0].wound, ops[0].fatigued), (2, 7, true));
    }

    #[test]
    fn what_the_planning_page_offers_is_what_the_action_start_saves() {
        let mut a = op("A", "a.act", "");
        a.stats[STAMINA_AT] = Some(80);
        let mut ops = vec![a, op("B", "b.act", "")];
        let entries = [saved("a.act", 1, 5, true), saved("b.act", 0, 0, false)];
        let mods = Modifiers { add: vec!["B".into()], weeks: 2, ..Modifiers::default() };
        start_state(&mut ops, Some(&entries), Some(&mods));
        let at_start = roster_at_start(&ops, &slots_of(&ops), &entries, &mods);
        // The same men in the same state: the page's operatives and the entries to save
        for (o, e) in ops.iter().zip(&at_start) {
            assert_eq!((o.health as u32, o.wound, o.fatigued, !o.hidden), (e.health, e.wound, e.fatigued, e.available), "{}", o.name);
        }
        assert_eq!((at_start[0].wound, at_start[0].carry_a, at_start[1].available), (3, 3, true));
    }

    /// A real campaign's save through the planning entry with weeks since the last mission: CL02 of Rainbow Six
    /// says 9, so a wound saved in its roster is 9 lower, and the state the page offers is what the action's
    /// start would save. Reads the install named by RR_BO_INSTALL (or ~/rr-bo-install), and passes with none.
    #[test]
    fn a_shipped_campaign_save_enters_planning_with_its_weeks_applied() {
        let Some(install) = std::env::var_os("RR_BO_INSTALL").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("rr-bo-install"))).filter(|p| p.is_dir()) else { return };
        let dp = DataPath::made_for(&install, crate::gamedata::Play::Campaign("Rainbow Six"));
        let mis = std::fs::read(dp.find("mission/CL02.mis").expect("CL02.mis")).unwrap();
        let mis = String::from_utf8_lossy(&mis);
        let mods = Modifiers { weeks: parse_weeks(&mis), ..parse_modifiers(&mis).unwrap_or_default() };
        assert_eq!(mods.weeks, 9);
        let bytes = std::fs::read(install.join("mods/Rainbow Six/save/camp0000/CL02.sav")).unwrap();
        let sav = crate::campaign_save::SaveFile::parse(&bytes).unwrap();
        let (slots, _) = slots(&dp);
        let mut entries = by_position(&slots, &sav.roster);
        let mut ops = load(&dp);
        let first = ops.iter().find(|o| !o.reserve && o.stats[STAMINA_AT].is_some()).unwrap().actor.clone();
        let stamina = ops.iter().find(|o| o.actor == first).unwrap().stats[STAMINA_AT].unwrap();
        // A man wounded 12 times over, incapacitated, tired
        let k = entries.iter().position(|e| e.name.eq_ignore_ascii_case(&first)).unwrap();
        (entries[k].health, entries[k].wound, entries[k].carry_a, entries[k].fatigued) = (2, 12, 6, true);
        start_state(&mut ops, Some(&entries), Some(&mods));
        let o = ops.iter().find(|o| o.actor == first).unwrap();
        // 12 less 9 weeks is 3: wounded when that is under his stamina / 10, else as he was
        let expected = if (3_i64) < i64::from(stamina) / 10 { 1 } else { 2 };
        assert_eq!((o.wound, o.health, o.fatigued), (3, expected, false), "{first} with stamina {stamina}");
        let at_start = roster_at_start(&ops, &slots, &entries, &mods);
        for (o, e) in ops.iter().filter(|o| !o.reserve).zip(at_start.iter()) {
            assert_eq!((o.health as u32, o.wound, o.fatigued, !o.hidden), (e.health, e.wound, e.fatigued, e.available), "{}", o.name);
        }
        assert_eq!(at_start[k].carry_a, 1, "6 less nine weeks of a half is 1.5, truncated");
    }

    #[test]
    fn a_reserve_is_always_offered_whole_and_each_copy_is_added_or_removed_by_its_own_name() {
        let mut r = op("Assault", "r.rsv", "Assault");
        r.reserve = true;
        let mut ops = vec![r];
        let slots = slots_of(&ops);
        assert_eq!(slots.len(), RESERVE_COPIES);
        // Every copy saved wounded and unavailable
        let entries: Vec<_> = (0..RESERVE_COPIES).map(|_| saved("r.rsv", 2, 4, false)).collect();
        let mods = Modifiers { add: vec!["ASSAULT3, RESERVE".into(), "ASSAULT4, RESERVE".into()], remove: vec!["ASSAULT4, RESERVE".into()], ..Modifiers::default() };
        start_state(&mut ops, Some(&entries), Some(&mods));
        assert_eq!((ops[0].hidden, ops[0].health, ops[0].wound), (false, 0, 0), "offered and whole whatever the copies are");
        let at_start = roster_at_start(&ops, &slots, &entries, &mods);
        let available: Vec<bool> = at_start.iter().map(|e| e.available).collect();
        assert_eq!(available, [false, false, true, false, false, false, false, false], "copy 3 added, copy 4 added then removed");
        assert!(at_start.iter().all(|e| e.health == 0 && e.wound == 0), "the weeks rule zeroes each copy at every entry");
    }

    #[test]
    fn a_member_goes_to_a_team_last_and_leaves_the_one_he_was_on() {
        let mut plan = plan_of(5);
        assert!(add_to_team(&mut plan, 0, 0));
        assert!(add_to_team(&mut plan, 1, 0));
        assert!(add_to_team(&mut plan, 2, 1));
        assert_eq!(team_members(&plan, 0), [0, 1]);
        assert_eq!(unassigned(&plan), 2);
        // Moving 0 to red takes him off blue
        assert!(add_to_team(&mut plan, 0, 1));
        assert_eq!((team_members(&plan, 0), team_members(&plan, 1)), (vec![1], vec![2, 0]));
        // Already there, or the team full: no
        assert!(!add_to_team(&mut plan, 0, 1));
        for k in [3, 4] {
            assert!(add_to_team(&mut plan, k, 2));
        }
        assert!(!can_add_to_team(&plan, 1, 99));
        // The plan has a block for each team that has members
        assert!(plan.teams.iter().any(|t| t.number == 2));
    }

    #[test]
    fn a_promotion_keeps_the_player_on_the_man_at_the_head_of_his_team() {
        let mut plan = plan_of(3);
        for k in 0..2 {
            assert!(add_to_team(&mut plan, k, 0));
        }
        assert!(add_to_team(&mut plan, 2, 1));
        plan.members[0].avatar = true;
        assert!(promote(&mut plan, 1));
        assert_eq!(plan.members.iter().map(|m| m.avatar).collect::<Vec<_>>(), [false, true, false]);
        // Another team's promotion leaves the player where he is
        assert!(add_to_team(&mut plan, 0, 1));
        promote(&mut plan, 0);
        assert!(plan.members[1].avatar && !plan.members[0].avatar);
    }

    #[test]
    fn promoting_moves_a_member_up_one_place_and_the_first_leads() {
        let mut plan = plan_of(4);
        for k in 0..4 {
            assert!(add_to_team(&mut plan, k, 0));
        }
        assert_eq!(team_members(&plan, 0), [0, 1, 2, 3]);
        assert!(!can_promote(&plan, 0), "the first place has none above");
        // Up one: the fourth swaps with the third, and needs more presses to lead
        assert!(promote(&mut plan, 3));
        assert_eq!(team_members(&plan, 0), [0, 1, 3, 2]);
        assert!(promote(&mut plan, 3));
        assert_eq!(team_members(&plan, 0), [0, 3, 1, 2]);
        assert!(promote(&mut plan, 3));
        assert_eq!(team_members(&plan, 0), [3, 0, 1, 2]);
        // The game's own rule, applied to the slots written, gives the same order
        let refs: Vec<&Member> = plan.members.iter().collect();
        assert_eq!(crate::plan::team_order(&refs), [3, 0, 1, 2]);
        assert!(!promote(&mut plan, 3));
        // Removing one keeps the rest in order
        assert!(remove_from_roster(&mut plan, 0));
        assert_eq!(team_members(&plan, 0).iter().map(|k| plan.members[*k].name.clone()).collect::<Vec<_>>(), ["Name3, A", "Name1, A", "Name2, A"]);
    }

    #[test]
    fn the_next_arrows_are_blocked_until_the_pages_are_done() {
        let mut plan = plan_of(2);
        assert!(roster_next(&plan));
        assert!(!roster_next(&Plan::default()));
        assert!(!team_next(&Plan::default()), "no operative, no way on");
        assert!(!team_next(&plan));
        assert_eq!(next_unassigned(&plan), Some(0));
        add_to_team(&mut plan, 0, 0);
        assert_eq!(next_unassigned(&plan), Some(1));
        assert!(!team_next(&plan));
        add_to_team(&mut plan, 1, 3);
        assert!(team_next(&plan));
        assert_eq!(next_unassigned(&plan), None);
    }

    // Going to action deals the plan's teams as the pages left them: who is on a team, who leads, and
    // the first on the roster standing on the start point
    #[test]
    fn the_game_deals_the_teams_as_the_pages_leave_them() {
        let mut plan = plan_of(4);
        for k in 0..4 {
            assert!(add_to_team(&mut plan, k, if k < 3 { 0 } else { 1 }));
        }
        for t in &mut plan.teams {
            t.starts = vec![([100.0 + 1000.0 * t.number as f32, 0.0, 100.0], 0)];
        }
        let rule = crate::plan::StartRule::live(1);
        let names = |plan: &Plan, team: usize| plan.team_plans(rule).into_iter().find(|t| t.number == team as u32).unwrap().members.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&plan, 0), ["Name0, A", "Name1, A", "Name2, A"]);
        assert_eq!(names(&plan, 1), ["Name3, A"]);
        // Promote the third: he goes up one place, and the game's order of the team says so
        assert!(promote(&mut plan, 2));
        assert_eq!(names(&plan, 0), ["Name0, A", "Name2, A", "Name1, A"]);
        // The team that lost a member is dealt without him
        assert!(add_to_team(&mut plan, 0, 1));
        assert_eq!(names(&plan, 0), ["Name2, A", "Name1, A"]);
        assert_eq!(names(&plan, 1), ["Name3, A", "Name0, A"]);
    }

    #[test]
    fn every_order_of_a_team_can_be_written_into_the_slots() {
        // Whatever the file's order, the order wanted comes back from the game's rule
        let all = [[0usize, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
        for file in all {
            for want in all {
                let mut plan = plan_of(3);
                plan.members = file.iter().map(|k| plan.members[*k].clone()).collect();
                for m in &mut plan.members {
                    m.team = 0;
                }
                // `want` names members by their number in their name
                let named: Vec<usize> = want.iter().map(|w| plan.members.iter().position(|m| m.name == format!("Name{w}, A")).unwrap()).collect();
                set_team_order(&mut plan, 0, &named);
                assert_eq!(team_members(&plan, 0), named, "file {file:?} want {want:?}");
            }
        }
    }

    #[test]
    fn tiles_rows_and_boxes_are_where_the_page_puts_them() {
        assert_eq!(tile_at([30.0, 50.0], 8), Some(0));
        assert_eq!(tile_at([150.0, 100.0], 8), Some(7));
        assert_eq!(tile_at([150.0, 100.0], 4), None);
        assert_eq!(row_at([60.0, 110.0], 8), Some(1));
        assert_eq!(member_rect(3, 1), [433.0, 222.0 + 25.0 + 36.0, 154.0, 36.0]);
        assert_eq!(short_name("Chavez, Domingo"), "Cha");
    }

    // The operatives of the game's own data, when it is there: each shipped plan's members are among
    // them, named as the plan names them
    #[test]
    fn the_shipped_plans_members_are_the_operatives_the_actor_files_name() {
        let dp = DataPath::plain(std::path::Path::new("."));
        let ops = load(&dp);
        if ops.len() < 20 {
            return;
        }
        let (mut seen, mut same, mut rated, mut reserves, mut reserves_rated) = (0, 0, 0, 0, 0);
        for e in std::fs::read_dir("data/plan").into_iter().flatten().flatten() {
            let Ok(plan) = crate::plan::read(&e.path()) else { continue };
            for m in &plan.members {
                let Some(k) = ops.iter().position(|o| o.actor.eq_ignore_ascii_case(&m.actor)) else { continue };
                let o = &ops[k];
                if o.reserve {
                    // A reserve's rating is one of the eight places after the actors', and his name says which
                    reserves += 1;
                    let copy = m.rating.parse::<usize>().ok().and_then(|r| r.checked_sub(rating(&ops, k, 0)));
                    reserves_rated += usize::from(copy.is_some_and(|c| c < RESERVE_COPIES && m.name == reserve_name(o, c)));
                } else {
                    seen += 1;
                    same += usize::from(o.name == m.name && o.face.eq_ignore_ascii_case(&m.face));
                    rated += usize::from(m.rating == k.to_string());
                }
            }
        }
        eprintln!("shipped plans: {same} of {seen} members are named and faced as their actor file says, {rated} rated by their place; {reserves_rated} of {reserves} reserves rated and named by their copy");
        assert!(seen > 100 && same * 10 >= seen * 9, "{same} of {seen}");
        assert!(reserves == 0 || reserves_rated * 10 >= reserves * 9, "{reserves_rated} of {reserves} reserves");
    }

    #[test]
    fn a_lone_wolf_or_hunt_custom_man_gets_the_asl_kit() {
        // Assault, Lone Wolf and Terrorist Hunt share the ASL set; the others have their own
        for (ext, set) in [("asl", "ASL"), ("lwf", "ASL"), ("tht", "ASL"), ("hrc", "HRC"), ("def", "DEF"), ("rcn", "RCN"), ("LWF", "ASL")] {
            assert_eq!(custom_kit_type(ext), Some(set), "{ext}");
            assert_eq!(default_kit_for(&KitSource::Custom(ext.to_string()), "Demolitions"), format!("dk_custom_{set}_demo.kit"));
        }
        assert_eq!(custom_kit_type("mul"), None, "a multiplayer type has no custom kits");
        assert_eq!(default_kit_for(&KitSource::Custom("lwf".into()), "Nobody"), "dk_custom_ASL_assault.kit", "no match is Assault");
        assert_eq!(kit_file("tht", "Sniper"), "dk_custom_ASL_sniper.kit");
    }

    #[test]
    fn a_campaign_man_gets_the_records_kit_for_his_specialty() {
        let text = "// h\n3\t// total\n2\t// campaign\n\"a.mis\"\n\"a.brf\"\n\"a.int\"\n\"a.spl\"\n\"k1\"\t\"k2\"\t\"k3\"\t\"k4\"\t\"k5\"\n\"CL07.mis\"\n\"b.brf\"\n\"b.int\"\n\"b.spl\"\n\"dk_recon02.kit\" \"dk_assault02.kit\" \"dk_demo02.kit\" \"dk_elec02.kit\" \"dk_sniper02.kit\"\n\"tutorial.pln\"\n";
        let kits = super::super::content::default_kits(text);
        assert_eq!(kits.len(), 2);
        assert_eq!(kits[1].0, "CL07.mis");
        let source = KitSource::Campaign(kits[1].1.clone());
        // The record's order is the specialty index: recon, assault, demolitions, electronics, sniper
        for (spec, file) in [("Recon", "dk_recon02.kit"), ("Assault", "dk_assault02.kit"), ("Demolitions", "dk_demo02.kit"), ("Electronics", "dk_elec02.kit"), ("Sniper", "dk_sniper02.kit"), ("Nobody", "dk_assault02.kit")] {
            assert_eq!(default_kit_for(&source, spec), file, "{spec}");
        }
    }

    #[test]
    fn roster_cap_is_the_levels_at_4_and_4_x_size_above() {
        // At the game's own four: the level's cap (eight, a MaxOperatives count, LONE WOLF's one)
        assert_eq!(roster_cap(4, MOST_ON_ROSTER), 8);
        assert_eq!(roster_cap(4, 6), 6);
        assert_eq!(roster_cap(4, 1), 1);
        // Above it: four teams of that size
        assert_eq!(roster_cap(5, MOST_ON_ROSTER), 20);
        assert_eq!(roster_cap(6, MOST_ON_ROSTER), 24);
        assert_eq!(roster_cap(6, 6), 24);
        // The roster takes as many as the cap says
        let (cat, tables) = catalogue();
        let ops = ops_of(25);
        let mut plan = Plan::default();
        let added = (0..25).filter(|&k| add_to_roster_up_to(&mut plan, &ops, k, None, &cat, &tables, roster_cap(6, MOST_ON_ROSTER))).count();
        assert_eq!(added, 24);
        let mut plan = Plan::default();
        let added = (0..25).filter(|&k| add_to_roster(&mut plan, &ops, k, None, &cat, &tables)).count();
        assert_eq!(added, MOST_ON_ROSTER, "the setting at the game's four keeps the eight");
    }

    #[test]
    fn a_six_a_team_plan_at_the_settings_four_has_room_for_all() {
        // A plan file's 24 (made at six), read with the setting at four
        let plan = Plan { members: (0..24).map(|k| crate::plan::Member { name: format!("M{k}"), team: (k / 6) as i32, slot: (k % 6) as i32, ..crate::plan::Member::default() }).collect(), ..Plan::default() };
        assert_eq!(crate::plan::team_size(), crate::plan::TEAM_SIZE);
        assert_eq!(roster_room_of(&plan, MOST_ON_ROSTER), 24);
        assert_eq!(roster_room_of(&plan_of(3), MOST_ON_ROSTER), MOST_ON_ROSTER);
    }

    #[test]
    fn the_team_page_box_holds_six_at_size_six() {
        let mut plan = plan_of(7);
        for k in 0..6 {
            assert!(add_to_team_of(&mut plan, k, 0, 6), "member {k} goes on");
        }
        assert!(!add_to_team_of(&mut plan, 6, 0, 6), "a seventh has no room");
        assert_eq!(team_members(&plan, 0).len(), 6);
        // At the game's four a fifth has no room, as today
        let mut four = plan_of(5);
        for k in 0..4 {
            assert!(add_to_team(&mut four, k, 1));
        }
        assert!(!add_to_team(&mut four, 4, 1) && !can_add_to_team_of(&four, 4, 1, 4));
        // The six rows share the box the four fill, one under another, and at four they are today's
        let (top, bottom) = (member_rect(0, 0)[1], member_rect(0, MOST_ON_TEAM - 1)[1] + BOX_ROW);
        for n in 0..6 {
            let r = member_rect_of(0, n, 6);
            assert!(r[1] >= top && r[1] + r[3] <= bottom + 0.01, "row {n}: {r:?}");
            if n > 0 {
                let above = member_rect_of(0, n - 1, 6);
                assert!(r[1] + 0.01 >= above[1] + above[3], "row {n} under row {}", n - 1);
            }
        }
        for n in 0..MOST_ON_TEAM {
            assert_eq!(member_rect_of(2, n, 4), member_rect(2, n));
        }
        assert_eq!(member_at_of([member_rect_of(0, 5, 6)[0] + 2.0, member_rect_of(0, 5, 6)[1] + 2.0], &plan, 6), Some(team_members(&plan, 0)[5]));
    }

    #[test]
    fn the_roster_tiles_and_the_team_pages_rows_hold_the_roster_cap() {
        for cap in [20, 24] {
            let tiles: Vec<[f32; 4]> = (0..cap).map(|n| tile_rect_of(n, cap)).collect();
            let rows: Vec<[f32; 4]> = (0..cap).map(|n| row_rect_of(n, cap)).collect();
            // Within the area the eight take, none over another
            let (tile_end, row_end) = (tile_rect(MOST_ON_ROSTER - 1), row_rect(MOST_ON_ROSTER - 1));
            for (a, list, end) in [("tile", &tiles, tile_end), ("row", &rows, row_end)] {
                for (i, r) in list.iter().enumerate() {
                    assert!(r[0] >= tile_rect(0)[0].min(row_rect(0)[0]) && r[1] + r[3] <= end[1] + end[3] + 0.01, "{a} {i}: {r:?}");
                    for (j, q) in list.iter().enumerate().skip(i + 1) {
                        let apart = r[0] + r[2] <= q[0] + 0.01 || q[0] + q[2] <= r[0] + 0.01 || r[1] + r[3] <= q[1] + 0.01 || q[1] + q[3] <= r[1] + 0.01;
                        assert!(apart, "{a}s {i} and {j} overlap: {r:?} {q:?}");
                    }
                }
            }
            assert_eq!(tile_at_of([tiles[cap - 1][0] + 1.0, tiles[cap - 1][1] + 1.0], cap, cap), Some(cap - 1));
            assert_eq!(row_at_of([rows[cap - 1][0] + 1.0, rows[cap - 1][1] + 1.0], cap, cap), Some(cap - 1));
        }
        for n in 0..MOST_ON_ROSTER {
            assert_eq!((tile_rect_of(n, MOST_ON_ROSTER), row_rect_of(n, MOST_ON_ROSTER)), (tile_rect(n), row_rect(n)));
        }
    }

}

#[cfg(test)]
mod layer_tests {
    use super::*;

    /// A layered install (the base: a, b, c and a reserve; a mod over it: b, d): the game's places are a0 b1 c2 b3 d4, the
    /// reserve's eight from 5
    fn layered() -> (tempfile::TempDir, Vec<Operative>) {
        let temp = tempfile::tempdir().unwrap();
        let roots = ["mod", "data"].map(|name| temp.path().join(name));
        for (root, files) in roots.iter().zip([&["b.act", "d.act"][..], &["a.act", "b.act", "c.act", "x.rsv"]]) {
            let dir = root.join("actor");
            std::fs::create_dir_all(&dir).unwrap();
            for name in files {
                std::fs::write(dir.join(name), format!("\"{name}\"\t// Actor Name\n")).unwrap();
            }
        }
        let dp = DataPath::from_parts(roots.to_vec(), Vec::new(), temp.path().to_path_buf());
        let ops = load(&dp);
        (temp, ops)
    }

    fn catalogue() -> (Catalogue, Tables) {
        (Catalogue::of(Vec::new(), Vec::new(), Vec::new(), Vec::new()), Tables::default())
    }

    #[test]
    fn a_man_and_a_reserve_are_rated_by_their_places_in_a_layered_install() {
        let (_t, ops) = layered();
        let actors: Vec<&str> = ops.iter().map(|o| o.actor.as_str()).collect();
        assert_eq!(actors, ["a.act", "c.act", "b.act", "d.act", "x.rsv"]);
        let (cat, tables) = catalogue();
        let mut plan = Plan::default();
        // b of the mod is the game's place 3, d is 4, the reserve's first copy is 5 (not the offered list's own 4)
        for k in [2, 3, 4, 4] {
            assert!(add_to_roster(&mut plan, &ops, k, None, &cat, &tables));
        }
        let rated: Vec<&str> = plan.members.iter().map(|m| m.rating.as_str()).collect();
        assert_eq!(rated, ["3", "4", "5", "6"]);
    }

    #[test]
    fn swapping_a_man_in_rates_him_by_his_place_too() {
        let (_t, ops) = layered();
        let (cat, tables) = catalogue();
        let mut plan = Plan::default();
        assert!(add_to_roster(&mut plan, &ops, 0, None, &cat, &tables));
        assert!(crate::launcher::roster_model::swap_in(&mut plan, 0, &ops, 3, None, &cat, &tables));
        assert_eq!(plan.members[0].rating, "4", "d is the game's place 4");
        assert!(crate::launcher::roster_model::swap_in(&mut plan, 0, &ops, 4, None, &cat, &tables));
        assert_eq!(plan.members[0].rating, "5", "a reserve's first copy");
    }

    #[test]
    fn mod_loading_roster_lists_base_first_and_reserves_last() {
        let temp = tempfile::tempdir().unwrap();
        let roots = ["mod", "ops", "down", "rainbow", "data"].map(|name| temp.path().join(name));
        for (root, files) in roots.iter().zip([
            &["a.act", "a.rsv"][..], &["b.act"], &["c.act"], &["d.act"], &["z.act", "e.act", "z.rsv"],
        ]) {
            let dir = root.join("actor");
            std::fs::create_dir_all(&dir).unwrap();
            for name in files {
                std::fs::write(dir.join(name), format!("{name} // Actor Name\n")).unwrap();
            }
        }
        let dp = DataPath::from_parts(roots.to_vec(), Vec::new(), temp.path().to_path_buf());
        let ops = load(&dp);
        let names: Vec<_> = ops.iter().map(|o| o.actor.as_str()).collect();
        assert_eq!(names, ["e.act", "z.act", "d.act", "c.act", "b.act", "a.act", "z.rsv", "a.rsv"]);
    }
}

#[cfg(test)]
mod slot_tests {
    use super::*;

    fn dp_of(layers: &[(&str, &[&str])]) -> (tempfile::TempDir, DataPath) {
        let temp = tempfile::tempdir().unwrap();
        let mut roots = Vec::new();
        for (name, files) in layers {
            let dir = temp.path().join(name);
            std::fs::create_dir_all(dir.join("actor")).unwrap();
            for f in *files {
                std::fs::write(dir.join("actor").join(f), "x").unwrap();
            }
            roots.push(dir);
        }
        // The first root is the one searched first: the walk starts at the last
        let dp = DataPath::from_parts(roots, Vec::new(), temp.path().to_path_buf());
        (temp, dp)
    }

    #[test]
    fn the_roster_is_every_actor_file_then_every_reserve_eight_times_base_first_and_names_in_capitals_order() {
        let (_t, dp) = dp_of(&[("mod", &["d.act", "Q.rsv"]), ("pack", &["b.act", "A.act", "_x.act"]), ("data", &["c.act", "R.rsv"])]);
        let (slots, acts) = slots(&dp);
        let names: Vec<(&str, usize)> = slots.iter().map(|s| (s.file.as_str(), s.copy)).collect();
        assert_eq!(&names[..6], [("c.act", 0), ("A.act", 0), ("b.act", 0), ("_x.act", 0), ("d.act", 0), ("R.rsv", 0)]);
        assert_eq!(acts, 5);
        assert_eq!(slots.len(), 5 + 16);
        assert_eq!(slots[5..13].iter().map(|s| (s.file.as_str(), s.copy)).collect::<Vec<_>>(), (0..8).map(|c| ("R.rsv", c)).collect::<Vec<_>>());
        assert!(slots[13..].iter().all(|s| s.file == "Q.rsv" && s.reserve));
    }

    #[test]
    fn two_spellings_of_a_name_in_one_folder_are_one_place() {
        let (_t, dp) = dp_of(&[("data", &["a.act", "A.ACT", "r.rsv", "R.rsv"])]);
        let (slots, acts) = slots(&dp);
        assert_eq!(acts, 1);
        assert_eq!(slots.len(), 1 + RESERVE_COPIES);
    }

    #[test]
    fn a_file_in_two_folders_makes_two_entries_and_the_limit_is_tested_before_each_file() {
        let many: Vec<String> = (0..98).map(|n| format!("f{n:03}.act")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let (_t, dp) = dp_of(&[("pack", &["f000.act", "a.rsv", "b.rsv"]), ("data", &refs)]);
        let (slots, acts) = slots(&dp);
        // 98 of data's, then the pack's f000 again: 99; the first reserve is tested at 99 and gives eight, the second at 107
        assert_eq!(acts, 99);
        assert_eq!(slots.iter().filter(|s| s.file == "f000.act").count(), 2);
        assert_eq!(slots.len(), 99 + 8, "the second reserve file finds the count past the limit");
    }

    /// The saves the game ships hold the roster it built: Rainbow Six 70 / 30, Take Down 84 / 44. Reads the
    /// install named by RR_BO_INSTALL, and passes with none
    #[test]
    fn the_shipped_saves_come_out_of_our_roster_build() {
        let Some(install) = std::env::var_os("RR_BO_INSTALL").map(std::path::PathBuf::from) else { return };
        for (pack, chain, save, count, second) in [("Rainbow Six", &["Rainbow Six"][..], "CL01.sav", 70, 30), ("Take Down", &["Rainbow Six", "Take Down"][..], "TM01.sav", 84, 44)] {
            let bytes = std::fs::read(install.join("mods").join(pack).join("save/camp0000").join(save)).unwrap();
            let sav = crate::campaign_save::SaveFile::parse(&bytes).unwrap();
            let mut roots: Vec<_> = chain.iter().rev().map(|m| install.join("mods").join(m)).collect();
            roots.push(install.join("data"));
            let (slots, acts) = slots(&DataPath::from_parts(roots, Vec::new(), install.clone()));
            assert_eq!((slots.len(), acts as u32, sav.roster.len() as u32, sav.roster_second), (count, second, count as u32, second), "{pack}");
            for (k, (slot, e)) in slots.iter().zip(&sav.roster).enumerate() {
                assert!(slot.file.eq_ignore_ascii_case(&e.name), "{pack} place {k}: {} against {}", slot.file, e.name);
            }
        }
    }

    #[test]
    fn an_actor_file_is_read_as_latin_1_like_the_profile_and_the_bio() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("data/actor")).unwrap();
        let mut bytes = b"\"Zo".to_vec();
        bytes.push(0xe9);
        bytes.extend_from_slice(b" Smith\"\t// Actor Name\n");
        std::fs::write(dir.path().join("data/actor/zoe.act"), bytes).unwrap();
        let ops = load(&DataPath::plain(dir.path()));
        assert_eq!(ops.first().map(|o| o.name.as_str()), Some("Smith, Zo\u{e9}"));
    }
}
