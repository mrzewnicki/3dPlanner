//! Placed furniture instances (Bevy-free).

use crate::definition::FurnitureDefId;
use domain::{EntityId, RoomId};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Placed furniture in a room. Mesh is regenerated from `dimensions` + catalog def,
/// not from transform alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FurnitureInstance {
    pub id: EntityId,
    pub def_id: FurnitureDefId,
    pub room_id: RoomId,
    /// World-space position; Y is typically 0 (feet on floor).
    pub position: Vec3,
    /// Yaw around world up (radians).
    pub yaw: f32,
    /// Authoritative bounding box (width X, height Y, depth Z) in meters.
    pub dimensions: Vec3,
    /// Bumped when dimensions/def change so the viewport regenerates mesh.
    pub mesh_revision: u64,
}

impl FurnitureInstance {
    pub fn new(def_id: FurnitureDefId, room_id: RoomId, dimensions: Vec3, position: Vec3) -> Self {
        Self {
            id: EntityId::new(),
            def_id,
            room_id,
            position: Vec3::new(position.x, 0.0, position.z),
            yaw: 0.0,
            dimensions,
            mesh_revision: 1,
        }
    }

    pub fn set_position_xz(&mut self, x: f32, z: f32) {
        self.position.x = x;
        self.position.y = 0.0;
        self.position.z = z;
    }

    pub fn set_yaw(&mut self, yaw: f32) {
        self.yaw = yaw;
    }

    pub fn rotate_by(&mut self, delta_rad: f32) {
        self.yaw += delta_rad;
    }

    pub fn set_dimensions(&mut self, dimensions: Vec3) {
        self.dimensions = Vec3::new(
            dimensions.x.max(0.1),
            dimensions.y.max(0.1),
            dimensions.z.max(0.1),
        );
        self.mesh_revision = self.mesh_revision.saturating_add(1);
    }

    pub fn duplicate(&self) -> Self {
        let mut copy = self.clone();
        copy.id = EntityId::new();
        copy.position.x += 0.4;
        copy.position.z += 0.4;
        // Same dimensions → same mesh recipe; still a new instance id.
        copy.mesh_revision = 1;
        copy
    }
}
