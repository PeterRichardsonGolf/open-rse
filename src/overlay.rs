use std::collections::VecDeque;
use std::path::Path;
use std::time::Instant;
use rogue_reborn::binds::Input;
use rogue_reborn::lobby::{self, Chat, Gate, LobbyView};
use rogue_reborn::sim;
use rogue_reborn::fov::half_view_tan;
use rogue_reborn::hud_layout::{HudLayout, project};
use rogue_reborn::net::client::Status;
use rogue_reborn::net::round::{Outcome, Phase, RoundState};
use rogue_reborn::net::watch::Pose;
use rogue_reborn::net::proto::{LobbyCommand, Setup};
use rogue_reborn::results::{Picked, ResultsView};
use rogue_reborn::ui::{Canvas, Pointer, Ui};
use crate::args::Args;
use rogue_reborn::hud_modern::{Facts, HudStyle, ModernLayout, Place, Reach, Stance, StatusStack, WaypointFacts, ModernParts, modern_parts, says_beside_order, sentence_case};
use rogue_reborn::plan::Step;
use rogue_reborn::waypoint::{self, Waypoint};
use crate::hud::{FlashLook, draw_flash_look, draw_hud, draw_tags};
use crate::modern_draw::{ModernArt, draw_modern, draw_modern_dev, draw_modern_messages, draw_modern_tags};
use crate::render::assets::Assets;
use crate::session::Session;
use crate::state::{Timing, Toggles};
use crate::ui_gl::UiGl;
use crate::view::PlayerView;
use rogue_reborn::strip::layout::{self, StripLayout};

/// The crosshair when the head cannot reach the point the view aims at (a setting of the camera we add)
const BLOCKED_RETICLE: [f32; 3] = [1.0, 0.8, 0.2];

// What is drawn over the world and answers the pointer and the keys: the lobby, the results, the
// chat, the kill feed and the lines for a debug dump
pub struct Overlay {
    /// What a split screen's server knows of this window
    pub told: crate::split::Told,
    // The lobby between rounds (see lobby.rs), drawn over everything with the original's art.
    // While it shows, the keys and mouse are its, and the pointer is free.
    pub ui: Ui,
    pub ui_gl: UiGl,
    // When the lobby's fonts were read (see `refresh_fonts`)
    fonts_read: FontsRead,
    // The modern HUD's fonts and pictures
    pub modern: ModernArt,
    pub gate: Gate,
    pub pointer_down: bool,
    // The input held over from the menus when the game began (see `Handover`)
    pub handover: crate::input::Handover,
    // The chat, for the whole game, what has been typed for it to say, and the wheel turned
    // over the lobby since the last frame
    pub chat: Chat,
    // Whom the results screen shows, by a click on their row
    pub picked: Picked,
    pub typed: Vec<LobbyCommand>,
    pub wheel: f32,
    pub last_cursor_pos: Option<(f64, f64)>,
    // Where the pointer is over the quick menu, in the window's units, since it last moved
    pub menu_pointer: Option<(f64, f64)>,
    pub recent_log: rogue_reborn::tally::RecentLog,
    // The latest kills, with when they leave the screen and their color
    pub feed: Vec<(f32, String, [f32; 3])>,
    /// The original's observer frame (its four corners), drawn over the view while the player watches
    observer_frame: Option<u32>,
    pub level_name: String,
    pub pair_names: Vec<String>,
    // The mission's name for the results, as the original's mission file has it
    pub mission: String,
    pub uniform_names: [String; 2],
    // The Steam Controller, read with the window's events
    pub pad: crate::pad_input::PadInput,
    // Whether the mission is over (complete or failed) as last drawn: the pad's face buttons then
    // restart or quit
    pub mission_over: std::cell::Cell<bool>,
    // The modern HUD's messages at the top centre, the hostages lost as last seen (a rise is a
    // message), where the player is along the plan, and what the dump says of the HUD
    pub status: std::cell::RefCell<StatusStack>,
    pub hostages_lost: std::cell::Cell<u32>,
    pub waypoints: std::cell::RefCell<WaypointState>,
    pub hud_lines: std::cell::RefCell<Vec<String>>,
    // The original's strip: its art, read when first drawn
    pub strip: std::cell::RefCell<crate::strip_gl::StripGl>,
    // The classic HUD's frame rate readout; the modern one's last own team, what it stood under and how many other
    // teams' boxes it stayed above, kept while watching or dead; and its bottom this frame, which the test card clears
    pub perf_classic: std::cell::RefCell<crate::perf_gl::PerfGl>,
    pub readout_place: std::cell::Cell<Option<(u32, f32, usize)>>,
    pub readout_bottom: std::cell::Cell<Option<f32>>,
    // The classic HUD's lines of mission plate text, and the start of the real time they are counted in
    pub plate_lines: std::cell::RefCell<rogue_reborn::strip::plate_text::PlateLines>,
    pub plate_clock: std::time::Instant,
    // The mission notice up, counted on the same clock
    pub notice: std::cell::RefCell<rogue_reborn::notice::Board>,
    // The modern HUD's team boxes flash by the strip's own rule, kept from frame to frame
    pub modern_flashes: std::cell::RefCell<rogue_reborn::strip::Flashes>,
    // The map windows' walls and the teams' routes, made when first drawn
    pub map_cache: std::cell::RefCell<crate::map_window::MapCache>,
}

/// The route of the player's team's plan. The place along it is the plan's own
/// (`TeamState::current_point`), never kept here: it goes on whichever HUD is drawn.
#[derive(Default)]
pub struct WaypointState {
    team: u32,
    plan: Vec<Step>,
    route: Vec<Waypoint>,
    /// The point the HUD showed last, as its number along the route (from 1)
    shown: Option<usize>,
}

impl WaypointState {
    /// The route for this team's plan, with each point on the floor the teams walk to for it (see
    /// `waypoint::on_floor`), made again when the plan or the team changes
    fn sync(&mut self, team: u32, plan: &[Step], world: &rogue_reborn::collision::CollisionWorld) {
        if self.team != team || self.plan != plan {
            let mut route = waypoint::route(plan);
            waypoint::on_floor(&mut route, |x, z, top| world.ground_at(x, z, top));
            *self = WaypointState { team, plan: plan.to_vec(), route, shown: None };
        }
    }
}

// The count of the game's file choices (`gamedata::changes`) something was read at
struct FontsRead(u64);

impl FontsRead {
    fn now() -> FontsRead {
        FontsRead(rogue_reborn::gamedata::changes())
    }

    // Whether a choice was made since; from then on it is read as now
    fn moved(&mut self) -> bool {
        let now = rogue_reborn::gamedata::changes();
        std::mem::replace(&mut self.0, now) != now
    }
}

impl Overlay {
    /// The lobby's, the results' and the console's fonts again when the language has been set
    /// since they were read: the config sets the saved language after the overlay is made, and
    /// the options can change it while the game runs
    pub fn refresh_fonts(&mut self) {
        if self.fonts_read.moved() {
            let fresh = Ui::load();
            self.ui.text = fresh.text;
            self.ui.big = fresh.big;
            self.ui_gl.reload_fonts(&self.ui);
        }
    }

    /// The waypoint the HUD showed last, as its number along the route (from 1)
    pub fn waypoint_shown(&self) -> Option<usize> {
        self.waypoints.borrow().shown
    }

    pub fn new(joined: Option<&Setup>) -> Overlay {
        let ui = Ui::load();
        let ui_gl = UiGl::load(&ui, Path::new("data/bitmap"));
        let level_name = joined.map(|s| Path::new(&s.map).file_stem().map_or(s.map.clone(), |n| n.to_string_lossy().into_owned())).unwrap_or_default();
        let pair_names: Vec<String> = joined.map(|s| s.base_pairs.iter().map(|p| rogue_reborn::levels::game_text(&p.name).unwrap_or_else(|| p.name.clone())).collect()).unwrap_or_default();
        let mission = joined.and_then(|s| rogue_reborn::levels::mission_name(&s.map)).unwrap_or_else(|| level_name.clone());
        let uniform_names: [String; 2] = joined.map(|s| s.uniforms.clone().map(|u| lobby::uniform_name(&u))).unwrap_or_default();
        Overlay {
            told: Default::default(),
            ui,
            ui_gl,
            fonts_read: FontsRead::now(),
            modern: ModernArt::load(),
            gate: Gate::default(),
            pointer_down: false,
            handover: Default::default(),
            chat: Chat::default(),
            picked: Picked::default(),
            typed: Vec::new(),
            wheel: 0.0,
            last_cursor_pos: None,
            menu_pointer: None,
            recent_log: Default::default(),
            feed: Vec::new(),
            observer_frame: observer_frame(),
            level_name,
            pair_names,
            mission,
            uniform_names,
            pad: Default::default(),
            mission_over: Default::default(),
            status: Default::default(),
            hostages_lost: Default::default(),
            waypoints: Default::default(),
            hud_lines: Default::default(),
            strip: Default::default(),
            perf_classic: Default::default(),
            readout_place: Default::default(),
            readout_bottom: Default::default(),
            plate_lines: Default::default(),
            plate_clock: std::time::Instant::now(),
            notice: Default::default(),
            modern_flashes: Default::default(),
            map_cache: Default::default(),
        }
    }
}

