"""Stable Fast 3D (SF3D) local inference backend for CUDA and Windows DirectML."""

from __future__ import annotations

import gc
import sys
import time
from contextlib import nullcontext
from pathlib import Path
from typing import Callable, Optional

import numpy as np
import torch
import torch.nn.functional as F
from PIL import Image

SF3D_CODE_COMMIT = "ff21fc491b4dc5314bf6734c7c0dabd86b5f5bb2"
SF3D_MODEL_ID = "stabilityai/stable-fast-3d"
SF3D_MODEL_REVISION = "f0c9a8ffd62cb1bbc8a7a53c9f87a0be1b6be778"


def _patch_directml_sdpa() -> None:
    """Make scaled_dot_product_attention reliable on Windows DirectML.

    DirectML's fused SDPA rejects some large SF3D cross-attention shapes
    (`Parametr jest niepoprawny` / ERROR_INVALID_PARAMETER), e.g. queries of
    ~3k tokens against ~27k triplane keys. Contiguous tensors alone are not
    enough — large cases need query-chunked math attention on the DML device.
    """
    if getattr(F, "_planner_sdpa_patched", False):
        return
    orig_sdpa = F.scaled_dot_product_attention
    # Empirically: fused SDPA fails around SF3D fuse_block sizes; chunked math works.
    large_attn_tokens = 2_000_000  # Nq * Nk threshold before chunking
    query_chunk = 256

    def _chunked_math_sdpa(q, k, v, attn_mask=None, dropout_p=0.0, scale=None):
        if scale is None:
            scale = float(q.shape[-1]) ** -0.5
        else:
            scale = float(scale)
        outs = []
        nq = q.shape[-2]
        for start in range(0, nq, query_chunk):
            q_chunk = q[:, :, start : start + query_chunk, :]
            attn = torch.matmul(q_chunk, k.transpose(-2, -1)) * scale
            if attn_mask is not None:
                mask_chunk = attn_mask[..., start : start + query_chunk, :]
                attn = attn + mask_chunk
            attn = torch.softmax(attn, dim=-1)
            if dropout_p and dropout_p > 0.0:
                attn = torch.dropout(attn, dropout_p, train=True)
            outs.append(torch.matmul(attn, v))
            # Flush DirectML command list so temporary GEMM heaps are released.
            _ = outs[-1].reshape(-1)[0].cpu()
        return torch.cat(outs, dim=2)

    def safe_sdpa(q, k, v, attn_mask=None, dropout_p=0.0, is_causal=False, **kwargs):
        if q.device.type != "privateuseone":
            return orig_sdpa(
                q,
                k,
                v,
                attn_mask=attn_mask,
                dropout_p=dropout_p,
                is_causal=is_causal,
                **kwargs,
            )

        q = q.contiguous()
        k = k.contiguous()
        v = v.contiguous()
        if attn_mask is not None:
            attn_mask = attn_mask.contiguous()

        nq = int(q.shape[-2])
        nk = int(k.shape[-2])
        scale = kwargs.get("scale", None)

        # Causal / masked fused path is uncommon in SF3D; prefer chunked math when huge.
        if (not is_causal) and (nq * nk >= large_attn_tokens):
            return _chunked_math_sdpa(
                q, k, v, attn_mask=attn_mask, dropout_p=dropout_p, scale=scale
            )

        try:
            return orig_sdpa(
                q,
                k,
                v,
                attn_mask=attn_mask,
                dropout_p=dropout_p,
                is_causal=is_causal,
                **kwargs,
            )
        except RuntimeError as exc:
            msg = str(exc).lower()
            # Polish/English Win32 ERROR_INVALID_PARAMETER from DirectML fused SDPA.
            if "parametr" in msg or "parameter is incorrect" in msg or "invalid" in msg:
                return _chunked_math_sdpa(
                    q, k, v, attn_mask=attn_mask, dropout_p=dropout_p, scale=scale
                )
            raise

    F.scaled_dot_product_attention = safe_sdpa
    F._planner_sdpa_patched = True  # type: ignore[attr-defined]


def _sync_dml_hook(_module, _inputs, output):
    """Flush DirectML D3D12 command list per transformer block so temporary heaps are freed."""
    t = output[0] if isinstance(output, (tuple, list)) else output
    if isinstance(t, torch.Tensor) and t.device.type == "privateuseone" and t.numel() > 0:
        _ = t.reshape(-1)[0].cpu()


