//! The PLAN page's map as the page uses it: the map read from the mission's level the first time
//! the page is shown, the map buttons (their commands as the original's handler gives them), the
//! held ones that move the camera while they are down, and the map and its number drawn.

use super::layout::{Kind, Widget};
use super::plan_map::{self, Held, PlanMap, Route, Scene};
use super::{Draw, Shell};
use crate::plan::Plan;

/// The map buttons that act while held: rotate left and right, forward, back, left, right, zoom in
/// and out
const HELD_IDS: [i64; 8] = [70, 71, 72, 73, 74, 75, 77, 78];

/// Panel shifts applied by command 3 (view switch): left panel moves +439 in x, map controls move
/// -161 in x and -280 in y (up to the top), and the map top edge becomes 117 when controls sit on top
const PLAN_LEFT_SHIFT_X: i32 = 439;
const PLAN_CONTROLS_SHIFT_X: i32 = -161;
const PLAN_CONTROLS_SHIFT_Y: i32 = -280;
const PLAN_FRAME_TOP_Y: f32 = 117.0;

/// Whether `w` belongs to the planning page's left panel (tabs, team buttons, orders/recon/roster)
fn is_plan_left_widget(w: &Widget) -> bool {
    matches!(w.panel.as_deref(), Some("orders" | "recon" | "roster")) || (w.kind.is_button() && (12..=18).contains(&w.id))
}

/// The setting that keeps every route, marker and sign in the planning map's 3D view
const ROUTES_3D_CVAR: &str = "plan_3d_routes";

/// The label that shows the selected waypoint's number, and the font it is drawn in
const NUMBER_LABEL: [f32; 4] = [238.0, 362.0, 42.0, 25.0];
const NUMBER_FONT: &str = "IMPACT18";

/// What the map draws of a level: the rooms' floors, the planning levels in the map's order and
/// the mission's zones, each on the first planning level of the room its middle is in
pub fn build_scene(map: &dyn crate::level::Level, layout: &crate::mission::Layout) -> Scene {
    let listed: Vec<_> = map.planning_levels().levels.iter().map(|l| (l.level_number, l.floor_height, l.room_names.clone())).collect();
    let extra_locked: Vec<String> = layout.door_states.iter()
        .filter(|(_, k)| matches!(k, crate::mission::DoorStateKind::Locked | crate::mission::DoorStateKind::Jammed))
        .map(|(n, _)| n.clone())
        .collect();
    let mut scene = Scene::new(crate::map_view::room_plans_with_locks(map, &extra_locked), &listed);
    // Every zone of the mission is a map zone. Each is drawn on the first planning level of the floor under its
    // centre (the floor a point stands on, highest of the rooms that hold it), or on none when no floor is there
    let sht = map.planed_graph();
    let level_of = |z: &crate::mission::Zone| -> Option<usize> {
        let (room, area) = sht.as_ref()?.area_of(z.center())?;
        let key = *sht.as_ref()?.rooms[room].areas[area].levels.first()?;
        scene.levels.iter().position(|l| l.key == key)
    };
    let zone = |z: &crate::mission::Zone| plan_map::Zone { level: level_of(z), min: [z.min[0], z.min[2]], max: [z.max[0], z.max[2]] };
    let insertions: Vec<_> = layout.insertions.iter().map(zone).collect();
    let extraction = layout.extraction.as_ref().map(zone);
    scene.not_in_3d = map.rooms().rooms.iter().flat_map(|r| {
        let at = scene.rooms.iter().position(|p| p.name == r.section_name);
        r.unknown_list.iter().filter_map(move |&n| Some((at?, f32::from_bits(n))))
    }).collect();
    scene.first_insertion = insertions.first().cloned();
    scene.insertions = insertions;
    scene.extraction = extraction;
    scene
}


/// Everything of a mission's planning map that is read from files: plain data, so a thread can
/// read it for a page that must not wait
pub struct PlanParts {
    pub info: plan_map::MapInfo,
    pub sizes: Option<[f32; 6]>,
    pub layout: crate::mission::Layout,
    pub mission_teams: Vec<crate::mission::Team>,
    pub mtd: crate::mission::MissionText,
    pub scene: Scene,
    /// The level, none when it does not read
    pub level: Option<crate::map::Map>,
    pub map_path: Option<std::path::PathBuf>,
    pub map_num: String,
    pub marks: plan_map::Marks,
    /// The mission's objects with their models, for the 3D view
    pub object_models: Vec<plan_map::PlanObject>,
    /// The mission's victory conditions (empty when they do not read: the game says so at the start)
    pub conditions: crate::objectives::VicCond,
}

/// The level's file for a plan on `dir`/`map_file`. A plan may name a level the game does not have, as one plan shared by a
/// mission's times of day does: then it is the level the mission itself is played on (`definition`, its file's text)
fn plan_level(dp: &crate::datapath::DataPath, definition: Option<&str>, dir: &str, map_file: &str) -> Option<std::path::PathBuf> {
    dp.find(&format!("map/{dir}/{map_file}")).or_else(|| {
        let (map_file, dir) = definition.and_then(crate::mission::level_named)?;
        dp.find(&format!("map/{dir}/{map_file}"))
    })
}

