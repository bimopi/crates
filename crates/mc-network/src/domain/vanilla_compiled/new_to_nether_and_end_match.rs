
impl DensityScratch {
    pub fn new(program: &DensityProgram) -> Self {
        let nodes = program.ops.len();
        let grids = program
            .slots
            .iter()
            .map(|shape| {
                let size = (shape.count_xz * shape.count_xz * shape.count_y) as usize;
                Grid {
                    values: vec![0.0; size],
                    stamps: vec![0; size],
                }
            })
            .collect();
        Self {
            values: vec![0.0; nodes],
            stamps: vec![0; nodes],
            counter: 1,
            x: i32::MIN,
            y: i32::MIN,
            z: i32::MIN,
            point_stamp: 1,
            column_stamp: 1,
            chunk: None,
            chunk_stamp: 1,
            grids,
        }
    }

    /// Fija el chunk cuyas esquinas se guardan en las rejillas. Las de antes se olvidan.
    pub fn set_chunk(&mut self, chunk_x: i32, chunk_z: i32) {
        self.chunk = Some((chunk_x * 16, chunk_z * 16));
        self.chunk_stamp += 1;
    }

    fn fresh(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    /// Se mueve a un punto. Devuelve lo necesario para volver al anterior.
    #[inline]
    fn enter(&mut self, x: i32, y: i32, z: i32) -> (i32, i32, i32, u64, u64) {
        let saved = (self.x, self.y, self.z, self.point_stamp, self.column_stamp);
        if x != self.x || z != self.z {
            self.column_stamp = self.fresh();
            self.point_stamp = self.fresh();
        } else if y != self.y {
            self.point_stamp = self.fresh();
        }
        self.x = x;
        self.y = y;
        self.z = z;
        saved
    }

    /// Vuelve al punto anterior. Sus valores memorizados siguen siendo válidos: un
    /// nodo reescrito en otro punto lleva otra marca.
    #[inline]
    fn leave(&mut self, saved: (i32, i32, i32, u64, u64)) {
        (self.x, self.y, self.z, self.point_stamp, self.column_stamp) = saved;
    }

    /// Valor de un nodo en un bloque.
    #[inline]
    pub fn sample(
        &mut self,
        program: &DensityProgram,
        node: NodeId,
        x: i32,
        y: i32,
        z: i32,
    ) -> f32 {
        if x != self.x || y != self.y || z != self.z {
            self.enter(x, y, z);
        }
        self.eval(program, node)
    }

    /// Esquina de la rejilla de un nodo `interpolated` (posición de bloque de la esquina).
    /// La calcula una vez por chunk si cae dentro; si no, la calcula sin guardarla.
    pub fn corner(
        &mut self,
        program: &DensityProgram,
        node: NodeId,
        x: i32,
        y: i32,
        z: i32,
    ) -> f32 {
        let Op::Interpolated { input, slot, .. } = program.ops[node as usize] else {
            return self.sample(program, node, x, y, z);
        };
        self.corner_value(program, input, slot, x, y, z)
    }

    /// Índice en la rejilla de la esquina `(x, y, z)`, si cae dentro del chunk en curso.
    #[inline]
    fn grid_index(
        &self,
        program: &DensityProgram,
        shape: SlotShape,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<usize> {
        let (min_x, min_z) = self.chunk?;
        if shape.count_xz == 0 || x < min_x || z < min_z || y < program.min_y {
            return None;
        }
        let i = (x - min_x) / shape.cell_xz;
        let k = (z - min_z) / shape.cell_xz;
        let j = (y - program.min_y) / shape.cell_y;
        if i < shape.count_xz && k < shape.count_xz && j < shape.count_y {
            Some(((k * shape.count_xz + i) * shape.count_y + j) as usize)
        } else {
            None
        }
    }

    fn corner_value(
        &mut self,
        program: &DensityProgram,
        input: NodeId,
        slot: u32,
        x: i32,
        y: i32,
        z: i32,
    ) -> f32 {
        let shape = program.slots[slot as usize];
        let index = self.grid_index(program, shape, x, y, z);
        self.corner_at(program, input, slot, index, x, y, z)
    }

    /// La esquina con su índice de rejilla ya calculado (o `None` si no tiene).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn corner_at(
        &mut self,
        program: &DensityProgram,
        input: NodeId,
        slot: u32,
        index: Option<usize>,
        x: i32,
        y: i32,
        z: i32,
    ) -> f32 {
        if let Some(index) = index {
            let grid = &self.grids[slot as usize];
            if grid.stamps[index] == self.chunk_stamp {
                return grid.values[index];
            }
        }
        let saved = self.enter(x, y, z);
        let value = self.eval(program, input);
        self.leave(saved);
        if let Some(index) = index {
            let grid = &mut self.grids[slot as usize];
            grid.values[index] = value;
            grid.stamps[index] = self.chunk_stamp;
        }
        value
    }

    /// Interpolación de un bloque cuya celda entera cae en la rejilla del chunk, con
    /// desplazamientos en vez de divisiones. Mismas operaciones `f32` que el camino
    /// general de `compute`; `None` si no se puede (y entonces lo hace el general).
    #[inline]
    fn interpolate_in_grid(
        &mut self,
        program: &DensityProgram,
        input: NodeId,
        slot: u32,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<f32> {
        let (min_x, min_z) = self.chunk?;
        let shape = program.slots[slot as usize];
        let (shift_xz, shift_y) = shape.shifts?;
        let (local_x, local_y, local_z) = (x - min_x, y - program.min_y, z - min_z);
        if local_x < 0 || local_y < 0 || local_z < 0 {
            return None;
        }
        let (i, j, k) = (local_x >> shift_xz, local_y >> shift_y, local_z >> shift_xz);
        let in_cell_x = local_x & (shape.cell_xz - 1);
        let in_cell_y = local_y & (shape.cell_y - 1);
        let in_cell_z = local_z & (shape.cell_xz - 1);
        let step_x = shape.count_y as usize;
        let step_z = (shape.count_xz * shape.count_y) as usize;
        if in_cell_x == 0 && in_cell_y == 0 && in_cell_z == 0 {
            if i >= shape.count_xz || j >= shape.count_y || k >= shape.count_xz {
                return None;
            }
            let index = k as usize * step_z + i as usize * step_x + j as usize;
            return Some(self.corner_at(program, input, slot, Some(index), x, y, z));
        }
        if i + 1 >= shape.count_xz || j + 1 >= shape.count_y || k + 1 >= shape.count_xz {
            return None;
        }
        let (cell_xz, cell_y) = (shape.cell_xz, shape.cell_y);
        let (base_x, base_y, base_z) = (x - in_cell_x, y - in_cell_y, z - in_cell_z);
        let base = k as usize * step_z + i as usize * step_x + j as usize;
        let offsets = [
            (0, 0, 0),
            (1, 0, 0),
            (0, 1, 0),
            (1, 1, 0),
            (0, 0, 1),
            (1, 0, 1),
            (0, 1, 1),
            (1, 1, 1),
        ];
        let mut corners = [0.0; 8];
        for (corner, (dx, dy, dz)) in corners.iter_mut().zip(offsets) {
            let index = base + dx * step_x + dy + dz * step_z;
            let grid = &self.grids[slot as usize];
            *corner = if grid.stamps[index] == self.chunk_stamp {
                grid.values[index]
            } else {
                self.corner_at(
                    program,
                    input,
                    slot,
                    Some(index),
                    base_x + dx as i32 * cell_xz,
                    base_y + dy as i32 * cell_y,
                    base_z + dz as i32 * cell_xz,
                )
            };
        }
        let alpha = [
            (in_cell_x as f32) / (cell_xz as f32),
            (in_cell_y as f32) / (cell_y as f32),
            (in_cell_z as f32) / (cell_xz as f32),
        ];
        Some(lerp3(alpha, corners))
    }

    /// Las ocho esquinas de la celda con origen `base`, en el orden de `lerp3`. Si la
    /// celda entera cae en la rejilla, los índices salen del de la primera esquina.
    fn cell_corners(
        &mut self,
        program: &DensityProgram,
        input: NodeId,
        slot: u32,
        (base_x, base_y, base_z): (i32, i32, i32),
    ) -> [f32; 8] {
        let shape = program.slots[slot as usize];
        let (cell_xz, cell_y) = (shape.cell_xz, shape.cell_y);
        let offsets = [
            (0, 0, 0),
            (1, 0, 0),
            (0, 1, 0),
            (1, 1, 0),
            (0, 0, 1),
            (1, 0, 1),
            (0, 1, 1),
            (1, 1, 1),
        ];
        let base = self.grid_index(program, shape, base_x, base_y, base_z);
        let far = self.grid_index(
            program,
            shape,
            base_x + cell_xz,
            base_y + cell_y,
            base_z + cell_xz,
        );
        let mut corners = [0.0; 8];
        match (base, far) {
            (Some(base), Some(_)) => {
                let step_x = shape.count_y as usize;
                let step_z = (shape.count_xz * shape.count_y) as usize;
                for (corner, (dx, dy, dz)) in corners.iter_mut().zip(offsets) {
                    let index = base + dx * step_x + dy + dz * step_z;
                    *corner = self.corner_at(
                        program,
                        input,
                        slot,
                        Some(index),
                        base_x + dx as i32 * cell_xz,
                        base_y + dy as i32 * cell_y,
                        base_z + dz as i32 * cell_xz,
                    );
                }
            }
            _ => {
                for (corner, (dx, dy, dz)) in corners.iter_mut().zip(offsets) {
                    *corner = self.corner_value(
                        program,
                        input,
                        slot,
                        base_x + dx as i32 * cell_xz,
                        base_y + dy as i32 * cell_y,
                        base_z + dz as i32 * cell_xz,
                    );
                }
            }
        }
        corners
    }

    /// Evalúa un nodo en el punto actual, con la memoria por punto o por columna.
    #[inline]
    fn eval(&mut self, program: &DensityProgram, node: NodeId) -> f32 {
        let index = node as usize;
        if !program.memo[index] {
            return self.compute(program, node);
        }
        let stamp = if program.uses_y[index] {
            self.point_stamp
        } else {
            self.column_stamp
        };
        if self.stamps[index] == stamp {
            return self.values[index];
        }
        let value = self.compute(program, node);
        self.values[index] = value;
        self.stamps[index] = stamp;
        value
    }
}

fn leaky_relu(value: f32, factor: f32) -> f32 {
    if value > 0.0 {
        value
    } else {
        value * factor
    }
}

/// Extrapolación lineal fuera del rango de un spline (`CubicSpline.linearExtend`).
fn linear_extend(input: f32, value: f32, derivative: f32, location: f32) -> f32 {
    if derivative == 0.0 {
        value
    } else {
        value + derivative * (input - location)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::data_pack::game_data_dir;
    use crate::domain::vanilla_worldgen::Router;

    /// El programa compilado da los mismos bits que el intérprete de árbol, función a
    /// función, en puntos sueltos y en bloques seguidos de una misma columna.
    #[test]
    fn the_compiled_program_matches_the_tree_interpreter_bit_for_bit() {
        let Some(root) = game_data_dir() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let world = Arc::new(VanillaWorldgen::load(&root, 12_345).expect("generador"));
        let router = Router::build(&world, "overworld").expect("router");
        let trees = [
            ("final_density", router.final_density.clone()),
            ("temperature", router.temperature.clone()),
            ("vegetation", router.vegetation.clone()),
            ("continents", router.continents.clone()),
            ("erosion", router.erosion.clone()),
            ("depth", router.depth.clone()),
            ("ridges", router.ridges.clone()),
            (
                "preliminary",
                world
                    .resolved("minecraft:overworld/preliminary_surface_level")
                    .unwrap(),
            ),
            (
                "copper",
                world
                    .resolved("minecraft:overworld/ore_vein/copper_density")
                    .unwrap(),
            ),
            (
                "noodle",
                world.resolved("minecraft:overworld/caves/noodle").unwrap(),
            ),
        ];
        let mut compiler = DensityCompiler::new(&world, -64, 384);
        let ids: Vec<NodeId> = trees
            .iter()
            .map(|(_, tree)| compiler.add(tree).unwrap())
            .collect();
        let program = compiler.finish();
        let mut scratch = DensityScratch::new(&program);
        scratch.set_chunk(3, -2);
        let mut points = vec![
            (0, 64, 0),
            (1000, -30, 2000),
            (-9999, 300, 999),
            (5, 5, 5),
            (255, -64, 255),
        ];
        for y in (-64..320).step_by(7) {
            points.push((3 * 16 + 5, y, -2 * 16 + 9));
            points.push((3 * 16 + 4, y, -2 * 16 + 8));
        }
        for &(x, y, z) in &points {
            for ((name, tree), id) in trees.iter().zip(&ids) {
                let expected = world.eval(tree, x, y, z);
                let got = scratch.sample(&program, *id, x, y, z);
                assert_eq!(
                    got.to_bits(),
                    expected.to_bits(),
                    "{name} en ({x}, {y}, {z}): {got} contra {expected}"
                );
            }
        }
    }

    /// Nether y End, incluidas las islas (`end_outer_islands`) y la distancia al origen.
    #[test]
    fn nether_and_end_match_the_tree_interpreter_bit_for_bit() {
        let Some(root) = game_data_dir() else {
            eprintln!("sin MC_DATA_DIR: prueba omitida");
            return;
        };
        let seed = 12_345i64;
        let world = Arc::new(VanillaWorldgen::load(&root, seed).expect("generador"));
        for (settings, min_y, height) in [("nether", 0, 128), ("end", 0, 128)] {
            let router = Router::build(&world, settings).expect("router");
            let trees = [
                ("final_density", router.final_density.clone()),
                ("temperature", router.temperature.clone()),
                ("vegetation", router.vegetation.clone()),
                ("continents", router.continents.clone()),
                ("erosion", router.erosion.clone()),
                ("depth", router.depth.clone()),
                ("ridges", router.ridges.clone()),
            ];
            let mut compiler = DensityCompiler::new(&world, min_y, height);
            if settings == "end" {
                compiler.enable_end_islands(seed);
            }
            let ids: Vec<NodeId> = trees
                .iter()
                .map(|(_, tree)| compiler.add(tree).unwrap())
                .collect();
            let program = compiler.finish();
            let mut scratch = DensityScratch::new(&program);
            scratch.set_chunk(2, -1);
            let mut points = vec![
                (0, 32, 0),
                (8, 64, 8),
                (64, 1, -32),
                (2000, 40, -1500),
                (1100, 20, 25),
            ];
            for y in (0..128).step_by(9) {
                points.push((2 * 16 + 5, y, -1 * 16 + 9));
                points.push((2 * 16 + 4, y, -1 * 16 + 8));
            }
            crate::domain::dimensions::end_islands::with_seed(seed, || {
                for &(x, y, z) in &points {
                    for ((name, tree), id) in trees.iter().zip(&ids) {
                        let expected = world.eval(tree, x, y, z);
                        let got = scratch.sample(&program, *id, x, y, z);
                        assert_eq!(
                            got.to_bits(),
                            expected.to_bits(),
                            "{settings} {name} en ({x}, {y}, {z}): {got} contra {expected}"
                        );
                    }
                }
            });
        }
    }
}
