# Third-Party Licenses & Notices — Local AI Image-to-3D Worker

This subsystem orchestrates local offline 3D furniture reconstruction using the following upstream components:

## 1. Stable Fast 3D (`Stability-AI/stable-fast-3d`) — Primary Model

- **Code Repository**: `https://github.com/Stability-AI/stable-fast-3d` (`ff21fc491b4dc5314bf6734c7c0dabd86b5f5bb2`)
- **Model Weights**: `https://huggingface.co/stabilityai/stable-fast-3d` (`f0c9a8ffd62cb1bbc8a7a53c9f87a0be1b6be778`)
- **License**: **Stability AI Community License Agreement**
- **Compliance Notice**:
  - Model weights are gated on Hugging Face and are **never** bundled in this repository or redistributed without explicit license compliance.
  - Users must accept the Stability AI Community License on Hugging Face and provide an ephemeral access token during local setup (or import an authorized offline bundle).
  - Commercial deployments above the revenue threshold specified in the Stability AI Community License require an enterprise license from Stability AI.

## 2. TripoSR (`VAST-AI-Research/TripoSR` / `stabilityai/TripoSR`) — Secondary Fallback

- **Code Repository**: `https://github.com/VAST-AI-Research/TripoSR` (`107cefdc244c39106fa830359024f6a2f1c78871`)
- **Model Weights**: `https://huggingface.co/stabilityai/TripoSR` (`5b521936b01fbe1890f6f9baed0254ab6351c04a`)
- **License**: **MIT License** (`Copyright (c) 2024 Tripo AI & Stability AI`)

## 3. U2Net Foreground Segmentation (`u2net.onnx`)

- **Source**: `https://github.com/xuebinqin/U-2-Net` / `danielgatis/rembg`
- **License**: **Apache License 2.0**

## 4. Core Python Runtime Libraries

- **PyTorch / TorchVision**: BSD-3-Clause
- **PyTorch DirectML (`torch-directml`)**: MIT License
- **ONNX Runtime (`onnxruntime`)**: MIT License
- **Trimesh (`trimesh`)**: MIT License
- **Hugging Face `transformers` & `huggingface_hub`**: Apache License 2.0
- **Pillow (`PIL`)**: HPND License
