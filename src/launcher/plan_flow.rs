//! The launcher's plan choice as state, apart from the window: which plans the picked mission offers, which one is
//! chosen, what a choice does to the roster, the plan a PLAY starts from, and who gets a key (the plan list or the
//! mission list). The page draws it (`app`).

use std::collections::HashSet;

use eframe::egui;

use super::focus::{Action, Dir};
use super::ops_gear::OpsGear;
use super::plan_pick::{Kind, PlanEntry};
use crate::plan::orders::PlanDoc;
use crate::plan::Plan;

/// What the plan list is asked to do by a key or a button
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    /// Up or down the rows: the ring moves, no plan is chosen yet
    Move(i32),
    /// Confirm: choose the row the ring is on
    Pick,
    /// Back: leave the list
    Leave,
}

#[derive(Debug, Default)]
pub struct PlanFlow {
    /// The mission and difficulty the list is for
    key: Option<String>,
    stale: bool,
    pub list: Vec<PlanEntry>,
    /// The row chosen (0: the mission's own plan) and the row the ring is on
    pub pick: usize,
    pub cursor: usize,
    /// Counts each new list and each change of the plan folders: what was read or asked before is known to be out of date
    pub generation: u64,
}

impl PlanFlow {
    /// Whether the list held is the one for `key` and up to date
    pub fn current(&self, key: &str) -> bool {
        self.key.as_deref() == Some(key) && !self.stale
    }

    /// Whether the list held is the one for `key`, up to date or not (a list of another mission is never shown)
    pub fn holds(&self, key: &str) -> bool {
        self.key.as_deref() == Some(key)
    }

    /// The list for the mission and difficulty `key`: built by `build` when `key` is not the one held, or when the
    /// plan folders changed (`mark_stale`), in which case the choice stays on the same file when it is still there.
    /// The same mission at another difficulty keeps the choice the same way. Another mission takes the pick and the men it
    /// brought off the roster; the player's own roster stays. The name of the choice when its file is no longer listed for
    /// the same mission
    pub fn refresh(&mut self, key: &str, build: impl FnOnce() -> Vec<PlanEntry>, og: Option<&mut OpsGear>) -> Option<String> {
        let same = self.key.as_deref() == Some(key);
        if same && !self.stale {
            return None;
        }
        let mission = |k: &str| k.rsplit_once('/').map_or(k.to_string(), |(m, _)| m.to_string());
        let same_mission = self.key.as_deref().map(mission) == Some(mission(key));
        let chosen = (same_mission && self.pick > 0).then(|| self.list.get(self.pick).and_then(|e| Some((e.name.clone(), e.path.clone()?)))).flatten();
        // The ring stays on its file too: a press read with the new list acts on the plan the ring was shown on
        // (the ring on the mission's own plan, the first row, stays there)
        let ringed = same.then(|| self.list.get(self.cursor).map(|e| e.path.clone())).flatten();
        // The files of the old list from the ring outwards, nearest first: a ring whose file went goes to the nearest one
        // that stayed
        let near: Vec<std::path::PathBuf> = if same {
            let at = self.cursor as i64;
            let mut order: Vec<usize> = (0..self.list.len()).collect();
            order.sort_by_key(|i| ((*i as i64 - at).abs(), *i));
            order.into_iter().filter_map(|i| self.list[i].path.clone()).collect()
        } else {
            Vec::new()
        };
        // Start fresh is no file: it is kept while the mission is the same
        let fresh = same_mission.then(|| self.list.get(self.pick).filter(|e| e.kind == Kind::Fresh).cloned()).flatten();
        self.list = build();
        self.generation += 1;
        self.key = Some(key.to_string());
        self.stale = false;
        let mut kept = chosen.as_ref().and_then(|(_, p)| self.list.iter().position(|e| e.path.as_ref() == Some(p)));
        if let Some(fresh) = fresh {
            self.list.push(fresh);
            kept = Some(self.list.len() - 1);
        }
        let mut dropped = chosen.filter(|_| kept.is_none()).map(|(name, _)| name);
        // A mission or difficulty come to anew: the player's own changes are chosen when there are any
        let draft = self.list.iter().position(|e| e.kind == Kind::Draft).filter(|_| !same);
        let mut og = og;
        match kept.filter(|_| draft.is_none()) {
            Some(at) => self.pick = at,
            None => {
                self.pick = 0;
                if let Some(og) = og.as_deref_mut() {
                    og.leave_pick_roster();
                }
            }
        }
        if let Some(at) = draft {
            (self.pick, dropped) = (at, None);
            // The squad built here stays; an empty roster takes the plan's men
            if let (Some(og), Ok(plan)) = (og, &self.list[at].plan) {
                if og.members() == 0 {
                    og.load_roster(plan.members.clone());
                }
            }
        }
        let row_of = |p: &std::path::PathBuf| self.list.iter().position(|e| e.path.as_ref() == Some(p));
        self.cursor = match ringed {
            // Its file went: the nearest row that stayed, else the mission's own plan
            Some(Some(_)) => near.iter().find_map(row_of).unwrap_or(0),
            Some(None) if self.cursor == 0 => 0,
            _ => self.pick,
        };
        dropped
    }

