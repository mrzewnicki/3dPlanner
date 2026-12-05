//! In-memory project / room / furniture workspace with undo and collision warnings.

use bevy::prelude::*;
use collision::{
    CollisionWarning, WalkWall, active_room_for_point, evaluate_room_with_plan,
    snap_to_furniture_align, snap_to_grid, snap_to_walls_and_boundaries,
};
use domain::{
    EntityId, Opening, OpeningKind, Project, Room, RoomId, SurfaceFinish, SurfaceKind, WallSide,
};
use editor::{CommandHistory, EditCommand, EditorState, ViewMode};
use floorplan::PlanSolidWall;
use furniture::{
    FurnitureDefinition, FurnitureInstance, default_library, find_definition,
    is_builtin_definition_id,
};
use glam::{Vec2, Vec3};
use scene::{AssetRef, DocumentError, EmbeddedTexture, ProjectDocument, SceneConfig};
use std::collections::HashMap;

#[derive(Resource)]
pub struct Workspace {
    pub project: Project,
    pub rooms: Vec<Room>,
    pub furniture: Vec<FurnitureInstance>,
    pub catalog: Vec<FurnitureDefinition>,
    pub editor: EditorState,
    pub history: CommandHistory,
    pub collision_warnings: Vec<CollisionWarning>,
    pub geometry_epoch: u64,
    pub furniture_mesh_epoch: u64,
    pub furniture_transform_epoch: u64,
    /// Bumped when surface finishes / textures change (materials sync without remesh).
    pub materials_epoch: u64,
    /// Bumped when blueprint / visual style changes furniture materials (no remesh).
    pub furniture_materials_epoch: u64,
    /// Uploaded texture bytes keyed by asset id.
    pub textures: HashMap<String, TextureBytes>,
    /// Set when the document differs from the last successful save.
    pub dirty: bool,
    /// When true, the camera system should frame all rooms once.
    pub pending_camera_fit: bool,
    /// One-shot camera framing for a list double-click (room / surface / furniture).
    pub pending_camera_focus: Option<CameraFocusTarget>,
    /// Mathematical wall/slab solids from the last AI floor-plan analysis (optional).
    pub plan_solids: Option<PlanSolidGeometry>,
    /// Geometric face that points toward true north.
    pub north_face: WallSide,
    /// Local time of day in hours `[0, 24)` for sun lighting.
    pub time_of_day: f32,
    /// When false, scene lights are off (flat ambient); time of day is ignored.
    pub lighting_enabled: bool,
    room_counter: u32,
}

/// Raw image bytes for a Decorate texture upload.
#[derive(Debug, Clone)]
pub struct TextureBytes {
    pub mime: String,
    pub data: Vec<u8>,
}

/// Target for a one-shot orbit-camera focus (UI list double-click).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraFocusTarget {
    Room(RoomId),
    Surface { room_id: RoomId, kind: SurfaceKind },
    Furniture(EntityId),
}

/// Render-ready plan solids (AI geometry mapped into floorplan builders).
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PlanSolidGeometry {
    pub walls: Vec<PlanSolidWall>,
    pub slabs: Vec<Vec<Vec2>>,
}

impl Default for Workspace {
    fn default() -> Self {
        let mut project = Project::new("Untitled Project");
        let room = Room::new(project.id, "Living room").with_default_openings();
        project.add_room(&room);

        let mut editor = EditorState::default();
        editor.select_room(room.id);

        let mut ws = Self {
            project,
            rooms: vec![room],
            furniture: Vec::new(),
            catalog: default_library(),
            editor,
            history: CommandHistory::default(),
            collision_warnings: Vec::new(),
            geometry_epoch: 1,
            furniture_mesh_epoch: 1,
            furniture_transform_epoch: 1,
            materials_epoch: 1,
            furniture_materials_epoch: 1,
            textures: HashMap::new(),
            dirty: false,
            pending_camera_fit: false,
            pending_camera_focus: None,
            plan_solids: None,
            north_face: WallSide::North,
            time_of_day: 14.0,
            lighting_enabled: true,
            room_counter: 1,
        };
        ws.refresh_collision_warnings();
        ws
    }
}

impl Workspace {
    pub fn mark_geometry_dirty(&mut self) {
        self.geometry_epoch = self.geometry_epoch.saturating_add(1);
    }

    pub fn mark_furniture_mesh_dirty(&mut self) {
        self.furniture_mesh_epoch = self.furniture_mesh_epoch.saturating_add(1);
    }