// What the HUD and the debug text read besides the loop's structs
pub struct HudPass<'a> {
    pub args: &'a Args,
    pub assets: &'a Assets,
    pub level: &'a dyn rogue_reborn::level::Level,
    pub sim: &'a sim::Sim,
    pub me: usize,
    // The slots of the player's team: the operative they control and those they may take over
    pub team: &'a [usize],
    pub squad: Option<&'a rogue_reborn::sim::squad::Squad>,
    pub style: HudStyle,
    // The teammates the player has selected, which get a tag: each one's slot and its text ("<1> name",
    // numbered in the order they were selected)
    pub selected: &'a [(usize, String)],
    pub game_time: f32,
    // The seconds the world moved on by since the last picture
    pub step_dt: f32,
    pub w: i32,
    pub h: i32,
    pub fps: f32,
    /// The last completed window of frame timings, for the panel
    pub perf: Option<rogue_reborn::perf_panel::Sample>,
    pub render_time: Instant,
    pub watch_pose: Option<Pose>,
    pub current_rooms: &'a [&'a str],
    pub drawn_rooms: &'a [String],
    /// The 3D view's rectangle in the window (x, y, width, height; y down), and the window coordinates a unit of
    /// the original's panel is (not framebuffer pixels: the window may have fewer points than the
    /// framebuffer has pixels)
    pub view: [i32; 4],
    pub unit: f32,
    // The framebuffer the strip is drawn on, and the original's video mode its units come from
    pub framebuffer: [i32; 2],
    pub mode: [u32; 2],
    /// What is in the player's hands, as the frame's gadgets were drawn with
    pub in_hand: &'a rogue_reborn::gadget::GadgetView,
}

/// Whether the operative the player has is down, the dead-operative screen: the original draws no
/// reticle there, until the player takes the next man over, when it is back at once (owner's observation of the original, 2026-12-12)
pub fn own_operative_down(sim: &sim::Sim, slot: usize) -> bool {
    sim.players.get(slot).is_some_and(|p| p.active && (p.respawn_at.is_some() || p.hp <= 0.0))
}

/// Whether the original's strip is drawn: in its style, alone in a game (a server's has none)
fn strip_shown(style: HudStyle, on_a_server: bool) -> bool {
    style == HudStyle::Original && !on_a_server
}

/// What of it is on screen at the view's size level: the whole panel, the small map and the ammo
/// in the corners, or nothing
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StripPart {
    Panel,
    Corners,
    Nothing,
}

fn strip_part(level: u8) -> StripPart {
    use rogue_reborn::viewport;
    if viewport::panel_shown(level) {
        StripPart::Panel
    } else if viewport::corners_shown(level) {
        StripPart::Corners
    } else {
        StripPart::Nothing
    }
}

/// What a waypoint over the classic HUD's view keeps clear of, in the window's pixels (left, top, right, bottom): the pieces
/// of a strip over the view, and with `corners` (the top of the small map and the ammo count that stand in the bottom corners
/// of a whole view, in framebuffer pixels) all of the window below it
fn strip_blocks(over: &[layout::Piece], corners: Option<f32>, window: [i32; 2], framebuffer: [i32; 2]) -> Vec<[f32; 4]> {
    let to = [0, 1].map(|k| window[k] as f32 / framebuffer[k].max(1) as f32);
    let mut out: Vec<[f32; 4]> = over.iter().map(|p| {
        let [x, y, w, h] = p.to.map(|v| v as f32);
        [x * to[0], y * to[1], (x + w) * to[0], (y + h) * to[1]]
    }).collect();
    out.extend(corners.map(|top| [0.0, top * to[1], window[0] as f32, window[1] as f32]));
    out
}

/// What the dump calls where a waypoint was put
fn place_name(place: Place) -> &'static str {
    match place {
        Place::Dot { keep_out: true, .. } => "keepout",
        Place::Dot { .. } => "dot",
        Place::Arrow { .. } => "arrow",
        Place::None => "none",
    }
}

/// The view's part above a strip drawn over it, `top` being the strip's top in framebuffer pixels
/// (none: no strip over the view), in the window's coordinates, `h` tall
fn view_above(view: [i32; 4], top: Option<i32>, h: i32, framebuffer_h: i32) -> [i32; 4] {
    let Some(top) = top else { return view };
    let top = (top as f32 * h as f32 / framebuffer_h.max(1) as f32).round() as i32;
    [view[0], view[1], view[2], (top - view[1]).clamp(1, view[3])]
}

/// The first lines of the status text: the kills, and what is in hand with its count and how it
/// fires, which the original's inventory window shows in its place when it is drawn
fn status_head(p: &sim::PlayerState, inventory_window: bool) -> Vec<String> {
    let mut status = vec![format!("KILLS: {}", p.kills)];
    if inventory_window {
        return status;
    }
    status.push(if p.equipped_grenade { format!("{}: {}", p.grenade_label().unwrap_or_else(|| "GRENADES".to_string()), p.grenades_left) }
        else {
            // What is in hand, with its count
            let name = p.arms.weapon().map_or(String::new(), |w| format!("{}  ", w.display_name().to_ascii_uppercase()));
            if p.reload_until.is_some() { format!("{name}RELOADING") } else { format!("{name}AMMO: {}/{}{}", p.ammo, p.reserve, p.arms.mode().map_or(String::new(), |m| format!(" {}", m.name()))) }
        });
    status
}

/// The words for the connection's state
fn connection_words(status: &rogue_reborn::net::client::Status) -> &'static str {
    use rogue_reborn::net::client::Status;
    match status {
        Status::Connecting => "CONNECTING",
        Status::Connected => "CONNECTED",
        Status::Refused(_) => "REFUSED",
        Status::Lost => "LOST",
        Status::SentAway(_) => "REMOVED",
    }
}

