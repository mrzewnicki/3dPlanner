---
name: release-3dplanner
description: Build, package, tag, and publish new Windows releases and GitHub Releases updates for Interior Designer (3dPlanner). Use when the user asks to create a new release, bump the version, build the Windows installer or update zip, or publish a version to GitHub Releases.
---

# Release Interior Designer (3dPlanner)

Build, package, tag, and publish new Windows releases and in-app update bundles for **Interior Designer 3D Planner** (`CogiTech/3dPlanner`).

> **On-Demand Only:** Releases are **never** triggered automatically on `git push` (neither branch pushes nor `v*.*.*` tag pushes). Publishing a release happens strictly **on demand** — either locally by running `.\scripts\release.ps1 -Version X.Y.Z -Publish` (via this `release-3dplanner` skill) or manually via the **Run workflow** (`workflow_dispatch`) button on `.github/workflows/release-windows.yml` in GitHub Actions.

## Release Modes

### 1. Fast App Update Release (~1-2 min, default)

Produces the lightweight code-only update archive and checksums:
- `dist/InteriorDesigner-AppUpdate-vX.Y.Z-windows-x64.zip`
- `dist/sha256sums.txt`

Use this mode for regular code updates (`server`, `web`, `launcher`, `workers/`, `migrations/`, `scripts/`). Existing users download and apply the update via the in-app **Updates** button (`GET /api/system/updates/check` + `POST /api/system/updates/install`) without touching `data/` or `models/`.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -Version X.Y.Z -Publish
```

### 2. Full Offline Installer + Update Release

Produces the full offline Inno Setup installer alongside the update archive and checksums:
- `dist/InteriorDesigner-Setup-vX.Y.Z.exe` (plus `dist/InteriorDesigner-Setup-vX.Y.Z-*.bin` disk slices when the bundled offline AI runtime exceeds 2 GB)
- `dist/InteriorDesigner-AppUpdate-vX.Y.Z-windows-x64.zip`
- `dist/sha256sums.txt`

Use this mode when cutting a full offline installer for new users or when updating the bundled portable Python 3.11 / TripoSR / U2Net runtime.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -Version X.Y.Z -BuildInstaller -Publish
```

To force re-running the offline Python + AI weights bootstrap (`scripts/prepare-ai-runtime.ps1`) even if `runtime/python/python.exe` and `models/triposr` already exist locally, add `-RefreshAiRuntime`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -Version X.Y.Z -BuildInstaller -RefreshAiRuntime -Publish
```

---

## Step-by-Step Release Checklist

Copy this checklist and track progress when cutting a release:

```markdown
Release Progress:
- [ ] Step 1: Determine target version X.Y.Z (semver) and check git status
- [ ] Step 2: Run scripts/release.ps1 to bump version and build artifacts
- [ ] Step 3: Verify Cargo.toml version, compiled binaries, and dist/ artifacts + sha256sums.txt
- [ ] Step 4: Commit version bump, tag vX.Y.Z, push branch & tag, and publish to GitHub Releases
```

### Step 1: Determine target version `X.Y.Z` and check `git status`

1. Read `[workspace.package].version` in root `Cargo.toml` and check recent tags (`git tag --sort=-v:refname`).
2. Ensure the working tree is clean (`git status --short`) or that all intended release changes are already committed before cutting the release.

### Step 2: Run `scripts/release.ps1`

Run the release automation script from the workspace root:

```powershell
# Build & package only (no git commit/tag or GitHub Release upload yet)
powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -Version X.Y.Z -SkipGit

# Fast App Update release + git commit/tag + push + GitHub Release publish
powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -Version X.Y.Z -Publish

