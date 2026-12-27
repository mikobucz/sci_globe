//! Console report formatting, JSON export, and map snapshot persistence for `sci_globe-cli`.

use super::targets::CheckSummary;
use sci_globe::diagnostics::{IslandDossier, LayoutDiagnosticReport, LoadedScenario};
use sci_globe::engine::SimParams;
use serde::Serialize;
use std::fs;

#[derive(Debug, Clone, Serialize)]
pub struct RunConfig {
    pub mode: String,
    pub snapshot_file: Option<String>,
    pub dataset: String,
    pub dataset_path: String,
    pub preset: String,
    pub sample_requested: Option<usize>,
    pub node_count: usize,
    pub edge_count: usize,
    pub dataset_seed: Option<u32>,
    pub scramble_seed: Option<u32>,
    pub only_connected: bool,
    pub max_steps: u32,
    pub globe_radius: f32,
    pub params: SerializableSimParams,
}

#[derive(Debug, Clone, Serialize)]
#[allow(non_snake_case)]
pub struct SerializableSimParams {
    pub radiusScale: f32,
    pub anchorStrength: f32,
    pub subfieldCohesion: f32,
    pub ghostAnnealing: f32,
    pub nebulaRepulsion: f32,
    pub nebulaCutoff: f32,
    pub springStiffness: f32,
    pub degreeNorm: f32,
    pub bridgeMult: f32,
    pub springGap: f32,
    pub sizeExponent: f32,
    pub massExponent: f32,
    pub collisionMargin: f32,
}

