// Core UI Orchestrator: state, boot, camera/canvas events, inspector, legend, and mainLoop.

import { SimBridge } from './wasm_loader.js';
import { AtlasRenderer, projectSphere, unprojectScreenToSphere } from './renderer.js';
import { DEFAULT_PARAMS, escapeHtml, recommendedGlobeRadius } from './params.js';
import { setupSidebarBindings, syncInputsWithParams } from './ui_sidebar.js';
import { setupSavedMapsBindings, applyGeneratedMap } from './ui_saved_maps.js';

const dom = {
  canvas: document.getElementById('atlas-canvas'),
  tooltip: document.getElementById('tooltip'),
  inspector: document.getElementById('inspector'),
  sidebar: document.getElementById('sidebar'),
  statusDot: document.getElementById('status-dot'),
  statusText: document.getElementById('status-text'),
  nodeCountEl: document.getElementById('node-count'),
  coordsReadout: document.getElementById('coords-readout'),
  btnToggleSaved: document.getElementById('btn-toggle-saved'),
  btnCloseSaved: document.getElementById('btn-close-saved'),
  drawerSaved: document.getElementById('drawer-saved'),
  btnToggleOptions: document.getElementById('btn-toggle-options'),
  btnCloseSidebar: document.getElementById('btn-close-sidebar'),
};

const bridge = new SimBridge();
const renderer = new AtlasRenderer(dom.canvas);

const state = {
  globeRotation: { x: 0.35, y: -0.2, targetX: null, targetY: null },
  camera: { x: 0, y: 0, scale: 0.75, targetX: 0, targetY: 0, targetScale: 0.75 },
  params: { ...DEFAULT_PARAMS },
  hoveredNode: null,
  selectedNode: null,
  draggedNode: null,
  activeFieldId: null,
  isSimRunning: true,
  isPaused: false,
  simStartTime: Date.now(),
};

let isPanning = false;
let lastMouseX = 0;
let lastMouseY = 0;

function markSimActive() {
  bridge.reheat();
  state.isSimRunning = true;
  state.simStartTime = Date.now();
  dom.statusDot.className = 'status-dot';
  dom.statusText.innerText = 'Active (Wasm)';
}

function markSimFrozen(label = 'Converged (snapshot)') {
  state.isSimRunning = false;
  dom.statusDot.className = 'status-dot frozen';
  dom.statusText.innerText = label;
}

function resetCameraView() {
  state.camera.targetX = window.innerWidth / 2;
  state.camera.targetY = window.innerHeight / 2;
  const minDim = Math.min(window.innerWidth, window.innerHeight);
  const globeR = state.params.globeRadius || 660;
  state.camera.targetScale = minDim / (globeR * 2.15);
  state.camera.x = state.camera.targetX;
  state.camera.y = state.camera.targetY;
  state.camera.scale = state.camera.targetScale;
}

function scrambleConfetti(rollNewSeed = true) {
  const seedInput = document.getElementById('input-scramble-seed');
  let seedVal = parseInt(seedInput.value, 10) || 42;
  if (rollNewSeed) {
    seedVal = Math.floor(Math.random() * 899999) + 100000;
    seedInput.value = seedVal;
    state.params.scrambleSeed = seedVal;
  }
  bridge.scramble(seedVal >>> 0);
  markSimActive();
}

function rebuildActiveSubset() {
  bridge.rebuildSubset(state.params);
  if (!state.globeRadiusManual) {
    const recR = recommendedGlobeRadius(bridge.nodes.length);
    if (state.params.globeRadius !== recR) {
      state.params.globeRadius = recR;
      const rSlider = document.getElementById('p-globe-radius');
      const rNum = document.getElementById('num-globe-radius');
      if (rSlider) rSlider.value = String(recR);
      if (rNum) rNum.value = String(recR);
      bridge.setParam('globeRadius', recR);
      resetCameraView();
    }
  }
  dom.nodeCountEl.innerText = `${bridge.nodes.length.toLocaleString()} papers`;
  renderDisciplineLegend();
  markSimActive();
}

