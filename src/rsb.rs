use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};

use anyhow::Context;
use byteorder::{LE, ReadBytesExt};

pub fn read(filename: &Path) -> anyhow::Result<Rsb> {
    read_counted(filename).map(|(rsb, _)| rsb)
}

/// `read`, with the number of bytes at the end of the file that the reader does not use
pub fn read_counted(filename: &Path) -> anyhow::Result<(Rsb, usize)> {
    let file = crate::gamedata::open(filename).context("could not open RSB file")?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf).context("failed to read RSB file")?;
    parse(filename, buf)
}

/// The DXT compressions a picture of version 9 and later may name after its bit mask
const DXT_NAMES: [&str; 5] = ["DXT1", "DXT2", "DXT3", "DXT4", "DXT5"];

/// A picture from its file's bytes, with the number of bytes after the pixels that the reader
/// does not use. Versions 0 and 1 are Rainbow Six and Rogue Spear's; 2 to 8 the later engine's
/// (Ghost Recon, The Sum of All Fears), 9 the same with compression, refused for now
pub fn parse(filename: &Path, buf: Vec<u8>) -> anyhow::Result<(Rsb, usize)> {
    let mut buf = Cursor::new(buf);

    let mut rsb = Rsb::default();
    rsb.filename = filename.to_path_buf();

    rsb.version = buf.read_u32::<LE>()?;
    if rsb.version > 9 {
        anyhow::bail!("RSB version {} not supported", rsb.version);
    }

    rsb.width = buf.read_u32::<LE>()?;
    rsb.height = buf.read_u32::<LE>()?;
    rsb.palette = if rsb.version == 0 {
        let palette = buf.read_u32::<LE>()?;
        if palette == 0 {
            rsb.bitmask = BitMask::try_new(&mut buf)?;
        } else if palette == 1 {
            // Read the 256 palette colors
            let mut tmp = vec![0u8; 256 * std::mem::size_of::<u32>()];
            let mut colors = Vec::with_capacity(256);
            buf.read_exact(&mut tmp)?;
            for w in tmp.chunks_exact(4) {
                let b = w[0];
                let g = w[1];
                let r = w[2];
                let a = w[3];
                colors.push(PaletteColor::new(b, g, r, a));
            }
            rsb.palette_colors = Some(colors);
        } else {
            let path = rsb.filename.display();
            anyhow::bail!("{path}: palette {palette} is unhandled");
        }
        Some(palette)
    } else {
        if rsb.version > 7 {
            // Seven bytes the pixels do not use
            buf.set_position(buf.position() + 7);
        }
        rsb.bitmask = BitMask::try_new(&mut buf)?;
        if rsb.version >= 9 {
            let _ = buf.read_i32::<LE>()?;
            let dxt = buf.read_i32::<LE>()?;
            if let Some(name) = usize::try_from(dxt).ok().and_then(|i| DXT_NAMES.get(i)) {
                anyhow::bail!("{}: {name} compressed pictures are not read yet", rsb.filename.display());
            }
        }
        None
    };
    // A pixel is as many whole bytes as its channels' bits: 2, 3 (no alpha) or 4
    let pixel_bytes = rsb.bitmask.bits().div_ceil(8);

    let size = (rsb.width * rsb.height) as usize;
    rsb.pixels = Vec::with_capacity(size);
    for _ in 0..size {
        let pixel = if rsb.version == 0 && rsb.palette.is_some_and(|x| x == 1) {
            // Read the palette color index
            let mut tmp = [0u8; 1];
            buf.read_exact(&mut tmp)?;
            Pixel::PaletteColorIndex(tmp[0])
        } else {
            // Read either ARGB or BGRA pixel data
            // TODO: convert to one pixel format?
            let value = match pixel_bytes {
                2 => buf.read_u16::<LE>()?.into(),
                3 => buf.read_u24::<LE>()?,
                4 => buf.read_u32::<LE>()?,
                n => anyhow::bail!("{}: {n}-byte pixels are unhandled", rsb.filename.display()),
            };
            if rsb.bitmask.is_argb() {
                Pixel::Argb(value)
            } else {
                // TODO(simplify?) Rogue Spear RSBs are only 16-bit BGRA
                Pixel::Bgra(value)
            }
        };
        rsb.pixels.push(pixel);
    }

    if rsb.version == 0 && rsb.palette.is_some_and(|x| x == 1) {
        rsb.bitmask = BitMask::try_new(&mut buf)?;

        let mut masked_pixels = Vec::with_capacity(size);
        for _ in 0..size {
            let value = buf.read_u16::<LE>()?.into();
            masked_pixels.push(MaskedPixel(value));
        }
        rsb.masked_pixels = Some(masked_pixels);
    }

    if rsb.version > 2 && rsb.palette.is_none() {
        let start = buf.position() as usize;
        let (w, h, pixel_bytes) = (rsb.width as usize, rsb.height as usize, pixel_bytes as usize);
        if let Some((props, used)) = parse_props(rsb.version, w, h, pixel_bytes, &buf.get_ref()[start..]) {
            rsb.props = Some(props);
            buf.set_position((start + used) as u64);
        }
    }

    let unused = buf.get_ref().len().saturating_sub(buf.position() as usize);
    Ok((rsb, unused))
}

