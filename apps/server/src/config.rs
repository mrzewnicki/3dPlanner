use std::env;
use std::net::IpAddr;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct Config {
    pub host: IpAddr,
    pub port: u16,
    pub database_url: Option<String>,
    /// Local asset root (filesystem). S3 comes later.
    pub asset_root: PathBuf,
    /// Persistent disk fallback for server-saved projects when PostgreSQL is unset/unavailable.
    pub server_projects_dir: PathBuf,
    /// Workspace root for locating `runtime/`, `models/`, and `workers/image-to-3d/`.
    pub workspace_root: PathBuf,
    /// Scratch directory for temporary local 3D generation job files.
    pub image3d_work_dir: PathBuf,
    /// Raw OPENAI_API_KEY presence (never logged).
    pub openai_key_present: bool,
    /// Optional override: `mock` | `disabled` | (default auto).
    #[allow(dead_code)]
    pub ai_provider_env: Option<String>,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("invalid HOST '{value}': {source}")]
    InvalidHost {
        value: String,
        source: std::net::AddrParseError,
    },
    #[error("invalid PORT '{value}': {source}")]
    InvalidPort {
        value: String,
        source: std::num::ParseIntError,
    },
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let host_raw = env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
        let host: IpAddr = host_raw
            .parse()
            .map_err(|source| ConfigError::InvalidHost {
                value: host_raw.clone(),
                source,
            })?;

        let port_raw = env::var("PORT").unwrap_or_else(|_| "8080".to_string());
        let port: u16 = port_raw
            .parse()
            .map_err(|source| ConfigError::InvalidPort {
                value: port_raw,
                source,
            })?;

        let database_url = env::var("DATABASE_URL")
            .ok()
            .filter(|s| !s.trim().is_empty());

        let asset_root = env::var("ASSET_ROOT")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("assets/uploads"));

        let server_projects_dir = env::var("PLANNER_SERVER_PROJECTS_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("projects/server-store"));

        let workspace_root = env::var("PLANNER_WORKSPACE_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

        let image3d_work_dir = env::var("IMAGE3D_WORK_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| workspace_root.join(".cache").join("image3d-jobs"));

        let openai_key_present = env::var("OPENAI_API_KEY")
            .ok()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);

        let ai_provider_env = env::var("AI_PROVIDER")
            .ok()
            .filter(|s| !s.trim().is_empty());

        Ok(Self {
            host,
            port,
            database_url,
            asset_root,
            server_projects_dir,
            workspace_root,
            image3d_work_dir,
            openai_key_present,
            ai_provider_env,
        })
    }
}
