//! The PLAN page's ORDERS tab: the selected waypoint's go code, mode, speed and action, shown and
//! set as the original's tab does. Its buttons are toggles in the team's colours with the page's
//! words; mode and speed light one of their group, a go code or an action can be turned off.

use super::layout::{Kind, Widget};
use super::plan_doorway::{nearest, Doorway};
use super::Shell;
use crate::plan::steps::{Grenade, RoeMode, RoeSpeed};
use crate::plan::write::{Action, Point};

/// The page's font for the ORDERS buttons and the bars' titles, and the tabs' font
const FONT: &str = "OCRB10";
const TAB_FONT: &str = "IMPACT12_A";
/// The planning pages' help line: its box and font
const HELP_LINE: [f32; 4] = [25.0, 400.0, 590.0, 15.0];
const HELP_FONT: &str = "DEFAULT";
/// The team letters of the tab and button art, blue, red, green, gold
const TEAM_LETTER: [&str; 4] = ["b", "r", "g", "d"];
/// The bars' title colours by team
const TEAM_TEXT: [&str; 4] = ["RSC_PMAP_BLUE_TEXT", "RSC_PMAP_RED_TEXT", "RSC_PMAP_GREEN_TEXT", "RSC_PMAP_GOLD_TEXT"];
/// Mode buttons 39..42 top to bottom, speed buttons 43..45
const MODES: [RoeMode; 4] = [RoeMode::Engage, RoeMode::SilentEngage, RoeMode::Recon, RoeMode::Escort];
const SPEEDS: [RoeSpeed; 3] = [RoeSpeed::Blitz, RoeSpeed::Normal, RoeSpeed::Cautious];
/// A doorway of its room this close (squared, 3D) to the waypoint offers FLASHBANG ROOM and FRAG
/// ROOM; BREACH DOOR needs one within the second
pub(super) const GRENADE_REACH_SQ: f32 = 125.0 * 125.0;
pub(super) const BREACH_REACH_SQ: f32 = 100.0 * 100.0;

/// The action type of a point, as the tab numbers them (1 FLASHBANG ROOM .. 6 DEFEND), 0 for none.
/// The mission's own actions (7 and up) are not offered yet.
pub fn action_type(a: &Action) -> u8 {
    match a {
        Action::Grenade(Grenade::Flashbang) => 1,
        Action::Grenade(Grenade::FragGrenade) => 2,
        Action::BreachDoor => 3,
        Action::Snipe => 4,
        Action::Cover => 5,
        Action::Defend => 6,
        Action::Go | Action::Object(..) => 0,
    }
}

fn action_of(kind: u8) -> Action {
    match kind {
        1 => Action::Grenade(Grenade::Flashbang),
        2 => Action::Grenade(Grenade::FragGrenade),
        3 => Action::BreachDoor,
        4 => Action::Snipe,
        5 => Action::Cover,
        6 => Action::Defend,
        _ => Action::Go,
    }
}

/// An objective object's type by the word its mission gives it: 1 Deactivate Security, 2 Download
/// Files, 3 Place Camera, 4 Place Explosives, 5 Plant Bug, 6 Disarm Bomb, 7 Disarm Gun, else 0
pub fn object_type(word: &str) -> u8 {
    ["Deactivate Security", "Download Files", "Place Camera", "Place Explosives", "Plant Bug", "Disarm Bomb", "Disarm Gun"]
        .iter().position(|w| *w == word).map_or(0, |i| i as u8 + 1)
}

/// How near (squared, 3D, strictly less) an objective object must be to a waypoint for its action
const OBJECT_REACH_SQ: f32 = 250.0 * 250.0;
/// An object named with this anywhere in its name is never worked from a plan
const NOT_PLANNED: &str = "~Manipulate";

fn dist_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum()
}

/// The mission actions' buttons after the six fixed ones: one for each of types 1..5 the mission
/// has, then one for Disarm Bomb if it has one, else one for Disarm Gun if it has one. Each with its
/// action number (7..13) and whether it is offered at `at`: an object of its type not named
/// "~Manipulate" closer than 250
pub fn mission_actions(objects: &[(u8, String, [f32; 3])], at: [f32; 3]) -> Vec<(u8, bool)> {
    let has = |t: u8| objects.iter().any(|o| o.0 == t);
    let near = |t: u8| objects.iter().any(|o| o.0 == t && !o.1.contains(NOT_PLANNED) && dist_sq(o.2, at) < OBJECT_REACH_SQ);
    let mut kinds: Vec<u8> = (1..=5).filter(|t| has(*t)).collect();
    if has(6) {
        kinds.push(6);
    } else if has(7) {
        kinds.push(7);
    }
    kinds.into_iter().map(|t| (t + 6, near(t))).collect()
}

