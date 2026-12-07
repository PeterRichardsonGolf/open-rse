use std::collections::VecDeque;
use std::path::Path;
use std::time::Instant;
use rogue_reborn::lobby::{self, Chat, Gate, LobbyView};
use rogue_reborn::{map, sim};
use rogue_reborn::fov::half_view_tan;
use rogue_reborn::hud_layout::{HudLayout, project};
use rogue_reborn::net::client::Status;
use rogue_reborn::net::round::{Outcome, Phase, RoundState};
use rogue_reborn::net::watch::Pose;
use rogue_reborn::net::proto::{LobbyCommand, Setup};
use rogue_reborn::results::{Picked, ResultsView};
use rogue_reborn::ui::{Canvas, Pointer, Ui};
use crate::args::Args;
use rogue_reborn::hud_modern::{Facts, HudStyle, ModernLayout, Place, Reach, Stance, StatusStack, WaypointFacts, sentence_case};
use rogue_reborn::plan::Step;
use rogue_reborn::waypoint::{self, Cursor, Waypoint};
use crate::hud::{FlashLook, draw_flash_look, draw_hud, draw_debug_text, draw_tags};
use crate::modern_draw::{ModernArt, draw_modern, draw_modern_dev, draw_modern_tags};
use crate::render::assets::Assets;
use crate::session::Session;
use crate::state::{Timing, Toggles};
use crate::ui_gl::UiGl;
use crate::view::PlayerView;

// What is drawn over the world and answers the pointer and the keys: the lobby, the results, the
// chat, the kill feed and the lines for a debug dump
pub struct Overlay {
    // The lobby between rounds (see lobby.rs), drawn over everything with the original's art.
    // While it shows, the keys and mouse are its, and the pointer is free.
    pub ui: Ui,
    pub ui_gl: UiGl,
    // The modern HUD's fonts and pictures
    pub modern: ModernArt,
    pub gate: Gate,
    pub pointer_down: bool,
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
    pub recent_log: VecDeque<String>,
    // The latest kills, with when they leave the screen and their color
    pub feed: Vec<(f32, String, [f32; 3])>,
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
}

/// The route of the player's team's plan and the player's place along it
#[derive(Default)]
pub struct WaypointState {
    team: u32,
    plan: Vec<Step>,
    route: Vec<Waypoint>,
    cursor: Cursor,
    /// How many of the team's skips (`team.skips`) the cursor has gone on for
    skips_seen: u32,
    /// The point the HUD showed last, as its number along the route (from 1)
    shown: Option<usize>,
}

impl WaypointState {
    /// The route for this team's plan, with each point on the floor the teams walk to for it (see
    /// `waypoint::on_floor`), made again when the plan or the team changes
    fn sync(&mut self, team: u32, plan: &[Step], skips: u32, world: &rogue_reborn::collision::CollisionWorld) {
        if self.team != team || self.plan != plan {
            let mut route = waypoint::route(plan);
            waypoint::on_floor(&mut route, |x, z, top| world.ground_at(x, z, top));
            *self = WaypointState { team, plan: plan.to_vec(), route, cursor: Cursor::default(), skips_seen: skips, shown: None };
        }
    }
}

impl Overlay {
    /// The waypoint the HUD showed last, as its number along the route (from 1)
    pub fn waypoint_shown(&self) -> Option<usize> {
        self.waypoints.borrow().shown
    }

    pub fn new(joined: Option<&Setup>) -> Overlay {
        let ui = Ui::load(Path::new("data/font"));
        let ui_gl = UiGl::load(&ui, Path::new("data/bitmap"));
        let level_name = joined.map(|s| Path::new(&s.map).file_stem().map_or(s.map.clone(), |n| n.to_string_lossy().into_owned())).unwrap_or_default();
        let pair_names: Vec<String> = joined.map(|s| s.base_pairs.iter().map(|p| rogue_reborn::levels::game_text(&p.name).unwrap_or_else(|| p.name.clone())).collect()).unwrap_or_default();
        let mission = joined.and_then(|s| rogue_reborn::levels::mission_name(&s.map)).unwrap_or_else(|| level_name.clone());
        let uniform_names: [String; 2] = joined.map(|s| s.uniforms.clone().map(|u| lobby::uniform_name(&u))).unwrap_or_default();
        Overlay {
            ui,
            ui_gl,
            modern: ModernArt::load(),
            gate: Gate::default(),
            pointer_down: false,
            chat: Chat::default(),
            picked: Picked::default(),
            typed: Vec::new(),
            wheel: 0.0,
            last_cursor_pos: None,
            menu_pointer: None,
            recent_log: VecDeque::new(),
            feed: Vec::new(),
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
        }
    }
}

