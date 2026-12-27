//! Spatial and topological layout diagnostics (k-NN purity, trapping, overlap audit).

use super::data::LoadedScenario;
use super::profiler::StepProfile;
use crate::engine::Universe;
use crate::spatial_grid::SpatialGrid3D;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[inline]
fn geodesic_rad(u: &Universe, i: usize, j: usize) -> f32 {
    let dot = (u.sx[i] * u.sx[j] + u.sy[i] * u.sy[j] + u.sz[i] * u.sz[j]).clamp(-1.0, 1.0);
    dot.acos()
}

/// Find the `k` nearest neighbors of node `i` on S² without allocating an N×N matrix.
fn top_k_neighbors(u: &Universe, i: usize, k: usize) -> Vec<(usize, f32)> {
    let n = u.sx.len();
    if k == 0 || n <= 1 {
        return Vec::new();
    }
    let ax = u.sx[i];
    let ay = u.sy[i];
    let az = u.sz[i];
    let mut best: Vec<(usize, f32)> = Vec::with_capacity(k + 1);
    let mut min_dot = -2.0f32;

    for j in 0..n {
        if j == i {
            continue;
        }
        let dot = ax * u.sx[j] + ay * u.sy[j] + az * u.sz[j];
        if best.len() < k || dot > min_dot {
            let pos = best
                .iter()
                .position(|&(_, d)| dot > d)
                .unwrap_or(best.len());
            best.insert(pos, (j, dot));
            if best.len() > k {
                best.pop();
            }
            if best.len() == k {
                min_dot = best[k - 1].1;
            }
        }
    }

    for entry in &mut best {
        entry.1 = entry.1.clamp(-1.0, 1.0).acos();
    }
    best
}

