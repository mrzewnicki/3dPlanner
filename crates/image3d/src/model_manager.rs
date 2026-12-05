//! Local runtime & model weight manager (`ModelManager`).
//!
//! Verifies Python runtime readiness, inspects `models/` manifests, validates SHA-256 checksums,
//! and enforces that runtime inference never triggers silent network downloads.

use crate::error::Image3dError;
use crate::types::{ModelFileSpec, ModelKind, ModelManifest, ModelReadiness};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ModelManager {
    pub workspace_root: PathBuf,
    pub models_root: PathBuf,
    pub runtime_python: PathBuf,
    pub worker_script: PathBuf,
    pub upstream_root: PathBuf,
}

impl ModelManager {
    pub fn from_workspace_root(workspace_root: impl Into<PathBuf>) -> Self {
        let root = workspace_root.into();
        let models_root = std::env::var("IMAGE3D_MODELS_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| root.join("models"));
        let runtime_python = std::env::var("IMAGE3D_PYTHON_EXE")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                if cfg!(windows) {
                    root.join("runtime").join("python").join("python.exe")
                } else {
                    root.join("runtime")
                        .join("python")
                        .join("bin")
                        .join("python3")
                }
            });
        let worker_script = std::env::var("IMAGE3D_WORKER_SCRIPT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| root.join("workers").join("image-to-3d").join("worker.py"));
        let upstream_root = std::env::var("IMAGE3D_UPSTREAM_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| root.join("runtime").join("upstream"));

        Self {
            workspace_root: root,
            models_root,
            runtime_python,
            worker_script,
            upstream_root,
        }
    }

    pub fn runtime_available(&self) -> bool {
        self.runtime_python.is_file() && self.worker_script.is_file()
    }

    pub fn u2net_path(&self) -> PathBuf {
        self.models_root.join("image-processing").join("u2net.onnx")
    }

    pub fn u2net_ready(&self) -> bool {
        self.u2net_path().is_file()
    }

    pub fn model_dir(&self, kind: ModelKind) -> PathBuf {
        self.models_root.join(kind.folder_name())
    }

    /// Built-in pinned manifests (used even when `models/` is freshly created on disk).
    pub fn manifest_for(&self, kind: ModelKind) -> ModelManifest {
        let disk_manifest = self.model_dir(kind).join("manifest.json");
        if let Ok(bytes) = std::fs::read(&disk_manifest)
            && let Ok(parsed) = serde_json::from_slice::<ModelManifest>(&bytes)
        {
            return parsed;
        }
        match kind {
            ModelKind::Sf3d => ModelManifest {
                model_key: "sf3d".into(),
                display_name: "Stable Fast 3D (Primary)".into(),
                repo_id: "stabilityai/stable-fast-3d".into(),
                revision: "f0c9a8ffd62cb1bbc8a7a53c9f87a0be1b6be778".into(),
                code_commit: Some("ff21fc491b4dc5314bf6734c7c0dabd86b5f5bb2".into()),
                license: "Stability AI Community License".into(),
                gated: true,
                min_vram_mb: 6656,
                files: vec![
                    ModelFileSpec {
                        filename: "config.yaml".into(),
                        required: true,
                        sha256: None,
                    },
                    ModelFileSpec {
                        filename: "model.safetensors".into(),
                        required: true,
                        sha256: None,
                    },
                ],
            },
            ModelKind::Triposr => ModelManifest {
                model_key: "triposr".into(),
                display_name: "TripoSR (Secondary / MIT Fallback)".into(),
                repo_id: "stabilityai/TripoSR".into(),
                revision: "5b521936b01fbe1890f6f9baed0254ab6351c04a".into(),
                code_commit: Some("107cefdc244c39106fa830359024f6a2f1c78871".into()),
                license: "MIT".into(),
                gated: false,
                min_vram_mb: 6144,
                files: vec![
                    ModelFileSpec {
                        filename: "config.yaml".into(),
                        required: true,
                        sha256: Some(
                            "74ca708ce086bf68e97709ea6b3d91f14717921c04691e84043f0eb8fcc68e62"
                                .into(),
                        ),
                    },
                    ModelFileSpec {
                        filename: "model.ckpt".into(),
                        required: true,
                        sha256: Some(
                            "429e2c6b22a0923967459de24d67f05962b235f79cde6b032aa7ed2ffcd970ee"
                                .into(),
                        ),
                    },
                ],
            },
        }
    }

    /// Quick readiness check (file presence + optional fast metadata check; full SHA-256 via `verify_model_files`).
    pub fn check_readiness(&self, kind: ModelKind, verify_hashes: bool) -> ModelReadiness {
        let manifest = self.manifest_for(kind);
        let dir = self.model_dir(kind);
        let mut missing = Vec::new();
        let mut checksum_ok = true;
        let mut notes = None;

        for spec in &manifest.files {
            let path = dir.join(&spec.filename);
            let exists_non_empty = path
                .metadata()
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false);
            if !exists_non_empty {
                if spec.required {
                    missing.push(spec.filename.clone());
                }
                checksum_ok = false;
                continue;
            }
            if verify_hashes && let Some(expected) = &spec.sha256 {
                match compute_file_sha256(&path) {
                    Ok(actual) if actual.eq_ignore_ascii_case(expected) => {}
                    Ok(actual) => {
                        checksum_ok = false;
                        notes = Some(format!(
                            "Checksum mismatch on {}: expected {}, got {}",
                            spec.filename, expected, actual
                        ));
                    }
                    Err(err) => {
                        checksum_ok = false;
                        notes = Some(format!("Failed reading {}: {err}", spec.filename));
                    }
                }
            }
        }

        let installed = missing.is_empty();
        if !installed && manifest.gated && notes.is_none() {
            notes = Some(
                "Gated Hugging Face model: accept the Stability AI Community License on stabilityai/stable-fast-3d and supply an access token during setup, or import an offline weight folder."
                    .into(),
            );
        }

        ModelReadiness {
            model_key: manifest.model_key,
            display_name: manifest.display_name,
            repo_id: manifest.repo_id,
            revision: manifest.revision,
            license: manifest.license,
            gated: manifest.gated,
            min_vram_mb: manifest.min_vram_mb,
            installed,
            checksum_verified: installed && checksum_ok,
            missing_files: missing,
            notes,
        }
    }

