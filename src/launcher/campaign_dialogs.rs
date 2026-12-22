//! The CAMPAIGN page's name entry, which NEW CAMPAIGN and BRANCH CAMPAIGN open over the page: the name box, the
//! difficulty radio (RECRUIT, VETERAN, ELITE with their medals; shown off for a branch, which keeps its source's
//! difficulty), ENTER and CANCEL, as the game's own name entry has them.
//!
//! The box takes typed text (a keyboard, or Steam's on-screen keyboard typing into it); the pad reaches the box, the
//! radio, ENTER and CANCEL with the d-pad and uses them with A; B is CANCEL. ENTER does nothing for a name with no
//! letter and no digit, shows the game's notice for a name a campaign of the pack already has (in any case), and
//! otherwise makes the campaign: a new one with its first mission's save (everyone healthy, nobody available), or a
//! branch holding the source's saves of the missions up to the one it was branched at.

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use super::super::draw::Ink;
use super::super::focus::{Action, Dir};
use super::super::prompts::{self, Glyphs};
use super::super::tokens::{ACCENT, DIM, HOVER, LINE, ON_ACCENT, PANEL, RADIUS, RAISED, SPACE, TEXT};
use super::super::widgets;
use super::campaign_page::{DIFFICULTY_KEYS, GAP, NAME_TEXT, NOTE_BODY, ROW_PAD, SMALL_TEXT};
use crate::campaign_save::{self as save, SaveRoots};
use crate::datapath::DataPath;
use crate::shell::campaign_ui::{initial_roster, VETERAN};

/// A place the pad's focus can be in the name entry
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Field {
    #[default]
    Name,
    /// The difficulty radio's button: 0 RECRUIT, 1 VETERAN, 2 ELITE
    Radio(u32),
    Enter,
    Cancel,
}

/// What an action in the name entry asks for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Stay,
    Enter,
    Cancel,
}

/// What ENTER did
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The name has no letter and no digit: nothing happens
    Refused,
    /// A campaign of the pack has the name already: the game's notice
    Taken,
    /// The campaign made (its folder), and the mission of the pack's list it is on (its first, or the branch's)
    Made { folder: String, mission: usize },
    /// A file could not be written
    Failed(String),
}

/// The name entry open over the CAMPAIGN page
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameEntry {
    /// The campaign pack the campaign is made in
    pub pack: String,
    /// BRANCH: the source campaign's folder and the mission file it is branched at
    pub branch_of: Option<(String, String)>,
    pub name: String,
    /// 0 recruit, 1 veteran, 2 elite: chosen for a new campaign, the source's for a branch
    pub difficulty: u32,
    pub focus: Field,
    /// The game's notice of a taken name is up (until the name changes)
    pub taken: bool,
    /// Why the last ENTER made nothing, when a file could not be written
    pub failed: Option<String>,
}

impl NameEntry {
    /// NEW CAMPAIGN in `pack`: an empty name, VETERAN, the focus in the box
    pub fn new(pack: &str) -> NameEntry {
        NameEntry { pack: pack.to_string(), branch_of: None, name: String::new(), difficulty: VETERAN, focus: Field::Name, taken: false, failed: None }
    }

    /// BRANCH CAMPAIGN of the campaign in `folder` of `pack` at its mission `mission`, keeping its `difficulty`
    pub fn branch(pack: &str, folder: &str, mission: &str, difficulty: u32) -> NameEntry {
        NameEntry { branch_of: Some((folder.to_string(), mission.to_string())), difficulty, ..NameEntry::new(pack) }
    }

    /// The name typed: control characters left out, at most the box's 32 characters; a changed name takes the
    /// taken-name notice down
    pub fn set_name(&mut self, text: &str) {
        let name: String = text.chars().filter(|c| !c.is_control()).take(save::NAME_LIMIT).collect();
        if name != self.name {
            self.taken = false;
            self.failed = None;
        }
        self.name = name;
    }

