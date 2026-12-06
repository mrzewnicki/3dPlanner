#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

//! Windows desktop launcher (`InteriorDesigner.exe`) and safe in-place `app/` updater.
//!
//! Normal mode:
//! - Resolves `{root}` (parent of `app/` when installed at `{root}/app/InteriorDesigner.exe`).
//! - Ensures user data directories (`data/projects`, `data/server-projects`, `data/assets/uploads`,
//!   `data/config`, `data/logs`, `models`, `.cache/image3d-jobs`) and starter `data/config/user.env`.
//! - Loads `data/config/user.env` and configures child environment variables so `server.exe` and
//!   `web.exe` store all user projects and generated 3D GLB furniture models inside `{root}/data/`.
//! - Spawns `server.exe` hidden (no console window; logs → `data/logs/server.log`), waits for
//!   `/health`, launches `web.exe`, and shuts down `server.exe` (process tree) when the editor
//!   window closes. On Windows, both children join a kill-on-close job so a launcher crash cannot
//!   leave backend/workers running.
//!
//! Update Apply mode (`--apply-update --zip <path> --root <root> [--wait-pid <pid>] [--no-relaunch]`):
//! - Waits for running `web.exe` / `server.exe` processes to release binary locks.
//! - Extracts the `AppUpdate` zip into a staging folder, backs up `{root}/app` replaceable files
//!   to `{root}/app.bak`, and overlays new files into `{root}/app/` while preserving `{root}/app/runtime/`,
//!   `{root}/data/` (projects + generated 3D GLB assets), and `{root}/models/` (SF3D + TripoSR).
//! - Rolls back from `{root}/app.bak` if any step fails, then relaunches `InteriorDesigner.exe`.

use flate2::read::DeflateDecoder;
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use std::os::windows::io::AsRawHandle;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Windows job that kills every assigned process (and their children) when the handle closes.
/// Ensures `server.exe` / Python workers die if the launcher exits or crashes.
#[cfg(target_os = "windows")]
struct KillOnCloseJob {
    handle: *mut std::ffi::c_void,
}

#[cfg(target_os = "windows")]
impl KillOnCloseJob {
    fn create() -> Option<Self> {
        #[repr(C)]
        struct JobObjectBasicLimitInformation {
            per_process_user_time_limit: i64,
            per_job_user_time_limit: i64,
            limit_flags: u32,
            minimum_working_set_size: usize,
            maximum_working_set_size: usize,
            active_process_limit: u32,
            affinity: usize,
            priority_class: u32,
            scheduling_class: u32,
        }

        #[repr(C)]
        struct IoCounters {
            read_operation_count: u64,
            write_operation_count: u64,
            other_operation_count: u64,
            read_transfer_count: u64,
            write_transfer_count: u64,
            other_transfer_count: u64,
        }

        #[repr(C)]
        struct JobObjectExtendedLimitInformation {
            basic_limit_information: JobObjectBasicLimitInformation,
            io_info: IoCounters,
            process_memory_limit: usize,
            job_memory_limit: usize,
            peak_process_memory_used: usize,
            peak_job_memory_used: usize,
        }

        const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
        const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateJobObjectW(
                job_attributes: *mut std::ffi::c_void,
                name: *const u16,
            ) -> *mut std::ffi::c_void;
            fn SetInformationJobObject(
                job: *mut std::ffi::c_void,
                job_object_info_class: i32,
                job_object_info: *mut std::ffi::c_void,
                job_object_info_length: u32,
            ) -> i32;
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }

        unsafe {
            let handle = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if handle.is_null() {
                return None;
            }

            let mut info = JobObjectExtendedLimitInformation {
                basic_limit_information: JobObjectBasicLimitInformation {
                    per_process_user_time_limit: 0,
                    per_job_user_time_limit: 0,
                    limit_flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                    minimum_working_set_size: 0,
                    maximum_working_set_size: 0,
                    active_process_limit: 0,
                    affinity: 0,
                    priority_class: 0,
                    scheduling_class: 0,
                },
                io_info: IoCounters {
                    read_operation_count: 0,
                    write_operation_count: 0,
                    other_operation_count: 0,
                    read_transfer_count: 0,
                    write_transfer_count: 0,
                    other_transfer_count: 0,
                },
                process_memory_limit: 0,
                job_memory_limit: 0,
                peak_process_memory_used: 0,
                peak_job_memory_used: 0,
            };

            let ok = SetInformationJobObject(
                handle,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                &mut info as *mut _ as *mut std::ffi::c_void,
                std::mem::size_of_val(&info) as u32,
            );
            if ok == 0 {
                CloseHandle(handle);
                return None;
            }

            Some(Self { handle })
        }
    }

    fn assign(&self, child: &Child) -> bool {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn AssignProcessToJobObject(
                job: *mut std::ffi::c_void,
                process: *mut std::ffi::c_void,
            ) -> i32;
        }

        let process = child.as_raw_handle() as *mut std::ffi::c_void;
        unsafe { AssignProcessToJobObject(self.handle, process) != 0 }
    }
}

