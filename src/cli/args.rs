//! Command-line argument parsing and listing helpers for `sci_globe-cli`.

use sci_globe::diagnostics::load_custom_presets_file;
use sci_globe::engine::SimParams;
use std::fs;

#[derive(Debug, Clone)]
pub enum EarlyExit {
    ListPresets,
    ListMaps,
}

#[derive(Debug, Clone)]
pub struct CliOptions {
    pub early_exit: Option<EarlyExit>,
    pub dataset: Option<String>,
    pub sample_count: Option<usize>,
    pub dataset_seed: Option<u32>,
    pub scramble_seed: Option<u32>,
    pub only_connected: Option<bool>,
    pub preset: String,
    pub max_steps: u32,
    pub inspect_count: usize,
    pub show_islands: bool,
    pub min_island_size: usize,
    pub max_islands: usize,
    pub dump_json: Option<String>,
    pub save_map: Option<String>,
    pub save_pack: Option<String>,
    pub load_map: Option<String>,
    pub run_check: bool,
    pub targets_path: String,
    pub custom_overrides: Vec<(String, f32)>,
}

impl Default for CliOptions {
    fn default() -> Self {
        Self {
            early_exit: None,
            dataset: None,
            sample_count: None,
            dataset_seed: None,
            scramble_seed: None,
            only_connected: None,
            preset: "anchors".to_string(),
            max_steps: 1000,
            inspect_count: 4,
            show_islands: false,
            min_island_size: 4,
            max_islands: 20,
            dump_json: None,
            save_map: None,
            save_pack: None,
            load_map: None,
            run_check: false,
            targets_path: "targets.json".to_string(),
            custom_overrides: Vec::new(),
        }
    }
}

pub fn parse_args(args: &[String]) -> CliOptions {
    let mut opts = CliOptions::default();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--list-presets" => {
                opts.early_exit = Some(EarlyExit::ListPresets);
                return opts;
            }
            "--list-maps" => {
                opts.early_exit = Some(EarlyExit::ListMaps);
                return opts;
            }
            "--save-map" if i + 1 < args.len() => {
                opts.save_map = Some(args[i + 1].clone());
                i += 2;
            }
            "--save-pack" if i + 1 < args.len() => {
                opts.save_pack = Some(args[i + 1].clone());
                i += 2;
            }
            "--load-map" if i + 1 < args.len() => {
                opts.load_map = Some(args[i + 1].clone());
                i += 2;
            }
            "--check" => {
                opts.run_check = true;
                if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                    opts.targets_path = args[i + 1].clone();
                    i += 2;
                } else {
                    i += 1;
                }
            }
            "--max-islands" if i + 1 < args.len() => {
                opts.max_islands = args[i + 1].parse().unwrap_or(20);
                i += 2;
            }
            "--dataset" if i + 1 < args.len() => {
                opts.dataset = Some(args[i + 1].clone());
                i += 2;
            }
            "--sample" if i + 1 < args.len() => {
                opts.sample_count = args[i + 1].parse().ok();
                i += 2;
            }
            "--dataset-seed" if i + 1 < args.len() => {
                opts.dataset_seed = args[i + 1].parse().ok();
                i += 2;
            }
            "--seed" | "--scramble-seed" if i + 1 < args.len() => {
                opts.scramble_seed = args[i + 1].parse().ok();
                i += 2;
            }
            "--only-connected" => {
                opts.only_connected = Some(true);
                i += 1;
            }
            "--all-nodes" => {
                opts.only_connected = Some(false);
                i += 1;
            }
            "--preset" if i + 1 < args.len() => {
                opts.preset = args[i + 1].clone();
                i += 2;
            }
            "--steps" if i + 1 < args.len() => {
                opts.max_steps = args[i + 1].parse().unwrap_or(1000);
                i += 2;
            }
            "--inspect" if i + 1 < args.len() => {
                opts.inspect_count = args[i + 1].parse().unwrap_or(4);
                i += 2;
            }
            "--islands" => {
                opts.show_islands = true;
                i += 1;
            }
            "--min-island" if i + 1 < args.len() => {
                opts.show_islands = true;
                opts.min_island_size = args[i + 1].parse().unwrap_or(4);
                i += 2;
            }
            "--dump-json" if i + 1 < args.len() => {
                opts.dump_json = Some(args[i + 1].clone());
                i += 2;
            }
            "--anchor" | "--cohesion" | "--ghost" | "--nebula" | "--nebula-cut" | "--spring"
            | "--link-str" | "--deg-norm" | "--bridge" | "--scale" | "--margin"
            | "--globe-radius"
                if i + 1 < args.len() =>
            {
                let key = args[i].clone();
                let val: f32 = args[i + 1].parse().unwrap_or(0.0);
                opts.custom_overrides.push((key, val));
                i += 2;
            }
            unknown => {
                if unknown.starts_with("--") {
                    eprintln!("[WARN] Unknown or incomplete CLI flag ignored: {}", unknown);
                }
                i += 1;
            }
        }
    }

    opts
}

