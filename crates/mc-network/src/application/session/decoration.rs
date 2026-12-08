/// Avisa una sola vez si el data pack no trae la decoración: el mundo sigue sin ella.
static DECORATION_WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Los chunks a `radius` (Chebyshev) o menos de alguno de `chunks`, sin repetir.
fn chunk_ring(chunks: &[(i32, i32)], radius: i32) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = chunks
        .iter()
        .flat_map(|&(chunk_x, chunk_z)| {
            (-radius..=radius).flat_map(move |dx| (-radius..=radius).map(move |dz| (chunk_x + dx, chunk_z + dz)))
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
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
    /// Deja `chunks` listos para mandarse, como el estado `FULL` de vanilla: el terreno a
    /// dos chunks generado y la decoración a uno hecha (la de un vecino puede escribir en
    /// el chunk, y la luz mira `LIGHT_PAD` bloques del vecino).
    fn prepare_full_chunks(&mut self, chunks: &[(i32, i32)]) -> Result<(), SessionError> {
        self.generate_chunks(&chunk_ring(chunks, 2))?;
        let decorator = match crate::domain::world_state::decorator_for(&self.data_root, self.seed, self.dimension) {
            Ok(decorator) => decorator,
            Err(error) => {
                if !DECORATION_WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    eprintln!("[mundo] sin decoración ({error}): el terreno va sin árboles ni menas");
                }
                return Ok(());
            }
        };
        let ring = chunk_ring(chunks, 1);
        let (chests, sentries, frames) = {
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            world.decorate_chunks(&decorator, &ring);
            world.take_end_city_spawns()
        };
        if let Some(gameplay) = self.gameplay {
            if !chests.is_empty() {
                let mut entities = gameplay
                    .block_entities
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                for (pos, table, seed) in chests {
                    let entity = entities.get_or_create(
                        self.dimension,
                        pos,
                        crate::domain::containers::block_entities::ContainerBlock::Chest,
                    );
                    if entity.is_empty() && entity.loot_table.is_none() {
                        entity.loot_table = Some((table.to_owned(), seed));
                    }
                }
            }
        }
        let mut spawned_mobs = Vec::with_capacity(sentries.len());
        let mut spawned_frames = Vec::with_capacity(frames.len());
        if !sentries.is_empty() || !frames.is_empty() {
            let elytra = mc_registry::domain::item_registry::item_id("elytra")
                .map(crate::domain::ItemStack::one);
            let mut world = self.world.lock().unwrap_or_else(PoisonError::into_inner);
            for pos in sentries {
                let id = self.entities.allocate_entity_id();
                spawned_mobs.push(world.summon_city_shulker(pos, id));
            }
            if let Some(stack) = elytra {
                for (pos, facing) in frames {
                    let id = self.entities.allocate_entity_id();
                    spawned_frames.push(world.spawn_item_frame(id, pos, facing, stack));
                }
            }
        }
        for mob in spawned_mobs {
            self.broadcast_packet(&mobs::add_packet(&mob))?;
            self.broadcast_packet(&mobs::sync_packet(&mob))?;
            if let Some(data) = mobs::data_packet(&mob) {
                self.broadcast_packet(&data)?;
            }
        }
        for frame in spawned_frames {
            for pkt in item_frame_packets(&frame) {
                self.broadcast_packet(&pkt)?;
            }
        }
        Ok(())
    }
}

pub(crate) fn item_frame_packets(
    frame: &crate::domain::world_state::ItemFrame,
) -> [ClientboundPacket; 2] {
    let add = ClientboundPacket::AddEntity {
        entity_id: frame.entity_id,
        uuid: frame.uuid,
        entity_type: 74,
        x: f64::from(frame.position.x) + 0.5,
        y: f64::from(frame.position.y) + 0.5,
        z: f64::from(frame.position.z) + 0.5,
        data: i32::from(frame.facing),
    };
    let data = ClientboundPacket::Combat(crate::domain::combat::packets::CombatPacket::EntityData {
        entity_id: frame.entity_id,
        values: vec![
            (
                8,
                crate::domain::combat::packets::DataValue::Direction(i32::from(frame.facing)),
            ),
            (
                9,
                crate::domain::combat::packets::DataValue::Item(frame.item),
            ),
        ],
    });
    [add, data]
}
