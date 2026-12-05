//! Multi-stage editor pipeline: Project → Layout → Decorate → Furnish → Calculators → Journey → Export.

use bevy::prelude::Resource;
use furniture::FurnitureCategory;

use crate::workspace::Workspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkflowStage {
    #[default]
    Project,
    Layout,
    Decorate,
    Furnish,
    Calculators,
    Journey,
    Export,
}

#[derive(Debug, Resource)]
pub struct WorkflowState {
    pub stage: WorkflowStage,
    /// True when the scene has rooms ready to review (AI preview or manual).
    pub has_layout_draft: bool,
    /// Decorate: show ceiling meshes (off by default so they do not block the view).
    pub show_ceilings: bool,
    /// Unlit blueprint look without textures (inactive during Journey).
    pub blueprint: bool,
    /// Room names drawn on each floor with a soft outline (inactive during Journey).
    pub show_room_labels: bool,
    /// Room dimension lines drawn around each room (inactive during Journey).
    pub show_room_dimensions: bool,
    /// Furnish: furniture library dialog visibility.
    pub library_dialog_open: bool,
    /// Furnish: free-text filter for the furniture library dialog.
    pub library_search: String,
    /// Furnish: category filter (`None` = all categories).
    pub library_filter_category: Option<FurnitureCategory>,
}

impl Default for WorkflowState {
    fn default() -> Self {
        Self {
            stage: WorkflowStage::Project,
            // Default workspace ships with a Living room — manual path is available.
            has_layout_draft: true,
            show_ceilings: false,
            blueprint: false,
            show_room_labels: false,
            show_room_dimensions: false,
            library_dialog_open: false,
            library_search: String::new(),
            library_filter_category: None,
        }
    }
}

impl WorkflowState {
    /// True when the active workflow stage uses the 3D scene viewport.
    pub fn uses_3d_viewport(&self) -> bool {
        self.stage != WorkflowStage::Calculators
    }

    /// Blueprint presentation is available in every 3D viewport stage except Journey.
    pub fn blueprint_active(&self) -> bool {
        self.uses_3d_viewport() && self.stage != WorkflowStage::Journey && self.blueprint
    }

    /// Floor name labels are available in every 3D viewport stage except Journey.
    pub fn room_labels_active(&self) -> bool {
        self.uses_3d_viewport() && self.stage != WorkflowStage::Journey && self.show_room_labels
    }

    /// Room dimension lines are available in every 3D viewport stage except Journey (either toggled or in Blueprint).
    pub fn room_dimensions_active(&self) -> bool {
        self.uses_3d_viewport()
            && self.stage != WorkflowStage::Journey
            && (self.show_room_dimensions || self.blueprint)
    }

    fn set_stage(&mut self, stage: WorkflowStage, workspace: &mut Workspace) {
        let before = self.blueprint_active();
        self.stage = stage;
        if before != self.blueprint_active() {
            workspace.mark_visual_style_dirty();
        }
    }

    pub fn go_project(&mut self, workspace: &mut Workspace) {
        self.set_stage(WorkflowStage::Project, workspace);
    }

    pub fn go_layout(&mut self, workspace: &mut Workspace) {
        self.set_stage(WorkflowStage::Layout, workspace);
        self.has_layout_draft = !workspace.rooms.is_empty();
    }

    /// Enter Layout after AI floor-plan preview was mapped into the scene.
    pub fn enter_layout_after_preview(&mut self, workspace: &mut Workspace) {
        self.has_layout_draft = !workspace.rooms.is_empty();
        self.go_layout(workspace);
    }

    pub fn go_decorate(&mut self, workspace: &mut Workspace) {
        self.set_stage(WorkflowStage::Decorate, workspace);
    }

    pub fn go_furnish(&mut self, workspace: &mut Workspace) {
        self.set_stage(WorkflowStage::Furnish, workspace);
    }

    pub fn go_calculators(&mut self, workspace: &mut Workspace) {
        self.set_stage(WorkflowStage::Calculators, workspace);
    }

    /// Journey may force perspective via `sync_journey_mode`; other stages leave 2D/3D alone.
    pub fn go_journey(&mut self, workspace: &mut Workspace) {
        workspace.clear_all_selection();
        self.set_stage(WorkflowStage::Journey, workspace);
    }

    pub fn go_export(&mut self, workspace: &mut Workspace) {
        self.set_stage(WorkflowStage::Export, workspace);
    }
}
