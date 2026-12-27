// Saved Maps drawer, precomputed snapshot import/export, and instant map loading.

import { parseSnapshotPayload } from './wasm_loader.js';
import { escapeHtml, MAX_BROWSER_PAPERS } from './params.js';
import { syncInputsWithParams } from './ui_sidebar.js';

export async function ensureDatasetLoaded(ctx) {
  const { state, bridge } = ctx;
  state.params.dataset = 'global';
  if (!bridge.fullRawData || bridge.allAvailableNodes.length === 0) {
    await bridge.loadDatasetFile('global');
  }
}

export async function applySnapshotPayload(ctx, rawJson, fallbackMeta = {}) {
  const { state, bridge, dom, renderDisciplineLegend, markSimFrozen, resetCameraView } = ctx;
  const { positionsMap, meta } = parseSnapshotPayload(rawJson);
  if (positionsMap.size === 0) {
    throw new Error('No valid coordinates (id -> x,y,z) found in file.');
  }

  await ensureDatasetLoaded(ctx);

  if (meta.params) Object.assign(state.params, meta.params);
  if (fallbackMeta.params) Object.assign(state.params, fallbackMeta.params);
  if (meta.globeRadius !== undefined) state.params.globeRadius = meta.globeRadius;
  if (meta.onlyConnected !== undefined) state.params.onlyConnected = meta.onlyConnected;

  const res = bridge.loadPrecomputedSubset(state.params, positionsMap);
  if (res.loadedCount === 0) {
    throw new Error('None of the paper IDs in the file match the selected dataset.');
  }
  state.params.sampleCount = res.loadedCount;
  state.activeFieldId = null;
  state.isStandalonePack = false;

  syncInputsWithParams(state);
  dom.nodeCountEl.innerText = `${bridge.nodes.length.toLocaleString()} papers`;
  renderDisciplineLegend();
  markSimFrozen();
  resetCameraView();
  return res;
}