/// Read the planning map of `mission` on the level `dir`/`map_file`
pub fn read_plan_parts(dp: &crate::datapath::DataPath, mission: &str, difficulty: crate::mission::Difficulty, dir: &str, map_file: &str) -> PlanParts {
    // The mission's file, searched across the active mods and data/
    let mission_file = crate::mission::named_over(&crate::mission::mission_dirs(&dp.roots), mission, difficulty)
        .or_else(|| crate::mission::named(mission, difficulty));
    let def_file = mission_file.as_deref().and_then(crate::mission::definition);
    // The mission's definition file (the .mis or .hrc the difficulty file belongs to) holds
    // the "Plan map info"
    let text = def_file.as_deref()
        .and_then(|p| std::fs::read(p).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned());
    let info = text.as_deref().and_then(plan_map::parse_info).unwrap_or_default();
    let sizes = text.as_deref().and_then(plan_map::parse_sizes);
    // The zones and objective objects are in the difficulty file's own lines, or else in the definition's
    let layout = mission_file.as_deref().map(|f| {
        let mut own = crate::mission::layout(f);
        if let Some(d) = def_file.as_deref().filter(|d| *d != f) {
            let need_zones = own.insertions.is_empty() && own.extraction.is_none();
            let need_objects = own.objects.is_empty();
            let need_landmarks = own.landmarks.is_empty();
            let need_vehicles = own.vehicles.is_empty();
            if need_zones || need_objects || need_landmarks || need_vehicles {
                let def = crate::mission::layout(d);
                if need_zones {
                    own.insertions = def.insertions;
                    own.insertion = def.insertion;
                    own.extraction = def.extraction;
                    own.extraction_required = def.extraction_required;
                }
                if need_objects {
                    own.objects = def.objects;
                }
                if need_landmarks {
                    own.landmarks = def.landmarks;
                }
                if need_vehicles {
                    own.vehicles = def.vehicles;
                }
            }
        }
        own
    }).unwrap_or_default();
    // The objects' models: each object file (`data/actor`) names the one drawn before the objective is done
    let object_models = mission_file.as_deref().into_iter().chain(def_file.as_deref()).find_map(|path| {
        let text = crate::gamedata::read(path).ok()?;
        let objects = crate::gadget::parse_objects(&String::from_utf8_lossy(&text));
        (!objects.is_empty()).then(|| objects.into_iter().map(|o| {
            let model = crate::mission::beside(path, "actor", &o.model).and_then(|p| std::fs::read(p).ok()).and_then(|b| crate::mso::read(&b).ok())
                .map(|m| m.model_before).filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("none"));
            plan_map::PlanObject { model, at: o.pos, turn: o.turn }
        }).collect::<Vec<_>>())
    }).unwrap_or_default();
    let mission_teams = mission_file.as_deref().and_then(|f| crate::mission::read(f).ok()).unwrap_or_default();
    let mtd = {
        let eligible = def_file.as_deref().or(mission_file.as_deref()).is_some_and(crate::mission::mtd_eligible);
        if eligible {
            let candidates = [
                mission_file.as_deref().and_then(|p| p.file_stem()).and_then(|s| s.to_str()),
                def_file.as_deref().and_then(|p| p.file_stem()).and_then(|s| s.to_str()),
            ];
            candidates.into_iter().flatten().find_map(|stem| {
                let path = crate::langpath::find_with(&format!("text/mission/english/{stem}.mtd"), |r| dp.find(r))?;
                let bytes = std::fs::read(path).ok()?;
                Some(crate::mission::parse_mtd(&String::from_utf8_lossy(&bytes)))
            }).unwrap_or_default()
        } else {
            Default::default()
        }
    };
    let built = plan_level(dp, text.as_deref(), dir, map_file).and_then(|path| {
        let map = crate::map::read(&path).inspect_err(|e| eprintln!("the plan map could not read the level: {e:#}")).ok()?;
        let scene = build_scene(&map, &layout);
        Some((scene, map, path))
    });
    let (scene, level, map_path) = built.map_or((Scene::default(), None, None), |(s, m, p)| (s, Some(m), Some(p)));
    let mut marks = plan_map::Marks::default();
    let model = |name: &str| -> plan_map::MarkModel {
        dp.find(&format!("model/{name}")).and_then(|p| crate::map::read_model(&p).inspect_err(|e| eprintln!("{name}: the plan map's marker could not be read: {e:#}")).ok())
            .map(|m| plan_map::mark_model(&m)).unwrap_or_default()
    };
    marks.link = model(plan_map::LINK_MODEL);
    marks.arcs = plan_map::ARC_MODELS.map(model);
    marks.focus = model(plan_map::FOCUS_MODEL);
    marks.breach_icon = model(plan_map::BREACH_ICON_MODEL);
    marks.flash_icon = model(plan_map::FLASH_ICON_MODEL);
    marks.frag_icon = model(plan_map::FRAG_ICON_MODEL);
    marks.icons = plan_map::ICON_MODELS.map(|name| dp.find(&format!("model/{name}"))
        .and_then(|p| crate::map::read_model(&p).inspect_err(|e| eprintln!("{name}: the plan map's icon could not be read: {e:#}")).ok())
        .map(|m| plan_map::icon_model(&m)).unwrap_or_default());
    for (t, team) in plan_map::TEAM_WORD.iter().enumerate() {
        for (k, kind) in plan_map::WAYPOINT_KIND.iter().enumerate() {
            marks.waypoint[t][k] = model(&format!("{team}_{kind}.qob"));
        }
    }
    marks.recon_ter = plan_map::RECON_TER_MODELS.map(model);
    marks.recon_hos = plan_map::RECON_HOS_MODELS.map(model);
    marks.recon_lm = plan_map::RECON_LM_MODELS.map(model);
    marks.vehicle = plan_map::VEHICLE_MODELS.map(model);
    let conditions = mission_file.as_deref().and_then(|f| crate::mission::conditions(f).ok()).unwrap_or_default();
    PlanParts { conditions, info, sizes, layout, mission_teams, mtd, scene, level, map_path, map_num: dir.to_string(), marks, object_models }
}

impl PlanParts {
    /// The map as the planning screen holds it, over the level read
    pub fn into_map(self) -> PlanMap {
        let mut map = PlanMap::new(&self.info, self.scene);
        let level: Option<std::sync::Arc<dyn crate::level::Level>> = self.level.map(|l| std::sync::Arc::new(l) as _);
        if let Some(l) = level.as_ref() {
            map.doorways = super::plan_doorway::doorways(l.as_ref(), &crate::door::doors(l.as_ref()));
            map.sht = l.planed_graph().map(std::sync::Arc::new);
        }
        map.level = level;
        map.map_num = self.map_num;
        map.map_path = self.map_path;
        map.marks = self.marks;
        map.recon_groups = plan_map::build_recon_groups(&self.mission_teams, &self.layout, &self.mtd);
        map.sizes = self.sizes;
        map.object_models = self.object_models;
        map.objects = self.layout.objects.iter().map(|o| (super::plan_orders::object_type(&o.action), o.name.clone(), o.at)).collect();
        map
    }
}

