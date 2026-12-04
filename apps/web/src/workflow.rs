//! Multi-stage editor pipeline: Import → Layout → Furnish.

use bevy::prelude::Resource;
use editor::ViewMode;

use crate::workspace::Workspace;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkflowStage {
    #[default]
    Import,
    Layout,
    Furnish,
}

#[derive(Debug, Resource)]
pub struct WorkflowState {
    pub stage: WorkflowStage,
    /// True after the user explicitly accepts the current room layout.
    pub plan_accepted: bool,
    /// True when the scene has rooms ready to review (AI preview or manual).
    pub has_layout_draft: bool,
}

impl Default for WorkflowState {
    fn default() -> Self {
        Self {
            stage: WorkflowStage::Import,
            plan_accepted: false,
            // Default workspace ships with a Living room — manual path is available.
            has_layout_draft: true,
        }
    }
}

impl WorkflowState {
    pub fn go_import(&mut self) {
        self.stage = WorkflowStage::Import;
    }

    pub fn go_layout(&mut self, workspace: &mut Workspace) {
        self.stage = WorkflowStage::Layout;
        self.has_layout_draft = !workspace.rooms.is_empty();
        workspace.set_view_mode(ViewMode::TopDown2D);
    }

    /// Enter Layout after AI floor-plan preview was mapped into the scene.
    pub fn enter_layout_after_preview(&mut self, workspace: &mut Workspace) {
        self.plan_accepted = false;
        self.has_layout_draft = !workspace.rooms.is_empty();
        self.go_layout(workspace);
    }

    pub fn accept_layout(&mut self, workspace: &mut Workspace) -> bool {
        if workspace.rooms.is_empty() {
            return false;
        }
        self.plan_accepted = true;
        self.has_layout_draft = true;
        self.stage = WorkflowStage::Furnish;
        workspace.set_view_mode(ViewMode::Perspective3D);
        true
    }

    /// Re-analyze / re-preview invalidates prior acceptance.
    pub fn reset_acceptance(&mut self) {
        self.plan_accepted = false;
        if self.stage == WorkflowStage::Furnish {
            self.stage = WorkflowStage::Layout;
        }
    }

    pub fn try_go_furnish(&mut self) -> bool {
        if !self.plan_accepted {
            return false;
        }
        self.stage = WorkflowStage::Furnish;
        true
    }
}
