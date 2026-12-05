//! Versioned, Bevy-free project serialization (JSON).

use domain::{EntityId, Project, ProjectId, Room, RoomId, WallSide, now_utc};
use editor::{SnapSettings, ViewMode};
use floorplan::PlanSolidWall;
use furniture::{FurnitureDefinition, FurnitureInstance};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Bump when the on-disk / API schema changes incompatibly.
pub const PROJECT_FORMAT_VERSION: u32 = 1;

/// Supported format versions for load validation.
pub const SUPPORTED_FORMAT_VERSIONS: &[u32] = &[1];

/// Reference to an external asset (model, texture, …). No GPU handles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRef {
    pub id: String,
    /// Logical kind: `"model"`, `"texture"`, `"other"`.
    pub kind: String,
    /// Storage-relative path or URI (filesystem key / future S3 key).
    pub path: String,
}

/// Texture bytes embedded in the project JSON (Decorate uploads).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddedTexture {
    pub id: String,
    /// MIME type, e.g. `image/png` or `image/jpeg`.
    pub mime: String,
    /// Base64-encoded image bytes.
    pub base64_data: String,
}

/// Editor / viewport preferences persisted with the project (no runtime handles).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneConfig {
    pub view_mode: ViewMode,
    pub snap: SnapSettings,
    pub selected_room: Option<RoomId>,
    /// Camera look-at on the floor plane (x, y, z); y typically 0.
    pub camera_focus: [f32; 3],
    /// Hide south wall in 3D for interior readability.
    #[serde(default = "default_wall_cutaway")]
    pub wall_cutaway: bool,
    /// Geometric wall face that points toward true north (default: +Z / North).
    #[serde(default = "default_north_face")]
    pub north_face: WallSide,
    /// Local time of day in hours `[0, 24)` for sun lighting (default afternoon).
    #[serde(default = "default_time_of_day")]
    pub time_of_day: f32,
    /// When false, scene sun/fill are off (flat ambient only); time of day is ignored.
    #[serde(default = "default_lighting_enabled")]
    pub lighting_enabled: bool,
    /// Optional architectural wall segments (with openings) reconstructed from a floor plan.
    #[serde(default)]
    pub plan_walls: Vec<PlanSolidWall>,
    /// Optional floor slab polygons `[x, z]` reconstructed from a floor plan.
    #[serde(default)]
    pub plan_slabs: Vec<Vec<[f32; 2]>>,
}

fn default_wall_cutaway() -> bool {
    true
}

fn default_north_face() -> WallSide {
    WallSide::North
}

fn default_time_of_day() -> f32 {
    14.0
}

fn default_lighting_enabled() -> bool {
    true
}

impl Default for SceneConfig {
    fn default() -> Self {
        Self {
            view_mode: ViewMode::Perspective3D,
            snap: SnapSettings::default(),
            selected_room: None,
            camera_focus: [0.0, 0.0, 0.0],
            wall_cutaway: true,
            north_face: default_north_face(),
            time_of_day: default_time_of_day(),
            lighting_enabled: default_lighting_enabled(),
            plan_walls: Vec::new(),
            plan_slabs: Vec::new(),
        }
    }
}

/// Full project payload for save / load / REST. Independent of Bevy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectDocument {
    pub format_version: u32,
    pub project: Project,
    pub rooms: Vec<Room>,
    pub furniture: Vec<FurnitureInstance>,
    /// Definitions referenced by instances (and any extras the author embedded).
    pub furniture_definitions: Vec<FurnitureDefinition>,
    pub scene_config: SceneConfig,
    #[serde(default)]
    pub asset_refs: Vec<AssetRef>,
    /// Uploaded surface textures (base64), keyed by id in finishes.
    #[serde(default)]
    pub embedded_textures: Vec<EmbeddedTexture>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DocumentError {
    #[error("unsupported format version {0} (supported: 1)")]
    UnsupportedVersion(u32),
    #[error("project id mismatch between envelope and metadata")]
    ProjectIdMismatch,
    #[error("room `{0}` listed on project but missing from rooms array")]
    MissingRoom(RoomId),
    #[error("furniture `{0}` references unknown room `{1}`")]
    FurnitureRoomMissing(EntityId, RoomId),
    #[error("furniture `{0}` references unknown definition `{1}`")]
    FurnitureDefMissing(EntityId, String),
    #[error("duplicate room id `{0}`")]
    DuplicateRoom(RoomId),
    #[error("duplicate furniture id `{0}`")]
    DuplicateFurniture(EntityId),
    #[error("invalid JSON: {0}")]
    Json(String),
}

impl ProjectDocument {
    pub fn new(project: Project) -> Self {
        Self {
            format_version: PROJECT_FORMAT_VERSION,
            project,
            rooms: Vec::new(),
            furniture: Vec::new(),
            furniture_definitions: Vec::new(),
            scene_config: SceneConfig::default(),
            asset_refs: Vec::new(),
            embedded_textures: Vec::new(),
        }
    }

