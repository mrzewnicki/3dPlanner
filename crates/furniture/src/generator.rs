//! Deterministic procedural furniture meshes. Bounding box must match dimensions.

use crate::definition::{CompositeRecipe, FurnitureDefinition, GeometrySpec, PrimitiveKind};
use geometry::MeshData;
use glam::Vec3;
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GenerateError {
    #[error("invalid dimensions")]
    InvalidDimensions,
    #[error("imported models are not generated procedurally: {0}")]
    ImportedUnsupported(String),
}

/// Generates furniture meshes. Pure / deterministic — no RNG, no Bevy.
pub struct FurnitureGenerator;

impl FurnitureGenerator {
    /// Build mesh for a catalog definition using its default dimensions.
    pub fn generate(def: &FurnitureDefinition) -> Result<MeshData, GenerateError> {
        Self::generate_sized(def, def.dimensions)
    }

    /// Build mesh stretched to the given bounding box (width X, height Y, depth Z).
    ///
    /// The resulting mesh sits on Y = 0 and fits inside `[-w/2,w/2] × [0,h] × [-d/2,d/2]`.
    /// Composite pieces include a thin bounds frame so the mesh AABB matches `dimensions`.
    pub fn generate_sized(
        def: &FurnitureDefinition,
        dimensions: Vec3,
    ) -> Result<MeshData, GenerateError> {
        Self::generate_sized_with_frame(def, dimensions, true)
    }

    /// Same as [`Self::generate_sized`], but `bounds_frame` can omit the AABB edge cage.
    ///
    /// Blueprint view passes `false` so only the furniture body is drawn.
    pub fn generate_sized_with_frame(
        def: &FurnitureDefinition,
        dimensions: Vec3,
        bounds_frame: bool,
    ) -> Result<MeshData, GenerateError> {
        let (w, h, d) = (dimensions.x, dimensions.y, dimensions.z);
        if w <= 0.0 || h <= 0.0 || d <= 0.0 {
            return Err(GenerateError::InvalidDimensions);
        }

        let mesh = match &def.geometry {
            GeometrySpec::Primitive { kind } => match kind {
                PrimitiveKind::Box => {
                    let mut m = MeshData::new();
                    m.push_box_on_floor(w, h, d);
                    m
                }
            },
            GeometrySpec::Composite { recipe } => {
                let mut m = build_recipe(*recipe, w, h, d, def.complexity);
                if bounds_frame {
                    ensure_bbox_frame(&mut m, w, h, d);
                }
                m
            }
            GeometrySpec::ImportedModel { path, .. } => {
                return Err(GenerateError::ImportedUnsupported(path.clone()));
            }
        };

        if bounds_frame || matches!(def.geometry, GeometrySpec::Primitive { .. }) {
            debug_assert!(
                bbox_matches(&mesh, w, h, d, 0.05),
                "generated furniture bbox must match dimensions"
            );
        }
        Ok(mesh)
    }
}

fn bbox_matches(mesh: &MeshData, w: f32, h: f32, d: f32, eps: f32) -> bool {
    let Some((min, max)) = mesh.bounds() else {
        return false;
    };
    let size = max - min;
    (size.x - w).abs() <= eps
        && (size.y - h).abs() <= eps
        && (size.z - d).abs() <= eps
        && min.y.abs() <= eps
}

fn build_recipe(
    recipe: CompositeRecipe,
    w: f32,
    h: f32,
    d: f32,
    complexity: crate::definition::ComplexityLevel,
) -> MeshData {
    use crate::definition::ComplexityLevel;
    let detail = !matches!(complexity, ComplexityLevel::Low);
    let high = matches!(complexity, ComplexityLevel::High);

    match recipe {
        CompositeRecipe::Sofa => sofa(w, h, d, detail, high),
        CompositeRecipe::Armchair => armchair(w, h, d, detail, high),
        CompositeRecipe::Bed => bed(w, h, d, detail, high),
        CompositeRecipe::DiningTable | CompositeRecipe::CoffeeTable | CompositeRecipe::Desk => {
            table(w, h, d, detail, high)
        }
        CompositeRecipe::Wardrobe | CompositeRecipe::Cabinet => storage(w, h, d, detail),
        CompositeRecipe::Bookshelf => bookshelf(w, h, d, detail),
        CompositeRecipe::TvStand => tv_stand(w, h, d, detail),
        CompositeRecipe::DiningChair => dining_chair(w, h, d, detail),
        CompositeRecipe::OfficeChair => office_chair(w, h, d, detail),
        CompositeRecipe::KitchenCounter => kitchen_counter(w, h, d, detail, high),
        CompositeRecipe::KitchenSink => kitchen_sink(w, h, d, detail, high),
        CompositeRecipe::Fridge => fridge(w, h, d, detail, high),
        CompositeRecipe::Stove => stove(w, h, d, detail, high),
        CompositeRecipe::KitchenIsland => kitchen_island(w, h, d, detail, high),
        CompositeRecipe::Bathtub => bathtub(w, h, d, detail, high),
        CompositeRecipe::Shower => shower(w, h, d, detail, high),
        CompositeRecipe::BathroomVanity => bathroom_vanity(w, h, d, detail, high),
        CompositeRecipe::Toilet => toilet(w, h, d, detail, high),
        CompositeRecipe::WashingMachine => washing_machine(w, h, d, detail, high),
    }
}

