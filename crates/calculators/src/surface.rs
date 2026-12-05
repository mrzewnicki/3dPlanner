//! 2D surface presets, openings/cutouts, area & perimeter metrics, and polygon clipping.

use glam::Vec2;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const EPS: f32 = 1e-5;
const AREA_EPS: f32 = 1e-6;

/// Parametric or custom 2D surface shape preset (dimensions in meters).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SurfacePreset {
    Rectangle {
        width: f32,
        height: f32,
    },
    Square {
        side: f32,
    },
    LShape {
        width: f32,
        height: f32,
        leg_width: f32,
        leg_height: f32,
    },
    UShape {
        width: f32,
        height: f32,
        left_leg: f32,
        right_leg: f32,
        base_height: f32,
    },
    TShape {
        width: f32,
        height: f32,
        stem_width: f32,
        top_height: f32,
    },
    Trapezoid {
        bottom_width: f32,
        top_width: f32,
        height: f32,
        top_offset: f32,
    },
    Circle {
        radius: f32,
        segments: u32,
    },
    CustomPolygon {
        vertices: Vec<Vec2>,
    },
}

impl Default for SurfacePreset {
    fn default() -> Self {
        Self::Rectangle {
            width: 4.0,
            height: 2.7,
        }
    }
}

impl SurfacePreset {
    /// Human-readable name for UI selectors.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Rectangle { .. } => "Rectangle",
            Self::Square { .. } => "Square",
            Self::LShape { .. } => "L-Shape",
            Self::UShape { .. } => "U-Shape",
            Self::TShape { .. } => "T-Shape",
            Self::Trapezoid { .. } => "Trapezoid / Sloped",
            Self::Circle { .. } => "Circle",
            Self::CustomPolygon { .. } => "Custom Polygon",
        }
    }

    /// Returns all available preset variants initialized with default dimensions.
    pub fn all_presets() -> Vec<Self> {
        vec![
            Self::Rectangle {
                width: 4.0,
                height: 2.7,
            },
            Self::Square { side: 3.0 },
            Self::LShape {
                width: 4.5,
                height: 3.5,
                leg_width: 2.0,
                leg_height: 1.8,
            },
            Self::UShape {
                width: 5.0,
                height: 3.5,
                left_leg: 1.2,
                right_leg: 1.2,
                base_height: 1.5,
            },
            Self::TShape {
                width: 4.5,
                height: 3.5,
                stem_width: 1.8,
                top_height: 1.4,
            },
            Self::Trapezoid {
                bottom_width: 4.0,
                top_width: 2.4,
                height: 2.7,
                top_offset: 0.8,
            },
            Self::Circle {
                radius: 1.8,
                segments: 32,
            },
            Self::CustomPolygon {
                vertices: vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(4.0, 0.0),
                    Vec2::new(4.0, 2.5),
                    Vec2::new(2.0, 3.2),
                    Vec2::new(0.0, 2.5),
                ],
            },
        ]
    }

    /// Returns a fresh instance of the same preset kind with clean default parameters.
    pub fn with_default_params(&self) -> Self {
        match self {
            Self::Rectangle { .. } => Self::Rectangle {
                width: 4.0,
                height: 2.7,
            },
            Self::Square { .. } => Self::Square { side: 3.0 },
            Self::LShape { .. } => Self::LShape {
                width: 4.5,
                height: 3.5,
                leg_width: 2.0,
                leg_height: 1.8,
            },
            Self::UShape { .. } => Self::UShape {
                width: 5.0,
                height: 3.5,
                left_leg: 1.2,
                right_leg: 1.2,
                base_height: 1.5,
            },
            Self::TShape { .. } => Self::TShape {
                width: 4.5,
                height: 3.5,
                stem_width: 1.8,
                top_height: 1.4,
            },
            Self::Trapezoid { .. } => Self::Trapezoid {
                bottom_width: 4.0,
                top_width: 2.4,
                height: 2.7,
                top_offset: 0.8,
            },
            Self::Circle { .. } => Self::Circle {
                radius: 1.8,
                segments: 32,
            },
            Self::CustomPolygon { .. } => Self::CustomPolygon {
                vertices: vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(4.0, 0.0),
                    Vec2::new(4.0, 2.5),
                    Vec2::new(2.0, 3.2),
                    Vec2::new(0.0, 2.5),
                ],
            },
        }
    }

    /// Checks whether two presets share the same enum variant discriminant.
    pub fn same_variant(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// Converts any parametric preset into an editable `CustomPolygon` with its current vertices.
    pub fn to_custom_polygon(&self) -> Self {
        Self::CustomPolygon {
            vertices: self.to_vertices(),
        }
    }

    /// Generates counter-clockwise 2D vertices in meters with local origin at `(0.0, 0.0)`.
    pub fn to_vertices(&self) -> Vec<Vec2> {
        match *self {
            Self::Rectangle { width, height } => {
                let w = width.max(0.01);
                let h = height.max(0.01);
                vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(w, 0.0),
                    Vec2::new(w, h),
                    Vec2::new(0.0, h),
                ]
            }
            Self::Square { side } => {
                let s = side.max(0.01);
                vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(s, 0.0),
                    Vec2::new(s, s),
                    Vec2::new(0.0, s),
                ]
            }
            Self::LShape {
                width,
                height,
                leg_width,
                leg_height,
            } => {
                let w = width.max(0.02);
                let h = height.max(0.02);
                let lw = leg_width.clamp(0.01, w - 0.01);
                let lh = leg_height.clamp(0.01, h - 0.01);
                vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(w, 0.0),
                    Vec2::new(w, lh),
                    Vec2::new(lw, lh),
                    Vec2::new(lw, h),
                    Vec2::new(0.0, h),
                ]
            }
            Self::UShape {
                width,
                height,
                left_leg,
                right_leg,
                base_height,
            } => {
                let w = width.max(0.03);
                let h = height.max(0.02);
                let ll = left_leg.clamp(0.01, w * 0.45);
                let rl = right_leg.clamp(0.01, w * 0.45);
                let bh = base_height.clamp(0.01, h - 0.01);
                vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(w, 0.0),
                    Vec2::new(w, h),
                    Vec2::new(w - rl, h),
                    Vec2::new(w - rl, bh),
                    Vec2::new(ll, bh),
                    Vec2::new(ll, h),
                    Vec2::new(0.0, h),
                ]
            }
            Self::TShape {
                width,
                height,
                stem_width,
                top_height,
            } => {
                let w = width.max(0.03);
                let h = height.max(0.02);
                let sw = stem_width.clamp(0.01, w - 0.01);
                let th = top_height.clamp(0.01, h - 0.01);
                let stem_x0 = (w - sw) * 0.5;
                let stem_x1 = stem_x0 + sw;
                let stem_h = h - th;
                vec![
                    Vec2::new(stem_x0, 0.0),
                    Vec2::new(stem_x1, 0.0),
                    Vec2::new(stem_x1, stem_h),
                    Vec2::new(w, stem_h),
                    Vec2::new(w, h),
                    Vec2::new(0.0, h),
                    Vec2::new(0.0, stem_h),
                    Vec2::new(stem_x0, stem_h),
                ]
            }
            Self::Trapezoid {
                bottom_width,
                top_width,
                height,
                top_offset,
            } => {
                let bw = bottom_width.max(0.01);
                let tw = top_width.max(0.01);
                let h = height.max(0.01);
                // Shift X if top_offset is negative so bounding box min is always at (0.0, 0.0)
                let shift_x = (-top_offset).max(0.0);
                vec![
                    Vec2::new(shift_x, 0.0),
                    Vec2::new(shift_x + bw, 0.0),
                    Vec2::new(shift_x + top_offset + tw, h),
                    Vec2::new(shift_x + top_offset, h),
                ]
            }
            Self::Circle { radius, segments } => {
                let r = radius.max(0.01);
                let segs = segments.clamp(8, 256);
                let center = Vec2::new(r, r);
                (0..segs)
                    .map(|i| {
                        let angle = (i as f32 / segs as f32) * std::f32::consts::TAU;
                        center + Vec2::new(angle.cos() * r, angle.sin() * r)
                    })
                    .collect()
            }
            Self::CustomPolygon { ref vertices } => vertices.clone(),
        }
    }
}

