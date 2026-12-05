//! Furniture / room collision checks (warnings only — no hard blocks).

use domain::{EntityId, OpeningKind, Room, RoomId};
use furniture::FurnitureInstance;
use geometry::{Aabb2, OpeningSpan};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Soft collision / placement warning for the editor UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CollisionWarning {
    OutsideRoom {
        furniture_id: EntityId,
        room_id: RoomId,
    },
    IntersectsWall {
        furniture_id: EntityId,
        room_id: RoomId,
    },
    OverlapsFurniture {
        a: EntityId,
        b: EntityId,
    },
    BlocksDoor {
        furniture_id: EntityId,
        room_id: RoomId,
    },
}

impl CollisionWarning {
    pub fn message(&self) -> String {
        match self {
            Self::OutsideRoom { .. } => "Furniture is outside the room".into(),
            Self::IntersectsWall { .. } => "Furniture intersects a wall".into(),
            Self::OverlapsFurniture { .. } => "Furniture overlaps another piece".into(),
            Self::BlocksDoor { .. } => "Furniture may block a doorway".into(),
        }
    }
}

/// Simplified collision representation for procedural and imported furniture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CollisionGeometrySpec {
    /// Default fast oriented floor bounding box derived from `dimensions` + `yaw`.
    #[default]
    BoundingBox,
    /// Simplified 2D convex footprint polygon in local XZ space (never raw dense triangles).
    ConvexFootprint { hull_xz: Vec<[f32; 2]> },
}

/// Compute a simplified counter-clockwise 2D convex hull in XZ (`max_vertices` cap, default <= 24).
pub fn compute_convex_hull_xz(points: &[[f32; 2]], max_vertices: usize) -> Vec<[f32; 2]> {
    if points.is_empty() {
        return Vec::new();
    }
    // Quantize slightly to deduplicate dense mesh vertices on XZ.
    let mut pts: Vec<[f32; 2]> = points
        .iter()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .map(|p| {
            [
                (p[0] * 1000.0).round() / 1000.0,
                (p[1] * 1000.0).round() / 1000.0,
            ]
        })
        .collect();
    pts.sort_by(|a, b| {
        a[0].partial_cmp(&b[0])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a[1].partial_cmp(&b[1]).unwrap_or(std::cmp::Ordering::Equal))
    });
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4);
    if pts.len() <= 2 {
        return pts;
    }

    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| -> f32 {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };

    let mut lower: Vec<[f32; 2]> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }

    let mut upper: Vec<[f32; 2]> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }

    lower.pop();
    upper.pop();
    lower.extend(upper);

    let cap = max_vertices.max(4);
    if lower.len() > cap {
        let step = lower.len() as f32 / cap as f32;
        (0..cap)
            .map(|i| lower[((i as f32 * step).floor() as usize).min(lower.len() - 1)])
            .collect()
    } else {
        lower
    }
}

/// World-space floor AABB for a convex XZ footprint rotated by `instance.yaw` and scaled to `instance.dimensions` if resized.
pub fn convex_footprint_floor_aabb(
    instance: &FurnitureInstance,
    hull_xz: &[[f32; 2]],
    base_dimensions: Option<Vec3>,
) -> Aabb2 {
    if hull_xz.len() < 3 {
        return furniture_floor_aabb(instance);
    }
    let (sx, sz) = match base_dimensions {
        Some(base) if base.x > 1e-4 && base.z > 1e-4 => (
            instance.dimensions.x / base.x,
            instance.dimensions.z / base.z,
        ),
        _ => (1.0, 1.0),
    };
    let cos = instance.yaw.cos();
    let sin = instance.yaw.sin();
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for p in hull_xz {
        let lx = p[0] * sx;
        let lz = p[1] * sz;
        let world = Vec2::new(
            instance.position.x + lx * cos - lz * sin,
            instance.position.z + lx * sin + lz * cos,
        );
        min = min.min(world);
        max = max.max(world);
    }
    Aabb2 { min, max }
}

/// Separating Axis Theorem (SAT) overlap test for two convex 2D polygons in world XZ space.
pub fn convex_polygons_overlap(poly_a: &[Vec2], poly_b: &[Vec2]) -> bool {
    if poly_a.len() < 3 || poly_b.len() < 3 {
        return false;
    }
    for poly in [poly_a, poly_b] {
        for i in 0..poly.len() {
            let p1 = poly[i];
            let p2 = poly[(i + 1) % poly.len()];
            let edge = p2 - p1;
            let axis = Vec2::new(-edge.y, edge.x);
            if axis.length_squared() < 1e-10 {
                continue;
            }
            let (mut min_a, mut max_a) = (f32::INFINITY, f32::NEG_INFINITY);
            for &v in poly_a {
                let proj = v.dot(axis);
                min_a = min_a.min(proj);
                max_a = max_a.max(proj);
            }
            let (mut min_b, mut max_b) = (f32::INFINITY, f32::NEG_INFINITY);
            for &v in poly_b {
                let proj = v.dot(axis);
                min_b = min_b.min(proj);
                max_b = max_b.max(proj);
            }
            if max_a < min_b || max_b < min_a {
                return false;
            }
        }
    }
    true
}

/// Returns true when two floor AABBs overlap.
pub fn aabbs_overlap(a: Aabb2, b: Aabb2) -> bool {
    a.intersects(b)
}

/// World-space floor AABB for a furniture footprint (yaw-aware via corner hull).
pub fn furniture_floor_aabb(instance: &FurnitureInstance) -> Aabb2 {
    let hw = instance.dimensions.x * 0.5;
    let hd = instance.dimensions.z * 0.5;
    let cos = instance.yaw.cos();
    let sin = instance.yaw.sin();
    let corners = [
        Vec2::new(-hw, -hd),
        Vec2::new(hw, -hd),
        Vec2::new(hw, hd),
        Vec2::new(-hw, hd),
    ];
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for c in corners {
        let world = Vec2::new(
            instance.position.x + c.x * cos - c.y * sin,
            instance.position.z + c.x * sin + c.y * cos,
        );
        min = min.min(world);
        max = max.max(world);
    }
    Aabb2 { min, max }
}

/// Room interior floor AABB (inside of walls), world space.
pub fn room_inner_aabb(room: &Room) -> Aabb2 {
    let inset = room.wall_thickness.max(0.05);
    let hw = (room.width * 0.5 - inset).max(0.05);
    let hd = (room.depth * 0.5 - inset).max(0.05);
    Aabb2 {
        min: Vec2::new(room.origin_x - hw, room.origin_z - hd),
        max: Vec2::new(room.origin_x + hw, room.origin_z + hd),
    }
}

/// Outer room footprint AABB (outer wall face approx), world space.
pub fn room_outer_aabb(room: &Room) -> Aabb2 {
    let hw = room.width * 0.5;
    let hd = room.depth * 0.5;
    Aabb2 {
        min: Vec2::new(room.origin_x - hw, room.origin_z - hd),
        max: Vec2::new(room.origin_x + hw, room.origin_z + hd),
    }
}

fn aabb_fully_inside(inner: Aabb2, outer: Aabb2) -> bool {
    inner.min.x >= outer.min.x - 1e-3
        && inner.min.y >= outer.min.y - 1e-3
        && inner.max.x <= outer.max.x + 1e-3
        && inner.max.y <= outer.max.y + 1e-3
}

/// Door clearance strip just inside the wall opening (world XZ).
pub fn door_clearance_aabb(room: &Room) -> Vec<Aabb2> {
    let mut out = Vec::new();
    let clearance = 0.7_f32; // meters into the room
    let half_t = room.wall_thickness * 0.5;

    for opening in room.openings.iter().filter(|o| o.kind == OpeningKind::Door) {
        let along0 = opening.offset;
        let along1 = opening.offset + opening.width;
        match opening.wall {
            domain::WallSide::South => {
                let z0 = room.origin_z - room.depth * 0.5 + half_t;
                let z1 = z0 + clearance;
                let x0 = room.origin_x - room.width * 0.5 + along0;
                let x1 = room.origin_x - room.width * 0.5 + along1;
                out.push(Aabb2 {
                    min: Vec2::new(x0.min(x1), z0.min(z1)),
                    max: Vec2::new(x0.max(x1), z0.max(z1)),
                });
            }
            domain::WallSide::North => {
                let z1 = room.origin_z + room.depth * 0.5 - half_t;
                let z0 = z1 - clearance;
                let x0 = room.origin_x - room.width * 0.5 + along0;
                let x1 = room.origin_x - room.width * 0.5 + along1;
                out.push(Aabb2 {
                    min: Vec2::new(x0.min(x1), z0.min(z1)),
                    max: Vec2::new(x0.max(x1), z0.max(z1)),
                });
            }
            domain::WallSide::West => {
                let x0 = room.origin_x - room.width * 0.5 + half_t;
                let x1 = x0 + clearance;
                let z0 = room.origin_z - room.depth * 0.5 + along0;
                let z1 = room.origin_z - room.depth * 0.5 + along1;
                out.push(Aabb2 {
                    min: Vec2::new(x0.min(x1), z0.min(z1)),
                    max: Vec2::new(x0.max(x1), z0.max(z1)),
                });
            }
            domain::WallSide::East => {
                let x1 = room.origin_x + room.width * 0.5 - half_t;
                let x0 = x1 - clearance;
                let z0 = room.origin_z - room.depth * 0.5 + along0;
                let z1 = room.origin_z - room.depth * 0.5 + along1;
                out.push(Aabb2 {
                    min: Vec2::new(x0.min(x1), z0.min(z1)),
                    max: Vec2::new(x0.max(x1), z0.max(z1)),
                });
            }
        }
    }
    out
}

