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

/// Chunks cuya luz cambia si cambia esta celda. `light::compute` mira un bloque más
/// allá del borde, así que un vecino solo depende de la celda si está en el borde que
/// comparten: una celda interior afecta a 1 chunk en vez de 9 (la esquina, a 4).
pub fn light_dependents(position: BlockCoord) -> Vec<(i32, i32)> {
    let (chunk_x, chunk_z) = (position.x.div_euclid(16), position.z.div_euclid(16));
    let side = |local: i32| match local {
        0 => -1..=0,
        15 => 0..=1,
        _ => 0..=0,
    };
    let mut chunks = Vec::with_capacity(4);
    for dx in side(position.x.rem_euclid(16)) {
        for dz in side(position.z.rem_euclid(16)) {
            chunks.push((chunk_x + dx, chunk_z + dz));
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
        if self.block_state(position) == state {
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
        self.dirty = true;
        self.wake_fluid(position);
        self.enqueue_neighbor_checks(position);
        true
    }

    pub fn restore_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        self.overrides.insert(position, state);
        self.index_override(position, state);
        self.wake_fluid(position);
        true
    }

    fn index_override(&mut self, position: BlockCoord, state: i32) {
        self.invalidate_light_at(position);
        self.chunk_overrides
            .entry((position.x.div_euclid(16), position.z.div_euclid(16)))
            .or_default()
            .insert(override_index(position), state);
    }

    /// Quita una celda del índice por chunk; un chunk sin ediciones deja de contar como editado.
    fn forget_override(&mut self, position: BlockCoord) {
        self.invalidate_light_at(position);
        let chunk = (position.x.div_euclid(16), position.z.div_euclid(16));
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

    /// Luz de un chunk. Los chunks sin ediciones bajan la luz del cielo por la columna
    /// (las hojas la frenan); los editados, de la caché si sigue válida, o la calculan.
    pub fn light_for_chunk(&mut self, chunk_x: i32, chunk_z: i32) -> ChunkLight {
        if self.chunk_needs_light(chunk_x, chunk_z) && !self.light_cache.contains_key(&(chunk_x, chunk_z)) {
            let computed = self.light_readonly(chunk_x, chunk_z);
            self.light_cache.insert((chunk_x, chunk_z), computed.clone());
            return computed;
        }
        self.light_readonly(chunk_x, chunk_z)
    }

    /// Luz de un chunk sin cambiar la caché: la de los chunks sin cambios sale del terreno,
    /// y la de los que tienen cambios, de la caché o del cálculo completo.
    fn light_readonly(&self, chunk_x: i32, chunk_z: i32) -> ChunkLight {
        if !self.chunk_needs_light(chunk_x, chunk_z) {
            let states = self.chunk_block_states(chunk_x, chunk_z);
            return self.shaded_light(chunk_x, chunk_z, &states);
        }
        if let Some(cached) = self.light_cache.get(&(chunk_x, chunk_z)) {
            return cached.clone();
        }
        light::compute(chunk_x, chunk_z, |p| self.block_state(p))
    }

    /// Luz de un chunk sin ediciones a partir de sus bloques ya calculados.
    fn shaded_light(&self, chunk_x: i32, chunk_z: i32, states: &[i32]) -> ChunkLight {
        let sky_tops = self.chunk_sky_tops(chunk_x, chunk_z);
        light::shaded_columns(chunk_x, chunk_z, &sky_tops, |position| {
            states[chunk_local_index(position)]
        })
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
                                let block_states = self.chunk_block_states(chunk_x, chunk_z);
                                let light = if self.chunk_needs_light(chunk_x, chunk_z) {
                                    self.light_readonly(chunk_x, chunk_z)
                                } else {
                                    self.shaded_light(chunk_x, chunk_z, &block_states)
                                };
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
    /// Calcula en paralelo la luz de los chunks editados que aún no están en la caché.
    /// Así una entrada que ve muchos chunks cambiados reparte el trabajo entre los núcleos.
    pub fn prefill_light(&mut self, chunks: &[(i32, i32)]) {
        let missing: Vec<(i32, i32)> = chunks
            .iter()
            .copied()
            .filter(|chunk| self.chunk_needs_light(chunk.0, chunk.1) && !self.light_cache.contains_key(chunk))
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
                                let light =
                                    light::compute(chunk_x, chunk_z, |p| world.block_state(p));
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
            Some(terrain) => terrain.block_states.clone(),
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
