use glfw::{CursorMode, WindowEvent};
use rogue_reborn::binds::{Action, Input};
use rogue_reborn::config::ConfigFile;
use rogue_reborn::console::{ClientCommand, Console, Target};
use rogue_reborn::gesture::{Gesture, Source, TapKind};
use rogue_reborn::net::client::Status;
use rogue_reborn::pad::PadOut;
use rogue_reborn::prompt::{self, ClipKey, Clipboard, Prompt};
use rogue_reborn::testrun::Handled;
use crate::args::Args;
use crate::camera::Camera;
use crate::capture::CLIP_SECONDS;
use crate::keys::{button_input, key_input};
use crate::opengl::*;
use crate::overlay::Overlay;
use crate::scene::Scene;
use crate::session::Session;
use crate::state::{bound_zoom_release, Pressed, Timing, Toggles};
use crate::testrun_client::TestRunClient;
use crate::view::PlayerView;

// What the window events read besides the loop's structs
pub struct InputPass<'a> {
    pub args: &'a Args,
    pub base_speed: f32,
}

// How long a press of the aim button can last and still be a tap of the zoom button, in seconds
pub const ZOOM_TAP: f32 = 0.2;

// What the aim button's edge does to the zoom, as (step, release). Without hold to zoom a press let
// go inside `ZOOM_TAP` is a step and a longer one only aims; with it a press steps at once and
// letting go drops the zoom. `held` is how long the button was down, known at its release.
fn is_aim_button(target: Option<Target>) -> bool {
    target == Some(Target::Hold(rogue_reborn::binds::Action::Walk))
}

fn aim_zoom(hold: bool, down: bool, held: Option<f32>, stepped: bool, modern: bool) -> (bool, bool, bool) {
    if hold {
        // Modern handling asks for the scope's first step; before it the press steps the cycle as it did
        (down && !modern, !down, down && modern)
    } else {
        (!down && !(stepped && modern) && held.is_some_and(|secs| secs < ZOOM_TAP), false, false)
    }
}

/// What the game takes of the input that was already there when its window began: the click or
/// the key that started the mission in the menus, or a press made while the game loaded, is the
/// menus'. Everything queued before the first frame is dropped, and a mouse button still down then
/// does nothing in the game until it is let go and pressed anew. (The game is a process of its own,
/// started by the menus or the launcher, or by the debriefing's continue or retry, so the fire
/// button held for the start must not be read as the player's trigger.) The player's `fire` is
/// the only reader: the AI men take theirs from their own plans, never from this input.
#[derive(Default)]
pub struct Handover {
    settled: bool,
    held: Vec<Input>,
}

impl Handover {
    /// Whether this is the first frame's input, which is dropped. `down` holds the buttons that
    /// are down now; they are let through again only after a release.
    pub fn first_frame(&mut self, down: &[Input]) -> bool {
        if self.settled {
            return false;
        }
        self.settled = true;
        self.held = down.to_vec();
        true
    }

    /// Whether a button's edge reaches the game: a release of a button held across the handover
    /// ends its block (and goes no further), a press of it is ignored.
    pub fn admits(&mut self, input: Input, down: bool) -> bool {
        if !self.held.contains(&input) {
            return true;
        }
        if !down {
            self.held.retain(|&i| i != input);
        }
        false
    }
}

// The mouse buttons that are down in the window now
fn buttons_down(window: &glfw::PWindow) -> Vec<Input> {
    use glfw::MouseButton::*;
    [Button1, Button2, Button3, Button4, Button5, Button6, Button7, Button8]
        .into_iter()
        .filter(|&b| window.get_mouse_button(b) == glfw::Action::Press)
        .map(button_input)
        .collect()
}

// The game state that keys and console commands change
pub struct Controls<'a> {
    pub console: &'a mut Console<Toggles>,
    pub prompt: &'a mut Prompt,
    pub config: &'a mut ConfigFile,
    pub toggles: &'a mut Toggles,
    pub pview: &'a mut PlayerView,
    pub pressed: &'a mut Pressed,
    pub session: &'a mut Session,
    pub window: &'a mut glfw::PWindow,
    pub testrun: &'a mut TestRunClient,
}

// Whether a key goes to the quick menu: every key while it is open, and Esc or the pad's Menu
// (Start) going down to open it (the loop decides whether it opens: not once the mission is over)
pub(crate) fn for_menu(input: Input, down: bool, open: bool) -> bool {
    open || (down && matches!(input, Input::Escape | Input::PadMenu))
}

/// Whether a key press is the dump key: the F2 dump is taken wherever the keys are, the quick menu
/// (the start prompt, the debriefing) open as well as the game running
pub(crate) fn is_dump_press(bound: Option<Target>, down: bool) -> bool {
    down && bound == Some(Target::Client(ClientCommand::Dump))
}

