//! The CUSTOM crosshair (PLAN-launcher-crosshair P2.4): a crosshair made of parts (a centre dot or plus, four inner
//! lines, the four moving lines the game opens with the spread, a ring or square frame, an outline), its colour and
//! opacity, kept as a name and a share code. All of it is the launcher's own design; values are kept in half units of
//! the reticle list (its 640x480 picture units).

/// The newest share code this launcher reads. One is written as the oldest version that can hold it, so launchers before
/// it read it too: 2 only for moving lines with an outline
pub const VERSION: u8 = 2;
/// The outline field's bit for the moving lines' outline (from version 2); under it, the outline's pixels
const MOVING_OUTLINE: u32 = 4;

/// How many crosshairs are kept
pub const SLOTS: usize = 6;

/// The file the kept crosshairs are in, in the user data folder: one `NAME|code` a line
pub const FILE: &str = "custom-crosshairs.txt";

/// The middle of the crosshair
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Centre {
    None,
    #[default]
    Dot,
    Plus,
}

/// The frame round it
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Frame {
    #[default]
    None,
    Ring,
    Square,
}

/// Four lines round the middle: on, their length, thickness and gap from the middle (half units), their opacity
/// (sixteenths less one)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub on: bool,
    pub length: u8,
    pub thickness: u8,
    pub gap: u8,
    pub opacity: u8,
}

/// A custom crosshair. Sizes, lengths and gaps are 0-63 half units (0-31.5), thicknesses 1-15 (0.5-7.5), opacities
/// 0-15 (1/16 to all), the outline 1-3 pixels
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub centre: Centre,
    pub centre_size: u8,
    pub inner: Lines,
    pub moving: Lines,
    pub frame: Frame,
    pub frame_size: u8,
    pub frame_thickness: u8,
    pub outline: bool,
    pub outline_px: u8,
    /// The outline round the moving lines too, `outline_px` wide
    pub moving_outline: bool,
    pub colour: [u8; 3],
    pub opacity: u8,
    pub own_size: bool,
}

/// The largest of a size, a length or a gap; of a thickness; of an opacity; of the outline
pub const MOST_SIZE: u8 = 63;
pub const MOST_THICK: u8 = 15;
pub const MOST_OPACITY: u8 = 15;
pub const MOST_OUTLINE: u8 = 3;

impl Default for Model {
    /// A new crosshair: a white dot with four short lines, the moving lines on, each sight its own size
    fn default() -> Model {
        Model {
            centre: Centre::Dot,
            centre_size: 2,
            inner: Lines { on: true, length: 8, thickness: 2, gap: 4, opacity: MOST_OPACITY },
            moving: Lines { on: true, length: 8, thickness: 2, gap: 0, opacity: MOST_OPACITY },
            frame: Frame::None,
            frame_size: 16,
            frame_thickness: 2,
            outline: true,
            outline_px: 1,
            moving_outline: false,
            colour: [255, 255, 255],
            opacity: MOST_OPACITY,
            own_size: true,
        }
    }
}

impl Lines {
    fn clamp(mut self) -> Lines {
        self.length = self.length.min(MOST_SIZE);
        self.thickness = self.thickness.clamp(1, MOST_THICK);
        self.gap = self.gap.min(MOST_SIZE);
        self.opacity = self.opacity.min(MOST_OPACITY);
        self
    }
}

impl Model {
    /// Every value inside its range
    pub fn clamp(mut self) -> Model {
        self.centre_size = self.centre_size.min(MOST_SIZE);
        self.inner = self.inner.clamp();
        self.moving = self.moving.clamp();
        self.frame_size = self.frame_size.min(MOST_SIZE);
        self.frame_thickness = self.frame_thickness.clamp(1, MOST_THICK);
        self.outline_px = self.outline_px.clamp(1, MOST_OUTLINE);
        self.opacity = self.opacity.min(MOST_OPACITY);
        self
    }
}

/// Why a share code was not taken
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeError {
    /// A character is wrong or missing
    Bad,
    /// Made by a launcher with a newer code
    Newer,
}