/// Kind of cutout / obstacle subtracted from a surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CutoutKind {
    #[default]
    Door,
    Window,
    Niche,
    Custom,
}

impl CutoutKind {
    pub const ALL: [Self; 4] = [Self::Door, Self::Window, Self::Niche, Self::Custom];

    pub fn all() -> &'static [Self] {
        &Self::ALL
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Door => "Door",
            Self::Window => "Window",
            Self::Niche => "Niche",
            Self::Custom => "Custom",
        }
    }
}

/// An opening or cutout subtracted from the main surface polygon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurfaceOpening {
    pub id: String,
    pub name: String,
    pub kind: CutoutKind,
    pub offset: Vec2,
    pub width: f32,
    pub height: f32,
    pub custom_polygon: Option<Vec<Vec2>>,
}

impl Default for SurfaceOpening {
    fn default() -> Self {
        Self::door(Vec2::new(0.5, 0.0), 0.9, 2.0)
    }
}

impl SurfaceOpening {
    /// Creates a new rectangular opening of the given kind.
    pub fn new(
        kind: CutoutKind,
        name: impl Into<String>,
        offset: Vec2,
        width: f32,
        height: f32,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            kind,
            offset,
            width: width.max(0.01),
            height: height.max(0.01),
            custom_polygon: None,
        }
    }

    /// Creates a standard door cutout at `offset` with `width` and `height` in meters.
    pub fn door(offset: Vec2, width: f32, height: f32) -> Self {
        Self::new(CutoutKind::Door, "Door", offset, width, height)
    }

    /// Creates a window cutout at `offset` with `width` and `height` in meters.
    pub fn window(offset: Vec2, width: f32, height: f32) -> Self {
        Self::new(CutoutKind::Window, "Window", offset, width, height)
    }

    /// Creates a wall/floor niche cutout at `offset` with `width` and `height` in meters.
    pub fn niche(offset: Vec2, width: f32, height: f32) -> Self {
        Self::new(CutoutKind::Niche, "Niche", offset, width, height)
    }

    /// Creates a custom polygonal cutout relative to `offset`.
    pub fn custom(name: impl Into<String>, offset: Vec2, vertices: Vec<Vec2>) -> Self {
        let bounds = polygon_bounds(&vertices);
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            kind: CutoutKind::Custom,
            offset,
            width: bounds.width().max(0.01),
            height: bounds.depth().max(0.01),
            custom_polygon: Some(vertices),
        }
    }

    /// Returns the counter-clockwise 2D polygon vertices of this opening in surface space.
    pub fn polygon(&self) -> Vec<Vec2> {
        if let Some(ref poly) = self.custom_polygon
            && poly.len() >= 3
        {
            let translated: Vec<Vec2> = poly.iter().map(|&p| p + self.offset).collect();
            return ensure_ccw(&translated);
        }
        let w = self.width.max(0.01);
        let h = self.height.max(0.01);
        vec![
            self.offset,
            self.offset + Vec2::new(w, 0.0),
            self.offset + Vec2::new(w, h),
            self.offset + Vec2::new(0.0, h),
        ]
    }
}

/// Measurement of a single polygon edge segment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EdgeMeasurement {
    pub start: Vec2,
    pub end: Vec2,
    pub length_m: f32,
}

/// Computed area, perimeter, bounding box, and validation metrics for a 2D surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurfaceMetrics {
    pub gross_area_m2: f32,
    pub cutouts_area_m2: f32,
    pub net_area_m2: f32,
    pub outer_perimeter_m: f32,
    pub cutouts_perimeter_m: f32,
    pub bounds: geometry::Aabb2,
    pub edges: Vec<EdgeMeasurement>,
    pub is_valid: bool,
    pub validation_warning: Option<String>,
}

/// Resolved 2D surface polygon with outer boundary and inner cutout loops.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SurfacePolygon2D {
    pub outer: Vec<Vec2>,
    pub cutouts: Vec<Vec<Vec2>>,
}

impl SurfacePolygon2D {
    /// Constructs a `SurfacePolygon2D` from a preset and a slice of openings.
    pub fn from_preset_and_openings(preset: &SurfacePreset, openings: &[SurfaceOpening]) -> Self {
        Self {
            outer: preset.to_vertices(),
            cutouts: openings.iter().map(SurfaceOpening::polygon).collect(),
        }
    }

