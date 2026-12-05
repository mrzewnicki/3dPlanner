//! Convert AI JSON drafts into validated domain / furniture models.

use crate::error::AiError;
use crate::types::{
    FloorPlanProposal, FurnitureAnalysisDraft, FurnitureAnalysisResult, PlanGeometry,
    ProposedAabb3, ProposedGeomOpening, ProposedOpening, ProposedRoom, ProposedSlab,
    ProposedVolume, ProposedVolumeKind, ProposedWallKind, ProposedWallSolid,
};
use domain::{Opening, OpeningKind, ProjectId, Room, WallSide};
use furniture::{
    ComplexityLevel, CompositeRecipe, FurnitureCategory, FurnitureDefinition, GeometrySpec,
    MaterialSpec,
};
use glam::Vec3;

pub const MAX_UPLOAD_BYTES: u64 = 8 * 1024 * 1024; // 8 MiB
pub const ALLOWED_IMAGE_MIME: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/jpg",
    "image/webp",
    "image/gif",
    "image/bmp",
    "image/x-ms-bmp",
    "image/tiff",
    "image/tif",
];
pub const ALLOWED_IMAGE_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".tif", ".tiff",
];

pub fn validate_image_meta(mime: &str, size: u64, filename: &str) -> Result<(), AiError> {
    let mime = mime.to_ascii_lowercase();
    let lower_name = filename.to_ascii_lowercase();
    let ok_mime = ALLOWED_IMAGE_MIME.contains(&mime.as_str())
        || ALLOWED_IMAGE_EXTENSIONS
            .iter()
            .any(|ext| lower_name.ends_with(ext));
    if !ok_mime {
        return Err(AiError::UnsupportedMedia(format!(
            "only common image formats are supported (PNG/JPEG/WebP/GIF/BMP/TIFF); got mime={mime}, file={filename}"
        )));
    }
    if size == 0 {
        return Err(AiError::InvalidRequest("empty upload".into()));
    }
    if size > MAX_UPLOAD_BYTES {
        return Err(AiError::InvalidRequest(format!(
            "file too large ({size} bytes; max {MAX_UPLOAD_BYTES})"
        )));
    }
    Ok(())
}

fn clamp_dim(v: f32, min: f32, max: f32) -> f32 {
    if !v.is_finite() {
        min
    } else {
        v.clamp(min, max)
    }
}

pub fn normalize_proposed_room(mut room: ProposedRoom) -> ProposedRoom {
    room.name = room.name.trim().to_string();
    if room.name.is_empty() {
        room.name = "Room".into();
    }
    room.width = clamp_dim(room.width, Room::MIN_DIMENSION, Room::MAX_WIDTH);
    room.depth = clamp_dim(room.depth, Room::MIN_DIMENSION, Room::MAX_DEPTH);
    room.height = clamp_dim(room.height, Room::MIN_DIMENSION, Room::MAX_HEIGHT);
    let w = room.width;
    let d = room.depth;
    let h = room.height;
    room.openings = room
        .openings
        .into_iter()
        .map(|o| normalize_opening_for_room(o, w, d, h))
        .filter(|o| o.width >= 0.4 && o.height >= 0.4)
        .collect();
    room.footprint = room
        .footprint
        .into_iter()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .collect();
    if room.footprint.len() < 3 {
        // Synthesize rectangle footprint from SW corner + size.
        room.footprint = vec![
            [room.origin_x, room.origin_z],
            [room.origin_x + room.width, room.origin_z],
            [room.origin_x + room.width, room.origin_z + room.depth],
            [room.origin_x, room.origin_z + room.depth],
        ];
    }
    if room.solid.is_none() {
        room.solid = Some(ProposedAabb3 {
            min: [room.origin_x, 0.0, room.origin_z],
            max: [
                room.origin_x + room.width,
                room.height,
                room.origin_z + room.depth,
            ],
        });
    }
    room
}

