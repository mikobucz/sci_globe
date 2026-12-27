//! Spherical 3D Riemann Tangent Dynamics on Unit Sphere S^2 (R = 1.0).
//! Implements true Great-Circle Geodesic tangent forces (eliminating antipodal dead-zones),
//! dynamic SO(3)-invariant field cohesion, tangent plane velocity projection,
//! angular speed clamping (<= 0.02 rad/step), momentum damping (0.85), and XPBD circle packing.

use crate::engine::SimParams;
use crate::pbd::resolve_collisions_3d;
#[cfg(not(target_arch = "wasm32"))]
use crate::pbd::resolve_collisions_3d_timed;
use crate::spatial_grid::SpatialGrid3D;
use std::cell::RefCell;

thread_local! {
    static INV_MASS_DEG_SCRATCH: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// Fast minimax approximation to `acos(x)` for `x in [-1, 1]`.
/// Uses Eberly's cubic polynomial times `sqrt(1 - |x|)` with symmetry for negative inputs.
/// Max error is ~6.7e-5 rad.
#[inline(always)]
fn fast_acos(x: f32) -> f32 {
    let negate = x < 0.0;
    let ax = x.abs().min(1.0);
    let mut ret = -0.0187293;
    ret = ret * ax + 0.0742610;
    ret = ret * ax - 0.2121144;
    ret = ret * ax + std::f32::consts::FRAC_PI_2;
    ret *= (1.0 - ax).sqrt();
    if negate {
        std::f32::consts::PI - ret
    } else {
        ret
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Default)]
pub struct StepTimings {
    pub anchors_cohesion_us: f64,
    pub nebula_repulsion_us: f64,
    pub citation_springs_us: f64,
    pub riemann_integration_us: f64,
    pub grid_rebuild_us: f64,
    pub pbd_collisions_us: f64,
}

/// Computes unit tangent vector on T_p S^2 pointing along the shortest great-circle arc from `p` to `q`,
/// together with the geodesic angle theta in [0, pi].
#[inline]
fn geodesic_tangent(px: f32, py: f32, pz: f32, qx: f32, qy: f32, qz: f32) -> (f32, f32, f32, f32) {
    let dot = (px * qx + py * qy + pz * qz).clamp(-1.0, 1.0);
    let theta = fast_acos(dot);
    // Project q onto tangent plane at p: t = q - p * (p . q)
    let mut tx = qx - px * dot;
    let mut ty = qy - py * dot;
    let mut tz = qz - pz * dot;
    let t_len = (tx * tx + ty * ty + tz * tz).sqrt();
    if t_len > 1e-5 {
        let inv = 1.0 / t_len;
        tx *= inv;
        ty *= inv;
        tz *= inv;
    } else {
        tx = 0.0;
        ty = 0.0;
        tz = 0.0;
    }
    (tx, ty, tz, theta)
}

/// O(N) Isotropic C1-Smooth Inter-field Spherical Nebula Repulsion via compact active-cell
/// field-density grid. Eliminates empty-cell scanning, L1-unfriendly cell-major field strides,
/// and redundant per-node neighbor-cell queries/divisions using per-(active_cell, field)
/// pre-filtered SoA foreign-centroid slices and a branchless 4-wide vectorizable kernel.
#[allow(clippy::too_many_arguments)]
fn apply_nebula_repulsion(
    sx: &[f32],
    sy: &[f32],
    sz: &[f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    field_idx: &[u16],
    nebula_grid: &mut SpatialGrid3D,
    nebula_repulsion: f32,
    nebula_cutoff: f32,
    temperature: f32,
    dragged_idx: i32,
) {
    let rep_scale = nebula_repulsion * 0.00035 * temperature;
    let r_cut = nebula_cutoff.clamp(0.05, 1.2);
    let r_cut_sq = r_cut * r_cut;
    let inv_r_cut = 1.0 / r_cut;

    nebula_grid.build_field_density(sx, sy, sz, field_idx);

    let num_active = nebula_grid.active_cells.len();
    let num_fields = nebula_grid.slot_to_field.len();
    if num_active == 0 || num_fields <= 1 {
        // Single-field or empty graph has zero inter-field repulsion.
        return;
    }

    let cell_size = nebula_grid.cell_size();
    let dim_i = nebula_grid.dim as i32;
    let search_radius = ((r_cut / cell_size).ceil() as i32).clamp(1, dim_i - 1);
    nebula_grid.build_active_neighbors(search_radius);

    if nebula_grid.foreign_centroids.len() < num_active {
        nebula_grid.foreign_centroids.resize(num_active, [0.0; 4]);
    }

    // Borrow disjoint fields of nebula_grid for zero-allocation inner loops.
    let active_tot = &nebula_grid.active_tot;
    let active_field_mask = &nebula_grid.active_field_mask;
    let slot_to_field = &nebula_grid.slot_to_field;
    let field_cell_sums = &nebula_grid.field_cell_sums;
    let group_offsets = &nebula_grid.group_offsets;
    let grouped_nodes = &nebula_grid.grouped_nodes;
    let neighbor_offsets = &nebula_grid.neighbor_offsets;
    let neighbor_active = &nebula_grid.neighbor_active;
    let foreign_centroids = &mut nebula_grid.foreign_centroids[..num_active];
    let local_fx = &mut nebula_grid.local_fx;
    let local_fy = &mut nebula_grid.local_fy;
    let local_fz = &mut nebula_grid.local_fz;
    let local_fw = &mut nebula_grid.local_fw;

    for slot in 0..num_fields {
        let f = slot_to_field[slot] as usize;
        let f_bit = 1u32 << f;
        let field_base = slot * num_active;
        let fld_slice = &field_cell_sums[field_base..field_base + num_active];

        // 1. Precompute foreign centroids and scaled weights once per active cell for this field.
        for b in 0..num_active {
            let mask_b = active_field_mask[b];
            if (mask_b & !f_bit) == 0 {
                foreign_centroids[b] = [0.0; 4];
                continue;
            }
            let tot = active_tot[b];
            if (mask_b & f_bit) == 0 {
                let foreign_cnt = tot[3];
                if foreign_cnt > 0.5 {
                    let inv_cnt = 1.0 / foreign_cnt;
                    foreign_centroids[b] = [
                        tot[0] * inv_cnt,
                        tot[1] * inv_cnt,
                        tot[2] * inv_cnt,
                        rep_scale * foreign_cnt,
                    ];
                } else {
                    foreign_centroids[b] = [0.0; 4];
                }
            } else {
                let fld = fld_slice[b];
                let foreign_cnt = tot[3] - fld[3];
                if foreign_cnt > 0.5 {
                    let inv_cnt = 1.0 / foreign_cnt;
                    foreign_centroids[b] = [
                        (tot[0] - fld[0]) * inv_cnt,
                        (tot[1] - fld[1]) * inv_cnt,
                        (tot[2] - fld[2]) * inv_cnt,
                        rep_scale * foreign_cnt,
                    ];
                } else {
                    foreign_centroids[b] = [0.0; 4];
                }
            }
        }

        // 2. Process each active cell that contains at least one node of field `f`.
        for a in 0..num_active {
            if (active_field_mask[a] & f_bit) == 0 {
                continue;
            }

            let g = field_base + a;
            let g_start = group_offsets[g] as usize;
            let g_end = group_offsets[g + 1] as usize;
            if g_start == g_end {
                continue;
            }
            let nodes = &grouped_nodes[g_start..g_end];

            // Compute tight AABB for ONLY the nodes of field `f` in active cell `a`.
            let first_i = nodes[0] as usize;
            let mut mn_x = sx[first_i];
            let mut mn_y = sy[first_i];
            let mut mn_z = sz[first_i];
            let mut mx_x = mn_x;
            let mut mx_y = mn_y;
            let mut mx_z = mn_z;
            for &node_u32 in &nodes[1..] {
                let idx = node_u32 as usize;
                let x = sx[idx];
                let y = sy[idx];
                let z = sz[idx];
                if x < mn_x { mn_x = x; } else if x > mx_x { mx_x = x; }
                if y < mn_y { mn_y = y; } else if y > mx_y { mx_y = y; }
                if z < mn_z { mn_z = z; } else if z > mx_z { mx_z = z; }
            }

            local_fx.clear();
            local_fy.clear();
            local_fz.clear();
            local_fw.clear();

            // Gather only active neighbor cells with foreign nodes reachable from this group's tight AABB.
            let nb_start = neighbor_offsets[a] as usize;
            let nb_end = neighbor_offsets[a + 1] as usize;
            for &b_u32 in &neighbor_active[nb_start..nb_end] {
                let fc = foreign_centroids[b_u32 as usize];
                if fc[3] <= 0.0 {
                    continue;
                }
                let fx = fc[0];
                let fy = fc[1];
                let fz = fc[2];
                let ex = (mn_x - fx).max(0.0).max(fx - mx_x);
                let ey = (mn_y - fy).max(0.0).max(fy - mx_y);
                let ez = (mn_z - fz).max(0.0).max(fz - mx_z);
                if ex * ex + ey * ey + ez * ez >= r_cut_sq {
                    continue;
                }
                local_fx.push(fx);
                local_fy.push(fy);
                local_fz.push(fz);
                local_fw.push(fc[3]);
            }

            let local_len = local_fx.len();
            if local_len == 0 {
                continue;
            }

            // Pad to a multiple of 4 with zero-weight far dummy entries so the 4-wide loop has no tail branch.
            let padded_len = (local_len + 3) & !3;
            local_fx.resize(padded_len, 10.0);
            local_fy.resize(padded_len, 10.0);
            local_fz.resize(padded_len, 10.0);
            local_fw.resize(padded_len, 0.0);

            let lfx = &local_fx[..padded_len];
            let lfy = &local_fy[..padded_len];
            let lfz = &local_fz[..padded_len];
            let lfw = &local_fw[..padded_len];

            // 3. Apply exact C1-smooth repulsion to all nodes in (slot, a) via branchless 4-wide loop.
            for &node_u32 in nodes {
                let i = node_u32 as usize;
                if (i as i32) == dragged_idx {
                    continue;
                }
                let ax = sx[i];
                let ay = sy[i];
                let az = sz[i];
                let mut dvx = 0.0f32;
                let mut dvy = 0.0f32;
                let mut dvz = 0.0f32;

                let mut c = 0;
                while c < padded_len {
                    let mut acc_x = [0.0f32; 4];
                    let mut acc_y = [0.0f32; 4];
                    let mut acc_z = [0.0f32; 4];
                    for lane in 0..4 {
                        let idx = c + lane;
                        let dx = lfx[idx] - ax;
                        let dy = lfy[idx] - ay;
                        let dz = lfz[idx] - az;
                        let chord_sq = dx * dx + dy * dy + dz * dz;
                        let active = (chord_sq < r_cut_sq) & (chord_sq > 1e-6);
                        let safe_sq = if active { chord_sq } else { 1.0 };
                        let dist = safe_sq.sqrt();
                        let q = 1.0 - dist * inv_r_cut;
                        let w_masked = if active { lfw[idx] } else { 0.0 };
                        let factor = (w_masked * q * q) / (safe_sq + 0.05 * dist);
                        acc_x[lane] = dx * factor;
                        acc_y[lane] = dy * factor;
                        acc_z[lane] = dz * factor;
                    }
                    dvx -= (acc_x[0] + acc_x[1]) + (acc_x[2] + acc_x[3]);
                    dvy -= (acc_y[0] + acc_y[1]) + (acc_y[2] + acc_y[3]);
                    dvz -= (acc_z[0] + acc_z[1]) + (acc_z[2] + acc_z[3]);
                    c += 4;
                }

                svx[i] += dvx;
                svy[i] += dvy;
                svz[i] += dvz;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn step_3d(
    sx: &mut [f32],
    sy: &mut [f32],
    sz: &mut [f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    r: &[f32],
    mass: &[f32],
    inv_mass: &[f32],
    deg_factor: &[f32],
    anchor_sx: &[f32],
    anchor_sy: &[f32],
    anchor_sz: &[f32],
    field_idx: &[u16],
    edge_u: &[u32],
    edge_v: &[u32],
    edge_weight: &[f32],
    edge_is_cross: &[u8],
    grid: &mut SpatialGrid3D,
    nebula_grid: &mut SpatialGrid3D,
    params: &SimParams,
    globe_radius: f32,
    temperature: f32,
    dragged_idx: i32,
) {
    step_3d_impl(
        sx,
        sy,
        sz,
        svx,
        svy,
        svz,
        r,
        mass,
        inv_mass,
        deg_factor,
        anchor_sx,
        anchor_sy,
        anchor_sz,
        field_idx,
        edge_u,
        edge_v,
        edge_weight,
        edge_is_cross,
        grid,
        nebula_grid,
        params,
        globe_radius,
        temperature,
        dragged_idx,
        #[cfg(not(target_arch = "wasm32"))]
        None,
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
pub fn step_3d_timed(
    sx: &mut [f32],
    sy: &mut [f32],
    sz: &mut [f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    r: &[f32],
    mass: &[f32],
    inv_mass: &[f32],
    deg_factor: &[f32],
    anchor_sx: &[f32],
    anchor_sy: &[f32],
    anchor_sz: &[f32],
    field_idx: &[u16],
    edge_u: &[u32],
    edge_v: &[u32],
    edge_weight: &[f32],
    edge_is_cross: &[u8],
    grid: &mut SpatialGrid3D,
    nebula_grid: &mut SpatialGrid3D,
    params: &SimParams,
    globe_radius: f32,
    temperature: f32,
    dragged_idx: i32,
    timings: &mut StepTimings,
) {
    step_3d_impl(
        sx,
        sy,
        sz,
        svx,
        svy,
        svz,
        r,
        mass,
        inv_mass,
        deg_factor,
        anchor_sx,
        anchor_sy,
        anchor_sz,
        field_idx,
        edge_u,
        edge_v,
        edge_weight,
        edge_is_cross,
        grid,
        nebula_grid,
        params,
        globe_radius,
        temperature,
        dragged_idx,
        Some(timings),
    );
}

#[allow(clippy::too_many_arguments)]
fn step_3d_impl(
    sx: &mut [f32],
    sy: &mut [f32],
    sz: &mut [f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    r: &[f32],
    mass: &[f32],
    inv_mass: &[f32],
    deg_factor: &[f32],
    anchor_sx: &[f32],
    anchor_sy: &[f32],
    anchor_sz: &[f32],
    field_idx: &[u16],
    edge_u: &[u32],
    edge_v: &[u32],
    edge_weight: &[f32],
    edge_is_cross: &[u8],
    grid: &mut SpatialGrid3D,
    nebula_grid: &mut SpatialGrid3D,
    params: &SimParams,
    globe_radius: f32,
    temperature: f32,
    dragged_idx: i32,
    #[cfg(not(target_arch = "wasm32"))] mut timings: Option<&mut StepTimings>,
) {
    let n = sx.len();
    if n == 0 {
        return;
    }

    #[cfg(not(target_arch = "wasm32"))]
    let t0 = timings.as_ref().map(|_| std::time::Instant::now());

    // Compute dynamic spherical centroids per field (SO(3) rotationally invariant!)
    const MAX_FIELDS: usize = 32;
    let mut cx_sum = [0.0f32; MAX_FIELDS];
    let mut cy_sum = [0.0f32; MAX_FIELDS];
    let mut cz_sum = [0.0f32; MAX_FIELDS];
    let mut c_count = [0u32; MAX_FIELDS];

    if params.subfield_cohesion > 0.0 {
        for i in 0..n {
            let f = (field_idx[i] as usize) & (MAX_FIELDS - 1);
            cx_sum[f] += sx[i];
            cy_sum[f] += sy[i];
            cz_sum[f] += sz[i];
            c_count[f] += 1;
        }
        for f in 0..MAX_FIELDS {
            if c_count[f] > 0 {
                let inv_len = 1.0 / (cx_sum[f] * cx_sum[f] + cy_sum[f] * cy_sum[f] + cz_sum[f] * cz_sum[f])
                    .sqrt()
                    .max(1e-5);
                cx_sum[f] *= inv_len;
                cy_sum[f] *= inv_len;
                cz_sum[f] *= inv_len;
            }
        }
    }

    // 1. Geodesic Territorial Anchors & Geodesic Dynamic Spherical Cohesion
    let k_anchor = 0.0035 * params.anchor_strength * temperature;
    let k_cohesion = 0.0028 * params.subfield_cohesion * temperature;

    for i in 0..n {
        if (i as i32) == dragged_idx {
            continue;
        }
        let px = sx[i];
        let py = sy[i];
        let pz = sz[i];

        if params.anchor_strength > 0.0 {
            let (tx, ty, tz, theta) =
                geodesic_tangent(px, py, pz, anchor_sx[i], anchor_sy[i], anchor_sz[i]);
            let f_mag = theta * k_anchor;
            svx[i] += tx * f_mag;
            svy[i] += ty * f_mag;
            svz[i] += tz * f_mag;
        }

        if params.subfield_cohesion > 0.0 {
            let f = (field_idx[i] as usize) & (MAX_FIELDS - 1);
            if c_count[f] > 1 {
                let (tx, ty, tz, theta) =
                    geodesic_tangent(px, py, pz, cx_sum[f], cy_sum[f], cz_sum[f]);
                let f_mag = theta * k_cohesion;
                svx[i] += tx * f_mag;
                svy[i] += ty * f_mag;
                svz[i] += tz * f_mag;
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    let t1 = if let (Some(t), Some(tm)) = (t0, timings.as_deref_mut()) {
        tm.anchors_cohesion_us += t.elapsed().as_secs_f64() * 1e6;
        Some(std::time::Instant::now())
    } else {
        None
    };

    // 2. O(N) Isotropic C1-Smooth Inter-field Spherical Nebula Repulsion via Field-Density Grid
    if params.nebula_repulsion > 0.0 {
        apply_nebula_repulsion(
            sx,
            sy,
            sz,
            svx,
            svy,
            svz,
            field_idx,
            nebula_grid,
            params.nebula_repulsion,
            params.nebula_cutoff,
            temperature,
            dragged_idx,
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    let t2 = if let (Some(t), Some(tm)) = (t1, timings.as_deref_mut()) {
        tm.nebula_repulsion_us += t.elapsed().as_secs_f64() * 1e6;
        Some(std::time::Instant::now())
    } else {
        None
    };

    // 3. True Great-Circle Geodesic Hooke Citation Springs (with Degree Normalization)
    let inv_globe = 1.0 / globe_radius;
    let k_spring = params.spring_stiffness * temperature * 0.38;
    let m = edge_u.len();

    if m > 0 {
        INV_MASS_DEG_SCRATCH.with(|cell| {
            let mut inv_mass_deg = cell.borrow_mut();
            if inv_mass_deg.len() < n {
                inv_mass_deg.resize(n, 0.0);
            }
            for i in 0..n {
                inv_mass_deg[i] = deg_factor[i] / (mass[i] * 0.1 + 1.0);
            }

            for e in 0..m {
                let u = edge_u[e] as usize;
                let v = edge_v[e] as usize;

                let ux = sx[u];
                let uy = sy[u];
                let uz = sz[u];
                let vx_pos = sx[v];
                let vy_pos = sy[v];
                let vz_pos = sz[v];

                let dot = (ux * vx_pos + uy * vy_pos + uz * vz_pos).clamp(-1.0, 1.0);
                let ang_dist = fast_acos(dot);
                let target_ang = (r[u] + r[v] + params.spring_gap) * inv_globe;

                if ang_dist > target_ang {
                    let stretch = ang_dist - target_ang;
                    let w = if edge_is_cross[e] != 0 {
                        edge_weight[e] * params.bridge_mult
                    } else {
                        edge_weight[e]
                    };
                    let force = stretch * k_spring * w;

                    let inv_u = inv_mass_deg[u];
                    let inv_v = inv_mass_deg[v];

                    // Tangent direction at u toward v: t_u = v - u * dot
                    let tux = vx_pos - ux * dot;
                    let tuy = vy_pos - uy * dot;
                    let tuz = vz_pos - uz * dot;
                    let tu_len = (tux * tux + tuy * tuy + tuz * tuz).sqrt();

                    if tu_len > 1e-5 {
                        let inv_tu = 1.0 / tu_len;
                        if (u as i32) != dragged_idx {
                            let fu = force * inv_u * inv_tu;
                            svx[u] += tux * fu;
                            svy[u] += tuy * fu;
                            svz[u] += tuz * fu;
                        }
                        if (v as i32) != dragged_idx {
                            // Tangent direction at v toward u: t_v = u - v * dot
                            let tvx = ux - vx_pos * dot;
                            let tvy = uy - vy_pos * dot;
                            let tvz = uz - vz_pos * dot;
                            let fv = force * inv_v * inv_tu; // |t_v| == |t_u| = sin(theta)
                            svx[v] += tvx * fv;
                            svy[v] += tvy * fv;
                            svz[v] += tvz * fv;
                        }
                    }
                }
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    let t3 = if let (Some(t), Some(tm)) = (t2, timings.as_deref_mut()) {
        tm.citation_springs_us += t.elapsed().as_secs_f64() * 1e6;
        Some(std::time::Instant::now())
    } else {
        None
    };

    // 4. Riemann Tangent Projection, Speed Clamping (<= 0.02 rad/step), Damping (0.85), Normalization
    for i in 0..n {
        if (i as i32) == dragged_idx {
            continue;
        }

        let px = sx[i];
        let py = sy[i];
        let pz = sz[i];

        // Project velocity onto tangent plane T_x S^2: v_tangent = v - x * (v . x)
        let v_dot_x = svx[i] * px + svy[i] * py + svz[i] * pz;
        let mut vx = svx[i] - px * v_dot_x;
        let mut vy = svy[i] - py * v_dot_x;
        let mut vz = svz[i] - pz * v_dot_x;

        // Angular velocity limit <= 0.02 rad/step
        let spd = (vx * vx + vy * vy + vz * vz).sqrt();
        if spd > 0.02 {
            let scale = 0.02 / spd;
            vx *= scale;
            vy *= scale;
            vz *= scale;
        }

        let nx = px + vx;
        let ny = py + vy;
        let nz = pz + vz;

        // Momentum damping 0.85
        svx[i] = vx * 0.85;
        svy[i] = vy * 0.85;
        svz[i] = vz * 0.85;

        // Normalize back to unit sphere S^2
        let inv_len = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
        sx[i] = nx * inv_len;
        sy[i] = ny * inv_len;
        sz[i] = nz * inv_len;
    }

    #[cfg(not(target_arch = "wasm32"))]
    if let (Some(t), Some(tm)) = (t3, timings.as_deref_mut()) {
        tm.riemann_integration_us += t.elapsed().as_secs_f64() * 1e6;
    }

    // 5. O(N) 3D Voxel Grid XPBD Circle Packing
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(tm) = timings {
        resolve_collisions_3d_timed(
            sx,
            sy,
            sz,
            svx,
            svy,
            svz,
            r,
            inv_mass,
            field_idx,
            grid,
            globe_radius,
            params.collision_margin,
            params.ghost_annealing,
            temperature,
            dragged_idx,
            &mut tm.grid_rebuild_us,
            &mut tm.pbd_collisions_us,
        );
        return;
    }

    resolve_collisions_3d(
        sx,
        sy,
        sz,
        svx,
        svy,
        svz,
        r,
        inv_mass,
        field_idx,
        grid,
        globe_radius,
        params.collision_margin,
        params.ghost_annealing,
        temperature,
        dragged_idx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord_dist(ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32) -> f32 {
        let dx = ax - bx;
        let dy = ay - by;
        let dz = az - bz;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }

    fn assert_normalized_no_nan(sx: &[f32], sy: &[f32], sz: &[f32], svx: &[f32], svy: &[f32], svz: &[f32]) {
        for i in 0..sx.len() {
            assert!(!sx[i].is_nan() && !sy[i].is_nan() && !sz[i].is_nan(), "NaN in position at {}", i);
            assert!(!svx[i].is_nan() && !svy[i].is_nan() && !svz[i].is_nan(), "NaN in velocity at {}", i);
            let norm = (sx[i] * sx[i] + sy[i] * sy[i] + sz[i] * sz[i]).sqrt();
            assert!((norm - 1.0).abs() < 1e-5, "Node {} not on S^2: norm={}", i, norm);
        }
    }

    fn run_two_node_nebula_case(p1: [f32; 3], p2: [f32; 3], fields: [u16; 2]) -> (f32, f32) {
        let mut sx = vec![p1[0], p2[0]];
        let mut sy = vec![p1[1], p2[1]];
        let mut sz = vec![p1[2], p2[2]];
        let mut svx = vec![0.0, 0.0];
        let mut svy = vec![0.0, 0.0];
        let mut svz = vec![0.0, 0.0];
        let r = [0.01, 0.01];
        let mass = [1.0, 1.0];
        let inv_mass = [1.0, 1.0];
        let deg_factor = [1.0, 1.0];
        let mut grid = SpatialGrid3D::new(16);
        let mut nebula_grid = SpatialGrid3D::new(8);
        let params = SimParams {
            anchor_strength: 0.0,
            subfield_cohesion: 0.0,
            nebula_repulsion: 1.0,
            nebula_cutoff: 0.45,
            spring_stiffness: 0.0,
            collision_margin: 0.0,
            ..SimParams::default()
        };

        let dist_before = chord_dist(sx[0], sy[0], sz[0], sx[1], sy[1], sz[1]);
        step_3d(
            &mut sx,
            &mut sy,
            &mut sz,
            &mut svx,
            &mut svy,
            &mut svz,
            &r,
            &mass,
            &inv_mass,
            &deg_factor,
            &[p1[0], p2[0]],
            &[p1[1], p2[1]],
            &[p1[2], p2[2]],
            &fields,
            &[],
            &[],
            &[],
            &[],
            &mut grid,
            &mut nebula_grid,
            &params,
            400.0,
            1.0,
            -1,
        );
        assert_normalized_no_nan(&sx, &sy, &sz, &svx, &svy, &svz);
        let dist_after = chord_dist(sx[0], sy[0], sz[0], sx[1], sy[1], sz[1]);
        (dist_before, dist_after)
    }

    #[test]
    fn test_nebula_repulsion_field_density_grid() {
        // Two unit vectors within r_cut = 0.45 (chord distance ~ 0.2005)
        let p0 = [0.0_f32, 0.0, 1.0];
        let z1 = (1.0_f32 - 0.2 * 0.2).sqrt();
        let p1_close = [0.2_f32, 0.0, z1];

        // 1. Different fields within r_cut -> pushed apart
        let (d_before, d_after) = run_two_node_nebula_case(p0, p1_close, [0, 1]);
        assert!(
            d_after > d_before + 1e-6,
            "Expected different-field nodes within r_cut to repel: before={}, after={}",
            d_before,
            d_after
        );

        // 2. Same field within r_cut -> no nebula repulsion
        let (d_same_before, d_same_after) = run_two_node_nebula_case(p0, p1_close, [0, 0]);
        assert!(
            (d_same_after - d_same_before).abs() < 1e-6,
            "Expected same-field nodes not to repel: before={}, after={}",
            d_same_before,
            d_same_after
        );

        // 3. Different fields beyond r_cut (chord distance ~ 0.8944 > 0.45) -> no repulsion
        let p1_far = [0.8_f32, 0.0, 0.6];
        let (d_far_before, d_far_after) = run_two_node_nebula_case(p0, p1_far, [0, 1]);
        assert!(
            (d_far_after - d_far_before).abs() < 1e-6,
            "Expected nodes beyond r_cut not to repel: before={}, after={}",
            d_far_before,
            d_far_after
        );
    }

    /// Standalone reference implementation of the original dense 5x5x5 field-density
    /// nebula repulsion for strict numerical parity verification.
    #[allow(clippy::too_many_arguments)]
    fn reference_nebula_repulsion(
        sx: &[f32],
        sy: &[f32],
        sz: &[f32],
        svx: &mut [f32],
        svy: &mut [f32],
        svz: &mut [f32],
        field_idx: &[u16],
        dim: usize,
        nebula_repulsion: f32,
        nebula_cutoff: f32,
        temperature: f32,
        dragged_idx: i32,
    ) {
        let n = sx.len();
        if n == 0 || nebula_repulsion <= 0.0 {
            return;
        }
        let min_coord = -1.08_f32;
        let span = 2.16_f32;
        let cell_size = span / (dim as f32);
        let inv_cell_size = 1.0 / cell_size;
        let dim_i = dim as i32;
        let dim_sq = dim * dim;
        let total_cells = dim_sq * dim;

        let mut cell_tot = vec![[0.0_f32; 4]; total_cells];
        let mut cell_fld = vec![[0.0_f32; 4]; total_cells * 32];

        for i in 0..n {
            let x = sx[i];
            let y = sy[i];
            let z = sz[i];
            let cx = (((x - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
            let cy = (((y - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
            let cz = (((z - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
            let c_idx = cz * dim_sq + cy * dim + cx;
            let f = (field_idx[i] as usize) & 31;

            cell_tot[c_idx][0] += x;
            cell_tot[c_idx][1] += y;
            cell_tot[c_idx][2] += z;
            cell_tot[c_idx][3] += 1.0;

            let fld = &mut cell_fld[c_idx * 32 + f];
            fld[0] += x;
            fld[1] += y;
            fld[2] += z;
            fld[3] += 1.0;
        }

        let rep_scale = nebula_repulsion * 0.00035 * temperature;
        let r_cut = nebula_cutoff.clamp(0.05, 1.2);
        let r_cut_sq = r_cut * r_cut;
        let inv_r_cut = 1.0 / r_cut;
        let search_radius = ((r_cut / cell_size).ceil() as i32).clamp(1, dim_i - 1);

        for i in 0..n {
            if (i as i32) == dragged_idx {
                continue;
            }
            let ax = sx[i];
            let ay = sy[i];
            let az = sz[i];
            let fa = (field_idx[i] as usize) & 31;

            let cx_i = (((ax - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1);
            let cy_i = (((ay - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1);
            let cz_i = (((az - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1);

            let min_x = (cx_i - search_radius).max(0);
            let max_x = (cx_i + search_radius).min(dim_i - 1);
            let min_y = (cy_i - search_radius).max(0);
            let max_y = (cy_i + search_radius).min(dim_i - 1);
            let min_z = (cz_i - search_radius).max(0);
            let max_z = (cz_i + search_radius).min(dim_i - 1);

            for nz in min_z..=max_z {
                let z_offset = (nz as usize) * dim_sq;
                for ny in min_y..=max_y {
                    let yz_offset = z_offset + (ny as usize) * dim;
                    for nx in min_x..=max_x {
                        let c_idx = yz_offset + (nx as usize);
                        let tot = cell_tot[c_idx];
                        if tot[3] <= 0.0 {
                            continue;
                        }
                        let fld = cell_fld[c_idx * 32 + fa];
                        let foreign_cnt = tot[3] - fld[3];
                        if foreign_cnt <= 0.5 {
                            continue;
                        }
                        let inv_cnt = 1.0 / foreign_cnt;
                        let fx = (tot[0] - fld[0]) * inv_cnt;
                        let fy = (tot[1] - fld[1]) * inv_cnt;
                        let fz = (tot[2] - fld[2]) * inv_cnt;

                        let dx = fx - ax;
                        if dx.abs() >= r_cut {
                            continue;
                        }
                        let dy = fy - ay;
                        if dy.abs() >= r_cut {
                            continue;
                        }
                        let dz = fz - az;
                        if dz.abs() >= r_cut {
                            continue;
                        }
                        let chord_sq = dx * dx + dy * dy + dz * dz;
                        if chord_sq < r_cut_sq && chord_sq > 1e-6 {
                            let dist = chord_sq.sqrt();
                            let q = 1.0 - dist * inv_r_cut;
                            let push = rep_scale * foreign_cnt * (q * q) / (dist + 0.05);
                            svx[i] -= (dx / dist) * push;
                            svy[i] -= (dy / dist) * push;
                            svz[i] -= (dz / dist) * push;
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn test_nebula_repulsion_exact_parity_on_s2() {
        // Deterministic pseudo-random points on S^2 across sparse + high field IDs.
        let mut seed = 0x1234_5678u32;
        let mut next_f32 = || -> f32 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32) / ((1u32 << 24) as f32)
        };

        let n = 450;
        let field_palette: [u16; 10] = [0, 1, 3, 7, 12, 15, 19, 24, 31, 35]; // 35 wraps via & 31 -> 3
        let mut sx = Vec::with_capacity(n);
        let mut sy = Vec::with_capacity(n);
        let mut sz = Vec::with_capacity(n);
        let mut fields = Vec::with_capacity(n);

        for i in 0..n {
            let z = next_f32() * 2.0 - 1.0;
            let phi = next_f32() * std::f32::consts::TAU;
            let r_xy = (1.0 - z * z).max(0.0).sqrt();
            sx.push(r_xy * phi.cos());
            sy.push(r_xy * phi.sin());
            sz.push(z);
            fields.push(field_palette[i % field_palette.len()]);
        }

        let mut grid = SpatialGrid3D::new(8);

        // Test multiple cutoffs and repeated grid reuse with moving nodes + dragged_idx.
        for (step, &r_cut) in [0.15_f32, 0.45, 0.90].iter().enumerate() {
            let dragged = if step == 1 { 17 } else { -1 };
            let mut opt_vx = vec![0.0_f32; n];
            let mut opt_vy = vec![0.0_f32; n];
            let mut opt_vz = vec![0.0_f32; n];

            let mut ref_vx = vec![0.0_f32; n];
            let mut ref_vy = vec![0.0_f32; n];
            let mut ref_vz = vec![0.0_f32; n];

            apply_nebula_repulsion(
                &sx,
                &sy,
                &sz,
                &mut opt_vx,
                &mut opt_vy,
                &mut opt_vz,
                &fields,
                &mut grid,
                1.2,
                r_cut,
                0.85,
                dragged,
            );

            reference_nebula_repulsion(
                &sx,
                &sy,
                &sz,
                &mut ref_vx,
                &mut ref_vy,
                &mut ref_vz,
                &fields,
                8,
                1.2,
                r_cut,
                0.85,
                dragged,
            );

            let mut max_err = 0.0_f32;
            let mut nonzero_count = 0usize;
            for i in 0..n {
                let ex = (opt_vx[i] - ref_vx[i]).abs();
                let ey = (opt_vy[i] - ref_vy[i]).abs();
                let ez = (opt_vz[i] - ref_vz[i]).abs();
                max_err = max_err.max(ex).max(ey).max(ez);
                if ref_vx[i].abs() + ref_vy[i].abs() + ref_vz[i].abs() > 1e-7 {
                    nonzero_count += 1;
                }
            }

            if dragged >= 0 {
                let d = dragged as usize;
                assert_eq!(opt_vx[d], 0.0);
                assert_eq!(opt_vy[d], 0.0);
                assert_eq!(opt_vz[d], 0.0);
            }
            assert!(
                nonzero_count > n / 2,
                "Expected non-trivial repulsion forces at r_cut={}, got {} nonzero",
                r_cut,
                nonzero_count
            );
            assert!(
                max_err < 1e-6,
                "Nebula repulsion parity error too high at r_cut={}: max_err={}",
                r_cut,
                max_err
            );

            // Rotate positions on S^2 between iterations to verify O(prev_active) grid clearing.
            for i in 0..n {
                let (x, y, z) = (sx[i], sy[i], sz[i]);
                sx[i] = y;
                sy[i] = z;
                sz[i] = x;
            }
        }
    }

    #[test]
    fn test_nebula_repulsion_edge_cases() {
        let mut grid = SpatialGrid3D::new(8);

        // 1. Empty input must not panic.
        apply_nebula_repulsion(
            &[],
            &[],
            &[],
            &mut [],
            &mut [],
            &mut [],
            &[],
            &mut grid,
            1.0,
            0.45,
            1.0,
            -1,
        );

        // 2. Single-field graph must produce exactly zero velocity change.
        let sx = [1.0_f32, 0.98, 0.95];
        let sy = [0.0_f32, 0.198997, 0.31225];
        let sz = [0.0_f32, 0.0, 0.0];
        let fields = [5u16, 5, 5];
        let mut svx = [0.0_f32; 3];
        let mut svy = [0.0_f32; 3];
        let mut svz = [0.0_f32; 3];
        apply_nebula_repulsion(
            &sx,
            &sy,
            &sz,
            &mut svx,
            &mut svy,
            &mut svz,
            &fields,
            &mut grid,
            1.5,
            0.45,
            1.0,
            -1,
        );
        assert_eq!(svx, [0.0; 3]);
        assert_eq!(svy, [0.0; 3]);
        assert_eq!(svz, [0.0; 3]);
    }
}