    /// Computes gross/cutout/net area, perimeters, edge lengths, bounding box, and geometry validation.
    pub fn compute_metrics(&self) -> SurfaceMetrics {
        let gross_area_m2 = polygon_area(&self.outer);
        let outer_perimeter_m = polygon_perimeter(&self.outer);
        let cutouts_perimeter_m: f32 = self.cutouts.iter().map(|c| polygon_perimeter(c)).sum();
        let bounds = polygon_bounds(&self.outer);

        let mut edges = Vec::with_capacity(self.outer.len());
        if self.outer.len() >= 2 {
            for i in 0..self.outer.len() {
                let start = self.outer[i];
                let end = self.outer[(i + 1) % self.outer.len()];
                edges.push(EdgeMeasurement {
                    start,
                    end,
                    length_m: start.distance(end),
                });
            }
        }

        let has_min_vertices = self.outer.len() >= 3;
        let has_degenerate_outer_edge = edges.iter().any(|e| e.length_m < 1e-4)
            || has_zero_angle_spike(&self.outer);
        let outer_self_intersects =
            self.outer.len() >= 4 && polygon_is_self_intersecting(&self.outer);
        let has_positive_area = gross_area_m2 > AREA_EPS;

        // Compute effective cutout area clipped inside the outer polygon (and deduplicated across overlapping cutouts)
        let mut cutouts_area_m2 = 0.0;
        let mut cutout_protrudes = false;
        let mut cutout_invalid = false;

        if has_min_vertices && has_positive_area && !outer_self_intersects {
            let outer_only = Self {
                outer: self.outer.clone(),
                cutouts: Vec::new(),
            };
            let mut processed_cutouts: Vec<Vec<Vec2>> = Vec::with_capacity(self.cutouts.len());

            for cutout in &self.cutouts {
                let raw_area = polygon_area(cutout);
                if cutout.len() < 3
                    || raw_area <= AREA_EPS
                    || has_degenerate_edge(cutout)
                    || polygon_is_self_intersecting(cutout)
                {
                    cutout_invalid = true;
                    continue;
                }

                // Check if cutout is fully inside the outer polygon
                let all_verts_inside = cutout
                    .iter()
                    .all(|&pt| point_in_or_on_polygon(pt, &self.outer));
                let clipped_in_outer = outer_only.clip_polygon_with_outer(cutout);
                let area_in_outer: f32 = clipped_in_outer.iter().map(|p| polygon_area(p)).sum();

                if !all_verts_inside || (area_in_outer + 1e-3 < raw_area) {
                    cutout_protrudes = true;
                }

                // Subtract already-processed cutouts so overlapping cutouts are not double-counted
                let mut net_cutout_frags = clipped_in_outer;
                for prev in &processed_cutouts {
                    net_cutout_frags = subtract_polygon_from_fragments(&net_cutout_frags, prev);
                }
                let effective_area: f32 = net_cutout_frags.iter().map(|p| polygon_area(p)).sum();
                cutouts_area_m2 += effective_area;
                processed_cutouts.push(cutout.clone());
            }
        } else {
            cutouts_area_m2 = self.cutouts.iter().map(|c| polygon_area(c)).sum();
        }

        let net_area_m2 = (gross_area_m2 - cutouts_area_m2).max(0.0);

        let (is_valid, validation_warning) = if !has_min_vertices {
            (
                false,
                Some("Surface polygon requires at least 3 non-collinear vertices.".to_string()),
            )
        } else if has_degenerate_outer_edge {
            (
                false,
                Some("Surface polygon contains zero-length or degenerate edges.".to_string()),
            )
        } else if outer_self_intersects {
            (
                false,
                Some("Surface polygon has self-intersecting edges.".to_string()),
            )
        } else if !has_positive_area {
            (
                false,
                Some("Surface polygon requires at least 3 non-collinear vertices.".to_string()),
            )
        } else if cutout_invalid {
            (
                false,
                Some("One or more cutouts have degenerate or self-intersecting edges.".to_string()),
            )
        } else if cutout_protrudes {
            (
                false,
                Some("One or more cutouts protrude outside the surface boundary.".to_string()),
            )
        } else {
            (true, None)
        };

        SurfaceMetrics {
            gross_area_m2,
            cutouts_area_m2,
            net_area_m2,
            outer_perimeter_m,
            cutouts_perimeter_m,
            bounds,
            edges,
            is_valid,
            validation_warning,
        }
    }

    /// Ear-clipping triangulation of the outer boundary (supports concave shapes).
    pub fn triangulate_outer(&self) -> Vec<[Vec2; 3]> {
        triangulate_polygon(&self.outer)
    }

    /// Decomposes the outer polygon into non-overlapping convex polygons (Hertel-Mehlhorn).
    pub fn decompose_outer_convex(&self) -> Vec<Vec<Vec2>> {
        decompose_into_convex_polygons(&self.outer)
    }

    /// Returns `true` if `pt` lies inside (or on the boundary of) `outer` and not strictly inside any cutout.
    pub fn contains_point(&self, pt: Vec2) -> bool {
        point_in_or_on_polygon(pt, &self.outer)
            && !self
                .cutouts
                .iter()
                .any(|cutout| point_strictly_in_polygon(pt, cutout))
    }

