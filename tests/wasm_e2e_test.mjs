import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

import { initSync, WasmUniverse } from '../public/pkg/sci_globe.js';
import { SimBridge } from '../public/js/wasm_loader.js';
import { DEFAULT_PARAMS } from '../public/js/params.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, '..');
const WASM_PATH = path.join(ROOT_DIR, 'public/pkg/sci_globe_bg.wasm');
const DATA_PATH = path.join(ROOT_DIR, 'public/global_data.json');

const wasm = initSync({ module: readFileSync(WASM_PATH) });
const rawData = JSON.parse(readFileSync(DATA_PATH, 'utf8'));

function createBridgeWithSubset(universe) {
  const bridge = new SimBridge();
  bridge.wasm = wasm;
  bridge.universe = universe;
  bridge.fullRawData = rawData;
  bridge.zones = rawData.zones || [];
  bridge.allAvailableNodes = rawData.nodes || [];
  bridge.allAvailableEdges = rawData.edges || [];
  bridge.rebuildSubset({
    ...DEFAULT_PARAMS,
    sampleCount: 1000,
    datasetSeed: 42,
    onlyConnected: true,
  });
  return bridge;
}

test('WASM E2E: 3D Globe mode simulates real connected subset on unit sphere and cools', () => {
  const universe = new WasmUniverse();
  try {
    const bridge = createBridgeWithSubset(universe);
    const n = bridge.nodes.length;
    assert.ok(n >= 500, `expected substantial connected subset, got ${n}`);
    assert.ok(bridge.edges.length > 0, 'expected non-empty edges in connected subset');
    assert.equal(universe.node_count(), n);

    let temp = universe.temperature();
    for (let i = 0; i < 5; i++) {
      temp = universe.step(10);
    }

    assert.ok(Number.isFinite(temp), `expected finite temperature, got ${temp}`);
    assert.ok(temp < 1.0, `expected temperature to cool below 1.0, got ${temp}`);

    const { sx, sy, sz, r } = bridge.getViews();
    for (let i = 0; i < n; i++) {
      assert.ok(Number.isFinite(sx[i]) && !Number.isNaN(sx[i]), `sx[${i}] invalid: ${sx[i]}`);
      assert.ok(Number.isFinite(sy[i]) && !Number.isNaN(sy[i]), `sy[${i}] invalid: ${sy[i]}`);
      assert.ok(Number.isFinite(sz[i]) && !Number.isNaN(sz[i]), `sz[${i}] invalid: ${sz[i]}`);
      assert.ok(Number.isFinite(r[i]) && r[i] > 0, `r[${i}] invalid: ${r[i]}`);

      const norm = Math.hypot(sx[i], sy[i], sz[i]);
      assert.ok(Math.abs(norm - 1.0) < 1e-4, `node ${i} not on unit sphere: norm=${norm}`);
    }
  } finally {
    universe.free();
  }
});

test('WASM E2E: scramble, reheat, freeze, drag, and applyPositions controls', () => {
  const universe = new WasmUniverse();
  try {
    const bridge = createBridgeWithSubset(universe);
    const n = bridge.nodes.length;
    universe.step(10);

    // scramble(123)
    universe.scramble(123);
    let views = bridge.getViews();
    for (let i = 0; i < n; i++) {
      const norm = Math.hypot(views.sx[i], views.sy[i], views.sz[i]);
      assert.ok(Math.abs(norm - 1.0) < 1e-4, `scrambled node ${i} off S^2: ${norm}`);
    }

    // Cool then reheat() -> temperature() === 1.0
    universe.step(10);
    assert.ok(universe.temperature() < 1.0);
    universe.reheat();
    assert.equal(universe.temperature(), 1.0);

    // freeze() -> positions stay identical across step(5)
    universe.freeze();
    views = bridge.getViews();
    const sxBefore = new Float32Array(views.sx);
    const syBefore = new Float32Array(views.sy);
    const szBefore = new Float32Array(views.sz);

    universe.step(5);
    views = bridge.getViews();
    for (let i = 0; i < n; i++) {
      assert.equal(views.sx[i], sxBefore[i], `sx[${i}] moved while frozen`);
      assert.equal(views.sy[i], syBefore[i], `sy[${i}] moved while frozen`);
      assert.equal(views.sz[i], szBefore[i], `sz[${i}] moved while frozen`);
    }

    // set_dragged_node + move_node_3d -> updates dragged node and keeps it on S^2
    universe.set_dragged_node(0);
    universe.move_node_3d(0, 2.0, -1.0, 0.5);
    views = bridge.getViews();
    const invLen = 1.0 / Math.hypot(2.0, -1.0, 0.5);
    assert.ok(Math.abs(views.sx[0] - 2.0 * invLen) < 1e-5);
    assert.ok(Math.abs(views.sy[0] - -1.0 * invLen) < 1e-5);
    assert.ok(Math.abs(views.sz[0] - 0.5 * invLen) < 1e-5);
    assert.ok(Math.abs(Math.hypot(views.sx[0], views.sy[0], views.sz[0]) - 1.0) < 1e-4);
    universe.set_dragged_node(-1);

    // applyPositions via SimBridge -> moves specified nodes to target coordinates
    bridge.applyPositions([
      [1, 0, 1, 0],
      { idx: 2, sx: 0, sy: 0, sz: 1 },
    ]);

    views = bridge.getViews();
    assert.ok(Math.abs(views.sx[1] - 0) < 1e-5);
    assert.ok(Math.abs(views.sy[1] - 1) < 1e-5);
    assert.ok(Math.abs(views.sz[1] - 0) < 1e-5);

    assert.ok(Math.abs(views.sx[2] - 0) < 1e-5);
    assert.ok(Math.abs(views.sy[2] - 0) < 1e-5);
    assert.ok(Math.abs(views.sz[2] - 1) < 1e-5);
  } finally {
    universe.free();
  }
});
