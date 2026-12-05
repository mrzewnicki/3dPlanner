//! Simplified sun path for interior lighting (hour + north yaw only).

use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

/// Day / twilight / night classification for UI and lighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SunPeriod {
    Night,
    Dawn,
    Day,
    Dusk,
}

impl SunPeriod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Night => "night",
            Self::Dawn => "dawn",
            Self::Day => "day",
            Self::Dusk => "dusk",
        }
    }
}

/// Photometric + directional sample for the scene sun / ambient.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunSample {
    /// Normalized direction from origin toward the sun (may point below horizon).
    pub direction: Vec3,
    pub elevation_radians: f32,
    pub above_horizon: bool,
    pub period: SunPeriod,
    pub sun_illuminance: f32,
    /// sRGB 0..1
    pub sun_color: [f32; 3],
    pub fill_illuminance: f32,
    pub fill_color: [f32; 3],
    pub ambient_brightness: f32,
    pub ambient_color: [f32; 3],
}

const SUNRISE: f32 = 6.0;
const SUNSET: f32 = 18.0;
const MAX_ELEVATION: f32 = 1.05; // ~60°
const SUN_DISTANCE: f32 = 40.0;

/// Evaluate sun lighting for a local hour and project north yaw (radians around +Y).
///
/// Local convention before yaw: +Z = north, +X = east. At noon the sun is in the south.
pub fn sample_sun(time_of_day: f32, north_yaw_radians: f32) -> SunSample {
    let hour = time_of_day.rem_euclid(24.0);
    let period = classify_period(hour);
    let (elevation, azimuth_from_north) = solar_angles(hour);

    // Local frame: east = +X, up = +Y, north = +Z.
    let cos_el = elevation.cos();
    let local = Vec3::new(
        azimuth_from_north.sin() * cos_el,
        elevation.sin(),
        azimuth_from_north.cos() * cos_el,
    );
    let direction = (Quat::from_rotation_y(north_yaw_radians) * local).normalize_or_zero();
    let above = elevation > 0.0;

    let day_factor = elevation.max(0.0).sin().clamp(0.0, 1.0);
    let twilight = match period {
        SunPeriod::Dawn | SunPeriod::Dusk => 1.0,
        _ => 0.0,
    };

    let (sun_illuminance, sun_color) = if above {
        let warm = twilight * 0.55 + (1.0 - day_factor) * 0.25;
        (
            2_500.0 + 10_000.0 * day_factor,
            [
                (0.95 + warm * 0.15).min(1.0),
                (0.92 - warm * 0.25).clamp(0.55, 1.0),
                (0.85 - warm * 0.45).clamp(0.35, 1.0),
            ],
        )
    } else {
        (0.0, [0.55, 0.62, 0.85])
    };

    let (fill_illuminance, fill_color, ambient_brightness, ambient_color) = match period {
        SunPeriod::Day => (
            2_200.0 + 800.0 * day_factor,
            [0.85, 0.90, 1.0],
            180.0 + 80.0 * day_factor,
            [0.92, 0.94, 1.0],
        ),
        SunPeriod::Dawn | SunPeriod::Dusk => (
            1_400.0,
            [1.0, 0.78, 0.62],
            90.0,
            [1.0, 0.88, 0.78],
        ),
        SunPeriod::Night => (450.0, [0.55, 0.62, 0.95], 35.0, [0.55, 0.60, 0.85]),
    };

    SunSample {
        direction,
        elevation_radians: elevation,
        above_horizon: above,
        period,
        sun_illuminance,
        sun_color,
        fill_illuminance,
        fill_color,
        ambient_brightness,
        ambient_color,
    }
}

/// Place a directional light so its local −Z aims at the origin (Bevy light forward).
pub fn sun_transform(direction: Vec3) -> (Vec3, Quat) {
    let dir = if direction.length_squared() < 1e-8 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        direction.normalize()
    };
    let translation = dir * SUN_DISTANCE;
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, (-dir).normalize_or_zero());
    (translation, rotation)
}

fn classify_period(hour: f32) -> SunPeriod {
    if (5.0..7.0).contains(&hour) {
        SunPeriod::Dawn
    } else if (7.0..17.0).contains(&hour) {
        SunPeriod::Day
    } else if (17.0..19.0).contains(&hour) {
        SunPeriod::Dusk
    } else {
        SunPeriod::Night
    }
}

/// Azimuth from true north (radians, clockwise): east at sunrise, south at noon, west at sunset.
fn solar_angles(hour: f32) -> (f32, f32) {
    if !(SUNRISE..=SUNSET).contains(&hour) {
        // Below horizon; keep azimuth continuous through night.
        let night_t = if hour > SUNSET {
            (hour - SUNSET) / (24.0 - SUNSET + SUNRISE)
        } else {
            (hour + (24.0 - SUNSET)) / (24.0 - SUNSET + SUNRISE)
        };
        let az = 1.5 * PI + night_t * PI; // west → north → east
        let elev = -0.25 - 0.2 * (night_t * PI).sin();
        return (elev, az);
    }

    let t = (hour - SUNRISE) / (SUNSET - SUNRISE); // 0..1 across daylight
    let elevation = (t * PI).sin() * MAX_ELEVATION;
    let azimuth = FRAC_PI_2 + t * PI; // 90° → 270°
    (elevation, azimuth)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noon_sun_is_south_when_north_is_plus_z() {
        let sample = sample_sun(12.0, 0.0);
        assert!(sample.above_horizon);
        assert_eq!(sample.period, SunPeriod::Day);
        assert!(sample.direction.y > 0.4);
        assert!(sample.direction.z < -0.4, "noon should be toward −Z (south)");
        assert!(sample.direction.x.abs() < 0.15);
    }

    #[test]
    fn morning_sun_is_east_when_north_is_plus_z() {
        let sample = sample_sun(9.0, 0.0);
        assert!(sample.above_horizon);
        assert!(sample.direction.x > 0.35, "morning should lean east (+X)");
    }

    #[test]
    fn night_is_below_horizon() {
        let sample = sample_sun(23.0, 0.0);
        assert!(!sample.above_horizon);
        assert_eq!(sample.period, SunPeriod::Night);
        assert_eq!(sample.sun_illuminance, 0.0);
        assert!(sample.ambient_brightness < 80.0);
    }

    #[test]
    fn north_yaw_rotates_noon_sun() {
        // East face is north → noon sun should sit toward −X (true south).
        let yaw = std::f32::consts::FRAC_PI_2;
        let sample = sample_sun(12.0, yaw);
        assert!(sample.direction.x < -0.4);
        assert!(sample.direction.z.abs() < 0.2);
    }
}
