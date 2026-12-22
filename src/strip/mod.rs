//! The original's strip along the bottom of a mission, the parts this module draws: the inventory
//! window (the gun's picture, its fire mode, its rounds and magazines, the carried items) and the
//! team column (one strip for each team, its action, its members' lights), with the two global
//! buttons under it. Everything is a list of the shell's draws (`shell::Draw`) in the panel's units,
//! the panel's top left being 0, 0: the caller places the panel on the display (`Fit::panel`).
//!
//! The art, the colours and the words are the game's own, found by name (bitmaps) and by key (the
//! colour table, the string table); this module holds only where each part goes in the panel and
//! which frame of a strip of art a state picks. Whatever the game's own rules leave unsettled is
//! drawn as nothing, a blank cell or the first frame.

pub mod iw;
pub mod page;
pub mod tgw;
pub mod trace;

pub use page::{MemberRow, PageFacts, PageMode};

use std::path::Path;

use crate::hud_modern::{Facts, Health, IconKey};
use crate::shell::assets::Assets;
use crate::shell::tables::Tables;
use crate::shell::Draw;
use crate::sim::squad::Squad;
use crate::sim::Sim;
use crate::weapon::{Mode, Weapon};

/// The parts of the panel
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The small map, the panel's left cell
    Map,
    /// The inventory window
    Inventory,
    /// The team member page
    Page,
    /// The team column
    Teams,
}

/// Where a part is in the panel: x, y, width, height, in the panel's units (the unit is one pixel
/// of the original's video mode)
pub fn part_rect(part: Part) -> [f32; 4] {
    match part {
        // The small map, in the panel's left 160 units
        Part::Map => [3.0, 4.0, 155.0, 113.0],
        Part::Inventory => [160.0, 4.0, 158.0, 113.0],
        Part::Page => [320.0, 4.0, 196.0, 114.0],
        // Four strips 119 wide and 21 tall, 3 apart
        Part::Teams => [518.0, 4.0, 119.0, 93.0],
    }
}

/// The maps page's four map windows: one for each team, blue, red, green and gold, side by side
/// along the top of the panel where the small map, the inventory window and the member page are
const MAPS_PAGE_X: [f32; 4] = [3.0, 132.0, 261.0, 390.0];
const MAPS_PAGE_SIZE: [f32; 2] = [127.0, 113.0];

/// The map windows the strip shows on a page, in the panel's units: the small map alone on the
/// member page, and on the maps page one window for each team, by team number
pub fn map_rects(mode: PageMode) -> Vec<[f32; 4]> {
    match mode {
        PageMode::Member => vec![part_rect(Part::Map)],
        PageMode::Maps => MAPS_PAGE_X.iter().map(|&x| [x, part_rect(Part::Map)[1], MAPS_PAGE_SIZE[0], MAPS_PAGE_SIZE[1]]).collect(),
    }
}

/// What a line of text measures in the game's fonts
pub trait Measure {
    fn width(&self, font: &str, text: &str) -> f32;
    fn height(&self, font: &str) -> f32;
    /// A bitmap's width and height, all its frames; none when it is not found
    fn art_size(&self, _name: &str) -> Option<[f32; 2]> {
        None
    }
}

impl Measure for Assets {
    fn width(&self, font: &str, text: &str) -> f32 {
        self.text_width(font, None, text)
    }

    fn height(&self, font: &str) -> f32 {
        self.text_height(font)
    }

    fn art_size(&self, name: &str) -> Option<[f32; 2]> {
        self.bitmap_size(name).map(|(w, h)| [w as f32, h as f32])
    }
}

/// The font of the window's numbers and the font of its words
pub const NUMBER_FONT: &str = "IMPACT14";
pub const WORD_FONT: &str = "OCRB10";

/// The item the inventory window shows: the one in hand
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ItemFacts {
    pub name: String,
    /// How a weapon fires; none for anything else
    pub fire: Option<Mode>,
    /// The upper number: rounds in the magazine, for a weapon
    pub rounds: Option<String>,
    /// The lower number: magazines left for a weapon, how many for a charge or a grenade
    pub count: Option<String>,
    /// The line under the name, once the game's rule for it is settled
    pub class: Option<String>,
    /// Whose picture it is, and the picture's file (no extension)
    pub key: Option<IconKey>,
    pub picture: Option<String>,
}

