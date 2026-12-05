//! Furniture catalog, instances, and procedural generator (no Bevy).

mod definition;
mod generator;
mod instance;
mod library;

pub use definition::{
    ComplexityLevel, CompositeRecipe, FurnitureCategory, FurnitureDefId, FurnitureDefinition,
    GeometrySpec, ImportedCollisionShape, MaterialSpec, PrimitiveKind,
};
pub use generator::{FurnitureGenerator, GenerateError};
pub use instance::FurnitureInstance;
pub use library::{default_library, find_definition, is_builtin_definition_id};

/// Backward-compatible alias used by older scene stubs.
#[deprecated(note = "use FurnitureDefinition")]
pub type FurnitureDef = FurnitureDefinition;