impl Controls<'_> {
    // The order a key is bound to, with the key's name, for the record of the order keys (see `OrderPresses`)
    fn order_bound(&self, input: Input) -> Option<(&'static str, &'static str)> {
        match self.console.bindings().get(input) {
            Some(Target::Client(ClientCommand::Squad(order))) => Some((input.name(), order.name())),
            _ => None,
        }
    }

    // A press of an order key that goes no further, recorded with why
    fn order_dropped(&mut self, input: Input, why: &'static str) {
        if let Some((key, order)) = self.order_bound(input) {
            self.toggles.order_presses.dropped(key, order, why);
        }
    }

    // A key or button went down or up during play. While watching a teammate, the fire and walk
    // keys switch to the next or previous teammate instead.
    pub fn key(&mut self, input: Input, down: bool) {
        // What fires, for the aim assist: a pad's shot only (kept whatever else the key does, so that a release is never missed)
        if self.console.bindings().get(input) == Some(Target::Hold(rogue_reborn::binds::Action::Attack)) {
            self.toggles.attack_input(input, down);
        }
        if for_menu(input, down, self.toggles.menu_open) {
            if down {
                self.order_dropped(input, "the quick menu is open");
            }
            self.toggles.dump_requested |= is_dump_press(self.console.bindings().get(input), down);
            self.pressed.menu_keys.push((input, down));
            return;
        }
        // The orders page takes the pointer and the pad, and no key walks the man or works him
        let bound = self.console.bindings().get(input);
        if self.toggles.orders.input.take(input, down, bound.clone()) {
            if down {
                self.order_dropped(input, "the orders page has it");
            }
            return;
        }
        // Its own key does nothing in a replay or under the modern HUD
        let original = rogue_reborn::hud_modern::HudStyle::from_index(self.toggles.hud_style) == rogue_reborn::hud_modern::HudStyle::Original;
        if down && matches!(bound, Some(Target::ActionBar(page)) if !page.allowed(original, self.session.playback.is_some())) {
            return;
        }
        // A 3D view size step does nothing under the open full-screen map; every other key goes on
        if down && self.toggles.map.holds_back(self.console.bindings().get(input)) {
            return;
        }
        // The d-pad's up and down, with the input bound to aim held, step the zoom in place of their bindings
        if down {
            if let Some(up) = crate::state::pad_zoom_step(self.toggles.pad_dpad_zoom, self.pressed.zoom_down.is_some(), input) {
                self.pressed.zoom_edge(if up { rogue_reborn::sim::ZOOM_IN } else { rogue_reborn::sim::ZOOM_OUT });
                self.pressed.zoom_stepped = true;
                self.order_dropped(input, "the d-pad stepped the zoom, with aim held");
                return;
            }
        }
        // The aim button's tap is the sniper mode: a press let go inside `ZOOM_TAP` steps the zoom, a hold aims.
        // Whatever is bound to aim (the right mouse button, a pad's trigger, a key) works the same
        if is_aim_button(self.console.bindings().get(input)) {
            let held = if down {
                self.pressed.zoom_down = Some(std::time::Instant::now());
                None
            } else {
                self.pressed.zoom_down.take().map(|at| at.elapsed().as_secs_f32())
            };
            let (step, release, first) = aim_zoom(self.toggles.zoom_hold, down, held, std::mem::take(&mut self.pressed.zoom_stepped), self.toggles.modern_view);
            use rogue_reborn::sim::{ZOOM_RELEASE, ZOOM_STEP};
            if first {
                self.toggles.aim_steps.press().into_iter().for_each(|bit| self.pressed.zoom_edge(bit));
            }
            for (on, bit) in [(step, ZOOM_STEP), (release, ZOOM_RELEASE)] {
                if on {
                    self.pressed.zoom_edge(bit);
                }
            }
        } else if !down && self.console.bindings().get(input) == Some(Target::Client(ClientCommand::Zoom)) {
            // A key bound to the zoom command steps on its press (also while the aim button is
            // held, which is how a held scope reaches its further steps); with hold to zoom, letting
            // go drops it, unless the aim button is still held
            if bound_zoom_release(self.toggles.zoom_hold, self.pressed.zoom_down.is_some()) {
                self.pressed.zoom_edge(rogue_reborn::sim::ZOOM_RELEASE);
            }
        }
        if self.console.bindings().get(input) == Some(Target::Client(ClientCommand::Use)) {
            // At a door with `fluid_doors` a key's press waits: held, the wheel and the mouse move the door; let go
            // without that, it is the press
            if Source::of(input).is_none() {
                if down {
                    if self.pressed.door.use_down(input) {
                        return;
                    }
                } else if let Some(tap) = self.pressed.door.use_up(input) {
                    self.pressed.use_key |= tap;
                    return;
                }
            }
            if down {
                if !self.pressed.use_held.contains(&input) {
                    self.pressed.use_held.push(input);
                }
            } else {
                self.pressed.use_held.retain(|&i| i != input);
            }
        }
        // RB pressed with LB: LB's press is no gesture any more
        if down && input == Input::PadLbRb && let Some((gesture, aim)) = self.toggles.gestures.taken(Source::PadLb) {
            self.fire_gesture(Source::PadLb, gesture, aim);
        }
        // LB and the forward side button also carry the gestures: a tap, a double tap and a hold
        if let Some(source) = Source::of(input) {
            self.gesture_edge(source, down);
        }
        if !down {
            self.console.release(input);
            return;
        }
        if self.pview.watch.watching() {
            match self.console.bindings().get(input) {
                Some(Target::Hold(Action::Attack)) => return self.pview.watch_next = true,
                Some(Target::Hold(Action::Walk)) => return self.pview.watch_previous = true,
                _ => {}
            }
        }
        // A pad's +speed is a click, not a hold: it keeps the player running
        if input.is_pad() && self.console.bindings().get(input) == Some(Target::Hold(Action::Speed)) {
            self.toggles.run_latch = true;
        }
        // Over the player's fallen operative, most keys go on to the next of the team
        if rogue_reborn::death_view::ends_the_wait(self.console.bindings().get(input), input) {
            self.pressed.takeover = true;
        }
        let order = self.order_bound(input);
        let held = self.console.held(input);
        let mut out = Vec::new();
        let client = self.console.press(self.toggles, input, &mut out);
        if let Some((key, order)) = order {
            match client {
                Some(ClientCommand::Squad(_)) => self.toggles.order_presses.pressed(key, order),
                _ if held => self.toggles.order_presses.dropped(key, order, "the key was taken as still held: its release was never seen"),
                _ => self.toggles.order_presses.dropped(key, order, "the binding gave no order"),
            }
        }
        // A setting a key changes is logged as the key's (see `settinglog`)
        crate::settinglog::look(self.console, self.toggles, "bind");
        self.finish(out, client);
    }

    // The button of a gesture source went down or up. What its presses amount to, once told, is
    // pressed as the gesture's own input.
    fn gesture_edge(&mut self, source: Source, down: bool) {
        // Watching a teammate, the keys are for the watch view
        if self.pview.watch.watching() {
            return;
        }
        let look = (self.pview.camera.yaw, self.pview.camera.pitch);
        for (gesture, aim) in self.toggles.gestures.edge(source, down, look) {
            self.fire_gesture(source, gesture, aim);
        }
    }

    // The gestures that time has made known: a tap whose window has passed, a press that has lasted
    pub fn tick_gestures(&mut self) {
        for (source, gesture, aim) in self.toggles.gestures.tick() {
            self.fire_gesture(source, gesture, aim);
        }
    }

    // A tap or a double tap is pressed and let go at once, a hold lasts as long as the press does.
    // An order that comes of a tap is told where the view was at the press.
    fn fire_gesture(&mut self, source: Source, gesture: Gesture, aim: (f32, f32)) {
        let input = source.input(gesture);
        match gesture {
            Gesture::Tap | Gesture::Double => {
                let kind = if gesture == Gesture::Tap { TapKind::Single } else { TapKind::Double };
                self.toggles.gestures.firing = Some((kind, aim));
                self.key(input, true);
                self.key(input, false);
                self.toggles.gestures.firing = None;
            }
            Gesture::HoldStart => self.key(input, true),
            Gesture::HoldEnd => self.key(input, false),
        }
    }

    // Runs a console line, such as one from --exec. A `;` ends one command and starts the next.
    pub fn run(&mut self, line: &str) {
        self.run_as(line, "console");
    }

    // Runs a console line for a source (`menu`, `preset`...), which the settings log names for what it changes
    pub fn run_as(&mut self, line: &str, source: &'static str) {
        for command in rogue_reborn::command::split_commands(line) {
            let mut out = Vec::new();
            let client = self.console.run(self.toggles, command, &mut out);
            crate::settinglog::look(self.console, self.toggles, source);
            self.finish(out, client);
        }
    }

    // Shows a line entered at the console as typed, then runs it
    fn enter(&mut self, line: &str) {
        let echo = format!("{}{line}", prompt::MARK);
        println!("{echo}");
        self.prompt.print(echo);
        self.run(line);
    }

    // Carries out the command, then prints the output and also keeps it in the console
    fn finish(&mut self, mut out: Vec<String>, client: Option<ClientCommand>) {
        if let Some(command) = client {
            self.perform(command, &mut out);
        }
        for line in out {
            println!("{line}");
            self.prompt.print(line);
        }
    }

    fn perform(&mut self, command: ClientCommand, out: &mut Vec<String>) {
        let Controls { console, config, toggles, pview, pressed, session, window, .. } = self;
        match command {
            ClientCommand::ToggleCrouch => pview.crouch_wanted = !pview.crouch_wanted,
            ClientCommand::Use => pressed.use_key = true,
            ClientCommand::Reload => pressed.reload = true,
            ClientCommand::Gun => pressed.gun = true,
            ClientCommand::Grenade => pressed.grenade = true,
            ClientCommand::FireMode => pressed.firemode = true,
            ClientCommand::Arm(kit) => pressed.arm = Some((kit, false)),
            ClientCommand::ArmTeam(kit) => pressed.arm = Some((kit, true)),
            ClientCommand::Gear(kit, team) => pressed.gear = Some((kit, team)),
            ClientCommand::Kit(kit, team) => pressed.kit = Some((kit, team)),
            ClientCommand::Item => pressed.item = true,
            ClientCommand::Night => pressed.night = true,
            ClientCommand::AutoAim => pressed.auto_aim = true,
            ClientCommand::Pause | ClientCommand::Speed(_) | ClientCommand::Status | ClientCommand::Reticle => {
                pressed.status |= toggles.game_key(command, session.net.is_some(), session.playback.is_some())
            }
            ClientCommand::Zoom => pressed.zoom_edge(rogue_reborn::sim::ZOOM_STEP),
            ClientCommand::ZoomIn => {
                pressed.zoom_stepped |= pressed.zoom_down.is_some();
                pressed.zoom_edge(rogue_reborn::sim::ZOOM_IN);
            }
            ClientCommand::ZoomOut => {
                pressed.zoom_stepped |= pressed.zoom_down.is_some();
                pressed.zoom_edge(rogue_reborn::sim::ZOOM_OUT);
            }
            ClientCommand::Detonate => pressed.detonate = true,
            ClientCommand::Primary => pressed.select = crate::sim::SELECT_PRIMARY,
            ClientCommand::Secondary => pressed.select = crate::sim::SELECT_SECONDARY,
            ClientCommand::Item1 => pressed.select = crate::sim::SELECT_ITEM_1,
            ClientCommand::Item2 => pressed.select = crate::sim::SELECT_ITEM_2,
            ClientCommand::NextItem => pressed.select = crate::sim::SELECT_NEXT,
            ClientCommand::LockDoor => pressed.lock_door = true,
            ClientCommand::Puck => pressed.puck = true,
            ClientCommand::QuietRoom => pressed.quiet_room = true,
            ClientCommand::Cull => pressed.culling = true,
            ClientCommand::Squad(order) => {
                // A second order in the same frame waits its turn, not replaces the first
                if !pressed.give_order(order) {
                    return;
                }
                if let Some((kind, aim)) = toggles.gestures.firing {
                    (pressed.squad_tap, pressed.squad_aim) = (Some(kind), Some(aim));
                }
            }
            // While watching a teammate, it switches between their eyes and a view from behind.
            // The player's own view setting stays as it was.
            ClientCommand::View if pview.watch.in_round() => pview.watch_mode |= pview.watch.watching(),
            ClientCommand::View => toggles.view_key(session.playback.is_some()),
            // Switches between free-fly and the player's body. The body drops in where the view is.
            ClientCommand::FreeFly if session.playback.is_none() && session.net.is_none() => toggles.first_person = !toggles.first_person,
            ClientCommand::FreeFly => {}
            // Cheat words act in a game played alone only: not in a recording or a replay (the
            // file would not hold them) and not on a server, where the line is chat
            ClientCommand::Cheats(line) if session.net.is_none() && session.recorder.is_none() && session.playback.is_none() => pressed.cheats = Some(line),
            ClientCommand::Cheats(_) => {}
            ClientCommand::Dump => toggles.dump_requested = true,
            ClientCommand::Restart => {
                toggles.reload = true;
                window.set_should_close(true);
            }
            ClientCommand::Clip if toggles.clip.is_none() => {
                let dir = format!("{}/clip-{}", rogue_reborn::portable::debug_dir(), crate::debug::stamp());
                out.push(format!("recording {CLIP_SECONDS} seconds to {dir}"));
                toggles.clip = Some((std::time::Instant::now(), dir, 0));
            }
            ClientCommand::Clip => {}
            ClientCommand::Mark => {
                if let Some(rec) = session.net_recorder.as_mut() {
                    let now = session.net_clock.elapsed().as_secs_f64();
                    rec.mark(now);
                    out.push(format!("marked this moment in the recording, {now:.1} s in"));
                }
            }
            ClientCommand::WriteConfig => config.save(console, toggles, out),
            ClientCommand::NavGoal(goal) => toggles.set_nav_goal(goal),
            // The map windows are the original strip's: where no strip is drawn their orders do nothing
            ClientCommand::Map(order) => {
                if crate::map_window::map_drawn(toggles.hud_style, toggles.hud_map, session.net.is_some()) {
                    toggles.map.order(order);
                }
            }
        }
    }
}