/// A team's route as the map draws it: where it starts, then the plan's moves in order, those the
/// planner shows as waypoints (flag 0) marked
pub fn route_of(plan: &Plan, team: usize) -> Route {
    let Some(t) = plan.teams.iter().find(|t| t.number as usize == team) else { return Route::default() };
    let chain = crate::plan::edit::chain(t);
    let points = chain.iter().map(|p| (p.at, !p.route)).collect();
    let marks = chain.iter().map(|p| (p.code >= 0, !matches!(p.action, crate::plan::write::Action::Go))).collect();
    use crate::plan::write::Action;
    let posts = chain.iter().map(|p| match p.action {
        Action::Snipe => Some((0, p.aim)),
        Action::Cover => Some((1, p.aim)),
        Action::Defend => Some((2, p.at)),
        _ => None,
    }).collect();
    let room_actions = chain.iter().map(|p| match p.action {
        Action::BreachDoor => Some(plan_map::RoomAction::Breach),
        Action::Grenade(crate::plan::Grenade::Flashbang) => Some(plan_map::RoomAction::Flash),
        Action::Grenade(crate::plan::Grenade::FragGrenade) => Some(plan_map::RoomAction::Frag),
        Action::Object(..) => Some(plan_map::RoomAction::Object),
        _ => None,
    }).collect();
    Route { start: t.starts.first().map(|s| s.0), points, marks, posts, room_actions }
}

/// The plan page's next: every team with an operative on it has a plan with at least one point
/// (a waypoint); else the page's status prompt opens
pub fn plan_next(plan: &Plan) -> bool {
    (0..4i32).filter(|t| plan.members.iter().any(|m| m.team == *t)).all(|t| route_of(plan, t as usize).points.iter().any(|(_, waypoint)| *waypoint))
}

/// The record the forward button goes to from `at`: the next waypoint, else the chain's last record
/// (route records are passed over); none at the end
fn step_forward(records: &[([f32; 3], bool)], at: usize) -> Option<usize> {
    let last = records.len().checked_sub(1)?;
    if at >= last {
        return None;
    }
    Some(records.iter().enumerate().skip(at + 1).find(|(_, (_, w))| *w).map_or(last, |(i, _)| i))
}

/// The record the back button goes to from `at`: the previous waypoint, else the chain's first
/// record; none at the start
fn step_back(records: &[([f32; 3], bool)], at: usize) -> Option<usize> {
    if at == 0 || at >= records.len() {
        return None;
    }
    Some((0..at).rev().find(|&i| records[i].1).unwrap_or(0))
}

/// The held flag of a key the map's controls use
/// The held part a planning key's row moves, by the row's place
fn held_key(k: &mut Held, row: Option<u8>) -> Option<&mut bool> {
    match row? {
        0 => Some(&mut k.turn_left),
        1 => Some(&mut k.turn_right),
        2 => Some(&mut k.forward),
        3 => Some(&mut k.back),
        4 => Some(&mut k.left),
        5 => Some(&mut k.right),
        6 => Some(&mut k.zoom_in),
        7 => Some(&mut k.zoom_out),
        10 => Some(&mut k.tilt_up),
        11 => Some(&mut k.tilt_down),
        _ => None,
    }
}

// The rows that act once
const FLOOR_UP: u8 = 8;
const FLOOR_DOWN: u8 = 9;
const VIEW_3D: u8 = 12;
const DELETE_POINT: u8 = 13;

impl Shell {
    fn plan_map_screen(&self) -> bool {
        self.screen == "planning_plan" && self.options.is_none()
    }

    /// Horizontal shift of the left panel when command 3 puts it on the right
    pub(super) fn plan_left_dx(&self) -> i32 {
        if self.plan_big { PLAN_LEFT_SHIFT_X } else { 0 }
    }

    /// (dx, dy) shift of the map controls when command 3 moves them left and/or to the top
    fn plan_controls_shift(&self) -> (i32, i32) {
        (if self.plan_big { PLAN_CONTROLS_SHIFT_X } else { 0 }, if self.plan_controls_top { PLAN_CONTROLS_SHIFT_Y } else { 0 })
    }

    /// Shift the placed planning widgets by the given deltas
    fn shift_plan_widgets(&mut self, left_dx: i32, ctrl_dx: i32, ctrl_dy: i32) {
        for w in &mut self.placed {
            if is_plan_left_widget(w) {
                w.x += left_dx;
            } else if w.panel.as_deref() == Some("map_controls") {
                w.x += ctrl_dx;
                w.y += ctrl_dy;
            }
        }
    }

    /// Apply the current command-3 panel shifts to freshly placed `planning_plan` widgets
    pub(super) fn apply_plan_view_shift(&mut self) {
        let left_dx = self.plan_left_dx();
        let (ctrl_dx, ctrl_dy) = self.plan_controls_shift();
        if left_dx != 0 || ctrl_dx != 0 || ctrl_dy != 0 {
            self.shift_plan_widgets(left_dx, ctrl_dx, ctrl_dy);
        }
    }

    /// Whether the left panel's and the map controls' widgets show: commands 4 and 5 turn them off
    pub(super) fn plan_map_shown(&self, w: &Widget) -> bool {
        if self.screen != "planning_plan" || self.options.is_some() {
            return true;
        }
        if is_plan_left_widget(w) && !self.plan_left {
            return false;
        }
        !(w.panel.as_deref() == Some("map_controls") && !self.plan_controls)
    }

    /// The map frame on the grid: expands left when the left panel is hidden or shifted right,
    /// starts at y = 117 when the map controls sit at the top, and expands down when controls are off
    pub(super) fn plan_map_frame(&self) -> [f32; 4] {
        let x = if !self.plan_left || self.plan_big { 23.0 } else { plan_map::FRAME[0] };
        let w = if self.plan_left { plan_map::FRAME[2] } else { 594.0 };
        let y = if self.plan_controls && self.plan_controls_top { PLAN_FRAME_TOP_Y } else { plan_map::FRAME[1] };
        let h = if self.plan_controls { plan_map::FRAME[3] } else { 354.0 };
        [x, y, w, h]
    }

    /// The latched buttons of the page: the view toggles, the selected team's, the teams'
    /// displays, the 3D view's
    pub(super) fn plan_map_toggled(&self, w: &Widget) -> Option<bool> {
        if self.screen != "planning_plan" || w.kind != Kind::Button {
            return None;
        }
        let map = self.plan_map.as_ref();
        match w.id {
            3 => Some(!self.plan_big),
            4 => Some(self.plan_left),
            5 => Some(self.plan_controls),
            12..=15 => Some(self.plan_team == (w.id - 12) as usize),
            59..=62 => Some(map.is_none_or(|m| m.display[(w.id - 59) as usize])),
            81 => Some(map.is_some_and(|m| m.camera.want_3d)),
            _ => None,
        }
    }

