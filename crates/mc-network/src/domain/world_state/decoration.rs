// Decoración de los chunks generados (`worldgen::Decorator`) sobre la caché de terreno.
//
// Como vanilla, un chunk se decora cuando sus ocho vecinos ya tienen terreno, y la
// decoración puede escribir en esos vecinos (un árbol en el borde). Un chunk solo está
// listo para mandarse cuando él y sus ocho vecinos están decorados: así ningún árbol
// del vecino aparece después de que el cliente lo haya recibido.

/// Un centro a decorar con el terreno de sus 3×3 chunks, sacado de la caché.
type DecorationJob = ((i32, i32), Vec<((i32, i32), ChunkTerrain)>);

/// Hilos que como mucho decoran a la vez: uno por núcleo menos el del tic.
fn decoration_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get().saturating_sub(1).max(1))
}

impl WorldState {
    /// Decora cada chunk de `chunks` que aún no lo esté y tenga los ocho vecinos en la
    /// caché. Devuelve cuántos se decoraron. Lo que la decoración escribe va al terreno
    /// (no son ediciones del jugador) y queda pendiente de guardar en su región.
    ///
    /// Los centros se reparten en nueve clases por `(x mod 3, z mod 3)`: dos centros de la
    /// misma clase están a tres chunks o más, así que sus regiones de 3×3 no se tocan y se
    /// decoran a la vez en varios hilos. Las clases van una tras otra y en orden fijo, así
    /// que el resultado es el mismo que decorarlos de uno en uno en ese orden (y no
    /// depende del número de hilos).
    pub fn decorate_chunks(&mut self, decorator: &super::worldgen::Decorator, chunks: &[(i32, i32)]) -> usize {
        let mut ordered: Vec<(i32, i32)> = chunks.to_vec();
        ordered.sort_unstable();
        ordered.dedup();
        ordered.retain(|&center| {
            !self.is_decorated(center)
                && (-1..=1).all(|dz| (-1..=1).all(|dx| self.has_terrain(center.0 + dx, center.1 + dz)))
        });
        let mut done = 0;
        for class in 0..9 {
            let centers: Vec<(i32, i32)> = ordered
                .iter()
                .copied()
                .filter(|&(x, z)| x.rem_euclid(3) * 3 + z.rem_euclid(3) == class)
                .collect();
            if centers.is_empty() {
                continue;
            }
            // Cada trabajo se lleva el terreno de sus 3×3 chunks (disjuntos en la clase).
            let mut jobs: Vec<DecorationJob> = centers
                .iter()
                .map(|&center| {
                    let taken = (-1..=1)
                        .flat_map(|dz| (-1..=1).map(move |dx| (center.0 + dx, center.1 + dz)))
                        .filter_map(|chunk| self.terrain.remove(&chunk).map(|terrain| (chunk, terrain)))
                        .collect();
                    (center, taken)
                })
                .collect();
            let decorate = |(center, taken): &mut DecorationJob| {
                let mut region = super::worldgen::Region::new(*center, decorator.min_y(), decorator.height());
                for (chunk, terrain) in taken.iter_mut() {
                    region.attach(*chunk, &mut terrain.block_states, &terrain.biomes);
                }
                decorator.decorate(&mut region);
                (
                    region.touched_chunks(),
                    region.loot_chests,
                    region.sentry_shulkers,
                    region.elytra_frames,
                )
            };
            let threads = decoration_threads().min(jobs.len()).max(1);
            let outputs: Vec<_> = if threads == 1 {
                jobs.iter_mut().map(decorate).collect()
            } else {
                let per_thread = jobs.len().div_ceil(threads);
                std::thread::scope(|scope| {
                    let handles: Vec<_> = jobs
                        .chunks_mut(per_thread)
                        .map(|part| scope.spawn(move || part.iter_mut().map(decorate).collect::<Vec<_>>()))
                        .collect();
                    handles
                        .into_iter()
                        .flat_map(|handle| handle.join().expect("un hilo de decoración se cayó"))
                        .collect()
                })
            };
            for ((center, taken), (touched, chests, sentries, frames)) in
                jobs.into_iter().zip(outputs)
            {
                for (chunk, terrain) in taken {
                    let terrain = if touched.contains(&chunk) {
                        // Las alturas por columna cambian con los árboles y los lagos.
                        ChunkTerrain::from_states(terrain.block_states, terrain.biomes, terrain.decorated)
                    } else {
                        terrain
                    };
                    self.terrain.insert(chunk, terrain);
                }
                for chunk in &touched {
                    self.mark_terrain_unsaved(*chunk);
                    for dx in -1..=1 {
                        for dz in -1..=1 {
                            self.light_cache.remove(&(chunk.0 + dx, chunk.1 + dz));
                        }
                    }
                }
                self.pending_city_chests.extend(chests);
                self.pending_city_shulkers.extend(sentries);
                self.pending_city_frames.extend(frames);
                self.set_decorated(center);
                done += 1;
            }
        }
        done
    }

