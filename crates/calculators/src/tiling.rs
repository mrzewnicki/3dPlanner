//! Tile shapes, laying patterns, offcut reuse, and layout calculation engine.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::aesthetics::{AestheticWarningZone, analyze_tile_aesthetics};
use crate::surface::{SurfacePolygon2D, polygon_area};

/// Physical tile geometry (dimensions in meters).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TileShape {
    Rectangle { width_m: f32, height_m: f32 },
    Square { side_m: f32 },
    Hexagon { flat_to_flat_m: f32 },
}

impl Default for TileShape {
    fn default() -> Self {
        Self::Rectangle {
            width_m: 0.60,
            height_m: 0.30,
        }
    }
}

impl TileShape {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Rectangle { .. } => "Rectangle",
            Self::Square { .. } => "Square",
            Self::Hexagon { .. } => "Hexagon",
        }
    }

    pub fn area_m2(&self) -> f32 {
        match *self {
            Self::Rectangle { width_m, height_m } => width_m.max(0.001) * height_m.max(0.001),
            Self::Square { side_m } => {
                let s = side_m.max(0.001);
                s * s
            }
            Self::Hexagon { flat_to_flat_m } => {
                let d = flat_to_flat_m.max(0.001);
                // Area of regular hexagon given flat-to-flat distance d: (sqrt(3) / 2) * d^2
                0.866_025_4 * d * d
            }
        }
    }

    pub fn bounding_dims_m(&self) -> (f32, f32) {
        match *self {
            Self::Rectangle { width_m, height_m } => (width_m.max(0.001), height_m.max(0.001)),
            Self::Square { side_m } => {
                let s = side_m.max(0.001);
                (s, s)
            }
            Self::Hexagon { flat_to_flat_m } => {
                let d = flat_to_flat_m.max(0.001);
                let corner_to_corner = d * 1.154_700_5;
                (corner_to_corner, d)
            }
        }
    }
}

/// Laying pattern for tiles on the surface.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum TilePattern {
    #[default]
    Grid,
    RunningBond {
        offset_ratio: f32,
    },
    Diamond45,
    Herringbone,
    Hexagonal,
}

impl TilePattern {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Grid => "Grid (Straight)",
            Self::RunningBond { .. } => "Running Bond (Brick)",
            Self::Diamond45 => "Diamond 45°",
            Self::Herringbone => "Herringbone",
            Self::Hexagonal => "Hexagonal (Honeycomb)",
        }
    }
}

/// Complete tile layout and offcut reuse configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileConfig {
    pub shape: TileShape,
    pub pattern: TilePattern,
    pub grout_mm: f32,
    pub origin_offset: Vec2,
    pub rotation_deg: f32,
    pub reuse_offcuts: bool,
    pub waste_margin_pct: f32,
    pub tiles_per_box: u32,
}

impl Default for TileConfig {
    fn default() -> Self {
        Self {
            shape: TileShape::default(),
            pattern: TilePattern::default(),
            grout_mm: 2.0,
            origin_offset: Vec2::ZERO,
            rotation_deg: 0.0,
            reuse_offcuts: true,
            waste_margin_pct: 10.0,
            tiles_per_box: 8,
        }
    }
}

/// Classification of a placed tile (uncut, primary cut requiring a new tile, or cut satisfied by an offcut).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlacedTileKind {
    FullUncut,
    CutPrimary,
    CutReusedFromOffcut { source_tile_index: usize },
}

/// Single tile instance placed on the 2D surface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacedTile {
    pub index: usize,
    pub grid_coord: (i32, i32),
    pub raw_polygon: Vec<Vec2>,
    pub clipped_fragments: Vec<Vec<Vec2>>,
    pub full_area_m2: f32,
    pub covered_area_m2: f32,
    pub coverage_ratio: f32,
    pub min_cut_dimension_m: f32,
    pub is_sliver: bool,
    pub kind: PlacedTileKind,
}

