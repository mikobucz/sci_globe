# sci_globe — Agent Guide

3D spherical (S²) force-directed citation graph engine in **Rust + WebAssembly** with a zero-copy **Vanilla JS Canvas** frontend and a native **CLI diagnostics lab** (`sci_globe-cli`).

## Context Hygiene (DO NOT READ / GREP)
- `public/global_data.json` (~9 MB), `public/live_data.json` (~1 MB) & `public/global_50k.json` (~50.8 MB, gitignored/local-only): huge paper datasets; inspect schema via `src/diagnostics/data.rs` instead.
- `data/global_dataset_50k.json` (~77 MB, gitignored/local-only): offline dataset cache.
- `public/generated/*.json`, `public/generated/*.bin`: saved 3D coordinate snapshots and binary standalone packs (e.g. `pack_45695_809186.bin`).
- `public/pkg/`: **generated** `wasm-bindgen` output — never edit manually.
- `benchmarks/history.jsonl`: append-only benchmark log.
- `target/`, `assets/`, `Cargo.lock`, `__pycache__/`: build artifacts, caches & binary assets.

## Architecture Map

### Rust Core (`src/`)
- `src/lib.rs` — `WasmUniverse` (`#[wasm_bindgen]`) bridge & zero-copy linear memory pointers (`sx_ptr`, `sy_ptr`, `sz_ptr`, `r_ptr`).
- `src/engine.rs` — `SimParams`, `Mulberry32` PRNG, SoA `Universe` state (`load_graph`, `recalc_radii`, `scramble`, `freeze`, `step`).
- `src/physics_3d.rs` — **Single source of truth** for S² Riemann tangent dynamics: anchors, dynamic field cohesion, O(N) field-density nebula repulsion, geodesic Hooke citation springs, velocity projection/clamping. Exposes `step_3d` (WASM/fast) and `step_3d_timed` (native profiler).
- `src/pbd.rs` — O(N) adaptive 3D voxel XPBD circle packing with hub-splitting & two-phase ghost annealing (`resolve_collisions_3d` / `resolve_collisions_3d_timed`).
- `src/spatial_grid.rs` — Allocation-free flat linked-list `SpatialGrid3D` + field-density accumulator.
- `src/main.rs` — `sci_globe-cli` thin entry point orchestrating `src/cli/`.
- `src/cli/` — modular CLI helpers (`args.rs` flag parsing, `targets.rs` `targets.json` evaluation, `report.rs` formatting/JSON dump/`--save-map`/`--save-pack`).
- `src/diagnostics/` *(native-only, excluded from `.wasm`)*:
  - `mod.rs` — public re-exports & convergence/SO(3) tests.
  - `data.rs` — dataset JSON structs, deterministic sampling, preset loading (`public/presets.json`).
  - `profiler.rs` — `StepProfile` + `run_profiled_simulation` (delegates directly to `physics_3d::step_3d_timed`).
  - `layout.rs` — k-NN field purity, trapped-node detection, overlap audit.
  - `islands.rs` — 3D spatial island detection, purity, TF-IDF keywords.

### Frontend (`public/js/`)
- `params.js` — **Single source of truth** for `MAX_BROWSER_PAPERS` (10000), `PARAM_KEYS`, `DEFAULT_PARAMS`, `recommendedGlobeRadius`, and `escapeHtml`.
- `snapshot_io.js` — `mulberry32` PRNG, `parseSnapshotPayload` (JSON snapshots), and `parseBinaryPositions` (SGLB v1 binary packs).
- `wasm_loader.js` — `SimBridge`: manages Web Worker (or main-thread WASM fallback), ping-pong `Float32Array` transfers, dataset subsetting, and `loadStandalonePack`.
- `sim_worker.js` — Dedicated Web Worker hosting `WasmUniverse`.
- `renderer.js` — `AtlasRenderer`: O(N) counting-sort depth rendering on 2D Canvas + `projectSphere`/`unprojectScreenToSphere`.
- `ui.js` — App boot, `state`, `mainLoop`, camera/mouse/touch events, node picking/inspector, discipline legend.
- `ui_sidebar.js` — Sidebar sliders, paper/coordinate search, custom preset CRUD.
- `ui_saved_maps.js` — Saved maps drawer, snapshot export/import/instant load.