    /// The plan folders may have changed (the game ran, or the window came back): look again at the next `refresh`
    pub fn mark_stale(&mut self) {
        self.stale = true;
        self.generation += 1;
    }

    /// The draft's row put in the list and chosen: an edit was made
    pub fn choose_draft(&mut self, entry: PlanEntry) {
        let had = self.list.iter().any(|e| e.kind == Kind::Draft);
        let at = put_draft(&mut self.list, entry);
        if !had && self.cursor >= at {
            self.cursor += 1;
        }
        (self.pick, self.cursor) = (at, at);
    }

    /// Chooses row `at`: its men go on the roster (when it is already the choice, only on an empty one: the player's changes
    /// stay). Whether anything changed
    pub fn select(&mut self, at: usize, og: &mut OpsGear) -> Result<bool, String> {
        let entry = self.list.get(at).ok_or_else(|| "No such plan".to_string())?;
        if let Err(why) = &entry.plan {
            if !entry.usable() {
                return Err(format!("{} cannot be used: {why}", entry.name));
            }
        }
        // The mission's own plan with no men has none to put on an empty roster
        let none = entry.kind == Kind::Default && entry.plan.as_ref().map_or(true, |p| p.members.is_empty());
        if at == self.pick && (none || og.members() > 0) {
            return Ok(false);
        }
        self.take(at, og)
    }

    /// `select` whether or not row `at` is already the choice
    pub fn take(&mut self, at: usize, og: &mut OpsGear) -> Result<bool, String> {
        let entry = self.list.get(at).ok_or_else(|| "No such plan".to_string())?;
        match (&entry.kind, &entry.plan) {
            (Kind::Default, Ok(plan)) if !plan.members.is_empty() => og.load_roster(plan.members.clone()),
            (Kind::Default | Kind::Fresh, _) => og.drop_pick_roster(),
            // Its routes and orders are the player's; the squad stays as it is
            (Kind::Draft, Ok(_)) if og.members() > 0 => {}
            (_, Ok(plan)) => og.load_roster(plan.members.clone()),
            (_, Err(why)) => return Err(why.clone()),
        }
        self.pick = at;
        self.cursor = at;
        Ok(true)
    }

    /// Start fresh chosen: the empty `plan` is the choice, the men a plan brought leave
    pub fn start_fresh(&mut self, plan: Plan, og: &mut OpsGear) {
        self.list.retain(|e| e.kind != Kind::Fresh);
        self.list.push(PlanEntry { kind: Kind::Fresh, name: "Start fresh".to_string(), path: None, modified: None, plan: Ok(plan) });
        og.drop_pick_roster();
        (self.pick, self.cursor) = (self.list.len() - 1, self.list.len() - 1);
    }

    /// Which teams the plan PLAY will use can start: the chosen plan's, else the mission's own; None while no list is
    /// held or the plan cannot be read
    pub fn starts(&self) -> Option<[bool; crate::shell::roster_page::TEAMS]> {
        self.starts_free(None)
    }