/// The object a mission action at `at` works, as the plan names it: the nearest of any type not
/// named "~Manipulate" closer than 250
pub fn planned_object(objects: &[(u8, String, [f32; 3])], at: [f32; 3]) -> Option<String> {
    objects.iter().filter(|o| !o.1.contains(NOT_PLANNED)).map(|o| (dist_sq(o.2, at), &o.1)).filter(|(d, _)| *d < OBJECT_REACH_SQ)
        .min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, n)| n.clone())
}

/// Whether action `kind` (1..6) is offered at waypoint `p` in `room`, with the level's `doorways`
pub fn offered(kind: u8, p: &Point, room: Option<u32>, doorways: &[Doorway]) -> bool {
    let near = |reach: f32, breach: bool| room.is_some_and(|r| nearest(doorways, r, p.at, reach, breach).is_some());
    match kind {
        1 | 2 => near(GRENADE_REACH_SQ, false),
        3 => near(BREACH_REACH_SQ, true),
        4..=6 => p.code >= 0,
        _ => false,
    }
}

/// The doorway by the waypoint that a grenade or, with `breach`, a breaching charge is used on, as `offered`
/// finds it
pub fn door_at(breach: bool, p: &Point, room: Option<u32>, doorways: &[Doorway]) -> Option<[f32; 3]> {
    let reach = if breach { BREACH_REACH_SQ } else { GRENADE_REACH_SQ };
    room.and_then(|r| nearest(doorways, r, p.at, reach, breach)).map(|i| doorways[i].centre)
}

/// Set the mode or speed of waypoint `wi` and of the route points after it up to the next waypoint
pub fn set_leg(pts: &mut [Point], wi: usize, set: impl Fn(&mut Point)) {
    set(&mut pts[wi]);
    for p in pts[wi + 1..].iter_mut().take_while(|p| p.route) {
        set(p);
    }
}

/// Set waypoint `wi`'s go code (-1 none); without one, Snipe, Cover and Defend are dropped
pub fn set_code(pts: &mut [Point], wi: usize, code: i32) {
    pts[wi].code = code;
    if code < 0 && (4..=6).contains(&action_type(&pts[wi].action)) {
        pts[wi].action = Action::Go;
    }
}

/// Where a SNIPE or COVER waypoint looks before it is given an aim: one unit ahead of it along
/// the flat direction to the next point of its route, or along +z with no next point
pub fn default_aim(pts: &[Point], wi: usize) -> [f32; 3] {
    let at = pts[wi].at;
    let dir = pts.get(wi + 1).map(|n| [n.at[0] - at[0], n.at[2] - at[2]]).filter(|d| d[0].hypot(d[1]) > 1e-6);
    let [dx, dz] = dir.map_or([0.0, 1.0], |d| {
        let l = d[0].hypot(d[1]);
        [d[0] / l, d[1] / l]
    });
    [at[0] + dx, at[1], at[2] + dz]
}

/// Set waypoint `wi`'s action (0 none). SNIPE or COVER chosen over the other keeps its aim; chosen
/// over anything else it looks ahead along its route (`default_aim`).
pub fn set_action(pts: &mut [Point], wi: usize, kind: u8) {
    let aimed = matches!(pts[wi].action, Action::Snipe | Action::Cover);
    pts[wi].action = action_of(kind);
    if matches!(kind, 4 | 5) && !aimed {
        pts[wi].aim = default_aim(pts, wi);
    }
}

/// How close the mouse's line must pass to a waypoint for a right click to pick it
const PICK_REACH: f32 = 55.0;

