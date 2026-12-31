//! The objects of a level with records of their own (a television, a lamp, a box, a bottle): where each stands, what
//! model it is, what it is to men and to rays, and what breaking it does. Read from the level here, whatever its
//! format, for `level::Level::map_objects`.

use crate::door::AnimType;
use crate::impact::Surface;
use crate::map::{self, DynamicObjectKind, Map};

type V3 = [f32; 3];
/// A column-major matrix, from a model's own space to the world
pub type Matrix = [f32; 16];

/// The shape a word of a record gives an object
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    Box,
    Cylinder,
    Polygon,
    /// Passed through
    #[default]
    None,
}

impl Shape {
    /// By the word for men and way finding
    pub fn of_2d(word: &str) -> Shape {
        match word {
            "box" => Shape::Box,
            "cylinder" => Shape::Cylinder,
            _ => Shape::None,
        }
    }

    /// By the word for rays
    pub fn of_3d(word: &str) -> Shape {
        match word {
            "polygon" => Shape::Polygon,
            _ => Shape::of_2d(word),
        }
    }
}

/// The class of a toughness word that names none of the four: it never breaks
pub const UNBREAKABLE: usize = 4;

/// The class of a record's word for how tough a thing is
pub fn toughness_class(word: &str) -> usize {
    ["light", "medium", "heavy", "extraheavy"].iter().position(|&w| w == word).unwrap_or(UNBREAKABLE)
}

/// What a bullet's mark, sparks and sound on an object go by: the surface and the class of the record's material
/// word; none for a word of no class
pub fn material_class(word: &str) -> Option<(Surface, u32)> {
    let word = word.to_ascii_lowercase();
    if word.ends_with("wood") {
        Some((Surface::Wood, 2))
    } else if word.ends_with("thinmetal") {
        Some((Surface::Metal, 0xb))
    } else if word.ends_with("thickmetal") {
        Some((Surface::Metal, 0xc))
    } else {
        None
    }
}

/// One object of a level
#[derive(Clone, Debug, Default)]
pub struct MapObject {
    pub name: String,
    /// The room its own name starts with
    pub room: Option<u32>,
    /// Its model and the one it breaks into, as places in `Level::drawn`'s objects
    pub model: Option<usize>,
    pub broken_model: Option<usize>,
    /// Where it stands
    pub at: Matrix,
    /// Where it stands broken: none when its record names no broken model
    pub broken_at: Option<Matrix>,
    /// What it is to men, and to rays
    pub walk: Shape,
    pub ray: Shape,
    /// The words of the record for how tough it is whole and broken, what it does when destroyed, and its material
    pub toughness: String,
    pub broken_toughness: String,
    pub effect: String,
    pub material: String,
    /// Its sounds, none where the record says "NONE": hit, destroyed, breaking, and its loop whole and broken
    pub hit_sound: Option<String>,
    pub destroyed_sound: Option<String>,
    pub broken_sound: Option<String>,
    pub loop_sound: Option<String>,
    pub broken_loop_sound: Option<String>,
    /// What starts when it breaks: each a name, a point and a direction, both in the world
    pub effects: Vec<(String, V3, V3)>,
    pub pieces: Vec<String>,
    pub piece_scale: (f32, f32),
}

/// `p` of a model standing at `m`, in the world
pub fn placed(m: &Matrix, p: V3) -> V3 {
    std::array::from_fn(|k| m[k] * p[0] + m[4 + k] * p[1] + m[8 + k] * p[2] + m[12 + k])
}

/// A record's matrix: its three rows are where the model's three axes go, the fourth where its origin does
fn matrix(tm: &map::TransformationMatrix) -> Matrix {
    let v = |v: &map::Vec3f, w: f32| [v.x, v.y, v.z, w];
    let columns = [v(&tm.x_axis, 0.0), v(&tm.y_axis, 0.0), v(&tm.z_axis, 0.0), v(&tm.position, 1.0)];
    std::array::from_fn(|k| columns[k / 4][k % 4])
}

