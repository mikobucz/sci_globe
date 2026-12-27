//! Dataset JSON loading, deterministic sampling, and preset management.

use crate::engine::{Mulberry32, SimParams, Universe};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;

#[derive(Debug, Clone, Deserialize)]
pub struct RawZone {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub cx: f32,
    #[serde(default)]
    pub cy: f32,
    #[serde(default)]
    pub sx: f32,
    #[serde(default)]
    pub sy: f32,
    #[serde(default)]
    pub sz: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(non_snake_case)]
pub struct RawNode {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub citations: f32,
    #[serde(default)]
    pub field_id: Option<String>,
    #[serde(default)]
    pub subfield_id: Option<String>,
    #[serde(default)]
    pub field_name: Option<String>,
    #[serde(default)]
    pub subfield_name: Option<String>,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub initX: Option<f32>,
    #[serde(default)]
    pub initY: Option<f32>,
    #[serde(default)]
    pub anchorX: Option<f32>,
    #[serde(default)]
    pub anchorY: Option<f32>,
    #[serde(default)]
    pub sx: Option<f32>,
    #[serde(default)]
    pub sy: Option<f32>,
    #[serde(default)]
    pub sz: Option<f32>,
    #[serde(default)]
    pub anchor_sx: Option<f32>,
    #[serde(default)]
    pub anchor_sy: Option<f32>,
    #[serde(default)]
    pub anchor_sz: Option<f32>,
    #[serde(default)]
    pub connections: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawEdge {
    pub source: String,
    pub target: String,
    #[serde(default = "default_weight")]
    pub weight: f32,
}

fn default_weight() -> f32 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
pub struct RawDataset {
    pub zones: Vec<RawZone>,
    pub nodes: Vec<RawNode>,
    pub edges: Vec<RawEdge>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NodeMeta {
    pub idx: usize,
    pub id: String,
    pub title: String,
    pub year: i32,
    pub citations: f32,
    pub field_idx: u16,
    pub field_name: String,
}

pub struct LoadedScenario {
    pub universe: Universe,
    pub zones: Vec<RawZone>,
    pub nodes: Vec<NodeMeta>,
    pub adj: Vec<Vec<usize>>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[allow(non_snake_case)]
pub struct SavedPresetSnapshot {
    pub dataset: Option<String>,
    pub sampleCount: Option<usize>,
    pub datasetSeed: Option<u32>,
    pub scrambleSeed: Option<u32>,
    pub onlyConnected: Option<bool>,
    pub radiusScale: Option<f32>,
    pub anchorStrength: Option<f32>,
    pub subfieldCohesion: Option<f32>,
    pub ghostAnnealing: Option<f32>,
    pub nebulaRepulsion: Option<f32>,
    pub springStiffness: Option<f32>,
    pub degreeNorm: Option<f32>,
    pub bridgeMult: Option<f32>,
    pub springGap: Option<f32>,
    pub sizeExponent: Option<f32>,
    pub massExponent: Option<f32>,
    pub collisionMargin: Option<f32>,
    pub nebulaCutoff: Option<f32>,
}

pub fn load_custom_presets_file(path: &str) -> HashMap<String, SavedPresetSnapshot> {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(map) = serde_json::from_str::<HashMap<String, SavedPresetSnapshot>>(&raw) {
            return map;
        }
    }
    HashMap::new()
}

pub fn apply_saved_snapshot(params: &mut SimParams, snap: &SavedPresetSnapshot) {
    if let Some(v) = snap.radiusScale {
        params.radius_scale = v;
    }
    if let Some(v) = snap.anchorStrength {
        params.anchor_strength = v;
    }
    if let Some(v) = snap.subfieldCohesion {
        params.subfield_cohesion = v;
    }
    if let Some(v) = snap.ghostAnnealing {
        params.ghost_annealing = v;
    }
    if let Some(v) = snap.nebulaRepulsion {
        params.nebula_repulsion = v;
    }
    if let Some(v) = snap.springStiffness {
        params.spring_stiffness = v;
    }
    if let Some(v) = snap.degreeNorm {
        params.degree_norm = v;
    }
    if let Some(v) = snap.bridgeMult {
        params.bridge_mult = v;
    }
    if let Some(v) = snap.springGap {
        params.spring_gap = v;
    }
    if let Some(v) = snap.sizeExponent {
        params.size_exponent = v;
    }
    if let Some(v) = snap.massExponent {
        params.mass_exponent = v;
    }
    if let Some(v) = snap.collisionMargin {
        params.collision_margin = v;
    }
    if let Some(v) = snap.nebulaCutoff {
        params.nebula_cutoff = v;
    }
}

pub fn apply_preset(params: &mut SimParams, preset: &str) -> Option<SavedPresetSnapshot> {
    let clean_name = preset.strip_prefix("custom:").unwrap_or(preset);
    let custom_map = load_custom_presets_file("public/presets.json");

    // 1. Check exact or case-insensitive match in public/presets.json
    if let Some(snap) = custom_map.get(clean_name).or_else(|| {
        custom_map
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(clean_name))
            .map(|(_, v)| v)
    }) {
        apply_saved_snapshot(params, snap);
        return Some(snap.clone());
    }