fn normalize_opening_for_room(
    mut o: ProposedOpening,
    room_w: f32,
    room_d: f32,
    room_h: f32,
) -> ProposedOpening {
    let wall_len = match o.wall {
        WallSide::North | WallSide::South => room_w,
        WallSide::East | WallSide::West => room_d,
    };
    let max_w = (wall_len - 0.10).max(0.4);
    o.width = clamp_dim(o.width, 0.4, max_w.min(4.0));
    let max_offset = (wall_len - o.width - 0.05).max(0.05);
    o.offset = clamp_dim(o.offset, 0.05, max_offset);
    if o.sill_height.unwrap_or(0.0) >= 0.3 {
        o.kind = OpeningKind::Window;
    }
    if o.kind == OpeningKind::Door {
        o.sill_height = Some(0.0);
        o.height = clamp_dim(o.height, 0.4, (room_h - 0.05).max(0.4).min(2.4));
    } else {
        let sill = o
            .sill_height
            .unwrap_or(0.9)
            .clamp(0.1, (room_h - 0.5).max(0.1));
        o.sill_height = Some(sill);
        o.height = clamp_dim(o.height, 0.4, (room_h - sill - 0.05).max(0.4).min(2.2));
    }
    o
}

/// Convert AI south-west corner origin → domain room center.
pub fn sw_corner_to_center(origin_x: f32, origin_z: f32, width: f32, depth: f32) -> (f32, f32) {
    (origin_x + width * 0.5, origin_z + depth * 0.5)
}

/// Validate a floor-plan proposal and materialize domain `Room`s.
pub fn proposal_to_rooms(
    project_id: ProjectId,
    proposal: &FloorPlanProposal,
) -> Result<Vec<Room>, AiError> {
    if proposal.rooms.is_empty() {
        return Err(AiError::Validation(
            "floor plan proposal contains no rooms".into(),
        ));
    }
    let mut rooms = Vec::new();
    for proposed in &proposal.rooms {
        let p = normalize_proposed_room(proposed.clone());
        let (cx, cz) = sw_corner_to_center(p.origin_x, p.origin_z, p.width, p.depth);
        let mut room = Room::new(project_id, p.name.clone()).with_origin(cx, cz);
        room.set_dimensions(p.width, p.depth, p.height)
            .map_err(|e| AiError::Validation(e.to_string()))?;
        for o in p.openings {
            let opening = match o.kind {
                OpeningKind::Door => Opening::door(o.wall, o.offset, o.width, o.height),
                OpeningKind::Window => Opening::window(
                    o.wall,
                    o.offset,
                    o.width,
                    o.height,
                    o.sill_height.unwrap_or(0.9),
                ),
            };
            if let Err(err) = room.add_opening(opening) {
                // Soft-skip invalid openings rather than failing the whole room.
                tracing_skip(format!("skip opening on {}: {err}", p.name));
            }
        }
        rooms.push(room);
    }
    Ok(rooms)
}

fn tracing_skip(_msg: String) {
    // Avoid hard dep on tracing in default features; log via eprintln in tests only.
    #[cfg(feature = "openai")]
    tracing::warn!("{}", _msg);
}

pub fn draft_to_definition(draft: &FurnitureAnalysisDraft) -> Result<FurnitureDefinition, AiError> {
    let id = slugify(&draft.id);
    if id.is_empty() {
        return Err(AiError::Validation("furniture id empty".into()));
    }
    let name = draft.name.trim();
    if name.is_empty() {
        return Err(AiError::Validation("furniture name empty".into()));
    }
    let width = clamp_dim(draft.width, 0.2, 4.0);
    let height = clamp_dim(draft.height, 0.2, 3.0);
    let depth = clamp_dim(draft.depth, 0.2, 4.0);
    let recipe = draft
        .recipe
        .unwrap_or_else(|| default_recipe_for_category(draft.category));
    let color = draft.color.unwrap_or([0.55, 0.42, 0.30]);
    let roughness = draft.roughness.unwrap_or(0.75).clamp(0.05, 1.0);
    let complexity = draft.complexity.unwrap_or(ComplexityLevel::Medium);

    Ok(FurnitureDefinition {
        id,
        name: name.to_string(),
        category: draft.category,
        dimensions: Vec3::new(width, height, depth),
        geometry: GeometrySpec::Composite { recipe },
        materials: vec![MaterialSpec::solid("primary", color, roughness)],
        complexity,
        product_url: None,
        brand: None,
        description: None,
        image_urls: Vec::new(),
    })
}

pub fn result_to_definition(
    result: &FurnitureAnalysisResult,
) -> Result<FurnitureDefinition, AiError> {
    draft_to_definition(&result.draft)
}

