//! Extruded wall solids from floor-plane centerlines (AI / CAD style).

use crate::mesh::MeshData;
use crate::room_mesh::OpeningSpan;
use crate::GeometryError;
use glam::{Vec2, Vec3};

/// Axis-aligned or arbitrary wall solid on the XZ floor plane.
///
/// `start`/`end` are centerline endpoints (`Vec2.x` = X, `Vec2.y` = Z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallSolidSpec {
    pub start: Vec2,
    pub end: Vec2,
    pub thickness: f32,
    pub height: f32,
}

impl WallSolidSpec {
    pub fn length(self) -> f32 {
        self.start.distance(self.end)
    }

    pub fn validate(self) -> Result<(), GeometryError> {
        if self.thickness <= 0.0 || self.height <= 0.0 || self.length() < 1e-4 {
            return Err(GeometryError::InvalidDimensions);
        }
        Ok(())
    }
}

/// Build an extruded wall mesh with optional opening cutouts along the centerline.
pub fn build_wall_solid_mesh(
    spec: WallSolidSpec,
    openings: &[OpeningSpan],
) -> Result<MeshData, GeometryError> {
    spec.validate()?;
    let dir = (spec.end - spec.start).normalize_or_zero();
    if dir.length_squared() < 1e-8 {
        return Err(GeometryError::InvalidDimensions);
    }
    // Outward horizontal normal (right-hand: dir × up).
    let right = Vec2::new(dir.y, -dir.x);
    let half_t = spec.thickness * 0.5;
    let wall_len = spec.length();

    let mut mesh = MeshData::new();
    let mut cuts: Vec<f32> = vec![0.0, wall_len];
    for o in openings {
        cuts.push(o.along.clamp(0.0, wall_len));
        cuts.push(o.end().clamp(0.0, wall_len));
    }
    cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

    for window in cuts.windows(2) {
        let a0 = window[0];
        let a1 = window[1];
        if a1 - a0 < 1e-4 {
            continue;
        }
        let overlapping: Vec<OpeningSpan> = openings
            .iter()
            .copied()
            .filter(|o| o.along < a1 - 1e-4 && o.end() > a0 + 1e-4)
            .collect();

        if overlapping.is_empty() {
            let ext_a0 = if a0 <= 1e-4 { -half_t } else { a0 };
            let ext_a1 = if (a1 - wall_len).abs() <= 1e-4 {
                wall_len + half_t
            } else {
                a1
            };
            push_solid_column(
                &mut mesh,
                spec.start,
                dir,
                right,
                ext_a0,
                ext_a1,
                0.0,
                spec.height,
                half_t,
            );
        } else {
            let o = overlapping[0];
            let sill = o.sill.clamp(0.0, spec.height);
            let top = o.top().clamp(0.0, spec.height);
            if sill > 1e-4 {
                push_solid_column(
                    &mut mesh,
                    spec.start,
                    dir,
                    right,
                    a0,
                    a1,
                    0.0,
                    sill,
                    half_t,
                );
            }
            if top < spec.height - 1e-4 {
                push_solid_column(
                    &mut mesh,
                    spec.start,
                    dir,
                    right,
                    a0,
                    a1,
                    top,
                    spec.height,
                    half_t,
                );
            }
        }
    }

    Ok(mesh)
}

/// Horizontal floor slab from a closed XZ polygon (Y = 0).
/// Supports both convex and concave (L/T-shaped) simple polygons via ear clipping,
/// and normalizes triangle winding so the top face normal is always +Y.
pub fn build_polygon_slab_mesh(polygon: &[Vec2]) -> Result<MeshData, GeometryError> {
    let mut pts: Vec<Vec2> = Vec::with_capacity(polygon.len());
    for &p in polygon {
        if pts.last().map(|q: &Vec2| q.distance(p) < 1e-4).unwrap_or(false) {
            continue;
        }
        pts.push(p);
    }
    if pts.len() >= 2 && pts.first().unwrap().distance(*pts.last().unwrap()) < 1e-4 {
        pts.pop();
    }
    if pts.len() < 3 {
        return Err(GeometryError::InvalidDimensions);
    }

    // Signed area in XZ; ensure consistent orientation for ear-clipping.
    let mut area2 = 0.0_f32;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area2 += a.x * b.y - b.x * a.y;
    }
    if area2 < 0.0 {
        pts.reverse();
    }

    let mut mesh = MeshData::new();
    let push_oriented = |mesh: &mut MeshData, a: Vec2, b: Vec2, c: Vec2| {
        let va = Vec3::new(a.x, 0.0, a.y);
        let vb = Vec3::new(b.x, 0.0, b.y);
        let vc = Vec3::new(c.x, 0.0, c.y);
        let n = (vb - va).cross(vc - va);
        if n.y >= 0.0 {
            mesh.push_triangle(va, vb, vc, Vec3::Y, 1.0);
        } else {
            mesh.push_triangle(va, vc, vb, Vec3::Y, 1.0);
        }
    };

    let mut idx: Vec<usize> = (0..pts.len()).collect();
    let mut guard = 0usize;
    while idx.len() > 3 && guard < 512 {
        guard += 1;
        let mut ear_found = false;
        let m = idx.len();
        for i in 0..m {
            let p_prev = pts[idx[(i + m - 1) % m]];
            let p_curr = pts[idx[i]];
            let p_next = pts[idx[(i + 1) % m]];
            let cross =
                (p_curr.x - p_prev.x) * (p_next.y - p_curr.y) - (p_curr.y - p_prev.y) * (p_next.x - p_curr.x);
            if cross <= 1e-6 {
                continue;
            }
            let inside = idx.iter().enumerate().any(|(j, &k)| {
                if j == (i + m - 1) % m || j == i || j == (i + 1) % m {
                    return false;
                }
                point_in_tri_xz(pts[k], p_prev, p_curr, p_next)
            });
            if !inside {
                push_oriented(&mut mesh, p_prev, p_curr, p_next);
                idx.remove(i);
                ear_found = true;
                break;
            }
        }
        if !ear_found {
            break;
        }
    }
    if idx.len() == 3 {
        push_oriented(&mut mesh, pts[idx[0]], pts[idx[1]], pts[idx[2]]);
    } else if mesh.is_empty() {
        for i in 1..pts.len() - 1 {
            push_oriented(&mut mesh, pts[0], pts[i], pts[i + 1]);
        }
    }

    Ok(mesh)
}

