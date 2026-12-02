
impl VanillaChunkGen {
    /// Carga todos los registros del data pack y fija la semilla del mundo. Solo la
    /// primera llamada por datos y semilla lee el data pack; las demás reutilizan lo
    /// ya construido.
    pub fn new(data_root: &Path, seed: i64) -> Result<Self, String> {
        let shared = shared_for(data_root, seed)?;
        Ok(Self {
            scratch: DensityScratch::new(&shared.program),
            climate_scratch: DensityScratch::new(&shared.program),
            biomes: shared.biomes.clone(),
            corners: Vec::new(),
            aquifer_scratch: DensityScratch::new(&shared.program),
            densities: vec![0.0; SECTION_COUNT * 4096],
            shared,
        })
    }

    /// Se conservaba por compatibilidad: la memoria de trabajo ya se recicla sola entre
    /// chunks (por marcas, sin crecer), así que no hay nada que vaciar.
    pub fn clear_caches(&self) {}

    /// Estados de bloque de un chunk (índice = `sección·4096 + y_local·256 + z·16 + x`) y
    /// sus 16 biomas. La misma semilla y coordenadas dan siempre el mismo chunk.
    pub fn generate(&mut self, chunk_x: i32, chunk_z: i32) -> Result<GeneratedChunk, String> {
        let shared = Arc::clone(&self.shared);
        let program = &shared.program;
        let mut states = vec![BLOCK_STATE_AIR; SECTION_COUNT * 4096];
        self.scratch.set_chunk(chunk_x, chunk_z);

        // 1. Bloques por densidad: `final_density > 0` pone el bloque por defecto (piedra).
        // TODO: vanilla elige pizarra profunda bajo y = 0 y aplica vetas de mineral aquí;
        // de momento todo lo sólido es piedra.
        match &shared.final_shape {
            Some(shape) => self.fill_final_density(program, shape, chunk_x, chunk_z, &mut states),
            None => {
                for local_z in 0..16i32 {
                    for local_x in 0..16i32 {
                        let x = chunk_x * 16 + local_x;
                        let z = chunk_z * 16 + local_z;
                        for y in MIN_Y..=MAX_Y {
                            let density =
                                self.scratch.sample(program, shared.final_density, x, y, z);
                            self.densities[cell_index(local_x, (y - MIN_Y) as usize, local_z)] =
                                density;
                            if density > 0.0 {
                                states[cell_index(local_x, (y - MIN_Y) as usize, local_z)] =
                                    BLOCK_STATE_STONE;
                            }
                        }
                    }
                }
            }
        }

        // 2. Fluidos: cada hueco decide con los acuíferos de vanilla si es aire de cueva,
        // agua, lava o una barrera de piedra. Si el ajuste no los trae, se llena de agua
        // todo hueco bajo el nivel del mar (la aproximación de antes).
        if let Some((aquifer, nodes)) = &shared.aquifer {
            self.aquifer_scratch.set_chunk(chunk_x, chunk_z);
            let mut noise = CompiledAquifer {
                program,
                nodes,
                scratch: &mut self.aquifer_scratch,
            };
            let densities = &self.densities;
            let (min_x, min_z) = (chunk_x * 16, chunk_z * 16);
            let density = |x: i32, y: i32, z: i32| {
                f64::from(densities[cell_index(x - min_x, (y - MIN_Y) as usize, z - min_z)])
            };
            aquifer.fill_chunk(
                &mut noise,
                chunk_x,
                chunk_z,
                MIN_Y,
                WORLD_HEIGHT as i32,
                &density,
                &mut states,
            );
        } else {
            for state in &mut states[..=(SEA_LEVEL - MIN_Y) as usize * 256 + 255] {
                if *state == BLOCK_STATE_AIR {
                    *state = BLOCK_STATE_WATER;
                }
            }
        }

        // Alturas del terreno (bloque no aire más alto, más uno) y nivel de superficie
        // preliminar de cada columna. La superficie los usa para decidir dónde empieza.
        let heights = column_heights(&states);
        let prelims = self.preliminary_levels(chunk_x, chunk_z);

        // 3. Biomas de las 16 celdas de 4×4, desde el muestreador de vanilla. Se muestrean
        // en la superficie de la columna (o en el nivel del mar, si es un océano), que es
        // la altura a la que el bioma describe lo que ve el jugador.
        let biomes = self.chunk_biomes(chunk_x, chunk_z, &heights);

        // 4. Superficie: reescribe la primera capa con hierba, arena, nieve, terracota…
        let mut world = ChunkWorld {
            min_x: chunk_x * 16,
            min_z: chunk_z * 16,
            states: &mut states,
            heights,
            prelims,
            shared: &shared,
            biomes: &self.biomes,
            scratch: RefCell::new(&mut self.scratch),
            climate_scratch: RefCell::new(&mut self.climate_scratch),
            biome_cells: RefCell::new([None; BIOME_CELLS]),
        };
        shared.surface.build_surface(&shared.rule, &mut world);

        Ok(GeneratedChunk {
            block_states: states,
            biomes,
        })
    }

