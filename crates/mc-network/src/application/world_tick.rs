use std::sync::{Mutex, PoisonError};

use crate::application::codec::{frame, packet};
use crate::domain::flat_world::BLOCK_STATE_AIR;
use crate::domain::light;
use crate::domain::redstone;
use crate::domain::survival::ITEM_ENTITY_TYPE;
use crate::domain::tnt::{self, PrimedBody};
use crate::domain::weather;
use crate::domain::{
    falling_entity_uuid, light_dependents, BlockCoord, ClientboundPacket, DropEvents, GroundDrop,
    ItemStack, Uuid, WorldState, FALLING_ENTITY_TYPE,
};
use crate::ports::{
    BlockBreak, BlockDrops, Broadcaster, JsonEncoder, PlayerDamage, PlayerRegistry,
};

/// Avanza un tic los TNT encendidos: caen y se mueven, y los que acaban su mecha
/// explotan donde están. Las explosiones empujan a los demás TNT y encienden los
/// TNT de la esfera.
pub fn step_primed<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
) {
    step_primed_with_drops(world, players, broadcaster, encoder, None);
}

/// Como `step_primed`, y los bloques destruidos sueltan su botín de explosión.
pub fn step_primed_with_drops<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    block_drops: Option<&dyn BlockDrops>,
) {
    step_primed_for(world, players, &|_| true, broadcaster, encoder, block_drops);
}