/// How a later-engine picture is to be drawn, from the block after its pixels
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TexProps {
    pub alpha_blend: bool,
    pub alpha_test: bool,
    pub sampling: bool,
    pub animation: bool,
    pub scrolling: bool,
    pub tiled: bool,
    pub compression: bool,
    pub distortion: bool,
    /// Bit set: 1 gunshot transparent, 2 grenade transparent, 4 line of sight transparent, 8 foliage, 16 water
    pub game_properties: u32,
    pub source_blend: u32,
    pub destination_blend: u32,
    pub compare: u32,
    /// The alpha value the test compares against, 0..255
    pub reference: u8,
    pub mip_maps: u32,
    pub surface: i32,
}

/// The properties block and the mip maps that end the file, from the bytes after the pixels. None when the
/// bytes do not hold a whole block. Also the number of bytes it took.
fn parse_props(version: u32, width: usize, height: usize, pixel_bytes: usize, rest: &[u8]) -> Option<(TexProps, usize)> {
    let mut c = Cursor::new(rest);
    let word = |c: &mut Cursor<&[u8]>| c.read_u32::<LE>().ok();
    // Versions 6 to 9 start with surface channels: a count, then if any a size, that many bytes, and per
    // channel a name, a count and 16 bytes per entry
    if (6..=9).contains(&version) {
        let channels = word(&mut c)?;
        if channels > 0 {
            let size = word(&mut c)? as u64;
            c.set_position(c.position().checked_add(size)?);
            for _ in 0..channels {
                let name = word(&mut c)? as u64;
                c.set_position(c.position().checked_add(name)?);
                let entries = word(&mut c)? as u64;
                c.set_position(c.position().checked_add(entries.checked_mul(16)?)?);
            }
        }
    }
    let flag = |c: &mut Cursor<&[u8]>| c.read_u8().ok().map(|b| b != 0);
    let mut p = TexProps::default();
    p.alpha_blend = flag(&mut c)?;
    p.alpha_test = flag(&mut c)?;
    p.sampling = flag(&mut c)?;
    p.animation = flag(&mut c)?;
    p.scrolling = flag(&mut c)?;
    p.tiled = flag(&mut c)?;
    p.compression = flag(&mut c)?;
    if version >= 8 {
        p.distortion = flag(&mut c)?;
    }
    p.game_properties = word(&mut c)?;
    p.source_blend = word(&mut c)?;
    p.destination_blend = word(&mut c)?;
    p.compare = word(&mut c)?;
    p.reference = c.read_u8().ok()?;
    // Scrolling: type, two rates. Flipbook: type, interval, then a count of names
    c.set_position(c.position().checked_add(12)?);
    c.set_position(c.position().checked_add(8)?);
    for _ in 0..word(&mut c)? {
        let name = word(&mut c)? as u64;
        c.set_position(c.position().checked_add(name)?);
    }
    if version > 4 {
        p.mip_maps = word(&mut c)?;
        word(&mut c)?; // subsampling priority
    }
    if flag(&mut c)? {
        let name = word(&mut c)? as u64;
        c.set_position(c.position().checked_add(name)?);
    }
    p.surface = c.read_i32::<LE>().ok()?;
    let (mut w, mut h) = (width, height);
    let mut mips = 0usize;
    if version > 4 {
        for _ in 0..p.mip_maps {
            w /= 2;
            h /= 2;
            mips = mips.checked_add(w * h * pixel_bytes)?;
        }
    }
    let end = (c.position() as usize).checked_add(mips)?;
    (end <= rest.len()).then_some((p, end))
}

#[derive(Clone, Debug, Default)]
pub struct Rsb {
    pub filename: PathBuf,

    /// RSB version
    ///
    /// 0 - 1: games released before Ghost Recon: Rainbow Six and Rogue Spear
    /// 0 - 9: Ghost Recon and Sum of All Fears
    /// 9 - 11: Rainbow Six Lockdown
    pub version: u32,

    /// Texture width
    pub width: u32,

    /// Texture height
    pub height: u32,

    /// Additional 8-bit texture copy and palette. Only when `version == 0`.
    pub palette: Option<u32>,

    /// 8-bit palette of size 256 elements
    pub palette_colors: Option<Vec<PaletteColor>>,

