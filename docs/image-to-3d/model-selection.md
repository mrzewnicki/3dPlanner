# Model Decision Record — Local AI Image-to-3D Subsystem

## 1. Executive Summary

- **Primary model target**: **Stable Fast 3D (`SF3D`)** (`Stability-AI/stable-fast-3d`, pinned upstream commit `ff21fc491b4dc5314bf6734c7c0dabd86b5f5bb2`, Hugging Face revision `f0c9a8ffd62cb1bbc8a7a53c9f87a0be1b6be778`).
- **Secondary / fallback model**: **TripoSR** (`VAST-AI-Research/TripoSR`, pinned upstream commit `107cefdc244c39106fa830359024f6a2f1c78871`, Hugging Face `stabilityai/TripoSR` revision `5b521936b01fbe1890f6f9baed0254ab6351c04a`).
- **Why both are exposed behind `ImageTo3DProvider`**:
  1. `Stable Fast 3D` is the primary architecture and generates delighted albedo + PBR roughness/metallic + tangent-space normal maps directly in GLB. However, its weights on Hugging Face (`stabilityai/stable-fast-3d`) are **gated** (`gated: auto`) under the **Stability AI Community License**, so weights cannot be anonymously fetched or bundled without user authorization or a licensed offline bundle.
  2. Our target Windows 11 environment spans **both NVIDIA GPUs (CUDA)** and **AMD Radeon GPUs (DirectML on Windows, verified on `AMD Radeon RX 7800 XT` 16 GiB VRAM)**. Supporting `TripoSRProvider` alongside `StableFast3DProvider` behind `ImageTo3DProvider` enables immediate ungated MIT-licensed local 3D generation on AMD and NVIDIA systems while keeping `StableFast3DProvider` as the primary model as soon as the user completes the authorized SF3D weight setup in `ModelManager`.
  3. Neither provider is ever silently substituted for the other; `metadata.json` and the UI explicitly record the active provider, model identifier, and pinned revision.

---

## 2. Verified Environment & Pinned Versions

- **Operating System**: Windows 11 x64 (`10.0.26300`)
- **Application Stack**: Rust `1.97+` (`2024` edition), Bevy `0.20.1` (`bevy_gltf 0.20.1`), `bevy_egui 0.43.1`, Axum `0.8.9`, `gltf 1.4.1`, `image 0.25.10`
- **Portable Python Runtime**: Self-contained CPython `3.11.9` (`MSC v.1938 64 bit (AMD64)`) in `runtime/python/`
  - **Why Python 3.11 (`cp311`)**: `gpytoolbox==0.2.0` (required by SF3D remeshing) publishes prebuilt `win_amd64` wheels up to `cp311` only (`cp312` has no Windows wheel).
- **Pinned Python Core Dependencies**:
  - `pip==24.2`, `setuptools==69.5.1`, `wheel==0.44.0`, `ninja==1.11.1.1`
  - **NVIDIA CUDA runtime profile**: `torch==2.4.1+cu124`, `torchvision==0.19.1+cu124`
  - **AMD Windows DirectML runtime profile**: `torch==2.4.1`, `torchvision==0.19.1`, `torch-directml==0.2.5.dev240914`
  - `einops==0.7.0`, `jaxtyping==0.2.31`, `omegaconf==2.3.0`, `transformers==4.42.3`, `open_clip_torch==2.24.0`, `trimesh==4.4.1`, `numpy==1.26.4`, `huggingface-hub==0.23.4`, `onnxruntime==1.19.2`, `pynanoinstantmeshes==0.0.3`, `gpytoolbox==0.2.0`, `safetensors==0.4.5`, `pillow==10.4.0`, `scipy==1.14.1`, `scikit-image==0.26.0`, `tqdm==4.66.5`
- **Visual Studio Build Requirements (packaging stage only, not required on end-user machines)**:
  - Visual Studio 2022 Build Tools (`Desktop development with C++`, `VsDevCmd.bat -arch=x64`)
  - Mandatory compiler flags for SF3D native extensions (`uv_unwrapper==0.0.1`, `texture_baker==0.0.1`):
    `CL=/std:c++17 /O2 /openmp`
  - **Critical Windows C++ finding**: Upstream `uv_unwrapper/csrc/bvh.h` declares `struct alignas(32) Triangle` and `struct alignas(32) BVHNode` and allocates them with `new[]`. Compiling without `/std:c++17` on MSVC falls back to 16-byte heap alignment and triggers `0xC0000005` Access Violations on Windows x64. Prebuilding wheels with `/std:c++17 /O2 /openmp` eliminates the crash and enables multi-core OpenMP rasterization (`~0.15s` at `1024x1024`).

---

## 3. Windows Hardware Compatibility & Benchmark Results

### Test Hardware (Local Development Machine)

- **Discrete GPU**: `AMD Radeon RX 7800 XT` (`PCI\VEN_1002&DEV_747E`, 16.0 GiB dedicated VRAM = `17,163,091,968` bytes, Driver `32.0.32029.2010`)
- **Integrated GPU (present on bus)**: `AMD Radeon(TM) Graphics` (`512 MiB` VRAM, DXGI adapter 0)
- **System RAM**: `32 GiB` (`33,488,359,424` bytes)

### Windows-Specific Engineering Findings

