//! The PLAN tab: the page made for the picked mission and plan, its level read on a thread of its
//! own, the frame's input gathered for it, and what it asks of the launcher done.

use std::path::{Path, PathBuf};

use eframe::egui;

use super::super::plan_input::{Frame, Out};
use super::super::plan_page::{Cmd, Level, Loading, Man, PlanPage, Side, Words};
use super::super::plan_worker::State;
use super::super::{draw, input, ops_gear, plan_draw, plan_layout, prompts};
use super::Launcher;
use crate::datapath::DataPath;
use crate::equipment::{ChargeKind, ItemKind};
use crate::plan::orders::PlanDoc;
use crate::shell::kit_page::Catalogue;
use crate::shell::roster_page::{operative_of, TEAMS};

/// The page as kept from frame to frame
#[derive(Default)]
pub struct PlanTab {
    pub page: Option<Box<PlanPage>>,
    pub art: plan_draw::Art,
    /// The roster's revision the men were read at
    pub(super) men_of: Option<u64>,
    /// The state a headless picture asked for (`plan-point`, `plan-team`, `plan-recon`, `plan-floor`, `plan-3d`, `plan-3d-move`, `plan-look`, `plan-walk@<seconds>`, `plan-walk-3d@<seconds>`)
    proof: Option<String>,
}

impl PlanTab {
    /// Whether the page shows all it will: its level read and its ways found, or either given up
    pub(super) fn ready(&self) -> bool {
        self.page.as_ref().is_some_and(|p| !matches!(p.level, Level::Loading(_)) && p.worker.as_ref().is_none_or(|w| w.state() != State::Loading) && (p.side != Side::Checks || p.checked()) && !p.solid.loading() && (!p.solid.want || p.solid.t >= 1.0))
    }
}

/// The frames a second a headless walk is stepped at
const FRAMES: f32 = 30.0;

/// Put the page in a headless picture's state
fn proof(p: &mut PlanPage, name: &str) {
    if name == "plan-unread" {
        p.message = Some(super::unread_words(Some("m01_medium-returned.pln")));
    }
    if name == "plan-team" {
        p.side = Side::Team;
    }
    if name == "plan-checks" {
        p.side = Side::Checks;
    }
    if name == "plan-plan" {
        p.side = Side::Plan;
    }
    if name == "plan-3d" {
        // The approved picture's: the fourth point of the first team, in the 3D view
        p.choose(3);
        p.set_solid(true);
    }
    if name == "plan-3d-move" {
        // The fourth point taken up and carried off its place
        p.choose(3);
        p.set_solid(true);
        p.carry = Some(crate::launcher::plan_page::Carry { k: 3, aim: false, kind: None });
        p.cursor = [p.cursor[0] + 120.0, p.cursor[1] - 60.0];
    }
    if name == "plan-look" {
        // The approved picture's: from the seventh point, Cover being aimed
        p.choose(6);
        p.look_from();
    }
    if let Some((view, seconds)) = name.split_once('@') {
        // The route played from the fourth point for so long, and stopped there
        p.choose(3);
        match view {
            "plan-walk" => p.look_from(),
            _ => p.set_solid(true),
        }
        p.command(Cmd::Play);
        let step = 1.0 / FRAMES;
        for _ in 0..(seconds.parse().unwrap_or(0.0) * FRAMES) as usize {
            p.play_step(step);
        }
        p.playing = None;
    }
    if name == "plan-recon" {
        p.side = Side::Recon;
        p.command(Cmd::Sign(0, 0));
    }
    if name == "plan-point" {
        // A point with a go code, if the plan has one, else the second
        let k = p.ed.placed(p.ed.team).iter().position(|q| q.plain().code >= 0).unwrap_or(1);
        p.choose(k);
    }
}

