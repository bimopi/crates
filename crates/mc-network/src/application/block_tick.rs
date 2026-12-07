//! Tic de la simulación de bloques: ticks programados (redstone, fuego, hojas),
//! avisos a vecinos y ticks aleatorios. Anuncia a los clientes lo que cambió, deja
//! en el suelo el botín de lo que se rompió, enciende el TNT y suelta los bloques
//! que se quedaron sin apoyo.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use crate::application::codec::{frame, packet};
use crate::domain::falling_states::is_falling;
use crate::domain::flat_world::BLOCK_STATE_AIR;
use crate::domain::light;
use crate::domain::survival::{self, ITEM_ENTITY_TYPE};
use crate::domain::tnt;
use crate::domain::world_state::EntityFeet;
use crate::domain::{
    falling_entity_uuid, light_dependents, BlockCoord, ClientboundPacket, GroundDrop, ItemStack,
    Uuid, WorldState, FALLING_ENTITY_TYPE,
};
use crate::ports::{BlockBreak, BlockDrops, Broadcaster, JsonEncoder, PlayerRegistry};

/// Un tic de bloques sobre el mundo compartido.
pub fn tick_blocks<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    block_drops: Option<&dyn BlockDrops>,
) {
    tick_blocks_for(world, players, &|_| true, broadcaster, encoder, block_drops);
}

/// Un tic de bloques con solo los jugadores que `here` acepta (los de esta dimensión):
/// los de otra dimensión ni acercan ticks aleatorios ni pisan placas de este mundo.
pub fn tick_blocks_for<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    here: &dyn Fn(i32) -> bool,
    broadcaster: &B,
    encoder: &E,
    block_drops: Option<&dyn BlockDrops>,
) {
    let mut snapshot = players.snapshot();
    snapshot.retain(|player| here(player.entity_id));
    let columns: Vec<(f64, f64)> = snapshot.iter().map(|player| (player.x, player.z)).collect();
    let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
    let mut entities: Vec<EntityFeet> = snapshot
        .iter()
        .map(|player| EntityFeet {
            x: player.x,
            y: player.y,
            z: player.z,
            living: true,
        })
        .collect();
    entities.extend(guard.mobs().iter().map(|mob| EntityFeet {
        x: mob.x,
        y: mob.y,
        z: mob.z,
        living: true,
    }));
    entities.extend(guard.drops().iter().map(|drop| EntityFeet {
        x: drop.x,
        y: drop.y,
        z: drop.z,
        living: false,
    }));

    let started = Instant::now();
    let events = guard.step_blocks(&columns, &entities);
    let elapsed = started.elapsed();
    if elapsed.as_millis() > 40 {
        println!(
            "[bloques] tic lento: {} ms, {} cambios, {} ticks pendientes",
            elapsed.as_millis(),
            events.changed.len(),
            guard.scheduled_tick_count()
        );
    }

    // El último estado de cada casilla, en el orden en que cambió por primera vez.
    let mut order = Vec::new();
    let mut last: HashMap<BlockCoord, i32> = HashMap::new();
    let mut lit = Vec::new();
    for &(position, old, new) in &events.changed {
        if last.insert(position, new).is_none() {
            order.push(position);
        }
        if light::state_light(old) != light::state_light(new) {
            lit.push(position);
        }
    }
    // El anuncio va con el mundo bloqueado, como los fluidos: así un bloque que el
    // jugador ponga después no queda pisado por un estado viejo de este tic.
    for position in &order {
        let state = guard.block_state(*position);
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::BlockUpdate {
                position: *position,
                state,
            },
        );
    }

    // Botín de lo que se rompió (hojas podridas, plantas sin apoyo, bloques que
    // aplasta un pistón...), sin herramienta, como `dropResources`.
    if guard.game_rules().bool("block_drops") {
        for (position, old_state) in events.broken {
            let stacks: Vec<ItemStack> = match block_drops {
                Some(tables) => {
                    let neighbour =
                        |dx: i32, dy: i32, dz: i32| guard.block_state(position.offset((dx, dy, dz)));
                    tables
                        .drops(&BlockBreak {
                            state: old_state,
                            held_item: None,
                            explosion_radius: None,
                            by_entity: false,
                            neighbour: &neighbour,
                        })
                        .unwrap_or_else(|| fallback_drop(old_state))
                }
                None => fallback_drop(old_state),
            };
            for stack in stacks {
                let entity_id = players.allocate_entity_id();
                let drop = GroundDrop::new(
                    entity_id,
                    Uuid::from_u128(0xD000_0000_0000_0000 | u128::from(entity_id as u32)),
                    f64::from(position.x) + 0.5,
                    f64::from(position.y) + 0.5,
                    f64::from(position.z) + 0.5,
                    stack,
                );
                guard.spawn_drop(drop);
                announce_drop(broadcaster, encoder, &drop);
                guard.reveal_drop(entity_id);
            }
        }
    }

    // TNT encendido por el fuego o la redstone.
    if guard.game_rules().bool("tnt_explodes") {
        for (position, fuse) in events.primed {
            let entity_id = players.allocate_entity_id();
            guard.prime(entity_id, position, fuse);
            send(
                broadcaster,
                encoder,
                &tnt::add_entity_packet(entity_id, position),
            );
        }
    }

    // Bloques que caen y se quedaron sin apoyo (arena empujada por un pistón...).
    let mut checked = HashSet::new();
    for position in &order {
        for cell in [*position, position.offset((0, 1, 0))] {
            if !checked.insert(cell) || !is_falling(guard.block_state(cell)) {
                continue;
            }
            let entity_id = players.allocate_entity_id();
            if let Some((id, state, x, y, z)) = guard.check_falling(entity_id, cell) {
                send(
                    broadcaster,
                    encoder,
                    &ClientboundPacket::BlockUpdate {
                        position: cell,
                        state: BLOCK_STATE_AIR,
                    },
                );
                send(
                    broadcaster,
                    encoder,
                    &ClientboundPacket::AddEntity {
                        entity_id: id,
                        uuid: falling_entity_uuid(id),
                        entity_type: FALLING_ENTITY_TYPE,
                        x,
                        y,
                        z,
                        data: state,
                    },
                );
            }
        }
    }

    if lit.is_empty() {
        return;
    }
    let mut seen = HashSet::new();
    let chunks: Vec<(i32, i32)> = lit
        .into_iter()
        .flat_map(light_dependents)
        .filter(|chunk| seen.insert(*chunk))
        .collect();
    guard.prefill_light(&chunks);
    let lights: Vec<_> = chunks
        .into_iter()
        .map(|chunk| (chunk, guard.light_for_chunk(chunk.0, chunk.1)))
        .collect();
    drop(guard);
    for ((x, z), light) in lights {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::LightUpdate { x, z, light },
        );
    }
}

