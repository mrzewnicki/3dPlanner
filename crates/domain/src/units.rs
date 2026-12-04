use serde::{Deserialize, Serialize};

/// World units: **1 unit = 1 meter**.
pub const METERS_PER_UNIT: f32 = 1.0;

/// Coordinate system convention for the product.
///
/// - Y-up
/// - XZ floor plane
/// - Floor at Y = 0
pub const COORDINATE_SYSTEM: &str = "y-up, xz-floor, floor-y=0, 1u=1m";

/// Display / input length unit preference (storage remains meters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    #[default]
    Meters,
    Centimeters,
    Millimeters,
    Feet,
    Inches,
}

impl LengthUnit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Meters => "m",
            Self::Centimeters => "cm",
            Self::Millimeters => "mm",
            Self::Feet => "ft",
            Self::Inches => "in",
        }
    }

    /// Convert a value expressed in this unit into meters (world units).
    pub fn to_meters(self, value: f32) -> f32 {
        match self {
            Self::Meters => value,
            Self::Centimeters => value * 0.01,
            Self::Millimeters => value * 0.001,
            Self::Feet => value * 0.3048,
            Self::Inches => value * 0.0254,
        }
    }

    /// Convert meters (world units) into this display unit.
    pub fn from_meters(self, meters: f32) -> f32 {
        match self {
            Self::Meters => meters,
            Self::Centimeters => meters * 100.0,
            Self::Millimeters => meters * 1000.0,
            Self::Feet => meters / 0.3048,
            Self::Inches => meters / 0.0254,
        }
    }
}

/// Project-level unit configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitsConfig {
    pub length: LengthUnit,
    /// Always 1.0 for this product; kept explicit for future flexibility.
    pub meters_per_unit: f32,
}

impl Default for UnitsConfig {
    fn default() -> Self {
        Self {
            length: LengthUnit::Meters,
            meters_per_unit: METERS_PER_UNIT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centimeters_roundtrip() {
        let meters = LengthUnit::Centimeters.to_meters(250.0);
        assert!((meters - 2.5).abs() < f32::EPSILON);
        let back = LengthUnit::Centimeters.from_meters(meters);
        assert!((back - 250.0).abs() < 1e-4);
    }
}
