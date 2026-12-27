<p align="center">
  <img src="assets/banner_mono.png" alt="sci_globe" width="100%" />
</p>

**sci_globe** is my attempt at trying to create a "knowledge globe" where the layout emerges from connections between papers using a bottom-up approach".
Right now im still developing the project.

# sci_globe CLI Cheatsheet

## 1. Build & Dev Server

```bash
# Compile the CLI binary (release mode for full performance)
cargo build --release --bin sci_globe-cli

# Rebuild the WebAssembly engine & run all Rust + JS tests
node scripts/check.mjs --wasm

# Manual WASM rebuild (uses cargo + wasm-bindgen directly, no wasm-pack needed)
cargo build --target wasm32-unknown-unknown --release --lib
wasm-bindgen --target web --out-dir public/pkg target/wasm32-unknown-unknown/release/sci_globe.wasm

# Start the local dev server on 127.0.0.1:3000 with preset & snapshot sync
# (set HOST=0.0.0.0 only if you need LAN access)
python3 serve.py

# Run all Rust + JS tests without rebuilding WASM
node scripts/check.mjs
```

## 2. Browser Presets

```bash
# List all saved presets from public/presets.json and built-in presets
./target/release/sci_globe-cli --list-presets

# Run diagnostics on a saved preset (connected papers only)
./target/release/sci_globe-cli --preset "test 3" --only-connected --seed 42
```

## 3. Island & Archipelago Cartography (`--islands`)

```bash
# Detect and analyze all islands (default >= 4 nodes) for a preset
./target/release/sci_globe-cli --preset "test 3" --only-connected --seed 42 --islands

# Show only larger continents/islands (e.g. minimum 15 nodes per island, cap output to 10)
./target/release/sci_globe-cli --preset "test 3" --only-connected --seed 42 --islands --min-island 15 --max-islands 10

# Analyze a saved snapshot without re-running the simulation + PASS/FAIL check
./target/release/sci_globe-cli --load-map public/generated/map_4000_42.json --islands --min-island 10 --max-islands 5 --check

# Evaluate a 50k preset against targets.json and dump full JSON (config + report + islands + check)
./target/release/sci_globe-cli --dataset 50k --sample 50000 --preset "50k: wyspy" --steps 1000 --islands --min-island 50 --max-islands 15 --check --dump-json report_50k.json

# Show even the smallest micro-islands (3 nodes and up)
./target/release/sci_globe-cli --preset "test 3" --only-connected --seed 42 --islands --min-island 3
```

## 4. Experiments & Parameter Overrides

You can load any `--preset` and override individual parameters from the command line:

```bash
# Preset "test 3" with stronger link attraction and leaf degree normalization
./target/release/sci_globe-cli --preset "test 3" --only-connected --link-str 1.2 --deg-norm 0.85 --islands

# Pure bottom-up simulation from scratch (no anchors, no cohesion) for 1000 steps
./target/release/sci_globe-cli --preset pure --only-connected --steps 1000 --islands

# Inspect 10 random papers and their nearest neighbors on the 3D sphere
./target/release/sci_globe-cli --preset "test (goat preset)" --only-connected --inspect 10

# Run a simulation and save its final 3D snapshot for instant loading in the UI
./target/release/sci_globe-cli --preset "test 4" --sample 4000 --dataset-seed 1337 --seed 42 --save-map "Global 4k (test 4)"

# Export the full diagnostic report and CPU profiler breakdown to JSON
./target/release/sci_globe-cli --preset "test 3" --only-connected --dump-json report.json
```

## 5. All `sci_globe-cli` Flags

| Flag | Description |
| :--- | :--- |
| `--preset <NAME>` | Loads a preset from `public/presets.json` (or built-in: `anchors`, `pure`, `cohesion`, `nebula`, `gravity`, `tight`) |
| `--list-presets` | Lists available presets and exits |
| `--list-maps` | Lists saved maps from `public/generated_maps.json` and exits |
| `--save-map <NAME>` | Saves the final globe coordinates (`public/generated/<id>.json`) and entry in `public/generated_maps.json` |
| `--load-map <PATH>` | Loads a saved snapshot (`public/generated/*.json`) and runs diagnostics without re-simulating |
| `--dataset <NAME>` | Selects dataset: `global`, `math`, or `50k` (`global50k`) |
| `--sample <N>` | Number of papers to sample from the dataset (default `1000`) |
| `--dataset-seed <N>` | Deterministic seed for dataset sampling (default `1337`) |
| `--islands` | Runs the island cartographer (3D spatial clusters, purity, TF-IDF keywords, cross-field bridges) |
| `--min-island <N>` | Minimum island size to display in the report (default `4`) |
| `--max-islands <N>` | Maximum number of islands to print in section `[6]` (default `20`) |
| `--check [PATH]` | Evaluates metrics against `targets.json` (or custom path), prints `PASS`/`FAIL`, exits `1` on failure |
| `--only-connected` | Filters the graph to papers with at least one citation (`deg > 0`) |
| `--all-nodes` | Includes isolated papers with zero citations (`deg == 0`) |
| `--steps <N>` | Number of simulation steps before measuring |
| `--seed <N>` | RNG seed for a reproducible initial layout (e.g. `--seed 42`) |
| `--inspect <N>` | Number of individual nodes for detailed neighbor inspection (default `4`) |
| `--anchor <F>` | Overrides discipline anchor strength (`anchor_strength`) |
| `--cohesion <F>` | Overrides same-discipline cohesion (`subfield_cohesion`) |
| `--nebula <F>` | Overrides cross-discipline repulsion (`nebula_repulsion`) |
| `--nebula-cut <F>` | Overrides nebula repulsion cutoff (`nebula_cutoff`) |
| `--link-str <F>` / `--spring <F>` | Overrides citation spring attraction (`spring_stiffness`) |
| `--deg-norm <F>` | Overrides leaf degree normalization (`degree_norm`) |
| `--bridge <F>` | Overrides cross-field bridge multiplier (`bridge_mult`) |
| `--scale <F>` | Overrides node radius scale (`radius_scale`) |
| `--ghost <F>` | Overrides two-phase ghost annealing (`ghost_annealing`) |
| `--margin <F>` | Overrides PBD collision margin (`collision_margin`) |
| `--globe-radius <F>` | Overrides sphere radius in px (clamped `300..5000`) |
| `--dump-json <FILE>` | Writes full JSON report (`config`, `report`, `islands`, `check`) |

