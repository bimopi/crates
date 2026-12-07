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
use crate::domain::dimensions::Dimension;
use crate::domain::survival::ITEM_ENTITY_TYPE;
use crate::domain::{BlockCoord, ClientboundPacket, GroundDrop, ItemStack, Uuid, WorldState};
use crate::ports::{Broadcaster, JsonEncoder, PlayerRegistry};

fn send<B: Broadcaster, E: JsonEncoder>(
    broadcaster: &B,
    encoder: &E,
    packet_value: &ClientboundPacket,
) {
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
        world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .spawn_drop(drop);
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

/// Un tic de las entidades de bloque de `dimension`. El mundo que se pasa es el de
/// esa dimensión: si el bloque ya no está, el contenido cae ahí y no en otro mundo.
pub fn tick<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    dimension: Dimension,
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
            .positions_in(dimension)
            .into_iter()
            .filter_map(|position| {
                entities
                    .get(dimension, position)
                    .map(|entity| (position, entity.kind))
            })
            .collect()
    };
    // Solo los chunks en memoria: uno descargado lee aire, y eso borraría el contenido.
    let states: Vec<Option<i32>> = {
        let world = world.lock().unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .map(|(position, _)| {
                world
                    .is_terrain_loaded(*position)
                    .then(|| world.block_state(*position))
            })
            .collect()
    };
    let mut block_changes: Vec<(BlockCoord, i32)> = Vec::new();
    let mut orphans: Vec<(BlockCoord, Vec<ItemStack>)> = Vec::new();
    let mut orphan_xp: Vec<(BlockCoord, i32)> = Vec::new();
    {
        let mut entities = gameplay
            .block_entities
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for ((position, kind), state) in entries.iter().zip(states.iter()) {
            let Some(state) = state else { continue };
            let name = gameplay.blocks.block_name(*state).unwrap_or("");
            if !gameplay.blocks.is_empty() && ContainerBlock::for_block(name) != Some(*kind) {
                // El bloque ya no está (explosión, pistón...): el contenido cae y el horno
                // suelta la experiencia acumulada (`AbstractFurnaceBlockEntity.preRemoveSideEffects`).
                if let Some(entity) = entities.remove(dimension, *position) {
                    if entity.furnace.stored_xp > 0.0 {
                        let points = crate::domain::containers::experience::furnace_experience(
                            1,
                            entity.furnace.stored_xp,
                            0.5,
                        );
                        if points > 0 {
                            orphan_xp.push((*position, points));
                        }
                    }
                    orphans.push((*position, entity.items));
                }
                continue;
            }
            match kind {
                ContainerBlock::Furnace(cooking) => {
                    let Some(entity) = entities.get_mut(dimension, *position) else {
                        continue;
                    };
                    let tick = block_entities::tick_furnace(entity, *cooking, &gameplay.recipes);
                    if let Some(lit) = tick.lit_changed {
                        if let Some(lit_state) = gameplay.blocks.with_property(
                            *state,
                            "lit",
                            if lit { "true" } else { "false" },
                        ) {
                            block_changes.push((*position, lit_state));
                        }
                    }
                }
                ContainerBlock::Hopper => {
                    let facing = gameplay.blocks.property(*state, "facing").unwrap_or("down");
                    let enabled = gameplay.blocks.property(*state, "enabled") != Some("false");
                    entities.tick_hopper(dimension, *position, facing, enabled);
                }
                ContainerBlock::Brewing => {
                    let Some(entity) = entities.get_mut(dimension, *position) else {
                        continue;
                    };
                    let tick = brewing::tick_with_drops(entity, &gameplay.recipes);
                    if let Some(dropped) = tick.dropped {
                        orphans.push((*position, vec![dropped]));
                    }
                    if tick.changed {
                        let mut next = *state;
                        for (bottle, stack) in entity.items.iter().take(3).enumerate() {
                            let has = !stack.is_empty();
                            let name = format!("has_bottle_{bottle}");
                            if let Some(changed) = gameplay.blocks.with_property(
                                next,
                                &name,
                                if has { "true" } else { "false" },
                            ) {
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
    // Composteros de esta dimensión que terminan: nivel 7 → 8 a los 20 tics.
    // Los de otra dimensión no avanzan en este tic.
    let ready: Vec<BlockCoord> = {
        let mut composting = gameplay
            .composting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut ready = Vec::new();
        composting.retain_mut(|(stored, position, ticks)| {
            if *stored != dimension {
                return true;
            }
            *ticks -= 1;
            if *ticks <= 0 {
                ready.push(*position);
                false
            } else {
                true
            }
        });
        ready
    };
    for position in ready {
        let state = world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .block_state(position);
        if gameplay.blocks.block_name(state) == Some("composter")
            && gameplay.blocks.property(state, "level") == Some("7")
        {
            if let Some(full) = gameplay.blocks.with_property(state, "level", "8") {
                block_changes.push((position, full));
            }
        }
    }
    let mut light_positions = Vec::new();
    for (position, state) in block_changes {
        let changed = world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .set_block_state(position, state);
        if changed {
            light_positions.push(position);
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::BlockUpdate { position, state },
            );
        }
    }
    if !light_positions.is_empty() {
        let lights = {
            let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
            super::world_tick::lights_for(&mut guard, light_positions.into_iter())
        };
        super::world_tick::send_lights(broadcaster, encoder, lights);
    }
    for (position, points) in orphan_xp {
        let at = (
            f64::from(position.x) + 0.5,
            f64::from(position.y) + 0.5,
            f64::from(position.z) + 0.5,
        );
        let orbs = world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .award_experience(at, points, || players.allocate_entity_id());
        for orb in orbs {
            send(
                broadcaster,
                encoder,
                &ClientboundPacket::Combat(
                    crate::domain::combat::packets::CombatPacket::Spawn {
                        entity_id: orb.entity_id,
                        uuid: Uuid::from_u128(
                            0xE000_0000_0000_0000 | u128::from(orb.entity_id as u32),
                        ),
                        entity_type: crate::domain::experience::ORB_ENTITY_TYPE,
                        position: (orb.x, orb.y, orb.z),
                        velocity: (orb.vx, orb.vy, orb.vz),
                        yaw: 0.0,
                        pitch: 0.0,
                        data: orb.value,
                    },
                ),
            );
        }
    }
    for (position, items) in orphans {
        drop_stacks(world, players, broadcaster, encoder, position, &items);
    }
    dispense(world, dimension, gameplay, players, broadcaster, encoder);
}

/// Dispensadores y soltadores que la redstone hizo disparar (fase 2): sacan una
/// unidad de una casilla al azar con objeto y la sueltan delante, como
/// `DefaultDispenseItemBehavior`. Simplificación: el dispensador no usa los
/// comportamientos especiales (flechas, cubos, fuegos...) y el soltador no mete el
/// objeto en el contenedor de delante; los dos lo dejan en el suelo.
fn dispense<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    dimension: Dimension,
    gameplay: &Gameplay,
    players: &P,
    broadcaster: &B,
    encoder: &E,
) {
    let fired = world
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take_dispensed();
    for position in fired {
        let state = world
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .block_state(position);
        let facing = gameplay
            .blocks
            .property(state, "facing")
            .unwrap_or("north")
            .to_owned();
        let stack = {
            let mut entities = gameplay
                .block_entities
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(entity) = entities.get_mut(dimension, position) else {
                continue;
            };
            if !matches!(
                entity.kind,
                ContainerBlock::Dispenser | ContainerBlock::Dropper
            ) {
                continue;
            }
            let full: Vec<usize> = (0..entity.items.len())
                .filter(|&slot| !entity.items[slot].is_empty())
                .collect();
            if full.is_empty() {
                continue;
            }
            let slot = full[dispense_roll(position, full.len())];
            let one = entity.items[slot].with_count(1);
            entity.items[slot] = entity.items[slot].shrink(1);
            entities.mark_dirty();
            one
        };
        let front = position.offset(block_entities::facing_offset(&facing));
        drop_stacks(world, players, broadcaster, encoder, front, &[stack]);
    }
}

/// `getRandomSlot`: una casilla al azar entre las que tienen objeto.
fn dispense_roll(position: BlockCoord, count: usize) -> usize {
    use std::sync::atomic::{AtomicU64, Ordering};
    static STATE: AtomicU64 = AtomicU64::new(0x2545_F491_4F6C_DD1D);
    let mut value = STATE.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed)
        ^ (position.x as u64).wrapping_mul(31)
        ^ (position.z as u64).wrapping_mul(17)
        ^ position.y as u64;
    value ^= value >> 33;
    value = value.wrapping_mul(0xff51_afd7_ed55_8ccd);
    value ^= value >> 33;
    (value % count as u64) as usize
}
