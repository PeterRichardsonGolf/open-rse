use super::*;
use content::{Entry, Group};
use crate::binds::Input;

#[test]
fn debug_dump_notice_survives_a_page_change_and_expires() {
    let mut shell = shell();
    assert_eq!(shell.debug_notice(), None);
    let line = "Saved debug/dump-17.png and .txt";
    shell.show_debug_notice(line.to_owned(), 3.0);
    assert_eq!(shell.debug_notice(), Some(line));
    shell.goto("custom_mission");
    shell.tick(2.5);
    assert_eq!(shell.debug_notice(), Some(line));
    shell.tick(0.5);
    assert_eq!(shell.debug_notice(), None);
}

/// A shell of the extractor's shape, without the game's data: texts are their keys
fn shell() -> Shell {
    shell_with("")
}

/// The same, with more screens of the menus file
fn shell_with(extra: &str) -> Shell {
    let mut t = String::from("[screens.main_menu]\nshell_mode = 2\nmusic = { cd_track = 2, loop = true }\nflow = { 0 = \"goto campaign\", 1 = \"goto custom_mission\", 2 = \"goto multiplayer\", 3 = \"goto training\", 4 = \"open options\", 5 = \"open replays\", 6 = \"goto credits\", 7 = \"quit\" }\n");
    let keys = ["MMW_SINGLE_PLAYER", "MMW_CUSTOM_MISSION", "MMW_MULTIPLAYER", "MMW_TRAINING", "MMW_OPTIONS", "MMW_REPLAYS", "MMW_CREDITS", "MMW_QUIT"];
    for (k, key) in keys.iter().enumerate() {
        t += &format!("[[screens.main_menu.widgets]]\nkind = \"button\"\nid = {k}\nx = 430\ny = {}\ntext_key = \"{key}\"\nfont = \"IMPACT24_A\"\nsound = \"I_Mode.wav\"\n\n", 230 + 30 * k);
    }
    t += "[screens.custom_mission]\nshell_mode = 11\n";
    for (id, x, y) in [(0, 483, 429), (1, 24, 429), (2, 24, 399), (3, 442, 169), (4, 474, 169), (5, 523, 169), (6, 555, 169)] {
        t += &format!("[[screens.custom_mission.widgets]]\nkind = \"button\"\nid = {id}\nx = {x}\ny = {y}\nw = 20\nh = 20\nsound = \"I_Select.wav\"\n\n");
    }
    for (id, x, h) in [(7, 25, 148), (8, 179, 318), (9, 405, 80)] {
        t += &format!("[[screens.custom_mission.widgets]]\nkind = \"list\"\nid = {id}\nx = {x}\ny = 61\nw = 146\nh = {h}\nlist_highlight = \"hl\"\nlist_area = [96, {h}]\n\n");
    }
    t += "[screens.training]\nshell_mode = 13\n";
    for (id, y) in [(0, 183), (1, 429), (2, 397)] {
        t += &format!("[[screens.training.widgets]]\nkind = \"text_button\"\nid = {id}\nx = 24\ny = {y}\nw = 133\nh = 24\n\n");
    }
    for (id, y, h) in [(3, 86, 103), (4, 202, 137)] {
        t += &format!("[[screens.training.widgets]]\nkind = \"list\"\nid = {id}\nx = 184\ny = {y}\nw = 195\nh = {h}\nlist_highlight = \"hl\"\n\n");
    }
    t += "[screens.options]\noverlay = true\npages = [{ number = 0, name = \"game\", title_key = \"OMW_GAME\", tab = 83 }, { number = 1, name = \"sound\", title_key = \"OMW_SOUND\", tab = 85 }]\n";
    // The panel: twenty row frames, one under the other, as the original's
    for k in 0..20 {
        t += &format!("[[screens.options.widgets]]\nkind = \"frame\"\nid = -1\nx = 174\ny = {}\nw = 436\nh = 20\npage = \"all\"\n\n", 64 + 20 * k);
    }
    // A dropdown of the original's, the model for ours
    t += "[[screens.options.widgets]]\nkind = \"dropdown\"\nid = 98\nx = 461\ny = 86\nw = 142\nh = 15\nitem_keys = [\"A\", \"B\"]\npage = \"graphics\"\n\n";
    t += "[[screens.options.widgets]]\nkind = \"button\"\nid = 6\nx = 181\ny = 146\nw = 13\nh = 13\ntype = 1\nbitmap = \"opt_radio_btn\"\nframes = 4\ntext_key = \"OMW_ALWAYS_RUN\"\npage = \"game\"\n\n";
    // DETAIL LEVEL, and two of the ADVANCED page's rows: PROJECTED TEXTURES (wired), SHOW WEATHER FX (kept only)
    t += "[[screens.options.widgets]]\nkind = \"dropdown\"\nid = 100\nx = 461\ny = 106\nw = 142\nh = 15\nitem_keys = [\"LOW\", \"MEDIUM\", \"HIGH\"]\npage = \"graphics\"\n\n";
    for (id, y) in [(36, 146), (30, 166), (32, 186)] {
        t += &format!("[[screens.options.widgets]]\nkind = \"button\"\nid = {id}\nx = 181\ny = {y}\nw = 13\nh = 13\ntype = 1\nbitmap = \"opt_radio_btn\"\nframes = 4\npage = \"advanced\"\n\n");
    }
    t += "[[screens.options.widgets]]\nkind = \"label\"\nid = -1\nx = 206\ny = 226\ntext_key = \"OMW_MOUSE_SENSITIVITY\"\nfont = \"OCRB16_A\"\npage = \"game\"\n\n";
    t += "[[screens.options.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 469\ny = 227\nw = 124\nh = 14\nbitmap = \"op_sndfx_vlm\"\nframes = 21\npage = \"game\"\n\n";
    t += "[[screens.options.widgets]]\nkind = \"button\"\nid = 55\nx = 457\ny = 226\nw = 12\nh = 16\nbitmap = \"opt_larrow\"\npage = \"game\"\n\n";
    t += "[[screens.options.widgets]]\nkind = \"button\"\nid = 56\nx = 593\ny = 226\nw = 12\nh = 16\nbitmap = \"opt_rarrow\"\npage = \"game\"\n\n";
    t += "[[screens.options.widgets]]\nkind = \"button\"\nid = 23\nx = 181\ny = 206\nw = 13\nh = 13\ntype = 1\ntext_key = \"OMW_ACTION_MUSIC\"\npage = \"sound\"\n\n";
    let tabs = ["OMW_GAME", "OMW_MODS", "OMW_SOUND", "OMW_GRAPHICS", "OMW_ADVANCED", "OMW_MP_GAME", "OMW_MP_SERVER", "OMW_JOYSTICK", "OMW_REMAP_CONTROLS"];
    let column: Vec<(i64, i64, &str)> = tabs.iter().enumerate().map(|(k, key)| (83 + k as i64, 64 + 32 * k as i64, *key)).chain([(92, 429, "OMW_EXIT")]).collect();
    for (id, y, key) in column {
        t += &format!("[[screens.options.widgets]]\nkind = \"button\"\nid = {id}\nx = 24\ny = {y}\nw = 133\nh = 24\nbitmap = \"sp_mp_medbtn\"\nframes = 4\ntext_key = \"{key}\"\npage = \"all\"\n\n");
    }
    t += "[screens.credits]\nshell_mode = 9\nmusic = { cd_track = 6, loop = true }\nslides = { short = [{ bitmap = \"c0\", ms = 1000 }, { bitmap = \"c1\", ms = 1000 }], long = [] }\n[[screens.credits.widgets]]\nkind = \"bitmap\"\nid = -1\nbitmap = \"dot\"\n";
    // The in-game quick menu and its prompt, as the extractor writes them (offsets from their
    // backgrounds, which are centred)
    t += "[screens.quick_menu]\noverlay = true\ncentred = true\nprompt = \"prompt\"\nkeys = { escape = 4 }\nsurfaces = [{ bitmap = \"haze\", tile = true }, { bitmap = \"quick_menu_bg\", x = 0, y = 0 }]\nflow = { 0 = \"prompt PROMPT_MAIN_MENU main_menu\", 1 = \"options\", 2 = \"status\", 3 = \"prompt PROMPT_ABORT_MISSION abort\", 4 = \"resume\", 5 = \"prompt PROMPT_EXIT_TO_SYSTEM quit\" }\n";
    for (id, key) in ["QMW_MAIN", "QMW_OPTIONS", "QMW_STATUS", "QMW_ABORT_MISSION", "QMW_RETURN_TO_MISSION", "QMW_EXIT_TO_SYSTEM"].iter().enumerate() {
        t += &format!("[[screens.quick_menu.widgets]]\nkind = \"text_button\"\nid = {id}\nx = 13\ny = {}\nw = 213\nh = 21\nbitmap = \"quick_menu_btn\"\nframes = 4\ntext_key = \"{key}\"\nsound = \"I_Select.wav\"\n\n", 35 + 23 * id);
    }
    t += "[[screens.quick_menu.widgets]]\nkind = \"label\"\nid = -1\nx = 13\ny = 4\nw = 213\nh = 19\ntext_key = \"QMW_TITLE\"\nstyle_d8 = 4\nlayer = 2\n\n";
    t += "[screens.prompt]\noverlay = true\ncentred = true\nkeys = { escape = 1, return = 0 }\n";
    t += "[[screens.prompt.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 0\ny = 0\nw = 244\nh = 170\nbitmap = \"dial1_bg\"\nlayer = 0\n\n";
    t += "[[screens.prompt.widgets]]\nkind = \"label\"\nid = -1\nx = 14\ny = 3\nw = 213\nh = 19\ntext_key = \"YNND_TITLE\"\n\n";
    for (id, x, y, key, opt) in [(0, 13, 139, "YNND_YES", ""), (1, 165, 139, "YNND_NO", ""), (2, 15, 113, "YNND_DISABLE", "type = 1\noptional = \"never_show_box\"\n")] {
        t += &format!("[[screens.prompt.widgets]]\nkind = \"text_button\"\nid = {id}\nx = {x}\ny = {y}\nw = 66\nh = 21\ntext_key = \"{key}\"\nsound = \"I_Select.wav\"\n{opt}\n");
    }
    t += "[[screens.prompt.widgets]]\nkind = \"list\"\nid = 3\nx = 4\ny = 38\nw = 236\nh = 67\nlist_area = [213, 67]\nlist_centred = true\nlist_colours = [\"RSC_DIAL1_MESSAGE_TEXT\", \"RSC_DIAL1_MESSAGE_TEXT\", \"RSC_DIAL1_MESSAGE_TEXT\"]\n\n";
    // The results window and its selection window, as the extractor writes them
    t += "[screens.results]\noverlay = true\ntexts = { title = \"EGSW_TITLE\", success = \"EGSW_SUCCESS\", failure = \"EGSW_FAILURE\", aborted = \"EGSW_ABORTED\", team_stats = \"EGSW_TEAM_STATS\", obj_unknown = \"EGSW_OBJ_UNKNOWN\", obj_success = \"EGSW_OBJ_SUCCESS\", obj_failure = \"EGSW_OBJ_FAILURE\", label_1 = \"EGSW_LABEL_1\", label_2 = \"EGSW_LABEL_2\", label_3 = \"EGSW_LABEL_3\", label_4 = \"EGSW_LABEL_4\", status_prompt = \"EGSW_STATUS_PROMPT\", prompt_main_menu = \"PROMPT_MAIN_MENU\", prompt_exit = \"PROMPT_EXIT_TO_SYSTEM\", game_in_progress = \"EGSW_GAME_IN_PROGRESS\" }\nlists = { selection = [\"EGSW_RETRY_ACTION\", \"EGSW_RETRY_PLAN\", \"EGSW_MAIN\", \"EGSW_EXIT\"], retry = [\"EGSW_RETRY_ACTION\", \"EGSW_RETRY_PLAN\"] }\nflow = { 0 = \"open retry\", 1 = \"continue\", 5 = \"view_replay\", 6 = \"save_replay\", 7 = \"open selection\" }\n";
    t += "[[screens.results.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 0\ny = 0\nbitmap = \"pda_top\"\nlayer = 0\n\n";
    for (x, y, w, h) in [(248, 430, 145, 22), (323, 42, 293, 36), (37, 328, 77, 14), (37, 346, 77, 14), (37, 364, 77, 14), (37, 382, 77, 14), (121, 327, 181, 14), (121, 346, 181, 14), (121, 364, 181, 14), (121, 382, 181, 14)] {
        t += &format!("[[screens.results.widgets]]\nkind = \"label\"\nid = -1\nx = {x}\ny = {y}\nw = {w}\nh = {h}\nlayer = 2\n\n");
    }
    for (id, x, key) in [(0, 206, "EGSW_RETRY"), (1, 397, "EGSW_CONTINUE"), (2, 72, "EGSW_PDA_1"), (3, 112, "EGSW_PDA_2"), (4, 152, "EGSW_PDA_3"), (5, 472, "EGSW_VIEW_REPLAY"), (6, 512, "EGSW_SAVE_REPLAY"), (7, 552, "EGSW_SELECTION")] {
        t += &format!("[[screens.results.widgets]]\nkind = \"button\"\nid = {id}\nx = {x}\ny = 430\nw = 30\nh = 30\nhelp_key = \"{key}\"\nhelp_rect = [25, 400, 590, 15]\nsound = \"I_Select.wav\"\nlayer = 2\n\n");
    }
    t += "[[screens.results.widgets]]\nkind = \"list\"\nid = 14\nx = 41\ny = 246\nw = 277\nh = 68\nlist_area = [257, 68]\nlayer = 2\n\n";
    t += "[screens.select]\noverlay = true\ncentred = true\n[[screens.select.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 0\ny = 0\nw = 240\nh = 180\nbitmap = \"quick_menu_bg\"\nlayer = 0\n\n[[screens.select.widgets]]\nkind = \"label\"\nid = -1\nx = 13\ny = 4\nw = 213\nh = 19\ntext_key = \"SDW_TITLE\"\n\n";
    for (id, key) in ["SDW_SELECTION_0", "SDW_SELECTION_1", "SDW_SELECTION_2", "SDW_SELECTION_3", "SDW_SELECTION_4", "SDW_CANCEL"].iter().enumerate() {
        t += &format!("[[screens.select.widgets]]\nkind = \"text_button\"\nid = {id}\nx = 13\ny = {}\nw = 213\nh = 21\ntext_key = \"{key}\"\nsound = \"I_Select.wav\"\n\n", 35 + 23 * id);
    }
    t += extra;
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(&t).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    // A plan folder of the test's own: the main menu's buttons delete the milestone plan, never the user's
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    s.plan_root = Some(dir.join(format!("rr-shell-test-plans-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))));
    s.content = Content {
        training: vec![Group { name: "Fire & Movement".into(), courses: vec![Entry { mission: "m00_fm_shooting_range_1".into(), name: "Shooting Range I".into(), picture: None }, Entry { mission: "m00_fm_shooting_range_2".into(), name: "Shooting Range II".into(), picture: None }], planned: Vec::new() }, Group { name: "Room Clearing".into(), courses: vec![Entry { mission: "m00_rc_double_room_1".into(), name: "Double Room I".into(), picture: None }], planned: Vec::new() }],
        levels: (0..6).map(|t| vec![Entry { mission: format!("bt02_{t}"), name: "BT01 Japanese Embassy".into(), picture: None }, Entry { mission: format!("cl01_{t}"), name: "CL01 Embassy".into(), picture: None }]).collect(),
    };
    s
}

fn starts(s: &mut Shell) -> Option<Vec<String>> {
    s.take_effects().into_iter().find_map(|e| match e {
        Effect::Start(w) => Some(w),
        _ => None,
    })
}

#[test]
fn the_main_menu_starts_with_its_cd_track_and_the_focus_walks_its_column() {
    let mut s = shell();
    assert!(s.take_effects().contains(&Effect::Music { track: 2, looped: true }));
    assert_eq!(s.focus_name().as_deref(), Some("MMW_SINGLE_PLAYER"));
    for _ in 0..3 {
        s.nav(Dir::Down);
    }
    assert_eq!(s.focus_name().as_deref(), Some("MMW_TRAINING"));
    s.nav(Dir::Up);
    assert_eq!(s.focus_name().as_deref(), Some("MMW_MULTIPLAYER"));
    for _ in 0..10 {
        s.nav(Dir::Down);
    }
    assert_eq!(s.focus_name().as_deref(), Some("MMW_QUIT"), "the column ends at QUIT");
}

#[test]
fn quit_quits_at_once_and_campaign_is_a_note() {
    let mut s = shell();
    s.take_effects();
    s.confirm();
    assert!(s.message.is_some(), "campaign is not built yet: a note");
    assert_eq!(s.screen, "main_menu");
    s.confirm();
    assert!(s.message.is_none(), "confirm takes the note away");
    for _ in 0..7 {
        s.nav(Dir::Down);
    }
    s.confirm();
    let fx = s.take_effects();
    assert!(fx.contains(&Effect::Quit) && fx.contains(&Effect::Sound("I_Mode.wav".into())), "{fx:?}");
}

#[test]
fn the_mouse_presses_and_lets_go_on_a_button() {
    let mut s = shell();
    // MMW_TRAINING at 430, 320; without fonts a text is 8 a character, 12 high
    s.pointer_moved([440.0, 325.0]);
    assert_eq!(s.focus_name().as_deref(), Some("MMW_TRAINING"));
    s.press();
    s.pointer_moved([10.0, 10.0]);
    s.release();
    assert_eq!(s.screen, "main_menu", "let go elsewhere: nothing");
    s.pointer_moved([440.0, 325.0]);
    s.press();
    s.release();
    assert_eq!(s.screen, "training");
}

#[test]
fn a_notch_of_a_fine_wheel_moves_a_list_one_row_with_one_sound() {
    let mut s = shell();
    s.goto("custom_mission");
    s.take_effects();
    assert_eq!(s.cm_type, 2);
    // A notch sent as four small turns: nothing until they make a whole one, then one row
    for _ in 0..3 {
        s.wheel(-0.25);
    }
    assert_eq!(s.cm_type, 2);
    s.wheel(-0.25);
    assert_eq!(s.cm_type, 3);
    // A plain wheel's whole notch is one row, as an arrow is
    s.wheel(1.0);
    assert_eq!(s.cm_type, 2);
    // A turn back the other way starts afresh
    s.wheel(0.5);
    s.wheel(-1.0);
    assert_eq!(s.cm_type, 3);
}

#[test]
fn custom_mission_starts_the_chosen_level_with_its_difficulty_and_terrorists() {
    let mut s = shell();
    s.goto("custom_mission");
    assert_eq!(s.focus_name().as_deref(), Some("7"), "the first list has the focus");
    // Terrorist Hunt, the third type, is chosen to begin with (as the retail shot has it)
    assert_eq!(s.cm_type, 2);
    s.nav(Dir::Up);
    assert_eq!(s.cm_type, 1);
    s.nav(Dir::Down);
    assert_eq!(s.cm_type, 2);
    s.nav(Dir::Right);
    s.nav(Dir::Down);
    assert_eq!(s.cm_level, 1);
    // Right of the levels is the stepper, and above it the difficulties
    s.nav(Dir::Right);
    assert_eq!(s.focus_name().as_deref(), Some("3"));
    s.nav(Dir::Up);
    assert_eq!(s.focus_name().as_deref(), Some("9"));
    s.nav(Dir::Down);
    s.nav(Dir::Down);
    assert_eq!(s.cm_difficulty, 2);
    // The stepper: one more
    s.restore(&format!("custom_mission:{}:{}:{}:{}", s.cm_type, s.cm_level, s.cm_difficulty, 20));
    let plus = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 5).unwrap();
    s.focus = Some(plus);
    s.confirm();
    assert_eq!(s.terrorists, 21);
    let start = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 0).unwrap();
    s.focus = Some(start);
    s.take_effects();
    s.confirm();
    assert_eq!(starts(&mut s).unwrap(), ["--mission", "cl01_2", "--difficulty", "hard", "--terrorists", "21"]);
    assert_eq!(s.return_state(), "custom_mission:2:1:2:21");
}

/// MORE HUNT TERRORISTS brings the fire teams with it, on and off; the fire teams' own row changes nothing else
#[test]
fn more_hunt_terrorists_turns_the_fire_teams_with_it() {
    let mut s = shell();
    s.set_cvars(HashMap::from([("hunt_uncapped".to_string(), Cvar::Bool(false)), ("hunt_teams".to_string(), Cvar::Bool(false))]));
    s.open_options();
    let row = |s: &Shell, c: &str| s.options_widgets.iter().position(|w| s.cvar_of(w).as_deref() == Some(c)).unwrap();
    let (more, teams) = (row(&s, "hunt_uncapped"), row(&s, "hunt_teams"));
    let mut press = |i: usize| {
        let w = s.options_widgets[i].clone();
        s.activate_option(i, &w);
        s.take_effects().into_iter().filter_map(|e| match e { Effect::Cvar(l) => Some(l), _ => None }).collect::<Vec<_>>()
    };
    assert_eq!(press(more), ["hunt_uncapped 1", "hunt_teams 1"]);
    assert_eq!(press(teams), ["hunt_teams 0"], "still the player's to switch off");
    assert_eq!(press(teams), ["hunt_teams 1"]);
    assert_eq!(press(more), ["hunt_uncapped 0", "hunt_teams 0"], "the original's count has the original's places");
}

/// Ours (hunt_uncapped): the stepper goes past the original's 30 to 120 with the setting on, and
/// back to 30 at most with it off
#[test]
fn the_terrorists_stepper_goes_to_120_with_hunts_uncapped() {
    let mut s = shell();
    s.goto("custom_mission");
    let button = |s: &Shell, id: i64| s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == id).unwrap();
    let press = |s: &mut Shell, id: i64| {
        s.focus = Some(button(s, id));
        s.confirm();
    };
    press(&mut s, 6);
    assert_eq!(s.terrorists, 30, "the original's most");
    s.cvars.insert("hunt_uncapped".to_string(), Cvar::Bool(true));
    press(&mut s, 5);
    assert_eq!(s.terrorists, 31);
    press(&mut s, 6);
    assert_eq!(s.terrorists, 120);
    s.restore("custom_mission:2:1:1:60");
    assert_eq!(s.terrorists, 60);
    s.focus = Some(button(&s, 0));
    s.take_effects();
    s.confirm();
    assert_eq!(starts(&mut s).unwrap()[4..], ["--terrorists".to_string(), "60".to_string()]);
    // Off again: 30 at most is shown and asked for, and the stepper counts down from there
    s.cvars.insert("hunt_uncapped".to_string(), Cvar::Bool(false));
    s.focus = Some(button(&s, 0));
    s.confirm();
    assert_eq!(starts(&mut s).unwrap()[4..], ["--terrorists".to_string(), "30".to_string()]);
    press(&mut s, 4);
    assert_eq!(s.terrorists, 29);
    s.restore("custom_mission:2:1:1:60");
    assert_eq!(s.terrorists, 30);
}

#[test]
fn an_assault_takes_no_terrorists_and_its_stepper_is_dark() {
    let mut s = shell();
    s.goto("custom_mission");
    s.cm_type = 0;
    let plus = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 5).unwrap();
    assert!(!s.focusable().iter().any(|(i, _)| *i == plus));
    let start = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 0).unwrap();
    s.focus = Some(start);
    s.confirm();
    assert_eq!(starts(&mut s).unwrap(), ["--mission", "bt02_0", "--difficulty", "easy"]);
}

#[test]
fn training_starts_the_course_and_back_goes_to_the_main_menu() {
    let mut s = shell();
    s.goto("training");
    s.nav(Dir::Down);
    assert_eq!(s.tr_group, 1, "the skill sets list moves first");
    s.nav(Dir::Up);
    s.focus = Some(4);
    s.nav(Dir::Down);
    assert_eq!(s.tr_course, 1);
    s.focus = Some(0);
    s.confirm();
    assert_eq!(starts(&mut s).unwrap(), ["--mission", "m00_fm_shooting_range_2"]);
    s.back();
    assert_eq!(s.screen, "main_menu");
}

#[test]
fn options_open_page_by_page_and_set_the_wired_settings() {
    let mut s = shell();
    s.set_cvars(HashMap::from([("sensitivity".to_string(), Cvar::Float { value: 0.1, min: 0.0, max: 10.0, default: 0.1 }), ("music".to_string(), Cvar::Bool(true))]));
    s.focus = Some(4);
    s.confirm();
    assert_eq!(s.active(), "options");
    assert_eq!(s.focus_name().as_deref(), Some("OMW_GAME"));
    // The slider: our default sits on the original's default notch (10 of 20), and a step up is
    // the original's step: nine tenths of the default more
    let slider = s.sliders()[0].clone();
    assert_eq!(s.level(&slider), 10);
    let right = s.options_widgets.iter().position(|w| w.id == 56).unwrap();
    s.focus = Some(right);
    s.take_effects();
    s.confirm();
    let set: Vec<f32> = s.take_effects().iter().filter_map(|e| match e {
        Effect::Cvar(l) => l.strip_prefix("sensitivity ").and_then(|v| v.parse().ok()),
        _ => None,
    }).collect();
    assert!(set.len() == 1 && (set[0] - 0.19).abs() < 1e-5, "{set:?}");
    assert_eq!(s.level(&slider), 11);
    // A toggle that sets nothing here takes neither the focus nor a click, and keeps the original's value
    let run = s.options_widgets.iter().position(|w| w.id == 6).unwrap();
    assert!(!s.focusable().iter().any(|(i, _)| *i == run));
    s.focus = Some(run);
    s.confirm();
    assert!(!s.toggled(&s.options_widgets[run].clone()));
    assert!(!s.take_effects().iter().any(|e| matches!(e, Effect::Cvar(_))));
    // The bumpers walk the tabs: game, sound, then ours
    s.tab(1);
    assert_eq!(s.options.as_ref().unwrap().page, "sound");
    let music = s.options_widgets.iter().position(|w| w.id == 23).unwrap();
    s.focus = Some(music);
    s.confirm();
    assert!(s.take_effects().contains(&Effect::Cvar("music 0".into())));
    for (page, _, _) in pages::PAGES {
        s.tab(1);
        assert_eq!(s.options.as_ref().unwrap().page, page);
    }
    s.tab(1);
    assert_eq!(s.options.as_ref().unwrap().page, "game");
    s.back();
    assert_eq!(s.active(), "main_menu");
}

#[test]
fn our_tabs_follow_the_originals_with_its_rows() {
    let mut s = shell();
    s.set_cvars(HashMap::from([("fov".to_string(), Cvar::Float { value: 90.0, min: 30.0, max: 150.0, default: 90.0 }), ("lean_move".to_string(), Cvar::Bool(true))]));
    let tabs: Vec<&Widget> = s.options_widgets.iter().filter(|w| w.rule.as_deref().is_some_and(|r| r.starts_with("slot") && !r.starts_with("slots"))).collect();
    // Three of ours do not fit the column's step of 32 above MAIN MENU at 429: they close up
    // evenly below REMAP KEYS (320, 24 high) and stop 3 clear of it
    assert_eq!(tabs.iter().map(|t| t.y).collect::<Vec<_>>(), [347, 374, 401]);
    assert!(tabs.iter().all(|t| t.y + t.h + TAB_CLEARANCE <= 429) && tabs.windows(2).all(|p| p[0].y + p[0].h <= p[1].y));
    s.open_options();
    s.show_page("aim");
    let lean = s.options_widgets.iter().position(|w| w.text_key.as_deref() == Some("@WALK WHILE LEANING")).unwrap();
    assert_eq!((s.options_widgets[lean].x, s.options_widgets[lean].y), (181, 66 + 20 * 9));
    s.focus = Some(lean);
    s.confirm();
    assert!(s.take_effects().contains(&Effect::Cvar("lean_move 0".into())));
}

#[test]
fn credits_run_their_slides_on_track_six_and_return() {
    let mut s = shell();
    s.goto("credits");
    assert!(s.take_effects().contains(&Effect::Music { track: 6, looped: true }));
    s.tick(1.1);
    assert_eq!(s.slide, 1);
    s.tick(1.1);
    assert_eq!(s.screen, "main_menu");
}

/// The launcher's OPTIONS > CONTROLS "Game controls" starts rr with `--shell-return options:joystick`: the options window
/// opens over the main menu on that page; a page the menus do not have opens the first, and B closes it to the main menu
#[test]
fn options_starts_rr_on_the_options_window_at_a_page() {
    let mut s = shell();
    s.restore("options:sound");
    assert_eq!(s.active(), "options");
    assert_eq!(s.options.as_ref().unwrap().page, "sound");
    let mut s = shell();
    s.restore("options:no_such_page");
    assert_eq!(s.options.as_ref().unwrap().page, "game");
    s.back();
    assert_eq!(s.active(), "main_menu");
    let mut s = shell();
    s.restore("options");
    assert_eq!((s.active(), s.options.as_ref().unwrap().page.as_str()), ("options", "game"));
}

/// The launcher's CREDITS starts rr with `--shell --shell-return credits`: the shell opens on the credits, their music
/// playing, as the main menu's CREDITS does
#[test]
fn credits_starts_rr_on_the_credits_screen() {
    let mut s = shell();
    s.restore("credits");
    assert_eq!(s.screen, "credits");
    assert!(s.take_effects().contains(&Effect::Music { track: 6, looped: true }));
}

/// The launcher's CREDITS with its return to the launcher (`--shell-return credits --exit-after`): the end of the credits
/// ends rr, so the launcher comes back, in place of the main menu
#[test]
fn credits_started_for_the_launcher_end_rr_when_they_end() {
    let mut s = shell();
    s.credits_end_quits = true;
    s.restore("credits");
    s.take_effects();
    s.tick(1.1);
    s.tick(1.1);
    assert!(s.take_effects().contains(&Effect::Quit), "the credits ended on the main menu");
    // Left early (their button) the same
    let mut s = shell();
    s.credits_end_quits = true;
    s.restore("credits");
    s.take_effects();
    s.goto("main_menu");
    assert!(s.take_effects().contains(&Effect::Quit));
}

#[test]
fn the_screen_draws_its_buttons_highlighted_where_the_focus_is() {
    let mut s = shell();
    s.nav(Dir::Down);
    let d = s.draw();
    let texts: Vec<(&str, Rgb)> = d.iter().filter_map(|x| match x {
        Draw::Text { text, colour, .. } => Some((text.as_str(), *colour)),
        _ => None,
    }).collect();
    assert_eq!(texts.len(), 8);
    assert_eq!(texts[0].0, "MMW_SINGLE_PLAYER");
}

#[test]
fn the_originals_sliders_follow_its_own_scales() {
    // Mouse look: level 10 the default, 0 a tenth, 20 ten times
    assert_eq!(Scale::Sensitivity.value(10), 1.0);
    assert!((Scale::Sensitivity.value(0) - 0.1).abs() < 1e-6 && (Scale::Sensitivity.value(20) - 10.0).abs() < 1e-5);
    assert!((Scale::Sensitivity.value(9) - 0.91).abs() < 1e-6 && (Scale::Sensitivity.value(11) - 1.9).abs() < 1e-6);
    assert_eq!(Scale::Sensitivity.level(0.008727 / ORIGINAL_SENSITIVITY), 10, "the retail default");
    // Volumes 0 to 100 in fives, gamma 0.5 to 2.5 in tenths
    assert_eq!(Scale::Volume.level(100.0), 20);
    assert_eq!(Scale::Gamma.level(0.9), 4);
    assert!((Scale::Gamma.value(4) - 0.9).abs() < 1e-6);
}

#[test]
fn the_bullet_holes_slider_is_the_original_s_20_a_level_from_0_to_400() {
    for level in 0..=20 {
        assert_eq!(Scale::BulletNumber.value(level), 20.0 * level as f32);
        assert_eq!(Scale::BulletNumber.level(Scale::BulletNumber.value(level)), level);
    }
    // The dialog opens at trunc(BulletNumber / 20): a number between steps shows the step below it
    assert_eq!(Scale::BulletNumber.level(240.0), 12);
    assert_eq!(Scale::BulletNumber.level(250.0), 12);
    assert_eq!(Scale::BulletNumber.level(179.0), 8);
    assert_eq!(Scale::BulletNumber.level(160.0), 8);
    assert_eq!(Scale::BulletNumber.level(400.0), 20);
    assert_eq!(Scale::BulletNumber.level(1000.0), 20, "the arrows keep the level inside 0 to 20");
    assert_eq!(wired_scale("bullet_holes"), Some(Scale::BulletNumber));
    assert!(WIRED.contains(&("advanced", 73, "bullet_holes")));
}

#[test]
fn the_advanced_pages_texture_rows_set_our_settings() {
    for row in [("advanced", 33, "mip_skip"), ("advanced", 99, "texture_filtering"), ("advanced", 32, "lod_skip"), ("advanced", 37, "retain_gun_models")] {
        assert!(WIRED.contains(&row), "{row:?}");
    }
}

#[test]
fn the_resolution_row_lists_the_displays_sizes_and_saves_the_one_picked() {
    assert!(WIRED.contains(&("graphics", 98, "video_resolution")));
    let sizes: Vec<String> = ["640x480", "1280x720", "1920x1080"].map(str::to_string).to_vec();
    let mut s = shell();
    s.set_cvars(HashMap::from([("video_resolution".to_string(), Cvar::Name { value: 1, choices: sizes.clone(), names: sizes.clone() })]));
    s.open_options();
    let d = s.options_widgets.iter().position(|w| w.id == 98).unwrap();
    let w = s.options_widgets[d].clone();
    assert!(!s.disabled(&w));
    assert_eq!(s.dropdown_texts(&w), sizes, "the display's sizes, not the menu file's");
    assert_eq!(s.pick_of(&w), 1);
    s.take_effects();
    s.pick_dropdown(d, 2);
    assert!(s.take_effects().contains(&Effect::Cvar("video_resolution 1920x1080".to_string())));
}

#[test]
fn the_game_pages_mouse_map_and_practice_rows_set_our_settings() {
    assert!(WIRED.contains(&("game", 3, "invert_mouse")));
    assert!(WIRED.contains(&("game", 0, "auto_targeting")));
    assert!(WIRED.contains(&("game", 93, "map_zoom")));
    assert!(WIRED.contains(&("game", 2, "mouse_look")));
    assert!(WIRED.contains(&("game", 5, "unlimited_practice")));
    assert!(WIRED.contains(&("game", 95, "action_display")));
    // No row is both: one that works is not one that is only kept
    assert!(STORED.iter().all(|(p, id, _)| !WIRED.iter().any(|(q, k, _)| p == q && id == k)));
}

#[test]
fn the_bullet_holes_slider_sets_the_setting_in_steps_of_20() {
    let mut s = shell();
    s.set_cvars(HashMap::from([("bullet_holes".to_string(), Cvar::Float { value: 240.0, min: 0.0, max: 400.0, default: 240.0 })]));
    for w in s.options_widgets.iter_mut().filter(|w| matches!(w.bitmap.as_deref(), Some("opt_larrow" | "opt_rarrow" | "op_sndfx_vlm"))) {
        w.page = Some("advanced".to_string());
        if w.id == 55 {
            w.id = 73;
        }
    }
    s.open_options();
    let slider = s.sliders()[0].clone();
    assert_eq!(s.level(&slider), 12);
    s.activate(slider.left);
    assert_eq!(s.cvars.get("bullet_holes"), Some(&Cvar::Float { value: 220.0, min: 0.0, max: 400.0, default: 240.0 }));
    assert!(effects_of(&mut s).contains(&Effect::Cvar("bullet_holes 220".to_string())));
    s.set_level(&slider, 20);
    assert!(effects_of(&mut s).contains(&Effect::Cvar("bullet_holes 400".to_string())));
    s.set_level(&slider, 0);
    assert_eq!(s.level(&slider), 0);
}

#[test]
fn the_detail_presets_are_the_originals_table_with_the_ring_rounded_to_the_slider() {
    let get = |level: usize, name: &str| detail_preset(level).into_iter().find(|(n, _)| *n == name).map(|(_, v)| v).unwrap_or_else(|| panic!("{name}"));
    for (name, at) in [("r_fog", [0.0, 1.0, 1.0]), ("show_weatherfx", [0.0, 1.0, 1.0]), ("character_shadows", [0.0, 1.0, 1.0]), ("projected_textures", [0.0, 1.0, 1.0]), ("retain_gun_models", [0.0, 1.0, 1.0]), ("particle_fountains", [4.0, 8.0, 12.0]), ("bullet_holes", [20.0, 100.0, 240.0])] {
        for level in 0..3 {
            assert_eq!(get(level, name), at[level], "{name} at {level}");
        }
    }
    // Every level: sky on, LOD, MIP and darkmaps 0, dynamic lighting on, linear filtering, antialiased fonts
    for level in 0..3 {
        for (name, v) in [("r_sky", 1.0), ("lod_skip", 0.0), ("mip_skip", 0.0), ("darkmaps", 0.0), ("r_dynamiclighting", 1.0), ("texture_filtering", 1.0), ("antialiased_fonts", 1.0)] {
            assert_eq!(get(level, name), v, "{name} at {level}");
        }
        // The gamma and its switch are left alone
        assert!(detail_preset(level).iter().all(|(n, _)| !n.contains("gamma")));
    }
}

#[test]
fn picking_a_detail_level_writes_its_preset_into_the_advanced_settings() {
    let mut s = shell();
    let mut cvars = HashMap::new();
    for name in ["r_fog", "show_weatherfx", "character_shadows", "projected_textures", "retain_gun_models", "r_sky", "lod_skip", "mip_skip", "darkmaps", "r_dynamiclighting", "antialiased_fonts"] {
        cvars.insert(name.to_string(), Cvar::Bool(true));
    }
    for name in ["particle_fountains", "texture_filtering"] {
        cvars.insert(name.to_string(), Cvar::Int { value: 7, choices: vec![] });
    }
    cvars.insert("bullet_holes".to_string(), Cvar::Float { value: 240.0, min: 0.0, max: 400.0, default: 240.0 });
    cvars.insert("detail_level".to_string(), Cvar::Int { value: 1, choices: vec!["low".into(), "medium".into(), "high".into()] });
    s.set_cvars(cvars);
    s.open_options();
    s.show_page("graphics");
    let list = s.options_widgets.iter().position(|w| w.id == 100).unwrap();
    assert!(!s.disabled(&s.options_widgets[list].clone()), "the row is live");
    assert_eq!(s.pick_of(&s.options_widgets[list].clone()), 1);
    s.take_effects();
    s.pick_dropdown(list, 0);
    let fx = effects_of(&mut s);
    assert!(fx.contains(&Effect::Cvar("detail_level 0".to_string())));
    for line in ["r_fog 0", "show_weatherfx 0", "character_shadows 0", "projected_textures 0", "retain_gun_models 0", "bullet_holes 20", "particle_fountains 4", "r_sky 1", "texture_filtering 1", "antialiased_fonts 1", "darkmaps 0"] {
        assert!(fx.contains(&Effect::Cvar(line.to_string())), "{line} in {fx:?}");
    }
    assert_eq!(s.cvars.get("bullet_holes"), Some(&Cvar::Float { value: 20.0, min: 0.0, max: 400.0, default: 240.0 }));
    assert_eq!(s.cvars.get("r_fog"), Some(&Cvar::Bool(false)));
    // High: the ring 250 reads as the slider's 240
    s.pick_dropdown(list, 2);
    assert_eq!(s.cvars.get("bullet_holes"), Some(&Cvar::Float { value: 240.0, min: 0.0, max: 400.0, default: 240.0 }));
    assert_eq!(s.cvars.get("particle_fountains"), Some(&Cvar::Int { value: 12, choices: vec![] }));
}

#[test]
fn the_character_and_weather_rows_show_what_is_kept_and_change_it() {
    let mut s = shell();
    s.set_cvars(HashMap::from([("lod_skip".to_string(), Cvar::Bool(true)), ("show_weatherfx".to_string(), Cvar::Bool(true)), ("projected_textures".to_string(), Cvar::Bool(false))]));
    s.open_options();
    s.show_page("advanced");
    let lod = s.options_widgets.iter().find(|w| w.id == 32).unwrap().clone();
    assert!(!s.disabled(&lod));
    assert!(s.toggled(&lod), "it shows what DETAIL LEVEL kept");
    // SHOW WEATHER FX works: the rain and the snow need it
    let weather = s.options_widgets.iter().find(|w| w.id == 30).unwrap().clone();
    assert!(!s.disabled(&weather));
    assert!(s.toggled(&weather));
    s.activate(s.options_widgets.iter().position(|w| w.id == 30).unwrap());
    assert!(effects_of(&mut s).contains(&Effect::Cvar("show_weatherfx 0".to_string())));
    // PROJECTED TEXTURES works: the pool of blood needs it
    let projected = s.options_widgets.iter().find(|w| w.id == 36).unwrap().clone();
    assert!(!s.disabled(&projected));
    assert!(!s.toggled(&projected));
    s.activate(s.options_widgets.iter().position(|w| w.id == 36).unwrap());
    assert!(effects_of(&mut s).contains(&Effect::Cvar("projected_textures 1".to_string())));
}

#[test]
fn the_options_we_do_not_have_show_what_the_original_stores_dimmed() {
    use crate::winreg::RegValue;
    let mut s = shell();
    s.set_cvars(HashMap::from([("music".to_string(), Cvar::Bool(false))]));
    s.registry = HashMap::from([
        ("AlwaysRun".to_string(), RegValue::Str("TRUE".into())),
        ("ActionMusicOn".to_string(), RegValue::Str("TRUE".into())),
        ("MouseRadiansPerPixel".to_string(), RegValue::Str("0.008727".into())),
    ]);
    s.open_options();
    let run = s.options_widgets.iter().position(|w| w.id == 6).unwrap();
    let w = s.options_widgets[run].clone();
    assert!(s.toggled(&w) && s.disabled(&w));
    // Neither a click nor a confirm changes it
    s.take_effects();
    s.pointer_moved([185.0, 150.0]);
    s.press();
    s.release();
    s.focus = Some(run);
    s.confirm();
    assert!(s.toggled(&w), "still the original's value");
    assert!(s.take_effects().is_empty(), "no sound, no setting");
    // Ours wins where we have the setting
    let music = s.options_widgets.iter().position(|w| w.id == 23).unwrap();
    let m = s.options_widgets[music].clone();
    assert!(!s.toggled(&m) && !s.disabled(&m));
    // Without a sensitivity setting the slider shows the original's own, on its default notch,
    // and its arrows are dark
    let slider = s.sliders()[0].clone();
    assert_eq!(s.level(&slider), 10);
    assert!(s.disabled(&s.options_widgets[slider.left].clone()) && s.disabled(&s.options_widgets[slider.right].clone()));
    // The tabs and REMAP KEYS work
    let remap = s.options_widgets.iter().find(|w| w.id == 91).unwrap().clone();
    let game = s.options_widgets.iter().find(|w| w.id == 83).unwrap().clone();
    assert!(!s.disabled(&remap) && !s.disabled(&game));
    let d = s.draw();
    assert!(d.iter().any(|x| matches!(x, Draw::Bitmap { frame: 1, alpha, .. } if *alpha < 1.0)), "a dimmed, checked box");
}

#[test]
fn the_aim_zoom_slider_fills_toward_the_right_as_the_zoom_grows() {
    let mut s = shell();
    let mut cvars = our_cvars();
    cvars.insert("aim_fov_scale".to_string(), Cvar::Float { value: 1.0, min: 0.25, max: 1.0, default: 0.8 });
    s.set_cvars(cvars);
    s.open_options();
    s.show_page("aim");
    let slider = s.sliders().into_iter().find(|sl| s.options_widgets[sl.left].cvar.as_deref() == Some("aim_fov_scale")).expect("the aim zoom slider");
    let scale = |s: &Shell| match s.cvars.get("aim_fov_scale") { Some(Cvar::Float { value, .. }) => *value, _ => panic!() };
    let set = |s: &mut Shell, v: f32| { if let Some(Cvar::Float { value, .. }) = s.cvars.get_mut("aim_fov_scale") { *value = v; } };
    // No zoom (1.0) is the left end, the least the setting allows the right end, and 0.8875 sits at notch 3
    assert_eq!(s.level(&slider), 0);
    set(&mut s, 0.25);
    assert_eq!(s.level(&slider), 20);
    set(&mut s, 0.8875);
    assert_eq!(s.level(&slider), 3);
    // A press of the right arrow (a click, or confirm on it with the pad) zooms further: the value falls
    s.activate(slider.right);
    assert_eq!(s.level(&slider), 4);
    assert!(scale(&s) < 0.8875, "{}", scale(&s));
    // The left arrow goes back toward no zoom
    s.activate(slider.left);
    s.activate(slider.left);
    assert_eq!(s.level(&slider), 2);
    assert!(scale(&s) > 0.8875);
}

#[test]
fn every_notch_of_the_wired_sliders_reads_back_as_set() {
    // The real ranges (state.rs): sensitivity 0..10 (above 0), default 0.1; gamma 0.1..3; the
    // music's volume 0..1. Every scale's notch 20 is inside its range (sensitivity's is 1.0).
    for (cvar, value, min, max, default, left) in [("sensitivity", 0.1, 0.0, 10.0, 0.1, 55), ("gamma", 0.9, 0.1, 3.0, 0.9, 71), ("music_volume", 0.5, 0.0, 1.0, 0.5, 69), ("master_sound_volume", 1.0, 0.0, 1.0, 1.0, 57), ("ambient_sound_volume", 1.0, 0.0, 1.0, 1.0, 59), ("gunshot_sound_volume", 1.0, 0.0, 1.0, 1.0, 61), ("footstep_sound_volume", 1.0, 0.0, 1.0, 1.0, 63), ("radio_sound_volume", 1.0, 0.0, 1.0, 1.0, 65), ("shell_sound_volume", 1.0, 0.0, 1.0, 1.0, 67)] {
        let mut s = shell();
        s.set_cvars(HashMap::from([(cvar.to_string(), Cvar::Float { value, min, max, default })]));
        // The fixture has one slider: it is made the one under test, on that setting's page
        let page = WIRED.iter().find(|(_, _, c)| *c == cvar).unwrap().0;
        for w in s.options_widgets.iter_mut().filter(|w| matches!(w.bitmap.as_deref(), Some("opt_larrow" | "opt_rarrow" | "op_sndfx_vlm"))) {
            w.page = Some(page.to_string());
            if w.id == 55 {
                w.id = left;
            }
        }
        s.open_options();
        let slider = s.sliders()[0].clone();
        for notch in 0..=20 {
            s.set_level(&slider, notch);
            assert_eq!(s.level(&slider), notch, "{cvar} notch {notch}: {:?}", s.cvars.get(cvar));
            let Some(Cvar::Float { value, .. }) = s.cvars.get(cvar) else { panic!() };
            assert!((*value > min || (*value == min && cvar != "sensitivity")) && *value <= max, "{cvar} {value} is in its range");
        }
    }
}

fn effects_of(s: &mut Shell) -> Vec<Effect> {
    s.take_effects().into_iter().filter(|e| !matches!(e, Effect::Sound(_) | Effect::Music { .. } | Effect::MusicStop | Effect::TestSound(_))).collect()
}

/// The quick menu's button `k` lit: the first move lights its first button
fn to_button(s: &mut Shell, k: usize) {
    for _ in 0..=k {
        s.nav(Dir::Down);
    }
}

#[test]
fn the_quick_menu_opens_with_nothing_lit_and_escape_returns_to_the_mission() {
    let mut s = shell();
    s.take_effects();
    s.open_quick_menu();
    assert_eq!(s.active(), "quick_menu");
    assert!(s.quick_menu_open());
    assert_eq!(s.focus_name(), None, "nothing is lit until a key, the pad or the pointer moves");
    s.confirm();
    assert!(s.quick_menu_open() && effects_of(&mut s).is_empty(), "confirm with nothing lit does nothing");
    s.nav(Dir::Down);
    assert_eq!(s.focus_name().as_deref(), Some("QMW_MAIN"));
    // Escape is its button 4, RETURN TO MISSION
    s.back();
    assert_eq!(effects_of(&mut s), vec![Effect::Resume]);
    assert!(!s.quick_menu_open());
    assert_eq!(s.active(), "game");
    // and the button itself
    s.open_quick_menu();
    to_button(&mut s, 4);
    assert_eq!(s.focus_name().as_deref(), Some("QMW_RETURN_TO_MISSION"));
    s.confirm();
    let fx = s.take_effects();
    assert!(fx.contains(&Effect::Resume) && fx.contains(&Effect::Sound("I_Select.wav".into())), "{fx:?}");
}

#[test]
fn main_menu_abort_and_exit_ask_first_and_no_returns_to_the_mission() {
    let mut s = shell();
    s.open_quick_menu();
    s.take_effects();
    to_button(&mut s, 0);
    s.confirm();
    assert_eq!(s.active(), "prompt", "MAIN MENU asks");
    assert_eq!(s.focus_name(), None);
    assert!(effects_of(&mut s).is_empty());
    // Escape is NO, and NO goes back to the mission as RETURN TO MISSION does
    s.back();
    assert_eq!(effects_of(&mut s), vec![Effect::Resume]);
    assert!(!s.quick_menu_open());
    // YES, with Return whatever has the focus
    s.open_quick_menu();
    to_button(&mut s, 0);
    s.confirm();
    s.nav(Dir::Right);
    s.nav(Dir::Right);
    assert_eq!(s.focus_name().as_deref(), Some("YNND_NO"));
    s.enter();
    assert_eq!(effects_of(&mut s), vec![Effect::MainMenu]);
    for (button, then) in [(3, Effect::Abort), (5, Effect::Quit)] {
        s.open_quick_menu();
        to_button(&mut s, button);
        s.confirm();
        assert_eq!(s.active(), "prompt");
        s.nav(Dir::Left);
        assert_eq!(s.focus_name().as_deref(), Some("YNND_YES"));
        s.confirm();
        assert_eq!(effects_of(&mut s), vec![then]);
    }
}

fn with_restart(on: bool) -> Shell {
    let mut s = shell();
    s.set_cvars(HashMap::from([(RESTART_CVAR.to_string(), Cvar::Bool(on))]));
    s
}

fn quick_texts(s: &Shell) -> Vec<String> {
    s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, .. } => Some(text), _ => None }).collect()
}

#[test]
fn the_restart_button_is_only_there_with_its_setting_on() {
    let mut off = with_restart(false);
    off.open_quick_menu();
    assert!(!quick_texts(&off).iter().any(|t| t == "RESTART MISSION"));
    assert_eq!(off.placed.iter().filter(|w| w.kind.is_button()).count(), 6);
    let mut on = with_restart(true);
    on.open_quick_menu();
    assert!(quick_texts(&on).iter().any(|t| t == "RESTART MISSION"));
    // Below ABORT MISSION, a button's step on; the buttons under it a step lower
    // (the window is centred, so its place moves up by half the step: heights are from its top)
    let y = |s: &Shell, key: &str| s.placed.iter().find(|w| w.text_key.as_deref() == Some(key)).unwrap().y - s.origin[1];
    assert_eq!(y(&on, "@RESTART MISSION") - y(&on, "QMW_ABORT_MISSION"), 23);
    assert_eq!(y(&on, "QMW_RETURN_TO_MISSION") - y(&on, "@RESTART MISSION"), 23);
    assert_eq!(y(&on, "QMW_EXIT_TO_SYSTEM") - y(&off, "QMW_EXIT_TO_SYSTEM"), 23);
    assert_eq!(y(&on, "QMW_MAIN"), y(&off, "QMW_MAIN"));
}

#[test]
fn restart_asks_first_yes_sends_a_retry_and_no_returns_to_the_mission() {
    let mut s = with_restart(true);
    s.open_quick_menu();
    s.take_effects();
    // Reached by the d-pad: after ABORT MISSION (the fourth button)
    to_button(&mut s, 3);
    s.nav(Dir::Down);
    assert_eq!(s.focus_name().as_deref(), Some("RESTART MISSION"));
    s.confirm();
    assert_eq!(s.active(), "prompt");
    assert!(quick_texts(&s).iter().any(|t| t.contains("restart mission")), "{:?}", quick_texts(&s));
    s.nav(Dir::Left);
    assert_eq!(s.focus_name().as_deref(), Some("YNND_YES"));
    s.confirm();
    assert_eq!(effects_of(&mut s), vec![Effect::Retry]);
    // NO, as Escape: the mission goes on
    s.open_quick_menu();
    to_button(&mut s, 4);
    s.confirm();
    assert_eq!(s.active(), "prompt");
    s.back();
    assert_eq!(effects_of(&mut s), vec![Effect::Resume]);
    assert!(!s.quick_menu_open());
}

#[test]
fn a_click_on_restart_asks_and_abort_keeps_its_own_answer() {
    let mut s = with_restart(true);
    s.open_quick_menu();
    let r = s.placed.iter().find(|w| w.id == RESTART_ID).unwrap().clone();
    s.pointer_moved([r.x as f32 + 5.0, r.y as f32 + 5.0]);
    s.press();
    s.release();
    assert_eq!(s.active(), "prompt");
    s.back();
    s.take_effects();
    s.open_quick_menu();
    to_button(&mut s, 3);
    s.confirm();
    s.nav(Dir::Left);
    s.confirm();
    assert_eq!(effects_of(&mut s), vec![Effect::Abort]);
}

#[test]
fn the_pointer_shows_the_arrow_once_it_moves() {
    let mut s = shell();
    s.cursor = true;
    let arrow = |s: &Shell| s.draw().into_iter().any(|d| matches!(d, Draw::Bitmap { ref name, .. } if name == CURSOR.0));
    assert!(!arrow(&s), "not before the pointer moves");
    s.pointer_moved([100.0, 100.0]);
    assert!(arrow(&s));
    s.tick(0.25);
    assert!(s.draw().into_iter().any(|d| matches!(d, Draw::Bitmap { ref name, frame: 2, frames: 8, x: 100.0, y: 100.0, .. } if name == CURSOR.0)), "its frames run");
}

#[test]
fn in_a_game_the_backdrop_goes_apart_and_is_the_haze_alone() {
    let mut s = shell();
    s.backdrop_apart = true;
    s.view = [-640.0, -300.0, 1920.0, 1080.0];
    s.open_quick_menu();
    assert!(!s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "haze")));
    let b = s.draw_backdrop();
    assert!(!b.is_empty() && b.iter().all(|d| matches!(d, Draw::Bitmap { name, .. } if name == "haze")), "nothing darkens the view but its dots");
}

#[test]
fn the_prompt_says_what_it_asks_and_has_no_never_show_box() {
    let mut s = shell();
    s.open_quick_menu();
    to_button(&mut s, 3);
    s.confirm();
    let texts: Vec<String> = s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, .. } => Some(text), _ => None }).collect();
    let all = texts.join(" ");
    assert!(all.contains("PROMPT_ABORT_MISSION") && all.contains("YNND_YES") && all.contains("YNND_NO") && all.contains("YNND_TITLE"), "{all}");
    assert!(!all.contains("YNND_DISABLE"), "the quick menu's prompts have no never-show box");
    // The quick menu stays drawn under its prompt
    assert!(all.contains("QMW_TITLE"));
}

/// A new mission played alone opens behind the original's start prompt: ATTENTION, its message in
/// the message list, OK alone in the middle and the never-show box; no quick menu and no haze
/// under it, so the mission's view shows behind it, and the game stands still
#[test]
fn the_start_prompt_has_its_message_ok_alone_and_the_never_show_box() {
    let mut s = shell();
    s.backdrop_apart = true;
    assert!(s.open_start_prompt());
    assert_eq!(s.active(), "prompt");
    assert!(s.quick_menu_open(), "the game stands still behind it");
    let texts = texts_of(&s);
    for want in ["YNND_TITLE", "AW_START_PROMPT", "YNND_OK", "YNND_DISABLE"] {
        assert!(texts.contains(want), "{want}: {texts}");
    }
    assert!(!texts.contains("YNND_YES") && !texts.contains("YNND_NO") && !texts.contains("QMW_TITLE"), "{texts}");
    assert!(s.draw_backdrop().is_empty(), "no haze: the view shows behind it");
    // OK sits where the notice's does: YES's place moved to the middle
    let ok = s.prompt.as_ref().unwrap().widgets.iter().find(|w| w.text_key.as_deref() == Some("YNND_OK")).unwrap().clone();
    let (placed, _) = s.place("prompt");
    let yes = placed.iter().find(|w| w.id == PROMPT_YES).unwrap();
    assert_eq!((ok.x, ok.y), (yes.x + PROMPT_OK_SHIFT, yes.y));
    // It opens with nothing lit, as the original's prompts do
    assert_eq!(s.focus_name(), None);
}

/// OK starts the mission: Return, the pad's confirm (nothing lit or OK lit), the pointer on OK;
/// Escape is the prompt's NO, which the game takes as OK all the same
#[test]
fn ok_starts_the_mission_by_return_pad_pointer_or_escape() {
    let start = vec![Effect::StartMission { prompt_again: true }];
    let mut s = shell();
    s.open_start_prompt();
    s.enter();
    assert_eq!(effects_of(&mut s), start);
    assert!(!s.quick_menu_open() && s.prompt.is_none());
    // The pad's confirm with nothing lit is OK, the one answer
    s.open_start_prompt();
    s.confirm();
    assert_eq!(effects_of(&mut s), start);
    // ... and with OK lit by the d-pad
    s.open_start_prompt();
    s.nav(Dir::Down);
    assert_eq!(s.focus_name().as_deref(), Some("YNND_OK"));
    s.confirm();
    assert_eq!(effects_of(&mut s), start);
    // The pointer pressed and let go on OK
    s.open_start_prompt();
    let ok = s.prompt.as_ref().unwrap().widgets.iter().find(|w| w.text_key.as_deref() == Some("YNND_OK")).unwrap().clone();
    let r = rect_of(&ok, &s.assets, &s.tables);
    s.pointer_moved([r[0] + r[2] / 2.0, r[1] + r[3] / 2.0]);
    s.press();
    s.release();
    assert_eq!(effects_of(&mut s), start);
    // Escape, or the pad's back button
    s.open_start_prompt();
    s.back();
    assert_eq!(effects_of(&mut s), start);
    assert!(!s.quick_menu_open());
}

/// The never-show box: ticked (the pad, the pointer), OK starts the mission and asks that the
/// prompt not show again; ticked twice it is clear again
#[test]
fn the_never_show_box_asks_that_the_prompt_not_show_again() {
    let mut s = shell();
    s.open_start_prompt();
    // The d-pad lights OK first, then the box above it
    s.nav(Dir::Down);
    s.nav(Dir::Up);
    assert_eq!(s.focus_name().as_deref(), Some("YNND_DISABLE"));
    s.confirm();
    assert_eq!(s.active(), "prompt", "ticking the box does not answer");
    let boxed = s.prompt.as_ref().unwrap().widgets.iter().find(|w| w.optional.is_some()).unwrap().clone();
    assert!(s.toggled(&boxed));
    s.confirm();
    assert!(!s.toggled(&boxed), "a second press clears it");
    s.confirm();
    s.enter();
    assert_eq!(effects_of(&mut s), vec![Effect::StartMission { prompt_again: false }]);
    // A new prompt starts with the box clear
    s.open_start_prompt();
    let boxed = s.prompt.as_ref().unwrap().widgets.iter().find(|w| w.optional.is_some()).unwrap().clone();
    assert!(!s.toggled(&boxed));
    // Escape with the box ticked: the game reads the box whatever the answer
    s.nav(Dir::Down);
    s.nav(Dir::Up);
    s.confirm();
    s.back();
    assert_eq!(effects_of(&mut s), vec![Effect::StartMission { prompt_again: false }]);
}

/// The way to turn it back on: MISSION has a check box for it, as the original's settings tool has
/// its Prompt for Game Start
#[test]
fn the_mission_page_turns_the_start_prompt_back_on() {
    let mut s = shell();
    let mut cvars = our_cvars();
    cvars.insert("start_prompt".to_string(), Cvar::Bool(false));
    s.set_cvars(cvars);
    let row = s.options_widgets.iter().find(|w| w.page.as_deref() == Some("mission") && w.cvar.as_deref() == Some("start_prompt")).cloned().expect("a row for it");
    assert_eq!(row.text_key.as_deref(), Some("@PROMPT FOR GAME START"));
    assert!(row.kind.is_button() && row.button_type == 1 && !s.toggled(&row));
}

/// The prompt's message list is a centred one in the original: each line sits in the middle of
/// the list's area; a list that is not starts its lines at its left
#[test]
fn the_prompts_message_is_centred_in_its_list_when_the_list_says_so() {
    let mut s = shell();
    s.open_start_prompt();
    let list = s.prompt.as_ref().unwrap().widgets.iter().find(|w| w.kind == Kind::List).unwrap().clone();
    assert!(list.list_centred);
    let x_of = |s: &Shell| s.draw().into_iter().find_map(|d| match d { Draw::Text { text, x, .. } if text == "AW_START_PROMPT" => Some(x), _ => None }).unwrap();
    let lw = s.assets.text_width("OCRB10", None, "AW_START_PROMPT");
    assert_eq!(x_of(&s), list.x as f32 + ((213.0 - lw) / 2.0).trunc());
    for w in s.prompt.as_mut().unwrap().widgets.iter_mut().filter(|w| w.kind == Kind::List) {
        w.list_centred = false;
    }
    assert_eq!(x_of(&s), list.x as f32);
}

/// Without the prompt in the menus (an older menus.toml) there is none: the mission starts at once
#[test]
fn without_the_prompt_in_the_menus_there_is_no_start_prompt() {
    let mut s = Shell::new(Menus::parse("[screens.main_menu]\nshell_mode = 2\n").unwrap(), DataPath::plain(&std::env::temp_dir().join("rr-shell-test-no-data")));
    assert!(!s.open_start_prompt());
    assert!(!s.quick_menu_open());
}

#[test]
fn options_from_the_quick_menu_return_to_the_mission_when_closed() {
    let mut s = shell();
    s.open_quick_menu();
    to_button(&mut s, 1);
    s.confirm();
    assert_eq!(s.active(), "options");
    let texts: Vec<String> = s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, .. } => Some(text), _ => None }).collect();
    assert!(!texts.iter().any(|t| t.starts_with("QMW_")), "the quick menu hides when OPTIONS opens");
    s.take_effects();
    s.back();
    assert_eq!(effects_of(&mut s), vec![Effect::Resume]);
    assert!(!s.quick_menu_open());
}

#[test]
fn status_display_asks_the_game_for_the_results() {
    let mut s = shell();
    s.open_quick_menu();
    to_button(&mut s, 2);
    s.confirm();
    assert_eq!(effects_of(&mut s), vec![Effect::Status]);
}

fn debrief(outcome: debrief::Outcome, in_game: bool) -> debrief::Debrief {
    debrief::Debrief {
        outcome,
        picture: Some("cl01_dbwin".into()),
        objectives: vec![debrief::Objective::new("Rescue all hostages", Some(true)), debrief::Objective::new("Neutralize all terrorists", None)],
        mission: "Steel Wind".into(),
        location: "cl01".into(),
        date: String::new(),
        elapsed: "0:01:56".into(),
        team: vec![
            debrief::Operative { name: "Chavez".into(), kills: 3, hit_percent: 41, hit_ratio: 1300.0 / 31.0, fired: 31, taken: 0, ..Default::default() },
            debrief::Operative { name: "Maldini".into(), health: debrief::Health::Dead, team: 1, kills: 1, hit_percent: 10, hit_ratio: 10.0, fired: 10, taken: 2, ..Default::default() },
        ],
        in_game,
        shown: false,
        seed: 1,
    }
}

fn texts_of(s: &Shell) -> String {
    s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, .. } => Some(text), _ => None }).collect::<Vec<_>>().join(" | ")
}

#[test]
fn a_won_mission_shows_its_picture_then_the_results() {
    let mut s = shell();
    assert!(s.open_debrief(debrief(debrief::Outcome::Success, false)));
    assert_eq!(s.active(), "results");
    assert!(!s.results_shown());
    assert!(s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "cl01_dbwin")));
    assert!(!texts_of(&s).contains("EGSW_SUCCESS"), "the picture alone first");
    // A key, a button or a click brings the results, or fifteen seconds
    s.tick(10.0);
    assert!(!s.results_shown(), "the picture stays");
    s.confirm();
    assert!(s.results_shown());
    let all = texts_of(&s);
    for want in ["EGSW_SUCCESS", "EGSW_TITLE", "EGSW_LABEL_1", "Steel Wind", "0:01:56", "Chavez", "EGSW_TEAM_STATS", "OPS_HEALTH_READY", "Rescue all hostages : EGSW_OBJ_SUCCESS", "Neutralize all terrorists : EGSW_OBJ_UNKNOWN"] {
        // An objective's line wraps in its narrow place
        assert!(all.contains(want) || all.replace(" | ", " ").contains(want), "{want} in {all}");
    }
    // The team's totals: 4 kills, the mean of the men's own hit percentages (41.9 and 10) truncated, 41 rounds, 2 taken
    assert!(all.contains("EGSW_TEAM_STATS | 4 | 25 | 41 | 2"), "{all}");
    // A row an operative in its team's colours, the first picked, the outcome's box green
    let bitmaps: Vec<(String, u32)> = s.draw().into_iter().filter_map(|d| match d { Draw::Bitmap { name, frame, .. } => Some((name, frame)), _ => None }).collect();
    for want in [("ss_name_b", 1), ("ss_name_r", 0), ("ss_health_g", 1), ("ss_health_r", 0), ("ss_name_team", 0), ("ss_selected_b", 0), ("pmw_resultstbb", 0)] {
        assert!(bitmaps.iter().any(|(n, f)| (n.as_str(), *f) == want), "{want:?} in {bitmaps:?}");
    }
    // A lost one comes up at once; a key brings a won one sooner
    let mut s = shell();
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    assert!(s.results_shown() && texts_of(&s).contains("EGSW_FAILURE"));
    let mut s = shell();
    s.open_debrief(debrief(debrief::Outcome::Success, false));
    s.confirm();
    assert!(s.results_shown());
}

#[test]
fn a_scene_started_over_closes_the_results_and_the_menu_under_it() {
    for outcome in [debrief::Outcome::Success, debrief::Outcome::Failure, debrief::Outcome::Aborted] {
        let mut s = shell();
        assert!(s.open_debrief(debrief(outcome, false)));
        assert!(s.quick_menu_open());
        s.close_for_new_scene();
        assert!(!s.quick_menu_open(), "{outcome:?}: the game stays paused behind the results");
        assert!(s.debrief.is_none());
    }
}

#[test]
fn the_results_buttons_retry_continue_and_select() {
    let mut s = shell();
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    s.take_effects();
    // The three blank page buttons are hidden
    assert_eq!(s.placed.iter().filter(|w| w.kind.is_button()).map(|w| w.id).collect::<Vec<_>>(), [0, 1, 5, 6, 7]);
    // RETRY opens its two choices, and RETRY ACTION starts the mission again
    s.results_action(0);
    assert_eq!(s.active(), "select");
    let texts = texts_of(&s);
    assert!(texts.contains("EGSW_RETRY_ACTION") && texts.contains("EGSW_RETRY_PLAN") && texts.contains("SDW_CANCEL") && !texts.contains("EGSW_EXIT"), "{texts}");
    s.back();
    assert_eq!(s.active(), "results", "Escape is CANCEL");
    s.results_action(0);
    s.choice_action(0);
    assert_eq!(effects_of(&mut s), vec![Effect::Retry]);
    // RETRY PLAN leaves for the planning
    s.results_action(0);
    s.choice_action(1);
    assert_eq!(effects_of(&mut s), vec![Effect::RetryPlan]);
    // The selection menu's MAIN MENU asks, and YES leaves for the shell
    s.open_debrief(debrief(debrief::Outcome::Aborted, false));
    assert!(texts_of(&s).contains("EGSW_ABORTED"));
    assert!(s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, frame: 1, .. } if name == "pmw_resultstbb")), "an abort's box is the yellow one");
    s.results_action(7);
    s.choice_action(2);
    assert_eq!(s.active(), "prompt");
    s.enter();
    assert_eq!(effects_of(&mut s), vec![Effect::MainMenu]);
    // CONTINUE goes on
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    s.results_action(1);
    assert_eq!(effects_of(&mut s), vec![Effect::Continue]);
    // VIEW REPLAY after a won mission: the window that says it cannot, with one OK
    s.open_debrief(debrief(debrief::Outcome::Success, false));
    s.confirm();
    s.results_action(5);
    assert_eq!(s.active(), "prompt");
    let texts = texts_of(&s);
    assert!(texts.contains("YNND_OK") && !texts.contains("YNND_NO") && texts.contains("EGSW_STATUS_PROMPT"), "{texts}");
    s.enter();
    assert_eq!(s.active(), "results");
}

#[test]
fn status_display_is_the_results_over_the_game_and_escape_goes_back() {
    let mut s = shell();
    s.open_quick_menu();
    s.open_debrief(debrief(debrief::Outcome::Success, true));
    assert!(s.results_shown(), "no picture in a game");
    let texts = texts_of(&s);
    assert!(texts.contains("EGSW_GAME_IN_PROGRESS") && !texts.contains("EGSW_SUCCESS"), "{texts}");
    assert!(!s.draw().iter().any(|d| matches!(d, Draw::Fill { .. })), "the game shows under it");
    s.take_effects();
    s.back();
    assert_eq!(effects_of(&mut s), vec![Effect::Resume]);
    assert!(!s.quick_menu_open());
}

#[test]
fn the_quick_menu_is_centred_over_a_haze_that_covers_the_display() {
    let mut s = shell();
    // A 1920x1080 display at twice the grid: 160 grid units of bar each side
    s.view = [-160.0, -30.0, 960.0, 540.0];
    s.open_quick_menu();
    let d = s.draw();
    let haze: Vec<(f32, f32)> = d.iter().filter_map(|x| match x { Draw::Bitmap { name, x, y, .. } if name == "haze" => Some((*x, *y)), _ => None }).collect();
    assert!(haze.iter().any(|(x, y)| *x <= -160.0 && *y <= -30.0), "the haze starts at the display's corner: {haze:?}");
    // Without the art its size is the widgets' bounds, 226 x 171: centred on the grid
    let (ox, oy) = ((640 - 226) / 2, (480 - 171) / 2);
    assert!(d.iter().any(|x| matches!(x, Draw::Bitmap { name, x, y, .. } if name == "quick_menu_bg" && *x == ox as f32 && *y == oy as f32)), "{d:?}");
    // MAIN MENU's button is the pointer's at its place
    s.pointer_moved([(ox + 13 + 5) as f32, (oy + 35 + 5) as f32]);
    assert_eq!(s.focus_name().as_deref(), Some("QMW_MAIN"));
    s.pointer_moved([(ox + 13 + 5) as f32, (oy + 35 + 23 * 4 + 5) as f32]);
    s.press();
    s.release();
    assert!(s.take_effects().contains(&Effect::Resume));
}

#[test]
fn the_results_read_the_briefing_and_the_operatives_own_files() {
    let dir = std::env::temp_dir().join(format!("rr-shell-test-debrief-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["text/briefing", "actor", "text/profile/english"] {
        std::fs::create_dir_all(dir.join("data").join(d)).unwrap();
    }
    std::fs::write(dir.join("data/text/briefing/cl02_tht.brf"), "//----\n// Briefing Data\n//----\n\nMSN_TERRORIST_HUNT\nMSN_LOCATION_CL02\nMSN_DATE_CL02\nMSN_TIME_CL02\n\n3 // bitmaps\n").unwrap();
    std::fs::write(dir.join("data/text/briefing/cl02.brf"), "MSN_NAME_CL02\nMSN_LOCATION_CL02\nMSN_DATE_CL02\nMSN_TIME_CL02\n").unwrap();
    std::fs::write(dir.join("data/actor/arnavisca.act"), "\"Santiago Arnavisca\"\t// name\n\"arnavisf.bmp\"\t// team window graphic\n\"arnavism.bmp\"\n\"arnavisl.bmp\"\n100\t// health\n100\t// fatigue\n72\n81\n94\n83\t// stamina\n49\n\"arnavisc.bmp\"\n\"spanish.bmp\"\t// Nationality flag bitmap\n").unwrap();
    std::fs::write(dir.join("data/text/profile/english/arnavisca.prf"), "\"Santiago Arnavisca\"\n\"Spanish\"\n\"Assault\"\n").unwrap();
    let mut s = shell();
    s.assets = Assets::new(DataPath::plain(&dir));
    // The name without its first word, as the original's results show it: a hunt's "Generic
    // Terrorist Hunt" is "Terrorist Hunt", "M02 Fertile Fields" is "Fertile Fields"
    s.tables.strings.insert("MSN_TERRORIST_HUNT".into(), "Generic Terrorist Hunt".into());
    s.tables.strings.insert("MSN_NAME_CL02".into(), "M02 Fertile Fields".into());
    assert_eq!(s.briefing("cl02_tht", false), Some(("Terrorist Hunt".into(), "MSN_LOCATION_CL02".into(), "MSN_DATE_CL02 MSN_TIME_CL02".into())));
    assert_eq!(s.briefing("cl02", false).map(|b| b.0), Some("Fertile Fields".into()));
    assert_eq!(s.briefing("cl09", false), None);
    let mut d = debrief(debrief::Outcome::Aborted, false);
    d.team[0].name = "Santiago Arnavisca".into();
    s.open_debrief(d);
    let o = &s.debrief.as_ref().unwrap().team[0];
    assert_eq!((o.face.as_deref(), o.flag.as_deref(), o.specialty.as_str(), o.stamina), (Some("arnavisf_el"), Some("spanish_el"), "Assault", Some(83)));
    assert!(texts_of(&s).contains("Assault"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_label_draws_its_own_art_and_style_8_puts_its_text_at_the_left() {
    let s = shell();
    let toml = "[screens.t]\n[[screens.t.widgets]]\nkind = \"label\"\nid = -1\nx = 10\ny = 20\nw = 100\nh = 14\ntext = \"AB\"\nbitmap = \"box\"\nframes = 3\nstyle_d8 = 12\n\n[[screens.t.widgets]]\nkind = \"label\"\nid = -1\nx = 10\ny = 40\nw = 100\nh = 14\ntext = \"AB\"\nstyle_d8 = 4\n";
    let menus = Menus::parse(toml).unwrap();
    let ws = &menus.screen("t").unwrap().widgets;
    let mut boxed = ws[0].clone();
    boxed.frame = 2;
    let mut out = Vec::new();
    s.draw_label(&mut out, &boxed);
    s.draw_label(&mut out, &ws[1]);
    // The art first, at the label's corner, in the frame its window picked; no art without a bitmap
    assert!(matches!(&out[0], Draw::Bitmap { name, frame: 2, frames: 3, x, y, .. } if name == "box" && *x == 10.0 && *y == 20.0), "{out:?}");
    assert_eq!(out.iter().filter(|d| matches!(d, Draw::Bitmap { .. })).count(), 1);
    // Style 8: the text at the box's left; otherwise in its middle (8 units a letter without fonts)
    let xs: Vec<f32> = out.iter().filter_map(|d| match d { Draw::Text { x, .. } => Some(*x), _ => None }).collect();
    assert_eq!(xs, [10.0, 52.0]);
}

#[test]
fn the_results_take_the_table_and_card_places_from_the_menus() {
    let mut s = shell();
    let mut d = debrief(debrief::Outcome::Aborted, false);
    d.team[0].flag = Some("flag_el".into());
    s.open_debrief(d.clone());
    let at = |s: &Shell, name: &str| s.draw().into_iter().find_map(|x| match x { Draw::Bitmap { name: n, x, y, .. } if n == name => Some((x, y)), _ => None });
    // Without places in the menus, the original's own
    assert_eq!(at(&s, "ss_sortping"), Some((25.0, 42.0)));
    assert_eq!(at(&s, "flag_el"), Some((323.0, 79.0)));
    let screen = s.menus.screens.get_mut("results").unwrap();
    screen.places.insert("team_table".into(), [30, 50]);
    screen.places.insert("operative_card".into(), [300, 70]);
    s.open_debrief(d);
    assert_eq!(at(&s, "ss_sortping"), Some((30.0, 50.0)));
    assert_eq!(at(&s, "flag_el"), Some((300.0, 70.0)));
}

#[test]
fn the_results_pick_team_art_health_lights_and_status_words_as_the_original() {
    use debrief::Health;
    let mut s = shell();
    let op = |name: &str, team: u32, health: Health| debrief::Operative { name: name.into(), team, health, ..Default::default() };
    let mut d = debrief(debrief::Outcome::Success, true);
    d.team = vec![op("A", 0, Health::Whole), op("B", 1, Health::Wounded), op("C", 2, Health::Incapacitated), op("D", 3, Health::Dead), op("E", 4, Health::Whole)];
    s.open_debrief(d);
    let bitmaps: Vec<(String, u32)> = s.draw().into_iter().filter_map(|d| match d { Draw::Bitmap { name, frame, .. } => Some((name, frame)), _ => None }).collect();
    // Blue, red, green, gold, and grey past the fourth team; the light by the operative's state
    for want in [("ss_name_b", 1), ("ss_name_r", 0), ("ss_name_g", 0), ("ss_name_d", 0), ("ss_name_w", 0), ("ss_health_g", 1), ("ss_health_y", 0), ("ss_health_o", 0), ("ss_health_r", 0)] {
        assert!(bitmaps.iter().any(|(n, f)| (n.as_str(), *f) == want), "{want:?} in {bitmaps:?}");
    }
    // In a game a whole operative is ready
    assert!(texts_of(&s).contains("OPS_HEALTH_READY"));
    let mut d = debrief(debrief::Outcome::Success, true);
    d.team = vec![op("B", 1, Health::Wounded)];
    s.open_debrief(d);
    assert!(texts_of(&s).contains("OPS_HEALTH_WOUNDED"));
    let mut d = debrief(debrief::Outcome::Success, true);
    d.team = vec![op("D", 0, Health::Dead)];
    s.open_debrief(d);
    assert!(texts_of(&s).contains("OPS_HEALTH_DEAD"));
}

#[test]
fn an_operative_comes_out_fatigued_on_a_roll_above_half_their_stamina() {
    assert!(!debrief::fatigued_by(83, 41));
    assert!(debrief::fatigued_by(83, 42));
    assert!(!debrief::fatigued_by(100, 50));
    assert!(debrief::fatigued_by(100, 51));
    assert!(debrief::fatigued_by(0, 1));
}

#[test]
fn the_fatigue_roll_is_1_to_100_and_the_same_for_the_same_seed() {
    for seed in 0..200u64 {
        let r = debrief::fatigue_roll(seed, "Santiago Arnavisca");
        assert!((1..=100).contains(&r), "{r}");
        assert_eq!(r, debrief::fatigue_roll(seed, "Santiago Arnavisca"));
    }
    let rolls: std::collections::BTreeSet<u32> = (0..200u64).map(|seed| debrief::fatigue_roll(seed, "Domingo Chavez")).collect();
    assert!(rolls.len() > 50, "the roll varies with the seed");
}

#[test]
fn an_operative_without_an_actor_file_is_never_fatigued() {
    let mut s = shell();
    for seed in 0..50 {
        let mut d = debrief(debrief::Outcome::Success, false);
        d.seed = seed;
        s.open_debrief(d);
        let o = &s.debrief.as_ref().unwrap().team[0];
        assert!(o.stamina.is_none() && !o.fatigued, "seed {seed}");
    }
}

/// The settings our tabs list, as the game gives them: dropdowns for the language, the reticles,
/// the music, the HUD, the fall speed, the handling and the hunt's safe distance
fn our_cvars() -> HashMap<String, Cvar> {
    let mut cvars = HashMap::new();
    for (_, _, rows) in pages::PAGES {
        for (cvar, _) in rows {
            cvars.insert(cvar.to_string(), Cvar::Bool(false));
        }
    }
    for (_, _, cvar, _) in PAGE_EXTRAS {
        cvars.insert(cvar.to_string(), Cvar::Bool(false));
    }
    cvars.insert("menu_music_volume".to_string(), Cvar::Float { value: 1.0, min: 0.0, max: 1.0, default: 1.0 });
    let choices: Vec<String> = ["english", "french", "german", "italian", "spanish", "japanese"].iter().map(|c| c.to_string()).collect();
    for name in ["language", "reticle_set", "music_mission", "hud_style", "sensor_panel", "death_fall_speed", "handling", "hunt_safe_distance", "rainbow_ai", "room_echo_level"] {
        cvars.insert(name.to_string(), Cvar::Int { value: 0, choices: choices.clone() });
    }
    cvars
}

#[test]
fn the_fire_teams_setting_is_on_the_terrorists_page_in_plain_words() {
    let rows = pages::PAGES[4].2;
    let at = rows.iter().position(|(c, _)| *c == "hunt_teams").expect("a hunt_teams row");
    assert_eq!(rows[at].1, "TERRORISTS START IN FIRE TEAMS");
    assert_eq!(rows[at - 1].0, "hunt_uncapped");
    assert!(crate::shell::tooltip::OURS.iter().any(|(c, _)| *c == "hunt_teams"));
}

/// Two halves: what is built for each page ends inside the panel's frames, and each dropdown opens
/// three rows
#[test]
fn every_row_of_our_tabs_ends_inside_the_panel_and_a_dropdown_opens_three_rows() {
    let mut s = shell();
    s.set_cvars(our_cvars());
    let frames: Vec<&Widget> = s.options_widgets.iter().filter(|w| w.kind == Kind::Frame).collect();
    let top = frames.iter().map(|f| f.y).min().unwrap();
    let bottom = frames.iter().map(|f| f.y + f.h).max().unwrap();
    for (page, _, _) in pages::PAGES {
        for w in s.options_widgets.iter().filter(|w| w.page.as_deref() == Some(page)) {
            let r = rect_of(w, &s.assets, &s.tables);
            assert!(w.y >= top && r[1] + r[3] <= bottom as f32, "{page}: {:?} ends at {}, past the panel's {bottom}", w.text_key, r[1] + r[3]);
        }
        for d in (0..s.options_widgets.len()).filter(|&d| s.options_widgets[d].page.as_deref() == Some(page) && s.options_widgets[d].kind == Kind::Dropdown) {
            let shown = s.dropdown_rows(d);
            assert!(shown >= 3.min(s.options_widgets[d].item_keys.len()), "{page}: {:?} opens {shown} rows", s.options_widgets[d].cvar);
        }
    }
}

#[test]
fn our_tabs_never_overlap_each_other_or_the_originals_buttons() {
    let mut s = shell();
    s.set_cvars(our_cvars());
    // Every button of the tab column, the original's and ours, top to bottom
    let column: Vec<[f32; 4]> = {
        let first = s.options_widgets.iter().find(|w| w.text_key.as_deref() == Some("OMW_GAME")).unwrap();
        let c = rect_of(first, &s.assets, &s.tables);
        let mut rs: Vec<[f32; 4]> = s.options_widgets.iter().filter(|w| w.kind.is_button() && w.page.as_deref() == Some("all"))
            .map(|w| rect_of(w, &s.assets, &s.tables)).filter(|r| r[0] < c[0] + c[2] && c[0] < r[0] + r[2]).collect();
        rs.sort_by(|a, b| a[1].total_cmp(&b[1]));
        rs
    };
    assert_eq!(column.len(), 10 + 3, "the original's nine tabs and its exit, and ours");
    for p in column.windows(2) {
        assert!(p[0][1] + p[0][3] <= p[1][1], "a tab at {} runs into the button at {}", p[0][1], p[1][1]);
    }
    // Three buttons fit; the seven pages scroll through them
    let (after, pitch, h, limit) = (320, 32, 24, 429 - TAB_CLEARANCE);
    assert!(our_tab_step(after, pitch, h, limit, 3).is_ok());
    assert_eq!(our_tab_step(after, pitch, h, limit, 4), Err(20));
    assert_eq!(our_tab_step(after, pitch, h, limit, 2), Ok(32), "two keep the column's own step");
}

#[test]
fn the_fall_speed_row_shows_its_speeds_and_a_pick_sets_one_by_its_name() {
    let mut s = shell();
    let mut cvars = our_cvars();
    let names: Vec<String> = ["1", "1.5", "2", "3"].iter().map(|n| n.to_string()).collect();
    let shown: Vec<String> = ["1x", "1.5x", "2x", "3x"].iter().map(|n| n.to_string()).collect();
    cvars.insert("death_fall_speed".to_string(), Cvar::Name { value: 0, choices: shown, names });
    s.set_cvars(cvars);
    let on_gameplay = |w: &&Widget| w.page.as_deref() == Some("terrorists");
    assert!(s.options_widgets.iter().filter(on_gameplay).any(|w| w.text_key.as_deref() == Some("@FASTER TERRORIST FALLS")));
    let d = s.options_widgets.iter().position(|w| w.kind == Kind::Dropdown && w.cvar.as_deref() == Some("death_fall_speed")).expect("a dropdown for the fall speed");
    assert_eq!(s.options_widgets[d].item_keys, ["@1X", "@1.5X", "@2X", "@3X"]);
    assert_eq!(s.pick_of(&s.options_widgets[d].clone()), 0);
    // The second is 1.5 times as fast: set by its name, which the setting reads as a speed, not
    // by its place in the list (1, which is a speed too)
    s.open_options();
    s.pick_dropdown(d, 1);
    assert!(s.take_effects().contains(&Effect::Cvar("death_fall_speed 1.5".into())));
    assert_eq!(s.pick_of(&s.options_widgets[d].clone()), 1);
}

#[test]
fn the_handling_row_shows_original_and_modern_and_a_pick_sets_one_by_its_name() {
    let mut s = shell();
    let mut cvars = our_cvars();
    let names: Vec<String> = ["original", "modern"].iter().map(|n| n.to_string()).collect();
    cvars.insert("handling".to_string(), Cvar::Name { value: 0, choices: names.clone(), names });
    s.set_cvars(cvars);
    let on_gameplay = |w: &&Widget| w.page.as_deref() == Some("aim");
    assert!(s.options_widgets.iter().filter(on_gameplay).any(|w| w.text_key.as_deref() == Some("@GUN HANDLING")));
    let d = s.options_widgets.iter().position(|w| w.kind == Kind::Dropdown && w.cvar.as_deref() == Some("handling")).expect("a dropdown for the handling");
    assert_eq!(s.options_widgets[d].item_keys, ["@ORIGINAL", "@MODERN"]);
    assert_eq!(s.pick_of(&s.options_widgets[d].clone()), 0);
    s.open_options();
    s.pick_dropdown(d, 1);
    assert!(s.take_effects().contains(&Effect::Cvar("handling modern".into())));
    assert_eq!(s.pick_of(&s.options_widgets[d].clone()), 1);
}

#[test]
fn the_options_tab_lists_team_ai() {
    let mut s = shell();
    let mut cvars = our_cvars();
    let names: Vec<String> = ["original", "elite"].iter().map(|n| n.to_string()).collect();
    cvars.insert("rainbow_ai".to_string(), Cvar::Name { value: 0, choices: names.clone(), names });
    s.set_cvars(cvars);
    let on_gameplay = |w: &&Widget| w.page.as_deref() == Some("team");
    assert!(s.options_widgets.iter().filter(on_gameplay).any(|w| w.text_key.as_deref() == Some("@TEAM AI")));
    let d = s.options_widgets.iter().position(|w| w.kind == Kind::Dropdown && w.cvar.as_deref() == Some("rainbow_ai")).expect("a dropdown for the team AI");
    assert_eq!(s.options_widgets[d].item_keys, ["@ORIGINAL", "@ELITE"]);
    assert_eq!(s.pick_of(&s.options_widgets[d].clone()), 0);
    s.open_options();
    s.pick_dropdown(d, 1);
    assert!(s.take_effects().contains(&Effect::Cvar("rainbow_ai elite".into())));
    assert_eq!(s.pick_of(&s.options_widgets[d].clone()), 1);
}

fn tick_for(s: &mut Shell, secs: f32) {
    for _ in 0..(secs * 60.0).round() as usize {
        s.tick(1.0 / 60.0);
    }
}

/// The main menu with a tip on each button (the fixture's have none)
fn shell_with_tips() -> Shell {
    let mut s = shell();
    for (k, w) in s.menus.screens.get_mut("main_menu").unwrap().widgets.iter_mut().enumerate() {
        w.tooltip_key = Some(format!("TIP_{k}"));
    }
    s
}

#[test]
fn a_tip_shows_under_the_pointer_after_half_a_second_and_goes_at_five() {
    let mut s = shell_with_tips();
    s.cursor = true;
    // TRAINING: at 430, 320, as wide as its text (8 a character without the game's fonts)
    s.pointer_moved([435.0, 325.0]);
    tick_for(&mut s, 0.4);
    assert_eq!(s.tooltip(), None, "not before the delay");
    tick_for(&mut s, 0.2);
    let (text, at) = s.tooltip().expect("shown after the delay");
    assert_eq!(text, "TIP_3");
    // Without the arrow's art (no game data), one pixel past the pointer
    assert_eq!(at, [436.0, 326.0]);
    // Drawn over the screen and under the pointer's arrow: the border's box (the line and 2
    // round it), the box a pixel in, the line 2 in
    let d = s.draw();
    let line = d.iter().position(|x| matches!(x, Draw::Text { text, .. } if text == "TIP_3")).expect("its line is drawn");
    assert!(matches!(&d[line - 2], Draw::Fill { rect, .. } if *rect == [436.0, 326.0, 44.0, 16.0]), "{:?}", d[line - 2]);
    assert!(matches!(&d[line - 1], Draw::Fill { rect, .. } if *rect == [437.0, 327.0, 42.0, 14.0]), "{:?}", d[line - 1]);
    assert!(matches!(&d[line], Draw::Text { x, y, .. } if (*x, *y) == (438.0, 328.0)));
    assert!(matches!(d.last(), Some(Draw::Bitmap { name, .. }) if name == CURSOR.0), "the arrow over the tip");
    // Moving on the same button neither restarts it nor moves it
    s.pointer_moved([450.0, 326.0]);
    tick_for(&mut s, 0.1);
    assert_eq!(s.tooltip().map(|t| t.1), Some([436.0, 326.0]));
    // It goes five seconds after the button was come onto, and stays gone while the pointer stays
    tick_for(&mut s, 4.4);
    assert_eq!(s.tooltip(), None, "gone at five seconds");
    tick_for(&mut s, 3.0);
    assert_eq!(s.tooltip(), None, "and not back by itself");
    // Off the button and back on: again after the delay
    s.pointer_moved([10.0, 10.0]);
    tick_for(&mut s, 0.1);
    s.pointer_moved([435.0, 325.0]);
    tick_for(&mut s, 0.3);
    assert_eq!(s.tooltip(), None);
    tick_for(&mut s, 0.3);
    assert_eq!(s.tooltip().map(|t| t.0).as_deref(), Some("TIP_3"));
    // Onto the next button: its own tip, after its own delay
    s.pointer_moved([435.0, 355.0]);
    tick_for(&mut s, 0.1);
    assert_eq!(s.tooltip(), None);
    tick_for(&mut s, 0.5);
    assert_eq!(s.tooltip().map(|t| t.0).as_deref(), Some("TIP_4"));
}

#[test]
fn show_tooltips_off_shows_none() {
    let mut s = shell_with_tips();
    s.set_cvars(HashMap::from([("show_tooltips".to_string(), Cvar::Bool(false))]));
    s.pointer_moved([435.0, 325.0]);
    tick_for(&mut s, 1.0);
    assert_eq!(s.tooltip(), None);
    // The original's SHOW TOOLTIPS box on its graphics page sets it
    assert!(WIRED.contains(&("graphics", 28, "show_tooltips")));
    // On again: the tip's time starts then
    s.set_cvars(HashMap::from([("show_tooltips".to_string(), Cvar::Bool(true))]));
    tick_for(&mut s, 0.3);
    assert_eq!(s.tooltip(), None);
    tick_for(&mut s, 0.3);
    assert!(s.tooltip().is_some());
}

#[test]
fn the_pad_shows_the_focused_controls_tip_below_it_after_the_same_delay() {
    let mut s = shell_with_tips();
    // Nothing moved yet: no tip on the focus the screen starts with
    tick_for(&mut s, 1.0);
    assert_eq!(s.tooltip(), None);
    s.nav(Dir::Down);
    assert_eq!(s.focus_name().as_deref(), Some("MMW_CUSTOM_MISSION"));
    tick_for(&mut s, 0.4);
    assert_eq!(s.tooltip(), None);
    tick_for(&mut s, 0.2);
    let (text, at) = s.tooltip().expect("shown");
    assert_eq!(text, "TIP_1");
    // A pixel past the button's lower right corner: CUSTOM MISSION's key is 18 characters, at 430, 260
    assert_eq!(at, [430.0 + 18.0 * 8.0 + 1.0, 260.0 + 12.0 + 1.0]);
    // A move starts the next button's time
    s.nav(Dir::Down);
    tick_for(&mut s, 0.2);
    assert_eq!(s.tooltip(), None);
    tick_for(&mut s, 0.4);
    assert_eq!(s.tooltip().map(|t| t.0).as_deref(), Some("TIP_2"));
    tick_for(&mut s, 5.0);
    assert_eq!(s.tooltip(), None, "gone after its life");
}

#[test]
fn every_row_of_our_tabs_has_its_tip_on_each_part() {
    for (page, _, rows) in pages::PAGES {
        for (cvar, line) in rows {
            assert!(tooltip::ours(cvar).is_some(), "{page}: {line} ({cvar}) has no tip in tooltip::OURS");
        }
    }
    for (page, _, cvar, line) in PAGE_EXTRAS {
        assert!(tooltip::ours(cvar).is_some(), "{page}: {line} ({cvar}) has no tip in tooltip::OURS");
    }
    let mut s = shell();
    let mut cvars = our_cvars();
    cvars.insert("fov".to_string(), Cvar::Float { value: 90.0, min: 50.0, max: 130.0, default: 90.0 });
    s.set_cvars(cvars);
    let ours: Vec<&Widget> = s.options_widgets.iter().filter(|w| w.id >= EXTRA_ID && w.page.as_deref() != Some("all") && w.rule.as_deref() != Some("back") && w.text_key.as_deref() != Some("@SET THIS PAGE BACK")).collect();
    assert!(!ours.is_empty());
    for w in &ours {
        let cvar = w.cvar.clone().or_else(|| ours.iter().find(|c| c.cvar.is_some() && c.y.abs_diff(w.y) <= 1 && c.page == w.page).and_then(|c| c.cvar.clone())).expect("a part of a row");
        assert_eq!(w.tooltip_key.as_deref(), Some(format!("@{}", tooltip::ours(&cvar).unwrap()).as_str()), "{cvar}: {:?}", w.text_key);
    }
    // Both of a slider's arrows set it
    assert_eq!(ours.iter().filter(|w| w.cvar.as_deref() == Some("fov")).count(), 2);
}

#[test]
fn our_rows_tip_shows_for_the_pad_and_never_over_its_row_or_its_open_list() {
    let mut s = shell();
    s.set_cvars(our_cvars());
    s.open_options();
    s.show_page("aim");
    // RETICLES's dropdown, reached with the d-pad and back from the row below it
    let d = s.options_widgets.iter().position(|w| w.kind == Kind::Dropdown && w.cvar.as_deref() == Some("reticle_set")).unwrap();
    s.focus = Some(d);
    s.nav(Dir::Down);
    assert_eq!(s.focus_name().as_deref(), Some("handling"));
    s.nav(Dir::Up);
    assert_eq!(s.focus_name().as_deref(), Some("reticle_set"));
    tick_for(&mut s, 0.6);
    let (text, at) = s.tooltip().expect("its tip");
    assert_eq!(text, tooltip::ours("reticle_set").unwrap());
    let r = rect_of(&s.options_widgets[d], &s.assets, &s.tables);
    let size = s.tip_size(&text);
    assert!(at[1] >= r[1] + r[3] || at[1] + size[1] <= r[1], "{at:?} covers the row at {r:?}");
    // Its list opens: no tip over it; closed again, the time starts again
    s.confirm();
    assert!(s.options.as_ref().unwrap().open.is_some());
    tick_for(&mut s, 1.0);
    assert_eq!(s.tooltip(), None);
    assert!(!s.draw().iter().any(|x| matches!(x, Draw::Text { text: t, .. } if *t == text)));
    s.back();
    assert!(s.options.as_ref().unwrap().open.is_none());
    tick_for(&mut s, 0.3);
    assert_eq!(s.tooltip(), None);
    tick_for(&mut s, 0.3);
    assert!(s.tooltip().is_some());
}

/// Ours: a pad tip on any control of our tabs, however long, covers no row's text or control and
/// stays on the screen
#[test]
fn a_pad_tip_on_our_tabs_hides_no_row() {
    let mut s = shell();
    let mut cvars = our_cvars();
    for name in ["fov", "aim_time", "aim_assist", "hud_scale", "music_volume"] {
        cvars.insert(name.to_string(), Cvar::Float { value: 1.0, min: 0.0, max: 2.0, default: 1.0 });
    }
    s.set_cvars(cvars);
    s.open_options();
    let longest = tooltip::OURS.iter().map(|(_, t)| *t).max_by_key(|t| t.len()).unwrap();
    // The HUD page writes its tips in its notes
    for (page, _, _) in pages::PAGES.into_iter().skip(1) {
        s.show_page(page);
        let taken = s.taken();
        for (i, r) in s.focusable().into_iter().filter(|(i, _)| s.options_widgets[*i].page.as_deref() == Some(page)) {
            for text in [longest, "Short."] {
                let size = s.tip_size(text);
                let at = tooltip::at_focus(r, size, GRID, &taken);
                let tip = [at[0], at[1], size[0], size[1]];
                assert!(at[0] >= 0.0 && at[1] >= 0.0 && at[0] + size[0] < GRID[0] && at[1] + size[1] < GRID[1], "{page}: {:?} tip {tip:?} off the screen", s.options_widgets[i].cvar);
                for t in &taken {
                    let over = tip[0] < t[0] + t[2] && t[0] < tip[0] + tip[2] && tip[1] < t[1] + t[3] && t[1] < tip[1] + tip[3];
                    assert!(!over, "{page}: {:?}'s tip {tip:?} covers {t:?}", s.options_widgets[i].cvar);
                }
            }
        }
    }
}

#[test]
fn bullet_holes_shows_its_count_beside_its_slider() {
    let mut extra = String::from("[[screens.options.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 469\ny = 287\nw = 124\nh = 14\nbitmap = \"op_sndfx_vlm\"\nframes = 21\npage = \"advanced\"\n\n");
    for (id, x, bitmap) in [(73, 457, "opt_larrow"), (74, 593, "opt_rarrow")] {
        extra += &format!("[[screens.options.widgets]]\nkind = \"button\"\nid = {id}\nx = {x}\ny = 286\nw = 12\nh = 16\nbitmap = \"{bitmap}\"\npage = \"advanced\"\n\n");
    }
    let mut s = shell_with(&extra);
    let mut cvars = our_cvars();
    cvars.insert("bullet_holes".to_string(), Cvar::Float { value: 400.0, min: 0.0, max: 400.0, default: 240.0 });
    s.set_cvars(cvars);
    s.open_options();
    s.show_page("advanced");
    let found: Vec<(f32, f32)> = s.draw().iter().filter_map(|d| match d { Draw::Text { text, x, y, font, gap, .. } if text == "400" => Some((*x + s.assets.text_width(font, *gap, text), *y)), _ => None }).collect();
    let [(right, y)] = found[..] else { panic!("one count: {found:?}") };
    assert!(right <= 457.0 && right > 420.0, "just left of the slider: {right}");
    assert!((286.0..302.0).contains(&y), "on its row: {y}");
}

#[test]
fn the_sound_page_rows_each_set_their_own_setting() {
    // The page's checkboxes are ids 17 to 24 and its sliders' left arrows 57 to 69, in the same rows
    let on = [(17, "master_sound"), (18, "ambient_sound"), (19, "gunshot_sound"), (20, "footstep_sound"), (21, "radio_sound"), (22, "shell_sound"), (23, "music"), (24, "menu_music"), (25, "max_sounds")];
    let level = [(57, "master_sound_volume"), (59, "ambient_sound_volume"), (61, "gunshot_sound_volume"), (63, "footstep_sound_volume"), (65, "radio_sound_volume"), (67, "shell_sound_volume"), (69, "music_volume")];
    for (id, cvar) in on.into_iter().chain(level) {
        assert!(WIRED.contains(&("sound", id, cvar)), "{id} {cvar}");
    }
    // USE MAXIMAL SOUNDS has no slider, so no left arrow is wired to it
    assert!(!WIRED.iter().any(|(p, id, _)| *p == "sound" && *id == 26));
    // Every sound slider is the original's scale, a level of 20 steps of 5
    for (_, cvar) in level {
        assert_eq!(wired_scale(cvar), Some(Scale::Volume), "{cvar}");
    }
}

#[test]
fn a_sound_sliders_arrow_plays_its_test_sound_after_the_new_volume() {
    let mut extra = String::new();
    for (left, y) in [(57, 70), (61, 110)] {
        extra += &format!("[[screens.options.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 469\ny = {}\nw = 124\nh = 14\nbitmap = \"op_sndfx_vlm\"\nframes = 21\npage = \"sound\"\n\n", y + 1);
        for (id, x, bitmap) in [(left, 457, "opt_larrow"), (left + 1, 593, "opt_rarrow")] {
            extra += &format!("[[screens.options.widgets]]\nkind = \"button\"\nid = {id}\nx = {x}\ny = {y}\nw = 12\nh = 16\nbitmap = \"{bitmap}\"\npage = \"sound\"\n\n");
        }
    }
    let mut s = shell_with(&extra);
    let mut cvars = our_cvars();
    for name in ["master_sound_volume", "gunshot_sound_volume"] {
        cvars.insert(name.to_string(), Cvar::Float { value: 0.5, min: 0.0, max: 1.0, default: 0.5 });
    }
    s.set_cvars(cvars);
    s.open_options();
    s.show_page("sound");
    for (left, right) in [(61, 62), (57, 58)] {
        for id in [left, right] {
            let at = s.options_widgets.iter().position(|w| w.page.as_deref() == Some("sound") && w.id == id).unwrap_or_else(|| panic!("arrow {id}"));
            s.focus = Some(at);
            s.take_effects();
            s.confirm();
            let fx: Vec<Effect> = s.take_effects().into_iter().filter(|e| matches!(e, Effect::Cvar(_) | Effect::TestSound(_))).collect();
            assert!(matches!(&fx[..], [.., Effect::TestSound(n)] if *n == left), "{id}: {fx:?}");
        }
    }
}

/// The music and sound settings of ours stand in the SOUND page's empty rows: none covers a part of
/// the original's page, the menu music volume is a slider on MENU MUSIC's row, and the pad reaches
/// each of them going down the page
#[test]
fn our_sound_settings_fill_the_sound_pages_empty_rows_and_the_pad_reaches_them() {
    let mut s = shell();
    s.set_cvars(our_cvars());
    s.open_options();
    s.show_page("sound");
    let on_page = |w: &&Widget| w.page.as_deref() == Some("sound");
    let ours: Vec<&Widget> = s.options_widgets.iter().filter(on_page).filter(|w| w.id >= EXTRA_ID).collect();
    for (_, _, cvar, _) in PAGE_EXTRAS.iter().filter(|(page, ..)| *page == "sound") {
        assert!(ours.iter().any(|w| w.cvar.as_deref() == Some(*cvar)), "{cvar} has no control on the SOUND page");
    }
    let theirs: Vec<&Widget> = s.options_widgets.iter().filter(on_page).filter(|w| w.id < EXTRA_ID && w.kind != Kind::Frame).collect();
    for o in &ours {
        let a = rect_of(o, &s.assets, &s.tables);
        for t in &theirs {
            let b = rect_of(t, &s.assets, &s.tables);
            let over = a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3];
            assert!(!over, "{:?} at {a:?} covers the original's {:?} at {b:?}", o.cvar.as_ref().or(o.text_key.as_ref()), t.text_key.as_ref().or(t.bitmap.as_ref()), );
        }
    }
    // The menu music volume: a slider, on MENU MUSIC's row
    // (MENU MUSIC is the page's tenth row, row 9 from MASTER SOUND's 0)
    let top = s.options_widgets.iter().filter(|w| w.kind == Kind::Frame).map(|w| w.y).min().unwrap();
    let slider = s.sliders().into_iter().find(|sl| s.cvar_of(&s.options_widgets[sl.left]).as_deref() == Some("menu_music_volume")).expect("a slider for the menu music volume");
    assert!((s.options_widgets[slider.bitmap].y - (top + ROW_PITCH * 9)).abs() <= 3, "the slider is not on MENU MUSIC's row");
    // Down the page from its first row, the pad comes onto each
    let first = s.focusable().into_iter().filter(|(i, _)| s.options_widgets[*i].page.as_deref() == Some("sound")).min_by(|a, b| a.1[1].total_cmp(&b.1[1])).unwrap().0;
    s.focus = Some(first);
    let mut seen = Vec::new();
    for _ in 0..40 {
        if let Some(c) = s.focus.and_then(|f| s.cvar_of(&s.options_widgets[f])) {
            seen.push(c);
        }
        s.nav(Dir::Down);
    }
    for (_, _, cvar, _) in PAGE_EXTRAS.iter().filter(|(page, ..)| *page == "sound") {
        assert!(seen.iter().any(|c| c == cvar), "the pad never comes onto {cvar}: {seen:?}");
    }
}

/// The planning page draws the panel of its open tab only, ORDERS when it opens; a tab button
/// opens its own panel, and the shared widgets and the map controls stay
#[test]
fn the_planning_page_draws_the_open_tabs_panel_only() {
    let mut t = String::from("[screens.planning_plan]\noverlay = true\ndefault_panel = \"orders\"\n");
    for (id, panel) in [(1, "all"), (16, "all"), (17, "all"), (18, "all"), (20, "recon"), (36, "orders"), (60, "map_controls"), (84, "roster")] {
        t += &format!("[[screens.planning_plan.widgets]]\nkind = \"button\"\nid = {id}\nx = 10\ny = 10\nw = 20\nh = 20\npanel = \"{panel}\"\n\n");
    }
    t += "[[screens.planning_plan.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 25\ny = 389\npanel = \"roster\"\nrule = \"roster_kit\"\n\n";
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(&t).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    s.goto("planning_plan");
    let shown = |s: &Shell| -> Vec<i64> { s.widgets().iter().filter(|w| s.visible(w)).map(|w| w.id).collect() };
    assert_eq!(s.panel, "orders");
    assert_eq!(shown(&s), [1, 16, 17, 18, 36, 60]);
    let tab = |s: &Shell, id: i64| s.widgets().iter().position(|w| w.id == id).unwrap();
    let recon = tab(&s, 16);
    s.activate(recon);
    assert_eq!(shown(&s), [1, 16, 17, 18, 20, 60]);
    let roster = tab(&s, 18);
    s.activate(roster);
    // The kit boxes are placed from the roster, which this page does not fill yet
    assert_eq!(shown(&s), [1, 16, 17, 18, 60, 84]);
    s.goto("planning_plan");
    assert_eq!(s.panel, "orders", "the page opens on ORDERS");
}

/// The planning page's map buttons: the left panel and the map controls switch off and on, a team
/// button selects its team, the 3D button latches, and a held zoom button moves the camera while
/// the pointer holds it
#[test]
fn the_planning_maps_buttons_do_what_the_original_gives_them() {
    use crate::shell::plan_map::{MapInfo, PlanMap};
    let mut t = String::from("[screens.planning_plan]\noverlay = true\ndefault_panel = \"orders\"\n");
    for (id, x, panel) in [(4, 10, "all"), (5, 40, "all"), (12, 70, "all"), (13, 100, "all"), (16, 130, "all"), (36, 160, "orders"), (60, 190, "map_controls"), (77, 220, "map_controls"), (81, 250, "map_controls")] {
        t += &format!("[[screens.planning_plan.widgets]]\nkind = \"button\"\nid = {id}\nx = {x}\ny = 10\nw = 20\nh = 20\npanel = \"{panel}\"\n\n");
    }
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(&t).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    s.goto("planning_plan");
    // The menus here have no main_menu, which a new shell notes
    s.message = None;
    s.plan_map = Some(PlanMap::new(&MapInfo::default(), Default::default()));
    let shown = |s: &Shell| -> Vec<i64> { s.widgets().iter().filter(|w| s.visible(w)).map(|w| w.id).collect() };
    let at = |s: &Shell, id: i64| s.widgets().iter().position(|w| w.id == id).unwrap();
    assert_eq!(shown(&s), [4, 5, 12, 13, 16, 36, 60, 77, 81]);
    // Command 4: the left panel (teams, tabs, the open tab) goes and comes back
    let i = at(&s, 4);
    s.activate(i);
    assert_eq!(shown(&s), [4, 5, 60, 77, 81]);
    s.activate(i);
    assert_eq!(shown(&s), [4, 5, 12, 13, 16, 36, 60, 77, 81]);
    // Command 5: the map controls
    let i = at(&s, 5);
    s.activate(i);
    assert_eq!(shown(&s), [4, 5, 12, 13, 16, 36]);
    s.activate(i);
    // A team button selects its team and turns its waypoints on
    s.plan_map.as_mut().unwrap().display[1] = false;
    let i = at(&s, 13);
    s.activate(i);
    assert_eq!(s.plan_team, 1);
    assert!(s.plan_map.as_ref().unwrap().display[1]);
    // The 3D view's button
    let i = at(&s, 81);
    s.activate(i);
    assert!(s.plan_map.as_ref().unwrap().camera.three_d);
    // A held zoom button: while the pointer holds it the camera zooms
    let before = s.plan_map.as_ref().unwrap().camera.distance;
    s.pointer_moved([230.0, 20.0]);
    s.press();
    s.tick(0.5);
    let held = s.plan_map.as_ref().unwrap().camera.distance;
    assert!((before - held - 250.0).abs() < 0.01, "{before} {held}");
    s.release();
    s.tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.distance, held, "let go, it stops");
    // Confirm holds a focused one down until it is let go
    s.focus = Some(at(&s, 77));
    s.confirm();
    s.tick(0.5);
    assert!(s.plan_map.as_ref().unwrap().camera.distance < held);
    s.confirm_up();
    let now = s.plan_map.as_ref().unwrap().camera.distance;
    s.tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.distance, now);
}

// The custom mission's level list shows each level's medals for the difficulties it has been won
// at, from the wins file; its difficulty list shows easy the bronze, medium the silver, hard the gold
#[test]
fn the_level_list_shows_the_medals_of_the_difficulties_won() {
    let mut s = shell();
    s.goto("custom_mission");
    s.cm_type = 2;
    s.rewards = rewards::Rewards::parse("// MISSION REWARDS\r\n\"CL01_2.THT;1;0;2;\"\r\n\"BT02_1.LWF;0;1;0;\"\r\n");
    let list = |s: &Shell, id: i64| s.widgets().iter().find(|w| w.id == id && w.kind == Kind::List).cloned().unwrap();
    let (levels, difficulties) = (list(&s, 8), list(&s, 9));
    // Hunt: bt02_2 never won, cl01_2 won at easy and hard
    assert_eq!([s.row_medal(&levels, 0), s.row_medal(&levels, 1)], [0, 6]);
    // Lone wolf: bt02_1 won at medium; the wins are the type's own file's
    s.cm_type = 1;
    assert_eq!([s.row_medal(&levels, 0), s.row_medal(&levels, 1)], [2, 0]);
    assert_eq!((0..3).map(|n| s.row_medal(&difficulties, n)).collect::<Vec<_>>(), [3, 2, 1]);
    // The training lists show none
    s.goto("training");
    let course = list(&s, 4);
    assert_eq!(s.row_medal(&course, 0), 0);
}

// The medal's row of the strip is drawn under each level, lit on the one picked
#[test]
fn the_level_rows_draw_their_medal_from_the_strip() {
    let mut s = shell();
    for w in &mut s.menus.screens.get_mut("custom_mission").unwrap().widgets {
        if w.kind == Kind::List && (w.id == 8 || w.id == 9) {
            w.list_highlight_args = vec![8, 7, 25];
        }
    }
    s.goto("custom_mission");
    s.cm_type = 2;
    s.cm_level = 0;
    s.rewards = rewards::Rewards::parse("\"CL01_2.THT;0;1;1;\"\n");
    // Without the game's data the strip is taken as 16 high: one pixel a strip row
    let rows: Vec<f32> = s.draw().iter().filter_map(|d| match d {
        Draw::Bitmap { name, src: Some(r), x, .. } if name == "hl" && (*x - 186.0).abs() < 0.5 => Some(r[1]),
        _ => None,
    }).collect();
    // bt02_2 picked and never won: the lit row without a medal (8); cl01_2 silver and gold (4)
    assert_eq!(rows, [8.0, 4.0]);
}

/// A shell with the seven planning pages: each has the bottom bar's two arrows (ids 0 and 1, the
/// planning page's 1 and 2), and the mission picked has a plan
fn planning_shell() -> (Shell, PathBuf) {
    let mut s = shell();
    let mut t = String::new();
    for page in PLANNING_PAGES {
        t += &format!("[screens.{page}]\noverlay = true\n");
        let ids = if page == "planning_plan" { [1, 2] } else { [0, 1] };
        for id in ids {
            t += &format!("[[screens.{page}.widgets]]\nkind = \"button\"\nid = {id}\nx = {}\ny = 427\nw = 20\nh = 20\n\n", 206 + 190 * (id % 2));
        }
    }
    s.menus.screens.extend(Menus::parse(&t).unwrap().screens);
    let root = std::env::temp_dir().join(format!("rr-shell-planning-{}", std::process::id()));
    s.plan_root = Some(root.clone());
    s.goto("custom_mission");
    s.cm_type = 2;
    s.cm_level = 1;
    s.cm_difficulty = 2;
    s.terrorists = 25;
    // The mission's plan, as the planner holds it once loaded
    s.planner = Some(crate::plan::planner::Planner { mission: "cl01_2".into(), difficulty: crate::mission::Difficulty::Hard, plan: Default::default(), source: root.join("none.pln") });
    (s, root)
}

fn press_id(s: &mut Shell, id: i64) {
    let at = s.widgets().iter().position(|w| w.id == id && w.kind.is_button()).unwrap();
    s.focus = Some(at);
    s.confirm();
}

// START on the custom mission opens the planning pages when the mission has a plan; the arrows
// walk them in order and back, the last one goes to action from the milestone plan, and back from
// the first returns to the custom mission
#[test]
fn start_opens_the_planning_pages_and_the_arrows_walk_them() {
    let (mut s, root) = planning_shell();
    press_id(&mut s, 0);
    assert_eq!(s.screen, "planning_briefing");
    assert_eq!(s.planner.as_ref().map(|p| p.mission.as_str()), Some("cl01_2"));
    assert!(starts(&mut s).is_none(), "the game waits for the last page");
    // One operative on the roster and on a team, and a point in that team's plan, so the roster,
    // team and plan pages let the player on
    let plan = &mut s.planner.as_mut().unwrap().plan;
    plan.members.push(crate::plan::Member { team: 0, slot: 0, ..Default::default() });
    plan.teams.retain(|t| t.number != 0);
    plan.teams.push(crate::plan::Team { number: 0, orders: vec![crate::plan::Step::MoveTo { at: [0.0; 3], flag: 0 }], ..Default::default() });
    for want in &PLANNING_PAGES[1..] {
        let next = if s.screen == "planning_plan" { 2 } else { 1 };
        press_id(&mut s, next);
        assert_eq!(s.screen, *want);
    }
    assert_eq!(s.screen, "planning_execute");
    for want in PLANNING_PAGES.iter().rev().skip(1) {
        let prev = if s.screen == "planning_plan" { 1 } else { 0 };
        press_id(&mut s, prev);
        assert_eq!(s.screen, *want);
    }
    // The pad's bumpers do the same
    s.tab(1);
    assert_eq!(s.screen, "planning_intel");
    s.tab(-1);
    assert_eq!(s.screen, "planning_briefing");
    assert_eq!(s.return_state(), "custom_mission:2:1:2:25");
    // Forward from the last page: to action from the milestone plan
    s.goto("planning_execute");
    s.take_effects();
    press_id(&mut s, 1);
    assert!(s.prompt.is_some() && starts(&mut s).is_none(), "the question comes first");
    s.enter();
    let words = starts(&mut s).expect("the last page starts the game");
    assert_eq!(words[..4], ["--mission", "cl01_2", "--difficulty", "hard"]);
    assert_eq!(words[4], "--plan");
    assert!(std::path::Path::new(&words[5]).is_file(), "the milestone plan is written: {words:?}");
    assert_eq!(words[6..], ["--terrorists", "25"]);
    let _ = std::fs::remove_dir_all(root);
}

// A mission with no plan keeps the straight start
#[test]
fn start_without_a_plan_starts_the_game() {
    let (mut s, _) = planning_shell();
    s.planner = None;
    press_id(&mut s, 0);
    assert_eq!(s.screen, "custom_mission");
    assert_eq!(starts(&mut s).unwrap()[..2], ["--mission", "cl01_2"]);
}

// The kit page lists the plan's operatives with their primary weapon and uniform, shows the
// selected one's slots, and a click on a row selects that operative
#[test]
fn the_kit_page_shows_the_roster_and_the_selected_operatives_slots() {
    use kit_page::{parse_specials, parse_uniforms, parse_weapons, Catalogue};
    let (mut s, _) = planning_shell();
    let primary = "2\n\"ST_A\"\n\"a.txt\"\n\"pw_a.bmp\"\n1\n\"pw_a.wpn\"\n5\n0\n0\n\"ST_B\"\n\"b.txt\"\n\"pw_b.bmp\"\n1\n\"pw_b.wpn\"\n6\n0\n0\n";
    let secondary = "1\n\"ST_S\"\n\"s.txt\"\n\"sw_s.bmp\"\n1\n\"sw_s.wpn\"\n3\n0\n0\n";
    let special = "2\n\"ST_FLASH\"\n\"f.txt\"\n\"ex_flash.bmp\"\n1\n\"ex_flash.eq\"\n3\n0\n\"ST_HB\"\n\"h.txt\"\n\"ex_hb.bmp\"\n1\n\"ex_hb.eq\"\n1\n0\n";
    let uniforms = "2\n\"UN_L\"\n\"l.txt\"\n\"light.bmp\"\n\"light_grey.eq\"\n\"UN_M\"\n\"m.txt\"\n\"med.bmp\"\n\"medium_grey.eq\"\n";
    let _ = s.kit_cat.set(Catalogue::of(parse_weapons(primary), parse_weapons(secondary), parse_specials(special), parse_uniforms(uniforms)));
    for (k, v) in [("ST_A", "Alpha Gun"), ("ST_B", "Beta Gun"), ("ST_S", "Side Arm"), ("ST_FLASH", "Stun Grenades"), ("ST_HB", "Heartbeat Sensor"), ("UN_L", "Grey Light"), ("UN_M", "Grey Medium")] {
        s.tables.strings.insert(k.into(), v.into());
    }
    let member = |name: &str, wpn: &str, uniform: &str, flash: u32| crate::plan::Member {
        name: name.into(),
        face: "chavezm.bmp".into(),
        weapons: vec![wpn.into(), "sw_s.wpn".into()],
        magazines: vec![5, 3],
        ammo: vec![String::new(), String::new()],
        equipment: vec![(uniform.into(), 1), ("ex_flash.eq".into(), flash), ("ex_hb.eq".into(), 1)],
        ..Default::default()
    };
    s.planner.as_mut().unwrap().plan.members = vec![member("Chavez, Domingo", "pw_a.wpn", "light_grey.eq", 3), member("Burke, Andrew", "pw_b.wpn", "medium_grey.eq", 2)];
    s.goto("planning_kit");
    let texts = |s: &Shell| s.draw().into_iter().filter_map(|d| match d {
        Draw::Text { text, .. } => Some(text),
        _ => None,
    }).collect::<Vec<_>>();
    let has = |t: &[String], w: &str| t.iter().any(|x| x == w);
    let t = texts(&s);
    // Both rows, each with its primary and uniform
    for w in ["Chavez, Domingo", "Alpha Gun", "Grey Light", "Burke, Andrew", "Beta Gun", "Grey Medium"] {
        assert!(has(&t, w), "{w} in {t:?}");
    }
    // The first is selected: its slots show (its primary twice, in its row and its slot)
    assert_eq!(t.iter().filter(|x| *x == "Alpha Gun").count(), 2);
    assert_eq!(t.iter().filter(|x| *x == "Beta Gun").count(), 1);
    assert!(has(&t, "Side Arm") && has(&t, "Stun Grenades") && has(&t, "Heartbeat Sensor"));
    assert!(has(&t, "3") && has(&t, "1"), "the item counts: {t:?}");
    // A click on the second row selects it: its primary shows in a slot, its stun grenades counted 2
    s.pointer_moved([100.0, 66.0 + 40.0 + 10.0]);
    s.press();
    s.release();
    assert_eq!(s.kit_selected, 1);
    let t = texts(&s);
    assert_eq!(t.iter().filter(|x| *x == "Beta Gun").count(), 2);
    assert_eq!(t.iter().filter(|x| *x == "Alpha Gun").count(), 1);
    assert!(has(&t, "2"), "{t:?}");
    // Nothing of the lists a choice is made from is drawn yet
    assert!(!s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pmw_kit_accept_btn")));
}

/// The planning shell with a kit page that has the lists a slot opens, two operatives and the
/// lists of a few weapons, items and uniforms
// The kit page's focus outline (ours, for the pad) shows only once the pad or the keys have moved the focus: at rest
// the page looks as the original's, with no outline
#[test]
fn the_kit_focus_outline_shows_only_after_the_pad_moves_it() {
    let mut s = kit_shell();
    s.goto("planning_kit");
    s.pointer_moved([-1.0, -1.0]);
    let gold = s.tables.colour(Some("RCS_PMK_LIST_TITLE_TEXT"));
    let outlined = |s: &Shell| s.draw().iter().filter(|d| matches!(d, Draw::Outline { colour, .. } if *colour == gold)).count();
    let at_rest = outlined(&s);
    s.steered = true;
    assert_eq!(outlined(&s), at_rest + 1, "steered: the focused row is outlined");
}

// The roster page's ADD and REMOVE are written in OCRB12 and its three tabs in IMPACT14_A, the team page's ADD and
// PROMOTE in IMPACT12
#[test]
fn the_roster_and_team_text_buttons_use_the_pages_fonts() {
    let mut s = roster_shell();
    fn font_of(s: &Shell, id: i64) -> &'static str {
        let w = s.widgets().into_iter().find(|w| w.id == id).unwrap_or_else(|| panic!("{} has {id}", s.screen));
        s.plan_font(&w)
    }
    s.goto("planning_roster");
    for id in 11..=15 {
        assert_eq!(font_of(&s, id), if id < 13 { "OCRB12" } else { "IMPACT14_A" }, "roster {id}");
    }
    s.goto("planning_team");
    for id in 11..=18 {
        assert_eq!(font_of(&s, id), "IMPACT12", "team {id}");
    }
}

fn kit_shell() -> Shell {
    use kit_page::{parse_specials, parse_uniforms, parse_weapons, Catalogue};
    let (mut s, _) = planning_shell();
    let mut t = String::from("[screens.planning_kit]\noverlay = true\n");
    let mut widget = |body: &str| t += &format!("[[screens.planning_kit.widgets]]\n{body}\n\n");
    for id in [0, 1] {
        widget(&format!("kind = \"button\"\nid = {id}\nx = {}\ny = 427\nw = 20\nh = 20\nhelp_key = \"PMKW_{}\"", 206 + 190 * id, ["LEFT", "RIGHT"][id]));
    }
    // The foot's first three buttons: the whole kit to everyone, load and save of a user kit
    for (id, x) in [(2, 72), (3, 112), (4, 152)] {
        widget(&format!("kind = \"button\"\nid = {id}\nx = {x}\ny = 435\nw = 30\nh = 30"));
    }
    widget("kind = \"bitmap\"\nid = -1\nx = 184\ny = 42\nbitmap = \"weapons_select_bg\"\nlayer = 1");
    widget("kind = \"bitmap\"\nid = -1\nx = 376\ny = 42\nbitmap = \"uniform_select_bg\"\nlayer = 1");
    for (id, x, w, hl) in [(11, 184, 187, true), (12, 189, 182, false), (15, 376, 241, true), (16, 381, 236, false)] {
        let y = if hl { 93 } else { 269 };
        let hl = if hl { "list_highlight = \"weapons_select_hilite\"\nlist_highlight_args = [1, 0, 0]\n" } else { "" };
        widget(&format!("kind = \"list\"\nid = {id}\nx = {x}\ny = {y}\nw = {w}\nh = 170\nlist_text_inset = [12, 1]\nlist_area = [{}, 170]\n{hl}layer = 2", w - 36));
    }
    for (id, x) in [(13, 197), (14, 315), (17, 416), (18, 534)] {
        widget(&format!("kind = \"button\"\nid = {id}\nx = {x}\ny = 66\nw = 40\nh = 20\nlayer = 2"));
    }
    s.menus.screens.extend(Menus::parse(&t).unwrap().screens);
    let primary = "3\n\"ST_EMPTY\"\n\"e.txt\"\n\"pw_none.bmp\"\n1\n\"none.wpn\"\n0\n0\n0\n\"ST_A\"\n\"a.txt\"\n\"pw_a.bmp\"\n1\n\"pw_a.wpn\"\n5\n0\n0\n\"ST_B\"\n\"b.txt\"\n\"pw_b.bmp\"\n1\n\"pw_b.wpn\"\n6\n0\n0\n";
    let secondary = "1\n\"ST_S\"\n\"s.txt\"\n\"sw_s.bmp\"\n1\n\"sw_s.wpn\"\n3\n0\n0\n";
    let special = "2\n\"ST_FLASH\"\n\"f.txt\"\n\"ex_flash.bmp\"\n1\n\"ex_flash.eq\"\n3\n0\n\"ST_HB\"\n\"h.txt\"\n\"ex_hb.bmp\"\n1\n\"ex_hb.eq\"\n1\n0\n";
    let uniforms = "2\n\"UN_L\"\n\"l.txt\"\n\"light.bmp\"\n\"light_grey.eq\"\n\"UN_M\"\n\"m.txt\"\n\"med.bmp\"\n\"medium_grey.eq\"\n";
    let mut cat = Catalogue::of(parse_weapons(primary), parse_weapons(secondary), parse_specials(special), parse_uniforms(uniforms));
    cat.models = kit_page::parse_models("2\n\"team_hrt\" 1 \"grey_L_a\"\n\"team_hrt\" 1 \"grey_M_a\"\n");
    let _ = s.kit_cat.set(cat);
    for (k, v) in [("ST_EMPTY", "NONE"), ("ST_A", "Alpha Gun"), ("ST_B", "Beta Gun"), ("ST_S", "Side Arm"), ("ST_FLASH", "Stun Grenades"), ("ST_HB", "Heartbeat Sensor"), ("UN_L", "Grey Light"), ("UN_M", "Grey Medium"), ("PMKW_PRIMARY_WEAPONS_TITLE", "PRIMARY WEAPONS")] {
        s.tables.strings.insert(k.into(), v.into());
    }
    let member = |name: &str, wpn: &str, uniform: &str| crate::plan::Member {
        name: name.into(),
        face: "chavezm.bmp".into(),
        weapons: vec![wpn.into(), "sw_s.wpn".into()],
        magazines: vec![5, 3],
        ammo: vec![String::new(), String::new()],
        equipment: vec![(uniform.into(), 1), ("ex_flash.eq".into(), 3), ("ex_hb.eq".into(), 1)],
        ..Default::default()
    };
    s.planner.as_mut().unwrap().plan.members = vec![member("Chavez, Domingo", "pw_a.wpn", "light_grey.eq"), member("Burke, Andrew", "pw_a.wpn", "light_grey.eq")];
    s.goto("planning_kit");
    s
}

#[test]
fn a_mission_roster_of_eight_keeps_its_portraits_whatever_the_team_size() {
    let mut s = kit_shell();
    // Five men in one team: teams of that size could bring twenty, but only five came
    let man = s.planner.as_ref().unwrap().plan.members[0].clone();
    s.planner.as_mut().unwrap().plan.members = (0..5).map(|n| crate::plan::Member { name: format!("Man {n}"), team: 0, ..man.clone() }).collect();
    assert!(s.plan_room() > 8, "the teams could hold more");
    let d = s.draw();
    assert_eq!(d.iter().filter(|d| matches!(d, Draw::Bitmap { name, frames: 3, .. } if name == "chavezm")).count(), 5, "a portrait each");
    assert_eq!(d.iter().filter(|d| matches!(d, Draw::Text { text, x, .. } if text == "Alpha Gun" && *x < 184.0)).count(), 5, "a weapon line each");
    // The rows are where a click and the pad find them
    click(&mut s, [100.0, kit_page::row_rect(4)[1] + 10.0]);
    assert_eq!(s.kit_selected, 4);
}

#[test]
fn a_kit_pictures_frame_lies_over_the_picture() {
    let s = kit_shell();
    s.assets.sizes.borrow_mut().insert("pw_a".into(), Some((239, 76)));
    let d = s.draw();
    let picture = d.iter().position(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pw_a")).expect("the weapon's picture");
    let frame = d.iter().position(|d| matches!(d, Draw::Outline { rect, .. } if *rect == [376.0, 85.0, 241.0, 77.0])).expect("its frame");
    assert!(frame > picture, "the picture covers the frame's bottom edge");
}

fn click(s: &mut Shell, at: [f32; 2]) {
    s.pointer_moved(at);
    s.press();
    s.release();
}

fn has_text(d: &[Draw], w: &str) -> bool {
    d.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == w))
}

// A click on a slot opens its list titled for it with the operative's choice lit; picking a line
// gives it to the selected operative alone at once; the check and the X close the list
#[test]
fn a_slots_list_assigns_the_picked_line_to_the_selected_operative_at_once() {
    let mut s = kit_shell();
    let plan = |s: &Shell| s.planner.as_ref().unwrap().plan.members.clone();
    let was = plan(&s);
    // Operative 2 selected; his primary slot opened
    click(&mut s, [100.0, 66.0 + 40.0 + 10.0]);
    assert_eq!(s.kit_selected, 1);
    // Nothing of the lists before a slot is opened
    assert!(!s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "weapons_select_bg")));
    click(&mut s, [400.0, 50.0]);
    let open = s.kit_open.clone().expect("the list opens");
    assert_eq!((open.slot, open.pick, open.rows.len()), (kit_page::Slot::Primary, 1, 3));
    let d = s.draw();
    assert!(d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "weapons_select_bg")));
    assert!(!d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "uniform_select_bg")));
    // The lines listed, and the uniform of the middle not drawn over them: "Grey Light" is
    // only in the two roster rows
    assert!(has_text(&d, "Beta Gun") && has_text(&d, "NONE") && has_text(&d, "Alpha Gun"));
    assert_eq!(d.iter().filter(|d| matches!(d, Draw::Text { text, .. } if text == "Grey Light")).count(), 2);
    // A click on the third line lights it and gives it to operative 2 at once, as the original
    // does; the X then closes the list
    click(&mut s, [250.0, 93.0 + 2.0 * 17.0 + 8.0]);
    assert_eq!(s.kit_open.as_ref().unwrap().pick, 2);
    assert_eq!(plan(&s)[1].weapons[0], "pw_b.wpn");
    press_id(&mut s, 14);
    assert!(s.kit_open.is_none());
    assert_eq!(plan(&s)[1].weapons[0], "pw_b.wpn");
    // Again, and the check closes it too: only operative 2's primary changed
    click(&mut s, [400.0, 50.0]);
    click(&mut s, [250.0, 93.0 + 2.0 * 17.0 + 8.0]);
    press_id(&mut s, 13);
    assert!(s.kit_open.is_none());
    let now = plan(&s);
    assert_eq!(now[0], was[0]);
    assert_eq!((now[1].weapons[0].as_str(), now[1].magazines[0]), ("pw_b.wpn", 6));
    assert_eq!(now[1].weapons[1], was[1].weapons[1]);
    // The roster row shows it, and the plan the game starts from is this plan
    assert!(has_text(&s.draw(), "Beta Gun"));
    let root = s.plan_root.clone().unwrap();
    let written = std::fs::read_to_string(s.planner.as_ref().unwrap().write_milestone(&root).unwrap()).unwrap();
    assert!(written.contains("pw_b.wpn"));
    let _ = std::fs::remove_dir_all(root);
}

// The uniform: its list takes the right column, the model stays in the middle; the check changes the
// uniform and the models that go with it
#[test]
fn the_uniform_list_opens_on_the_right_and_the_check_changes_the_uniform() {
    let mut s = kit_shell();
    click(&mut s, [250.0, 200.0]);
    let open = s.kit_open.clone().expect("the uniforms open");
    assert!(open.slot.is_uniform());
    let d = s.draw();
    assert!(d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "uniform_select_bg")));
    assert!(!d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "weapons_select_bg")));
    // The lit uniform is named in the middle, over the model
    assert!(has_text(&d, "Grey Light"));
    // Light is lit; the next line is medium; the check assigns it to operative 1
    s.focus = s.widgets().iter().position(|w| w.id == 15);
    s.nav(Dir::Down);
    assert_eq!(s.kit_open.as_ref().unwrap().pick, 1);
    assert!(has_text(&s.draw(), "Grey Medium"));
    s.confirm();
    assert!(s.kit_open.is_none());
    let m = &s.planner.as_ref().unwrap().plan.members;
    assert_eq!((m[0].equipment[0].0.as_str(), m[0].models.as_slice()), ("medium_grey.eq", &["grey_M_a".to_string()][..]));
    assert_eq!(m[1].equipment[0].0, "light_grey.eq");
}

// The pad and the keys walk the roster, the slots and an open list: confirm opens and assigns,
// back closes the list and then leaves the page
#[test]
fn the_pad_walks_the_roster_the_slots_and_a_list() {
    let mut s = kit_shell();
    // The page starts on the selected operative's row
    assert_eq!(s.kit_focus, Some(kit_page::Target::Row(0)));
    s.nav(Dir::Down);
    assert_eq!((s.kit_focus, s.kit_selected), (Some(kit_page::Target::Row(1)), 1));
    // Right from the roster reaches a slot; confirm on it opens its list with the focus in it
    s.nav(Dir::Right);
    assert!(matches!(s.kit_focus, Some(kit_page::Target::Slot(_))), "{:?}", s.kit_focus);
    s.kit_focus = Some(kit_page::Target::Slot(kit_page::Slot::Primary));
    s.confirm();
    assert_eq!(s.kit_open.as_ref().map(|o| o.slot), Some(kit_page::Slot::Primary));
    assert!(s.focus.is_some_and(|f| s.widgets()[f].id == 11));
    // Down moves the lit line, confirm assigns it to operative 2
    s.nav(Dir::Down);
    s.confirm();
    assert!(s.kit_open.is_none());
    assert_eq!(s.planner.as_ref().unwrap().plan.members[1].weapons[0], "pw_b.wpn");
    assert_eq!(s.planner.as_ref().unwrap().plan.members[0].weapons[0], "pw_a.wpn");
    // The focus is back on the slot; confirm, then up: the line moved to is his at once (as a
    // pick in the original's list), and back closes the list
    assert_eq!(s.kit_focus, Some(kit_page::Target::Slot(kit_page::Slot::Primary)));
    s.confirm();
    s.nav(Dir::Up);
    s.back();
    assert!(s.kit_open.is_none());
    assert_eq!(s.screen, "planning_kit");
    assert_eq!(s.planner.as_ref().unwrap().plan.members[1].weapons[0], "pw_a.wpn");
    // Back with none open leaves the page
    s.back();
    assert!(s.choice.is_some() && s.screen == "planning_kit", "the SELECTION window");
}

// `restore` opens a slot's list: planning_kit:<mission>:<difficulty>:<operative>:<slot>:<line>
#[test]
fn restore_can_open_a_slots_list() {
    let mut s = kit_shell();
    s.restore("planning_kit:cl01_2:hard:1:7:1");
    assert_eq!(s.kit_open.as_ref().map(|o| (o.slot, o.pick)), Some((kit_page::Slot::Uniform, 1)));
}

/// A kit shell with three operatives who each have a different kit, operative 2 selected, and a
/// user folder of its own
fn kit_shell_with_three() -> (Shell, PathBuf) {
    let mut s = kit_shell();
    let root = std::env::temp_dir().join(format!("rr-kit-userkits-{}-{}", std::process::id(), std::thread::current().name().unwrap_or("t").replace("::", "-")));
    let _ = std::fs::remove_dir_all(&root);
    s.plan_root = Some(root.clone());
    let ms = &mut s.planner.as_mut().unwrap().plan.members;
    let mut third = ms[1].clone();
    third.name = "Filatov, Gennady".into();
    ms.push(third);
    // Operative 2 has his own weapon, secondary, items and uniform
    ms[1].weapons = vec!["pw_b.wpn".into(), "none.wpn".into()];
    ms[1].magazines = vec![6, 0];
    ms[1].ammo = vec!["B-ammo".into(), String::new()];
    ms[1].equipment = vec![("medium_grey.eq".into(), 1), ("ex_hb.eq".into(), 1), ("ex_flash.eq".into(), 3)];
    ms[1].uniform = "team_hrt".into();
    ms[1].models = vec!["grey_M_a".into()];
    s.kit_selected = 1;
    (s, root)
}

fn members(s: &Shell) -> Vec<crate::plan::Member> {
    s.planner.as_ref().unwrap().plan.members.clone()
}

// The first foot button gives the selected operative's whole kit to every operative of the roster
#[test]
fn the_kit_button_gives_the_whole_kit_to_everyone() {
    let (mut s, root) = kit_shell_with_three();
    let before = members(&s);
    assert_ne!(before[0].weapons, before[1].weapons);
    press_id(&mut s, 2);
    let now = members(&s);
    for m in &now {
        assert_eq!((&m.weapons, &m.magazines, &m.ammo, &m.equipment, &m.uniform, &m.models), (&before[1].weapons, &before[1].magazines, &before[1].ammo, &before[1].equipment, &before[1].uniform, &before[1].models));
    }
    // Only the kit: the names stay
    assert_eq!(now.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), before.iter().map(|m| m.name.as_str()).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(root);
}

// A slot's own button gives that one slot to everyone and changes nothing else of anyone
#[test]
fn a_slots_button_gives_that_slot_alone_to_everyone() {
    let (mut s, root) = kit_shell_with_three();
    let before = members(&s);
    // The secondary's button
    click(&mut s, [565.0, 176.0]);
    let now = members(&s);
    for (a, b) in now.iter().zip(&before) {
        assert_eq!((a.weapons[1].as_str(), a.magazines[1], a.ammo[1].as_str()), ("none.wpn", 0, ""));
        assert_eq!((&a.weapons[0], a.magazines[0], &a.ammo[0], &a.equipment, &a.uniform), (&b.weapons[0], b.magazines[0], &b.ammo[0], &b.equipment, &b.uniform));
    }
    // The second item's button: the item 1 slots stay as they were
    click(&mut s, [565.0, 279.0]);
    let now = members(&s);
    assert!(now.iter().all(|m| m.equipment[2] == ("ex_flash.eq".to_string(), 3)));
    for (a, b) in now.iter().zip(&before) {
        assert_eq!((&a.equipment[0], &a.equipment[1]), (&b.equipment[0], &b.equipment[1]));
    }
    // The first item's button
    click(&mut s, [395.0, 279.0]);
    assert!(members(&s).iter().all(|m| m.equipment[1] == ("ex_hb.eq".to_string(), 1)));
    // The uniform's button, over the middle column
    click(&mut s, [320.0, 45.0]);
    assert!(members(&s).iter().all(|m| m.equipment[0].0 == "medium_grey.eq" && m.models == ["grey_M_a".to_string()]));
    // The primary's button
    click(&mut s, [565.0, 45.0]);
    assert!(members(&s).iter().all(|m| m.weapons[0] == "pw_b.wpn" && m.magazines[0] == 6 && m.ammo[0] == "B-ammo"));
    let _ = std::fs::remove_dir_all(root);
}

// The pad and the keys reach every slot's button by walking, confirm gives, and the foot button
// takes the focus and gives too
#[test]
fn the_pad_reaches_the_assign_buttons() {
    let (mut s, root) = kit_shell_with_three();
    // Walk from the roster in every direction, as far as the focus goes
    let mut seen = std::collections::HashSet::new();
    let mut todo = vec![(s.focus, s.kit_focus)];
    let mut done = Vec::new();
    while let Some(state) = todo.pop() {
        if done.contains(&state) {
            continue;
        }
        done.push(state);
        for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            (s.focus, s.kit_focus) = state;
            s.nav(dir);
            if let Some(kit_page::Target::Assign(p)) = s.kit_focus {
                seen.insert(p);
            }
            todo.push((s.focus, s.kit_focus));
        }
    }
    for p in kit_page::Part::SLOTS {
        assert!(seen.contains(&p), "{p:?} is not reached: {seen:?}");
    }
    // Confirm on a button gives its slot (the walk may have selected another operative)
    s.kit_selected = 1;
    s.focus = None;
    s.kit_focus = Some(kit_page::Target::Assign(kit_page::Part::Primary));
    s.confirm();
    assert!(members(&s).iter().all(|m| m.weapons[0] == "pw_b.wpn"));
    // The foot button: id 2 gives the whole kit
    s.focus = s.widgets().iter().position(|w| w.id == 2);
    s.kit_focus = None;
    s.confirm();
    assert!(members(&s).iter().all(|m| m.equipment[0].0 == "medium_grey.eq"));
    let _ = std::fs::remove_dir_all(root);
}

// SAVE writes the selected operative's seven lines to userkit<n>.txt in our folder; LOAD reads
// the same file into the selected operative, and only him
#[test]
fn a_user_kit_is_saved_and_loaded() {
    let (mut s, root) = kit_shell_with_three();
    let before = members(&s);
    press_id(&mut s, 4);
    let w = s.kit_window.clone().expect("the window opens");
    assert!(w.save && w.avail.iter().all(|a| *a));
    // The window draws its frame, ten slots and CANCEL
    let d = s.draw();
    assert!(d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "dial1_bg")));
    assert_eq!(d.iter().filter(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pmw_userkit_btn")).count(), 10);
    // The pad picks slot 3: right three times from slot 0
    for _ in 0..3 {
        s.nav(Dir::Right);
    }
    assert_eq!(s.kit_window.as_ref().map(|w| w.at), Some(3));
    s.confirm();
    assert!(s.kit_window.is_none());
    let text = std::fs::read_to_string(root.join("userkit3.txt")).unwrap();
    assert_eq!(text, "\"medium_grey.eq\"\n\"pw_b.wpn\"\n\"B-ammo\"\n\"none.wpn\"\n\"\"\n\"ex_hb.eq\"\n\"ex_flash.eq\"\n");
    // Operative 1 loads it: his weapon, ammunition, items and uniform are operative 2's, the
    // magazines worked out from the lists (6 for pw_b, 3 for the flash grenades), the models too
    s.kit_selected = 0;
    press_id(&mut s, 3);
    let w = s.kit_window.clone().expect("the load window opens");
    assert!(!w.save);
    let mut want = [false; 10];
    want[3] = true;
    assert_eq!(w.avail, want);
    assert_eq!(w.at, 3, "the focus starts on a slot that can be picked");
    s.confirm();
    let now = members(&s);
    assert_eq!((now[0].weapons[0].as_str(), now[0].magazines[0], now[0].ammo[0].as_str()), ("pw_b.wpn", 6, "B-ammo"));
    assert_eq!((now[0].weapons[1].as_str(), now[0].magazines[1]), ("none.wpn", 0));
    assert_eq!((now[0].equipment[0].0.as_str(), now[0].equipment[1].clone(), now[0].equipment[2].clone()), ("medium_grey.eq", ("ex_hb.eq".to_string(), 1), ("ex_flash.eq".to_string(), 3)));
    assert_eq!((now[0].uniform.as_str(), now[0].models.as_slice()), ("team_hrt", &["grey_M_a".to_string()][..]));
    // Nobody else changed
    assert_eq!(now[1], before[1]);
    assert_eq!(now[2], before[2]);
    let _ = std::fs::remove_dir_all(root);
}

// LOAD greys every slot with no kit saved, leaving only CANCEL, which the pad and Escape close
// with nothing done
#[test]
fn the_load_window_greys_the_empty_slots_and_cancel_closes_it() {
    let (mut s, root) = kit_shell_with_three();
    let before = members(&s);
    press_id(&mut s, 3);
    let w = s.kit_window.clone().unwrap();
    assert_eq!((w.avail, w.at), ([false; 10], kit_page::UserKitWindow::CANCEL));
    let d = s.draw();
    // Ten slots drawn, all in the dimmed frame
    let frames: Vec<u32> = d.iter().filter_map(|d| match d { Draw::Bitmap { name, frame, .. } if name == "pmw_userkit_btn" => Some(*frame), _ => None }).collect();
    assert_eq!(frames, vec![3; 10]);
    // A click on a greyed slot does nothing; the arrows stay on CANCEL
    click(&mut s, [230.0, 210.0]);
    assert!(s.kit_window.is_some());
    s.nav(Dir::Left);
    assert_eq!(s.kit_window.as_ref().map(|w| w.at), Some(kit_page::UserKitWindow::CANCEL));
    s.confirm();
    assert!(s.kit_window.is_none());
    assert_eq!(members(&s), before);
    // Escape closes the window, not the page
    press_id(&mut s, 4);
    s.back();
    assert!(s.kit_window.is_none());
    assert_eq!(s.screen, "planning_kit");
    assert!(!root.join("userkit0.txt").exists());
    // A saved kit makes its slot a button: the click picks it
    press_id(&mut s, 4);
    click(&mut s, [230.0, 210.0]);
    assert!(s.kit_window.is_none() && root.join("userkit0.txt").is_file());
    press_id(&mut s, 3);
    assert_eq!(s.kit_window.as_ref().map(|w| w.avail[0]), Some(true));
    // A file with fewer than seven lines is an error, as the original's
    std::fs::write(root.join("userkit0.txt"), "\"a.eq\"\n").unwrap();
    click(&mut s, [230.0, 210.0]);
    assert_eq!(s.message.as_deref(), Some("PMKITWIDGET: Could not open file"));
    let _ = std::fs::remove_dir_all(root);
}

// The bumpers scroll the open list's description; without a list they are the page arrows
#[test]
fn the_bumpers_scroll_an_open_lists_description() {
    let (mut s, root) = kit_shell_with_three();
    s.kit_open_slot(kit_page::Slot::Primary);
    s.tab(1);
    assert_eq!(s.screen, "planning_kit");
    s.kit_close();
    s.tab(1);
    assert_eq!(s.screen, "planning_team");
    let _ = std::fs::remove_dir_all(root);
}

// `restore` can show the page with the window open or after a give-to-all
#[test]
fn restore_can_open_the_window_and_give_to_all() {
    let mut s = kit_shell();
    s.restore("planning_kit:cl01_2:hard:1:0:0:save");
    assert_eq!(s.kit_window.as_ref().map(|w| w.save), Some(true));
    let mut s = kit_shell();
    s.planner.as_mut().unwrap().plan.members[0].weapons[0] = "pw_b.wpn".into();
    s.restore("planning_kit:cl01_2:hard:0:0:0:-:1");
    assert_eq!(s.planner.as_ref().unwrap().plan.members[1].weapons[0], "pw_b.wpn");
    assert!(s.kit_window.is_none());
}

// ---------------------------------------------------------------------------- roster and team pages

fn add_widget(t: &mut String, screen: &str, body: &str) {
    *t += &format!("[[screens.{screen}.widgets]]\n{body}\n\n");
}

/// The kit shell with the roster page (its list, ADD and REMOVE, the tabs) and the team page (the
/// eight buttons) as the extractor lists them, five operatives on offer, two on the roster
fn roster_shell() -> Shell {
    let mut s = kit_shell();
    let mut t = String::from("[screens.planning_roster]\noverlay = true\n[screens.planning_team]\noverlay = true\n");
    for screen in ["planning_roster", "planning_team"] {
        // The foot's first three buttons: the page's generic art, not shown on these pages
        for (id, x) in [(2, 72), (3, 112), (4, 152)] {
            add_widget(&mut t, screen, &format!("kind = \"button\"\nid = {id}\nx = {x}\ny = 435\nw = 30\nh = 30\nbitmap = \"pmw_default_btn\""));
        }
        for id in [0, 1] {
            let key = format!("{}_{}", if screen == "planning_roster" { "PMRW" } else { "PMTW" }, ["LEFT", "RIGHT"][id]);
            add_widget(&mut t, screen, &format!("kind = \"button\"\nid = {id}\nx = {}\ny = 427\nw = 20\nh = 20\nhelp_key = \"{key}\"", 206 + 190 * id));
        }
        for (id, x) in [(5, 472), (6, 512), (7, 552)] {
            add_widget(&mut t, screen, &format!("kind = \"button\"\nid = {id}\nx = {x}\ny = 435\nw = 30\nh = 30"));
        }
        add_widget(&mut t, screen, "kind = \"label\"\nid = -1\nx = 248\ny = 430\nw = 145\nh = 22\nfont = \"IMPACT14_A\"");
    }
    for id in [11, 12] {
        add_widget(&mut t, "planning_roster", &format!("kind = \"text_button\"\nid = {id}\nx = 25\ny = 146\nw = 154\nh = 17"));
    }
    for (id, x) in [(13, 356), (14, 439), (15, 522)] {
        add_widget(&mut t, "planning_roster", &format!("kind = \"text_button\"\nid = {id}\nx = {x}\ny = 193\nw = 77\nh = 22\nbutton_type = 1"));
    }
    add_widget(&mut t, "planning_roster", "kind = \"list\"\nid = 24\nx = 25\ny = 181\nw = 154\nh = 204\nlist_highlight = \"hl\"\nlist_highlight_args = [5, 0, 0]\nlist_text_inset = [7, 2]\nlist_area = [126, 204]");
    for (id, x, y) in [(11, 216, 46), (12, 433, 46), (13, 216, 225), (14, 433, 225), (15, 314, 46), (16, 531, 46), (17, 314, 225), (18, 531, 225)] {
        add_widget(&mut t, "planning_team", &format!("kind = \"text_button\"\nid = {id}\nx = {x}\ny = {y}\nw = 56\nh = 17"));
    }
    s.menus.screens.extend(Menus::parse(&t).unwrap().screens);
    let op = |name: &str, actor: &str, specialty: &str| roster_page::Operative { name: name.into(), actor: actor.into(), face: format!("{}m.bmp", actor.trim_end_matches(".act").to_lowercase()), specialty: specialty.into(), ..Default::default() };
    let _ = s.roster_ops.set(vec![op("Arnavisca, Santiago", "Arnavisc.act", "Assault"), op("Burke, Andrew", "Burke.act", "Assault"), op("Chavez, Domingo", "Chavez.act", "Assault"), op("Beckenbauer, Lars", "Beckenba.act", "Demolitions"), op("Novikov, Arkadi", "Novikov.act", "Sniper")]);
    for (k, v) in [("PMRW_ASSAULT", "ASSAULT"), ("PMRW_SNIPER", "SNIPER"), ("PMRW_RECON", "RECON"), ("PMRW_DEMOLITIONS", "DEMOLITIONS"), ("PMRW_ELECTRONICS", "ELECTRONICS")] {
        s.tables.strings.insert(k.into(), v.into());
    }
    s.goto("planning_roster");
    s
}

fn plan_of(s: &Shell) -> &crate::plan::Plan {
    &s.planner.as_ref().unwrap().plan
}

fn names(s: &Shell) -> Vec<String> {
    plan_of(s).members.iter().map(|m| m.name.clone()).collect()
}

/// The page's own button by id, with the focus on it
fn focus_id(s: &mut Shell, id: i64) {
    s.focus = s.widgets().iter().position(|w| w.id == id && w.kind.is_button());
    assert!(s.focus.is_some(), "no button {id}");
}

fn widget_id(s: &Shell, id: i64) -> Widget {
    s.widgets().iter().find(|w| w.id == id).unwrap().clone()
}

// The roster list shows all five headings, each operative under his speciality, the operatives on
// the roster starred
#[test]
fn the_roster_list_groups_by_specialty_and_stars_the_roster() {
    let s = roster_shell();
    let at = s.widgets().iter().position(|w| w.id == 24).unwrap();
    assert_eq!(s.list_rows(at), ["ASSAULT", "Arnavisca, Santiago", "Burke, Andrew*", "Chavez, Domingo*", "SNIPER", "Novikov, Arkadi", "RECON", "DEMOLITIONS", "Beckenbauer, Lars", "ELECTRONICS"]);
}

// ADD is on a list row and REMOVE on a portrait tile, in one place: picking a row shows ADD, picking a
// tile REMOVE. ADD puts the row's operative on the plan's roster (the kit page's rows show him) and
// the list's pick goes to the next row; REMOVE takes the tile's member off.
#[test]
fn add_and_remove_change_the_plans_members_and_the_kit_pages_rows() {
    let mut s = roster_shell();
    let at = s.widgets().iter().position(|w| w.id == 24).unwrap();
    // Novikov's line (the sixth): the page offers ADD, not REMOVE
    click(&mut s, [60.0, 181.0 + 2.0 + 17.0 * 5.0 + 4.0]);
    assert_eq!(s.roster_sel, 4);
    assert!(s.visible(&widget_id(&s, 11)));
    assert!(!s.visible(&widget_id(&s, 12)));
    press_id(&mut s, 11);
    assert_eq!(names(&s), ["Chavez, Domingo", "Burke, Andrew", "Novikov, Arkadi"]);
    let m = plan_of(&s).members.last().unwrap();
    assert_eq!((m.actor.as_str(), m.team, m.weapons[0].as_str(), m.rating.as_str()), ("Novikov.act", -1, "none.wpn", "4"));
    // The pick moved on, over the headings: Beckenbauer
    assert_eq!(s.roster_sel, 3);
    // The kit page shows him
    let rows = kit_page::roster(plan_of(&s), s.kit_catalogue(), &s.tables);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2].name, "Novikov, Arkadi");
    assert_eq!(s.list_rows(at)[5], "Novikov, Arkadi*");
    // A tile picked (the third): REMOVE takes the place of ADD, and takes him off
    click(&mut s, [roster_page::tile_rect(2)[0] + 5.0, roster_page::tile_rect(2)[1] + 5.0]);
    assert_eq!(s.roster_sel, 4);
    assert!(!s.visible(&widget_id(&s, 11)));
    assert!(s.visible(&widget_id(&s, 12)));
    press_id(&mut s, 12);
    assert_eq!(names(&s), ["Chavez, Domingo", "Burke, Andrew"]);
    // His row is addable again and the page is back to ADD
    assert!(s.visible(&widget_id(&s, 11)));
    assert!(!s.visible(&widget_id(&s, 12)));
    assert_eq!(s.list_rows(at)[5], "Novikov, Arkadi");
}

// ADD is dimmed for an operative who is incapacitated or dead, for one already added, and for one the
// mission bars; a wounded one can be added
#[test]
fn add_is_dimmed_for_the_dead_the_added_and_the_barred() {
    let mut s = roster_shell();
    s.roster_sel = 4;
    assert!(!s.disabled(&widget_id(&s, 11)));
    // As after a pick in the list (ADD is lit as the page opens)
    s.roster_add_lit = false;
    for (health, barred, dim) in [(1, false, false), (2, false, true), (3, false, true), (0, true, true)] {
        let o = &mut s.roster_ops.get_mut().unwrap()[4];
        (o.health, o.barred) = (health, barred);
        assert_eq!(s.disabled(&widget_id(&s, 11)), dim, "health {health} barred {barred}");
    }
    // The rows are drawn in the state's colour: dead in red, the barred in the added colour
    (s.roster_ops.get_mut().unwrap()[4].barred, s.roster_ops.get_mut().unwrap()[4].health) = (false, 3);
    s.tables.colours.insert("RSC_PMR_HEALTH_DEAD".into(), [248, 0, 0]);
    s.tables.colours.insert("RSC_PMR_HEALTH_HEALTHY_DISABLED".into(), [130, 110, 30]);
    let list = s.widgets().iter().position(|w| w.id == 24).unwrap();
    assert_eq!(s.roster_row_colour(list, 5, false), Some([248, 0, 0]));
    assert_eq!(s.roster_row_colour(list, 2, false), Some([130, 110, 30]), "Burke is on the roster: the health colour's dim one");
    // Already on the roster (Burke): dimmed too
    s.roster_sel = 1;
    assert!(s.disabled(&widget_id(&s, 11)));
}

// A reserve's speciality is one row, and he can be added again: each copy named and rated for itself
#[test]
fn a_reserve_is_one_row_added_again_for_each_copy() {
    let mut s = roster_shell();
    let mut ops = s.roster_ops.take().unwrap();
    ops.push(roster_page::Operative { name: "RESERVE SNIPER".into(), actor: "RsrvSnip.rsv".into(), face: "Reservem.bmp".into(), specialty: "Sniper".into(), reserve: true, ..Default::default() });
    let _ = s.roster_ops.set(ops);
    let at = s.widgets().iter().position(|w| w.id == 24).unwrap();
    assert_eq!(s.list_rows(at)[5..7], ["Novikov, Arkadi", "RESERVE SNIPER"]);
    s.roster_sel = 5;
    s.roster_add();
    s.roster_sel = 5;
    s.roster_add();
    assert_eq!(plan_of(&s).members.iter().rev().take(2).map(|m| (m.name.as_str(), m.rating.as_str())).collect::<Vec<_>>(), [("SNIPER2, RESERVE", "6"), ("SNIPER1, RESERVE", "5")]);
    // His row stays addable and the pick stays on it; no star
    assert_eq!((s.roster_sel, s.list_rows(at)[6].as_str()), (5, "RESERVE SNIPER"));
    assert!(!s.disabled(&widget_id(&s, 11)));
}

// A campaign mission offers who its file lets: names added, `_ALL_`, names removed
#[test]
fn a_campaign_missions_file_decides_who_the_list_offers() {
    let mut s = roster_shell();
    s.roster_mods = Some(roster_page::Modifiers { only_went: false, not_went: false, add: vec![], remove: vec!["Novikov, Arkadi".into()], weeks: 0 });
    let ops = s.roster_ops.get_mut().unwrap();
    roster_page::reset_state(ops);
    roster_page::apply_modifiers(ops, s.roster_mods.as_ref().unwrap());
    let at = s.widgets().iter().position(|w| w.id == 24).unwrap();
    assert!(!s.list_rows(at).contains(&"Novikov, Arkadi".to_string()));
    assert_eq!(s.list_rows(at).len(), 9);
}

// A full roster (eight) takes no more: ADD is dimmed
#[test]
fn a_full_roster_takes_no_more() {
    let mut s = roster_shell();
    let m = plan_of(&s).members[0].clone();
    s.planner.as_mut().unwrap().plan.members = (0..8).map(|k| crate::plan::Member { id: format!("TeamMember{k}"), name: format!("Other{k}, X"), actor: format!("o{k}.act"), ..m.clone() }).collect();
    s.roster_sel = 4;
    // Not dimmed: ADD finds no free place and does nothing
    assert!(!s.disabled(&widget_id(&s, 11)));
    s.roster_add();
    assert_eq!(plan_of(&s).members.len(), 8);
}

// The tabs open one at a time
#[test]
fn the_roster_pages_tabs_are_one_open_at_a_time() {
    let mut s = roster_shell();
    assert_eq!(s.roster_tab, 0);
    press_id(&mut s, 14);
    assert_eq!(s.roster_tab, 1);
    assert!(s.toggled(&widget_id(&s, 14)));
    press_id(&mut s, 15);
    assert_eq!(s.roster_tab, 2);
    assert!(!s.toggled(&widget_id(&s, 14)));
}

/// The team page with three on the roster: two on blue, Chavez first, and one on no team
fn team_shell() -> Shell {
    let mut s = roster_shell();
    s.roster_sel = 4;
    s.roster_add();
    s.goto("planning_team");
    let plan = &mut s.planner.as_mut().unwrap().plan;
    // A plan that can be written and read back
    (plan.map, plan.dir, plan.mission) = ("cl01.map".into(), "cl01".into(), "CL01.MIS".into());
    for (k, (m, actor)) in plan.members.iter_mut().zip(["Chavez.act", "Burke.act", "Novikov.act"]).enumerate() {
        (m.id, m.actor, m.designation, m.rating, m.kind) = (format!("TeamMember{k}"), actor.into(), "[ No Designation ]".into(), "0".into(), "TEAM MEMBER".into());
        m.kit = "NONE".into();
        m.tail = vec!["0".into(); 3];
        (m.team, m.slot) = (-1, -1);
    }
    assert!(roster_page::add_to_team(plan, 0, 0));
    assert!(roster_page::add_to_team(plan, 1, 0));
    s
}

// A team's ADD takes the member picked in the left list (on no team) last into the team, and the list
// picks the next one on no team; with none picked there, it moves the member picked in another box
#[test]
fn a_teams_add_button_takes_the_left_pick_or_moves_the_boxs() {
    let mut s = team_shell();
    s.team_left = Some(2);
    // Novikov (on no team) to green (the third team, button 13): the list has no one left to pick
    press_id(&mut s, 13);
    assert_eq!(roster_page::team_members(plan_of(&s), 2), [2]);
    assert_eq!(s.team_left, None);
    // A member picked in blue's box goes to green: last there, and blue has Burke alone
    s.team_box = Some(0);
    press_id(&mut s, 13);
    assert_eq!(roster_page::team_members(plan_of(&s), 2), [2, 0]);
    assert_eq!(roster_page::team_members(plan_of(&s), 0), [1]);
    // His own team's ADD does nothing, and neither does a left pick who is on a team already
    press_id(&mut s, 13);
    assert_eq!(roster_page::team_members(plan_of(&s), 2), [2, 0]);
    s.team_left = Some(1);
    press_id(&mut s, 14);
    assert_eq!(roster_page::team_members(plan_of(&s), 3), Vec::<usize>::new());
    // None of the page's buttons is ever dimmed
    for id in 11..=18 {
        assert!(!s.disabled(&widget_id(&s, id)), "{id}");
    }
}

// PROMOTE moves the member picked in the team's box up one place; the first has none above
#[test]
fn promote_moves_the_picked_member_up_one_place_and_the_plans_order_says_so() {
    let mut s = team_shell();
    assert_eq!(roster_page::team_members(plan_of(&s), 0), [0, 1]);
    s.team_box = Some(1);
    // Another team's PROMOTE does nothing; blue's swaps him with the one above
    press_id(&mut s, 16);
    assert_eq!(roster_page::team_members(plan_of(&s), 0), [0, 1]);
    press_id(&mut s, 15);
    assert_eq!(roster_page::team_members(plan_of(&s), 0), [1, 0]);
    // The plan's own rule, from the slots now in it
    let refs: Vec<&crate::plan::Member> = plan_of(&s).members.iter().take(2).collect();
    assert_eq!(crate::plan::team_order(&refs), [1, 0]);
    // The leader promoted: nothing happens
    press_id(&mut s, 15);
    assert_eq!(roster_page::team_members(plan_of(&s), 0), [1, 0]);
}

/// A blocked next arrow opens the page's status prompt in the prompt window, with OK alone (as
/// the original's ATTENTION window), and OK closes it on the same page
fn assert_status_prompt(s: &mut Shell, page: &str, key: &str) {
    assert_eq!((s.active(), s.screen.as_str()), ("prompt", page));
    let texts = texts_of(s);
    assert!(texts.contains("YNND_OK") && !texts.contains("YNND_NO") && texts.contains(key), "{texts}");
    assert!(s.message.is_none());
    s.enter();
    assert_eq!(s.active(), page);
}

// The roster page's next works with an operative on the roster; the team page's once every member is
// on a team; else the page's status prompt opens, and the arrow is red. Back is never checked.
#[test]
fn the_next_arrow_is_blocked_by_the_pages_status() {
    let mut s = roster_shell();
    let arrow = Widget { bitmap: Some("pmw_plan_rightarrow_g".into()), ..widget_id(&s, 1) };
    assert_eq!(s.plan_arrow_art(&arrow), None);
    s.planner.as_mut().unwrap().plan.members.clear();
    assert_eq!(s.plan_arrow_art(&arrow).as_deref(), Some("pmw_plan_rightarrow_r"));
    press_id(&mut s, 1);
    assert_status_prompt(&mut s, "planning_roster", "PMRW_STATUS_PROMPT");
    // Back goes on
    press_id(&mut s, 0);
    assert_eq!(s.screen, PLANNING_PAGES[1]);
    // The team page: Novikov is on no team
    let mut s = team_shell();
    assert_eq!(s.plan_arrow_art(&arrow).as_deref(), Some("pmw_plan_rightarrow_r"));
    press_id(&mut s, 1);
    assert_status_prompt(&mut s, "planning_team", "PMTW_STATUS_PROMPT");
    s.team_left = Some(2);
    press_id(&mut s, 11);
    assert_eq!(s.plan_arrow_art(&arrow), None);
    press_id(&mut s, 1);
    assert_eq!(s.screen, "planning_plan");
}

// The foot's first three buttons are not drawn on the roster and team pages (where the kit page has
// its icons), and take no focus
#[test]
fn the_unused_foot_buttons_are_not_shown_on_these_pages() {
    for page in ["planning_roster", "planning_team"] {
        let mut s = team_shell();
        s.goto(page);
        for id in [2, 3, 4] {
            assert!(!s.visible(&widget_id(&s, id)), "{page} {id}");
        }
        assert!(s.visible(&widget_id(&s, 5)));
        let d = s.draw();
        assert!(!d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pmw_default_btn")));
    }
}

// Going to action writes the plan with the roster, teams and their order, which the game starts from
#[test]
fn the_milestone_plan_holds_the_roster_the_teams_and_the_leader() {
    let mut s = team_shell();
    s.team_box = Some(1);
    press_id(&mut s, 15);
    s.team_left = Some(2);
    press_id(&mut s, 14);
    let root = std::env::temp_dir().join(format!("rr-roster-milestone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    assert!(s.go_to_action(&root));
    let path = crate::plan::write::milestone_in(&root);
    let written = crate::plan::read(&path).unwrap();
    assert_eq!(written.members.iter().map(|m| (m.name.as_str(), m.team)).collect::<Vec<_>>(), [("Chavez, Domingo", 0), ("Burke, Andrew", 0), ("Novikov, Arkadi", 3)]);
    assert_eq!(roster_page::team_members(&written, 0), [1, 0]);
    assert!(written.teams.iter().any(|t| t.number == 3));
    let _ = std::fs::remove_dir_all(root);
}

/// Every place the focus can come to from where it is, by the four directions (the focus as a
/// widget's id or a target)
fn walk(s: &mut Shell) -> std::collections::HashSet<String> {
    let mut seen = std::collections::HashSet::new();
    let mut todo = vec![(s.focus, s.plan_focus)];
    let mut done = Vec::new();
    while let Some(state) = todo.pop() {
        if done.contains(&state) {
            continue;
        }
        done.push(state);
        for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            (s.focus, s.plan_focus) = state;
            s.nav(dir);
            if let Some(w) = s.focus.and_then(|f| s.widgets().get(f)) {
                seen.insert(format!("w{}", w.id));
            }
            if let Some(t) = s.plan_focus {
                seen.insert(format!("{t:?}"));
            }
            todo.push((s.focus, s.plan_focus));
        }
    }
    seen
}

// The pad and the arrow keys reach every button, tile, row and member of the roster page
#[test]
fn the_pad_reaches_every_control_of_the_roster_page() {
    let mut s = roster_shell();
    s.focus = None;
    s.plan_focus = None;
    s.nav(Dir::Down);
    let seen = walk(&mut s);
    for want in ["w24", "w0", "w1", "w11", "w13", "w14", "w15", "w5", "w6", "w7", "Tile(0)", "Tile(1)"] {
        assert!(seen.contains(want), "{want} not reached: {seen:?}");
    }
    // Confirm on the list's line adds him (as the button does), and the pick moves on
    s.focus = s.widgets().iter().position(|w| w.id == 24);
    s.plan_focus = None;
    s.roster_sel = 4;
    s.confirm();
    assert!(names(&s).contains(&"Novikov, Arkadi".to_string()));
    assert_eq!(s.roster_sel, 3);
    // A tile lit by the focus selects its operative
    s.focus = None;
    s.plan_focus = Some(roster_page::Target::Tile(1));
    s.roster_sel = 0;
    s.nav(Dir::Left);
    s.nav(Dir::Right);
    assert_eq!(s.roster_sel, 1, "the tile selects Burke");
}

// And every control of the team page: the buttons that can be used, the roster's rows and the members
#[test]
fn the_pad_reaches_every_control_of_the_team_page() {
    let mut s = team_shell();
    s.nav(Dir::Down);
    let seen = walk(&mut s);
    for want in ["w0", "w1", "Row(0)", "Row(2)", "Member(0)", "Member(1)"] {
        assert!(seen.contains(want), "{want} not reached: {seen:?}");
    }
    // The member picked in the box, PROMOTE focused: confirm promotes him
    s.team_box = Some(1);
    focus_id(&mut s, 15);
    s.confirm();
    assert_eq!(roster_page::team_members(plan_of(&s), 0), [1, 0]);
    // Back on a page opens the SELECTION window, as on the others
    s.back();
    assert!(s.choice.is_some() && s.screen == "planning_team");
}

// The pages draw the words and the portraits the plan has
#[test]
fn the_pages_draw_the_plans_members() {
    let mut s = team_shell();
    let d = s.draw();
    // The team page: the roster's three names on the left, and the two on blue in their box
    for name in ["Chavez, Domingo", "Burke, Andrew", "Novikov, Arkadi"] {
        assert!(has_text(&d, name), "{name}");
    }
    assert_eq!(d.iter().filter(|d| matches!(d, Draw::Text { text, .. } if text == "Chavez, Domingo")).count(), 2);
    assert!(has_text(&d, "PMTW_BLUE") && has_text(&d, "PMTW_TITLE") && has_text(&d, "PMTW_PROMOTE") && has_text(&d, "PMTW_ADD"));
    assert!(d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pmw_team_list_b")));
    // The roster page, with an operative who is not on it selected (Beckenbauer): ADD is the button
    s.goto("planning_roster");
    s.roster_sel = 3;
    let d = s.draw();
    assert!(has_text(&d, "PMRW_TITLE") && has_text(&d, "PMRW_ADD") && has_text(&d, "PMRW_STATS") && !has_text(&d, "PMRW_REMOVE"));
    // Tiles show the first letters of the roster's names
    assert!(has_text(&d, "Cha") && has_text(&d, "Bur"));
}

// `restore` can show the pages after an add, a team and a promote, for the proofs
#[test]
fn restore_can_add_and_promote_for_the_pages() {
    let mut s = roster_shell();
    s.restore("planning_roster:cl01_2:hard:4:0:add");
    assert!(names(&s).contains(&"Novikov, Arkadi".to_string()));
    let mut s = roster_shell();
    s.planner.as_mut().unwrap().plan.members[0].team = 0;
    s.planner.as_mut().unwrap().plan.members[1].team = 0;
    s.restore("planning_team:cl01_2:hard:1:1:promote");
    assert_eq!(roster_page::team_members(plan_of(&s), 0), [1, 0]);
    assert_eq!(s.screen, "planning_team");
}

// ---------------------------------------------------------------------------- execute, save and load

/// The EXECUTE page as the menus list it, its objectives box's area `area` high
fn execute_menu(area: i64) -> String {
    let mut t = String::from("[screens.planning_execute]\noverlay = true\n");
    let mut add = |body: String| add_widget(&mut t, "planning_execute", &body);
    for (bitmap, x, y) in [("pmw_exe_misheader", 25, 42), ("pmw_exe_misbase", 25, 386), ("pmw_exe_mislogo", 45, 153)] {
        add(format!("kind = \"bitmap\"\nid = -1\nx = {x}\ny = {y}\nbitmap = \"{bitmap}\""));
    }
    for (y, h) in [(65, 61), (128, 138), (268, 93), (363, 22)] {
        add(format!("kind = \"frame\"\nid = -1\nx = 25\ny = {y}\nw = 154\nh = {h}"));
    }
    add("kind = \"label\"\nid = -1\nx = 248\ny = 430\nw = 145\nh = 22\nfont = \"IMPACT14_A\"".into());
    add("kind = \"label\"\nid = -1\nx = 37\ny = 43\nw = 130\nh = 20\nfont = \"IMPACT14_A\"\nstyle_d8 = 4".into());
    for y in [68, 86, 104] {
        add(format!("kind = \"label\"\nid = -1\nx = 30\ny = {y}\nw = 138\nh = 16\nfont = \"OCRA14_A\"\nstyle_d8 = 12"));
    }
    for id in [0, 1] {
        add(format!("kind = \"button\"\nid = {id}\nx = {}\ny = 427\nw = 20\nh = 20", 206 + 191 * id));
    }
    add("kind = \"button\"\nid = 5\nx = 472\ny = 435\nw = 30\nh = 30".into());
    add("kind = \"text_button\"\nid = 11\nx = 30\ny = 367\nw = 13\nh = 13\nbitmap = \"opt_radio_btn\"\nframes = 4\ntype = 1\ntext_offset = [0, 1]".into());
    for (k, (x, y)) in [(216, 46), (433, 46), (216, 225), (433, 225)].into_iter().enumerate() {
        let colour = ["blue", "red", "green", "gold"][k];
        for (id, x, what) in [(12 + k, x, "gocodes"), (16 + k, x + 98, "waypoints")] {
            add(format!("kind = \"text_button\"\nid = {id}\nx = {x}\ny = {y}\nw = 56\nh = 17\nbitmap = \"pmw_team_{colour}_{what}_btn\"\nframes = 4\ntype = 0"));
        }
    }
    add(format!("kind = \"list\"\nid = 20\nx = 26\ny = 269\nw = 152\nh = 92\nlist_text_inset = [5, 5]\nlist_area = [121, {area}]\nlist_scrollbar_rect = [134, 1, 15, 90]\nlist_scroll_bitmaps = [\"up\", \"down\", \"thumb\"]"));
    t
}

/// The page before EXECUTE with a plan that can be written: Chavez (the player) and Burke on blue,
/// Novikov on red, each team with a few steps
fn execute_shell() -> (Shell, PathBuf) {
    let mut s = team_shell();
    let root = std::env::temp_dir().join(format!("rr-shell-execute-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&root);
    s.plan_root = Some(root.clone());
    let plan = &mut s.planner.as_mut().unwrap().plan;
    assert!(roster_page::add_to_team(plan, 2, 1));
    plan.members[0].avatar = true;
    plan.teams.clear();
    for (n, steps) in [(0u32, ["MoveTo 1 2 3 0", "WaitFor 0", "MoveTo 4 5 6 1", "MoveTo 7 8 9 0"].as_slice()), (1, ["MoveTo 1 2 3 0", "Defend 1 2 3 1", "GrenadeRoom Flashbang -1 1 2 3"].as_slice())] {
        let steps: Vec<String> = steps.iter().map(|l| l.to_string()).collect();
        let orders = steps.iter().map(|l| crate::plan::steps::parse_step(l)).collect();
        plan.teams.push(crate::plan::Team { number: n, starts: vec![([0.0; 3], 0)], steps, orders, has_plan: true });
    }
    s.menus.screens.insert("planning_execute".to_string(), Menus::parse(&execute_menu(82)).unwrap().screens.remove("planning_execute").unwrap());
    let mut t = String::from("[screens.planning_briefing]\noverlay = true\n");
    add_widget(&mut t, "planning_briefing", "kind = \"button\"\nid = 5\nx = 472\ny = 435\nw = 30\nh = 30");
    s.menus.screens.extend(Menus::parse(&t).unwrap().screens);
    s.goto("planning_execute");
    (s, root)
}

fn drawn_texts(s: &Shell) -> Vec<String> {
    s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, .. } => Some(text), _ => None }).collect()
}

// A team's two counts: its waypoints (the planner's points, flag 0, and the actions at them) and the
// go codes the waypoints hold (a WaitFor, or the action's own)
#[test]
fn a_teams_counts_are_its_waypoints_and_its_go_codes() {
    let (s, _) = execute_shell();
    let plan = &s.planner.as_ref().unwrap().plan;
    assert_eq!(plan_pages::counts(plan, 0), (1, 2));
    assert_eq!(plan_pages::counts(plan, 1), (1, 3));
    assert_eq!(plan_pages::counts(plan, 2), (0, 0));
    let texts = drawn_texts(&s);
    for want in ["PMEW_MISSION_DETAILS", "PMEW_OBJECTIVES", "PMEW_WATCH_MODE", "PMEW_TITLE"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    assert_eq!(plan_pages::player_team(plan), Some(0));
}

// The bar's three tool places on a page with no tools (the default button there): nothing drawn and
// nothing to focus, as the original leaves the bar's own dark squares
#[test]
fn a_planning_page_without_tools_leaves_the_bars_tool_places_empty() {
    let (mut s, _) = execute_shell();
    let mut t = String::from("[screens.planning_team]\noverlay = true\n");
    add_widget(&mut t, "planning_team", "kind = \"button\"\nid = 2\nx = 72\ny = 435\nbitmap = \"pmw_default_btn\"\nframes = 4");
    s.menus.screens.insert("planning_team".to_string(), Menus::parse(&t).unwrap().screens.remove("planning_team").unwrap());
    s.goto("planning_team");
    assert!(!s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pmw_default_btn")));
    assert!(!s.focusable().iter().any(|(i, _)| s.widgets()[*i].bitmap.as_deref() == Some("pmw_default_btn")));
}

// The team the player leads (BLUE here) has its quarter of the page framed three pixels deep in its
// colour, as the original's EXECUTE page shows; the other quarters are not
#[test]
fn the_lead_teams_quarter_is_framed_three_deep() {
    let (s, _) = execute_shell();
    let q = roster_page::quadrant(0);
    let d = s.draw();
    for k in 0..3 {
        let k = k as f32;
        let want = [q[0] + k, q[1] + k, q[2] - 2.0 * k, q[3] - 2.0 * k];
        assert!(d.iter().any(|d| matches!(d, Draw::Outline { rect, .. } if *rect == want)), "ring {k}");
    }
    let red = roster_page::quadrant(1);
    assert!(!d.iter().any(|d| matches!(d, Draw::Outline { rect, .. } if *rect == [red[0] + 1.0, red[1] + 1.0, red[2] - 2.0, red[3] - 2.0])));
}

// WATCH MODE ticked: the mission starts in the observer mode; unticked, it does not
#[test]
fn execute_with_watch_mode_ticked_starts_the_mission_observing() {
    let (mut s, root) = execute_shell();
    s.cvars.insert("prompt_execute".into(), Cvar::Bool(false));
    s.take_effects();
    press_id(&mut s, 1);
    let words = starts(&mut s).expect("to action");
    assert!(!words.iter().any(|w| w == "--observe"), "{words:?}");
    s.exec_watch = true;
    press_id(&mut s, 1);
    let words = starts(&mut s).expect("to action again");
    assert!(words.iter().any(|w| w == "--observe"), "{words:?}");
    let _ = std::fs::remove_dir_all(root);
}

// Going on from EXECUTE asks the question with its box; yes goes to action from the milestone
// plan; the box turns the question off for the next time; no stays on the page
#[test]
fn execute_asks_before_action_and_the_box_turns_the_question_off() {
    let (mut s, root) = execute_shell();
    s.take_effects();
    press_id(&mut s, 1);
    assert!(s.prompt.is_some() && starts(&mut s).is_none(), "the question first");
    assert!(texts_of(&s).contains("PMEW_CONTINUE_PROMPT") && texts_of(&s).contains("YNND_DISABLE"));
    // NO with the box ticked: nothing starts, the question is off
    let tick = s.prompt.as_ref().unwrap().widgets.iter().find(|w| w.optional.as_deref() == Some(NEVER_SHOW_BOX)).unwrap().id;
    s.activate_prompt(tick);
    s.activate_prompt(PROMPT_NO);
    assert!(s.prompt.is_none() && s.screen == "planning_execute");
    let effects = s.take_effects();
    assert!(effects.contains(&Effect::Cvar("prompt_execute 0".into())), "{effects:?}");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Start(_))));
    // Off: the arrow starts the mission at once, from the milestone plan
    press_id(&mut s, 1);
    let words = starts(&mut s).expect("no question, to action");
    assert_eq!(words[..2], ["--mission", "cl01_2"]);
    assert!(std::path::Path::new(&words[5]).is_file());
    // On again (as the setting is turned back on): YES goes on
    s.cvars.insert("prompt_execute".into(), Cvar::Bool(true));
    press_id(&mut s, 1);
    s.activate_prompt(PROMPT_YES);
    assert!(starts(&mut s).is_some());
    let _ = std::fs::remove_dir_all(root);
}

// Picking a team makes its first member the one the player leads: the milestone plan has him as
// the player; WATCH MODE is a box on the page
#[test]
fn a_picked_team_is_led_by_the_player_and_watch_mode_is_a_box() {
    let (mut s, root) = execute_shell();
    // The red box (the second team): its middle
    let r = roster_page::quadrant(1);
    s.pointer_moved([r[0] + 30.0, r[1] + 40.0]);
    s.press();
    s.release();
    let plan = &s.planner.as_ref().unwrap().plan;
    assert_eq!(plan_pages::player_team(plan), Some(1));
    assert_eq!(plan.members.iter().filter(|m| m.avatar).count(), 1);
    assert!(plan.members[2].avatar);
    // WATCH MODE: ticked by a click on its row, and the box shows it
    assert!(!s.exec_watch);
    s.pointer_moved([60.0, 375.0]);
    s.press();
    s.release();
    assert!(s.exec_watch);
    // The pad: the focus on a team box and confirm picks it
    s.exec_watch = false;
    s.focus = None;
    s.exec_focus = Some(plan_pages::Part::Team(0));
    s.confirm();
    assert_eq!(plan_pages::player_team(&s.planner.as_ref().unwrap().plan), Some(0));
    let _ = std::fs::remove_dir_all(root);
}

/// The window's name box typed into
fn type_name(s: &mut Shell, name: &str) {
    name.chars().for_each(|c| s.typed(c));
}

/// The window opened on the current page with an empty box (the first row is picked on opening)
fn open_empty(s: &mut Shell) {
    s.open_plan_window();
    s.plan_win.as_mut().unwrap().name.clear();
}

// A name typed for a plan: ".pln" when it is shorter than 4 characters or does not end in exactly
// ".pln" (case counts); nothing for an empty name or one the file system cannot hold
#[test]
fn a_typed_name_gets_pln_as_the_original_adds_it() {
    let f = plan_pages::file_name;
    assert_eq!(f("a").as_deref(), Some("a.pln"));
    assert_eq!(f("pln").as_deref(), Some("pln.pln"));
    assert_eq!(f("abcd").as_deref(), Some("abcd.pln"));
    assert_eq!(f("my plan").as_deref(), Some("my plan.pln"));
    assert_eq!(f("x.pln").as_deref(), Some("x.pln"));
    assert_eq!(f(".pln").as_deref(), Some(".pln"));
    assert_eq!(f("A.PLN").as_deref(), Some("A.PLN.pln"));
    assert_eq!(f(""), None);
    assert_eq!(f("a/b"), None);
    assert_eq!(f("a\0b"), None);
}

// The list: only plans whose third header line is the mission's (capitals alike), never the
// multiplayer one, by name with upper and lower case alike, a name found twice listed twice, and
// every plan found: no cap on the files looked at, so the player's plans never drop off the list
#[test]
fn the_list_holds_every_one_of_the_missions_plans_by_name() {
    let root = std::env::temp_dir().join(format!("rr-shell-listing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (game, ours) = (root.join("game"), root.join("ours"));
    std::fs::create_dir_all(&game).unwrap();
    std::fs::create_dir_all(&ours).unwrap();
    let plan = |mission: &str| format!("a.map\nfolder\n{mission}\n0\n");
    std::fs::write(game.join("b.pln"), plan("cl01.mis")).unwrap();
    std::fs::write(game.join("C.PLN"), plan("CL01.MIS")).unwrap();
    std::fs::write(game.join("other.pln"), plan("cl02.mis")).unwrap();
    std::fs::write(game.join("multiplayer.pln"), plan("CL01.MIS")).unwrap();
    std::fs::write(game.join("notes.txt"), "no").unwrap();
    std::fs::write(ours.join("A.pln"), plan("Cl01.Mis")).unwrap();
    std::fs::write(ours.join("b.pln"), plan("CL01.MIS")).unwrap();
    let mut game_files: Vec<PathBuf> = std::fs::read_dir(&game).unwrap().map(|e| e.unwrap().path()).collect();
    game_files.sort();
    let listing = plan_pages::list_plans(&game_files, Some(&ours), "CL01.MIS");
    let names: Vec<&str> = listing.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["A.pln", "b.pln", "b.pln", "C.PLN"]);
    assert_eq!(listing.files.iter().filter(|f| f.ours).count(), 2);
    // Looked at: every .pln of both folders, listed or not, the multiplayer one too
    assert_eq!(listing.looked, 6);
    // 3000 of the game's own plans for other missions, named before ours: the player's are still listed
    let mut many = game_files.clone();
    for i in 0..3000 {
        let p = game.join(format!("0{i:04}.pln"));
        std::fs::write(&p, plan("cl09.mis")).unwrap();
        many.push(p);
    }
    for i in 0..300 {
        std::fs::write(ours.join(format!("p{i:03}.pln")), plan("CL01.MIS")).unwrap();
    }
    let big = plan_pages::list_plans(&many, Some(&ours), "CL01.MIS");
    assert_eq!(big.looked, 3306);
    assert_eq!(big.files.len(), 304);
    assert!(big.files.iter().any(|f| f.name == "p299.pln"));
    let _ = std::fs::remove_dir_all(root);
}

// The setting `map_plans`: after the mission's own, the plans of the same map made for other kinds of mission
#[test]
fn the_window_lists_the_same_maps_other_plans_after_the_missions_own() {
    let dir = tempfile::tempdir().unwrap();
    let plan = |map: &str, mission: &str| format!("{map}\nfolder\n{mission}\n0\n");
    for (name, map, mission) in [("z.pln", "a.map", "CL01.mis"), ("b.pln", "A.map", "CL01_THT.tht"), ("a.pln", "a.map", "CL01_HRC.hrc"), ("other.pln", "c.map", "CL01_HRC.hrc"), ("twin.pln", "a.map", "CL02.mis")] {
        std::fs::write(dir.path().join(name), plan(map, mission)).unwrap();
    }
    let mut game: Vec<PathBuf> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().path()).collect();
    game.sort();
    let names = |l: plan_pages::Listing| l.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(plan_pages::list_plans_with(&game, None, "CL01.MIS", Some(("a.map", "folder")))), ["z.pln", "a.pln", "b.pln"]);
    assert_eq!(names(plan_pages::list_plans_with(&game, None, "CL01.MIS", None)), ["z.pln"]);
}

// A plan of another kind of mission loaded in the window becomes this mission's: saved, it is listed for it
#[test]
fn a_loaded_plan_of_another_kind_takes_this_missions_line() {
    let (mut s, root) = execute_shell();
    let own = s.planner.as_ref().unwrap().plan.clone();
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("other-kind.pln");
    let text = format!("{}\n{}\nCL99_HRC.hrc\n0\nCL99_HRC.hrc\n0\n", own.map, own.dir);
    std::fs::write(&file, text).unwrap();
    s.load_plan_file(&file);
    assert_eq!(s.planner.as_ref().unwrap().plan.mission, own.mission);
    let _ = std::fs::remove_dir_all(root);
}

// The buttons: LOAD and SAVE grey by the page (BRIEFING and INTEL only load), DELETE only when no
// file was found, and typing never changes them; a page that cannot save has a read-only box; the
// box takes every printable character up to 50
#[test]
fn the_windows_buttons_grey_by_page_and_the_box_takes_what_is_printable() {
    use plan_pages::Focus::{Delete, Load, Save};
    let (mut s, root) = execute_shell();
    open_empty(&mut s);
    let w = s.plan_win.clone().unwrap();
    assert!(w.can(Load) && w.can(Save) && !w.can(Delete), "nothing found: DELETE greyed");
    type_name(&mut s, "a/b\\c:d*e?f <g>|");
    assert_eq!(s.plan_win.as_ref().unwrap().name, "a/b\\c:d*e?f <g>|", "no file-name filtering");
    assert!(!s.plan_win.as_ref().unwrap().can(Delete), "typing never re-greys");
    type_name(&mut s, &"z".repeat(80));
    assert_eq!(s.plan_win.as_ref().unwrap().name.chars().count(), 50);
    s.typed('\n');
    s.typed('\t');
    assert_eq!(s.plan_win.as_ref().unwrap().name.chars().count(), 50);
    s.back();
    // BRIEFING: load only, and the box is read-only
    s.goto("planning_briefing");
    press_id(&mut s, 5);
    let w = s.plan_win.clone().unwrap();
    assert!(w.can(Load) && !w.can(Save) && !w.save_ok);
    type_name(&mut s, "x");
    assert_eq!(s.plan_win.as_ref().unwrap().name, w.name, "read-only");
    // A file found: DELETE lit
    let dir = root.join("plan");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("elsewhere.pln"), "m.map\nf\nOTHER.MIS\n0\n").unwrap();
    s.back();
    s.open_plan_window();
    let w = s.plan_win.clone().unwrap();
    assert!(w.files.is_empty() && w.looked == 1 && w.can(Delete), "a file was looked at, though none is listed");
    let _ = std::fs::remove_dir_all(root);
}

// Enter presses LOAD or SAVE only when the page allows that one action; both allowed: nothing.
// Escape is CLOSE
#[test]
fn enter_does_the_one_action_a_page_allows_and_escape_closes() {
    let (mut s, root) = execute_shell();
    open_empty(&mut s);
    assert_eq!(s.plan_win.as_ref().unwrap().enter_does(), None);
    type_name(&mut s, "both");
    s.confirm();
    assert!(s.plan_win.is_some() && !root.join("plan").join("both.pln").exists(), "both allowed: Enter does nothing");
    s.back();
    assert!(s.plan_win.is_none());
    s.goto("planning_briefing");
    press_id(&mut s, 5);
    assert_eq!(s.plan_win.as_ref().unwrap().enter_does(), Some(plan_pages::Focus::Load));
    let _ = std::fs::remove_dir_all(root);
}

// SAVE: ".pln" added, onto an existing name silently, closing the window and staying on EXECUTE; a
// name the file system cannot hold writes nothing and does not crash
#[test]
fn save_overwrites_silently_closes_and_stays_on_the_page() {
    let (mut s, root) = execute_shell();
    let file = root.join("plan").join("my plan.pln");
    open_empty(&mut s);
    type_name(&mut s, "my plan");
    s.plan_win_activate(plan_pages::Focus::Save);
    assert!(s.plan_win.is_none() && s.screen == "planning_execute");
    assert_eq!(crate::plan::read(&file).unwrap().members.len(), 3);
    // Over it with another plan: no question, the file is the new one
    s.planner.as_mut().unwrap().plan.members.truncate(1);
    open_empty(&mut s);
    type_name(&mut s, "my plan.pln");
    s.plan_win_activate(plan_pages::Focus::Save);
    assert!(s.prompt.is_none() && s.plan_win.is_none() && s.message.is_none());
    assert_eq!(crate::plan::read(&file).unwrap().members.len(), 1);
    // Upper case is not ".pln"
    open_empty(&mut s);
    type_name(&mut s, "A.PLN");
    s.plan_win_activate(plan_pages::Focus::Save);
    assert!(root.join("plan").join("A.PLN.pln").is_file());
    // A name with a path in it: nothing written, the window closed, no crash
    open_empty(&mut s);
    type_name(&mut s, "sub/dir");
    s.plan_win_activate(plan_pages::Focus::Save);
    assert!(s.plan_win.is_none() && !root.join("plan").join("sub").exists());
    assert_eq!(std::fs::read_dir(root.join("plan")).unwrap().count(), 2);
    let _ = std::fs::remove_dir_all(root);
}

// With `plan_names` the window knows the plan being worked on: it opens on its name, SAVE writes it with no
// question and keeps its last version, and another plan's name is asked about
#[test]
fn with_plan_names_the_window_opens_on_the_plan_worked_on_and_asks_before_another() {
    use plan_pages::Focus::Save;
    let (mut s, root) = execute_shell();
    s.plan_names = Some(true);
    let men = |name: &str| crate::plan::read(&root.join("plan").join(name)).unwrap().members.len();
    s.open_plan_window();
    let ready = s.plan_win.as_ref().unwrap().name.clone();
    assert!(ready.starts_with("Embassy ") && ready.ends_with(" 1.pln") && ready.chars().count() <= plan_pages::NAME_MAX, "{ready}");
    s.plan_win_activate(Save);
    assert_eq!(men(&ready), 3);
    open_empty(&mut s);
    type_name(&mut s, "abc");
    s.plan_win_activate(Save);
    // The plan worked on is the one last saved, its row lit
    s.planner.as_mut().unwrap().plan.members.truncate(1);
    s.open_plan_window();
    let w = s.plan_win.clone().unwrap();
    assert_eq!((w.name.as_str(), w.selected.map(|k| w.files[k].name.as_str())), ("abc.pln", Some("abc.pln")));
    s.plan_win_activate(Save);
    assert!(s.prompt.is_none() && s.plan_win.is_none());
    assert_eq!(men("abc.pln"), 1);
    assert_eq!(crate::plan::read(&crate::launcher::launch_plan::backup_of(&root, "abc")).unwrap().members.len(), 3);
    // Another plan's name: NO leaves the window as it was, YES writes over it
    open_empty(&mut s);
    type_name(&mut s, &ready);
    s.plan_win_activate(Save);
    assert!(s.prompt.is_some() && texts_of(&s).contains("Replace Embassy"), "{}", texts_of(&s));
    s.activate_prompt(PROMPT_NO);
    assert_eq!((men(&ready), s.plan_win.as_ref().unwrap().name.as_str()), (3, ready.as_str()));
    s.plan_win_activate(Save);
    s.activate_prompt(PROMPT_YES);
    assert!(s.plan_win.is_none());
    assert_eq!(men(&ready), 1);
    let _ = std::fs::remove_dir_all(root);
}

// With `plan_names` X and Insert put the next free number in the box, and a plan loaded is the one worked on
#[test]
fn with_plan_names_a_loaded_plan_is_worked_on_and_x_gives_a_new_name() {
    use plan_pages::Focus::{Load, Save};
    let (mut s, root) = execute_shell();
    s.plan_names = Some(true);
    for name in ["Night 1", "Night 2", "Other"] {
        open_empty(&mut s);
        type_name(&mut s, name);
        s.plan_win_activate(Save);
    }
    open_empty(&mut s);
    type_name(&mut s, "Night 1");
    s.plan_win_activate(Load);
    s.open_plan_window();
    assert_eq!(s.plan_win.as_ref().unwrap().name, "Night 1.pln");
    assert!(s.plan_new_name());
    let w = s.plan_win.clone().unwrap();
    assert_eq!((w.name.as_str(), w.selected), ("Night 3.pln", None));
    // Another planning session starts with no plan of the player's
    s.back();
    s.planner = None;
    let (mission, difficulty) = ("nothing", crate::mission::Difficulty::Medium);
    s.enter_planning(mission, difficulty, None);
    assert_eq!(s.plan_worked, None);
    let _ = std::fs::remove_dir_all(root);
}

// LOAD replaces the plan every page shows, closes the window and goes to the ROSTER page; CLOSE
// closes only; the first listed row is picked on opening
#[test]
fn load_goes_to_the_roster_page_and_close_only_closes() {
    let (mut s, root) = execute_shell();
    open_empty(&mut s);
    type_name(&mut s, "first");
    s.plan_win_activate(plan_pages::Focus::Save);
    s.planner.as_mut().unwrap().plan.members.truncate(1);
    // Other mission's plan and the multiplayer plan are not listed
    let dir = root.join("plan");
    let text = crate::plan::write::plan_text(&s.planner.as_ref().unwrap().plan);
    std::fs::write(dir.join("elsewhere.pln"), text.replacen("CL01.MIS", "OTHER.MIS", 1)).unwrap();
    std::fs::write(dir.join("multiplayer.pln"), &text).unwrap();
    s.open_plan_window();
    let w = s.plan_win.clone().unwrap();
    assert_eq!(w.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["first.pln"]);
    assert_eq!((w.selected, w.name.as_str()), (Some(0), "first.pln"), "the first row is picked");
    s.plan_win_activate(plan_pages::Focus::Close);
    assert!(s.plan_win.is_none() && s.screen == "planning_execute");
    s.open_plan_window();
    let load = s.plan_win.as_ref().unwrap().button_rect(plan_pages::Focus::Load);
    s.pointer_moved([load[0] + 5.0, load[1] + 5.0]);
    s.press();
    s.release();
    assert!(s.plan_win.is_none());
    assert_eq!(s.screen, "planning_roster");
    assert_eq!(s.planner.as_ref().unwrap().plan.members.len(), 3);
    let _ = std::fs::remove_dir_all(root);
}

// DELETE asks in a separate window, stays open, removes the file in our folder and the picked row
// and picks the next; a plan that is not in our folder stays listed
#[test]
fn delete_asks_removes_only_ours_and_keeps_the_window_open() {
    let (mut s, root) = execute_shell();
    for name in ["one", "two", "three"] {
        open_empty(&mut s);
        type_name(&mut s, name);
        s.plan_win_activate(plan_pages::Focus::Save);
    }
    let dir = root.join("plan");
    s.open_plan_window();
    assert_eq!(s.plan_win.as_ref().unwrap().files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["one.pln", "three.pln", "two.pln"]);
    // No row picked, nothing named: DELETE does nothing
    s.plan_win.as_mut().unwrap().name.clear();
    s.plan_win_activate(plan_pages::Focus::Delete);
    assert!(s.prompt.is_none());
    s.plan_win.as_mut().unwrap().name = "one.pln".into();
    s.plan_win_activate(plan_pages::Focus::Delete);
    assert!(s.prompt.is_some() && texts_of(&s).contains("LSD_PROMPT"));
    s.activate_prompt(PROMPT_NO);
    assert!(dir.join("one.pln").is_file() && s.plan_win.is_some());
    s.plan_win_activate(plan_pages::Focus::Delete);
    s.activate_prompt(PROMPT_YES);
    assert!(!dir.join("one.pln").exists());
    let w = s.plan_win.clone().expect("stays open");
    assert_eq!(w.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["three.pln", "two.pln"]);
    assert_eq!((w.selected, w.name.as_str()), (Some(0), "three.pln"), "the next row is picked");
    // A row whose file is not in our folder (a default plan in the game's data) stays
    let w = s.plan_win.as_mut().unwrap();
    w.files.insert(0, plan_pages::PlanFile { name: "default.pln".into(), path: root.join("game").join("default.pln"), ours: false });
    (w.selected, w.name) = (Some(0), "default.pln".into());
    s.plan_win_activate(plan_pages::Focus::Delete);
    s.activate_prompt(PROMPT_YES);
    assert_eq!(s.plan_win.as_ref().unwrap().files.len(), 3);
    let _ = std::fs::remove_dir_all(root);
}

// The pad and the keys move through the window: down onto the list, then the buttons, back closes
#[test]
fn the_plan_window_is_usable_from_the_pad() {
    let (mut s, root) = execute_shell();
    open_empty(&mut s);
    type_name(&mut s, "pad");
    s.plan_win_activate(plan_pages::Focus::Save);
    s.open_plan_window();
    assert_eq!(s.plan_win.as_ref().unwrap().at, plan_pages::Focus::List);
    s.nav(Dir::Down);
    assert_eq!(s.plan_win.as_ref().unwrap().at, plan_pages::Focus::Load, "one row: down leaves the list");
    s.nav(Dir::Right);
    assert_eq!(s.plan_win.as_ref().unwrap().at, plan_pages::Focus::Save);
    s.nav(Dir::Left);
    s.confirm();
    assert!(s.plan_win.is_none(), "confirm on LOAD loads the picked row");
    s.open_plan_window();
    s.back();
    assert!(s.plan_win.is_none());
    let _ = std::fs::remove_dir_all(root);
}

// WATCH MODE ticked: the team buttons do nothing (and are not greyed); unticked, they work
#[test]
fn watch_mode_makes_the_team_buttons_do_nothing() {
    let (mut s, root) = execute_shell();
    s.exec_watch = true;
    s.exec_choose(plan_pages::Part::Team(1));
    assert_eq!(plan_pages::player_team(&s.planner.as_ref().unwrap().plan), Some(0));
    assert!(s.exec_watch, "the tick stays");
    s.exec_watch = false;
    s.exec_choose(plan_pages::Part::Team(1));
    assert_eq!(plan_pages::player_team(&s.planner.as_ref().unwrap().plan), Some(1));
    let _ = std::fs::remove_dir_all(root);
}

// The original keeps the WATCH MODE tick ticked when EXECUTE is shown again though the page has reset
// the team (a plain defect: the box said watch mode while it was off); here the tick clears with it
#[test]
fn showing_execute_again_clears_the_watch_tick() {
    let (mut s, root) = execute_shell();
    s.exec_watch = true;
    s.goto("planning_briefing");
    s.goto("planning_execute");
    assert!(!s.exec_watch, "the box matches the state: watch mode is off");
    let _ = std::fs::remove_dir_all(root);
}

// The main menu starting a mode deletes the milestone plan
#[test]
fn the_main_menu_starting_a_mode_deletes_the_milestone_plan() {
    let (s, root) = execute_shell();
    let path = crate::plan::write::milestone_in(&root);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "x").unwrap();
    s.forget_milestone();
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(root);
}

// Entering a mode from the main menu deletes the milestone plan, and our copy of it is kept first
#[test]
fn entering_custom_mission_deletes_mileston_and_keeps_our_copy() {
    let mut s = shell();
    let root = tempfile::tempdir().unwrap();
    s.plan_root = Some(root.path().to_path_buf());
    let path = crate::plan::write::milestone_in(root.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "the plan").unwrap();
    press_id(&mut s, 1);
    assert_eq!(s.screen, "custom_mission");
    assert!(!path.exists(), "the milestone plan is deleted");
    assert_eq!(std::fs::read_to_string(crate::plan::last_played::path(root.path())).unwrap(), "the plan");
}

// CAMPAIGN deletes it too, also in a build of the menus with no campaign screen
#[test]
fn entering_campaign_without_its_screen_deletes_mileston_and_keeps_our_copy() {
    let mut s = shell();
    assert!(s.menus.screen(campaign_ui::SCREEN).is_none());
    let root = tempfile::tempdir().unwrap();
    s.plan_root = Some(root.path().to_path_buf());
    let path = crate::plan::write::milestone_in(root.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "the plan").unwrap();
    press_id(&mut s, 0);
    assert!(!path.exists(), "the milestone plan is deleted");
    assert_eq!(std::fs::read_to_string(crate::plan::last_played::path(root.path())).unwrap(), "the plan");
}

// MULTIPLAYER deletes it too, though its screen is not built
#[test]
fn entering_multiplayer_deletes_mileston_and_keeps_our_copy() {
    let mut s = shell();
    let root = tempfile::tempdir().unwrap();
    s.plan_root = Some(root.path().to_path_buf());
    let path = crate::plan::write::milestone_in(root.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "the plan").unwrap();
    press_id(&mut s, 2);
    assert!(!path.exists(), "the milestone plan is deleted");
    assert_eq!(std::fs::read_to_string(crate::plan::last_played::path(root.path())).unwrap(), "the plan");
}

// Our copy never shows in the planning pages' plan window
#[test]
fn the_plan_window_never_lists_our_copy_of_the_plan_last_played() {
    let ours = tempfile::tempdir().unwrap();
    let plan = "CL01.MAP\nCL01\nCL01.MIS\n";
    std::fs::write(ours.path().join("mine.pln"), plan).unwrap();
    std::fs::write(ours.path().join(crate::plan::last_played::FILE), plan).unwrap();
    let listing = plan_pages::list_plans(&[], Some(ours.path()), "CL01.MIS");
    let names: Vec<&str> = listing.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["mine.pln"]);
}

// The sweeping lamp: rests on frame 6; a one in two chance starts a three second sweep from that
// end to the other; the other direction after it
#[test]
fn the_third_lamp_sweeps_over_three_seconds_from_the_end_it_rests_on() {
    use plan_pages::Lamp;
    let mut l = Lamp::default();
    assert_eq!(l.frame(), 6);
    l.paint(0.1, false);
    assert_eq!(l.frame(), 6, "no chance, no sweep");
    l.paint(0.0, true);
    assert_eq!(l.frame(), 6);
    let mut seen = vec![l.frame()];
    for _ in 0..32 {
        l.paint(0.1, false);
        seen.push(l.frame());
    }
    assert!(seen.windows(2).all(|w| w[1] <= w[0]), "backward: {seen:?}");
    assert_eq!(l.frame(), 0, "rests on frame 0 after the sweep");
    l.paint(0.0, true);
    for _ in 0..33 {
        l.paint(0.1, false);
    }
    assert_eq!(l.frame(), 6, "and back the other way");
}

// ---------------------------------------------------------------------------- briefing, intel, HQ's plan

const BRIEF_BRF: &str = "MSN_NAME_CL01\nMSN_LOCATION_CL01\nMSN_DATE_CL01\nMSN_TIME_CL01\n\n2\n\"video01.bmp\"\n\"video02.bmp\"\n\n\"cl01_HRC.hrc\"\n\n3\n\"\"\n\"mo.bmp\"\n\"mo.txt\"\n\"mo.wav\"\n\"\"\n\"na.bmp\"\n\"na.txt\"\n\"na.wav\"\n\"John Clark\"\n\"jc.bmp\"\n\"jc.txt\"\n\"jc.wav\"\n1\n\"recon.bmp\"\n3\n\"w1.bmp\"\n\"w2.bmp\"\n\"w3.bmp\"\n1\n\"forecast.bmp\"\n";
const BRIEF_INT: &str = "0\n1\nINTEL_CL01_O1 \"cl01_o1.txt\" \"cl01_o1.bmp\"\n0\n1\nINTEL_CL01_M1 \"cl01_m1.txt\" \"cl01_m1.bmp\"\n";
const BRIEF_COMMON: &str = "1\nINTEL_COMMON_P1 \"common_p1.txt\" \"common_p1.bmp\"\n1\nINTEL_COMMON_O1 \"common_o1.txt\" \"common_o1.bmp\"\n0\n0\n";

/// The shell with the BRIEFING and INTEL pages as the extractor lists them (the buttons, lists and
/// labels these pages are built from), a mission whose files are in a data folder of its own, and
/// HQ's plan (one operative on a team) as that mission's default plan
fn brief_shell() -> (Shell, PathBuf) {
    let mut s = shell();
    let dir = std::env::temp_dir().join(format!("rr-shell-brief-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["text/briefing/english", "text/intel/english", "shell/briefing", "shell/intel", "plan"] {
        std::fs::create_dir_all(dir.join("data").join(d)).unwrap();
    }
    let put = |rel: &str, text: &str| std::fs::write(dir.join("data").join(rel), text).unwrap();
    put("text/briefing/cl01_2.brf", BRIEF_BRF);
    put("text/briefing/english/mo.txt", "Operation Steel Wind\r\n\r\nEarlier this evening armed members of the terrorist organization seized control of the embassy in London.");
    put("text/briefing/english/na.txt", "Control speaks.");
    put("text/briefing/english/jc.txt", "John Clark speaks.");
    put("text/intel/cl01_2.int", BRIEF_INT);
    put("text/intel/common.int", BRIEF_COMMON);
    put("text/intel/english/cl01_o1.txt", "Free Europe is an organization.");
    put("text/intel/english/common_o1.txt", "Rainbow is a taskforce.");
    for n in ["video01", "video02", "recon", "w1", "w2", "w3", "forecast"] {
        put(&format!("shell/briefing/{n}.rsb"), "x");
    }
    for n in ["cl01_o1", "cl01_m1", "common_p1", "common_o1"] {
        put(&format!("shell/intel/{n}.rsb"), "x");
    }
    s.assets = Assets::new(DataPath::plain(&dir));
    let mut t = String::new();
    for screen in ["planning_briefing", "planning_intel", "planning_roster"] {
        t += &format!("[screens.{screen}]\noverlay = true\n");
        for id in [0, 1] {
            let key = format!("{}_{}", if screen == "planning_roster" { "PMRW" } else { "PMTW" }, ["LEFT", "RIGHT"][id]);
            add_widget(&mut t, screen, &format!("kind = \"button\"\nid = {id}\nx = {}\ny = 427\nw = 20\nh = 20\nhelp_key = \"{key}\"", 206 + 190 * id));
        }
        add_widget(&mut t, screen, "kind = \"label\"\nid = -1\nx = 248\ny = 430\nw = 145\nh = 22\nfont = \"IMPACT14_A\"");
    }
    for screen in ["planning_briefing", "planning_intel"] {
        add_widget(&mut t, screen, "kind = \"label\"\nid = -1\nx = 37\ny = 44\nw = 130\nh = 18\nfont = \"OCRA14_A\"");
        add_widget(&mut t, screen, "kind = \"list\"\nid = 16\nx = 186\ny = 43\nw = 218\nh = 69\nlist_text_inset = [5, 5]\nlist_area = [187, 59]\nlist_scrollbar_rect = [200, 1, 15, 67]\nlist_scroll_bitmaps = [\"up\", \"down\", \"thumb\"]");
        add_widget(&mut t, screen, "kind = \"list\"\nid = 17\nx = 186\ny = 298\nw = 428\nh = 91\nlist_text_inset = [5, 5]\nlist_area = [397, 81]\nlist_scrollbar_rect = [410, 1, 15, 89]\nlist_scroll_bitmaps = [\"up\", \"down\", \"thumb\"]");
    }
    add_widget(&mut t, "planning_briefing", "kind = \"text_button\"\nid = 11\nx = 36\ny = 299\nw = 130\nh = 18\nbutton_type = 1");
    for k in 0..4 {
        add_widget(&mut t, "planning_intel", &format!("kind = \"text_button\"\nid = {}\nx = 36\ny = {}\nw = 130\nh = 18\nbutton_type = 1", 11 + k, 74 + 20 * k));
    }
    add_widget(&mut t, "planning_intel", "kind = \"list\"\nid = 15\nx = 25\ny = 178\nw = 154\nh = 204\nlist_highlight = \"hl\"\nlist_text_inset = [14, 2]\nlist_area = [126, 204]\nlist_colours = [\"RSC_PMI_CATEGORIES_TEXT\", \"RSC_PMI_CATEGORIES_TEXT_HIGHLIGHTED\", \"RSC_PMI_CATEGORIES_TEXT\"]");
    s.menus.screens.extend(Menus::parse(&t).unwrap().screens);
    brief_pages::add_buttons(&mut s.menus);
    s.tables.colours.insert("RSC_PMI_CATEGORIES_TEXT_NEW".into(), [248, 192, 0]);
    // HQ's plan: one operative on a team, written to the file the mission names
    let mut plan = crate::plan::Plan::default();
    (plan.map, plan.dir, plan.mission) = ("cl01.map".into(), "cl01".into(), "CL01.MIS".into());
    let mut m = crate::plan::Member::default();
    (m.id, m.name, m.actor, m.designation, m.rating, m.kind) = ("TeamMember0".into(), "Chavez, Domingo".into(), "Chavez.act".into(), "[ No Designation ]".into(), "0".into(), "TEAM MEMBER".into());
    (m.kit, m.tail, m.team, m.slot) = ("NONE".into(), vec!["0".into(); 3], -1, -1);
    plan.members.push(m);
    assert!(roster_page::add_to_team(&mut plan, 0, 0));
    let hq = dir.join("data/plan/hq.pln");
    crate::plan::write::save(&plan, &hq).unwrap();
    let full = crate::plan::planner::Planner { mission: "cl01_2".into(), difficulty: crate::mission::Difficulty::Hard, plan, source: hq.clone() };
    s.planner = Some(full.blanked());
    s.hq_default = Some(hq);
    (s, dir)
}

fn voices(s: &mut Shell) -> Vec<Option<String>> {
    s.take_effects().into_iter().filter_map(|e| match e { Effect::Voice(v) => Some(v), _ => None }).collect()
}

// The first show of BRIEFING picks brief 1 (two or more briefs) and plays its voice; a click on a
// brief plays its voice and shows it; a click on the shown brief replays the voice and changes
// nothing else; leaving stops the voice; showing again keeps the brief and speaks no more
#[test]
fn briefing_shows_brief_one_first_and_each_choice_stops_and_plays_its_voice() {
    let (mut s, dir) = brief_shell();
    s.goto("planning_briefing");
    assert_eq!(s.brief.selected, 1);
    assert_eq!(voices(&mut s), [Some("english/na.wav".to_string())]);
    // The buttons: MISSION ORDERS, then the briefs' own words, or their roles'
    let t = texts_of(&s);
    for want in ["PMBW_MISSION_ORDERS", "PMBW_CONTROL", "John Clark"] {
        assert!(t.contains(want), "{want} in {t}");
    }
    assert_eq!(s.widgets().iter().filter(|w| w.kind == Kind::TextButton && s.visible(w)).count(), 3, "one button per brief");
    // The title over the portrait is the shown brief's role
    assert_eq!(drawn_texts(&s).iter().filter(|x| *x == "PMBW_CONTROL").count(), 2);
    // Brief 2: its own voice, its own text
    let at = s.widgets().iter().position(|w| w.id == 13).unwrap();
    s.activate(at);
    assert_eq!((s.brief.selected, voices(&mut s)), (2, vec![Some("english/jc.wav".to_string())]));
    assert!(s.text_rows(0).join(" ").contains("John Clark speaks."));
    // The shown brief again: the voice again, nothing else changes
    s.brief.text_top = 3;
    s.activate(at);
    assert_eq!((s.brief.selected, s.brief.text_top, voices(&mut s)), (2, 3, vec![Some("english/jc.wav".to_string())]));
    // Leaving stops the voice; back, the brief stays and nothing speaks
    s.goto("planning_intel");
    assert_eq!(voices(&mut s), [None]);
    s.goto("planning_briefing");
    assert_eq!((s.brief.selected, voices(&mut s)), (2, vec![]));
    let _ = std::fs::remove_dir_all(dir);
}

// The title over the portrait is the role word of the shown brief's place, even for a brief with a name of its own: John
// Clark's button keeps his name, the title says COMMANDER
#[test]
fn the_title_is_the_shown_briefs_role_word_by_place() {
    let (mut s, dir) = brief_shell();
    s.goto("planning_briefing");
    let at = s.widgets().iter().position(|w| w.id == 13).unwrap();
    s.activate(at);
    assert_eq!(s.brief.selected, 2);
    let t = drawn_texts(&s);
    assert_eq!(t.iter().filter(|x| *x == "PMBW_COMMANDER").count(), 1, "the title: {t:?}");
    assert_eq!(t.iter().filter(|x| *x == "John Clark").count(), 1, "the button alone: {t:?}");
    let _ = std::fs::remove_dir_all(dir);
}

// A mission with one brief starts on it
#[test]
fn a_mission_with_one_brief_starts_on_it() {
    let (mut s, dir) = brief_shell();
    s.brief_load();
    s.brief.brf.as_mut().unwrap().briefs.truncate(1);
    s.goto("planning_briefing");
    assert_eq!(s.brief.selected, 0);
    assert_eq!(voices(&mut s), [Some("english/mo.wav".to_string())]);
    assert_eq!(s.widgets().iter().filter(|w| w.kind == Kind::TextButton && s.visible(w)).count(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

// The details block (name without its first word, place, date and time, all capitals), the text
// with its line breaks kept, and the pictures stepping every five seconds from the second of the two,
// each fading in over a second
#[test]
fn briefing_draws_its_details_text_and_cycles_its_pictures() {
    let (mut s, dir) = brief_shell();
    s.tables.strings.insert("MSN_NAME_CL01".into(), "M01 Steel Wind".into());
    s.tables.strings.insert("MSN_LOCATION_CL01".into(), "London, UK".into());
    s.tables.strings.insert("MSN_DATE_CL01".into(), "02.07.00".into());
    s.tables.strings.insert("MSN_TIME_CL01".into(), "1700".into());
    s.goto("planning_briefing");
    let t = drawn_texts(&s);
    for want in ["STEEL WIND", "LONDON, UK", "02.07.00 1700"] {
        assert!(t.iter().any(|x| x == want), "{want} in {t:?}");
    }
    // Brief 0's text: a title, a gap, then the paragraph wrapped
    let at = s.widgets().iter().position(|w| w.id == 11).unwrap();
    s.activate(at);
    let rows = s.text_rows(0);
    assert_eq!((rows[0].as_str(), rows[1].as_str()), ("Operation Steel Wind", ""));
    assert!(rows.len() > 3);
    // Lists start at 1 and step before use: the first of the two mission pictures is the first shown...
    let v = &s.brief.views[0];
    assert_eq!(v.pics[0].cur.as_deref(), Some("video01"));
    assert_eq!(v.pics[1].cur.as_deref(), Some("recon"));
    // ...and with three weather maps the third first, then the first
    assert_eq!(v.pics[2].cur.as_deref(), Some("w3"));
    assert_eq!(v.pics[3].cur.as_deref(), Some("forecast"));
    s.tick(4.9);
    assert_eq!(s.brief.views[0].pics[0].cur.as_deref(), Some("video01"), "not yet");
    s.tick(0.2);
    let v = &s.brief.views[0];
    assert_eq!((v.pics[0].cur.as_deref(), v.pics[0].prev.as_deref()), (Some("video02"), Some("video01")));
    assert_eq!(v.pics[2].cur.as_deref(), Some("w1"));
    // The new picture is half in half a second, over the old one
    s.tick(0.5);
    let d = s.draw();
    let alpha = |name: &str| d.iter().find_map(|d| match d { Draw::Bitmap { name: n, alpha, .. } if n == name => Some(*alpha), _ => None });
    assert_eq!(alpha("video01"), Some(1.0));
    assert!((alpha("video02").unwrap() - 0.5).abs() < 0.01, "{:?}", alpha("video02"));
    let _ = std::fs::remove_dir_all(dir);
}

// A long text scrolls by rows with the wheel and shows its bar only then
#[test]
fn a_long_text_scrolls_and_shows_its_bar_only_then() {
    let (mut s, dir) = brief_shell();
    s.goto("planning_briefing");
    let has_bar = |s: &Shell| s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "thumb"));
    assert!(!has_bar(&s), "the short text needs none");
    s.brief.brf.as_mut().unwrap().briefs[1].text = "long.txt".into();
    let long: String = (0..30).map(|k| format!("line {k}\n")).collect();
    std::fs::write(dir.join("data/text/briefing/english/long.txt"), long).unwrap();
    assert!(has_bar(&s));
    s.pointer_moved([300.0, 340.0]);
    s.wheel(-1.0);
    assert_eq!(s.brief.text_top, 1);
    s.wheel(1.0);
    assert_eq!(s.brief.text_top, 0);
    // The pad's right stick: a row for each step of its travel, the pointer anywhere
    let row = crate::shell::brief_pages::STICK_ROW;
    s.pointer_moved([-1.0, -1.0]);
    s.stick_scroll(row * 0.6);
    assert_eq!(s.brief.text_top, 0);
    s.stick_scroll(row * 1.6);
    assert_eq!(s.brief.text_top, 2);
    s.stick_scroll(-row);
    assert_eq!(s.brief.text_top, 1);
    let _ = std::fs::remove_dir_all(dir);
}

// INTEL: the mission's entries then common.int's, a category with none greyed and inert, the
// mission's own rows in the "new" colour, the choice of an entry loading its text and picture, and
// the last category kept on return
#[test]
fn intel_lists_the_missions_entries_first_and_keeps_its_category() {
    let (mut s, dir) = brief_shell();
    s.tables.strings.insert("INTEL_CL01_O1".into(), "Free Europe".into());
    s.tables.strings.insert("INTEL_COMMON_O1".into(), "RAINBOW".into());
    s.goto("planning_intel");
    // PEOPLE first: common's one entry, picture and all
    assert_eq!((s.brief.cat, s.intel_rows()), (0, vec!["INTEL_COMMON_P1".to_string()]));
    assert_eq!(s.brief.views[1].pics[0].cur.as_deref(), Some("common_p1"));
    // NEWSWIRE has nothing: greyed, not focusable, and a click does nothing
    let news = s.widgets().iter().position(|w| w.id == 13).unwrap();
    assert!(s.disabled(&s.widgets()[news].clone()) && !s.focusable().iter().any(|(i, _)| *i == news));
    s.activate(news);
    assert_eq!(s.brief.cat, 0);
    // ORGANIZATIONS: the mission's own first, then common's
    let orgs = s.widgets().iter().position(|w| w.id == 12).unwrap();
    s.activate(orgs);
    assert_eq!(s.intel_rows(), ["Free Europe", "RAINBOW"]);
    let list = s.widgets().iter().position(|w| w.id == 15).unwrap();
    // The first entry is chosen and lit: no "new" colour on a lit row; the second is a common row
    assert_eq!(s.brief_row_colour(list, 0, true), None);
    assert_eq!(s.brief_row_colour(list, 1, false), None);
    s.pick_in_list(list, 1);
    assert_eq!(s.brief_row_colour(list, 0, false), Some([248, 192, 0]));
    assert!(s.text_rows(1).join(" ").contains("Rainbow is a taskforce."));
    assert_eq!(s.brief.views[1].pics[0].cur.as_deref(), Some("common_o1"));
    s.pick_in_list(list, 0);
    assert_eq!(s.brief.views[1].pics[0].cur.as_deref(), Some("cl01_o1"));
    assert_eq!(s.brief.views[1].pics[0].prev.as_deref(), Some("common_o1"), "fading in over the last");
    // Away and back: ORGANIZATIONS again, rebuilt on its first entry
    s.pick_in_list(list, 1);
    s.goto("planning_briefing");
    s.goto("planning_intel");
    assert_eq!((s.brief.cat, s.brief.entry), (1, 0));
    // INTEL has no mission picture cycle: its middle picture belongs to the entry
    s.tick(5.1);
    assert_eq!(s.brief.views[1].pics[0].cur.as_deref(), Some("cl01_o1"));
    let _ = std::fs::remove_dir_all(dir);
}

fn forward(s: &mut Shell) {
    let at = s.widgets().iter().position(|w| w.id == 1 && w.kind.is_button()).unwrap();
    s.focus = Some(at);
    s.confirm();
}

// Going on from INTEL asks about HQ's plan once; YES loads the mission's default plan as LOAD does and
// shows ROSTER with its operatives; the question does not come again in the session
#[test]
fn the_hq_plan_question_is_asked_once_and_yes_loads_the_plan() {
    let (mut s, dir) = brief_shell();
    assert!(s.planner.as_ref().unwrap().plan.members.is_empty(), "nothing of the plan before the answer");
    s.goto("planning_intel");
    forward(&mut s);
    assert_eq!(s.screen, "planning_intel", "the page waits for the answer");
    assert!(s.prompt.is_some() && texts_of(&s).contains("PMIW_CANCEL_PROMPT") && texts_of(&s).contains("YNND_DISABLE"));
    s.activate_prompt(PROMPT_YES);
    assert_eq!(s.screen, "planning_roster");
    assert_eq!(s.planner.as_ref().unwrap().plan.members.len(), 1);
    assert_eq!(s.planner.as_ref().unwrap().plan.members[0].team, 0);
    // Back to INTEL and forward again: no question
    s.goto("planning_intel");
    forward(&mut s);
    assert!(s.prompt.is_none() && s.screen == "planning_roster");
    let _ = std::fs::remove_dir_all(dir);
}

// A pad answers the question with nothing lit, as Return does: its confirm is the prompt's YES
#[test]
fn the_pads_confirm_answers_the_hq_question_with_nothing_lit() {
    let (mut s, dir) = brief_shell();
    s.goto("planning_intel");
    forward(&mut s);
    assert!(s.prompt.is_some() && s.focus.is_none());
    s.confirm();
    assert_eq!(s.screen, "planning_roster");
    assert_eq!(s.planner.as_ref().unwrap().plan.members.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

// NO loads nothing: ROSTER is empty and blocks forward until ADD
#[test]
fn no_to_hqs_plan_leaves_an_empty_roster_that_blocks_forward() {
    let (mut s, dir) = brief_shell();
    s.goto("planning_intel");
    forward(&mut s);
    s.activate_prompt(PROMPT_NO);
    assert_eq!(s.screen, "planning_roster");
    assert!(s.planner.as_ref().unwrap().plan.members.is_empty());
    assert!(s.planner.as_ref().unwrap().plan.teams.iter().all(|t| t.steps.is_empty()));
    forward(&mut s);
    assert_status_prompt(&mut s, "planning_roster", "PMRW_STATUS_PROMPT");
    let _ = std::fs::remove_dir_all(dir);
}

// The question's box turns it off (the setting is the original's PromptForDefaultPlan); off, there is
// no question and no plan
#[test]
fn the_hq_question_can_be_turned_off_and_then_loads_nothing() {
    let (mut s, dir) = brief_shell();
    s.goto("planning_intel");
    forward(&mut s);
    let tick = s.prompt.as_ref().unwrap().widgets.iter().find(|w| w.optional.as_deref() == Some(NEVER_SHOW_BOX)).unwrap().id;
    s.activate_prompt(tick);
    s.activate_prompt(PROMPT_NO);
    assert!(s.take_effects().contains(&Effect::Cvar("prompt_default_plan 0".into())));
    // A new session with the setting off: straight to ROSTER, nothing loaded
    let (mut s, dir2) = brief_shell();
    s.cvars.insert("prompt_default_plan".into(), Cvar::Bool(false));
    s.goto("planning_intel");
    forward(&mut s);
    assert!(s.prompt.is_none() && s.screen == "planning_roster");
    assert!(s.planner.as_ref().unwrap().plan.members.is_empty());
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(dir2);
}

// A mission that names no default plan goes straight on
#[test]
fn without_a_default_plan_there_is_no_question() {
    let (mut s, dir) = brief_shell();
    s.hq_default = None;
    s.goto("planning_intel");
    forward(&mut s);
    assert!(s.prompt.is_none() && s.screen == "planning_roster");
    let _ = std::fs::remove_dir_all(dir);
}

// A new planning session: pages built anew (brief 1 and its voice, the question again)
#[test]
fn a_new_planning_session_asks_again_and_starts_on_brief_one() {
    let (mut s, dir) = brief_shell();
    s.goto("planning_briefing");
    s.brief_select(2, false);
    s.goto("planning_intel");
    forward(&mut s);
    s.activate_prompt(PROMPT_NO);
    assert!(s.brief.hq_asked);
    s.brief = brief_pages::Pages::default();
    s.take_effects();
    s.goto("planning_briefing");
    assert_eq!((s.brief.selected, s.brief.hq_asked), (1, false));
    assert_eq!(voices(&mut s), [Some("english/na.wav".to_string())]);
    let _ = std::fs::remove_dir_all(dir);
}

// The plan blanked keeps what the level needs (its header and where the teams start) and nothing else
#[test]
fn a_blanked_planner_keeps_the_header_and_the_starts() {
    let (s, dir) = brief_shell();
    let mut full = crate::plan::planner::Planner::load("cl01_2", crate::mission::Difficulty::Hard, s.hq_default.as_ref().unwrap()).unwrap();
    full.plan.teams.push(crate::plan::Team { number: 3, starts: vec![([1.0, 2.0, 3.0], 0)], steps: vec!["MoveTo 1 2 3 0".into()], orders: vec![crate::plan::Step::MoveTo { at: [1.0; 3], flag: 0 }], has_plan: true });
    assert!(!full.plan.members.is_empty());
    let blank = full.clone().blanked();
    assert!(blank.plan.members.is_empty());
    assert_eq!((&blank.plan.map, &blank.plan.mission), (&full.plan.map, &full.plan.mission));
    let team = blank.plan.teams.iter().find(|t| t.number == 3).unwrap();
    assert_eq!(team.starts, vec![([1.0, 2.0, 3.0], 0)]);
    assert!(team.steps.is_empty() && team.orders.is_empty() && !team.has_plan);
    let _ = std::fs::remove_dir_all(dir);
}

// The objectives are the conditions whose goal type is a goal (primary or additional) and that have a
// description; none at all is NOT_GOAL
#[test]
fn objectives_are_the_conditions_that_are_goals_with_a_description() {
    let text = "HUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION VC_A\nGOAL_TYPE PRIMARY_GOAL\nRESULT SUCCESS\nHUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION VC_B\nRESULT NO_RESULT\nHUMAN_CLASS_CONDITION TERRORISTS\nDESCRIPTION VC_C\nGOAL_TYPE ADDITIONAL_GOAL\nRESULT NO_RESULT\nHUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION VC_D\nGOAL_TYPE NOT_GOAL\nRESULT FAILURE\n";
    let v = crate::objectives::VicCond::parse(text);
    let listed: Vec<&str> = v.conds.iter().filter(|c| c.listed).map(|c| c.description.as_str()).collect();
    assert_eq!(listed, ["VC_A", "VC_C"]);
    // The primary flag the game plays by is still the primary goals alone
    assert_eq!(v.conds.iter().filter(|c| c.primary).count(), 1);
}

// With the game's own files: CL01 hostage rescue at RECRUIT lists the one objective, as the
// original does (VicCond_CL01_HRCEasy.txt has the ambassador alone as a goal), CL02's two
#[test]
fn the_original_files_list_one_objective_for_cl01_at_recruit_and_two_for_cl02() {
    if !std::path::Path::new("data/mission/cl01_hrcEasy.mdf").exists() || !std::path::Path::new("data/text/briefing/cl01_hrc.brf").exists() {
        eprintln!("skipping: the game's data is not here");
        return;
    }
    let dp = DataPath::plain(std::path::Path::new("."));
    let assets = Assets::new(dp.clone());
    let tables = Tables::load(&dp);
    let said = |m: &str, d: crate::mission::Difficulty| debrief::objective_texts(&assets, &tables, m, d);
    assert_eq!(said("cl01_hrc", crate::mission::Difficulty::Easy), ["Rescue the ambassador"]);
    assert_eq!(said("cl02_hrc", crate::mission::Difficulty::Medium).len(), 2);
}

// With the game's own files and a fresh Shell, as RETRY PLAN starts one: BRIEFING with brief 1 and its
// voice, nothing of a plan, HQ's plan still to be asked
#[test]
fn retry_plan_opens_briefing_on_brief_one_with_no_plan_and_the_question_to_come() {
    if !std::path::Path::new("data/menus.toml").exists() || !std::path::Path::new("data/text/briefing/cl01_hrc.brf").exists() {
        eprintln!("skipping: the game's data is not here");
        return;
    }
    let Ok(mut s) = Shell::open(std::path::Path::new(".")) else { return };
    s.restore("planning_briefing:cl01_hrc:easy");
    assert_eq!(s.screen, "planning_briefing");
    let p = s.planner.as_ref().expect("the mission's planner");
    assert!(p.plan.members.is_empty() && p.plan.teams.iter().all(|t| t.steps.is_empty()));
    assert!(s.hq_default.is_some());
    assert_eq!((s.brief.selected, s.brief.hq_asked), (1, false));
    assert!(voices(&mut s).iter().any(|v| v.as_deref().is_some_and(|v| v.starts_with("english/") && v.to_lowercase().contains("cl01"))));
    // The page's own words from the original's files
    let t = drawn_texts(&s);
    assert!(t.iter().any(|x| x == "STEEL WIND"), "{t:?}");
}

/// The brief shell with what the pages draw from the toml besides their lists: the PDA's window, the
/// seven lights along the foot, and the two strips beside the boxes
fn brief_art_shell() -> (Shell, PathBuf) {
    let (mut s, dir) = brief_shell();
    let mut t = String::new();
    for screen in ["planning_briefing", "planning_intel"] {
        t += &format!("[screens.{screen}]\noverlay = true\n");
        add_widget(&mut t, screen, "kind = \"rect\"\nid = -1\nx = 20\ny = 37\nw = 599\nh = 382");
        add_widget(&mut t, screen, "kind = \"frame\"\nid = -1\nx = 384\ny = 42\nw = 20\nh = 70");
        add_widget(&mut t, screen, "kind = \"frame\"\nid = -1\nx = 594\ny = 297\nw = 20\nh = 92");
        for k in 0..7 {
            add_widget(&mut t, screen, &format!("kind = \"bitmap\"\nid = -1\nx = {}\ny = 454\nbitmap = \"pmw_screenlight\"\nframes = 4", 253 + 20 * k));
        }
    }
    for (name, screen) in Menus::parse(&t).unwrap().screens {
        s.menus.screens.get_mut(&name).unwrap().widgets.extend(screen.widgets);
    }
    (s, dir)
}

fn lights(s: &Shell) -> Vec<u32> {
    let mut v: Vec<(f32, u32)> = s.draw().into_iter().filter_map(|d| match d { Draw::Bitmap { name, frame, x, .. } if name == "pmw_screenlight" => Some((x, frame)), _ => None }).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.into_iter().map(|(_, f)| f).collect()
}

// The seven lights: the page's bright, the pages before it lit, the rest dark (b02, c01, d02)
#[test]
fn the_lights_show_which_page_it_is() {
    let (mut s, dir) = brief_art_shell();
    s.goto("planning_briefing");
    assert_eq!(lights(&s), [1, 2, 2, 2, 2, 2, 2]);
    s.goto("planning_intel");
    assert_eq!(lights(&s), [0, 1, 2, 2, 2, 2, 2]);
    let _ = std::fs::remove_dir_all(dir);
}

// The PDA's grid is under the pages; the strips beside the objectives and the text show only when the
// box scrolls; the help line is blank until the pointer or a key has moved
#[test]
fn the_pages_have_the_grid_and_their_strips_and_help_only_when_wanted() {
    let (mut s, dir) = brief_art_shell();
    s.goto("planning_briefing");
    let d = s.draw();
    assert!(d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pda_grid_blue")));
    let strip = |d: &[Draw], r: [f32; 4]| d.iter().any(|d| matches!(d, Draw::Outline { rect, .. } if *rect == r));
    assert!(!strip(&d, [384.0, 42.0, 20.0, 70.0]) && !strip(&d, [594.0, 297.0, 20.0, 92.0]));
    // A long text brings its strip
    s.brief.brf.as_mut().unwrap().briefs[1].text = "long.txt".into();
    let long: String = (0..30).map(|k| format!("line {k}\n")).collect();
    std::fs::write(s.assets.dp.roots[0].join("text/briefing/english/long.txt"), long).unwrap();
    assert!(strip(&s.draw(), [594.0, 297.0, 20.0, 92.0]));
    // The help line: none on the default focus; BRIEFING's left arrow says nothing even after a move
    s.focus = s.widgets().iter().position(|w| w.id == 0 && w.kind.is_button());
    assert!(!texts_of(&s).contains("PMBW_LEFT"));
    s.tip_by = Some(TipBy::Focus);
    assert!(!texts_of(&s).contains("PMBW_LEFT"));
    s.goto("planning_intel");
    s.tip_by = None;
    s.focus = s.widgets().iter().position(|w| w.id == 0 && w.kind.is_button());
    assert!(!texts_of(&s).contains("PMIW_LEFT"));
    s.tip_by = Some(TipBy::Focus);
    assert!(texts_of(&s).contains("PMIW_LEFT"));
    let _ = std::fs::remove_dir_all(dir);
}

// The brief buttons stand in rows of 20 from 219, MISSION ORDERS under them at 299
#[test]
fn the_brief_buttons_stand_in_the_originals_rows() {
    let (s, dir) = brief_shell();
    let ys: Vec<(i64, i32)> = s.menus.screen("planning_briefing").unwrap().widgets.iter().filter(|w| w.kind == Kind::TextButton).map(|w| (w.id, w.y)).collect();
    assert_eq!(ys, [(11, 299), (12, 219), (13, 239), (14, 259), (15, 279)]);
    let _ = std::fs::remove_dir_all(dir);
}

/// A shell on the planning page with a map of one square room (0..1000, level 1 at height 0), the
/// view over its middle, the delete buttons (68 X, 69 XX) and a team button; the plan has no steps
fn plan_edit_shell() -> Shell {
    plan_edit_shell_with(&[])
}

/// The same, with map control buttons (id, x) at y 10, 20 by 20, besides
fn plan_edit_shell_with(controls: &[(i64, i32)]) -> Shell {
    use crate::shell::plan_map::{MapInfo, PlanMap, Scene};
    use crate::map_view::{FloorPlan, RoomPlan};
    let mut s = shell();
    let mut t = String::from("[screens.planning_plan]\noverlay = true\ndefault_panel = \"orders\"\n");
    for (id, x) in [(68, 10), (69, 40), (12, 70), (13, 100)] {
        t += &format!("[[screens.planning_plan.widgets]]\nkind = \"button\"\nid = {id}\nx = {x}\ny = 10\nw = 20\nh = 20\npanel = \"all\"\n\n");
    }
    for (id, x) in controls {
        t += &format!("[[screens.planning_plan.widgets]]\nkind = \"button\"\nid = {id}\nx = {x}\ny = 10\nw = 20\nh = 20\npanel = \"map_controls\"\n\n");
    }
    s.menus.screens.extend(Menus::parse(&t).unwrap().screens);
    s.goto("planning_plan");
    s.message = None;
    let c = [[0.0, 0.0], [1000.0, 0.0], [1000.0, 1000.0], [0.0, 1000.0]];
    let p = |i: usize| [c[i][0], 0.0, c[i][1]];
    let floor = FloorPlan { level: 1.0, height: 0.0, walls: (0..4).map(|i| [c[i], c[(i + 1) % 4]]).collect(), tris: vec![[p(0), p(1), p(2)], [p(0), p(2), p(3)]], ..FloorPlan::default() };
    let scene = Scene::new(vec![RoomPlan { name: "a".into(), floors: vec![floor] }], &[(1.0, 0.0, vec!["a".to_string()])]);
    let mut map = PlanMap::new(&MapInfo { zoom: 3000.0, min: 200.0, max: 8000.0, rotation: 0.0, north: 0.0 }, scene);
    map.camera.target = [500.0, 0.0, 500.0];
    s.plan_map = Some(map);
    s.plan_map_tried = true;
    s.plan_router_tried = true;
    s.planner = Some(crate::plan::planner::Planner { mission: "cl01_2".into(), difficulty: crate::mission::Difficulty::Hard, plan: Default::default(), source: std::env::temp_dir().join("none.pln") });
    s
}

/// A way finder whose way between two points is their middle: one route point
struct Middle;

impl crate::plan::edit::Router for Middle {
    fn route(&mut self, a: [f32; 3], b: [f32; 3]) -> Option<Vec<[f32; 3]>> {
        Some(vec![[0, 1, 2].map(|i| (a[i] + b[i]) / 2.0)])
    }
}

/// No way leads anywhere
struct Walls;

impl crate::plan::edit::Router for Walls {
    fn route(&mut self, _: [f32; 3], _: [f32; 3]) -> Option<Vec<[f32; 3]>> {
        None
    }
}

/// The team's waypoints and route points as the page shows them, as (x, waypoint)
fn plan_points(s: &Shell, team: usize) -> Vec<(i32, bool)> {
    crate::shell::plan_map_ui::route_of(&s.planner.as_ref().unwrap().plan, team).points.iter().map(|(p, w)| (p[0].round() as i32, *w)).collect()
}

/// Click the map where the view is centred on (x, z)
fn click_at(s: &mut Shell, x: f32, z: f32) {
    let m = s.plan_map.as_mut().unwrap();
    m.camera.target = [x, m.camera.target[1], z];
    let f = crate::shell::plan_map::FRAME;
    s.pointer_moved([f[0] + f[2] / 2.0, f[1] + f[3] / 2.0]);
    s.press();
    s.release();
}

#[test]
fn a_click_on_the_map_adds_a_waypoint_selects_it_and_a_click_off_the_floor_keeps_the_selection() {
    let mut s = plan_edit_shell();
    click_at(&mut s, 200.0, 300.0);
    assert_eq!(plan_points(&s, 0), [(200, true)]);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(0));
    let team = &s.planner.as_ref().unwrap().plan.teams[0];
    assert_eq!(team.starts.len(), 1, "the first waypoint is the team's start");
    // Off every floor: nothing added, the selection kept
    click_at(&mut s, 5000.0, 5000.0);
    assert_eq!(plan_points(&s, 0), [(200, true)]);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(0));
    // The 3D view takes no clicks
    s.plan_map.as_mut().unwrap().camera.set_3d(true);
    click_at(&mut s, 600.0, 600.0);
    assert_eq!(plan_points(&s, 0), [(200, true)]);
}

#[test]
fn a_waypoint_goes_after_the_selected_one_with_a_route_between_and_a_failed_route_drops_it() {
    let mut s = plan_edit_shell();
    s.plan_router = Some(Box::new(Middle));
    click_at(&mut s, 100.0, 100.0);
    click_at(&mut s, 700.0, 100.0);
    // 100, a route point at 400, 700
    assert_eq!(plan_points(&s, 0), [(100, true), (400, false), (700, true)]);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2), "the selection is the record");
    // Select the first and click: the new one goes between, joined to the first and to the old next
    s.plan_map.as_mut().unwrap().selected[0] = Some(0);
    click_at(&mut s, 300.0, 100.0);
    assert_eq!(plan_points(&s, 0), [(100, true), (200, false), (300, true), (500, false), (700, true)]);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2));
    // A way that fails drops the new waypoint: the plan is as it was and the selection stays
    s.plan_router = Some(Box::new(Walls));
    let before = plan_points(&s, 0);
    click_at(&mut s, 900.0, 100.0);
    assert_eq!(plan_points(&s, 0), before);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2));
}

// The click test takes every zone at its x and z on any floor (a zone drawn on another floor, or on none), as the
// original's does
#[test]
fn the_first_waypoint_is_taken_in_a_zone_on_any_floor() {
    use crate::shell::plan_map::Zone;
    let mut s = plan_edit_shell();
    s.plan_map.as_mut().unwrap().scene.insertions.push(Zone { level: Some(3), min: [0.0, 0.0], max: [100.0, 100.0] });
    s.plan_map.as_mut().unwrap().scene.insertions.push(Zone { level: None, min: [200.0, 200.0], max: [300.0, 300.0] });
    click_at(&mut s, 500.0, 500.0);
    assert!(plan_points(&s, 0).is_empty(), "outside every zone, nothing is added");
    click_at(&mut s, 250.0, 250.0);
    assert_eq!(plan_points(&s, 0), [(250, true)], "a zone drawn on no floor still takes the first waypoint");
    s.plan_team = 1;
    click_at(&mut s, 50.0, 50.0);
    assert_eq!(plan_points(&s, 1), [(50, true)], "a zone drawn on another floor takes it too");
}

// With every waypoint of a team deleted the team has none, so its next waypoint is a first one again
#[test]
fn after_deleting_every_waypoint_the_next_is_first_again() {
    use crate::shell::plan_map::Zone;
    let mut s = plan_edit_shell();
    s.plan_map.as_mut().unwrap().scene.insertions.push(Zone { level: Some(0), min: [0.0, 0.0], max: [100.0, 100.0] });
    click_at(&mut s, 50.0, 50.0);
    assert_eq!(plan_points(&s, 0), [(50, true)]);
    s.plan_map_delete_all_answered(true);
    assert!(plan_points(&s, 0).is_empty());
    click_at(&mut s, 500.0, 500.0);
    assert!(plan_points(&s, 0).is_empty(), "the first waypoint again needs a zone");
    click_at(&mut s, 60.0, 60.0);
    assert_eq!(plan_points(&s, 0), [(60, true)]);
}

#[test]
fn an_insertion_zone_holds_a_teams_first_waypoint_when_the_option_is_on() {
    use crate::shell::plan_map::Zone;
    let mut s = plan_edit_shell();
    s.plan_map.as_mut().unwrap().scene.insertions.push(Zone { level: Some(0), min: [0.0, 0.0], max: [100.0, 100.0] });
    click_at(&mut s, 500.0, 500.0);
    assert!(plan_points(&s, 0).is_empty(), "outside the zone, nothing is added");
    click_at(&mut s, 50.0, 50.0);
    assert_eq!(plan_points(&s, 0), [(50, true)]);
    // Any later waypoint goes anywhere
    s.plan_router = Some(Box::new(Middle));
    click_at(&mut s, 800.0, 800.0);
    assert_eq!(plan_points(&s, 0).iter().filter(|(_, w)| *w).count(), 2);
    // Option off: the first goes anywhere (a team with none: team 1)
    s.cvars.insert("require_insertion_point".into(), Cvar::Bool(false));
    s.plan_team = 1;
    click_at(&mut s, 500.0, 500.0);
    assert_eq!(plan_points(&s, 1), [(500, true)]);
    // No zones in the mission: anywhere with the option on
    s.cvars.insert("require_insertion_point".into(), Cvar::Bool(true));
    s.plan_map.as_mut().unwrap().scene.insertions.clear();
    s.plan_team = 2;
    click_at(&mut s, 500.0, 500.0);
    assert_eq!(plan_points(&s, 2), [(500, true)]);
}

#[test]
fn a_team_holding_a_route_point_alone_has_its_first_point_already() {
    use crate::shell::plan_map::Zone;
    let mut s = plan_edit_shell();
    s.plan_map.as_mut().unwrap().scene.insertions.push(Zone { level: Some(0), min: [0.0, 0.0], max: [100.0, 100.0] });
    s.plan_router = Some(Box::new(Middle));
    s.edit_chain(0, |pts, _| {
        pts.push(crate::plan::edit::Waypoint::bare([50.0, 0.0, 50.0], true, crate::plan::edit::FIRST_MODE, crate::plan::edit::FIRST_SPEED));
        Some(())
    });
    click_at(&mut s, 500.0, 500.0);
    assert_eq!(plan_points(&s, 0).iter().filter(|(_, w)| *w).count(), 1, "no zone is asked of it");
}

#[test]
fn a_click_with_a_route_point_selected_lays_the_way_from_it() {
    let mut s = plan_edit_shell();
    s.plan_router = Some(Box::new(Middle));
    click_at(&mut s, 100.0, 100.0);
    click_at(&mut s, 700.0, 100.0);
    s.plan_map.as_mut().unwrap().selected[0] = Some(1);
    click_at(&mut s, 500.0, 100.0);
    assert_eq!(plan_points(&s, 0), [(100, true), (400, false), (450, false), (500, true), (600, false), (700, true)]);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(3));
}

#[test]
fn x_deletes_the_selected_waypoint_and_xx_asks_before_deleting_the_teams_all() {
    let mut s = plan_edit_shell();
    s.plan_router = Some(Box::new(Middle));
    for x in [100.0, 500.0, 900.0] {
        click_at(&mut s, x, 100.0);
    }
    let waypoints = |s: &Shell| plan_points(s, 0).iter().filter(|(_, w)| *w).map(|(x, _)| *x).collect::<Vec<_>>();
    assert_eq!(waypoints(&s), [100, 500, 900]);
    let button = |s: &Shell, id: i64| s.widgets().iter().position(|w| w.id == id).unwrap();
    // The first cannot go while another follows
    s.plan_map.as_mut().unwrap().selected[0] = Some(0);
    let x = button(&s, 68);
    s.activate(x);
    assert_eq!(waypoints(&s), [100, 500, 900]);
    // The middle one goes at once, no question; its neighbours are joined; the next is selected
    s.plan_map.as_mut().unwrap().selected[0] = Some(2);
    s.activate(x);
    assert_eq!(waypoints(&s), [100, 900]);
    assert_eq!(plan_points(&s, 0), [(100, true), (500, false), (900, true)]);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2));
    // A delete whose neighbours cannot be joined is refused
    s.plan_router = Some(Box::new(Middle));
    s.plan_map.as_mut().unwrap().selected[0] = Some(0);
    click_at(&mut s, 700.0, 100.0);
    assert_eq!(waypoints(&s), [100, 700, 900]);
    s.plan_router = Some(Box::new(Walls));
    s.plan_map.as_mut().unwrap().selected[0] = Some(2);
    s.activate(x);
    assert_eq!(waypoints(&s), [100, 700, 900]);
    // XX: the question, the map out of sight; NO keeps them, YES deletes them all
    let xx = button(&s, 69);
    s.activate(xx);
    assert!(s.plan_map_hidden());
    assert_eq!(s.prompt.as_ref().map(|p| p.then.as_str()), Some("plan_delete_all"));
    s.activate_prompt(PROMPT_NO);
    assert_eq!(waypoints(&s), [100, 700, 900]);
    assert!(!s.plan_map_hidden());
    s.activate(xx);
    s.activate_prompt(PROMPT_YES);
    assert!(plan_points(&s, 0).is_empty());
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], None);
}

#[test]
fn the_pad_reaches_the_map_and_confirm_adds_a_waypoint_at_the_middle_of_the_view() {
    let mut s = plan_edit_shell();
    s.plan_router = Some(Box::new(Middle));
    // Walk the focus to the map's stop
    for _ in 0..12 {
        if s.plan_map_focus {
            break;
        }
        s.nav(Dir::Down);
        if s.plan_map_focus {
            break;
        }
        s.nav(Dir::Right);
    }
    assert!(s.plan_map_focus && s.focus.is_none(), "the map is a stop of the focus");
    s.plan_map.as_mut().unwrap().camera.target = [300.0, 0.0, 300.0];
    s.confirm();
    assert_eq!(plan_points(&s, 0), [(300, true)]);
    // Pan the view, confirm again: the second joins the first by a route point
    s.plan_map.as_mut().unwrap().camera.target = [700.0, 0.0, 300.0];
    s.confirm();
    assert_eq!(plan_points(&s, 0), [(300, true), (500, false), (700, true)]);
    // The pointer takes the focus off the map again
    s.pointer_moved([20.0, 20.0]);
    assert!(!s.plan_map_focus);
}

#[test]
fn a_waypoint_in_the_edge_band_glides_the_view_to_it_in_a_fifth_of_a_second_and_one_in_the_middle_does_not() {
    let mut s = plan_edit_shell();
    {
        let m = s.plan_map.as_mut().unwrap();
        m.camera.distance = 800.0;
        m.camera.target = [500.0, 0.0, 500.0];
    }
    // The middle of the view: no glide
    let f = crate::shell::plan_map::FRAME;
    s.pointer_moved([f[0] + f[2] / 2.0, f[1] + f[3] / 2.0]);
    s.press();
    s.release();
    s.tick(0.25);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.target[0], 500.0);
    // 20 pixels from the right edge: inside the 45 pixel band
    s.plan_router = Some(Box::new(Middle));
    s.pointer_moved([f[0] + f[2] - 20.0, f[1] + f[3] / 2.0]);
    s.press();
    s.release();
    assert_eq!(plan_points(&s, 0).iter().filter(|(_, w)| *w).count(), 2, "{:?}", plan_points(&s, 0));
    s.tick(0.1);
    let half = s.plan_map.as_ref().unwrap().camera.target[0];
    assert!(half > 500.0, "{half}");
    s.tick(0.15);
    let end = s.plan_map.as_ref().unwrap().camera.target[0];
    assert!(end > half && end > 800.0, "{half} {end}");
    s.tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.target[0], end, "it stopped");
}

// With the game's own files: the PLAN page opens on ORDERS, whose bars and buttons carry the
// original's words (GO-CODES, ALPHA.., ASSAULT.., BLITZ.., the actions), and RECON's widgets stay hidden
#[test]
fn the_plan_page_opens_on_orders_with_its_words() {
    if !std::path::Path::new("data/menus.toml").exists() || !std::path::Path::new("data/map/cl01").exists() {
        eprintln!("skipping: the game's data is not here");
        return;
    }
    let Ok(mut s) = Shell::open(std::path::Path::new(".")) else { return };
    s.restore("planning_plan:cl01_hrc:hard@edit=sel,0");
    assert_eq!((s.screen.as_str(), s.panel.as_str()), ("planning_plan", "orders"));
    let shown: Vec<i64> = s.widgets().iter().filter(|w| s.visible(w)).map(|w| w.id).collect();
    assert!(!shown.iter().any(|id| (19..=34).contains(id)), "RECON's buttons drawn on ORDERS: {shown:?}");
    let t = drawn_texts(&s);
    for word in ["GO-CODES", "MODE", "SPEED", "ACTIONS", "ALPHA", "DELTA", "ASSAULT", "ESCORT", "BLITZ", "CAUTIOUS", "FLASHBANG ROOM", "DEFEND"] {
        assert!(t.iter().any(|x| x == word), "{word} not drawn: {t:?}");
    }
    // The page's title in its green box, and the PDA's grid under the window, as the other pages
    assert!(t.iter().any(|x| x == "PLANNING"), "no title: {t:?}");
    let d = s.draw();
    assert!(d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pda_grid_blue")), "no grid");
    assert!(d.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name.eq_ignore_ascii_case("pmw_titleTBB"))), "no title box");
    // The map's keys: Q held turns the map as the left spin button does, until it is let go; V let
    // go switches the 3D view; Up changes the floor at once
    let yaw = s.plan_map.as_ref().unwrap().camera.yaw;
    assert!(s.plan_map_key(crate::binds::Input::Q, true));
    s.plan_map_tick(0.5);
    assert_ne!(s.plan_map.as_ref().unwrap().camera.yaw, yaw, "Q held turns the map");
    assert!(s.plan_map_key(crate::binds::Input::Q, false));
    let yaw = s.plan_map.as_ref().unwrap().camera.yaw;
    s.plan_map_tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.yaw, yaw, "let go, it stops");
    let three_d = s.plan_map.as_ref().unwrap().camera.want_3d;
    assert!(s.plan_map_key(crate::binds::Input::V, true));
    assert_eq!(s.plan_map.as_ref().unwrap().camera.want_3d, three_d, "not on the press");
    assert!(s.plan_map_key(crate::binds::Input::V, false));
    assert_ne!(s.plan_map.as_ref().unwrap().camera.want_3d, three_d, "on the release");
    assert!(!s.plan_map_key(crate::binds::Input::K, true), "a key the map has no use for");
    // The tabs' word fits its 48-pixel art, centred
    assert_eq!(s.assets.bitmap_size("pmw_orders_tab_b"), Some((48, 80)));
    let tw = s.assets.text_width("IMPACT12_A", None, "ORDERS");
    assert!((30.0..48.0).contains(&tw), "ORDERS is {tw} wide");
    let at: Vec<(String, f32, f32)> = s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, x, y, font, .. } if ["RECON", "ORDERS", "ROSTER"].contains(&text.as_str()) => Some((format!("{text}/{font}"), x, y)), _ => None }).collect();
    assert!(at.iter().any(|(t, x, _)| t.starts_with("ORDERS") && (78.0..84.0).contains(x)), "{at:?}");
    // The help line along the foot shows what the button under the pointer does
    s.pointer = [30.0, 105.0];
    assert_eq!(s.help_line().as_deref(), Some("TOGGLE GO-CODE ALPHA ON/OFF"));
    s.pointer = [30.0, 224.0];
    assert!(s.help_line().is_some_and(|t| t.starts_with("YOUR TEAM WILL FLASHBANG ROOM")), "{:?}", s.help_line());
    // and the map's own buttons theirs
    for (id, words) in [(59, "DISPLAY BLUE TEAM'S WAYPOINTS ON MAP"), (65, "PLAY/STOP WAYPOINT TRACKING"), (70, "ROTATE MAP LEFT"), (76, "CENTER MAP ON CURRENT WAYPOINT"), (78, "ZOOM MAP OUT"), (80, "DISPLAY ONE LEVEL DOWN"), (81, "TOGGLE MAP VIEW MODE")] {
        let w = s.widgets().iter().find(|w| w.id == id).cloned().expect("the map button");
        let [x, y, ww, wh] = super::rect_of(&w, &s.assets, &s.tables);
        s.pointer = [x + ww / 2.0, y + wh / 2.0];
        assert_eq!(s.help_line().as_deref(), Some(words), "button {id}");
    }
    s.pointer = [-1.0, -1.0];
    // RECON lights only its own button, and the waypoint and the route after it take it
    s.orders_click(41);
    let lit: Vec<i64> = s.widgets().iter().filter(|w| (39..=42).contains(&w.id) && s.orders_lit(w) == Some(true)).map(|w| w.id).collect();
    assert_eq!(lit, [41]);
    let team = s.plan_team;
    let t = s.planner.as_ref().unwrap().plan.teams.iter().find(|t| t.number as usize == team).unwrap();
    let pts = crate::plan::edit::chain(t);
    assert_eq!(pts[0].mode, crate::plan::steps::RoeMode::Recon);
    // A go code lights; pressed again it goes off
    s.orders_click(36);
    assert!(s.widgets().iter().any(|w| w.id == 36 && s.orders_lit(w) == Some(true)));
    s.orders_click(36);
    assert!(!s.widgets().iter().any(|w| (35..=38).contains(&w.id) && s.orders_lit(w) == Some(true)));
}

// The help line names the button under the pointer, as the original's does; at rest, with the pointer on no button,
// it is blank. The focused button's line shows once the pad or the keys move the focus (ours, for the controllers),
// until the pointer moves again
#[test]
fn the_help_line_is_blank_at_rest_and_names_the_focus_only_after_the_pad_moves_it() {
    let mut s = roster_shell();
    s.goto("planning_team");
    let ws = s.widgets();
    let (at, key) = ws.iter().enumerate().find_map(|(i, w)| s.help_key(w).map(|k| (i, k))).expect("a button with a line");
    s.tables.strings.insert(key.clone(), "SOME WORDS".into());
    s.focus = Some(at);
    s.pointer_moved([-1.0, -1.0]);
    assert_eq!(s.help_line(), None, "at rest the line is blank, the focus on a button with a line");
    s.nav(Dir::Left);
    s.nav(Dir::Right);
    let ws = s.widgets();
    let now = s.focus.and_then(|f| ws.get(f)).and_then(|w| s.help_key(w)).and_then(|k| Some(s.tables.text(&k)).filter(|t| !t.trim().is_empty() && *t != k));
    assert_eq!(s.help_line(), now, "after the pad moves the focus, its line");
    s.pointer_moved([-2.0, -2.0]);
    assert_eq!(s.help_line(), None, "the pointer moved: blank again");
}

// The roster and team pages' help line says what the button under the pointer does, from the
// line the game gives the button
#[test]
fn the_roster_and_team_pages_help_line_names_the_button_under_the_pointer() {
    let mut s = roster_shell();
    s.tables.strings.insert("PMRW_RIGHT".into(), "PROCEED TO KIT SELECTION SCREEN".into());
    s.tables.strings.insert("PMTW_RIGHT".into(), "PROCEED TO PLANNING SCREEN".into());
    for (screen, key) in [("planning_roster", "PMRW_RIGHT"), ("planning_team", "PMTW_RIGHT")] {
        s.goto(screen);
        s.pointer = [206.0 + 190.0 + 10.0, 437.0];
        assert_eq!(s.help_line(), Some(s.tables.text(key)).filter(|t| !t.trim().is_empty() && t != key), "{screen}");
        assert!(s.help_line().is_some(), "{screen}: no words for {key}");
        s.pointer = [-1.0, -1.0];
        assert_eq!(s.help_line(), None);
    }
    // The roster's tabs: theirs come from the game's own list, not the menus
    s.goto("planning_roster");
    s.tables.strings.insert("PMRW_HISTORY_HELP".into(), "DISPLAY HISTORICAL INFORMATION FOR SELECTED OPERATIVE".into());
    let tab = Widget { id: 14, kind: Kind::Button, help_key: None, ..widget_id(&s, 1) };
    assert_eq!(s.help_key(&tab).as_deref(), Some("PMRW_HISTORY_HELP"));
}

// The kit page's help line names the button under the pointer too, from the game's line for it
#[test]
fn the_kit_pages_help_line_names_the_button_under_the_pointer() {
    let mut s = kit_shell();
    s.goto("planning_kit");
    s.tables.strings.insert("PMKW_RIGHT".into(), "PROCEED TO TEAM SCREEN".into());
    let shows = |s: &Shell| s.draw().into_iter().any(|d| matches!(d, Draw::Text { ref text, .. } if text == "PROCEED TO TEAM SCREEN"));
    s.pointer = [-1.0, -1.0];
    assert!(!shows(&s));
    s.pointer = [406.0, 437.0];
    assert!(shows(&s));
}

// The PLAN page's ROSTER tab, as the original shows a team of two: the members' rows one under the
// other, the picked one's kit in four boxes under them, and as many empty boxes as the team lacks
// members; a click on a row picks him
#[test]
fn the_plan_pages_roster_tab_lists_the_team_and_the_picked_members_kit() {
    let mut s = team_shell();
    s.screen = "planning_plan".to_string();
    s.panel = "roster".to_string();
    s.plan_team = 0;
    let bitmaps = |s: &Shell| -> Vec<(String, u32, f32, f32)> {
        let mut out = Vec::new();
        s.draw_plan_roster(&mut out);
        out.into_iter().filter_map(|d| match d { Draw::Bitmap { name, frame, x, y, .. } if name.starts_with("pmw_roster") => Some((name, frame, x, y)), _ => None }).collect()
    };
    let b = bitmaps(&s);
    assert_eq!(b.iter().filter(|(n, ..)| n == "pmw_roster_b").map(|(_, f, x, y)| (*f, *x, *y)).collect::<Vec<_>>(), [(1, 25.0, 100.0), (0, 25.0, 136.0)]);
    assert_eq!(b.iter().filter(|(n, ..)| n == "pmw_roster_kit").map(|(_, f, x, y)| (*f, *x, *y)).collect::<Vec<_>>(), [(0, 25.0, 173.0), (0, 25.0, 209.0), (0, 25.0, 245.0), (0, 25.0, 281.0)]);
    assert_eq!(b.iter().filter(|(n, ..)| n == "pmw_roster_kitspace").map(|(_, _, x, y)| (*x, *y)).collect::<Vec<_>>(), [(25.0, 317.0), (25.0, 353.0)]);
    let mut out = Vec::new();
    s.draw_plan_roster(&mut out);
    // Portrait sits at (7, 2) inside its row at (25, 100)
    assert!(out.iter().any(|d| matches!(d, Draw::Bitmap { name, x, y, .. } if !name.starts_with("pmw_roster") && (*x - 32.0).abs() < 0.01 && (*y - 102.0).abs() < 0.01)), "{out:?}");
    let texts: Vec<String> = out.iter().filter_map(|d| match d { Draw::Text { text, .. } => Some(text.clone()), _ => None }).collect();
    assert!(texts.contains(&s.tables.text("PMPW_ROSTER_4")) && texts.contains(&s.tables.text("PMPW_ROSTER_7")), "{texts:?}");
    // A click on the second row picks him: his row is the lit one
    s.pointer = [100.0, 150.0];
    assert!(s.plan_roster_press());
    let b = bitmaps(&s);
    assert_eq!(b.iter().filter(|(n, ..)| n == "pmw_roster_b").map(|(_, f, ..)| *f).collect::<Vec<_>>(), [0, 1]);
    // A team of none: no rows, no kit, eight empty boxes from the list's top
    s.plan_team = 3;
    let b = bitmaps(&s);
    assert_eq!(b.iter().filter(|(n, ..)| n == "pmw_roster_kitspace").count(), 8);
    assert!(!b.iter().any(|(n, ..)| n == "pmw_roster_kit" || n == "pmw_roster_d"));
    // Hiding the left panel hides the tab and stops presses; a prompt stops presses too
    s.plan_team = 0;
    s.plan_roster_pick[0] = 0;
    s.plan_left = false;
    assert!(bitmaps(&s).is_empty());
    s.pointer = [100.0, 150.0];
    assert!(!s.plan_roster_press());
    s.plan_left = true;
    s.prompt = Some(Prompt { widgets: Vec::new(), then: "x".into(), keys: Default::default(), never_show: None, scroll: 0 });
    assert!(!s.plan_roster_press());
    s.prompt = None;
    // Pad / keyboard navigation moves focus onto the member rows and picks the focused member
    s.plan_roster_focus = Some(0);
    s.nav(Dir::Down);
    assert_eq!((s.plan_roster_focus, s.plan_roster_pick[0]), (Some(1), 1));
    assert!(s.plan_roster_confirm());
}

#[test]
fn deleting_or_replacing_a_plan_drops_its_arc_turns() {
    let mut s = plan_edit_shell();
    s.plan_router = Some(Box::new(Middle));
    s.plan_map_script("add,100,100;add,400,100");
    let pts = crate::plan::edit::chain(&s.planner.as_ref().unwrap().plan.teams[0]);
    let wps = crate::plan::edit::waypoints(&pts);
    let (a, b) = (pts[wps[0]].at, pts[wps[1]].at);
    {
        let map = s.plan_map.as_mut().unwrap();
        map.arc_turn.insert(plan_map::arc_key(0, a), [1.0, 0.0]);
        map.arc_turn.insert(plan_map::arc_key(0, b), [0.0, 1.0]);
        map.arc_turn.insert(plan_map::arc_key(1, a), [1.0, 1.0]);
        map.selected[0] = Some(2);
    }
    s.plan_map_delete();
    let map = s.plan_map.as_ref().unwrap();
    assert!(!map.arc_turn.contains_key(&plan_map::arc_key(0, b)));
    assert!(map.arc_turn.contains_key(&plan_map::arc_key(0, a)));
    assert!(map.arc_turn.contains_key(&plan_map::arc_key(1, a)));
    s.plan_map_delete_all_answered(true);
    let map = s.plan_map.as_ref().unwrap();
    assert!(!map.arc_turn.contains_key(&plan_map::arc_key(0, a)));
    assert!(map.arc_turn.contains_key(&plan_map::arc_key(1, a)));
    s.plan_replaced();
    assert!(s.plan_map.as_ref().unwrap().arc_turn.is_empty());
}

#[test]
fn centre_button_glides_to_the_selected_waypoint_and_switches_to_its_level() {
    use crate::map_view::{FloorPlan, RoomPlan};
    use crate::shell::plan_map::{MapInfo, PlanMap, Scene};
    let mut s = plan_edit_shell();
    let square = |level: f32, y: f32| {
        let c = [[0.0, 0.0], [1000.0, 0.0], [1000.0, 1000.0], [0.0, 1000.0]];
        let p = |i: usize| [c[i][0], y, c[i][1]];
        FloorPlan { level, height: y, walls: (0..4).map(|i| [c[i], c[(i + 1) % 4]]).collect(), tris: vec![[p(0), p(1), p(2)], [p(0), p(2), p(3)]], ..FloorPlan::default() }
    };
    let scene = Scene::new(
        vec![RoomPlan { name: "a".into(), floors: vec![square(1.0, 0.0), square(2.0, 300.0)] }],
        &[(1.0, 0.0, vec!["a".to_string()]), (2.0, 300.0, vec!["a".to_string()])],
    );
    let mut map = PlanMap::new(&MapInfo { zoom: 3000.0, min: 200.0, max: 8000.0, rotation: 0.0, north: 0.0 }, scene);
    map.camera.target = [100.0, 0.0, 100.0];
    s.plan_map = Some(map);
    // Two waypoints on level 2: opening the team selects its last waypoint
    let pts = vec![
        crate::plan::write::Point::go([200.0, 300.0, 200.0], crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal),
        crate::plan::write::Point::go([750.0, 300.0, 620.0], crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal),
    ];
    s.edit_chain(0, |chain, _| {
        *chain = pts;
        Some(())
    });
    s.plan_select_after_load();
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(1));
    // Move away and drop back to level 1, then press button 76 (mpc_center)
    {
        let m = s.plan_map.as_mut().unwrap();
        m.shown = 0;
        m.camera.set_target([50.0, 0.0, 50.0]);
        m.camera.pivot = 0.0;
    }
    s.plan_map_action(76);
    s.tick(0.25);
    let m = s.plan_map.as_ref().unwrap();
    assert_eq!(m.shown, 1, "switches to the selected waypoint's level");
    assert_eq!(m.camera.pivot, 300.0);
    assert!((m.camera.target[0] - 750.0).abs() < 1.0 && (m.camera.target[1] - 300.0).abs() < 1.0 && (m.camera.target[2] - 620.0).abs() < 1.0, "{:?}", m.camera.target);
}

#[test]
fn long_prompt_message_clips_to_its_box_and_scrolls() {
    let toml = r#"
[screens.main_menu]
[[screens.main_menu.widgets]]
kind = "text_button"
id = 0
x = 10
y = 10
w = 80
h = 20

[screens.prompt]
overlay = true
centred = true
keys = { escape = 1, return = 0 }
[[screens.prompt.widgets]]
kind = "list"
id = 3
x = 4
y = 38
w = 236
h = 67
font = "IMPACT14_A"
list_area = [213, 67]
list_scrollbar_rect = [218, 1, 15, 67]
list_scroll_bitmaps = ["mps_up_arrow", "mps_dn_arrow", "mps_scrollbar"]
list_centred = true
[[screens.prompt.widgets]]
kind = "text_button"
id = 0
x = 13
y = 139
w = 63
h = 17
"#;
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(toml).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    assert!(s.show_prompt("prompt", "@You can not view a replay immediately after completing a successful mission. You can use the 'SAVE REPLAY' feature and view the replay later on from the 'REPLAYS MENU'.", "ok", false));
    let before = s.draw();
    let msg_ys: Vec<f32> = before.iter().filter_map(|d| match d {
        Draw::Text { text, y, .. } if text != "YNND_OK" && text != "OK" => Some(*y),
        _ => None,
    }).collect();
    assert!(!msg_ys.is_empty());
    // Must stay inside the 67px-tall message box (never overflowing onto the OK button)
    let min_y = msg_ys.iter().copied().fold(f32::MAX, f32::min);
    let max_y = msg_ys.iter().copied().fold(f32::MIN, f32::max);
    assert!(max_y - min_y < 67.0, "text overflowed box: {msg_ys:?}");
    // Scrollbar arrows are drawn because text overflows
    assert!(before.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "mps_dn_arrow")));
    // Wheel scrolling moves the visible lines
    s.wheel(-1.0);
    assert!(s.prompt.as_ref().unwrap().scroll > 0);
}

#[test]
fn planning_help_and_select_menu_open_and_close() {
    let toml = r#"
[screens.planning_plan]
overlay = true
default_panel = "orders"
[[screens.planning_plan.widgets]]
kind = "button"
id = 7
x = 512
y = 435
w = 20
h = 20
panel = "all"
[[screens.planning_plan.widgets]]
kind = "button"
id = 8
x = 552
y = 435
w = 20
h = 20
panel = "all"

[screens.select]
overlay = true
centred = true
[[screens.select.widgets]]
kind = "text_button"
id = 0
x = 13
y = 35
w = 180
h = 20
[[screens.select.widgets]]
kind = "text_button"
id = 3
x = 13
y = 104
w = 180
h = 20
[[screens.select.widgets]]
kind = "text_button"
id = 5
x = 13
y = 150
w = 180
h = 20
[screens.prompt]
overlay = true
centred = true
keys = { return = 0, escape = 1 }
[[screens.prompt.widgets]]
kind = "list"
id = 2
x = 4
y = 38
w = 236
h = 67
font = "IMPACT14_A"
list_area = [213, 67]
list_scrollbar_rect = [218, 1, 15, 67]
list_scroll_bitmaps = ["mps_up_arrow", "mps_dn_arrow", "mps_scrollbar"]
[[screens.prompt.widgets]]
kind = "text_button"
id = 0
x = 13
y = 139
w = 63
h = 17
"#;
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(toml).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    add_help_window(&mut s);
    s.goto("planning_plan");
    // Button 8 opens the SELECT dialog
    assert!(s.planning_arrow("planning_plan", 8));
    assert!(s.choice.is_some());
    // Escape closes SELECT without leaving the planning page
    s.back();
    assert!(s.choice.is_none());
    assert_eq!(s.screen, "planning_plan");
    // Button 7 opens the Help window
    assert!(s.planning_arrow("planning_plan", 7));
    assert!(s.prompt.is_some());
    s.back();
    assert!(s.prompt.is_none());
    assert_eq!(s.screen, "planning_plan");
}

#[test]
fn hiding_plan_panels_expands_the_map_frame() {
    let toml = r#"
[screens.planning_plan]
overlay = true
default_panel = "orders"
[[screens.planning_plan.widgets]]
kind = "button"
id = 4
x = 112
y = 435
w = 17
h = 17
panel = "all"
[[screens.planning_plan.widgets]]
kind = "button"
id = 5
x = 152
y = 435
w = 17
h = 17
panel = "all"
"#;
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(toml).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    s.goto("planning_plan");
    assert_eq!(s.plan_map_frame(), crate::shell::plan_map::FRAME);
    s.plan_left = false;
    assert_eq!(s.plan_map_frame(), [23.0, 42.0, 594.0, 279.0]);
    s.plan_controls = false;
    assert_eq!(s.plan_map_frame(), [23.0, 42.0, 594.0, 354.0]);
}

#[test]
fn view_switch_command_3_moves_panels_and_updates_map_frame_without_moving_camera() {
    let toml = r#"
[screens.planning_plan]
overlay = true
default_panel = "orders"
[[screens.planning_plan.widgets]]
kind = "button"
id = 12
x = 55
y = 42
w = 20
h = 20
panel = "all"
[[screens.planning_plan.widgets]]
kind = "bitmap"
id = -1
x = 25
y = 86
w = 154
h = 300
bitmap = "pln_orders_bgtab"
panel = "orders"
[[screens.planning_plan.widgets]]
kind = "bitmap"
id = -1
x = 184
y = 321
w = 433
h = 75
bitmap = "pmw_controls_bg"
panel = "map_controls"
"#;
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(toml).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    s.goto("planning_plan");
    let left_x0 = s.placed.iter().find(|w| w.id == 12).unwrap().x;
    let ord_x0 = s.placed.iter().find(|w| w.panel.as_deref() == Some("orders")).unwrap().x;
    let ctrl0 = {
        let w = s.placed.iter().find(|w| w.panel.as_deref() == Some("map_controls")).unwrap();
        (w.x, w.y)
    };
    assert_eq!(s.plan_map_frame(), [184.0, 42.0, 433.0, 279.0]);
    // Press command 3: left panel +439 x, map controls -161 x and -280 y, map frame [23, 117, 433, 279]
    s.plan_map_action(3);
    assert_eq!(s.placed.iter().find(|w| w.id == 12).unwrap().x, left_x0 + 439);
    assert_eq!(s.placed.iter().find(|w| w.panel.as_deref() == Some("orders")).unwrap().x, ord_x0 + 439);
    let ctrl1 = {
        let w = s.placed.iter().find(|w| w.panel.as_deref() == Some("map_controls")).unwrap();
        (w.x, w.y)
    };
    assert_eq!(ctrl1, (ctrl0.0 - 161, ctrl0.1 - 280));
    assert_eq!(s.plan_map_frame(), [23.0, 117.0, 433.0, 279.0]);
    // Hiding map controls while controls are at top restores map y = 42 and h = 354
    s.plan_map_action(5);
    assert_eq!(s.plan_map_frame(), [23.0, 42.0, 433.0, 354.0]);
    s.plan_map_action(5);
    assert_eq!(s.plan_map_frame(), [23.0, 117.0, 433.0, 279.0]);
    // Second press of command 3 moves everything back
    s.plan_map_action(3);
    assert_eq!(s.placed.iter().find(|w| w.id == 12).unwrap().x, left_x0);
    assert_eq!(s.placed.iter().find(|w| w.panel.as_deref() == Some("orders")).unwrap().x, ord_x0);
    let ctrl2 = {
        let w = s.placed.iter().find(|w| w.panel.as_deref() == Some("map_controls")).unwrap();
        (w.x, w.y)
    };
    assert_eq!(ctrl2, ctrl0);
    assert_eq!(s.plan_map_frame(), [184.0, 42.0, 433.0, 279.0]);
}

#[test]
fn waypoint_stepping_and_playback_move_selection_and_camera() {
    use crate::map_view::{FloorPlan, RoomPlan};
    use crate::shell::plan_map::{MapInfo, PlanMap, Scene};
    let toml = r#"
[screens.planning_plan]
overlay = true
default_panel = "orders"
[[screens.planning_plan.widgets]]
kind = "button"
id = 65
x = 282
y = 337
w = 19
h = 19
panel = "map_controls"
"#;
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(toml).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    s.goto("planning_plan");
    s.planner = Some(crate::plan::planner::Planner { mission: String::new(), difficulty: crate::mission::Difficulty::Easy, plan: crate::plan::Plan::default(), source: std::path::PathBuf::new() });
    let square = |level: f32, y: f32| {
        let c = [[0.0, 0.0], [1000.0, 0.0], [1000.0, 1000.0], [0.0, 1000.0]];
        let p = |i: usize| [c[i][0], y, c[i][1]];
        FloorPlan { level, height: y, walls: (0..4).map(|i| [c[i], c[(i + 1) % 4]]).collect(), tris: vec![[p(0), p(1), p(2)], [p(0), p(2), p(3)]], ..FloorPlan::default() }
    };
    let scene = Scene::new(
        vec![RoomPlan { name: "a".into(), floors: vec![square(1.0, 0.0), square(2.0, 300.0)] }],
        &[(1.0, 0.0, vec!["a".to_string()]), (2.0, 300.0, vec!["a".to_string()])],
    );
    s.plan_map = Some(PlanMap::new(&MapInfo { zoom: 3000.0, min: 200.0, max: 8000.0, rotation: 0.0, north: 0.0 }, scene));
    let pts = vec![
        crate::plan::write::Point::go([200.0, 0.0, 200.0], crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal),
        crate::plan::write::Point::go([600.0, 300.0, 500.0], crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal),
        crate::plan::write::Point::go([800.0, 300.0, 700.0], crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal),
    ];
    s.edit_chain(0, |chain, _| {
        *chain = pts;
        Some(())
    });
    s.plan_select_after_load();
    // Begin (63) -> wp 0 on level 0
    s.plan_map_action(63);
    s.tick(0.25);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(0));
    assert_eq!(s.plan_map.as_ref().unwrap().shown, 0);
    assert!((s.plan_map.as_ref().unwrap().camera.target[0] - 200.0).abs() < 1.0);
    // Forward (66) -> wp 1 on level 1
    s.plan_map_action(66);
    s.tick(0.25);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(1));
    assert_eq!(s.plan_map.as_ref().unwrap().shown, 1);
    assert!((s.plan_map.as_ref().unwrap().camera.target[0] - 600.0).abs() < 1.0);
    // End (67) -> wp 2
    s.plan_map_action(67);
    s.tick(0.25);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2));
    assert!((s.plan_map.as_ref().unwrap().camera.target[0] - 800.0).abs() < 1.0);
    // Back (64) -> wp 1
    s.plan_map_action(64);
    s.tick(0.25);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(1));
    // Play (65) from wp 0 steps forward every 1.0 s and stops at the last waypoint
    s.plan_map_action(63);
    s.plan_map_action(65);
    assert!(s.plan_map.as_ref().unwrap().playing);
    s.tick(0.1);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(1), "first step fires at once");
    s.tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(1), "waits 1.0 s before next step");
    s.tick(0.6);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2));
    assert!(!s.plan_map.as_ref().unwrap().playing, "stops on the frame it reaches the last waypoint");
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2));
    // Any other map control stops playback
    s.plan_map_action(63);
    s.plan_map_action(65);
    assert!(s.plan_map.as_ref().unwrap().playing);
    s.plan_map_action(79);
    assert!(!s.plan_map.as_ref().unwrap().playing);
}

#[test]
fn recon_tab_shows_row_labels_and_steps_legend_mod_29() {
    let toml = r#"
[screens.planning_plan]
overlay = true
default_panel = "recon"
[[screens.planning_plan.widgets]]
kind = "bitmap"
id = -1
x = 28
y = 200
bitmap = "pln_reconicons"
frames = 27
panel = "recon"
rule = "recon_icons"
[[screens.planning_plan.widgets]]
kind = "bitmap"
id = -1
x = 28
y = 200
bitmap = "legendicons_multisub"
frames = 31
panel = "recon"
rule = "recon_legend"
[[screens.planning_plan.widgets]]
kind = "text_button"
id = 22
x = 27
y = 365
w = 18
h = 18
bitmap = "pln_recon_display"
frames = 4
type = 1
help_key = "PMPW_RECON_TT_4"
panel = "recon"
[[screens.planning_plan.widgets]]
kind = "text_button"
id = 26
x = 47
y = 365
w = 16
h = 18
bitmap = "pln_recon_larrow"
frames = 4
type = 0
help_key = "PMPW_RECON_TT_8"
panel = "recon"
[[screens.planning_plan.widgets]]
kind = "text_button"
id = 27
x = 65
y = 299
w = 92
h = 18
bitmap = "pln_recon_listbtn"
frames = 4
type = 0
help_key = "PMPW_RECON_TT_9"
panel = "recon"
[[screens.planning_plan.widgets]]
kind = "text_button"
id = 30
x = 65
y = 365
w = 92
h = 18
bitmap = "pln_recon_listbtn"
frames = 4
type = 0
help_key = "PMPW_RECON_TT_12"
panel = "recon"
[[screens.planning_plan.widgets]]
kind = "text_button"
id = 34
x = 159
y = 365
w = 16
h = 18
bitmap = "pln_recon_rarrow"
frames = 4
type = 0
help_key = "PMPW_RECON_TT_16"
panel = "recon"
[[screens.planning_plan.widgets]]
kind = "list"
id = 82
x = 26
y = 225
w = 152
h = 73
list_area = [132, 69]
list_colours = ["RSC_PMAP_RECON_TEXTBOX"]
panel = "recon"
[[screens.planning_plan.widgets]]
kind = "list"
id = 83
x = 52
y = 196
w = 125
h = 28
list_area = [110, 28]
list_colours = ["RSC_PMAP_RECONHEADER_TEXTBOX"]
panel = "recon"
"#;
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(toml).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    s.goto("planning_plan");
    // Row buttons get their labels and tooltips; the legend is closed until it is picked
    let drawn = s.draw();
    assert!(drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "PMPW_RECON_BUTTON_9")));
    assert!(drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "PMPW_RECON_BUTTON_12")));
    assert!(drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, frame: 0, .. } if name == "pln_reconicons")));
    assert!(!drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "legendicons_multisub")));
    let w26 = s.widgets().iter().find(|w| w.id == 26).unwrap().clone();
    assert_eq!(s.help_key(&w26).as_deref(), Some("PMPW_RECON_TT_8"));
    // Pick Legend -> legendicons_multisub frame 0 and title/desc 1 show
    s.plan_recon_action(30);
    let drawn = s.draw();
    assert!(drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, frame: 0, .. } if name == "legendicons_multisub")));
    assert!(!drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pln_reconicons")));
    assert!(drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "PMPW_LEGEND_TITLE_1")));
    assert!(drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "PMPW_LEGEND_DESC_1")));
    // Step backward (26) wraps 0 -> 28 (title/desc 29), forward (34) wraps 28 -> 0
    s.plan_recon_action(26);
    let drawn = s.draw();
    assert!(drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, frame: 28, .. } if name == "legendicons_multisub")));
    assert!(drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "PMPW_LEGEND_TITLE_29")));
    assert!(drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "PMPW_LEGEND_DESC_29")));
    s.plan_recon_action(34);
    let drawn = s.draw();
    assert!(drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, frame: 0, .. } if name == "legendicons_multisub")));
}

#[test]
fn breach_flash_and_frag_room_action_icons_place_at_door_and_400_past_door() {
    use crate::shell::plan_map::{self, RoomAction};
    // A model that points along +z, so the way it is turned shows
    let tri: plan_map::MarkModel = vec![([[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 0.0, 10.0]], [255, 0, 0])];
    let doors = vec![super::plan_doorway::tests::doorway()];
    let past = |_: usize, room: u32| if room == 1 { [900.0, 100.0, 500.0] } else { [100.0, 100.0, 500.0] };
    let mark = |action, room, x: f32| plan_map::room_action_mark(&tri, action, room, [x, 0.0, 500.0], 0.0, &doors, past);
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-2);
    // Breach within 100 of the opening: in its middle, 12 above the floor, turned the way through it
    let b = mark(RoomAction::Breach, 1, 440.0).expect("breach icon");
    assert!(near(b[0].0[0], [500.0, 12.0, 500.0]) && near(b[0].0[2], [510.0, 12.0, 500.0]), "{b:?}");
    let back = mark(RoomAction::Breach, 2, 560.0).expect("breach icon");
    assert!(near(back[0].0[2], [490.0, 12.0, 500.0]), "{back:?}");
    assert!(mark(RoomAction::Breach, 1, 395.0).is_none(), "out of reach");
    // Flashbang and frag: in the far room, 12 above the floor, not turned
    let f = mark(RoomAction::Flash, 1, 420.0).expect("flash icon");
    assert!(near(f[0].0[0], [900.0, 12.0, 500.0]) && near(f[0].0[2], [900.0, 12.0, 510.0]), "{f:?}");
    let g = mark(RoomAction::Frag, 2, 580.0).expect("frag icon");
    assert!(near(g[0].0[0], [100.0, 12.0, 500.0]), "{g:?}");
}

#[test]
fn the_selected_waypoints_number_lies_over_the_control_panels_art() {
    let toml = r#"
[screens.planning_plan]
overlay = true
default_panel = "orders"
[[screens.planning_plan.widgets]]
kind = "bitmap"
id = -1
x = 184
y = 321
w = 433
h = 75
bitmap = "pmw_controls_bg"
panel = "map_controls"
"#;
    let mut s = blink_shell();
    s.menus.screens.extend(Menus::parse(toml).unwrap().screens);
    s.goto("planning_plan");
    s.plan_map.as_mut().unwrap().selected[s.plan_team] = Some(0);
    let drawn = s.draw();
    let art = drawn.iter().position(|d| matches!(d, Draw::Bitmap { name, .. } if name == "pmw_controls_bg")).expect("the panel");
    let number = drawn.iter().position(|d| matches!(d, Draw::Text { font, text, .. } if font == "IMPACT18" && text == "1")).expect("the number");
    assert!(number > art, "the number is drawn at {number}, under the panel at {art}");
}

#[test]
fn the_recon_tab_starts_with_every_group_shown_and_its_first_marker_picked() {
    use crate::shell::plan_map::{MapInfo, PlanMap, ReconMarker, Scene};
    let toml = "[screens.planning_plan]\noverlay = true\ndefault_panel = \"orders\"\n";
    let mut s = Shell::new(Menus::parse(toml).unwrap(), DataPath::plain(&std::env::temp_dir().join("rr-shell-test-no-data")));
    s.goto("planning_plan");
    let mark = |name: &str| ReconMarker { name: name.into(), title: name.into(), desc: String::new(), points: vec![[1.0, 0.0, 2.0]], primary: true, location_known: true, vehicle: false };
    let mut map = PlanMap::new(&MapInfo::default(), Scene::default());
    assert_eq!(map.recon_shown, [true; 3], "every group's markers are on the map from the start");
    map.recon_groups = [vec![mark("Hostage")], vec![mark("Guard")], vec![mark("Gate")]];
    s.plan_map = Some(map);
    s.plan_map_tried = true;
    assert_eq!(s.plan_recon_on, [true; 4], "all four dots are lit");
    // Opening the tab picks the hostages' first marker; the legend stays closed until it is picked
    s.plan_recon_pick(s.plan_recon_row);
    assert_eq!(s.plan_map.as_ref().unwrap().recon_highlight, Some((0, 0)));
    assert!(!s.recon_legend_active());
    s.plan_recon_action(30);
    assert!(s.recon_legend_active());
}

#[test]
fn recon_tab_groups_step_wrap_fly_camera_highlight_and_repick_on_tab_open() {
    use crate::map_view::{FloorPlan, RoomPlan};
    use crate::shell::plan_map::{MapInfo, PlanMap, ReconMarker, Scene};
    let toml = r#"
[screens.planning_plan]
overlay = true
default_panel = "recon"
[[screens.planning_plan.widgets]]
kind = "bitmap"
id = -1
x = 28
y = 200
w = 22
h = 22
bitmap = "pln_reconicons"
frames = 27
rule = "recon_icons"
panel = "recon"
[[screens.planning_plan.widgets]]
kind = "bitmap"
id = -1
x = 28
y = 200
w = 22
h = 22
bitmap = "legendicons_multisub"
frames = 31
rule = "recon_legend"
panel = "recon"
[[screens.planning_plan.widgets]]
kind = "list"
id = 82
x = 26
y = 225
w = 152
h = 73
list_area = [132, 69]
list_colours = ["RSC_PMAP_RECON_TEXTBOX"]
panel = "recon"
[[screens.planning_plan.widgets]]
kind = "list"
id = 83
x = 52
y = 196
w = 125
h = 28
list_area = [110, 28]
list_colours = ["RSC_PMAP_RECONHEADER_TEXTBOX"]
panel = "recon"
"#;
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(toml).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    s.goto("planning_plan");
    let room = RoomPlan { name: "r1".into(), floors: vec![FloorPlan { level: 1.0, height: 0.0, walls: vec![[[0.0, 0.0], [500.0, 0.0]]], ..Default::default() }] };
    let scene = Scene::new(vec![room], &[(1.0, 0.0, vec!["r1".into()])]);
    let mut map = PlanMap::new(&MapInfo::default(), scene);
    map.recon_groups[0] = vec![
        ReconMarker { name: "Amb".into(), title: "Ambassador".into(), desc: "VIP.".into(), points: vec![[100.0, 0.0, 200.0]], primary: true, location_known: false, vehicle: false },
        ReconMarker { name: "Staff".into(), title: "Aide".into(), desc: "Staff.".into(), points: vec![[300.0, 0.0, 400.0]], primary: false, location_known: true, vehicle: false },
    ];
    map.recon_groups[1] = vec![
        ReconMarker { name: "Ter1".into(), title: "Guard".into(), desc: "Armed.".into(), points: vec![[250.0, 0.0, 150.0]], primary: false, location_known: false, vehicle: false },
    ];
    s.plan_map = Some(map);
    s.plan_map_tried = true;

    // Pick hostages (27) with its toggle turned off: stays frame 0, no highlight, empty text boxes
    s.plan_recon_action(19);
    s.plan_recon_action(27);
    assert_eq!(s.plan_map.as_ref().unwrap().recon_highlight, None);
    let drawn = s.draw();
    assert!(drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, frame: 0, .. } if name == "pln_reconicons")));
    assert!(!drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "Ambassador")));

    // Toggle hostages on (19): shows group, picks first marker (P=true, K=false -> frame 0x16), flies camera & highlights
    s.plan_recon_action(19);
    assert!(s.plan_map.as_ref().unwrap().recon_shown[0]);
    assert_eq!(s.plan_map.as_ref().unwrap().recon_highlight, Some((0, 0)));
    let drawn = s.draw();
    assert!(drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, frame: 0x16, .. } if name == "pln_reconicons")));
    assert!(drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "Ambassador")));
    assert!(drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "VIP.")));

    // Step next (31) -> Staff (P=false, K=true -> frame 0x17), step next again wraps -> Ambassador
    s.plan_recon_action(31);
    assert_eq!(s.plan_recon_idx[0], 1);
    assert_eq!(s.plan_map.as_ref().unwrap().recon_highlight, Some((0, 1)));
    let drawn = s.draw();
    assert!(drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, frame: 0x17, .. } if name == "pln_reconicons")));
    assert!(drawn.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "Aide")));
    s.plan_recon_action(31);
    assert_eq!(s.plan_recon_idx[0], 0);
    // Step prev (23) wraps 0 -> 1
    s.plan_recon_action(23);
    assert_eq!(s.plan_recon_idx[0], 1);

    // Step terrorists prev (24) with its toggle turned off -> latches toggle, shows terrorists, frame 0x11
    s.plan_recon_action(20);
    s.plan_recon_action(24);
    assert!(s.plan_recon_on[1] && s.plan_map.as_ref().unwrap().recon_shown[1]);
    assert_eq!(s.plan_map.as_ref().unwrap().recon_highlight, Some((1, 0)));
    let drawn = s.draw();
    assert!(drawn.iter().any(|d| matches!(d, Draw::Bitmap { name, frame: 0x11, .. } if name == "pln_reconicons")));

    // Toggle terrorists off (20) -> hides group and drops highlight
    s.plan_recon_action(20);
    assert!(!s.plan_map.as_ref().unwrap().recon_shown[1]);
    assert_eq!(s.plan_map.as_ref().unwrap().recon_highlight, None);

    // Re-pick hostages (27), leave to ORDERS (17 -> drops highlight), return to RECON (16 -> re-picks hostages)
    s.plan_recon_action(27);
    assert_eq!(s.plan_map.as_ref().unwrap().recon_highlight, Some((0, 1)));
    s.panel = "orders".into();
    s.plan_map.as_mut().unwrap().recon_highlight = None;
    let last = s.plan_recon_row;
    s.plan_recon_pick(last);
    assert_eq!(s.plan_map.as_ref().unwrap().recon_highlight, Some((0, 1)));
}

/// The plan edit shell with a two-level map and three waypoints (x 200 on level 0, 600 and 800 on 1)
fn blink_shell() -> Shell {
    blink_shell_with(&[])
}

fn blink_shell_with(controls: &[(i64, i32)]) -> Shell {
    use crate::map_view::{FloorPlan, RoomPlan};
    use crate::shell::plan_map::{MapInfo, PlanMap, Scene};
    let mut s = plan_edit_shell_with(controls);
    let square = |level: f32, y: f32| {
        let c = [[0.0, 0.0], [1000.0, 0.0], [1000.0, 1000.0], [0.0, 1000.0]];
        let p = |i: usize| [c[i][0], y, c[i][1]];
        FloorPlan { level, height: y, walls: (0..4).map(|i| [c[i], c[(i + 1) % 4]]).collect(), tris: vec![[p(0), p(1), p(2)], [p(0), p(2), p(3)]], ..FloorPlan::default() }
    };
    let scene = Scene::new(
        vec![RoomPlan { name: "a".into(), floors: vec![square(1.0, 0.0), square(2.0, 300.0)] }],
        &[(1.0, 0.0, vec!["a".to_string()]), (2.0, 300.0, vec!["a".to_string()])],
    );
    s.plan_map = Some(PlanMap::new(&MapInfo { zoom: 3000.0, min: 200.0, max: 8000.0, rotation: 0.0, north: 0.0 }, scene));
    let go = |at: [f32; 3]| crate::plan::write::Point::go(at, crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal);
    let pts = vec![go([200.0, 0.0, 200.0]), go([600.0, 300.0, 500.0]), go([800.0, 300.0, 700.0])];
    s.edit_chain(0, |chain, _| {
        *chain = pts;
        Some(())
    });
    // As after a LOAD: BLUE's last waypoint is selected
    s.plan_select_after_load();
    s
}

fn camera_x(s: &Shell) -> f32 {
    s.plan_map.as_ref().unwrap().camera.target[0]
}

#[test]
fn a_click_that_adds_a_waypoint_restarts_the_blink_and_shows_the_marker() {
    let mut s = plan_edit_shell();
    s.plan_router = Some(Box::new(Middle));
    click_at(&mut s, 200.0, 300.0);
    let m = s.plan_map.as_mut().unwrap();
    m.blink_shown = false;
    m.blink_due = std::time::Instant::now();
    click_at(&mut s, 400.0, 300.0);
    let m = s.plan_map.as_ref().unwrap();
    assert!(m.blink_shown, "the new waypoint is drawn: {:?}", plan_points(&s, 0));
    assert!(m.blink_due > std::time::Instant::now() + std::time::Duration::from_millis(400), "a full phase before the first flip");
}

#[test]
fn a_step_shows_the_new_selection_but_does_not_restart_the_blink() {
    let mut s = blink_shell();
    s.plan_map_action(63);
    let due = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let m = s.plan_map.as_mut().unwrap();
    m.blink_shown = false;
    m.blink_due = due;
    s.plan_map_action(66);
    let m = s.plan_map.as_ref().unwrap();
    assert!(m.blink_shown);
    assert_eq!(m.blink_due, due);
}

#[test]
fn previous_and_next_do_nothing_at_the_ends_of_the_chain() {
    let mut s = blink_shell();
    s.plan_map_action(63);
    s.tick(0.25);
    s.plan_map.as_mut().unwrap().camera.target = [900.0, 0.0, 900.0];
    s.plan_map_action(64);
    s.tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(0));
    assert_eq!(camera_x(&s), 900.0, "no centring at the first waypoint");
    s.plan_map_action(67);
    s.tick(0.25);
    s.plan_map.as_mut().unwrap().camera.target = [100.0, 300.0, 100.0];
    s.plan_map_action(66);
    s.tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2));
    assert_eq!(camera_x(&s), 100.0, "no centring at the last waypoint");
}

#[test]
fn play_stops_on_the_frame_it_reaches_the_last_waypoint() {
    let mut s = blink_shell();
    s.plan_map_action(63);
    s.plan_map_action(65);
    s.tick(0.1);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(1));
    assert!(s.plan_map.as_ref().unwrap().playing);
    s.tick(1.0);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2));
    assert!(!s.plan_map.as_ref().unwrap().playing, "stopped on arrival");
    // Pressing play on the last waypoint steps nowhere and stops on the first frame
    s.plan_map_action(65);
    s.tick(0.1);
    assert!(!s.plan_map.as_ref().unwrap().playing);
    assert_eq!(s.plan_map.as_ref().unwrap().selected[0], Some(2));
}

#[test]
fn delete_centres_on_the_new_selection() {
    let mut s = blink_shell();
    s.plan_map.as_mut().unwrap().select(0, Some(2));
    s.plan_map_delete();
    s.tick(0.25);
    let m = s.plan_map.as_ref().unwrap();
    assert_eq!(m.selected[0], Some(1));
    assert_eq!(m.shown, 1);
    assert!((camera_x(&s) - 600.0).abs() < 1.0, "{}", camera_x(&s));
}

#[test]
fn the_blink_follows_the_wall_clock_and_the_frame_tick_flips_it() {
    let mut s = blink_shell();
    s.plan_map.as_mut().unwrap().select(0, Some(0));
    let m = s.plan_map.as_mut().unwrap();
    let t0 = std::time::Instant::now();
    m.blink_due = t0;
    m.blink_shown = true;
    s.plan_map_tick_at(0.016, t0 + std::time::Duration::from_millis(1));
    assert!(!s.plan_map.as_ref().unwrap().blink_shown, "flipped by the shell's frame tick");
    assert_eq!(s.plan_map.as_ref().unwrap().blink_team, 0);
}


// ---------------------------------------------------------------------------------------------
// The CAMPAIGN screen

/// The campaign screen of the extractor's shape, cut down to what the states need
fn campaign_menus() -> String {
    let mut t = String::from("[screens.campaign]\nshell_mode = 10\ntexts = { single_player = \"SPM_SINGLE_PLAYER\", mods = \"SPM_MODS\", campaign = \"SPM_CAMPAIGN\", missions = \"SPM_MISSIONS\", campaign_name = \"SPM_CAMPAIGN_NAME\", recruit = \"SPM_RECRUIT\", veteran = \"SPM_VETERAN\", elite = \"SPM_ELITE\" }\n");
    for id in 0..15 {
        let (x, y) = (30 + 40 * (id % 4), 100 + 30 * (id / 4));
        let radio = if (8..=10).contains(&id) { "bitmap = \"opt_radio_btn\"\nframes = 4\nfont = \"IMPACT14_A\"\ntype = 1\ncolour_normal = \"N\"\ncolour_pressed = \"P\"\ncolour_highlighted = \"H\"\n" } else { "" };
        t += &format!("[[screens.campaign.widgets]]\nkind = \"text_button\"\nid = {id}\nx = {x}\ny = {y}\nw = 30\nh = 20\ntext_key = \"B{id}\"\n{radio}\n");
    }
    t += "[[screens.campaign.widgets]]\nkind = \"edit_box\"\nid = 15\nx = 192\ny = 109\nw = 178\nh = 19\nbitmap = \"sp_edit1\"\n\n";
    for (id, x, y, w, h) in [(16, 25, 61, 146, 133), (17, 184, 70, 195, 100), (18, 184, 202, 195, 137)] {
        t += &format!("[[screens.campaign.widgets]]\nkind = \"list\"\nid = {id}\nx = {x}\ny = {y}\nw = {w}\nh = {h}\nlist_highlight = \"hl\"\nlist_area = [{}, {h}]\nlist_scroll_bitmaps = [\"up\", \"dn\", \"bar\"]\nlist_scrollbar_rect = [180, 0, 9, {h}]\n\n", w - 25);
    }
    t
}

/// A pack `Alpha` of three campaign missions (each with a briefing) in a temporary install, and a
/// folder for the campaign files
fn camp_shell() -> (Shell, tempfile::TempDir, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let write = |rel: &str, text: &str| {
        let p = root.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    let kits = "\"k1.kit\"\t\"k2.kit\"\t\"k3.kit\"\t\"k4.kit\"\t\"k5.kit\"\n";
    let mut lst = String::from("// h\n3\t// total\n3\t// campaign\n");
    for m in ["a01", "a02", "a03"] {
        lst += &format!("\"{m}.mis\"\n\"{m}.brf\"\n\"{m}.int\"\n\"{m}.spl\"\n{kits}");
        write(&format!("mods/Alpha/text/briefing/{m}.brf"), &format!("MSN_{}\n", m.to_uppercase()));
    }
    write("mods/Alpha/mission/mission.lst", &lst);
    write("ModsSettings.txt", "\"\\mods\\Alpha\"\n");
    let mut s = shell_with(&campaign_menus());
    s.assets = assets::Assets::new(DataPath::plain(root.path()));
    s.camp_dir = Some(user.path().to_path_buf());
    (s, root, user)
}

fn camp_roots(s: &Shell) -> crate::campaign_save::SaveRoots {
    crate::campaign_save::SaveRoots::for_pack(&s.assets.dp.root, "Alpha", s.camp_dir.as_ref().unwrap())
}

/// A campaign called `name` at difficulty `d` with a save for each of the first `reached` missions
fn camp_made(s: &Shell, name: &str, d: u32, reached: usize) -> crate::campaign_save::Campaign {
    use crate::campaign_save::*;
    let roots = camp_roots(s);
    let c = new_campaign(&roots, name, d).unwrap();
    for m in ["a01.mis", "a02.mis", "a03.mis"].iter().take(reached) {
        let file = SaveFile { mission: m.to_uppercase(), campaign_file: format!("{}.cmp", c.stem), roster_second: 0, roster: Vec::new(), results: None };
        write_sav(&roots, &c, m, &file).unwrap();
    }
    c
}

fn camp_button(s: &mut Shell, id: i64) {
    s.camp_action(id);
}

/// `camp_shell` with the campaign page as Rogue Spear's file has it: no GAME list, the places its paint reads and
/// the two pictures of its box. The missions have titles, the first two pictures
fn rogue_camp_shell() -> (Shell, tempfile::TempDir, tempfile::TempDir) {
    let (mut s, root, user) = camp_shell();
    let write = |rel: &str, text: &str| {
        let p = root.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    let mut t = campaign_menus().replace("mods = \"SPM_MODS\", ", "");
    let lists = t.find("[[screens.campaign.widgets]]\nkind = \"list\"\nid = 16").unwrap();
    let second = lists + t[lists + 1..].find("[[screens.campaign.widgets]]").unwrap() + 1;
    t.replace_range(lists..second, "");
    t = t.replace("shell_mode = 10\n", "shell_mode = 10\nplaces = { title = [27, 20], header = [268, 72], missions = [268, 194], name_label = [179, 90], dialogue = [171, 85], box = [379, 160], frame = [164, 60] }\n");
    for name in ["empty_picture", "blank_picture"] {
        let fade = if name == "blank_picture" { "fade = { enable = 1, ms = 1000, x = 100 }\n" } else { "" };
        t += &format!("[[screens.campaign.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 387\ny = 176\nw = -1\nh = -1\nbitmap = \"{name}\"\n{fade}\n");
    }
    s.menus.screens.extend(Menus::parse(&t).unwrap().screens);
    write("mods/Alpha/text/briefing/a01.brf", "MSN_A01\nL\nD\nT\n2\n\"p1.bmp\"\n\"p2.bmp\"\n");
    write("data/bitmap/p1.rsb", "");
    write("data/bitmap/p2.rsb", "");
    write("data/text/interface/english/r6_string_table.txt", "MSN_A01 \"M01 Zulu Dawn\"\nMSN_A02 \"M02 Op: Black Star\"\nMSN_A03 \"Coda\"\n");
    s.tables = tables::Tables::load(&s.assets.dp);
    (s, root, user)
}

#[test]
fn rogue_spears_campaign_buttons_stay_and_are_off_while_naming() {
    let (mut s, _root, _user) = one_shot_shell();
    s.goto("campaign");
    let shown = |s: &Shell, id: i64| s.widgets().iter().find(|w| w.id == id && w.kind.is_button()).map(|w| (s.visible(w), s.disabled(w))).unwrap();
    // no campaign: name entry, the campaign buttons shown and dark
    for id in 0..=7 {
        assert_eq!(shown(&s, id), (true, true), "button {id}");
    }
    assert_eq!((shown(&s, 13), shown(&s, 14)), ((true, false), (true, false)));
    // CANCEL with no campaign goes to the main menu
    camp_button(&mut s, 12);
    assert_eq!(s.screen, "main_menu");
    // an older row: LONE WOLF and TERRORIST HUNT are offered
    camp_made(&s, "one", 1, 2);
    s.goto("campaign");
    let older = s.camp_rows(18).iter().position(|r| r.contains("Zulu")).unwrap();
    s.camp_pick_row(18, older);
    assert_eq!(s.camp_pick(18), older);
    for id in [6, 7] {
        assert_eq!(shown(&s, id), (true, false), "button {id}");
    }
    // with a campaign, CANCEL goes back to the lists
    camp_button(&mut s, 1);
    camp_button(&mut s, 12);
    assert_eq!(s.screen, "campaign");
    assert_eq!(shown(&s, 8).0, false);
}

#[test]
fn rogue_spears_missions_are_listed_by_number_and_name() {
    let (mut s, _root, _user) = rogue_camp_shell();
    camp_made(&s, "one", 1, 3);
    s.goto("campaign");
    // sorted by the whole title; a title with a colon loses what stands between its number and the colon
    assert_eq!(s.camp_rows(18), ["Coda", "M01 Zulu Dawn", "M02 Black Star"]);
}

#[test]
fn rogue_spears_mission_pictures_take_turns() {
    let (mut s, _root, _user) = rogue_camp_shell();
    camp_made(&s, "one", 1, 1);
    s.goto("campaign");
    let boxed = |s: &Shell| -> Vec<(String, f32)> { s.draw().into_iter().filter_map(|d| match d { Draw::Bitmap { name, x, y, alpha, .. } if (x, y) == (387.0, 176.0) => Some((name, alpha)), _ => None }).collect() };
    let is = |s: &Shell, front: &str, back: &str, alpha: f32| {
        let got = boxed(s);
        assert_eq!((got.len(), got[0].0.as_str(), got[0].1, got[1].0.as_str()), (2, front, 1.0, back), "{got:?}");
        assert!((got[1].1 - alpha).abs() < 0.02, "{got:?}");
    };
    is(&s, "empty_picture", "blank_picture", 0.0);
    s.tick(0.01);
    is(&s, "blank_picture", "p1", 0.0);
    s.tick(0.5);
    is(&s, "blank_picture", "p1", 0.5);
    s.tick(4.6);
    is(&s, "p1", "p2", 0.0);
    s.tick(5.1);
    is(&s, "p2", "p1", 0.0);
    // not while naming
    camp_button(&mut s, 1);
    s.tick(20.0);
    camp_button(&mut s, 12);
    assert_eq!(boxed(&s)[1].0, "p1");
}

#[test]
fn rogue_spears_campaign_page_is_painted_at_the_files_places() {
    let (mut s, _root, _user) = rogue_camp_shell();
    camp_made(&s, "one", 1, 1);
    s.goto("campaign");
    let at = |s: &Shell, want: &str| s.draw().iter().find_map(|d| match d { Draw::Bitmap { name, x, y, .. } if name == want => Some((*x, *y)), _ => None });
    assert_eq!((at(&s, "sp_camp_list"), at(&s, "sp_image_box")), (Some((164.0, 60.0)), Some((379.0, 160.0))));
    assert_eq!((at(&s, "shell_single_camp_list"), at(&s, "shell_single_game_list")), (None, None));
    camp_button(&mut s, 1);
    assert_eq!((at(&s, "sp_newcamp_dialogue"), at(&s, "sp_image_box")), (Some((171.0, 85.0)), None));
}

fn naming(s: &Shell) -> Option<campaign_ui::Naming> {
    s.camp.as_ref().and_then(|c| c.naming.clone())
}

fn type_camp_name(s: &mut Shell, name: &str) {
    name.chars().for_each(|c| s.typed(c));
}

#[test]
fn a_pack_with_no_campaign_opens_in_name_entry_and_the_lists_follow_the_pack() {
    let (mut s, _r, _u) = camp_shell();
    s.goto("campaign");
    assert_eq!(s.camp.as_ref().unwrap().packs, ["Alpha"]);
    assert_eq!(naming(&s), Some(campaign_ui::Naming::default()), "no campaign: the name box comes up at once");
    assert!(s.camp_typing());
    // CANCEL leaves it for the lists
    camp_button(&mut s, 12);
    assert_eq!(naming(&s), None);
}

#[test]
fn the_last_campaign_and_its_newest_mission_are_selected_on_entry() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "BETA", 1, 3);
    camp_made(&s, "ALPHA", 2, 2);
    s.goto("campaign");
    let c = s.camp.as_ref().unwrap();
    // Sorted by name; the last is BETA, with all three missions reached
    assert_eq!(c.campaigns.iter().map(|k| k.record.name.as_str()).collect::<Vec<_>>(), ["ALPHA", "BETA"]);
    assert_eq!((c.camp, c.rows.len(), c.row), (1, 3, 2));
    assert_eq!(s.camp_rows(17).len(), 2);
}

#[test]
fn a_row_of_the_campaign_list_shows_the_difficulty_letter_and_picking_one_reads_its_missions() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "ALPHA", 2, 1);
    camp_made(&s, "BETA", 0, 3);
    s.goto("campaign");
    for (k, w) in [("SPM_RECRUIT", "RECRUIT"), ("SPM_VETERAN", "VETERAN"), ("SPM_ELITE", "ELITE")] {
        s.tables.strings.insert(k.to_string(), w.to_string());
    }
    // Sorted by name: ALPHA (elite) first, then BETA (recruit)
    assert_eq!(s.camp_rows(17), ["[E] ALPHA", "[R] BETA"]);
    s.camp_pick_row(17, 0);
    assert_eq!(s.camp.as_ref().unwrap().rows.len(), 1, "ALPHA reached one mission");
    s.camp_pick_row(17, 1);
    assert_eq!(s.camp.as_ref().unwrap().rows.len(), 3);
}

#[test]
fn the_buttons_follow_the_row_picked_in_the_missions_list() {
    use campaign_ui::Rights;
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "BETA", 0, 2);
    s.goto("campaign");
    // Two of three reached: the newest row can only be resumed
    assert_eq!(s.camp.as_ref().unwrap().rights(), Rights { resume: true, older: false, practice: false, lone_wolf_hunt: false });
    s.camp_pick_row(18, 0);
    assert_eq!(s.camp.as_ref().unwrap().rights(), Rights { resume: false, older: true, practice: true, lone_wolf_hunt: true }, "an older row is practised, branched, viewed");
    camp_made(&s, "GAMMA", 0, 3);
    s.goto("campaign");
    assert_eq!(s.camp.as_ref().unwrap().rights(), Rights { resume: true, older: true, practice: true, lone_wolf_hunt: true }, "the campaign's last mission does all");
    // An empty campaign: nothing
    let c = s.camp.as_mut().unwrap();
    c.rows.clear();
    assert_eq!(c.rights(), Rights::default());
}

#[test]
fn rr_s_campaign_screen_uses_the_same_rights() {
    // The screen's rights are the one rule the launcher uses, for every row of every campaign size
    let list: Vec<(String, String)> = (0..3).map(|k| (format!("m{k}.mis"), format!("m{k}.brf"))).collect();
    for reached in 0..=3usize {
        for row in 0..reached.max(1) {
            let c = campaign_ui::CampScreen { list: list.clone(), rows: (0..reached).map(|k| (format!("M{k}"), k)).collect(), row, ..Default::default() };
            assert_eq!(c.rights(), crate::campaign_save::rights(row, reached, 3, false), "row {row} of {reached}");
        }
    }
}

#[test]
fn a_name_with_no_letter_or_digit_does_nothing_and_a_taken_name_shows_the_notice() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "RAINBOW", 0, 1);
    s.goto("campaign");
    camp_button(&mut s, 1);
    assert!(s.camp_typing());
    type_camp_name(&mut s, "  !? ");
    camp_button(&mut s, 11);
    assert!(s.prompt.is_none(), "a refused name has no prompt");
    assert_eq!(s.camp.as_ref().unwrap().campaigns.len(), 1, "and nothing is made");
    assert_eq!(naming(&s).unwrap().name, "  !? ");
    // A name a campaign has already, in other letters
    (0..5).for_each(|_| s.backspace());
    type_camp_name(&mut s, "rainBow");
    camp_button(&mut s, 11);
    assert!(s.prompt.as_ref().is_some_and(|p| p.then == campaign_ui::TAKEN));
    assert_eq!(s.camp.as_ref().unwrap().campaigns.len(), 1);
    // Its OK closes the notice; the name stays in the box
    s.activate_prompt(0);
    assert!(s.prompt.is_none());
    assert_eq!(naming(&s).unwrap().name, "rainBow");
}

#[test]
fn a_new_campaign_is_made_at_the_chosen_difficulty_with_mission_zeros_save_and_goes_to_planning() {
    let (mut s, _r, _u) = camp_shell();
    s.goto("campaign");
    s.take_effects();
    camp_button(&mut s, 10);
    assert_eq!(s.camp.as_ref().unwrap().difficulty, 2);
    type_camp_name(&mut s, "My Game");
    camp_button(&mut s, 11);
    let roots = camp_roots(&s);
    let made = crate::campaign_save::list_campaigns(&roots);
    assert_eq!((made.len(), made[0].record.name.as_str(), made[0].record.difficulty, made[0].stem.as_str()), (1, "My Game", 2, "camp0000"));
    let sav = crate::campaign_save::read_sav(&roots, &made[0], "a01.mis").unwrap();
    assert_eq!(sav.campaign_file, "camp0000.cmp");
    assert!(crate::campaign_save::read_sav(&roots, &made[0], "a02.mis").is_err(), "only mission 0 is reached");
    // Planning: this mission has no plan here, so the game starts on the mission at the campaign's difficulty
    let words = starts(&mut s).unwrap();
    assert_eq!(words, ["--mission", "a01", "--difficulty", "hard"]);
    assert_eq!(s.camp_play.as_ref().unwrap().mission, "a01.mis");
}

#[test]
fn delete_asks_then_removes_the_campaign_and_none_left_falls_into_name_entry() {
    let (mut s, _r, _u) = camp_shell();
    let c = camp_made(&s, "ONE", 0, 2);
    s.goto("campaign");
    camp_button(&mut s, 2);
    assert!(s.prompt.as_ref().is_some_and(|p| p.then == campaign_ui::DELETE));
    // NO does nothing
    s.activate_prompt(1);
    assert_eq!(s.camp.as_ref().unwrap().campaigns.len(), 1);
    camp_button(&mut s, 2);
    s.activate_prompt(0);
    let roots = camp_roots(&s);
    assert!(crate::campaign_save::list_campaigns(&roots).is_empty());
    assert!(!roots.user.join(&c.record.folder).exists(), "its folder goes too");
    assert!(naming(&s).is_some(), "none left: name entry");
    let delete = s.menus.screen("campaign").unwrap().widgets.iter().find(|w| w.kind.is_button() && w.id == 2).unwrap().clone();
    assert!(s.disabled(&delete), "and DELETE is dark");
}

#[test]
fn a_branch_copies_the_saves_up_to_the_selected_mission_and_keeps_the_difficulty() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 1, 3);
    s.goto("campaign");
    s.camp_pick_row(18, 1);
    camp_button(&mut s, 3);
    assert!(s.camp_typing());
    type_camp_name(&mut s, "Side");
    camp_button(&mut s, 11);
    assert_eq!(s.screen, "campaign", "a branch does not enter planning");
    let c = s.camp.as_ref().unwrap();
    assert_eq!(c.campaigns.iter().map(|k| k.record.name.as_str()).collect::<Vec<_>>(), ["MAIN", "Side"]);
    let side = &c.campaigns[c.camp];
    assert_eq!((side.record.name.as_str(), side.record.difficulty), ("Side", 1));
    assert_eq!(c.rows.len(), 2, "the missions up to the selected one");
    assert_eq!(c.row, 1);
    assert!(naming(&s).is_none());
}

#[test]
fn resume_goes_to_the_newest_mission_at_the_campaigns_difficulty() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 1, 2);
    s.goto("campaign");
    s.take_effects();
    camp_button(&mut s, 0);
    assert_eq!(starts(&mut s).unwrap(), ["--mission", "a02", "--difficulty", "medium"]);
    assert_eq!(s.camp_play.as_ref().unwrap().mission, "a02.mis");
    // An older row cannot be resumed
    s.goto("campaign");
    s.camp_pick_row(18, 0);
    camp_button(&mut s, 0);
    assert!(starts(&mut s).is_none());
}

#[test]
fn a_saved_roster_is_applied_to_the_operatives_by_actor_file() {
    use crate::campaign_save::RosterEntry;
    use roster_page::Operative;
    let entry = |name: &str, health, available| RosterEntry { name: name.into(), health, wound: 2, carry_a: 0, fatigued: true, carry_b: 1, went_last: true, available };
    let mut ops = vec![
        Operative { actor: "Chavez.act".into(), ..Operative::default() },
        Operative { actor: "Clark.act".into(), ..Operative::default() },
        Operative { actor: "Assault.rsv".into(), reserve: true, ..Operative::default() },
    ];
    let saved = [entry("chavez.act", 1, true), entry("Clark.act", 3, false), entry("Assault.rsv", 0, false), entry("Assault.rsv", 0, true)];
    campaign_ui::apply_saved(&mut ops, &saved);
    assert_eq!((ops[0].health, ops[0].wound, ops[0].fatigued, ops[0].went_before, ops[0].hidden), (1, 2, true, true, false));
    assert_eq!((ops[1].health, ops[1].hidden), (3, true), "not available: not offered; dead stays dead");
    assert!(!ops[2].hidden, "a reserve is always offered");
}

#[test]
fn the_campaign_screen_hides_what_the_state_does_not_show() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 0, 1);
    s.goto("campaign");
    let ws = s.menus.screen("campaign").unwrap().widgets.clone();
    let shown = |s: &Shell, id: i64| ws.iter().any(|w| w.id == id && s.visible(w));
    assert!(shown(&s, 0) && shown(&s, 17) && shown(&s, 18) && !shown(&s, 11) && !shown(&s, 8) && !shown(&s, 15));
    camp_button(&mut s, 1);
    assert!(!shown(&s, 0) && !shown(&s, 17) && !shown(&s, 18) && shown(&s, 11) && shown(&s, 12) && shown(&s, 8) && shown(&s, 15) && shown(&s, 13) && shown(&s, 16));
    // A branch has no difficulty choice
    camp_button(&mut s, 12);
    camp_button(&mut s, 3);
    assert!(shown(&s, 8) && shown(&s, 11), "a branch shows the difficulty radio, dark");
}

#[test]
fn the_main_menus_campaign_opens_the_screen_and_the_pad_and_keys_walk_it() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 0, 2);
    s.take_effects();
    // The main menu's first button is CAMPAIGN
    s.confirm();
    assert_eq!(s.screen, "campaign");
    assert!(s.message.is_none());
    // The focus starts on the GAME list and moves over the other lists and the buttons
    let list_16 = s.focus;
    assert_eq!(s.widgets()[list_16.unwrap()].id, 16);
    let mut seen = std::collections::BTreeSet::new();
    for dir in [Dir::Right, Dir::Down, Dir::Down, Dir::Left, Dir::Down, Dir::Down, Dir::Right, Dir::Up, Dir::Left, Dir::Left] {
        s.nav(dir);
        seen.insert(s.widgets()[s.focus.unwrap()].id);
    }
    assert!(seen.len() >= 3 && seen.iter().any(|id| (0..=14).contains(id)), "{seen:?}");
    // Back from the lists goes to the main menu
    s.back();
    assert_eq!(s.screen, "main_menu");
}

#[test]
fn back_leaves_name_entry_like_cancel_and_return_is_enter() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 0, 1);
    s.goto("campaign");
    camp_button(&mut s, 1);
    type_camp_name(&mut s, "New");
    s.back();
    assert_eq!((s.screen.as_str(), naming(&s)), ("campaign", None));
    camp_button(&mut s, 1);
    type_camp_name(&mut s, "Two");
    s.enter();
    assert_eq!(crate::campaign_save::list_campaigns(&camp_roots(&s)).len(), 2, "Return in the box is the ENTER button");
}

// ---------------------------------------------------------------- the campaign screen's second pass

fn camp_widget(s: &Shell, id: i64) -> Widget {
    s.menus.screen("campaign").unwrap().widgets.iter().find(|w| w.kind.is_button() && w.id == id).unwrap().clone()
}

fn camp_colours(s: &mut Shell) {
    for (k, c) in [("N", [100, 80, 40]), ("P", [230, 230, 230]), ("H", [248, 192, 0])] {
        s.tables.colours.insert(k.to_string(), c);
    }
}

/// The picture frames and the label draws of the three radio buttons
fn radio_draws(s: &Shell) -> (Vec<(u32, f32, f32)>, Vec<(String, f32, f32, Rgb)>) {
    let out = s.draw();
    let frames = out.iter().filter_map(|d| match d {
        Draw::Bitmap { name, frame, x, y, .. } if name == "opt_radio_btn" => Some((*frame, *x, *y)),
        _ => None,
    }).collect();
    let labels = out.iter().filter_map(|d| match d {
        Draw::Text { font, text, x, y, colour, .. } if font == "IMPACT14_A" && ["B8", "B9", "B10"].contains(&text.as_str()) => Some((text.clone(), *x, *y, *colour)),
        _ => None,
    }).collect();
    (frames, labels)
}

#[test]
fn the_difficulty_is_veteran_on_every_visit_to_the_screen() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 2, 1);
    s.goto("campaign");
    assert_eq!(s.camp.as_ref().unwrap().difficulty, 1);
    camp_button(&mut s, 1);
    camp_button(&mut s, 10);
    assert_eq!(s.camp.as_ref().unwrap().difficulty, 2);
    s.goto("main_menu");
    s.goto("campaign");
    assert_eq!(s.camp.as_ref().unwrap().difficulty, 1, "no memory between visits");
}

#[test]
fn a_branch_shows_the_radio_dark_and_a_new_always_opens_it_usable_with_veteran_checked() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 2, 2);
    s.goto("campaign");
    camp_button(&mut s, 3);
    for id in 8..=10 {
        let w = camp_widget(&s, id);
        assert!(s.visible(&w) && s.disabled(&w), "branch: radio {id} shown and dark");
    }
    assert_eq!(s.camp.as_ref().unwrap().difficulty, 2, "the source's difficulty");
    camp_button(&mut s, 12);
    camp_button(&mut s, 1);
    for id in 8..=10 {
        let w = camp_widget(&s, id);
        assert!(s.visible(&w) && !s.disabled(&w), "new: radio {id} usable");
    }
    assert_eq!(s.camp.as_ref().unwrap().difficulty, 1);
}

#[test]
fn the_radio_is_a_13_pixel_box_and_its_label_at_19_in_the_notes_colours() {
    let (mut s, _r, _u) = camp_shell();
    s.goto("campaign");
    camp_colours(&mut s);
    // No campaign: name entry for a new one, VETERAN checked
    let (frames, labels) = radio_draws(&s);
    let th = s.assets.text_height("IMPACT14_A");
    let at = |id: i64| (camp_widget(&s, id).x as f32, camp_widget(&s, id).y as f32);
    assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [0, 1, 0], "unchecked 0, checked 1");
    for (k, id) in (8..=10).enumerate() {
        let (x, y) = at(id);
        assert_eq!((frames[k].1, frames[k].2), (x, y + 1.0), "the box sits one line down in its 16 high button");
        assert_eq!((labels[k].1, labels[k].2), (x + 19.0, y + ((16.0 - th) / 2.0).round()));
    }
    assert_eq!(labels.iter().map(|l| l.3).collect::<Vec<_>>(), [[100, 80, 40], [230, 230, 230], [100, 80, 40]], "checked: the pressed colour");
    assert_eq!(camp_widget(&s, 8).w, 133);
    assert_eq!(camp_widget(&s, 8).h, 16);
}

#[test]
fn a_dark_radio_shows_frame_three_and_its_label_in_half_the_normal_colour() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 1, 2);
    s.goto("campaign");
    camp_colours(&mut s);
    camp_button(&mut s, 3);
    let (frames, labels) = radio_draws(&s);
    assert_eq!(frames.iter().map(|f| f.0).collect::<Vec<_>>(), [3, 3, 3]);
    assert_eq!(labels.iter().map(|l| l.3).collect::<Vec<_>>(), [[50, 40, 20]; 3]);
}

#[test]
fn the_hunt_buttons_are_never_shown_and_practice_is_dark_only_for_the_row() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 0, 3);
    s.goto("campaign");
    for id in [6, 7] {
        assert!(!s.visible(&camp_widget(&s, id)), "button {id} is not offered");
    }
    s.camp_pick_row(18, 0);
    assert!(!s.disabled(&camp_widget(&s, 4)));
}

#[test]
fn new_turns_the_three_prompts_back_on_by_their_settings() {
    let (mut s, _r, _u) = camp_shell();
    s.goto("campaign");
    s.take_effects();
    type_camp_name(&mut s, "P");
    camp_button(&mut s, 11);
    let fx = s.take_effects();
    for line in ["prompt_default_plan 1", "prompt_execute 1", "start_prompt 1"] {
        assert!(fx.contains(&Effect::Cvar(line.to_string())), "{line} in {fx:?}");
    }
}

#[test]
fn list_text_is_fixed_pitch_and_the_scroll_bar_shows_only_when_the_rows_overflow() {
    let (mut s, _r, _u) = camp_shell();
    for n in 0..3 {
        camp_made(&s, &format!("C{n}"), 1, 1);
    }
    s.goto("campaign");
    let out = s.draw();
    let bar = |out: &[Draw]| out.iter().filter(|d| matches!(d, Draw::Bitmap { name, .. } if name == "up")).count();
    // The campaigns' list is 100 high: 5 rows of 17; three campaigns fit
    assert_eq!(bar(&out), 0, "no overflow, no bar");
    let xs: Vec<f32> = out.iter().filter_map(|d| match d {
        Draw::Text { text, x, y, .. } if text.len() == 1 && *y == 70.0 => Some(*x),
        _ => None,
    }).collect();
    assert!(xs.len() >= 4 && xs[0] == 184.0 && xs.windows(2).all(|p| (p[1] - p[0]) % 8.0 == 0.0), "one glyph at a time, on an 8 pixel pitch: {xs:?}");
    for n in 3..6 {
        camp_made(&s, &format!("C{n}"), 1, 1);
    }
    s.camp_load_campaigns(None);
    assert!(bar(&s.draw()) > 0, "six rows overflow five");
}

#[test]
fn a_new_campaigns_roster_is_the_actor_files_by_search_order_each_reserve_eight_times_and_nobody_available() {
    let (mut s, root, _u) = camp_shell();
    for (rel, text) in [("mods/Alpha/actor/b.act", "x"), ("mods/Alpha/actor/A.act", "x"), ("mods/Alpha/actor/Rsrv.rsv", "x"), ("data/actor/z.act", "x")] {
        let p = root.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    s.goto("campaign");
    type_camp_name(&mut s, "R");
    camp_button(&mut s, 11);
    let roots = camp_roots(&s);
    let made = crate::campaign_save::list_campaigns(&roots);
    let sav = crate::campaign_save::read_sav(&roots, &made[0], "a01.mis").unwrap();
    // data (the base) first, then the pack; names in capitals' order inside a folder
    let names: Vec<&str> = sav.roster.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["z.act", "A.act", "b.act", "Rsrv.rsv", "Rsrv.rsv", "Rsrv.rsv", "Rsrv.rsv", "Rsrv.rsv", "Rsrv.rsv", "Rsrv.rsv", "Rsrv.rsv"]);
    assert_eq!(sav.roster_second, 3, "the number of actor files");
    assert!(sav.roster.iter().all(|e| !e.available && e.health == 0 && e.wound == 0 && !e.fatigued && !e.went_last && e.carry_b == 1));
}

#[test]
fn a_saved_roster_is_applied_by_place_whatever_the_names_say() {
    use crate::campaign_save::RosterEntry;
    let entry = |name: &str, health, available| RosterEntry { name: name.into(), health, wound: 0, carry_a: 0, fatigued: false, carry_b: 1, went_last: false, available };
    let slots = ["A.act", "B.act", "R.rsv", "R.rsv"].iter().enumerate().map(|(k, f)| roster_page::Slot { file: f.to_string(), reserve: f.ends_with("rsv"), copy: k.saturating_sub(2) }).collect::<Vec<_>>();
    let saved = [entry("Other.act", 1, true), entry("Another.act", 3, false), entry("X.rsv", 0, false), entry("X.rsv", 0, true), entry("Extra.act", 2, true)];
    let placed = roster_page::by_position(&slots, &saved);
    assert_eq!(placed.iter().map(|e| (e.name.as_str(), e.health, e.available)).collect::<Vec<_>>(), [("A.act", 1, true), ("B.act", 3, false), ("R.rsv", 0, false), ("R.rsv", 0, true), ("Extra.act", 2, true)]);
}

#[test]
fn the_campaign_state_can_be_restored_in_branch_name_entry() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "MAIN", 2, 2);
    s.restore("campaign:branch:Side");
    assert_eq!(naming(&s), Some(campaign_ui::Naming { branch: true, name: "Side".to_string() }));
    s.restore("campaign:new");
    assert_eq!(naming(&s), Some(campaign_ui::Naming::default()));
}

// ---------------------------------------------------------------------------- campaign flow: planning entry, saves, continue

/// Two operatives (stamina 82 and 50) in the pack, and a02 with a roster modifier that adds the second and
/// five weeks since the last mission
fn camp_roster_files(root: &std::path::Path) {
    let write = |rel: &str, text: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write("mods/Alpha/actor/a.act", "\"Al Ace\"\t// actor name\n82\t// stamina\n");
    write("mods/Alpha/actor/b.act", "\"Bo Bee\"\t// actor name\n50\t// stamina\n");
    write("mods/Alpha/mission/a02.mis", "x\n\n// Roster modifiers\n0\n0\n1\t// Number operatives to add\n\"Bee, Bo\"\n0\t// Number to remove\n\n5\t// Number of weeks since last mission\n");
}

fn camp_entry(name: &str, health: u32, wound: u32, available: bool) -> crate::campaign_save::RosterEntry {
    crate::campaign_save::RosterEntry { name: name.into(), health, wound, carry_a: 4, fatigued: true, carry_b: 1, went_last: false, available }
}

/// A campaign with a save for each of the first `reached` missions holding `roster`
fn camp_with_roster(s: &Shell, reached: usize, roster: &[crate::campaign_save::RosterEntry]) -> crate::campaign_save::Campaign {
    use crate::campaign_save::*;
    let roots = camp_roots(s);
    let c = new_campaign(&roots, "MAIN", 1).unwrap();
    for m in ["a01.mis", "a02.mis", "a03.mis"].iter().take(reached) {
        let file = SaveFile { mission: m.to_uppercase(), campaign_file: format!("{}.cmp", c.stem), roster_second: 2, roster: roster.to_vec(), results: None };
        write_sav(&roots, &c, m, &file).unwrap();
    }
    c
}

#[test]
fn resume_enters_planning_with_the_saved_roster_healed_by_the_weeks_and_the_missions_modifiers() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    camp_with_roster(&s, 2, &[camp_entry("a.act", 2, 7, true), camp_entry("b.act", 0, 0, false)]);
    s.goto("campaign");
    s.take_effects();
    camp_button(&mut s, 0);
    assert_eq!(s.camp_play.as_ref().unwrap().mission, "a02.mis");
    assert_eq!(s.roster_mods.as_ref().map(|m| m.weeks), Some(5));
    let ops = s.offered();
    // Wound 7 less 5 weeks is 2, under his stamina 82 / 10: wounded; rested
    assert_eq!((ops[0].health, ops[0].wound, ops[0].fatigued, ops[0].hidden), (1, 2, false, false));
    // Not available as saved, added by the mission
    assert!(!ops[1].hidden);
}

#[test]
fn the_action_start_saves_the_roster_as_planning_offered_it_and_keeps_the_plan_in_the_campaign() {
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 2, 7, true), camp_entry("b.act", 0, 0, false)]);
    s.goto("campaign");
    camp_button(&mut s, 0);
    let (offered_a, offered_b) = (s.offered()[0].clone(), s.offered()[1].clone());
    let plan = user.path().join("milestone.pln");
    std::fs::write(&plan, "the plan").unwrap();
    s.camp_action_start(&plan);
    let sav = crate::campaign_save::read_sav(&camp_roots(&s), &c, "a02.mis").unwrap();
    let state = |e: &crate::campaign_save::RosterEntry| (e.health, e.wound, e.fatigued, e.available);
    assert_eq!(state(&sav.roster[0]), (offered_a.health as u32, offered_a.wound, offered_a.fatigued, !offered_a.hidden));
    assert_eq!(state(&sav.roster[1]), (offered_b.health as u32, offered_b.wound, offered_b.fatigued, !offered_b.hidden));
    assert_eq!(sav.roster[0].carry_a, 1, "4 less five weeks of a half is 1.5, truncated");
    assert_eq!((sav.mission.as_str(), sav.results.is_none(), sav.roster[0].name.as_str()), ("A02.MIS", true, "a.act"));
    assert_eq!(std::fs::read_to_string(camp_roots(&s).user.join(&c.record.folder).join("mileston.pln")).unwrap(), "the plan");
}

#[test]
fn practice_plans_the_selected_mission_outside_the_campaign_and_saves_nothing() {
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 2, 7, true), camp_entry("b.act", 0, 0, false)]);
    s.goto("campaign");
    s.camp_pick_row(18, 0);
    s.take_effects();
    s.cm_difficulty = 2;
    camp_button(&mut s, 4);
    assert_eq!(s.cm_difficulty, 2, "the custom mission screen keeps its own choice");
    let play = s.camp_play.clone().unwrap();
    assert!(play.practice && play.file.is_none() && s.camp_saved.is_none() && s.roster_mods.is_none());
    assert_eq!(starts(&mut s).unwrap(), ["--mission", "a01", "--difficulty", "medium"], "the selected campaign's difficulty");
    // Everyone healthy and offered
    assert!(s.offered().iter().all(|o| o.health == 0 && !o.hidden && !o.fatigued));
    s.camp_action_start(&user.path().join("none.pln"));
    let sav = crate::campaign_save::read_sav(&camp_roots(&s), &c, "a01.mis").unwrap();
    assert_eq!(sav.roster[0].wound, 7, "the save is as it was");
    assert!(!camp_roots(&s).user.join(&c.record.folder).join("mileston.pln").exists());
    assert_eq!(s.camp_return_state(), "campaign:at:Alpha:camp0000", "a game from a practice has no mission to continue");
}

#[test]
fn practice_deletes_mileston_and_keeps_our_copy() {
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    camp_with_roster(&s, 2, &[camp_entry("a.act", 2, 7, true), camp_entry("b.act", 0, 0, false)]);
    s.plan_root = Some(user.path().to_path_buf());
    let path = crate::plan::write::milestone_in(user.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "the plan").unwrap();
    s.goto("campaign");
    s.camp_pick_row(18, 0);
    camp_button(&mut s, 4);
    assert!(s.camp_play.as_ref().is_some_and(|p| p.practice), "the practice started");
    assert!(!path.exists(), "the milestone plan is deleted");
    assert_eq!(std::fs::read_to_string(crate::plan::last_played::path(user.path())).unwrap(), "the plan");
}

#[test]
fn practice_starts_rr_with_the_practice_state() {
    // The launcher's PRACTICE MISSION: rr started on `campaign:practice:PACK:FOLDER:MISSION` practises that mission as
    // the screen's PRACTICE does, the milestone plan deleted first
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 2, 7, true), camp_entry("b.act", 0, 0, false)]);
    s.plan_root = Some(user.path().to_path_buf());
    let path = crate::plan::write::milestone_in(user.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "the plan").unwrap();
    s.take_effects();
    s.restore(&format!("campaign:practice:Alpha:{}:a01.mis", c.record.folder));
    let play = s.camp_play.clone().expect("the practice started");
    assert!(play.practice && play.file.is_none(), "a practice, nothing read from the campaign's saves");
    assert_eq!((play.pack.as_str(), play.mission.as_str()), ("Alpha", "a01.mis"));
    assert!(!path.exists(), "the milestone plan is deleted");
    assert_eq!(starts(&mut s).unwrap(), ["--mission", "a01", "--difficulty", "medium"], "the campaign's difficulty");
    assert_eq!(s.camp_return_state(), "campaign:at:Alpha:camp0000");
    // The newest mission of the unfinished campaign cannot be practised: nothing starts
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.restore("campaign:practice:Alpha:camp0000:a02.mis");
    assert!(s.camp_play.is_none());
}

/// A plan of one man, `Own, Man`, on team 1 with one start and one step: the squad a launcher hands rr
const SQUAD_PLAN: &str = "a.map\nA\nA02.MIS\n1\n\"TeamMember0\" \"Own, Man\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n";

#[test]
fn rr_plays_a_campaign_mission_from_a_given_plan_and_writes_its_sav() {
    // The launcher's PLAY in a campaign: rr started on `campaign:play:PACK:FOLDER:MISSION:<plan file>` enters the mission
    // as RESUME does and goes to action from that plan, so its own campaign code writes the mission's save at the start
    // of the action, and a won mission's CONTINUE reaches the next mission
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 2, 7, true), camp_entry("b.act", 0, 0, false)]);
    s.plan_root = Some(user.path().to_path_buf());
    let squad = user.path().join("squad.pln");
    std::fs::write(&squad, SQUAD_PLAN).unwrap();
    s.take_effects();
    s.restore(&format!("campaign:play:Alpha:{}:a02.mis:{}", c.record.folder, squad.display()));
    let play = s.camp_play.clone().expect("the campaign mission is entered");
    assert!(!play.practice && play.file.is_some(), "a campaign mission, its save read");
    let words = starts(&mut s).expect("the action starts at once");
    assert_eq!(words[..4], ["--mission", "a02", "--difficulty", "medium"], "the campaign's difficulty");
    assert_eq!(words[4], "--plan");
    let played = crate::plan::read(std::path::Path::new(&words[5])).unwrap();
    assert_eq!(played.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Own, Man"], "the given plan is the one played");
    // rr's own action start: the save written again with the roster as the action starts it, the plan kept in the campaign
    let roots = camp_roots(&s);
    let sav = crate::campaign_save::read_sav(&roots, &c, "a02.mis").unwrap();
    assert_eq!(sav.roster[0].carry_a, 1, "the weeks rule applied as the action started");
    assert!(roots.user.join(&c.record.folder).join("mileston.pln").is_file(), "the plan is kept in the campaign");
    assert_eq!(s.camp_return_state(), "campaign:at:Alpha:camp0000:a02.mis");
    // A scripted win: CONTINUE saves the mission's results and reaches the next mission
    won_team(&mut s, &[("Ace, Al", debrief::Health::Whole)]);
    let next = s.campaign_continue(&s.camp_return_state());
    assert_eq!(next.as_deref(), Some("campaign:plan:Alpha:camp0000:a03.mis"));
    assert!(crate::campaign_save::read_sav(&roots, &c, "a02.mis").unwrap().results.is_some(), "the mission's save holds its results");
    assert!(crate::campaign_save::read_sav(&roots, &c, "a03.mis").is_ok(), "the next mission is reached");
    // A plan that cannot be read starts nothing
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.plan_root = Some(user.path().to_path_buf());
    s.take_effects();
    s.restore(&format!("campaign:play:Alpha:camp0000:a02.mis:{}", user.path().join("none.pln").display()));
    assert!(starts(&mut s).is_none(), "no plan, no start");
}

/// The squad plan of `SQUAD_PLAN` for the mission file `mission`
fn squad_plan_for(mission: &str) -> String {
    SQUAD_PLAN.replacen("A02.MIS", mission, 1)
}

#[test]
fn a_campaign_play_never_takes_the_custom_screens_terrorist_count() {
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.plan_root = Some(user.path().to_path_buf());
    let squad = user.path().join("squad.pln");
    std::fs::write(&squad, SQUAD_PLAN).unwrap();
    // The custom mission screen's stepper is on a type that takes a count
    assert!(s.cm_takes_terrorists());
    s.take_effects();
    s.restore(&format!("campaign:play:Alpha:{}:a02.mis:{}", c.record.folder, squad.display()));
    let words = starts(&mut s).expect("the action starts");
    assert!(!words.iter().any(|w| w == "--terrorists"), "{words:?}");
}

#[test]
fn a_campaign_watch_state_starts_the_mission_in_watch_mode() {
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.plan_root = Some(user.path().to_path_buf());
    let squad = user.path().join("squad.pln");
    std::fs::write(&squad, SQUAD_PLAN).unwrap();
    s.take_effects();
    s.restore(&format!("campaign:watch:Alpha:{}:a02.mis:{}", c.record.folder, squad.display()));
    let words = starts(&mut s).expect("the action starts");
    assert!(words.iter().any(|w| w == "--observe"), "{words:?}");
    assert_eq!(s.camp_return_state(), "campaign:at:Alpha:camp0000:a02.mis", "the game comes back to the campaign mission");
    // The play state starts as the player
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.plan_root = Some(user.path().to_path_buf());
    std::fs::write(&squad, SQUAD_PLAN).unwrap();
    s.take_effects();
    s.restore(&format!("campaign:play:Alpha:camp0000:a02.mis:{}", squad.display()));
    assert!(!starts(&mut s).unwrap().iter().any(|w| w == "--observe"));
}

#[test]
fn a_plan_path_with_an_at_sign_reaches_the_campaign_play() {
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.plan_root = Some(user.path().to_path_buf());
    let dir = user.path().join("me@home");
    std::fs::create_dir_all(&dir).unwrap();
    let squad = dir.join("squad.pln");
    std::fs::write(&squad, SQUAD_PLAN).unwrap();
    s.take_effects();
    s.restore(&format!("campaign:play:Alpha:{}:a02.mis:{}", c.record.folder, squad.display()));
    let words = starts(&mut s).expect("the plan with an @ in its path is played");
    let played = crate::plan::read(std::path::Path::new(&words[5])).unwrap();
    assert_eq!(played.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Own, Man"]);
}

#[test]
fn a_launch_state_for_a_campaign_that_is_gone_starts_and_saves_nothing() {
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.plan_root = Some(user.path().to_path_buf());
    let squad = user.path().join("squad.pln");
    std::fs::write(&squad, SQUAD_PLAN).unwrap();
    let before = std::fs::read(camp_roots(&s).user.join(&c.record.folder).join("a02.sav")).unwrap();
    for state in [format!("campaign:play:Alpha:camp0042:a02.mis:{}", squad.display()), "campaign:plan:Alpha:camp0042:a02.mis".to_string(), "campaign:practice:Alpha:camp0042:a01.mis".to_string()] {
        s.take_effects();
        s.restore(&state);
        assert!(starts(&mut s).is_none(), "{state}: no other campaign is played in its place");
        assert!(s.camp_play.is_none(), "{state}");
    }
    assert_eq!(std::fs::read(camp_roots(&s).user.join(&c.record.folder).join("a02.sav")).unwrap(), before, "camp0000 is untouched");
}

#[test]
fn a_plan_for_another_mission_is_not_played() {
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.plan_root = Some(user.path().to_path_buf());
    let squad = user.path().join("squad.pln");
    std::fs::write(&squad, squad_plan_for("A01.MIS")).unwrap();
    let before = std::fs::read(camp_roots(&s).user.join(&c.record.folder).join("a02.sav")).unwrap();
    s.take_effects();
    s.restore(&format!("campaign:play:Alpha:{}:a02.mis:{}", c.record.folder, squad.display()));
    assert!(starts(&mut s).is_none(), "a01's plan is not played on a02");
    assert!(s.message.is_some(), "and says why");
    assert_eq!(std::fs::read(camp_roots(&s).user.join(&c.record.folder).join("a02.sav")).unwrap(), before);
}

#[test]
#[cfg(unix)]
fn an_action_start_whose_save_cannot_be_written_does_not_start() {
    use std::os::unix::fs::PermissionsExt;
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.plan_root = Some(user.path().to_path_buf());
    let squad = user.path().join("squad.pln");
    std::fs::write(&squad, SQUAD_PLAN).unwrap();
    let folder = camp_roots(&s).user.join(&c.record.folder);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    s.take_effects();
    s.restore(&format!("campaign:play:Alpha:{}:a02.mis:{}", c.record.folder, squad.display()));
    let started = starts(&mut s);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(started.is_none(), "no game starts on a save that was not written");
    assert!(s.message.is_some(), "the failure is said");
}

#[test]
fn replaying_a_finished_campaigns_last_mission_keeps_its_results_until_it_is_won_again() {
    use crate::campaign_save::*;
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 3, &[camp_entry("a.act", 0, 0, true)]);
    let roots = camp_roots(&s);
    let mut last = read_sav(&roots, &c, "a03.mis").unwrap();
    last.results = Some(vec![9, 9]);
    write_sav(&roots, &c, "a03.mis", &last).unwrap();
    s.plan_root = Some(user.path().to_path_buf());
    let squad = user.path().join("squad.pln");
    std::fs::write(&squad, squad_plan_for("A03.MIS")).unwrap();
    s.take_effects();
    s.restore(&format!("campaign:play:Alpha:{}:a03.mis:{}", c.record.folder, squad.display()));
    assert!(starts(&mut s).is_some());
    assert_eq!(read_sav(&roots, &c, "a03.mis").unwrap().results, Some(vec![9, 9]), "the results of the win before stay");
}

#[test]
fn continue_that_cannot_write_the_next_save_changes_nothing() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 1, &[camp_entry("a.act", 0, 0, true)]);
    let roots = camp_roots(&s);
    // A folder with a file in it stands where a02's save goes
    std::fs::create_dir_all(roots.user.join(&c.record.folder).join("a02.sav").join("x")).unwrap();
    won_team(&mut s, &[("Ace, Al", debrief::Health::Wounded)]);
    assert!(s.campaign_continue_why("campaign:at:Alpha:camp0000:a01.mis").is_err());
    assert!(crate::campaign_save::read_sav(&roots, &c, "a01.mis").unwrap().results.is_none(), "a01's save is as it was");
}

#[test]
fn the_launchers_practice_targets_the_mission_by_its_list_place_whatever_its_name() {
    // a01 is called ZULU and a02 ALPHA: rr's MISSIONS rows sort them ALPHA, ZULU, but a02 is the newest reached
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    std::fs::write(root.path().join("mods/Alpha/text/briefing/a01.brf"), "ZULU\n").unwrap();
    std::fs::write(root.path().join("mods/Alpha/text/briefing/a02.brf"), "ALPHA\n").unwrap();
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.plan_root = Some(user.path().to_path_buf());
    s.take_effects();
    s.restore(&format!("campaign:practice:Alpha:{}:a01.mis", c.record.folder));
    let play = s.camp_play.clone().expect("a01 is an older mission: it is practised");
    assert_eq!((play.mission.as_str(), play.practice), ("a01.mis", true));
    // a02 is the newest: no practice
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    std::fs::write(root.path().join("mods/Alpha/text/briefing/a01.brf"), "ZULU\n").unwrap();
    std::fs::write(root.path().join("mods/Alpha/text/briefing/a02.brf"), "ALPHA\n").unwrap();
    camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true)]);
    s.restore("campaign:practice:Alpha:camp0000:a02.mis");
    assert!(s.camp_play.is_none());
}

#[test]
fn a_game_from_a_campaign_mission_comes_back_to_its_campaign_and_planning_is_restored_from_its_state() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    camp_with_roster(&s, 2, &[camp_entry("a.act", 0, 0, true), camp_entry("b.act", 0, 0, true)]);
    s.goto("campaign");
    camp_button(&mut s, 0);
    assert_eq!(s.camp_return_state(), "campaign:at:Alpha:camp0000:a02.mis");
    s.restore("campaign:at:Alpha:camp0000:a02.mis");
    assert_eq!(s.screen, "campaign");
    assert_eq!(s.camp.as_ref().unwrap().selected_campaign().map(|k| k.record.folder.as_str()), Some("camp0000"));
    s.take_effects();
    s.restore("campaign:plan:Alpha:camp0000:a01.mis");
    assert_eq!(s.camp_play.as_ref().unwrap().mission, "a01.mis");
    assert_eq!(starts(&mut s).unwrap(), ["--mission", "a01", "--difficulty", "medium"]);
}

fn won_team(s: &mut Shell, team: &[(&str, debrief::Health)]) {
    let mut d = debrief(debrief::Outcome::Success, false);
    d.team = team.iter().map(|(n, h)| debrief::Operative { name: n.to_string(), health: *h, ..Default::default() }).collect();
    s.debrief = Some(d);
}

#[test]
fn continue_after_a_won_campaign_mission_saves_the_results_and_the_next_missions_roster() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let mut was = camp_entry("a.act", 0, 0, true);
    was.went_last = true;
    let c = camp_with_roster(&s, 1, &[was, camp_entry("b.act", 0, 0, true)]);
    won_team(&mut s, &[("Bee, Bo", debrief::Health::Wounded)]);
    s.debrief.as_mut().unwrap().team[0].fatigued = true;
    let state = s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis");
    assert_eq!(state.as_deref(), Some("campaign:plan:Alpha:camp0000:a02.mis"));
    let roots = camp_roots(&s);
    let next = crate::campaign_save::read_sav(&roots, &c, "a02.mis").unwrap();
    assert_eq!((next.mission.as_str(), next.results.is_none()), ("A02.MIS", true));
    // Who went is this mission's team alone, with the fatigue it was rolled; his health is the results'
    assert_eq!((next.roster[0].went_last, next.roster[0].health), (false, 0));
    assert_eq!((next.roster[1].went_last, next.roster[1].health, next.roster[1].fatigued), (true, 1, true));
    // The mission's own save now holds its results, with the roster as the mission ended
    let own = crate::campaign_save::read_sav(&roots, &c, "a01.mis").unwrap();
    let results = crate::campaign_save::Results::parse(own.results.as_ref().unwrap()).unwrap();
    assert_eq!((results.won, results.members.len(), results.members[0].name.as_str(), results.members[0].health), (true, 1, "Bo Bee", 1));
    assert_eq!((own.roster[0].went_last, own.roster[1].went_last), (false, true));
}

#[test]
fn a_member_who_carried_a_wound_takes_one_more_and_the_wound_limit_downs_him() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    // Bo Bee's stamina is 50: two wounds put him down. He carried one.
    let c = camp_with_roster(&s, 1, &[camp_entry("a.act", 0, 0, true), camp_entry("b.act", 0, 1, true)]);
    won_team(&mut s, &[("Bee, Bo", debrief::Health::Wounded), ("Ace, Al", debrief::Health::Whole)]);
    s.debrief.as_mut().unwrap().team[0].wounds = 2;
    s.debrief.as_mut().unwrap().team[0].leg_wounds = 1;
    s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis").unwrap();
    let next = crate::campaign_save::read_sav(&camp_roots(&s), &c, "a02.mis").unwrap();
    let bee = &next.roster[1];
    assert_eq!((bee.wound, bee.carry_a, bee.health), (1 + 3, 4 + 1, 2), "his two wounds and the carried one added to the tally, his leg wound, incapacitated at the limit of 3");
    assert_eq!((next.roster[0].wound, next.roster[0].health), (0, 0), "Al took nothing");
}

#[test]
fn ten_wounds_kill_and_a_name_is_matched_exactly_and_the_first_entry_takes_it() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 1, &[camp_entry("a.act", 0, 0, true), camp_entry("b.act", 0, 0, true)]);
    won_team(&mut s, &[("ace, al", debrief::Health::Wounded), ("Ace, Al", debrief::Health::Whole)]);
    s.debrief.as_mut().unwrap().team[1].wounds = 10;
    s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis").unwrap();
    let next = crate::campaign_save::read_sav(&camp_roots(&s), &c, "a02.mis").unwrap();
    assert_eq!((next.roster[0].health, next.roster[0].wound), (3, 10), "the other case matched nothing");
}

/// A roster as the game's files make it: the actor files name a man first name first (the plan writes him
/// the other way round), one with an accent, and a reserve
fn real_roster_files(root: &std::path::Path) {
    camp_roster_files(root);
    let actor = root.join("mods/Alpha/actor");
    std::fs::write(actor.join("a.act"), "\"Domingo Chavez\"\t// actor name\n85\t// stamina\n").unwrap();
    std::fs::write(actor.join("b.act"), b"\"Andr\xe9 No\xeb\"\t// actor name\n100\n0\n0\n0\n0\n85\t// stamina\n").unwrap();
    std::fs::write(actor.join("r.rsv"), "\"Reserve\"\t// actor name\n0\t// health\n0\n0\n0\n0\n0\t// stamina\n").unwrap();
}

#[test]
fn a_mans_wound_death_and_fatigue_reach_the_roster_by_the_name_the_results_give_him() {
    use crate::sim::squad::caption_name;
    let (mut s, root, _u) = camp_shell();
    real_roster_files(root.path());
    let mut roster = vec![camp_entry("a.act", 0, 0, true), camp_entry("b.act", 0, 0, true)];
    roster.extend((0..roster_page::RESERVE_COPIES).map(|_| camp_entry("r.rsv", 0, 0, true)));
    roster.iter_mut().for_each(|e| e.fatigued = false);
    let c = camp_with_roster(&s, 1, &roster);
    // The names as the results have them: what `name_of` makes of the plan's
    let (chavez, noel, reserve) = (caption_name("Chavez, Domingo"), caption_name("No\u{eb}, Andr\u{e9}"), caption_name("ASSAULT2, RESERVE"));
    won_team(&mut s, &[(&chavez, debrief::Health::Wounded), (&noel, debrief::Health::Dead), (&reserve, debrief::Health::Wounded)]);
    for m in &mut s.debrief.as_mut().unwrap().team {
        (m.wounds, m.fatigued) = (1, true);
    }
    s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis").unwrap();
    let next = crate::campaign_save::read_sav(&camp_roots(&s), &c, "a02.mis").unwrap();
    let got = |k: usize| { let e = &next.roster[k]; (e.health, e.wound, e.fatigued, e.went_last) };
    assert_eq!((got(0), got(1), got(3)), ((1, 1, true, true), (3, 1, true, true), (1, 1, true, true)));
    assert_eq!(got(2), (0, 0, false, false), "the first copy stayed behind");
}

#[test]
fn a_reserve_is_rolled_for_fatigue_by_his_own_file_and_keeps_the_flag_he_came_with() {
    let (mut s, root, _u) = camp_shell();
    real_roster_files(root.path());
    s.assets = assets::Assets::new(DataPath::made_for(root.path(), crate::gamedata::Play::Campaign("Alpha")));
    let man = |name: &str| debrief::Operative { name: name.into(), ..Default::default() };
    let mut d = debrief(debrief::Outcome::Aborted, false);
    // Half a stamina of 0 is below every roll
    d.team = vec![man("RESERVE ASSAULT1"), man("Andre Noe"), man("Nobody Here")];
    s.open_debrief(d.clone());
    let team = |s: &Shell| s.debrief.as_ref().unwrap().team.clone();
    assert_eq!((team(&s)[0].stamina, team(&s)[0].fatigued), (Some(0), true));
    assert_eq!(team(&s)[1].stamina, Some(85), "an accent does not hide his file");
    // As the roster's names come from the campaign's save
    d.in_game = true;
    s.results_tired = vec!["ASSAULT1, RESERVE".into(), "No\u{eb}, Andr\u{e9}".into()];
    s.open_debrief(d);
    assert_eq!(team(&s).iter().map(|m| m.fatigued).collect::<Vec<_>>(), [true, true, false]);
}

#[test]
fn view_results_of_a_lost_record_goes_back_to_the_campaign_page_by_escape() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 1, &[camp_entry("a.act", 0, 0, true)]);
    let lost = crate::campaign_save::Results { won: false, aborted: false, elapsed: 5.0, word_8: 0, members: Vec::new(), objectives: Vec::new() };
    let mut file = crate::campaign_save::read_sav(&camp_roots(&s), &c, "a01.mis").unwrap();
    file.results = Some(lost.to_bytes());
    crate::campaign_save::write_sav(&camp_roots(&s), &c, "a01.mis", &file).unwrap();
    s.goto("campaign");
    let row = s.camp.as_ref().unwrap().rows.iter().position(|(_, at)| *at == 0).unwrap();
    s.camp_pick_row(18, row);
    camp_button(&mut s, 5);
    assert_eq!(s.active(), "results");
    s.back();
    assert_eq!(s.active(), "campaign", "CONTINUE is dark: Escape and B close the window");
}

#[test]
fn a_man_dead_in_a_saved_campaign_stays_dead_through_the_next_mission() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let mut dead = camp_entry("a.act", 0, 0, true);
    dead.health = 3;
    let c = camp_with_roster(&s, 1, &[dead, camp_entry("b.act", 0, 0, true)]);
    won_team(&mut s, &[("Bee, Bo", debrief::Health::Incapacitated)]);
    s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis").unwrap();
    let next = crate::campaign_save::read_sav(&camp_roots(&s), &c, "a02.mis").unwrap();
    assert_eq!((next.roster[0].health, next.roster[0].went_last, next.roster[1].health), (3, false, 2));
}

#[test]
fn each_copy_of_a_reserve_takes_the_results_under_its_own_name() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    std::fs::write(root.path().join("mods/Alpha/actor/r.rsv"), "\"Reserve\"\t// actor name\n60\t// stamina\n").unwrap();
    let copies: Vec<_> = (0..roster_page::RESERVE_COPIES).map(|_| camp_entry("r.rsv", 0, 0, true)).collect();
    let mut roster = vec![camp_entry("a.act", 0, 0, true), camp_entry("b.act", 0, 0, true)];
    roster.extend(copies);
    let c = camp_with_roster(&s, 1, &roster);
    // The roster page calls the file's operative by his profile's speciality; no profile here, so ASSAULT
    won_team(&mut s, &[("ASSAULT2, RESERVE", debrief::Health::Dead)]);
    s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis").unwrap();
    let next = crate::campaign_save::read_sav(&camp_roots(&s), &c, "a02.mis").unwrap();
    let went: Vec<bool> = next.roster.iter().map(|e| e.went_last).collect();
    assert_eq!(went, [false, false, false, true, false, false, false, false, false, false], "the second copy alone");
    assert_eq!(next.roster[3].health, 3);
}

#[test]
fn continue_goes_nowhere_after_a_loss_or_a_practice_and_the_last_mission_goes_to_the_credits() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 3, &[camp_entry("a.act", 0, 0, true)]);
    won_team(&mut s, &[]);
    assert_eq!(s.campaign_continue("campaign:at:Alpha:camp0000"), None, "a practice");
    assert_eq!(s.campaign_continue("campaign:at:Alpha:camp0000:a03.mis").as_deref(), Some("credits:final"));
    s.debrief.as_mut().unwrap().outcome = debrief::Outcome::Failure;
    assert_eq!(s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis"), None);
    let _ = c;
}

#[test]
fn the_results_continue_is_dark_after_a_loss_or_a_practice_in_a_campaign_game_only() {
    let mut s = shell();
    let dark = |s: &Shell| s.placed.iter().find(|w| w.kind.is_button() && w.id == 1).map(|w| s.disabled(w)).unwrap();
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    assert!(!dark(&s), "a custom mission's results always continue");
    s.results_campaign = Some(true);
    assert!(dark(&s));
    s.take_effects();
    s.results_action(1);
    assert!(effects_of(&mut s).is_empty(), "and its press does nothing");
    s.open_debrief(debrief(debrief::Outcome::Success, false));
    assert!(!dark(&s), "a win continues");
    s.results_campaign = Some(false);
    assert!(dark(&s), "a practice never does");
}

#[test]
fn view_results_shows_the_saved_results_with_retry_dark_and_continue_closing_the_window() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 1, &[camp_entry("a.act", 0, 0, true), camp_entry("b.act", 0, 0, true)]);
    // No results yet: nothing shows
    s.goto("campaign");
    camp_button(&mut s, 5);
    assert_eq!(s.screen, "campaign");
    won_team(&mut s, &[("Bee, Bo", debrief::Health::Wounded)]);
    s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis").unwrap();
    s.debrief = None;
    s.goto("campaign");
    s.camp_pick_row(18, 0);
    let saved_to = tempfile::tempdir().unwrap();
    s.results_log = Some(saved_to.path().to_path_buf());
    camp_button(&mut s, 5);
    assert_eq!(s.screen, "results");
    assert_eq!(s.results_view, Some(true));
    // VIEW RESULTS opens the same window, so it writes one more, at the campaign's difficulty (its record's 1)
    let logged = std::fs::read_to_string(saved_to.path().join("BOResults0.log")).unwrap();
    assert!(logged.contains("'DIFFICULTY' 'MEDIUM'") && logged.contains("'PLAYER NAME' 'Bee, Bo'"), "{logged}");
    assert_eq!(std::fs::read_dir(saved_to.path()).unwrap().count(), 1);
    assert!(s.debrief.as_ref().is_some_and(|d| d.shown && d.team.len() == 1 && d.team[0].name == "Bee, Bo" && d.team[0].health == debrief::Health::Wounded));
    let dark = |s: &Shell, id: i64| s.placed.iter().find(|w| w.kind.is_button() && w.id == id).map(|w| s.disabled(w)).unwrap();
    assert!(dark(&s, 0) && dark(&s, 5) && dark(&s, 6), "RETRY, VIEW REPLAY and SAVE REPLAY");
    assert!(!dark(&s, 1), "CONTINUE of a won record");
    s.take_effects();
    s.results_action(1);
    assert_eq!(s.screen, "campaign");
    assert!(effects_of(&mut s).is_empty(), "it only closes the window");
    assert_eq!(s.camp.as_ref().unwrap().selected_campaign().map(|k| k.stem.clone()), Some(c.stem));
    assert_eq!(s.camp.as_ref().unwrap().row, 0);
}

#[test]
fn a_won_missions_picture_gives_way_to_the_results_after_fifteen_seconds_and_a_loss_shows_them_at_once() {
    let mut s = shell();
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    assert!(s.results_shown());
    s.open_debrief(debrief(debrief::Outcome::Success, false));
    assert!(!s.results_shown());
    s.tick(14.0);
    assert!(!s.results_shown());
    s.tick(1.5);
    assert!(s.results_shown());
}

// ---------------------------------------------------------------------------------------------
// The scroll bar of the shell's lists (the CAMPAIGN screen's MISSIONS list: 20 rows, 8 shown)

/// The CAMPAIGN screen with 20 missions in MISSIONS (the last row picked); its bar: x 364, y 202, 9 wide, 137 high
fn long_missions() -> (Shell, tempfile::TempDir, tempfile::TempDir) {
    let (mut s, r, u) = camp_shell();
    camp_made(&s, "BETA", 0, 3);
    s.goto("campaign");
    let c = s.camp.as_mut().unwrap();
    c.rows = (0..20).map(|n| (format!("M{n}"), n.min(2))).collect();
    c.row = 19;
    (s, r, u)
}

fn missions_top(s: &Shell) -> usize {
    s.scroll.get(&(s.scroll_screen(), s.widgets().iter().position(|w| w.id == 18).unwrap())).copied().unwrap_or(0)
}

fn bar_click(s: &mut Shell, at: [f32; 2]) {
    s.pointer_moved(at);
    s.press();
    s.release();
}

#[test]
fn an_arrow_click_scrolls_the_missions_view_one_row_and_picks_nothing() {
    let (mut s, _r, _u) = long_missions();
    let pick = s.camp.as_ref().unwrap().row;
    bar_click(&mut s, [368.0, 202.0 + 137.0 - 5.0]);
    assert_eq!(missions_top(&s), 1);
    assert_eq!(s.camp.as_ref().unwrap().row, pick, "the view moves, the selection stays");
    bar_click(&mut s, [368.0, 205.0]);
    assert_eq!(missions_top(&s), 0);
    bar_click(&mut s, [368.0, 205.0]);
    assert_eq!(missions_top(&s), 0, "no farther up than the first row");
}

#[test]
fn a_held_arrow_takes_a_row_every_seventy_milliseconds_and_the_release_adds_none() {
    let (mut s, _r, _u) = long_missions();
    s.pointer_moved([368.0, 330.0]);
    s.press();
    s.tick(0.05);
    assert_eq!(missions_top(&s), 0, "not before 70 ms");
    s.tick(0.03);
    assert_eq!(missions_top(&s), 1);
    s.tick(0.08);
    assert_eq!(missions_top(&s), 2);
    s.pointer_moved([100.0, 10.0]);
    s.tick(0.2);
    assert_eq!(missions_top(&s), 2, "off the arrow: no rows");
    s.pointer_moved([368.0, 330.0]);
    s.release();
    assert_eq!(missions_top(&s), 2, "a repeated hold adds no row on release");
}

#[test]
fn a_click_on_the_track_pages_by_the_rows_shown() {
    let (mut s, _r, _u) = long_missions();
    // The thumb is at the top: the track below it
    bar_click(&mut s, [368.0, 202.0 + 100.0]);
    assert_eq!(missions_top(&s), 8);
    bar_click(&mut s, [368.0, 202.0 + 120.0]);
    assert_eq!(missions_top(&s), 12, "up to the last row it scrolls to");
    bar_click(&mut s, [368.0, 202.0 + 20.0]);
    assert_eq!(missions_top(&s), 4);
}

#[test]
fn dragging_the_thumb_follows_the_pointer_and_snaps_back_outside_the_bar() {
    let (mut s, _r, _u) = long_missions();
    // Thumb: 14 high at the top of its slots, 14 under the up arrow
    s.pointer_moved([368.0, 202.0 + 20.0]);
    s.press();
    s.pointer_moved([368.0, 202.0 + 70.0]);
    // (70 - 7 - 14) x 13 / (137 - 28 - 14 - 1) = 49 x 13 / 94 = 6
    assert_eq!(missions_top(&s), 6);
    s.pointer_moved([368.0, 202.0 + 135.0]);
    assert_eq!(missions_top(&s), 12, "clamped to the last");
    s.pointer_moved([300.0, 202.0 + 70.0]);
    assert_eq!(missions_top(&s), 0, "off the bar: back to where it began");
    s.pointer_moved([368.0, 202.0 + 70.0]);
    s.release();
    assert_eq!(missions_top(&s), 6);
    assert_eq!(s.camp.as_ref().unwrap().row, 19);
}

fn thumb_frame(s: &Shell) -> Option<u32> {
    s.draw().into_iter().find_map(|d| match d {
        Draw::Bitmap { name, frame, .. } if name == "bar" => Some(frame),
        _ => None,
    })
}

#[test]
fn the_thumb_shows_frame_0_at_rest_2_under_the_pointer_and_1_while_dragged() {
    let (mut s, _r, _u) = long_missions();
    s.pointer_moved([10.0, 10.0]);
    assert_eq!(thumb_frame(&s), Some(0));
    s.pointer_moved([368.0, 202.0 + 20.0]);
    assert_eq!(thumb_frame(&s), Some(2));
    s.press();
    assert_eq!(thumb_frame(&s), Some(1));
    s.pointer_moved([300.0, 202.0 + 20.0]);
    assert_eq!(thumb_frame(&s), Some(0), "dragged off the bar");
}

#[test]
fn a_list_that_fits_has_no_bar() {
    let (mut s, _r, _u) = camp_shell();
    camp_made(&s, "BETA", 0, 3);
    s.goto("campaign");
    assert!(s.draw().into_iter().all(|d| !matches!(d, Draw::Bitmap { name, .. } if name == "bar" || name == "up" || name == "dn")));
}

/// The owner's layout: a hand-merged `data/` copy and a `mods/` that links into the real install, campaign
/// folder `camp0003`, the pack "Rainbow Six", mission names in lower case in the list and upper case in the
/// install's saves. Reads the install named by RR_BO_INSTALL (or ~/rr-bo-install) and the merged data named by
/// RR_DATA (or ~/rr-data); passes with none.
fn owner_layout() -> Option<(Shell, tempfile::TempDir, tempfile::TempDir, crate::campaign_save::Campaign)> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    let install = std::env::var_os("RR_BO_INSTALL").map(std::path::PathBuf::from).unwrap_or_else(|| home.join("rr-bo-install"));
    let data = std::env::var_os("RR_DATA").map(std::path::PathBuf::from).unwrap_or_else(|| home.join("rr-data"));
    if !install.join("mods/Rainbow Six/mission/mission.lst").is_file() || !data.join("mission").is_dir() {
        return None;
    }
    let root = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(&data, root.path().join("data")).unwrap();
    std::os::unix::fs::symlink(install.join("mods"), root.path().join("mods")).unwrap();
    std::fs::write(root.path().join("ModsSettings.txt"), "\"\\mods\\Grenade Launcher\"\n").unwrap();
    let mut s = shell_with(&campaign_menus());
    s.assets = assets::Assets::new(DataPath::open(root.path()));
    s.camp_dir = Some(user.path().to_path_buf());
    let roots = crate::campaign_save::SaveRoots::for_pack(root.path(), "Rainbow Six", user.path());
    // The install ships camp0000 to camp0002, so the first of ours is camp0003
    let made = crate::campaign_save::new_campaign(&roots, "MAIN", 1).unwrap();
    assert_eq!(made.record.folder, "camp0003");
    // The first mission's save is the shipped one's, kept under the list's own lower-case name
    let shipped = std::fs::read(install.join("mods/Rainbow Six/save/camp0000/CL01.sav")).unwrap();
    let sav = crate::campaign_save::SaveFile::parse(&shipped).unwrap();
    crate::campaign_save::write_sav(&roots, &made, "cl01.mis", &sav).unwrap();
    Some((s, root, user, made))
}

#[test]
fn continue_after_a_won_mission_of_the_owners_layout_saves_the_next_missions_roster() {
    let Some((mut s, _root, _user, made)) = owner_layout() else { return };
    let mut d = debrief(debrief::Outcome::Success, false);
    d.team.truncate(1);
    s.results_campaign = Some(true);
    assert!(s.open_debrief(d));
    s.tick(16.0);
    s.take_effects();
    // The button the player presses, then what the game does with its effect
    s.results_action(1);
    assert_eq!(effects_of(&mut s), vec![Effect::Continue]);
    let state = s.campaign_continue("campaign:at:Rainbow Six:camp0003:cl01.mis");
    assert_eq!(state.as_deref(), Some("campaign:plan:Rainbow Six:camp0003:cl02.mis"));
    let roots = crate::campaign_save::SaveRoots::for_pack(&s.assets.dp.root, "Rainbow Six", s.camp_dir.as_ref().unwrap());
    assert!(crate::campaign_save::read_sav(&roots, &made, "cl02.mis").is_ok());
}

#[test]
fn continue_pressed_on_the_results_of_a_won_campaign_mission_still_saves_the_next_missions_roster() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 1, &[camp_entry("a.act", 0, 0, true), camp_entry("b.act", 0, 0, true)]);
    let mut d = debrief(debrief::Outcome::Success, false);
    d.team.truncate(1);
    s.results_campaign = Some(true);
    assert!(s.open_debrief(d));
    s.tick(16.0);
    s.take_effects();
    s.results_action(1);
    assert_eq!(effects_of(&mut s), vec![Effect::Continue]);
    assert!(s.debrief.is_none(), "leaving the quick menu closes the results");
    let state = s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis");
    assert_eq!(state.as_deref(), Some("campaign:plan:Alpha:camp0000:a02.mis"));
    assert!(crate::campaign_save::read_sav(&camp_roots(&s), &c, "a02.mis").is_ok());
}

#[test]
fn a_continue_that_saves_nothing_says_why() {
    let (s, _root, _u) = camp_shell();
    let why = |from: &str| s.campaign_continue_why(from).unwrap_err();
    assert!(why("campaign:at:Alpha:camp0000:a01.mis").contains("no results"), "{}", why("campaign:at:Alpha:camp0000:a01.mis"));
    assert!(why("campaign:at:Alpha:camp0000").contains("not a campaign mission's state"));
}

// ---- the planning map's waypoint controls (planning.md R12.1 - R12.6)

/// Leave the PLAN page for another screen and come back to it, the planning session kept (as a page of it does)
fn leave_and_return(s: &mut Shell) {
    let session = s.planner.clone();
    s.goto("custom_mission");
    s.planner = session;
    s.goto("planning_plan");
}

fn selected_of(s: &Shell, team: usize) -> Option<usize> {
    s.plan_map.as_ref().unwrap().selected[team]
}

fn playing(s: &Shell) -> bool {
    s.plan_map.as_ref().unwrap().playing
}

/// Where the pointer must be to be on the map control button at `x`
fn on_button(s: &mut Shell, x: f32) {
    s.pointer_moved([x + 10.0, 20.0]);
}

#[test]
fn after_a_load_blue_is_selected_on_its_last_waypoint_and_back_steps_from_it() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    // The cached map: the page has been shown, the user selected another team's place, then a LOAD
    s.plan_team = 2;
    s.plan_map.as_mut().unwrap().selected = [Some(0), None, Some(1), None];
    s.plan_replaced();
    assert_eq!((s.plan_team, selected_of(&s, 0)), (0, Some(2)), "BLUE, on its last waypoint");
    assert_eq!(selected_of(&s, 2), None);
    // The page is opened again (the planner goes ROSTER, then PLAN): the selection stays
    leave_and_return(&mut s);
    assert_eq!(selected_of(&s, 0), Some(2));
    s.plan_map_action(64);
    assert_eq!(selected_of(&s, 0), Some(1), "back steps from the last one");
    s.tick(0.25);
    assert!((camera_x(&s) - 600.0).abs() < 1.0);
}

#[test]
fn after_a_load_with_no_blue_block_nothing_is_selected_and_the_step_controls_do_nothing() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    // Only RED has a plan
    let team0 = s.planner.as_mut().unwrap().plan.teams.remove(0);
    s.planner.as_mut().unwrap().plan.teams.push(crate::plan::Team { number: 1, ..team0 });
    s.plan_replaced();
    assert_eq!((s.plan_team, selected_of(&s, 0), selected_of(&s, 1)), (0, None, None));
    let before = s.planner.as_ref().unwrap().plan.clone();
    for id in [63, 64, 66, 67, 68] {
        s.plan_map_action(id);
    }
    assert_eq!(selected_of(&s, 0), None, "first, back, forward, last and delete do nothing");
    assert!(s.planner.as_ref().unwrap().plan == before);
    // A team button selects that team's last record
    s.plan_map_action(13);
    assert_eq!((s.plan_team, selected_of(&s, 1)), (1, Some(2)));
}

#[test]
fn opening_the_page_forgets_the_remembered_selections_and_glides_to_the_selection() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_map.as_mut().unwrap().selected = [Some(1), Some(1), None, None];
    s.plan_map.as_mut().unwrap().camera.set_target([900.0, 0.0, 900.0]);
    leave_and_return(&mut s);
    assert_eq!(selected_of(&s, 1), None, "the other team's remembered selection is gone");
    assert_eq!(selected_of(&s, 0), Some(1), "the page's team keeps its selection");
    s.tick(0.25);
    assert!((camera_x(&s) - 600.0).abs() < 1.0, "the view glides to it: {}", camera_x(&s));
    // With the left panel closed no team command runs: the view does not move
    s.plan_left = false;
    s.plan_map.as_mut().unwrap().camera.set_target([900.0, 0.0, 900.0]);
    leave_and_return(&mut s);
    s.tick(0.25);
    assert_eq!(camera_x(&s), 900.0);
    // The first record: no glide
    s.plan_left = true;
    s.plan_map.as_mut().unwrap().select(0, Some(0));
    s.plan_map.as_mut().unwrap().camera.set_target([900.0, 0.0, 900.0]);
    leave_and_return(&mut s);
    s.tick(0.25);
    assert_eq!(camera_x(&s), 900.0);
}

#[test]
fn only_the_first_open_of_a_planning_session_selects_the_teams_first_waypoint() {
    let mut s = blink_shell();
    s.plan_first_open = true;
    leave_and_return(&mut s);
    assert_eq!(selected_of(&s, 0), Some(0), "the first open");
    s.tick(0.25);
    assert!((camera_x(&s) - 200.0).abs() < 1.0);
    s.plan_map.as_mut().unwrap().select(0, Some(2));
    leave_and_return(&mut s);
    assert_eq!(selected_of(&s, 0), Some(2), "a later open keeps the selection");
}

#[test]
fn a_pan_press_stops_play_but_page_changes_and_team_buttons_do_not() {
    let mut s = blink_shell_with(&[(72, 130)]);
    s.plan_first_open = false;
    s.plan_map_action(63);
    s.plan_map_action(65);
    assert!(playing(&s));
    s.plan_map_action(13);
    assert!(playing(&s), "a team button does not stop play");
    s.plan_map_action(12);
    leave_and_return(&mut s);
    assert!(playing(&s), "a page change does not stop play");
    // Away, play does not step; it goes on from where it was when the page comes back
    let session = s.planner.clone();
    s.goto("custom_mission");
    let at = selected_of(&s, 0);
    for _ in 0..30 {
        s.tick(0.1);
    }
    assert_eq!(selected_of(&s, 0), at);
    s.planner = session;
    s.goto("planning_plan");
    assert!(playing(&s));
    // The mouse's press on a pan button (not its release) stops it
    on_button(&mut s, 130.0);
    s.press();
    assert!(!playing(&s), "stopped by the press");
    s.release();
}

#[test]
fn the_pads_press_on_a_pan_button_stops_play_and_holds_it() {
    let mut s = blink_shell_with(&[(72, 130)]);
    s.plan_first_open = false;
    s.plan_map_action(63);
    s.plan_map_action(65);
    assert!(playing(&s));
    s.focus = s.widgets().iter().position(|w| w.id == 72);
    s.confirm();
    assert!(!playing(&s));
    let z = s.plan_map.as_ref().unwrap().camera.target[2];
    s.tick(0.25);
    assert_ne!(s.plan_map.as_ref().unwrap().camera.target[2], z, "held while A is down");
    s.confirm_up();
    let z = s.plan_map.as_ref().unwrap().camera.target[2];
    s.tick(0.25);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.target[2], z, "let go, it stops");
}

#[test]
fn every_other_map_control_and_the_map_keys_stop_play() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    for id in [59, 63, 64, 66, 67, 68, 79, 80, 81] {
        s.plan_map_action(63);
        s.plan_map_action(65);
        assert!(playing(&s));
        s.plan_map_action(id);
        assert!(!playing(&s), "control {id}");
    }
    for key in [crate::binds::Input::W, crate::binds::Input::Equals, crate::binds::Input::RightBracket, crate::binds::Input::UpArrow] {
        s.plan_map_action(63);
        s.plan_map_action(65);
        assert!(s.plan_map_key(key, true));
        assert!(!playing(&s), "key {key:?}");
        s.plan_map_key(key, false);
    }
    s.plan_map_action(63);
    s.plan_map_action(65);
    s.plan_map_key(crate::binds::Input::Delete, false);
    assert!(!playing(&s), "the delete key");
}

#[test]
fn a_play_step_shows_in_the_selection_the_orders_panel_reads_on_the_same_frame() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_map_action(63);
    s.plan_map_action(65);
    s.tick(0.1);
    assert_eq!(selected_of(&s, 0), Some(1));
    s.tick(1.0);
    assert_eq!(selected_of(&s, 0), Some(2));
}

#[test]
fn a_held_map_button_acts_on_the_press_and_the_release_only_lets_go() {
    let mut s = blink_shell_with(&[(76, 160), (77, 190)]);
    s.plan_first_open = false;
    s.plan_map.as_mut().unwrap().select(0, Some(1));
    s.plan_map.as_mut().unwrap().camera.set_target([50.0, 0.0, 50.0]);
    // The centre button centres at the press
    on_button(&mut s, 160.0);
    s.press();
    s.tick(0.25);
    assert!((camera_x(&s) - 600.0).abs() < 1.0, "centred by the press: {}", camera_x(&s));
    // The release does nothing more: the view is where it was put
    s.plan_map.as_mut().unwrap().camera.set_target([50.0, 300.0, 50.0]);
    s.release();
    s.tick(0.25);
    assert_eq!(camera_x(&s), 50.0, "no second centring on the release");
    // The zoom button zooms from the press until the release
    let d = s.plan_map.as_ref().unwrap().camera.distance;
    on_button(&mut s, 190.0);
    s.press();
    s.tick(0.1);
    let held = s.plan_map.as_ref().unwrap().camera.distance;
    assert!(held < d);
    s.release();
    s.tick(0.1);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.distance, held);
}

#[test]
fn a_pan_does_not_end_the_centring_glide() {
    let pan_only = |frames: usize| {
        let mut s = blink_shell();
        s.plan_first_open = false;
        s.plan_map.as_mut().unwrap().select(0, Some(1));
        s.plan_map.as_mut().unwrap().camera.set_target([50.0, 0.0, 50.0]);
        s.plan_map_key(crate::binds::Input::D, true);
        for _ in 0..frames {
            s.tick(0.05);
        }
        camera_x(&s)
    };
    let with_glide = {
        let mut s = blink_shell();
        s.plan_first_open = false;
        s.plan_map.as_mut().unwrap().select(0, Some(1));
        s.plan_map.as_mut().unwrap().camera.set_target([50.0, 0.0, 50.0]);
        s.plan_map_action(76);
        s.plan_map_key(crate::binds::Input::D, true);
        for _ in 0..5 {
            s.tick(0.05);
        }
        camera_x(&s)
    };
    // The glide still travels its whole distance (600 - 50) with the pan added to it
    let pan = pan_only(5) - 50.0;
    assert!((with_glide - (600.0 + pan)).abs() < 0.5, "glide {with_glide}, pan {pan}");
}

#[test]
fn the_planning_map_moves_by_the_keys_the_player_chose() {
    use crate::binds::Input;
    let mut s = blink_shell();
    let mut keys = remap::Keys::default();
    keys.plan.retain(|(k, _)| *k != Input::W);
    keys.plan.push((Input::I, 2));
    s.set_bindings(keys);
    assert!(s.plan_map_key(Input::I, true) && s.plan_map_key(Input::I, false));
    assert!(!s.plan_map_key(Input::W, true), "the old key is the map's no more");
}

#[test]
fn map_keys_held_when_the_page_changes_do_not_stay_held() {
    // A key let go on another page
    let mut s = blink_shell();
    s.plan_first_open = false;
    assert!(s.plan_map_key(crate::binds::Input::W, true));
    let session = s.planner.clone();
    s.goto("custom_mission");
    assert!(!s.plan_map_key(crate::binds::Input::W, false));
    s.planner = session;
    s.goto("planning_plan");
    // (the page's open glides to the selection first)
    s.tick(0.25);
    let z = s.plan_map.as_ref().unwrap().camera.target[2];
    s.tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.target[2], z, "no pan without a key");
    // A key still down when the page comes back
    assert!(s.plan_map_key(crate::binds::Input::W, true));
    leave_and_return(&mut s);
    s.tick(0.25);
    let z = s.plan_map.as_ref().unwrap().camera.target[2];
    s.tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.target[2], z);
}

#[test]
fn a_refused_delete_changes_nothing() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_router_tried = true;
    // The first waypoint with another after it: refused
    s.plan_map.as_mut().unwrap().select(0, Some(0));
    s.plan_map.as_mut().unwrap().camera.set_target([900.0, 0.0, 900.0]);
    let before = s.planner.as_ref().unwrap().plan.clone();
    s.plan_map_delete();
    s.tick(0.25);
    assert!(s.planner.as_ref().unwrap().plan == before, "the plan is not written again");
    assert_eq!((selected_of(&s, 0), camera_x(&s)), (Some(0), 900.0), "no selection change, no centring");
    // No way joins the neighbours: refused as well
    s.plan_router = Some(Box::new(Walls));
    s.plan_map.as_mut().unwrap().select(0, Some(1));
    s.plan_map_delete();
    s.tick(0.25);
    assert!(s.planner.as_ref().unwrap().plan == before);
    assert_eq!((selected_of(&s, 0), camera_x(&s)), (Some(1), 900.0));
}

#[test]
fn delete_all_glides_to_the_first_insertion_zone_and_stays_put_without_zones() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_map.as_mut().unwrap().camera.set_target([900.0, 0.0, 900.0]);
    s.plan_map_delete_all_answered(true);
    s.tick(0.25);
    assert_eq!(selected_of(&s, 0), None);
    assert_eq!(camera_x(&s), 900.0, "no zones: the view stays");
    let mut s = blink_shell();
    s.plan_first_open = false;
    let zone = crate::shell::plan_map::Zone { level: Some(0), min: [0.0, 0.0], max: [100.0, 100.0] };
    s.plan_map.as_mut().unwrap().scene.insertions.push(zone.clone());
    s.plan_map.as_mut().unwrap().scene.first_insertion = Some(zone);
    s.plan_map.as_mut().unwrap().change_floor(true);
    s.plan_map_delete_all_answered(true);
    s.tick(0.25);
    let m = s.plan_map.as_ref().unwrap();
    assert_eq!((m.shown, camera_x(&s)), (0, 50.0), "the first zone's centre, on its level");
}

// ---- round 2 (planning.md R12.1 - R12.6, after the second review)

/// BLUE's chain: three waypoints (x 200, 600, 800) then two route records, as td03_asl.pln's
fn route_ended_shell() -> Shell {
    let mut s = blink_shell_with(&[(72, 130), (77, 190)]);
    s.plan_first_open = false;
    let route = |at: [f32; 3]| crate::plan::write::Point { route: true, ..crate::plan::write::Point::go(at, crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal) };
    s.edit_chain(0, |chain, _| {
        chain.push(route([820.0, 300.0, 720.0]));
        chain.push(route([840.0, 300.0, 740.0]));
        Some(())
    });
    s
}

/// A chain of only route records for the team
fn only_routes(s: &mut Shell, team: usize) {
    let route = |at: [f32; 3]| crate::plan::write::Point { route: true, ..crate::plan::write::Point::go(at, crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal) };
    s.edit_chain(team, |chain, _| {
        *chain = vec![route([300.0, 0.0, 300.0]), route([400.0, 0.0, 400.0])];
        Some(())
    });
}

#[test]
fn a_load_centres_on_the_selection_whatever_the_left_panel_shows_and_lights_blue() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_left = false;
    s.plan_map.as_mut().unwrap().display[0] = false;
    s.plan_map.as_mut().unwrap().camera.set_target([50.0, 0.0, 50.0]);
    s.plan_replaced();
    s.tick(0.25);
    assert!((camera_x(&s) - 800.0).abs() < 1.0, "the load's own select centres: {}", camera_x(&s));
    assert!(s.plan_map.as_ref().unwrap().display[0], "a load lights BLUE's display");
}

#[test]
fn opening_the_page_with_the_left_panel_shows_the_current_teams_markers() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_map.as_mut().unwrap().display[0] = false;
    leave_and_return(&mut s);
    assert!(s.plan_map.as_ref().unwrap().display[0]);
}

#[test]
fn after_a_reopen_red_then_blue_comes_back_on_blues_last_record() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_map_action(63);
    assert_eq!(selected_of(&s, 0), Some(0));
    leave_and_return(&mut s);
    assert_eq!(selected_of(&s, 0), Some(0), "the current selection stays");
    s.plan_map_action(13);
    s.plan_map_action(12);
    assert_eq!(selected_of(&s, 0), Some(2), "the remembered slot was cleared on show");
}

#[test]
fn a_load_selects_the_last_record_even_when_it_is_a_route_point_and_back_steps_over_route_records() {
    let mut s = route_ended_shell();
    s.plan_replaced();
    assert_eq!(selected_of(&s, 0), Some(4), "the last record");
    s.plan_map_action(64);
    assert_eq!(selected_of(&s, 0), Some(2), "back skips the route records to the placed waypoint");
    s.plan_map_action(66);
    assert_eq!(selected_of(&s, 0), Some(4), "forward stops at the chain's end");
    s.plan_map_action(66);
    assert_eq!(selected_of(&s, 0), Some(4));
}

#[test]
fn a_blue_block_of_only_route_records_is_selected_and_play_runs_over_it() {
    let mut s = blink_shell_with(&[]);
    s.plan_first_open = false;
    only_routes(&mut s, 0);
    s.plan_replaced();
    assert_eq!(selected_of(&s, 0), Some(1));
    s.plan_map_action(64);
    assert_eq!(selected_of(&s, 0), Some(0), "back stops at the chain's first record");
    s.plan_map_action(65);
    assert!(playing(&s), "play starts with any record list");
    s.tick(0.1);
    assert_eq!(selected_of(&s, 0), Some(1));
    assert!(!playing(&s), "it stops at the chain's end");
}

#[test]
// A team of route records only: the second record selected shows 1 (no waypoint between it and the head)
fn a_selected_route_record_shows_the_number_of_the_waypoints_back_to_the_head() {
    let mut s = blink_shell_with(&[]);
    s.plan_first_open = false;
    only_routes(&mut s, 0);
    s.plan_replaced();
    s.plan_controls = true;
    assert_eq!(selected_of(&s, 0), Some(1));
    let numbers: Vec<String> = s.draw().into_iter().filter_map(|d| match d { Draw::Text { font, text, .. } if font == "IMPACT18" => Some(text), _ => None }).collect();
    assert_eq!(numbers, ["1"], "a route record shows the waypoints back to the head plus one");
}

#[test]
fn switching_to_a_team_of_route_records_glides_to_its_last_record() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    only_routes(&mut s, 1);
    s.plan_map.as_mut().unwrap().camera.set_target([900.0, 0.0, 900.0]);
    s.plan_map_action(13);
    s.tick(0.25);
    assert_eq!(selected_of(&s, 1), Some(1));
    assert!((camera_x(&s) - 400.0).abs() < 1.0, "{}", camera_x(&s));
}

#[test]
fn enter_and_keypad_enter_let_go_a_held_map_control_like_space() {
    for key in [crate::binds::Input::Enter, crate::binds::Input::KpEnter, crate::binds::Input::Space, crate::binds::Input::PadA] {
        let mut s = blink_shell_with(&[(72, 130)]);
        s.plan_first_open = false;
        s.focus = s.widgets().iter().position(|w| w.id == 72);
        if matches!(key, crate::binds::Input::Enter | crate::binds::Input::KpEnter) {
            s.enter();
        } else {
            s.confirm();
        }
        s.tick(0.25);
        s.key_up(key);
        let z = s.plan_map.as_ref().unwrap().camera.target[2];
        s.tick(0.25);
        assert_eq!(s.plan_map.as_ref().unwrap().camera.target[2], z, "{key:?} let go");
    }
}

#[test]
fn a_mouse_hold_keeps_acting_when_dragged_off_the_button_until_the_release() {
    let mut s = blink_shell_with(&[(77, 190)]);
    s.plan_first_open = false;
    on_button(&mut s, 190.0);
    s.press();
    s.tick(0.1);
    let d1 = s.plan_map.as_ref().unwrap().camera.distance;
    s.pointer_moved([400.0, 300.0]);
    s.tick(0.1);
    let d2 = s.plan_map.as_ref().unwrap().camera.distance;
    assert!(d2 < d1, "still zooming off the button");
    on_button(&mut s, 190.0);
    s.tick(0.1);
    assert!(s.plan_map.as_ref().unwrap().camera.distance < d2);
    // Released outside the button: it lets go, and stops play
    s.plan_map_action(63);
    s.plan_map_action(65);
    s.pointer_moved([400.0, 300.0]);
    s.release();
    assert!(!playing(&s), "a release stops play");
    let d3 = s.plan_map.as_ref().unwrap().camera.distance;
    s.tick(0.1);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.distance, d3);
}

#[test]
fn held_input_stops_play_on_its_down_and_up_events_not_on_every_frame() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_map_action(63);
    s.plan_map_key(crate::binds::Input::Equals, true);
    s.plan_map_action(65);
    assert!(playing(&s), "play was started after the key went down");
    s.tick(0.1);
    assert_eq!(selected_of(&s, 0), Some(1), "play steps while the key is held");
    s.plan_map_key(crate::binds::Input::Equals, false);
    assert!(!playing(&s), "the key's release stops it");
    // The pad's hold: its release stops play
    let mut s = blink_shell_with(&[(72, 130)]);
    s.plan_first_open = false;
    s.plan_map_action(63);
    s.focus = s.widgets().iter().position(|w| w.id == 72);
    s.confirm();
    s.plan_map_action(65);
    assert!(playing(&s));
    s.confirm_up();
    assert!(!playing(&s));
}

#[test]
fn the_hidden_map_does_not_move_under_the_delete_all_question() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_map.as_mut().unwrap().select(0, Some(2));
    s.plan_map.as_mut().unwrap().camera.set_target([50.0, 0.0, 50.0]);
    s.plan_map_centre(0);
    s.plan_map_key(crate::binds::Input::W, true);
    s.prompt = Some(Prompt { widgets: Vec::new(), then: crate::shell::plan_edit_ui::DELETE_ALL.into(), keys: Default::default(), never_show: None, scroll: 0 });
    let at = s.plan_map.as_ref().unwrap().camera.target;
    s.tick(0.5);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.target, at, "no pan and no glide while the map is covered");
}

#[test]
fn right_click_does_nothing_in_3d_and_skips_a_hidden_teams_markers() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    let centre = |s: &mut Shell| {
        s.plan_map.as_mut().unwrap().camera.set_target([200.0, 0.0, 200.0]);
        let f = crate::shell::plan_map::FRAME;
        s.pointer_moved([f[0] + f[2] / 2.0, f[1] + f[3] / 2.0]);
    };
    s.plan_map.as_mut().unwrap().select(0, Some(2));
    centre(&mut s);
    s.right_click();
    assert_eq!(selected_of(&s, 0), Some(0), "flat: the marker under the pointer is picked");
    s.plan_map.as_mut().unwrap().select(0, Some(2));
    s.plan_map.as_mut().unwrap().camera.set_3d(true);
    centre(&mut s);
    s.right_click();
    assert_eq!(selected_of(&s, 0), Some(2), "3D: nothing");
    s.plan_map.as_mut().unwrap().camera.set_3d(false);
    s.plan_map.as_mut().unwrap().camera.three_d = false;
    s.plan_map.as_mut().unwrap().display[0] = false;
    centre(&mut s);
    s.right_click();
    assert_eq!(selected_of(&s, 0), Some(2), "a hidden team's markers are skipped");
}

#[test]
fn a_right_click_and_the_pads_x_set_a_snipe_waypoints_aim() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.edit_chain(0, |chain, _| {
        chain[0].action = crate::plan::write::Action::Snipe;
        Some(())
    });
    let aim = |s: &Shell| crate::plan::edit::chain(&s.planner.as_ref().unwrap().plan.teams[0])[0].aim;
    let look = |s: &mut Shell, x: f32| {
        let m = s.plan_map.as_mut().unwrap();
        m.shown = 0;
        m.camera.set_target([x, 0.0, 200.0]);
        m.camera.pivot = 0.0;
        m.select(0, Some(0));
    };
    let f = crate::shell::plan_map::FRAME;
    look(&mut s, 400.0);
    s.pointer_moved([f[0] + f[2] / 2.0, f[1] + f[3] / 2.0]);
    s.right_click();
    assert!((aim(&s)[0] - 400.0).abs() < 1.0, "{:?}", aim(&s));
    look(&mut s, 700.0);
    s.plan_map_focus = true;
    s.focus = None;
    assert!(s.plan_map_aim(None));
    assert!((aim(&s)[0] - 700.0).abs() < 1.0, "{:?}", aim(&s));
}

#[test]
fn a_new_planning_session_starts_with_the_left_panel_open() {
    let mut s = blink_shell();
    s.plan_left = false;
    s.enter_planning("no_such_mission", crate::mission::Difficulty::Hard, None);
    assert!(s.plan_left);
}

#[test]
fn the_proof_only_load_step_does_nothing_outside_a_proof_run() {
    let mut s = blink_shell();
    s.plan_map_script("load,/nonexistent/x.pln");
    assert!(s.message.is_none(), "not read: {:?}", s.message);
    s.proof_mode = true;
    s.plan_map_script("load,/nonexistent/x.pln");
    assert!(s.message.is_some(), "a proof run reads it");
}

// ---- round 3 (planning.md R12.1, R12.3, R12.6, after the third review)

#[test]
fn x_on_the_first_record_is_refused_while_any_next_record_exists() {
    let route = |at: [f32; 3]| crate::plan::write::Point { route: true, ..crate::plan::write::Point::go(at, crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal) };
    let go = |at: [f32; 3]| crate::plan::write::Point::go(at, crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal);
    // [waypoint A, route R]: Back to A and X
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.edit_chain(0, |chain, _| {
        *chain = vec![go([200.0, 0.0, 200.0]), route([300.0, 0.0, 300.0])];
        Some(())
    });
    s.plan_select_after_load();
    s.plan_map_action(64);
    assert_eq!(selected_of(&s, 0), Some(0));
    s.plan_map.as_mut().unwrap().camera.set_target([900.0, 0.0, 900.0]);
    let before = s.planner.as_ref().unwrap().plan.clone();
    s.plan_map_delete();
    s.tick(0.25);
    assert!(s.planner.as_ref().unwrap().plan == before, "the chain is unchanged");
    assert_eq!((selected_of(&s, 0), camera_x(&s)), (Some(0), 900.0), "selection and view unchanged");
    // The first record alone can go
    s.edit_chain(0, |chain, _| {
        chain.truncate(1);
        Some(())
    });
    s.plan_map_delete();
    assert!(plan_points(&s, 0).is_empty());
}

#[test]
fn a_mouse_release_ends_a_held_map_button_even_when_a_question_opened_during_the_hold() {
    let mut s = blink_shell_with(&[(77, 190)]);
    s.plan_first_open = false;
    on_button(&mut s, 190.0);
    s.press();
    s.tick(0.1);
    // XX opened by the keyboard while the mouse still holds Zoom In (it clears the press)
    s.prompt = Some(Prompt { widgets: Vec::new(), then: crate::shell::plan_edit_ui::DELETE_ALL.into(), keys: Default::default(), never_show: None, scroll: 0 });
    s.pressed = None;
    s.release();
    // The answer is No: the map shows again and must not zoom
    s.prompt = None;
    let d = s.plan_map.as_ref().unwrap().camera.distance;
    s.tick(0.1);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.distance, d, "the hold ended with the release");
    // A note on top of the page does not keep it either
    let mut s = blink_shell_with(&[(77, 190)]);
    s.plan_first_open = false;
    on_button(&mut s, 190.0);
    s.press();
    s.message = Some("note".to_string());
    s.pressed = None;
    s.release();
    s.message = None;
    let d = s.plan_map.as_ref().unwrap().camera.distance;
    s.tick(0.1);
    assert_eq!(s.plan_map.as_ref().unwrap().camera.distance, d);
}

#[test]
fn explicit_selection_changes_and_a_done_delete_update_the_remembered_record_in_a_visit() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    s.plan_map_action(13);
    s.plan_map_action(12);
    assert_eq!(selected_of(&s, 0), Some(2));
    // First, then Red and Blue again: Blue comes back on its first record
    s.plan_map_action(63);
    s.plan_map_action(13);
    s.plan_map_action(12);
    assert_eq!(selected_of(&s, 0), Some(0), "First is remembered");
    // A done delete remembers the new selection
    s.plan_map_action(67);
    assert_eq!(selected_of(&s, 0), Some(2));
    s.plan_map_delete();
    let now = selected_of(&s, 0);
    assert_eq!(now, Some(1));
    s.plan_map_action(13);
    s.plan_map_action(12);
    assert_eq!(selected_of(&s, 0), now, "the delete's selection is remembered");
    // A reopen clears the slots, and Blue's same-team refresh does not fill its own again
    s.plan_map_action(63);
    leave_and_return(&mut s);
    s.plan_map_action(13);
    s.plan_map_action(12);
    assert_eq!(selected_of(&s, 0), Some(1), "after a reopen it is the last record again");
}

// The launcher's CONTINUE save goes on only to the next mission it was told: a list that now names another one
// writes nothing
#[test]
fn the_launchers_continue_saves_only_the_successor_it_was_told() {
    let (mut s, root, user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 1, &[camp_entry("a.act", 0, 0, true), camp_entry("b.act", 0, 0, true)]);
    won_team(&mut s, &[("Bee, Bo", debrief::Health::Wounded)]);
    let d = s.debrief.clone().unwrap();
    let wrong = super::campaign_ui::continue_save_to(root.path(), user.path(), "Alpha", "camp0000", "a01.mis", &d, "a03.mis");
    assert!(wrong.is_err(), "{wrong:?}");
    assert!(crate::campaign_save::read_sav(&camp_roots(&s), &c, "a02.mis").is_err() && crate::campaign_save::read_sav(&camp_roots(&s), &c, "a03.mis").is_err(), "nothing written");
    let right = super::campaign_ui::continue_save_to(root.path(), user.path(), "Alpha", "camp0000", "a01.mis", &d, "a02.mis");
    assert_eq!(right, Ok(()));
    assert!(crate::campaign_save::read_sav(&camp_roots(&s), &c, "a02.mis").is_ok());
}

/// PREFERRED RATE OF FIRE is the one control of what guns fire in: no page has another
#[test]
fn the_preferred_rate_of_fire_is_the_only_fire_mode_control_in_the_options() {
    let mut s = shell();
    s.set_cvars(our_cvars());
    s.open_options();
    assert!(!PAGE_EXTRAS.iter().any(|(_, _, cvar, _)| cvar.starts_with("start_mode")), "a second fire mode row");
    assert!(!s.options_widgets.iter().any(|w| w.cvar.as_deref().is_some_and(|c| c.starts_with("start_mode"))));
}

// ---- the launcher's PLAN: the game's planning on a plan handed over

const HANDED: &str = "a.map\nA\nA.THT\n1\n\"TeamMember0\" \"Own, Man\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n";

/// A shell on the planning of a handed plan: its folder, the file and the plan as read from it
fn handed_shell() -> (Shell, tempfile::TempDir, PathBuf, crate::plan::Plan) {
    let (mut s, _) = planning_shell();
    s.planner = None;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("handed:plan.pln");
    crate::plan::write::save(&crate::plan::parse(HANDED).unwrap(), &file).unwrap();
    let read = crate::plan::read(&file).unwrap();
    s.restore(&format!("{LAUNCHER_PLAN}m_asl:hard:12:1:{}", file.display()));
    s.take_effects();
    (s, dir, file, read)
}

#[test]
fn a_handed_plan_is_the_plan_in_planning_and_hq_is_not_asked_over_it() {
    let (s, _dir, _file, read) = handed_shell();
    assert_eq!(s.screen, "planning_briefing");
    let planner = s.planner.as_ref().expect("a plan");
    assert_eq!((planner.mission.as_str(), planner.difficulty), ("m_asl", crate::mission::Difficulty::Hard));
    assert_eq!(planner.plan, read, "not blanked: the squad and the route are the handed ones");
    assert!(s.brief.hq_asked, "HQ's plan would replace the handed one");
    assert_eq!(s.terrorists, 12);
}

#[test]
fn leaving_the_launchers_planning_ends_the_menus_and_a_cancelled_one_changes_nothing() {
    let (mut s, _dir, file, _) = handed_shell();
    let before = std::fs::read(&file).unwrap();
    // ESC opens the SELECTION window here too; BRIEFING's back arrow asks first
    s.back();
    assert!(s.choice.is_some() && !s.take_effects().contains(&Effect::Quit));
    s.back();
    s.tab(-1);
    assert!(s.prompt.is_some());
    s.enter();
    assert!(s.take_effects().contains(&Effect::Quit), "back to the launcher, not to the game's menus");
    assert_eq!(std::fs::read(&file).unwrap(), before);
    // Edited, then left by the main menu: written back
    let (mut s, _dir, file, _) = handed_shell();
    s.planner.as_mut().unwrap().plan.members[0].kit = "Edited".into();
    s.goto("main_menu");
    assert!(s.take_effects().contains(&Effect::Quit));
    assert_eq!(crate::plan::read(&file).unwrap().members[0].kit, "Edited");
    // The window closed
    let (mut s, _dir, file, _) = handed_shell();
    s.planner.as_mut().unwrap().plan.members[0].kit = "Closed".into();
    s.keep_launcher_plan();
    assert_eq!(crate::plan::read(&file).unwrap().members[0].kit, "Closed");
}

#[test]
fn going_to_action_from_the_launchers_planning_keeps_the_plan_and_plays_it_as_asked() {
    let (mut s, _dir, file, _) = handed_shell();
    let state = s.return_state();
    assert_eq!(state, format!("{LAUNCHER_PLAN}m_asl:hard:12:1:{}", file.display()), "RETRY PLAN comes back to it");
    s.planner.as_mut().unwrap().plan.members[0].kit = "Edited".into();
    s.goto("planning_execute");
    assert!(s.exec_watch, "WATCH ticked in the launcher shows ticked");
    s.proceed_to_action();
    let words = starts(&mut s).expect("the game starts");
    let tail: Vec<&str> = words.iter().map(String::as_str).collect();
    assert!(tail.starts_with(&["--mission", "m_asl", "--difficulty", "hard", "--plan"]), "{words:?}");
    assert!(tail.ends_with(&["--observe", "--terrorists", "12"]), "{words:?}");
    assert_eq!(crate::plan::read(&file).unwrap().members[0].kit, "Edited");
}

#[test]
fn a_handed_plan_that_cannot_be_read_goes_back_to_the_launcher() {
    let (mut s, _) = planning_shell();
    s.planner = None;
    s.take_effects();
    s.restore(&format!("{LAUNCHER_PLAN}m_asl:hard:-:0:/no/such/plan.pln"));
    assert!(s.take_effects().contains(&Effect::Quit));
}

#[test]
fn a_campaign_missions_intel_lists_the_earlier_missions_files_after_its_own() {
    let (mut s, root, _user) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 2, &[camp_entry("a.act", 2, 7, true)]);
    let dir = root.path().join("mods/Alpha/text/intel");
    std::fs::create_dir_all(&dir).unwrap();
    for m in ["a01", "a02", "a03"] {
        std::fs::write(dir.join(format!("{m}.int")), format!("1\nINTEL_{m} \"t.txt\" \"b.bmp\"\n0\n0\n0\n")).unwrap();
    }
    s.restore(&format!("campaign:plan:Alpha:{}:a02.mis", c.record.folder));
    // These menus have no planning screens: the planner is stood up as entering them does
    s.planner = Some(crate::plan::planner::Planner { mission: "a02".into(), difficulty: crate::mission::Difficulty::Medium, plan: Default::default(), source: std::env::temp_dir().join("none.pln") });
    s.brief_load();
    let heads: Vec<&str> = s.brief.intel.cats[0].iter().map(|e| e.header.as_str()).collect();
    assert_eq!(heads, ["INTEL_a02", "INTEL_a01"]);
}

#[test]
fn a_slots_art_is_gold_while_one_of_its_lists_is_open() {
    let mut s = kit_shell();
    s.goto("planning_kit");
    let frames = |s: &Shell| ["pmw_kit_primarytop", "pmw_kit_secondarybg", "pmw_kit_item1top", "pmw_kit_item2top"].map(|art| {
        let mut out = Vec::new();
        s.draw_kit_page(&mut out);
        out.iter().find_map(|d| match d { Draw::Bitmap { name, frame, .. } if name == art => Some(*frame), _ => None })
    });
    assert_eq!(frames(&s), [Some(0); 4]);
    for (slot, want) in [(kit_page::Slot::Primary, [1, 0, 0, 0]), (kit_page::Slot::Secondary, [0, 1, 0, 0]), (kit_page::Slot::Item2, [0, 0, 0, 1])] {
        assert!(s.kit_open_slot(slot), "{slot:?}");
        assert_eq!(frames(&s), want.map(Some), "{slot:?}");
        s.kit_close();
    }
}

use crate::shell::plan_edit_ui::launcher_orders_words;

// ---- an orders file beside a plan the game's own planning holds

/// The handed plan with a search at its point, on the launcher's planning
fn handed_with_orders() -> (Shell, tempfile::TempDir, PathBuf) {
    let (mut s, _) = planning_shell();
    s.planner = None;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("handed.pln");
    let mut doc = crate::plan::orders::PlanDoc::from_plan(crate::plan::parse(HANDED).unwrap());
    doc.edit(0, |p| p[0].orders.push(search_order()));
    crate::plan::orders_file::save(&doc, &file).unwrap();
    s.restore(&format!("{LAUNCHER_PLAN}m_asl:hard:12:1:{}", file.display()));
    s.take_effects();
    (s, dir, file)
}

fn search_order() -> crate::plan::orders::Kept {
    use crate::plan::orders::{Kept, Order, Target, Trigger, What, Who};
    Kept::Known(Order { what: What::Search, target: Target::None, start: Trigger::Now, end: None, who: Who::Team })
}

fn orders_of(file: &std::path::Path) -> usize {
    crate::plan::orders_file::load(file).unwrap().doc.route(0).map_or(0, |r| r.iter().map(|p| p.orders.len()).sum())
}

#[test]
fn opening_a_plan_with_launcher_orders_says_so_and_one_without_says_nothing() {
    let (s, _dir, _file) = handed_with_orders();
    assert_eq!(s.message.as_deref(), Some("This plan has 1 order made in the launcher. It is not shown here, but it stays in the plan."));
    let (s, _dir, _file, _) = handed_shell();
    assert_eq!(s.message, None);
    assert_eq!(launcher_orders_words(3), "This plan has 3 orders made in the launcher. They are not shown here, but they stay in the plan.");
}

#[test]
fn the_games_planning_keeps_the_orders_file_with_the_plan_it_writes() {
    let (mut s, _dir, file) = handed_with_orders();
    s.planner.as_mut().unwrap().plan.members[0].kit = "Edited".into();
    s.keep_launcher_plan();
    assert_eq!(crate::plan::read(&file).unwrap().members[0].kit, "Edited");
    assert_eq!(orders_of(&file), 1);
    // To action: the milestone plan, its last-played copy and the file handed over
    let root = s.plan_root.clone().unwrap();
    assert!(s.go_to_action(&root));
    assert_eq!(orders_of(&crate::plan::write::milestone_in(&root)), 1);
    assert_eq!(orders_of(&crate::plan::last_played::path(&root)), 1);
}

#[test]
fn deleting_a_point_with_a_launcher_order_asks_first() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    let plan = s.planner.as_ref().unwrap().plan.clone();
    let mut doc = crate::plan::orders::PlanDoc::from_plan(plan.clone());
    doc.edit(0, |p| {
        let k = p.iter().rposition(|p| !p.route).unwrap();
        p[k].orders.push(search_order());
    });
    s.plan_carried = crate::plan::orders_file::Carried::Doc { doc, pln: crate::plan::write::bytes(&plan) };
    let count = |s: &Shell| crate::plan::edit::chain(&s.planner.as_ref().unwrap().plan.teams[0]).iter().filter(|p| !p.route).count();
    s.plan_map_delete();
    assert_eq!(count(&s), 3, "nothing goes before the answer");
    assert_eq!(s.prompt.as_ref().map(|p| p.then.as_str()), Some(crate::shell::plan_edit_ui::DELETE_ONE));
    assert!(s.plan_map_hidden());
    s.prompt = None;
    s.plan_map_delete_answered(false);
    assert_eq!(count(&s), 3);
    s.plan_map_delete_answered(true);
    assert_eq!(count(&s), 2);
    assert_eq!(s.plan_carried.hidden(&s.planner.as_ref().unwrap().plan), 0, "deleted with its point, not lost");
    // A point with none goes at once, as before
    s.plan_map_delete();
    assert_eq!(count(&s), 1);
}

#[test]
fn delete_all_counts_the_launchers_orders_in_its_question() {
    let mut s = blink_shell();
    s.plan_first_open = false;
    let plan = s.planner.as_ref().unwrap().plan.clone();
    let mut doc = crate::plan::orders::PlanDoc::from_plan(plan.clone());
    doc.edit(0, |p| p.iter_mut().filter(|p| !p.route).take(2).for_each(|p| p.orders.push(search_order())));
    s.plan_carried = crate::plan::orders_file::Carried::Doc { doc, pln: crate::plan::write::bytes(&plan) };
    s.plan_map_delete_all();
    let asked = s.prompt.as_ref().expect("the question").widgets.iter().filter_map(|w| w.text_key.clone()).find(|k| k.contains("launcher"));
    assert!(asked.as_deref().is_some_and(|q| q.ends_with(" This route has 2 orders made in the launcher.")), "{asked:?}");
    s.prompt = None;
    s.plan_map_delete_all_answered(true);
    let plan = &s.planner.as_ref().unwrap().plan;
    assert_eq!(s.plan_carried.hidden(plan), 0);
    let dir = tempfile::tempdir().unwrap();
    s.plan_carried.save(plan, &dir.path().join("a.pln"), false).unwrap();
    assert!(!dir.path().join("a.orders.json").exists(), "deleted, not lost");
}

// The kit page's picture and ammunition outlines, where the original has them, take the game's highlighted colour under
// the pointer and its pressed colour while held down there
#[test]
fn the_kit_outlines_light_under_the_pointer_and_turn_white_while_held() {
    let mut s = kit_shell();
    let (normal, lit, held) = ([148, 122, 28], [248, 192, 0], [230, 230, 230]);
    for (key, colour) in [("RSC_PMK_RECT_BUTTON", normal), ("RSC_PMK_RECT_BUTTON_HIGHLIGHTED", lit), ("RSC_PMK_RECT_BUTTON_PRESSED", held)] {
        s.tables.colours.insert(key.into(), colour);
    }
    let boxes: [[f32; 4]; 7] = [
        [376.0, 85.0, 241.0, 77.0], [561.0, 66.0, 43.0, 17.0], [376.0, 192.0, 119.0, 73.0], [561.0, 192.0, 43.0, 17.0],
        [376.0, 314.0, 119.0, 73.0], [498.0, 314.0, 119.0, 73.0], [184.0, 66.0, 187.0, 321.0],
    ];
    let of = |s: &Shell, at: [f32; 4]| s.draw().into_iter().find_map(|d| match d {
        Draw::Outline { rect, colour } if rect == at => Some(colour),
        _ => None,
    });
    s.pointer_moved([-1.0, -1.0]);
    for b in boxes {
        assert_eq!(of(&s, b), Some(normal), "{b:?} at rest");
    }
    for b in boxes {
        s.pointer_moved([b[0] + 2.0, b[1] + 2.0]);
        assert_eq!(of(&s, b), Some(lit), "{b:?} under the pointer");
        assert!(boxes.iter().filter(|o| **o != b).all(|o| of(&s, *o) == Some(normal)), "only {b:?} is lit");
    }
    let primary = boxes[0];
    s.pointer_moved([primary[0] + 2.0, primary[1] + 2.0]);
    s.press();
    assert_eq!(of(&s, primary), Some(held), "held down");
    s.pointer_moved([-1.0, -1.0]);
    assert_eq!(of(&s, primary), Some(normal), "dragged off");
    s.pointer_moved([primary[0] + 2.0, primary[1] + 2.0]);
    assert_eq!(of(&s, primary), Some(held), "and back on");
    s.release();
    assert_eq!(of(&s, primary), Some(lit), "let go");
    // The pad moves on: the pointer left behind lights nothing
    s.steered = true;
    assert_eq!(of(&s, primary), Some(normal));
}

// A strip's frame, first match: disabled 3; held with the pointer on it 1; under the pointer 2,
// a check box its mark; at rest 0, a lit check box 1
#[test]
fn a_buttons_picture_frame_is_held_one_and_pointed_two_and_a_lit_box_keeps_its_mark() {
    let mut t = String::new();
    for (id, x, extra) in [(20, 40, ""), (1021, 80, "type = 1\n")] {
        add_widget(&mut t, "main_menu", &format!("kind = \"button\"\nid = {id}\nx = {x}\ny = 40\nw = 20\nh = 20\n{extra}bitmap = \"art{id}\"\nframes = 4"));
    }
    let mut s = shell_with("");
    let more = Menus::parse(&format!("[screens.main_menu]\n{t}")).unwrap().screens.remove("main_menu").unwrap().widgets;
    s.menus.screens.get_mut("main_menu").unwrap().widgets.extend(more);
    let frame = |s: &Shell, art: &str| s.draw().iter().find_map(|d| match d { Draw::Bitmap { name, frame, .. } if name == art => Some(*frame), _ => None }).unwrap();
    assert_eq!((frame(&s, "art20"), frame(&s, "art1021")), (0, 0), "at rest");
    s.pointer_moved([45.0, 45.0]);
    assert_eq!(frame(&s, "art20"), 2, "under the pointer");
    s.press();
    assert_eq!(frame(&s, "art20"), 1, "held");
    // Let go off the button: nothing is done
    s.pointer_moved([300.0, 300.0]);
    s.release();
    s.pointer_moved([85.0, 45.0]);
    assert_eq!(frame(&s, "art1021"), 0, "a box not ticked, pointed at");
    s.press();
    assert_eq!(frame(&s, "art1021"), 1, "held");
    s.pointer_moved([300.0, 300.0]);
    s.release();
    let on = s.menus.screens.get_mut("main_menu").unwrap().widgets.iter_mut().find(|w| w.id == 1021).unwrap();
    on.cvar = Some("lit_box".into());
    s.cvars.insert("lit_box".into(), Cvar::Bool(true));
    assert_eq!(frame(&s, "art1021"), 1, "ticked, pointed at");
    s.pointer_moved([300.0, 300.0]);
    assert_eq!(frame(&s, "art1021"), 1, "ticked, at rest");
}

// The two windows' buttons follow the same frames: under the pointer 2, held 1, the others 0
#[test]
fn the_window_buttons_show_pointed_two_and_held_one() {
    let frames = |s: &Shell, art: &str| -> Vec<u32> { s.draw().iter().filter_map(|d| match d { Draw::Bitmap { name, frame, .. } if name == art => Some(*frame), _ => None }).collect() };
    let mid = |r: [f32; 4]| [r[0] + 5.0, r[1] + 5.0];
    // LOAD/SAVE: CLOSE under the pointer, then held
    let (mut s, root) = execute_shell();
    open_empty(&mut s);
    let close = s.plan_win.as_ref().unwrap().button_rect(plan_pages::Focus::Close);
    s.pointer_moved(mid(close));
    assert_eq!(frames(&s, "dial1_btn").last(), Some(&2));
    s.press();
    assert_eq!(frames(&s, "dial1_btn").last(), Some(&1));
    let _ = std::fs::remove_dir_all(root);
    // The user kits: a slot, then CANCEL
    let (mut s, root) = kit_shell_with_three();
    press_id(&mut s, 4);
    let (first, cancel) = s.kit_window.as_ref().map(|w| (w.rect(0), w.rect(kit_page::UserKitWindow::CANCEL))).unwrap();
    s.pointer_moved(mid(first));
    assert_eq!(frames(&s, "pmw_userkit_btn")[..2], [2, 0]);
    s.press();
    assert_eq!(frames(&s, "pmw_userkit_btn")[..2], [1, 0]);
    s.pointer_moved(mid(cancel));
    assert_eq!(frames(&s, "dial1_btn"), [1]);
    s.pointer_moved([5.0, 5.0]);
    s.release();
    s.pointer_moved(mid(cancel));
    assert_eq!(frames(&s, "dial1_btn"), [2]);
    let _ = std::fs::remove_dir_all(root);
}

// A kit page assign button under the pointer shows frame 2, held 1
#[test]
fn an_assign_button_shows_pointed_two_and_held_one() {
    let mut s = kit_shell();
    let r = s.kit_assign_rect(kit_page::Part::Primary).unwrap();
    let first = |s: &Shell| s.draw().iter().find_map(|d| match d { Draw::Bitmap { name, frame, x, y, .. } if name == "pmw_kit_assign_btn" && *x == r[0] && *y == r[1] => Some(*frame), _ => None }).unwrap();
    assert_eq!(first(&s), 0);
    s.pointer_moved([r[0] + 2.0, r[1] + 2.0]);
    assert_eq!(first(&s), 2);
    s.press();
    assert_eq!(first(&s), 1);
    s.release();
    assert_eq!(first(&s), 2);
}

// A check box's word goes beside its box only where the menus say the word is at the left; a tab of the
// same kind without that has its word centred in its art
#[test]
fn a_tabs_word_is_centred_and_a_box_said_left_keeps_its_word_beside_it() {
    let mut s = shell_with("");
    let t = "[screens.main_menu]\n[[screens.main_menu.widgets]]\nkind = \"text_button\"\nid = 1020\nx = 40\ny = 40\nw = 120\nh = 20\ntype = 1\ntext_key = \"TAB\"\nbitmap = \"tab\"\nframes = 4\n[[screens.main_menu.widgets]]\nkind = \"text_button\"\nid = 1021\nx = 40\ny = 100\nw = 120\nh = 20\ntype = 1\ntext_key = \"BOX\"\ntext_offset = [0, 1]\nbitmap = \"box\"\nframes = 4\n";
    let more = Menus::parse(t).unwrap().screens.remove("main_menu").unwrap().widgets;
    s.menus.screens.get_mut("main_menu").unwrap().widgets.extend(more);
    s.assets.sizes.borrow_mut().insert("tab".into(), Some((120, 80)));
    s.assets.sizes.borrow_mut().insert("box".into(), Some((13, 52)));
    let at = |s: &Shell, word: &str| s.draw().iter().find_map(|d| match d { Draw::Text { text, x, y, .. } if text == word => Some((*x, *y)), _ => None }).unwrap();
    // Without fonts a letter is 8 wide and 12 high
    assert_eq!(at(&s, "TAB"), (88.0, 44.0));
    assert_eq!(at(&s, "BOX"), (65.0, 101.0));
}

fn bitmaps(s: &Shell, art: &str) -> Vec<(u32, f32, f32)> {
    s.draw().iter().filter_map(|d| match d { Draw::Bitmap { name, frame, x, y, .. } if name == art => Some((*frame, *x, *y)), _ => None }).collect()
}

// EXECUTE is what the menus list: each of its pictures drawn once, where the menus put it, and the
// counters and details are its widgets' own words
#[test]
fn execute_draws_the_menus_widgets_once() {
    let (s, root) = execute_shell();
    for (art, at) in [("pmw_exe_misheader", [25.0, 42.0]), ("pmw_exe_misbase", [25.0, 386.0]), ("opt_radio_btn", [30.0, 367.0]), ("pmw_team_blue_gocodes_btn", [216.0, 46.0]), ("pmw_team_blue_waypoints_btn", [314.0, 46.0])] {
        assert_eq!(bitmaps(&s, art), [(0, at[0], at[1])], "{art}");
    }
    assert!(bitmaps(&s, "dial1_checkbox").is_empty());
    let texts = drawn_texts(&s);
    for once in ["PMEW_WATCH_MODE", "PMEW_MISSION_DETAILS", "PMEW_OBJECTIVES"] {
        assert_eq!(texts.iter().filter(|t| *t == once).count(), 1, "{once}: {texts:?}");
    }
    // BLUE's one go code and two waypoints, in its two counters
    let counts: Vec<String> = s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, x, y, .. } if x >= 216.0 && x < 370.0 && y < 60.0 && text.len() == 1 => Some(text), _ => None }).collect();
    assert_eq!(counts, ["1", "2"]);
    let _ = std::fs::remove_dir_all(root);
}

// A click on the WATCH box, its picture or its words, ticks it; a click on either counter of a team
// leads that team; the arrows reach each of them and confirm does the same
#[test]
fn execute_watch_box_and_counters_work_by_pointer_and_pad() {
    let (mut s, root) = execute_shell();
    for at in [[36.0, 373.0], [100.0, 373.0]] {
        let was = s.exec_watch;
        click(&mut s, at);
        assert_eq!(s.exec_watch, !was, "{at:?}");
    }
    assert_eq!(bitmaps(&s, "opt_radio_btn")[0].0, 0);
    let lead = |s: &Shell| plan_pages::player_team(&s.planner.as_ref().unwrap().plan);
    click(&mut s, [460.0, 52.0]);
    assert_eq!(lead(&s), Some(1), "RED's go codes");
    click(&mut s, [340.0, 52.0]);
    assert_eq!(lead(&s), Some(0), "BLUE's waypoints");
    // The pad: from BLUE's go codes right to its waypoints, then RED's go codes
    let focus_id = |s: &Shell| s.focus.map(|i| s.widgets()[i].id);
    s.focus = s.widgets().iter().position(|w| w.id == 12);
    s.nav(Dir::Right);
    assert_eq!(focus_id(&s), Some(16));
    s.nav(Dir::Right);
    assert_eq!(focus_id(&s), Some(13));
    s.confirm();
    assert_eq!(lead(&s), Some(1));
    // Down the left column to WATCH
    s.focus = s.widgets().iter().position(|w| w.id == 11);
    s.confirm();
    assert!(s.exec_watch);
    assert_eq!(bitmaps(&s, "opt_radio_btn")[0].0, 1, "ticked");
    let sounds = s.take_effects().iter().filter(|e| matches!(e, Effect::Sound(_))).count();
    s.confirm();
    assert_eq!(s.take_effects().iter().filter(|e| matches!(e, Effect::Sound(_))).count(), 1, "one sound a press, after {sounds}");
    let _ = std::fs::remove_dir_all(root);
}

// The player's man's row is the roster row art's lit frame, the others' its plain one, with no grey
// fill of ours under the names
#[test]
fn execute_rows_are_the_roster_rows_with_the_lead_man_lit() {
    let (s, root) = execute_shell();
    let blue = bitmaps(&s, "pmw_roster_b");
    assert_eq!(blue, [(1, 216.0, 68.0), (0, 216.0, 104.0)]);
    assert_eq!(bitmaps(&s, "pmw_roster_r"), [(0, 433.0, 68.0)]);
    let d = s.draw();
    assert!(!d.iter().any(|d| matches!(d, Draw::Fill { colour, .. } if *colour == [230, 230, 230] || *colour == [170, 170, 170])));
    assert!(d.iter().any(|d| matches!(d, Draw::Text { x, y, .. } if *x == 262.0 && *y == 68.0)), "a name 46 in");
    let _ = std::fs::remove_dir_all(root);
}

// Objectives longer than their box are cut at it, with a scroll bar; the wheel and the pad's right
// stick move them
#[test]
fn execute_objectives_scroll_in_their_box() {
    let (mut s, root) = execute_shell();
    s.menus.screens.insert("planning_execute".to_string(), Menus::parse(&execute_menu(12)).unwrap().screens.remove("planning_execute").unwrap());
    s.goto("planning_execute");
    let head = |s: &Shell| drawn_texts(s).iter().any(|t| t == "PMEW_OBJECTIVES");
    assert!(head(&s));
    assert!(!bitmaps(&s, "up").is_empty(), "a bar");
    s.pointer_moved([60.0, 300.0]);
    s.wheel(-1.0);
    assert!(!head(&s), "the wheel");
    s.wheel(1.0);
    assert!(head(&s));
    s.pointer_moved([300.0, 10.0]);
    s.stick_scroll(crate::shell::brief_pages::STICK_ROW);
    assert!(!head(&s), "the stick");
    s.stick_scroll(-crate::shell::brief_pages::STICK_ROW);
    assert!(head(&s));
    let _ = std::fs::remove_dir_all(root);
}

// The help line's strip is behind the line on KIT and on EXECUTE, as on the other planning pages
#[test]
fn the_help_line_has_its_strip_on_kit_and_execute() {
    let strip = |s: &Shell| {
        let d = s.draw();
        let fill = |r: [f32; 4]| d.iter().position(|d| matches!(d, Draw::Fill { rect, .. } if *rect == r));
        let text = d.iter().position(|d| matches!(d, Draw::Text { x, y, .. } if *x == 29.0 && (400.0..415.0).contains(y)));
        matches!((fill([25.0, 400.0, 590.0, 15.0]), fill([26.0, 401.0, 588.0, 13.0]), text), (Some(a), Some(b), Some(c)) if a < b && b < c)
    };
    let (mut s, root) = execute_shell();
    s.focus = None;
    assert!(!strip(&s), "nothing pointed at");
    s.focus = s.widgets().iter().position(|w| w.id == 12);
    assert!(strip(&s), "EXECUTE");
    let _ = std::fs::remove_dir_all(root);
    let mut s = kit_shell();
    s.kit_focus = Some(kit_page::Target::Assign(kit_page::Part::Primary));
    assert!(strip(&s), "KIT");
}

/// The two windows as the menus list them: places from the window's corner
fn add_windows(s: &mut Shell) {
    let mut t = String::from("[screens.plan_window]\nwindow = true\n");
    add_widget(&mut t, "plan_window", "kind = \"label\"\nid = -1\nx = 17\ny = 4\nw = 287\nh = 19\nfont = \"IMPACT14_A\"\nstyle_d8 = 4\ncolour = \"TITLE\"");
    for (id, x) in [(0, 16), (1, 92), (2, 168), (3, 244)] {
        add_widget(&mut t, "plan_window", &format!("kind = \"text_button\"\nid = {id}\nx = {x}\ny = 273\nbitmap = \"dial1_btn\"\nframes = 4\nfont = \"BUTTON\"\ncolour_normal = \"NORMAL\"\ncolour_highlighted = \"HIGH\"\ncolour_pressed = \"DOWN\""));
    }
    add_widget(&mut t, "plan_window", "kind = \"list\"\nid = 4\nx = 8\ny = 63\nw = 306\nh = 180\nfont = \"ROWS\"\nlist_text_inset = [10, 0]\nlist_area = [288, 180]\nlist_scrollbar_rect = [291, 7, 15, 165]");
    for (id, y) in [(5, 35), (6, 253)] {
        add_widget(&mut t, "plan_window", &format!("kind = \"edit_box\"\nid = {id}\nx = 17\ny = {y}\nw = 287\nh = 17\nfont = \"EDIT\"\ncolours = [\"EDIT_TEXT\", \"EDIT_TEXT\"]"));
    }
    t += "[screens.kit_window]\nwindow = true\n";
    add_widget(&mut t, "kit_window", "kind = \"label\"\nid = -1\nx = 14\ny = 3\nw = 213\nh = 19\nfont = \"IMPACT14\"\nstyle_d8 = 4\ncolour = \"KIT_TITLE\"");
    for id in 0..11 {
        let (x, y, art) = if id == 10 { (90, 139, "dial1_btn") } else { ([18, 61, 104, 147, 190][id % 5], [37, 73][id / 5], "pmw_userkit_btn") };
        add_widget(&mut t, "kit_window", &format!("kind = \"text_button\"\nid = {id}\nx = {x}\ny = {y}\nbitmap = \"{art}\"\nframes = 4\nfont = \"IMPACT14\"\ncolour_normal = \"KIT_NORMAL\"\ncolour_highlighted = \"KIT_HIGH\"\ncolour_pressed = \"KIT_DOWN\""));
    }
    s.menus.screens.extend(Menus::parse(&t).unwrap().screens);
    for (n, k) in ["TITLE", "NORMAL", "HIGH", "DOWN", "EDIT_TEXT", "KIT_TITLE", "KIT_NORMAL", "KIT_HIGH", "KIT_DOWN"].iter().enumerate() {
        s.tables.colours.insert((*k).into(), [n as u8 + 1, 0, 0]);
    }
}

fn text_drawn<'a>(d: &'a [Draw], word: &str) -> (&'a str, f32, f32, u8) {
    d.iter().find_map(|d| match d { Draw::Text { font, text, x, y, colour, .. } if text == word => Some((font.as_str(), *x, *y, colour[0])), _ => None }).unwrap_or_else(|| panic!("{word}"))
}

// LOAD/SAVE takes every place, font and colour from the menus' plan_window
#[test]
fn the_plan_window_is_laid_out_by_the_menus() {
    let (mut s, root) = execute_shell();
    add_windows(&mut s);
    open_empty(&mut s);
    let [ox, oy] = plan_pages::PlanWindow::origin();
    let xs: Vec<f32> = bitmaps(&s, "dial1_btn").iter().map(|b| b.1 - ox).collect();
    assert_eq!(xs, [16.0, 92.0, 168.0, 244.0]);
    let at = |art: &str| bitmaps(&s, art).iter().map(|b| (b.1 - ox, b.2 - oy)).collect::<Vec<_>>();
    assert_eq!(at("ls_plan_list_bg"), [(8.0, 63.0)]);
    assert_eq!(at("ls_plan_edit_bg"), [(17.0, 35.0), (17.0, 253.0)]);
    assert_eq!(at("ls_plan_up_arrow"), [(299.0, 70.0)]);
    assert_eq!(at("ls_plan_dn_arrow"), [(299.0, 221.0)]);
    let d = s.draw();
    // Without fonts a letter is 8 wide and 12 high: centred in (17,4) 287 x 19
    let title = text_drawn(&d, "LSD_TITLE_PLAN");
    assert_eq!((title.0, title.1 - ox, title.2 - oy, title.3), ("IMPACT14_A", 105.0, 8.0, 1));
    let close = text_drawn(&d, "LSD_CLOSE");
    assert_eq!((close.0, close.3), ("BUTTON", 2));
    // The pointer finds a button where it is drawn
    s.pointer_moved([ox + 244.0 + 1.0, oy + 274.0]);
    assert_eq!(text_drawn(&s.draw(), "LSD_CLOSE").3, 3);
    s.press();
    assert_eq!(text_drawn(&s.draw(), "LSD_CLOSE").3, 4);
    s.release();
    assert!(s.plan_win.is_none(), "CLOSE");
    let _ = std::fs::remove_dir_all(root);
}

// The lit row's strip lies on the list's own left edge, over the row's drawn frame; only the words are moved in
#[test]
fn the_plan_windows_lit_strip_lies_on_the_lists_edge() {
    let (mut s, root) = execute_shell();
    add_windows(&mut s);
    s.open_plan_window();
    let dir = root.join("lit.pln");
    let w = s.plan_win.as_mut().unwrap();
    w.files = vec![crate::shell::plan_pages::PlanFile { name: "lit".into(), path: dir, ours: true }];
    w.selected = Some(0);
    let [ox, oy] = plan_pages::PlanWindow::origin();
    let strip: Vec<_> = bitmaps(&s, "ls_plan_list_hilite").iter().map(|b| (b.1 - ox, b.2 - oy)).collect();
    assert_eq!(strip, [(8.0, 63.0)]);
    assert_eq!(text_drawn(&s.draw(), "lit").1 - ox, 18.0);
    let _ = std::fs::remove_dir_all(root);
}

// The user kits' window the same, from kit_window
#[test]
fn the_kit_window_is_laid_out_by_the_menus() {
    let (mut s, root) = kit_shell_with_three();
    add_windows(&mut s);
    press_id(&mut s, 4);
    let [ox, oy] = kit_page::UserKitWindow::origin();
    let slots: Vec<(f32, f32)> = bitmaps(&s, "pmw_userkit_btn").iter().map(|b| (b.1 - ox, b.2 - oy)).collect();
    assert_eq!((slots[0], slots[4], slots[5]), ((18.0, 37.0), (190.0, 37.0), (18.0, 73.0)));
    assert_eq!(bitmaps(&s, "dial1_btn").iter().map(|b| (b.1 - ox, b.2 - oy)).collect::<Vec<_>>(), [(90.0, 139.0)]);
    let d = s.draw();
    let title = text_drawn(&d, "UKW_TITLE");
    assert_eq!((title.0, title.2 - oy, title.3), ("IMPACT14", 7.0, 6));
    let cancel = text_drawn(&d, "UKW_CANCEL");
    assert_eq!((cancel.0, cancel.3), ("IMPACT14", 7));
    s.pointer_moved([ox + 91.0, oy + 140.0]);
    assert_eq!(text_drawn(&s.draw(), "UKW_CANCEL").3, 8);
    s.release();
    assert!(s.kit_window.is_none());
    let _ = std::fs::remove_dir_all(root);
}

// `@kits` on the kit page's state opens the user kits' window, for a headless picture of it
#[test]
fn a_kits_word_opens_the_user_kit_window() {
    let mut s = kit_shell();
    s.restore("planning_kit:cl01_hrc:hard:@kits");
    assert!(s.kit_window.is_some(), "{}", s.screen);
}

// EXECUTE fills MISSION DETAILS and the objectives' text box, under its pictures; the logo's box and WATCH MODE's
// are outlines alone
#[test]
fn execute_fills_the_details_and_the_objectives_alone() {
    let (s, root) = execute_shell();
    let d = s.draw();
    let fill = |r: [f32; 4]| d.iter().position(|d| matches!(d, Draw::Fill { rect, .. } if *rect == r));
    assert!(fill([25.0, 65.0, 154.0, 61.0]).is_some(), "the details box");
    assert!(fill([25.0, 268.0, 154.0, 93.0]).is_some(), "the objectives' box");
    assert_eq!(fill([25.0, 128.0, 154.0, 138.0]), None);
    assert_eq!(fill([25.0, 363.0, 154.0, 22.0]), None);
    let _ = std::fs::remove_dir_all(root);
}

// ESC and the pad's B on a planning page open the SELECTION window and leave nothing; F1 opens the help
#[test]
fn escape_on_a_planning_page_opens_the_selection_window_and_f1_the_help() {
    let (mut s, _) = planning_shell();
    add_help_window(&mut s);
    for page in PLANNING_PAGES {
        s.goto(page);
        s.back();
        assert_eq!(s.screen, page);
        assert!(s.choice.is_some(), "{page}: the SELECTION window");
        s.back();
        assert!(s.choice.is_none() && s.screen == page, "{page}: ESC closes it again");
        s.f1_help();
        assert!(s.prompt.is_some(), "{page}: the help window");
        s.back();
        assert!(s.prompt.is_none() && s.screen == page);
    }
    assert!(s.planner.is_some(), "the plan is still there");
}

// BRIEFING's back arrow (and the pad's left bumper there) asks before the mission is cancelled: NO stays,
// YES leaves to the screen the planning was entered from
#[test]
fn the_briefing_back_arrow_asks_before_leaving() {
    let (mut s, _) = planning_shell();
    s.goto("planning_briefing");
    press_id(&mut s, 0);
    assert!(s.prompt.is_some() && s.screen == "planning_briefing");
    s.back();
    assert!(s.prompt.is_none() && s.screen == "planning_briefing");
    s.tab(-1);
    assert!(s.prompt.is_some());
    s.take_effects();
    s.enter();
    assert_eq!(s.screen, "custom_mission");
    assert!(s.take_effects().contains(&Effect::Music { track: 2, looped: true }), "the menu's track starts again");
    assert!(s.planner.is_none());
}

// Every START is a new planning session: what was planned is gone once the pages are left
#[test]
fn leaving_the_planning_pages_ends_the_session() {
    let (mut s, _) = planning_shell();
    s.goto("planning_roster");
    s.goto("custom_mission");
    assert!(s.planner.is_none(), "the next START loads anew and asks about HQ's plan again");
}

// The ROSTER page's limit is the picked mission file's count in MaxOperatives: a .def pick takes the .def's line, not
// the .mis of the same name. A team size above the original's four overrides it
#[test]
fn the_roster_takes_the_picked_mission_files_count_of_operatives() {
    let (mut s, _) = planning_shell();
    let data = std::env::temp_dir().join(format!("rr-maxops-{}", std::process::id()));
    std::fs::create_dir_all(data.join("data/mission")).unwrap();
    std::fs::write(data.join("data/mission/MaxOperatives.txt"), "\"rrx.mis\" 5\n\"rrx.def\" 2\n").unwrap();
    s.assets.dp = DataPath::plain(&data);
    let defend = crate::exe_tables::for_root(&s.assets.dp.root).mission_types().iter().position(|t| t.ext == "def").unwrap();
    s.content.levels = vec![Vec::new(); defend + 1];
    s.content.levels[defend] = vec![content::Entry { mission: "rrx".into(), name: "rrx".into(), picture: None }];
    (s.cm_type, s.cm_level) = (defend, 0);
    s.planner.as_mut().unwrap().mission = "rrx".into();
    s.start_custom();
    assert_eq!((s.screen.as_str(), s.roster_limit), ("planning_briefing", 2));
    assert_eq!((s.plan_room(), s.roster_add_room()), (2, 2));
    // A plan loaded or handed over with more men keeps them all
    s.planner.as_mut().unwrap().plan.members = vec![Default::default(); 3];
    assert_eq!((s.plan_room(), s.roster_add_room()), (3, 2));
    let _ = std::fs::remove_dir_all(data);
}

// An Open Training course, taken from the game's own list, opens planning on its own files with the eight operatives,
// whatever MaxOperatives says of the file; BRIEFING's way back leads to TRAINING, and RETRY PLAN's state plans it again
#[test]
fn an_open_training_course_goes_to_planning() {
    if !std::path::Path::new("data/mission/mission.lst").exists() {
        eprintln!("skipping: the game's data is not here");
        return;
    }
    let Ok(mut s) = Shell::open(std::path::Path::new(".")) else { return };
    let (group, course) = s.content.training.iter().enumerate().find_map(|(g, t)| t.planned.iter().position(|p| *p).map(|c| (g, c))).expect("a course listed as a mission");
    let mission = s.content.training[group].courses[course].mission.clone();
    let data = std::env::temp_dir().join(format!("rr-maxops-training-{}", std::process::id()));
    std::fs::create_dir_all(data.join("data/mission")).unwrap();
    std::fs::write(data.join("data/mission/MaxOperatives.txt"), format!("\"{mission}.mis\" 1\n")).unwrap();
    let own = std::mem::replace(&mut s.assets.dp, DataPath::plain(&data));
    s.restore(&format!("training:{group}:{course}"));
    s.assets.dp = own.clone();
    s.restore(&format!("training:{group}:{course}"));
    s.assets.dp = DataPath::plain(&data);
    press_id(&mut s, 0);
    assert_eq!(s.screen, "planning_briefing");
    assert_eq!(s.planner.as_ref().map(|p| p.mission.as_str()), Some(mission.as_str()));
    assert_eq!(s.roster_limit, 8);
    assert_eq!(s.return_state(), format!("training:{group}:{course}"));
    s.assets.dp = own;
    // A course's name is shown whole on its pages: the list's own words
    let name = s.content.training[group].courses[course].name.to_uppercase();
    assert_eq!(s.exec_details().0.first(), Some(&name));
    s.goto("training");
    s.restore(&format!("training:{group}:{course}:plan"));
    assert_eq!((s.screen.as_str(), s.training_play), ("planning_briefing", true));
    let _ = std::fs::remove_dir_all(data);
}

// RETRY PLAN after a custom mission plans it again with the custom screen's picks, the terrorists' count with them
#[test]
fn a_custom_missions_retry_plan_keeps_its_picks() {
    if !std::path::Path::new("data/mission/mission.lst").exists() {
        eprintln!("skipping: the game's data is not here");
        return;
    }
    let Ok(mut s) = Shell::open(std::path::Path::new(".")) else { return };
    let hunt = crate::exe_tables::for_root(&s.assets.dp.root).mission_types().iter().position(|t| t.ext == "tht").unwrap();
    s.restore(&format!("custom_mission:{hunt}:1:2:11:plan"));
    assert_eq!(s.screen, "planning_briefing");
    assert_eq!(s.return_state(), format!("custom_mission:{hunt}:1:2:11"));
}

/// The music asked for: a CD track and whether it loops, or None for a stop
fn music_asked(s: &mut Shell) -> Vec<Option<(u32, bool)>> {
    s.take_effects().iter().filter_map(|e| match e { Effect::Music { track, looped } => Some(Some((*track, *looped))), Effect::MusicStop => Some(None), _ => None }).collect()
}

// Entering planning loops one of tracks 9 to 14, which showing BRIEFING stops, each time; BRIEFING's forward plays
// track 7 once, the next time 8, and so in turn; a new planning starts at 7 again
#[test]
fn planning_has_its_own_music() {
    let (mut s, _) = planning_shell();
    s.take_effects();
    for planning in 0..2 {
        s.goto("planning_briefing");
        let first = music_asked(&mut s);
        assert!(matches!(first[..], [Some((9..=14, true)), None]), "{planning}: {first:?}");
        for want in [7, 8, 7] {
            press_id(&mut s, 1);
            assert_eq!(s.screen, "planning_intel");
            assert_eq!(music_asked(&mut s), [Some((want, false))], "{planning}");
            press_id(&mut s, 0);
            assert_eq!(music_asked(&mut s), [None], "{planning}");
        }
        s.goto("custom_mission");
        s.take_effects();
    }
}

// ACTION MUSIC turned on plays 7 or 8 once: never the one stopped last, and after a track below them 8, after one
// above 7. MENU MUSIC turned on starts nothing, turned off stops the track
#[test]
fn turning_the_music_options_on_and_off() {
    // (the window has ACTION MUSIC's box already)
    let mut s = shell_with("[[screens.options.widgets]]\nkind = \"button\"\nid = 24\nx = 181\ny = 246\nw = 13\nh = 13\ntype = 1\npage = \"sound\"\n\n");
    for name in ["music", "menu_music"] {
        s.cvars.insert(name.to_string(), Cvar::Bool(true));
    }
    s.open_options();
    s.show_page("sound");
    s.take_effects();
    // off and on again, with `before` the track stopped last
    let turned_on = |s: &mut Shell, before: Option<u32>| {
        press_id(s, 23);
        assert_eq!(music_asked(s), [], "ACTION MUSIC off stops nothing");
        (s.cd_playing, s.cd_last) = (None, before);
        press_id(s, 23);
        let asked = music_asked(s);
        let [Some((track, false))] = asked[..] else { panic!("{asked:?}") };
        track
    };
    for (before, want) in [(2, 8), (7, 8), (8, 7), (11, 7)] {
        assert_eq!(turned_on(&mut s, Some(before)), want, "after {before}");
    }
    let by_chance: std::collections::BTreeSet<u32> = (0..40).map(|_| turned_on(&mut s, None)).collect();
    assert_eq!(by_chance.into_iter().collect::<Vec<_>>(), [7, 8]);
    press_id(&mut s, 24);
    assert_eq!(music_asked(&mut s), [None], "MENU MUSIC off");
    press_id(&mut s, 24);
    assert_eq!(music_asked(&mut s), [], "MENU MUSIC on starts nothing");
}

// A track the music options keep silent was never played: ACTION MUSIC's first track after it is by chance
#[test]
fn a_track_the_options_keep_silent_does_not_count_as_played() {
    let mut s = shell_with("");
    for off in ["music", "menu_music"] {
        let by_chance: std::collections::BTreeSet<u32> = (0..40).map(|_| {
            for name in ["music", "menu_music"] {
                s.cvars.insert(name.to_string(), Cvar::Bool(name != off));
            }
            // the menu's track asked for while silent, and stopped as BRIEFING stops it
            s.cd_last = None;
            s.play_menu_music();
            s.cd_stop();
            s.cvars.insert(off.to_string(), Cvar::Bool(true));
            s.cd_game_track();
            s.cd_playing.unwrap()
        }).collect();
        assert_eq!(by_chance.into_iter().collect::<Vec<_>>(), [7, 8], "{off} off");
    }
}

// While a page's forward is blocked, its title, its light and its arrow are red; all three turn green as the
// test passes
#[test]
fn a_page_that_is_not_ready_is_red() {
    let mut s = team_shell();
    let title = Widget { bitmap: Some("pmw_titleTBB".into()), frames: 2, colour: Some("RSC_PMC_TEXT_PLAN_TITLE_1".into()), ..widget_id(&s, 1) };
    let title = Widget { kind: Kind::Label, ..title };
    let lamps: Vec<Widget> = (0..7).map(|_| Widget { bitmap: Some("pmw_screenlight".into()), ..widget_id(&s, 1) }).collect();
    let red = |s: &Shell| {
        let t = s.plan_label_fix(&title).map(|w| (w.frame, w.colour.unwrap()));
        (t, s.page_lamp_frame(&lamps, 4))
    };
    assert_eq!(red(&s), (Some((1, "RSC_PMC_TEXT_PLAN_TITLE_2".to_string())), Some(3)));
    s.team_left = Some(2);
    press_id(&mut s, 11);
    assert_eq!(red(&s), (None, Some(1)));
    let arrow = Widget { bitmap: Some("pmw_plan_rightarrow_g".into()), ..widget_id(&s, 1) };
    s.goto("planning_plan");
    assert_eq!(s.screen, "planning_plan");
    assert_eq!(s.plan_arrow_art(&arrow).as_deref(), Some("pmw_plan_rightarrow_r"), "no point for BLUE yet");
    assert_eq!(s.page_lamp_frame(&lamps, 5), Some(3));
}

// Every question and message on a planning page dims it
#[test]
fn a_message_on_a_planning_page_dims_it() {
    let mut s = roster_shell();
    let hazed = |s: &Shell| s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "haze"));
    assert!(!hazed(&s));
    s.planner.as_mut().unwrap().plan.members.clear();
    press_id(&mut s, 1);
    assert!(s.prompt.is_some() && hazed(&s));
}

// The TEAM page's rows draw their own picture by state: on a team frame 3 and the portrait's 1, picked 1 and 2,
// else 0 and 0; a team box's rows the team's picture, the picked one lit, and nothing outlined round either
#[test]
fn the_team_pages_rows_draw_by_their_state() {
    let mut s = team_shell();
    s.team_left = Some(2);
    s.team_box = Some(1);
    s.focus = None;
    s.plan_focus = None;
    let rows = |s: &Shell, art: &str| -> Vec<u32> {
        let mut out = Vec::new();
        s.draw_team_over(&mut out);
        out.iter().filter_map(|d| match d { Draw::Bitmap { name, frame, .. } if name == art => Some(*frame), _ => None }).collect()
    };
    assert_eq!(rows(&s, "kit_roster_select2"), [3, 3, 1]);
    assert_eq!(rows(&s, "pmw_roster_b"), [0, 1]);
    let mut out = Vec::new();
    s.draw_team_over(&mut out);
    assert!(!out.iter().any(|d| matches!(d, Draw::Outline { .. })));
    // Nothing picked in the left list: the unassigned man's row is plain
    s.team_left = None;
    assert_eq!(rows(&s, "kit_roster_select2"), [3, 3, 0]);
}

// A team's box is its list picture: its head and rows cut to the men it holds, then its own foot strip
#[test]
fn a_team_box_is_its_list_picture_head_and_foot() {
    let s = team_shell();
    let mut out = Vec::new();
    s.draw_team_under(&mut out);
    let blue: Vec<([f32; 4], f32)> = out.iter().filter_map(|d| match d { Draw::Bitmap { name, src: Some(src), y, .. } if name == "pmw_team_list_b" => Some((*src, *y)), _ => None }).collect();
    let top = roster_page::box_origin(0)[1];
    assert_eq!(blue, [([0.0, 0.0, 154.0, 97.0], top), ([0.0, 169.0, 154.0, 4.0], top + 97.0)]);
    assert!(!out.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name.ends_with("_header") || name.ends_with("_base"))));
}

// The fonts: ROSTER's tabs in the bold face, its ADD and REMOVE not; EXECUTE's counts small, its WATCH MODE bold
#[test]
fn the_pages_fonts_are_the_originals() {
    let mut s = roster_shell();
    let font = |s: &Shell, id: i64| s.plan_font(&Widget { id, ..widget_id(s, 1) });
    for id in [13, 14, 15] {
        assert_eq!(font(&s, id), "IMPACT14_A");
    }
    assert_eq!((font(&s, 11), font(&s, 12)), ("OCRB12", "OCRB12"));
    s.screen = "planning_execute".to_string();
    assert_eq!(font(&s, plan_pages::WATCH_ID), "IMPACT14_A");
    assert_eq!(font(&s, plan_pages::CODES_ID), "IMPACT12");
    assert_eq!(font(&s, plan_pages::CODES_ID + 4), "IMPACT12");
}

// ADD is lit as the ROSTER page opens, whoever is picked; a click on a man already added dims it
#[test]
fn add_is_lit_until_a_click_on_a_man_already_added() {
    let mut s = roster_shell();
    s.roster_sel = 4;
    s.roster_add();
    s.roster_sel = 4;
    s.goto("planning_roster");
    s.roster_sel = 4;
    let add = widget_id(&s, 11);
    assert!(!s.plan_disabled(&add));
    let row = s.roster_list_texts().iter().position(|t| t.ends_with('*')).expect("a man on the roster");
    s.roster_list_pick_at(row);
    assert!(s.plan_disabled(&add));
}

// The boxes that are black on the original have no grid in them
#[test]
fn the_black_boxes_cover_the_pages_grid() {
    let mut s = planning_shell().0;
    s.goto("planning_briefing");
    let fills = |s: &Shell| -> Vec<[f32; 4]> {
        let mut out = Vec::new();
        s.draw_box_fills(&mut out);
        out.iter().filter_map(|d| match d { Draw::Fill { rect, .. } => Some(*rect), _ => None }).collect()
    };
    let text = [[185.0, 42.0, 219.0, 70.0], [414.0, 42.0, 200.0, 70.0], [185.0, 297.0, 429.0, 92.0]];
    assert_eq!(fills(&s), text);
    s.goto("planning_intel");
    assert_eq!(fills(&s), text);
    s.goto("planning_roster");
    let value = Widget { kind: Kind::Label, x: 436, y: 43, w: 180, h: 24, ..s.widgets()[0].clone() };
    s.menus.screens.get_mut("planning_roster").unwrap().widgets.push(value);
    s.goto("planning_roster");
    assert_eq!(fills(&s), [[436.0, 43.0, 180.0, 24.0]], "the particulars' labels and values");
    s.goto("planning_team");
    assert_eq!(fills(&s), [] as [[f32; 4]; 0]);
}

// The frames round the portrait, the health line and the flag are the shown man's health colour; names in the
// list stand in from their headings
#[test]
fn the_rosters_frames_take_the_health_colour_and_names_stand_in() {
    let mut s = roster_shell();
    s.roster_sel = 4;
    let frame = |s: &Shell, y: i32| s.roster_frame_colour(&Widget { kind: Kind::Frame, x: 184, y, w: 147, ..widget_id(s, 1) });
    for y in [42, 268, 304] {
        assert_eq!(frame(&s, y), Some("RSC_PMR_HEALTH_HEALTHY"));
    }
    assert_eq!(frame(&s, 219), None);
    let rows = s.roster_list_texts();
    let at = |named: bool| rows.iter().enumerate().find(|(_, t)| t.contains(',') == named).map(|(n, _)| s.roster_row_indent(n));
    assert_eq!((at(true), at(false)), (Some(7.0), Some(0.0)));
}

// No page key moves the pages under a window or a question; INTEL's question about HQ's plan goes by an answer alone
#[test]
fn no_page_key_works_through_a_window_or_a_question() {
    let mut s = roster_shell();
    s.planner.as_mut().unwrap().plan.members.clear();
    press_id(&mut s, 1);
    assert!(s.prompt.is_some());
    s.tab(1);
    s.tab(-1);
    assert!(s.prompt.is_some() && s.screen == "planning_roster", "{}", s.screen);
    s.back();
    assert!(s.prompt.is_none());
    s.open_options();
    s.tab(1);
    s.tab(-1);
    assert!(s.options.is_some() && s.screen == "planning_roster", "{}", s.screen);
    s.close_options();
    s.message = Some("note".into());
    s.tab(-1);
    assert_eq!(s.screen, "planning_roster");
}

// The launcher's planning stays on its page, and says so in a window, when the plan cannot be given back
#[test]
fn a_hand_over_that_cannot_be_saved_is_said_and_stays() {
    let mut s = team_shell();
    s.launcher_plan = Some(LauncherPlan { mission: "cl01".into(), difficulty: Default::default(), terrorists: None, watch: false, file: "/nonexistent-rr/x/squad.pln".into() });
    s.take_effects();
    s.goto("custom_mission");
    assert_eq!(s.screen, "planning_team");
    assert!(s.prompt.is_some() || s.message.is_some());
    assert!(!s.take_effects().contains(&Effect::Quit));
    // Told once, he is not shut in: leaving again leaves, without the changes
    s.prompt = None;
    s.message = None;
    s.goto("custom_mission");
    assert!(s.take_effects().contains(&Effect::Quit));
}

// EXECUTE's three dead tools are the page's own: a window's button of the same number is not dimmed
#[test]
fn executes_dark_tools_leave_the_windows_buttons_alone() {
    let (s, root) = execute_shell();
    let button = |art: &str| Widget { kind: Kind::Button, id: 2, bitmap: Some(art.into()), ..widget_id(&s, 5) };
    assert!(s.plan_disabled(&button("pmw_default_btn")));
    assert!(!s.plan_disabled(&button("opt_radio_btn")));
    let _ = std::fs::remove_dir_all(root);
}

// The frames round the portrait, the health line and the flag are drawn over the pictures, whole
#[test]
fn the_rosters_frames_are_over_the_pictures() {
    let mut s = roster_shell();
    let mut t = String::from("[screens.planning_roster]\noverlay = true\n");
    for (y, h) in [(42, 217), (268, 27), (304, 90)] {
        add_widget(&mut t, "planning_roster", &format!("kind = \"frame\"\nid = -1\nx = 184\ny = {y}\nw = 147\nh = {h}"));
    }
    let frames = Menus::parse(&t).unwrap().screens.remove("planning_roster").unwrap().widgets;
    s.menus.screens.get_mut("planning_roster").unwrap().widgets.extend(frames);
    s.goto("planning_roster");
    s.roster_sel = 4;
    let mut out = Vec::new();
    s.draw_roster_over(&mut out);
    let rects: Vec<[f32; 4]> = out.iter().filter_map(|d| match d { Draw::Outline { rect, .. } if rect[0] == 184.0 && rect[2] == 147.0 => Some(*rect), _ => None }).collect();
    assert_eq!(rects, [[184.0, 42.0, 147.0, 217.0], [184.0, 268.0, 147.0, 27.0], [184.0, 304.0, 147.0, 90.0]]);
}

// par+: elite_balance, man_down. A player finds the first on the terrorists' page, and one row for a man going down
#[test]
fn the_terrorists_by_difficulty_lead_the_terrorists_page() {
    assert_eq!(pages::PAGES[4].2[0].0, "elite_balance");
    let team: Vec<&str> = pages::PAGES[3].2.iter().map(|r| r.0).collect();
    assert!(team.contains(&"man_down") && !team.contains(&"man_down_call") && !team.contains(&"sp_feed"));
}

// TRAINING's two headers are lettered differently: SKILL SETS in the titles' font, COURSES in the lists'
#[test]
fn the_courses_header_is_in_the_lists_font() {
    let mut s = shell();
    s.goto("training");
    let fonts: Vec<(String, String)> = s.draw().into_iter().filter_map(|d| match d { Draw::Text { font, text, .. } if text.starts_with("TRAIN_") => Some((text, font)), _ => None }).collect();
    let font = |key: &str| fonts.iter().find(|(t, _)| t == key).map(|(_, f)| f.as_str());
    assert_eq!((font("TRAIN_SKILL_SETS"), font("TRAIN_COURSES")), (Some("IMPACT14_A"), Some("OCRB12")), "{fonts:?}");
}

// A course played from its plan file cannot be planned again, so its results' RETRY is dark; a course with a
// mission file keeps it
#[test]
fn a_plan_courses_results_have_retry_dark() {
    let mut s = shell();
    s.content.training[0].planned = vec![false, true];
    assert!(s.plan_course("m00_fm_shooting_range_1") && s.plan_course("M00_FM_Shooting_Range_1"));
    assert!(!s.plan_course("m00_fm_shooting_range_2") && !s.plan_course("cl01"));
    let retry_dark = |s: &Shell| {
        let flows = &s.menus.screen("results").unwrap().flow;
        let w = s.widgets().iter().find(|w| flows.get(&w.id).is_some_and(|f| f == "open retry")).expect("the RETRY button").clone();
        s.results_disabled(&w)
    };
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    assert!(!retry_dark(&s), "a mission");
    s.results_plan_course = true;
    assert!(retry_dark(&s), "after a plan course");
    s.open_debrief(debrief(debrief::Outcome::Failure, true));
    assert!(!retry_dark(&s), "STATUS DISPLAY in the game is not the course's end");
}

#[test]
fn rogue_spears_training_shows_a_courses_pictures_in_turn() {
    let root = tempfile::tempdir().unwrap();
    for (rel, text) in [
        ("data/text/briefing/c01.brf", "N\nL\nD\nT\n2\n\"p1.bmp\"\n\"p2.bmp\"\n"),
        ("data/text/briefing/c02.brf", "N\nL\nD\nT\n0\n"),
        ("data/bitmap/p1.rsb", ""),
        ("data/bitmap/p2.rsb", ""),
    ] {
        let p = root.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let mut s = shell();
    s.assets = assets::Assets::new(DataPath::plain(root.path()));
    let course = |m: &str| Entry { mission: m.into(), name: m.into(), picture: None };
    s.content.training = vec![Group { name: "g".into(), courses: vec![course("c01"), course("c02")], planned: vec![true, true] }];
    let places = &mut s.menus.screens.get_mut("training").unwrap().places;
    for (role, at) in [("title", [27, 20]), ("skill_sets", [268, 72]), ("courses", [268, 194]), ("preview", [386, 175])] {
        places.insert(role.to_string(), at);
    }
    s.goto("training");
    let boxed = |s: &Shell| -> Vec<(String, f32)> { s.draw().into_iter().filter_map(|d| match d { Draw::Bitmap { name, x, y, alpha, .. } if (x, y) == (386.0, 175.0) => Some((name, alpha)), _ => None }).collect() };
    let shows = |s: &Shell, name: &str| assert_eq!(boxed(s), [(name.to_string(), 1.0)]);
    s.tick(0.01);
    shows(&s, "p1");
    s.tick(4.0);
    shows(&s, "p1");
    s.tick(1.1);
    shows(&s, "p2");
    s.tick(5.1);
    shows(&s, "p1");
    // a course without pictures draws none
    s.tr_course = 1;
    s.tick(0.01);
    assert_eq!(boxed(&s), []);
    s.tr_course = 0;
    s.tick(0.01);
    shows(&s, "p1");
    // the headers are centred on the file's places
    let text_at = |s: &Shell, key: &str| s.draw().into_iter().find_map(|d| match d { Draw::Text { text, x, .. } if text == key => Some(x), _ => None }).unwrap();
    let file = text_at(&s, "TRAIN_COURSES");
    s.menus.screens.get_mut("training").unwrap().places.clear();
    assert_eq!(text_at(&s, "TRAIN_COURSES") - file, 13.0);
}


// The mission roster's rows are the original's: the row's picture and the portrait take their frames by the pick, the
// portrait stands at (7,2), and each line has its own colour name, the picked row's lit
#[test]
fn the_kit_roster_paints_the_picked_row_by_the_originals_names() {
    let (mut s, _root) = kit_shell_with_three();
    for (name, c) in [("TEXT_1", 1), ("TEXT_2", 2), ("TEXT_3", 3), ("TEXT_1_HIGHLIGHTED", 4), ("TEXT_2_HIGHLIGHTED", 5), ("TEXT_3_HIGHLIGHTED", 6)] {
        s.tables.colours.insert(format!("RSC_ACTORSW_{name}"), [c; 3]);
    }
    for m in &mut s.planner.as_mut().unwrap().plan.members {
        m.face = "chavezm.bmp".into();
    }
    let mut out = Vec::new();
    s.draw_kit_page(&mut out);
    let cap = roster_page::MOST_ON_ROSTER;
    for (n, picked) in [(0, false), (1, true)] {
        let [x, y, _, _] = kit_page::row_rect_of(n, cap);
        let frames = |of: &str, at: (f32, f32)| out.iter().filter_map(|d| match d { Draw::Bitmap { name, frame, x, y, .. } if name == of && (*x, *y) == at => Some(*frame), _ => None }).collect::<Vec<_>>();
        assert_eq!(frames("kit_roster_select2", (x, y)), [u32::from(picked)], "row {n} at {x},{y}: {:?}", out.iter().filter(|d| format!("{d:?}").contains("roster")).collect::<Vec<_>>());
        assert_eq!(frames("chavezm", (x + 7.0, y + 2.0)), [if picked { 2 } else { 0 }], "row {n}");
        let lines: Vec<Rgb> = out.iter().filter_map(|d| match d { Draw::Text { x: tx, y: ty, colour, .. } if *tx == x + 46.0 && *ty > y - 12.0 && *ty < y + 34.0 - 4.0 => Some(*colour), _ => None }).collect();
        assert_eq!(lines, if picked { [[4; 3], [5; 3], [6; 3]] } else { [[1; 3], [2; 3], [3; 3]] }, "row {n}");
    }
}

// A naming radio's word: lit only under the pointer, picked or not; a focus moved by the pad leaves it in its own colour
#[test]
fn a_naming_radios_word_is_lit_by_the_pointer_alone() {
    let (mut s, _root, _user) = camp_shell();
    s.goto("campaign");
    for (name, c) in [("N", 1), ("P", 2), ("H", 3)] {
        s.tables.colours.insert(name.into(), [c; 3]);
    }
    let radio = |s: &Shell, id: i64| s.draw().into_iter().find_map(|d| match d { Draw::Text { text, colour, .. } if text == format!("B{id}") => Some(colour), _ => None }).unwrap();
    let at = |s: &Shell, id: i64| s.widgets().iter().position(|w| w.id == id && w.kind.is_button()).unwrap();
    assert_eq!([radio(&s, 8), radio(&s, 9)], [[1; 3], [2; 3]], "VETERAN picked");
    for id in [8, 9] {
        s.focus = Some(at(&s, id));
        s.steered = true;
        assert_eq!(radio(&s, id), [if id == 9 { 2 } else { 1 }; 3], "focus {id}");
        let r = rect_of(&s.widgets()[at(&s, id)], &s.assets, &s.tables);
        s.pointer_moved([r[0] + 1.0, r[1] + 1.0]);
        assert_eq!(radio(&s, id), [3; 3], "pointer on {id}");
        s.pointer_moved([0.0, 0.0]);
    }
}

// The pad's and keys' focus on a naming radio outlines its word, as the planning screens outline a focused row; the
// mouse outlines nothing
#[test]
fn a_naming_radios_word_is_outlined_while_the_pad_has_the_focus() {
    let (mut s, _root, _user) = camp_shell();
    s.goto("campaign");
    s.tables.colours.insert("RCS_PMK_LIST_TITLE_TEXT".into(), [9; 3]);
    let outlines = |s: &Shell| s.draw().into_iter().filter_map(|d| match d { Draw::Outline { rect, colour } if colour == [9; 3] => Some(rect), _ => None }).collect::<Vec<_>>();
    let at = |s: &Shell, id: i64| s.widgets().iter().position(|w| w.id == id && w.kind.is_button()).unwrap();
    s.pointer_moved([0.0, 0.0]);
    s.focus = Some(at(&s, 9));
    assert_eq!(outlines(&s), Vec::<[f32; 4]>::new(), "the mouse's page");
    s.steered = true;
    for id in [8, 9, 10] {
        s.focus = Some(at(&s, id));
        let (x, y) = s.draw().into_iter().find_map(|d| match d { Draw::Text { text, x, y, .. } if text == format!("B{id}") => Some((x, y)), _ => None }).unwrap();
        let w = &s.widgets()[at(&s, id)];
        let font = w.font.as_deref().unwrap_or("IMPACT14_A");
        let size = [s.assets.text_width(font, w.char_gap, &format!("B{id}")), s.assets.text_height(font)];
        assert_eq!(outlines(&s), [[x, y, size[0], size[1]]], "focus {id}");
    }
}

// A branch's naming darkens the radios; the next new campaign's has them on again (the original leaves them off)
#[test]
fn the_radios_are_on_again_after_a_branchs_naming() {
    let (mut s, _root, _user) = camp_shell();
    camp_made(&s, "one", 1, 3);
    s.goto("campaign");
    s.camp_pick_row(18, 0);
    let dark = |s: &Shell, id: i64| s.disabled(s.widgets().iter().find(|w| w.id == id && w.kind.is_button()).unwrap());
    camp_button(&mut s, 3);
    assert!(dark(&s, 8) && dark(&s, 9) && dark(&s, 10));
    camp_button(&mut s, 12);
    camp_button(&mut s, 1);
    assert!(!dark(&s, 8) && !dark(&s, 9) && !dark(&s, 10));
}

// The main menu's track goes on through TRAINING and the campaign page; after CREDITS it starts again
#[test]
fn the_main_menus_track_goes_on_and_starts_again_after_the_credits() {
    let mut s = shell();
    s.goto("main_menu");
    assert_eq!(music_asked(&mut s), [Some((2, true))]);
    for page in ["training", "custom_mission"] {
        s.goto(page);
        s.goto("main_menu");
        assert_eq!(music_asked(&mut s), [], "{page}");
    }
    s.goto("credits");
    s.goto("main_menu");
    assert_eq!(music_asked(&mut s), [Some((6, true)), Some((2, true))]);
}

// VIEW RESULTS goes by the row's place in the sorted list, as the original does, not by the mission the row names
#[test]
fn view_results_goes_by_the_rows_place() {
    let (mut s, _root, _user) = rogue_camp_shell();
    let c = camp_made(&s, "one", 1, 3);
    s.goto("campaign");
    s.camp_pick_row(18, 0);
    assert_eq!(s.camp_rows(18)[0], "Coda", "the third mission's title sorts first");
    let roots = camp_roots(&s);
    let results = crate::campaign_save::Results { won: true, aborted: false, elapsed: 1.0, word_8: 0, members: Vec::new(), objectives: Vec::new() };
    let file = crate::campaign_save::SaveFile { mission: "A01.MIS".into(), campaign_file: format!("{}.cmp", c.stem), roster_second: 0, roster: Vec::new(), results: Some(results.to_bytes()) };
    crate::campaign_save::write_sav(&roots, &c, "a01.mis", &file).unwrap();
    camp_button(&mut s, 5);
    assert_eq!(s.results_view, Some(true), "the first mission's record");
}

/// `rogue_camp_shell` with the one-shot missions of the first two campaign missions: files and records
fn one_shot_shell() -> (Shell, tempfile::TempDir, tempfile::TempDir) {
    let (mut s, root, user) = rogue_camp_shell();
    let lst = root.path().join("mods/Alpha/mission/mission.lst");
    let mut text = std::fs::read_to_string(&lst).unwrap() + "4\t// one-shot\n";
    for (m, ext) in [("a01", "lwf"), ("a01", "tht"), ("a02", "tht")] {
        text += &format!("\"{m}.{ext}\"\n\"{m}{ext}.brf\"\n\"{m}.int\"\n\"{m}.spl\"\n\"r{ext}.kit\" \"a{ext}.kit\" \"d{ext}.kit\" \"e{ext}.kit\" \"s{ext}.kit\"\n");
    }
    std::fs::write(&lst, text).unwrap();
    for f in ["a01.mis", "a01.lwf", "a01.tht", "a02.mis", "a02.lwf"] {
        std::fs::write(root.path().join("mods/Alpha/mission").join(f), "BeginTeams\nEndTeams\n").unwrap();
    }
    s.tables = tables::Tables::load(&s.assets.dp);
    (s, root, user)
}

// LONE WOLF and TERRORIST HUNT start the row's mission file of that type, outside the campaign: one man and eight,
// the campaign's difficulty, nothing saved
#[test]
fn lone_wolf_and_terrorist_hunt_start_the_rows_file_of_their_type() {
    for (button, name, men) in [(6, "a01.lwf", 1), (7, "a01.tht", 8)] {
        let (mut s, _root, _user) = one_shot_shell();
        let c = camp_made(&s, "one", 2, 2);
        s.goto("campaign");
        let row = s.camp_rows(18).iter().position(|r| r.contains("Zulu")).unwrap();
        s.camp_pick_row(18, row);
        let before = std::fs::read_dir(camp_roots(&s).user.join(&c.record.folder)).unwrap().count();
        s.take_effects();
        camp_button(&mut s, button);
        assert_eq!(starts(&mut s).unwrap(), ["--mission", name, "--difficulty", "hard"]);
        assert_eq!(s.roster_limit, men);
        assert_eq!(s.camp_return_state(), format!("campaign:one:Alpha:camp0000:{name}"));
        assert_eq!(std::fs::read_dir(camp_roots(&s).user.join(&c.record.folder)).unwrap().count(), before);
    }
}

// A mission with no file of the type, or no record of it, has that button off
#[test]
fn a_mission_without_the_file_or_the_record_has_the_button_off() {
    let (mut s, _root, _user) = one_shot_shell();
    camp_made(&s, "one", 1, 3);
    s.goto("campaign");
    let off = |s: &mut Shell, title: &str| {
        let row = s.camp_rows(18).iter().position(|r| r.contains(title)).unwrap();
        s.camp_pick_row(18, row);
        [6, 7].map(|id| s.disabled(s.widgets().iter().find(|w| w.id == id && w.kind.is_button()).unwrap()))
    };
    assert_eq!(off(&mut s, "Zulu"), [false, false]);
    // a02: the lone wolf's file has no record, the hunt's record no file
    assert_eq!(off(&mut s, "Black"), [true, true]);
    assert_eq!(off(&mut s, "Coda"), [true, true]);
    s.take_effects();
    camp_button(&mut s, 6);
    assert_eq!(starts(&mut s), None);
}

// A one-shot mission's record names its five kits: the men added to its roster start from them; a practice after it
// does not
#[test]
fn a_one_shot_missions_record_names_its_mens_kits() {
    let (mut s, _root, _user) = one_shot_shell();
    camp_made(&s, "one", 1, 2);
    s.goto("campaign");
    let row = s.camp_rows(18).iter().position(|r| r.contains("Zulu")).unwrap();
    s.camp_pick_row(18, row);
    camp_button(&mut s, 7);
    assert_eq!(s.record_kits.as_ref().map(|k| k.join(" ")).as_deref(), Some("rtht.kit atht.kit dtht.kit etht.kit stht.kit"));
    assert_eq!(s.roster_kit_name("Sniper").as_deref(), Some("stht.kit"));
    s.goto("campaign");
    s.camp_pick_row(18, row);
    camp_button(&mut s, 4);
    assert_eq!(s.record_kits, None);
}

// RETRY PLAN after a one-shot: its man or eight, its record's kits and its pack again; the screen it comes back to is
// the campaign's
#[test]
fn a_one_shots_states_come_back_to_it() {
    let (mut s, _root, _user) = one_shot_shell();
    camp_made(&s, "one", 2, 2);
    s.restore("campaign:oneplan:Alpha:camp0000:a01.lwf");
    assert_eq!(starts(&mut s).unwrap(), ["--mission", "a01.lwf", "--difficulty", "hard"]);
    assert_eq!((s.roster_limit, s.record_kits.is_some()), (1, true));
    assert_eq!(s.camp_return_state(), "campaign:one:Alpha:camp0000:a01.lwf");
    s.restore("campaign:one:Alpha:camp0000:a01.lwf");
    assert_eq!(s.screen, "campaign");
    assert_eq!(starts(&mut s), None, "the screen only");
}

// A track that did not start is not one that plays: the main menu asks for it again
#[test]
fn the_menu_track_is_asked_for_again_when_it_did_not_start() {
    let mut s = shell();
    s.goto("main_menu");
    assert_eq!(music_asked(&mut s), [Some((2, true))]);
    s.cd_refused(2);
    s.goto("credits_none");
    s.goto("main_menu");
    assert_eq!(music_asked(&mut s), [Some((2, true))], "refused by the sound layer");
    // Settings read with the music off: nothing plays, and turning it on has the menu ask
    let off = HashMap::from([("menu_music".to_string(), Cvar::Bool(false))]);
    s.set_cvars(off);
    s.set_cvars(HashMap::from([("menu_music".to_string(), Cvar::Bool(true))]));
    music_asked(&mut s);
    s.goto("main_menu");
    assert_eq!(music_asked(&mut s), [Some((2, true))], "read with the music off");
}

// A mission for one man stays one man at any team size; the eight follows the setting
#[test]
fn one_mans_mission_stays_one_mans_at_any_team_size() {
    use super::roster_page::roster_cap;
    assert_eq!([roster_cap(4, 1), roster_cap(6, 1), roster_cap(6, 8)], [1, 1, 24]);
    let s = shell();
    assert_eq!(s.operatives_of("rm01.lwf", crate::mission::Difficulty::Medium), 1);
}

// ---------------------------------------------------------------- the menus' small things

#[test]
fn the_arrow_steps_every_eighth_of_a_second() {
    let mut s = shell();
    s.cursor = true;
    s.pointer_moved([100.0, 100.0]);
    let frame = |s: &mut Shell, at: f32| {
        s.time = at;
        s.draw().iter().rev().find_map(|d| match d {
            Draw::Bitmap { name, frame, .. } if name == CURSOR.0 => Some(*frame),
            _ => None,
        })
    };
    assert_eq!(frame(&mut s, 0.124), Some(0));
    assert_eq!(frame(&mut s, 0.126), Some(1));
    assert_eq!(frame(&mut s, 0.999), Some(7));
    assert_eq!(frame(&mut s, 1.001), Some(0));
}

/// The extractor's shape of more widgets, added to `screen`
fn add_widgets(s: &mut Shell, screen: &str, toml: &str) {
    let more = Menus::parse(&format!("[screens.{screen}]\n{toml}")).unwrap().screens.remove(screen).unwrap();
    s.menus.screens.get_mut(screen).unwrap().widgets.extend(more.widgets);
}

#[test]
fn a_label_too_wide_for_its_place_has_its_whole_text_as_a_tip() {
    let mut s = shell();
    let label = |x: i32, w: i32, key: &str| format!("[[screens.custom_mission.widgets]]\nkind = \"label\"\nid = -1\nx = {x}\ny = 300\nw = {w}\nh = 20\ntext_key = \"{key}\"\nfont = \"IMPACT14_A\"\n\n");
    add_widgets(&mut s, "custom_mission", &(label(100, 30, "A_LABEL_FAR_TOO_WIDE_FOR_IT") + &label(300, 300, "FITS")));
    s.goto("custom_mission");
    s.pointer_moved([105.0, 305.0]);
    s.tick(0.0);
    s.tick(0.6);
    assert_eq!(s.tooltip().map(|t| t.0).as_deref(), Some("A_LABEL_FAR_TOO_WIDE_FOR_IT"));
    s.pointer_moved([350.0, 305.0]);
    s.tick(0.0);
    s.tick(0.6);
    assert_eq!(s.tooltip(), None, "a text that fits");
    let mut cvars = our_cvars();
    cvars.insert("show_tooltips".to_string(), Cvar::Bool(false));
    s.set_cvars(cvars);
    s.pointer_moved([105.0, 305.0]);
    s.tick(0.0);
    s.tick(0.6);
    assert_eq!(s.tooltip(), None, "tips off");
}

#[test]
fn a_click_in_the_credits_goes_to_the_next_picture_and_past_the_last_leaves() {
    let mut s = shell();
    s.goto("credits");
    s.tick(0.6);
    s.pointer_moved([100.0, 100.0]);
    s.press();
    s.release();
    assert_eq!((s.screen.as_str(), s.slide), ("credits", 1));
    // The picture's own time starts at the click
    s.tick(0.6);
    assert_eq!(s.slide, 1);
    s.press();
    s.release();
    assert_eq!(s.screen, "main_menu");
}

#[test]
fn the_pads_confirm_steps_the_credits_and_back_leaves_them() {
    let mut s = shell();
    s.goto("credits");
    s.confirm();
    assert_eq!((s.screen.as_str(), s.slide), ("credits", 1));
    s.back();
    assert_eq!(s.screen, "main_menu");
}

/// The voice lines asked for since the last look
fn type_voices(s: &mut Shell) -> Vec<String> {
    s.take_effects().into_iter().filter_map(|e| match e {
        Effect::Voice(Some(v)) => Some(v),
        _ => None,
    }).collect()
}

#[test]
fn custom_mission_speaks_the_types_name_on_opening_and_on_another_type() {
    let mut s = shell();
    s.goto("custom_mission");
    assert_eq!(type_voices(&mut s), ["english/na_thunt.wav"]);
    // Every type has its own, in the list's order
    let mut said = Vec::new();
    s.focus = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 7);
    s.nav(Dir::Up);
    s.nav(Dir::Up);
    s.take_effects();
    for _ in 0..5 {
        s.nav(Dir::Down);
        said.extend(type_voices(&mut s));
    }
    assert_eq!(said, ["english/na_lnwlf.wav", "english/na_thunt.wav", "english/na_hstrc.wav", "english/na_dfnd.wav", "english/na_recon.wav"]);
    s.nav(Dir::Up);
    for _ in 0..4 {
        s.nav(Dir::Up);
    }
    assert_eq!(type_voices(&mut s).last().map(String::as_str), Some("english/na_aslt.wav"));
    // The type already picked, or another list, says nothing
    s.nav(Dir::Up);
    s.nav(Dir::Right);
    s.nav(Dir::Down);
    assert_eq!(type_voices(&mut s), Vec::<String>::new());
    // Back from the game: the type it was left with
    s.goto("main_menu");
    s.take_effects();
    s.restore("custom_mission:3:0:0:20");
    assert_eq!(type_voices(&mut s), ["english/na_hstrc.wav"]);
}

/// A custom page with its two picture widgets, a hunt level whose briefing lists `pictures` and one
/// without any
fn picture_shell(pictures: &[&str]) -> (Shell, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    for dir in ["data/text/briefing", "data/bitmap"] {
        std::fs::create_dir_all(root.path().join(dir)).unwrap();
    }
    std::fs::write(root.path().join("data/text/briefing/cl01_2.brf"), format!("N\nL\nD\nT\n{}\n{}\n", pictures.len(), pictures.join("\n"))).unwrap();
    std::fs::write(root.path().join("data/text/briefing/cl02_2.brf"), "N\nL\nD\nT\n0\n").unwrap();
    for name in pictures {
        std::fs::write(root.path().join(format!("data/bitmap/{name}.rsb")), b"").unwrap();
    }
    let mut s = shell();
    s.assets = Assets::new(DataPath::plain(root.path()));
    let entry = |m: &str| Entry { mission: m.to_string(), name: m.to_uppercase(), picture: None };
    s.content.levels = vec![Vec::new(); 6];
    s.content.levels[2] = vec![entry("cl01_2"), entry("cl02_2")];
    let widget = |name: &str, fade: &str| format!("[[screens.custom_mission.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 402\ny = 213\nbitmap = \"{name}\"\n{fade}\n");
    add_widgets(&mut s, "custom_mission", &(widget("empty_picture", "") + &widget("blank_picture", "fade = { enable = 1, ms = 1000, x = 100 }\n")));
    (s, root)
}

/// The picture widgets' pictures, the front one and the one fading in over it with its alpha
fn pictures_shown(s: &Shell) -> (String, String, f32) {
    let at: Vec<(String, f32)> = s.draw().iter().filter_map(|d| match d {
        Draw::Bitmap { name, x, y, alpha, .. } if (*x, *y) == (402.0, 213.0) => Some((name.clone(), *alpha)),
        _ => None,
    }).collect();
    (at[0].0.clone(), at[1].0.clone(), at[1].1)
}

#[test]
fn a_custom_levels_pictures_take_turns_every_five_seconds_the_second_first() {
    let (mut s, _root) = picture_shell(&["p1", "p2", "p3"]);
    s.goto("custom_mission");
    s.tick(0.5);
    // Put up as the page opens: the file's second, half faded in
    assert_eq!(pictures_shown(&s), ("blank_picture".to_string(), "p2".to_string(), 0.5));
    s.tick(4.6);
    assert_eq!(pictures_shown(&s).1, "p3");
    assert_eq!(pictures_shown(&s).0, "p2");
    // A pick puts one up at once and leaves the five seconds running
    s.tick(2.0);
    s.cm_level = 1;
    s.focus = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 8);
    s.nav(Dir::Up);
    assert_eq!((s.cm_level, pictures_shown(&s).1.as_str()), (0, "p2"));
    s.tick(2.9);
    assert_eq!(pictures_shown(&s).1, "p2", "not yet: 4.9 s after the last turn");
    s.tick(0.2);
    assert_eq!(pictures_shown(&s).1, "p3", "the turn is due 5 s after the last one, whatever was picked");
}

#[test]
fn a_briefing_without_pictures_shows_the_empty_one() {
    let (mut s, _root) = picture_shell(&["p1"]);
    s.goto("custom_mission");
    assert_eq!(pictures_shown(&s).1, "p1", "one picture is shown as it is");
    s.focus = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 8);
    s.nav(Dir::Down);
    assert_eq!(pictures_shown(&s).1, "empty_picture");
}

#[test]
fn custom_mission_opens_with_the_choices_of_last_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("custom.txt");
    let opened = |names: &[&str]| {
        let mut s = shell();
        s.content.levels = vec![Vec::new(); 6];
        s.content.levels[1] = names.iter().map(|n| Entry { mission: n.to_lowercase(), name: n.to_string(), picture: None }).collect();
        s.cm_store = Some(store.clone());
        s.goto("custom_mission");
        s
    };
    // Nothing saved yet: our own
    let mut s = opened(&["ALPHA", "BRAVO ONE"]);
    assert_eq!((s.cm_type, s.cm_level, s.cm_difficulty, s.terrorists), (2, 0, 0, 20));
    (s.cm_type, s.cm_level, s.cm_difficulty, s.terrorists) = (1, 1, 2, 7);
    s.goto("main_menu");
    let s = opened(&["ALPHA", "BRAVO ONE"]);
    assert_eq!((s.cm_type, s.cm_level, s.cm_difficulty, s.terrorists), (1, 1, 2, 7));
    // The level is kept by its name, and one that is gone gives the first row
    assert_eq!(opened(&["AAA", "ALPHA", "BRAVO ONE"]).cm_level, 2);
    assert_eq!(opened(&["ALPHA"]).cm_level, 0);
}

#[test]
fn starting_a_mission_keeps_the_choices_and_the_games_way_back_wins() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = shell();
    s.content.levels = vec![Vec::new(); 6];
    s.content.levels[2] = vec![Entry { mission: "cl01_2".into(), name: "ONE".into(), picture: None }];
    s.cm_store = Some(dir.path().join("custom.txt"));
    s.goto("custom_mission");
    s.cm_difficulty = 1;
    s.start_custom();
    s.goto("main_menu");
    s.cm_difficulty = 0;
    s.goto("custom_mission");
    assert_eq!(s.cm_difficulty, 1);
    s.goto("main_menu");
    s.restore("custom_mission:2:0:2:9");
    assert_eq!((s.cm_difficulty, s.terrorists), (2, 9));
}

#[test]
fn a_missions_own_line_in_maxterrorists_lowers_the_most() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("data/mission")).unwrap();
    std::fs::write(root.path().join("data/mission/MaxTerrorists.txt"), "\"cl02_2.tht\" 12\n\"cl03_2.tht\" 45\n").unwrap();
    let mut s = shell();
    s.assets = Assets::new(DataPath::plain(root.path()));
    let entry = |m: &str| Entry { mission: m.to_string(), name: m.to_uppercase(), picture: None };
    s.content.levels = vec![Vec::new(); 6];
    s.content.levels[2] = vec![entry("cl01_2"), entry("cl02_2"), entry("cl03_2")];
    s.goto("custom_mission");
    s.terrorists = 25;
    assert_eq!(s.most_terrorists(), 30);
    s.focus = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 8);
    s.nav(Dir::Down);
    // The chosen number is brought down, and stays down on the next level
    assert_eq!((s.most_terrorists(), s.terrorists), (12, 12));
    s.nav(Dir::Down);
    assert_eq!((s.most_terrorists(), s.terrorists), (30, 12));
    // Ours: hunt_uncapped wins over the file
    let mut cvars = our_cvars();
    cvars.insert("hunt_uncapped".to_string(), Cvar::Bool(true));
    s.set_cvars(cvars);
    s.nav(Dir::Up);
    assert_eq!(s.most_terrorists(), crate::mission::HUNT_MOST as u32);
}

#[test]
fn the_press_at_a_sound_sliders_end_plays_its_sample_too() {
    let mut extra = String::from("[[screens.options.widgets]]\nkind = \"bitmap\"\nid = -1\nx = 469\ny = 71\nw = 124\nh = 14\nbitmap = \"op_sndfx_vlm\"\nframes = 21\npage = \"sound\"\n\n");
    for (id, x, bitmap) in [(57, 457, "opt_larrow"), (58, 593, "opt_rarrow")] {
        extra += &format!("[[screens.options.widgets]]\nkind = \"button\"\nid = {id}\nx = {x}\ny = 70\nw = 12\nh = 16\nbitmap = \"{bitmap}\"\npage = \"sound\"\n\n");
    }
    let mut s = shell_with(&extra);
    let mut cvars = our_cvars();
    cvars.insert("master_sound_volume".to_string(), Cvar::Float { value: 1.0, min: 0.0, max: 1.0, default: 0.5 });
    s.set_cvars(cvars);
    s.open_options();
    s.show_page("sound");
    s.focus = s.options_widgets.iter().position(|w| w.page.as_deref() == Some("sound") && w.id == 58);
    s.take_effects();
    s.confirm();
    assert!(s.take_effects().contains(&Effect::TestSound(57)));
}

// ---------------------------------------------------------------- the help window

const HELP_WINDOW: &str = "[screens.help_window]\noverlay = true\nwindow = true\n\
[[screens.help_window.widgets]]\nkind = \"rect\"\nid = -1\nx = 0\ny = 0\nlayer = 0\n\
[[screens.help_window.widgets]]\nkind = \"frame\"\nid = -1\nx = 0\ny = 0\nw = 1\nh = 1\nlayer = 1\n\
[[screens.help_window.widgets]]\nkind = \"frame\"\nid = -1\nx = 25\ny = 160\nw = 589\nh = 160\nlayer = 1\n\
[[screens.help_window.widgets]]\nkind = \"text_button\"\nid = 0\nx = 549\ny = 301\nw = 60\nh = 20\nbitmap = \"dial1_btn\"\nframes = 4\nfont = \"IMPACT14_A\"\nsound = \"I_Select.wav\"\nlayer = 2\n\
[[screens.help_window.widgets]]\nkind = \"text_button\"\nid = 1\nx = 549\ny = 241\nw = 60\nh = 20\nbitmap = \"dial1_btn\"\nframes = 4\nlayer = 2\n\
[[screens.help_window.widgets]]\nkind = \"text_button\"\nid = 2\nx = 549\ny = 271\nw = 60\nh = 20\nbitmap = \"dial1_btn\"\nframes = 4\nlayer = 2\n\
[[screens.help_window.widgets]]\nkind = \"list\"\nid = 3\nx = 26\ny = 161\nw = 520\nh = 159\nfont = \"IMPACT14_A\"\nlist_colours = [\"RSC_HELP_TEXTBOX_TEXT\"]\nlist_area = [479, 139]\nlist_text_inset = [5, 5]\nlist_scrollbar_rect = [502, 1, 15, 157]\nlist_scroll_bitmaps = [\"mps_up_arrow\", \"mps_dn_arrow\", \"mps_scrollbar\"]\nlayer = 2\n";

fn add_help_window(s: &mut Shell) {
    s.menus.screens.extend(Menus::parse(HELP_WINDOW).unwrap().screens);
}

/// The planning pages with the help window, their help files in a scratch data folder
fn help_shell() -> (Shell, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data/text/interface/english");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["Briefing", "Intel", "Roster", "Team", "Kit", "Plan", "Execute"] {
        std::fs::write(dir.join(format!("PM{name}Help1.txt")), format!("ABOUT {name}\r\n\r\nSECOND LINE\r\n")).unwrap();
    }
    let (mut s, _) = planning_shell();
    add_help_window(&mut s);
    s.assets = Assets::new(DataPath::plain(root.path()));
    (s, root)
}

#[test]
fn each_planning_pages_help_shows_its_own_file_with_exit_alone() {
    let (mut s, _root) = help_shell();
    for (page, name) in PLANNING_PAGES.iter().zip(["Briefing", "Intel", "Roster", "Kit", "Team", "Plan", "Execute"]) {
        s.goto(page);
        s.f1_help();
        let texts = drawn_texts(&s);
        assert!(texts.contains(&format!("ABOUT {name}")), "{page}: {texts:?}");
        assert!(texts.contains(&"SECOND LINE".to_string()), "{page}: its line breaks are kept");
        assert!(texts.contains(&"HELP_EXIT".to_string()), "{page}");
        assert!(!texts.iter().any(|t| t == "HELP_PREV" || t == "HELP_NEXT"), "{page}: one page");
        // The page's frame and the text's, with the help colours
        let frames: Vec<[f32; 4]> = s.draw().iter().filter_map(|d| match d {
            Draw::Outline { rect, .. } => Some(*rect),
            _ => None,
        }).collect();
        assert!(frames.contains(&[25.0, 160.0, 589.0, 160.0]), "{page}: {frames:?}");
        // A line three deep round the page, which shows through inside it
        for k in 0..3 {
            let k = k as f32;
            assert!(frames.contains(&[20.0 + k, 37.0 + k, 599.0 - 2.0 * k, 360.0 - 2.0 * k]), "{page}, line {k}: {frames:?}");
        }
        assert!(!s.draw().iter().any(|d| matches!(d, Draw::Fill { rect, .. } if *rect == [20.0, 37.0, 599.0, 360.0])), "{page}: the page is not filled");
        s.back();
        assert!(s.prompt.is_none() && s.screen == *page, "{page}: ESC is EXIT");
    }
}

#[test]
fn a_long_help_text_wraps_and_scrolls_to_its_end_and_no_further() {
    let (mut s, root) = help_shell();
    let long = format!("{}\nTHE END", "WORD ".repeat(900));
    std::fs::write(root.path().join("data/text/interface/english/PMPlanHelp1.txt"), long).unwrap();
    s.goto("planning_plan");
    s.f1_help();
    let shown = drawn_texts(&s);
    let first = shown.iter().find(|t| t.starts_with("WORD")).unwrap().clone();
    assert!(s.assets.text_width("IMPACT14_A", None, &first) <= 479.0 && first.contains(' '));
    assert!(!shown.contains(&"THE END".to_string()));
    for _ in 0..200 {
        s.nav(Dir::Down);
    }
    assert!(drawn_texts(&s).contains(&"THE END".to_string()));
    let end = drawn_texts(&s);
    s.nav(Dir::Down);
    s.wheel(-1.0);
    assert_eq!(drawn_texts(&s), end, "no further");
    s.nav(Dir::Up);
    assert!(!drawn_texts(&s).contains(&"THE END".to_string()));
    // The pad's confirm on EXIT closes it too
    s.confirm();
    assert!(s.prompt.is_none() && s.screen == "planning_plan");
}

#[test]
fn the_helps_exit_button_closes_it_under_the_mouse() {
    let (mut s, _root) = help_shell();
    s.goto("planning_briefing");
    s.f1_help();
    s.pointer_moved([560.0, 305.0]);
    s.press();
    s.release();
    assert!(s.prompt.is_none() && s.screen == "planning_briefing");
}

/// The options window with a MODS page's two lists, over an install of the mods `Alpha` (with a
/// ModsContents.txt) and `Beta` (without)
fn mod_help_shell() -> (Shell, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    for name in ["Alpha", "Beta"] {
        std::fs::create_dir_all(root.path().join("mods").join(name)).unwrap();
    }
    std::fs::write(root.path().join("mods/Alpha/ModsContents.txt"), "ALPHA HOLDS THIS\n").unwrap();
    let mut s = shell();
    add_help_window(&mut s);
    let list = |id: i64, y: i32| format!("[[screens.options.widgets]]\nkind = \"list\"\nid = {id}\nx = 200\ny = {y}\nw = 200\nh = 100\nlist_highlight = \"hl\"\npage = \"mods\"\n\n");
    add_widgets(&mut s, "options", &(list(96, 100) + &list(97, 250)));
    s.assets = Assets::new(DataPath::plain(root.path()));
    s.options_widgets = s.build_options_widgets();
    s.open_options();
    s.show_page("mods");
    (s, root)
}

#[test]
fn f1_on_the_mods_page_shows_the_last_picked_mods_contents() {
    let (mut s, _root) = mod_help_shell();
    s.f1_help();
    assert!(drawn_texts(&s).contains(&"HELP_NO_HELP_AVAILABLE".to_string()), "no mod picked yet");
    s.back();
    assert!(s.prompt.is_none() && s.options.is_some(), "back closes the help alone");
    let at = |s: &Shell, id: i64| s.options_widgets.iter().position(|w| w.page.as_deref() == Some("mods") && w.id == id).unwrap();
    let available = at(&s, 96);
    let rows = s.list_rows(available);
    let row = |name: &str| rows.iter().position(|r| r == name).unwrap();
    s.pick_in_list(available, row("Alpha"));
    s.focus = Some(available);
    s.f1_help();
    assert!(drawn_texts(&s).contains(&"ALPHA HOLDS THIS".to_string()), "{:?}", drawn_texts(&s));
    s.confirm();
    assert_eq!((s.prompt.is_none(), s.focus), (true, Some(available)), "EXIT, and the focus is where it was");
    s.pick_in_list(available, row("Beta"));
    s.f1_help();
    let texts = drawn_texts(&s);
    assert!(texts.contains(&"HELP_NO_HELP_AVAILABLE".to_string()) && !texts.contains(&"ALPHA HOLDS THIS".to_string()));
}

// ---------------------------------------------------------------- locked levels, cheat keys, ratings

const RATINGS_WINDOW: &str = "[screens.mission_rewards]\noverlay = true\nwindow = true\n\
[[screens.mission_rewards.widgets]]\nkind = \"label\"\nid = -1\nx = 24\ny = 20\nlayer = 2\n\
[[screens.mission_rewards.widgets]]\nkind = \"label\"\nid = -1\nx = 8\ny = 62\nw = 261\nh = 20\nlayer = 2\n\
[[screens.mission_rewards.widgets]]\nkind = \"label\"\nid = -1\nx = 273\ny = 62\nw = 361\nh = 20\nlayer = 2\n\
[[screens.mission_rewards.widgets]]\nkind = \"button\"\nid = 0\nx = 24\ny = 429\nw = 133\nh = 24\nlayer = 1\n\
[[screens.mission_rewards.widgets]]\nkind = \"button\"\nid = 1\nx = 24\ny = 399\nw = 133\nh = 24\nlayer = 1\n\
[[screens.mission_rewards.widgets]]\nkind = \"list\"\nid = 2\nx = 8\ny = 60\nw = 261\nh = 285\nlist_highlight = \"hl\"\nlist_area = [210, 255]\nlist_text_inset = [12, 28]\nlayer = 1\n\
[[screens.mission_rewards.widgets]]\nkind = \"list\"\nid = 3\nx = 273\ny = 60\nw = 361\nh = 285\nlist_area = [310, 255]\nlist_text_inset = [12, 28]\nlayer = 1\n";

/// CUSTOM MISSION with locks on: an install with one campaign pack whose game save folder holds a
/// save of `cl01` and a rating file, a user data folder with a rating file of its own, and the
/// hunt levels cl01, cl02, m00 and mp
struct Locked {
    s: Shell,
    root: tempfile::TempDir,
    user: tempfile::TempDir,
    theirs: PathBuf,
    ours: PathBuf,
}

fn locked_shell() -> Locked {
    let root = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let pack = root.path().join("mods").join("Rainbow Six");
    std::fs::create_dir_all(pack.join("mission")).unwrap();
    std::fs::write(pack.join("mission").join("mission.lst"), "1 1 \"cl01.mis\" \"cl01.brf\"\n").unwrap();
    std::fs::create_dir_all(pack.join("save").join("camp0000")).unwrap();
    std::fs::write(pack.join("save").join("camp0000").join("CL01.sav"), "").unwrap();
    let theirs = pack.join("save").join("cl02_tht.rat");
    std::fs::write(&theirs, "x;d1;Ann;1;2;3;t1;r1\n").unwrap();
    let own = crate::campaign_save::SaveRoots::for_pack(root.path(), "Rainbow Six", user.path()).user;
    std::fs::create_dir_all(&own).unwrap();
    let ours = own.join("cl01_tht.rat");
    std::fs::write(&ours, "x;d2;Bea;4;5;6;t2;r2\n").unwrap();
    let mut s = shell();
    s.menus.screens.extend(Menus::parse(RATINGS_WINDOW).unwrap().screens);
    add_widgets(&mut s, "custom_mission", "[[screens.custom_mission.widgets]]\nkind = \"list\"\nid = 10\nx = 210\ny = 393\nw = 245\nh = 70\nlist_area = [233, 58]\ntext_key = \"CMW_LOCKED_HELP\"\n");
    add_widgets(&mut s, "prompt", "[[screens.prompt.widgets]]\nkind = \"list\"\nid = 2\nx = 4\ny = 38\nw = 236\nh = 67\nlist_area = [213, 67]\n");
    s.assets = Assets::new(DataPath::plain(root.path()));
    s.camp_dir = Some(user.path().to_path_buf());
    s.locks.on = true;
    let entry = |m: &str, n: &str| Entry { mission: m.to_string(), name: n.to_string(), picture: None };
    s.content.levels = vec![Vec::new(); 6];
    s.content.levels[2] = vec![entry("cl01_tht", "FIRST"), entry("cl02_tht", "SECOND"), entry("m00_tht", "COURSE"), entry("mp_tht", "MULTI")];
    s.cm_type = 2;
    s.goto("custom_mission");
    Locked { s, root, user, theirs, ours }
}

fn pick_level(s: &mut Shell, level: usize) {
    let list = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 8).unwrap();
    s.pick_in_list(list, level);
}

/// Whether a start went through since the effects were last taken: the game started, or the
/// planning was asked for (these menus have no planning pages, and say so)
fn goes(s: &mut Shell) -> bool {
    let asked = s.message.take().is_some_and(|m| m.starts_with("planning_briefing"));
    s.take_effects().iter().any(|e| matches!(e, Effect::Start(_))) || asked
}

/// Whether START is dark, does nothing and the note is lit, as a locked level has it; an open one
/// has the opposite of each
fn locked_now(s: &mut Shell) -> bool {
    let start = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 0).unwrap();
    let note = s.menus.screen("custom_mission").unwrap().widgets.iter().find(|w| w.id == 10).cloned().unwrap();
    let dark = s.disabled(&s.menus.screen("custom_mission").unwrap().widgets[start].clone());
    let lit = s.note_colour(&note) == "RSC_CMW_TEXT_OTHER";
    s.take_effects();
    s.start_custom();
    let started = goes(s);
    assert_eq!((lit, started), (dark, !dark), "dark START, lit note and no start go together");
    dark
}

#[test]
fn a_custom_level_is_open_by_its_save_its_name_or_the_option() {
    let mut l = locked_shell();
    assert!(!locked_now(&mut l.s), "a campaign save of cl01");
    pick_level(&mut l.s, 1);
    assert!(locked_now(&mut l.s), "no save of cl02");
    for level in [2, 3] {
        pick_level(&mut l.s, level);
        assert!(!locked_now(&mut l.s), "a training and a multiplayer level are never locked");
    }
    // The launcher's option, read as the page opens
    let file = l.user.path().join("launcher-options.txt");
    std::fs::write(&file, "unlock_all_levels=on\n").unwrap();
    l.s.goto("main_menu");
    l.s.locks.options_file = Some(file);
    l.s.cm_level = 1;
    l.s.goto("custom_mission");
    assert!(!locked_now(&mut l.s));
}

#[test]
fn a_test_run_and_the_games_way_back_are_not_held_by_a_lock() {
    let mut l = locked_shell();
    l.s.goto("main_menu");
    l.s.take_effects();
    l.s.restore("custom_mission:2:1:0:20:plan");
    assert!(goes(&mut l.s), "RETRY PLAN's way back starts");
    assert!(locked_now(&mut l.s), "and the page holds the level back");
    l.s.locks.on = false;
    l.s.goto("custom_mission");
    pick_level(&mut l.s, 1);
    assert!(!locked_now(&mut l.s));
}

#[test]
fn f12_opens_the_listed_levels_after_an_even_key_and_f10_takes_the_keys_back() {
    let mut l = locked_shell();
    pick_level(&mut l.s, 1);
    l.s.function_key(12);
    assert!(locked_now(&mut l.s), "no key before it");
    l.s.function_key(1);
    l.s.function_key(12);
    assert!(locked_now(&mut l.s), "an odd key is the other mask");
    for even in [2, 4, 6, 8] {
        l.s.function_key(even);
        l.s.function_key(10);
        l.s.function_key(12);
        assert!(locked_now(&mut l.s), "F10 clears them (the original sets one: its bug)");
        l.s.function_key(even);
        l.s.function_key(12);
        assert!(!locked_now(&mut l.s), "F{even} then F12");
        // Another type fills its list again, locked as before
        let types = l.s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 7).unwrap();
        l.s.pick_in_list(types, 1);
        l.s.pick_in_list(types, 2);
        pick_level(&mut l.s, 1);
        assert!(locked_now(&mut l.s));
        l.s.function_key(10);
    }
}

#[test]
fn f11_opens_the_ratings_after_an_odd_key_and_f9_takes_the_keys_back() {
    let mut l = locked_shell();
    l.s.function_key(11);
    l.s.function_key(2);
    l.s.function_key(11);
    assert_eq!(l.s.screen, "custom_mission");
    for odd in [1, 3, 5, 7] {
        l.s.function_key(odd);
        l.s.function_key(9);
        l.s.function_key(11);
        assert_eq!(l.s.screen, "custom_mission", "F9 clears them");
        l.s.function_key(odd);
        l.s.function_key(11);
        assert_eq!(l.s.screen, "mission_rewards", "F{odd} then F11");
        l.s.back();
        assert_eq!((l.s.screen.as_str(), l.s.cm_level), ("custom_mission", 0), "EXIT leaves the page as it was");
        l.s.function_key(9);
    }
}

#[test]
fn the_ratings_window_lists_the_files_and_a_picked_files_records() {
    let mut l = locked_shell();
    l.s.function_key(1);
    l.s.function_key(11);
    let texts = drawn_texts(&l.s);
    for word in ["MRW_TITLE", "MRW_LIST_1", "MRW_LIST_2", "MRW_CLEAR", "MRW_EXIT", "FIRST - CMW_TERRORIST_HUNT", "SECOND - CMW_TERRORIST_HUNT"] {
        assert!(texts.iter().any(|t| t == word), "{word}: {texts:?}");
    }
    let files = crate::ratings::list(l.theirs.parent().unwrap(), |s| s.to_string());
    let header = crate::ratings::header_row(|k| k.to_string());
    let list = |l: &Locked| l.s.widgets().iter().position(|w| w.id == 2 && w.kind == Kind::List).unwrap();
    // The pad reaches the list, and picks another file
    assert_eq!(l.s.focus, Some(list(&l)));
    let first = l.s.list_rows(list(&l));
    let theirs_at = first.iter().position(|r| r.starts_with("SECOND")).unwrap();
    if l.s.list_pick(list(&l)) != theirs_at {
        l.s.nav(if theirs_at == 1 { Dir::Down } else { Dir::Up });
    }
    let texts = drawn_texts(&l.s);
    let record = crate::ratings::record_row(&files[0].records[0]);
    // (without the fonts it is wider than its column, and is cut at the edge)
    assert!(texts.iter().any(|t| t.len() > 30 && header.starts_with(t.as_str())), "the header's space runs are kept: {texts:?}");
    assert!(texts.contains(&record), "{record:?} in {texts:?}");
}

#[test]
fn clear_asks_and_deletes_only_a_file_of_the_players_own() {
    let mut l = locked_shell();
    l.s.function_key(1);
    l.s.function_key(11);
    let clear = |s: &Shell| s.widgets().iter().position(|w| w.id == 0 && w.kind == Kind::Button).unwrap();
    let pick = |s: &mut Shell, name: &str| {
        let list = s.widgets().iter().position(|w| w.id == 2 && w.kind == Kind::List).unwrap();
        let at = s.list_rows(list).iter().position(|r| r.starts_with(name)).unwrap();
        s.pick_in_list(list, at);
    };
    // A file shipped with the game: CLEAR is dark
    pick(&mut l.s, "SECOND");
    let at = clear(&l.s);
    assert!(l.s.disabled(&l.s.widgets()[at].clone()));
    l.s.activate(at);
    assert!(l.s.prompt.is_none() && l.theirs.exists());
    // Ours: asked first; NO keeps it
    pick(&mut l.s, "FIRST");
    let at = clear(&l.s);
    l.s.activate(at);
    assert!(l.s.prompt.is_some(), "asked");
    assert!(drawn_texts(&l.s).iter().any(|t| t == "LSD_PROMPT"));
    l.s.back();
    assert!(l.ours.exists() && l.s.prompt.is_none() && l.s.screen == "mission_rewards");
    let at = clear(&l.s);
    l.s.activate(at);
    answer_yes(&mut l.s);
    assert!(!l.ours.exists(), "YES deletes it");
    assert!(l.theirs.exists());
    let list = l.s.widgets().iter().position(|w| w.id == 2 && w.kind == Kind::List).unwrap();
    assert_eq!(l.s.list_rows(list), ["SECOND - CMW_TERRORIST_HUNT"], "both lists are filled again");
    let exit = l.s.widgets().iter().position(|w| w.id == 1 && w.kind == Kind::Button).unwrap();
    l.s.activate(exit);
    assert_eq!(l.s.screen, "custom_mission");
    drop(l.root);
}

// ---------------------------------------------------------------- the loading screen before planning

/// A shell over a data folder with a campaign mission's and a course's briefing files and the
/// loading screen's pictures (their headers alone), but for `left_out`
fn loading_shell(left_out: &str) -> (Shell, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let put = |rel: &str, bytes: &[u8]| {
        let p = dir.path().join("data").join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    };
    put("text/briefing/cl01.brf", b"// Briefing\nMsn_Name_Cl01\nMsn_Place_Cl01\nMsn_Date_Cl01\nMsn_Time_Cl01\n3 // bitmaps\n");
    put("text/briefing/m00_course.brf", b"Course_Name\nCourse_Place\nCourse_Date\nCourse_Time\n");
    for name in ["pda_top", "pda_btm", "pda_left", "pda_right", "planning_load_rblogo", "planning_load_textbg", "planning_load_optional_end", "planning_load_lights", "pmw_screenlight", "pmw_titletbb"] {
        if name != left_out {
            let mut head = vec![0u8; 4];
            head.extend(145u32.to_le_bytes());
            head.extend(44u32.to_le_bytes());
            put(&format!("bitmap/{name}.rsb"), &head);
        }
    }
    let mut s = shell();
    s.assets = Assets::new(DataPath::plain(dir.path()));
    (s, dir)
}

fn pictures(d: &[Draw], picture: &str) -> Vec<(u32, f32, f32)> {
    d.iter().filter_map(|d| match d {
        Draw::Bitmap { name, frame, x, y, .. } if name == picture => Some((*frame, *x, *y)),
        _ => None,
    }).collect()
}

#[test]
fn the_loading_screen_names_the_mission_its_place_date_and_time() {
    let (s, _dir) = loading_shell("");
    assert_eq!(s.planning_load_texts("cl01"), ["MSN_NAME_CL01", "MSN_PLACE_CL01", "MSN_DATE_CL01", "MSN_TIME_CL01"]);
    assert_eq!(s.planning_load_texts("m00_course"), ["COURSE_NAME", "COURSE_PLACE", "COURSE_DATE", "COURSE_TIME"]);
    let d = s.planning_load_draws("LOAD_PP_INITIATE", 0, &s.planning_load_texts("cl01"));
    let at = |word: &str| d.iter().find_map(|d| match d {
        Draw::Text { text, x, y, font, .. } if text == word => Some((*x, *y, font.clone())),
        _ => None,
    }).unwrap_or_else(|| panic!("{word}: {d:?}"));
    // Without the fonts a line is 12 high
    for (i, head) in ["PMPW_LOADING_1", "PMPW_LOADING_2", "PMPW_LOADING_3", "PMPW_LOADING_4"].iter().enumerate() {
        assert_eq!(at(head), (256.0, 162.0 + 30.0 * i as f32, "OCRB10".to_string()));
    }
    assert_eq!(at("MSN_NAME_CL01"), (351.0, 165.0, "OCRB16_A".to_string()));
    assert_eq!(at("MSN_TIME_CL01"), (351.0, 255.0, "OCRB16_A".to_string()));
    let (_, y, font) = at("LOAD_PP_INITIATE");
    assert_eq!((y, font.as_str()), (435.0, "IMPACT14_A"));
}

#[test]
fn the_lamps_frames_go_by_the_draw() {
    let (s, _dir) = loading_shell("");
    let texts = Default::default();
    for (r, frames) in [(0, [4, 0, 2]), (50, [4, 0, 2]), (51, [5, 0, 2]), (75, [5, 0, 2]), (76, [5, 0, 3]), (90, [5, 0, 3]), (91, [5, 1, 3])] {
        let d = s.planning_load_draws("LOAD_PP_VERIFY", r, &texts);
        let lamps = pictures(&d, "planning_load_lights");
        assert_eq!(lamps, [(frames[0], 240.0, 21.0), (frames[1], 310.0, 21.0), (frames[2], 378.0, 21.0)], "{r}");
    }
    let d = s.planning_load_draws("LOAD_PP_VERIFY", 0, &texts);
    assert_eq!(pictures(&d, "pmw_screenlight"), (0..7).map(|i| (2, 253.0 + 20.0 * i as f32, 454.0)).collect::<Vec<_>>());
    assert_eq!(pictures(&d, "pmw_titletbb"), [(1, 248.0, 430.0)]);
    assert_eq!(pictures(&d, "planning_load_textbg").iter().map(|p| p.2).collect::<Vec<_>>(), [160.0, 190.0, 220.0, 250.0]);
    assert_eq!(pictures(&d, "planning_load_optional_end").iter().map(|p| p.2).collect::<Vec<_>>(), [190.0, 220.0, 250.0]);
    assert_eq!(pictures(&d, "planning_load_rblogo"), [(0, 54.0, 136.0)]);
    for (name, x, y) in [("pda_top", 0.0, 0.0), ("pda_btm", 0.0, 420.0), ("pda_left", 0.0, 37.0), ("pda_right", 620.0, 37.0)] {
        assert_eq!(pictures(&d, name), [(0, x, y)], "{name}");
    }
}

#[test]
fn a_missing_loading_picture_is_left_out_and_stops_nothing() {
    let (s, _dir) = loading_shell("planning_load_rblogo");
    let d = s.planning_load_draws("LOAD_PP_INITIATE", 0, &Default::default());
    assert!(pictures(&d, "planning_load_rblogo").is_empty());
    assert_eq!(pictures(&d, "pda_top").len(), 1);
    assert_eq!(pictures(&d, "pmw_screenlight").len(), 7);
}

#[test]
fn building_the_planning_pages_shows_the_loading_screen_at_each_step() {
    let (mut s, _dir) = loading_shell("");
    let words = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = words.clone();
    s.load_screen = Some(Box::new(move |_, d| {
        seen.borrow_mut().extend(d.unwrap_or_default().iter().filter_map(|d| match d {
            Draw::Text { text, .. } if text.starts_with("LOAD_PP_") => Some(text.clone()),
            _ => None,
        }));
    }));
    s.enter_planning("cl01", Default::default(), None);
    assert_eq!(*words.borrow(), ["LOAD_PP_INITIATE", "LOAD_PP_ESTABLISH", "LOAD_PP_VERIFY"]);
}

// ---------------------------------------------------------------- CLEAR's question, the choices' file

/// Puts the focus on the prompt's button `id`
fn light(s: &mut Shell, id: i64) {
    s.focus = s.widgets().iter().position(|w| w.id == id && w.kind.is_button());
    assert!(s.focus.is_some());
}

fn answer_yes(s: &mut Shell) {
    light(s, 0);
    s.enter();
    s.key_up(Input::Enter);
}

/// The ratings window with our own file picked and CLEAR's button
fn at_clear() -> (Locked, usize) {
    let mut l = locked_shell();
    l.s.function_key(1);
    l.s.function_key(11);
    let list = l.s.widgets().iter().position(|w| w.id == 2 && w.kind == Kind::List).unwrap();
    let at = l.s.list_rows(list).iter().position(|r| r.starts_with("FIRST")).unwrap();
    l.s.pick_in_list(list, at);
    let clear = l.s.widgets().iter().position(|w| w.id == 0 && w.kind == Kind::Button).unwrap();
    (l, clear)
}

#[test]
fn clears_question_opens_on_no_and_return_answers_what_has_the_focus() {
    let (mut l, clear) = at_clear();
    l.s.activate(clear);
    let focused = l.s.focus.map(|i| l.s.widgets()[i].id);
    assert_eq!(focused, Some(1), "NO");
    l.s.enter();
    l.s.key_up(Input::Enter);
    assert!(l.s.prompt.is_none() && l.ours.exists(), "Return on NO keeps the file");
}

#[test]
fn a_held_return_does_not_answer_clears_question() {
    let (mut l, clear) = at_clear();
    l.s.focus = Some(clear);
    // Return goes down on CLEAR and stays down, repeating
    l.s.enter();
    assert!(l.s.prompt.is_some(), "asked");
    l.s.enter();
    light(&mut l.s, 0);
    l.s.enter();
    assert!(l.s.prompt.is_some() && l.ours.exists(), "still asking");
    l.s.key_up(Input::Enter);
    l.s.enter();
    assert!(!l.ours.exists(), "a fresh press on YES answers");
}

#[test]
fn yes_deletes_only_the_file_that_was_asked_about() {
    // Written again, so of another size
    let (mut l, clear) = at_clear();
    l.s.activate(clear);
    std::fs::write(&l.ours, "x;d9;Cat;1;2;3;t9;r9\nx;d8;Dot;1;2;3;t8;r8\n").unwrap();
    std::fs::write(l.ours.with_file_name("zz_new_tht.rat"), "").unwrap();
    answer_yes(&mut l.s);
    assert!(l.ours.exists() && l.s.prompt.is_none(), "not the file asked about");
    let list = l.s.widgets().iter().position(|w| w.id == 2 && w.kind == Kind::List).unwrap();
    assert!(l.s.list_rows(list).iter().any(|r| r.starts_with("zz_new")), "the lists are read again");
    // The same size, written at another time
    let clear = l.s.widgets().iter().position(|w| w.id == 0 && w.kind == Kind::Button).unwrap();
    l.s.activate(clear);
    let file = std::fs::File::options().write(true).open(&l.ours).unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000)).unwrap();
    answer_yes(&mut l.s);
    assert!(l.ours.exists());
}

#[test]
fn a_run_that_keeps_off_the_players_files_has_clear_dark() {
    let (mut l, clear) = at_clear();
    l.s.hands_off = true;
    assert!(l.s.disabled(&l.s.widgets()[clear].clone()));
    l.s.ratings_action(0);
    assert!(l.s.prompt.is_none() && l.ours.exists());
}

/// CUSTOM MISSION over the hunt levels `(mission, title)`, its choices kept in `store`
fn choosing(store: &Path, levels: &[(String, String)]) -> Shell {
    let mut s = shell();
    s.content.levels = vec![Vec::new(); 6];
    s.content.levels[1] = levels.iter().map(|(m, n)| Entry { mission: m.clone(), name: n.clone(), picture: None }).collect();
    s.cm_store = Some(store.to_path_buf());
    s.goto("custom_mission");
    s
}

fn twenty(title: &str) -> Vec<(String, String)> {
    (0..20).map(|i| (format!("mission/m{i:02}.mis"), format!("{title} {i}"))).collect()
}

#[test]
fn the_choices_are_put_in_place_of_the_old_file_and_a_cut_one_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let (store, other) = (dir.path().join("custom.txt"), dir.path().join("other"));
    std::fs::write(&store, "old").unwrap();
    std::fs::hard_link(&store, &other).unwrap();
    let mut s = choosing(&store, &twenty("T"));
    s.cm_difficulty = 1;
    s.keep_custom_choices();
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "old", "the old file is not written over");
    assert!(std::fs::read_to_string(&store).unwrap().starts_with("type="));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "nothing left beside them");
    // A file without all four is as none: the page opens as on a first start
    let kind = crate::shell::content::mission_types()[1].key.clone();
    for cut in [format!("type={kind}\n"), format!("type={kind}\nlevel=m01.mis\ndifficulty=\nterrorists=7\n"), String::new()] {
        std::fs::write(&store, &cut).unwrap();
        let s = choosing(&store, &twenty("T"));
        assert_eq!((s.cm_type, s.cm_level, s.cm_difficulty, s.terrorists), (2, 0, 0, 20), "{cut:?}");
    }
}

#[test]
fn the_level_is_kept_by_its_mission_file_and_scrolled_into_view() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("custom.txt");
    let mut s = choosing(&store, &twenty("T"));
    (s.cm_type, s.cm_level) = (1, 15);
    s.keep_custom_choices();
    assert!(std::fs::read_to_string(&store).unwrap().contains("level=m15.mis\n"));
    // Other titles (another language), the same files
    let s = choosing(&store, &twenty("U"));
    assert_eq!((s.cm_type, s.cm_level), (1, 15));
    let list = s.menus.screen("custom_mission").unwrap().widgets.iter().position(|w| w.id == 8).unwrap();
    let w = s.menus.screen("custom_mission").unwrap().widgets[list].clone();
    let top = s.scroll.get(&("custom_mission".to_string(), list)).copied().unwrap_or(0);
    assert!(top <= 15 && 15 < top + s.list_visible(&w), "shown: top {top}");
    // A file written before holds the title
    let old = std::fs::read_to_string(&store).unwrap().replace("level=m15.mis", "level=U 7");
    std::fs::write(&store, old).unwrap();
    assert_eq!(choosing(&store, &twenty("U")).cm_level, 7);
}

// ---------------------------------------------------------------- the help window's text

#[test]
fn exit_of_the_mods_pages_help_works_under_the_mouse() {
    let (mut s, _root) = mod_help_shell();
    s.f1_help();
    s.pointer_moved([560.0, 305.0]);
    s.press();
    s.release();
    assert!(s.prompt.is_none() && s.options.is_some());
}

/// The PLAN page's help over the file's bytes
fn plan_help(bytes: &[u8]) -> Vec<String> {
    let (mut s, root) = help_shell();
    std::fs::write(root.path().join("data/text/interface/english/PMPlanHelp1.txt"), bytes).unwrap();
    s.goto("planning_plan");
    s.f1_help();
    drawn_texts(&s)
}

#[test]
fn a_help_file_is_read_in_either_coding_and_an_empty_one_says_there_is_no_help() {
    assert!(plan_help(b"caf\xe9\r\n").contains(&"caf\u{e9}".to_string()), "one byte a letter");
    assert!(plan_help("caf\u{e9}\n".as_bytes()).contains(&"caf\u{e9}".to_string()), "UTF-8");
    assert!(plan_help("\u{feff}FIRST\n".as_bytes()).contains(&"FIRST".to_string()), "with its mark");
    assert!(plan_help(b"").contains(&"HELP_NO_HELP_AVAILABLE".to_string()));
    assert!(plan_help(b" \r\n\r\n").contains(&"HELP_NO_HELP_AVAILABLE".to_string()));
}

#[test]
fn a_help_file_with_no_language_folder_is_found_by_its_plain_path() {
    let (mut s, root) = help_shell();
    std::fs::remove_file(root.path().join("data/text/interface/english/PMPlanHelp1.txt")).unwrap();
    std::fs::write(root.path().join("data/PMPlanHelp1.txt"), "PLAIN\n").unwrap();
    s.goto("planning_plan");
    s.f1_help();
    assert!(drawn_texts(&s).contains(&"PLAIN".to_string()), "{:?}", drawn_texts(&s));
}

#[test]
fn a_helps_lines_are_wrapped_once_for_each_opening_and_no_more_than_a_thousand() {
    let (mut s, _root) = help_shell();
    s.goto("planning_plan");
    s.f1_help();
    assert!(drawn_texts(&s).contains(&"ABOUT Plan".to_string()));
    for w in &mut s.prompt.as_mut().unwrap().widgets {
        if w.kind == Kind::List {
            w.text_key = Some("@ANOTHER".to_string());
        }
    }
    assert!(drawn_texts(&s).contains(&"ABOUT Plan".to_string()), "the lines are kept");
    s.back();
    s.f1_help();
    assert!(drawn_texts(&s).contains(&"ABOUT Plan".to_string()));
    let long = "LINE\n".repeat(1500);
    assert_eq!(s.wrap_first("IMPACT14_A", &long, 479.0, 1000).len(), 1000);
}

// ---------------------------------------------------------------- the ratings lists' edges

#[test]
fn the_ratings_texts_end_at_their_own_column() {
    let mut l = locked_shell();
    std::fs::write(&l.ours, format!("x;d2;{};4;5;6;t2;r2\n", "B".repeat(200))).unwrap();
    l.s.content.levels[2][0].name = "F".repeat(200);
    l.s.function_key(1);
    l.s.function_key(11);
    let list = l.s.widgets().iter().position(|w| w.id == 2 && w.kind == Kind::List).unwrap();
    let at = l.s.list_rows(list).iter().position(|r| r.starts_with('F')).unwrap();
    l.s.pick_in_list(list, at);
    let long: Vec<(f32, f32)> = l.s.draw().iter().filter_map(|d| match d {
        Draw::Text { text, x, font, .. } if text.contains("FFFF") || text.contains("BBBB") => Some((*x, *x + l.s.assets.text_width(font, None, text))),
        _ => None,
    }).collect();
    assert_eq!(long.len(), 2, "{long:?}");
    for (x, end) in long {
        let right = if x < 273.0 { 269.0 } else { 634.0 };
        assert!(end <= right, "{x}..{end}");
    }
}

#[test]
fn a_click_under_the_last_shown_rating_picks_nothing() {
    let mut l = locked_shell();
    for i in 0..20 {
        std::fs::write(l.ours.with_file_name(format!("z{i:02}_tht.rat")), "x;d;A;1;2;3;t;r\n").unwrap();
    }
    l.s.function_key(1);
    l.s.function_key(11);
    let list = l.s.widgets().iter().position(|w| w.id == 2 && w.kind == Kind::List).unwrap();
    let w = l.s.widgets()[list].clone();
    let shown = l.s.list_visible(&w) as f32;
    let before = l.s.list_pick(list);
    l.s.pointer_moved([w.x as f32 + 20.0, w.y as f32 + 28.0 + super::LIST_ROW * shown + 1.0]);
    l.s.press();
    l.s.release();
    assert_eq!(l.s.list_pick(list), before);
}

// ---------------------------------------------------------------- the loading screen's work

#[test]
fn the_loading_screen_reads_the_missions_texts_once_and_is_let_go_of() {
    let (mut s, dir) = loading_shell("");
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (out, brief) = (seen.clone(), dir.path().join("data/text/briefing/cl01.brf"));
    s.load_screen = Some(Box::new(move |_, d| {
        out.borrow_mut().push(d.map(|d| d.iter().any(|d| matches!(d, Draw::Text { text, .. } if text == "MSN_NAME_CL01"))));
        let _ = std::fs::write(&brief, b"Other_Name\nB\nC\nD\n");
    }));
    s.enter_planning("cl01", Default::default(), None);
    assert_eq!(*seen.borrow(), [Some(true), Some(true), Some(true), None], "three draws of one reading, then let go");
}

// ---------------------------------------------------------------------------- the right stick's pointer

// It comes up where the ring is, over the whole of what the menus show
#[test]
fn the_pointer_starts_on_the_ring() {
    let mut s = shell();
    s.nav(Dir::Down);
    let menu = s.pointer_menu().expect("a menu");
    assert_eq!(menu.screen, s.view);
    let [x, y, w, h] = rect_of(&s.widgets()[s.focus.unwrap()], &s.assets, &s.tables);
    assert_eq!(menu.origin, Some([x + w / 2.0, y + h / 2.0]));
}

#[test]
fn the_pointer_is_off_with_its_setting_and_in_play() {
    let mut s = shell();
    s.set_cvars(HashMap::from([("pad_pointer".to_string(), Cvar::Bool(false))]));
    assert!(s.pointer_menu().is_none(), "the setting is off");
    s.set_cvars(HashMap::from([("pad_pointer".to_string(), Cvar::Bool(true))]));
    assert!(s.pointer_menu().is_some());
    s.screen = IN_GAME.to_string();
    assert!(s.pointer_menu().is_none(), "the game, no menu open");
    assert!(s.open_quick_menu());
    assert!(s.pointer_menu().is_some(), "the quick menu over it");
}

#[test]
fn a_hidden_pointer_takes_its_arrow_and_leaves_the_ring_where_it_was() {
    let mut s = shell();
    s.cursor = true;
    s.pointer_moved([440.0, 325.0]);
    let at = s.focus;
    let arrow = |s: &Shell| s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == CURSOR.0));
    assert!(arrow(&s));
    s.pointer_hidden();
    assert!(!arrow(&s) && s.steered, "no arrow, the ring back");
    assert_eq!(s.focus, at, "at the item last under it");
}

#[test]
fn the_pointer_held_at_a_texts_edge_scrolls_it() {
    let (mut s, dir) = brief_shell();
    s.goto("planning_briefing");
    assert!(s.pointer_menu().unwrap().areas.is_empty(), "the short text has no more");
    s.brief.brf.as_mut().unwrap().briefs[1].text = "long.txt".into();
    let long: String = (0..30).map(|k| format!("line {k}\n")).collect();
    std::fs::write(dir.join("data/text/briefing/english/long.txt"), long).unwrap();
    let areas = s.pointer_menu().unwrap().areas;
    assert_eq!(areas.len(), 1);
    assert_eq!((areas[0].up, areas[0].down), (false, true));
    // A tenth of a second of full push is a row, as the right stick's scroll goes
    for _ in 0..5 {
        s.pointer_scroll(0, 0.05);
    }
    assert_eq!(s.brief.text_top, 2);
    let areas = s.pointer_menu().unwrap().areas;
    assert_eq!((areas[0].up, areas[0].down), (true, true));
    s.pointer_scroll(0, -0.11);
    assert_eq!(s.brief.text_top, 1);
    let _ = std::fs::remove_dir_all(dir);
}

// ------------------------------------------------------------------ movies

mod movies {
    use super::*;

    /// A shell over a data folder of its own with these movie files in it, after `mods`' folders
    fn movie_shell(name: &str, files: &[&str], modded: &[&str]) -> Shell {
        let dir = std::env::temp_dir().join(format!("rr-movie-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (root, files) in [("data/video", files), ("mods/a/video", modded)] {
            std::fs::create_dir_all(dir.join(root)).unwrap();
            for f in files {
                std::fs::write(dir.join(root).join(f), b"x").unwrap();
            }
        }
        let mut s = shell();
        s.assets.dp = DataPath::from_parts(vec![dir.join("mods/a"), dir.join("data")], vec!["a".to_string()], dir.clone());
        s
    }

    const ALL: [&str; 4] = ["splash.mpg", "BOintro.mpg", "BOendgame.mpg", "BOfinal.mpg"];

    fn playing(s: &Shell) -> Option<String> {
        s.movie().map(|(p, _)| p.file_name().unwrap().to_string_lossy().to_lowercase())
    }

    fn tap(s: &mut Shell, input: Input) {
        s.movie_input(input, true);
        s.movie_input(input, false);
    }

    #[test]
    fn a_start_plays_the_splash_then_the_intro_then_the_main_menu_with_its_music() {
        let mut s = movie_shell("start", &ALL, &[]);
        s.play_start_movies();
        assert_eq!(playing(&s).as_deref(), Some("splash.mpg"));
        assert!(!s.take_effects().iter().any(|e| matches!(e, Effect::Music { .. })), "no menu music under a movie");
        assert!(s.draw().is_empty());
        s.movie_over();
        assert_eq!(playing(&s).as_deref(), Some("bointro.mpg"));
        s.movie_over();
        assert_eq!(playing(&s), None);
        assert!(s.take_effects().contains(&Effect::Music { track: 2, looped: true }));
        assert!(!s.draw().is_empty());
    }

    #[test]
    fn show_movies_off_keeps_the_two_of_a_start_away_and_only_those() {
        let mut s = movie_shell("off", &ALL, &[]);
        s.registry.insert("PlayIntroMovie".to_string(), crate::winreg::RegValue::Str("FALSE".to_string()));
        s.play_start_movies();
        assert_eq!(playing(&s), None);
        s.restore("credits:final");
        s.tick(1.1);
        s.tick(1.1);
        assert_eq!(playing(&s).as_deref(), Some("bofinal.mpg"));
    }

    #[test]
    fn letting_go_skips_one_movie_and_pressing_does_nothing() {
        let mut s = movie_shell("skip", &ALL, &[]);
        s.play_start_movies();
        // The release of something that went down before the movie
        s.movie_input(Input::Enter, false);
        s.movie_input(Input::Enter, true);
        s.confirm();
        assert_eq!(playing(&s).as_deref(), Some("splash.mpg"));
        s.movie_input(Input::Enter, false);
        assert_eq!(playing(&s).as_deref(), Some("bointro.mpg"));
        tap(&mut s, Input::PadB);
        assert_eq!(playing(&s), None);
        assert!(!s.movie_input(Input::PadB, true), "no movie, nothing taken");
    }

    #[test]
    fn a_wheel_step_skips_and_the_pointer_and_the_sticks_do_not() {
        let mut s = movie_shell("wheel", &ALL, &[]);
        s.play_start_movies();
        s.pointer_moved([10.0, 10.0]);
        tap(&mut s, Input::PadLUp);
        assert_eq!(playing(&s).as_deref(), Some("splash.mpg"));
        s.wheel(1.0);
        assert_eq!(playing(&s).as_deref(), Some("bointro.mpg"));
    }

    #[test]
    fn a_missing_or_unreadable_movie_goes_to_the_main_menu_at_once() {
        let mut s = movie_shell("missing", &["BOintro.mpg"], &[]);
        s.play_start_movies();
        assert_eq!(playing(&s), None, "the first of the two is missing");
        assert!(s.take_effects().contains(&Effect::Music { track: 2, looped: true }));
        let mut s = movie_shell("broken", &ALL, &[]);
        s.play_start_movies();
        s.movie_failed("not a movie");
        assert_eq!(playing(&s), None);
    }

    #[test]
    fn a_mods_movie_comes_before_the_datas() {
        let mut s = movie_shell("mod", &ALL, &["splash.mpg"]);
        s.play_start_movies();
        assert!(s.movie().unwrap().0.components().any(|c| c.as_os_str() == "mods"));
        s.movie_over();
        assert!(!s.movie().unwrap().0.components().any(|c| c.as_os_str() == "mods"));
    }

    #[test]
    fn the_final_movie_follows_the_campaigns_credits_and_no_others() {
        let mut s = movie_shell("final", &ALL, &[]);
        s.goto("credits");
        s.tick(1.1);
        s.tick(1.1);
        assert_eq!((s.screen.as_str(), playing(&s)), ("main_menu", None));
        s.restore("credits:final");
        assert_eq!(s.screen, "credits");
        s.take_effects();
        s.tick(1.1);
        s.tick(1.1);
        assert_eq!((s.screen.as_str(), playing(&s).as_deref()), ("main_menu", Some("bofinal.mpg")));
        assert!(!s.take_effects().iter().any(|e| matches!(e, Effect::Music { .. })));
        s.movie_over();
        assert!(s.take_effects().contains(&Effect::Music { track: 2, looped: true }));
        // Credits left early play nothing, and the next credits are not the campaign's
        s.restore("credits:final");
        s.goto("main_menu");
        assert_eq!(playing(&s), None);
        s.goto("credits");
        s.tick(1.1);
        s.tick(1.1);
        assert_eq!(playing(&s), None);
    }

    #[test]
    fn credits_that_end_the_program_play_the_campaigns_final_movie_first() {
        let mut s = movie_shell("final-quits", &ALL, &[]);
        s.credits_end_quits = true;
        s.restore("credits:final");
        s.take_effects();
        s.tick(1.1);
        s.tick(1.1);
        assert_eq!(playing(&s).as_deref(), Some("bofinal.mpg"));
        s.tick(1.1);
        assert!(!s.take_effects().contains(&Effect::Quit), "not before the movie is over");
        s.movie_over();
        assert!(s.take_effects().contains(&Effect::Quit));
        // Without the movie the program ends at once
        let mut s = movie_shell("final-missing", &["BOintro.mpg"], &[]);
        s.credits_end_quits = true;
        s.restore("credits:final");
        s.take_effects();
        s.tick(1.1);
        s.tick(1.1);
        assert!(s.take_effects().contains(&Effect::Quit));
    }

    #[test]
    fn the_pointer_is_followed_under_a_movie() {
        let mut s = movie_shell("pointer", &ALL, &[]);
        s.play_start_movies();
        s.pointer_moved([123.0, 45.0]);
        s.movie_over();
        s.movie_over();
        assert_eq!((playing(&s), s.pointer), (None, [123.0, 45.0]));
        assert!(s.pointer_seen);
    }

    #[test]
    fn a_picture_or_dump_run_plays_no_movie() {
        let mut s = movie_shell("hidden", &ALL, &[]);
        s.movies_off = true;
        s.play_start_movies();
        assert_eq!(playing(&s), None);
        s.campaign_ends = true;
        s.open_debrief(debrief(debrief::Outcome::Success, false));
        assert_eq!(playing(&s), None);
    }

    #[test]
    fn the_end_movie_stands_before_the_results_of_the_won_last_mission() {
        let mut s = movie_shell("end", &ALL, &[]);
        s.campaign_ends = true;
        assert!(s.open_debrief(debrief(debrief::Outcome::Success, false)));
        assert_eq!(playing(&s).as_deref(), Some("boendgame.mpg"));
        s.tick(20.0);
        assert!(!s.results_shown(), "the picture's time starts after the movie");
        // Only the left button, or the pad's A, going down
        tap(&mut s, Input::Escape);
        s.movie_input(Input::Mouse1, false);
        s.wheel(1.0);
        assert!(playing(&s).is_some());
        s.movie_input(Input::Mouse1, true);
        assert_eq!(playing(&s), None);
        assert_eq!(s.screen, "results");
        // A lost one, and STATUS DISPLAY, show none
        for (outcome, in_game) in [(debrief::Outcome::Failure, false), (debrief::Outcome::Success, true)] {
            let mut s = movie_shell("lost", &ALL, &[]);
            s.campaign_ends = true;
            s.open_debrief(debrief(outcome, in_game));
            assert_eq!(playing(&s), None);
        }
    }

    #[test]
    fn a_movie_is_its_own_size_in_the_middle_until_asked_to_be_larger() {
        let mut s = shell();
        assert_eq!(s.movie_rect((640, 480), [1920, 1080]), [640.0, 300.0, 640.0, 480.0]);
        assert_eq!(s.movie_rect((640, 272), [1920, 1080]), [640.0, 404.0, 640.0, 272.0]);
        s.set_cvars(HashMap::from([("movie_fit".to_string(), Cvar::Bool(true))]));
        assert_eq!(s.movie_rect((640, 480), [1920, 1080]), [240.0, 0.0, 1440.0, 1080.0]);
        assert_eq!(s.movie_rect((640, 272), [1920, 1080]), [0.0, 132.0, 1920.0, 816.0]);
    }

    #[test]
    fn the_movies_clock_is_the_sounds_and_the_real_one_without_it() {
        use crate::shell::movie::Clock;
        // Sound taken in pieces of 2048 samples at 44.1 kHz by a device a little slow
        let mut c = Clock::default();
        let piece = 2048.0 / 44_100.0;
        for frame in 0..5400 {
            let real = frame as f64 / 60.0;
            let sound = (real * 0.999 / piece).floor() * piece;
            let t = c.read(real, Some(sound));
            assert!((t - sound) <= 0.11 && t >= sound, "{t} against {sound} at {real}");
        }
        let mut c = Clock::default();
        assert_eq!((c.read(0.0, None), c.read(2.5, None)), (0.0, 2.5));
        // The sound ends, or the device stops taking it: the movie goes on
        let mut c = Clock::default();
        c.read(1.0, Some(1.0));
        assert_eq!(c.read(1.05, Some(1.0)), 1.05);
        assert_eq!(c.read(3.0, Some(1.0)), 3.0);
        let mut c = Clock::default();
        c.read(1.0, Some(1.0));
        assert_eq!(c.read(1.2, None), 1.2);
    }

    #[test]
    fn a_movies_picture_turns_into_colours_of_studio_range() {
        // ITU-R BT.601: black is 16, white 235, and a chroma of 128 is grey
        let p = crate::video::Picture { y: vec![16, 235, 81], cb: vec![128, 90], cr: vec![128, 240], time: 0.0 };
        let c = p.rgba(3, 1);
        assert_eq!(&c[..8], [0, 0, 0, 255, 255, 255, 255, 255]);
        assert!(c[8] >= 254 && c[9] <= 1 && c[10] <= 1, "red: {:?}", &c[8..12]);
    }
}

#[test]
fn a_click_on_another_types_row_speaks_as_the_pads_pick_does() {
    let mut s = shell();
    s.goto("custom_mission");
    s.take_effects();
    // The types' list starts at (25, 61); its first row is inside the first pixels under its top
    click(&mut s, [30.0, 63.0]);
    assert_eq!((s.cm_type, type_voices(&mut s)), (0, vec!["english/na_aslt.wav".to_string()]));
    click(&mut s, [30.0, 63.0]);
    assert_eq!(type_voices(&mut s), Vec::<String>::new());
}

/// Reads the game's data named by RR_DATA; passes without
#[test]
fn every_types_voice_is_among_the_games_sounds() {
    let Some(data) = std::env::var_os("RR_DATA") else { return };
    let root = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(data, root.path().join("data")).unwrap();
    let dp = DataPath::plain(root.path());
    for (_, file) in custom_page::TYPE_VOICES {
        assert!(crate::langpath::find_with(&format!("sound/english/{file}.wav"), |r| dp.find(r)).is_some(), "{file}");
    }
}

/// A finished mission's table of four men, its colours told apart
fn table_shell() -> Shell {
    use debrief::{Health, Operative};
    let mut s = shell();
    s.tables.colours.insert("RSC_SS_TEXT_BRIGHT".into(), [1, 1, 1]);
    s.tables.colours.insert("RSC_SS_TEXT_DARK".into(), [2, 2, 2]);
    let man = |name: &str, team: u32, health: Health, [kills, hit_percent, fired, taken]: [u32; 4]| Operative { name: name.into(), team, health, kills, hit_percent, fired, taken, ..Default::default() };
    let mut d = debrief(debrief::Outcome::Aborted, false);
    d.team = vec![
        man("delta", 0, Health::Wounded, [1, 50, 10, 2]),
        man("Alpha", 1, Health::Dead, [3, 20, 30, 0]),
        man("charlie", 2, Health::Whole, [1, 90, 20, 1]),
        man("Bravo", 1, Health::Incapacitated, [0, 70, 40, 3]),
    ];
    s.open_debrief(d);
    s
}

const NAMES: [&str; 4] = ["delta", "Alpha", "charlie", "Bravo"];
/// The headings' middles, left to right: team, health, name, kills, hit percentage, fired, taken
const HEADS: [[f32; 2]; 7] = [[33.0, 50.0], [51.0, 50.0], [128.0, 50.0], [209.0, 50.0], [235.0, 50.0], [261.0, 50.0], [287.0, 50.0]];
const HEAD_ART: [&str; 7] = ["ss_sortping", "ss_sorthealth", "ss_sortname", "ss_sortkills", "ss_sorthitpercentage", "ss_sortroundsfired", "ss_sortroundstaken"];

/// A man's row's middle, by its place in the table
fn row(n: usize) -> [f32; 2] {
    [128.0, 68.0 + 19.0 * n as f32]
}

#[test]
fn the_results_of_four_teams_of_six_stay_in_the_window_and_scroll_to_the_last_man() {
    let mut s = table_shell();
    let mut d = s.debrief.clone().unwrap();
    let one = d.team[0].clone();
    d.team = (0..24).map(|n| debrief::Operative { name: format!("man{n:02}"), ..one.clone() }).collect();
    s.open_debrief(d);
    let shown = |s: &Shell| -> Vec<(String, f32)> {
        s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, x, y, .. } if x < 200.0 && text.starts_with("man") => Some((text, y)), _ => None }).collect()
    };
    let first = shown(&s);
    assert_eq!((first.len(), first[0].0.as_str()), (17, "man00"));
    // The totals' row under the last of them ends over the window's foot
    assert!(first[16].1 + 19.0 + 18.0 < 407.0, "{first:?}");
    for _ in 0..30 {
        s.wheel(-1.0);
    }
    let last = shown(&s);
    assert_eq!((last[0].0.as_str(), last[16].0.as_str()), ("man07", "man23"));
    assert_eq!(last[0].1, first[0].1, "in the same places");
    // A click takes the man whose row is there now
    s.pointer = row(0);
    assert_eq!(s.table_cell_at(s.pointer), Some(debrief::Cell::Row(7, Some(2))));
    for _ in 0..30 {
        s.wheel(1.0);
    }
    // The pad's focus takes the rows with it
    s.table.focus = Some(debrief::Cell::Row(16, None));
    assert!(s.table_nav(Dir::Down));
    assert_eq!(shown(&s)[0].0, "man01");
}

/// The men's names in the order their rows stand
fn rows_shown(s: &Shell) -> Vec<String> {
    let mut at: Vec<(f32, String)> = s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, x, y, .. } if x < 200.0 && NAMES.contains(&text.as_str()) => Some((y, text)), _ => None }).collect();
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    at.into_iter().map(|(_, n)| n).collect()
}

fn lit_headings(s: &Shell) -> Vec<usize> {
    s.draw().into_iter().filter_map(|d| match d { Draw::Bitmap { name, frame: 1, .. } => HEAD_ART.iter().position(|h| *h == name), _ => None }).collect()
}

/// The places of the rows drawn with the picked art
fn picked_rows(s: &Shell) -> Vec<usize> {
    s.draw().into_iter().filter_map(|d| match d { Draw::Bitmap { name, frame: 1, y, .. } if name.starts_with("ss_name_") => Some(((y - 59.0) / 19.0) as usize), _ => None }).collect()
}

#[test]
fn the_results_open_in_the_given_order_with_the_name_lit_and_the_first_man_picked() {
    let s = table_shell();
    assert_eq!(rows_shown(&s), NAMES);
    assert_eq!(lit_headings(&s), [2]);
    assert_eq!(picked_rows(&s), [0]);
    let colour = |want: &str| s.draw().into_iter().find_map(|d| match d { Draw::Text { text, colour, .. } if text == want => Some(colour), _ => None }).unwrap();
    // The lit column's cells are bright, the others dark: delta's name and his 50 percent
    assert_eq!((colour("delta"), colour("50")), ([1, 1, 1], [2, 2, 2]));
}

#[test]
fn a_click_on_a_heading_sorts_by_it_in_its_own_direction_and_a_second_changes_nothing() {
    let wanted: [[&str; 4]; 7] = [
        ["charlie", "Alpha", "Bravo", "delta"],
        ["charlie", "delta", "Bravo", "Alpha"],
        ["Alpha", "Bravo", "charlie", "delta"],
        ["Alpha", "delta", "charlie", "Bravo"],
        ["charlie", "Bravo", "delta", "Alpha"],
        ["Bravo", "Alpha", "charlie", "delta"],
        ["Bravo", "delta", "charlie", "Alpha"],
    ];
    for (column, want) in wanted.iter().enumerate() {
        let mut s = table_shell();
        click(&mut s, HEADS[column]);
        assert_eq!((rows_shown(&s), lit_headings(&s)), (want.map(str::to_string).to_vec(), vec![column]), "column {column}");
        click(&mut s, HEADS[column]);
        assert_eq!(rows_shown(&s), want, "column {column}, again");
    }
}

#[test]
fn equal_values_keep_their_order() {
    let mut s = table_shell();
    click(&mut s, HEADS[2]);
    // Each sort starts from the order the rows opened in: by kills delta and charlie have one each
    // and stand as they did at first, not as the names left them
    click(&mut s, HEADS[3]);
    assert_eq!(rows_shown(&s), ["Alpha", "delta", "charlie", "Bravo"]);
}

#[test]
fn a_picked_man_stays_picked_through_a_sort_and_a_click_on_him_takes_the_card_away() {
    let mut s = table_shell();
    let card = |s: &Shell| s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name.starts_with("ss_selected_")));
    click(&mut s, row(1));
    assert_eq!(picked_rows(&s), [1]);
    click(&mut s, HEADS[3]);
    assert_eq!((rows_shown(&s)[0].as_str(), picked_rows(&s)), ("Alpha", vec![0]));
    assert!(card(&s));
    click(&mut s, row(0));
    assert!(picked_rows(&s).is_empty() && !card(&s));
    click(&mut s, row(2));
    assert!(card(&s) && picked_rows(&s) == [2]);
    // Opened again, the first row is picked once more
    let d = s.debrief.clone().unwrap();
    s.open_debrief(d);
    assert_eq!(picked_rows(&s), [0]);
}

#[test]
fn the_headings_and_every_cell_of_a_column_have_its_help_line() {
    let mut s = table_shell();
    let help = |s: &Shell| texts_of(s).split(" | ").filter(|t| t.starts_with("SPSSW_")).map(str::to_string).collect::<Vec<_>>();
    assert!(help(&s).is_empty());
    let keys = ["SPSSW_PING", "SPSSW_HEALTH", "SPSSW_NAME", "SPSSW_KILLS", "SPSSW_HIT_PERCENTAGE", "SPSSW_ROUNDS_FIRED", "SPSSW_ROUNDS_TAKEN"];
    for (column, key) in keys.iter().enumerate() {
        // The heading, the second man's cell and the totals' (the row under the four men)
        for y in [50.0, row(1)[1], row(4)[1]] {
            s.pointer_moved([HEADS[column][0], y]);
            assert_eq!(help(&s), [*key], "column {column} at {y}");
        }
    }
    s.pointer_moved([600.0, 300.0]);
    assert!(help(&s).is_empty());
}

#[test]
fn a_pad_reaches_every_heading_and_every_man_and_confirms_them() {
    let mut s = table_shell();
    // From the buttons up into the table, then to its top
    for _ in 0..12 {
        s.nav(Dir::Up);
    }
    // At the top: a heading. To the leftmost, then across them all, sorting by each
    for _ in 0..7 {
        s.nav(Dir::Left);
    }
    for column in 0..7 {
        s.confirm();
        assert_eq!(lit_headings(&s), [column]);
        s.nav(Dir::Right);
    }
    // Down to each man in turn: confirm picks him
    for n in 0..4 {
        s.nav(Dir::Down);
        s.confirm();
        // A confirm on the man already picked takes the pick away; the next puts it back
        if picked_rows(&s).is_empty() {
            s.confirm();
        }
        assert_eq!(picked_rows(&s), [n], "row {n}");
    }
    // Left and right do nothing on a man; down from the last one leaves the table for the buttons
    s.nav(Dir::Left);
    s.confirm();
    assert!(picked_rows(&s).is_empty(), "still on the last man: {:?}", picked_rows(&s));
    s.nav(Dir::Down);
    let on = s.focus.map(|f| s.placed[f].kind);
    assert_eq!(on, Some(Kind::Button));
}

#[test]
fn escape_over_a_debriefing_opens_the_selection_menu_and_the_pads_first_press_is_continue() {
    for outcome in [debrief::Outcome::Success, debrief::Outcome::Failure] {
        let mut s = shell();
        s.open_debrief(debrief(outcome, false));
        s.tick(16.0);
        s.take_effects();
        s.back();
        assert_eq!(s.active(), "select", "{outcome:?}: Escape and the pad's back open SELECTION");
        s.back();
        assert_eq!(s.active(), "results", "there it is CANCEL");
        s.take_effects();
        s.open_debrief(debrief(outcome, false));
        s.tick(16.0);
        s.take_effects();
        s.confirm();
        assert_eq!(effects_of(&mut s), vec![Effect::Continue], "{outcome:?}");
    }
}

/// The objectives' lines as drawn in their place, top first
fn objective_lines(s: &Shell) -> Vec<(f32, String)> {
    s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, x, y, .. } if x == 41.0 && y >= 246.0 => Some((y, text)), _ => None }).collect()
}

#[test]
fn a_long_objective_wraps_in_its_place_and_the_bar_counts_its_rows() {
    let mut s = shell();
    let long = "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll";
    let mut d = debrief(debrief::Outcome::Aborted, false);
    d.objectives = vec![debrief::Objective::new(long, Some(true)), debrief::Objective::new("short", Some(true))];
    s.open_debrief(d);
    let lines = objective_lines(&s);
    assert!(lines.len() > 2, "{lines:?}");
    let pitch = s.assets.text_height("OCRB10") + 3.0;
    for (n, (y, line)) in lines.iter().enumerate() {
        assert_eq!(*y, 246.0 + pitch * n as f32);
        assert!(s.assets.text_width("OCRB10", None, line) <= 257.0, "{line:?}");
    }
    let shown = lines.iter().map(|l| l.1.as_str()).collect::<Vec<_>>().join(" ");
    assert!(shown.starts_with(&format!("{long} : EGSW_OBJ_SUCCESS")), "{shown}");
    // More objectives than the place holds: the bar's rows are the lines, not the objectives
    let mut d = debrief(debrief::Outcome::Aborted, false);
    d.objectives = vec![debrief::Objective::new(long, Some(true)); 9];
    s.open_debrief(d);
    let list = s.placed.iter().position(|w| w.id == 14).unwrap();
    let widget = s.placed[list].clone();
    let (_, total, visible, _) = s.list_extent(list, &widget).unwrap();
    assert_eq!(visible, (68.0 / pitch).floor() as usize);
    // Every objective is there, each on as many rows as the first of them takes
    let each = lines.len() - 1;
    assert_eq!(total, 9 * each);
}

#[test]
fn only_a_failed_objective_with_a_reason_gives_it_after_its_word() {
    let mut s = shell();
    let with = |text: &str, met: Option<bool>, failed: bool| debrief::Objective { failed, reason: Some("why".into()), ..debrief::Objective::new(text, met) };
    let mut d = debrief(debrief::Outcome::Failure, false);
    d.objectives = vec![with("a", Some(false), true), with("b", Some(false), false), with("c", Some(true), false)];
    s.open_debrief(d);
    let shown: Vec<String> = objective_lines(&s).into_iter().map(|l| l.1).collect();
    assert_eq!(shown, ["a : EGSW_OBJ_FAILURE / why", "b : EGSW_OBJ_FAILURE", "c : EGSW_OBJ_SUCCESS"]);
}

#[test]
fn a_saved_win_keeps_every_objective_with_its_state_and_reason_and_view_results_shows_it() {
    let (mut s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let c = camp_with_roster(&s, 1, &[camp_entry("a.act", 0, 0, true)]);
    let mut d = debrief(debrief::Outcome::Success, false);
    d.team.truncate(1);
    d.objectives = vec![
        debrief::Objective::new("Primary", Some(true)),
        debrief::Objective { additional: true, failed: true, reason: Some("why".into()), ..debrief::Objective::new("Extra", Some(false)) },
        debrief::Objective { additional: true, ..debrief::Objective::new("Missed", Some(false)) },
    ];
    s.results_campaign = Some(true);
    s.open_debrief(d.clone());
    s.tick(16.0);
    s.results_action(1);
    s.campaign_continue("campaign:at:Alpha:camp0000:a01.mis").unwrap();
    let own = crate::campaign_save::read_sav(&camp_roots(&s), &c, "a01.mis").unwrap();
    let kept = crate::campaign_save::Results::parse(own.results.as_ref().unwrap()).unwrap().objectives;
    let got: Vec<(&str, u32, u32, &str)> = kept.iter().map(|o| (o.text.as_str(), o.kind, o.state, o.reason.as_str())).collect();
    assert_eq!(got, [("Primary", 1, 1, ""), ("Extra", 2, 2, "why"), ("Missed", 2, 0, "")]);
    // Read back: the same words on the window
    s.goto("main_menu");
    s.goto("campaign");
    let row = s.camp.as_ref().unwrap().rows.iter().position(|(_, at)| *at == 0).unwrap();
    s.camp_pick_row(18, row);
    camp_button(&mut s, 5);
    let seen = s.debrief.as_ref().expect("VIEW RESULTS").objectives.clone();
    assert_eq!(seen, d.objectives);
}

#[test]
fn the_results_window_counts_a_carried_wound_in_the_wound_test_as_the_roster_does() {
    use debrief::{Health, Operative};
    let mut s = shell();
    // Stamina 85 puts a man down at five wounds
    let man = |name: &str, health: Health, wounds: u32| Operative { name: name.into(), health, wounds, stamina: Some(85), ..Default::default() };
    let mut d = debrief(debrief::Outcome::Success, false);
    d.team = vec![man("Carried", Health::Wounded, 4), man("Marked", Health::Dead, 4), man("Sound", Health::Wounded, 4), man("Ten", Health::Wounded, 9)];
    s.results_wounded = vec!["Carried".into(), "Marked".into(), "Ten".into()];
    s.open_debrief(d.clone());
    let health = |s: &Shell| s.debrief.as_ref().unwrap().team.iter().map(|o| o.health).collect::<Vec<_>>();
    assert_eq!(health(&s), [Health::Incapacitated, Health::Incapacitated, Health::Wounded, Health::Dead]);
    d.in_game = true;
    s.open_debrief(d);
    assert_eq!(health(&s), [Health::Wounded, Health::Dead, Health::Wounded, Health::Wounded], "STATUS DISPLAY shows how they are");
}

#[test]
fn a_wounded_man_can_come_out_fatigued_and_one_who_came_fatigued_stays_so() {
    use debrief::{Health, Operative};
    let mut s = shell();
    let man = |name: &str, health: Health, stamina: u32| Operative { name: name.into(), health, stamina: Some(stamina), ..Default::default() };
    // Half a stamina of 0 is below every roll; of 200, below none
    let mut d = debrief(debrief::Outcome::Aborted, false);
    d.team = vec![man("Wounded", Health::Wounded, 0), man("Down", Health::Dead, 0), man("Fresh", Health::Whole, 200), man("Came", Health::Whole, 200), man("CameHurt", Health::Wounded, 200)];
    s.results_tired = vec!["Came".into(), "CameHurt".into()];
    for seed in 0..50 {
        d.seed = seed;
        s.open_debrief(d.clone());
        let tired: Vec<bool> = s.debrief.as_ref().unwrap().team.iter().map(|o| o.fatigued).collect();
        assert_eq!(tired, [true, true, false, true, true], "seed {seed}");
    }
    // STATUS DISPLAY: only the flag each came with
    d.in_game = true;
    s.open_debrief(d);
    let tired: Vec<bool> = s.debrief.as_ref().unwrap().team.iter().map(|o| o.fatigued).collect();
    assert_eq!(tired, [false, false, false, true, true]);
}

#[test]
fn the_men_who_came_fatigued_are_read_from_the_missions_saved_roster() {
    let (s, root, _u) = camp_shell();
    camp_roster_files(root.path());
    let mut fresh = camp_entry("b.act", 0, 0, true);
    fresh.fatigued = false;
    camp_with_roster(&s, 1, &[camp_entry("a.act", 1, 1, true), fresh]);
    assert_eq!(s.came_tired("campaign:at:Alpha:camp0000:a01.mis"), ["Ace, Al"]);
    // A practice, a custom mission and a mission without a save have none
    for from in ["campaign:at:Alpha:camp0000", "custom_mission:0:0:0:20", "campaign:at:Alpha:camp0000:a03.mis"] {
        assert!(s.came_tired(from).is_empty(), "{from}");
    }
}

fn remap_texts(s: &Shell) -> Vec<(String, f32, f32)> {
    s.draw().into_iter().filter_map(|d| match d {
        Draw::Text { text, x, y, .. } => Some((text, x, y)),
        _ => None,
    }).collect()
}

/// The key and the action's name on each row of the REMAP KEYS window, top to bottom
fn remap_rows(s: &Shell) -> Vec<(String, String)> {
    let t = remap_texts(s);
    t.iter().filter(|(text, ..)| text.starts_with("RC_KEY_") && !text.starts_with("RC_KEY_TEXT")).map(|(name, _, y)| {
        let key = t.iter().find(|(_, x, ky)| ky == y && *x < 265.0).map_or(String::new(), |(k, ..)| k.clone());
        (key, name.clone())
    }).collect()
}

fn open_remap() -> Shell {
    let mut s = shell();
    s.open_options();
    let at = s.options_widgets.iter().position(|w| w.id == 91).unwrap();
    s.focus = Some(at);
    s.confirm();
    s
}

#[test]
fn remap_keys_opens_over_the_options_with_the_movement_keys() {
    let mut s = open_remap();
    assert_eq!(s.active(), "remap");
    let rows = remap_rows(&s);
    assert_eq!(rows.len(), 12);
    assert_eq!(rows[0], ("W".to_string(), "RC_KEY_1".to_string()));
    // Turn left has no key here; Run is on the left Shift
    assert_eq!(rows[4].0, "--------");
    assert_eq!(rows[9], ("RC_KEY_TEXT_2".to_string(), "RC_KEY_10".to_string()));
    let t = remap_texts(&s);
    assert!(t.iter().any(|(k, x, y)| k == "RC_TITLE" && (*x, *y) == (27.0, 20.0)));
    assert!(t.iter().any(|(k, x, y)| k == "RC_BUTTON_1" && (*x, *y) == (307.0, 20.0)));
    // Back leaves it for the options window
    s.back();
    assert_eq!(s.active(), "options");
}

#[test]
fn the_bumpers_step_through_the_groups_of_keys() {
    let mut s = open_remap();
    let mut counts = vec![remap_rows(&s).len()];
    for _ in 0..7 {
        s.tab(1);
        counts.push(remap_rows(&s).len());
    }
    assert_eq!(counts, [12, 9, 19, 12, 3, 4, 14, 10]);
    let rows = remap_rows(&s);
    assert_eq!(rows[9], ("9".to_string(), "RC_KEY_83".to_string()));
    s.tab(1);
    assert_eq!(remap_rows(&s)[0].1, "RC_KEY_1");
    s.tab(-1);
    assert_eq!(remap_rows(&s)[0].1, "RC_KEY_74");
}

#[test]
fn a_key_shows_by_its_own_name() {
    use crate::binds::Input;
    let s = shell();
    let name = |k| remap::key_name(k, &s.tables);
    assert_eq!(name(None), "--------");
    assert_eq!(name(Some(Input::Mouse4)), "-----");
    assert_eq!(name(Some(Input::A)), "A");
    assert_eq!(name(Some(Input::Num7)), "7");
    assert_eq!(name(Some(Input::Escape)), "RC_KEY_TEXT_1");
    assert_eq!(name(Some(Input::Mouse1)), "RC_KEY_TEXT_67");
    assert_eq!(name(Some(Input::Apostrophe)), "RC_KEY_TEXT_66");
    assert_eq!(name(Some(Input::WheelUp)), "RC_KEY_TEXT_230");
}

/// A key or pad button pressed and let go, as the game sends it to the menus
fn tap_key(s: &mut Shell, input: crate::binds::Input) {
    use crate::binds::Input;
    for down in [true, false] {
        if s.remap_key(input, down) {
            continue;
        }
        match (input, down) {
            (Input::Enter, true) => s.enter(),
            (Input::PadA, true) => s.confirm(),
            (Input::PadB | Input::Backspace | Input::Escape, true) => s.back(),
            (_, false) => s.key_up(input),
            _ => {}
        }
    }
}

/// The focus put on the window's button with this id, and confirmed
fn press_remap(s: &mut Shell, id: i64) {
    s.focus = Some(s.remap.as_ref().unwrap().widgets.iter().position(|w| w.id == id).unwrap());
    s.confirm();
}

const ACCEPT_ID: i64 = 8;
const CANCEL_ID: i64 = 9;
const DEFAULT_ID: i64 = 10;
const ROW_ID: i64 = 100;

fn cvar_lines(s: &mut Shell) -> Vec<String> {
    s.take_effects().into_iter().filter_map(|e| match e {
        Effect::Cvar(l) => Some(l),
        _ => None,
    }).collect()
}

#[test]
fn a_new_key_for_a_row_swaps_with_the_old_one() {
    use crate::binds::Input;
    let mut s = open_remap();
    press_remap(&mut s, ROW_ID);
    assert!(s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, x, y, .. } if name == "keymappings_selection" && (*x, *y) == (174.0, 64.0))), "the row waits");
    tap_key(&mut s, Input::S);
    let rows = remap_rows(&s);
    assert_eq!((rows[0].0.as_str(), rows[1].0.as_str()), ("S", "W"));
    assert!(cvar_lines(&mut s).is_empty(), "nothing is bound before ACCEPT");
    press_remap(&mut s, ACCEPT_ID);
    assert_eq!(s.active(), "options");
    let mut lines = cvar_lines(&mut s);
    lines.sort();
    assert_eq!(lines, ["bind S \"+forward\"", "bind W \"+back\""]);
    // The shell's own keys are the new ones when the window opens again
    press_remap_button(&mut s);
    assert_eq!(remap_rows(&s)[0].0, "S");
}

#[test]
fn the_turn_and_look_rows_take_a_key() {
    use crate::binds::Input;
    let mut s = open_remap();
    for (row, key) in [(4, Input::LeftArrow), (5, Input::RightArrow), (6, Input::UpArrow), (7, Input::DownArrow)] {
        press_remap(&mut s, ROW_ID + row);
        tap_key(&mut s, key);
    }
    press_remap(&mut s, ACCEPT_ID);
    let lines = cvar_lines(&mut s);
    for (key, act) in [(Input::LeftArrow, "+turnleft"), (Input::RightArrow, "+turnright"), (Input::UpArrow, "+lookup"), (Input::DownArrow, "+lookdown")] {
        let line = format!("bind {} \"{act}\"", key.name());
        assert!(lines.contains(&line), "{line} in {lines:?}");
    }
}

/// REMAP KEYS of the options window, pressed again
fn press_remap_button(s: &mut Shell) {
    s.focus = s.options_widgets.iter().position(|w| w.id == 91);
    s.confirm();
}

#[test]
fn the_planning_keys_and_the_games_keys_are_two_tables() {
    use crate::binds::Input;
    let mut s = open_remap();
    press_remap(&mut s, 6);
    // Forward on the map takes Q from turning left on the map, and no key of the game
    press_remap(&mut s, ROW_ID + 2);
    tap_key(&mut s, Input::Q);
    let rows = remap_rows(&s);
    assert_eq!((rows[0].0.as_str(), rows[2].0.as_str()), ("W", "Q"));
    press_remap(&mut s, ACCEPT_ID);
    let mut lines = cvar_lines(&mut s);
    lines.sort();
    assert_eq!(lines, ["planbind Q forward", "planbind W turnleft"]);
}

#[test]
fn escape_and_the_pads_back_end_the_waiting_and_bind_nothing() {
    use crate::binds::Input;
    let mut s = open_remap();
    let before = remap_rows(&s);
    press_remap(&mut s, ROW_ID);
    tap_key(&mut s, Input::Escape);
    tap_key(&mut s, Input::K);
    assert_eq!(remap_rows(&s), before);
    // With no row waiting Escape does nothing
    tap_key(&mut s, Input::Escape);
    assert_eq!(s.active(), "remap");
    press_remap(&mut s, ROW_ID);
    // A pad cannot give a keyboard key: its other buttons wait on, its back ends it
    tap_key(&mut s, Input::PadX);
    tap_key(&mut s, Input::PadB);
    assert_eq!((s.active(), remap_rows(&s)), ("remap", before.clone()));
    tap_key(&mut s, Input::PadB);
    assert_eq!(s.active(), "options");
}

#[test]
fn a_row_takes_the_left_button_but_the_map_takes_no_mouse_button() {
    use crate::binds::Input;
    let mut s = open_remap();
    s.pointer_moved([400.0, 70.0]);
    press_remap(&mut s, ROW_ID);
    tap_key(&mut s, Input::Mouse1);
    assert_eq!(remap_rows(&s)[0].0, "RC_KEY_TEXT_67");
    press_remap(&mut s, 6);
    let before = remap_rows(&s);
    press_remap(&mut s, ROW_ID);
    for key in [Input::Mouse1, Input::Mouse2, Input::WheelUp, Input::PadY] {
        tap_key(&mut s, key);
        assert_eq!(remap_rows(&s), before);
    }
    tap_key(&mut s, Input::I);
    assert_eq!(remap_rows(&s)[0].0, "I");
}

#[test]
fn default_gives_the_originals_keys_and_cancel_still_brings_back_the_players() {
    use crate::binds::Input;
    let mut s = open_remap();
    press_remap(&mut s, ROW_ID);
    tap_key(&mut s, Input::K);
    press_remap(&mut s, ACCEPT_ID);
    cvar_lines(&mut s);
    press_remap_button(&mut s);
    press_remap(&mut s, DEFAULT_ID);
    let rows = remap_rows(&s);
    assert_eq!((rows[0].0.as_str(), rows[9].0.as_str()), ("W", "RC_KEY_TEXT_68"));
    press_remap(&mut s, CANCEL_ID);
    assert!(cvar_lines(&mut s).is_empty());
    press_remap_button(&mut s);
    assert_eq!(remap_rows(&s)[0].0, "K");
    // DEFAULT then ACCEPT keeps them
    press_remap(&mut s, DEFAULT_ID);
    press_remap(&mut s, ACCEPT_ID);
    let lines = cvar_lines(&mut s);
    for line in ["bind W \"+forward\"", "bind K \"gocode b\"", "bind MOUSE2 \"+speed\"", "bind LEFTSHIFT \"+walk\""] {
        assert!(lines.iter().any(|l| l == line), "{line} in {lines:?}");
    }
}

#[test]
fn the_pad_reaches_every_live_button_and_row_of_the_window() {
    let mut s = open_remap();
    for group in 0..8 {
        press_remap(&mut s, group);
        let live: std::collections::BTreeSet<usize> = s.focusable().into_iter().map(|(i, _)| i).collect();
        let mut seen = std::collections::BTreeSet::new();
        let mut todo = vec![s.focus.unwrap()];
        while let Some(at) = todo.pop() {
            if seen.insert(at) {
                for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
                    s.focus = Some(at);
                    s.nav(dir);
                    todo.extend(s.focus);
                }
            }
        }
        assert_eq!(seen, live, "group {group}");
    }
}

#[test]
fn in_a_mission_remap_keys_stays_dark() {
    let mut s = shell();
    s.open_options();
    let remap = s.options_widgets.iter().find(|w| w.id == 91).unwrap().clone();
    s.game_options = true;
    assert!(s.disabled(&remap));
}

#[test]
fn a_debriefing_writes_one_results_file_when_its_window_shows() {
    let dir = tempfile::tempdir().unwrap();
    let files = || std::fs::read_dir(dir.path()).unwrap().count();
    let mut s = shell();
    s.results_log = Some(dir.path().to_path_buf());
    s.results_difficulty = 1;
    s.open_debrief(debrief(debrief::Outcome::Success, false));
    assert_eq!(files(), 0, "the picture alone writes nothing");
    s.confirm();
    assert_eq!(files(), 1);
    s.log_results();
    s.confirm();
    assert_eq!(files(), 1, "once for each debriefing");
    let text = std::fs::read_to_string(dir.path().join("BOResults0.log")).unwrap();
    // The title and the four labels are the window's own words from the string table
    assert!(text.starts_with("'TYPE' 'EGSW_TITLE'\r\n\r\n'DIFFICULTY' 'MEDIUM'\r\n\r\n'EGSW_LABEL_1' 'Steel Wind'\r\n'EGSW_LABEL_2' 'cl01'\r\n"), "{text}");
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    assert_eq!(files(), 2, "a lost mission's window shows at once");
    s.open_debrief(debrief(debrief::Outcome::Failure, true));
    s.log_results();
    assert_eq!(files(), 2, "STATUS DISPLAY writes nothing");
    // Left for the launcher before the window showed
    s.open_debrief(debrief(debrief::Outcome::Success, false));
    s.log_results();
    assert_eq!(files(), 3);
}

// ---------------------------------------------------------------- our seven pages


const LOOK_STOCK: [(&str, &str); 13] = [("hud_style", "original"), ("hud_strip", "overlay"), ("hud_strip_scale", "1"), ("hud_strip_opacity", "1"), ("hud_scale", "1"), ("hud_panels", "0"), ("hud_classic_waypoints", "0"), ("hud_waypoints", "0"), ("hud_waypoint_action", "0"), ("hud_context_icon", "0"), ("sensor_panel", "off"), ("hud_dev", "off"), ("fov", "90")];

/// A shell with the HUD's settings as the game gives them, on the modern HUD
fn hud_shell() -> Shell {
    let mut s = shell();
    let mut cvars = our_cvars();
    let float = |value, min, max, default| Cvar::Float { value, min, max, default };
    let int = |value, choices: &[&str]| Cvar::Int { value, choices: choices.iter().map(|c| c.to_string()).collect() };
    let name = |value, names: &[&str]| Cvar::Name { value, choices: names.iter().map(|c| c.to_string()).collect(), names: names.iter().map(|c| c.to_string()).collect() };
    cvars.insert("hud_style".to_string(), int(0, &["modern", "original"]));
    cvars.insert("hud_strip".to_string(), name(0, &["overlay", "split", "compact"]));
    cvars.insert("hud_strip_scale".to_string(), float(1.0, 0.5, 2.5, 1.0));
    cvars.insert("hud_strip_opacity".to_string(), float(1.0, 0.3, 1.0, 1.0));
    cvars.insert("hud_scale".to_string(), float(1.0, 0.75, 1.75, 1.0));
    cvars.insert("sensor_panel".to_string(), int(0, &["auto", "on", "off"]));
    cvars.insert("fov".to_string(), float(100.0, 60.0, 120.0, 90.0));
    cvars.insert("menu_scale".to_string(), int(0, &["original", "large"]));
    cvars.insert("hud_look".to_string(), name(0, &["auto", "modern", "original", "large"]));
    for n in ["hud_panels", "hud_waypoints", "hud_waypoint_action", "hud_context_icon"] {
        cvars.insert(n.to_string(), Cvar::Bool(true));
    }
    s.set_cvars(cvars);
    s.stock = LOOK_STOCK.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
    s.framebuffer = [3840, 2160];
    s
}

fn page_of(s: &Shell) -> String {
    s.options.as_ref().unwrap().page.clone()
}

/// Opens the options and goes by the bumpers to `page`
fn open_at(s: &mut Shell, page: &str) {
    s.open_options();
    for _ in 0..12 {
        if page_of(s) == page {
            return;
        }
        s.tab(1);
    }
    panic!("no page {page}");
}

fn lines(s: &mut Shell) -> Vec<String> {
    s.take_effects().into_iter().filter_map(|e| match e { Effect::Cvar(l) => Some(l), _ => None }).collect()
}

fn word(s: &Shell, name: &str) -> String {
    s.word_of(name).unwrap()
}

/// The settings (or "look", "back") the focus stops at, going down the page from its first row
fn stops_down(s: &mut Shell) -> Vec<String> {
    let mut seen = vec![s.focus_row().unwrap()];
    for _ in 0..30 {
        s.nav(Dir::Down);
        let at = s.focus_row().expect("the focus stays on a row");
        if seen.last() == Some(&at) {
            break;
        }
        seen.push(at);
    }
    seen
}

#[test]
fn opening_one_of_our_pages_focuses_its_first_row_and_each_row_is_one_stop() {
    let mut s = hud_shell();
    open_at(&mut s, "hud");
    assert_eq!(s.focus_row().as_deref(), Some("look"));
    assert_eq!(stops_down(&mut s), ["look", "hud_scale", "menu_scale", "hud_panels", "hud_waypoints", "hud_waypoint_action", "hud_context_icon", "hud_max_aspect", "hud_map", "sensor_panel", "hud_dev", "back"]);
    // No wrap at either end
    s.nav(Dir::Down);
    assert_eq!(s.focus_row().as_deref(), Some("back"));
    for _ in 0..20 {
        s.nav(Dir::Up);
    }
    assert_eq!(s.focus_row().as_deref(), Some("look"));
}

#[test]
fn left_and_right_change_the_rows_value() {
    let mut s = hud_shell();
    open_at(&mut s, "hud");
    s.nav(Dir::Down); // HUD SIZE
    s.take_effects();
    let was: f32 = word(&s, "hud_scale").parse().unwrap();
    s.nav(Dir::Right);
    assert!(word(&s, "hud_scale").parse::<f32>().unwrap() > was);
    s.nav(Dir::Left);
    assert!((word(&s, "hud_scale").parse::<f32>().unwrap() - was).abs() < 0.06);
    // A confirm on a slider's row steps nothing
    s.take_effects();
    s.confirm();
    assert!(lines(&mut s).is_empty());
    s.nav(Dir::Down); // IN-GAME MENU SIZE
    s.nav(Dir::Down); // HUD PANELS: a check box
    s.nav(Dir::Left);
    assert_eq!(word(&s, "hud_panels"), "0");
    s.nav(Dir::Left);
    assert_eq!(word(&s, "hud_panels"), "0", "left is off, and stays off");
    s.nav(Dir::Right);
    assert_eq!(word(&s, "hud_panels"), "1");
    assert_eq!(s.focus_row().as_deref(), Some("hud_panels"), "the focus does not leave the row");
}

#[test]
fn y_sets_the_row_back_to_stock() {
    let mut s = hud_shell();
    open_at(&mut s, "view");
    assert_eq!(s.focus_row().as_deref(), Some("fov"));
    s.take_effects();
    assert!(s.options_key(Input::PadY, true));
    assert_eq!(lines(&mut s), ["fov 90"]);
    assert_eq!(word(&s, "fov"), "90");
}

/// One press picks a look; it writes exactly its column of the table, and the rows follow it
#[test]
fn hud_look_writes_its_column_and_the_rows_follow() {
    let mut s = hud_shell();
    open_at(&mut s, "hud");
    s.take_effects();
    s.nav(Dir::Right);
    assert_eq!(lines(&mut s), ["hud_style original", "hud_strip overlay", "hud_strip_scale 0.6", "hud_strip_opacity 0.72", "hud_classic_waypoints 1", "hud_waypoint_action 1", "hud_scale 0.9", "sensor_panel auto", "menu_scale original", "hud_look original"]);
    assert_eq!(s.focus_row().as_deref(), Some("look"), "the focus stays on HUD LOOK");
    assert_eq!(stops_down(&mut s), ["look", "hud_strip", "hud_strip_scale", "hud_strip_opacity", "action_display", "hud_scale", "menu_scale", "hud_classic_waypoints", "hud_waypoint_action", "sensor_panel", "hud_dev", "back"]);
    for _ in 0..20 {
        s.nav(Dir::Up);
    }
    s.nav(Dir::Right);
    assert_eq!((word(&s, "hud_strip_scale"), word(&s, "hud_strip_opacity"), word(&s, "hud_scale")), ("1".to_string(), "1".to_string(), "1".to_string()));
    s.nav(Dir::Right);
    assert_eq!(word(&s, "hud_strip_scale"), "1", "no look past ORIGINAL LARGE");
    // The list by A: MODERN
    s.confirm();
    s.nav(Dir::Up);
    s.nav(Dir::Up);
    s.confirm();
    assert_eq!(word(&s, "hud_style"), "modern");
}

#[test]
fn each_look_keeps_the_players_tuned_values_also_past_the_options_closing() {
    let mut s = hud_shell();
    open_at(&mut s, "hud");
    s.nav(Dir::Right); // ORIGINAL
    s.nav(Dir::Down);
    s.nav(Dir::Down);
    s.nav(Dir::Right); // STRIP SIZE a step up
    let tuned = word(&s, "hud_strip_scale");
    assert_ne!(tuned, "0.6");
    for _ in 0..20 {
        s.nav(Dir::Up);
    }
    assert!(s.look_changed());
    s.nav(Dir::Left); // MODERN
    assert!(!s.look_changed());
    s.nav(Dir::Right); // ORIGINAL again
    assert_eq!(word(&s, "hud_strip_scale"), tuned);
    // Y on HUD LOOK: the look's own values
    assert!(s.options_key(Input::PadY, true));
    assert_eq!(word(&s, "hud_strip_scale"), "0.6");
    // Closing the options keeps what the other looks held
    s.nav(Dir::Down);
    s.nav(Dir::Down);
    s.nav(Dir::Right);
    let tuned = word(&s, "hud_strip_scale");
    for _ in 0..20 {
        s.nav(Dir::Up);
    }
    s.nav(Dir::Left);
    s.back();
    open_at(&mut s, "hud");
    s.nav(Dir::Right);
    assert_eq!(word(&s, "hud_strip_scale"), tuned);
}

#[test]
fn set_this_page_back_needs_two_presses_and_leaving_the_row_cancels() {
    let mut s = hud_shell();
    open_at(&mut s, "view");
    for _ in 0..20 {
        s.nav(Dir::Down);
    }
    assert_eq!(s.focus_row().as_deref(), Some("back"));
    assert_eq!(s.back_words(), "TO STOCK");
    s.take_effects();
    s.confirm();
    assert_eq!(s.back_words(), "PRESS AGAIN");
    assert!(lines(&mut s).is_empty());
    s.nav(Dir::Up);
    s.nav(Dir::Down);
    assert_eq!(s.back_words(), "TO STOCK", "leaving the row cancels");
    s.confirm();
    s.confirm();
    assert!(lines(&mut s).contains(&"fov 90".to_string()));
    assert_eq!(s.focus_row().as_deref(), Some("back"));
    // On HUD it goes to the look in use
    s.tab(-1);
    for _ in 0..20 {
        s.nav(Dir::Down);
    }
    assert_eq!(s.back_words(), "TO MODERN");
}

/// Three slots for seven pages, with arrows only where there are pages that way
#[test]
fn the_three_page_buttons_keep_the_open_page_in_view() {
    let mut s = hud_shell();
    open_at(&mut s, "hud");
    assert_eq!(s.slot_names(), ["HUD", "VIEW", "AIM AND MOVE"]);
    assert_eq!(s.arrows(), (false, true));
    for _ in 0..3 {
        s.tab(1);
    }
    assert_eq!((page_of(&s).as_str(), s.slot_names()), ("team", ["VIEW", "AIM AND MOVE", "TEAM"]));
    assert_eq!(s.arrows(), (true, true));
    for _ in 0..3 {
        s.tab(1);
    }
    assert_eq!((s.slot_names(), s.arrows()), (["TERRORISTS", "MISSION", "EFFECTS"], (true, false)));
    // The wheel over the slots scrolls them
    s.pointer_moved([50.0, 360.0]);
    s.wheel(1.0);
    assert_eq!(s.slot_names(), ["TEAM", "TERRORISTS", "MISSION"]);
    assert_eq!(page_of(&s), "effects", "scrolling opens no page");
}

/// From the pause menu OPTIONS opens on HUD the first time, then on the page last used; from the
/// main menu it opens on GAME as before
#[test]
fn options_from_the_pause_menu_open_on_hud_then_on_the_page_last_used() {
    let mut s = hud_shell();
    s.open_options();
    assert_eq!(page_of(&s), "game");
    s.back();
    s.goto(IN_GAME);
    assert!(s.open_quick_menu());
    s.quick_action(1);
    assert_eq!((page_of(&s).as_str(), s.focus_row().as_deref()), ("hud", Some("look")));
    s.tab(1);
    s.back();
    assert!(s.open_quick_menu());
    s.quick_action(1);
    assert_eq!(page_of(&s), "view");
}

/// Presses from the pause menu to a decent classic HUD: OPTIONS (1 down, 1 confirm), one Right
#[test]
fn the_classic_look_is_three_presses_from_the_pause_menu() {
    let mut s = hud_shell();
    s.goto(IN_GAME);
    assert!(s.open_quick_menu());
    let mut presses = 0;
    while s.focus_name().as_deref() != Some("QMW_OPTIONS") {
        s.nav(Dir::Down);
        presses += 1;
    }
    s.confirm();
    s.nav(Dir::Right);
    presses += 2;
    assert_eq!((word(&s, "hud_style").as_str(), word(&s, "hud_strip_scale").as_str()), ("original", "0.6"));
    assert_eq!(presses, 4);
}

#[test]
fn the_hud_page_shows_the_game_frame_and_its_notes() {
    let mut s = hud_shell();
    open_at(&mut s, "hud");
    let texts = |s: &Shell| s.draw().into_iter().filter_map(|d| match d { Draw::Text { text, .. } => Some(text), _ => None }).collect::<Vec<_>>().join(" ");
    let frame = |s: &Shell| s.draw().iter().any(|d| matches!(d, Draw::Game { .. }));
    // No mission: a line, no frame, nothing to hold
    assert!(!s.preview_wanted() && !frame(&s));
    assert!(texts(&s).contains("Start a mission to see"), "{}", texts(&s));
    assert!(!texts(&s).contains("HOLD"));
    s.in_mission = true;
    assert!(s.preview_wanted() && frame(&s));
    assert!(texts(&s).contains("HOLD V") && texts(&s).contains("PRESS DELETE"), "{}", texts(&s));
    s.pad_labels = Some(crate::testrun_keys::PadLabels::PlayStation);
    assert!(texts(&s).contains("HOLD Square") && texts(&s).contains("PRESS Triangle"), "{}", texts(&s));
    assert!(texts(&s).contains("A ready-made HUD"));
    assert!(!texts(&s).contains("CHANGED BY YOU"));
    s.nav(Dir::Right);
    s.nav(Dir::Down);
    s.nav(Dir::Right);
    for _ in 0..20 {
        s.nav(Dir::Up);
    }
    assert!(texts(&s).contains("CHANGED BY YOU"));
    // Held: the window is not drawn
    assert!(s.options_key(Input::PadX, true));
    assert!(s.draw().is_empty() && !s.preview_wanted());
    assert!(s.options_key(Input::PadX, false));
    assert!(frame(&s));
    // Another page has no frame
    s.tab(1);
    assert!(!frame(&s) && !s.preview_wanted());
}

// par+: hud_style. ORIGINAL's strip size comes from the video mode the game draws the strip in, not from the size the
// RESOLUTION list shows when none is saved (the window's own)
#[test]
fn original_sizes_the_strip_by_the_mode_the_game_draws_in() {
    let listed = Cvar::Name { value: 0, choices: vec!["3840x2160".into()], names: vec!["3840x2160".into()] };
    for (mode, want) in [([640, 480], "0.6"), ([1920, 1080], "1.4")] {
        let mut s = hud_shell();
        s.cvars.insert("video_resolution".to_string(), listed.clone());
        s.strip_mode = mode;
        open_at(&mut s, "hud");
        s.nav(Dir::Right);
        assert_eq!(word(&s, "hud_strip_scale"), want, "{mode:?}");
    }
}

#[test]
fn picking_a_look_marks_every_value_of_it_as_chosen() {
    let mut s = hud_shell();
    open_at(&mut s, "hud");
    s.take_effects();
    // The look in use picked again: its values are the ones to save, changed here or not
    s.apply_look(0);
    let chosen: Vec<&str> = s.take_effects().into_iter().flat_map(|e| match e { Effect::Chosen(n) => n, _ => Vec::new() }).collect();
    for n in ["hud_style", "hud_panels", "hud_waypoints", "hud_scale", "sensor_panel", "hud_look"] {
        assert!(chosen.contains(&n), "{n} not in {chosen:?}");
    }
}

#[test]
fn the_look_picked_is_remembered_whatever_the_strips_size_comes_to() {
    let mut s = hud_shell();
    (s.framebuffer, s.strip_mode) = ([1024, 768], [1024, 768]);
    open_at(&mut s, "hud");
    s.nav(Dir::Right); // ORIGINAL
    assert!(word(&s, "hud_strip_scale").parse::<f32>().unwrap() >= 0.8, "a size ORIGINAL LARGE would be taken for");
    assert_eq!(word(&s, "hud_look"), "original");
    s.close_options();
    open_at(&mut s, "hud");
    assert_eq!(s.look_now(), super::pages::HudLook::Original);
}

#[test]
fn the_values_of_a_look_left_outlive_the_options_window() {
    let mut s = hud_shell();
    open_at(&mut s, "hud");
    s.nav(Dir::Down); // HUD SIZE
    s.nav(Dir::Right);
    let tuned = word(&s, "hud_scale");
    assert_ne!(tuned, "1");
    s.nav(Dir::Up);
    s.nav(Dir::Right); // ORIGINAL
    s.close_options();
    open_at(&mut s, "hud");
    s.nav(Dir::Left); // MODERN
    assert_eq!(word(&s, "hud_scale"), tuned);
}

#[test]
fn letting_go_of_x_ends_the_full_preview_under_an_open_list_too() {
    let mut s = hud_shell();
    s.in_mission = true;
    open_at(&mut s, "hud");
    assert!(s.options_key(Input::PadX, true));
    s.confirm(); // HUD LOOK's list
    assert!(s.peeking());
    s.options_key(Input::PadX, false);
    assert!(!s.peeking());
}

// The classic looks bring the menus over a game back to the original's size; MODERN gives the player's back
#[test]
fn a_classic_look_sets_the_in_game_menu_size_to_the_originals() {
    let mut s = hud_shell();
    let names: Vec<String> = ["original", "large"].iter().map(|n| n.to_string()).collect();
    s.cvars.insert("menu_scale".to_string(), Cvar::Int { value: 1, choices: names });
    open_at(&mut s, "hud");
    s.nav(Dir::Right); // ORIGINAL
    assert!(lines(&mut s).contains(&"menu_scale original".to_string()));
    assert!(!s.look_changed());
    s.nav(Dir::Right); // ORIGINAL LARGE
    assert_eq!(word(&s, "menu_scale"), "original");
    s.nav(Dir::Left);
    s.nav(Dir::Left); // MODERN
    assert_eq!(word(&s, "menu_scale"), "large");
}