/// Como `step_primed_with_drops`, filtrando a los jugadores de esta dimensión (`here`)
/// para que una explosión del overworld no dañe a quien está en el Nether o el End.
pub fn step_primed_for<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    here: &dyn Fn(i32) -> bool,
    broadcaster: &B,
    encoder: &E,
    block_drops: Option<&dyn BlockDrops>,
) {
    let mut players_nearby = players.snapshot();
    players_nearby.retain(|player| here(player.entity_id));
    let mut player_damage = Vec::new();
    let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
    let tnt_explodes = guard.game_rules().bool("tnt_explodes");
    let drop_decay = guard.game_rules().bool("tnt_explosion_drop_decay");
    let block_drops_enabled = guard.game_rules().bool("block_drops");
    let mut moved = Vec::new();
    let mut detonating = Vec::new();
    for index in 0..guard.primed().len() {
        let mut primed = guard.primed()[index];
        let cell = BlockCoord::new(
            primed.body.x.floor() as i32,
            primed.body.y.floor() as i32,
            primed.body.z.floor() as i32,
        );
        // La mecha no corre lejos de los jugadores.
        if !guard.is_simulated(cell) {
            guard.primed_mut()[index] = primed;
            continue;
        }
        primed.fuse -= 1;
        if primed.fuse <= 0 {
            detonating.push(primed);
        } else {
            let before = primed.body;
            tnt::step(&mut primed.body, |cell| {
                crate::domain::heightmap::blocks_motion(guard.block_state(cell))
            });
            if (before.x, before.y, before.z) != (primed.body.x, primed.body.y, primed.body.z) {
                moved.push((primed.entity_id, primed.body));
            }
        }
        guard.primed_mut()[index] = primed;
    }

    let mut updates = Vec::new();
    let mut added = Vec::new();
    let mut loot: Vec<(BlockCoord, ItemStack)> = Vec::new();
    for primed in &detonating {
        guard
            .primed_mut()
            .retain(|other| other.entity_id != primed.entity_id);
        if !tnt_explodes {
            continue;
        }
        let centre = blast_centre(&primed.body);
        let at = (primed.body.x, primed.body.y + 0.5, primed.body.z);
        for player in &players_nearby {
            let position = player.position();
            if tnt::blast_damage(at, position, 1.0) <= 0.0 {
                continue;
            }
            let exposure = guard.explosion_exposure(at, position);
            let amount = tnt::blast_damage(at, position, exposure);
            if amount > 0.0 {
                player_damage.push((
                    player.entity_id,
                    PlayerDamage::new(amount, format!("{} murió en una explosión", player.name))
                        .with_kind(crate::domain::combat::damage::DamageKind::Explosion),
                ));
            }
        }
        for other in guard.primed_mut().iter_mut() {
            push_from(&mut other.body, at);
        }
        for cell in tnt::explosion_cells(centre) {
            let state = guard.block_state(cell);
            if tnt::is_tnt(state) {
                if guard.set_block_state(cell, BLOCK_STATE_AIR) {
                    let entity_id = players.allocate_entity_id();
                    let fuse = tnt::chain_fuse(guard.block_random());
                    guard.prime(entity_id, cell, fuse);
                    if let Some(chained) = guard.primed_mut().last_mut() {
                        push_from(&mut chained.body, at);
                    }
                    added.push((entity_id, cell));
                    updates.push((cell, BLOCK_STATE_AIR));
                }
            } else if tnt::destructible(state) && guard.set_block_state(cell, BLOCK_STATE_AIR) {
                updates.push((cell, BLOCK_STATE_AIR));
                if block_drops_enabled {
                    if let Some(tables) = block_drops {
                        let neighbour =
                            |dx: i32, dy: i32, dz: i32| guard.block_state(cell.offset((dx, dy, dz)));
                        let stacks = tables.drops(&BlockBreak {
                            state,
                            held_item: None,
                            explosion_radius: drop_decay.then_some(tnt::RADIUS as f32),
                            by_entity: false,
                            neighbour: &neighbour,
                        });
                        for stack in stacks.into_iter().flatten() {
                            merge_explosion_loot(&mut loot, cell, stack);
                        }
                    }
                }
            }
        }
    }
    let origins: Vec<BlockCoord> = updates.iter().map(|(position, _)| *position).collect();
    let changes: Vec<redstone::Change> = origins
        .iter()
        .flat_map(|cell| guard.wire_changes(*cell))
        .collect();
    for change in changes {
        if guard.set_block_state(change.position, change.state) {
            updates.push((change.position, change.state));
        }
    }
    let mut spawned = Vec::with_capacity(loot.len());
    for (cell, stack) in loot {
        let entity_id = players.allocate_entity_id();
        let drop = GroundDrop::new(
            entity_id,
            Uuid::from_u128(0xD000_0000_0000_0000 | u128::from(entity_id as u32)),
            f64::from(cell.x) + 0.5,
            f64::from(cell.y) + 0.5,
            f64::from(cell.z) + 0.5,
            stack,
        );
        guard.spawn_drop(drop);
        spawned.push(drop);
    }
    drop(guard);

    for drop in &spawned {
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
    if !spawned.is_empty() {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        for drop in &spawned {
            guard.reveal_drop(drop.entity_id);
        }
    }

    for (entity_id, damage) in player_damage {
        players.enqueue_damage(entity_id, damage);
    }

    for (entity_id, body) in moved {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::SyncEntityPosition {
                entity_id,
                x: body.x,
                y: body.y,
                z: body.z,
                yaw: 0.0,
                pitch: 0.0,
                on_ground: body.on_ground,
            },
        );
    }
    for (position, state) in &updates {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::BlockUpdate {
                position: *position,
                state: *state,
            },
        );
    }
    // Un aviso de luz por cada chunk cuya luz depende de lo destruido, sin repetir.
    if !updates.is_empty() {
        let lights = {
            let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
            lights_for(&mut guard, updates.iter().map(|(position, _)| *position))
        };
        send_lights(broadcaster, encoder, lights);
    }
    if !detonating.is_empty() {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::RemoveEntities {
                ids: detonating.iter().map(|primed| primed.entity_id).collect(),
            },
        );
    }
    for (entity_id, position) in added {
        send(
            broadcaster,
            encoder,
            &tnt::add_entity_packet(entity_id, position),
        );
    }
}

/// Avanza un tic los bloques que caen (arena, grava, yunque...) y anuncia lo que
/// hicieron: los que empiezan, los que se mueven, los que aterrizan colocándose y
/// los que se retiran. Después revisa las casillas encadenadas por si cae otra.
pub fn tick_falling<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
) {
    let events = {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        guard.step_falling(1)
    };
    for (entity_id, state, x, y, z) in &events.added {
        send(
            broadcaster,
            encoder,
            &falling_add_packet(*entity_id, *state, *x, *y, *z),
        );
    }
    if !events.moved.is_empty() {
        let guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        for (entity_id, y) in &events.moved {
            if let Some(block) = guard
                .falling()
                .iter()
                .find(|block| block.entity_id == *entity_id)
            {
                send(
                    broadcaster,
                    encoder,
                    &ClientboundPacket::SyncEntityPosition {
                        entity_id: *entity_id,
                        x: block.body.x,
                        y: *y,
                        z: block.body.z,
                        yaw: 0.0,
                        pitch: 0.0,
                        on_ground: false,
                    },
                );
            }
        }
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
    // El objeto reutiliza el id del bloque que cae: se anuncia después de retirarlo.
    for drop in &events.dropped {
        announce_drop(broadcaster, encoder, drop);
    }
    if !events.dropped.is_empty() {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        for drop in &events.dropped {
            guard.reveal_drop(drop.entity_id);
        }
    }
    for (position, state) in &events.placed {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::BlockUpdate {
                position: *position,
                state: *state,
            },
        );
    }
    if !events.placed.is_empty() {
        let lights = {
            let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
            lights_for(&mut guard, events.placed.iter().map(|(position, _)| *position))
        };
        send_lights(broadcaster, encoder, lights);
    }
    let mut chained = Vec::new();
    if !events.pending.is_empty() {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        for cell in &events.pending {
            let entity_id = players.allocate_entity_id();
            if let Some(added) = guard.check_falling(entity_id, *cell) {
                chained.push(added);
            }
        }
    }
    for (entity_id, state, x, y, z) in chained {
        send(
            broadcaster,
            encoder,
            &falling_add_packet(entity_id, state, x, y, z),
        );
    }
}