    /// The places the focus goes through, in order: the box, the radio (not for a branch, whose radio is off), ENTER,
    /// CANCEL
    pub fn fields(&self) -> Vec<Field> {
        let mut v = vec![Field::Name];
        if self.branch_of.is_none() {
            v.extend((0..DIFFICULTY_KEYS.len() as u32).map(Field::Radio));
        }
        v.extend([Field::Enter, Field::Cancel]);
        v
    }

    /// One action of the pad or the keys: up and down (left and right too, outside the box) move the focus, A uses
    /// what it is on (in the box: ENTER), B is CANCEL
    pub fn act(&mut self, a: Action) -> Press {
        let fields = self.fields();
        let at = fields.iter().position(|f| *f == self.focus).unwrap_or(0);
        let step = |back: bool| if back { at.saturating_sub(1) } else { (at + 1).min(fields.len() - 1) };
        match a {
            Action::Move(Dir::Up) => self.focus = fields[step(true)],
            Action::Move(Dir::Down) => self.focus = fields[step(false)],
            Action::Move(Dir::Left) if self.focus != Field::Name => self.focus = fields[step(true)],
            Action::Move(Dir::Right) if self.focus != Field::Name => self.focus = fields[step(false)],
            Action::Back => return Press::Cancel,
            Action::Confirm => match self.focus {
                Field::Name | Field::Enter => return Press::Enter,
                Field::Cancel => return Press::Cancel,
                Field::Radio(k) => self.difficulty = k,
            },
            _ => {}
        }
        Press::Stay
    }

    /// ENTER in the pack's save area `roots`, whose campaign's missions are `list` (the mission files in the list's
    /// order) and whose actor files `dp` finds
    pub fn enter(&mut self, roots: &SaveRoots, list: &[String], dp: &DataPath) -> Outcome {
        if !save::name_ok(&self.name) {
            return Outcome::Refused;
        }
        let campaigns = save::list_campaigns(roots);
        if save::name_taken(&campaigns, &self.name) {
            self.taken = true;
            return Outcome::Taken;
        }
        let made = match &self.branch_of {
            Some((folder, mission)) => {
                let Some(source) = campaigns.iter().find(|k| k.record.folder.eq_ignore_ascii_case(folder)) else {
                    return self.fail("the campaign to branch is gone".to_string());
                };
                let Some(at) = list.iter().position(|m| m.eq_ignore_ascii_case(mission)) else {
                    return self.fail(format!("{mission} is not in the mission list"));
                };
                // A branch whose saves cannot all be copied as saves is not made
                save::branch_campaign(roots, source, &self.name, &list[..=at]).map(|(made, _)| (made, at))
            }
            None => {
                let Some(first) = list.first() else { return self.fail("the pack has no campaign mission".to_string()) };
                let (slots, actors) = crate::shell::roster_page::slots(dp);
                let (roster, actors) = initial_roster(&slots, actors);
                // The campaign is listed only once mission 0's save is written
                save::new_campaign_starting(roots, &self.name, self.difficulty, first, |cmp| save::SaveFile {
                    mission: first.to_ascii_uppercase(),
                    campaign_file: cmp.to_string(),
                    roster_second: actors,
                    roster,
                    results: None,
                })
                .map(|made| (made, 0))
            }
        };
        match made {
            Ok((made, mission)) => Outcome::Made { folder: made.record.folder, mission },
            Err(e) => self.fail(e.to_string()),
        }
    }

    fn fail(&mut self, why: String) -> Outcome {
        self.failed = Some(why.clone());
        Outcome::Failed(why)
    }
}

// ---------------------------------------------------------------------------- its layout

/// Where the name entry's parts are, in a window of `size` (from its top left)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntryLayout {
    pub panel: Rect,
    pub title: Rect,
    pub label: Rect,
    pub name: Rect,
    pub radios: [Rect; 3],
    pub status: Rect,
    pub enter: Rect,
    pub cancel: Rect,
}

