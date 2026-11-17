//! Tic de las entidades de bloque: hornos, tolvas, soportes de pociones y
//! composteros. También vacía las que se quedaron sin bloque (una explosión, un
//! pistón...): su contenido cae al suelo, como `Containers.dropContents`.
//!
//! Nunca se tienen a la vez el candado del mundo y el de las entidades: primero se
//! leen los bloques, luego se tocan las entidades y al final se escribe el mundo.

use std::sync::{Mutex, PoisonError};

use super::codec::{frame, packet};
use super::gameplay::Gameplay;
use crate::domain::containers::block_entities::ContainerBlock;
use crate::domain::containers::{block_entities, brewing};
use crate::domain::survival::ITEM_ENTITY_TYPE;
use crate::domain::{BlockCoord, ClientboundPacket, GroundDrop, ItemStack, Uuid, WorldState};
use crate::ports::{Broadcaster, JsonEncoder, PlayerRegistry};

fn send<B: Broadcaster, E: JsonEncoder>(broadcaster: &B, encoder: &E, packet_value: &ClientboundPacket) {
    if let Ok(payload) = packet::encode_clientbound(packet_value, encoder) {
        broadcaster.broadcast(frame::encode(&payload));
    }
}

/// Suelta pilas en el centro de `position` y las anuncia.
pub fn drop_stacks<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    position: BlockCoord,
    stacks: &[ItemStack],
) {
    for stack in stacks.iter().filter(|stack| !stack.is_empty()) {
        let entity_id = players.allocate_entity_id();
        let drop = GroundDrop::new(
            entity_id,
            Uuid::from_u128(0xD000_0000_0000_0000 | u128::from(entity_id as u32)),
            f64::from(position.x) + 0.5,
            f64::from(position.y) + 0.5,
            f64::from(position.z) + 0.5,
            *stack,
        );
        world.lock().unwrap_or_else(PoisonError::into_inner).spawn_drop(drop);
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
        world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reveal_drop(entity_id);
    }
}

/// Un tic de todas las entidades de bloque.
pub fn tick<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    gameplay: &Gameplay,
    players: &P,
    broadcaster: &B,
    encoder: &E,
) {
    let entries: Vec<(BlockCoord, ContainerBlock)> = {
        let entities = gameplay
            .block_entities
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entities
            .positions()
            .into_iter()
            .filter_map(|position| entities.get(position).map(|entity| (position, entity.kind)))
            .collect()
    };
    let states: Vec<i32> = {
        let world = world.lock().unwrap_or_else(PoisonError::into_inner);
        entries.iter().map(|(position, _)| world.block_state(*position)).collect()
    };
    let mut block_changes: Vec<(BlockCoord, i32)> = Vec::new();
    let mut orphans: Vec<(BlockCoord, Vec<ItemStack>)> = Vec::new();
    {
        let mut entities = gameplay
            .block_entities
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for ((position, kind), state) in entries.iter().zip(states.iter()) {
            let name = gameplay.blocks.block_name(*state).unwrap_or("");
            if !gameplay.blocks.is_empty() && ContainerBlock::for_block(name) != Some(*kind) {
                // El bloque ya no está (explosión, pistón...): el contenido cae. Romperlo
                // a mano lo gestiona la sesión antes, y la caja de shulker se lo lleva.
                if let Some(entity) = entities.remove(*position) {
                    orphans.push((*position, entity.items));
                }
                continue;
            }
            match kind {
                ContainerBlock::Furnace(cooking) => {
                    let Some(entity) = entities.get_mut(*position) else {
                        continue;
                    };
                    let tick = block_entities::tick_furnace(entity, *cooking, &gameplay.recipes);
                    if let Some(lit) = tick.lit_changed {
                        if let Some(lit_state) =
                            gameplay.blocks.with_property(*state, "lit", if lit { "true" } else { "false" })
                        {
                            block_changes.push((*position, lit_state));
                        }
                    }
                }
                ContainerBlock::Hopper => {
                    let facing = gameplay.blocks.property(*state, "facing").unwrap_or("down");
                    let enabled = gameplay.blocks.property(*state, "enabled") != Some("false");
                    entities.tick_hopper(*position, facing, enabled);
                }
                ContainerBlock::Brewing => {
                    let Some(entity) = entities.get_mut(*position) else {
                        continue;
                    };
                    if brewing::tick(entity, &gameplay.recipes) {
                        let mut next = *state;
                        for (bottle, stack) in entity.items.iter().take(3).enumerate() {
                            let has = !stack.is_empty();
                            let name = format!("has_bottle_{bottle}");
                            if let Some(changed) =
                                gameplay.blocks.with_property(next, &name, if has { "true" } else { "false" })
                            {
                                next = changed;
                            }
                        }
                        if next != *state {
                            block_changes.push((*position, next));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    // Composteros que terminan: nivel 7 → 8 a los 20 tics.
    let ready: Vec<BlockCoord> = {
        let mut composting = gameplay.composting.lock().unwrap_or_else(PoisonError::into_inner);
        composting.iter_mut().for_each(|(_, ticks)| *ticks -= 1);
        let ready = composting
            .iter()
            .filter(|(_, ticks)| *ticks <= 0)
            .map(|(position, _)| *position)
            .collect();
        composting.retain(|(_, ticks)| *ticks > 0);
        ready
    };
    for position in ready {
        let state = world.lock().unwrap_or_else(PoisonError::into_inner).block_state(position);
        if gameplay.blocks.block_name(state) == Some("composter") && gameplay.blocks.property(state, "level") == Some("7") {
            if let Some(full) = gameplay.blocks.with_property(state, "level", "8") {
                block_changes.push((position, full));
            }
        }
    }
    for (position, state) in block_changes {
        let changed = world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_block_state(position, state);
        if changed {
            send(broadcaster, encoder, &ClientboundPacket::BlockUpdate { position, state });
        }
    }
    for (position, items) in orphans {
        drop_stacks(world, players, broadcaster, encoder, position, &items);
    }
}
