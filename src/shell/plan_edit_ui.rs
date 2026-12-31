//! The PLAN page's waypoint edits: a click on the flat map adds a waypoint after the selected one
//! (the first of a team inside an insertion zone when the mission has them and the option asks),
//! X deletes the selected one, XX asks and deletes the team's all. The pad and the keys add one
//! at the middle of the view, with the map as a stop of the focus.

use super::plan_map;
use super::plan_map_ui::route_of;
use super::{contains, Effect, Shell};
use crate::plan::edit::{self, Deleted, Router};
use crate::plan::Team;

/// What the delete-all question leads to
pub const DELETE_ALL: &str = "plan_delete_all";
/// What the one point's delete question leads to
pub const DELETE_ONE: &str = "plan_delete_point";

/// "1 order", "3 orders"
fn counted(n: usize) -> String {
    format!("{n} order{}", if n == 1 { "" } else { "s" })
}

/// Said when a plan with orders the pages do not show is opened
pub fn launcher_orders_words(n: usize) -> String {
    let they = if n == 1 { "It is" } else { "They are" };
    let stay = if n == 1 { "it stays" } else { "they stay" };
    format!("This plan has {} made in the launcher. {they} not shown here, but {stay} in the plan.", counted(n))
}

/// The setting for the first waypoint's insertion zone rule
pub const INSERTION_CVAR: &str = "require_insertion_point";

type V3 = [f32; 3];

/// The router when the level has none: no way leads anywhere, so a waypoint that needs a route is
/// dropped
struct NoWay;

impl Router for NoWay {
    fn route(&mut self, _: V3, _: V3) -> Option<Vec<V3>> {
        None
    }
}

/// Whether a point is inside one of the zones (height ignored: a zone covers every floor)
pub fn in_a_zone(zones: &[plan_map::Zone], p: V3) -> bool {
    zones.iter().any(|z| p[0] >= z.min[0] && p[0] < z.max[0] && p[2] >= z.min[1] && p[2] < z.max[1])
}

/// The place among the waypoints of the waypoint a record is, or the one it follows
fn waypoint_of_record(pts: &[crate::plan::write::Point], rec: usize) -> Option<usize> {
    let before = pts.iter().take(rec).filter(|p| !p.route).count();
    if pts.get(rec).is_some_and(|p| !p.route) { Some(before) } else { before.checked_sub(1) }
}

impl Shell {
    /// The page's map is on show and takes the focus
    pub(super) fn plan_map_screen_open(&self) -> bool {
        self.plan_edit_open()
    }

    pub(super) fn plan_edit_open(&self) -> bool {
        self.screen == "planning_plan" && self.options.is_none() && self.prompt.is_none() && self.choice.is_none() && self.message.is_none() && self.plan_win.is_none()
    }

    /// The way finder, made from the level the first time it is wanted
    fn ensure_plan_router(&mut self) {
        if self.plan_router.is_some() || self.plan_router_tried {
            return;
        }
        self.plan_router_tried = true;
        let Some(planner) = self.planner.as_ref() else { return };
        let Some(path) = self.assets.dp.find(&format!("map/{}/{}", planner.plan.dir, planner.plan.map)) else { return };
        let starts = super::plan_route::router_starts(&planner.plan, self.plan_map.as_ref().map(|m| &m.scene));
        self.plan_router = super::plan_route::SimRouter::new(&path, &starts).map(|r| Box::new(r) as Box<dyn Router>);
    }

    /// Run an edit of the selected team's chain with the router, and write the chain back when the
    /// edit gave a result. The router is taken out for the edit.
    pub(super) fn edit_chain<R>(&mut self, team: usize, edit: impl FnOnce(&mut Vec<crate::plan::write::Point>, &mut dyn Router) -> Option<R>) -> Option<R> {
        self.ensure_plan_router();
        let mut router = self.plan_router.take();
        let planner = self.planner.as_mut()?;
        let at = planner.plan.teams.iter().position(|t| t.number as usize == team).unwrap_or_else(|| {
            planner.plan.teams.push(Team { number: team as u32, starts: Vec::new(), steps: Vec::new(), orders: Vec::new(), has_plan: false });
            planner.plan.teams.len() - 1
        });
        let t = &mut planner.plan.teams[at];
        let mut pts = edit::chain(t);
        let mut none = NoWay;
        let out = edit(&mut pts, match router.as_mut() {
            Some(r) => r.as_mut(),
            None => &mut none,
        });
        if out.is_some() {
            edit::store(t, &pts);
        }
        self.plan_router = router;
        out
    }

    /// A press on the page: inside the flat map it adds a waypoint at the point under the pointer
    /// (a pick that hits no floor deselects). True when it was on the map.
    pub(super) fn plan_map_press(&mut self) -> bool {
        if !self.plan_edit_open() || !contains(self.plan_map_frame(), self.pointer) {
            return false;
        }
        self.ensure_plan_map();
        if self.plan_map.as_ref().is_none_or(|m| m.camera.three_d) {
            return false;
        }
        self.plan_map_focus = false;
        let at = self.pointer;
        self.plan_map_add(at);
        true
    }