// What a clipboard key is: Ctrl+V, Ctrl+C, and Ctrl+Shift+C for the output
fn clip_key(key: glfw::Key, mods: glfw::Modifiers) -> Option<ClipKey> {
    if !mods.contains(glfw::Modifiers::Control) {
        return None;
    }
    match key {
        glfw::Key::V => Some(ClipKey::Paste),
        glfw::Key::C if mods.contains(glfw::Modifiers::Shift) => Some(ClipKey::CopyLog),
        glfw::Key::C => Some(ClipKey::Copy),
        _ => None,
    }
}

// The window's clipboard. With none on the machine, a paste gets nothing and a copy goes nowhere.
struct WindowClipboard<'a>(&'a mut glfw::PWindow);

impl Clipboard for WindowClipboard<'_> {
    fn text(&mut self) -> Option<String> {
        self.0.get_clipboard_string()
    }
    fn set_text(&mut self, text: &str) {
        self.0.set_clipboard_string(text);
    }
}

// A key, button, typed character or wheel turn, from the window or from --keys and --type
enum Event {
    Key(Input, glfw::Action),
    Char(char),
    Wheel(f32),
}

thread_local! {
    // What each key held down was taken for when it went down
    static HELD: std::cell::RefCell<std::collections::HashMap<glfw::Key, Input>> = Default::default();
}

/// The input a key event means: GLFW names the physical key, so Num Lock and the modifiers change nothing. A press
/// is remembered; a repeat and the release use what it was taken for, so nothing sticks.
fn held_input(held: &mut std::collections::HashMap<glfw::Key, Input>, key: glfw::Key, action: glfw::Action) -> Option<Input> {
    match action {
        glfw::Action::Release => held.remove(&key).or_else(|| key_input(key)),
        // A repeat with no press seen is a key held since before the window (the menus' key): not the game's
        glfw::Action::Repeat => held.get(&key).copied(),
        glfw::Action::Press => {
            let input = key_input(key)?;
            held.insert(key, input);
            Some(input)
        }
    }
}

