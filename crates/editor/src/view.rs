use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    #[default]
    Perspective3D,
    TopDown2D,
}

impl ViewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Perspective3D => "3D",
            Self::TopDown2D => "2D",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Perspective3D => Self::TopDown2D,
            Self::TopDown2D => Self::Perspective3D,
        }
    }
}