    /// `starts` when a team with no start is given one in the zones `free` (the launcher_free_start setting)
    pub fn starts_free(&self, free: Option<&[crate::mission::Zone]>) -> Option<[bool; crate::shell::roster_page::TEAMS]> {
        let chosen = self.list.get(self.pick).or_else(|| self.list.iter().find(|e| e.kind == Kind::Default))?;
        chosen.plan.as_ref().ok().map(|p| super::launch_plan::starts_free(p, free))
    }

    /// The men of the plan PLAY will use: the chosen plan's, else the mission's own (none while no list is held)
    pub fn chosen_men(&self) -> Vec<crate::plan::Member> {
        let chosen = self.list.get(self.pick).or_else(|| self.list.iter().find(|e| e.kind == Kind::Default));
        chosen.and_then(|e| e.plan.as_ref().ok()).map(|p| p.members.clone()).unwrap_or_default()
    }

    /// The plan PLAY starts from: the chosen plan and the roster together (None: start the mission as it is)
    pub fn squad(&self, og: Option<&OpsGear>, default: impl FnOnce() -> Option<Plan>) -> Result<Option<Plan>, String> {
        self.squad_free(og, default, None)
    }

    /// `squad`, a team with men and no start given one in the mission's zones `free` (the launcher_free_start setting)
    pub fn squad_free(&self, og: Option<&OpsGear>, default: impl FnOnce() -> Option<Plan>, free: Option<&[crate::mission::Zone]>) -> Result<Option<Plan>, String> {
        let picked = match self.list.get(self.pick).filter(|e| e.kind != Kind::Default) {
            Some(e) => Some(e.plan.clone().map_err(|why| format!("{} cannot be used: {why}", e.name))?),
            None => None,
        };
        let members = og.map(OpsGear::plan_members).unwrap_or_default();
        let words = |team: usize| og.map_or_else(|| super::launch_plan::no_start(team), |og| og.no_start_words(team));
        let size = og.map_or(crate::plan::TEAM_SIZE, |og| og.team_size);
        let level = og.and_then(|og| og.level_cap());
        super::launch_plan::squad_for_free(picked, default, &members, size, level, &words, free)
    }

    /// The PLAN tab's plan `doc` with the squad on it, as PLAY hands it to the game
    pub fn squad_doc(&self, doc: &PlanDoc, og: Option<&OpsGear>, free: Option<&[crate::mission::Zone]>) -> Result<PlanDoc, String> {
        // No squad screens built yet: the plan's own men
        let Some(og) = og else { return Ok(doc.clone()) };
        let members = og.plan_members();
        let words = |team: usize| og.no_start_words(team);
        let plan = super::launch_plan::squad_for_free(Some(doc.plain_plan()), || None, &members, og.team_size, og.level_cap(), &words, free)?;
        let mut out = doc.clone();
        if let Some(plan) = plan {
            out.base = plan;
        }
        Ok(out)
    }

    /// `squad_doc` for the game's planning, which takes a team the plan has no start for
    pub fn planning_doc(&self, doc: &PlanDoc, og: &OpsGear, free: Option<&[crate::mission::Zone]>) -> Result<PlanDoc, String> {
        let mut out = doc.clone();
        out.base = super::launch_plan::with_base_for_planning(doc.plain_plan(), &og.plan_members(), og.team_size, og.level_cap(), free)?;
        Ok(out)
    }

    /// Does what the list was asked; a word for the player when something did not go
    pub fn apply(&mut self, nav: Nav, og: &mut OpsGear) -> Option<String> {
        match nav {
            Nav::Move(d) => {
                let last = self.list.len().saturating_sub(1) as i32;
                self.cursor = (self.cursor as i32 + d).clamp(0, last) as usize;
                None
            }
            Nav::Pick => self.select(self.cursor, og).err(),
            Nav::Leave => None,
        }
    }
}

/// Puts the draft's row in `list`, after the mission's own plan, over the one already there; where it is
pub fn put_draft(list: &mut Vec<PlanEntry>, entry: PlanEntry) -> usize {
    match list.iter().position(|e| e.kind == Kind::Draft) {
        Some(at) => {
            list[at] = entry;
            at
        }
        None => {
            let at = list.len().min(1);
            list.insert(at, entry);
            at
        }
    }
}

