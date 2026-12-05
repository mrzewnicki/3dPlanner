//! Persistent Python worker process supervisor communicating over strict JSON Lines (`stdin`/`stdout`).

use crate::error::Image3dError;
use crate::model_manager::ModelManager;
use crate::types::{
    GpuBackendKind, Image3dJobId, Image3dJobStage, ModelKind, ProgressUpdate,
    ProviderGenerationOutput, ProviderGenerationRequest,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex, watch};
use tracing::{debug, info, warn};
use uuid::Uuid;

pub type ProgressCallback = Arc<dyn Fn(ProgressUpdate) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub model_manager: ModelManager,
    pub work_dir: PathBuf,
    pub request_timeout: Duration,
    pub device_preference: String,
    /// Optional explicit mock flags for unit tests.
    pub extra_generate_fields: BTreeMap<String, serde_json::Value>,
}

impl WorkerConfig {
    pub fn new(model_manager: ModelManager, work_dir: PathBuf) -> Self {
        Self {
            model_manager,
            work_dir,
            request_timeout: Duration::from_secs(300),
            device_preference: std::env::var("IMAGE3D_DEVICE")
                .unwrap_or_else(|_| "auto".to_string()),
            extra_generate_fields: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerHandshake {
    pub protocol_version: u32,
    pub backend: GpuBackendKind,
    pub device_id: String,
    pub gpu_name: String,
    pub vram_total_mb: u64,
    pub vram_free_mb: u64,
    pub python_version: String,
    pub torch_version: String,
    pub u2net_ready: bool,
    pub available_models: Vec<String>,
}

struct RunningWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    handshake: WorkerHandshake,
}

/// Thread-safe supervisor serializing GPU worker calls and handling crash recovery + cancellation.
#[derive(Clone)]
pub struct PythonWorkerSupervisor {
    config: WorkerConfig,
    proc_lock: Arc<Mutex<Option<RunningWorker>>>,
    cancel_senders: Arc<Mutex<BTreeMap<Image3dJobId, watch::Sender<bool>>>>,
}

impl PythonWorkerSupervisor {
    pub fn new(config: WorkerConfig) -> Self {
        Self {
            config,
            proc_lock: Arc::new(Mutex::new(None)),
            cancel_senders: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    pub fn config(&self) -> &WorkerConfig {
        &self.config
    }

    pub async fn is_alive(&self) -> bool {
        let mut guard = self.proc_lock.lock().await;
        if let Some(worker) = guard.as_mut() {
            match worker.child.try_wait() {
                Ok(None) => true,
                _ => {
                    *guard = None;
                    false
                }
            }
        } else {
            false
        }
    }

    /// Ensure the persistent Python worker is running and initialized.
    pub async fn ensure_initialized(&self) -> Result<WorkerHandshake, Image3dError> {
        let mut guard = self.proc_lock.lock().await;
        if let Some(worker) = guard.as_mut() {
            match worker.child.try_wait() {
                Ok(None) => return Ok(worker.handshake.clone()),
                Ok(Some(status)) => {
                    warn!(?status, "previous Python 3D worker exited; respawning");
                    *guard = None;
                }
                Err(err) => {
                    warn!(%err, "failed polling Python 3D worker; respawning");
                    *guard = None;
                }
            }
        }

        let spawned = self.spawn_and_handshake().await?;
        let hs = spawned.handshake.clone();
        *guard = Some(spawned);
        Ok(hs)
    }

    async fn spawn_and_handshake(&self) -> Result<RunningWorker, Image3dError> {
        let mm = &self.config.model_manager;
        if !mm.runtime_python.is_file() {
            return Err(Image3dError::RuntimeUnavailable(format!(
                "Python executable not found at `{}`",
                mm.runtime_python.display()
            )));
        }
        if !mm.worker_script.is_file() {
            return Err(Image3dError::RuntimeUnavailable(format!(
                "Worker script not found at `{}`",
                mm.worker_script.display()
            )));
        }

        let tmp_dir = self.config.work_dir.join("tmp");
        std::fs::create_dir_all(&tmp_dir)
            .map_err(|e| Image3dError::Storage(format!("failed creating worker temp dir: {e}")))?;
        let hf_cache = mm.models_root.join("hf-cache");
        let _ = std::fs::create_dir_all(&hf_cache);

        let mut cmd = Command::new(&mm.runtime_python);
        cmd.arg("-u")
            .arg(&mm.worker_script)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env("HF_HOME", &hf_cache)
            .env("HF_HUB_OFFLINE", "1")
            .env("TRANSFORMERS_OFFLINE", "1")
            .env("HF_HUB_DISABLE_TELEMETRY", "1")
            .env("TEMP", &tmp_dir)
            .env("TMP", &tmp_dir)
            .kill_on_drop(true);

        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW = 0x08000000 so spawning the worker never flashes a console window.
            cmd.creation_flags(0x0800_0000);
        }

        let mut child = cmd.spawn().map_err(|e| {
            Image3dError::RuntimeUnavailable(format!(
                "failed spawning `{}`: {e}",
                mm.runtime_python.display()
            ))
        })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Image3dError::RuntimeUnavailable("missing worker stdin".into()))?;
        let stdout = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| Image3dError::RuntimeUnavailable("missing worker stdout".into()))?,
        );
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| Image3dError::RuntimeUnavailable("missing worker stderr".into()))?;