impl Overlay {
    // Returns the milliseconds the frame took to draw so far
    pub fn draw_hud_and_debug(&self, pass: HudPass, toggles: &Toggles, timing: &Timing, pview: &PlayerView, session: &Session) -> f32 {
        let overlay = self;
        let HudPass { args, assets, level, sim, me, team, squad, style, selected, game_time, step_dt, w, h, fps: _, perf, render_time, watch_pose, current_rooms, drawn_rooms, view, unit, framebuffer, mode, in_hand } = pass;
        // Draw simple debug text overlay (upper-right)
        let render_ms = (render_time.elapsed().as_secs_f64() * 1000.0) as f32;
        let mut layout = HudLayout::new(w as f32, h as f32, toggles.hud_scale);
        // The modern HUD's panels are at the top corners, so the kill feed and the dev readouts
        // start below them
        let modern = crate::modern_draw::window_layout(ModernLayout::new(w as f32, h as f32, toggles.hud_scale, toggles.hud_max_aspect), &overlay.modern);
        // What the frame rate readout must stand under: the order box, or the small map under it
        let mut readout_below = if toggles.hud_panels { rogue_reborn::hud_modern::TOP_H } else { let r = modern.rect(rogue_reborn::hud_modern::Panel::Team); r[1] + r[3] };
        if style == HudStyle::Modern {
            layout.feed_drop = modern.clear_of_top() * modern.scale / layout.scale;
        }
        // Fixed steps with a screenshot show dashes, so the picture repeats
        let steady = timing.fixed_step && args.screenshot.is_some();
        if toggles.first_person {
            // The original's inventory window says what is in hand (alone in a game: a server's has no strip)
            let strip_shown = strip_shown(style, session.net.is_some());
            let mut status = status_head(&sim.players[me], strip_shown);
            // The modern HUD has the gun's panel to say what is in hand
            if style == HudStyle::Modern {
                status.truncate(1);
            }
            if let Some(hp) = sim.players[me].target_hp {
                status.insert(0, format!("TARGET: {hp:.0}"));
            }
            if session.net.is_some() {
                let p = &sim.players[me];
                status.insert(0, if p.respawn_at.is_some() { "DEAD".to_string() } else { format!("HEALTH: {:.0}", p.hp.ceil()) });
                status.insert(1, format!("DEATHS: {}", p.deaths));
                // Played by a plan, it is a hunt together: the terrorists still up
                if !sim.seats.is_empty() {
                    let up = sim.npcs.iter().filter(|n| n.still_up()).count();
                    let secs = sim.time.max(0.0) as u32;
                    status.insert(0, format!("TIME: {}:{:02}", secs / 60, secs % 60));
                    status.splice(0..0, surrendered_line(sim));
                    status.insert(0, format!("TERRORISTS: {up}/{}", sim.npcs.iter().filter(|n| n.terrorist).count()));
                }
            }
            // Spike (mission rules): alone in a mission, count the terrorists still up and show the time
            let mission = if session.net.is_none() { mission_state(sim, team) } else { None };
            if let Some(m) = &mission {
                if let Some((out, total, lost)) = m.hostages {
                    status.insert(0, if lost > 0 { format!("HOSTAGES: {out}/{total}  LOST: {lost}") } else { format!("HOSTAGES: {out}/{total}") });
                }
                status.insert(0, format!("TIME: {}:{:02}", m.secs / 60, m.secs % 60));
                status.splice(0..0, surrendered_line(sim));
                status.insert(0, format!("TERRORISTS: {}/{}", m.left, m.total));
                // The objectives at the end; the one to do now before it, where the HUD has no line for it
                if m.failed || m.complete {
                    status.extend(goal_lines(m));
                } else if style != HudStyle::Modern {
                    status.extend(m.objective.iter().map(|o| format!("OBJECTIVE: {o}")));
                }
            }
            // Watching, who it is and how they are, in place of the player's own
            if pview.watch.watching() {
                status = vec![match pview.watch.target() {
                    Some(t) => format!("WATCHING {}  HEALTH: {:.0}", session.net.as_ref().map_or_else(|| sim.name_of(sim.occupant(t)), |(c, _)| c.name_of(t)), sim.players[t].hp.ceil()),
                    None if watch_pose.is_some() => "WATCHING".to_string(),
                    None => "NO ONE TO WATCH".to_string(),
                }];
            }
            let round = session.net.as_ref().map(|(c, _)| c.round).unwrap_or_default();
            if round.phase != Phase::Open {
                status.insert(0, format!("ROUND {}  BLUE {}  GOLD {}", round.number.max(1), round.wins[0], round.wins[1]));
                if let (Phase::Live, Some(ends)) = (round.phase, round.ends) {
                    let left = (ends - game_time).max(0.0).ceil() as u32;
                    status.insert(1, format!("TIME: {}:{:02}", left / 60, left % 60));
                }
            }
            let results = session.net.as_ref().and_then(|(c, _)| c.results.as_ref());
            let winner = results.and_then(|r| r.rows.get(r.winner? as usize)).map(|row| row.name.as_str());
            let banner = round_banner(&round, game_time, winner);
            // In a split screen's window, who paused the game and how the hunt went
            let couch: Vec<String> = match (crate::split::window(), session.net.as_ref()) {
                (Some(_), Some((client, _))) => {
                    crate::split::words(&round, me, &|s| client.name_of(s))
                }
                _ => Vec::new(),
            };
            let banner = if couch.is_empty() { banner } else if style == HudStyle::Modern { String::new() } else { couch.join("   ") };
            self.mission_over.set(mission.as_ref().is_some_and(|m| m.failed || m.complete));
            // With a mission's rules the notice says how it went; the terrorists only counted, this line does
            let banner = mission.as_ref().filter(|_| sim.mission_status().is_none()).and_then(end_banner).unwrap_or(banner);
            let msg = if game_time < sim.players[me].message.1 { sim.players[me].message.0.as_str() } else { banner.as_str() };
            let marker = game_time < pview.hit_marker_until;
            // The modern HUD says the feed's lines at the top centre with the other messages (events.rs)
            let lines: Vec<(String, [f32; 3])> = if style == HudStyle::Modern { Vec::new() } else { overlay.feed.iter().map(|(_, text, color)| (text.clone(), *color)).collect() };
            let dead = (session.net.is_some() || mission.is_some()) && sim.players[me].respawn_at.is_some();
            let meter = session.net.as_ref().filter(|_| toggles.lag_meter).map(|(client, _)| (&client.meter, session.net_clock.elapsed().as_secs_f64()));
            // The reticle's arms open as wide as the gun's spread, in the world view
            let p = &sim.players[me];
            // (and, for a crosshair made in the launcher, how much of it is more than at rest)
            let spread = if p.equipped_grenade { [0.0; 2] } else { rogue_reborn::reticle::spread_and_opening(sim.spread_and_rest(me), half_view_tan(toggles.world_fov(pview.aim)), view[3] as f32) };
            let split = toggles.crosshair_bloom == rogue_reborn::reticle::BLOOM_SPLIT;
            // The reticle is the one the item in hand names (the binoculars' range finder, a sensor's
            // or a kit's own), drawn at the original's size: the same on either HUD
            let name = if p.equipped_grenade { "grenade" } else if let Some(r) = in_hand.reticle.as_deref() { r } else { p.arms.weapon().or(assets.weapon_def.as_ref()).map_or("original cross", |w| w.reticle.as_str()) };
            // Watching (a teammate dead in a game online), none of the player's own: no crosshair, red,
            // whiteout or daze
            let own = watch_pose.is_none();
            let (veil, daze) = if own { (pview.whiteout(), pview.concussion.daze()) } else { (0.0, 0.0) };
            // The original's observer mode draws the reticle, and it follows the aim of the operative
            // watched, not the middle of the screen; the player's own third person does the same
            let observing = squad.as_ref().is_some_and(|s| s.observing());
            let reticle_shift = if let Some(at) = sim.players[me].auto_aim.target.map(|_| sim.players[me].auto_aim.at) {
                // On a target of AUTO-TARGETING's it rides on the aim's point
                crate::view::point_shift(sim, &pview.camera, toggles, args.view_dist, at, view, toggles.world_fov(pview.aim))
            } else if crate::view::reticle_follows_aim(toggles, observing) {
                crate::view::watched_aim_shift(sim, &pview.camera, toggles, args.view_dist, view, toggles.world_fov(pview.aim))
            } else {
                Some([0.0, 0.0])
            };
            let mut reticle = assets.reticle_draw(name, spread, split, layout.scale, in_hand.range).filter(|_| own && !toggles.reticle_hidden && reticle_shift.is_some() && !toggles.fixed_view() && !own_operative_down(sim, me))
                .and_then(|r| r.blink(&pview.blink, rogue_reborn::reticle::left_seen(sim.spread_left(me), sim.spread_closing(me), half_view_tan(toggles.world_fov(pview.aim)), view[3] as f32), step_dt));
            // Over the shoulder, a crosshair whose point the head cannot reach shows red
            if toggles.cam3p_active && !observing && crate::view::cam3p_blocked() {
                if let Some(r) = reticle.as_mut() {
                    r.marker_color = BLOCKED_RETICLE;
                    r.center_color = BLOCKED_RETICLE;
                }
            }
            // A mission plate's text takes the place of the status lines on the classic HUD
            let plate_up = strip_shown && !toggles.map.is_open() && overlay.plate_lines.borrow().up(overlay.plate_clock.elapsed().as_secs_f64());
            let drawn_status: &[String] = if style == HudStyle::Modern || plate_up { &[] } else { &status };
            // The modern HUD never puts a message mid-screen: they stack at the top centre
            let centre_msg = if style == HudStyle::Modern { "" } else { msg };
            // A flashbang's white and afterimage, and the wash of the setting `flash_wash`: over the
            // scene, under the HUD
            // Those of the man the view is on: the player's, or the one watched through his eyes
            {
                // Without its picture there is no afterimage, and not a flat rectangle in its place
                let sight = pview.sight();
                let image = sight.and_then(|s| s.afterimage).zip(assets.blind_spot_tex).map(|(a, tex)| (a.at, a.half, a.color(), tex));
                let wash = sight.filter(|_| toggles.flash_wash).map_or(0.0, |s| s.wash());
                draw_flash_look(w, h, view, &FlashLook { white: sight.is_some_and(|s| s.white()), wash, image });
            }
            draw_hud(w, h, &layout, drawn_status, centre_msg, marker && own, veil, daze, &lines, reticle.as_ref(), meter, style != HudStyle::Modern, view, reticle_shift.unwrap_or_default());
            // The strip over the view (hud_strip): its pieces on the screen, and what stands above it keeps above its top
            let level = rogue_reborn::viewport::level_of_setting(toggles.view_level);
            let over = if strip_shown && strip_part(level) == StripPart::Panel {
                let page = rogue_reborn::strip::PageMode::from_setting(toggles.action_page);
                layout::pieces(crate::shell_gl::Fit::PANEL_UNITS, StripLayout::from_name(toggles.hud_strip), framebuffer, mode, toggles.hud_strip_scale, page)
            } else {
                Vec::new()
            };
            let above = view_above(view, layout::top(&over), h, framebuffer[1]);
            // Watching (the original's observer mode): its frame and caption over the view
            if squad.as_ref().is_some_and(|s| s.observing()) {
                crate::hud::draw_observer(w, h, above, self.observer_frame, &text_of("AW_OBSERVER"));
            }
            // The original's inventory window and team column, along the bottom of the display
            let strip_line = strip_shown.then(|| {
                let mut facts = rogue_reborn::strip::StripFacts::gather(sim, me, team, squad, assets.weapon_def.as_ref());
                let facts_page = rogue_reborn::strip::PageMode::from_setting(toggles.action_page);
                facts.page.mode = facts_page;
                if let Some(orders) = facts.orders.as_mut() {
                    (orders.hover, orders.down) = (toggles.orders.pointing.hover, toggles.orders.pointing.down);
                }
                let line = facts.line();
                // The full map covers the strip; closed, the strip's map windows are drawn over the panel
                if !toggles.map.is_open() {
                    let hard = args.difficulty == rogue_reborn::mission::Difficulty::Hard;
                    match strip_part(level) {
                        StripPart::Panel => {
                            // Over the view it is drawn on a picture of its own, whose pieces then go on the screen
                            let picture = (!over.is_empty()).then(|| overlay.strip.borrow_mut().begin_over(layout::drawn_at(crate::shell_gl::Fit::PANEL_UNITS, &over))).flatten();
                            let (size, fit) = picture.unwrap_or_else(|| (framebuffer, crate::shell_gl::Fit::panel(framebuffer, mode)));
                            overlay.strip.borrow_mut().draw(facts, sim.time, size, fit);
                            overlay.draw_maps(toggles, sim, me, squad, session, hard, size, Some(fit), facts_page);
                            if picture.is_some() {
                                overlay.strip.borrow_mut().end_over(&over, toggles.hud_strip_opacity, framebuffer);
                            }
                        }
                        // The view takes the whole window: the one small map at the left, whatever the strip's
                        // page, and the ammo at the right
                        StripPart::Corners => {
                            overlay.strip.borrow_mut().draw_corner(&facts, framebuffer, mode);
                            overlay.draw_maps(toggles, sim, me, squad, session, hard, framebuffer, Some(crate::shell_gl::Fit::panel_at_left(framebuffer, mode)), rogue_reborn::strip::PageMode::Member);
                        }
                        StripPart::Nothing => {}
                    }
                    // The orders page's pointer, over everything of the strip
                    if let Some(at) = toggles.orders.arrow {
                        overlay.strip.borrow_mut().draw_pointer(at, sim.time, framebuffer, crate::shell_gl::Fit::panel(framebuffer, mode).scale);
                    }
                }
                line
            });
            // A replay's clock, at the top right
            if let Some(playback) = session.playback.as_ref().filter(|_| strip_shown) {
                overlay.strip.borrow_mut().draw_clock(playback.progress().0 as f32 * sim::TICK, framebuffer, mode);
            }
            // Stopped by `pause`, the view says it waits
            if toggles.waiting_shown(session.net.is_some()) {
                overlay.strip.borrow_mut().draw_waiting(view, framebuffer, mode);
            }
            // The mission plates' texts, at the top left of the view
            if strip_shown && !toggles.map.is_open() {
                let now = overlay.plate_clock.elapsed().as_secs_f64();
                overlay.strip.borrow_mut().draw_plate_text(&mut overlay.plate_lines.borrow_mut(), now, view, framebuffer, mode);
            }
            // The mission notice; the modern HUD says it with its other messages, below
            let notice = overlay.notice.borrow().shown(overlay.plate_clock.elapsed().as_secs_f64()).map(|n| rogue_reborn::notice::words(n, rogue_reborn::levels::game_text));
            if let Some(words) = notice.as_ref().filter(|_| style != HudStyle::Modern) {
                overlay.strip.borrow_mut().draw_notice(words, view, framebuffer, mode);
            }
            // The player's own timed action: the original's completion bar (or, in the modern style, its box in the
            // bottom centre slot, held a moment full when the action completes)
            // A man watched shows his door's bar, as the man played does
            let watched = pview.watch.target().filter(|_| pview.watch.watching());
            let bar_of = watched.unwrap_or(me);
            let bar_now = match watched {
                Some(t) => sim.action_bar(t).filter(|b| b.id == rogue_reborn::action_bar::ActionId::Door),
                None => sim.action_bar(me).filter(|_| own && !pview.watch.watching()),
            };
            let bar_shown = bar_now.or_else(|| sim.action_bar_done(me).filter(|_| own && !pview.watch.watching() && style == HudStyle::Modern));
            let bar_line = rogue_reborn::action_bar::dump_line(bar_shown.map(|b| (b, if bar_now.is_some() { sim.action_source(bar_of) } else { "done" })), &rogue_reborn::weapon::texts());
            if style != HudStyle::Modern {
                // The plan's next point over the view (hud_classic_waypoints), clear of what the strip draws there
                let mut waypoint_line = None;
                if toggles.hud_classic_waypoints && strip_shown && session.net.is_none() && !toggles.map.is_open() {
                    let (point, _, line) = overlay.waypoint_facts(sim, me, squad, pview, toggles, view, modern.scale, game_time);
                    let place = point.map_or(Place::None, |mut wp| {
                        if !toggles.hud_waypoint_action {
                            wp.action = None;
                        }
                        let corners = (strip_part(level) == StripPart::Corners).then(|| crate::shell_gl::Fit::panel(framebuffer, mode).offset[1]);
                        crate::modern_draw::draw_waypoint(w, h, &modern, view, &wp, &strip_blocks(&over, corners, [w, h], framebuffer), &overlay.modern)
                    });
                    waypoint_line = Some(format!("waypoint: {}", line.replace("{place}", place_name(place))));
                }
                if let Some(b) = bar_now {
                    let m = rogue_reborn::action_bar::par_scale(h as f32, toggles.hud_scale);
                    crate::modern_draw::draw_par_bar(w, h, m, toggles.hud_scale, &b.id.label(&rogue_reborn::weapon::texts()), b.fill, (above[1] + above[3]) as f32, unit, &overlay.modern);
                }
                // The map's line: the full map open or not, and the scale every window shares
                let map_line = strip_shown.then(|| format!("map: {}, zoom {:.2}", if toggles.map.is_open() { "full" } else { "strip" }, toggles.map.view.zoom));
                let over_line = (!over.is_empty()).then(|| format!("strip over the view: {}, {}", toggles.hud_strip, over.iter().map(|p| format!("{}+{} at {:?}", p.from, p.width, p.to)).collect::<Vec<_>>().join(", ")));
                *overlay.hud_lines.borrow_mut() = std::iter::once(bar_line.clone()).chain(waypoint_line).chain(over_line).chain(strip_line).chain(map_line).chain(notice.as_ref().map(|w| format!("notice: {} | {}", w[0], w[1]))).collect();
            }
            // The messages at the top centre: what the game says, a hostage lost, how the mission or the
            // round stands, and (events.rs) the falls and the chat
            let (messages, whole) = {
                let mut stack = overlay.status.borrow_mut();
                let said = &sim.players[me].message;
                // An order's words already show as the caption mid-screen: not twice (any other
                // message, before or after it, is said)
                let order = squad.and_then(|s| s.order_message(sim.time));
                if game_time < said.1 && says_beside_order(&said.0, said.1, order) {
                    stack.push(&sentence_case(&said.0), said.1, game_time);
                }
                let lost = mission.as_ref().and_then(|m| m.hostages).map_or(0, |(_, _, lost)| lost);
                if lost > overlay.hostages_lost.get() {
                    stack.push("A hostage has died", game_time + 6.0, game_time);
                }
                overlay.hostages_lost.set(lost);
                let live = if over_text(&banner).is_empty() { String::new() } else { over_text(&banner) };
                stack.set_live(Some(live));
                let (mut shown, mut whole) = (stack.shown(game_time), stack.whole());
                for line in notice.iter().flatten() {
                    let line = sentence_case(line);
                    whole.push(line.clone());
                    shown.push((line, 1.0));
                }
                for line in &couch {
                    whole.push(line.clone());
                    shown.push((line.clone(), 1.0));
                }
                (shown, whole)
            };
            let parts = modern_parts(own, pview.watch.watching());
            if style == HudStyle::Modern && parts == ModernParts::MessagesOnly {
                // Dead and looking about, or watching another: the messages, so a server's falls and
                // chat still show
                draw_modern_messages(w, h, &modern, &messages, &whole, &overlay.modern);
            }
            if style == HudStyle::Modern && parts == ModernParts::Whole {
                // A server tells its players of their teams, which are its own
                let told = session.told_of_teams();
                let mut facts = match told {
                    Some(told) => Facts::of_view(sim, me, team, Some(told), assets.weapon_def.as_ref()),
                    None => Facts::gather(sim, me, team, squad, assets.weapon_def.as_ref()),
                };
                // Alone with no team (Lone Wolf), the operator is the plan's; a server's game keeps "You"
                if let (None, None, Some(name)) = (session.net.as_ref(), squad, sim.given_name(me)) {
                    facts.operator = name.to_string();
                }
                facts.objective = mission.as_ref().filter(|m| !m.failed && !m.complete).and_then(|m| m.objective.clone());
                facts.panels = toggles.hud_panels;
                facts.action = bar_shown;
                facts.posture.stance = match toggles.hud_stance {
                    1 => Stance::Stand,
                    2 => Stance::Crouch,
                    3 => Stance::Prone,
                    _ => facts.posture.stance,
                };
                facts.status = messages.clone();
                facts.status_whole = whole.clone();
                // The plan's next point, and its caption while the player is on it; a team order's caption wins
                let (point, caption, wp_line) = overlay.waypoint_facts(sim, me, squad, pview, toggles, view, modern.scale, game_time);
                facts.waypoint = point.filter(|_| toggles.hud_waypoints && session.net.is_none());
                facts.caption = squad.and_then(|s| s.order_caption(sim.time)).map(str::to_string).or_else(|| told.and_then(|t| t.caption.clone())).or(caption.filter(|_| toggles.hud_waypoints));
                if let Some(wp) = facts.waypoint.as_mut() {
                    if facts.caption.is_some() || !toggles.hud_waypoint_action {
                        wp.action = None;
                    }
                }
                // What the use key would do
                if toggles.hud_context_icon && (session.net.is_none() || !sim.seats.is_empty()) {
                    let look = rogue_reborn::sim::movement::forward(pview.camera.yaw, pview.camera.pitch);
                    let leads = team.iter().any(|&s| s != me && sim.players[s].respawn_at.is_none());
                    facts.context = sim.use_action(me, look, leads);
                }
                readout_below = modern_team_box(&modern, &facts)[3];
                rogue_reborn::hud_modern::flash_blocks(&mut facts.others, &mut overlay.modern_flashes.borrow_mut(), sim.time);
                let (own_team, other_teams) = (facts.own_team, facts.others.len().min(3));
                draw_modern(w, h, &modern, &facts, &rogue_reborn::hud_modern::mission_rows(&status), &overlay.modern);
                // The small map (hud_map): bottom left, on the gun box, blended with the boxes
                if toggles.hud_map && session.net.is_none() && !toggles.map.is_open() {
                    let rect = modern_map_rect(&modern, &facts, w, h, framebuffer);
                    let blend = modern_blend(&modern, facts.own_team, framebuffer, w, rect);
                    overlay.draw_maps_in(toggles, sim, me, squad, session, args.difficulty == rogue_reborn::mission::Difficulty::Hard, framebuffer, Some(rect), Some(blend));
                }
                overlay.readout_place.set(Some((own_team, readout_below, other_teams)));
                // What the dump says of it
                let place = place_name(overlay.modern.placed());
                let context = match facts.context {
                    Some((a, Reach::Own)) => format!("{a:?} own"),
                    Some((a, Reach::Order)) => format!("{a:?} order"),
                    None => "none".to_string(),
                };
                *overlay.hud_lines.borrow_mut() = vec![
                    format!("waypoint: {}", wp_line.replace("{place}", place)),
                    format!("context: {context}"),
                    format!("caption: {}", facts.caption.as_deref().unwrap_or("none")),
                    format!("status: {}", if facts.status.is_empty() { "none".to_string() } else { facts.status.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" | ") }),
                    format!("stance: {}", facts.posture.stance.name()),
                    bar_line.clone(),
                ];
            }
            // A tag over each selected teammate in sight, where his head is
            if own {
                let (half_tan, aspect) = rogue_reborn::viewport::projection(view, toggles.world_fov(pview.aim));
                let eye = sim.eye(me);
                let tags: Vec<([f32; 2], String)> = selected.iter().filter_map(|(slot, text)| {
                    let slot = *slot;
                    let feet = sim.players[slot].player.pos;
                    let head = [feet[0], feet[1] + 175.0, feet[2]];
                    let [x, y] = project(eye, pview.camera.yaw, pview.camera.pitch, head, half_tan, aspect)?;
                    let to = [head[0] - eye[0], head[1] - eye[1], head[2] - eye[2]];
                    let dist = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
                    let hidden = sim.world.raycast(eye, to.map(|v| v / dist), dist).is_some();
                    (!hidden && x.abs() < 1.0 && y.abs() < 1.0).then(|| {
                        // In the window, from its top; the tags are placed up from its bottom
                        let [px, py] = rogue_reborn::viewport::ndc_to_window(view, [x, y]);
                        ([px, h as f32 - py], text.clone())
                    })
                }).collect();
                if style == HudStyle::Modern {
                    draw_modern_tags(w, h, &modern, &tags, &overlay.modern);
                } else {
                    draw_tags(w, h, &layout, &tags);
                }
            }
            // The full map, over the 3D view, the strip/modern HUD and everything on them
            if crate::map_window::map_drawn(toggles.hud_style, toggles.hud_map, session.net.is_some()) && toggles.map.is_open() {
                if strip_shown {
                    overlay.draw_maps(toggles, sim, me, squad, session, args.difficulty == rogue_reborn::mission::Difficulty::Hard, framebuffer, None, rogue_reborn::strip::PageMode::from_setting(toggles.action_page));
                } else {
                    overlay.draw_maps_in(toggles, sim, me, squad, session, args.difficulty == rogue_reborn::mission::Difficulty::Hard, framebuffer, None, None);
                }
            }
        }
        let ticks = |n: usize| n as f32 * sim::TICK;
        let clock = match (&session.recorder, &session.playback) {
            (Some(r), _) => Some(("RECORDING", rogue_reborn::perf_panel::replay_text(ticks(r.ticks()), None))),
            (_, Some(p)) => {
                let (done, all) = p.progress();
                Some(("REPLAY", rogue_reborn::perf_panel::replay_text(ticks(done), Some(ticks(all)))))
            }
            _ => None,
        };
        let online = session.net.as_ref().map(|(c, _)| (connection_words(&c.status), sim.players.iter().filter(|p| p.active).count()));
        let rooms = toggles.room_debug.then(|| {
            rogue_reborn::perf_panel::Rooms { current: current_rooms.iter().map(|r| r.to_string()).collect(), drawn: sim.culling.then(|| drawn_rooms.len()) }
        });
        let facts = rogue_reborn::perf_panel::Facts { sample: perf, steady, cap: args.max_fps, floor: (!level.planning_levels().levels.is_empty()).then_some(toggles.planning_level_index), online, rooms, clock };
        let readout = rogue_reborn::perf_panel::Mode::from_name(toggles.hud_dev);
        overlay.readout_bottom.set(None);
        // With --cinematic, captured pictures leave it out; the dump's text has it
        if !(args.cinematic && (args.screenshot.is_some() || toggles.dump_requested || toggles.clip.is_some())) {
            if style == HudStyle::Modern {
                // Watching or dead: the same place and the last own team's fill
                let (team, below, others) = overlay.readout_place.get().unwrap_or((squad.map_or(0, |s| s.viewed(me).team.number), readout_below, 0));
                overlay.readout_bottom.set(draw_modern_dev(w, h, &modern, readout, &facts, toggles.hud_panels, below, others, team, &overlay.modern));
            } else {
                // A replay's clock keeps the corner, for the whole replay
                let clock_unit = session.playback.is_some().then(|| crate::shell_gl::Fit::panel(framebuffer, mode).scale);
                overlay.perf_classic.borrow_mut().draw(&facts, readout, clock_unit, toggles.hud_scale, framebuffer);
            }
        }
        render_ms
    }

    /// The map windows of a page of the strip: the strip's own, placed by the panel's `fit`, or with
    /// the full map open its windows on the whole framebuffer
    #[allow(clippy::too_many_arguments)]
    fn draw_maps(&self, toggles: &Toggles, sim: &sim::Sim, me: usize, squad: Option<&rogue_reborn::sim::squad::Squad>, session: &Session, hard: bool, framebuffer: [i32; 2], fit: Option<crate::shell_gl::Fit>, page: rogue_reborn::strip::PageMode) {
        let teams = crate::map_window::teams_of(sim, me, squad);
        let windows = toggles.map.windows(page, &teams, fit, [framebuffer[0] as f32, framebuffer[1] as f32]);
        if windows.is_empty() {
            return;
        }
        let mut cache = self.map_cache.borrow_mut();
        cache.wires_for(&sim.level);
        let routes = cache.routes(sim, squad);
        let world = crate::map_window::MapWorld { sim, me, squad, wires: &cache.wires, routes: &routes, hard };
        self.strip.borrow_mut().draw_screen(|t| toggles.map.draws(&windows, &teams, &world, t), framebuffer);
    }

    /// The member-page map window placed at `small` in framebuffer pixels (modern HUD), or full
    /// screen when `toggles.map.is_open()`
    #[allow(clippy::too_many_arguments)]
    fn draw_maps_in(&self, toggles: &Toggles, sim: &sim::Sim, me: usize, squad: Option<&rogue_reborn::sim::squad::Squad>, session: &Session, hard: bool, framebuffer: [i32; 2], small: Option<[f32; 4]>, blend: Option<rogue_reborn::map_view::Blend>) {
        let page = rogue_reborn::strip::PageMode::Member;
        let teams = crate::map_window::teams_of(sim, me, squad);
        let windows = toggles.map.windows_in(page, &teams, small, [framebuffer[0] as f32, framebuffer[1] as f32]);
        if windows.is_empty() {
            return;
        }
        let mut cache = self.map_cache.borrow_mut();
        cache.wires_for(&sim.level);
        let routes = cache.routes(sim, squad);
        let world = crate::map_window::MapWorld { sim, me, squad, wires: &cache.wires, routes: &routes, hard };
        self.strip.borrow_mut().draw_screen(|t| toggles.map.draws_over(&windows, &teams, &world, t, blend), framebuffer);
    }

    // The waypoint the modern HUD draws, the caption of the point while the player is on it, and the
    // dump's line for it: the player's team's plan as it runs or as the player has walked it
    #[allow(clippy::too_many_arguments)]
    fn waypoint_facts(&self, sim: &sim::Sim, me: usize, squad: Option<&rogue_reborn::sim::squad::Squad>, pview: &PlayerView, toggles: &Toggles, view_rect: [i32; 4], scale: f32, now: f32) -> (Option<WaypointFacts>, Option<String>, String) {
        let none = "none, none, none, {place}, none".to_string();
        let p = &sim.players[me];
        let Some(squad) = squad.filter(|_| p.respawn_at.is_none() && !pview.watch.watching()) else { return (None, None, none) };
        // The team viewed: while watching, the player's own team is no one's
        let squad = squad.viewed(me);
        let mut st = self.waypoints.borrow_mut();
        st.sync(squad.team.number, &squad.team.plan, &sim.world);
        // A plan whose only point is its team's own start (a hunt's) has no points to show
        if squad.start_file.as_ref().is_some_and(|f| waypoint::only_the_start(&st.route, f.at)) {
            st.shown = None;
            return (None, None, none);
        }
        let feet = p.player.pos;
        let WaypointState { route, shown, .. } = &mut *st;
        // The plan's own place, on the floor as the route has it
        let running = !squad.team.follow;
        let point = squad.team.current_point().and_then(|c| route.iter().find(|r| r.step == c.step).copied());
        let caption = point.as_ref().and_then(|p| waypoint::caption(p, feet));
        *shown = None;
        let Some(point) = point else { return (None, None, none) };
        let total = route.len();
        let index = route.iter().position(|r| r.step == point.step).unwrap_or(0);
        *shown = Some(index + 1);
        let lifted = [point.at[0], point.at[1] + waypoint::LIFT, point.at[2]];
        let eye = sim.eye(me);
        let view = rogue_reborn::hud_layout::view_vector(eye, pview.camera.yaw, pview.camera.pitch, lifted);
        let dist = rogue_reborn::util::dist3(eye, lifted);
        let (half_tan, aspect) = rogue_reborn::viewport::projection(view_rect, toggles.world_fov(pview.aim));
        let spread_px = if p.equipped_grenade { 0.0 } else { p.aim.angle.tan() / half_tan * view_rect[3] as f32 / 2.0 };
        let action = point.action.map(|a| a.text());
        let line = format!("point {}/{} at ({:.0}, {:.0}, {:.0}), {}, {}, {{place}}, {}", index + 1, total, point.at[0], point.at[1], point.at[2], waypoint::distance_text(dist), action.as_deref().unwrap_or("none"), if running { "plan" } else { "follow" });
        let facts = WaypointFacts { view, dist, half_tan, aspect, half_fov: (half_tan * aspect).atan(), action, fades: point.action.is_none(), spread: spread_px / scale, now };
        (Some(facts), caption, line)
    }

    // Draws the lobby or the results over the whole window. Feeds the chat, which notes what
    // happens all game long. What is clicked and said is sent with the next tick. While the
    // console is open, the lobby does not see the pointer.
    pub fn draw_lobby(&mut self, session: &mut Session, sim: &sim::Sim, me: usize, game_time: f32, window: &glfw::Window, console_open: bool) {
        let overlay = self;
        if let Some((client, _)) = session.net.as_mut().filter(|(c, _)| c.status == Status::Connected && c.snapshots > 0) {
            let players: Vec<lobby::Player> = sim.players.iter().enumerate().filter(|(_, p)| p.active)
                .map(|(i, p)| lobby::Player { slot: i, joined: p.joined, side: p.side, name: client.name_of(i) })
                .collect();
            let ready = client.ready.clone();
            let mine = (me, sim.players[me].joined);
            let view = LobbyView {
                round: client.round, time: game_time, session: client.session, me, players: &players, continued: client.continued.contains(&mine),
                ready: &ready, level: &overlay.level_name, base_pairs: &overlay.pair_names, uniforms: [&overlay.uniform_names[0], &overlay.uniform_names[1]], results: client.results.as_ref(),
            };
            overlay.chat.watch(&view);
            let mut commands = std::mem::take(&mut overlay.typed);
            if overlay.gate.showing() {
                let (fw, fh) = window.get_framebuffer_size();
                let (ww, wh) = window.get_size();
                let (cx, cy) = window.get_cursor_pos();
                let at = if console_open { [-1.0, -1.0] } else { Canvas::fit([fw as f32, fh as f32]).pointer([cx, cy], [ww, wh], [fw, fh]) };
                overlay.ui.begin(Pointer { at, down: overlay.pointer_down, wheel: std::mem::take(&mut overlay.wheel) }, client.session.generation);
                match client.results.as_ref().filter(|_| client.round.phase == Phase::Debrief) {
                    Some(table) => {
                        let results = ResultsView {
                            results: table, time: game_time, me: mine, host: client.session.host == Some(me as u8), continued: &client.continued,
                            sent: !client.may_continue(), mission: &overlay.mission,
                        };
                        commands.extend(rogue_reborn::results::results(&mut overlay.ui, &results, &mut overlay.chat, &mut overlay.picked));
                    }
                    None => commands.extend(lobby::lobby(&mut overlay.ui, &view, &mut overlay.chat)),
                }
                let draws = overlay.ui.finish();
                overlay.ui_gl.draw(&overlay.ui, &draws, [fw, fh]);
            }
            for command in commands {
                if let Some(rec) = session.net_recorder.as_mut() {
                    rec.lobby(session.net_clock.elapsed().as_secs_f64(), command.clone());
                }
                client.lobby(command);
            }
        }
    }
}