    pub fn touch(&mut self) {
        self.project.touch();
    }

    pub fn id(&self) -> ProjectId {
        self.project.id
    }

    /// Structural validation before persist / after load.
    pub fn validate(&self) -> Result<(), DocumentError> {
        if !SUPPORTED_FORMAT_VERSIONS.contains(&self.format_version) {
            return Err(DocumentError::UnsupportedVersion(self.format_version));
        }

        let mut seen_rooms = std::collections::HashSet::new();
        for room in &self.rooms {
            if room.project_id != self.project.id {
                return Err(DocumentError::ProjectIdMismatch);
            }
            if !seen_rooms.insert(room.id) {
                return Err(DocumentError::DuplicateRoom(room.id));
            }
        }

        for id in &self.project.room_ids {
            if !seen_rooms.contains(id) {
                return Err(DocumentError::MissingRoom(*id));
            }
        }

        let def_ids: std::collections::HashSet<&str> = self
            .furniture_definitions
            .iter()
            .map(|d| d.id.as_str())
            .collect();

        let mut seen_furniture = std::collections::HashSet::new();
        for f in &self.furniture {
            if !seen_furniture.insert(f.id) {
                return Err(DocumentError::DuplicateFurniture(f.id));
            }
            if !seen_rooms.contains(&f.room_id) {
                return Err(DocumentError::FurnitureRoomMissing(f.id, f.room_id));
            }
            if !def_ids.contains(f.def_id.as_str()) {
                return Err(DocumentError::FurnitureDefMissing(f.id, f.def_id.clone()));
            }
        }

        if let Some(sel) = self.scene_config.selected_room {
            if !seen_rooms.contains(&sel) {
                return Err(DocumentError::MissingRoom(sel));
            }
        }

        Ok(())
    }

    pub fn to_json_string(&self) -> Result<String, DocumentError> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|e| DocumentError::Json(e.to_string()))
    }

    pub fn to_json_value(&self) -> Result<serde_json::Value, DocumentError> {
        self.validate()?;
        serde_json::to_value(self).map_err(|e| DocumentError::Json(e.to_string()))
    }

    pub fn from_json_str(s: &str) -> Result<Self, DocumentError> {
        let doc: Self = serde_json::from_str(s).map_err(|e| DocumentError::Json(e.to_string()))?;
        doc.validate()?;
        Ok(doc)
    }

    pub fn from_json_value(value: serde_json::Value) -> Result<Self, DocumentError> {
        let doc: Self =
            serde_json::from_value(value).map_err(|e| DocumentError::Json(e.to_string()))?;
        doc.validate()?;
        Ok(doc)
    }

    /// Rebuild `project.room_ids` from the rooms array (canonical order).
    pub fn sync_room_ids(&mut self) {
        self.project.room_ids = self.rooms.iter().map(|r| r.id).collect();
        self.project.updated_at = now_utc();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use furniture::default_library;
    use glam::Vec3;

    fn sample_doc() -> ProjectDocument {
        let mut project = Project::new("Test");
        let room = Room::new(project.id, "Living").with_default_openings();
        project.add_room(&room);
        let defs = default_library();
        let sofa = defs.iter().find(|d| d.id == "sofa").unwrap();
        let instance = FurnitureInstance::new(
            sofa.id.clone(),
            room.id,
            sofa.dimensions,
            Vec3::new(room.origin_x, 0.0, room.origin_z),
        );
        let mut doc = ProjectDocument::new(project);
        doc.rooms.push(room);
        doc.furniture.push(instance);
        doc.furniture_definitions = defs;
        doc.scene_config.selected_room = doc.rooms.first().map(|r| r.id);
        doc
    }

    #[test]
    fn roundtrip_json() {
        let doc = sample_doc();
        let json = doc.to_json_string().unwrap();
        let loaded = ProjectDocument::from_json_str(&json).unwrap();
        assert_eq!(loaded.project.name, "Test");
        assert_eq!(loaded.rooms.len(), 1);
        assert_eq!(loaded.furniture.len(), 1);
        assert_eq!(loaded.format_version, PROJECT_FORMAT_VERSION);
    }

    #[test]
    fn rejects_bad_version() {
        let mut doc = sample_doc();
        doc.format_version = 99;
        assert!(matches!(
            doc.validate(),
            Err(DocumentError::UnsupportedVersion(99))
        ));
    }

    #[test]
    fn rejects_missing_def() {
        let mut doc = sample_doc();
        doc.furniture_definitions.clear();
        assert!(matches!(
            doc.validate(),
            Err(DocumentError::FurnitureDefMissing(_, _))
        ));
    }
}
