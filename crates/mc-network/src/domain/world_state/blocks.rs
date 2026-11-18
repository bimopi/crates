/// Lo que se manda de un chunk al cliente: biomas, bloques y luz.
pub struct ChunkPayload {
    pub biomes: [String; 16],
    pub block_states: Vec<i32>,
    pub light: ChunkLight,
}
/// Índice de un bloque dentro de `chunk_block_states`: sección, fila y columna. Como
/// cada sección tiene 16 alturas de 256 celdas, el índice es la altura relativa por 256.
fn chunk_local_index(position: BlockCoord) -> usize {
    let local_y = (position.y - MIN_Y) as usize;
    local_y * 256 + position.z.rem_euclid(16) as usize * 16 + position.x.rem_euclid(16) as usize
}

/// Índice de una celda dentro de las ediciones de su chunk (orden del paquete).
fn override_index(position: BlockCoord) -> usize {
    let y = (position.y - MIN_Y) as usize;
    (y / 16) * 4096
        + (y % 16) * 256
        + position.z.rem_euclid(16) as usize * 16
        + position.x.rem_euclid(16) as usize
}

/// Chunks cuya luz cambia si cambia esta celda: los que la tienen dentro de su
/// rejilla de luz (el chunk más `LIGHT_PAD` bloques de cada vecino). Una celda en el
/// centro del chunk afecta solo a él; una cerca del borde, también al de al lado.
pub fn light_dependents(position: BlockCoord) -> Vec<(i32, i32)> {
    // El chunk c cubre de 16c - PAD a 16c + 15 + PAD.
    let range = |coord: i32| {
        (coord - light::LIGHT_PAD).div_euclid(16)..=(coord + light::LIGHT_PAD).div_euclid(16)
    };
    let mut chunks = Vec::with_capacity(4);
    for chunk_x in range(position.x) {
        for chunk_z in range(position.z) {
            chunks.push((chunk_x, chunk_z));
        }
    }
    chunks
}

impl WorldState {
    pub fn block_state(&self, position: BlockCoord) -> i32 {
        self.overrides
            .get(&position)
            .copied()
            .unwrap_or_else(|| self.terrain_block(position))
    }

