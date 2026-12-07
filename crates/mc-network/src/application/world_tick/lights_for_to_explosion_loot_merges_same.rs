
/// Luz de los chunks que dependen de estas celdas, sin repetir. Usa la caché del mundo
/// y la calcula en paralelo (`prefill_light`), en vez de recalcular 9 chunks enteros
/// por cada bloque.
pub(crate) fn lights_for(
    world: &mut WorldState,
    positions: impl Iterator<Item = BlockCoord>,
) -> Vec<((i32, i32), light::ChunkLight)> {
    let mut seen = std::collections::HashSet::new();
    let chunks: Vec<(i32, i32)> = positions
        .flat_map(light_dependents)
        .filter(|chunk| seen.insert(*chunk))
        .collect();
    world.prefill_light(&chunks);
    chunks
        .into_iter()
        .map(|chunk| (chunk, world.light_for_chunk(chunk.0, chunk.1)))
        .collect()
}

/// Anuncia un objeto del suelo a todos: la entidad y la pila que lleva.
fn announce_drop<B: Broadcaster, E: JsonEncoder>(broadcaster: &B, encoder: &E, drop: &GroundDrop) {
    send(
        broadcaster,
        encoder,
        &ClientboundPacket::AddEntity {
            entity_id: drop.entity_id,
            uuid: drop.uuid,
            entity_type: ITEM_ENTITY_TYPE,
            x: drop.x,
            y: drop.y,
            z: drop.z,
            data: 0,
        },
    );
    send(
        broadcaster,
        encoder,
        &ClientboundPacket::SetItemEntity {
            entity_id: drop.entity_id,
            item: drop.stack,
        },
    );
}

/// Manda la luz ya calculada, con el mundo ya libre.
pub(crate) fn send_lights<B: Broadcaster, E: JsonEncoder>(
    broadcaster: &B,
    encoder: &E,
    lights: Vec<((i32, i32), light::ChunkLight)>,
) {
    for ((x, z), light) in lights {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::LightUpdate { x, z, light },
        );
    }
}

/// Paquete que muestra un bloque que cae: el estado del bloque viaja en `data`.
fn falling_add_packet(entity_id: i32, state: i32, x: f64, y: f64, z: f64) -> ClientboundPacket {
    ClientboundPacket::AddEntity {
        entity_id,
        uuid: falling_entity_uuid(entity_id),
        entity_type: FALLING_ENTITY_TYPE,
        x,
        y,
        z,
        data: state,
    }
}

/// Casilla de la explosión de un TNT: su posición redondeada, como en vanilla.
fn blast_centre(body: &PrimedBody) -> BlockCoord {
    BlockCoord::new(
        body.x.floor() as i32,
        (body.y + 0.5).floor() as i32,
        body.z.floor() as i32,
    )
}

/// Aplica a `body` el empuje de una explosión en `centre`, si le alcanza.
fn push_from(body: &mut PrimedBody, centre: (f64, f64, f64)) {
    if let Some((vx, vy, vz)) = tnt::knockback(centre, (body.x, body.y, body.z)) {
        body.vx += vx;
        body.vy += vy;
        body.vz += vz;
    }
}

/// Anuncia a todos los clientes lo que el tick del mundo hizo con los objetos del suelo.
pub fn publish_drop_events<B: Broadcaster, E: JsonEncoder>(
    broadcaster: &B,
    encoder: &E,
    events: &DropEvents,
) {
    for motion in &events.relative {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::MoveEntityPos {
                entity_id: motion.entity_id,
                delta: motion.delta,
                on_ground: motion.on_ground,
            },
        );
    }
    for motion in &events.absolute {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::SyncEntityPosition {
                entity_id: motion.entity_id,
                x: motion.x,
                y: motion.y,
                z: motion.z,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: motion.on_ground,
            },
        );
    }
    for (entity_id, item) in &events.stacks {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::SetItemEntity {
                entity_id: *entity_id,
                item: *item,
            },
        );
    }
    if !events.removed.is_empty() {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::RemoveEntities {
                ids: events.removed.clone(),
            },
        );
    }
}

