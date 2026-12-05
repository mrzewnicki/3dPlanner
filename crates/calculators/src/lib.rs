//! Pure 2D surface area, polygon clipping, tile layout, offcut reuse, and aesthetic analysis crate.
//!
//! 100% Bevy-free and WASM-compatible.

pub mod aesthetics;
pub mod surface;
pub mod tiling;

pub use aesthetics::{AestheticWarningZone, WarningSeverity, analyze_tile_aesthetics};
pub use surface::{
    CutoutKind, EdgeMeasurement, SurfaceMetrics, SurfaceOpening, SurfacePolygon2D, SurfacePreset,
    polygon_area, polygon_area_signed, polygon_perimeter,
};
pub use tiling::{
    PlacedTile, PlacedTileKind, TileCalculationResult, TileConfig, TileLayoutSummary, TilePattern,
    TileShape, calculate_tile_layout,
};
