//! Procedural floor / wall mesh builders for rectangular rooms (no Bevy).

use crate::mesh::MeshData;
use crate::{GeometryError, validate_footprint};
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Opening rectangle on a wall, in wall-local coordinates.
///
/// `along` is distance from the wall start; vertical span is `[sill, sill+height]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OpeningSpan {
    pub along: f32,
    pub width: f32,
    pub sill: f32,
    pub height: f32,
}

impl OpeningSpan {
    pub fn end(self) -> f32 {
        self.along + self.width
    }

    pub fn top(self) -> f32 {
        self.sill + self.height
    }
}

/// Which cardinal wall of a centered rectangular room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallFace {
    South,
    North,
    West,
    East,
}

/// Parameters for building a rectangular room's meshes.
#[derive(Debug, Clone, PartialEq)]
pub struct RectangularRoomSpec {
    pub width: f32,
    pub depth: f32,
    pub height: f32,
    pub wall_thickness: f32,
    pub openings: Vec<(WallFace, OpeningSpan)>,
}

impl RectangularRoomSpec {
    pub fn validate(&self) -> Result<(), GeometryError> {
        validate_footprint(self.width, self.depth)?;
        if self.height <= 0.0 || self.wall_thickness <= 0.0 {
            return Err(GeometryError::InvalidDimensions);
        }
        Ok(())
    }
}

/// Build the floor slab (top face at Y = 0, thin underside for lighting).
pub fn build_floor_mesh(spec: &RectangularRoomSpec) -> Result<MeshData, GeometryError> {
    spec.validate()?;
    let hw = spec.width * 0.5;
    let hd = spec.depth * 0.5;
    let mut mesh = MeshData::new();

    // Top face (Y+) — walked on from above; normal +Y.
    let a = Vec3::new(-hw, 0.0, -hd);
    let b = Vec3::new(hw, 0.0, -hd);
    let c = Vec3::new(hw, 0.0, hd);
    let d = Vec3::new(-hw, 0.0, hd);
    mesh.push_quad(a, b, c, d, Vec3::Y);

    // Thin underside so the slab is visible from below if camera dips.
    let y = -0.02;
    mesh.push_quad(
        Vec3::new(-hw, y, hd),
        Vec3::new(hw, y, hd),
        Vec3::new(hw, y, -hd),
        Vec3::new(-hw, y, -hd),
        -Vec3::Y,
    );

    Ok(mesh)
}

/// Build a ceiling slab at `Y = height` (interior underside faces −Y).
pub fn build_ceiling_mesh(spec: &RectangularRoomSpec) -> Result<MeshData, GeometryError> {
    spec.validate()?;
    let hw = spec.width * 0.5;
    let hd = spec.depth * 0.5;
    let y = spec.height;
    let mut mesh = MeshData::new();

    // Underside visible from inside the room.
    mesh.push_quad(
        Vec3::new(-hw, y, hd),
        Vec3::new(hw, y, hd),
        Vec3::new(hw, y, -hd),
        Vec3::new(-hw, y, -hd),
        -Vec3::Y,
    );
    // Thin top so the slab has volume when viewed from above.
    let yt = y + 0.02;
    mesh.push_quad(
        Vec3::new(-hw, yt, -hd),
        Vec3::new(hw, yt, -hd),
        Vec3::new(hw, yt, hd),
        Vec3::new(-hw, yt, hd),
        Vec3::Y,
    );

    Ok(mesh)
}

/// Build a single wall (inner + outer faces, with opening cutouts).
pub fn build_wall_mesh(
    spec: &RectangularRoomSpec,
    face: WallFace,
) -> Result<MeshData, GeometryError> {
    spec.validate()?;
    let openings: Vec<OpeningSpan> = spec
        .openings
        .iter()
        .filter_map(|(f, span)| (*f == face).then_some(*span))
        .collect();

    let wall_len = match face {
        WallFace::North | WallFace::South => spec.width,
        WallFace::East | WallFace::West => spec.depth,
    };

    Ok(extrude_wall_with_openings(
        face,
        wall_len,
        spec.height,
        spec.wall_thickness,
        &openings,
        spec.width,
        spec.depth,
    ))
}

/// Build all four walls as separate meshes: (face, mesh).
pub fn build_all_wall_meshes(
    spec: &RectangularRoomSpec,
) -> Result<Vec<(WallFace, MeshData)>, GeometryError> {
    spec.validate()?;
    let faces = [
        WallFace::South,
        WallFace::North,
        WallFace::West,
        WallFace::East,
    ];
    faces
        .into_iter()
        .map(|face| build_wall_mesh(spec, face).map(|m| (face, m)))
        .collect()
}