### Tooling & Tests
- `targets.json` — Default quality thresholds used by `sci_globe-cli --check` (purity, geodesic distance, trapping, islands, bridges, overlap, step time).
- `benchmarks/` — Performance regression baseline (`baseline.json`), append-only run log (`history.jsonl`), and usage guide (`benchmarks/README.md`).
- `serve.py` — Local dev server bound to `127.0.0.1:3000` by default (override with `HOST`) with `/api/presets` and `/api/generated_maps`.
- `.github/workflows/ci.yml` — Runs `cargo test --release` and all Node JS/WASM test suites on push/PR to `main`.
- `scripts/check.mjs` — Single-command test runner (Rust + all JS tests + param parity + WASM staleness check; pass `--wasm` to rebuild WASM first, `--full` to also run `cargo clippy` and `bench.mjs --fail-on-regression 15`).
- `scripts/prepare_*.py`, `scripts/build_*.py` — Offline OpenAlex dataset preparation scripts.
- `tests/param_parity_test.mjs`, `tests/renderer_test.mjs`, `tests/worker_bridge_test.mjs`, `tests/wasm_e2e_test.mjs`, `tests/bench.mjs` — Node built-in test runner suites & benchmark.

## Commands

```bash
# Run ALL Rust + JS tests in one shot (~1s)
node scripts/check.mjs

# Rebuild WASM + run ALL tests (use whenever src/ changes)
node scripts/check.mjs --wasm

# Manual WASM rebuild (wasm-pack is NOT required; uses cargo + wasm-bindgen)
cargo build --target wasm32-unknown-unknown --release --lib
wasm-bindgen --target web --out-dir public/pkg target/wasm32-unknown-unknown/release/sci_globe.wasm

# Build & run headless CLI lab
cargo build --release --bin sci_globe-cli
./target/release/sci_globe-cli --preset pure --only-connected --steps 500 --islands

# Start local dev server
python serve.py
```

## Invariants & Gotchas
1. **Physics parity**: Never duplicate physics loops in `diagnostics/` — always call `physics_3d::step_3d_timed`. Note that `physics_3d.rs` and `pbd.rs` reuse `thread_local!` scratch buffers (`INV_MASS_DEG_SCRATCH`, `PbdScratch`).
2. **Adding a simulation parameter**: Update `SimParams` (`src/engine.rs`), `WasmUniverse::set_param` (`src/lib.rs`), `PARAM_KEYS` & `DEFAULT_PARAMS` (`public/js/params.js`), `SLIDER_PAIRS` & `SNAPSHOT_KEYS` (`public/js/ui_sidebar.js`), `SavedPresetSnapshot` (`src/diagnostics/data.rs`), and `src/cli/args.rs` / `SerializableSimParams` (`src/cli/report.rs`). Enforced for JS/Rust/WASM key parity by `tests/param_parity_test.mjs`.
3. **WASM rebuild**: Whenever you change `src/*.rs` (excluding `diagnostics/`, `cli/`, and `main.rs`), run `node scripts/check.mjs --wasm` so `public/pkg/` and `tests/wasm_e2e_test.mjs` stay in sync. `scripts/check.mjs` warns if `public/pkg/sci_globe_bg.wasm` looks older than `src/*.rs`.
4. **No bundler**: `public/js/*.js` uses native ES modules directly in the browser — keep relative `./` imports with `.js` extensions.
5. **Known default difference**: `SimParams::default()` in `src/engine.rs` uses `ghost_annealing: 0.35`, while `DEFAULT_PARAMS` in `public/js/params.js` and `public/index.html` use `0.1`.
