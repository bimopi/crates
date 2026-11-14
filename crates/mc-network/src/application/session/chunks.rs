/// Chunks que se calculan a la vez antes de mandarlos.
const CHUNK_BATCH: usize = 32;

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

    fn ensure_chunks(&mut self, x: f64, z: f64) -> Result<(), SessionError> {
        let center = (chunk_coord(x), chunk_coord(z));
        if self.chunk_center == Some(center) {
            return Ok(());
        }
        let desired = chunks_around(center.0, center.1, self.view_distance);
        let desired_set: HashSet<(i32, i32)> = desired.iter().copied().collect();
        let entered: Vec<(i32, i32)> = desired
            .into_iter()
            .filter(|chunk| !self.loaded_chunks.contains(chunk))
            .collect();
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
        if !entered.is_empty() {
            let batch_size = entered.len() as i32;
            self.send(&ClientboundPacket::ChunkBatchStart)?;
            // El terreno de los chunks que llegan, y de los vecinos de los editados (su luz
            // mira a esos vecinos), se calcula antes de codificar.
            {
                let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
                world.prepare_terrain(&entered);
                let ring: Vec<(i32, i32)> = entered
                    .iter()
                    .filter(|&&(chunk_x, chunk_z)| world.chunk_needs_light(chunk_x, chunk_z))
                    .flat_map(|&(chunk_x, chunk_z)| {
                        (-1..=1).flat_map(move |dx| {
                            (-1..=1).map(move |dz| (chunk_x + dx, chunk_z + dz))
                        })
                    })
                    .collect();
                world.prepare_terrain(&ring);
            }
            // Por lotes: cada lote se calcula en paralelo y se manda en orden. Así no se
            // acumulan cientos de chunks en memoria a la vez.
            for batch in entered.chunks(CHUNK_BATCH) {
                let payloads = {
                    let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
                    world.prefill_light(batch);
                    world.chunk_payloads(batch)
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
            }
            self.send(&ClientboundPacket::ChunkBatchFinished { batch_size })?;
        }
        for (chunk_x, chunk_z) in left {
            self.send(&ClientboundPacket::ForgetLevelChunk {
                x: chunk_x,
                z: chunk_z,
            })?;
            self.loaded_chunks.remove(&(chunk_x, chunk_z));
        }
        self.chunk_center = Some(center);
        Ok(())
    }

    /// Id de registro de cada bioma de las 16 celdas de 4×4 de un chunk.
    fn biome_ids(&self, biomes: &[Biome; 16]) -> Result<[i32; 16], SessionError> {
        let mut ids = [0; 16];
        for (id, biome) in ids.iter_mut().zip(biomes) {
            *id = self.registry_index(BIOME_REGISTRY, biome.registry_name())?;
        }
        Ok(ids)
    }

    /// Recalcula y anuncia la luz del chunk que contiene `position`.
    fn update_light(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let chunk_x = chunk_coord(f64::from(position.x));
        let chunk_z = chunk_coord(f64::from(position.z));
        self.broadcast_light_around(chunk_x, chunk_z)
    }

    /// Anuncia la luz del chunk y de sus ocho vecinos: un cambio cerca del borde
    /// cambia la luz del chunk de al lado. Se calcula en paralelo antes de mandar.
    fn broadcast_light_around(&mut self, chunk_x: i32, chunk_z: i32) -> Result<(), SessionError> {
        let around: Vec<(i32, i32)> = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dz| (chunk_x + dx, chunk_z + dz)))
            .collect();
        {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            // Un chunk aún no cargado no tiene árboles en la caché. Si se calcula
            // su luz antes de generarlo, esa luz se queda guardada sin las copas.
            world.prepare_terrain(&around);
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