// Polls the window and acts on what it reports: focus, the lobby's gate, the keys, the mouse
pub fn poll_window(pass: InputPass, glfw: &mut glfw::Glfw, events: &glfw::GlfwReceiver<(f64, glfw::WindowEvent)>, overlay: &mut Overlay,
                   scene: &mut Scene, c: &mut Controls) {
    let InputPass { args, base_speed } = pass;
    glfw.poll_events();

    // Between rounds the lobby shows
    let showing = c.session.net.as_ref().is_some_and(|(client, _)| client.status == Status::Connected && client.round.phase.screen()) && crate::split::window().is_none();
    if overlay.gate.show(showing) {
        hand_off(overlay, c);
        scene.casings.clear();
        scene.casing_pending.clear();
    }

    // Whatever was pressed before the game's first frame is the menus' (see `Handover`)
    let first = overlay.handover.first_frame(&buttons_down(c.window));
    for (_, event) in glfw::flush_messages(events) {
        match event {
            // The mark key alone is the keyboard's in a split screen: every window marks the moment
            WindowEvent::Key(key, _, glfw::Action::Press, _) if crate::split::window().is_some() && key_input(key).is_some_and(|i| is_dump_press(c.console.bindings().get(i), true)) => {
                if let Some((_, folder)) = crate::split::window() {
                    crate::split::Marks::ask(folder);
                }
            }
            // A split screen's window is its controller's: the mouse and the keys are not its own, and nothing is let go when
            // the focus, which only one window has, moves
            WindowEvent::Key(..) | WindowEvent::MouseButton(..) | WindowEvent::Char(_) | WindowEvent::Scroll(..) | WindowEvent::CursorPos(..) | WindowEvent::CursorEnter(_) | WindowEvent::Focus(_) if crate::split::window().is_some() => {}
            WindowEvent::Key(key, _, glfw::Action::Press, _) if first => {
                if let Some(input) = key_input(key) {
                    c.order_dropped(input, "pressed before the game's first frame");
                }
            }
            WindowEvent::Key(..) | WindowEvent::MouseButton(..) | WindowEvent::Char(_) | WindowEvent::Scroll(..) if first => {}
            WindowEvent::Focus(_) => hand_off(overlay, c),
            // The pointer coming over the window grabs it afresh (see grab_cursor)
            WindowEvent::CursorEnter(true) if !(overlay.gate.showing() || c.prompt.is_open() || c.toggles.menu_open || c.toggles.orders.input.active) => {
                grab_cursor(c.window, true);
                overlay.last_cursor_pos = None;
            }
            // Alt+Enter switches fullscreen and goes no further
            WindowEvent::Key(key, _, action, mods) if crate::render::window::is_fullscreen_toggle(key, mods) => {
                if action == glfw::Action::Press {
                    crate::render::window::toggle_fullscreen(glfw, c.window);
                }
            }
            // The open console's clipboard keys: Ctrl+V pastes, Ctrl+C copies the line
            WindowEvent::Key(key, _, action, mods) if c.prompt.is_open() && action != glfw::Action::Release && clip_key(key, mods).is_some() => {
                if let Some(key) = clip_key(key, mods) {
                    let lines = c.prompt.clip_key(key, &mut WindowClipboard(&mut *c.window));
                    for line in lines {
                        c.enter(&line);
                    }
                }
            }
            WindowEvent::Key(key, _, action, _) => {
                // The keyboard and mouse take over from the pad (the aim assist is for the pad)
                c.toggles.pad_active = false;
                let input = HELD.with(|h| held_input(&mut h.borrow_mut(), key, action));
                if let Some(input) = input {
                    route(Event::Key(input, action), base_speed, overlay, c);
                }
            }
            WindowEvent::MouseButton(button, action, _) if !overlay.handover.admits(button_input(button), action != glfw::Action::Release) => {}
            WindowEvent::MouseButton(button, action, _) => {
                c.toggles.pad_active = false;
                route(Event::Key(button_input(button), action), base_speed, overlay, c)
            }
            WindowEvent::Char(ch) => route(Event::Char(ch), base_speed, overlay, c),
            WindowEvent::Scroll(_, y) => route(Event::Wheel(y as f32), base_speed, overlay, c),
            WindowEvent::CursorPos(x, y) if c.toggles.menu_open => {
                overlay.pad.mouse_moved();
                overlay.menu_pointer = Some((x, y));
            }
            WindowEvent::CursorPos(..) if overlay.gate.showing() || c.prompt.is_open() => {}
            // Nor does it turn the view under the orders page, whose pointer it is; where it was is
            // forgotten, so that the first movement after the page does not turn the view
            WindowEvent::CursorPos(..) if c.toggles.orders.input.active => overlay.last_cursor_pos = None,
            WindowEvent::CursorPos(xpos, ypos) => {
                // A scripted run (--walk) or a replay is not steered by a real mouse
                if let (Some((last_x, last_y)), None, false) = (overlay.last_cursor_pos, args.walk, c.session.playback.is_some()) {
                    let dx = (xpos - last_x) as f32;
                    let dy = (ypos - last_y) as f32;
                    if dx != 0.0 || dy != 0.0 {
                        c.toggles.pad_active = false;
                    }
                    // With use held at a door the mouse moves the door and the view stands still
                    if c.pressed.door.mouse(dy) {
                    } else if args.cinematic && c.toggles.first_person && c.toggles.third_person && c.console.down(Action::Speed) {
                        c.toggles.orbit.0 -= dx * 0.2;
                        c.toggles.orbit.1 = (c.toggles.orbit.1 - dy * 0.1).clamp(-60.0, 60.0);
                    } else {
                        let [dx, dy] = mouse_turn([dx, dy], c.toggles.mouse_look, c.toggles.invert_mouse);
                        turn_view(c, dx, dy);
                    }
                }
                overlay.last_cursor_pos = Some((xpos, ypos));
            }
            WindowEvent::FramebufferSize(width, height) => {
                unsafe { glViewport(0, 0, width, height); }
            }
            _ => {}
        }
    }
    // The Steam Controller's presses go the way the keyboard's go, its turns the way the mouse's
    let steered = args.walk.is_none() && c.session.playback.is_none();
    // Running stands the player up straight: a lean the pad toggled is dropped (a held Q or E is the player's own)
    let aiming = c.console.down(Action::Walk);
    overlay.pad.set_aim_ease(c.toggles.modern_view.then_some(c.pview.aim));
    let elsewhere = c.toggles.menu_open || c.prompt.is_open() || overlay.gate.showing() || c.testrun.note_open() || c.toggles.orders.input.active;
    overlay.pad.set_door(c.pressed.door.at.pad.filter(|_| !c.pressed.door.zoomed && !elsewhere));
    let mut outs = overlay.pad.poll(aiming);
    // A pad button already down at the first frame is the menus': it counts after it is let go
    if first {
        outs.clear();
        overlay.pad.let_go();
    }
    if !aiming && (c.console.down(Action::Speed) || c.toggles.run_latch) {
        outs.extend(overlay.pad.drop_lean());
    }
    c.toggles.stick_pitch = overlay.pad.turns_pitch();
    c.toggles.pad_push = if c.toggles.orders.input.active { 0 } else { overlay.pad.walk_push() };
    for out in outs {
        c.toggles.pad_active = true;
        match out {
            PadOut::Key(input, down) => {
                let action = if down { glfw::Action::Press } else { glfw::Action::Release };
                route(Event::Key(input, action), base_speed, overlay, c);
            }
            PadOut::Look(dx, dy) if steered && !overlay.gate.showing() && !c.prompt.is_open() && !c.testrun.note_open() && !c.toggles.menu_open && !c.toggles.orders.input.active => {
                turn_view(c, dx, dy);
            }
            PadOut::Look(..) => {}
            PadOut::Door(way, door) => {
                if !elsewhere {
                    c.pressed.door.pad_notch(way > 0, door);
                }
            }
        }
    }
    c.tick_gestures();
}

