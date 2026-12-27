import { existsSync, mkdirSync, readFileSync, writeFileSync, appendFileSync } from 'node:fs';
import { execSync } from 'node:child_process';
import { performance } from 'node:perf_hooks';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

import { initSync, WasmUniverse } from '../public/pkg/sci_globe.js';
import { AtlasRenderer, GLOBE_RADIUS } from '../public/js/renderer.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, '..');
const WASM_PATH = path.join(ROOT_DIR, 'public/pkg/sci_globe_bg.wasm');
const DATA_PATH = path.join(ROOT_DIR, 'public/global_data.json');
const BENCH_DIR = path.join(ROOT_DIR, 'benchmarks');
const BASELINE_PATH = path.join(BENCH_DIR, 'baseline.json');
const HISTORY_PATH = path.join(BENCH_DIR, 'history.jsonl');

function parseArgs(argv) {
  const opts = {
    save: false,
    record: false,
    json: false,
    failOnRegression: false,
    thresholdPct: 15,
    baselinePath: BASELINE_PATH,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--save') opts.save = true;
    else if (a === '--record') opts.record = true;
    else if (a === '--json') opts.json = true;
    else if (a === '--fail-on-regression') {
      opts.failOnRegression = true;
      const next = argv[i + 1];
      if (next && !next.startsWith('--') && Number.isFinite(Number(next))) {
        opts.thresholdPct = Number(next);
        i++;
      }
    } else if (a === '--baseline' && argv[i + 1]) {
      opts.baselinePath = path.resolve(ROOT_DIR, argv[++i]);
    }
  }
  return opts;
}

function getGitInfo() {
  try {
    const commit = execSync('git rev-parse --short HEAD', { cwd: ROOT_DIR, stdio: ['ignore', 'pipe', 'ignore'] })
      .toString()
      .trim();
    const dirty =
      execSync('git status --porcelain', { cwd: ROOT_DIR, stdio: ['ignore', 'pipe', 'ignore'] })
        .toString()
        .trim().length > 0;
    return { commit, dirty };
  } catch {
    return { commit: 'unknown', dirty: false };
  }
}

