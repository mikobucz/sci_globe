// High-Performance Zero-Copy Canvas Renderer for sci_globe (3D Globe)

export const GLOBE_RADIUS = 660;

export function getGlobeRadius(state) {
  return (state && state.params && state.params.globeRadius) ? state.params.globeRadius : GLOBE_RADIUS;
}

export function projectSphere(sx, sy, sz, globeRotation, camera, globeRadius = GLOBE_RADIUS) {
  const cosY = Math.cos(globeRotation.y);
  const sinY = Math.sin(globeRotation.y);
  const x1 = sx * cosY - sz * sinY;
  const z1 = sx * sinY + sz * cosY;

  const cosX = Math.cos(globeRotation.x);
  const sinX = Math.sin(globeRotation.x);
  const y2 = sy * cosX - z1 * sinX;
  const z2 = sy * sinX + z1 * cosX;

  const r = globeRadius * camera.scale;
  return {
    x: camera.x + x1 * r,
    y: camera.y - y2 * r,
    depth: z2,
    rPx: r,
  };
}

/**
 * Inverse projection from 2D screen point onto front hemisphere of S^2
 */
export function unprojectScreenToSphere(clientX, clientY, globeRotation, camera, globeRadius = GLOBE_RADIUS) {
  const r = globeRadius * camera.scale;
  let x1 = (clientX - camera.x) / r;
  let y2 = -(clientY - camera.y) / r;
  const sq = x1 * x1 + y2 * y2;
  let z2 = 0;
  if (sq > 1.0) {
    const inv = 1.0 / Math.sqrt(sq);
    x1 *= inv;
    y2 *= inv;
  } else {
    z2 = Math.sqrt(1.0 - sq);
  }

  const cosX = Math.cos(globeRotation.x);
  const sinX = Math.sin(globeRotation.x);
  const sy = y2 * cosX + z2 * sinX;
  const z1 = -y2 * sinX + z2 * cosX;

  const cosY = Math.cos(globeRotation.y);
  const sinY = Math.sin(globeRotation.y);
  const sx = x1 * cosY + z1 * sinY;
  const sz = -x1 * sinY + z1 * cosY;

  return { sx, sy, sz };
}

const DEPTH_BUCKETS = 1024;
const TWO_PI = Math.PI * 2;
const DEG_TO_RAD = Math.PI / 180;

// Precomputed unit-circle tables for the cartographic graticule (lat -60..60 step 30, lon 0..360 step 6)
const GRATICULE_LAT_COUNT = 5;
const GRATICULE_LAT_COS = new Float64Array(GRATICULE_LAT_COUNT);
const GRATICULE_LAT_SIN = new Float64Array(GRATICULE_LAT_COUNT);
for (let i = 0; i < GRATICULE_LAT_COUNT; i++) {
  const radLat = (-60 + i * 30) * DEG_TO_RAD;
  GRATICULE_LAT_COS[i] = Math.cos(radLat);
  GRATICULE_LAT_SIN[i] = Math.sin(radLat);
}

const GRATICULE_LON_COUNT = 61;
const GRATICULE_LON_COS = new Float64Array(GRATICULE_LON_COUNT);
const GRATICULE_LON_SIN = new Float64Array(GRATICULE_LON_COUNT);
for (let j = 0; j < GRATICULE_LON_COUNT; j++) {
  const radLon = (j * 6) * DEG_TO_RAD;
  GRATICULE_LON_COS[j] = Math.cos(radLon);
  GRATICULE_LON_SIN[j] = Math.sin(radLon);
}

const shortTitleCache = new WeakMap();

function getShortTitle(node) {
  const title = node.title;
  if (title.length <= 26) return title;
  const cached = shortTitleCache.get(node);
  if (cached && cached.title === title) return cached.short;
  const short = title.substring(0, 24) + '...';
  shortTitleCache.set(node, { title, short });
  return short;
}

