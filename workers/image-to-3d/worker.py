"""Persistent JSON Lines local AI Image-to-3D worker managed by Rust (`crates/image3d`).

Protocol rules:
1. `sys.stdout` is captured exclusively for JSON Lines responses (`_PROTOCOL_OUT`).
2. `sys.stdout` is immediately redirected to `sys.stderr` so third-party libraries can never
   pollute the JSON Lines protocol stream.
3. Runtime inference operates strictly offline (`HF_HUB_OFFLINE=1`, `TRANSFORMERS_OFFLINE=1`).
   Network access is permitted ONLY inside an explicit `install_model` command initiated by the user.
"""

from __future__ import annotations

import io
import json
import os
import platform
import shutil
import sys
import traceback
from pathlib import Path
from typing import Any, Dict, Optional

# 1. Isolate protocol stdout BEFORE importing any ML / C++ libraries.
_PROTOCOL_OUT = io.TextIOWrapper(
    sys.stdout.buffer, encoding="utf-8", line_buffering=True
)
sys.stdout = sys.stderr

WORKER_DIR = Path(__file__).resolve().parent
if str(WORKER_DIR) not in sys.path:
    sys.path.insert(0, str(WORKER_DIR))


def send_frame(payload: Dict[str, Any]) -> None:
    line = json.dumps(payload, ensure_ascii=False)
    _PROTOCOL_OUT.write(line + "\n")
    _PROTOCOL_OUT.flush()


def _configure_offline_env(models_root: Path, work_dir: Optional[Path] = None) -> None:
    hf_cache = models_root / "hf-cache"
    hf_cache.mkdir(parents=True, exist_ok=True)
    torch_cache = models_root / "torch-cache"
    torch_cache.mkdir(parents=True, exist_ok=True)
    os.environ["HF_HOME"] = str(hf_cache)
    os.environ["TRANSFORMERS_CACHE"] = str(hf_cache)
    os.environ["TORCH_HOME"] = str(torch_cache)
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["TRANSFORMERS_OFFLINE"] = "1"
    os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
    if work_dir is not None:
        tmp_dir = work_dir / "tmp"
        tmp_dir.mkdir(parents=True, exist_ok=True)
        os.environ["TEMP"] = str(tmp_dir)
        os.environ["TMP"] = str(tmp_dir)


def _normalize_adapter_name(name: Optional[str]) -> str:
    """Strip NULs / control chars that DirectML sometimes embeds in adapter names."""
    if not name:
        return ""
    return "".join(ch for ch in str(name) if ch.isprintable()).strip()


def _lookup_adapter_vram(reg_vram: Dict[str, int], adapter_name: str) -> int:
    key = _normalize_adapter_name(adapter_name).lower()
    if not key:
        return 0
    if key in reg_vram:
        return reg_vram[key]
    # Fuzzy match: DirectML names can differ slightly from DriverDesc strings.
    for desc, vram_mb in reg_vram.items():
        if key in desc or desc in key:
            return vram_mb
    return 0


def _read_windows_display_vram_map() -> Dict[str, int]:
    """Read 64-bit `HardwareInformation.qwMemorySize` from Windows Display Class registry."""
    result: Dict[str, int] = {}
    if platform.system() != "Windows":
        return result
    try:
        import winreg

        cls_key_path = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, cls_key_path) as root_key:
            idx = 0
            while True:
                try:
                    sub_name = winreg.EnumKey(root_key, idx)
                except OSError:
                    break
                idx += 1
                if not sub_name.isdigit():
                    continue
                try:
                    with winreg.OpenKey(root_key, sub_name) as sub_key:
                        desc, _ = winreg.QueryValueEx(sub_key, "DriverDesc")
                        qw_mem, _ = winreg.QueryValueEx(
                            sub_key, "HardwareInformation.qwMemorySize"
                        )
                        if isinstance(qw_mem, bytes):
                            vram_bytes = int.from_bytes(qw_mem, byteorder="little", signed=False)
                        else:
                            vram_bytes = int(qw_mem)
                        vram_mb = vram_bytes // (1024 * 1024)
                        result[str(desc).strip().lower()] = max(
                            result.get(str(desc).strip().lower(), 0), vram_mb
                        )
                except OSError:
                    continue
    except Exception:
        pass
    return result


