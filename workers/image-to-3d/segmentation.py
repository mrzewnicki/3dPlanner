"""Offline foreground segmentation and object centering using ONNX Runtime (u2net.onnx).

Intentionally avoids `rembg`, `pymatting`, and `numba` (`llvmlite.dll`) because `llvmlite.dll`
conflicts in-process with the AMD Windows D3D12 shader compiler (`amdxc64.dll`) under DirectML.
"""

from __future__ import annotations

from pathlib import Path
from typing import Tuple

import numpy as np
import onnxruntime as ort
from PIL import Image, ImageOps


class ForegroundSegmenter:
    """Reusable CPU ONNX session for U2Net foreground alpha extraction."""

    def __init__(self, onnx_path: Path) -> None:
        if not onnx_path.is_file():
            raise FileNotFoundError(f"u2net.onnx not found at {onnx_path}")
        sess_opts = ort.SessionOptions()
        sess_opts.intra_op_num_threads = 4
        sess_opts.log_severity_level = 3
        self._session = ort.InferenceSession(
            str(onnx_path),
            sess_options=sess_opts,
            providers=["CPUExecutionProvider"],
        )
        self._input_name = self._session.get_inputs()[0].name

    def predict_alpha(self, rgb_image: Image.Image) -> Image.Image:
        """Predict an 8-bit alpha mask matching `rgb_image.size`."""
        orig_w, orig_h = rgb_image.size
        resized = rgb_image.convert("RGB").resize((320, 320), Image.Resampling.BILINEAR)
        arr = np.asarray(resized, dtype=np.float32) / 255.0
        mean = np.array([0.485, 0.456, 0.406], dtype=np.float32)
        std = np.array([0.229, 0.224, 0.225], dtype=np.float32)
        norm = ((arr - mean) / std).transpose(2, 0, 1)[None, ...]
        outputs = self._session.run(None, {self._input_name: norm})
        pred = np.squeeze(outputs[0])
        pmin = float(pred.min())
        pmax = float(pred.max())
        pred = (pred - pmin) / max(pmax - pmin, 1e-6)
        mask_u8 = np.clip(pred * 255.0, 0.0, 255.0).astype(np.uint8)
        return Image.fromarray(mask_u8, mode="L").resize(
            (orig_w, orig_h), Image.Resampling.BILINEAR
        )

    def prepare_rgba(
        self,
        input_path: Path,
        *,
        remove_background: bool = True,
        foreground_ratio: float = 0.85,
        target_size: int = 512,
    ) -> Tuple[Image.Image, dict]:
        """Load image, apply EXIF transpose, segment foreground, and square-pad."""
        img = ImageOps.exif_transpose(Image.open(input_path))
        orig_w, orig_h = img.size

        has_useful_alpha = False
        if img.mode == "RGBA":
            alpha_extrema = img.getchannel("A").getextrema()
            if alpha_extrema and alpha_extrema[0] < 245:
                has_useful_alpha = True

        if has_useful_alpha:
            rgba = img.copy()
            bg_method = "existing_alpha"
        elif remove_background:
            rgb = img.convert("RGB")
            alpha = self.predict_alpha(rgb)
            rgba = rgb.copy()
            rgba.putalpha(alpha)
            bg_method = "u2net_onnx"
        else:
            rgba = img.convert("RGBA")
            bg_method = "none"

        cropped, coverage = center_and_pad_rgba(
            rgba, foreground_ratio=foreground_ratio, target_size=target_size
        )
        diagnostics = {
            "original_width": orig_w,
            "original_height": orig_h,
            "prepared_size": target_size,
            "background_method": bg_method,
            "foreground_coverage": round(coverage, 4),
        }
        return cropped, diagnostics


def center_and_pad_rgba(
    image: Image.Image,
    *,
    foreground_ratio: float = 0.85,
    target_size: int = 512,
) -> Tuple[Image.Image, float]:
    """Crop tight foreground bounding box and center into a square RGBA canvas."""
    arr = np.asarray(image.convert("RGBA"))
    alpha = arr[:, :, 3]
    fg_mask = alpha > 32
    total_px = max(alpha.size, 1)
    coverage = float(fg_mask.sum()) / float(total_px)

    ys, xs = np.where(fg_mask)
    if len(xs) < 16 or len(ys) < 16:
        # Fallback if segmentation found almost nothing: keep full image centered
        w, h = image.size
        side = max(w, h)
        canvas = Image.new("RGBA", (side, side), (0, 0, 0, 0))
        canvas.paste(image.convert("RGBA"), ((side - w) // 2, (side - h) // 2))
        return canvas.resize((target_size, target_size), Image.Resampling.LANCZOS), coverage

    x0, x1 = int(xs.min()), int(xs.max()) + 1
    y0, y1 = int(ys.min()), int(ys.max()) + 1
    crop = image.crop((x0, y0, x1, y1))
    cw, ch = crop.size
    ratio = max(0.5, min(float(foreground_ratio), 0.98))
    canvas_side = max(int(round(max(cw, ch) / ratio)), 1)
    canvas = Image.new("RGBA", (canvas_side, canvas_side), (0, 0, 0, 0))
    offset_x = (canvas_side - cw) // 2
    offset_y = (canvas_side - ch) // 2
    canvas.paste(crop, (offset_x, offset_y))
    resized = canvas.resize((target_size, target_size), Image.Resampling.LANCZOS)
    return resized, coverage