    pub fn mark_furniture_transform_dirty(&mut self) {
        self.furniture_transform_epoch = self.furniture_transform_epoch.saturating_add(1);
    }

    pub fn mark_materials_dirty(&mut self) {
        self.materials_epoch = self.materials_epoch.saturating_add(1);
    }

    /// Surfaces + furniture materials (e.g. Layout Blueprint toggle).
    pub fn mark_visual_style_dirty(&mut self) {
        self.mark_materials_dirty();
        self.furniture_materials_epoch = self.furniture_materials_epoch.saturating_add(1);
    }

    pub fn walk_walls(&self) -> Option<Vec<WalkWall>> {
        self.plan_solids.as_ref().and_then(|g| {
            if g.walls.is_empty() {
                None
            } else {
                Some(
                    g.walls
                        .iter()
                        .map(|w| WalkWall {
                            start: w.start,
                            end: w.end,
                            thickness: w.thickness,
                            openings: w.openings.clone(),
                        })
                        .collect(),
                )
            }
        })
    }

    pub fn refresh_collision_warnings(&mut self) {
        let walk_walls = self.walk_walls();
        let mut warnings = Vec::new();
        for room in &self.rooms {
            for w in evaluate_room_with_plan(
                room,
                &self.rooms,
                &self.furniture,
                walk_walls.as_deref(),
            ) {
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
            }
        }
        self.collision_warnings = warnings;
    }

    pub fn selected_room(&self) -> Option<&Room> {
        let id = self.editor.selected_room?;
        self.rooms.iter().find(|r| r.id == id)
    }

    pub fn selected_furniture(&self) -> Option<&FurnitureInstance> {
        let id = self.editor.selected_furniture?;
        self.furniture.iter().find(|f| f.id == id)
    }

    pub fn catalog_def(&self, id: &str) -> Option<&FurnitureDefinition> {
        find_definition(&self.catalog, id)
    }

    pub fn apply_snap_xz(
        &self,
        x: f32,
        z: f32,
        half_w: f32,
        half_d: f32,
        exclude: Option<EntityId>,
    ) -> (f32, f32) {
        let mut p = Vec2::new(x, z);
        if self.editor.snap.enabled {
            p = snap_to_grid(p, self.editor.snap.grid_size);
        }
        if self.editor.snap.wall_snap || self.editor.snap.room_boundary_snap {
            let walk_walls = self.walk_walls();
            let fallback_room = exclude
                .and_then(|id| self.furniture.iter().find(|f| f.id == id).map(|f| f.room_id))
                .or(self.editor.selected_room);
            p = snap_to_walls_and_boundaries(
                p,
                Vec2::new(half_w, half_d),
                &self.rooms,
                fallback_room,
                walk_walls.as_deref(),
                self.editor.snap.wall_snap_distance,
                self.editor.snap.wall_snap,
                self.editor.snap.room_boundary_snap,
            );
        }
        if self.editor.snap.furniture_align {
            p = snap_to_furniture_align(
                p,
                Vec2::new(half_w, half_d),
                exclude,
                &self.furniture,
                self.editor.snap.furniture_align_distance,
            );
        }
        (p.x, p.y)
    }

    pub fn sync_furniture_rooms(&mut self) {
        for f in &mut self.furniture {
            if let Some(r) =
                active_room_for_point(Vec2::new(f.position.x, f.position.z), f.room_id, &self.rooms)
            {
                f.room_id = r.id;
            }
        }
    }

