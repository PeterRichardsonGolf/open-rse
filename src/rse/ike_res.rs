use std::mem::size_of;

use super::binary::Reader;

#[derive(Debug)]
pub struct IkeResource<'a> {
    pub header: Option<&'a [u8]>,
    pub float_blocks: Vec<Vec<[f32; 4]>>,
    pub raw_word: u32,
    /// The root and the named layout records whose common prefix could be read.
    pub entries: Vec<MenuEntry<'a>>,
}

const RAW_LAYOUT_BYTES: usize = 18;

#[derive(Debug)]
pub struct MenuEntry<'a> {
    pub offset: usize,
    pub name: &'a str,
    pub raw_kind: u8,
    pub raw_words: [u32; 3],
    pub raw_index: i32,
    pub bounds: MenuBounds,
    pub raw_layout: [u8; RAW_LAYOUT_BYTES],
    pub texture: &'a str,
    pub texture_bounds: Vec<[f32; 4]>,
    pub raw_indices: Vec<u32>,
    pub raw_flags: [u8; 2],
    /// Bytes after the common prefix, up to the next identified record or end of file.
    pub raw_tail: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub struct MenuBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub fn parse(bytes: &[u8]) -> Result<IkeResource<'_>, String> {
    let mut input = Reader::new(bytes);
    let header = input.ike_header()?;
    let float_blocks = input.list(size_of::<u32>(), |input| {
        input.list(size_of::<[f32; 4]>(), Reader::f32_quad)
    })?;
    let raw_word = input.u32()?;
    let mut entry = read_entry(&mut input)?;
    if entry.name != "ROOT" {
        return Err(format!(
            "Expected ROOT at offset {}, found {:?}",
            entry.offset, entry.name
        ));
    }

    // Index complete common prefixes and retain the bytes between them.
    let mut entries = Vec::new();
    let mut tail = input.offset;
    while input.rest.len() >= ENTRY_MIN_SIZE {
        if possible_name(input.rest) {
            let mut candidate = input;
            if let Ok(next) = read_entry(&mut candidate) {
                entry.raw_tail = &bytes[tail..input.offset];
                entries.push(entry);
                entry = next;
                input = candidate;
                tail = input.offset;
                continue;
            }
        }
        input.take(1)?;
    }
    entry.raw_tail = &bytes[tail..];
    entries.push(entry);
    Ok(IkeResource {
        header,
        float_blocks,
        raw_word,
        entries,
    })
}

const NAME_LENGTH_OFFSET: usize = size_of::<u8>() + size_of::<[u32; 3]>();
const ENTRY_MIN_SIZE: usize = NAME_LENGTH_OFFSET
    + size_of::<u32>() // Name length
    + 1 // Name bytes
    + size_of::<[i32; 5]>() // Index and rectangle
    + RAW_LAYOUT_BYTES
    + size_of::<[u32; 3]>() // Texture length, bounds count and index count
    + size_of::<[u8; 2]>();

fn possible_name(bytes: &[u8]) -> bool {
    // The size and printable name precede payloads that have no measured length field.
    let Some((length, payload)) = bytes[NAME_LENGTH_OFFSET..].split_first_chunk() else {
        return false;
    };
    let length = u32::from_le_bytes(*length) as usize;
    payload.get(..length).is_some_and(|name| {
        !name.is_empty()
            && name
                .iter()
                .all(|byte| byte.is_ascii_graphic() || *byte == b' ')
    })
}

fn read_entry<'a>(input: &mut Reader<'a>) -> Result<MenuEntry<'a>, String> {
    let offset = input.offset;
    let raw_kind = input.u8()?;
    let raw_words = input.words()?;
    let name = input.counted_str()?;
    let raw_index = input.i32()?;
    let bounds = MenuBounds {
        x: input.i32()?,
        y: input.i32()?,
        width: input.i32()?,
        height: input.i32()?,
    };
    let raw_layout = input.array()?;
    let texture = input.counted_str()?;
    if !texture.is_empty()
        && !texture
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("rsb"))
    {
        return Err(format!("Invalid menu texture at offset {offset}"));
    }
    let texture_bounds = input.list(size_of::<[f32; 4]>(), Reader::f32_quad)?;
    if !texture_bounds
        .iter()
        .flatten()
        .all(|coordinate| coordinate.is_finite())
    {
        return Err(format!("Invalid menu texture bounds at offset {offset}"));
    }
    let raw_indices = input.list(size_of::<u32>(), Reader::u32)?;
    let raw_flags: [u8; 2] = input.array()?;
    if raw_flags.iter().any(|&flag| flag > 1) {
        return Err(format!("Invalid menu record flags at offset {offset}"));
    }
    Ok(MenuEntry {
        offset,
        raw_kind,
        raw_words,
        name,
        raw_index,
        bounds,
        raw_layout,
        texture,
        texture_bounds,
        raw_indices,
        raw_flags,
        raw_tail: &[],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rse::xml::for_game_files;

    fn entry(data: &mut Vec<u8>, name: &str, texture: &str) {
        data.push(0);
        for word in [146_u32, 0, 0, name.len() as u32] {
            data.extend(word.to_le_bytes());
        }
        data.extend(name.bytes());
        for word in [0_i32, 18, 20, 640, 480] {
            data.extend(word.to_le_bytes());
        }
        data.extend([0; 18]);
        data.extend((texture.len() as u32).to_le_bytes());
        data.extend(texture.bytes());
        data.extend(1_u32.to_le_bytes());
        for value in [0.0_f32, 0.0, 10.0, 20.0] {
            data.extend(value.to_le_bytes());
        }
        data.extend(0_u32.to_le_bytes());
        data.extend([0, 1]);
    }

    #[test]
    fn reads_named_layouts_and_preserves_unknown_bytes() {
        let mut data = Vec::new();
        data.extend(1_u32.to_le_bytes());
        data.extend(1_u32.to_le_bytes());
        data.extend([0; 16]);
        data.extend(19_u32.to_le_bytes());
        entry(&mut data, "ROOT", "");
        data.extend([0xff, 0x08, 0x42]);
        entry(&mut data, "MAIN", "main.rsb");
        data.extend([0xaa, 0x55]);

        let resource = parse(&data).unwrap();
        assert_eq!(resource.float_blocks, [vec![[0.0; 4]]]);
        assert_eq!(resource.raw_word, 19);
        assert_eq!(
            resource
                .entries
                .iter()
                .map(|entry| entry.name)
                .collect::<Vec<_>>(),
            ["ROOT", "MAIN"]
        );
        assert_eq!(resource.entries[0].raw_tail, [0xff, 0x08, 0x42]);
        assert_eq!(resource.entries[1].bounds.x, 18);
        assert_eq!(resource.entries[1].texture, "main.rsb");
        assert_eq!(resource.entries[1].texture_bounds, [[0.0, 0.0, 10.0, 20.0]]);
        assert_eq!(resource.entries[1].raw_tail, [0xaa, 0x55]);
        assert!(parse(&data[..data.len() / 4]).is_err());
    }

    #[test]
    fn shipped_files() {
        for_game_files(
            "IKE.RES",
            |name| name == "ike.res",
            |bytes| {
                let resource = parse(bytes)?;
                for name in ["ROOT", "MAIN", "CAMPAIGN", "TRAINING", "OPTIONS", "QUIT"] {
                    assert!(
                        resource.entries.iter().any(|entry| entry.name == name),
                        "missing {name}"
                    );
                }
                println!("IKE.RES: {} named layout records", resource.entries.len());
                Ok(())
            },
        );
    }
}
