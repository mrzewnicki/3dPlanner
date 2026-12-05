# Interior Designer — Implementation Plan

## Status

**Phase 1 (Foundation) — ✅ complete.**  
**Phase 2 (Apartment Geometry) — ✅ complete** (in-memory room editing; persistence deferred).  
**Phase 3 (Furniture Generator) — ✅ complete** (procedural catalog + place/edit instances).  
**Phase 4 (Editor UX) — ✅ complete** (picking, snap, collision warnings, undo/redo, 2D/3D).  
**Phase 5 (Persistence) — ✅ complete** (versioned JSON, local + REST/SQLx, asset trait).  
**Phase 6 (AI Integration) — ✅ complete** (AiProvider, mock/OpenAI, async jobs, editor panels).  
**Phase 7 (Product URL Import) — ✅ complete** (SSRF-safe fetch, JSON-LD/OG extract, UI).  
**Phase 8 (Polish & Optimization) — ✅ complete** (MVP final).  
Post-MVP backlog listed under Phase 8.

## Initial repository inspection

- Path: `J:\CogiTech\3dPlanner`
- State: **empty** (no source, no `Cargo.toml`, no `cursor.manifest` / `.manifest`)
- Action: initialized the Rust workspace from scratch at the repo root

## Verified dependency versions (crates.io + bevy_egui support table)

