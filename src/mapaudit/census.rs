//! Class 7 of the map audit: a feature census. For every level and every mission file it records
//! which features the file uses, with the value seen (a door's animation type, a room's flag bit,
//! a plan step, a victory condition line), and says whether the engine handles that value.
//!
//! The verdict comes from the code and nowhere else: a value is "handled" when a match arm, a
//! constant or a function the game runs names it; "read, not used" when a reader keeps it and no
//! code looks at it; "skipped by the reader" when the reader drops it; and "undetermined" when the
//! code does not say. What the retail game does with a value is not settled here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::{map, mission, objectives};

/// What the engine does with one value of a feature
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Handling {
    Handled,
    /// A reader keeps the value and no code looks at it
    ReadNotUsed,
    /// A reader drops the value (or the file's record) as it reads
    Skipped,
    /// The code does not say
    Unknown,
}

impl Handling {
    pub fn label(self) -> &'static str {
        match self {
            Handling::Handled => "handled",
            Handling::ReadNotUsed => "read, not used",
            Handling::Skipped => "skipped by the reader",
            Handling::Unknown => "unknown",
        }
    }

    pub fn is_gap(self) -> bool {
        self != Handling::Handled
    }
}

/// One value of one feature, and who uses it
#[derive(Clone, Debug)]
pub struct Row {
    pub handling: Handling,
    pub note: String,
    /// The levels and missions that use it ("level CL08", "mission CL01_HRC"), with how many times
    pub users: BTreeMap<String, usize>,
}

/// The census: every (feature, value) seen, and the levels and missions it was seen in
#[derive(Clone, Debug, Default)]
pub struct Census {
    pub rows: BTreeMap<(String, String), Row>,
    /// Every level and mission looked at
    pub looked_at: BTreeSet<String>,
}

/// One line of the ranked table
#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub feature: String,
    pub value: String,
    pub handling: Handling,
    pub note: String,
    /// How many levels and missions use it
    pub users: usize,
    /// How many times it is used in all
    pub uses: usize,
    /// Up to `EXAMPLES` of the users, in name order
    pub examples: Vec<String>,
}

/// The users each ranked row names
pub const EXAMPLES: usize = 5;

impl Census {
    /// Record that `user` (a level or a mission) uses `value` of `feature`. The first verdict and
    /// note given for a (feature, value) stay.
    pub fn add(&mut self, user: &str, feature: &str, value: &str, handling: Handling, note: &str) {
        self.looked_at.insert(user.to_string());
        let row = self.rows.entry((feature.to_string(), value.to_string())).or_insert_with(|| Row { handling, note: note.to_string(), users: BTreeMap::new() });
        *row.users.entry(user.to_string()).or_default() += 1;
    }

    /// Note that `user` was looked at, though it may use nothing worth a row
    pub fn saw(&mut self, user: &str) {
        self.looked_at.insert(user.to_string());
    }

    /// The values the engine does not handle, the most used first
    pub fn ranked(&self) -> Vec<Ranked> {
        let mut out: Vec<Ranked> = self.rows.iter().filter(|(_, r)| r.handling.is_gap()).map(|((feature, value), r)| Ranked {
            feature: feature.clone(),
            value: value.clone(),
            handling: r.handling,
            note: r.note.clone(),
            users: r.users.len(),
            uses: r.users.values().sum(),
            examples: r.users.keys().take(EXAMPLES).cloned().collect(),
        }).collect();
        out.sort_by(|a, b| b.users.cmp(&a.users).then(b.uses.cmp(&a.uses)).then(a.feature.cmp(&b.feature)).then(a.value.cmp(&b.value)));
        out
    }

    /// Whether a name given on the command line (any case, with or without "level " or "mission ")
    /// is this user
    pub fn is_user(user: &str, name: &str) -> bool {
        let short = user.split_once(' ').map_or(user, |(_, s)| s);
        user.eq_ignore_ascii_case(name) || short.eq_ignore_ascii_case(name)
    }

    /// Every feature and value one level or mission uses (the users whose name is `name`)
    pub fn of_user(&self, name: &str) -> Vec<(&str, &str, Handling, usize, &str)> {
        let mut out = Vec::new();
        for ((feature, value), r) in &self.rows {
            for (user, n) in &r.users {
                if Census::is_user(user, name) {
                    out.push((feature.as_str(), value.as_str(), r.handling, *n, user.as_str()));
                }
            }
        }
        out
    }