class WorkerRuntime:
    def __init__(self) -> None:
        self.initialized = False
        self.models_root: Optional[Path] = None
        self.upstream_root: Optional[Path] = None
        self.work_dir: Optional[Path] = None
        self.backend_kind: str = "none"
        self.device = None
        self.device_id: str = "cpu"
        self.gpu_name: str = "None"
        self.vram_total_mb: int = 0
        self.vram_free_mb: int = 0
        self.segmenter = None
        self.sf3d = None
        self.triposr = None

    def _select_gpu(self, device_preference: str, dml_adapter_hint: Optional[int]) -> None:
        import torch

        pref = (device_preference or "auto").lower()

        if pref in ("auto", "cuda") and torch.cuda.is_available() and torch.cuda.device_count() > 0:
            best_idx = 0
            best_total = 0
            for i in range(torch.cuda.device_count()):
                props = torch.cuda.get_device_properties(i)
                if props.total_memory > best_total:
                    best_total = props.total_memory
                    best_idx = i
            self.backend_kind = "cuda"
            self.device = torch.device(f"cuda:{best_idx}")
            self.device_id = f"cuda:{best_idx}"
            self.gpu_name = torch.cuda.get_device_name(best_idx)
            free_b, total_b = torch.cuda.mem_get_info(best_idx)
            self.vram_total_mb = int(total_b // (1024 * 1024))
            self.vram_free_mb = int(free_b // (1024 * 1024))
            return

        if pref in ("auto", "directml"):
            try:
                import torch_directml

                count = torch_directml.device_count()
                if count > 0:
                    reg_vram = _read_windows_display_vram_map()
                    chosen_idx = 0
                    chosen_name = ""
                    chosen_vram = 0

                    if dml_adapter_hint is not None and 0 <= dml_adapter_hint < count:
                        chosen_idx = dml_adapter_hint
                        chosen_name = _normalize_adapter_name(
                            torch_directml.device_name(chosen_idx)
                        )
                        chosen_vram = _lookup_adapter_vram(reg_vram, chosen_name)
                    else:
                        for i in range(count):
                            name = _normalize_adapter_name(torch_directml.device_name(i))
                            vram_mb = _lookup_adapter_vram(reg_vram, name)
                            # Prefer discrete Radeon RX / NVIDIA / Arc adapters with largest VRAM.
                            if vram_mb > chosen_vram or (chosen_name == "" and i == 0):
                                chosen_idx = i
                                chosen_name = name
                                chosen_vram = vram_mb

                    # If VRAM map failed entirely, still prefer non-iGPU names when possible.
                    if chosen_vram == 0 and count > 1:
                        for i in range(count):
                            name = _normalize_adapter_name(torch_directml.device_name(i))
                            low = name.lower()
                            if any(
                                token in low
                                for token in ("radeon rx", "geforce", "nvidia", "arc ", "rtx ")
                            ):
                                chosen_idx = i
                                chosen_name = name
                                break

                    # Initialize ONLY the chosen discrete adapter (never touch adapter 0 iGPU first).
                    self.device = torch_directml.device(chosen_idx)
                    self.backend_kind = "directml"
                    self.device_id = f"privateuseone:{chosen_idx}"
                    self.gpu_name = chosen_name
                    self.vram_total_mb = chosen_vram
                    # DirectML does not expose live per-process free heap query; apply conservative 88% estimate.
                    self.vram_free_mb = int(chosen_vram * 0.88) if chosen_vram > 0 else 0
                    return
            except ImportError:
                pass

        self.backend_kind = "none"
        self.device = None
        self.device_id = "none"
        self.gpu_name = "No compatible CUDA or DirectML GPU found"
        self.vram_total_mb = 0
        self.vram_free_mb = 0

    def available_models(self) -> list[str]:
        if self.models_root is None:
            return []
        avail: list[str] = []
        sf3d_dir = self.models_root / "stable-fast-3d"
        if (sf3d_dir / "config.yaml").is_file() and (sf3d_dir / "model.safetensors").is_file():
            avail.append("sf3d")
        tsr_dir = self.models_root / "triposr"
        if (tsr_dir / "config.yaml").is_file() and (tsr_dir / "model.ckpt").is_file():
            avail.append("triposr")
        return avail

    def handle_initialize(self, req: Dict[str, Any]) -> Dict[str, Any]:
        import torch

        from segmentation import ForegroundSegmenter
        from sf3d_backend import StableFast3DBackend
        from triposr_backend import TripoSRBackend

        self.models_root = Path(req["models_root"]).resolve()
        self.upstream_root = Path(
            req.get("upstream_root")
            or (WORKER_DIR.parent.parent / "runtime" / "upstream")
        ).resolve()
        work_dir_raw = req.get("work_dir")
        self.work_dir = Path(work_dir_raw).resolve() if work_dir_raw else None
        _configure_offline_env(self.models_root, self.work_dir)

        if self.device is None:
            self._select_gpu(
                req.get("device_preference", "auto"),
                req.get("dml_adapter_index"),
            )

        u2net_path = self.models_root / "image-processing" / "u2net.onnx"
        if u2net_path.is_file() and self.segmenter is None:
            self.segmenter = ForegroundSegmenter(u2net_path)

        if self.device is not None:
            if self.sf3d is None:
                self.sf3d = StableFast3DBackend(
                    upstream_dir=self.upstream_root / "stable-fast-3d",
                    model_dir=self.models_root / "stable-fast-3d",
                    device=self.device,
                    backend_kind=self.backend_kind,
                )
            if self.triposr is None:
                self.triposr = TripoSRBackend(
                    triposr_upstream_dir=self.upstream_root / "TripoSR",
                    sf3d_upstream_dir=self.upstream_root / "stable-fast-3d",
                    model_dir=self.models_root / "triposr",
                    device=self.device,
                    backend_kind=self.backend_kind,
                )

        self.initialized = True
        return {
            "type": "initialized",
            "request_id": req.get("request_id"),
            "protocol_version": 1,
            "backend": self.backend_kind,
            "device_id": self.device_id,
            "gpu_name": self.gpu_name,
            "vram_total_mb": self.vram_total_mb,
            "vram_free_mb": self.vram_free_mb,
            "python_version": platform.python_version(),
            "torch_version": torch.__version__,
            "u2net_ready": self.segmenter is not None,
            "available_models": self.available_models(),
        }

    def handle_status(self, req: Dict[str, Any]) -> Dict[str, Any]:
        import torch

        if self.backend_kind == "cuda" and torch.cuda.is_available():
            idx = self.device.index or 0
            free_b, total_b = torch.cuda.mem_get_info(idx)
            self.vram_total_mb = int(total_b // (1024 * 1024))
            self.vram_free_mb = int(free_b // (1024 * 1024))

        loaded = []
        if self.sf3d is not None and self.sf3d.is_loaded():
            loaded.append("sf3d")
        if self.triposr is not None and self.triposr.is_loaded():
            loaded.append("triposr")

        return {
            "type": "status_response",
            "request_id": req.get("request_id"),
            "initialized": self.initialized,
            "backend": self.backend_kind,
            "device_id": self.device_id,
            "gpu_name": self.gpu_name,
            "vram_total_mb": self.vram_total_mb,
            "vram_free_mb": self.vram_free_mb,
            "u2net_ready": self.segmenter is not None,
            "available_models": self.available_models(),
            "loaded_models": loaded,
        }

    def handle_generate(self, req: Dict[str, Any]) -> Dict[str, Any]:
        if not self.initialized or self.models_root is None:
            raise RuntimeError("Worker is not initialized")
        if self.backend_kind == "none" or self.device is None:
            raise RuntimeError(
                "Local 3D generation requires a compatible NVIDIA (CUDA) or AMD Radeon (DirectML) GPU."
            )

        request_id = req.get("request_id")
        job_id = req.get("job_id")
        provider = (req.get("provider") or "sf3d").lower()
        input_image_path = Path(req["input_image_path"]).resolve()
        output_glb_path = Path(req["output_glb_path"]).resolve()
        preprocessed_path_raw = req.get("preprocessed_image_path")
        preprocessed_path = (
            Path(preprocessed_path_raw).resolve() if preprocessed_path_raw else None
        )

        def emit_progress(stage: str, progress: float, message: str) -> None:
            send_frame(
                {
                    "type": "progress",
                    "request_id": request_id,
                    "job_id": job_id,
                    "stage": stage,
                    "progress": round(float(progress), 3),
                    "message": message,
                }
            )

        emit_progress("preparing_input", 0.12, "Segmenting furniture foreground offline")

        if self.segmenter is None:
            u2net_path = self.models_root / "image-processing" / "u2net.onnx"
            from segmentation import ForegroundSegmenter

            self.segmenter = ForegroundSegmenter(u2net_path)

        prepared_rgba, prep_diag = self.segmenter.prepare_rgba(
            input_image_path,
            remove_background=bool(req.get("remove_background", True)),
            foreground_ratio=float(req.get("foreground_ratio", 0.85)),
            target_size=512,
        )
        if preprocessed_path is not None:
            preprocessed_path.parent.mkdir(parents=True, exist_ok=True)
            prepared_rgba.save(preprocessed_path, format="PNG")

        texture_res = int(req.get("texture_resolution", 1024))

        if provider == "sf3d":
            assert self.sf3d is not None
            # Unload secondary model first if loaded so VRAM stays well below limits
            if self.triposr is not None and self.triposr.is_loaded():
                self.triposr.unload()
            emit_progress("loading_model", 0.22, "Loading Stable Fast 3D weights")
            gen_meta = self.sf3d.generate(
                prepared_rgba,
                output_glb_path,
                texture_resolution=texture_res,
                remesh_option=str(req.get("remesh_option", "none")),
                target_face_count=req.get("target_face_count"),
                progress_cb=emit_progress,
            )
        elif provider == "triposr":
            assert self.triposr is not None
            if self.sf3d is not None and self.sf3d.is_loaded():
                self.sf3d.unload()
            emit_progress("loading_model", 0.22, "Loading TripoSR weights")
            gen_meta = self.triposr.generate(
                prepared_rgba,
                output_glb_path,
                texture_resolution=texture_res,
                mc_resolution=int(req.get("mc_resolution", 256)),
                progress_cb=emit_progress,
            )
        else:
            raise ValueError(f"Unsupported provider `{provider}` (expected `sf3d` or `triposr`)")

        return {
            "type": "completed",
            "request_id": request_id,
            "job_id": job_id,
            "output_glb_path": str(output_glb_path),
            "preprocessed_image_path": str(preprocessed_path) if preprocessed_path else None,
            "image_diagnostics": prep_diag,
            **gen_meta,
        }

    def handle_install_model(self, req: Dict[str, Any]) -> Dict[str, Any]:
        """Explicit user-initiated model download or offline bundle import.

        Any Hugging Face token passed in `hf_token` is kept strictly in local scope for the
        download call and is NEVER written to disk or logs.
        """
        request_id = req.get("request_id")
        target_model = (req.get("model") or "sf3d").lower()
        models_root = Path(req.get("models_root") or self.models_root).resolve()
        hf_token = req.get("hf_token") or None
        offline_bundle = req.get("offline_bundle_path")

        if offline_bundle:
            bundle_path = Path(offline_bundle).resolve()
            if not bundle_path.exists():
                raise FileNotFoundError(f"Offline bundle path not found: {bundle_path}")
            dest_dir = (
                models_root / "stable-fast-3d"
                if target_model == "sf3d"
                else models_root / "triposr"
            )
            dest_dir.mkdir(parents=True, exist_ok=True)
            if bundle_path.is_dir():
                for item in bundle_path.iterdir():
                    if item.is_file():
                        shutil.copy2(item, dest_dir / item.name)
            else:
                shutil.copy2(bundle_path, dest_dir / bundle_path.name)
        else:
            # Temporarily allow Hugging Face download ONLY during this setup call
            prev_offline = os.environ.pop("HF_HUB_OFFLINE", None)
            try:
                from huggingface_hub import hf_hub_download

                if target_model == "sf3d":
                    from sf3d_backend import SF3D_MODEL_ID, SF3D_MODEL_REVISION

                    dest_dir = models_root / "stable-fast-3d"
                    dest_dir.mkdir(parents=True, exist_ok=True)
                    for fname in ("config.yaml", "model.safetensors"):
                        send_frame(
                            {
                                "type": "progress",
                                "request_id": request_id,
                                "stage": "downloading_weights",
                                "progress": 0.4,
                                "message": f"Downloading {SF3D_MODEL_ID}/{fname}",
                            }
                        )
                        hf_hub_download(
                            repo_id=SF3D_MODEL_ID,
                            filename=fname,
                            revision=SF3D_MODEL_REVISION,
                            local_dir=str(dest_dir),
                            local_dir_use_symlinks=False,
                            token=hf_token,
                        )
                elif target_model == "triposr":
                    from triposr_backend import TRIPOSR_MODEL_ID, TRIPOSR_MODEL_REVISION

                    dest_dir = models_root / "triposr"
                    dest_dir.mkdir(parents=True, exist_ok=True)
                    for fname in ("config.yaml", "model.ckpt"):
                        send_frame(
                            {
                                "type": "progress",
                                "request_id": request_id,
                                "stage": "downloading_weights",
                                "progress": 0.4,
                                "message": f"Downloading {TRIPOSR_MODEL_ID}/{fname}",
                            }
                        )
                        hf_hub_download(
                            repo_id=TRIPOSR_MODEL_ID,
                            filename=fname,
                            revision=TRIPOSR_MODEL_REVISION,
                            local_dir=str(dest_dir),
                            local_dir_use_symlinks=False,
                            token=hf_token,
                        )
                else:
                    raise ValueError(f"Unknown model `{target_model}`")
            finally:
                if prev_offline is not None:
                    os.environ["HF_HUB_OFFLINE"] = prev_offline
                else:
                    os.environ["HF_HUB_OFFLINE"] = "1"
                hf_token = None

        self.models_root = models_root
        return {
            "type": "model_installed",
            "request_id": request_id,
            "model": target_model,
            "available_models": self.available_models(),
        }


def main() -> int:
    runtime = WorkerRuntime()
    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        request_id = None
        job_id = None
        try:
            req = json.loads(line)
            request_id = req.get("request_id")
            job_id = req.get("job_id")
            cmd_type = req.get("type")

            if cmd_type == "initialize":
                resp = runtime.handle_initialize(req)
                send_frame(resp)
            elif cmd_type == "status":
                resp = runtime.handle_status(req)
                send_frame(resp)
            elif cmd_type == "generate":
                resp = runtime.handle_generate(req)
                send_frame(resp)
            elif cmd_type == "install_model":
                resp = runtime.handle_install_model(req)
                send_frame(resp)
            elif cmd_type == "shutdown":
                if runtime.sf3d is not None:
                    runtime.sf3d.unload()
                if runtime.triposr is not None:
                    runtime.triposr.unload()
                send_frame({"type": "shutdown_ack", "request_id": request_id})
                return 0
            else:
                send_frame(
                    {
                        "type": "error",
                        "request_id": request_id,
                        "job_id": job_id,
                        "code": "unknown_command",
                        "message": f"Unknown command type: {cmd_type}",
                    }
                )
        except Exception as exc:
            tb = traceback.format_exc()
            sys.stderr.write(tb + "\n")
            sys.stderr.flush()
            msg = str(exc)
            code = "worker_error"
            lower = msg.lower()
            if "401" in lower or "403" in lower or "gated" in lower or "authorized" in lower:
                code = "gated_model_unauthorized"
            elif "out of memory" in lower or "8007000e" in lower or "not enough memory" in lower:
                code = "gpu_out_of_memory"
            elif isinstance(exc, FileNotFoundError):
                code = "model_missing"
            send_frame(
                {
                    "type": "error",
                    "request_id": request_id,
                    "job_id": job_id,
                    "code": code,
                    "message": msg,
                }
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