export async function applyGeneratedMap(ctx, mapData) {
  const { state, rebuildActiveSubset, scrambleConfetti, resetCameraView } = ctx;
  const selectPreset = document.getElementById('select-preset');
  const btnDeletePreset = document.getElementById('btn-delete-preset');

  const selectMatchingPreset = () => {
    if (!mapData.preset || !selectPreset) return;
    const opt = Array.from(selectPreset.options).find(
      (o) => o.value === mapData.preset || o.value === `custom:${mapData.preset}`
    );
    if (opt) {
      selectPreset.value = opt.value;
      if (btnDeletePreset) {
        btnDeletePreset.style.display = opt.value.startsWith('custom:') ? 'inline' : 'none';
      }
    }
  };

  if (mapData.positionsFile && mapData.metaFile) {
    selectMatchingPreset();
    if (mapData.dataset) state.params.dataset = mapData.dataset;
    if (mapData.datasetSeed !== undefined) state.params.datasetSeed = mapData.datasetSeed;
    if (mapData.scrambleSeed !== undefined) state.params.scrambleSeed = mapData.scrambleSeed;
    if (mapData.globeRadius !== undefined) state.params.globeRadius = mapData.globeRadius;
    if (mapData.onlyConnected !== undefined) state.params.onlyConnected = mapData.onlyConnected;

    const [posResp, metaResp] = await Promise.all([
      fetch(`${mapData.positionsFile}?_t=${Date.now()}`),
      fetch(`${mapData.metaFile}?_t=${Date.now()}`),
    ]);
    if (!posResp.ok) throw new Error(`Failed to fetch positions: ${mapData.positionsFile}`);
    if (!metaResp.ok) throw new Error(`Failed to fetch metadata: ${mapData.metaFile}`);
    const [posBuffer, metaJson] = await Promise.all([posResp.arrayBuffer(), metaResp.json()]);

    if (metaJson.params) Object.assign(state.params, metaJson.params);
    if (mapData.params) Object.assign(state.params, mapData.params);
    if (metaJson.globeRadius !== undefined) state.params.globeRadius = metaJson.globeRadius;
    if (metaJson.onlyConnected !== undefined) state.params.onlyConnected = metaJson.onlyConnected;

    const res = ctx.bridge.loadStandalonePack(state.params, metaJson, posBuffer);
    state.params.sampleCount = Math.min(MAX_BROWSER_PAPERS, Math.max(100, state.params.sampleCount || 1000));
    state.activeFieldId = null;
    state.isStandalonePack = true;

    syncInputsWithParams(state);
    ctx.dom.nodeCountEl.innerText = `${ctx.bridge.nodes.length.toLocaleString()} papers`;
    ctx.renderDisciplineLegend();
    ctx.markSimFrozen('Preview (standalone pack)');
    resetCameraView();
    return;
  }

  if (mapData.snapshotFile) {
    selectMatchingPreset();
    if (mapData.datasetSeed !== undefined) state.params.datasetSeed = mapData.datasetSeed;
    if (mapData.scrambleSeed !== undefined) state.params.scrambleSeed = mapData.scrambleSeed;
    if (mapData.globeRadius !== undefined) state.params.globeRadius = mapData.globeRadius;
    if (mapData.onlyConnected !== undefined) state.params.onlyConnected = mapData.onlyConnected;

    const resp = await fetch(`${mapData.snapshotFile}?_t=${Date.now()}`);
    if (!resp.ok) throw new Error(`Failed to fetch snapshot: ${mapData.snapshotFile}`);
    const rawJson = await resp.json();
    await applySnapshotPayload(ctx, rawJson, mapData);
    return;
  }

  await ensureDatasetLoaded(ctx);
  selectMatchingPreset();

  if (mapData.params) Object.assign(state.params, mapData.params);
  state.params.dataset = 'global';
  if (mapData.datasetSeed !== undefined) state.params.datasetSeed = mapData.datasetSeed;
  if (mapData.scrambleSeed !== undefined) state.params.scrambleSeed = mapData.scrambleSeed;
  if (mapData.sampleCount !== undefined) {
    state.params.sampleCount = Math.min(MAX_BROWSER_PAPERS, Math.max(100, mapData.sampleCount));
  }
  if (mapData.globeRadius !== undefined) state.params.globeRadius = mapData.globeRadius;
  if (mapData.onlyConnected !== undefined) state.params.onlyConnected = mapData.onlyConnected;
  state.isStandalonePack = false;

  syncInputsWithParams(state);
  rebuildActiveSubset();
  scrambleConfetti(false);
  resetCameraView();
}

export async function loadGeneratedMaps(ctx) {
  const container = document.getElementById('saved-maps-list');
  if (!container) return;

  try {
    const res = await fetch(`generated_maps.json?_t=${Date.now()}`);
    if (!res.ok) throw new Error('File not found');
    const maps = await res.json();
    renderGeneratedMapsList(ctx, maps);
  } catch (_) {
    container.innerHTML = `<div style="font-size:12px; color:#8c92a0; padding:10px;">No saved maps found or failed to read generated_maps.json.</div>`;
  }
}