    /// The bits per RGBA for pixel data. See `masked_pixels` as an example
    /// of how this is field is used.
    // TODO: remove this? and convert `masked_pixels` to its resolved form?
    // TODO: same applies when only `pixels` and BGRA order
    pub bitmask: BitMask,

    /// Pixel data of size `width * height`
    pub pixels: Vec<Pixel>,

    /// `width * height` of image data when `version == 0` and `palette == 1`.
    /// The `bitmask` must be used to extract the RGBA data.
    pub masked_pixels: Option<Vec<MaskedPixel>>,

    /// The drawing properties after the pixels of a later-engine picture (version 3 and up), if the file has them
    pub props: Option<TexProps>,
}

impl Rsb {
    /// The `width * height` dimensions of this RSB
    pub fn size(&self) -> usize {
        (self.width * self.height) as _
    }

    /// The image as `width * height` RGBA8 pixels, top row first. Empty if a
    /// palette is missing.
    pub fn to_rgba8(&self) -> Vec<u8> {
        rsb_to_rgba8(self)
    }

    /// As `to_rgba8`, but a palette's fourth byte is no alpha (the files leave it 0 or flags such as
    /// 129 and 191): every colour is solid. A picture with no palette is as `to_rgba8`.
    pub fn to_rgba8_palette_solid(&self) -> Vec<u8> {
        let mut solid = self.clone();
        if let Some(colours) = solid.palette_colors.as_mut() {
            for c in colours {
                c.a = 255;
            }
        }
        solid.to_rgba8()
    }

    /// As `to_rgba8_keyed`, but a palette's fourth byte is no alpha (the game's pictures leave it 0,
    /// or anything), so every colour but the key is solid: for a picture drawn flat on the screen,
    /// and for a level's face
    pub fn to_rgba8_keyed_solid(&self, key: [u8; 3]) -> Vec<u8> {
        let mut solid = self.clone();
        if let Some(colours) = solid.palette_colors.as_mut() {
            for c in colours {
                c.a = 255;
            }
        }
        solid.to_rgba8_keyed(key)
    }

    /// As `to_rgba8`, with the pixels of the `key` color (8-bit RGB) clear. As in the original,
    /// the key is cut to the texture's bits per channel (184 160 104 is 0xBD0D in 5/6/5) and
    /// matched exactly. A clear pixel takes the average color of the solid ones around it, so
    /// that filtering does not fringe the edges with the key.
    pub fn to_rgba8_keyed(&self, key: [u8; 3]) -> Vec<u8> {
        let mut out = self.to_rgba8();
        if out.is_empty() {
            return out;
        }
        let bm = &self.bitmask;
        let cut = |k: u8, bits: u32| if (1..=8).contains(&bits) { Some(u32::from(k) >> (8 - bits)) } else { None };
        let clear: Vec<bool> = match &self.palette_colors {
            Some(colors) => self.pixels.iter().map(|px| match px {
                Pixel::PaletteColorIndex(i) => colors.get(*i as usize).is_some_and(|c| [c.r, c.g, c.b] == key),
                _ => false,
            }).collect(),
            None => self.pixels.iter().map(|px| {
                px.r(bm) == cut(key[0], bm.r) && px.g(bm) == cut(key[1], bm.g) && px.b(bm) == cut(key[2], bm.b)
            }).collect(),
        };
        let (w, h) = (self.width as usize, self.height as usize);
        let solid = out.clone();
        for (i, _) in clear.iter().enumerate().filter(|(_, c)| **c) {
            let (x, y) = (i % w, i / w);
            let mut sum = [0u32; 3];
            let mut n = 0;
            // Textures tile, so the neighbors wrap round the edges
            for (dx, dy) in [(w - 1, h - 1), (0, h - 1), (1, h - 1), (w - 1, 0), (1, 0), (w - 1, 1), (0, 1), (1, 1)] {
                let j = (y + dy) % h * w + (x + dx) % w;
                if !clear[j] {
                    for c in 0..3 {
                        sum[c] += u32::from(solid[j * 4 + c]);
                    }
                    n += 1;
                }
            }
            if n > 0 {
                for c in 0..3 {
                    out[i * 4 + c] = (sum[c] / n) as u8;
                }
            }
            out[i * 4 + 3] = 0;
        }
        out
    }
}

