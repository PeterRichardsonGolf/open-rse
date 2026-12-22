//! Reading the original game's settings from a Wine prefix's registry files (`system.reg`,
//! `user.reg`), read-only. The original keeps them under
//! `HKLM\Software\Red Storm Entertainment\Black Ops` (`Wow6432Node` under a 64-bit prefix), as
//! strings ("TRUE", "100.000000", "1920x1080") and dwords; each option writes
//! its own value.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum RegValue {
    Str(String),
    Dword(u32),
    /// Binary and other kinds, kept as their text
    Other(String),
}

impl RegValue {
    /// A "TRUE"/"FALSE" string, or a dword's 0/1
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            RegValue::Str(s) if s.eq_ignore_ascii_case("true") => Some(true),
            RegValue::Str(s) if s.eq_ignore_ascii_case("false") => Some(false),
            RegValue::Dword(d) => Some(*d != 0),
            _ => None,
        }
    }

    /// A number written as a string ("100.000000") or a dword
    pub fn as_f32(&self) -> Option<f32> {
        match self {
            RegValue::Str(s) => s.trim().parse().ok(),
            RegValue::Dword(d) => Some(*d as f32),
            RegValue::Other(_) => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            RegValue::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// A `.reg` string's text: `\\` and `\"` undone
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(n) = it.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The values of one key of a Wine `.reg` file, by name; the key as the file writes it, with its
/// backslashes doubled (`Software\\Wow6432Node\\Red Storm Entertainment\\Black Ops`), any case
pub fn read_key(text: &str, key: &str) -> Option<HashMap<String, RegValue>> {
    let header = format!("[{}]", key.to_ascii_lowercase());
    let mut lines = text.lines();
    lines.find(|l| l.to_ascii_lowercase().starts_with(&header))?;
    let mut out = HashMap::new();
    for line in lines {
        if line.starts_with('[') {
            break;
        }
        let Some(rest) = line.strip_prefix('"') else { continue };
        // The name ends at the first quote not escaped
        let mut end = None;
        let mut escaped = false;
        for (i, c) in rest.char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => {
                    end = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else { continue };
        let name = unescape(&rest[..end]);
        let Some(value) = rest[end + 1..].strip_prefix('=') else { continue };
        let v = if let Some(s) = value.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            RegValue::Str(unescape(s))
        } else if let Some(d) = value.strip_prefix("dword:") {
            match u32::from_str_radix(d.trim(), 16) {
                Ok(n) => RegValue::Dword(n),
                Err(_) => continue,
            }
        } else {
            RegValue::Other(value.to_string())
        };
        out.insert(name, v);
    }
    Some(out)
}

/// Where a game's settings are looked for in a prefix, the first found wins: the 64-bit
/// prefix's 32-bit view of HKLM, plain HKLM, then the copies Wine's virtual store keeps. `game` is
/// the name of its key under `Red Storm Entertainment` (`GameSpec::registry_name`).
fn keys_for(game: &str) -> [(&'static str, String); 4] {
    let vendor = format!(r"Red Storm Entertainment\\{game}");
    [
        ("system.reg", format!(r"Software\\Wow6432Node\\{vendor}")),
        ("system.reg", format!(r"Software\\{vendor}")),
        ("user.reg", format!(r"Software\\Classes\\VirtualStore\\MACHINE\\SOFTWARE\\Wow6432Node\\{vendor}")),
        ("user.reg", format!(r"Software\\Classes\\VirtualStore\\MACHINE\\SOFTWARE\\{vendor}")),
    ]
}

/// The largest registry file read: Wine's are a few megabytes
pub const MAX_REG_BYTES: u64 = 64 << 20;

/// A registry file's text: UTF-8 as Wine writes it, or UTF-16 LE with its byte order mark as
/// regedit exports it
pub fn reg_text(bytes: &[u8]) -> String {
    match bytes {
        [0xff, 0xfe, rest @ ..] => {
            let units: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&units)
        }
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// The settings of the game `spec` from the Wine prefix at `prefix`; empty when the game lists no key
/// or the prefix holds none
pub fn game_settings_of(prefix: &Path, spec: &crate::gamespec::GameSpec) -> HashMap<String, RegValue> {
    let Some(name) = spec.registry_name else { return HashMap::new() };
    for (file, key) in keys_for(name) {
        let path = prefix.join(file);
        match std::fs::metadata(&path) {
            Ok(m) if m.len() > MAX_REG_BYTES => {
                eprintln!("{file} is {} bytes, more than a registry file has: not read", m.len());
                continue;
            }
            Ok(_) => {}
            Err(_) => continue,
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if let Some(values) = read_key(&reg_text(&bytes), &key) {
            if !values.is_empty() {
                return values;
            }
        }
    }
    HashMap::new()
}

/// The games whose keys are tried for the install in `root`, in order: the game its files make
/// (`gamespec::detect`), then every other game rr plays, Black Ops first, each once
fn search_order(root: &Path) -> Vec<&'static crate::gamespec::GameSpec> {
    let detected = crate::gamespec::detect(root);
    detected.into_iter().chain(crate::gamespec::GAMES.iter().rev().filter(|g| g.playable && detected.is_none_or(|d| d.id != g.id))).collect()
}

/// The settings of the game in the install `root` from the Wine prefix at `prefix`: its own key
/// first, then, when the prefix has none, the key of another game rr plays (a retail install
/// sharing a prefix with Black Ops reads that one). One warning, at the end, when none is found.
pub fn game_settings(root: &Path, prefix: &Path) -> HashMap<String, RegValue> {
    let order = search_order(root);
    if let Some(found) = order.iter().map(|spec| game_settings_of(prefix, spec)).find(|v| !v.is_empty()) {
        return found;
    }
    let titles: Vec<&str> = order.iter().map(|g| g.title).collect();
    eprintln!("the Wine prefix has no settings key for {}: the original's options show as unset", titles.join(" or "));
    HashMap::new()
}

/// The game's Wine prefix: `RR_WINE_PREFIX`, else `pfx` beside the game folder `root` (the
/// rogue-reborn folder sits beside the prefix in an install), else the prefix the game folder is
/// installed in (the folder holding its `drive_c`), if it is there. An empty `root` is the
/// current folder.
pub fn prefix_for(root: &Path) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RR_WINE_PREFIX").map(PathBuf::from) {
        return Some(p);
    }
    let root = if root.as_os_str().is_empty() { Path::new(".") } else { root };
    let root = root.canonicalize().ok()?;
    let beside = root.parent().map(|p| p.join("pfx"));
    let holding = root.ancestors().find(|a| a.file_name().is_some_and(|n| n.eq_ignore_ascii_case("drive_c"))).and_then(Path::parent).map(Path::to_path_buf);
    beside.into_iter().chain(holding).find(|p| p.join("system.reg").is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "WINE REGISTRY Version 2\n\n[Software\\\\Wow6432Node\\\\Red Storm Entertainment\\\\Black Ops] 1796626592\n#time=1dd861817cf2d32\n#class=\"Sherman Values\"\n\"ActionGammaValue\"=\"0.900000\"\n\"AlwaysRun\"=\"FALSE\"\n\"DataPath\"=\"\\\\data\"\n\"DetailLevel\"=dword:00000002\n\"DisplayDeviceGuid\"=hex:54,74\n\"GoreOn\"=\"TRUE\"\n\n[Software\\\\Wow6432Node\\\\Other] 1\n\"GoreOn\"=\"FALSE\"\n";

    #[test]
    fn a_keys_values_as_wine_writes_them() {
        let v = read_key(TEXT, r"Software\\Wow6432Node\\Red Storm Entertainment\\Black Ops").unwrap();
        assert_eq!(v.get("GoreOn").and_then(RegValue::as_bool), Some(true));
        assert_eq!(v.get("AlwaysRun").and_then(RegValue::as_bool), Some(false));
        assert_eq!(v.get("ActionGammaValue").and_then(RegValue::as_f32), Some(0.9));
        assert_eq!(v.get("DetailLevel"), Some(&RegValue::Dword(2)));
        assert_eq!(v.get("DataPath").and_then(RegValue::as_str), Some("\\data"));
        assert!(matches!(v.get("DisplayDeviceGuid"), Some(RegValue::Other(_))));
        assert_eq!(v.len(), 6, "the next key's values are not this one's");
        assert!(read_key(TEXT, r"Software\\Nothing").is_none());
    }

    #[test]
    fn the_prefix_files_are_searched_in_order() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("user.reg"), "[Software\\\\Classes\\\\VirtualStore\\\\MACHINE\\\\SOFTWARE\\\\Red Storm Entertainment\\\\Black Ops] 1\n\"GoreOn\"=\"FALSE\"\n").unwrap();
        assert_eq!(game_settings(dir.path(), dir.path()).get("GoreOn").and_then(RegValue::as_bool), Some(false));
        std::fs::write(dir.path().join("system.reg"), TEXT).unwrap();
        assert_eq!(game_settings(dir.path(), dir.path()).get("GoreOn").and_then(RegValue::as_bool), Some(true));
    }

    #[test]
    fn the_prefix_is_found_beside_the_game_or_around_it() {
        if std::env::var_os("RR_WINE_PREFIX").is_some() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().join("pfx");
        let game = prefix.join("drive_c/Games/Rainbow Six Black Ops");
        let beside = dir.path().join("rogue-reborn");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&beside).unwrap();
        assert_eq!(prefix_for(&game), None, "no registry yet");
        std::fs::write(prefix.join("system.reg"), TEXT).unwrap();
        let canon = prefix.canonicalize().unwrap();
        assert_eq!(prefix_for(&game), Some(canon.clone()), "the prefix the game is installed in");
        assert_eq!(prefix_for(&beside), Some(canon), "the prefix beside our folder");
    }

    #[test]
    fn a_game_reads_its_own_key_and_a_game_with_no_traced_key_reads_none() {
        use crate::gamespec::{spec_of, GameId};
        let dir = tempfile::tempdir().unwrap();
        let both = "WINE REGISTRY Version 2\n\n[Software\\\\Wow6432Node\\\\Red Storm Entertainment\\\\Rogue Spear] 1\n\"CurrentCampaign\"=\"RS\"\n\n[Software\\\\Wow6432Node\\\\Red Storm Entertainment\\\\Black Ops] 1\n\"CurrentCampaign\"=\"BO\"\n";
        std::fs::write(dir.path().join("system.reg"), both).unwrap();
        let campaign = |id| game_settings_of(dir.path(), spec_of(id)).get("CurrentCampaign").and_then(RegValue::as_str).map(str::to_string);
        assert_eq!(campaign(GameId::BlackOps).as_deref(), Some("BO"));
        assert_eq!(campaign(GameId::RogueSpear), None, "its key is not known: nothing is read");
        assert_eq!(campaign(GameId::GhostRecon), None);
    }

    #[test]
    fn the_game_is_detected_from_the_root_given_and_the_others_follow_once() {
        use crate::gamespec::GameId;
        let tree = |files: &[&str]| {
            let dir = tempfile::tempdir().unwrap();
            for f in files {
                let p = dir.path().join(f);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, "").unwrap();
            }
            dir
        };
        let ids = |root: &Path| search_order(root).iter().map(|g| g.id).collect::<Vec<_>>();
        let retail = tree(&["data/map/a.rsb", "data/texture/a.rsb"]);
        let bo = tree(&["data/map/a.rsb", "data/texture/a.rsb", "mods/Black Ops/ModsContents.txt"]);
        assert_eq!(ids(bo.path()), [GameId::BlackOps, GameId::RogueSpear], "the detected game once, then the other playable game");
        assert_eq!(ids(retail.path()), [GameId::RogueSpear, GameId::BlackOps], "a retail install tries a Black Ops key in the same prefix after its own");
        assert_eq!(ids(tree(&["x"]).path()), [GameId::BlackOps, GameId::RogueSpear], "no game detected: every playable game");
    }

    #[test]
    fn a_utf16_export_reads_as_wines_own() {
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(TEXT.encode_utf16().flat_map(u16::to_le_bytes));
        let v = read_key(&reg_text(&bytes), r"Software\\Wow6432Node\\Red Storm Entertainment\\Black Ops").unwrap();
        assert_eq!(v.get("GoreOn").and_then(RegValue::as_bool), Some(true));
        assert_eq!(reg_text(&[0xef, 0xbb, 0xbf, b'a']), "a");
    }
}
