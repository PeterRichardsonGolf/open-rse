//! Which of a character's models is drawn: a kit or a plan names the same body several times over, each with less detail than
//! the one before (`_a`, `_b`, `_c`). The original goes to a coarser one with the distance, and its LOD SKIP goes one further.
//! Here the finest is drawn at any distance, but with LOD SKIP on, which picks as the original does with it on.

/// Up to here a character is near, and from there on far: map units, as seen at the view angle `VIEW_SCALE` is for
const NEAR: f32 = 1000.0;
const FAR: f32 = 1800.0;
/// One over the tangent of half the view angle the two distances are for
const VIEW_SCALE: f32 = 0.8391021;

/// The model drawn of a character with `models` of them, the finest being 0, whose place is `apart` (squared) from the
/// eye, with a view `fov` degrees across
pub fn step(models: usize, apart: f32, fov: f32, lod_skip: bool) -> usize {
    if models < 2 || !lod_skip {
        return 0;
    }
    let narrowed = (fov.to_radians() / 2.0).tan() * VIEW_SCALE;
    let seen = apart * narrowed * narrowed;
    let by_distance = if seen <= NEAR * NEAR {
        0
    } else if seen < FAR * FAR || models == 2 {
        1
    } else {
        2
    };
    (by_distance + 1).min(models - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The view the distances are for: a tangent of one over `VIEW_SCALE` across half of it
    fn plain() -> f32 {
        2.0 * (1.0 / VIEW_SCALE).atan().to_degrees()
    }

    #[test]
    fn without_lod_skip_the_finest_model_is_drawn_at_any_distance() {
        assert_eq!([0.0, 1500.0, 9000.0].map(|d: f32| step(3, d * d, plain(), false)), [0, 0, 0]);
    }

    #[test]
    fn with_lod_skip_the_model_is_one_coarser_than_the_distance_gives() {
        assert_eq!([0.0, 999.0, 1100.0, 1700.0, 1900.0].map(|d: f32| step(4, d * d, plain(), true)), [1, 1, 2, 2, 3]);
        // The coarsest is the last there is
        assert_eq!([0.0, 1100.0, 1900.0].map(|d: f32| step(3, d * d, plain(), true)), [1, 2, 2]);
        assert_eq!([0.0, 1100.0, 1900.0].map(|d: f32| step(2, d * d, plain(), true)), [1, 1, 1]);
        assert_eq!(step(1, 4.0e6, plain(), true), 0);
    }

    #[test]
    fn a_zoomed_view_brings_him_nearer() {
        // 3000 away seen through a view a quarter as wide is as 750
        let zoomed = 2.0 * (0.25 / VIEW_SCALE).atan().to_degrees();
        assert_eq!((step(4, 9.0e6, plain(), true), step(4, 9.0e6, zoomed, true)), (3, 1));
    }
}