impl CodeError {
    pub fn words(self) -> &'static str {
        match self {
            CodeError::Bad => "That code does not check out: a character is wrong or missing.",
            CodeError::Newer => "Made by a newer launcher.",
        }
    }
}

/// Crockford's base 32: no I, L, O or U
const DIGITS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// The packed fields' bits, the check's, and the code's characters
const BITS: u32 = 99;
const CHECK_BITS: u32 = 16;
const CHARS: usize = 23;
/// The longest text taken as a code: its characters, its prefix, and room for dashes and spaces between them
const CODE_MOST: usize = 4 * CHARS;

/// Packs `fields` (value, bits) most significant first
fn pack(fields: &[(u32, u32)]) -> u128 {
    fields.iter().fold(0u128, |acc, &(v, n)| (acc << n) | (v as u128 & ((1u128 << n) - 1)))
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// The check of the packed fields: the low 16 bits of CRC-32 over them as 13 bytes (the 99 bits, then zeros)
fn check(packed: u128) -> u32 {
    let bytes = (packed << (104 - BITS)).to_be_bytes();
    crc32(&bytes[16 - 13..]) & 0xFFFF
}

fn lines_fields(l: &Lines) -> [(u32, u32); 5] {
    [(l.on as u32, 1), (l.length as u32, 6), (l.thickness as u32, 4), (l.gap as u32, 6), (l.opacity as u32, 4)]
}

fn fields(m: &Model, version: u8) -> Vec<(u32, u32)> {
    let mut f = vec![(version as u32, 4), (m.centre as u32, 2), (m.centre_size as u32, 6)];
    f.extend(lines_fields(&m.inner));
    f.extend(lines_fields(&m.moving));
    f.extend([(m.frame as u32, 2), (m.frame_size as u32, 6), (m.frame_thickness as u32, 4)]);
    f.extend([(m.outline as u32, 1), (m.outline_px as u32 | if m.moving_outline { MOVING_OUTLINE } else { 0 }, 3)]);
    f.push((u32::from_be_bytes([0, m.colour[0], m.colour[1], m.colour[2]]), 24));
    f.extend([(m.opacity as u32, 4), (m.own_size as u32, 1)]);
    f
}

/// The code of packed fields, as written: `X<version>-` then the 23 characters in groups of five
fn write_code(packed: u128, version: u8) -> String {
    let all = (packed << CHECK_BITS) | check(packed) as u128;
    let chars: Vec<char> = (0..CHARS).rev().map(|k| DIGITS[((all >> (5 * k)) & 31) as usize] as char).collect();
    let groups: Vec<String> = chars.chunks(5).map(|c| c.iter().collect()).collect();
    format!("X{version}-{}", groups.join("-"))
}

/// The share code of a crosshair
pub fn encode(m: &Model) -> String {
    let version = if m.moving_outline { 2 } else { 1 };
    write_code(pack(&fields(&m.clamp(), version)), version)
}

/// The crosshair of a share code (any case, with or without its dashes and spaces; I and L read as 1, O as 0), its values
/// put inside their ranges
pub fn decode(code: &str) -> Result<Model, CodeError> {
    // Far past a code even with its dashes and spaces: refused before it is looked at
    if code.len() > CODE_MOST {
        return Err(CodeError::Bad);
    }
    let text: String = code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_ascii_uppercase();
    let rest = text.strip_prefix('X').ok_or(CodeError::Bad)?;
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    // The version is also in the packed fields; the prefix is one digit
    let body = rest.get(digits.min(1)..).ok_or(CodeError::Bad)?;
    if body.len() != CHARS {
        return Err(CodeError::Bad);
    }
    let mut all = 0u128;
    for c in body.chars() {
        let c = match c {
            'I' | 'L' => '1',
            'O' => '0',
            c => c,
        };
        let v = DIGITS.iter().position(|&d| d as char == c).ok_or(CodeError::Bad)?;
        all = (all << 5) | v as u128;
    }
    let packed = all >> CHECK_BITS;
    if (all & 0xFFFF) as u32 != check(packed) {
        return Err(CodeError::Bad);
    }
    let mut at = BITS;
    let mut take = |n: u32| -> u32 {
        at -= n;
        ((packed >> at) & ((1u128 << n) - 1)) as u32
    };
    let version = take(4) as u8;
    if version == 0 {
        return Err(CodeError::Bad);
    }
    if version > VERSION {
        return Err(CodeError::Newer);
    }
    let centre = [Centre::None, Centre::Dot, Centre::Plus].get(take(2) as usize).copied().unwrap_or(Centre::Plus);
    let centre_size = take(6) as u8;
    let mut lines = |take: &mut dyn FnMut(u32) -> u32| Lines { on: take(1) == 1, length: take(6) as u8, thickness: take(4) as u8, gap: take(6) as u8, opacity: take(4) as u8 };
    let inner = lines(&mut take);
    let moving = lines(&mut take);
    let frame = [Frame::None, Frame::Ring, Frame::Square].get(take(2) as usize).copied().unwrap_or(Frame::Square);
    let (frame_size, frame_thickness) = (take(6) as u8, take(4) as u8);
    let (outline, px) = (take(1) == 1, take(3));
    let moving_outline = version >= 2 && px & MOVING_OUTLINE != 0;
    let outline_px = if version >= 2 { px & (MOVING_OUTLINE - 1) } else { px } as u8;
    let c = take(24);
    let colour = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    let (opacity, own_size) = (take(4) as u8, take(1) == 1);
    Ok(Model { centre, centre_size, inner, moving, frame, frame_size, frame_thickness, outline, outline_px, moving_outline, colour, opacity, own_size }.clamp())
}

/// A kept crosshair: its name and its share code
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub name: String,
    pub model: Model,
}