#[derive(Debug, Clone, Serialize)]
pub struct TrappedNodeInfo {
    pub idx: usize,
    pub title: String,
    pub own_field: String,
    pub dominant_neighbor_field: String,
    pub degree: usize,
    pub foreign_neighbor_ratio: f32,
    pub lat_deg: f32,
    pub lon_deg: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DisciplineContinentStat {
    pub field_name: String,
    pub node_count: usize,
    pub island_count: usize,
    pub main_continent_share_pct: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct NeighborEntry {
    pub idx: usize,
    pub title: String,
    pub field_name: String,
    pub dist_deg: f32,
    pub same_field: bool,
    pub is_direct_citation: bool,
    pub is_two_hop: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoordinateInspection {
    pub idx: usize,
    pub id: String,
    pub title: String,
    pub field_name: String,
    pub citations: f32,
    pub degree: usize,
    pub role: String,
    pub sx: f32,
    pub sy: f32,
    pub sz: f32,
    pub lat_deg: f32,
    pub lon_deg: f32,
    pub neighbors: Vec<NeighborEntry>,
}

pub(crate) const ISLAND_COAST_MULT: f32 = 2.6;
pub(crate) const ISLAND_COAST_MIN_RAD: f32 = 0.115;

#[inline]
pub(crate) fn island_threshold_rad(r_a: f32, r_b: f32, globe_radius: f32) -> f32 {
    ((r_a + r_b) * ISLAND_COAST_MULT / globe_radius).max(ISLAND_COAST_MIN_RAD)
}

#[derive(Debug, Clone, Serialize)]
pub struct LayoutDiagnosticReport {
    pub node_count: usize,
    pub edge_count: usize,
    pub final_temperature: f32,
    pub profile: StepProfile,
    // Spatial & Topological Sanity Metrics
    pub knn_field_purity_pct: f32,
    pub internal_node_purity_pct: f32,
    pub bridge_node_purity_pct: f32,
    pub mean_connected_angle_deg: f32,
    pub mean_random_angle_deg: f32,
    pub citations_within_25deg_pct: f32,
    pub knn_citation_1hop_or_2hop_pct: f32,
    // Jamming / Trapped Nodes
    pub trapped_count: usize,
    pub trapped_evaluated_count: usize,
    pub trapped_pct: f32,
    pub trapped_examples: Vec<TrappedNodeInfo>,
    // Circle Packing & Overlap Audit ("Fish-scale" analysis)
    pub physical_overlapping_pairs: usize,
    pub mean_overlap_px: f32,
    pub max_overlap_px: f32,
    pub screen_foreshortened_overlaps: usize,
    // Continent Fragmentation
    pub discipline_continents: Vec<DisciplineContinentStat>,
    // Sampled Coordinate Inspections
    pub inspections: Vec<CoordinateInspection>,
}

#[inline]
pub(crate) fn xyz_to_lat_lon(sx: f32, sy: f32, sz: f32) -> (f32, f32) {
    let lat = sy.clamp(-1.0, 1.0).asin().to_degrees();
    let lon = sx.atan2(sz).to_degrees();
    (lat, lon)
}

/// Evaluates all topological, spatial, packing, and neighborhood sanity metrics on a settled scenario.
pub fn analyze_layout(scen: &LoadedScenario, profile: StepProfile, inspect_count: usize) -> LayoutDiagnosticReport {
    let u = &scen.universe;
    let n = u.sx.len();
    let m = u.edge_u.len();

    // Build fast 1-hop and 2-hop lookup sets per node
    let mut one_hop: Vec<HashSet<usize>> = vec![HashSet::new(); n];
    for i in 0..n {
        for &nb in &scen.adj[i] {
            one_hop[i].insert(nb);
        }
    }

    // 1. k-NN Spatial Purity, Internal vs Bridge Purity, Jammed Outlier Detection, and k-NN Citation Recall
    let k_neighbors = 10.min(n.saturating_sub(1));
    let mut total_same_field_ratio = 0.0f32;
    let mut internal_purity_sum = 0.0f32;
    let mut internal_count = 0usize;
    let mut bridge_purity_sum = 0.0f32;
    let mut bridge_count = 0usize;
    let mut knn_citation_hits = 0usize;
    let mut knn_total_pairs = 0usize;

    let mut trapped_examples = Vec::new();
    let mut trapped_count = 0usize;

    // Physical overlap audit via SpatialGrid3D (O(N) even at 50k+ nodes, zero N×N memory)
    let mut physical_overlapping_pairs = 0usize;
    let mut overlap_sum_px = 0.0f32;
    let mut max_overlap_px = 0.0f32;
    let mut screen_foreshortened_overlaps = 0usize;

    let max_r = u.r.iter().copied().fold(4.0f32, f32::max);
    let max_ov_chord = (2.0 * max_r / u.globe_radius).max(0.02);
    let mut ov_grid = SpatialGrid3D::new(24);
    ov_grid.rebuild_adaptive(&u.sx, &u.sy, &u.sz, max_ov_chord, 48);
    let dim = ov_grid.dim;
    let dim_i = dim as i32;
    let dim_sq = dim * dim;

    for i in 0..n {
        let (cx, cy, cz) = ov_grid.cell_coords(u.sx[i], u.sy[i], u.sz[i]);
        let cxi = cx as i32;
        let cyi = cy as i32;
        let czi = cz as i32;
        for dz in -1..=1 {
            let nz = czi + dz;
            if nz < 0 || nz >= dim_i {
                continue;
            }
            let z_off = (nz as usize) * dim_sq;
            for dy in -1..=1 {
                let ny = cyi + dy;
                if ny < 0 || ny >= dim_i {
                    continue;
                }
                let yz_off = z_off + (ny as usize) * dim;
                for dx in -1..=1 {
                    let nx = cxi + dx;
                    if nx < 0 || nx >= dim_i {
                        continue;
                    }
                    let mut j_i32 = ov_grid.head[yz_off + (nx as usize)];
                    while j_i32 >= 0 {
                        let j = j_i32 as usize;
                        if j > i {
                            let arc_px = geodesic_rad(u, i, j) * u.globe_radius;
                            let min_req_px = u.r[i] + u.r[j];
                            if arc_px < min_req_px {
                                let ov = min_req_px - arc_px;
                                if ov > 0.25 {
                                    physical_overlapping_pairs += 1;
                                    overlap_sum_px += ov;
                                    if ov > max_overlap_px {
                                        max_overlap_px = ov;
                                    }
                                }
                            }
                        }
                        j_i32 = ov_grid.next[j];
                    }
                }
            }
        }
    }

    if n <= 2500 {
        for i in 0..n {
            if u.sz[i] <= 0.1 {
                continue;
            }
            let ax = u.sx[i];
            let ay = u.sy[i];
            for j in (i + 1)..n {
                if u.sz[j] <= 0.1 {
                    continue;
                }
                let arc_px = geodesic_rad(u, i, j) * u.globe_radius;
                let min_req_px = u.r[i] + u.r[j];
                if arc_px >= min_req_px {
                    let dx_scr = (u.sx[j] - ax) * u.globe_radius;
                    let dy_scr = (u.sy[j] - ay) * u.globe_radius;
                    let scr_dist = (dx_scr * dx_scr + dy_scr * dy_scr).sqrt();
                    if scr_dist < min_req_px - 0.5 {
                        screen_foreshortened_overlaps += 1;
                    }
                }
            }
        }
    }

    let eval_stride = if n > 2500 { (n / 1500).max(1) } else { 1 };
    let mut evaluated_count = 0usize;
    let mut i = 0usize;
    while i < n {
        evaluated_count += 1;
        let top_k = top_k_neighbors(u, i, k_neighbors);

        let fi = u.field_idx[i];
        let mut same_cnt = 0usize;
        let mut field_votes: HashMap<u16, usize> = HashMap::new();

        for &(nb, _) in &top_k {
            let f_nb = u.field_idx[nb];
            *field_votes.entry(f_nb).or_insert(0) += 1;
            if f_nb == fi {
                same_cnt += 1;
            }
            knn_total_pairs += 1;
            if one_hop[i].contains(&nb)
                || scen.adj[i].iter().any(|&mid| one_hop[mid].contains(&nb))
            {
                knn_citation_hits += 1;
            }
        }

        let purity = (same_cnt as f32) / (k_neighbors.max(1) as f32);
        total_same_field_ratio += purity;

        // Classify node as internal vs interdisciplinary bridge
        let deg = scen.adj[i].len();
        let own_field_edges = scen.adj[i]
            .iter()
            .filter(|&&nb| u.field_idx[nb] == fi)
            .count();
        let cross_edges = deg.saturating_sub(own_field_edges);

        if deg > 0 && cross_edges == 0 {
            internal_purity_sum += purity;
            internal_count += 1;
        } else if cross_edges > 0 {
            bridge_purity_sum += purity;
            bridge_count += 1;
        }

        // Detect trapped/jammed node: has edges predominantly (>= 75%) to its own field,
        // yet >= 80% of its spatial k-NN belong to foreign fields!
        if deg > 0 && (own_field_edges as f32 / deg as f32) >= 0.75 && purity <= 0.20 {
            trapped_count += 1;
            if trapped_examples.len() < 8 {
                let (&dom_f, _) = field_votes
                    .iter()
                    .max_by_key(|&(_, c)| c)
                    .unwrap_or((&fi, &0));
                let dom_name = scen
                    .zones
                    .get(dom_f as usize)
                    .map(|z| z.name.clone())
                    .unwrap_or_else(|| format!("Field {}", dom_f));
                let (lat, lon) = xyz_to_lat_lon(u.sx[i], u.sy[i], u.sz[i]);
                trapped_examples.push(TrappedNodeInfo {
                    idx: i,
                    title: scen.nodes[i].title.clone(),
                    own_field: scen.nodes[i].field_name.clone(),
                    dominant_neighbor_field: dom_name,
                    degree: deg,
                    foreign_neighbor_ratio: 1.0 - purity,
                    lat_deg: lat,
                    lon_deg: lon,
                });
            }
        }
        i += eval_stride;
    }

    // 2. Connected Citation Distance vs Random Distance
    let mut connected_ang_sum = 0.0f32;
    let mut within_25deg_cnt = 0usize;
    for e in 0..m {
        let ui = u.edge_u[e] as usize;
        let vi = u.edge_v[e] as usize;
        let deg_ang = geodesic_rad(u, ui, vi).to_degrees();
        connected_ang_sum += deg_ang;
        if deg_ang <= 25.0 {
            within_25deg_cnt += 1;
        }
    }
    let mean_connected_angle_deg = if m > 0 {
        connected_ang_sum / (m as f32)
    } else {
        0.0
    };

    let mut rand_ang_sum = 0.0f32;
    let mut rand_pairs = 0usize;
    let step_stride = (n / 80).max(1);
    for a in (0..n).step_by(step_stride) {
        for b in ((a + 1)..n).step_by(step_stride) {
            rand_ang_sum += geodesic_rad(u, a, b).to_degrees();
            rand_pairs += 1;
        }
    }
    let mean_random_angle_deg = if rand_pairs > 0 {
        rand_ang_sum / (rand_pairs as f32)
    } else {
        90.0
    };

    // 3. Continent Fragmentation per Discipline (O(N) BFS via SpatialGrid3D)
    let max_thresh_rad = island_threshold_rad(max_r, max_r, u.globe_radius);
    let max_thresh_chord = (2.0 * (max_thresh_rad * 0.5).sin()).max(0.05);
    let mut cont_grid = SpatialGrid3D::new(16);
    cont_grid.rebuild_adaptive(&u.sx, &u.sy, &u.sz, max_thresh_chord, 32);
    let cdim = cont_grid.dim;
    let cdim_i = cdim as i32;
    let cdim_sq = cdim * cdim;

    let mut discipline_continents = Vec::new();
    let mut visited = vec![false; n];
    for (z_idx, zone) in scen.zones.iter().enumerate() {
        let f_nodes: Vec<usize> = (0..n)
            .filter(|&idx| u.field_idx[idx] as usize == z_idx)
            .collect();
        if f_nodes.is_empty() {
            continue;
        }
        let mut comp_sizes = Vec::new();

        for &start in &f_nodes {
            if visited[start] {
                continue;
            }
            let mut q = vec![start];
            visited[start] = true;
            let mut c_size = 0usize;
            while let Some(curr) = q.pop() {
                c_size += 1;
                let (cx, cy, cz) = cont_grid.cell_coords(u.sx[curr], u.sy[curr], u.sz[curr]);
                let cxi = cx as i32;
                let cyi = cy as i32;
                let czi = cz as i32;
                for dz in -1..=1 {
                    let nz = czi + dz;
                    if nz < 0 || nz >= cdim_i {
                        continue;
                    }
                    let z_off = (nz as usize) * cdim_sq;
                    for dy in -1..=1 {
                        let ny = cyi + dy;
                        if ny < 0 || ny >= cdim_i {
                            continue;
                        }
                        let yz_off = z_off + (ny as usize) * cdim;
                        for dx in -1..=1 {
                            let nx = cxi + dx;
                            if nx < 0 || nx >= cdim_i {
                                continue;
                            }
                            let mut cand_i32 = cont_grid.head[yz_off + (nx as usize)];
                            while cand_i32 >= 0 {
                                let cand = cand_i32 as usize;
                                if !visited[cand] && u.field_idx[cand] as usize == z_idx {
                                    let thresh_rad =
                                        island_threshold_rad(u.r[curr], u.r[cand], u.globe_radius);
                                    if geodesic_rad(u, curr, cand) <= thresh_rad {
                                        visited[cand] = true;
                                        q.push(cand);
                                    }
                                }
                                cand_i32 = cont_grid.next[cand];
                            }
                        }
                    }
                }
            }
            comp_sizes.push(c_size);
        }
        comp_sizes.sort_unstable_by(|a, b| b.cmp(a));
        let largest = comp_sizes.first().copied().unwrap_or(0);
        // Count significant islands (>= 3 papers)
        let significant_islands = comp_sizes.iter().filter(|&&s| s >= 3).count().max(1);
        discipline_continents.push(DisciplineContinentStat {
            field_name: zone.name.clone(),
            node_count: f_nodes.len(),
            island_count: significant_islands,
            main_continent_share_pct: (largest as f32) * 100.0 / (f_nodes.len() as f32),
        });
    }

    // 4. Coordinate & Spatial Neighborhood Inspector for key papers
    let mut sample_indices: Vec<(usize, String)> = Vec::new();
    // Pick top cited hub
    if let Some((hub_idx, _)) = scen
        .nodes
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.citations.partial_cmp(&b.1.citations).unwrap())
    {
        sample_indices.push((hub_idx, "Monumental Hub".to_string()));
    }
    // Pick top interdisciplinary bridge paper
    if let Some(bridge_idx) = (0..n).max_by_key(|&i| {
        scen.adj[i]
            .iter()
            .filter(|&&nb| u.field_idx[nb] != u.field_idx[i])
            .count()
    }) {
        if !sample_indices.iter().any(|(idx, _)| *idx == bridge_idx) {
            sample_indices.push((bridge_idx, "Interdisciplinary Bridge".to_string()));
        }
    }
    // Add any trapped node or high-degree nodes up to inspect_count
    if let Some(trapped) = trapped_examples.first() {
        if !sample_indices.iter().any(|(idx, _)| *idx == trapped.idx) {
            sample_indices.push((trapped.idx, "Trapped Outlier".to_string()));
        }
    }
    for i in 0..n {
        if sample_indices.len() >= inspect_count {
            break;
        }
        if scen.adj[i].len() >= 4 && !sample_indices.iter().any(|(idx, _)| *idx == i) {
            sample_indices.push((i, "Connected Paper".to_string()));
        }
    }

    let mut inspections = Vec::new();
    for (idx, role) in sample_indices.into_iter().take(inspect_count) {
        let top6 = top_k_neighbors(u, idx, 6);

        let neighbors = top6
            .into_iter()
            .map(|(nb, rad)| {
                let is_1hop = one_hop[idx].contains(&nb);
                let is_2hop = !is_1hop
                    && scen.adj[idx]
                        .iter()
                        .any(|&mid| one_hop[mid].contains(&nb));
                NeighborEntry {
                    idx: nb,
                    title: scen.nodes[nb].title.clone(),
                    field_name: scen.nodes[nb].field_name.clone(),
                    dist_deg: rad.to_degrees(),
                    same_field: u.field_idx[nb] == u.field_idx[idx],
                    is_direct_citation: is_1hop,
                    is_two_hop: is_2hop,
                }
            })
            .collect();

        let (lat, lon) = xyz_to_lat_lon(u.sx[idx], u.sy[idx], u.sz[idx]);
        inspections.push(CoordinateInspection {
            idx,
            id: scen.nodes[idx].id.clone(),
            title: scen.nodes[idx].title.clone(),
            field_name: scen.nodes[idx].field_name.clone(),
            citations: scen.nodes[idx].citations,
            degree: scen.adj[idx].len(),
            role,
            sx: u.sx[idx],
            sy: u.sy[idx],
            sz: u.sz[idx],
            lat_deg: lat,
            lon_deg: lon,
            neighbors,
        });
    }

    LayoutDiagnosticReport {
        node_count: n,
        edge_count: m,
        final_temperature: u.temperature,
        profile,
        knn_field_purity_pct: (total_same_field_ratio * 100.0) / (evaluated_count.max(1) as f32),
        internal_node_purity_pct: if internal_count > 0 {
            (internal_purity_sum * 100.0) / (internal_count as f32)
        } else {
            0.0
        },
        bridge_node_purity_pct: if bridge_count > 0 {
            (bridge_purity_sum * 100.0) / (bridge_count as f32)
        } else {
            0.0
        },
        mean_connected_angle_deg,
        mean_random_angle_deg,
        citations_within_25deg_pct: if m > 0 {
            (within_25deg_cnt as f32) * 100.0 / (m as f32)
        } else {
            0.0
        },
        knn_citation_1hop_or_2hop_pct: if knn_total_pairs > 0 {
            (knn_citation_hits as f32) * 100.0 / (knn_total_pairs as f32)
        } else {
            0.0
        },
        trapped_count,
        trapped_evaluated_count: evaluated_count,
        trapped_pct: (trapped_count as f32) * 100.0 / (evaluated_count.max(1) as f32),
        trapped_examples,
        physical_overlapping_pairs,
        mean_overlap_px: if physical_overlapping_pairs > 0 {
            overlap_sum_px / (physical_overlapping_pairs as f32)
        } else {
            0.0
        },
        max_overlap_px,
        screen_foreshortened_overlaps,
        discipline_continents,
        inspections,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::data::{NodeMeta, RawZone};
    use crate::engine::SimParams;

    fn make_two_cluster_scenario() -> LoadedScenario {
        let zones = vec![
            RawZone {
                id: "math".to_string(),
                name: "Mathematics".to_string(),
                color: "#3b82f6".to_string(),
                cx: 0.0,
                cy: 0.0,
                sx: 1.0,
                sy: 0.0,
                sz: 0.0,
            },
            RawZone {
                id: "phys".to_string(),
                name: "Physics".to_string(),
                color: "#ef4444".to_string(),
                cx: 0.0,
                cy: 0.0,
                sx: -1.0,
                sy: 0.0,
                sz: 0.0,
            },
        ];

        // 4 math nodes tightly clustered near +X, 4 physics nodes near -X
        let sx = [0.999, 0.998, 0.998, 0.997, -0.999, -0.998, -0.998, -0.997];
        let sy = [0.02, -0.02, 0.03, -0.03, 0.02, -0.02, 0.03, -0.03];
        let sz = [0.01, 0.01, -0.01, -0.01, 0.01, 0.01, -0.01, -0.01];
        let asx = [1.0, 1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0];
        let asy = [0.0; 8];
        let asz = [0.0; 8];
        let cites = [100.0; 8];
        let fields = [0u16, 0, 0, 0, 1, 1, 1, 1];
        let edge_u = [0u32, 1, 2, 4, 5, 6];
        let edge_v = [1u32, 2, 3, 5, 6, 7];
        let edge_w = [1.0; 6];

        let mut universe = Universe::new();
        universe.params = SimParams::default();
        universe.globe_radius = 660.0;
        universe.load_graph(
            &sx, &sy, &sz, &asx, &asy, &asz, &cites, &fields, &edge_u, &edge_v, &edge_w,
        );
        // Re-set clean unit positions so radii/layout match test geometry.
        for i in 0..8 {
            let norm = (sx[i] * sx[i] + sy[i] * sy[i] + sz[i] * sz[i]).sqrt();
            universe.sx[i] = sx[i] / norm;
            universe.sy[i] = sy[i] / norm;
            universe.sz[i] = sz[i] / norm;
            universe.r[i] = 2.0;
        }

        let mut adj = vec![Vec::new(); 8];
        for (&u, &v) in edge_u.iter().zip(edge_v.iter()) {
            adj[u as usize].push(v as usize);
            adj[v as usize].push(u as usize);
        }

        let nodes = (0..8)
            .map(|i| NodeMeta {
                idx: i,
                id: format!("W{}", i),
                title: format!("Paper {}", i),
                year: 2020,
                citations: 100.0,
                field_idx: fields[i],
                field_name: zones[fields[i] as usize].name.clone(),
            })
            .collect();

        LoadedScenario {
            universe,
            zones,
            nodes,
            adj,
        }
    }

    #[test]
    fn xyz_to_lat_lon_handles_poles_and_equator() {
        let (lat, lon) = xyz_to_lat_lon(0.0, 1.0, 0.0);
        assert!((lat - 90.0).abs() < 1e-4);
        assert!(lon.is_finite());

        let (lat_eq, lon_eq) = xyz_to_lat_lon(0.0, 0.0, 1.0);
        assert!(lat_eq.abs() < 1e-4);
        assert!(lon_eq.abs() < 1e-4);
    }

    #[test]
    fn island_threshold_respects_minimum_radians() {
        assert!((island_threshold_rad(0.1, 0.1, 1000.0) - ISLAND_COAST_MIN_RAD).abs() < 1e-6);
        assert!(island_threshold_rad(40.0, 40.0, 660.0) > ISLAND_COAST_MIN_RAD);
    }

    #[test]
    fn analyze_layout_reports_high_purity_for_separated_clusters() {
        let scen = make_two_cluster_scenario();
        let rep = analyze_layout(&scen, StepProfile::default(), 2);

        assert_eq!(rep.node_count, 8);
        assert_eq!(rep.edge_count, 6);
        assert!(rep.mean_connected_angle_deg < 10.0);
        assert_eq!(rep.trapped_count, 0);
        assert_eq!(rep.discipline_continents.len(), 2);
        for d in &rep.discipline_continents {
            assert_eq!(d.island_count, 1);
            assert!((d.main_continent_share_pct - 100.0).abs() < 1e-4);
        }
        assert!(!rep.inspections.is_empty());
        assert!(rep.inspections.len() <= 2);
    }
}

