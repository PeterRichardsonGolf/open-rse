use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{MissionRef, Mode, ViewerSpec};
use crate::launcher::library::{Install, child, entries, mission_dir};
use crate::rse::{campaign, env, xml};

fn files(root: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for path in entries(&dir) {
            if path.is_dir() && !path.is_symlink() {
                pending.push(path);
            } else if path.is_file()
                && path.extension().is_some_and(|ext| {
                    extensions
                        .iter()
                        .any(|e| ext.to_string_lossy().eq_ignore_ascii_case(e))
                })
            {
                found.push(path);
            }
        }
    }
    found.sort_by_key(|path| path_key(&path.to_string_lossy()));
    found
}

fn path_key(name: &str) -> String {
    name.replace('\\', "/").to_ascii_lowercase()
}

fn matches(path: &Path, suffix: &str) -> bool {
    path_key(&path.to_string_lossy()).ends_with(suffix)
}

fn asset(roots: &[Vec<PathBuf>], pack: usize, name: &str) -> Option<PathBuf> {
    let suffix = format!("/{}", path_key(name));
    let mut local = roots[pack].iter().filter(|path| matches(path, &suffix));
    if let Some(path) = local.next() {
        return local.next().is_none().then(|| path.clone());
    }
    // A reference shared by packs can use the install's single matching file.
    let mut elsewhere = roots
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != pack)
        .flat_map(|(_, files)| files.iter())
        .filter(|path| matches(path, &suffix));
    let path = elsewhere.next()?;
    elsewhere.next().is_none().then(|| path.clone())
}

fn mission(
    install: &Install,
    roots: &[Vec<PathBuf>],
    pack: usize,
    dir: &Path,
    file: &Path,
) -> MissionRef {
    let relative = file.strip_prefix(dir).unwrap_or(file).with_extension("");
    let pack_id = install.packs[pack]
        .dir
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let id = format!(
        "{pack_id}/{}",
        relative.to_string_lossy().replace('\\', "/")
    );
    let parsed = std::fs::read(file)
        .ok()
        .and_then(|bytes| xml::parse(&String::from_utf8_lossy(&bytes)).ok());
    let shell = parsed.as_ref().and_then(|root| root.child("Shell"));
    let title = shell
        .and_then(|shell| shell.child("Name"))
        .map(|tag| tag.text.as_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            file.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
    let viewer = (|| {
        let name = &shell?.child("Environment")?.text;
        let environment = std::fs::read(asset(roots, pack, name)?).ok()?;
        let map_name = env::parse(&String::from_utf8_lossy(&environment)).map_file?;
        let map = asset(roots, pack, &map_name)?;
        Some(ViewerSpec {
            install: install.root.clone(),
            map,
            mission: file.to_path_buf(),
        })
    })();
    MissionRef {
        id,
        title,
        mode: Mode::Later,
        picture: None,
        viewer,
    }
}

pub(super) fn groups(install: &Install) -> Vec<(String, Vec<MissionRef>)> {
    let roots: Vec<_> = install
        .packs
        .iter()
        .map(|pack| {
            child(&pack.dir, "Map").map_or_else(Vec::new, |dir| files(&dir, &["env", "map"]))
        })
        .collect();
    let mut result = Vec::new();
    for (index, pack) in install.packs.iter().enumerate() {
        let Some(dir) = mission_dir(&pack.dir) else {
            continue;
        };
        let missions = files(&dir, &["mis"]);
        let read = |file: &PathBuf| mission(install, &roots, index, &dir, file);
        let campaign = child(&dir, "campaign.xml")
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| campaign::parse(&String::from_utf8_lossy(&bytes)).ok());
        let mut in_campaign = HashSet::new();
        if let Some(campaign) = campaign {
            let ordered: Vec<_> = campaign
                .Mission
                .iter()
                .filter_map(|entry| {
                    let suffix = format!("/{}", path_key(entry.Filename.as_deref()?));
                    let mut matched = missions.iter().filter(|file| matches(file, &suffix));
                    let file = matched.next()?;
                    (matched.next().is_none() && in_campaign.insert(file)).then(|| read(file))
                })
                .collect();
            if !ordered.is_empty() {
                result.push((format!("{} — Campaign", pack.name), ordered));
            }
        }
        let other: Vec<_> = missions
            .iter()
            .filter(|file| !in_campaign.contains(file))
            .map(read)
            .collect();
        if !other.is_empty() {
            result.push((format!("{} — Missions", pack.name), other));
        }
    }
    result
}