    /// Returns `true` if all vertices and edges of `poly` lie inside `outer` and outside all `cutouts`.
    pub fn is_polygon_fully_inside(&self, poly: &[Vec2]) -> bool {
        if poly.len() < 3 || self.outer.len() < 3 {
            return false;
        }
        let poly_area = polygon_area(poly);
        if poly_area <= AREA_EPS {
            return false;
        }

        // 1. Every vertex of `poly` must lie inside or on `outer`, and not strictly inside any cutout.
        for &v in poly {
            if !point_in_or_on_polygon(v, &self.outer) {
                return false;
            }
            if self
                .cutouts
                .iter()
                .any(|cutout| point_strictly_in_polygon(v, cutout))
            {
                return false;
            }
        }

        // 2. Check edge midpoints and polygon centroid, and ensure no edge properly crosses `outer` or `cutouts`.
        let n = poly.len();
        let centroid = poly.iter().copied().fold(Vec2::ZERO, |acc, p| acc + p) / (n as f32);
        if !self.contains_point(centroid) {
            return false;
        }

        let outer_n = self.outer.len();
        for i in 0..n {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            let mid = (a + b) * 0.5;
            if !self.contains_point(mid) {
                return false;
            }

            // Check against outer edges for proper crossings
            for j in 0..outer_n {
                let oa = self.outer[j];
                let ob = self.outer[(j + 1) % outer_n];
                if segments_properly_cross(a, b, oa, ob) {
                    return false;
                }
            }

            // Check against cutout edges for proper crossings
            for cutout in &self.cutouts {
                let cn = cutout.len();
                if cn < 3 {
                    continue;
                }
                for j in 0..cn {
                    let ca = cutout[j];
                    let cb = cutout[(j + 1) % cn];
                    if segments_properly_cross(a, b, ca, cb) {
                        return false;
                    }
                }
            }
        }

        // 3. Ensure no outer vertex (e.g. reflex corner) or cutout vertex lies strictly inside `poly`.
        for &ov in &self.outer {
            if point_strictly_in_polygon(ov, poly) {
                return false;
            }
        }
        for cutout in &self.cutouts {
            if cutout.len() < 3 {
                continue;
            }
            for &cv in cutout {
                if point_strictly_in_polygon(cv, poly) {
                    return false;
                }
            }
            let c_centroid =
                cutout.iter().copied().fold(Vec2::ZERO, |acc, p| acc + p) / (cutout.len() as f32);
            if point_strictly_in_polygon(c_centroid, poly) {
                return false;
            }
        }

        true
    }

    /// Clips a convex polygon (such as a tile) against the outer surface boundary (which may be concave)
    /// and subtracts all inner cutouts, returning non-overlapping convex polygon fragments.
    pub fn clip_convex_polygon(&self, convex_poly: &[Vec2]) -> Vec<Vec<Vec2>> {
        if convex_poly.len() < 3 || self.outer.len() < 3 {
            return Vec::new();
        }

        let poly_bounds = polygon_bounds(convex_poly);
        let outer_bounds = polygon_bounds(&self.outer);
        if !poly_bounds.intersects(outer_bounds) {
            return Vec::new();
        }

        let poly_ccw = ensure_ccw(convex_poly);
        if polygon_area(&poly_ccw) <= AREA_EPS {
            return Vec::new();
        }

        // Fast path: if the convex polygon is completely inside the net surface, return it intact.
        if self.is_polygon_fully_inside(&poly_ccw) {
            return vec![poly_ccw];
        }

        // Step 1: Intersect `poly_ccw` with the outer polygon (decomposed into convex pieces).
        let mut fragments = self.clip_polygon_with_outer(&poly_ccw);
        if fragments.is_empty() {
            return Vec::new();
        }

        // Step 2: Subtract every cutout from the fragments.
        for cutout in &self.cutouts {
            if cutout.len() < 3 || polygon_area(cutout) <= AREA_EPS {
                continue;
            }
            fragments = subtract_polygon_from_fragments(&fragments, cutout);
            if fragments.is_empty() {
                break;
            }
        }

        fragments
    }

    /// Clips a polygon (convex or general) against `self.outer` without subtracting cutouts.
    fn clip_polygon_with_outer(&self, poly: &[Vec2]) -> Vec<Vec<Vec2>> {
        let outer_pieces = decompose_into_convex_polygons(&self.outer);
        let subject_pieces = if is_polygon_convex(poly) {
            vec![ensure_ccw(poly)]
        } else {
            decompose_into_convex_polygons(poly)
        };

        let mut result = Vec::new();
        for subj in &subject_pieces {
            let subj_bounds = polygon_bounds(subj);
            for outer_conv in &outer_pieces {
                let outer_bounds = polygon_bounds(outer_conv);
                if !subj_bounds.intersects(outer_bounds) {
                    continue;
                }
                let clipped = clip_convex_against_convex(subj, outer_conv);
                let cleaned = clean_polygon_vertices(&clipped);
                if cleaned.len() >= 3 && polygon_area(&cleaned) > AREA_EPS {
                    result.push(cleaned);
                }
            }
        }
        result
    }
}

/// Signed shoelace area of a 2D polygon (positive for CCW, negative for CW).
pub fn polygon_area_signed(pts: &[Vec2]) -> f32 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += a.x * b.y - b.x * a.y;
    }
    0.5 * sum
}

/// Unsigned area ($m^2$) of a 2D polygon.
pub fn polygon_area(pts: &[Vec2]) -> f32 {
    polygon_area_signed(pts).abs()
}

/// Total perimeter ($m$) of a closed 2D polygon.
pub fn polygon_perimeter(pts: &[Vec2]) -> f32 {
    if pts.len() < 2 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += a.distance(b);
    }
    sum
}

// ============================================================================
// Internal computational geometry helpers
// ============================================================================

fn polygon_bounds(pts: &[Vec2]) -> geometry::Aabb2 {
    if pts.is_empty() {
        return geometry::Aabb2 {
            min: Vec2::ZERO,
            max: Vec2::ZERO,
        };
    }
    let mut min = pts[0];
    let mut max = pts[0];
    for &p in &pts[1..] {
        min = min.min(p);
        max = max.max(p);
    }
    geometry::Aabb2 { min, max }
}

fn ensure_ccw(pts: &[Vec2]) -> Vec<Vec2> {
    let mut out = pts.to_vec();
    if polygon_area_signed(&out) < 0.0 {
        out.reverse();
    }
    out
}

fn clean_polygon_vertices(pts: &[Vec2]) -> Vec<Vec2> {
    if pts.is_empty() {
        return Vec::new();
    }
    // 1. Remove consecutive duplicate vertices
    let mut dedup: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &p in pts {
        if dedup
            .last()
            .is_none_or(|&last| last.distance_squared(p) > EPS * EPS)
        {
            dedup.push(p);
        }
    }
    if dedup.len() >= 2
        && dedup
            .first()
            .unwrap()
            .distance_squared(*dedup.last().unwrap())
            <= EPS * EPS
    {
        dedup.pop();
    }
    if dedup.len() < 3 {
        return Vec::new();
    }

    // 2. Remove redundant collinear vertices along edges
    let mut cleaned = Vec::with_capacity(dedup.len());
    let n = dedup.len();
    for i in 0..n {
        let prev = dedup[(i + n - 1) % n];
        let curr = dedup[i];
        let next = dedup[(i + 1) % n];
        let v1 = curr - prev;
        let v2 = next - curr;
        let l1 = v1.length();
        let l2 = v2.length();
        if l1 <= EPS || l2 <= EPS {
            continue;
        }
        let cross = v1.perp_dot(v2) / (l1 * l2);
        let dot = v1.dot(v2) / (l1 * l2);
        // If collinear and continuing in the same direction (or folding back), drop `curr`
        if cross.abs() <= 1e-4 && dot > 0.0 {
            continue;
        }
        cleaned.push(curr);
    }
    cleaned
}