#[cfg(target_os = "windows")]
impl Drop for KillOnCloseJob {
    fn drop(&mut self) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

const DEFAULT_USER_ENV: &str = "\
# Interior Designer — User Configuration
# This file lives in data/config/user.env and is preserved across all updates.

# Local server bind address and port
HOST=127.0.0.1
PORT=8080

# Optional OpenAI API key for AI floor-plan & furniture photo analysis
# OPENAI_API_KEY=sk-...
# OPENAI_MODEL=gpt-4o-mini

# Optional PostgreSQL connection string (leave commented to use local disk storage in data/server-projects)
# DATABASE_URL=postgres://planner:planner@127.0.0.1:5432/interior_designer

# GitHub Releases repository for in-app updates (owner/repo)
PLANNER_UPDATE_REPO=mrzewnicki/3dPlanner

# Local AI Image-to-3D device preference (auto | cuda | directml)
IMAGE3D_DEVICE=auto
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherMode {
    Normal,
    ApplyUpdate {
        zip_path: PathBuf,
        install_root: PathBuf,
        wait_pid: Option<u32>,
        relaunch: bool,
    },
}

#[derive(Debug, Clone)]
pub struct InstallLayout {
    pub root: PathBuf,
    pub app_dir: PathBuf,
    pub data_projects_dir: PathBuf,
    pub data_server_projects_dir: PathBuf,
    pub data_assets_uploads_dir: PathBuf,
    pub data_config_dir: PathBuf,
    pub data_logs_dir: PathBuf,
    pub user_env_path: PathBuf,
    pub models_dir: PathBuf,
    pub image3d_cache_dir: PathBuf,
}

impl InstallLayout {
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let app_dir = if root.join("app").is_dir() {
            root.join("app")
        } else {
            root.clone()
        };
        let data_dir = root.join("data");
        let data_config_dir = data_dir.join("config");
        Self {
            app_dir,
            data_projects_dir: data_dir.join("projects"),
            data_server_projects_dir: data_dir.join("server-projects"),
            data_assets_uploads_dir: data_dir.join("assets").join("uploads"),
            user_env_path: data_config_dir.join("user.env"),
            data_config_dir,
            data_logs_dir: data_dir.join("logs"),
            models_dir: root.join("models"),
            image3d_cache_dir: root.join(".cache").join("image3d-jobs"),
            root,
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    match parse_cli_args(&args) {
        Ok(LauncherMode::Normal) => {
            if let Err(err) = run_normal_launcher() {
                show_launcher_error("Interior Designer launcher error", &err);
                std::process::exit(1);
            }
        }
        Ok(LauncherMode::ApplyUpdate {
            zip_path,
            install_root,
            wait_pid,
            relaunch,
        }) => {
            if let Err(err) = run_apply_update(&zip_path, &install_root, wait_pid, relaunch) {
                let _ = log_update_message(
                    &install_root,
                    &format!("ERROR applying update from {}: {err}", zip_path.display()),
                );
                show_launcher_error("Interior Designer update error", &err);
                std::process::exit(1);
            }
        }
        Err(err) => {
            show_launcher_error("Interior Designer", &err);
            std::process::exit(2);
        }
    }
}

fn show_launcher_error(title: &str, message: &str) {
    eprintln!("{title}: {message}");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        let to_wide = |s: &str| -> Vec<u16> {
            std::ffi::OsStr::new(s)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };
        let title_w = to_wide(title);
        let message_w = to_wide(message);
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(
                hwnd: *mut std::ffi::c_void,
                text: *const u16,
                caption: *const u16,
                utype: u32,
            ) -> i32;
        }
        const MB_OK: u32 = 0x0000_0000;
        const MB_ICONERROR: u32 = 0x0000_0010;
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message_w.as_ptr(),
                title_w.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

pub fn parse_cli_args(args: &[String]) -> Result<LauncherMode, String> {
    if args.is_empty() {
        return Ok(LauncherMode::Normal);
    }
    let mut apply_update = false;
    let mut zip_path: Option<PathBuf> = None;
    let mut install_root: Option<PathBuf> = None;
    let mut wait_pid: Option<u32> = None;
    let mut relaunch = true;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--apply-update" => {
                apply_update = true;
                i += 1;
            }
            "--zip" => {
                let val = args.get(i + 1).ok_or("missing value for --zip")?;
                zip_path = Some(PathBuf::from(val));
                i += 2;
            }
            "--root" => {
                let val = args.get(i + 1).ok_or("missing value for --root")?;
                install_root = Some(PathBuf::from(val));
                i += 2;
            }
            "--wait-pid" => {
                let val = args.get(i + 1).ok_or("missing value for --wait-pid")?;
                wait_pid = Some(
                    val.parse::<u32>()
                        .map_err(|e| format!("invalid --wait-pid '{val}': {e}"))?,
                );
                i += 2;
            }
            "--no-relaunch" => {
                relaunch = false;
                i += 1;
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
    }

    if !apply_update {
        return Ok(LauncherMode::Normal);
    }

    let zip_path = zip_path.ok_or("--apply-update requires --zip <path>")?;
    let install_root = install_root.ok_or("--apply-update requires --root <root>")?;