fn length(v: &[f32]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// The place and turn of `broken` with the sizes of `whole` along the model's axes: the broken record's own sizes
/// are not used
fn broken_matrix(whole: &Matrix, broken: &Matrix) -> Matrix {
    let mut out = *broken;
    for axis in 0..3 {
        let (column, size) = (&broken[axis * 4..axis * 4 + 3], length(&whole[axis * 4..axis * 4 + 3]));
        let own = length(column);
        if own > 0.0 {
            for k in 0..3 {
                out[axis * 4 + k] = column[k] / own * size;
            }
        }
    }
    out
}

fn sound(word: &str) -> Option<String> {
    (!word.is_empty() && !word.eq_ignore_ascii_case("NONE")).then(|| word.to_string())
}

/// The objects of `level`: its "Dynamic" records, and the animated ones that do not move
pub fn read(level: &Map) -> Vec<MapObject> {
    // Without case: the level's own names are not spelled as the records spell them
    let model = |name: &str| level.geometries.objects.iter().position(|o| o.name.eq_ignore_ascii_case(name));
    level.dynamic_objects.dynamic_objects.iter().filter_map(|d| {
        let (common, params) = match &d.kind {
            DynamicObjectKind::Dynamic { common, params } => (common, Some(params)),
            DynamicObjectKind::Animation { common, animation_type, .. } if AnimType::of(animation_type) == AnimType::None => (common, None),
            _ => return None,
        };
        let at = matrix(&d.tm);
        let breaks_into = sound(&common.name);
        let [hit, destroyed, broken, looped] = &common.sounds;
        Some(MapObject {
            name: d.section_name.clone(),
            room: d.section_name.split('_').next().and_then(|n| n.trim().parse().ok()),
            model: model(&d.name),
            broken_model: breaks_into.as_deref().and_then(model),
            at,
            // A broken model that is not in the level leaves the whole one where it stands
            broken_at: breaks_into.as_deref().map(|name| if model(name).is_some() { broken_matrix(&at, &matrix(&common.tm)) } else { at }),
            walk: Shape::of_2d(&common.collision_type_2d),
            ray: Shape::of_3d(&common.collision_type_3d),
            toughness: common.destruction_category.clone(),
            broken_toughness: common.destruction_category2.clone(),
            effect: common.destruction_action.clone(),
            material: common.penetration_type.clone(),
            hit_sound: sound(hit),
            destroyed_sound: sound(destroyed),
            broken_sound: sound(broken),
            loop_sound: sound(looped),
            broken_loop_sound: sound(&common.name2),
            effects: params.map_or_else(Vec::new, |p| p.effects.iter().map(|e| (e.name.clone(), e.at, e.dir)).collect()),
            pieces: params.map_or_else(Vec::new, |p| p.pieces.clone()),
            piece_scale: params.map_or((1.0, 1.0), |p| p.scale),
        })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: V3, b: V3) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 0.05)
    }

    #[test]
    fn the_broken_record_gives_its_place_and_turn_and_the_first_its_sizes() {
        let whole = [2.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let broken = [0.0, 7.0, 0.0, 0.0, -9.0, 0.0, 0.0, 0.0, 0.0, 0.0, 5.0, 0.0, 10.0, 20.0, 30.0, 1.0];
        assert_eq!(placed(&broken_matrix(&whole, &broken), [1.0, 1.0, 1.0]), [7.0, 22.0, 34.0]);
    }

    /// The worked example of a lamp of bt08 that breaks and never breaks again
    #[test]
    fn bt08s_lamp_stands_where_its_record_puts_it() {
        let Ok(level) = crate::map::read(std::path::Path::new("data/map/bt08/bt08.map")) else {
            eprintln!("SKIPPED: no game data");
            return;
        };
        let objects = read(&level);
        let o = objects.iter().find(|o| o.name.eq_ignore_ascii_case("108_dyn_ordi6")).expect("the object");
        assert_eq!((o.room, o.walk, o.ray), (Some(108), Shape::None, Shape::Box));
        assert_eq!((o.effect.as_str(), o.toughness.as_str(), o.material.to_ascii_lowercase().as_str()), ("electrical explosion", "light", "solidthinmetal"));
        assert_eq!((o.pieces.len(), o.piece_scale), (4, (1.0, 25.0)));
        assert!(close(placed(&o.at, [0.0; 3]), [31683.61, 33005.29, 35970.48]));
        assert!(close(placed(&o.at, [8.469, 6.833, 0.0]), [31685.61, 33011.82, 35978.95]));
        assert!(close(placed(&o.at, [-24.20, -19.52, -26.85]), [31703.57, 32978.77, 35946.29]));
        assert!(o.model.is_some() && o.broken_model.is_some() && o.model != o.broken_model);
    }

    #[test]
    fn a_model_is_found_without_case() {
        let Ok(level) = crate::map::read(std::path::Path::new("data/map/bt08/bt08.map")) else {
            eprintln!("SKIPPED: no game data");
            return;
        };
        assert!(read(&level).iter().all(|o| o.model.is_some()), "every record's model is in its level");
    }
}