/// Sin tablas de botín: el objeto del propio bloque, si lo tiene.
fn fallback_drop(state: i32) -> Vec<ItemStack> {
    survival::dropped_item(state, None)
        .map(ItemStack::one)
        .into_iter()
        .collect()
}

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
    use std::sync::mpsc::Receiver;
    use std::sync::Mutex as StdMutex;

    use super::*;
    use crate::adapters::players::InMemoryPlayers;
    use crate::domain::block_state;
    use crate::domain::flat_world::BLOCK_STATE_STONE;
    use crate::domain::ServerStatus;

    struct NoEncoder;

    impl JsonEncoder for NoEncoder {
        fn status(&self, _status: &ServerStatus) -> String {
            String::new()
        }

        fn text_component(&self, text: &str) -> String {
            text.to_owned()
        }
    }

    #[derive(Default)]
    struct Count(StdMutex<usize>);

    impl Broadcaster for Count {
        fn register(&self) -> (u64, Receiver<crate::ports::Outgoing>) {
            let (_sender, receiver) = std::sync::mpsc::channel();
            (0, receiver)
        }

        fn unregister(&self, _id: u64) {}

        fn broadcast(&self, _framed: Vec<u8>) {
            *self.0.lock().unwrap() += 1;
        }

        fn broadcast_except(&self, _exclude: u64, _framed: Vec<u8>) {}
    }

    #[test]
    fn a_lever_lights_a_lamp_through_the_world_tick() {
        let world = Mutex::new(WorldState::flat());
        let lamp = BlockCoord::new(0, 64, 0);
        let lever = block_state::with_bool(
            block_state::with(block_state::default_state("lever"), "face", "floor"),
            "powered",
            true,
        );
        {
            let mut guard = world.lock().unwrap();
            guard.set_block_state(lamp, block_state::default_state("redstone_lamp"));
            guard.set_block_state(BlockCoord::new(1, 64, 0), lever);
        }
        let players = InMemoryPlayers::default();
        let broadcaster = Count::default();
        tick_blocks(&world, &players, &broadcaster, &NoEncoder, None);
        let guard = world.lock().unwrap();
        assert_eq!(
            block_state::get_bool(guard.block_state(lamp), "lit"),
            Some(true)
        );
        // Un cambio de bloque y la luz de su chunk.
        assert!(*broadcaster.0.lock().unwrap() >= 2);
    }

    #[test]
    fn rotting_leaves_drop_their_item_without_loot_tables() {
        let world = Mutex::new(WorldState::flat());
        let leaves = BlockCoord::new(2, 70, 2);
        {
            let mut guard = world.lock().unwrap();
            guard.set_block_state(BlockCoord::new(2, 69, 2), BLOCK_STATE_STONE);
            guard.set_block_state(leaves, block_state::default_state("oak_leaves"));
        }
        let players = InMemoryPlayers::default();
        let broadcaster = Count::default();
        // Sin jugadores no hay ticks aleatorios: la hoja solo recalcula su distancia.
        for _ in 0..3 {
            tick_blocks(&world, &players, &broadcaster, &NoEncoder, None);
        }
        let guard = world.lock().unwrap();
        assert_eq!(
            block_state::get_int(guard.block_state(leaves), "distance"),
            Some(7)
        );
    }
}
