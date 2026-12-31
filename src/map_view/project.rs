//! From the world to the map window: the map turns about the watched character so that he faces
//! up, and shows `MapView::zoom` world units to a pixel of the small map's width.

use super::{MapView, SMALL_MAP_WIDTH};

impl MapView {
    /// World units to a pixel of a window `width` pixels wide: a wider window shows the same
    /// stretch of the world as the small map, larger
    pub fn units_per_pixel(&self, width: f32) -> f32 {
        self.zoom * SMALL_MAP_WIDTH / width.max(1.0)
    }

    /// A world (x, z) point turned about the centre so that the watched character's facing is
    /// up the map
    pub fn turned(&self, world: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.turn.sin_cos();
        let (dx, dz) = (world[0] - self.centre[0], world[1] - self.centre[1]);
        [self.centre[0] + dx * c - dz * s, self.centre[1] + dx * s + dz * c]
    }

    /// The pixel of the window `rect` (x, y, w, h, one unit a pixel) a world (x, z) point is
    /// drawn at: the centre in the middle, up the map the way the watched character faces,
    /// whole pixels
    pub fn project(&self, rect: [f32; 4], world: [f32; 2]) -> [f32; 2] {
        let local = self.local(rect, world);
        [rect[0] + local[0], rect[1] + local[1]]
    }

    /// As `project`, from the window's own top left corner
    pub(super) fn local(&self, rect: [f32; 4], world: [f32; 2]) -> [f32; 2] {
        let [w, h] = [rect[2], rect[3]];
        let ppw = 1.0 / self.units_per_pixel(w);
        let t = self.turned(world);
        // The view's bottom left corner, in turned world units
        let origin = [self.centre[0] - w / 2.0 / ppw, self.centre[1] - h / 2.0 / ppw];
        [((t[0] - origin[0]) * ppw).trunc(), (h - 1.0 - (t[1] - origin[1]) * ppw).trunc()]
    }

    /// The angle to turn the map by for a character facing along the world direction (x, z)
    pub fn turn_for(facing: [f32; 2]) -> f32 {
        facing[0].atan2(facing[1])
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;

    fn view(turn: f32) -> MapView {
        MapView { centre: [1000.0, -500.0], zoom: DEFAULT_ZOOM, turn, levels: vec![1.0], team: 0, selected: false, pixel: 1.0 }
    }

    #[test]
    fn the_projection_maps_the_centre_to_the_middle_and_turns() {
        let rect = [3.0, 4.0, 155.0, 113.0];
        let v = view(0.0);
        // The middle, as the window's own pixels count it (its rows from the bottom, less one)
        assert_eq!(v.project(rect, v.centre), [3.0 + 77.0, 4.0 + 55.0]);
        // Facing +z: +z is up the window, +x to the right, at 10 world units a pixel
        assert_eq!(v.project(rect, [1000.0, -400.0]), [80.0, 4.0 + 45.0]);
        assert_eq!(v.project(rect, [1100.0, -500.0]), [90.0, 59.0]);
        // Facing +x: a point ahead of him is up the window
        let east = view(MapView::turn_for([1.0, 0.0]));
        assert_eq!(east.project(rect, [1100.0, -500.0]), [80.0, 49.0]);
        // Facing -x: a point to his +z (his right) is right of the middle
        let west = view(MapView::turn_for([-1.0, 0.0]));
        assert_eq!(west.project(rect, [1000.0, -400.0]), [90.0, 59.0]);
        // Any facing: what he faces is straight up
        for k in 0..12 {
            let a = k as f32 * 0.5;
            let f = [a.sin(), a.cos()];
            let v = view(MapView::turn_for(f));
            let p = v.project(rect, [1000.0 + f[0] * 200.0, -500.0 + f[1] * 200.0]);
            assert!((p[0] - 80.0).abs() <= 1.0 && (p[1] - 39.0).abs() <= 1.0, "{a}: {p:?}");
        }
    }

    #[test]
    fn a_wider_window_shows_the_same_stretch_of_the_world() {
        let v = view(0.0);
        assert_eq!(v.units_per_pixel(SMALL_MAP_WIDTH), DEFAULT_ZOOM);
        // The full screen at 1920 pixels: about 0.81 units a pixel
        assert!((v.units_per_pixel(1920.0) - 10.0 * 155.0 / 1920.0).abs() < 1e-6);
        let small = v.project([0.0, 0.0, 155.0, 113.0], [1000.0 + 700.0, -500.0]);
        let full = v.project([0.0, 0.0, 1920.0, 1080.0], [1000.0 + 700.0, -500.0]);
        assert_eq!(small[0], 77.0 + 70.0);
        assert!((full[0] - (960.0 + 700.0 * 1920.0 / 1550.0)).abs() <= 1.0, "{full:?}");
    }
}
