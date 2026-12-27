//! Quality target evaluation against `targets.json` for `--check`.

use sci_globe::diagnostics::{IslandDossier, LayoutDiagnosticReport};
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct TargetsConfig {
    pub min_knn_field_purity_pct: Option<f32>,
    pub min_internal_node_purity_pct: Option<f32>,
    pub require_bridge_below_internal_purity: Option<bool>,
    pub max_mean_connected_angle_deg: Option<f32>,
    pub min_citations_within_25deg_pct: Option<f32>,
    pub max_trapped_pct: Option<f32>,
    pub min_avg_main_continent_share_pct: Option<f32>,
    pub min_island_count: Option<usize>,
    pub min_cross_island_bridge_pairs: Option<usize>,
    pub max_mean_overlap_px: Option<f32>,
    pub max_step_ms: Option<f64>,
}

impl Default for TargetsConfig {
    fn default() -> Self {
        Self {
            min_knn_field_purity_pct: Some(70.0),
            min_internal_node_purity_pct: Some(75.0),
            require_bridge_below_internal_purity: Some(true),
            max_mean_connected_angle_deg: Some(25.0),
            min_citations_within_25deg_pct: Some(65.0),
            max_trapped_pct: Some(5.0),
            min_avg_main_continent_share_pct: Some(40.0),
            min_island_count: Some(3),
            min_cross_island_bridge_pairs: Some(1),
            max_mean_overlap_px: Some(1.5),
            max_step_ms: Some(80.0),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckItem {
    pub metric: String,
    pub actual: String,
    pub target: String,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckSummary {
    pub targets_file: String,
    pub passed_all: bool,
    pub passed_count: usize,
    pub total_count: usize,
    pub items: Vec<CheckItem>,
}

pub fn load_targets(targets_path: &str) -> TargetsConfig {
    match fs::read_to_string(targets_path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_else(|e| {
            eprintln!("[WARN] Failed to parse {}: {}; using defaults", targets_path, e);
            TargetsConfig::default()
        }),
        Err(e) => {
            eprintln!("[WARN] Could not read {}: {}; using defaults", targets_path, e);
            TargetsConfig::default()
        }
    }
}

pub fn evaluate_targets(
    targets_file: &str,
    targets: &TargetsConfig,
    rep: &LayoutDiagnosticReport,
    islands: &[IslandDossier],
    sim_ran: bool,
) -> CheckSummary {
    let mut items = Vec::new();
    let mut push = |metric: &str, actual: String, target: String, passed: bool| {
        items.push(CheckItem {
            metric: metric.to_string(),
            actual,
            target,
            passed,
        });
    };

    if let Some(min_val) = targets.min_knn_field_purity_pct {
        push(
            "knn_field_purity_pct",
            format!("{:.1}%", rep.knn_field_purity_pct),
            format!(">= {:.1}%", min_val),
            rep.knn_field_purity_pct >= min_val,
        );
    }
    if let Some(min_val) = targets.min_internal_node_purity_pct {
        push(
            "internal_node_purity_pct",
            format!("{:.1}%", rep.internal_node_purity_pct),
            format!(">= {:.1}%", min_val),
            rep.internal_node_purity_pct >= min_val,
        );
    }
    if targets.require_bridge_below_internal_purity == Some(true) {
        push(
            "bridge_on_coastline",
            format!(
                "bridge {:.1}% vs internal {:.1}%",
                rep.bridge_node_purity_pct, rep.internal_node_purity_pct
            ),
            "bridge < internal".to_string(),
            rep.bridge_node_purity_pct < rep.internal_node_purity_pct,
        );
    }
    if let Some(max_val) = targets.max_mean_connected_angle_deg {
        push(
            "mean_connected_angle_deg",
            format!("{:.1} deg", rep.mean_connected_angle_deg),
            format!("<= {:.1} deg", max_val),
            rep.mean_connected_angle_deg <= max_val,
        );
    }
    if let Some(min_val) = targets.min_citations_within_25deg_pct {
        push(
            "citations_within_25deg_pct",
            format!("{:.1}%", rep.citations_within_25deg_pct),
            format!(">= {:.1}%", min_val),
            rep.citations_within_25deg_pct >= min_val,
        );
    }
    if let Some(max_val) = targets.max_trapped_pct {
        push(
            "trapped_pct",
            format!(
                "{:.2}% ({}/{})",
                rep.trapped_pct, rep.trapped_count, rep.trapped_evaluated_count
            ),
            format!("<= {:.2}%", max_val),
            rep.trapped_pct <= max_val,
        );
    }
    if let Some(min_val) = targets.min_avg_main_continent_share_pct {
        let avg_share = if !rep.discipline_continents.is_empty() {
            rep.discipline_continents
                .iter()
                .map(|d| d.main_continent_share_pct)
                .sum::<f32>()
                / (rep.discipline_continents.len() as f32)
        } else {
            0.0
        };
        push(
            "avg_main_continent_share_pct",
            format!("{:.1}%", avg_share),
            format!(">= {:.1}%", min_val),
            avg_share >= min_val,
        );
    }
    if let Some(min_val) = targets.min_island_count {
        push(
            "island_count",
            format!("{}", islands.len()),
            format!(">= {}", min_val),
            islands.len() >= min_val,
        );
    }
    if let Some(min_val) = targets.min_cross_island_bridge_pairs {
        let cross_pairs: usize = islands
            .iter()
            .flat_map(|isl| isl.closest_foreign_neighbors.iter())
            .filter(|nb| nb.citation_bridges > 0)
            .count();
        push(
            "cross_island_bridge_pairs",
            format!("{}", cross_pairs),
            format!(">= {}", min_val),
            cross_pairs >= min_val,
        );
    }
    if let Some(max_val) = targets.max_mean_overlap_px {
        push(
            "mean_overlap_px",
            format!("{:.2} px", rep.mean_overlap_px),
            format!("<= {:.2} px", max_val),
            rep.mean_overlap_px <= max_val,
        );
    }
    if sim_ran {
        if let Some(max_ms) = targets.max_step_ms {
            let steps_f = rep.profile.steps_executed.max(1) as f64;
            let step_ms = (rep.profile.total_us / steps_f) / 1000.0;
            push(
                "step_time_ms",
                format!("{:.2} ms", step_ms),
                format!("<= {:.2} ms", max_ms),
                step_ms <= max_ms,
            );
        }
    }

    let passed_count = items.iter().filter(|it| it.passed).count();
    let total_count = items.len();
    CheckSummary {
        targets_file: targets_file.to_string(),
        passed_all: passed_count == total_count,
        passed_count,
        total_count,
        items,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sci_globe::diagnostics::{DisciplineContinentStat, IslandBorderNeighbor, StepProfile};

    fn sample_report(knn: f32, step_us_per_step: f64) -> LayoutDiagnosticReport {
        LayoutDiagnosticReport {
            node_count: 10,
            edge_count: 10,
            final_temperature: 0.01,
            profile: StepProfile {
                steps_executed: 10,
                total_us: step_us_per_step * 10.0,
                ..StepProfile::default()
            },
            knn_field_purity_pct: knn,
            internal_node_purity_pct: 90.0,
            bridge_node_purity_pct: 60.0,
            mean_connected_angle_deg: 15.0,
            mean_random_angle_deg: 90.0,
            citations_within_25deg_pct: 80.0,
            knn_citation_1hop_or_2hop_pct: 50.0,
            trapped_count: 0,
            trapped_evaluated_count: 10,
            trapped_pct: 0.0,
            trapped_examples: Vec::new(),
            physical_overlapping_pairs: 0,
            mean_overlap_px: 0.0,
            max_overlap_px: 0.0,
            screen_foreshortened_overlaps: 0,
            discipline_continents: vec![DisciplineContinentStat {
                field_name: "Math".to_string(),
                node_count: 10,
                island_count: 1,
                main_continent_share_pct: 80.0,
            }],
            inspections: Vec::new(),
        }
    }

    fn sample_islands() -> Vec<IslandDossier> {
        let mk = |name: &str, bridges: usize| IslandDossier {
            field_name: name.to_string(),
            island_rank: 1,
            node_count: 5,
            center_lat_deg: 0.0,
            center_lon_deg: 0.0,
            radius_deg: 5.0,
            internal_edges: 4,
            external_same_field_edges: 0,
            external_cross_field_edges: bridges,
            internal_retention_pct: 100.0,
            isolated_nodes: 0,
            top_foreign_partner: "Physics".to_string(),
            keywords_tfidf: Vec::new(),
            core_papers: Vec::new(),
            closest_foreign_neighbors: if bridges > 0 {
                vec![IslandBorderNeighbor {
                    foreign_field: "Physics".to_string(),
                    foreign_island_rank: 1,
                    min_border_gap_deg: 2.0,
                    citation_bridges: bridges,
                    sample_bridge_pair: None,
                }]
            } else {
                Vec::new()
            },
        };
        vec![mk("Math", 1), mk("Physics", 0), mk("Biology", 0)]
    }

    #[test]
    fn evaluate_targets_passes_good_layout_and_skips_step_time_for_snapshot() {
        let targets = TargetsConfig::default();
        let rep = sample_report(85.0, 200_000.0); // 200 ms/step would fail if sim_ran
        let islands = sample_islands();

        let snap_check = evaluate_targets("targets.json", &targets, &rep, &islands, false);
        assert!(snap_check.passed_all);
        assert!(!snap_check.items.iter().any(|it| it.metric == "step_time_ms"));

        let sim_check = evaluate_targets("targets.json", &targets, &rep, &islands, true);
        assert!(!sim_check.passed_all);
        assert!(sim_check
            .items
            .iter()
            .any(|it| it.metric == "step_time_ms" && !it.passed));
    }
}