    /// The pad's or the keys' confirm with the map focused: a waypoint at the middle of the view
    pub(super) fn plan_map_confirm(&mut self) -> bool {
        if !self.plan_edit_open() || !self.plan_map_focus || self.focus.is_some() {
            return false;
        }
        self.ensure_plan_map();
        if self.plan_map.as_ref().is_none_or(|m| m.camera.three_d) {
            return true;
        }
        let f = self.plan_map_frame();
        self.plan_map_add([f[0] + f[2] / 2.0, f[1] + f[3] / 2.0]);
        true
    }

    /// The pixel's floor point becomes a waypoint: after the selected one, with its mode and speed
    fn plan_map_add(&mut self, px: [f32; 2]) {
        let team = self.plan_team;
        let frame = self.plan_map_frame();
        let Some(map) = self.plan_map.as_mut() else { return };
        let Some(point) = map.pick_way(frame, px) else { return };
        // A team with any record, route points alone too, has its first point already
        let records = self.planner.as_ref().map(|p| route_of(&p.plan, team).points).unwrap_or_default();
        let first = records.is_empty();
        let required = !matches!(self.cvars.get(INSERTION_CVAR), Some(super::Cvar::Bool(false)));
        if first && required && !map.scene.insertions.is_empty() && !in_a_zone(&map.scene.insertions, point) {
            return;
        }
        let selected = map.selected[team];
        // The selection is a record, and the new waypoint goes after it, a route point or not
        let Some((new, at, before)) = self.edit_chain(team, |pts, router| {
            let from = selected.filter(|&r| r < pts.len()).or_else(|| pts.iter().rposition(|p| !p.route));
            let before = from.map(|r| pts[r].at);
            let new = edit::add_after_record(pts, selected, point, router)?;
            Some((new, pts[new].at, before))
        }) else { return };
        self.effects.push(Effect::Sound("I_Map.wav".to_string()));
        let Some(map) = self.plan_map.as_mut() else { return };
        map.note_added(team, at, before);
        map.select(team, Some(new));
        map.blink_restart(std::time::Instant::now());
        if map.in_edge_band_in(frame, point) {
            let h = map.camera.target[1];
            map.camera.glide_to([point[0], h, point[2]]);
        }
    }

    /// The place among its team's placed points of the selected one
    fn selected_waypoint(&self, team: usize) -> Option<usize> {
        let sel = self.plan_map.as_ref()?.selected[team]?;
        let t = self.planner.as_ref()?.plan.teams.iter().find(|t| t.number as usize == team)?;
        let pts = edit::chain(t);
        waypoint_of_record(&pts, sel).filter(|_| pts.get(sel).is_some_and(|p| !p.route))
    }

    /// X: delete the selected waypoint, asking first when it has orders made in the launcher
    pub(super) fn plan_map_delete(&mut self) {
        let team = self.plan_team;
        if let (Some(k), Some(planner)) = (self.selected_waypoint(team), self.planner.as_ref()) {
            if self.plan_carried.hidden_at(&planner.plan, team as u32, Some(k)) > 0 {
                // With no question to show, nothing goes
                self.show_prompt("prompt", "@This point has an order made in the launcher. Delete both?", DELETE_ONE, false);
                return;
            }
        }
        self.plan_map_delete_now();
    }

    /// Delete the selected waypoint at once; the selection goes to the next (the previous when
    /// none). Whether it went
    fn plan_map_delete_now(&mut self) -> bool {
        let team = self.plan_team;
        let Some(sel) = self.plan_map.as_ref().and_then(|m| m.selected[team]) else { return false };
        // A refused delete changes nothing: the plan is not written again, the selection stays and
        // the view does not move
        let Some((at, to)) = self.edit_chain(team, |pts, router| {
            // Only a placed point is deleted
            let place = waypoint_of_record(pts, sel).filter(|_| pts.get(sel).is_some_and(|p| !p.route))?;
            let at = pts[sel].at;
            match edit::delete(pts, place, true, router) {
                Deleted::Gone(to) => Some((Some(at), to.and_then(|k| edit::waypoints(pts).get(k).copied()))),
                Deleted::Refused => None,
            }
        }) else { return false };
        if let Some(map) = self.plan_map.as_mut() {
            if let Some(at) = at {
                map.arc_turn.remove(&plan_map::arc_key(team, at));
            }
            map.select(team, to);
        }
        self.plan_map_centre(team);
        true
    }

    /// Glide to the team's selected waypoint on its level (button 76's centring)
    pub(super) fn plan_map_centre(&mut self, team: usize) {
        let Some(planner) = self.planner.as_ref() else { return };
        let records: Vec<[f32; 3]> = route_of(&planner.plan, team).points.into_iter().map(|(p, _)| p).collect();
        let Some(map) = self.plan_map.as_mut() else { return };
        if let Some(p) = map.selected[team].and_then(|s| records.get(s)).copied() {
            match map.level_of(p) {
                Some(level) => map.goto([p[0], p[2]], level),
                None => map.camera.glide_to(p),
            }
        }
    }