fn default_recipe_for_category(cat: FurnitureCategory) -> CompositeRecipe {
    match cat {
        FurnitureCategory::Seating => CompositeRecipe::Armchair,
        FurnitureCategory::Table => CompositeRecipe::CoffeeTable,
        FurnitureCategory::Sleeping => CompositeRecipe::Bed,
        FurnitureCategory::Storage => CompositeRecipe::Cabinet,
        FurnitureCategory::Desk => CompositeRecipe::Desk,
        FurnitureCategory::Media => CompositeRecipe::TvStand,
        FurnitureCategory::Kitchen => CompositeRecipe::KitchenCounter,
        FurnitureCategory::Bathroom => CompositeRecipe::BathroomVanity,
    }
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if c == '-' || c == '_' || c.is_whitespace() {
            if !out.ends_with('_') {
                out.push('_');
            }
        }
    }
    out.trim_matches('_').to_string()
}

pub fn parse_floor_plan_json(text: &str) -> Result<FloorPlanProposal, AiError> {
    let cleaned = strip_code_fence(text);
    let mut value: serde_json::Value = serde_json::from_str(&cleaned)
        .map_err(|e| AiError::Validation(format!("floor plan JSON: {e}")))?;
    // Allow models that wrap under "proposal"
    if value.get("rooms").is_none() {
        if let Some(inner) = value.get("proposal").cloned() {
            value = inner;
        }
    }
    let mut proposal: FloorPlanProposal = serde_json::from_value(value)
        .map_err(|e| AiError::Validation(format!("floor plan schema: {e}")))?;
    proposal.rooms = proposal
        .rooms
        .into_iter()
        .map(normalize_proposed_room)
        .collect();
    if proposal.rooms.is_empty() {
        return Err(AiError::Validation("no rooms in model output".into()));
    }
    let raw_geom = proposal.geometry.take().unwrap_or_default();
    fix_room_openings_topology(&mut proposal.rooms, &raw_geom);
    proposal.geometry = Some(normalize_plan_geometry(raw_geom, &proposal.rooms));
    Ok(proposal)
}

fn is_open_zone_room(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("living")
        || lower.contains("salon")
        || lower.contains("hall")
        || lower.contains("entrance")
        || lower.contains("korytarz")
        || lower.contains("przedpok")
        || lower.contains("kitchen")
        || lower.contains("aneks")
        || lower.contains("foyer")
        || lower.contains("corridor")
}

fn is_hallway_room(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("hall")
        || lower.contains("entrance")
        || lower.contains("korytarz")
        || lower.contains("przedpok")
        || lower.contains("foyer")
        || lower.contains("corridor")
}