/// One of the window's four slots
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SlotFacts {
    pub key: Option<IconKey>,
    /// The item's slot icon (no extension)
    pub icon: Option<String>,
    pub selected: bool,
}

/// One team's strip
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TeamFacts {
    /// The strip shows its second frame: a member's health changed in the last second
    pub flash: bool,
    /// How each member is, by member order (the frames of the lights before the fallen go last)
    pub states: Vec<u8>,
    pub title_key: String,
    /// The string keys of the action words and of the go code's letter after them
    pub action_key: Option<String>,
    pub suffix_key: Option<String>,
    /// A light for each member: the frame of the art, healthy 0 to dead 3, the fallen last
    pub lights: Vec<u8>,
}

/// What the strip shows
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StripFacts {
    pub item: Option<ItemFacts>,
    pub slots: [Option<SlotFacts>; 4],
    /// By team number: blue, red, green, gold
    pub teams: [Option<TeamFacts>; 4],
    /// The number of the team the player controls
    pub controlled: Option<usize>,
    /// The two global buttons' flags for the player's team: hold control and sniper control
    pub hold_all: bool,
    pub sniper_control: bool,
    /// The member page, and which page the strip shows
    pub page: PageFacts,
}

/// The member page of the player's team: its members (the player first, then the squad's, in
/// order), what the squad's rules are and whether it is held
fn page_of(sim: &Sim, me: usize, squad: &Squad) -> PageFacts {
    let slots = squad.own_slots(me);
    // The names and cards are the squad's for every operative; the rules and the order are the view's team's
    let team = squad.viewed(me);
    let rows: Vec<MemberRow> = slots.iter().map(|&s| {
        let p = &sim.players[s];
        let card = squad.card_of(s);
        MemberRow {
            slot: s,
            // The actor's name as the row shows it; a member the plan gives no actor has none
            name: card.map(|c| page::shown_name(&c.name)).unwrap_or_default(),
            kit: card.map(|c| c.kit.clone()).unwrap_or_default(),
            state: light_frame(Health::of_player(p)),
            small_face: card.and_then(|c| c.small_face.clone()),
            leader_face: card.and_then(|c| c.leader_face.clone()),
            trace: None,
        }
    }).collect();
    let size = page_size(rows.len());
    PageFacts { team: (team.team.number as usize).min(3), rows, roe: team.mode(), speed: team.speed(), holding: team.holding(), size, ..PageFacts::default() }
}

/// The member page's size for a team of `men`: the setting's, or the team's own when it is larger (a plan made at six
/// played with the setting at four shows all six, for the AI's teams and the observer alike)
pub(crate) fn page_size(men: usize) -> usize {
    crate::plan::team_size().max(men)
}

/// The string key of a go code's letter
fn suffix_of(code: u8) -> String {
    format!("TEAM_ACTION_{}_SUFFIX", ['A', 'B', 'C', 'D'][code.min(3) as usize])
}

/// The action words of a team whose members are in these states (light frames): UNKNOWN with no
/// members, OUT OF ACTION when every one is incapacitated or dead, else the squad's own words
/// (`caption`: the key and the go code's letter), none where the squad has none
pub fn caption_of(states: &[u8], caption: Option<(&str, Option<u8>)>) -> (Option<String>, Option<String>) {
    if states.is_empty() {
        return (Some("TEAM_ACTION_UNKNOWN".to_string()), None);
    }
    if states.iter().all(|&s| s >= 2) {
        return (Some("TEAM_ACTION_OUTOFACTION".to_string()), None);
    }
    match caption {
        Some((key, code)) => (Some(key.to_string()), code.map(suffix_of)),
        None => (None, None),
    }
}

/// When each team's strip flashes: for a second after a member of the team changes how they are
#[derive(Clone, Debug, Default)]
pub struct Flashes {
    seen: [Option<Vec<u8>>; 4],
    until: [f32; 4],
}

impl Flashes {
    /// Notes the teams' members as they are at `now` (seconds) and sets each strip's flash
    pub fn update(&mut self, now: f32, teams: &mut [Option<TeamFacts>; 4]) {
        for (k, team) in teams.iter_mut().enumerate() {
            let Some(team) = team else {
                self.seen[k] = None;
                continue;
            };
            let mut states = team.states.clone();
            states.sort_unstable();
            if self.seen[k].as_ref().is_some_and(|before| *before != states) {
                self.until[k] = now + 1.0;
            }
            self.seen[k] = Some(states);
            team.flash = now < self.until[k];
        }
    }
}