// The mouse or the right stick turns the view: the man's look, or, watching a man in the
// over-the-shoulder camera, the camera round him (he is not turned)
fn turn_view(c: &mut Controls, dx: f32, dy: f32) {
    let sensitivity = c.toggles.look_sensitivity(c.pview.aim);
    if c.toggles.cam3p_active && c.pview.watching {
        c.toggles.orbit.0 -= dx * sensitivity;
        c.toggles.orbit.1 = (c.toggles.orbit.1 - dy * sensitivity).clamp(-60.0, 60.0);
    } else {
        look(&mut c.pview.camera, dx, dy, sensitivity, c.pview.look_limit.unwrap_or(rogue_reborn::sim::FREE_LOOK_LIMIT));
    }
}

/// The turn and look keys held for a frame: `held` is left, right, up, down, and `by` the degrees one turns the view
pub(crate) fn turn_keys(camera: &mut Camera, held: [bool; 4], by: f32, limit: f32) {
    let [left, right, up, down] = held.map(|k| if k { by } else { 0.0 });
    camera.yaw += left - right;
    camera.pitch = (camera.pitch + up - down).clamp(-limit, limit);
}

/// How far the mouse's move `by` turns the view: not at all without MOUSE LOOK, and up and down
/// the other way round with INVERT MOUSE
fn mouse_turn(by: [f32; 2], look: bool, invert: bool) -> [f32; 2] {
    if !look {
        return [0.0; 2];
    }
    [by[0], if invert { -by[1] } else { by[1] }]
}

/// Degrees a second a turn or look key turns the view
pub(crate) const KEY_TURN: f32 = 180.0;

/// The mouse's or the stick's turn of the view, `limit` degrees up and down at most (`Sim::look_limit`)
pub(crate) fn look(camera: &mut Camera, dx: f32, dy: f32, sensitivity: f32, limit: f32) {
    camera.yaw -= dx * sensitivity;
    camera.pitch = (camera.pitch - dy * sensitivity).clamp(-limit, limit);
}

// Sends an event to whatever owns the keys. The console key and Escape are handled first. An
// open console takes every other key. The lobby takes typing and clicks. The game gets the
// rest through the bindings.
fn route(event: Event, base_speed: f32, overlay: &mut Overlay, c: &mut Controls) {
    // A test run takes its verdict keys before the bindings see them, and every key and
    // character while its note box is open. The console, when open, has its own keys.
    if c.testrun.on() && !c.prompt.is_open() {
        match &event {
            Event::Key(input, action) => {
                let noted = c.testrun.note_open();
                let (down, repeat) = (*action != glfw::Action::Release, *action == glfw::Action::Repeat);
                if c.testrun.key(*input, down, repeat) != Handled::Pass {
                    if down && !repeat {
                        c.order_dropped(*input, "the test run took the key");
                    }
                    // Keys held for the game are let go when the box opens, and again when it closes
                    if noted != c.testrun.note_open() {
                        hand_off(overlay, c);
                    }
                    return;
                }
            }
            Event::Char(ch) if c.testrun.typed(*ch) => return,
            Event::Wheel(y) if c.testrun.wheel(*y) => return,
            Event::Wheel(_) if c.testrun.note_open() => return,
            _ => {}
        }
    }
    let lobby = overlay.gate.showing();
    let (input, action) = match event {
        Event::Key(input, action) => (input, action),
        Event::Char(_) if c.prompt.skips_char() => return,
        Event::Char(ch) if c.prompt.is_open() => return c.prompt.typed(ch),
        Event::Char(ch) if lobby => return overlay.chat.typed(ch),
        Event::Char(_) => return,
        Event::Wheel(y) => return wheel(y, base_speed, overlay, c),
    };
    // The quick menu, open, has every key but the console's (its own keys: the shell's)
    if c.toggles.menu_open && !c.prompt.is_open() && input != Input::Grave {
        c.toggles.dump_requested |= is_dump_press(c.console.bindings().get(input), action == glfw::Action::Press);
        if action == glfw::Action::Press {
            c.order_dropped(input, "the quick menu is open");
        }
        return c.pressed.menu_keys.push((input, action != glfw::Action::Release));
    }
    if action == glfw::Action::Release {
        if input == Input::Mouse1 {
            overlay.pointer_down = false;
        }
        return c.key(input, false);
    }
    let press = action == glfw::Action::Press;
    if input != Input::Grave {
        c.prompt.other_key();
    }
    match input {
        Input::Grave if press => {
            c.prompt.toggle();
            hand_off(overlay, c);
        }
        Input::Grave => c.prompt.skip_char(),
        // Escape closes the console. In the lobby it clears the chat's line. Otherwise it is the
        // quick menu's (the loop opens it, or quits where the game has none: a mission over, a
        // server's game)
        Input::Escape if press && c.prompt.is_open() => {
            c.prompt.close();
            hand_off(overlay, c);
        }
        Input::Escape if press && !(lobby && overlay.chat.clear()) => c.key(Input::Escape, true),
        Input::Escape => {}
        _ if c.prompt.is_open() => {
            if press {
                c.order_dropped(input, "the console is open");
            }
            if let Some(line) = c.prompt.key(input) {
                c.enter(&line);
            }
        }
        // In the lobby, typing goes to chat. Only a non-typing key bound to dump, clip or
        // restart reaches the game.
        _ if lobby => match input {
            Input::Mouse1 if press => overlay.pointer_down = true,
            Input::Enter | Input::KpEnter if press => overlay.typed.extend(overlay.chat.send()),
            Input::Backspace => overlay.chat.erase(),
            _ if press && !input.types_text() && matches!(c.console.bindings().get(input), Some(Target::Client(ClientCommand::Dump | ClientCommand::Clip | ClientCommand::Restart))) => c.key(input, true),
            _ if press => c.order_dropped(input, "the lobby is showing"),
            _ => {}
        },
        // The mission's end leads to its debriefing (quick_menu.rs), whose buttons retry or go on
        _ if press => c.key(input, true),
        _ => {}
    }
}

