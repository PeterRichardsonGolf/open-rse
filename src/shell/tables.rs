//! The game's string table (`text/interface/<language>/r6_string_table.txt`, `KEY  "text"`) and
//! colour table (`text/r6_color_table.txt`, `RSC_KEY  R G B`), as the shell looks its keys up.

use std::collections::HashMap;

use crate::datapath::DataPath;

pub type Rgb = [u8; 3];

/// `KEY "text"` lines; the first of a key wins
pub fn parse_strings(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.trim_start();
        let Some((key, rest)) = line.split_once(|c: char| c.is_whitespace()) else { continue };
        if key.starts_with("//") {
            continue;
        }
        let rest = rest.trim_start();
        let Some(body) = rest.strip_prefix('"') else { continue };
        let text = body.split('"').next().unwrap_or("");
        out.entry(key.to_string()).or_insert_with(|| text.to_string());
    }
    out
}

/// `RSC_KEY R G B` lines
pub fn parse_colours(text: &str) -> HashMap<String, Rgb> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let mut w = line.split_whitespace();
        let Some(key) = w.next().filter(|k| k.starts_with("RSC_")) else { continue };
        let n: Vec<u8> = w.take(3).filter_map(|v| v.parse().ok()).collect();
        if let [r, g, b] = n[..] {
            out.insert(key.to_string(), [r, g, b]);
        }
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Tables {
    pub strings: HashMap<String, String>,
    pub colours: HashMap<String, Rgb>,
}

impl Tables {
    /// The tables the data path gives (a mod's own over data/'s), in English
    pub fn load(dp: &DataPath) -> Tables {
        let read = |rel: &str| dp.find(rel).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        Tables { strings: parse_strings(&read("text/interface/english/r6_string_table.txt")), colours: parse_colours(&read("text/r6_color_table.txt")) }
    }

    /// The text of a key, or the key itself when the table has none
    pub fn text(&self, key: &str) -> String {
        self.strings.get(key).cloned().unwrap_or_else(|| key.to_string())
    }

    pub fn colour(&self, key: Option<&str>) -> Rgb {
        key.and_then(|k| self.colours.get(k)).copied().unwrap_or([255, 255, 255])
    }

    /// The colour key of the bitmaps' clear pixels
    pub fn transparent(&self) -> Rgb {
        self.colours.get("RSC_TRANSPARENT").copied().unwrap_or([248, 0, 128])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_text_and_colours() {
        let s = parse_strings("// head\nMMW_QUIT\t\t\"QUIT\"\nTUT_GRP_FIRE_AND_MOVEMENT\t\"Fire & Movement\"\t\nMMW_QUIT \"again\"\nEMPTY \"\"\n");
        assert_eq!(s.get("MMW_QUIT").map(String::as_str), Some("QUIT"));
        assert_eq!(s.get("TUT_GRP_FIRE_AND_MOVEMENT").map(String::as_str), Some("Fire & Movement"));
        assert_eq!(s.get("EMPTY").map(String::as_str), Some(""));
        let c = parse_colours("// x\nRSC_TRANSPARENT\t\t\t\t\t\t\t248 0 128\nRSC_BAD 1 2\n");
        assert_eq!(c.get("RSC_TRANSPARENT"), Some(&[248, 0, 128]));
        assert!(!c.contains_key("RSC_BAD"));
    }
}
