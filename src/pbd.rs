//! Position-Based Dynamics (PBD / XPBD) Circle Packing on Spherical 3D (S^2).
//! Uses O(N) Spatial Hash Grid, inverse-mass weighting, two-phase Ghost Annealing
//! (inter-discipline tunneling during high temperature), and velocity projection.

use crate::spatial_grid::SpatialGrid3D;
use std::cell::RefCell;

const MAX_GRID_DIM: usize = 48;

/// Computes chord length `2 * sin(a / 2)` on the unit sphere S^2 from arc length `a >= 0`.
/// Uses a 5th-order Horner polynomial for `a <= 0.5` (max error < 3e-8, within f32 precision)
/// and falls back to `sin()` for larger angles.
#[inline(always)]
fn chord_from_arc(a: f32) -> f32 {
    if a <= 0.5 {
        let a2 = a * a;
        a * (1.0 - a2 * ((1.0 / 24.0) - a2 * (1.0 / 1920.0)))
    } else {
        2.0 * (a * 0.5).sin()
    }
}

#[inline]
fn adaptive_dim_for_radius(max_r: f32, collision_margin: f32, inv_globe: f32) -> usize {
    let bound = (2.0 * max_r + collision_margin) * inv_globe * 1.02;
    let min_cell = 2.16 / (MAX_GRID_DIM as f32);
    ((2.16 / bound.max(min_cell)).floor() as usize).clamp(6, MAX_GRID_DIM)
}

/// Selects a small set of large-radius "hub" nodes to exclude from the spatial grid
/// whenever doing so strictly increases `grid.dim`.
/// Returns `(normal_limit, normal_max_r)`.
fn select_hubs(
    r: &[f32],
    max_r: f32,
    collision_margin: f32,
    inv_globe: f32,
    hubs: &mut Vec<usize>,
    radii_scratch: &mut Vec<f32>,
) -> (f32, f32) {
    hubs.clear();
    let n = r.len();
    let dim_all = adaptive_dim_for_radius(max_r, collision_margin, inv_globe);
    if dim_all >= MAX_GRID_DIM || n < 64 {
        return (max_r, max_r);
    }

    let max_hubs = (n / 16).clamp(1, 256);

    // Radius threshold that lets normal nodes reach MAX_GRID_DIM directly.
    let min_cell = 2.16 / (MAX_GRID_DIM as f32);
    let r_target = ((min_cell / (inv_globe * 1.02) - collision_margin) * 0.5 - 1e-4).max(0.0);

    let mut above_target = 0usize;
    for &ri in r.iter() {
        if ri > r_target {
            above_target += 1;
        }
    }

    let limit = if above_target > 0 && above_target <= max_hubs {
        r_target
    } else if above_target > max_hubs {
        // Too many nodes exceed r_target: pick the (n - max_hubs)-th order statistic
        // so at most max_hubs strictly larger nodes become hubs.
        radii_scratch.clear();
        radii_scratch.extend_from_slice(r);
        let pivot_idx = n - max_hubs - 1;
        let (_, &mut pivot, _) =
            radii_scratch.select_nth_unstable_by(pivot_idx, |a, b| a.total_cmp(b));
        pivot
    } else {
        return (max_r, max_r);
    };

    let mut n_max_r = 4.0f32;
    for (i, &ri) in r.iter().enumerate() {
        if ri > limit {
            hubs.push(i);
        } else if ri > n_max_r {
            n_max_r = ri;
        }
    }

    let dim_split = adaptive_dim_for_radius(n_max_r, collision_margin, inv_globe);
    if !hubs.is_empty() && dim_split > dim_all {
        (limit, n_max_r)
    } else {
        hubs.clear();
        (max_r, max_r)
    }
}

#[derive(Default)]
struct PbdScratch {
    hubs: Vec<usize>,
    radii: Vec<f32>,
    node_cell: Vec<u32>,
    active_cells: Vec<u32>,
    /// Per-cell `[start, end]` range in `ordered_nodes` / `ordered_pos_r` (all `[0, 0]` between passes).
    cell_span: Vec<[u32; 2]>,
    ordered_nodes: Vec<u32>,
    /// Cell-sorted `[sx, sy, sz, eff_r]` where `eff_r = (r + 0.5 * collision_margin) * inv_globe`.
    ordered_pos_r: Vec<[f32; 4]>,
}