class StableFast3DBackend:
    """Persistent wrapper around Stability AI Stable Fast 3D (`SF3D`)."""

    def __init__(self, upstream_dir: Path, model_dir: Path, device: torch.device, backend_kind: str) -> None:
        self.upstream_dir = upstream_dir
        self.model_dir = model_dir
        self.device = device
        self.backend_kind = backend_kind
        self.model = None

        if str(upstream_dir) not in sys.path:
            sys.path.insert(0, str(upstream_dir))

    def is_loaded(self) -> bool:
        return self.model is not None

    def load(self) -> float:
        if self.model is not None:
            return 0.0

        cfg_path = self.model_dir / "config.yaml"
        weights_path = self.model_dir / "model.safetensors"
        if not cfg_path.is_file() or not weights_path.is_file():
            raise FileNotFoundError(
                f"Stable Fast 3D weights missing in {self.model_dir} "
                f"(expected config.yaml and model.safetensors)"
            )

        t0 = time.perf_counter()
        if self.backend_kind == "directml":
            _patch_directml_sdpa()

        from sf3d.system import SF3D

        try:
            model = SF3D.from_pretrained(
                str(self.model_dir),
                config_name="config.yaml",
                weight_name="model.safetensors",
            )
        except Exception as exc:  # noqa: BLE001 - surface actionable offline-cache guidance
            msg = str(exc)
            if "endswith" in msg or "NoneType" in msg or "offline" in msg.lower():
                raise RuntimeError(
                    "Stable Fast 3D failed to load offline dependencies. "
                    "Ensure `facebook/dinov2-large` weights are cached under "
                    "`models/hf-cache` and open_clip `ViT-B-32/laion2b_s34b_b79k` under "
                    "`models/torch-cache` (run `scripts/prepare-ai-runtime.ps1`). "
                    f"Underlying error: {msg}"
                ) from exc
            raise
        model.eval()
        model.to(self.device)

        if self.backend_kind == "directml":
            # Keep ConvTranspose2d upsampler on CPU because torch-directml's ConvTranspose2d
            # fallback produces zeroed channels on certain strides; wrap forward transparently.
            if hasattr(model, "post_processor"):
                post_proc = model.post_processor.to("cpu")
                orig_pp_forward = post_proc.forward

                def dml_safe_post_processor(triplanes: torch.Tensor) -> torch.Tensor:
                    out_cpu = orig_pp_forward(triplanes.to("cpu"))
                    return out_cpu.to(self.device)

                post_proc.forward = dml_safe_post_processor  # type: ignore[method-assign]

            # CLIP material estimator + Beta.mode use boolean masks/one_hot that DirectML
            # returns as float tensors (`one_hot is only applicable to index tensor`).
            if getattr(model, "image_estimator", None) is not None:
                estimator = model.image_estimator.to("cpu")
                orig_est_forward = estimator.forward

                def dml_safe_image_estimator(images: torch.Tensor, *args, **kwargs):
                    return orig_est_forward(images.to("cpu"), *args, **kwargs)

                estimator.forward = dml_safe_image_estimator  # type: ignore[method-assign]

            # MarchingTetrahedraHelper on DirectML corrupts boolean/arange edge index tables
            # (producing >90% invalid -1 face indices). Keep isosurface_helper on CPU where
            # `torch.unique` already runs, and stub out unused `_all_edges` to avoid a 55s cold stall.
            if hasattr(model, "isosurface_helper") and model.isosurface_helper is not None:
                iso = model.isosurface_helper.to("cpu")
                iso._all_edges = torch.empty((0, 2), dtype=torch.long)
                orig_iso_forward = iso.forward

                def dml_safe_iso_forward(
                    level: torch.Tensor, deformation: Optional[torch.Tensor] = None
                ):
                    lvl_cpu = level.detach().cpu()
                    def_cpu = deformation.detach().cpu() if deformation is not None else None
                    return orig_iso_forward(lvl_cpu, def_cpu)

                iso.forward = dml_safe_iso_forward  # type: ignore[method-assign]

            # Override triplane_to_meshes so grid querying + MLP decoding happen on GPU (in safe chunks)
            # while Marching Tetrahedra + subsequent UV/bake run cleanly on CPU.
            def dml_safe_triplane_to_meshes(scene_codes: torch.Tensor):
                from sf3d.models.utils import scale_tensor

                meshes = []
                iso = model.isosurface_helper
                bbox_cpu = model.bbox.detach().cpu()
                bbox_dml = model.bbox.to(scene_codes.device)
                for i in range(scene_codes.shape[0]):
                    triplane = scene_codes[i]
                    grid_v = scale_tensor(
                        iso.grid_vertices.to(scene_codes.device),
                        iso.points_range,
                        bbox_dml,
                    )
                    values = orig_query_triplane(grid_v, triplane)
                    decoded = orig_decoder_forward(
                        values, include=["vertex_offset", "density"]
                    )
                    sdf = (decoded["density"] - model.cfg.isosurface_threshold).detach().cpu()
                    deform = decoded["vertex_offset"].squeeze(0).detach().cpu()
                    mesh = iso(sdf.view(-1, 1), deform.view(-1, 3))
                    mesh.v_pos = (
                        scale_tensor(mesh.v_pos.detach().cpu(), iso.points_range, bbox_cpu)
                        .float()
                        .contiguous()
                    )
                    mesh.t_pos_idx = mesh.t_pos_idx.detach().cpu().long().contiguous()
                    mesh._v_nrm = None
                    mesh._v_tng = None
                    mesh._v_tex = None
                    mesh._edges = None
                    meshes.append(mesh)
                return meshes

            orig_query_triplane = model.query_triplane
            orig_decoder_forward = model.decoder.forward
            model.triplane_to_meshes = dml_safe_triplane_to_meshes  # type: ignore[method-assign]

            def dml_safe_query_triplane(positions: torch.Tensor, triplanes: torch.Tensor):
                pos_was_cpu = positions.device.type == "cpu"
                pos = positions.to(device=triplanes.device, dtype=triplanes.dtype)
                out = orig_query_triplane(pos, triplanes)
                return out.detach().cpu() if pos_was_cpu else out

            model.query_triplane = dml_safe_query_triplane  # type: ignore[method-assign]

            if hasattr(model, "decoder"):
                decoder = model.decoder

                def dml_safe_decoder_forward(features: torch.Tensor, *args, **kwargs):
                    if features.device.type == "cpu":
                        out = orig_decoder_forward(features.to(self.device), *args, **kwargs)
                        if isinstance(out, dict):
                            return {
                                k: (v.detach().cpu() if isinstance(v, torch.Tensor) else v)
                                for k, v in out.items()
                            }
                        if isinstance(out, torch.Tensor):
                            return out.detach().cpu()
                        return out
                    return orig_decoder_forward(features, *args, **kwargs)

                decoder.forward = dml_safe_decoder_forward  # type: ignore[method-assign]

            # Register per-block command-queue flush hooks on ViT + Transformer blocks.
            for mod in model.modules():
                cls_name = mod.__class__.__name__
                if cls_name in (
                    "BasicTransformerBlock",
                    "ResidualAttentionBlock",
                    "ViTLayer",
                    "Dinov2Layer",
                ):
                    mod.register_forward_hook(_sync_dml_hook)

        self.model = model
        return (time.perf_counter() - t0) * 1000.0

    def unload(self) -> None:
        self.model = None
        gc.collect()
        if self.backend_kind == "cuda" and torch.cuda.is_available():
            torch.cuda.empty_cache()

    def generate(
        self,
        prepared_rgba: Image.Image,
        output_glb_path: Path,
        *,
        texture_resolution: int = 1024,
        remesh_option: str = "none",
        target_face_count: Optional[int] = None,
        progress_cb: Optional[Callable[[str, float, str], None]] = None,
    ) -> dict:
        load_ms = self.load()
        assert self.model is not None

        if progress_cb:
            progress_cb("generating", 0.35, "Running Stable Fast 3D neural reconstruction")

        rgba_cond = prepared_rgba.convert("RGBA")

        t_gen = time.perf_counter()
        autocast_ctx = (
            torch.autocast(device_type="cuda", dtype=torch.bfloat16)
            if self.backend_kind == "cuda"
            else nullcontext()
        )

        remesh_lower = remesh_option.lower()
        if remesh_lower not in ("none", "triangle", "quad"):
            remesh_lower = "none"
        vertex_cnt = (
            max(int(target_face_count) // 2, 500)
            if (target_face_count is not None and remesh_lower != "none")
            else -1
        )

        with torch.no_grad():
            with autocast_ctx:
                mesh, glob_dict = self.model.run_image(
                    rgba_cond,
                    bake_resolution=int(texture_resolution),
                    remesh=remesh_lower,
                    vertex_count=vertex_cnt,
                )

        if progress_cb:
            progress_cb("exporting_glb", 0.85, "Exporting PBR textured GLB")

        t_export = time.perf_counter()
        # Ensure embedded textures use lossless PNG (always supported by Bevy & WASM)
        # and mark PBR material doubleSided so thin furniture structures render cleanly.
        vis = getattr(mesh, "visual", None)
        mat = getattr(vis, "material", None) if vis is not None else None
        if mat is not None:
            for attr in ("baseColorTexture", "normalTexture", "metallicRoughnessTexture"):
                tex = getattr(mat, attr, None)
                if tex is not None and hasattr(tex, "format"):
                    tex.format = "PNG"
            mat.doubleSided = True
        _ = mesh.vertex_normals
        output_glb_path.parent.mkdir(parents=True, exist_ok=True)
        mesh.export(str(output_glb_path), include_normals=True)
        export_ms = (time.perf_counter() - t_export) * 1000.0
        total_gen_ms = (time.perf_counter() - t_gen) * 1000.0

        vertex_count = int(len(mesh.vertices))
        triangle_count = int(len(mesh.faces))

        del mesh, glob_dict
        gc.collect()
        if self.backend_kind == "cuda" and torch.cuda.is_available():
            torch.cuda.empty_cache()

        return {
            "provider": "sf3d",
            "model_id": SF3D_MODEL_ID,
            "model_revision": SF3D_MODEL_REVISION,
            "code_commit": SF3D_CODE_COMMIT,
            "vertex_count": vertex_count,
            "triangle_count": triangle_count,
            "texture_resolution": int(texture_resolution),
            "timings_ms": {
                "load_ms": round(load_ms, 1),
                "inference_and_bake_ms": round(total_gen_ms - export_ms, 1),
                "export_ms": round(export_ms, 1),
            },
        }
