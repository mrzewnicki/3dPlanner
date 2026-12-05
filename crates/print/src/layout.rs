//! World (meters, XZ) → PDF page (points, bottom-left origin) mapping.

use glam::Vec2;

use crate::snapshot::{PaperSize, PrintSnapshot};
use crate::PrintError;

/// ~12 mm margins in PDF points.
pub const MARGIN_PT: f32 = 34.02;
/// Reserved band above the bottom margin for the title block.
pub const TITLE_BLOCK_PT: f32 = 36.0;

#[derive(Debug, Clone, Copy)]
pub struct PageLayout {
    pub page_w: f32,
    pub page_h: f32,
    pub content_min_x: f32,
    pub content_max_x: f32,
    pub content_min_y: f32,
    pub content_max_y: f32,
    /// PDF points per world meter.
    pub pt_per_m: f32,
    /// World AABB used for the fit (x=X, y=Z).
    pub world_min: Vec2,
    pub world_max: Vec2,
    /// Approximate printed scale 1:N (nearest integer ≥ 1).
    pub scale_ratio_n: u32,
}

/// Axis-aligned bounds of rooms, plan walls, and optional furniture (world XZ).
pub fn layout_aabb(snapshot: &PrintSnapshot) -> Result<Vec2Bounds, PrintError> {
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    let mut any = false;

    for room in &snapshot.rooms {
        let hw = room.width * 0.5;
        let hd = room.depth * 0.5;
        // Include dimension offset so labels fit.
        let pad = 0.45;
        min = min.min(Vec2::new(room.origin_x - hw - pad, room.origin_z - hd - pad));
        max = max.max(Vec2::new(room.origin_x + hw + pad, room.origin_z + hd + pad));
        any = true;
    }
    for wall in &snapshot.plan_walls {
        let half_t = wall.thickness.max(0.05) * 0.5;
        min = min.min(wall.start - Vec2::splat(half_t));
        min = min.min(wall.end - Vec2::splat(half_t));
        max = max.max(wall.start + Vec2::splat(half_t));
        max = max.max(wall.end + Vec2::splat(half_t));
        any = true;
    }
    for foot in &snapshot.furniture {
        min = min.min(foot.min);
        max = max.max(foot.max);
        any = true;
    }

    if !any || !min.is_finite() || !max.is_finite() {
        return Err(PrintError::EmptyLayout);
    }
    // Degenerate → pad to 1 m square.
    if (max.x - min.x) < 0.2 {
        let c = (min.x + max.x) * 0.5;
        min.x = c - 0.5;
        max.x = c + 0.5;
    }
    if (max.y - min.y) < 0.2 {
        let c = (min.y + max.y) * 0.5;
        min.y = c - 0.5;
        max.y = c + 0.5;
    }
    Ok(Vec2Bounds { min, max })
}

#[derive(Debug, Clone, Copy)]
pub struct Vec2Bounds {
    pub min: Vec2,
    pub max: Vec2,
}

impl PageLayout {
    pub fn fit(bounds: Vec2Bounds, paper: PaperSize) -> Result<Self, PrintError> {
        let (page_w, page_h) = paper.page_size_pt();
        if page_w <= 0.0 || page_h <= 0.0 {
            return Err(PrintError::InvalidPaper);
        }
        let content_min_x = MARGIN_PT;
        let content_max_x = page_w - MARGIN_PT;
        let content_min_y = MARGIN_PT + TITLE_BLOCK_PT;
        let content_max_y = page_h - MARGIN_PT;
        let avail_w = (content_max_x - content_min_x).max(1.0);
        let avail_h = (content_max_y - content_min_y).max(1.0);

        let world_w = (bounds.max.x - bounds.min.x).max(0.2);
        let world_h = (bounds.max.y - bounds.min.y).max(0.2);
        let pt_per_m = (avail_w / world_w).min(avail_h / world_h);

        // N ≈ world_m / paper_m ; paper_m = pt / 72 * 0.0254
        let scale_n = (72.0 / (pt_per_m * 0.0254)).round().max(1.0) as u32;

        Ok(Self {
            page_w,
            page_h,
            content_min_x,
            content_max_x,
            content_min_y,
            content_max_y,
            pt_per_m,
            world_min: bounds.min,
            world_max: bounds.max,
            scale_ratio_n: scale_n,
        })
    }

    /// Content rectangle center in page points.
    pub fn content_center(self) -> (f32, f32) {
        (
            (self.content_min_x + self.content_max_x) * 0.5,
            (self.content_min_y + self.content_max_y) * 0.5,
        )
    }

    pub fn world_center(self) -> Vec2 {
        (self.world_min + self.world_max) * 0.5
    }
}

/// Map world (x, z) meters to PDF page points (origin bottom-left).
/// World +Z maps upward on the page (north-up plan).
pub fn world_to_page(layout: &PageLayout, world_x: f32, world_z: f32) -> (f32, f32) {
    let wc = layout.world_center();
    let (cx, cy) = layout.content_center();
    let px = cx + (world_x - wc.x) * layout.pt_per_m;
    let py = cy + (world_z - wc.y) * layout.pt_per_m;
    (px, py)
}
