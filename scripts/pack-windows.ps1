<#
.SYNOPSIS
    Builds and stages the Windows desktop distribution for Interior Designer 3D Planner,
    produces the lightweight GitHub Releases update archive (`InteriorDesigner-AppUpdate-v<Version>-windows-x64.zip`
    + `sha256sums.txt`), and optionally compiles the full offline Inno Setup installer
    (`InteriorDesigner-Setup-v<Version>.exe`).

.PARAMETER Version
    Release semantic version (e.g. "0.1.0"). Defaults to "0.1.0".

.PARAMETER Profile
    GPU runtime profile for AI bootstrap: "auto", "cuda", or "directml". Defaults to "auto".

.PARAMETER SkipAiBootstrap
    Skip running `scripts/prepare-ai-runtime.ps1` (useful when runtime/models are already prepared
    or when building the code-only AppUpdate zip in CI).

.PARAMETER SkipRustBuild
    Skip running `scripts/cargo-vs.ps1 build --release -p server -p web -p launcher`.

.PARAMETER BuildInstaller
    Explicitly invoke Inno Setup (`ISCC.exe`) to compile `installer/InteriorDesigner.iss`.
#>
param(
    [string]$Version = "0.1.0",
    [ValidateSet("auto", "cuda", "directml")]
    [string]$Profile = "auto",
    [switch]$SkipAiBootstrap,
    [switch]$SkipRustBuild,
    [switch]$BuildInstaller
)

$ErrorActionPreference = "Stop"

$WorkspaceRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$DistDir       = Join-Path $WorkspaceRoot "dist"
$StagingDir    = Join-Path $DistDir "staging"
$AppStageDir   = Join-Path $StagingDir "app"
$ModelsStage   = Join-Path $StagingDir "models"
$DataStage     = Join-Path $StagingDir "data"

Write-Host "=== Interior Designer Windows Packager (v$Version) ===" -ForegroundColor Cyan

# 1. Optionally bootstrap portable Python 3.11 + wheels + TripoSR + U2Net + DINO/CLIP caches
if (-not $SkipAiBootstrap) {
    Write-Host "[1/5] Preparing offline AI runtime and TripoSR weights ($Profile)..." -ForegroundColor Cyan
    $PrepareScript = Join-Path $PSScriptRoot "prepare-ai-runtime.ps1"
    & $PrepareScript -Profile $Profile -InstallTripoSR
    if ($LASTEXITCODE -and $LASTEXITCODE -ne 0) {
        throw "prepare-ai-runtime.ps1 exited with code $LASTEXITCODE"
    }
} else {
    Write-Host "[1/5] Skipping AI runtime bootstrap (-SkipAiBootstrap)" -ForegroundColor Yellow
}

# 2. Build Rust workspace binaries in release mode
if (-not $SkipRustBuild) {
    Write-Host "[2/5] Building release binaries (server, web, launcher)..." -ForegroundColor Cyan
    $CargoVs = Join-Path $PSScriptRoot "cargo-vs.ps1"
    if (Test-Path $CargoVs) {
        & $CargoVs build --release -p server -p web -p launcher
    } else {
        & cargo build --release -p server -p web -p launcher
    }
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo release build failed with exit code $LASTEXITCODE"
    }
} else {
    Write-Host "[2/5] Skipping Rust build (-SkipRustBuild)" -ForegroundColor Yellow
}

# 3. Clean and populate dist/staging layout
Write-Host "[3/5] Staging distribution layout in $StagingDir..." -ForegroundColor Cyan
if (Test-Path $StagingDir) {
    Remove-Item -Recurse -Force $StagingDir
}

$SkeletonDirs = @(
    $AppStageDir,
    (Join-Path $AppStageDir "workers\image-to-3d"),
    (Join-Path $AppStageDir "migrations"),
    (Join-Path $AppStageDir "scripts"),
    (Join-Path $AppStageDir "runtime"),
    $ModelsStage,
    (Join-Path $ModelsStage "triposr"),
    (Join-Path $ModelsStage "image-processing"),
    (Join-Path $ModelsStage "hf-cache"),
    (Join-Path $ModelsStage "torch-cache"),
    (Join-Path $ModelsStage "stable-fast-3d"),
    (Join-Path $DataStage "projects"),
    (Join-Path $DataStage "server-projects"),
    (Join-Path $DataStage "assets\uploads\furniture-assets"),
    (Join-Path $DataStage "config")
)
foreach ($d in $SkeletonDirs) {
    New-Item -ItemType Directory -Force -Path $d | Out-Null
}

$ReleaseDir = Join-Path $WorkspaceRoot "target\release"
$Binaries = @(
    @{ Source = (Join-Path $ReleaseDir "InteriorDesigner.exe"); Fallback = (Join-Path $ReleaseDir "launcher.exe"); Dest = (Join-Path $AppStageDir "InteriorDesigner.exe") },
    @{ Source = (Join-Path $ReleaseDir "server.exe"); Fallback = $null; Dest = (Join-Path $AppStageDir "server.exe") },
    @{ Source = (Join-Path $ReleaseDir "web.exe"); Fallback = $null; Dest = (Join-Path $AppStageDir "web.exe") }
)

foreach ($bin in $Binaries) {
    if (Test-Path $bin.Source) {
        Copy-Item -Force $bin.Source $bin.Dest
    } elseif ($null -ne $bin.Fallback -and (Test-Path $bin.Fallback)) {
        Copy-Item -Force $bin.Fallback $bin.Dest
    } else {
        throw "Required release binary not found: $($bin.Source)"
    }
}