    fn apply_command_inner(&mut self, cmd: EditCommand) {
        match cmd {
            EditCommand::PlaceFurniture { mut instance } => {
                if let Some(r) = active_room_for_point(
                    Vec2::new(instance.position.x, instance.position.z),
                    instance.room_id,
                    &self.rooms,
                ) {
                    instance.room_id = r.id;
                }
                let id = instance.id;
                self.furniture.push(instance);
                self.editor.select_furniture(id);
                self.mark_furniture_mesh_dirty();
            }
            EditCommand::DeleteFurniture { instance } => {
                self.furniture.retain(|f| f.id != instance.id);
                if self.editor.selected_furniture == Some(instance.id) {
                    self.editor.clear_selection();
                }
                self.selection_retain_existing();
                self.mark_furniture_mesh_dirty();
            }
            EditCommand::MoveFurniture { id, to, .. } => {
                if let Some(f) = self.furniture.iter_mut().find(|f| f.id == id) {
                    f.set_position_xz(to.x, to.z);
                    if let Some(r) =
                        active_room_for_point(Vec2::new(to.x, to.z), f.room_id, &self.rooms)
                    {
                        f.room_id = r.id;
                    }
                    self.mark_furniture_transform_dirty();
                }
            }
            EditCommand::MoveFurnitureBatch { moves } => {
                for (id, _, to) in moves {
                    if let Some(f) = self.furniture.iter_mut().find(|f| f.id == id) {
                        f.set_position_xz(to.x, to.z);
                        if let Some(r) =
                            active_room_for_point(Vec2::new(to.x, to.z), f.room_id, &self.rooms)
                        {
                            f.room_id = r.id;
                        }
                    }
                }
                self.mark_furniture_transform_dirty();
            }
            EditCommand::RotateFurniture { id, to_yaw, .. } => {
                if let Some(f) = self.furniture.iter_mut().find(|f| f.id == id) {
                    f.set_yaw(to_yaw);
                    self.mark_furniture_transform_dirty();
                }
            }
            EditCommand::ResizeFurniture { id, to, .. } => {
                if let Some(f) = self.furniture.iter_mut().find(|f| f.id == id) {
                    f.set_dimensions(to);
                    self.mark_furniture_mesh_dirty();
                }
            }
            EditCommand::CreateRoom { room } => {
                let id = room.id;
                if !self.project.room_ids.contains(&id) {
                    self.project.add_room(&room);
                }
                self.rooms.push(room);
                self.plan_solids = None;
                self.editor.select_room(id);
                self.sync_furniture_rooms();
                self.mark_geometry_dirty();
            }
            EditCommand::DeleteRoom { room } => {
                self.rooms.retain(|r| r.id != room.id);
                self.project.room_ids.retain(|id| *id != room.id);
                self.furniture.retain(|f| f.room_id != room.id);
                self.plan_solids = None;
                if self.editor.selected_room == Some(room.id) {
                    self.editor.selected_room = self.rooms.first().map(|r| r.id);
                    self.editor.clear_selection();
                }
                self.sync_furniture_rooms();
                self.mark_geometry_dirty();
                self.mark_furniture_mesh_dirty();
            }
            EditCommand::SetRoomDimensions { room_id, to, .. } => {
                if let Some(room) = self.rooms.iter_mut().find(|r| r.id == room_id) {
                    let _ = room.set_dimensions(to.0, to.1, to.2);
                    self.plan_solids = None;
                    self.sync_furniture_rooms();
                    self.mark_geometry_dirty();
                }
            }
            EditCommand::SetRoomName { room_id, to, .. } => {
                if let Some(room) = self.rooms.iter_mut().find(|r| r.id == room_id) {
                    room.set_name(to);
                }
            }
            EditCommand::AddOpening { room_id, opening } => {
                if let Some(room) = self.rooms.iter_mut().find(|r| r.id == room_id) {
                    let _ = room.add_opening(opening);
                    self.plan_solids = None;
                    self.mark_geometry_dirty();
                }
            }
            EditCommand::RemoveOpening { room_id, opening } => {
                if let Some(room) = self.rooms.iter_mut().find(|r| r.id == room_id) {
                    let _ = room.remove_opening(opening.id);
                    self.plan_solids = None;
                    self.mark_geometry_dirty();
                }
            }
            EditCommand::SetSurfaceFinish {
                room_id, kind, to, ..
            } => {
                if let Some(room) = self.rooms.iter_mut().find(|r| r.id == room_id) {
                    room.set_surface_finish(kind, to);
                    self.mark_materials_dirty();
                }
            }
            EditCommand::SetSurfaceFinishBatch {
                room_id, changes, ..
            } => {
                if let Some(room) = self.rooms.iter_mut().find(|r| r.id == room_id) {
                    for (kind, _, to) in changes {
                        room.set_surface_finish(kind, to);
                    }
                    self.mark_materials_dirty();
                }
            }
        }
        self.refresh_collision_warnings();
    }

    fn selection_retain_existing(&mut self) {
        self.editor
            .selection
            .retain(|id| self.furniture.iter().any(|f| f.id == *id));
        if let Some(sel) = self.editor.selected_furniture {
            if !self.furniture.iter().any(|f| f.id == sel) {
                self.editor.selected_furniture = self.editor.selection.last().copied();
            }
        }
    }

