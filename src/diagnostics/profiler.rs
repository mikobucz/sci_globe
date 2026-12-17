//! Sub-step CPU profiler that delegates directly to `physics_3d::step_3d_timed`
//! (zero duplicated physics; guaranteed 1:1 parity with the WASM engine).

use crate::engine::Universe;
use crate::physics_3d::{step_3d_timed, StepTimings};
use serde::Serialize;
use std::time::Instant;

#[derive(Default, Debug, Clone, Serialize)]
pub struct StepProfile {
    pub steps_executed: u32,
    pub total_us: f64,
    pub anchors_cohesion_us: f64,
    pub nebula_repulsion_us: f64,
    pub citation_springs_us: f64,
    pub riemann_integration_us: f64,
    pub grid_rebuild_us: f64,
    pub pbd_collisions_us: f64,
}

/// Runs the simulation with per-subsystem timers until temperature < 0.004 (or max_steps).
pub fn run_profiled_simulation(u: &mut Universe, max_steps: u32) -> StepProfile {
    let mut prof = StepProfile::default();
    let mut timings = StepTimings::default();
    let t_total_start = Instant::now();

    for _ in 0..max_steps {
        if u.temperature < 0.004 {
            break;
        }
        prof.steps_executed += 1;
        step_3d_timed(
            &mut u.sx,
            &mut u.sy,
            &mut u.sz,
            &mut u.svx,
            &mut u.svy,
            &mut u.svz,
            &u.r,
            &u.mass,
            &u.inv_mass,
            &u.deg_factor,
            &u.anchor_sx,
            &u.anchor_sy,
            &u.anchor_sz,
            &u.field_idx,
            &u.edge_u,
            &u.edge_v,
            &u.edge_weight,
            &u.edge_is_cross,
            &mut u.grid_3d,
            &mut u.nebula_grid_3d,
            &u.params,
            u.globe_radius,
            u.temperature,
            u.dragged_idx,
            &mut timings,
        );
        u.temperature *= 0.994;
    }

    prof.total_us = t_total_start.elapsed().as_secs_f64() * 1e6;
    prof.anchors_cohesion_us = timings.anchors_cohesion_us;
    prof.nebula_repulsion_us = timings.nebula_repulsion_us;
    prof.citation_springs_us = timings.citation_springs_us;
    prof.riemann_integration_us = timings.riemann_integration_us;
    prof.grid_rebuild_us = timings.grid_rebuild_us;
    prof.pbd_collisions_us = timings.pbd_collisions_us;
    prof
}