    Ok(LauncherMode::ApplyUpdate {
        zip_path,
        install_root,
        wait_pid,
        relaunch,
    })
}

/// Resolve installation root from executable path.
/// If running from `{root}/app/InteriorDesigner.exe`, returns `{root}`.
pub fn resolve_install_root(exe_path: &Path) -> PathBuf {
    if let Ok(env_root) = env::var("PLANNER_INSTALL_ROOT") {
        let trimmed = env_root.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let exe_dir = exe_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if exe_dir
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("app"))
        && let Some(parent) = exe_dir.parent()
    {
        return parent.to_path_buf();
    }
    exe_dir
}

pub fn ensure_install_layout_and_user_env(
    root: &Path,
) -> Result<(InstallLayout, BTreeMap<String, String>), String> {
    let layout = InstallLayout::from_root(root);
    for dir in [
        &layout.data_projects_dir,
        &layout.data_server_projects_dir,
        &layout.data_assets_uploads_dir,
        &layout.data_config_dir,
        &layout.data_logs_dir,
        &layout.models_dir,
        &layout.image3d_cache_dir,
    ] {
        fs::create_dir_all(dir)
            .map_err(|e| format!("failed to create directory {}: {e}", dir.display()))?;
    }

    if !layout.user_env_path.exists() {
        fs::write(&layout.user_env_path, DEFAULT_USER_ENV).map_err(|e| {
            format!(
                "failed to create starter config {}: {e}",
                layout.user_env_path.display()
            )
        })?;
    }

    let raw_env = fs::read_to_string(&layout.user_env_path)
        .map_err(|e| format!("failed reading {}: {e}", layout.user_env_path.display()))?;
    let parsed = parse_env_file(&raw_env);
    Ok((layout, parsed))
}

pub fn parse_env_file(contents: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        let mut val = v.trim();
        if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
            || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
        {
            val = &val[1..val.len() - 1];
        }
        map.insert(key.to_string(), val.to_string());
    }
    map
}

pub fn build_child_environment(
    layout: &InstallLayout,
    user_env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env_map = BTreeMap::new();
    for (k, v) in user_env {
        env_map.insert(k.clone(), v.clone());
    }

    let host = env_map
        .get("HOST")
        .cloned()
        .or_else(|| env::var("HOST").ok())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let port = env_map
        .get("PORT")
        .cloned()
        .or_else(|| env::var("PORT").ok())
        .unwrap_or_else(|| "8080".to_string());

    env_map.insert("HOST".into(), host.clone());
    env_map.insert("PORT".into(), port.clone());
    env_map
        .entry("INTERIOR_API_URL".into())
        .or_insert_with(|| format!("http://{host}:{port}"));
    env_map
        .entry("PLANNER_UPDATE_REPO".into())
        .or_insert_with(|| "mrzewnicki/3dPlanner".into());

    env_map.insert(
        "PLANNER_INSTALL_ROOT".into(),
        layout.root.display().to_string(),
    );
    env_map.insert(
        "PLANNER_WORKSPACE_ROOT".into(),
        layout.root.display().to_string(),
    );
    env_map.insert(
        "ASSET_ROOT".into(),
        layout.data_assets_uploads_dir.display().to_string(),
    );
    env_map.insert(
        "PLANNER_PROJECTS_DIR".into(),
        layout.data_projects_dir.display().to_string(),
    );
    env_map.insert(
        "PLANNER_SERVER_PROJECTS_DIR".into(),
        layout.data_server_projects_dir.display().to_string(),
    );
    env_map.insert(
        "IMAGE3D_MODELS_ROOT".into(),
        layout.models_dir.display().to_string(),
    );
    env_map.insert(
        "IMAGE3D_WORK_DIR".into(),
        layout.image3d_cache_dir.display().to_string(),
    );

    let python_exe = if layout
        .app_dir
        .join("runtime")
        .join("python")
        .join("python.exe")
        .is_file()
    {
        layout
            .app_dir
            .join("runtime")
            .join("python")
            .join("python.exe")
    } else {
        layout
            .root
            .join("runtime")
            .join("python")
            .join("python.exe")
    };
    let worker_script = if layout
        .app_dir
        .join("workers")
        .join("image-to-3d")
        .join("worker.py")
        .is_file()
    {
        layout
            .app_dir
            .join("workers")
            .join("image-to-3d")
            .join("worker.py")
    } else {
        layout
            .root
            .join("workers")
            .join("image-to-3d")
            .join("worker.py")
    };
    let upstream_root = if layout.app_dir.join("runtime").join("upstream").is_dir() {
        layout.app_dir.join("runtime").join("upstream")
    } else {
        layout.root.join("runtime").join("upstream")
    };

    env_map
        .entry("IMAGE3D_PYTHON_EXE".into())
        .or_insert_with(|| python_exe.display().to_string());
    env_map
        .entry("IMAGE3D_WORKER_SCRIPT".into())
        .or_insert_with(|| worker_script.display().to_string());
    env_map
        .entry("IMAGE3D_UPSTREAM_ROOT".into())
        .or_insert_with(|| upstream_root.display().to_string());

    env_map
}

