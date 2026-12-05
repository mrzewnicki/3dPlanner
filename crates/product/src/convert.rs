//! Convert [`ProductInfo`] → [`FurnitureDefinition`].

use crate::error::ProductError;
use crate::parse::category_from_text;
use crate::types::ProductInfo;
use furniture::{
    ComplexityLevel, CompositeRecipe, FurnitureCategory, FurnitureDefinition, GeometrySpec,
    MaterialSpec,
};
use glam::Vec3;

pub fn product_to_definition(info: &ProductInfo) -> Result<FurnitureDefinition, ProductError> {
    let name = info
        .name
        .as_ref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ProductError::Incomplete("product name missing — enter manually".into()))?;

    let width = info.width_m.unwrap_or(0.8).clamp(0.2, 4.0);
    let height = info.height_m.unwrap_or(0.8).clamp(0.2, 3.0);
    let depth = info.depth_m.unwrap_or(0.8).clamp(0.2, 4.0);

    let category = info.category.unwrap_or_else(|| {
        category_from_text(&format!(
            "{name} {} {}",
            info.description.as_deref().unwrap_or(""),
            info.category_hint.as_deref().unwrap_or("")
        ))
    });

    let recipe = recipe_for_category(category, &name);
    let mat_name = info
        .materials_text
        .clone()
        .unwrap_or_else(|| "primary".into());
    let id = slugify(&name);

    Ok(FurnitureDefinition {
        id,
        name,
        category,
        dimensions: Vec3::new(width, height, depth),
        geometry: GeometrySpec::Composite { recipe },
        materials: vec![MaterialSpec::solid(mat_name, [0.55, 0.42, 0.30], 0.75)],
        complexity: ComplexityLevel::Medium,
        product_url: Some(info.url.clone()),
        brand: info.brand.clone(),
        description: info.description.clone(),
        image_urls: info.image_urls.clone(),
    })
}

/// Always produce a definition, filling gaps with defaults for review UI.
pub fn product_to_definition_lenient(info: &ProductInfo) -> FurnitureDefinition {
    let mut patched = info.clone();
    if patched
        .name
        .as_ref()
        .map(|s| s.trim().is_empty())
        .unwrap_or(true)
    {
        patched.name = Some("Imported product".into());
    }
    patched.width_m = Some(patched.width_m.unwrap_or(0.8));
    patched.height_m = Some(patched.height_m.unwrap_or(0.8));
    patched.depth_m = Some(patched.depth_m.unwrap_or(0.8));
    product_to_definition(&patched).expect("lenient conversion")
}

fn recipe_for_category(cat: FurnitureCategory, name: &str) -> CompositeRecipe {
    let n = name.to_ascii_lowercase();
    match cat {
        FurnitureCategory::Seating if n.contains("sofa") => CompositeRecipe::Sofa,
        FurnitureCategory::Seating if n.contains("office") => CompositeRecipe::OfficeChair,
        FurnitureCategory::Seating if n.contains("dining") => CompositeRecipe::DiningChair,
        FurnitureCategory::Seating => CompositeRecipe::Armchair,
        FurnitureCategory::Table if n.contains("coffee") => CompositeRecipe::CoffeeTable,
        FurnitureCategory::Table => CompositeRecipe::DiningTable,
        FurnitureCategory::Sleeping => CompositeRecipe::Bed,
        FurnitureCategory::Storage if n.contains("wardrobe") => CompositeRecipe::Wardrobe,
        FurnitureCategory::Storage if n.contains("book") => CompositeRecipe::Bookshelf,
        FurnitureCategory::Storage => CompositeRecipe::Cabinet,
        FurnitureCategory::Desk => CompositeRecipe::Desk,
        FurnitureCategory::Media => CompositeRecipe::TvStand,
        FurnitureCategory::Kitchen if n.contains("fridge") || n.contains("refrigerator") => {
            CompositeRecipe::Fridge
        }
        FurnitureCategory::Kitchen
            if n.contains("stove") || n.contains("oven") || n.contains("cook") =>
        {
            CompositeRecipe::Stove
        }
        FurnitureCategory::Kitchen if n.contains("sink") => CompositeRecipe::KitchenSink,
        FurnitureCategory::Kitchen if n.contains("island") => CompositeRecipe::KitchenIsland,
        FurnitureCategory::Kitchen => CompositeRecipe::KitchenCounter,
        FurnitureCategory::Bathroom if n.contains("tub") || n.contains("bath") && !n.contains("vanity") && !n.contains("cabinet") => {
            CompositeRecipe::Bathtub
        }
        FurnitureCategory::Bathroom if n.contains("shower") => CompositeRecipe::Shower,
        FurnitureCategory::Bathroom if n.contains("toilet") || n.contains("wc") => {
            CompositeRecipe::Toilet
        }
        FurnitureCategory::Bathroom if n.contains("wash") => CompositeRecipe::WashingMachine,
        FurnitureCategory::Bathroom if n.contains("cabinet") => CompositeRecipe::Cabinet,
        FurnitureCategory::Bathroom => CompositeRecipe::BathroomVanity,
    }
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_matches('_').to_string();
    if out.is_empty() {
        "imported_product".into()
    } else {
        out
    }
}