async function loadDataset(datasetName) {
  dom.statusDot.className = 'status-dot frozen';
  dom.statusText.innerText = 'Loading dataset...';
  state.activeFieldId = null;
  state.globeRadiusManual = false;
  try {
    await bridge.loadDatasetFile(datasetName);
  } catch (err) {
    console.error(err);
    dom.statusText.innerText =
      datasetName === 'global50k'
        ? 'Missing public/global_50k.json (generate locally)'
        : `Dataset load error: ${err.message}`;
    return;
  }

  const maxAvail = Math.max(100, bridge.allAvailableNodes.length);
  const sampleSlider = document.getElementById('p-sample-count');
  const sampleNum = document.getElementById('num-sample-count');
  const step = maxAvail >= 20000 ? 500 : 50;
  if (sampleSlider) {
    sampleSlider.max = String(maxAvail);
    sampleSlider.step = String(step);
  }
  if (sampleNum) {
    sampleNum.max = String(maxAvail);
    sampleNum.step = String(step);
  }
  if (state.params.sampleCount > maxAvail) {
    state.params.sampleCount = maxAvail;
    if (sampleSlider) sampleSlider.value = String(maxAvail);
    if (sampleNum) sampleNum.value = String(maxAvail);
  }

  rebuildActiveSubset();
  resetCameraView();
}

function setupLegendBindings() {
  const legendBox = document.getElementById('discipline-legend');
  const btnToggle = document.getElementById('btn-legend-toggle');
  const btnClear = document.getElementById('btn-legend-clear');

  if (btnToggle && legendBox) {
    btnToggle.addEventListener('click', () => {
      const collapsed = legendBox.classList.toggle('collapsed');
      btnToggle.innerText = collapsed ? '[ + ]' : '[ - ]';
    });
  }
  if (btnClear) {
    btnClear.addEventListener('click', () => {
      state.activeFieldId = null;
      renderDisciplineLegend();
    });
  }
}

function renderDisciplineLegend() {
  const list = document.getElementById('legend-list');
  const btnClear = document.getElementById('btn-legend-clear');
  if (!list) return;

  const counts = new Map();
  for (let i = 0; i < bridge.nodes.length; i++) {
    const fid = bridge.nodes[i].field_id;
    counts.set(fid, (counts.get(fid) || 0) + 1);
  }

  if (btnClear) btnClear.style.display = state.activeFieldId ? 'inline' : 'none';

  list.innerHTML = '';
  (bridge.zones || []).forEach((z) => {
    const cnt = counts.get(z.id) || 0;
    if (cnt === 0) return;

    const item = document.createElement('div');
    item.className = 'legend-item';
    if (state.activeFieldId) {
      item.classList.add(state.activeFieldId === z.id ? 'active' : 'dimmed');
    }
    item.innerHTML = `
      <div class="legend-item-left">
        <span class="legend-dot" style="background:${escapeHtml(z.color)};"></span>
        <span class="legend-name">${escapeHtml(z.name)}</span>
      </div>
      <span class="legend-count">${cnt.toLocaleString()}</span>
    `;
    item.addEventListener('click', () => {
      state.activeFieldId = state.activeFieldId === z.id ? null : z.id;
      renderDisciplineLegend();
    });
    list.appendChild(item);
  });
}

function findNodeAtScreen(clientX, clientY) {
  const views = bridge.getViews();
  const nodes = bridge.nodes;
  const n = nodes.length;

  if (renderer.lastRenderedCount === n) {
    const ord = renderer.order;
    const pxArr = renderer.projX;
    const pyArr = renderer.projY;
    const depthArr = renderer.projDepth;
    for (let k = n - 1; k >= 0; k--) {
      const idx = ord[k];
      if (depthArr[idx] > -0.15) {
        const rPx = Math.max(3, views.r[idx] * state.camera.scale);
        if (Math.hypot(pxArr[idx] - clientX, pyArr[idx] - clientY) <= rPx + 3) {
          return nodes[idx];
        }
      }
    }
    return null;
  }

  for (let i = n - 1; i >= 0; i--) {
    const p = projectSphere(
      views.sx[i],
      views.sy[i],
      views.sz[i],
      state.globeRotation,
      state.camera,
      state.params.globeRadius || 660
    );
    if (p.depth > -0.15) {
      const rPx = Math.max(3, views.r[i] * state.camera.scale);
      if (Math.hypot(p.x - clientX, p.y - clientY) <= rPx + 3) return nodes[i];
    }
  }
  return null;
}