fn point_in_tri_xz(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let d1 = (p.x - b.x) * (a.y - b.y) - (a.x - b.x) * (p.y - b.y);
    let d2 = (p.x - c.x) * (b.y - c.y) - (b.x - c.x) * (p.y - c.y);
    let d3 = (p.x - a.x) * (c.y - a.y) - (c.x - a.x) * (p.y - a.y);
    let has_neg = (d1 < -1e-5) || (d2 < -1e-5) || (d3 < -1e-5);
    let has_pos = (d1 > 1e-5) || (d2 > 1e-5) || (d3 > 1e-5);
    !(has_neg && has_pos)
}

/// Axis-aligned box solid (room air volume / structural mass).
pub fn build_aabb_solid_mesh(min: Vec3, max: Vec3) -> Result<MeshData, GeometryError> {
    if max.x <= min.x || max.y <= min.y || max.z <= min.z {
        return Err(GeometryError::InvalidDimensions);
    }
    let mut mesh = MeshData::new();
    mesh.push_box(min, max);
    Ok(mesh)
}

fn push_solid_column(
    mesh: &mut MeshData,
    start: Vec2,
    dir: Vec2,
    right: Vec2,
    along0: f32,
    along1: f32,
    y0: f32,
    y1: f32,
    half_t: f32,
) {
    if y1 - y0 < 1e-4 || along1 - along0 < 1e-4 {
        return;
    }
    let p = |along: f32, side: f32| -> Vec2 { start + dir * along + right * side };
    let l0 = p(along0, -half_t);
    let l1 = p(along1, -half_t);
    let r0 = p(along0, half_t);
    let r1 = p(along1, half_t);

    let left_n = Vec3::new(-right.x, 0.0, -right.y);
    let right_n = Vec3::new(right.x, 0.0, right.y);
    let start_n = Vec3::new(-dir.x, 0.0, -dir.y);
    let end_n = Vec3::new(dir.x, 0.0, dir.y);

    // Left face
    mesh.push_quad(
        Vec3::new(l0.x, y0, l0.y),
        Vec3::new(l1.x, y0, l1.y),
        Vec3::new(l1.x, y1, l1.y),
        Vec3::new(l0.x, y1, l0.y),
        left_n,
    );
    // Right face
    mesh.push_quad(
        Vec3::new(r1.x, y0, r1.y),
        Vec3::new(r0.x, y0, r0.y),
        Vec3::new(r0.x, y1, r0.y),
        Vec3::new(r1.x, y1, r1.y),
        right_n,
    );
    // Top
    mesh.push_quad(
        Vec3::new(l0.x, y1, l0.y),
        Vec3::new(l1.x, y1, l1.y),
        Vec3::new(r1.x, y1, r1.y),
        Vec3::new(r0.x, y1, r0.y),
        Vec3::Y,
    );
    // Start cap
    mesh.push_quad(
        Vec3::new(r0.x, y0, r0.y),
        Vec3::new(l0.x, y0, l0.y),
        Vec3::new(l0.x, y1, l0.y),
        Vec3::new(r0.x, y1, r0.y),
        start_n,
    );
    // End cap
    mesh.push_quad(
        Vec3::new(l1.x, y0, l1.y),
        Vec3::new(r1.x, y0, r1.y),
        Vec3::new(r1.x, y1, r1.y),
        Vec3::new(l1.x, y1, l1.y),
        end_n,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extruded_wall_has_triangles() {
        let mesh = build_wall_solid_mesh(
            WallSolidSpec {
                start: Vec2::new(0.0, 0.0),
                end: Vec2::new(4.0, 0.0),
                thickness: 0.15,
                height: 2.5,
            },
            &[OpeningSpan {
                along: 1.0,
                width: 0.9,
                sill: 0.0,
                height: 2.0,
            }],
        )
        .unwrap();
        assert!(!mesh.is_empty());
    }
}
