//! The texture properties in data/texture/Rommel.CXP: which textures have a color keyed out,
//! are blended, let bullets or grenades through, scroll or animate. A text file of entries
//!
//!   Material cha_rail_01.bmp   colorkey 184 160 104   gunpass   grenadepass   End
//!
//! with `//` comments. Repeated entries for a texture add flags and replace values they specify.

use std::collections::HashMap;
use std::path::Path;

/// Where the game keeps the file, from the directory holding data/
pub const PATH: &str = "data/texture/Rommel.CXP";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties {
    /// The color drawn as clear, in 8-bit RGB (`colorkey`)
    pub color_key: Option<[u8; 3]>,
    /// Blended by its alpha (`alphablend`)
    pub alpha_blend: bool,
    /// Bullets go through it (`gunpass`)
    pub gun_pass: bool,
    /// Grenades go through it (`grenadepass`)
    pub grenade_pass: bool,
    /// `softwarealpha`, on glass
    pub software_alpha: bool,
    /// `nosubsample`
    pub no_subsample: bool,
    /// `mipmap`: a number, then the names of the smaller levels
    pub mipmap: Option<(i32, Vec<String>)>,
    /// `scrolling`: a number and two rates, presumably a mode and how fast u and v move
    pub scrolling: Option<(i32, f32, f32)>,
    /// `animated`
    pub animated: Option<Animated>,
}

/// A texture that cycles through others
#[derive(Clone, Debug, PartialEq)]
pub struct Animated {
    /// 0 cycles, 1 oscillates
    pub kind: i32,
    /// Seconds each texture shows
    pub interval: f32,
    /// The textures that follow this one
    pub frames: Vec<String>,
}

impl Properties {
    /// How fast the material's texture moves, in texture repeats per second along u and v, if it
    /// scrolls. Only mode 0 scrolls: any other mode does nothing.
    pub fn scroll_rates(&self) -> Option<[f32; 2]> {
        self.scrolling.filter(|&(mode, ..)| mode == 0).map(|(_, u, v)| [u, v])
    }
}

/// A whole number read as C's atoi does, from its leading digits: "-0.02" is 0, "1.5" is 1
fn atoi(text: &str) -> i32 {
    let text = text.trim_start();
    let sign = usize::from(text.starts_with(['-', '+']));
    let digits = text[sign..].bytes().take_while(u8::is_ascii_digit).count();
    text[..sign + digits].parse().unwrap_or(0)
}

impl Animated {
    /// Which texture shows at `time` seconds: 0 is the entry's own, k the k-th of `frames`.
    /// The textures show one interval each, in order. A cycle goes back to the first after the last;
    /// an oscillation turns round at the last and at the first, each shown once per pass (ours:
    /// the data names no order, this is the plainest reading). One clock for every surface (ours).
    pub fn frame_at(&self, time: f32) -> usize {
        let n = self.frames.len() + 1;
        if n == 1 || !(self.interval > 0.0) || !time.is_finite() {
            return 0;
        }
        let step = (time.max(0.0) / self.interval) as usize;
        if self.kind == 1 {
            let period = 2 * (n - 1);
            let at = step % period;
            if at < n { at } else { period - at }
        } else {
            step % n
        }
    }
}

/// The see-through pictures whose entry in the game's own list forgets `gunpass`, though every railing, fence and grating
/// beside them has it: rounds and eyes stopped in the air between the bars (the gallery's railing of CL09 and mint, barbed
/// wire)
pub const GUNPASS_FORGOTTEN: [&str; 2] = ["09_atrium_rail.tga", "barbs.bmp"];

/// Every entry, looked up by texture file name in any case
#[derive(Clone, Debug, Default)]
pub struct TextureProperties {
    entries: HashMap<String, Properties>,
}

impl TextureProperties {
    /// The active folders' properties, read from the base up. They determine which surfaces
    /// bullets, grenades and sight can pass through and how surfaces are drawn.
    pub fn load() -> anyhow::Result<Self> {
        use anyhow::Context;
        Self::from_layers(crate::gamedata::read_every(PATH)).with_context(|| format!("could not read the texture properties {PATH}"))
    }