/// Correct common LLM directional mistakes on `room.openings`:
/// 1. In enclosed rooms (Bedroom, Bathroom, WC, Storage), interior doors (`width < 1.2m`)
///    must be on an INTERIOR wall, never on the apartment's outer perimeter wall. If the LLM
///    confused `"north"` (+Z bottom exterior) with `"south"` (-Z top interior), flip it.
/// 2. Windows must always sit on an exterior perimeter wall.
/// 3. In an open Hallway that shares `origin_z = 0` with the Living Room, the entrance door
///    on the exterior wall should be positioned below any kitchen partition nib wall.
fn fix_room_openings_topology(rooms: &mut [ProposedRoom], raw_geom: &PlanGeometry) {
    if rooms.is_empty() {
        return;
    }
    let apt_min_x = rooms
        .iter()
        .map(|r| r.origin_x)
        .fold(f32::INFINITY, f32::min);
    let apt_min_z = rooms
        .iter()
        .map(|r| r.origin_z)
        .fold(f32::INFINITY, f32::min);
    let apt_max_x = rooms
        .iter()
        .map(|r| r.origin_x + r.width)
        .fold(f32::NEG_INFINITY, f32::max);
    let apt_max_z = rooms
        .iter()
        .map(|r| r.origin_z + r.depth)
        .fold(f32::NEG_INFINITY, f32::max);
    let eps = 0.15_f32;

    // Detect any horizontal nib wall attached to the left exterior wall (e.g. kitchen partition at Z = 2.29)
    let left_nib_z: Option<f32> = raw_geom.walls.iter().find_map(|w| {
        let horiz = (w.start[1] - w.end[1]).abs() < 0.05;
        let x0 = w.start[0].min(w.end[0]);
        let len = (w.end[0] - w.start[0]).abs();
        let z = 0.5 * (w.start[1] + w.end[1]);
        if horiz
            && (x0 - apt_min_x).abs() < eps
            && len > 0.4
            && len < 2.2
            && z > apt_min_z + 0.5
            && z < apt_max_z - 1.0
        {
            Some(z)
        } else {
            None
        }
    });

    for room in rooms.iter_mut() {
        let is_open = is_open_zone_room(&room.name);
        let is_hall = is_hallway_room(&room.name);

        // If the LLM placed the Hallway box above the kitchen nib wall (e.g. Z = 0..2.29 instead
        // of Z = 2.29..6.27), extend/shift Hallway so it covers the actual lower-left entrance zone.
        if is_hall && (room.origin_x - apt_min_x).abs() < eps {
            if let Some(nib_z) = left_nib_z {
                if room.origin_z + room.depth <= nib_z + 0.15 {
                    room.origin_z = nib_z;
                    room.depth = (apt_max_z - nib_z).max(1.5);
                } else if (room.origin_z - apt_min_z).abs() < eps
                    && (room.origin_z + room.depth - apt_max_z).abs() > 0.2
                {
                    room.depth = apt_max_z - room.origin_z;
                }
                let rx0 = room.origin_x;
                let rz0 = room.origin_z;
                let rx1 = rx0 + room.width;
                let rz1 = rz0 + room.depth;
                room.footprint = vec![[rx0, rz0], [rx1, rz0], [rx1, rz1], [rx0, rz1]];
                room.solid = Some(ProposedAabb3 {
                    min: [rx0, 0.0, rz0],
                    max: [rx1, room.height, rz1],
                });
            }
        }

        let x0 = room.origin_x;
        let z0 = room.origin_z;
        let x1 = room.origin_x + room.width;
        let z1 = room.origin_z + room.depth;

        let south_ext = (z0 - apt_min_z).abs() < eps; // top edge
        let north_ext = (z1 - apt_max_z).abs() < eps; // bottom edge
        let west_ext = (x0 - apt_min_x).abs() < eps; // left edge
        let east_ext = (x1 - apt_max_x).abs() < eps; // right edge

        for o in &mut room.openings {
            if o.sill_height.unwrap_or(0.0) >= 0.3 {
                o.kind = OpeningKind::Window;
            }
            let on_ext = match o.wall {
                WallSide::South => south_ext,
                WallSide::North => north_ext,
                WallSide::West => west_ext,
                WallSide::East => east_ext,
            };

            if !is_open && o.kind == OpeningKind::Door && o.width < 1.25 && on_ext {
                // LLM placed an interior room door on an outer building wall (usually north/south confusion).
                match o.wall {
                    WallSide::North if !south_ext => o.wall = WallSide::South,
                    WallSide::South if !north_ext => o.wall = WallSide::North,
                    WallSide::East if !west_ext => o.wall = WallSide::West,
                    WallSide::West if !east_ext => o.wall = WallSide::East,
                    _ => {}
                }
            } else if o.kind == OpeningKind::Window && !on_ext {
                // Move window to an exterior wall of this room if one exists.
                if east_ext {
                    o.wall = WallSide::East;
                } else if west_ext {
                    o.wall = WallSide::West;
                } else if south_ext {
                    o.wall = WallSide::South;
                } else if north_ext {
                    o.wall = WallSide::North;
                }
            }

            let wall_len = match o.wall {
                WallSide::South | WallSide::North => room.width,
                WallSide::West | WallSide::East => room.depth,
            };
            o.width = o.width.clamp(0.4, (wall_len - 0.10).max(0.4));

            // If this is the hallway entrance door on the left exterior wall and there is a
            // kitchen nib wall at `left_nib_z` (e.g. Z = 2.29), place the entrance door right
            // below the nib wall (around Z = nib_z + 0.10).
            if is_hall && o.kind == OpeningKind::Door && o.wall == WallSide::West && west_ext {
                if let Some(nib_z) = left_nib_z {
                    let door_z = z0 + o.offset;
                    if door_z < nib_z + 0.05 || door_z > nib_z + 1.2 {
                        o.offset = (nib_z - z0 + 0.12).max(0.10);
                    }
                }
            } else if (o.kind == OpeningKind::Window || o.width >= 1.3) && o.offset <= 0.10 {
                // Exterior windows and wide balcony doors with missing/zero offset look best centered on their room wall
                o.offset = 0.5 * (wall_len - o.width);
            }

            // Eliminate awkward thin wall stubs next to corner doors:
            // If an interior door is within 0.35m of a room corner, snap it flush to that corner (0.0)
            // so the perpendicular wall acts directly as the door jamb (just like Bedroom 6.59.3 on the plan,
            // where 394 cm - 95 cm door = 299 cm continuous wall on the right and 0 cm stub on the left!).
            if !is_open && o.kind == OpeningKind::Door {
                if o.offset < 0.35 {
                    o.offset = 0.0;
                } else if wall_len - (o.offset + o.width) < 0.35 {
                    o.offset = (wall_len - o.width).max(0.0);
                } else {
                    o.offset = o.offset.clamp(0.45, (wall_len - o.width - 0.45).max(0.0));
                }
            } else {
                o.offset = o.offset.clamp(0.25, (wall_len - o.width - 0.25).max(0.05));
            }
        }

        // In open-zone rooms (Hallway / Living Room), remove any bogus interior door that sits on
        // an internal open boundary between Hallway and Living Room.
        if is_open {
            room.openings.retain(|o| {
                let on_ext = match o.wall {
                    WallSide::South => south_ext,
                    WallSide::North => north_ext,
                    WallSide::West => west_ext,
                    WallSide::East => east_ext,
                };
                on_ext
            });
        }
    }
}

