//! The original's map windows in a mission: the small map in the strip (on its maps page, one
//! window for each team) and the map on the whole screen, which the `map` command opens and closes.
//!
//! The map is a view of the strip's own window, made as large as the screen: it covers the 3D view
//! and the strip, and the game goes on under it. Only the map's own keys reach it (the full map
//! itself, the zoom, the next member to watch); every other key still moves, aims and fires, and a
//! 3D view size step does nothing while it is open. Each window keeps centred on the member it
//! watches and turns with him, every frame. The zoom is shared by every window, starts each mission
//! at the player's saved scale and is never saved.
//!
//! The full map closes when the same key is pressed again, as the original's does. Ours: it also
//! closes when the mission's debriefing shows or where no strip is drawn (the modern HUD, a server's
//! game), and in those the map's commands do nothing.
//!
//! No pad button is the map's, open or closed: a pad reaches each of the map's orders (`map`,
//! `map zoomin`, `map zoomout`, `map watchnext`, `map close`) through a binding the player makes or
//! the pad's command list, and every button keeps its own binding while the map is open.

use rogue_reborn::console::Target;
use rogue_reborn::map_view::{self, MapOrder, MapView, Mark, Wire};
use rogue_reborn::plan::Step;
use rogue_reborn::shell::Draw;
use rogue_reborn::shell::tables::Tables;
use rogue_reborn::sim::squad::Squad;
use rogue_reborn::sim::{dequantize, Sim};
use rogue_reborn::strip::{self, PageMode};
use rogue_reborn::waypoint::{self, Waypoint};

use crate::shell_gl::Fit;

/// Whether the original's strip, and so its map windows, is drawn: in its style, alone in a game
pub fn strip_drawn(hud_style: usize, on_a_server: bool) -> bool {
    rogue_reborn::hud_modern::HudStyle::from_index(hud_style) == rogue_reborn::hud_modern::HudStyle::Original && !on_a_server
}

/// Whether the map window is active: alone in a game, with the strip or with `hud_map` on the modern HUD
pub fn map_drawn(hud_style: usize, hud_map: bool, on_a_server: bool) -> bool {
    !on_a_server && (rogue_reborn::hud_modern::HudStyle::from_index(hud_style) == rogue_reborn::hud_modern::HudStyle::Original || hud_map)
}

/// How many map windows there are: one for each team
pub const WINDOWS: usize = 4;

/// The gap between the full map's quarters on the maps page, in screen pixels
const QUARTER_GAP: f32 = 4.0;

/// A team a map window can show: its plan's number, its members in order, and the one it has now
#[derive(Clone, Debug, PartialEq)]
pub struct Bound {
    pub team: u32,
    pub members: Vec<usize>,
    pub current: usize,
}

/// Every team of the player's side: his own first (him, then his squad's members; he is the one
/// it has now), then the others (the first member still up is theirs, else the first)
pub fn teams_of(sim: &Sim, me: usize, squad: Option<&Squad>) -> Vec<Bound> {
    let up = |s: usize| sim.players.get(s).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0);
    let Some(squad) = squad else { return vec![Bound { team: 0, members: vec![me], current: me }] };
    let own = squad.own_slots(me);
    let mut out = vec![Bound { team: squad.viewed(me).team.number, members: own, current: me }];
    for (number, members) in squad.other_team_slots(me) {
        let current = members.iter().copied().find(|&s| up(s)).or(members.first().copied());
        if let Some(current) = current {
            out.push(Bound { team: number, members, current });
        }
    }
    out
}

/// One map window as it is drawn this frame
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// Which of the four windows it is
    pub index: usize,
    /// Where it is, in the screen's pixels (x, y, w, h)
    pub rect: [f32; 4],
    /// The team whose colour its border is
    pub team: u32,
    /// The selected window has the thicker border
    pub selected: bool,
    /// The team it shows, as its place in the teams given; none: it shows nothing but its
    /// background and border
    pub shows: Option<usize>,
    /// Screen pixels to a pixel of the original's map
    pub pixel: f32,
}

/// The map windows' state through a mission
#[derive(Clone, Debug)]
pub struct MapWindow {
    /// The view every window starts from each frame: its scale, the same for all of them
    pub view: MapView,
    /// The full map is open
    open: bool,
    /// The scale has been read from the player's saved settings this mission
    zoom_read: bool,
    /// The page the windows were last laid out for, and the team each showed then
    page: Option<PageMode>,
    bound: [Option<u32>; WINDOWS],
    /// The member each window watches once Watch Next Member has moved it on from its team's own
    watching: [Option<usize>; WINDOWS],
    /// Watch Next Member presses the next frame takes
    next: u32,
}

impl Default for MapWindow {
    fn default() -> MapWindow {
        MapWindow { view: MapView::new(map_view::DEFAULT_ZOOM), open: false, zoom_read: false, page: None, bound: [None; WINDOWS], watching: [None; WINDOWS], next: 0 }
    }
}

impl MapWindow {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The full map opens, or closes when it is open
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// What the `map` command asks
    pub fn order(&mut self, order: MapOrder) {
        match order {
            MapOrder::Toggle => self.toggle(),
            MapOrder::Close => self.close(),
            MapOrder::ZoomIn => self.view.zoom_in(),
            MapOrder::ZoomOut => self.view.zoom_out(),
            MapOrder::WatchNext => self.next += 1,
        }
    }

    /// Takes the player's saved scale (`saved`) once a mission, before the windows are first drawn
    pub fn read_zoom(&mut self, saved: impl FnOnce() -> f32) {
        if !std::mem::replace(&mut self.zoom_read, true) {
            self.view.zoom = saved();
        }
    }