    /// Apply a command and push it onto the undo stack.
    pub fn execute(&mut self, cmd: EditCommand) {
        self.apply_command_inner(cmd.clone());
        self.history.push(cmd);
        self.dirty = true;
    }

    pub fn undo(&mut self) {
        if let Some(inverse) = self.history.pop_undo() {
            self.apply_command_inner(inverse);
            self.dirty = true;
        }
    }

    pub fn redo(&mut self) {
        if let Some(cmd) = self.history.pop_redo() {
            self.apply_command_inner(cmd);
            self.dirty = true;
        }
    }

    /// Build a versioned document for save / REST (no Bevy handles).
    pub fn to_document(&self, camera_focus: [f32; 3]) -> ProjectDocument {
        let mut definitions = self.catalog.clone();
        for f in &self.furniture {
            if !definitions.iter().any(|d| d.id == f.def_id) {
                if let Some(def) = find_definition(&self.catalog, &f.def_id) {
                    definitions.push(def.clone());
                }
            }
        }
        let mut project = self.project.clone();
        project.room_ids = self.rooms.iter().map(|r| r.id).collect();
        ProjectDocument {
            format_version: scene::PROJECT_FORMAT_VERSION,
            project,
            rooms: self.rooms.clone(),
            furniture: self.furniture.clone(),
            furniture_definitions: definitions,
            scene_config: SceneConfig {
                view_mode: self.editor.view_mode,
                snap: self.editor.snap.clone(),
                selected_room: self.editor.selected_room,
                camera_focus,
                wall_cutaway: self.editor.wall_cutaway,
                north_face: self.north_face,
                time_of_day: self.time_of_day,
                lighting_enabled: self.lighting_enabled,
                plan_walls: self
                    .plan_solids
                    .as_ref()
                    .map(|s| s.walls.clone())
                    .unwrap_or_default(),
                plan_slabs: self
                    .plan_solids
                    .as_ref()
                    .map(|s| {
                        s.slabs
                            .iter()
                            .map(|poly| poly.iter().map(|v| [v.x, v.y]).collect())
                            .collect()
                    })
                    .unwrap_or_default(),
            },
            asset_refs: self
                .textures
                .keys()
                .map(|id| AssetRef {
                    id: id.clone(),
                    kind: "texture".into(),
                    path: format!("embedded:{id}"),
                })
                .collect(),
            embedded_textures: self
                .textures
                .iter()
                .map(|(id, tex)| EmbeddedTexture {
                    id: id.clone(),
                    mime: tex.mime.clone(),
                    base64_data: base64_encode(&tex.data),
                })
                .collect(),
        }
    }

    /// Replace all rooms with an AI / import reconstruction (keeps furniture + catalog).
    pub fn replace_rooms_from_analysis(
        &mut self,
        rooms: Vec<Room>,
        plan_solids: Option<PlanSolidGeometry>,
    ) {
        self.project.room_ids.clear();
        for room in &rooms {
            self.project.add_room(room);
        }
        self.rooms = rooms;
        self.plan_solids = plan_solids;
        self.sync_furniture_rooms();
        self.editor.clear_selection();
        if let Some(room) = self.rooms.first() {
            self.editor.select_room(room.id);
        }
        self.history = CommandHistory::default();
        self.room_counter = self.rooms.len().max(1) as u32;
        self.project.touch();
        self.mark_geometry_dirty();
        self.refresh_collision_warnings();
        self.dirty = true;
        self.pending_camera_fit = true;
    }