fn normalize_plan_geometry(mut geom: PlanGeometry, rooms: &[ProposedRoom]) -> PlanGeometry {
    // Clean any freestanding partition nib walls from raw `geom.walls`.
    let raw_nib_walls: Vec<ProposedWallSolid> = geom
        .walls
        .into_iter()
        .filter_map(|mut w| {
            w.id = w.id.trim().to_string();
            if w.id.is_empty() {
                return None;
            }
            w.thickness = clamp_dim(w.thickness, 0.08, 0.4);
            w.height = clamp_dim(w.height, 2.0, 4.0);
            let len = ((w.end[0] - w.start[0]).powi(2) + (w.end[1] - w.start[1]).powi(2)).sqrt();
            if !len.is_finite() || len < 0.25 {
                return None;
            }
            if (w.start[0] - w.end[0]).abs() < 1e-3 && w.start[1] > w.end[1] {
                std::mem::swap(&mut w.start, &mut w.end);
            } else if (w.start[1] - w.end[1]).abs() < 1e-3 && w.start[0] > w.end[0] {
                std::mem::swap(&mut w.start, &mut w.end);
            }
            Some(w)
        })
        .collect();

    geom = synthesize_geometry_from_rooms_and_nibs(rooms, &raw_nib_walls);
    geom
}

/// Deterministically construct clean structural walls, openings, slabs, and volumes from
/// validated rooms plus any genuine freestanding partition nib walls inside open zones.
pub fn synthesize_geometry_from_rooms(rooms: &[ProposedRoom]) -> PlanGeometry {
    synthesize_geometry_from_rooms_and_nibs(rooms, &[])
}

