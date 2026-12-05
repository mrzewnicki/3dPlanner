//! Undo/redo command stack (stores inverse-capable edit ops).

use domain::{EntityId, Opening, Room, RoomId, SurfaceFinish, SurfaceKind};
use furniture::FurnitureInstance;
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EditCommand {
    PlaceFurniture {
        instance: FurnitureInstance,
    },
    DeleteFurniture {
        instance: FurnitureInstance,
    },
    MoveFurniture {
        id: EntityId,
        from: Vec3,
        to: Vec3,
    },
    /// Move several pieces as one undo step (multi-select drag).
    MoveFurnitureBatch {
        moves: Vec<(EntityId, Vec3, Vec3)>,
    },
    RotateFurniture {
        id: EntityId,
        from_yaw: f32,
        to_yaw: f32,
    },
    ResizeFurniture {
        id: EntityId,
        from: Vec3,
        to: Vec3,
    },
    CreateRoom {
        room: Room,
    },
    DeleteRoom {
        room: Room,
    },
    SetRoomDimensions {
        room_id: RoomId,
        from: (f32, f32, f32),
        to: (f32, f32, f32),
    },
    SetRoomName {
        room_id: RoomId,
        from: String,
        to: String,
    },
    AddOpening {
        room_id: RoomId,
        opening: Opening,
    },
    RemoveOpening {
        room_id: RoomId,
        opening: Opening,
    },
    SetSurfaceFinish {
        room_id: RoomId,
        kind: SurfaceKind,
        from: SurfaceFinish,
        to: SurfaceFinish,
    },
    /// Apply finishes to several surfaces as one undo step (e.g. one wall → all four).
    SetSurfaceFinishBatch {
        room_id: RoomId,
        /// `(kind, from, to)` per surface.
        changes: Vec<(SurfaceKind, SurfaceFinish, SurfaceFinish)>,
    },
}

