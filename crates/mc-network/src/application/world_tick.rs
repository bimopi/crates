use std::sync::{Mutex, PoisonError};

use crate::application::codec::{frame, packet};
use crate::domain::flat_world::BLOCK_STATE_AIR;
use crate::domain::light;
use crate::domain::mobs;
use crate::domain::redstone;
use crate::domain::survival::ITEM_ENTITY_TYPE;
use crate::domain::tnt::{self, PrimedBody};
use crate::domain::weather;
use crate::domain::{
    falling_entity_uuid, light_dependents, BlockCoord, ClientboundPacket, DropEvents, GroundDrop, ItemStack, Uuid,
    WorldState, FALLING_ENTITY_TYPE,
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

/// Como `step_primed`, y los bloques destruidos sueltan su botín de explosión
/// (cada objeto sobrevive con probabilidad `1 / radio`, como en vanilla).
pub fn step_primed_with_drops<B: Broadcaster, E: JsonEncoder, P: PlayerRegistry>(
    world: &Mutex<WorldState>,
    players: &P,
    broadcaster: &B,
    encoder: &E,
    block_drops: Option<&dyn BlockDrops>,
) {
    let players_nearby = players.snapshot();
    let mut player_damage = Vec::new();
    let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
    let mut moved = Vec::new();
    let mut detonating = Vec::new();
    for index in 0..guard.primed().len() {
        let mut primed = guard.primed()[index];
        primed.fuse -= 1;
        if primed.fuse <= 0 {
            detonating.push(primed);
        } else {
            let before = primed.body;
            tnt::step(&mut primed.body, |cell| {
                guard.block_state(cell) != BLOCK_STATE_AIR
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
                    PlayerDamage {
                        amount,
                        message: format!("{} murió en una explosión", player.name),
                    },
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
                if let Some(tables) = block_drops {
                    let neighbour =
                        |dx: i32, dy: i32, dz: i32| guard.block_state(cell.offset((dx, dy, dz)));
                    let stacks = tables.drops(&BlockBreak {
                        state,
                        held_item: None,
                        explosion_radius: Some(tnt::RADIUS as f32),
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
    for (position, state) in changes {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::BlockUpdate { position, state },
        );
    }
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

/// Luz de los chunks que dependen de estas celdas, sin repetir. Usa la caché del mundo
/// y la calcula en paralelo (`prefill_light`), en vez de recalcular 9 chunks enteros
/// por cada bloque.
fn lights_for(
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
fn send_lights<B: Broadcaster, E: JsonEncoder>(
    broadcaster: &B,
    encoder: &E,
    lights: Vec<((i32, i32), light::ChunkLight)>,
) {
    for ((x, z), light) in lights {
        send(broadcaster, encoder, &ClientboundPacket::LightUpdate { x, z, light });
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
    let time = {
        let mut guard = world.lock().unwrap_or_else(PoisonError::into_inner);
        // Regla `advance_time`: con ella apagada la hora se queda quieta.
        if guard.game_rules().bool("advance_time") {
            guard.advance_time(1);
        }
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
    let positions: Vec<(f64, f64)> = players
        .snapshot()
        .iter()
        .map(|player| (player.x, player.z))
        .collect();
    let events = world
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .step_mobs(&positions, || players.allocate_entity_id());
    for mob in &events.added {
        send(broadcaster, encoder, &mobs::add_packet(mob));
    }
    for mob in &events.moved {
        send(broadcaster, encoder, &mobs::sync_packet(mob));
    }
    if !events.removed.is_empty() {
        send(
            broadcaster,
            encoder,
            &ClientboundPacket::RemoveEntities {
                ids: events.removed,
            },
        );
    }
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
        if existing.item_id == stack.item_id && existing.count < EXPLOSION_MERGE_LIMIT {
            let moved = (EXPLOSION_MERGE_LIMIT - existing.count).min(stack.count);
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