function renderGeneratedMapsList(ctx, maps) {
  const container = document.getElementById('saved-maps-list');
  if (!container) return;

  if (!maps || maps.length === 0) {
    container.innerHTML = `<div style="font-size:12px; color:#8c92a0; padding:10px;">No saved maps yet. Run 'sci_globe-cli --save-map' in the terminal or click '[ save state ]' above.</div>`;
    return;
  }

  container.innerHTML = '';
  maps.forEach((m) => {
    const card = document.createElement('div');
    card.className = 'saved-map-card';

    const knnBadge = m.metrics?.knnPurity
      ? `<div>KNN: <strong>${escapeHtml(m.metrics.knnPurity)}</strong></div>`
      : '';
    const fpsBadge = m.metrics?.fps
      ? `<div>Speed: <strong>${escapeHtml(m.metrics.fps)} FPS</strong></div>`
      : '';
    const isStandalonePack = Boolean(m.positionsFile && m.metaFile);
    const hasSnapshot = Boolean(m.snapshotFile) || isStandalonePack;
    const stateBadge = isStandalonePack
      ? `<span class="saved-map-badge" style="color:#58a6ff; background:rgba(88,166,255,0.14);">✓ Binary pack</span>`
      : hasSnapshot
        ? `<span class="saved-map-badge" style="color:#3fb950; background:rgba(63,185,80,0.14);">✓ Snapshot ready</span>`
        : `<span class="saved-map-badge" style="color:#8c92a0; background:rgba(140,146,160,0.14);">Seeds only</span>`;

    const dsSeed = escapeHtml(m.datasetSeed ?? m.params?.datasetSeed ?? '-');
    const scSeed = escapeHtml(m.scrambleSeed ?? m.params?.scrambleSeed ?? '-');
    const dsLabel = escapeHtml(
      `${m.dataset || m.params?.dataset || 'global'}${(m.onlyConnected ?? m.params?.onlyConnected) ? ' (connected)' : ''}`
    );

    card.innerHTML = `
      <div class="saved-map-title">
        <span>${escapeHtml(m.name)}</span>
        <div style="display:flex; gap:6px; align-items:center;">
          ${stateBadge}
          <span class="saved-map-badge">${(m.sampleCount || 0).toLocaleString()} papers</span>
        </div>
      </div>
      <div class="saved-map-meta">
        <div>Preset: <strong>${escapeHtml(m.preset || 'none')}</strong></div>
        <div>Dataset: <strong>${dsLabel}</strong></div>
        <div>Dataset Seed: <strong style="color:#d2a8ff;">${dsSeed}</strong></div>
        <div>Scramble Seed: <strong style="color:#d2a8ff;">${scSeed}</strong></div>
        <div>Compute Time: <strong>${escapeHtml(m.computeTime || '-')}</strong></div>
        <div>Source: <strong>${escapeHtml(m.source || '-')}</strong></div>
        ${knnBadge}
        ${fpsBadge}
      </div>
      <div class="saved-map-actions">
        ${m.snapshotFile ? `<a class="kg-text-btn" href="${escapeHtml(m.snapshotFile)}" download="${escapeHtml(m.id)}.json" style="text-decoration:none;">[ download .json ]</a>` : ''}
        ${isStandalonePack ? `<a class="kg-text-btn" href="${escapeHtml(m.positionsFile)}" download="${escapeHtml(m.id)}.bin" style="text-decoration:none;">[ .bin ]</a>` : ''}
        <button class="kg-text-btn btn-apply-saved-map">${hasSnapshot ? '[ load instantly ]' : '[ simulate from seeds ]'}</button>
        <button class="kg-text-btn btn-delete-saved-map" style="color:#f85149;">[ delete ]</button>
      </div>
    `;

    const btnApply = card.querySelector('.btn-apply-saved-map');
    btnApply.addEventListener('click', async () => {
      const prevLabel = btnApply.innerText;
      btnApply.innerText = '[ loading... ]';
      try {
        await applyGeneratedMap(ctx, m);
        if (ctx.dom.drawerSaved) ctx.dom.drawerSaved.classList.remove('open');
      } catch (err) {
        console.error('Failed to load map:', err);
        btnApply.innerText = '[ load error ]';
        return;
      }
      btnApply.innerText = prevLabel;
    });

    card.querySelector('.btn-delete-saved-map').addEventListener('click', async () => {
      try {
        await fetch(`/api/generated_maps?id=${encodeURIComponent(m.id)}`, { method: 'DELETE' });
        await loadGeneratedMaps(ctx);
      } catch (err) {
        console.error(err);
      }
    });

    container.appendChild(card);
  });
}