    /// The report: the ranked table, the totals by verdict, and the per-map lists asked for
    pub fn render(&self, per_map: &[String]) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let levels = self.looked_at.iter().filter(|u| u.starts_with("level ")).count();
        let missions = self.looked_at.iter().filter(|u| u.starts_with("mission ")).count();
        let _ = writeln!(out, "## Class 7: feature census\n");
        let _ = writeln!(out, "{levels} levels and {missions} missions looked at; {} feature values seen. A verdict comes from the code only: \"handled\" is a match arm, constant or function the game runs; \"read, not used\" is a field a reader keeps that no code looks at; \"skipped by the reader\" is what a reader drops; \"unknown\" is what the code does not say.\n", self.rows.len());
        let _ = writeln!(out, "### Totals by verdict\n");
        let _ = writeln!(out, "| verdict | values | users of them (summed) |\n|---|---|---|");
        for h in [Handling::Skipped, Handling::ReadNotUsed, Handling::Unknown, Handling::Handled] {
            let rows: Vec<&Row> = self.rows.values().filter(|r| r.handling == h).collect();
            let _ = writeln!(out, "| {} | {} | {} |", h.label(), rows.len(), rows.iter().map(|r| r.users.len()).sum::<usize>());
        }
        let ranked = self.ranked();
        let _ = writeln!(out, "\n### Ranked: values the engine does not handle, by levels and missions using them\n");
        if ranked.is_empty() {
            let _ = writeln!(out, "None.");
        } else {
            let _ = writeln!(out, "| # | feature | value | verdict | levels and missions | uses | examples | what the code does |\n|---|---|---|---|---|---|---|---|");
        }
        for (i, r) in ranked.iter().enumerate() {
            let _ = writeln!(out, "| {} | {} | {} | {} | {} | {} | {} | {} |", i + 1, r.feature, r.value.replace('|', "/"), r.handling.label(), r.users, r.uses, r.examples.join(", "), r.note);
        }
        let _ = writeln!(out, "\n### Every value seen, by feature\n");
        let mut by_feature: BTreeMap<&str, Vec<(&str, &Row)>> = BTreeMap::new();
        for ((feature, value), r) in &self.rows {
            by_feature.entry(feature).or_default().push((value, r));
        }
        for (feature, values) in by_feature {
            let _ = writeln!(out, "- **{feature}**");
            for (value, r) in values {
                let _ = writeln!(out, "  - {} : {} ({} users)", value.replace('|', "/"), r.handling.label(), r.users.len());
            }
        }
        for name in per_map {
            let _ = writeln!(out, "\n### {name}\n");
            let mut uses = self.of_user(name);
            uses.sort_by(|a, b| a.0.cmp(b.0).then(a.1.cmp(b.1)).then(a.4.cmp(b.4)));
            if uses.is_empty() {
                let _ = writeln!(out, "Not looked at, or it uses nothing the census records.");
            }
            for (feature, value, h, n, user) in uses {
                let _ = writeln!(out, "- {user}: {feature} = {} : {} (x{n})", value.replace('|', "/"), h.label());
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------
// What each reader keeps, and what the engine does with it

/// The set bits of a flag word, one at a time
fn bits(flags: u32) -> impl Iterator<Item = u32> {
    (0..u32::BITS).map(|k| 1u32 << k).filter(move |b| flags & b != 0)
}

/// A level: its map file, and its floor and room graph if it has one
pub fn census_level(c: &mut Census, name: &str, level: &map::Map, sht: Option<&crate::sht::Sht>) {
    use map::DynamicObjectKind as K;
    let user = format!("level {name}");
    c.saw(&user);
    for d in &level.dynamic_objects.dynamic_objects {
        match &d.kind {
            K::RepeatableTouchplate { common, animation_type, .. } => {
                c.add(&user, "dynamic object kind", "RepeatableTouchplate", Handling::Handled, "built as a door (door::doors)");
                if crate::door::moves_by(animation_type) {
                    c.add(&user, "door animation type", animation_type, Handling::Handled, "door::doors gives it a motion");
                } else {
                    c.add(&user, "door animation type", animation_type, Handling::Skipped, "door::doors drops a record of any other type: no door is made");
                }
                if !level.geometries.objects.iter().any(|o| o.name.eq_ignore_ascii_case(&d.name)) {
                    c.add(&user, "door record", "names no model in the level", Handling::Skipped, "door::doors drops it");
                }
                for bit in bits(common.unknown1) {
                    if bit & (crate::door::AUTO_FLAG | crate::door::LOCKED_FLAG) != 0 {
                        c.add(&user, "door flag bit", &format!("{bit:#x}"), Handling::Handled, "door::AUTO_FLAG or LOCKED_FLAG");
                    } else {
                        c.add(&user, "door flag bit", &format!("{bit:#x}"), Handling::ReadNotUsed, "door::doors reads only AUTO_FLAG and LOCKED_FLAG");
                    }
                }
                let ray = common.collision_type_3d.to_ascii_lowercase();
                if crate::door::RayBody::of(&ray) != crate::door::RayBody::None || ray == "none" {
                    c.add(&user, "door 3D collision type", &ray, Handling::Handled, "door::RayBody::of");
                } else {
                    c.add(&user, "door 3D collision type", &ray, Handling::ReadNotUsed, "door::RayBody::of gives any other name no body for rays");
                }
                let pen = common.penetration_type.to_ascii_lowercase();
                if crate::door::resistance(&pen) > 0.0 || pen == "none" {
                    c.add(&user, "door penetration type", &pen, Handling::Handled, "door::resistance");
                } else {
                    c.add(&user, "door penetration type", &pen, Handling::ReadNotUsed, "door::resistance gives any other name no resistance");
                }
            }
            K::Touchplate { .. } => {
                c.add(&user, "dynamic object kind", "Touchplate", Handling::Handled, "door::touchplates");
                let by_section = crate::door::Touchplate::filter_for(&d.section_name);
                let filter = if by_section == crate::door::TouchFilter::All { crate::door::Touchplate::filter_for(&d.name) } else { by_section };
                c.add(&user, "touchplate filter", &format!("{filter:?}"), Handling::Handled, "door::Touchplate::filter_for");
            }
            K::Glass { .. } => c.add(&user, "dynamic object kind", "Glass", Handling::Handled, "glass.rs builds a pane"),
            K::Dynamic { .. } => c.add(&user, "dynamic object kind", "Dynamic", Handling::Handled, "mapobject::read places it"),
            K::Animation { animation_type, .. } => {
                use crate::door::AnimType;
                if matches!(AnimType::of(animation_type), AnimType::OscilateRotation | AnimType::OscilateTranslation | AnimType::LoopRotation) {
                    c.add(&user, "dynamic object kind", "Animation", Handling::Handled, "door::doors makes an animated object of a repeating type");
                } else {
                    c.add(&user, "dynamic object kind", "Animation", Handling::ReadNotUsed, "no code outside the reader and a survey tool reads one of this type");
                }
            }
            K::TouchplateValue33 { .. } => c.add(&user, "dynamic object kind", "TouchplateValue33", Handling::ReadNotUsed, "no code outside the reader reads it"),
            K::Halo { .. } => c.add(&user, "dynamic object kind", "Halo", Handling::ReadNotUsed, "no code outside the reader reads it"),
            K::StaticEffect => if crate::sprays::is_static_effect(&d.section_name) {
                c.add(&user, "dynamic object kind", "StaticEffect", Handling::Handled, "sprays.rs draws it")
            } else {
                c.add(&user, "dynamic object kind", "StaticEffect", Handling::ReadNotUsed, "sprays::StackKind knows no such name")
            },
        }
    }
    for room in &level.rooms.rooms {
        c.add(&user, "room flash space", &format!("{:?}", room.flash_space), Handling::Handled, "ecm.rs and the squad code read it");
        if room.unknown_flag != 0 {
            c.add(&user, "room flag byte", &room.unknown_flag.to_string(), Handling::ReadNotUsed, "map::Room::unknown_flag is read by no code");
        }
        if room.weather_bounds.is_some() {
            c.add(&user, "room weather box", "given", Handling::Handled, "weather.rs uses it");
        }
    }
    let known_groups = crate::level::ANY_SLOPE_FLOOR | crate::level::NO_WALLS | crate::level::SHOT_THROUGH
        | crate::map_view::wire::NOT_WALLS | crate::map_view::wire::NOT_FLOORS | crate::map_view::wire::ALL_FLOOR | crate::map_view::wire::WALKED;
    for object in &level.geometries.objects {
        for group in &object.collision_groups {
            for bit in bits(group.flags) {
                if bit & known_groups != 0 {
                    c.add(&user, "collision group flag bit", &format!("{bit:#x}"), Handling::Handled, "collision.rs or map_view::wire tests it");
                } else {
                    c.add(&user, "collision group flag bit", &format!("{bit:#x}"), Handling::ReadNotUsed, "no code tests this bit of a group's flags");
                }
            }
        }
    }
    for m in &level.materials.materials {
        c.add(&user, "material address mode", &format!("{:?}", m.address_mode), Handling::ReadNotUsed, "no render code reads the address mode");
        if m.two_sided {
            c.add(&user, "material two-sided", "yes", Handling::Handled, "render/world.rs and render/level.rs read it");
        }
        if m.specular_level > 0.0 {
            c.add(&user, "material specular level", "above zero", Handling::ReadNotUsed, "no render code reads the specular colour or level");
        }
        if m.emissive_strength > 0.0 {
            c.add(&user, "material emissive strength", "above zero", Handling::Handled, "lighting.rs makes it a glow");
        }
    }
    if let Some(sht) = sht {
        for room in &sht.rooms {
            for wall in &room.walls {
                for bit in bits(u32::from(wall.flags)) {
                    if bit == u32::from(crate::sht::LADDER_FLAG) {
                        c.add(&user, "wall strip flag bit", &format!("{bit:#x}"), Handling::Handled, "sht::LADDER_FLAG: a ladder");
                    } else {
                        c.add(&user, "wall strip flag bit", &format!("{bit:#x}"), Handling::ReadNotUsed, "only LADDER_FLAG is tested");
                    }
                }
            }
            for floor in &room.floors {
                for icon in &floor.icons {
                    let known = ["stairupicon", "stairdownicon", "ladderupicon"].contains(&icon.name.to_ascii_lowercase().as_str());
                    if known {
                        c.add(&user, "floor icon", &icon.name.to_ascii_lowercase(), Handling::Handled, "named by sht::Icon");
                    } else {
                        c.add(&user, "floor icon", &icon.name.to_ascii_lowercase(), Handling::Unknown, "sht::Icon says any other name is the ladder down icon");
                    }
                }
            }
        }
        for link in &sht.links {
            if link.kind == 0 {
                c.add(&user, "walking graph link kind", "0", Handling::Handled, "map_view::wire draws it as a doorway");
            } else {
                c.add(&user, "walking graph link kind", &link.kind.to_string(), Handling::ReadNotUsed, "only kind 0 is told apart from the rest");
            }
        }
    }
}

/// The text between a block's name line and its End
fn block<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let mut lines = text.lines().map(str::trim).skip_while(|l| *l != name).skip(1);
    lines.by_ref().take_while(|l| *l != "End").collect()
}

/// The block names a reader looks for by name
const READ_BLOCKS: [&str; 4] = ["RoomFlags", "EAXRooms", "ZoneRooms", "DoorStates"];

/// What a mission's text (a definition or a difficulty file) says: its layout, its room flags and
/// environments, its door states and its blocks
pub fn census_mission_text(c: &mut Census, key: &str, text: &str) {
    let user = format!("mission {key}");
    c.saw(&user);
    let layout = mission::layout_of(text);
    if layout.viccond.is_some() {
        c.add(&user, "victory conditions file", "named", Handling::Handled, "mission::viccond looks for it");
    }
    for o in &layout.objects {
        let action = o.action.to_ascii_lowercase();
        if crate::action_bar::ActionId::of_object(&action) != crate::action_bar::ActionId::Switch || action == "switch" {
            c.add(&user, "objective object action", &o.action, Handling::Handled, "action_bar::ActionId::of_object");
        } else {
            c.add(&user, "objective object action", &o.action, Handling::ReadNotUsed, "action_bar::ActionId::of_object shows it as a Switch");
        }
    }
    if !layout.landmarks.is_empty() {
        c.add(&user, "landmarks", "given", Handling::Handled, "drawn on the planning map (shell/plan_map.rs)");
    }
    for v in &layout.vehicles {
        if v.drive.car {
            c.add(&user, "vehicles", "car", Handling::Handled, "placed, boarded, driven and shot at (sim/vehicle.rs)");
        } else {
            c.add(&user, "vehicles", "not a car", Handling::ReadNotUsed, "only the planning map reads it");
        }
    }
    if layout.extraction.is_some() {
        c.add(&user, "extraction zone", "given", Handling::Handled, "sim::rules::MissionRules");
    }
    if layout.extraction_required {
        c.add(&user, "extraction required flag", "set", Handling::ReadNotUsed, "only the planning map reads it; the rules do not");
    }
    if !layout.insertions.is_empty() {
        c.add(&user, "insertion zones", &layout.insertions.len().to_string(), Handling::Handled, "mission::Layout::insertions");
    }
    for (_, kind) in &layout.door_states {
        c.add(&user, "door state", &format!("{kind:?}"), Handling::Handled, "sim gadgets apply_door_states");
    }
    for line in block(text, "DoorStates") {
        let Some((_, after)) = line.strip_prefix('"').and_then(|r| r.split_once('"')) else { continue };
        let code = after.trim();
        if !matches!(code.parse::<u32>(), Ok(1..=3)) {
            c.add(&user, "door state code", code, Handling::Skipped, "mission::layout_of drops a code other than 1, 2 or 3");
        }
    }
    for line in block(text, "RoomFlags") {
        let v: Vec<u32> = line.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        let [_, flags] = v[..] else { continue };
        for bit in bits(flags) {
            let quiet = !mission::quiet_rooms_in(&format!("RoomFlags\n1 {bit}\nEnd\n")).is_empty();
            if bit == mission::SOUND_ROOM_FLAG {
                c.add(&user, "room flag bit", &format!("{bit:#x}"), Handling::Handled, "mission::SOUND_ROOM_FLAG: sound and zone rules");
            } else if quiet {
                c.add(&user, "room flag bit", &format!("{bit:#x}"), Handling::Handled, "mission::quiet_rooms_in: heartbeat sensors");
            } else if crate::weather::weather_type(bit).is_some() {
                c.add(&user, "room flag bit", &format!("{bit:#x}"), Handling::Handled, "weather::weather_type: rain or snow");
            } else {
                c.add(&user, "room flag bit", &format!("{bit:#x}"), Handling::ReadNotUsed, "mission::room_flags_in keeps the word; no code tests this bit");
            }
        }
    }
    for line in block(text, "EAXRooms") {
        let Some(name) = line.split_whitespace().nth(1) else { continue };
        if crate::eax::PRESET_NAMES.contains(&name) {
            c.add(&user, "EAX room kind", name, Handling::Handled, "eax::PRESET_NAMES");
        } else {
            c.add(&user, "EAX room kind", name, Handling::ReadNotUsed, "eax::preset_number gives a name not in the list environment 0");
        }
    }
    if !block(text, "ZoneRooms").is_empty() {
        c.add(&user, "zone rooms", "given", Handling::Handled, "mission::setting reads them for the terrorists' plans");
    }
    // Blocks no reader looks for by name, that hold something
    let mut lines = text.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let is_name = !line.is_empty() && line.chars().all(|ch| ch.is_ascii_alphabetic());
        if !is_name || READ_BLOCKS.contains(&line) || !text.lines().map(str::trim).skip_while(|l| *l != line).skip(1).take_while(|l| *l != "End").any(|l| !l.is_empty()) {
            continue;
        }
        // Only a block closed by End is one
        let body_ends = text.lines().map(str::trim).skip_while(|l| *l != line).skip(1).any(|l| l == "End");
        if body_ends && !line.starts_with("Begin") && !line.starts_with("End") {
            c.add(&user, "block no reader looks for", line, Handling::ReadNotUsed, "no reader names this block");
        }
    }
}

/// What a mission's teams and plans say: the types and states of the teams, each plan step, each
/// rule of engagement word, each trigger of a reaction plan
pub fn census_teams(c: &mut Census, key: &str, text: &str) {
    use mission::steps::Step as S;
    let user = format!("mission {key}");
    if !text.lines().any(|l| l.trim() == "BeginTeams") {
        return;
    }
    let teams = match mission::parse(text) {
        Ok(t) => t,
        Err(e) => {
            c.add(&user, "teams of a mission file", "does not read", Handling::Skipped, &format!("mission::parse: {e:#}").replace('\n', " "));
            return;
        }
    };
    c.add(&user, "teams of a mission file", "reads", Handling::Handled, "mission::parse");
    for team in &teams {
        let plans = std::iter::once(&team.plan).chain(team.reactions.iter().map(|r| &r.plan));
        for plan in plans {
            for step in mission::steps::parse(&plan.steps) {
                let value = match &step {
                    S::Other(line) => line.split_whitespace().next().unwrap_or("").to_string(),
                    other => format!("{other:?}").split(|ch: char| !ch.is_ascii_alphanumeric()).next().unwrap_or("").to_string(),
                };
                match &step {
                    // The markers of a track: a track is a loop of its steps in file order and reversed (from version 86; before, the moves between the markers were taken once)
                    S::PlanTrack | S::EndTrack => c.add(&user, "plan step", &value, Handling::Handled, "mission::track_route makes the track a loop of the way there and back"),
                    S::Other(_) => c.add(&user, "plan step", &value, Handling::Skipped, "mission::steps::parse does not understand the line"),
                    s if mission::step_is_kept(s) => c.add(&user, "plan step", &value, Handling::Handled, "mission::route turns it into a step the terrorists follow"),
                    _ => c.add(&user, "plan step", &value, Handling::Skipped, "mission::route drops it: the terrorists never get it"),
                }
            }
        }
    }
    // Words the plan reader and the trigger reader look at, from the text itself
    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or("").trim();
        let mut words = line.split_whitespace();
        match words.next() {
            Some("ROE") => {
                if let Some(word) = words.next() {
                    if mission::roe_word_known(word) {
                        c.add(&user, "ROE word", &word.to_ascii_lowercase(), Handling::Handled, "mission::plan sets a mode, a pace or a rule");
                    } else {
                        c.add(&user, "ROE word", &word.to_ascii_lowercase(), Handling::Skipped, "mission::plan ignores any other word");
                    }
                }
            }
            Some("Trigger") => {
                let rest = line.trim_start_matches("Trigger").trim();
                let word = rest.split_whitespace().next().unwrap_or("");
                if mission::condition_of(rest).is_some() {
                    c.add(&user, "trigger condition", word, Handling::Handled, "mission::condition_of");
                } else {
                    c.add(&user, "trigger condition", word, Handling::Skipped, "mission::condition_of drops it: the reaction plan has no such trigger");
                }
            }
            _ => {}
        }
        if let Some((value, label)) = raw.split_once("//") {
            let (value, label) = (value.trim().trim_matches('"'), label.trim().to_ascii_lowercase());
            if label.starts_with("initial stance") {
                let h = if mission::Stance::parse(value).is_some() { Handling::Handled } else { Handling::Skipped };
                c.add(&user, "initial stance", value, h, "mission::Stance::parse; an unknown word stands the character");
            } else if label.starts_with("initial alertness") {
                let h = if mission::Alertness::parse(value).is_some() { Handling::Handled } else { Handling::Skipped };
                c.add(&user, "initial alertness", value, h, "mission::Alertness::parse; an unknown word is Bored");
            }
        }
    }
}

