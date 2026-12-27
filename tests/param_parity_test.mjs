import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

import { PARAM_KEYS, DEFAULT_PARAMS } from '../public/js/params.js';

const ROOT_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function readRepoFile(relPath) {
  return readFileSync(path.join(ROOT_DIR, relPath), 'utf8');
}

function camelToSnake(name) {
  return name.replace(/[A-Z]/g, (m) => `_${m.toLowerCase()}`);
}

function extractSetParamKeys(libRs) {
  const fnStart = libRs.indexOf('pub fn set_param(');
  assert.ok(fnStart >= 0, 'WasmUniverse::set_param not found in src/lib.rs');
  const matchStart = libRs.indexOf('match key {', fnStart);
  assert.ok(matchStart >= 0, 'match key block not found in WasmUniverse::set_param');
  const matchEnd = libRs.indexOf('_ => return', matchStart);
  assert.ok(matchEnd >= 0, 'fallback arm not found in WasmUniverse::set_param');
  const block = libRs.slice(matchStart, matchEnd);
  return [...block.matchAll(/"([a-zA-Z0-9_]+)"\s*=>/g)].map((m) => m[1]);
}

function extractStructFields(source, structName) {
  const re = new RegExp(`pub struct ${structName}\\s*\\{([\\s\\S]*?)\\n\\}`);
  const m = source.match(re);
  assert.ok(m, `struct ${structName} not found`);
  return [...m[1].matchAll(/pub\s+([a-zA-Z0-9_]+)\s*:/g)].map((f) => f[1]);
}

function extractJsStringArray(source, constName) {
  const re = new RegExp(`const ${constName}\\s*=\\s*\\[([\\s\\S]*?)\\];`);
  const m = source.match(re);
  assert.ok(m, `const ${constName} not found`);
  return [...m[1].matchAll(/'([a-zA-Z0-9_]+)'/g)].map((k) => k[1]);
}

function extractSliderPairKeys(source) {
  const re = /const SLIDER_PAIRS\s*=\s*\[([\s\S]*?)\];/;
  const m = source.match(re);
  assert.ok(m, 'const SLIDER_PAIRS not found');
  return [...m[1].matchAll(/\[\s*'[^']+'\s*,\s*'[^']+'\s*,\s*'([a-zA-Z0-9_]+)'/g)].map((k) => k[1]);
}

test('PARAM_KEYS all exist in DEFAULT_PARAMS', () => {
  const missing = PARAM_KEYS.filter((k) => !(k in DEFAULT_PARAMS));
  assert.deepEqual(missing, [], `Missing in DEFAULT_PARAMS: ${missing.join(', ')}`);
});

test('PARAM_KEYS matches WasmUniverse::set_param arms in src/lib.rs', () => {
  const libRs = readRepoFile('src/lib.rs');
  const wasmKeys = extractSetParamKeys(libRs);
  assert.deepEqual(
    [...PARAM_KEYS].sort(),
    [...wasmKeys].sort(),
    'PARAM_KEYS (public/js/params.js) and WasmUniverse::set_param (src/lib.rs) are out of sync'
  );
});

test('PARAM_KEYS matches SimParams fields in src/engine.rs (excluding globeRadius)', () => {
  const engineRs = readRepoFile('src/engine.rs');
  const simFields = extractStructFields(engineRs, 'SimParams');
  const expected = PARAM_KEYS.filter((k) => k !== 'globeRadius').map(camelToSnake);
  assert.deepEqual(
    [...expected].sort(),
    [...simFields].sort(),
    'PARAM_KEYS (public/js/params.js) and SimParams (src/engine.rs) are out of sync'
  );
});

test('PARAM_KEYS are all wired into SLIDER_PAIRS and SNAPSHOT_KEYS in ui_sidebar.js', () => {
  const sidebarJs = readRepoFile('public/js/ui_sidebar.js');
  const sliderKeys = new Set(extractSliderPairKeys(sidebarJs));
  const snapshotKeys = new Set(extractJsStringArray(sidebarJs, 'SNAPSHOT_KEYS'));

  const missingSliders = PARAM_KEYS.filter((k) => !sliderKeys.has(k));
  const missingSnapshots = PARAM_KEYS.filter((k) => !snapshotKeys.has(k));

  assert.deepEqual(missingSliders, [], `Missing in SLIDER_PAIRS: ${missingSliders.join(', ')}`);
  assert.deepEqual(missingSnapshots, [], `Missing in SNAPSHOT_KEYS: ${missingSnapshots.join(', ')}`);
});

test('PARAM_KEYS exist in SavedPresetSnapshot in src/diagnostics/data.rs (excluding globeRadius)', () => {
  const dataRs = readRepoFile('src/diagnostics/data.rs');
  const snapFields = new Set(extractStructFields(dataRs, 'SavedPresetSnapshot'));
  const missing = PARAM_KEYS.filter((k) => k !== 'globeRadius' && !snapFields.has(k));
  assert.deepEqual(
    missing,
    [],
    `Missing in SavedPresetSnapshot (src/diagnostics/data.rs): ${missing.join(', ')}`
  );
});