function mulberry32(seed) {
  let a = seed >>> 0;
  return function () {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function median(values) {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = sorted.length >> 1;
  return sorted.length % 2 === 1 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) * 0.5;
}

function percentile(values, p) {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

function createNoopMockCanvas() {
  const noopGrad = { addColorStop() {} };
  const ctx = {
    globalAlpha: 1.0,
    fillStyle: '#000000',
    strokeStyle: '#000000',
    lineWidth: 1.0,
    font: '10px sans-serif',
    textAlign: 'start',
    textBaseline: 'alphabetic',
    save() {},
    restore() {},
    createRadialGradient() {
      return noopGrad;
    },
    clearRect() {},
    setTransform() {},
    beginPath() {},
    moveTo() {},
    lineTo() {},
    quadraticCurveTo() {},
    arc() {},
    fill() {},
    stroke() {},
    strokeText() {},
    fillText() {},
  };

  return {
    width: 1440,
    height: 900,
    getContext() {
      return ctx;
    },
  };
}

function makeRendererScene(n, withEdges = false, seed = 42) {
  const rng = mulberry32(seed);
  const sx = new Float32Array(n);
  const sy = new Float32Array(n);
  const sz = new Float32Array(n);
  const r = new Float32Array(n);
  const nodes = new Array(n);
  const nodeMap = new Map();

  for (let i = 0; i < n; i++) {
    const u = rng() * 2 - 1;
    const theta = rng() * Math.PI * 2;
    const s = Math.sqrt(Math.max(0, 1 - u * u));
    sx[i] = s * Math.cos(theta);
    sy[i] = u;
    sz[i] = s * Math.sin(theta);
    r[i] = i % 50 === 0 ? 24 : 5 + rng() * 6;

    const node = {
      idx: i,
      id: `n${i}`,
      title: `Paper Title ${i} on Mathematical Topology`,
      color: '#58a6ff',
      field_id: `f${i % 8}`,
      connections: [],
    };
    nodes[i] = node;
    nodeMap.set(node.id, node);
  }

  const edges = [];
  if (withEdges) {
    const m = Math.min(n * 3, 15000);
    for (let i = 0; i < m; i++) {
      const uIdx = Math.floor(rng() * n);
      const vIdx = Math.floor(rng() * n);
      if (uIdx !== vIdx) edges.push({ uIdx, vIdx, weight: 1.0 });
    }
  }

  return {
    bridge: { nodes, nodeMap, edges },
    views: { count: n, sx, sy, sz, r },
    state: {
      camera: { x: 720, y: 450, scale: 1.0 },
      globeRotation: { x: 0.25, y: 0.6 },
      params: { globeRadius: GLOBE_RADIUS, showAllLines: withEdges },
      hoveredNode: null,
      selectedNode: null,
      activeFieldId: null,
    },
  };
}

function buildConnectedSubset(rawData, targetCount, seed = 42) {
  const rng = mulberry32(seed);
  const zones = rawData.zones || [];
  const allNodes = rawData.nodes || [];
  const allEdges = rawData.edges || [];

  const candidatePool = allNodes.filter((n) => n.connections && n.connections.length > 0);
  const shuffled = [...candidatePool];
  for (let i = shuffled.length - 1; i > 0; i--) {
    const j = Math.floor(rng() * (i + 1));
    const tmp = shuffled[i];
    shuffled[i] = shuffled[j];
    shuffled[j] = tmp;
  }

  const count = Math.min(targetCount, shuffled.length);
  let activeList = shuffled.slice(0, count);
  const subIds = new Set(activeList.map((n) => n.id));
  const connectedSubIds = new Set();

  for (let i = 0; i < allEdges.length; i++) {
    const e = allEdges[i];
    if (subIds.has(e.source) && subIds.has(e.target)) {
      connectedSubIds.add(e.source);
      connectedSubIds.add(e.target);
    }
  }

  if (connectedSubIds.size < count && shuffled.length > count) {
    for (let i = count; i < shuffled.length && connectedSubIds.size < count; i++) {
      const cand = shuffled[i];
      if (cand.connections && cand.connections.some((id) => subIds.has(id))) {
        subIds.add(cand.id);
        activeList.push(cand);
        for (let k = 0; k < cand.connections.length; k++) {
          const cid = cand.connections[k];
          if (subIds.has(cid)) {
            connectedSubIds.add(cand.id);
            connectedSubIds.add(cid);
          }
        }
      }
    }
  }

  activeList = activeList.filter((n) => connectedSubIds.has(n.id));
  if (activeList.length > targetCount) activeList = activeList.slice(0, targetCount);

  const fieldMap = new Map();
  zones.forEach((z, idx) => fieldMap.set(z.id, idx));

  const n = activeList.length;
  const initSx = new Float32Array(n);
  const initSy = new Float32Array(n);
  const initSz = new Float32Array(n);
  const anchorSx = new Float32Array(n);
  const anchorSy = new Float32Array(n);
  const anchorSz = new Float32Array(n);
  const citations = new Float32Array(n);
  const fieldIdx = new Uint16Array(n);
  const idToIdx = new Map();

  for (let idx = 0; idx < n; idx++) {
    const raw = activeList[idx];
    idToIdx.set(raw.id, idx);
    const fid = raw.field_id || raw.subfield_id;
    const zIdx = fieldMap.has(fid) ? fieldMap.get(fid) : 0;
    const zone = zones[zIdx] || { sx: 0, sy: 1, sz: 0 };

    const sx0 = raw.sx !== undefined ? raw.sx : (rng() - 0.5) * 2;
    const sy0 = raw.sy !== undefined ? raw.sy : (rng() - 0.5) * 2;
    const sz0 = raw.sz !== undefined ? raw.sz : (rng() - 0.5) * 2;
    const len = Math.hypot(sx0, sy0, sz0) || 1;
    initSx[idx] = sx0 / len;
    initSy[idx] = sy0 / len;
    initSz[idx] = sz0 / len;

    anchorSx[idx] = raw.anchor_sx !== undefined ? raw.anchor_sx : zone.sx || initSx[idx];
    anchorSy[idx] = raw.anchor_sy !== undefined ? raw.anchor_sy : zone.sy || initSy[idx];
    anchorSz[idx] = raw.anchor_sz !== undefined ? raw.anchor_sz : zone.sz || initSz[idx];

    citations[idx] = raw.citations || 1;
    fieldIdx[idx] = zIdx;
  }

  const validEdges = [];
  for (let i = 0; i < allEdges.length; i++) {
    const e = allEdges[i];
    const u = idToIdx.get(e.source);
    const v = idToIdx.get(e.target);
    if (u !== undefined && v !== undefined) {
      validEdges.push({ u, v, w: e.weight || 1.0 });
    }
  }

  const m = validEdges.length;
  const edgeU = new Uint32Array(m);
  const edgeV = new Uint32Array(m);
  const edgeW = new Float32Array(m);
  for (let i = 0; i < m; i++) {
    edgeU[i] = validEdges[i].u;
    edgeV[i] = validEdges[i].v;
    edgeW[i] = validEdges[i].w;
  }

  return { n, m, initSx, initSy, initSz, anchorSx, anchorSy, anchorSz, citations, fieldIdx, edgeU, edgeV, edgeW };
}

function loadSubsetIntoUniverse(universe, subset, nebulaRepulsion) {
  universe.set_param('nebulaRepulsion', nebulaRepulsion);
  universe.load_graph(
    subset.initSx,
    subset.initSy,
    subset.initSz,
    subset.anchorSx,
    subset.anchorSy,
    subset.anchorSz,
    subset.citations,
    subset.fieldIdx,
    subset.edgeU,
    subset.edgeV,
    subset.edgeW
  );
}

function benchRenderer(n, withEdges = false, warmupFrames = 10, measureFrames = 50) {
  const canvas = createNoopMockCanvas();
  const renderer = new AtlasRenderer(canvas);
  const { bridge, views, state } = makeRendererScene(n, withEdges);

  for (let i = 0; i < warmupFrames; i++) {
    state.globeRotation.y += 0.01;
    renderer.renderGlobe(bridge, views, state);
  }

  const samples = [];
  for (let i = 0; i < measureFrames; i++) {
    state.globeRotation.y += 0.01;
    const t0 = performance.now();
    renderer.renderGlobe(bridge, views, state);
    samples.push(performance.now() - t0);
  }

  const medianMs = median(samples);
  const p95Ms = percentile(samples, 95);
  const totalMs = samples.reduce((a, b) => a + b, 0);
  const meanMs = totalMs / measureFrames;
  const key = withEdges ? `render_globe_${n}_edges` : `render_globe_${n}`;
  return {
    key,
    n,
    withEdges,
    unit: 'ms',
    value: Number(medianMs.toFixed(4)),
    mean: Number(meanMs.toFixed(4)),
    p95: Number(p95Ms.toFixed(4)),
    fps: Number((1000 / Math.max(medianMs, 1e-6)).toFixed(1)),
  };
}

function benchWasmLifecycle(subset, iterations = 10) {
  const loadSamples = [];
  const scrambleSamples = [];
  const universe = new WasmUniverse();
  try {
    // Warmup
    loadSubsetIntoUniverse(universe, subset, 0.0);
    universe.scramble(42);

    for (let i = 0; i < iterations; i++) {
      const t0 = performance.now();
      loadSubsetIntoUniverse(universe, subset, 0.0);
      loadSamples.push(performance.now() - t0);

      const t1 = performance.now();
      universe.scramble(42 + i);
      scrambleSamples.push(performance.now() - t1);
    }
  } finally {
    universe.free();
  }

  return [
    {
      key: `wasm_load_graph_${subset.n}`,
      n: subset.n,
      m: subset.m,
      unit: 'ms',
      value: Number(median(loadSamples).toFixed(3)),
      p95: Number(percentile(loadSamples, 95).toFixed(3)),
    },
    {
      key: `wasm_scramble_${subset.n}`,
      n: subset.n,
      m: subset.m,
      unit: 'ms',
      value: Number(median(scrambleSamples).toFixed(3)),
      p95: Number(percentile(scrambleSamples, 95).toFixed(3)),
    },
  ];
}

function benchWasmStep(subset, nebulaRepulsion, warmupSteps = 5, measureSteps = 50) {
  const universe = new WasmUniverse();
  try {
    loadSubsetIntoUniverse(universe, subset, nebulaRepulsion);
    for (let i = 0; i < warmupSteps; i++) {
      universe.step(1);
    }

    const samplesUs = [];
    for (let i = 0; i < measureSteps; i++) {
      const t0 = performance.now();
      universe.step(1);
      samplesUs.push((performance.now() - t0) * 1000);
    }

    const medUs = median(samplesUs);
    const meanUs = samplesUs.reduce((a, b) => a + b, 0) / measureSteps;
    const p95Us = percentile(samplesUs, 95);
    const nebTag = nebulaRepulsion.toFixed(1).replace('.', '_');
    return {
      key: `wasm_step_${subset.n}_neb${nebTag}`,
      n: subset.n,
      m: subset.m,
      nebulaRepulsion,
      unit: 'us',
      value: Number(medUs.toFixed(1)),
      mean: Number(meanUs.toFixed(1)),
      p95: Number(p95Us.toFixed(1)),
    };
  } finally {
    universe.free();
  }
}

function pad(str, width, alignRight = false) {
  const s = String(str);
  if (s.length >= width) return s;
  const spaces = ' '.repeat(width - s.length);
  return alignRight ? spaces + s : s + spaces;
}

function formatDelta(current, baseline, thresholdPct) {
  if (baseline === undefined || baseline === null || baseline <= 0) return '—';
  const pct = ((current - baseline) / baseline) * 100;
  const sign = pct >= 0 ? '+' : '';
  const tag = pct > thresholdPct ? ' REGR!' : pct < -thresholdPct ? ' FAST!' : '';
  return `${sign}${pct.toFixed(1)}%${tag}`;
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  const wasmBytes = readFileSync(WASM_PATH);
  initSync({ module: wasmBytes });
  const rawData = JSON.parse(readFileSync(DATA_PATH, 'utf8'));

  const wasmSizes = [1000, 2000, 5000];
  const subsets = new Map();
  for (const target of wasmSizes) {
    subsets.set(target, buildConnectedSubset(rawData, target, 42));
  }

  const rendererResults = [
    benchRenderer(2000, false, 10, 50),
    benchRenderer(5000, false, 10, 50),
    benchRenderer(5000, true, 10, 50),
  ];

  const lifecycleResults = benchWasmLifecycle(subsets.get(5000), 10);

  const globeResults = [];
  for (const nebula of [0.0, 0.4]) {
    for (const target of wasmSizes) {
      globeResults.push(benchWasmStep(subsets.get(target), nebula, 5, 50));
    }
  }

  const metrics = {};
  for (const r of [...rendererResults, ...lifecycleResults, ...globeResults]) {
    metrics[r.key] = { value: r.value, unit: r.unit, p95: r.p95, mean: r.mean };
  }

  const runRecord = {
    timestamp: new Date().toISOString(),
    git: getGitInfo(),
    env: { node: process.version, platform: process.platform, arch: process.arch },
    metrics,
  };

  let baseline = null;
  if (existsSync(opts.baselinePath)) {
    try {
      baseline = JSON.parse(readFileSync(opts.baselinePath, 'utf8'));
    } catch {
      baseline = null;
    }
  }

  let regressions = [];
  if (baseline && baseline.metrics) {
    for (const [key, cur] of Object.entries(metrics)) {
      const base = baseline.metrics[key];
      if (!base || base.value <= 0) continue;
      const pct = ((cur.value - base.value) / base.value) * 100;
      if (pct > opts.thresholdPct) {
        regressions.push({ key, current: cur.value, baseline: base.value, unit: cur.unit, pct });
      }
    }
  }

  if (opts.save) {
    mkdirSync(BENCH_DIR, { recursive: true });
    writeFileSync(opts.baselinePath, JSON.stringify(runRecord, null, 2) + '\n', 'utf8');
  }
  if (opts.record) {
    mkdirSync(BENCH_DIR, { recursive: true });
    appendFileSync(HISTORY_PATH, JSON.stringify(runRecord) + '\n', 'utf8');
  }

  if (opts.json) {
    console.log(JSON.stringify({ ...runRecord, baselineTimestamp: baseline?.timestamp ?? null, regressions }, null, 2));
    if (opts.failOnRegression && regressions.length > 0) process.exit(1);
    return;
  }

  console.log('');
  console.log('=== sci_globe Performance Benchmark ===');
  console.log(`Node ${process.version} | ${process.platform} ${process.arch} | git ${runRecord.git.commit}${runRecord.git.dirty ? '*' : ''}`);
  if (baseline) {
    console.log(`Baseline: ${path.relative(ROOT_DIR, opts.baselinePath)} (${baseline.git?.commit ?? '?'} @ ${baseline.timestamp})`);
  }
  console.log('');

  const bVal = (key) => baseline?.metrics?.[key]?.value;

  console.log('1) Canvas 2D Renderer (AtlasRenderer.renderGlobe, median of 50 frames)');
  console.log('   Scenario              median ms   p95 ms      FPS       vs baseline');
  console.log('   --------------------  ----------  ----------  --------  -----------');
  for (const r of rendererResults) {
    const label = r.withEdges ? `${r.n} nodes + edges` : `${r.n} nodes`;
    console.log(
      `   ${pad(label, 20)}  ${pad(r.value.toFixed(3), 10, true)}  ${pad(r.p95.toFixed(3), 10, true)}  ${pad(r.fps.toFixed(1), 8, true)}  ${formatDelta(r.value, bVal(r.key), opts.thresholdPct)}`
    );
  }
  console.log('');

  console.log('2) WASM Lifecycle (5000 nodes, median of 10 runs)');
  console.log('   Operation             median ms   p95 ms      vs baseline');
  console.log('   --------------------  ----------  ----------  -----------');
  for (const r of lifecycleResults) {
    console.log(
      `   ${pad(r.key, 20)}  ${pad(r.value.toFixed(3), 10, true)}  ${pad(r.p95.toFixed(3), 10, true)}  ${formatDelta(r.value, bVal(r.key), opts.thresholdPct)}`
    );
  }
  console.log('');

  console.log('3) WASM 3D Globe (WasmUniverse.step, 5 warmup / 50 steps, median)');
  console.log('   Nodes (Edges)     nebula    med us/st   p95 us/st   vs baseline');
  console.log('   ----------------  --------  ----------  ----------  -----------');
  for (const r of globeResults) {
    const ne = `${r.n} (${r.m})`;
    console.log(
      `   ${pad(ne, 16)}  ${pad(r.nebulaRepulsion.toFixed(1), 8, true)}  ${pad(r.value.toFixed(1), 10, true)}  ${pad(r.p95.toFixed(1), 10, true)}  ${formatDelta(r.value, bVal(r.key), opts.thresholdPct)}`
    );
  }
  console.log('');

  if (opts.save) {
    console.log(`Saved baseline -> ${path.relative(ROOT_DIR, opts.baselinePath)}`);
  }
  if (opts.record) {
    console.log(`Appended run   -> ${path.relative(ROOT_DIR, HISTORY_PATH)}`);
  }
  if (regressions.length > 0) {
    console.log(`WARNING: ${regressions.length} metric(s) regressed by > ${opts.thresholdPct}% vs baseline.`);
    if (opts.failOnRegression) process.exit(1);
  } else if (baseline) {
    console.log(`OK: no regressions > ${opts.thresholdPct}% vs baseline.`);
  }
  console.log('');
}

main();
