//! Aesthetic and cut-density analysis for 2D tile layouts.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::surface::SurfacePolygon2D;
use crate::tiling::{PlacedTile, PlacedTileKind, TileConfig};

/// Severity level for an aesthetic or high cut-density zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum WarningSeverity {
    #[default]
    Info,
    Warning,
    HighDensity,
}

/// Highlighted region on the 2D surface where cut density or narrow slivers may look unappealing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AestheticWarningZone {
    pub id: String,
    pub center: Vec2,
    pub radius_m: f32,
    pub highlight_polygon: Vec<Vec2>,
    pub severity: WarningSeverity,
    pub local_cut_ratio: f32,
    pub sliver_count: usize,
    pub affected_tile_indices: Vec<usize>,
    pub message: String,
    pub suggestion: String,
}

#[derive(Debug, Clone)]
struct CandidateSeed {
    seed_tile_idx: usize,
    nearby_cut_positions: Vec<usize>,
    local_cut_ratio: f32,
    score: i32,
}

/// Analyze placed tiles on a surface to detect high cut-density clusters and sliver cuts.
pub fn analyze_tile_aesthetics(
    _surface: &SurfacePolygon2D,
    tiles: &[PlacedTile],
    config: &TileConfig,
) -> Vec<AestheticWarningZone> {
    if tiles.is_empty() {
        return Vec::new();
    }

    let (tile_w, tile_h) = config.shape.bounding_dims_m();
    let max_tile_dim = tile_w.max(tile_h).max(0.10);
    let min_tile_dim = tile_w.min(tile_h).max(0.05);
    let window_radius = max_tile_dim * 1.9;
    let window_radius_sq = window_radius * window_radius;

    let centroids: Vec<Vec2> = tiles.iter().map(tile_centroid).collect();
    let is_cut: Vec<bool> = tiles
        .iter()
        .map(|t| !matches!(t.kind, PlacedTileKind::FullUncut))
        .collect();
    // Only flag genuinely problematic pieces (very narrow slivers < 4cm or tiny fragments < 15% area),
    // not normal ~35-50% perimeter border cuts that are standard on every tiled wall/floor.
    let is_sliver_like: Vec<bool> = tiles
        .iter()
        .map(|t| {
            !matches!(t.kind, PlacedTileKind::FullUncut)
                && (t.is_sliver || t.coverage_ratio < 0.15 || t.min_cut_dimension_m < 0.04)
        })
        .collect();

    let mut seeds: Vec<CandidateSeed> = Vec::new();

    for (i, tile) in tiles.iter().enumerate() {
        if !is_cut[i] {
            continue;
        }
        let center_i = centroids[i];
        let mut nearby_total = 0usize;
        let mut nearby_cut_positions = Vec::new();
        let mut sliver_count = 0usize;

        for j in 0..tiles.len() {
            if center_i.distance_squared(centroids[j]) <= window_radius_sq {
                nearby_total += 1;
                if is_cut[j] {
                    nearby_cut_positions.push(j);
                    if is_sliver_like[j] {
                        sliver_count += 1;
                    }
                }
            }
        }

        let local_cut_ratio = nearby_cut_positions.len() as f32 / nearby_total.max(1) as f32;
        // Require either a genuinely tight cluster with high cut ratio (>= 80% cuts & >= 4 cut pieces)
        // OR actual narrow sliver / tiny fragment pieces.
        let dense_cluster = nearby_cut_positions.len() >= 4 && local_cut_ratio >= 0.80;
        let sliver_cluster = sliver_count >= 2
            || (sliver_count >= 1
                && (tile.is_sliver || tile.min_cut_dimension_m < 0.035 || tile.coverage_ratio < 0.12));

        if dense_cluster || sliver_cluster {
            let score = (sliver_count as i32) * 25
                + (nearby_cut_positions.len() as i32) * 8
                + (local_cut_ratio * 100.0) as i32;
            seeds.push(CandidateSeed {
                seed_tile_idx: i,
                nearby_cut_positions,
                local_cut_ratio,
                score,
            });
        }
    }

    if seeds.is_empty() {
        return Vec::new();
    }

    // Sort seeds by highest severity / density score first.
    seeds.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.seed_tile_idx.cmp(&b.seed_tile_idx))
    });

    let mut assigned = vec![false; tiles.len()];
    let mut zones = Vec::new();

    for seed in seeds {
        let unassigned_cuts: usize = seed
            .nearby_cut_positions
            .iter()
            .filter(|&&pos| !assigned[pos])
            .count();
        let unassigned_slivers: usize = seed
            .nearby_cut_positions
            .iter()
            .filter(|&&pos| !assigned[pos] && is_sliver_like[pos])
            .count();

        // Skip if this neighborhood is already well covered by an earlier zone.
        if unassigned_cuts < 2 && unassigned_slivers == 0 {
            continue;
        }

        let mut cluster_positions: Vec<usize> = seed
            .nearby_cut_positions
            .iter()
            .copied()
            .filter(|&pos| (!assigned[pos] && is_sliver_like[pos]) || pos == seed.seed_tile_idx)
            .collect();
        if cluster_positions.len() < 2 {
            cluster_positions = seed
                .nearby_cut_positions
                .iter()
                .copied()
                .filter(|&pos| !assigned[pos] || pos == seed.seed_tile_idx)
                .collect();
        }

        for &pos in &seed.nearby_cut_positions {
            assigned[pos] = true;
        }

        // Absorb colinear/adjacent unassigned sliver cuts within 2.5x window radius so one edge produces at most 1 zone.
        let absorb_radius_sq = (window_radius * 2.5) * (window_radius * 2.5);
        let seed_center = centroids[seed.seed_tile_idx];
        for j in 0..tiles.len() {
            if !assigned[j]
                && is_sliver_like[j]
                && seed_center.distance_squared(centroids[j]) <= absorb_radius_sq
            {
                assigned[j] = true;
                cluster_positions.push(j);
            }
        }

        cluster_positions.sort_unstable();
        cluster_positions.dedup();

        let affected_tile_indices: Vec<usize> =
            cluster_positions.iter().map(|&pos| tiles[pos].index).collect();
        let sliver_count = cluster_positions
            .iter()
            .filter(|&&pos| is_sliver_like[pos])
            .count();

        let min_cut_dim_m = cluster_positions
            .iter()
            .map(|&pos| tiles[pos].min_cut_dimension_m)
            .fold(min_tile_dim, f32::min);

        let highlight_polygon = build_cluster_highlight_polygon(tiles, &cluster_positions);
        let center = polygon_centroid(&highlight_polygon);
        let radius_m = highlight_polygon
            .iter()
            .map(|&p| p.distance(center))
            .fold(0.15_f32, f32::max);

        let local_cut_ratio = seed.local_cut_ratio.clamp(0.0, 1.0);
        let severity = if sliver_count >= 2
            || local_cut_ratio >= 0.75
            || (sliver_count >= 1 && affected_tile_indices.len() >= 3)
        {
            WarningSeverity::HighDensity
        } else if sliver_count >= 1 || local_cut_ratio >= 0.55 {
            WarningSeverity::Warning
        } else {
            WarningSeverity::Info
        };

        let suggested_shift_cm = ((0.5 * min_tile_dim - 0.5 * min_cut_dim_m)
            .clamp(0.03, max_tile_dim * 0.5)
            * 100.0)
            .round()
            .max(2.0);

        let message = if sliver_count > 0 {
            format!(
                "Duże zagęszczenie docinek i wąskich pasków ({} szt.) — wpływa negatywnie na estetykę ułożenia.",
                sliver_count
            )
        } else {
            format!(
                "Duże zagęszczenie docinek ({} szt., {:.0}% w strefie) — wpływa negatywnie na estetykę ułożenia.",
                affected_tile_indices.len(),
                local_cut_ratio * 100.0
            )
        };

        let suggestion = format!(
            "Sugestia: przesuń punkt startowy siatki (Offset X/Y) o ok. {:.0} cm lub wyśrodkuj układ względem osi powierzchni.",
            suggested_shift_cm
        );

        let id = format!("zone-{}", zones.len() + 1);
        zones.push(AestheticWarningZone {
            id,
            center,
            radius_m,
            highlight_polygon,
            severity,
            local_cut_ratio,
            sliver_count,
            affected_tile_indices,
            message,
            suggestion,
        });
    }

    zones
}

