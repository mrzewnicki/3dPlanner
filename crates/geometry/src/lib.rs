//! Geometry primitives and procedural mesh builders for floor plans.
//!
//! Rule: no UI / Bevy dependencies. Math only (glam).

mod mesh;
mod room_mesh;
mod sun;
mod wall_segment;

pub use mesh::MeshData;
pub use room_mesh::{
    OpeningSpan, RectangularRoomSpec, WallFace, build_all_wall_meshes, build_ceiling_mesh,
    build_floor_mesh, build_wall_mesh,
};
pub use sun::{SunPeriod, SunSample, sample_sun, sun_transform};
pub use wall_segment::{
    WallSolidSpec, build_aabb_solid_mesh, build_polygon_slab_mesh, build_wall_solid_mesh,
};

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Axis-aligned rectangle on the XZ floor plane (Y ignored / assumed 0).
/// `Vec2.x` = world X, `Vec2.y` = world Z.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Aabb2 {
    pub min: Vec2,
    pub max: Vec2,
}

impl Aabb2 {
    pub fn from_center_size(center: Vec2, size: Vec2) -> Self {
        let half = size * 0.5;
        Self {
            min: center - half,
            max: center + half,
        }
    }

    pub fn width(self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn depth(self) -> f32 {
        self.max.y - self.min.y
    }

    pub fn contains_point(self, point: Vec2) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
    }

    pub fn intersects(self, other: Self) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
    }
}

/// Convert a floor (x, z) point to a 3D point on Y = 0.
pub fn floor_point(x: f32, z: f32) -> Vec3 {
    Vec3::new(x, 0.0, z)
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GeometryError {
    #[error("invalid dimensions: sizes must be positive")]
    InvalidDimensions,
}

/// Validate positive room footprint sizes.
pub fn validate_footprint(width: f32, depth: f32) -> Result<(), GeometryError> {
    if width <= 0.0 || depth <= 0.0 {
        Err(GeometryError::InvalidDimensions)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aabb_intersection() {
        let a = Aabb2::from_center_size(Vec2::ZERO, Vec2::new(2.0, 2.0));
        let b = Aabb2::from_center_size(Vec2::new(1.0, 0.0), Vec2::new(2.0, 2.0));
        assert!(a.intersects(b));
    }
}
