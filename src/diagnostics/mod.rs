//! Headless Simulation Lab, Sub-Step CPU Profiler, and Spatial/Topological Diagnostics
//! (Compiled only on native desktop targets; excluded from the browser .wasm binary).

pub mod data;
pub mod islands;
pub mod layout;
pub mod profiler;

pub use data::*;
pub use islands::*;
pub use layout::*;
pub use profiler::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::SimParams;

    #[test]
    fn test_so3_scramble_unbiasedness() {
        let mut scen = load_scenario_from_file(
            "public/global_data.json",
            500,
            1337,
            true,
            SimParams::default(),
        )
        .expect("Failed to load global_data.json");

        // Average field 0 centroid over 20 scrambles; should be near (0,0,0) with no polar bias
        let mut sum_x = 0.0f32;
        let mut sum_y = 0.0f32;
        let mut sum_z = 0.0f32;
        let trials = 20;
        for seed in 1..=trials {
            scen.universe.scramble(seed * 7919);
            let mut fx = 0.0f32;
            let mut fy = 0.0f32;
            let mut fz = 0.0f32;
            for i in 0..scen.universe.sx.len() {
                if scen.universe.field_idx[i] == 0 {
                    fx += scen.universe.sx[i];
                    fy += scen.universe.sy[i];
                    fz += scen.universe.sz[i];
                }
            }
            let len = (fx * fx + fy * fy + fz * fz).sqrt().max(1e-5);
            sum_x += (fx / len) / (trials as f32);
            sum_y += (fy / len) / (trials as f32);
            sum_z += (fz / len) / (trials as f32);
        }
        let bias_norm = (sum_x * sum_x + sum_y * sum_y + sum_z * sum_z).sqrt();
        assert!(
            bias_norm < 0.45,
            "SO(3) scramble should not lock field 0 to a fixed pole (bias_norm = {})",
            bias_norm
        );
    }

    #[test]
    fn test_pure_bottom_up_convergence_and_clustering() {
        let mut params = SimParams::default();
        apply_preset(&mut params, "cohesion");

        let mut scen = load_scenario_from_file(
            "public/global_data.json",
            600,
            1337,
            true,
            params,
        )
        .expect("Failed to load global_data.json");

        scen.universe.scramble(424242);
        let prof = run_profiled_simulation(&mut scen.universe, 1000);
        let report = analyze_layout(&scen, prof, 2);

        // Connected papers must be pulled much closer than random pairs (~65-90 deg)
        assert!(
            report.mean_connected_angle_deg < 25.0,
            "Connected papers should cluster closely on the sphere, got {} deg",
            report.mean_connected_angle_deg
        );
        // k-NN field purity should be high (> 60% from cold random scramble with 0 anchors)
        assert!(
            report.knn_field_purity_pct > 60.0,
            "Spatial k-NN purity should exceed 60%, got {}%",
            report.knn_field_purity_pct
        );
    }

    #[test]
    fn test_profiled_simulation_matches_universe_step_exact_parity() {
        // Exercise all physics subsystems simultaneously: anchors, dynamic cohesion,
        // field-density nebula repulsion, geodesic springs, ghost annealing, and hub-split PBD.
        let mut params = SimParams::default();
        params.anchor_strength = 0.25;
        params.subfield_cohesion = 0.45;
        params.nebula_repulsion = 0.6;
        params.ghost_annealing = 0.5;

        let mut scen_profiled = load_scenario_from_file(
            "public/global_data.json",
            300,
            1337,
            true,
            params.clone(),
        )
        .expect("Failed to load global_data.json");

        let mut scen_direct = load_scenario_from_file(
            "public/global_data.json",
            300,
            1337,
            true,
            params,
        )
        .expect("Failed to load global_data.json");

        scen_profiled.universe.scramble(424242);
        scen_direct.universe.scramble(424242);

        let steps = 40;
        let prof = run_profiled_simulation(&mut scen_profiled.universe, steps);
        let temp_direct = scen_direct.universe.step(steps);

        assert_eq!(prof.steps_executed, steps);
        assert_eq!(
            scen_profiled.universe.temperature.to_bits(),
            temp_direct.to_bits(),
            "Temperature diverged between run_profiled_simulation and Universe::step"
        );
        assert_eq!(scen_profiled.universe.sx.len(), scen_direct.universe.sx.len());

        for i in 0..scen_profiled.universe.sx.len() {
            assert_eq!(
                scen_profiled.universe.sx[i].to_bits(),
                scen_direct.universe.sx[i].to_bits(),
                "sx[{}] diverged: {} vs {}",
                i,
                scen_profiled.universe.sx[i],
                scen_direct.universe.sx[i]
            );
            assert_eq!(
                scen_profiled.universe.sy[i].to_bits(),
                scen_direct.universe.sy[i].to_bits(),
                "sy[{}] diverged: {} vs {}",
                i,
                scen_profiled.universe.sy[i],
                scen_direct.universe.sy[i]
            );
            assert_eq!(
                scen_profiled.universe.sz[i].to_bits(),
                scen_direct.universe.sz[i].to_bits(),
                "sz[{}] diverged: {} vs {}",
                i,
                scen_profiled.universe.sz[i],
                scen_direct.universe.sz[i]
            );
            assert_eq!(
                scen_profiled.universe.svx[i].to_bits(),
                scen_direct.universe.svx[i].to_bits(),
                "svx[{}] diverged",
                i
            );
            assert_eq!(
                scen_profiled.universe.svy[i].to_bits(),
                scen_direct.universe.svy[i].to_bits(),
                "svy[{}] diverged",
                i
            );
            assert_eq!(
                scen_profiled.universe.svz[i].to_bits(),
                scen_direct.universe.svz[i].to_bits(),
                "svz[{}] diverged",
                i
            );
        }

        // Verify timings were actually recorded across subsystems
        assert!(prof.total_us > 0.0);
        let sub_sum = prof.anchors_cohesion_us
            + prof.nebula_repulsion_us
            + prof.citation_springs_us
            + prof.riemann_integration_us
            + prof.grid_rebuild_us
            + prof.pbd_collisions_us;
        assert!(sub_sum > 0.0, "Subsystem timers should be populated");
    }
}

