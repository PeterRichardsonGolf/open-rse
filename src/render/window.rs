//! The window and its OpenGL state.

use glfw::Context;
use crate::args::Args;
use crate::opengl::*;

const WIDTH: u32 = rogue_reborn::hud_layout::DEFAULT_WINDOW[0];
const HEIGHT: u32 = rogue_reborn::hud_layout::DEFAULT_WINDOW[1];

/// Held by a test while it has a window open: GLFW may not be started or stopped on two threads at
/// once, and the tests run side by side
#[cfg(test)]
pub fn one_window_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static OPEN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// A test that opens a window has no screen to open it on (an automatic build has none): it says so and passes
#[cfg(test)]
pub fn no_display() -> bool {
    let none = cfg!(target_os = "linux") && ["DISPLAY", "WAYLAND_DISPLAY"].iter().all(|v| std::env::var_os(v).is_none_or(|d| d.is_empty()));
    if none {
        eprintln!("SKIPPED: no display");
    }
    none
}

/// The monitor's sizes, and the size the game's window opened at
static SIZES: std::sync::OnceLock<(Vec<String>, String)> = std::sync::OnceLock::new();

/// What the RESOLUTION row lists and which one it shows, with `saved` in the settings; None before a window opened
pub fn resolution_row(saved: &str) -> Option<(Vec<String>, usize)> {
    SIZES.get().map(|(list, opened)| row_of(list, opened, saved))
}

/// The row shows the saved size, or the size the window opened at when nothing is saved. A size the
/// monitor does not list goes first, so the row never shows a size that is not the one in use
fn row_of(list: &[String], opened: &str, saved: &str) -> (Vec<String>, usize) {
    let shown = if saved.is_empty() { opened } else { saved };
    match list.iter().position(|s| s.eq_ignore_ascii_case(shown)) {
        Some(at) => (list.to_vec(), at),
        None => (std::iter::once(shown.to_string()).chain(list.iter().cloned()).collect(), 0),
    }
}

/// The monitor's modes as sizes, in its order, each once
pub fn display_sizes(glfw: &mut glfw::Glfw) -> Vec<String> {
    let modes: Vec<[u32; 2]> = glfw.with_primary_monitor(|_, m| m.map(|m| m.get_video_modes().iter().map(|v| [v.width, v.height]).collect())).unwrap_or_default();
    each_once(&modes)
}

/// Puts the monitor's sizes into the settings table's RESOLUTION, after the usual size (nothing saved); with no
/// monitor to ask the setting stays a text
pub fn list_sizes(table: &mut rogue_reborn::cvar::Table) {
    let Ok(mut glfw) = glfw::init_no_callbacks() else { return };
    with_sizes(table, display_sizes(&mut glfw));
}

fn with_sizes(table: &mut rogue_reborn::cvar::Table, sizes: Vec<String>) {
    let Some(e) = table.entries.iter_mut().find(|e| e.name == "video_resolution").filter(|_| !sizes.is_empty()) else { return };
    let after = |first: &str| std::iter::once(first.to_string()).chain(sizes.iter().cloned()).collect();
    e.kind = rogue_reborn::cvar::TableKind::Name { default: String::new(), names: after(""), choices: after("USUAL SIZE") };
}