    /// Replace workspace contents from a validated document.
    pub fn apply_document(&mut self, doc: ProjectDocument) -> Result<(), DocumentError> {
        doc.validate()?;
        self.project = doc.project;
        self.rooms = doc.rooms;
        self.plan_solids =
            if !doc.scene_config.plan_walls.is_empty() || !doc.scene_config.plan_slabs.is_empty() {
                Some(PlanSolidGeometry {
                    walls: doc.scene_config.plan_walls,
                    slabs: doc
                        .scene_config
                        .plan_slabs
                        .into_iter()
                        .map(|poly| poly.into_iter().map(|p| Vec2::new(p[0], p[1])).collect())
                        .collect(),
                })
            } else {
                None
            };
        self.furniture = doc.furniture;
        for def in doc.furniture_definitions {
            if let Some(slot) = self.catalog.iter_mut().find(|d| d.id == def.id) {
                *slot = def;
            } else {
                self.catalog.push(def);
            }
        }
        self.editor.view_mode = doc.scene_config.view_mode;
        self.editor.snap = doc.scene_config.snap.clone();
        self.editor.wall_cutaway = doc.scene_config.wall_cutaway;
        self.north_face = doc.scene_config.north_face;
        self.time_of_day = doc.scene_config.time_of_day.clamp(0.0, 24.0);
        if self.time_of_day >= 24.0 {
            self.time_of_day = 0.0;
        }
        self.lighting_enabled = doc.scene_config.lighting_enabled;
        self.editor.clear_selection();
        self.editor.clear_surface_selection();
        if let Some(room_id) = doc.scene_config.selected_room {
            if self.rooms.iter().any(|r| r.id == room_id) {
                self.editor.select_room(room_id);
            }
        } else if let Some(room) = self.rooms.first() {
            self.editor.select_room(room.id);
        }
        self.textures.clear();
        for tex in doc.embedded_textures {
            if let Some(data) = base64_decode(&tex.base64_data) {
                self.textures.insert(
                    tex.id,
                    TextureBytes {
                        mime: tex.mime,
                        data,
                    },
                );
            }
        }
        self.history = CommandHistory::default();
        self.room_counter = self.rooms.len().max(1) as u32;
        self.mark_geometry_dirty();
        self.mark_furniture_mesh_dirty();
        self.mark_materials_dirty();
        self.refresh_collision_warnings();
        self.dirty = false;
        Ok(())
    }

    pub fn set_surface_finish(&mut self, room_id: RoomId, kind: SurfaceKind, to: SurfaceFinish) {
        let Some(room) = self.rooms.iter().find(|r| r.id == room_id) else {
            return;
        };
        let from = room.surface_finish(kind).clone();
        if from == to {
            return;
        }
        self.execute(EditCommand::SetSurfaceFinish {
            room_id,
            kind,
            from,
            to,
        });
    }

    /// Copy the selected wall's finish onto every wall of that same room (single undo step).
    pub fn apply_selected_wall_finish_to_all_walls(&mut self) -> bool {
        let Some(room_id) = self.editor.selected_room else {
            return false;
        };
        let Some(kind) = self.editor.selected_surface.filter(|k| k.is_wall()) else {
            return false;
        };
        let Some(room) = self.rooms.iter().find(|r| r.id == room_id) else {
            return false;
        };
        let finish = room.surface_finish(kind).clone();
        let changes: Vec<(SurfaceKind, SurfaceFinish, SurfaceFinish)> = SurfaceKind::WALLS
            .into_iter()
            .filter_map(|wall| {
                let from = room.surface_finish(wall).clone();
                if from == finish {
                    None
                } else {
                    Some((wall, from, finish.clone()))
                }
            })
            .collect();
        if changes.is_empty() {
            return false;
        }
        self.execute(EditCommand::SetSurfaceFinishBatch { room_id, changes });
        // Rebuild plan-solid tags so wall meshes resolve to this room's edges only.
        if self.plan_solids.is_some() {
            self.mark_geometry_dirty();
        }
        true
    }

    pub fn add_texture(&mut self, mime: String, data: Vec<u8>) -> String {
        let id = format!("tex_{}", uuid_v4_simple());
        self.textures
            .insert(id.clone(), TextureBytes { mime, data });
        self.mark_materials_dirty();
        self.dirty = true;
        id
    }

    pub fn select_surface(&mut self, room_id: RoomId, kind: SurfaceKind) {
        if self.rooms.iter().any(|r| r.id == room_id) {
            self.editor.select_surface(room_id, kind);
            self.mark_materials_dirty();
        }
    }

    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    pub fn create_room(&mut self) -> RoomId {
        self.room_counter += 1;
        let name = format!("Room {}", self.room_counter);
        let offset_x = self
            .rooms
            .iter()
            .map(|r| r.origin_x + r.width * 0.5 + 1.0)
            .fold(0.0_f32, f32::max);
        let room = Room::new(self.project.id, name)
            .with_default_openings()
            .with_origin(offset_x + Room::DEFAULT_WIDTH * 0.5, 0.0);
        let id = room.id;
        self.execute(EditCommand::CreateRoom { room });
        id
    }

    pub fn select_room(&mut self, id: RoomId) {
        if self.rooms.iter().any(|r| r.id == id) {
            self.editor.select_room(id);
            self.refresh_collision_warnings();
        }
    }

    /// Select a room and clear surface selection so the room wireframe outline is shown.
    pub fn select_room_for_focus(&mut self, id: RoomId) {
        self.select_room(id);
        self.editor.clear_surface_selection();
        self.mark_materials_dirty();
        self.pending_camera_focus = Some(CameraFocusTarget::Room(id));
    }

