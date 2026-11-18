// Guardado de chunks en un almacén (las regiones de la dimensión).
//
// El terreno generado y decorado se guarda para que soltarlo de la memoria o
// reiniciar no obligue a regenerarlo (y para no perder lo que la decoración de un
// vecino escribió en él). Las ediciones del jugador viajan en el mismo registro del
// chunk; al arrancar se cargan todas en memoria, como siempre.

/// Posición de una celda a partir de su chunk y su índice en el orden del paquete.
fn cell_from_index(chunk: (i32, i32), index: usize) -> BlockCoord {
    BlockCoord::new(
        chunk.0 * 16 + (index % 16) as i32,
        MIN_Y + (index / 256) as i32,
        chunk.1 * 16 + (index / 16 % 16) as i32,
    )
}

impl WorldState {
    /// Usa este almacén para los chunks de este mundo (una dimensión).
    pub fn set_chunk_store(&mut self, store: Arc<dyn ChunkStore>) {
        self.chunk_store = Some(store);
    }

    /// El almacén, para leer o escribir sin tener el mundo bloqueado.
    pub fn chunk_store(&self) -> Option<Arc<dyn ChunkStore>> {
        self.chunk_store.clone()
    }

    pub fn has_chunk_store(&self) -> bool {
        self.chunk_store.is_some()
    }

    /// Carga en memoria las ediciones guardadas en el almacén. Las que ya había (de
    /// `world-overrides.txt`) quedan debajo: el almacén es más nuevo. Un chunk que
    /// tenía ediciones del archivo de texto queda pendiente de guardar, para que esas
    /// ediciones se migren a su región. Devuelve cuántas celdas se cargaron.
    pub fn load_stored_edits(&mut self) -> std::io::Result<usize> {
        let Some(store) = self.chunk_store.clone() else {
            return Ok(0);
        };
        let legacy: HashSet<(i32, i32)> = self.edits_unsaved.clone();
        let mut loaded = 0;
        for (chunk, edits) in store.all_edits()? {
            for (index, state) in edits {
                if index < SECTION_COUNT * 4096 {
                    self.restore_block_state(cell_from_index(chunk, index), state);
                    loaded += 1;
                }
            }
            if !legacy.contains(&chunk) {
                self.edits_unsaved.remove(&chunk);
            }
        }
        Ok(loaded)
    }

    /// El terreno de este chunk cambió (la decoración escribió en él): hay que
    /// guardarlo antes de soltarlo de la memoria.
    pub fn mark_terrain_unsaved(&mut self, chunk: (i32, i32)) {
        if self.terrain.contains_key(&chunk) {
            self.terrain_unsaved.insert(chunk);
        }
    }

    /// ¿Ya pasó la decoración por este chunk?
    pub fn is_decorated(&self, chunk: (i32, i32)) -> bool {
        self.terrain.get(&chunk).is_some_and(|terrain| terrain.decorated)
    }

    /// Marca el chunk como decorado (y pendiente de guardar).
    pub fn set_decorated(&mut self, chunk: (i32, i32)) {
        if let Some(terrain) = self.terrain.get_mut(&chunk) {
            terrain.decorated = true;
            self.terrain_unsaved.insert(chunk);
        }
    }

    /// Mete en la caché un terreno leído del almacén. Ya está guardado: se puede
    /// soltar sin volver a escribirlo.
    pub fn insert_stored_terrain(&mut self, chunk: (i32, i32), stored: StoredTerrain) {
        if stored.block_states.len() != SECTION_COUNT * 4096 {
            return;
        }
        self.terrain.insert(
            chunk,
            ChunkTerrain::from_states(stored.block_states, stored.biomes, stored.decorated),
        );
        self.terrain_born.insert(chunk, Instant::now());
        self.terrain_unsaved.remove(&chunk);
        for dx in -1..=1 {
            for dz in -1..=1 {
                self.light_cache.remove(&(chunk.0 + dx, chunk.1 + dz));
            }
        }
    }

    /// Lee del almacén los chunks que pueda de `chunks` y devuelve los que siguen sin
    /// terreno (hay que generarlos). Sin almacén, los devuelve todos.
    pub fn restore_stored_terrain(&mut self, chunks: &[(i32, i32)]) -> Vec<(i32, i32)> {
        let Some(store) = self.chunk_store.clone() else {
            return chunks.to_vec();
        };
        let mut missing = Vec::new();
        for &chunk in chunks {
            match store.load(chunk) {
                Ok(Some(StoredChunk {
                    terrain: Some(terrain),
                    ..
                })) => self.insert_stored_terrain(chunk, terrain),
                Ok(_) => missing.push(chunk),
                Err(error) => {
                    eprintln!("[regiones] no se pudo leer el chunk {chunk:?}: {error}");
                    missing.push(chunk);
                }
            }
        }
        missing
    }