#[cfg(test)]
mod end_tests {
    use super::*;

    #[test]
    fn ctrl_v_and_ctrl_c_are_the_clipboard_keys() {
        use glfw::{Key, Modifiers};
        assert_eq!(clip_key(Key::V, Modifiers::Control), Some(ClipKey::Paste));
        assert_eq!(clip_key(Key::C, Modifiers::Control), Some(ClipKey::Copy));
        assert_eq!(clip_key(Key::C, Modifiers::Control | Modifiers::Shift), Some(ClipKey::CopyLog));
        assert_eq!(clip_key(Key::V, Modifiers::empty()), None, "a bare V is typed");
        assert_eq!(clip_key(Key::X, Modifiers::Control), None);
    }

    #[test]
    fn the_dump_key_is_taken_with_the_quick_menu_open() {
        assert!(is_dump_press(Some(Target::Client(ClientCommand::Dump)), true));
        assert!(!is_dump_press(Some(Target::Client(ClientCommand::Dump)), false), "a let go dumps nothing");
        assert!(!is_dump_press(Some(Target::Client(ClientCommand::Clip)), true));
        assert!(!is_dump_press(None, true));
    }

    #[test]
    fn esc_and_the_pads_menu_open_the_quick_menu_which_then_has_every_key() {
        assert!(for_menu(Input::Escape, true, false));
        assert!(for_menu(Input::PadMenu, true, false));
        assert!(!for_menu(Input::Escape, false, false), "a let go opens nothing");
        assert!(!for_menu(Input::W, true, false), "the game keeps its keys");
        assert!(for_menu(Input::W, true, true) && for_menu(Input::Mouse1, false, true), "an open menu has them all");
    }
}

// Scrolls the open console, or the lobby while it shows. In the game, a bound wheel direction
// runs its binding. An unbound wheel zooms the free-fly view.
fn wheel(y: f32, base_speed: f32, overlay: &mut Overlay, c: &mut Controls) {
    if c.toggles.menu_open && !c.prompt.is_open() {
        let input = if y > 0.0 { Input::WheelUp } else if y < 0.0 { Input::WheelDown } else { return };
        c.pressed.menu_keys.push((input, true));
    } else if c.prompt.is_open() {
        c.prompt.wheel(y);
    } else if overlay.gate.showing() {
        overlay.wheel += y;
    } else {
        let input = if y > 0.0 { Input::WheelUp } else if y < 0.0 { Input::WheelDown } else { return };
        if c.pressed.door.wheel(y) {
        } else if c.console.bindings().get(input).is_some() {
            c.key(input, true);
        } else if !c.toggles.first_person {
            let dir = c.pview.camera.get_forward();
            let zoom_speed = base_speed * 10.0;
            for (p, d) in c.pview.camera.position.iter_mut().zip(dir) {
                *p += d * zoom_speed * y;
            }
        }
    }
}

// Gives the keys and the mouse to their new owner: the console, the lobby, the quick menu or the
// game. Held keys, pending presses and an unfinished click are dropped. The new owner needs fresh
// presses.
pub fn hand_off(overlay: &mut Overlay, c: &mut Controls) {
    // Releases that go to another window never arrive, so forget what was held
    HELD.with(|h| h.borrow_mut().clear());
    c.console.let_go();
    c.toggles.order_presses.let_go("the keys went elsewhere (focus, console, lobby or menu)");
    c.testrun.let_go();
    c.toggles.attack_held.clear();
    c.pressed.hand_off(c.toggles.zoom_hold);
    (c.pview.watch_next, c.pview.watch_previous, c.pview.watch_mode) = (false, false, false);
    (overlay.pointer_down, overlay.wheel) = (false, 0.0);
    overlay.ui.cancel();
    overlay.pad.let_go();
    // A tap being waited on, or a press being read, comes to nothing
    c.toggles.gestures.reset();
    // The first movement after it does not turn the view
    overlay.last_cursor_pos = None;
    overlay.menu_pointer = None;
    let pointer = c.prompt.is_open() || overlay.gate.showing() || c.toggles.menu_open;
    grab_cursor(c.window, !pointer);
    // The quick menu draws its own arrow, as the original does: the system's is hidden over it
    if c.toggles.menu_open && !c.prompt.is_open() && !overlay.gate.showing() {
        c.window.set_cursor_mode(CursorMode::Hidden);
    }
}

// Hides and locks the cursor for mouse look, or frees it. A grab asked for before the window
// had focus does not take on some desktops (a Wayland session through XWayland), and asking
// again for the mode the window already has is ignored, so the cursor stayed on screen until a
// click: the mode is set to the free cursor first, so each request grabs afresh.
pub fn grab_cursor(window: &mut glfw::PWindow, grab: bool) {
    // In a split screen's window the pointer, which no one there uses, is only hidden
    if crate::split::window().is_some() {
        window.set_cursor_mode(CursorMode::Hidden);
        return;
    }
    if grab {
        window.set_cursor_mode(CursorMode::Normal);
        window.set_cursor_mode(CursorMode::Disabled);
    } else {
        window.set_cursor_mode(CursorMode::Normal);
    }
}

// Presses and releases the --keys keys and types the --type text on their frames. They go the
// way real keys go. The console key also types its character, as it does on a US keyboard.
pub fn script_presses(args: &Args, timing: &Timing, base_speed: f32, overlay: &mut Overlay, c: &mut Controls) {
    let frame = timing.frames_drawn;
    for &(input, from, to) in &args.keys {
        if frame == from {
            match input {
                Input::WheelUp => route(Event::Wheel(1.0), base_speed, overlay, c),
                Input::WheelDown => route(Event::Wheel(-1.0), base_speed, overlay, c),
                _ => route(Event::Key(input, glfw::Action::Press), base_speed, overlay, c),
            }
            if input == Input::Grave {
                route(Event::Char('`'), base_speed, overlay, c);
            }
        }
        if to == Some(frame) && !input.is_wheel() {
            route(Event::Key(input, glfw::Action::Release), base_speed, overlay, c);
        }
    }
    for (at, text) in &args.typed {
        if *at == frame {
            text.chars().for_each(|ch| route(Event::Char(ch), base_speed, overlay, c));
        }
    }
}

