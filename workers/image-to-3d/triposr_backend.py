"""TripoSR local inference backend (secondary / MIT fallback) for CUDA and Windows DirectML.

Uses SF3D's compiled C++ `uv_unwrapper` and `texture_baker` wheels to bake a proper UV-mapped
PBR baseColor texture into the exported binary `.glb` without relying on `xatlas`.
"""

from __future__ import annotations

import gc
import sys
import time
from pathlib import Path
from typing import Callable, Optional

import numpy as np
import torch
import torch.nn.functional as F
import trimesh
import trimesh.visual
import trimesh.visual.material
from PIL import Image

from sf3d_backend import _patch_directml_sdpa, _sync_dml_hook

TRIPOSR_CODE_COMMIT = "107cefdc244c39106fa830359024f6a2f1c78871"
TRIPOSR_MODEL_ID = "stabilityai/TripoSR"
TRIPOSR_MODEL_REVISION = "5b521936b01fbe1890f6f9baed0254ab6351c04a"


def _ensure_torchmcubes_shim() -> None:
    """Provide a `skimage.measure.marching_cubes`-backed `torchmcubes` module if `torchmcubes` is not installed,
    allowing untouched upstream `tsr.system` to import cleanly on Windows without compiling `torchmcubes`."""
    if "torchmcubes" in sys.modules:
        return
    try:
        import torchmcubes  # noqa: F401
    except ImportError:
        import types
        from skimage.measure import marching_cubes as sk_marching_cubes

        shim = types.ModuleType("torchmcubes")

        def marching_cubes(volume: torch.Tensor, thresh: float):
            vol_np = volume.detach().cpu().numpy()
            verts, faces, _normals, _values = sk_marching_cubes(vol_np, level=float(thresh))
            # Match torchmcubes coordinate ordering expected by upstream MarchingCubeHelper
            verts_zyx = np.ascontiguousarray(verts[:, [2, 1, 0]], dtype=np.float32)
            faces_i64 = np.ascontiguousarray(faces, dtype=np.int64)
            return torch.from_numpy(verts_zyx), torch.from_numpy(faces_i64)

        shim.marching_cubes = marching_cubes  # type: ignore[attr-defined]
        sys.modules["torchmcubes"] = shim


