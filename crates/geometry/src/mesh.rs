//! Bevy-free triangle mesh payload.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Indexed triangle mesh in world space (Y-up).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl MeshData {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Append a triangle (CCW winding when viewed along the normal).
    pub fn push_triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, normal: Vec3, uv_scale: f32) {
        let base = self.positions.len() as u32;
        let n = normal.normalize_or_zero();
        let n_arr = [n.x, n.y, n.z];

        for (p, uv) in [
            (a, [0.0, 0.0]),
            (b, [uv_scale, 0.0]),
            (c, [uv_scale * 0.5, uv_scale]),
        ] {
            self.positions.push([p.x, p.y, p.z]);
            self.normals.push(n_arr);
            self.uvs.push(uv);
        }
        self.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }

    /// Append a quad as two triangles. `a-b-c-d` in CCW order when viewed along `normal`.
    pub fn push_quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, normal: Vec3) {
        let base = self.positions.len() as u32;
        let n = normal.normalize_or_zero();
        let n_arr = [n.x, n.y, n.z];

        let width = a.distance(b).max(1e-4);
        let height = a.distance(d).max(1e-4);

        for (p, uv) in [
            (a, [0.0, 0.0]),
            (b, [width, 0.0]),
            (c, [width, height]),
            (d, [0.0, height]),
        ] {
            self.positions.push([p.x, p.y, p.z]);
            self.normals.push(n_arr);
            self.uvs.push(uv);
        }

        // a-b-c and a-c-d
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    pub fn append(&mut self, other: &MeshData) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.uvs.extend_from_slice(&other.uvs);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }

    /// Axis-aligned box with min/max corners (Y-up). Outward-facing CCW normals.
    pub fn push_box(&mut self, min: Vec3, max: Vec3) {
        let (x0, y0, z0) = (min.x, min.y, min.z);
        let (x1, y1, z1) = (max.x, max.y, max.z);

        // +Y top: (+Z) × (+X) = +Y
        self.push_quad(
            Vec3::new(x0, y1, z0),
            Vec3::new(x0, y1, z1),
            Vec3::new(x1, y1, z1),
            Vec3::new(x1, y1, z0),
            Vec3::Y,
        );
        // -Y bottom: (+X) × (+Z) = -Y
        self.push_quad(
            Vec3::new(x0, y0, z0),
            Vec3::new(x1, y0, z0),
            Vec3::new(x1, y0, z1),
            Vec3::new(x0, y0, z1),
            -Vec3::Y,
        );
        // +Z front: (+X) × (+Y) = +Z
        self.push_quad(
            Vec3::new(x0, y0, z1),
            Vec3::new(x1, y0, z1),
            Vec3::new(x1, y1, z1),
            Vec3::new(x0, y1, z1),
            Vec3::Z,
        );
        // -Z back: (-X) × (+Y) = -Z
        self.push_quad(
            Vec3::new(x1, y0, z0),
            Vec3::new(x0, y0, z0),
            Vec3::new(x0, y1, z0),
            Vec3::new(x1, y1, z0),
            -Vec3::Z,
        );
        // +X right: (-Z) × (+Y) = +X
        self.push_quad(
            Vec3::new(x1, y0, z1),
            Vec3::new(x1, y0, z0),
            Vec3::new(x1, y1, z0),
            Vec3::new(x1, y1, z1),
            Vec3::X,
        );
        // -X left: (+Z) × (+Y) = -X
        self.push_quad(
            Vec3::new(x0, y0, z0),
            Vec3::new(x0, y0, z1),
            Vec3::new(x0, y1, z1),
            Vec3::new(x0, y1, z0),
            -Vec3::X,
        );
    }

    /// Box centered on XZ at origin, sitting on Y=0, size = (width, height, depth).
    pub fn push_box_on_floor(&mut self, width: f32, height: f32, depth: f32) {
        let hw = width * 0.5;
        let hd = depth * 0.5;
        self.push_box(Vec3::new(-hw, 0.0, -hd), Vec3::new(hw, height, hd));
    }

    /// Axis-aligned bounds of all positions (empty → None).
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut iter = self.positions.iter();
        let first = iter.next()?;
        let mut min = Vec3::from_array(*first);
        let mut max = min;
        for p in iter {
            let v = Vec3::from_array(*p);
            min = min.min(v);
            max = max.max(v);
        }
        Some((min, max))
    }
}
