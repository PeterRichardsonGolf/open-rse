//! The window and its OpenGL state.

use glfw::Context;
use crate::args::Args;
use crate::opengl::*;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 1024;

pub fn open(args: &Args) -> (glfw::Glfw, glfw::PWindow, glfw::GlfwReceiver<(f64, glfw::WindowEvent)>) {
    // Initialize GLFW. The portal drawing masks the screen with the stencil buffer, so ask
    // for one rather than hope the default has it.
    let mut glfw = glfw::init_no_callbacks().unwrap();
    glfw.window_hint(glfw::WindowHint::StencilBits(Some(8)));
    glfw.window_hint(glfw::WindowHint::DepthBits(Some(24)));
    // A screenshot run draws into a window that never shows, so it doesn't cover the desktop
    let hidden = args.screenshot.is_some() || args.dump;
    glfw.window_hint(glfw::WindowHint::Visible(!hidden));
    let title = "Wireframe Viewer";
    // RR_FULLSCREEN=1 (the launcher script's switch) works like --fullscreen
    let fullscreen = args.fullscreen || std::env::var_os("RR_FULLSCREEN").is_some();
    // --window-size is the older name of --resolution
    let resolution = args.resolution.or(args.window_size.map(|s| [s.0 as u32, s.1 as u32]));
    let (mut window, events) = if fullscreen && !hidden {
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
    // Key events then say whether Num Lock is on (the NumPad's 9 and 3 are Page Up and Down when it is off)
    window.set_store_lock_key_mods(true);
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
