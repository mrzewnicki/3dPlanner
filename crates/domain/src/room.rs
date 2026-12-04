use crate::ids::{ProjectId, RoomId};
use crate::opening::{Opening, OpeningKind, WallSide};
use crate::surface::{RoomFinishes, SurfaceFinish, SurfaceKind};
use crate::{Timestamp, now_utc};
use serde::{Deserialize, Serialize};

/// Rectangular room. Dimensions are in meters (world units).
///
/// Floor sits on the XZ plane at Y = 0. Origin of the room footprint is its center.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Room {
    pub id: RoomId,
    pub project_id: ProjectId,
    pub name: String,
    /// Size along X (meters).
    pub width: f32,
    /// Size along Z (meters).
    pub depth: f32,
    /// Wall height along Y (meters).
    pub height: f32,
    /// Wall thickness (meters).
    pub wall_thickness: f32,
    /// Room center on the XZ floor plane (x, z) in meters.
    pub origin_x: f32,
    pub origin_z: f32,
    pub openings: Vec<Opening>,
    /// Floor / ceiling / wall finishes (Decorate stage).
    #[serde(default)]
    pub finishes: RoomFinishes,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Room {
    pub const DEFAULT_WIDTH: f32 = 5.0;
    pub const DEFAULT_DEPTH: f32 = 4.0;
    pub const DEFAULT_HEIGHT: f32 = 2.7;
    pub const DEFAULT_WALL_THICKNESS: f32 = 0.15;
    pub const MIN_DIMENSION: f32 = 1.0;
    pub const MAX_WIDTH: f32 = 30.0;
    pub const MAX_DEPTH: f32 = 30.0;
    pub const MAX_HEIGHT: f32 = 6.0;

    pub fn new(project_id: ProjectId, name: impl Into<String>) -> Self {
        let now = now_utc();
        Self {
            id: RoomId::new(),
            project_id,
            name: name.into(),
            width: Self::DEFAULT_WIDTH,
            depth: Self::DEFAULT_DEPTH,
            height: Self::DEFAULT_HEIGHT,
            wall_thickness: Self::DEFAULT_WALL_THICKNESS,
            origin_x: 0.0,
            origin_z: 0.0,
            openings: Vec::new(),
            finishes: RoomFinishes::default(),
            created_at: now,
            updated_at: now,
        }
    }

    pub fn surface_finish(&self, kind: SurfaceKind) -> &SurfaceFinish {
        self.finishes.get(kind)
    }

    pub fn set_surface_finish(&mut self, kind: SurfaceKind, finish: SurfaceFinish) {
        self.finishes.set(kind, finish);
        self.touch();
    }

    pub fn with_origin(mut self, x: f32, z: f32) -> Self {
        self.origin_x = x;
        self.origin_z = z;
        self
    }

    /// Default starter room: door on south, window on north.
    pub fn with_default_openings(mut self) -> Self {
        let door_w = 0.9;
        let door_h = 2.1_f32.min(self.height - 0.05);
        let door_offset = ((self.width - door_w) * 0.5).max(0.1);
        self.openings
            .push(Opening::door(WallSide::South, door_offset, door_w, door_h));

        let win_w = 1.2;
        let win_h = 1.2_f32.min(self.height - 0.9);
        let win_offset = ((self.width - win_w) * 0.5).max(0.1);
        self.openings.push(Opening::window(
            WallSide::North,
            win_offset,
            win_w,
            win_h,
            0.9,
        ));
        self
    }

    pub fn with_dimensions(mut self, width: f32, depth: f32, height: f32) -> Self {
        let _ = self.set_dimensions(width, depth, height);
        self
    }

    pub fn touch(&mut self) {
        self.updated_at = now_utc();
    }

    pub fn floor_area(&self) -> f32 {
        self.width * self.depth
    }

    pub fn set_dimensions(&mut self, width: f32, depth: f32, height: f32) -> Result<(), RoomError> {
        let width = width.clamp(Self::MIN_DIMENSION, Self::MAX_WIDTH);
        let depth = depth.clamp(Self::MIN_DIMENSION, Self::MAX_DEPTH);
        let height = height.clamp(Self::MIN_DIMENSION, Self::MAX_HEIGHT);
        if width <= 0.0 || depth <= 0.0 || height <= 0.0 {
            return Err(RoomError::InvalidDimensions);
        }
        self.width = width;
        self.depth = depth;
        self.height = height;
        self.clamp_openings_to_walls();
        self.touch();
        Ok(())
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
        self.touch();
    }

    pub fn add_opening(&mut self, opening: Opening) -> Result<(), RoomError> {
        self.validate_opening(&opening)?;
        self.openings.push(opening);
        self.touch();
        Ok(())
    }

    pub fn remove_opening(&mut self, id: crate::EntityId) -> bool {
        let before = self.openings.len();
        self.openings.retain(|o| o.id != id);
        let removed = self.openings.len() != before;
        if removed {
            self.touch();
        }
        removed
    }

    pub fn wall_length(&self, side: WallSide) -> f32 {
        match side {
            WallSide::North | WallSide::South => self.width,
            WallSide::East | WallSide::West => self.depth,
        }
    }

    fn validate_opening(&self, opening: &Opening) -> Result<(), RoomError> {
        if opening.width <= 0.05 || opening.height <= 0.05 {
            return Err(RoomError::InvalidOpening);
        }
        let wall_len = self.wall_length(opening.wall);
        if opening.offset < 0.0 || opening.offset + opening.width > wall_len + 1e-3 {
            return Err(RoomError::OpeningOutOfBounds);
        }
        if opening.sill_height < 0.0 || opening.top() > self.height + 1e-3 {
            return Err(RoomError::OpeningOutOfBounds);
        }
        if opening.kind == OpeningKind::Door && opening.sill_height > 1e-3 {
            return Err(RoomError::InvalidOpening);
        }
        Ok(())
    }

    /// Keep openings inside the room after a resize (shrink / drop if needed).
    fn clamp_openings_to_walls(&mut self) {
        let height = self.height;
        let width = self.width;
        let depth = self.depth;
        self.openings.retain_mut(|o| {
            let wall_len = match o.wall {
                WallSide::North | WallSide::South => width,
                WallSide::East | WallSide::West => depth,
            };
            if wall_len < 0.5 {
                return false;
            }
            o.width = o.width.min(wall_len * 0.9).max(0.4);
            if o.offset + o.width > wall_len {
                o.offset = (wall_len - o.width).max(0.0);
            }
            let max_top = height;
            if o.kind == OpeningKind::Door {
                o.sill_height = 0.0;
                o.height = o.height.min(max_top - 0.05).max(0.5);
            } else {
                o.sill_height = o.sill_height.min(max_top - 0.4).max(0.0);
                o.height = o.height.min(max_top - o.sill_height - 0.05).max(0.3);
            }
            o.width > 0.05 && o.height > 0.05
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RoomError {
    #[error("invalid room dimensions")]
    InvalidDimensions,
    #[error("invalid opening parameters")]
    InvalidOpening,
    #[error("opening does not fit on the chosen wall")]
    OpeningOutOfBounds,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::ProjectId;

    #[test]
    fn set_dimensions_clamps() {
        let mut room = Room::new(ProjectId::new(), "Test");
        room.set_dimensions(100.0, 0.1, 10.0).unwrap();
        assert_eq!(room.width, Room::MAX_WIDTH);
        assert_eq!(room.depth, Room::MIN_DIMENSION);
        assert_eq!(room.height, Room::MAX_HEIGHT);
    }

    #[test]
    fn default_openings_fit() {
        let room = Room::new(ProjectId::new(), "Test").with_default_openings();
        assert_eq!(room.openings.len(), 2);
        assert!(room.openings.iter().any(|o| o.kind == OpeningKind::Door));
        assert!(room.openings.iter().any(|o| o.kind == OpeningKind::Window));
    }
}
