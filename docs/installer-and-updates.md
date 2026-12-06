# Windows Offline Installer & GitHub Releases Update Guide

## 1. Directory Isolation Architecture (`%LOCALAPPDATA%\InteriorDesigner`)

To guarantee that no application update (whether via the in-app GitHub Releases updater or by running a newer `SpaceDesigner-Setup-vX.Y.Z.exe` installer) can ever overwrite or delete user work, the Windows installation is strictly partitioned into three independent zones under `%LOCALAPPDATA%\InteriorDesigner`:

```text
%LOCALAPPDATA%\InteriorDesigner\
├── app\                                  # [CODE ZONE] Replaced during updates
│   ├── InteriorDesigner.exe              # Desktop Launcher / Orchestrator
│   ├── server.exe                        # Axum backend + AI job coordinator
│   ├── web.exe                           # Bevy 3D editor client
│   ├── workers\image-to-3d\              # Python inference worker scripts
│   ├── migrations\                       # SQL migrations
│   ├── scripts\install-sf3d.py           # Ephemeral SF3D weight installer helper
│   └── runtime\                          # Portable Python 3.11.9 + C++ wheels + upstream repos
│
├── models\                               # [AI WEIGHTS ZONE] Preserved across updates
│   ├── triposr\                          # Bundled MIT-licensed TripoSR weights (config.yaml, model.ckpt)
│   ├── image-processing\u2net.onnx       # Bundled offline background segmentation model
│   ├── hf-cache\                         # Bundled offline DINOv2 / DINO ViT encoders
│   ├── torch-cache\                      # Bundled offline OpenCLIP ViT-B-32 weights
│   └── stable-fast-3d\                   # Gated SF3D weights downloaded via user HF token
│
└── data\                                 # [USER DATA ZONE] NEVER modified or deleted by updates
    ├── projects\                         # Local scenes (*.json, autosave.json, .last_open_path)
    ├── server-projects\                  # Server-saved projects (when running without PostgreSQL)
    ├── assets\uploads\furniture-assets\  # Generated 3D furniture library:
    │   ├── index.json                    #   Approved user furniture library index
    │   └── <asset_id>\                   #   Per-model folder:
    │       ├── optimized-model.glb       #     PBR textured 3D mesh used in scenes
    │       ├── original-model.glb        #     Raw reconstructed 3D mesh
    │       ├── thumbnail.png             #     Catalog preview thumbnail
    │       ├── source-image.png          #     Original input photo
    │       ├── preprocessed-image.png    #     Segmented foreground RGBA
    │       └── metadata.json             #     Dimensions, scale, provider & timings
    ├── config\user.env                   # Persistent user settings (OPENAI_API_KEY, etc.)
    └── logs\server.log                   # Backend diagnostic logs
```

### Why User Projects and Generated 3D Furniture Models Are Always Safe

1. **In-App Updates (`InteriorDesigner-AppUpdate-vX.Y.Z-windows-x64.zip`)**:
   - The update archive contains only the binaries and scripts inside `app/` (`InteriorDesigner.exe`, `server.exe`, `web.exe`, `workers/`, `migrations/`, `scripts/`).
   - During update application, only `app/` is backed up (`app.bak/`) and updated. The sibling `data/` and `models/` directories are outside `app/` and are never touched.
   - All furniture items in `data/projects/*.json` and `data/server-projects/*.json` reference generated 3D meshes by relative asset key (`furniture-assets/<asset_id>/optimized-model.glb`) resolved against `ASSET_ROOT = %LOCALAPPDATA%\InteriorDesigner\data\assets\uploads`, so every custom 3D model continues to load seamlessly after an update.
2. **Installer Upgrades (`SpaceDesigner-Setup-vX.Y.Z.exe`)**:
   - In `installer/InteriorDesigner.iss`, `[InstallDelete]` only cleans stale binaries inside `{app}\app`.
   - All directories under `{app}\data` and `{app}\models` carry `Flags: uninsneveruninstall`, and bundled model files use `Flags: onlyifdoesntexist uninsneveruninstall`.
