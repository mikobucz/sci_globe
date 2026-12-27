// Sidebar controls, parameter sliders, search/navigation, and preset CRUD for sci_globe.

import { MAX_BROWSER_PAPERS } from './params.js';

const BUILTIN_PRESETS = {
  anchors: { anchorStrength: 1.0, subfieldCohesion: 0.0, ghostAnnealing: 0.0, nebulaRepulsion: 0.0 },
  pure: { anchorStrength: 0.0, subfieldCohesion: 0.0, ghostAnnealing: 0.35, nebulaRepulsion: 0.0 },
  cohesion: { anchorStrength: 0.0, subfieldCohesion: 0.45, ghostAnnealing: 0.5, nebulaRepulsion: 0.6 },
  nebula: { anchorStrength: 0.0, subfieldCohesion: 0.1, ghostAnnealing: 0.3, nebulaRepulsion: 1.2 },
  gravity: { anchorStrength: 0.0, subfieldCohesion: 0.15, ghostAnnealing: 0.25, nebulaRepulsion: 0.2 },
  tight: { anchorStrength: 0.0, subfieldCohesion: 0.0, ghostAnnealing: 0.0, nebulaRepulsion: 0.0, springStiffness: 0.06 },
};

const SNAPSHOT_KEYS = [
  'dataset',
  'sampleCount',
  'datasetSeed',
  'scrambleSeed',
  'simSpeed',
  'radiusScale',
  'globeRadius',
  'anchorStrength',
  'subfieldCohesion',
  'ghostAnnealing',
  'nebulaRepulsion',
  'nebulaCutoff',
  'springStiffness',
  'degreeNorm',
  'bridgeMult',
  'springGap',
  'sizeExponent',
  'massExponent',
  'collisionMargin',
  'onlyConnected',
  'showAllLines',
  'showZones',
];

const SLIDER_PAIRS = [
  ['p-speed', 'num-speed', 'simSpeed', true],
  ['p-scale', 'num-scale', 'radiusScale', false],
  ['p-globe-radius', 'num-globe-radius', 'globeRadius', true],
  ['p-anchor', 'num-anchor', 'anchorStrength', false],
  ['p-cohesion', 'num-cohesion', 'subfieldCohesion', false],
  ['p-ghost', 'num-ghost', 'ghostAnnealing', false],
  ['p-nebula', 'num-nebula', 'nebulaRepulsion', false],
  ['p-nebula-cut', 'num-nebula-cut', 'nebulaCutoff', false],
  ['p-spring', 'num-spring', 'springStiffness', false],
  ['p-deg-norm', 'num-deg-norm', 'degreeNorm', false],
  ['p-bridge', 'num-bridge', 'bridgeMult', false],
  ['p-gap', 'num-gap', 'springGap', false],
  ['p-gamma', 'num-gamma', 'sizeExponent', false],
  ['p-mass', 'num-mass', 'massExponent', false],
  ['p-margin', 'num-margin', 'collisionMargin', false],
];

export function syncInputsWithParams(state) {
  const p = state.params;

  const setVal = (sliderId, numId, val) => {
    const s = document.getElementById(sliderId);
    const n = document.getElementById(numId);
    if (s) s.value = val;
    if (n) n.value = val;
  };

  setVal('p-sample-count', 'num-sample-count', p.sampleCount);
  const dsSeed = document.getElementById('input-dataset-seed');
  if (dsSeed) dsSeed.value = p.datasetSeed;
  const scSeed = document.getElementById('input-scramble-seed');
  if (scSeed) scSeed.value = p.scrambleSeed;
  const chkConn = document.getElementById('chk-only-connected');
  if (chkConn) chkConn.checked = p.onlyConnected;
  const chkLines = document.getElementById('chk-all-lines');
  if (chkLines) chkLines.checked = p.showAllLines;
  const chkZones = document.getElementById('chk-zones');
  if (chkZones) chkZones.checked = p.showZones;

  for (const [sliderId, numId, key] of SLIDER_PAIRS) {
    const fallback = key === 'globeRadius' ? 660 : key === 'nebulaCutoff' ? 0.45 : undefined;
    setVal(sliderId, numId, p[key] ?? fallback);
  }
}

