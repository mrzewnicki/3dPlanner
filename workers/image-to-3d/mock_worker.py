"""Deterministic GPU-free mock JSON Lines worker for automated Rust IPC tests."""

from __future__ import annotations

import io
import json
import struct
import sys
import time
from pathlib import Path

_PROTOCOL_OUT = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", line_buffering=True)
sys.stdout = sys.stderr


def send(msg: dict) -> None:
    _PROTOCOL_OUT.write(json.dumps(msg) + "\n")
    _PROTOCOL_OUT.flush()


def write_minimal_textured_box_glb(path: Path) -> None:
    """Write a self-contained binary glTF 2.0 (.glb) unit cube with POSITION, NORMAL, TEXCOORD_0, and 1x1 PNG."""
    # Minimal 1x1 RGB PNG
    png_bytes = (
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01"
        b"\x08\x02\x00\x00\x00\x90wS\xde\x00\x00\x00\x0cIDATx\x9cc\xf8\xcf\xc0"
        b"\x00\x00\x03\x01\x01\x00\xc9\xfe\x92\xef\x00\x00\x00\x00IEND\xaeB`\x82"
    )
    # 4 vertices of a simple tetrahedron / wedge with non-zero volume:
    # bounds: X in [-0.4, 0.4], Y in [-0.2, 0.6], Z in [-0.3, 0.3]
    positions = [
        (-0.4, -0.2, -0.3),
        (0.4, -0.2, -0.3),
        (0.0, -0.2, 0.3),
        (0.0, 0.6, 0.0),
    ]
    normals = [
        (0.0, 1.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, 1.0, 0.0),
    ]
    uvs = [
        (0.0, 0.0),
        (1.0, 0.0),
        (0.5, 1.0),
        (0.5, 0.5),
    ]
    indices = [0, 2, 1, 0, 1, 3, 1, 2, 3, 2, 0, 3]

    pos_bin = b"".join(struct.pack("<fff", *p) for p in positions)
    norm_bin = b"".join(struct.pack("<fff", *n) for n in normals)
    uv_bin = b"".join(struct.pack("<ff", *u) for u in uvs)
    idx_bin = b"".join(struct.pack("<H", i) for i in indices)

    def pad4(data: bytes, pad_byte: bytes = b"\x00") -> bytes:
        rem = len(data) % 4
        return data if rem == 0 else data + pad_byte * (4 - rem)

    idx_padded = pad4(idx_bin)
    png_padded = pad4(png_bytes)

    off_pos = 0
    off_norm = off_pos + len(pos_bin)
    off_uv = off_norm + len(norm_bin)
    off_idx = off_uv + len(uv_bin)
    off_png = off_idx + len(idx_padded)
    bin_chunk = pos_bin + norm_bin + uv_bin + idx_padded + png_padded

    gltf = {
        "asset": {"version": "2.0", "generator": "mock_worker"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "name": "MockChair"}],
        "materials": [
            {
                "name": "MockPBR",
                "pbrMetallicRoughness": {
                    "baseColorTexture": {"index": 0},
                    "metallicFactor": 0.05,
                    "roughnessFactor": 0.8,
                },
            }
        ],
        "textures": [{"source": 0}],
        "images": [{"bufferView": 4, "mimeType": "image/png"}],
        "meshes": [
            {
                "name": "MockMesh",
                "primitives": [
                    {
                        "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
                        "indices": 3,
                        "material": 0,
                    }
                ],
            }
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": off_pos, "byteLength": len(pos_bin), "target": 34962},
            {"buffer": 0, "byteOffset": off_norm, "byteLength": len(norm_bin), "target": 34962},
            {"buffer": 0, "byteOffset": off_uv, "byteLength": len(uv_bin), "target": 34962},
            {"buffer": 0, "byteOffset": off_idx, "byteLength": len(idx_bin), "target": 34963},
            {"buffer": 0, "byteOffset": off_png, "byteLength": len(png_bytes)},
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": 4,
                "type": "VEC3",
                "min": [-0.4, -0.2, -0.3],
                "max": [0.4, 0.6, 0.3],
            },
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": 12, "type": "SCALAR"},
        ],
        "buffers": [{"byteLength": len(bin_chunk)}],
    }

    json_bytes = pad4(json.dumps(gltf, separators=(",", ":")).encode("utf-8"), b" ")
    total_len = 12 + 8 + len(json_bytes) + 8 + len(bin_chunk)
    header = struct.pack("<4sII", b"glTF", 2, total_len)
    chunk0 = struct.pack("<II", len(json_bytes), 0x4E4F534A) + json_bytes
    chunk1 = struct.pack("<II", len(bin_chunk), 0x004E4942) + bin_chunk
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(header + chunk0 + chunk1)


