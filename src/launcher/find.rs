//! FIND on the launcher's OPTIONS: every setting A to Z as real rows, each tagged with its page (par+: launcher_options)

use super::super::settings::{self, Kind, Row, Value};
use super::Launcher;

/// The line beside FIND's title, and under the box when nothing matches
pub(super) const NOTE: &str = "Every setting, A to Z. LB and RB jump to the next letter.";
pub(super) const NOTHING: &str = "No setting has that in its name. Try a shorter word.";

/// A setting found: its page, its place on it, and its row
#[derive(Clone, Debug)]
pub(super) struct Found {
    pub group: usize,
    pub at: usize,
    pub page: String,
    pub row: Row,
}

/// FIND while it is open: the words typed, and where the player was
#[derive(Clone, Debug, Default)]
pub(super) struct Find {
    pub text: String,
    pub back: (super::options_page::Zone, usize, usize),
}

/// The first row of the next letter after row `at` of the A to Z list, or of the one before; the same row at an end
pub(super) fn next_letter(found: &[Found], at: usize, forward: bool) -> usize {
    let letter = |k: usize| found.get(k).and_then(|f| f.row.title_key_or_text.to_uppercase().chars().next());
    let first = |c: Option<char>| (0..found.len()).find(|&k| letter(k) == c).unwrap_or(at);
    if forward {
        (at + 1..found.len()).find(|&k| letter(k) != letter(at)).unwrap_or(at)
    } else {
        let start = first(letter(at));
        match start.checked_sub(1) {
            Some(before) => first(letter(before)),
            None => start,
        }
    }
}

impl Launcher {
    /// Every setting whose name or tip holds `text`, A to Z. A HUD row not in use is left out, as on its page
    pub(super) fn found(&self, text: &str) -> Vec<Found> {
        let names = self.group_names();
        let games = self.game_groups();
        let want = text.trim().to_lowercase();
        let mut found = Vec::new();
        for (group, page) in names.iter().enumerate() {
            let rows = match group.checked_sub(settings::GROUPS.len()) {
                Some(k) => games.get(k).map(|(_, rows)| rows.clone()).unwrap_or_default(),
                None => self.setting_rows(group),
            };
            for (at, row) in rows.into_iter().enumerate() {
                // A button is no setting
                if row.kind == Kind::Action {
                    continue;
                }
                if row.title_key_or_text.to_lowercase().contains(&want) || row.help.to_lowercase().contains(&want) {
                    found.push(Found { group, at, page: page.clone(), row });
                }
            }
        }
        found.sort_by_key(|f| f.row.title_key_or_text.to_uppercase());
        found
    }

    /// A value picked on a found row, written as its page writes it
    pub(super) fn set_found(&mut self, k: usize, v: Value) {
        let Some(find) = &self.opage.find else { return };
        let Some(f) = self.found(&find.text).into_iter().nth(k) else { return };
        if f.group == settings::MODS && !self.mods_box_takes(f.at, &v) {
            return;
        }
        self.apply_setting(&f.row, v);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::focus::{Action, Dir};
    use super::super::options_page::Zone;
    use super::*;
    use eframe::egui;
    use std::path::Path;

    fn open(dir: &Path, ctx: &egui::Context) -> Launcher {
        let mut l = Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")));
        l.open_options(settings::START);
        step(&mut l, ctx, vec![], vec![]);
        l
    }

    fn step(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>, pad: Vec<Action>) {
        let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
    }

    fn pads(l: &mut Launcher, ctx: &egui::Context, a: &[Action]) {
        for a in a {
            step(l, ctx, vec![], vec![*a]);
        }
    }

    fn typed(l: &mut Launcher, ctx: &egui::Context, text: &str) {
        step(l, ctx, vec![egui::Event::Text(text.into())], vec![]);
    }

    fn titles(l: &Launcher) -> Vec<String> {
        let text = l.opage.find.as_ref().expect("FIND is open").text.clone();
        l.found(&text).iter().map(|f| f.row.title_key_or_text.to_uppercase()).collect()
    }

    #[test]
    fn x_lists_every_setting_a_to_z_and_b_goes_back_to_where_the_player_was() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        pads(&mut l, &ctx, &[Action::Move(Dir::Right), Action::Move(Dir::Down), Action::X]);
        let all = titles(&l);
        let mut sorted = all.clone();
        sorted.sort();
        assert_eq!(all, sorted);
        assert!(all.iter().any(|t| t == "HUD WIDTH") && !all.iter().any(|t| t == "STRIP SIZE"), "only the HUD in use: {all:?}");
        assert!(all.len() > 90, "{}", all.len());
        pads(&mut l, &ctx, &[Action::Back]);
        assert!(l.opage.find.is_none());
        assert_eq!((l.opage.zone, l.opage.row), (Zone::Rows, 1));
    }

