//! The launcher's library: the games a player brings, from any folder (a retail install, a
//! separate Take Down install, the Black Ops compilation, a disc's data track, a folder holding
//! several of them). Each install is found by its files alone and keeps its own packs: its base
//! data, the campaigns its mods folder holds (a mod with its own mission list) and its other mods.
//! Nothing is written into the player's folders.

use std::path::{Path, PathBuf};

/// What a pack of an install is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The install's own data folder
    Base,
    /// A mod with its own mission list
    Campaign,
    /// Any other mod (weapons, sounds, menus, voices ...)
    Mod,
}

/// One pack of an install
#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    /// The name its ModsContents.txt gives, else its folder's (the install's title for the base)
    pub name: String,
    pub kind: Kind,
    pub dir: PathBuf,
    /// Its ModsContents.txt VERSION, when it has one
    pub version: Option<String>,
}

/// How an install is laid out
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The Black Ops compilation: its mods list file and campaign mods
    BlackOps,
    /// A retail game, or anything else with a data folder
    Retail,
    Later,
}

/// One install found
#[derive(Clone, Debug, PartialEq)]
pub struct Install {
    pub root: PathBuf,
    /// What the player sees: by the game program it holds, else the folder's name
    pub title: String,
    pub layout: Layout,
    pub packs: Vec<Pack>,
}

/// The installs in `dir`: `dir` itself when it is one, else each of its folders that is one, by name
pub fn scan(dir: &Path) -> Vec<Install> {
    if let Some(one) = install_at(dir) {
        return vec![one];
    }
    let mut found: Vec<Install> = entries(dir).into_iter().filter(|p| p.is_dir()).filter_map(|p| install_at(&p)).collect();
    found.sort_by_key(|i| i.title.to_lowercase());
    found
}

// The folder's entries
pub(super) fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    out.sort();
    out
}

// The entry of `dir` named `name` in any case
pub(super) fn child(dir: &Path, name: &str) -> Option<PathBuf> {
    entries(dir).into_iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)))
}

fn child_path(dir: &Path, parts: &[&str]) -> Option<PathBuf> {
    parts.iter().try_fold(dir.to_path_buf(), |at, part| child(&at, part))
}