// What the HUD and the debug text read besides the loop's structs
pub struct HudPass<'a> {
    pub args: &'a Args,
    pub assets: &'a Assets,
    pub level: &'a map::Map,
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
    pub w: i32,
    pub h: i32,
    pub fps: f32,
    pub render_time: Instant,
    pub watch_pose: Option<Pose>,
    pub current_rooms: &'a [&'a str],
    pub drawn_rooms: &'a [String],
}

impl Overlay {
    // Returns the milliseconds the frame took to draw so far
    pub fn draw_hud_and_debug(&self, pass: HudPass, toggles: &Toggles, timing: &Timing, pview: &PlayerView, session: &Session) -> f32 {
        let overlay = self;
        let HudPass { args, assets, level, sim, me, team, squad, style, selected, game_time, w, h, fps, render_time, watch_pose, current_rooms, drawn_rooms } = pass;
        // Draw simple debug text overlay (upper-right)
        let render_ms = (render_time.elapsed().as_secs_f64() * 1000.0) as f32;
        let mut layout = HudLayout::new(w as f32, h as f32, toggles.hud_scale);
        // The modern HUD's panels are at the top corners, so the kill feed and the dev readouts
        // start below them
        let modern = ModernLayout::new(w as f32, h as f32, toggles.hud_scale, toggles.hud_max_aspect);
        if style == HudStyle::Modern {
            layout.feed_drop = modern.clear_of_top() * modern.scale / layout.scale;
        }
        let level_text = if !level.planning_levels.levels.is_empty() {
            format!("LEVEL: {}", toggles.planning_level_index)
        } else {
            String::from("LEVEL: -")
        };
        // Fixed steps with a screenshot show fixed numbers, so the picture repeats
        let steady = timing.fixed_step && args.screenshot.is_some();
        let fps_text = format!("FPS: {:.1}", if steady { 0.0 } else { fps });
        let render_text = format!("RENDER: {:.2} MS", if steady { 0.0 } else { render_ms });
        if toggles.first_person {
            let mut status = vec![
                format!("KILLS: {}", sim.players[me].kills),
                if sim.players[me].equipped_grenade { format!("{}: {}", sim.players[me].grenade_label().unwrap_or_else(|| "GRENADES".to_string()), sim.players[me].grenades_left) }
                    else {
                        // What is in hand, with its count
                        let name = sim.players[me].arms.weapon().map_or(String::new(), |w| format!("{}  ", w.display_name().to_ascii_uppercase()));
                        if sim.players[me].reload_until.is_some() { format!("{name}RELOADING") } else { format!("{name}AMMO: {}/{}{}", sim.players[me].ammo, sim.players[me].reserve, sim.players[me].arms.mode().map_or(String::new(), |m| format!(" {}", m.name()))) }
                    },
            ];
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
            }
            // Spike (mission rules): alone in a mission, count the terrorists still up and show the time
            let mission = if session.net.is_none() { mission_state(sim, team) } else { None };
            if let Some(m) = &mission {
                if let Some((out, total, lost)) = m.hostages {
                    status.insert(0, if lost > 0 { format!("HOSTAGES: {out}/{total}  LOST: {lost}") } else { format!("HOSTAGES: {out}/{total}") });
                }
                status.insert(0, format!("TIME: {}:{:02}", m.secs / 60, m.secs % 60));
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
                    Some(t) => format!("WATCHING {}  HEALTH: {:.0}", session.net.as_ref().map_or_else(|| format!("PLAYER {}", t + 1), |(c, _)| c.name_of(t)), sim.players[t].hp.ceil()),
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
            let over = mission.as_ref().and_then(end_banner);
            self.mission_over.set(over.is_some());
            let banner = over.unwrap_or(banner);
            let msg = if game_time < sim.players[me].message.1 { sim.players[me].message.0.as_str() } else { banner.as_str() };
            let marker = game_time < pview.hit_marker_until;
            let lines: Vec<(String, [f32; 3])> = overlay.feed.iter().map(|(_, text, color)| (text.clone(), *color)).collect();
            let dead = (session.net.is_some() || mission.is_some()) && sim.players[me].respawn_at.is_some();
            let meter = session.net.as_ref().filter(|_| toggles.lag_meter).map(|(client, _)| (&client.meter, session.net_clock.elapsed().as_secs_f64()));
            // The reticle's arms open as wide as the gun's spread, in the world view
            let p = &sim.players[me];
            let spread = if p.equipped_grenade { 0.0 } else { p.aim.angle.tan() / half_view_tan(toggles.world_fov(pview.aim)) * h as f32 / 2.0 };
            let name = if p.equipped_grenade { "grenade" } else { p.arms.weapon().or(assets.weapon_def.as_ref()).map_or("original cross", |w| w.reticle.as_str()) };
            // Watching, none of the player's own: no crosshair, red, whiteout or daze
            let own = watch_pose.is_none();
            let (veil, daze) = if own { (pview.whiteout(), pview.concussion.daze()) } else { (0.0, 0.0) };
            let reticle = assets.reticle_draw(name, spread, layout.scale).filter(|_| own);
            let drawn_status: &[String] = if style == HudStyle::Modern { &[] } else { &status };
            // The modern HUD never puts a message mid-screen: they stack at the top centre
            let centre_msg = if style == HudStyle::Modern { "" } else { msg };
            // A flashbang's dark, wash and afterimage: over the scene, under the HUD
            if own {
                // Without its picture there is no afterimage, and not a flat rectangle in its place
                let image = pview.afterimage.filter(|a| a.showing()).zip(assets.blind_spot_tex).map(|(a, tex)| (a.at, a.half, a.color(), tex));
                draw_flash_look(w, h, &FlashLook { dark: pview.flash_dark(), wash: pview.flash_wash(), image });
            }
            draw_hud(w, h, &layout, drawn_status, centre_msg, marker && own, veil, daze, &lines, dead && own, reticle.as_ref(), meter);
            // The player's own timed action: the original's completion bar (or, in the modern style, its box in the
            // bottom centre slot, held a moment full when the action completes)
            let bar_now = sim.action_bar(me).filter(|_| own && !pview.watch.watching());
            let bar_shown = bar_now.or_else(|| sim.action_bar_done(me).filter(|_| own && !pview.watch.watching() && style == HudStyle::Modern));
            let bar_line = rogue_reborn::action_bar::dump_line(bar_shown.map(|b| (b, if bar_now.is_some() { sim.action_source(me) } else { "done" })), rogue_reborn::weapon::texts());
            if style != HudStyle::Modern {
                if let Some(b) = bar_now {
                    let m = rogue_reborn::action_bar::par_scale(h as f32, toggles.hud_scale);
                    // No panel under the view yet: the view's bottom is the window's
                    crate::modern_draw::draw_par_bar(w, h, m, &b.id.label(rogue_reborn::weapon::texts()), b.fill, 480.0, &overlay.modern);
                }
                *overlay.hud_lines.borrow_mut() = vec![bar_line.clone()];
            }
            if style == HudStyle::Modern && own && !pview.watch.watching() {
                let mut facts = Facts::gather(sim, me, team, squad, assets.weapon_def.as_ref());
                facts.objective = mission.as_ref().filter(|m| !m.failed && !m.complete).and_then(|m| m.objective.clone());
                facts.panels = toggles.hud_panels;
                facts.action = bar_shown;
                facts.posture.stance = match toggles.hud_stance {
                    1 => Stance::Stand,
                    2 => Stance::Crouch,
                    3 => Stance::Prone,
                    _ => facts.posture.stance,
                };
                // The messages at the top centre: what the game says, a hostage lost, how the mission or the round stands
                {
                    let mut stack = overlay.status.borrow_mut();
                    let said = &sim.players[me].message;
                    // An order's words already show as the caption mid-screen: not twice
                    let ordered = squad.is_some_and(|s| s.order_caption(sim.time).is_some());
                    if game_time < said.1 && !ordered {
                        stack.push(&sentence_case(&said.0), said.1);
                    }
                    let lost = mission.as_ref().and_then(|m| m.hostages).map_or(0, |(_, _, lost)| lost);
                    if lost > overlay.hostages_lost.get() {
                        stack.push("A hostage has died", game_time + 6.0);
                    }
                    overlay.hostages_lost.set(lost);
                    let live = if over_text(&banner).is_empty() { String::new() } else { over_text(&banner) };
                    stack.set_live(Some(live));
                    facts.status = stack.lines(game_time);
                }
                // The plan's next point, and its caption while the player is on it; a team order's caption wins
                let (point, caption, wp_line) = overlay.waypoint_facts(sim, me, squad, pview, toggles, w, h, modern.scale, game_time);
                facts.waypoint = point.filter(|_| toggles.hud_waypoints && session.net.is_none());
                facts.caption = squad.and_then(|s| s.order_caption(sim.time)).map(str::to_string).or(caption.filter(|_| toggles.hud_waypoints));
                if let Some(wp) = facts.waypoint.as_mut() {
                    if facts.caption.is_some() || !toggles.hud_waypoint_action {
                        wp.action = None;
                    }
                }
                // What the use key would do
                if toggles.hud_context_icon && session.net.is_none() {
                    let look = rogue_reborn::sim::movement::forward(pview.camera.yaw, pview.camera.pitch);
                    let leads = team.iter().any(|&s| s != me && sim.players[s].respawn_at.is_none());
                    facts.context = sim.use_action(me, look, leads);
                }
                draw_modern(w, h, &modern, &facts, &rogue_reborn::hud_modern::mission_pairs(&status), &overlay.modern);
                // What the dump says of it
                let place = match overlay.modern.placed() {
                    Place::Dot { keep_out: true, .. } => "keepout",
                    Place::Dot { .. } => "dot",
                    Place::Arrow { .. } => "arrow",
                    Place::None => "none",
                };
                let context = match facts.context {
                    Some((a, Reach::Own)) => format!("{a:?} own"),
                    Some((a, Reach::Order)) => format!("{a:?} order"),
                    None => "none".to_string(),
                };
                *overlay.hud_lines.borrow_mut() = vec![
                    format!("waypoint: {}", wp_line.replace("{place}", place)),
                    format!("context: {context}"),
                    format!("caption: {}", facts.caption.as_deref().unwrap_or("none")),
                    format!("status: {}", if facts.status.is_empty() { "none".to_string() } else { facts.status.join(" | ") }),
                    format!("stance: {}", facts.posture.stance.name()),
                    bar_line.clone(),
                ];
            }
            // A tag over each selected teammate in sight, where his head is
            if own {
                let (half_tan, aspect) = (half_view_tan(toggles.world_fov(pview.aim)), w as f32 / h.max(1) as f32);
                let eye = sim.eye(me);
                let tags: Vec<([f32; 2], String)> = selected.iter().filter_map(|(slot, text)| {
                    let slot = *slot;
                    let feet = sim.players[slot].player.pos;
                    let head = [feet[0], feet[1] + 175.0, feet[2]];
                    let [x, y] = project(eye, pview.camera.yaw, pview.camera.pitch, head, half_tan, aspect)?;
                    let to = [head[0] - eye[0], head[1] - eye[1], head[2] - eye[2]];
                    let dist = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
                    let hidden = sim.world.raycast(eye, to.map(|v| v / dist), dist).is_some();
                    (!hidden && x.abs() < 1.0 && y.abs() < 1.0).then(|| ([(x * 0.5 + 0.5) * w as f32, (y * 0.5 + 0.5) * h as f32], text.clone()))
                }).collect();
                if style == HudStyle::Modern {
                    draw_modern_tags(w, h, &modern, &tags, &overlay.modern);
                } else {
                    draw_tags(w, h, &layout, &tags);
                }
            }
        }
        let rooms_text = if sim.culling {
            format!("ROOM: {} DRAWN: {}", current_rooms.join(" "), drawn_rooms.join(" "))
        } else {
            format!("ROOM: {} (CULLING OFF)", current_rooms.join(" "))
        };
        let demo_text = match (&session.recorder, &session.playback) {
            (Some(r), _) => format!("REC {:.0} S", r.ticks() as f32 * sim::TICK),
            (_, Some(p)) => {
                let (done, all) = p.progress();
                format!("DEMO {:.0}/{:.0} S", done as f32 * sim::TICK, all as f32 * sim::TICK)
            }
            _ => String::new(),
        };
        let net_text = session.net.as_ref().map_or(String::new(), |(c, _)| format!("NET: {:?} {} PLAYERS", c.status, sim.players.iter().filter(|p| p.active).count()).to_uppercase());
        let mut debug_lines: Vec<&str> = vec![&level_text, &fps_text, &render_text];
        if !net_text.is_empty() {
            debug_lines.push(&net_text);
        }
        if toggles.room_debug {
            debug_lines.push(&rooms_text);
        }
        if !demo_text.is_empty() {
            debug_lines.push(&demo_text);
        }
        // With --cinematic, captured pictures leave it out; the dump's text has it
        if !(args.cinematic && (args.screenshot.is_some() || toggles.dump_requested || toggles.clip.is_some())) {
            if style == HudStyle::Modern {
                // The modern HUD's readout is its own line in its own type, and only when asked for
                if toggles.hud_dev {
                    let first = format!("{fps_text}   {render_text}   {level_text}");
                    let lines: Vec<String> = std::iter::once(first).chain(debug_lines.iter().skip(3).map(|l| l.to_string())).map(|l| l.replace(": ", " ")).collect();
                    draw_modern_dev(w, h, &modern, &lines, toggles.hud_panels, &overlay.modern);
                }
            } else {
                draw_debug_text(w, h, &layout, &debug_lines);
            }
        }
        render_ms
    }