    /// Read the map from the plan's level the first time it is wanted. A level that does not read
    /// leaves the map empty.
    pub(super) fn ensure_plan_map(&mut self) {
        if self.plan_map.is_some() || self.plan_map_tried {
            return;
        }
        self.plan_map_tried = true;
        let Some(planner) = self.planner.as_ref() else { return };
        let plan = &planner.plan;
        let parts = read_plan_parts(&self.assets.dp, &planner.mission, planner.difficulty, &plan.dir, &plan.map);
        // The game's planning map puts each team's sign at one of its places, drawn when the planning opened
        let (teams, layout, mtd) = (parts.mission_teams.clone(), parts.layout.clone(), parts.mtd.clone());
        let mut map = parts.into_map();
        let sht = map.sht.clone();
        map.recon_groups = plan_map::build_recon_groups_drawn(&teams, &layout, &mtd, self.plan_recon_seed, |p| sht.as_ref().is_none_or(|s| s.area_of(p).is_some()));
        map.recon_shown = [self.plan_recon_on[0], self.plan_recon_on[1], self.plan_recon_on[2]];
        self.plan_map = Some(map);
        self.plan_select_after_load();
    }

    /// What the map holds selected when the plan has just been read (the map made, or a LOAD):
    /// BLUE is the team, shown, and its last record (a route record too) is selected and centred
    /// on, whatever the left panel shows. The other teams have nothing remembered. A BLUE with no
    /// record leaves nothing selected, and the step controls do nothing until a team button is
    /// pressed.
    pub(super) fn plan_select_after_load(&mut self) {
        self.plan_team = 0;
        let last = self.planner.as_ref().and_then(|p| route_of(&p.plan, 0).points.len().checked_sub(1));
        let Some(map) = self.plan_map.as_mut() else { return };
        map.level_pick.clear();
        map.selected = [None; 4];
        map.remembered = [None; 4];
        map.display[0] = true;
        map.select_keeping(0, last);
        self.plan_glide_to_selection(0);
    }

    /// The view glides to the team's selected record on its level, except the team's first record
    /// (with nothing selected it goes to the first insertion zone)
    fn plan_glide_to_selection(&mut self, team: usize) {
        let points: Vec<[f32; 3]> = self.planner.as_ref().map(|p| route_of(&p.plan, team).points.iter().map(|(p, _)| *p).collect()).unwrap_or_default();
        let Some(map) = self.plan_map.as_mut() else { return };
        let Some(i) = map.selected[team].filter(|i| *i < points.len()) else {
            return map.goto_zone();
        };
        if i != 0 {
            if let Some(level) = map.level_of(points[i]) {
                map.goto([points[i][0], points[i][2]], level);
            }
        }
    }

    /// A team's button, and the page's open with its left panel showing: the team's markers show;
    /// another team's selection is the one remembered for it, else its last record (and that is
    /// remembered); the team that is already the page's keeps its selection. The view glides to
    /// the selection.
    pub(super) fn plan_view_team(&mut self, team: usize) {
        let same = team == self.plan_team;
        self.plan_team = team;
        let len = self.planner.as_ref().map_or(0, |p| route_of(&p.plan, team).points.len());
        let Some(map) = self.plan_map.as_mut() else { return };
        map.display[team] = true;
        if !same {
            let pick = map.remembered[team].filter(|i| *i < len).or(len.checked_sub(1));
            map.remembered[team] = pick;
            map.selected = [None; 4];
            map.selected[team] = pick;
        }
        map.selected[team] = map.selected[team].filter(|i| *i < len);
        let sel = map.selected[team];
        map.select_keeping(team, sel);
        self.plan_glide_to_selection(team);
    }

    /// The PLAN page is opened: the map forgets every remembered selection (the current one is
    /// kept), the page's team button is pressed when the left panel is open, and only the first
    /// open of a planning session selects the team's first waypoint and centres on it
    pub(super) fn plan_page_opened(&mut self) {
        let first = std::mem::take(&mut self.plan_first_open);
        if self.planner.is_none() {
            return;
        }
        self.ensure_plan_map();
        let team = self.plan_team;
        let Some(map) = self.plan_map.as_mut() else { return };
        map.remembered = [None; 4];
        for (t, s) in map.selected.iter_mut().enumerate() {
            if t != team {
                *s = None;
            }
        }
        if self.plan_left {
            self.plan_view_team(team);
        }
        if first {
            self.plan_map_first();
        }
    }

    /// The first button: the team's first waypoint is selected and centred (the chain's first
    /// record when it has none; nothing without a selection)
    fn plan_map_first(&mut self) {
        let team = self.plan_team;
        let points = self.planner.as_ref().map(|p| route_of(&p.plan, team).points).unwrap_or_default();
        let Some(map) = self.plan_map.as_mut() else { return };
        if map.selected[team].is_none() {
            return;
        }
        map.select(team, Some(points.iter().position(|(_, w)| *w).unwrap_or(0)));
        self.plan_map_centre(team);
    }

    /// The frame of the floor button's picture on the map controls
    pub(super) fn plan_floor_frame(&self, w: &Widget) -> Option<u32> {
        (self.screen == "planning_plan" && w.rule.as_deref() == Some("map_level")).then(|| self.plan_map.as_ref().map_or(0, |m| m.floor_frame()))
    }


    /// The held map button, if one is: the one the mouse's press holds down until its release
    /// (wherever the pointer has gone), or the one confirm holds
    fn held_id(&self) -> Option<i64> {
        self.mouse_hold.or(self.pad_hold).filter(|id| HELD_IDS.contains(id))
    }

    /// One frame: the camera follows the held button, and playback steps forward every second
    pub(super) fn plan_map_tick(&mut self, dt: f32) {
        self.plan_map_tick_at(dt, std::time::Instant::now());
    }

