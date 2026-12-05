use crate::config::Config;
use crate::error::AppError;
use crate::uploads::FloorPlanUploadStore;
use ai::{AiProvider, JobStore, build_provider_from_env};
use image3d::Image3dOrchestrator;
use persistence::{PgProjectDocumentRepository, connect_optional, migrate};
use std::sync::Arc;
use storage::{
    AssetStore, InMemoryProjectDocumentRepository, LocalFilesystemAssetStore,
    ProjectDocumentRepository,
};
use tracing::{info, warn};

#[derive(Clone)]
pub struct AppState {
    pub inner: Arc<AppStateInner>,
}

pub struct AppStateInner {
    pub config: Config,
    pub projects: Arc<dyn ProjectDocumentRepository>,
    pub assets: Arc<dyn AssetStore>,
    pub db_backend: DbBackend,
    pub ai: Arc<dyn AiProvider>,
    pub jobs: JobStore,
    pub floor_plans: FloorPlanUploadStore,
    pub image3d: Image3dOrchestrator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbBackend {
    Postgres,
    Memory,
}

impl AppState {
    pub async fn new(config: Config) -> Result<Self, AppError> {
        let assets: Arc<dyn AssetStore> =
            Arc::new(LocalFilesystemAssetStore::new(config.asset_root.clone()));
        if let Err(err) = std::fs::create_dir_all(&config.asset_root) {
            warn!(
                path = %config.asset_root.display(),
                "could not create asset root (continuing): {err}"
            );
        }

        let (projects, db_backend) = match connect_optional(config.database_url.as_deref()).await {
            Ok(Some(pool)) => {
                if let Err(err) = migrate(&pool).await {
                    warn!("migrations failed, falling back to in-memory store: {err}");
                    (
                        Arc::new(InMemoryProjectDocumentRepository::default())
                            as Arc<dyn ProjectDocumentRepository>,
                        DbBackend::Memory,
                    )
                } else {
                    info!("database pool ready (Postgres project store)");
                    (
                        Arc::new(PgProjectDocumentRepository::new(pool))
                            as Arc<dyn ProjectDocumentRepository>,
                        DbBackend::Postgres,
                    )
                }
            }
            Ok(None) => {
                info!("DATABASE_URL not set — using in-memory project store");
                (
                    Arc::new(InMemoryProjectDocumentRepository::default())
                        as Arc<dyn ProjectDocumentRepository>,
                    DbBackend::Memory,
                )
            }
            Err(err) => {
                warn!("database unavailable, using in-memory project store: {err}");
                (
                    Arc::new(InMemoryProjectDocumentRepository::default())
                        as Arc<dyn ProjectDocumentRepository>,
                    DbBackend::Memory,
                )
            }
        };

        let ai = build_provider_from_env();
        info!(
            provider = ai.name(),
            enabled = ai.is_enabled(),
            openai_key_present = config.openai_key_present,
            "AI provider ready"
        );

        let image3d = Image3dOrchestrator::from_workspace(
            config.workspace_root.clone(),
            Arc::clone(&assets),
            config.image3d_work_dir.clone(),
        );

        Ok(Self {
            inner: Arc::new(AppStateInner {
                config,
                projects,
                assets,
                db_backend,
                ai,
                jobs: JobStore::new(),
                floor_plans: FloorPlanUploadStore::new(),
                image3d,
            }),
        })
    }

    pub fn db_connected(&self) -> bool {
        self.inner.db_backend == DbBackend::Postgres
    }

    pub fn projects(&self) -> Arc<dyn ProjectDocumentRepository> {
        Arc::clone(&self.inner.projects)
    }

    pub fn ai(&self) -> Arc<dyn AiProvider> {
        Arc::clone(&self.inner.ai)
    }

    pub fn jobs(&self) -> JobStore {
        self.inner.jobs.clone()
    }

    pub fn floor_plans(&self) -> FloorPlanUploadStore {
        self.inner.floor_plans.clone()
    }

    pub fn assets(&self) -> Arc<dyn AssetStore> {
        Arc::clone(&self.inner.assets)
    }

    pub fn image3d(&self) -> Image3dOrchestrator {
        self.inner.image3d.clone()
    }
}
