//! Floor-plan model and builders from domain rooms.

use domain::{Opening, Room, RoomId, WallSide};
pub use geometry::OpeningSpan;
use geometry::{
    Aabb2, MeshData, RectangularRoomSpec, WallFace, WallSolidSpec, build_all_wall_meshes,
    build_ceiling_mesh, build_floor_mesh, build_polygon_slab_mesh, build_wall_solid_mesh,
};
use glam::Vec2;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Simple rectangular floor plan derived from a room.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FloorPlan {
    pub room_id: RoomId,
    pub footprint: Aabb2,
    pub wall_thickness: f32,
    pub wall_height: f32,
    pub openings: Vec<Opening>,
}

impl FloorPlan {
    pub fn from_room(room: &Room) -> Self {
        Self {
            room_id: room.id,
            footprint: Aabb2::from_center_size(Vec2::ZERO, Vec2::new(room.width, room.depth)),
            wall_thickness: room.wall_thickness,
            wall_height: room.height,
            openings: room.openings.clone(),
        }
    }

    pub fn from_room_dims(room_id: RoomId, width: f32, depth: f32) -> Self {
        Self {
            room_id,
            footprint: Aabb2::from_center_size(Vec2::ZERO, Vec2::new(width, depth)),
            wall_thickness: Room::DEFAULT_WALL_THICKNESS,
            wall_height: Room::DEFAULT_HEIGHT,
            openings: Vec::new(),
        }
    }

    pub fn to_mesh_spec(&self) -> RectangularRoomSpec {
        RectangularRoomSpec {
            width: self.footprint.width(),
            depth: self.footprint.depth(),
            height: self.wall_height,
            wall_thickness: self.wall_thickness,
            openings: self
                .openings
                .iter()
                .map(|o| {
                    (
                        wall_side_to_face(o.wall),
                        OpeningSpan {
                            along: o.offset,
                            width: o.width,
                            sill: o.sill_height,
                            height: o.height,
                        },
                    )
                })
                .collect(),
        }
    }
}

