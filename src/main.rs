//! sci_globe Headless Simulation Lab & CLI Diagnostic Runner (`sci_globe-cli`).
//!
//! Usage examples:
//!   cargo run --release --bin sci_globe-cli
//!   cargo run --release --bin sci_globe-cli -- --dataset global --sample 1000 --preset pure --only-connected
//!   cargo run --release --bin sci_globe-cli -- --load-map public/generated/map_4000_42.json --islands --check

mod cli;

use cli::args::{apply_overrides, parse_args, print_maps_and_exit, print_presets_and_exit, EarlyExit};
use cli::report::{
    print_check, print_inspections, print_islands, print_overlaps_and_continents, print_profile,
    print_scorecard, save_generated_map, save_standalone_pack, write_full_dump, FullDumpReport,
    RunConfig, SerializableSimParams,
};
use cli::targets::{evaluate_targets, load_targets};
use sci_globe::diagnostics::{
    analyze_islands, analyze_layout, apply_preset, load_scenario_from_file,
    load_scenario_from_snapshot, resolve_dataset_path, run_profiled_simulation, StepProfile,
};
use sci_globe::engine::SimParams;
use std::env;
use std::process;

fn main() {
    let args: Vec<String> = env::args().collect();
    let opts = parse_args(&args);

    match opts.early_exit {
        Some(EarlyExit::ListPresets) => {
            print_presets_and_exit();
            return;
        }
        Some(EarlyExit::ListMaps) => {
            print_maps_and_exit();
            return;
        }
        None => {}
    }

    let mut params = SimParams::default();
    let saved_snap = apply_preset(&mut params, &opts.preset);
    let explicit_globe_radius = apply_overrides(&mut params, &opts.custom_overrides);

    let (scen, prof, run_cfg, sim_ran, final_dataset, final_ds_seed, final_scramble_seed, final_only_conn) =
        if let Some(ref map_path) = opts.load_map {
            let (loaded_scen, snap, ds_name) =
                load_scenario_from_snapshot(map_path, opts.dataset.as_deref())
                    .expect("Failed to load map snapshot");
            let ds_path = resolve_dataset_path(&ds_name).to_string();
            let node_count = loaded_scen.nodes.len();
            let edge_count = loaded_scen.universe.edge_u.len();
            let only_conn = snap.onlyConnected.unwrap_or(true);
            let cfg = RunConfig {
                mode: "load-map".to_string(),
                snapshot_file: Some(map_path.clone()),
                dataset: ds_name.clone(),
                dataset_path: ds_path.clone(),
                preset: format!("snapshot:{}", map_path),
                sample_requested: snap.sampleCount,
                node_count,
                edge_count,
                dataset_seed: None,
                scramble_seed: None,
                only_connected: only_conn,
                max_steps: 0,
                globe_radius: loaded_scen.universe.globe_radius,
                params: SerializableSimParams::from(&loaded_scen.universe.params),
            };
            println!("================================================================================");
            println!(
                " SCI_GLOBE HEADLESS MAP INSPECTOR | Snapshot: {} | Dataset: {} | Nodes: {} | Edges: {}",
                map_path, ds_path, node_count, edge_count
            );
            println!(
                " globe_radius={:.0}px | only_connected={} | (no simulation re-run)",
                loaded_scen.universe.globe_radius, only_conn
            );
            println!(
                " Physics: anchor={:.2} cohesion={:.2} ghost={:.2} nebula={:.2} deg_norm={:.2}",
                loaded_scen.universe.params.anchor_strength,
                loaded_scen.universe.params.subfield_cohesion,
                loaded_scen.universe.params.ghost_annealing,
                loaded_scen.universe.params.nebula_repulsion,
                loaded_scen.universe.params.degree_norm
            );
            println!("================================================================================");
            (loaded_scen, StepProfile::default(), cfg, false, ds_name, 0u32, 0u32, only_conn)
        } else {
            let final_dataset = opts
                .dataset
                .or_else(|| saved_snap.as_ref().and_then(|s| s.dataset.clone()))
                .unwrap_or_else(|| "global".to_string());
            let final_sample = opts
                .sample_count
                .or_else(|| saved_snap.as_ref().and_then(|s| s.sampleCount))
                .unwrap_or(1000);
            let final_ds_seed = opts
                .dataset_seed
                .or_else(|| saved_snap.as_ref().and_then(|s| s.datasetSeed))
                .unwrap_or(1337);
            let final_only_conn = opts
                .only_connected
                .or_else(|| saved_snap.as_ref().and_then(|s| s.onlyConnected))
                .unwrap_or(true);
            let final_scramble_seed = opts
                .scramble_seed
                .or_else(|| saved_snap.as_ref().and_then(|s| s.scrambleSeed))
                .unwrap_or(42);

            let file_path = resolve_dataset_path(&final_dataset);
            let mut loaded_scen = load_scenario_from_file(
                file_path,
                final_sample,
                final_ds_seed,
                final_only_conn,
                params,
            )
            .expect("Failed to load scenario");

            let n_loaded = loaded_scen.nodes.len();
            loaded_scen.universe.globe_radius = if let Some(r) = explicit_globe_radius {
                r.clamp(300.0, 5000.0)
            } else if n_loaded > 10_000 {
                ((660.0 * ((n_loaded as f32) / 10_000.0).sqrt()) / 10.0).round() * 10.0
            } else {
                660.0
            };

            loaded_scen.universe.scramble(final_scramble_seed);

            println!("================================================================================");
            println!(
                " SCI_GLOBE HEADLESS SIMULATION LAB | Dataset: {} | Nodes: {} | Edges: {}",
                file_path,
                loaded_scen.nodes.len(),
                loaded_scen.universe.edge_u.len()
            );
            println!(
                " Preset: '{}' | globe_radius={:.0}px | ds_seed={} | scramble_seed={} | only_connected={}",
                opts.preset,
                loaded_scen.universe.globe_radius,
                final_ds_seed,
                final_scramble_seed,
                final_only_conn
            );
            println!(
                " Physics: anchor={:.2} cohesion={:.2} ghost={:.2} nebula={:.2} deg_norm={:.2}",
                loaded_scen.universe.params.anchor_strength,
                loaded_scen.universe.params.subfield_cohesion,
                loaded_scen.universe.params.ghost_annealing,
                loaded_scen.universe.params.nebula_repulsion,
                loaded_scen.universe.params.degree_norm
            );
            println!("================================================================================");

            let prof = run_profiled_simulation(&mut loaded_scen.universe, opts.max_steps);
            let cfg = RunConfig {
                mode: "simulate".to_string(),
                snapshot_file: None,
                dataset: final_dataset.clone(),
                dataset_path: file_path.to_string(),
                preset: opts.preset.clone(),
                sample_requested: Some(final_sample),
                node_count: loaded_scen.nodes.len(),
                edge_count: loaded_scen.universe.edge_u.len(),
                dataset_seed: Some(final_ds_seed),
                scramble_seed: Some(final_scramble_seed),
                only_connected: final_only_conn,
                max_steps: opts.max_steps,
                globe_radius: loaded_scen.universe.globe_radius,
                params: SerializableSimParams::from(&loaded_scen.universe.params),
            };
            (
                loaded_scen,
                prof,
                cfg,
                true,
                final_dataset,
                final_ds_seed,
                final_scramble_seed,
                final_only_conn,
            )
        };

    let rep = analyze_layout(&scen, prof, opts.inspect_count);
    print_profile(&rep, sim_ran);
    print_scorecard(&rep);
    print_overlaps_and_continents(&rep);
    print_inspections(&rep);

    let islands_opt = if opts.show_islands || opts.run_check {
        Some(analyze_islands(&scen, opts.min_island_size))
    } else {
        None
    };

    if opts.show_islands {
        print_islands(
            islands_opt.as_deref().unwrap_or(&[]),
            opts.min_island_size,
            opts.max_islands,
        );
    }

    let check_opt = if opts.run_check {
        let targets = load_targets(&opts.targets_path);
        let summary = evaluate_targets(
            &opts.targets_path,
            &targets,
            &rep,
            islands_opt.as_deref().unwrap_or(&[]),
            sim_ran,
        );
        print_check(&summary);
        Some(summary)
    } else {
        None
    };

    if let Some(json_path) = opts.dump_json {
        let full = FullDumpReport {
            config: run_cfg,
            report: rep.clone(),
            islands: islands_opt.clone(),
            check: check_opt.clone(),
        };
        write_full_dump(&json_path, &full);
    }

    if let Some(map_name) = opts.save_map {
        save_generated_map(
            &map_name,
            &opts.preset,
            &final_dataset,
            final_ds_seed,
            final_scramble_seed,
            final_only_conn,
            &scen,
            &rep,
        );
    }

    if let Some(pack_name) = opts.save_pack {
        save_standalone_pack(
            &pack_name,
            &opts.preset,
            &final_dataset,
            final_ds_seed,
            final_scramble_seed,
            final_only_conn,
            &scen,
            &rep,
        );
    }

    if let Some(ref check) = check_opt {
        if !check.passed_all {
            process::exit(1);
        }
    }
}
