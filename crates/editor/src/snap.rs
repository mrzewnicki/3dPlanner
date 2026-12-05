use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapSettings {
    pub enabled: bool,
    /// Grid cell size in meters.
    pub grid_size: f32,
    pub wall_snap: bool,
    /// Max distance (m) to pull toward a wall face.
    pub wall_snap_distance: f32,
    /// Snap to mathematical room boundaries (open-space zone edges).
    #[serde(default = "default_true")]
    pub room_boundary_snap: bool,
    /// Align edges to nearby furniture footprints.
    #[serde(default = "default_true")]
    pub furniture_align: bool,
    /// Max distance (m) to pull toward another piece's edge.
    #[serde(default = "default_align_distance")]
    pub furniture_align_distance: f32,
    /// Show translucent distance guides while dragging furniture.
    #[serde(default = "default_true")]
    pub show_guides: bool,
    /// Show dashed distance guides to mathematical room boundaries.
    #[serde(default = "default_true")]
    pub show_room_boundary_guides: bool,
    /// Show collinear alignment guides between furniture edges.
    #[serde(default = "default_true")]
    pub show_alignment_guides: bool,
}

fn default_true() -> bool {
    true
}

fn default_align_distance() -> f32 {
    0.05
}

impl Default for SnapSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            grid_size: 0.05,
            wall_snap: true,
            wall_snap_distance: 0.05,
            room_boundary_snap: true,
            furniture_align: true,
            furniture_align_distance: 0.05,
            show_guides: true,
            show_room_boundary_guides: true,
            show_alignment_guides: true,
        }
    }
}