/// What a kit file counts for on the board: 0 flashbang, 1 frag, 2 breaching charge, 3 sniper rifle
fn carried_as(dp: &DataPath, file: &str) -> Option<usize> {
    let lower = file.to_ascii_lowercase();
    match lower.as_str() {
        "ex_flash.eq" => return Some(0),
        "ex_frag.eq" => return Some(1),
        _ => {}
    }
    let path = super::super::plan_checks::kit_file(dp, &lower)?;
    if lower.ends_with(".wpn") {
        return crate::weapon::read(&path).ok().filter(|w| w.class.eq_ignore_ascii_case("sniper")).map(|_| 3);
    }
    let text = String::from_utf8_lossy(&crate::gamedata::read(&path).ok()?).into_owned();
    crate::equipment::parse_item(&text).filter(|d| d.kind == ItemKind::Charge(ChargeKind::Breaching)).map(|_| 2)
}

impl Launcher {
    /// The men as the board and the TEAM page show them, in their places
    fn plan_men(&self) -> Vec<Man> {
        let Some(og) = &self.opsgear else { return Vec::new() };
        let text = |list: &[crate::shell::kit_page::Item], file: &str| Catalogue::find(list, file).map(|i| og.tables.text(&i.token));
        let mut members = og.plan_members();
        members.sort_by_key(|m| (m.team, m.slot));
        members.iter().filter(|m| (0..TEAMS as i32).contains(&m.team)).map(|m| {
            let op = operative_of(&og.ops, m).and_then(|k| og.ops.get(k));
            let mut man = Man { team: m.team as usize, ..Man::default() };
            man.surname = m.name.split(',').next().unwrap_or(&m.name).trim().to_string();
            man.specialty = op.map(|o| o.specialty.clone()).unwrap_or_default();
            man.headshot = op.map(|o| o.headshot.clone()).unwrap_or_default();
            for (n, file) in m.weapons.iter().enumerate() {
                if let Some(name) = text(&og.cat.primary, file).or_else(|| text(&og.cat.secondary, file)).filter(|_| !file.eq_ignore_ascii_case("none.wpn")) {
                    man.guns.push((name, m.magazines.get(n).copied().unwrap_or(0)));
                    let entry = Catalogue::find(&og.cat.primary, file);
                    if let Some(e) = entry {
                        man.picture = e.picture.clone();
                    }
                }
                if carried_as(&self.dp, file) == Some(3) {
                    man.carried[3] += 1;
                }
            }
            for (file, count) in &m.equipment {
                if let Some(name) = text(&og.cat.uniforms, file) {
                    man.uniform = name;
                    continue;
                }
                if let Some(name) = text(&og.cat.special, file).filter(|_| !file.eq_ignore_ascii_case("none.eq")) {
                    man.items.push((name, *count));
                }
                if let Some(i) = carried_as(&self.dp, file) {
                    man.carried[i] += count;
                }
            }
            man
        }).collect()
    }

    /// The plan the page edits: the one PLAY would start from
    pub(super) fn plan_of(&self, mission: &str) -> Option<(Option<PathBuf>, PlanDoc, Option<String>)> {
        let entry = self.plan_flow.list.get(self.plan_flow.pick).filter(|_| self.plan_flow.holds(&self.plan_key(mission)));
        if let Some(path) = entry.and_then(|e| e.path.clone()) {
            match super::plan_play::load_row(entry?, &path) {
                Ok(l) => {
                    let problem = l.problem.map(|why| {
                        use crate::plan::orders_file::Error;
                        match why {
                            Error::Damaged(what) => format!("The plan's orders file is damaged ({what}). Its extra orders are not shown."),
                            Error::Newer => "The plan's orders file is from a newer version. Its extra orders are not shown.".to_string(),
                            Error::TooLarge => "The plan's orders file is too large to read. Its extra orders are not shown.".to_string(),
                        }
                    });
                    return Some((Some(path), l.doc, problem));
                }
                Err(e) => eprintln!("rrlaunch: {}: {e:#}", path.display()),
            }
        }
        let plan = entry.and_then(|e| e.plan.clone().ok()).or_else(|| super::super::launch_plan::base_for(mission, self.difficulty))?;
        Some((None, PlanDoc::from_plan(plan), None))
    }