    /// `plan_map_tick` at a given wall-clock time
    pub(super) fn plan_map_tick_at(&mut self, dt: f32, now: std::time::Instant) {
        // The map moves only while it is painted: not under the delete-all question
        if !self.plan_map_screen() || self.plan_map_hidden() {
            return;
        }
        self.ensure_plan_map();
        let held = self.held_id().filter(|_| self.plan_controls);
        let keys = self.plan_keys;
        let team = self.plan_team;
        let records: Vec<([f32; 3], bool)> = self.planner.as_ref().map(|p| route_of(&p.plan, team).points).unwrap_or_default();
        let Some(map) = self.plan_map.as_mut() else { return };
        map.blink_team = team;
        map.blink_tick(now);
        let by_button = match held {
            Some(70) => Held { turn_left: true, ..Held::default() },
            Some(71) => Held { turn_right: true, ..Held::default() },
            Some(72) => Held { forward: true, ..Held::default() },
            Some(73) => Held { back: true, ..Held::default() },
            Some(74) => Held { left: true, ..Held::default() },
            Some(75) => Held { right: true, ..Held::default() },
            Some(77) => Held { zoom_in: true, ..Held::default() },
            Some(78) => Held { zoom_out: true, ..Held::default() },
            _ => Held::default(),
        };
        // A held key does what its button does
        map.held = Held {
            zoom_in: by_button.zoom_in || keys.zoom_in,
            zoom_out: by_button.zoom_out || keys.zoom_out,
            forward: by_button.forward || keys.forward,
            back: by_button.back || keys.back,
            left: by_button.left || keys.left,
            right: by_button.right || keys.right,
            turn_left: by_button.turn_left || keys.turn_left,
            turn_right: by_button.turn_right || keys.turn_right,
            tilt_up: by_button.tilt_up || keys.tilt_up,
            tilt_down: by_button.tilt_down || keys.tilt_down,
        };
        if map.playing {
            map.play_timer -= dt;
            if map.play_timer <= 0.0 {
                map.play_timer = plan_map::PLAY_STEP;
                // Play goes on from the selection as the forward button does, any record list
                // (a team with nothing selected starts at its first record); it stops where no record follows
                let next = match map.selected[team] {
                    Some(s) => step_forward(&records, s),
                    None => (!records.is_empty()).then_some(0),
                };
                if let Some(n) = next {
                    map.select(team, Some(n));
                    let p = records[n].0;
                    if let Some(level) = map.level_of(p) {
                        map.goto([p[0], p[2]], level);
                    } else {
                        map.camera.glide_to(p);
                    }
                }
                if next.is_none() || next.is_some_and(|n| n + 1 >= records.len()) {
                    map.playing = false;
                }
            }
        }
        map.tick(dt);
    }

    /// A key on the PLAN page, as the original's key map's map controls have it: Q and E rotate the
    /// map (as the left and right spin buttons), W S A D move it, ] and [ zoom, = and - tilt, all
    /// while held; Up and Down change the floor when pressed; V switches the 3D view and Delete
    /// deletes the selected waypoint when let go. True when the key was the map's
    pub fn plan_map_key(&mut self, input: crate::binds::Input, down: bool) -> bool {
        let row = self.keys.plan.iter().find(|(k, _)| *k == input).map(|(_, n)| *n);
        if !self.plan_map_screen() || self.typing() || self.prompt.is_some() || self.choice.is_some() || self.plan_win.is_some() {
            // A key let go while another page or window has the keys is let go for the map too
            // (a fix of a defect of the original, which kept such a key held until it was pressed
            // and let go on the map again)
            if !down {
                if let Some(h) = held_key(&mut self.plan_keys, row) {
                    *h = false;
                }
            }
            return false;
        }
        self.ensure_plan_map();
        let held = held_key(&mut self.plan_keys, row);
        if let Some(h) = held {
            *h = down;
            // The key going down or up stops play, as the setters of pan, zoom, rotate and tilt do
            if let Some(m) = self.plan_map.as_mut() {
                m.playing = false;
            }
            return true;
        }
        match (row, down) {
            (Some(FLOOR_UP | FLOOR_DOWN), true) => {
                if let Some(m) = self.plan_map.as_mut() {
                    m.playing = false;
                    m.change_floor(row == Some(FLOOR_UP));
                }
            }
            (Some(VIEW_3D), false) => {
                if let Some(m) = self.plan_map.as_mut() {
                    let on = !m.camera.want_3d;
                    m.camera.set_3d(on);
                }
            }
            (Some(DELETE_POINT), false) => {
                if let Some(m) = self.plan_map.as_mut() {
                    m.playing = false;
                }
                self.plan_map_delete()
            }
            (Some(FLOOR_UP | FLOOR_DOWN | VIEW_3D | DELETE_POINT), _) => {}
            _ => return false,
        }
        true
    }

    /// A press on one of the map buttons that act on the press (ids 70-78, the centre button
    /// among them): play stops, and the centre button centres. The held ones go on moving the
    /// camera until they are let go. True when the button was one of them.
    pub(super) fn plan_map_button_down(&mut self, id: i64) -> bool {
        if !self.plan_map_screen() || !(70..=78).contains(&id) {
            return false;
        }
        self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
        if let Some(m) = self.plan_map.as_mut() {
            m.playing = false;
        }
        // The mouse's press holds the button until its release, wherever the pointer goes
        if self.pad_hold != Some(id) {
            self.mouse_hold = Some(id);
        }
        if id == 76 {
            self.plan_map_action(76);
        }
        true
    }

    /// Confirm on a map button of the press kind is a press: it is held down until the key or the
    /// pad button is let go, as the mouse's button is held
    pub(super) fn plan_map_hold_start(&mut self) -> bool {
        let Some(w) = self.plan_map_screen().then(|| self.focus.and_then(|f| self.widgets().get(f))).flatten() else { return false };
        let id = w.id;
        if !w.kind.is_button() || !(70..=78).contains(&id) {
            return false;
        }
        self.pad_hold = Some(id);
        self.mouse_hold = None;
        self.plan_map_button_down(id)
    }

    /// The mouse's release of a map button that acts on the press: nothing more happens
    pub(super) fn plan_map_press_kind(&self, i: usize) -> bool {
        self.plan_map_screen() && self.widgets().get(i).is_some_and(|w| w.kind.is_button() && (70..=78).contains(&w.id))
    }

    /// An input let go: the mouse's button, or a confirm key or pad button
    pub fn key_up(&mut self, input: crate::binds::Input) {
        use crate::binds::Input as I;
        match input {
            I::Mouse1 => self.release(),
            I::Space | I::PadA | I::Enter | I::KpEnter => {
                self.return_down = false;
                self.confirm_up();
            }
            _ => {}
        }
    }

    /// Confirm let go
    pub fn confirm_up(&mut self) {
        // Letting go of a held map button stops play
        if self.pad_hold.take().is_some() {
            if let Some(m) = self.plan_map.as_mut() {
                m.playing = false;
            }
        }
    }