fn find_binary(layout: &InstallLayout, exe_dir: &Path, bin_name: &str) -> Result<PathBuf, String> {
    let candidates = [
        exe_dir.join(bin_name),
        layout.app_dir.join(bin_name),
        layout.root.join("app").join(bin_name),
        layout.root.join(bin_name),
    ];
    for c in &candidates {
        if c.is_file() {
            return Ok(c.clone());
        }
    }
    Err(format!(
        "could not find `{bin_name}` in {} or {}",
        exe_dir.display(),
        layout.app_dir.display()
    ))
}

fn run_normal_launcher() -> Result<(), String> {
    let exe_path = env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let exe_dir = exe_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let root = resolve_install_root(&exe_path);
    let (layout, user_env) = ensure_install_layout_and_user_env(&root)?;
    let child_env = build_child_environment(&layout, &user_env);

    let server_bin = find_binary(
        &layout,
        &exe_dir,
        if cfg!(windows) {
            "server.exe"
        } else {
            "server"
        },
    )?;
    let web_bin = find_binary(
        &layout,
        &exe_dir,
        if cfg!(windows) { "web.exe" } else { "web" },
    )?;

    let log_file_path = layout.data_logs_dir.join("server.log");
    let log_stdout = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_file_path)
        .map_err(|e| format!("failed opening {}: {e}", log_file_path.display()))?;
    let log_stderr = log_stdout
        .try_clone()
        .map_err(|e| format!("failed cloning server log handle: {e}"))?;

    // Keep children in a kill-on-close job so a launcher crash cannot leave server/workers alive.
    #[cfg(target_os = "windows")]
    let job = KillOnCloseJob::create();

    let mut server_cmd = Command::new(&server_bin);
    server_cmd
        .current_dir(&layout.root)
        .envs(&child_env)
        .stdout(Stdio::from(log_stdout))
        .stderr(Stdio::from(log_stderr));
    #[cfg(target_os = "windows")]
    server_cmd.creation_flags(CREATE_NO_WINDOW);

    let health_url = format!(
        "{}/health",
        child_env
            .get("INTERIOR_API_URL")
            .cloned()
            .unwrap_or_else(|| "http://127.0.0.1:8080".into())
            .trim_end_matches('/')
    );
    if http_ok(&health_url) {
        return Err(format!(
            "API already responding at {health_url}. Another Interior Designer / server.exe is using this port, so this install cannot start its own backend.\n\nClose the other instance (and any `target\\debug\\server.exe`), then launch again.\nDetails: {}",
            layout.data_logs_dir.join("server.log").display()
        ));
    }

    let mut server_child = server_cmd
        .spawn()
        .map_err(|e| format!("failed to spawn {}: {e}", server_bin.display()))?;
    #[cfg(target_os = "windows")]
    if let Some(job) = job.as_ref() {
        let _ = job.assign(&server_child);
    }

    if let Err(err) = wait_for_server_health(&health_url, &mut server_child, Duration::from_secs(15))
    {
        terminate_child(&mut server_child);
        return Err(err);
    }

    let mut web_cmd = Command::new(&web_bin);
    web_cmd.current_dir(&layout.root).envs(&child_env);
    // Hide any residual console for console-subsystem builds; release web.exe is GUI subsystem.
    #[cfg(target_os = "windows")]
    web_cmd.creation_flags(CREATE_NO_WINDOW);

    let mut web_child = match web_cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            terminate_child(&mut server_child);
            return Err(format!("failed to spawn {}: {err}", web_bin.display()));
        }
    };
    #[cfg(target_os = "windows")]
    if let Some(job) = job.as_ref() {
        let _ = job.assign(&web_child);
    }

    let _ = web_child.wait();
    terminate_child(&mut server_child);
    Ok(())
}

fn http_ok(url: &str) -> bool {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(400))
        .timeout_read(Duration::from_millis(400))
        .build();
    matches!(agent.get(url).call(), Ok(resp) if (200..300).contains(&resp.status()))
}

fn wait_for_server_health(
    health_url: &str,
    server_child: &mut Child,
    timeout: Duration,
) -> Result<(), String> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        match server_child.try_wait() {
            Ok(Some(status)) => {
                return Err(format!(
                    "server.exe exited before becoming ready ({status}). \
Port is often already in use by another Interior Designer / `server.exe` \
(e.g. a local `target\\debug\\server.exe`). Close that process, check data/logs/server.log, then retry."
                ));
            }
            Ok(None) => {}
            Err(e) => return Err(format!("failed polling server.exe status: {e}")),
        }

        if http_ok(health_url) {
            // Require our child to still be alive so we do not attach web.exe to a foreign server.
            match server_child.try_wait() {
                Ok(None) => return Ok(()),
                Ok(Some(status)) => {
                    return Err(format!(
                        "server.exe exited right after /health became reachable ({status}). \
Another process may own {health_url}."
                    ));
                }
                Err(e) => return Err(format!("failed polling server.exe status: {e}")),
            }
        }
        thread::sleep(Duration::from_millis(200));
    }
    Err(format!(
        "timed out waiting for server health at {health_url} ({}s)",
        timeout.as_secs()
    ))
}