    // The waypoint the modern HUD draws, the caption of the point while the player is on it, and the
    // dump's line for it: the player's team's plan as it runs or as the player has walked it
    #[allow(clippy::too_many_arguments)]
    fn waypoint_facts(&self, sim: &sim::Sim, me: usize, squad: Option<&rogue_reborn::sim::squad::Squad>, pview: &PlayerView, toggles: &Toggles, w: i32, h: i32, scale: f32, now: f32) -> (Option<WaypointFacts>, Option<String>, String) {
        let none = "none, none, none, {place}, none".to_string();
        let p = &sim.players[me];
        let Some(squad) = squad.filter(|_| p.respawn_at.is_none() && !pview.watch.watching()) else { return (None, None, none) };
        let mut st = self.waypoints.borrow_mut();
        st.sync(squad.team.number, &squad.team.plan, squad.team.skips, &sim.world);
        let feet = p.player.pos;
        let WaypointState { route, cursor, skips_seen, shown, .. } = &mut *st;
        cursor.advance(route, feet, sim.time, squad.go_codes());
        // The player skipped a waypoint (the team's skip command): the cursor goes on for each
        for _ in *skips_seen..squad.team.skips {
            cursor.skip(route);
        }
        *skips_seen = squad.team.skips;
        let caption = cursor.caption(route, feet);
        // Following or held: the player's own place along the route; running the plan: the team's
        // step, which is the same point, on the floor as the cursor has it
        let running = !squad.team.follow;
        let point = if running { squad.team.current_point().and_then(|c| route.iter().find(|r| r.step == c.step).copied()) } else { route.get(cursor.next).copied() };
        *shown = None;
        let Some(point) = point else { return (None, None, none) };
        let total = route.len();
        let index = route.iter().position(|r| r.step == point.step).unwrap_or(0);
        *shown = Some(index + 1);
        let lifted = [point.at[0], point.at[1] + waypoint::LIFT, point.at[2]];
        let eye = sim.eye(me);
        let view = rogue_reborn::hud_layout::view_vector(eye, pview.camera.yaw, pview.camera.pitch, lifted);
        let dist = rogue_reborn::util::dist3(eye, lifted);
        let half_tan = half_view_tan(toggles.world_fov(pview.aim));
        let aspect = w as f32 / h.max(1) as f32;
        let spread_px = if p.equipped_grenade { 0.0 } else { p.aim.angle.tan() / half_tan * h as f32 / 2.0 };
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

    // The mission's end says how it went, for the moment before the debriefing comes
    #[test]
    fn the_end_of_a_mission_says_how_it_went_and_names_no_keys() {
        let state = |left, failed, secs| MissionState { total: 5, left, failed, complete: left == 0 && !failed, secs, hostages: None, objective: None, goals: Vec::new(), reason: None };
        let (done, lost, going) = (state(0, false, 91), state(2, true, 40), state(2, false, 40));
        let won = end_banner(&done).unwrap();
        assert!(won.contains("SUCCESSFUL") || won.contains("EGSW_SUCCESS"), "{won}");
        assert!(!won.contains("RESTART") && !won.contains("QUIT"));
        assert!(end_banner(&lost).unwrap().contains("FAILED"));
        assert_eq!(end_banner(&going), None);
    }

    #[test]
    fn the_last_one_standing_is_named_as_the_results_have_them() {
        let r = RoundState { phase: Phase::Results, number: 1, ends: None, wins: [0, 0], last: Some(Outcome::Survived(0)) };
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
