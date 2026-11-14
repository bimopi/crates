impl WorldState {
    pub fn block_state(&self, position: BlockCoord) -> i32 {
        self.overrides
            .get(&position)
            .copied()
            .unwrap_or_else(|| default_block_state(position.y))
    }

    pub fn set_block_state(&mut self, position: BlockCoord, state: i32) -> bool {
        if !is_in_world(position.y) {
            return false;
        }
        if self.block_state(position) == state {
            return false;
        }
        self.overrides.insert(position, state);
        self.index_override(position, state);
        self.dirty = true;
        self.wake_fluid(position);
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
        // La luz de una celda depende de sus vecinos: se tira la caché del chunk y de sus ocho vecinos.
        let (chunk_x, chunk_z) = (position.x.div_euclid(16), position.z.div_euclid(16));
        for dx in -1..=1 {
            for dz in -1..=1 {
                self.light_cache.remove(&(chunk_x + dx, chunk_z + dz));
            }
        }
        let y = (position.y - MIN_Y) as usize;
        let index = (y / 16) * 4096
            + (y % 16) * 256
            + position.z.rem_euclid(16) as usize * 16
            + position.x.rem_euclid(16) as usize;
        self.chunk_overrides
            .entry((position.x.div_euclid(16), position.z.div_euclid(16)))
            .or_default()
            .insert(index, state);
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

    /// Luz de un chunk. Los chunks sin ediciones usan la luz por defecto; los editados,
    /// la de la caché si sigue válida, o la calculan y la guardan.
    pub fn light_for_chunk(&mut self, chunk_x: i32, chunk_z: i32) -> ChunkLight {
        if !self.chunk_is_edited(chunk_x, chunk_z) {
            return light::default_light();
        }
        if let Some(cached) = self.light_cache.get(&(chunk_x, chunk_z)) {
            return cached.clone();
        }
        let computed = light::compute(chunk_x, chunk_z, |p| self.block_state(p));
        self.light_cache.insert((chunk_x, chunk_z), computed.clone());
        computed
    }

    /// Calcula en paralelo la luz de los chunks editados que aún no están en la caché.
    /// Así una entrada que ve muchos chunks cambiados reparte el trabajo entre los núcleos.
    pub fn prefill_light(&mut self, chunks: &[(i32, i32)]) {
        let missing: Vec<(i32, i32)> = chunks
            .iter()
            .copied()
            .filter(|chunk| self.chunk_is_edited(chunk.0, chunk.1) && !self.light_cache.contains_key(chunk))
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
        let mut states = Vec::with_capacity(SECTION_COUNT * 4096);
        for section in 0..SECTION_COUNT {
            for local_y in 0..16 {
                let y = MIN_Y + section as i32 * 16 + local_y;
                states.extend(std::iter::repeat_n(default_block_state(y), 256));
            }
        }
        if let Some(overrides) = self.chunk_overrides.get(&(chunk_x, chunk_z)) {
            for (&index, &state) in overrides {
                states[index] = state;
            }
        }
        states
    }
}