fn terminate_child(child: &mut Child) {
    if let Ok(None) = child.try_wait() {
        #[cfg(target_os = "windows")]
        {
            // /T kills the whole tree (server + Python image-to-3d workers).
            let pid = child.id().to_string();
            let _ = Command::new("taskkill")
                .args(["/PID", &pid, "/T", "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            let _ = child.wait();
            return;
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn log_update_message(root: &Path, msg: &str) -> std::io::Result<()> {
    let log_dir = root.join("data").join("logs");
    let _ = fs::create_dir_all(&log_dir);
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_dir.join("updater.log"))?;
    writeln!(f, "{msg}")
}

fn wait_for_processes_and_locks(app_dir: &Path, wait_pid: Option<u32>, timeout: Duration) {
    let start = Instant::now();
    #[cfg(target_os = "windows")]
    if let Some(pid) = wait_pid {
        // Give the server a moment to flush HTTP response and exit gracefully
        while start.elapsed() < Duration::from_secs(5) {
            let output = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            if let Ok(out) = output {
                let txt = String::from_utf8_lossy(&out.stdout);
                if !txt.contains(&pid.to_string()) {
                    break;
                }
            } else {
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        // Close web.exe and server.exe if still running so binary files in app/ can be replaced
        for image_name in ["web.exe", "server.exe"] {
            let _ = Command::new("taskkill")
                .args(["/F", "/IM", image_name])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = wait_pid;

    let tracked_bins = [
        app_dir.join("server.exe"),
        app_dir.join("web.exe"),
        app_dir.join("InteriorDesigner.exe"),
    ];
    while start.elapsed() < timeout {
        let mut all_unlocked = true;
        for bin in &tracked_bins {
            if bin.is_file()
                && OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(bin)
                    .is_err()
            {
                all_unlocked = false;
                break;
            }
        }
        if all_unlocked {
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }
}

pub fn run_apply_update(
    zip_path: &Path,
    install_root: &Path,
    wait_pid: Option<u32>,
    relaunch: bool,
) -> Result<(), String> {
    let _ = log_update_message(
        install_root,
        &format!(
            "Starting update apply from {} into {}",
            zip_path.display(),
            install_root.display()
        ),
    );
    let app_dir = install_root.join("app");
    wait_for_processes_and_locks(&app_dir, wait_pid, Duration::from_secs(30));

    apply_update_archive(zip_path, install_root)?;

    let _ = log_update_message(install_root, "Update applied successfully.");

    if relaunch {
        let launcher_exe = app_dir.join(if cfg!(windows) {
            "InteriorDesigner.exe"
        } else {
            "InteriorDesigner"
        });
        if launcher_exe.is_file() {
            let mut cmd = Command::new(&launcher_exe);
            cmd.current_dir(install_root);
            let _ = cmd.spawn();
        }
    }
    Ok(())
}

/// Safely apply an `AppUpdate.zip` archive to `{install_root}/app` ONLY.
///
/// Guarantees:
/// - `{install_root}/data` (projects, server-projects, generated 3D GLB assets, user.env) is NEVER modified.
/// - `{install_root}/models` (SF3D, TripoSR, U2Net, encoders) is NEVER modified.
/// - `{install_root}/app/runtime` is preserved in-place when not replaced by the zip.
/// - Replaced files in `{install_root}/app` are backed up to `{install_root}/app.bak` and restored on failure.
pub fn apply_update_archive(zip_path: &Path, install_root: &Path) -> Result<(), String> {
    if !zip_path.is_file() {
        return Err(format!("update archive not found: {}", zip_path.display()));
    }

    let app_dir = install_root.join("app");
    let stage_dir = install_root.join("app.update-stage");
    let backup_dir = install_root.join("app.bak");

    if stage_dir.exists() {
        fs::remove_dir_all(&stage_dir)
            .map_err(|e| format!("failed cleaning {}: {e}", stage_dir.display()))?;
    }
    fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("failed creating {}: {e}", stage_dir.display()))?;

    if let Err(err) = extract_zip_to_app_stage(zip_path, &stage_dir) {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(err);
    }

    // Collect relative file paths staged for update
    let mut staged_files = Vec::new();
    collect_relative_files(&stage_dir, &stage_dir, &mut staged_files)?;
    if staged_files.is_empty() {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err("update archive contained no files".into());
    }

    // Prepare clean backup directory (`app.bak`) for any existing files in `app/` that will be overwritten
    // plus standard top-level code folders (`workers`, `migrations`) and binaries.
    if backup_dir.exists() {
        fs::remove_dir_all(&backup_dir)
            .map_err(|e| format!("failed cleaning old {}: {e}", backup_dir.display()))?;
    }
    fs::create_dir_all(&backup_dir)
        .map_err(|e| format!("failed creating {}: {e}", backup_dir.display()))?;

    fs::create_dir_all(&app_dir)
        .map_err(|e| format!("failed creating {}: {e}", app_dir.display()))?;

    let mut backed_up_rel_paths = Vec::new();
    for rel in &staged_files {
        let existing = app_dir.join(rel);
        if existing.is_file() {
            let bak_target = backup_dir.join(rel);
            if let Some(parent) = bak_target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed creating backup dir: {e}"))?;
            }
            fs::copy(&existing, &bak_target).map_err(|e| {
                format!(
                    "failed backing up {} to {}: {e}",
                    existing.display(),
                    bak_target.display()
                )
            })?;
            backed_up_rel_paths.push(rel.clone());
        }
    }

    // Apply staged files into `{install_root}/app/`
    let apply_res = (|| -> Result<(), String> {
        for rel in &staged_files {
            let src = stage_dir.join(rel);
            let dst = app_dir.join(rel);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed creating {}: {e}", parent.display()))?;
            }
            fs::copy(&src, &dst)
                .map_err(|e| format!("failed writing updated file {}: {e}", dst.display()))?;
        }
        Ok(())
    })();

    let _ = fs::remove_dir_all(&stage_dir);

    if let Err(err) = apply_res {
        // Roll back from app.bak
        for rel in &backed_up_rel_paths {
            let bak_src = backup_dir.join(rel);
            let dst = app_dir.join(rel);
            let _ = fs::copy(&bak_src, &dst);
        }
        return Err(format!("update failed and was rolled back from app.bak: {err}"));
    }

    Ok(())
}

fn collect_relative_files(
    base: &Path,
    current: &Path,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let entries =
        fs::read_dir(current).map_err(|e| format!("failed reading {}: {e}", current.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            collect_relative_files(base, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|e| e.to_string())?
                .to_path_buf();
            out.push(rel);
        }
    }
    Ok(())
}

/// Normalize a zip entry path so it is strictly relative to `app/`, rejecting path traversal or `data/`/`models/` targets.
fn sanitize_app_zip_entry_path(raw_name: &str) -> Result<Option<PathBuf>, String> {
    let normalized = raw_name.replace('\\', "/");
    let trimmed = normalized.trim_start_matches('/');
    if trimmed.is_empty() || trimmed.ends_with('/') {
        return Ok(None);
    }

    let mut parts = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(os) => {
                let s = os
                    .to_str()
                    .ok_or_else(|| format!("non-UTF8 zip entry path: {raw_name}"))?;
                parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("unsafe zip entry path rejected: {raw_name}"));
            }
        }
    }

    if parts.is_empty() {
        return Ok(None);
    }

    // If archive entries are rooted under `app/...`, strip the leading `app/` prefix.
    let slice = if parts[0].eq_ignore_ascii_case("app") {
        &parts[1..]
    } else {
        &parts[..]
    };

    if slice.is_empty() {
        return Ok(None);
    }

    // Guardrail: never allow an archive without `app/` prefix to write into `data/` or `models/`.
    if slice[0].eq_ignore_ascii_case("data") || slice[0].eq_ignore_ascii_case("models") {
        return Err(format!(
            "zip entry `{raw_name}` targets protected user/model directory `{}`",
            slice[0]
        ));
    }

    let mut rel = PathBuf::new();
    for p in slice {
        rel.push(p);
    }
    Ok(Some(rel))
}

/// Extract a standard `.zip` archive (supporting Store=0 and Deflate=8 via Central Directory) into `stage_dir`.
fn extract_zip_to_app_stage(zip_path: &Path, stage_dir: &Path) -> Result<(), String> {
    let bytes =
        fs::read(zip_path).map_err(|e| format!("failed reading {}: {e}", zip_path.display()))?;
    if bytes.len() < 22 {
        return Err("invalid zip archive (too short)".into());
    }

    // Locate End of Central Directory (EOCD) signature 0x06054b50
    let max_comment = 65535usize;
    let min_eocd_pos = bytes.len().saturating_sub(22 + max_comment);
    let mut eocd_pos = None;
    for pos in (min_eocd_pos..=bytes.len() - 22).rev() {
        if &bytes[pos..pos + 4] == b"PK\x05\x06" {
            eocd_pos = Some(pos);
            break;
        }
    }
    let eocd = eocd_pos.ok_or("corrupt zip archive (EOCD signature not found)")?;
    let total_entries = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
    let cd_size = u32::from_le_bytes([
        bytes[eocd + 12],
        bytes[eocd + 13],
        bytes[eocd + 14],
        bytes[eocd + 15],
    ]) as usize;
    let cd_offset = u32::from_le_bytes([
        bytes[eocd + 16],
        bytes[eocd + 17],
        bytes[eocd + 18],
        bytes[eocd + 19],
    ]) as usize;

    if cd_offset.saturating_add(cd_size) > bytes.len() {
        return Err("corrupt zip archive (central directory out of bounds)".into());
    }

    let mut cursor = cd_offset;
    for _ in 0..total_entries {
        if cursor + 46 > bytes.len() || &bytes[cursor..cursor + 4] != b"PK\x01\x02" {
            return Err("corrupt zip central directory entry".into());
        }
        let method = u16::from_le_bytes([bytes[cursor + 10], bytes[cursor + 11]]);
        let comp_size = u32::from_le_bytes([
            bytes[cursor + 20],
            bytes[cursor + 21],
            bytes[cursor + 22],
            bytes[cursor + 23],
        ]) as usize;
        let uncomp_size = u32::from_le_bytes([
            bytes[cursor + 24],
            bytes[cursor + 25],
            bytes[cursor + 26],
            bytes[cursor + 27],
        ]) as usize;
        let name_len = u16::from_le_bytes([bytes[cursor + 28], bytes[cursor + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[cursor + 30], bytes[cursor + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[cursor + 32], bytes[cursor + 33]]) as usize;
        let local_header_offset = u32::from_le_bytes([
            bytes[cursor + 42],
            bytes[cursor + 43],
            bytes[cursor + 44],
            bytes[cursor + 45],
        ]) as usize;

        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        if name_end + extra_len + comment_len > bytes.len() {
            return Err("corrupt zip entry name bounds".into());
        }
        let raw_name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| "zip entry name is not valid UTF-8")?;
        cursor = name_end + extra_len + comment_len;

        let Some(rel_path) = sanitize_app_zip_entry_path(raw_name)? else {
            continue;
        };

        if local_header_offset + 30 > bytes.len()
            || &bytes[local_header_offset..local_header_offset + 4] != b"PK\x03\x04"
        {
            return Err(format!("corrupt local file header for `{raw_name}`"));
        }
        let l_name_len = u16::from_le_bytes([
            bytes[local_header_offset + 26],
            bytes[local_header_offset + 27],
        ]) as usize;
        let l_extra_len = u16::from_le_bytes([
            bytes[local_header_offset + 28],
            bytes[local_header_offset + 29],
        ]) as usize;
        let data_start = local_header_offset + 30 + l_name_len + l_extra_len;
        let data_end = data_start.saturating_add(comp_size);
        if data_end > bytes.len() {
            return Err(format!("compressed data out of bounds for `{raw_name}`"));
        }
        let comp_slice = &bytes[data_start..data_end];

        let decoded = match method {
            0 => comp_slice.to_vec(),
            8 => {
                let mut decoder = DeflateDecoder::new(comp_slice);
                let mut out = Vec::with_capacity(uncomp_size);
                decoder
                    .read_to_end(&mut out)
                    .map_err(|e| format!("deflate error in `{raw_name}`: {e}"))?;
                out
            }
            other => {
                return Err(format!(
                    "unsupported zip compression method {other} for `{raw_name}`"
                ));
            }
        };

        if decoded.len() != uncomp_size {
            return Err(format!(
                "size mismatch for `{raw_name}` (expected {uncomp_size}, got {})",
                decoded.len()
            ));
        }

        let target = stage_dir.join(rel_path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed creating {}: {e}", parent.display()))?;
        }
        let mut f = File::create(&target)
            .map_err(|e| format!("failed creating {}: {e}", target.display()))?;
        f.write_all(&decoded)
            .map_err(|e| format!("failed writing {}: {e}", target.display()))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;

    fn build_test_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut cd = Vec::new();

        for &(name, data, deflate) in entries {
            let local_offset = buf.len() as u32;
            let (method, payload) = if deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).unwrap();
                (8u16, enc.finish().unwrap())
            } else {
                (0u16, data.to_vec())
            };
            let comp_len = payload.len() as u32;
            let uncomp_len = data.len() as u32;
            let name_bytes = name.as_bytes();

            // Local file header
            buf.extend_from_slice(b"PK\x03\x04");
            buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
            buf.extend_from_slice(&0u16.to_le_bytes()); // flags
            buf.extend_from_slice(&method.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
            buf.extend_from_slice(&0u16.to_le_bytes()); // mod date
            buf.extend_from_slice(&0u32.to_le_bytes()); // crc32 (unused by reader)
            buf.extend_from_slice(&comp_len.to_le_bytes());
            buf.extend_from_slice(&uncomp_len.to_le_bytes());
            buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
            buf.extend_from_slice(name_bytes);
            buf.extend_from_slice(&payload);

            // Central directory header
            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&20u16.to_le_bytes()); // version made by
            cd.extend_from_slice(&20u16.to_le_bytes()); // version needed
            cd.extend_from_slice(&0u16.to_le_bytes()); // flags
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes()); // crc32
            cd.extend_from_slice(&comp_len.to_le_bytes());
            cd.extend_from_slice(&uncomp_len.to_le_bytes());
            cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes()); // extra
            cd.extend_from_slice(&0u16.to_le_bytes()); // comment
            cd.extend_from_slice(&0u16.to_le_bytes()); // disk
            cd.extend_from_slice(&0u16.to_le_bytes()); // int attrs
            cd.extend_from_slice(&0u32.to_le_bytes()); // ext attrs
            cd.extend_from_slice(&local_offset.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }

        let cd_offset = buf.len() as u32;
        let cd_size = cd.len() as u32;
        buf.extend_from_slice(&cd);

        // EOCD
        buf.extend_from_slice(b"PK\x05\x06");
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buf.extend_from_slice(&cd_size.to_le_bytes());
        buf.extend_from_slice(&cd_offset.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf
    }

    #[test]
    fn resolves_parent_when_running_from_app_subdir() {
        let p = PathBuf::from(r"C:\Users\alice\AppData\Local\InteriorDesigner\app\InteriorDesigner.exe");
        // Without PLANNER_INSTALL_ROOT override
        if env::var("PLANNER_INSTALL_ROOT").is_err() {
            assert_eq!(
                resolve_install_root(&p),
                PathBuf::from(r"C:\Users\alice\AppData\Local\InteriorDesigner")
            );
        }
    }

    #[test]
    fn creates_data_zones_and_loads_user_env_without_overwriting() {
        let root = env::temp_dir().join(format!(
            "planner-launcher-layout-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("app")).unwrap();

        let (layout, env_map) = ensure_install_layout_and_user_env(&root).unwrap();
        assert!(layout.data_projects_dir.is_dir());
        assert!(layout.data_server_projects_dir.is_dir());
        assert!(layout.data_assets_uploads_dir.is_dir());
        assert!(layout.user_env_path.is_file());
        assert_eq!(env_map.get("PORT").map(String::as_str), Some("8080"));

        // Customizing user.env must survive subsequent runs
        fs::write(
            &layout.user_env_path,
            "PORT=9091\nOPENAI_API_KEY=\"sk-custom-test\"\n",
        )
        .unwrap();
        let (_, env_map2) = ensure_install_layout_and_user_env(&root).unwrap();
        assert_eq!(env_map2.get("PORT").map(String::as_str), Some("9091"));
        assert_eq!(
            env_map2.get("OPENAI_API_KEY").map(String::as_str),
            Some("sk-custom-test")
        );

        let child_env = build_child_environment(&layout, &env_map2);
        assert_eq!(
            child_env.get("INTERIOR_API_URL").map(String::as_str),
            Some("http://127.0.0.1:9091")
        );
        assert_eq!(
            child_env.get("ASSET_ROOT").map(String::as_str),
            Some(layout.data_assets_uploads_dir.to_str().unwrap())
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn apply_update_replaces_only_app_and_preserves_user_projects_glb_models_and_weights() {
        let root = env::temp_dir().join(format!(
            "planner-launcher-update-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);

        // 1. Seed existing installation with user projects, generated 3D GLB furniture models, AI weights, and runtime
        let app_dir = root.join("app");
        let runtime_dir = app_dir.join("runtime").join("python");
        let projects_dir = root.join("data").join("projects");
        let furniture_assets_dir = root
            .join("data")
            .join("assets")
            .join("uploads")
            .join("furniture-assets")
            .join("chair-123");
        let sf3d_dir = root.join("models").join("stable-fast-3d");

        fs::create_dir_all(&runtime_dir).unwrap();
        fs::create_dir_all(&projects_dir).unwrap();
        fs::create_dir_all(&furniture_assets_dir).unwrap();
        fs::create_dir_all(&sf3d_dir).unwrap();

        fs::write(app_dir.join("server.exe"), b"old-server-v1").unwrap();
        fs::write(app_dir.join("web.exe"), b"old-web-v1").unwrap();
        fs::write(runtime_dir.join("python.exe"), b"bundled-python-311").unwrap();
        fs::write(projects_dir.join("my_home.json"), b"{\"project\":\"precious\"}").unwrap();
        fs::write(
            furniture_assets_dir.join("optimized-model.glb"),
            b"glTF-user-generated-chair",
        )
        .unwrap();
        fs::write(
            sf3d_dir.join("model.safetensors"),
            b"sf3d-weights-do-not-touch",
        )
        .unwrap();

        // 2. Build an AppUpdate.zip containing v2 binaries + worker script
        let zip_bytes = build_test_zip(&[
            ("app/server.exe", b"new-server-v2", true),
            ("app/web.exe", b"new-web-v2", true),
            ("app/workers/image-to-3d/worker.py", b"# worker v2\n", false),
        ]);
        let zip_path = root.join("AppUpdate.zip");
        fs::write(&zip_path, &zip_bytes).unwrap();

        // 3. Apply update
        apply_update_archive(&zip_path, &root).unwrap();

        // 4. Verify app/ binaries updated and app.bak/ created
        assert_eq!(fs::read(app_dir.join("server.exe")).unwrap(), b"new-server-v2");
        assert_eq!(fs::read(app_dir.join("web.exe")).unwrap(), b"new-web-v2");
        assert_eq!(
            fs::read(app_dir.join("workers/image-to-3d/worker.py")).unwrap(),
            b"# worker v2\n"
        );
        assert_eq!(
            fs::read(root.join("app.bak/server.exe")).unwrap(),
            b"old-server-v1"
        );

        // 5. Verify bundled runtime, user projects, generated 3D GLB models, and AI weights are 100% intact
        assert_eq!(
            fs::read(runtime_dir.join("python.exe")).unwrap(),
            b"bundled-python-311"
        );
        assert_eq!(
            fs::read(projects_dir.join("my_home.json")).unwrap(),
            b"{\"project\":\"precious\"}"
        );
        assert_eq!(
            fs::read(furniture_assets_dir.join("optimized-model.glb")).unwrap(),
            b"glTF-user-generated-chair"
        );
        assert_eq!(
            fs::read(sf3d_dir.join("model.safetensors")).unwrap(),
            b"sf3d-weights-do-not-touch"
        );

        // 6. Verify malicious zip entries targeting data/ or traversal are rejected
        let bad_zip = build_test_zip(&[("data/projects/my_home.json", b"wiped", false)]);
        let bad_zip_path = root.join("BadUpdate.zip");
        fs::write(&bad_zip_path, &bad_zip).unwrap();
        assert!(apply_update_archive(&bad_zip_path, &root).is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