/// A light's frame for how a member is
pub fn light_frame(h: Health) -> u8 {
    match h {
        Health::Healthy => 0,
        Health::Wounded => 1,
        Health::Incapacitated => 2,
        Health::Dead => 3,
    }
}

/// The lights of a team's members in order, those who have fallen (incapacitated or dead) moved to
/// the end, each group keeping its order
pub fn lights_of(members: &[Health]) -> Vec<u8> {
    let frames: Vec<u8> = members.iter().map(|&h| light_frame(h)).collect();
    frames.iter().copied().filter(|&f| f <= 1).chain(frames.iter().copied().filter(|&f| f > 1)).collect()
}

/// The names of the pictures a weapon's or an item's file gives: the picture the inventory window
/// shows, then the slot's icon (the first two quoted `.rsb` names of the file), without the extension
pub fn pictures_in(file: &str) -> (Option<String>, Option<String>) {
    let mut names = file.lines().filter_map(|l| l.split('"').nth(1)).filter(|n| n.to_ascii_lowercase().ends_with(".rsb")).map(|n| n[..n.len() - 4].to_string());
    (names.next(), names.next())
}

/// The text of the gadget or grenade file (`.eq`) whose simulation name is `name`
pub fn item_file(kit: &Path, name: &str) -> Option<String> {
    std::fs::read_dir(kit).ok()?.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("eq")))
        .find_map(|p| {
            let text = String::from_utf8_lossy(&std::fs::read(&p).ok()?).to_string();
            let sim_name = text.lines().filter_map(|l| l.split('"').nth(1)).next()?.to_string();
            sim_name.eq_ignore_ascii_case(name).then_some(text)
        })
}

/// The window's four slots: the primary, the secondary, then the first item in the plan's order,
/// and the last of the rest drawn over one another. The original's strip and the modern HUD's kit
/// column both read it.
pub fn kit_slots(sim: &Sim, me: usize, default_gun: Option<&Weapon>) -> [Option<SlotFacts>; 4] {
    let p = &sim.players[me];
    let loadout = sim.gadgets.loadout_of(me);
    let gadget_out = loadout.is_some_and(|l| l.selected.is_some());
    let gun_out = !gadget_out && !p.equipped_grenade;
    let mut slots: [Option<SlotFacts>; 4] = Default::default();
    let guns = p.arms.held.len().clamp(1, 2);
    for (k, slot) in slots.iter_mut().enumerate().take(guns) {
        let file = p.arms.held.get(k).map(|h| h.weapon.file.clone()).or_else(|| default_gun.map(|w| w.file.clone()));
        *slot = file.map(|f| SlotFacts { key: Some(IconKey::Gun(f)), icon: None, selected: gun_out && k == p.arms.current.min(guns - 1) });
    }
    let mut others: Vec<(String, IconKey, bool)> = loadout.into_iter().flat_map(|l| l.items.iter().enumerate().map(move |(k, i)| (i.def.name.clone(), IconKey::Item(i.def.name.clone()), l.selected == Some(k)))).collect();
    others.extend(p.gear.items.iter().enumerate().map(|(k, i)| (i.def.name.clone(), IconKey::Grenade(i.def.name.clone()), p.equipped_grenade && !gadget_out && p.gear.current == k)));
    let order = loadout.map(|l| l.order.as_slice()).unwrap_or(&[]);
    others.sort_by_key(|(name, ..)| order.iter().position(|n| n.eq_ignore_ascii_case(name)).unwrap_or(usize::MAX));
    let pick = |(_, key, selected): &(String, IconKey, bool)| SlotFacts { key: Some(key.clone()), icon: None, selected: *selected };
    slots[2] = others.first().map(pick);
    slots[3] = others.get(1..).and_then(<[_]>::last).map(pick);
    slots
}