        let stderr_tail: Arc<Mutex<VecDeque<String>>> =
            Arc::new(Mutex::new(VecDeque::with_capacity(40)));
        let stderr_tail_bg = Arc::clone(&stderr_tail);
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                debug!(target: "image3d::worker_stderr", "{line}");
                let mut buf = stderr_tail_bg.lock().await;
                if buf.len() >= 40 {
                    buf.pop_front();
                }
                buf.push_back(line);
            }
        });

        let mut running = RunningWorker {
            child,
            stdin,
            stdout,
            stderr_tail,
            handshake: WorkerHandshake {
                protocol_version: 1,
                backend: GpuBackendKind::None,
                device_id: "none".into(),
                gpu_name: String::new(),
                vram_total_mb: 0,
                vram_free_mb: 0,
                python_version: String::new(),
                torch_version: String::new(),
                u2net_ready: false,
                available_models: Vec::new(),
            },
        };

        let req_id = Uuid::new_v4().to_string();
        let init_msg = serde_json::json!({
            "type": "initialize",
            "request_id": req_id,
            "models_root": mm.models_root,
            "upstream_root": mm.upstream_root,
            "work_dir": self.config.work_dir,
            "device_preference": self.config.device_preference,
        });

        let resp =
            send_and_wait(&mut running, &init_msg, Duration::from_secs(90), None, None).await?;

        let backend = match resp
            .get("backend")
            .and_then(|v| v.as_str())
            .unwrap_or("none")
        {
            "cuda" => GpuBackendKind::Cuda,
            "directml" => GpuBackendKind::Directml,
            _ => GpuBackendKind::None,
        };

        running.handshake = WorkerHandshake {
            protocol_version: resp
                .get("protocol_version")
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as u32,
            backend,
            device_id: resp
                .get("device_id")
                .and_then(|v| v.as_str())
                .unwrap_or("none")
                .to_string(),
            gpu_name: resp
                .get("gpu_name")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown")
                .to_string(),
            vram_total_mb: resp
                .get("vram_total_mb")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            vram_free_mb: resp
                .get("vram_free_mb")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            python_version: resp
                .get("python_version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            torch_version: resp
                .get("torch_version")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            u2net_ready: resp
                .get("u2net_ready")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            available_models: resp
                .get("available_models")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
        };

        info!(
            backend = ?running.handshake.backend,
            gpu = %running.handshake.gpu_name,
            vram_mb = running.handshake.vram_total_mb,
            "local AI Image-to-3D Python worker initialized"
        );

        Ok(running)
    }

    pub async fn run_generate(
        &self,
        req: &ProviderGenerationRequest,
        progress_cb: Option<ProgressCallback>,
    ) -> Result<ProviderGenerationOutput, Image3dError> {
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        self.cancel_senders
            .lock()
            .await
            .insert(req.job_id, cancel_tx);

        let result = async {
            self.ensure_initialized().await?;
            let mut guard = self.proc_lock.lock().await;
            let worker = guard
                .as_mut()
                .ok_or_else(|| Image3dError::WorkerCrashed("worker unavailable".into()))?;

            let req_id = Uuid::new_v4().to_string();
            let mut payload = serde_json::json!({
                "type": "generate",
                "request_id": req_id,
                "job_id": req.job_id.to_string(),
                "provider": req.provider.key(),
                "input_image_path": req.input_image_path,
                "preprocessed_image_path": req.preprocessed_image_path,
                "output_glb_path": req.output_glb_path,
                "foreground_ratio": req.settings.foreground_ratio,
                "texture_resolution": req.settings.texture_resolution,
                "mc_resolution": req.settings.mc_resolution,
                "remesh_option": req.settings.remesh_option.as_str(),
                "target_face_count": req.settings.target_face_count,
                "remove_background": req.settings.remove_background,
            });
            if let Some(obj) = payload.as_object_mut() {
                for (k, v) in &self.config.extra_generate_fields {
                    obj.insert(k.clone(), v.clone());
                }
            }

            let outcome = send_and_wait(
                worker,
                &payload,
                self.config.request_timeout,
                progress_cb,
                Some(&mut cancel_rx),
            )
            .await;

            match outcome {
                Ok(resp) => parse_completed_output(req.provider, &resp),
                Err(err) => {
                    if matches!(
                        err,
                        Image3dError::Cancelled(_)
                            | Image3dError::Timeout(_)
                            | Image3dError::WorkerCrashed(_)
                            | Image3dError::WorkerProtocol(_)
                    ) {
                        if let Some(mut dead) = guard.take() {
                            let _ = dead.child.kill().await;
                        }
                    }
                    Err(err)
                }
            }
        }
        .await;

        self.cancel_senders.lock().await.remove(&req.job_id);
        result
    }

    /// Install or import model weights (`hf_token` is held strictly in RAM for this call).
    pub async fn install_model(
        &self,
        model: ModelKind,
        hf_token: Option<String>,
        offline_bundle_path: Option<PathBuf>,
    ) -> Result<Vec<String>, Image3dError> {
        self.ensure_initialized().await?;
        let mut guard = self.proc_lock.lock().await;
        let worker = guard
            .as_mut()
            .ok_or_else(|| Image3dError::WorkerCrashed("worker unavailable".into()))?;

        let req_id = Uuid::new_v4().to_string();
        let payload = serde_json::json!({
            "type": "install_model",
            "request_id": req_id,
            "model": model.key(),
            "models_root": self.config.model_manager.models_root,
            "hf_token": hf_token,
            "offline_bundle_path": offline_bundle_path,
        });

        let resp = send_and_wait(worker, &payload, Duration::from_secs(900), None, None).await?;
        let avail = resp
            .get("available_models")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        Ok(avail)
    }

    pub async fn cancel_job(&self, job_id: Image3dJobId) -> bool {
        if let Some(tx) = self.cancel_senders.lock().await.get(&job_id) {
            let _ = tx.send(true);
            true
        } else {
            false
        }
    }

    pub async fn shutdown(&self) -> Result<(), Image3dError> {
        let mut guard = self.proc_lock.lock().await;
        if let Some(mut worker) = guard.take() {
            let msg = serde_json::json!({
                "type": "shutdown",
                "request_id": Uuid::new_v4().to_string(),
            });
            let _ = send_and_wait(&mut worker, &msg, Duration::from_secs(5), None, None).await;
            let _ = worker.child.kill().await;
        }
        Ok(())
    }
}