# Full Offline Installer + App Update release + git commit/tag + push + GitHub Release publish
powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -Version X.Y.Z -BuildInstaller -Publish
```

#### `scripts/release.ps1` Parameters

| Parameter | Description |
|-----------|-------------|
| `-Version <X.Y.Z>` | Required semantic version (`v` prefix is stripped automatically if passed). Updates `[workspace.package].version` in `Cargo.toml` and `"version"` in `cursor.manifest` if present. |
| `-BuildInstaller` | Compiles `installer/InteriorDesigner.iss` via Inno Setup 6 (`ISCC.exe`) into `dist/InteriorDesigner-Setup-vX.Y.Z.exe`. |
| `-RefreshAiRuntime` | Forces `scripts/prepare-ai-runtime.ps1` to run even when `runtime/python/python.exe` and `models/triposr` already exist. |
| `-SkipGit` | Updates version and builds `dist/` artifacts without creating a git commit or tag. |
| `-Publish` | Commits `Cargo.toml` / `Cargo.lock`, creates annotated tag `vX.Y.Z`, pushes branch and tag to `origin`, and publishes artifacts to GitHub Releases via `gh release create`. |
| `-ReleaseNotes "<text>"` | Custom release notes for GitHub Releases (defaults to `--generate-notes` when omitted). |

### Step 3: Verify Version & Build Artifacts

Verify before or after publishing:
1. Root `Cargo.toml` has `version = "X.Y.Z"` under `[workspace.package]`.
2. Release binaries (`InteriorDesigner.exe`, `server.exe`, `web.exe`) compiled cleanly into `target/release/`.
3. `dist/InteriorDesigner-AppUpdate-vX.Y.Z-windows-x64.zip` and `dist/sha256sums.txt` exist and are non-empty.
4. If `-BuildInstaller` was used, `dist/InteriorDesigner-Setup-vX.Y.Z.exe` (and any `InteriorDesigner-Setup-vX.Y.Z-*.bin` slices) are listed in `dist/sha256sums.txt`.

### Step 4: Commit, Tag, Push & Publish to GitHub Releases

If `-Publish` was passed to `scripts/release.ps1`, this step runs automatically. To run or verify manually:

```powershell
git add Cargo.toml Cargo.lock
git commit -m "chore(release): vX.Y.Z"
git tag -a "vX.Y.Z" -m "Release vX.Y.Z"
git push origin HEAD
git push origin "vX.Y.Z"

# Publish release artifacts with GitHub CLI
gh release create "vX.Y.Z" `
  "dist/InteriorDesigner-AppUpdate-vX.Y.Z-windows-x64.zip" `
  "dist/sha256sums.txt" `
  --title "Interior Designer vX.Y.Z" `
  --generate-notes
```

If `dist/InteriorDesigner-Setup-vX.Y.Z.exe` (and any `dist/InteriorDesigner-Setup-vX.Y.Z-*.bin` slices) were built, attach them to the same `gh release create` / `gh release upload "vX.Y.Z" ... --clobber` command.

---

## User Data & AI Model Safety

Both the Inno Setup installer (`installer/InteriorDesigner.iss`) and the in-app self-updater (`apps/launcher` + `InteriorDesigner-AppUpdate-vX.Y.Z-windows-x64.zip`) strictly separate application code from user data and AI weights:

- **Code & Runtime Zone (`{app}/app/`)**: Contains `InteriorDesigner.exe`, `server.exe`, `web.exe`, `workers/`, `migrations/`, `scripts/`, and `runtime/`. Only this directory is updated during in-app updates or installer upgrades.
- **User Data Zone (`{app}/data/`) — NEVER overwritten or deleted**:
  - `data/projects/` and `data/server-projects/`: Saved interior design projects (`.json`).
  - `data/assets/uploads/furniture-assets/`: User-uploaded photos and generated 3D `.glb` furniture models.
  - `data/config/`: Local settings (`ai_settings.json`).
- **AI Models Zone (`{app}/models/`) — Preserved across updates**:
  - `models/triposr/`, `models/image-processing/`, `models/hf-cache/`, `models/torch-cache/`, and user-installed `models/stable-fast-3d/` weights are marked `onlyifdoesntexist uninsneveruninstall` in Inno Setup and are excluded from `InteriorDesigner-AppUpdate-*.zip`.