#[cfg(test)]
mod banner_tests {
    use super::*;

    // The lobby's fonts are read again once the language (or anything the game's files depend on)
    // has been set since they were read: at the start, the saved language comes after them
    #[test]
    fn the_lobby_reads_its_fonts_again_after_a_language_is_set() {
        let mut read = FontsRead::now();
        assert!(!read.moved());
        // English again: the files read are the same, but the count of changes moves
        rogue_reborn::gamedata::set_language(0);
        assert!(read.moved());
        assert!(!read.moved());
    }

    // The mission's end says how it went, for the moment before the debriefing comes
    #[test]
    fn the_end_of_a_mission_says_how_it_went_and_names_no_keys() {
        let state = |left, failed, secs| MissionState { total: 5, left, failed, complete: left == 0 && !failed, secs, hostages: None, objective: None, goals: Vec::new(), reason: None };
        let (done, lost, going) = (state(0, false, 91), state(2, true, 40), state(2, false, 40));
        let won = end_banner(&done).unwrap();
        assert!(won.contains("SUCCESSFUL") || won.contains("EGSW_SUCCESS"), "{won}");
        assert!(!won.contains("RESTART") && !won.contains("QUIT"));
        // Without the game's text the key stands in for the words
        let failed = end_banner(&lost).unwrap();
        assert!(failed.contains("FAILED") || failed.contains("EGSW_FAILURE"), "{failed}");
        assert_eq!(end_banner(&going), None);
    }

