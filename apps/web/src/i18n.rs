//! UI localization via rust-i18n (`locales/en.yml`, `locales/pl.yml`).
//!
//! Domain crates keep English `label()` helpers; map those enums to keys here at the web UI edge.

use bevy::prelude::Resource;
use calculators::{CutoutKind, SurfacePreset, TilePattern, TileShape};
use domain::{OpeningKind, SurfaceKind, WallSide};
use furniture::FurnitureCategory;
use geometry::SunPeriod;
use print::PrintMode;
use std::path::PathBuf;

const LOCALE_META_KEY: &str = "interior-designer-meta:locale";
const LOCALE_FILE: &str = "ui-locale.txt";
pub const LOCALE_PL: &str = "pl";
pub const LOCALE_EN: &str = "en";

#[derive(Debug, Clone, Resource)]
pub struct AppLocale {
    pub code: String,
}

impl Default for AppLocale {
    fn default() -> Self {
        Self {
            code: LOCALE_PL.to_string(),
        }
    }
}

impl AppLocale {
    pub fn load() -> Self {
        let code = load_saved_locale().unwrap_or_else(|| LOCALE_PL.to_string());
        let locale = Self { code };
        locale.apply();
        locale
    }

    pub fn apply(&self) {
        rust_i18n::set_locale(&self.code);
    }

    pub fn set_and_persist(&mut self, code: &str) {
        let normalized = if code.eq_ignore_ascii_case(LOCALE_EN) {
            LOCALE_EN
        } else {
            LOCALE_PL
        };
        if self.code == normalized {
            return;
        }
        self.code = normalized.to_string();
        self.apply();
        save_locale(normalized);
    }

    pub fn is_pl(&self) -> bool {
        self.code == LOCALE_PL
    }
}

/// Translate a key using the active locale (fallback: en).
#[inline]
pub fn t(key: &str) -> String {
    rust_i18n::t!(key).to_string()
}

/// Translate with `%{name}` interpolation (rust-i18n style).
pub fn t_args(key: &str, args: &[(&str, &str)]) -> String {
    let mut out = t(key);
    for (name, value) in args {
        out = out.replace(&format!("%{{{name}}}"), value);
    }
    out
}

pub fn t_fmt(key: &str, name: &str, value: impl ToString) -> String {
    t_args(key, &[(name, &value.to_string())])
}

fn prefs_dir() -> PathBuf {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Ok(dir) = std::env::var("PLANNER_PROJECTS_DIR") {
            let trimmed = dir.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
    }
    PathBuf::from("data/projects")
}

fn load_saved_locale() -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let raw = std::fs::read_to_string(prefs_dir().join(LOCALE_FILE)).ok()?;
        normalize_locale_code(raw.trim())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let window = web_sys::window()?;
        let storage = window.local_storage().ok()??;
        let raw = storage.get_item(LOCALE_META_KEY).ok()??;
        normalize_locale_code(raw.trim())
    }
}

fn save_locale(code: &str) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let dir = prefs_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join(LOCALE_FILE), code.as_bytes());
    }
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(window) = web_sys::window()
            && let Ok(Some(storage)) = window.local_storage()
        {
            let _ = storage.set_item(LOCALE_META_KEY, code);
        }
    }
}

fn normalize_locale_code(raw: &str) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "en" | "en-us" | "en-gb" => Some(LOCALE_EN.to_string()),
        "pl" | "pl-pl" => Some(LOCALE_PL.to_string()),
        _ => None,
    }
}

// --- Domain enum → localized labels (web UI edge only) ---

pub fn surface_kind_label(kind: SurfaceKind, north_face: WallSide) -> String {
    match kind {
        SurfaceKind::Floor => t("surface.floor"),
        SurfaceKind::Ceiling => t("surface.ceiling"),
        SurfaceKind::Wall(side) => {
            let dir = cardinal_label(side.true_cardinal(north_face));
            t_args("surface.wall", &[("dir", &dir)])
        }
    }
}

pub fn cardinal_label(side: WallSide) -> String {
    match side {
        WallSide::North => t("cardinal.north"),
        WallSide::South => t("cardinal.south"),
        WallSide::East => t("cardinal.east"),
        WallSide::West => t("cardinal.west"),
    }
}

pub fn wall_edge_label(side: WallSide) -> String {
    match side {
        WallSide::South => t("wall.edge.south"),
        WallSide::North => t("wall.edge.north"),
        WallSide::West => t("wall.edge.west"),
        WallSide::East => t("wall.edge.east"),
    }
}

