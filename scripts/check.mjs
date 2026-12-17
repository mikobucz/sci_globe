#!/usr/bin/env node
// Single-command verification runner for sci_globe (Rust + optional WASM rebuild + JS tests).
// Usage:
//   node scripts/check.mjs          # Run Rust tests + all JS unit/E2E tests
//   node scripts/check.mjs --wasm   # Rebuild WASM into public/pkg first, then run all tests

import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const rebuildWasm = process.argv.includes('--wasm');

function run(cmd, args, label) {
  console.log(`\n==> ${label}`);
  const res = spawnSync(cmd, args, { cwd: root, stdio: 'inherit' });
  if (res.status !== 0) {
    console.error(`FAILED: ${label} (exit ${res.status})`);
    process.exit(res.status ?? 1);
  }
}

if (rebuildWasm) {
  run('cargo', ['build', '--target', 'wasm32-unknown-unknown', '--release', '--lib'], 'Build WASM (release)');
  run(
    'wasm-bindgen',
    ['--target', 'web', '--out-dir', 'public/pkg', 'target/wasm32-unknown-unknown/release/sci_globe.wasm'],
    'Generate wasm-bindgen bindings (public/pkg)'
  );
}

run('cargo', ['test', '--release'], 'Rust unit & convergence tests');
run('node', ['--test', 'tests/renderer_test.mjs', 'tests/worker_bridge_test.mjs', 'tests/wasm_e2e_test.mjs'], 'JS unit & WASM E2E tests');

console.log('\nALL CHECKS PASSED.');