fn tile_centroid(tile: &PlacedTile) -> Vec2 {
    let mut sum = Vec2::ZERO;
    let mut count = 0usize;
    for frag in &tile.clipped_fragments {
        for &pt in frag {
            sum += pt;
            count += 1;
        }
    }
    if count > 0 {
        return sum / (count as f32);
    }
    polygon_centroid(&tile.raw_polygon)
}

fn polygon_centroid(pts: &[Vec2]) -> Vec2 {
    if pts.is_empty() {
        return Vec2::ZERO;
    }
    let sum: Vec2 = pts.iter().copied().sum();
    sum / (pts.len() as f32)
}

fn build_cluster_highlight_polygon(tiles: &[PlacedTile], cluster_positions: &[usize]) -> Vec<Vec2> {
    let mut points = Vec::new();
    for &pos in cluster_positions {
        let tile = &tiles[pos];
        if tile.clipped_fragments.is_empty() {
            points.extend_from_slice(&tile.raw_polygon);
        } else {
            for frag in &tile.clipped_fragments {
                points.extend_from_slice(frag);
            }
        }
    }

    let hull = convex_hull(points);
    if hull.len() < 3 {
        let c = polygon_centroid(&hull);
        let d = 0.08;
        return vec![
            c + Vec2::new(-d, -d),
            c + Vec2::new(d, -d),
            c + Vec2::new(d, d),
            c + Vec2::new(-d, d),
        ];
    }

    // Expand convex hull outward by 2cm for clean visual padding on the 2D canvas.
    let center = polygon_centroid(&hull);
    hull.into_iter()
        .map(|p| {
            let dir = p - center;
            let len = dir.length();
            if len > 1e-4 {
                p + (dir / len) * 0.02
            } else {
                p
            }
        })
        .collect()
}