    #[test]
    fn the_last_one_standing_is_named_as_the_results_have_them() {
        let r = RoundState { phase: Phase::Results, number: 1, ends: None, wins: [0, 0], last: Some(Outcome::Survived(0)), paused: None };
        // Whoever has slot 0 now, the banner names the winner the results kept
        assert_eq!(round_banner(&r, 0.0, Some("OriginalWinner")), "OriginalWinner WINS");
        // Before the results come, the slot
        assert_eq!(round_banner(&r, 0.0, None), "PLAYER 1 WINS");
    }
}

/// The line on screen for where the rounds are, or none while one is played. `winner` is the
/// last one standing in Survival, named as the round's results have them, whoever has their
/// slot by now.
fn round_banner(r: &RoundState, now: f32, winner: Option<&str>) -> String {
    let left = r.ends.map_or(0.0, |e| (e - now).max(0.0));
    match (r.phase, r.last) {
        (Phase::Open | Phase::Live, _) => String::new(),
        (Phase::Lobby, _) => "WAITING FOR THE ROUND TO START".to_string(),
        (Phase::Countdown, _) => format!("ROUND {} STARTS IN {}", r.number + 1, left.ceil() as u32),
        (Phase::Loading, _) => "WAITING FOR EVERYONE TO LOAD".to_string(),
        (Phase::Hold, _) => "GET READY".to_string(),
        (Phase::Results, Some(Outcome::Won(s))) => format!("{} WINS", format!("{s:?}").to_uppercase()),
        (Phase::Results, Some(Outcome::Survived(p))) => format!("{} WINS", winner.map_or_else(|| format!("PLAYER {}", p + 1), str::to_string)),
        (Phase::Results, Some(Outcome::Draw)) => "EVERYBODY LOST".to_string(),
        (Phase::Results, Some(Outcome::CalledOff)) => "ROUND CALLED OFF".to_string(),
        // Said large over the view
        (Phase::Results, Some(Outcome::HuntWon | Outcome::HuntLost)) => String::new(),
        // The results screen is up
        (Phase::Results, None) | (Phase::Debrief, _) => String::new(),
    }
}