/// The slots as the modern HUD's kit column has them: each with its picture's key, whether it is in
/// hand, and how many of it are carried (grenades, remote charges and drop items)
pub fn kit_cells(sim: &Sim, me: usize, default_gun: Option<&Weapon>) -> [Option<crate::hud_modern::KitCell>; 4] {
    let p = &sim.players[me];
    let counts = p.grenade_counts();
    kit_slots(sim, me, default_gun).map(|slot| {
        let slot = slot?;
        let key = slot.key?;
        let count = match &key {
            IconKey::Grenade(name) => p.gear.items.iter().position(|i| i.def.name.eq_ignore_ascii_case(name)).and_then(|k| counts.get(k)).map(u32::to_string),
            IconKey::Item(name) => sim.gadgets.loadout_of(me)
                .and_then(|l| l.items.iter().find(|i| i.def.name.eq_ignore_ascii_case(name)))
                .filter(|i| matches!(i.def.kind, crate::equipment::ItemKind::Charge(_) | crate::equipment::ItemKind::Drop))
                .map(|i| i.left.to_string()),
            IconKey::Gun(_) => None,
        };
        Some(crate::hud_modern::KitCell { key, selected: slot.selected, count })
    })
}

impl StripFacts {
    /// What the strip shows for the player in slot `me`, their team `team` (slots) and its squad
    pub fn gather(sim: &Sim, me: usize, team: &[usize], squad: Option<&Squad>, default_gun: Option<&Weapon>) -> StripFacts {
        let p = &sim.players[me];
        let carried = Facts::gather(sim, me, team, squad, default_gun).in_hand;
        let weapon = carried.mags.is_some();
        let loadout = sim.gadgets.loadout_of(me);
        let gadget_out = loadout.is_some_and(|l| l.selected.is_some());
        // The number of a grenade, a remote charge or a drop item; 1 for any other item
        let count = match loadout.and_then(|l| l.in_hand()) {
            Some(i) if matches!(i.def.kind, crate::equipment::ItemKind::Charge(_) | crate::equipment::ItemKind::Drop) => i.left.to_string(),
            Some(_) => "1".to_string(),
            None => carried.count.clone(),
        };
        let item = ItemFacts {
            name: carried.name.clone(),
            fire: if weapon { sim.gun_mode(me).or(Some(Mode::Auto)) } else { None },
            rounds: weapon.then(|| carried.count.clone()),
            count: if weapon { carried.mags.as_ref().map(|v| v.trim_start_matches("x ").to_string()) } else { Some(count) },
            class: None,
            key: carried.icon.clone(),
            picture: None,
        };
        let slots = kit_slots(sim, me, default_gun);
        // The teams: the lights of every member, the player's team first among the lines
        let mut teams: [Option<TeamFacts>; 4] = Default::default();
        let mut controlled = None;
        if let Some(squad) = squad {
            let healths = |slots: &[usize]| slots.iter().map(|&s| Health::of_player(&sim.players[s])).collect::<Vec<_>>();
            let own = squad.own_slots(me);
            let mut by_team: Vec<(u32, Vec<usize>)> = vec![(squad.viewed(me).team.number, own)];
            by_team.extend(squad.other_team_slots(me));
            for line in squad.team_lines(sim, me) {
                let Some(strip) = teams.get_mut(line.number as usize) else { continue };
                let members = by_team.iter().find(|(n, _)| *n == line.number).map(|(_, s)| s.as_slice()).unwrap_or(&[]);
                let h = healths(members);
                let states: Vec<u8> = h.iter().map(|&h| light_frame(h)).collect();
                let (action_key, suffix_key) = caption_of(&states, line.caption);
                *strip = Some(TeamFacts { flash: false, title_key: format!("TGW_TEAM_{}", line.number + 1), action_key, suffix_key, lights: lights_of(&h), states });
            }
            controlled = Some(squad.viewed(me).team.number as usize).filter(|&n| n < 4);
        }
        let page = squad.map(|squad| page_of(sim, me, squad)).unwrap_or_default();
        let (hold_all, sniper_control) = squad.map_or((false, false), |s| (s.hold_control(), s.sniper_control()));
        StripFacts { item: Some(item), slots, teams, controlled, hold_all, sniper_control, page }
    }

    /// What the strip shows, as a line of a dump
    pub fn line(&self) -> String {
        let item = self.item.as_ref().map_or("none".to_string(), |i| format!("{} {}/{} {}", i.name, i.rounds.as_deref().unwrap_or("-"), i.count.as_deref().unwrap_or("-"), i.fire.map_or("not a gun", |m| m.name())));
        let slots: Vec<String> = self.slots.iter().map(|s| s.as_ref().map_or("empty".to_string(), |s| format!("{}{}", s.icon.as_deref().unwrap_or("?"), if s.selected { "*" } else { "" }))).collect();
        let teams: Vec<String> = self.teams.iter().zip(tgw::COLOURS).map(|(t, c)| match t {
            Some(t) => format!("{c} {} {} [{}]", if t.flash { "flash" } else { "steady" }, t.action_key.as_deref().unwrap_or("-"), t.lights.iter().map(u8::to_string).collect::<Vec<_>>().join("")),
            None => format!("{c} none"),
        }).collect();
        format!("strip: item {item}; slots {}; teams {}; controlled {}; page {}", slots.join(" "), teams.join(", "), self.controlled.map_or("none".to_string(), |n| n.to_string()), page::PAGE_NAMES[self.page.mode as usize])
    }