pub fn opening_kind_label(kind: OpeningKind) -> String {
    match kind {
        OpeningKind::Door => t("opening.door"),
        OpeningKind::Window => t("opening.window"),
    }
}

pub fn furniture_category_label(cat: FurnitureCategory) -> String {
    match cat {
        FurnitureCategory::Seating => t("furniture.seating"),
        FurnitureCategory::Table => t("furniture.table"),
        FurnitureCategory::Sleeping => t("furniture.sleeping"),
        FurnitureCategory::Storage => t("furniture.storage"),
        FurnitureCategory::Desk => t("furniture.desk"),
        FurnitureCategory::Media => t("furniture.media"),
        FurnitureCategory::Kitchen => t("furniture.kitchen"),
        FurnitureCategory::Bathroom => t("furniture.bathroom"),
    }
}

pub fn sun_period_label(period: SunPeriod) -> String {
    match period {
        SunPeriod::Night => t("sun.night"),
        SunPeriod::Dawn => t("sun.dawn"),
        SunPeriod::Day => t("sun.day"),
        SunPeriod::Dusk => t("sun.dusk"),
    }
}

pub fn print_mode_label(mode: PrintMode) -> String {
    match mode {
        PrintMode::Vector => t("export.print_mode.vector"),
        PrintMode::BlueprintCapture => t("export.print_mode.blueprint"),
    }
}

pub fn cutout_kind_label(kind: CutoutKind) -> String {
    match kind {
        CutoutKind::Door => t("cutout.door"),
        CutoutKind::Window => t("cutout.window"),
        CutoutKind::Niche => t("cutout.niche"),
        CutoutKind::Custom => t("calc.preset.custom"),
    }
}

pub fn surface_preset_label(preset: &SurfacePreset) -> String {
    match preset {
        SurfacePreset::Rectangle { .. } => t("calc.preset.rect"),
        SurfacePreset::Square { .. } => t("calc.preset.square"),
        SurfacePreset::LShape { .. } => t("calc.preset.l"),
        SurfacePreset::UShape { .. } => t("calc.preset.u"),
        SurfacePreset::TShape { .. } => t("calc.preset.t"),
        SurfacePreset::Trapezoid { .. } => t("calc.preset.trap"),
        SurfacePreset::Circle { .. } => t("calc.preset.circle"),
        SurfacePreset::CustomPolygon { .. } => t("calc.preset.custom"),
    }
}

pub fn surface_preset_index_label(idx: usize) -> String {
    match idx {
        0 => t("calc.preset.rect"),
        1 => t("calc.preset.square"),
        2 => t("calc.preset.l"),
        3 => t("calc.preset.u"),
        4 => t("calc.preset.t"),
        5 => t("calc.preset.trap"),
        6 => t("calc.preset.circle"),
        _ => t("calc.preset.custom"),
    }
}

pub fn tile_shape_label(shape: &TileShape) -> String {
    match shape {
        TileShape::Rectangle { .. } => t("calc.tile.rect"),
        TileShape::Square { .. } => t("calc.tile.square"),
        TileShape::Hexagon { .. } => t("calc.tile.hex"),
    }
}

pub fn tile_pattern_label(pattern: &TilePattern) -> String {
    match pattern {
        TilePattern::Grid => t("calc.pattern.grid"),
        TilePattern::RunningBond { .. } => t("calc.pattern.bond"),
        TilePattern::Diamond45 => t("calc.pattern.diamond"),
        TilePattern::Herringbone => t("calc.pattern.herringbone"),
        TilePattern::Hexagonal => t("calc.pattern.hex"),
    }
}

pub fn north_status_label(side: WallSide) -> String {
    match side {
        WallSide::South => t("status.north_plan_top"),
        WallSide::North => t("status.north_plan_bottom"),
        WallSide::West => t("status.north_plan_left"),
        WallSide::East => t("status.north_plan_right"),
    }
}

pub fn image3d_model_label(kind: crate::image3d_client::UiModelKind) -> String {
    match kind {
        crate::image3d_client::UiModelKind::Sf3d => t("image3d.model.sf3d"),
        crate::image3d_client::UiModelKind::Triposr => t("image3d.model.triposr"),
    }
}

pub fn image3d_scale_label(mode: crate::image3d_client::UiScaleMode) -> String {
    match mode {
        crate::image3d_client::UiScaleMode::UniformFit => t("image3d.scale.uniform"),
        crate::image3d_client::UiScaleMode::ExactNonUniform => t("image3d.scale.exact"),
        crate::image3d_client::UiScaleMode::NativeRaw => t("image3d.scale.raw"),
    }
}