    /// Whether a key bound to `bound` does nothing now: a 3D view size step, while the full map
    /// is open
    pub fn holds_back(&self, bound: Option<Target>) -> bool {
        self.open && matches!(bound, Some(Target::ViewSize(_)))
    }

    /// The frame's teams (`teams_of`) and the strip's page: each window shows its team (the
    /// player's on the member page, team by number on the maps page) and, when that changes or
    /// the page does, watches the team's own member again; then the Watch Next Member presses are
    /// taken, each window stepping on through its team's members. `leaving`: the mission is over
    /// and its debriefing shows, and the full map closes.
    pub fn frame(&mut self, page: PageMode, teams: &[Bound], leaving: bool) {
        if leaving {
            self.close();
        }
        if self.page != Some(page) {
            self.page = Some(page);
            self.watching = [None; WINDOWS];
        }
        let shown = shown_teams(page, teams);
        for k in 0..WINDOWS {
            let now = shown[k].map(|i| teams[i].team);
            if self.bound[k] != now {
                self.bound[k] = now;
                self.watching[k] = None;
            }
        }
        for _ in 0..std::mem::take(&mut self.next) {
            for (k, team) in shown.iter().enumerate() {
                let Some(team) = team.map(|i| &teams[i]) else { continue };
                if team.members.len() > 1 {
                    let at = team.members.iter().position(|&s| s == self.watched(k, team)).unwrap_or(0);
                    self.watching[k] = Some(team.members[(at + 1) % team.members.len()]);
                }
            }
        }
    }

    /// The member window `k` watches of `team`, the team it shows
    pub fn watched(&self, k: usize, team: &Bound) -> usize {
        self.watching[k].filter(|s| team.members.contains(s)).unwrap_or(team.current)
    }

    /// The windows drawn this frame: the full map's on the whole `screen` (pixels) when it is
    /// open, else the strip's, placed by the panel's `fit` (none: the strip is not drawn, and
    /// neither are they)
    pub fn windows(&self, page: PageMode, teams: &[Bound], panel: Option<Fit>, screen: [f32; 2]) -> Vec<Window> {
        let rects: Vec<[f32; 4]> = if self.open {
            full_rects(page, screen)
        } else if let Some(fit) = panel {
            strip::map_rects(page).into_iter().map(|r| fit.rect(r).map(f32::round)).collect()
        } else {
            Vec::new()
        };
        let pixel = if self.open { 1.0 } else { panel.map_or(1.0, |fit| fit.scale) };
        let shown = shown_teams(page, teams);
        let controlled = teams.first().map_or(0, |t| t.team);
        rects.into_iter().enumerate().map(|(k, rect)| match page {
            PageMode::Member | PageMode::Orders => Window { index: k, rect, team: controlled, selected: true, shows: shown[k], pixel },
            PageMode::Maps => Window { index: k, rect, team: k as u32, selected: k as u32 == controlled, shows: shown[k], pixel },
        }).collect()
    }

    /// The map windows drawn with a custom small-map rectangle (modern HUD member page): full
    /// screen when open, else the single member-page window at `small`
    pub fn windows_in(&self, page: PageMode, teams: &[Bound], small: Option<[f32; 4]>, screen: [f32; 2]) -> Vec<Window> {
        let rects: Vec<[f32; 4]> = if self.open {
            full_rects(page, screen)
        } else if let Some(r) = small {
            vec![r.map(f32::round)]
        } else {
            Vec::new()
        };
        let pixel = small.filter(|_| !self.open).map_or(1.0, |r| r[3].round() / strip::part_rect(strip::Part::Map)[3]);
        let shown = shown_teams(page, teams);
        let controlled = teams.first().map_or(0, |t| t.team);
        rects.into_iter().enumerate().map(|(k, rect)| match page {
            PageMode::Member | PageMode::Orders => Window { index: k, rect, team: controlled, selected: true, shows: shown[k], pixel },
            PageMode::Maps => Window { index: k, rect, team: k as u32, selected: k as u32 == controlled, shows: shown[k], pixel },
        }).collect()
    }

    /// What the windows draw: each its view of the world, centred on the member it watches and
    /// turned with him, his floors' walls, the marks round him and his team's route
    pub fn draws(&self, windows: &[Window], teams: &[Bound], world: &MapWorld, t: &Tables) -> Vec<Draw> {
        self.draws_over(windows, teams, world, t, None)
    }

    /// The view window `w` starts from. The modern HUD's small map (`blended`) is wider than the strip's shape: it shows
    /// more ground to the sides, at the scale the strip's has
    fn view_in(&self, w: &Window, blended: bool) -> MapView {
        let wider = if blended && !self.open { w.rect[2] / (w.pixel * map_view::SMALL_MAP_WIDTH) } else { 1.0 };
        MapView { team: w.team, selected: w.selected, pixel: w.pixel, zoom: self.view.zoom * wider, ..self.view.clone() }
    }