    /// As rr reads its settings at the start: the handling chosen, or the elite team, which is always modern
    pub(super) fn modern_handling_saved(&self) -> bool {
        let game = |name: &str| crate::config::saved_value(&self.config, name);
        game("handling").is_some_and(|v| v == "modern") || game("rainbow_ai").is_some_and(|v| v == "elite")
    }

    /// A page on `doc`, its level read on a thread of its own
    pub(super) fn new_plan_page(&self, key: String, mission: &str, doc: PlanDoc) -> PlanPage {
        let (dp, name, difficulty) = (self.dp.clone(), mission.to_string(), self.difficulty);
        let (dir, map) = (doc.base.dir.clone(), doc.base.map.clone());
        let level = Level::Loading(Loading::start(move || crate::shell::plan_map_ui::read_plan_parts(&dp, &name, difficulty, &dir, &map)));
        let mut page = PlanPage::new(key, doc, level, Words::from(&self.strings));
        page.of = (mission.to_string(), difficulty);
        page.facts.frag_reach = super::super::plan_checks::frag_reach(&crate::ecm::Ecm::load_layers(), self.modern_handling_saved());
        page
    }

    /// The frame's mouse, keys and pad for the page
    fn plan_frame(&self, ctx: &egui::Context, origin: egui::Vec2, acts: Vec<super::super::focus::Action>) -> Frame {
        // A question over the whole page has the sticks and triggers too
        let pad = self.pad.state().filter(|_| !self.asked_this_frame);
        ctx.input(|i| Frame {
            dt: i.stable_dt.min(0.1),
            acts,
            pad,
            events: i.events.clone(),
            down: i.keys_down.iter().copied().collect(),
            modifiers: i.modifiers,
            pointer: i.pointer.latest_pos().map(|p| [p.x - origin.x, p.y - origin.y]),
            pressed: i.pointer.primary_pressed(),
            released: i.pointer.primary_released(),
            right_pressed: i.pointer.secondary_pressed(),
            middle: i.pointer.middle_down(),
            wheel: i.events.iter().map(|e| match e {
                egui::Event::MouseWheel { delta, .. } => delta.y,
                _ => 0.0,
            }).sum(),
        })
    }

