//! Multi-stage editor pipeline: Project → Layout → Decorate → Furnish → Journey.

use bevy::prelude::Resource;
use editor::ViewMode;

use crate::workspace::Workspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkflowStage {
    #[default]
    Project,
    Layout,
    Decorate,
    Furnish,
    Journey,
}

#[derive(Debug, Resource)]
pub struct WorkflowState {
    pub stage: WorkflowStage,
    /// True when the scene has rooms ready to review (AI preview or manual).
    pub has_layout_draft: bool,
    /// Decorate: show ceiling meshes (off by default so they do not block the view).
    pub show_ceilings: bool,
    /// Layout: unlit blueprint look without textures (cleared when leaving Layout).
    pub blueprint: bool,
    /// Layout: room names drawn on each floor with a soft outline.
    pub show_room_labels: bool,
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
        }
    }
}

impl WorkflowState {
    /// Blueprint is only active while Layout is open and the toggle is on.
    pub fn blueprint_active(&self) -> bool {
        self.stage == WorkflowStage::Layout && self.blueprint
    }

    /// Floor name labels are only drawn in Layout when the toggle is on.
    pub fn room_labels_active(&self) -> bool {
        self.stage == WorkflowStage::Layout && self.show_room_labels
    }

    fn clear_blueprint(&mut self, workspace: &mut Workspace) {
        if self.blueprint {
            self.blueprint = false;
            workspace.mark_visual_style_dirty();
        }
    }

    pub fn go_project(&mut self, workspace: &mut Workspace) {
        self.stage = WorkflowStage::Project;
        self.clear_blueprint(workspace);
    }

    pub fn go_layout(&mut self, workspace: &mut Workspace) {
        self.stage = WorkflowStage::Layout;
        self.has_layout_draft = !workspace.rooms.is_empty();
        workspace.set_view_mode(ViewMode::TopDown2D);
    }

    /// Enter Layout after AI floor-plan preview was mapped into the scene.
    pub fn enter_layout_after_preview(&mut self, workspace: &mut Workspace) {
        self.has_layout_draft = !workspace.rooms.is_empty();
        self.go_layout(workspace);
    }

    pub fn go_decorate(&mut self, workspace: &mut Workspace) {
        self.stage = WorkflowStage::Decorate;
        self.clear_blueprint(workspace);
        workspace.set_view_mode(ViewMode::Perspective3D);
    }

    pub fn go_furnish(&mut self, workspace: &mut Workspace) {
        self.stage = WorkflowStage::Furnish;
        self.clear_blueprint(workspace);
        workspace.set_view_mode(ViewMode::Perspective3D);
    }

    pub fn go_journey(&mut self, workspace: &mut Workspace) {
        self.stage = WorkflowStage::Journey;
        self.clear_blueprint(workspace);
        workspace.set_view_mode(ViewMode::Perspective3D);
    }
}
