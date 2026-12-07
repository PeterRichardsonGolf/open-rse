//! Field of view: the world's and the held gun's, and how holding +walk narrows them.
//!
//! A FOV setting is the horizontal angle at 4:3. The vertical angle follows from it and stays
//! put, so a wider screen shows more across and the picture is never stretched.

/// The shape a FOV setting is given at
const BASE_ASPECT: f32 = 4.0 / 3.0;

/// Where the gun sits when fully aimed, in view units: centred, and dropped a little so that it
/// leaves the crosshair clear. It points straight ahead.
pub const AIM_DROP: f32 = -6.0;

/// The gun's own depth range, in view units. A gun is never nearer than this, short or long.
pub const GUN_NEAR: f32 = 1.0;
pub const GUN_FAR: f32 = 3000.0;

/// The vertical FOV in degrees for a setting of `fov` degrees across at 4:3
pub fn vertical_fov(fov: f32) -> f32 {
    2.0 * ((fov.to_radians() / 2.0).tan() / BASE_ASPECT).atan().to_degrees()
}

/// The horizontal FOV in degrees that a setting of `fov` gives on a screen of this shape
pub fn horizontal_fov(fov: f32, aspect: f32) -> f32 {
    2.0 * ((vertical_fov(fov).to_radians() / 2.0).tan() * aspect).atan().to_degrees()
}

/// The tangent of half the vertical FOV, which a size on screen is measured against
pub fn half_view_tan(fov: f32) -> f32 {
    (vertical_fov(fov).to_radians() / 2.0).tan()
}

/// Eases a blend from 0 to 1: slow at both ends
pub fn ease(blend: f32) -> f32 {
    let t = blend.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Moves the aim blend (0 not aiming, 1 fully aimed) toward where +walk puts it, taking
/// `aim_time` seconds for the whole way
pub fn aim_step(blend: f32, held: bool, dt: f32, aim_time: f32) -> f32 {
    let step = if aim_time > 0.0 { dt / aim_time } else { 1.0 };
    if held { (blend + step).min(1.0) } else { (blend - step).max(0.0) }
}

/// A FOV setting narrowed to `scale` of itself as far as the blend has come
pub fn zoomed(fov: f32, scale: f32, blend: f32) -> f32 {
    fov * (1.0 + (scale - 1.0) * ease(blend))
}

/// How much a look turn is scaled: the eased FOV over the one set, so that aiming is as fine as
/// the narrower view
pub fn look_scale(scale: f32, blend: f32) -> f32 {
    zoomed(1.0, scale, blend)
}

/// The kinds of gun held in view, each with its own pose
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GunClass {
    Pistol,
    Smg,
    Rifle,
    Shotgun,
    Sniper,
    Lmg,
    Grenade,
}

impl GunClass {
    pub const ALL: [GunClass; 7] = [GunClass::Pistol, GunClass::Smg, GunClass::Rifle, GunClass::Shotgun, GunClass::Sniper, GunClass::Lmg, GunClass::Grenade];

    /// The class of a gun from its file's class, reload class and hold lines (see `weapon.rs`)
    pub fn of(class: &str, reload_class: &str, hold: &str) -> GunClass {
        if reload_class == "shotgun" {
            GunClass::Shotgun
        } else if hold == "pistol" || class == "pistol" || class == "machine pistol" {
            GunClass::Pistol
        } else if hold == "sniper" {
            // The machine guns are held like a sniper rifle but are long arms
            if class == "long arm" { GunClass::Lmg } else { GunClass::Sniper }
        } else if hold == "compact" || hold == "subgun" {
            GunClass::Smg
        } else {
            GunClass::Rifle
        }
    }

    /// How a gun of this class is held to begin with
    pub fn pose(self) -> Pose {
        match self {
            GunClass::Pistol => Pose { x: 3.0, y: -10.5, z: 26.0, yaw: 0.0, pitch: 0.0 },
            GunClass::Smg => Pose { x: 9.0, y: -15.0, z: -24.0, yaw: 0.0, pitch: -2.0 },
            GunClass::Rifle => Pose { x: 9.0, y: -15.0, z: -24.0, yaw: 0.0, pitch: -2.0 },
            GunClass::Shotgun => Pose { x: 9.0, y: -12.0, z: -24.0, yaw: 0.0, pitch: -3.0 },
            GunClass::Sniper => Pose { x: 9.0, y: -14.0, z: -24.0, yaw: 0.0, pitch: -4.0 },
            GunClass::Lmg => Pose { x: 9.0, y: -15.0, z: -24.0, yaw: 0.0, pitch: -2.0 },
            GunClass::Grenade => Pose { x: 17.0, y: -17.0, z: 42.0, yaw: 20.0, pitch: 0.0 },
        }
    }
}

/// Where the back of the gun is held in front of the eye: right, up and forward in view units
/// (a unit is a model unit, about a centimetre, whatever the gun's own size), and its turn inward
/// and its lift in degrees
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
}

impl Pose {
    /// This pose moved by the settings' offsets
    pub fn offset(self, by: Pose) -> Pose {
        Pose { x: self.x + by.x, y: self.y + by.y, z: self.z + by.z, yaw: self.yaw + by.yaw, pitch: self.pitch + by.pitch }
    }