/// Evaluate placement warnings for one furniture piece against its room and peers.
pub fn evaluate_instance(
    room: &Room,
    all: &[FurnitureInstance],
    subject: &FurnitureInstance,
) -> Vec<CollisionWarning> {
    let mut warnings = Vec::new();
    if subject.room_id != room.id {
        return warnings;
    }

    let foot = furniture_floor_aabb(subject);
    let outer = room_outer_aabb(room);
    let inner = room_inner_aabb(room);

    if !aabb_fully_inside(foot, outer) {
        warnings.push(CollisionWarning::OutsideRoom {
            furniture_id: subject.id,
            room_id: room.id,
        });
    } else if !aabb_fully_inside(foot, inner) {
        warnings.push(CollisionWarning::IntersectsWall {
            furniture_id: subject.id,
            room_id: room.id,
        });
    }

    for other in all {
        if other.id == subject.id || other.room_id != subject.room_id {
            continue;
        }
        if aabbs_overlap(foot, furniture_floor_aabb(other)) {
            // Canonical order to avoid duplicate pairs when scanning all.
            let (a, b) = if subject.id.as_uuid() < other.id.as_uuid() {
                (subject.id, other.id)
            } else {
                (other.id, subject.id)
            };
            let pair = CollisionWarning::OverlapsFurniture { a, b };
            if !warnings.contains(&pair) {
                warnings.push(pair);
            }
        }
    }

    for door in door_clearance_aabb(room) {
        if aabbs_overlap(foot, door) {
            warnings.push(CollisionWarning::BlocksDoor {
                furniture_id: subject.id,
                room_id: room.id,
            });
            break;
        }
    }

    warnings
}

/// Evaluate all furniture in a room.
pub fn evaluate_room(room: &Room, furniture: &[FurnitureInstance]) -> Vec<CollisionWarning> {
    evaluate_room_with_plan(room, std::slice::from_ref(room), furniture, None)
}

fn point_inside_any_room_outer(point: Vec2, rooms: &[Room]) -> bool {
    rooms.iter().any(|r| {
        let outer = room_outer_aabb(r);
        point.x >= outer.min.x - 1e-3
            && point.y >= outer.min.y - 1e-3
            && point.x <= outer.max.x + 1e-3
            && point.y <= outer.max.y + 1e-3
    })
}

fn aabb_inside_rooms_union(foot: Aabb2, rooms: &[Room]) -> bool {
    if rooms.is_empty() {
        return false;
    }
    let mid_x = (foot.min.x + foot.max.x) * 0.5;
    let mid_y = (foot.min.y + foot.max.y) * 0.5;
    let samples = [
        Vec2::new(foot.min.x, foot.min.y),
        Vec2::new(foot.max.x, foot.min.y),
        Vec2::new(foot.max.x, foot.max.y),
        Vec2::new(foot.min.x, foot.max.y),
        Vec2::new(mid_x, foot.min.y),
        Vec2::new(mid_x, foot.max.y),
        Vec2::new(foot.min.x, mid_y),
        Vec2::new(foot.max.x, mid_y),
        Vec2::new(mid_x, mid_y),
    ];
    samples
        .into_iter()
        .all(|pt| point_inside_any_room_outer(pt, rooms))
}

fn aabb_hits_plan_walls(foot: Aabb2, walls: &[WalkWall]) -> bool {
    let mid_x = (foot.min.x + foot.max.x) * 0.5;
    let mid_y = (foot.min.y + foot.max.y) * 0.5;
    let samples = [
        Vec2::new(foot.min.x, foot.min.y),
        Vec2::new(foot.max.x, foot.min.y),
        Vec2::new(foot.max.x, foot.max.y),
        Vec2::new(foot.min.x, foot.max.y),
        Vec2::new(mid_x, foot.min.y),
        Vec2::new(mid_x, foot.max.y),
        Vec2::new(foot.min.x, mid_y),
        Vec2::new(foot.max.x, mid_y),
        Vec2::new(mid_x, mid_y),
    ];
    if samples.into_iter().any(|pt| plan_walls_block(pt, 0.0, walls)) {
        return true;
    }
    for wall in walls {
        let clamped_start = Vec2::new(
            wall.start.x.clamp(foot.min.x, foot.max.x),
            wall.start.y.clamp(foot.min.y, foot.max.y),
        );
        let clamped_end = Vec2::new(
            wall.end.x.clamp(foot.min.x, foot.max.x),
            wall.end.y.clamp(foot.min.y, foot.max.y),
        );
        let clamped_mid = (clamped_start + clamped_end) * 0.5;
        for pt in [clamped_start, clamped_end, clamped_mid] {
            if plan_wall_blocks(pt, 0.0, wall) {
                return true;
            }
        }
    }
    false
}

/// Evaluate all furniture in a room, taking multi-room layout and optional `plan_walls` into account.
pub fn evaluate_room_with_plan(
    room: &Room,
    all_rooms: &[Room],
    furniture: &[FurnitureInstance],
    plan_walls: Option<&[WalkWall]>,
) -> Vec<CollisionWarning> {
    let use_plan = plan_walls.map(|w| !w.is_empty()).unwrap_or(false);
    if !use_plan {
        let mut all = Vec::new();
        for item in furniture.iter().filter(|f| f.room_id == room.id) {
            for w in evaluate_instance(room, furniture, item) {
                if !all.contains(&w) {
                    all.push(w);
                }
            }
        }
        return all;
    }

    let walls = plan_walls.unwrap_or(&[]);
    let rooms_slice = if all_rooms.is_empty() {
        std::slice::from_ref(room)
    } else {
        all_rooms
    };
    let mut warnings = Vec::new();

    for subject in furniture.iter().filter(|f| f.room_id == room.id) {
        let foot = furniture_floor_aabb(subject);
        if !aabb_inside_rooms_union(foot, rooms_slice) {
            let w = CollisionWarning::OutsideRoom {
                furniture_id: subject.id,
                room_id: room.id,
            };
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        } else if aabb_hits_plan_walls(foot, walls) {
            let w = CollisionWarning::IntersectsWall {
                furniture_id: subject.id,
                room_id: room.id,
            };
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        }

        for other in furniture {
            if other.id == subject.id {
                continue;
            }
            if aabbs_overlap(foot, furniture_floor_aabb(other)) {
                let (a, b) = if subject.id.as_uuid() < other.id.as_uuid() {
                    (subject.id, other.id)
                } else {
                    (other.id, subject.id)
                };
                let pair = CollisionWarning::OverlapsFurniture { a, b };
                if !warnings.contains(&pair) {
                    warnings.push(pair);
                }
            }
        }

        for door in door_clearance_aabb(room) {
            if aabbs_overlap(foot, door) {
                let w = CollisionWarning::BlocksDoor {
                    furniture_id: subject.id,
                    room_id: room.id,
                };
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
                break;
            }
        }
    }

    warnings
}

/// Snap a world XZ point to a grid.
pub fn snap_to_grid(point: Vec2, grid: f32) -> Vec2 {
    if grid <= 1e-6 {
        return point;
    }
    Vec2::new(
        (point.x / grid).round() * grid,
        (point.y / grid).round() * grid,
    )
}

/// Optionally snap toward the nearest inner wall face if within `distance`.
pub fn snap_to_walls(point: Vec2, half_size: Vec2, room: &Room, distance: f32) -> Vec2 {
    let inner = room_inner_aabb(room);
    let mut p = point;
    let left = inner.min.x + half_size.x;
    let right = inner.max.x - half_size.x;
    let south = inner.min.y + half_size.y;
    let north = inner.max.y - half_size.y;

    if (p.x - left).abs() <= distance {
        p.x = left;
    } else if (p.x - right).abs() <= distance {
        p.x = right;
    }
    if (p.y - south).abs() <= distance {
        p.y = south;
    } else if (p.y - north).abs() <= distance {
        p.y = north;
    }
    p
}

/// Align furniture footprint edges to nearby peers when within `distance`.
///
/// `point` is the proposed center on XZ (`Vec2` = x,z). `half_size` is half width/depth.
pub fn snap_to_furniture_align(
    point: Vec2,
    half_size: Vec2,
    exclude: Option<EntityId>,
    others: &[FurnitureInstance],
    distance: f32,
) -> Vec2 {
    if distance <= 1e-6 || others.is_empty() {
        return point;
    }

    let mut best_x: Option<(f32, f32)> = None; // (abs_delta, new_center_x)
    let mut best_z: Option<(f32, f32)> = None;

    let consider_x = |edge_offset: f32, o_edge: f32, best: &mut Option<(f32, f32)>| {
        let cur = point.x + edge_offset;
        let delta = o_edge - cur;
        let ad = delta.abs();
        if ad <= distance && best.map(|(b, _)| ad < b).unwrap_or(true) {
            *best = Some((ad, point.x + delta));
        }
    };
    let consider_z = |edge_offset: f32, o_edge: f32, best: &mut Option<(f32, f32)>| {
        let cur = point.y + edge_offset;
        let delta = o_edge - cur;
        let ad = delta.abs();
        if ad <= distance && best.map(|(b, _)| ad < b).unwrap_or(true) {
            *best = Some((ad, point.y + delta));
        }
    };

    for other in others {
        if exclude == Some(other.id) {
            continue;
        }
        let o = furniture_floor_aabb(other);
        for (off, edge) in [
            (-half_size.x, o.min.x),
            (-half_size.x, o.max.x),
            (half_size.x, o.min.x),
            (half_size.x, o.max.x),
        ] {
            consider_x(off, edge, &mut best_x);
        }
        for (off, edge) in [
            (-half_size.y, o.min.y),
            (-half_size.y, o.max.y),
            (half_size.y, o.min.y),
            (half_size.y, o.max.y),
        ] {
            consider_z(off, edge, &mut best_z);
        }
    }

    Vec2::new(
        best_x.map(|(_, x)| x).unwrap_or(point.x),
        best_z.map(|(_, z)| z).unwrap_or(point.y),
    )
}