/// The kept crosshairs of the file's text: lines `NAME|code` whose code checks out, the first `SLOTS`
pub fn read_slots(text: &str) -> Vec<Slot> {
    text.lines().filter_map(slot_of).take(SLOTS).collect()
}

fn slot_of(line: &str) -> Option<Slot> {
    let (name, code) = line.split_once('|')?;
    Some(Slot { name: clean_name(name), model: decode(code).ok()? })
}

/// The lines of the file's text that `read_slots` does not give (a newer launcher's crosshair, one past the first
/// `SLOTS`), as they are
pub fn unread_slots(text: &str) -> String {
    let mut read = 0;
    crate::launcher::keep_file::others(text, |line| {
        let ours = read < SLOTS && slot_of(line).is_some();
        read += usize::from(ours);
        ours
    })
}

/// The file's text of the kept crosshairs
pub fn slots_text(slots: &[Slot]) -> String {
    slots.iter().take(SLOTS).map(|s| format!("{}|{}\n", clean_name(&s.name), encode(&s.model))).collect()
}

/// The most characters a name keeps
pub const NAME_CHARS: usize = 16;

/// A name as kept: capitals, no `|`, no line breaks, at most `NAME_CHARS`, never empty
pub fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| *c != '|' && !c.is_control()).collect::<String>().trim().to_uppercase().chars().take(NAME_CHARS).collect();
    if n.is_empty() { "CROSSHAIR".to_string() } else { n }
}

/// Polygons filled together by the even-odd rule (a ring is its two circles)
pub type Group = Vec<Vec<[f32; 2]>>;

/// The parts of a crosshair in list units from its middle, y down: the solid parts (centre and frame), the inner lines,
/// each a group the picture fills as one with the others, and how far out the picture must reach. `k` scales lengths,
/// gaps and the frame (each sight's own size), never thicknesses
pub struct Parts {
    pub solid: Vec<Group>,
    pub inner: Vec<Group>,
    pub reach: f32,
}

/// Which way each of `Parts::inner`'s lines is from the middle, y down: right, left, down, up
pub const INNER_WAYS: [[f32; 2]; 4] = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];

/// Sides of the circles' polygons
const ROUND: usize = 32;