    pub fn focus_selected_surface(&mut self) {
        if let (Some(room_id), Some(kind)) =
            (self.editor.selected_room, self.editor.selected_surface)
        {
            self.pending_camera_focus = Some(CameraFocusTarget::Surface { room_id, kind });
        }
    }

    pub fn focus_furniture(&mut self, id: EntityId) {
        if self.furniture.iter().any(|f| f.id == id) {
            self.pending_camera_focus = Some(CameraFocusTarget::Furniture(id));
        }
    }

    pub fn set_selected_dimensions(
        &mut self,
        width: f32,
        depth: f32,
        height: f32,
    ) -> Result<(), domain::RoomError> {
        let Some(room) = self.selected_room() else {
            return Ok(());
        };
        let room_id = room.id;
        let from = (room.width, room.depth, room.height);
        // Validate via a temp clamp path
        let mut probe = room.clone();
        probe.set_dimensions(width, depth, height)?;
        let to = (probe.width, probe.depth, probe.height);
        if from == to {
            return Ok(());
        }
        self.execute(EditCommand::SetRoomDimensions { room_id, from, to });
        Ok(())
    }

    pub fn set_selected_name(&mut self, name: String) {
        let Some(id) = self.editor.selected_room else {
            return;
        };
        let Some(room) = self.rooms.iter().find(|r| r.id == id) else {
            return;
        };
        let from = room.name.clone();
        if from == name {
            return;
        }
        self.execute(EditCommand::SetRoomName {
            room_id: id,
            from,
            to: name,
        });
    }

    pub fn add_opening_to_selected(
        &mut self,
        kind: OpeningKind,
        wall: WallSide,
    ) -> Result<(), domain::RoomError> {
        let Some(room) = self.selected_room() else {
            return Ok(());
        };
        let room_id = room.id;
        let wall_len = room.wall_length(wall);
        let width = match kind {
            OpeningKind::Door => 0.9_f32,
            OpeningKind::Window => 1.2_f32,
        }
        .min(wall_len * 0.5)
        .max(0.5);
        let offset = ((wall_len - width) * 0.5).max(0.05);
        let opening = match kind {
            OpeningKind::Door => {
                let h = 2.1_f32.min(room.height - 0.05).max(0.8);
                Opening::door(wall, offset, width, h)
            }
            OpeningKind::Window => {
                let h = 1.2_f32.min(room.height - 1.0).max(0.5);
                Opening::window(wall, offset, width, h, 0.9_f32.min(room.height - h - 0.1))
            }
        };
        // Validate
        let mut probe = room.clone();
        probe.add_opening(opening.clone())?;
        self.execute(EditCommand::AddOpening { room_id, opening });
        Ok(())
    }

    pub fn remove_opening_from_selected(&mut self, id: EntityId) {
        let Some(room) = self.selected_room() else {
            return;
        };
        let room_id = room.id;
        let Some(opening) = room.openings.iter().find(|o| o.id == id).cloned() else {
            return;
        };
        self.execute(EditCommand::RemoveOpening { room_id, opening });
    }

    pub fn place_furniture(&mut self, def_id: &str) -> Option<EntityId> {
        let target_room = self
            .selected_furniture()
            .and_then(|f| {
                active_room_for_point(
                    Vec2::new(f.position.x, f.position.z),
                    f.room_id,
                    &self.rooms,
                )
            })
            .or_else(|| self.selected_room())
            .or_else(|| self.rooms.first())?;
        let room_id = target_room.id;
        let origin = Vec3::new(target_room.origin_x, 0.0, target_room.origin_z);
        let def = find_definition(&self.catalog, def_id)?.clone();
        let instance = FurnitureInstance::new(def.id.clone(), room_id, def.dimensions, origin);
        let id = instance.id;
        self.execute(EditCommand::PlaceFurniture { instance });
        Some(id)
    }

    /// Insert or replace a catalog definition (e.g. AI / manual furniture result).
    pub fn upsert_catalog_definition(&mut self, def: FurnitureDefinition) {
        if let Some(slot) = self.catalog.iter_mut().find(|d| d.id == def.id) {
            *slot = def;
        } else {
            self.catalog.push(def);
        }
        self.dirty = true;
    }

