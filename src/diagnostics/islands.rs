//! 3D spherical island cartography (connected spatial clusters, purity, TF-IDF keywords).

use super::data::LoadedScenario;
use super::layout::xyz_to_lat_lon;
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

    let mut dossiers = Vec::new();
    let mut island_members: Vec<Vec<usize>> = Vec::new();

    for (z_idx, zone) in scen.zones.iter().enumerate() {
        let f_nodes: Vec<usize> = (0..n)
            .filter(|&i| u.field_idx[i] as usize == z_idx)
            .collect();
        if f_nodes.is_empty() {
            continue;
        }

        let mut visited: HashSet<usize> = HashSet::new();
        let mut components: Vec<Vec<usize>> = Vec::new();

        for &start in &f_nodes {
            if visited.contains(&start) {
                continue;
            }
            let mut comp = Vec::new();
            let mut q = vec![start];
            visited.insert(start);
            while let Some(curr) = q.pop() {
                comp.push(curr);
                let ax = u.sx[curr];
                let ay = u.sy[curr];
                let az = u.sz[curr];
                for &cand in &f_nodes {
                    if !visited.contains(&cand) {
                        let dot = (ax * u.sx[cand] + ay * u.sy[cand] + az * u.sz[cand]).clamp(-1.0, 1.0);
                        let theta = dot.acos();
                        // Tight coastal threshold: touching or separated by narrow strait (<= 2.6x sum of radii or ~6.5 deg)
                        let thresh_rad =
                            ((u.r[curr] + u.r[cand]) * 2.6 / u.globe_radius).max(0.115);
                        if theta <= thresh_rad {
                            visited.insert(cand);
                            q.push(cand);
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
        let mut neighbors: Vec<IslandBorderNeighbor> = Vec::new();
        for b in 0..num_islands {
            if a == b || dossiers[a].field_name == dossiers[b].field_name {
                continue;
            }
            let mut min_angle_rad = f32::MAX;
            let mut closest_pair: Option<(usize, usize)> = None;
            let mut bridge_count = 0usize;
            let mut best_bridge_pair: Option<(usize, usize, f32)> = None;

            for &na in &island_members[a] {
                let ax = u.sx[na];
                let ay = u.sy[na];
                let az = u.sz[na];
                for &nb in &island_members[b] {
                    let dot = (ax * u.sx[nb] + ay * u.sy[nb] + az * u.sz[nb]).clamp(-1.0, 1.0);
                    let ang = dot.acos();
                    if ang < min_angle_rad {
                        min_angle_rad = ang;
                        closest_pair = Some((na, nb));
                    }
                }
                for &adj_nb in &scen.adj[na] {
                    if node_to_island[adj_nb] == Some(b) {
                        bridge_count += 1;
                        let score = scen.nodes[na].citations + scen.nodes[adj_nb].citations;
                        if best_bridge_pair.map_or(true, |(_, _, s)| score > s) {
                            best_bridge_pair = Some((na, adj_nb, score));
                        }
                    }
                }
            }

            let min_deg = min_angle_rad.to_degrees();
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
