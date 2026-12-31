//! What joins the PLAN tab to the rest of the launcher: the draft of each mission and difficulty,
//! its row in the plan list, the plan PLAY starts, and the road to the game's planning and back.

use std::collections::HashMap;
use std::path::Path;

use eframe::egui;

use super::super::launch_plan::{self, Current, Draft, SaveError};
use super::super::plan_pick;
use super::super::keep_file;
use super::super::plan_page::{Cmd, Dialog, PlanPage, Saved, Side, TEAM_NAMES};
use super::super::plan_pick::{Kind, PlanEntry};
use super::super::plan_view::View;
use super::{Ask, Launcher, Mode, Planned};
use crate::mission::Difficulty;
use crate::plan::orders::{PlanDoc, PointId};
use crate::plan::orders_file;

/// The plan list's name for the draft
pub const YOUR_PLAN: &str = "Your plan";

/// Where the player was on a mission's page
pub struct Seen {
    team: usize,
    point: Option<PointId>,
    floor: usize,
    view: Option<View>,
    side: Side,
}

/// What is kept of the PLAN tab between pages, missions and difficulties
#[derive(Default)]
pub struct Kept {
    /// By the plan list's key: none is dropped before the launcher ends, so a write that failed is tried again
    pub drafts: HashMap<String, Draft>,
    seen: HashMap<String, Seen>,
    /// The frame's time, in seconds
    now: f64,
}

/// The draft as a row of the plan list
pub fn draft_entry(doc: &PlanDoc, file: &std::path::Path) -> PlanEntry {
    PlanEntry { kind: Kind::Draft, name: YOUR_PLAN.to_string(), path: Some(file.to_path_buf()), modified: None, plan: Ok(doc.plain_plan()) }
}

/// The draft on disk as a row, when there is one that reads
pub fn draft_row(data: &std::path::Path, mission: &str, difficulty: Difficulty) -> Option<PlanEntry> {
    let file = launch_plan::draft_path(data, mission, difficulty);
    let doc = orders_file::load(&file).ok()?.doc;
    Some(draft_entry(&doc, &file))
}

impl Launcher {
    /// Every frame: an edit on the page goes into its draft, and drafts waiting are written
    pub(super) fn plan_keep(&mut self, ctx: &egui::Context) {
        self.plan_kept.now = ctx.input(|i| i.time);
        self.plan_sync();
        for draft in self.plan_kept.drafts.values_mut() {
            if let Err(why) = draft.tick(self.plan_kept.now) {
                eprintln!("the draft was not written: {why}");
                if let Some(p) = &mut self.plan_tab.page {
                    p.message = Some(launch_plan::CANNOT_SAVE.to_string());
                }
            }
        }
    }

    /// An edit on the page is the draft's, and the draft is the plan chosen
    pub(super) fn plan_sync(&mut self) {
        let Some(data) = self.data_dir() else { return };
        let Some(p) = self.plan_tab.page.as_mut().filter(|p| p.ed.doc != p.kept || (!p.ed.replaces && p.current() != p.kept_file.as_ref())) else { return };
        let (mission, difficulty) = p.of.clone();
        let was = p.kept.clone();
        let Some(draft) = draft_for(&mut self.plan_kept.drafts, &data, &mission, difficulty, || Some(was)) else { return };
        draft.current = p.current().cloned();
        draft.set(p.ed.doc.clone(), self.plan_kept.now);
        p.kept_file = draft.current.clone();
        p.kept = p.ed.doc.clone();
        p.ed.replaces = false;
        // The list on screen may be another difficulty's
        if self.plan_flow.holds(&plan_key(&mission, difficulty)) {
            self.plan_flow.choose_draft(draft_entry(&draft.doc, draft.file()));
        }
        p.key = page_key(&plan_key(&mission, difficulty), Some(draft.file()));
    }

    /// Write every draft not on disk: before a tab change, a start and a quit. Whether all are written
    pub(super) fn plan_flush(&mut self) -> bool {
        self.plan_sync();
        let mut written = true;
        for draft in self.plan_kept.drafts.values_mut() {
            if let Err(why) = draft.flush() {
                eprintln!("the draft was not written: {why}");
                written = false;
            }
        }
        written
    }

    /// Quitting without saving: what is not on disk is let go
    pub(super) fn plan_discard(&mut self) {
        self.plan_sync();
        self.plan_kept.drafts.values_mut().for_each(Draft::discard);
    }

