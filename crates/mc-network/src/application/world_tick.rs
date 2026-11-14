use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use crate::application::codec::{frame, packet};
use crate::domain::flat_world::BLOCK_STATE_AIR;
use crate::domain::redstone;
use crate::domain::tnt;
use crate::domain::{ClientboundPacket, DropEvents, WorldState};
use crate::ports::{Broadcaster, JsonEncoder, PlayerRegistry};

/// Hace explotar el TNT cuya mecha ha terminado: quita los bloques de la esfera,
/// enciende el TNT que encuentra y avisa a los clientes.
pub fn detonate<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    now: Instant,
) {
    let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
    let detonations = guard.take_detonations(now);
    if detonations.is_empty() {
        return;
    }
    let mut updates = Vec::new();
    let mut destroyed = Vec::new();
    let mut chained = Vec::new();
    for primed in &detonations {
        for cell in tnt::explosion_cells(primed.position) {
            let state = guard.block_state(cell);
            if tnt::is_tnt(state) && cell != primed.position {
                if guard.set_block_state(cell, BLOCK_STATE_AIR) {
                    let entity_id = players.allocate_entity_id();
                    guard.prime(entity_id, cell, tnt::CHAIN_FUSE, now);
                    chained.push((entity_id, cell));
                    destroyed.push(cell);
                    updates.push((cell, BLOCK_STATE_AIR));
                }
            } else if tnt::destructible(state) && guard.set_block_state(cell, BLOCK_STATE_AIR) {
                destroyed.push(cell);
                updates.push((cell, BLOCK_STATE_AIR));
            }
        }
    }
    let changes: Vec<redstone::Change> = destroyed
        .iter()
        .flat_map(|cell| redstone::refresh(*cell, |near| guard.block_state(near)))
        .collect();
    for change in changes {
        if guard.set_block_state(change.position, change.state) {
            updates.push((change.position, change.state));
        }
    }
    drop(guard);

    for (position, state) in updates {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::BlockUpdate { position, state },
        );
    }
    send(
        broadcaster,
        encoder,
        &ClientboundPacket::RemoveEntities {
            ids: detonations.iter().map(|primed| primed.entity_id).collect(),
        },
    );
    for (entity_id, position) in chained {
        send(
            broadcaster,
            encoder,
            &tnt::add_entity_packet(entity_id, position),
        );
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
    let time = {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        guard.advance_time(1);
        guard.time()
    };
    if time % 20 == 0 {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::SetTime { total_ticks: time },
        );
    }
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