    /// El bioma de cada celda horizontal de 4×4 del chunk, en orden de filas de z. Se
    /// muestrea el centro de la celda a la altura de su superficie (el nivel del mar si la
    /// columna queda inundada, como en un océano).
    fn chunk_biomes(&mut self, chunk_x: i32, chunk_z: i32, heights: &[i32; 256]) -> [String; 16] {
        std::array::from_fn(|cell| {
            let local_x = (cell % 4) as i32 * 4 + 2;
            let local_z = (cell / 4) as i32 * 4 + 2;
            let top = (heights[(local_z * 16 + local_x) as usize] - 1).clamp(MIN_Y, MAX_Y);
            self.biome_name(chunk_x * 16 + local_x, top, chunk_z * 16 + local_z)
                .to_owned()
        })
    }

    /// El bioma en una posición de bloque, con el clima del router del overworld.
    fn biome_name(&mut self, x: i32, y: i32, z: i32) -> &str {
        let target = target_at(&self.shared, &mut self.climate_scratch, x, y, z);
        self.biomes.find_value(&target)
    }

    /// Nivel de superficie preliminar de cada columna del chunk, ya redondeado hacia abajo.
    fn preliminary_levels(&mut self, chunk_x: i32, chunk_z: i32) -> [i32; 256] {
        let program = &self.shared.program;
        let node = self.shared.preliminary;
        let scratch = &mut self.scratch;
        std::array::from_fn(|cell| {
            let x = chunk_x * 16 + (cell % 16) as i32;
            let z = chunk_z * 16 + (cell / 16) as i32;
            scratch.sample(program, node, x, 0, z).floor() as i32
        })
    }