fn rsb_to_rgba8(tex: &Rsb) -> Vec<u8> {
    let size = tex.size();
    let mut out = Vec::with_capacity(size * 4);

    if tex.palette_colors.is_some() {
        // Expect palette indices in tex.pixels
        if let Some(colors) = &tex.palette_colors {
            for px in &tex.pixels {
                let idx = match px {
                    Pixel::PaletteColorIndex(i) => *i as usize,
                    _ => 0,
                };
                let c = colors.get(idx).cloned().unwrap_or(PaletteColor { r: 0, g: 0, b: 0, a: 255 });
                out.push(c.r);
                out.push(c.g);
                out.push(c.b);
                out.push(c.a);
            }
        }
        return out;
    }

    // Non-paletted: expand using bitmask
    let bm = &tex.bitmask;
    let rbits = bm.r.max(1);
    let gbits = bm.g.max(1);
    let bbits = bm.b.max(1);
    let abits = bm.a; // alpha may be 0

    for px in &tex.pixels {
        let r = px.r(bm).unwrap_or(0);
        let g = px.g(bm).unwrap_or(0);
        let b = px.b(bm).unwrap_or(0);
        let a = px.a(bm).unwrap_or_else(|| if abits == 0 { 255 } else { 0 });

        out.push(scale_to_u8(r, rbits));
        out.push(scale_to_u8(g, gbits));
        out.push(scale_to_u8(b, bbits));
        // If alpha channel not present, a is already 255
        out.push(if abits == 0 { a as u8 } else { scale_to_u8(a, abits) });
    }

    out
}

fn scale_to_u8(v: u32, bits: u32) -> u8 {
    if bits == 0 {
        return 255;
    }
    let max = (1u32 << bits) - 1;
    (((v * 255) + (max / 2)) / max) as u8
}


impl std::fmt::Display for Rsb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {{\n", self.filename.display())?;
        write!(f, "  version: {}\n", self.version)?;
        if let Some(palette) = &self.palette {
            write!(f, "  palette: {palette}\n")?;
        }
        write!(f, "  size: ({}, {})\n", self.height, self.width)?;
        if let Some(colors) = &self.palette_colors {
            write!(f, "  palette color count: {}\n", colors.len())?;
        }
        write!(f, "  RGBA bits: {}/{}/{}/{}\n",
            self.bitmask.r, self.bitmask.g, self.bitmask.b, self.bitmask.a)?;
        write!(f, "  pixels: {}\n", self.pixels.len())?;
        if let Some(masked) = &self.masked_pixels {
            write!(f, "  masked pixel count: {}\n", masked.len())?;
        }
        write!(f, "}}")
    }
}

/// The color depth bitmask. Use this to figure out the bit sizes of the RGBA
/// channels in pixel data.
#[derive(Clone, Debug, Default)]
pub struct BitMask {
    // TODO yank pub
    pub r: u32,
    pub g: u32,
    pub b: u32,
    pub a: u32,
}

impl BitMask {
    fn try_new(buf: &mut Cursor<Vec<u8>>) -> anyhow::Result<Self> {
        Ok(Self {
            r: buf.read_u32::<LE>()?,
            g: buf.read_u32::<LE>()?,
            b: buf.read_u32::<LE>()?,
            a: buf.read_u32::<LE>()?,
        })
    }

    /// ARGB order is used for pixel data when `bitmask` channel depths sum to
    /// exactly 32-bit; otherwise, BGRA is expected.
    pub fn is_argb(&self) -> bool {
        // TODO(simplify) no RSB assets in Rogue Spear have 32-bit depth
        self.bits() == 32
    }

    /// The bit-depth of this mask
    pub fn bits(&self) -> u32 {
        self.r + self.g + self.b + self.a
    }
}

#[derive(Clone, Debug)]
pub struct PaletteColor {
    pub b: u8,
    pub g: u8,
    pub r: u8,
    pub a: u8,
}

impl PaletteColor {
    fn new(b: u8, g: u8, r: u8, a: u8) -> Self {
        Self { b, g, r, a }
    }
}

#[derive(Clone, Debug)]
pub enum Pixel {
    /// When `version` is 0 and `palette` is 1
    PaletteColorIndex(u8),

    /// Alpha, red, blue and green. When `bitmask` channels sum to 32 bits.
    /// Use `bitmask` fields to know how many bits each channel is.
    Argb(u32),

    /// Blue, green, red and alpha. Use `bitmask` fields to know how many bits
    /// each channel is.
    Bgra(u32),
}

// TODO(simplify?): unify pixel layout
impl Pixel {
    pub fn r(&self, bitmask: &BitMask) -> Option<u32> {
        match *self {
            Self::PaletteColorIndex(_) => unimplemented!("not implemented"),
            Self::Argb(bits) => {
                Self::masked(bits, bitmask.r, bitmask.a)
            }
            Self::Bgra(bits) => {
                Self::masked(bits, bitmask.r, bitmask.b + bitmask.g)
            }
        }
    }

    pub fn g(&self, bitmask: &BitMask) -> Option<u32> {
        match *self {
            Self::PaletteColorIndex(_) => unimplemented!("not implemented"),
            Self::Argb(bits) => {
                Self::masked(bits, bitmask.g, bitmask.a + bitmask.r)
            }
            Self::Bgra(bits) => {
                Self::masked(bits, bitmask.g, bitmask.b)
            }
        }
    }

