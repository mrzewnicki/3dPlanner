<#
.SYNOPSIS
    Bumps the workspace version, builds and packages Windows release artifacts for
    Space Designer (3dPlanner), and optionally commits, tags, pushes, and publishes
    the release to GitHub Releases via `gh`.

.PARAMETER Version
    Target semantic version (e.g. "0.2.0" or "v0.2.0").

.PARAMETER BuildInstaller
    Also compile the Inno Setup offline installer (`SpaceDesigner-Setup-v<Version>.exe`).

.PARAMETER RefreshAiRuntime
    Force running `scripts/prepare-ai-runtime.ps1` even if `runtime/python/python.exe`
    and `models/triposr` already exist locally.

.PARAMETER SkipGit
    Only update `Cargo.toml` version and build `dist/` artifacts without committing or tagging.

.PARAMETER Publish
    Commit version bump (`chore(release): v<Version>`), create annotated git tag `v<Version>`,
    push branch and tag to `origin`, and publish artifacts to GitHub Releases via `gh`.

.PARAMETER ReleaseNotes
    Optional custom release notes for GitHub Releases. When empty, `--generate-notes` is used.
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [switch]$BuildInstaller,
    [switch]$RefreshAiRuntime,
    [switch]$SkipGit,
    [switch]$Publish,
    [string]$ReleaseNotes = ""
)

$ErrorActionPreference = "Stop"

# 1. Normalize and validate semantic version
$CleanVersion = $Version.Trim()
if ($CleanVersion.StartsWith("v") -or $CleanVersion.StartsWith("V")) {
    $CleanVersion = $CleanVersion.Substring(1)
}
if ($CleanVersion -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z\.-]+)?$') {
    throw "Invalid semantic version '$Version'. Expected format: X.Y.Z (e.g. 0.2.0)."
}
$Version = $CleanVersion
$TagName = "v$Version"

$WorkspaceRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$CargoTomlPath = Join-Path $WorkspaceRoot "Cargo.toml"
$PackScript    = Join-Path $PSScriptRoot "pack-windows.ps1"
$DistDir       = Join-Path $WorkspaceRoot "dist"

Write-Host "=== Space Designer Release Automation ($TagName) ===" -ForegroundColor Cyan

# 2. Update [workspace.package] version in root Cargo.toml
if (-not (Test-Path $CargoTomlPath)) {
    throw "Root Cargo.toml not found at $CargoTomlPath"
}

$CargoContent = Get-Content -Path $CargoTomlPath -Raw
$Pattern = '(?ms)(\[workspace\.package\][^\[]*?^\s*version\s*=\s*")[^"]+(")'
if ($CargoContent -notmatch $Pattern) {
    throw "Could not locate [workspace.package] version field in $CargoTomlPath"
}

$UpdatedCargo = [regex]::Replace($CargoContent, $Pattern, "`${1}$Version`${2}", 1)
if ($UpdatedCargo -ne $CargoContent) {
    Set-Content -Path $CargoTomlPath -Value $UpdatedCargo -NoNewline -Encoding UTF8
    Write-Host "[1/4] Updated Cargo.toml [workspace.package].version to $Version" -ForegroundColor Green
} else {
    Write-Host "[1/4] Cargo.toml [workspace.package].version is already $Version" -ForegroundColor Yellow
}

# 3. Determine whether AI runtime bootstrap can be skipped
$PythonExe  = Join-Path $WorkspaceRoot "runtime\python\python.exe"
$TripoSrDir = Join-Path $WorkspaceRoot "models\triposr"
$HasRuntime = (Test-Path $PythonExe) -and (Test-Path $TripoSrDir)
$SkipAiBootstrap = $HasRuntime -and (-not $RefreshAiRuntime)

if ($SkipAiBootstrap) {
    Write-Host "[2/4] Existing runtime/python and models/triposr detected; using -SkipAiBootstrap (pass -RefreshAiRuntime to force)." -ForegroundColor Cyan
} else {
    Write-Host "[2/4] AI runtime bootstrap will run during packaging." -ForegroundColor Cyan
}

# 4. Run pack-windows.ps1 (compiles server, web, launcher in release mode and packages dist/)
Write-Host "[3/4] Running scripts/pack-windows.ps1 for v$Version..." -ForegroundColor Cyan
$PackArgs = @{
    Version         = $Version
    SkipAiBootstrap = $SkipAiBootstrap
    BuildInstaller  = [bool]$BuildInstaller
}
& $PackScript @PackArgs
if ($LASTEXITCODE -and $LASTEXITCODE -ne 0) {
    throw "scripts/pack-windows.ps1 failed with exit code $LASTEXITCODE"
}

