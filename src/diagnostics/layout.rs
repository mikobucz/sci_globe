//! Spatial and topological layout diagnostics (k-NN purity, trapping, overlap audit).

use super::data::LoadedScenario;
use super::profiler::StepProfile;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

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

    // Precompute all-pairs geodesic distances (in radians) for exact k-NN and overlap audit
    let mut dists_rad = vec![0.0f32; n * n];
    let mut physical_overlapping_pairs = 0usize;
    let mut overlap_sum_px = 0.0f32;
    let mut max_overlap_px = 0.0f32;
    let mut screen_foreshortened_overlaps = 0usize;

    for i in 0..n {
        let ax = u.sx[i];
        let ay = u.sy[i];
        let az = u.sz[i];
        for j in (i + 1)..n {
            let dot = (ax * u.sx[j] + ay * u.sy[j] + az * u.sz[j]).clamp(-1.0, 1.0);
            let theta = dot.acos();
            dists_rad[i * n + j] = theta;
            dists_rad[j * n + i] = theta;

            // Physical arc distance in globe pixels vs sum of radii
            let arc_px = theta * u.globe_radius;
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
            } else {
                // Check if visible on front hemisphere (z > 0.1) and overlapping on 2D orthographic screen
                if az > 0.1 && u.sz[j] > 0.1 {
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

    for i in 0..n {
        let mut order: Vec<usize> = (0..n).filter(|&j| j != i).collect();
        let row_off = i * n;
        order.sort_by(|&a, &b| {
            dists_rad[row_off + a]
                .partial_cmp(&dists_rad[row_off + b])
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let fi = u.field_idx[i];
        let mut same_cnt = 0usize;
        let mut field_votes: HashMap<u16, usize> = HashMap::new();

        for &nb in &order[..k_neighbors] {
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
    }

    // 2. Connected Citation Distance vs Random Distance
    let mut connected_ang_sum = 0.0f32;
    let mut within_25deg_cnt = 0usize;
    for e in 0..m {
        let ui = u.edge_u[e] as usize;
        let vi = u.edge_v[e] as usize;
        let deg_ang = dists_rad[ui * n + vi].to_degrees();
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
    for i in (0..n).step_by(step_stride) {
        for j in ((i + 1)..n).step_by(step_stride) {
            rand_ang_sum += dists_rad[i * n + j].to_degrees();
            rand_pairs += 1;
        }
    }
    let mean_random_angle_deg = if rand_pairs > 0 {
        rand_ang_sum / (rand_pairs as f32)
    } else {
        90.0
    };

    // 3. Continent Fragmentation per Discipline (BFS on spatial proximity graph)
    let mut discipline_continents = Vec::new();
    for (z_idx, zone) in scen.zones.iter().enumerate() {
        let f_nodes: Vec<usize> = (0..n)
            .filter(|&i| u.field_idx[i] as usize == z_idx)
            .collect();
        if f_nodes.is_empty() {
            continue;
        }
        let mut visited: HashSet<usize> = HashSet::new();
        let mut comp_sizes = Vec::new();

        for &start in &f_nodes {
            if visited.contains(&start) {
                continue;
            }
            let mut q = vec![start];
            visited.insert(start);
            let mut c_size = 0usize;
            while let Some(curr) = q.pop() {
                c_size += 1;
                for &cand in &f_nodes {
                    if !visited.contains(&cand) {
                        // Consider two same-field papers part of the same landmass if within ~14 degrees or 3.5x sum of radii
                        let thresh_rad =
                            ((u.r[curr] + u.r[cand]) * 3.5 / u.globe_radius).max(0.20);
                        if dists_rad[curr * n + cand] <= thresh_rad {
                            visited.insert(cand);
                            q.push(cand);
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
        let mut order: Vec<usize> = (0..n).filter(|&j| j != idx).collect();
        let row_off = idx * n;
        order.sort_by(|&a, &b| {
            dists_rad[row_off + a]
                .partial_cmp(&dists_rad[row_off + b])
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let neighbors = order
            .into_iter()
            .take(6)
            .map(|nb| {
                let is_1hop = one_hop[idx].contains(&nb);
                let is_2hop = !is_1hop
                    && scen.adj[idx]
                        .iter()
                        .any(|&mid| one_hop[mid].contains(&nb));
                NeighborEntry {
                    idx: nb,
                    title: scen.nodes[nb].title.clone(),
                    field_name: scen.nodes[nb].field_name.clone(),
                    dist_deg: dists_rad[row_off + nb].to_degrees(),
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
        knn_field_purity_pct: (total_same_field_ratio * 100.0) / (n.max(1) as f32),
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
        trapped_pct: (trapped_count as f32) * 100.0 / (n.max(1) as f32),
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