fn extrude_wall_with_openings(
    face: WallFace,
    wall_len: f32,
    wall_height: f32,
    thickness: f32,
    openings: &[OpeningSpan],
    room_width: f32,
    room_depth: f32,
) -> MeshData {
    let mut mesh = MeshData::new();
    let half_t = thickness * 0.5;

    // Partition the wall length into solid slabs around openings.
    let mut cuts: Vec<f32> = vec![0.0, wall_len];
    for o in openings {
        cuts.push(o.along.clamp(0.0, wall_len));
        cuts.push(o.end().clamp(0.0, wall_len));
    }
    cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

    for window in cuts.windows(2) {
        let x0 = window[0];
        let x1 = window[1];
        if x1 - x0 < 1e-4 {
            continue;
        }

        // Openings overlapping this column.
        let overlapping: Vec<OpeningSpan> = openings
            .iter()
            .copied()
            .filter(|o| o.along < x1 - 1e-4 && o.end() > x0 + 1e-4)
            .collect();

        if overlapping.is_empty() {
            // Full-height solid column.
            push_wall_column(
                &mut mesh,
                face,
                x0,
                x1,
                0.0,
                wall_height,
                half_t,
                room_width,
                room_depth,
            );
        } else {
            // Vertical bands: below / opening / above for each overlapping opening.
            // For Phase 2 we assume openings don't vertically stack on the same span.
            let o = overlapping[0];
            let sill = o.sill.clamp(0.0, wall_height);
            let top = o.top().clamp(0.0, wall_height);

            if sill > 1e-4 {
                push_wall_column(
                    &mut mesh, face, x0, x1, 0.0, sill, half_t, room_width, room_depth,
                );
            }
            if top < wall_height - 1e-4 {
                push_wall_column(
                    &mut mesh,
                    face,
                    x0,
                    x1,
                    top,
                    wall_height,
                    half_t,
                    room_width,
                    room_depth,
                );
            }
        }
    }

    mesh
}

fn push_wall_column(
    mesh: &mut MeshData,
    face: WallFace,
    along0: f32,
    along1: f32,
    y0: f32,
    y1: f32,
    half_t: f32,
    room_width: f32,
    room_depth: f32,
) {
    if y1 - y0 < 1e-4 || along1 - along0 < 1e-4 {
        return;
    }

    let (inner_normal, outer_normal) = match face {
        WallFace::South => (Vec3::Z, -Vec3::Z),
        WallFace::North => (-Vec3::Z, Vec3::Z),
        WallFace::West => (Vec3::X, -Vec3::X),
        WallFace::East => (-Vec3::X, Vec3::X),
    };

    let hw = room_width * 0.5;
    let hd = room_depth * 0.5;

    // Map wall-local (along, y) → world points on the inner face centerline, then offset by ±half_t.
    let point = |along: f32, y: f32, outward: f32| -> Vec3 {
        match face {
            WallFace::South => {
                let x = -hw + along;
                let z = -hd + outward;
                Vec3::new(x, y, z)
            }
            WallFace::North => {
                let x = -hw + along;
                let z = hd + outward;
                Vec3::new(x, y, z)
            }
            WallFace::West => {
                let x = -hw + outward;
                let z = -hd + along;
                Vec3::new(x, y, z)
            }
            WallFace::East => {
                let x = hw + outward;
                let z = -hd + along;
                Vec3::new(x, y, z)
            }
        }
    };

    // Inner face (toward room center): outward offset is −half_t along the outward axis
    // for S/W (outward is −Z/−X) wait — we defined point()'s `outward` as signed offset
    // along the wall's outward normal direction in world axes.
    let (inner_off, outer_off) = match face {
        WallFace::South => (half_t, -half_t), // +Z toward interior
        WallFace::North => (-half_t, half_t), // −Z toward interior
        WallFace::West => (half_t, -half_t),  // +X toward interior
        WallFace::East => (-half_t, half_t),  // −X toward interior
    };

    // Inner quad (CCW from inside looking at wall).
    let i00 = point(along0, y0, inner_off);
    let i10 = point(along1, y0, inner_off);
    let i11 = point(along1, y1, inner_off);
    let i01 = point(along0, y1, inner_off);
    mesh.push_quad(i00, i10, i11, i01, inner_normal);

    // Outer quad (CCW from outside).
    let o00 = point(along0, y0, outer_off);
    let o10 = point(along1, y0, outer_off);
    let o11 = point(along1, y1, outer_off);
    let o01 = point(along0, y1, outer_off);
    mesh.push_quad(o10, o00, o01, o11, outer_normal);

    // Top cap
    mesh.push_quad(
        point(along0, y1, inner_off),
        point(along1, y1, inner_off),
        point(along1, y1, outer_off),
        point(along0, y1, outer_off),
        Vec3::Y,
    );

    // Vertical edge caps at along0 / along1 (helps lighting at opening sides).
    let edge_n0 = match face {
        WallFace::South | WallFace::North => -Vec3::X,
        WallFace::West | WallFace::East => -Vec3::Z,
    };
    let edge_n1 = -edge_n0;
    mesh.push_quad(
        point(along0, y0, outer_off),
        point(along0, y0, inner_off),
        point(along0, y1, inner_off),
        point(along0, y1, outer_off),
        edge_n0,
    );
    mesh.push_quad(
        point(along1, y0, inner_off),
        point(along1, y0, outer_off),
        point(along1, y1, outer_off),
        point(along1, y1, inner_off),
        edge_n1,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_spec() -> RectangularRoomSpec {
        RectangularRoomSpec {
            width: 5.0,
            depth: 4.0,
            height: 2.7,
            wall_thickness: 0.15,
            openings: vec![(
                WallFace::South,
                OpeningSpan {
                    along: 2.0,
                    width: 0.9,
                    sill: 0.0,
                    height: 2.1,
                },
            )],
        }
    }

    #[test]
    fn floor_has_triangles() {
        let mesh = build_floor_mesh(&sample_spec()).unwrap();
        assert!(!mesh.is_empty());
        assert_eq!(mesh.indices.len() % 3, 0);
    }

    #[test]
    fn walls_generated_for_all_faces() {
        let walls = build_all_wall_meshes(&sample_spec()).unwrap();
        assert_eq!(walls.len(), 4);
        for (_, mesh) in &walls {
            assert!(!mesh.is_empty());
        }
    }
}