    /// The plan with its orders that the chosen row starts: the draft's, or a saved plan's that has an orders file.
    /// None: the row says all in its plan
    pub(super) fn chosen_doc(&mut self, mission: &str) -> Result<Option<PlanDoc>, String> {
        let Some(entry) = self.plan_flow.list.get(self.plan_flow.pick) else { return Ok(None) };
        match (entry.kind, entry.path.clone()) {
            (Kind::Draft, _) => {
                let (Some(data), difficulty) = (self.data_dir(), self.difficulty) else { return Ok(None) };
                let Some(draft) = draft_for(&mut self.plan_kept.drafts, &data, mission, difficulty, || None) else { return Err("Your plan could not be read".to_string()) };
                draft.before_play()?;
                Ok(Some(draft.doc.clone()))
            }
            (Kind::Default, _) => Ok(None),
            (_, Some(path)) if orders_file::has_orders(&path) => load_row(entry, &path).map(|l| Some(l.doc)).map_err(|e| format!("{e:#}")),
            _ => Ok(None),
        }
    }

    /// The page of this mission, difficulty and chosen plan, made when they change. No edit is lost with the page
    /// it replaces: each is in its draft already
    pub(super) fn ensure_plan_page(&mut self, mission: &str) {
        let at = self.plan_key(mission);
        let held = self.plan_flow.holds(&at);
        let entry = self.plan_flow.list.get(self.plan_flow.pick).filter(|_| held);
        let (kind, path) = (entry.map(|e| e.kind), entry.and_then(|e| e.path.clone()));
        let key = page_key(&at, path.as_deref());
        if held && self.plan_tab.page.as_ref().is_some_and(|p| p.key == key) {
            if kind != Some(Kind::Draft) {
                self.plan_reread(mission);
            }
            return;
        }
        self.plan_flush();
        if let Some(p) = self.plan_tab.page.take() {
            let seen = Seen { team: p.ed.team, point: p.ed.point, floor: p.ed.floor, view: p.view, side: p.side };
            self.plan_kept.seen.insert(plan_key(&p.of.0, p.of.1), seen);
        }
        self.plan_tab.men_of = None;
        // The list of the mission's plans is still being read
        if !held {
            return;
        }
        let data = self.data_dir();
        let difficulty = self.difficulty;
        let draft = if kind == Some(Kind::Draft) {
            data.as_ref().and_then(|d| draft_for(&mut self.plan_kept.drafts, d, mission, difficulty, || None)).map(|d| (d.doc.clone(), d.problem.clone(), d.current.clone()))
        } else {
            None
        };
        let replaces = kind != Some(Kind::Draft) && (self.plan_kept.drafts.contains_key(&at) || data.as_ref().is_some_and(|d| launch_plan::draft_path(d, mission, difficulty).is_file()));
        let own = data.as_ref().zip(path.as_ref()).filter(|_| kind == Some(Kind::Saved)).and_then(|(d, p)| launch_plan::saved_name(d, p));
        let from_row = || self.plan_of(mission).map(|(_, doc, problem)| {
            let file = own.map(|name| Current { name, mark: launch_plan::mark(&doc) });
            (doc, problem, file)
        });
        let Some((doc, problem, file)) = draft.or_else(from_row) else { return };
        let mut page = self.new_plan_page(key, mission, doc);
        page.others = self.other_plans(mission);
        page.problem = problem;
        page.start_on(file);
        page.ed.replaces = replaces;
        page.read_at = self.plan_flow.generation;
        if let Some(seen) = self.plan_kept.seen.get(&at) {
            page.ed.choose_team(seen.team);
            if page.ed.placed(seen.team).iter().any(|q| Some(q.id) == seen.point) {
                page.ed.point = seen.point;
            }
            page.ed.floor = seen.floor;
            page.keep_floor = Some(seen.floor);
            (page.view, page.side) = (seen.view, seen.side);
        }
        self.plan_tab.page = Some(Box::new(page));
    }