function selectNode(n) {
  state.selectedNode = n;
  const views = bridge.getViews();
  const sx = views.sx[n.idx] || 0;
  const sy = Math.max(-1, Math.min(1, views.sy[n.idx] || 0));
  const sz = views.sz[n.idx] || 0;
  const latDeg = (Math.asin(sy) * 180) / Math.PI;
  const lonDeg = (Math.atan2(sx, sz) * 180) / Math.PI;

  document.getElementById('ins-title').innerText = `[#${n.idx}] ${n.title}`;
  document.getElementById('ins-cites').innerText = n.citations.toLocaleString();
  document.getElementById('ins-year').innerText = `${n.year || 'N/A'} | lat: ${latDeg >= 0 ? '+' : ''}${latDeg.toFixed(1)}°, lon: ${lonDeg >= 0 ? '+' : ''}${lonDeg.toFixed(1)}°`;
  document.getElementById('ins-subfield').innerText = n.field_name;
  document.getElementById('ins-subfield').style.color = n.color;
  document.getElementById('ins-conn-count').innerText = n.connections.length;

  const list = document.getElementById('ins-connections');
  list.innerHTML = '';

  n.connections.forEach((id) => {
    const t = bridge.nodeMap.get(id);
    if (!t) return;
    const row = document.createElement('div');
    row.className = 'ins-conn-row';
    row.innerHTML = `
      <span style="max-width:230px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">[#${t.idx}] ${escapeHtml(t.title)}</span>
      <span class="cites">${t.citations.toLocaleString()}</span>
    `;
    row.addEventListener('click', () => flyToNode(t));
    list.appendChild(row);
  });

  dom.inspector.style.display = 'flex';
}

function flyToLatLon(latDeg, lonDeg) {
  state.globeRotation.targetX = -(latDeg * Math.PI) / 180;
  state.globeRotation.targetY = (lonDeg * Math.PI) / 180;
}

function flyToNode(n) {
  if (!n) return;
  selectNode(n);
  const views = bridge.getViews();
  const sx = views.sx[n.idx];
  const sy = Math.max(-1, Math.min(1, views.sy[n.idx]));
  const sz = views.sz[n.idx];
  state.globeRotation.targetX = -Math.asin(sy);
  state.globeRotation.targetY = Math.atan2(sx, sz);
}