/// The plan list's part of the actions: only while one of its rows has the focus. The mission list and the other
/// widgets keep their own keys
pub fn navs(has_focus: bool, actions: &[Action]) -> Vec<Nav> {
    if !has_focus {
        return Vec::new();
    }
    actions.iter().filter_map(|a| match a {
        Action::Move(Dir::Up | Dir::Left) => Some(Nav::Move(-1)),
        Action::Move(Dir::Down | Dir::Right) => Some(Nav::Move(1)),
        Action::Confirm => Some(Nav::Pick),
        Action::Back => Some(Nav::Leave),
        _ => None,
    }).collect()
}

/// The id of row `i` of the plan list `list`: the plan's own (its file, or the mission's own plan), not its place, so the
/// keyboard's focus stays on the same plan when the list is read again with rows added or gone above it
pub fn row_id(list: &[PlanEntry], i: usize) -> egui::Id {
    match list.get(i) {
        Some(e) if e.kind == Kind::Default => egui::Id::new(("plan-row", "own")),
        Some(PlanEntry { kind, path: Some(p), .. }) => egui::Id::new(("plan-row", *kind == Kind::Last, p)),
        _ => egui::Id::new(("plan-row", "at", i)),
    }
}

/// The row of the plan list `list` that has the focus
pub fn focused_row(focused: Option<egui::Id>, list: &[PlanEntry]) -> Option<usize> {
    let id = focused?;
    (0..list.len()).find(|i| row_id(list, *i) == id)
}