    /// The mouse's release of a held map button: it lets go and play stops, wherever the pointer is
    pub(super) fn plan_map_mouse_up(&mut self) {
        self.mouse_hold = None;
        if let Some(m) = self.plan_map.as_mut() {
            m.playing = false;
        }
    }

    /// The command of a map button of the page (the three bottom-left ones, the team buttons, the
    /// map controls), by the button's id
    pub(super) fn plan_map_action(&mut self, id: i64) {
        self.ensure_plan_map();
        let team = self.plan_team;
        match id {
            // Switch between map views: flips left panel (+439 x) and map controls (-161 x, -280 y); does not change camera
            3 => {
                let (old_l, (old_cx, old_cy)) = (self.plan_left_dx(), self.plan_controls_shift());
                self.plan_big = !self.plan_big;
                self.plan_controls_top = !self.plan_controls_top;
                let (new_l, (new_cx, new_cy)) = (self.plan_left_dx(), self.plan_controls_shift());
                self.shift_plan_widgets(new_l - old_l, new_cx - old_cx, new_cy - old_cy);
            }
            4 => {
                self.plan_left = !self.plan_left;
                if !self.plan_left {
                    self.plan_roster_focus = None;
                }
            }
            5 => self.plan_controls = !self.plan_controls,
            68 => {
                if let Some(m) = self.plan_map.as_mut() {
                    m.playing = false;
                }
                return self.plan_map_delete();
            }
            69 => {
                if let Some(m) = self.plan_map.as_mut() {
                    m.playing = false;
                }
                return self.plan_map_delete_all();
            }
            // A team button does not stop play
            12..=15 => {
                let t = (id - 12) as usize;
                self.plan_roster_focus = None;
                if let Some(m) = self.plan_map.as_mut() {
                    m.display[t] = true;
                }
                self.plan_view_team(t);
                return;
            }
            _ => {}
        }
        let route = self.planner.as_ref().map(|p| route_of(&p.plan, team)).unwrap_or_default();
        let records = route.points;
        let Some(map) = self.plan_map.as_mut() else { return };
        let centre = |map: &mut PlanMap| {
            if let Some(p) = map.selected[team].and_then(|s| records.get(s)).map(|r| r.0) {
                if let Some(level) = map.level_of(p) {
                    map.goto([p[0], p[2]], level);
                } else {
                    map.camera.glide_to(p);
                }
            }
        };
        if (59..=81).contains(&id) && id != 65 {
            map.playing = false;
        }
        match id {
            59..=62 => map.display[(id - 59) as usize] ^= true,
            // First, back, forward and last need a selection
            63 => {
                if map.selected[team].is_some() && !records.is_empty() {
                    map.select(team, Some(records.iter().position(|(_, w)| *w).unwrap_or(0)));
                    centre(map);
                }
            }
            64 => {
                if let Some(n) = map.selected[team].and_then(|s| step_back(&records, s)) {
                    map.select(team, Some(n));
                    centre(map);
                }
            }
            65 => {
                if map.playing {
                    map.playing = false;
                } else if !records.is_empty() {
                    map.playing = true;
                    map.play_timer = 0.0;
                }
            }
            66 => {
                let next = map.selected[team].and_then(|s| step_forward(&records, s));
                if let Some(n) = next {
                    map.select(team, Some(n));
                    centre(map);
                }
            }
            67 => {
                if map.selected[team].is_some() {
                    map.select(team, records.len().checked_sub(1));
                    centre(map);
                }
            }
            // Centre on the selected waypoint, switching to its room's top level (on the press)
            76 => centre(map),
            // The held buttons act while they are down (`plan_map_button_down`)
            77 | 78 | 70..=75 => {}
            79 => map.change_floor(true),
            80 => map.change_floor(false),
            81 => {
                let on = !map.camera.want_3d;
                map.camera.set_3d(on);
            }
            _ => {}
        }
    }

    /// The map in its frame
    pub(super) fn draw_plan_map(&self, out: &mut Vec<Draw>) {
        if self.plan_map_hidden() {
            return;
        }
        let frame = self.plan_map_frame();
        let Some(map) = self.plan_map.as_ref() else {
            out.push(Draw::Fill { rect: frame, colour: self.tables.colour(Some("RSC_PMAP_BACKGROUND")) });
            return;
        };
        let mut routes: [Route; 4] = Default::default();
        if let Some(p) = self.planner.as_ref() {
            for (k, r) in routes.iter_mut().enumerate() {
                *r = route_of(&p.plan, k);
            }
        }
        // The pad or the keys are on the map: show the point their buttons act on
        let point = self.plan_map_focus && self.focus.is_none() && self.steered && self.plan_edit_open();
        let every_route = matches!(self.cvars.get(ROUTES_3D_CVAR), Some(super::Cvar::Bool(true)));
        out.extend(map.draws_pointing(frame, &routes, self.plan_team, &self.tables, point, every_route));
    }

    /// The selected waypoint's number in its box on the map controls, over their artwork
    pub(super) fn draw_plan_number(&self, out: &mut Vec<Draw>) {
        if self.plan_map_hidden() || !self.plan_controls {
            return;
        }
        let Some(n) = self.plan_map.as_ref().and_then(|m| m.selected[self.plan_team]) else { return };
        let points = self.planner.as_ref().map(|p| route_of(&p.plan, self.plan_team).points).unwrap_or_default();
        if n >= points.len() {
            return;
        }
        let text = selected_number(&points, n).to_string();
        let (dx, dy) = self.plan_controls_shift();
        let w = self.assets.text_width(NUMBER_FONT, Some(1), &text);
        let h = self.assets.text_height(NUMBER_FONT);
        let x = NUMBER_LABEL[0] + dx as f32 + ((NUMBER_LABEL[2] - w) / 2.0).round();
        let y = NUMBER_LABEL[1] + dy as f32 + ((NUMBER_LABEL[3] - h) / 2.0).round();
        self.text(out, NUMBER_FONT, Some(1), &text, x, y, self.tables.colour(Some("RSC_PMAP_WAYPOINT_TEXT")));
    }