fn point_on_segment(pt: Vec2, a: Vec2, b: Vec2, tol: f32) -> bool {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq <= tol * tol {
        return pt.distance_squared(a) <= tol * tol;
    }
    let t = (pt - a).dot(ab) / len_sq;
    if !(0.0..=1.0).contains(&t) {
        return pt.distance_squared(a) <= tol * tol || pt.distance_squared(b) <= tol * tol;
    }
    let proj = a + ab * t;
    pt.distance_squared(proj) <= tol * tol
}

fn point_on_polygon_boundary(pt: Vec2, poly: &[Vec2], tol: f32) -> bool {
    if poly.len() < 2 {
        return false;
    }
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        if point_on_segment(pt, a, b, tol) {
            return true;
        }
    }
    false
}

fn ray_cast_inside(pt: Vec2, poly: &[Vec2]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let pi = poly[i];
        let pj = poly[j];
        if ((pi.y > pt.y) != (pj.y > pt.y))
            && (pt.x < (pj.x - pi.x) * (pt.y - pi.y) / (pj.y - pi.y) + pi.x)
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn point_in_or_on_polygon(pt: Vec2, poly: &[Vec2]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    if point_on_polygon_boundary(pt, poly, EPS) {
        return true;
    }
    ray_cast_inside(pt, poly)
}

fn point_strictly_in_polygon(pt: Vec2, poly: &[Vec2]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    if point_on_polygon_boundary(pt, poly, EPS) {
        return false;
    }
    ray_cast_inside(pt, poly)
}

fn has_degenerate_edge(poly: &[Vec2]) -> bool {
    if poly.len() < 3 {
        return true;
    }
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        if a.distance(b) < 1e-4 {
            return true;
        }
    }
    has_zero_angle_spike(poly)
}

fn has_zero_angle_spike(poly: &[Vec2]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let curr = poly[i];
        let next = poly[(i + 1) % n];
        let u = prev - curr;
        let v = next - curr;
        let lu = u.length();
        let lv = v.length();
        if lu > 1e-5 && lv > 1e-5 {
            let cos_theta = u.dot(v) / (lu * lv);
            if cos_theta > 1.0 - 1e-5 {
                return true;
            }
        }
    }
    false
}

/// Checks if two closed segments `[a1, a2]` and `[b1, b2]` intersect (including overlapping collinear segments).
fn segments_intersect_closed(a1: Vec2, a2: Vec2, b1: Vec2, b2: Vec2) -> bool {
    let d1 = (a2 - a1).perp_dot(b1 - a1);
    let d2 = (a2 - a1).perp_dot(b2 - a1);
    let d3 = (b2 - b1).perp_dot(a1 - b1);
    let d4 = (b2 - b1).perp_dot(a2 - b1);

    if ((d1 > EPS && d2 < -EPS) || (d1 < -EPS && d2 > EPS))
        && ((d3 > EPS && d4 < -EPS) || (d3 < -EPS && d4 > EPS))
    {
        return true;
    }

    if d1.abs() <= EPS && point_on_segment(b1, a1, a2, EPS) {
        return true;
    }
    if d2.abs() <= EPS && point_on_segment(b2, a1, a2, EPS) {
        return true;
    }
    if d3.abs() <= EPS && point_on_segment(a1, b1, b2, EPS) {
        return true;
    }
    if d4.abs() <= EPS && point_on_segment(a2, b1, b2, EPS) {
        return true;
    }

    false
}

/// Checks if two open segments `(a1, a2)` and `(b1, b2)` properly cross each other's interior.
fn segments_properly_cross(a1: Vec2, a2: Vec2, b1: Vec2, b2: Vec2) -> bool {
    let d1 = (a2 - a1).perp_dot(b1 - a1);
    let d2 = (a2 - a1).perp_dot(b2 - a1);
    let d3 = (b2 - b1).perp_dot(a1 - b1);
    let d4 = (b2 - b1).perp_dot(a2 - b1);

    ((d1 > EPS && d2 < -EPS) || (d1 < -EPS && d2 > EPS))
        && ((d3 > EPS && d4 < -EPS) || (d3 < -EPS && d4 > EPS))
}

/// Detects whether a closed polygon has any self-intersecting edges.
pub fn polygon_is_self_intersecting(pts: &[Vec2]) -> bool {
    let n = pts.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        let a1 = pts[i];
        let a2 = pts[(i + 1) % n];
        for j in (i + 1)..n {
            // Skip adjacent edges sharing a vertex
            if j == i || j == (i + 1) % n || i == (j + 1) % n {
                continue;
            }
            let b1 = pts[j];
            let b2 = pts[(j + 1) % n];
            if segments_intersect_closed(a1, a2, b1, b2) {
                return true;
            }
        }
    }
    false
}

/// Checks if a polygon is convex.
fn is_polygon_convex(pts: &[Vec2]) -> bool {
    let n = pts.len();
    if n < 3 {
        return false;
    }
    let mut has_pos = false;
    let mut has_neg = false;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let c = pts[(i + 2) % n];
        let cross = (b - a).perp_dot(c - b);
        if cross > EPS {
            has_pos = true;
        } else if cross < -EPS {
            has_neg = true;
        }
        if has_pos && has_neg {
            return false;
        }
    }
    true
}

fn point_in_triangle(pt: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let c1 = (b - a).perp_dot(pt - a);
    let c2 = (c - b).perp_dot(pt - b);
    let c3 = (a - c).perp_dot(pt - c);
    c1 >= -EPS && c2 >= -EPS && c3 >= -EPS
}