/// Aggregated counts, material requirements, and waste metrics for a tile layout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct TileLayoutSummary {
    pub full_uncut_count: usize,
    pub cut_pieces_count: usize,
    pub reused_offcut_pieces_count: usize,
    pub net_tiles_needed: usize,
    pub total_tiles_with_waste: usize,
    pub boxes_needed: usize,
    pub covered_area_m2: f32,
    pub purchased_tile_area_m2: f32,
    pub waste_percentage_actual: f32,
    pub saved_tiles_by_reuse: usize,
}

/// Complete output of `calculate_tile_layout`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TileCalculationResult {
    pub tiles: Vec<PlacedTile>,
    pub summary: TileLayoutSummary,
    pub warnings: Vec<AestheticWarningZone>,
}

#[derive(Debug, Clone)]
struct CandidateTile {
    grid_coord: (i32, i32),
    raw_polygon: Vec<Vec2>,
    axis_u: Vec2,
    axis_v: Vec2,
    full_dims: (f32, f32),
}

#[derive(Debug, Clone)]
struct OffcutEntry {
    source_tile_index: usize,
    rem_ratio: f32,
    rem_w: f32,
    rem_h: f32,
}

/// Compute the 2D tile layout, offcut reuse, summary counts, and aesthetic warnings for a surface.
pub fn calculate_tile_layout(
    surface: &SurfacePolygon2D,
    config: &TileConfig,
) -> TileCalculationResult {
    if surface.outer.len() < 3 {
        return TileCalculationResult::default();
    }

    let metrics = surface.compute_metrics();
    if metrics.gross_area_m2 <= 1e-6 || metrics.net_area_m2 <= 1e-6 {
        return TileCalculationResult::default();
    }

    let grout_m = config.grout_mm.max(0.0) * 0.001;
    let candidates = generate_candidate_tiles(surface, &metrics.bounds, config, grout_m);

    let mut tiles = Vec::new();
    let mut tile_cut_spans: Vec<(f32, f32, f32, f32)> = Vec::new(); // (cut_w, cut_h, full_w, full_h)

    for cand in candidates {
        let full_area_m2 = polygon_area(&cand.raw_polygon).max(1e-6);
        let clipped_fragments = surface.clip_convex_polygon(&cand.raw_polygon);

        if clipped_fragments.is_empty() {
            continue;
        }

        let covered_area_m2: f32 = clipped_fragments
            .iter()
            .map(|frag| polygon_area(frag))
            .sum();

        if covered_area_m2 <= 1e-5 {
            continue;
        }

        let coverage_ratio = (covered_area_m2 / full_area_m2).clamp(0.0, 1.0);
        let is_full_uncut = coverage_ratio >= 0.995
            && clipped_fragments.len() == 1
            && clipped_fragments[0].len() == cand.raw_polygon.len()
            && (covered_area_m2 - full_area_m2).abs() <= full_area_m2 * 0.005;

        let (min_cut_dimension_m, cut_w, cut_h) = compute_local_cut_metrics(
            &clipped_fragments,
            cand.axis_u,
            cand.axis_v,
            cand.full_dims,
        );

        let is_sliver = !is_full_uncut && (min_cut_dimension_m < 0.04 || coverage_ratio < 0.18);
        let index = tiles.len();

        tiles.push(PlacedTile {
            index,
            grid_coord: cand.grid_coord,
            raw_polygon: cand.raw_polygon,
            clipped_fragments,
            full_area_m2,
            covered_area_m2,
            coverage_ratio,
            min_cut_dimension_m,
            is_sliver,
            kind: if is_full_uncut {
                PlacedTileKind::FullUncut
            } else {
                PlacedTileKind::CutPrimary
            },
        });
        tile_cut_spans.push((cut_w, cut_h, cand.full_dims.0, cand.full_dims.1));
    }

    apply_offcut_reuse(&mut tiles, &tile_cut_spans, config);

    let full_uncut_count = tiles
        .iter()
        .filter(|t| matches!(t.kind, PlacedTileKind::FullUncut))
        .count();
    let cut_pieces_count = tiles.len().saturating_sub(full_uncut_count);
    let reused_offcut_pieces_count = tiles
        .iter()
        .filter(|t| matches!(t.kind, PlacedTileKind::CutReusedFromOffcut { .. }))
        .count();

    let saved_tiles_by_reuse = if config.reuse_offcuts {
        reused_offcut_pieces_count
    } else {
        0
    };
    let net_tiles_needed =
        full_uncut_count + cut_pieces_count.saturating_sub(reused_offcut_pieces_count);
    let waste_factor = 1.0 + config.waste_margin_pct.max(0.0) / 100.0;
    let total_tiles_with_waste = ((net_tiles_needed as f32) * waste_factor).ceil() as usize;
    let tiles_per_box = config.tiles_per_box.max(1) as usize;
    let boxes_needed = if total_tiles_with_waste == 0 {
        0
    } else {
        total_tiles_with_waste.div_ceil(tiles_per_box)
    };

    let covered_area_m2: f32 = tiles.iter().map(|t| t.covered_area_m2).sum();
    let purchased_tile_area_m2 = (total_tiles_with_waste as f32) * config.shape.area_m2();
    let waste_percentage_actual = if covered_area_m2 > 1e-5 {
        ((purchased_tile_area_m2 - covered_area_m2).max(0.0) / covered_area_m2) * 100.0
    } else {
        0.0
    };

    let summary = TileLayoutSummary {
        full_uncut_count,
        cut_pieces_count,
        reused_offcut_pieces_count,
        net_tiles_needed,
        total_tiles_with_waste,
        boxes_needed,
        covered_area_m2,
        purchased_tile_area_m2,
        waste_percentage_actual,
        saved_tiles_by_reuse,
    };

    let warnings = analyze_tile_aesthetics(surface, &tiles, config);

    TileCalculationResult {
        tiles,
        summary,
        warnings,
    }
}