# Stage Python worker scripts & requirements lock
$WorkersSrc = Join-Path $WorkspaceRoot "workers\image-to-3d"
$WorkersDst = Join-Path $AppStageDir "workers\image-to-3d"
Get-ChildItem -Path $WorkersSrc -File | Where-Object {
    $_.Extension -in @(".py", ".txt", ".md")
} | ForEach-Object {
    Copy-Item -Force $_.FullName (Join-Path $WorkersDst $_.Name)
}

# Stage SQL migrations
$MigrationsSrc = Join-Path $WorkspaceRoot "migrations"
if (Test-Path $MigrationsSrc) {
    Copy-Item -Recurse -Force (Join-Path $MigrationsSrc "*") (Join-Path $AppStageDir "migrations")
}

# Stage SF3D installer helper script
$Sf3dHelperSrc = Join-Path $PSScriptRoot "install-sf3d.py"
Copy-Item -Force $Sf3dHelperSrc (Join-Path $AppStageDir "scripts\install-sf3d.py")

# Stage portable Python runtime, prebuilt wheels, and upstream repositories if present
foreach ($rtSub in @("python", "wheels", "upstream")) {
    $srcPath = Join-Path $WorkspaceRoot "runtime\$rtSub"
    $dstPath = Join-Path $AppStageDir "runtime\$rtSub"
    if (Test-Path $srcPath) {
        Write-Host "  -> Staging runtime/$rtSub..." -ForegroundColor Gray
        New-Item -ItemType Directory -Force -Path $dstPath | Out-Null
        Copy-Item -Recurse -Force (Join-Path $srcPath "*") $dstPath
        # Strip .git folders from upstream repos to keep installer compact
        Get-ChildItem -Path $dstPath -Directory -Recurse -Force -Filter ".git" -ErrorAction SilentlyContinue | ForEach-Object {
            Remove-Item -Recurse -Force $_.FullName
        }
    } else {
        New-Item -ItemType Directory -Force -Path $dstPath | Out-Null
    }
}

# Stage offline AI models (TripoSR, U2Net, HF/Torch encoder caches) if present
foreach ($modelSub in @("triposr", "image-processing", "hf-cache", "torch-cache")) {
    $srcModel = Join-Path $WorkspaceRoot "models\$modelSub"
    $dstModel = Join-Path $ModelsStage $modelSub
    if (Test-Path $srcModel) {
        Write-Host "  -> Staging models/$modelSub..." -ForegroundColor Gray
        Copy-Item -Recurse -Force (Join-Path $srcModel "*") $dstModel
    }
}

# 4. Create lightweight AppUpdate zip (code payload only — never overwrites models/ or data/)
Write-Host "[4/5] Creating lightweight update archive..." -ForegroundColor Cyan
$UpdateZipName = "InteriorDesigner-AppUpdate-v$Version-windows-x64.zip"
$UpdateZipPath = Join-Path $DistDir $UpdateZipName
$UpdateTempDir = Join-Path $DistDir "app-update-payload"

if (Test-Path $UpdateZipPath) { Remove-Item -Force $UpdateZipPath }
if (Test-Path $UpdateTempDir) { Remove-Item -Recurse -Force $UpdateTempDir }
New-Item -ItemType Directory -Force -Path $UpdateTempDir | Out-Null

foreach ($item in @("InteriorDesigner.exe", "server.exe", "web.exe", "workers", "migrations", "scripts")) {
    $srcItem = Join-Path $AppStageDir $item
    if (Test-Path $srcItem) {
        Copy-Item -Recurse -Force $srcItem (Join-Path $UpdateTempDir $item)
    }
}

Compress-Archive -Path (Join-Path $UpdateTempDir "*") -DestinationPath $UpdateZipPath -CompressionLevel Optimal -Force
Remove-Item -Recurse -Force $UpdateTempDir

# 5. Optionally build Inno Setup offline installer
$IssScript = Join-Path $WorkspaceRoot "installer\InteriorDesigner.iss"
$IsccExe = $null
$IsccCandidates = @(
    @(
        (Get-Command "ISCC.exe" -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue),
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles}\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    ) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) -and (Test-Path $_) }
)

if ($IsccCandidates.Count -gt 0) {
    $IsccExe = $IsccCandidates[0]
}

if ($BuildInstaller -or ($null -ne $IsccExe -and -not $SkipAiBootstrap)) {
    if ($null -eq $IsccExe) {
        throw "Inno Setup 6 compiler (ISCC.exe) was not found. Install Inno Setup 6 or omit -BuildInstaller."
    }
    Write-Host "[5/5] Compiling Inno Setup installer using $IsccExe..." -ForegroundColor Cyan
    & $IsccExe "/DMyAppVersion=$Version" $IssScript
    if ($LASTEXITCODE -ne 0) {
        throw "Inno Setup compilation failed with exit code $LASTEXITCODE"
    }
} else {
    Write-Host "[5/5] Skipping Inno Setup compilation (pass -BuildInstaller when Inno Setup 6 is installed)." -ForegroundColor Yellow
}

# Generate dist/sha256sums.txt for all release artifacts in dist/
$ShaFile = Join-Path $DistDir "sha256sums.txt"
$ArtifactLines = @()
Get-ChildItem -Path $DistDir -File | Where-Object {
    $_.Name -ne "sha256sums.txt" -and ($_.Extension -in @(".zip", ".exe", ".bin"))
} | Sort-Object Name | ForEach-Object {
    $hash = (Get-FileHash -Path $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $ArtifactLines += "$hash  $($_.Name)"
}
Set-Content -Path $ShaFile -Value ($ArtifactLines -join "`n") -Encoding UTF8

Write-Host "Packaging complete. Artifacts in ${DistDir}:" -ForegroundColor Green
Get-Content $ShaFile | ForEach-Object { Write-Host "  $_" -ForegroundColor Gray }