fn each_once(modes: &[[u32; 2]]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for text in modes.iter().map(|[w, h]| format!("{w}x{h}")) {
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

pub fn open(args: &Args) -> (glfw::Glfw, glfw::PWindow, glfw::GlfwReceiver<(f64, glfw::WindowEvent)>) {
    // Initialize GLFW. The portal drawing masks the screen with the stencil buffer, so ask
    // for one rather than hope the default has it.
    let mut glfw = glfw::init_no_callbacks().unwrap();
    glfw.window_hint(glfw::WindowHint::StencilBits(Some(8)));
    glfw.window_hint(glfw::WindowHint::DepthBits(Some(24)));
    // A screenshot run draws into a window that never shows, so it doesn't cover the desktop
    let hidden = args.screenshot.is_some() || args.dump || args.loading_screenshot.is_some();
    // A split screen's window may be unseen until its starter says (see split::cover)
    glfw.window_hint(glfw::WindowHint::Visible(!hidden && !crate::split::held()));
    let title = "Open-RSE";
    // RR_FULLSCREEN=1 (the launcher script's switch) works like --fullscreen
    let fullscreen = args.fullscreen || std::env::var_os("RR_FULLSCREEN").is_some();
    // --resolution (or its older name --window-size), else the saved RESOLUTION
    let resolution = args.window_resolution();
    // A split screen's window: no border, over the task bar, and never minimised for the focus
    let placed = args.window_at.filter(|_| !hidden);
    if placed.is_some() {
        glfw.window_hint(glfw::WindowHint::Decorated(false));
        glfw.window_hint(glfw::WindowHint::Floating(true));
        glfw.window_hint(glfw::WindowHint::AutoIconify(false));
    }
    let (mut window, events) = if fullscreen && !hidden && placed.is_none() {
        glfw.with_primary_monitor(|glfw, monitor| {
            let Some(monitor) = monitor else {
                eprintln!("--fullscreen: no monitor found, so the game runs in a window");
                let [w, h] = resolution.unwrap_or([WIDTH, HEIGHT]);
                return glfw.create_window(w, h, title, glfw::WindowMode::Windowed);
            };
            // The monitor's own mode, unless --resolution asks for another
            let mode = monitor.get_video_mode();
            let [w, h] = resolution.or(mode.map(|m| [m.width, m.height])).unwrap_or([WIDTH, HEIGHT]);
            glfw.window_hint(glfw::WindowHint::RefreshRate(mode.map(|m| m.refresh_rate)));
            glfw.create_window(w, h, title, glfw::WindowMode::FullScreen(monitor))
        })
    } else {
        let [w, h] = resolution.unwrap_or([WIDTH, HEIGHT]);
        glfw.create_window(w, h, title, glfw::WindowMode::Windowed)
    }
    .expect("Failed to create GLFW window");
    if let Some([x, y]) = placed {
        window.set_pos(x, y);
    }
    let (w, h) = window.get_size();
    let _ = SIZES.set((display_sizes(&mut glfw), format!("{w}x{h}")));
    window.make_current();
    {
        let mut stencil_bits = 0;
        unsafe { glGetIntegerv(GL_STENCIL_BITS, &mut stencil_bits) };
        if stencil_bits == 0 {
            eprintln!("warning: no stencil buffer, so rooms seen through doorways will not be masked (use --no-cull)");
        }
    }
    // vsync gives steady pacing; --max-fps replaces it with an explicit cap
    glfw.set_swap_interval(if args.max_fps.is_some() { glfw::SwapInterval::None } else { glfw::SwapInterval::Sync(1) });
    window.set_key_polling(true);
    window.set_cursor_pos_polling(true);
    window.set_framebuffer_size_polling(true);
    window.set_scroll_polling(true);
    window.set_mouse_button_polling(true);
    window.set_char_polling(true);
    window.set_focus_polling(true);
    window.set_cursor_enter_polling(true);
    gl::load_with(|s| window.get_proc_address(s) as *const _);

    // OpenGL setup
    unsafe {
        let (w, h) = window.get_framebuffer_size();
        glViewport(0, 0, w, h);
        glClearColor(0.1, 0.1, 0.1, 1.0);
        glEnable(GL_DEPTH_TEST);
        glPolygonMode(GL_FRONT_AND_BACK, GL_LINE);
    }
    (glfw, window, events)
}

/// Makes `view` (x, y, width, height in the window's units, y down) the picture the 3D passes
/// draw into. A view smaller than the window is cleared to black all round it first, and the
/// clear that follows stays inside it.
/// (`window` and `framebuffer`: its size in its units and in pixels.)
pub fn set_view([w, h]: [i32; 2], [fw, fh]: [i32; 2], view: [i32; 4]) {
    let (sx, sy) = (fw as f32 / w.max(1) as f32, fh as f32 / h.max(1) as f32);
    let x = (view[0] as f32 * sx).round() as i32;
    let width = (view[2] as f32 * sx).round() as i32;
    let height = (view[3] as f32 * sy).round() as i32;
    // GL counts from the bottom
    let y = fh - (view[1] as f32 * sy).round() as i32 - height;
    unsafe {
        if view != [0, 0, w, h] {
            glDisable(GL_SCISSOR_TEST);
            glClearColor(0.0, 0.0, 0.0, 1.0);
            glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT | GL_STENCIL_BUFFER_BIT);
            glEnable(GL_SCISSOR_TEST);
            glScissor(x, y, width, height);
        }
        glViewport(x, y, width, height);
    }
}

/// The whole window again, for the 2D passes
pub fn set_window([fw, fh]: [i32; 2]) {
    unsafe {
        glDisable(GL_SCISSOR_TEST);
        glViewport(0, 0, fw, fh);
    }
}

/// Alt+Enter (either Enter key) switches between fullscreen and a window while the game runs
pub fn is_fullscreen_toggle(key: glfw::Key, mods: glfw::Modifiers) -> bool {
    matches!(key, glfw::Key::Enter | glfw::Key::KpEnter) && mods.contains(glfw::Modifiers::Alt)
}

/// Puts the window on the whole primary monitor at its own mode, or back in a centred window of
/// the default size, whichever it is not in now
pub fn toggle_fullscreen(glfw: &mut glfw::Glfw, window: &mut glfw::PWindow) {
    let windowed = window.with_window_mode(|m| matches!(m, glfw::WindowMode::Windowed));
    glfw.with_primary_monitor(|_, monitor| {
        let Some(monitor) = monitor else { return };
        let mode = monitor.get_video_mode();
        if windowed {
            let (w, h) = mode.map_or((WIDTH, HEIGHT), |m| (m.width, m.height));
            window.set_monitor(glfw::WindowMode::FullScreen(monitor), 0, 0, w, h, mode.map(|m| m.refresh_rate));
        } else {
            let (mw, mh) = mode.map_or((WIDTH, HEIGHT), |m| (m.width, m.height));
            let (w, h) = (WIDTH.min(mw), HEIGHT.min(mh));
            let (x, y) = ((mw - w) as i32 / 2, (mh - h) as i32 / 2);
            window.set_monitor(glfw::WindowMode::Windowed, x, y, w, h, None);
        }
    });
}

#[cfg(test)]
mod fullscreen_key_tests {
    use super::is_fullscreen_toggle;
    use glfw::{Key, Modifiers};

    #[test]
    fn alt_and_either_enter_toggle_fullscreen_and_nothing_else_does() {
        assert!(is_fullscreen_toggle(Key::Enter, Modifiers::Alt));
        assert!(is_fullscreen_toggle(Key::KpEnter, Modifiers::Alt | Modifiers::NumLock));
        assert!(!is_fullscreen_toggle(Key::Enter, Modifiers::empty()));
        assert!(!is_fullscreen_toggle(Key::Enter, Modifiers::Control));
        assert!(!is_fullscreen_toggle(Key::A, Modifiers::Alt));
    }
}

#[cfg(test)]
mod resolution_tests {
    use super::{each_once, row_of, with_sizes};
    use rogue_reborn::cvar::{Table, TableKind};

    #[test]
    fn the_launchers_settings_table_lists_the_sizes_and_reads_back() {
        let mut toggles = crate::state::Toggles::new(&crate::args::Args::default(), 0);
        let console = crate::state::console(&mut toggles);
        let mut table = Table::of(console.cvars(), &mut toggles);
        with_sizes(&mut table, Vec::new());
        assert!(matches!(table.get("video_resolution").unwrap().kind, TableKind::Text { .. }), "no monitor");
        with_sizes(&mut table, vec!["1920x1080".to_string()]);
        let read = Table::parse(&table.text());
        assert_eq!(read.get("video_resolution").unwrap().kind, TableKind::Name { default: String::new(), names: vec![String::new(), "1920x1080".to_string()], choices: vec!["USUAL SIZE".to_string(), "1920x1080".to_string()] });
    }

    #[test]
    fn a_monitors_sizes_are_listed_once_each_in_its_order() {
        assert_eq!(each_once(&[[640, 480], [640, 480], [1920, 1080], [1280, 720], [1920, 1080]]), ["640x480", "1920x1080", "1280x720"]);
        assert!(each_once(&[]).is_empty());
    }

    #[test]
    fn the_row_shows_the_saved_size_else_the_size_the_window_opened_at() {
        let list = ["640x480", "1920x1080"].map(str::to_string);
        assert_eq!(row_of(&list, "640x480", "1920x1080"), (list.to_vec(), 1));
        assert_eq!(row_of(&list, "1920x1080", ""), (list.to_vec(), 1));
        // One the monitor does not have is added
        assert_eq!(row_of(&list, "1280x1024", ""), (vec!["1280x1024".to_string(), "640x480".to_string(), "1920x1080".to_string()], 0));
        assert_eq!(row_of(&[], "1280x1024", ""), (vec!["1280x1024".to_string()], 0));
    }
}