function setupEventListeners() {
  const { canvas, tooltip, inspector } = dom;

  canvas.addEventListener('mousedown', (e) => {
    lastMouseX = e.clientX;
    lastMouseY = e.clientY;
    const found = findNodeAtScreen(e.clientX, e.clientY);
    if (found) {
      state.draggedNode = found;
      bridge.setDraggedNode(found.idx);
      markSimActive();
      return;
    }
    isPanning = true;
  });

  window.addEventListener('mouseup', () => {
    isPanning = false;
    if (state.draggedNode) {
      bridge.setDraggedNode(-1);
      state.draggedNode = null;
    }
  });

  canvas.addEventListener('mousemove', (e) => {
    const dx = e.clientX - lastMouseX;
    const dy = e.clientY - lastMouseY;
    lastMouseX = e.clientX;
    lastMouseY = e.clientY;

    if (state.draggedNode) {
      const sp = unprojectScreenToSphere(
        e.clientX,
        e.clientY,
        state.globeRotation,
        state.camera,
        state.params.globeRadius || 660
      );
      bridge.moveNode3d(state.draggedNode.idx, sp.sx, sp.sy, sp.sz);
      return;
    }

    if (isPanning) {
      state.globeRotation.y += dx * 0.006;
      state.globeRotation.x = Math.max(
        -Math.PI / 2.1,
        Math.min(Math.PI / 2.1, state.globeRotation.x + dy * 0.006)
      );
      tooltip.style.display = 'none';
      return;
    }

    const found = findNodeAtScreen(e.clientX, e.clientY);
    if (found !== state.hoveredNode) {
      state.hoveredNode = found;
      if (state.hoveredNode) {
        tooltip.style.display = 'block';
        tooltip.style.left = `${e.clientX}px`;
        tooltip.style.top = `${e.clientY}px`;
        tooltip.innerHTML = `
          <div style="font-size:12px; max-width:280px; text-overflow:ellipsis; overflow:hidden;">${escapeHtml(state.hoveredNode.title)}</div>
          <div style="margin-top:2px; font-size:10px; color:#8b949e;">
            Citations: <span class="cit">${state.hoveredNode.citations.toLocaleString()}</span> (${escapeHtml(state.hoveredNode.year || 'N/A')})
          </div>
          <div style="font-size:10px; color:${escapeHtml(state.hoveredNode.color)};">${escapeHtml(state.hoveredNode.field_name)}</div>
        `;
      } else {
        tooltip.style.display = 'none';
      }
    } else if (state.hoveredNode) {
      tooltip.style.left = `${e.clientX}px`;
      tooltip.style.top = `${e.clientY}px`;
    }
  });

  canvas.addEventListener(
    'wheel',
    (e) => {
      e.preventDefault();
      const z = e.deltaY < 0 ? 1.12 : 0.89;
      const newScale = Math.min(5.0, Math.max(0.08, state.camera.scale * z));
      state.camera.scale = newScale;
      state.camera.targetScale = newScale;
    },
    { passive: false }
  );

  canvas.addEventListener('click', () => {
    if (state.hoveredNode) {
      selectNode(state.hoveredNode);
    } else {
      state.selectedNode = null;
      inspector.style.display = 'none';
    }
  });

  // Touch drag & pinch-to-zoom
  let touchStartPos = null;
  let touchMoved = false;
  let lastPinchDist = null;

  canvas.addEventListener(
    'touchstart',
    (e) => {
      if (e.touches.length === 1) {
        const t = e.touches[0];
        lastMouseX = t.clientX;
        lastMouseY = t.clientY;
        touchStartPos = { x: t.clientX, y: t.clientY };
        touchMoved = false;
        isPanning = true;
        lastPinchDist = null;
      } else if (e.touches.length === 2) {
        isPanning = false;
        touchMoved = true;
        lastPinchDist = Math.hypot(
          e.touches[0].clientX - e.touches[1].clientX,
          e.touches[0].clientY - e.touches[1].clientY
        );
      }
    },
    { passive: true }
  );

  canvas.addEventListener(
    'touchmove',
    (e) => {
      e.preventDefault();
      if (e.touches.length === 1 && isPanning) {
        const t = e.touches[0];
        const dx = t.clientX - lastMouseX;
        const dy = t.clientY - lastMouseY;
        lastMouseX = t.clientX;
        lastMouseY = t.clientY;
        if (touchStartPos && Math.hypot(t.clientX - touchStartPos.x, t.clientY - touchStartPos.y) > 8) {
          touchMoved = true;
        }
        state.globeRotation.y += dx * 0.006;
        state.globeRotation.x = Math.max(
          -Math.PI / 2.1,
          Math.min(Math.PI / 2.1, state.globeRotation.x + dy * 0.006)
        );
      } else if (e.touches.length === 2) {
        const dist = Math.hypot(
          e.touches[0].clientX - e.touches[1].clientX,
          e.touches[0].clientY - e.touches[1].clientY
        );
        if (lastPinchDist && dist > 0) {
          const newScale = Math.min(5.0, Math.max(0.08, state.camera.scale * (dist / lastPinchDist)));
          state.camera.scale = newScale;
          state.camera.targetScale = newScale;
        }
        lastPinchDist = dist;
      }
    },
    { passive: false }
  );

  canvas.addEventListener('touchend', (e) => {
    if (e.touches.length === 0) {
      isPanning = false;
      lastPinchDist = null;
      if (touchStartPos && !touchMoved) {
        const tapped = findNodeAtScreen(touchStartPos.x, touchStartPos.y);
        if (tapped) selectNode(tapped);
        else {
          state.selectedNode = null;
          inspector.style.display = 'none';
        }
      }
      touchStartPos = null;
    }
  });

  document.getElementById('ins-close').addEventListener('click', () => {
    state.selectedNode = null;
    inspector.style.display = 'none';
  });
}

