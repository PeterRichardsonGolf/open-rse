use super::fields::{require_root, xml_fields};
use super::xml::{self, Element};

xml_fields! {
    pub struct Campaign {
        ExtraStatPoints: i32,
        @
        Mission: Vec<Mission> = missions,
    }
}

xml_fields! {
    pub struct Mission {
        Filename: String,
        @
        Hero: Vec<String> = heroes,
        IntelEntry: Vec<IntelEntry> = intel_entries,
    }
}

#[allow(non_snake_case)]
#[derive(Clone, Debug, PartialEq)]
pub struct IntelEntry {
    pub Bitmap: Option<String>,
    pub NameToken: Option<String>,
    pub DescriptionToken: Option<String>,
    pub raw: Element,
}

fn missions(root: &Element) -> Result<Vec<Mission>, String> {
    root.children_named("Mission")
        .cloned()
        .map(Mission::from_element)
        .collect()
}

fn heroes(mission: &Element) -> Result<Vec<String>, String> {
    Ok(mission
        .children_named("Hero")
        .map(|hero| hero.text.clone())
        .collect())
}

fn intel_entries(mission: &Element) -> Result<Vec<IntelEntry>, String> {
    Ok(mission
        .children_named("IntelEntry")
        .map(|entry| IntelEntry {
            Bitmap: entry.attr("Bitmap").map(str::to_owned),
            NameToken: entry.attr("NameToken").map(str::to_owned),
            DescriptionToken: entry.attr("DescriptionToken").map(str::to_owned),
            raw: entry.clone(),
        })
        .collect())
}

pub fn parse(text: &str) -> Result<Campaign, String> {
    let root = xml::parse(text)?;
    require_root(&root, "Campaign")?;
    Campaign::from_element(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rse::xml::for_game_files;

    #[test]
    fn reads_missions_in_order_with_heroes_and_intel() {
        let campaign = parse("<Campaign><ExtraStatPoints>5</ExtraStatPoints><Mission><Filename>z map.mis</Filename><Hero>unlock.atr</Hero><IntelEntry Bitmap='info.rsb' NameToken=INFO Extra=raw/></Mission><Mission><Filename>a.mis</Filename></Mission></Campaign>").unwrap();
        assert_eq!(campaign.ExtraStatPoints, Some(5));
        assert_eq!(campaign.Mission[0].Filename.as_deref(), Some("z map.mis"));
        assert_eq!(campaign.Mission[0].Hero, ["unlock.atr"]);
        assert_eq!(
            campaign.Mission[0].IntelEntry[0].Bitmap.as_deref(),
            Some("info.rsb")
        );
        assert_eq!(
            campaign.Mission[0].IntelEntry[0].raw.attr("Extra"),
            Some("raw")
        );
        assert_eq!(campaign.Mission[1].Filename.as_deref(), Some("a.mis"));
    }

    #[test]
    fn shipped_files() {
        for_game_files(
            "campaign.xml",
            |name| name == "campaign.xml",
            |bytes| parse(std::str::from_utf8(bytes).map_err(|error| error.to_string())?).map(drop),
        );
    }
}
