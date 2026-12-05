#!/usr/bin/env python3
"""Ephemeral installer helper for Stability AI Stable Fast 3D (`stabilityai/stable-fast-3d`).

Executed by the bundled portable Python runtime (`app/runtime/python/python.exe`) during
Inno Setup installation or post-install setup.

Security guarantees:
- Reads the Hugging Face access token exclusively from `_EPHEMERAL_HF_TOK` in RAM and
  immediately pops/removes it from `os.environ`.
- Never persists the token to disk, Hugging Face token files, or logs.

Exit codes:
- 0: Success (`config.yaml` and `model.safetensors` downloaded and verified).
- 2: Missing/invalid token or 401/403 gated license not accepted on Hugging Face.
- 3: Network / download / filesystem error.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
from pathlib import Path

SF3D_REPO_ID = "stabilityai/stable-fast-3d"
SF3D_REVISION = "f0c9a8ffd62cb1bbc8a7a53c9f87a0be1b6be778"
SF3D_CODE_COMMIT = "ff21fc491b4dc5314bf6734c7c0dabd86b5f5bb2"
SF3D_FILES = ("config.yaml", "model.safetensors")
SF3D_LICENSE_URL = "https://huggingface.co/stabilityai/stable-fast-3d"

EXIT_OK = 0
EXIT_AUTH_OR_GATED = 2
EXIT_NETWORK_OR_IO = 3


def _compute_sha256(path: Path) -> str:
    hasher = hashlib.sha256()
    with path.open("rb") as f:
        while True:
            chunk = f.read(64 * 1024)
            if not chunk:
                break
            hasher.update(chunk)
    return hasher.hexdigest()


def _write_manifest(target_dir: Path, checksums: dict[str, str]) -> None:
    manifest = {
        "model_key": "sf3d",
        "display_name": "Stable Fast 3D (Primary)",
        "repo_id": SF3D_REPO_ID,
        "revision": SF3D_REVISION,
        "code_commit": SF3D_CODE_COMMIT,
        "license": "Stability AI Community License",
        "gated": True,
        "min_vram_mb": 6656,
        "files": [
            {
                "filename": fname,
                "required": True,
                "sha256": checksums.get(fname),
            }
            for fname in SF3D_FILES
        ],
    }
    manifest_path = target_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2), encoding="utf-8")


def main() -> int:
    # Immediately pop the token from process environment so child modules cannot leak it.
    token = os.environ.pop("_EPHEMERAL_HF_TOK", "").strip()

    parser = argparse.ArgumentParser(
        description="Download gated Stable Fast 3D weights into models/stable-fast-3d."
    )
    parser.add_argument(
        "--models-root",
        required=True,
        help="Target models directory (e.g. {app}/models).",
    )
    args = parser.parse_args()

    if not token or not token.startswith("hf_"):
        print(
            "ERROR [AUTH]: Missing or invalid Hugging Face token (must start with 'hf_').\n"
            f"Accept the Stability AI Community License at {SF3D_LICENSE_URL} and provide "
            "a valid Hugging Face Read token.",
            file=sys.stderr,
        )
        return EXIT_AUTH_OR_GATED

    models_root = Path(args.models_root).resolve()
    target_dir = models_root / "stable-fast-3d"
    hf_cache_dir = models_root / "hf-cache"
    tmp_dir = models_root / ".tmp-sf3d"

    try:
        target_dir.mkdir(parents=True, exist_ok=True)
        hf_cache_dir.mkdir(parents=True, exist_ok=True)
        tmp_dir.mkdir(parents=True, exist_ok=True)
    except OSError as exc:
        print(
            f"ERROR [IO]: Failed to create target directories under {models_root}: {exc}",
            file=sys.stderr,
        )
        return EXIT_NETWORK_OR_IO

    os.environ["HF_HOME"] = str(hf_cache_dir)
    os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
    os.environ["HF_HUB_DISABLE_SYMLINKS_WARNING"] = "1"
    os.environ["TEMP"] = str(tmp_dir)
    os.environ["TMP"] = str(tmp_dir)

    try:
        from huggingface_hub import hf_hub_download
        from huggingface_hub.utils import (
            GatedRepoError,
            HfHubHTTPError,
            RepositoryNotFoundError,
        )
    except Exception as exc:  # noqa: BLE001
        print(
            f"ERROR [RUNTIME]: Failed to import huggingface_hub: {exc}",
            file=sys.stderr,
        )
        return EXIT_NETWORK_OR_IO

    try:
        for filename in SF3D_FILES:
            print(f"Downloading {SF3D_REPO_ID}/{filename}@{SF3D_REVISION}...", flush=True)
            hf_hub_download(
                repo_id=SF3D_REPO_ID,
                filename=filename,
                revision=SF3D_REVISION,
                local_dir=str(target_dir),
                local_dir_use_symlinks=False,
                token=token,
            )
    except (GatedRepoError, RepositoryNotFoundError) as exc:
        print(
            "ERROR [GATED_OR_UNAUTHORIZED]: Access to stabilityai/stable-fast-3d was denied.\n"
            f"1. Visit {SF3D_LICENSE_URL} and accept the Stability AI Community License.\n"
            "2. Ensure your Hugging Face token ('hf_...') has Read access to gated repositories.\n"
            f"Details: {exc}",
            file=sys.stderr,
        )
        return EXIT_AUTH_OR_GATED
    except HfHubHTTPError as exc:
        status = getattr(getattr(exc, "response", None), "status_code", None)
        if status in (401, 403):
            print(
                f"ERROR [HTTP_{status}]: Hugging Face rejected the token or gated license was not accepted.\n"
                f"Please accept the license at {SF3D_LICENSE_URL} and check your 'hf_...' token.",
                file=sys.stderr,
            )
            return EXIT_AUTH_OR_GATED
        print(
            f"ERROR [NETWORK]: Hugging Face HTTP error while downloading SF3D weights: {exc}",
            file=sys.stderr,
        )
        return EXIT_NETWORK_OR_IO
    except Exception as exc:  # noqa: BLE001
        msg = str(exc)
        if "401" in msg or "403" in msg or "gated" in msg.lower() or "unauthorized" in msg.lower():
            print(
                f"ERROR [AUTH]: Authorization failed for {SF3D_REPO_ID}.\n"
                f"Accept the license at {SF3D_LICENSE_URL} and verify your token.\n"
                f"Details: {msg}",
                file=sys.stderr,
            )
            return EXIT_AUTH_OR_GATED
        print(
            f"ERROR [NETWORK]: Failed downloading Stable Fast 3D weights: {msg}",
            file=sys.stderr,
        )
        return EXIT_NETWORK_OR_IO
    finally:
        # Clear local reference to token and remove temporary folder
        token = ""
        try:
            import shutil

            if tmp_dir.exists():
                shutil.rmtree(tmp_dir, ignore_errors=True)
        except Exception:  # noqa: BLE001
            pass

    checksums: dict[str, str] = {}
    for filename in SF3D_FILES:
        fpath = target_dir / filename
        if not fpath.is_file() or fpath.stat().st_size == 0:
            print(
                f"ERROR [VERIFY]: Expected non-empty file {fpath}, but it is missing or empty.",
                file=sys.stderr,
            )
            return EXIT_NETWORK_OR_IO
        checksums[filename] = _compute_sha256(fpath)

    try:
        _write_manifest(target_dir, checksums)
    except OSError as exc:
        print(
            f"WARNING: Downloaded SF3D weights but could not write manifest.json: {exc}",
            file=sys.stderr,
        )

    print(
        f"SUCCESS: Stable Fast 3D ({SF3D_REVISION[:10]}) installed at {target_dir}",
        flush=True,
    )
    return EXIT_OK


if __name__ == "__main__":
    sys.exit(main())
