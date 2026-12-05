//! Editor interaction state, snap settings, view mode, undo/redo (no Bevy).

mod commands;
mod snap;
mod view;

pub use commands::{CommandHistory, EditCommand};
pub use snap::SnapSettings;
pub use view::ViewMode;

use domain::{EntityId, RoomId, SurfaceKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorTool {
    #[default]
    Select,
    Orbit,
    PlaceFurniture,
    DrawWall,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorState {
    pub tool: EditorTool,
    pub selection: Vec<EntityId>,
    pub selected_room: Option<RoomId>,
    pub selected_furniture: Option<EntityId>,
    /// Surface selected in the Decorate stage (not persisted).
    #[serde(skip)]
    pub selected_surface: Option<SurfaceKind>,
    pub view_mode: ViewMode,
    pub snap: SnapSettings,
    /// Hide the camera-facing (south) wall in 3D so the interior stays readable.
    #[serde(default = "default_cutaway")]
    pub wall_cutaway: bool,
}

fn default_cutaway() -> bool {
    true
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            tool: EditorTool::Select,
            selection: Vec::new(),
            selected_room: None,
            selected_furniture: None,
            selected_surface: None,
            view_mode: ViewMode::Perspective3D,
            snap: SnapSettings::default(),
            wall_cutaway: true,
        }
    }
}

impl EditorState {
    pub fn select(&mut self, id: EntityId) {
        self.selection.clear();
        self.selection.push(id);
        self.selected_furniture = Some(id);
        self.selected_surface = None;
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.selected_furniture = None;
    }

    pub fn select_room(&mut self, id: RoomId) {
        self.selected_room = Some(id);
        self.selected_furniture = None;
        self.selection.clear();
    }

    pub fn select_surface(&mut self, room_id: RoomId, kind: SurfaceKind) {
        self.selected_room = Some(room_id);
        self.selected_surface = Some(kind);
        self.selected_furniture = None;
        self.selection.clear();
    }

    pub fn clear_surface_selection(&mut self) {
        self.selected_surface = None;
    }

    pub fn clear_room_selection(&mut self) {
        self.selected_room = None;
    }

    pub fn select_furniture(&mut self, id: EntityId) {
        self.selected_furniture = Some(id);
        self.selection.clear();
        self.selection.push(id);
        self.selected_surface = None;
        self.tool = EditorTool::Select;
    }

    /// Shift-click style multi-select toggle.
    pub fn toggle_furniture_selection(&mut self, id: EntityId) {
        if let Some(pos) = self.selection.iter().position(|x| *x == id) {
            self.selection.remove(pos);
            if self.selected_furniture == Some(id) {
                self.selected_furniture = self.selection.last().copied();
            }
        } else {
            self.selection.push(id);
            self.selected_furniture = Some(id);
            // Entering a furniture selection clears Decorate surface highlight.
            self.selected_surface = None;
        }
        self.tool = EditorTool::Select;
    }

    pub fn is_furniture_selected(&self, id: EntityId) -> bool {
        self.selection.contains(&id) || self.selected_furniture == Some(id)
    }
}
