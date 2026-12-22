//! Every reader that finds the game's files agrees on where they are: the shell's `DataPath`
//! (and the loading screen's, which opens the install in use), the engine's own search, the
//! reticle sets on offer and the texture properties follow the install chosen. The install is
//! process-wide, so this test has a process to itself.

use rogue_reborn::datapath::DataPath;
use rogue_reborn::{gamedata, texpath};

fn tree(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (file, text) in files {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

#[test]
fn the_shells_path_the_engines_and_the_caches_follow_the_install_chosen() {
    let one = tree(&[("data/kit/reticules.txt", "one"), ("data/font/fonts.fdf", "plain"), ("data/font/fontsFR.fdf", "french")]);
    let two = tree(&[("data/kit/reticules.txt", "two"), ("rets/Dot/data/kit/reticules.txt", "dot"), ("mods/Pack/kit/extra.txt", "mod"), ("ModsSettings.txt", "\"\\mods\\Pack\"\n")]);

    // Before any install is chosen the current folder is read
    assert_eq!(gamedata::root_or_here(), std::path::PathBuf::from("."));
    let first_properties = texpath::properties();
    assert_eq!(gamedata::reticle_choices(), ["default"]);

    gamedata::set_root(one.path().to_path_buf(), gamedata::Play::Menus);
    // The loading screen and the strip open the install in use, not the current folder
    let now = DataPath::current();
    assert_eq!(now.root, one.path());
    assert_eq!(now.roots, gamedata::search_path());
    assert_eq!(std::fs::read_to_string(now.find("kit/reticules.txt").unwrap()).unwrap(), "one");
    let second_properties = texpath::properties();
    assert!(!std::sync::Arc::ptr_eq(&second_properties, &first_properties), "read again for the new install");
    assert!(std::sync::Arc::ptr_eq(&second_properties, &texpath::properties()), "and kept while nothing changes");

    // The language and the reticle set apply to the shell's path as to the engine's
    gamedata::set_language(1);
    assert_eq!(std::fs::read_to_string(DataPath::current().find("font/fonts.fdf").unwrap()).unwrap(), "french");
    assert_eq!(std::fs::read_to_string(gamedata::resolve(std::path::Path::new("data/font/fonts.fdf")).unwrap()).unwrap(), "french");
    gamedata::set_language(0);

    gamedata::set_root(two.path().to_path_buf(), gamedata::Play::Menus);
    assert_eq!(gamedata::reticle_choices(), ["default", "Dot"], "the sets of the new install are offered");
    gamedata::set_reticle_set(Some("Dot"));
    let now = DataPath::current();
    assert_eq!(now.root, two.path());
    assert_eq!(now.roots, gamedata::search_path());
    assert_eq!(std::fs::read_to_string(now.find("kit/reticules.txt").unwrap()).unwrap(), "dot", "the shell's path has the reticle layer");
    assert_eq!(std::fs::read_to_string(gamedata::resolve(std::path::Path::new("data/kit/reticules.txt")).unwrap()).unwrap(), "dot");
    assert_eq!(std::fs::read_to_string(now.find("kit/extra.txt").unwrap()).unwrap(), "mod");

    // A mod switched off, then the list read again: the engine, the shell's path and what was
    // derived from the files all move to the new set
    std::fs::write(two.path().join("ModsSettings.txt"), "// none\n").unwrap();
    gamedata::refresh();
    let now = DataPath::current();
    assert!(now.find("kit/extra.txt").is_none(), "the mod is no longer searched");
    assert!(now.mods.is_empty());
    assert_eq!(now.roots, gamedata::search_path());
    assert!(!std::sync::Arc::ptr_eq(&texpath::properties(), &second_properties), "read again for the new mods");
}