/// The panel's width, its title's and the box label's lines, a radio button's height, the notice's line, ENTER's and
/// CANCEL's width (u)
const PANEL_W: f32 = 560.0;
const TITLE_H: f32 = 32.0;
const LABEL_H: f32 = 24.0;
const RADIO_H: f32 = 40.0;
const STATUS_H: f32 = 24.0;
const BUTTON_W: f32 = 160.0;
/// The radio's ring and its dot, the medal's size beside it (u)
const RING_R: f32 = 9.0;
const DOT_R: f32 = 5.0;
const MEDAL_H: f32 = 28.0;
/// The shade over the page behind the entry
const SHADE: u8 = 160;

/// The name entry's parts in a window `size` points big at unit `u`: one column in a panel centred in the window
pub fn entry_layout(size: [f32; 2], u: f32) -> EntryLayout {
    let pad = SPACE[2] * u;
    let gap = SPACE[0] * u;
    let w = PANEL_W * u;
    let row = |h: f32| h * u + gap;
    let h = 2.0 * pad + row(TITLE_H) + row(LABEL_H) + row(SPACE[4]) + DIFFICULTY_KEYS.len() as f32 * row(RADIO_H) + row(STATUS_H) + SPACE[4] * u;
    let panel = Rect::from_center_size(Pos2::new(size[0] / 2.0, size[1] / 2.0), Vec2::new(w, h));
    let inner = w - 2.0 * pad;
    let mut y = panel.top() + pad;
    let mut take = |h: f32| {
        let r = Rect::from_min_size(Pos2::new(panel.left() + pad, y), Vec2::new(inner, h * u));
        y += h * u + gap;
        r
    };
    let title = take(TITLE_H);
    let label = take(LABEL_H);
    let name = take(SPACE[4]);
    let radios = [take(RADIO_H), take(RADIO_H), take(RADIO_H)];
    let status = take(STATUS_H);
    let buttons = take(SPACE[4]);
    let cancel = Rect::from_min_size(Pos2::new(buttons.right() - BUTTON_W * u, buttons.top()), Vec2::new(BUTTON_W * u, buttons.height()));
    let enter = Rect::from_min_size(Pos2::new(cancel.left() - SPACE[1] * u - BUTTON_W * u, buttons.top()), cancel.size());
    EntryLayout { panel, title, label, name, radios, status, enter, cancel }
}

impl EntryLayout {
    fn moved(self, by: Vec2) -> EntryLayout {
        let m = |r: Rect| r.translate(by);
        EntryLayout { panel: m(self.panel), title: m(self.title), label: m(self.label), name: m(self.name), radios: self.radios.map(m), status: m(self.status), enter: m(self.enter), cancel: m(self.cancel) }
    }
}

// ---------------------------------------------------------------------------- its draw

/// The name box's id
const NAME_ID: &str = "campaign-entry-name";