    fn from_layers(files: Vec<Vec<u8>>) -> Option<Self> {
        if files.is_empty() {
            return None;
        }
        let mut properties = Self::default();
        for file in files.iter().rev() {
            properties.merge(&String::from_utf8_lossy(file));
        }
        Some(properties)
    }

    /// As `load`, but a file that cannot be read gives no properties at all, after an error that
    /// says so plainly, once: every surface then stops bullets, grenades and sight
    pub fn load_or_warn() -> Self {
        Self::load().unwrap_or_else(|e| {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| eprintln!("ERROR: {e:#}: no surface lets bullets, grenades or sight through"));
            Self::default()
        })
    }

    pub fn read(path: &Path) -> std::io::Result<Self> {
        // The file is Latin-1 like the rest of the data; the names that matter are ASCII
        Ok(Self::parse(&String::from_utf8_lossy(&crate::gamedata::read(path)?)))
    }

    pub fn parse(text: &str) -> Self {
        let mut properties = Self::default();
        properties.merge(text);
        properties
    }

    fn merge(&mut self, text: &str) {
        let mut tokens = text.lines()
            .map(|l| l.find("//").map_or(l, |i| &l[..i]))
            .flat_map(str::split_whitespace);
        while let Some(kind) = tokens.next() {
            // Material or Surface, then the texture's name
            if !kind.eq_ignore_ascii_case("material") && !kind.eq_ignore_ascii_case("surface") {
                continue;
            }
            let Some(name) = tokens.next() else { break };
            let p = self.entries.entry(name.to_ascii_lowercase()).or_default();
            let int = |t: Option<&str>| t.and_then(|t| t.parse::<i32>().ok()).unwrap_or(0);
            // A whole number read as C's atoi does: its leading digits, so "-0.02" is 0 and "1.5" is 1
            let atoi = |t: Option<&str>| atoi(t.unwrap_or(""));
            let float = |t: Option<&str>| t.and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
            while let Some(word) = tokens.next() {
                match word.to_ascii_lowercase().as_str() {
                    "end" => break,
                    "colorkey" => {
                        let [r, g, b] = [int(tokens.next()), int(tokens.next()), int(tokens.next())];
                        p.color_key = Some([r as u8, g as u8, b as u8]);
                    }
                    "alphablend" => p.alpha_blend = true,
                    "gunpass" => p.gun_pass = true,
                    "grenadepass" => p.grenade_pass = true,
                    "softwarealpha" => p.software_alpha = true,
                    "nosubsample" => p.no_subsample = true,
                    "mipmap" => {
                        let first = int(tokens.next());
                        let n = int(tokens.next()).max(0);
                        p.mipmap = Some((first, (0..n).filter_map(|_| tokens.next().map(String::from)).collect()));
                    }
                    "scrolling" => p.scrolling = Some((atoi(tokens.next()), float(tokens.next()), float(tokens.next()))),
                    "animated" => {
                        let kind = int(tokens.next());
                        let interval = float(tokens.next());
                        let n = int(tokens.next()).max(0);
                        let frames = (0..n).filter_map(|_| tokens.next().map(String::from)).collect();
                        p.animated = Some(Animated { kind, interval, frames });
                    }
                    _ => {}
                }
            }
        }
    }

    /// The properties of a texture, by its file name ("cha_rail_01.bmp"); a directory before it
    /// is ignored
    pub fn get(&self, texture: &str) -> Option<&Properties> {
        let name = texture.rsplit(['/', '\\']).next().unwrap_or(texture);
        // Asked for every object drawn, every frame: a name of usual length is put in lower case without an allocation
        let mut low = [0u8; 64];
        match low.get_mut(..name.len()) {
            Some(low) => {
                low.copy_from_slice(name.as_bytes());
                low.make_ascii_lowercase();
                self.entries.get(std::str::from_utf8(low).ok()?)
            }
            None => self.entries.get(&name.to_ascii_lowercase()),
        }
    }

    /// The properties of a map material: its texture's, or for a .bmp listed under no entry of
    /// its own, those of the .tga of the same name. rm12's catwalk railing
    /// (rail_metal_opera_01.bmp, drawn from its .tga's texture) lets bullets through in the
    /// original, as only the .tga's entry says.
    pub fn of_material(&self, material: &str) -> Option<&Properties> {
        self.get(material).or_else(|| {
            let stem = material.len().checked_sub(4).filter(|&n| material.get(n..).is_some_and(|e| e.eq_ignore_ascii_case(".bmp")))?;
            self.get(&format!("{}.tga", &material[..stem]))
        })
    }

    /// Every animated texture: its name (in lower case) and what it shows
    pub fn animated(&self) -> impl Iterator<Item = (&str, &Animated)> {
        self.entries.iter().filter_map(|(name, p)| Some((name.as_str(), p.animated.as_ref()?)))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
//M06 Chalet I
Material cha_rail_01.bmp\t\t\t\tcolorkey 184 160 104\tgunpass\tgrenadepass\tEnd
Material glass_reinforced.tga\t\talphablend\tsoftwarealpha mipmap\t4\t0\t\tEnd
Material cha_rail_01.bmp\t\t\t\tcolorkey 184 160 104\tgunpass\t\t\tEnd
Material sp_drum_flicker_1.tga
\tanimated
\t0\t\t// type (0 = cycle, 1 = oscillate)
\t0.4\t\t// interval
\t1\t\t// # of additional textures
\tsp_drum_flicker_2.tga
End
Surface  raindrop.tga \t\t\t\t\talphablend\t\t\t End
";

    #[test]
    fn mod_loading_texture_properties_merge_by_name() {
        let temp = tempfile::tempdir().unwrap();
        let layers = [temp.path().join("mod"), temp.path().join("base")];
        for (folder, text) in layers.iter().zip([
            "Material FENCE.bmp colorkey 4 5 6 grenadepass scrolling 0 0.5 0 end\nMaterial fence.bmp nosubsample end",
            "Material tree.bmp colorkey 1 2 3 end\nMaterial fence.bmp colorkey 2 3 4 gunpass scrolling 0 0.25 0 end",
        ]) {
            let file = folder.join(PATH.strip_prefix("data/").unwrap());
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let props = TextureProperties::from_layers(crate::gamedata::read_every_from(&layers, PATH)).unwrap();
        assert_eq!(props.get("tree.bmp").unwrap().color_key, Some([1, 2, 3]));
        let fence = props.get("fence.bmp").unwrap();
        assert_eq!(fence.color_key, Some([4, 5, 6]));
        assert_eq!(fence.scroll_rates(), Some([0.5, 0.0]));
        assert!(fence.gun_pass && fence.grenade_pass && fence.no_subsample);
    }

    #[test]
    fn a_name_of_any_length_is_found_in_any_case() {
        for n in [1, 63, 64, 65, 200] {
            let stem = "aB".repeat(n)[..n].to_string();
            let t = TextureProperties::parse(&format!("Material {stem}.bmp gunpass end\n"));
            for asked in [format!("{}.BMP", stem.to_uppercase()), format!("art\\walls/{}.bmp", stem.to_lowercase())] {
                assert!(t.get(&asked).is_some_and(|p| p.gun_pass), "{asked}");
            }
        }
        // Not only letters of one byte
        assert!(TextureProperties::parse("Material a.bmp end").get("é.bmp").is_none());
    }

    #[test]
    fn reads_each_entry_and_merges_repeated_names() {
        let text = format!("{SAMPLE}Material cha_rail_01.bmp colorkey 4 5 6 nosubsample end");
        let t = TextureProperties::parse(&text);
        assert_eq!(t.len(), 4);
        let rail = t.get("CHA_RAIL_01.BMP").expect("found in any case");
        assert_eq!(rail.color_key, Some([4, 5, 6]));
        assert!(rail.gun_pass && rail.grenade_pass && rail.no_subsample);
        let glass = t.get("glass_reinforced.tga").unwrap();
        assert!(glass.alpha_blend && glass.software_alpha && !glass.gun_pass);
        assert_eq!(glass.mipmap, Some((4, Vec::new())));
        let drum = t.get("textures/sp_drum_flicker_1.tga").unwrap();
        assert_eq!(drum.animated, Some(Animated { kind: 0, interval: 0.4, frames: vec!["sp_drum_flicker_2.tga".into()] }));
        assert!(t.get("raindrop.tga").unwrap().alpha_blend);
        assert!(t.get("wall_house_wood_01.bmp").is_none());
    }

    #[test]
    fn only_mode_zero_scrolls_and_the_mode_is_read_as_a_whole_number() {
        let t = TextureProperties::parse("Material a.bmp scrolling -0.02 0.0 -0.002 end\nMaterial b.bmp scrolling 1 1 1 end\nMaterial c.bmp scrolling 0 0.2 0 end\nMaterial d.bmp scrolling 1.5 1 1 end\nMaterial e.bmp end\n");
        let rates = |m: &str| t.get(m).unwrap().scroll_rates();
        assert_eq!(t.get("a.bmp").unwrap().scrolling, Some((0, 0.0, -0.002)));
        assert_eq!(rates("a.bmp"), Some([0.0, -0.002]));
        assert_eq!(rates("b.bmp"), None);
        assert_eq!(rates("c.bmp"), Some([0.2, 0.0]));
        assert_eq!(t.get("d.bmp").unwrap().scrolling.map(|s| s.0), Some(1));
        assert_eq!(rates("d.bmp"), None);
        assert_eq!(rates("e.bmp"), None);
    }

    fn animated(kind: i32, interval: f32, extra: usize) -> Animated {
        Animated { kind, interval, frames: (0..extra).map(|i| format!("f{}.tga", i + 2)).collect() }
    }

    #[test]
    fn a_cycle_shows_each_texture_for_an_interval_and_starts_over() {
        let a = animated(0, 0.1, 3);
        let at = |t: f32| a.frame_at(t);
        assert_eq!([at(0.0), at(0.05), at(0.11), at(0.21), at(0.31), at(0.41), at(0.81)], [0, 0, 1, 2, 3, 0, 0]);
    }

    #[test]
    fn an_oscillation_turns_round_at_each_end() {
        let a = animated(1, 0.1, 2);
        let seen: Vec<usize> = (0..8).map(|k| a.frame_at(k as f32 * 0.1 + 0.05)).collect();
        assert_eq!(seen, [0, 1, 2, 1, 0, 1, 2, 1]);
        // Two textures simply alternate
        let b = animated(1, 0.5, 1);
        assert_eq!([b.frame_at(0.1), b.frame_at(0.6), b.frame_at(1.1)], [0, 1, 0]);
    }

    #[test]
    fn a_texture_with_nothing_to_show_or_no_interval_stays_on_its_own() {
        assert_eq!(animated(0, 0.1, 0).frame_at(5.0), 0);
        assert_eq!(animated(0, 0.0, 3).frame_at(5.0), 0);
        assert_eq!(animated(1, -1.0, 3).frame_at(5.0), 0);
        assert_eq!(animated(0, 0.1, 3).frame_at(f32::NAN), 0);
        assert_eq!(animated(0, 0.1, 3).frame_at(-3.0), 0);
    }

    #[test]
    fn every_animated_entry_of_the_games_file_has_a_texture_to_show() {
        let Ok(t) = TextureProperties::read(Path::new(PATH)) else { return };
        let all: Vec<&Animated> = t.animated().map(|(_, a)| a).collect();
        assert!(!all.is_empty());
        for a in all {
            assert!(!a.frames.is_empty() && a.interval > 0.0 && (a.kind == 0 || a.kind == 1), "{a:?}");
        }
    }

    #[test]
    fn a_bmp_material_with_no_entry_takes_its_tgas() {
        let t = TextureProperties::parse(SAMPLE);
        assert!(t.of_material("Raindrop.BMP").is_some_and(|p| p.alpha_blend));
        assert!(t.of_material("cha_rail_01.bmp").is_some_and(|p| p.color_key.is_some()));
        assert!(t.of_material("cha_rail_01.tga").is_none(), "only a .bmp falls back");
        assert!(t.of_material("wall_house_wood_01.bmp").is_none());
    }

    #[test]
    fn the_games_file_keys_the_railing_and_the_chain_fence() {
        let Ok(t) = TextureProperties::read(Path::new(PATH)) else { return };
        assert!(t.len() > 400, "{} entries", t.len());
        let rail = t.get("cha_rail_01.bmp").unwrap();
        assert_eq!(rail.color_key, Some([184, 160, 104]));
        assert!(rail.gun_pass && rail.grenade_pass);
        let fence = t.get("rm13_chainfence.bmp").unwrap();
        assert_eq!(fence.color_key, Some([216, 216, 216]));
        assert!(fence.gun_pass && !fence.grenade_pass);
    }
}