# Verify expected artifacts exist
$AppUpdateZip = Join-Path $DistDir "InteriorDesigner-AppUpdate-v$Version-windows-x64.zip"
$ShaSumsFile  = Join-Path $DistDir "sha256sums.txt"
if (-not (Test-Path $AppUpdateZip)) {
    throw "Expected update archive not found: $AppUpdateZip"
}
if (-not (Test-Path $ShaSumsFile)) {
    throw "Expected checksum file not found: $ShaSumsFile"
}

# 5. Git commit, tag, push, and GitHub Release publishing
if ($SkipGit -and -not $Publish) {
    Write-Host "[4/4] Skipping Git commit/tag (-SkipGit)." -ForegroundColor Yellow
    Write-Host "Release artifacts ready in ${DistDir}." -ForegroundColor Green
    exit 0
}

if ($Publish) {
    Write-Host "[4/4] Committing, tagging, pushing, and publishing $TagName to GitHub Releases..." -ForegroundColor Cyan
    Push-Location $WorkspaceRoot
    try {
        # Stage Cargo.toml and Cargo.lock if modified
        & git add Cargo.toml
        if (Test-Path (Join-Path $WorkspaceRoot "Cargo.lock")) {
            & git add Cargo.lock
        }

        $StagedDiff = & git diff --cached --name-only
        if ($StagedDiff) {
            & git commit -m "chore(release): $TagName"
            if ($LASTEXITCODE -ne 0) {
                throw "git commit failed with exit code $LASTEXITCODE"
            }
            Write-Host "  -> Committed version bump: chore(release): $TagName" -ForegroundColor Green
        } else {
            Write-Host "  -> No version changes to commit (Cargo.toml/Cargo.lock already clean)." -ForegroundColor Yellow
        }

        # Create or update annotated git tag
        $ExistingTag = & git tag --list $TagName
        if (-not $ExistingTag) {
            & git tag -a $TagName -m "Release $TagName"
            if ($LASTEXITCODE -ne 0) {
                throw "git tag failed with exit code $LASTEXITCODE"
            }
            Write-Host "  -> Created annotated tag $TagName" -ForegroundColor Green
        } else {
            Write-Host "  -> Tag $TagName already exists locally." -ForegroundColor Yellow
        }

        # Push current branch and tag to origin
        & git push origin HEAD
        if ($LASTEXITCODE -ne 0) {
            throw "git push origin HEAD failed with exit code $LASTEXITCODE"
        }
        & git push origin $TagName
        if ($LASTEXITCODE -ne 0) {
            throw "git push origin $TagName failed with exit code $LASTEXITCODE"
        }

        # Collect release assets to attach
        $Assets = @(
            $AppUpdateZip,
            $ShaSumsFile
        )
        $InstallerFiles = Get-ChildItem -Path $DistDir -File -Filter "SpaceDesigner-Setup-v$Version*" -ErrorAction SilentlyContinue
        foreach ($inst in $InstallerFiles) {
            $Assets += $inst.FullName
        }

        # Check if GitHub Release already exists (stderr "not found" must not trip Stop)
        $PrevEap = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & gh release view $TagName *> $null
        $ReleaseExists = ($LASTEXITCODE -eq 0)
        $ErrorActionPreference = $PrevEap
        if ($ReleaseExists) {
            Write-Host "  -> GitHub Release $TagName already exists; uploading assets with --clobber..." -ForegroundColor Cyan
            & gh release upload $TagName @Assets --clobber
            if ($LASTEXITCODE -ne 0) {
                throw "gh release upload failed with exit code $LASTEXITCODE"
            }
        } else {
            Write-Host "  -> Creating GitHub Release $TagName..." -ForegroundColor Cyan
            $GhArgs = @(
                "release", "create", $TagName
            ) + $Assets + @(
                "--title", "Space Designer $TagName"
            )
            if ([string]::IsNullOrWhiteSpace($ReleaseNotes)) {
                $GhArgs += "--generate-notes"
            } else {
                $GhArgs += @("--notes", $ReleaseNotes)
            }

            & gh @GhArgs
            if ($LASTEXITCODE -ne 0) {
                throw "gh release create failed with exit code $LASTEXITCODE"
            }
        }

        Write-Host "Successfully published $TagName to GitHub Releases!" -ForegroundColor Green
    } finally {
        Pop-Location
    }
} else {
    Write-Host "[4/4] Artifacts built in ${DistDir}. Pass -Publish to commit, tag, push, and create the GitHub Release." -ForegroundColor Cyan
}
