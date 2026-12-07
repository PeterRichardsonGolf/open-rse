use super::*;
use content::{Entry, Group};

/// A shell of the extractor's shape, without the game's data: texts are their keys
fn shell() -> Shell {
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
    t += "[[screens.options.widgets]]\nkind = \"frame\"\nid = -1\nx = 174\ny = 64\nw = 436\nh = 20\npage = \"all\"\n\n";
    t += "[[screens.options.widgets]]\nkind = \"button\"\nid = 6\nx = 181\ny = 146\nw = 13\nh = 13\ntype = 1\nbitmap = \"opt_radio_btn\"\nframes = 4\ntext_key = \"OMW_ALWAYS_RUN\"\npage = \"game\"\n\n";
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
    for (id, x, y, key, opt) in [(0, 13, 139, "YNND_YES", ""), (1, 165, 139, "YNND_NO", ""), (2, 15, 113, "YNND_DISABLE", "optional = \"never_show_box\"\n")] {
        t += &format!("[[screens.prompt.widgets]]\nkind = \"text_button\"\nid = {id}\nx = {x}\ny = {y}\nw = 66\nh = 21\ntext_key = \"{key}\"\nsound = \"I_Select.wav\"\n{opt}\n");
    }
    t += "[[screens.prompt.widgets]]\nkind = \"list\"\nid = 3\nx = 4\ny = 38\nw = 236\nh = 67\nlist_area = [213, 67]\nlist_colours = [\"RSC_DIAL1_MESSAGE_TEXT\", \"RSC_DIAL1_MESSAGE_TEXT\", \"RSC_DIAL1_MESSAGE_TEXT\"]\n\n";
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
    let dir = std::env::temp_dir();
    let mut s = Shell::new(Menus::parse(&t).unwrap(), DataPath::plain(&dir.join("rr-shell-test-no-data")));
    s.content = Content {
        training: vec![Group { name: "Fire & Movement".into(), courses: vec![Entry { mission: "m00_fm_shooting_range_1".into(), name: "Shooting Range I".into(), picture: None }, Entry { mission: "m00_fm_shooting_range_2".into(), name: "Shooting Range II".into(), picture: None }] }, Group { name: "Room Clearing".into(), courses: vec![Entry { mission: "m00_rc_double_room_1".into(), name: "Double Room I".into(), picture: None }] }],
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
    s.tab(1);
    assert_eq!(s.options.as_ref().unwrap().page, "view");
    s.tab(1);
    assert_eq!(s.options.as_ref().unwrap().page, "gameplay");
    s.tab(1);
    assert_eq!(s.options.as_ref().unwrap().page, "game");
    s.back();
    assert_eq!(s.active(), "main_menu");
}

#[test]
fn our_tabs_follow_the_originals_with_its_rows() {
    let mut s = shell();
    s.set_cvars(HashMap::from([("fov".to_string(), Cvar::Float { value: 90.0, min: 30.0, max: 150.0, default: 90.0 }), ("lean_move".to_string(), Cvar::Bool(true))]));
    let tabs: Vec<&Widget> = s.options_widgets.iter().filter(|w| w.id >= EXTRA_ID && w.page.as_deref() == Some("all")).collect();
    assert_eq!(tabs.iter().map(|t| t.y).collect::<Vec<_>>(), [352, 384], "one step of the original's tabs after REMAP KEYS, clear of MAIN MENU at 429");
    s.open_options();
    s.tab(-1);
    assert_eq!(s.options.as_ref().unwrap().page, "gameplay");
    let lean = s.options_widgets.iter().position(|w| w.text_key.as_deref() == Some("@WALK WHILE LEANING")).unwrap();
    assert_eq!((s.options_widgets[lean].x, s.options_widgets[lean].y), (181, 66 + 20 * 2));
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
    // The tabs still work, REMAP KEYS does not
    let remap = s.options_widgets.iter().find(|w| w.id == 91).unwrap().clone();
    let game = s.options_widgets.iter().find(|w| w.id == 83).unwrap().clone();
    assert!(s.disabled(&remap) && !s.disabled(&game));
    let d = s.draw();
    assert!(d.iter().any(|x| matches!(x, Draw::Bitmap { frame: 1, alpha, .. } if *alpha < 1.0)), "a dimmed, checked box");
}

#[test]
fn every_notch_of_the_wired_sliders_reads_back_as_set() {
    // The real ranges (state.rs): sensitivity 0..10 (above 0), default 0.1; gamma 0.1..3; the
    // music's volume 0..1. Every scale's notch 20 is inside its range (sensitivity's is 1.0).
    for (cvar, value, min, max, default, left) in [("sensitivity", 0.1, 0.0, 10.0, 0.1, 55), ("gamma", 0.9, 0.1, 3.0, 0.9, 71), ("music_volume", 0.5, 0.0, 1.0, 0.5, 69)] {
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
    s.take_effects().into_iter().filter(|e| !matches!(e, Effect::Sound(_) | Effect::Music { .. })).collect()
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
fn in_a_game_the_backdrop_goes_apart_and_blacks_out_the_view() {
    let mut s = shell();
    s.backdrop_apart = true;
    s.view = [-640.0, -300.0, 1920.0, 1080.0];
    s.open_quick_menu();
    assert!(!s.draw().iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "haze")));
    let b = s.draw_backdrop();
    assert_eq!(b.first(), Some(&Draw::Shade { rect: [-640.0, -300.0, 1920.0, 1080.0], alpha: UNDER_MENU_SHADE }));
    assert!(b.iter().any(|d| matches!(d, Draw::Bitmap { name, .. } if name == "haze")));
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
        objectives: vec![("Rescue all hostages".into(), Some(true)), ("Neutralize all terrorists".into(), None)],
        mission: "Steel Wind".into(),
        location: "cl01".into(),
        date: String::new(),
        elapsed: "0:01:56".into(),
        team: vec![debrief::Operative { name: "Chavez".into(), health: 100, kills: 3, hit_percent: 42, fired: 31, taken: 0 }],
        in_game,
        shown: false,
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
    s.tick(debrief::PICTURE_ALONE + 0.1);
    assert!(s.results_shown());
    let all = texts_of(&s);
    for want in ["EGSW_SUCCESS", "EGSW_TITLE", "EGSW_LABEL_1", "Steel Wind", "0:01:56", "Chavez", "42%", "SPSSW_KILLS", "Rescue all hostages: EGSW_OBJ_SUCCESS", "Neutralize all terrorists: EGSW_OBJ_UNKNOWN"] {
        assert!(all.contains(want), "{want} in {all}");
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
fn the_results_buttons_retry_continue_and_select() {
    let mut s = shell();
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    s.take_effects();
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
    // The selection menu's MAIN MENU asks, and YES leaves for the shell
    s.open_debrief(debrief(debrief::Outcome::Aborted, false));
    assert!(texts_of(&s).contains("EGSW_ABORTED"));
    s.results_action(7);
    s.choice_action(2);
    assert_eq!(s.active(), "prompt");
    s.enter();
    assert_eq!(effects_of(&mut s), vec![Effect::MainMenu]);
    // CONTINUE goes on; Escape too
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    s.results_action(1);
    assert_eq!(effects_of(&mut s), vec![Effect::Continue]);
    s.open_debrief(debrief(debrief::Outcome::Failure, false));
    s.back();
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