/// Avanza el reloj un tic y, cada segundo (20 tics), manda la hora a todos.
/// Como vanilla, el cliente calcula el día y la noche a partir de esa hora.
pub fn tick_clock<B: Broadcaster, E: JsonEncoder>(
    world: &Mutex<WorldState>,
    broadcaster: &B,
    encoder: &E,
) {
    let (advanced, time) = {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        // Regla `advance_time`: con ella apagada la hora se queda quieta.
        let advance = guard.game_rules().bool("advance_time");
        if advance {
            guard.advance_time(1);
        }
        (advance, guard.time())
    };
    if advanced && time % 20 == 0 {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::SetTime { total_ticks: time },
        );
    }
}

/// Los tres eventos de juego que anuncian un clima: empezar o parar la lluvia,
/// su nivel (1.0 si llueve) y el nivel de tormenta (1.0 solo con rayos).
pub fn weather_packets(weather: i32) -> [ClientboundPacket; 3] {
    let raining = weather != weather::CLEAR;
    let storm = weather == weather::THUNDER;
    [
        ClientboundPacket::GameEvent {
            event: if raining { 1 } else { 2 },
            param: 0.0,
        },
        ClientboundPacket::GameEvent {
            event: 7,
            param: if raining { 1.0 } else { 0.0 },
        },
        ClientboundPacket::GameEvent {
            event: 8,
            param: if storm { 1.0 } else { 0.0 },
        },
    ]
}

/// Avanza el temporizador del clima un tic y, si cambia solo, lo anuncia a todos.
pub fn tick_weather<B: Broadcaster, E: JsonEncoder>(
    world: &Mutex<WorldState>,
    broadcaster: &B,
    encoder: &E,
) {
    let changed = {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        // Regla `advance_weather`: el clima no cambia solo.
        if !guard.game_rules().bool("advance_weather") {
            return;
        }
        guard.tick_weather()
    };
    if let Some(weather) = changed {
        for packet in weather_packets(weather) {
            send(broadcaster, encoder, &packet);
        }
    }
}

/// Avanza un tic las criaturas: aparecen, se van o andan, y se anuncia a todos.
pub fn tick_mobs<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
) {
    // Las criaturas ya pelean, disparan y mueren: el tic vive en `combat_tick`.
    crate::application::combat_tick::tick(world, players, broadcaster, encoder, Default::default());
}

/// Tope de una pila al juntar el botín de una explosión (`ItemEntity.merge(..., 16)`).
const EXPLOSION_MERGE_LIMIT: i32 = 16;

/// `ServerExplosion.addOrAppendStack`: el botín igual se junta en la primera pila
/// hasta 16, así una explosión grande no llena el suelo de entidades sueltas.
fn merge_explosion_loot(
    loot: &mut Vec<(BlockCoord, ItemStack)>,
    cell: BlockCoord,
    mut stack: ItemStack,
) {
    for (_, existing) in loot.iter_mut() {
        let limit = EXPLOSION_MERGE_LIMIT.min(existing.max_stack_size());
        if existing.same_item_components(stack) && existing.count < limit {
            let moved = (limit - existing.count).min(stack.count);
            existing.count += moved;
            stack.count -= moved;
            if stack.count <= 0 {
                return;
            }
        }
    }
    loot.push((cell, stack));
}