export class AtlasRenderer {
  constructor(canvas) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d');
    this.projX = new Float32Array(0);
    this.projY = new Float32Array(0);
    this.projDepth = new Float32Array(0);
    this.order = new Int32Array(0);
    this.bucketCounts = new Int32Array(DEPTH_BUCKETS);
    this.bucketOffsets = new Int32Array(DEPTH_BUCKETS);
    this.connectedSet = new Set();
    this.lastRenderedCount = 0;
  }

  resize() {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    this.canvas.width = window.innerWidth * dpr;
    this.canvas.height = window.innerHeight * dpr;
    this.ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }

  ensureCapacity(n) {
    if (this.projX.length < n) {
      this.projX = new Float32Array(n);
      this.projY = new Float32Array(n);
      this.projDepth = new Float32Array(n);
      this.order = new Int32Array(n);
    }
  }

  /**
   * Zero-allocation O(N) counting/bucket sort over projDepth in [-1.0, 1.0],
   * clamping out-of-range depths cleanly while preserving back-to-front order.
   */
  sortNodesByDepth(n) {
    const depths = this.projDepth;
    const counts = this.bucketCounts;
    const offsets = this.bucketOffsets;
    const ord = this.order;
    const halfBuckets = DEPTH_BUCKETS * 0.5;
    const maxBucket = DEPTH_BUCKETS - 1;

    counts.fill(0);
    for (let i = 0; i < n; i++) {
      let b = ((depths[i] + 1.0) * halfBuckets) | 0;
      if (b < 0) b = 0;
      else if (b > maxBucket) b = maxBucket;
      counts[b]++;
    }

    let acc = 0;
    for (let b = 0; b < DEPTH_BUCKETS; b++) {
      offsets[b] = acc;
      acc += counts[b];
    }

    for (let i = 0; i < n; i++) {
      let b = ((depths[i] + 1.0) * halfBuckets) | 0;
      if (b < 0) b = 0;
      else if (b > maxBucket) b = maxBucket;
      ord[offsets[b]++] = i;
    }
  }

  render(bridge, views, state) {
    const ctx = this.ctx;
    ctx.clearRect(0, 0, window.innerWidth, window.innerHeight);
    this.renderGlobe(bridge, views, state);
  }

  renderGlobe(bridge, views, state) {
    const ctx = this.ctx;
    const { camera, globeRotation, params, hoveredNode, selectedNode } = state;
    const cx = camera.x;
    const cy = camera.y;
    const cameraScale = camera.scale;
    const globeRadius = params.globeRadius || GLOBE_RADIUS;
    const r = globeRadius * cameraScale;
    const cosY = Math.cos(globeRotation.y);
    const sinY = Math.sin(globeRotation.y);
    const cosX = Math.cos(globeRotation.x);
    const sinX = Math.sin(globeRotation.x);
    const n = views.count;
    this.ensureCapacity(n);
    const projX = this.projX;
    const projY = this.projY;
    const projDepth = this.projDepth;

    // 1. Planet body & cartographic graticule
    ctx.save();
    const globeGrad = ctx.createRadialGradient(
      cx - r * 0.3,
      cy - r * 0.3,
      r * 0.1,
      cx,
      cy,
      r
    );
    globeGrad.addColorStop(0, '#151922');
    globeGrad.addColorStop(0.85, '#0d1015');
    globeGrad.addColorStop(1, '#080a0d');

    ctx.fillStyle = globeGrad;
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, TWO_PI);
    ctx.fill();

    ctx.strokeStyle = '#1d222d';
    ctx.lineWidth = 1;
    for (let i = 0; i < GRATICULE_LAT_COUNT; i++) {
      ctx.beginPath();
      const cosLat = GRATICULE_LAT_COS[i];
      const sinLat = GRATICULE_LAT_SIN[i];
      let penDown = false;
      for (let j = 0; j < GRATICULE_LON_COUNT; j++) {
        const sx = cosLat * GRATICULE_LON_SIN[j];
        const sz = cosLat * GRATICULE_LON_COS[j];
        const x1 = sx * cosY - sz * sinY;
        const z1 = sx * sinY + sz * cosY;
        const z2 = sinLat * sinX + z1 * cosX;
        if (z2 > 0) {
          const y2 = sinLat * cosX - z1 * sinX;
          const gx = cx + x1 * r;
          const gy = cy - y2 * r;
          if (!penDown) {
            ctx.moveTo(gx, gy);
            penDown = true;
          } else {
            ctx.lineTo(gx, gy);
          }
        } else {
          penDown = false;
        }
      }
      ctx.stroke();
    }

    ctx.strokeStyle = '#2d3342';
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, TWO_PI);
    ctx.stroke();
    ctx.restore();

    // Project all nodes from Wasm SoA buffers
    const sxArr = views.sx;
    const syArr = views.sy;
    const szArr = views.sz;
    const rArr = views.r;

    for (let i = 0; i < n; i++) {
      const sx = sxArr[i];
      const sy = syArr[i];
      const sz = szArr[i];
      const x1 = sx * cosY - sz * sinY;
      const z1 = sx * sinY + sz * cosY;
      const y2 = sy * cosX - z1 * sinX;
      const z2 = sy * sinX + z1 * cosX;

      projX[i] = cx + x1 * r;
      projY[i] = cy - y2 * r;
      projDepth[i] = z2;
    }

    // 2. Citation edges on sphere
    const active = selectedNode || hoveredNode;
    if (params.showAllLines) {
      ctx.strokeStyle = '#1c212c';
      ctx.lineWidth = 0.8;
      ctx.beginPath();
      const edges = bridge.edges;
      for (let i = 0; i < edges.length; i++) {
        const u = edges[i].uIdx;
        const v = edges[i].vIdx;
        if (projDepth[u] > 0 && projDepth[v] > 0) {
          ctx.moveTo(projX[u], projY[u]);
          ctx.lineTo(projX[v], projY[v]);
        }
      }
      ctx.stroke();
    }

    const connectedSet = this.connectedSet;
    connectedSet.clear();
    if (active) {
      const aIdx = active.idx;
      const ax = projX[aIdx];
      const ay = projY[aIdx];
      const aDepth = projDepth[aIdx];
      const connections = active.connections;
      const nodeMap = bridge.nodeMap;

      ctx.strokeStyle = active.color;
      ctx.lineWidth = 2.0;
      for (let k = 0; k < connections.length; k++) {
        const cid = connections[k];
        const t = nodeMap.get(cid);
        if (!t) continue;
        const tIdx = t.idx;
        connectedSet.add(tIdx);
        if (aDepth > -0.2 || projDepth[tIdx] > -0.2) {
          const tx = projX[tIdx];
          const ty = projY[tIdx];
          ctx.beginPath();
          ctx.moveTo(ax, ay);
          ctx.quadraticCurveTo((ax + tx) * 0.5, (ay + ty) * 0.5, tx, ty);
          ctx.stroke();
        }
      }
    }

    // 3. Depth-sorted nodes
    this.lastRenderedCount = n;
    if (n > 0) {
      this.sortNodesByDepth(n);
    }
    const ord = this.order;

    const activeFieldId = state.activeFieldId || null;
    const nodes = bridge.nodes;
    let currentAlpha = 1.0;
    let currentFillStyle = '';
    let currentStrokeStyle = '';
    let currentLineWidth = -1;
    let currentFontSize = -1;
    let labelAlignSet = false;

    for (let k = 0; k < n; k++) {
      const idx = ord[k];
      const node = nodes[idx];
      const px = projX[idx];
      const py = projY[idx];
      const depth = projDepth[idx];
      const nr = rArr[idx];

      const isHovered = hoveredNode === node;
      const isSelected = selectedNode === node;
      const isConnected = connectedSet.has(idx);
      const matchesField = !activeFieldId || node.field_id === activeFieldId;

      const isVisibleFront = depth > -0.05;
      let alpha = isVisibleFront ? 1.0 : 0.12;
      if (active && !isHovered && !isSelected && !isConnected) {
        alpha *= 0.25;
      } else if (activeFieldId && !matchesField) {
        alpha *= 0.14;
      }

      if (alpha !== currentAlpha) {
        ctx.globalAlpha = alpha;
        currentAlpha = alpha;
      }

      const rad = Math.max(3.0, nr * cameraScale);
      ctx.beginPath();
      ctx.arc(px, py, rad, 0, TWO_PI);
      const nodeColor = node.color;
      if (nodeColor !== currentFillStyle) {
        ctx.fillStyle = nodeColor;
        currentFillStyle = nodeColor;
      }
      ctx.fill();

      if (currentLineWidth !== 1.0) {
        ctx.lineWidth = 1.0;
        currentLineWidth = 1.0;
      }
      const strokeColor = isSelected
        ? '#ffffff'
        : isHovered
        ? '#58a6ff'
        : '#080a0d';
      if (strokeColor !== currentStrokeStyle) {
        ctx.strokeStyle = strokeColor;
        currentStrokeStyle = strokeColor;
      }
      ctx.stroke();

      const isGiant = nr >= 22.0 && matchesField;
      if (isVisibleFront && (isGiant || isHovered || isSelected || isConnected)) {
        const fontSize = isGiant
          ? Math.max(10, Math.min(14, rad * 0.45))
          : 11;
        if (fontSize !== currentFontSize) {
          ctx.font = `${fontSize}px Georgia, serif`;
          currentFontSize = fontSize;
        }
        if (!labelAlignSet) {
          ctx.textAlign = 'center';
          ctx.textBaseline = 'top';
          labelAlignSet = true;
        }
        if (currentFillStyle !== '#ffffff') {
          ctx.fillStyle = '#ffffff';
          currentFillStyle = '#ffffff';
        }
        if (currentStrokeStyle !== '#0e1013') {
          ctx.strokeStyle = '#0e1013';
          currentStrokeStyle = '#0e1013';
        }
        if (currentLineWidth !== 2.5) {
          ctx.lineWidth = 2.5;
          currentLineWidth = 2.5;
        }

        const title = getShortTitle(node);
        const labelY = py + rad + 3;
        ctx.strokeText(title, px, labelY);
        ctx.fillText(title, px, labelY);
      }
    }

    if (currentAlpha !== 1.0) {
      ctx.globalAlpha = 1.0;
    }
  }
}

