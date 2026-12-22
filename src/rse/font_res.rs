use std::mem::size_of;

use super::binary::Reader;

const FONT_HEADER_WORDS: usize = 14;
const GLYPHS_PER_FONT: usize = 224;
const FONT_REFERENCE_BYTES: usize = 25;
const GLYPH_BYTES: usize = size_of::<[u8; 2]>() + size_of::<[u16; 4]>();
const FONT_MIN_BYTES: usize =
    size_of::<u32>() + size_of::<[u32; FONT_HEADER_WORDS]>() + GLYPHS_PER_FONT * GLYPH_BYTES;

#[derive(Debug, PartialEq, Eq)]
pub struct FontResource<'a> {
    pub header: Option<&'a [u8]>,
    pub texture: &'a str,
    pub fonts: Vec<Font<'a>>,
    pub references: Vec<FontReference<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Font<'a> {
    pub name: &'a str,
    pub raw_header: [u32; FONT_HEADER_WORDS],
    pub glyphs: Vec<Glyph>,
}

impl Font<'_> {
    pub fn glyph(&self, code: u8) -> Option<&Glyph> {
        let index = code.checked_sub(32)?;
        self.glyphs.get(usize::from(index))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Glyph {
    pub raw_prefix: u8,
    pub width: u8,
    pub atlas_bounds: [u16; 4],
}

#[derive(Debug, PartialEq, Eq)]
pub struct FontReference<'a> {
    pub name: &'a str,
    pub raw_bytes: [u8; FONT_REFERENCE_BYTES],
}

pub fn parse(bytes: &[u8]) -> Result<FontResource<'_>, String> {
    let mut input = Reader::new(bytes);
    let header = input.ike_header()?;
    let texture = input.counted_str()?;
    let fonts = input.list(FONT_MIN_BYTES, |input| {
        let name = input.counted_str()?;
        let raw_header = input.words()?;
        let glyphs = (0..GLYPHS_PER_FONT)
            .map(|_| {
                Ok(Glyph {
                    raw_prefix: input.u8()?,
                    width: input.u8()?,
                    atlas_bounds: [
                        u16::from_le_bytes(input.array()?),
                        u16::from_le_bytes(input.array()?),
                        u16::from_le_bytes(input.array()?),
                        u16::from_le_bytes(input.array()?),
                    ],
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Font {
            name,
            raw_header,
            glyphs,
        })
    })?;
    let references = input.list(size_of::<u32>() + FONT_REFERENCE_BYTES, |input| {
        Ok(FontReference {
            name: input.counted_str()?,
            raw_bytes: input.array()?,
        })
    })?;
    input.finish()?;
    Ok(FontResource {
        header,
        texture,
        fonts,
        references,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rse::xml::for_game_files;

    #[test]
    fn reads_glyphs_and_optional_header() {
        let mut payload = b"\x05\0\0\0t.rsb\x01\0\0\0\x01\0\0\0f".to_vec();
        payload.extend([0; 56]);
        payload.extend([7, 6, 1, 0, 2, 0, 7, 0, 18, 0]);
        payload.extend([0; 2230]);
        payload.extend(b"\x01\0\0\0\x01\0\0\0f");
        payload.extend([0; 24]);
        payload.push(0xaa);
        let resource = parse(&payload).unwrap();
        assert_eq!(resource.header, None);
        assert_eq!(resource.fonts[0].glyphs.len(), 224);
        assert_eq!(resource.fonts[0].glyph(b' ').unwrap().width, 6);
        assert!(resource.fonts[0].glyph(31).is_none());
        assert_eq!(resource.fonts[0].glyphs[0].atlas_bounds, [1, 2, 7, 18]);
        assert_eq!(resource.references[0].name, "f");
        assert_eq!(resource.references[0].raw_bytes[24], 0xaa);

        let mut wrapped = b"\x04\0\0\0ike\0\x22\x7d\x31\x01".to_vec();
        wrapped.extend_from_slice(&payload);
        assert!(parse(&wrapped).unwrap().header.is_some());
        wrapped.pop();
        assert!(parse(&wrapped).is_err());
    }

    #[test]
    fn shipped_files() {
        for_game_files(
            "font.res",
            |name| name == "font.res",
            |bytes| {
                let resource = parse(bytes)?;
                assert!(resource.fonts.iter().any(|font| font.name == "default"));
                assert!(resource.fonts.iter().any(|font| font.name == "large"));
                let glyphs: usize = resource.fonts.iter().map(|font| font.glyphs.len()).sum();
                println!(
                    "font.res: {} font tables, {glyphs} glyphs",
                    resource.fonts.len()
                );
                Ok(())
            },
        );
    }
}