fn rotate_vec2(v: Vec2, angle_rad: f32) -> Vec2 {
    let (s, c) = angle_rad.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn local_rect_polygon(
    anchor: Vec2,
    angle_rad: f32,
    x0: f32,
    y0: f32,
    w: f32,
    h: f32,
) -> Vec<Vec2> {
    let pts = [
        Vec2::new(x0, y0),
        Vec2::new(x0 + w, y0),
        Vec2::new(x0 + w, y0 + h),
        Vec2::new(x0, y0 + h),
    ];
    pts.into_iter()
        .map(|p| anchor + rotate_vec2(p, angle_rad))
        .collect()
}

fn local_hex_polygon(anchor: Vec2, angle_rad: f32, center: Vec2, flat_to_flat_m: f32) -> Vec<Vec2> {
    let r_circum = flat_to_flat_m * 0.577_350_26;
    (0..6)
        .map(|k| {
            let a = (k as f32) * std::f32::consts::FRAC_PI_3;
            let local = center + Vec2::new(r_circum * a.cos(), r_circum * a.sin());
            anchor + rotate_vec2(local, angle_rad)
        })
        .collect()
}

fn generate_candidate_tiles(
    surface: &SurfacePolygon2D,
    bounds: &geometry::Aabb2,
    config: &TileConfig,
    grout_m: f32,
) -> Vec<CandidateTile> {
    let anchor = bounds.min + config.origin_offset;
    let base_rot = config.rotation_deg.to_radians();
    let total_rot = match config.pattern {
        TilePattern::Diamond45 => base_rot + std::f32::consts::FRAC_PI_4,
        _ => base_rot,
    };

    let axis_u = rotate_vec2(Vec2::X, total_rot);
    let axis_v = rotate_vec2(Vec2::Y, total_rot);

    // Project outer surface vertices into pattern-local space around `anchor`.
    let mut local_min = Vec2::splat(f32::INFINITY);
    let mut local_max = Vec2::splat(f32::NEG_INFINITY);
    for &pt in &surface.outer {
        let rel = rotate_vec2(pt - anchor, -total_rot);
        local_min = local_min.min(rel);
        local_max = local_max.max(rel);
    }

    let (dim_w, dim_h) = config.shape.bounding_dims_m();
    let max_dim = dim_w.max(dim_h).max(0.05) + grout_m;
    let margin = max_dim * 2.5;
    let min_x = local_min.x - margin;
    let max_x = local_max.x + margin;
    let min_y = local_min.y - margin;
    let max_y = local_max.y + margin;

    let mut candidates = Vec::new();

    // Check if Hexagonal pattern or Hexagon shape in Grid/Hexagonal mode.
    if matches!(config.pattern, TilePattern::Hexagonal)
        || matches!(
            (config.shape, config.pattern),
            (TileShape::Hexagon { .. }, TilePattern::Grid)
        )
    {
        let flat_d = match config.shape {
            TileShape::Hexagon { flat_to_flat_m } => flat_to_flat_m.max(0.01),
            TileShape::Square { side_m } => side_m.max(0.01),
            TileShape::Rectangle { width_m, height_m } => width_m.min(height_m).max(0.01),
        };
        let d_step = flat_d + grout_m;
        let col_step = (0.866_025_4 * d_step).max(0.005);
        let row_step = d_step.max(0.005);

        let c_min = (min_x / col_step).floor() as i32 - 1;
        let c_max = (max_x / col_step).ceil() as i32 + 1;
        let r_min = (min_y / row_step).floor() as i32 - 1;
        let r_max = (max_y / row_step).ceil() as i32 + 1;

        let full_dims = (flat_d * 1.154_700_5, flat_d);

        for r in r_min..=r_max {
            for c in c_min..=c_max {
                let y_shift = if c.rem_euclid(2) != 0 {
                    0.5 * row_step
                } else {
                    0.0
                };
                let center = Vec2::new(c as f32 * col_step, r as f32 * row_step + y_shift);
                let raw_polygon = local_hex_polygon(anchor, total_rot, center, flat_d);
                candidates.push(CandidateTile {
                    grid_coord: (c, r),
                    raw_polygon,
                    axis_u,
                    axis_v,
                    full_dims,
                });
            }
        }
        return candidates;
    }

    match config.pattern {
        TilePattern::Grid | TilePattern::Diamond45 => {
            let step_x = (dim_w + grout_m).max(0.005);
            let step_y = (dim_h + grout_m).max(0.005);
            let c_min = (min_x / step_x).floor() as i32 - 1;
            let c_max = (max_x / step_x).ceil() as i32 + 1;
            let r_min = (min_y / step_y).floor() as i32 - 1;
            let r_max = (max_y / step_y).ceil() as i32 + 1;

            for r in r_min..=r_max {
                for c in c_min..=c_max {
                    let x0 = c as f32 * step_x;
                    let y0 = r as f32 * step_y;
                    let raw_polygon = match config.shape {
                        TileShape::Hexagon { flat_to_flat_m } => local_hex_polygon(
                            anchor,
                            total_rot,
                            Vec2::new(x0 + 0.5 * dim_w, y0 + 0.5 * dim_h),
                            flat_to_flat_m.max(0.01),
                        ),
                        _ => local_rect_polygon(anchor, total_rot, x0, y0, dim_w, dim_h),
                    };
                    candidates.push(CandidateTile {
                        grid_coord: (c, r),
                        raw_polygon,
                        axis_u,
                        axis_v,
                        full_dims: (dim_w, dim_h),
                    });
                }
            }
        }
        TilePattern::RunningBond { offset_ratio } => {
            let step_x = (dim_w + grout_m).max(0.005);
            let step_y = (dim_h + grout_m).max(0.005);
            let ratio = offset_ratio.clamp(0.0, 0.99);
            let period = if ratio <= 0.01 {
                1
            } else if (ratio - 0.5).abs() < 0.05 {
                2
            } else if (ratio - 1.0 / 3.0).abs() < 0.05 || (ratio - 0.33).abs() < 0.05 {
                3
            } else if (ratio - 0.25).abs() < 0.05 {
                4
            } else {
                (1.0 / ratio).round().clamp(2.0, 12.0) as i32
            };

            let c_min = (min_x / step_x).floor() as i32 - 2;
            let c_max = (max_x / step_x).ceil() as i32 + 2;
            let r_min = (min_y / step_y).floor() as i32 - 1;
            let r_max = (max_y / step_y).ceil() as i32 + 1;

            for r in r_min..=r_max {
                let row_shift = ((r.rem_euclid(period) as f32) * ratio).rem_euclid(1.0) * step_x;
                for c in c_min..=c_max {
                    let x0 = c as f32 * step_x + row_shift;
                    let y0 = r as f32 * step_y;
                    let raw_polygon = match config.shape {
                        TileShape::Hexagon { flat_to_flat_m } => local_hex_polygon(
                            anchor,
                            total_rot,
                            Vec2::new(x0 + 0.5 * dim_w, y0 + 0.5 * dim_h),
                            flat_to_flat_m.max(0.01),
                        ),
                        _ => local_rect_polygon(anchor, total_rot, x0, y0, dim_w, dim_h),
                    };
                    candidates.push(CandidateTile {
                        grid_coord: (c, r),
                        raw_polygon,
                        axis_u,
                        axis_v,
                        full_dims: (dim_w, dim_h),
                    });
                }
            }
        }
        TilePattern::Herringbone => {
            let l = dim_w.max(dim_h).max(0.01);
            let s = dim_w.min(dim_h).max(0.01);
            let l_g = l + grout_m;
            let s_g = s + grout_m;

            // Exact 90-degree interlocking herringbone lattice basis:
            // v1 = (s_g, s_g), v2 = (l_g + s_g, s_g - l_g)
            // det(v1, v2) = -2 * l_g * s_g
            let v1 = Vec2::new(s_g, s_g);
            let v2 = Vec2::new(l_g + s_g, s_g - l_g);
            let det = v1.x * v2.y - v1.y * v2.x;

            let corners = [
                Vec2::new(min_x - l_g, min_y - l_g),
                Vec2::new(max_x + l_g, min_y - l_g),
                Vec2::new(max_x + l_g, max_y + l_g),
                Vec2::new(min_x - l_g, max_y + l_g),
            ];

            let mut r_min = i32::MAX;
            let mut r_max = i32::MIN;
            let mut c_min = i32::MAX;
            let mut c_max = i32::MIN;

            for p in corners {
                let r_f = (p.x * v2.y - p.y * v2.x) / det;
                let c_f = (v1.x * p.y - v1.y * p.x) / det;
                r_min = r_min.min(r_f.floor() as i32 - 2);
                r_max = r_max.max(r_f.ceil() as i32 + 2);
                c_min = c_min.min(c_f.floor() as i32 - 2);
                c_max = c_max.max(c_f.ceil() as i32 + 2);
            }

            for c in c_min..=c_max {
                for r in r_min..=r_max {
                    let base = v1 * (r as f32) + v2 * (c as f32);

                    // Horizontal plank (l x s)
                    if base.x + l >= min_x
                        && base.x <= max_x
                        && base.y + s >= min_y
                        && base.y <= max_y
                    {
                        let poly_h = local_rect_polygon(anchor, total_rot, base.x, base.y, l, s);
                        candidates.push(CandidateTile {
                            grid_coord: (c * 2, r),
                            raw_polygon: poly_h,
                            axis_u,
                            axis_v,
                            full_dims: (l, s),
                        });
                    }

                    // Vertical plank (s x l) interlocking at (base.x + l_g, base.y + s_g - l_g)
                    let vx = base.x + l_g;
                    let vy = base.y + s_g - l_g;
                    if vx + s >= min_x && vx <= max_x && vy + l >= min_y && vy <= max_y {
                        let poly_v = local_rect_polygon(anchor, total_rot, vx, vy, s, l);
                        candidates.push(CandidateTile {
                            grid_coord: (c * 2 + 1, r),
                            raw_polygon: poly_v,
                            axis_u: axis_v,
                            axis_v: axis_u,
                            full_dims: (l, s),
                        });
                    }
                }
            }
        }
        TilePattern::Hexagonal => unreachable!(),
    }

    candidates
}

fn compute_local_cut_metrics(
    clipped_fragments: &[Vec<Vec2>],
    axis_u: Vec2,
    axis_v: Vec2,
    full_dims: (f32, f32),
) -> (f32, f32, f32) {
    let mut min_fragment_dim = f32::INFINITY;
    let mut overall_u_min = f32::INFINITY;
    let mut overall_u_max = f32::NEG_INFINITY;
    let mut overall_v_min = f32::INFINITY;
    let mut overall_v_max = f32::NEG_INFINITY;

    for frag in clipped_fragments {
        if frag.len() < 3 {
            continue;
        }
        let mut u_min = f32::INFINITY;
        let mut u_max = f32::NEG_INFINITY;
        let mut v_min = f32::INFINITY;
        let mut v_max = f32::NEG_INFINITY;
        for &pt in frag {
            let u = pt.dot(axis_u);
            let v = pt.dot(axis_v);
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
        }
        let span_u = (u_max - u_min).max(0.0);
        let span_v = (v_max - v_min).max(0.0);
        min_fragment_dim = min_fragment_dim.min(span_u.min(span_v));

        overall_u_min = overall_u_min.min(u_min);
        overall_u_max = overall_u_max.max(u_max);
        overall_v_min = overall_v_min.min(v_min);
        overall_v_max = overall_v_max.max(v_max);
    }

    if !min_fragment_dim.is_finite() {
        return (0.0, 0.0, 0.0);
    }

    let cut_w = (overall_u_max - overall_u_min).clamp(0.0, full_dims.0);
    let cut_h = (overall_v_max - overall_v_min).clamp(0.0, full_dims.1);
    (min_fragment_dim, cut_w, cut_h)
}

fn apply_offcut_reuse(
    tiles: &mut [PlacedTile],
    tile_cut_spans: &[(f32, f32, f32, f32)],
    config: &TileConfig,
) {
    const KERF_LOSS: f32 = 0.03;

    if !config.reuse_offcuts {
        for tile in tiles.iter_mut() {
            if !matches!(tile.kind, PlacedTileKind::FullUncut) {
                tile.kind = PlacedTileKind::CutPrimary;
            }
        }
        return;
    }

    let mut cut_indices: Vec<usize> = tiles
        .iter()
        .enumerate()
        .filter(|(_, t)| !matches!(t.kind, PlacedTileKind::FullUncut))
        .map(|(i, _)| i)
        .collect();

    // First-Fit Decreasing (FFD) by required coverage_ratio (ties broken by index).
    cut_indices.sort_by(|&a, &b| {
        tiles[b]
            .coverage_ratio
            .partial_cmp(&tiles[a].coverage_ratio)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.cmp(&b))
    });

    let mut offcut_pool: Vec<OffcutEntry> = Vec::new();

    for &idx in &cut_indices {
        let req_ratio = tiles[idx].coverage_ratio;
        let (cut_w, cut_h, full_w, full_h) = tile_cut_spans[idx];
        let kerf_w = full_w * KERF_LOSS;
        let kerf_h = full_h * KERF_LOSS;

        // Find first compatible offcut in the pool.
        let mut matched_pool_idx = None;
        for (pool_idx, offcut) in offcut_pool.iter().enumerate() {
            if offcut.rem_ratio + 1e-4 < req_ratio {
                continue;
            }
            let fits_normal =
                offcut.rem_w + 1e-3 >= cut_w && offcut.rem_h + 1e-3 >= cut_h;
            let fits_rotated =
                offcut.rem_w + 1e-3 >= cut_h && offcut.rem_h + 1e-3 >= cut_w;
            if fits_normal || fits_rotated {
                matched_pool_idx = Some((pool_idx, fits_normal));
                break;
            }
        }

        if let Some((pool_idx, fits_normal)) = matched_pool_idx {
            let src_idx = offcut_pool[pool_idx].source_tile_index;
            tiles[idx].kind = PlacedTileKind::CutReusedFromOffcut {
                source_tile_index: src_idx,
            };

            let entry = &mut offcut_pool[pool_idx];
            entry.rem_ratio = (entry.rem_ratio - req_ratio - KERF_LOSS).max(0.0);
            if fits_normal {
                if (entry.rem_w - cut_w) * entry.rem_h >= entry.rem_w * (entry.rem_h - cut_h) {
                    entry.rem_w = (entry.rem_w - cut_w - kerf_w).max(0.0);
                } else {
                    entry.rem_h = (entry.rem_h - cut_h - kerf_h).max(0.0);
                }
            } else if (entry.rem_w - cut_h) * entry.rem_h >= entry.rem_w * (entry.rem_h - cut_w) {
                entry.rem_w = (entry.rem_w - cut_h - kerf_w).max(0.0);
            } else {
                entry.rem_h = (entry.rem_h - cut_w - kerf_h).max(0.0);
            }
        } else {
            tiles[idx].kind = PlacedTileKind::CutPrimary;
            let rem_ratio = (1.0 - req_ratio - KERF_LOSS).max(0.0);
            if rem_ratio > 0.02 {
                let (rem_w, rem_h) =
                    compute_remaining_offcut_dims(cut_w, cut_h, full_w, full_h, rem_ratio);
                offcut_pool.push(OffcutEntry {
                    source_tile_index: idx,
                    rem_ratio,
                    rem_w,
                    rem_h,
                });
            }
        }
    }
}