pub fn synthesize_geometry_from_rooms_and_nibs(
    rooms: &[ProposedRoom],
    raw_nib_walls: &[ProposedWallSolid],
) -> PlanGeometry {
    let mut walls = Vec::new();
    let mut openings = Vec::new();
    let mut volumes = Vec::new();
    let mut slabs = Vec::new();

    if rooms.is_empty() {
        return PlanGeometry {
            walls,
            openings,
            volumes,
            slabs,
        };
    }

    let apt_min_x = rooms
        .iter()
        .map(|r| r.origin_x)
        .fold(f32::INFINITY, f32::min);
    let apt_min_z = rooms
        .iter()
        .map(|r| r.origin_z)
        .fold(f32::INFINITY, f32::min);
    let apt_max_x = rooms
        .iter()
        .map(|r| r.origin_x + r.width)
        .fold(f32::NEG_INFINITY, f32::max);
    let apt_max_z = rooms
        .iter()
        .map(|r| r.origin_z + r.depth)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_h = 2.6_f32;
    let eps = 0.15_f32;

    // 1. Four continuous exterior perimeter walls
    let ext_top_id = "ext_top".to_string();
    let ext_bottom_id = "ext_bottom".to_string();
    let ext_left_id = "ext_left".to_string();
    let ext_right_id = "ext_right".to_string();

    walls.push(ProposedWallSolid {
        id: ext_top_id.clone(),
        start: [apt_min_x, apt_min_z],
        end: [apt_max_x, apt_min_z],
        thickness: 0.24,
        height: max_h,
        kind: ProposedWallKind::Exterior,
        room: None,
    });
    walls.push(ProposedWallSolid {
        id: ext_bottom_id.clone(),
        start: [apt_min_x, apt_max_z],
        end: [apt_max_x, apt_max_z],
        thickness: 0.24,
        height: max_h,
        kind: ProposedWallKind::Exterior,
        room: None,
    });
    walls.push(ProposedWallSolid {
        id: ext_left_id.clone(),
        start: [apt_min_x, apt_min_z],
        end: [apt_min_x, apt_max_z],
        thickness: 0.24,
        height: max_h,
        kind: ProposedWallKind::Exterior,
        room: None,
    });
    walls.push(ProposedWallSolid {
        id: ext_right_id.clone(),
        start: [apt_max_x, apt_min_z],
        end: [apt_max_x, apt_max_z],
        thickness: 0.24,
        height: max_h,
        kind: ProposedWallKind::Exterior,
        room: None,
    });

    // 2. Interior boundary walls of enclosed rooms + map room openings to exterior/interior walls
    for (i, room) in rooms.iter().enumerate() {
        let x0 = room.origin_x;
        let z0 = room.origin_z;
        let x1 = room.origin_x + room.width;
        let z1 = room.origin_z + room.depth;
        let _h = room.height;
        let is_open = is_open_zone_room(&room.name);

        let sides = [
            (WallSide::South, "s", [x0, z0], [x1, z0], true),
            (WallSide::North, "n", [x0, z1], [x1, z1], true),
            (WallSide::West, "w", [x0, z0], [x0, z1], false),
            (WallSide::East, "e", [x1, z0], [x1, z1], false),
        ];

        for (side, tag, start, end, horiz) in sides {
            // Check if this edge sits on one of the 4 exterior perimeter walls
            let ext_match: Option<(&str, f32)> = match side {
                WallSide::South if (z0 - apt_min_z).abs() < eps => {
                    Some((&ext_top_id, (x0 - apt_min_x).max(0.0)))
                }
                WallSide::North if (z1 - apt_max_z).abs() < eps => {
                    Some((&ext_bottom_id, (x0 - apt_min_x).max(0.0)))
                }
                WallSide::West if (x0 - apt_min_x).abs() < eps => {
                    Some((&ext_left_id, (z0 - apt_min_z).max(0.0)))
                }
                WallSide::East if (x1 - apt_max_x).abs() < eps => {
                    Some((&ext_right_id, (z0 - apt_min_z).max(0.0)))
                }
                _ => None,
            };

            let (target_wall_id, base_offset) = if let Some((ext_id, base_off)) = ext_match {
                (ext_id.to_string(), base_off)
            } else if !is_open {
                // Interior wall of an enclosed room (Bathroom, Bedroom, WC, Storage).
                // Merge with an existing collinear overlapping interior wall if present (e.g. shared Bathroom/Bedroom wall).
                let mut merged_wall: Option<(String, f32)> = None;
                for existing in walls.iter_mut().skip(4) {
                    let ex_horiz = (existing.start[1] - existing.end[1]).abs() < 1e-3;
                    if ex_horiz != horiz {
                        continue;
                    }
                    if horiz && (existing.start[1] - start[1]).abs() < eps {
                        let ex0 = existing.start[0].min(existing.end[0]);
                        let ex1 = existing.start[0].max(existing.end[0]);
                        // Merge only if they actually overlap along X (shared wall), not merely touch at a stepped corner!
                        if ex1 > start[0] + 0.05 && ex0 < end[0] - 0.05 {
                            let nx0 = ex0.min(start[0]);
                            let nx1 = ex1.max(end[0]);
                            existing.start[0] = nx0;
                            existing.end[0] = nx1;
                            merged_wall = Some((existing.id.clone(), (start[0] - nx0).max(0.0)));
                            break;
                        }
                    } else if !horiz && (existing.start[0] - start[0]).abs() < eps {
                        let ez0 = existing.start[1].min(existing.end[1]);
                        let ez1 = existing.start[1].max(existing.end[1]);
                        // Merge shared vertical wall (e.g. Bathroom East wall [3.51, 4.22..6.27] inside Bedroom West wall [3.51, 3.67..6.27])
                        if ez1 > start[1] + 0.05 && ez0 < end[1] - 0.05 {
                            let nz0 = ez0.min(start[1]);
                            let nz1 = ez1.max(end[1]);
                            existing.start[1] = nz0;
                            existing.end[1] = nz1;
                            merged_wall = Some((existing.id.clone(), (start[1] - nz0).max(0.0)));
                            break;
                        }
                    }
                }

                if let Some((mid, off)) = merged_wall {
                    (mid, off)
                } else {
                    let id = format!("int_w{i}_{tag}");
                    walls.push(ProposedWallSolid {
                        id: id.clone(),
                        start,
                        end,
                        thickness: 0.12,
                        height: max_h,
                        kind: ProposedWallKind::Interior,
                        room: Some(room.name.clone()),
                    });
                    (id, 0.0)
                }
            } else {
                // Interior boundary of an open-zone room (e.g. between Hallway and Living Room) -> NO wall!
                continue;
            };

            for (oi, o) in room.openings.iter().enumerate() {
                if o.wall != side {
                    continue;
                }
                openings.push(ProposedGeomOpening {
                    id: format!("o{i}_{oi}"),
                    wall_id: target_wall_id.clone(),
                    kind: o.kind,
                    offset: base_offset + o.offset,
                    width: o.width,
                    height: o.height,
                    sill_height: o.sill_height,
                });
            }
        }

        if let Some(aabb) = room.solid.clone() {
            volumes.push(ProposedVolume {
                id: format!("vol_{i}"),
                kind: ProposedVolumeKind::RoomAir,
                room: Some(room.name.clone()),
                aabb,
            });
        }
        slabs.push(ProposedSlab {
            id: format!("slab_{i}"),
            room: Some(room.name.clone()),
            polygon: room.footprint.clone(),
            elevation: 0.0,
            thickness: 0.02,
        });
    }

    // Add a continuous base floor slab covering the entire apartment bounding box so stepped
    // recesses (like the 0.55m alcove in front of a recessed Bathroom) never leave a floor gap.
    slabs.push(ProposedSlab {
        id: "slab_base".to_string(),
        room: None,
        polygon: vec![
            [apt_min_x, apt_min_z],
            [apt_max_x, apt_min_z],
            [apt_max_x, apt_max_z],
            [apt_min_x, apt_max_z],
        ],
        elevation: 0.0,
        thickness: 0.02,
    });

    // 3. Preserve genuine short freestanding partition nib walls inside the open zone
    //    (e.g. the 1.25m kitchen partition nib wall at Z = 2.29).
    for (ni, nib) in raw_nib_walls.iter().enumerate() {
        let len =
            ((nib.end[0] - nib.start[0]).powi(2) + (nib.end[1] - nib.start[1]).powi(2)).sqrt();
        if !(0.4..=2.0).contains(&len) {
            continue;
        }
        let horiz = (nib.start[1] - nib.end[1]).abs() < 0.05;
        let vert = (nib.start[0] - nib.end[0]).abs() < 0.05;
        if !horiz && !vert {
            continue;
        }
        // Skip if it lies on or very close to any existing exterior or enclosed-room wall
        let duplicates_existing = walls.iter().any(|w| {
            let w_horiz = (w.start[1] - w.end[1]).abs() < 0.05;
            if w_horiz != horiz {
                return false;
            }
            if horiz {
                (w.start[1] - nib.start[1]).abs() < 0.25
                    && w.end[0] >= nib.start[0] - 0.1
                    && w.start[0] <= nib.end[0] + 0.1
            } else {
                (w.start[0] - nib.start[0]).abs() < 0.25
                    && w.end[1] >= nib.start[1] - 0.1
                    && w.start[1] <= nib.end[1] + 0.1
            }
        });
        if duplicates_existing {
            continue;
        }
        // Skip if its midpoint is inside any enclosed room
        let mid_x = 0.5 * (nib.start[0] + nib.end[0]);
        let mid_z = 0.5 * (nib.start[1] + nib.end[1]);
        let inside_enclosed = rooms.iter().any(|r| {
            !is_open_zone_room(&r.name)
                && mid_x >= r.origin_x - 0.1
                && mid_x <= r.origin_x + r.width + 0.1
                && mid_z >= r.origin_z - 0.1
                && mid_z <= r.origin_z + r.depth + 0.1
        });
        if inside_enclosed {
            continue;
        }
        walls.push(ProposedWallSolid {
            id: format!("nib_w{ni}"),
            start: nib.start,
            end: nib.end,
            thickness: 0.12,
            height: max_h,
            kind: ProposedWallKind::Interior,
            room: None,
        });
    }

    // 4. Final clamp of opening offsets against target wall lengths
    let wall_lens: std::collections::HashMap<String, f32> = walls
        .iter()
        .map(|w| {
            let len = ((w.end[0] - w.start[0]).powi(2) + (w.end[1] - w.start[1]).powi(2)).sqrt();
            (w.id.clone(), len)
        })
        .collect();
    openings.retain_mut(|o| {
        let Some(&len) = wall_lens.get(&o.wall_id) else {
            return false;
        };
        if len < 0.5 {
            return false;
        };
        o.width = o.width.clamp(0.4, (len - 0.10).max(0.4));
        if o.offset < 0.35 && o.kind == OpeningKind::Door {
            o.offset = 0.0;
        } else {
            o.offset = o.offset.clamp(0.0, (len - o.width).max(0.0));
        }
        true
    });

    PlanGeometry {
        walls,
        openings,
        volumes,
        slabs,
    }
}

