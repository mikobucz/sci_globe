// Deterministic PRNG and snapshot/binary-pack parsing helpers for sci_globe.

// Deterministic Mulberry32 PRNG for dataset sampling
export function mulberry32(a) {
  return function () {
    let t = (a += 0x6D2B79F5);
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function extractXYZ(val) {
  if (Array.isArray(val) && val.length >= 3) {
    const x = Number(val[0]);
    const y = Number(val[1]);
    const z = Number(val[2]);
    if (Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(z)) return [x, y, z];
  } else if (val && typeof val === 'object') {
    const x = Number(val.sx ?? val.x);
    const y = Number(val.sy ?? val.y);
    const z = Number(val.sz ?? val.z);
    if (Number.isFinite(x) && Number.isFinite(y) && Number.isFinite(z)) return [x, y, z];
  }
  return null;
}

/**
 * Parses snapshot JSON in any supported shape:
 * - { positions: { id: [x,y,z] | {x,y,z} | {sx,sy,sz} }, dataset?, globeRadius?, params?, name? }
 * - { nodes: [{ id, sx/x, sy/y, sz/z }, ...], ... }
 * - Flat object { "W123": [x, y, z], "W456": { x, y, z }, ... }
 */
export function parseSnapshotPayload(raw) {
  const positionsMap = new Map();
  const meta = {
    dataset: undefined,
    globeRadius: undefined,
    onlyConnected: undefined,
    params: undefined,
    name: undefined,
  };

  if (!raw || typeof raw !== 'object') return { positionsMap, meta };

  if (typeof raw.dataset === 'string') meta.dataset = raw.dataset;
  if (typeof raw.globeRadius === 'number') meta.globeRadius = raw.globeRadius;
  if (typeof raw.onlyConnected === 'boolean') meta.onlyConnected = raw.onlyConnected;
  if (raw.params && typeof raw.params === 'object') meta.params = raw.params;
  if (typeof raw.name === 'string') meta.name = raw.name;

  const mapObj = Array.isArray(raw.nodes)
    ? null
    : raw.positions && typeof raw.positions === 'object' && !Array.isArray(raw.positions)
      ? raw.positions
      : !Array.isArray(raw) ? raw : null;

  if (Array.isArray(raw.nodes)) {
    for (const item of raw.nodes) {
      const xyz = item && item.id !== undefined ? extractXYZ(item) : null;
      if (xyz) positionsMap.set(String(item.id), xyz);
    }
  } else if (mapObj) {
    for (const [id, val] of Object.entries(mapObj)) {
      const xyz = extractXYZ(val);
      if (xyz) positionsMap.set(String(id), xyz);
    }
  }

  return { positionsMap, meta };
}

/**
 * Decodes an SGLB v1 little-endian SoA binary positions buffer:
 * [0..4] "SGLB", [4..8] version=1, [8..12] count, [12..16] flags,
 * followed by sx[count], sy[count], sz[count] Float32 arrays.
 */
export function parseBinaryPositions(arrayBuffer) {
  if (!(arrayBuffer instanceof ArrayBuffer) || arrayBuffer.byteLength < 16) {
    throw new Error('Invalid binary positions buffer (too short).');
  }
  const view = new DataView(arrayBuffer);
  const magic =
    String.fromCharCode(view.getUint8(0)) +
    String.fromCharCode(view.getUint8(1)) +
    String.fromCharCode(view.getUint8(2)) +
    String.fromCharCode(view.getUint8(3));
  if (magic !== 'SGLB') {
    throw new Error(`Invalid binary positions magic: "${magic}"`);
  }
  const version = view.getUint32(4, true);
  if (version !== 1) {
    throw new Error(`Unsupported binary positions version: ${version}`);
  }
  const count = view.getUint32(8, true);
  const expectedBytes = 16 + count * 12;
  if (arrayBuffer.byteLength !== expectedBytes) {
    throw new Error(
      `Binary positions size mismatch: expected ${expectedBytes} bytes, got ${arrayBuffer.byteLength}`
    );
  }
  const sx = new Float32Array(arrayBuffer, 16, count);
  const sy = new Float32Array(arrayBuffer, 16 + count * 4, count);
  const sz = new Float32Array(arrayBuffer, 16 + count * 8, count);
  return { count, sx, sy, sz };
}
