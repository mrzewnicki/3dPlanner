//! Asset storage abstraction — local filesystem now, S3-ready trait.

use crate::StorageError;
use async_trait::async_trait;
use std::path::{Path, PathBuf};

#[async_trait]
pub trait AssetStore: Send + Sync {
    /// Store bytes under `key`. Returns the storage key / URI.
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<String, StorageError>;
    async fn get(&self, key: &str) -> Result<Vec<u8>, StorageError>;
    async fn delete(&self, key: &str) -> Result<(), StorageError>;
    async fn exists(&self, key: &str) -> Result<bool, StorageError>;
}

/// Local filesystem asset root (Phase 5 default).
#[derive(Debug, Clone)]
pub struct LocalFilesystemAssetStore {
    root: PathBuf,
}

impl LocalFilesystemAssetStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn resolve(&self, key: &str) -> Result<PathBuf, StorageError> {
        let clean = key.trim().trim_start_matches('/').replace('\\', "/");
        if clean.is_empty() || clean.contains("..") || Path::new(&clean).is_absolute() {
            return Err(StorageError::Validation(format!(
                "invalid asset key: {key}"
            )));
        }
        Ok(self.root.join(clean))
    }
}

#[async_trait]
impl AssetStore for LocalFilesystemAssetStore {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<String, StorageError> {
        let path = self.resolve(key)?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| StorageError::Backend(e.to_string()))?;
        }
        tokio::fs::write(&path, bytes)
            .await
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        Ok(key.trim().trim_start_matches('/').replace('\\', "/"))
    }

    async fn get(&self, key: &str) -> Result<Vec<u8>, StorageError> {
        let path = self.resolve(key)?;
        tokio::fs::read(&path).await.map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => StorageError::NotFound(key.to_string()),
            _ => StorageError::Backend(e.to_string()),
        })
    }

    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        let path = self.resolve(key)?;
        match tokio::fs::remove_file(&path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(StorageError::NotFound(key.to_string()))
            }
            Err(e) => Err(StorageError::Backend(e.to_string())),
        }
    }

    async fn exists(&self, key: &str) -> Result<bool, StorageError> {
        let path = self.resolve(key)?;
        Ok(tokio::fs::try_exists(&path)
            .await
            .map_err(|e| StorageError::Backend(e.to_string()))?)
    }
}

/// Placeholder S3 adapter — trait-compatible stub for Phase 7+.
#[derive(Debug, Default, Clone)]
pub struct S3AssetStoreStub {
    pub bucket: String,
}

#[async_trait]
impl AssetStore for S3AssetStoreStub {
    async fn put(&self, _key: &str, _bytes: &[u8]) -> Result<String, StorageError> {
        Err(StorageError::Backend(
            "S3 asset store not configured (Phase 7+)".into(),
        ))
    }

    async fn get(&self, _key: &str) -> Result<Vec<u8>, StorageError> {
        Err(StorageError::Backend(
            "S3 asset store not configured (Phase 7+)".into(),
        ))
    }

    async fn delete(&self, _key: &str) -> Result<(), StorageError> {
        Err(StorageError::Backend(
            "S3 asset store not configured (Phase 7+)".into(),
        ))
    }

    async fn exists(&self, _key: &str) -> Result<bool, StorageError> {
        Err(StorageError::Backend(
            "S3 asset store not configured (Phase 7+)".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_fs_roundtrip() {
        let dir = std::env::temp_dir().join(format!("planner-assets-{}", uuid::Uuid::new_v4()));
        let store = LocalFilesystemAssetStore::new(&dir);
        store.put("models/chair.bin", b"abc").await.unwrap();
        assert!(store.exists("models/chair.bin").await.unwrap());
        assert_eq!(store.get("models/chair.bin").await.unwrap(), b"abc");
        store.delete("models/chair.bin").await.unwrap();
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    #[tokio::test]
    async fn rejects_path_traversal() {
        let store = LocalFilesystemAssetStore::new("/tmp/assets");
        let err = store.put("../secret", b"x").await.unwrap_err();
        assert!(matches!(err, StorageError::Validation(_)));
    }
}