    pub fn take_end_city_spawns(
        &mut self,
    ) -> (
        Vec<(BlockCoord, &'static str, i64)>,
        Vec<BlockCoord>,
        Vec<(BlockCoord, u8)>,
    ) {
        (
            std::mem::take(&mut self.pending_city_chests),
            std::mem::take(&mut self.pending_city_shulkers),
            std::mem::take(&mut self.pending_city_frames),
        )
    }

    pub fn summon_city_shulker(&mut self, pos: BlockCoord, entity_id: i32) -> Mob {
        let mut mob = Mob::new(
            entity_id,
            MobKind::Shulker,
            f64::from(pos.x) + 0.5,
            f64::from(pos.y),
            f64::from(pos.z) + 0.5,
        );
        mob.persistent = true;
        mob.shulker_face = (0..6u8)
            .find(|&face| self.shulker_can_stay(pos, face))
            .unwrap_or(0);
        self.mobs.push(mob);
        self.dirty = true;
        mob
    }

    pub fn spawn_item_frame(
        &mut self,
        entity_id: i32,
        position: BlockCoord,
        facing: u8,
        item: ItemStack,
    ) -> ItemFrame {
        let frame = ItemFrame {
            entity_id,
            uuid: Uuid::from_u128(0xF000_0000_0000_0000 | u128::from(entity_id as u32)),
            position,
            facing,
            item,
        };
        self.item_frames.push(frame);
        self.dirty = true;
        frame
    }

    pub fn take_item_frame(&mut self, entity_id: i32) -> Option<ItemFrame> {
        let idx = self
            .item_frames
            .iter()
            .position(|frame| frame.entity_id == entity_id)?;
        self.dirty = true;
        Some(self.item_frames.swap_remove(idx))
    }

    pub fn restore_mob(&mut self, mob: Mob) {
        self.mobs.push(mob);
    }

    pub fn restore_item_frame(&mut self, frame: ItemFrame) {
        self.item_frames.push(frame);
    }

    /// Reasigna ids de entidad únicos tras cargar entidades guardadas del disco.
    pub fn reassign_entity_ids(&mut self, mut allocate: impl FnMut() -> i32) {
        for mob in &mut self.mobs {
            mob.entity_id = allocate();
        }
        for frame in &mut self.item_frames {
            let id = allocate();
            frame.entity_id = id;
            frame.uuid = Uuid::from_u128(0xF000_0000_0000_0000 | u128::from(id as u32));
        }
    }

    pub fn item_frame(&self, entity_id: i32) -> Option<ItemFrame> {
        self.item_frames
            .iter()
            .find(|frame| frame.entity_id == entity_id)
            .copied()
    }

    pub fn item_frames(&self) -> &[ItemFrame] {
        &self.item_frames
    }
}

/// El decorador de la dimensión de un mundo, compartido entre conexiones.
pub fn decorator_for(
    data_root: &std::path::Path,
    seed: i64,
    dimension: super::dimensions::Dimension,
) -> Result<std::sync::Arc<super::worldgen::Decorator>, String> {
    let biomes: Vec<String> = match dimension.fixed_possible_biomes() {
        Some(fixed) => fixed.iter().map(|name| (*name).to_owned()).collect(),
        None => super::worldgen::decorator::overworld_biomes(data_root),
    };
    super::worldgen::shared_decorator(
        data_root,
        seed,
        dimension.key(),
        &biomes,
        dimension.min_y(),
        dimension.height(),
        dimension.sea_level(),
    )
}

#[cfg(test)]
mod decoration_tests {
    use super::*;
    use crate::domain::vanilla_chunk::{VanillaChunkGen, WORLD_SEED};

