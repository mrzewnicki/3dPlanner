use crate::ids::{ProjectId, RoomId};
use crate::room::Room;
use crate::units::UnitsConfig;
use crate::{Timestamp, now_utc};
use serde::{Deserialize, Serialize};

/// Top-level design project (Phase 1 stub with enough fields for later phases).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub units: UnitsConfig,
    pub room_ids: Vec<RoomId>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        let now = now_utc();
        Self {
            id: ProjectId::new(),
            name: name.into(),
            units: UnitsConfig::default(),
            room_ids: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }

    pub fn touch(&mut self) {
        self.updated_at = now_utc();
    }

    pub fn add_room(&mut self, room: &Room) {
        if !self.room_ids.contains(&room.id) {
            self.room_ids.push(room.id);
            self.touch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::Room;

    #[test]
    fn project_tracks_rooms() {
        let mut project = Project::new("Demo");
        let room = Room::new(project.id, "Living room");
        project.add_room(&room);
        assert_eq!(project.room_ids, vec![room.id]);
    }
}