    #[test]
    fn typing_narrows_the_list_and_the_letter_jumps_go_on_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        pads(&mut l, &ctx, &[Action::Find]);
        let all = l.found("");
        pads(&mut l, &ctx, &[Action::RB]);
        let at = l.opage.row;
        assert_ne!(all[at].row.title_key_or_text.to_uppercase().chars().next(), all[0].row.title_key_or_text.to_uppercase().chars().next());
        pads(&mut l, &ctx, &[Action::LB]);
        assert_eq!(l.opage.row, 0);
        typed(&mut l, &ctx, "field of");
        assert_eq!(l.opage.find.as_ref().unwrap().text, "field of");
        assert!(titles(&l).contains(&"FIELD OF VIEW".to_string()) && titles(&l).len() < 6, "{:?}", titles(&l));
        typed(&mut l, &ctx, "zzz");
        assert!(titles(&l).is_empty());
    }

    #[test]
    fn a_found_row_changes_there_and_x_shows_it_on_its_page() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        pads(&mut l, &ctx, &[Action::Find]);
        typed(&mut l, &ctx, "field of view");
        let at = titles(&l).iter().position(|t| t == "FIELD OF VIEW").unwrap();
        l.opage.row = at;
        pads(&mut l, &ctx, &[Action::Confirm, Action::Move(Dir::Right), Action::Back]);
        assert!(l.opage.find.is_some(), "B lets go of the slider first");
        assert_eq!(crate::config::saved_value(&Ok(dir.path().join("scratch/rr.cfg")), "fov").as_deref(), Some("91"));
        pads(&mut l, &ctx, &[Action::X]);
        assert!(l.opage.find.is_none());
        assert_eq!(l.screen, crate::launcher::flow::Screen::Options(settings::VIEW));
        assert_eq!((l.opage.zone, l.setting_rows(settings::VIEW)[l.opage.row].key), (Zone::Rows, "fov"));
    }

    /// rr's table as far as these tests read it: without one the added settings are greyed
    fn table() -> crate::cvar::Table {
        use crate::cvar::{Table, TableEntry, TableKind, TableOrigin};
        let float = |name: &str, min, max, default, original: &str| TableEntry { name: name.into(), description: String::new(), archived: true, origin: TableOrigin::Enhancement { original: original.into(), enhanced: original.into() }, kind: TableKind::Float { min, max, min_open: false, default } };
        let routes = TableEntry { name: "plan_3d_routes".into(), description: String::new(), archived: true, origin: TableOrigin::Enhancement { original: "0".into(), enhanced: "1".into() }, kind: TableKind::Bool { default: false } };
        Table { entries: vec![routes, float("aim_assist", 0.0, 3.0, 2.0, "0"), float("cam3p_back", 30.0, 400.0, 125.0, "125")] }
    }

    #[test]
    fn a_number_typed_on_a_found_row_goes_to_that_setting() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        l.cvar_table = Some(table());
        pads(&mut l, &ctx, &[Action::Find]);
        typed(&mut l, &ctx, "shoulder distance");
        let value = |l: &Launcher, key: &str| l.setting_rows(settings::VIEW).into_iter().find(|r| r.key == key).unwrap().value();
        let (fov, back) = (value(&l, "fov"), value(&l, "cam3p_back"));
        let at = titles(&l).iter().position(|t| t == "SHOULDER DISTANCE").unwrap();
        // The ring on it brings it into view
        l.opage.row = at;
        step(&mut l, &ctx, vec![], vec![]);
        step(&mut l, &ctx, vec![], vec![]);
        let track = l.opage.tracks[at].expect("a slider's row");
        let on = egui::pos2(track.right() + 30.0, track.center().y);
        let button = |pressed| egui::Event::PointerButton { pos: on, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        for events in [vec![egui::Event::PointerMoved(on)], vec![button(true)], vec![button(false)], vec![]] {
            step(&mut l, &ctx, events, vec![]);
        }
        step(&mut l, &ctx, std::iter::repeat_n(key(egui::Key::Backspace), 12).collect(), vec![]);
        step(&mut l, &ctx, vec![egui::Event::Text("2 m".into())], vec![]);
        step(&mut l, &ctx, vec![key(egui::Key::Enter)], vec![]);
        step(&mut l, &ctx, vec![], vec![]);
        assert_eq!(l.opage.find.as_ref().unwrap().text, "shoulder distance", "the number's keys are not the search's");
        assert_eq!(value(&l, "fov"), fov);
        assert_ne!(value(&l, "cam3p_back"), back);
    }

    #[test]
    fn keys_of_the_frame_that_opens_find_do_not_reach_a_row() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = open(dir.path(), &ctx);
        l.cvar_table = Some(table());
        let first = l.found("")[0].row.clone();
        l.apply_setting(&first, first.stepped(true).expect("the first of the list is a switch"));
        assert!(l.found("")[0].row.changed(), "the first of the list is not as Stock has it: {}", first.title_key_or_text);
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        step(&mut l, &ctx, vec![key(egui::Key::Slash), egui::Event::Text("/".into()), key(egui::Key::T), egui::Event::Text("t".into())], vec![]);
        assert!(l.opage.find.is_some());
        assert!(l.found("")[0].row.changed(), "the t set {} back", first.key);
    }
}