    /// Genera el terreno de 5×5 chunks alrededor de `center`, decora los 3×3 del medio y
    /// devuelve el mundo. `None` si no hay datos del juego.
    fn decorated_world(center: (i32, i32)) -> Option<WorldState> {
        let root = crate::adapters::data_pack::game_data_dir()?;
        let mut generator = VanillaChunkGen::new(&root, WORLD_SEED).ok()?;
        let decorator = decorator_for(&root, WORLD_SEED, super::super::dimensions::Dimension::Overworld).ok()?;
        let mut world = WorldState::default();
        for dx in -2..=2 {
            for dz in -2..=2 {
                let chunk = generator.generate(center.0 + dx, center.1 + dz).ok()?;
                generator.clear_caches();
                world.insert_terrain(center.0 + dx, center.1 + dz, chunk);
            }
        }
        let inner: Vec<(i32, i32)> = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dz| (center.0 + dx, center.1 + dz)))
            .collect();
        assert_eq!(world.decorate_chunks(&decorator, &inner), 9);
        Some(world)
    }

    fn count(world: &WorldState, chunk: (i32, i32), names: &[&str], blocks: &super::super::worldgen::blocks::BlockRegistry) -> usize {
        let mut total = 0;
        for y in MIN_Y..MIN_Y + WORLD_HEIGHT as i32 {
            for z in 0..16 {
                for x in 0..16 {
                    let state = world.terrain_block(BlockCoord::new(chunk.0 * 16 + x, y, chunk.1 * 16 + z));
                    if names.iter().any(|name| blocks.is(state, name)) {
                        total += 1;
                    }
                }
            }
        }
        total
    }

    #[test]
    #[ignore = "genera 25 chunks de vanilla (lento en debug)"]
    fn el_bosque_del_origen_tiene_arboles_pasto_y_menas() {
        let Some(world) = decorated_world((0, 0)) else {
            return;
        };
        let root = crate::adapters::data_pack::game_data_dir().expect("datos");
        let blocks = super::super::worldgen::decorator::block_registry(&root).expect("registro");
        let logs = count(&world, (0, 0), &["minecraft:oak_log", "minecraft:birch_log"], &blocks);
        let ores = count(&world, (0, 0), &["minecraft:coal_ore", "minecraft:iron_ore", "minecraft:deepslate_iron_ore", "minecraft:copper_ore"], &blocks);
        let grass = count(&world, (0, 0), &["minecraft:short_grass"], &blocks);
        assert!(grass > 0, "no hay pasto");
        assert!(logs > 0, "el bosque no tiene troncos");
        assert!(ores > 0, "no hay menas");
        let deepslate = count(&world, (0, 0), &["minecraft:deepslate"], &blocks);
        let bedrock = count(&world, (0, 0), &["minecraft:bedrock"], &blocks);
        assert!(deepslate > 1000, "sin pizarra profunda bajo y = 0");
        assert!(bedrock >= 256, "sin roca madre");
        assert!(world.is_decorated((0, 0)));
    }

    #[test]
    #[ignore = "genera 25 chunks de vanilla dos veces (lento en debug)"]
    fn la_decoracion_es_determinista() {
        let (Some(a), Some(b)) = (decorated_world((3, -2)), decorated_world((3, -2))) else {
            return;
        };
        for chunk in [(3, -2), (2, -3), (4, -1)] {
            assert_eq!(
                a.terrain.get(&chunk).map(|t| &t.block_states),
                b.terrain.get(&chunk).map(|t| &t.block_states),
            );
        }
    }
}
