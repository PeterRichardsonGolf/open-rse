use std::mem::size_of;

use super::binary::Reader;

#[derive(Debug, PartialEq, Eq)]
pub struct StringTable<'a> {
    pub groups: Vec<StringGroup<'a>>,
    pub raw_footer: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StringGroup<'a> {
    pub name: &'a str,
    pub raw_kind: u8,
    pub values: Vec<StringValue<'a>>,
    pub raw_footer: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StringValue<'a> {
    /// Original encoded text, without the two following bytes.
    pub bytes: &'a [u8],
    pub raw_suffix: [u8; 2],
}

impl StringValue<'_> {
    /// Display the single-byte text. The original bytes are also available.
    pub fn text_latin1(&self) -> String {
        self.bytes.iter().copied().map(char::from).collect()
    }
}

pub fn parse(bytes: &[u8]) -> Result<StringTable<'_>, String> {
    let mut input = Reader::new(bytes);
    let group_min_bytes = size_of::<[u32; 3]>() + size_of::<u8>();
    let value_min_bytes = size_of::<u32>() + size_of::<[u8; 2]>();
    let groups = input.list(group_min_bytes, |input| {
        Ok(StringGroup {
            name: input.counted_str()?,
            raw_kind: input.u8()?,
            values: input.list(value_min_bytes, |input| {
                Ok(StringValue {
                    bytes: input.counted_bytes()?,
                    raw_suffix: input.array()?,
                })
            })?,
            raw_footer: input.u32()?,
        })
    })?;
    let raw_footer = input.u32()?;
    input.finish()?;
    Ok(StringTable { groups, raw_footer })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rse::xml::for_game_files;

    #[test]
    fn reads_group_kinds_and_empty_values() {
        let bytes =
            b"\x01\0\0\0\x01\0\0\0g\x01\x02\0\0\0\x02\0\0\0H\xe9\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
        let table = parse(bytes).unwrap();
        assert_eq!(table.groups[0].name, "g");
        assert_eq!(table.groups[0].raw_kind, 1);
        assert_eq!(table.groups[0].values[0].bytes, b"H\xe9");
        assert_eq!(table.groups[0].values[0].text_latin1(), "Hé");
        assert_eq!(table.groups[0].values[1].bytes, b"");
        assert!(parse(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn shipped_files() {
        for_game_files(
            "STRINGS.RES",
            |name| name == "strings.res",
            |bytes| {
                let table = parse(bytes)?;
                assert!(!table.groups.is_empty());
                assert!(table.groups.iter().any(|group| group.name == "GameType0"));
                let values: usize = table.groups.iter().map(|group| group.values.len()).sum();
                println!(
                    "STRINGS.RES: {} groups, {values} values",
                    table.groups.len()
                );
                Ok(())
            },
        );
    }
}