    pub(super) fn plan_tab_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, mut pad: Vec<super::super::focus::Action>) {
        use super::super::focus::Action;
        if let Some(name) = self.state_proof.take_if(|s| s.starts_with("plan-")) {
            if name == "plan-unsaved" {
                (self.prompt, self.prompt_at) = (Some(super::Ask::DraftUnsaved), self.frames);
            }
            self.plan_tab.proof = Some(name);
        }
        let header = self.flow_prep();
        if !header.plan_tab {
            // While the game's tables are still being read no mission is known yet: the tab waits for them
            if self.tables_job.is_some() {
                return;
            }
            return self.go(super::super::flow::Screen::Flow(ops_gear::Page::Gear));
        }
        let Some(mission) = self.picked.clone() else { return };
        self.ensure_plan_page(&mission);
        // The header's own buttons: the tabs, PLAY, WATCH
        let mut keys = pad.clone();
        keys.extend(ctx.input(|i| input::key_actions(&i.events)));
        // A dialog open: nothing behind it answers, the header included, and a name being typed is only letters
        let modal = self.plan_tab.page.as_ref().is_some_and(|p| p.modal());
        if modal {
            keys.clear();
        }
        let tab = ops_gear::tab_for(ops_gear::Page::Plan, &keys);
        let play = keys.contains(&Action::Start);
        pad.retain(|a| !matches!(a, Action::LB | Action::RB | Action::Watch | Action::Start));

        let revision = self.roster_revision();
        if self.plan_tab.men_of != Some(revision) {
            let men = self.plan_men();
            if let Some(p) = &mut self.plan_tab.page {
                p.men = men;
                if let Some(og) = &self.opsgear {
                    // The men are counted with or without kit files to read their items from
                    p.facts.carried = super::super::plan_checks::carried_from(&self.dp, &og.plan_members());
                }
                self.plan_tab.men_of = Some(revision);
            }
        }
        let addons = crate::portable::addons_of(&self.rr);
        let set = self.prompt_set();
        let mut glyphs = self.glyphs.take().unwrap_or_else(|| prompts::Glyphs::new(&addons));
        let face = self.face.take().unwrap_or_else(|| crate::launcher::bitmap_text::Typeface::new(self.dp.clone()));
        let rect = root.max_rect();
        let frame = self.plan_frame(ctx, rect.min.to_vec2(), pad);
        let all_routes = self.options.all_routes;
        let mut asked = Out::Stay;
        let mut head = ops_gear::Out::Stay;
        let mut tab_state = std::mem::take(&mut self.plan_tab);
        let og = self.opsgear.as_mut().expect("made by flow_prep");
        egui::CentralPanel::default().frame(egui::Frame::new().fill(super::super::tokens::BG)).show_inside(root, |ui| {
            let rect = ui.max_rect();
            let size = [rect.width(), rect.height()];
            let cx = draw::Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: super::super::ops_layout::unit(size), origin: rect.min.to_vec2() };
            let ink = draw::Ink { cx: &cx, face: &face };
            if let Some(p) = &mut tab_state.page {
                p.team_size = og.team_size;
                p.solid.all_routes = all_routes;
                p.poll();
                let l = plan_layout::layout(size[0], size[1], 4, p.ed.team, p.team_size);
                p.view_over(&l);
                if p.view.is_some() {
                    if let Some(name) = tab_state.proof.take() {
                        proof(p, &name);
                    }
                }
                asked = p.input(&l, &frame);
                // With no animation time (reduced motion) the view switches at once
                p.solid_step(frame.dt, ctx.global_style().animation_time <= 0.0);
                let l = plan_layout::layout(size[0], size[1], 4, p.ed.team, p.team_size);
                plan_draw::page(ui, &ink, &mut glyphs, set, p, og, &mut tab_state.art, &l);
            }
            head = og.draw_header(ui, &ink, &mut glyphs, set, ops_gear::Page::Plan);
            if modal {
                head = ops_gear::Out::Stay;
            }
        });
        self.plan_tab = tab_state;
        (self.glyphs, self.face) = (Some(glyphs), Some(face));
        // The level and the ways come from threads of their own, and the sticks are held
        ctx.request_repaint_after(std::time::Duration::from_millis(33));

        if head == ops_gear::Out::Stay {
            // V is flat or 3D on this tab, not Watch
            head = match (tab, play) {
                (Some(to), _) => ops_gear::Out::Tab(to),
                (_, true) => ops_gear::Out::Play,
                _ => ops_gear::Out::Stay,
            };
        }
        // The view menu's "All teams' routes" is the launcher's setting
        if let Some(p) = self.plan_tab.page.as_mut().filter(|p| p.solid.routes_changed) {
            p.solid.routes_changed = false;
            self.options.all_routes = p.solid.all_routes;
            self.save_options();
        }
        match asked {
            Out::Stay => {}
            Out::Back => return self.go(super::super::flow::Screen::Flow(ops_gear::Page::Gear)),
            Out::Man(i) => {
                let team = self.plan_tab.page.as_ref().map_or(0, |p| p.ed.team);
                if let Some(og) = &mut self.opsgear {
                    og.show_man(team, i);
                }
                return self.go(super::super::flow::Screen::Flow(ops_gear::Page::Gear));
            }
            Out::GamePlanning => return self.open_game_planning(ctx, &mission),
            Out::Do(cmd) => self.plan_do(cmd),
        }
        self.header_out(ctx, head);
    }
}