pub fn apply_overrides(params: &mut SimParams, overrides: &[(String, f32)]) -> Option<f32> {
    let mut explicit_globe_radius = None;
    for (k, v) in overrides {
        match k.as_str() {
            "--anchor" => params.anchor_strength = *v,
            "--cohesion" => params.subfield_cohesion = *v,
            "--ghost" => params.ghost_annealing = *v,
            "--nebula" => params.nebula_repulsion = *v,
            "--nebula-cut" => params.nebula_cutoff = *v,
            "--spring" | "--link-str" => params.spring_stiffness = *v,
            "--deg-norm" => params.degree_norm = *v,
            "--bridge" => params.bridge_mult = *v,
            "--scale" => params.radius_scale = *v,
            "--margin" => params.collision_margin = *v,
            "--globe-radius" => explicit_globe_radius = Some(*v),
            _ => {}
        }
    }
    explicit_globe_radius
}

pub fn print_presets_and_exit() {
    println!("Built-in presets: anchors, pure, cohesion, nebula, gravity, tight");
    let custom = load_custom_presets_file("public/presets.json");
    if custom.is_empty() {
        println!("Custom presets (public/presets.json): [none saved yet]");
    } else {
        println!("Custom presets (public/presets.json):");
        for (name, snap) in &custom {
            println!("  - \"{}\" -> {:?}", name, snap);
        }
    }
}

pub fn print_maps_and_exit() {
    println!("\nWYGENEROWANE MAPY (public/generated_maps.json):");
    println!("========================================================================================================================");
    if let Ok(content) = fs::read_to_string("public/generated_maps.json") {
        if let Ok(maps) = serde_json::from_str::<serde_json::Value>(&content) {
            if let Some(arr) = maps.as_array() {
                for m in arr {
                    let id = m.get("id").and_then(|v| v.as_str()).unwrap_or("-");
                    let name = m.get("name").and_then(|v| v.as_str()).unwrap_or(id);
                    let pr = m.get("preset").and_then(|v| v.as_str()).unwrap_or("-");
                    let n = m.get("sampleCount").and_then(|v| v.as_u64()).unwrap_or(0);
                    let d_seed = m.get("datasetSeed").and_then(|v| v.as_u64()).unwrap_or(0);
                    let s_seed = m.get("scrambleSeed").and_then(|v| v.as_u64()).unwrap_or(0);
                    let time = m.get("computeTime").and_then(|v| v.as_str()).unwrap_or("-");
                    let purity = m
                        .get("metrics")
                        .and_then(|x| x.get("knnPurity"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("-");
                    println!(
                        "  * [{:<26}] Prace: {:<5} | Preset: {:<16} | DatasetSeed: {:<5} | ScrambleSeed: {:<7} | Czas: {:<7} | KNN: {}",
                        name, n, pr, d_seed, s_seed, time, purity
                    );
                }
            }
        }
    }
    println!("========================================================================================================================");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parses_core_flags_and_overrides() {
        let opts = parse_args(&to_args(&[
            "sci_globe-cli",
            "--dataset",
            "50k",
            "--sample",
            "5000",
            "--preset",
            "pure",
            "--only-connected",
            "--steps",
            "250",
            "--seed",
            "99",
            "--min-island",
            "12",
            "--max-islands",
            "7",
            "--check",
            "--link-str",
            "0.25",
            "--globe-radius",
            "900",
        ]));

        assert_eq!(opts.dataset.as_deref(), Some("50k"));
        assert_eq!(opts.sample_count, Some(5000));
        assert_eq!(opts.preset, "pure");
        assert_eq!(opts.only_connected, Some(true));
        assert_eq!(opts.max_steps, 250);
        assert_eq!(opts.scramble_seed, Some(99));
        assert!(opts.show_islands);
        assert_eq!(opts.min_island_size, 12);
        assert_eq!(opts.max_islands, 7);
        assert!(opts.run_check);
        assert_eq!(opts.targets_path, "targets.json");

        let mut params = SimParams::default();
        let explicit_r = apply_overrides(&mut params, &opts.custom_overrides);
        assert!((params.spring_stiffness - 0.25).abs() < 1e-6);
        assert_eq!(explicit_r, Some(900.0));
    }

    #[test]
    fn check_accepts_optional_custom_targets_path() {
        let opts = parse_args(&to_args(&["sci_globe-cli", "--check", "custom_targets.json"]));
        assert!(opts.run_check);
        assert_eq!(opts.targets_path, "custom_targets.json");
    }

    #[test]
    fn list_presets_triggers_early_exit() {
        let opts = parse_args(&to_args(&["sci_globe-cli", "--list-presets"]));
        assert!(matches!(opts.early_exit, Some(EarlyExit::ListPresets)));
    }
}
