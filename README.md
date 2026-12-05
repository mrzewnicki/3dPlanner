# Interior Designer

Browser-capable 3D interior design app: **Bevy** frontend (native + WASM) + **Axum** backend + shared Rust domain crates.

Coordinate system: **Y-up**, **XZ floor**, floor at **Y = 0**, **1 unit = 1 meter**.

Phase roadmap and version lock notes: [`docs/PLAN.md`](docs/PLAN.md).

## Prerequisites

| Tool | Notes |
|------|--------|
| Rust 1.97+ (stable) | `rustup update stable` — Bevy 0.20 requires ≥1.97.1 |
| Docker | For PostgreSQL via Compose |
| Trunk (WASM) | `cargo install trunk --locked` |
| wasm target | `rustup target add wasm32-unknown-unknown` |

### Linux extra packages

```bash
# Debian/Ubuntu — Bevy + bevy_egui native
sudo apt install libasound2-dev libudev-dev pkg-config \
  libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev
```

### Windows

- Use the **MSVC** toolchain (`stable-x86_64-pc-windows-msvc`)
- Visual Studio **2022 Build Tools** with “Desktop development with C++” (UCRT + `msvcrt.lib`)
- If `link.exe` fails with `LNK1104: msvcrt.lib`, open a “x64 Native Tools” / VsDevCmd shell, or run:

  ```powershell
  .\scripts\cargo-vs.ps1 check --workspace
  ```

- Optional: Docker Desktop for Postgres

## Quick start

```bash
# From repo root
cp .env.example .env          # Windows: copy .env.example .env

# Optional database
docker compose up -d

# Backend
cargo run -p server

# Frontend (native) — second terminal
cargo run -p web
```