    /// Fills in the picture files of the item in hand and of the slots, from `pictures` (the
    /// picture's file and the slot icon's file, for whose they are)
    pub fn name_art(&mut self, mut pictures: impl FnMut(&IconKey) -> (Option<String>, Option<String>)) {
        if let Some(item) = self.item.as_mut() {
            item.picture = item.key.as_ref().and_then(|k| pictures(k).0);
        }
        for s in self.slots.iter_mut().flatten() {
            s.icon = s.key.as_ref().and_then(|k| pictures(k).1);
        }
    }
}

/// The inventory window, the team column and the global buttons, in the panel's units
pub fn panel_draws(f: &StripFacts, t: &Tables, m: &dyn Measure, now_ms: u32) -> Vec<Draw> {
    // In the maps mode the maps take the place of the window and the page
    let mut out = if f.page.mode == PageMode::Maps { Vec::new() } else { iw::iw_draws(f, t, m) };
    out.extend(page::page_draws(&f.page, t, m, now_ms));
    out.extend(tgw::tgw_draws(f, t, m));
    out.extend(tgw::button_draws(f.hold_all, f.sniper_control));
    out
}

/// Where a line of text of this font goes to be centred in the rectangle (l, t, r, b, the right and
/// bottom inclusive): whole units, the fraction cut off
pub fn centred(m: &dyn Measure, font: &str, text: &str, rect: [i32; 4], origin: [f32; 2]) -> [f32; 2] {
    let [l, t, r, b] = rect;
    let x = (((r - l + 1) as f32 - m.width(font, text)) / 2.0).trunc();
    let y = (((b - t + 1) as f32 - m.height(font)) / 2.0).trunc();
    [origin[0] + l as f32 + x, origin[1] + t as f32 + y]
}

/// The draws moved by `by`
pub fn shifted(draws: Vec<Draw>, by: [f32; 2]) -> Vec<Draw> {
    draws.into_iter().map(|d| match d {
        Draw::Bitmap { name, frame, frames, x, y, src, size, alpha } => Draw::Bitmap { name, frame, frames, x: x + by[0], y: y + by[1], src, size, alpha },
        Draw::Text { font, gap, text, x, y, colour } => Draw::Text { font, gap, text, x: x + by[0], y: y + by[1], colour },
        Draw::Fill { rect, colour } => Draw::Fill { rect: [rect[0] + by[0], rect[1] + by[1], rect[2], rect[3]], colour },
        Draw::Outline { rect, colour } => Draw::Outline { rect: [rect[0] + by[0], rect[1] + by[1], rect[2], rect[3]], colour },
        Draw::Shade { rect, alpha } => Draw::Shade { rect: [rect[0] + by[0], rect[1] + by[1], rect[2], rect[3]], alpha },
        Draw::Clip(r) => Draw::Clip(r.map(|r| [r[0] + by[0], r[1] + by[1], r[2], r[3]])),
        other => other,
    }).collect()
}

/// A frame of one of the game's strips of art at a place
pub fn frame_at(name: &str, frames: u32, frame: u32, x: f32, y: f32) -> Draw {
    Draw::Bitmap { name: name.to_string(), frame, frames, x, y, src: None, size: None, alpha: 1.0 }
}

#[cfg(test)]
pub(crate) mod fakes {
    use super::*;

    /// Text for a test: every character this wide, every line this tall
    pub struct Fixed(pub f32, pub f32);

    impl Measure for Fixed {
        fn width(&self, _: &str, text: &str) -> f32 {
            self.0 * text.chars().count() as f32
        }

        fn height(&self, _: &str) -> f32 {
            self.1
        }
    }

