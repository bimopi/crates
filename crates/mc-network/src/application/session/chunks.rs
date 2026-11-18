/// Chunks que se generan, se calculan y se mandan de una vez. Con la generación
/// repartida entre núcleos cada lote tarda poco, y así el cliente no corta.
const CHUNK_BATCH: usize = 64;
/// Anillos de chunks más allá de la vista que se generan de fondo cuando la ventana ya
/// está completa. La luz ya obliga a tener el anillo `vista + 1`; con dos más, un paso
/// del jugador (o dos) encuentra el terreno nuevo hecho.
const PREFETCH_RINGS: i32 = 2;

/// Antes devolvía los generadores de la conexión a un grupo común. Ahora el grupo es
/// del servidor (`worldgen_pool`) y la sesión no tiene generadores propios: se deja
/// para no tocar la salida de la sesión.
pub(crate) fn return_generators(_data_root: &std::path::Path, _seed: i64, generators: Vec<VanillaChunkGen>) {
    drop(generators);
}

impl<'a, T, P, E, R, B, D, S> Session<'a, T, P, E, R, B, D, S>
where
    T: Transport,
    P: StatusSource,
    E: JsonEncoder,
    R: ProfileResolver,
    B: Broadcaster,
    D: PlayerRegistry,
    S: PlayerStore,
{
    /// Radio pedido por el cliente, acotado a 2..=`MAX_VIEW_DISTANCE` (10, como vanilla).
    fn wanted_view_distance(&self) -> i32 {
        self.client_view_distance
            .unwrap_or(MAX_VIEW_DISTANCE)
            .clamp(2, MAX_VIEW_DISTANCE)
    }

    /// Aplica el radio del cliente. Si ya está dentro, reajusta los chunks al instante.
    fn apply_view_distance(&mut self) -> Result<(), SessionError> {
        let wanted = self.wanted_view_distance();
        if wanted == self.view_distance {
            return Ok(());
        }
        self.view_distance = wanted;
        if self.joined {
            self.send(&ClientboundPacket::SetChunkCacheRadius { radius: wanted })?;
            if let Some((x, _, z)) = self.feet() {
                self.chunk_center = None;
                self.ensure_chunks(x, z)?;
            }
        }
        Ok(())
    }

    /// Genera los chunks que falten con el grupo de hilos del servidor y los guarda en
    /// el mundo, sin tener el mundo bloqueado mientras se genera. Si otra sesión ya pidió
    /// alguno, se espera a ese mismo en vez de generarlo dos veces.
    fn generate_chunks(&mut self, chunks: &[(i32, i32)]) -> Result<(), SessionError> {
        let mut missing: Vec<(i32, i32)> = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            chunks
                .iter()
                .copied()
                .filter(|&(chunk_x, chunk_z)| !world.has_terrain(chunk_x, chunk_z))
                .collect()
        };
        missing.dedup();
        if missing.is_empty() {
            return Ok(());
        }
        let pool = crate::application::worldgen_pool::pool_for(&self.data_root, self.seed).map_err(SessionError::Worldgen)?;
        let generated = pool.generate(&missing).map_err(SessionError::Worldgen)?;
        let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        for ((chunk_x, chunk_z), chunk) in generated {
            if !world.has_terrain(chunk_x, chunk_z) {
                world.insert_terrain(chunk_x, chunk_z, chunk);
            }
        }
        Ok(())
    }

    /// Pide de fondo los anillos que rodean la ventana actual, para que el siguiente
    /// paso del jugador no espere a la generación.
    fn prefetch_rings(&mut self) {
        let Some(center) = self.chunk_center else {
            return;
        };
        let inner = self.view_distance + 1;
        let outer = inner + PREFETCH_RINGS;
        let ring: Vec<(i32, i32)> = {
            let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            let mut ring: Vec<(i32, i32)> = (-outer..=outer)
                .flat_map(|dx| (-outer..=outer).map(move |dz| (dx, dz)))
                .filter(|&(dx, dz)| dx.abs().max(dz.abs()) > inner)
                .map(|(dx, dz)| (center.0 + dx, center.1 + dz))
                .filter(|&(chunk_x, chunk_z)| !world.has_terrain(chunk_x, chunk_z))
                .collect();
            ring.sort_by_key(|&(chunk_x, chunk_z)| (chunk_x - center.0).abs().max((chunk_z - center.1).abs()));
            ring
        };
        if ring.is_empty() {
            return;
        }
        if let Ok(pool) = crate::application::worldgen_pool::pool_for(&self.data_root, self.seed) {
            pool.prefetch(&ring);
        }
    }

    /// Superficie del origen, ya generada. Es la `y` de aparición por defecto.
    fn spawn_surface(&mut self) -> Result<f64, SessionError> {
        self.generate_chunks(&[(0, 0)])?;
        let world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(f64::from(world.column_at(0, 0).sky_top + 1))
    }

    /// Recentra la ventana de chunks. Solo manda ya el primer lote (lo que pisa el
    /// jugador y lo más cercano); el resto queda en `pending_chunks` y sale de lote en
    /// lote en cada vuelta del bucle (`stream_chunks`). Antes se generaban los 441 de
    /// golpe (~10 s) sin leer paquetes del cliente: el jugador se movía, nadie le
    /// contestaba y luego el servidor lo devolvía atrás una y otra vez.
    fn ensure_chunks(&mut self, x: f64, z: f64) -> Result<(), SessionError> {
        let center = (chunk_coord(x), chunk_coord(z));
        if self.chunk_center == Some(center) {
            return Ok(());
        }
        let desired = chunks_around(center.0, center.1, self.view_distance);
        let desired_set: HashSet<(i32, i32)> = desired.iter().copied().collect();
        let mut pending: Vec<(i32, i32)> = desired
            .into_iter()
            .filter(|chunk| !self.loaded_chunks.contains(chunk))
            .collect();
        // Se manda antes el chunk que pisa el jugador; el resto, de dentro afuera.
        pending.sort_by_key(|&(chunk_x, chunk_z)| {
            (chunk_x - center.0).abs().max((chunk_z - center.1).abs())
        });
        self.pending_chunks = pending;
        let left: Vec<(i32, i32)> = self
            .loaded_chunks
            .iter()
            .copied()
            .filter(|chunk| !desired_set.contains(chunk))
            .collect();

        self.send(&ClientboundPacket::SetChunkCacheCenter {
            x: center.0,
            z: center.1,
        })?;
        for (chunk_x, chunk_z) in left {
            self.send(&ClientboundPacket::ForgetLevelChunk {
                x: chunk_x,
                z: chunk_z,
            })?;
            self.loaded_chunks.remove(&(chunk_x, chunk_z));
        }
        self.chunk_center = Some(center);
        self.stream_chunks()
    }

    /// Manda el siguiente lote de chunks pendientes, si hay. Se llama en cada vuelta
    /// del bucle de la sesión, entre paquetes del cliente.
    fn stream_chunks(&mut self) -> Result<(), SessionError> {
        if self.pending_chunks.is_empty() {
            return Ok(());
        }
        let take = self.pending_chunks.len().min(CHUNK_BATCH);
        let batch: Vec<(i32, i32)> = self.pending_chunks.drain(..take).collect();
        self.send(&ClientboundPacket::ChunkBatchStart)?;
        // La luz de cada chunk mira `LIGHT_PAD` bloques de sus ocho vecinos: se generan
        // junto con el lote (los mismos generadores, en paralelo) para que salga exacta.
        let with_ring: Vec<(i32, i32)> = batch
            .iter()
            .flat_map(|&(chunk_x, chunk_z)| {
                (-1..=1).flat_map(move |dx| (-1..=1).map(move |dz| (chunk_x + dx, chunk_z + dz)))
            })
            .collect();
        self.generate_chunks(&with_ring)?;
        let payloads = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.prefill_light(&batch);
            world.chunk_payloads(&batch)
        };
        for (&(chunk_x, chunk_z), payload) in batch.iter().zip(payloads) {
            let biomes = self.biome_ids(&payload.biomes)?;
            self.send(&ClientboundPacket::LevelChunkWithLight {
                x: chunk_x,
                z: chunk_z,
                biomes,
                block_states: payload.block_states,
                light: payload.light,
            })?;
            self.loaded_chunks.insert((chunk_x, chunk_z));
        }
        self.send(&ClientboundPacket::ChunkBatchFinished {
            batch_size: batch.len() as i32,
        })?;
        if self.pending_chunks.is_empty() {
            self.prefetch_rings();
        }
        Ok(())
    }

    /// Id de registro de cada bioma de las 16 celdas de 4×4 de un chunk.
    fn biome_ids(&self, biomes: &[String; 16]) -> Result<[i32; 16], SessionError> {
        let mut ids = [0; 16];
        for (id, biome) in ids.iter_mut().zip(biomes) {
            *id = self.registry_index(BIOME_REGISTRY, biome)?;
        }
        Ok(ids)
    }

    /// Recalcula y anuncia la luz de los chunks que dependen de `position`: solo el suyo
    /// si la celda es interior, y el vecino si está en su borde (antes, siempre 9 chunks
    /// enteros por cada bloque, unos 300 KB a cada jugador).
    fn update_light(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let chunks = light_dependents(position);
        {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.prefill_light(&chunks);
        }
        for (x, z) in chunks {
            self.broadcast_light(x, z)?;
        }
        Ok(())
    }

    /// Anuncia la luz del chunk y de sus ocho vecinos: un cambio cerca del borde
    /// cambia la luz del chunk de al lado. Se calcula en paralelo antes de mandar.
    fn broadcast_light_around(&mut self, chunk_x: i32, chunk_z: i32) -> Result<(), SessionError> {
        let around: Vec<(i32, i32)> = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dz| (chunk_x + dx, chunk_z + dz)))
            .collect();
        {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.prefill_light(&around);
        }
        for (x, z) in around {
            self.broadcast_light(x, z)?;
        }
        Ok(())
    }

    /// Calcula la luz de un chunk y la manda a todos los clientes.
    fn broadcast_light(&mut self, chunk_x: i32, chunk_z: i32) -> Result<(), SessionError> {
        let light = self
            .world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .light_for_chunk(chunk_x, chunk_z);
        self.broadcast_packet(&ClientboundPacket::LightUpdate {
            x: chunk_x,
            z: chunk_z,
            light,
        })
    }
}