    /// `draws`, the windows blended into the modern HUD when `blend` is given
    pub fn draws_over(&self, windows: &[Window], teams: &[Bound], world: &MapWorld, t: &Tables, blend: Option<map_view::Blend>) -> Vec<Draw> {
        let mut out = Vec::new();
        // Whom the side knows of: every window shows them
        let known = map_view::known_to(world.sim, world.me, world.squad);
        for w in windows {
            let mut view = self.view_in(w, blend.is_some());
            let mut marks: Vec<Mark> = Vec::new();
            if let Some(team) = w.shows.and_then(|i| teams.get(i)) {
                let watched = self.watched(w.index, team);
                if let Some(p) = world.sim.players.get(watched).filter(|p| p.active) {
                    let yaw = dequantize(p.look.0).to_radians();
                    view.follow(p.player.pos, [-yaw.sin(), yaw.cos()], &world.sim.level);
                    let route = world.routes.iter().find(|(n, _)| *n == team.team).map_or(&[][..], |(_, r)| r.as_slice());
                    marks = map_view::marks_watching(world.sim, world.me, watched, world.squad, (team.team, route), &known, world.hard);
                }
            }
            out.extend(map_view::map_draws_over(&view, w.rect, world.wires, &marks, t, blend));
        }
        out
    }
}

/// What the windows are drawn from: the game, the player and his squad, the level's walls, each
/// team's route (by its plan's number), and whether the mission is played on its hard difficulty
pub struct MapWorld<'a> {
    pub sim: &'a Sim,
    pub me: usize,
    pub squad: Option<&'a Squad>,
    pub wires: &'a [Wire],
    pub routes: &'a [(u32, Vec<Waypoint>)],
    pub hard: bool,
}

/// The team each window shows, as its place in `teams`: the player's in the first window on the
/// member page; the team of each window's number on the maps page
fn shown_teams(page: PageMode, teams: &[Bound]) -> [Option<usize>; WINDOWS] {
    let mut out = [None; WINDOWS];
    match page {
        PageMode::Member | PageMode::Orders => out[0] = (!teams.is_empty()).then_some(0),
        PageMode::Maps => {
            for (k, slot) in out.iter_mut().enumerate() {
                *slot = teams.iter().position(|t| t.team == k as u32);
            }
        }
    }
    out
}

/// The full map's windows on a screen `screen` pixels across: the first window on the whole of it
/// from the member page; from the maps page the four in its quarters, a little apart.
pub fn full_rects(page: PageMode, screen: [f32; 2]) -> Vec<[f32; 4]> {
    let [w, h] = screen;
    match page {
        PageMode::Member | PageMode::Orders => vec![[0.0, 0.0, w, h]],
        PageMode::Maps => {
            let (half_w, half_h) = ((w / 2.0).floor(), (h / 2.0).floor());
            let size = [half_w - QUARTER_GAP, half_h - QUARTER_GAP];
            let at = [[0.0, 0.0], [half_w + QUARTER_GAP, 0.0], [0.0, half_h + QUARTER_GAP], [half_w + QUARTER_GAP, half_h + QUARTER_GAP]];
            at.iter().map(|p| [p[0], p[1], size[0], size[1]]).collect()
        }
    }
}

/// The level's walls and the teams' routes: made once, and again when the level or a plan changes
#[derive(Default)]
pub struct MapCache {
    level: Option<std::path::PathBuf>,
    pub wires: Vec<Wire>,
    routes: Vec<(u32, Vec<Step>, Vec<Waypoint>)>,
}

impl MapCache {
    /// The walls of the level at `path`
    pub fn wires_for(&mut self, level: &dyn rogue_reborn::level::Level) -> &[Wire] {
        let path = level.source().map.as_path();
        if self.level.as_deref() != Some(path) {
            self.wires = map_view::walls_of_level(level);
            self.level = Some(path.to_path_buf());
        }
        &self.wires
    }

