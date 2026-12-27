#!/usr/bin/env node
// Single-command verification runner for sci_globe (Rust + optional WASM rebuild + JS tests).
// Usage:
//   node scripts/check.mjs          # Run Rust tests + all JS unit/E2E/parity tests
//   node scripts/check.mjs --wasm   # Rebuild WASM into public/pkg first, then run all tests
//   node scripts/check.mjs --full   # Also run cargo clippy and benchmark regression check

import { spawnSync } from 'node:child_process';
import { existsSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const rebuildWasm = process.argv.includes('--wasm');
const runFull = process.argv.includes('--full');

function run(cmd, args, label) {
  console.log(`\n==> ${label}`);
  const res = spawnSync(cmd, args, { cwd: root, stdio: 'inherit' });
  if (res.status !== 0) {
    console.error(`FAILED: ${label} (exit ${res.status})`);
    process.exit(res.status ?? 1);
  }
}

function checkWasmFreshness() {
  const wasmPath = path.join(root, 'public/pkg/sci_globe_bg.wasm');
  if (!existsSync(wasmPath)) {
    console.warn('\nWARNING: public/pkg/sci_globe_bg.wasm not found. Run: node scripts/check.mjs --wasm');
    return;
  }
  const wasmMtime = statSync(wasmPath).mtimeMs;
  const wasmSources = ['src/lib.rs', 'src/engine.rs', 'src/physics_3d.rs', 'src/pbd.rs', 'src/spatial_grid.rs'];
  const newer = wasmSources.filter((rel) => {
    const full = path.join(root, rel);
    return existsSync(full) && statSync(full).mtimeMs > wasmMtime + 2000;
  });
  if (newer.length > 0) {
    console.warn(
      `\nWARNING: public/pkg/sci_globe_bg.wasm is older than: ${newer.join(', ')}.\n` +
        'Run `node scripts/check.mjs --wasm` so WASM E2E tests test your latest Rust changes.'
    );
  }
}

if (rebuildWasm) {
  run('cargo', ['build', '--target', 'wasm32-unknown-unknown', '--release', '--lib'], 'Build WASM (release)');
  run(
    'wasm-bindgen',
    ['--target', 'web', '--out-dir', 'public/pkg', 'target/wasm32-unknown-unknown/release/sci_globe.wasm'],
    'Generate wasm-bindgen bindings (public/pkg)'
  );
} else {
  checkWasmFreshness();
}

run('cargo', ['test', '--release'], 'Rust unit & convergence tests');
run(
  'node',
  [
    '--test',
    'tests/param_parity_test.mjs',
    'tests/renderer_test.mjs',
    'tests/worker_bridge_test.mjs',
    'tests/wasm_e2e_test.mjs',
  ],
  'JS unit, parity & WASM E2E tests'
);

if (runFull) {
  run('cargo', ['clippy', '--all-targets', '--', '-D', 'warnings'], 'Cargo clippy');
  run('node', ['tests/bench.mjs', '--fail-on-regression', '15'], 'Benchmark regression check (15%)');
}

console.log('\nALL CHECKS PASSED.');