thread_local! {
    static PBD_SCRATCH: RefCell<PbdScratch> = RefCell::new(PbdScratch::default());
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn apply_collision_impulse_3d(
    i: usize,
    j: usize,
    dx: f32,
    dy: f32,
    dz: f32,
    chord_sq: f32,
    min_chord: f32,
    sx: &mut [f32],
    sy: &mut [f32],
    sz: &mut [f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    inv_mass: &[f32],
    field_idx: &[u16],
    same_hardness: f32,
    cross_hardness: f32,
    dragged_idx: i32,
) {
    let chord_dist = chord_sq.max(1e-6).sqrt();
    let overlap = min_chord - chord_dist;
    let inv_dist = 1.0 / chord_dist;
    let nx = dx * inv_dist;
    let ny = dy * inv_dist;
    let nz = dz * inv_dist;

    let hardness = if field_idx[i] == field_idx[j] {
        same_hardness
    } else {
        cross_hardness
    };
    let pbd_stiff = 0.38 * hardness;

    let inv_a = inv_mass[i];
    let inv_b = inv_mass[j];
    let total_inv = inv_a + inv_b;
    if total_inv > 0.0 {
        let shift = overlap * pbd_stiff / total_inv;
        if (i as i32) != dragged_idx {
            sx[i] -= nx * shift * inv_a;
            sy[i] -= ny * shift * inv_a;
            sz[i] -= nz * shift * inv_a;
        }
        if (j as i32) != dragged_idx {
            sx[j] += nx * shift * inv_b;
            sy[j] += ny * shift * inv_b;
            sz[j] += nz * shift * inv_b;
        }

        // XPBD tangent velocity sliding
        let rvx = svx[j] - svx[i];
        let rvy = svy[j] - svy[i];
        let rvz = svz[j] - svz[i];
        let vn = rvx * nx + rvy * ny + rvz * nz;
        if vn < 0.0 {
            let impulse = vn * hardness * 0.5 / total_inv;
            if (i as i32) != dragged_idx {
                svx[i] += nx * impulse * inv_a;
                svy[i] += ny * impulse * inv_a;
                svz[i] += nz * impulse * inv_a;
            }
            if (j as i32) != dragged_idx {
                svx[j] -= nx * impulse * inv_b;
                svy[j] -= ny * impulse * inv_b;
                svz[j] -= nz * impulse * inv_b;
            }
        }
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn resolve_pair_3d(
    i: usize,
    j: usize,
    sx: &mut [f32],
    sy: &mut [f32],
    sz: &mut [f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    r: &[f32],
    inv_mass: &[f32],
    field_idx: &[u16],
    inv_globe: f32,
    collision_margin: f32,
    same_hardness: f32,
    cross_hardness: f32,
    dragged_idx: i32,
) {
    let ax = sx[i];
    let ay = sy[i];
    let az = sz[i];
    // Since 2 * sin(a / 2) <= a for all a >= 0, max_chord is a strict upper bound on min_chord.
    let max_chord = (r[i] + r[j] + collision_margin) * inv_globe;
    let dx = sx[j] - ax;
    if dx.abs() >= max_chord {
        return;
    }
    let dy = sy[j] - ay;
    if dy.abs() >= max_chord {
        return;
    }
    let dz = sz[j] - az;
    if dz.abs() >= max_chord {
        return;
    }
    let chord_sq = dx * dx + dy * dy + dz * dz;
    if chord_sq >= max_chord * max_chord {
        return;
    }

    let min_chord = chord_from_arc(max_chord);
    if chord_sq < min_chord * min_chord {
        apply_collision_impulse_3d(
            i,
            j,
            dx,
            dy,
            dz,
            chord_sq,
            min_chord,
            sx,
            sy,
            sz,
            svx,
            svy,
            svz,
            inv_mass,
            field_idx,
            same_hardness,
            cross_hardness,
            dragged_idx,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_collisions_3d(
    sx: &mut [f32],
    sy: &mut [f32],
    sz: &mut [f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    r: &[f32],
    inv_mass: &[f32],
    field_idx: &[u16],
    grid: &mut SpatialGrid3D,
    globe_radius: f32,
    collision_margin: f32,
    ghost_annealing: f32,
    temperature: f32,
    dragged_idx: i32,
) {
    resolve_collisions_3d_impl(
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
        collision_margin,
        ghost_annealing,
        temperature,
        dragged_idx,
        #[cfg(not(target_arch = "wasm32"))]
        None,
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
pub fn resolve_collisions_3d_timed(
    sx: &mut [f32],
    sy: &mut [f32],
    sz: &mut [f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    r: &[f32],
    inv_mass: &[f32],
    field_idx: &[u16],
    grid: &mut SpatialGrid3D,
    globe_radius: f32,
    collision_margin: f32,
    ghost_annealing: f32,
    temperature: f32,
    dragged_idx: i32,
    grid_rebuild_us: &mut f64,
    pbd_collisions_us: &mut f64,
) {
    resolve_collisions_3d_impl(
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
        collision_margin,
        ghost_annealing,
        temperature,
        dragged_idx,
        Some((grid_rebuild_us, pbd_collisions_us)),
    );
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn resolve_cell_pair(
    start_a: usize,
    end_a: usize,
    nc: usize,
    cell_span: &[[u32; 2]],
    ordered_nodes: &[u32],
    ordered_pos_r: &mut [[f32; 4]],
    sx: &mut [f32],
    sy: &mut [f32],
    sz: &mut [f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    inv_mass: &[f32],
    field_idx: &[u16],
    same_hardness: f32,
    cross_hardness: f32,
    dragged_idx: i32,
) -> bool {
    let [sb, eb] = cell_span[nc];
    if sb >= eb {
        return false;
    }
    let start_b = sb as usize;
    let end_b = eb as usize;
    let mut collided = false;
    for p in start_a..end_a {
        let i = ordered_nodes[p] as usize;
        let mut pa = ordered_pos_r[p];
        let ar = pa[3];
        let mut moved_p = false;
        for q in start_b..end_b {
            let pb = ordered_pos_r[q];
            let max_chord = ar + pb[3];
            let dx = pb[0] - pa[0];
            if dx.abs() >= max_chord {
                continue;
            }
            let dy = pb[1] - pa[1];
            if dy.abs() >= max_chord {
                continue;
            }
            let dz = pb[2] - pa[2];
            if dz.abs() >= max_chord {
                continue;
            }
            let chord_sq = dx * dx + dy * dy + dz * dz;
            if chord_sq >= max_chord * max_chord {
                continue;
            }
            let min_chord = chord_from_arc(max_chord);
            if chord_sq < min_chord * min_chord {
                let j = ordered_nodes[q] as usize;
                apply_collision_impulse_3d(
                    i,
                    j,
                    dx,
                    dy,
                    dz,
                    chord_sq,
                    min_chord,
                    sx,
                    sy,
                    sz,
                    svx,
                    svy,
                    svz,
                    inv_mass,
                    field_idx,
                    same_hardness,
                    cross_hardness,
                    dragged_idx,
                );
                pa[0] = sx[i];
                pa[1] = sy[i];
                pa[2] = sz[i];
                ordered_pos_r[q][0] = sx[j];
                ordered_pos_r[q][1] = sy[j];
                ordered_pos_r[q][2] = sz[j];
                moved_p = true;
                collided = true;
            }
        }
        if moved_p {
            ordered_pos_r[p][0] = pa[0];
            ordered_pos_r[p][1] = pa[1];
            ordered_pos_r[p][2] = pa[2];
        }
    }
    collided
}

#[allow(clippy::too_many_arguments)]
fn resolve_collisions_3d_impl(
    sx: &mut [f32],
    sy: &mut [f32],
    sz: &mut [f32],
    svx: &mut [f32],
    svy: &mut [f32],
    svz: &mut [f32],
    r: &[f32],
    inv_mass: &[f32],
    field_idx: &[u16],
    grid: &mut SpatialGrid3D,
    globe_radius: f32,
    collision_margin: f32,
    ghost_annealing: f32,
    temperature: f32,
    dragged_idx: i32,
    #[cfg(not(target_arch = "wasm32"))] mut timers: Option<(&mut f64, &mut f64)>,
) {
    let n = sx.len();
    if n < 2 {
        return;
    }

    let t_norm = temperature.clamp(0.0, 1.0);
    let ghost_factor = ghost_annealing.clamp(0.0, 1.0);
    let same_hardness = 1.0 - (ghost_factor * 0.75 * t_norm * t_norm);
    let cross_hardness = 1.0 - (ghost_factor * 0.98 * t_norm.powf(0.65));
    let inv_globe = 1.0 / globe_radius;

    let mut max_r = 4.0f32;
    for &ri in r.iter() {
        if ri > max_r {
            max_r = ri;
        }
    }

    PBD_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        let PbdScratch {
            hubs,
            radii,
            node_cell,
            active_cells,
            cell_span,
            ordered_nodes,
            ordered_pos_r,
        } = &mut *scratch;

        let (normal_limit, normal_max_r) =
            select_hubs(r, max_r, collision_margin, inv_globe, hubs, radii);
        let has_hubs = !hubs.is_empty();

        let dim = adaptive_dim_for_radius(normal_max_r, collision_margin, inv_globe);
        grid.dim = dim;
        grid.inv_cell_size = (dim as f32) / 2.16;

        let min_coord = grid.min_coord;
        let inv_cell_size = grid.inv_cell_size;
        let dim_i = dim as i32;
        let dim_sq = dim * dim;
        let total_cells = dim_sq * dim;

        if node_cell.len() < n {
            node_cell.resize(n, 0);
        }
        if cell_span.len() < total_cells {
            cell_span.resize(total_cells, [0, 0]);
        }

        let half_margin = 0.5 * collision_margin;

        for pass in 0..2 {
            let mut any_collision = false;
            #[cfg(not(target_arch = "wasm32"))]
            let tg = timers.as_ref().map(|_| std::time::Instant::now());

            // Build sparse active-cell CSR over normal nodes (O(N), touches only occupied cells)
            active_cells.clear();
            if has_hubs {
                for i in 0..n {
                    if r[i] > normal_limit {
                        node_cell[i] = u32::MAX;
                        continue;
                    }
                    let cx = (((sx[i] - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
                    let cy = (((sy[i] - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
                    let cz = (((sz[i] - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
                    let c = cz * dim_sq + cy * dim + cx;
                    node_cell[i] = c as u32;
                    let cnt = cell_span[c][1];
                    if cnt == 0 {
                        active_cells.push(c as u32);
                    }
                    cell_span[c][1] = cnt + 1;
                }
            } else {
                for i in 0..n {
                    let cx = (((sx[i] - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
                    let cy = (((sy[i] - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
                    let cz = (((sz[i] - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
                    let c = cz * dim_sq + cy * dim + cx;
                    node_cell[i] = c as u32;
                    let cnt = cell_span[c][1];
                    if cnt == 0 {
                        active_cells.push(c as u32);
                    }
                    cell_span[c][1] = cnt + 1;
                }
            }

            let mut offset = 0u32;
            for &c_u32 in active_cells.iter() {
                let c = c_u32 as usize;
                let cnt = cell_span[c][1];
                cell_span[c] = [offset, offset]; // [start, write_cursor] -> becomes [start, end] after scatter
                offset += cnt;
            }

            let normal_count = offset as usize;
            if ordered_nodes.len() < normal_count {
                ordered_nodes.resize(normal_count, 0);
                ordered_pos_r.resize(normal_count, [0.0; 4]);
            }

            if has_hubs {
                for i in 0..n {
                    let c_u32 = node_cell[i];
                    if c_u32 == u32::MAX {
                        continue;
                    }
                    let c = c_u32 as usize;
                    let pos = cell_span[c][1] as usize;
                    ordered_nodes[pos] = i as u32;
                    ordered_pos_r[pos] = [sx[i], sy[i], sz[i], (r[i] + half_margin) * inv_globe];
                    cell_span[c][1] = (pos + 1) as u32;
                }
            } else {
                for i in 0..n {
                    let c = node_cell[i] as usize;
                    let pos = cell_span[c][1] as usize;
                    ordered_nodes[pos] = i as u32;
                    ordered_pos_r[pos] = [sx[i], sy[i], sz[i], (r[i] + half_margin) * inv_globe];
                    cell_span[c][1] = (pos + 1) as u32;
                }
            }

            #[cfg(not(target_arch = "wasm32"))]
            let tp = if let (Some(t0), Some((grid_us, _))) = (tg, timers.as_mut()) {
                **grid_us += t0.elapsed().as_secs_f64() * 1e6;
                Some(std::time::Instant::now())
            } else {
                None
            };

            // Half-shell 13+1 forward neighbor traversal over occupied cells only
            for &c_u32 in active_cells.iter() {
                let c = c_u32 as usize;
                let [sa, ea] = cell_span[c];
                let start_a = sa as usize;
                let end_a = ea as usize;

                // 1. Self-cell pairs (p < q)
                for p in start_a..end_a {
                    let i = ordered_nodes[p] as usize;
                    let mut pa = ordered_pos_r[p];
                    let ar = pa[3];
                    let mut moved_p = false;
                    for q in (p + 1)..end_a {
                        let pb = ordered_pos_r[q];
                        let max_chord = ar + pb[3];
                        let dx = pb[0] - pa[0];
                        if dx.abs() >= max_chord {
                            continue;
                        }
                        let dy = pb[1] - pa[1];
                        if dy.abs() >= max_chord {
                            continue;
                        }
                        let dz = pb[2] - pa[2];
                        if dz.abs() >= max_chord {
                            continue;
                        }
                        let chord_sq = dx * dx + dy * dy + dz * dz;
                        if chord_sq >= max_chord * max_chord {
                            continue;
                        }
                        let min_chord = chord_from_arc(max_chord);
                        if chord_sq < min_chord * min_chord {
                            let j = ordered_nodes[q] as usize;
                            apply_collision_impulse_3d(
                                i,
                                j,
                                dx,
                                dy,
                                dz,
                                chord_sq,
                                min_chord,
                                sx,
                                sy,
                                sz,
                                svx,
                                svy,
                                svz,
                                inv_mass,
                                field_idx,
                                same_hardness,
                                cross_hardness,
                                dragged_idx,
                            );
                            pa[0] = sx[i];
                            pa[1] = sy[i];
                            pa[2] = sz[i];
                            ordered_pos_r[q][0] = sx[j];
                            ordered_pos_r[q][1] = sy[j];
                            ordered_pos_r[q][2] = sz[j];
                            moved_p = true;
                            any_collision = true;
                        }
                    }
                    if moved_p {
                        ordered_pos_r[p][0] = pa[0];
                        ordered_pos_r[p][1] = pa[1];
                        ordered_pos_r[p][2] = pa[2];
                    }
                }

                // 2. 13 forward neighbor cells (strictly greater linear index)
                let cz = c / dim_sq;
                let rem = c - cz * dim_sq;
                let cy = rem / dim;
                let cx = rem - cy * dim;

                // (+1, 0, 0)
                if cx + 1 < dim {
                    any_collision |= resolve_cell_pair(
                        start_a, end_a, c + 1, cell_span, ordered_nodes, ordered_pos_r,
                        sx, sy, sz, svx, svy, svz, inv_mass, field_idx,
                        same_hardness, cross_hardness, dragged_idx,
                    );
                }

                // (-1..=+1, +1, 0)
                if cy + 1 < dim {
                    let y_nc = c + dim;
                    if cx > 0 {
                        any_collision |= resolve_cell_pair(
                            start_a, end_a, y_nc - 1, cell_span, ordered_nodes, ordered_pos_r,
                            sx, sy, sz, svx, svy, svz, inv_mass, field_idx,
                            same_hardness, cross_hardness, dragged_idx,
                        );
                    }
                    any_collision |= resolve_cell_pair(
                        start_a, end_a, y_nc, cell_span, ordered_nodes, ordered_pos_r,
                        sx, sy, sz, svx, svy, svz, inv_mass, field_idx,
                        same_hardness, cross_hardness, dragged_idx,
                    );
                    if cx + 1 < dim {
                        any_collision |= resolve_cell_pair(
                            start_a, end_a, y_nc + 1, cell_span, ordered_nodes, ordered_pos_r,
                            sx, sy, sz, svx, svy, svz, inv_mass, field_idx,
                            same_hardness, cross_hardness, dragged_idx,
                        );
                    }
                }

                // (-1..=+1, -1..=+1, +1)
                if cz + 1 < dim {
                    let ny_start = cy.saturating_sub(1);
                    let ny_end = (cy + 1).min(dim - 1);
                    let nx_start = cx.saturating_sub(1);
                    let nx_end = (cx + 1).min(dim - 1);
                    let z_off = (cz + 1) * dim_sq;
                    for ny in ny_start..=ny_end {
                        let yz_off = z_off + ny * dim;
                        for nx in nx_start..=nx_end {
                            any_collision |= resolve_cell_pair(
                                start_a, end_a, yz_off + nx, cell_span, ordered_nodes, ordered_pos_r,
                                sx, sy, sz, svx, svy, svz, inv_mass, field_idx,
                                same_hardness, cross_hardness, dragged_idx,
                            );
                        }
                    }
                }
            }

            // Hub-vs-normal (grid-accelerated when box is smaller than normal_count) + hub-vs-hub
            if has_hubs {
                for &h in hubs.iter() {
                    let max_hub_chord = (r[h] + normal_max_r + collision_margin) * inv_globe;
                    let rad = (max_hub_chord * inv_cell_size * 1.001).ceil() as usize;
                    let cx = (((sx[h] - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
                    let cy = (((sy[h] - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
                    let cz = (((sz[h] - min_coord) * inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
                    let x_start = cx.saturating_sub(rad);
                    let x_end = (cx + rad).min(dim - 1);
                    let y_start = cy.saturating_sub(rad);
                    let y_end = (cy + rad).min(dim - 1);
                    let z_start = cz.saturating_sub(rad);
                    let z_end = (cz + rad).min(dim - 1);

                    let mut hx = sx[h];
                    let mut hy = sy[h];
                    let mut hz = sz[h];
                    let hr = (r[h] + half_margin) * inv_globe;

                    let box_cells = (x_end - x_start + 1) * (y_end - y_start + 1) * (z_end - z_start + 1);
                    if box_cells < normal_count {
                        for nz in z_start..=z_end {
                            let z_off = nz * dim_sq;
                            for ny in y_start..=y_end {
                                let yz_off = z_off + ny * dim;
                                for nx in x_start..=x_end {
                                    let [sb, eb] = cell_span[yz_off + nx];
                                    if sb < eb {
                                        for q in (sb as usize)..(eb as usize) {
                                            let pb = ordered_pos_r[q];
                                            let max_chord = hr + pb[3];
                                            let dx = pb[0] - hx;
                                            if dx.abs() >= max_chord {
                                                continue;
                                            }
                                            let dy = pb[1] - hy;
                                            if dy.abs() >= max_chord {
                                                continue;
                                            }
                                            let dz = pb[2] - hz;
                                            if dz.abs() >= max_chord {
                                                continue;
                                            }
                                            let chord_sq = dx * dx + dy * dy + dz * dz;
                                            if chord_sq >= max_chord * max_chord {
                                                continue;
                                            }
                                            let min_chord = chord_from_arc(max_chord);
                                            if chord_sq < min_chord * min_chord {
                                                let j = ordered_nodes[q] as usize;
                                                apply_collision_impulse_3d(
                                                    h,
                                                    j,
                                                    dx,
                                                    dy,
                                                    dz,
                                                    chord_sq,
                                                    min_chord,
                                                    sx,
                                                    sy,
                                                    sz,
                                                    svx,
                                                    svy,
                                                    svz,
                                                    inv_mass,
                                                    field_idx,
                                                    same_hardness,
                                                    cross_hardness,
                                                    dragged_idx,
                                                );
                                                hx = sx[h];
                                                hy = sy[h];
                                                hz = sz[h];
                                                ordered_pos_r[q][0] = sx[j];
                                                ordered_pos_r[q][1] = sy[j];
                                                ordered_pos_r[q][2] = sz[j];
                                                any_collision = true;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        for q in 0..normal_count {
                            let pb = ordered_pos_r[q];
                            let max_chord = hr + pb[3];
                            let dx = pb[0] - hx;
                            if dx.abs() >= max_chord {
                                continue;
                            }
                            let dy = pb[1] - hy;
                            if dy.abs() >= max_chord {
                                continue;
                            }
                            let dz = pb[2] - hz;
                            if dz.abs() >= max_chord {
                                continue;
                            }
                            let chord_sq = dx * dx + dy * dy + dz * dz;
                            if chord_sq >= max_chord * max_chord {
                                continue;
                            }
                            let min_chord = chord_from_arc(max_chord);
                            if chord_sq < min_chord * min_chord {
                                let j = ordered_nodes[q] as usize;
                                apply_collision_impulse_3d(
                                    h,
                                    j,
                                    dx,
                                    dy,
                                    dz,
                                    chord_sq,
                                    min_chord,
                                    sx,
                                    sy,
                                    sz,
                                    svx,
                                    svy,
                                    svz,
                                    inv_mass,
                                    field_idx,
                                    same_hardness,
                                    cross_hardness,
                                    dragged_idx,
                                );
                                hx = sx[h];
                                hy = sy[h];
                                hz = sz[h];
                                ordered_pos_r[q][0] = sx[j];
                                ordered_pos_r[q][1] = sy[j];
                                ordered_pos_r[q][2] = sz[j];
                                any_collision = true;
                            }
                        }
                    }
                }

                // Hub-vs-hub pairs
                for a in 0..hubs.len() {
                    let ha = hubs[a];
                    for b in (a + 1)..hubs.len() {
                        let hb = hubs[b];
                        resolve_pair_3d(
                            ha,
                            hb,
                            sx,
                            sy,
                            sz,
                            svx,
                            svy,
                            svz,
                            r,
                            inv_mass,
                            field_idx,
                            inv_globe,
                            collision_margin,
                            same_hardness,
                            cross_hardness,
                            dragged_idx,
                        );
                        any_collision = true;
                    }
                }
            }

            // Reset only occupied cells so cell_span remains zeroed for the next pass
            for &c_u32 in active_cells.iter() {
                cell_span[c_u32 as usize] = [0, 0];
            }

            // Re-project onto unit sphere S^2 after each PBD pass
            for i in 0..n {
                let inv_len = 1.0 / (sx[i] * sx[i] + sy[i] * sy[i] + sz[i] * sz[i]).sqrt().max(1e-6);
                sx[i] *= inv_len;
                sy[i] *= inv_len;
                sz[i] *= inv_len;
            }

            #[cfg(not(target_arch = "wasm32"))]
            if let (Some(t1), Some((_, pbd_us))) = (tp, timers.as_mut()) {
                **pbd_us += t1.elapsed().as_secs_f64() * 1e6;
            }

            if pass == 0 && !any_collision {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord_dist(ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32) -> f32 {
        let dx = bx - ax;
        let dy = by - ay;
        let dz = bz - az;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }

    #[test]
    fn resolve_collisions_3d_separates_overlapping_nodes_on_s2() {
        let globe_radius = 660.0;
        let r = [20.0_f32, 20.0_f32];
        let collision_margin = 4.0_f32;
        let min_ang = (r[0] + r[1] + collision_margin) / globe_radius;
        let min_chord = 2.0 * (min_ang * 0.5).sin();

        // Place two nodes very close on the equator of S^2
        let theta = 0.01_f32;
        let mut sx = [1.0_f32, theta.cos()];
        let mut sy = [0.0_f32, theta.sin()];
        let mut sz = [0.0_f32, 0.0_f32];
        let mut svx = [0.0_f32; 2];
        let mut svy = [0.0_f32; 2];
        let mut svz = [0.0_f32; 2];
        let inv_mass = [1.0_f32; 2];
        let field_idx = [0_u16; 2];
        let mut grid = SpatialGrid3D::new(14);

        let initial_chord = chord_dist(sx[0], sy[0], sz[0], sx[1], sy[1], sz[1]);
        assert!(initial_chord < min_chord);

        resolve_collisions_3d(
            &mut sx,
            &mut sy,
            &mut sz,
            &mut svx,
            &mut svy,
            &mut svz,
            &r,
            &inv_mass,
            &field_idx,
            &mut grid,
            globe_radius,
            collision_margin,
            0.0,
            0.0,
            -1,
        );

        let after_one_chord = chord_dist(sx[0], sy[0], sz[0], sx[1], sy[1], sz[1]);
        assert!(
            after_one_chord > initial_chord,
            "expected nodes to separate after one call: {after_one_chord} <= {initial_chord}"
        );

        // Iterate to convergence (2 PBD passes per call with stiffness 0.38)
        for _ in 0..25 {
            resolve_collisions_3d(
                &mut sx,
                &mut sy,
                &mut sz,
                &mut svx,
                &mut svy,
                &mut svz,
                &r,
                &inv_mass,
                &field_idx,
                &mut grid,
                globe_radius,
                collision_margin,
                0.0,
                0.0,
                -1,
            );
        }

        let final_chord = chord_dist(sx[0], sy[0], sz[0], sx[1], sy[1], sz[1]);
        assert!(
            final_chord >= min_chord - 1e-4,
            "expected final chord {final_chord} >= min_chord {min_chord}"
        );

        for i in 0..2 {
            let norm = (sx[i] * sx[i] + sy[i] * sy[i] + sz[i] * sz[i]).sqrt();
            assert!(
                (norm - 1.0).abs() < 1e-5,
                "node {i} drifted off S^2: norm = {norm}"
            );
        }
    }

    #[test]
    fn resolve_collisions_3d_skips_distant_and_respects_dragged_idx() {
        let globe_radius = 660.0;
        let r = [15.0_f32, 15.0_f32, 15.0_f32];
        let collision_margin = 2.0_f32;

        // Nodes 0 and 1 overlap near (1, 0, 0); node 2 is distant at (-1, 0, 0)
        let theta = 0.005_f32;
        let mut sx = [1.0_f32, theta.cos(), -1.0_f32];
        let mut sy = [0.0_f32, theta.sin(), 0.0_f32];
        let mut sz = [0.0_f32, 0.0_f32, 0.0_f32];
        let mut svx = [0.0_f32; 3];
        let mut svy = [0.0_f32; 3];
        let mut svz = [0.0_f32; 3];
        let inv_mass = [1.0_f32; 3];
        let field_idx = [0_u16; 3];
        let mut grid = SpatialGrid3D::new(14);

        let initial_01 = chord_dist(sx[0], sy[0], sz[0], sx[1], sy[1], sz[1]);

        resolve_collisions_3d(
            &mut sx,
            &mut sy,
            &mut sz,
            &mut svx,
            &mut svy,
            &mut svz,
            &r,
            &inv_mass,
            &field_idx,
            &mut grid,
            globe_radius,
            collision_margin,
            0.0,
            0.0,
            0, // node 0 is dragged and must not move
        );

        // Dragged node 0 must stay at (1, 0, 0)
        assert!((sx[0] - 1.0).abs() < 1e-6);
        assert!(sy[0].abs() < 1e-6);
        assert!(sz[0].abs() < 1e-6);

        // Distant node 2 must stay at (-1, 0, 0)
        assert!((sx[2] + 1.0).abs() < 1e-6);
        assert!(sy[2].abs() < 1e-6);
        assert!(sz[2].abs() < 1e-6);

        // Non-dragged overlapping node 1 must have been pushed away from node 0
        let after_01 = chord_dist(sx[0], sy[0], sz[0], sx[1], sy[1], sz[1]);
        assert!(
            after_01 > initial_01,
            "expected node 1 to move away from dragged node 0: {after_01} <= {initial_01}"
        );

        for i in 0..3 {
            let norm = (sx[i] * sx[i] + sy[i] * sy[i] + sz[i] * sz[i]).sqrt();
            assert!(
                (norm - 1.0).abs() < 1e-5,
                "node {i} drifted off S^2: norm = {norm}"
            );
        }
    }

    #[test]
    fn resolve_collisions_3d_adaptive_grid_scales_dim_and_separates_pairs() {
        let globe_radius = 660.0;
        let collision_margin = 2.0_f32;

        // Case 1: Small node radii -> finer grid (dim = 36)
        let r_small = [6.0_f32, 6.0_f32];
        let min_ang_small = (r_small[0] + r_small[1] + collision_margin) / globe_radius;
        let min_chord_small = 2.0 * (min_ang_small * 0.5).sin();
        let theta_small = 0.005_f32;
        let mut sx = [1.0_f32, theta_small.cos()];
        let mut sy = [0.0_f32, theta_small.sin()];
        let mut sz = [0.0_f32, 0.0_f32];
        let mut svx = [0.0_f32; 2];
        let mut svy = [0.0_f32; 2];
        let mut svz = [0.0_f32; 2];
        let inv_mass = [1.0_f32; 2];
        let field_idx = [0_u16; 2];
        let mut grid = SpatialGrid3D::new(14);

        for _ in 0..25 {
            resolve_collisions_3d(
                &mut sx,
                &mut sy,
                &mut sz,
                &mut svx,
                &mut svy,
                &mut svz,
                &r_small,
                &inv_mass,
                &field_idx,
                &mut grid,
                globe_radius,
                collision_margin,
                0.0,
                0.0,
                -1,
            );
        }
        let small_dim = grid.dim;
        assert_eq!(small_dim, 48, "expected max_dim=48 for small radii, got {small_dim}");
        let final_chord_small = chord_dist(sx[0], sy[0], sz[0], sx[1], sy[1], sz[1]);
        assert!(
            final_chord_small >= min_chord_small - 1e-4,
            "small radii: expected final chord {final_chord_small} >= {min_chord_small}"
        );

        // Case 2: Large node radii -> coarser grid (dim < 14) so 3x3x3 still covers overlaps
        let r_large = [80.0_f32, 80.0_f32];
        let min_ang_large = (r_large[0] + r_large[1] + collision_margin) / globe_radius;
        let min_chord_large = 2.0 * (min_ang_large * 0.5).sin();
        let theta_large = 0.15_f32;
        let mut lx = [1.0_f32, theta_large.cos()];
        let mut ly = [0.0_f32, theta_large.sin()];
        let mut lz = [0.0_f32, 0.0_f32];
        let mut lvx = [0.0_f32; 2];
        let mut lvy = [0.0_f32; 2];
        let mut lvz = [0.0_f32; 2];

        for _ in 0..35 {
            resolve_collisions_3d(
                &mut lx,
                &mut ly,
                &mut lz,
                &mut lvx,
                &mut lvy,
                &mut lvz,
                &r_large,
                &inv_mass,
                &field_idx,
                &mut grid,
                globe_radius,
                collision_margin,
                0.0,
                0.0,
                -1,
            );
        }
        let large_dim = grid.dim;
        assert!(
            large_dim < small_dim && large_dim < 14,
            "expected coarser dim < 14 for large radii, got {large_dim} (small was {small_dim})"
        );
        let final_chord_large = chord_dist(lx[0], ly[0], lz[0], lx[1], ly[1], lz[1]);
        assert!(
            final_chord_large >= min_chord_large - 1e-4,
            "large radii: expected final chord {final_chord_large} >= {min_chord_large}"
        );
    }

    #[test]
    fn resolve_collisions_3d_hub_split_separates_hub_normal_and_hub_hub_pairs() {
        let globe_radius = 660.0;
        let collision_margin = 2.0_f32;
        let n = 72; // >= 64 so hub-splitting activates

        // 2 giant hubs (indices 0, 1) with r=60, and 70 normal nodes (indices 2..72) with r=6
        let mut r = vec![6.0_f32; n];
        r[0] = 60.0;
        r[1] = 60.0;

        let mut sx = vec![0.0_f32; n];
        let mut sy = vec![0.0_f32; n];
        let mut sz = vec![0.0_f32; n];

        // Place hubs 0 and 1 overlapping near +X on S^2
        let th_hh = 0.05_f32;
        sx[0] = 1.0;
        sy[0] = 0.0;
        sz[0] = 0.0;
        sx[1] = th_hh.cos();
        sy[1] = th_hh.sin();
        sz[1] = 0.0;

        // Place normal node 2 overlapping hub 0 near +X (in +Z direction)
        let th_hn = 0.02_f32;
        sx[2] = th_hn.cos();
        sy[2] = 0.0;
        sz[2] = th_hn.sin();

        // Distribute remaining normal nodes on the opposite hemisphere (-X) so they don't interfere
        for i in 3..n {
            let t = (i as f32) * 0.61803399;
            let z = -0.8 + 1.6 * ((i - 3) as f32) / ((n - 3) as f32);
            let rho = (1.0 - z * z).max(0.0).sqrt();
            sx[i] = -(0.5 + 0.5 * rho.abs()).min(1.0);
            sy[i] = rho * t.sin();
            sz[i] = z;
            let len = (sx[i] * sx[i] + sy[i] * sy[i] + sz[i] * sz[i]).sqrt();
            sx[i] /= len;
            sy[i] /= len;
            sz[i] /= len;
        }

        let mut svx = vec![0.0_f32; n];
        let mut svy = vec![0.0_f32; n];
        let mut svz = vec![0.0_f32; n];
        let inv_mass = vec![1.0_f32; n];
        let field_idx = vec![0_u16; n];
        let mut grid = SpatialGrid3D::new(14);

        for _ in 0..40 {
            resolve_collisions_3d(
                &mut sx,
                &mut sy,
                &mut sz,
                &mut svx,
                &mut svy,
                &mut svz,
                &r,
                &inv_mass,
                &field_idx,
                &mut grid,
                globe_radius,
                collision_margin,
                0.0,
                0.0,
                -1,
            );
        }

        // Grid should use fine resolution based on normal nodes (r=6 -> dim=48)
        assert_eq!(
            grid.dim, 48,
            "expected fine grid dim=48 from normal_max_r=6.0, got {}",
            grid.dim
        );

        let min_ang_hh = (r[0] + r[1] + collision_margin) / globe_radius;
        let min_chord_hh = 2.0 * (min_ang_hh * 0.5).sin();
        let final_hh = chord_dist(sx[0], sy[0], sz[0], sx[1], sy[1], sz[1]);
        assert!(
            final_hh >= min_chord_hh - 1e-4,
            "hub-hub pair should separate: {final_hh} < {min_chord_hh}"
        );

        let min_ang_hn = (r[0] + r[2] + collision_margin) / globe_radius;
        let min_chord_hn = 2.0 * (min_ang_hn * 0.5).sin();
        let final_hn = chord_dist(sx[0], sy[0], sz[0], sx[2], sy[2], sz[2]);
        assert!(
            final_hn >= min_chord_hn - 1e-4,
            "hub-normal pair should separate: {final_hn} < {min_chord_hn}"
        );

        for i in 0..n {
            let norm = (sx[i] * sx[i] + sy[i] * sy[i] + sz[i] * sz[i]).sqrt();
            assert!(
                (norm - 1.0).abs() < 1e-5,
                "node {i} drifted off S^2: norm = {norm}"
            );
        }
    }

    #[test]
    fn chord_from_arc_matches_exact_sin_across_range() {
        // Small-angle polynomial branch: a in [0.0, 0.5]
        let mut max_err = 0.0_f32;
        for k in 0..=5000 {
            let a = (k as f32) * 0.0001;
            let approx = chord_from_arc(a);
            let exact = 2.0 * (a * 0.5).sin();
            let err = (approx - exact).abs();
            if err > max_err {
                max_err = err;
            }
        }
        assert!(
            max_err < 2e-7,
            "small-angle chord_from_arc max error {max_err} exceeded 2e-7"
        );

        // Exact fallback branch: a > 0.5
        for k in 501..=3140 {
            let a = (k as f32) * 0.001;
            let approx = chord_from_arc(a);
            let exact = 2.0 * (a * 0.5).sin();
            assert!(
                (approx - exact).abs() < 1e-6,
                "large-angle chord_from_arc mismatch at a={a}: {approx} vs {exact}"
            );
        }
    }

    #[test]
    fn select_hubs_activates_on_realistic_skewed_radius_distribution() {
        let globe_radius = 660.0;
        let collision_margin = 3.0_f32;
        let inv_globe = 1.0 / globe_radius;
        let n = 1000;

        // Realistic citation-like skewed radii (max_r ~ 19.5):
        // ~20% of nodes are in 9.0..12.5 (which broke the old `max_r * 0.45` rule),
        // and ~2% of nodes are large hubs in 14.0..19.5.
        let mut r = vec![0.0_f32; n];
        for i in 0..n {
            r[i] = if i < 20 {
                14.0 + 5.5 * (i as f32) / 19.0 // 14.0 .. 19.5
            } else if i < 220 {
                9.0 + 3.2 * ((i - 20) as f32) / 199.0 // 9.0 .. 12.2
            } else {
                3.0 + 5.5 * ((i - 220) as f32) / 779.0 // 3.0 .. 8.5
            };
        }
        let max_r = r.iter().copied().fold(4.0_f32, f32::max);
        let dim_without_split = adaptive_dim_for_radius(max_r, collision_margin, inv_globe);
        assert!(
            dim_without_split <= 34,
            "expected unsplit dim <= 34 for max_r={max_r}, got {dim_without_split}"
        );

        let mut hubs = Vec::new();
        let mut scratch = Vec::new();
        let (_limit, normal_max_r) =
            select_hubs(&r, max_r, collision_margin, inv_globe, &mut hubs, &mut scratch);

        assert!(
            !hubs.is_empty() && hubs.len() <= 25,
            "expected ~20 hubs to be selected, got {}",
            hubs.len()
        );
        let dim_with_split = adaptive_dim_for_radius(normal_max_r, collision_margin, inv_globe);
        assert_eq!(
            dim_with_split, 48,
            "expected hub-splitting to raise dim to 48, got {dim_with_split}"
        );

        // Also verify end-to-end collision separation on this distribution
        let mut sx = vec![0.0_f32; n];
        let mut sy = vec![0.0_f32; n];
        let mut sz = vec![0.0_f32; n];
        for i in 0..n {
            let z = -0.95 + 1.9 * (i as f32) / ((n - 1) as f32);
            let rho = (1.0 - z * z).max(0.0).sqrt();
            let phi = (i as f32) * 2.3999632; // golden angle
            sx[i] = rho * phi.cos();
            sy[i] = rho * phi.sin();
            sz[i] = z;
        }
        // Force a hub (19, r=19.5) and a normal node (500, r~5) to overlap at +X
        let th = 0.005_f32;
        sx[19] = 1.0;
        sy[19] = 0.0;
        sz[19] = 0.0;
        sx[500] = th.cos();
        sy[500] = th.sin();
        sz[500] = 0.0;

        let mut svx = vec![0.0_f32; n];
        let mut svy = vec![0.0_f32; n];
        let mut svz = vec![0.0_f32; n];
        let inv_mass = vec![1.0_f32; n];
        let field_idx = vec![0_u16; n];
        let mut grid = SpatialGrid3D::new(14);

        for _ in 0..35 {
            resolve_collisions_3d(
                &mut sx,
                &mut sy,
                &mut sz,
                &mut svx,
                &mut svy,
                &mut svz,
                &r,
                &inv_mass,
                &field_idx,
                &mut grid,
                globe_radius,
                collision_margin,
                0.0,
                0.0,
                -1,
            );
        }

        assert_eq!(grid.dim, 48, "expected grid.dim == 48 on skewed distribution");
        let min_chord = chord_from_arc((r[19] + r[500] + collision_margin) * inv_globe);
        let final_chord = chord_dist(sx[19], sy[19], sz[19], sx[500], sy[500], sz[500]);
        assert!(
            final_chord >= min_chord - 1e-3,
            "expected hub-normal pair to separate: {final_chord} < {min_chord}"
        );
    }

    #[test]
    fn select_hubs_caps_count_when_many_nodes_exceed_max_dim_target() {
        let globe_radius = 660.0;
        let collision_margin = 3.0_f32;
        let inv_globe = 1.0 / globe_radius;
        let n = 200; // max_hubs = 200 / 16 = 12

        // 25 nodes exceed r_target (~13.0), with top 12 in 22..26 and next 13 in 14..16
        let mut r = vec![6.0_f32; n];
        for i in 0..12 {
            r[i] = 22.0 + (i as f32) * 0.3;
        }
        for i in 12..25 {
            r[i] = 14.0 + ((i - 12) as f32) * 0.15;
        }
        let max_r = r.iter().copied().fold(4.0_f32, f32::max);
        let dim_all = adaptive_dim_for_radius(max_r, collision_margin, inv_globe);

        let mut hubs = Vec::new();
        let mut scratch = Vec::new();
        let (_limit, normal_max_r) =
            select_hubs(&r, max_r, collision_margin, inv_globe, &mut hubs, &mut scratch);

        assert!(
            !hubs.is_empty() && hubs.len() <= n / 16,
            "expected capped hubs <= {}, got {}",
            n / 16,
            hubs.len()
        );
        let dim_split = adaptive_dim_for_radius(normal_max_r, collision_margin, inv_globe);
        assert!(
            dim_split > dim_all,
            "expected capped hub-split to raise dim ({dim_split} > {dim_all})"
        );
    }
}