fn convex_hull(mut pts: Vec<Vec2>) -> Vec<Vec2> {
    if pts.len() <= 2 {
        return pts;
    }

    pts.sort_by(|a, b| {
        a.x.partial_cmp(&b.x)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
    });
    pts.dedup_by(|a, b| a.distance_squared(*b) < 1e-8);

    if pts.len() <= 2 {
        return pts;
    }

    let mut lower: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &p in &pts {
        while lower.len() >= 2 {
            let q = lower[lower.len() - 1];
            let r = lower[lower.len() - 2];
            if cross_2d(r, q, p) <= 1e-6 {
                lower.pop();
            } else {
                break;
            }
        }
        lower.push(p);
    }

    let mut upper: Vec<Vec2> = Vec::with_capacity(pts.len());
    for &p in pts.iter().rev() {
        while upper.len() >= 2 {
            let q = upper[upper.len() - 1];
            let r = upper[upper.len() - 2];
            if cross_2d(r, q, p) <= 1e-6 {
                upper.pop();
            } else {
                break;
            }
        }
        upper.push(p);
    }

    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn cross_2d(o: Vec2, a: Vec2, b: Vec2) -> f32 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::SurfacePreset;
    use crate::tiling::{TilePattern, TileShape, calculate_tile_layout};

    #[test]
    fn no_warnings_when_all_tiles_are_full_uncut() {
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
            reuse_offcuts: true,
            waste_margin_pct: 10.0,
            tiles_per_box: 8,
        };

        let result = calculate_tile_layout(&surface, &config);
        assert!(result.warnings.is_empty());
    }

    #[test]
    fn generates_warning_zone_when_sliver_cuts_occur_at_border() {
        // 2.02m width with 0.50m tiles -> 2cm sliver cut along the right edge across 4 rows!
        let surface = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::Rectangle {
                width: 2.02,
                height: 2.0,
            },
            &[],
        );
        let config = TileConfig {
            shape: TileShape::Square { side_m: 0.50 },
            pattern: TilePattern::Grid,
            grout_mm: 0.0,
            origin_offset: Vec2::ZERO,
            rotation_deg: 0.0,
            reuse_offcuts: true,
            waste_margin_pct: 10.0,
            tiles_per_box: 8,
        };

        let result = calculate_tile_layout(&surface, &config);
        assert!(
            !result.warnings.is_empty(),
            "Expected aesthetic warning zone for 2cm sliver cuts"
        );
        let zone = &result.warnings[0];
        assert!(zone.sliver_count >= 1);
        assert!(zone.highlight_polygon.len() >= 3);
        assert!(zone.message.contains("Duże zagęszczenie docinek"));
        assert!(zone.suggestion.contains("Sugestia:"));
    }

    #[test]
    fn generates_warning_zone_for_high_cut_density_cluster() {
        // Small surface with many small cuts around borders
        let surface = SurfacePolygon2D::from_preset_and_openings(
            &SurfacePreset::Rectangle {
                width: 0.70,
                height: 0.70,
            },
            &[],
        );
        let config = TileConfig {
            shape: TileShape::Square { side_m: 0.50 },
            pattern: TilePattern::Grid,
            grout_mm: 0.0,
            origin_offset: Vec2::new(-0.25, -0.25),
            rotation_deg: 0.0,
            reuse_offcuts: true,
            waste_margin_pct: 10.0,
            tiles_per_box: 8,
        };

        let result = calculate_tile_layout(&surface, &config);
        assert!(
            !result.warnings.is_empty(),
            "Expected warning zone when all 4 tiles are cut in a tight cluster"
        );
        assert!(result.warnings[0].local_cut_ratio >= 0.55);
    }
}
