//! Furniture catalog definitions (Bevy-free).

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Stable catalog key (e.g. `"sofa"`, `"bed_double"`).
pub type FurnitureDefId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FurnitureCategory {
    Seating,
    Table,
    Sleeping,
    Storage,
    Desk,
    Media,
    Kitchen,
    Bathroom,
}

impl FurnitureCategory {
    pub const ALL: [Self; 8] = [
        Self::Seating,
        Self::Table,
        Self::Sleeping,
        Self::Storage,
        Self::Desk,
        Self::Media,
        Self::Kitchen,
        Self::Bathroom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Seating => "Seating",
            Self::Table => "Table",
            Self::Sleeping => "Sleeping",
            Self::Storage => "Storage",
            Self::Desk => "Desk",
            Self::Media => "Media",
            Self::Kitchen => "Kitchen",
            Self::Bathroom => "Bathroom",
        }
    }
}

/// Procedural detail budget for the generator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComplexityLevel {
    #[default]
    Low,
    Medium,
    High,
}

impl ComplexityLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialSpec {
    pub name: String,
    /// sRGB 0–1
    pub color: [f32; 3],
    pub roughness: f32,
    #[serde(default)]
    pub metallic: f32,
}

impl MaterialSpec {
    pub fn solid(name: impl Into<String>, color: [f32; 3], roughness: f32) -> Self {
        Self {
            name: name.into(),
            color,
            roughness,
            metallic: 0.0,
        }
    }

    pub fn metal(name: impl Into<String>, color: [f32; 3], roughness: f32) -> Self {
        Self {
            name: name.into(),
            color,
            roughness,
            metallic: 0.65,
        }
    }
}

/// Simplified collision approximation metadata for an imported 3D model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImportedCollisionShape {
    /// Oriented 2D floor bounding box derived from `dimensions` + `yaw` (default).
    BoundingBox,
    /// 2D convex hull polygon in normalized local XZ space (meters, centered at X=0, Z=0).
    ConvexFootprint { hull_xz: Vec<[f32; 2]> },
}

/// Serializable geometry description. Generator interprets this + dimensions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GeometrySpec {
    /// Single box filling the bounding dimensions.
    Primitive { kind: PrimitiveKind },
    /// Named procedural recipe (sofa, chair, …) built from boxes.
    Composite { recipe: CompositeRecipe },
    /// Validated & normalized glTF/GLB asset stored in `AssetStore`.
    ImportedModel {
        /// Storage key relative to `AssetStore` (e.g. `furniture-assets/<id>/optimized-model.glb`).
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asset_id: Option<String>,
        /// Natural unscaled mesh extents `[width_x, height_y, depth_z]` before scaling.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        natural_bounds: Option<[f32; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale_mode: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        collision: Option<ImportedCollisionShape>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thumbnail_path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sha256: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimitiveKind {
    Box,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompositeRecipe {
    Sofa,
    Armchair,
    Bed,
    DiningTable,
    CoffeeTable,
    Desk,
    Wardrobe,
    Cabinet,
    Bookshelf,
    TvStand,
    DiningChair,
    OfficeChair,
    KitchenCounter,
    KitchenSink,
    Fridge,
    Stove,
    KitchenIsland,
    Bathtub,
    Shower,
    BathroomVanity,
    Toilet,
    WashingMachine,
}

/// Catalog entry. Dimensions are default sizes in meters (width X, height Y, depth Z).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FurnitureDefinition {
    pub id: FurnitureDefId,
    pub name: String,
    pub category: FurnitureCategory,
    /// Default bounding box size in meters (X, Y, Z).
    pub dimensions: Vec3,
    pub geometry: GeometrySpec,
    pub materials: Vec<MaterialSpec>,
    pub complexity: ComplexityLevel,
    /// Source product page (Phase 7 URL import).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub image_urls: Vec<String>,
}

impl FurnitureDefinition {
    pub fn width(&self) -> f32 {
        self.dimensions.x
    }
    pub fn height(&self) -> f32 {
        self.dimensions.y
    }
    pub fn depth(&self) -> f32 {
        self.dimensions.z
    }
}