    /// The chosen plan's file read again once the folders were, while the page has no edits of its own
    fn plan_reread(&mut self, mission: &str) {
        let generation = self.plan_flow.generation;
        if !self.plan_flow.current(&self.plan_key(mission)) || self.plan_tab.page.as_ref().is_none_or(|p| p.read_at == generation || !p.ed.untouched()) {
            return;
        }
        let Some((_, doc, problem)) = self.plan_of(mission) else { return };
        let Some(p) = self.plan_tab.page.as_mut() else { return };
        p.read_at = generation;
        p.problem = problem;
        if doc != p.ed.doc {
            (p.carry, p.stroke, p.menu) = (None, None, None);
            p.kept = doc.clone();
            let file = p.current().map(|c| Current { mark: launch_plan::mark(&doc), ..c.clone() });
            p.ed.reload(doc);
            p.start_on(file);
        }
    }

    /// Opens the game's planning on what the page shows. What it leaves comes back into the draft (`planned_back`)
    pub(super) fn open_game_planning(&mut self, ctx: &egui::Context, mission: &str) {
        if self.running.is_some() {
            return;
        }
        self.plan_flush();
        let Some(doc) = self.plan_tab.page.as_ref().map(|p| p.ed.doc.clone()) else { return };
        if let Err(why) = self.chosen_doc(mission) {
            return self.not_started(why);
        }
        let free = self.free_zones(mission);
        // Nobody on the roster: the plan goes as it stands
        let squad = match self.opsgear.as_ref().filter(|og| !og.plan_members().is_empty()) {
            Some(og) => self.plan_flow.planning_doc(&doc, og, free.as_deref()),
            None => Ok(doc),
        };
        let squad = match squad {
            Ok(squad) => squad,
            Err(why) => return self.not_started(why),
        };
        let Some(data) = self.data_dir() else { return self.not_started("No folder to keep the squad's plan in".to_string()) };
        let planned = Planned { plan: squad.plain_plan(), data, doc: Some(squad), edit: Some(self.difficulty) };
        self.plan_squad(ctx, mission, planned);
    }

    /// What the game's planning left, at the difficulty it was handed `handed` at: on the page as one undo step,
    /// else straight into the draft. A draft it was not handed is kept beside, never written over
    pub(super) fn plan_came_back(&mut self, mission: &str, difficulty: Difficulty, handed: Option<&PlanDoc>, left: PlanDoc) {
        self.plan_flush();
        if let Some(p) = self.plan_tab.page.as_mut().filter(|p| p.of.0 == mission && p.of.1 == difficulty) {
            p.take_plan(left);
        } else if let Some(data) = self.data_dir() {
            let was = left.clone();
            if let Some(draft) = draft_for(&mut self.plan_kept.drafts, &data, mission, difficulty, || Some(was)) {
                let other = handed.is_none_or(|h| h.routes != draft.doc.routes) && draft.doc.routes != left.routes;
                if other && draft.file().is_file() {
                    let orders = orders_file::path_of(draft.file());
                    for f in [draft.file(), &orders].into_iter().filter(|f| f.is_file()) {
                        if let Err(e) = keep_file::set_aside(f) {
                            // Not moved, not written over: the draft stays as it is
                            eprintln!("{}: {e}", f.display());
                            return;
                        }
                    }
                    draft.current = None;
                }
                draft.set(left, self.plan_kept.now);
                // The list on screen may be another difficulty's
                if self.plan_flow.holds(&plan_key(mission, difficulty)) {
                    self.plan_flow.choose_draft(draft_entry(&draft.doc, draft.file()));
                }
            }
        }
        self.plan_flush();
    }

    /// The team names, for the words about orders skipped
    pub(super) fn skipped(&self, planned: Option<&Planned>) -> String {
        planned.and_then(|p| p.doc.as_ref()).map_or_else(String::new, |d| launch_plan::skipped_words(d, TEAM_NAMES).join("\n"))
    }