/// Ray–floor intersection (Y = 0 plane). Returns world XZ as Vec3 (y=0).
pub fn ray_floor_hit(origin: Vec3, direction: Vec3) -> Option<Vec3> {
    if direction.y.abs() < 1e-6 {
        return None;
    }
    let t = -origin.y / direction.y;
    if t < 0.0 {
        return None;
    }
    let p = origin + direction * t;
    Some(Vec3::new(p.x, 0.0, p.z))
}

/// Default horizontal radius for first-person walk collision (meters).
pub const WALK_RADIUS_DEFAULT: f32 = 0.22;

/// Furniture shorter than this does not block walking (rugs / mats).
const WALK_FURNITURE_MIN_HEIGHT: f32 = 0.15;

/// Openings with sill below this are treated as walk-through (doors), not windows.
const WALK_PASSABLE_SILL: f32 = 0.15;

/// How far a door corridor extends past the wall on each side (meters).
const DOOR_CORRIDOR_EXTENT: f32 = 0.85;

/// Centerline wall used for Journey collision when `plan_solids` are rendered
/// instead of per-room rectangular walls (open-plan interiors have no phantom sides).
#[derive(Debug, Clone, PartialEq)]
pub struct WalkWall {
    pub start: Vec2,
    pub end: Vec2,
    pub thickness: f32,
    pub openings: Vec<OpeningSpan>,
}

fn circle_overlaps_aabb(center: Vec2, radius: f32, aabb: Aabb2) -> bool {
    let qx = center.x.clamp(aabb.min.x, aabb.max.x);
    let qy = center.y.clamp(aabb.min.y, aabb.max.y);
    let dx = center.x - qx;
    let dy = center.y - qy;
    dx * dx + dy * dy < radius * radius
}

fn expand_aabb(aabb: Aabb2, pad: f32) -> Aabb2 {
    Aabb2 {
        min: Vec2::new(aabb.min.x - pad, aabb.min.y - pad),
        max: Vec2::new(aabb.max.x + pad, aabb.max.y + pad),
    }
}

fn door_gaps_on_wall(room: &Room, side: domain::WallSide) -> Vec<(f32, f32)> {
    room.openings
        .iter()
        .filter(|o| o.kind == OpeningKind::Door && o.wall == side)
        .map(|o| (o.offset, o.offset + o.width))
        .collect()
}

fn emit_wall_segments(
    out: &mut Vec<Aabb2>,
    along0: f32,
    along1: f32,
    gaps: &[(f32, f32)],
    make: &dyn Fn(f32, f32) -> Aabb2,
) {
    let mut cuts: Vec<(f32, f32)> = gaps
        .iter()
        .copied()
        .filter(|(a, b)| *b > *a + 1e-4)
        .collect();
    cuts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (a, b) in cuts {
        if let Some((_, end)) = merged.last_mut() {
            if a <= *end + 1e-4 {
                *end = (*end).max(b);
                continue;
            }
        }
        merged.push((a, b));
    }

    let mut cursor = along0;
    for (ga, gb) in merged {
        let ga = ga.clamp(along0, along1);
        let gb = gb.clamp(along0, along1);
        if ga > cursor + 1e-4 {
            out.push(make(cursor, ga));
        }
        cursor = cursor.max(gb);
    }
    if along1 > cursor + 1e-4 {
        out.push(make(cursor, along1));
    }
}

/// Solid wall slabs for a room with door openings punched out.
pub fn wall_solid_aabbs(room: &Room) -> Vec<Aabb2> {
    let t = room.wall_thickness.max(0.05);
    let ox = room.origin_x;
    let oz = room.origin_z;
    let hw = room.width * 0.5;
    let hd = room.depth * 0.5;
    let x0 = ox - hw;
    let z0 = oz - hd;
    let mut out = Vec::new();

    let south_gaps = door_gaps_on_wall(room, domain::WallSide::South);
    emit_wall_segments(&mut out, 0.0, room.width, &south_gaps, &|a, b| Aabb2 {
        min: Vec2::new(x0 + a, oz - hd),
        max: Vec2::new(x0 + b, oz - hd + t),
    });

    let north_gaps = door_gaps_on_wall(room, domain::WallSide::North);
    emit_wall_segments(&mut out, 0.0, room.width, &north_gaps, &|a, b| Aabb2 {
        min: Vec2::new(x0 + a, oz + hd - t),
        max: Vec2::new(x0 + b, oz + hd),
    });

    let west_gaps = door_gaps_on_wall(room, domain::WallSide::West);
    emit_wall_segments(&mut out, 0.0, room.depth, &west_gaps, &|a, b| Aabb2 {
        min: Vec2::new(ox - hw, z0 + a),
        max: Vec2::new(ox - hw + t, z0 + b),
    });

    let east_gaps = door_gaps_on_wall(room, domain::WallSide::East);
    emit_wall_segments(&mut out, 0.0, room.depth, &east_gaps, &|a, b| Aabb2 {
        min: Vec2::new(ox + hw - t, z0 + a),
        max: Vec2::new(ox + hw, z0 + b),
    });

    out
}

/// Door passage volumes that cut through the wall and extend into/out of the room.
pub fn door_portal_aabb(room: &Room) -> Vec<Aabb2> {
    let mut out = Vec::new();
    let t = room.wall_thickness.max(0.05);
    let into = DOOR_CORRIDOR_EXTENT;

    for opening in room.openings.iter().filter(|o| o.kind == OpeningKind::Door) {
        let along0 = opening.offset;
        let along1 = opening.offset + opening.width;
        match opening.wall {
            domain::WallSide::South => {
                let z_outer = room.origin_z - room.depth * 0.5;
                let x0 = room.origin_x - room.width * 0.5 + along0;
                let x1 = room.origin_x - room.width * 0.5 + along1;
                out.push(Aabb2 {
                    min: Vec2::new(x0.min(x1), z_outer - into),
                    max: Vec2::new(x0.max(x1), z_outer + t + into),
                });
            }
            domain::WallSide::North => {
                let z_outer = room.origin_z + room.depth * 0.5;
                let x0 = room.origin_x - room.width * 0.5 + along0;
                let x1 = room.origin_x - room.width * 0.5 + along1;
                out.push(Aabb2 {
                    min: Vec2::new(x0.min(x1), z_outer - t - into),
                    max: Vec2::new(x0.max(x1), z_outer + into),
                });
            }
            domain::WallSide::West => {
                let x_outer = room.origin_x - room.width * 0.5;
                let z0 = room.origin_z - room.depth * 0.5 + along0;
                let z1 = room.origin_z - room.depth * 0.5 + along1;
                out.push(Aabb2 {
                    min: Vec2::new(x_outer - into, z0.min(z1)),
                    max: Vec2::new(x_outer + t + into, z0.max(z1)),
                });
            }
            domain::WallSide::East => {
                let x_outer = room.origin_x + room.width * 0.5;
                let z0 = room.origin_z - room.depth * 0.5 + along0;
                let z1 = room.origin_z - room.depth * 0.5 + along1;
                out.push(Aabb2 {
                    min: Vec2::new(x_outer - t - into, z0.min(z1)),
                    max: Vec2::new(x_outer + into, z0.max(z1)),
                });
            }
        }
    }
    out
}

fn in_door_corridor(point: Vec2, radius: f32, rooms: &[Room]) -> bool {
    for room in rooms {
        for portal in door_portal_aabb(room) {
            // Widen slightly so the walker radius can enter the corridor.
            if expand_aabb(portal, radius * 0.5).contains_point(point) {
                return true;
            }
        }
    }
    false
}

fn wall_solids_block(point: Vec2, radius: f32, rooms: &[Room]) -> bool {
    for room in rooms {
        for solid in wall_solid_aabbs(room) {
            if circle_overlaps_aabb(point, radius, solid) {
                return true;
            }
        }
    }
    false
}

fn walk_passable_gaps(openings: &[OpeningSpan]) -> Vec<(f32, f32)> {
    openings
        .iter()
        .filter(|o| o.sill < WALK_PASSABLE_SILL && o.width > 1e-4)
        .map(|o| (o.along, o.along + o.width))
        .collect()
}

fn merge_along_gaps(gaps: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut cuts: Vec<(f32, f32)> = gaps
        .iter()
        .copied()
        .filter(|(a, b)| *b > *a + 1e-4)
        .collect();
    cuts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (a, b) in cuts {
        if let Some((_, end)) = merged.last_mut() {
            if a <= *end + 1e-4 {
                *end = (*end).max(b);
                continue;
            }
        }
        merged.push((a, b));
    }
    merged
}

fn circle_hits_thick_subsegment(
    center: Vec2,
    radius: f32,
    start: Vec2,
    dir: Vec2,
    along0: f32,
    along1: f32,
    half_t: f32,
) -> bool {
    let a = start + dir * along0;
    let b = start + dir * along1;
    let ab = b - a;
    let ab_len_sq = ab.length_squared();
    let t = if ab_len_sq < 1e-12 {
        0.0
    } else {
        ((center - a).dot(ab) / ab_len_sq).clamp(0.0, 1.0)
    };
    let closest = a + ab * t;
    let limit = radius + half_t;
    center.distance_squared(closest) < limit * limit
}

fn plan_wall_blocks(point: Vec2, radius: f32, wall: &WalkWall) -> bool {
    let delta = wall.end - wall.start;
    let len = delta.length();
    if len < 1e-4 {
        return false;
    }
    let dir = delta / len;
    let half_t = wall.thickness.max(0.05) * 0.5;
    let gaps = merge_along_gaps(&walk_passable_gaps(&wall.openings));
    let mut cursor = 0.0;
    for (ga, gb) in gaps {
        let ga = ga.clamp(0.0, len);
        let gb = gb.clamp(0.0, len);
        if ga > cursor + 1e-4
            && circle_hits_thick_subsegment(point, radius, wall.start, dir, cursor, ga, half_t)
        {
            return true;
        }
        cursor = cursor.max(gb);
    }
    if len > cursor + 1e-4
        && circle_hits_thick_subsegment(point, radius, wall.start, dir, cursor, len, half_t)
    {
        return true;
    }
    false
}