export function setupSidebarBindings(ctx) {
  const {
    state,
    bridge,
    dom,
    loadDataset,
    rebuildActiveSubset,
    startNewSimulation,
    markSimActive,
    resetCameraView,
    scrambleConfetti,
    flyToNode,
    flyToLatLon,
  } = ctx;

  dom.btnToggleOptions.addEventListener('click', () => {
    dom.sidebar.classList.toggle('open');
    if (dom.drawerSaved) dom.drawerSaved.classList.remove('open');
  });
  dom.btnCloseSidebar.addEventListener('click', () => {
    dom.sidebar.classList.remove('open');
  });

  const btnStartNewSim = document.getElementById('btn-start-new-sim');
  if (btnStartNewSim) {
    btnStartNewSim.addEventListener('click', () => {
      void startNewSimulation();
    });
  }

  const sampleSlider = document.getElementById('p-sample-count');
  const sampleNum = document.getElementById('num-sample-count');
  const updateSample = (val) => {
    const parsed = parseInt(val, 10) || 1000;
    state.params.sampleCount = Math.min(MAX_BROWSER_PAPERS, Math.max(100, parsed));
    sampleSlider.value = state.params.sampleCount;
    sampleNum.value = state.params.sampleCount;
    if (state.isStandalonePack) {
      void startNewSimulation();
    } else {
      rebuildActiveSubset();
    }
  };
  sampleSlider.addEventListener('input', (e) => updateSample(e.target.value));
  sampleNum.addEventListener('change', (e) => updateSample(e.target.value));

  document.getElementById('input-dataset-seed').addEventListener('change', (e) => {
    state.params.datasetSeed = parseInt(e.target.value, 10) || 1337;
    if (state.isStandalonePack) {
      void startNewSimulation();
    } else {
      rebuildActiveSubset();
    }
  });

  const chkOnlyConnected = document.getElementById('chk-only-connected');
  chkOnlyConnected.addEventListener('change', (e) => {
    state.params.onlyConnected = e.target.checked;
    if (state.isStandalonePack) {
      void startNewSimulation();
    } else {
      rebuildActiveSubset();
    }
  });

  for (const [sliderId, numId, paramKey, isInteger] of SLIDER_PAIRS) {
    const slider = document.getElementById(sliderId);
    const numInput = document.getElementById(numId);
    if (!slider || !numInput) continue;

    slider.addEventListener('input', (e) => {
      const val = isInteger ? parseInt(e.target.value, 10) : parseFloat(e.target.value);
      numInput.value = val;
      state.params[paramKey] = val;
      if (paramKey === 'globeRadius') state.globeRadiusManual = true;
      if (paramKey !== 'simSpeed') bridge.setParam(paramKey, val);
      if (!state.isStandalonePack) markSimActive();
    });

    numInput.addEventListener('change', (e) => {
      let val = isInteger ? parseInt(e.target.value, 10) : parseFloat(e.target.value);
      const min = parseFloat(slider.min);
      const max = parseFloat(slider.max);
      if (isNaN(val)) val = state.params[paramKey];
      val = Math.max(min, Math.min(max, val));
      numInput.value = val;
      slider.value = val;
      state.params[paramKey] = val;
      if (paramKey === 'globeRadius') state.globeRadiusManual = true;
      if (paramKey !== 'simSpeed') bridge.setParam(paramKey, val);
      if (!state.isStandalonePack) markSimActive();
    });
  }

  const chkAllLines = document.getElementById('chk-all-lines');
  if (chkAllLines) {
    chkAllLines.addEventListener('change', (e) => {
      state.params.showAllLines = e.target.checked;
    });
  }
  const chkZones = document.getElementById('chk-zones');
  if (chkZones) {
    chkZones.addEventListener('change', (e) => {
      state.params.showZones = e.target.checked;
    });
  }

  document.getElementById('btn-scramble').addEventListener('click', () => {
    if (state.isStandalonePack) {
      void startNewSimulation();
    } else {
      scrambleConfetti(true);
    }
  });

  const inputScramble = document.getElementById('input-scramble-seed');
  if (inputScramble) {
    inputScramble.addEventListener('change', (e) => {
      state.params.scrambleSeed = parseInt(e.target.value, 10) || 42;
      if (state.isStandalonePack) {
        void startNewSimulation();
      } else {
        scrambleConfetti(false);
      }
    });
  }

  document.getElementById('btn-reheat').addEventListener('click', () => {
    if (state.isStandalonePack) {
      void startNewSimulation();
    } else {
      markSimActive();
    }
  });

  const btnPause = document.getElementById('btn-pause');
  btnPause.addEventListener('click', () => {
    state.isPaused = !state.isPaused;
    btnPause.innerText = state.isPaused ? '[ resume ]' : '[ pause ]';
    btnPause.classList.toggle('active', state.isPaused);
  });

  document.getElementById('btn-reset-view').addEventListener('click', resetCameraView);

  // Paper / coordinate search
  const inputSearchPaper = document.getElementById('input-search-paper');
  const btnFindPaper = document.getElementById('btn-find-paper');
  const flyToQuery = () => {
    if (!inputSearchPaper) return;
    const q = (inputSearchPaper.value || '').trim();
    if (!q) return;

    const idxMatch = q.match(/^(?:#|idx=)?(\d+)$/i);
    if (idxMatch) {
      const idx = parseInt(idxMatch[1], 10);
      if (idx >= 0 && idx < bridge.nodes.length) {
        flyToNode(bridge.nodes[idx]);
        return;
      }
    }

    const coordMatch = q.match(/^([+-]?\d+(?:\.\d+)?)\s*[,;\s]\s*([+-]?\d+(?:\.\d+)?)$/);
    if (coordMatch) {
      flyToLatLon(parseFloat(coordMatch[1]), parseFloat(coordMatch[2]));
      return;
    }

    const lower = q.toLowerCase();
    let best = null;
    for (let i = 0; i < bridge.nodes.length; i++) {
      const n = bridge.nodes[i];
      if (n.title.toLowerCase().includes(lower) && (!best || n.citations > best.citations)) {
        best = n;
      }
    }
    if (best) flyToNode(best);
  };
  if (btnFindPaper) btnFindPaper.addEventListener('click', flyToQuery);
  if (inputSearchPaper) {
    inputSearchPaper.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        flyToQuery();
      }
    });
  }

  // Presets CRUD
  const selectPreset = document.getElementById('select-preset');
  const inputPresetName = document.getElementById('input-preset-name');
  const btnSavePreset = document.getElementById('btn-save-preset');
  const btnDeletePreset = document.getElementById('btn-delete-preset');

  const STORAGE_KEY = 'sci_globe_custom_presets_v1';
  let customPresets = {};
  try {
    const raw =
      localStorage.getItem(STORAGE_KEY) ||
      localStorage.getItem('mathmap_custom_presets_v1');
    if (raw) customPresets = JSON.parse(raw) || {};
  } catch (_) {
    customPresets = {};
  }

  const syncPresetsToDisk = async () => {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(customPresets));
    } catch (_) {}
    try {
      await fetch('/api/presets', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(customPresets),
      });
    } catch (_) {}
  };

  const rebuildPresetOptions = (selectedValue = null) => {
    selectPreset.querySelectorAll('option[data-custom="1"]').forEach((opt) => opt.remove());

    for (const name of Object.keys(customPresets)) {
      const opt = document.createElement('option');
      opt.value = `custom:${name}`;
      opt.textContent = `[Custom] ${name}`;
      opt.setAttribute('data-custom', '1');
      selectPreset.appendChild(opt);
    }

    if (selectedValue) selectPreset.value = selectedValue;
    const isCustomSelected = Boolean(selectPreset.value && selectPreset.value.startsWith('custom:'));
    if (btnDeletePreset) btnDeletePreset.style.display = isCustomSelected ? 'inline' : 'none';
  };

  fetch('presets.json')
    .then((r) => (r.ok ? r.json() : {}))
    .then((diskPresets) => {
      if (diskPresets && typeof diskPresets === 'object') {
        customPresets = { ...diskPresets, ...customPresets };
      }
      rebuildPresetOptions();
      if (Object.keys(customPresets).length > 0) syncPresetsToDisk();
    })
    .catch(() => {});

  rebuildPresetOptions();

  const saveCurrentPreset = () => {
    const name = (inputPresetName.value || '').trim();
    if (!name) {
      inputPresetName.focus();
      return;
    }
    const snapshot = {};
    for (const k of SNAPSHOT_KEYS) snapshot[k] = state.params[k];
    customPresets[name] = snapshot;
    syncPresetsToDisk();
    rebuildPresetOptions(`custom:${name}`);
    inputPresetName.value = '';
  };

  btnSavePreset.addEventListener('click', saveCurrentPreset);
  inputPresetName.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      saveCurrentPreset();
    }
  });

  if (btnDeletePreset) {
    btnDeletePreset.addEventListener('click', () => {
      const val = selectPreset.value;
      if (val && val.startsWith('custom:')) {
        delete customPresets[val.slice('custom:'.length)];
        syncPresetsToDisk();
        rebuildPresetOptions('anchors');
      }
    });
  }

  selectPreset.addEventListener('change', async (e) => {
    const val = e.target.value;
    const p = state.params;
    const prevDataset = p.dataset;

    if (val.startsWith('custom:')) {
      const saved = customPresets[val.slice('custom:'.length)];
      if (saved) {
        for (const k of SNAPSHOT_KEYS) {
          if (saved[k] !== undefined) p[k] = saved[k];
        }
      }
      if (btnDeletePreset) btnDeletePreset.style.display = 'inline';
    } else {
      if (btnDeletePreset) btnDeletePreset.style.display = 'none';
      if (BUILTIN_PRESETS[val]) Object.assign(p, BUILTIN_PRESETS[val]);
    }

    syncInputsWithParams(state);
    if (p.dataset !== prevDataset) {
      await loadDataset(p.dataset);
    } else {
      rebuildActiveSubset();
    }
  });
}