    pub fn place_catalog_definition(&mut self, def: FurnitureDefinition) -> Option<EntityId> {
        let id = def.id.clone();
        self.upsert_catalog_definition(def);
        self.place_furniture(&id)
    }

    /// Remove a user-added catalog entry (AI / manual / URL import). Built-ins are kept.
    /// Also deletes placed instances that reference the definition.
    pub fn remove_user_catalog_definition(&mut self, def_id: &str) -> bool {
        if is_builtin_definition_id(def_id) {
            return false;
        }
        if !self.catalog.iter().any(|d| d.id == def_id) {
            return false;
        }
        let instances: Vec<FurnitureInstance> = self
            .furniture
            .iter()
            .filter(|f| f.def_id == def_id)
            .cloned()
            .collect();
        for instance in instances {
            self.execute(EditCommand::DeleteFurniture { instance });
        }
        self.catalog.retain(|d| d.id != def_id);
        self.dirty = true;
        self.mark_furniture_mesh_dirty();
        true
    }

    pub fn select_furniture(&mut self, id: EntityId) {
        if self.furniture.iter().any(|f| f.id == id) {
            let had_surface = self.editor.selected_surface.is_some();
            self.editor.select_furniture(id);
            if had_surface {
                self.mark_materials_dirty();
            }
        }
    }

    pub fn toggle_furniture_selection(&mut self, id: EntityId) {
        if self.furniture.iter().any(|f| f.id == id) {
            let had_surface = self.editor.selected_surface.is_some();
            self.editor.toggle_furniture_selection(id);
            if had_surface && self.editor.selected_surface.is_none() {
                self.mark_materials_dirty();
            }
        }
    }

    pub fn clear_furniture_selection(&mut self) {
        self.editor.clear_selection();
    }

    /// Clear furniture, surface, and room selection (e.g. when entering Journey).
    pub fn clear_all_selection(&mut self) {
        let had_surface = self.editor.selected_surface.is_some();
        self.editor.clear_selection();
        self.editor.clear_surface_selection();
        self.editor.clear_room_selection();
        if had_surface {
            self.mark_materials_dirty();
        }
    }

    /// Move selected furniture (inspector); snaps and records undo (coalesced while dragging).
    pub fn move_selected_furniture(&mut self, x: f32, z: f32) {
        let Some(f) = self.selected_furniture() else {
            return;
        };
        let id = f.id;
        let half_w = f.dimensions.x * 0.5;
        let half_d = f.dimensions.z * 0.5;
        let (sx, sz) = self.apply_snap_xz(x, z, half_w, half_d, Some(id));
        let from = f.position;
        let to = Vec3::new(sx, 0.0, sz);
        if (from.x - to.x).abs() < 1e-5 && (from.z - to.z).abs() < 1e-5 {
            return;
        }
        self.execute(EditCommand::MoveFurniture { id, from, to });
    }

    /// Nudge selected furniture by a world-XZ delta (arrow keys). One undo step for multi-select.
    pub fn nudge_selected_furniture(&mut self, dx: f32, dz: f32) {
        if dx.abs() < 1e-8 && dz.abs() < 1e-8 {
            return;
        }
        let ids: Vec<EntityId> = if self.editor.selection.is_empty() {
            self.editor.selected_furniture.into_iter().collect()
        } else {
            self.editor.selection.clone()
        };
        if ids.is_empty() {
            return;
        }

        let mut moves: Vec<(EntityId, Vec3, Vec3)> = Vec::new();
        for id in ids {
            let Some(f) = self.furniture.iter().find(|f| f.id == id) else {
                continue;
            };
            let from = f.position;
            let to = Vec3::new(from.x + dx, 0.0, from.z + dz);
            if (from.x - to.x).abs() < 1e-5 && (from.z - to.z).abs() < 1e-5 {
                continue;
            }
            moves.push((id, from, to));
        }
        if moves.is_empty() {
            return;
        }
        if moves.len() == 1 {
            let (id, from, to) = moves[0];
            self.execute(EditCommand::MoveFurniture { id, from, to });
        } else {
            for (id, _, to) in &moves {
                if let Some(f) = self.furniture.iter_mut().find(|f| f.id == *id) {
                    f.set_position_xz(to.x, to.z);
                    if let Some(r) =
                        active_room_for_point(Vec2::new(to.x, to.z), f.room_id, &self.rooms)
                    {
                        f.room_id = r.id;
                    }
                }
            }
            self.mark_furniture_transform_dirty();
            self.refresh_collision_warnings();
            self.history.push(EditCommand::MoveFurnitureBatch { moves });
            self.dirty = true;
        }
    }

