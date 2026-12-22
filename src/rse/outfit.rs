use super::fields::{require_root, xml_fields};
use super::xml::{self, Element};

xml_fields! {
    pub struct Outfit {
        VersionNumber: f32,
        NameToken: String,
        DescriptionToken: String,
        @
        KitFileName: Vec<String> = kit_files,
    }
}

fn kit_files(root: &Element) -> Result<Vec<String>, String> {
    Ok(root
        .children_named("KitFileName")
        .map(|file| file.text.clone())
        .collect())
}

pub fn parse(text: &str) -> Result<Outfit, String> {
    let root = xml::parse(text)?;
    require_root(&root, "OutfitFile")?;
    Outfit::from_element(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rse::xml::for_game_files;

    #[test]
    fn keeps_kit_order_and_duplicates() {
        let outfit = parse("<OutfitFile><NameToken>outfit_test</NameToken><KitFileName>A.kit</KitFileName><KitFileName>B.kit</KitFileName><KitFileName>A.kit</KitFileName><Extra /></OutfitFile>").unwrap();
        assert_eq!(outfit.NameToken.as_deref(), Some("outfit_test"));
        assert_eq!(outfit.KitFileName, ["A.kit", "B.kit", "A.kit"]);
        assert!(outfit.raw.child("extra").is_some());
    }

    #[test]
    fn shipped_files() {
        for_game_files(
            ".off",
            |name| name.ends_with(".off"),
            |bytes| parse(std::str::from_utf8(bytes).map_err(|error| error.to_string())?).map(drop),
        );
    }
}