// An install: a folder with a data folder that has a mission folder
fn install_at(dir: &Path) -> Option<Install> {
    let data = child(dir, "data").filter(|d| d.is_dir())?;
    let program = crate::gamespec::program_entry(dir);
    let game = crate::gamespec::detect(dir);
    let later = game.is_some_and(|g| g.family == crate::gamespec::EngineFamily::Later);
    if !later {
        child(&data, "mission").filter(|m| m.is_dir())?;
    }
    // By the game program, else by the files (the game table), else by the folder's name
    let title = program.map(|(_, t)| t.to_string()).or_else(|| game.map(|g| g.title.to_string()))
        .unwrap_or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let black_ops = game.is_some_and(|g| g.id == crate::gamespec::GameId::BlackOps)
        || program.is_some_and(|(exe, _)| exe == "R6BO.exe") || child(dir, "ModsSettings.txt").is_some();
    let mut packs = vec![Pack { name: title.clone(), kind: Kind::Base, dir: data, version: None }];
    let mut mods: Vec<Pack> = child(dir, "mods").map(|m| entries(&m)).unwrap_or_default().into_iter().filter(|p| p.is_dir()).map(|p| {
        let manifest = if later { "ModsCont.txt" } else { "ModsContents.txt" };
        let contents = child(&p, manifest).and_then(|f| std::fs::read(f).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
        let field = |key: &str| contents.as_deref().and_then(|t| contents_field(t, key));
        let campaign = if later {
            mission_dir(&p).and_then(|d| child(&d, "campaign.xml"))
        } else {
            child_path(&p, &["mission", "mission.lst"])
        };
        let kind = if campaign.is_some_and(|f| f.is_file()) { Kind::Campaign } else { Kind::Mod };
        let name = field("NAME").unwrap_or_else(|| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        Pack { name, kind, version: field("VERSION"), dir: p }
    }).collect();
    mods.sort_by_key(|p| {
        let after_original = later && !p.dir.file_name().is_some_and(|name| name.eq_ignore_ascii_case("Origmiss"));
        (p.kind == Kind::Mod, after_original, p.name.to_lowercase())
    });
    packs.extend(mods);
    let layout = if later { Layout::Later } else if black_ops { Layout::BlackOps } else { Layout::Retail };
    Some(Install { root: dir.to_path_buf(), title, layout, packs })
}

pub(super) fn mission_dir(pack: &Path) -> Option<PathBuf> {
    ["Mission", "Missions"].iter().find_map(|name| child(pack, name).filter(|p| p.is_dir()))
}

/// The installs as text: one line an install (title, layout, folder), then one line a pack
pub fn report(installs: &[Install]) -> String {
    let mut out = String::new();
    for i in installs {
        out.push_str(&format!("{} ({:?}) {}\n", i.title, i.layout, i.root.display()));
        for p in &i.packs {
            let version = p.version.as_deref().map(|v| format!(" {v}")).unwrap_or_default();
            out.push_str(&format!("  {:?}: {}{}\n", p.kind, p.name, version));
        }
        if i.layout == Layout::Later {
            let catalog = super::catalog::Catalog::load_later(i);
            for (group, missions) in catalog.groups(super::catalog::Mode::Later) {
                out.push_str(&format!("  {group}\n"));
                for mission in missions {
                    out.push_str(&format!("    {}  {}\n", mission.id, mission.title));
                }
            }
        }
    }
    if installs.is_empty() {
        out.push_str("no game found\n");
    }
    out
}

/// A field of a ModsContents.txt: the quoted text after its key at the start of a line
pub fn contents_field(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(key).filter(|r| r.starts_with([' ', '\t']))?;
        let rest = rest.trim();
        let inner = rest.strip_prefix('"')?;
        Some(inner.split('"').next().unwrap_or("").to_string()).filter(|v| !v.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for f in files {
            let p = dir.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let text = if f.ends_with("ModsContents.txt") {
                let name = Path::new(f).parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
                format!("// Mods Contents\nNAME\t\t\"{name}\"\nAUTHOR\t\t\"x\"\nVERSION\t\t\"1.00\"\n")
            } else {
                String::new()
            };
            std::fs::write(p, text).unwrap();
        }
        dir
    }

    fn packs(i: &Install) -> Vec<(String, Kind)> {
        i.packs.iter().map(|p| (p.name.clone(), p.kind)).collect()
    }

    #[test]
    fn the_retail_collection_is_two_installs_each_with_its_packs() {
        let dir = tree(&[
            "Rogue Spear/RogueSpear.exe", "Rogue Spear/UrbanOperations.exe", "Rogue Spear/data/mission/mission.lst",
            "Rogue Spear/mods/Urban Operations/ModsContents.txt", "Rogue Spear/mods/Urban Operations/mission/mission.lst",
            "Rogue Spear/mods/Covert Operations/ModsContents.txt", "Rogue Spear/mods/Covert Operations/mission/mission.lst",
            "Rogue Spear/mods/Black Thorn/ModsContents.txt", "Rogue Spear/mods/Black Thorn/mission/mission.lst",
            "Rogue Spear/mods/Classic Missions/ModsContents.txt", "Rogue Spear/mods/Classic Missions/mission/mission.lst.orig",
            "Rogue Spear/mods/UI #2 Urban Ops/ModsContents.txt",
            "Take Down/TakeDown.exe", "Take Down/data/mission/MISSION.LST",
            "notes.txt",
        ]);
        let found = scan(dir.path());
        let titles: Vec<&str> = found.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Rogue Spear", "Take Down"]);
        assert!(found.iter().all(|i| i.layout == Layout::Retail));
        assert_eq!(packs(&found[0]), [
            ("Rogue Spear".to_string(), Kind::Base),
            ("Black Thorn".to_string(), Kind::Campaign),
            ("Covert Operations".to_string(), Kind::Campaign),
            ("Urban Operations".to_string(), Kind::Campaign),
            ("Classic Missions".to_string(), Kind::Mod),
            ("UI #2 Urban Ops".to_string(), Kind::Mod),
        ]);
        assert_eq!(found[0].packs[1].version.as_deref(), Some("1.00"));
        assert_eq!(packs(&found[1]), [("Take Down".to_string(), Kind::Base)]);
    }

    #[test]
    fn an_expansion_install_is_listed_under_its_own_title_and_the_base_campaign_first() {
        let dir = tree(&[
            "Urban/UrbanOperations.exe", "Urban/data/mission/mission.lst",
            "Thorn/BlackThorn.exe", "Thorn/data/mission/mission.lst", "Thorn/mods/Zeta/ModsContents.txt", "Thorn/mods/Zeta/mission/mission.lst",
            "Thorn/mods/Alpha/ModsContents.txt", "Thorn/mods/Alpha/kit/x.wpn",
        ]);
        let found = scan(dir.path());
        assert_eq!(found.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Black Thorn", "Urban Operations"]);
        assert_eq!(packs(&found[1]), [("Urban Operations".to_string(), Kind::Base)]);
        assert_eq!(packs(&found[0]), [("Black Thorn".to_string(), Kind::Base), ("Zeta".to_string(), Kind::Campaign), ("Alpha".to_string(), Kind::Mod)],
            "the install's own campaign first, then mod campaigns, then other mods");
    }

    #[test]
    fn the_black_ops_compilation_is_one_install() {
        let dir = tree(&[
            "R6BO.exe", "ModsSettings.txt", "data/mission/mission.lst",
            "mods/Rainbow Six/ModsContents.txt", "mods/Rainbow Six/mission/mission.lst",
            "mods/Take Down/ModsContents.txt", "mods/Take Down/Mission/MISSION.LST",
            "mods/Grenade Launcher/ModsContents.txt", "mods/Grenade Launcher/kit/x.wpn",
        ]);
        let found = scan(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].title.as_str(), found[0].layout), ("Black Ops", Layout::BlackOps));
        assert_eq!(packs(&found[0]), [
            ("Black Ops".to_string(), Kind::Base),
            ("Rainbow Six".to_string(), Kind::Campaign),
            ("Take Down".to_string(), Kind::Campaign),
            ("Grenade Launcher".to_string(), Kind::Mod),
        ]);
    }

    #[test]
    fn a_tree_without_a_program_is_named_by_its_files() {
        let dir = tree(&["Mystery/data/map/a.rsb", "Mystery/data/texture/a.rsb", "Mystery/data/mission/mission.lst",
            "Mystery/mods/Black Ops/ModsContents.txt", "Other/data/map/a.rsb", "Other/data/texture/a.rsb", "Other/data/mission/mission.lst"]);
        let found = scan(dir.path());
        let named: Vec<(&str, Layout)> = found.iter().map(|i| (i.title.as_str(), i.layout)).collect();
        assert_eq!(named, [("Black Ops", Layout::BlackOps), ("Rogue Spear", Layout::Retail)]);
    }

    #[test]
    fn a_disc_data_track_or_an_unknown_folder_still_counts() {
        let disc = tree(&["RogueSpear.exe", "DATA/Mission/Mission.lst", "DATA/kit/a.wpn"]);
        let found = scan(disc.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Rogue Spear");
        assert_eq!(packs(&found[0]), [("Rogue Spear".to_string(), Kind::Base)]);
        let other = tree(&["My Game/data/mission/a.mis", "Not A Game/data/kit/a.wpn"]);
        let found = scan(other.path());
        assert_eq!(found.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["My Game"], "no program: the folder's name; no mission folder: no game");
        let empty = tree(&["readme.txt"]);
        assert!(scan(empty.path()).is_empty());
        assert_eq!(report(&[]), "no game found\n");
        assert!(report(&scan(disc.path())).ends_with("  Base: Rogue Spear\n"));
    }
}