/// Box helper in normalized unit cube [0,1]^3 then mapped to furniture bounds.
fn part(
    mesh: &mut MeshData,
    w: f32,
    h: f32,
    d: f32,
    nx0: f32,
    ny0: f32,
    nz0: f32,
    nx1: f32,
    ny1: f32,
    nz1: f32,
) {
    let min = Vec3::new(-w * 0.5 + nx0 * w, ny0 * h, -d * 0.5 + nz0 * d);
    let max = Vec3::new(-w * 0.5 + nx1 * w, ny1 * h, -d * 0.5 + nz1 * d);
    mesh.push_box(min, max);
}

fn sofa(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Seat base
    part(&mut m, w, h, d, 0.0, 0.0, 0.05, 1.0, 0.42, 0.95);
    // Backrest
    part(&mut m, w, h, d, 0.0, 0.35, 0.78, 1.0, 1.0, 1.0);
    // Arms
    part(&mut m, w, h, d, 0.0, 0.35, 0.05, 0.12, 0.72, 0.95);
    part(&mut m, w, h, d, 0.88, 0.35, 0.05, 1.0, 0.72, 0.95);
    if detail {
        // Cushion strip
        part(&mut m, w, h, d, 0.14, 0.42, 0.12, 0.86, 0.52, 0.72);
    }
    if high {
        // Seat seam + back cushions
        part(&mut m, w, h, d, 0.14, 0.40, 0.10, 0.48, 0.50, 0.70);
        part(&mut m, w, h, d, 0.52, 0.40, 0.10, 0.86, 0.50, 0.70);
        part(&mut m, w, h, d, 0.12, 0.55, 0.80, 0.48, 0.95, 0.98);
        part(&mut m, w, h, d, 0.52, 0.55, 0.80, 0.88, 0.95, 0.98);
    }
    // Legs
    part(&mut m, w, h, d, 0.05, 0.0, 0.08, 0.12, 0.08, 0.15);
    part(&mut m, w, h, d, 0.88, 0.0, 0.08, 0.95, 0.08, 0.15);
    part(&mut m, w, h, d, 0.05, 0.0, 0.85, 0.12, 0.08, 0.92);
    part(&mut m, w, h, d, 0.88, 0.0, 0.85, 0.95, 0.08, 0.92);
    m
}

fn armchair(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    part(&mut m, w, h, d, 0.1, 0.0, 0.05, 0.9, 0.4, 0.85);
    part(&mut m, w, h, d, 0.1, 0.35, 0.75, 0.9, 1.0, 1.0);
    part(&mut m, w, h, d, 0.0, 0.3, 0.05, 0.12, 0.7, 0.9);
    part(&mut m, w, h, d, 0.88, 0.3, 0.05, 1.0, 0.7, 0.9);
    if detail {
        part(&mut m, w, h, d, 0.15, 0.4, 0.1, 0.85, 0.48, 0.7);
    }
    if high {
        part(&mut m, w, h, d, 0.18, 0.48, 0.78, 0.82, 0.92, 0.98);
    }
    m
}

fn bed(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Mattress / platform
    part(&mut m, w, h, d, 0.0, 0.15, 0.0, 1.0, 0.55, 1.0);
    // Frame base
    part(&mut m, w, h, d, 0.0, 0.0, 0.0, 1.0, 0.18, 1.0);
    // Headboard (+Z end)
    part(&mut m, w, h, d, 0.0, 0.15, 0.88, 1.0, 1.0, 1.0);
    if detail {
        // Pillows
        part(&mut m, w, h, d, 0.08, 0.55, 0.72, 0.45, 0.72, 0.92);
        part(&mut m, w, h, d, 0.55, 0.55, 0.72, 0.92, 0.72, 0.92);
    }
    if high {
        // Footboard accent
        part(&mut m, w, h, d, 0.05, 0.15, 0.0, 0.95, 0.35, 0.06);
    }
    m
}