class TripoSRBackend:
    """Persistent wrapper around VAST-AI / Stability AI TripoSR (`TSR`)."""

    def __init__(
        self,
        triposr_upstream_dir: Path,
        sf3d_upstream_dir: Path,
        model_dir: Path,
        device: torch.device,
        backend_kind: str,
    ) -> None:
        self.triposr_upstream_dir = triposr_upstream_dir
        self.sf3d_upstream_dir = sf3d_upstream_dir
        self.model_dir = model_dir
        self.device = device
        self.backend_kind = backend_kind
        self.model = None
        self.baker = None

        for p in (triposr_upstream_dir, sf3d_upstream_dir):
            if str(p) not in sys.path:
                sys.path.insert(0, str(p))

    def is_loaded(self) -> bool:
        return self.model is not None

    def load(self) -> float:
        if self.model is not None:
            return 0.0

        cfg_path = self.model_dir / "config.yaml"
        weights_path = self.model_dir / "model.ckpt"
        if not cfg_path.is_file() or not weights_path.is_file():
            raise FileNotFoundError(
                f"TripoSR weights missing in {self.model_dir} "
                f"(expected config.yaml and model.ckpt)"
            )

        t0 = time.perf_counter()
        if self.backend_kind == "directml":
            _patch_directml_sdpa()
        _ensure_torchmcubes_shim()

        from texture_baker import TextureBaker
        from tsr.system import TSR

        model = TSR.from_pretrained(
            str(self.model_dir),
            config_name="config.yaml",
            weight_name="model.ckpt",
        )
        model.renderer.set_chunk_size(8192)
        model.eval()
        model.to(self.device)

        if self.backend_kind == "directml":
            post_proc = model.post_processor.to("cpu")
            orig_pp_forward = post_proc.forward

            def dml_safe_post_processor(triplanes: torch.Tensor) -> torch.Tensor:
                out_cpu = orig_pp_forward(triplanes.to("cpu"))
                return out_cpu.to(self.device)

            post_proc.forward = dml_safe_post_processor  # type: ignore[method-assign]

            for mod in model.modules():
                if mod.__class__.__name__ in (
                    "BasicTransformerBlock",
                    "ResidualAttentionBlock",
                    "ViTLayer",
                    "Dinov2Layer",
                ):
                    mod.register_forward_hook(_sync_dml_hook)

        self.model = model
        self.baker = TextureBaker()
        return (time.perf_counter() - t0) * 1000.0

    def unload(self) -> None:
        self.model = None
        self.baker = None
        gc.collect()
        if self.backend_kind == "cuda" and torch.cuda.is_available():
            torch.cuda.empty_cache()

    def generate(
        self,
        prepared_rgba: Image.Image,
        output_glb_path: Path,
        *,
        texture_resolution: int = 1024,
        mc_resolution: int = 256,
        progress_cb: Optional[Callable[[str, float, str], None]] = None,
    ) -> dict:
        load_ms = self.load()
        assert self.model is not None and self.baker is not None

        if progress_cb:
            progress_cb("generating", 0.35, "Running TripoSR neural triplane inference")

        # Composite RGBA foreground onto neutral 0.5 gray conditioning image (384x384).
        arr = np.asarray(prepared_rgba.convert("RGBA"), dtype=np.float32) / 255.0
        rgb = arr[:, :, :3] * arr[:, :, 3:4] + (1.0 - arr[:, :, 3:4]) * 0.5
        cond_pil = Image.fromarray(
            np.clip(rgb * 255.0, 0.0, 255.0).astype(np.uint8), mode="RGB"
        ).resize((384, 384), Image.Resampling.LANCZOS)

        t_fwd = time.perf_counter()
        with torch.no_grad():
            scene_codes = self.model([cond_pil], device=self.device)
            _ = scene_codes[0, 0, 0, 0, 0].cpu()
        fwd_ms = (time.perf_counter() - t_fwd) * 1000.0

        if progress_cb:
            progress_cb("extracting_mesh", 0.60, "Extracting marching cubes isosurface")

        t_mc = time.perf_counter()
        from sf3d.models.mesh import Mesh as Sf3dMesh
        from sf3d.models.utils import dilate_fill, float32_to_uint8_np
        from tsr.models.isosurface import MarchingCubeHelper
        from tsr.utils import scale_tensor

        helper = MarchingCubeHelper(int(mc_resolution))
        radius = float(self.model.renderer.cfg.radius)
        grid_v = scale_tensor(
            helper.grid_vertices,
            helper.points_range,
            (-radius, radius),
        )
        densities_chunks = []
        with torch.no_grad():
            for i in range(0, grid_v.shape[0], 65536):
                chunk = grid_v[i : i + 65536].to(self.device)
                out = self.model.renderer.query_triplane(
                    self.model.decoder, chunk, scene_codes[0]
                )
                densities_chunks.append(out["density_act"].cpu())
        density = torch.cat(densities_chunks, dim=0)
        v_pos, t_pos_idx = helper(-(density - 25.0))
        v_pos = scale_tensor(v_pos, helper.points_range, (-radius, radius))
        # Ensure outward-pointing CCW triangle winding before UV unwrapping.
        v_cpu = v_pos.detach().cpu().float().contiguous()
        f_cpu = t_pos_idx.detach().cpu().long().contiguous()
        if f_cpu.numel() > 0 and v_cpu.shape[0] >= 3:
            v0 = v_cpu[f_cpu[:, 0]]
            v1 = v_cpu[f_cpu[:, 1]]
            v2 = v_cpu[f_cpu[:, 2]]
            fn = torch.cross(v1 - v0, v2 - v0, dim=-1)
            centers = (v0 + v1 + v2) / 3.0
            centroid = v_cpu.mean(dim=0, keepdim=True)
            outward = ((fn * (centers - centroid)).sum(dim=-1) > 0).float().mean().item()
            if outward < 0.5:
                f_cpu = f_cpu[:, [0, 2, 1]].contiguous()
        mc_ms = (time.perf_counter() - t_mc) * 1000.0

        if v_cpu.shape[0] < 3 or f_cpu.shape[0] < 1:
            raise RuntimeError(
                "3D reconstruction produced an empty mesh — ensure the input photo clearly shows a single furniture item."
            )

        if progress_cb:
            progress_cb("baking_texture", 0.78, "Unwrapping UVs and baking PBR texture atlas")

        t_bake = time.perf_counter()
        sf_mesh = Sf3dMesh(v_cpu, f_cpu)
        sf_mesh.unwrap_uv()

        tex_res = int(texture_resolution)
        rast = self.baker.rasterize(sf_mesh.v_tex, sf_mesh.t_pos_idx, tex_res)
        bake_mask = self.baker.get_mask(rast)
        pos_bake = self.baker.interpolate(sf_mesh.v_pos, rast, sf_mesh.t_pos_idx)
        gb_pos = pos_bake[bake_mask]

        rgb_chunks = []
        with torch.no_grad():
            for i in range(0, gb_pos.shape[0], 65536):
                chunk = gb_pos[i : i + 65536].to(self.device)
                out = self.model.renderer.query_triplane(
                    self.model.decoder, chunk, scene_codes[0]
                )
                rgb_chunks.append(out["color"].cpu())

        albedo = torch.zeros((tex_res, tex_res, 3), dtype=torch.float32)
        if rgb_chunks:
            albedo[bake_mask] = torch.cat(rgb_chunks, dim=0)
        padded = (
            dilate_fill(
                albedo.permute(2, 0, 1)[None, ...].contiguous(),
                bake_mask.unsqueeze(0).unsqueeze(0),
                iterations=max(tex_res // 150, 2),
            )
            .squeeze(0)
            .permute(1, 2, 0)
            .contiguous()
            .numpy()
        )
        albedo_img = Image.fromarray(float32_to_uint8_np(padded)).convert("RGB")
        albedo_img.format = "PNG"

        verts_np = sf_mesh.v_pos.cpu().numpy()
        faces_np = sf_mesh.t_pos_idx.cpu().numpy()
        uvs_np = sf_mesh.v_tex.cpu().numpy()

        if progress_cb:
            progress_cb("exporting_glb", 0.90, "Exporting textured PBR GLB")

        material = trimesh.visual.material.PBRMaterial(
            name="GeneratedFurnitureMaterial",
            baseColorTexture=albedo_img,
            metallicFactor=0.05,
            roughnessFactor=0.78,
            doubleSided=True,
        )
        visuals = trimesh.visual.texture.TextureVisuals(uv=uvs_np, material=material)
        tmesh = trimesh.Trimesh(
            vertices=verts_np,
            faces=faces_np,
            visual=visuals,
            process=False,
        )
        # Rotate Z-up -> Y-up matching SF3D convention; Rust ImportedModelProcessor normalizes Y=0 floor contact.
        rot = trimesh.transformations.rotation_matrix(np.radians(-90.0), [1, 0, 0])
        tmesh.apply_transform(rot)
        tmesh.apply_transform(
            trimesh.transformations.rotation_matrix(np.radians(90.0), [0, 1, 0])
        )
        _ = tmesh.vertex_normals
        output_glb_path.parent.mkdir(parents=True, exist_ok=True)
        tmesh.export(str(output_glb_path), include_normals=True)
        bake_ms = (time.perf_counter() - t_bake) * 1000.0

        vertex_count = int(len(tmesh.vertices))
        triangle_count = int(len(tmesh.faces))

        del scene_codes, density, densities_chunks, rgb_chunks, rast, pos_bake, gb_pos, albedo, tmesh
        gc.collect()
        if self.backend_kind == "cuda" and torch.cuda.is_available():
            torch.cuda.empty_cache()

        return {
            "provider": "triposr",
            "model_id": TRIPOSR_MODEL_ID,
            "model_revision": TRIPOSR_MODEL_REVISION,
            "code_commit": TRIPOSR_CODE_COMMIT,
            "vertex_count": vertex_count,
            "triangle_count": triangle_count,
            "texture_resolution": int(texture_resolution),
            "timings_ms": {
                "load_ms": round(load_ms, 1),
                "forward_ms": round(fwd_ms, 1),
                "isosurface_ms": round(mc_ms, 1),
                "bake_and_export_ms": round(bake_ms, 1),
            },
        }
