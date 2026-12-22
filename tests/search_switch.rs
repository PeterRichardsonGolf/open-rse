//! The engine's one search path follows the screen: the menus' set, a campaign's own, and back at
//! the main menu. It is process-wide, so this test has a process to itself.

use std::path::PathBuf;

use rogue_reborn::gamedata::{self, Play};

fn tree(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (file, text) in files {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn first_line(path: &str) -> Option<String> {
    gamedata::read_to_string(path).ok().map(|t| t.trim().to_string())
}

fn keep(root: &std::path::Path, active: &[&str]) {
    let names: Vec<String> = active.iter().map(|n| n.to_string()).collect();
    rogue_reborn::datapath::save_our_mods(&gamedata::mods_config_dir().unwrap(), root, &names).unwrap();
}

fn folders() -> Vec<String> {
    gamedata::search_path().iter().map(|p| p.file_name().unwrap().to_string_lossy().to_lowercase()).collect()
}

#[test]
fn every_reader_follows_the_screens_set_and_a_mod_change() {
    // Our own mods list is kept under the user data folder: this process gets one of its own
    let ours = tempfile::tempdir().unwrap();
    // SAFETY: the only test of this process, nothing else reads the environment meanwhile
    unsafe { std::env::set_var("XDG_DATA_HOME", ours.path()) };
    let dir = tree(&[
        ("data/kit/primary.itm", "data"), ("data/text/only_data.txt", "data"),
        ("mods/Rainbow Six/kit/primary.itm", "rainbow six"), ("mods/Rainbow Six/mission/mission.lst", "rs list"),
        ("mods/Take Down/kit/primary.itm", "take down"), ("mods/Take Down/mission/mission.lst", "td list"),
        ("mods/Black Ops/kit/secondary.itm", "black ops"),
        ("mods/Mod A/kit/special.itm", "mod a"),
        ("mods/Mod A/kit/ex_vest.eq", "RSS_NONE\n\"\"\nBodyArmor\n180\n\"standard armor\"\n\"standard armor\"\n\"light armor\"\n\"heavy armor\"\n"),
        ("mods/Mod A/sound/english/tm_hello.wav", ""), ("data/sound/english/tm_data.wav", ""),
        ("mods/Mod A/sound/music/track01.ogg", ""), ("mods/Mod B/kit/special.itm", "mod b"),
        ("ModsSettings.txt", "\"\\mods\\Mod A\"\n"),
    ]);
    let root: PathBuf = dir.path().to_path_buf();
    gamedata::set_root(root.clone(), Play::Menus);
    assert_eq!(folders(), ["mod a", "black ops", "take down", "rainbow six", "data"]);
    assert_eq!(first_line("data/kit/primary.itm").as_deref(), Some("take down"), "the menus' set: Take Down over Rainbow Six");
    assert_eq!(first_line("data/mission/mission.lst").as_deref(), Some("td list"));
    let before = gamedata::changes();

    // A campaign screen: its own set, for the whole engine
    gamedata::set_play(Play::Campaign("Rainbow Six"));
    assert_eq!(folders(), ["mod a", "rainbow six", "data"]);
    assert_eq!(first_line("data/kit/primary.itm").as_deref(), Some("rainbow six"));
    assert_eq!(first_line("data/mission/mission.lst").as_deref(), Some("rs list"), "the list is read again for the chosen campaign");
    assert_eq!(first_line("data/kit/secondary.itm"), None, "Black Ops is off in that campaign");
    assert!(gamedata::changes() > before, "what keeps what it read is told");
    assert_eq!(gamedata::campaign_in_use().as_deref(), Some("Rainbow Six"));

    gamedata::set_play(Play::Campaign("Take Down"));
    assert_eq!(folders(), ["mod a", "take down", "rainbow six", "data"]);

    // The main menu turns every campaign mod on again
    gamedata::set_play(Play::Menus);
    assert_eq!(folders(), ["mod a", "black ops", "take down", "rainbow six", "data"]);
    assert_eq!(first_line("data/kit/secondary.itm").as_deref(), Some("black ops"));
    assert_eq!(gamedata::campaign_in_use(), None);

    // The readers that named data/ folders and read them straight now go through the one search
    let have = rogue_reborn::voice::files_in(std::path::Path::new("data/sound/english"));
    assert!(have.contains("tm_hello.wav") && have.contains("tm_data.wav"), "{have:?}");
    let tracks = rogue_reborn::music::scan(std::path::Path::new("data/sound/music"));
    assert_eq!(tracks.iter().map(|t| t.number).collect::<Vec<_>>(), [1], "a mod's music");
    let armor = rogue_reborn::equipment::read_armor(std::path::Path::new("data/kit"), &[("EX_Vest.eq".to_string(), 1)]);
    assert!(armor.is_some(), "a mod's kit file is found by a reader that is given the data/kit folder");
    assert_eq!(gamedata::files("data/sound/english").len(), 2);

    // The mods page switching a mod on: our list is kept, the set read again, at once
    keep(&root, &["Mod A", "Mod B"]);
    gamedata::refresh();
    assert_eq!(folders(), ["mod b", "mod a", "black ops", "take down", "rainbow six", "data"]);
    assert_eq!(first_line("data/kit/special.itm").as_deref(), Some("mod b"));
    keep(&root, &["Mod B", "Mod A"]);
    gamedata::refresh();
    assert_eq!(first_line("data/kit/special.itm").as_deref(), Some("mod a"), "the order kept in the file decides who is searched first");
}
