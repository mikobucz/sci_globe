# Benchmarks & Regression Tracking

This directory stores performance baselines and historical runs for `sci_globe`.

## Commands

```bash
# Run benchmark suite and compare against baseline.json
node tests/bench.mjs

# Record a new run into benchmarks/history.jsonl
node tests/bench.mjs --record

# Update baseline.json (after verifying an intentional optimization)
node tests/bench.mjs --save

# Fail with exit code 1 if any metric regresses by more than 15% (or custom N%)
node tests/bench.mjs --fail-on-regression 15

# Emit machine-readable JSON
node tests/bench.mjs --json
```

## Native Rust Sub-Step Profiler

For per-subsystem timings (Centroids/Anchors, Nebula Repulsion, Citation Springs, Riemann Integration, SpatialGrid3D Rebuild, PBD/XPBD Collisions):

```bash
cargo build --release --bin sci_globe-cli
./target/release/sci_globe-cli --preset pure --only-connected --sample 5000 --steps 100
```

## Files

- `baseline.json` — pinned reference snapshot used for delta (`vs baseline`) comparisons.
- `history.jsonl` — append-only log of benchmark runs (`--record`).