/// Distance from `p` to the line from `eye` along unit `dir`
fn off_ray(p: [f32; 3], eye: [f32; 3], dir: [f32; 3]) -> f32 {
    let v = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
    let t = (v[0] * dir[0] + v[1] * dir[1] + v[2] * dir[2]).max(0.0);
    let q = [v[0] - dir[0] * t, v[1] - dir[1] * t, v[2] - dir[2] * t];
    (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt()
}

/// Active legend entries: the 31-frame legend strip minus its 2 unused "Future" frames (0..=28)
const LEGEND_COUNT: usize = 31 - 2;

impl Shell {
    /// Whether the RECON tab's legend row is toggled on and active
    pub(super) fn recon_legend_active(&self) -> bool {
        self.plan_recon_row == 3 && self.plan_recon_on[3]
    }

    /// The currently picked recon marker (groups 0..3) when its group toggle is on and non-empty
    fn recon_selected_marker(&self) -> Option<(usize, &super::plan_map::ReconMarker)> {
        let group = self.plan_recon_row;
        if group >= 3 || !self.plan_recon_on[group] {
            return None;
        }
        let list = &self.plan_map.as_ref()?.recon_groups[group];
        let idx = self.plan_recon_idx[group].min(list.len().checked_sub(1)?);
        Some((group, &list[idx]))
    }

    /// Fly the planning camera to the current marker of `group` and highlight it
    fn recon_focus_current(&mut self, group: usize) {
        if group >= 3 {
            return;
        }
        let Some(map) = self.plan_map.as_mut() else { return };
        let len = map.recon_groups[group].len();
        if len == 0 {
            if map.recon_highlight.is_some_and(|(g, _)| g == group) {
                map.recon_highlight = None;
            }
            return;
        }
        let idx = self.plan_recon_idx[group].min(len - 1);
        self.plan_recon_idx[group] = idx;
        map.set_recon_highlight(Some((group, idx)));
        if let Some(&pt) = map.recon_groups[group][idx].points.first() {
            if let Some(level) = map.level_of(pt) {
                map.goto([pt[0], pt[2]], level);
            }
        }
    }

    /// Pick recon group `group` (0 hostages, 1 terrorists, 2 landmarks, 3 legend): updates active
    /// group, flies camera and highlights when toggled on and non-empty
    pub(super) fn plan_recon_pick(&mut self, group: usize) {
        let group = group.min(3);
        self.plan_recon_row = group;
        if group < 3 {
            self.ensure_plan_map();
            if self.plan_recon_on[group] {
                self.recon_focus_current(group);
            } else if let Some(m) = self.plan_map.as_mut() {
                if m.recon_highlight.is_some_and(|(g, _)| g == group) {
                    m.recon_highlight = None;
                }
            }
        }
    }

    /// The RECON tab's icon frame (`recon_icons` frame 0 when idle/empty else 0x11..=0x1a; `recon_legend` 0..=28)
    pub(super) fn recon_icon_frame(&self, w: &Widget) -> Option<u32> {
        if self.screen != "planning_plan" || self.options.is_some() {
            return None;
        }
        match w.rule.as_deref() {
            Some("recon_icons") => Some(self.recon_selected_marker().map_or(0, |(g, e)| super::plan_map::recon_icon_frame(g, e.primary, e.location_known))),
            Some("recon_legend") => Some(self.plan_legend as u32),
            _ => None,
        }
    }

    /// The RECON tab's row buttons (27..=30): labels HOSTAGES, TERRORISTS, LANDMARKS, LEGEND
    pub(super) fn recon_widget(&self, w: &Widget) -> Option<Widget> {
        if self.screen != "planning_plan" || self.options.is_some() || w.kind != Kind::TextButton || !(27..=30).contains(&w.id) {
            return None;
        }
        Some(Widget {
            text_key: Some(format!("PMPW_RECON_BUTTON_{}", w.id - 18)),
            text: Some(String::new()),
            font: Some(TAB_FONT.to_string()),
            char_gap: None,
            ..w.clone()
        })
    }

    /// The RECON tab's title (id 83) and description (id 82) text boxes for legend or active marker
    pub(super) fn recon_list(&self, w: &Widget) -> Option<Widget> {
        if self.screen != "planning_plan" || self.options.is_some() || w.panel.as_deref() != Some("recon") {
            return None;
        }
        if self.recon_legend_active() {
            let n = self.plan_legend + 1;
            return match w.id {
                83 => Some(Widget { text_key: Some(format!("PMPW_LEGEND_TITLE_{n}")), font: Some(TAB_FONT.to_string()), ..w.clone() }),
                82 => Some(Widget { text_key: Some(format!("PMPW_LEGEND_DESC_{n}")), font: Some(FONT.to_string()), ..w.clone() }),
                _ => None,
            };
        }
        let (_, entry) = self.recon_selected_marker()?;
        match w.id {
            83 => Some(Widget { text_key: Some(format!("@{}", entry.title)), font: Some(TAB_FONT.to_string()), ..w.clone() }),
            82 => Some(Widget { text_key: Some(format!("@{}", entry.desc)), font: Some(FONT.to_string()), ..w.clone() }),
            _ => None,
        }
    }

    /// The RECON tab's dot toggle state (ids 19..=22)
    pub(super) fn recon_lit(&self, w: &Widget) -> Option<bool> {
        if self.screen != "planning_plan" || self.options.is_some() || !w.kind.is_button() || !(19..=22).contains(&w.id) {
            return None;
        }
        Some(self.plan_recon_on[(w.id - 19) as usize])
    }

    /// Handle a click on a RECON tab button (ids 19..=34): toggles (19..=22), previous (23..=26),
    /// pick (27..=30), and next (31..=34)
    pub(super) fn plan_recon_action(&mut self, id: i64) {
        match id {
            19..=22 => {
                let group = (id - 19) as usize;
                self.plan_recon_on[group] ^= true;
                if group < 3 {
                    self.ensure_plan_map();
                    if let Some(m) = self.plan_map.as_mut() {
                        m.recon_shown[group] = self.plan_recon_on[group];
                        if !self.plan_recon_on[group] && m.recon_highlight.is_some_and(|(g, _)| g == group) {
                            m.recon_highlight = None;
                        }
                    }
                }
                self.plan_recon_pick(group);
            }
            27..=30 => self.plan_recon_pick((id - 27) as usize),
            23..=26 | 31..=34 => {
                let (group, forward) = if id <= 26 { ((id - 23) as usize, false) } else { ((id - 31) as usize, true) };
                self.plan_recon_on[group] = true;
                self.plan_recon_row = group;
                if group == 3 {
                    self.plan_legend = if forward {
                        (self.plan_legend + 1) % LEGEND_COUNT
                    } else {
                        (self.plan_legend + LEGEND_COUNT - 1) % LEGEND_COUNT
                    };
                } else {
                    self.ensure_plan_map();
                    let len = self.plan_map.as_mut().map_or(0, |m| {
                        m.recon_shown[group] = true;
                        m.recon_groups[group].len()
                    });
                    if len > 0 {
                        let cur = self.plan_recon_idx[group].min(len - 1);
                        self.plan_recon_idx[group] = if forward { (cur + 1) % len } else { (cur + len - 1) % len };
                        self.recon_focus_current(group);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_orders(&self) -> bool {
        self.screen == "planning_plan" && self.options.is_none() && self.panel == "orders"
    }

    /// The selected team's points and the place of the selected waypoint among them
    fn orders_selected(&self) -> Option<(Vec<Point>, usize)> {
        let team = self.plan_team;
        let sel = self.plan_map.as_ref()?.selected[team]?;
        let plan = &self.planner.as_ref()?.plan;
        let t = plan.teams.iter().find(|t| t.number as usize == team)?;
        let pts = crate::plan::edit::chain(t);
        // Only a placed point has orders (a route record selected has none)
        pts.get(sel).filter(|p| !p.route)?;
        Some((pts, sel))
    }

    /// What the action buttons hold: their type (1..6), offered or not; empty with no waypoint
    /// selected
    fn orders_actions(&self) -> Vec<(u8, bool)> {
        let Some((pts, wi)) = self.orders_selected() else { return Vec::new() };
        let Some(map) = self.plan_map.as_ref() else { return Vec::new() };
        let room = map.room_of(pts[wi].at);
        let mut out: Vec<(u8, bool)> = (1..=6).map(|k| (k, offered(k, &pts[wi], room, &map.doorways))).collect();
        out.extend(mission_actions(&map.objects, pts[wi].at));
        out.truncate(12);
        out
    }

    /// A point's action number (1..13): a mission action by its object's type
    fn point_action(&self, p: &Point) -> u8 {
        match &p.action {
            Action::Object(name, 0) => self.plan_map.as_ref().and_then(|m| m.objects.iter().find(|o| &o.1 == name)).map_or(0, |o| if o.0 >= 1 { o.0 + 6 } else { 0 }),
            Action::Object(_, pressed) => *pressed,
            a => action_type(a),
        }
    }

    /// The lit button of the tab and of the tabs row: the open tab, the selected waypoint's go
    /// code, mode, speed and action (ASSAULT and NORMAL with none selected)
    pub(super) fn orders_lit(&self, w: &Widget) -> Option<bool> {
        if self.screen != "planning_plan" || self.options.is_some() || !w.kind.is_button() {
            return None;
        }
        if (16..=18).contains(&w.id) {
            return Some(["recon", "orders", "roster"][(w.id - 16) as usize] == self.panel);
        }
        if !(35..=58).contains(&w.id) {
            return None;
        }
        let sel = self.orders_selected();
        let p = sel.as_ref().map(|(pts, wi)| &pts[*wi]);
        Some(match w.id {
            35..=38 => p.is_some_and(|p| p.code == (w.id - 35) as i32),
            39..=42 => p.map_or(RoeMode::Engage, |p| p.mode) == MODES[(w.id - 39) as usize],
            43..=45 => p.map_or(RoeSpeed::Normal, |p| p.speed) == SPEEDS[(w.id - 43) as usize],
            46 => false,
            _ => {
                let slot = self.orders_actions().get((w.id - 47) as usize).map(|s| s.0);
                p.is_some_and(|p| slot.is_some_and(|t| t != 0 && self.point_action(p) == t))
            }
        })
    }

    /// The fourth speed button, and the action buttons with nothing or a refused action on them
    pub(super) fn orders_disabled(&self, w: &Widget) -> bool {
        if !self.on_orders() || !w.kind.is_button() {
            return false;
        }
        match w.id {
            46 => true,
            47..=58 => !self.orders_actions().get((w.id - 47) as usize).is_some_and(|(_, ok)| *ok),
            _ => false,
        }
    }

    /// The tab's and the tabs row's buttons as the page makes them: toggles on the team's art,
    /// with the page's words, fonts and colours (lit text in the highlighted colour, the pressed
    /// colour under the pointer)
    pub(super) fn orders_widget(&self, w: &Widget) -> Option<Widget> {
        if self.screen != "planning_plan" || self.options.is_some() || w.kind != Kind::TextButton || !(16..=18).contains(&w.id) && !(35..=58).contains(&w.id) {
            return None;
        }
        let letter = TEAM_LETTER[self.plan_team.min(3)];
        let (bitmap, key, font, colours) = match w.id {
            16..=18 => {
                let art = if self.panel == "recon" { "pmw_orders_tab_rcn".to_string() } else { format!("pmw_orders_tab_{letter}") };
                (art, ["PMPW_RECON", "PMPW_ORDERS", "PMPW_ROSTER"][(w.id - 16) as usize].to_string(), TAB_FONT, "RSC_PMAP_TEXT_TAB_BUTTON")
            }
            35..=38 => (format!("pmw_orders_{letter}s"), format!("PMPW_GOCODE_{}", w.id - 34), FONT, "RSC_PMAP_TEXT_ORDERS_BUTTON"),
            39..=42 => (format!("pmw_orders_{letter}s"), format!("PMPW_MODE_{}", w.id - 38), FONT, "RSC_PMAP_TEXT_ORDERS_BUTTON"),
            43..=46 => (format!("pmw_orders_{letter}s"), format!("PMPW_SPEED_{}", w.id - 42), FONT, "RSC_PMAP_TEXT_ORDERS_BUTTON"),
            _ => {
                let key = self.orders_actions().get((w.id - 47) as usize).map_or(String::new(), |(k, _)| format!("PMPW_ACTION_{k}"));
                (format!("pmw_orders_{letter}l"), key, FONT, "RSC_PMAP_TEXT_ORDERS_BUTTON")
            }
        };
        Some(Widget {
            bitmap: Some(bitmap),
            text_key: (!key.is_empty()).then_some(key),
            text: Some(String::new()),
            font: Some(font.to_string()),
            button_type: 1,
            // Made by the page, not from a descriptor: no character gap of their own
            char_gap: None,
            colour_normal: Some(colours.to_string()),
            colour_pressed: Some(format!("{colours}_HIGHLIGHTED")),
            colour_highlighted: Some(format!("{colours}_PRESSED")),
            ..w.clone()
        })
    }

    /// The four bars' titles (labels 2..5): GO-CODES, MODE, SPEED, ACTIONS in the team's colour,
    /// in the middle of their bars
    pub(super) fn orders_label(&self, w: &Widget) -> Option<Widget> {
        if self.screen != "planning_plan" || self.options.is_some() || w.kind != Kind::Label || !(2..=5).contains(&w.id) {
            return None;
        }
        let width = if matches!(w.id, 3 | 4) { 76 } else { 154 };
        Some(Widget {
            text_key: Some(format!("PMPW_ORDERS_{}", w.id - 1)),
            font: Some(FONT.to_string()),
            colour: Some(TEAM_TEXT[self.plan_team.min(3)].to_string()),
            w: width,
            h: 13,
            style: 0,
            ..w.clone()
        })
    }

    /// The bars' art (the page's "team" pictures) shows the team's frame
    pub(super) fn orders_bar_frame(&self, w: &Widget) -> Option<u32> {
        (self.screen == "planning_plan" && self.options.is_none() && w.kind == Kind::Bitmap && w.rule.as_deref() == Some("team")).then_some(self.plan_team.min(3) as u32)
    }

    /// The help line's key of a widget of the tab, of the tabs row or of the map's controls: what
    /// its button does, the action's "offered" or "refused" line by whether it is offered; none for
    /// an empty action
    pub(super) fn help_key(&self, w: &Widget) -> Option<String> {
        if self.options.is_some() || !w.kind.is_button() {
            return None;
        }
        // The other planning pages (the kit page draws its own): the line the game gives the
        // button, as the menus carry it
        if self.screen != "planning_plan" {
            let page = matches!(self.screen.as_str(), "planning_briefing" | "planning_intel" | "planning_roster" | "planning_team");
            // The roster's three tabs are given theirs in a loop the menus do not carry
            let tab = (self.screen == "planning_roster" && (13..=15).contains(&w.id))
                .then(|| ["PMRW_STATS_HELP", "PMRW_HISTORY_HELP", "PMRW_MEDICAL_HELP"][(w.id - 13) as usize].to_string());
            return page.then(|| w.help_key.clone().or(tab)).flatten();
        }
        match w.id {
            59..=62 => Some(format!("PMPW_TEAM_{}", w.id - 58)),
            63..=69 => Some(format!("PMPW_WP_{}", w.id - 62)),
            70..=76 => Some(format!("PMPW_MAP_{}", w.id - 69)),
            77..=78 => Some(format!("PMPW_ZOOM_{}", w.id - 76)),
            79..=80 => Some(format!("PMPW_LEVEL_{}", w.id - 78)),
            81 => Some("PMPW_EXTRUDE".to_string()),
            // The foot's buttons and anything else the game gives a line
            _ if w.help_key.is_some() && !(16..=58).contains(&w.id) => w.help_key.clone(),
            16..=18 => Some(format!("PMPW_TAB_TT_{}", w.id - 15)),
            19..=34 if self.panel == "recon" => w.help_key.clone(),
            35..=38 if self.panel == "orders" => Some(format!("PMPW_GOCODE_TT_{}", w.id - 34)),
            39..=42 if self.panel == "orders" => Some(format!("PMPW_MODE_TT_{}", w.id - 38)),
            43..=46 if self.panel == "orders" => Some(format!("PMPW_SPEED_TT_{}", w.id - 42)),
            47..=58 if self.panel == "orders" => {
                let (t, ok) = *self.orders_actions().get((w.id - 47) as usize)?;
                Some(format!("PMPW_ACTION_{}_{t}", if ok { "TTE" } else { "TTD" }))
            }
            _ => None,
        }
    }

    /// The help line's words now: those of the tab's widget under the pointer, else, once the pad or the keys have
    /// moved the focus, of the focused one; none with tips off or no words in the table
    pub(super) fn help_line(&self) -> Option<String> {
        if !self.tips_on() {
            return None;
        }
        let ws = self.widgets();
        let under = ws.iter().filter(|w| self.visible(w) && super::contains(super::rect_of(w, &self.assets, &self.tables), self.pointer)).find_map(|w| self.help_key(w));
        let key = under.or_else(|| self.focus.filter(|_| self.steered).and_then(|f| ws.get(f)).filter(|w| self.visible(w)).and_then(|w| self.help_key(w)))?;
        let text = self.tables.text(&key);
        (!text.trim().is_empty() && text != key).then_some(text)
    }

    /// The help line along the page's foot
    pub(super) fn draw_help_line(&self, out: &mut Vec<super::Draw>) {
        let Some(text) = self.help_line() else { return };
        self.draw_help_strip(out, &text);
    }

    /// A help line in its strip: a box in the help colours, the words 4 in from its left
    pub(super) fn draw_help_strip(&self, out: &mut Vec<super::Draw>, text: &str) {
        let [x, y, w, h] = HELP_LINE;
        out.push(super::Draw::Fill { rect: [x, y, w, h], colour: self.tables.colour(Some("RSC_HT_TEXT_BORDER")) });
        out.push(super::Draw::Fill { rect: [x + 1.0, y + 1.0, w - 2.0, h - 2.0], colour: self.tables.colour(Some("RSC_HT_TEXT_BACKGROUND")) });
        let text = self.clipped(HELP_FONT, text, w - 4.0);
        let ty = y + ((h - self.assets.text_height(HELP_FONT)) / 2.0).trunc();
        self.text(out, HELP_FONT, None, &text, x + 4.0, ty, self.tables.colour(Some("RSC_HT_TEXT_NORMAL")));
    }

    /// The mouse's right button, where the pointer is
    pub fn right_click(&mut self) {
        let p = self.pointer;
        self.plan_map_aim(Some(p));
    }

    /// A right click on the map (the pad's X: the middle of the view): the selected team's first
    /// waypoint the mouse's line passes within 55 of becomes the selected one; else a selected SNIPE
    /// or COVER waypoint aims at the point under the pointer on the floor shown. True when on the map.
    pub fn plan_map_aim(&mut self, px: Option<[f32; 2]>) -> bool {
        if !self.plan_edit_open() || (px.is_none() && (!self.plan_map_focus || self.focus.is_some())) {
            return false;
        }
        let f = self.plan_map_frame();
        let px = match px {
            Some(p) if super::contains(f, p) => p,
            Some(_) => return false,
            None => [f[0] + f[2] / 2.0, f[1] + f[3] / 2.0],
        };
        self.ensure_plan_map();
        let team = self.plan_team;
        let Some(map) = self.plan_map.as_ref() else { return true };
        let inner = [f[0] + 1.0, f[1] + 1.0, f[2] - 2.0, f[3] - 2.0];
        let (eye, dir) = map.camera.ray(inner, px);
        let pts = self.planner.as_ref().and_then(|p| p.plan.teams.iter().find(|t| t.number as usize == team)).map(crate::plan::edit::chain).unwrap_or_default();
        // Nothing happens in the 3D view, and a team whose markers are hidden has none to pick
        if map.camera.three_d {
            return true;
        }
        let wps = if map.display[team] { crate::plan::edit::waypoints(&pts) } else { Vec::new() };
        if let Some(&k) = wps.iter().find(|&&i| off_ray(pts[i].at, eye, dir) < PICK_REACH) {
            if let Some(m) = self.plan_map.as_mut() {
                m.select(team, Some(k));
                m.blink_restart(std::time::Instant::now());
            }
            return true;
        }
        let Some((pts, wi)) = self.orders_selected() else { return true };
        if !matches!(pts[wi].action, Action::Snipe | Action::Cover) {
            return true;
        }
        let Some(point) = self.plan_map.as_mut().and_then(|m| m.pick_way(f, px)) else { return true };
        // The waypoint's arc turns to look at it, on the flat
        let at = pts[wi].at;
        if let Some(m) = self.plan_map.as_mut() {
            m.blink_restart(std::time::Instant::now());
            m.arc_turn.insert(super::plan_map::arc_key(team, at), [point[0] - at[0], point[2] - at[2]]);
        }
        self.edit_chain(team, |pts, _| {
            pts[wi].aim = point;
            Some(())
        });
        true
    }

    /// A press on a button of the tab: a mode or a speed lights only itself; a go code or an action
    /// lights itself or, when lit, goes off. The selected waypoint (and for mode and speed the
    /// route points up to the next waypoint) takes it; nothing is written with none selected.
    pub(super) fn orders_click(&mut self, id: i64) {
        let Some((sel, wi)) = self.orders_selected() else { return };
        let slot = if (47..=58).contains(&id) { self.orders_actions().get((id - 47) as usize).copied() } else { None };
        let object = slot.filter(|s| s.0 >= 7).and_then(|_| self.plan_map.as_ref().and_then(|m| planned_object(&m.objects, sel[wi].at)));
        let lit = self.widgets().iter().find(|w| w.id == id && w.kind.is_button()).and_then(|w| self.orders_lit(w)).unwrap_or(false);
        let team = self.plan_team;
        self.edit_chain(team, |pts, _| {
            match id {
                35..=38 => set_code(pts, wi, if lit { -1 } else { (id - 35) as i32 }),
                39..=42 => set_leg(pts, wi, |p| p.mode = MODES[(id - 39) as usize]),
                43..=45 => set_leg(pts, wi, |p| p.speed = SPEEDS[(id - 43) as usize]),
                47..=58 => match (lit, slot, &object) {
                    (true, _, _) => set_action(pts, wi, 0),
                    (false, Some((t, true)), _) if t <= 6 => set_action(pts, wi, t),
                    (false, Some((t, true)), Some(name)) => pts[wi].action = Action::Object(name.clone(), t),
                    _ => return None,
                },
                _ => return None,
            }
            Some(())
        });
        // An arc keeps its turn while the waypoint keeps a room order or a post; any other action
        // (or none) drops it, and a new arc starts in its own turn
        if let Some((pts, wi)) = self.orders_selected() {
            if !matches!(pts[wi].action, Action::Grenade(_) | Action::BreachDoor | Action::Snipe | Action::Cover | Action::Defend) {
                let key = super::plan_map::arc_key(team, pts[wi].at);
                if let Some(m) = self.plan_map.as_mut() {
                    m.arc_turn.remove(&key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts() -> Vec<Point> {
        let mut v = vec![Point::go([0.0; 3], RoeMode::Engage, RoeSpeed::Normal)];
        let mut r = Point::go([50.0, 0.0, 0.0], RoeMode::Engage, RoeSpeed::Normal);
        r.route = true;
        v.push(r.clone());
        v.push(r);
        v.push(Point::go([200.0, 0.0, 0.0], RoeMode::Engage, RoeSpeed::Normal));
        v
    }

    #[test]
    fn a_mode_or_speed_goes_to_the_waypoint_and_its_route_up_to_the_next() {
        let mut p = pts();
        set_leg(&mut p, 0, |q| q.mode = RoeMode::Recon);
        assert_eq!(p.iter().map(|q| q.mode).collect::<Vec<_>>(), [RoeMode::Recon, RoeMode::Recon, RoeMode::Recon, RoeMode::Engage]);
    }

    #[test]
    fn clearing_the_go_code_drops_snipe_cover_and_defend_but_not_a_grenade() {
        let mut p = pts();
        p[0].code = 1;
        set_action(&mut p, 0, 5);
        set_code(&mut p, 0, -1);
        assert_eq!(p[0].action, Action::Go);
        set_action(&mut p, 0, 1);
        set_code(&mut p, 0, -1);
        assert_eq!(p[0].action, Action::Grenade(Grenade::Flashbang));
    }

    #[test]
    fn snipe_looks_one_unit_along_the_next_leg_and_keeps_its_aim_when_switched_to_cover() {
        let mut p = pts();
        p[0].code = 0;
        set_action(&mut p, 0, 4);
        assert_eq!(p[0].aim, [1.0, 0.0, 0.0]);
        p[0].aim = [7.0, 0.0, 9.0];
        set_action(&mut p, 0, 5);
        assert_eq!(p[0].aim, [7.0, 0.0, 9.0], "switching SNIPE to COVER keeps the aim");
        set_action(&mut p, 0, 1);
        set_action(&mut p, 0, 5);
        assert_eq!(p[0].aim, [1.0, 0.0, 0.0], "chosen again after another action, it looks ahead again");
        // The last waypoint, with no next point, looks along +z
        set_action(&mut p, 3, 4);
        assert_eq!(p[3].aim, [200.0, 0.0, 1.0]);
    }

    #[test]
    fn the_mouse_line_picks_what_it_passes_within_reach() {
        assert!(off_ray([10.0, 0.0, 54.0], [0.0; 3], [1.0, 0.0, 0.0]) < PICK_REACH);
        assert!(off_ray([10.0, 0.0, 56.0], [0.0; 3], [1.0, 0.0, 0.0]) >= PICK_REACH);
    }

    #[test]
    fn mission_actions_follow_the_objects_types_and_reach() {
        let o = |t: u8, n: &str, x: f32| (t, n.to_string(), [x, 0.0, 0.0]);
        // Plant Bug and Deactivate Security in order of type; Disarm Bomb beside Disarm Gun hides it
        let objs = [o(5, "bug", 100.0), o(1, "panel", 300.0), o(7, "gun", 10.0), o(6, "bomb", 249.0)];
        assert_eq!(mission_actions(&objs, [0.0; 3]), [(7, false), (11, true), (12, true)]);
        // Only a "~Manipulate" object of a type: the button shows, never offered
        assert_eq!(mission_actions(&[o(2, "files~Manipulate", 0.0)], [0.0; 3]), [(8, false)]);
        // The plan names the nearest object of any type
        assert_eq!(planned_object(&objs, [0.0; 3]).as_deref(), Some("gun"));
        assert_eq!(planned_object(&[o(6, "a~Manipulate", 1.0)], [0.0; 3]), None);
        assert_eq!(object_type("Disarm Gun"), 7);
    }

    #[test]
    fn door_actions_need_a_doorway_of_the_room_in_reach_and_the_others_a_go_code() {
        // The opening stands at x 500, between room 1 and room 2
        let doors = [crate::shell::plan_doorway::tests::doorway()];
        let at = |x: f32| Point::go([x, 0.0, 500.0], RoeMode::Engage, RoeSpeed::Normal);
        let p = at(390.0);
        assert!(offered(1, &p, Some(1), &doors) && offered(2, &p, Some(1), &doors));
        assert!(!offered(1, &p, Some(3), &doors) && !offered(1, &p, None, &doors), "another room's doorway is not offered");
        assert!(!offered(3, &p, Some(1), &doors), "breach wants a doorway within 100");
        assert!(offered(3, &at(401.0), Some(1), &doors));
        assert!(!offered(1, &at(374.0), Some(1), &doors));
        assert!(!offered(4, &p, Some(1), &doors));
        let mut c = p.clone();
        c.code = 0;
        assert!(offered(4, &c, None, &[]) && offered(6, &c, None, &[]));
    }
}