/// The mission's end as a message for the modern HUD's top centre: its title in sentence case and the
/// keys that restart and quit; the round's banner as it is, in sentence case. Empty when there is none.
fn over_text(banner: &str) -> String {
    let parts: Vec<&str> = banner.split("    ").map(str::trim).filter(|p| !p.is_empty()).collect();
    match parts.split_first() {
        None => String::new(),
        Some((title, [])) => sentence_case(title),
        Some((title, keys)) => format!("{}    {}", sentence_case(title), keys.join("  ")),
    }
}

/// The state of a single-player mission, if the level has terrorists
struct MissionState {
    total: usize,
    left: usize,
    failed: bool,
    /// The victory conditions have been met (without them, no terrorist is left)
    complete: bool,
    /// Seconds played: frozen at the end, by the player's death or the last terrorist's
    secs: u32,
    /// Hostages out, in all and lost, when the mission has any
    hostages: Option<(u32, u32, u32)>,
    /// The objective to do now, as the string table says it
    objective: Option<String>,
    /// Every objective, as the string table says it, with where it stands
    goals: Vec<(String, rogue_reborn::objectives::State)>,
    /// Why the mission was lost, when its conditions say
    reason: Option<String>,
}

thread_local! {
    static TEXTS: std::cell::RefCell<std::collections::HashMap<String, String>> = Default::default();
}

