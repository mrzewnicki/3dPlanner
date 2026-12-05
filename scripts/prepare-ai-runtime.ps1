<#
.SYNOPSIS
    Bootstraps the self-contained Windows Python 3.11.9 runtime, native C++ wheels,
    offline DINO/U2Net caches, and optional model weights for Local AI Image-to-3D.

.PARAMETER Profile
    GPU runtime profile: "auto" (default), "cuda" (NVIDIA CUDA 12.4), or "directml" (AMD Radeon Windows).

.PARAMETER InstallTripoSR
    Download MIT-licensed TripoSR weights (`stabilityai/TripoSR`) into `models/triposr/`.

.PARAMETER HfToken
    Optional ephemeral Hugging Face token (never written to disk) to download gated
    `stabilityai/stable-fast-3d` weights after accepting the Stability AI Community License.
#>
param(
    [ValidateSet("auto", "cuda", "directml")]
    [string]$Profile = "auto",
    [switch]$InstallTripoSR,
    [string]$HfToken = ""
)

$ErrorActionPreference = "Stop"

$WorkspaceRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$CacheRoot     = Join-Path $WorkspaceRoot ".cache"
$TmpDir        = Join-Path $CacheRoot "tmp"
$PipCache      = Join-Path $CacheRoot "pip"
$RuntimeDir    = Join-Path $WorkspaceRoot "runtime\python"
$UpstreamDir   = Join-Path $WorkspaceRoot "runtime\upstream"
$WheelsDir     = Join-Path $WorkspaceRoot "runtime\wheels"
$ModelsDir     = Join-Path $WorkspaceRoot "models"
$HfCacheDir    = Join-Path $ModelsDir "hf-cache"

foreach ($d in @($CacheRoot, $TmpDir, $PipCache, $UpstreamDir, $WheelsDir, $ModelsDir, $HfCacheDir)) {
    New-Item -ItemType Directory -Force -Path $d | Out-Null
}

# Redirect all temporary and cache paths away from C:\ so system drive never fills up.
$env:TEMP          = $TmpDir
$env:TMP           = $TmpDir
$env:PIP_CACHE_DIR = $PipCache
$env:HF_HOME       = $HfCacheDir

# 1. Auto-detect GPU vendor if Profile == "auto"
if ($Profile -eq "auto") {
    $nvSmi = Get-Command "nvidia-smi" -ErrorAction SilentlyContinue
    if ($null -ne $nvSmi) {
        $Profile = "cuda"
    } else {
        $Profile = "directml"
    }
}
Write-Host "[1/6] Selected GPU runtime profile: $Profile" -ForegroundColor Cyan

# 2. Bootstrap portable CPython 3.11.9 x64 (NuGet official standalone package)
$PythonExe = Join-Path $RuntimeDir "python.exe"
if (-not (Test-Path $PythonExe)) {
    Write-Host "[2/6] Downloading standalone CPython 3.11.9 win-x64..." -ForegroundColor Cyan
    $NugetZip = Join-Path $TmpDir "python.3.11.9.zip"
    $ExtractDir = Join-Path $TmpDir "py311_extract"
    Invoke-WebRequest -Uri "https://www.nuget.org/api/v2/package/python/3.11.9" -OutFile $NugetZip
    if (Test-Path $ExtractDir) { Remove-Item -Recurse -Force $ExtractDir }
    Expand-Archive -Path $NugetZip -DestinationPath $ExtractDir -Force
    New-Item -ItemType Directory -Force -Path $RuntimeDir | Out-Null
    Copy-Item -Recurse -Force (Join-Path $ExtractDir "tools\*") $RuntimeDir
    Remove-Item -Recurse -Force $ExtractDir
    Remove-Item -Force $NugetZip

    $GetPip = Join-Path $TmpDir "get-pip.py"
    Invoke-WebRequest -Uri "https://bootstrap.pypa.io/get-pip.py" -OutFile $GetPip
    & $PythonExe $GetPip "pip==24.2" "setuptools==69.5.1" "wheel==0.44.0"
} else {
    Write-Host "[2/6] Portable CPython 3.11.9 already present at $PythonExe" -ForegroundColor Green
}

# 3. Install PyTorch + pinned dependencies
Write-Host "[3/6] Installing pinned Python dependencies ($Profile)..." -ForegroundColor Cyan
if ($Profile -eq "cuda") {
    & $PythonExe -m pip install "torch==2.4.1" "torchvision==0.19.1" --index-url "https://download.pytorch.org/whl/cu124"
} else {
    & $PythonExe -m pip install "torch==2.4.1" "torchvision==0.19.1" "torch-directml==0.2.5.dev240914"
}

$ReqLock = Join-Path $WorkspaceRoot "workers\image-to-3d\requirements.lock.txt"
& $PythonExe -m pip install -r $ReqLock

# 4. Clone & pin upstream repositories
Write-Host "[4/6] Ensuring pinned upstream model code..." -ForegroundColor Cyan
$Sf3dRepo = Join-Path $UpstreamDir "stable-fast-3d"
if (-not (Test-Path $Sf3dRepo)) {
    git clone "https://github.com/Stability-AI/stable-fast-3d.git" $Sf3dRepo
}
Push-Location $Sf3dRepo
git checkout -q "ff21fc491b4dc5314bf6734c7c0dabd86b5f5bb2"
Pop-Location