fn plan_walls_block(point: Vec2, radius: f32, walls: &[WalkWall]) -> bool {
    walls.iter().any(|w| plan_wall_blocks(point, radius, w))
}

fn in_plan_door_corridor(point: Vec2, radius: f32, walls: &[WalkWall]) -> bool {
    let pad = radius * 0.5;
    for wall in walls {
        let delta = wall.end - wall.start;
        let len = delta.length();
        if len < 1e-4 {
            continue;
        }
        let dir = delta / len;
        let right = Vec2::new(dir.y, -dir.x);
        let half_t = wall.thickness.max(0.05) * 0.5;
        let local = point - wall.start;
        let along = local.dot(dir);
        let perp = local.dot(right).abs();
        for o in wall
            .openings
            .iter()
            .filter(|o| o.sill < WALK_PASSABLE_SILL && o.width > 1e-4)
        {
            let a0 = o.along - pad;
            let a1 = o.along + o.width + pad;
            if along >= a0 && along <= a1 && perp <= half_t + DOOR_CORRIDOR_EXTENT + pad {
                return true;
            }
        }
    }
    false
}

fn inside_any_room(point: Vec2, rooms: &[Room]) -> bool {
    rooms
        .iter()
        .any(|room| expand_aabb(room_outer_aabb(room), 0.02).contains_point(point))
}

/// True when a walk position is inside the layout and not inside a solid wall.
///
/// When `plan_walls` is `Some` and non-empty (AI / CAD solids rendered instead of
/// per-room boxes), collision uses those centerlines so open-plan sides without a
/// solid are walkable. Otherwise rectangular room walls are used.
pub fn walkable_contains(
    point: Vec2,
    radius: f32,
    rooms: &[Room],
    plan_walls: Option<&[WalkWall]>,
) -> bool {
    let use_plan = plan_walls.map(|w| !w.is_empty()).unwrap_or(false);
    if use_plan {
        let walls = plan_walls.unwrap_or(&[]);
        if in_plan_door_corridor(point, radius, walls) {
            return true;
        }
        if plan_walls_block(point, radius, walls) {
            return false;
        }
        return inside_any_room(point, rooms);
    }

    // Door corridors always allow passage (overrides opposing room wall solids).
    if in_door_corridor(point, radius, rooms) {
        return true;
    }
    if wall_solids_block(point, radius, rooms) {
        return false;
    }
    inside_any_room(point, rooms)
}

/// True when the walker circle overlaps a blocking furniture footprint.
pub fn furniture_blocks(point: Vec2, radius: f32, furniture: &[FurnitureInstance]) -> bool {
    for item in furniture {
        if item.dimensions.y < WALK_FURNITURE_MIN_HEIGHT {
            continue;
        }
        if circle_overlaps_aabb(point, radius, furniture_floor_aabb(item)) {
            return true;
        }
    }
    false
}

/// Walk position is free of walls (outside walkable) and furniture.
pub fn is_walk_position_allowed(
    point: Vec2,
    radius: f32,
    rooms: &[Room],
    furniture: &[FurnitureInstance],
    plan_walls: Option<&[WalkWall]>,
) -> bool {
    // Furniture still blocks even in door corridors (clear the doorway).
    if furniture_blocks(point, radius, furniture) {
        return false;
    }
    walkable_contains(point, radius, rooms, plan_walls)
}

/// Move with axis separation so the walker slides along walls and furniture.
pub fn resolve_walk_move(
    from: Vec2,
    delta: Vec2,
    radius: f32,
    rooms: &[Room],
    furniture: &[FurnitureInstance],
    plan_walls: Option<&[WalkWall]>,
) -> Vec2 {
    let mut pos = from;
    let next_x = Vec2::new(from.x + delta.x, from.y);
    if is_walk_position_allowed(next_x, radius, rooms, furniture, plan_walls) {
        pos = next_x;
    }
    let next_z = Vec2::new(pos.x, pos.y + delta.y);
    if is_walk_position_allowed(next_z, radius, rooms, furniture, plan_walls) {
        pos = next_z;
    }
    pos
}

