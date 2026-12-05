//! Per-room surface finishes (floor, ceiling, walls).

use crate::opening::WallSide;
use serde::{Deserialize, Serialize};

/// Which architectural surface is being edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    Floor,
    Ceiling,
    Wall(WallSide),
}

impl SurfaceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Floor => "Floor",
            Self::Ceiling => "Ceiling",
            Self::Wall(WallSide::North) => "Wall · North",
            Self::Wall(WallSide::South) => "Wall · South",
            Self::Wall(WallSide::East) => "Wall · East",
            Self::Wall(WallSide::West) => "Wall · West",
        }
    }

    /// Label using true cardinals derived from project north orientation.
    pub fn label_oriented(self, north_face: WallSide) -> String {
        match self {
            Self::Floor => "Floor".into(),
            Self::Ceiling => "Ceiling".into(),
            Self::Wall(side) => format!("Wall · {}", side.true_cardinal(north_face).label()),
        }
    }

    pub const ALL: [SurfaceKind; 6] = [
        SurfaceKind::Floor,
        SurfaceKind::Ceiling,
        SurfaceKind::Wall(WallSide::North),
        SurfaceKind::Wall(WallSide::South),
        SurfaceKind::Wall(WallSide::East),
        SurfaceKind::Wall(WallSide::West),
    ];

    pub const WALLS: [SurfaceKind; 4] = [
        SurfaceKind::Wall(WallSide::North),
        SurfaceKind::Wall(WallSide::South),
        SurfaceKind::Wall(WallSide::East),
        SurfaceKind::Wall(WallSide::West),
    ];

    pub fn is_wall(self) -> bool {
        matches!(self, Self::Wall(_))
    }
}

/// Paint / texture assignment for one surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurfaceFinish {
    /// sRGB 0..1
    pub color: [f32; 3],
    /// Built-in preset id: paint, plaster, wood, tile, concrete, …
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_preset: Option<String>,
    /// Uploaded texture id (see project embedded textures).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_asset_id: Option<String>,
}

impl SurfaceFinish {
    pub fn solid(color: [f32; 3]) -> Self {
        Self {
            color,
            texture_preset: None,
            texture_asset_id: None,
        }
    }

    pub fn with_preset(mut self, preset: impl Into<String>) -> Self {
        self.texture_preset = Some(preset.into());
        self
    }
}

impl Default for SurfaceFinish {
    fn default() -> Self {
        Self::solid([0.92, 0.92, 0.94])
    }
}

/// Per-room finishes for all major surfaces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomFinishes {
    pub floor: SurfaceFinish,
    pub ceiling: SurfaceFinish,
    pub north: SurfaceFinish,
    pub south: SurfaceFinish,
    pub east: SurfaceFinish,
    pub west: SurfaceFinish,
}

impl Default for RoomFinishes {
    fn default() -> Self {
        Self {
            floor: SurfaceFinish::solid([0.72, 0.64, 0.52]).with_preset("wood"),
            ceiling: SurfaceFinish::solid([0.96, 0.96, 0.97]).with_preset("paint"),
            north: SurfaceFinish::solid([0.92, 0.92, 0.94]).with_preset("paint"),
            south: SurfaceFinish::solid([0.92, 0.92, 0.94]).with_preset("paint"),
            east: SurfaceFinish::solid([0.92, 0.92, 0.94]).with_preset("paint"),
            west: SurfaceFinish::solid([0.92, 0.92, 0.94]).with_preset("paint"),
        }
    }
}

impl RoomFinishes {
    pub fn get(&self, kind: SurfaceKind) -> &SurfaceFinish {
        match kind {
            SurfaceKind::Floor => &self.floor,
            SurfaceKind::Ceiling => &self.ceiling,
            SurfaceKind::Wall(WallSide::North) => &self.north,
            SurfaceKind::Wall(WallSide::South) => &self.south,
            SurfaceKind::Wall(WallSide::East) => &self.east,
            SurfaceKind::Wall(WallSide::West) => &self.west,
        }
    }

    pub fn get_mut(&mut self, kind: SurfaceKind) -> &mut SurfaceFinish {
        match kind {
            SurfaceKind::Floor => &mut self.floor,
            SurfaceKind::Ceiling => &mut self.ceiling,
            SurfaceKind::Wall(WallSide::North) => &mut self.north,
            SurfaceKind::Wall(WallSide::South) => &mut self.south,
            SurfaceKind::Wall(WallSide::East) => &mut self.east,
            SurfaceKind::Wall(WallSide::West) => &mut self.west,
        }
    }

    pub fn set(&mut self, kind: SurfaceKind, finish: SurfaceFinish) {
        *self.get_mut(kind) = finish;
    }
}
