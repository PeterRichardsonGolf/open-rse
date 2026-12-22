use super::fields::{require_root, xml_fields};
use super::xml::{self, Element};

xml_fields! {
    pub struct CombatModel {
        VersionNumber: f32,
        BallisticHeadFactor: f32,
        BallisticChestFactor: f32,
        BallisticArmoredChestFactor0: f32,
        BallisticArmoredChestFactor1: f32,
        BallisticArmoredChestFactor2: f32,
        BallisticArmoredChestFactor3: f32,
        BallisticAbdomenFactor: f32,
        BallisticUpperArmFactor: f32,
        BallisticLowerArmFactor: f32,
        BallisticUpperLegFactor: f32,
        BallisticLowerLegFactor: f32,
        ArcadeModeKillChanceFactor: f32,
        RecruitFriendlyKillChanceFactor: f32,
        RecruitFriendlySkillAdjustment: i32,
        RecruitEnemySkillAdjustment: i32,
        EliteFriendlySkillAdjustment: i32,
        EliteEnemySkillAdjustment: i32,
        RecruitEnemyDelayFactor: f32,
        VeteranEnemyDelayFactor: f32,
        EliteEnemyDelayFactor: f32,
        RecruitEnemyAimFactor: f32,
        EliteEnemyAimFactor: f32,
    }
}

pub fn parse(text: &str) -> Result<CombatModel, String> {
    let root = xml::parse(text)?;
    require_root(&root, "CombatModelFile")?;
    CombatModel::from_element(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rse::xml::for_game_files;

    #[test]
    fn reads_ballistics_and_keeps_extensions() {
        let model = parse("<CombatModelFile><BallisticHeadFactor>12.5</BallisticHeadFactor><RecruitEnemySkillAdjustment>-3</RecruitEnemySkillAdjustment><Extension Value=a/></CombatModelFile>").unwrap();
        assert_eq!(model.BallisticHeadFactor, Some(12.5));
        assert_eq!(model.RecruitEnemySkillAdjustment, Some(-3));
        assert_eq!(model.BallisticArmoredChestFactor2, None);
        assert_eq!(
            model.raw.child("Extension").unwrap().attr("Value"),
            Some("a")
        );
    }

    #[test]
    fn shipped_files() {
        for_game_files(
            "CmbtModl.xml",
            |name| name == "cmbtmodl.xml",
            |bytes| parse(std::str::from_utf8(bytes).map_err(|error| error.to_string())?).map(drop),
        );
    }
}
