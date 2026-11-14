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
            let biome_id = self.registry_index(BIOME_REGISTRY, PLAINS_BIOME)?;
            self.send(&ClientboundPacket::ChunkBatchStart)?;
            // Primero se calcula en paralelo la luz de los chunks editados que falten.
            self.world
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .prefill_light(&entered);
            // Un chunk plano sin ediciones es el mismo cuerpo siempre: se codifica una sola vez.
            let default_body = crate::application::codec::chunk::default_chunk_body(biome_id)?;
            for (chunk_x, chunk_z) in entered {
                let edited = self
                    .world
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .chunk_is_edited(chunk_x, chunk_z);
                if edited {
                    let (block_states, light) = {
                        let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
                        (
                            world.chunk_block_states(chunk_x, chunk_z),
                            world.light_for_chunk(chunk_x, chunk_z),
                        )
                    };
                    self.send(&ClientboundPacket::LevelChunkWithLight {
                        x: chunk_x,
                        z: chunk_z,
                        biome_id,
                        block_states,
                        light,
                    })?;
                } else {
                    self.send(&ClientboundPacket::LevelChunkBody {
                        x: chunk_x,
                        z: chunk_z,
                        body: default_body.clone(),
                    })?;
                }
                self.loaded_chunks.insert((chunk_x, chunk_z));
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

    /// Recalcula y anuncia la luz del chunk que contiene `position`.
    fn update_light(&mut self, position: BlockCoord) -> Result<(), SessionError> {
        let chunk_x = chunk_coord(f64::from(position.x));
        let chunk_z = chunk_coord(f64::from(position.z));
        self.broadcast_light(chunk_x, chunk_z)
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
