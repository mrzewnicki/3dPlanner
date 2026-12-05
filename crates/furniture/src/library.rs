//! Built-in furniture catalog.

use crate::definition::{
    ComplexityLevel, CompositeRecipe, FurnitureCategory, FurnitureDefinition, GeometrySpec,
    MaterialSpec,
};
use glam::Vec3;

fn wood() -> MaterialSpec {
    MaterialSpec::solid("wood", [0.55, 0.38, 0.22], 0.7)
}
fn fabric(color: [f32; 3]) -> MaterialSpec {
    MaterialSpec::solid("fabric", color, 0.85)
}
fn metal() -> MaterialSpec {
    MaterialSpec::metal("metal", [0.35, 0.35, 0.38], 0.35)
}

fn def(
    id: &str,
    name: &str,
    category: FurnitureCategory,
    dims: Vec3,
    recipe: CompositeRecipe,
    materials: Vec<MaterialSpec>,
    complexity: ComplexityLevel,
) -> FurnitureDefinition {
    FurnitureDefinition {
        id: id.to_string(),
        name: name.to_string(),
        category,
        dimensions: dims,
        geometry: GeometrySpec::Composite { recipe },
        materials,
        complexity,
        product_url: None,
        brand: None,
        description: None,
        image_urls: Vec::new(),
    }
}

/// Initial Phase 3 library (stable ids).
pub fn default_library() -> Vec<FurnitureDefinition> {
    vec![
        def(
            "sofa",
            "Sofa",
            FurnitureCategory::Seating,
            Vec3::new(2.2, 0.85, 0.90),
            CompositeRecipe::Sofa,
            vec![fabric([0.25, 0.32, 0.45]), wood()],
            ComplexityLevel::High,
        ),
        def(
            "armchair",
            "Armchair",
            FurnitureCategory::Seating,
            Vec3::new(0.90, 0.90, 0.85),
            CompositeRecipe::Armchair,
            vec![fabric([0.45, 0.28, 0.25]), wood()],
            ComplexityLevel::High,
        ),
        def(
            "bed_single",
            "Single bed",
            FurnitureCategory::Sleeping,
            Vec3::new(1.00, 0.55, 2.00),
            CompositeRecipe::Bed,
            vec![fabric([0.85, 0.85, 0.88]), wood()],
            ComplexityLevel::High,
        ),
        def(
            "bed_double",
            "Double bed",
            FurnitureCategory::Sleeping,
            Vec3::new(1.60, 0.55, 2.00),
            CompositeRecipe::Bed,
            vec![fabric([0.85, 0.85, 0.88]), wood()],
            ComplexityLevel::High,
        ),
        def(
            "dining_table",
            "Dining table",
            FurnitureCategory::Table,
            Vec3::new(1.60, 0.75, 0.90),
            CompositeRecipe::DiningTable,
            vec![wood()],
            ComplexityLevel::High,
        ),
        def(
            "coffee_table",
            "Coffee table",
            FurnitureCategory::Table,
            Vec3::new(1.00, 0.40, 0.60),
            CompositeRecipe::CoffeeTable,
            vec![wood()],
            ComplexityLevel::Medium,
        ),
        def(
            "desk",
            "Desk",
            FurnitureCategory::Desk,
            Vec3::new(1.40, 0.75, 0.70),
            CompositeRecipe::Desk,
            vec![wood(), metal()],
            ComplexityLevel::High,
        ),
        def(
            "wardrobe",
            "Wardrobe",
            FurnitureCategory::Storage,
            Vec3::new(1.20, 2.10, 0.60),
            CompositeRecipe::Wardrobe,
            vec![wood()],
            ComplexityLevel::Medium,
        ),
        def(
            "cabinet",
            "Cabinet",
            FurnitureCategory::Storage,
            Vec3::new(1.00, 0.90, 0.40),
            CompositeRecipe::Cabinet,
            vec![wood()],
            ComplexityLevel::Low,
        ),
        def(
            "bookshelf",
            "Bookshelf",
            FurnitureCategory::Storage,
            Vec3::new(0.80, 1.80, 0.30),
            CompositeRecipe::Bookshelf,
            vec![wood()],
            ComplexityLevel::Medium,
        ),
        def(
            "tv_stand",
            "TV stand",
            FurnitureCategory::Media,
            Vec3::new(1.50, 0.50, 0.40),
            CompositeRecipe::TvStand,
            vec![wood(), metal()],
            ComplexityLevel::Low,
        ),
        def(
            "dining_chair",
            "Dining chair",
            FurnitureCategory::Seating,
            Vec3::new(0.45, 0.95, 0.50),
            CompositeRecipe::DiningChair,
            vec![wood(), fabric([0.7, 0.7, 0.72])],
            ComplexityLevel::Medium,
        ),
        def(
            "office_chair",
            "Office chair",
            FurnitureCategory::Seating,
            Vec3::new(0.60, 1.10, 0.60),
            CompositeRecipe::OfficeChair,
            vec![fabric([0.15, 0.15, 0.18]), metal()],
            ComplexityLevel::Medium,
        ),
    ]
}

pub fn find_definition<'a>(
    library: &'a [FurnitureDefinition],
    id: &str,
) -> Option<&'a FurnitureDefinition> {
    library.iter().find(|d| d.id == id)
}

/// Built-in catalog ids from [`default_library`] (not user/AI/import additions).
pub fn is_builtin_definition_id(id: &str) -> bool {
    default_library().iter().any(|d| d.id == id)
}
