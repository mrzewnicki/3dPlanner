//! Bevy-free scene model and versioned project documents.

mod document;

pub use document::{
    AssetRef, DocumentError, EmbeddedTexture, PROJECT_FORMAT_VERSION, ProjectDocument,
    SUPPORTED_FORMAT_VERSIONS, SceneConfig,
};
pub use floorplan::{OpeningSpan, PlanSolidWall};

use domain::{ProjectId, Room, RoomId};
use floorplan::FloorPlan;
use furniture::FurnitureInstance;
use serde::{Deserialize, Serialize};

/// Design scene for one room (domain layer — not Bevy ECS).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignScene {
    pub project_id: ProjectId,
    pub room_id: RoomId,
    pub floor_plan: FloorPlan,
    pub furniture: Vec<FurnitureInstance>,
}

impl DesignScene {
    pub fn new(project_id: ProjectId, room_id: RoomId, floor_plan: FloorPlan) -> Self {
        Self {
            project_id,
            room_id,
            floor_plan,
            furniture: Vec::new(),
        }
    }

    pub fn from_room(room: &Room) -> Self {
        Self::new(room.project_id, room.id, FloorPlan::from_room(room))
    }

    pub fn add_furniture(&mut self, instance: FurnitureInstance) {
        self.furniture.push(instance);
    }
}