fn compute_remaining_offcut_dims(
    cut_w: f32,
    cut_h: f32,
    full_w: f32,
    full_h: f32,
    rem_ratio: f32,
) -> (f32, f32) {
    let kerf_w = full_w * 0.03;
    let kerf_h = full_h * 0.03;

    let strip_w = (full_w - cut_w - kerf_w).max(0.0);
    let strip_h = (full_h - cut_h - kerf_h).max(0.0);

    // Choose the larger contiguous offcut strip (vertical strip vs horizontal strip),
    // falling back to proportional remainder for L-cuts / corner cuts.
    let area_v_strip = strip_w * full_h;
    let area_h_strip = full_w * strip_h;

    if area_v_strip >= area_h_strip && strip_w > 0.01 {
        (strip_w.max(full_w * rem_ratio), full_h)
    } else if strip_h > 0.01 {
        (full_w, strip_h.max(full_h * rem_ratio))
    } else {
        (full_w * rem_ratio.sqrt(), full_h * rem_ratio.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::{SurfaceOpening, SurfacePreset};

    #[test]
    fn grid_layout_uncut_and_cut_counts_on_rectangle() {
        // 2.0m x 1.0m surface with 0.50m x 0.50m square tiles and 0mm grout -> exact 4x2 = 8 uncut tiles
        let surface = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::Rectangle {
                width: 2.0,
                height: 1.0,
            },
            &[],
        );
        let config = TileConfig {
            shape: TileShape::Square { side_m: 0.50 },
            pattern: TilePattern::Grid,
            grout_mm: 0.0,
            origin_offset: Vec2::ZERO,
            rotation_deg: 0.0,
            reuse_offcuts: false,
            waste_margin_pct: 10.0,
            tiles_per_box: 4,
        };

        let result = calculate_tile_layout(&surface, &config);
        assert_eq!(result.summary.full_uncut_count, 8);
        assert_eq!(result.summary.cut_pieces_count, 0);
        assert_eq!(result.summary.net_tiles_needed, 8);
        assert_eq!(result.summary.total_tiles_with_waste, 9);
        assert_eq!(result.summary.boxes_needed, 3);
        assert!((result.summary.covered_area_m2 - 2.0).abs() < 1e-3);
    }

    #[test]
    fn offcut_reuse_reduces_net_tiles_needed_for_border_cuts() {
        // 1.20m width x 2.0m height with 0.50m x 0.50m square tiles (0mm grout):
        // Across 4 rows, each row has 2 full tiles (1.0m) + 1 border cut of 0.20m (40% of tile).
        // Without reuse: 8 full + 4 cut = 12 net tiles.
        // With reuse: 2 physical tiles satisfy all 4 border cuts (saving 2 tiles -> 10 net tiles).
        let surface = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::Rectangle {
                width: 1.20,
                height: 2.0,
            },
            &[],
        );
        let base_config = TileConfig {
            shape: TileShape::Square { side_m: 0.50 },
            pattern: TilePattern::Grid,
            grout_mm: 0.0,
            origin_offset: Vec2::ZERO,
            rotation_deg: 0.0,
            reuse_offcuts: false,
            waste_margin_pct: 0.0,
            tiles_per_box: 10,
        };

        let no_reuse = calculate_tile_layout(&surface, &base_config);
        assert_eq!(no_reuse.summary.full_uncut_count, 8);
        assert_eq!(no_reuse.summary.cut_pieces_count, 4);
        assert_eq!(no_reuse.summary.reused_offcut_pieces_count, 0);
        assert_eq!(no_reuse.summary.net_tiles_needed, 12);

        let mut with_reuse_config = base_config.clone();
        with_reuse_config.reuse_offcuts = true;
        let with_reuse = calculate_tile_layout(&surface, &with_reuse_config);

        assert_eq!(with_reuse.summary.full_uncut_count, 8);
        assert_eq!(with_reuse.summary.cut_pieces_count, 4);
        assert_eq!(with_reuse.summary.reused_offcut_pieces_count, 2);
        assert_eq!(with_reuse.summary.saved_tiles_by_reuse, 2);
        assert_eq!(with_reuse.summary.net_tiles_needed, 10);
        assert!(with_reuse.summary.net_tiles_needed < no_reuse.summary.net_tiles_needed);
    }

    #[test]
    fn all_tile_patterns_cover_surface_accurately() {
        let surface = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::Rectangle {
                width: 2.4,
                height: 1.8,
            },
            &[],
        );
        let surface_area = 2.4 * 1.8;

        let patterns = [
            TilePattern::Grid,
            TilePattern::RunningBond { offset_ratio: 0.5 },
            TilePattern::RunningBond { offset_ratio: 0.33 },
            TilePattern::Diamond45,
            TilePattern::Herringbone,
            TilePattern::Hexagonal,
        ];

        for pattern in patterns {
            let shape = if matches!(pattern, TilePattern::Hexagonal) {
                TileShape::Hexagon {
                    flat_to_flat_m: 0.30,
                }
            } else {
                TileShape::Rectangle {
                    width_m: 0.60,
                    height_m: 0.30,
                }
            };
            let config = TileConfig {
                shape,
                pattern,
                grout_mm: 0.0,
                origin_offset: Vec2::ZERO,
                rotation_deg: 0.0,
                reuse_offcuts: true,
                waste_margin_pct: 10.0,
                tiles_per_box: 8,
            };

            let res = calculate_tile_layout(&surface, &config);
            assert!(
                !res.tiles.is_empty(),
                "Pattern {:?} produced no tiles",
                pattern
            );
            assert!(
                (res.summary.covered_area_m2 - surface_area).abs() < 0.05,
                "Pattern {:?} covered area {} differs from expected {}",
                pattern,
                res.summary.covered_area_m2,
                surface_area
            );
            assert!(res.summary.net_tiles_needed > 0);
        }
    }

    #[test]
    fn l_shape_with_cutout_clips_tiles_accurately() {
        let surface = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::LShape {
                width: 3.0,
                height: 3.0,
                leg_width: 1.5,
                leg_height: 1.5,
            },
            &[SurfaceOpening::window(Vec2::new(0.25, 0.25), 0.5, 0.5)],
        );
        let expected_net_area = surface.compute_metrics().net_area_m2;
        let config = TileConfig {
            shape: TileShape::Rectangle {
                width_m: 0.60,
                height_m: 0.30,
            },
            pattern: TilePattern::RunningBond { offset_ratio: 0.5 },
            grout_mm: 0.0,
            origin_offset: Vec2::ZERO,
            rotation_deg: 0.0,
            reuse_offcuts: true,
            waste_margin_pct: 10.0,
            tiles_per_box: 8,
        };

        let result = calculate_tile_layout(&surface, &config);
        assert!((result.summary.covered_area_m2 - expected_net_area).abs() < 0.02);
        assert!(result.summary.full_uncut_count > 0);
        assert!(result.summary.cut_pieces_count > 0);
    }
}