    // 2. Fallback to built-in presets
    match clean_name {
        "anchors" => {
            params.anchor_strength = 1.0;
            params.subfield_cohesion = 0.0;
            params.ghost_annealing = 0.0;
            params.nebula_repulsion = 0.0;
        }
        "pure" => {
            params.anchor_strength = 0.0;
            params.subfield_cohesion = 0.0;
            params.ghost_annealing = 0.35;
            params.nebula_repulsion = 0.0;
        }
        "cohesion" => {
            params.anchor_strength = 0.0;
            params.subfield_cohesion = 0.45;
            params.ghost_annealing = 0.5;
            params.nebula_repulsion = 0.6;
        }
        "nebula" => {
            params.anchor_strength = 0.0;
            params.subfield_cohesion = 0.1;
            params.ghost_annealing = 0.3;
            params.nebula_repulsion = 1.2;
        }
        "gravity" => {
            params.anchor_strength = 0.0;
            params.subfield_cohesion = 0.15;
            params.ghost_annealing = 0.25;
            params.nebula_repulsion = 0.2;
        }
        "tight" => {
            params.anchor_strength = 0.0;
            params.subfield_cohesion = 0.0;
            params.ghost_annealing = 0.0;
            params.nebula_repulsion = 0.0;
            params.spring_stiffness = 0.06;
        }
        _ => {
            eprintln!(
                "[WARN] Unknown preset '{}'. Available custom presets in public/presets.json: {:?}",
                clean_name,
                custom_map.keys().collect::<Vec<_>>()
            );
        }
    }
    None
}

pub fn resolve_dataset_path(dataset: &str) -> &'static str {
    match dataset {
        "math" => "public/live_data.json",
        "global50k" | "50k" => "public/global_50k.json",
        _ => "public/global_data.json",
    }
}

#[derive(Debug, Clone, Deserialize)]
#[allow(non_snake_case)]
pub struct MapSnapshot {
    #[serde(default)]
    pub version: Option<u32>,
    #[serde(default)]
    pub dataset: Option<String>,
    #[serde(default)]
    pub sampleCount: Option<usize>,
    #[serde(default)]
    pub onlyConnected: Option<bool>,
    #[serde(default)]
    pub globeRadius: Option<f32>,
    #[serde(default)]
    pub params: Option<SavedPresetSnapshot>,
    pub positions: HashMap<String, [f32; 3]>,
}