    /// A row of the PLAN side page
    pub(super) fn plan_do(&mut self, cmd: Cmd) {
        let Some(data) = self.data_dir() else { return };
        let free = self.picked.clone().and_then(|m| self.free_zones(&m));
        let kind = self.mode_word(self.mode);
        let Some(p) = self.plan_tab.page.as_mut() else { return };
        match cmd {
            Cmd::SaveAs => {
                let title = self.picked.as_deref().and_then(|id| super::all(&self.catalog).find(|m| m.id == id)).map(|m| super::super::names::level_name(&m.id, &m.title, &self.strings, None).map).unwrap_or_default();
                let name = p.current().map_or_else(|| launch_plan::ready_name(&data, &title, &kind), |c| launch_plan::next_name(&data, &c.name));
                p.ask_on_side(Dialog::save_as(name), 1);
            }
            Cmd::Update | Cmd::Save | Cmd::ReplaceSaved => {
                let own = p.current().map(|c| c.name.clone());
                let name = match (&p.dialog, &own) {
                    (_, Some(own)) if cmd == Cmd::Update => own.clone(),
                    (Some(Dialog::SaveAs { name, .. } | Dialog::Replace { name }), _) if cmd != Cmd::Update => name.trim().to_string(),
                    _ => return,
                };
                // The squad the board shows goes with it, as PLAY has it; one PLAY would refuse goes as it stands
                let mut doc = p.ed.doc.clone();
                if let Some(og) = &self.opsgear {
                    doc = self.plan_flow.squad_doc(&doc, Some(og), free.as_deref()).unwrap_or_else(|_| {
                        doc.base.members = og.plan_members();
                        doc
                    });
                }
                match launch_plan::save_as(&doc, &data, &name, cmd == Cmd::ReplaceSaved || own.as_ref() == Some(&name)) {
                    Ok(_) => {
                        (p.dialog, p.focus) = (None, None);
                        p.message = Some(if cmd == Cmd::Update { format!("Saved {name}.") } else { format!("Saved as {name}.") });
                        p.saved_as(Current { name, mark: launch_plan::mark(&p.ed.doc) });
                        self.plan_flow.mark_stale();
                        self.plan_failed = None;
                    }
                    Err(SaveError::Exists) => p.ask_on_side(Dialog::Replace { name }, 0),
                    Err(SaveError::BadName) => p.message = Some("That name cannot be used.".to_string()),
                    Err(SaveError::Write(why)) => {
                        eprintln!("the plan was not saved: {why}");
                        p.message = Some("Your plan could not be saved. Free some disk space and try again.".to_string());
                    }
                }
            }
            Cmd::OpenList => {
                let saved = self.plan_flow.list.iter().filter(|e| e.kind == Kind::Saved);
                let rows: Vec<Saved> = saved.filter_map(|e| Some(Saved { name: e.name.clone(), when: e.modified.map(plan_pick::date_text).unwrap_or_default(), path: e.path.clone()? })).collect();
                if rows.is_empty() {
                    p.message = Some("No saved plans for this mission.".to_string());
                } else {
                    p.ask_on_side(Dialog::Open { rows }, 0);
                }
            }
            Cmd::OpenRow(i) => {
                let Some(Dialog::Open { rows }) = &p.dialog else { return };
                let Some((path, name)) = rows.get(i).map(|r| (r.path.clone(), r.name.clone())) else { return };
                let from = match orders_file::load(&path) {
                    Ok(from) => from,
                    Err(why) => {
                        (p.dialog, p.focus) = (None, None);
                        p.message = Some(format!("That plan could not be read. {why:#}"));
                        return;
                    }
                };
                // Its men and their gear come with it; a squad the player built is replaced only when the row is chosen again
                let men = &from.doc.base.members;
                let og = self.opsgear.as_mut().filter(|og| !men.is_empty() && !same_men(men, &og.plan_members()));
                if og.as_ref().is_some_and(|og| og.members() > 0 && !og.from_pick()) {
                    let ask = format!("Opening {name} replaces your squad with its men and gear. Choose it again to open it.");
                    if p.message.as_ref() != Some(&ask) {
                        p.message = Some(ask);
                        return;
                    }
                }
                (p.dialog, p.focus) = (None, None);
                let doc = launch_plan::take_routes(&p.ed.doc, &from.doc);
                let file = launch_plan::saved_name(&data, &path).map(|name| Current { name, mark: launch_plan::mark(&doc) });
                p.open_plan(doc, file);
                // A plan the player opened is one he chose
                self.plan_ask.chosen = Some(p.of.0.clone());
                if let Some(og) = og {
                    og.note = None;
                    og.load_roster(men.clone());
                    self.plan_ask.mark = og.revision;
                    // Men past the team size are named
                    let left = og.note.take().map(|n| format!(" {n}")).unwrap_or_default();
                    p.message = Some(format!("Opened {name} with its men and gear.{left}"));
                }
            }
            Cmd::DeleteSaved(i) => {
                let Some(Dialog::Open { rows }) = &p.dialog else { return };
                let Some((path, name)) = rows.get(i).map(|r| (r.path.clone(), r.name.clone())) else { return };
                if !launch_plan::can_delete(&data, &path) {
                    p.message = Some("Only your own saved plans can be deleted.".to_string());
                    return;
                }
                self.ask_lit_yes = false;
                self.prompt = Some(Ask::DeletePlan { path, name });
                self.prompt_at = self.frames;
            }
            Cmd::UseHere(i) => {
                let Some(&(other, _)) = p.others.get(i) else { return };
                let at = plan_key(&p.of.0, other);
                let file = launch_plan::draft_path(&data, &p.of.0, other);
                match self.plan_kept.drafts.get(&at).map(|d| d.doc.clone()) {
                    Some(from) => p.take_plan(launch_plan::take_routes(&p.ed.doc, &from)),
                    None => take_from(p, &file),
                }
            }
            _ => {}
        }
    }