/// Triangulates a simple 2D polygon (convex or concave) using ear-clipping.
pub fn triangulate_polygon(poly: &[Vec2]) -> Vec<[Vec2; 3]> {
    let cleaned = clean_polygon_vertices(poly);
    if cleaned.len() < 3 {
        return Vec::new();
    }
    let verts = ensure_ccw(&cleaned);
    let n = verts.len();
    if n == 3 {
        return vec![[verts[0], verts[1], verts[2]]];
    }

    let mut indices: Vec<usize> = (0..n).collect();
    let mut triangles = Vec::with_capacity(n - 2);
    let mut max_iters = n * n * 2 + 16;

    while indices.len() > 3 && max_iters > 0 {
        max_iters -= 1;
        let m = indices.len();
        let mut ear_found = false;

        for i in 0..m {
            let prev_idx = indices[(i + m - 1) % m];
            let curr_idx = indices[i];
            let next_idx = indices[(i + 1) % m];

            let a = verts[prev_idx];
            let b = verts[curr_idx];
            let c = verts[next_idx];

            // Must be a convex corner in CCW order
            let cross = (b - a).perp_dot(c - b);
            if cross <= 1e-6 {
                continue;
            }

            // Ensure no other active vertex lies inside triangle (a, b, c)
            let mut contains_other = false;
            for &other_idx in &indices {
                if other_idx == prev_idx || other_idx == curr_idx || other_idx == next_idx {
                    continue;
                }
                let p = verts[other_idx];
                if point_in_triangle(p, a, b, c) {
                    contains_other = true;
                    break;
                }
            }

            if !contains_other {
                triangles.push([a, b, c]);
                indices.remove(i);
                ear_found = true;
                break;
            }
        }

        // Fallback if near-collinear edges prevented strict ear detection
        if !ear_found {
            let mut best_i = 0;
            let mut best_cross = f32::NEG_INFINITY;
            for i in 0..m {
                let a = verts[indices[(i + m - 1) % m]];
                let b = verts[indices[i]];
                let c = verts[indices[(i + 1) % m]];
                let cross = (b - a).perp_dot(c - b);
                if cross > best_cross {
                    best_cross = cross;
                    best_i = i;
                }
            }
            let prev_idx = indices[(best_i + m - 1) % m];
            let curr_idx = indices[best_i];
            let next_idx = indices[(best_i + 1) % m];
            let tri = [verts[prev_idx], verts[curr_idx], verts[next_idx]];
            if polygon_area(&tri) > AREA_EPS {
                triangles.push(tri);
            }
            indices.remove(best_i);
        }
    }

    if indices.len() == 3 {
        let tri = [verts[indices[0]], verts[indices[1]], verts[indices[2]]];
        if polygon_area(&tri) > AREA_EPS {
            triangles.push(tri);
        }
    }

    triangles
}

/// Decomposes a simple polygon (convex or concave) into convex polygons by ear-clipping
/// followed by Hertel-Mehlhorn diagonal removal.
fn decompose_into_convex_polygons(poly: &[Vec2]) -> Vec<Vec<Vec2>> {
    let cleaned = clean_polygon_vertices(poly);
    if cleaned.len() < 3 {
        return Vec::new();
    }
    let ccw = ensure_ccw(&cleaned);
    if is_polygon_convex(&ccw) {
        return vec![ccw];
    }

    let tris = triangulate_polygon(&ccw);
    let mut polys: Vec<Vec<Vec2>> = tris.into_iter().map(|t| t.to_vec()).collect();

    // Greedily merge adjacent convex polygons if their union across a shared diagonal is convex
    let mut merged_any = true;
    while merged_any {
        merged_any = false;
        'outer: for i in 0..polys.len() {
            for j in (i + 1)..polys.len() {
                if let Some(merged) = try_merge_convex_polygons(&polys[i], &polys[j]) {
                    polys[i] = merged;
                    polys.remove(j);
                    merged_any = true;
                    break 'outer;
                }
            }
        }
    }

    polys
}

/// Attempts to merge two CCW convex polygons `a` and `b` that share a directed edge in opposite orientations.
fn try_merge_convex_polygons(a: &[Vec2], b: &[Vec2]) -> Option<Vec<Vec2>> {
    let na = a.len();
    let nb = b.len();
    for ia in 0..na {
        let a0 = a[ia];
        let a1 = a[(ia + 1) % na];
        for ib in 0..nb {
            let b0 = b[ib];
            let b1 = b[(ib + 1) % nb];
            // Shared diagonal runs a0 -> a1 in `a` and b0 -> b1 in `b` where a0 == b1 and a1 == b0
            if a0.distance_squared(b1) <= EPS * EPS && a1.distance_squared(b0) <= EPS * EPS {
                let mut combined = Vec::with_capacity(na + nb - 2);
                // Walk `a` from (ia + 1) to ia
                for k in 1..na {
                    combined.push(a[(ia + k) % na]);
                }
                // Walk `b` from (ib + 1) to ib
                for k in 1..nb {
                    combined.push(b[(ib + k) % nb]);
                }
                let cleaned = clean_polygon_vertices(&combined);
                if cleaned.len() >= 3 && is_polygon_convex(&cleaned) {
                    return Some(cleaned);
                }
            }
        }
    }
    None
}

/// Clips a polygon against the left half-plane of directed line `edge_start -> edge_end`.
fn clip_polygon_half_plane(poly: &[Vec2], edge_start: Vec2, edge_end: Vec2) -> Vec<Vec2> {
    if poly.len() < 3 {
        return Vec::new();
    }
    let edge_dir = edge_end - edge_start;
    let mut out = Vec::with_capacity(poly.len() + 2);

    let signed_dist = |p: Vec2| edge_dir.perp_dot(p - edge_start);

    let mut prev = *poly.last().unwrap();
    let mut prev_dist = signed_dist(prev);

    for &curr in poly {
        let curr_dist = signed_dist(curr);
        let prev_in = prev_dist >= -EPS;
        let curr_in = curr_dist >= -EPS;

        if curr_in {
            if !prev_in {
                let denom = prev_dist - curr_dist;
                if denom.abs() > 1e-12 {
                    let t = prev_dist / denom;
                    out.push(prev + (curr - prev) * t.clamp(0.0, 1.0));
                }
            }
            out.push(curr);
        } else if prev_in {
            let denom = prev_dist - curr_dist;
            if denom.abs() > 1e-12 {
                let t = prev_dist / denom;
                out.push(prev + (curr - prev) * t.clamp(0.0, 1.0));
            }
        }

        prev = curr;
        prev_dist = curr_dist;
    }

    clean_polygon_vertices(&out)
}