    /// El registro de un chunk tal como está en memoria: su terreno (si está) y sus
    /// ediciones ordenadas por índice.
    fn stored_chunk(&self, chunk: (i32, i32)) -> StoredChunk {
        let terrain = self.terrain.get(&chunk).map(|terrain| StoredTerrain {
            block_states: terrain.block_states.clone(),
            biomes: terrain.biomes.clone(),
            decorated: terrain.decorated,
        });
        let mut edits: Vec<(usize, i32)> = self
            .chunk_overrides
            .get(&chunk)
            .map(|cells| cells.iter().map(|(&index, &state)| (index, state)).collect())
            .unwrap_or_default();
        edits.sort_unstable();
        StoredChunk { terrain, edits }
    }

    /// Saca los chunks pendientes de guardar con su contenido. El llamante los
    /// escribe con `chunk_store()` sin el mundo bloqueado; si falla, los devuelve con
    /// `requeue_unsaved`. Sin almacén no hay nada que sacar.
    pub fn take_unsaved_chunks(&mut self) -> Vec<((i32, i32), StoredChunk)> {
        if self.chunk_store.is_none() {
            self.edits_unsaved.clear();
            self.terrain_unsaved.clear();
            return Vec::new();
        }
        let mut chunks: Vec<(i32, i32)> = self.terrain_unsaved.union(&self.edits_unsaved).copied().collect();
        chunks.sort_unstable();
        self.terrain_unsaved.clear();
        self.edits_unsaved.clear();
        chunks.into_iter().map(|chunk| (chunk, self.stored_chunk(chunk))).collect()
    }

    /// Vuelve a marcar como pendientes unos chunks que no se pudieron guardar.
    pub fn requeue_unsaved(&mut self, chunks: &[(i32, i32)]) {
        for &chunk in chunks {
            self.edits_unsaved.insert(chunk);
            self.mark_terrain_unsaved(chunk);
        }
    }

    /// Guarda ya todo lo pendiente (al cerrar). Devuelve cuántos chunks se escribieron.
    pub fn save_unsaved_chunks(&mut self) -> std::io::Result<usize> {
        let Some(store) = self.chunk_store.clone() else {
            return Ok(0);
        };
        let pending = self.take_unsaved_chunks();
        let mut failed = Vec::new();
        let mut first_error = None;
        for (chunk, data) in &pending {
            if let Err(error) = store.save(*chunk, data) {
                failed.push(*chunk);
                first_error.get_or_insert(error);
            }
        }
        self.requeue_unsaved(&failed);
        match first_error {
            Some(error) => Err(error),
            None => Ok(pending.len()),
        }
    }

    /// Antes de soltar un chunk de la memoria: si su terreno cambió desde que se
    /// guardó, se escribe. Devuelve falso si no se pudo (y entonces no se suelta).
    fn persist_before_evict(&mut self, chunk: (i32, i32)) -> bool {
        if !self.terrain_unsaved.contains(&chunk) {
            return true;
        }
        let Some(store) = self.chunk_store.clone() else {
            // Sin almacén el chunk se regenera igual al volver, como antes.
            return true;
        };
        match store.save(chunk, &self.stored_chunk(chunk)) {
            Ok(()) => {
                self.terrain_unsaved.remove(&chunk);
                self.edits_unsaved.remove(&chunk);
                true
            }
            Err(error) => {
                eprintln!("[regiones] no se pudo guardar el chunk {chunk:?}: {error}");
                false
            }
        }
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;
    use crate::adapters::region_file::RegionStore;

    fn store(name: &str) -> (std::path::PathBuf, Arc<dyn ChunkStore>) {
        let mut dir = std::env::temp_dir();
        dir.push(format!("mc-world-storage-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Arc::new(RegionStore::open(&dir).expect("regiones"));
        (dir, store)
    }

    #[test]
    fn un_chunk_decorado_se_guarda_al_soltarlo_y_vuelve_igual() {
        let (dir, store) = store("soltar");
        let mut world = WorldState::flat();
        world.set_chunk_store(store);
        world.set_decorated((3, 3));
        let before = world.chunk_block_states(3, 3);
        let total = world.terrain_chunks();
        let freed = world.evict_far_terrain(&[(10_000.0, 10_000.0)], 1, Duration::ZERO, 0);
        assert_eq!(freed, total);
        assert!(!world.has_terrain(3, 3));

        let missing = world.restore_stored_terrain(&[(3, 3), (2, 2)]);
        assert_eq!(missing, vec![(2, 2)], "solo el decorado estaba guardado");
        assert!(world.is_decorated((3, 3)));
        assert_eq!(world.chunk_block_states(3, 3), before);
        // Recién leído: no queda nada pendiente de escribir.
        assert!(world.take_unsaved_chunks().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn las_ediciones_viajan_con_su_chunk() {
        let (dir, store) = store("ediciones");
        let mut world = WorldState::flat();
        world.set_chunk_store(store.clone());
        let cell = BlockCoord::new(-5, 90, 7);
        assert!(world.set_block_state(cell, BLOCK_STATE_STONE));
        let pending = world.take_unsaved_chunks();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].0, (-1, 0));
        for (chunk, data) in &pending {
            store.save(*chunk, data).expect("guardar");
        }

        let mut fresh = WorldState::flat();
        fresh.set_chunk_store(store);
        assert_eq!(fresh.load_stored_edits().expect("cargar"), 1);
        assert_eq!(fresh.block_state(cell), BLOCK_STATE_STONE);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