    /// Deletes the saved plan `name` and takes its row out of the open list. The draft worked on stays
    pub(super) fn delete_plan(&mut self, path: &Path, name: &str) {
        let Some(data) = self.data_dir() else { return };
        let done = launch_plan::delete_saved(&data, path);
        self.plan_flow.mark_stale();
        let Some(p) = self.plan_tab.page.as_mut() else { return };
        if let Err(why) = done {
            eprintln!("the plan was not deleted: {why}");
            p.message = Some(format!("{name} could not be deleted."));
            return;
        }
        p.forget_file(name);
        if let Some(Dialog::Open { rows }) = &mut p.dialog {
            rows.retain(|r| r.path != path);
            if rows.is_empty() {
                (p.dialog, p.focus) = (None, None);
            }
        }
        p.message = Some(format!("Deleted {name}."));
    }

    /// What the PLAN side page offers from the other difficulties
    fn other_plans(&self, mission: &str) -> Vec<(Difficulty, String)> {
        let Some(data) = self.data_dir() else { return Vec::new() };
        launch_plan::other_drafts(&data, mission, self.difficulty).into_iter().map(|d| (d, self.difficulty_name(d))).collect()
    }

    /// Whether the PLAN tab stands for the picked mission
    pub(super) fn plannable(&self) -> bool {
        let picked = self.picked.as_deref().and_then(|p| self.mission(p));
        self.campaign_session.is_none() && !self.later() && picked.is_some_and(|m| Mode::CUSTOM.contains(&m.mode))
    }
}

/// A listed row's plan with its orders, as the list holds it: one made for another kind of mission
/// is the adopted one
pub(super) fn load_row(entry: &PlanEntry, path: &std::path::Path) -> anyhow::Result<orders_file::Loaded> {
    let mut loaded = orders_file::load(path)?;
    if let (Kind::Map, Ok(plan)) = (entry.kind, &entry.plan) {
        loaded.doc.base = plan.clone();
    }
    Ok(loaded)
}

/// Whether two squads are the same men in the same teams with the same gear
fn same_men(a: &[crate::plan::Member], b: &[crate::plan::Member]) -> bool {
    let of = |m: &crate::plan::Member| (m.name.clone(), m.team, m.weapons.clone(), m.magazines.clone(), m.ammo.clone(), m.equipment.clone(), m.models.clone());
    a.len() == b.len() && a.iter().all(|m| b.iter().any(|n| of(m) == of(n)))
}

/// The routes and orders of the plan at `file` in the page's plan, as one undo step
fn take_from(p: &mut PlanPage, file: &std::path::Path) {
    match orders_file::load(file) {
        Ok(from) => p.take_plan(launch_plan::take_routes(&p.ed.doc, &from.doc)),
        Err(why) => p.message = Some(format!("That plan could not be read. {why:#}")),
    }
}

pub(super) fn draft_for<'a>(drafts: &'a mut HashMap<String, Draft>, data: &std::path::Path, mission: &str, difficulty: Difficulty, from: impl FnOnce() -> Option<PlanDoc>) -> Option<&'a mut Draft> {
    use std::collections::hash_map::Entry;
    match drafts.entry(plan_key(mission, difficulty)) {
        Entry::Occupied(e) => Some(e.into_mut()),
        Entry::Vacant(e) => Draft::open(data, mission, difficulty, from).map(|d| e.insert(d)),
    }
}

pub fn plan_key(mission: &str, difficulty: Difficulty) -> String {
    format!("{mission}/{difficulty:?}")
}

/// What a page is of: the mission and difficulty, and the chosen plan's file
fn page_key(at: &str, path: Option<&std::path::Path>) -> String {
    format!("{at}/{}", path.map_or_else(String::new, |p| p.display().to_string()))
}
