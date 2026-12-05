//! Thin print DTOs — built from Workspace in apps/web, no Bevy.

use glam::Vec2;

/// ISO paper size, always used in landscape for plan prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaperSize {
    #[default]
    A4,
    A3,
}

impl PaperSize {
    /// Landscape width × height in PDF points (1 pt = 1/72 in).
    pub fn page_size_pt(self) -> (f32, f32) {
        match self {
            Self::A4 => (841.89, 595.28),
            Self::A3 => (1190.55, 841.89),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::A3 => "A3",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrintMode {
    #[default]
    Vector,
    BlueprintCapture,
}

impl PrintMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Vector => "Vector plan",
            Self::BlueprintCapture => "Blueprint capture",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrintOptions {
    pub paper: PaperSize,
    pub mode: PrintMode,
    pub include_furniture: bool,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            paper: PaperSize::A4,
            mode: PrintMode::Vector,
            include_furniture: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintWallSide {
    South,
    North,
    West,
    East,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintOpening {
    pub wall: PrintWallSide,
    pub offset: f32,
    pub width: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintRoom {
    pub name: String,
    pub origin_x: f32,
    pub origin_z: f32,
    pub width: f32,
    pub depth: f32,
    pub wall_thickness: f32,
    pub openings: Vec<PrintOpening>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintPlanWall {
    pub start: Vec2,
    pub end: Vec2,
    pub thickness: f32,
    /// Opening gaps along the wall centerline: (along_m, width_m).
    pub openings: Vec<(f32, f32)>,
}

/// Yaw-aware furniture floor AABB (x = world X, y = world Z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrintFootprint {
    pub min: Vec2,
    pub max: Vec2,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrintSnapshot {
    pub project_name: String,
    pub date_label: String,
    pub rooms: Vec<PrintRoom>,
    pub plan_walls: Vec<PrintPlanWall>,
    pub furniture: Vec<PrintFootprint>,
}

impl PrintSnapshot {
    pub fn has_layout(&self) -> bool {
        !self.rooms.is_empty() || !self.plan_walls.is_empty()
    }
}