async fn send_and_wait(
    worker: &mut RunningWorker,
    request: &serde_json::Value,
    timeout_dur: Duration,
    progress_cb: Option<ProgressCallback>,
    mut cancel_rx: Option<&mut watch::Receiver<bool>>,
) -> Result<serde_json::Value, Image3dError> {
    let mut line_bytes = serde_json::to_vec(request)
        .map_err(|e| Image3dError::WorkerProtocol(format!("serialize failed: {e}")))?;
    line_bytes.push(b'\n');

    worker
        .stdin
        .write_all(&line_bytes)
        .await
        .map_err(|e| Image3dError::WorkerCrashed(format!("failed writing to worker stdin: {e}")))?;
    worker
        .stdin
        .flush()
        .await
        .map_err(|e| Image3dError::WorkerCrashed(format!("failed flushing worker stdin: {e}")))?;

    let deadline = tokio::time::Instant::now() + timeout_dur;

    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(Image3dError::Timeout(timeout_dur.as_secs()));
        }

        let mut buf = String::new();
        let next_res = if let Some(rx) = cancel_rx.as_deref_mut() {
            if *rx.borrow() {
                return Err(Image3dError::Cancelled(
                    request
                        .get("job_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("job")
                        .to_string(),
                ));
            }
            tokio::select! {
                _ = rx.changed() => {
                    return Err(Image3dError::Cancelled(
                        request
                            .get("job_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("job")
                            .to_string(),
                    ));
                }
                res = tokio::time::timeout(remaining, worker.stdout.read_line(&mut buf)) => res,
            }
        } else {
            tokio::time::timeout(remaining, worker.stdout.read_line(&mut buf)).await
        };

        let bytes_read = match next_res {
            Err(_) => return Err(Image3dError::Timeout(timeout_dur.as_secs())),
            Ok(Err(io_err)) => {
                return Err(Image3dError::WorkerCrashed(format!(
                    "worker stdout read error: {io_err}"
                )));
            }
            Ok(Ok(n)) => n,
        };

        if bytes_read == 0 {
            let tail = {
                let guard = worker.stderr_tail.lock().await;
                guard.iter().cloned().collect::<Vec<_>>().join(" | ")
            };
            return Err(Image3dError::WorkerCrashed(format!(
                "Python worker closed stdout unexpectedly. Recent stderr: {tail}"
            )));
        }

        let trimmed = buf.trim();
        if trimmed.is_empty() {
            continue;
        }

        let msg: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
            Image3dError::WorkerProtocol(format!("malformed JSON frame `{trimmed}`: {e}"))
        })?;

        let msg_type = msg.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match msg_type {
            "progress" => {
                if let Some(cb) = &progress_cb {
                    let stage_str = msg.get("stage").and_then(|v| v.as_str()).unwrap_or("");
                    let stage = map_worker_stage(stage_str);
                    let progress =
                        msg.get("progress").and_then(|v| v.as_f64()).unwrap_or(0.3) as f32;
                    let text = msg
                        .get("message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Working...")
                        .to_string();
                    cb(ProgressUpdate {
                        stage,
                        progress,
                        message: text,
                    });
                }
            }
            "error" => {
                let code = msg.get("code").and_then(|v| v.as_str()).unwrap_or("");
                let err_msg = msg
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown worker error")
                    .to_string();
                return Err(match code {
                    "gated_model_unauthorized" => Image3dError::GatedModelUnauthorized {
                        model: "stabilityai/stable-fast-3d".into(),
                        details: err_msg,
                    },
                    "model_missing" => Image3dError::ModelMissing {
                        model: "3d-model".into(),
                        details: err_msg,
                    },
                    "gpu_out_of_memory" => Image3dError::InsufficientVram {
                        gpu_name: worker.handshake.gpu_name.clone(),
                        required_mb: 7168,
                        available_mb: worker.handshake.vram_free_mb,
                    },
                    _ => Image3dError::WorkerProtocol(err_msg),
                });
            }
            "initialized" | "status_response" | "completed" | "model_installed"
            | "shutdown_ack" => {
                return Ok(msg);
            }
            other => {
                return Err(Image3dError::WorkerProtocol(format!(
                    "unexpected response type `{other}`"
                )));
            }
        }
    }
}