fn table(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Top
    part(&mut m, w, h, d, 0.0, 0.88, 0.0, 1.0, 1.0, 1.0);
    if high {
        // Apron under top
        part(&mut m, w, h, d, 0.04, 0.78, 0.04, 0.96, 0.88, 0.96);
    }
    let leg = if detail { 0.06 } else { 0.08 };
    // Four legs
    part(
        &mut m,
        w,
        h,
        d,
        0.05,
        0.0,
        0.05,
        0.05 + leg,
        0.88,
        0.05 + leg,
    );
    part(
        &mut m,
        w,
        h,
        d,
        0.95 - leg,
        0.0,
        0.05,
        0.95,
        0.88,
        0.05 + leg,
    );
    part(
        &mut m,
        w,
        h,
        d,
        0.05,
        0.0,
        0.95 - leg,
        0.05 + leg,
        0.88,
        0.95,
    );
    part(
        &mut m,
        w,
        h,
        d,
        0.95 - leg,
        0.0,
        0.95 - leg,
        0.95,
        0.88,
        0.95,
    );
    m
}

fn storage(w: f32, h: f32, d: f32, detail: bool) -> MeshData {
    let mut m = MeshData::new();
    // Body
    part(&mut m, w, h, d, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
    if detail {
        // Door seam hint (thin inset front)
        part(&mut m, w, h, d, 0.48, 0.08, 0.0, 0.52, 0.92, 0.02);
        // Handle
        part(&mut m, w, h, d, 0.42, 0.45, 0.0, 0.46, 0.55, 0.04);
    }
    m
}

fn bookshelf(w: f32, h: f32, d: f32, detail: bool) -> MeshData {
    let mut m = MeshData::new();
    // Outer shell: sides + top + bottom + back
    part(&mut m, w, h, d, 0.0, 0.0, 0.0, 0.06, 1.0, 1.0);
    part(&mut m, w, h, d, 0.94, 0.0, 0.0, 1.0, 1.0, 1.0);
    part(&mut m, w, h, d, 0.0, 0.0, 0.0, 1.0, 0.05, 1.0);
    part(&mut m, w, h, d, 0.0, 0.95, 0.0, 1.0, 1.0, 1.0);
    part(&mut m, w, h, d, 0.0, 0.0, 0.9, 1.0, 1.0, 1.0);
    if detail {
        // Shelves
        for t in [0.25_f32, 0.5, 0.75] {
            part(&mut m, w, h, d, 0.06, t - 0.02, 0.05, 0.94, t + 0.02, 0.9);
        }
    } else {
        part(&mut m, w, h, d, 0.06, 0.48, 0.05, 0.94, 0.52, 0.9);
    }
    m
}

fn tv_stand(w: f32, h: f32, d: f32, detail: bool) -> MeshData {
    let mut m = MeshData::new();
    part(&mut m, w, h, d, 0.0, 0.15, 0.0, 1.0, 1.0, 1.0);
    part(&mut m, w, h, d, 0.05, 0.0, 0.1, 0.12, 0.15, 0.2);
    part(&mut m, w, h, d, 0.88, 0.0, 0.1, 0.95, 0.15, 0.2);
    part(&mut m, w, h, d, 0.05, 0.0, 0.8, 0.12, 0.15, 0.9);
    part(&mut m, w, h, d, 0.88, 0.0, 0.8, 0.95, 0.15, 0.9);
    if detail {
        part(&mut m, w, h, d, 0.48, 0.25, 0.0, 0.52, 0.9, 0.05);
    }
    m
}

fn dining_chair(w: f32, h: f32, d: f32, detail: bool) -> MeshData {
    let mut m = MeshData::new();
    // Seat
    part(&mut m, w, h, d, 0.05, 0.42, 0.05, 0.95, 0.5, 0.85);
    // Back
    part(&mut m, w, h, d, 0.1, 0.45, 0.78, 0.9, 1.0, 0.95);
    // Legs
    let leg = 0.08;
    part(
        &mut m,
        w,
        h,
        d,
        0.08,
        0.0,
        0.08,
        0.08 + leg,
        0.42,
        0.08 + leg,
    );
    part(
        &mut m,
        w,
        h,
        d,
        0.84,
        0.0,
        0.08,
        0.84 + leg,
        0.42,
        0.08 + leg,
    );
    part(
        &mut m,
        w,
        h,
        d,
        0.08,
        0.0,
        0.72,
        0.08 + leg,
        0.42,
        0.72 + leg,
    );
    part(
        &mut m,
        w,
        h,
        d,
        0.84,
        0.0,
        0.72,
        0.84 + leg,
        0.42,
        0.72 + leg,
    );
    if detail {
        part(&mut m, w, h, d, 0.15, 0.7, 0.8, 0.85, 0.78, 0.9);
    }
    m
}

fn office_chair(w: f32, h: f32, d: f32, detail: bool) -> MeshData {
    let mut m = MeshData::new();
    part(&mut m, w, h, d, 0.1, 0.4, 0.15, 0.9, 0.5, 0.85);
    part(&mut m, w, h, d, 0.15, 0.48, 0.7, 0.85, 1.0, 0.95);
    // Pedestal
    part(&mut m, w, h, d, 0.42, 0.08, 0.42, 0.58, 0.42, 0.58);
    // Base cross
    part(&mut m, w, h, d, 0.05, 0.0, 0.42, 0.95, 0.08, 0.58);
    part(&mut m, w, h, d, 0.42, 0.0, 0.05, 0.58, 0.08, 0.95);
    if detail {
        part(&mut m, w, h, d, 0.05, 0.45, 0.2, 0.12, 0.65, 0.75);
        part(&mut m, w, h, d, 0.88, 0.45, 0.2, 0.95, 0.65, 0.75);
    }
    m
}

fn kitchen_counter(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Recessed plinth / toe-kick
    part(&mut m, w, h, d, 0.02, 0.0, 0.10, 0.98, 0.10, 0.98);
    // Cabinet carcass
    part(&mut m, w, h, d, 0.01, 0.10, 0.04, 0.99, 0.90, 1.0);
    // Overhanging countertop slab
    part(&mut m, w, h, d, 0.0, 0.90, 0.0, 1.0, 0.96, 1.0);
    // Rear backsplash lip
    part(&mut m, w, h, d, 0.0, 0.96, 0.93, 1.0, 1.0, 1.0);
    if detail {
        // Two cabinet door panels on front (-Z)
        part(&mut m, w, h, d, 0.03, 0.13, 0.01, 0.49, 0.72, 0.04);
        part(&mut m, w, h, d, 0.51, 0.13, 0.01, 0.97, 0.72, 0.04);
        // Top drawer fronts
        part(&mut m, w, h, d, 0.03, 0.74, 0.01, 0.49, 0.88, 0.04);
        part(&mut m, w, h, d, 0.51, 0.74, 0.01, 0.97, 0.88, 0.04);
    }
    if high {
        // Handles
        part(&mut m, w, h, d, 0.20, 0.80, 0.0, 0.32, 0.83, 0.02);
        part(&mut m, w, h, d, 0.68, 0.80, 0.0, 0.80, 0.83, 0.02);
        part(&mut m, w, h, d, 0.44, 0.52, 0.0, 0.47, 0.66, 0.02);
        part(&mut m, w, h, d, 0.53, 0.52, 0.0, 0.56, 0.66, 0.02);
    }
    m
}

fn kitchen_sink(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Recessed plinth
    part(&mut m, w, h, d, 0.02, 0.0, 0.10, 0.98, 0.09, 0.98);
    // Lower cabinet body (up to basin bottom)
    part(&mut m, w, h, d, 0.01, 0.09, 0.04, 0.99, 0.64, 1.0);
    // Upper surround walls around recessed sink basin
    part(&mut m, w, h, d, 0.0, 0.64, 0.0, 0.14, 0.86, 1.0);
    part(&mut m, w, h, d, 0.86, 0.64, 0.0, 1.0, 0.86, 1.0);
    part(&mut m, w, h, d, 0.14, 0.64, 0.0, 0.86, 0.86, 0.15);
    part(&mut m, w, h, d, 0.14, 0.64, 0.80, 0.86, 0.86, 1.0);
    // Faucet base & tall neck at rear of sink (+Z)
    part(&mut m, w, h, d, 0.46, 0.86, 0.83, 0.54, 1.0, 0.90);
    part(&mut m, w, h, d, 0.46, 0.95, 0.62, 0.54, 1.0, 0.86);
    if detail {
        // Under-sink cabinet doors
        part(&mut m, w, h, d, 0.04, 0.12, 0.01, 0.48, 0.61, 0.04);
        part(&mut m, w, h, d, 0.52, 0.12, 0.01, 0.96, 0.61, 0.04);
    }
    if high {
        // Sink divider or drain board ribs + door handles
        part(&mut m, w, h, d, 0.43, 0.44, 0.0, 0.46, 0.56, 0.02);
        part(&mut m, w, h, d, 0.54, 0.44, 0.0, 0.57, 0.56, 0.02);
        part(&mut m, w, h, d, 0.55, 0.88, 0.84, 0.63, 0.91, 0.88);
    }
    m
}

fn fridge(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Leveling feet
    part(&mut m, w, h, d, 0.05, 0.0, 0.06, 0.18, 0.03, 0.18);
    part(&mut m, w, h, d, 0.82, 0.0, 0.06, 0.95, 0.03, 0.18);
    part(&mut m, w, h, d, 0.05, 0.0, 0.82, 0.18, 0.03, 0.94);
    part(&mut m, w, h, d, 0.82, 0.0, 0.82, 0.95, 0.03, 0.94);
    // Main insulated cabinet
    part(&mut m, w, h, d, 0.0, 0.03, 0.08, 1.0, 1.0, 1.0);
    // Lower freezer door (-Z front)
    part(&mut m, w, h, d, 0.01, 0.04, 0.02, 0.99, 0.36, 0.08);
    // Upper refrigerator door (-Z front)
    part(&mut m, w, h, d, 0.01, 0.38, 0.02, 0.99, 0.99, 0.08);
    if detail {
        // Vertical handles on left side of doors
        part(&mut m, w, h, d, 0.06, 0.44, 0.0, 0.11, 0.86, 0.03);
        part(&mut m, w, h, d, 0.06, 0.12, 0.0, 0.11, 0.31, 0.03);
    }
    if high {
        // Top hinge cap & dispenser recess accent
        part(&mut m, w, h, d, 0.78, 0.98, 0.03, 0.96, 1.0, 0.18);
        part(&mut m, w, h, d, 0.62, 0.56, 0.01, 0.86, 0.72, 0.03);
    }
    m
}

fn stove(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Feet
    part(&mut m, w, h, d, 0.04, 0.0, 0.06, 0.16, 0.05, 0.18);
    part(&mut m, w, h, d, 0.84, 0.0, 0.06, 0.96, 0.05, 0.18);
    part(&mut m, w, h, d, 0.04, 0.0, 0.82, 0.16, 0.05, 0.94);
    part(&mut m, w, h, d, 0.84, 0.0, 0.82, 0.96, 0.05, 0.94);
    // Range body
    part(&mut m, w, h, d, 0.0, 0.05, 0.05, 1.0, 0.92, 1.0);
    // Cooktop slab
    part(&mut m, w, h, d, 0.0, 0.92, 0.02, 1.0, 0.96, 1.0);
    // Rear guard lip
    part(&mut m, w, h, d, 0.0, 0.96, 0.92, 1.0, 1.0, 1.0);
    // 4 burners on cooktop
    part(&mut m, w, h, d, 0.14, 0.96, 0.16, 0.40, 0.99, 0.42);
    part(&mut m, w, h, d, 0.60, 0.96, 0.16, 0.86, 0.99, 0.42);
    part(&mut m, w, h, d, 0.14, 0.96, 0.54, 0.40, 0.99, 0.80);
    part(&mut m, w, h, d, 0.60, 0.96, 0.54, 0.86, 0.99, 0.80);
    if detail {
        // Oven door frame + handle bar
        part(&mut m, w, h, d, 0.06, 0.16, 0.02, 0.94, 0.78, 0.05);
        part(&mut m, w, h, d, 0.14, 0.72, 0.0, 0.86, 0.76, 0.03);
    }
    if high {
        // Oven window + control knobs along front strip
        part(&mut m, w, h, d, 0.18, 0.26, 0.01, 0.82, 0.64, 0.03);
        for kx in [0.16_f32, 0.32, 0.48, 0.64, 0.80] {
            part(&mut m, w, h, d, kx, 0.83, 0.01, kx + 0.05, 0.88, 0.05);
        }
    }
    m
}

fn kitchen_island(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Waterfall side panels reaching floor
    part(&mut m, w, h, d, 0.0, 0.0, 0.02, 0.05, 0.92, 0.98);
    part(&mut m, w, h, d, 0.95, 0.0, 0.02, 1.0, 0.92, 0.98);
    // Base cabinet block (recessed on +Z side for barstool overhang)
    part(&mut m, w, h, d, 0.05, 0.0, 0.04, 0.95, 0.92, 0.74);
    // Thick overhanging island countertop
    part(&mut m, w, h, d, 0.0, 0.92, 0.0, 1.0, 1.0, 1.0);
    if detail {
        // Three cabinet bays on working side (-Z)
        part(&mut m, w, h, d, 0.07, 0.10, 0.01, 0.35, 0.72, 0.04);
        part(&mut m, w, h, d, 0.37, 0.10, 0.01, 0.63, 0.72, 0.04);
        part(&mut m, w, h, d, 0.65, 0.10, 0.01, 0.93, 0.72, 0.04);
        // Top drawer band
        part(&mut m, w, h, d, 0.07, 0.75, 0.01, 0.93, 0.89, 0.04);
    }
    if high {
        // Drawer pulls
        for hx in [0.17_f32, 0.46, 0.75] {
            part(&mut m, w, h, d, hx, 0.80, 0.0, hx + 0.08, 0.84, 0.02);
        }
    }
    m
}

fn bathtub(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Tub bottom base
    part(&mut m, w, h, d, 0.02, 0.0, 0.03, 0.98, 0.22, 0.97);
    // Four perimeter tub walls forming an open basin
    part(&mut m, w, h, d, 0.0, 0.22, 0.0, 0.10, 0.88, 1.0);
    part(&mut m, w, h, d, 0.90, 0.22, 0.0, 1.0, 0.88, 1.0);
    part(&mut m, w, h, d, 0.10, 0.22, 0.0, 0.90, 0.88, 0.12);
    part(&mut m, w, h, d, 0.10, 0.22, 0.88, 0.90, 0.88, 1.0);
    // Faucet pillar + spout on +X rim end
    part(&mut m, w, h, d, 0.91, 0.88, 0.44, 0.97, 1.0, 0.56);
    part(&mut m, w, h, d, 0.82, 0.94, 0.46, 0.92, 1.0, 0.54);
    if detail {
        // Rolled outer rim lip
        part(&mut m, w, h, d, 0.0, 0.82, 0.0, 1.0, 0.89, 0.13);
        part(&mut m, w, h, d, 0.0, 0.82, 0.87, 1.0, 0.89, 1.0);
    }
    if high {
        // Sloped headrest cushion on -X end
        part(&mut m, w, h, d, 0.04, 0.72, 0.22, 0.16, 0.92, 0.78);
    }
    m
}

fn shower(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Low shower tray with perimeter curb
    part(&mut m, w, h, d, 0.0, 0.0, 0.0, 1.0, 0.05, 1.0);
    part(&mut m, w, h, d, 0.0, 0.05, 0.0, 1.0, 0.08, 0.07);
    part(&mut m, w, h, d, 0.0, 0.05, 0.93, 1.0, 0.08, 1.0);
    part(&mut m, w, h, d, 0.0, 0.05, 0.07, 0.07, 0.08, 0.93);
    part(&mut m, w, h, d, 0.93, 0.05, 0.07, 1.0, 0.08, 0.93);
    // Back wall panel (+Z) and side wall panel (+X)
    part(&mut m, w, h, d, 0.0, 0.08, 0.95, 1.0, 1.0, 1.0);
    part(&mut m, w, h, d, 0.95, 0.08, 0.0, 1.0, 1.0, 0.95);
    // Front/left glass enclosure frame posts & top rail (-X and -Z)
    part(&mut m, w, h, d, 0.0, 0.08, 0.0, 0.05, 1.0, 0.05);
    part(&mut m, w, h, d, 0.0, 0.96, 0.0, 1.0, 1.0, 0.05);
    part(&mut m, w, h, d, 0.0, 0.96, 0.05, 0.05, 1.0, 0.95);
    if detail {
        // Shower riser column on back wall + overhead rain head
        part(&mut m, w, h, d, 0.47, 0.42, 0.90, 0.53, 0.94, 0.95);
        part(&mut m, w, h, d, 0.36, 0.91, 0.64, 0.64, 0.94, 0.90);
        // Glass door vertical mullion & handle
        part(&mut m, w, h, d, 0.48, 0.08, 0.01, 0.51, 0.96, 0.04);
    }
    if high {
        part(&mut m, w, h, d, 0.42, 0.44, 0.0, 0.45, 0.58, 0.03);
        part(&mut m, w, h, d, 0.38, 0.46, 0.88, 0.62, 0.50, 0.94);
    }
    m
}

fn bathroom_vanity(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Corner legs reaching floor
    part(&mut m, w, h, d, 0.02, 0.0, 0.04, 0.10, 0.18, 0.14);
    part(&mut m, w, h, d, 0.90, 0.0, 0.04, 0.98, 0.18, 0.14);
    part(&mut m, w, h, d, 0.02, 0.0, 0.86, 0.10, 0.18, 0.96);
    part(&mut m, w, h, d, 0.90, 0.0, 0.86, 0.98, 0.18, 0.96);
    // Floating-style vanity cabinet body
    part(&mut m, w, h, d, 0.01, 0.18, 0.03, 0.99, 0.74, 1.0);
    // Integrated ceramic basin surround rims
    part(&mut m, w, h, d, 0.0, 0.74, 0.0, 0.14, 0.86, 1.0);
    part(&mut m, w, h, d, 0.86, 0.74, 0.0, 1.0, 0.86, 1.0);
    part(&mut m, w, h, d, 0.14, 0.74, 0.0, 0.86, 0.86, 0.16);
    part(&mut m, w, h, d, 0.14, 0.74, 0.78, 0.86, 0.86, 1.0);
    // Basin mixer tap at rear (+Z)
    part(&mut m, w, h, d, 0.46, 0.86, 0.80, 0.54, 1.0, 0.90);
    part(&mut m, w, h, d, 0.46, 0.94, 0.62, 0.54, 1.0, 0.84);
    if detail {
        // Two wide vanity drawers on front (-Z)
        part(&mut m, w, h, d, 0.04, 0.21, 0.0, 0.96, 0.45, 0.03);
        part(&mut m, w, h, d, 0.04, 0.48, 0.0, 0.96, 0.72, 0.03);
    }
    if high {
        // Recessed horizontal drawer pulls
        part(&mut m, w, h, d, 0.32, 0.41, 0.0, 0.68, 0.44, 0.02);
        part(&mut m, w, h, d, 0.32, 0.68, 0.0, 0.68, 0.71, 0.02);
    }
    m
}

fn toilet(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Ceramic pedestal foot
    part(&mut m, w, h, d, 0.20, 0.0, 0.16, 0.80, 0.42, 0.92);
    // Forward bowl (-Z front)
    part(&mut m, w, h, d, 0.06, 0.34, 0.0, 0.94, 0.50, 0.72);
    // Seat & lid rim
    part(&mut m, w, h, d, 0.04, 0.50, 0.02, 0.96, 0.55, 0.68);
    // Rear cistern / water tank (+Z back)
    part(&mut m, w, h, d, 0.02, 0.46, 0.66, 0.98, 0.94, 1.0);
    // Cistern lid
    part(&mut m, w, h, d, 0.0, 0.94, 0.64, 1.0, 0.98, 1.0);
    // Dual-flush button on top
    part(&mut m, w, h, d, 0.38, 0.98, 0.78, 0.62, 1.0, 0.88);
    if detail {
        // Recessed bowl cavity rim (front/sides/back around bowl top)
        part(&mut m, w, h, d, 0.12, 0.55, 0.06, 0.88, 0.57, 0.18);
        part(&mut m, w, h, d, 0.12, 0.55, 0.52, 0.88, 0.57, 0.64);
    }
    if high {
        part(&mut m, w, h, d, 0.12, 0.55, 0.18, 0.24, 0.57, 0.52);
        part(&mut m, w, h, d, 0.76, 0.55, 0.18, 0.88, 0.57, 0.52);
    }
    m
}

fn washing_machine(w: f32, h: f32, d: f32, detail: bool, high: bool) -> MeshData {
    let mut m = MeshData::new();
    // Leveling feet
    part(&mut m, w, h, d, 0.05, 0.0, 0.08, 0.18, 0.03, 0.20);
    part(&mut m, w, h, d, 0.82, 0.0, 0.08, 0.95, 0.03, 0.20);
    part(&mut m, w, h, d, 0.05, 0.0, 0.80, 0.18, 0.03, 0.92);
    part(&mut m, w, h, d, 0.82, 0.0, 0.80, 0.95, 0.03, 0.92);
    // Main appliance cabinet + top worktop
    part(&mut m, w, h, d, 0.0, 0.03, 0.06, 1.0, 0.96, 1.0);
    part(&mut m, w, h, d, 0.0, 0.96, 0.04, 1.0, 1.0, 1.0);
    // Front drum door bezel ring (-Z front)
    part(&mut m, w, h, d, 0.20, 0.22, 0.0, 0.80, 0.30, 0.06);
    part(&mut m, w, h, d, 0.20, 0.66, 0.0, 0.80, 0.74, 0.06);
    part(&mut m, w, h, d, 0.20, 0.30, 0.0, 0.28, 0.66, 0.06);
    part(&mut m, w, h, d, 0.72, 0.30, 0.0, 0.80, 0.66, 0.06);
    if detail {
        // Control panel fascia + rotary program dial
        part(&mut m, w, h, d, 0.02, 0.82, 0.02, 0.98, 0.95, 0.06);
        part(&mut m, w, h, d, 0.44, 0.85, 0.0, 0.56, 0.93, 0.03);
        // Detergent drawer inset on top-left
        part(&mut m, w, h, d, 0.05, 0.84, 0.01, 0.34, 0.93, 0.03);
    }
    if high {
        // Recessed drum glass center + door handle tab
        part(&mut m, w, h, d, 0.28, 0.30, 0.03, 0.72, 0.66, 0.06);
        part(&mut m, w, h, d, 0.73, 0.44, 0.0, 0.79, 0.54, 0.02);
    }
    m
}

/// Thin axis-aligned frame at the exact bounding box so size is authoritative.
fn ensure_bbox_frame(mesh: &mut MeshData, w: f32, h: f32, d: f32) {
    let t = 0.002_f32;
    let hw = w * 0.5;
    let hd = d * 0.5;
    // Bottom perimeter
    mesh.push_box(Vec3::new(-hw, 0.0, -hd), Vec3::new(hw, t, -hd + t));
    mesh.push_box(Vec3::new(-hw, 0.0, hd - t), Vec3::new(hw, t, hd));
    mesh.push_box(Vec3::new(-hw, 0.0, -hd), Vec3::new(-hw + t, t, hd));
    mesh.push_box(Vec3::new(hw - t, 0.0, -hd), Vec3::new(hw, t, hd));
    // Top perimeter
    mesh.push_box(Vec3::new(-hw, h - t, -hd), Vec3::new(hw, h, -hd + t));
    mesh.push_box(Vec3::new(-hw, h - t, hd - t), Vec3::new(hw, h, hd));
    mesh.push_box(Vec3::new(-hw, h - t, -hd), Vec3::new(-hw + t, h, hd));
    mesh.push_box(Vec3::new(hw - t, h - t, -hd), Vec3::new(hw, h, hd));
    // Vertical corners
    mesh.push_box(Vec3::new(-hw, 0.0, -hd), Vec3::new(-hw + t, h, -hd + t));
    mesh.push_box(Vec3::new(hw - t, 0.0, -hd), Vec3::new(hw, h, -hd + t));
    mesh.push_box(Vec3::new(-hw, 0.0, hd - t), Vec3::new(-hw + t, h, hd));
    mesh.push_box(Vec3::new(hw - t, 0.0, hd - t), Vec3::new(hw, h, hd));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::default_library;

    #[test]
    fn all_library_items_match_bbox() {
        for def in default_library() {
            let mesh = FurnitureGenerator::generate(&def).unwrap();
            let (min, max) = mesh.bounds().unwrap();
            let size = max - min;
            assert!(
                (size.x - def.dimensions.x).abs() < 0.05,
                "{} width {} vs {}",
                def.id,
                size.x,
                def.dimensions.x
            );
            assert!(
                (size.y - def.dimensions.y).abs() < 0.05,
                "{} height",
                def.id
            );
            assert!((size.z - def.dimensions.z).abs() < 0.05, "{} depth", def.id);
            assert!(min.y.abs() < 0.05, "{} not on floor", def.id);

            // Verify frameless mesh sits on floor and is non-empty; Kitchen/Bathroom recipes also fill full bounds
            let body_mesh =
                FurnitureGenerator::generate_sized_with_frame(&def, def.dimensions, false).unwrap();
            let (bmin, bmax) = body_mesh.bounds().unwrap();
            let bsize = bmax - bmin;
            assert!(bmin.y.abs() < 0.05, "{} frameless not on floor", def.id);
            if matches!(
                def.category,
                crate::definition::FurnitureCategory::Kitchen
                    | crate::definition::FurnitureCategory::Bathroom
            ) {
                assert!(
                    (bsize.x - def.dimensions.x).abs() < 0.05,
                    "{} frameless width {} vs {}",
                    def.id,
                    bsize.x,
                    def.dimensions.x
                );
                assert!(
                    (bsize.y - def.dimensions.y).abs() < 0.05,
                    "{} frameless height {} vs {}",
                    def.id,
                    bsize.y,
                    def.dimensions.y
                );
                assert!(
                    (bsize.z - def.dimensions.z).abs() < 0.05,
                    "{} frameless depth {} vs {}",
                    def.id,
                    bsize.z,
                    def.dimensions.z
                );
            }
        }
    }

    #[test]
    fn resize_is_deterministic_and_matches() {
        let def = default_library()
            .into_iter()
            .find(|d| d.id == "sofa")
            .unwrap();
        let dims = Vec3::new(2.5, 0.9, 1.0);
        let a = FurnitureGenerator::generate_sized(&def, dims).unwrap();
        let b = FurnitureGenerator::generate_sized(&def, dims).unwrap();
        assert_eq!(a.positions.len(), b.positions.len());
        assert_eq!(a.indices, b.indices);
        let (min, max) = a.bounds().unwrap();
        let size = max - min;
        assert!((size.x - dims.x).abs() < 0.05);
        assert!((size.y - dims.y).abs() < 0.05);
        assert!((size.z - dims.z).abs() < 0.05);
    }
}
