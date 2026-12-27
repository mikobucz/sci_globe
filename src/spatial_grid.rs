//! O(N) Spatial Hash Grid for 3D Spherical Cube [-1.08, 1.08]^3.
//! Uses flat cell-linked lists (`head` + `next`) with zero heap allocations per frame.

pub struct SpatialGrid3D {
    pub dim: usize,
    pub min_coord: f32,
    pub inv_cell_size: f32,
    pub head: Vec<i32>,
    pub next: Vec<i32>,
    // Compact active-cell & field-major density structures for Nebula Repulsion
    pub cell_to_active: Vec<i32>,
    pub active_cells: Vec<u32>,
    pub active_coords: Vec<[i32; 3]>,
    pub active_tot: Vec<[f32; 4]>,
    pub active_field_mask: Vec<u32>,
    pub used_fields_mask: u32,
    pub field_to_slot: [u8; 32],
    pub slot_to_field: Vec<u8>,
    pub field_cell_sums: Vec<[f32; 4]>,
    pub node_active_cell: Vec<u32>,
    pub group_offsets: Vec<u32>,
    pub group_cursors: Vec<u32>,
    pub grouped_nodes: Vec<u32>,
    // Precomputed active-cell neighbor CSR
    pub neighbor_offsets: Vec<u32>,
    pub neighbor_active: Vec<u32>,
    // Reusable scratch buffers for Nebula Repulsion
    pub foreign_centroids: Vec<[f32; 4]>,
    pub local_fx: Vec<f32>,
    pub local_fy: Vec<f32>,
    pub local_fz: Vec<f32>,
    pub local_fw: Vec<f32>,
}

impl SpatialGrid3D {
    pub fn new(dim: usize) -> Self {
        let min_coord = -1.08;
        let span = 2.16;
        let cell_size = span / (dim as f32);
        Self {
            dim,
            min_coord,
            inv_cell_size: 1.0 / cell_size,
            head: vec![-1; dim * dim * dim],
            next: Vec::new(),
            cell_to_active: Vec::new(),
            active_cells: Vec::new(),
            active_coords: Vec::new(),
            active_tot: Vec::new(),
            active_field_mask: Vec::new(),
            used_fields_mask: 0,
            field_to_slot: [0; 32],
            slot_to_field: Vec::new(),
            field_cell_sums: Vec::new(),
            node_active_cell: Vec::new(),
            group_offsets: Vec::new(),
            group_cursors: Vec::new(),
            grouped_nodes: Vec::new(),
            neighbor_offsets: Vec::new(),
            neighbor_active: Vec::new(),
            foreign_centroids: Vec::new(),
            local_fx: Vec::new(),
            local_fy: Vec::new(),
            local_fz: Vec::new(),
            local_fw: Vec::new(),
        }
    }

    #[inline]
    fn set_adaptive_dim(&mut self, target_cell_size: f32, max_dim: usize) {
        let max_dim = max_dim.max(6);
        let min_cell = 2.16 / (max_dim as f32);
        let dim = ((2.16 / target_cell_size.max(min_cell)).floor() as usize).clamp(6, max_dim);
        self.dim = dim;
        self.inv_cell_size = (dim as f32) / 2.16;
    }