    /// Strict validation before launching generation (ensures files exist and optional hashes match).
    pub fn ensure_model_ready(
        &self,
        kind: ModelKind,
        verify_hashes: bool,
    ) -> Result<ModelManifest, Image3dError> {
        let manifest = self.manifest_for(kind);
        let dir = self.model_dir(kind);
        let mut missing = Vec::new();

        for spec in &manifest.files {
            let path = dir.join(&spec.filename);
            let exists = path
                .metadata()
                .map(|m| m.is_file() && m.len() > 0)
                .unwrap_or(false);
            if !exists && spec.required {
                missing.push(spec.filename.clone());
                continue;
            }
            if verify_hashes
                && exists
                && let Some(expected) = &spec.sha256
            {
                let actual = compute_file_sha256(&path).map_err(|e| {
                    Image3dError::Storage(format!("failed hashing {}: {e}", path.display()))
                })?;
                if !actual.eq_ignore_ascii_case(expected) {
                    return Err(Image3dError::ChecksumMismatch {
                        file: spec.filename.clone(),
                        expected: expected.clone(),
                        actual,
                    });
                }
            }
        }

        if !missing.is_empty() {
            return Err(Image3dError::ModelMissing {
                model: manifest.display_name,
                details: format!(
                    "missing required files in `{}`: {}",
                    dir.display(),
                    missing.join(", ")
                ),
            });
        }

        if !self.u2net_ready() {
            return Err(Image3dError::ModelMissing {
                model: "u2net.onnx".into(),
                details: format!(
                    "background segmentation model missing at `{}`",
                    self.u2net_path().display()
                ),
            });
        }

        Ok(manifest)
    }

    /// Choose the best installed provider (`Sf3d` primary when installed, otherwise `Triposr` if installed).
    pub fn recommended_provider(&self) -> Option<ModelKind> {
        if self.check_readiness(ModelKind::Sf3d, false).installed {
            Some(ModelKind::Sf3d)
        } else if self.check_readiness(ModelKind::Triposr, false).installed {
            Some(ModelKind::Triposr)
        } else {
            None
        }
    }
}

pub fn compute_file_sha256(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(bytes_to_hex(hasher.finalize().as_slice()))
}

pub fn compute_bytes_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    bytes_to_hex(hasher.finalize().as_slice())
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_missing_and_verified_checksums() {
        let tmp = std::env::temp_dir().join(format!("planner-mm-{}", uuid::Uuid::new_v4()));
        let tsr_dir = tmp.join("models").join("triposr");
        let img_dir = tmp.join("models").join("image-processing");
        std::fs::create_dir_all(&tsr_dir).unwrap();
        std::fs::create_dir_all(&img_dir).unwrap();

        let mm = ModelManager::from_workspace_root(&tmp);
        let r0 = mm.check_readiness(ModelKind::Sf3d, false);
        assert!(!r0.installed);
        assert!(r0.gated);

        // Write dummy TripoSR files + custom manifest matching their SHA-256
        std::fs::write(tsr_dir.join("config.yaml"), b"cfg: 1").unwrap();
        std::fs::write(tsr_dir.join("model.ckpt"), b"weights").unwrap();
        std::fs::write(img_dir.join("u2net.onnx"), b"onnx").unwrap();
        let cfg_sha = compute_bytes_sha256(b"cfg: 1");
        let ckpt_sha = compute_bytes_sha256(b"weights");

        let custom_manifest = ModelManifest {
            model_key: "triposr".into(),
            display_name: "TripoSR".into(),
            repo_id: "stabilityai/TripoSR".into(),
            revision: "rev".into(),
            code_commit: None,
            license: "MIT".into(),
            gated: false,
            min_vram_mb: 6144,
            files: vec![
                ModelFileSpec {
                    filename: "config.yaml".into(),
                    required: true,
                    sha256: Some(cfg_sha),
                },
                ModelFileSpec {
                    filename: "model.ckpt".into(),
                    required: true,
                    sha256: Some(ckpt_sha),
                },
            ],
        };
        std::fs::write(
            tsr_dir.join("manifest.json"),
            serde_json::to_vec(&custom_manifest).unwrap(),
        )
        .unwrap();

        let verified = mm.ensure_model_ready(ModelKind::Triposr, true).unwrap();
        assert_eq!(verified.model_key, "triposr");

        // Corrupt model.ckpt and verify ChecksumMismatch is raised
        std::fs::write(tsr_dir.join("model.ckpt"), b"tampered").unwrap();
        let err = mm.ensure_model_ready(ModelKind::Triposr, true).unwrap_err();
        assert_eq!(err.code(), "checksum_mismatch");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