impl super::Launcher {
    /// The name entry over the CAMPAIGN page, drawn, with the frame's actions (`acts`, the pad's and the keys') and its
    /// clicks and typing taken: what was pressed
    pub(super) fn campaign_entry_frame(&mut self, ui: &egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, acts: &[Action]) -> Press {
        let Some(mut e) = self.campaign.entry.take() else { return Press::Stay };
        let ctx = ink.cx.ctx.clone();
        let u = ink.cx.u;
        let mut press = Press::Stay;
        for a in acts {
            let p = e.act(*a);
            if press == Press::Stay {
                press = p;
            }
        }
        let win = ctx.content_rect();
        let l = entry_layout([win.width(), win.height()], u).moved(win.min.to_vec2());
        let branch = e.branch_of.is_some();
        let title = self.word(if branch { "SPM_BRANCH_CAMPAIGN" } else { "SPM_NEW_CAMPAIGN" });
        let label = self.word("SPM_CAMPAIGN_NAME");
        let words: Vec<String> = DIFFICULTY_KEYS.iter().map(|k| self.word(k)).collect();
        let medals: Vec<Option<egui::TextureHandle>> = (0..DIFFICULTY_KEYS.len()).map(|k| self.gear().medal(&ctx, crate::shell::rewards::difficulty_row(k))).collect();
        let (enter_word, cancel_word, status_word) = (self.word("SPM_ENTER"), self.word("SPM_CANCEL"), self.word("SPM_STATUS_TEXT"));
        let id = egui::Id::new("campaign-entry");
        // The page under the entry, shaded
        ink.cx.p.rect_filled(win, 0.0, Color32::from_black_alpha(SHADE));
        let clicked = widgets::overlay(ink, ui, id, win, |aui, ink| {
            let mut clicked = None;
            ink.round(l.panel, RADIUS, PANEL);
            ink.cx.p.rect_stroke(l.panel, RADIUS * u, Stroke::new(u.max(1.0), LINE), StrokeKind::Inside);
            ink.say_in(NAME_TEXT, l.title, Align::Min, 0.0, &title.to_uppercase(), TEXT);
            ink.say_in(SMALL_TEXT, l.label, Align::Min, 0.0, &label.to_uppercase(), DIM);
            // The box: typed text goes in while it has the focus
            let mut text = e.name.clone();
            let edit = egui::TextEdit::singleline(&mut text).id(egui::Id::new(NAME_ID)).char_limit(save::NAME_LIMIT).font(ink.body_font(NOTE_BODY)).margin(Vec2::new(GAP * u, GAP * u));
            let resp = aui.put(l.name, edit);
            if resp.gained_focus() || resp.clicked() {
                e.focus = Field::Name;
            }
            if resp.lost_focus() && aui.input(|i| i.key_pressed(egui::Key::Enter)) {
                clicked = Some(Press::Enter);
            } else if resp.lost_focus() && aui.input(|i| i.key_pressed(egui::Key::Escape)) {
                clicked = Some(Press::Cancel);
            } else if e.focus == Field::Name && !resp.has_focus() {
                resp.request_focus();
            } else if e.focus != Field::Name && resp.has_focus() {
                resp.surrender_focus();
            }
            e.set_name(&text);
            if e.focus == Field::Name {
                ink.ring(l.name);
            }
            // The radio: the difficulty's medal and word; off for a branch (the source's difficulty marked)
            for (k, r) in l.radios.iter().enumerate() {
                let k32 = k as u32;
                let resp = aui.interact(*r, id.with(("radio", k)), Sense::click());
                let resp = if branch { resp } else { resp.on_hover_cursor(CursorIcon::PointingHand) };
                if !branch && resp.clicked() {
                    e.difficulty = k32;
                    e.focus = Field::Radio(k32);
                }
                let colour = if branch { DIM } else { TEXT };
                if !branch && resp.hovered() {
                    ink.cx.p.rect_stroke(*r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
                }
                let c = Pos2::new(r.left() + ROW_PAD * u, r.center().y);
                ink.cx.p.circle_stroke(c, RING_R * u, Stroke::new(u.max(1.0), colour));
                if e.difficulty == k32 {
                    ink.cx.p.circle_filled(c, DOT_R * u, if branch { DIM } else { ACCENT });
                }
                let mut x = c.x + RING_R * u + GAP * u;
                if let Some(t) = &medals[k] {
                    let sz = t.size_vec2() * (MEDAL_H * u / t.size_vec2().y.max(1.0));
                    let tint = if branch { DIM } else { Color32::WHITE };
                    ink.cx.p.image(t.id(), Rect::from_min_size(Pos2::new(x, r.center().y - sz.y / 2.0), sz), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
                    x += sz.x + GAP * u;
                }
                ink.say_in(NAME_TEXT, Rect::from_min_max(Pos2::new(x, r.top()), r.max), Align::Min, 0.0, &words[k].to_uppercase(), colour);
                if e.focus == Field::Radio(k32) {
                    ink.ring(*r);
                }
            }
            // The game's notice of a taken name, or why nothing was made
            if let Some(why) = e.failed.clone().or_else(|| e.taken.then(|| status_word.clone())) {
                ink.body(l.status, NOTE_BODY, 1, &why, TEXT);
            }
            // ENTER and CANCEL
            for (r, field, word, primary) in [(l.enter, Field::Enter, &enter_word, true), (l.cancel, Field::Cancel, &cancel_word, false)] {
                let resp = aui.interact(r, id.with(word.as_str()), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                ink.round(r, RADIUS, if primary { ACCENT } else { RAISED });
                let act = if primary { Action::Confirm } else { Action::Back };
                let kw = if primary { 0.0 } else { prompts::draw(ink, g, set, Pos2::new(r.left() + GAP * u, r.center().y - prompts::KEYCAP_H * u / 2.0), act, super::super::input::binding(act).label, false) };
                let pad = if kw > 0.0 { GAP * u + kw + GAP * u } else { 0.0 };
                ink.say_in(NAME_TEXT, r, if kw > 0.0 { Align::Min } else { Align::Center }, pad, &word.to_uppercase(), if primary { ON_ACCENT } else { TEXT });
                if resp.hovered() {
                    ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
                }
                if e.focus == field {
                    ink.ring(r);
                }
                if resp.clicked() {
                    e.focus = field;
                    clicked = Some(if primary { Press::Enter } else { Press::Cancel });
                }
            }
            clicked
        });
        self.campaign.entry_rects = Some(l);
        self.campaign.entry = Some(e);
        match (press, clicked) {
            (Press::Stay, Some(p)) => p,
            (p, _) => p,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::focus::{Action, Dir};
    use crate::campaign_save::{self as save, CampaignRecord, SaveRoots};
    use crate::datapath::DataPath;
    use crate::gamedata::Play;
    use eframe::egui;

    const PACK: &str = "Rainbow Six";

    // An install with the pack's campaign CL01, CL02, CL03, two actor files, and its own campaign camp0000 "RAINBOW"
    // (elite) that reached CL01 and CL02; the user data folder beside it
    fn install() -> (tempfile::TempDir, tempfile::TempDir, SaveRoots, DataPath, Vec<String>) {
        let root = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        let write = |rel: &str, bytes: &[u8]| {
            let p = root.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        };
        let kits = "\"k1.kit\"\t\"k2.kit\"\t\"k3.kit\"\t\"k4.kit\"\t\"k5.kit\"\n";
        let mut lst = String::from("// h\n3\t// total\n3\t// campaign\n");
        for m in ["CL01", "CL02", "CL03"] {
            lst += &format!("\"{m}.mis\"\n\"{m}.brf\"\n\"{m}.int\"\n\"{m}.spl\"\n{kits}");
        }
        write("mods/Rainbow Six/mission/mission.lst", lst.as_bytes());
        write("ModsSettings.txt", b"\"\\mods\\Rainbow Six\"\n");
        write("mods/Rainbow Six/actor/Alpha.act", b"");
        write("mods/Rainbow Six/actor/Bravo.act", b"");
        let shipped = CampaignRecord { name: "RAINBOW".into(), folder: "camp0000".into(), difficulty: 2, flag: true, tail: "0".into() };
        write("mods/Rainbow Six/save/camp0000.cmp", shipped.to_text().as_bytes());
        for m in ["CL01", "CL02"] {
            let sav = save::SaveFile { mission: format!("{m}.MIS"), campaign_file: "camp0000.cmp".into(), roster_second: 0, roster: Vec::new(), results: None };
            write(&format!("mods/Rainbow Six/save/camp0000/{m}.sav"), &sav.to_bytes().unwrap());
        }
        let roots = SaveRoots::for_pack(root.path(), PACK, user.path());
        let dp = DataPath::made_for(root.path(), Play::Campaign(PACK));
        let list = ["CL01.mis", "CL02.mis", "CL03.mis"].map(String::from).to_vec();
        (root, user, roots, dp, list)
    }

    fn type_in(e: &mut NameEntry, text: &str) {
        let mut name = e.name.clone();
        name.push_str(text);
        e.set_name(&name);
    }

    fn user_cmps(roots: &SaveRoots) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(&roots.user).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".cmp")).collect();
        v.sort();
        v
    }

    #[test]
    fn new_campaign_writes_a_cmp_with_the_chosen_difficulty() {
        let (_r, _u, roots, dp, list) = install();
        let mut e = NameEntry::new(PACK);
        assert_eq!(e.difficulty, 1, "a new campaign starts at VETERAN");
        assert_eq!(e.branch_of, None);
        type_in(&mut e, "Bravo Team");
        // The pad: down from the box to the radio, down twice to ELITE, A checks it
        assert_eq!(e.focus, Field::Name);
        for a in [Action::Move(Dir::Down), Action::Move(Dir::Down), Action::Move(Dir::Down)] {
            assert_eq!(e.act(a), Press::Stay);
        }
        assert_eq!(e.focus, Field::Radio(2));
        assert_eq!(e.act(Action::Confirm), Press::Stay);
        assert_eq!(e.difficulty, 2, "A on ELITE checks it");
        e.act(Action::Move(Dir::Down));
        assert_eq!(e.focus, Field::Enter);
        assert_eq!(e.act(Action::Confirm), Press::Enter);
        let made = e.enter(&roots, &list, &dp);
        assert_eq!(made, Outcome::Made { folder: "camp0001".into(), mission: 0 }, "the first free number");
        let k = save::list_campaigns(&roots).into_iter().find(|k| k.record.folder == "camp0001").expect("listed");
        assert_eq!((k.record.name.as_str(), k.record.difficulty), ("Bravo Team", 2));
        // Mission 0's save: its file, the campaign's record, one place per actor file, nobody available
        let sav = save::read_sav(&roots, &k, "CL01.mis").expect("mission 0's save");
        assert_eq!((sav.mission.as_str(), sav.campaign_file.as_str(), sav.roster_second), ("CL01.MIS", "camp0001.cmp", 2));
        assert_eq!(sav.roster.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Alpha.act", "Bravo.act"]);
        assert!(sav.roster.iter().all(|r| !r.available && r.health == save::HEALTHY && !r.fatigued));
        assert!(sav.results.is_none());
    }

    #[test]
    fn a_taken_name_in_any_case_makes_nothing() {
        let (_r, _u, roots, dp, list) = install();
        let mut e = NameEntry::new(PACK);
        type_in(&mut e, "rainbow");
        assert_eq!(e.enter(&roots, &list, &dp), Outcome::Taken);
        assert!(e.taken, "the game's notice of a taken name is up");
        assert!(user_cmps(&roots).is_empty(), "nothing made");
        // A changed name takes the notice down
        type_in(&mut e, "2");
        assert!(!e.taken);
    }

    #[test]
    fn a_name_without_letters_or_digits_does_nothing() {
        let (_r, _u, roots, dp, list) = install();
        for name in ["", "   ", "!? -"] {
            let mut e = NameEntry::new(PACK);
            type_in(&mut e, name);
            assert_eq!(e.enter(&roots, &list, &dp), Outcome::Refused, "{name:?}");
            assert!(!e.taken, "no notice for {name:?}");
        }
        assert!(user_cmps(&roots).is_empty());
        // The box takes at most 32 characters
        let mut e = NameEntry::new(PACK);
        type_in(&mut e, &"A".repeat(40));
        assert_eq!(e.name.chars().count(), save::NAME_LIMIT);
    }

    #[test]
    fn branch_keeps_the_sources_difficulty_and_its_missions() {
        let (_r, _u, roots, dp, list) = install();
        // Branched from RAINBOW (elite) at CL01: the radio is off, the pad skips it
        let mut e = NameEntry::branch(PACK, "camp0000", "CL01.mis", 2);
        assert_eq!(e.branch_of, Some(("camp0000".to_string(), "CL01.mis".to_string())));
        assert!(e.fields().iter().all(|f| !matches!(f, Field::Radio(_))), "{:?}", e.fields());
        e.act(Action::Move(Dir::Down));
        assert_eq!(e.focus, Field::Enter, "down from the box is ENTER");
        type_in(&mut e, "Second Try");
        assert_eq!(e.enter(&roots, &list, &dp), Outcome::Made { folder: "camp0001".into(), mission: 0 });
        let k = save::list_campaigns(&roots).into_iter().find(|k| k.record.folder == "camp0001").expect("listed");
        assert_eq!((k.record.name.as_str(), k.record.difficulty), ("Second Try", 2), "the source's difficulty");
        assert_eq!(save::reached_missions(&roots, &k, &list), [0], "the missions up to the branch's");
        assert_eq!(save::read_sav(&roots, &k, "CL01.mis").unwrap().mission, "CL01.MIS", "a save that reads");
        // Branched at CL02: both saves
        let mut e = NameEntry::branch(PACK, "camp0000", "CL02.mis", 2);
        type_in(&mut e, "Third");
        assert_eq!(e.enter(&roots, &list, &dp), Outcome::Made { folder: "camp0002".into(), mission: 1 });
        let k = save::list_campaigns(&roots).into_iter().find(|k| k.record.folder == "camp0002").unwrap();
        assert_eq!(save::reached_missions(&roots, &k, &list), [0, 1]);
    }

    #[test]
    fn a_branch_whose_save_cannot_be_read_makes_nothing_and_says_why() {
        let (r, _u, roots, dp, list) = install();
        std::fs::write(r.path().join("mods/Rainbow Six/save/camp0000/CL02.sav"), b"not a save").unwrap();
        let mut e = NameEntry::branch(PACK, "camp0000", "CL02.mis", 2);
        type_in(&mut e, "Broken");
        assert!(matches!(e.enter(&roots, &list, &dp), Outcome::Failed(_)));
        assert!(e.failed.is_some());
        assert!(user_cmps(&roots).is_empty(), "no campaign is published");
    }

    #[test]
    fn b_and_cancel_leave_the_entry_and_the_pad_reaches_every_field() {
        let mut e = NameEntry::new(PACK);
        assert_eq!(e.fields(), [Field::Name, Field::Radio(0), Field::Radio(1), Field::Radio(2), Field::Enter, Field::Cancel]);
        let mut seen = vec![e.focus];
        for _ in 0..6 {
            e.act(Action::Move(Dir::Down));
            seen.push(e.focus);
        }
        assert_eq!(seen, [Field::Name, Field::Radio(0), Field::Radio(1), Field::Radio(2), Field::Enter, Field::Cancel, Field::Cancel]);
        e.act(Action::Move(Dir::Left));
        assert_eq!(e.focus, Field::Enter, "left from CANCEL is ENTER");
        e.act(Action::Move(Dir::Right));
        assert_eq!(e.act(Action::Confirm), Press::Cancel, "A on CANCEL");
        assert_eq!(NameEntry::new(PACK).act(Action::Back), Press::Cancel, "B");
        // A in the box is ENTER (the keyboard's Return after the name)
        assert_eq!(NameEntry::new(PACK).act(Action::Confirm), Press::Enter);
    }

    #[test]
    fn the_entry_fits_720_1080_and_ultrawide_windows() {
        for size in [[1280.0, 720.0], [1920.0, 1080.0], [3440.0, 1440.0], [1024.0, 768.0]] {
            let u = super::super::super::ops_layout::unit(size);
            let l = entry_layout(size, u);
            let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]));
            assert!(window.contains_rect(l.panel), "{size:?}");
            let parts: Vec<(&str, egui::Rect)> = [("title", l.title), ("label", l.label), ("name", l.name), ("r0", l.radios[0]), ("r1", l.radios[1]), ("r2", l.radios[2]), ("status", l.status), ("enter", l.enter), ("cancel", l.cancel)].into();
            for (i, (a, ra)) in parts.iter().enumerate() {
                assert!(l.panel.contains_rect(*ra), "{a} out of the panel at {size:?}");
                for (b, rb) in &parts[i + 1..] {
                    assert!(!ra.intersects(*rb), "{a} and {b} overlap at {size:?}");
                }
            }
        }
    }
}
