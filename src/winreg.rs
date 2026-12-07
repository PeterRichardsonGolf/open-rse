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

/// Where the game's settings are looked for in a prefix, the first found wins: the 64-bit
/// prefix's 32-bit view of HKLM, plain HKLM, then the copies Wine's virtual store keeps
const KEYS: [(&str, &str); 4] = [
    ("system.reg", r"Software\\Wow6432Node\\Red Storm Entertainment\\Black Ops"),
    ("system.reg", r"Software\\Red Storm Entertainment\\Black Ops"),
    ("user.reg", r"Software\\Classes\\VirtualStore\\MACHINE\\SOFTWARE\\Wow6432Node\\Red Storm Entertainment\\Black Ops"),
    ("user.reg", r"Software\\Classes\\VirtualStore\\MACHINE\\SOFTWARE\\Red Storm Entertainment\\Black Ops"),
];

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

/// The original's settings from the Wine prefix at `prefix`, or none (with a warning)
pub fn game_settings(prefix: &Path) -> HashMap<String, RegValue> {
    for (file, key) in KEYS {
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
        if let Some(values) = read_key(&reg_text(&bytes), key) {
            if !values.is_empty() {
                return values;
            }
        }
    }
    eprintln!("the Wine prefix has no Black Ops settings key: the original's options show as unset");
    HashMap::new()
}

/// The game's Wine prefix: `RR_WINE_PREFIX`, else `pfx` beside the game folder `root` (the
/// rogue-reborn folder sits beside the prefix in an install), if it is there
pub fn prefix_for(root: &Path) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RR_WINE_PREFIX").map(PathBuf::from) {
        return Some(p);
    }
    let root = root.canonicalize().ok()?;
    let p = root.parent()?.join("pfx");
    p.join("system.reg").is_file().then_some(p)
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
        assert_eq!(game_settings(dir.path()).get("GoreOn").and_then(RegValue::as_bool), Some(false));
        std::fs::write(dir.path().join("system.reg"), TEXT).unwrap();
        assert_eq!(game_settings(dir.path()).get("GoreOn").and_then(RegValue::as_bool), Some(true));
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