    pub fn b(&self, bitmask: &BitMask) -> Option<u32> {
        match *self {
            Self::PaletteColorIndex(_) => unimplemented!("not implemented"),
            Self::Argb(bits) => {
                Self::masked(bits, bitmask.b, bitmask.a + bitmask.r + bitmask.g)
            }
            Self::Bgra(bits) => {
                Self::masked(bits, bitmask.b, 0)
            }
        }
    }

    pub fn a(&self, bitmask: &BitMask) -> Option<u32> {
        match *self {
            Self::PaletteColorIndex(_) => unimplemented!("not implemented"),
            Self::Argb(bits) => {
                Self::masked(bits, bitmask.a, 0)
            }
            Self::Bgra(bits) => {
                Self::masked(bits, bitmask.a, bitmask.b + bitmask.g + bitmask.r)
            }
        }
    }

    // TODO: make this generic and replace `MaskedPixel::masked`
    fn masked(value: u32, channel: u32, shift: u32) -> Option<u32> {
        if channel > 0 {
            let mask = ((1u32 << channel) - 1) << shift;
            Some((value & mask) >> shift)
        } else {
            None
        }
    }
}

/// Only used when `version == 0` and `palette == 1`. This represents 16-bit
/// pixel data where `BitMask` controls the Red, Blue, Green and Alpha layout.
///
/// Example:
/// `BitMask { r: 5, g: 6, b: 5, a: 0 }` means the `MaskedPixel` data contains
/// red (5 bits), green (6 bits), blue (5 bits) and no alpha bits.
#[derive(Clone, Debug)]
pub struct MaskedPixel(u16);

impl MaskedPixel {
    pub fn r(&self, bitmask: &BitMask) -> Option<u16> {
        self.masked(bitmask.r, 0)
    }

    pub fn g(&self, bitmask: &BitMask) -> Option<u16> {
        self.masked(bitmask.g, bitmask.r)
    }

    pub fn b(&self, bitmask: &BitMask) -> Option<u16> {
        self.masked(bitmask.b, bitmask.g + bitmask.r)
    }

    pub fn a(&self, bitmask: &BitMask) -> Option<u16> {
        self.masked(bitmask.a, bitmask.b + bitmask.g + bitmask.r)
    }