    #[inline]
    fn insert_nodes_impl(
        &mut self,
        sx: &[f32],
        sy: &[f32],
        sz: &[f32],
        filter: Option<(&[f32], f32)>,
    ) {
        let n = sx.len();
        if self.next.len() < n {
            self.next.resize(n, -1);
        }
        let dim = self.dim;
        let dim_i = dim as i32;
        let dim_sq = dim * dim;
        let total_cells = dim_sq * dim;
        if self.head.len() < total_cells {
            self.head.resize(total_cells, -1);
        }
        self.head[..total_cells].fill(-1);

        for i in 0..n {
            if let Some((r, r_limit)) = filter {
                if r[i] > r_limit {
                    self.next[i] = -1;
                    continue;
                }
            }
            let cx = (((sx[i] - self.min_coord) * self.inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
            let cy = (((sy[i] - self.min_coord) * self.inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
            let cz = (((sz[i] - self.min_coord) * self.inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
            let cell_idx = cz * dim_sq + cy * dim + cx;
            self.next[i] = self.head[cell_idx];
            self.head[cell_idx] = i as i32;
        }
    }

    #[inline]
    pub fn rebuild(&mut self, sx: &[f32], sy: &[f32], sz: &[f32]) {
        self.insert_nodes_impl(sx, sy, sz, None);
    }

    #[inline]
    pub fn rebuild_adaptive(
        &mut self,
        sx: &[f32],
        sy: &[f32],
        sz: &[f32],
        target_cell_size: f32,
        max_dim: usize,
    ) {
        self.set_adaptive_dim(target_cell_size, max_dim);
        self.insert_nodes_impl(sx, sy, sz, None);
    }

    #[inline]
    pub fn rebuild_adaptive_filtered(
        &mut self,
        sx: &[f32],
        sy: &[f32],
        sz: &[f32],
        r: &[f32],
        r_limit: f32,
        target_cell_size: f32,
        max_dim: usize,
    ) {
        self.set_adaptive_dim(target_cell_size, max_dim);
        self.insert_nodes_impl(sx, sy, sz, Some((r, r_limit)));
    }

    #[inline]
    pub fn cell_coords(&self, x: f32, y: f32, z: f32) -> (usize, usize, usize) {
        let dim_i = self.dim as i32;
        let cx = (((x - self.min_coord) * self.inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
        let cy = (((y - self.min_coord) * self.inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
        let cz = (((z - self.min_coord) * self.inv_cell_size) as i32).clamp(0, dim_i - 1) as usize;
        (cx, cy, cz)
    }

    #[inline]
    pub fn cell_size(&self) -> f32 {
        1.0 / self.inv_cell_size
    }

    #[inline]
    pub fn build_field_density(&mut self, sx: &[f32], sy: &[f32], sz: &[f32], field_idx: &[u16]) {
        let dim = self.dim;
        let dim_i = dim as i32;
        let dim_sq = dim * dim;
        let total_cells = dim_sq * dim;

        if self.cell_to_active.len() < total_cells {
            self.cell_to_active.resize(total_cells, -1);
        }
        // Clear only previously active cells in O(prev_active) instead of O(dim^3).
        let cell_to_active = &mut self.cell_to_active[..total_cells];
        for &c_idx in &self.active_cells {
            let idx = c_idx as usize;
            if idx < total_cells {
                cell_to_active[idx] = -1;
            }
        }

        self.active_cells.clear();
        self.active_coords.clear();
        self.active_tot.clear();
        self.active_field_mask.clear();
        self.slot_to_field.clear();
        self.used_fields_mask = 0;

        let n = sx.len();
        if n == 0 {
            return;
        }
        if self.node_active_cell.len() < n {
            self.node_active_cell.resize(n, 0);
        }

        let sx = &sx[..n];
        let sy = &sy[..n];
        let sz = &sz[..n];
        let field_idx = &field_idx[..n];
        let node_active_cell = &mut self.node_active_cell[..n];

        // Pass 1: discover active cells, accumulate total sums, and track per-cell field bitmasks.
        let min_coord = self.min_coord;
        let inv_cell_size = self.inv_cell_size;
        let max_coord = dim_i - 1;
        let mut used_mask = 0u32;
        for i in 0..n {
            let x = sx[i];
            let y = sy[i];
            let z = sz[i];
            let cx = (((x - min_coord) * inv_cell_size) as i32).clamp(0, max_coord);
            let cy = (((y - min_coord) * inv_cell_size) as i32).clamp(0, max_coord);
            let cz = (((z - min_coord) * inv_cell_size) as i32).clamp(0, max_coord);
            let cell_idx = (cz as usize) * dim_sq + (cy as usize) * dim + (cx as usize);
            let f = (field_idx[i] as usize) & 31;
            let f_bit = 1u32 << f;
            used_mask |= f_bit;

            let a_idx = cell_to_active[cell_idx];
            let active_u = if a_idx < 0 {
                let new_idx = self.active_cells.len();
                cell_to_active[cell_idx] = new_idx as i32;
                self.active_cells.push(cell_idx as u32);
                self.active_coords.push([cx, cy, cz]);
                self.active_tot.push([x, y, z, 1.0]);
                self.active_field_mask.push(f_bit);
                new_idx
            } else {
                let idx = a_idx as usize;
                let tot = &mut self.active_tot[idx];
                tot[0] += x;
                tot[1] += y;
                tot[2] += z;
                tot[3] += 1.0;
                self.active_field_mask[idx] |= f_bit;
                idx
            };
            node_active_cell[i] = active_u as u32;
        }
        self.used_fields_mask = used_mask;

        // Compact active-field slot mapping so only present fields occupy memory.
        let mut mask = used_mask;
        while mask != 0 {
            let f = mask.trailing_zeros() as usize;
            let slot = self.slot_to_field.len() as u8;
            self.field_to_slot[f] = slot;
            self.slot_to_field.push(f as u8);
            mask &= mask - 1;
        }

        let num_active = self.active_cells.len();
        let num_fields = self.slot_to_field.len();
        let num_groups = num_fields * num_active;

        // Reuse existing allocations cleanly: grow once if needed, and zero only 0..num_groups.
        if self.field_cell_sums.len() < num_groups {
            let prev = self.field_cell_sums.len();
            self.field_cell_sums.resize(num_groups, [0.0; 4]);
            self.field_cell_sums[..prev].fill([0.0; 4]);
        } else {
            self.field_cell_sums[..num_groups].fill([0.0; 4]);
        }
        if self.group_cursors.len() < num_groups {
            let prev = self.group_cursors.len();
            self.group_cursors.resize(num_groups, 0);
            self.group_cursors[..prev].fill(0);
        } else {
            self.group_cursors[..num_groups].fill(0);
        }

        let field_cell_sums = &mut self.field_cell_sums[..num_groups];
        let group_cursors = &mut self.group_cursors[..num_groups];
        let field_to_slot = &self.field_to_slot;

        // Pass 2: accumulate field-major sums [slot * num_active + a_idx] and group counts.
        // Overwrite node_active_cell[i] with the flat group index g = slot * num_active + a
        // so Pass 3 avoids repeating field_to_slot lookups and multiplications.
        for i in 0..n {
            let a = node_active_cell[i] as usize;
            let slot = field_to_slot[(field_idx[i] as usize) & 31] as usize;
            let g = slot * num_active + a;
            node_active_cell[i] = g as u32;
            let s = &mut field_cell_sums[g];
            s[0] += sx[i];
            s[1] += sy[i];
            s[2] += sz[i];
            s[3] += 1.0;
            group_cursors[g] += 1;
        }

        // Prefix sum to build CSR offsets for nodes grouped by (field_slot, active_cell).
        let offsets_len = num_groups + 1;
        if self.group_offsets.len() != offsets_len {
            self.group_offsets.resize(offsets_len, 0);
        }
        let group_offsets = &mut self.group_offsets[..offsets_len];
        let mut running = 0u32;
        for g in 0..num_groups {
            group_offsets[g] = running;
            let cnt = group_cursors[g];
            group_cursors[g] = running;
            running += cnt;
        }
        group_offsets[num_groups] = running;

        if self.grouped_nodes.len() < n {
            self.grouped_nodes.resize(n, 0);
        }
        let grouped_nodes = &mut self.grouped_nodes[..n];
        for i in 0..n {
            let g = node_active_cell[i] as usize;
            let pos = group_cursors[g] as usize;
            grouped_nodes[pos] = i as u32;
            group_cursors[g] = (pos + 1) as u32;
        }
    }

    #[inline]
    pub fn build_active_neighbors(&mut self, search_radius: i32) {
        let dim = self.dim;
        let dim_i = dim as i32;
        let dim_sq = dim * dim;
        let num_active = self.active_cells.len();

        let offsets_len = num_active + 1;
        if self.neighbor_offsets.len() != offsets_len {
            self.neighbor_offsets.resize(offsets_len, 0);
        }
        self.neighbor_active.clear();
        if num_active == 0 {
            self.neighbor_offsets[0] = 0;
            return;
        }

        let max_coord = dim_i - 1;
        let total_cells = dim_sq * dim;
        let cell_to_active = &self.cell_to_active[..total_cells];
        let active_coords = &self.active_coords[..num_active];
        let neighbor_offsets = &mut self.neighbor_offsets[..offsets_len];
        let neighbor_active = &mut self.neighbor_active;

        for a in 0..num_active {
            neighbor_offsets[a] = neighbor_active.len() as u32;
            let [cx, cy, cz] = active_coords[a];
            let min_x = (cx - search_radius).max(0) as usize;
            let max_x = (cx + search_radius).min(max_coord) as usize;
            let min_y = (cy - search_radius).max(0);
            let max_y = (cy + search_radius).min(max_coord);
            let min_z = (cz - search_radius).max(0);
            let max_z = (cz + search_radius).min(max_coord);

            for nz in min_z..=max_z {
                let z_offset = (nz as usize) * dim_sq;
                for ny in min_y..=max_y {
                    let yz_offset = z_offset + (ny as usize) * dim;
                    for &b in &cell_to_active[yz_offset + min_x..=yz_offset + max_x] {
                        if b >= 0 {
                            neighbor_active.push(b as u32);
                        }
                    }
                }
            }
        }
        neighbor_offsets[num_active] = neighbor_active.len() as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuild_inserts_all_nodes_and_clamps_out_of_bounds() {
        let mut grid = SpatialGrid3D::new(8);
        let sx = [-2.0, 0.0, 2.0];
        let sy = [0.0, 0.0, 0.0];
        let sz = [0.0, 0.0, 0.0];
        grid.rebuild(&sx, &sy, &sz);

        let mut seen = Vec::new();
        for &head in &grid.head {
            let mut cur = head;
            while cur >= 0 {
                seen.push(cur as usize);
                cur = grid.next[cur as usize];
            }
        }
        seen.sort_unstable();
        assert_eq!(seen, vec![0, 1, 2]);
        assert_eq!(grid.cell_coords(-2.0, 0.0, 0.0).0, 0);
        assert_eq!(grid.cell_coords(2.0, 0.0, 0.0).0, grid.dim - 1);
    }

    #[test]
    fn rebuild_adaptive_filtered_skips_nodes_above_limit() {
        let mut grid = SpatialGrid3D::new(8);
        let sx = [0.0, 0.1, 0.2];
        let sy = [0.0, 0.0, 0.0];
        let sz = [0.0, 0.0, 0.0];
        let r = [2.0, 10.0, 3.0];

        grid.rebuild_adaptive_filtered(&sx, &sy, &sz, &r, 5.0, 0.25, 16);
        let mut seen = Vec::new();
        for &head in &grid.head[..grid.dim * grid.dim * grid.dim] {
            let mut cur = head;
            while cur >= 0 {
                seen.push(cur as usize);
                cur = grid.next[cur as usize];
            }
        }
        seen.sort_unstable();
        assert_eq!(seen, vec![0, 2]);
    }

    #[test]
    fn field_density_and_active_neighbors_are_consistent() {
        let mut grid = SpatialGrid3D::new(6);
        let sx = [-0.5, -0.5, 0.5, 0.9];
        let sy = [0.0, 0.0, 0.0, 0.9];
        let sz = [0.0, 0.0, 0.0, 0.9];
        let fields = [1u16, 3, 1, 3];

        grid.build_field_density(&sx, &sy, &sz, &fields);
        assert_eq!(grid.used_fields_mask, (1 << 1) | (1 << 3));
        assert_eq!(grid.slot_to_field.len(), 2);
        assert_eq!(grid.active_cells.len(), 3);

        // Total mass accumulated across all active cells equals node count.
        let total_w: f32 = grid.active_tot.iter().map(|t| t[3]).sum();
        assert!((total_w - 4.0).abs() < 1e-6);

        // CSR grouped_nodes contains every node index exactly once.
        let mut grouped = grid.grouped_nodes[..sx.len()].to_vec();
        grouped.sort_unstable();
        assert_eq!(grouped, vec![0, 1, 2, 3]);
        assert_eq!(*grid.group_offsets.last().unwrap() as usize, sx.len());

        grid.build_active_neighbors(1);
        assert_eq!(grid.neighbor_offsets.len(), grid.active_cells.len() + 1);
        // Every active cell must at least include itself as a neighbor.
        for a in 0..grid.active_cells.len() {
            let start = grid.neighbor_offsets[a] as usize;
            let end = grid.neighbor_offsets[a + 1] as usize;
            assert!(grid.neighbor_active[start..end].contains(&(a as u32)));
        }
    }
}

