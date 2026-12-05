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

    /// Clockwise order from above (Y-up): North → East → South → West.
    const fn cardinal_index(self) -> i32 {
        match self {
            Self::North => 0,
            Self::East => 1,
            Self::South => 2,
            Self::West => 3,
        }
    }

    const fn from_cardinal_index(index: i32) -> Self {
        match index.rem_euclid(4) {
            0 => Self::North,
            1 => Self::East,
            2 => Self::South,
            _ => Self::West,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::South => "South",
            Self::North => "North",
            Self::West => "West",
            Self::East => "East",
        }
    }

    /// Plan-edge label for choosing which geometric face points to true north.
    pub fn plan_edge_label(self) -> &'static str {
        match self {
            Self::South => "Top of plan (−Z)",
            Self::North => "Bottom of plan (+Z)",
            Self::West => "Left of plan (−X)",
            Self::East => "Right of plan (+X)",
        }
    }

    /// True cardinal direction for this geometric wall when `north_face` faces true north.
    pub fn true_cardinal(self, north_face: WallSide) -> WallSide {
        Self::from_cardinal_index(self.cardinal_index() - north_face.cardinal_index())
    }

    /// Geometric wall that faces the given true cardinal when `north_face` faces true north.
    pub fn from_true_cardinal(true_dir: WallSide, north_face: WallSide) -> WallSide {
        Self::from_cardinal_index(true_dir.cardinal_index() + north_face.cardinal_index())
    }

    /// World-space unit vector on the XZ plane pointing toward true north.
    pub fn north_direction(north_face: WallSide) -> [f32; 3] {
        match north_face {
            Self::North => [0.0, 0.0, 1.0],
            Self::South => [0.0, 0.0, -1.0],
            Self::East => [1.0, 0.0, 0.0],
            Self::West => [-1.0, 0.0, 0.0],
        }
    }

    /// Yaw (radians around +Y) that rotates local +Z onto true north.
    pub fn north_yaw_radians(north_face: WallSide) -> f32 {
        let [x, _, z] = Self::north_direction(north_face);
        x.atan2(z)
    }
}

#[cfg(test)]
mod tests {
    use super::WallSide;

    #[test]
    fn true_cardinal_identity_when_north_face_is_north() {
        for side in WallSide::ALL {
            assert_eq!(side.true_cardinal(WallSide::North), side);
            assert_eq!(WallSide::from_true_cardinal(side, WallSide::North), side);
        }
    }

    #[test]
    fn true_cardinal_when_east_face_is_north() {
        assert_eq!(
            WallSide::East.true_cardinal(WallSide::East),
            WallSide::North
        );
        assert_eq!(
            WallSide::South.true_cardinal(WallSide::East),
            WallSide::East
        );
        assert_eq!(
            WallSide::West.true_cardinal(WallSide::East),
            WallSide::South
        );
        assert_eq!(
            WallSide::North.true_cardinal(WallSide::East),
            WallSide::West
        );
    }

    #[test]
    fn from_true_cardinal_roundtrip() {
        for north in WallSide::ALL {
            for true_dir in WallSide::ALL {
                let geo = WallSide::from_true_cardinal(true_dir, north);
                assert_eq!(geo.true_cardinal(north), true_dir);
            }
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