/// The string table's text for an id, in capitals as the HUD draws, kept after the first time
fn text_of(id: &str) -> String {
    TEXTS.with(|t| t.borrow_mut().entry(id.to_string()).or_insert_with(|| rogue_reborn::levels::game_text(id).unwrap_or_else(|| id.to_string()).to_ascii_uppercase()).clone())
}

/// The original's observer frame picture, its key colour clear (none without the file)
fn observer_frame() -> Option<u32> {
    let path = rogue_reborn::util::find_named(Path::new("data/bitmap"), "observerframe.rsb")?;
    let tex = rogue_reborn::rsb::read(&path).inspect_err(|e| eprintln!("{e:#}: watching shows no frame")).ok()?;
    crate::opengl::upload_rgba_to_gl(tex.width, tex.height, &tex.to_rgba8_keyed(rogue_reborn::ui::Art::KEY))
}

/// The line shown the moment the mission is over, before the debriefing comes: how it went, in
/// the results' words
fn end_banner(m: &MissionState) -> Option<String> {
    if m.failed {
        Some(text_of("EGSW_FAILURE"))
    } else if m.complete {
        Some(text_of("EGSW_SUCCESS"))
    } else {
        None
    }
}

/// The objectives as lines for the end of the mission: each met, failed or left, and why it was lost
fn goal_lines(m: &MissionState) -> Vec<String> {
    use rogue_reborn::objectives::State;
    let mut lines: Vec<String> = m.goals.iter().map(|(text, state)| match state {
        State::Met => format!("MET: {text}"),
        State::Failed => format!("FAILED: {text}"),
        _ => format!("NOT DONE: {text}"),
    }).collect();
    lines.extend(m.reason.iter().filter(|_| m.failed).map(|r| format!("LOST: {r}")));
    lines
}

/// The count of those who gave up, under the terrorists still up; none while nobody has
fn surrendered_line(sim: &sim::Sim) -> Option<String> {
    Some(sim.terrorists_surrendered()).filter(|&n| n > 0).map(|n| format!("SURRENDERED: {n}"))
}

// The mission is failed when its conditions say, or when every operative of the player's team is
// down, not before. With the mission's rules (`Sim::rules`) the conditions decide; without them
// the terrorists are counted.
fn mission_state(sim: &sim::Sim, team: &[usize]) -> Option<MissionState> {
    if let Some(s) = sim.mission_status() {
        use rogue_reborn::objectives::Outcome;
        return Some(MissionState {
            total: s.terrorists_total,
            left: s.terrorists_left,
            failed: matches!(s.outcome, Outcome::Failed(_)),
            complete: s.outcome == Outcome::Complete,
            secs: s.secs,
            hostages: (s.hostages_total > 0).then_some((s.hostages_out, s.hostages_total, s.hostages_dead)),
            objective: s.objective.as_deref().map(text_of),
            goals: s.goals.iter().map(|(id, st)| (text_of(id), *st)).collect(),
            reason: s.failure.as_deref().map(text_of),
        });
    }
    use rogue_reborn::combat::NpcState;
    let terrorists: Vec<_> = sim.npcs.iter().filter(|n| n.mind.is_some()).collect();
    if terrorists.is_empty() {
        return None;
    }
    let down = |n: &&rogue_reborn::sim::characters::Npc| matches!(n.health.state, NpcState::Dead { .. });
    let left = terrorists.iter().filter(|n| !down(n)).count();
    let failed = team.iter().all(|&s| sim.players[s].respawn_at.is_some());
    // The end time: when the last of the team fell, or when the last terrorist did
    let end = if failed {
        team.iter().filter_map(|&s| sim.players[s].respawn_at).reduce(f32::max)
    } else if left == 0 {
        terrorists.iter().filter_map(|n| match n.health.state { NpcState::Dead { start, .. } => Some(start), _ => None }).reduce(f32::max)
    } else {
        None
    };
    Some(MissionState { total: terrorists.len(), left, failed, complete: left == 0, secs: end.unwrap_or(sim.time).max(0.0) as u32, hostages: None, objective: None, goals: Vec::new(), reason: None })
}

/// What the music needs of a single-player mission: whether the player's own operative `me` is
/// down (the original's sting plays for that and nothing else: not a fight, a contact or a
/// teammate), and how the mission ended, once it has. `fell` says his operative was killed this
/// frame (the next of the team may have taken over by now). A game on a server has neither.
pub fn mission_music(sim: &sim::Sim, team: &[usize], me: usize, fell: bool, online: bool) -> (bool, Option<rogue_reborn::music::End>) {
    if online {
        return (false, None);
    }
    let down = fell || sim.players.get(me).is_some_and(|p| p.active && p.respawn_at.is_some());
    let end = mission_state(sim, team).and_then(|m| {
        if m.failed {
            Some(rogue_reborn::music::End::Lost)
        } else if m.complete {
            Some(rogue_reborn::music::End::Won)
        } else {
            None
        }
    });
    (down, end)
}

#[cfg(test)]
mod mission_tests {
    use super::*;

    #[test]
    fn what_stands_above_the_strip_keeps_above_its_top() {
        assert_eq!(view_above([0, 0, 1920, 1080], None, 1080, 1080), [0, 0, 1920, 1080]);
        assert_eq!(view_above([0, 0, 1920, 1080], Some(958), 1080, 1080), [0, 0, 1920, 958]);
        // A window with half as many points as the framebuffer has pixels
        assert_eq!(view_above([0, 0, 960, 540], Some(958), 540, 1080), [0, 0, 960, 479]);
    }
    use rogue_reborn::sim::aim::MP5K;
    use rogue_reborn::sim::characters::Npc;
    use rogue_reborn::sim::terrorist::Mind;
    use rogue_reborn::mission::Alertness;