pub fn load_scenario_from_snapshot(
    snapshot_path: &str,
    dataset_override: Option<&str>,
) -> Result<(LoadedScenario, MapSnapshot, String), String> {
    let raw_snap = fs::read_to_string(snapshot_path)
        .map_err(|e| format!("Failed to read snapshot {}: {}", snapshot_path, e))?;
    let snap: MapSnapshot = serde_json::from_str(&raw_snap)
        .map_err(|e| format!("Invalid snapshot JSON in {}: {}", snapshot_path, e))?;

    let ds_name = dataset_override
        .map(|s| s.to_string())
        .or_else(|| snap.dataset.clone())
        .unwrap_or_else(|| "global".to_string());
    let ds_path = resolve_dataset_path(&ds_name);

    let content = fs::read_to_string(ds_path)
        .map_err(|e| format!("Failed to read dataset {}: {}", ds_path, e))?;
    let raw: RawDataset =
        serde_json::from_str(&content).map_err(|e| format!("Invalid JSON in {}: {}", ds_path, e))?;

    let mut params = SimParams::default();
    if let Some(ref p) = snap.params {
        apply_saved_snapshot(&mut params, p);
    }

    let active_list: Vec<&RawNode> = raw
        .nodes
        .iter()
        .filter(|node| snap.positions.contains_key(&node.id))
        .collect();

    if active_list.is_empty() {
        return Err(format!(
            "No matching node IDs between snapshot {} ({} entries) and dataset {}",
            snapshot_path,
            snap.positions.len(),
            ds_path
        ));
    }

    let mut zone_map: HashMap<&str, usize> = HashMap::new();
    for (idx, z) in raw.zones.iter().enumerate() {
        zone_map.insert(z.id.as_str(), idx);
    }

    let n = active_list.len();
    let mut init_sx = Vec::with_capacity(n);
    let mut init_sy = Vec::with_capacity(n);
    let mut init_sz = Vec::with_capacity(n);
    let mut anchor_sx = Vec::with_capacity(n);
    let mut anchor_sy = Vec::with_capacity(n);
    let mut anchor_sz = Vec::with_capacity(n);
    let mut citations = Vec::with_capacity(n);
    let mut field_idx = Vec::with_capacity(n);
    let mut nodes_meta = Vec::with_capacity(n);
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);

    for (idx, node) in active_list.iter().enumerate() {
        let fid = node
            .field_id
            .as_deref()
            .or(node.subfield_id.as_deref())
            .unwrap_or("0");
        let z_idx = zone_map.get(fid).copied().unwrap_or(0);
        let z = raw.zones.get(z_idx);

        let pos = snap.positions.get(&node.id).copied().unwrap_or([0.0, 1.0, 0.0]);
        let len = (pos[0] * pos[0] + pos[1] * pos[1] + pos[2] * pos[2])
            .sqrt()
            .max(1e-6);
        let sx0 = pos[0] / len;
        let sy0 = pos[1] / len;
        let sz0 = pos[2] / len;

        init_sx.push(sx0);
        init_sy.push(sy0);
        init_sz.push(sz0);

        anchor_sx.push(node.anchor_sx.unwrap_or_else(|| z.map(|zv| zv.sx).unwrap_or(sx0)));
        anchor_sy.push(node.anchor_sy.unwrap_or_else(|| z.map(|zv| zv.sy).unwrap_or(sy0)));
        anchor_sz.push(node.anchor_sz.unwrap_or_else(|| z.map(|zv| zv.sz).unwrap_or(sz0)));

        citations.push(node.citations.max(1.0));
        field_idx.push(z_idx as u16);

        let fname = node
            .field_name
            .clone()
            .or_else(|| node.subfield_name.clone())
            .or_else(|| z.map(|zv| zv.name.clone()))
            .unwrap_or_else(|| "Science".to_string());

        id_to_idx.insert(node.id.as_str(), idx);
        nodes_meta.push(NodeMeta {
            idx,
            id: node.id.clone(),
            title: node.title.clone(),
            year: node.year.unwrap_or(0),
            citations: node.citations,
            field_idx: z_idx as u16,
            field_name: fname,
        });
    }

    let mut edge_u = Vec::new();
    let mut edge_v = Vec::new();
    let mut edge_w = Vec::new();
    let mut adj = vec![Vec::new(); n];

    for e in &raw.edges {
        if let (Some(&u), Some(&v)) = (
            id_to_idx.get(e.source.as_str()),
            id_to_idx.get(e.target.as_str()),
        ) {
            if u != v {
                edge_u.push(u as u32);
                edge_v.push(v as u32);
                edge_w.push(e.weight);
                adj[u].push(v);
                adj[v].push(u);
            }
        }
    }

    let mut universe = Universe::new();
    universe.params = params;
    universe.globe_radius = snap.globeRadius.unwrap_or_else(|| {
        if n > 10_000 {
            ((660.0 * ((n as f32) / 10_000.0).sqrt()) / 10.0).round() * 10.0
        } else {
            660.0
        }
    });
    universe.load_graph(
        &init_sx,
        &init_sy,
        &init_sz,
        &anchor_sx,
        &anchor_sy,
        &anchor_sz,
        &citations,
        &field_idx,
        &edge_u,
        &edge_v,
        &edge_w,
    );
    universe.temperature = 0.0;

    Ok((
        LoadedScenario {
            universe,
            zones: raw.zones,
            nodes: nodes_meta,
            adj,
        },
        snap,
        ds_name,
    ))
}

