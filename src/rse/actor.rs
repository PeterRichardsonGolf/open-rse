use super::fields::{require_root, xml_fields};
use super::xml::{self, Element};

xml_fields! {
    pub struct Actor {
        VersionNumber: f32,
        ArmorLevel: i32,
        ActorName: String,
        ClassName: String,
        ModelFace: String,
        BlinkFaceName: String,
        ModelName: String,
        LOD2: String,
        LOD3: String,
        Weapon: i32,
        Stamina: i32,
        Stealth: i32,
        Leadership: i32,
        HeadAttachmentNormalLOD: String,
        NeckAttachmentNormalLOD: String,
        LowSpineAttachmentNormalLOD: String,
        HeadAttachmentJungleLOD: String,
        NeckAttachmentJungleLOD: String,
        LowSpineAttachmentJungleLOD: String,
        HeadAttachment: String,
        NeckAttachment: String,
        SpineLowAttachment: String,
        ScaleX: f32,
        ScaleY: f32,
        ScaleZ: f32,
        FolderName: String,
        ActionFaceName: String,
        ShellFaceName: String,
        KitPath: String,
        DoPhysicsHead: i32,
        DesertModelFace: String,
        DesertBlinkFace: String,
        JungleModelFace: String,
        JungleBlinkFace: String,
        DesertLOD1: String,
        DesertLOD2: String,
        DesertLOD3: String,
        JungleLOD1: String,
        JungleLOD2: String,
        JungleLOD3: String,
        Female: i32,
        VoiceType: i32,
    }
}

pub fn parse(text: &str) -> Result<Actor, String> {
    let root = xml::parse(text)?;
    require_root(&root, "ActorFile")?;
    Actor::from_element(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rse::xml::for_game_files;

    #[test]
    fn reads_actor_fields_and_keeps_repeated_tags() {
        let actor = parse(r"<ActorFile><ActorName>Sample actor</ActorName><ArmorLevel>2</ArmorLevel><LOD2>lod.chr</LOD2><KitPath>kits\team</KitPath><ScaleX>1</ScaleX><ScaleX>2</ScaleX><Extra/></ActorFile>").unwrap();
        assert_eq!(actor.ArmorLevel, Some(2));
        assert_eq!(actor.LOD2.as_deref(), Some("lod.chr"));
        assert_eq!(actor.KitPath.as_deref(), Some(r"kits\team"));
        assert_eq!(actor.ScaleX, Some(1.0));
        assert_eq!(actor.raw.children_named("ScaleX").count(), 2);
        assert!(actor.raw.child("Extra").is_some());
    }

    #[test]
    fn shipped_files() {
        for_game_files(
            ".atr",
            |name| name.ends_with(".atr"),
            |bytes| parse(std::str::from_utf8(bytes).map_err(|error| error.to_string())?).map(drop),
        );
    }
}