fn circle(r: f32) -> Vec<[f32; 2]> {
    (0..ROUND).map(|i| {
        let a = i as f32 / ROUND as f32 * std::f32::consts::TAU;
        [r * a.cos(), r * a.sin()]
    }).collect()
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> Vec<[f32; 2]> {
    vec![[l, t], [r, t], [r, b], [l, b]]
}

/// Half units to units
fn u(v: u8) -> f32 {
    v as f32 * 0.5
}

pub fn parts(m: &Model, k: f32) -> Parts {
    let mut solid = Vec::new();
    let mut reach: f32 = 0.0;
    let size = u(m.centre_size) * k;
    match m.centre {
        Centre::None => {}
        Centre::Dot if size > 0.0 => {
            solid.push(vec![circle(size / 2.0)]);
            reach = reach.max(size / 2.0);
        }
        Centre::Plus if size > 0.0 => {
            let t = u(m.inner.thickness) / 2.0;
            solid.push(vec![rect(-size / 2.0, -t, size / 2.0, t)]);
            solid.push(vec![rect(-t, -size / 2.0, t, size / 2.0)]);
            reach = reach.max(size / 2.0);
        }
        _ => {}
    }
    let fs = u(m.frame_size) * k;
    let ft = u(m.frame_thickness) / 2.0;
    match m.frame {
        Frame::None => {}
        Frame::Ring => {
            // The outer circle and the inner one, its hole
            solid.push(vec![circle(fs + ft), circle((fs - ft).max(0.0))]);
            reach = reach.max(fs + ft);
        }
        Frame::Square => {
            let i = (fs - ft).max(0.0);
            solid.push(vec![rect(-fs - ft, -fs - ft, fs + ft, fs + ft), rect(-i, -i, i, i)]);
            reach = reach.max(fs + ft);
        }
    }
    let mut inner = Vec::new();
    if m.inner.on && m.inner.length > 0 {
        let (g, l, t) = (u(m.inner.gap) * k, u(m.inner.length) * k, u(m.inner.thickness) / 2.0);
        inner.push(vec![rect(g, -t, g + l, t)]);
        inner.push(vec![rect(-g - l, -t, -g, t)]);
        inner.push(vec![rect(-t, g, t, g + l)]);
        inner.push(vec![rect(-t, -g - l, t, -g)]);
        reach = reach.max(g + l).max(t);
    }
    Parts { solid, inner, reach }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lime_dot() -> Model {
        Model { colour: [160, 255, 0], ..Model::default() }
    }

    #[test]
    fn a_share_code_round_trips() {
        let m = lime_dot();
        let code = encode(&m);
        assert_eq!(code.len(), 3 + 23 + 4, "X1- and 23 characters in groups of five: {code}");
        assert!(code.starts_with("X1-"));
        assert_eq!(decode(&code), Ok(m));
        assert_eq!(decode(&code.to_lowercase().replace('-', " ")), Ok(m), "any case, any separators");
        let odd = Model { centre: Centre::Plus, frame: Frame::Ring, frame_size: 63, frame_thickness: 15, outline: false, outline_px: 3, colour: [1, 2, 3], opacity: 0, own_size: false, ..m };
        assert_eq!(decode(&encode(&odd)), Ok(odd));
    }

    #[test]
    fn only_a_moving_outline_needs_the_newer_code() {
        let m = lime_dot();
        assert!(encode(&m).starts_with("X1-"), "an older launcher reads it");
        // Codes players have shared: the whole 3-bit field was the outline's pixels
        let mut f = fields(&m, 1);
        f[17] = (7, 3);
        let old = decode(&write_code(pack(&f), 1)).unwrap();
        assert_eq!((old.outline_px, old.moving_outline), (MOST_OUTLINE, false));
        for px in 1..=MOST_OUTLINE {
            let lined = Model { moving_outline: true, outline_px: px, moving: Lines { gap: 9, ..m.moving }, ..m };
            assert!(encode(&lined).starts_with("X2-"));
            assert_eq!(decode(&encode(&lined)), Ok(lined));
        }
    }

    #[test]
    fn a_changed_character_fails() {
        let code = encode(&lime_dot());
        for at in [3, 10, code.len() - 1] {
            let mut c: Vec<char> = code.chars().collect();
            c[at] = if c[at] == '7' { '8' } else { '7' };
            let changed: String = c.into_iter().collect();
            assert_eq!(decode(&changed), Err(CodeError::Bad), "{changed}");
        }
        assert_eq!(decode(&code[..code.len() - 1]), Err(CodeError::Bad), "one missing");
        assert_eq!(decode("hello"), Err(CodeError::Bad));
        assert_eq!(decode(""), Err(CodeError::Bad));
    }

    #[test]
    fn a_newer_code_says_so() {
        let code = write_code(pack(&fields(&lime_dot(), VERSION + 1)), VERSION + 1);
        assert_eq!(decode(&code), Err(CodeError::Newer));
        assert_eq!(CodeError::Newer.words(), "Made by a newer launcher.");
    }

    #[test]
    fn ranges_clamp() {
        let wild = Model { inner: Lines { on: true, length: 200, thickness: 0, gap: 99, opacity: 40 }, frame_thickness: 0, outline_px: 7, centre_size: 255, opacity: 99, ..lime_dot() };
        let c = wild.clamp();
        assert_eq!((c.inner.length, c.inner.thickness, c.inner.gap, c.inner.opacity), (MOST_SIZE, 1, MOST_SIZE, MOST_OPACITY));
        assert_eq!((c.frame_thickness, c.outline_px, c.centre_size, c.opacity), (1, MOST_OUTLINE, MOST_SIZE, MOST_OPACITY));
        // A code whose fields are outside the ranges reads back inside them
        let mut f = fields(&lime_dot(), 1);
        f[5] = (0, 4); // the inner lines' thickness
        f[17] = (0, 3); // the outline's pixels
        let m = decode(&write_code(pack(&f), 1)).unwrap();
        assert_eq!((m.inner.thickness, m.outline_px), (1, 1));
        // Encoding clamps too
        assert_eq!(decode(&encode(&wild)), Ok(c));
    }

    #[test]
    fn slots_keep_six_names_and_codes() {
        let slots: Vec<Slot> = (0..8).map(|i| Slot { name: format!("n{i}"), model: Model { centre_size: i, ..lime_dot() } }).collect();
        let text = slots_text(&slots);
        assert_eq!(text.lines().count(), SLOTS);
        let back = read_slots(&format!("junk line\nBAD|X1-00000\n{text}"));
        assert_eq!(back.len(), SLOTS);
        assert_eq!(back[0], Slot { name: "N0".into(), model: slots[0].model });
        assert_eq!(clean_name("  a|b\nc  "), "ABC");
        assert_eq!(clean_name(""), "CROSSHAIR");
        assert_eq!(clean_name(&"x".repeat(40)).len(), NAME_CHARS);
    }

    #[test]
    fn parts_scale_lengths_but_not_thickness() {
        let m = Model { frame: Frame::Ring, frame_size: 20, ..lime_dot() };
        let one = parts(&m, 1.0);
        let two = parts(&m, 2.0);
        assert!((one.reach - 10.5).abs() < 1e-4 && (two.reach - 20.5).abs() < 1e-4, "the frame's size doubles, its thickness stays: {} {}", one.reach, two.reach);
        // An inner line's thickness stays, its far end doubles
        let far = |p: &Parts| p.inner[0][0][1][0];
        assert!((far(&two) - 2.0 * far(&one)).abs() < 1e-4);
        assert_eq!(one.inner[0][0][2][1] - one.inner[0][0][0][1], two.inner[0][0][2][1] - two.inner[0][0][0][1]);
        assert_eq!(parts(&Model { inner: Lines { on: false, ..m.inner }, ..m }, 1.0).inner.len(), 0);
    }

    #[test]
    fn a_huge_code_is_refused_at_once() {
        let huge = "X".repeat(50_000_000);
        let t = std::time::Instant::now();
        assert!(decode(&huge).is_err());
        assert!(t.elapsed() < std::time::Duration::from_millis(20), "{:?}", t.elapsed());
    }
}