    /// The colours the tests look up, by the game's keys
    pub fn tables() -> Tables {
        let mut t = Tables::default();
        t.colours.insert("RSC_IW_FILL".into(), [0, 0, 0]);
        t.colours.insert("RSC_IW_LINE".into(), [59, 212, 248]);
        t.colours.insert("RSC_IW_ROUNDS".into(), [230, 230, 230]);
        t.colours.insert("RSC_TIW_TITLE".into(), [230, 230, 231]);
        t.colours.insert("RSC_TIW_ACTION".into(), [0, 18, 0]);
        t.strings.insert("TEAM_ACTION_ASSAULTING".into(), "ASSAULTING".into());
        t.strings.insert("TGW_TEAM_1".into(), String::new());
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_member_page_takes_a_team_larger_than_the_setting() {
        assert_eq!(crate::plan::team_size(), crate::plan::TEAM_SIZE);
        assert_eq!(page_size(6), 6, "six men at the setting's four: six rows");
        assert_eq!(page_size(2), crate::plan::TEAM_SIZE);
    }

    #[test]
    fn the_fallen_have_the_last_lights() {
        let h = [Health::Dead, Health::Healthy, Health::Incapacitated, Health::Wounded];
        assert_eq!(lights_of(&h), vec![0, 1, 3, 2]);
        assert!(lights_of(&[]).is_empty());
    }

    #[test]
    fn a_weapons_file_names_its_picture_and_its_slot_icon() {
        let file = "ST_EQP_P90\r\n\"pw_p90_inv.rsb\"\r\n\"act_inv_assault.rsb\"\r\n50\r\n";
        assert_eq!(pictures_in(file), (Some("pw_p90_inv".to_string()), Some("act_inv_assault".to_string())));
        // A gadget's file has its name first, quoted
        let eq = "\"HeartbeatSensor\"\n\"ex_hbsensor_inv.rsb\"\t// bitmap\n\"act_inv_hb.rsb\"\n";
        assert_eq!(pictures_in(eq), (Some("ex_hbsensor_inv".to_string()), Some("act_inv_hb".to_string())));
        assert_eq!(pictures_in("nothing"), (None, None));
    }

    #[test]
    fn the_parts_are_where_the_panel_puts_them() {
        assert_eq!(part_rect(Part::Inventory), [160.0, 4.0, 158.0, 113.0]);
        assert_eq!(part_rect(Part::Page)[0..2], [320.0, 4.0]);
        assert_eq!(part_rect(Part::Teams)[0..2], [518.0, 4.0]);
    }

    #[test]
    fn the_member_page_has_the_small_map_and_the_maps_page_a_window_for_each_team() {
        assert_eq!(map_rects(PageMode::Member), vec![[3.0, 4.0, 155.0, 113.0]]);
        let four = map_rects(PageMode::Maps);
        assert_eq!(four.iter().map(|r| r[0]).collect::<Vec<_>>(), vec![3.0, 132.0, 261.0, 390.0]);
        assert!(four.iter().all(|r| r[1..] == [4.0, 127.0, 113.0]), "{four:?}");
        // Clear of the team column
        assert!(four.iter().all(|r| r[0] + r[2] <= part_rect(Part::Teams)[0]));
    }
}

#[cfg(test)]
mod gather_tests {
    use super::*;
    use crate::collision::{CollisionWorld, Params};
    use crate::sim::Config;
    use std::rc::Rc;

    fn sim() -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        for k in 0..3 {
            sim.add_player([k as f32 * 50.0, 0.0, -350.0]).unwrap();
        }
        sim
    }

    #[test]
    fn both_huds_show_the_mode_of_the_implicit_gun_safety_included() {
        let mut sim = sim();
        sim.fire_select = true;
        assert!(sim.players[0].arms.held.is_empty());
        sim.players[0].arms.bare = Mode::Safety;
        let f = StripFacts::gather(&sim, 0, &[0], None, None);
        assert_eq!(f.item.expect("the gun in hand").fire, Some(Mode::Safety), "the classic strip");
        let modern = Facts::gather(&sim, 0, &[0], None, None);
        assert_eq!(modern.in_hand.mode, Some(Mode::Safety.name()), "the modern panels");
        // Without the rule the implicit gun shows as it did: auto in the strip, no mode in the panels
        sim.fire_select = false;
        assert_eq!(StripFacts::gather(&sim, 0, &[0], None, None).item.unwrap().fire, Some(Mode::Auto));
        assert_eq!(Facts::gather(&sim, 0, &[0], None, None).in_hand.mode, None);
    }

