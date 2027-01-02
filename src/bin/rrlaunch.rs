//! rrlaunch: the desktop launcher. Picks a mission and plays it in `rr`, which sits beside it.

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    rogue_reborn::crashlog::install();
    rogue_reborn::own_console::leave();
    let mut game_dir: Option<PathBuf> = None;
    let mut screenshot: Option<PathBuf> = None;
    let mut crosshair = false;
    let mut campaign = false;
    let mut focus_set: Option<String> = None;
    let mut pick: Option<String> = None;
    let mut size: Option<[f32; 2]> = None;
    let mut page: Option<rogue_reborn::launcher::flow::Screen> = None;
    let mut roster: Option<usize> = None;
    let mut kit_type: Option<String> = None;
    let mut tile: Option<usize> = None;
    let mut state: Option<String> = None;
    let mut it = std::env::args().skip(1);
    while let Some(word) = it.next() {
        match word.as_str() {
            "--game-dir" => game_dir = it.next().map(PathBuf::from),
            "--screenshot" => screenshot = it.next().map(PathBuf::from),
            "--pick" => pick = it.next(),
            "--crosshair" => crosshair = true,
            "--campaign" => campaign = true,
            "--focus-set" => focus_set = it.next(),
            // Headless-picture options (not in --help): the screen to open, men already on the roster, the kit type, the tile lit
            "--page" => {
                let given = it.next();
                match given.as_deref().and_then(rogue_reborn::launcher::app::page_screen) {
                    Some(screen) => page = Some(screen),
                    None => {
                        eprintln!("{}", rogue_reborn::launcher::app::page_usage(given.as_deref()));
                        std::process::exit(2);
                    }
                }
            }
            "--roster" => roster = it.next().and_then(|n| n.parse().ok()),
            "--kit-type" => kit_type = it.next(),
            "--proof" => state = it.next(),
            "--gear-tile" => tile = it.next().and_then(|n| n.parse().ok()),
            "--scan" => {
                // What the library finds in a folder, as text (for the player and for tools)
                let dir = PathBuf::from(it.next().unwrap_or_else(|| ".".into()));
                print!("{}", rogue_reborn::launcher::library::report(&rogue_reborn::launcher::library::scan(&dir)));
                return Ok(());
            }
            "--size" => size = it.next().and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some([w.parse().ok()?, h.parse().ok()?])
            }),
            "--help" | "-h" => {
                println!("rrlaunch [--game-dir DIR] [--pick MISSION] [--crosshair] [--campaign] [--focus-set SET] [--scan DIR] [--size WxH] [--screenshot FILE.png]: pick a mission and play it in rr");
                return Ok(());
            }
            other => eprintln!("rrlaunch: ignoring {other}"),
        }
    }
    let saved = rogue_reborn::config::default_path().ok().and_then(|p| rogue_reborn::config::saved_game_dir(&p));
    let here = std::env::current_dir().unwrap_or_default();
    // The folder chosen in LIBRARY wins over the folder the launcher starts in
    let root = match rogue_reborn::gamedata::launcher_root(&here, game_dir.as_deref(), saved.as_deref()) {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    // The game rr is started on is the launcher's: the folder LIBRARY kept is passed to it as well
    let game_dir = game_dir.or_else(|| (saved.as_deref() == Some(root.as_path())).then(|| root.clone()));
    // The program's own tables (splash pictures, music, mission types) are read once for each build
    // on a thread (the window opens first; a start of the game waits for them)
    let job = rogue_reborn::menus_make::start_tables_job(&root);
    // A game folder with no menus file, or one made from another program file, gets it made on a thread too
    let menus = rogue_reborn::menus_make::start_job(&root);
    let no_game = !rogue_reborn::gamedata::is_install(&root) && rogue_reborn::gamespec::detect(&root).is_none();
    // Beside the launcher, or in bin/ as the release package has it
    let rr = std::env::current_exe()
        .map(|e| rogue_reborn::portable::program_for(&e, "rr"))
        .unwrap_or_else(|_| PathBuf::from("rr"));
    // A portable copy that cannot write its own folder says so
    let warning = rogue_reborn::portable::warning();
    if let Some(line) = &warning {
        eprintln!("{line}");
    }
    let mut options = eframe::NativeOptions::default();
    // The window opens at the size asked for, else maximized; restored, it is at most 1600x900 of the screen
    options.viewport = options.viewport.with_inner_size(size.unwrap_or([1600.0, 900.0])).with_min_inner_size([1024.0, 640.0]).with_title("Open-RSE").with_maximized(starts_maximized(size, screenshot.is_some()));
    eframe::run_native("Open-RSE", options, Box::new(move |_cc| Ok(Box::new(rogue_reborn::launcher::app::Launcher::new(rr, game_dir, &root).with_screenshot(screenshot).with_pick(pick).with_crosshair_page(crosshair).with_campaign_page(campaign).with_focus_set(focus_set).with_page(page, roster, kit_type, tile, state).with_tables_job_if(job).with_menus_job_if(menus).with_no_game(no_game).with_warning(warning)))))
}

/// Whether the window opens maximized: always, but for a size asked for and a picture run
fn starts_maximized(size: Option<[f32; 2]>, picture: bool) -> bool {
    size.is_none() && !picture
}

#[cfg(test)]
mod tests {
    use super::starts_maximized;

    #[test]
    fn the_window_opens_maximized_unless_a_size_or_a_picture_is_asked_for() {
        assert!(starts_maximized(None, false));
        assert!(!starts_maximized(Some([1280.0, 720.0]), false));
        assert!(!starts_maximized(None, true));
    }
}