    /// Each team's route still to walk, by its plan's number, each point on the floor the teams walk
    /// to for it: the points from the plan step under way on. A finished point leaves the map, as the
    /// original's does, and a finished plan leaves none.
    pub fn routes(&mut self, sim: &Sim, squad: Option<&Squad>) -> Vec<(u32, Vec<Waypoint>)> {
        let Some(squad) = squad else { return Vec::new() };
        // The cheat word that turns the plan's route off
        if !sim.cheats.is(rogue_reborn::cheats::Code::DrawPlan) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for team in squad.teams() {
            let (number, plan) = (team.team.number, &team.team.plan);
            let fresh = self.routes.iter().position(|(n, p, _)| *n == number && p == plan);
            let route = match fresh {
                Some(k) => self.routes[k].2.clone(),
                None => {
                    let mut route = waypoint::route(plan);
                    waypoint::on_floor(&mut route, |x, z, top| sim.world.ground_at(x, z, top));
                    self.routes.retain(|(n, ..)| *n != number);
                    self.routes.push((number, plan.clone(), route.clone()));
                    route
                }
            };
            let at = team.team.plan_index();
            out.push((number, route.into_iter().filter(|w| w.step >= at).collect()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Args;
    use crate::state::{console, Toggles};
    use rogue_reborn::binds::{Action, Input};
    use rogue_reborn::console::{ClientCommand, Console};
    use rogue_reborn::viewport::level_of_setting;

    /// A key pressed and let go the way the game takes it: a view size step held back under the
    /// open map, else the bindings, whose `map` command goes to the map
    fn tap(c: &mut Console<Toggles>, t: &mut Toggles, key: Input) -> Option<ClientCommand> {
        let said = press(c, t, key);
        release(c, t, key);
        said
    }

    fn press(c: &mut Console<Toggles>, t: &mut Toggles, key: Input) -> Option<ClientCommand> {
        if t.map.holds_back(c.bindings().get(key)) {
            return None;
        }
        let said = c.press(t, key, &mut Vec::new());
        if let Some(ClientCommand::Map(order)) = said {
            t.map.order(order);
            return None;
        }
        said
    }

    fn release(c: &mut Console<Toggles>, _: &mut Toggles, key: Input) {
        c.release(key);
    }

    /// A console line, its `map` command going to the map
    fn run(c: &mut Console<Toggles>, t: &mut Toggles, line: &str) {
        if let Some(ClientCommand::Map(order)) = c.run(t, line, &mut Vec::new()) {
            t.map.order(order);
        }
    }

    fn setup() -> (Console<Toggles>, Toggles) {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        (c, toggles)
    }

    fn team(number: u32, members: &[usize]) -> Bound {
        Bound { team: number, members: members.to_vec(), current: members[0] }
    }

    #[test]
    fn a_window_knows_how_many_screen_pixels_one_of_the_originals_is() {
        let (_, mut t) = setup();
        let teams = [team(0, &[0])];
        let fit = Fit::panel([1280, 1024], [640, 480]);
        assert_eq!(t.map.windows(PageMode::Member, &teams, Some(fit), [1280.0, 1024.0])[0].pixel, fit.scale);
        let small = [0.0, 0.0, 2.0 * map_view::SMALL_MAP_WIDTH, 226.0];
        assert_eq!(t.map.windows_in(PageMode::Member, &teams, Some(small), [1280.0, 1024.0])[0].pixel, 2.0);
        t.map.toggle();
        assert_eq!(t.map.windows(PageMode::Member, &teams, Some(fit), [1280.0, 1024.0])[0].pixel, 1.0, "the full map is at the screen's own size");
    }

    #[test]
    fn t_opens_and_closes_the_full_map() {
        let (mut c, mut t) = setup();
        assert!(!t.map.is_open(), "closed to begin with");
        assert_eq!(c.bindings().get(Input::T).map(|b| c.target_text(b)).as_deref(), Some("map"));
        tap(&mut c, &mut t, Input::T);
        assert!(t.map.is_open());
        tap(&mut c, &mut t, Input::T);
        assert!(!t.map.is_open(), "the same key puts it back");
        // The console's command too, and its close
        run(&mut c, &mut t, "map");
        assert!(t.map.is_open());
        run(&mut c, &mut t, "map close");
        assert!(!t.map.is_open());
        // Open, the map is the whole screen; closed, the strip's small map
        let teams = [team(0, &[0])];
        t.map.toggle();
        let fit = Fit::panel([1920, 1080], [1920, 1080]);
        assert_eq!(t.map.windows(PageMode::Member, &teams, Some(fit), [1920.0, 1080.0])[0].rect, [0.0, 0.0, 1920.0, 1080.0]);
        t.map.toggle();
        let small = t.map.windows(PageMode::Member, &teams, Some(fit), [1920.0, 1080.0]);
        assert_eq!(small.len(), 1);
        assert_eq!(small[0].rect, [640.0 + 3.0, 1080.0 - 122.0 + 4.0, 155.0, 113.0], "the strip's small map, in the screen's pixels");
        assert!(t.map.windows(PageMode::Member, &teams, None, [1920.0, 1080.0]).is_empty(), "no strip, no small map");
    }

    #[test]
    fn only_zoom_watchnext_and_t_reach_the_open_map() {
        let (mut c, mut t) = setup();
        tap(&mut c, &mut t, Input::T);
        assert!(t.map.is_open());
        // The game does not stand still and keeps its keys: moving, peeking and firing still reach
        // the player, and the planning map's keys (its moves, turns, levels, tilt, 3D view) are not
        // the mission map's
        for (key, action) in [(Input::W, Action::Forward), (Input::A, Action::MoveLeft), (Input::S, Action::Back), (Input::D, Action::MoveRight), (Input::Q, Action::PeekLeft), (Input::E, Action::PeekRight), (Input::Mouse1, Action::Attack)] {
            press(&mut c, &mut t, key);
            assert!(c.down(action), "{key:?}");
            release(&mut c, &mut t, key);
        }
        assert!(!t.menu_open, "the map is not a menu: nothing pauses");
        assert_eq!(tap(&mut c, &mut t, Input::R), Some(ClientCommand::Reload));
        let before = t.map.clone();
        for key in [Input::UpArrow, Input::DownArrow, Input::V, Input::Delete, Input::Equals, Input::Minus] {
            tap(&mut c, &mut t, key);
        }
        assert_eq!((t.map.view.zoom, t.map.is_open(), t.map.next), (before.view.zoom, true, 0), "none of those touch the map");
        // Its own keys do
        tap(&mut c, &mut t, Input::RightBracket);
        assert_eq!(t.map.view.zoom, 7.5);
        tap(&mut c, &mut t, Input::LeftBracket);
        assert_eq!(t.map.view.zoom, 11.25);
        tap(&mut c, &mut t, Input::Backslash);
        assert_eq!(t.map.next, 1);
        tap(&mut c, &mut t, Input::T);
        assert!(!t.map.is_open());
    }

    #[test]
    fn the_quick_menu_opens_over_the_map() {
        let (mut c, mut t) = setup();
        tap(&mut c, &mut t, Input::T);
        // Esc and the pad's Menu are the quick menu's, not the map's
        assert!(!t.map.holds_back(c.bindings().get(Input::Escape)) && !t.map.holds_back(c.bindings().get(Input::PadMenu)));
        assert!(crate::input::for_menu(Input::Escape, true, false) && crate::input::for_menu(Input::PadMenu, true, false));
        // While the menu is open every key is its own, the pad's too
        assert!(crate::input::for_menu(Input::PadDUp, true, true) && crate::input::for_menu(Input::PadB, true, true));
        // The menu's going leaves the map open under it
        t.map.frame(PageMode::Member, &[team(0, &[0])], false);
        assert!(t.map.is_open());
    }

    #[test]
    fn a_pad_alone_can_use_the_map() {
        let (mut c, mut t) = setup();
        // Holding the d-pad down opens it (the `map` command). With the map open every button keeps
        // its own binding
        let opened = c.run(&mut t, "map", &mut Vec::new());
        assert_eq!(opened, Some(ClientCommand::Map(MapOrder::Toggle)));
        t.map.order(MapOrder::Toggle);
        assert!(t.map.is_open());
        assert_eq!(tap(&mut c, &mut t, Input::PadB), Some(ClientCommand::ToggleCrouch), "B still crouches under the map");
        let before = t.map.view.zoom;
        for key in [Input::PadDUp, Input::PadDDown, Input::PadDRight] {
            assert!(tap(&mut c, &mut t, key).is_some(), "{key:?} keeps its team order");
        }
        assert_eq!((t.map.view.zoom, t.map.next, t.map.is_open()), (before, 0, true), "the d-pad is not the map's");
        // The player binds the map's orders to the pad, and the pad alone works it
        for line in ["bind PAD_DUP \"map zoomin\"", "bind PAD_DDOWN \"map zoomout\"", "bind PAD_DRIGHT \"map watchnext\"", "bind PAD_VIEW \"map close\""] {
            c.run(&mut t, line, &mut Vec::new());
        }
        let teams = [team(0, &[0, 5, 6])];
        tap(&mut c, &mut t, Input::PadDUp);
        assert_eq!(t.map.view.zoom, 7.5, "zoom in");
        tap(&mut c, &mut t, Input::PadDDown);
        assert_eq!(t.map.view.zoom, 11.25, "zoom out");
        tap(&mut c, &mut t, Input::PadDRight);
        t.map.frame(PageMode::Member, &teams, false);
        assert_eq!(t.map.watched(0, &teams[0]), 5, "the next member");
        // The sticks still move the player
        press(&mut c, &mut t, Input::PadLUp);
        assert!(c.down(Action::Forward));
        release(&mut c, &mut t, Input::PadLUp);
        tap(&mut c, &mut t, Input::PadView);
        assert!(!t.map.is_open(), "closed");
        assert_eq!(tap(&mut c, &mut t, Input::PadB), Some(ClientCommand::ToggleCrouch));
    }

    #[test]
    fn the_tactical_preset_keeps_its_own_t_and_g() {
        let (mut c, mut t) = setup();
        c.run(&mut t, "bindpreset tactical", &mut Vec::new());
        let text = |c: &Console<Toggles>, k: Input| c.bindings().get(k).map(|b| c.target_text(b));
        assert_eq!(text(&c, Input::T).as_deref(), Some("team snipercontrol"));
        assert_eq!(text(&c, Input::G), None);
        assert_eq!(c.inputs_for("map"), vec![Input::Num6, Input::PadDDownHold], "the map on a key the layout leaves empty, and the d-pad held down");
        assert_eq!(text(&c, Input::RightBracket).as_deref(), Some("map zoomin"));
        tap(&mut c, &mut t, Input::Num6);
        assert!(t.map.is_open());
        // The built-in bindings have it on T
        c.run(&mut t, "binddefaults", &mut Vec::new());
        assert_eq!(c.inputs_for("map"), vec![Input::T, Input::PadDDownHold]);
    }

    #[test]
    fn tilt_keys_do_not_step_the_view_size_while_the_map_is_open() {
        let (mut c, mut t) = setup();
        c.run(&mut t, "bind EQUALS \"viewsize bigger\"", &mut Vec::new());
        c.run(&mut t, "bind MINUS \"viewsize smaller\"", &mut Vec::new());
        let start = level_of_setting(t.view_level);
        tap(&mut c, &mut t, Input::T);
        tap(&mut c, &mut t, Input::Minus);
        tap(&mut c, &mut t, Input::Equals);
        tap(&mut c, &mut t, Input::Minus);
        assert_eq!(level_of_setting(t.view_level), start, "the view keeps its size under the map");
        assert_eq!(t.map.view.zoom, map_view::DEFAULT_ZOOM, "and they are not the map's zoom");
        tap(&mut c, &mut t, Input::T);
        tap(&mut c, &mut t, Input::Minus);
        assert_eq!(level_of_setting(t.view_level), start - 1, "closed, they step it again");
    }

    #[test]
    fn on_the_pad_only_holding_the_d_pad_down_is_bound_to_the_map() {
        let (mut c, mut t) = setup();
        for preset in ["original", "tactical"] {
            c.run(&mut t, &format!("bindpreset {preset}"), &mut Vec::new());
            for (input, target) in c.bindings().iter() {
                let text = c.target_text(target);
                if input.is_pad() && text.starts_with("map") {
                    assert_eq!((input, text.as_str()), (Input::PadDDownHold, "map"), "{preset}");
                }
            }
        }
        // Each map order is a command a binding or the pad's command list can name
        for line in ["map", "map zoomin", "map zoomout", "map watchnext", "map close"] {
            assert!(rogue_reborn::console::is_bindable(line), "{line}");
        }
        assert!(!rogue_reborn::console::is_bindable("map tilt"));
    }

    #[test]
    fn the_map_closes_when_the_debriefing_shows_and_stays_open_when_the_player_falls() {
        let mut map = MapWindow::default();
        let teams = [team(0, &[0, 1])];
        map.toggle();
        // The player falls: the map stays open, on him, until a key takes over the next member
        map.frame(PageMode::Member, &teams, false);
        assert!(map.is_open());
        assert_eq!(map.watched(0, &teams[0]), 0);
        // The member who takes over is the team's now: the map watches him
        let after = [Bound { current: 1, ..teams[0].clone() }];
        map.frame(PageMode::Member, &after, false);
        assert_eq!(map.watched(0, &after[0]), 1);
        assert!(map.is_open());
        // The mission over, its debriefing shows: the map is closed
        map.frame(PageMode::Member, &after, true);
        assert!(!map.is_open());
        // And a new card or mission starts it afresh
        let mut map = MapWindow::default();
        map.read_zoom(|| 12.5);
        map.read_zoom(|| 3.0);
        assert_eq!(map.view.zoom, 12.5, "the saved scale is read once a mission");
    }

    #[test]
    fn the_small_map_zooms_with_the_brackets() {
        let (mut c, mut t) = setup();
        assert!(!t.map.is_open());
        tap(&mut c, &mut t, Input::RightBracket);
        assert_eq!(t.map.view.zoom, 7.5, "in: three quarters of the stretch");
        tap(&mut c, &mut t, Input::LeftBracket);
        tap(&mut c, &mut t, Input::LeftBracket);
        assert_eq!(t.map.view.zoom, 16.875, "out: half as much again, with no end");
        assert!(!t.map.is_open(), "the brackets do not open it");
        // Each window draws with the shared scale: the ring round a man is its radius over the scale
        let w = Window { index: 0, rect: [0.0, 0.0, 155.0, 113.0], team: 0, selected: true, shows: None, pixel: 1.0 };
        let draws = t.map.draws(&[w], &[], &world_of(&sim(), &[]), &tables());
        assert!(draws.contains(&Draw::Fill { rect: [0.0, 0.0, 155.0, 113.0], colour: [1, 1, 1] }), "its background");
    }

    #[test]
    fn watch_next_steps_each_window_through_its_team_and_wraps() {
        let mut map = MapWindow::default();
        let teams = [team(0, &[0, 4, 5]), team(2, &[7, 8]), team(3, &[9])];
        map.order(MapOrder::WatchNext);
        map.frame(PageMode::Member, &teams, false);
        assert_eq!(map.watched(0, &teams[0]), 4);
        map.order(MapOrder::WatchNext);
        map.order(MapOrder::WatchNext);
        map.frame(PageMode::Member, &teams, false);
        assert_eq!(map.watched(0, &teams[0]), 0, "round to the first");
        // On the maps page every window steps through its own team; a team of one stays
        map.frame(PageMode::Maps, &teams, false);
        assert_eq!(map.watched(0, &teams[0]), 0, "a new page watches each team's own member");
        map.order(MapOrder::WatchNext);
        map.frame(PageMode::Maps, &teams, false);
        assert_eq!((map.watched(0, &teams[0]), map.watched(2, &teams[1]), map.watched(3, &teams[2])), (4, 8, 9));
    }

    #[test]
    fn the_maps_page_has_a_window_for_each_team_and_the_full_map_its_quarters() {
        let map = MapWindow::default();
        let teams = [team(1, &[0]), team(0, &[3])];
        let fit = Fit::panel([1920, 1080], [1920, 1080]);
        let w = map.windows(PageMode::Maps, &teams, Some(fit), [1920.0, 1080.0]);
        assert_eq!(w.iter().map(|w| (w.rect[0] - 640.0, w.team, w.selected, w.shows)).collect::<Vec<_>>(), vec![(3.0, 0, false, Some(1)), (132.0, 1, true, Some(0)), (261.0, 2, false, None), (390.0, 3, false, None)]);
        assert!(w.iter().all(|w| w.rect[2..] == [127.0, 113.0]));
        assert_eq!(full_rects(PageMode::Maps, [1920.0, 1080.0]), vec![[0.0, 0.0, 956.0, 536.0], [964.0, 0.0, 956.0, 536.0], [0.0, 544.0, 956.0, 536.0], [964.0, 544.0, 956.0, 536.0]]);
        assert_eq!(full_rects(PageMode::Member, [1280.0, 720.0]), vec![[0.0, 0.0, 1280.0, 720.0]]);
        // The orders page has no map in the panel, and one map on the whole screen
        assert!(map.windows(PageMode::Orders, &teams, Some(fit), [1920.0, 1080.0]).is_empty());
        assert_eq!(full_rects(PageMode::Orders, [1280.0, 720.0]), vec![[0.0, 0.0, 1280.0, 720.0]]);
    }

    #[test]
    fn the_four_maps_on_the_whole_window_are_its_quarters_and_none_covers_another() {
        for screen in [[640.0, 480.0], [2560.0, 1440.0]] {
            let [w, h] = screen;
            let q = full_rects(PageMode::Maps, screen);
            let (hw, hh) = (w / 2.0, h / 2.0);
            assert_eq!(q, [[0.0, 0.0], [hw + 4.0, 0.0], [0.0, hh + 4.0], [hw + 4.0, hh + 4.0]].map(|p| [p[0], p[1], hw - 4.0, hh - 4.0]));
            for (k, a) in q.iter().enumerate() {
                assert!(a[0] + a[2] <= w && a[1] + a[3] <= h, "{a:?} on {screen:?}");
                for b in &q[k + 1..] {
                    assert!(a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1], "{a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn the_full_map_rings_a_man_as_the_original_does_on_its_screen() {
        let sim = sim();
        let mut map = MapWindow::default();
        let teams = teams_of(&sim, 0, None);
        map.toggle();
        map.frame(PageMode::Member, &teams, false);
        let w = map.windows(PageMode::Member, &teams, None, [1920.0, 1080.0]);
        let d = map.draws(&w, &teams, &world_of(&sim, &[]), &tables());
        let rings: Vec<f32> = d.iter().filter_map(|d| match d { Draw::Circle { radius, .. } => Some(*radius), _ => None }).collect();
        assert_eq!(rings, vec![44.0], "44 pixels round the watched man, in the middle");
        assert!(d.iter().any(|d| matches!(d, Draw::Circle { centre: [960.0, 539.0], .. })));
        // The small map: 3 pixels
        map.toggle();
        let fit = Fit::panel([1920, 1080], [1920, 1080]);
        let w = map.windows(PageMode::Member, &teams, Some(fit), [1920.0, 1080.0]);
        let d = map.draws(&w, &teams, &world_of(&sim, &[]), &tables());
        assert!(d.iter().any(|d| matches!(d, Draw::Circle { radius, .. } if *radius == 3.0)));
    }

    #[test]
    fn the_map_window_draws_the_sensed_marks() {
        use rogue_reborn::equipment::parse_item;
        let mut sim = sim();
        let hb = std::rc::Rc::new(parse_item("ST_EQP_HBSENSOR\n\"HeartbeatSensor\"\nSpecial\n20\n\"a.rsb\"\n\"b.rsb\"\n\"original cross\"\n").unwrap());
        sim.give_items(0, &[(hb, 1)]);
        let mut t = tables();
        t.colours.insert("RSC_MAP_ENEMY".to_string(), [20, 20, 20]);
        t.colours.insert("RSC_MAP_NEUTRAL".to_string(), [21, 21, 21]);
        let near = |at: [f32; 3], terrorist: bool| rogue_reborn::sim::characters::Npc { pos: at, floor: at[1], terrorist, ..Default::default() };
        sim.npcs = vec![near([300.0, 0.0, -350.0], true), near([-300.0, 0.0, -350.0], false)];
        let mut map = MapWindow::default();
        let teams = teams_of(&sim, 0, None);
        map.frame(PageMode::Member, &teams, false);
        let fit = Fit::panel([1920, 1080], [1920, 1080]);
        let rings = |sim: &Sim, hard: bool, map: &MapWindow, full: bool| -> Vec<[u8; 3]> {
            let fit = (!full).then_some(fit);
            let w = map.windows(PageMode::Member, &teams, fit, [1920.0, 1080.0]);
            let mut world = world_of(sim, &[]);
            world.hard = hard;
            map.draws(&w, &teams, &world, &t).iter().filter_map(|d| match d { Draw::Circle { colour, .. } => Some(*colour), _ => None }).collect()
        };
        assert!(!rings(&sim, false, &map, false).iter().any(|c| [[20, 20, 20], [21, 21, 21]].contains(c)), "no sensor out: no one marked");
        sim.select_gadget(0);
        let small = rings(&sim, false, &map, false);
        assert!(small.contains(&[20, 20, 20]) && small.contains(&[21, 21, 21]), "terrorist enemy, hostage neutral: {small:?}");
        let hard = rings(&sim, true, &map, false);
        assert!(!hard.contains(&[20, 20, 20]) && hard.iter().filter(|c| **c == [21, 21, 21]).count() == 2, "on hard the sensed terrorist is neutral: {hard:?}");
        let mut full_map = MapWindow::default();
        full_map.toggle();
        full_map.frame(PageMode::Member, &teams, false);
        let full = rings(&sim, false, &full_map, true);
        assert!(full.contains(&[20, 20, 20]) && full.contains(&[21, 21, 21]), "the full map too: {full:?}");
    }

    #[test]
    fn a_finished_point_leaves_the_map_and_a_finished_plan_leaves_no_route() {
        let sim = sim();
        let go = |x: f32| Step::MoveTo { at: [x, 0.0, 0.0], flag: 1 };
        let mut squad = Squad::new(None);
        let plan = [go(0.0), Step::WaitFor { code: 0 }, go(1000.0), go(2000.0)];
        squad.set_plan(0, &plan, false);
        let mut cache = MapCache::default();
        let mut left = |squad: &Squad| cache.routes(&sim, Some(squad))[0].1.iter().map(|w| w.at[0]).collect::<Vec<_>>();
        assert_eq!(left(&squad), [0.0, 1000.0, 2000.0], "nothing done yet");
        // The first point is passed and the team waits there for its code: that point is gone
        let feet = [0.0, 0.0, 0.0];
        let never = [f32::NEG_INFINITY; 4];
        squad.team.player_cursor(feet, &never, 1.0, true);
        assert_eq!(left(&squad), [1000.0, 2000.0]);
        // The code comes and the rest is walked
        squad.team.player_cursor([1000.0, 0.0, 0.0], &[2.0, never[1], never[2], never[3]], 2.0, true);
        assert_eq!(left(&squad), [2000.0]);
        squad.team.player_cursor([2000.0, 0.0, 0.0], &never, 3.0, true);
        assert!(left(&squad).is_empty(), "the plan is done");
        // A new plan shows whole again
        squad.set_plan(0, &plan, false);
        assert_eq!(left(&squad).len(), 3);
    }

    fn sim() -> Sim {
        use rogue_reborn::collision::{CollisionWorld, Params};
        let level = std::rc::Rc::new(rogue_reborn::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = rogue_reborn::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]).unwrap();
        sim
    }

    fn world_of<'a>(sim: &'a Sim, routes: &'a [(u32, Vec<Waypoint>)]) -> MapWorld<'a> {
        MapWorld { sim, me: 0, squad: None, wires: &[], routes, hard: false }
    }

    /// The map's colours, each its own
    fn tables() -> Tables {
        let keys = ["RSC_MAP_BACKGROUND", "RSC_MAP_SHADOW", "RSC_MAP_WALL", "RSC_MAP_TEAM_BLUE", "RSC_MAP_TEAM_RED", "RSC_MAP_TEAM_GREEN", "RSC_MAP_TEAM_GOLD"];
        let mut t = Tables::default();
        for (i, k) in keys.iter().enumerate() {
            t.colours.insert(k.to_string(), [i as u8 + 1, i as u8 + 1, i as u8 + 1]);
        }
        t
    }

    #[test]
    fn modern_hud_small_map_follows_hud_map_setting_and_full_map_toggle() {
        assert!(map_drawn(0, true, false));
        assert!(!map_drawn(0, false, false));
        assert!(!map_drawn(0, true, true));
        assert!(map_drawn(1, false, false));
        let sim = sim();
        let teams = teams_of(&sim, 0, None);
        let mut map = MapWindow::default();
        map.frame(PageMode::Member, &teams, false);
        let small = map.windows_in(PageMode::Member, &teams, Some([10.0, 400.0, 279.0, 203.0]), [1920.0, 1080.0]);
        assert_eq!(small.len(), 1);
        assert_eq!(small[0].rect, [10.0, 400.0, 279.0, 203.0]);
        map.order(MapOrder::Toggle);
        let full = map.windows_in(PageMode::Member, &teams, Some([10.0, 400.0, 279.0, 203.0]), [1920.0, 1080.0]);
        assert_eq!(full[0].rect, [0.0, 0.0, 1920.0, 1080.0]);
    }

    #[test]
    fn a_blended_map_has_a_see_through_backing_and_the_boxes_frame_not_solid_black() {
        let w = Window { index: 0, rect: [0.0, 0.0, 155.0, 113.0], team: 0, selected: true, shows: None, pixel: 1.0 };
        let blend = map_view::Blend { fill: [39, 69, 110], fill_alpha: 0.47, line: [230, 230, 230], line_alpha: 0.43, line_px: 1.0, round: [0.0; 4] };
        let (map, world_sim) = (MapWindow::default(), sim());
        let d = map.draws_over(&[w], &[], &world_of(&world_sim, &[]), &tables(), Some(blend));
        let at = d.iter().position(|x| matches!(x, Draw::Fill { colour: [39, 69, 110], .. })).expect("the box colour backs it");
        assert_eq!(d[at - 1], Draw::Opacity(0.47), "see-through");
        assert!(d.contains(&Draw::Opacity(0.43)), "the frame at the boxes' line alpha");
        assert!(d.iter().any(|x| matches!(x, Draw::Fill { colour: [230, 230, 230], .. })), "the boxes' light line");
        assert!(!d.contains(&Draw::Fill { rect: [0.0, 0.0, 155.0, 113.0], colour: [1, 1, 1] }), "not the opaque background");
        assert!(!d.iter().any(|x| matches!(x, Draw::Fill { colour: [0, 0, 0], .. } | Draw::Shade { .. })));
    }

    #[test]
    fn a_wider_blended_map_shows_more_to_the_sides_at_the_same_scale() {
        let (map, world_sim) = (MapWindow::default(), sim());
        let teams = teams_of(&world_sim, 0, None);
        let scale = |width: f32| {
            let w = map.windows_in(PageMode::Member, &teams, Some([0.0, 0.0, width, 226.0]), [1920.0, 1080.0]);
            map.view_in(&w[0], true).units_per_pixel(w[0].rect[2])
        };
        assert!((scale(310.0) - map.view.units_per_pixel(310.0)).abs() < 1e-3, "the strip's shape is as it was");
        assert!((scale(465.0) - scale(310.0)).abs() < 1e-3);
    }

    #[test]
    fn a_blended_map_rounds_the_corners_the_boxes_round_and_leaves_the_square_ones() {
        let w = Window { index: 0, rect: [0.0, 0.0, 155.0, 113.0], team: 0, selected: true, shows: None, pixel: 1.0 };
        let blend = map_view::Blend { fill: [39, 69, 110], fill_alpha: 0.47, line: [230, 230, 230], line_alpha: 0.43, line_px: 1.0, round: [10.0, 0.0, 0.0, 10.0] };
        let (map, world_sim) = (MapWindow::default(), sim());
        let d = map.draws_over(&[w], &[], &world_of(&world_sim, &[]), &tables(), Some(blend));
        let covers = |colour: [u8; 3], x: f32, y: f32| d.iter().any(|d| matches!(d, Draw::Fill { rect: r, colour: c } if *c == colour && x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]));
        for c in [[39, 69, 110], [230, 230, 230]] {
            assert!(!covers(c, 0.5, 0.5), "the rounded top left corner pixel is outside");
            assert!(!covers(c, 0.5, 112.5), "the rounded bottom left corner pixel is outside");
        }
        assert!(covers([39, 69, 110], 77.5, 56.5), "the middle is backed");
        assert!(covers([39, 69, 110], 154.5, 0.5) && covers([39, 69, 110], 154.5, 112.5), "the square corners are whole");
        assert!(covers([230, 230, 230], 77.5, 0.5) && covers([230, 230, 230], 0.5, 56.5), "the frame runs along the edges");
        assert!(!covers([230, 230, 230], 77.5, 56.5), "and not across the middle");
    }
}