impl EditCommand {
    /// Inverse command for undo.
    pub fn invert(self) -> Self {
        match self {
            Self::PlaceFurniture { instance } => Self::DeleteFurniture { instance },
            Self::DeleteFurniture { instance } => Self::PlaceFurniture { instance },
            Self::MoveFurniture { id, from, to } => Self::MoveFurniture {
                id,
                from: to,
                to: from,
            },
            Self::MoveFurnitureBatch { moves } => Self::MoveFurnitureBatch {
                moves: moves
                    .into_iter()
                    .map(|(id, from, to)| (id, to, from))
                    .collect(),
            },
            Self::RotateFurniture {
                id,
                from_yaw,
                to_yaw,
            } => Self::RotateFurniture {
                id,
                from_yaw: to_yaw,
                to_yaw: from_yaw,
            },
            Self::ResizeFurniture { id, from, to } => Self::ResizeFurniture {
                id,
                from: to,
                to: from,
            },
            Self::CreateRoom { room } => Self::DeleteRoom { room },
            Self::DeleteRoom { room } => Self::CreateRoom { room },
            Self::SetRoomDimensions { room_id, from, to } => Self::SetRoomDimensions {
                room_id,
                from: to,
                to: from,
            },
            Self::SetRoomName { room_id, from, to } => Self::SetRoomName {
                room_id,
                from: to,
                to: from,
            },
            Self::AddOpening { room_id, opening } => Self::RemoveOpening { room_id, opening },
            Self::RemoveOpening { room_id, opening } => Self::AddOpening { room_id, opening },
            Self::SetSurfaceFinish {
                room_id,
                kind,
                from,
                to,
            } => Self::SetSurfaceFinish {
                room_id,
                kind,
                from: to,
                to: from,
            },
            Self::SetSurfaceFinishBatch { room_id, changes } => Self::SetSurfaceFinishBatch {
                room_id,
                changes: changes
                    .into_iter()
                    .map(|(kind, from, to)| (kind, to, from))
                    .collect(),
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct CommandHistory {
    undo_stack: Vec<EditCommand>,
    redo_stack: Vec<EditCommand>,
    pub max_depth: usize,
}

impl CommandHistory {
    pub fn new(max_depth: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_depth: max_depth.max(1),
        }
    }

    pub fn push(&mut self, cmd: EditCommand) {
        if Self::try_coalesce(&mut self.undo_stack, &cmd) {
            self.redo_stack.clear();
            return;
        }
        self.undo_stack.push(cmd);
        if self.undo_stack.len() > self.max_depth {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Merge consecutive inspector-drag edits into one undo step.
    fn try_coalesce(stack: &mut [EditCommand], cmd: &EditCommand) -> bool {
        let Some(last) = stack.last_mut() else {
            return false;
        };
        match (last, cmd) {
            (
                EditCommand::MoveFurniture {
                    id: last_id,
                    to: last_to,
                    ..
                },
                EditCommand::MoveFurniture { id, to, .. },
            ) if last_id == id => {
                *last_to = *to;
                true
            }
            (
                EditCommand::RotateFurniture {
                    id: last_id,
                    to_yaw: last_to,
                    ..
                },
                EditCommand::RotateFurniture { id, to_yaw, .. },
            ) if last_id == id => {
                *last_to = *to_yaw;
                true
            }
            (
                EditCommand::ResizeFurniture {
                    id: last_id,
                    to: last_to,
                    ..
                },
                EditCommand::ResizeFurniture { id, to, .. },
            ) if last_id == id => {
                *last_to = *to;
                true
            }
            (
                EditCommand::SetRoomDimensions {
                    room_id: last_id,
                    to: last_to,
                    ..
                },
                EditCommand::SetRoomDimensions { room_id, to, .. },
            ) if last_id == room_id => {
                *last_to = *to;
                true
            }
            (
                EditCommand::SetRoomName {
                    room_id: last_id,
                    to: last_to,
                    ..
                },
                EditCommand::SetRoomName { room_id, to, .. },
            ) if last_id == room_id => {
                *last_to = to.clone();
                true
            }
            (
                EditCommand::SetSurfaceFinish {
                    room_id: last_id,
                    kind: last_kind,
                    to: last_to,
                    ..
                },
                EditCommand::SetSurfaceFinish {
                    room_id,
                    kind,
                    to,
                    ..
                },
            ) if last_id == room_id && last_kind == kind => {
                *last_to = to.clone();
                true
            }
            _ => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn pop_undo(&mut self) -> Option<EditCommand> {
        let cmd = self.undo_stack.pop()?;
        let inverse = cmd.clone().invert();
        self.redo_stack.push(cmd);
        Some(inverse)
    }

    pub fn pop_redo(&mut self) -> Option<EditCommand> {
        let cmd = self.redo_stack.pop()?;
        self.undo_stack.push(cmd.clone());
        Some(cmd)
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }
}

impl Default for CommandHistory {
    fn default() -> Self {
        Self::new(100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn invert_move_swaps_ends() {
        let id = EntityId::new();
        let cmd = EditCommand::MoveFurniture {
            id,
            from: Vec3::ZERO,
            to: Vec3::new(1.0, 0.0, 2.0),
        };
        match cmd.invert() {
            EditCommand::MoveFurniture { from, to, id: iid } => {
                assert_eq!(iid, id);
                assert_eq!(from, Vec3::new(1.0, 0.0, 2.0));
                assert_eq!(to, Vec3::ZERO);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn history_undo_redo() {
        let mut h = CommandHistory::new(10);
        let id = EntityId::new();
        h.push(EditCommand::MoveFurniture {
            id,
            from: Vec3::ZERO,
            to: Vec3::X,
        });
        assert!(h.can_undo());
        let inv = h.pop_undo().unwrap();
        assert!(matches!(inv, EditCommand::MoveFurniture { .. }));
        assert!(h.can_redo());
        let redo = h.pop_redo().unwrap();
        assert!(matches!(redo, EditCommand::MoveFurniture { .. }));
    }

    #[test]
    fn coalesce_moves() {
        let mut h = CommandHistory::new(10);
        let id = EntityId::new();
        h.push(EditCommand::MoveFurniture {
            id,
            from: Vec3::ZERO,
            to: Vec3::X,
        });
        h.push(EditCommand::MoveFurniture {
            id,
            from: Vec3::X,
            to: Vec3::Z,
        });
        assert_eq!(h.undo_len(), 1);
        match h.pop_undo().unwrap() {
            EditCommand::MoveFurniture { from, to, .. } => {
                assert_eq!(from, Vec3::Z);
                assert_eq!(to, Vec3::ZERO);
            }
            other => panic!("{other:?}"),
        }
    }
}