    /// The pose, moved toward the aimed one as far as the blend has come
    pub fn aimed(self, blend: f32) -> Pose {
        let k = ease(blend);
        let mix = |a: f32, b: f32| a + (b - a) * k;
        Pose { x: mix(self.x, 0.0), y: mix(self.y, AIM_DROP), z: self.z, yaw: mix(self.yaw, 0.0), pitch: mix(self.pitch, 0.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32, tolerance: f32) {
        assert!((a - b).abs() <= tolerance, "{a} is not within {tolerance} of {b}");
    }

    #[test]
    fn ninety_across_at_four_by_three_is_about_74_high() {
        near(vertical_fov(90.0), 73.74, 0.01);
        near(horizontal_fov(90.0, 4.0 / 3.0), 90.0, 0.01);
    }

    #[test]
    fn a_wider_screen_sees_more_across_and_no_more_up() {
        near(horizontal_fov(90.0, 16.0 / 10.0), 100.4, 0.1);
        near(horizontal_fov(90.0, 16.0 / 9.0), 106.3, 0.1);
        near(horizontal_fov(90.0, 2.4), 121.9, 0.1);
        // The height is the setting's whatever the screen
        near(half_view_tan(90.0), 0.75, 1e-5);
    }

    #[test]
    fn the_aim_blend_eases_in_over_aim_time_and_back() {
        let mut blend = 0.0;
        blend = aim_step(blend, true, 0.075, 0.15);
        near(blend, 0.5, 1e-5);
        blend = aim_step(blend, true, 0.075, 0.15);
        near(blend, 1.0, 1e-5);
        blend = aim_step(blend, true, 1.0, 0.15);
        assert_eq!(blend, 1.0);
        blend = aim_step(blend, false, 0.03, 0.15);
        near(blend, 0.8, 1e-5);
        blend = aim_step(blend, false, 5.0, 0.15);
        assert_eq!(blend, 0.0);
        // It is slow at the ends and quick in the middle
        near(ease(0.5), 0.5, 1e-6);
        assert!(ease(0.1) < 0.1 && ease(0.9) > 0.9);
    }

    #[test]
    fn aiming_narrows_the_view_and_the_look_speed_with_it() {
        near(zoomed(90.0, 0.8, 0.0), 90.0, 1e-4);
        near(zoomed(90.0, 0.8, 1.0), 72.0, 1e-4);
        near(zoomed(54.0, 0.8, 1.0), 43.2, 1e-4);
        near(look_scale(0.8, 0.0), 1.0, 1e-6);
        near(look_scale(0.8, 1.0), 0.8, 1e-6);
        // Midway, it is between
        let mid = look_scale(0.8, 0.5);
        assert!(mid < 1.0 && mid > 0.8);
    }

    #[test]
    fn aiming_brings_the_gun_to_the_centre_line() {
        let rest = Pose { x: 12.0, y: -10.0, z: 40.0, yaw: 5.0, pitch: 2.0 };
        assert_eq!(rest.aimed(0.0), rest);
        let aimed = rest.aimed(1.0);
        assert_eq!((aimed.x, aimed.yaw, aimed.pitch, aimed.z), (0.0, 0.0, 0.0, 40.0));
        assert_eq!(aimed.y, AIM_DROP);
        let mid = rest.aimed(0.5);
        assert!(mid.x > 0.0 && mid.x < rest.x);
    }

    #[test]
    fn a_long_guns_stock_is_out_of_view_and_a_pistol_or_grenade_is_in_front_of_the_eye() {
        // A long gun's back end sits behind the eye, so its stock never shows; most of the gun is
        // still ahead of it
        for class in [GunClass::Smg, GunClass::Rifle, GunClass::Lmg, GunClass::Shotgun, GunClass::Sniper] {
            let z = class.pose().z;
            assert!(z < 0.0 && z > -30.0, "{class:?} at {z}");
        }
        for class in [GunClass::Pistol, GunClass::Grenade] {
            assert!(class.pose().z > GUN_NEAR, "{class:?} sits inside the near plane");
        }
        // Measured in view units, not a share of the gun's own length
        assert!(GunClass::Pistol.pose().z > 10.0);
    }

    #[test]
    fn the_class_of_a_gun_follows_its_file_lines() {
        let of = GunClass::of;
        assert_eq!(of("compact", "subgun", "compact"), GunClass::Smg);
        assert_eq!(of("subgun", "subgun", "subgun"), GunClass::Smg);
        assert_eq!(of("long arm", "subgun", "long arm"), GunClass::Rifle);
        assert_eq!(of("long arm", "shotgun", "long arm"), GunClass::Shotgun);
        assert_eq!(of("sniper", "subgun", "sniper"), GunClass::Sniper);
        assert_eq!(of("bolt action", "bolt action", "sniper"), GunClass::Sniper);
        assert_eq!(of("long arm", "subgun", "sniper"), GunClass::Lmg);
        assert_eq!(of("pistol", "pistol", "pistol"), GunClass::Pistol);
        assert_eq!(of("machine pistol", "pistol", "pistol"), GunClass::Pistol);
        assert_eq!(of("none", "none", "none"), GunClass::Rifle);
    }

    #[test]
    fn offsets_add_to_a_pose() {
        let by = Pose { x: 1.0, y: -2.0, z: 3.0, yaw: 4.0, pitch: -5.0 };
        let p = GunClass::Rifle.pose();
        let q = p.offset(by);
        assert_eq!((q.x - p.x, q.y - p.y, q.z - p.z, q.yaw - p.yaw, q.pitch - p.pitch), (1.0, -2.0, 3.0, 4.0, -5.0));
    }
}