$TsrRepo = Join-Path $UpstreamDir "TripoSR"
if (-not (Test-Path $TsrRepo)) {
    git clone "https://github.com/VAST-AI-Research/TripoSR.git" $TsrRepo
}
Push-Location $TsrRepo
git checkout -q "107cefdc244c39106fa830359024f6a2f1c78871"
Pop-Location

# 5. Build or install native C++ extensions (`uv_unwrapper`, `texture_baker`) with `/std:c++17 /O2 /openmp`
Write-Host "[5/6] Installing/building native C++ UV & texture baker wheels..." -ForegroundColor Cyan
$ExistingWheels = Get-ChildItem -Path $WheelsDir -Filter "*.whl" -ErrorAction SilentlyContinue
if ($ExistingWheels.Count -ge 2) {
    foreach ($whl in $ExistingWheels) {
        & $PythonExe -m pip install --force-reinstall --no-deps $whl.FullName
    }
} else {
    $VsDev = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat"
    if (-not (Test-Path $VsDev)) {
        throw "Visual Studio 2022 Build Tools (`VsDevCmd.bat`) required to compile wheels when prebuilt `.whl` files are not present in runtime/wheels/."
    }
    foreach ($ext in @("uv_unwrapper", "texture_baker")) {
        $ExtDir = Join-Path $Sf3dRepo $ext
        cmd /c "`"$VsDev`" -arch=x64 >nul && set CL=/std:c++17 /O2 /openmp && set DISTUTILS_USE_SDK=1 && `"$PythonExe`" -m pip wheel `"$ExtDir`" --no-build-isolation -w `"$WheelsDir`""
        if ($LASTEXITCODE -ne 0) { throw "Failed compiling $ext wheel" }
    }
    foreach ($whl in (Get-ChildItem -Path $WheelsDir -Filter "*.whl")) {
        & $PythonExe -m pip install --force-reinstall --no-deps $whl.FullName
    }
}

# 6. Cache offline segmentation ONNX + DINO configs + optional model weights
Write-Host "[6/6] Verifying offline U2Net ONNX & Hugging Face config cache..." -ForegroundColor Cyan
$ImgProcDir = Join-Path $ModelsDir "image-processing"
New-Item -ItemType Directory -Force -Path $ImgProcDir | Out-Null
$U2NetPath = Join-Path $ImgProcDir "u2net.onnx"
if (-not (Test-Path $U2NetPath)) {
    Invoke-WebRequest -Uri "https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2net.onnx" -OutFile $U2NetPath
}

# Full encoder / CLIP weights are required offline (configs alone are not enough).
# SF3D needs facebook/dinov2-large + open_clip ViT-B-32/laion2b; TripoSR needs facebook/dino-vitb16.
$env:TORCH_HOME = Join-Path $ModelsDir "torch-cache"
New-Item -ItemType Directory -Force -Path $env:TORCH_HOME | Out-Null
Write-Host "Caching facebook/dinov2-large, facebook/dino-vitb16, and open_clip ViT-B-32..." -ForegroundColor Cyan
& $PythonExe -c @"
from transformers import Dinov2Model, ViTModel
import open_clip
print('caching dinov2-large...')
Dinov2Model.from_pretrained('facebook/dinov2-large')
print('caching dino-vitb16...')
ViTModel.from_pretrained('facebook/dino-vitb16')
print('caching open_clip ViT-B-32/laion2b_s34b_b79k...')
open_clip.create_model_and_transforms('ViT-B-32', pretrained='laion2b_s34b_b79k')
print('encoder caches ready')
"@

if ($InstallTripoSR) {
    $TsrOut = Join-Path $ModelsDir "triposr"
    New-Item -ItemType Directory -Force -Path $TsrOut | Out-Null
    & $PythonExe -c "from huggingface_hub import hf_hub_download; [hf_hub_download('stabilityai/TripoSR', f, revision='5b521936b01fbe1890f6f9baed0254ab6351c04a', local_dir=r'$TsrOut', local_dir_use_symlinks=False) for f in ('config.yaml','model.ckpt')]"
}

if (-not [string]::IsNullOrWhiteSpace($HfToken)) {
    $Sf3dOut = Join-Path $ModelsDir "stable-fast-3d"
    New-Item -ItemType Directory -Force -Path $Sf3dOut | Out-Null
    $env:_EPHEMERAL_HF_TOK = $HfToken
    try {
        & $PythonExe -c "import os; from huggingface_hub import hf_hub_download; tok=os.environ.pop('_EPHEMERAL_HF_TOK'); [hf_hub_download('stabilityai/stable-fast-3d', f, revision='f0c9a8ffd62cb1bbc8a7a53c9f87a0be1b6be778', local_dir=r'$Sf3dOut', local_dir_use_symlinks=False, token=tok) for f in ('config.yaml','model.safetensors')]"
    } finally {
        Remove-Item Env:\_EPHEMERAL_HF_TOK -ErrorAction SilentlyContinue
        $HfToken = $null
    }
}

Write-Host "Local AI Image-to-3D runtime is ready for offline execution." -ForegroundColor Green