// Holds the actions a --walk run asks for. It ignores the bindings.
pub fn script_keys(args: &Args, sim: &rogue_reborn::sim::Sim, me: usize, timing: &Timing, overlay: &Overlay, c: &mut Controls) {
    let Some(n) = args.walk else { return };
    // --hold picks the keys to press: W A S D, R for walk (right mouse button), Z for run (Shift)
    let held = args.hold.as_deref().unwrap_or("W").to_ascii_uppercase();
    let walking = timing.frames_drawn < n;
    // Nothing reaches the game while the lobby or the console shows
    let free = !overlay.gate.showing() && !c.prompt.is_open() && !c.toggles.menu_open;
    // B fires a single round at frame 60, once the others are in view, to see one hit land
    let mut fire = (walking && held.contains('F')) || (held.contains('B') && (60..64).contains(&timing.frames_drawn));
    // T takes out a grenade and throws it after holding for half a second
    if free && held.contains('T') {
        c.pressed.grenade = true;
        fire = timing.frames_drawn < 30;
    }
    c.console.script(Action::Attack, free && fire);
    // U presses the use key (Space) on frame 5, to open or close the door in front
    if free && held.contains('U') && timing.frames_drawn == 5 {
        c.pressed.use_key = true;
    }
    // L starts a reload on the first frame (for testing the animation)
    if free && held.contains('L') && timing.frames_drawn == 0 {
        c.pressed.reload = true;
    }
    c.console.script(Action::Walk, free && walking && held.contains('R'));
    // Z holds +speed, to run
    c.console.script(Action::Speed, free && walking && held.contains('Z'));
    // Y turns to the right, 2 degrees a frame, to see the feet step round
    if free && walking && held.contains('Y') {
        c.pview.camera.yaw -= 2.0;
    }
    // C crouches for the whole run. K switches stance at frame 30. Without either, the crouch
    // key works as usual.
    if free && (held.contains('C') || held.contains('K')) {
        c.pview.crouch_wanted = held.contains('C') != (held.contains('K') && timing.frames_drawn >= 30);
    }
    for (ch, action) in [('W', Action::Forward), ('A', Action::MoveLeft), ('S', Action::Back), ('D', Action::MoveRight)] {
        c.console.script(action, free && walking && held.contains(ch));
    }
    if timing.frames_drawn.is_multiple_of(10) {
        let p = &sim.players[me];
        println!("frame {frames_drawn:4} crouch_wanted={crouch_wanted} crouched={} feet=({:.1}, {:.1}, {:.1}) on_ground={} movement={movement:?} anim_frame={player_frame:.1}",
            p.player.crouched, p.player.pos[0], p.player.pos[1], p.player.pos[2], p.player.on_ground, frames_drawn = timing.frames_drawn, crouch_wanted = c.pview.crouch_wanted, movement = c.pview.movement, player_frame = c.pview.player_frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The click that started the mission is still down on the game's first frame: no fire
    #[test]
    fn a_button_held_at_the_handover_does_nothing_until_pressed_anew() {
        let mut h = Handover::default();
        assert!(h.first_frame(&[Input::Mouse1]));
        assert!(!h.first_frame(&[]), "only the first frame is the handover");
        assert!(!h.admits(Input::Mouse1, true), "a repeated press of the held button");
        assert!(h.admits(Input::Mouse2, true), "another button is the player's");
        assert!(!h.admits(Input::Mouse1, false), "its release goes no further");
        assert!(h.admits(Input::Mouse1, true), "pressed anew it fires");
    }

    #[test]
    fn nothing_held_blocks_nothing() {
        let mut h = Handover::default();
        assert!(h.first_frame(&[]));
        assert!(h.admits(Input::Mouse1, true) && h.admits(Input::Mouse1, false));
    }

    #[test]
    fn the_aim_button_steps_on_a_tap_or_holds_the_zoom() {
        // Without hold to zoom: a short press steps (on its release), a long one only aims
        assert_eq!(aim_zoom(false, true, None, false, true), (false, false, false));
        assert_eq!(aim_zoom(false, false, Some(0.1), false, true), (true, false, false));
        assert_eq!(aim_zoom(false, false, Some(1.0), false, true), (false, false, false));
        // With it: a press asks for the scope's first step at once (not the next on the cycle) and letting go, however long, drops the zoom
        assert_eq!(aim_zoom(true, true, None, false, true), (false, false, true));
        assert_eq!(aim_zoom(true, false, Some(1.0), false, true), (false, true, false));
        assert_eq!(aim_zoom(true, false, Some(0.05), false, true), (false, true, false));
    }

    // A gun with one scope step went to it at every hold of the trigger, though the player had stepped it out with the d-pad
    #[test]
    fn a_held_aim_goes_back_to_the_step_the_player_left_the_gun_at() {
        use rogue_reborn::sim::{ZOOM_FIRST, ZOOM_IN};
        let mut steps = crate::state::AimSteps::default();
        steps.see(Some(("rifle", 0)), false);
        assert_eq!(steps.press(), [ZOOM_FIRST], "a gun never stepped: its first step");
        // Stepped out while held: the next holds only aim
        steps.see(Some(("rifle", 0)), true);
        steps.see(Some(("rifle", 0)), false);
        assert!(steps.press().is_empty());
        // Another gun keeps its own
        steps.see(Some(("sniper", 2)), true);
        assert_eq!(steps.press(), [ZOOM_FIRST, ZOOM_IN]);
        // Letting go puts the scope at none, which is no choice of his
        steps.see(Some(("sniper", 0)), false);
        assert_eq!(steps.press(), [ZOOM_FIRST, ZOOM_IN]);
        steps.see(Some(("rifle", 0)), false);
        assert!(steps.press().is_empty());
        // Stepped in again: back to the scope
        steps.see(Some(("rifle", 1)), true);
        assert_eq!(steps.press(), [ZOOM_FIRST]);
        // The binoculars or a grenade in hand: as before
        steps.see(None, true);
        assert_eq!(steps.press(), [ZOOM_FIRST]);
    }

    // The first-step hold and the tap that follows a scope step are modern handling's: with it off (a Legacy game, an older scene) the
    // aim button is the gesture it was, the hold's press steps the cycle and a tap after a step steps again
    #[test]
    fn the_new_aim_gestures_are_modern_handlings_only_review() {
        assert_eq!(aim_zoom(true, true, None, false, true), (false, false, true));
        assert_eq!(aim_zoom(true, true, None, false, false), (true, false, false), "legacy: the press steps the cycle");
        assert_eq!(aim_zoom(true, false, Some(1.0), false, false), (false, true, false));
        assert_eq!(aim_zoom(false, false, Some(0.1), true, true), (false, false, false));
        assert_eq!(aim_zoom(false, false, Some(0.1), true, false), (true, false, false), "legacy: a tap steps whatever came before");
    }

    // A tap of the aim button steps the cycle, but not one that stepped the scope itself while the button was down (the d-pad or
    // the wheel in or out): letting go of that is the end of an aim, not a second step
    #[test]
    fn a_quick_aim_after_a_scope_step_does_not_step_again_on_its_release() {
        assert_eq!(aim_zoom(false, false, Some(0.1), true, true), (false, false, false));
        assert_eq!(aim_zoom(false, false, Some(0.1), false, true), (true, false, false));
        // The button going down again forgets the step before
        let mut pressed = Pressed::default();
        pressed.zoom_stepped = true;
        let (step, ..) = aim_zoom(false, false, Some(0.1), std::mem::take(&mut pressed.zoom_stepped), true);
        assert!(!step && !pressed.zoom_stepped);
    }

    // A pad's trigger bound to aim zoomed nothing: only the right mouse button stepped the zoom
    #[test]
    fn any_input_bound_to_aim_steps_the_zoom_and_no_other() {
        use rogue_reborn::binds::Action;
        assert!(is_aim_button(Some(Target::Hold(Action::Walk))));
        assert!(!is_aim_button(Some(Target::Hold(Action::Speed))));
        assert!(!is_aim_button(None));
    }

    // With the aim input held, the d-pad's up and down are the zoom steps instead of their bindings
    #[test]
    fn the_d_pad_zooms_only_while_aim_is_held_and_the_setting_is_on() {
        use crate::state::pad_zoom_step;
        for (input, step) in [(Input::PadDUp, Some(true)), (Input::PadDUpHold, Some(true)), (Input::PadDDown, Some(false)), (Input::PadDDownHold, Some(false)), (Input::PadDLeft, None), (Input::PadDRight, None), (Input::PadA, None), (Input::WheelUp, None)] {
            assert_eq!(pad_zoom_step(true, true, input), step, "{input:?} with the trigger");
            assert_eq!(pad_zoom_step(true, false, input), None, "{input:?} without it keeps its own binding");
            assert_eq!(pad_zoom_step(false, true, input), None, "{input:?} with the setting off");
        }
    }

    #[test]
    fn the_zoom_steps_are_taken_once() {
        let mut p = Pressed { zoom_in: true, ..Pressed::default() };
        assert_eq!(p.zoom_step_actions(), (true, false));
        assert_eq!(p.zoom_step_actions(), (false, false));
        let mut q = Pressed { zoom_out: true, ..Pressed::default() };
        assert_eq!(q.zoom_step_actions(), (false, true));
    }

    #[test]
    fn without_it_a_tap_still_steps_and_stays() {
        // A tap's edges through the same path the keys take: one step, no release, the scope stays
        let mut pressed = Pressed::default();
        for (down, held) in [(true, None), (false, Some(0.1))] {
            let (step, release, _) = aim_zoom(false, down, held, false, true);
            pressed.zoom |= step;
            pressed.zoom_release |= release;
        }
        assert_eq!(pressed.zoom_actions(), (true, false));
        let mut l = rogue_reborn::gadget::Loadout::default();
        l.cycle_zoom(&[6.0]);
        assert_eq!(l.zoom, 1, "stays zoomed with nothing to release it");
        // A hand-off with the setting off leaves it alone
        pressed.hand_off(false);
        assert_eq!(pressed.zoom_actions(), (false, false));
    }

    #[test]
    fn invert_mouse_looks_down_where_the_mouse_looked_up() {
        let turned = |invert: bool| {
            let mut camera = Camera::new();
            let [dx, dy] = mouse_turn([30.0, -20.0], true, invert);
            look(&mut camera, dx, dy, 0.1, 89.0);
            (camera.yaw, camera.pitch)
        };
        assert_eq!(turned(false), (-3.0, 2.0));
        assert_eq!(turned(true), (-3.0, -2.0), "up and down only");
    }

    #[test]
    fn without_mouse_look_the_mouse_does_not_turn_the_view() {
        assert_eq!(mouse_turn([30.0, -20.0], false, false), [0.0, 0.0]);
        assert_eq!(mouse_turn([30.0, -20.0], false, true), [0.0, 0.0]);
        assert_eq!(mouse_turn([30.0, -20.0], true, false), [30.0, -20.0]);
    }

    #[test]
    fn twice_the_sensitivity_turns_twice_as_far() {
        let (mut slow, mut fast) = (Camera::new(), Camera::new());
        look(&mut slow, 30.0, -20.0, 0.1, 89.0);
        look(&mut fast, 30.0, -20.0, 0.2, 89.0);
        assert_eq!((slow.yaw, slow.pitch), (-3.0, 2.0));
        assert_eq!((fast.yaw, fast.pitch), (-6.0, 4.0));
        look(&mut fast, 0.0, -1000.0, 0.2, 89.0);
        assert_eq!(fast.pitch, 89.0);
    }

    #[test]
    fn the_mouse_and_stick_stop_at_the_look_limit() {
        for limit in [rogue_reborn::sim::LOOK_LIMIT, rogue_reborn::sim::FREE_LOOK_LIMIT] {
            let mut camera = Camera::new();
            for (dy, want) in [(-1000.0, limit), (2000.0, -limit)] {
                look(&mut camera, 0.0, dy, 0.2, limit);
                assert_eq!(camera.pitch, want);
            }
        }
    }

    // Half a circle a second, and through a scope that halves the field of view a quarter
    #[test]
    fn a_turn_key_held_a_second_turns_half_a_circle_and_less_through_a_scope() {
        for (zoom, want) in [(1.0, 180.0), (2.0, 90.0)] {
            let mut toggles = crate::state::Toggles::new(&crate::args::Args::default(), 0);
            (toggles.zoom_factor, toggles.modern_view) = (zoom, false);
            let mut camera = Camera::new();
            for (held, pick) in [([true, false, false, false], 1.0), ([false, true, false, false], -1.0)] {
                camera.yaw = 0.0;
                for _ in 0..60 {
                    turn_keys(&mut camera, held, KEY_TURN / 60.0 * toggles.view_ratio(0.0), 60.0);
                }
                assert!((camera.yaw - pick * want).abs() < 0.01, "zoom {zoom}: {}", camera.yaw);
            }
            turn_keys(&mut camera, [false, false, true, false], 100.0, 60.0);
            assert_eq!(camera.pitch, 60.0);
            turn_keys(&mut camera, [false, false, false, true], 200.0, 60.0);
            assert_eq!(camera.pitch, -60.0);
        }
    }

    #[test]
    fn numpad_9_and_3_are_defend_and_breach_whatever_num_lock_says() {
        use glfw::{Action, Key};
        let mut held = std::collections::HashMap::new();
        for (key, input) in [(Key::Kp9, Input::Kp9), (Key::Kp3, Input::Kp3), (Key::PageUp, Input::PageUp), (Key::PageDown, Input::PageDown)] {
            assert_eq!(held_input(&mut held, key, Action::Press), Some(input), "{key:?}");
            assert_eq!(held_input(&mut held, key, Action::Repeat), Some(input));
            assert_eq!(held_input(&mut held, key, Action::Release), Some(input));
        }
        assert!(held.is_empty());
    }

    #[test]
    fn a_repeat_with_no_press_seen_is_nothing() {
        use glfw::{Action, Key};
        let mut held = std::collections::HashMap::new();
        assert_eq!(held_input(&mut held, Key::Kp9, Action::Repeat), None);
        assert!(held.is_empty());
    }
}
