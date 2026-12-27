//! 3D spherical island cartography (connected spatial clusters, purity, TF-IDF keywords).

use super::data::LoadedScenario;
use super::layout::{island_threshold_rad, xyz_to_lat_lon};
use crate::spatial_grid::SpatialGrid3D;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize)]
pub struct IslandPaperSummary {
    pub idx: usize,
    pub title: String,
    pub year: i32,
    pub citations: f32,
    pub internal_deg: usize,
    pub total_deg: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct IslandBorderNeighbor {
    pub foreign_field: String,
    pub foreign_island_rank: usize,
    pub min_border_gap_deg: f32,
    pub citation_bridges: usize,
    pub sample_bridge_pair: Option<(usize, String, usize, String)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IslandDossier {
    pub field_name: String,
    pub island_rank: usize,
    pub node_count: usize,
    pub center_lat_deg: f32,
    pub center_lon_deg: f32,
    pub radius_deg: f32,
    pub internal_edges: usize,
    pub external_same_field_edges: usize,
    pub external_cross_field_edges: usize,
    pub internal_retention_pct: f32,
    pub isolated_nodes: usize,
    pub top_foreign_partner: String,
    pub keywords_tfidf: Vec<String>,
    pub core_papers: Vec<IslandPaperSummary>,
    pub closest_foreign_neighbors: Vec<IslandBorderNeighbor>,
}

fn tokenize_title(title: &str) -> Vec<String> {
    const STOP_WORDS: &[&str] = &[
        "the", "of", "and", "in", "for", "to", "a", "with", "on", "by", "from", "an", "as", "at",
        "is", "are", "or", "be", "into", "that", "this", "its", "their", "between", "through",
        "under", "over", "after", "before", "during", "without", "within", "towards", "toward",
        "method", "methods", "approach", "approaches", "analysis", "study", "studies", "theory",
        "model", "models", "modeling", "modelling", "using", "based", "new", "review", "overview",
        "introduction", "principles", "application", "applications", "system", "systems", "effect",
        "effects", "role", "properties", "structure", "structures", "general", "simple", "fast",
        "high", "low", "large", "small", "scale", "data", "research", "science", "scientific",
        "handbook", "guide", "manual", "edition", "vol", "volume", "part", "ii", "iii", "one",
        "two", "three", "first", "second", "some", "modern", "applied", "practical", "foundations",
        "concepts", "perspectives", "advances", "progress", "evaluation", "assessment",
    ];
    let stop: HashSet<&str> = STOP_WORDS.iter().copied().collect();

    title
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .map(|w| w.trim_matches('-').to_lowercase())
        .filter(|w| w.len() >= 3 && !w.chars().all(|c| c.is_ascii_digit()) && !stop.contains(w.as_str()))
        .collect()
}

/// Discovers and profiles individual spatial islands per discipline on the settled sphere.
pub fn analyze_islands(scen: &LoadedScenario, min_island_size: usize) -> Vec<IslandDossier> {
    let u = &scen.universe;
    let n = u.sx.len();

    // Global document frequency for TF-IDF keyword extraction
    let mut node_tokens: Vec<Vec<String>> = Vec::with_capacity(n);
    let mut doc_freq: HashMap<String, usize> = HashMap::new();
    for i in 0..n {
        let toks = tokenize_title(&scen.nodes[i].title);
        let uniq: HashSet<String> = toks.iter().cloned().collect();
        for w in uniq {
            *doc_freq.entry(w).or_insert(0) += 1;
        }
        node_tokens.push(toks);
    }

    let max_r = u.r.iter().copied().fold(4.0f32, f32::max);
    let max_thresh_rad = island_threshold_rad(max_r, max_r, u.globe_radius);
    let max_thresh_chord = (2.0 * (max_thresh_rad * 0.5).sin()).max(0.05);
    let mut isl_grid = SpatialGrid3D::new(16);
    isl_grid.rebuild_adaptive(&u.sx, &u.sy, &u.sz, max_thresh_chord, 32);
    let gdim = isl_grid.dim;
    let gdim_i = gdim as i32;
    let gdim_sq = gdim * gdim;

    let mut dossiers = Vec::new();
    let mut island_members: Vec<Vec<usize>> = Vec::new();
    let mut island_centers: Vec<(f32, f32, f32)> = Vec::new();
    let mut visited = vec![false; n];

    for (z_idx, zone) in scen.zones.iter().enumerate() {
        let f_nodes: Vec<usize> = (0..n)
            .filter(|&i| u.field_idx[i] as usize == z_idx)
            .collect();
        if f_nodes.is_empty() {
            continue;
        }

        let mut components: Vec<Vec<usize>> = Vec::new();

        for &start in &f_nodes {
            if visited[start] {
                continue;
            }
            let mut comp = Vec::new();
            let mut q = vec![start];
            visited[start] = true;
            while let Some(curr) = q.pop() {
                comp.push(curr);
                let ax = u.sx[curr];
                let ay = u.sy[curr];
                let az = u.sz[curr];
                let (cx, cy, cz) = isl_grid.cell_coords(ax, ay, az);
                let cxi = cx as i32;
                let cyi = cy as i32;
                let czi = cz as i32;
                for dz in -1..=1 {
                    let nz = czi + dz;
                    if nz < 0 || nz >= gdim_i {
                        continue;
                    }
                    let z_off = (nz as usize) * gdim_sq;
                    for dy in -1..=1 {
                        let ny = cyi + dy;
                        if ny < 0 || ny >= gdim_i {
                            continue;
                        }
                        let yz_off = z_off + (ny as usize) * gdim;
                        for dx in -1..=1 {
                            let nx = cxi + dx;
                            if nx < 0 || nx >= gdim_i {
                                continue;
                            }
                            let mut cand_i32 = isl_grid.head[yz_off + (nx as usize)];
                            while cand_i32 >= 0 {
                                let cand = cand_i32 as usize;
                                if !visited[cand] && u.field_idx[cand] as usize == z_idx {
                                    let dot = (ax * u.sx[cand] + ay * u.sy[cand] + az * u.sz[cand])
                                        .clamp(-1.0, 1.0);
                                    let theta = dot.acos();
                                    let thresh_rad =
                                        island_threshold_rad(u.r[curr], u.r[cand], u.globe_radius);
                                    if theta <= thresh_rad {
                                        visited[cand] = true;
                                        q.push(cand);
                                    }
                                }
                                cand_i32 = isl_grid.next[cand];
                            }
                        }
                    }
                }
            }
            components.push(comp);
        }

        components.sort_by(|a, b| b.len().cmp(&a.len()));

        for (rank, comp) in components.into_iter().enumerate() {
            if comp.len() < min_island_size {
                continue;
            }
            let comp_set: HashSet<usize> = comp.iter().copied().collect();

            // Spherical centroid & angular radius
            let mut cx = 0.0f32;
            let mut cy = 0.0f32;
            let mut cz = 0.0f32;
            for &idx in &comp {
                cx += u.sx[idx];
                cy += u.sy[idx];
                cz += u.sz[idx];
            }
            let c_len = (cx * cx + cy * cy + cz * cz).sqrt().max(1e-5);
            cx /= c_len;
            cy /= c_len;
            cz /= c_len;
            let (lat_deg, lon_deg) = xyz_to_lat_lon(cx, cy, cz);

            let mut max_rad_deg = 0.0f32;
            for &idx in &comp {
                let dot = (cx * u.sx[idx] + cy * u.sy[idx] + cz * u.sz[idx]).clamp(-1.0, 1.0);
                let ang = dot.acos().to_degrees();
                if ang > max_rad_deg {
                    max_rad_deg = ang;
                }
            }

            // Edge accounting
            let mut internal_edges_double = 0usize;
            let mut ext_same_field = 0usize;
            let mut ext_cross_field = 0usize;
            let mut isolated_nodes = 0usize;
            let mut foreign_counts: HashMap<u16, usize> = HashMap::new();
            let mut per_node_internal_deg: HashMap<usize, usize> = HashMap::new();

            for &idx in &comp {
                if scen.adj[idx].is_empty() {
                    isolated_nodes += 1;
                }
                let mut ideg = 0usize;
                for &nb in &scen.adj[idx] {
                    if comp_set.contains(&nb) {
                        internal_edges_double += 1;
                        ideg += 1;
                    } else if u.field_idx[nb] as usize == z_idx {
                        ext_same_field += 1;
                    } else {
                        ext_cross_field += 1;
                        *foreign_counts.entry(u.field_idx[nb]).or_insert(0) += 1;
                    }
                }
                per_node_internal_deg.insert(idx, ideg);
            }
            let internal_edges = internal_edges_double / 2;
            let total_same_stubs = internal_edges_double + ext_same_field;
            let internal_retention_pct = if total_same_stubs > 0 {
                (internal_edges_double as f32) * 100.0 / (total_same_stubs as f32)
            } else {
                0.0
            };

            let top_foreign_partner = if let Some((&f_id, &cnt)) =
                foreign_counts.iter().max_by_key(|&(_, c)| c)
            {
                let fname = scen
                    .zones
                    .get(f_id as usize)
                    .map(|z| z.name.as_str())
                    .unwrap_or("Other");
                format!("{} ({} edges)", fname, cnt)
            } else {
                "None".to_string()
            };

            // TF-IDF keywords for this island
            let mut island_tf: HashMap<String, usize> = HashMap::new();
            for &idx in &comp {
                for w in &node_tokens[idx] {
                    *island_tf.entry(w.clone()).or_insert(0) += 1;
                }
            }
            let mut scored_words: Vec<(String, f32)> = island_tf
                .into_iter()
                .filter(|(_, tf)| *tf >= 2 || comp.len() <= 5)
                .map(|(w, tf)| {
                    let df = (*doc_freq.get(&w).unwrap_or(&1)).max(1) as f32;
                    let idf = ((n as f32) / df).ln() + 1.0;
                    (w, (tf as f32) * idf)
                })
                .collect();
            scored_words.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let keywords_tfidf: Vec<String> =
                scored_words.into_iter().take(6).map(|(w, _)| w).collect();

            // Core papers on this island sorted by internal connectivity & citations
            let mut sorted_members = comp.clone();
            sorted_members.sort_by(|&a, &b| {
                let ia = per_node_internal_deg.get(&a).copied().unwrap_or(0);
                let ib = per_node_internal_deg.get(&b).copied().unwrap_or(0);
                let score_a = (ia as f32) * 100000.0 + scen.nodes[a].citations;
                let score_b = (ib as f32) * 100000.0 + scen.nodes[b].citations;
                score_b
                    .partial_cmp(&score_a)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            let core_papers = sorted_members
                .into_iter()
                .take(5)
                .map(|idx| IslandPaperSummary {
                    idx,
                    title: scen.nodes[idx].title.clone(),
                    year: scen.nodes[idx].year,
                    citations: scen.nodes[idx].citations,
                    internal_deg: per_node_internal_deg.get(&idx).copied().unwrap_or(0),
                    total_deg: scen.adj[idx].len(),
                })
                .collect();

            island_members.push(comp);
            island_centers.push((cx, cy, cz));
            dossiers.push(IslandDossier {
                field_name: zone.name.clone(),
                island_rank: rank + 1,
                node_count: island_members.last().unwrap().len(),
                center_lat_deg: lat_deg,
                center_lon_deg: lon_deg,
                radius_deg: max_rad_deg,
                internal_edges,
                external_same_field_edges: ext_same_field,
                external_cross_field_edges: ext_cross_field,
                internal_retention_pct,
                isolated_nodes,
                top_foreign_partner,
                keywords_tfidf,
                core_papers,
                closest_foreign_neighbors: Vec::new(),
            });
        }
    }

    // Compute closest foreign bordering islands and concrete cross-field bridge paper pairs
    let num_islands = dossiers.len();
    let mut node_to_island: Vec<Option<usize>> = vec![None; n];
    for (isl_idx, members) in island_members.iter().enumerate() {
        for &node_idx in members {
            node_to_island[node_idx] = Some(isl_idx);
        }
    }

    for a in 0..num_islands {
        let mut bridge_stats: HashMap<usize, (usize, Option<(usize, usize, f32)>)> = HashMap::new();
        for &na in &island_members[a] {
            for &adj_nb in &scen.adj[na] {
                if let Some(b) = node_to_island[adj_nb] {
                    if b != a && dossiers[a].field_name != dossiers[b].field_name {
                        let entry = bridge_stats.entry(b).or_insert((0, None));
                        entry.0 += 1;
                        let score = scen.nodes[na].citations + scen.nodes[adj_nb].citations;
                        if entry.1.map_or(true, |(_, _, s)| score > s) {
                            entry.1 = Some((na, adj_nb, score));
                        }
                    }
                }
            }
        }

        let (cax, cay, caz) = island_centers[a];
        let ra = dossiers[a].radius_deg;
        let stride_a = (island_members[a].len() / 200).max(1);

        let mut neighbors: Vec<IslandBorderNeighbor> = Vec::new();
        for b in 0..num_islands {
            if a == b || dossiers[a].field_name == dossiers[b].field_name {
                continue;
            }
            let (bridge_count, best_bridge_pair) =
                bridge_stats.get(&b).copied().unwrap_or((0, None));

            let (cbx, cby, cbz) = island_centers[b];
            let center_deg = (cax * cbx + cay * cby + caz * cbz)
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            let bound_gap_deg = center_deg - (ra + dossiers[b].radius_deg);

            if bound_gap_deg > 22.0 && bridge_count == 0 {
                continue;
            }

            let mut min_angle_rad = f32::MAX;
            let mut closest_pair: Option<(usize, usize)> = None;
            let stride_b = (island_members[b].len() / 200).max(1);

            for &na in island_members[a].iter().step_by(stride_a) {
                let ax = u.sx[na];
                let ay = u.sy[na];
                let az = u.sz[na];
                for &nb in island_members[b].iter().step_by(stride_b) {
                    let dot = (ax * u.sx[nb] + ay * u.sy[nb] + az * u.sz[nb]).clamp(-1.0, 1.0);
                    let ang = dot.acos();
                    if ang < min_angle_rad {
                        min_angle_rad = ang;
                        closest_pair = Some((na, nb));
                    }
                }
            }

            let min_deg = if min_angle_rad < f32::MAX {
                min_angle_rad.to_degrees()
            } else {
                bound_gap_deg.max(0.0)
            };
            if min_deg <= 22.0 || bridge_count > 0 {
                let sample_pair = best_bridge_pair
                    .map(|(na, nb, _)| {
                        (
                            na,
                            scen.nodes[na].title.clone(),
                            nb,
                            scen.nodes[nb].title.clone(),
                        )
                    })
                    .or_else(|| {
                        closest_pair.map(|(na, nb)| {
                            (
                                na,
                                scen.nodes[na].title.clone(),
                                nb,
                                scen.nodes[nb].title.clone(),
                            )
                        })
                    });
                neighbors.push(IslandBorderNeighbor {
                    foreign_field: dossiers[b].field_name.clone(),
                    foreign_island_rank: dossiers[b].island_rank,
                    min_border_gap_deg: min_deg,
                    citation_bridges: bridge_count,
                    sample_bridge_pair: sample_pair,
                });
            }
        }
        neighbors.sort_by(|x, y| {
            x.min_border_gap_deg
                .partial_cmp(&y.min_border_gap_deg)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        neighbors.truncate(3);
        dossiers[a].closest_foreign_neighbors = neighbors;
    }

    dossiers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::data::{NodeMeta, RawZone};
    use crate::engine::{SimParams, Universe};

    #[test]
    fn tokenize_title_filters_stop_words_and_short_tokens() {
        let toks = tokenize_title("The Quantum Field Theory of Gravity in 2024");
        assert!(toks.contains(&"quantum".to_string()));
        assert!(toks.contains(&"field".to_string()));
        assert!(toks.contains(&"gravity".to_string()));
        assert!(!toks.contains(&"the".to_string()));
        assert!(!toks.contains(&"theory".to_string()));
        assert!(!toks.contains(&"2024".to_string()));
    }

    #[test]
    fn analyze_islands_detects_clusters_and_bridge_edge() {
        let zones = vec![
            RawZone {
                id: "math".to_string(),
                name: "Mathematics".to_string(),
                color: "#3b82f6".to_string(),
                cx: 0.0,
                cy: 0.0,
                sx: 0.0,
                sy: 0.0,
                sz: 1.0,
            },
            RawZone {
                id: "phys".to_string(),
                name: "Physics".to_string(),
                color: "#ef4444".to_string(),
                cx: 0.0,
                cy: 0.0,
                sx: 0.1,
                sy: 0.0,
                sz: 0.995,
            },
        ];

        let sx = [0.0, 0.01, -0.01, 0.0, 0.18, 0.19, 0.17, 0.18];
        let sy = [0.0, 0.01, 0.01, -0.01, 0.0, 0.01, 0.01, -0.01];
        let sz = [1.0, 1.0, 1.0, 1.0, 0.98, 0.98, 0.98, 0.98];
        let fields = [0u16, 0, 0, 0, 1, 1, 1, 1];
        // One cross-field bridge edge (node 0 -> node 4)
        let edge_u = [0u32, 1, 2, 4, 5, 6, 0];
        let edge_v = [1u32, 2, 3, 5, 6, 7, 4];
        let edge_w = [1.0; 7];
        let cites = [50.0; 8];

        let mut universe = Universe::new();
        universe.params = SimParams::default();
        universe.globe_radius = 660.0;
        universe.load_graph(
            &sx, &sy, &sz, &sx, &sy, &sz, &cites, &fields, &edge_u, &edge_v, &edge_w,
        );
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

        let titles = [
            "Algebraic Geometry Curves",
            "Algebraic Geometry Surfaces",
            "Algebraic Topology Homology",
            "Algebraic Number Theory",
            "Quantum Chromodynamics Lattice",
            "Quantum Gravity Strings",
            "Quantum Entanglement States",
            "Quantum Field Renormalization",
        ];
        let nodes = (0..8)
            .map(|i| NodeMeta {
                idx: i,
                id: format!("W{}", i),
                title: titles[i].to_string(),
                year: 2021,
                citations: 50.0,
                field_idx: fields[i],
                field_name: zones[fields[i] as usize].name.clone(),
            })
            .collect();

        let scen = LoadedScenario {
            universe,
            zones,
            nodes,
            adj,
        };

        let islands = analyze_islands(&scen, 4);
        assert_eq!(islands.len(), 2);
        let math_isl = islands.iter().find(|d| d.field_name == "Mathematics").unwrap();
        assert_eq!(math_isl.node_count, 4);
        assert_eq!(math_isl.internal_edges, 3);
        assert_eq!(math_isl.external_cross_field_edges, 1);
        assert!(math_isl.keywords_tfidf.iter().any(|k| k == "algebraic"));
        assert_eq!(math_isl.closest_foreign_neighbors[0].citation_bridges, 1);
    }
}
