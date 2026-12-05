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
fn stainless() -> MaterialSpec {
    MaterialSpec::metal("stainless_steel", [0.74, 0.76, 0.79], 0.28)
}
fn ceramic() -> MaterialSpec {
    MaterialSpec::solid("ceramic", [0.93, 0.94, 0.96], 0.18)
}
fn countertop_stone() -> MaterialSpec {
    MaterialSpec::solid("stone_countertop", [0.26, 0.27, 0.29], 0.35)
}
fn cabinet_matte(color: [f32; 3]) -> MaterialSpec {
    MaterialSpec::solid("cabinet_matte", color, 0.55)
}
fn glass_frame() -> MaterialSpec {
    MaterialSpec::solid("tinted_glass", [0.76, 0.84, 0.88], 0.15)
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
        // Kitchen presets
        def(
            "kitchen_counter",
            "Kitchen counter",
            FurnitureCategory::Kitchen,
            Vec3::new(1.20, 0.90, 0.60),
            CompositeRecipe::KitchenCounter,
            vec![cabinet_matte([0.86, 0.85, 0.82]), countertop_stone()],
            ComplexityLevel::High,
        ),
        def(
            "kitchen_sink",
            "Kitchen sink unit",
            FurnitureCategory::Kitchen,
            Vec3::new(0.80, 0.90, 0.60),
            CompositeRecipe::KitchenSink,
            vec![cabinet_matte([0.86, 0.85, 0.82]), stainless()],
            ComplexityLevel::High,
        ),
        def(
            "fridge",
            "Refrigerator",
            FurnitureCategory::Kitchen,
            Vec3::new(0.70, 1.85, 0.70),
            CompositeRecipe::Fridge,
            vec![stainless(), metal()],
            ComplexityLevel::High,
        ),
        def(
            "stove",
            "Stove & oven",
            FurnitureCategory::Kitchen,
            Vec3::new(0.60, 0.90, 0.60),
            CompositeRecipe::Stove,
            vec![stainless(), countertop_stone()],
            ComplexityLevel::High,
        ),
        def(
            "kitchen_island",
            "Kitchen island",
            FurnitureCategory::Kitchen,
            Vec3::new(1.60, 0.90, 0.90),
            CompositeRecipe::KitchenIsland,
            vec![cabinet_matte([0.24, 0.30, 0.36]), wood()],
            ComplexityLevel::High,
        ),
        // Bathroom presets
        def(
            "bathtub",
            "Bathtub",
            FurnitureCategory::Bathroom,
            Vec3::new(1.70, 0.60, 0.75),
            CompositeRecipe::Bathtub,
            vec![ceramic(), stainless()],
            ComplexityLevel::High,
        ),
        def(
            "shower",
            "Shower cabin",
            FurnitureCategory::Bathroom,
            Vec3::new(0.90, 2.00, 0.90),
            CompositeRecipe::Shower,
            vec![glass_frame(), stainless()],
            ComplexityLevel::High,
        ),
        def(
            "bathroom_vanity",
            "Bathroom vanity",
            FurnitureCategory::Bathroom,
            Vec3::new(0.80, 0.85, 0.50),
            CompositeRecipe::BathroomVanity,
            vec![wood(), ceramic()],
            ComplexityLevel::High,
        ),
        def(
            "toilet",
            "Toilet",
            FurnitureCategory::Bathroom,
            Vec3::new(0.40, 0.80, 0.65),
            CompositeRecipe::Toilet,
            vec![ceramic(), stainless()],
            ComplexityLevel::High,
        ),
        def(
            "washing_machine",
            "Washing machine",
            FurnitureCategory::Bathroom,
            Vec3::new(0.60, 0.85, 0.60),
            CompositeRecipe::WashingMachine,
            vec![ceramic(), metal()],
            ComplexityLevel::High,
        ),
        def(
            "bathroom_cabinet",
            "Bathroom tall cabinet",
            FurnitureCategory::Bathroom,
            Vec3::new(0.40, 1.80, 0.35),
            CompositeRecipe::Cabinet,
            vec![cabinet_matte([0.90, 0.91, 0.93]), stainless()],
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
