// Single source of truth for sci_globe simulation parameters & shared HTML escaping.

export const MAX_BROWSER_PAPERS = 10000;

export const PARAM_KEYS = [
  'radiusScale',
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
  'globeRadius',
];

export const DEFAULT_PARAMS = {
  dataset: 'global',
  sampleCount: 1000,
  datasetSeed: 1337,
  onlyConnected: false,
  scrambleSeed: 42,
  simSpeed: 2,
  radiusScale: 0.75,
  globeRadius: 660,
  anchorStrength: 0.35,
  subfieldCohesion: 0.0,
  ghostAnnealing: 0.1,
  nebulaRepulsion: 0.0,
  nebulaCutoff: 0.45,
  springStiffness: 0.035,
  degreeNorm: 0.55,
  bridgeMult: 2.0,
  springGap: 6.0,
  sizeExponent: 0.36,
  massExponent: 1.8,
  collisionMargin: 2.0,
  showAllLines: false,
  showZones: true,
};

export function recommendedGlobeRadius(nodeCount) {
  const base = DEFAULT_PARAMS.globeRadius;
  if (!nodeCount || nodeCount <= 10000) return base;
  return Math.round((base * Math.sqrt(nodeCount / 10000)) / 10) * 10;
}

export function escapeHtml(str) {
  return String(str ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}