1. **WMI 32-bit VRAM Truncation**: `Win32_VideoController.AdapterRAM` is a 32-bit unsigned integer and erroneously reports `4,293,918,720` (~4 GB) on 16 GB / 24 GB GPUs. `HardwareCapabilityService` reads 64-bit `HardwareInformation.qwMemorySize` from the Windows Display Class registry (and `nvidia-smi` on NVIDIA) to obtain exact VRAM capacity.
2. **Multi-GPU DXGI Adapter Selection (`torch-directml`)**: On hybrid desktop/laptop systems with an iGPU at adapter 0 (`512 MB`) and discrete GPU at adapter 1 (`16 GB`), touching `torch_directml.default_device()` or adapter 0 before initializing adapter 1 binds internal allocations to the 512 MB iGPU. Passing the discrete adapter index directly and initializing `torch_directml.device(idx)` first avoids iGPU OOMs.
3. **DirectML Command Queue Arena Flush**: Queuing 12 ViT layers + 16–24 Transformer cross/self-attention blocks (`3072 x 3072 x 16` fp32 tensors) into a single unsynchronized DirectML D3D12 command list exhausts the temporary DML heap arena. Registering a lightweight per-block synchronization hook (`_ = out.reshape(-1)[0].cpu()`) plus `gc.collect()` after each job keeps VRAM stable across repeated runs.
4. **LLVM / OpenMP DLL Isolation on Windows**:
   - `rembg` imports `pymatting -> numba -> llvmlite.dll`, which conflicts in-process with AMD's D3D12 shader compiler (`amdxc64.dll`) when DirectML is active. Running `models/image-processing/u2net.onnx` directly through `onnxruntime.InferenceSession(..., providers=["CPUExecutionProvider"])` removes the `numba`/`llvmlite` dependency completely and runs foreground segmentation in `~0.3s` offline.
   - `xatlas==0.0.9` crashes (`0xC0000005`) on Windows when loaded alongside PyTorch's `libiomp5md.dll`. Using SF3D's compiled `uv_unwrapper` + `texture_baker` C++ wheels avoids `xatlas` entirely for both SF3D and TripoSR.
5. **Marching Tetrahedra CPU Fallback Cost in SF3D**: Upstream `MarchingTetrahedraHelper.all_edges` runs `torch.unique(..., dim=0)` which takes ~59s on CPU if uncached on non-CUDA backends, versus `<0.08s` once cached or computed during model warm-up.

### Measured Offline Inference Benchmarks (`AMD Radeon RX 7800 XT`, `1024x1024` PBR Texture, `HF_HUB_OFFLINE=1`)

- **Model + `u2net.onnx` cold initialization time**: `4.77 s`
- **Job 0 (cold shader cache, `chair1.png`)**:
  - GPU neural forward pass: `2.22 s`
  - Isosurface extraction: `2.65 s`
  - UV unwrap + `1024x1024` texture bake + GLB export: `2.12 s`
  - **Total end-to-end job time**: `6.98 s` (`3,888,436` bytes GLB, `97,416` vertices, `32,472` triangles)
- **Job 1 (warm persistent worker, `stylized-rocks.png`)**:
  - GPU neural forward pass: `0.99 s`
  - Isosurface + UV + bake + GLB export: `4.91 s`
  - **Total end-to-end job time**: `5.90 s` (`3,654,936` bytes GLB, `85,314` vertices, `28,438` triangles)
- **Job 2 (warm persistent worker, `chair1.png` repeat stability check)**:
  - GPU neural forward pass: `0.97 s`
  - Isosurface + UV + bake + GLB export: `4.95 s`
  - **Total end-to-end job time**: `5.92 s` (`3,888,436` bytes GLB, deterministic vertex/triangle counts, zero DirectML heap growth)

### NVIDIA CUDA Profile (`torch==2.4.1+cu124`)

- Expected peak VRAM for `Stable Fast 3D` default profile (`texture_resolution = 1024`, `batch_size = 1`, `remesh_option = "none"`): `~5.8 - 6.5 GB` (configured minimum free VRAM gate: `6,656 MB` including safety margin; `24 GB` target workstation has `>17 GB` headroom).
- Uses `torch.autocast(device_type="cuda", dtype=torch.bfloat16)` for backbone inference and fp32 for isosurface + CUDA `texture_baker`.

---

## 4. Pinned Artifact Checksums & Licensing

- **Background Removal (`u2net.onnx`)**:
  - Path: `models/image-processing/u2net.onnx`
  - SHA-256: `8d10d2f3bb75ae3b6d527c77944fc5e7dcd94b29809d47a739a7a728a912b491`
  - License: Apache-2.0
- **Stable Fast 3D (`stabilityai/stable-fast-3d`) — Primary**:
  - Upstream Code Commit: `ff21fc491b4dc5314bf6734c7c0dabd86b5f5bb2`
  - Model Repo Revision: `f0c9a8ffd62cb1bbc8a7a53c9f87a0be1b6be778`
  - Files: `models/stable-fast-3d/config.yaml`, `models/stable-fast-3d/model.safetensors`, `models/stable-fast-3d/manifest.json`
  - Access & License: **Stability AI Community License** (gated Hugging Face repository; user must accept terms and supply ephemeral HF token during setup or import an authorized offline package; weights are never committed to Git or bundled without license compliance).
- **TripoSR (`stabilityai/TripoSR`) — Secondary Fallback**:
  - Upstream Code Commit: `107cefdc244c39106fa830359024f6a2f1c78871`
  - Model Repo Revision: `5b521936b01fbe1890f6f9baed0254ab6351c04a`
  - `config.yaml` SHA-256: `74ca708ce086bf68e97709ea6b3d91f14717921c04691e84043f0eb8fcc68e62`
  - `model.ckpt` SHA-256: `429e2c6b22a0923967459de24d67f05962b235f79cde6b032aa7ed2ffcd970ee`
  - Access & License: **MIT License** (ungated).