    fn masked(&self, channel: u32, shift: u32) -> Option<u16> {
        if channel > 0 {
            let mask = ((1u16 << channel) - 1) << shift;
            Some((self.0 & mask) >> shift)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn masked_pixel_16bit_extracts_correctly_with_bitmask() {
        // Sample pixel data from 'data/texture/sky_night_rainy_BK.rsb'
        let data = vec![
            0x46, 0x29,
            0x66, 0x29,
            0x45, 0x21,
            0x25, 0x21,
            0x05, 0x21,
        ];

        // Construct a 16-bit bitmask for the pixel data
        let bitmask = BitMask { r: 5, g: 6, b: 5, a: 0 };
        assert_eq!(bitmask.bits(), 16, "this test must use 16-bit pixel depth");
        assert!(!bitmask.is_argb(), "channel data is not 32-bit ARGB");

        // Treat the data as 16-bit chunks
        let size = data.len() / 2;
        let mut buf = Cursor::new(data);

        // Read in the 16-bit pixel data
        let masked_pixels = (0..size)
            .into_iter()
            .map(|_| buf.read_u16::<LE>().unwrap().into())
            .map(MaskedPixel)
            .collect::<Vec<_>>();


        // 0x46, 0x29
        assert_eq!(masked_pixels[0].r(&bitmask), Some(6));
        assert_eq!(masked_pixels[0].g(&bitmask), Some(10));
        assert_eq!(masked_pixels[0].b(&bitmask), Some(5));
        assert_eq!(masked_pixels[0].a(&bitmask), None);

        // 0x66, 0x29
        assert_eq!(masked_pixels[1].r(&bitmask), Some(6));
        assert_eq!(masked_pixels[1].g(&bitmask), Some(11));
        assert_eq!(masked_pixels[1].b(&bitmask), Some(5));
        assert_eq!(masked_pixels[1].a(&bitmask), None);

        // 0x45, 0x21
        assert_eq!(masked_pixels[2].r(&bitmask), Some(5));
        assert_eq!(masked_pixels[2].g(&bitmask), Some(10));
        assert_eq!(masked_pixels[2].b(&bitmask), Some(4));
        assert_eq!(masked_pixels[2].a(&bitmask), None);

        // 0x25, 0x21
        assert_eq!(masked_pixels[3].r(&bitmask), Some(5));
        assert_eq!(masked_pixels[3].g(&bitmask), Some(9));
        assert_eq!(masked_pixels[3].b(&bitmask), Some(4));
        assert_eq!(masked_pixels[3].a(&bitmask), None);

        // 0x05, 0x21,
        assert_eq!(masked_pixels[4].r(&bitmask), Some(5));
        assert_eq!(masked_pixels[4].g(&bitmask), Some(8));
        assert_eq!(masked_pixels[4].b(&bitmask), Some(4));
        assert_eq!(masked_pixels[4].a(&bitmask), None);

        // None of the Rogue Spear game files have version=1, palette=0, and
        // a nonzero alpha channel.
    }

    #[test]
    fn pixel_bgra_extracts_correctly_with_bitmask() {
        // Sample pixel data from 'data/texture/rsw_mp5k.rsb'
        let data = vec![
            0x08, 0x42,
            0x62, 0x10,
            0xa3, 0x10,
            0x04, 0x21,
        ];

        // Construct a 16-bit bitmask for the pixel data
        let bitmask = BitMask { r: 5, g: 6, b: 5, a: 0 };
        assert_eq!(bitmask.bits(), 16, "this test must use 16-bit pixel depth");
        assert!(!bitmask.is_argb(), "channel data is not 32-bit ARGB");

        // Treat the data as 16-bit chunks
        let size = data.len() / 2;
        let mut buf = Cursor::new(data);

        // Read in the 16-bit pixel data
        let pixels = (0..size)
            .into_iter()
            .map(|_| buf.read_u16::<LE>().unwrap().into())
            .map(Pixel::Bgra)
            .collect::<Vec<_>>();

        // 0x08, 0x42
        assert_eq!(pixels[0].b(&bitmask), Some(8));
        assert_eq!(pixels[0].g(&bitmask), Some(16));
        assert_eq!(pixels[0].r(&bitmask), Some(8));
        assert_eq!(pixels[0].a(&bitmask), None);

        // 0x62, 0x10
        assert_eq!(pixels[1].b(&bitmask), Some(2));
        assert_eq!(pixels[1].g(&bitmask), Some(3));
        assert_eq!(pixels[1].r(&bitmask), Some(2));
        assert_eq!(pixels[1].a(&bitmask), None);

        // 0xa3, 0x10
        assert_eq!(pixels[2].b(&bitmask), Some(3));
        assert_eq!(pixels[2].g(&bitmask), Some(5));
        assert_eq!(pixels[2].r(&bitmask), Some(2));
        assert_eq!(pixels[2].a(&bitmask), None);

        // 0xa3, 0x10
        assert_eq!(pixels[3].b(&bitmask), Some(4));
        assert_eq!(pixels[3].g(&bitmask), Some(8));
        assert_eq!(pixels[3].r(&bitmask), Some(4));
        assert_eq!(pixels[3].a(&bitmask), None);
    }

    // A palette picture (the member page's small faces are) is solid on the screen whatever its
    // palette's fourth bytes hold, but for the key colour
    #[test]
    fn a_palette_picture_on_the_screen_is_solid_but_for_its_key() {
        let tex = Rsb {
            version: 0, width: 3, height: 1, palette: Some(1),
            palette_colors: Some(vec![PaletteColor::new(128, 0, 248, 0), PaletteColor::new(10, 20, 30, 0), PaletteColor::new(1, 2, 3, 205)]),
            pixels: vec![Pixel::PaletteColorIndex(0), Pixel::PaletteColorIndex(1), Pixel::PaletteColorIndex(2)],
            ..Rsb::default()
        };
        let rgba = tex.to_rgba8_keyed_solid([248, 0, 128]);
        assert_eq!(rgba.chunks(4).map(|p| p[3]).collect::<Vec<_>>(), vec![0, 255, 255]);
        assert_eq!(&rgba[4..7], &[30, 20, 10]);
    }

    #[test]
    fn a_palette_frame_is_solid_whatever_its_fourth_bytes_hold() {
        let tex = Rsb {
            version: 0, width: 2, height: 1, palette: Some(1),
            palette_colors: Some(vec![PaletteColor::new(1, 2, 3, 0), PaletteColor::new(4, 5, 6, 129)]),
            pixels: vec![Pixel::PaletteColorIndex(0), Pixel::PaletteColorIndex(1)],
            ..Rsb::default()
        };
        assert_eq!(tex.to_rgba8().chunks(4).map(|p| p[3]).collect::<Vec<_>>(), vec![0, 129]);
        assert_eq!(tex.to_rgba8_palette_solid().chunks(4).map(|p| p[3]).collect::<Vec<_>>(), vec![255, 255]);
    }

    // rm06's railing (cha_rail_01, keyed 184 160 104 in Rommel.CXP) is about 60% panel color,
    // which the original shows as clear
    #[test]
    fn a_color_key_clears_the_railings_panels() {
        let Ok(tex) = read(Path::new("data/map/rm06/cha_rail_01.rsb")) else { return };
        let rgba = tex.to_rgba8_keyed([184, 160, 104]);
        assert_eq!(rgba.len(), tex.size() * 4);
        let clear = rgba.chunks(4).filter(|p| p[3] == 0).count() as f32 / tex.size() as f32;
        assert!((0.5..0.7).contains(&clear), "{:.0}% clear", clear * 100.0);
        // Any other color keys nothing out
        assert!(tex.to_rgba8_keyed([1, 2, 3]).chunks(4).all(|p| p[3] == 255));
    }

    /// A picture's bytes: version, size, `extra` bytes, bit mask, then the pixels
    fn picture(version: u32, w: u32, h: u32, extra: &[u8], mask: [u32; 4], pixels: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        for v in [version, w, h] {
            b.extend(v.to_le_bytes());
        }
        b.extend(extra);
        for v in mask {
            b.extend(v.to_le_bytes());
        }
        b.extend(pixels);
        b
    }

    #[test]
    fn a_version_8_picture_skips_seven_more_header_bytes_and_reads_three_byte_pixels() {
        let bytes = picture(8, 2, 1, &[0; 7], [8, 8, 8, 0], &[10, 20, 30, 40, 50, 60]);
        let (tex, unused) = parse(Path::new("t.rsb"), bytes).unwrap();
        assert_eq!((tex.width, tex.height, unused), (2, 1, 0));
        // Blue, green, red in the file's byte order; no alpha bits is solid
        assert_eq!(tex.to_rgba8(), vec![30, 20, 10, 255, 60, 50, 40, 255]);
    }

    #[test]
    fn a_four_byte_pixel_is_alpha_red_green_blue_in_the_files_byte_order() {
        let bytes = picture(6, 1, 1, &[], [8, 8, 8, 8], &[128, 1, 2, 3]);
        let (tex, unused) = parse(Path::new("t.rsb"), bytes).unwrap();
        assert_eq!(unused, 0);
        assert_eq!(tex.to_rgba8(), vec![1, 2, 3, 128]);
    }

    #[test]
    fn a_sixteen_bit_picture_of_a_later_version_reads_blue_from_the_low_bits() {
        let value: u16 = 1 | 2 << 4 | 3 << 8 | 15 << 12;
        let bytes = picture(5, 1, 1, &[], [4, 4, 4, 4], &value.to_le_bytes());
        let (tex, _) = parse(Path::new("t.rsb"), bytes).unwrap();
        assert_eq!(tex.to_rgba8(), vec![51, 34, 17, 255]);
    }

    #[test]
    fn a_compressed_picture_is_refused_by_name() {
        let mut extra = vec![0; 7];
        extra.extend(0i32.to_le_bytes());
        let mut bytes = picture(9, 4, 4, &extra, [5, 6, 5, 0], &[]);
        // The compression comes after the bit mask: 0 is DXT1
        bytes.extend(0i32.to_le_bytes());
        bytes.extend(0i32.to_le_bytes());
        let err = parse(Path::new("t.rsb"), bytes).unwrap_err().to_string();
        assert!(err.contains("DXT1"), "{err}");
    }

    #[test]
    fn every_picture_of_a_later_engine_game_decodes() {
        // A Ghost Recon or Sum of All Fears install, named by RR_LATER_GAME (skipped without one)
        let Some(root) = std::env::var_os("RR_LATER_GAME").map(PathBuf::from).filter(|d| d.is_dir()) else {
            eprintln!("SKIPPED: no RR_LATER_GAME install");
            return;
        };
        let mut files = Vec::new();
        let mut dirs = vec![root];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("rsb")) {
                    files.push(p);
                }
            }
        }
        assert!(files.len() > 100, "{} pictures", files.len());
        let mut bad = Vec::new();
        for f in &files {
            match parse(f, std::fs::read(f).unwrap()) {
                Ok((tex, _)) if tex.version == 0 && tex.palette == Some(1) => {}
                Ok((tex, _)) => {
                    if tex.to_rgba8().len() != tex.size() * 4 {
                        bad.push(format!("{}: short", f.display()));
                    }
                }
                Err(e) if e.to_string().contains("DXT") => {}
                Err(e) => bad.push(format!("{}: {e:#}", f.display())),
            }
        }
        assert!(bad.is_empty(), "{} of {} fail: {:?}", bad.len(), files.len(), &bad[..bad.len().min(10)]);
    }

    /// The 66 bytes after the pixels of a wire-glass picture: no surface channels, blending on, compression flag
    /// set, game properties 4, source blend 2, destination blend 3, no mip maps, surface type 21
    fn glass_tail() -> Vec<u8> {
        let hex = "00000000 0100000000000100 04000000 02000000 03000000 00000000 00 000000000000000000000000 000000000000000000000000 00000000 00000000 00 15000000";
        hex.split_whitespace().flat_map(|w| (0..w.len() / 2).map(move |i| u8::from_str_radix(&w[i * 2..i * 2 + 2], 16).unwrap())).collect()
    }

    #[test]
    fn the_properties_after_the_pixels_of_a_blended_picture_are_read() {
        let mut bytes = picture(8, 1, 1, &[0; 7], [4, 4, 4, 4], &[0x34, 0x12]);
        bytes.extend(glass_tail());
        let (tex, unused) = parse(Path::new("t.rsb"), bytes).unwrap();
        assert_eq!(unused, 0);
        let p = tex.props.expect("properties");
        assert!(p.alpha_blend && !p.alpha_test && p.compression);
        assert_eq!((p.game_properties, p.source_blend, p.destination_blend), (4, 2, 3));
        assert_eq!((p.compare, p.reference, p.mip_maps, p.surface), (0, 0, 0, 21));
    }

    #[test]
    fn a_version_7_picture_has_seven_flags_and_an_alpha_tested_one_keeps_its_reference() {
        // Version 7: surface channel count, 7 flags (test on), game properties, blend 2/3, compare 6, reference 128
        let mut tail = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];
        tail.extend([0, 0, 0, 0]);
        tail.extend([2, 0, 0, 0, 3, 0, 0, 0, 6, 0, 0, 0, 128]);
        tail.extend([0u8; 12 + 12 + 4 + 4 + 1]);
        tail.extend((-1i32).to_le_bytes());
        let mut bytes = picture(7, 1, 1, &[], [4, 4, 4, 4], &[0, 0]);
        bytes.extend(tail);
        let (tex, unused) = parse(Path::new("t.rsb"), bytes).unwrap();
        let p = tex.props.expect("properties");
        assert!(p.alpha_test && !p.alpha_blend);
        assert_eq!((p.compare, p.reference, p.surface), (6, 128, -1));
        assert_eq!(unused, 0);
    }

    #[test]
    fn a_picture_with_no_properties_after_its_pixels_has_none() {
        let (tex, _) = parse(Path::new("t.rsb"), picture(8, 1, 1, &[0; 7], [4, 4, 4, 4], &[0, 0])).unwrap();
        assert!(tex.props.is_none());
    }

    /// Whether the bytes after a picture's pixels start like a properties block: the flag bytes, after the
    /// surface-channel count of versions 6 to 9, are all 0 or 1
    fn flags_are_flags(version: u32, tail: &[u8]) -> bool {
        let skip = if (6..=9).contains(&version) { 4 } else { 0 };
        tail.iter().skip(skip).take(7).all(|&b| b <= 1)
    }

    /// Whether the bytes start with 8 characters of ASCII text in two-byte (little-endian wide) characters
    fn starts_with_wide_text(tail: &[u8]) -> bool {
        tail.len() >= 16 && tail[..16].chunks(2).all(|c| (0x20..0x7f).contains(&c[0]) && c[1] == 0)
    }

    #[test]
    fn every_later_engine_picture_has_its_properties_read_to_the_last_byte() {
        let Some(root) = std::env::var_os("RR_LATER_GAME").map(PathBuf::from).filter(|d| d.is_dir()) else {
            eprintln!("SKIPPED: no RR_LATER_GAME install");
            return;
        };
        let mut dirs = vec![root];
        let (mut seen, mut bad, mut no_block, mut leftovers) = (0, Vec::new(), 0, 0);
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("rsb")) {
                    seen += 1;
                    let bytes = std::fs::read(&p).unwrap();
                    match parse(&p, bytes.clone()) {
                        // Versions 0 and 1 have none; version 2 ends in 46 bytes of zeros
                        Ok((t, 0)) if t.version > 2 && t.props.is_some() => {}
                        Ok((t, _)) if t.version <= 2 => {}
                        // A valid block followed by an editor's leftover: text in two-byte characters, then junk
                        Ok((t, u)) if t.props.is_some() && starts_with_wide_text(&bytes[bytes.len() - u..]) => leftovers += 1,
                        // Some modder-saved pictures end in about 65 bytes that are not a block at all (the flag
                        // bytes hold values above 1): no properties, the picture is drawn plain
                        Ok((t, u)) if t.props.is_none() && !flags_are_flags(t.version, &bytes[bytes.len() - u..]) => no_block += 1,
                        Ok((t, u)) => bad.push(format!("{}: v{} {u} unused, props {}", p.display(), t.version, t.props.is_some())),
                        Err(e) => bad.push(format!("{}: {e:#}", p.display())),
                    }
                }
            }
        }
        eprintln!("pictures {seen}, {no_block} end in bytes that are no properties block, {leftovers} in text after one");
        assert!(seen >= 2000, "{seen} pictures");
        assert!(bad.is_empty(), "{} fail: {:?}", bad.len(), &bad[..bad.len().min(8)]);
    }
}