export function setupSavedMapsBindings(ctx) {
  const { state, bridge, dom } = ctx;

  if (dom.btnToggleSaved) {
    dom.btnToggleSaved.addEventListener('click', () => {
      dom.drawerSaved.classList.toggle('open');
      if (dom.drawerSaved.classList.contains('open')) {
        dom.sidebar.classList.remove('open');
        loadGeneratedMaps(ctx);
      }
    });
  }
  if (dom.btnCloseSaved) {
    dom.btnCloseSaved.addEventListener('click', () => {
      dom.drawerSaved.classList.remove('open');
    });
  }

  const btnNewSimFromSaved = document.getElementById('btn-new-sim-from-saved');
  if (btnNewSimFromSaved) {
    btnNewSimFromSaved.addEventListener('click', () => {
      if (dom.drawerSaved) dom.drawerSaved.classList.remove('open');
      if (dom.sidebar) dom.sidebar.classList.add('open');
      void ctx.startNewSimulation();
    });
  }

  const btnSaveSnapshot = document.getElementById('btn-save-current-snapshot');
  const inputSnapshotName = document.getElementById('input-save-snapshot-name');
  if (btnSaveSnapshot) {
    btnSaveSnapshot.addEventListener('click', async () => {
      const selectPreset = document.getElementById('select-preset');
      const prName = selectPreset ? selectPreset.value.replace('custom:', '') : 'custom';
      const name =
        (inputSnapshotName.value || '').trim() ||
        `Globe ${bridge.nodes.length} papers (${prName})`;

      const elapsedSec = Math.max(1, Math.round((Date.now() - state.simStartTime) / 1000));
      const mapId = `web_${bridge.nodes.length}_${state.params.scrambleSeed}_${Date.now() % 10000}`;
      const positions = bridge.exportPositionsObject();

      const mapEntry = {
        id: mapId,
        name,
        preset: prName,
        dataset: state.params.dataset,
        sampleCount: bridge.nodes.length,
        datasetSeed: state.params.datasetSeed,
        scrambleSeed: state.params.scrambleSeed,
        onlyConnected: state.params.onlyConnected,
        globeRadius: state.params.globeRadius,
        computeTime: `${elapsedSec}s (browser)`,
        source: 'Web UI',
        timestamp: new Date().toISOString().replace('T', ' ').substring(0, 16),
        params: { ...state.params },
        snapshot: {
          version: 1,
          dataset: state.params.dataset,
          sampleCount: bridge.nodes.length,
          onlyConnected: state.params.onlyConnected,
          globeRadius: state.params.globeRadius,
          params: { ...state.params },
          positions,
        },
      };

      const prevText = btnSaveSnapshot.innerText;
      btnSaveSnapshot.innerText = '[ saving... ]';
      try {
        const res = await fetch('/api/generated_maps', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(mapEntry),
        });
        if (!res.ok) {
          const blob = new Blob([JSON.stringify(mapEntry.snapshot)], { type: 'application/json' });
          const url = URL.createObjectURL(blob);
          const a = document.createElement('a');
          a.href = url;
          a.download = `${mapId}.json`;
          a.click();
          URL.revokeObjectURL(url);
          return;
        }
        if (inputSnapshotName) inputSnapshotName.value = '';
        await loadGeneratedMaps(ctx);
      } catch (err) {
        console.error('Failed to save map:', err);
      } finally {
        btnSaveSnapshot.innerText = prevText;
      }
    });
  }

  const btnImportSnapshot = document.getElementById('btn-import-snapshot');
  const inputImportSnapshot = document.getElementById('input-import-snapshot');
  const importStatus = document.getElementById('import-snapshot-status');
  if (btnImportSnapshot && inputImportSnapshot) {
    btnImportSnapshot.addEventListener('click', () => {
      inputImportSnapshot.value = '';
      inputImportSnapshot.click();
    });
    inputImportSnapshot.addEventListener('change', async (e) => {
      const file = e.target.files && e.target.files[0];
      if (!file) return;
      try {
        if (importStatus) importStatus.innerText = 'Loading...';
        const rawJson = JSON.parse(await file.text());
        const result = await applySnapshotPayload(ctx, rawJson, { name: file.name });
        if (importStatus) importStatus.innerText = `Loaded ${result.loadedCount} papers`;
        if (dom.drawerSaved) dom.drawerSaved.classList.remove('open');
      } catch (err) {
        console.error('Failed to import coordinates file:', err);
        if (importStatus) importStatus.innerText = err.message || 'Invalid JSON file';
      }
    });
  }
}