    pub fn set_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        let old = self.block_state(position);
        if old == state {
            return false;
        }
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        if self.terrain.contains_key(&chunk) && self.terrain_block(position) == state {
            // Vuelve a ser lo que generó el terreno: no hace falta recordarlo. Así el agua
            // que se seca o el bloque puesto y quitado no dejan el chunk "editado" para
            // siempre (luz cara, caché de luz y archivo del mundo que solo crecen).
            self.overrides.remove(&position);
            self.forget_override(position);
        } else {
            self.overrides.insert(position, state);
            self.index_override(position, state);
        }
        // La luz solo cambia si cambia la emisión o la opacidad: la hierba que se
        // extiende o el trigo que crece no obligan a recalcular el chunk.
        if light::state_light(old) != light::state_light(state) {
            self.invalidate_light_at(position);
        }
        self.dirty = true;
        self.wake_fluid(position);
        self.enqueue_neighbor_checks(position);
        self.block_sim.note_change(position);
        true
    }

    pub fn restore_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        self.overrides.insert(position, state);
        self.index_override(position, state);
        self.invalidate_light_at(position);
        self.wake_fluid(position);
        true
    }

    fn index_override(&mut self, position: BlockCoord, state: i32) {
        self.edits_unsaved
            .insert((position.x.div_euclid(16), position.z.div_euclid(16)));
        self.chunk_overrides
            .entry((position.x.div_euclid(16), position.z.div_euclid(16)))
            .or_default()
            .insert(override_index(position), state);
    }

    /// Quita una celda del índice por chunk; un chunk sin ediciones deja de contar como editado.
    fn forget_override(&mut self, position: BlockCoord) {
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
        self.edits_unsaved.insert(chunk);
        if let Some(cells) = self.chunk_overrides.get_mut(&chunk) {
            cells.remove(&override_index(position));
            if cells.is_empty() {
                self.chunk_overrides.remove(&chunk);
            }
        }
    }

    /// Tira la luz guardada de los chunks que dependen de esta celda.
    fn invalidate_light_at(&mut self, position: BlockCoord) {
        for chunk in light_dependents(position) {
            self.light_cache.remove(&chunk);
        }
    }

    pub fn override_count(&self) -> usize {
        self.overrides.len()
    }

    pub fn overrides(&self) -> impl Iterator<Item = (BlockCoord, i32)> + '_ {
        self.overrides
            .iter()
            .map(|(position, state)| (*position, *state))
    }

    /// ¿El chunk tiene algún bloque cambiado? Sólo esos necesitan calcular su luz.
    pub fn chunk_is_edited(&self, chunk_x: i32, chunk_z: i32) -> bool {
        self.chunk_overrides.contains_key(&(chunk_x, chunk_z))
    }

    /// ¿Necesita luz calculada? Sí si el chunk o uno de sus ocho vecinos tiene cambios:
    /// una fuente de luz junto al borde ilumina el chunk de al lado.
    pub fn chunk_needs_light(&self, chunk_x: i32, chunk_z: i32) -> bool {
        (-1..=1).any(|dx| (-1..=1).any(|dz| self.chunk_is_edited(chunk_x + dx, chunk_z + dz)))
    }

    /// Luz de un chunk, de la caché o calculada (y guardada).
    pub fn light_for_chunk(&mut self, chunk_x: i32, chunk_z: i32) -> ChunkLight {
        if let Some(cached) = self.light_cache.get(&(chunk_x, chunk_z)) {
            return self.client_light(cached.clone());
        }
        let computed = self.compute_light(chunk_x, chunk_z);
        self.light_cache.insert((chunk_x, chunk_z), computed.clone());
        self.client_light(computed)
    }

    /// Luz de un chunk sin cambiar la caché.
    fn light_readonly(&self, chunk_x: i32, chunk_z: i32) -> ChunkLight {
        match self.light_cache.get(&(chunk_x, chunk_z)) {
            Some(cached) => cached.clone(),
            None => self.compute_light(chunk_x, chunk_z),
        }
    }

    /// La luz completa (cielo y bloques, propagada en las seis direcciones) para todos
    /// los chunks. Antes los chunks sin ediciones solo bajaban la luz del cielo en
    /// vertical: bajo cualquier árbol o saliente quedaba a 0 y se veía negro, y la
    /// lava o la piedra luminosa naturales no alumbraban.
    fn compute_light(&self, chunk_x: i32, chunk_z: i32) -> ChunkLight {
        light::compute_columns(|x, z, column| {
            // Un vecino aún sin generar se aproxima con la columna del borde más
            // cercana de este chunk, en vez de tratarlo como aire (que inundaría de
            // cielo el borde) o como piedra (que lo dejaría negro).
            let (mut world_x, mut world_z) = (chunk_x * 16 + x, chunk_z * 16 + z);
            let mut chunk = (world_x.div_euclid(16), world_z.div_euclid(16));
            if !self.terrain.contains_key(&chunk) {
                world_x = chunk_x * 16 + x.clamp(0, 15);
                world_z = chunk_z * 16 + z.clamp(0, 15);
                chunk = (chunk_x, chunk_z);
            }
            self.fill_light_column(chunk, world_x, world_z, column);
        })
    }

    /// Estados de una columna del mundo, de `light::COLUMN_MIN_Y` hacia arriba: el
    /// terreno leído de su array y encima las ediciones del chunk.
    fn fill_light_column(&self, chunk: (i32, i32), world_x: i32, world_z: i32, column: &mut [i32]) {
        column.fill(BLOCK_STATE_AIR);
        let first = (MIN_Y - light::COLUMN_MIN_Y) as usize;
        let Some(terrain) = self.terrain.get(&chunk) else {
            return;
        };
        let base = world_z.rem_euclid(16) as usize * 16 + world_x.rem_euclid(16) as usize;
        for (offset, cell) in column[first..].iter_mut().take(WORLD_HEIGHT).enumerate() {
            *cell = i32::from(terrain.block_states[offset * 256 + base]);
        }
        if let Some(edits) = self.chunk_overrides.get(&chunk) {
            for (offset, cell) in column[first..].iter_mut().take(WORLD_HEIGHT).enumerate() {
                if let Some(&state) = edits.get(&(offset * 256 + base)) {
                    *cell = state;
                }
            }
        }
    }

    /// Bioma, bloques y luz de varios chunks, calculados en paralelo y sin tocar la caché.    /// Los chunks con cambios deben tener su luz ya en la caché (`prefill_light`).
    pub fn chunk_payloads(&self, chunks: &[(i32, i32)]) -> Vec<ChunkPayload> {
        if chunks.is_empty() {
            return Vec::new();
        }
        let threads = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .min(chunks.len());
        let per_thread = chunks.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let handles: Vec<_> = chunks
                .chunks(per_thread)
                .map(|part| {
                    scope.spawn(move || {
                        part.iter()
                            .map(|&(chunk_x, chunk_z)| {
                                // Los bloques se calculan una vez: el paquete y la luz los usan.
                                let block_states = self.client_states(self.chunk_block_states(chunk_x, chunk_z));
                                let light = self.client_light(self.light_readonly(chunk_x, chunk_z));
                                ChunkPayload {
                                    biomes: self.chunk_biomes(chunk_x, chunk_z),
                                    block_states,
                                    light,
                                }
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().unwrap_or_default())
                .collect()
        })
    }
    /// Calcula en paralelo la luz de los chunks que aún no están en la caché, para
    /// repartir entre los núcleos el trabajo de una entrada o de un lote de cambios.
    pub fn prefill_light(&mut self, chunks: &[(i32, i32)]) {
        let missing: Vec<(i32, i32)> = chunks
            .iter()
            .copied()
            .filter(|chunk| !self.light_cache.contains_key(chunk))
            .collect();
        if missing.is_empty() {
            return;
        }
        let threads = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .min(missing.len());
        let per_thread = missing.len().div_ceil(threads);
        let world: &WorldState = self;
        let computed: Vec<((i32, i32), ChunkLight)> = std::thread::scope(|scope| {
            let handles: Vec<_> = missing
                .chunks(per_thread)
                .map(|part| {
                    scope.spawn(move || {
                        part.iter()
                            .map(|&(chunk_x, chunk_z)| {
                                let light = world.compute_light(chunk_x, chunk_z);
                                ((chunk_x, chunk_z), light)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().unwrap_or_default())
                .collect()
        });
        for (chunk, light) in computed {
            self.light_cache.insert(chunk, light);
        }
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn chunk_block_states(&self, chunk_x: i32, chunk_z: i32) -> Vec<i32> {
        // Los bloques del generador de vanilla, ya en el orden del paquete. Un chunk
        // sin generar sale como aire: la sesión lo genera antes de pedir la carga.
        let mut states = match self.terrain.get(&(chunk_x, chunk_z)) {
            Some(terrain) => terrain.block_states.iter().map(|&state| i32::from(state)).collect(),
            None => vec![BLOCK_STATE_AIR; SECTION_COUNT * 4096],
        };
        if let Some(overrides) = self.chunk_overrides.get(&(chunk_x, chunk_z)) {
            for (&index, &state) in overrides {
                states[index] = state;
            }
        }
        states
    }
}
