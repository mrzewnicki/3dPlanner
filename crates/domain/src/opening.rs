use crate::ids::EntityId;
use serde::{Deserialize, Serialize};

/// Which side of an axis-aligned rectangular room an opening sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallSide {
    /// −Z face (top edge of room on 2D floor plan image).
    #[serde(alias = "top", alias = "up", alias = "Top", alias = "South")]
    South,
    /// +Z face (bottom edge of room on 2D floor plan image).
    #[serde(alias = "bottom", alias = "down", alias = "Bottom", alias = "North")]
    North,
    /// −X face (left edge of room on 2D floor plan image).
    #[serde(alias = "left", alias = "Left", alias = "West")]
    West,
    /// +X face (right edge of room on 2D floor plan image).
    #[serde(alias = "right", alias = "Right", alias = "East")]
    East,
}

impl WallSide {
    pub const ALL: [WallSide; 4] = [
        WallSide::South,
        WallSide::North,
        WallSide::West,
        WallSide::East,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::South => "South",
            Self::North => "North",
            Self::West => "West",
            Self::East => "East",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    Door,
    Window,
}

impl OpeningKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Door => "Door",
            Self::Window => "Window",
        }
    }
}

/// Door or window cut into a wall.
///
/// Dimensions are meters. `offset` is the distance along the wall from the
/// wall's start corner (south-west for N/S walls, south for E/W walls) to the
/// opening's leading edge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Opening {
    pub id: EntityId,
    pub kind: OpeningKind,
    pub wall: WallSide,
    pub offset: f32,
    pub width: f32,
    /// Clear opening height.
    pub height: f32,
    /// Height of sill above floor (0 for doors).
    pub sill_height: f32,
}

impl Opening {
    pub fn door(wall: WallSide, offset: f32, width: f32, height: f32) -> Self {
        Self {
            id: EntityId::new(),
            kind: OpeningKind::Door,
            wall,
            offset,
            width,
            height,
            sill_height: 0.0,
        }
    }

    pub fn window(wall: WallSide, offset: f32, width: f32, height: f32, sill_height: f32) -> Self {
        Self {
            id: EntityId::new(),
            kind: OpeningKind::Window,
            wall,
            offset,
            width,
            height,
            sill_height,
        }
    }

    /// Top of the opening above the floor.
    pub fn top(&self) -> f32 {
        self.sill_height + self.height
    }
}