def main() -> int:
    # Emit intentional stdout print to prove redirection to stderr works
    print("mock_worker diagnostic print redirected safely to stderr")
    for raw in sys.stdin:
        line = raw.strip()
        if not line:
            continue
        req = json.loads(line)
        cmd = req.get("type")
        req_id = req.get("request_id")
        if cmd == "initialize":
            send(
                {
                    "type": "initialized",
                    "request_id": req_id,
                    "protocol_version": 1,
                    "backend": "cuda",
                    "device_id": "cuda:0",
                    "gpu_name": "Mock GPU 24GB",
                    "vram_total_mb": 24576,
                    "vram_free_mb": 22000,
                    "python_version": "3.11.9",
                    "torch_version": "2.4.1",
                    "u2net_ready": True,
                    "available_models": ["sf3d", "triposr"],
                }
            )
        elif cmd == "status":
            send(
                {
                    "type": "status_response",
                    "request_id": req_id,
                    "initialized": True,
                    "backend": "cuda",
                    "device_id": "cuda:0",
                    "gpu_name": "Mock GPU 24GB",
                    "vram_total_mb": 24576,
                    "vram_free_mb": 22000,
                    "u2net_ready": True,
                    "available_models": ["sf3d", "triposr"],
                    "loaded_models": ["sf3d"],
                }
            )
        elif cmd == "generate":
            delay_ms = int(req.get("mock_delay_ms", 20))
            if req.get("mock_crash"):
                sys.exit(42)
            send(
                {
                    "type": "progress",
                    "request_id": req_id,
                    "job_id": req.get("job_id"),
                    "stage": "generating",
                    "progress": 0.5,
                    "message": "Mock reconstructing 3D mesh",
                }
            )
            time.sleep(delay_ms / 1000.0)
            out_path = Path(req["output_glb_path"])
            write_minimal_textured_box_glb(out_path)
            prep = req.get("preprocessed_image_path")
            if prep:
                Path(prep).parent.mkdir(parents=True, exist_ok=True)
                Path(prep).write_bytes(
                    b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01"
                    b"\x08\x02\x00\x00\x00\x90wS\xde\x00\x00\x00\x0cIDATx\x9cc\xf8\xcf\xc0"
                    b"\x00\x00\x03\x01\x01\x00\xc9\xfe\x92\xef\x00\x00\x00\x00IEND\xaeB`\x82"
                )
            provider = req.get("provider", "sf3d")
            send(
                {
                    "type": "completed",
                    "request_id": req_id,
                    "job_id": req.get("job_id"),
                    "provider": provider,
                    "model_id": "stabilityai/stable-fast-3d"
                    if provider == "sf3d"
                    else "stabilityai/TripoSR",
                    "model_revision": "mock-rev-1",
                    "code_commit": "mock-commit-1",
                    "output_glb_path": str(out_path),
                    "preprocessed_image_path": prep,
                    "vertex_count": 4,
                    "triangle_count": 4,
                    "texture_resolution": int(req.get("texture_resolution", 1024)),
                    "timings_ms": {"load_ms": 1.0, "inference_and_bake_ms": float(delay_ms)},
                }
            )
        elif cmd == "shutdown":
            send({"type": "shutdown_ack", "request_id": req_id})
            return 0
        else:
            send(
                {
                    "type": "error",
                    "request_id": req_id,
                    "code": "unknown_command",
                    "message": f"Unknown command: {cmd}",
                }
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