/// Sutherland-Hodgman clipping of `subject` against a CCW convex polygon `clip_ccw`.
fn clip_convex_against_convex(subject: &[Vec2], clip_ccw: &[Vec2]) -> Vec<Vec2> {
    if subject.len() < 3 || clip_ccw.len() < 3 {
        return Vec::new();
    }
    let mut current = subject.to_vec();
    for i in 0..clip_ccw.len() {
        let a = clip_ccw[i];
        let b = clip_ccw[(i + 1) % clip_ccw.len()];
        current = clip_polygon_half_plane(&current, a, b);
        if current.len() < 3 {
            return Vec::new();
        }
    }
    current
}

/// Subtracts a general polygon `cutout` from a list of convex polygon fragments,
/// returning a new list of non-overlapping convex polygon fragments.
fn subtract_polygon_from_fragments(fragments: &[Vec<Vec2>], cutout: &[Vec2]) -> Vec<Vec<Vec2>> {
    let cutout_pieces = decompose_into_convex_polygons(cutout);
    if cutout_pieces.is_empty() {
        return fragments.to_vec();
    }

    let mut current_fragments = fragments.to_vec();

    for cut_conv in &cutout_pieces {
        let cut_bounds = polygon_bounds(cut_conv);
        let mut next_fragments = Vec::with_capacity(current_fragments.len() + 4);

        for frag in current_fragments {
            let frag_bounds = polygon_bounds(&frag);
            if !frag_bounds.intersects(cut_bounds) {
                next_fragments.push(frag);
                continue;
            }

            // Check if the intersection between `frag` and `cut_conv` has non-zero area
            let intersection = clip_convex_against_convex(&frag, cut_conv);
            if intersection.len() < 3 || polygon_area(&intersection) <= AREA_EPS {
                next_fragments.push(frag);
                continue;
            }

            // Partition `frag` against each directed CCW edge (a -> b) of `cut_conv`:
            // - Exterior of `cut_conv` for this edge is the left half-plane of (b -> a).
            // - Interior continuation is the left half-plane of (a -> b).
            let mut remainder = frag;
            for i in 0..cut_conv.len() {
                let a = cut_conv[i];
                let b = cut_conv[(i + 1) % cut_conv.len()];

                let outside_piece = clip_polygon_half_plane(&remainder, b, a);
                if outside_piece.len() >= 3 && polygon_area(&outside_piece) > AREA_EPS {
                    next_fragments.push(outside_piece);
                }

                remainder = clip_polygon_half_plane(&remainder, a, b);
                if remainder.len() < 3 || polygon_area(&remainder) <= AREA_EPS {
                    break;
                }
            }
        }

        current_fragments = next_fragments;
        if current_fragments.is_empty() {
            break;
        }
    }

    current_fragments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn preset_rectangle_and_square_metrics() {
        let rect_surf = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::Rectangle {
                width: 4.0,
                height: 2.7,
            },
            &[],
        );
        let m = rect_surf.compute_metrics();
        assert!(m.is_valid);
        assert!(m.validation_warning.is_none());
        assert!(approx_eq(m.gross_area_m2, 10.8, 1e-4));
        assert!(approx_eq(m.net_area_m2, 10.8, 1e-4));
        assert!(approx_eq(m.outer_perimeter_m, 13.4, 1e-4));
        assert_eq!(m.edges.len(), 4);

        let sq_surf =
            SurfacePolygon2D::from_preset_and_openings(&SurfacePreset::Square { side: 3.0 }, &[]);
        let sq_m = sq_surf.compute_metrics();
        assert!(sq_m.is_valid);
        assert!(approx_eq(sq_m.gross_area_m2, 9.0, 1e-4));
        assert!(approx_eq(sq_m.outer_perimeter_m, 12.0, 1e-4));
    }

    #[test]
    fn preset_l_u_t_trapezoid_circle_areas_and_perimeters() {
        // L-shape: 4.0 x 3.0 outer box, bottom leg height 1.0, left leg width 1.5
        // Area = 4.0 * 1.0 + 1.5 * (3.0 - 1.0) = 4.0 + 3.0 = 7.0 m²
        // Perimeter = 2 * (4.0 + 3.0) = 14.0 m
        let l_surf = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::LShape {
                width: 4.0,
                height: 3.0,
                leg_width: 1.5,
                leg_height: 1.0,
            },
            &[],
        );
        let lm = l_surf.compute_metrics();
        assert!(lm.is_valid);
        assert!(approx_eq(lm.gross_area_m2, 7.0, 1e-4));
        assert!(approx_eq(lm.outer_perimeter_m, 14.0, 1e-4));

        // U-shape: 5.0 x 3.0, left_leg = 1.0, right_leg = 1.0, base_height = 1.0
        // Area = 5.0 * 3.0 - (5.0 - 2.0) * (3.0 - 1.0) = 15.0 - 6.0 = 9.0 m²
        // Perimeter = 2*(5.0 + 3.0) + 2*(3.0 - 1.0) = 16.0 + 4.0 = 20.0 m
        let u_surf = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::UShape {
                width: 5.0,
                height: 3.0,
                left_leg: 1.0,
                right_leg: 1.0,
                base_height: 1.0,
            },
            &[],
        );
        let um = u_surf.compute_metrics();
        assert!(um.is_valid);
        assert!(approx_eq(um.gross_area_m2, 9.0, 1e-4));
        assert!(approx_eq(um.outer_perimeter_m, 20.0, 1e-4));

        // T-shape: width 4.0, height 3.0, stem_width 1.0, top_height 1.0
        // Area = 4.0 * 1.0 + 1.0 * (3.0 - 1.0) = 6.0 m²
        // Perimeter = 2 * (4.0 + 3.0) = 14.0 m
        let t_surf = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::TShape {
                width: 4.0,
                height: 3.0,
                stem_width: 1.0,
                top_height: 1.0,
            },
            &[],
        );
        let tm = t_surf.compute_metrics();
        assert!(tm.is_valid);
        assert!(approx_eq(tm.gross_area_m2, 6.0, 1e-4));
        assert!(approx_eq(tm.outer_perimeter_m, 14.0, 1e-4));

        // Trapezoid: bottom 4.0, top 2.0, height 2.0, top_offset 1.0
        // Area = 0.5 * (4.0 + 2.0) * 2.0 = 6.0 m²
        let trap_surf = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::Trapezoid {
                bottom_width: 4.0,
                top_width: 2.0,
                height: 2.0,
                top_offset: 1.0,
            },
            &[],
        );
        let trap_m = trap_surf.compute_metrics();
        assert!(trap_m.is_valid);
        assert!(approx_eq(trap_m.gross_area_m2, 6.0, 1e-4));

        // Circle: radius 2.0, 128 segments -> Area ≈ pi * 4.0 ≈ 12.56637
        let circle_surf = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::Circle {
                radius: 2.0,
                segments: 128,
            },
            &[],
        );
        let cm = circle_surf.compute_metrics();
        assert!(cm.is_valid);
        assert!(approx_eq(cm.gross_area_m2, std::f32::consts::PI * 4.0, 0.02));
        assert!(approx_eq(
            cm.outer_perimeter_m,
            std::f32::consts::TAU * 2.0,
            0.02
        ));
    }

    #[test]
    fn cutouts_subtraction_gross_vs_net_area() {
        let preset = SurfacePreset::Rectangle {
            width: 4.0,
            height: 2.7,
        };
        let door = SurfaceOpening::door(Vec2::new(0.5, 0.0), 0.9, 2.0); // 1.8 m²
        let window = SurfaceOpening::window(Vec2::new(2.0, 1.0), 1.2, 1.0); // 1.2 m²
        let surf = SurfacePolygon2D::from_preset_and_openings(&preset, &[door, window]);
        let m = surf.compute_metrics();

        assert!(m.is_valid, "warning: {:?}", m.validation_warning);
        assert!(approx_eq(m.gross_area_m2, 10.8, 1e-4));
        assert!(approx_eq(m.cutouts_area_m2, 3.0, 1e-4));
        assert!(approx_eq(m.net_area_m2, 7.8, 1e-4));
        assert!(approx_eq(m.cutouts_perimeter_m, 5.8 + 4.4, 1e-4));
    }

    #[test]
    fn self_intersection_and_out_of_bounds_cutout_detection() {
        // Bowtie / figure-8 self-intersecting polygon
        let bowtie = SurfacePolygon2D {
            outer: vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(2.0, 2.0),
                Vec2::new(2.0, 0.0),
                Vec2::new(0.0, 2.0),
            ],
            cutouts: Vec::new(),
        };
        let bm = bowtie.compute_metrics();
        assert!(!bm.is_valid);
        assert!(
            bm.validation_warning
                .as_deref()
                .unwrap_or("")
                .contains("self-intersecting")
        );

        // Cutout protruding outside the right wall
        let protruding = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::Rectangle {
                width: 3.0,
                height: 2.5,
            },
            &[SurfaceOpening::window(Vec2::new(2.5, 1.0), 1.0, 1.0)],
        );
        let pm = protruding.compute_metrics();
        assert!(!pm.is_valid);
        assert!(
            pm.validation_warning
                .as_deref()
                .unwrap_or("")
                .contains("protrude")
        );
        // Clipped cutout area inside the 3.0m wide wall is 0.5 * 1.0 = 0.5 m²
        assert!(approx_eq(pm.cutouts_area_m2, 0.5, 1e-4));
        assert!(approx_eq(pm.net_area_m2, 7.0, 1e-4));
    }

    #[test]
    fn clip_convex_polygon_on_convex_and_concave_l_shape_with_cutouts() {
        // L-Shape: 4.0 x 3.0, leg_width 2.0, leg_height 1.5 -> Area = 4.0*1.5 + 2.0*1.5 = 9.0 m²
        // Add a window cutout at (0.5, 0.25) of size 1.0 x 1.0 -> Cutout area = 1.0 m² -> Net area = 8.0 m²
        let surf = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::LShape {
                width: 4.0,
                height: 3.0,
                leg_width: 2.0,
                leg_height: 1.5,
            },
            &[SurfaceOpening::window(Vec2::new(0.5, 0.25), 1.0, 1.0)],
        );
        let metrics = surf.compute_metrics();
        assert!(metrics.is_valid);
        assert!(approx_eq(metrics.net_area_m2, 8.0, 1e-4));

        // 1. Tile completely inside the upper-left vertical leg [0.2, 1.2] x [1.8, 2.8] (area = 1.0 m²)
        let intact_tile = vec![
            Vec2::new(0.2, 1.8),
            Vec2::new(1.2, 1.8),
            Vec2::new(1.2, 2.8),
            Vec2::new(0.2, 2.8),
        ];
        assert!(surf.is_polygon_fully_inside(&intact_tile));
        let clipped_intact = surf.clip_convex_polygon(&intact_tile);
        assert_eq!(clipped_intact.len(), 1);
        assert!(approx_eq(polygon_area(&clipped_intact[0]), 1.0, 1e-4));

        // 2. Tile in the missing upper-right quadrant [2.5, 3.5] x [2.0, 2.8] -> completely outside L-shape
        let outside_tile = vec![
            Vec2::new(2.5, 2.0),
            Vec2::new(3.5, 2.0),
            Vec2::new(3.5, 2.8),
            Vec2::new(2.5, 2.8),
        ];
        assert!(!surf.is_polygon_fully_inside(&outside_tile));
        let clipped_outside = surf.clip_convex_polygon(&outside_tile);
        assert!(clipped_outside.is_empty());

        // 3. Large bounding box tile [0.0, 4.0] x [0.0, 3.0] covering the entire L-shape + cutout:
        // Clipped fragments' total area must equal the exact net surface area (8.0 m²)!
        let full_bbox_tile = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(4.0, 0.0),
            Vec2::new(4.0, 3.0),
            Vec2::new(0.0, 3.0),
        ];
        assert!(!surf.is_polygon_fully_inside(&full_bbox_tile));
        let frags = surf.clip_convex_polygon(&full_bbox_tile);
        assert!(!frags.is_empty());
        let total_clipped_area: f32 = frags.iter().map(|f| polygon_area(f)).sum();
        assert!(
            approx_eq(total_clipped_area, 8.0, 1e-4),
            "expected 8.0, got {total_clipped_area}"
        );
        // Every returned fragment must be convex
        for frag in &frags {
            assert!(is_polygon_convex(frag));
        }
    }
}