    #[test]
    fn the_mission_is_failed_only_when_the_whole_team_is_down() {
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        let spawns = rogue_reborn::demo::player_spawns(3);
        for p in &spawns {
            sim.add_player(*p).unwrap();
        }
        sim.npcs.push(Npc { mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)), ..Npc::default() });
        let team = [0, 1, 2];
        assert!(!mission_state(&sim, &team).unwrap().failed);
        // The player falls: the team goes on, and the time with it
        sim.players[0].respawn_at = Some(3.0);
        sim.time = 10.0;
        let m = mission_state(&sim, &team).unwrap();
        assert!(!m.failed && m.secs == 10 && m.left == 1, "{} {} {}", m.failed, m.secs, m.left);
        sim.players[1].respawn_at = Some(5.0);
        assert!(!mission_state(&sim, &team).unwrap().failed);
        // The last one falls: failed, with the clock stopped at the last to fall
        sim.players[2].respawn_at = Some(8.0);
        sim.time = 20.0;
        let m = mission_state(&sim, &team).unwrap();
        assert!(m.failed && m.secs == 8);
    }

    #[test]
    fn the_music_hears_only_the_player_going_down_and_then_the_end() {
        use rogue_reborn::music::End;
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        for p in &rogue_reborn::demo::player_spawns(3) {
            sim.add_player(*p).unwrap();
        }
        sim.npcs.push(Npc { mind: Some(Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, MP5K, 30, 3)), ..Npc::default() });
        let team = [0, 1, 2];
        // An alert terrorist after the player is no event for the music: no contact sting
        sim.npcs[0].mind.as_mut().unwrap().target = Some(0);
        assert_eq!(mission_music(&sim, &team, 0, false, false), (false, None));
        // A teammate goes down: not the player
        sim.players[1].respawn_at = Some(1.0);
        assert_eq!(mission_music(&sim, &team, 0, false, false), (false, None));
        // The player's operative falls this frame, and the next has taken over (me is now 2)
        assert_eq!(mission_music(&sim, &team, 2, true, false), (true, None));
        // He is down and stays so
        sim.players[0].respawn_at = Some(2.0);
        assert_eq!(mission_music(&sim, &team, 0, false, false), (true, None));
        // On a server the music has no mission
        assert_eq!(mission_music(&sim, &team, 0, true, true), (false, None));
        sim.players[0].respawn_at = None;
        sim.players[1].respawn_at = None;
        // The last terrorist falls: the mission is won, and that is no sting
        sim.npcs[0].health.state = rogue_reborn::combat::NpcState::Dead { motion: "thdu_1", start: 2.0 };
        assert_eq!(mission_music(&sim, &team, 0, false, false), (false, Some(End::Won)));
        // A level with no terrorists (the shooting range) has no end
        sim.npcs.clear();
        assert_eq!(mission_music(&sim, &team, 0, false, false), (false, None));
        // The whole team down: lost, and the player is down
        sim.npcs.push(Npc { mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)), ..Npc::default() });
        for (i, p) in sim.players.iter_mut().enumerate() {
            p.respawn_at = Some(1.0 + i as f32);
        }
        assert_eq!(mission_music(&sim, &team, 0, false, false), (true, Some(End::Lost)));
    }
}

/// The order box's corners in units, as the modern HUD draws it for `facts`: the coloured box
/// (grown for the sniper line) with panels, else the bare block's
pub fn modern_team_box(modern: &ModernLayout, facts: &Facts) -> [f32; 4] {
    use rogue_reborn::hud_modern::{Panel, PITCH, T2};
    if facts.panels {
        let mut b = modern.panel_boxes(0.0, 0.0, false, 0);
        if facts.snipers_hold {
            b.add_sniper_row();
        }
        b.team
    } else {
        let r = modern.rect(Panel::Team);
        [r[0], r[1], r[0] + r[2], if facts.snipers_hold { T2 + PITCH } else { r[1] + r[3] }]
    }
}

/// Where the small map sits on the modern HUD, in framebuffer pixels: bottom left, directly on the
/// gun box and left-aligned with it; its edges on whole pixels, as the boxes' are
pub fn modern_map_rect(modern: &ModernLayout, facts: &Facts, w: i32, h: i32, fb: [i32; 2]) -> [f32; 4] {
    use rogue_reborn::hud_modern::Panel;
    let r = if facts.panels {
        modern.small_map_in(&modern.panel_boxes(0.0, 0.0, false, 0))
    } else {
        let (gun, mission) = (modern.rect(Panel::Weapon), modern.rect(Panel::Mission));
        modern.small_map([gun[0], gun[1], gun[0] + gun[2], gun[1] + gun[3]], modern.rect(Panel::Team)[2], mission[1] + mission[3])
    };
    let sx = modern.scale * (fb[0] as f32 / w.max(1) as f32);
    let sy = modern.scale * (fb[1] as f32 / h.max(1) as f32);
    let [x0, y0, x1, y1] = [r[0] * sx, r[1] * sy, (r[0] + r[2]) * sx, (r[1] + r[3]) * sy].map(f32::round);
    [x0, y0, x1 - x0, y1 - y0]
}

/// The small map's backing and frame: the modern boxes' own fill colour and see-through alpha, their
/// thin light line, and their corner rounding where a corner of the map `rect` (framebuffer pixels:
/// x, y, w, h) stands free of the area the boxes are set in. `w` is the window's width, `fb` the
/// framebuffer's size.
pub fn modern_blend(modern: &ModernLayout, team: u32, fb: [i32; 2], w: i32, rect: [f32; 4]) -> rogue_reborn::map_view::Blend {
    use rogue_reborn::hud_modern::{free_corners, team_fill, BOX_CORNER, PANEL_ALPHA, PANEL_LINE};
    let [l0, l1, l2, la] = PANEL_LINE;
    let px = fb[0] as f32 / w.max(1) as f32;
    let s = modern.scale * px;
    let area = [modern.left() * s, 0.0, modern.right() * s, fb[1] as f32];
    let round = (BOX_CORNER * s).round();
    let free = free_corners([rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]], area);
    rogue_reborn::map_view::Blend {
        fill: team_fill(team),
        fill_alpha: PANEL_ALPHA as f32 / 255.0,
        line: [l0, l1, l2],
        line_alpha: la as f32 / 255.0,
        line_px: rogue_reborn::hud_modern::line_weight(s),
        round: free.map(|f| if f { round } else { 0.0 }),
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;

    // The original's inventory window says what is in hand: the status text keeps the kills and
    // the lines the other code adds, and not the gun's line
    #[test]
    fn the_modern_style_draws_no_strip() {
        assert!(!strip_shown(HudStyle::Modern, false));
        assert!(!strip_shown(HudStyle::Original, true));
        assert!(strip_shown(HudStyle::Original, false));
    }

    #[test]
    fn a_view_that_takes_the_whole_window_has_no_panel_over_it() {
        assert_eq!([1, 8, 9, 10].map(strip_part), [StripPart::Panel, StripPart::Panel, StripPart::Corners, StripPart::Nothing]);
    }

    #[test]
    fn the_status_text_no_longer_carries_the_weapon_line() {
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        sim.add_player(rogue_reborn::demo::player_spawns(1)[0]).unwrap();
        let p = &sim.players[0];
        let text = status_head(p, false);
        assert_eq!(text.len(), 2);
        assert!(text[0].starts_with("KILLS") && text[1].contains("AMMO"), "{text:?}");
        assert_eq!(status_head(p, true), vec!["KILLS: 0".to_string()]);
    }

    #[test]
    fn the_small_maps_corners_round_by_the_boxes_radius_where_they_stand_free_of_the_window_edge() {
        use rogue_reborn::hud_modern::{BOX_CORNER, DEFAULT_MAX_ASPECT};
        for [w, h] in [[1920, 1080], [1280, 720]] {
            let m = ModernLayout::new(w as f32, h as f32, 1.0, DEFAULT_MAX_ASPECT);
            // The box's own rounding in pixels, where the stock box's corner is 5.5 units
            let round = (BOX_CORNER * m.scale).round();
            let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
            sim.add_player(rogue_reborn::demo::player_spawns(1)[0]).unwrap();
            let mut facts = Facts::gather(&sim, 0, &[0], None, None);
            facts.panels = true;
            let rect = modern_map_rect(&m, &facts, w, h, [w, h]);
            let b = modern_blend(&m, 0, [w, h], w, rect);
            // On the gun box, which runs to the window's left edge: the left corners are on the edge, the right two free
            assert_eq!(b.round, [0.0, round, round, 0.0], "{w}x{h}");
        }
    }

    #[test]
    fn the_order_box_grows_only_while_snipers_hold_fire() {
        let m = ModernLayout::new(1920.0, 1080.0, 1.0, rogue_reborn::hud_modern::DEFAULT_MAX_ASPECT);
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        sim.add_player(rogue_reborn::demo::player_spawns(1)[0]).unwrap();
        let mut facts = Facts::gather(&sim, 0, &[0], None, None);
        facts.panels = true;
        let plain = m.panel_boxes(0.0, 0.0, false, 0).team;
        assert_eq!(modern_team_box(&m, &facts), plain, "free fire: no line, no growth");
        facts.snipers_hold = true;
        let grown = modern_team_box(&m, &facts);
        assert_eq!(grown[..3], plain[..3]);
        assert!(grown[3] > plain[3], "hold fire: one row more");
    }
}

#[cfg(test)]
mod waypoint_tests {
    use super::*;

    #[test]
    fn a_waypoint_keeps_clear_of_the_classic_strips_pieces_in_the_windows_own_pixels() {
        // A window of 960 x 540 with twice the pixels: two pieces along the bottom
        let over = [layout::Piece { from: 0, width: 200, to: [0, 958, 200, 122] }, layout::Piece { from: 440, width: 200, to: [1720, 958, 200, 122] }];
        assert_eq!(strip_blocks(&over, None, [960, 540], [1920, 1080]), [[0.0, 479.0, 100.0, 540.0], [860.0, 479.0, 960.0, 540.0]]);
        // The view over the whole window, with the map and the ammo in its bottom corners
        assert_eq!(strip_blocks(&[], Some(958.0), [1920, 1080], [1920, 1080]), [[0.0, 958.0, 1920.0, 1080.0]]);
        // The view that ends at the strip has nothing over it
        assert!(strip_blocks(&[], None, [1920, 1080], [1920, 1080]).is_empty());
    }
}