    /// A restored state's `view=distance,yaw,pitch,3d` (degrees; 3d is 0 or 1): the camera as set
    pub(super) fn plan_map_view(&mut self, v: &str) {
        self.ensure_plan_map();
        let n: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
        let Some(map) = self.plan_map.as_mut() else { return };
        let c = &mut map.camera;
        if let Some(d) = n.first() {
            c.distance = d.clamp(c.min, c.max);
        }
        if let Some(y) = n.get(1) {
            c.yaw = y.to_radians().rem_euclid(std::f32::consts::TAU);
        }
        if let Some(p) = n.get(2) {
            c.pitch = p.to_radians().clamp(plan_map::PITCH_MIN, plan_map::PITCH_MAX);
        }
        if n.get(3).is_some_and(|x| *x != 0.0) {
            c.set_3d(true);
            c.height_scale = plan_map::SOLID_SCALE;
        }
    }
}

/// The number the map controls show for the selected record `n` of a team's plan: the waypoint records from it back
/// to the chain's first record, that first one not counted, plus one. A selected route point shows the number of the
/// waypoint before it, and the first record shows 1 whatever it is
pub fn selected_number(points: &[([f32; 3], bool)], n: usize) -> usize {
    points.iter().take(n + 1).skip(1).filter(|(_, w)| *w).count() + 1
}

#[cfg(test)]
mod tests {
    // The waypoint number on the map controls: the waypoint records from the selection back to the chain's head,
    // the head not counted, plus one; a selected route point shows the number of the waypoint before it
    #[test]
    fn the_waypoint_number_counts_the_waypoints_back_to_the_head_plus_one() {
        let p = |w: bool| ([0.0; 3], w);
        // waypoint, route, route, waypoint, route
        let pts = [p(true), p(false), p(false), p(true), p(false)];
        assert_eq!(super::selected_number(&pts, 0), 1);
        assert_eq!(super::selected_number(&pts, 1), 1, "a route point after waypoint 1");
        assert_eq!(super::selected_number(&pts, 3), 2);
        assert_eq!(super::selected_number(&pts, 4), 2);
        // A team whose head is a route point: the head shows 1, the first waypoint after it 2
        let routes_first = [p(false), p(true)];
        assert_eq!(super::selected_number(&routes_first, 0), 1);
        assert_eq!(super::selected_number(&routes_first, 1), 2);
    }

    use super::*;

    #[test]
    fn a_teams_route_is_its_start_then_its_moves_with_the_flag_0_ones_as_waypoints() {
        let plan = crate::plan::parse("a.map\nA\nA.THT\n1\n\"TeamMember0\" \"X\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nMoveTo 4 5 6 1\nWaitFor 0\nMoveTo 7 8 9 0\nEndPlan\n").unwrap();
        let r = route_of(&plan, 0);
        assert_eq!(r.start, Some([1.0, 2.0, 3.0]));
        assert_eq!(r.points, vec![([1.0, 2.0, 3.0], true), ([4.0, 5.0, 6.0], false), ([7.0, 8.0, 9.0], true)]);
        assert_eq!(route_of(&plan, 2), Route::default());
    }

