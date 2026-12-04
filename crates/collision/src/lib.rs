//! Furniture / room collision checks (warnings only — no hard blocks).

use domain::{EntityId, OpeningKind, Room, RoomId};
use furniture::FurnitureInstance;
use geometry::Aabb2;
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
    let mut all = Vec::new();
    for item in furniture.iter().filter(|f| f.room_id == room.id) {
        for w in evaluate_instance(room, furniture, item) {
            if !all.contains(&w) {
                all.push(w);
            }
        }
    }
    all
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

/// Kind of clearance measurement drawn while dragging furniture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideKind {
    Wall,
    Furniture,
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
    let mut out = Vec::new();
    let foot = furniture_floor_aabb(instance);
    let inner = room_inner_aabb(room);
    let mid_x = (foot.min.x + foot.max.x) * 0.5;
    let mid_z = (foot.min.y + foot.max.y) * 0.5;

    // West wall (inner min.x)
    let gap_w = (foot.min.x - inner.min.x).max(0.0);
    out.push(GuideSegment {
        a: Vec2::new(foot.min.x, mid_z),
        b: Vec2::new(inner.min.x, mid_z),
        distance_m: gap_w,
        kind: GuideKind::Wall,
    });
    // East wall
    let gap_e = (inner.max.x - foot.max.x).max(0.0);
    out.push(GuideSegment {
        a: Vec2::new(foot.max.x, mid_z),
        b: Vec2::new(inner.max.x, mid_z),
        distance_m: gap_e,
        kind: GuideKind::Wall,
    });
    // South wall (inner min.y = z)
    let gap_s = (foot.min.y - inner.min.y).max(0.0);
    out.push(GuideSegment {
        a: Vec2::new(mid_x, foot.min.y),
        b: Vec2::new(mid_x, inner.min.y),
        distance_m: gap_s,
        kind: GuideKind::Wall,
    });
    // North wall
    let gap_n = (inner.max.y - foot.max.y).max(0.0);
    out.push(GuideSegment {
        a: Vec2::new(mid_x, foot.max.y),
        b: Vec2::new(mid_x, inner.max.y),
        distance_m: gap_n,
        kind: GuideKind::Wall,
    });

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
}