function mainLoop() {
  if (!state.isPaused && state.isSimRunning) {
    bridge.requestStep(state.params.simSpeed);
    if (bridge.hasStepResult && bridge.lastTemp < 0.004) {
      state.isSimRunning = false;
      dom.statusDot.className = 'status-dot frozen';
      dom.statusText.innerText = 'Converged';
    }
  }

  if (state.globeRotation.targetX !== null && state.globeRotation.targetY !== null) {
    if (isPanning) {
      state.globeRotation.targetX = null;
      state.globeRotation.targetY = null;
    } else {
      const dx = state.globeRotation.targetX - state.globeRotation.x;
      let dy = state.globeRotation.targetY - state.globeRotation.y;
      while (dy > Math.PI) dy -= Math.PI * 2;
      while (dy < -Math.PI) dy += Math.PI * 2;
      state.globeRotation.x += dx * 0.14;
      state.globeRotation.y += dy * 0.14;
      if (Math.abs(dx) < 0.002 && Math.abs(dy) < 0.002) {
        state.globeRotation.x = state.globeRotation.targetX;
        state.globeRotation.y = state.globeRotation.targetY;
        state.globeRotation.targetX = null;
        state.globeRotation.targetY = null;
      }
    }
  }

  if (dom.coordsReadout) {
    const latCenter = (-state.globeRotation.x * 180) / Math.PI;
    let lonCenter = ((state.globeRotation.y * 180) / Math.PI) % 360;
    if (lonCenter > 180) lonCenter -= 360;
    if (lonCenter < -180) lonCenter += 360;
    dom.coordsReadout.innerText = `lat: ${latCenter >= 0 ? '+' : ''}${latCenter.toFixed(1)}°, lon: ${lonCenter >= 0 ? '+' : ''}${lonCenter.toFixed(1)}°`;
  }

  state.camera.x += (state.camera.targetX - state.camera.x) * 0.12;
  state.camera.y += (state.camera.targetY - state.camera.y) * 0.12;
  state.camera.scale += (state.camera.targetScale - state.camera.scale) * 0.12;

  renderer.render(bridge, bridge.getViews(), state);
  requestAnimationFrame(mainLoop);
}

const uiContext = {
  state,
  bridge,
  dom,
  loadDataset,
  rebuildActiveSubset,
  markSimActive,
  markSimFrozen,
  resetCameraView,
  scrambleConfetti,
  renderDisciplineLegend,
  flyToNode,
  flyToLatLon,
};

async function updateOptionalDatasetAvailability() {
  const select = document.getElementById('select-dataset');
  if (!select) return;
  const opt50k = select.querySelector('option[value="global50k"]');
  if (!opt50k) return;

  try {
    const res = await fetch('global_50k.json', { method: 'HEAD', cache: 'no-store' });
    if (!res.ok) {
      opt50k.hidden = true;
      opt50k.disabled = true;
      if (state.params.dataset === 'global50k') {
        state.params.dataset = 'global';
        select.value = 'global';
      }
    }
  } catch (_) {
    opt50k.hidden = true;
    opt50k.disabled = true;
    if (state.params.dataset === 'global50k') {
      state.params.dataset = 'global';
      select.value = 'global';
    }
  }
}

async function boot() {
  renderer.resize();
  window.addEventListener('resize', () => renderer.resize());

  dom.statusDot.className = 'status-dot frozen';
  dom.statusText.innerText = 'Loading dataset...';

  await bridge.initialize();
  void updateOptionalDatasetAvailability();

  let bootedFromShowcase = false;
  try {
    const res = await fetch(`generated_maps.json?_t=${Date.now()}`);
    if (res.ok) {
      const maps = await res.json();
      const showcase = Array.isArray(maps) && maps.find((m) => Boolean(m.snapshotFile));
      if (showcase) {
        await applyGeneratedMap(uiContext, showcase);
        bootedFromShowcase = true;
      }
    }
  } catch (_) {
    bootedFromShowcase = false;
  }

  if (!bootedFromShowcase) {
    await loadDataset(state.params.dataset);
  }

  setupEventListeners();
  setupSidebarBindings(uiContext);
  setupSavedMapsBindings(uiContext);
  setupLegendBindings();
  syncInputsWithParams(state);

  requestAnimationFrame(mainLoop);
}

boot();