    #[test]
    fn the_gun_in_hand_gives_its_numbers_and_the_teams_are_missing_without_a_squad() {
        let sim = sim();
        let f = StripFacts::gather(&sim, 0, &[0], None, None);
        let item = f.item.expect("the gun in hand");
        assert_eq!(item.rounds.as_deref(), Some("30"));
        assert!(item.count.is_some());
        assert!(item.fire.is_some() && item.class.is_none(), "the line under the name has no rule yet");
        assert!(f.teams.iter().all(Option::is_none) && f.controlled.is_none());
    }

    #[test]
    fn the_member_page_shows_the_plans_actor_and_kit() {
        let sim = sim();
        let mut squad = Squad::new(None);
        squad.name(0, "Arnavisca, Santiago");
        let f = StripFacts::gather(&sim, 0, &[0], Some(&squad), None);
        let row = &f.page.rows[0];
        assert_eq!((row.slot, row.name.as_str(), row.kit.as_str(), &row.small_face), (0, "", "", &None), "without an actor: no name, no kit, no face");
        let card = crate::sim::squad::MemberCard { name: "Santiago Arnavisca".into(), small_face: Some("arnavisf".into()), leader_face: Some("arnavisl".into()), kit: "Grey Medium-UMP 45SD".into() };
        squad.set_card(0, card);
        let f = StripFacts::gather(&sim, 0, &[0], Some(&squad), None);
        let row = &f.page.rows[0];
        assert_eq!((row.name.as_str(), row.kit.as_str()), ("Arnavisca", "Grey Medium-UMP 45SD"));
        assert_eq!((row.small_face.as_deref(), row.leader_face.as_deref()), (Some("arnavisf"), Some("arnavisl")));
    }

    #[test]
    fn the_players_team_has_a_strip_with_its_lights_and_the_marker() {
        let mut sim = sim();
        let squad = Squad::new(None);
        let f = StripFacts::gather(&sim, 0, &[0, 1, 2], Some(&squad), None);
        assert_eq!(f.controlled, Some(0));
        let own = f.teams[0].as_ref().expect("the player's team");
        assert_eq!(own.lights, vec![0], "the player alone: the squad has no members yet");
        assert!(!own.flash && own.title_key == "TGW_TEAM_1");
        sim.players[0].hp = 0.0;
        let f = StripFacts::gather(&sim, 0, &[0], Some(&squad), None);
        assert_eq!(f.teams[0].as_ref().unwrap().lights, vec![3]);
    }
}

#[cfg(test)]
mod rule_tests {
    use super::*;
    use crate::collision::{CollisionWorld, Params};
    use crate::equipment::{parse_item, GrenadeDef};
    use crate::sim::Config;
    use std::rc::Rc;

    const HB: &str = "ST_EQP_HBSENSOR\n\"HeartbeatSensor\"\nSpecial\n20\n\"a.rsb\"\n\"b.rsb\"\n\"original cross\"\n";
    const BREACH: &str = "ST_EQP_BREACHING_CHARGE\n\"BreachingCharge\"\n\"Remote Charge\"\n30\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"breach_charge.qob\"\n\"Breaching Charge\"";