/// Whether Enter starts the game: when nothing has the focus or a row of the mission list has it, never while a plan
/// row, the search box, a button or a box has it (that widget takes the key)
pub fn enter_launches(focused: Option<egui::Id>, mission_rows: &HashSet<egui::Id>) -> bool {
    focused.is_none_or(|id| mission_rows.contains(&id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::ops_gear::tests::bare;
    use crate::launcher::plan_pick::Kind;
    use crate::plan::{Member, Team};
    use std::path::PathBuf;

    fn man(name: &str, team: i32, slot: i32) -> Member {
        Member { name: name.to_string(), team, slot, kit: "Kit".to_string(), ..Default::default() }
    }

    fn plan(men: &[Member], route: &str) -> Plan {
        Plan { mission: "M.THT".to_string(), members: men.to_vec(), teams: vec![Team { number: 0, starts: vec![([0.0; 3], 0)], steps: vec![route.to_string()], has_plan: true, ..Default::default() }], ..Default::default() }
    }

    fn entry(kind: Kind, name: &str, path: &str, p: Result<Plan, String>) -> PlanEntry {
        PlanEntry { kind, name: name.to_string(), path: Some(PathBuf::from(path)), modified: None, plan: p }
    }

    /// The mission's own plan, then a saved one with two men and a route of its own
    fn list() -> Vec<PlanEntry> {
        vec![
            entry(Kind::Default, "Default plan", "d.pln", Ok(plan(&[man("Own", 0, 0)], "own route"))),
            entry(Kind::Saved, "mine", "mine.pln", Ok(plan(&[man("One", 0, 0), man("Two", 0, 1)], "my route"))),
            entry(Kind::Saved, "broken", "broken.pln", Err("the file ends early".to_string())),
        ]
    }

    fn flow_on(og: &mut OpsGear) -> PlanFlow {
        let mut f = PlanFlow::default();
        f.refresh("M/Medium", list, Some(og));
        f
    }

    #[test]
    fn play_carries_the_picked_plans_routes_with_the_rosters_men() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        f.select(1, &mut og).unwrap();
        assert_eq!(og.members(), 2, "the pick's men are on the roster");
        og.load_roster(vec![man("One", 0, 0), man("Three", 0, 1)]);
        let squad = f.squad(Some(&og), || panic!("the pick is the base")).unwrap().unwrap();
        let names: Vec<&str> = squad.members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["One", "Three"]);
        assert_eq!(squad.teams[0].steps, ["my route"]);
    }

    #[test]
    fn a_free_start_given_to_a_team_with_an_empty_route_is_kept() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut base = plan(&[man("One", 0, 0)], "MoveTo 0 0 0 0");
        base.teams.push(Team { number: 1, ..Default::default() });
        og.load_roster(vec![man("One", 0, 0), man("Two", 1, 0)]);
        let doc = PlanDoc::from_plan(base);
        let zone = crate::mission::Zone::new([0.0, 0.0, 0.0], [100.0, 0.0, 100.0]);
        let out = PlanFlow::default().squad_doc(&doc, Some(&og), Some(&[zone])).unwrap();
        assert!(!out.plain_plan().teams.iter().find(|t| t.number == 1).unwrap().starts.is_empty(), "Red starts somewhere");
    }

    #[test]
    fn the_teams_play_can_start_are_the_chosen_plans() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = PlanFlow::default();
        assert_eq!(f.starts(), None, "no list: no plan known");
        f.refresh("M/Medium", list, Some(&mut og));
        assert_eq!(f.starts(), Some([true, false, false, false]), "the mission's own plan");
        let mut two = plan(&[], "x");
        two.teams.push(Team { number: 1, starts: vec![([0.0; 3], 0)], ..Default::default() });
        f.list.push(entry(Kind::Saved, "two", "two.pln", Ok(two)));
        f.select(3, &mut og).unwrap();
        assert_eq!(f.starts(), Some([true, true, false, false]), "the picked plan");
    }

    #[test]
    fn play_refuses_a_team_with_no_start_in_the_stock_words() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        og.tables.strings.insert("PMPW_STATUS_PROMPT".to_string(), "Each active team needs a plan.".to_string());
        og.tables.strings.insert("PMTW_RED".to_string(), "Red".to_string());
        let f = flow_on(&mut og);
        og.load_roster(vec![man("One", 0, 0), man("Two", 1, 0)]);
        let err = f.squad(Some(&og), || Some(plan(&[], "own route"))).unwrap_err();
        assert_eq!(err, "Each active team needs a plan. (RED)");
    }

    #[test]
    fn an_emptied_roster_is_refused_not_refilled_from_the_pick() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        f.select(1, &mut og).unwrap();
        assert!(og.remove_member(0) && og.remove_member(0));
        let err = f.squad(Some(&og), || None).unwrap_err();
        assert!(err.to_lowercase().contains("empty"), "{err}");
    }

    #[test]
    fn nothing_picked_and_nobody_on_the_roster_starts_the_mission_as_it_is() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let f = flow_on(&mut og);
        assert_eq!(f.squad(Some(&og), || None).unwrap(), None);
    }

    #[test]
    fn another_mission_drops_the_pick_and_the_men_it_brought() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        f.select(1, &mut og).unwrap();
        f.refresh("N/Medium", list, Some(&mut og));
        assert_eq!(f.pick, 0);
        assert_eq!(og.members(), 0, "the unedited pick roster left with the pick");
    }

    #[test]
    fn another_difficulty_keeps_the_pick_while_its_file_is_listed() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        f.select(1, &mut og).unwrap();
        let other = || {
            let mut l = list();
            l.insert(1, entry(Kind::Saved, "newer", "newer.pln", Ok(plan(&[man("N", 0, 0)], "r"))));
            l
        };
        f.refresh("M/Hard", other, Some(&mut og));
        assert_eq!(f.list[f.pick].name, "mine");
        assert_eq!((f.cursor, og.members()), (f.pick, 2), "its men stay with it");
        f.refresh("M/Easy", || list().into_iter().take(1).collect(), Some(&mut og));
        assert_eq!((f.pick, og.members()), (0, 0), "no such file at this difficulty: the choice and its men go");
    }

    #[test]
    fn an_edited_roster_survives_a_change_of_mission_and_is_fitted_to_the_new_plan() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        f.select(1, &mut og).unwrap();
        assert!(og.remove_member(1));
        f.refresh("N/Medium", list, Some(&mut og));
        assert_eq!(og.members(), 1, "the player's roster is kept");
        assert_eq!(f.pick, 0);
        // Fitted to the new mission's own plan: a team it has no start for says so
        let mut stranger = og.plan_members();
        stranger[0].team = 2;
        og.load_roster(stranger);
        assert!(f.squad(Some(&og), || Some(plan(&[], "r"))).is_err());
    }

    #[test]
    fn choosing_the_mission_default_puts_its_men_on_and_choosing_the_same_row_again_keeps_the_edits() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        f.select(1, &mut og).unwrap();
        assert!(og.remove_member(1));
        f.select(1, &mut og).unwrap();
        assert_eq!(og.members(), 1, "the same row again does not reload the men");
        f.select(0, &mut og).unwrap();
        assert_eq!(f.pick, 0);
        assert_eq!(og.plan_members()[0].name, "Own", "its own men (the launcher asks first over an edited roster)");
        let (_d2, mut og2) = bare(&[("A", "ASSAULT")]);
        let mut f2 = flow_on(&mut og2);
        f2.select(1, &mut og2).unwrap();
        f2.select(0, &mut og2).unwrap();
        assert_eq!(og2.plan_members()[0].name, "Own", "the default's man replaces the pick's");
    }

    #[test]
    fn a_plan_that_did_not_read_cannot_be_chosen() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        let err = f.select(2, &mut og).unwrap_err();
        assert!(err.contains("the file ends early"), "{err}");
        assert_eq!(f.pick, 0);
    }

    #[test]
    fn a_rescan_keeps_the_choice_on_its_file_and_shows_a_new_last_played() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        f.select(1, &mut og).unwrap();
        f.mark_stale();
        let newer = || {
            let mut l = list();
            l.insert(1, entry(Kind::Last, "Last played", "mileston.pln", Ok(plan(&[man("Ran", 0, 0)], "ran route"))));
            l
        };
        f.refresh("M/Medium", newer, Some(&mut og));
        assert_eq!(f.list[1].kind, Kind::Last, "the plan the game just ran");
        assert_eq!(f.list[f.pick].path, Some(PathBuf::from("mine.pln")), "the choice follows its file");
        assert_eq!(og.members(), 2);
        // The file went: the choice and its men go too
        f.mark_stale();
        f.refresh("M/Medium", || list().into_iter().take(1).collect(), Some(&mut og));
        assert_eq!(f.pick, 0);
        assert_eq!(og.members(), 0);
    }

    #[test]
    fn a_list_held_for_the_same_mission_is_not_built_again() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        f.refresh("M/Medium", || panic!("held"), Some(&mut og));
    }

    #[test]
    fn the_plan_list_takes_keys_only_while_it_has_the_focus() {
        use Action::*;
        let acts = [Move(Dir::Down), Move(Dir::Up), Move(Dir::Left), Move(Dir::Right), Confirm, Back];
        assert!(navs(false, &acts).is_empty(), "Find or the terrorists slider keeps its keys");
        assert_eq!(navs(true, &acts), [Nav::Move(1), Nav::Move(-1), Nav::Move(-1), Nav::Move(1), Nav::Pick, Nav::Leave]);
    }

    #[test]
    fn the_ring_stays_on_the_list_and_confirm_chooses_the_row_it_is_on() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        for _ in 0..9 {
            assert_eq!(f.apply(Nav::Move(1), &mut og), None);
        }
        assert_eq!(f.cursor, 2, "no further than the last row");
        for _ in 0..9 {
            f.apply(Nav::Move(-1), &mut og);
        }
        assert_eq!(f.cursor, 0);
        f.apply(Nav::Move(1), &mut og);
        assert_eq!(f.apply(Nav::Pick, &mut og), None);
        assert_eq!(f.pick, 1);
        f.apply(Nav::Move(1), &mut og);
        assert!(f.apply(Nav::Pick, &mut og).is_some(), "a row that did not read says why");
        assert_eq!(f.pick, 1);
    }

    #[test]
    fn enter_starts_the_game_only_when_the_mission_list_or_nothing_has_the_focus() {
        let rows: HashSet<egui::Id> = [egui::Id::new("mission-a")].into_iter().collect();
        assert!(enter_launches(None, &rows));
        assert!(enter_launches(Some(egui::Id::new("mission-a")), &rows));
        assert!(!enter_launches(Some(row_id(&list(), 1)), &rows), "a plan row takes the key");
        assert!(!enter_launches(Some(egui::Id::new("find")), &rows), "so does the search box");
    }

    #[test]
    fn a_plan_row_is_found_by_its_id() {
        let l = list();
        assert_eq!(focused_row(Some(row_id(&l, 2)), &l), Some(2));
        assert_eq!(focused_row(Some(row_id(&l, 5)), &l), None);
        assert_eq!(focused_row(Some(egui::Id::new("find")), &l), None);
        assert_eq!(focused_row(None, &l), None);
        // The id is the plan's: the same file keeps it at another place in a list read again
        let mut again = list();
        again.remove(1);
        assert_eq!(focused_row(Some(row_id(&l, 2)), &again), Some(1));
        assert_eq!(focused_row(Some(row_id(&l, 1)), &again), None, "a plan gone from the list has no row");
        assert_eq!(focused_row(Some(row_id(&l, 2)), &l[..2]), None);
    }

    #[test]
    fn a_ring_whose_file_went_moves_to_the_nearest_row_that_stayed_or_the_missions_own() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let named = |names: &[&str]| {
            let mut l = vec![entry(Kind::Default, "Default plan", "own.pln", Ok(plan(&[], "own")))];
            l.extend(names.iter().map(|n| entry(Kind::Saved, n, &format!("{n}.pln"), Ok(plan(&[man("M", 0, 0)], "r")))));
            l
        };
        let mut f = PlanFlow::default();
        f.refresh("M/Medium", || named(&["a", "b", "c"]), Some(&mut og));
        f.cursor = 3;
        f.mark_stale();
        f.refresh("M/Medium", || named(&["a", "d", "e"]), Some(&mut og));
        assert_eq!(f.list[f.cursor].name, "a", "the ring is not on the nearest plan that stayed");
        f.cursor = 2;
        f.mark_stale();
        f.refresh("M/Medium", || named(&["x"]), Some(&mut og));
        assert_eq!(f.cursor, 0, "no plan stayed: the ring is on the mission's own");
    }

    #[test]
    fn the_ring_stays_on_its_file_when_the_list_is_read_again() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut f = flow_on(&mut og);
        // The mission's own plan chosen, the ring on `mine`
        f.cursor = 1;
        f.mark_stale();
        let mut again = list();
        again.insert(1, entry(Kind::Saved, "newer", "newer.pln", Ok(plan(&[man("N", 0, 0)], "r"))));
        f.refresh("M/Medium", || again, Some(&mut og));
        assert_eq!(f.pick, 0);
        assert_eq!(f.list[f.cursor].name, "mine", "the ring moved to another plan");
        // `mine` chosen, the ring on the mission's own plan: the ring stays there, the choice on `mine`
        let mut f = flow_on(&mut og);
        f.select(1, &mut og).unwrap();
        f.cursor = 0;
        f.mark_stale();
        let mut again = list();
        again.insert(1, entry(Kind::Saved, "newer", "newer.pln", Ok(plan(&[man("N", 0, 0)], "r"))));
        f.refresh("M/Medium", || again, Some(&mut og));
        assert_eq!(f.list[f.pick].name, "mine");
        assert_eq!(f.cursor, 0, "the ring left the mission's own plan");
    }

    #[test]
    fn play_hands_over_the_tabs_routes_and_orders_with_the_squad() {
        let plan = crate::plan::parse("a.map\nA\nA.THT\n0\nA.THT\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap();
        let mut doc = PlanDoc::from_plan(plan);
        doc.edit(0, |p| {
            p[0].at = [8.0, 2.0, 3.0];
            p[0].orders.push(crate::plan::orders::Kept::Unknown { raw: "{\"kind\":\"dance\"}".into(), must: false });
        });
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        og.load_roster(vec![man("One", 0, 0), man("Two", 0, 1)]);
        let got = PlanFlow::default().squad_doc(&doc, Some(&og), None).unwrap();
        assert_eq!(got.routes, doc.routes);
        assert_eq!(got.base.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
        assert!(got.plain_plan().teams[0].steps.iter().any(|l| l.starts_with("MoveTo 8 ")), "{:?}", got.plain_plan().teams[0].steps);
        assert_eq!(PlanFlow::default().squad_doc(&doc, None, None).unwrap(), doc, "no squad screens: the plan as it is");
    }
}