Health check: [http://127.0.0.1:8080/health](http://127.0.0.1:8080/health)

### Windows (PowerShell)

```powershell
Copy-Item .env.example .env
docker compose up -d
cargo run -p server
# other terminal:
cargo run -p web
```

### Linux

```bash
cp .env.example .env
docker compose up -d
cargo run -p server
# other terminal:
cargo run -p web
```

## WASM build

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked

# From apps/web (recommended)
cd apps/web
trunk serve

# Or from repo root
trunk serve --config apps/web/Trunk.toml
```

Serves at `http://127.0.0.1:8081` by default.

### Alternative without Trunk

```bash
cargo build -p web --target wasm32-unknown-unknown --release
# Then run wasm-bindgen against target/wasm32-unknown-unknown/release/web.wasm
# and host apps/web/web/index.html + the generated JS glue.
```

First WASM compile of Bevy is large/slow; use Trunk’s `data-wasm-opt="0"` during development (`apps/web/web/index.html`).

Verify the WASM target (no full link required for day-to-day):

```bash
# Linux / macOS
cargo check -p web --target wasm32-unknown-unknown

# Windows (MSVC via VsDevCmd helper)
.\scripts\cargo-vs.ps1 -- check -p web --target wasm32-unknown-unknown
```

Native editor remains the full path for AI, product URL import, and file dialogs; WASM is the browser viewport + local editing.

## Workspace commands

```bash
cargo fmt
cargo check --workspace
cargo test --workspace
cargo build -p server
cargo build -p web
```

## Environment

See [`.env.example`](.env.example). Secrets (API keys) stay on the **server only** — never compile them into WASM.

| Variable | Default | Purpose |
|----------|---------|---------|
| `HOST` | `127.0.0.1` | Bind address |
| `PORT` | `8080` | HTTP port |
| `DATABASE_URL` | (optional) | Postgres URL |
| `RUST_LOG` | `info` | Tracing filter |

The server **starts without Postgres** if `DATABASE_URL` is unset or unreachable (Phase 1).

## Camera & view (Phase 4)

- **Right mouse**: orbit (3D) / pan (2D mode)
- **Middle mouse** or **Shift+Right mouse**: pan (XZ)
- **Scroll**: zoom
- **R** / **Home**: reset camera
- **T**: quick top-down angle · **V** / toolbar **2D|3D** / **2**/**3**: view mode

## Room editing (Phase 2+)

- Left panel: room list + **Create room**
- Right panel: rename, width/depth/height sliders, add/remove door & window openings
- Viewport rebuilds separate floor + wall meshes when dimensions/openings change
- Rooms persist via Phase 5 Save / Load (local JSON and/or server)

## Furniture & editor UX (Phases 3–4)

- Left panel: **Furniture library** — click to place in the selected room
- **LMB** pick / drag on the floor · **Shift+LMB** multi-select · **Esc** deselect
- **Q** / **E**: rotate ±90° · **Delete**: remove selection
- **Ctrl+Z** / **Ctrl+Y**: undo / redo (create, delete, move, rotate, resize, room geometry)
- Snap: grid, wall pull, furniture edge-align (left panel)
- Soft collision warnings in the inspector (outside room, walls, overlap, door block)
- Wall cutaway + shared materials / higher procedural detail (Phase 8)
- Inspector: move, yaw, resize (regenerates mesh), **Duplicate**, **Delete**

## Persistence (Phase 5)

Toolbar: **Save** / **Load** (local JSON), **Save server** / **Load server** (REST), autosave every 30s to `projects/autosave.json`.

### Project JSON (`format_version: 1`)

Bevy-free document: project metadata, rooms + openings, furniture instances + embedded definitions, scene config (view/snap/selection/camera focus), asset refs. Validated on load.

### REST API

| Method | Path | Notes |
|--------|------|--------|
| GET | `/api/projects` | List summaries |
| POST | `/api/projects` | Full `ProjectDocument` **or** `{ "name": "..." }` starter |
| GET | `/api/projects/{id}` | Full document |
| PUT | `/api/projects/{id}` | Update document |
| DELETE | `/api/projects/{id}` | Remove |

Without `DATABASE_URL` (or if Postgres is down), the server keeps projects **in memory**. With Docker Postgres + `DATABASE_URL`, SQLx applies `migrations/` and stores JSONB documents.

Asset files: `AssetStore` trait → local `ASSET_ROOT` (default `assets/uploads`); S3 remains a post-MVP stub.

Editor API base URL: env `INTERIOR_API_URL` (default `http://127.0.0.1:8080`), editable in the left panel.

## End-to-end workflow (MVP)

1. Start **server** (`cargo run -p server`) and **editor** (`cargo run -p web`)
2. **Create room** (left panel) → adjust size / openings in the inspector
3. Select the room → click a **Furniture library** item to place
4. **LMB** drag to move · **Q/E** rotate · snap (grid / wall / furniture align) · soft collision warnings in the inspector
5. Optional: **AI assist** (floor plan / photo) or **Import from URL** → review manual fields → **Place AI result**
6. **Save** locally and/or **Save server** · reload with Load / Load server · autosave every 30s

Wall **cutaway** (inspector checkbox) hides the south wall in 3D so the interior stays readable.

## AI assist (Phase 6)

Keys stay on the **server only** (`.env` → `OPENAI_API_KEY`). Without a key the server uses **MockAiProvider** (responses are labeled `source: mock`, never pretended to be OpenAI). Set `AI_PROVIDER=disabled` to return clear 503s while keeping the editor usable.

Left panel **AI assist**: Check AI → upload floor plan PNG/JPG → Analyze → Apply (then Load server) · Analyze furniture photo · Manual category/dimensions fallback · Place result into the room.

| Method | Path |
|--------|------|
| GET | `/api/ai/status` |
| POST | `/api/projects/{id}/floor-plans` (multipart `file`) |
| POST | `/api/floor-plans/{id}/analyze` |
| GET | `/api/floor-plans/{id}/status` |
| POST | `/api/floor-plans/{id}/apply` |
| POST | `/api/furniture/analyze` (multipart) |
| POST | `/api/furniture/analyze/manual` |
| GET | `/api/furniture/library` |
| GET | `/api/jobs/{id}` |

PDF floor plans are deferred. Async jobs avoid blocking HTTP.

## Product URL import (Phase 7)

Paste a shop URL in the left panel → **Import from URL** (`POST /api/furniture/from-url`).

- Parses **JSON-LD Product** first, then **Open Graph**, then simple HTML hints
- SSRF protections: no private/link-local/metadata IPs, scheme allowlist, timeouts, 2 MiB body cap
- Does not bypass CAPTCHA, login, or paywalls — if the page is blocked or sparse, complete the **manual** fields and Place
- Imported defs keep `product_url` (+ brand / description / image URLs when found)

## Architecture (short)

- `crates/domain` — Bevy-free models (`Project`, `Room`, openings, units, IDs)
- `crates/geometry` — procedural floor/wall `MeshData` (no UI)
- `crates/floorplan` — room → mesh builders
- `crates/furniture` — catalog + procedural generator + instances
- `crates/editor` — selection, snap settings, view mode, undo commands
- `crates/collision` — soft warnings, grid/wall snap, floor ray
- `crates/scene` — `ProjectDocument` serialization
- `crates/storage` — repository + `AssetStore` traits (memory / local FS)
- `crates/persistence` — SQLx Postgres adapter + migrations
- `crates/ai` — AiProvider trait, mock + OpenAI, jobs, validation
- `crates/product` — SSRF-safe product URL fetch + JSON-LD/OG extraction
- `crates/image3d` — Local offline AI Image-to-3D (`Stable Fast 3D` primary + `TripoSR` MIT fallback), GPU capability check, JSON-Lines Python worker supervisor, GLB validation/normalization (`Y=0` floor pivot, meter scaling, convex XZ footprint)
- `crates/shared` — DTOs / health payload
- `apps/web` — Bevy + bevy_egui editor (`MemoryAssetReader` `generated://` GLB loader for native + WASM)
- `apps/server` — Axum REST + tracing + config (`/api/image3d/*` + `/api/assets/{*key}`)
- `workers/image-to-3d` — Self-contained offline Python 3.11 inference worker (`CUDA` + Windows `DirectML`)

## Local AI Image-to-3D Generation (Offline GPU)

Generates textured 3D `.glb` furniture assets locally on NVIDIA (`CUDA`) and AMD Radeon (`DirectML`) GPUs with zero cloud inference dependency. Model & compatibility benchmarks: [`docs/image-to-3d/model-selection.md`](docs/image-to-3d/model-selection.md).

### One-time runtime & weight setup (Windows PowerShell)

```powershell
# Bootstrap portable Python 3.11.9, native C++ UV/texture baker wheels, U2Net ONNX, and MIT TripoSR weights:
.\scripts\prepare-ai-runtime.ps1 -InstallTripoSR

# Optional: download gated primary Stable Fast 3D weights after accepting the Stability AI Community License on Hugging Face
# (token is used once in RAM and never written to disk; you can also install via the in-app Model Setup panel):
.\scripts\prepare-ai-runtime.ps1 -HfToken "hf_..."
```

### Local Image-to-3D REST endpoints

| Method | Path | Notes |
|--------|------|--------|
| GET | `/api/image3d/status` | GPU/VRAM report, runtime check, and model readiness |
| POST | `/api/image3d/models/install` | Authorized HF download (ephemeral RAM token) or offline folder import |
| POST | `/api/image3d/generate` | Enqueue async 3D reconstruction from base64 photo or product URL |
| POST | `/api/image3d/generate/upload` | Multipart photo upload variant |
| GET | `/api/image3d/jobs/{id}` | Poll stage, progress, metadata, and normalized preview definition |
| POST | `/api/image3d/jobs/{id}/cancel` | Cancel queued or running job |
| POST | `/api/image3d/jobs/{id}/approve` | Normalize/rescale & persist into the Furniture Library |
| GET | `/api/assets/{*key}` | Serve validated `.glb` / `.png` / `metadata.json` from `AssetStore` |

MVP phases **1–8 are complete**. Post-MVP: auth SaaS, real S3, PDF floor plans, multi-user collab, production deploy — see [`docs/PLAN.md`](docs/PLAN.md).

## Troubleshooting

| Symptom | Fix |
|---------|-----|
| `LNK1104: msvcrt.lib` (Windows) | Use `.\scripts\cargo-vs.ps1 -- …` or VS 2022 Build Tools x64 Native Tools |
| Server AI returns mock / 503 | Set `OPENAI_API_KEY` in `.env`, or keep mock; `AI_PROVIDER=disabled` for hard 503s |
| Import / AI “unreachable” | Start `cargo run -p server`; check left-panel API URL (`http://127.0.0.1:8080`) |
| Product URL empty / needs manual | Page blocked (CAPTCHA/auth) or sparse HTML — fill manual fields and Place |
| WASM AI / file dialogs limited | Use native `cargo run -p web` for full AI/URL/file workflows |
| Postgres connection errors | Optional — omit `DATABASE_URL` for in-memory projects, or `docker compose up -d` |
| First WASM build very slow | Expected for Bevy; keep `data-wasm-opt="0"` while iterating |
