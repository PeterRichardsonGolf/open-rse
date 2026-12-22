use super::fields::{require_root, value, xml_fields};
use super::xml::{self, Element};

xml_fields! {
    pub struct Gun {
        VersionNumber: f32,
        ModelFileName: String,
        NameToken: String,
        DescriptionToken: String,
        Weight: f32,
        MagazineCapacity: i32,
        MagazineWeight: f32,
        MaxRange: f32,
        VelocityCoefficient0: f32,
        VelocityCoefficient1: f32,
        VelocityCoefficient2: f32,
        KillCoefficient1: f32,
        KillCoefficient2: f32,
        ReticuleTextureName: String,
        ReticulePipLeft: f32,
        ReticulePipTop: f32,
        ReticulePipRight: f32,
        ReticulePipBottom: f32,
        ReticuleBaseLeft: f32,
        ReticuleBaseTop: f32,
        ReticuleBaseRight: f32,
        ReticuleBaseBottom: f32,
        ReticulePipBaseOffset: f32,
        ReticulePipMaxOffset: f32,
        Recoil: f32,
        RunStandAccuracy: f32,
        RunCrouchAccuracy: f32,
        RunProneAccuracy: f32,
        WalkStandAccuracy: f32,
        WalkCrouchAccuracy: f32,
        WalkProneAccuracy: f32,
        ShuffleStandAccuracy: f32,
        ShuffleCrouchAccuracy: f32,
        ShuffleProneAccuracy: f32,
        StationaryStandAccuracy: f32,
        StationaryCrouchAccuracy: f32,
        StationaryProneAccuracy: f32,
        TurnBandVelocity1: f32,
        TurnBandMultiplier1: f32,
        TurnBandVelocity2: f32,
        TurnBandMultiplier2: f32,
        TurnBandVelocity3: f32,
        TurnBandMultiplier3: f32,
        TurnBandVelocity4: f32,
        TurnBandMultiplier4: f32,
        TurnBandVelocity5: f32,
        TurnBandMultiplier5: f32,
        StabilizationTime: f32,
        WeaponMotionType: i32,
        HasUnderbarrelWeapon: i32,
        Silenced: i32,
        ProjectileFileName: String,
        MuzzleFlashScale: f32,
        TracerFrequency: i32,
        ProjectileCount: i32,
        ProjectileSpread: f32,
        UnderbarrelWeaponName: String,
        ProneAccuracy: f32,
        CrouchAccuracy: f32,
        StandAccuracy: f32,
        ShuffleMultiplier: f32,
        WalkMultiplier: f32,
        RunMultiplier: f32,
        ForwardGrip: i32,
        @
        Selective: Vec<SelectiveOption> = selective,
        ZoomSettings: Vec<f32> = zoom_settings,
    }
}

#[allow(non_snake_case)]
#[derive(Clone, Debug, PartialEq)]
pub struct SelectiveOption {
    pub RateOfFire: Option<f32>,
    pub RoundsPerPull: Option<i32>,
    pub IsFullAuto: Option<i32>,
    pub StartSound: Option<String>,
    pub EndSound: Option<String>,
    pub raw: Element,
}

fn selective(root: &Element) -> Result<Vec<SelectiveOption>, String> {
    root.children_named("Selective")
        .flat_map(|list| list.children_named("SelectiveOption"))
        .map(|option| {
            Ok(SelectiveOption {
                RateOfFire: value(option.attr("RateOfFire"), "RateOfFire")?,
                RoundsPerPull: value(option.attr("RoundsPerPull"), "RoundsPerPull")?,
                IsFullAuto: value(option.attr("IsFullAuto"), "IsFullAuto")?,
                StartSound: option.attr("StartSound").map(str::to_owned),
                EndSound: option.attr("EndSound").map(str::to_owned),
                raw: option.clone(),
            })
        })
        .collect()
}

fn zoom_settings(root: &Element) -> Result<Vec<f32>, String> {
    root.children_named("ZoomSettings")
        .flat_map(|settings| settings.children_named("Zoom"))
        .map(|zoom| {
            zoom.text
                .parse()
                .map_err(|_| format!("Invalid Zoom: {:?}", zoom.text))
        })
        .collect()
}

pub fn parse(text: &str) -> Result<Gun, String> {
    let root = xml::parse(text)?;
    require_root(&root, "GunFile")?;
    Gun::from_element(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rse::xml::for_game_files;

    #[test]
    fn reads_selective_options_and_zoom_in_file_order() {
        let gun = parse("<GunFile><MagazineCapacity>30</MagazineCapacity><VelocityCoefficient1>-0.5</VelocityCoefficient1><ReticulePipLeft>111.5</ReticulePipLeft><Selective><SelectiveOption RateOfFire = 600 RoundsPerPull=1 StartSound='first.wav'/><SelectiveOption RateOfFire=750 IsFullAuto=1 Extra=other/></Selective><ZoomSettings><Zoom>1</Zoom><Zoom>2.5</Zoom></ZoomSettings><Extension/></GunFile>").unwrap();
        assert_eq!(gun.MagazineCapacity, Some(30));
        assert_eq!(gun.VelocityCoefficient1, Some(-0.5));
        assert_eq!(gun.ReticulePipLeft, Some(111.5));
        assert_eq!(gun.Selective[0].StartSound.as_deref(), Some("first.wav"));
        assert_eq!(gun.Selective[1].IsFullAuto, Some(1));
        assert_eq!(gun.Selective[1].raw.attr("Extra"), Some("other"));
        assert_eq!(gun.ZoomSettings, [1.0, 2.5]);
        assert!(gun.raw.child("Extension").is_some());
    }

    #[test]
    fn shipped_files() {
        for_game_files(
            ".gun",
            |name| name.ends_with(".gun"),
            |bytes| parse(std::str::from_utf8(bytes).map_err(|error| error.to_string())?).map(drop),
        );
    }
}