/// Generated meshes for one room (separate floor + ceiling + walls).
#[derive(Debug, Clone, PartialEq)]
pub struct RoomMeshes {
    pub floor: MeshData,
    pub ceiling: MeshData,
    pub walls: Vec<(WallFace, MeshData)>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FloorplanError {
    #[error(transparent)]
    Geometry(#[from] geometry::GeometryError),
}

/// Build procedural meshes for a domain room.
pub fn build_room_meshes(room: &Room) -> Result<RoomMeshes, FloorplanError> {
    let plan = FloorPlan::from_room(room);
    let spec = plan.to_mesh_spec();
    let floor = build_floor_mesh(&spec)?;
    let ceiling = build_ceiling_mesh(&spec)?;
    let walls = build_all_wall_meshes(&spec)?;
    Ok(RoomMeshes {
        floor,
        ceiling,
        walls,
    })
}

/// Build procedural meshes for `room`, automatically mirroring openings across shared walls
/// with any touching neighbor in `all_rooms` so interior doorways are never blocked by the
/// neighbor's abutting wall.
pub fn build_room_meshes_with_neighbors(
    room: &Room,
    all_rooms: &[Room],
) -> Result<RoomMeshes, FloorplanError> {
    let plan = FloorPlan::from_room(room);
    let mut spec = plan.to_mesh_spec();

    let rx0 = room.origin_x - room.width * 0.5;
    let rx1 = room.origin_x + room.width * 0.5;
    let rz0 = room.origin_z - room.depth * 0.5;
    let rz1 = room.origin_z + room.depth * 0.5;
    let eps = 0.25_f32;

    for other in all_rooms {
        if other.id == room.id {
            continue;
        }
        let ox0 = other.origin_x - other.width * 0.5;
        let ox1 = other.origin_x + other.width * 0.5;
        let oz0 = other.origin_z - other.depth * 0.5;
        let oz1 = other.origin_z + other.depth * 0.5;

        for o in &other.openings {
            match o.wall {
                WallSide::North if (oz1 - rz0).abs() <= eps => {
                    // Neighbor's north wall touches our south wall; opening X span in world:
                    let wx0 = ox0 + o.offset;
                    let along = wx0 - rx0;
                    if along + o.width > 0.05 && along < room.width - 0.05 {
                        spec.openings.push((
                            WallFace::South,
                            OpeningSpan {
                                along: along.max(0.02),
                                width: o.width.min(room.width - 0.04),
                                sill: o.sill_height,
                                height: o.height,
                            },
                        ));
                    }
                }
                WallSide::South if (oz0 - rz1).abs() <= eps => {
                    // Neighbor's south wall touches our north wall:
                    let wx0 = ox0 + o.offset;
                    let along = wx0 - rx0;
                    if along + o.width > 0.05 && along < room.width - 0.05 {
                        spec.openings.push((
                            WallFace::North,
                            OpeningSpan {
                                along: along.max(0.02),
                                width: o.width.min(room.width - 0.04),
                                sill: o.sill_height,
                                height: o.height,
                            },
                        ));
                    }
                }
                WallSide::East if (ox1 - rx0).abs() <= eps => {
                    // Neighbor's east wall touches our west wall:
                    let wz0 = oz0 + o.offset;
                    let along = wz0 - rz0;
                    if along + o.width > 0.05 && along < room.depth - 0.05 {
                        spec.openings.push((
                            WallFace::West,
                            OpeningSpan {
                                along: along.max(0.02),
                                width: o.width.min(room.depth - 0.04),
                                sill: o.sill_height,
                                height: o.height,
                            },
                        ));
                    }
                }
                WallSide::West if (ox0 - rx1).abs() <= eps => {
                    // Neighbor's west wall touches our east wall:
                    let wz0 = oz0 + o.offset;
                    let along = wz0 - rz0;
                    if along + o.width > 0.05 && along < room.depth - 0.05 {
                        spec.openings.push((
                            WallFace::East,
                            OpeningSpan {
                                along: along.max(0.02),
                                width: o.width.min(room.depth - 0.04),
                                sill: o.sill_height,
                                height: o.height,
                            },
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    let floor = build_floor_mesh(&spec)?;
    let ceiling = build_ceiling_mesh(&spec)?;
    let walls = build_all_wall_meshes(&spec)?;
    Ok(RoomMeshes {
        floor,
        ceiling,
        walls,
    })
}

pub fn wall_side_to_face(side: WallSide) -> WallFace {
    match side {
        WallSide::South => WallFace::South,
        WallSide::North => WallFace::North,
        WallSide::West => WallFace::West,
        WallSide::East => WallFace::East,
    }
}

/// Wall segment stub on the floor plane (from → to in XZ as Vec2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallSegment {
    pub start: Vec2,
    pub end: Vec2,
    pub thickness: f32,
    pub height: f32,
}

impl WallSegment {
    pub fn new(start: Vec2, end: Vec2) -> Self {
        Self {
            start,
            end,
            thickness: 0.1,
            height: 2.7,
        }
    }
}

/// Wall solid + openings for AI / CAD-style reconstruction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanSolidWall {
    pub start: Vec2,
    pub end: Vec2,
    pub thickness: f32,
    pub height: f32,
    #[serde(default)]
    pub openings: Vec<OpeningSpan>,
}

/// Meshes produced from mathematical plan solids (walls + floor slabs).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlanSolidMeshes {
    pub walls: Vec<MeshData>,
    pub slabs: Vec<MeshData>,
}

/// Extrude wall centerlines and polygon slabs into renderable meshes.
pub fn build_plan_solid_meshes(
    walls: &[PlanSolidWall],
    slabs: &[Vec<Vec2>],
) -> Result<PlanSolidMeshes, FloorplanError> {
    let mut out = PlanSolidMeshes::default();
    for wall in walls {
        let mesh = build_wall_solid_mesh(
            WallSolidSpec {
                start: wall.start,
                end: wall.end,
                thickness: wall.thickness,
                height: wall.height,
            },
            &wall.openings,
        )?;
        if !mesh.is_empty() {
            out.walls.push(mesh);
        }
    }
    for poly in slabs {
        if poly.len() < 3 {
            continue;
        }
        let mesh = build_polygon_slab_mesh(poly)?;
        if !mesh.is_empty() {
            out.slabs.push(mesh);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::ProjectId;

    #[test]
    fn builds_meshes_for_default_room() {
        let room = Room::new(ProjectId::new(), "Living").with_default_openings();
        let meshes = build_room_meshes(&room).unwrap();
        assert!(!meshes.floor.is_empty());
        assert_eq!(meshes.walls.len(), 4);
    }
}
