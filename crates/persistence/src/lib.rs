//! PostgreSQL adapters for project documents. Server starts without a DB.

mod postgres;

pub use postgres::PgProjectDocumentRepository;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use thiserror::Error;
use tracing::info;

#[derive(Debug, Error)]
pub enum PersistenceError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("database url missing")]
    MissingDatabaseUrl,
    #[error("migration error: {0}")]
    Migrate(String),
}

/// Try to connect using `DATABASE_URL`.
pub async fn connect(database_url: &str) -> Result<PgPool, PersistenceError> {
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(database_url)
        .await?;
    info!("connected to PostgreSQL");
    Ok(pool)
}

/// Optional connect — returns `None` when url is empty / whitespace.
pub async fn connect_optional(
    database_url: Option<&str>,
) -> Result<Option<PgPool>, PersistenceError> {
    match database_url.map(str::trim).filter(|s| !s.is_empty()) {
        Some(url) => Ok(Some(connect(url).await?)),
        None => Ok(None),
    }
}

/// Run SQL migrations from the workspace `migrations/` folder.
pub async fn migrate(pool: &PgPool) -> Result<(), PersistenceError> {
    sqlx::migrate!("../../migrations")
        .run(pool)
        .await
        .map_err(|e| PersistenceError::Migrate(e.to_string()))?;
    info!("database migrations applied");
    Ok(())
}
