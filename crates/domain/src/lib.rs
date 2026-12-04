//! Core domain types shared by frontend and backend.
//!
//! Architectural rule: this crate must **not** depend on Bevy or any UI crate.

mod ids;
mod opening;
mod project;
mod room;
mod surface;
mod units;

pub use ids::{EntityId, ProjectId, RoomId};
pub use opening::{Opening, OpeningKind, WallSide};
pub use project::Project;
pub use room::{Room, RoomError};
pub use surface::{RoomFinishes, SurfaceFinish, SurfaceKind};
pub use units::{COORDINATE_SYSTEM, LengthUnit, METERS_PER_UNIT, UnitsConfig};

use chrono::{DateTime, Utc};

/// UTC timestamp helper used across domain entities.
pub type Timestamp = DateTime<Utc>;

/// Create a UTC timestamp for "now".
pub fn now_utc() -> Timestamp {
    Utc::now()
}