    fn sim() -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]).unwrap();
        sim.give_items(0, &[(Rc::new(parse_item(HB).unwrap()), 1), (Rc::new(parse_item(BREACH).unwrap()), 2)]);
        sim.equip(0, &[(Rc::new(GrenadeDef::frag()), 3)]);
        sim
    }

    #[test]
    fn the_action_words_are_unknown_out_of_action_or_the_squads_own() {
        assert_eq!(caption_of(&[], Some(("TEAM_ACTION_SNIPING", None))), (Some("TEAM_ACTION_UNKNOWN".into()), None));
        assert_eq!(caption_of(&[2, 3], Some(("TEAM_ACTION_SNIPING", None))), (Some("TEAM_ACTION_OUTOFACTION".into()), None));
        assert_eq!(caption_of(&[0, 3], Some(("TEAM_ACTION_SNIPING", Some(1)))), (Some("TEAM_ACTION_SNIPING".into()), Some("TEAM_ACTION_B_SUFFIX".into())));
        assert_eq!(caption_of(&[0, 3], None), (None, None), "no words where the squad has none");
    }

    #[test]
    fn a_strip_flashes_for_a_second_after_a_member_changes_and_not_for_a_reordering() {
        let team = |states: &[u8]| Some(TeamFacts { states: states.to_vec(), ..TeamFacts::default() });
        let mut f = Flashes::default();
        let mut run = |now: f32, states: &[u8]| {
            let mut teams: [Option<TeamFacts>; 4] = [team(states), None, None, None];
            f.update(now, &mut teams);
            teams[0].as_ref().unwrap().flash
        };
        assert!(!run(0.0, &[0, 0]), "the first sight is not a change");
        assert!(!run(0.5, &[0, 0]));
        assert!(run(1.0, &[0, 1]), "a member is wounded");
        assert!(run(1.9, &[0, 1]));
        assert!(!run(2.1, &[0, 1]), "a second later it is over");
        assert!(!run(3.0, &[1, 0]), "the same members in another order");
    }

    #[test]
    fn the_first_item_in_the_plans_order_is_slot_two_and_the_last_of_the_rest_is_slot_three() {
        let mut sim = sim();
        sim.set_item_order(0, vec!["breachingcharge".into(), "fraggrenade".into(), "heartbeatsensor".into()]);
        let f = StripFacts::gather(&sim, 0, &[0], None, None);
        assert_eq!(f.slots[2].as_ref().unwrap().key, Some(IconKey::Item("BreachingCharge".into())));
        assert_eq!(f.slots[3].as_ref().unwrap().key, Some(IconKey::Item("HeartbeatSensor".into())), "drawn over the grenade");
        sim.set_item_order(0, vec!["fraggrenade".into(), "heartbeatsensor".into(), "breachingcharge".into()]);
        let f = StripFacts::gather(&sim, 0, &[0], None, None);
        assert_eq!(f.slots[2].as_ref().unwrap().key, Some(IconKey::Grenade("FragGrenade".into())));
        assert_eq!(f.slots[3].as_ref().unwrap().key, Some(IconKey::Item("BreachingCharge".into())));
    }

    #[test]
    fn the_modern_kit_column_has_the_strips_four_slots_in_the_strips_order_with_counts() {
        let mut sim = sim();
        for order in [vec!["breachingcharge", "fraggrenade", "heartbeatsensor"], vec!["fraggrenade", "heartbeatsensor", "breachingcharge"]] {
            sim.set_item_order(0, order.into_iter().map(String::from).collect());
            let strip = StripFacts::gather(&sim, 0, &[0], None, None);
            let kit = Facts::gather(&sim, 0, &[0], None, None).kit;
            for k in 0..4 {
                let (a, b) = (kit[k].as_ref().map(|c| (Some(c.key.clone()), c.selected)), strip.slots[k].as_ref().map(|s| (s.key.clone(), s.selected)));
                assert_eq!(a, b, "slot {k}");
            }
            // A grenade and a charge say how many; a sensor does not
            let count = |key: &IconKey| kit.iter().flatten().find(|c| &c.key == key).map(|c| c.count.clone());
            for (key, want) in [(IconKey::Grenade("FragGrenade".into()), "3"), (IconKey::Item("BreachingCharge".into()), "2")] {
                if let Some(c) = count(&key) {
                    assert_eq!(c.as_deref(), Some(want), "{key:?}");
                }
            }
            if let Some(c) = count(&IconKey::Item("HeartbeatSensor".into())) {
                assert_eq!(c, None);
            }
        }
    }

    #[test]
    fn a_slot_with_nothing_in_it_is_empty_in_the_kit_column() {
        let mut sim = sim();
        sim.set_item_order(0, vec!["fraggrenade".into()]);
        let kit = Facts::gather(&sim, 0, &[0], None, None).kit;
        assert!(kit[1].is_none(), "no secondary: the second slot is empty");
        assert!(crate::hud_modern::kit_look(&kit[1]).art == crate::hud_modern::KitArt::Empty);
    }

    #[test]
    fn the_count_cell_has_a_number_for_every_item() {
        let mut sim = sim();
        // The sensor is a special item: 1
        assert!(sim.select_gadget(0));
        let f = StripFacts::gather(&sim, 0, &[0], None, None);
        assert_eq!(f.item.unwrap().count.as_deref(), Some("1"));
        // The charges: how many
        assert!(sim.select_gadget(0));
        let f = StripFacts::gather(&sim, 0, &[0], None, None);
        assert_eq!(f.item.as_ref().unwrap().name.is_empty(), false);
        assert_eq!(f.item.unwrap().count.as_deref(), Some("2"));
    }
}
