//! Structured AI outputs (serde JSON) — never Bevy types.

use chrono::{DateTime, Utc};
use domain::{OpeningKind, WallSide};
use furniture::{ComplexityLevel, CompositeRecipe, FurnitureCategory};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type JobId = Uuid;
pub type FloorPlanUploadId = Uuid;

/// Which backend produced the analysis (never pretend mock is OpenAI).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisSource {
    #[default]
    Mock,
    OpenAi,
    Manual,
}

impl AnalysisSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mock => "mock",
            Self::OpenAi => "openai",
            Self::Manual => "manual",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    FloorPlanAnalyze,
    FurnitureAnalyze,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TokenUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
}

/// Raw opening proposal from the model (validated later).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedOpening {
    pub kind: OpeningKind,
    pub wall: WallSide,
    pub offset: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub sill_height: Option<f32>,
}

/// Raw room proposal from floor-plan analysis.
///
/// `origin_x` / `origin_z` are the **south-west corner** of the footprint (min X/Z).
/// Conversion to domain `Room` (center-based) happens in `proposal_to_rooms`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedRoom {
    pub name: String,
    pub width: f32,
    pub depth: f32,
    pub height: f32,
    #[serde(default)]
    pub origin_x: f32,
    #[serde(default)]
    pub origin_z: f32,
    #[serde(default)]
    pub openings: Vec<ProposedOpening>,
    /// Optional closed XZ polygon (meters). When set, preferred over width/depth box.
    #[serde(default)]
    pub footprint: Vec<[f32; 2]>,
    /// Optional 3D AABB of the room air volume `[min,max]` as `[x,y,z]`.
    #[serde(default)]
    pub solid: Option<ProposedAabb3>,
}

/// Axis-aligned 3D box in meters (Y-up, XZ floor).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedAabb3 {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProposedWallKind {
    #[default]
    Interior,
    Exterior,
    LoadBearing,
}

/// Mathematical wall solid: centerline on XZ + thickness + height.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedWallSolid {
    pub id: String,
    /// Centerline start `[x, z]` in meters.
    pub start: [f32; 2],
    /// Centerline end `[x, z]` in meters.
    pub end: [f32; 2],
    #[serde(default = "default_wall_thickness")]
    pub thickness: f32,
    #[serde(default = "default_wall_height")]
    pub height: f32,
    #[serde(default)]
    pub kind: ProposedWallKind,
    /// Optional room name / id this wall bounds.
    #[serde(default)]
    pub room: Option<String>,
}

fn default_wall_thickness() -> f32 {
    0.15
}
fn default_wall_height() -> f32 {
    2.5
}

/// Opening cut referenced to a wall solid (parametric along centerline).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedGeomOpening {
    pub id: String,
    pub wall_id: String,
    pub kind: OpeningKind,
    /// Distance in meters from `wall.start` along the centerline to the opening's leading edge.
    pub offset: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub sill_height: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProposedVolumeKind {
    #[default]
    RoomAir,
    Shaft,
    Structure,
}

/// Explicit 3D volume / bryła for reconstruction.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedVolume {
    pub id: String,
    #[serde(default)]
    pub kind: ProposedVolumeKind,
    #[serde(default)]
    pub room: Option<String>,
    pub aabb: ProposedAabb3,
}

/// Floor / ceiling slab polygon on XZ.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProposedSlab {
    pub id: String,
    #[serde(default)]
    pub room: Option<String>,
    /// Closed polygon `[x,z]` vertices (CCW preferred).
    pub polygon: Vec<[f32; 2]>,
    #[serde(default)]
    pub elevation: f32,
    #[serde(default = "default_slab_thickness")]
    pub thickness: f32,
}

fn default_slab_thickness() -> f32 {
    0.02
}

/// Full mathematical reconstruction payload from vision.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct PlanGeometry {
    #[serde(default)]
    pub walls: Vec<ProposedWallSolid>,
    #[serde(default)]
    pub openings: Vec<ProposedGeomOpening>,
    #[serde(default)]
    pub volumes: Vec<ProposedVolume>,
    #[serde(default)]
    pub slabs: Vec<ProposedSlab>,
}

impl PlanGeometry {
    pub fn is_empty(&self) -> bool {
        self.walls.is_empty()
            && self.openings.is_empty()
            && self.volumes.is_empty()
            && self.slabs.is_empty()
    }
}

/// Floor-plan reconstruction proposal (domain-bound after validation).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FloorPlanProposal {
    #[serde(default)]
    pub source: AnalysisSource,
    pub summary: String,
    pub rooms: Vec<ProposedRoom>,
    /// Mathematical solids: walls, openings, volumes, slabs.
    #[serde(default)]
    pub geometry: Option<PlanGeometry>,
    #[serde(default)]
    pub confidence: f32,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub usage: Option<TokenUsage>,
}

/// Furniture draft from vision / manual form — converted to `FurnitureDefinition`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FurnitureAnalysisDraft {
    pub id: String,
    pub name: String,
    pub category: FurnitureCategory,
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    #[serde(default)]
    pub recipe: Option<CompositeRecipe>,
    #[serde(default)]
    pub color: Option<[f32; 3]>,
    #[serde(default)]
    pub roughness: Option<f32>,
    #[serde(default)]
    pub complexity: Option<ComplexityLevel>,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FurnitureAnalysisResult {
    pub source: AnalysisSource,
    pub draft: FurnitureAnalysisDraft,
    #[serde(default)]
    pub usage: Option<TokenUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobStatus {
    pub id: JobId,
    pub kind: JobKind,
    pub state: JobState,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub floor_plan_id: Option<FloorPlanUploadId>,
    #[serde(default)]
    pub floor_plan_result: Option<FloorPlanProposal>,
    #[serde(default)]
    pub furniture_result: Option<FurnitureAnalysisResult>,
}

/// Image payload for providers (bytes stay on the server).
#[derive(Debug, Clone)]
pub struct ImageInput {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiServiceInfo {
    pub enabled: bool,
    pub provider: String,
    pub openai_configured: bool,
    pub mock_fallback: bool,
    pub max_upload_bytes: u64,
    pub notes: String,
}