/// Avanza un tic el flujo de los fluidos y anuncia cada bloque que cambió.
///
/// El anuncio se hace con el mundo todavía bloqueado. Si se soltara el cerrojo
/// antes de enviar, el jugador puede colocar un bloque, avisar al cliente y,
/// después, recibir el estado de fluido que este tic ya había decidido: el
/// bloque nuevo desaparece y lo sustituye agua, lava o el sólido de la reacción.
pub fn tick_fluids<B: Broadcaster, E: JsonEncoder>(
    world: &Mutex<WorldState>,
    broadcaster: &B,
    encoder: &E,
) {
    let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
    let changes = guard.step_fluids();
    let mut light_positions = Vec::new();
    for (position, state) in changes {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::BlockUpdate { position, state },
        );
        light_positions.push(position);
    }
    if light_positions.is_empty() {
        return;
    }
    let lights = lights_for(&mut guard, light_positions.into_iter());
    drop(guard);
    send_lights(broadcaster, encoder, lights);
}

/// Revisa los bloques que perdieron soporte, anuncia las roturas en cadena y deja
/// visibles en el suelo los objetos que producen.
pub fn tick_neighbor_updates<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
) {
    tick_neighbor_updates_with_drops(world, players, broadcaster, encoder, None);
}

/// Como `tick_neighbor_updates`, y lo que cae sale de la tabla de botín del bloque
/// (sin herramienta ni entidad, como cuando vanilla rompe un bloque sin soporte).
pub fn tick_neighbor_updates_with_drops<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    block_drops: Option<&dyn BlockDrops>,
) {
    let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
    let updates = guard.step_neighbor_updates();
    let mut light_positions = Vec::new();
    for update in updates {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::BlockUpdate {
                position: update.position,
                state: BLOCK_STATE_AIR,
            },
        );
        light_positions.push(update.position);
        if !guard.game_rules().bool("block_drops") {
            continue;
        }
        let stacks: Vec<ItemStack> = match block_drops {
            Some(tables) => {
                let at = update.position;
                let neighbour =
                    |dx: i32, dy: i32, dz: i32| guard.block_state(at.offset((dx, dy, dz)));
                tables
                    .drops(&BlockBreak {
                        state: update.old_state,
                        held_item: None,
                        explosion_radius: None,
                        by_entity: false,
                        neighbour: &neighbour,
                    })
                    .unwrap_or_else(|| update.drop_item.map(ItemStack::one).into_iter().collect())
            }
            None => update.drop_item.map(ItemStack::one).into_iter().collect(),
        };
        for stack in stacks {
            let entity_id = players.allocate_entity_id();
            let drop = GroundDrop::new(
                entity_id,
                Uuid::from_u128(0xD000_0000_0000_0000 | u128::from(entity_id as u32)),
                f64::from(update.position.x) + 0.5,
                f64::from(update.position.y) + 0.5,
                f64::from(update.position.z) + 0.5,
                stack,
            );
            guard.spawn_drop(drop);
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::AddEntity {
                    entity_id,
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
                    entity_id,
                    item: drop.stack,
                },
            );
            guard.reveal_drop(entity_id);
        }
    }

    if light_positions.is_empty() {
        return;
    }
    let lights = lights_for(&mut guard, light_positions.into_iter());
    drop(guard);
    send_lights(broadcaster, encoder, lights);
}
include!("world_tick/lights_for_to_explosion_loot_merges_same.rs");