    /// Rellena la piedra del chunk con la forma del overworld (`FinalShape`).
    ///
    /// Como `NoiseChunk` de vanilla: primero las esquinas de todas las celdas de 4×8×4 del
    /// chunk (5×49×5 por función, columna a columna para que la caché por columna sirva a
    /// toda la altura) y luego cada bloque es una interpolación de su celda.
    fn fill_final_density(
        &mut self,
        program: &DensityProgram,
        shape: &FinalShape,
        chunk_x: i32,
        chunk_z: i32,
        states: &mut [i32],
    ) {
        let (cell_xz, cell_y) = (shape.cell_xz, shape.cell_y);
        let cells_xz = 16 / cell_xz;
        let cells_y = (MAX_Y - MIN_Y + 1) / cell_y;
        let corners_xz = (cells_xz + 1) as usize;
        let corners_y = (cells_y + 1) as usize;
        let per_function = corners_xz * corners_xz * corners_y;
        self.corners.clear();
        self.corners.resize(per_function * 5, 0.0);
        // Índice de una esquina: función, columna (z, x) y altura.
        let at = |function: usize, i: usize, j: usize, k: usize| -> usize {
            function * per_function + (k * corners_xz + i) * corners_y + j
        };
        for k in 0..corners_xz {
            for i in 0..corners_xz {
                let x = chunk_x * 16 + i as i32 * cell_xz;
                let z = chunk_z * 16 + k as i32 * cell_xz;
                for j in 0..corners_y {
                    let y = MIN_Y + j as i32 * cell_y;
                    for (function, &node) in shape.inputs.iter().enumerate() {
                        self.corners[at(function, i, j, k)] =
                            self.scratch.sample(program, node, x, y, z);
                    }
                }
            }
        }

        let corners = &self.corners;
        let densities = &mut self.densities;
        let cell = |function: usize, i: usize, j: usize, k: usize| -> [f32; 8] {
            [
                corners[at(function, i, j, k)],
                corners[at(function, i + 1, j, k)],
                corners[at(function, i, j + 1, k)],
                corners[at(function, i + 1, j + 1, k)],
                corners[at(function, i, j, k + 1)],
                corners[at(function, i + 1, j, k + 1)],
                corners[at(function, i, j + 1, k + 1)],
                corners[at(function, i + 1, j + 1, k + 1)],
            ]
        };
        for cell_z in 0..cells_xz as usize {
            for cell_x in 0..cells_xz as usize {
                for cell_y_index in 0..cells_y as usize {
                    let base_y = MIN_Y + cell_y_index as i32 * cell_y;
                    let terrain_corners = cell(0, cell_x, cell_y_index, cell_z);
                    let noodle_corners = cell(1, cell_x, cell_y_index, cell_z);
                    let thickness_corners = cell(2, cell_x, cell_y_index, cell_z);
                    let ridge_a_corners = cell(3, cell_x, cell_y_index, cell_z);
                    let ridge_b_corners = cell(4, cell_x, cell_y_index, cell_z);
                    for dz in 0..cell_xz {
                        for dx in 0..cell_xz {
                            for dy in 0..cell_y {
                                let alpha = [
                                    dx as f32 / cell_xz as f32,
                                    dy as f32 / cell_y as f32,
                                    dz as f32 / cell_xz as f32,
                                ];
                                let squeezed = squeeze(lerp3(alpha, terrain_corners));
                                let sample = lerp3(alpha, noodle_corners);
                                let noodle_value =
                                    if sample >= shape.noodle_min && sample < shape.noodle_max {
                                        shape.in_value
                                    } else {
                                        let thick = lerp3(alpha, thickness_corners);
                                        let ridge = lerp3(alpha, ridge_a_corners)
                                            .abs()
                                            .max(lerp3(alpha, ridge_b_corners).abs());
                                        thick + ridge * shape.ridge_scale
                                    };
                                let y = base_y + dy;
                                let density = squeezed.min(noodle_value);
                                let local_x = cell_x as i32 * cell_xz + dx;
                                let local_z = cell_z as i32 * cell_xz + dz;
                                let index = cell_index(local_x, (y - MIN_Y) as usize, local_z);
                                densities[index] = density;
                                if density > 0.0 {
                                    states[index] = BLOCK_STATE_STONE;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Índice de una celda en `block_states`, con las coordenadas locales del chunk.
/// Igual que `WorldState::chunk_local_index`: `y_local = y - MIN_Y`.
#[inline]
fn cell_index(local_x: i32, local_y: usize, local_z: i32) -> usize {
    (local_y / 16) * 4096 + (local_y % 16) * 256 + local_z as usize * 16 + local_x as usize
}

/// Altura del bloque no aire más alto de cada columna, más uno (el valor de un `Heightmap`
/// `WORLD_SURFACE_WG`). Índice = `z·16 + x`, con el aire valiendo `MIN_Y` si la columna
/// está vacía.
fn column_heights(states: &[i32]) -> [i32; 256] {
    let mut heights = [MIN_Y; 256];
    for local_z in 0..16i32 {
        for local_x in 0..16i32 {
            let mut top = MIN_Y;
            for local_y in (0..WORLD_HEIGHT).rev() {
                if states[cell_index(local_x, local_y, local_z)] != BLOCK_STATE_AIR {
                    top = MIN_Y + local_y as i32 + 1;
                    break;
                }
            }
            heights[(local_z * 16 + local_x) as usize] = top;
        }
    }
    heights
}

/// El chunk mientras las reglas de superficie lo reescriben. Lee los bloques ya puestos
/// por la densidad y el agua, y escribe encima.
struct ChunkWorld<'a> {
    min_x: i32,
    min_z: i32,
    states: &'a mut Vec<i32>,
    heights: [i32; 256],
    prelims: [i32; 256],
    shared: &'a WorldgenShared,
    biomes: &'a ParameterList,
    scratch: RefCell<&'a mut DensityScratch>,
    climate_scratch: RefCell<&'a mut DensityScratch>,
    /// Bioma ya resuelto por celda de 4×4×4 del chunk, que es la resolución del bioma en
    /// vanilla. Índice `(z·4 + x)·96 + y` de celda.
    biome_cells: RefCell<[Option<&'a str>; BIOME_CELLS]>,
}

impl ChunkWorld<'_> {
    /// Coordenadas locales de una posición de bloque, o `None` si cae fuera del chunk.
    fn local(&self, x: i32, z: i32) -> Option<(i32, i32)> {
        let local_x = x - self.min_x;
        let local_z = z - self.min_z;
        if (0..16).contains(&local_x) && (0..16).contains(&local_z) {
            Some((local_x, local_z))
        } else {
            None
        }
    }
}

impl SurfaceWorld for ChunkWorld<'_> {
    fn chunk_min_x(&self) -> i32 {
        self.min_x
    }

    fn chunk_min_z(&self) -> i32 {
        self.min_z
    }

    fn min_y(&self) -> i32 {
        MIN_Y
    }

    fn max_y(&self) -> i32 {
        MAX_Y
    }

    fn block(&self, x: i32, y: i32, z: i32) -> i32 {
        if !(MIN_Y..=MAX_Y).contains(&y) {
            return BLOCK_STATE_AIR;
        }
        match self.local(x, z) {
            Some((local_x, local_z)) => {
                self.states[cell_index(local_x, (y - MIN_Y) as usize, local_z)]
            }
            None => BLOCK_STATE_AIR,
        }
    }

    fn set_block(&mut self, x: i32, y: i32, z: i32, state: i32) {
        if !(MIN_Y..=MAX_Y).contains(&y) {
            return;
        }
        if let Some((local_x, local_z)) = self.local(x, z) {
            self.states[cell_index(local_x, (y - MIN_Y) as usize, local_z)] = state;
        }
    }

    fn surface_height(&self, x: i32, z: i32) -> i32 {
        match self.local(x, z) {
            Some((local_x, local_z)) => self.heights[(local_z * 16 + local_x) as usize],
            None => MIN_Y,
        }
    }

    fn has_biome(&self, x: i32, y: i32, z: i32, name: &str) -> bool {
        // El bioma de vanilla vive en celdas de 4×4×4 y se muestrea en su origen.
        let key = (x.div_euclid(4), y.div_euclid(4), z.div_euclid(4));
        let cell_x = key.0 - self.min_x.div_euclid(4);
        let cell_z = key.2 - self.min_z.div_euclid(4);
        let cell_y = key.1 - MIN_Y.div_euclid(4);
        let index = if (0..4).contains(&cell_x)
            && (0..4).contains(&cell_z)
            && (0..BIOME_CELLS_Y as i32).contains(&cell_y)
        {
            Some(((cell_z * 4 + cell_x) as usize) * BIOME_CELLS_Y + cell_y as usize)
        } else {
            None
        };
        if let Some(index) = index {
            if let Some(found) = self.biome_cells.borrow()[index] {
                return found == name;
            }
        }
        let target = target_at(
            self.shared,
            &mut self.climate_scratch.borrow_mut(),
            key.0 * 4,
            key.1 * 4,
            key.2 * 4,
        );
        let found = self.biomes.find_value(&target);
        if let Some(index) = index {
            self.biome_cells.borrow_mut()[index] = Some(found);
        }
        found == name
    }

    fn preliminary_surface_level(&self, x: i32, z: i32) -> i32 {
        match self.local(x, z) {
            Some((local_x, local_z)) => self.prelims[(local_z * 16 + local_x) as usize],
            None => MIN_Y,
        }
    }

    fn density(&self, density: &Density, x: i32, y: i32, z: i32) -> f32 {
        let address = density as *const Density as usize;
        let node = self
            .shared
            .surface_densities
            .iter()
            .find(|(stored, _)| *stored == address)
            .map(|(_, node)| *node)
            .expect("función de densidad de superficie sin compilar");
        let v = self
            .scratch
            .borrow_mut()
            .sample(&self.shared.program, node, x, y, z);
        v
    }
}