/// The lines of a trigger plan's header that a reader skips: those it has no key for
pub fn census_trigger_keys(c: &mut Census, key: &str, text: &str) {
    let user = format!("mission {key}");
    let mut in_header = false;
    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or("").trim();
        match line {
            "BeginTriggerPlan" => in_header = true,
            "BeginPlan" | "EndTriggerPlan" => in_header = false,
            _ if in_header => {
                let word = line.split_whitespace().next().unwrap_or("");
                if !word.is_empty() && !["Name", "Priority", "RemoveSamePriorityTriggers", "Trigger", "EndTriggers"].contains(&word) {
                    c.add(&user, "trigger plan header line", word, Handling::Skipped, "mission::orders ignores a key other than Name, Priority, RemoveSamePriorityTriggers, Trigger");
                }
            }
            _ => {}
        }
    }
}

/// A victory conditions file: what each condition tests, its result, its links, and the lines the
/// reader does not understand
pub fn census_viccond(c: &mut Census, key: &str, v: &objectives::VicCond) {
    let user = format!("mission {key}");
    for cond in &v.conds {
        let kind = cond.kind();
        if kind == objectives::Kind::Other {
            c.add(&user, "victory condition kind", &format!("{kind:?}"), Handling::Unknown, "objectives::Cond::kind has no name for it; the tracker still tests it");
        } else {
            c.add(&user, "victory condition kind", &format!("{kind:?}"), Handling::Handled, "objectives::Tracker tests it");
        }
        c.add(&user, "victory condition result", &format!("{:?}", cond.verdict), Handling::Handled, "objectives::Tracker");
    }
    for l in &v.links {
        c.add(&user, "victory condition link", &format!("{:?}", l.kind), Handling::Handled, "objectives::Tracker follows it");
    }
    for p in &v.problems {
        let (what, rest) = p.split_once(':').unwrap_or((p, ""));
        let value = if what.starts_with("a line not understood") { rest.split_whitespace().next().unwrap_or("").to_string() } else { what.split_whitespace().take(3).collect::<Vec<_>>().join(" ") };
        c.add(&user, "victory conditions file line", &value, Handling::Skipped, "objectives::VicCond::parse reports it and drops it");
    }
}