    /// The answer to the one point's delete question
    pub(super) fn plan_map_delete_answered(&mut self, yes: bool) {
        if !yes {
            return;
        }
        let team = self.plan_team;
        let (Some(k), Some(planner)) = (self.selected_waypoint(team), self.planner.as_ref()) else { return };
        let rest = self.plan_carried.without(&planner.plan, team as u32, Some(k));
        if self.plan_map_delete_now() {
            self.plan_carried = rest;
        }
    }

    /// XX: the question first, the map out of sight while it is up
    pub(super) fn plan_map_delete_all(&mut self) {
        if self.menus.screen("prompt").is_none() {
            return;
        }
        let team = self.plan_team as u32;
        let n = self.planner.as_ref().map_or(0, |p| self.plan_carried.hidden_at(&p.plan, team, None));
        let question = match n {
            0 => "PMPW_DELETE_PROMPT".to_string(),
            n => format!("@{} This route has {} made in the launcher.", self.tables.text("PMPW_DELETE_PROMPT"), counted(n)),
        };
        self.show_prompt("prompt", &question, DELETE_ALL, false);
    }

    /// The question's answer: yes deletes all of the selected team's waypoints and the map
    /// glides to the first insertion zone; either answer shows the map again
    pub(super) fn plan_map_delete_all_answered(&mut self, yes: bool) {
        if !yes {
            return;
        }
        let team = self.plan_team;
        let rest = self.planner.as_ref().map(|p| self.plan_carried.without(&p.plan, team as u32, None));
        self.edit_chain(team, |pts, _| {
            edit::delete_all(pts);
            Some(())
        });
        if let Some(rest) = rest {
            self.plan_carried = rest;
        }
        if let Some(map) = self.plan_map.as_mut() {
            map.arc_turn.retain(|(t, _), _| *t != team);
            map.level_pick.retain(|(t, _), _| *t != team);
            map.selected[team] = None;
            // The view goes to the first insertion zone, and stays where it is when the mission has none
            map.goto_zone();
        }
    }

    /// A restored state's `edit=` script, for the proofs: `;`-separated steps that do what the
    /// page's own clicks do. `add,x,z` clicks the map where the view is centred on that floor
    /// point, `look,x,z` just moves the view there, `sel,n` selects record n (from 0), `load,path` loads that plan file and returns to the page, `del` presses X, `delall` answers XX with yes,
    /// `view,distance,yaw,pitch,3d` is the `view=` state.
    pub(super) fn plan_map_script(&mut self, script: &str) {
        self.ensure_plan_map();
        for step in script.split(';') {
            let n: Vec<&str> = step.split(',').collect();
            let num = |i: usize| n.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
            let team = self.plan_team;
            match n[0] {
                "add" => {
                    if let Some(m) = self.plan_map.as_mut() {
                        let t = m.camera.target;
                        m.camera.set_target([num(1), t[1], num(2)]);
                    }
                    let f = self.plan_map_frame();
                    let before = self.planner.as_ref().map_or(0, |p| route_of(&p.plan, team).points.len());
                    let picked = self.plan_map.as_ref().and_then(|m| m.pick_in(f, [f[0] + f[2] / 2.0, f[1] + f[3] / 2.0]));
                    self.plan_map_add([f[0] + f[2] / 2.0, f[1] + f[3] / 2.0]);
                    let after = self.planner.as_ref().map_or(0, |p| route_of(&p.plan, team).points.len());
                    eprintln!("plan edit: add {},{} picked {picked:?}: the team's points {before} -> {after}", num(1), num(2));
                }
                "team" => self.plan_map_action(12 + num(1) as i64),
                "look" => {
                    if let Some(m) = self.plan_map.as_mut() {
                        let t = m.camera.target;
                        m.camera.set_target([num(1), t[1], num(2)]);
                    }
                }
                "sel" => {
                    if let Some(m) = self.plan_map.as_mut() {
                        m.select(team, Some(num(1) as usize));
                    }
                }
                // A LOAD of the plan file, then the planner's way back from ROSTER to PLAN
                // (only in a proof or check run: a regular run has no use for it)
                "load" if self.proof_mode => {
                    self.load_plan_file(std::path::Path::new(&n[1..].join(",")));
                    self.goto("planning_plan");
                }
                "del" => self.plan_map_delete(),
                // A RECON button by its id, and a left panel's tab by its name
                "recon" if self.proof_mode => self.plan_recon_action(num(1) as i64),
                "tab" if self.proof_mode => self.panel = n.get(1).unwrap_or(&"orders").to_string(),
                "delall" => self.plan_map_delete_all_answered(true),
                "view" => self.plan_map_view(&n[1..].join(",")),
                // A map control by its id (the floors' buttons)
                "map" if self.proof_mode => self.plan_map_action(num(1) as i64),
                // The map's focus as a pad gives it (only in a proof or check run)
                "focus" if self.proof_mode => (self.plan_map_focus, self.focus, self.steered) = (true, None, true),
                _ => {}
            }
        }
    }

    /// Whether the delete-all question is up (the map is not drawn then)
    pub(super) fn plan_map_hidden(&self) -> bool {
        self.prompt.as_ref().is_some_and(|p| p.then == DELETE_ALL || p.then == DELETE_ONE)
    }
}