3. **Uninstallation (`unins000.exe`)**:
   - By default, uninstalling removes `app/` and `.cache/`, while prompting the user with `TAK / YES` pre-selected to keep `data/` (projects and generated 3D furniture models) and `models/`. Silent uninstalls always preserve `data/` and `models/`.

---

## 2. Building the Full Offline Installer Locally

### Prerequisites (Packaging Machine Only)
- **Windows 11 x64** with **Visual Studio 2022 Build Tools** (`Desktop development with C++`)
- **Rust toolchain** (`1.97+`)
- **Inno Setup 6** (`ISCC.exe` in `C:\Program Files (x86)\Inno Setup 6\ISCC.exe` or on `PATH`)

### One-Command Packaging
From the repository root (`j:\CogiTech\3dPlanner`), run:

```powershell
.\scripts\pack-windows.ps1 -Version 0.1.0 -BuildInstaller
```

#### What `pack-windows.ps1` Does:
1. **Bootstraps the Offline AI Runtime (`scripts/prepare-ai-runtime.ps1 -InstallTripoSR`)**:
   - Downloads standalone CPython `3.11.9` into `runtime/python/`.
   - Installs pinned PyTorch (`cuda` or `directml`) and `workers/image-to-3d/requirements.lock.txt`.
   - Clones pinned upstream `stable-fast-3d` and `TripoSR` commits into `runtime/upstream/`.
   - Builds or installs prebuilt Windows x64 C++ wheels (`uv_unwrapper`, `texture_baker` compiled with `/std:c++17 /O2 /openmp`).
   - Caches `models/image-processing/u2net.onnx`, `facebook/dinov2-large`, `facebook/dino-vitb16`, `open_clip ViT-B-32`, and `stabilityai/TripoSR` (`config.yaml` + `model.ckpt`).
2. **Compiles Release Rust Binaries**:
   - Runs `scripts/cargo-vs.ps1 build --release -p server -p web -p launcher`.
3. **Stages Distribution Payload (`dist/staging/`)**:
   - Populates `dist/staging/app/`, `dist/staging/models/`, and skeleton `dist/staging/data/`.
4. **Produces Release Artifacts (`dist/`)**:
   - `dist/InteriorDesigner-AppUpdate-v0.1.0-windows-x64.zip` — lightweight code-only update package (~60–150 MB).
   - `dist/SpaceDesigner-Setup-v0.1.0.exe` (plus `.bin` slice files if >2 GB) — full offline Inno Setup installer.
   - `dist/sha256sums.txt` — SHA-256 checksums for all generated artifacts.

#### Useful Flags for Fast Iterative Builds:
- Skip AI bootstrap when `runtime/` and `models/` are already prepared:
  ```powershell
  .\scripts\pack-windows.ps1 -Version 0.1.0 -SkipAiBootstrap -BuildInstaller
  ```
- Package only the lightweight `AppUpdate.zip` when Rust binaries are already built:
  ```powershell
  .\scripts\pack-windows.ps1 -Version 0.1.0 -SkipAiBootstrap -SkipRustBuild
  ```

---

## 3. Stable Fast 3D (SF3D) Token Wizard During Installation

Because `stabilityai/stable-fast-3d` weights are gated on Hugging Face under the **Stability AI Community License**, they cannot be redistributed anonymously inside the public installer binary. Instead:

1. **Immediate Offline Fallback Included**:
   - The installer ships with **TripoSR** (`stabilityai/TripoSR`, MIT License), **U2Net** (`u2net.onnx`), and all **DINOv2 / DINO / OpenCLIP** encoders pre-cached offline. Even without internet access or a Hugging Face account, Image-to-3D generation works out of the box immediately after installation.
2. **Optional SF3D Wizard Step in Inno Setup**:
   - During setup, a custom wizard page (*"Model AI Image-to-3D — Stable Fast 3D (Opcjonalnie)"*) lets the user check:
     `"Pobierz i zainstaluj model Stable Fast 3D (wymaga tokenu Hugging Face i internetu)"`
     and paste their Hugging Face Read token (`hf_...`) after accepting the license at `https://huggingface.co/stabilityai/stable-fast-3d`.