impl From<&SimParams> for SerializableSimParams {
    fn from(p: &SimParams) -> Self {
        Self {
            radiusScale: p.radius_scale,
            anchorStrength: p.anchor_strength,
            subfieldCohesion: p.subfield_cohesion,
            ghostAnnealing: p.ghost_annealing,
            nebulaRepulsion: p.nebula_repulsion,
            nebulaCutoff: p.nebula_cutoff,
            springStiffness: p.spring_stiffness,
            degreeNorm: p.degree_norm,
            bridgeMult: p.bridge_mult,
            springGap: p.spring_gap,
            sizeExponent: p.size_exponent,
            massExponent: p.mass_exponent,
            collisionMargin: p.collision_margin,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FullDumpReport {
    pub config: RunConfig,
    pub report: LayoutDiagnosticReport,
    pub islands: Option<Vec<IslandDossier>>,
    pub check: Option<CheckSummary>,
}

pub fn print_profile(rep: &LayoutDiagnosticReport, sim_ran: bool) {
    let p = &rep.profile;
    if sim_ran {
        let steps_f = p.steps_executed.max(1) as f64;
        let tot = p.total_us.max(1.0);
        println!(
            "\n[1] SUB-STEP CPU PROFILER ({} steps until T={:.4}, total {:.1} ms -> {:.0} FPS cap)",
            p.steps_executed,
            rep.final_temperature,
            tot / 1000.0,
            1e6 / (tot / steps_f)
        );
        println!("--------------------------------------------------------------------------------");
        println!(
            "  - Centroids & Anchors   : {:7.1} us/step ({:5.1}%)",
            p.anchors_cohesion_us / steps_f,
            p.anchors_cohesion_us * 100.0 / tot
        );
        println!(
            "  - Nebula Repulsion      : {:7.1} us/step ({:5.1}%)",
            p.nebula_repulsion_us / steps_f,
            p.nebula_repulsion_us * 100.0 / tot
        );
        println!(
            "  - Citation Springs      : {:7.1} us/step ({:5.1}%)",
            p.citation_springs_us / steps_f,
            p.citation_springs_us * 100.0 / tot
        );
        println!(
            "  - Riemann Integration   : {:7.1} us/step ({:5.1}%)",
            p.riemann_integration_us / steps_f,
            p.riemann_integration_us * 100.0 / tot
        );
        println!(
            "  - SpatialGrid3D Rebuild : {:7.1} us/step ({:5.1}%)",
            p.grid_rebuild_us / steps_f,
            p.grid_rebuild_us * 100.0 / tot
        );
        println!(
            "  - PBD / XPBD Collisions : {:7.1} us/step ({:5.1}%)",
            p.pbd_collisions_us / steps_f,
            p.pbd_collisions_us * 100.0 / tot
        );
        println!(
            "  = TOTAL PER STEP        : {:7.1} us/step (100.0%)",
            tot / steps_f
        );
    } else {
        println!("\n[1] SUB-STEP CPU PROFILER (skipped: loaded from snapshot)");
    }
}

pub fn print_scorecard(rep: &LayoutDiagnosticReport) {
    println!("\n[2] TOPOLOGICAL & SPATIAL QUALITY SCORECARD");
    println!("--------------------------------------------------------------------------------");
    println!(
        "  * Spatial 10-NN Field Purity (All nodes)      : {:5.1}%",
        rep.knn_field_purity_pct
    );
    println!(
        "  * Internal Papers Purity (Continent interior) : {:5.1}%",
        rep.internal_node_purity_pct
    );
    println!(
        "  * Bridge Papers Purity   (Coastline border)   : {:5.1}% (lower = sits on border!)",
        rep.bridge_node_purity_pct
    );
    println!(
        "  * Mean Geodesic Distance (Cited vs Random)    : {:5.1} deg vs {:5.1} deg",
        rep.mean_connected_angle_deg, rep.mean_random_angle_deg
    );
    println!(
        "  * Cited Pairs within <= 25 deg on Globe       : {:5.1}%",
        rep.citations_within_25deg_pct
    );
    println!(
        "  * Spatial 10-NN that are 1-hop/2-hop Citations: {:5.1}%",
        rep.knn_citation_1hop_or_2hop_pct
    );
    if rep.trapped_evaluated_count < rep.node_count {
        println!(
            "  * Trapped / Jammed Foreign Outliers           : {} / {} ({:.2}%) [sampled from {}]",
            rep.trapped_count, rep.trapped_evaluated_count, rep.trapped_pct, rep.node_count
        );
    } else {
        println!(
            "  * Trapped / Jammed Foreign Outliers           : {} / {} ({:.2}%)",
            rep.trapped_count, rep.trapped_evaluated_count, rep.trapped_pct
        );
    }
    for t in &rep.trapped_examples {
        println!(
            "      -> [idx={}] '{}' ({}, deg={}) trapped inside {} at (lat={:.1}, lon={:.1})",
            t.idx, t.title, t.own_field, t.degree, t.dominant_neighbor_field, t.lat_deg, t.lon_deg
        );
    }
}

pub fn print_overlaps_and_continents(rep: &LayoutDiagnosticReport) {
    println!("\n[3] CIRCLE PACKING & OVERLAP AUDIT ('Fish-Scale' Diagnostics)");
    println!("--------------------------------------------------------------------------------");
    println!(
        "  * Physical 3D Sphere Overlapping Pairs        : {} pairs (mean={:.2}px, max={:.2}px)",
        rep.physical_overlapping_pairs, rep.mean_overlap_px, rep.max_overlap_px
    );
    println!(
        "  * 2D Screen Foreshortening Overlaps (z > 0.1) : {} pairs (orthographic horizon effect)",
        rep.screen_foreshortened_overlaps
    );

    println!("\n[4] CONTINENT COHESION BY DISCIPLINE");
    println!("--------------------------------------------------------------------------------");
    for d in &rep.discipline_continents {
        println!(
            "  * {:<28} : {:4} papers | {:2} islands | {:5.1}% in main continent",
            d.field_name, d.node_count, d.island_count, d.main_continent_share_pct
        );
    }
}

pub fn print_inspections(rep: &LayoutDiagnosticReport) {
    println!("\n[5] SPATIAL COORDINATE & NEIGHBORHOOD INSPECTOR");
    println!("--------------------------------------------------------------------------------");
    for ins in &rep.inspections {
        println!(
            "  NODE [{}] ({}) '{}' | {} | cites={:.0} | deg={}",
            ins.idx, ins.role, ins.title, ins.field_name, ins.citations, ins.degree
        );
        println!(
            "    Coords: sx={:.3}, sy={:.3}, sz={:.3} (lat={:+.1} deg, lon={:+.1} deg)",
            ins.sx, ins.sy, ins.sz, ins.lat_deg, ins.lon_deg
        );
        for nb in &ins.neighbors {
            let rel = if nb.is_direct_citation {
                "[1-HOP CITED]"
            } else if nb.is_two_hop {
                "[2-HOP CO-CITED]"
            } else {
                "[SPATIAL ONLY]"
            };
            let f_tag = if nb.same_field { "SAME-FIELD" } else { "FOREIGN   " };
            println!(
                "      -> {:5.1} deg | {} | {:<16} | '{}' ({})",
                nb.dist_deg, f_tag, rel, nb.title, nb.field_name
            );
        }
    }
}

pub fn print_islands(islands: &[IslandDossier], min_island_size: usize, max_islands: usize) {
    let shown = islands.len().min(max_islands);
    println!(
        "\n[6] BOTTOM-UP ISLAND CARTOGRAPHER (Islands with >= {} papers: {} found, showing top {})",
        min_island_size,
        islands.len(),
        shown
    );
    println!("================================================================================");
    for isl in islands.iter().take(max_islands) {
        println!(
            "  ISLAND [{} #{}] | {} papers ({} isolated) | Center: (lat={:+.1} deg, lon={:+.1} deg, r={:.1} deg)",
            isl.field_name,
            isl.island_rank,
            isl.node_count,
            isl.isolated_nodes,
            isl.center_lat_deg,
            isl.center_lon_deg,
            isl.radius_deg
        );
        println!(
            "    * Emergent Topic (TF-IDF) : [{}]",
            isl.keywords_tfidf.join(", ")
        );
        println!(
            "    * Citation Structure      : {} internal edges ({:.1}% same-field retention) | {} to other {} islands | {} cross-field (Top: {})",
            isl.internal_edges,
            isl.internal_retention_pct,
            isl.external_same_field_edges,
            isl.field_name,
            isl.external_cross_field_edges,
            isl.top_foreign_partner
        );
        for p in &isl.core_papers {
            println!(
                "      -> [#{:<4} | in_deg={:2}, tot_deg={:2} | {:6.0} cites] '{}' ({})",
                p.idx, p.internal_deg, p.total_deg, p.citations, p.title, p.year
            );
        }
        if !isl.closest_foreign_neighbors.is_empty() {
            println!("    * Closest Foreign Neighbors on Globe:");
            for nb in &isl.closest_foreign_neighbors {
                if let Some((ua, ref ta, ub, ref tb)) = nb.sample_bridge_pair {
                    let link_tag = if nb.citation_bridges > 0 {
                        format!("{} direct citation bridges", nb.citation_bridges)
                    } else {
                        "0 bridges (coastal contact)".to_string()
                    };
                    println!(
                        "      ~> [{} #{}] (border gap={:.1} deg | {}) e.g. [#{}] '{}' <-> [#{}] '{}'",
                        nb.foreign_field,
                        nb.foreign_island_rank,
                        nb.min_border_gap_deg,
                        link_tag,
                        ua,
                        ta,
                        ub,
                        tb
                    );
                }
            }
        }
        println!("--------------------------------------------------------------------------------");
    }
    if islands.len() > max_islands {
        println!(
            "  ... ({} more islands omitted; pass --max-islands N to show more)",
            islands.len() - max_islands
        );
    }
}

pub fn print_check(summary: &CheckSummary) {
    println!(
        "\n[CHECK] TARGET VERDICT ({}) -> {} ({}/{} passed)",
        summary.targets_file,
        if summary.passed_all { "PASS" } else { "FAIL" },
        summary.passed_count,
        summary.total_count
    );
    println!("--------------------------------------------------------------------------------");
    for item in &summary.items {
        let status = if item.passed { "PASS" } else { "FAIL" };
        println!(
            "  [{}] {:<28} : {:<32} (target {})",
            status, item.metric, item.actual, item.target
        );
    }
}

pub fn write_full_dump(json_path: &str, full: &FullDumpReport) {
    if let Ok(serialized) = serde_json::to_string_pretty(full) {
        let _ = fs::write(json_path, serialized);
        println!("\n[Saved full JSON diagnostic report to {}]", json_path);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn save_generated_map(
    map_name: &str,
    preset: &str,
    final_dataset: &str,
    final_ds_seed: u32,
    final_scramble_seed: u32,
    final_only_conn: bool,
    scen: &LoadedScenario,
    rep: &LayoutDiagnosticReport,
) {
    let elapsed_sec = rep.profile.total_us / 1_000_000.0;
    let fps = if rep.profile.total_us > 0.0 {
        (rep.profile.steps_executed as f64) / elapsed_sec
    } else {
        0.0
    };
    let map_id = format!("map_{}_{}", scen.nodes.len(), final_scramble_seed);

    let mut positions = serde_json::Map::with_capacity(scen.nodes.len());
    let round6 = |v: f32| -> f64 { ((v as f64) * 1_000_000.0).round() / 1_000_000.0 };
    for node in &scen.nodes {
        let idx = node.idx;
        positions.insert(
            node.id.clone(),
            serde_json::json!([
                round6(scen.universe.sx[idx]),
                round6(scen.universe.sy[idx]),
                round6(scen.universe.sz[idx])
            ]),
        );
    }

    let up = &scen.universe.params;
    let snapshot_rel = format!("generated/{}.json", map_id);
    let snapshot_disk = format!("public/{}", snapshot_rel);
    let snapshot_payload = serde_json::json!({
        "version": 1,
        "dataset": final_dataset,
        "sampleCount": scen.nodes.len(),
        "onlyConnected": final_only_conn,
        "globeRadius": scen.universe.globe_radius,
        "params": {
            "radiusScale": up.radius_scale,
            "anchorStrength": up.anchor_strength,
            "subfieldCohesion": up.subfield_cohesion,
            "ghostAnnealing": up.ghost_annealing,
            "nebulaRepulsion": up.nebula_repulsion,
            "nebulaCutoff": up.nebula_cutoff,
            "springStiffness": up.spring_stiffness,
            "degreeNorm": up.degree_norm,
            "bridgeMult": up.bridge_mult,
            "springGap": up.spring_gap,
            "sizeExponent": up.size_exponent,
            "massExponent": up.mass_exponent,
            "collisionMargin": up.collision_margin,
            "globeRadius": scen.universe.globe_radius
        },
        "positions": positions
    });

    let _ = fs::create_dir_all("public/generated");
    let snapshot_saved = serde_json::to_string(&snapshot_payload)
        .ok()
        .and_then(|s| fs::write(&snapshot_disk, s).ok())
        .is_some();

    let mut new_entry = serde_json::json!({
        "id": map_id,
        "name": map_name,
        "preset": preset,
        "dataset": final_dataset,
        "sampleCount": scen.nodes.len(),
        "datasetSeed": final_ds_seed,
        "scrambleSeed": final_scramble_seed,
        "onlyConnected": final_only_conn,
        "globeRadius": scen.universe.globe_radius,
        "computeTime": format!("{:.1}s", elapsed_sec),
        "source": "Terminal CLI (sci_globe-cli)",
        "timestamp": "CLI run",
        "metrics": {
            "knnPurity": format!("{:.1}%", rep.knn_field_purity_pct),
            "trappedPct": format!("{:.2}%", rep.trapped_pct),
            "fps": format!("{:.1}", fps)
        }
    });
    if snapshot_saved {
        if let Some(obj) = new_entry.as_object_mut() {
            obj.insert(
                "snapshotFile".to_string(),
                serde_json::Value::String(snapshot_rel),
            );
        }
    }

    let mut maps_list: Vec<serde_json::Value> = Vec::new();
    if let Ok(content) = fs::read_to_string("public/generated_maps.json") {
        if let Ok(serde_json::Value::Array(arr)) = serde_json::from_str(&content) {
            maps_list = arr;
        }
    }
    maps_list.retain(|m| m.get("id").and_then(|v| v.as_str()) != Some(&map_id));
    maps_list.insert(0, new_entry);
    if let Ok(serialized) = serde_json::to_string_pretty(&maps_list) {
        let _ = fs::write("public/generated_maps.json", serialized);
        println!("\n[Zapisano mape do public/generated_maps.json pod nazwa: '{}']", map_name);
        if snapshot_saved {
            println!("[Zapisano gotowy stan wspolrzednych do {}]", snapshot_disk);
        }
    }
}