fn send<B: Broadcaster, E: JsonEncoder>(
    broadcaster: &B,
    encoder: &E,
    packet_value: &ClientboundPacket,
) {
    if let Ok(payload) = packet::encode_clientbound(packet_value, encoder) {
        broadcaster.broadcast(frame::encode(&payload));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Receiver;

    use super::*;
    use crate::adapters::players::InMemoryPlayers;
    use crate::domain::flat_world::BLOCK_STATE_STONE;
    use crate::domain::fluid;
    use crate::ports::{Broadcaster, JsonEncoder};

    struct UnusedEncoder;

    impl JsonEncoder for UnusedEncoder {
        fn status(&self, _status: &crate::domain::ServerStatus) -> String {
            String::new()
        }

        fn text_component(&self, text: &str) -> String {
            text.to_owned()
        }
    }

    struct LockProbe<'a> {
        world: &'a Mutex<WorldState>,
        held: &'a AtomicBool,
    }

    impl Broadcaster for LockProbe<'_> {
        fn register(&self) -> (u64, Receiver<crate::ports::Outgoing>) {
            let (_sender, receiver) = std::sync::mpsc::channel();
            (0, receiver)
        }

        fn unregister(&self, _id: u64) {}

        fn broadcast(&self, _framed: Vec<u8>) {
            if self.world.try_lock().is_err() {
                self.held.store(true, Ordering::Relaxed);
            }
        }

        fn broadcast_except(&self, _exclude: u64, _framed: Vec<u8>) {}
    }

    #[test]
    fn fluid_updates_are_sent_while_the_world_stays_locked() {
        let world = Mutex::new(WorldState::flat());
        {
            let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
            guard.set_block_state(BlockCoord::new(0, 79, 0), BLOCK_STATE_STONE);
            guard.set_block_state(BlockCoord::new(0, 80, 0), fluid::WATER);
        }
        let held = AtomicBool::new(false);
        tick_fluids(
            &world,
            &LockProbe {
                world: &world,
                held: &held,
            },
            &UnusedEncoder,
        );
        assert!(held.load(Ordering::Relaxed));
    }

    #[test]
    fn neighbor_updates_spawn_and_announce_the_matching_drop() {
        let world = Mutex::new(WorldState::flat());
        let torch = BlockCoord::new(4, 80, 4);
        world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_block_state(torch, 4926);
        let players = InMemoryPlayers::default();
        let held = AtomicBool::new(false);

        tick_neighbor_updates(
            &world,
            &players,
            &LockProbe {
                world: &world,
                held: &held,
            },
            &UnusedEncoder,
        );

        assert!(held.load(Ordering::Relaxed));
        let guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(guard.block_state(torch), BLOCK_STATE_AIR);
        assert_eq!(guard.drops().len(), 1);
        assert_eq!(guard.drops()[0].stack, ItemStack::one(395));
    }

    #[test]
    fn the_weather_packets_match_the_rain_and_thunder_levels() {
        assert_eq!(
            weather_packets(weather::CLEAR),
            [
                ClientboundPacket::GameEvent {
                    event: 2,
                    param: 0.0
                },
                ClientboundPacket::GameEvent {
                    event: 7,
                    param: 0.0
                },
                ClientboundPacket::GameEvent {
                    event: 8,
                    param: 0.0
                },
            ]
        );
        assert_eq!(
            weather_packets(weather::RAIN),
            [
                ClientboundPacket::GameEvent {
                    event: 1,
                    param: 0.0
                },
                ClientboundPacket::GameEvent {
                    event: 7,
                    param: 1.0
                },
                ClientboundPacket::GameEvent {
                    event: 8,
                    param: 0.0
                },
            ]
        );
        assert_eq!(
            weather_packets(weather::THUNDER),
            [
                ClientboundPacket::GameEvent {
                    event: 1,
                    param: 0.0
                },
                ClientboundPacket::GameEvent {
                    event: 7,
                    param: 1.0
                },
                ClientboundPacket::GameEvent {
                    event: 8,
                    param: 1.0
                },
            ]
        );
    }

    #[test]
    fn explosion_loot_merges_same_items_up_to_sixteen() {
        let mut loot = Vec::new();
        let a = BlockCoord::new(0, 0, 0);
        let b = BlockCoord::new(1, 0, 0);
        for _ in 0..20 {
            merge_explosion_loot(&mut loot, a, ItemStack::one(35));
        }
        merge_explosion_loot(&mut loot, b, ItemStack::one(55));
        let counts: Vec<(i32, i32)> = loot.iter().map(|(_, s)| (s.item_id, s.count)).collect();
        assert_eq!(counts, vec![(35, 16), (35, 4), (55, 1)]);
    }
}