/// The key a mission file counts under: its name without a difficulty, in capitals
pub fn mission_key(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_uppercase()).unwrap_or_default();
    ["EASY", "MED", "HARD"].iter().find_map(|d| stem.strip_suffix(d)).unwrap_or(&stem).to_string()
}

/// The census over every level and mission file the game lists
pub fn run(only: &[String]) -> Census {
    let mut c = Census::default();
    for (_, name, path) in crate::levels::list_levels() {
        if !only.is_empty() && !only.iter().any(|o| o.eq_ignore_ascii_case(&name)) {
            continue;
        }
        let name = name.to_uppercase();
        match map::read(&path) {
            Ok(level) => {
                let sht = crate::sht::read_with_planes(&path, &level).ok();
                census_level(&mut c, &name, &level, sht.as_ref());
            }
            Err(e) => c.add(&format!("level {name}"), "map file", "does not read", Handling::Skipped, &format!("map::read: {e:#}").replace('\n', " ")),
        }
    }
    let mut keys_with_viccond: BTreeSet<(String, std::path::PathBuf)> = BTreeSet::new();
    for file in crate::gamedata::list("data/mission") {
        let ext = file.extension().map_or_else(String::new, |e| e.to_string_lossy().to_lowercase());
        if !["mis", "asl", "hrc", "def", "rcn", "lwf", "tht", "mdf"].contains(&ext.as_str()) {
            continue;
        }
        let Ok(bytes) = crate::gamedata::read(&file) else { continue };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let key = mission_key(&file);
        if !only.is_empty() {
            let Some(map_path) = mission::map_of(&file) else { continue };
            let level = map_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if !only.iter().any(|o| o.eq_ignore_ascii_case(&level)) {
                continue;
            }
        }
        census_mission_text(&mut c, &key, &text);
        census_teams(&mut c, &key, &text);
        census_trigger_keys(&mut c, &key, &text);
        if let Some(found) = mission::viccond(&file) {
            keys_with_viccond.insert((key.clone(), found));
        } else if mission::layout_of(&text).viccond.is_some() {
            c.add(&format!("mission {key}"), "victory conditions file", "named, not in the data", Handling::Skipped, "mission::viccond finds no file");
        }
    }
    for (key, path) in keys_with_viccond {
        if let Ok(v) = objectives::VicCond::read(&path) {
            census_viccond(&mut c, &key, &v);
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_counted_by_the_levels_that_use_it_and_how_often() {
        let mut c = Census::default();
        c.add("level A", "f", "v", Handling::ReadNotUsed, "n");
        c.add("level A", "f", "v", Handling::Handled, "ignored second verdict");
        c.add("level B", "f", "v", Handling::ReadNotUsed, "n");
        let row = &c.rows[&("f".to_string(), "v".to_string())];
        assert_eq!(row.users.len(), 2);
        assert_eq!(row.users["level A"], 2);
        assert_eq!(row.handling, Handling::ReadNotUsed, "the first verdict stays");
    }

    #[test]
    fn ranking_lists_only_gaps_most_used_first_with_five_examples() {
        let mut c = Census::default();
        for n in 0..7 {
            c.add(&format!("level L{n}"), "door flag bit", "0x2", Handling::ReadNotUsed, "n");
        }
        c.add("level L0", "door flag bit", "0x4", Handling::Handled, "n");
        c.add("level L1", "plan step", "Surrender", Handling::Skipped, "n");
        c.add("level L2", "plan step", "Surrender", Handling::Skipped, "n");
        c.add("level L2", "plan step", "Surrender", Handling::Skipped, "n");
        c.add("level L3", "x", "y", Handling::Unknown, "n");
        let r = c.ranked();
        assert_eq!(r.len(), 3, "the handled value is not listed");
        assert_eq!((r[0].feature.as_str(), r[0].users, r[0].uses), ("door flag bit", 7, 7));
        assert_eq!(r[0].examples, ["level L0", "level L1", "level L2", "level L3", "level L4"]);
        assert_eq!((r[1].value.as_str(), r[1].users, r[1].uses), ("Surrender", 2, 3));
        assert_eq!(r[2].handling, Handling::Unknown);
    }

    #[test]
    fn a_tie_goes_to_the_more_used_value_then_to_the_name() {
        let mut c = Census::default();
        c.add("level A", "b", "v", Handling::Skipped, "");
        c.add("level A", "a", "v", Handling::Skipped, "");
        c.add("level B", "c", "v", Handling::Skipped, "");
        c.add("level B", "c", "v", Handling::Skipped, "");
        c.add("level A", "c", "v", Handling::Skipped, "");
        let order: Vec<_> = c.ranked().into_iter().map(|r| r.feature).collect();
        assert_eq!(order, ["c", "a", "b"]);
    }

    #[test]
    fn a_name_on_the_command_line_finds_a_level_or_a_mission_in_any_case() {
        assert!(Census::is_user("level CL08", "cl08"));
        assert!(Census::is_user("mission CL01_HRC", "level CL01_hrc".split_once(' ').unwrap().1));
        assert!(Census::is_user("mission CL01_HRC", "mission CL01_HRC"));
        assert!(!Census::is_user("level CL08", "cl0"));
        let mut c = Census::default();
        c.add("level CL08", "f", "v", Handling::Skipped, "");
        c.add("mission CL08_HRC", "f", "v", Handling::Skipped, "");
        assert_eq!(c.of_user("cl08").len(), 1);
    }

    #[test]
    fn the_report_has_the_ranked_table_and_the_maps_asked_for() {
        let mut c = Census::default();
        c.add("level CL08", "door flag bit", "0x2", Handling::ReadNotUsed, "read by nothing");
        c.add("level CL08", "door flag bit", "0x4", Handling::Handled, "n");
        c.saw("level CL09");
        let text = c.render(&["cl08".to_string()]);
        assert!(text.contains("2 levels and 0 missions looked at"), "{text}");
        assert!(text.contains("| 1 | door flag bit | 0x2 | read, not used | 1 | 1 | level CL08 | read by nothing |"), "{text}");
        assert!(text.contains("- level CL08: door flag bit = 0x4 : handled (x1)"), "{text}");
        assert!(!text.contains("| door flag bit | 0x4 |"), "a handled value is not ranked: {text}");
    }

    #[test]
    fn a_missions_difficulty_files_share_its_key() {
        assert_eq!(mission_key(Path::new("data/mission/cl01_hrcMed.mdf")), "CL01_HRC");
        assert_eq!(mission_key(Path::new("data/mission/CL02_HRCEASY.mdf")), "CL02_HRC");
        assert_eq!(mission_key(Path::new("data/mission/cl01_hrc.hrc")), "CL01_HRC");
    }

    fn rows_of(c: &Census, feature: &str) -> Vec<(String, Handling)> {
        c.rows.iter().filter(|((f, _), _)| f == feature).map(|((_, v), r)| (v.clone(), r.handling)).collect()
    }

    #[test]
    fn room_flag_bits_are_handled_where_a_function_tests_them() {
        let mut c = Census::default();
        census_mission_text(&mut c, "M", "RoomFlags\n\t1\t2\n\t2\t4\n\t3\t32\n\t4\t16\n\t5\t1\nEnd\n");
        let rows = rows_of(&c, "room flag bit");
        assert_eq!(rows, [("0x1".to_string(), Handling::ReadNotUsed), ("0x10".to_string(), Handling::ReadNotUsed), ("0x2".to_string(), Handling::Handled), ("0x20".to_string(), Handling::Handled), ("0x4".to_string(), Handling::Handled)]);
    }

    #[test]
    fn door_state_codes_the_reader_drops_are_skipped() {
        let mut c = Census::default();
        census_mission_text(&mut c, "M", "DoorStates\n\"d1\" 1\n\"d2\" 9\n\"d3\" 3\nEnd\n");
        assert_eq!(rows_of(&c, "door state code"), [("9".to_string(), Handling::Skipped)]);
        assert_eq!(rows_of(&c, "door state").len(), 2);
    }

    #[test]
    fn an_environment_not_in_the_list_is_read_and_not_used() {
        let mut c = Census::default();
        census_mission_text(&mut c, "M", "EAXRooms\n\t1\tROOM\n\t2\tNOSUCH\nEnd\nBackgroundColors\nEnd\nOddBlock\n1 2\nEnd\n");
        assert_eq!(rows_of(&c, "EAX room kind"), [("NOSUCH".to_string(), Handling::ReadNotUsed), ("ROOM".to_string(), Handling::Handled)]);
        assert_eq!(rows_of(&c, "block no reader looks for"), [("OddBlock".to_string(), Handling::ReadNotUsed)], "an empty block says nothing");
    }

    #[test]
    fn objective_objects_and_zones_are_read_from_the_layout() {
        let mut c = Census::default();
        let text = "2 // Number of mission objective objects\n\"Disarm Bomb\"\n\"b\"\n\"b.mso\"\n1 2 3\n0 0 0 1\n0\n\"Strange Act\"\n\"s\"\n\"s.mso\"\n4 5 6\n0 0 0 1\n0\n1 // Number of vehicles\n\"car\"\n1\n0\n\"x\"\n\"v\"\n0\n\"t\"\n0\n1 2 3 0\n0\n0\n";
        census_mission_text(&mut c, "M", text);
        assert_eq!(rows_of(&c, "objective object action"), [("Disarm Bomb".to_string(), Handling::Handled), ("Strange Act".to_string(), Handling::ReadNotUsed)]);
    }

    const TEAMS: &str = "BeginTeams\n\"T\"\nTerrorist\n1\n1\n1\n\"Terrorist\"\n\"Bob\"\n\"a.ter\"\n\"a.kit\"\n0\nReady\t// initial alertness state\nNone\nFlop\t// Initial Stance\nBeginTeamPlan\n1\n1 2 3 4\nBeginPlan\nROE Defend\nROE Wibble\nAddZone 2\nSurrender\nPlanTrack\nMoveTo 1 2 3 0\nEndTrack\nTeleport 9\nEndPlan\nBeginTriggerPlan\nName \"x\"\nPriority 0\nTrigger DeadlyThreat\nTrigger Moonrise\nMood grim\nEndTriggers\nBeginPlan\nROE Blitz\nEndPlan\nEndTriggerPlan\nEndTeamPlan\nEndTeams\n";

    #[test]
    fn plan_steps_words_and_triggers_get_a_verdict_from_the_readers() {
        let mut c = Census::default();
        census_teams(&mut c, "M", TEAMS);
        let steps = rows_of(&c, "plan step");
        assert!(steps.contains(&("AddZone".to_string(), Handling::Handled)), "{steps:?}");
        assert!(steps.contains(&("MoveTo".to_string(), Handling::Handled)), "{steps:?}");
        assert!(steps.contains(&("Surrender".to_string(), Handling::Handled)), "{steps:?}");
        assert!(steps.contains(&("Teleport".to_string(), Handling::Skipped)), "{steps:?}");
        assert!(steps.contains(&("PlanTrack".to_string(), Handling::Handled)) && steps.contains(&("EndTrack".to_string(), Handling::Handled)), "{steps:?}");
        let roe = rows_of(&c, "ROE word");
        assert!(roe.contains(&("defend".to_string(), Handling::Handled)) && roe.contains(&("wibble".to_string(), Handling::Skipped)) && roe.contains(&("blitz".to_string(), Handling::Handled)), "{roe:?}");
        let triggers = rows_of(&c, "trigger condition");
        assert_eq!(triggers, [("DeadlyThreat".to_string(), Handling::Handled), ("Moonrise".to_string(), Handling::Skipped)]);
        assert_eq!(rows_of(&c, "initial stance"), [("Flop".to_string(), Handling::Skipped)]);
        assert_eq!(rows_of(&c, "initial alertness"), [("Ready".to_string(), Handling::Handled)]);
        census_trigger_keys(&mut c, "M", TEAMS);
        assert_eq!(rows_of(&c, "trigger plan header line"), [("Mood".to_string(), Handling::Skipped)]);
    }

    #[test]
    fn a_victory_file_line_the_reader_does_not_understand_is_skipped() {
        let v = objectives::VicCond::parse("HUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION X\nHAS_BEEN_KILLED 1\nNUMBER ALL\nGOAL_TYPE PRIMARY_GOAL\nRESULT SUCCESS\nWEIRD_KEY 1\n");
        let mut c = Census::default();
        census_viccond(&mut c, "M", &v);
        assert_eq!(rows_of(&c, "victory conditions file line"), [("WEIRD_KEY".to_string(), Handling::Skipped)]);
        assert_eq!(rows_of(&c, "victory condition kind"), [("KillTerrorists".to_string(), Handling::Handled)]);
    }

    #[test]
    fn a_levels_rooms_doors_and_groups_get_a_verdict_from_the_code() {
        let mut level = crate::demo::map();
        level.rooms.rooms[0].unknown_flag = 5;
        level.geometries.objects[0].collision_groups.push(map::CollisionGroup { name: "g".into(), flags: 0x2 | 0x80, indices: Vec::new() });
        let mut c = Census::default();
        census_level(&mut c, "DEMO", &level, None);
        assert_eq!(rows_of(&c, "room flash space"), [("Open".to_string(), Handling::Handled)]);
        assert_eq!(rows_of(&c, "room flag byte"), [("5".to_string(), Handling::ReadNotUsed)]);
        assert_eq!(rows_of(&c, "collision group flag bit"), [("0x2".to_string(), Handling::Handled), ("0x80".to_string(), Handling::ReadNotUsed)]);
        assert_eq!(rows_of(&c, "material address mode"), [("Wrap".to_string(), Handling::ReadNotUsed)]);
        assert!(c.looked_at.contains("level DEMO"));
    }

    // The census over a real install: set RR_CENSUS_DATA to a folder holding it to run
    #[test]
    fn the_census_runs_over_a_real_install() {
        let Ok(dir) = std::env::var("RR_CENSUS_DATA") else {
            eprintln!("SKIPPED: set RR_CENSUS_DATA to an install folder");
            return;
        };
        crate::gamedata::set_root(std::path::PathBuf::from(dir), crate::gamedata::Play::Menus);
        let c = run(&["CL08".to_string()]);
        assert!(c.looked_at.iter().any(|u| u.starts_with("level ")), "a level was looked at");
        assert!(!c.rows.is_empty());
        assert!(c.render(&["cl08".to_string()]).contains("Class 7"));
    }
}