/// Find the most specific room whose inner or outer AABB contains `point` (prefers smaller area when rooms overlap).
/// Returns `None` when `point` is outside all rooms.
pub fn room_containing_point<'a>(point: Vec2, rooms: &'a [Room]) -> Option<&'a Room> {
    let area = |r: &Room| r.width * r.depth;
    if let Some(r) = rooms
        .iter()
        .filter(|r| room_inner_aabb(r).contains_point(point))
        .min_by(|a, b| {
            area(a)
                .partial_cmp(&area(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    {
        return Some(r);
    }
    rooms
        .iter()
        .filter(|r| room_outer_aabb(r).contains_point(point))
        .min_by(|a, b| {
            area(a)
                .partial_cmp(&area(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// Find the room whose inner/outer AABB contains `point`, falling back to `fallback_room_id` or `rooms.first()`.
pub fn active_room_for_point<'a>(
    point: Vec2,
    fallback_room_id: RoomId,
    rooms: &'a [Room],
) -> Option<&'a Room> {
    room_containing_point(point, rooms)
        .or_else(|| rooms.iter().find(|r| r.id == fallback_room_id))
        .or_else(|| rooms.first())
}

#[derive(Debug, Clone, Copy)]
struct WallRayHit {
    face_pt: Vec2,
    dist_from_edge: f32,
    is_opening: bool,
}

/// Cast a ray from `center` along `ray_dir`, measuring clearance from the furniture's leading edge
/// (`center + ray_dir * half_extent`). Stops at the first wall segment hit; if that hit falls inside
/// a passable doorway opening, `is_opening` is true so the caller can render it as a `RoomBoundary`
/// threshold instead of shooting through the doorway into another room's far wall.
fn ray_nearest_walk_wall_hit(
    center: Vec2,
    half_extent: f32,
    ray_dir: Vec2,
    walls: &[WalkWall],
) -> Option<WallRayHit> {
    let mut best: Option<(f32, WallRayHit)> = None;
    for wall in walls {
        let delta = wall.end - wall.start;
        let len = delta.length();
        if len < 1e-4 {
            continue;
        }
        let dir = delta / len;
        let normal = Vec2::new(-dir.y, dir.x);
        let dn = ray_dir.dot(normal);
        if dn.abs() <= 0.1 {
            continue;
        }
        let half_t = wall.thickness.max(0.05) * 0.5;
        let ro = center - wall.start;
        let t_center = -ro.dot(normal) / dn;
        if t_center < -1e-3 {
            continue;
        }
        let u = ro.dot(dir) + t_center * ray_dir.dot(dir);
        if u < -1e-3 || u > len + 1e-3 {
            continue;
        }
        let t_face = t_center - half_t / dn.abs();
        let gap = t_face - half_extent;
        // Skip walls that the leading edge has already pushed completely past.
        if gap < -0.05 {
            continue;
        }
        let gaps = merge_along_gaps(&walk_passable_gaps(&wall.openings));
        let in_opening = gaps
            .iter()
            .any(|(g0, g1)| u >= *g0 - 1e-3 && u <= *g1 + 1e-3);
        let edge_origin = center + ray_dir * half_extent;
        let clamped_gap = gap.max(0.0);
        let hit = WallRayHit {
            face_pt: edge_origin + ray_dir * clamped_gap,
            dist_from_edge: clamped_gap,
            is_opening: in_opening,
        };
        if best.map(|(b_tc, _)| t_center < b_tc).unwrap_or(true) {
            best = Some((t_center, hit));
        }
    }
    best.map(|(_, hit)| hit)
}

fn layout_contains_point(point: Vec2, rooms: &[Room], plan_walls: Option<&[WalkWall]>) -> bool {
    if room_containing_point(point, rooms).is_some() {
        return true;
    }
    if let Some(walls) = plan_walls.filter(|w| !w.is_empty()) {
        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = Vec2::splat(f32::NEG_INFINITY);
        for w in walls {
            min = min.min(w.start).min(w.end);
            max = max.max(w.start).max(w.end);
        }
        let bounds = Aabb2 { min, max };
        if bounds.contains_point(point) {
            return true;
        }
    }
    false
}

/// Find the closest open-plan mathematical boundary in `ray_dir` from `edge_origin`:
/// checks both the containing room's inner edge and any adjacent room's outer edge that enters
/// into the current room (e.g. a carved-out Hallway inside an L-shaped Living Room bounding box).
fn nearest_open_room_boundary(
    center: Vec2,
    edge_origin: Vec2,
    ray_dir: Vec2,
    active_room: Option<&Room>,
    rooms: &[Room],
) -> Option<(Vec2, f32)> {
    let mut best: Option<(f32, Vec2)> = None;
    let mut consider = |b_pt: Vec2| {
        let raw_gap = (b_pt - edge_origin).dot(ray_dir);
        if raw_gap >= -0.02 {
            let clamped = raw_gap.max(0.0);
            let snapped_b = edge_origin + ray_dir * clamped;
            if best.map(|(bg, _)| clamped < bg).unwrap_or(true) {
                best = Some((clamped, snapped_b));
            }
        }
    };

    if let Some(room) = active_room {
        let inner = room_inner_aabb(room);
        if ray_dir.x < -0.5 && center.y >= inner.min.y - 0.1 && center.y <= inner.max.y + 0.1 {
            consider(Vec2::new(inner.min.x, center.y));
        } else if ray_dir.x > 0.5 && center.y >= inner.min.y - 0.1 && center.y <= inner.max.y + 0.1
        {
            consider(Vec2::new(inner.max.x, center.y));
        } else if ray_dir.y < -0.5 && center.x >= inner.min.x - 0.1 && center.x <= inner.max.x + 0.1
        {
            consider(Vec2::new(center.x, inner.min.y));
        } else if ray_dir.y > 0.5 && center.x >= inner.min.x - 0.1 && center.x <= inner.max.x + 0.1
        {
            consider(Vec2::new(center.x, inner.max.y));
        }
    }

    // Also check adjacent rooms whose outer boundary lies in front of `edge_origin` along `ray_dir`.
    for other in rooms {
        if active_room.map(|r| r.id == other.id).unwrap_or(false) {
            continue;
        }
        let outer = room_outer_aabb(other);
        if ray_dir.x < -0.5 && center.y >= outer.min.y && center.y <= outer.max.y {
            if outer.max.x <= center.x + 0.05 {
                consider(Vec2::new(outer.max.x, center.y));
            }
        } else if ray_dir.x > 0.5 && center.y >= outer.min.y && center.y <= outer.max.y {
            if outer.min.x >= center.x - 0.05 {
                consider(Vec2::new(outer.min.x, center.y));
            }
        } else if ray_dir.y < -0.5 && center.x >= outer.min.x && center.x <= outer.max.x {
            if outer.max.y <= center.y + 0.05 {
                consider(Vec2::new(center.x, outer.max.y));
            }
        } else if ray_dir.y > 0.5 && center.x >= outer.min.x && center.x <= outer.max.y {
            if outer.min.y >= center.y - 0.05 {
                consider(Vec2::new(center.x, outer.min.y));
            }
        }
    }

    best.map(|(dist, pt)| (pt, dist))
}

fn room_side_is_open_at(
    room: &Room,
    side: domain::WallSide,
    midpoint: Vec2,
    all_rooms: &[Room],
) -> bool {
    let along = match side {
        domain::WallSide::South | domain::WallSide::North => {
            midpoint.x - (room.origin_x - room.width * 0.5)
        }
        domain::WallSide::West | domain::WallSide::East => {
            midpoint.y - (room.origin_z - room.depth * 0.5)
        }
    };
    if door_gaps_on_wall(room, side)
        .into_iter()
        .any(|(g0, g1)| along >= g0 && along <= g1)
    {
        return true;
    }
    let inner = room_inner_aabb(room);
    let edge_pt = match side {
        domain::WallSide::West => Vec2::new(inner.min.x, midpoint.y),
        domain::WallSide::East => Vec2::new(inner.max.x, midpoint.y),
        domain::WallSide::South => Vec2::new(midpoint.x, inner.min.y),
        domain::WallSide::North => Vec2::new(midpoint.x, inner.max.y),
    };
    in_door_corridor(edge_pt, 0.05, all_rooms)
}

/// Snap a furniture center `point` toward physical walls (`WalkWall` or solid room walls)
/// and/or mathematical room boundaries (`room_inner_aabb`).
#[allow(clippy::too_many_arguments)]
pub fn snap_to_walls_and_boundaries(
    point: Vec2,
    half_size: Vec2,
    rooms: &[Room],
    _fallback_room_id: Option<RoomId>,
    plan_walls: Option<&[WalkWall]>,
    distance: f32,
    snap_physical_walls: bool,
    snap_room_boundaries: bool,
) -> Vec2 {
    if distance <= 1e-6 || (!snap_physical_walls && !snap_room_boundaries) {
        return point;
    }
    if !layout_contains_point(point, rooms, plan_walls) {
        return point;
    }

    let active_room = room_containing_point(point, rooms);

    let mut best_x: Option<(f32, f32)> = None;
    let mut best_z: Option<(f32, f32)> = None;

    let mut consider_x = |target_x: f32| {
        let ad = (point.x - target_x).abs();
        if ad <= distance && best_x.map(|(b, _)| ad < b).unwrap_or(true) {
            best_x = Some((ad, target_x));
        }
    };
    let mut consider_z = |target_z: f32| {
        let ad = (point.y - target_z).abs();
        if ad <= distance && best_z.map(|(b, _)| ad < b).unwrap_or(true) {
            best_z = Some((ad, target_z));
        }
    };

    let use_plan = plan_walls.map(|w| !w.is_empty()).unwrap_or(false);
    if use_plan {
        let walls = plan_walls.unwrap_or(&[]);
        let west_hit = ray_nearest_walk_wall_hit(point, half_size.x, Vec2::new(-1.0, 0.0), walls);
        let east_hit = ray_nearest_walk_wall_hit(point, half_size.x, Vec2::new(1.0, 0.0), walls);
        let south_hit = ray_nearest_walk_wall_hit(point, half_size.y, Vec2::new(0.0, -1.0), walls);
        let north_hit = ray_nearest_walk_wall_hit(point, half_size.y, Vec2::new(0.0, 1.0), walls);

        for (hit, sign) in [(west_hit, 1.0_f32), (east_hit, -1.0_f32)] {
            if let Some(h) = hit {
                if (!h.is_opening && snap_physical_walls) || (h.is_opening && snap_room_boundaries)
                {
                    let face_x = point.x - sign * (half_size.x + h.dist_from_edge);
                    consider_x(face_x + sign * half_size.x);
                }
            }
        }
        for (hit, sign) in [(south_hit, 1.0_f32), (north_hit, -1.0_f32)] {
            if let Some(h) = hit {
                if (!h.is_opening && snap_physical_walls) || (h.is_opening && snap_room_boundaries)
                {
                    let face_z = point.y - sign * (half_size.y + h.dist_from_edge);
                    consider_z(face_z + sign * half_size.y);
                }
            }
        }

        if snap_room_boundaries {
            if let Some((b_pt, _)) = nearest_open_room_boundary(
                point,
                Vec2::new(point.x - half_size.x, point.y),
                Vec2::new(-1.0, 0.0),
                active_room,
                rooms,
            ) {
                consider_x(b_pt.x + half_size.x);
            }
            if let Some((b_pt, _)) = nearest_open_room_boundary(
                point,
                Vec2::new(point.x + half_size.x, point.y),
                Vec2::new(1.0, 0.0),
                active_room,
                rooms,
            ) {
                consider_x(b_pt.x - half_size.x);
            }
            if let Some((b_pt, _)) = nearest_open_room_boundary(
                point,
                Vec2::new(point.x, point.y - half_size.y),
                Vec2::new(0.0, -1.0),
                active_room,
                rooms,
            ) {
                consider_z(b_pt.y + half_size.y);
            }
            if let Some((b_pt, _)) = nearest_open_room_boundary(
                point,
                Vec2::new(point.x, point.y + half_size.y),
                Vec2::new(0.0, 1.0),
                active_room,
                rooms,
            ) {
                consider_z(b_pt.y - half_size.y);
            }
        }
    } else if let Some(room) = active_room {
        let inner = room_inner_aabb(room);
        let check_side = |side: domain::WallSide| -> bool {
            let is_open = room_side_is_open_at(room, side, point, rooms);
            (is_open && snap_room_boundaries) || (!is_open && snap_physical_walls)
        };
        if check_side(domain::WallSide::West) {
            consider_x(inner.min.x + half_size.x);
        }
        if check_side(domain::WallSide::East) {
            consider_x(inner.max.x - half_size.x);
        }
        if check_side(domain::WallSide::South) {
            consider_z(inner.min.y + half_size.y);
        }
        if check_side(domain::WallSide::North) {
            consider_z(inner.max.y - half_size.y);
        }
    }

    Vec2::new(
        best_x.map(|(_, x)| x).unwrap_or(point.x),
        best_z.map(|(_, z)| z).unwrap_or(point.y),
    )
}

/// Kind of clearance measurement drawn while dragging furniture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideKind {
    Wall,
    RoomBoundary,
    Furniture,
    FurnitureAlignment,
}

/// World XZ segment from a furniture edge to a wall or peer edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuideSegment {
    pub a: Vec2,
    pub b: Vec2,
    pub distance_m: f32,
    pub kind: GuideKind,
}

/// Max gap (m) shown for furniture-to-furniture guides.
pub const FURNITURE_GUIDE_MAX_GAP: f32 = 2.0;

/// Build translucent measurement guides from a furniture footprint to room walls
/// and nearby peers. Footprint is yaw-aware via [`furniture_floor_aabb`].
pub fn measurement_guides(
    instance: &FurnitureInstance,
    room: &Room,
    others: &[FurnitureInstance],
) -> Vec<GuideSegment> {
    measurement_guides_with_context(instance, std::slice::from_ref(room), None, others, 0.02)
}

/// Build measurement guides with full multi-room, `WalkWall`, and alignment context.
pub fn measurement_guides_with_context(
    instance: &FurnitureInstance,
    rooms: &[Room],
    plan_walls: Option<&[WalkWall]>,
    others: &[FurnitureInstance],
    align_eps: f32,
) -> Vec<GuideSegment> {
    let mut out = Vec::new();
    let foot = furniture_floor_aabb(instance);
    let mid_x = (foot.min.x + foot.max.x) * 0.5;
    let mid_z = (foot.min.y + foot.max.y) * 0.5;
    let center = Vec2::new(mid_x, mid_z);
    let half_w = (foot.max.x - foot.min.x) * 0.5;
    let half_d = (foot.max.y - foot.min.y) * 0.5;

    if layout_contains_point(center, rooms, plan_walls) {
        let active_room = room_containing_point(center, rooms);
        let use_plan = plan_walls.map(|w| !w.is_empty()).unwrap_or(false);
        let cardinal_rays = [
            (
                domain::WallSide::West,
                Vec2::new(foot.min.x, mid_z),
                half_w,
                Vec2::new(-1.0, 0.0),
            ),
            (
                domain::WallSide::East,
                Vec2::new(foot.max.x, mid_z),
                half_w,
                Vec2::new(1.0, 0.0),
            ),
            (
                domain::WallSide::South,
                Vec2::new(mid_x, foot.min.y),
                half_d,
                Vec2::new(0.0, -1.0),
            ),
            (
                domain::WallSide::North,
                Vec2::new(mid_x, foot.max.y),
                half_d,
                Vec2::new(0.0, 1.0),
            ),
        ];

        if use_plan {
            let walls = plan_walls.unwrap_or(&[]);
            for (_, a, half_ext, ray_dir) in cardinal_rays {
                let wall_hit = ray_nearest_walk_wall_hit(center, half_ext, ray_dir, walls);
                if let Some(hit) = wall_hit {
                    out.push(GuideSegment {
                        a,
                        b: hit.face_pt,
                        distance_m: hit.dist_from_edge,
                        kind: if hit.is_opening {
                            GuideKind::RoomBoundary
                        } else {
                            GuideKind::Wall
                        },
                    });
                }
                // Also show an open-plan mathematical boundary if one lies strictly closer
                // than the physical wall (e.g., entering an open hallway or kitchen zone).
                if let Some((b_pt, b_dist)) =
                    nearest_open_room_boundary(center, a, ray_dir, active_room, rooms)
                {
                    let strictly_before_wall = wall_hit
                        .map(|h| b_dist + 0.25 < h.dist_from_edge)
                        .unwrap_or(true);
                    if strictly_before_wall {
                        out.push(GuideSegment {
                            a,
                            b: b_pt,
                            distance_m: b_dist,
                            kind: GuideKind::RoomBoundary,
                        });
                    }
                }
            }
        } else if let Some(room) = active_room {
            let inner = room_inner_aabb(room);
            for (side, a, _, ray_dir) in cardinal_rays {
                let room_b = match side {
                    domain::WallSide::West => Vec2::new(inner.min.x, mid_z),
                    domain::WallSide::East => Vec2::new(inner.max.x, mid_z),
                    domain::WallSide::South => Vec2::new(mid_x, inner.min.y),
                    domain::WallSide::North => Vec2::new(mid_x, inner.max.y),
                };
                let raw_gap = (room_b - a).dot(ray_dir);
                if raw_gap < -0.02 {
                    continue;
                }
                let distance_m = raw_gap.max(0.0);
                let is_open = room_side_is_open_at(room, side, center, rooms);
                out.push(GuideSegment {
                    a,
                    b: a + ray_dir * distance_m,
                    distance_m,
                    kind: if is_open {
                        GuideKind::RoomBoundary
                    } else {
                        GuideKind::Wall
                    },
                });
            }
        }
    }

    // Best furniture gap on X and on Z among peers that face this piece.
    let mut best_x: Option<(f32, GuideSegment)> = None;
    let mut best_z: Option<(f32, GuideSegment)> = None;

    for other in others {
        if other.id == instance.id {
            continue;
        }
        let o = furniture_floor_aabb(other);
        // X-axis gap: pieces must overlap on Z (facing left/right).
        let z_overlap = foot.min.y < o.max.y && foot.max.y > o.min.y;
        if z_overlap {
            let (gap, a_x, b_x) = if o.max.x <= foot.min.x {
                (foot.min.x - o.max.x, foot.min.x, o.max.x)
            } else if foot.max.x <= o.min.x {
                (o.min.x - foot.max.x, foot.max.x, o.min.x)
            } else {
                (f32::INFINITY, 0.0, 0.0)
            };
            if gap.is_finite() && gap <= FURNITURE_GUIDE_MAX_GAP {
                let z = ((foot.min.y.max(o.min.y)) + (foot.max.y.min(o.max.y))) * 0.5;
                let seg = GuideSegment {
                    a: Vec2::new(a_x, z),
                    b: Vec2::new(b_x, z),
                    distance_m: gap.max(0.0),
                    kind: GuideKind::Furniture,
                };
                if best_x.map(|(g, _)| gap < g).unwrap_or(true) {
                    best_x = Some((gap, seg));
                }
            }
        }
        // Z-axis gap: pieces must overlap on X (facing south/north).
        let x_overlap = foot.min.x < o.max.x && foot.max.x > o.min.x;
        if x_overlap {
            let (gap, a_z, b_z) = if o.max.y <= foot.min.y {
                (foot.min.y - o.max.y, foot.min.y, o.max.y)
            } else if foot.max.y <= o.min.y {
                (o.min.y - foot.max.y, foot.max.y, o.min.y)
            } else {
                (f32::INFINITY, 0.0, 0.0)
            };
            if gap.is_finite() && gap <= FURNITURE_GUIDE_MAX_GAP {
                let x = ((foot.min.x.max(o.min.x)) + (foot.max.x.min(o.max.x))) * 0.5;
                let seg = GuideSegment {
                    a: Vec2::new(x, a_z),
                    b: Vec2::new(x, b_z),
                    distance_m: gap.max(0.0),
                    kind: GuideKind::Furniture,
                };
                if best_z.map(|(g, _)| gap < g).unwrap_or(true) {
                    best_z = Some((gap, seg));
                }
            }
        }

        if align_eps >= 0.0 {
            let o_mid_x = (o.min.x + o.max.x) * 0.5;
            let o_mid_z = (o.min.y + o.max.y) * 0.5;

            let mut best_align_x: Option<(f32, GuideSegment)> = None;
            for fx in [foot.min.x, foot.max.x, mid_x] {
                for ox in [o.min.x, o.max.x, o_mid_x] {
                    let ad = (fx - ox).abs();
                    if ad <= align_eps && best_align_x.map(|(b, _)| ad < b).unwrap_or(true) {
                        let z0 = foot.min.y.min(o.min.y);
                        let z1 = foot.max.y.max(o.max.y);
                        best_align_x = Some((
                            ad,
                            GuideSegment {
                                a: Vec2::new(ox, z0),
                                b: Vec2::new(ox, z1),
                                distance_m: ad,
                                kind: GuideKind::FurnitureAlignment,
                            },
                        ));
                    }
                }
            }
            if let Some((_, seg)) = best_align_x {
                out.push(seg);
            }

            let mut best_align_z: Option<(f32, GuideSegment)> = None;
            for fz in [foot.min.y, foot.max.y, mid_z] {
                for oz in [o.min.y, o.max.y, o_mid_z] {
                    let ad = (fz - oz).abs();
                    if ad <= align_eps && best_align_z.map(|(b, _)| ad < b).unwrap_or(true) {
                        let x0 = foot.min.x.min(o.min.x);
                        let x1 = foot.max.x.max(o.max.x);
                        best_align_z = Some((
                            ad,
                            GuideSegment {
                                a: Vec2::new(x0, oz),
                                b: Vec2::new(x1, oz),
                                distance_m: ad,
                                kind: GuideKind::FurnitureAlignment,
                            },
                        ));
                    }
                }
            }
            if let Some((_, seg)) = best_align_z {
                out.push(seg);
            }
        }
    }

    if let Some((_, seg)) = best_x {
        out.push(seg);
    }
    if let Some((_, seg)) = best_z {
        out.push(seg);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::{Opening, ProjectId, WallSide};
    use furniture::FurnitureInstance;

    fn room() -> Room {
        Room::new(ProjectId::new(), "Test").with_dimensions(5.0, 4.0, 2.7)
    }

    #[test]
    fn outside_room_detected() {
        let room = room();
        let f = FurnitureInstance::new(
            "sofa".into(),
            room.id,
            Vec3::new(1.0, 0.8, 1.0),
            Vec3::new(10.0, 0.0, 0.0),
        );
        let w = evaluate_instance(&room, &[f.clone()], &f);
        assert!(
            w.iter()
                .any(|x| matches!(x, CollisionWarning::OutsideRoom { .. }))
        );
    }

    #[test]
    fn overlap_detected() {
        let room = room();
        let a = FurnitureInstance::new(
            "sofa".into(),
            room.id,
            Vec3::new(1.0, 0.8, 1.0),
            Vec3::new(room.origin_x, 0.0, room.origin_z),
        );
        let mut b = a.duplicate();
        b.position = a.position;
        let w = evaluate_instance(&room, &[a.clone(), b.clone()], &a);
        assert!(
            w.iter()
                .any(|x| matches!(x, CollisionWarning::OverlapsFurniture { .. }))
        );
    }

    #[test]
    fn door_block_detected() {
        let mut room = room();
        room.openings
            .push(Opening::door(WallSide::South, 2.0, 0.9, 2.1));
        let f = FurnitureInstance::new(
            "cabinet".into(),
            room.id,
            Vec3::new(0.8, 0.9, 0.4),
            Vec3::new(room.origin_x, 0.0, room.origin_z - room.depth * 0.5 + 0.4),
        );
        let w = evaluate_instance(&room, &[f.clone()], &f);
        assert!(
            w.iter()
                .any(|x| matches!(x, CollisionWarning::BlocksDoor { .. }))
        );
    }

    #[test]
    fn grid_snap() {
        let p = snap_to_grid(Vec2::new(1.24, -0.76), 0.25);
        assert!((p.x - 1.25).abs() < 1e-4);
        assert!((p.y - -0.75).abs() < 1e-4);
    }

    #[test]
    fn furniture_edge_align() {
        let room = room();
        let a = FurnitureInstance::new(
            "sofa".into(),
            room.id,
            Vec3::new(1.0, 0.8, 1.0),
            Vec3::new(0.0, 0.0, 0.0),
        );
        // A spans x∈[-0.5,0.5]. Subject half-extent 0.5 → flush right center = 1.0.
        let half = Vec2::new(0.5, 0.5);
        let nearly = Vec2::new(1.08, 0.0);
        let snapped = snap_to_furniture_align(nearly, half, None, std::slice::from_ref(&a), 0.15);
        assert!(
            (snapped.x - 1.0).abs() < 1e-3,
            "expected x≈1.0, got {} (A aabb={:?})",
            snapped.x,
            furniture_floor_aabb(&a)
        );
    }

    #[test]
    fn wall_guides_near_south_wall() {
        // Room 4×4 at origin, wall_thickness 0.15 → inner half = 1.85.
        let room = Room::new(ProjectId::new(), "Guide").with_dimensions(4.0, 4.0, 2.7);
        let sofa = FurnitureInstance::new(
            "sofa".into(),
            room.id,
            Vec3::new(2.0, 0.8, 0.8),
            Vec3::new(0.0, 0.0, -1.0),
        );
        let guides = measurement_guides(&sofa, &room, &[]);
        let walls: Vec<_> = guides
            .iter()
            .filter(|g| g.kind == GuideKind::Wall)
            .collect();
        assert_eq!(walls.len(), 4);
        let south = walls
            .iter()
            .find(|g| (g.a.y - g.b.y).abs() > 1e-4 && g.b.y < g.a.y)
            .expect("south wall guide");
        // Footprint z: center -0.4 half → [-1.4, -0.6]; inner min z = -1.85 → gap 0.45
        assert!(
            (south.distance_m - 0.45).abs() < 0.02,
            "south gap expected ~0.45, got {}",
            south.distance_m
        );
    }

    #[test]
    fn furniture_guide_between_peers() {
        let room = Room::new(ProjectId::new(), "Guide").with_dimensions(6.0, 6.0, 2.7);
        let a = FurnitureInstance::new(
            "sofa".into(),
            room.id,
            Vec3::new(1.0, 0.8, 1.0),
            Vec3::new(-1.0, 0.0, 0.0),
        );
        let b = FurnitureInstance::new(
            "table".into(),
            room.id,
            Vec3::new(1.0, 0.8, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
        );
        // A x∈[-1.5,-0.5], B x∈[0.5,1.5] → gap 1.0 on X with Z overlap.
        let guides = measurement_guides(&a, &room, std::slice::from_ref(&b));
        let furniture: Vec<_> = guides
            .iter()
            .filter(|g| g.kind == GuideKind::Furniture)
            .collect();
        assert!(
            furniture.iter().any(|g| (g.distance_m - 1.0).abs() < 1e-3),
            "expected 1.0 m furniture gap, got {:?}",
            furniture
        );
    }

    #[test]
    fn walk_center_allowed_furniture_blocks() {
        let room = room();
        let center = Vec2::new(room.origin_x, room.origin_z);
        let r = WALK_RADIUS_DEFAULT;
        assert!(walkable_contains(
            center,
            r,
            std::slice::from_ref(&room),
            None
        ));
        assert!(is_walk_position_allowed(
            center,
            r,
            std::slice::from_ref(&room),
            &[],
            None
        ));

        let sofa = FurnitureInstance::new(
            "sofa".into(),
            room.id,
            Vec3::new(1.5, 0.8, 1.0),
            Vec3::new(room.origin_x, 0.0, room.origin_z),
        );
        assert!(furniture_blocks(center, r, std::slice::from_ref(&sofa)));
        assert!(!is_walk_position_allowed(
            center,
            r,
            std::slice::from_ref(&room),
            std::slice::from_ref(&sofa),
            None
        ));
    }

    #[test]
    fn walk_door_portal_allows_wall_crossing() {
        let mut room = room();
        room.openings
            .push(Opening::door(WallSide::South, 2.05, 0.9, 2.1));
        let portals = door_portal_aabb(&room);
        assert_eq!(portals.len(), 1);

        let door_mid_x = room.origin_x - room.width * 0.5 + 2.05 + 0.45;
        let wall_mid_z = room.origin_z - room.depth * 0.5 + room.wall_thickness * 0.5;
        let p = Vec2::new(door_mid_x, wall_mid_z);
        assert!(
            walkable_contains(p, WALK_RADIUS_DEFAULT, std::slice::from_ref(&room), None),
            "door corridor should be walkable"
        );

        // Just inside, near the door opening — must not be blocked by the wall slab.
        let near_door_inside = Vec2::new(
            door_mid_x,
            room.origin_z - room.depth * 0.5 + room.wall_thickness + 0.05,
        );
        assert!(
            walkable_contains(
                near_door_inside,
                WALK_RADIUS_DEFAULT,
                std::slice::from_ref(&room),
                None
            ),
            "approach to door from inside should be walkable"
        );

        // Outside south wall beyond the corridor apron — blocked.
        let outside = Vec2::new(door_mid_x, room.origin_z - room.depth * 0.5 - 1.5);
        assert!(!walkable_contains(
            outside,
            WALK_RADIUS_DEFAULT,
            std::slice::from_ref(&room),
            None
        ));

        // Solid wall beside the door still blocks.
        let beside_door = Vec2::new(
            room.origin_x - room.width * 0.5 + 0.2,
            room.origin_z - room.depth * 0.5 + room.wall_thickness * 0.5,
        );
        assert!(!walkable_contains(
            beside_door,
            WALK_RADIUS_DEFAULT,
            std::slice::from_ref(&room),
            None
        ));
    }

    #[test]
    fn walk_resolve_slides_on_furniture() {
        let room = room();
        let sofa = FurnitureInstance::new(
            "sofa".into(),
            room.id,
            Vec3::new(1.5, 0.8, 1.0),
            Vec3::new(room.origin_x, 0.0, room.origin_z),
        );
        let from = Vec2::new(room.origin_x - 1.2, room.origin_z);
        let delta = Vec2::new(1.5, 0.0); // toward sofa center
        let r = WALK_RADIUS_DEFAULT;
        let next = resolve_walk_move(
            from,
            delta,
            r,
            std::slice::from_ref(&room),
            std::slice::from_ref(&sofa),
            None,
        );
        assert!(
            next.x < from.x + delta.x - 0.05,
            "X move should be blocked by sofa, got {next:?}"
        );
        assert!(is_walk_position_allowed(
            next,
            r,
            std::slice::from_ref(&room),
            std::slice::from_ref(&sofa),
            None
        ));
    }

    #[test]
    fn walk_plan_walls_skip_open_plan_shared_edge() {
        // Living (left) + Hallway (right) share x=2 with no solid — matches AI open zones.
        let living = Room::new(ProjectId::new(), "Living")
            .with_dimensions(4.0, 4.0, 2.7)
            .with_origin(0.0, 0.0);
        let hallway = Room::new(ProjectId::new(), "Hallway")
            .with_dimensions(2.0, 4.0, 2.7)
            .with_origin(3.0, 0.0);
        let rooms = [living, hallway];

        // Without plan walls, the shared rectangular sides block (invisible when
        // plan_solids hide those sides).
        let on_shared = Vec2::new(2.0, 0.0);
        assert!(
            !walkable_contains(on_shared, WALK_RADIUS_DEFAULT, &rooms, None),
            "room boxes alone still block the shared edge"
        );

        // Exterior shell only (no interior partition at x=2).
        let plan = vec![
            WalkWall {
                start: Vec2::new(-2.0, -2.0),
                end: Vec2::new(4.0, -2.0),
                thickness: 0.2,
                openings: Vec::new(),
            },
            WalkWall {
                start: Vec2::new(-2.0, 2.0),
                end: Vec2::new(4.0, 2.0),
                thickness: 0.2,
                openings: Vec::new(),
            },
            WalkWall {
                start: Vec2::new(-2.0, -2.0),
                end: Vec2::new(-2.0, 2.0),
                thickness: 0.2,
                openings: Vec::new(),
            },
            WalkWall {
                start: Vec2::new(4.0, -2.0),
                end: Vec2::new(4.0, 2.0),
                thickness: 0.2,
                openings: Vec::new(),
            },
        ];
        assert!(
            walkable_contains(on_shared, WALK_RADIUS_DEFAULT, &rooms, Some(&plan)),
            "open-plan shared edge must be walkable with plan solids"
        );
        assert!(walkable_contains(
            Vec2::new(0.0, 0.0),
            WALK_RADIUS_DEFAULT,
            &rooms,
            Some(&plan)
        ));
        // Exterior south wall still blocks.
        assert!(!walkable_contains(
            Vec2::new(0.0, -2.0),
            WALK_RADIUS_DEFAULT,
            &rooms,
            Some(&plan)
        ));
    }

    #[test]
    fn walk_plan_wall_door_gap_passable() {
        let room = Room::new(ProjectId::new(), "Living")
            .with_dimensions(4.0, 4.0, 2.7)
            .with_origin(0.0, 0.0);
        let plan = vec![WalkWall {
            start: Vec2::new(-2.0, -2.0),
            end: Vec2::new(2.0, -2.0),
            thickness: 0.2,
            openings: vec![OpeningSpan {
                along: 1.55,
                width: 0.9,
                sill: 0.0,
                height: 2.1,
            }],
        }];
        let door_mid = Vec2::new(0.0, -2.0);
        assert!(walkable_contains(
            door_mid,
            WALK_RADIUS_DEFAULT,
            std::slice::from_ref(&room),
            Some(&plan)
        ));
        let beside = Vec2::new(-1.7, -2.0);
        assert!(!walkable_contains(
            beside,
            WALK_RADIUS_DEFAULT,
            std::slice::from_ref(&room),
            Some(&plan)
        ));
    }

    #[test]
    fn guides_distinguish_wall_and_room_boundary_with_walk_walls() {
        let living = Room::new(ProjectId::new(), "Living")
            .with_dimensions(4.0, 4.0, 2.7)
            .with_origin(0.0, 0.0);
        let hallway = Room::new(ProjectId::new(), "Hallway")
            .with_dimensions(2.0, 4.0, 2.7)
            .with_origin(3.0, 0.0);
        let rooms = [living.clone(), hallway];

        // Exterior shell only; no physical wall on the shared East boundary of Living (x=2.0).
        let plan = vec![
            WalkWall {
                start: Vec2::new(-2.0, -2.0),
                end: Vec2::new(4.0, -2.0),
                thickness: 0.2,
                openings: Vec::new(),
            },
            WalkWall {
                start: Vec2::new(-2.0, 2.0),
                end: Vec2::new(4.0, 2.0),
                thickness: 0.2,
                openings: Vec::new(),
            },
            WalkWall {
                start: Vec2::new(-2.0, -2.0),
                end: Vec2::new(-2.0, 2.0),
                thickness: 0.2,
                openings: Vec::new(),
            },
            WalkWall {
                start: Vec2::new(4.0, -2.0),
                end: Vec2::new(4.0, 2.0),
                thickness: 0.2,
                openings: Vec::new(),
            },
        ];

        let sofa = FurnitureInstance::new(
            "sofa".into(),
            living.id,
            Vec3::new(1.0, 0.8, 1.0),
            Vec3::new(0.0, 0.0, 0.0),
        );
        let guides = measurement_guides_with_context(&sofa, &rooms, Some(&plan), &[], 0.02);

        // East direction (+X): should emit RoomBoundary to living inner max.x (1.85)
        // AND Wall to the distant hallway exterior wall face (3.9).
        let east_boundary = guides.iter().find(|g| {
            g.kind == GuideKind::RoomBoundary && g.b.x > g.a.x && (g.a.y - g.b.y).abs() < 1e-4
        });
        assert!(
            east_boundary.is_some(),
            "expected RoomBoundary guide on open East side, got {guides:?}"
        );
        let east_wall = guides
            .iter()
            .find(|g| g.kind == GuideKind::Wall && g.b.x > g.a.x && (g.a.y - g.b.y).abs() < 1e-4)
            .expect("expected distant East Wall guide");
        assert!(
            (east_wall.b.x - 3.9).abs() < 1e-3,
            "expected East Wall hit at 3.9, got {}",
            east_wall.b.x
        );

        // West direction (-X): physical wall is right at the room boundary, so only Wall, no RoomBoundary.
        let west_boundary = guides.iter().find(|g| {
            g.kind == GuideKind::RoomBoundary && g.b.x < g.a.x && (g.a.y - g.b.y).abs() < 1e-4
        });
        assert!(
            west_boundary.is_none(),
            "West side has physical wall, should not emit RoomBoundary"
        );
    }

    #[test]
    fn furniture_alignment_guides_emitted_when_edges_align() {
        let room = Room::new(ProjectId::new(), "Align").with_dimensions(6.0, 6.0, 2.7);
        let a = FurnitureInstance::new(
            "sofa".into(),
            room.id,
            Vec3::new(1.0, 0.8, 1.0),
            Vec3::new(-1.0, 0.0, 0.0),
        );
        // B has identical Z bounds [-0.5, 0.5] and its min.x (-0.51) is within 0.02 of A's max.x (-0.5).
        let b = FurnitureInstance::new(
            "table".into(),
            room.id,
            Vec3::new(1.0, 0.8, 1.0),
            Vec3::new(1.0, 0.0, 0.01),
        );
        let guides = measurement_guides_with_context(
            &a,
            std::slice::from_ref(&room),
            None,
            std::slice::from_ref(&b),
            0.05,
        );
        let align_guides: Vec<_> = guides
            .iter()
            .filter(|g| g.kind == GuideKind::FurnitureAlignment)
            .collect();
        assert!(
            !align_guides.is_empty(),
            "expected FurnitureAlignment guide when Z edges nearly align, got {guides:?}"
        );
        assert!(align_guides.iter().any(|g| g.distance_m <= 0.05));
    }

    #[test]
    fn snap_to_walls_and_boundaries_respects_flags_and_plan_walls() {
        let living = Room::new(ProjectId::new(), "Living")
            .with_dimensions(4.0, 4.0, 2.7)
            .with_origin(0.0, 0.0);
        let hallway = Room::new(ProjectId::new(), "Hallway")
            .with_dimensions(2.0, 4.0, 2.7)
            .with_origin(3.0, 0.0);
        let rooms = [living.clone(), hallway];

        let plan = vec![WalkWall {
            start: Vec2::new(-2.0, -2.0),
            end: Vec2::new(-2.0, 2.0),
            thickness: 0.2,
            openings: Vec::new(),
        }];

        let half = Vec2::new(0.5, 0.5);
        // Near West physical wall (face at -1.9 -> flush center at -1.4).
        let near_west = Vec2::new(-1.35, 0.0);
        let snapped_west = snap_to_walls_and_boundaries(
            near_west,
            half,
            &rooms,
            Some(living.id),
            Some(&plan),
            0.1,
            true,
            false,
        );
        assert!(
            (snapped_west.x - (-1.4)).abs() < 1e-3,
            "expected snap to physical wall at -1.4, got {}",
            snapped_west.x
        );

        // Near open East room boundary (inner.max.x = 1.85 -> flush center at 1.35).
        let near_east_boundary = Vec2::new(1.30, 0.0);
        let not_snapped = snap_to_walls_and_boundaries(
            near_east_boundary,
            half,
            &rooms,
            Some(living.id),
            Some(&plan),
            0.1,
            true,
            false,
        );
        assert!(
            (not_snapped.x - near_east_boundary.x).abs() < 1e-4,
            "should not snap to open boundary when snap_room_boundaries is false"
        );

        let snapped_boundary = snap_to_walls_and_boundaries(
            near_east_boundary,
            half,
            &rooms,
            Some(living.id),
            Some(&plan),
            0.1,
            true,
            true,
        );
        assert!(
            (snapped_boundary.x - 1.35).abs() < 1e-3,
            "expected snap to open room boundary at 1.35, got {}",
            snapped_boundary.x
        );
    }

    #[test]
    fn evaluate_room_with_plan_allows_open_shared_boundary() {
        let living = Room::new(ProjectId::new(), "Living")
            .with_dimensions(4.0, 4.0, 2.7)
            .with_origin(0.0, 0.0);
        let hallway = Room::new(ProjectId::new(), "Hallway")
            .with_dimensions(2.0, 4.0, 2.7)
            .with_origin(3.0, 0.0);
        let rooms = [living.clone(), hallway];

        let plan = vec![WalkWall {
            start: Vec2::new(-2.0, -2.0),
            end: Vec2::new(-2.0, 2.0),
            thickness: 0.2,
            openings: Vec::new(),
        }];

        // Placed across the open x=2.0 boundary between living and hallway.
        let table = FurnitureInstance::new(
            "table".into(),
            living.id,
            Vec3::new(1.0, 0.75, 1.0),
            Vec3::new(2.0, 0.0, 0.0),
        );
        let warnings = evaluate_room_with_plan(
            &living,
            &rooms,
            std::slice::from_ref(&table),
            Some(&plan),
        );
        assert!(
            warnings.is_empty(),
            "open boundary should not trigger OutsideRoom or IntersectsWall, got {warnings:?}"
        );
    }

    #[test]
    fn guides_switch_rooms_stop_at_doorway_and_clear_outside_project() {
        // Big Living room [0..7.45, 0..3.67] overlapping smaller Hallway [0..1.35, 2.29..6.27]
        // plus Bedroom [3.51..7.45, 3.67..6.27] with a doorway on z=3.67.
        let living = Room::new(ProjectId::new(), "Living")
            .with_dimensions(7.45, 3.67, 2.5)
            .with_origin(3.725, 1.835);
        let hallway = Room::new(ProjectId::new(), "Hallway")
            .with_dimensions(1.35, 3.98, 2.5)
            .with_origin(0.675, 4.28);
        let bedroom = Room::new(ProjectId::new(), "Bedroom")
            .with_dimensions(3.94, 2.6, 2.5)
            .with_origin(5.48, 4.97);
        let rooms = [living.clone(), hallway.clone(), bedroom.clone()];

        let plan = vec![
            WalkWall {
                start: Vec2::new(0.0, 0.0),
                end: Vec2::new(7.45, 0.0),
                thickness: 0.24,
                openings: Vec::new(),
            },
            WalkWall {
                start: Vec2::new(0.0, 6.27),
                end: Vec2::new(7.45, 6.27),
                thickness: 0.24,
                openings: Vec::new(),
            },
            WalkWall {
                start: Vec2::new(3.51, 3.67),
                end: Vec2::new(7.45, 3.67),
                thickness: 0.12,
                openings: vec![OpeningSpan {
                    along: 0.25,
                    width: 0.8,
                    sill: 0.0,
                    height: 2.0,
                }],
            },
        ];

        // 1. In overlap zone (0.7, 3.0), room_containing_point picks the smaller Hallway, not Living.
        let picked = room_containing_point(Vec2::new(0.7, 3.0), &rooms).expect("room at 0.7, 3.0");
        assert_eq!(picked.id, hallway.id);

        // 2. In Bedroom aligned with the doorway (x = 4.1, z = 4.8), South guide stops at z~3.67 doorway
        // as RoomBoundary instead of shooting to Living South wall at z=0.0.
        let chair_in_bedroom = FurnitureInstance::new(
            "chair".into(),
            living.id,
            Vec3::new(0.8, 0.8, 0.8),
            Vec3::new(4.1, 0.0, 4.8),
        );
        let bedroom_guides =
            measurement_guides_with_context(&chair_in_bedroom, &rooms, Some(&plan), &[], 0.02);
        let south_guides: Vec<_> = bedroom_guides
            .iter()
            .filter(|g| g.b.y < g.a.y && (g.a.x - g.b.x).abs() < 1e-4)
            .collect();
        assert!(!south_guides.is_empty());
        for sg in south_guides {
            assert!(
                sg.b.y > 3.5,
                "South guide in Bedroom must not shoot to Living South wall (z=0), got {sg:?}"
            );
        }

        // 3. Outside the project footprint (e.g. x = 10.0, z = 2.0 or x = 0.6, z = -2.0):
        // no Wall or RoomBoundary guides are emitted (never stuck at 0 cm).
        let chair_outside = FurnitureInstance::new(
            "chair".into(),
            living.id,
            Vec3::new(0.9, 0.9, 0.9),
            Vec3::new(0.6, 0.0, -2.0),
        );
        let outside_guides =
            measurement_guides_with_context(&chair_outside, &rooms, Some(&plan), &[], 0.02);
        assert!(
            outside_guides.is_empty(),
            "expected no room/wall guides when furniture is outside the project, got {outside_guides:?}"
        );
    }
}