| Crate        | Version  | Rationale |
|--------------|----------|-----------|
| **bevy**     | **0.20.1** | Current stable Bevy; matches bevy_egui 0.43 support row |
| **bevy_egui**| **0.43.1** | Official pair for Bevy 0.20 ([support table](https://github.com/vladbat00/bevy_egui)); 0.43.1 includes Wasm egui shader fix |
| **glam**     | **0.30**   | Same major as Bevy 0.20 (avoids math-type mismatches in domain crates) |
| **axum**     | **0.8.9**  | Current Axum line for async HTTP |
| **tokio**    | **1.54**   | Runtime for Axum / SQLx |
| **tower-http** | **0.6**  | Compatible with Axum 0.8 middleware (cors, trace) |
| **sqlx**     | **0.9.1**  | Async Postgres toolkit; migrate feature ready for Phase 2 |
| **serde / uuid / chrono / thiserror / tracing / dotenvy** | current 1.x / 0.x as locked in workspace | Standard shared stack |

**Compatibility decision:** Lock **Bevy 0.20.x + bevy_egui 0.43.x**. Do not mix Bevy 0.19 with egui 0.43 (or Bevy 0.20 with egui ≤0.42).

**MSRV:** Rust **1.97.1+** (Bevy 0.20.1 declares `rust-version = "1.97.1"`; local toolchain verified: stable 1.100.1).

## Coordinate / units convention

- Y-up, XZ floor plane, floor at **Y = 0**
- **1 unit = 1 meter**
- Encoded in `domain::units` (`COORDINATE_SYSTEM`, `METERS_PER_UNIT`)

## Workspace layout

```
.
├── Cargo.toml              # workspace
├── apps/web                # Bevy native + WASM frontend
├── apps/server             # Axum backend
├── crates/
│   ├── domain              # Bevy-free models (Project, Room, IDs, units)
│   ├── shared              # DTOs / health types
│   ├── geometry            # Pure math (no UI)
│   ├── furniture           # catalog + procedural generator + instances
│   ├── floorplan           # room → mesh builders
│   ├── scene               # Bevy-free scene model stubs
│   ├── editor              # selection, snap, view mode, undo/redo commands
│   ├── collision           # soft collision warnings + snap / floor ray helpers
│   ├── ai                  # provider traits only
│   ├── storage             # repository traits + in-memory stub
│   ├── persistence         # SQLx connect helpers
│   └── print               # Bevy-free PDF plan export (vector + capture embed)
├── assets/
├── migrations/             # SQL placeholders for Phase 2
├── docker-compose.yml      # PostgreSQL 16
├── .env.example
└── docs/PLAN.md
```

### Dependency rules (enforced)

- `domain` → no Bevy
- `geometry` → no UI
- Shared domain between web & server via `domain` / `shared`
- No circular crate deps
- External systems behind traits (`storage`, `ai`)
- Secrets only via env (never in WASM)

## Phase roadmap

### Phase 1 — Foundation ✅

- Workspace + crate skeletons
- Bevy 3D viewport (floor, lights, orbit/zoom camera)
- bevy_egui app shell (panels + empty states)
- Axum server: config, tracing, `/health`
- docker-compose Postgres, `.env.example`, README
- WASM toolchain docs / Trunk bootstrap

**Validated locally (2026-12-04):**

- `cargo fmt --all`
- `cargo check --workspace` / `cargo test --workspace` / `cargo build -p server` / `cargo build -p web`
- `cargo check -p web --target wasm32-unknown-unknown` ✅
- Server: `GET /health` → `{"status":"ok",...}`
- Native web: Bevy window created (Vulkan / RX 7800 XT), egui bindless render path OK

### Phase 2 — Apartment geometry ✅

- Domain `Room` with dimensions, wall thickness, doors/windows (`Opening`)
- Bevy-free procedural floor + per-wall meshes in `geometry` / `floorplan`
- egui: create room, select, edit W/D/H, add/remove openings; 3D sync
- Camera: orbit, pan (MMB / Shift+RMB), zoom, reset (R/Home), top-down (T)
- **Deferred:** SQLx migrations + REST project/room CRUD (still placeholder SQL)

**Validated:** `cargo fmt` / `check --workspace` / `test --workspace` / `build -p web -p server`

### Phase 3 — Furniture generator ✅

- `FurnitureDefinition` (id, name, category, dimensions, geometry spec, materials, complexity)
- `GeometrySpec`: Primitive / Composite / ImportedModel (stub)
- Deterministic `FurnitureGenerator` — bbox matches dimensions (meters), feet on Y=0
- Library: sofa, armchair, bed single/double, dining/coffee table, desk, wardrobe, cabinet, bookshelf, TV stand, dining/office chair
- Place from catalog; move / rotate / duplicate / delete; remesh only on dimension changes
- **Not in Phase 3:** drag gizmos, snap/grid, Level 3 / image-to-3D

**Validated:** `cargo fmt` / `check --workspace` / `test --workspace` / `build -p web -p server`

### Phase 4 — Editor UX ✅

- Mouse picking + multi-select (Shift), Escape deselect, viewport drag on XZ
- Selection highlight (emissive) + floor/height gizmos + yaw arrow
- Configurable grid snap + optional wall snap (`collision` / `editor::SnapSettings`)
- Soft collision warnings: outside room, wall intersect, furniture overlap, door block
- Undo/redo command history (place/delete/move/rotate/resize/room dims/openings)
- 2D top-down ↔ 3D perspective view switch (toolbar + V / 2 / 3)
- Property panels kept wired; Q/E rotate shortcuts

**Validated:** `cargo fmt` / `check --workspace` / `test --workspace` / `build -p web -p server`

**Deferred from Phase 4:** hard constraints / walkability polish, furniture-to-furniture alignment snap (Phase 6)

### Phase 5 — Persistence ✅

- Versioned Bevy-free `ProjectDocument` (`scene`, `format_version = 1`): metadata, rooms/openings, furniture instances + definitions, scene config, asset refs
- Validation on load/save; no GPU/runtime handles in JSON
- Local Save/Load (+ autosave to `projects/autosave.json`); native file dialogs via `rfd`
- REST: `GET/POST /api/projects`, `GET/PUT/DELETE /api/projects/{id}`
- PostgreSQL via SQLx + `migrations/001_init.sql` when `DATABASE_URL` is set; **in-memory store** if DB missing/unreachable
- `AssetStore` trait + `LocalFilesystemAssetStore` (`ASSET_ROOT`); `S3AssetStoreStub` for later

**Validated:** `cargo fmt` / `check --workspace` / `test --workspace` / `build -p web -p server`

### Phase 6 — AI Integration ✅

- `AiProvider` trait: floor-plan analysis + furniture analysis (+ geometry recipe helper)
- **OpenAI** via reqwest on the server (`ai` feature `openai`); keys never in WASM
- Structured JSON → Rust validation → domain `Room` / `FurnitureDefinition` (then `FurnitureGenerator`)
- Separate prompts: floor plan / furniture / geometry (`crates/ai/src/prompts.rs`)
- Async `JobStore` + status polling (HTTP returns immediately)
- `MockAiProvider` for tests/dev; `AI_PROVIDER=disabled` returns clear errors
- No key → mock (labeled) or disabled; manual editing + manual furniture form always work
- Floor plan: PNG/JPG upload → analyze → apply rooms (PDF deferred)
- Furniture photo → definition; manual category/dimensions fallback
- Editor left panel: Check AI / Upload / Analyze / Apply / Analyze photo / Manual

**API:** `GET /api/ai/status`, `POST /api/projects/{id}/floor-plans`, `POST /api/floor-plans/{id}/analyze`, `GET /api/floor-plans/{id}/status`, `POST /api/floor-plans/{id}/apply`, `POST /api/furniture/analyze`, `POST /api/furniture/analyze/manual`, `GET /api/furniture/library`, `GET /api/jobs/{id}`

**Validated:** `cargo fmt` / `check --workspace` / `test --workspace` / `build -p web -p server`

**Deferred from Phase 6:** walkability hard blocks / furniture alignment, PDF floor plans

### Phase 7 — Product URL Import ✅

- Paste product URL → SSRF-safe fetch (`crates/product`)
- Extraction priority: Schema.org/JSON-LD → Open Graph → HTML hints
- Does **not** bypass CAPTCHA/auth/paywalls; blocks private/link-local/metadata IPs; timeouts + size limits; https/http only
- `FurnitureDefinition` keeps `product_url`, `brand`, `description`, `image_urls`
- `POST /api/furniture/from-url` → `{ product, definition }` for review
- Editor: URL field → Import → prefill manual review → Place via existing generator
- Fixture HTML tests for JSON-LD/OG (no live store hits in CI)

**Validated:** `cargo fmt` / `check --workspace` / `test --workspace` / `build -p web -p server`

### Phase 8 — Polish & Optimization ✅ (MVP)

- Lighting + wall cutaway (south wall hidden in 3D), clearer selection gizmos
- Shared furniture materials by `def_id`; geometry epoch skips remesh; higher catalog detail
- Furniture edge-align snap + existing grid/wall snap
- UI empty / loading / error states for AI, URL import, save/load
- Docs: end-to-end workflow, troubleshooting, Windows/Linux, WASM check notes

**Validated:** `cargo fmt` / `check --workspace` / `test --workspace` / `build -p web -p server` · `cargo check -p web --target wasm32-unknown-unknown`

### PDF plan export (post-MVP)

Workflow tab **Export** (after Journey): A3/A4 landscape PDF via `crates/print` (`pdf-writer`, WASM-safe).

- **Vector plan** — rooms, openings, dimensions (cm), names, scale bar, optional furniture footprints
- **Blueprint capture** — temporary TopDown2D + blueprint + viewport crop → PNG embedded in PDF
- Download: native `rfd` / WASM `Blob` + `<a download>`

**Validate:** `cargo test -p print` · `cargo check -p web` · `cargo check -p web --target wasm32-unknown-unknown`

### Post-MVP backlog (not in Phase 8)

- Full auth / multi-tenant SaaS
- Real S3 (or cloud) asset backend beyond the `AssetStore` stub
- PDF floor-plan ingest (import); **export** is available via workflow tab Export (`crates/print` + apps/web)
- Multi-user collaboration
- AI-assisted fill-in on retrieved product HTML (optional)
- Hard collision blocks / walkability
- Production deploy, observability dashboards, WASM fetch for AI/URL from browser

## Final status (Phases 1–8)

| Phase | Focus | Status |
|-------|--------|--------|
| 1 | Foundation (Bevy WASM + Axum workspace) | ✅ |
| 2 | Apartment geometry | ✅ |
| 3 | Furniture generator | ✅ |
| 4 | Editor UX | ✅ |
| 5 | Persistence | ✅ |
| 6 | AI integration | ✅ |
| 7 | Product URL import | ✅ |
| 8 | Polish / optimization (MVP) | ✅ |

## WASM notes

- Target: `wasm32-unknown-unknown`
- Preferred bundler: **Trunk** (`apps/web/Trunk.toml` + `apps/web/web/index.html`)
- Verify: `cargo check -p web --target wasm32-unknown-unknown` (use `scripts/cargo-vs.ps1` on Windows MSVC)
- Alternative: `cargo build -p web --target wasm32-unknown-unknown` then `wasm-bindgen`
- First Wasm build is slow (Bevy); use `data-wasm-opt="0"` during development
- Native editor remains the full-featured path for AI / URL import / file dialogs; WASM is the browser viewport + local editing

## Windows MSVC note

On this machine, `link.exe` from VS 18 Enterprise lacked a normal `lib\x64\msvcrt.lib` (only `onecore`). Building through **VS 2022 BuildTools** `VsDevCmd.bat` (see `scripts/cargo-vs.ps1`) resolves `LNK1104`.