fn map_worker_stage(stage: &str) -> Image3dJobStage {
    match stage {
        "preparing_input" | "removing_background" => Image3dJobStage::PreparingInput,
        "loading_model" | "downloading_weights" => Image3dJobStage::LoadingModel,
        "generating" | "extracting_mesh" | "baking_texture" => Image3dJobStage::Generating,
        "exporting_glb" => Image3dJobStage::Exporting,
        _ => Image3dJobStage::Generating,
    }
}

fn parse_completed_output(
    fallback_provider: ModelKind,
    resp: &serde_json::Value,
) -> Result<ProviderGenerationOutput, Image3dError> {
    let provider = match resp.get("provider").and_then(|v| v.as_str()) {
        Some("triposr") => ModelKind::Triposr,
        Some("sf3d") => ModelKind::Sf3d,
        _ => fallback_provider,
    };
    let output_glb_path = resp
        .get("output_glb_path")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .ok_or_else(|| Image3dError::WorkerProtocol("missing output_glb_path".into()))?;
    let preprocessed_image_path = resp
        .get("preprocessed_image_path")
        .and_then(|v| v.as_str())
        .map(PathBuf::from);
    let model_id = resp
        .get("model_id")
        .and_then(|v| v.as_str())
        .unwrap_or(provider.key())
        .to_string();
    let model_revision = resp
        .get("model_revision")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let code_commit = resp
        .get("code_commit")
        .and_then(|v| v.as_str())
        .map(String::from);
    let vertex_count = resp
        .get("vertex_count")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let triangle_count = resp
        .get("triangle_count")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let texture_resolution = resp
        .get("texture_resolution")
        .and_then(|v| v.as_u64())
        .unwrap_or(1024) as u32;

    let mut timings_ms = BTreeMap::new();
    if let Some(obj) = resp.get("timings_ms").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(f) = v.as_f64() {
                timings_ms.insert(k.clone(), f);
            }
        }
    }

    Ok(ProviderGenerationOutput {
        provider,
        model_id,
        model_revision,
        code_commit,
        output_glb_path,
        preprocessed_image_path,
        vertex_count,
        triangle_count,
        texture_resolution,
        timings_ms,
    })
}