pub fn load_scenario_from_file(
    path: &str,
    sample_count: usize,
    dataset_seed: u32,
    only_connected: bool,
    params: SimParams,
) -> Result<LoadedScenario, String> {
    let content = fs::read_to_string(path).map_err(|e| format!("Failed to read {}: {}", path, e))?;
    let raw: RawDataset =
        serde_json::from_str(&content).map_err(|e| format!("Invalid JSON in {}: {}", path, e))?;

    let mut rng = Mulberry32::new(dataset_seed);

    let mut candidate_pool: Vec<&RawNode> = if only_connected {
        raw.nodes
            .iter()
            .filter(|n| !n.connections.is_empty())
            .collect()
    } else {
        raw.nodes.iter().collect()
    };

    // Deterministic Fisher-Yates shuffle matching wasm_loader.js
    for i in (1..candidate_pool.len()).rev() {
        let j = (rng.next_f32() * ((i + 1) as f32)) as usize % (i + 1);
        candidate_pool.swap(i, j);
    }

    let target_count = sample_count.min(candidate_pool.len());
    let mut active_list: Vec<&RawNode> = candidate_pool[..target_count].to_vec();

    if only_connected {
        let mut sub_ids: HashSet<&str> = active_list.iter().map(|n| n.id.as_str()).collect();
        let mut connected_sub_ids: HashSet<&str> = HashSet::new();
        for e in &raw.edges {
            if sub_ids.contains(e.source.as_str()) && sub_ids.contains(e.target.as_str()) {
                connected_sub_ids.insert(e.source.as_str());
                connected_sub_ids.insert(e.target.as_str());
            }
        }

        if connected_sub_ids.len() < target_count && candidate_pool.len() > target_count {
            for &cand in &candidate_pool[target_count..] {
                if connected_sub_ids.len() >= target_count {
                    break;
                }
                if cand
                    .connections
                    .iter()
                    .any(|cid| sub_ids.contains(cid.as_str()))
                {
                    sub_ids.insert(cand.id.as_str());
                    active_list.push(cand);
                    for cid in &cand.connections {
                        if sub_ids.contains(cid.as_str()) {
                            connected_sub_ids.insert(cand.id.as_str());
                            connected_sub_ids.insert(cid.as_str());
                        }
                    }
                }
            }
        }

        active_list.retain(|n| connected_sub_ids.contains(n.id.as_str()));
    }

    let mut zone_map: HashMap<&str, usize> = HashMap::new();
    for (idx, z) in raw.zones.iter().enumerate() {
        zone_map.insert(z.id.as_str(), idx);
    }

    let n = active_list.len();
    let mut init_sx = Vec::with_capacity(n);
    let mut init_sy = Vec::with_capacity(n);
    let mut init_sz = Vec::with_capacity(n);
    let mut anchor_sx = Vec::with_capacity(n);
    let mut anchor_sy = Vec::with_capacity(n);
    let mut anchor_sz = Vec::with_capacity(n);
    let mut citations = Vec::with_capacity(n);
    let mut field_idx = Vec::with_capacity(n);
    let mut nodes_meta = Vec::with_capacity(n);
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(n);

    for (idx, node) in active_list.iter().enumerate() {
        let fid = node
            .field_id
            .as_deref()
            .or(node.subfield_id.as_deref())
            .unwrap_or("0");
        let z_idx = zone_map.get(fid).copied().unwrap_or(0);
        let z = raw.zones.get(z_idx);

        let mut sx0 = node.sx.unwrap_or_else(|| (rng.next_f32() - 0.5) * 2.0);
        let mut sy0 = node.sy.unwrap_or_else(|| (rng.next_f32() - 0.5) * 2.0);
        let mut sz0 = node.sz.unwrap_or_else(|| (rng.next_f32() - 0.5) * 2.0);
        let len = (sx0 * sx0 + sy0 * sy0 + sz0 * sz0).sqrt().max(1e-6);
        sx0 /= len;
        sy0 /= len;
        sz0 /= len;

        init_sx.push(sx0);
        init_sy.push(sy0);
        init_sz.push(sz0);

        anchor_sx.push(node.anchor_sx.unwrap_or_else(|| z.map(|zv| zv.sx).unwrap_or(sx0)));
        anchor_sy.push(node.anchor_sy.unwrap_or_else(|| z.map(|zv| zv.sy).unwrap_or(sy0)));
        anchor_sz.push(node.anchor_sz.unwrap_or_else(|| z.map(|zv| zv.sz).unwrap_or(sz0)));

        citations.push(node.citations.max(1.0));
        field_idx.push(z_idx as u16);

        let fname = node
            .field_name
            .clone()
            .or_else(|| node.subfield_name.clone())
            .or_else(|| z.map(|zv| zv.name.clone()))
            .unwrap_or_else(|| "Science".to_string());

        id_to_idx.insert(node.id.as_str(), idx);
        nodes_meta.push(NodeMeta {
            idx,
            id: node.id.clone(),
            title: node.title.clone(),
            year: node.year.unwrap_or(0),
            citations: node.citations,
            field_idx: z_idx as u16,
            field_name: fname,
        });
    }

    let mut edge_u = Vec::new();
    let mut edge_v = Vec::new();
    let mut edge_w = Vec::new();
    let mut adj = vec![Vec::new(); n];

    for e in &raw.edges {
        if let (Some(&u), Some(&v)) = (
            id_to_idx.get(e.source.as_str()),
            id_to_idx.get(e.target.as_str()),
        ) {
            if u != v {
                edge_u.push(u as u32);
                edge_v.push(v as u32);
                edge_w.push(e.weight);
                adj[u].push(v);
                adj[v].push(u);
            }
        }
    }

    let mut universe = Universe::new();
    universe.params = params;
    universe.load_graph(
        &init_sx,
        &init_sy,
        &init_sz,
        &anchor_sx,
        &anchor_sy,
        &anchor_sz,
        &citations,
        &field_idx,
        &edge_u,
        &edge_v,
        &edge_w,
    );

    Ok(LoadedScenario {
        universe,
        zones: raw.zones,
        nodes: nodes_meta,
        adj,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_dataset_path_maps_known_aliases() {
        assert_eq!(resolve_dataset_path("math"), "public/live_data.json");
        assert_eq!(resolve_dataset_path("50k"), "public/global_50k.json");
        assert_eq!(resolve_dataset_path("global50k"), "public/global_50k.json");
        assert_eq!(resolve_dataset_path("global"), "public/global_data.json");
        assert_eq!(resolve_dataset_path("unknown"), "public/global_data.json");
    }

    #[test]
    fn apply_preset_updates_builtin_params() {
        let mut p = SimParams::default();
        let _ = apply_preset(&mut p, "pure");
        assert_eq!(p.anchor_strength, 0.0);
        assert_eq!(p.subfield_cohesion, 0.0);
        assert!((p.ghost_annealing - 0.35).abs() < 1e-6);

        let mut p2 = SimParams::default();
        let _ = apply_preset(&mut p2, "tight");
        assert_eq!(p2.anchor_strength, 0.0);
        assert!((p2.spring_stiffness - 0.06).abs() < 1e-6);
    }

    #[test]
    fn apply_saved_snapshot_overrides_only_present_fields() {
        let mut p = SimParams::default();
        let orig_margin = p.collision_margin;
        let snap = SavedPresetSnapshot {
            nebulaRepulsion: Some(0.9),
            degreeNorm: Some(0.75),
            ..SavedPresetSnapshot::default()
        };
        apply_saved_snapshot(&mut p, &snap);
        assert!((p.nebula_repulsion - 0.9).abs() < 1e-6);
        assert!((p.degree_norm - 0.75).abs() < 1e-6);
        assert_eq!(p.collision_margin, orig_margin);
    }
}