pub fn parse_furniture_json(text: &str) -> Result<FurnitureAnalysisDraft, AiError> {
    let cleaned = strip_code_fence(text);
    let draft: FurnitureAnalysisDraft = serde_json::from_str(&cleaned)
        .map_err(|e| AiError::Validation(format!("furniture JSON: {e}")))?;
    // Touch validation early
    draft_to_definition(&draft)?;
    Ok(draft)
}

pub(crate) fn strip_code_fence(s: &str) -> String {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        return rest.trim().trim_end_matches("```").trim().to_string();
    }
    if let Some(rest) = t.strip_prefix("```") {
        return rest.trim().trim_end_matches("```").trim().to_string();
    }
    t.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::AnalysisSource;

    #[test]
    fn furniture_draft_validates() {
        let draft = FurnitureAnalysisDraft {
            id: "Nice Sofa!".into(),
            name: "Nice Sofa".into(),
            category: FurnitureCategory::Seating,
            width: 2.1,
            height: 0.85,
            depth: 0.9,
            recipe: Some(CompositeRecipe::Sofa),
            color: Some([0.4, 0.3, 0.2]),
            roughness: Some(0.8),
            complexity: Some(ComplexityLevel::Medium),
            notes: vec![],
        };
        let def = draft_to_definition(&draft).unwrap();
        assert_eq!(def.id, "nice_sofa");
        assert!((def.dimensions.x - 2.1).abs() < 1e-4);
    }

    #[test]
    fn floor_plan_json_roundtrip() {
        let json = r#"{
          "source":"mock",
          "summary":"test",
          "confidence":0.5,
          "notes":[],
          "rooms":[{"name":"Living","width":5,"depth":4,"height":2.7,"openings":[]}]
        }"#;
        let p = parse_floor_plan_json(json).unwrap();
        assert_eq!(p.source, AnalysisSource::Mock);
        let rooms = proposal_to_rooms(ProjectId::new(), &p).unwrap();
        assert_eq!(rooms.len(), 1);
        // SW corner (0,0) + size 5×4 → center (2.5, 2.0)
        assert!((rooms[0].origin_x - 2.5).abs() < 1e-4);
        assert!((rooms[0].origin_z - 2.0).abs() < 1e-4);
    }

    #[test]
    fn floor_plan_geometry_is_synthesized_when_missing() {
        let json = r#"{
          "summary":"g",
          "confidence":0.7,
          "notes":[],
          "rooms":[{"name":"Living","width":5,"depth":4,"height":2.7,"origin_x":0,"origin_z":0,"openings":[]}]
        }"#;
        let p = parse_floor_plan_json(json).unwrap();
        let g = p.geometry.expect("geometry");
        assert_eq!(g.walls.len(), 4);
        assert!(g.slabs.len() >= 1);
        assert_eq!(g.volumes.len(), 1);
    }

    #[test]
    fn adjacent_sw_corners_touch_after_center_convert() {
        let json = r#"{
          "summary":"pair",
          "confidence":0.9,
          "notes":[],
          "rooms":[
            {"name":"A","width":6,"depth":4,"height":2.5,"origin_x":0,"origin_z":0,"openings":[]},
            {"name":"B","width":2,"depth":2.5,"height":2.5,"origin_x":6,"origin_z":0,"openings":[]}
          ]
        }"#;
        let p = parse_floor_plan_json(json).unwrap();
        let rooms = proposal_to_rooms(ProjectId::new(), &p).unwrap();
        let a_east = rooms[0].origin_x + rooms[0].width * 0.5;
        let b_west = rooms[1].origin_x - rooms[1].width * 0.5;
        assert!((a_east - b_west).abs() < 1e-3);
    }

    #[test]
    fn rejects_pdf_mime() {
        let err = validate_image_meta("application/pdf", 100, "plan.pdf").unwrap_err();
        assert!(matches!(err, AiError::UnsupportedMedia(_)));
    }
}