3. **Zero-Persistence Ephemeral Token Handling**:
   - In `CurStepChanged(ssPostInstall)`, Inno Setup sets the `_EPHEMERAL_HF_TOK` environment variable in process memory via Win32 `SetEnvironmentVariableW` (so the token never appears on any command line or in Inno Setup log files).
   - It invokes `{app}\app\runtime\python\python.exe "{app}\app\scripts\install-sf3d.py" --models-root "{app}\models"`.
   - `install-sf3d.py` immediately pops `_EPHEMERAL_HF_TOK` from `os.environ`, downloads `config.yaml` and `model.safetensors` (pinned revision `f0c9a8ffd62cb1bbc8a7a53c9f87a0be1b6be778`) into `{app}\models\stable-fast-3d`, verifies non-empty files, writes `manifest.json` with SHA-256 checksums, and exits.
   - If the token is invalid or the gated license was not accepted on Hugging Face (exit code `2`) or if a network error occurs (exit code `3`), the installer offers a retry prompt or lets the user finish setup with the bundled TripoSR model.

---

## 4. GitHub Releases & In-App Updates

### Publishing a Release (Strictly On-Demand)
- Releases are **never** triggered automatically by `git push` (neither branch pushes nor tag pushes).
- Instead, releases are built and published strictly **on demand**:
  1. **Locally via `scripts/release.ps1` / `release-3dplanner` skill**: Run `.\scripts\release.ps1 -Version X.Y.Z -Publish` (or add `-BuildInstaller` to also compile `SpaceDesigner-Setup-vX.Y.Z.exe`). This builds the release binaries, packages `InteriorDesigner-AppUpdate-vX.Y.Z-windows-x64.zip` and `sha256sums.txt`, tags `vX.Y.Z`, and publishes the release to **GitHub Releases** via `gh release create`.
  2. **Manually on GitHub Actions (`workflow_dispatch`)**: Click **Run workflow** on `.github/workflows/release-windows.yml` in the GitHub Actions UI and enter the target `version` (`X.Y.Z`) to build and publish the release on demand.
- Full offline installer binaries (`SpaceDesigner-Setup-vX.Y.Z.exe` / `.bin`) built locally or on a self-hosted runner can also be attached to the same GitHub Release.

### How the In-App Updater Works
1. **Check (`GET /api/system/update-status`)**:
   - Queries the GitHub Releases API (`/repos/{owner}/{repo}/releases/latest`, overridable via `PLANNER_UPDATE_REPO`).
   - Compares the latest release version against the running `CARGO_PKG_VERSION`, locates the `InteriorDesigner-AppUpdate-vX.Y.Z-windows-x64.zip` asset and `sha256sums.txt`, and reports `can_download`, `can_self_update`, and `cached_zip_path` (if the archive was already downloaded to `.cache/updates/`).
2. **Step 1 — Download & Verify (`POST /api/system/update-download`)**:
   - Downloads the update archive into `%LOCALAPPDATA%\InteriorDesigner\.cache\updates\`.
   - Verifies the SHA-256 digest against `sha256sums.txt` when present and keeps the verified `.zip` in cache ready for installation without stopping the running editor or server.
3. **Step 2 — Install & Restart (`POST /api/system/update-apply`)**:
   - Reuses the cached `.zip` in `%LOCALAPPDATA%\InteriorDesigner\.cache\updates\` (or downloads and verifies it if not yet cached).
   - Stages `updater-runner.exe` from `{install_root}\app\InteriorDesigner.exe`, or extracts `InteriorDesigner.exe` directly from the downloaded `AppUpdate.zip` if the local launcher binary is missing.
   - Spawns `updater-runner.exe --apply-update` to atomically back up `app/` to `app.bak/`, extract the new `app/` binaries, leave `data/` and `models/` completely untouched, and restart `InteriorDesigner.exe`.