    #[test]
    fn the_plan_page_goes_on_only_when_every_team_with_operatives_has_a_point() {
        let mut plan = crate::plan::parse("a.map\nA\nA.THT\n1\n\"TeamMember0\" \"X\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap();
        plan.members[0].team = 0;
        assert!(plan_next(&plan));
        // A second operative on team 2 (GREEN), which has no plan: the page does not go on
        let mut second = plan.members[0].clone();
        second.team = 2;
        plan.members.push(second);
        assert!(!plan_next(&plan));
        // Off every team again: only the teams with operatives count
        plan.members[1].team = -1;
        assert!(plan_next(&plan));
    }

    #[test]
    fn a_plan_that_names_a_missing_level_shows_the_missions_own() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("map/fort")).unwrap();
        for f in ["fort_dawn.map", "fort_day.map"] {
            std::fs::write(d.path().join("map/fort").join(f), "").unwrap();
        }
        let dp = crate::datapath::DataPath::from_parts(vec![d.path().to_path_buf()], Vec::new(), d.path().to_path_buf());
        let dawn = "\"fort_dawn.map\"\t// Map Filename\r\n\"fort\"\t// Map Directory\r\n";
        let of = |definition, map| plan_level(&dp, definition, "fort", map).and_then(|p| Some(p.file_name()?.to_str()?.to_string()));
        assert_eq!(of(Some(dawn), "fort.map").as_deref(), Some("fort_dawn.map"));
        assert_eq!(of(Some(dawn), "fort_day.map").as_deref(), Some("fort_day.map"), "a level the plan names and the game has");
        assert_eq!(of(None, "fort.map"), None);
    }

    // CL01: four planning levels in the file's order (1, 2, 3, 4 at 32767 / 33107 / 33336.8 /
    // 33677) listing 12 / 1 / 14 / 15 rooms, the hunt's one insertion zone on level 1
    // Delete All's zone is the mission's first insertion box in its order, on its own level: a first
    // box that no room holds leaves none (the second is not taken for it)
    #[test]
    fn every_zone_the_mission_defines_is_kept_even_without_a_room() {
        let path = std::path::Path::new("data/map/cl01/cl01.map");
        let tht = std::path::Path::new("data/mission/cl01_tht.tht");
        if !path.exists() || !tht.exists() {
            return;
        }
        let map = crate::map::read(path).expect("cl01 loads");
        let mut layout = crate::mission::layout(tht);
        let real = layout.insertions[0];
        // A box far outside the level: no room and no floor under it
        let lost = crate::mission::Zone::new([-9.0e6, 0.0, -9.0e6], [-9.0e6 + 10.0, 0.0, -9.0e6 + 10.0]);
        layout.insertions.insert(0, lost);
        let scene = build_scene(&map, &layout);
        assert_eq!(scene.insertions.len(), 2, "every zone the mission defines is a map zone");
        assert_eq!(scene.insertions[0].level, None, "a zone with no floor under it is drawn on no floor");
        assert_eq!(scene.first_insertion, scene.insertions.first().cloned(), "the first zone stays the mission's first");
        assert_eq!(scene.insertions[1].level, Some(0));
        assert_eq!(scene.insertions[1].centre(), [(real.min[0] + real.max[0]) / 2.0, (real.min[2] + real.max[2]) / 2.0]);
        // The click test takes every zone, on any floor
        assert!(crate::shell::plan_edit_ui::in_a_zone(&scene.insertions, [-9.0e6 + 5.0, 99_999.0, -9.0e6 + 5.0]));
    }

    // Three rooms of the installed levels list a planning level they are kept out of in the 3D view
    #[test]
    fn a_levels_file_names_the_rooms_its_3d_view_leaves_out() {
        for (dir, room, levels) in [("bt03", "102", &[1.0][..]), ("bt05", "900", &[1.0]), ("bt06", "280", &[2.0, 4.0])] {
            let Some(path) = crate::util::find_named(std::path::Path::new("data/map"), dir).and_then(|d| crate::util::find_named(&d, &format!("{dir}.map"))) else { continue };
            let map = crate::map::read(&path).expect("the level loads");
            let scene = build_scene(&map, &crate::mission::Layout::default());
            let mut keys: Vec<f32> = scene.not_in_3d.iter().filter(|(r, k)| scene.rooms[*r].name == room && scene.levels.iter().any(|l| l.key == *k)).map(|(_, k)| *k).collect();
            // (the file may give a level more than once)
            keys.dedup();
            assert_eq!(keys, levels, "{dir}");
        }
    }

    #[test]
    fn cl01_has_its_four_levels_its_rooms_and_its_zone_on_the_first() {
        let path = std::path::Path::new("data/map/cl01/cl01.map");
        let tht = std::path::Path::new("data/mission/cl01_tht.tht");
        if !path.exists() || !tht.exists() {
            return;
        }
        let map = crate::map::read(path).expect("cl01 loads");
        let scene = build_scene(&map, &crate::mission::layout(tht));
        assert_eq!(scene.levels.iter().map(|l| l.key).collect::<Vec<_>>(), [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(scene.levels.iter().map(|l| l.rooms.len()).collect::<Vec<_>>(), [12, 1, 14, 15]);
        assert!((scene.levels[0].height - 32767.0).abs() < 1.0 && (scene.levels[2].height - 33336.8).abs() < 1.0);
        assert_eq!(scene.insertions.len(), 1);
        assert_eq!(scene.insertions[0].level, Some(0));
        // Every room the lists name has outlines on its level
        assert!(scene.levels[0].rooms.iter().any(|&r| scene.rooms[r].floors.iter().any(|f| f.level == 1.0 && !f.walls.is_empty() && !f.tris.is_empty())));
    }
}

/// Counts over the installed game, printed: not a check
#[cfg(test)]
mod measure {
    use super::*;

    /// Rooms that list a planning level in their second list, over every installed level
    #[test]
    #[ignore]
    fn rooms_with_a_second_level_list() {
        let mut maps = Vec::new();
        let mut dirs = vec![std::path::PathBuf::from("data")];
        while let Some(dir) = dirs.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map")) {
                    maps.push(p);
                }
            }
        }
        let (mut read, mut rooms, mut listed, mut shown) = (0, 0, 0, 0);
        // The data holds some levels twice, under names that differ in case only
        let mut seen = std::collections::HashSet::new();
        maps.retain(|p| seen.insert(p.to_string_lossy().to_ascii_lowercase()));
        for path in maps {
            let Ok(map) = crate::map::read(&path) else {
                println!("UNREAD {}", path.display());
                continue;
            };
            read += 1;
            let levels: Vec<f32> = map.planning_levels.levels.iter().map(|l| l.level_number).collect();
            for r in &map.rooms.rooms {
                rooms += 1;
                listed += usize::from(!r.unknown_list.is_empty());
                if r.unknown_list.iter().any(|&n| levels.iter().any(|&k| k == n as f32 || k == f32::from_bits(n))) {
                    shown += 1;
                    println!("SHOWN {} {} {:?} {:?}", path.display(), r.section_name, r.floors, r.unknown_list);
                }
            }
        }
        println!("N1 levels {read} rooms {rooms} with a list {listed} listing a planning level {shown}");
    }

    /// The shipped plans' waypoints whose level changes from the highest floor at or under them to their room's
    #[test]
    #[ignore]
    fn the_shipped_waypoints_that_change_level() {
        let (mut total, mut changed, mut none) = (std::collections::BTreeMap::new(), 0, 0);
        let mut maps: std::collections::BTreeMap<std::path::PathBuf, PlanMap> = Default::default();
        for path in crate::plan::orders::tests::installed() {
            let Ok(plan) = crate::plan::read(&path) else { continue };
            let Some(file) = crate::util::find_named(std::path::Path::new("data/map"), &plan.dir).and_then(|d| crate::util::find_named(&d, &plan.map)) else {
                println!("NOLEVEL {} {}", path.display(), plan.dir);
                continue;
            };
            if !maps.contains_key(&file) {
                let Ok(map) = crate::map::read(&file) else { continue };
                let mut m = PlanMap::new(&Default::default(), build_scene(&map, &Default::default()));
                m.sht = crate::level::Level::planed_graph(&map).map(std::sync::Arc::new);
                maps.insert(file.clone(), m);
            }
            let m = &maps[&file];
            let name = path.file_stem().unwrap().to_string_lossy().to_ascii_lowercase();
            let entry: &mut (usize, usize, usize) = total.entry(name).or_default();
            for team in 0..4 {
                let points = route_of(&plan, team).points;
                for (i, level) in m.record_levels(team, &points).into_iter().enumerate().filter(|(i, _)| points[*i].1) {
                    entry.0 += 1;
                    if level.is_none() {
                        entry.2 += 1;
                        none += 1;
                        println!("NOROOM {} {:?}", path.display(), points[i].0);
                    } else if level != m.level_by_height(points[i].0) {
                        entry.1 += 1;
                        changed += 1;
                        // Which of the two levels' room lists has the room the point stands in
                        let sht = m.sht.as_ref().unwrap();
                        let room = &sht.rooms[sht.area_of(points[i].0).unwrap().0].name;
                        let lists = |l: Option<usize>| l.is_some_and(|l| m.scene.levels[l].rooms.iter().any(|&r| m.scene.rooms[r].name.eq_ignore_ascii_case(room)));
                        println!("LISTED old {} new {}", lists(m.level_by_height(points[i].0)), lists(level));
                    }
                }
            }
        }
        for (name, (n, c, x)) in &total {
            if *c > 0 || *x > 0 {
                println!("D6 {name}: {c} of {n} change, {x} with no room");
            }
        }
        println!("D6 TOTAL plans {} waypoints {} change {changed} no room {none}", total.len(), total.values().map(|v| v.0).sum::<usize>());
    }
}