    /// Immediate move without undo (used during drag); finalize with `commit_move_batch`.
    pub fn preview_move_furniture(&mut self, id: EntityId, x: f32, z: f32) {
        if let Some(f) = self.furniture.iter_mut().find(|f| f.id == id) {
            f.set_position_xz(x, z);
            if let Some(r) = active_room_for_point(Vec2::new(x, z), f.room_id, &self.rooms) {
                f.room_id = r.id;
            }
            self.mark_furniture_transform_dirty();
            self.refresh_collision_warnings();
        }
    }

    pub fn commit_move_batch(&mut self, moves: Vec<(EntityId, Vec3, Vec3)>) {
        if moves.is_empty() {
            return;
        }
        if moves.iter().all(|(_, from, to)| from == to) {
            return;
        }
        // Positions already applied during drag — only record history.
        // Re-apply via execute would double-move; push history then ensure state matches `to`.
        for (id, _, to) in &moves {
            if let Some(f) = self.furniture.iter_mut().find(|f| f.id == *id) {
                f.set_position_xz(to.x, to.z);
                if let Some(r) =
                    active_room_for_point(Vec2::new(to.x, to.z), f.room_id, &self.rooms)
                {
                    f.room_id = r.id;
                }
            }
        }
        self.mark_furniture_transform_dirty();
        self.refresh_collision_warnings();
        if moves.len() == 1 {
            let (id, from, to) = moves[0];
            self.history
                .push(EditCommand::MoveFurniture { id, from, to });
        } else {
            self.history.push(EditCommand::MoveFurnitureBatch { moves });
        }
        self.dirty = true;
    }

    pub fn rotate_selected_furniture(&mut self, yaw: f32) {
        let Some(f) = self.selected_furniture() else {
            return;
        };
        let id = f.id;
        let from_yaw = f.yaw;
        if (from_yaw - yaw).abs() < 1e-5 {
            return;
        }
        self.execute(EditCommand::RotateFurniture {
            id,
            from_yaw,
            to_yaw: yaw,
        });
    }

    pub fn rotate_selected_by(&mut self, delta: f32) {
        let Some(f) = self.selected_furniture() else {
            return;
        };
        self.rotate_selected_furniture(f.yaw + delta);
    }

    pub fn set_selected_furniture_dimensions(&mut self, dimensions: Vec3) {
        let Some(f) = self.selected_furniture() else {
            return;
        };
        let id = f.id;
        let from = f.dimensions;
        let to = Vec3::new(
            dimensions.x.max(0.1),
            dimensions.y.max(0.1),
            dimensions.z.max(0.1),
        );
        if from == to {
            return;
        }
        self.execute(EditCommand::ResizeFurniture { id, from, to });
    }

    pub fn duplicate_selected_furniture(&mut self) -> Option<EntityId> {
        let copy = self.selected_furniture()?.duplicate();
        let id = copy.id;
        self.execute(EditCommand::PlaceFurniture { instance: copy });
        Some(id)
    }

    pub fn delete_selected_furniture(&mut self) {
        let ids: Vec<EntityId> = if self.editor.selection.is_empty() {
            self.editor.selected_furniture.into_iter().collect()
        } else {
            self.editor.selection.clone()
        };
        for id in ids {
            if let Some(instance) = self.furniture.iter().find(|f| f.id == id).cloned() {
                self.execute(EditCommand::DeleteFurniture { instance });
            }
        }
    }

    pub fn set_view_mode(&mut self, mode: ViewMode) {
        if self.editor.view_mode != mode {
            self.editor.view_mode = mode;
            self.dirty = true;
        }
    }

    pub fn toggle_view_mode(&mut self) {
        self.editor.view_mode = self.editor.view_mode.toggle();
        self.dirty = true;
    }
}

fn uuid_v4_simple() -> String {
    EntityId::new().to_string()
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let c = if chunk[2] == b'=' { 0 } else { val(chunk[2])? };
        let d = if chunk[3] == b'=' { 0 } else { val(chunk[3])? };
        let n = ((a as u32) << 18) | ((b as u32) << 12) | ((c as u32) << 6) | (d as u32);
        out.push(((n >> 16) & 255) as u8);
        if chunk[2] != b'=' {
            out.push(((n >> 8) & 255) as u8);
        }
        if chunk[3] != b'=' {
            out.push((n & 255) as u8);
        }
    }
    Some(out)
}
